//! Freehand "Draw & Hold" shape recognition from raw stroke samples.

use std::f64::consts::PI;

use papercraft_color::Color;
use papercraft_doc::{GeometricShape, ShapeKind, StrokeSample};
use papercraft_geom::{Point, distance_to_segment, rdp_indices};

/// Evaluates `samples` and, when the stroke clearly resembles an arrow, closed circle,
/// ellipse, rectangle, triangle, polygon, or straight line (when `include_line` is `true`),
/// returns a clean [`GeometricShape`].
pub fn recognize_drawn_shape(
    samples: &[StrokeSample],
    color: Color,
    width: f32,
    include_line: bool,
) -> Option<GeometricShape> {
    let pts = filter_finite_points(samples);
    if pts.len() < 6 {
        return None;
    }

    let (min_pt, max_pt) = points_bbox(&pts)?;
    let bbox_w = max_pt.x - min_pt.x;
    let bbox_h = max_pt.y - min_pt.y;
    let diag = bbox_w.hypot(bbox_h);
    let total_len = polyline_length(&pts);
    if !diag.is_finite() || diag < 14.0 || total_len < 28.0 {
        return None;
    }

    let (loop_pts, closure_gap) = trim_closure_tails(&pts, diag);
    let (loop_min, loop_max) = points_bbox(loop_pts)?;
    let loop_w = loop_max.x - loop_min.x;
    let loop_h = loop_max.y - loop_min.y;
    let loop_diag = loop_w.hypot(loop_h);
    let loop_len = polyline_length(loop_pts);
    let close_thresh = (loop_diag * 0.36).max(32.0);
    // Require evident loop closure: path length must wrap meaningfully around its bounding diagonal
    // and the endpoint gap must be a small fraction of the traced perimeter (prevents short open
    // directional strokes from tripping the 32 pt floor).
    let is_closed = loop_diag.is_finite()
        && loop_len.is_finite()
        && loop_diag >= 14.0
        && loop_w >= 14.0
        && loop_h >= 14.0
        && loop_len >= loop_diag * 1.60
        && closure_gap <= close_thresh
        && closure_gap <= loop_len * 0.30;

    let clean_color = color.sanitized();
    let clean_width = if width.is_finite() {
        width.clamp(0.5, 64.0)
    } else {
        2.5
    };

    // Prioritize interpreting predominantly directional continuous strokes (without clear curves,
    // crisp corners, or evident closure) as a single straight line rather than warping them into
    // accidental arrows or geometric shapes.
    if !is_closed && is_directional_straight_line(&pts) {
        if include_line {
            return try_recognize_line(&pts, clean_color, clean_width);
        }
        return None;
    }

    if !is_closed
        && let Some(arrow) = try_recognize_arrow(&pts, total_len, clean_color, clean_width)
    {
        return Some(arrow);
    }

    if is_closed
        && let Some(closed_shape) =
            try_recognize_closed_shape(loop_pts, loop_diag, clean_color, clean_width)
    {
        return Some(closed_shape);
    }

    if include_line
        && !is_closed
        && let Some(line) = try_recognize_line(&pts, clean_color, clean_width)
    {
        return Some(line);
    }

    None
}

/// Simplifies a freehand path into vertices that can be connected by straight segments.
/// The original samples at those vertices are retained so pen dynamics survive the conversion.
pub fn straighten_drawn_polyline(samples: &[StrokeSample]) -> Option<Vec<StrokeSample>> {
    straighten_drawn_polyline_with_closure(samples).map(|(vertices, _)| vertices)
}

/// Simplifies a freehand path into vertices and reports whether the path closed on itself.
pub fn straighten_drawn_polyline_with_closure(
    samples: &[StrokeSample],
) -> Option<(Vec<StrokeSample>, bool)> {
    let finite: Vec<StrokeSample> = samples
        .iter()
        .filter(|sample| sample.x.is_finite() && sample.y.is_finite())
        .map(|sample| sample.sanitized())
        .collect();
    let mut clean = Vec::with_capacity(finite.len());
    for &sample in &finite {
        if clean
            .last()
            .is_none_or(|previous: &StrokeSample| previous.point().distance(sample.point()) >= 0.75)
        {
            clean.push(sample);
        }
    }
    if let Some(&last) = finite.last()
        && clean
            .last()
            .is_some_and(|previous| previous.point().distance(last.point()) > 1e-6)
    {
        clean.push(last);
    }
    if clean.len() < 2 {
        return None;
    }

    let pts: Vec<Point> = clean.iter().map(|sample| sample.point()).collect();
    let (min_pt, max_pt) = points_bbox(&pts)?;
    let diag = (max_pt.x - min_pt.x).hypot(max_pt.y - min_pt.y);
    if !diag.is_finite() || diag <= 1e-3 {
        return None;
    }
    let total_len = polyline_length(&pts);
    let is_closed = total_len.is_finite()
        && clean
            .first()
            .zip(clean.last())
            .is_some_and(|(first, last)| {
                let gap = first.point().distance(last.point());
                let tight_close = total_len >= diag * 1.50 && gap <= (diag * 0.10).max(3.0);
                let hand_close = total_len >= diag * 1.85
                    && gap <= (diag * 0.16).max(14.0)
                    && gap <= total_len * 0.08;
                tight_close || hand_close
            });
    if !is_closed
        && is_directional_straight_line(&pts)
        && let (Some(&first), Some(&last)) = (clean.first(), clean.last())
    {
        return Some((vec![first, last], false));
    }
    let epsilon = (diag * 0.035).clamp(1.5, 12.0);
    let mut kept_indices = rdp_indices(&pts, epsilon);
    if !is_closed {
        kept_indices = prune_open_polyline_indices(&pts, kept_indices, diag);
    }
    let vertices: Vec<StrokeSample> = kept_indices
        .into_iter()
        .filter_map(|index| clean.get(index).copied())
        .collect();
    if vertices.len() < 2 || (is_closed && vertices.len() < 3) {
        return None;
    }
    Some((vertices, is_closed))
}

/// Evaluates an open multi-segment stroke and builds an open [`ShapeKind::Polygon`] shape
/// with subtle default corner rounding (`curve` ~ `6.0`) when it has 3 or more vertices.
pub fn recognize_open_polyline_shape(
    samples: &[StrokeSample],
    color: Color,
    width: f32,
) -> Option<GeometricShape> {
    let (vertices, is_closed) = straighten_drawn_polyline_with_closure(samples)?;
    if is_closed || vertices.len() < 3 {
        return None;
    }
    let corners: Vec<Point> = vertices.iter().map(|s| s.point()).collect();
    build_open_polygon_shape(&corners, color, width)
}

/// Builds an open [`ShapeKind::Polygon`] shape from simplified vertices, applying the same
/// subtle default corner rounding (`curve` ~ `6.0`) used for closed straight-edged shapes.
pub fn build_open_polygon_shape(
    corners: &[Point],
    color: Color,
    width: f32,
) -> Option<GeometricShape> {
    if corners.len() < 3 || corners.len() > papercraft_doc::MAX_POLYGON_VERTICES {
        return None;
    }
    let clean_corners: Vec<Point> = corners
        .iter()
        .filter(|pt| pt.is_finite())
        .copied()
        .collect();
    if clean_corners.len() != corners.len() {
        return None;
    }
    let (min_pt, max_pt) = points_bbox(&clean_corners)?;
    let diag = (max_pt.x - min_pt.x).hypot(max_pt.y - min_pt.y);
    if !diag.is_finite() || diag < 1.0 {
        return None;
    }
    let clean_color = color.sanitized();
    let clean_width = if width.is_finite() {
        width.clamp(0.5, 64.0)
    } else {
        2.5
    };
    let curve = default_recognized_corner_curve(min_edge_len(&clean_corners, false), clean_width);
    Some(
        GeometricShape {
            kind: ShapeKind::Polygon,
            open: true,
            curve,
            points: clean_corners,
            color: clean_color,
            width: clean_width,
            ..GeometricShape::default()
        }
        .sanitized(),
    )
}

/// Builds a closed, fillable [`ShapeKind::Polygon`] shape from custom simplified vertices when
/// they form a simple (non-self-intersecting) closed loop with meaningful interior area.
pub fn build_closed_polygon_shape(
    corners: &[Point],
    color: Color,
    width: f32,
) -> Option<GeometricShape> {
    if corners.len() < 3 || corners.iter().any(|pt| !pt.is_finite()) {
        return None;
    }
    let mut clean_corners: Vec<Point> = Vec::with_capacity(corners.len());
    for &pt in corners {
        if clean_corners
            .last()
            .is_none_or(|prev| prev.distance(pt) >= 0.75)
        {
            clean_corners.push(pt);
        }
    }
    if clean_corners.len() < 3 {
        return None;
    }
    let (raw_min, raw_max) = points_bbox(&clean_corners)?;
    let raw_diag = (raw_max.x - raw_min.x).hypot(raw_max.y - raw_min.y);
    if !raw_diag.is_finite() || raw_diag < 8.0 {
        return None;
    }
    let seam_thresh = (raw_diag * 0.16).max(14.0);
    if clean_corners.len() >= 4
        && clean_corners
            .first()
            .zip(clean_corners.last())
            .is_some_and(|(first, last)| first.distance(*last) <= seam_thresh)
    {
        clean_corners.pop();
    }
    if clean_corners.len() < 3 || clean_corners.len() > papercraft_doc::MAX_POLYGON_VERTICES {
        return None;
    }
    let (min_pt, max_pt) = points_bbox(&clean_corners)?;
    let diag = (max_pt.x - min_pt.x).hypot(max_pt.y - min_pt.y);
    if !diag.is_finite() || diag < 8.0 {
        return None;
    }
    let mut area2 = 0.0_f64;
    for i in 0..clean_corners.len() {
        let a = clean_corners[i];
        let b = clean_corners[(i + 1) % clean_corners.len()];
        area2 += a.x * b.y - b.x * a.y;
    }
    if !area2.is_finite() || (area2 * 0.5).abs() < 32.0 {
        return None;
    }
    if polygon_has_self_intersection(&clean_corners) {
        return None;
    }
    let clean_color = color.sanitized();
    let clean_width = if width.is_finite() {
        width.clamp(0.5, 64.0)
    } else {
        2.5
    };
    let curve = default_recognized_corner_curve(min_edge_len(&clean_corners, true), clean_width);
    Some(
        GeometricShape {
            kind: ShapeKind::Polygon,
            open: false,
            curve,
            points: clean_corners,
            color: clean_color,
            width: clean_width,
            ..GeometricShape::default()
        }
        .sanitized(),
    )
}

fn orient_2d(a: Point, b: Point, c: Point) -> f64 {
    (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x)
}

fn point_in_segment_bbox(p: Point, a: Point, b: Point, pad: f64) -> bool {
    p.x >= a.x.min(b.x) - pad
        && p.x <= a.x.max(b.x) + pad
        && p.y >= a.y.min(b.y) - pad
        && p.y <= a.y.max(b.y) + pad
}

fn segments_intersect_or_touch(a: Point, b: Point, c: Point, d: Point) -> bool {
    let pad = 0.5_f64;
    if a.x.max(b.x) + pad < c.x.min(d.x)
        || c.x.max(d.x) + pad < a.x.min(b.x)
        || a.y.max(b.y) + pad < c.y.min(d.y)
        || c.y.max(d.y) + pad < a.y.min(b.y)
    {
        return false;
    }
    let eps = 1e-6_f64;
    let o1 = orient_2d(a, b, c);
    let o2 = orient_2d(a, b, d);
    let o3 = orient_2d(c, d, a);
    let o4 = orient_2d(c, d, b);
    if ((o1 > eps && o2 < -eps) || (o1 < -eps && o2 > eps))
        && ((o3 > eps && o4 < -eps) || (o3 < -eps && o4 > eps))
    {
        return true;
    }
    (o1.abs() <= eps && point_in_segment_bbox(c, a, b, pad))
        || (o2.abs() <= eps && point_in_segment_bbox(d, a, b, pad))
        || (o3.abs() <= eps && point_in_segment_bbox(a, c, d, pad))
        || (o4.abs() <= eps && point_in_segment_bbox(b, c, d, pad))
}

fn polygon_has_self_intersection(corners: &[Point]) -> bool {
    let n = corners.len();
    if n < 4 {
        return false;
    }
    for i in 0..n {
        let a = corners[i];
        let b = corners[(i + 1) % n];
        for j in (i + 2)..n {
            if i == 0 && j + 1 == n {
                continue;
            }
            let c = corners[j];
            let d = corners[(j + 1) % n];
            if segments_intersect_or_touch(a, b, c, d) {
                return true;
            }
        }
    }
    false
}

/// Returns `true` when an open stroke is predominantly directional and continuous—allowing minor
/// hand wobble, gentle drift, or small oscillations—without sharp corners, distinct curves, or
/// loop backtracking.
fn is_directional_straight_line(pts: &[Point]) -> bool {
    let (Some(&start), Some(&end)) = (pts.first(), pts.last()) else {
        return false;
    };
    let chord = start.distance(end);
    if !chord.is_finite() || chord <= 1e-3 {
        return false;
    }
    let total_len = polyline_length(pts);
    if !total_len.is_finite() || total_len > chord * 1.14 {
        return false;
    }

    let ux = (end.x - start.x) / chord;
    let uy = (end.y - start.y) / chord;
    let mut backward_travel = 0.0_f64;
    for win in pts.windows(2) {
        let dt = (win[1].x - win[0].x) * ux + (win[1].y - win[0].y) * uy;
        if dt < 0.0 {
            backward_travel += -dt;
        }
    }
    let mut min_proj = 0.0_f64;
    let mut max_proj = chord;
    let mut max_dev = 0.0_f64;
    for &p in pts {
        let proj = (p.x - start.x) * ux + (p.y - start.y) * uy;
        min_proj = min_proj.min(proj);
        max_proj = max_proj.max(proj);
        max_dev = max_dev.max(distance_to_segment(p, start, end).0);
    }
    let back_limit = (chord * 0.06).clamp(3.0, 18.0);
    let overshoot_limit = (chord * 0.06).max(3.0);
    if backward_travel > back_limit
        || min_proj < -overshoot_limit
        || max_proj > chord + overshoot_limit
    {
        return false;
    }

    // Tier 1: Tight collinear corridor catches straight strokes with minor hand tremor.
    // Do not return early: a short segment at either end can still form an intentional corner.
    let strict_dev = (chord * 0.065).clamp(2.5, 16.0).min(chord * 0.14);
    let tight_collinear = total_len <= chord * 1.10 && max_dev <= strict_dev;

    // Tier 2: Slightly crooked, gently bowed, or oscillating continuous strokes without any
    // crisp corner or pronounced curve deflection.
    let soft_dev = (chord * 0.115).clamp(3.5, 28.0).min(chord * 0.16);
    if max_dev > soft_dev {
        return false;
    }
    let uniform = resample_open_polyline(pts, 32);
    if uniform.len() < 16 {
        return false;
    }
    let sum_sq: f64 = uniform
        .iter()
        .map(|&p| {
            let d = distance_to_segment(p, start, end).0;
            d * d
        })
        .sum();
    let rms_dev = (sum_sq / uniform.len() as f64).sqrt();
    let rms_limit = (chord * 0.068).clamp(2.2, 16.0).min(chord * 0.10);
    let within_soft_corridor = rms_dev.is_finite() && rms_dev <= rms_limit;

    let n = uniform.len();
    let mut max_turn_short = 0.0_f64;
    for i in 3..n.saturating_sub(3) {
        if let (Some(&prev), Some(&curr), Some(&next)) =
            (uniform.get(i - 3), uniform.get(i), uniform.get(i + 3))
        {
            max_turn_short = max_turn_short.max(vertex_turn_angle_deg(prev, curr, next));
        }
    }
    let mut max_turn_wide = 0.0_f64;
    for i in 6..n.saturating_sub(6) {
        if let (Some(&prev), Some(&curr), Some(&next)) =
            (uniform.get(i - 6), uniform.get(i), uniform.get(i + 6))
        {
            max_turn_wide = max_turn_wide.max(vertex_turn_angle_deg(prev, curr, next));
        }
    }

    let mut end_deflection = 0.0_f64;
    if let (Some(&p0), Some(&p1), Some(&q0), Some(&q1)) = (
        uniform.first(),
        uniform.get(8),
        uniform.get(n.saturating_sub(9)),
        uniform.last(),
    ) {
        let h1x = p1.x - p0.x;
        let h1y = p1.y - p0.y;
        let h2x = q1.x - q0.x;
        let h2y = q1.y - q0.y;
        let l1 = h1x.hypot(h1y);
        let l2 = h2x.hypot(h2y);
        if l1 > 1e-6 && l2 > 1e-6 {
            let dot = ((h1x * h2x + h1y * h2y) / (l1 * l2)).clamp(-1.0, 1.0);
            end_deflection = dot.acos().to_degrees();
        }
    }

    (tight_collinear || within_soft_corridor)
        && max_turn_short < 30.0
        && max_turn_wide < 34.0
        && end_deflection < 36.0
}

/// Drops shallow wobble vertices and tiny non-corner stubs on open polylines so only genuine
/// intentional corners or distinct curves survive simplification.
fn prune_open_polyline_indices(pts: &[Point], mut kept: Vec<usize>, diag: f64) -> Vec<usize> {
    let min_seg = (diag * 0.045).clamp(4.0, 14.0);
    let mut changed = true;
    while changed && kept.len() >= 3 {
        changed = false;
        let mut best_pos: Option<usize> = None;
        let mut best_turn = 180.0_f64;
        for pos in 1..(kept.len() - 1) {
            let (Some(&ia), Some(&ib), Some(&ic)) =
                (kept.get(pos - 1), kept.get(pos), kept.get(pos + 1))
            else {
                continue;
            };
            let (Some(&a), Some(&b), Some(&c)) = (pts.get(ia), pts.get(ib), pts.get(ic)) else {
                continue;
            };
            let turn = vertex_turn_angle_deg(a, b, c);
            let seg_ab = a.distance(b);
            let seg_bc = b.distance(c);
            let is_weak = turn < 28.0;
            let is_tiny_stub = seg_ab.min(seg_bc) < min_seg && turn < 45.0;
            if !is_weak && !is_tiny_stub {
                continue;
            }
            let ac = a.distance(c);
            if ac <= 1e-3 {
                continue;
            }
            let Some(sub_pts) = pts.get(ia..=ic) else {
                continue;
            };
            let max_d = sub_pts
                .iter()
                .map(|&p| distance_to_segment(p, a, c).0)
                .fold(0.0_f64, f64::max);
            if max_d <= (ac * 0.13).max(14.0) && turn < best_turn {
                best_turn = turn;
                best_pos = Some(pos);
            }
        }
        if let Some(pos) = best_pos {
            kept.remove(pos);
            changed = true;
        }
    }
    kept
}

fn trim_closure_tails(pts: &[Point], diag: f64) -> (&[Point], f64) {
    let raw_gap = pts
        .first()
        .zip(pts.last())
        .map_or(f64::INFINITY, |(a, b)| a.distance(*b));
    if pts.len() < 8 || !diag.is_finite() || diag <= 1e-6 {
        return (pts, raw_gap);
    }

    let mut cum = Vec::with_capacity(pts.len());
    cum.push(0.0_f64);
    for w in pts.windows(2) {
        let prev = cum.last().copied().unwrap_or(0.0);
        cum.push(prev + w[0].distance(w[1]));
    }
    let total_len = cum.last().copied().unwrap_or(0.0);
    if !total_len.is_finite() || total_len <= 1e-6 {
        return (pts, raw_gap);
    }

    let step = (pts.len() / 128).max(1);
    let mut best_gap = raw_gap;
    let mut best_i = 0usize;
    let mut best_j = pts.len() - 1;
    let mut i = 0usize;
    while i < pts.len() {
        let ci = cum.get(i).copied().unwrap_or(total_len);
        if ci > total_len * 0.22 {
            break;
        }
        let mut j = pts.len() - 1;
        while j >= i + 5 {
            let cj = cum.get(j).copied().unwrap_or(0.0);
            if total_len - cj > total_len * 0.22 || cj - ci < total_len * 0.72 {
                break;
            }
            if let (Some(&pi), Some(&pj)) = (pts.get(i), pts.get(j)) {
                let d = pi.distance(pj);
                if d < best_gap {
                    best_gap = d;
                    best_i = i;
                    best_j = j;
                }
            }
            if j < step {
                break;
            }
            j -= step;
        }
        i += step;
    }

    if (best_gap < raw_gap * 0.75 || (best_gap < diag * 0.08 && raw_gap > diag * 0.10))
        && let Some(trimmed) = pts.get(best_i..=best_j)
        && trimmed.len() >= 6
    {
        return (trimmed, best_gap);
    }
    (pts, raw_gap)
}

fn filter_finite_points(samples: &[StrokeSample]) -> Vec<Point> {
    let mut out = Vec::with_capacity(samples.len());
    for s in samples {
        if !s.x.is_finite() || !s.y.is_finite() {
            continue;
        }
        let p = Point::new(s.x, s.y);
        if out
            .last()
            .is_none_or(|prev: &Point| prev.distance(p) >= 0.75)
        {
            out.push(p);
        }
    }
    out
}

fn points_bbox(pts: &[Point]) -> Option<(Point, Point)> {
    let first = *pts.first()?;
    let mut min_x = first.x;
    let mut min_y = first.y;
    let mut max_x = first.x;
    let mut max_y = first.y;
    for p in pts.iter().skip(1) {
        min_x = min_x.min(p.x);
        min_y = min_y.min(p.y);
        max_x = max_x.max(p.x);
        max_y = max_y.max(p.y);
    }
    Some((Point::new(min_x, min_y), Point::new(max_x, max_y)))
}

fn polyline_length(pts: &[Point]) -> f64 {
    pts.windows(2).map(|w| w[0].distance(w[1])).sum()
}

fn try_recognize_line(pts: &[Point], color: Color, width: f32) -> Option<GeometricShape> {
    let start = *pts.first()?;
    let end = *pts.last()?;
    if start.distance(end) < 20.0 || !is_directional_straight_line(pts) {
        return None;
    }
    Some(
        GeometricShape {
            kind: ShapeKind::Line,
            x1: start.x,
            y1: start.y,
            x2: end.x,
            y2: end.y,
            color,
            width,
            ..GeometricShape::default()
        }
        .sanitized(),
    )
}

fn try_recognize_arrow(
    pts: &[Point],
    total_len: f64,
    color: Color,
    width: f32,
) -> Option<GeometricShape> {
    let start = pts[0];
    let mut best_tip_idx = None;
    let mut best_dist = 0.0_f64;
    for (idx, p) in pts.iter().enumerate() {
        let d = start.distance(*p);
        if d > best_dist {
            best_dist = d;
            best_tip_idx = Some(idx);
        }
    }
    let tip_idx = best_tip_idx?;
    if tip_idx < 3 || tip_idx + 2 >= pts.len() {
        return None;
    }
    let tip = pts[tip_idx];
    let shaft_len = start.distance(tip);
    if shaft_len < (total_len * 0.45).max(28.0) {
        return None;
    }

    // Shaft before the tip must be reasonably straight.
    let shaft_dev = pts[..=tip_idx]
        .iter()
        .map(|&p| distance_to_segment(p, start, tip).0)
        .fold(0.0_f64, f64::max);
    if shaft_dev > (shaft_len * 0.085).max(7.5) {
        return None;
    }

    // Inspect barb stroke after tip: must move back along reverse shaft at an oblique angle.
    let tail = &pts[tip_idx..];
    let barb_len = polyline_length(tail);
    if barb_len < (shaft_len * 0.14).max(12.0) || barb_len > shaft_len * 0.88 {
        return None;
    }

    let u_shaft_x = (tip.x - start.x) / shaft_len;
    let u_shaft_y = (tip.y - start.y) / shaft_len;
    let mut max_perp = 0.0_f64;
    let mut max_back = 0.0_f64;
    for &p in tail {
        let vx = p.x - tip.x;
        let vy = p.y - tip.y;
        let forward = vx * u_shaft_x + vy * u_shaft_y;
        let perp = (vx * u_shaft_y - vy * u_shaft_x).abs();
        if forward > (shaft_len * 0.12).max(8.0) {
            return None;
        }
        max_back = max_back.max(-forward);
        max_perp = max_perp.max(perp);
    }

    // Genuine arrow barbs flare outward laterally while stepping backward from the tip.
    if max_perp < (shaft_len * 0.08).max(7.0)
        || max_back < (shaft_len * 0.09).max(8.0)
        || max_back > shaft_len * 0.58
    {
        return None;
    }

    Some(
        GeometricShape {
            kind: ShapeKind::Arrow,
            x1: start.x,
            y1: start.y,
            x2: tip.x,
            y2: tip.y,
            color,
            width,
            ..GeometricShape::default()
        }
        .sanitized(),
    )
}

fn try_recognize_closed_shape(
    raw_pts: &[Point],
    diag: f64,
    color: Color,
    width: f32,
) -> Option<GeometricShape> {
    let mut closed_ring = raw_pts.to_vec();
    if let (Some(&first), Some(&last)) = (closed_ring.first(), closed_ring.last())
        && first.distance(last) > 1.0
    {
        closed_ring.push(first);
    }

    let perim = polyline_length(&closed_ring);
    let area = polygon_signed_area(&closed_ring).abs();
    if perim < 32.0 || area < 220.0 {
        return None;
    }
    let compactness = (4.0 * PI * area) / (perim * perim);
    if compactness < 0.24 {
        return None;
    }

    let closed_uniform = resample_closed_ring(&closed_ring, 64);
    let drawn_uniform = resample_open_polyline(raw_pts, 64);
    if closed_uniform.len() < 16 || drawn_uniform.len() < 16 {
        return None;
    }

    let poly = extract_cyclic_corner_indices(&closed_uniform, diag)
        .and_then(|c_idxs| analyze_polygon_corners(&closed_uniform, &c_idxs, diag));
    let ellipse_fit = fit_ellipse_geometric(&drawn_uniform, diag);
    let ell_mean = ellipse_fit
        .as_ref()
        .map_or(f64::INFINITY, |fit| fit.mean_err_diag);
    let ell_rms = ellipse_fit
        .as_ref()
        .map_or(f64::INFINITY, |fit| fit.rms_err_diag);

    if let Some(ref poly) = poly {
        let k = poly.corners.len();

        // 1. 3 corners -> upright Triangle or exact 3-vertex Polygon
        if k == 3
            && poly.poly_err_diag <= 0.048
            && poly.sharp_count_45 >= 2
            && poly.median_short_turn >= 55.0
        {
            return Some(build_triangle_or_polygon(&poly.corners, color, width));
        }

        // 2. 4 corners -> oriented Rectangle when near right angles, otherwise 4-vertex Polygon
        if k == 4
            && poly.poly_err_diag <= 0.045
            && poly.sharp_count_45 >= 3
            && poly.median_short_turn >= 52.0
            && (poly.poly_err_diag < ell_mean * 0.85
                || ell_rms > 0.028
                || (poly.min_short_turn >= 48.0 && poly.mean_edge_turn <= 8.0))
        {
            if let Some(rect) = try_build_oriented_rectangle(&poly.corners, color, width) {
                return Some(rect);
            }
            return Some(build_polygon_shape(&poly.corners, color, width));
        }

        // 3. Concave polygons (stars, chevrons, L-shapes)
        if poly.is_concave
            && (4..=10).contains(&k)
            && poly.poly_err_diag <= 0.045
            && poly.sharp_count_45 >= k.saturating_sub(1)
            && poly.poly_err_diag < ell_mean * 0.65
        {
            return Some(build_polygon_shape(&poly.corners, color, width));
        }

        // 4. Crisp convex Pentagon / Hexagon with genuine corners and straight sides
        if (5..=6).contains(&k)
            && poly.poly_err_diag <= 0.028
            && poly.min_short_turn >= 40.0
            && poly.median_short_turn >= 48.0
            && poly.mean_edge_turn <= 10.0
            && poly.poly_err_diag < ell_mean * 0.55
        {
            return Some(build_polygon_shape(&poly.corners, color, width));
        }
    }

    // 5. Smooth Ellipse / Circle
    if let Some(ref fit) = ellipse_fit
        && fit.angular_coverage >= 0.75
        && fit.rms_err_diag <= 0.068
        && fit.p90_err_diag <= 0.105
        && fit.rms_err_minor <= 0.24
    {
        return Some(build_ellipse_shape(fit, color, width));
    }

    // 6. Fallback crisp high-vertex polygon (never smooth ovals)
    if let Some(ref poly) = poly {
        let k = poly.corners.len();
        if (5..=10).contains(&k)
            && poly.poly_err_diag <= 0.032
            && poly.min_short_turn >= 42.0
            && poly.median_short_turn >= 52.0
            && poly.mean_edge_turn <= 8.0
        {
            return Some(build_polygon_shape(&poly.corners, color, width));
        }
    }

    None
}

fn resample_open_polyline(pts: &[Point], count: usize) -> Vec<Point> {
    if pts.len() < 2 || count < 2 {
        return Vec::new();
    }
    let mut cum = Vec::with_capacity(pts.len());
    cum.push(0.0_f64);
    for win in pts.windows(2) {
        let prev = cum.last().copied().unwrap_or(0.0);
        cum.push(prev + win[0].distance(win[1]));
    }
    let total = cum.last().copied().unwrap_or(0.0);
    if !total.is_finite() || total <= 1e-6 {
        return Vec::new();
    }

    let mut out = Vec::with_capacity(count);
    let mut seg = 0usize;
    let denom = (count - 1) as f64;
    for i in 0..count {
        let target = total * (i as f64 / denom);
        while seg + 2 < pts.len() && cum.get(seg + 1).is_some_and(|&c| c < target) {
            seg += 1;
        }
        let d0 = cum.get(seg).copied().unwrap_or(0.0);
        let d1 = cum.get(seg + 1).copied().unwrap_or(d0);
        let span = (d1 - d0).max(1e-9);
        let t = ((target - d0) / span).clamp(0.0, 1.0);
        let a = pts.get(seg).copied().unwrap_or(pts[0]);
        let b = pts.get(seg + 1).copied().unwrap_or(a);
        out.push(Point::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t));
    }
    out
}

fn polygon_signed_area(closed_ring: &[Point]) -> f64 {
    let mut sum = 0.0_f64;
    for win in closed_ring.windows(2) {
        sum += win[0].x * win[1].y - win[1].x * win[0].y;
    }
    sum * 0.5
}

fn resample_closed_ring(closed_ring: &[Point], count: usize) -> Vec<Point> {
    if closed_ring.len() < 3 || count < 8 {
        return Vec::new();
    }
    let mut cum = Vec::with_capacity(closed_ring.len());
    cum.push(0.0_f64);
    for win in closed_ring.windows(2) {
        let prev = *cum.last().unwrap_or(&0.0);
        cum.push(prev + win[0].distance(win[1]));
    }
    let total = *cum.last().unwrap_or(&0.0);
    if total <= 1e-6 {
        return Vec::new();
    }

    let mut out = Vec::with_capacity(count);
    let mut seg = 0usize;
    for i in 0..count {
        let target = total * (i as f64 / count as f64);
        while seg + 1 < closed_ring.len() && cum[seg + 1] < target {
            seg += 1;
        }
        let d0 = cum[seg];
        let d1 = cum.get(seg + 1).copied().unwrap_or(d0);
        let span = (d1 - d0).max(1e-9);
        let t = ((target - d0) / span).clamp(0.0, 1.0);
        let a = closed_ring[seg];
        let b = closed_ring.get(seg + 1).copied().unwrap_or(a);
        out.push(Point::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t));
    }
    out
}

struct PolygonAnalysis {
    corners: Vec<Point>,
    poly_err_diag: f64,
    min_short_turn: f64,
    median_short_turn: f64,
    sharp_count_45: usize,
    mean_edge_turn: f64,
    is_concave: bool,
}

fn extract_cyclic_corner_indices(uniform: &[Point], diag: f64) -> Option<Vec<usize>> {
    if uniform.len() < 8 || !diag.is_finite() || diag <= 1e-6 {
        return None;
    }
    let n = uniform.len();
    let cx = uniform.iter().map(|p| p.x).sum::<f64>() / n as f64;
    let cy = uniform.iter().map(|p| p.y).sum::<f64>() / n as f64;
    let center = Point::new(cx, cy);

    // Rotate starting index to the point farthest from centroid so seam lands on a real vertex.
    let mut start_idx = 0usize;
    let mut best_d = -1.0_f64;
    for (idx, p) in uniform.iter().enumerate() {
        let d = p.distance(center);
        if d > best_d {
            best_d = d;
            start_idx = idx;
        }
    }

    let mut rotated = Vec::with_capacity(n + 1);
    rotated.extend_from_slice(&uniform[start_idx..]);
    rotated.extend_from_slice(&uniform[..start_idx]);
    rotated.push(rotated[0]);

    let eps = (diag * 0.045).clamp(2.0, 28.0);
    let indices = rdp_indices(&rotated, eps);
    let mut c_idxs: Vec<usize> = indices
        .into_iter()
        .filter(|&i| i < n)
        .map(|i| (start_idx + i) % n)
        .collect();
    if c_idxs.len() >= 2
        && let (Some(&first), Some(&last)) = (c_idxs.first(), c_idxs.last())
        && uniform[first].distance(uniform[last]) < 1.0
    {
        c_idxs.pop();
    }

    // Merge consecutive tiny edges and drop near-collinear seam/noise vertices.
    let min_edge = (diag * 0.08).max(5.0);
    let mut changed = true;
    while changed && c_idxs.len() >= 3 {
        changed = false;
        let mut i = 0usize;
        while i < c_idxs.len() && c_idxs.len() >= 3 {
            let m = c_idxs.len();
            let prev = uniform[c_idxs[(i + m - 1) % m]];
            let curr = uniform[c_idxs[i]];
            let next = uniform[c_idxs[(i + 1) % m]];
            if curr.distance(next) < min_edge {
                c_idxs.remove((i + 1) % m);
                changed = true;
                break;
            }
            let turn = vertex_turn_angle_deg(prev, curr, next);
            if turn < 22.0 {
                c_idxs.remove(i);
                changed = true;
                break;
            }
            if turn < 32.0 && m >= 4 {
                let current_pts: Vec<Point> = c_idxs.iter().map(|&idx| uniform[idx]).collect();
                let current_err = mean_polygon_edge_error(uniform, &current_pts) / diag;
                let mut trial_pts = Vec::with_capacity(m - 1);
                for (k, &idx) in c_idxs.iter().enumerate() {
                    if k != i {
                        trial_pts.push(uniform[idx]);
                    }
                }
                let trial_err = mean_polygon_edge_error(uniform, &trial_pts) / diag;
                if trial_err - current_err <= 0.010 && trial_err <= 0.042 {
                    c_idxs.remove(i);
                    changed = true;
                    break;
                }
            }
            i += 1;
        }
    }

    if c_idxs.len() >= 3 {
        Some(c_idxs)
    } else {
        None
    }
}

fn analyze_polygon_corners(
    uniform: &[Point],
    c_idxs: &[usize],
    diag: f64,
) -> Option<PolygonAnalysis> {
    let n = uniform.len();
    let m = c_idxs.len();
    if n < 16 || m < 3 || !diag.is_finite() || diag <= 1e-6 {
        return None;
    }

    let corners: Vec<Point> = c_idxs
        .iter()
        .filter_map(|&i| uniform.get(i).copied())
        .collect();
    if corners.len() < 3 {
        return None;
    }
    let poly_err_diag = mean_polygon_edge_error(uniform, &corners) / diag;

    let span = 3usize;
    let mut short_turns = Vec::with_capacity(m);
    let mut is_corner_window = vec![false; n];
    for &idx in c_idxs {
        let mut best_turn = 0.0_f64;
        for off in -1_isize..=1_isize {
            let center = (idx as isize + off).rem_euclid(n as isize) as usize;
            let back = (center as isize - span as isize).rem_euclid(n as isize) as usize;
            let fwd = (center as isize + span as isize).rem_euclid(n as isize) as usize;
            best_turn = best_turn.max(vertex_turn_angle_deg(
                uniform[back],
                uniform[center],
                uniform[fwd],
            ));
        }
        short_turns.push(best_turn);
        for off in -(span as isize)..=(span as isize) {
            let mark = (idx as isize + off).rem_euclid(n as isize) as usize;
            if let Some(slot) = is_corner_window.get_mut(mark) {
                *slot = true;
            }
        }
    }

    let mut edge_sum = 0.0_f64;
    let mut edge_count = 0usize;
    for i in 0..n {
        if is_corner_window.get(i).copied().unwrap_or(false) {
            continue;
        }
        let back = (i + n - span) % n;
        let fwd = (i + span) % n;
        edge_sum += vertex_turn_angle_deg(uniform[back], uniform[i], uniform[fwd]);
        edge_count += 1;
    }
    let mean_edge_turn = if edge_count > 0 {
        edge_sum / edge_count as f64
    } else {
        0.0
    };

    let thresh = (diag * 0.04).powi(2);
    let mut pos_sig = 0usize;
    let mut neg_sig = 0usize;
    for k in 0..corners.len() {
        let a = corners[(k + corners.len() - 1) % corners.len()];
        let b = corners[k];
        let c = corners[(k + 1) % corners.len()];
        let cross = (b.x - a.x) * (c.y - b.y) - (b.y - a.y) * (c.x - b.x);
        if cross > thresh {
            pos_sig += 1;
        } else if cross < -thresh {
            neg_sig += 1;
        }
    }
    let is_concave = pos_sig >= 1 && neg_sig >= 1;

    let sharp_count_45 = short_turns.iter().filter(|&&t| t >= 45.0).count();
    short_turns.sort_by(f64::total_cmp);
    let min_short_turn = short_turns.first().copied().unwrap_or(0.0);
    let median_short_turn = short_turns
        .get(short_turns.len() / 2)
        .copied()
        .unwrap_or(0.0);

    Some(PolygonAnalysis {
        corners,
        poly_err_diag,
        min_short_turn,
        median_short_turn,
        sharp_count_45,
        mean_edge_turn,
        is_concave,
    })
}

fn vertex_turn_angle_deg(prev: Point, curr: Point, next: Point) -> f64 {
    let ax = curr.x - prev.x;
    let ay = curr.y - prev.y;
    let bx = next.x - curr.x;
    let by = next.y - curr.y;
    let la = ax.hypot(ay);
    let lb = bx.hypot(by);
    if la <= 1e-6 || lb <= 1e-6 {
        return 0.0;
    }
    let dot = ((ax * bx + ay * by) / (la * lb)).clamp(-1.0, 1.0);
    dot.acos().to_degrees()
}

fn interior_angle_deg(prev: Point, curr: Point, next: Point) -> f64 {
    let ax = prev.x - curr.x;
    let ay = prev.y - curr.y;
    let bx = next.x - curr.x;
    let by = next.y - curr.y;
    let la = ax.hypot(ay);
    let lb = bx.hypot(by);
    if la <= 1e-6 || lb <= 1e-6 {
        return 0.0;
    }
    let dot = ((ax * bx + ay * by) / (la * lb)).clamp(-1.0, 1.0);
    dot.acos().to_degrees()
}

fn mean_polygon_edge_error(samples: &[Point], corners: &[Point]) -> f64 {
    let n = corners.len();
    if n < 3 || samples.is_empty() {
        return f64::INFINITY;
    }
    let mut sum = 0.0_f64;
    for &p in samples {
        let mut best = f64::INFINITY;
        for i in 0..n {
            let a = corners[i];
            let b = corners[(i + 1) % n];
            best = best.min(distance_to_segment(p, a, b).0);
        }
        sum += best;
    }
    sum / samples.len() as f64
}

fn min_edge_len(corners: &[Point], closed: bool) -> f64 {
    let n = corners.len();
    if n < 2 {
        return 0.0;
    }
    let mut min_len = corners
        .windows(2)
        .map(|w| w[0].distance(w[1]))
        .fold(f64::INFINITY, f64::min);
    if closed && n >= 3 {
        min_len = min_len.min(corners[n - 1].distance(corners[0]));
    }
    min_len
}

fn default_recognized_corner_curve(min_edge: f64, width: f32) -> f64 {
    if !min_edge.is_finite() || min_edge <= 1.0 {
        return GeometricShape::DEFAULT_SOFT_CORNER_CURVE;
    }
    let clean_width = if width.is_finite() {
        f64::from(width.clamp(0.5, 64.0))
    } else {
        2.5
    };
    let base = GeometricShape::DEFAULT_SOFT_CORNER_CURVE.max(clean_width * 0.75);
    let cap = (min_edge * 0.18).max(3.0);
    base.min(cap).clamp(3.0, 12.0).round()
}

fn build_polygon_shape(corners: &[Point], color: Color, width: f32) -> GeometricShape {
    let curve = default_recognized_corner_curve(min_edge_len(corners, true), width);
    GeometricShape {
        kind: ShapeKind::Polygon,
        curve,
        points: corners.to_vec(),
        color,
        width,
        ..GeometricShape::default()
    }
    .sanitized()
}

fn build_triangle_or_polygon(corners: &[Point], color: Color, width: f32) -> GeometricShape {
    let curve = default_recognized_corner_curve(min_edge_len(corners, true), width);
    if corners.len() == 3
        && let Some((min_p, max_p)) = points_bbox(corners)
    {
        let w = (max_p.x - min_p.x).max(1.0);
        let h = (max_p.y - min_p.y).max(1.0);
        // If one edge sits near bottom-horizontal and top vertex sits near horizontal center,
        // emit canonical upright Triangle for crisp corner-rounding & handle parity.
        let mut sorted = corners.to_vec();
        sorted.sort_by(|a, b| a.y.total_cmp(&b.y));
        let top = sorted[0];
        let b1 = sorted[1];
        let b2 = sorted[2];
        let bottom_tilt_ok = (b1.y - b2.y).abs() <= h * 0.14;
        let top_centered = (top.x - (min_p.x + max_p.x) * 0.5).abs() <= w * 0.16;
        let base_wide = (b1.x - b2.x).abs() >= w * 0.75;
        if bottom_tilt_ok && top_centered && base_wide {
            return GeometricShape {
                kind: ShapeKind::Triangle,
                x1: min_p.x,
                y1: min_p.y,
                x2: max_p.x,
                y2: max_p.y,
                curve,
                color,
                width,
                ..GeometricShape::default()
            }
            .sanitized();
        }
    }
    build_polygon_shape(corners, color, width)
}

fn try_build_oriented_rectangle(
    corners: &[Point],
    color: Color,
    width: f32,
) -> Option<GeometricShape> {
    if corners.len() != 4 {
        return None;
    }
    for i in 0..4 {
        let prev = corners[(i + 3) % 4];
        let curr = corners[i];
        let next = corners[(i + 1) % 4];
        let ang = interior_angle_deg(prev, curr, next);
        if !(60.0..=120.0).contains(&ang) {
            return None;
        }
    }

    // Average orientation of opposite edges folded modulo 90 degrees.
    let e0x = corners[1].x - corners[0].x;
    let e0y = corners[1].y - corners[0].y;
    let mut raw_deg = e0y.atan2(e0x).to_degrees();
    while raw_deg > 45.0 {
        raw_deg -= 90.0;
    }
    while raw_deg < -45.0 {
        raw_deg += 90.0;
    }
    let angle_deg = if raw_deg.abs() <= 9.0 { 0.0 } else { raw_deg };

    let cx = corners.iter().map(|p| p.x).sum::<f64>() * 0.25;
    let cy = corners.iter().map(|p| p.y).sum::<f64>() * 0.25;
    let rad = angle_deg.to_radians();
    let (sin, cos) = rad.sin_cos();

    let mut min_u = f64::INFINITY;
    let mut max_u = f64::NEG_INFINITY;
    let mut min_v = f64::INFINITY;
    let mut max_v = f64::NEG_INFINITY;
    for p in corners {
        let dx = p.x - cx;
        let dy = p.y - cy;
        let u = dx * cos + dy * sin;
        let v = -dx * sin + dy * cos;
        min_u = min_u.min(u);
        max_u = max_u.max(u);
        min_v = min_v.min(v);
        max_v = max_v.max(v);
    }
    let half_w = (max_u - min_u) * 0.5;
    let half_h = (max_v - min_v) * 0.5;
    if half_w < 6.0 || half_h < 6.0 {
        return None;
    }
    let shift_u = (min_u + max_u) * 0.5;
    let shift_v = (min_v + max_v) * 0.5;
    let final_cx = cx + shift_u * cos - shift_v * sin;
    let final_cy = cy + shift_u * sin + shift_v * cos;
    let curve = default_recognized_corner_curve((half_w * 2.0).min(half_h * 2.0), width);

    Some(
        GeometricShape {
            kind: ShapeKind::Rectangle,
            x1: final_cx - half_w,
            y1: final_cy - half_h,
            x2: final_cx + half_w,
            y2: final_cy + half_h,
            angle_degrees: angle_deg,
            curve,
            color,
            width,
            ..GeometricShape::default()
        }
        .sanitized(),
    )
}

fn build_ellipse_shape(fit: &EllipseFit, color: Color, width: f32) -> GeometricShape {
    let ratio = fit.rx.max(fit.ry) / fit.rx.min(fit.ry).max(1e-6);
    if ratio <= 1.18 {
        let r = (fit.rx + fit.ry) * 0.5;
        return GeometricShape {
            kind: ShapeKind::Ellipse,
            x1: fit.cx - r,
            y1: fit.cy - r,
            x2: fit.cx + r,
            y2: fit.cy + r,
            angle_degrees: 0.0,
            color,
            width,
            ..GeometricShape::default()
        }
        .sanitized();
    }

    let snapped_angle = snap_right_angle(fit.angle_deg);
    if (snapped_angle.abs() - 90.0).abs() <= 1e-6 {
        GeometricShape {
            kind: ShapeKind::Ellipse,
            x1: fit.cx - fit.ry,
            y1: fit.cy - fit.rx,
            x2: fit.cx + fit.ry,
            y2: fit.cy + fit.rx,
            angle_degrees: 0.0,
            color,
            width,
            ..GeometricShape::default()
        }
        .sanitized()
    } else {
        GeometricShape {
            kind: ShapeKind::Ellipse,
            x1: fit.cx - fit.rx,
            y1: fit.cy - fit.ry,
            x2: fit.cx + fit.rx,
            y2: fit.cy + fit.ry,
            angle_degrees: snapped_angle,
            color,
            width,
            ..GeometricShape::default()
        }
        .sanitized()
    }
}

struct EllipseFit {
    cx: f64,
    cy: f64,
    rx: f64,
    ry: f64,
    angle_deg: f64,
    mean_err_diag: f64,
    rms_err_diag: f64,
    p90_err_diag: f64,
    rms_err_minor: f64,
    angular_coverage: f64,
}

fn ellipse_signed_distance(p: Point, cx: f64, cy: f64, rx: f64, ry: f64, theta: f64) -> f64 {
    let (sin, cos) = theta.sin_cos();
    let dx = p.x - cx;
    let dy = p.y - cy;
    let u = dx * cos + dy * sin;
    let v = -dx * sin + dy * cos;
    let ux = u / rx.max(1e-6);
    let vy = v / ry.max(1e-6);
    let rho = ux.hypot(vy);
    let grad = (ux / rx.max(1e-6)).hypot(vy / ry.max(1e-6));
    if rho > 1e-6 && grad > 1e-9 {
        rho * (rho - 1.0) / grad
    } else {
        -rx.min(ry)
    }
}

fn solve_5x5(a: [[f64; 5]; 5], b: [f64; 5]) -> Option<[f64; 5]> {
    let mut m = [[0.0_f64; 6]; 5];
    for r in 0..5 {
        for c in 0..5 {
            m[r][c] = a[r][c];
        }
        m[r][5] = b[r];
    }
    for col in 0..5 {
        let mut piv = col;
        let mut best = m[col][col].abs();
        for (r, row) in m.iter().enumerate().skip(col + 1) {
            let v = row[col].abs();
            if v > best {
                best = v;
                piv = r;
            }
        }
        if !best.is_finite() || best <= 1e-12 {
            return None;
        }
        if piv != col {
            m.swap(col, piv);
        }
        let div = m[col][col];
        for cell in &mut m[col][col..6] {
            *cell /= div;
        }
        let (top, bot) = m.split_at_mut(col);
        if let Some((piv_row, below)) = bot.split_first_mut() {
            for row in top.iter_mut().chain(below.iter_mut()) {
                let factor = row[col];
                for (dst, &src) in row[col..6].iter_mut().zip(&piv_row[col..6]) {
                    *dst -= factor * src;
                }
            }
        }
    }
    let out = [m[0][5], m[1][5], m[2][5], m[3][5], m[4][5]];
    if out.iter().all(|v| v.is_finite()) {
        Some(out)
    } else {
        None
    }
}

fn fit_ellipse_geometric(pts: &[Point], diag: f64) -> Option<EllipseFit> {
    if pts.len() < 12 || !diag.is_finite() || diag <= 1.0 {
        return None;
    }
    let n = pts.len() as f64;
    let cx0 = pts.iter().map(|p| p.x).sum::<f64>() / n;
    let cy0 = pts.iter().map(|p| p.y).sum::<f64>() / n;

    let mut cxx = 0.0_f64;
    let mut cyy = 0.0_f64;
    let mut cxy = 0.0_f64;
    for p in pts {
        let dx = p.x - cx0;
        let dy = p.y - cy0;
        cxx += dx * dx;
        cyy += dy * dy;
        cxy += dx * dy;
    }
    cxx /= n;
    cyy /= n;
    cxy /= n;

    let init_theta = if cxy.abs() < 1e-9 && (cxx - cyy).abs() < 1e-9 {
        0.0
    } else {
        0.5 * (2.0 * cxy).atan2(cxx - cyy)
    };
    let (sin0, cos0) = init_theta.sin_cos();
    let mut min_u = f64::INFINITY;
    let mut max_u = f64::NEG_INFINITY;
    let mut min_v = f64::INFINITY;
    let mut max_v = f64::NEG_INFINITY;
    for p in pts {
        let dx = p.x - cx0;
        let dy = p.y - cy0;
        let u = dx * cos0 + dy * sin0;
        let v = -dx * sin0 + dy * cos0;
        min_u = min_u.min(u);
        max_u = max_u.max(u);
        min_v = min_v.min(v);
        max_v = max_v.max(v);
    }
    let mu = 0.5 * (min_u + max_u);
    let mv = 0.5 * (min_v + max_v);
    let mut params = [
        cx0 + mu * cos0 - mv * sin0,
        cy0 + mu * sin0 + mv * cos0,
        ((max_u - min_u) * 0.5).max(4.0),
        ((max_v - min_v) * 0.5).max(4.0),
        init_theta,
    ];

    let huber_delta = (diag * 0.05).max(3.0);
    let huber_loss = |pr: [f64; 5]| -> f64 {
        let mut tot = 0.0_f64;
        for &p in pts {
            let r = ellipse_signed_distance(p, pr[0], pr[1], pr[2], pr[3], pr[4]).abs();
            tot += if r <= huber_delta {
                0.5 * r * r
            } else {
                huber_delta * (r - 0.5 * huber_delta)
            };
        }
        tot
    };

    let coord_eps = (diag * 1e-4).max(1e-3);
    let eps_step = [coord_eps, coord_eps, coord_eps, coord_eps, 1e-4];
    let mut cur_loss = huber_loss(params);
    if !cur_loss.is_finite() {
        return None;
    }
    let mut lam = 1e-2_f64;
    let center0 = Point::new(cx0, cy0);

    for _ in 0..16 {
        let mut h = [[0.0_f64; 5]; 5];
        let mut g = [0.0_f64; 5];
        for &p in pts {
            let r =
                ellipse_signed_distance(p, params[0], params[1], params[2], params[3], params[4]);
            let abs_r = r.abs();
            let w = if abs_r <= huber_delta {
                1.0
            } else {
                huber_delta / abs_r.max(1e-9)
            };
            let mut jac = [0.0_f64; 5];
            for k in 0..5 {
                let mut p1 = params;
                let mut p2 = params;
                p1[k] += eps_step[k];
                p2[k] -= eps_step[k];
                let d1 = ellipse_signed_distance(p, p1[0], p1[1], p1[2], p1[3], p1[4]);
                let d2 = ellipse_signed_distance(p, p2[0], p2[1], p2[2], p2[3], p2[4]);
                jac[k] = (d1 - d2) / (2.0 * eps_step[k]);
            }
            for i in 0..5 {
                g[i] += w * jac[i] * r;
                for j in 0..5 {
                    h[i][j] += w * jac[i] * jac[j];
                }
            }
        }
        for (i, row) in h.iter_mut().enumerate() {
            row[i] += lam * (row[i] + 1e-3);
        }
        let Some(step) = solve_5x5(h, [-g[0], -g[1], -g[2], -g[3], -g[4]]) else {
            lam = (lam * 4.0).min(1e6);
            continue;
        };
        let cand = [
            params[0] + step[0],
            params[1] + step[1],
            params[2] + step[2],
            params[3] + step[3],
            params[4] + step[4],
        ];
        if !cand.iter().all(|v| v.is_finite())
            || cand[2] < 4.0
            || cand[3] < 4.0
            || cand[2] > diag * 1.5
            || cand[3] > diag * 1.5
            || Point::new(cand[0], cand[1]).distance(center0) > diag
        {
            lam = (lam * 4.0).min(1e6);
            continue;
        }
        let cand_loss = huber_loss(cand);
        if cand_loss.is_finite() && cand_loss < cur_loss {
            let improved = cur_loss - cand_loss;
            params = cand;
            cur_loss = cand_loss;
            lam = (lam * 0.3).max(1e-6);
            if improved < 1e-6 {
                break;
            }
        } else {
            lam = (lam * 4.0).min(1e6);
        }
    }

    let [cx, cy, mut rx, mut ry, mut theta] = params;
    if !cx.is_finite()
        || !cy.is_finite()
        || !rx.is_finite()
        || !ry.is_finite()
        || !theta.is_finite()
    {
        return None;
    }
    if ry > rx {
        std::mem::swap(&mut rx, &mut ry);
        theta += PI * 0.5;
    }
    let mut angle_deg = theta.to_degrees().rem_euclid(180.0);
    if angle_deg > 90.0 {
        angle_deg -= 180.0;
    }
    if angle_deg <= -90.0 {
        angle_deg += 180.0;
    }

    let mut dists = Vec::with_capacity(pts.len());
    let mut sum_abs = 0.0_f64;
    let mut sum_sq = 0.0_f64;
    let mut sector_mask = 0_u16;
    for &p in pts {
        let d = ellipse_signed_distance(p, cx, cy, rx, ry, theta).abs();
        dists.push(d);
        sum_abs += d;
        sum_sq += d * d;
        let ang = (p.y - cy).atan2(p.x - cx);
        let sector = (((ang + PI) / std::f64::consts::TAU) * 16.0)
            .floor()
            .clamp(0.0, 15.0) as u32;
        sector_mask |= 1_u16 << sector;
    }
    dists.sort_by(f64::total_cmp);
    let p90_idx = (dists.len().saturating_sub(1) * 9) / 10;
    let p90 = dists.get(p90_idx).copied().unwrap_or(0.0);
    let rms = (sum_sq / n).sqrt();

    Some(EllipseFit {
        cx,
        cy,
        rx,
        ry,
        angle_deg,
        mean_err_diag: (sum_abs / n) / diag,
        rms_err_diag: rms / diag,
        p90_err_diag: p90 / diag,
        rms_err_minor: rms / ry.max(1.0),
        angular_coverage: f64::from(sector_mask.count_ones()) / 16.0,
    })
}

fn snap_right_angle(deg: f64) -> f64 {
    let mut a = (deg + 180.0).rem_euclid(360.0) - 180.0;
    for target in [-180.0, -90.0, 0.0, 90.0, 180.0] {
        if (a - target).abs() <= 9.0 {
            a = if (target - 180.0).abs() < 1e-6 || (target + 180.0).abs() < 1e-6 {
                0.0
            } else {
                target
            };
            break;
        }
    }
    a
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn sample(x: f64, y: f64) -> StrokeSample {
        StrokeSample {
            x,
            y,
            pressure: 0.5,
            tilt_x: 0.0,
            tilt_y: 0.0,
            rotation: 0.0,
            time_ms: 0.0,
        }
    }

    #[test]
    fn recognizes_circle_and_ellipse_cleanly() {
        let circle: Vec<StrokeSample> = (0..=48)
            .map(|i| {
                let a = std::f64::consts::TAU * (i as f64 / 48.0);
                sample(200.0 + 60.0 * a.cos(), 220.0 + 60.0 * a.sin())
            })
            .collect();
        let recognized = recognize_drawn_shape(&circle, Color::BLACK, 2.5, false)
            .expect("circle must recognize");
        assert_eq!(recognized.kind, ShapeKind::Ellipse);
        assert!(((recognized.x2 - recognized.x1) - 120.0).abs() < 6.0);
        assert!(((recognized.y2 - recognized.y1) - 120.0).abs() < 6.0);

        let ellipse: Vec<StrokeSample> = (0..=48)
            .map(|i| {
                let a = std::f64::consts::TAU * (i as f64 / 48.0);
                sample(300.0 + 110.0 * a.cos(), 300.0 + 45.0 * a.sin())
            })
            .collect();
        let recognized_e = recognize_drawn_shape(&ellipse, Color::BLACK, 2.5, false)
            .expect("ellipse must recognize");
        assert_eq!(recognized_e.kind, ShapeKind::Ellipse);
        assert!((recognized_e.x2 - recognized_e.x1) > (recognized_e.y2 - recognized_e.y1) * 1.8);
    }

    #[test]
    fn recognizes_rectangle_triangle_arrow_and_pentagon() {
        let mut rect = Vec::new();
        for i in 0..=10 {
            rect.push(sample(100.0 + i as f64 * 14.0, 100.0));
        }
        for i in 1..=10 {
            rect.push(sample(240.0, 100.0 + i as f64 * 9.0));
        }
        for i in 1..=10 {
            rect.push(sample(240.0 - i as f64 * 14.0, 190.0));
        }
        for i in 1..=10 {
            rect.push(sample(100.0, 190.0 - i as f64 * 9.0));
        }
        let res_rect = recognize_drawn_shape(&rect, Color::BLACK, 3.0, false).unwrap();
        assert_eq!(res_rect.kind, ShapeKind::Rectangle);

        let mut tri = Vec::new();
        let v = [
            (200.0, 100.0),
            (280.0, 220.0),
            (120.0, 220.0),
            (200.0, 100.0),
        ];
        for w in v.windows(2) {
            for s in 0..10 {
                let t = s as f64 / 10.0;
                tri.push(sample(
                    w[0].0 + (w[1].0 - w[0].0) * t,
                    w[0].1 + (w[1].1 - w[0].1) * t,
                ));
            }
        }
        tri.push(sample(200.0, 100.0));
        let res_tri = recognize_drawn_shape(&tri, Color::BLACK, 3.0, false).unwrap();
        assert_eq!(res_tri.kind, ShapeKind::Triangle);

        let mut arrow = Vec::new();
        for i in 0..=16 {
            arrow.push(sample(100.0 + i as f64 * 10.0, 300.0));
        }
        for i in 1..=5 {
            arrow.push(sample(260.0 - i as f64 * 6.0, 300.0 - i as f64 * 6.0));
        }
        let res_arrow = recognize_drawn_shape(&arrow, Color::BLACK, 3.0, false).unwrap();
        assert_eq!(res_arrow.kind, ShapeKind::Arrow);

        let mut pent = Vec::new();
        let verts: Vec<(f64, f64)> = (0..=5)
            .map(|i| {
                let a = -std::f64::consts::FRAC_PI_2 + std::f64::consts::TAU * (i as f64 / 5.0);
                (300.0 + 70.0 * a.cos(), 300.0 + 70.0 * a.sin())
            })
            .collect();
        for w in verts.windows(2) {
            for s in 0..8 {
                let t = s as f64 / 8.0;
                pent.push(sample(
                    w[0].0 + (w[1].0 - w[0].0) * t,
                    w[0].1 + (w[1].1 - w[0].1) * t,
                ));
            }
        }
        pent.push(sample(verts[0].0, verts[0].1));
        let res_poly = recognize_drawn_shape(&pent, Color::BLACK, 3.0, false).unwrap();
        assert_eq!(res_poly.kind, ShapeKind::Polygon);
        assert_eq!(res_poly.points.len(), 5);
    }

    #[test]
    fn rejects_ordinary_writing_and_hostile_nan() {
        let mut scribble = Vec::new();
        for i in 0..40 {
            let x = 100.0 + i as f64 * 6.0;
            let y = 200.0 + ((i as f64) * 0.9).sin() * 20.0;
            scribble.push(sample(x, y));
        }
        assert!(recognize_drawn_shape(&scribble, Color::BLACK, 2.0, false).is_none());

        let hostile = vec![sample(f64::NAN, f64::INFINITY); 12];
        assert!(recognize_drawn_shape(&hostile, Color::BLACK, 2.0, true).is_none());
    }

    #[test]
    fn straightens_irregular_open_and_closed_paths_without_collapsing_corners() {
        let open_vertices = [
            (100.0, 100.0),
            (100.0, 180.0),
            (150.0, 180.0),
            (150.0, 140.0),
            (210.0, 140.0),
            (250.0, 220.0),
        ];
        let straightened = straighten_drawn_polyline(&polyline_samples(&open_vertices, 8)).unwrap();
        assert_eq!(straightened.len(), open_vertices.len());
        for (sample, &(x, y)) in straightened.iter().zip(open_vertices.iter()) {
            assert!((sample.x - x).abs() < 1e-6);
            assert!((sample.y - y).abs() < 1e-6);
        }

        let closed_vertices = [
            (350.0, 100.0),
            (390.0, 100.0),
            (390.0, 135.0),
            (430.0, 135.0),
            (430.0, 95.0),
            (470.0, 95.0),
            (470.0, 180.0),
            (425.0, 180.0),
            (425.0, 220.0),
            (370.0, 220.0),
            (370.0, 175.0),
            (350.0, 175.0),
            (350.0, 100.0),
        ];
        let closed = straighten_drawn_polyline(&polyline_samples(&closed_vertices, 6)).unwrap();
        assert!(closed.len() >= 8);
        assert_eq!(
            closed.first().map(|sample| sample.point()),
            closed.last().map(|sample| sample.point())
        );

        // Gently bowed freehand straight line collapses cleanly to 2 endpoints without a spurious kink.
        let bowed_line: Vec<StrokeSample> = (0..=20)
            .map(|i| {
                let t = i as f64 / 20.0;
                sample(
                    100.0 + 150.0 * t,
                    200.0 + (t * std::f64::consts::PI).sin() * 6.5,
                )
            })
            .collect();
        let straight = straighten_drawn_polyline(&bowed_line).unwrap();
        assert_eq!(straight.len(), 2);

        // An intentional crisp corner (~45 deg) still preserves its intermediate vertex.
        let intentional_bend =
            polyline_samples(&[(100.0, 200.0), (180.0, 200.0), (240.0, 260.0)], 8);
        let bent = straighten_drawn_polyline(&intentional_bend).unwrap();
        assert_eq!(bent.len(), 3);
    }

    #[test]
    fn prioritizes_straight_line_for_crooked_or_oscillating_directional_strokes() {
        // 1. Moderately bowed directional stroke (15 pt bow across 200 pt) straightens to 2 points
        //    and is never misclassified as a closed shape or arrow.
        let bowed: Vec<StrokeSample> = (0..=30)
            .map(|i| {
                let t = i as f64 / 30.0;
                sample(
                    100.0 + 200.0 * t,
                    200.0 + (t * std::f64::consts::PI).sin() * 15.0,
                )
            })
            .collect();
        assert!(recognize_drawn_shape(&bowed, Color::BLACK, 3.0, false).is_none());
        let recognized_line = recognize_drawn_shape(&bowed, Color::BLACK, 3.0, true)
            .expect("bowed directional line should recognize as Line when include_line is true");
        assert_eq!(recognized_line.kind, ShapeKind::Line);
        assert_eq!(straighten_drawn_polyline(&bowed).unwrap().len(), 2);

        // 2. Continuous stroke with hand S-oscillation stays a single straight line.
        let s_wave: Vec<StrokeSample> = (0..=40)
            .map(|i| {
                let t = i as f64 / 40.0;
                sample(
                    100.0 + 240.0 * t,
                    200.0 + (t * std::f64::consts::TAU).sin() * 11.0,
                )
            })
            .collect();
        assert!(recognize_drawn_shape(&s_wave, Color::BLACK, 3.0, false).is_none());
        assert_eq!(
            recognize_drawn_shape(&s_wave, Color::BLACK, 3.0, true)
                .unwrap()
                .kind,
            ShapeKind::Line
        );
        assert_eq!(straighten_drawn_polyline(&s_wave).unwrap().len(), 2);

        // 3. Slight gradual hand drift (~18 deg) across a line of text collapses to one line.
        let mild_drift = polyline_samples(&[(100.0, 200.0), (175.0, 200.0), (245.0, 223.0)], 10);
        assert!(recognize_drawn_shape(&mild_drift, Color::BLACK, 3.0, false).is_none());
        assert_eq!(straighten_drawn_polyline(&mild_drift).unwrap().len(), 2);

        // 4. Short crooked diagonal stroke (~28 pt) must never trigger false shape closure.
        let short_diag: Vec<StrokeSample> = (0..=12)
            .map(|i| {
                let t = i as f64 / 12.0;
                sample(
                    100.0 + 20.0 * t,
                    100.0 + 20.0 * t + (t * std::f64::consts::PI).sin() * 2.5,
                )
            })
            .collect();
        assert!(recognize_drawn_shape(&short_diag, Color::BLACK, 3.0, false).is_none());
        assert_eq!(straighten_drawn_polyline(&short_diag).unwrap().len(), 2);

        // 5. Straight line with minor release tremor still snaps to a single straight line.
        let mut with_tremor: Vec<StrokeSample> = (0..=25)
            .map(|i| {
                let t = i as f64 / 25.0;
                sample(
                    100.0 + 200.0 * t,
                    200.0 + (t * std::f64::consts::PI).sin() * 4.0,
                )
            })
            .collect();
        with_tremor.push(sample(297.0, 203.0));
        with_tremor.push(sample(296.0, 204.0));
        assert!(recognize_drawn_shape(&with_tremor, Color::BLACK, 3.0, false).is_none());
        assert_eq!(straighten_drawn_polyline(&with_tremor).unwrap().len(), 2);

        // 6. Distinct curves (90 deg quarter arc) and sharp corners (wobbly L-shape) stay intact.
        let quarter_arc: Vec<StrokeSample> = (0..=24)
            .map(|i| {
                let a = std::f64::consts::FRAC_PI_2 * (i as f64 / 24.0);
                sample(200.0 + 100.0 * a.cos(), 200.0 + 100.0 * a.sin())
            })
            .collect();
        assert!(recognize_drawn_shape(&quarter_arc, Color::BLACK, 3.0, true).is_none());
        assert!(straighten_drawn_polyline(&quarter_arc).unwrap().len() >= 3);

        let mut wobbly_l: Vec<StrokeSample> = (0..=20)
            .map(|i| {
                let t = i as f64 / 20.0;
                sample(
                    100.0 + 140.0 * t,
                    200.0 + (t * std::f64::consts::PI).sin() * 9.0,
                )
            })
            .collect();
        for i in 1..=15 {
            wobbly_l.push(sample(240.0, 200.0 + 100.0 * (i as f64 / 15.0)));
        }
        assert_eq!(straighten_drawn_polyline(&wobbly_l).unwrap().len(), 3);
    }

    #[test]
    fn preserves_crisp_corner_with_short_final_segment() {
        let corner = polyline_samples(&[(100.0, 100.0), (300.0, 100.0), (314.142, 114.142)], 16);
        assert!(recognize_drawn_shape(&corner, Color::BLACK, 3.0, true).is_none());
        let vertices = straighten_drawn_polyline(&corner).unwrap();
        assert_eq!(vertices.len(), 3);
        assert!(
            vertices.iter().any(|sample| {
                (sample.x - 300.0).abs() < 0.11 && (sample.y - 100.0).abs() < 0.11
            })
        );
    }

    fn polyline_samples(verts: &[(f64, f64)], steps_per_edge: usize) -> Vec<StrokeSample> {
        let mut out = Vec::new();
        for w in verts.windows(2) {
            for s in 0..steps_per_edge {
                let t = s as f64 / steps_per_edge as f64;
                out.push(sample(
                    w[0].0 + (w[1].0 - w[0].0) * t,
                    w[0].1 + (w[1].1 - w[0].1) * t,
                ));
            }
        }
        if let Some(last) = verts.last() {
            out.push(sample(last.0, last.1));
        }
        out
    }

    #[test]
    fn recognizes_tilted_wobbly_small_gapped_overlapped_and_boxy_ovals_as_ellipse() {
        // 1. Tilted 2.2:1 oval (~20 deg)
        let theta = 20.0_f64.to_radians();
        let (st, ct) = theta.sin_cos();
        let tilted: Vec<StrokeSample> = (0..=56)
            .map(|i| {
                let a = std::f64::consts::TAU * (i as f64 / 56.0);
                let x = 88.0 * a.cos();
                let y = 40.0 * a.sin();
                sample(250.0 + x * ct - y * st, 250.0 + x * st + y * ct)
            })
            .collect();
        let res_tilted = recognize_drawn_shape(&tilted, Color::BLACK, 3.0, false)
            .expect("tilted oval should recognize");
        assert_eq!(res_tilted.kind, ShapeKind::Ellipse);
        assert!((res_tilted.angle_degrees.abs() - 20.0).abs() < 4.0);

        // 2. Wobbly / egg-shaped oval
        let egg: Vec<StrokeSample> = (0..=64)
            .map(|i| {
                let a = std::f64::consts::TAU * (i as f64 / 64.0);
                sample(
                    220.0 + (45.0 + 14.0 * a.sin()) * a.cos(),
                    220.0 + 95.0 * a.sin(),
                )
            })
            .collect();
        let res_egg = recognize_drawn_shape(&egg, Color::BLACK, 3.0, false)
            .expect("egg oval should recognize");
        assert_eq!(res_egg.kind, ShapeKind::Ellipse);

        // 3. Choppy 8-segment hand-drawn tilted oval (like a hand-drawn oval sampled coarsely)
        let oval_8gon = polyline_samples(
            &[
                (150.0, 40.0),
                (180.0, 30.0),
                (210.0, 60.0),
                (212.0, 115.0),
                (178.0, 190.0),
                (130.0, 210.0),
                (95.0, 180.0),
                (98.0, 118.0),
                (150.0, 40.0),
            ],
            6,
        );
        let res_8gon = recognize_drawn_shape(&oval_8gon, Color::BLACK, 4.0, false)
            .expect("8-segment tilted oval should recognize as Ellipse");
        assert_eq!(res_8gon.kind, ShapeKind::Ellipse);

        // 4. Small 50x28 oval
        let small_oval: Vec<StrokeSample> = (0..=40)
            .map(|i| {
                let a = std::f64::consts::TAU * (i as f64 / 40.0);
                sample(120.0 + 25.0 * a.cos(), 120.0 + 14.0 * a.sin())
            })
            .collect();
        let res_small = recognize_drawn_shape(&small_oval, Color::BLACK, 2.0, false)
            .expect("small oval should recognize");
        assert_eq!(res_small.kind, ShapeKind::Ellipse);

        // 5. Oval with 18% closing gap
        let gapped_oval: Vec<StrokeSample> = (0..=50)
            .map(|i| {
                let a = std::f64::consts::TAU * 0.82 * (i as f64 / 50.0);
                sample(200.0 + 90.0 * a.cos(), 200.0 + 42.0 * a.sin())
            })
            .collect();
        let res_gapped = recognize_drawn_shape(&gapped_oval, Color::BLACK, 2.5, false)
            .expect("gapped oval should recognize");
        assert_eq!(res_gapped.kind, ShapeKind::Ellipse);

        // 6. Oval with 20% overshoot overlap
        let overlapped_oval: Vec<StrokeSample> = (0..=70)
            .map(|i| {
                let a = std::f64::consts::TAU * 1.20 * (i as f64 / 70.0);
                sample(200.0 + 90.0 * a.cos(), 200.0 + 42.0 * a.sin())
            })
            .collect();
        let res_overlap = recognize_drawn_shape(&overlapped_oval, Color::BLACK, 2.5, false)
            .expect("overlapped oval should recognize");
        assert_eq!(res_overlap.kind, ShapeKind::Ellipse);

        // 7. Boxy superellipse (p = 2.5)
        let superellipse: Vec<StrokeSample> = (0..=64)
            .map(|i| {
                let t = std::f64::consts::TAU * (i as f64 / 64.0);
                let ct = t.cos();
                let st = t.sin();
                let x = 90.0 * ct.abs().powf(2.0 / 2.5) * ct.signum();
                let y = 45.0 * st.abs().powf(2.0 / 2.5) * st.signum();
                sample(200.0 + x, 200.0 + y)
            })
            .collect();
        let res_super = recognize_drawn_shape(&superellipse, Color::BLACK, 2.5, false)
            .expect("boxy superellipse should recognize as Ellipse");
        assert_eq!(res_super.kind, ShapeKind::Ellipse);

        // 8. Upright vertical oval stays axis-aligned with angle_degrees == 0 and height > width
        let vert_oval: Vec<StrokeSample> = (0..=48)
            .map(|i| {
                let a = std::f64::consts::TAU * (i as f64 / 48.0);
                sample(220.0 + 40.0 * a.cos(), 220.0 + 95.0 * a.sin())
            })
            .collect();
        let res_vert = recognize_drawn_shape(&vert_oval, Color::BLACK, 2.5, false)
            .expect("vertical oval should recognize");
        assert_eq!(res_vert.kind, ShapeKind::Ellipse);
        assert_eq!(res_vert.angle_degrees, 0.0);
        assert!((res_vert.y2 - res_vert.y1) > (res_vert.x2 - res_vert.x1) * 1.8);

        // 9. Open C-arc (60% of circle) must NOT close into an ellipse
        let c_arc: Vec<StrokeSample> = (0..=40)
            .map(|i| {
                let a = std::f64::consts::TAU * 0.60 * (i as f64 / 40.0);
                sample(200.0 + 70.0 * a.cos(), 200.0 + 70.0 * a.sin())
            })
            .collect();
        assert!(recognize_drawn_shape(&c_arc, Color::BLACK, 2.5, false).is_none());
    }

    #[test]
    fn recognizes_straight_edged_shapes_with_subtle_default_corner_curve() {
        // Hand-drawn rectangle with mid-edge start/end kink and slightly bowed sides
        let hand_rect = polyline_samples(
            &[
                (170.0, 100.0),
                (240.0, 101.0),
                (243.0, 145.0),
                (239.0, 190.0),
                (170.0, 193.0),
                (101.0, 189.0),
                (98.0, 145.0),
                (100.0, 100.0),
                (164.0, 106.0),
            ],
            8,
        );
        let res_rect = recognize_drawn_shape(&hand_rect, Color::BLACK, 3.0, false)
            .expect("hand-drawn rect should recognize");
        assert_eq!(res_rect.kind, ShapeKind::Rectangle);
        assert!(
            (3.0..=12.0).contains(&res_rect.curve),
            "expected subtle default corner curve, got {}",
            res_rect.curve
        );

        let res_thick_rect = recognize_drawn_shape(&hand_rect, Color::BLACK, 12.0, false)
            .expect("thick hand-drawn rect should recognize");
        assert_eq!(res_thick_rect.kind, ShapeKind::Rectangle);
        assert!(
            res_thick_rect.curve > res_rect.curve && res_thick_rect.curve <= 12.0,
            "expected thicker pen to scale default corner curve up gently, got {}",
            res_thick_rect.curve
        );

        // Triangle
        let tri = polyline_samples(
            &[
                (200.0, 100.0),
                (280.0, 220.0),
                (120.0, 220.0),
                (200.0, 100.0),
            ],
            10,
        );
        let res_tri = recognize_drawn_shape(&tri, Color::BLACK, 3.0, false)
            .expect("triangle should recognize");
        assert_eq!(res_tri.kind, ShapeKind::Triangle);
        assert!((3.0..=12.0).contains(&res_tri.curve));

        // Hexagon
        let hex_verts: Vec<(f64, f64)> = (0..=6)
            .map(|i| {
                let a = std::f64::consts::TAU * (i as f64 / 6.0);
                (260.0 + 75.0 * a.cos(), 260.0 + 75.0 * a.sin())
            })
            .collect();
        let hex = polyline_samples(&hex_verts, 8);
        let res_hex = recognize_drawn_shape(&hex, Color::BLACK, 3.0, false)
            .expect("hexagon should recognize");
        assert_eq!(res_hex.kind, ShapeKind::Polygon);
        assert_eq!(res_hex.points.len(), 6);
        assert!((3.0..=12.0).contains(&res_hex.curve));

        // Concave 5-point star
        let star_verts: Vec<(f64, f64)> = (0..=10)
            .map(|i| {
                let r = if i % 2 == 0 { 80.0 } else { 32.0 };
                let a = -std::f64::consts::FRAC_PI_2 + std::f64::consts::TAU * (i as f64 / 10.0);
                (260.0 + r * a.cos(), 260.0 + r * a.sin())
            })
            .collect();
        let star = polyline_samples(&star_verts, 6);
        let res_star =
            recognize_drawn_shape(&star, Color::BLACK, 3.0, false).expect("star should recognize");
        assert_eq!(res_star.kind, ShapeKind::Polygon);
        assert_eq!(res_star.points.len(), 10);
        assert!((3.0..=12.0).contains(&res_star.curve));

        // Open 3-segment polyline -> open Polygon with default corner curve ~6.0 and unclosed path
        let open_bracket = polyline_samples(
            &[
                (100.0, 320.0),
                (120.0, 100.0),
                (280.0, 50.0),
                (290.0, 270.0),
            ],
            10,
        );
        let res_open = recognize_open_polyline_shape(&open_bracket, Color::BLACK, 3.0)
            .expect("open 3-segment polyline should recognize as open Polygon");
        assert_eq!(res_open.kind, ShapeKind::Polygon);
        assert!(res_open.open);
        assert!(!res_open.is_closed());
        assert_eq!(res_open.points.len(), 4);
        assert_eq!(res_open.curve, GeometricShape::DEFAULT_SOFT_CORNER_CURVE);
        assert!(
            res_open
                .path_segments()
                .first()
                .is_some_and(|(_, closed)| !*closed)
        );
    }

    #[test]
    fn builds_fillable_closed_polygon_for_irregular_custom_shapes_and_rejects_self_crossing() {
        let custom_e = [
            (350.0, 100.0),
            (390.0, 100.0),
            (390.0, 135.0),
            (430.0, 135.0),
            (430.0, 95.0),
            (470.0, 95.0),
            (470.0, 180.0),
            (425.0, 180.0),
            (425.0, 220.0),
            (370.0, 220.0),
            (370.0, 175.0),
            (350.0, 175.0),
            (350.0, 100.0),
        ];
        let samples = polyline_samples(&custom_e, 6);
        let (vertices, is_closed) =
            straighten_drawn_polyline_with_closure(&samples).expect("straightened custom polygon");
        assert!(is_closed);
        let corners: Vec<Point> = vertices.iter().map(|s| s.point()).collect();
        let shape = build_closed_polygon_shape(&corners, Color::from_rgba8(20, 90, 240, 255), 3.0)
            .expect("simple closed irregular polygon must build as closed GeometricShape");
        assert_eq!(shape.kind, ShapeKind::Polygon);
        assert!(!shape.open);
        assert!(shape.is_closed());
        assert_eq!(shape.points.len(), custom_e.len() - 1);
        assert!(
            shape
                .path_segments()
                .first()
                .is_some_and(|(_, closed)| *closed)
        );

        let figure_eight: Vec<Point> = (0..=16)
            .map(|i| {
                let a = i as f64 / 16.0 * std::f64::consts::TAU;
                Point::new(260.0 + 70.0 * (2.0 * a).sin(), 260.0 + 55.0 * a.cos())
            })
            .collect();
        assert!(
            build_closed_polygon_shape(&figure_eight, Color::BLACK, 2.5).is_none(),
            "self-crossing closed loops must not become filled polygons"
        );
    }
}

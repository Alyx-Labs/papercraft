//! Pure, deterministic page-coordinate grid snapping and smart alignment guide solver.

use egui::{Color32, Pos2, Rect, Shape, Stroke, pos2};
use papercraft_doc::{Document, PaperTemplate, ShapeKind, paper_template_geometry};
use papercraft_geom::{Affine2, Point};

use crate::theme::Tokens;

const ALIGN_THRESHOLD_SCREEN_PX: f64 = 8.0;
const GRID_THRESHOLD_SCREEN_PX: f64 = 7.0;
const COORD_MATCH_EPS: f64 = 0.5;
const GRID_GUIDE_EXTEND: f64 = 18.0;
const ALIGN_GUIDE_EXTEND: f64 = 12.0;

/// Axis-aligned rectangle in page coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PageRect {
    pub min_x: f64,
    pub min_y: f64,
    pub max_x: f64,
    pub max_y: f64,
}

impl PageRect {
    /// Builds a normalized `PageRect` from arbitrary finite coordinates.
    #[must_use]
    pub fn from_min_max(x1: f64, y1: f64, x2: f64, y2: f64) -> Option<Self> {
        if !x1.is_finite() || !y1.is_finite() || !x2.is_finite() || !y2.is_finite() {
            return None;
        }
        Some(Self {
            min_x: x1.min(x2),
            min_y: y1.min(y2),
            max_x: x1.max(x2),
            max_y: y1.max(y2),
        })
    }

    /// Reconstructs a `PageRect` from `[min_x, min_y, max_x, max_y]`.
    #[must_use]
    pub fn from_array(bounds: [f64; 4]) -> Option<Self> {
        Self::from_min_max(bounds[0], bounds[1], bounds[2], bounds[3])
    }

    /// Serializes bounds as `[min_x, min_y, max_x, max_y]`.
    #[must_use]
    pub const fn to_array(self) -> [f64; 4] {
        [self.min_x, self.min_y, self.max_x, self.max_y]
    }

    /// Returns `true` when all bounds are finite and non-inverted.
    #[must_use]
    pub fn is_valid(self) -> bool {
        self.min_x.is_finite()
            && self.min_y.is_finite()
            && self.max_x.is_finite()
            && self.max_y.is_finite()
            && self.max_x >= self.min_x
            && self.max_y >= self.min_y
    }

    #[must_use]
    pub fn center_x(self) -> f64 {
        (self.min_x + self.max_x) * 0.5
    }

    #[must_use]
    pub fn center_y(self) -> f64 {
        (self.min_y + self.max_y) * 0.5
    }

    #[must_use]
    pub fn width(self) -> f64 {
        (self.max_x - self.min_x).max(0.0)
    }

    #[must_use]
    pub fn height(self) -> f64 {
        (self.max_y - self.min_y).max(0.0)
    }

    #[must_use]
    pub fn translate(self, dx: f64, dy: f64) -> Self {
        Self {
            min_x: self.min_x + dx,
            min_y: self.min_y + dy,
            max_x: self.max_x + dx,
            max_y: self.max_y + dy,
        }
    }

    /// Returns the union of `self` and `other`.
    #[must_use]
    pub fn union(self, other: Self) -> Self {
        Self {
            min_x: self.min_x.min(other.min_x),
            min_y: self.min_y.min(other.min_y),
            max_x: self.max_x.max(other.max_x),
            max_y: self.max_y.max(other.max_y),
        }
    }
}

/// Visual style category for an active snap guide.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnapGuideKind {
    Alignment,
    Grid,
}

/// A rendered snap guide segment in page coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SnapGuideLine {
    Vertical {
        x: f64,
        y_start: f64,
        y_end: f64,
        kind: SnapGuideKind,
    },
    Horizontal {
        y: f64,
        x_start: f64,
        x_end: f64,
        kind: SnapGuideKind,
    },
}

/// Active snap guide lines and anchor points produced during a drag.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ActiveSnapGuides {
    pub lines: Vec<SnapGuideLine>,
    pub points: Vec<[f64; 2]>,
    pub point_kinds: Vec<SnapGuideKind>,
}

impl ActiveSnapGuides {
    /// Clears all active snap guides and anchor markers.
    pub fn clear(&mut self) {
        self.lines.clear();
        self.points.clear();
        self.point_kinds.clear();
    }

    /// Returns `true` when there are no visible guides or markers.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.lines.is_empty() && self.points.is_empty()
    }

    fn push_point(&mut self, pos: [f64; 2], kind: SnapGuideKind) {
        if pos[0].is_finite() && pos[1].is_finite() {
            self.points.push(pos);
            self.point_kinds.push(kind);
        }
    }
}

/// Single-axis alignment target coordinate and its cross-axis span in page coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AxisTarget {
    pub coord: f64,
    pub span_min: f64,
    pub span_max: f64,
}

/// Precomputed X and Y alignment candidates collected from page boundaries and sibling objects.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AlignmentTargets {
    pub x_targets: Vec<AxisTarget>,
    pub y_targets: Vec<AxisTarget>,
}

/// Shared paper grid, sibling alignment targets, enabled toggles, and zoom for snap queries.
#[derive(Clone, Copy, Debug)]
pub struct SnapContext<'a> {
    pub grid: &'a PaperSnapGrid,
    pub targets: &'a AlignmentTargets,
    pub snap_grid: bool,
    pub snap_align: bool,
    pub zoom: f32,
}

/// Parameters describing an active selection resize drag for [`snap_resize_scale`].
#[derive(Clone, Copy, Debug)]
pub struct ResizeSnapSpec {
    pub start_bounds: PageRect,
    pub pivot_page: Point,
    pub target_scale: [f64; 2],
    pub sign: [f32; 2],
    pub resize_x: bool,
    pub resize_y: bool,
    pub constrained: bool,
    pub min_scale: f64,
}

/// Regular step and explicit ruling coordinates extracted from the active page paper template.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PaperSnapGrid {
    pub page_w: f64,
    pub page_h: f64,
    pub x_origin: f64,
    pub x_step: f64,
    pub x_range: Option<(f64, f64)>,
    pub y_origin: f64,
    pub y_step: f64,
    pub y_range: Option<(f64, f64)>,
    pub x_lines: Vec<f64>,
    pub y_lines: Vec<f64>,
}

#[derive(Clone, Copy)]
struct AxisGridSpec<'a> {
    origin: f64,
    step: f64,
    range: Option<(f64, f64)>,
    explicit: &'a [f64],
}

#[derive(Clone, Copy, Debug)]
struct AxisSnapMatch {
    target_coord: f64,
    delta: f64,
    kind: SnapGuideKind,
    raw_dist: f64,
}

fn push_unique_sorted_coord(lines: &mut Vec<f64>, coord: f64, max_limit: f64) {
    if coord.is_finite() && coord >= -0.01 && coord <= max_limit + 0.01 {
        lines.push(coord.clamp(0.0, max_limit));
    }
}

fn finalize_sorted_lines(lines: &mut Vec<f64>) {
    lines.sort_by(|a, b| a.total_cmp(b));
    let mut write = 0usize;
    for read in 0..lines.len() {
        let val = lines[read];
        if write == 0 || (val - lines[write - 1]).abs() > 0.1 {
            lines[write] = val;
            write += 1;
        }
    }
    lines.truncate(write);
}

/// Computes the exact paper grid and ruling snap coordinates matching `doc`'s active page.
#[must_use]
pub fn paper_snap_grid(doc: &Document) -> PaperSnapGrid {
    let w = f64::from(doc.width.max(1));
    let h = f64::from(doc.height.max(1));
    let mut x_lines = vec![0.0, w];
    let mut y_lines = vec![0.0, h];

    let x_origin = 0.0;
    let mut x_step = 24.0;
    let x_range = None;
    let mut y_origin = 0.0;
    let mut y_step = 24.0;
    let mut y_range = None;

    if doc.pdf_backdrop.is_none() && doc.custom_image_backdrop.is_none() {
        match doc.paper_template {
            PaperTemplate::Blank | PaperTemplate::Grid | PaperTemplate::Dotted => {}
            PaperTemplate::RuledNarrow => {
                push_unique_sorted_coord(&mut x_lines, 112.0, w);
                y_origin = 96.0;
                y_step = 24.0;
                if h >= 144.0 {
                    y_range = Some((96.0, h - 48.0));
                }
            }
            PaperTemplate::RuledWide => {
                push_unique_sorted_coord(&mut x_lines, 112.0, w);
                x_step = 34.0;
                y_origin = 96.0;
                y_step = 34.0;
                if h >= 144.0 {
                    y_range = Some((96.0, h - 48.0));
                }
            }
            PaperTemplate::Cornell => {
                let header_y = 110.0_f64.min(h * 0.25);
                let footer_y = (h - 200.0).max(header_y + 60.0);
                let cue_x = 280.0_f64.min(w / 3.0);
                push_unique_sorted_coord(&mut x_lines, cue_x, w);
                push_unique_sorted_coord(&mut x_lines, cue_x + 12.0, w);
                push_unique_sorted_coord(&mut y_lines, header_y, h);
                push_unique_sorted_coord(&mut y_lines, footer_y, h);
                x_step = 28.0;
                y_origin = header_y + 28.0;
                y_step = 28.0;
                if footer_y - 14.0 >= y_origin {
                    y_range = Some((y_origin, footer_y - 14.0));
                }
            }
            PaperTemplate::Isometric => {
                let side = 36.0_f64;
                x_step = side * 3.0_f64.sqrt() * 0.5;
                y_step = side * 0.5;
            }
            PaperTemplate::RuledPlain => {
                let top_y = (h * 0.06).clamp(32.0, 96.0).min(h * 0.25);
                x_step = 38.0;
                y_origin = top_y;
                y_step = 38.0;
                if h >= top_y + 20.0 {
                    y_range = Some((top_y, h - 20.0));
                }
            }
            PaperTemplate::EngineeringGrid => {
                x_step = 20.0;
                y_step = 20.0;
            }
            PaperTemplate::CrossGrid => {
                x_step = 40.0;
                y_step = 40.0;
            }
            PaperTemplate::CoordinateGrid => {
                let step = 32.0_f64;
                x_step = step;
                y_step = step;
                if w >= step * 2.0 && h >= step * 2.0 {
                    let cx = ((w * 0.5) / step).round() * step;
                    let cy = ((h * 0.5) / step).round() * step;
                    push_unique_sorted_coord(&mut x_lines, cx.clamp(step, w - step), w);
                    push_unique_sorted_coord(&mut y_lines, cy.clamp(step, h - step), h);
                }
            }
            PaperTemplate::HexGrid => {
                let r = 28.0_f64;
                x_step = r * 3.0_f64.sqrt() * 0.5;
                y_step = r * 0.5;
            }
            PaperTemplate::MusicStaff
            | PaperTemplate::WeeklyPlanner
            | PaperTemplate::MonthlyPlanner
            | PaperTemplate::Checklist
            | PaperTemplate::MeetingNotes
            | PaperTemplate::CornellGrid
            | PaperTemplate::TwoColumn
            | PaperTemplate::HandwritingGuide
            | PaperTemplate::CharacterGrid
            | PaperTemplate::DailyPlanner
            | PaperTemplate::HabitTracker
            | PaperTemplate::PriorityMatrix
            | PaperTemplate::KanbanBoard
            | PaperTemplate::GuitarTab
            | PaperTemplate::Storyboard => {
                let geom = paper_template_geometry(doc.width, doc.height, doc.paper_template);
                for line in &geom.lines {
                    if (line.x1 - line.x2).abs() < 0.1 {
                        push_unique_sorted_coord(&mut x_lines, f64::from(line.x1), w);
                    }
                    if (line.y1 - line.y2).abs() < 0.1 {
                        push_unique_sorted_coord(&mut y_lines, f64::from(line.y1), h);
                    }
                }
            }
        }
    }

    finalize_sorted_lines(&mut x_lines);
    finalize_sorted_lines(&mut y_lines);

    PaperSnapGrid {
        page_w: w,
        page_h: h,
        x_origin,
        x_step,
        x_range,
        y_origin,
        y_step,
        y_range,
        x_lines,
        y_lines,
    }
}

fn zoom_thresholds(zoom: f32, step: f64) -> (f64, f64, f64) {
    let safe_zoom = if zoom.is_finite() {
        f64::from(zoom).max(0.1)
    } else {
        1.0
    };
    let safe_step = if step.is_finite() && step > 1.0 {
        step
    } else {
        24.0
    };
    let align_thresh = (ALIGN_THRESHOLD_SCREEN_PX / safe_zoom).clamp(1.0, 24.0);
    let grid_thresh =
        (GRID_THRESHOLD_SCREEN_PX / safe_zoom).clamp(1.0, (safe_step * 0.42).max(1.0));
    let align_bias = (1.0 / safe_zoom).clamp(0.25, 3.0);
    (align_thresh, grid_thresh, align_bias)
}

fn nearest_grid_line(coord: f64, spec: AxisGridSpec<'_>) -> Option<f64> {
    if !coord.is_finite() {
        return None;
    }
    let mut best: Option<(f64, f64)> = None;
    if spec.step.is_finite() && spec.step > 1e-3 {
        let mut k = ((coord - spec.origin) / spec.step).round();
        if let Some((min_v, max_v)) = spec.range {
            let k_min = ((min_v - spec.origin) / spec.step).ceil();
            let k_max = ((max_v - spec.origin) / spec.step).floor();
            if k_min <= k_max {
                k = k.clamp(k_min, k_max);
                let snapped = spec.origin + k * spec.step;
                let dist = (snapped - coord).abs();
                best = Some((dist, snapped));
            }
        } else {
            let snapped = spec.origin + k * spec.step;
            let dist = (snapped - coord).abs();
            best = Some((dist, snapped));
        }
    }
    for &line in spec.explicit {
        if !line.is_finite() {
            continue;
        }
        let dist = (line - coord).abs();
        if best.is_none_or(|(best_dist, _)| dist < best_dist) {
            best = Some((dist, line));
        }
    }
    best.map(|(_, target)| target)
}

fn best_axis_snap(
    anchors: &[f64],
    targets: &[AxisTarget],
    grid_spec: AxisGridSpec<'_>,
    snap_grid: bool,
    snap_align: bool,
    zoom: f32,
) -> Option<AxisSnapMatch> {
    if !snap_grid && !snap_align {
        return None;
    }
    let (align_thresh, grid_thresh, align_bias) = zoom_thresholds(zoom, grid_spec.step);
    let mut best: Option<(f64, AxisSnapMatch)> = None;

    for &anchor in anchors {
        if !anchor.is_finite() {
            continue;
        }
        if snap_align {
            for target in targets {
                if !target.coord.is_finite() {
                    continue;
                }
                let raw_dist = (target.coord - anchor).abs();
                if raw_dist <= align_thresh {
                    let score = (raw_dist - align_bias).max(0.0);
                    if best.is_none_or(|(best_score, _)| score < best_score) {
                        best = Some((
                            score,
                            AxisSnapMatch {
                                target_coord: target.coord,
                                delta: target.coord - anchor,
                                kind: SnapGuideKind::Alignment,
                                raw_dist,
                            },
                        ));
                    }
                }
            }
        }
        if snap_grid && let Some(grid_coord) = nearest_grid_line(anchor, grid_spec) {
            let raw_dist = (grid_coord - anchor).abs();
            if raw_dist <= grid_thresh && best.is_none_or(|(best_score, _)| raw_dist < best_score) {
                best = Some((
                    raw_dist,
                    AxisSnapMatch {
                        target_coord: grid_coord,
                        delta: grid_coord - anchor,
                        kind: SnapGuideKind::Grid,
                        raw_dist,
                    },
                ));
            }
        }
    }
    best.map(|(_, m)| m)
}

fn push_axis_guide(
    guides: &mut ActiveSnapGuides,
    vertical: bool,
    coord: f64,
    kind: SnapGuideKind,
    obj_span: (f64, f64),
    targets: &[AxisTarget],
    page_cross_max: f64,
) {
    let (obj_span_min, obj_span_max) = obj_span;
    if !coord.is_finite() || !obj_span_min.is_finite() || !obj_span_max.is_finite() {
        return;
    }
    let (mut span_min, mut span_max) = (obj_span_min, obj_span_max);
    let mut has_target_span = false;
    if kind == SnapGuideKind::Alignment {
        for t in targets {
            if (t.coord - coord).abs() <= COORD_MATCH_EPS
                && t.span_min.is_finite()
                && t.span_max.is_finite()
            {
                span_min = span_min.min(t.span_min);
                span_max = span_max.max(t.span_max);
                has_target_span = true;
            }
        }
    }
    let pad = if kind == SnapGuideKind::Alignment && has_target_span {
        ALIGN_GUIDE_EXTEND
    } else {
        GRID_GUIDE_EXTEND
    };
    let start = (span_min - pad).clamp(0.0, page_cross_max);
    let end = (span_max + pad).clamp(0.0, page_cross_max);
    if vertical {
        guides.lines.push(SnapGuideLine::Vertical {
            x: coord,
            y_start: start,
            y_end: end,
            kind,
        });
    } else {
        guides.lines.push(SnapGuideLine::Horizontal {
            y: coord,
            x_start: start,
            x_end: end,
            kind,
        });
    }
}

fn grid_x_spec(grid: &PaperSnapGrid) -> AxisGridSpec<'_> {
    AxisGridSpec {
        origin: grid.x_origin,
        step: grid.x_step,
        range: grid.x_range,
        explicit: &grid.x_lines,
    }
}

fn grid_y_spec(grid: &PaperSnapGrid) -> AxisGridSpec<'_> {
    AxisGridSpec {
        origin: grid.y_origin,
        step: grid.y_step,
        range: grid.y_range,
        explicit: &grid.y_lines,
    }
}

/// Snaps a moving bounding box (`cand`) against the paper grid and alignment targets.
///
/// Returns `(delta_x, delta_y, guides)` to apply to `cand`.
#[must_use]
pub fn snap_move_rect(cand: PageRect, ctx: SnapContext<'_>) -> (f64, f64, ActiveSnapGuides) {
    let mut guides = ActiveSnapGuides::default();
    if !cand.is_valid() || (!ctx.snap_grid && !ctx.snap_align) {
        return (0.0, 0.0, guides);
    }

    let x_anchors = [cand.min_x, cand.center_x(), cand.max_x];
    let y_anchors = [cand.min_y, cand.center_y(), cand.max_y];

    let x_match = best_axis_snap(
        &x_anchors,
        &ctx.targets.x_targets,
        grid_x_spec(ctx.grid),
        ctx.snap_grid,
        ctx.snap_align,
        ctx.zoom,
    );
    let y_match = best_axis_snap(
        &y_anchors,
        &ctx.targets.y_targets,
        grid_y_spec(ctx.grid),
        ctx.snap_grid,
        ctx.snap_align,
        ctx.zoom,
    );

    let dx = x_match.map_or(0.0, |m| m.delta);
    let dy = y_match.map_or(0.0, |m| m.delta);
    let snapped = cand.translate(dx, dy);

    if let Some(xm) = x_match {
        push_axis_guide(
            &mut guides,
            true,
            xm.target_coord,
            xm.kind,
            (snapped.min_y, snapped.max_y),
            &ctx.targets.x_targets,
            ctx.grid.page_h,
        );
        guides.push_point([xm.target_coord, snapped.center_y()], xm.kind);
    }
    if let Some(ym) = y_match {
        push_axis_guide(
            &mut guides,
            false,
            ym.target_coord,
            ym.kind,
            (snapped.min_x, snapped.max_x),
            &ctx.targets.y_targets,
            ctx.grid.page_w,
        );
        guides.push_point([snapped.center_x(), ym.target_coord], ym.kind);
    }

    (dx, dy, guides)
}

/// Snaps a single 2D point independently along X and Y.
#[must_use]
pub fn snap_point(pt: [f64; 2], ctx: SnapContext<'_>) -> ([f64; 2], ActiveSnapGuides) {
    let mut guides = ActiveSnapGuides::default();
    if !pt[0].is_finite() || !pt[1].is_finite() || (!ctx.snap_grid && !ctx.snap_align) {
        return (pt, guides);
    }
    let x_match = best_axis_snap(
        &[pt[0]],
        &ctx.targets.x_targets,
        grid_x_spec(ctx.grid),
        ctx.snap_grid,
        ctx.snap_align,
        ctx.zoom,
    );
    let y_match = best_axis_snap(
        &[pt[1]],
        &ctx.targets.y_targets,
        grid_y_spec(ctx.grid),
        ctx.snap_grid,
        ctx.snap_align,
        ctx.zoom,
    );
    let sx = x_match.map_or(pt[0], |m| m.target_coord);
    let sy = y_match.map_or(pt[1], |m| m.target_coord);

    if let Some(xm) = x_match {
        push_axis_guide(
            &mut guides,
            true,
            sx,
            xm.kind,
            (sy, sy),
            &ctx.targets.x_targets,
            ctx.grid.page_h,
        );
    }
    if let Some(ym) = y_match {
        push_axis_guide(
            &mut guides,
            false,
            sy,
            ym.kind,
            (sx, sx),
            &ctx.targets.y_targets,
            ctx.grid.page_w,
        );
    }
    if let Some(xm) = x_match {
        guides.push_point([sx, sy], xm.kind);
    } else if let Some(ym) = y_match {
        guides.push_point([sx, sy], ym.kind);
    }

    ([sx, sy], guides)
}

/// Snaps a dragged shape's `raw_end` relative to `start`, including self-axis leveling for lines/arrows
/// and center alignment for closed shapes.
#[must_use]
pub fn snap_shape_endpoint(
    kind: ShapeKind,
    start: [f64; 2],
    raw_end: [f64; 2],
    ctx: SnapContext<'_>,
) -> ([f64; 2], ActiveSnapGuides) {
    let mut guides = ActiveSnapGuides::default();
    if !start[0].is_finite()
        || !start[1].is_finite()
        || !raw_end[0].is_finite()
        || !raw_end[1].is_finite()
        || (!ctx.snap_grid && !ctx.snap_align)
    {
        return (raw_end, guides);
    }

    let is_line = matches!(kind, ShapeKind::Line | ShapeKind::Arrow);
    let x_match = {
        let direct = best_axis_snap(
            &[raw_end[0]],
            &ctx.targets.x_targets,
            grid_x_spec(ctx.grid),
            ctx.snap_grid,
            ctx.snap_align,
            ctx.zoom,
        );
        let mut chosen =
            direct.map(|m| (m.target_coord, m.target_coord, m.kind, m.raw_dist, false));
        if ctx.snap_align && is_line {
            let self_dist = (start[0] - raw_end[0]).abs();
            let (align_thresh, _, _) = zoom_thresholds(ctx.zoom, ctx.grid.x_step);
            if self_dist <= align_thresh
                && chosen.is_none_or(|(_, _, _, best_d, _)| self_dist < best_d)
            {
                chosen = Some((
                    start[0],
                    start[0],
                    SnapGuideKind::Alignment,
                    self_dist,
                    false,
                ));
            }
        }
        if ctx.snap_align && !is_line {
            let cand_cx = (start[0] + raw_end[0]) * 0.5;
            if let Some(center_m) = best_axis_snap(
                &[cand_cx],
                &ctx.targets.x_targets,
                grid_x_spec(ctx.grid),
                false,
                true,
                ctx.zoom,
            ) {
                let end_from_center = 2.0 * center_m.target_coord - start[0];
                let end_dist = (end_from_center - raw_end[0]).abs();
                if chosen.is_none_or(|(_, _, _, best_d, _)| end_dist < best_d) {
                    chosen = Some((
                        end_from_center,
                        center_m.target_coord,
                        SnapGuideKind::Alignment,
                        end_dist,
                        true,
                    ));
                }
            }
        }
        chosen
    };

    let y_match = {
        let direct = best_axis_snap(
            &[raw_end[1]],
            &ctx.targets.y_targets,
            grid_y_spec(ctx.grid),
            ctx.snap_grid,
            ctx.snap_align,
            ctx.zoom,
        );
        let mut chosen =
            direct.map(|m| (m.target_coord, m.target_coord, m.kind, m.raw_dist, false));
        if ctx.snap_align && is_line {
            let self_dist = (start[1] - raw_end[1]).abs();
            let (align_thresh, _, _) = zoom_thresholds(ctx.zoom, ctx.grid.y_step);
            if self_dist <= align_thresh
                && chosen.is_none_or(|(_, _, _, best_d, _)| self_dist < best_d)
            {
                chosen = Some((
                    start[1],
                    start[1],
                    SnapGuideKind::Alignment,
                    self_dist,
                    false,
                ));
            }
        }
        if ctx.snap_align && !is_line {
            let cand_cy = (start[1] + raw_end[1]) * 0.5;
            if let Some(center_m) = best_axis_snap(
                &[cand_cy],
                &ctx.targets.y_targets,
                grid_y_spec(ctx.grid),
                false,
                true,
                ctx.zoom,
            ) {
                let end_from_center = 2.0 * center_m.target_coord - start[1];
                let end_dist = (end_from_center - raw_end[1]).abs();
                if chosen.is_none_or(|(_, _, _, best_d, _)| end_dist < best_d) {
                    chosen = Some((
                        end_from_center,
                        center_m.target_coord,
                        SnapGuideKind::Alignment,
                        end_dist,
                        true,
                    ));
                }
            }
        }
        chosen
    };

    let sx = x_match.map_or(raw_end[0], |(end_x, _, _, _, _)| end_x);
    let sy = y_match.map_or(raw_end[1], |(end_y, _, _, _, _)| end_y);
    let span_x_min = start[0].min(sx);
    let span_x_max = start[0].max(sx);
    let span_y_min = start[1].min(sy);
    let span_y_max = start[1].max(sy);

    if let Some((_, guide_x, kind, _, is_center)) = x_match {
        push_axis_guide(
            &mut guides,
            true,
            guide_x,
            kind,
            (span_y_min, span_y_max),
            &ctx.targets.x_targets,
            ctx.grid.page_h,
        );
        let anchor_y = if is_center { (start[1] + sy) * 0.5 } else { sy };
        guides.push_point([guide_x, anchor_y], kind);
    }
    if let Some((_, guide_y, kind, _, is_center)) = y_match {
        push_axis_guide(
            &mut guides,
            false,
            guide_y,
            kind,
            (span_x_min, span_x_max),
            &ctx.targets.y_targets,
            ctx.grid.page_w,
        );
        let anchor_x = if is_center { (start[0] + sx) * 0.5 } else { sx };
        guides.push_point([anchor_x, guide_y], kind);
    }

    ([sx, sy], guides)
}

/// Snaps a single edge coordinate along X (`vertical == true`) or Y (`vertical == false`).
#[must_use]
pub fn snap_single_axis(
    coord: f64,
    span: (f64, f64),
    vertical: bool,
    ctx: SnapContext<'_>,
) -> (f64, ActiveSnapGuides) {
    let mut guides = ActiveSnapGuides::default();
    if !coord.is_finite() || (!ctx.snap_grid && !ctx.snap_align) {
        return (coord, guides);
    }
    let (axis_targets, grid_spec, page_cross_max) = if vertical {
        (
            &ctx.targets.x_targets,
            grid_x_spec(ctx.grid),
            ctx.grid.page_h,
        )
    } else {
        (
            &ctx.targets.y_targets,
            grid_y_spec(ctx.grid),
            ctx.grid.page_w,
        )
    };
    let Some(m) = best_axis_snap(
        &[coord],
        axis_targets,
        grid_spec,
        ctx.snap_grid,
        ctx.snap_align,
        ctx.zoom,
    ) else {
        return (coord, guides);
    };
    push_axis_guide(
        &mut guides,
        vertical,
        m.target_coord,
        m.kind,
        span,
        axis_targets,
        page_cross_max,
    );
    let mid = (span.0 + span.1) * 0.5;
    if vertical {
        guides.push_point([m.target_coord, mid], m.kind);
    } else {
        guides.push_point([mid, m.target_coord], m.kind);
    }
    (m.target_coord, guides)
}

/// Snaps moving edges during selection resize and back-solves exact `(scale_x, scale_y)`.
#[must_use]
pub fn snap_resize_scale(
    spec: ResizeSnapSpec,
    ctx: SnapContext<'_>,
) -> ([f64; 2], ActiveSnapGuides) {
    let mut guides = ActiveSnapGuides::default();
    let start_bounds = spec.start_bounds;
    let pivot_page = spec.pivot_page;
    let target_scale = spec.target_scale;
    if !start_bounds.is_valid()
        || !pivot_page.is_finite()
        || !target_scale[0].is_finite()
        || !target_scale[1].is_finite()
        || (!ctx.snap_grid && !ctx.snap_align)
    {
        return (target_scale, guides);
    }

    let safe_min = spec.min_scale.clamp(0.01, 1.0);
    let orig_edge_x = if spec.sign[0] >= 0.0 {
        start_bounds.max_x
    } else {
        start_bounds.min_x
    };
    let orig_edge_y = if spec.sign[1] >= 0.0 {
        start_bounds.max_y
    } else {
        start_bounds.min_y
    };
    let span_x = orig_edge_x - pivot_page.x;
    let span_y = orig_edge_y - pivot_page.y;
    let cand_x = pivot_page.x + span_x * target_scale[0];
    let cand_y = pivot_page.y + span_y * target_scale[1];

    let x_cand = if spec.resize_x && span_x.abs() > 1e-3 {
        best_axis_snap(
            &[cand_x],
            &ctx.targets.x_targets,
            grid_x_spec(ctx.grid),
            ctx.snap_grid,
            ctx.snap_align,
            ctx.zoom,
        )
        .and_then(|m| {
            let s = ((m.target_coord - pivot_page.x) / span_x).clamp(safe_min, 20.0);
            let actual_coord = pivot_page.x + span_x * s;
            ((actual_coord - m.target_coord).abs() <= COORD_MATCH_EPS).then_some((s, m))
        })
    } else {
        None
    };

    let y_cand = if spec.resize_y && span_y.abs() > 1e-3 {
        best_axis_snap(
            &[cand_y],
            &ctx.targets.y_targets,
            grid_y_spec(ctx.grid),
            ctx.snap_grid,
            ctx.snap_align,
            ctx.zoom,
        )
        .and_then(|m| {
            let s = ((m.target_coord - pivot_page.y) / span_y).clamp(safe_min, 20.0);
            let actual_coord = pivot_page.y + span_y * s;
            ((actual_coord - m.target_coord).abs() <= COORD_MATCH_EPS).then_some((s, m))
        })
    } else {
        None
    };

    if spec.constrained {
        enum Winner {
            X(f64, AxisSnapMatch),
            Y(f64, AxisSnapMatch),
        }
        let winner = match (x_cand, y_cand) {
            (Some((sx, xm)), Some((sy, ym))) => {
                if xm.raw_dist <= ym.raw_dist {
                    Some(Winner::X(sx, xm))
                } else {
                    Some(Winner::Y(sy, ym))
                }
            }
            (Some((sx, xm)), None) => Some(Winner::X(sx, xm)),
            (None, Some((sy, ym))) => Some(Winner::Y(sy, ym)),
            (None, None) => None,
        };
        return match winner {
            Some(Winner::X(s, xm)) => {
                let y0 = pivot_page.y + (start_bounds.min_y - pivot_page.y) * s;
                let y1 = pivot_page.y + (start_bounds.max_y - pivot_page.y) * s;
                let (ymin, ymax) = (y0.min(y1), y0.max(y1));
                push_axis_guide(
                    &mut guides,
                    true,
                    xm.target_coord,
                    xm.kind,
                    (ymin, ymax),
                    &ctx.targets.x_targets,
                    ctx.grid.page_h,
                );
                let anchor_y = if spec.sign[1] >= 0.0 { ymax } else { ymin };
                guides.push_point([xm.target_coord, anchor_y], xm.kind);
                ([s, s], guides)
            }
            Some(Winner::Y(s, ym)) => {
                let x0 = pivot_page.x + (start_bounds.min_x - pivot_page.x) * s;
                let x1 = pivot_page.x + (start_bounds.max_x - pivot_page.x) * s;
                let (xmin, xmax) = (x0.min(x1), x0.max(x1));
                push_axis_guide(
                    &mut guides,
                    false,
                    ym.target_coord,
                    ym.kind,
                    (xmin, xmax),
                    &ctx.targets.y_targets,
                    ctx.grid.page_w,
                );
                let anchor_x = if spec.sign[0] >= 0.0 { xmax } else { xmin };
                guides.push_point([anchor_x, ym.target_coord], ym.kind);
                ([s, s], guides)
            }
            None => (target_scale, guides),
        };
    }

    let out_sx = x_cand.map_or(target_scale[0], |(s, _)| s);
    let out_sy = y_cand.map_or(target_scale[1], |(s, _)| s);
    let x0 = pivot_page.x + (start_bounds.min_x - pivot_page.x) * out_sx;
    let x1 = pivot_page.x + (start_bounds.max_x - pivot_page.x) * out_sx;
    let y0 = pivot_page.y + (start_bounds.min_y - pivot_page.y) * out_sy;
    let y1 = pivot_page.y + (start_bounds.max_y - pivot_page.y) * out_sy;
    let (xmin, xmax) = (x0.min(x1), x0.max(x1));
    let (ymin, ymax) = (y0.min(y1), y0.max(y1));

    if let Some((_, xm)) = x_cand {
        push_axis_guide(
            &mut guides,
            true,
            xm.target_coord,
            xm.kind,
            (ymin, ymax),
            &ctx.targets.x_targets,
            ctx.grid.page_h,
        );
        let anchor_y = if spec.resize_y {
            if spec.sign[1] >= 0.0 { ymax } else { ymin }
        } else {
            (ymin + ymax) * 0.5
        };
        guides.push_point([xm.target_coord, anchor_y], xm.kind);
    }
    if let Some((_, ym)) = y_cand {
        push_axis_guide(
            &mut guides,
            false,
            ym.target_coord,
            ym.kind,
            (xmin, xmax),
            &ctx.targets.y_targets,
            ctx.grid.page_w,
        );
        let anchor_x = if spec.resize_x {
            if spec.sign[0] >= 0.0 { xmax } else { xmin }
        } else {
            (xmin + xmax) * 0.5
        };
        guides.push_point([anchor_x, ym.target_coord], ym.kind);
    }

    ([out_sx, out_sy], guides)
}

fn to_screen_pos(xf: Affine2, x: f64, y: f64) -> Option<Pos2> {
    if !x.is_finite() || !y.is_finite() {
        return None;
    }
    let sp = xf.to_screen(Point::new(x, y));
    let pos = pos2(sp.x as f32, sp.y as f32);
    (pos.x.is_finite() && pos.y.is_finite()).then_some(pos)
}

fn paint_diamond(painter: &egui::Painter, center: Pos2, radius: f32, color: Color32) {
    let pts = vec![
        pos2(center.x, center.y - radius),
        pos2(center.x + radius, center.y),
        pos2(center.x, center.y + radius),
        pos2(center.x - radius, center.y),
    ];
    painter.add(Shape::convex_polygon(pts, color, Stroke::NONE));
}

/// Paints active snap alignment and grid guides clipped cleanly to `page_rect`.
pub fn paint_snap_guides(
    painter: &egui::Painter,
    guides: &ActiveSnapGuides,
    page_rect: Rect,
    xf: Affine2,
    t: &Tokens,
) {
    if guides.is_empty() || !page_rect.is_positive() {
        return;
    }
    let clipped_rect = painter.clip_rect().intersect(page_rect);
    if !clipped_rect.is_positive() {
        return;
    }
    let p = painter.with_clip_rect(clipped_rect);
    let align_color = t.danger_fg.gamma_multiply(0.88);
    let grid_color = t.accent.gamma_multiply(0.70);

    for line in &guides.lines {
        match *line {
            SnapGuideLine::Vertical {
                x,
                y_start,
                y_end,
                kind,
            } => {
                let (Some(a), Some(b)) =
                    (to_screen_pos(xf, x, y_start), to_screen_pos(xf, x, y_end))
                else {
                    continue;
                };
                match kind {
                    SnapGuideKind::Alignment => {
                        p.line_segment([a, b], Stroke::new(1.15, align_color));
                    }
                    SnapGuideKind::Grid => {
                        p.add(Shape::dashed_line(
                            &[a, b],
                            Stroke::new(1.0, grid_color),
                            5.0,
                            4.0,
                        ));
                    }
                }
            }
            SnapGuideLine::Horizontal {
                y,
                x_start,
                x_end,
                kind,
            } => {
                let (Some(a), Some(b)) =
                    (to_screen_pos(xf, x_start, y), to_screen_pos(xf, x_end, y))
                else {
                    continue;
                };
                match kind {
                    SnapGuideKind::Alignment => {
                        p.line_segment([a, b], Stroke::new(1.15, align_color));
                    }
                    SnapGuideKind::Grid => {
                        p.add(Shape::dashed_line(
                            &[a, b],
                            Stroke::new(1.0, grid_color),
                            5.0,
                            4.0,
                        ));
                    }
                }
            }
        }
    }

    for (idx, &[px, py]) in guides.points.iter().enumerate() {
        let Some(pos) = to_screen_pos(xf, px, py) else {
            continue;
        };
        let kind = guides
            .point_kinds
            .get(idx)
            .copied()
            .unwrap_or(SnapGuideKind::Alignment);
        match kind {
            SnapGuideKind::Alignment => paint_diamond(&p, pos, 3.0, align_color),
            SnapGuideKind::Grid => {
                p.circle_filled(pos, 2.5, grid_color);
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn test_doc(template: PaperTemplate) -> Document {
        Document {
            paper_template: template,
            ..Document::default()
        }
    }

    #[test]
    fn paper_snap_grid_matches_canvas_template_coordinates() {
        let grid = paper_snap_grid(&test_doc(PaperTemplate::Grid));
        assert!((grid.x_step - 24.0).abs() < 1e-6);
        assert!((grid.y_step - 24.0).abs() < 1e-6);

        let dotted = paper_snap_grid(&test_doc(PaperTemplate::Dotted));
        assert!((dotted.x_step - 24.0).abs() < 1e-6);
        assert!((dotted.y_step - 24.0).abs() < 1e-6);

        let narrow = paper_snap_grid(&test_doc(PaperTemplate::RuledNarrow));
        assert!((narrow.y_origin - 96.0).abs() < 1e-6);
        assert!((narrow.y_step - 24.0).abs() < 1e-6);
        assert!(narrow.x_lines.iter().any(|&x| (x - 112.0).abs() < 1e-6));

        let wide = paper_snap_grid(&test_doc(PaperTemplate::RuledWide));
        assert!((wide.y_origin - 96.0).abs() < 1e-6);
        assert!((wide.y_step - 34.0).abs() < 1e-6);
        assert!(wide.x_lines.iter().any(|&x| (x - 112.0).abs() < 1e-6));

        let cornell = paper_snap_grid(&test_doc(PaperTemplate::Cornell));
        assert!((cornell.y_step - 28.0).abs() < 1e-6);
        assert!(cornell.x_lines.iter().any(|&x| (x - 280.0).abs() < 1e-6));
        assert!(cornell.y_lines.iter().any(|&y| (y - 110.0).abs() < 1e-6));

        let iso = paper_snap_grid(&test_doc(PaperTemplate::Isometric));
        assert!((iso.x_step - 36.0 * 3.0_f64.sqrt() * 0.5).abs() < 1e-6);

        let blank = paper_snap_grid(&test_doc(PaperTemplate::Blank));
        assert!((blank.x_step - 24.0).abs() < 1e-6);
        assert!((blank.y_step - 24.0).abs() < 1e-6);
    }

    #[test]
    fn snap_move_rect_snaps_to_grid_and_prefers_nearby_alignment_target() {
        let doc = test_doc(PaperTemplate::Grid);
        let grid = paper_snap_grid(&doc);
        let empty_targets = AlignmentTargets::default();
        let cand = PageRect::from_min_max(122.0, 99.0, 222.0, 179.0).unwrap();

        let (dx, dy, guides) = snap_move_rect(
            cand,
            SnapContext {
                grid: &grid,
                targets: &empty_targets,
                snap_grid: true,
                snap_align: false,
                zoom: 1.0,
            },
        );
        assert!((dx - (-2.0)).abs() < 1e-6);
        assert!((dy - (-3.0)).abs() < 1e-6);
        assert_eq!(guides.lines.len(), 2);

        // Alignment target at x=121.0 vs grid line at x=120.0 -> alignment wins cleanly.
        let targets = AlignmentTargets {
            x_targets: vec![AxisTarget {
                coord: 121.0,
                span_min: 300.0,
                span_max: 400.0,
            }],
            y_targets: vec![AxisTarget {
                coord: 139.0, // cand.center_y() == 139.0
                span_min: 300.0,
                span_max: 400.0,
            }],
        };
        let (dx_align, dy_align, align_guides) = snap_move_rect(
            cand,
            SnapContext {
                grid: &grid,
                targets: &targets,
                snap_grid: true,
                snap_align: true,
                zoom: 1.0,
            },
        );
        assert!((dx_align - (-1.0)).abs() < 1e-6);
        assert!(dy_align.abs() < 1e-6);
        assert!(matches!(
            align_guides.lines[0],
            SnapGuideLine::Vertical {
                kind: SnapGuideKind::Alignment,
                ..
            }
        ));
    }

    #[test]
    fn snap_resize_scale_back_solves_free_and_proportional_scales() {
        let doc = test_doc(PaperTemplate::Grid);
        let grid = paper_snap_grid(&doc);
        let empty_targets = AlignmentTargets::default();
        let start = PageRect::from_min_max(100.0, 100.0, 200.0, 200.0).unwrap();
        let pivot = Point::new(100.0, 100.0);
        let ctx = SnapContext {
            grid: &grid,
            targets: &empty_targets,
            snap_grid: true,
            snap_align: false,
            zoom: 1.0,
        };

        // Unsnapped target_scale [1.18, 1.46] -> cand_x = 218 (grid 216), cand_y = 246 (grid 240).
        let (scales, guides) = snap_resize_scale(
            ResizeSnapSpec {
                start_bounds: start,
                pivot_page: pivot,
                target_scale: [1.18, 1.46],
                sign: [1.0, 1.0],
                resize_x: true,
                resize_y: true,
                constrained: false,
                min_scale: 0.05,
            },
            ctx,
        );
        assert!((scales[0] - 1.16).abs() < 1e-6);
        assert!((scales[1] - 1.40).abs() < 1e-6);
        assert_eq!(guides.lines.len(), 2);

        // Proportional: picks closer grid line (x=216, dist=2.0 vs y=240, dist=6.0) and locks both axes.
        let (prop_scales, _) = snap_resize_scale(
            ResizeSnapSpec {
                start_bounds: start,
                pivot_page: pivot,
                target_scale: [1.18, 1.46],
                sign: [1.0, 1.0],
                resize_x: true,
                resize_y: true,
                constrained: true,
                min_scale: 0.05,
            },
            ctx,
        );
        assert!((prop_scales[0] - 1.16).abs() < 1e-6);
        assert!((prop_scales[1] - 1.16).abs() < 1e-6);
    }

    #[test]
    fn snap_functions_resist_nan_and_infinity_inputs() {
        let doc = test_doc(PaperTemplate::Grid);
        let grid = paper_snap_grid(&doc);
        let empty_targets = AlignmentTargets::default();
        let (pt, guides) = snap_point(
            [f64::NAN, f64::INFINITY],
            SnapContext {
                grid: &grid,
                targets: &empty_targets,
                snap_grid: true,
                snap_align: true,
                zoom: f32::NAN,
            },
        );
        assert!(pt[0].is_nan());
        assert!(guides.is_empty());

        let (end_pt, end_guides) = snap_shape_endpoint(
            ShapeKind::Line,
            [100.0, 100.0],
            [102.0, 243.0],
            SnapContext {
                grid: &grid,
                targets: &empty_targets,
                snap_grid: true,
                snap_align: true,
                zoom: 1.0,
            },
        );
        assert!((end_pt[0] - 100.0).abs() < 1e-6);
        assert!((end_pt[1] - 240.0).abs() < 1e-6);
        assert_eq!(end_guides.lines.len(), 2);
    }
}

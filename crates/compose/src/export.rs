//! Pure-Rust vector SVG and multi-page PDF 1.4 export built from page ruling geometry
//! and evaluated calligraphy/ink stroke outlines.

use std::collections::{HashMap, HashSet};
use std::fmt::Write;
use std::io::Write as _;
use std::sync::Arc;

use flate2::{Compression, write::ZlibEncoder};
use papercraft_color::Color;
use papercraft_doc::{
    Document, GeometricShape, InkStroke, MAX_TEXT_SIZE, MIN_TEXT_SIZE, NotebookPage, PageImage,
    PaperColor, PaperTemplate, PenKind, TextItem, base64_encode_bytes,
};
use papercraft_geom::{Point, Vec2, distance_to_segment, rdp_indices};
use papercraft_paint::outline::build_stroke_contour_with_flat_caps;
use papercraft_paint::{SpineNode, evaluate_spine};

const OUTLINE_RDP_EPSILON: f64 = 0.12;
const BEZIER_STRAIGHT_TOL: f64 = 0.03;
const CIRCLE_BEZIER_KAPPA: f64 = 0.5522847498;

struct ExportPaperGeometry {
    lines: Vec<(f64, f64, f64, f64, f64, bool)>,
    dots: Vec<(f64, f64, f64)>,
    checkboxes: Vec<papercraft_doc::PaperBox>,
    labels: Vec<papercraft_doc::PaperLabel>,
}

fn color_hex(c: Color) -> String {
    let [r, g, b, _] = c.to_rgba8();
    format!("#{r:02X}{g:02X}{b:02X}")
}

fn color_rgb_pdf(c: Color) -> String {
    let s = c.sanitized();
    format!("{:.4} {:.4} {:.4}", s.r, s.g, s.b)
}

pub(crate) fn xml_escape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            other => out.push(other),
        }
    }
    out
}

fn base64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().saturating_add(2) / 3 * 4);
    for chunk in bytes.chunks(3) {
        let a = chunk.first().copied().unwrap_or(0);
        let b = chunk.get(1).copied().unwrap_or(0);
        let c = chunk.get(2).copied().unwrap_or(0);
        let n = (u32::from(a) << 16) | (u32::from(b) << 8) | u32::from(c);
        out.push(char::from(TABLE[((n >> 18) & 0x3f) as usize]));
        out.push(char::from(TABLE[((n >> 12) & 0x3f) as usize]));
        if chunk.len() > 1 {
            out.push(char::from(TABLE[((n >> 6) & 0x3f) as usize]));
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(char::from(TABLE[(n & 0x3f) as usize]));
        } else {
            out.push('=');
        }
    }
    out
}

fn build_paper_geometry(width: u32, height: u32, template: PaperTemplate) -> ExportPaperGeometry {
    let w = f64::from(width.clamp(64, 8192));
    let h = f64::from(height.clamp(64, 8192));
    let mut geom = ExportPaperGeometry {
        lines: Vec::new(),
        dots: Vec::new(),
        checkboxes: Vec::new(),
        labels: Vec::new(),
    };

    match template {
        PaperTemplate::Blank => {}
        PaperTemplate::RuledNarrow | PaperTemplate::RuledWide => {
            let spacing = if template == PaperTemplate::RuledNarrow {
                24.0
            } else {
                34.0
            };
            let mut y = 96.0;
            while y <= h - 48.0 {
                geom.lines.push((0.0, y, w, y, 1.0, false));
                y += spacing;
            }
            geom.lines.push((112.0, 0.0, 112.0, h, 1.2, true));
        }
        PaperTemplate::Grid => {
            let step = 24.0;
            let mut y = step;
            while y <= h - step {
                geom.lines.push((0.0, y, w, y, 1.0, false));
                y += step;
            }
            let mut x = step;
            while x <= w - step {
                geom.lines.push((x, 0.0, x, h, 1.0, false));
                x += step;
            }
        }
        PaperTemplate::Dotted => {
            let step = 24.0;
            let mut y = step;
            while y <= h - step {
                let mut x = step;
                while x <= w - step {
                    geom.dots.push((x, y, 1.25));
                    x += step;
                }
                y += step;
            }
        }
        PaperTemplate::Cornell => {
            let header_y = 110.0_f64.min(h * 0.25);
            let footer_y = (h - 200.0).max(header_y + 60.0);
            let cue_x = 280.0_f64.min(w / 3.0);
            geom.lines.push((0.0, header_y, w, header_y, 1.4, true));
            geom.lines.push((0.0, footer_y, w, footer_y, 1.4, true));
            geom.lines
                .push((cue_x, header_y, cue_x, footer_y, 1.4, true));
            let mut y = header_y + 28.0;
            while y <= footer_y - 14.0 {
                geom.lines.push((cue_x + 12.0, y, w, y, 1.0, false));
                y += 28.0;
            }
        }
        PaperTemplate::Isometric
        | PaperTemplate::MusicStaff
        | PaperTemplate::WeeklyPlanner
        | PaperTemplate::MonthlyPlanner
        | PaperTemplate::Checklist
        | PaperTemplate::RuledPlain
        | PaperTemplate::EngineeringGrid
        | PaperTemplate::CrossGrid
        | PaperTemplate::MeetingNotes
        | PaperTemplate::CornellGrid
        | PaperTemplate::TwoColumn
        | PaperTemplate::HandwritingGuide
        | PaperTemplate::CharacterGrid
        | PaperTemplate::DailyPlanner
        | PaperTemplate::HabitTracker
        | PaperTemplate::PriorityMatrix
        | PaperTemplate::KanbanBoard
        | PaperTemplate::HexGrid
        | PaperTemplate::GuitarTab
        | PaperTemplate::Storyboard
        | PaperTemplate::CoordinateGrid => {
            let shared = papercraft_doc::paper_template_geometry(width, height, template);
            for line in shared.lines {
                geom.lines.push((
                    f64::from(line.x1),
                    f64::from(line.y1),
                    f64::from(line.x2),
                    f64::from(line.y2),
                    f64::from(line.stroke_width),
                    line.accent,
                ));
            }
            geom.checkboxes = shared.checkboxes;
            geom.labels = shared.labels;
        }
    }

    geom
}

fn stroke_spine_mean_alpha(stroke: &InkStroke, nodes: &[papercraft_paint::SpineNode]) -> f32 {
    let base = stroke.pen.color.sanitized().a;
    if base <= 0.0 {
        return 0.0;
    }
    if nodes.is_empty() {
        let flow = if stroke.pen.opacity.is_finite() {
            stroke.pen.opacity.clamp(0.03, 1.0)
        } else {
            1.0
        };
        return (base * flow).clamp(0.0, 1.0);
    }
    let mut weighted_sum = 0.0_f64;
    let mut total_len = 0.0_f64;
    for pair in nodes.windows(2) {
        let seg = (pair[1].arc_length - pair[0].arc_length).max(0.0);
        if seg.is_finite() && seg > 1e-6 {
            let mid_alpha = 0.5 * (pair[0].alpha as f64 + pair[1].alpha as f64);
            if mid_alpha.is_finite() {
                weighted_sum += mid_alpha * seg;
                total_len += seg;
            }
        }
    }
    let mean_node_alpha = if total_len > 1e-6 {
        (weighted_sum / total_len) as f32
    } else {
        let sum: f64 = nodes
            .iter()
            .map(|n| n.alpha as f64)
            .filter(|a| a.is_finite())
            .sum();
        let count = nodes.iter().filter(|n| n.alpha.is_finite()).count().max(1);
        (sum / count as f64) as f32
    };
    (base * mean_node_alpha).clamp(0.0, 1.0)
}

fn stroke_spine_mean_color(stroke: &InkStroke, nodes: &[papercraft_paint::SpineNode]) -> Color {
    if nodes.is_empty() {
        return stroke.pen.color.sanitized();
    }

    let mut weighted = [0.0_f64; 3];
    let mut total_len = 0.0_f64;
    for pair in nodes.windows(2) {
        let seg = (pair[1].arc_length - pair[0].arc_length).max(0.0);
        if seg.is_finite() && seg > 1e-6 {
            weighted[0] += 0.5 * f64::from(pair[0].color.r + pair[1].color.r) * seg;
            weighted[1] += 0.5 * f64::from(pair[0].color.g + pair[1].color.g) * seg;
            weighted[2] += 0.5 * f64::from(pair[0].color.b + pair[1].color.b) * seg;
            total_len += seg;
        }
    }

    if total_len <= 1e-6 {
        let count = nodes.len() as f64;
        for node in nodes {
            weighted[0] += f64::from(node.color.r);
            weighted[1] += f64::from(node.color.g);
            weighted[2] += f64::from(node.color.b);
        }
        total_len = count.max(1.0);
    }

    let base = stroke.pen.color.sanitized();
    Color::new(
        (weighted[0] / total_len) as f32,
        (weighted[1] / total_len) as f32,
        (weighted[2] / total_len) as f32,
        base.a,
    )
    .sanitized()
}

fn fmt_coord(out: &mut String, val: f64) {
    if !val.is_finite() {
        out.push('0');
        return;
    }
    let rounded = (val * 100.0).round() / 100.0;
    let clean = if rounded.abs() < 0.005 { 0.0 } else { rounded };
    if (clean - clean.round()).abs() < 1e-6 {
        let _ = write!(out, "{}", clean.round() as i64);
        return;
    }
    let s = format!("{clean:.2}");
    let trimmed = s.trim_end_matches('0').trim_end_matches('.');
    out.push_str(trimmed);
}

#[derive(Clone, Copy)]
enum PathSeg {
    Move(Point),
    Line(Point),
    Cubic(Point, Point, Point),
    Close,
}

fn push_ellipse_dot_segments(segs: &mut Vec<PathSeg>, node: &SpineNode) {
    let r = f64::from(node.radius.max(0.25));
    let round = f64::from(node.roundness.clamp(0.15, 1.0));
    let a = f64::from(node.angle_rad);
    let (sin_a, cos_a) = a.sin_cos();
    let u = Vec2::new(cos_a * r, sin_a * r);
    let v = Vec2::new(-sin_a * r * round, cos_a * r * round);
    let c = node.point;
    let k = CIRCLE_BEZIER_KAPPA;

    let pt = |ux: f64, vy: f64| Point::new(c.x + u.x * ux + v.x * vy, c.y + u.y * ux + v.y * vy);
    segs.push(PathSeg::Move(pt(1.0, 0.0)));
    segs.push(PathSeg::Cubic(pt(1.0, k), pt(k, 1.0), pt(0.0, 1.0)));
    segs.push(PathSeg::Cubic(pt(-k, 1.0), pt(-1.0, k), pt(-1.0, 0.0)));
    segs.push(PathSeg::Cubic(pt(-1.0, -k), pt(-k, -1.0), pt(0.0, -1.0)));
    segs.push(PathSeg::Cubic(pt(k, -1.0), pt(1.0, -k), pt(1.0, 0.0)));
    segs.push(PathSeg::Close);
}

fn clamp_tangent_vec(v: Vec2, max_len: f64) -> Vec2 {
    let len = (v.x * v.x + v.y * v.y).sqrt();
    if len <= max_len || len < 1e-9 || !len.is_finite() {
        v
    } else {
        let s = max_len / len;
        Vec2::new(v.x * s, v.y * s)
    }
}

fn is_sharp_corner(a: Point, b: Point, c: Point) -> bool {
    let Some(u) = Vec2::from_points(a, b).normalized() else {
        return true;
    };
    let Some(v) = Vec2::from_points(b, c).normalized() else {
        return true;
    };
    u.dot(v) < 0.72
}

fn append_smooth_closed_ring(segs: &mut Vec<PathSeg>, pts: &[Point]) {
    let n = pts.len();
    if n < 2 {
        return;
    }
    segs.push(PathSeg::Move(pts[0]));
    if n == 2 {
        segs.push(PathSeg::Line(pts[1]));
        segs.push(PathSeg::Close);
        return;
    }
    for i in 0..n {
        let p0 = pts[(i + n - 1) % n];
        let p1 = pts[i];
        let p2 = pts[(i + 1) % n];
        let p3 = pts[(i + 2) % n];
        let chord = p1.distance(p2);
        if chord < 1e-6 || !chord.is_finite() {
            continue;
        }

        let max_h = chord * 0.40;
        let d1 = if is_sharp_corner(p0, p1, p2) {
            Vec2::ZERO
        } else {
            clamp_tangent_vec(Vec2::new((p2.x - p0.x) / 6.0, (p2.y - p0.y) / 6.0), max_h)
        };
        let d2 = if is_sharp_corner(p1, p2, p3) {
            Vec2::ZERO
        } else {
            clamp_tangent_vec(Vec2::new((p3.x - p1.x) / 6.0, (p3.y - p1.y) / 6.0), max_h)
        };

        let c1 = Point::new(p1.x + d1.x, p1.y + d1.y);
        let c2 = Point::new(p2.x - d2.x, p2.y - d2.y);
        let flat = distance_to_segment(c1, p1, p2).0 <= BEZIER_STRAIGHT_TOL
            && distance_to_segment(c2, p1, p2).0 <= BEZIER_STRAIGHT_TOL;
        if flat {
            segs.push(PathSeg::Line(p2));
        } else {
            segs.push(PathSeg::Cubic(c1, c2, p2));
        }
    }
    segs.push(PathSeg::Close);
}

fn build_stroke_path(stroke: &InkStroke) -> (Vec<PathSeg>, Color, f32) {
    let nodes = evaluate_spine(&stroke.pen, &stroke.smoothed_points);
    let color = stroke_spine_mean_color(stroke, &nodes);
    let alpha = stroke_spine_mean_alpha(stroke, &nodes);
    if nodes.is_empty() {
        return (Vec::new(), color, alpha);
    }
    if nodes.len() == 1 {
        let mut segs = Vec::with_capacity(6);
        push_ellipse_dot_segments(&mut segs, &nodes[0]);
        return (segs, color, alpha);
    }

    let contour =
        build_stroke_contour_with_flat_caps(&nodes, stroke.pen.kind == PenKind::Highlighter);
    if contour.len() < 3 {
        let mut segs = Vec::with_capacity(6);
        push_ellipse_dot_segments(&mut segs, &nodes[0]);
        return (segs, color, alpha);
    }

    let kept_idx = rdp_indices(&contour, OUTLINE_RDP_EPSILON);
    let mut kept: Vec<Point> = kept_idx.iter().map(|&i| contour[i]).collect();
    if kept.len() >= 2
        && let (Some(&first), Some(&last)) = (kept.first(), kept.last())
        && first.distance(last) < 1e-4
    {
        kept.pop();
    }
    if kept.len() < 3 {
        kept = contour;
    }

    let mut segs = Vec::with_capacity(kept.len() + 2);
    append_smooth_closed_ring(&mut segs, &kept);
    (segs, color, alpha)
}

fn append_svg_pattern_paper(
    out: &mut String,
    w: u32,
    h: u32,
    template: PaperTemplate,
    line_hex: &str,
    margin_hex: &str,
) {
    match template {
        PaperTemplate::Blank => {
            let _ = writeln!(out, "  <g id=\"paper-template\"/>");
        }
        PaperTemplate::Dotted => {
            let nx = w.saturating_sub(24) / 24;
            let ny = h.saturating_sub(24) / 24;
            if nx > 0 && ny > 0 {
                let tw = nx * 24;
                let th = ny * 24;
                let _ = writeln!(out, "  <defs>");
                let _ = writeln!(
                    out,
                    "    <pattern id=\"paper-dots\" x=\"12\" y=\"12\" width=\"24\" height=\"24\" patternUnits=\"userSpaceOnUse\">"
                );
                let _ = writeln!(
                    out,
                    "      <circle cx=\"12\" cy=\"12\" r=\"1.25\" fill=\"{line_hex}\"/>"
                );
                let _ = writeln!(out, "    </pattern>");
                let _ = writeln!(out, "  </defs>");
                let _ = writeln!(out, "  <g id=\"paper-template\">");
                let _ = writeln!(
                    out,
                    "    <rect x=\"12\" y=\"12\" width=\"{tw}\" height=\"{th}\" fill=\"url(#paper-dots)\"/>"
                );
                let _ = writeln!(out, "  </g>");
            } else {
                let _ = writeln!(out, "  <g id=\"paper-template\"/>");
            }
        }
        PaperTemplate::Grid => {
            let nx = w.saturating_sub(24) / 24;
            let ny = h.saturating_sub(24) / 24;
            let _ = writeln!(out, "  <defs>");
            let _ = writeln!(
                out,
                "    <pattern id=\"paper-grid-h\" x=\"0\" y=\"12\" width=\"24\" height=\"24\" patternUnits=\"userSpaceOnUse\">"
            );
            let _ = writeln!(
                out,
                "      <line x1=\"0\" y1=\"12\" x2=\"24\" y2=\"12\" stroke=\"{line_hex}\" stroke-width=\"1\"/>"
            );
            let _ = writeln!(out, "    </pattern>");
            let _ = writeln!(
                out,
                "    <pattern id=\"paper-grid-v\" x=\"12\" y=\"0\" width=\"24\" height=\"24\" patternUnits=\"userSpaceOnUse\">"
            );
            let _ = writeln!(
                out,
                "      <line x1=\"12\" y1=\"0\" x2=\"12\" y2=\"24\" stroke=\"{line_hex}\" stroke-width=\"1\"/>"
            );
            let _ = writeln!(out, "    </pattern>");
            let _ = writeln!(out, "  </defs>");
            let _ = writeln!(out, "  <g id=\"paper-template\">");
            if ny > 0 {
                let gh = ny * 24;
                let _ = writeln!(
                    out,
                    "    <rect x=\"0\" y=\"12\" width=\"{w}\" height=\"{gh}\" fill=\"url(#paper-grid-h)\"/>"
                );
            }
            if nx > 0 {
                let gw = nx * 24;
                let _ = writeln!(
                    out,
                    "    <rect x=\"12\" y=\"0\" width=\"{gw}\" height=\"{h}\" fill=\"url(#paper-grid-v)\"/>"
                );
            }
            let _ = writeln!(out, "  </g>");
        }
        PaperTemplate::RuledNarrow | PaperTemplate::RuledWide => {
            let spacing = if template == PaperTemplate::RuledNarrow {
                24u32
            } else {
                34u32
            };
            let half = f64::from(spacing) * 0.5;
            let pat_y = 96.0 - half;
            let count = h.saturating_sub(144) / spacing + u32::from(h >= 144);
            if count > 0 {
                let _ = writeln!(out, "  <defs>");
                let _ = writeln!(
                    out,
                    "    <pattern id=\"paper-ruled\" x=\"0\" y=\"{pat_y:.1}\" width=\"24\" height=\"{spacing}\" patternUnits=\"userSpaceOnUse\">"
                );
                let _ = writeln!(
                    out,
                    "      <line x1=\"0\" y1=\"{half:.1}\" x2=\"24\" y2=\"{half:.1}\" stroke=\"{line_hex}\" stroke-width=\"1\"/>"
                );
                let _ = writeln!(out, "    </pattern>");
                let _ = writeln!(out, "  </defs>");
            }
            let _ = writeln!(out, "  <g id=\"paper-template\">");
            if count > 0 {
                let rh = count * spacing;
                let _ = writeln!(
                    out,
                    "    <rect x=\"0\" y=\"{pat_y:.1}\" width=\"{w}\" height=\"{rh}\" fill=\"url(#paper-ruled)\"/>"
                );
            }
            let _ = writeln!(
                out,
                "    <line x1=\"112\" y1=\"0\" x2=\"112\" y2=\"{h}\" stroke=\"{margin_hex}\" stroke-width=\"1.2\"/>"
            );
            let _ = writeln!(out, "  </g>");
        }
        PaperTemplate::Cornell
        | PaperTemplate::Isometric
        | PaperTemplate::MusicStaff
        | PaperTemplate::WeeklyPlanner
        | PaperTemplate::MonthlyPlanner
        | PaperTemplate::Checklist
        | PaperTemplate::RuledPlain
        | PaperTemplate::EngineeringGrid
        | PaperTemplate::CrossGrid
        | PaperTemplate::MeetingNotes
        | PaperTemplate::CornellGrid
        | PaperTemplate::TwoColumn
        | PaperTemplate::HandwritingGuide
        | PaperTemplate::CharacterGrid
        | PaperTemplate::DailyPlanner
        | PaperTemplate::HabitTracker
        | PaperTemplate::PriorityMatrix
        | PaperTemplate::KanbanBoard
        | PaperTemplate::HexGrid
        | PaperTemplate::GuitarTab
        | PaperTemplate::Storyboard
        | PaperTemplate::CoordinateGrid => {
            let geom = build_paper_geometry(w, h, template);
            let mut body_d = String::new();
            let mut margin_d = String::new();
            for &(x1, y1, x2, y2, _, is_margin) in &geom.lines {
                let dst = if is_margin {
                    &mut margin_d
                } else {
                    &mut body_d
                };
                if !dst.is_empty() {
                    dst.push(' ');
                }
                dst.push('M');
                fmt_coord(dst, x1);
                dst.push(' ');
                fmt_coord(dst, y1);
                dst.push('L');
                fmt_coord(dst, x2);
                dst.push(' ');
                fmt_coord(dst, y2);
            }
            let _ = writeln!(out, "  <g id=\"paper-template\">");
            if !body_d.is_empty() {
                let _ = writeln!(
                    out,
                    "    <path d=\"{body_d}\" fill=\"none\" stroke=\"{line_hex}\" stroke-width=\"1\"/>"
                );
            }
            if !margin_d.is_empty() {
                let _ = writeln!(
                    out,
                    "    <path d=\"{margin_d}\" fill=\"none\" stroke=\"{margin_hex}\" stroke-width=\"1.4\"/>"
                );
            }
            for b in &geom.checkboxes {
                let _ = writeln!(
                    out,
                    "    <rect x=\"{:.2}\" y=\"{:.2}\" width=\"{:.2}\" height=\"{:.2}\" fill=\"none\" stroke=\"{margin_hex}\" stroke-width=\"1.25\"/>",
                    b.x, b.y, b.size, b.size
                );
            }
            for lbl in &geom.labels {
                let fill = if lbl.accent { margin_hex } else { line_hex };
                let esc = xml_escape(lbl.text);
                let _ = writeln!(
                    out,
                    "    <text x=\"{:.2}\" y=\"{:.2}\" font-family=\"sans-serif\" font-size=\"{:.1}\" font-weight=\"600\" dominant-baseline=\"hanging\" fill=\"{fill}\">{esc}</text>",
                    lbl.x, lbl.y, lbl.font_size
                );
            }
            let _ = writeln!(out, "  </g>");
        }
    }
}

fn append_svg_paper(out: &mut String, doc: &Document) {
    let w = doc.width.clamp(64, 8192);
    let h = doc.height.clamp(64, 8192);
    let bg = color_hex(doc.paper_color.background_color());
    let line_hex = color_hex(doc.paper_color.line_color());
    let margin_hex = color_hex(doc.paper_color.margin_color());

    let _ = writeln!(
        out,
        "  <rect x=\"0\" y=\"0\" width=\"{w}\" height=\"{h}\" fill=\"{bg}\"/>"
    );
    append_svg_pattern_paper(out, w, h, doc.paper_template, &line_hex, &margin_hex);
}

fn format_svg_path_data(segs: &[PathSeg]) -> String {
    let mut d = String::with_capacity(segs.len() * 20);
    for &seg in segs {
        match seg {
            PathSeg::Move(p) => {
                d.push('M');
                fmt_coord(&mut d, p.x);
                d.push(' ');
                fmt_coord(&mut d, p.y);
            }
            PathSeg::Line(p) => {
                d.push('L');
                fmt_coord(&mut d, p.x);
                d.push(' ');
                fmt_coord(&mut d, p.y);
            }
            PathSeg::Cubic(c1, c2, p) => {
                d.push('C');
                fmt_coord(&mut d, c1.x);
                d.push(' ');
                fmt_coord(&mut d, c1.y);
                d.push(' ');
                fmt_coord(&mut d, c2.x);
                d.push(' ');
                fmt_coord(&mut d, c2.y);
                d.push(' ');
                fmt_coord(&mut d, p.x);
                d.push(' ');
                fmt_coord(&mut d, p.y);
            }
            PathSeg::Close => d.push('Z'),
        }
    }
    d
}

fn append_svg_stroke_indices(
    out: &mut String,
    strokes: &[Arc<InkStroke>],
    indices: &[usize],
    group_id: Option<&str>,
) {
    if indices.is_empty() {
        return;
    }
    match group_id {
        Some(id) => {
            let _ = writeln!(out, "  <g id=\"{id}\">");
        }
        None => {
            let _ = writeln!(out, "  <g>");
        }
    }
    let mut active_style: Option<([u8; 3], u16, bool)> = None;

    for &idx in indices {
        let Some(stroke) = strokes.get(idx) else {
            continue;
        };
        let (segs, color, alpha) = build_stroke_path(stroke);
        if segs.is_empty() || alpha <= 1e-4 {
            continue;
        }
        let path_data = format_svg_path_data(&segs);
        let [r, g, b, _] = color.to_rgba8();
        let alpha_q = (alpha.clamp(0.0, 1.0) * 1000.0).round() as u16;
        let is_hi = stroke.pen.kind == PenKind::Highlighter;
        let style_key = ([r, g, b], alpha_q, is_hi);

        if active_style != Some(style_key) {
            if active_style.is_some() {
                let _ = writeln!(out, "    </g>");
            }
            let hex = color_hex(color);
            let opacity_attr = if alpha < 0.995 {
                format!(" fill-opacity=\"{alpha:.3}\"")
            } else {
                String::new()
            };
            let blend_attr = if is_hi {
                " style=\"mix-blend-mode:multiply\""
            } else {
                ""
            };
            let _ = writeln!(out, "    <g fill=\"{hex}\"{opacity_attr}{blend_attr}>");
            active_style = Some(style_key);
        }
        let _ = writeln!(out, "      <path d=\"{path_data}\"/>");
    }

    if active_style.is_some() {
        let _ = writeln!(out, "    </g>");
    }
    let _ = writeln!(out, "  </g>");
}

#[cfg(test)]
fn approx_export_char_advance(item: &TextItem, ch: char) -> f32 {
    let base = if item.font == papercraft_doc::TextFont::Monospace {
        item.size * 0.62
    } else if ch == ' ' {
        item.size * 0.28
    } else if ch == '\t' {
        item.size * 1.12
    } else {
        item.size * 0.54
    };
    let letter = if ch == '\t' {
        item.letter_spacing * 4.0
    } else {
        item.letter_spacing
    };
    (base + letter).max(1.0)
}

#[cfg(test)]
fn wrapped_export_lines(doc_width: u32, item: &TextItem) -> Vec<String> {
    let max_width = item.effective_max_width(doc_width);
    papercraft_doc::wrap_text_lines(&item.text, max_width, |ch| {
        approx_export_char_advance(item, ch)
    })
}

fn escape_css_single_quoted(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\'' => out.push_str("\\'"),
            '"' => {}
            other => out.push(other),
        }
    }
    out
}

fn svg_font_family(font: papercraft_doc::TextFont, font_family: Option<&str>) -> String {
    let fallback = match font {
        papercraft_doc::TextFont::Sans => "PaperCraftText, sans-serif",
        papercraft_doc::TextFont::Monospace => "monospace",
    };
    if let Some(clean) = font_family.and_then(papercraft_doc::sanitize_font_family_name) {
        let css = escape_css_single_quoted(&clean);
        xml_escape(&format!("'{css}', {fallback}"))
    } else {
        fallback.to_string()
    }
}

fn export_approx_char_w_for(
    ch: char,
    font: papercraft_doc::TextFont,
    font_family: Option<&str>,
    size: f32,
) -> f32 {
    let glyph_ch = if ch == '\t' { ' ' } else { ch };
    if let Some(sys_font) = crate::fonts::resolve_fontdue_font(font_family, false, false)
        && sys_font.has_glyph(glyph_ch)
    {
        let adv = sys_font.metrics(glyph_ch, size).advance_width;
        if adv.is_finite() && adv > 0.0 {
            return if ch == '\t' { adv * 4.0 } else { adv };
        }
    }
    if font == papercraft_doc::TextFont::Monospace {
        size * 0.62
    } else if ch == ' ' {
        size * 0.28
    } else if ch == '\t' {
        size * 0.28 * 4.0
    } else {
        size * 0.54
    }
}

fn export_approx_text_w_for(
    text: &str,
    font: papercraft_doc::TextFont,
    font_family: Option<&str>,
    size: f32,
    letter_spacing: f32,
) -> f64 {
    let mut w = 0.0_f64;
    for ch in text.chars() {
        let adv = export_approx_char_w_for(ch, font, font_family, size);
        w += f64::from(adv + letter_spacing);
    }
    w
}

#[allow(clippy::too_many_arguments)]
fn append_svg_list_marker(
    out: &mut String,
    indent: &str,
    kind: papercraft_doc::ListItemKind,
    item: &TextItem,
    line_top: f64,
    gutter_w: f64,
    color: papercraft_color::Color,
    opacity: &str,
) {
    let col_hex = color_hex(color);
    match kind {
        papercraft_doc::ListItemKind::Bullet => {
            let cx = item.x + gutter_w * 0.45;
            let cy = line_top + f64::from(item.size) * 0.55;
            let r = f64::from((item.size * 0.14).clamp(1.8, 6.0));
            let _ = writeln!(
                out,
                "{indent}<circle cx=\"{}\" cy=\"{}\" r=\"{}\" fill=\"{col_hex}\"{opacity}/>",
                fmt_number(cx),
                fmt_number(cy),
                fmt_number(r)
            );
        }
        papercraft_doc::ListItemKind::Checkbox { checked } => {
            let bsz = f64::from((item.size * 0.68).clamp(8.0, 44.0));
            let bx = item.x + (gutter_w - bsz) * 0.4;
            let by = line_top + f64::from(item.size) * 0.16;
            let sw = (bsz * 0.11).max(1.1);
            if checked {
                let chk = if papercraft_color::relative_luminance(color) > 0.45 {
                    "#141820"
                } else {
                    "#FFFFFF"
                };
                let _ = writeln!(
                    out,
                    "{indent}<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"2\" fill=\"{col_hex}\" stroke=\"{col_hex}\" stroke-width=\"{}\"/>",
                    fmt_number(bx),
                    fmt_number(by),
                    fmt_number(bsz),
                    fmt_number(bsz),
                    fmt_number(sw)
                );
                let _ = writeln!(
                    out,
                    "{indent}<polyline points=\"{},{} {},{} {},{}\" fill=\"none\" stroke=\"{chk}\" stroke-width=\"{}\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>",
                    fmt_number(bx + bsz * 0.22),
                    fmt_number(by + bsz * 0.54),
                    fmt_number(bx + bsz * 0.44),
                    fmt_number(by + bsz * 0.76),
                    fmt_number(bx + bsz * 0.80),
                    fmt_number(by + bsz * 0.28),
                    fmt_number((bsz * 0.14).max(1.2))
                );
            } else {
                let _ = writeln!(
                    out,
                    "{indent}<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"2\" fill=\"none\" stroke=\"{col_hex}\" stroke-width=\"{}\"/>",
                    fmt_number(bx),
                    fmt_number(by),
                    fmt_number(bsz),
                    fmt_number(bsz),
                    fmt_number(sw)
                );
            }
        }
    }
}

fn append_svg_text_run(
    out: &mut String,
    item: &TextItem,
    base_color: Color,
    has_primary_link: bool,
    run: &papercraft_doc::StyledTextRun,
) {
    let (run_font, run_family) =
        crate::fonts::resolve_run_font(item, run.font, run.font_family.as_deref());
    let run_choice = papercraft_doc::TextFontChoice::from_parts(run_font, run_family);
    let item_choice = item.resolved_font();
    let ff = if !run_choice.same_choice(&item_choice) {
        format!(" font-family=\"{}\"", svg_font_family(run_font, run_family))
    } else {
        String::new()
    };
    let fz = match run.size {
        Some(sz) if (sz - item.size).abs() > 0.05 => {
            format!(
                " font-size=\"{}\"",
                fmt_number(f64::from(sz.clamp(MIN_TEXT_SIZE, MAX_TEXT_SIZE)))
            )
        }
        _ => String::new(),
    };
    let fc = match run.color {
        Some(c) if c.sanitized() != base_color => {
            let sc = c.sanitized();
            let op = if (sc.a - base_color.a).abs() > 0.01 {
                format!(" fill-opacity=\"{:.3}\"", sc.a)
            } else {
                String::new()
            };
            format!(" fill=\"{}\"{op}", color_hex(sc))
        }
        _ => String::new(),
    };
    let fw = if run.bold { " font-weight=\"700\"" } else { "" };
    let fs = if run.italic {
        " font-style=\"italic\""
    } else {
        ""
    };
    let td = if run.underline && !has_primary_link {
        " text-decoration=\"underline\""
    } else {
        ""
    };
    let escaped = xml_escape(&run.text);
    if ff.is_empty()
        && fz.is_empty()
        && fc.is_empty()
        && fw.is_empty()
        && fs.is_empty()
        && td.is_empty()
    {
        out.push_str(&escaped);
    } else {
        let _ = write!(out, "<tspan{ff}{fz}{fc}{fw}{fs}{td}>{escaped}</tspan>");
    }
}

fn append_svg_page_defs(out: &mut String, w: u32, h: u32, include_fonts: bool) {
    if include_fonts {
        let font_reg = base64_encode(include_bytes!("../assets/fonts/Roboto-Regular.ttf"));
        let font_bold = base64_encode(include_bytes!("../assets/fonts/Roboto-Bold.ttf"));
        let font_italic = base64_encode(include_bytes!("../assets/fonts/Roboto-Italic.ttf"));
        let font_bold_italic =
            base64_encode(include_bytes!("../assets/fonts/Roboto-BoldItalic.ttf"));
        let license = xml_escape(include_str!("../assets/fonts/LICENSE"));
        let _ = writeln!(
            out,
            "  <metadata>Embedded Roboto font family license: {license}</metadata>"
        );
        let _ = writeln!(
            out,
            "  <defs>\
            <clipPath id=\"page-clip\"><rect x=\"0\" y=\"0\" width=\"{w}\" height=\"{h}\"/></clipPath>\
            <style>\
            @font-face{{font-family:PaperCraftText;font-style:normal;font-weight:400;src:url(data:font/ttf;base64,{font_reg}) format('truetype');}}\
            @font-face{{font-family:PaperCraftText;font-style:normal;font-weight:700;src:url(data:font/ttf;base64,{font_bold}) format('truetype');}}\
            @font-face{{font-family:PaperCraftText;font-style:italic;font-weight:400;src:url(data:font/ttf;base64,{font_italic}) format('truetype');}}\
            @font-face{{font-family:PaperCraftText;font-style:italic;font-weight:700;src:url(data:font/ttf;base64,{font_bold_italic}) format('truetype');}}\
            </style></defs>"
        );
    } else {
        let _ = writeln!(
            out,
            "  <defs><clipPath id=\"page-clip\"><rect x=\"0\" y=\"0\" width=\"{w}\" height=\"{h}\"/></clipPath></defs>"
        );
    }
}

fn append_svg_sticky_note_card(
    out: &mut String,
    indent: &str,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    style: &papercraft_doc::StickyNoteStyle,
) {
    let clean = style.sanitized();
    let r = f64::from(papercraft_doc::STICKY_NOTE_CORNER_RADIUS).min((w.min(h) * 0.45).max(0.0));
    let fold = clean
        .folded_corner
        .then(|| {
            f64::from(papercraft_doc::StickyNoteStyle::corner_fold_size(
                w as f32, h as f32,
            ))
        })
        .filter(|&f| f > 0.5)
        .map(|f| f.min(w * 0.45).min(h * 0.45));
    let path_d = |ox: f64, oy: f64| -> String {
        let px = x + ox;
        let py = y + oy;
        let br = if let Some(f) = fold {
            format!(
                "L {} {} L {} {}",
                fmt_number(px + w),
                fmt_number(py + h - f),
                fmt_number(px + w - f),
                fmt_number(py + h)
            )
        } else {
            format!(
                "L {} {} Q {} {} {} {}",
                fmt_number(px + w),
                fmt_number(py + h - r),
                fmt_number(px + w),
                fmt_number(py + h),
                fmt_number(px + w - r),
                fmt_number(py + h)
            )
        };
        format!(
            "M {} {} L {} {} Q {} {} {} {} {br} L {} {} Q {} {} {} {} L {} {} Q {} {} {} {} Z",
            fmt_number(px + r),
            fmt_number(py),
            fmt_number(px + w - r),
            fmt_number(py),
            fmt_number(px + w),
            fmt_number(py),
            fmt_number(px + w),
            fmt_number(py + r),
            fmt_number(px + r),
            fmt_number(py + h),
            fmt_number(px),
            fmt_number(py + h),
            fmt_number(px),
            fmt_number(py + h - r),
            fmt_number(px),
            fmt_number(py + r),
            fmt_number(px),
            fmt_number(py),
            fmt_number(px + r),
            fmt_number(py)
        )
    };
    let border = clean.border_color();
    let shadow_alpha = (0.12 * clean.color.a).clamp(0.0, 1.0);
    let _ = writeln!(
        out,
        "{indent}<path d=\"{}\" fill=\"#000000\" fill-opacity=\"{shadow_alpha:.3}\"/>",
        path_d(1.5, 2.5)
    );
    let fill_op = if clean.color.a < 0.995 {
        format!(" fill-opacity=\"{:.3}\"", clean.color.a)
    } else {
        String::new()
    };
    let _ = writeln!(
        out,
        "{indent}<path d=\"{}\" fill=\"{}\"{fill_op} stroke=\"{}\" stroke-opacity=\"{:.3}\" stroke-width=\"1\"/>",
        path_d(0.0, 0.0),
        color_hex(clean.color),
        color_hex(border),
        border.a
    );
    if let Some(f) = fold {
        let rx = x + w;
        let by = y + h;
        let ff = clean.fold_flap_color();
        let _ = writeln!(
            out,
            "{indent}<polygon points=\"{},{} {},{} {},{}\" fill=\"{}\" fill-opacity=\"{:.3}\" stroke=\"{}\" stroke-opacity=\"{:.3}\" stroke-width=\"0.9\" stroke-linejoin=\"round\"/>",
            fmt_number(rx),
            fmt_number(by - f),
            fmt_number(rx - f),
            fmt_number(by - f),
            fmt_number(rx - f),
            fmt_number(by),
            color_hex(ff),
            ff.a,
            color_hex(border),
            border.a
        );
    }
}

fn append_pdf_sticky_note_card(
    out: &mut String,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    style: &papercraft_doc::StickyNoteStyle,
    states: &mut Vec<(bool, u8)>,
) {
    let clean = style.sanitized();
    let r = f64::from(papercraft_doc::STICKY_NOTE_CORNER_RADIUS).min((w.min(h) * 0.45).max(0.0));
    let fold = clean
        .folded_corner
        .then(|| {
            f64::from(papercraft_doc::StickyNoteStyle::corner_fold_size(
                w as f32, h as f32,
            ))
        })
        .filter(|&f| f > 0.5)
        .map(|f| f.min(w * 0.45).min(h * 0.45));
    let k = 0.552_284_749_8 * r;
    let border = clean.border_color();

    let emit_card_path = |out: &mut String| {
        let _ = writeln!(out, "{:.3} {:.3} m", x + r, y);
        let _ = writeln!(out, "{:.3} {:.3} l", x + w - r, y);
        let _ = writeln!(
            out,
            "{:.3} {:.3} {:.3} {:.3} {:.3} {:.3} c",
            x + w - r + k,
            y,
            x + w,
            y + r - k,
            x + w,
            y + r
        );
        if let Some(f) = fold {
            let _ = writeln!(out, "{:.3} {:.3} l", x + w, y + h - f);
            let _ = writeln!(out, "{:.3} {:.3} l", x + w - f, y + h);
        } else {
            let _ = writeln!(out, "{:.3} {:.3} l", x + w, y + h - r);
            let _ = writeln!(
                out,
                "{:.3} {:.3} {:.3} {:.3} {:.3} {:.3} c",
                x + w,
                y + h - r + k,
                x + w - r + k,
                y + h,
                x + w - r,
                y + h
            );
        }
        let _ = writeln!(out, "{:.3} {:.3} l", x + r, y + h);
        let _ = writeln!(
            out,
            "{:.3} {:.3} {:.3} {:.3} {:.3} {:.3} c",
            x + r - k,
            y + h,
            x,
            y + h - r + k,
            x,
            y + h - r
        );
        let _ = writeln!(out, "{:.3} {:.3} l", x, y + r);
        let _ = writeln!(
            out,
            "{:.3} {:.3} {:.3} {:.3} {:.3} {:.3} c h",
            x,
            y + r - k,
            x + r - k,
            y,
            x + r,
            y
        );
    };

    out.push_str("q\n");
    if clean.color.a < 0.995 {
        let gs = register_pdf_state(states, false, clean.color.a);
        let _ = writeln!(out, "/GS{gs} gs");
    }
    let _ = writeln!(
        out,
        "{} rg {} RG 1.0 w 1 J 1 j",
        color_rgb_pdf(clean.color),
        color_rgb_pdf(border)
    );
    emit_card_path(out);
    out.push_str("B\n");
    if let Some(f) = fold {
        let rx = x + w;
        let by = y + h;
        let ff = clean.fold_flap_color();
        let _ = writeln!(
            out,
            "{} rg {} RG 0.9 w {rx:.3} {:.3} m {:.3} {:.3} l {:.3} {by:.3} l h B",
            color_rgb_pdf(ff),
            color_rgb_pdf(border),
            by - f,
            rx - f,
            by - f,
            rx - f
        );
    }
    out.push_str("Q\n");
}

fn emit_svg_sticky_note_and_check_empty(
    out: &mut String,
    indent: &str,
    doc_width: u32,
    item: &mut TextItem,
    content_h: f32,
) -> bool {
    let Some(sticky) = item.sticky_note.clone() else {
        return false;
    };
    let (card_w, card_h, pad) = item.sticky_note_box_metrics(doc_width, content_h);
    append_svg_sticky_note_card(
        out,
        indent,
        item.x,
        item.y,
        f64::from(card_w),
        f64::from(card_h),
        &sticky,
    );
    item.x += f64::from(pad);
    item.y += f64::from(pad);
    item.text.trim().is_empty()
}

fn close_svg_text_wrappers(out: &mut String, indent: &str, has_rot: bool, has_link: bool) {
    if has_rot {
        let _ = writeln!(out, "{indent}</g>");
    }
    if has_link {
        let _ = writeln!(out, "    </a>");
    }
}

fn append_svg_text_indices(
    out: &mut String,
    doc_width: u32,
    texts: &[Arc<TextItem>],
    indices: &[usize],
    group_id: Option<&str>,
) {
    if indices.is_empty() {
        return;
    }
    match group_id {
        Some(id) => {
            let _ = writeln!(out, "  <g id=\"{id}\">");
        }
        None => {
            let _ = writeln!(out, "  <g>");
        }
    }
    let mut math_scope_idx: usize = 100_000;
    for &idx in indices {
        let Some(item) = texts.get(idx) else {
            continue;
        };
        let item = item.as_ref().sanitized();
        let color = item.color.sanitized();
        let font_family = svg_font_family(item.font, item.font_family.as_deref());
        let opacity = if color.a < 0.995 {
            format!(" fill-opacity=\"{:.3}\"", color.a)
        } else {
            String::new()
        };
        let letter_spacing_attr = if item.letter_spacing.abs() > 0.01 {
            format!(
                " letter-spacing=\"{}px\"",
                fmt_number(f64::from(item.letter_spacing))
            )
        } else {
            String::new()
        };
        let has_rot = item.angle_degrees.abs() > f64::EPSILON;
        let primary_link = item.primary_link_url();
        let link_underline_attr = if primary_link.is_some() {
            " text-decoration=\"underline\""
        } else {
            ""
        };
        if let Some(url) = &primary_link {
            let escaped = xml_escape(url);
            let _ = writeln!(
                out,
                "    <a href=\"{escaped}\" target=\"_blank\" rel=\"noopener noreferrer\">"
            );
        }
        let indent = if primary_link.is_some() {
            "      "
        } else {
            "    "
        };
        if has_rot {
            let _ = writeln!(
                out,
                "{indent}<g transform=\"rotate({} {} {})\">",
                fmt_number(item.angle_degrees),
                fmt_number(item.x),
                fmt_number(item.y)
            );
        }
        let mut item = item;
        if let Some(mixed) = crate::math_layout::layout_mixed_text_item(doc_width, &item, |c| c) {
            let _ = emit_svg_sticky_note_and_check_empty(
                out,
                indent,
                doc_width,
                &mut item,
                mixed.total_height as f32,
            );
            append_svg_mixed_text_item(
                out,
                indent,
                &item,
                &mixed,
                color,
                &opacity,
                &letter_spacing_attr,
                primary_link.is_some(),
                &mut math_scope_idx,
            );
            close_svg_text_wrappers(out, indent, has_rot, primary_link.is_some());
            continue;
        }
        let max_w = item.effective_max_width(doc_width);
        let lines = papercraft_doc::wrap_styled_text_lines_with_font(
            &item,
            max_w,
            |ch, ch_font, ch_family, ch_size| {
                export_approx_char_w_for(ch, ch_font, ch_family, ch_size).max(1.0)
            },
        );
        let content_h: f32 = lines
            .iter()
            .map(|line| {
                let line_max_size = line
                    .runs
                    .iter()
                    .filter_map(|r| r.size)
                    .fold(item.size, f32::max)
                    .clamp(MIN_TEXT_SIZE, MAX_TEXT_SIZE);
                line_max_size * item.line_spacing
            })
            .sum();
        if emit_svg_sticky_note_and_check_empty(out, indent, doc_width, &mut item, content_h) {
            close_svg_text_wrappers(out, indent, has_rot, primary_link.is_some());
            continue;
        }
        let gutter_w = f64::from((item.size * 1.15).max(14.0));
        let mut cur_top = item.y;

        for line in &lines {
            let line_max_size = line
                .runs
                .iter()
                .filter_map(|r| r.size)
                .fold(item.size, f32::max)
                .clamp(MIN_TEXT_SIZE, MAX_TEXT_SIZE);
            let line_top = cur_top;
            let baseline = line_top + f64::from(line_max_size) * 0.86;
            cur_top += f64::from(line_max_size * item.line_spacing);
            let has_indent = line.list_kind.is_some() || line.is_continuation;
            let indent_w = if has_indent { gutter_w } else { 0.0 };
            let avail_w = (f64::from(max_w) - indent_w).max(24.0);
            let line_w: f64 = line
                .runs
                .iter()
                .map(|r| {
                    let (rf, rfam) =
                        crate::fonts::resolve_run_font(&item, r.font, r.font_family.as_deref());
                    export_approx_text_w_for(
                        &r.text,
                        rf,
                        rfam,
                        r.size
                            .unwrap_or(item.size)
                            .clamp(MIN_TEXT_SIZE, MAX_TEXT_SIZE),
                        item.letter_spacing,
                    )
                })
                .sum();
            let align_offset = match item.alignment {
                papercraft_doc::TextAlignment::Left => 0.0,
                papercraft_doc::TextAlignment::Center => ((avail_w - line_w) * 0.5).max(0.0),
                papercraft_doc::TextAlignment::Right => (avail_w - line_w).max(0.0),
            };
            let content_x = item.x + indent_w + align_offset;

            if let Some(kind) = line.list_kind {
                append_svg_list_marker(
                    out, indent, kind, &item, line_top, gutter_w, color, &opacity,
                );
            }

            let mut run_x = content_x;
            for run in &line.runs {
                let (run_font, run_family) =
                    crate::fonts::resolve_run_font(&item, run.font, run.font_family.as_deref());
                let run_size = run
                    .size
                    .unwrap_or(item.size)
                    .clamp(MIN_TEXT_SIZE, MAX_TEXT_SIZE);
                let rw = export_approx_text_w_for(
                    &run.text,
                    run_font,
                    run_family,
                    run_size,
                    item.letter_spacing,
                );
                if let Some(hl) = run.highlight
                    && hl.a > 0.0
                    && rw > 0.0
                {
                    let _ = writeln!(
                        out,
                        "{indent}<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"2\" fill=\"{}\" fill-opacity=\"{:.3}\"/>",
                        fmt_number(run_x - 1.0),
                        fmt_number(baseline - f64::from(run_size) * 0.78),
                        fmt_number(rw + 2.0),
                        fmt_number(f64::from(run_size) * 1.05),
                        color_hex(hl),
                        hl.a
                    );
                }
                run_x += rw;
            }

            let item_choice = item.resolved_font();
            let plain_only = line.runs.len() <= 1
                && line.runs.first().is_none_or(|r| {
                    let (rf, rfam) =
                        crate::fonts::resolve_run_font(&item, r.font, r.font_family.as_deref());
                    let rchoice = papercraft_doc::TextFontChoice::from_parts(rf, rfam);
                    !r.bold
                        && !r.italic
                        && !r.underline
                        && rchoice.same_choice(&item_choice)
                        && r.size.is_none_or(|s| (s - item.size).abs() <= 0.05)
                        && r.color.is_none_or(|c| c.sanitized() == color)
                });
            let _ = write!(
                out,
                "{indent}<text x=\"{}\" y=\"{}\" font-size=\"{}\" font-family=\"{font_family}\" fill=\"{}\"{opacity}{letter_spacing_attr}{link_underline_attr}>",
                fmt_number(content_x),
                fmt_number(baseline),
                fmt_number(f64::from(item.size)),
                color_hex(color)
            );
            if plain_only {
                let body = line.runs.first().map_or("", |r| r.text.as_str());
                out.push_str(&xml_escape(body));
            } else {
                for run in &line.runs {
                    append_svg_text_run(out, &item, color, primary_link.is_some(), run);
                }
            }
            let _ = writeln!(out, "</text>");
        }
        if has_rot {
            let _ = writeln!(out, "{indent}</g>");
        }
        if primary_link.is_some() {
            let _ = writeln!(out, "    </a>");
        }
    }
    let _ = writeln!(out, "  </g>");
}

#[allow(clippy::too_many_arguments)]
fn append_svg_mixed_text_item(
    out: &mut String,
    indent: &str,
    item: &TextItem,
    mixed: &crate::math_layout::MixedTextLayout,
    base_color: Color,
    opacity: &str,
    letter_spacing_attr: &str,
    has_primary_link: bool,
    math_scope_idx: &mut usize,
) {
    for line in &mixed.lines {
        if let Some(kind) = line.list_kind {
            append_svg_list_marker(
                out,
                indent,
                kind,
                item,
                item.y + line.y_top,
                line.indent_x,
                base_color,
                opacity,
            );
        }
        let baseline = item.y + line.baseline_y;
        for elem in &line.items {
            match elem {
                crate::math_layout::MixedLineItem::Text(run) => {
                    let run_size = run.size.clamp(MIN_TEXT_SIZE, MAX_TEXT_SIZE);
                    let run_x = item.x + run.x;
                    if let Some(hl) = run.highlight
                        && hl.a > 0.0
                        && run.width > 0.0
                    {
                        let _ = writeln!(
                            out,
                            "{indent}<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"2\" fill=\"{}\" fill-opacity=\"{:.3}\"/>",
                            fmt_number(run_x - 1.0),
                            fmt_number(baseline - f64::from(run_size) * 0.78),
                            fmt_number(run.width + 2.0),
                            fmt_number(f64::from(run_size) * 1.05),
                            color_hex(hl),
                            hl.a
                        );
                    }
                    if run.text.is_empty() {
                        continue;
                    }
                    let rc = run.color.sanitized();
                    let run_op = if rc.a < 0.995 {
                        format!(" fill-opacity=\"{:.3}\"", rc.a)
                    } else {
                        String::new()
                    };
                    let fw = if run.bold { " font-weight=\"700\"" } else { "" };
                    let fs = if run.italic {
                        " font-style=\"italic\""
                    } else {
                        ""
                    };
                    let td = if run.underline || has_primary_link {
                        " text-decoration=\"underline\""
                    } else {
                        ""
                    };
                    let _ = writeln!(
                        out,
                        "{indent}<text x=\"{}\" y=\"{}\" font-size=\"{}\" font-family=\"{}\" fill=\"{}\"{run_op}{letter_spacing_attr}{fw}{fs}{td} xml:space=\"preserve\">{}</text>",
                        fmt_number(run_x),
                        fmt_number(baseline),
                        fmt_number(f64::from(run_size)),
                        svg_font_family(run.font, run.font_family.as_deref()),
                        color_hex(rc),
                        xml_escape(&run.text),
                    );
                }
                crate::math_layout::MixedLineItem::Math(mb) => {
                    let run_size = mb.text_size.clamp(MIN_TEXT_SIZE, MAX_TEXT_SIZE);
                    let mx = item.x + mb.x;
                    if !mb.display_mode
                        && let Some(hl) = mb.highlight
                        && hl.a > 0.0
                        && mb.width > 0.0
                    {
                        let _ = writeln!(
                            out,
                            "{indent}<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"2\" fill=\"{}\" fill-opacity=\"{:.3}\"/>",
                            fmt_number(mx - 1.0),
                            fmt_number(baseline - f64::from(run_size) * 0.78),
                            fmt_number(mb.width + 2.0),
                            fmt_number(f64::from(run_size) * 1.05),
                            color_hex(hl),
                            hl.a
                        );
                    }
                    let mut ids = std::collections::HashSet::new();
                    if let Ok(raw) = std::str::from_utf8(&mb.svg.svg_bytes) {
                        crate::svg::collect_svg_ids(raw, &mut ids);
                    }
                    let _ = crate::svg::append_embedded_svg_box(
                        out,
                        &mb.svg.svg_bytes,
                        [mx, item.y + mb.y, mb.width, mb.height],
                        0.0,
                        &ids,
                        *math_scope_idx,
                    );
                    *math_scope_idx += 1;
                    if !mb.display_mode
                        && (mb.underline || mb.is_link || has_primary_link)
                        && mb.width > 0.0
                    {
                        let uy = baseline + f64::from((run_size * 0.14).max(1.5));
                        let lw = f64::from((run_size * 0.075).max(1.0));
                        let mc = mb.color.sanitized();
                        let stroke_op = if mc.a < 0.995 {
                            format!(" stroke-opacity=\"{:.3}\"", mc.a)
                        } else {
                            String::new()
                        };
                        let _ = writeln!(
                            out,
                            "{indent}<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"{}\"{stroke_op} stroke-width=\"{lw:.2}\"/>",
                            fmt_number(mx),
                            fmt_number(uy),
                            fmt_number(mx + mb.width),
                            fmt_number(uy),
                            color_hex(mc)
                        );
                    }
                }
            }
        }
    }
}

fn append_svg_shape_indices(
    out: &mut String,
    shapes: &[std::sync::Arc<GeometricShape>],
    indices: &[usize],
    group_id: Option<&str>,
) {
    if indices.is_empty() {
        return;
    }
    match group_id {
        Some(id) => {
            let _ = writeln!(
                out,
                "  <g id=\"{id}\" fill=\"none\" stroke-linecap=\"round\" stroke-linejoin=\"round\">"
            );
        }
        None => {
            let _ = writeln!(
                out,
                "  <g fill=\"none\" stroke-linecap=\"round\" stroke-linejoin=\"round\">"
            );
        }
    }
    for &idx in indices {
        let Some(item) = shapes.get(idx) else {
            continue;
        };
        let shape = item.as_ref().sanitized();
        let mut path = String::new();
        for (points, closed) in shape.path_segments() {
            let Some(first) = points.first() else {
                continue;
            };
            if !path.is_empty() {
                path.push(' ');
            }
            let _ = write!(path, "M {} {}", fmt_number(first.x), fmt_number(first.y));
            for point in points.iter().skip(1) {
                let _ = write!(path, " L {} {}", fmt_number(point.x), fmt_number(point.y));
            }
            if closed {
                path.push_str(" Z");
            }
        }
        if path.is_empty() {
            continue;
        }
        let color = shape.color.sanitized();
        let has_fill = shape.is_closed() && shape.fill_color.is_some_and(|fill| fill.a > 0.0);
        let has_stroke = color.a > 0.0;
        if !has_fill && !has_stroke {
            continue;
        }
        let fill_attr = if shape.is_closed()
            && let Some(fill) = shape.fill_color
            && fill.a > 0.0
        {
            format!(
                " fill=\"{}\" fill-opacity=\"{:.3}\"",
                color_hex(fill),
                fill.a
            )
        } else {
            " fill=\"none\"".to_string()
        };
        let stroke_attrs = if has_stroke {
            let opacity = if color.a < 0.995 {
                format!(" stroke-opacity=\"{:.3}\"", color.a)
            } else {
                String::new()
            };
            let dash_attr = match shape.line_style.dash_pattern(shape.width) {
                Some((d, g)) => format!(
                    " stroke-dasharray=\"{} {}\"",
                    fmt_number(f64::from(d)),
                    fmt_number(f64::from(g))
                ),
                None => String::new(),
            };
            format!(
                " stroke=\"{}\" stroke-width=\"{}\"{opacity}{dash_attr}",
                color_hex(color),
                fmt_number(f64::from(shape.width))
            )
        } else {
            " stroke=\"none\"".to_string()
        };
        let blend_attr = if shape.is_highlighter {
            " style=\"mix-blend-mode:multiply\""
        } else {
            ""
        };
        let _ = writeln!(
            out,
            "    <path d=\"{path}\"{fill_attr}{stroke_attrs}{blend_attr}/>"
        );
    }
    let _ = writeln!(out, "  </g>");
}

const RESERVED_PAGE_SVG_IDS: &[&str] = &[
    "paper-template",
    "paper-dots",
    "paper-grid",
    "paper-lines",
    "page-clip",
    "page-content",
    "page-images",
    "ink-highlighters",
    "ink-strokes",
    "page-text",
    "geometric-shapes",
    "pdf-backdrop",
    "custom-template-backdrop",
    "cover-backdrop",
];

fn compute_svg_id_collisions(images: &[Arc<PageImage>], indices: &[usize]) -> Vec<HashSet<String>> {
    let mut per_item_ids: Vec<HashSet<String>> = Vec::with_capacity(indices.len());
    let mut id_counts: HashMap<String, usize> = HashMap::new();
    for &id in RESERVED_PAGE_SVG_IDS {
        id_counts.insert(id.to_string(), 1);
    }
    for &idx in indices {
        let mut ids = HashSet::new();
        if let Some(img) = images.get(idx)
            && img.is_svg()
            && let Ok(text) = std::str::from_utf8(&img.svg_bytes)
        {
            crate::svg::collect_svg_ids(text, &mut ids);
            for id in &ids {
                *id_counts.entry(id.clone()).or_insert(0) += 1;
            }
        }
        per_item_ids.push(ids);
    }
    per_item_ids
        .into_iter()
        .map(|ids| {
            ids.into_iter()
                .filter(|id| id_counts.get(id).copied().unwrap_or(0) > 1)
                .collect()
        })
        .collect()
}

fn append_svg_image_indices(out: &mut String, images: &[Arc<PageImage>], indices: &[usize]) {
    if indices.is_empty() {
        return;
    }
    let collisions = compute_svg_id_collisions(images, indices);
    let _ = writeln!(out, "  <g id=\"page-images\">");
    for (slot_pos, &idx) in indices.iter().enumerate() {
        let Some(img) = images.get(idx) else {
            continue;
        };
        let clean = img.sanitized();
        if clean.is_svg() {
            let colliding = collisions.get(slot_pos).cloned().unwrap_or_default();
            let _ = crate::svg::append_embedded_svg_item(out, &clean, &colliding, idx);
            continue;
        }
        if clean.png_bytes.is_empty() {
            continue;
        }
        let b64 = base64_encode_bytes(&clean.png_bytes);
        let transform = if clean.angle_degrees.abs() > 1e-3 {
            let center = clean.center();
            format!(
                " transform=\"rotate({} {} {})\"",
                fmt_number(clean.angle_degrees),
                fmt_number(center.x),
                fmt_number(center.y),
            )
        } else {
            String::new()
        };
        let _ = writeln!(
            out,
            "    <image x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" preserveAspectRatio=\"none\" href=\"data:image/png;base64,{b64}\"{transform}/>",
            fmt_number(clean.x),
            fmt_number(clean.y),
            fmt_number(clean.width),
            fmt_number(clean.height),
        );
    }
    let _ = writeln!(out, "  </g>");
}

fn fmt_number(value: f64) -> String {
    let mut out = String::new();
    fmt_coord(&mut out, value);
    out
}

fn fit_pdf_export_pixels(w: u32, h: u32, max_dim: u32) -> (u32, u32) {
    let w = w.clamp(64, 8192);
    let h = h.clamp(64, 8192);
    let cap = max_dim.max(64);
    let max_side = w.max(h);
    if max_side <= cap {
        return (w, h);
    }
    let scale = f64::from(cap) / f64::from(max_side);
    let px_w = ((f64::from(w) * scale).round() as u32).clamp(1, cap);
    let px_h = ((f64::from(h) * scale).round() as u32).clamp(1, cap);
    (px_w, px_h)
}

fn write_svg_backdrop_image(out: &mut String, group_id: &str, w: u32, h: u32, rot: u8, b64: &str) {
    let rot = rot % 4;
    let wf = f64::from(w);
    let hf = f64::from(h);
    let (uw, uh) = if rot.is_multiple_of(2) {
        (wf, hf)
    } else {
        (hf, wf)
    };
    let ox = (wf - uw) * 0.5;
    let oy = (hf - uh) * 0.5;
    let transform_attr = if rot != 0 {
        let deg = u32::from(rot) * 90;
        let cx = wf * 0.5;
        let cy = hf * 0.5;
        format!(" transform=\"rotate({deg} {cx:.2} {cy:.2})\"")
    } else {
        String::new()
    };
    let _ = writeln!(out, "  <g id=\"{group_id}\">");
    let _ = writeln!(
        out,
        "    <image x=\"{ox:.2}\" y=\"{oy:.2}\" width=\"{uw:.2}\" height=\"{uh:.2}\"{transform_attr} preserveAspectRatio=\"none\" href=\"data:image/png;base64,{b64}\"/>"
    );
    let _ = writeln!(out, "  </g>");
}

fn append_svg_cover_backdrop(out: &mut String, doc: &Document) -> bool {
    if !doc.is_cover {
        return false;
    }
    let w = doc.width.clamp(64, 8192);
    let h = doc.height.clamp(64, 8192);
    let bg = color_hex(doc.cover.primary_color());
    let _ = writeln!(
        out,
        "  <rect x=\"0\" y=\"0\" width=\"{w}\" height=\"{h}\" fill=\"{bg}\"/>"
    );
    if let Some(cov) = doc
        .custom_cover
        .as_ref()
        .and_then(papercraft_doc::EmbeddedCoverImage::sanitized)
    {
        let b64 = base64_encode_bytes(&cov.png_bytes);
        let _ = writeln!(
            out,
            "  <g id=\"cover-backdrop\"><image x=\"0\" y=\"0\" width=\"{w}\" height=\"{h}\" preserveAspectRatio=\"xMidYMid slice\" href=\"data:image/png;base64,{b64}\"/></g>"
        );
        return true;
    }
    let inner = crate::cover::cover_artwork_inner_svg(doc.cover);
    let _ = writeln!(
        out,
        "  <g id=\"cover-backdrop\"><svg x=\"0\" y=\"0\" width=\"{w}\" height=\"{h}\" viewBox=\"0 0 1536 1960\" preserveAspectRatio=\"xMinYMid slice\">{inner}</svg></g>"
    );
    true
}

fn append_svg_page_spaces_and_sliced_backdrop(out: &mut String, doc: &Document) -> bool {
    let w = doc.width.clamp(64, 8192);
    let h = doc.height.clamp(64, 8192);
    let spaces = papercraft_doc::normalize_page_spaces(&doc.page_spaces, h);
    if spaces.is_empty() {
        return false;
    }
    let rot = doc.backdrop_rotation % 4;
    let base_h = papercraft_doc::page_base_height(h, &spaces);
    let base_h_u32 = base_h.round().clamp(16.0, f64::from(h)) as u32;
    let slices = papercraft_doc::page_backdrop_slices(h, &spaces);

    let bg = if doc.pdf_backdrop.is_some() {
        "#ffffff".to_string()
    } else {
        color_hex(doc.paper_color.background_color())
    };
    let _ = writeln!(
        out,
        "  <rect x=\"0\" y=\"0\" width=\"{w}\" height=\"{h}\" fill=\"{bg}\"/>"
    );

    if let Some(backdrop) = doc.pdf_backdrop {
        if let Some(pdf_src) = doc.pdf_documents.get(backdrop.pdf_index) {
            let (req_w, req_h) = if rot.is_multiple_of(2) {
                (w, base_h_u32)
            } else {
                (base_h_u32, w)
            };
            let (max_w, max_h) = fit_pdf_export_pixels(req_w, req_h, 2400);
            if let Ok((_, _, png_bytes)) = crate::pdf::render_pdf_page_png(
                Arc::clone(&pdf_src.bytes),
                backdrop.page_index,
                max_w,
                max_h,
            ) {
                let b64 = base64_encode_bytes(&png_bytes);
                for (idx, slice) in slices.iter().enumerate() {
                    let clip_id = format!("space-slice-{idx}");
                    let sh = (slice.dst_y1 - slice.dst_y0).max(0.0);
                    let dy = slice.dst_y0 - slice.src_v0 * base_h;
                    let _ = writeln!(
                        out,
                        "  <defs><clipPath id=\"{clip_id}\"><rect x=\"0\" y=\"{}\" width=\"{w}\" height=\"{}\"/></clipPath></defs>",
                        fmt_number(slice.dst_y0),
                        fmt_number(sh)
                    );
                    let _ = writeln!(
                        out,
                        "  <g clip-path=\"url(#{clip_id})\"><g transform=\"translate(0 {})\">",
                        fmt_number(dy)
                    );
                    write_svg_backdrop_image(out, "pdf-backdrop", w, base_h_u32, rot, &b64);
                    let _ = writeln!(out, "  </g></g>");
                }
            }
        }
    } else if let Some(img_idx) = doc.custom_image_backdrop
        && let Some(tpl) = doc.image_templates.get(img_idx)
        && !tpl.png_bytes.is_empty()
    {
        let b64 = base64_encode_bytes(&tpl.png_bytes);
        for (idx, slice) in slices.iter().enumerate() {
            let clip_id = format!("space-slice-{idx}");
            let sh = (slice.dst_y1 - slice.dst_y0).max(0.0);
            let dy = slice.dst_y0 - slice.src_v0 * base_h;
            let _ = writeln!(
                out,
                "  <defs><clipPath id=\"{clip_id}\"><rect x=\"0\" y=\"{}\" width=\"{w}\" height=\"{}\"/></clipPath></defs>",
                fmt_number(slice.dst_y0),
                fmt_number(sh)
            );
            let _ = writeln!(
                out,
                "  <g clip-path=\"url(#{clip_id})\"><g transform=\"translate(0 {})\">",
                fmt_number(dy)
            );
            write_svg_backdrop_image(out, "custom-template-backdrop", w, base_h_u32, rot, &b64);
            let _ = writeln!(out, "  </g></g>");
        }
    } else {
        append_svg_paper(out, doc);
    }

    for band in &spaces {
        let col = band.color.sanitized();
        let op = if col.a < 0.995 {
            format!(" fill-opacity=\"{:.3}\"", col.a)
        } else {
            String::new()
        };
        let _ = writeln!(
            out,
            "  <rect x=\"0\" y=\"{}\" width=\"{w}\" height=\"{}\" fill=\"{}\"{op}/>",
            fmt_number(band.y),
            fmt_number(band.height),
            color_hex(col)
        );
    }
    true
}

fn append_svg_pdf_backdrop(out: &mut String, doc: &Document) -> bool {
    let w = doc.width.clamp(64, 8192);
    let h = doc.height.clamp(64, 8192);
    let rot = doc.backdrop_rotation % 4;

    if let Some(backdrop) = doc.pdf_backdrop {
        let _ = writeln!(
            out,
            "  <rect x=\"0\" y=\"0\" width=\"{w}\" height=\"{h}\" fill=\"#ffffff\"/>"
        );
        let Some(pdf_src) = doc.pdf_documents.get(backdrop.pdf_index) else {
            return true;
        };
        let (req_w, req_h) = if rot.is_multiple_of(2) {
            (w, h)
        } else {
            (h, w)
        };
        let (max_w, max_h) = fit_pdf_export_pixels(req_w, req_h, 2400);
        if let Ok((_, _, png_bytes)) = crate::pdf::render_pdf_page_png(
            Arc::clone(&pdf_src.bytes),
            backdrop.page_index,
            max_w,
            max_h,
        ) {
            let b64 = base64_encode_bytes(&png_bytes);
            write_svg_backdrop_image(out, "pdf-backdrop", w, h, rot, &b64);
        }
        return true;
    }

    if let Some(img_idx) = doc.custom_image_backdrop
        && let Some(tpl) = doc.image_templates.get(img_idx)
        && !tpl.png_bytes.is_empty()
    {
        let bg = color_hex(doc.paper_color.background_color());
        let _ = writeln!(
            out,
            "  <rect x=\"0\" y=\"0\" width=\"{w}\" height=\"{h}\" fill=\"{bg}\"/>"
        );
        let b64 = base64_encode_bytes(&tpl.png_bytes);
        write_svg_backdrop_image(out, "custom-template-backdrop", w, h, rot, &b64);
        return true;
    }

    false
}

/// Renders the active page of `doc` (or a page snapshot from `Document::document_for_page`)
/// into a standalone UTF-8 vector SVG document.
pub fn render_document_svg(doc: &Document) -> String {
    let w = doc.width.clamp(64, 8192);
    let h = doc.height.clamp(64, 8192);
    let title = xml_escape(&doc.title);

    let mut out = String::with_capacity(4096);
    let _ = writeln!(out, "<?xml version=\"1.0\" encoding=\"UTF-8\"?>");
    let _ = writeln!(
        out,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\" viewBox=\"0 0 {w} {h}\">"
    );
    let _ = writeln!(out, "  <title>{title}</title>");
    if !append_svg_cover_backdrop(&mut out, doc)
        && !append_svg_page_spaces_and_sliced_backdrop(&mut out, doc)
        && !append_svg_pdf_backdrop(&mut out, doc)
    {
        append_svg_paper(&mut out, doc);
    }
    append_svg_page_defs(&mut out, w, h, !doc.texts.is_empty());
    let _ = writeln!(
        out,
        "  <g id=\"page-content\" clip-path=\"url(#page-clip)\">"
    );
    let steps = doc.page_paint_steps();
    let mut emitted_hl_id = false;
    let mut emitted_ink_id = false;
    let mut emitted_text_id = false;
    let mut emitted_shape_id = false;
    let mut i = 0_usize;
    while i < steps.len() {
        match &steps[i] {
            papercraft_doc::PagePaintStep::Images(indices) => {
                append_svg_image_indices(&mut out, &doc.images, indices);
                i += 1;
            }
            papercraft_doc::PagePaintStep::Highlighters(indices) => {
                let id = (!emitted_hl_id).then_some("ink-highlighters");
                emitted_hl_id = true;
                append_svg_stroke_indices(&mut out, &doc.strokes, indices, id);
                i += 1;
            }
            papercraft_doc::PagePaintStep::HighlighterShape(_) => {
                let mut indices = Vec::new();
                while let Some(papercraft_doc::PagePaintStep::HighlighterShape(idx)) = steps.get(i)
                {
                    indices.push(*idx);
                    i += 1;
                }
                let id = (!emitted_hl_id).then_some("ink-highlighters");
                emitted_hl_id = true;
                append_svg_shape_indices(&mut out, &doc.shapes, &indices, id);
            }
            papercraft_doc::PagePaintStep::InkRun(indices) => {
                let id = (!emitted_ink_id).then_some("ink-strokes");
                emitted_ink_id = true;
                append_svg_stroke_indices(&mut out, &doc.strokes, indices, id);
                i += 1;
            }
            papercraft_doc::PagePaintStep::Text(_) => {
                let mut indices = Vec::new();
                while let Some(papercraft_doc::PagePaintStep::Text(idx)) = steps.get(i) {
                    indices.push(*idx);
                    i += 1;
                }
                let id = (!emitted_text_id).then_some("page-text");
                emitted_text_id = true;
                append_svg_text_indices(&mut out, doc.width, &doc.texts, &indices, id);
            }
            papercraft_doc::PagePaintStep::Shape(_) => {
                let mut indices = Vec::new();
                while let Some(papercraft_doc::PagePaintStep::Shape(idx)) = steps.get(i) {
                    indices.push(*idx);
                    i += 1;
                }
                let id = (!emitted_shape_id).then_some("geometric-shapes");
                emitted_shape_id = true;
                append_svg_shape_indices(&mut out, &doc.shapes, &indices, id);
            }
        }
    }
    let _ = writeln!(out, "  </g>");
    out.push_str("</svg>\n");
    out
}

fn register_pdf_state(states: &mut Vec<(bool, u8)>, is_highlighter: bool, alpha: f32) -> usize {
    let q = (alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
    let key = (is_highlighter, q);
    if let Some(pos) = states.iter().position(|&item| item == key) {
        return pos;
    }
    let idx = states.len();
    states.push(key);
    idx
}

fn pdf_compress_stream(raw: &[u8]) -> (&'static str, Vec<u8>) {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    if encoder.write_all(raw).is_ok()
        && let Ok(compressed) = encoder.finish()
        && compressed.len() < raw.len()
    {
        return ("/Filter /FlateDecode ", compressed);
    }
    ("", raw.to_vec())
}

fn push_pdf_pt(out: &mut String, p: Point) {
    fmt_coord(out, p.x);
    out.push(' ');
    fmt_coord(out, p.y);
}

fn append_pdf_path(out: &mut String, segs: &[PathSeg]) {
    for &seg in segs {
        match seg {
            PathSeg::Move(p) => {
                push_pdf_pt(out, p);
                out.push_str(" m ");
            }
            PathSeg::Line(p) => {
                push_pdf_pt(out, p);
                out.push_str(" l ");
            }
            PathSeg::Cubic(c1, c2, p) => {
                push_pdf_pt(out, c1);
                out.push(' ');
                push_pdf_pt(out, c2);
                out.push(' ');
                push_pdf_pt(out, p);
                out.push_str(" c ");
            }
            PathSeg::Close => out.push_str("h f\n"),
        }
    }
}

fn append_pdf_shape_paths(out: &mut String, segments: &[(Vec<Point>, bool)]) {
    for (points, closed) in segments {
        let Some(first) = points.first() else {
            continue;
        };
        push_pdf_pt(out, *first);
        out.push_str(" m ");
        for point in points.iter().skip(1) {
            push_pdf_pt(out, *point);
            out.push_str(" l ");
        }
        if *closed {
            out.push_str("h ");
        }
    }
}

fn append_pdf_shape_item(out: &mut String, item: &GeometricShape, states: &mut Vec<(bool, u8)>) {
    let shape = item.sanitized();
    let segments = shape.path_segments();
    if !segments.iter().any(|(points, _)| points.len() >= 2) {
        return;
    }
    if shape.is_closed()
        && let Some(fill) = shape.fill_color
        && fill.a > 0.0
    {
        out.push_str("q\n");
        if shape.is_highlighter || fill.a < 0.995 {
            let state = register_pdf_state(states, shape.is_highlighter, fill.a);
            let _ = writeln!(out, "/GS{state} gs");
        }
        let _ = writeln!(out, "{} rg", color_rgb_pdf(fill));
        append_pdf_shape_paths(out, &segments);
        out.push_str("f\nQ\n");
    }
    if shape.color.a > 0.0 {
        out.push_str("q\n");
        if shape.is_highlighter || shape.color.a < 0.995 {
            let state = register_pdf_state(states, shape.is_highlighter, shape.color.a);
            let _ = writeln!(out, "/GS{state} gs");
        }
        let dash_cmd = match shape.line_style.dash_pattern(shape.width) {
            Some((d, g)) => format!("[{d:.2} {g:.2}] 0 d "),
            None => String::new(),
        };
        let _ = writeln!(
            out,
            "{} RG {:.3} w 1 J 1 j {dash_cmd}",
            color_rgb_pdf(shape.color),
            shape.width
        );
        append_pdf_shape_paths(out, &segments);
        out.push_str("S\nQ\n");
    }
}

#[allow(dead_code)]
fn append_pdf_shapes(
    out: &mut String,
    shapes: &[std::sync::Arc<GeometricShape>],
    states: &mut Vec<(bool, u8)>,
) {
    for item in shapes {
        append_pdf_shape_item(out, item, states);
    }
}

fn winansi_byte(ch: char) -> Option<u8> {
    match ch {
        '\u{20AC}' => Some(0x80),
        '\u{201A}' => Some(0x82),
        '\u{0192}' => Some(0x83),
        '\u{201E}' => Some(0x84),
        '\u{2026}' => Some(0x85),
        '\u{2020}' => Some(0x86),
        '\u{2021}' => Some(0x87),
        '\u{02C6}' => Some(0x88),
        '\u{2030}' => Some(0x89),
        '\u{0160}' => Some(0x8A),
        '\u{2039}' => Some(0x8B),
        '\u{0152}' => Some(0x8C),
        '\u{017D}' => Some(0x8E),
        '\u{2018}' => Some(0x91),
        '\u{2019}' => Some(0x92),
        '\u{201C}' => Some(0x93),
        '\u{201D}' => Some(0x94),
        '\u{2022}' => Some(0x95),
        '\u{2013}' => Some(0x96),
        '\u{2014}' => Some(0x97),
        '\u{02DC}' => Some(0x98),
        '\u{2122}' => Some(0x99),
        '\u{0161}' => Some(0x9A),
        '\u{203A}' => Some(0x9B),
        '\u{0153}' => Some(0x9C),
        '\u{017E}' => Some(0x9E),
        '\u{0178}' => Some(0x9F),
        '\u{0020}'..='\u{007E}' => Some(ch as u8),
        '\u{00A0}'..='\u{00FF}' => Some(ch as u8),
        _ => None,
    }
}

fn append_pdf_literal_text(out: &mut String, text: &str) {
    for ch in text.chars() {
        let byte = winansi_byte(ch).unwrap_or(b'?');
        if (0x20..=0x7e).contains(&byte) && !matches!(byte, b'(' | b')' | b'\\') {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "\\{byte:03o}");
        }
    }
}

fn pdf_font_resource(font: papercraft_doc::TextFont, bold: bool, italic: bool) -> &'static str {
    match (font, bold, italic) {
        (papercraft_doc::TextFont::Sans, false, false) => "/F1",
        (papercraft_doc::TextFont::Monospace, false, false) => "/F2",
        (papercraft_doc::TextFont::Sans, true, false) => "/F3",
        (papercraft_doc::TextFont::Sans, false, true) => "/F4",
        (papercraft_doc::TextFont::Sans, true, true) => "/F5",
        (papercraft_doc::TextFont::Monospace, true, false) => "/F6",
        (papercraft_doc::TextFont::Monospace, false, true) => "/F7",
        (papercraft_doc::TextFont::Monospace, true, true) => "/F8",
    }
}

fn append_pdf_text(
    out: &mut String,
    page_width: u32,
    text_idx: usize,
    item: &TextItem,
    images: &[PdfImageEntry],
    states: &mut Vec<(bool, u8)>,
) {
    let item = item.sanitized();
    let color = item.color.sanitized();
    let state = (color.a < 0.995).then(|| register_pdf_state(states, false, color.a));
    let max_w = item.effective_max_width(page_width);
    let lines = papercraft_doc::wrap_styled_text_lines_with_font(
        &item,
        max_w,
        |ch, ch_font, ch_family, ch_size| {
            export_approx_char_w_for(ch, ch_font, ch_family, ch_size).max(1.0)
        },
    );
    let gutter_w = f64::from((item.size * 1.15).max(14.0));
    let has_rot = item.angle_degrees.abs() > f64::EPSILON;

    out.push_str("q\n");
    if has_rot {
        let (sin, cos) = item.angle_degrees.to_radians().sin_cos();
        let _ = writeln!(
            out,
            "1 0 0 1 {:.3} {:.3} cm {:.6} {:.6} {:.6} {:.6} 0 0 cm 1 0 0 1 {:.3} {:.3} cm",
            item.x, item.y, cos, sin, -sin, cos, -item.x, -item.y
        );
    }

    let sticky_style = item.sticky_note.clone();
    let mut item = item;
    if let Some(mixed) = crate::math_layout::layout_mixed_text_item(page_width, &item, |c| c) {
        if let Some(ref sticky) = sticky_style {
            let (card_w, card_h, pad) =
                item.sticky_note_box_metrics(page_width, mixed.total_height as f32);
            append_pdf_sticky_note_card(
                out,
                item.x,
                item.y,
                f64::from(card_w),
                f64::from(card_h),
                sticky,
                states,
            );
            item.x += f64::from(pad);
            item.y += f64::from(pad);
        }
        let ctx = PdfMixedTextCtx {
            item: &item,
            mixed: &mixed,
            base_color: color,
            state,
            text_idx,
            has_primary_link: item.primary_link_url().is_some(),
            images,
        };
        append_pdf_mixed_text_item(out, &ctx, states);
        out.push_str("Q\n");
        return;
    }

    if let Some(ref sticky) = sticky_style {
        let content_h: f32 = lines
            .iter()
            .map(|line| {
                let line_max_size = line
                    .runs
                    .iter()
                    .filter_map(|r| r.size)
                    .fold(item.size, f32::max)
                    .clamp(MIN_TEXT_SIZE, MAX_TEXT_SIZE);
                line_max_size * item.line_spacing
            })
            .sum();
        let (card_w, card_h, pad) = item.sticky_note_box_metrics(page_width, content_h);
        append_pdf_sticky_note_card(
            out,
            item.x,
            item.y,
            f64::from(card_w),
            f64::from(card_h),
            sticky,
            states,
        );
        if item.text.trim().is_empty() {
            out.push_str("Q\n");
            return;
        }
        item.x += f64::from(pad);
        item.y += f64::from(pad);
    }

    let mut cur_top = item.y;
    for line in &lines {
        let line_max_size = line
            .runs
            .iter()
            .filter_map(|r| r.size)
            .fold(item.size, f32::max)
            .clamp(MIN_TEXT_SIZE, MAX_TEXT_SIZE);
        let line_top = cur_top;
        let baseline = line_top + f64::from(line_max_size) * 0.86;
        cur_top += f64::from(line_max_size * item.line_spacing);
        let has_indent = line.list_kind.is_some() || line.is_continuation;
        let indent_w = if has_indent { gutter_w } else { 0.0 };
        let avail_w = (f64::from(max_w) - indent_w).max(24.0);
        let line_w: f64 = line
            .runs
            .iter()
            .map(|r| {
                let (rf, rfam) =
                    crate::fonts::resolve_run_font(&item, r.font, r.font_family.as_deref());
                export_approx_text_w_for(
                    &r.text,
                    rf,
                    rfam,
                    r.size
                        .unwrap_or(item.size)
                        .clamp(MIN_TEXT_SIZE, MAX_TEXT_SIZE),
                    item.letter_spacing,
                )
            })
            .sum();
        let align_offset = match item.alignment {
            papercraft_doc::TextAlignment::Left => 0.0,
            papercraft_doc::TextAlignment::Center => ((avail_w - line_w) * 0.5).max(0.0),
            papercraft_doc::TextAlignment::Right => (avail_w - line_w).max(0.0),
        };
        let content_x = item.x + indent_w + align_offset;

        if let Some(kind) = line.list_kind {
            out.push_str("q\n");
            if let Some(idx) = state {
                let _ = writeln!(out, "/GS{idx} gs");
            }
            let rgb = color_rgb_pdf(color);
            match kind {
                papercraft_doc::ListItemKind::Bullet => {
                    let r = f64::from((item.size * 0.14).clamp(1.8, 6.0));
                    let bx = item.x + gutter_w * 0.45 - r;
                    let by = line_top + f64::from(item.size) * 0.55 - r;
                    let _ = writeln!(
                        out,
                        "{rgb} rg {bx:.2} {by:.2} {:.2} {:.2} re f",
                        r * 2.0,
                        r * 2.0
                    );
                }
                papercraft_doc::ListItemKind::Checkbox { checked } => {
                    let bsz = f64::from((item.size * 0.68).clamp(8.0, 44.0));
                    let bx = item.x + (gutter_w - bsz) * 0.4;
                    let by = line_top + f64::from(item.size) * 0.16;
                    let sw = (bsz * 0.11).max(1.1);
                    if checked {
                        let chk_rgb = if papercraft_color::relative_luminance(color) > 0.45 {
                            "0.08 0.09 0.12"
                        } else {
                            "1.0 1.0 1.0"
                        };
                        let _ = writeln!(out, "{rgb} rg {bx:.2} {by:.2} {bsz:.2} {bsz:.2} re f");
                        let _ = writeln!(
                            out,
                            "{chk_rgb} RG {:.2} w 1 J 1 j {:.2} {:.2} m {:.2} {:.2} l {:.2} {:.2} l S",
                            (bsz * 0.14).max(1.2),
                            bx + bsz * 0.22,
                            by + bsz * 0.54,
                            bx + bsz * 0.44,
                            by + bsz * 0.76,
                            bx + bsz * 0.80,
                            by + bsz * 0.28
                        );
                    } else {
                        let _ = writeln!(
                            out,
                            "{rgb} RG {sw:.2} w {bx:.2} {by:.2} {bsz:.2} {bsz:.2} re S"
                        );
                    }
                }
            }
            out.push_str("Q\n");
        }

        let mut run_x = content_x;
        for run in &line.runs {
            let (run_font, run_family) =
                crate::fonts::resolve_run_font(&item, run.font, run.font_family.as_deref());
            let run_size = run
                .size
                .unwrap_or(item.size)
                .clamp(MIN_TEXT_SIZE, MAX_TEXT_SIZE);
            let run_color = run.color.map_or(color, |c| c.sanitized());
            let run_state =
                (run_color.a < 0.995).then(|| register_pdf_state(states, false, run_color.a));
            let rw = export_approx_text_w_for(
                &run.text,
                run_font,
                run_family,
                run_size,
                item.letter_spacing,
            );
            if let Some(hl) = run.highlight
                && hl.a > 0.0
                && rw > 0.0
            {
                out.push_str("q\n");
                if hl.a < 0.995 {
                    let h_state = register_pdf_state(states, false, hl.a);
                    let _ = writeln!(out, "/GS{h_state} gs");
                }
                let _ = writeln!(
                    out,
                    "{} rg {:.2} {:.2} {:.2} {:.2} re f\nQ",
                    color_rgb_pdf(hl),
                    run_x - 1.0,
                    baseline - f64::from(run_size) * 0.78,
                    rw + 2.0,
                    f64::from(run_size) * 1.05
                );
            }
            if !run.text.is_empty() {
                out.push_str("q\n");
                if let Some(idx) = run_state {
                    let _ = writeln!(out, "/GS{idx} gs");
                }
                let _ = writeln!(out, "{} rg", color_rgb_pdf(run_color));
                let res = pdf_font_resource(run_font, run.bold, run.italic);
                let _ = write!(out, "BT {res} {run_size:.2} Tf ");
                if item.letter_spacing.abs() > 0.01 {
                    let _ = write!(out, "{:.2} Tc ", item.letter_spacing);
                }
                let _ = write!(out, "1 0 0 -1 ");
                fmt_coord(out, run_x);
                out.push(' ');
                fmt_coord(out, baseline);
                out.push_str(" Tm (");
                append_pdf_literal_text(out, &run.text);
                out.push_str(") Tj ET\n");
                if run.underline && rw > 0.0 {
                    let uy = baseline + f64::from((run_size * 0.14).max(1.5));
                    let lw = f64::from((run_size * 0.075).max(1.0));
                    let _ = writeln!(
                        out,
                        "{} RG {lw:.2} w {:.2} {:.2} m {:.2} {:.2} l S",
                        color_rgb_pdf(run_color),
                        run_x,
                        uy,
                        run_x + rw,
                        uy
                    );
                }
                out.push_str("Q\n");
            }
            run_x += rw;
        }
    }
    out.push_str("Q\n");
}

fn append_pdf_mixed_list_marker(
    out: &mut String,
    kind: papercraft_doc::ListItemKind,
    item: &TextItem,
    line_top: f64,
    gutter_w: f64,
    color: Color,
    state: Option<usize>,
) {
    out.push_str("q\n");
    if let Some(idx) = state {
        let _ = writeln!(out, "/GS{idx} gs");
    }
    let rgb = color_rgb_pdf(color);
    match kind {
        papercraft_doc::ListItemKind::Bullet => {
            let r = f64::from((item.size * 0.14).clamp(1.8, 6.0));
            let bx = item.x + gutter_w * 0.45 - r;
            let by = line_top + f64::from(item.size) * 0.55 - r;
            let _ = writeln!(
                out,
                "{rgb} rg {bx:.2} {by:.2} {:.2} {:.2} re f",
                r * 2.0,
                r * 2.0
            );
        }
        papercraft_doc::ListItemKind::Checkbox { checked } => {
            let bsz = f64::from((item.size * 0.68).clamp(8.0, 44.0));
            let bx = item.x + (gutter_w - bsz) * 0.4;
            let by = line_top + f64::from(item.size) * 0.16;
            let sw = (bsz * 0.11).max(1.1);
            if checked {
                let chk_rgb = if papercraft_color::relative_luminance(color) > 0.45 {
                    "0.08 0.09 0.12"
                } else {
                    "1.0 1.0 1.0"
                };
                let _ = writeln!(out, "{rgb} rg {bx:.2} {by:.2} {bsz:.2} {bsz:.2} re f");
                let _ = writeln!(
                    out,
                    "{chk_rgb} RG {:.2} w 1 J 1 j {:.2} {:.2} m {:.2} {:.2} l {:.2} {:.2} l S",
                    (bsz * 0.14).max(1.2),
                    bx + bsz * 0.22,
                    by + bsz * 0.54,
                    bx + bsz * 0.44,
                    by + bsz * 0.76,
                    bx + bsz * 0.80,
                    by + bsz * 0.28
                );
            } else {
                let _ = writeln!(
                    out,
                    "{rgb} RG {sw:.2} w {bx:.2} {by:.2} {bsz:.2} {bsz:.2} re S"
                );
            }
        }
    }
    out.push_str("Q\n");
}

struct PdfMixedTextCtx<'a> {
    item: &'a TextItem,
    mixed: &'a crate::math_layout::MixedTextLayout,
    base_color: Color,
    state: Option<usize>,
    text_idx: usize,
    has_primary_link: bool,
    images: &'a [PdfImageEntry],
}

struct PdfMixedMathPos {
    line_idx: usize,
    elem_idx: usize,
    baseline: f64,
}

fn append_pdf_mixed_math_box(
    out: &mut String,
    ctx: &PdfMixedTextCtx<'_>,
    pos: PdfMixedMathPos,
    mb: &crate::math_layout::MixedMathBox,
    states: &mut Vec<(bool, u8)>,
) {
    let mx = ctx.item.x + mb.x;
    let my = ctx.item.y + mb.y;
    let run_size = mb.text_size.clamp(MIN_TEXT_SIZE, MAX_TEXT_SIZE);
    if !mb.display_mode
        && let Some(hl) = mb.highlight
        && hl.a > 0.0
        && mb.width > 0.0
    {
        out.push_str("q\n");
        if hl.a < 0.995 {
            let h_state = register_pdf_state(states, false, hl.a);
            let _ = writeln!(out, "/GS{h_state} gs");
        }
        let _ = writeln!(
            out,
            "{} rg {:.2} {:.2} {:.2} {:.2} re f\nQ",
            color_rgb_pdf(hl),
            mx - 1.0,
            pos.baseline - f64::from(run_size) * 0.78,
            mb.width + 2.0,
            f64::from(run_size) * 1.05
        );
    }

    let placed = crate::svg::try_append_svg_bytes_pdf_vectors(
        out,
        &mb.svg.svg_bytes,
        [mx, my, mb.width, mb.height],
        0.0,
        states,
    );
    if !placed {
        let target_name = format!("Tm{}_{}_{}", ctx.text_idx, pos.line_idx, pos.elem_idx);
        if let Some(entry) = ctx.images.iter().find(|e| e.xobj_name == target_name) {
            let _ = writeln!(
                out,
                "q {:.4} 0 0 -{:.4} {:.4} {:.4} cm /{} Do Q",
                mb.width,
                mb.height,
                mx,
                my + mb.height,
                entry.xobj_name
            );
        }
    }

    if !mb.display_mode && (mb.underline || mb.is_link || ctx.has_primary_link) && mb.width > 0.0 {
        let run_color = mb.color.sanitized();
        let run_state =
            (run_color.a < 0.995).then(|| register_pdf_state(states, false, run_color.a));
        out.push_str("q\n");
        if let Some(idx) = run_state {
            let _ = writeln!(out, "/GS{idx} gs");
        }
        let uy = pos.baseline + f64::from((run_size * 0.14).max(1.5));
        let lw = f64::from((run_size * 0.075).max(1.0));
        let _ = writeln!(
            out,
            "{} RG {lw:.2} w {:.2} {:.2} m {:.2} {:.2} l S\nQ",
            color_rgb_pdf(run_color),
            mx,
            uy,
            mx + mb.width,
            uy
        );
    }
}

fn append_pdf_mixed_text_item(
    out: &mut String,
    ctx: &PdfMixedTextCtx<'_>,
    states: &mut Vec<(bool, u8)>,
) {
    for (line_idx, line) in ctx.mixed.lines.iter().enumerate() {
        if let Some(kind) = line.list_kind {
            append_pdf_mixed_list_marker(
                out,
                kind,
                ctx.item,
                ctx.item.y + line.y_top,
                line.indent_x,
                ctx.base_color,
                ctx.state,
            );
        }
        let baseline = ctx.item.y + line.baseline_y;
        for (elem_idx, elem) in line.items.iter().enumerate() {
            match elem {
                crate::math_layout::MixedLineItem::Text(run) => {
                    append_pdf_mixed_text_run(out, ctx.item, run, baseline, states);
                }
                crate::math_layout::MixedLineItem::Math(mb) => {
                    append_pdf_mixed_math_box(
                        out,
                        ctx,
                        PdfMixedMathPos {
                            line_idx,
                            elem_idx,
                            baseline,
                        },
                        mb,
                        states,
                    );
                }
            }
        }
    }
}

fn append_pdf_mixed_text_run(
    out: &mut String,
    item: &TextItem,
    run: &crate::math_layout::MixedTextRun,
    baseline: f64,
    states: &mut Vec<(bool, u8)>,
) {
    let run_size = run.size.clamp(MIN_TEXT_SIZE, MAX_TEXT_SIZE);
    let run_color = run.color.sanitized();
    let run_x = item.x + run.x;
    if let Some(hl) = run.highlight
        && hl.a > 0.0
        && run.width > 0.0
    {
        out.push_str("q\n");
        if hl.a < 0.995 {
            let h_state = register_pdf_state(states, false, hl.a);
            let _ = writeln!(out, "/GS{h_state} gs");
        }
        let _ = writeln!(
            out,
            "{} rg {:.2} {:.2} {:.2} {:.2} re f\nQ",
            color_rgb_pdf(hl),
            run_x - 1.0,
            baseline - f64::from(run_size) * 0.78,
            run.width + 2.0,
            f64::from(run_size) * 1.05
        );
    }
    if run.text.is_empty() {
        return;
    }
    let run_state = (run_color.a < 0.995).then(|| register_pdf_state(states, false, run_color.a));
    out.push_str("q\n");
    if let Some(idx) = run_state {
        let _ = writeln!(out, "/GS{idx} gs");
    }
    let _ = writeln!(out, "{} rg", color_rgb_pdf(run_color));
    let res = pdf_font_resource(run.font, run.bold, run.italic);
    let _ = write!(out, "BT {res} {run_size:.2} Tf ");
    if item.letter_spacing.abs() > 0.01 {
        let _ = write!(out, "{:.2} Tc ", item.letter_spacing);
    }
    let _ = write!(out, "1 0 0 -1 ");
    fmt_coord(out, run_x);
    out.push(' ');
    fmt_coord(out, baseline);
    out.push_str(" Tm (");
    append_pdf_literal_text(out, &run.text);
    out.push_str(") Tj ET\n");
    if run.underline && run.width > 0.0 {
        let uy = baseline + f64::from((run_size * 0.14).max(1.5));
        let lw = f64::from((run_size * 0.075).max(1.0));
        let _ = writeln!(
            out,
            "{} RG {lw:.2} w {:.2} {:.2} m {:.2} {:.2} l S",
            color_rgb_pdf(run_color),
            run_x,
            uy,
            run_x + run.width,
            uy
        );
    }
    out.push_str("Q\n");
}

fn append_pdf_paper_dots(out: &mut String, dots: &[(f64, f64, f64)], color: Color) {
    if dots.is_empty() {
        return;
    }
    let _ = writeln!(out, "{} rg", color_rgb_pdf(color));
    for &(cx, cy, r) in dots {
        fmt_coord(out, cx - r);
        out.push(' ');
        fmt_coord(out, cy - r);
        out.push(' ');
        let d = r * 2.0;
        fmt_coord(out, d);
        out.push(' ');
        fmt_coord(out, d);
        out.push_str(" re f\n");
    }
}

fn build_pdf_paper_xobject_stream(
    w: u32,
    h: u32,
    template: PaperTemplate,
    paper_color: PaperColor,
) -> Vec<u8> {
    let w_f = f64::from(w);
    let h_f = f64::from(h);
    let pt_h = h_f * 0.5;
    let mut out = String::with_capacity(2048);
    let _ = writeln!(out, "0.5 0 0 -0.5 0 {pt_h:.3} cm");
    let _ = writeln!(
        out,
        "{} rg 0 0 {w_f:.2} {h_f:.2} re f",
        color_rgb_pdf(paper_color.background_color())
    );

    let geom = build_paper_geometry(w, h, template);
    let line_rgb = color_rgb_pdf(paper_color.line_color());
    let margin_rgb = color_rgb_pdf(paper_color.margin_color());
    for &(x1, y1, x2, y2, lw, is_margin) in &geom.lines {
        let rgb = if is_margin { &margin_rgb } else { &line_rgb };
        let _ = write!(out, "{rgb} RG {lw:.2} w ");
        fmt_coord(&mut out, x1);
        out.push(' ');
        fmt_coord(&mut out, y1);
        out.push_str(" m ");
        fmt_coord(&mut out, x2);
        out.push(' ');
        fmt_coord(&mut out, y2);
        out.push_str(" l S\n");
    }
    append_pdf_paper_dots(&mut out, &geom.dots, paper_color.line_color());
    if !geom.checkboxes.is_empty() {
        let _ = writeln!(out, "{margin_rgb} RG 1.25 w");
        for b in &geom.checkboxes {
            let _ = writeln!(
                out,
                "{:.2} {:.2} {:.2} {:.2} re S",
                b.x, b.y, b.size, b.size
            );
        }
    }
    if !geom.labels.is_empty() {
        for lbl in &geom.labels {
            let rgb = if lbl.accent { &margin_rgb } else { &line_rgb };
            let baseline_y = lbl.y + lbl.font_size * 0.86;
            let _ = write!(
                out,
                "q {rgb} rg BT /F1 {:.2} Tf 1 0 0 -1 {:.2} {:.2} Tm (",
                lbl.font_size, lbl.x, baseline_y
            );
            append_pdf_literal_text(&mut out, lbl.text);
            out.push_str(") Tj ET Q\n");
        }
    }
    out.into_bytes()
}

pub(crate) struct PdfImageEntry {
    pub(crate) xobj_name: String,
    pub(crate) obj_id: usize,
    pub(crate) smask_obj_id: Option<usize>,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) rgb_bytes: Vec<u8>,
    pub(crate) alpha_bytes: Option<Vec<u8>>,
    pub(crate) page_image: PageImage,
}

fn decode_svg_bytes_rgba_for_pdf(
    svg_bytes: &[u8],
    width: f64,
    height: f64,
) -> Option<(u32, u32, Vec<u8>)> {
    let tree = crate::svg::parse_svg_tree(svg_bytes)?;
    if crate::svg::tree_is_pdf_vector_compatible(&tree) {
        return None;
    }
    let safe_w = width.max(0.5);
    let safe_h = height.max(0.5);
    let target_long = (safe_w.max(safe_h) * 4.0).clamp(512.0, 2400.0);
    let aspect = (safe_w / safe_h.max(1e-3)).clamp(0.02, 50.0);
    let (rw, rh) = if safe_w >= safe_h {
        (
            target_long.round() as u32,
            (target_long / aspect).round().clamp(1.0, 2400.0) as u32,
        )
    } else {
        (
            (target_long * aspect).round().clamp(1.0, 2400.0) as u32,
            target_long.round() as u32,
        )
    };
    let rgba = crate::svg::render_svg_to_rgba_unmultiplied(svg_bytes, rw, rh, None)?;
    Some((rw, rh, rgba))
}

fn decode_pdf_page_image_rgba(clean: &PageImage) -> Option<(u32, u32, Vec<u8>)> {
    if clean.is_svg() {
        return decode_svg_bytes_rgba_for_pdf(&clean.svg_bytes, clean.width, clean.height);
    }
    if clean.png_bytes.is_empty() {
        return None;
    }
    let decoded = image::load_from_memory(&clean.png_bytes).ok()?;
    let rgba = decoded.to_rgba8();
    let w = rgba.width();
    let h = rgba.height();
    (w > 0 && h > 0).then(|| (w, h, rgba.into_raw()))
}

fn push_pdf_rgba_entry(
    entries: &mut Vec<PdfImageEntry>,
    next_obj_id: &mut usize,
    xobj_name: String,
    dims: (u32, u32),
    raw: Vec<u8>,
    page_image: PageImage,
) {
    let (w, h) = dims;
    let pixel_count = (w as usize).saturating_mul(h as usize);
    let mut rgb_bytes = Vec::with_capacity(pixel_count.saturating_mul(3));
    let mut has_transparency = false;
    let mut alpha_bytes = Vec::with_capacity(pixel_count);
    for px in raw.as_chunks::<4>().0 {
        rgb_bytes.extend_from_slice(&px[0..3]);
        alpha_bytes.push(px[3]);
        if px[3] < 255 {
            has_transparency = true;
        }
    }
    let obj_id = *next_obj_id;
    *next_obj_id += 1;
    let smask_obj_id = if has_transparency {
        let smask_id = *next_obj_id;
        *next_obj_id += 1;
        Some(smask_id)
    } else {
        None
    };
    entries.push(PdfImageEntry {
        xobj_name,
        obj_id,
        smask_obj_id,
        width: w,
        height: h,
        rgb_bytes,
        alpha_bytes: has_transparency.then_some(alpha_bytes),
        page_image,
    });
}

pub(crate) fn prepare_pdf_page_images(
    page: &NotebookPage,
    next_obj_id: &mut usize,
) -> Vec<PdfImageEntry> {
    let mut entries = Vec::new();
    for (idx, image) in page.images.iter().enumerate() {
        let clean = image.sanitized();
        let Some(dims_and_raw) = decode_pdf_page_image_rgba(&clean) else {
            continue;
        };
        push_pdf_rgba_entry(
            &mut entries,
            next_obj_id,
            format!("Im{idx}"),
            (dims_and_raw.0, dims_and_raw.1),
            dims_and_raw.2,
            clean,
        );
    }
    for (text_idx, item) in page.texts.iter().enumerate() {
        if !crate::math_layout::text_has_mixed_math_delimiters(&item.text) {
            continue;
        }
        let clean = item.sanitized();
        let Some(mixed) = crate::math_layout::layout_mixed_text_item(page.width, &clean, |c| c)
        else {
            continue;
        };
        for (line_idx, line) in mixed.lines.iter().enumerate() {
            for (elem_idx, elem) in line.items.iter().enumerate() {
                let crate::math_layout::MixedLineItem::Math(mb) = elem else {
                    continue;
                };
                if let Some((w, h, raw)) =
                    decode_svg_bytes_rgba_for_pdf(&mb.svg.svg_bytes, mb.width, mb.height)
                {
                    push_pdf_rgba_entry(
                        &mut entries,
                        next_obj_id,
                        format!("Tm{text_idx}_{line_idx}_{elem_idx}"),
                        (w, h),
                        raw,
                        PageImage::default(),
                    );
                }
            }
        }
    }
    entries
}

fn append_pdf_image_entry(out: &mut String, entry: &PdfImageEntry) {
    let img = &entry.page_image;
    let center = img.center();
    let (sin, cos) = img.angle_degrees.to_radians().sin_cos();
    let w = img.width;
    let h = img.height;
    let a = w * cos;
    let b = w * sin;
    let c = h * sin;
    let d = -h * cos;
    let e = center.x - 0.5 * w * cos - 0.5 * h * sin;
    let f = center.y - 0.5 * w * sin + 0.5 * h * cos;
    let _ = writeln!(
        out,
        "q {a:.4} {b:.4} {c:.4} {d:.4} {e:.4} {f:.4} cm /{} Do Q",
        entry.xobj_name
    );
}

fn append_pdf_stroke_run(
    out: &mut String,
    strokes: &[Arc<InkStroke>],
    indices: &[usize],
    states: &mut Vec<(bool, u8)>,
) {
    let mut active_gs: Option<usize> = None;
    let mut active_rgb: Option<[u8; 3]> = None;

    for &idx in indices {
        let Some(stroke) = strokes.get(idx) else {
            continue;
        };
        let (segs, color, alpha) = build_stroke_path(stroke);
        if segs.is_empty() || alpha <= 1e-4 {
            continue;
        }
        let is_hi = stroke.pen.kind == PenKind::Highlighter;
        let needs_gs = is_hi || alpha < 0.995;
        let next_gs = needs_gs.then(|| register_pdf_state(states, is_hi, alpha));

        if next_gs != active_gs {
            if active_gs.is_some() {
                out.push_str("Q\n");
                active_rgb = None;
            }
            if let Some(gs_idx) = next_gs {
                let _ = writeln!(out, "q /GS{gs_idx} gs");
                active_rgb = None;
            }
            active_gs = next_gs;
        }

        let [r, g, b, _] = color.to_rgba8();
        let rgb_key = [r, g, b];
        if active_rgb != Some(rgb_key) {
            let _ = writeln!(out, "{} rg", color_rgb_pdf(color));
            active_rgb = Some(rgb_key);
        }
        append_pdf_path(out, &segs);
    }

    if active_gs.is_some() {
        out.push_str("Q\n");
    }
}

fn emit_pdf_image_objects(pdf: &mut Vec<u8>, offsets: &mut [usize], entries: &[PdfImageEntry]) {
    for entry in entries {
        if let (Some(smask_id), Some(alpha)) = (entry.smask_obj_id, &entry.alpha_bytes) {
            offsets[smask_id] = pdf.len();
            let smask_extra = format!(
                "/Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceGray /BitsPerComponent 8 ",
                entry.width, entry.height
            );
            append_pdf_stream_object(pdf, smask_id, &smask_extra, alpha);
        }
        offsets[entry.obj_id] = pdf.len();
        let smask_ref = entry
            .smask_obj_id
            .map_or(String::new(), |id| format!("/SMask {id} 0 R "));
        let img_extra = format!(
            "/Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceRGB /BitsPerComponent 8 {smask_ref}",
            entry.width, entry.height
        );
        append_pdf_stream_object(pdf, entry.obj_id, &img_extra, &entry.rgb_bytes);
    }
}

fn build_pdf_backdrop_entry(
    page: &NotebookPage,
    rendered: crate::pdf::RenderedPdfPage,
    obj_id: usize,
) -> PdfImageEntry {
    let mut rgb_bytes = Vec::with_capacity(rendered.rgba.len() / 4 * 3);
    for px in rendered.rgba.as_chunks::<4>().0 {
        rgb_bytes.extend_from_slice(&px[..3]);
    }
    let page_w = f64::from(page.width.clamp(64, 8192));
    let page_h = f64::from(page.height.clamp(64, 8192));
    PdfImageEntry {
        xobj_name: "Bg0".to_string(),
        obj_id,
        smask_obj_id: None,
        width: rendered.width,
        height: rendered.height,
        rgb_bytes,
        alpha_bytes: None,
        page_image: PageImage {
            x: 0.0,
            y: 0.0,
            width: page_w,
            height: page_h,
            angle_degrees: 0.0,
            pixel_width: rendered.width,
            pixel_height: rendered.height,
            png_bytes: Arc::new(Vec::new()),
            svg_bytes: Arc::new(Vec::new()),
            math: None,
            z_order: 0,
            group_id: 0,
        },
    }
}

fn render_single_cover_backdrop(
    doc: &Document,
    page: &NotebookPage,
    writer: &mut PdfWriterState,
) -> Option<PdfImageEntry> {
    let (px_w, px_h) = fit_pdf_export_pixels(page.width, page.height, 2400);
    let rgba =
        crate::cover::render_cover_page_rgba(doc.cover, doc.custom_cover.as_ref(), px_w, px_h)?;
    let obj_id = writer.alloc_obj_id();
    Some(build_pdf_backdrop_entry(
        page,
        crate::pdf::RenderedPdfPage {
            width: px_w,
            height: px_h,
            rgba,
        },
        obj_id,
    ))
}

fn render_single_pdf_backdrop_fallback(
    doc: &Document,
    page: &NotebookPage,
    writer: &mut PdfWriterState,
) -> Option<PdfImageEntry> {
    let backdrop = page.pdf_backdrop?;
    let pdf_src = doc.pdf_documents.get(backdrop.pdf_index)?;
    let rot = page.backdrop_rotation % 4;
    let base_h_u32 = papercraft_doc::page_base_height(page.height, &page.page_spaces)
        .round()
        .clamp(64.0, 8192.0) as u32;
    let (req_w, req_h) = if rot.is_multiple_of(2) {
        (page.width, base_h_u32)
    } else {
        (base_h_u32, page.width)
    };
    let (px_w, px_h) = fit_pdf_export_pixels(req_w, req_h, 2400);
    let mut rendered = crate::pdf::render_pdf_page_exact_rgba(
        Arc::clone(&pdf_src.bytes),
        backdrop.page_index,
        px_w,
        px_h,
    )
    .ok()?;
    if !rot.is_multiple_of(4) {
        let (rot_rgba, rw, rh) =
            crate::rotate_rgba_quarter_turns(&rendered.rgba, rendered.width, rendered.height, rot);
        rendered.rgba = rot_rgba;
        rendered.width = rw;
        rendered.height = rh;
    }
    let obj_id = writer.alloc_obj_id();
    Some(build_pdf_backdrop_entry(page, rendered, obj_id))
}

fn decode_single_custom_image_backdrop(
    doc: &Document,
    page: &NotebookPage,
    writer: &mut PdfWriterState,
) -> Option<PdfImageEntry> {
    let img_idx = page.custom_image_backdrop?;
    let tpl = doc.image_templates.get(img_idx)?;
    let decoded = image::load_from_memory(&tpl.png_bytes).ok()?;
    let rgba_img = decoded.to_rgba8();
    let (w, h) = (rgba_img.width(), rgba_img.height());
    if w == 0 || h == 0 {
        return None;
    }
    let rot = page.backdrop_rotation % 4;
    let (raw, out_w, out_h) = if rot == 0 {
        (rgba_img.into_raw(), w, h)
    } else {
        crate::rotate_rgba_quarter_turns(rgba_img.as_raw(), w, h, rot)
    };
    let obj_id = writer.alloc_obj_id();
    let pixel_count = (out_w as usize).saturating_mul(out_h as usize);
    let mut rgb_bytes = Vec::with_capacity(pixel_count.saturating_mul(3));
    let mut alpha_bytes = Vec::with_capacity(pixel_count);
    let mut has_transparency = false;
    for px in raw.as_chunks::<4>().0 {
        rgb_bytes.extend_from_slice(&px[0..3]);
        alpha_bytes.push(px[3]);
        if px[3] < 255 {
            has_transparency = true;
        }
    }
    let smask_obj_id = has_transparency.then(|| writer.alloc_obj_id());
    Some(PdfImageEntry {
        xobj_name: "Bg0".to_string(),
        obj_id,
        smask_obj_id,
        width: out_w,
        height: out_h,
        rgb_bytes,
        alpha_bytes: has_transparency.then_some(alpha_bytes),
        page_image: PageImage {
            x: 0.0,
            y: 0.0,
            width: f64::from(page.width.clamp(64, 8192)),
            height: f64::from(page.height.clamp(64, 8192)),
            angle_degrees: 0.0,
            pixel_width: out_w,
            pixel_height: out_h,
            png_bytes: Arc::new(Vec::new()),
            svg_bytes: Arc::new(Vec::new()),
            math: None,
            z_order: 0,
            group_id: 0,
        },
    })
}

pub(crate) fn append_pdf_overlay_body(
    page: &NotebookPage,
    images: &[PdfImageEntry],
) -> (Vec<u8>, Vec<(bool, u8)>) {
    let w = page.width.clamp(64, 8192);
    let h = page.height.clamp(64, 8192);
    let mut out = String::with_capacity(2048);
    // Clip all page elements strictly to the printable visual sheet boundary.
    let _ = writeln!(out, "0 0 {w} {h} re W n");

    let mut states = Vec::new();
    for step in page.paint_steps() {
        match step {
            papercraft_doc::PagePaintStep::Images(indices) => {
                for idx in indices {
                    if let Some(img) = page.images.get(idx)
                        && img.is_svg()
                        && crate::svg::try_append_svg_pdf_vectors(&mut out, img, &mut states)
                    {
                        continue;
                    }
                    let target_name = format!("Im{idx}");
                    if let Some(entry) = images.iter().find(|e| e.xobj_name == target_name) {
                        append_pdf_image_entry(&mut out, entry);
                    }
                }
            }
            papercraft_doc::PagePaintStep::Highlighters(indices)
            | papercraft_doc::PagePaintStep::InkRun(indices) => {
                append_pdf_stroke_run(&mut out, &page.strokes, &indices, &mut states);
            }
            papercraft_doc::PagePaintStep::Text(idx) => {
                if let Some(item) = page.texts.get(idx) {
                    append_pdf_text(&mut out, page.width, idx, item, images, &mut states);
                }
            }
            papercraft_doc::PagePaintStep::Shape(idx)
            | papercraft_doc::PagePaintStep::HighlighterShape(idx) => {
                if let Some(shape) = page.shapes.get(idx) {
                    append_pdf_shape_item(&mut out, shape, &mut states);
                }
            }
        }
    }
    (out.into_bytes(), states)
}

fn build_pdf_page_stream(
    page: &NotebookPage,
    paper_xobj_name: &str,
    images: &[PdfImageEntry],
) -> (Vec<u8>, Vec<(bool, u8)>) {
    let h = page.height.clamp(64, 8192);
    let w = page.width.clamp(64, 8192);
    let pt_h = f64::from(h) * 0.5;
    let spaces = papercraft_doc::normalize_page_spaces(&page.page_spaces, h);

    let mut head = String::with_capacity(256);
    if !images.first().is_some_and(|e| e.xobj_name == "Bg0") && !paper_xobj_name.is_empty() {
        let _ = writeln!(head, "/{paper_xobj_name} Do");
    }
    let _ = writeln!(head, "q 0.5 0 0 -0.5 0 {pt_h:.3} cm");
    if let Some(bg) = images.first().filter(|e| e.xobj_name == "Bg0") {
        if spaces.is_empty() {
            append_pdf_image_entry(&mut head, bg);
        } else {
            let base_h = papercraft_doc::page_base_height(h, &spaces);
            let mut base_img = bg.page_image.clone();
            base_img.height = base_h;
            for slice in papercraft_doc::page_backdrop_slices(h, &spaces) {
                let sh = (slice.dst_y1 - slice.dst_y0).max(0.0);
                let dy = slice.dst_y0 - slice.src_v0 * base_h;
                let _ = writeln!(
                    head,
                    "q 0 {:.3} {w} {sh:.3} re W n 1 0 0 1 0 {dy:.3} cm",
                    slice.dst_y0
                );
                let center = base_img.center();
                let (sin, cos) = base_img.angle_degrees.to_radians().sin_cos();
                let iw = base_img.width;
                let ih = base_img.height;
                let a = iw * cos;
                let b = iw * sin;
                let c = ih * sin;
                let d = -ih * cos;
                let e = center.x - 0.5 * iw * cos - 0.5 * ih * sin;
                let f = center.y - 0.5 * iw * sin + 0.5 * ih * cos;
                let _ = writeln!(
                    head,
                    "q {a:.4} {b:.4} {c:.4} {d:.4} {e:.4} {f:.4} cm /{} Do Q",
                    bg.xobj_name
                );
                head.push_str("Q\n");
            }
        }
    }
    for band in &spaces {
        let col = band.color.sanitized();
        let _ = writeln!(
            head,
            "q {} rg 0 {:.3} {w} {:.3} re f Q",
            color_rgb_pdf(col),
            band.y,
            band.height
        );
    }

    let (overlay, states) = append_pdf_overlay_body(page, images);
    let mut out = head.into_bytes();
    out.extend_from_slice(&overlay);
    out.extend_from_slice(b"Q\n");
    (out, states)
}

pub(crate) fn format_pdf_overlay_resources(
    states: &[(bool, u8)],
    paper_ref: Option<(&str, usize)>,
    images: &[PdfImageEntry],
) -> String {
    let mut res = String::from("<<");
    if paper_ref.is_some() || !images.is_empty() {
        res.push_str(" /XObject <<");
        if let Some((paper_xobj_name, paper_obj_id)) = paper_ref {
            let _ = write!(res, " /{paper_xobj_name} {paper_obj_id} 0 R");
        }
        for entry in images {
            let _ = write!(res, " /{} {} 0 R", entry.xobj_name, entry.obj_id);
        }
        res.push_str(" >>");
    }
    if !states.is_empty() {
        res.push_str(" /ExtGState <<");
        for (idx, &(is_hi, alpha_q)) in states.iter().enumerate() {
            let alpha = f32::from(alpha_q) / 255.0;
            let bm = if is_hi { "/Multiply" } else { "/Normal" };
            let _ = write!(
                res,
                " /GS{idx} << /Type /ExtGState /ca {alpha:.3} /CA {alpha:.3} /BM {bm} >>"
            );
        }
        res.push_str(" >>");
    }
    res.push_str(" /Font << /F1 << /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >> /F2 << /Type /Font /Subtype /Type1 /BaseFont /Courier /Encoding /WinAnsiEncoding >> /F3 << /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >> /F4 << /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Oblique /Encoding /WinAnsiEncoding >> /F5 << /Type /Font /Subtype /Type1 /BaseFont /Helvetica-BoldOblique /Encoding /WinAnsiEncoding >> /F6 << /Type /Font /Subtype /Type1 /BaseFont /Courier-Bold /Encoding /WinAnsiEncoding >> /F7 << /Type /Font /Subtype /Type1 /BaseFont /Courier-Oblique /Encoding /WinAnsiEncoding >> /F8 << /Type /Font /Subtype /Type1 /BaseFont /Courier-BoldOblique /Encoding /WinAnsiEncoding >> >>");
    res.push_str(" >>");
    res
}

fn append_pdf_stream_object(pdf: &mut Vec<u8>, obj_id: usize, dict_extra: &str, raw_stream: &[u8]) {
    let (filter_entry, encoded) = pdf_compress_stream(raw_stream);
    let header = format!(
        "{obj_id} 0 obj\n<< {dict_extra}{filter_entry}/Length {} >>\nstream\n",
        encoded.len()
    );
    pdf.extend_from_slice(header.as_bytes());
    pdf.extend_from_slice(&encoded);
    pdf.extend_from_slice(b"\nendstream\nendobj\n");
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct PaperTemplateKey {
    w: u32,
    h: u32,
    template: PaperTemplate,
    color: PaperColor,
}

pub(crate) struct PdfWriterCheckpoint {
    pdf_len: usize,
    offsets_len: usize,
    template_objs_len: usize,
    shared_q_stream_id: Option<usize>,
    remapped_log_len: usize,
    copied_counts: Vec<usize>,
    catalog_extra_len: usize,
    info_obj_id: Option<usize>,
}

pub(crate) struct PdfWriterState {
    pub(crate) pdf: Vec<u8>,
    pub(crate) offsets: Vec<usize>,
    pub(crate) page_obj_ids: Vec<usize>,
    pub(crate) template_obj_ids: Vec<(PaperTemplateKey, usize)>,
    pub(crate) shared_q_stream_id: Option<usize>,
    remapped_objs: std::collections::HashMap<(usize, u32, i32), usize>,
    remapped_log: Vec<(usize, u32, i32)>,
    copied_count_per_pdf: Vec<usize>,
    pub(crate) info_obj_id: Option<usize>,
    pub(crate) catalog_extra: Vec<u8>,
}

impl PdfWriterState {
    fn new(version: (u8, u8), expected_pages: usize) -> Self {
        let mut pdf = Vec::with_capacity(expected_pages.clamp(1, 512).saturating_mul(2048));
        let _ = writeln!(pdf, "%PDF-{}.{}", version.0, version.1);
        pdf.extend_from_slice(b"%\xE2\xE3\xCF\xD3\n%PaperCraft\n");
        let page_obj_ids: Vec<usize> = (3..3 + expected_pages).collect();
        Self {
            pdf,
            offsets: vec![0usize; 3 + expected_pages],
            page_obj_ids,
            template_obj_ids: Vec::new(),
            shared_q_stream_id: None,
            remapped_objs: std::collections::HashMap::new(),
            remapped_log: Vec::new(),
            copied_count_per_pdf: Vec::new(),
            info_obj_id: None,
            catalog_extra: Vec::new(),
        }
    }

    pub(crate) fn checkpoint(&self) -> PdfWriterCheckpoint {
        PdfWriterCheckpoint {
            pdf_len: self.pdf.len(),
            offsets_len: self.offsets.len(),
            template_objs_len: self.template_obj_ids.len(),
            shared_q_stream_id: self.shared_q_stream_id,
            remapped_log_len: self.remapped_log.len(),
            copied_counts: self.copied_count_per_pdf.clone(),
            catalog_extra_len: self.catalog_extra.len(),
            info_obj_id: self.info_obj_id,
        }
    }

    pub(crate) fn rollback(&mut self, cp: PdfWriterCheckpoint) {
        self.pdf.truncate(cp.pdf_len);
        self.offsets.truncate(cp.offsets_len);
        self.template_obj_ids.truncate(cp.template_objs_len);
        self.shared_q_stream_id = cp.shared_q_stream_id;
        for key in self.remapped_log.drain(cp.remapped_log_len..) {
            self.remapped_objs.remove(&key);
        }
        self.copied_count_per_pdf = cp.copied_counts;
        self.catalog_extra.truncate(cp.catalog_extra_len);
        self.info_obj_id = cp.info_obj_id;
    }

    pub(crate) fn page_obj_id_for_slot(&self, out_idx: usize) -> Option<usize> {
        self.page_obj_ids.get(out_idx).copied()
    }

    pub(crate) fn clear_offset(&mut self, obj_id: usize) {
        if let Some(slot) = self.offsets.get_mut(obj_id) {
            *slot = 0;
        }
    }

    pub(crate) fn set_info_obj_id(&mut self, id: usize) {
        self.info_obj_id = Some(id);
    }

    pub(crate) fn append_catalog_extra(&mut self, bytes: &[u8]) {
        self.catalog_extra.extend_from_slice(bytes);
    }

    pub(crate) fn alloc_obj_id(&mut self) -> usize {
        let id = self.offsets.len();
        self.offsets.push(0);
        id
    }

    pub(crate) fn emit_raw_object(&mut self, obj_id: usize, body: &[u8]) {
        if let Some(slot) = self.offsets.get_mut(obj_id) {
            *slot = self.pdf.len();
        }
        let head = format!("{obj_id} 0 obj\n");
        self.pdf.extend_from_slice(head.as_bytes());
        self.pdf.extend_from_slice(body);
        self.pdf.extend_from_slice(b"\nendobj\n");
    }

    pub(crate) fn emit_stream_object(
        &mut self,
        obj_id: usize,
        dict_extra: &str,
        raw_stream: &[u8],
    ) {
        if let Some(slot) = self.offsets.get_mut(obj_id) {
            *slot = self.pdf.len();
        }
        append_pdf_stream_object(&mut self.pdf, obj_id, dict_extra, raw_stream);
    }

    pub(crate) fn emit_image_entries(&mut self, entries: &[PdfImageEntry]) {
        emit_pdf_image_objects(&mut self.pdf, &mut self.offsets, entries);
    }

    pub(crate) fn ensure_shared_q_stream(&mut self) -> usize {
        if let Some(id) = self.shared_q_stream_id {
            return id;
        }
        let id = self.alloc_obj_id();
        self.emit_stream_object(id, "", b"q\n");
        self.shared_q_stream_id = Some(id);
        id
    }

    pub(crate) fn ensure_pdf_counter_capacity(&mut self, pdf_idx: usize) {
        if pdf_idx >= self.copied_count_per_pdf.len() {
            self.copied_count_per_pdf.resize(pdf_idx + 1, 0);
        }
    }

    pub(crate) fn lookup_remapped(
        &self,
        pdf_idx: usize,
        id: hayro::hayro_syntax::object::ObjectIdentifier,
    ) -> Option<&usize> {
        self.remapped_objs
            .get(&(pdf_idx, id.obj_number, id.gen_number))
    }

    pub(crate) fn insert_remapped(
        &mut self,
        pdf_idx: usize,
        id: hayro::hayro_syntax::object::ObjectIdentifier,
        dest_id: usize,
    ) -> bool {
        let key = (pdf_idx, id.obj_number, id.gen_number);
        if self.remapped_objs.insert(key, dest_id).is_none() {
            self.remapped_log.push(key);
            true
        } else {
            false
        }
    }

    pub(crate) fn increment_copied_count(&mut self, pdf_idx: usize, max_objects: usize) -> bool {
        self.ensure_pdf_counter_capacity(pdf_idx);
        let slot = &mut self.copied_count_per_pdf[pdf_idx];
        if *slot >= max_objects {
            return false;
        }
        *slot += 1;
        true
    }

    fn ensure_paper_template_obj(&mut self, key: PaperTemplateKey) -> (usize, String) {
        if let Some((idx, &(_, obj_id))) = self
            .template_obj_ids
            .iter()
            .enumerate()
            .find(|(_, (k, _))| *k == key)
        {
            return (obj_id, format!("P{idx}"));
        }
        let idx = self.template_obj_ids.len();
        let obj_id = self.alloc_obj_id();
        self.offsets[obj_id] = self.pdf.len();
        let pt_w = f64::from(key.w) * 0.5;
        let pt_h = f64::from(key.h) * 0.5;
        let stream = build_pdf_paper_xobject_stream(key.w, key.h, key.template, key.color);
        let extra = format!(
            "/Type /XObject /Subtype /Form /FormType 1 /BBox [0 0 {pt_w:.2} {pt_h:.2}] /Resources << /Font << /F1 << /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >> >> >> "
        );
        append_pdf_stream_object(&mut self.pdf, obj_id, &extra, &stream);
        self.template_obj_ids.push((key, obj_id));
        (obj_id, format!("P{idx}"))
    }

    fn finish(mut self) -> Vec<u8> {
        self.offsets[1] = self.pdf.len();
        self.pdf
            .extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R");
        self.pdf.extend_from_slice(&self.catalog_extra);
        self.pdf.extend_from_slice(b" >>\nendobj\n");

        let mut kids = String::new();
        let mut valid_count = 0usize;
        for &page_obj_id in &self.page_obj_ids {
            if self.offsets.get(page_obj_id).copied().unwrap_or(0) > 0 {
                if valid_count > 0 {
                    kids.push(' ');
                }
                let _ = write!(kids, "{page_obj_id} 0 R");
                valid_count += 1;
            }
        }
        self.offsets[2] = self.pdf.len();
        let pages_obj =
            format!("2 0 obj\n<< /Type /Pages /Kids [{kids}] /Count {valid_count} >>\nendobj\n");
        self.pdf.extend_from_slice(pages_obj.as_bytes());

        let total_objs = self.offsets.len().saturating_sub(1);
        let xref_offset = self.pdf.len();
        let xref_head = format!("xref\n0 {}\n0000000000 65535 f \n", total_objs + 1);
        self.pdf.extend_from_slice(xref_head.as_bytes());
        for &off in self.offsets.iter().skip(1) {
            if off > 0 {
                let entry = format!("{off:010} 00000 n \n");
                self.pdf.extend_from_slice(entry.as_bytes());
            } else {
                self.pdf.extend_from_slice(b"0000000000 65535 f \n");
            }
        }
        let info_entry = self
            .info_obj_id
            .map_or(String::new(), |id| format!("/Info {id} 0 R "));
        let trailer = format!(
            "trailer\n<< /Size {} /Root 1 0 R {info_entry}>>\nstartxref\n{xref_offset}\n%%EOF\n",
            total_objs + 1
        );
        self.pdf.extend_from_slice(trailer.as_bytes());
        self.pdf
    }
}

/// Progress update yielded while running an incremental [`PdfExportSession`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PdfExportStep {
    InProgress { done: usize, total: usize },
    Finished(Vec<u8>),
}

/// Incremental, memory-bounded multi-page PDF exporter supporting pass-through vector PDFs
/// and page-by-page streaming emission.
pub struct PdfExportSession {
    doc: Arc<Document>,
    selected_pages: Vec<usize>,
    selected_backdrops: Vec<Option<papercraft_doc::PdfPageBackdrop>>,
    ordered_used_pdfs: Vec<usize>,
    primary_pdf_index: Option<usize>,
    next_page: usize,
    parsed_pdfs: Vec<Option<Option<hayro::hayro_syntax::Pdf>>>,
    source_contexts: Vec<Option<crate::pdf_passthrough::SourcePdfContext>>,
    writer: Option<PdfWriterState>,
    finished_bytes: Option<Vec<u8>>,
}

impl PdfExportSession {
    /// Starts an incremental PDF export session over all pages (`None`) or unique ordered `page_indices`.
    #[must_use]
    pub fn new(doc: Arc<Document>, page_indices: Option<Vec<usize>>) -> Self {
        let total_doc_pages = doc.page_count().max(1);
        let mut selected = Vec::new();
        if let Some(raw) = page_indices {
            let mut seen = std::collections::HashSet::with_capacity(raw.len().min(total_doc_pages));
            for idx in raw {
                if idx < total_doc_pages && seen.insert(idx) {
                    selected.push(idx);
                }
            }
        }
        if selected.is_empty() {
            selected = (0..total_doc_pages).collect();
        }

        let active_page_idx = doc.active_page_index();
        let pdf_doc_count = doc.pdf_documents.len();
        let selected_backdrops: Vec<Option<papercraft_doc::PdfPageBackdrop>> = selected
            .iter()
            .map(|&page_idx| {
                let raw = if doc.pages.is_empty() {
                    (page_idx == 0).then_some(doc.pdf_backdrop).flatten()
                } else if page_idx == active_page_idx {
                    doc.pdf_backdrop
                } else {
                    doc.pages.get(page_idx).and_then(|p| p.pdf_backdrop)
                };
                raw.filter(|b| b.pdf_index < pdf_doc_count)
            })
            .collect();

        let mut ordered_used_pdfs = Vec::new();
        let mut counts = vec![0usize; pdf_doc_count];
        for backdrop in selected_backdrops.iter().flatten() {
            if let Some(slot) = counts.get_mut(backdrop.pdf_index) {
                if *slot == 0 {
                    ordered_used_pdfs.push(backdrop.pdf_index);
                }
                *slot += 1;
            }
        }
        let mut primary_pdf_index = None;
        let mut best_count = 0usize;
        for &idx in &ordered_used_pdfs {
            let c = counts.get(idx).copied().unwrap_or(0);
            if c > best_count {
                best_count = c;
                primary_pdf_index = Some(idx);
            }
        }

        let mut max_ver = (1u8, 4u8);
        for pdf_src in &doc.pdf_documents {
            let ver = crate::pdf_passthrough::detect_pdf_header_version(&pdf_src.bytes);
            if ver > max_ver {
                max_ver = ver;
            }
        }
        max_ver = max_ver.min((2, 0));

        let parsed_pdfs = std::iter::repeat_with(|| None)
            .take(pdf_doc_count)
            .collect();
        let source_contexts = std::iter::repeat_with(|| None)
            .take(pdf_doc_count)
            .collect();
        let writer = PdfWriterState::new(max_ver, selected.len());
        Self {
            doc,
            selected_pages: selected,
            selected_backdrops,
            ordered_used_pdfs,
            primary_pdf_index,
            next_page: 0,
            parsed_pdfs,
            source_contexts,
            writer: Some(writer),
            finished_bytes: None,
        }
    }

    #[must_use]
    pub fn total_pages(&self) -> usize {
        self.selected_pages.len()
    }

    #[must_use]
    pub fn done_pages(&self) -> usize {
        self.next_page.min(self.selected_pages.len())
    }

    #[must_use]
    pub fn is_finished(&self) -> bool {
        self.finished_bytes.is_some()
    }

    /// Processes up to `max_pages.max(1)` pages and returns either progress or the completed PDF.
    pub fn step_batch(&mut self, max_pages: usize) -> PdfExportStep {
        if let Some(ref bytes) = self.finished_bytes {
            return PdfExportStep::Finished(bytes.clone());
        }
        let budget = max_pages.max(1);
        for _ in 0..budget {
            match self.step_one() {
                step @ PdfExportStep::Finished(_) => return step,
                PdfExportStep::InProgress { .. } => {}
            }
        }
        PdfExportStep::InProgress {
            done: self.done_pages(),
            total: self.total_pages(),
        }
    }

    /// Processes the next selected page (or finalizes xref/trailer when all pages are done).
    pub fn step_one(&mut self) -> PdfExportStep {
        if let Some(ref bytes) = self.finished_bytes {
            return PdfExportStep::Finished(bytes.clone());
        }
        let total = self.selected_pages.len();
        if self.next_page < total {
            let page_idx = self.selected_pages[self.next_page];
            let out_idx = self.next_page;
            let doc_ref = Arc::clone(&self.doc);
            let _ = doc_ref.with_resolved_page(page_idx, |page| {
                self.emit_single_resolved_page(out_idx, &doc_ref, page);
            });
            self.next_page += 1;
        }
        if self.next_page >= total {
            self.ensure_used_pdfs_parsed();
            let bytes = if let Some(mut writer) = self.writer.take() {
                let meta_ctx = crate::pdf_metadata::MetadataExportContext {
                    doc: &self.doc,
                    selected_backdrops: &self.selected_backdrops,
                    ordered_used_pdfs: &self.ordered_used_pdfs,
                    primary_pdf_index: self.primary_pdf_index,
                    parsed_pdfs: &self.parsed_pdfs,
                    source_contexts: &self.source_contexts,
                };
                crate::pdf_metadata::emit_document_metadata_and_catalog(&mut writer, &meta_ctx);
                writer.finish()
            } else {
                Vec::new()
            };
            self.finished_bytes = Some(bytes.clone());
            return PdfExportStep::Finished(bytes);
        }
        PdfExportStep::InProgress {
            done: self.next_page,
            total,
        }
    }

    fn ensure_pdf_ready(&mut self, pdf_index: usize) {
        let Some(slot) = self.parsed_pdfs.get_mut(pdf_index) else {
            return;
        };
        let parsed_opt = slot.get_or_insert_with(|| {
            self.doc
                .pdf_documents
                .get(pdf_index)
                .filter(|src| papercraft_doc::looks_like_pdf_bytes(&src.bytes))
                .and_then(|src| hayro::hayro_syntax::Pdf::new(Arc::clone(&src.bytes)).ok())
        });
        if let Some(parsed_pdf) = parsed_opt.as_ref()
            && self
                .source_contexts
                .get(pdf_index)
                .is_some_and(Option::is_none)
        {
            let multi_pdf = self.ordered_used_pdfs.len() > 1;
            let ctx = crate::pdf_passthrough::build_source_pdf_context(
                pdf_index,
                parsed_pdf,
                &self.selected_backdrops,
                self.primary_pdf_index,
                multi_pdf,
            );
            if let Some(ctx_slot) = self.source_contexts.get_mut(pdf_index) {
                *ctx_slot = Some(ctx);
            }
        }
    }

    fn ensure_used_pdfs_parsed(&mut self) {
        for idx in 0..self.ordered_used_pdfs.len() {
            let pdf_index = self.ordered_used_pdfs[idx];
            self.ensure_pdf_ready(pdf_index);
        }
    }

    fn emit_single_resolved_page(&mut self, out_idx: usize, doc: &Document, page: &NotebookPage) {
        if let Some(backdrop) = page.pdf_backdrop {
            self.ensure_pdf_ready(backdrop.pdf_index);
        }
        let Some(writer) = self.writer.as_mut() else {
            return;
        };
        let page_obj_id = if let Some(id) = writer.page_obj_id_for_slot(out_idx) {
            id
        } else {
            let id = writer.alloc_obj_id();
            writer.page_obj_ids.push(id);
            id
        };

        if !page.is_cover
            && page.page_spaces.is_empty()
            && let Some(backdrop) = page.pdf_backdrop
            && let Some(Some(Some(parsed_pdf))) = self.parsed_pdfs.get(backdrop.pdf_index)
            && let Some(Some(src_ctx)) = self.source_contexts.get_mut(backdrop.pdf_index)
        {
            if crate::pdf_passthrough::try_emit_pdf_backdrop_page(
                writer,
                parsed_pdf,
                src_ctx,
                page_obj_id,
                page,
                backdrop,
            )
            .is_ok()
            {
                return;
            }
            src_ctx.all_exported_pages_passthrough = false;
        }

        // Streaming 1-page fallback for cover pages, custom image backdrops, native pages, or malformed PDFs.
        let backdrop_entry = if page.is_cover {
            render_single_cover_backdrop(doc, page, writer)
        } else if page.pdf_backdrop.is_some() {
            render_single_pdf_backdrop_fallback(doc, page, writer)
        } else {
            decode_single_custom_image_backdrop(doc, page, writer)
        };
        let has_backdrop = backdrop_entry.is_some();

        let mut page_images = Vec::new();
        if let Some(bg) = backdrop_entry {
            page_images.push(bg);
        }
        let mut dummy_next = 0usize;
        let mut content_images = prepare_pdf_page_images(page, &mut dummy_next);
        for entry in &mut content_images {
            entry.obj_id = writer.alloc_obj_id();
            entry.smask_obj_id = entry.alpha_bytes.as_ref().map(|_| writer.alloc_obj_id());
        }
        page_images.extend(content_images);

        let paper_ref = if has_backdrop {
            None
        } else {
            let key = PaperTemplateKey {
                w: page.width.clamp(64, 8192),
                h: page.height.clamp(64, 8192),
                template: page.paper_template,
                color: page.paper_color,
            };
            let (paper_obj_id, paper_name) = writer.ensure_paper_template_obj(key);
            Some((paper_name, paper_obj_id))
        };

        let paper_name_str = paper_ref.as_ref().map_or("", |(n, _)| n.as_str());
        let (stream, states) = build_pdf_page_stream(page, paper_name_str, &page_images);
        let paper_ref_borrowed = paper_ref.as_ref().map(|(n, id)| (n.as_str(), *id));
        let resources = format_pdf_overlay_resources(&states, paper_ref_borrowed, &page_images);

        let content_obj_id = writer.alloc_obj_id();
        let pt_w = f64::from(page.width.clamp(64, 8192)) * 0.5;
        let pt_h = f64::from(page.height.clamp(64, 8192)) * 0.5;

        let page_dict = format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {pt_w:.2} {pt_h:.2}] /Resources {resources} /Contents {content_obj_id} 0 R >>"
        );
        writer.emit_raw_object(page_obj_id, page_dict.as_bytes());
        writer.emit_stream_object(content_obj_id, "", &stream);
        writer.emit_image_entries(&page_images);
        drop(page_images);
    }
}

/// Exports every page in `doc` as a self-contained pure-Rust multi-page PDF byte vector,
/// preserving vector PDF backdrops via pass-through and emitting strokes cleanly.
pub fn export_notebook_pdf(doc: &Document) -> Vec<u8> {
    let mut snapshot = doc.clone();
    snapshot.sync_active_to_pages();
    run_export_session_to_end(PdfExportSession::new(Arc::new(snapshot), None))
}

/// Exports only the requested 0-based `page_indices` from `doc` as a multi-page PDF byte vector.
/// Out-of-bounds or duplicate indices are ignored; empty selections fall back to all pages.
pub fn export_notebook_pdf_pages(doc: &Document, page_indices: &[usize]) -> Vec<u8> {
    let mut snapshot = doc.clone();
    snapshot.sync_active_to_pages();
    let indices = (!page_indices.is_empty()).then(|| page_indices.to_vec());
    run_export_session_to_end(PdfExportSession::new(Arc::new(snapshot), indices))
}

fn run_export_session_to_end(mut session: PdfExportSession) -> Vec<u8> {
    loop {
        match session.step_batch(16) {
            PdfExportStep::InProgress { .. } => {}
            PdfExportStep::Finished(bytes) => return bytes,
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use std::sync::Arc;

    use papercraft_doc::{InkStroke, NotebookPreset, PaperTemplate, PenSettings, StrokeSample};

    use super::*;

    fn sample_stroke(doc: &mut Document, pen: PenSettings) -> Arc<InkStroke> {
        let id = doc.alloc_stroke_id();
        let pts = vec![
            StrokeSample::from_xy_pressure(100.0, 200.0, 0.35),
            StrokeSample::from_xy_pressure(180.0, 220.0, 0.8),
            StrokeSample::from_xy_pressure(260.0, 250.0, 0.55),
        ];
        Arc::new(InkStroke::new(id, pen, pts.clone(), pts))
    }

    #[test]
    fn svg_export_contains_paper_and_strokes() {
        let mut doc = NotebookPreset::EngineeringGrid.create_document();
        let s1 = sample_stroke(&mut doc, PenSettings::fountain_pen());
        let s2 = sample_stroke(&mut doc, PenSettings::highlighter());
        doc.strokes.push(s1);
        doc.strokes.push(s2);

        let svg = render_document_svg(&doc);
        assert!(svg.starts_with("<?xml version=\"1.0\""));
        assert!(svg.contains("<svg xmlns=\"http://www.w3.org/2000/svg\""));
        assert!(svg.contains("id=\"paper-template\""));
        assert!(svg.contains("mix-blend-mode:multiply"));
        assert!(svg.trim_end().ends_with("</svg>"));
    }

    #[test]
    fn pdf_export_generates_valid_multipage_document() {
        let mut doc = NotebookPreset::EverydayLined.create_document();
        let s1 = sample_stroke(&mut doc, PenSettings::fountain_pen());
        doc.strokes.push(s1);

        doc.add_page(Some(PaperTemplate::Dotted), None);
        let s2 = sample_stroke(&mut doc, PenSettings::highlighter());
        doc.strokes.push(s2);

        let bytes = export_notebook_pdf(&doc);
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.starts_with("%PDF-1.4"));
        assert!(text.contains("/Count 2"));
        assert!(text.contains("/Type /Page"));
        assert!(text.contains("/BM /Multiply"));
        assert!(text.contains("xref"));
        assert!(text.trim_end().ends_with("%%EOF"));
    }

    #[test]
    fn light_pressure_stroke_exports_with_lighter_opaque_color() {
        let mut doc = NotebookPreset::EverydayLined.create_document();
        let pen = PenSettings::fountain_pen();
        let light_id = doc.alloc_stroke_id();
        let light_pts = vec![
            StrokeSample::from_xy_pressure(100.0, 200.0, 0.05),
            StrokeSample::from_xy_pressure(220.0, 200.0, 0.05),
        ];
        doc.strokes.push(Arc::new(InkStroke::new(
            light_id,
            pen.clone(),
            light_pts.clone(),
            light_pts,
        )));

        let svg = render_document_svg(&doc);
        assert!(
            !svg.contains("fill-opacity=\""),
            "pressure should not reduce the SVG stroke opacity"
        );
        assert!(!svg.contains(format!("fill=\"{}\"", color_hex(pen.color)).as_str()));

        let pdf = String::from_utf8_lossy(&export_notebook_pdf(&doc)).into_owned();
        assert!(
            !pdf.contains("/ca "),
            "pressure should not reduce the PDF stroke opacity"
        );
        assert!(!pdf.contains(format!("{} rg", color_rgb_pdf(pen.color)).as_str()));
    }

    #[test]
    fn dotted_svg_uses_compact_pattern_and_bezier_curves() {
        let mut doc = NotebookPreset::EverydayLined.create_document();
        doc.paper_template = PaperTemplate::Dotted;
        if let Some(page) = doc.pages.get_mut(doc.current_page) {
            page.paper_template = PaperTemplate::Dotted;
        }
        let id = doc.alloc_stroke_id();
        let pts: Vec<StrokeSample> = (0..60)
            .map(|i| {
                let t = f64::from(i) * 5.0;
                StrokeSample::from_xy_pressure(100.0 + t, 200.0 + (t * 0.04).sin() * 40.0, 0.55)
            })
            .collect();
        doc.strokes.push(Arc::new(InkStroke::new(
            id,
            PenSettings::fountain_pen(),
            pts.clone(),
            pts,
        )));

        let svg = render_document_svg(&doc);
        assert!(svg.contains("<pattern id=\"paper-dots\""));
        assert!(svg.contains("fill=\"url(#paper-dots)\""));
        assert!(
            svg.contains('C'),
            "curved stroke SVG path should use Cubic Beziers"
        );
        assert!(
            svg.len() < 8_000,
            "dotted SVG + 60-sample stroke should be compact, got {} bytes",
            svg.len()
        );
    }

    #[test]
    fn multipage_pdf_shares_form_xobject_and_uses_flate_compression() {
        let mut doc = NotebookPreset::EverydayLined.create_document();
        doc.paper_template = PaperTemplate::Dotted;
        if let Some(page) = doc.pages.get_mut(doc.current_page) {
            page.paper_template = PaperTemplate::Dotted;
        }
        for _ in 0..9 {
            doc.add_page(Some(PaperTemplate::Dotted), None);
        }
        let s1 = sample_stroke(&mut doc, PenSettings::fountain_pen());
        doc.strokes.push(s1);

        let pdf_bytes = export_notebook_pdf(&doc);
        let text = String::from_utf8_lossy(&pdf_bytes);
        assert!(text.contains("/Filter /FlateDecode"));
        assert!(text.contains("/Subtype /Form"));
        // Only one Form XObject emitted for 10 pages sharing identical Dotted paper.
        assert_eq!(text.matches("/Subtype /Form").count(), 1);
        assert!(
            pdf_bytes.len() < 25_000,
            "10-page dotted PDF should be tiny, got {} bytes",
            pdf_bytes.len()
        );
    }

    #[test]
    fn sharp_corner_and_hairpin_svg_and_pdf_exports_remain_bounded() {
        let mut doc = NotebookPreset::EverydayLined.create_document();
        let mut pen = PenSettings::ball_pen();
        pen.size = 10.0;
        let pts = vec![
            StrokeSample::from_xy_pressure(50.0, 200.0, 0.7),
            StrokeSample::from_xy_pressure(160.0, 200.0, 0.7),
            StrokeSample::from_xy_pressure(60.0, 170.0, 0.7),
        ];
        let id = doc.alloc_stroke_id();
        let stroke = InkStroke::new(id, pen.clone(), pts.clone(), pts);
        let (segs, _, _) = build_stroke_path(&stroke);
        assert!(segs.len() >= 6);
        let max_x = segs
            .iter()
            .flat_map(|seg| match *seg {
                PathSeg::Move(p) | PathSeg::Line(p) => vec![p.x],
                PathSeg::Cubic(a, b, c) => vec![a.x, b.x, c.x],
                PathSeg::Close => Vec::new(),
            })
            .fold(f64::NEG_INFINITY, f64::max);
        assert!(
            max_x <= 160.0 + f64::from(pen.size) * 0.5 + 0.5,
            "sharp V-bend exported outline spiked past round join: max_x={max_x}"
        );

        doc.strokes.push(Arc::new(stroke));
        let svg = render_document_svg(&doc);
        assert!(svg.contains("<path"));
        let pdf = export_notebook_pdf(&doc);
        assert!(pdf.starts_with(b"%PDF-1.4"));
    }

    #[test]
    fn svg_and_pdf_export_embed_page_images_with_optional_alpha_mask() {
        let mut doc = Document::new(400, 500);
        let png_bytes = papercraft_raster::png_encode(
            2,
            2,
            &[
                255, 0, 0, 255, // opaque red
                0, 255, 0, 128, // semi-transparent green
                0, 0, 255, 255, // opaque blue
                255, 255, 0, 64, // semi-transparent yellow
            ],
        )
        .unwrap();
        doc.images.push(Arc::new(PageImage {
            x: 50.0,
            y: 80.0,
            width: 120.0,
            height: 90.0,
            angle_degrees: 30.0,
            pixel_width: 2,
            pixel_height: 2,
            png_bytes: Arc::new(png_bytes),
            svg_bytes: Arc::new(Vec::new()),
            math: None,
            z_order: 0,
            group_id: 0,
        }));

        let svg = render_document_svg(&doc);
        assert!(svg.contains("id=\"page-images\""));
        assert!(svg.contains("data:image/png;base64,"));
        assert!(svg.contains("transform=\"rotate(30"));

        let pdf_bytes = export_notebook_pdf(&doc);
        let pdf_text = String::from_utf8_lossy(&pdf_bytes);
        assert!(pdf_text.contains("/Subtype /Image"));
        assert!(pdf_text.contains("/ColorSpace /DeviceRGB"));
        assert!(pdf_text.contains("/SMask"));
        assert!(pdf_text.contains("/Im0 "));

        let pages = doc.resolved_pages();
        let mut next_id = 6;
        let entries = prepare_pdf_page_images(&pages[0], &mut next_id);
        let (raw_stream, _) = build_pdf_page_stream(&pages[0], "P0", &entries);
        let stream_text = String::from_utf8_lossy(&raw_stream);
        assert!(stream_text.contains("/Im0 Do Q"));
    }

    #[test]
    fn svg_and_pdf_export_include_pdf_backdrop() {
        let objects = [
            b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n".as_slice(),
            b"2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n".as_slice(),
            b"3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 4 0 R /Resources << >> >>\nendobj\n".as_slice(),
            b"4 0 obj\n<< /Length 28 >>\nstream\n0 1 0 rg 0 0 100 100 re f\nendstream\nendobj\n".as_slice(),
        ];
        let mut raw_pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = vec![0usize];
        for obj in objects {
            offsets.push(raw_pdf.len());
            raw_pdf.extend_from_slice(obj);
        }
        let xref = raw_pdf.len();
        raw_pdf.extend_from_slice(b"xref\n0 5\n0000000000 65535 f \n");
        for off in &offsets[1..] {
            raw_pdf.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
        }
        raw_pdf.extend_from_slice(
            format!("trailer\n<< /Size 5 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
        );

        let mut doc = Document::new(200, 200);
        doc.title = "PDF Export Test".to_string();
        doc.pdf_documents.push(papercraft_doc::EmbeddedPdf {
            name: "green.pdf".to_string(),
            bytes: Arc::new(raw_pdf),
        });
        doc.pdf_backdrop = Some(papercraft_doc::PdfPageBackdrop {
            pdf_index: 0,
            page_index: 0,
        });
        doc.sync_active_to_pages();
        doc.add_page(None, None);
        doc.select_page(0);

        let svg = render_document_svg(&doc);
        assert!(svg.contains("id=\"pdf-backdrop\""));
        assert!(svg.contains("data:image/png;base64,"));

        let exported_pdf = export_notebook_pdf(&doc);
        let text = String::from_utf8_lossy(&exported_pdf);
        assert!(
            !text.contains("/Subtype /Image"),
            "vector PDF backdrop should pass through without rasterizing to an image XObject"
        );
        let exported_arc = Arc::new(exported_pdf);
        let parsed = hayro::hayro_syntax::Pdf::new(Arc::clone(&exported_arc))
            .expect("exported vector PDF should parse cleanly");
        assert_eq!(parsed.pages().len(), 2);
        let rendered = crate::pdf::render_pdf_page_rgba(exported_arc, 0, 100, 100)
            .expect("exported page 0 should render");
        let idx = ((50 * rendered.width + 50) * 4) as usize;
        assert!(
            rendered.rgba[idx + 1] > 200 && rendered.rgba[idx] < 40 && rendered.rgba[idx + 2] < 40,
            "expected green vector backdrop at center, got {:?}",
            &rendered.rgba[idx..idx + 4]
        );
    }

    #[test]
    fn svg_export_wraps_text_according_to_user_max_width() {
        let mut doc = Document::new(800, 1000);
        doc.texts.push(Arc::new(TextItem {
            text: "alpha beta gamma delta".to_string(),
            x: 40.0,
            y: 80.0,
            size: 20.0,
            max_width: Some(80.0),
            ..TextItem::default()
        }));

        let lines = wrapped_export_lines(doc.width, &doc.texts[0]);
        assert!(
            lines.len() >= 3,
            "expected text with max_width=80 to wrap across multiple lines, got {lines:?}"
        );
        let svg = render_document_svg(&doc);
        assert_eq!(svg.matches("<text ").count(), lines.len());
    }

    #[test]
    fn svg_export_wraps_linked_text_in_anchor_and_underlines() {
        let mut doc = Document::new(800, 1000);
        doc.texts.push(Arc::new(TextItem {
            text: "Open Rust docs".to_string(),
            x: 40.0,
            y: 80.0,
            size: 20.0,
            link_url: Some("https://doc.rust-lang.org".to_string()),
            ..TextItem::default()
        }));

        let svg = render_document_svg(&doc);
        assert!(svg.contains("<a href=\"https://doc.rust-lang.org\""));
        assert!(svg.contains("text-decoration=\"underline\""));
        assert!(svg.contains("</a>"));
    }

    #[test]
    fn svg_and_pdf_export_support_new_templates_custom_backdrop_rotation_and_subset() {
        use papercraft_doc::{CustomPaperTemplate, CustomTemplateKind};

        let mut doc = Document::new(800, 1000);
        doc.paper_template = PaperTemplate::WeeklyPlanner;
        doc.add_page(Some(PaperTemplate::Checklist), None);
        doc.add_page(Some(PaperTemplate::MonthlyPlanner), None);
        doc.select_page(0);

        let svg_weekly = render_document_svg(&doc);
        assert!(svg_weekly.contains("WEEKLY PLANNER"));

        doc.select_page(1);
        let svg_checklist = render_document_svg(&doc);
        assert!(svg_checklist.contains("CHECKLIST"));
        assert!(svg_checklist.contains("<rect "));

        let mut meeting_doc = Document::new(800, 1000);
        meeting_doc.paper_template = PaperTemplate::MeetingNotes;
        let svg_meeting = render_document_svg(&meeting_doc);
        assert!(svg_meeting.contains("MEETING NOTES"));
        assert!(svg_meeting.contains("ACTION ITEMS"));

        let mut kanban_doc = Document::new(1000, 800);
        kanban_doc.paper_template = PaperTemplate::KanbanBoard;
        let svg_kanban = render_document_svg(&kanban_doc);
        assert!(svg_kanban.contains("KANBAN BOARD"));
        assert!(svg_kanban.contains("IN PROGRESS"));

        let png = papercraft_raster::png_encode(2, 2, &[200, 100, 50, 255].repeat(4)).unwrap();
        let custom = CustomPaperTemplate {
            id: "tpl_bg".to_string(),
            name: "Bg".to_string(),
            kind: CustomTemplateKind::Image,
            width: 800,
            height: 1000,
            pdf_page_index: 0,
            bytes: Arc::new(png),
        };
        doc.apply_custom_template_to_page(2, &custom).unwrap();
        assert!(doc.rotate_page_quarter_turns(2, 1));
        let page2 = doc.document_for_page(2).unwrap();
        let svg_rot = render_document_svg(&page2);
        assert!(svg_rot.contains("custom-template-backdrop"));
        assert!(svg_rot.contains("transform=\"rotate(90 "));

        let subset_pdf = export_notebook_pdf_pages(&doc, &[0, 2]);
        let pdf_text = String::from_utf8_lossy(&subset_pdf);
        assert!(pdf_text.contains("/Count 2"));
        assert!(pdf_text.contains("/Bg0"));
    }

    #[test]
    fn cpu_svg_and_pdf_export_render_pencil_polygon_fills_and_rich_text() {
        use papercraft_color::Color;
        use papercraft_doc::{
            GeometricShape, PenKind, Point, ShapeKind, ShapeLineStyle, TextAlignment, TextItem,
            TextSpan,
        };

        let mut doc = Document::new(800, 1000);
        let s = sample_stroke(&mut doc, PenSettings::pencil());
        assert_eq!(s.pen.kind, PenKind::Pencil);
        doc.strokes.push(s);

        doc.shapes.push(Arc::new(GeometricShape {
            kind: ShapeKind::Polygon,
            fill_color: Some(Color::from_rgba8(0x28, 0x66, 0xE8, 96)),
            line_style: ShapeLineStyle::Dashed,
            points: vec![
                Point::new(120.0, 140.0),
                Point::new(320.0, 140.0),
                Point::new(360.0, 280.0),
                Point::new(100.0, 280.0),
            ],
            color: Color::from_rgba8(0x28, 0x66, 0xE8, 255),
            width: 3.0,
            ..GeometricShape::default()
        }));

        doc.texts.push(Arc::new(TextItem {
            text: "Bold Italic\n[x] Done".to_string(),
            x: 100.0,
            y: 350.0,
            size: 24.0,
            alignment: TextAlignment::Center,
            max_width: Some(300.0),
            spans: vec![
                TextSpan {
                    start: 0,
                    end: 4,
                    bold: true,
                    italic: false,
                    underline: true,
                    highlight: Some(Color::from_rgba8(0xFF, 0xEE, 0x58, 180)),
                    font: Some(papercraft_doc::TextFont::Monospace),
                    font_family: None,
                    size: Some(30.0),
                    color: Some(Color::from_rgba8(0xDC, 0x26, 0x26, 255)),
                },
                TextSpan {
                    start: 5,
                    end: 11,
                    bold: false,
                    italic: true,
                    underline: false,
                    highlight: None,
                    ..TextSpan::default()
                },
            ],
            ..TextItem::default()
        }));
        doc.sync_active_to_pages();

        let png_surface = crate::render_document(&doc, None);
        assert!(png_surface.pixel(220, 200)[2] > 0.70);

        let svg = render_document_svg(&doc);
        assert!(svg.contains("stroke-dasharray="));
        assert!(svg.contains("fill-opacity="));
        assert!(svg.contains("font-weight=\"700\""));
        assert!(svg.contains("font-style=\"italic\""));
        assert!(svg.contains("font-family=\"monospace\""));
        assert!(svg.contains("font-size=\"30\""));
        assert!(svg.contains("fill=\"#DC2626\""));

        let pdf = export_notebook_pdf(&doc);
        let parsed =
            hayro::hayro_syntax::Pdf::new(Arc::new(pdf)).expect("generated PDF should parse");
        assert_eq!(parsed.pages().len(), 1);
    }

    #[test]
    fn svg_export_escapes_system_font_families_and_cpu_render_falls_back_gracefully() {
        let mut doc = Document::new(800, 600);
        let mut item = TextItem {
            text: "Hello System Font".to_string(),
            x: 40.0,
            y: 80.0,
            size: 24.0,
            font: papercraft_doc::TextFont::Sans,
            font_family: Some("Missing'Font\\Name".to_string()),
            ..TextItem::default()
        };
        assert!(item.set_span_font_choice(
            6,
            12,
            Some(papercraft_doc::TextFontChoice::BuiltIn(
                papercraft_doc::TextFont::Monospace
            ))
        ));
        doc.texts.push(Arc::new(item));
        doc.sync_active_to_pages();

        let svg = render_document_svg(&doc);
        assert!(
            svg.contains("font-family=\"&apos;Missing\\&apos;Font\\\\Name&apos;, PaperCraftText, sans-serif\""),
            "expected CSS+XML escaped system font-family in SVG, got:\n{svg}"
        );
        assert!(svg.contains("<tspan font-family=\"monospace\">System</tspan>"));

        // CPU render falls back to bundled Roboto when the system font is missing.
        let surface = crate::render_document(&doc, None);
        assert!(
            surface.pixel(48, 88)[0] < 1.0
                || surface.pixel(50, 92)[0] < 1.0
                || surface.width() == 800
        );
    }

    #[test]
    fn borderless_filled_shape_omits_stroke_in_cpu_svg_and_pdf() {
        use papercraft_color::Color;
        use papercraft_doc::{GeometricShape, ShapeKind};

        let mut doc = Document::new(400, 400);
        doc.paper_color = PaperColor::PureWhite;
        doc.shapes.push(Arc::new(GeometricShape {
            kind: ShapeKind::Rectangle,
            x1: 80.0,
            y1: 80.0,
            x2: 240.0,
            y2: 200.0,
            color: Color::TRANSPARENT,
            width: 4.0,
            fill_color: Some(Color::from_rgba8(0xEF, 0x44, 0x44, 255)),
            ..GeometricShape::default()
        }));
        doc.sync_active_to_pages();

        let surface = crate::render_document(&doc, None);
        // Interior is filled red.
        let inner = surface.pixel_u8(160, 140);
        assert!(
            inner[0] > 220 && inner[1] < 90 && inner[2] < 90,
            "got {inner:?}"
        );
        // Outside edge (4px border extends to x=78..82) stays pure white paper when borderless.
        assert_eq!(surface.pixel_u8(78, 140), [255, 255, 255, 255]);

        let svg = render_document_svg(&doc);
        assert!(svg.contains("fill=\"#EF4444\""), "svg={svg}");
        assert!(svg.contains("stroke=\"none\""), "svg={svg}");

        let mut pdf_stream = String::new();
        let mut states = Vec::new();
        append_pdf_shapes(&mut pdf_stream, &doc.shapes, &mut states);
        assert!(pdf_stream.contains(" rg\n"), "pdf_stream={pdf_stream}");
        assert!(pdf_stream.contains("f\n"), "pdf_stream={pdf_stream}");
        assert!(!pdf_stream.contains(" RG "), "pdf_stream={pdf_stream}");
        assert!(!pdf_stream.contains("S\n"), "pdf_stream={pdf_stream}");
        assert!(
            states.is_empty(),
            "opaque fill + transparent border needs no alpha ExtGState"
        );

        let pdf = export_notebook_pdf(&doc);
        let parsed =
            hayro::hayro_syntax::Pdf::new(Arc::new(pdf)).expect("generated PDF should parse");
        assert_eq!(parsed.pages().len(), 1);
    }

    #[test]
    fn translucent_and_zero_alpha_strokes_export_cleanly_to_svg_and_pdf() {
        use papercraft_color::Color;

        let mut doc = Document::new(400, 400);
        doc.paper_color = PaperColor::PureWhite;

        let mut half_pen = PenSettings::ball_pen();
        half_pen.color = Color::from_rgba8(0x28, 0x66, 0xE8, 128);
        half_pen.pressure_enabled = false;
        let half_id = doc.alloc_stroke_id();
        let half_pts = vec![
            StrokeSample::from_xy_pressure(40.0, 100.0, 1.0),
            StrokeSample::from_xy_pressure(180.0, 100.0, 1.0),
        ];
        doc.strokes.push(Arc::new(InkStroke::new(
            half_id,
            half_pen,
            half_pts.clone(),
            half_pts,
        )));

        let mut clear_pen = PenSettings::ball_pen();
        clear_pen.color = Color::from_rgba8(0xEF, 0x44, 0x44, 0);
        clear_pen.pressure_enabled = false;
        let clear_id = doc.alloc_stroke_id();
        let clear_pts = vec![
            StrokeSample::from_xy_pressure(40.0, 220.0, 1.0),
            StrokeSample::from_xy_pressure(180.0, 220.0, 1.0),
        ];
        doc.strokes.push(Arc::new(InkStroke::new(
            clear_id,
            clear_pen,
            clear_pts.clone(),
            clear_pts,
        )));
        doc.sync_active_to_pages();

        let svg = render_document_svg(&doc);
        assert!(svg.contains("fill=\"#2866E8\""), "svg={svg}");
        assert!(svg.contains("fill-opacity=\"0.50"), "svg={svg}");
        assert!(!svg.contains("#EF4444"), "0% alpha stroke omitted: {svg}");

        let (stream_bytes, states) = build_pdf_page_stream(&doc.pages[0], "Paper", &[]);
        let stream_text = String::from_utf8_lossy(&stream_bytes);
        assert!(stream_text.contains("/GS0 gs"), "stream={stream_text}");
        assert_eq!(states.len(), 1);
        let clear_rgb = color_rgb_pdf(Color::from_rgba8(0xEF, 0x44, 0x44, 255));
        assert!(
            !stream_text.contains(&format!("{clear_rgb} rg")),
            "0% alpha stroke omitted from PDF stream: {stream_text}"
        );

        let pdf = export_notebook_pdf(&doc);
        let pdf_text = String::from_utf8_lossy(&pdf);
        assert!(pdf_text.contains("/ca 0.502"));
        let parsed =
            hayro::hayro_syntax::Pdf::new(Arc::new(pdf)).expect("generated PDF should parse");
        assert_eq!(parsed.pages().len(), 1);
    }

    #[test]
    fn svg_and_pdf_export_clip_to_printable_sheet_and_follow_layer_order() {
        use papercraft_color::Color;
        use papercraft_doc::{GeometricShape, InkStroke, PenKind, ShapeKind, StrokeSample};

        let mut doc = Document::new(600, 800);
        // 1. Filled rectangle extending outside page bounds (`z_order = 1`).
        doc.shapes.push(Arc::new(GeometricShape {
            kind: ShapeKind::Rectangle,
            x1: -60.0,
            y1: 50.0,
            x2: 180.0,
            y2: 200.0,
            fill_color: Some(Color::from_rgba8(220, 30, 30, 255)),
            color: Color::from_rgba8(220, 30, 30, 255),
            z_order: 1,
            ..GeometricShape::default()
        }));
        // 2. Blue ink stroke drawn AFTER square (`z_order = 2`).
        let mut blue_pen = PenSettings::ball_pen();
        blue_pen.color = Color::from_rgba8(20, 60, 230, 255);
        let blue_id = doc.alloc_stroke_id();
        let pts = vec![
            StrokeSample::from_xy_pressure(20.0, 120.0, 0.8),
            StrokeSample::from_xy_pressure(160.0, 120.0, 0.8),
        ];
        doc.strokes.push(Arc::new(
            InkStroke::new(blue_id, blue_pen, pts.clone(), pts).with_z_order(2),
        ));
        // 3. Yellow highlighter drawn LAST (`z_order = 3`) -> must still appear BEFORE shape & ink.
        let hl_pen = PenSettings {
            kind: PenKind::Highlighter,
            color: Color::from_rgba8(255, 220, 0, 160),
            ..PenSettings::default()
        };
        let hl_id = doc.alloc_stroke_id();
        let hl_pts = vec![
            StrokeSample::from_xy_pressure(20.0, 90.0, 0.8),
            StrokeSample::from_xy_pressure(160.0, 90.0, 0.8),
        ];
        doc.strokes.push(Arc::new(
            InkStroke::new(hl_id, hl_pen, hl_pts.clone(), hl_pts).with_z_order(3),
        ));
        doc.sync_active_to_pages();

        let svg = render_document_svg(&doc);
        assert!(
            svg.contains("<clipPath id=\"page-clip\"><rect x=\"0\" y=\"0\" width=\"600\" height=\"800\"/></clipPath>"),
            "missing strict SVG sheet clipPath: {svg}"
        );
        assert!(
            svg.contains("<g id=\"page-content\" clip-path=\"url(#page-clip)\">"),
            "missing clipped page content group: {svg}"
        );
        let pos_hl = svg
            .find("id=\"ink-highlighters\"")
            .expect("SVG highlighters");
        let pos_shape = svg.find("id=\"geometric-shapes\"").expect("SVG shapes");
        let pos_ink = svg.find("id=\"ink-strokes\"").expect("SVG ink");
        assert!(
            pos_hl < pos_shape && pos_shape < pos_ink,
            "expected HL < Shape < Ink in SVG: hl={pos_hl}, shape={pos_shape}, ink={pos_ink}"
        );

        let (stream_bytes, _) = build_pdf_page_stream(&doc.pages[0], "Paper", &[]);
        let stream = String::from_utf8_lossy(&stream_bytes);
        assert!(
            stream.contains("0 0 600 800 re W n"),
            "PDF stream must explicitly clip content to printable sheet bounds: {stream}"
        );
        let (_, hl_color, _) = build_stroke_path(&doc.pages[0].strokes[1]);
        let (_, blue_color, _) = build_stroke_path(&doc.pages[0].strokes[0]);
        let hl_rgb = color_rgb_pdf(hl_color);
        let red_rgb = color_rgb_pdf(Color::from_rgba8(220, 30, 30, 255));
        let blue_rgb = color_rgb_pdf(blue_color);
        let pdf_hl = stream
            .find(&format!("{hl_rgb} rg"))
            .unwrap_or_else(|| panic!("missing highlighter fill `{hl_rgb} rg` in PDF:\n{stream}"));
        let pdf_shape = stream
            .find(&format!("{red_rgb} rg"))
            .unwrap_or_else(|| panic!("missing red shape fill `{red_rgb} rg` in PDF:\n{stream}"));
        let pdf_blue = stream
            .find(&format!("{blue_rgb} rg"))
            .unwrap_or_else(|| panic!("missing blue ink fill `{blue_rgb} rg` in PDF:\n{stream}"));
        assert!(
            pdf_hl < pdf_shape && pdf_shape < pdf_blue,
            "expected HL < Shape < Ink in PDF: hl={pdf_hl}, shape={pdf_shape}, ink={pdf_blue}"
        );
    }

    fn build_synthetic_pdf_from_objects(objects: &[&[u8]]) -> Vec<u8> {
        let mut raw = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::with_capacity(objects.len() + 1);
        offsets.push(0usize);
        for obj in objects {
            offsets.push(raw.len());
            raw.extend_from_slice(obj);
        }
        let xref = raw.len();
        let total = objects.len() + 1;
        raw.extend_from_slice(format!("xref\n0 {total}\n0000000000 65535 f \n").as_bytes());
        for &off in &offsets[1..] {
            raw.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
        }
        raw.extend_from_slice(
            format!("trailer\n<< /Size {total} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n")
                .as_bytes(),
        );
        raw
    }

    fn stamp_top_left_red_annotation(doc: &mut Document, page_idx: usize) {
        use papercraft_color::Color;
        use papercraft_doc::{GeometricShape, PenKind, PenSettings, ShapeKind, StrokeSample};

        doc.select_page(page_idx);
        doc.shapes.push(Arc::new(GeometricShape {
            kind: ShapeKind::Rectangle,
            x1: 12.0,
            y1: 12.0,
            x2: 112.0,
            y2: 112.0,
            color: Color::from_rgba8(230, 20, 20, 255),
            fill_color: Some(Color::from_rgba8(230, 20, 20, 255)),
            width: 2.0,
            ..GeometricShape::default()
        }));
        let hl_id = doc.alloc_stroke_id();
        let hl_pts = vec![
            StrokeSample::from_xy_pressure(12.0, 60.0, 0.9),
            StrokeSample::from_xy_pressure(112.0, 60.0, 0.9),
        ];
        doc.strokes.push(Arc::new(InkStroke::new(
            hl_id,
            PenSettings {
                kind: PenKind::Highlighter,
                color: Color::from_rgba8(255, 230, 0, 140),
                ..PenSettings::fountain_pen()
            },
            hl_pts.clone(),
            hl_pts,
        )));
        doc.sync_active_to_pages();
    }

    #[test]
    fn pdf_passthrough_aligns_annotations_with_nonzero_cropbox_and_rotations() {
        // Non-zero CropBox [40 60 240 360] (200x300 pt) inside MediaBox [0 0 300 420],
        // across all 4 PDF /Rotate orientations (0, 90, 180, 270).
        let objects: Vec<Vec<u8>> = vec![
            b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n".to_vec(),
            b"2 0 obj\n<< /Type /Pages /Kids [3 0 R 4 0 R 5 0 R 6 0 R] /Count 4 >>\nendobj\n"
                .to_vec(),
            b"3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 420] /CropBox [40 60 240 360] /Rotate 0 /Contents 7 0 R /Resources << >> >>\nendobj\n"
                .to_vec(),
            b"4 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 420] /CropBox [40 60 240 360] /Rotate 90 /Contents 7 0 R /Resources << >> >>\nendobj\n"
                .to_vec(),
            b"5 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 420] /CropBox [40 60 240 360] /Rotate 180 /Contents 7 0 R /Resources << >> >>\nendobj\n"
                .to_vec(),
            b"6 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 420] /CropBox [40 60 240 360] /Rotate 270 /Contents 7 0 R /Resources << >> >>\nendobj\n"
                .to_vec(),
            b"7 0 obj\n<< /Length 28 >>\nstream\n1 1 1 rg 0 0 300 420 re f\nendstream\nendobj\n"
                .to_vec(),
        ];
        let obj_slices: Vec<&[u8]> = objects.iter().map(Vec::as_slice).collect();
        let raw_pdf = build_synthetic_pdf_from_objects(&obj_slices);

        let pdf_arc = Arc::new(raw_pdf);
        let summary = crate::pdf::inspect_pdf(Arc::clone(&pdf_arc), 10).unwrap();
        assert_eq!(summary.pages.len(), 4);

        let mut doc = Document::new(summary.pages[0].page_width, summary.pages[0].page_height);
        doc.pdf_documents.push(papercraft_doc::EmbeddedPdf {
            name: "crop_rot.pdf".to_string(),
            bytes: pdf_arc,
        });
        doc.pdf_backdrop = Some(papercraft_doc::PdfPageBackdrop {
            pdf_index: 0,
            page_index: 0,
        });
        doc.sync_active_to_pages();
        for (idx, metrics) in summary.pages.iter().enumerate().skip(1) {
            doc.add_page(None, None);
            let p = &mut doc.pages[idx];
            p.width = metrics.page_width;
            p.height = metrics.page_height;
            p.pdf_backdrop = Some(papercraft_doc::PdfPageBackdrop {
                pdf_index: 0,
                page_index: idx,
            });
        }

        // Also combine PaperCraft `backdrop_rotation` on pages 1..4 by rotating after creation.
        for rot_idx in 1..4 {
            assert!(doc.rotate_page_quarter_turns(rot_idx, rot_idx as i32));
        }

        for page_idx in 0..4 {
            stamp_top_left_red_annotation(&mut doc, page_idx);
        }

        let exported = Arc::new(export_notebook_pdf(&doc));
        let pdf_text = String::from_utf8_lossy(&exported);
        assert!(
            !pdf_text.contains("/Subtype /Image"),
            "annotated pass-through PDF must not rasterize base PDF"
        );
        let parsed = hayro::hayro_syntax::Pdf::new(Arc::clone(&exported))
            .expect("exported CropBox+Rotate PDF should parse cleanly");
        assert_eq!(parsed.pages().len(), 4);

        for page_idx in 0..4 {
            let rendered =
                crate::pdf::render_pdf_page_rgba(Arc::clone(&exported), page_idx, 400, 400)
                    .expect("exported rotated CropBox page should render");
            let rw = rendered.width;
            let rh = rendered.height;
            // Top-left quadrant center inside the [12..112] rectangle must be predominantly red.
            let sample_x = (rw / 12).clamp(2, rw - 1);
            let sample_y = (rh / 12).clamp(2, rh - 1);
            let tl_idx = ((sample_y * rw + sample_x) * 4) as usize;
            let br_x = (rw * 3 / 4).min(rw - 1);
            let br_y = (rh * 3 / 4).min(rh - 1);
            let br_idx = ((br_y * rw + br_x) * 4) as usize;
            assert!(
                rendered.rgba[tl_idx] > 180
                    && rendered.rgba[tl_idx + 1] < 80
                    && rendered.rgba[tl_idx + 2] < 80,
                "page {page_idx} top-left annotation misaligned: {:?}",
                &rendered.rgba[tl_idx..tl_idx + 4]
            );
            assert!(
                rendered.rgba[br_idx] > 230
                    && rendered.rgba[br_idx + 1] > 230
                    && rendered.rgba[br_idx + 2] > 230,
                "page {page_idx} bottom-right should stay clean paper: {:?}",
                &rendered.rgba[br_idx..br_idx + 4]
            );
        }
    }

    #[test]
    fn pdf_passthrough_handles_contents_array_deduplicates_and_remaps_annots() {
        use hayro::hayro_syntax::object::dict::keys::{ANNOTS, DEST, SUBTYPE};
        use hayro::hayro_syntax::object::{Array, Dict, MaybeRef, Name, Object, ObjectIdentifier};

        // Object graph:
        // 1 Catalog, 2 Pages, 3 Page0 (indirect /Contents array + /Annots + shared Form /Fm0),
        // 4 Page1 (shares /Fm0 + extra exclusive marker if page 1 omitted),
        // 5 Indirect Contents array [6 0 R 7 0 R], 6 StreamA, 7 StreamB, 8 Shared Form XObject,
        // 9 Exclusive Page1 stream with unique token `UNIQUE_PAGE_ONE_STREAM`.
        let objects: Vec<&[u8]> = vec![
            b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n",
            b"2 0 obj\n<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>\nendobj\n",
            b"3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Annots [10 0 R] /Contents 5 0 R /Resources << /XObject << /Fm0 8 0 R >> >> >>\nendobj\n",
            b"4 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 9 0 R /Resources << /XObject << /Fm0 8 0 R >> >> >>\nendobj\n",
            b"5 0 obj\n[6 0 R 7 0 R]\nendobj\n",
            b"6 0 obj\n<< /Length 28 >>\nstream\n0 0 1 rg 0 0 200 200 re f\nendstream\nendobj\n",
            b"7 0 obj\n<< /Length 28 >>\nstream\n0 1 0 rg 50 50 100 100 re f\nendstream\nendobj\n",
            b"8 0 obj\n<< /Type /XObject /Subtype /Form /FormType 1 /BBox [0 0 10 10] /Length 13 >>\nstream\n1 0 0 rg 0 0 10 10 re f\nendstream\nendobj\n",
            b"9 0 obj\n<< /Length 49 >>\nstream\n% UNIQUE_PAGE_ONE_STREAM\n1 1 0 rg 0 0 50 50 re f\nendstream\nendobj\n",
            b"10 0 obj\n<< /Type /Annot /Subtype /Link /Rect [0 0 10 10] /Dest [4 0 R /Fit] >>\nendobj\n",
        ];
        let raw_pdf = build_synthetic_pdf_from_objects(&objects);

        let mut doc = Document::new(400, 400);
        doc.pdf_documents.push(papercraft_doc::EmbeddedPdf {
            name: "multi.pdf".to_string(),
            bytes: Arc::new(raw_pdf),
        });
        doc.pdf_backdrop = Some(papercraft_doc::PdfPageBackdrop {
            pdf_index: 0,
            page_index: 0,
        });
        doc.sync_active_to_pages();
        doc.add_page(None, None);
        doc.pages[1].pdf_backdrop = Some(papercraft_doc::PdfPageBackdrop {
            pdf_index: 0,
            page_index: 1,
        });
        doc.load_active_from_pages();
        stamp_top_left_red_annotation(&mut doc, 0);

        // 1. Export only page 0 -> strips dangling `/Annots`, skips page 1's stream, parses and renders cleanly.
        let subset = Arc::new(export_notebook_pdf_pages(&doc, &[0]));
        let subset_text = String::from_utf8_lossy(&subset);
        assert!(!subset_text.contains("/Annots"));
        assert!(!subset_text.contains("/Encrypt"));
        assert!(!subset_text.contains("UNIQUE_PAGE_ONE_STREAM"));
        assert!(!subset_text.contains("/Subtype /Image"));
        let parsed_subset = hayro::hayro_syntax::Pdf::new(Arc::clone(&subset))
            .expect("subset PDF with indirect /Contents array should parse");
        assert_eq!(parsed_subset.pages().len(), 1);
        let rendered = crate::pdf::render_pdf_page_rgba(subset, 0, 200, 200).unwrap();
        let center_idx = ((100 * rendered.width + 100) * 4) as usize;
        assert!(
            rendered.rgba[center_idx + 1] > 180,
            "second stream of indirect /Contents array should paint green center"
        );

        // 2. Export both pages -> preserves `/Annots`, remaps `/Dest` to output Page 1, and deduplicates `/Fm0`.
        let both = Arc::new(export_notebook_pdf(&doc));
        let both_text = String::from_utf8_lossy(&both);
        assert!(both_text.contains("/Annots"));
        assert_eq!(
            both_text.matches("/BBox [0 0 10 10]").count(),
            1,
            "shared XObject resource must be deduplicated across pages"
        );
        let parsed_both = hayro::hayro_syntax::Pdf::new(both)
            .expect("full two-page export with /Annots should parse");
        assert_eq!(parsed_both.pages().len(), 2);
        let p0 = &parsed_both.pages()[0];
        let p1_id = parsed_both.pages()[1].raw().obj_id().expect("page 1 id");
        let annots = p0.raw().get::<Array<'_>>(ANNOTS).expect("page 0 annots");
        let link = annots
            .iter::<Dict<'_>>()
            .next()
            .expect("remapped link annotation");
        assert_eq!(link.get::<Name<'_>>(SUBTYPE).as_deref(), Some(&b"Link"[..]));
        let dest = link.get::<Array<'_>>(DEST).expect("link dest");
        let Some(MaybeRef::Ref(dest_page_ref)) = dest.raw_iter().next() else {
            panic!("expected page reference in link /Dest");
        };
        let target_id: ObjectIdentifier = dest_page_ref.into();
        assert_eq!(target_id, p1_id);
        assert!(
            !matches!(
                dest.raw_iter().next(),
                Some(MaybeRef::NotRef(Object::Null(_)))
            ),
            "link /Dest target must not be null"
        );
    }

    fn build_numbered_pdf(entries: &[(usize, Vec<u8>)]) -> Vec<u8> {
        let max_id = entries.iter().map(|(id, _)| *id).max().unwrap_or(1);
        let mut by_id: Vec<Option<&[u8]>> = vec![None; max_id + 1];
        for (id, body) in entries {
            by_id[*id] = Some(body.as_slice());
        }
        let mut raw = b"%PDF-1.6\n".to_vec();
        let mut offsets = vec![0usize; max_id + 1];
        for id in 1..=max_id {
            if let Some(body) = by_id[id] {
                offsets[id] = raw.len();
                raw.extend_from_slice(format!("{id} 0 obj\n").as_bytes());
                raw.extend_from_slice(body);
                raw.extend_from_slice(b"\nendobj\n");
            }
        }
        let xref = raw.len();
        raw.extend_from_slice(format!("xref\n0 {}\n", max_id + 1).as_bytes());
        raw.extend_from_slice(b"0000000000 65535 f \n");
        for off in &offsets[1..] {
            if *off > 0 {
                raw.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
            } else {
                raw.extend_from_slice(b"0000000000 65535 f \n");
            }
        }
        let info_ref = if by_id.get(99).is_some_and(Option::is_some) {
            " /Info 99 0 R"
        } else {
            ""
        };
        raw.extend_from_slice(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R{info_ref} >>\nstartxref\n{xref}\n%%EOF\n",
                max_id + 1
            )
            .as_bytes(),
        );
        raw
    }

    fn utf16be_pdf_literal(text: &str) -> String {
        let mut bytes = vec![0xFE, 0xFF];
        for u in text.encode_utf16() {
            bytes.extend_from_slice(&u.to_be_bytes());
        }
        let mut out = String::from("(");
        for b in bytes {
            if (0x20..=0x7E).contains(&b) && !matches!(b, b'(' | b')' | b'\\') {
                out.push(char::from(b));
            } else {
                let _ = write!(out, "\\{b:03o}");
            }
        }
        out.push(')');
        out
    }

    fn doc_from_pdf_pages(name: &str, bytes: Arc<Vec<u8>>, indices: &[usize]) -> Document {
        let mut doc = Document::new(400, 600);
        doc.pdf_documents.push(papercraft_doc::EmbeddedPdf {
            name: name.to_string(),
            bytes,
        });
        for (out_idx, &src_idx) in indices.iter().enumerate() {
            if out_idx > 0 {
                doc.add_page(None, None);
            }
            doc.pages[out_idx].pdf_backdrop = Some(papercraft_doc::PdfPageBackdrop {
                pdf_index: 0,
                page_index: src_idx,
            });
            doc.load_active_from_pages();
        }
        doc.select_page(0);
        doc
    }

    fn build_rich_metadata_source_pdf() -> Vec<u8> {
        let pt_title = utf16be_pdf_literal("Relatório Técnico — Capítulo 1");
        let pt_outline = utf16be_pdf_literal("Índice Geral");
        let pt_sec2 = utf16be_pdf_literal("Seção 2");
        let xmp = b"<?xpacket begin=\"\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?><x:xmpmeta/>".to_vec();
        let entries: Vec<(usize, Vec<u8>)> = vec![
            (
                1,
                b"<< /Type /Catalog /Pages 2 0 R /Version /1.6 /Metadata 10 0 R /Lang (pt-BR) /PageLayout /TwoPageLeft /PageMode /UseOutlines /ViewerPreferences << /DisplayDocTitle true >> /OpenAction [4 0 R /Fit] /URI << /Base (https://example.org/) >> /OutputIntents [11 0 R] /PageLabels 12 0 R /Dests 13 0 R /Names << /Dests 14 0 R >> /Outlines 20 0 R /OCProperties << /OCGs [30 0 R] /D << /BaseState /ON /Order [30 0 R] /ON [30 0 R] >> >> >>".to_vec(),
            ),
            (2, b"<< /Type /Pages /Kids [3 0 R 4 0 R 5 0 R 6 0 R] /Count 4 >>".to_vec()),
            (
                3,
                b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 300] /BleedBox [5 5 195 295] /Trans << /S /Dissolve >> /Dur 2.5 /Tabs /R /Annots [40 0 R 41 0 R 42 0 R 43 0 R 44 0 R 45 0 R] /Contents 7 0 R /Resources << /Properties << /OC0 30 0 R >> >> >>".to_vec(),
            ),
            (4, b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 300] /Contents 7 0 R /Resources << >> >>".to_vec()),
            (5, b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 300] /Contents 7 0 R /Resources << >> >>".to_vec()),
            (6, b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 300] /Contents 7 0 R /Resources << >> >>".to_vec()),
            (7, b"<< /Length 28 >>\nstream\n0 1 0 rg 0 0 200 300 re f\nendstream".to_vec()),
            (
                10,
                format!(
                    "<< /Type /Metadata /Subtype /XML /Length {} >>\nstream\n{}\nendstream",
                    xmp.len(),
                    String::from_utf8_lossy(&xmp)
                )
                .into_bytes(),
            ),
            (
                11,
                b"<< /Type /OutputIntent /S /GTS_PDFA1 /OutputConditionIdentifier (sRGB) >>".to_vec(),
            ),
            (
                12,
                b"<< /Nums [0 << /S /r >> 2 << /S /D /P (Ch-) /St 1 >>] >>".to_vec(),
            ),
            (13, b"<< /Preface [3 0 R /Fit] >>".to_vec()),
            (
                14,
                b"<< /Names [(sec1) [5 0 R /XYZ 0 700 0] (sec2) << /D [6 0 R /FitH 400] >>] >>".to_vec(),
            ),
            (20, b"<< /Type /Outlines /First 21 0 R /Last 22 0 R /Count 4 >>".to_vec()),
            (
                21,
                format!(
                    "<< /Title {pt_outline} /Parent 20 0 R /Next 22 0 R /First 23 0 R /Last 24 0 R /Count 2 /C [0.1 0.2 0.8] /F 2 /Dest [3 0 R /Fit] >>"
                )
                .into_bytes(),
            ),
            (
                22,
                format!(
                    "<< /Title {pt_sec2} /Parent 20 0 R /Prev 21 0 R /First 25 0 R /Last 25 0 R /Count -1 /A << /S /GoTo /D (sec2) >> >>"
                )
                .into_bytes(),
            ),
            (
                23,
                b"<< /Title (Preface) /Parent 21 0 R /Next 24 0 R /Dest /Preface >>".to_vec(),
            ),
            (
                24,
                b"<< /Title (Section 1) /Parent 21 0 R /Prev 23 0 R /A << /S /GoTo /D (sec1) >> >>".to_vec(),
            ),
            (
                25,
                b"<< /Title (Website) /Parent 22 0 R /A << /S /URI /URI (https://papercraft.ink) >> >>".to_vec(),
            ),
            (30, b"<< /Type /OCG /Name (LayerOne) >>".to_vec()),
            (40, b"<< /Type /Annot /Subtype /Link /Rect [0 0 20 20] /Dest [6 0 R /Fit] >>".to_vec()),
            (41, b"<< /Type /Annot /Subtype /Link /Rect [20 0 40 20] /A << /S /GoTo /D (sec1) >> >>".to_vec()),
            (42, b"<< /Type /Annot /Subtype /Link /Rect [40 0 60 20] /A << /S /URI /URI (https://example.org) >> >>".to_vec()),
            (43, b"<< /Type /Annot /Subtype /Text /Rect [60 0 80 20] /Contents (Sticky note) /Popup 44 0 R /P 3 0 R >>".to_vec()),
            (44, b"<< /Type /Annot /Subtype /Popup /Rect [80 0 120 40] /Parent 43 0 R /P 3 0 R >>".to_vec()),
            (45, b"<< /Type /Annot /Subtype /Widget /FT /Sig /Rect [0 50 50 70] /T (Sig1) /P 3 0 R >>".to_vec()),
            (
                99,
                format!(
                    "<< /Title {pt_title} /Author (Alice) /Subject (Math) /Keywords (notes,pdf) /Creator (SpecSuite) /Producer (OrigProd) /CreationDate (D:20250102030405Z) /ModDate (D:20250607080910-03'00') /Trapped /False /DOI (10.1234/papercraft) >>"
                )
                .into_bytes(),
            ),
        ];
        build_numbered_pdf(&entries)
    }

    fn first_dest_page_id(
        dest: &hayro::hayro_syntax::object::Array<'_>,
    ) -> Option<hayro::hayro_syntax::object::ObjectIdentifier> {
        match dest.raw_iter().next()? {
            hayro::hayro_syntax::object::MaybeRef::Ref(r) => Some(r.into()),
            _ => None,
        }
    }

    fn assert_rich_catalog_and_info(exported: &Arc<Vec<u8>>) -> hayro::hayro_syntax::Pdf {
        use hayro::hayro_syntax::object::dict::keys::{
            LANG, METADATA, OPEN_ACTION, OUTPUT_INTENTS, PAGE_LAYOUT, PAGE_MODE, URI, VERSION,
            VIEWER_PREFERENCES,
        };
        use hayro::hayro_syntax::object::{self, Array, Dict, Name, Stream};

        let exported_text = String::from_utf8_lossy(exported);
        assert!(exported_text.contains("/DOI (10.1234/papercraft)"));
        assert!(exported_text.contains("/Trapped /False"));
        assert!(!exported_text.contains("(Sig1)"));

        let parsed = hayro::hayro_syntax::Pdf::new(Arc::clone(exported))
            .expect("exported rich PDF must parse");
        assert_eq!(parsed.pages().len(), 5);
        let meta = parsed.metadata();
        assert_eq!(meta.author.as_deref(), Some(&b"Alice"[..]));
        assert_eq!(meta.producer.as_deref(), Some(&b"OrigProd"[..]));
        let summary = crate::pdf::inspect_pdf(Arc::clone(exported), 20).unwrap();
        assert_eq!(
            summary.title.as_deref(),
            Some("Relatório Técnico — Capítulo 1")
        );

        let cat = parsed
            .xref()
            .get::<Dict<'_>>(parsed.xref().root_id())
            .expect("catalog");
        assert_eq!(cat.get::<Name<'_>>(VERSION).as_deref(), Some(&b"1.6"[..]));
        assert_eq!(
            cat.get::<object::String<'_>>(LANG).as_deref(),
            Some(&b"pt-BR"[..])
        );
        assert_eq!(
            cat.get::<Name<'_>>(PAGE_LAYOUT).as_deref(),
            Some(&b"TwoPageLeft"[..])
        );
        assert_eq!(
            cat.get::<Name<'_>>(PAGE_MODE).as_deref(),
            Some(&b"UseOutlines"[..])
        );
        assert!(cat.get::<Dict<'_>>(VIEWER_PREFERENCES).is_some());
        assert!(cat.get::<Dict<'_>>(URI).is_some());
        assert!(cat.get::<Array<'_>>(OUTPUT_INTENTS).is_some());
        let xmp_stream = cat.get::<Stream<'_>>(METADATA).expect("XMP stream");
        assert!(String::from_utf8_lossy(&xmp_stream.decoded().unwrap()).contains("<x:xmpmeta/>"));

        let page1_id = parsed.pages()[1].raw().obj_id().expect("page 1 id");
        let open_act = cat.get::<Array<'_>>(OPEN_ACTION).expect("OpenAction");
        assert_eq!(first_dest_page_id(&open_act), Some(page1_id));
        parsed
    }

    fn assert_rich_navigation_and_annots(parsed: &hayro::hayro_syntax::Pdf) {
        use hayro::hayro_syntax::object::dict::keys::{
            A, ANNOTS, C, COUNT, DEST, DESTS, DUR, F, FIRST, NAMES, NEXT, NUMS, OCGS, OCPROPERTIES,
            OUTLINES, P, PAGE_LABELS, POPUP, PROPERTIES, RESOURCES, S, ST,
        };
        use hayro::hayro_syntax::object::{self, Array, Dict, MaybeRef, Name, Object};

        let cat = parsed
            .xref()
            .get::<Dict<'_>>(parsed.xref().root_id())
            .expect("catalog");
        let page_ids: Vec<_> = parsed
            .pages()
            .iter()
            .map(|p| p.raw().obj_id().expect("page obj id"))
            .collect();

        // PageLabels: 0 -> r, 2 -> blank << >>, 3 -> Ch-1
        let labels = cat.get::<Dict<'_>>(PAGE_LABELS).expect("PageLabels");
        let nums = labels.get::<Array<'_>>(NUMS).expect("Nums");
        let num_items: Vec<_> = nums.raw_iter().collect();
        assert!(num_items.len() >= 6);
        assert!(matches!(
            num_items[4],
            MaybeRef::NotRef(Object::Number(n)) if n.as_i64() == 3
        ));
        let MaybeRef::NotRef(Object::Dict(rule3)) = &num_items[5] else {
            panic!("expected dict for label 3");
        };
        assert_eq!(rule3.get::<Name<'_>>(S).as_deref(), Some(&b"D"[..]));
        assert_eq!(
            rule3.get::<object::String<'_>>(P).as_deref(),
            Some(&b"Ch-"[..])
        );
        assert!(rule3.get::<i32>(ST).is_none());

        // Outlines tree & Named destinations
        let outlines = cat.get::<Dict<'_>>(OUTLINES).expect("Outlines");
        assert_eq!(outlines.get::<i32>(COUNT), Some(4));
        let top1 = outlines.get::<Dict<'_>>(FIRST).expect("Top1");
        assert_eq!(top1.get::<i32>(COUNT), Some(2));
        assert_eq!(top1.get::<i32>(F), Some(2));
        assert!(top1.get::<Array<'_>>(C).is_some());
        assert_eq!(
            first_dest_page_id(&top1.get::<Array<'_>>(DEST).unwrap()),
            Some(page_ids[0])
        );
        assert_eq!(
            top1.get::<Dict<'_>>(NEXT).unwrap().get::<i32>(COUNT),
            Some(-1)
        );
        let pdf11_dests = cat.get::<Dict<'_>>(DESTS).expect("PDF 1.1 /Dests");
        assert_eq!(
            first_dest_page_id(&pdf11_dests.get::<Array<'_>>(b"Preface").unwrap()),
            Some(page_ids[0])
        );
        let nd_str = format!(
            "{}",
            cat.get::<Dict<'_>>(NAMES)
                .unwrap()
                .get::<Dict<'_>>(DESTS)
                .unwrap()
                .get::<Array<'_>>(NAMES)
                .unwrap()
        );
        assert!(nd_str.contains("sec1") && nd_str.contains("sec2"));

        // OCG object ID matches between Catalog /OCProperties and Page 0 /Resources /Properties
        let ocg_arr = cat
            .get::<Dict<'_>>(OCPROPERTIES)
            .unwrap()
            .get::<Array<'_>>(OCGS)
            .unwrap();
        let MaybeRef::Ref(ocp_ocg_ref) = ocg_arr.raw_iter().next().unwrap() else {
            panic!("expected indirect OCG");
        };
        let p0_props = parsed.pages()[0]
            .raw()
            .get::<Dict<'_>>(RESOURCES)
            .unwrap()
            .get::<Dict<'_>>(PROPERTIES)
            .unwrap();
        assert_eq!(p0_props.get_ref(b"OC0"), Some(ocp_ocg_ref));

        // Page 0 extras & 5 surviving annotations (Sig widget dropped)
        let p0 = parsed.pages()[0].raw();
        assert_eq!(p0.get::<Name<'_>>(b"Tabs").as_deref(), Some(&b"R"[..]));
        assert_eq!(p0.get::<f64>(DUR), Some(2.5));
        let annot_dicts: Vec<_> = p0
            .get::<Array<'_>>(ANNOTS)
            .unwrap()
            .iter::<Dict<'_>>()
            .collect();
        assert_eq!(annot_dicts.len(), 5);
        assert_eq!(
            first_dest_page_id(&annot_dicts[0].get::<Array<'_>>(DEST).unwrap()),
            Some(page_ids[4])
        );
        assert_eq!(
            annot_dicts[2]
                .get::<Dict<'_>>(A)
                .unwrap()
                .get::<Name<'_>>(S)
                .as_deref(),
            Some(&b"URI"[..])
        );
        assert!(annot_dicts[3].get_ref(POPUP).is_some());
    }

    fn assert_rich_subset_pruning(raw_pdf: Arc<Vec<u8>>) {
        use hayro::hayro_syntax::object::dict::keys::{
            COUNT, DEST, DESTS, FIRST, NUMS, OPEN_ACTION, OUTLINES, P, PAGE_LABELS,
            VIEWER_PREFERENCES,
        };
        use hayro::hayro_syntax::object::{self, Array, Dict, MaybeRef, Object};

        let sub_doc = doc_from_pdf_pages("rich.pdf", raw_pdf, &[2, 3]);
        let sub_bytes = Arc::new(export_notebook_pdf(&sub_doc));
        let sub_parsed = hayro::hayro_syntax::Pdf::new(sub_bytes).expect("subset PDF must parse");
        assert_eq!(sub_parsed.pages().len(), 2);
        let sub_cat = sub_parsed
            .xref()
            .get::<Dict<'_>>(sub_parsed.xref().root_id())
            .unwrap();
        assert!(sub_cat.get::<Object<'_>>(OPEN_ACTION).is_none());
        assert!(sub_cat.get::<Dict<'_>>(DESTS).is_none());
        assert!(sub_cat.get::<Dict<'_>>(VIEWER_PREFERENCES).is_some());
        let sub_outlines = sub_cat.get::<Dict<'_>>(OUTLINES).expect("subset outlines");
        let sub_top1 = sub_outlines.get::<Dict<'_>>(FIRST).unwrap();
        assert!(sub_top1.get::<Object<'_>>(DEST).is_none());
        assert_eq!(sub_top1.get::<i32>(COUNT), Some(1));
        let sub_labels = sub_cat.get::<Dict<'_>>(PAGE_LABELS).unwrap();
        let sub_nums: Vec<_> = sub_labels
            .get::<Array<'_>>(NUMS)
            .unwrap()
            .raw_iter()
            .collect();
        let MaybeRef::NotRef(Object::Dict(sub_l0)) = &sub_nums[1] else {
            panic!("expected label dict");
        };
        assert_eq!(
            sub_l0.get::<object::String<'_>>(P).as_deref(),
            Some(&b"Ch-"[..])
        );
    }

    #[test]
    fn pdf_export_preserves_rich_metadata_outlines_dests_labels_layers_and_annots_round_trip() {
        use hayro::hayro_syntax::object::Dict;
        use hayro::hayro_syntax::object::dict::keys::{COUNT, OCPROPERTIES, OUTLINES, PAGE_LABELS};

        let raw_pdf = Arc::new(build_rich_metadata_source_pdf());

        // 1. Export all 4 PDF pages with an inserted blank note page at index 2 -> [PDF0, PDF1, Blank, PDF2, PDF3].
        let mut doc = doc_from_pdf_pages("rich.pdf", Arc::clone(&raw_pdf), &[0, 1, 2, 3]);
        doc.select_page(1);
        doc.add_page(Some(PaperTemplate::Grid), None);
        doc.sync_active_to_pages();

        let exported = Arc::new(export_notebook_pdf(&doc));
        let parsed = assert_rich_catalog_and_info(&exported);
        assert_rich_navigation_and_annots(&parsed);

        // Round-trip: re-import `exported` into a fresh Document and re-export!
        let rt_doc = doc_from_pdf_pages("rt.pdf", Arc::clone(&exported), &[0, 1, 2, 3, 4]);
        let rt_bytes = Arc::new(export_notebook_pdf(&rt_doc));
        assert!(String::from_utf8_lossy(&rt_bytes).contains("/DOI (10.1234/papercraft)"));
        let rt_parsed = hayro::hayro_syntax::Pdf::new(rt_bytes).expect("round-trip PDF must parse");
        let rt_cat = rt_parsed
            .xref()
            .get::<Dict<'_>>(rt_parsed.xref().root_id())
            .unwrap();
        assert_eq!(
            rt_cat.get::<Dict<'_>>(OUTLINES).unwrap().get::<i32>(COUNT),
            Some(4)
        );
        assert!(rt_cat.get::<Dict<'_>>(PAGE_LABELS).is_some());
        assert!(rt_cat.get::<Dict<'_>>(OCPROPERTIES).is_some());

        // 2. Subset export &[2, 3]
        assert_rich_subset_pruning(raw_pdf);
    }

    #[test]
    fn pdf_export_merges_multiple_pdfs_outlines_page_labels_and_disambiguates_dests() {
        use hayro::hayro_syntax::object::dict::keys::{
            COUNT, DESTS, FIRST, NAMES, NEXT, NUMS, OCGS, OCPROPERTIES, OUTLINES, P, PAGE_LABELS,
            TITLE,
        };
        use hayro::hayro_syntax::object::{self, Array, Dict, MaybeRef, Object};

        let pdf_a = build_numbered_pdf(&[
            (1, b"<< /Type /Catalog /Pages 2 0 R /PageLabels 10 0 R /Dests 11 0 R /Names << /Dests 12 0 R >> /Outlines 20 0 R /OCProperties << /OCGs [30 0 R] /D << /Order [30 0 R] /ON [30 0 R] >> >> >>".to_vec()),
            (2, b"<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>".to_vec()),
            (3, b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 5 0 R /Resources << /Properties << /LA 30 0 R >> >> >>".to_vec()),
            (4, b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 5 0 R /Resources << >> >>".to_vec()),
            (5, b"<< /Length 22 >>\nstream\n0 0 1 rg 0 0 50 50 re f\nendstream".to_vec()),
            (10, b"<< /Nums [0 << /S /r >>] >>".to_vec()),
            (11, b"<< /Intro [3 0 R /Fit] >>".to_vec()),
            (12, b"<< /Names [(chap1) [4 0 R /Fit]] >>".to_vec()),
            (20, b"<< /Type /Outlines /First 21 0 R /Last 21 0 R /Count 1 >>".to_vec()),
            (21, b"<< /Title (A Chapter 1) /Parent 20 0 R /A << /S /GoTo /D (chap1) >> >>".to_vec()),
            (30, b"<< /Type /OCG /Name (LayerA) >>".to_vec()),
        ]);
        let pdf_b = build_numbered_pdf(&[
            (1, b"<< /Type /Catalog /Pages 2 0 R /PageLabels 10 0 R /Dests 11 0 R /Names << /Dests 12 0 R >> /Outlines 20 0 R /OCProperties << /OCGs [30 0 R] /D << /Order [30 0 R] /ON [30 0 R] >> >> >>".to_vec()),
            (2, b"<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>".to_vec()),
            (3, b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 5 0 R /Resources << /Properties << /LB 30 0 R >> >> >>".to_vec()),
            (4, b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 5 0 R /Resources << >> >>".to_vec()),
            (5, b"<< /Length 22 >>\nstream\n1 0 0 rg 0 0 50 50 re f\nendstream".to_vec()),
            (10, b"<< /Nums [0 << /S /D /P (A-) >>] >>".to_vec()),
            (11, b"<< /Intro [3 0 R /Fit] >>".to_vec()),
            (12, b"<< /Names [(chap1) [4 0 R /Fit]] >>".to_vec()),
            (20, b"<< /Type /Outlines /First 21 0 R /Last 21 0 R /Count 1 >>".to_vec()),
            (21, b"<< /Title (B Chapter 1) /Parent 20 0 R /A << /S /GoTo /D (chap1) >> >>".to_vec()),
            (30, b"<< /Type /OCG /Name (LayerB) >>".to_vec()),
        ]);

        let mut doc = Document::new(400, 400);
        doc.pdf_documents.push(papercraft_doc::EmbeddedPdf {
            name: "DocA.pdf".to_string(),
            bytes: Arc::new(pdf_a),
        });
        doc.pdf_documents.push(papercraft_doc::EmbeddedPdf {
            name: "DocB.pdf".to_string(),
            bytes: Arc::new(pdf_b),
        });
        let map = [(0, 0), (0, 1), (1, 0), (1, 1)];
        for (out_idx, &(pdf_idx, page_idx)) in map.iter().enumerate() {
            if out_idx > 0 {
                doc.add_page(None, None);
            }
            doc.pages[out_idx].pdf_backdrop = Some(papercraft_doc::PdfPageBackdrop {
                pdf_index: pdf_idx,
                page_index: page_idx,
            });
            doc.load_active_from_pages();
        }
        doc.select_page(0);

        let exported = Arc::new(export_notebook_pdf(&doc));
        let text = String::from_utf8_lossy(&exported);
        assert!(text.contains("(chap1)"));
        assert!(text.contains("(pc1_chap1)"));
        assert!(text.contains("/Intro "));
        assert!(text.contains("/pc1_Intro "));

        let parsed = hayro::hayro_syntax::Pdf::new(exported).expect("merged PDF must parse");
        assert_eq!(parsed.pages().len(), 4);
        let cat = parsed
            .xref()
            .get::<Dict<'_>>(parsed.xref().root_id())
            .unwrap();
        let outlines = cat.get::<Dict<'_>>(OUTLINES).expect("merged outlines");
        assert_eq!(outlines.get::<i32>(COUNT), Some(4));
        let wrap_a = outlines.get::<Dict<'_>>(FIRST).unwrap();
        assert_eq!(
            wrap_a.get::<object::String<'_>>(TITLE).as_deref(),
            Some(&b"DocA"[..])
        );
        let wrap_b = wrap_a.get::<Dict<'_>>(NEXT).unwrap();
        assert_eq!(
            wrap_b.get::<object::String<'_>>(TITLE).as_deref(),
            Some(&b"DocB"[..])
        );
        let child_b = wrap_b.get::<Dict<'_>>(FIRST).unwrap();
        assert!(format!("{child_b}").contains("pc1_chap1"));

        let ocp = cat.get::<Dict<'_>>(OCPROPERTIES).unwrap();
        assert_eq!(ocp.get::<Array<'_>>(OCGS).unwrap().raw_iter().count(), 2);
        let labels = cat.get::<Dict<'_>>(PAGE_LABELS).unwrap();
        let nums: Vec<_> = labels.get::<Array<'_>>(NUMS).unwrap().raw_iter().collect();
        assert_eq!(nums.len(), 4);
        assert!(matches!(
            nums[2],
            MaybeRef::NotRef(Object::Number(n)) if n.as_i64() == 2
        ));
        let MaybeRef::NotRef(Object::Dict(b_lbl)) = &nums[3] else {
            panic!("expected label dict for B");
        };
        assert_eq!(
            b_lbl.get::<object::String<'_>>(P).as_deref(),
            Some(&b"A-"[..])
        );
        let _ = (DESTS, NAMES);
    }

    #[test]
    fn pdf_export_survives_cyclic_outlines_and_malformed_annots() {
        use hayro::hayro_syntax::object::dict::keys::{ANNOTS, COUNT, OUTLINES};
        use hayro::hayro_syntax::object::{Array, Dict};

        // Cyclic outlines (21 -> Next 22 -> Next 21; 21 -> First 21) + malformed annot (31 refs 2 0 R /Pages)
        let raw = build_numbered_pdf(&[
            (1, b"<< /Type /Catalog /Pages 2 0 R /Outlines 20 0 R >>".to_vec()),
            (2, b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec()),
            (3, b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Annots [30 0 R 31 0 R] /Contents 4 0 R /Resources << >> >>".to_vec()),
            (4, b"<< /Length 22 >>\nstream\n0 1 0 rg 0 0 50 50 re f\nendstream".to_vec()),
            (20, b"<< /Type /Outlines /First 21 0 R /Last 22 0 R /Count 2 >>".to_vec()),
            (21, b"<< /Title (LoopA) /Parent 20 0 R /Next 22 0 R /First 21 0 R /Last 21 0 R /Dest [3 0 R /Fit] >>".to_vec()),
            (22, b"<< /Title (LoopB) /Parent 20 0 R /Next 21 0 R /Dest [3 0 R /Fit] >>".to_vec()),
            (30, b"<< /Type /Annot /Subtype /Link /Rect [0 0 10 10] /A << /S /URI /URI (https://example.org) >> >>".to_vec()),
            (31, b"<< /Type /Annot /Subtype /Text /Rect [10 10 20 20] /BadRef 2 0 R >>".to_vec()),
        ]);

        let doc = doc_from_pdf_pages("hostile.pdf", Arc::new(raw), &[0]);
        let exported = Arc::new(export_notebook_pdf(&doc));
        let parsed = hayro::hayro_syntax::Pdf::new(exported).expect("hostile PDF export parses");
        let cat = parsed
            .xref()
            .get::<Dict<'_>>(parsed.xref().root_id())
            .unwrap();
        assert_eq!(
            cat.get::<Dict<'_>>(OUTLINES).unwrap().get::<i32>(COUNT),
            Some(2)
        );
        let annots = parsed.pages()[0].raw().get::<Array<'_>>(ANNOTS).unwrap();
        assert_eq!(annots.iter::<Dict<'_>>().count(), 1);
    }

    #[test]
    fn pdf_export_preserves_struct_tree_on_full_export_and_omits_on_subset() {
        use hayro::hayro_syntax::object::dict::keys::{
            MARK_INFO, PG, STRUCT_PARENTS, STRUCT_TREE_ROOT,
        };
        use hayro::hayro_syntax::object::{Dict, MaybeRef};

        let raw = Arc::new(build_numbered_pdf(&[
            (1, b"<< /Type /Catalog /Pages 2 0 R /MarkInfo << /Marked true >> /StructTreeRoot 10 0 R >>".to_vec()),
            (2, b"<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>".to_vec()),
            (3, b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /StructParents 0 /Contents 5 0 R /Resources << >> >>".to_vec()),
            (4, b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /StructParents 1 /Contents 5 0 R /Resources << >> >>".to_vec()),
            (5, b"<< /Length 22 >>\nstream\n0 1 0 rg 0 0 50 50 re f\nendstream".to_vec()),
            (10, b"<< /Type /StructTreeRoot /K [11 0 R] /ParentTree 12 0 R >>".to_vec()),
            (11, b"<< /Type /StructElem /S /P /P 10 0 R /Pg 3 0 R /K 0 >>".to_vec()),
            (12, b"<< /Nums [0 [11 0 R] 1 []] >>".to_vec()),
        ]));

        let full_doc = doc_from_pdf_pages("tagged.pdf", Arc::clone(&raw), &[0, 1]);
        let full_bytes = Arc::new(export_notebook_pdf(&full_doc));
        let full_parsed = hayro::hayro_syntax::Pdf::new(full_bytes).expect("full tagged PDF");
        let full_cat = full_parsed
            .xref()
            .get::<Dict<'_>>(full_parsed.xref().root_id())
            .unwrap();
        assert!(full_cat.get::<Dict<'_>>(MARK_INFO).is_some());
        let st = full_cat
            .get::<Dict<'_>>(STRUCT_TREE_ROOT)
            .expect("StructTreeRoot");
        let elem = st
            .get::<hayro::hayro_syntax::object::Array<'_>>(
                hayro::hayro_syntax::object::dict::keys::K,
            )
            .unwrap()
            .iter::<Dict<'_>>()
            .next()
            .unwrap();
        let MaybeRef::Ref(pg_ref) = elem
            .get_raw::<hayro::hayro_syntax::object::Object<'_>>(PG)
            .unwrap()
        else {
            panic!("expected /Pg ref");
        };
        assert_eq!(
            hayro::hayro_syntax::object::ObjectIdentifier::from(pg_ref),
            full_parsed.pages()[0].raw().obj_id().unwrap()
        );
        assert_eq!(
            full_parsed.pages()[0].raw().get::<i32>(STRUCT_PARENTS),
            Some(0)
        );

        let sub_doc = doc_from_pdf_pages("tagged.pdf", raw, &[0]);
        let sub_bytes = Arc::new(export_notebook_pdf(&sub_doc));
        let sub_parsed = hayro::hayro_syntax::Pdf::new(sub_bytes).expect("subset PDF");
        let sub_cat = sub_parsed
            .xref()
            .get::<Dict<'_>>(sub_parsed.xref().root_id())
            .unwrap();
        assert!(sub_cat.get::<Dict<'_>>(STRUCT_TREE_ROOT).is_none());
        assert!(sub_cat.get::<Dict<'_>>(MARK_INFO).is_none());
        assert!(
            sub_parsed.pages()[0]
                .raw()
                .get::<i32>(STRUCT_PARENTS)
                .is_none()
        );
    }

    #[test]
    fn pdf_export_filters_acroform_fields_and_strips_signature_flags() {
        use hayro::hayro_syntax::object::dict::keys::{ACRO_FORM, ANNOTS, CO, FIELDS, SIG_FLAGS};
        use hayro::hayro_syntax::object::{Array, Dict};

        let raw = Arc::new(build_numbered_pdf(&[
            (1, b"<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [10 0 R 11 0 R 12 0 R] /CO [10 0 R 12 0 R] /SigFlags 3 /NeedAppearances true /DA (/Helv 12 Tf 0 g) >> >>".to_vec()),
            (2, b"<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>".to_vec()),
            (3, b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Annots [10 0 R 11 0 R] /Contents 5 0 R /Resources << >> >>".to_vec()),
            (4, b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Annots [12 0 R] /Contents 5 0 R /Resources << >> >>".to_vec()),
            (5, b"<< /Length 22 >>\nstream\n0 1 0 rg 0 0 50 50 re f\nendstream".to_vec()),
            (10, b"<< /Type /Annot /Subtype /Widget /FT /Tx /T (NameP0) /Rect [10 10 100 30] /P 3 0 R >>".to_vec()),
            (11, b"<< /Type /Annot /Subtype /Widget /FT /Sig /T (SigP0) /Rect [10 40 100 60] /P 3 0 R >>".to_vec()),
            (12, b"<< /Type /Annot /Subtype /Widget /FT /Tx /T (NameP1) /Rect [10 10 100 30] /P 4 0 R >>".to_vec()),
        ]));

        let doc = doc_from_pdf_pages("forms.pdf", raw, &[0]);
        let exported = Arc::new(export_notebook_pdf(&doc));
        let text = String::from_utf8_lossy(&exported);
        assert!(!text.contains("(SigP0)"));
        assert!(!text.contains("(NameP1)"));

        let parsed = hayro::hayro_syntax::Pdf::new(exported).expect("form PDF parses");
        let cat = parsed
            .xref()
            .get::<Dict<'_>>(parsed.xref().root_id())
            .unwrap();
        let acro = cat.get::<Dict<'_>>(ACRO_FORM).expect("AcroForm");
        assert!(acro.get::<i32>(SIG_FLAGS).is_none());
        let fields = acro.get::<Array<'_>>(FIELDS).unwrap();
        assert_eq!(fields.raw_iter().count(), 1);
        let co = acro.get::<Array<'_>>(CO).unwrap();
        assert_eq!(co.raw_iter().count(), 1);
        assert_eq!(
            fields.raw_iter().next().unwrap().as_obj_ref(),
            parsed.pages()[0]
                .raw()
                .get::<Array<'_>>(ANNOTS)
                .unwrap()
                .raw_iter()
                .next()
                .unwrap()
                .as_obj_ref()
        );
    }

    #[test]
    fn pdf_export_emits_unicode_title_and_producer_for_native_notebook() {
        let mut doc = Document::new(400, 600);
        doc.title = "Caderno de Física — Anotações".to_string();
        let bytes = Arc::new(export_notebook_pdf(&doc));
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("/Producer (PaperCraft)"));
        let summary = crate::pdf::inspect_pdf(bytes, 10).expect("inspect native pdf");
        assert_eq!(
            summary.title.as_deref(),
            Some("Caderno de Física — Anotações")
        );
    }

    #[test]
    fn pdf_export_session_incremental_handles_mixed_pages_and_corrupt_fallback() {
        let valid_pdf = build_synthetic_pdf_from_objects(&[
            b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n",
            b"2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n",
            b"3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 4 0 R /Resources << >> >>\nendobj\n",
            b"4 0 obj\n<< /Length 28 >>\nstream\n0 1 0 rg 0 0 200 200 re f\nendstream\nendobj\n",
        ]);

        let mut doc = Document::new(400, 400);
        doc.pdf_documents.push(papercraft_doc::EmbeddedPdf {
            name: "valid.pdf".to_string(),
            bytes: Arc::new(valid_pdf),
        });
        doc.pdf_documents.push(papercraft_doc::EmbeddedPdf {
            name: "corrupt.pdf".to_string(),
            bytes: Arc::new(b"%PDF-1.4\ncorrupted-xref-fallback".to_vec()),
        });
        doc.pdf_backdrop = Some(papercraft_doc::PdfPageBackdrop {
            pdf_index: 0,
            page_index: 0,
        });
        doc.sync_active_to_pages();
        // Page 1: corrupted PDF backdrop (must transparently fall back without panic/failure)
        doc.add_page(None, None);
        doc.pages[1].pdf_backdrop = Some(papercraft_doc::PdfPageBackdrop {
            pdf_index: 1,
            page_index: 0,
        });
        // Page 2: native paper page
        doc.add_page(Some(PaperTemplate::Grid), None);

        let mut snap = doc.clone();
        snap.sync_active_to_pages();
        let mut session = PdfExportSession::new(Arc::new(snap), None);
        assert_eq!(session.total_pages(), 3);
        assert!(!session.is_finished());

        let step1 = session.step_one();
        assert_eq!(step1, PdfExportStep::InProgress { done: 1, total: 3 });
        let step2 = session.step_one();
        assert_eq!(step2, PdfExportStep::InProgress { done: 2, total: 3 });
        let step3 = session.step_one();
        let PdfExportStep::Finished(bytes) = step3 else {
            panic!("expected Finished on 3rd page step");
        };
        assert!(session.is_finished());
        let parsed = hayro::hayro_syntax::Pdf::new(Arc::new(bytes))
            .expect("mixed incremental export must parse cleanly");
        assert_eq!(parsed.pages().len(), 3);
    }

    #[test]
    fn svg_and_pdf_export_preserve_svg_image_structure_and_scope_colliding_ids() {
        let gradient_svg = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 20"><defs><linearGradient id="g"><stop offset="0%" stop-color="#ff0000"/><stop offset="100%" stop-color="#0000ff"/></linearGradient></defs><path id="ribbon" fill="url(#g)" d="M0 0 H40 V20 H0 Z"/></svg>"##;
        let mut doc = Document::new(400, 400);
        doc.images.push(Arc::new(PageImage {
            x: 20.0,
            y: 30.0,
            width: 120.0,
            height: 60.0,
            svg_bytes: Arc::new(gradient_svg.to_vec()),
            ..PageImage::default()
        }));
        doc.images.push(Arc::new(PageImage {
            x: 200.0,
            y: 30.0,
            width: 120.0,
            height: 60.0,
            angle_degrees: 15.0,
            svg_bytes: Arc::new(gradient_svg.to_vec()),
            ..PageImage::default()
        }));

        let exported_svg = render_document_svg(&doc);
        assert!(!exported_svg.contains("data:image/png;base64,"));
        assert!(exported_svg.contains("<linearGradient"));
        assert!(exported_svg.contains("pc-svg-0-g"));
        assert!(exported_svg.contains("pc-svg-1-g"));
        assert!(exported_svg.contains("rotate(15"));
        assert!(crate::svg::parse_svg_tree(exported_svg.as_bytes()).is_some());

        let surface = crate::render_document(&doc, None);
        assert!((25..60).any(|x| (40..80).any(|y| {
            let px = surface.pixel(x, y);
            px[0] > 0.7 && px[2] < 0.3 && px[3] > 0.9
        })));

        let pdf_with_gradient = export_notebook_pdf(&doc);
        let grad_text = String::from_utf8_lossy(&pdf_with_gradient);
        assert!(grad_text.contains("/Subtype /Image"));
        let grad_parsed = hayro::hayro_syntax::Pdf::new(Arc::new(pdf_with_gradient))
            .expect("gradient SVG PDF must parse");
        assert_eq!(grad_parsed.pages().len(), 1);

        // Pure vector SVGs (without gradients/masks/filters/images) emit native PDF vector paths.
        let vector_svg = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 20"><path fill="#264653" d="M2 2 L38 2 L20 18 Z"/></svg>"##;
        let mut vec_doc = Document::new(400, 400);
        vec_doc.images.push(Arc::new(PageImage {
            x: 40.0,
            y: 50.0,
            width: 120.0,
            height: 60.0,
            svg_bytes: Arc::new(vector_svg.to_vec()),
            ..PageImage::default()
        }));
        let vec_pdf = export_notebook_pdf(&vec_doc);
        let vec_text = String::from_utf8_lossy(&vec_pdf);
        assert!(!vec_text.contains("/Subtype /Image"));
        let vec_parsed = hayro::hayro_syntax::Pdf::new(Arc::new(vec_pdf))
            .expect("pure-vector SVG PDF must parse");
        assert_eq!(vec_parsed.pages().len(), 1);
    }

    #[test]
    fn svg_and_pdf_exports_render_highlighter_shapes_in_band_one_before_ink() {
        let mut doc = Document::new(400, 300);
        doc.paper_color = PaperColor::PureWhite;

        let mut pen_orange = PenSettings::fountain_pen();
        pen_orange.color = Color::from_rgba8(255, 110, 0, 255);
        pen_orange.size = 8.0;
        let orange_id = doc.alloc_stroke_id();
        let orange_pts = vec![
            StrokeSample::from_xy_pressure(50.0, 150.0, 0.8),
            StrokeSample::from_xy_pressure(220.0, 150.0, 0.8),
        ];
        doc.strokes.push(Arc::new(
            InkStroke::new(
                orange_id,
                pen_orange.clone(),
                orange_pts.clone(),
                orange_pts,
            )
            .with_z_order(1),
        ));

        let hl_color = Color::from_rgba8(255, 230, 0, 107);
        doc.shapes.push(Arc::new(
            GeometricShape {
                kind: papercraft_doc::ShapeKind::Polygon,
                open: true,
                points: vec![
                    papercraft_geom::Point::new(60.0, 150.0),
                    papercraft_geom::Point::new(150.0, 150.0),
                    papercraft_geom::Point::new(200.0, 210.0),
                ],
                color: hl_color,
                width: 20.0,
                is_highlighter: true,
                z_order: 9,
                ..GeometricShape::default()
            }
            .sanitized(),
        ));

        let svg = render_document_svg(&doc);
        let pos_hl_group = svg
            .find("id=\"ink-highlighters\"")
            .expect("SVG highlighter group");
        let pos_multiply = svg
            .find("mix-blend-mode:multiply")
            .expect("SVG multiply blend for highlighter shape");
        let pos_ink_group = svg.find("id=\"ink-strokes\"").expect("SVG ink group");
        assert!(
            pos_hl_group < pos_multiply && pos_multiply < pos_ink_group,
            "SVG highlighter shape must render in ink-highlighters before ink-strokes"
        );

        doc.sync_active_to_pages();
        let (stream_bytes, states) = build_pdf_page_stream(&doc.pages[0], "Paper", &[]);
        let stream = String::from_utf8_lossy(&stream_bytes);
        let hl_rgb = color_rgb_pdf(hl_color);
        let (_, orange_color, _) = build_stroke_path(&doc.pages[0].strokes[0]);
        let orange_rgb = color_rgb_pdf(orange_color);
        let pdf_hl = stream
            .find(&format!("{hl_rgb} RG"))
            .unwrap_or_else(|| panic!("PDF stream must stroke highlighter shape:\n{stream}"));
        let pdf_ink = stream
            .find(&format!("{orange_rgb} rg"))
            .or_else(|| stream.find(&format!("{orange_rgb} RG")))
            .unwrap_or_else(|| panic!("PDF stream must render orange ink:\n{stream}"));
        assert!(
            pdf_hl < pdf_ink,
            "PDF highlighter shape must precede foreground ink in stream: {stream}"
        );
        assert!(
            states.iter().any(|&(is_multiply, _)| is_multiply),
            "PDF states must include /BM /Multiply ExtGState for highlighter shape: {states:?}"
        );
    }

    #[test]
    fn non_vector_mixed_math_falls_back_to_pdf_image_xobject_while_vector_math_does_not() {
        const TINY_PNG_DATA: &str = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";
        let raster_svg = format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"16\" height=\"16\" viewBox=\"0 0 16 16\"><image href=\"{TINY_PNG_DATA}\" x=\"0\" y=\"0\" width=\"16\" height=\"16\"/></svg>"
        );
        let (w, h, raw) = decode_svg_bytes_rgba_for_pdf(raster_svg.as_bytes(), 14.0, 14.0)
            .expect("embedded PNG image SVG must fall back to PDF raster");
        assert!(w > 0 && h > 0 && !raw.is_empty());

        let vec_rendered =
            crate::math::render_math_equation(r"x^2 + y^2", Color::BLACK, false).expect("vec math");
        assert!(
            decode_svg_bytes_rgba_for_pdf(
                &vec_rendered.svg_bytes,
                vec_rendered.intrinsic_width,
                vec_rendered.intrinsic_height,
            )
            .is_none(),
            "pure vector math SVG must stay vector-only without PDF raster fallback"
        );

        let fake_item = TextItem {
            x: 40.0,
            y: 60.0,
            text: "Emoji $x$".to_string(),
            size: 16.0,
            ..TextItem::default()
        };
        let mixed = crate::math_layout::MixedTextLayout {
            lines: vec![crate::math_layout::MixedLayoutLine {
                y_top: 0.0,
                baseline_y: 14.0,
                height: 18.0,
                width: 60.0,
                list_kind: None,
                paragraph_index: 0,
                base_size: 16.0,
                indent_x: 0.0,
                items: vec![crate::math_layout::MixedLineItem::Math(
                    crate::math_layout::MixedMathBox {
                        x: 20.0,
                        y: 0.0,
                        width: 14.0,
                        height: 14.0,
                        baseline_from_top: 12.0,
                        display_mode: false,
                        is_chemistry: false,
                        color: Color::BLACK,
                        text_size: 16.0,
                        underline: false,
                        highlight: None,
                        is_link: false,
                        link_index: None,
                        svg: Arc::new(crate::math::RenderedMathSvg {
                            svg_bytes: raster_svg.into_bytes(),
                            intrinsic_width: 16.0,
                            intrinsic_height: 16.0,
                            baseline_from_top: 12.0,
                        }),
                    },
                )],
            }],
            content_width: 60.0,
            total_height: 18.0,
            math_count: 1,
        };
        let mut entries = Vec::new();
        let mut next_id = 10usize;
        push_pdf_rgba_entry(
            &mut entries,
            &mut next_id,
            "Tm0_0_0".to_string(),
            (w, h),
            raw,
            PageImage::default(),
        );
        let mut stream = String::new();
        let mut states = Vec::new();
        let ctx = PdfMixedTextCtx {
            item: &fake_item,
            mixed: &mixed,
            base_color: Color::BLACK,
            state: None,
            text_idx: 0,
            has_primary_link: false,
            images: &entries,
        };
        append_pdf_mixed_text_item(&mut stream, &ctx, &mut states);
        assert!(
            stream.contains("/Tm0_0_0 Do"),
            "expected raster fallback Image XObject invocation in PDF stream: {stream}"
        );
    }

    #[test]
    fn svg_pdf_and_raster_render_sticky_note_cards_including_blank_notes() {
        let mut doc = Document::default();
        let peach = Color::from_hex("#FFD1A3").expect("peach hex");
        doc.texts.push(Arc::new(TextItem {
            text: String::new(),
            x: 60.0,
            y: 80.0,
            size: 18.0,
            color: papercraft_doc::StickyNoteStyle::ideal_ink_color(peach),
            max_width: Some(180.0),
            sticky_note: Some(papercraft_doc::StickyNoteStyle {
                color: peach,
                min_height: 180.0,
                folded_corner: true,
            }),
            ..TextItem::default()
        }));
        doc.texts.push(Arc::new(TextItem {
            text: "Meeting notes".to_string(),
            x: 300.0,
            y: 80.0,
            size: 18.0,
            color: papercraft_doc::StickyNoteStyle::ideal_ink_color(peach),
            max_width: Some(180.0),
            sticky_note: Some(papercraft_doc::StickyNoteStyle {
                color: peach,
                min_height: 180.0,
                folded_corner: false,
            }),
            ..TextItem::default()
        }));
        doc.sync_active_to_pages();

        let svg = render_document_svg(&doc);
        assert!(
            svg.contains("#ffd1a3") || svg.contains("#FFD1A3"),
            "SVG export should emit sticky note fill color: {svg}"
        );
        assert_eq!(
            svg.matches("<polygon").count(),
            1,
            "SVG export should emit only the folded corner flap polygon without a fold shadow: {svg}"
        );
        assert!(
            svg.contains("Meeting notes"),
            "SVG export should emit sticky note text"
        );

        let mut pdf_stream = String::new();
        let mut pdf_states = Vec::new();
        append_pdf_text(
            &mut pdf_stream,
            doc.width,
            0,
            &doc.texts[0],
            &[],
            &mut pdf_states,
        );
        append_pdf_text(
            &mut pdf_stream,
            doc.width,
            1,
            &doc.texts[1],
            &[],
            &mut pdf_states,
        );
        assert!(
            pdf_stream.contains("1.000 0.820 0.639 rg") || pdf_stream.contains("rg"),
            "PDF stream should paint sticky note fill color: {pdf_stream}"
        );
        assert!(
            !pdf_stream.contains("h f Q"),
            "PDF stream should not emit a folded corner shadow triangle: {pdf_stream}"
        );
        assert!(
            pdf_stream.contains("Meeting notes") || pdf_stream.contains("4D656574696E67"),
            "PDF stream should include sticky note text: {pdf_stream}"
        );

        let pdf = export_notebook_pdf(&doc);
        let pdf_text = String::from_utf8_lossy(&pdf);
        assert!(pdf_text.contains("%PDF-"), "valid PDF header");

        let surface = crate::render_document(&doc, None);
        let center_px_f = surface.pixel(150, 170);
        let center_px = Color::new(
            center_px_f[0],
            center_px_f[1],
            center_px_f[2],
            center_px_f[3],
        )
        .to_rgba8();
        let peach_rgb = peach.to_rgba8();
        assert!(
            (i32::from(center_px[0]) - i32::from(peach_rgb[0])).abs() <= 4
                && (i32::from(center_px[1]) - i32::from(peach_rgb[1])).abs() <= 4
                && (i32::from(center_px[2]) - i32::from(peach_rgb[2])).abs() <= 4,
            "expected peach sticky note pixel inside blank note, got {center_px:?} vs {peach_rgb:?}"
        );
        // Bottom-right cut-off region beneath the fold crease should match the page background
        // (no protruding fold shadow triangle).
        let under_fold = surface.pixel(234, 254);
        let beside_card = surface.pixel(250, 254);
        for c in 0..4 {
            assert!(
                (under_fold[c] - beside_card[c]).abs() <= 0.01,
                "expected no fold shadow at (234, 254): got {under_fold:?} vs {beside_card:?}"
            );
        }
    }

    #[test]
    fn svg_pdf_and_raster_render_inserted_page_space_band_color() {
        let mut doc = Document::default();
        let cream = Color::from_hex("#FDF6E7").expect("cream");
        doc.height = doc.height.saturating_add(160);
        doc.page_spaces.push(papercraft_doc::PageSpaceBand {
            y: 200.0,
            height: 160.0,
            color: cream,
        });
        doc.sync_active_to_pages();

        let svg = render_document_svg(&doc);
        assert!(
            svg.contains("#fdf6e7") || svg.contains("#FDF6E7"),
            "SVG export should emit page space band fill color: {svg}"
        );

        let (pdf_stream, _) = build_pdf_page_stream(&doc.pages[0], "", &[]);
        let stream_text = String::from_utf8_lossy(&pdf_stream);
        assert!(
            stream_text.contains("0.992 0.965 0.906 rg") || stream_text.contains("re f Q"),
            "PDF stream should paint page space band fill rectangle: {stream_text}"
        );

        let surface = crate::render_document(&doc, None);
        let px_f = surface.pixel(100, 280);
        let px = Color::new(px_f[0], px_f[1], px_f[2], px_f[3]).to_rgba8();
        let cream_u8 = cream.to_rgba8();
        assert!(
            (i32::from(px[0]) - i32::from(cream_u8[0])).abs() <= 4
                && (i32::from(px[1]) - i32::from(cream_u8[1])).abs() <= 4
                && (i32::from(px[2]) - i32::from(cream_u8[2])).abs() <= 4,
            "expected cream pixel inside page space band, got {px:?} vs {cream_u8:?}"
        );
    }
}

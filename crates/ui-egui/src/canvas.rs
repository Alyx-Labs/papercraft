//! Interactive drawing & handwriting canvas with cached ribbon meshes,
//! Paper ruling, pulled-string tether, and dynamic nib/eraser cursor.

use std::collections::HashSet;
use std::sync::Arc;

use egui::{
    Color32, CornerRadius, FontId, Mesh, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Vec2, pos2,
};
use papercraft_doc::{
    Document, GeometricShape, InkStroke, ListItemKind, PageImage, PagePaintStep, PaperColor,
    PaperTemplate, PenKind, PenSettings, ShapeKind, ShapeLineStyle, StrokeId, StrokeSample,
    TextAlignment, TextFont, TextItem, TextSpan, TextStyleAttr, UiTheme, normalize_text_spans,
    parse_list_line_prefix,
};
use papercraft_engine::ToolKind;
use papercraft_geom::{Affine2, Point};
use papercraft_paint::{
    RibbonMesh, ScalableRibbonMesh, ScalableRibbonVertex, SpineNode, apply_streamline,
    build_stroke_ribbon, evaluate_spine, resample_centripetal_catmull_rom,
};

use crate::icons::{Icon, paint_icon};
use crate::theme::{Tokens, to_color32};
use crate::{PaperCraftApp, SelectedObject};

fn page_affine(app: &PaperCraftApp) -> Affine2 {
    Affine2::new(f64::from(app.view.zoom), app.view.pan[0], app.view.pan[1])
}

pub(crate) fn compute_fit_view(app: &PaperCraftApp, rect: Rect) -> (f32, [f64; 2]) {
    let w = f32::from(app.session.doc.width as u16).max(64.0);
    let h = f32::from(app.session.doc.height as u16).max(64.0);
    let pad = (rect.width().min(rect.height()) * 0.06).clamp(8.0, 40.0);
    let avail_w = (rect.width() - pad * 2.0).max(24.0);
    let avail_h = (rect.height() - pad * 2.0).max(24.0);
    let scale = (avail_w / w).min(avail_h / h).clamp(0.15, 4.0);
    let ox = f64::from(rect.center().x) - f64::from(w) * f64::from(scale) * 0.5;
    let oy = f64::from(rect.center().y) - f64::from(h) * f64::from(scale) * 0.5;
    (scale, [ox, oy])
}

fn fit_page_into_rect(app: &mut PaperCraftApp, rect: Rect) {
    let (scale, pan) = compute_fit_view(app, rect);
    app.view.zoom = scale;
    app.view.pan = pan;
    app.session.zoom = scale;
}

fn cancel_camera_glide(app: &mut PaperCraftApp) {
    app.view.motion.camera_glide = None;
    app.view.motion.fit_glide_requested = false;
}

fn advance_canvas_camera(app: &mut PaperCraftApp, ui: &egui::Ui, avail: Rect, dt: f32) {
    if avail.width() > 32.0 && avail.height() > 32.0 {
        if app.view.fit_requested {
            fit_page_into_rect(app, avail);
            app.view.fit_requested = false;
            cancel_camera_glide(app);
        } else if app.view.motion.fit_glide_requested {
            let (target_zoom, target_pan) = compute_fit_view(app, avail);
            app.view.motion.camera_glide = Some(crate::motion::CameraGlide::new(
                app.view.zoom,
                app.view.pan,
                target_zoom,
                target_pan,
                [f64::from(avail.center().x), f64::from(avail.center().y)],
            ));
            app.view.motion.fit_glide_requested = false;
        }
    }

    if let Some(mut glide) = app.view.motion.camera_glide.take() {
        let (zoom, pan, finished) = glide.step(dt);
        app.view.zoom = zoom;
        app.view.pan = pan;
        app.session.zoom = zoom;
        if !finished {
            app.view.motion.camera_glide = Some(glide);
            ui.ctx().request_repaint();
        }
    }
}

const MAX_BATCH_VERTICES: usize = 60_000;
const MAX_CACHE_TRANSLATE_STEPS: u16 = 128;

#[derive(Clone, Debug, PartialEq, Eq)]
struct PaperCacheKey {
    page_key: (usize, usize),
    template: PaperTemplate,
    width: u32,
    height: u32,
    color_key: (UiTheme, bool, PaperColor),
    zoom_bits: u32,
}

#[derive(Clone, Debug, Default)]
struct PaperShapeCache {
    key: Option<PaperCacheKey>,
    rendered_pan: [f64; 2],
    translate_steps: u16,
    shapes: Vec<Shape>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct CommittedBatchKey {
    page_key: (usize, usize),
    color_key: (UiTheme, bool, PaperColor),
    revision: u64,
    stroke_count: usize,
    last_stroke_id: Option<StrokeId>,
    fg_object_count: usize,
    zoom_bits: u32,
}

#[derive(Clone, Default)]
struct CommittedMeshCache {
    key: Option<CommittedBatchKey>,
    rendered_pan: [f64; 2],
    translate_steps: u16,
    ink_runs: Vec<Vec<Arc<Mesh>>>,
    hl_rect: Option<Rect>,
    hl_clipped: bool,
    hl_texture: Option<egui::TextureHandle>,
    built_page_key: Option<(usize, usize)>,
    built_clip_page: Option<papercraft_geom::Rect>,
    built_has_culled_strokes: bool,
    built_zoom_bucket: Option<f32>,
    built_color_key: Option<(UiTheme, bool, PaperColor)>,
    built_stroke_count: usize,
    built_stroke_refs: Vec<(StrokeId, usize)>,
    built_trailing_ink: bool,
    built_max_fg_non_stroke_z: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct CommittedShapeKey {
    page_key: (usize, usize),
    color_key: (UiTheme, bool, PaperColor),
    shape_digest: u64,
    shape_count: usize,
    zoom_bits: u32,
}

#[derive(Clone, Debug, Default)]
struct CommittedShapeCache {
    key: Option<CommittedShapeKey>,
    shape_ptrs: Vec<usize>,
    built_clip_page: Option<papercraft_geom::Rect>,
    built_has_culled: bool,
    rendered_pan: [f64; 2],
    translate_steps: u16,
    items: Vec<Vec<Shape>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct CommittedTextKey {
    page_key: (usize, usize),
    color_key: (UiTheme, bool, PaperColor),
    text_digest: u64,
    text_count: usize,
    doc_width: u32,
}

#[derive(Clone, Debug)]
struct CachedCommittedTextItem {
    clean: TextItem,
    color: Color32,
    angle: f32,
    rot: egui::emath::Rot2,
    rough_page_rect: Rect,
    mixed_layout: Option<Arc<papercraft_engine::MixedTextLayout>>,
    mixed_galleys: Vec<Arc<egui::Galley>>,
    mixed_galleys_key: Option<(u32, u32)>,
    baked_job: Option<Arc<egui::text::LayoutJob>>,
    galley: Option<Arc<egui::Galley>>,
    prefix_rects: Vec<(usize, ListItemKind, Rect)>,
    emitted_key: Option<(u32, u32, u32, u32, usize)>,
    emitted_galley: Option<Arc<egui::Galley>>,
}

#[derive(Clone, Debug, Default)]
struct CommittedTextCache {
    key: Option<CommittedTextKey>,
    text_ptrs: Vec<usize>,
    baked_zoom: f32,
    baked_ppp_bits: u32,
    last_zoom_bits: u32,
    last_zoom_change_s: f64,
    pending_zoom_rebake: bool,
    items: Vec<CachedCommittedTextItem>,
}

type RibbonSyncKey = (
    (usize, usize),
    u64,
    usize,
    Option<StrokeId>,
    u32,
    (UiTheme, bool, PaperColor),
);

#[derive(Clone, Debug)]
struct SelectionBoundsCache {
    revision: u64,
    doc_ptr: usize,
    page_index: usize,
    selection_sig: u64,
    zoom_bits: u32,
    stroke_bounds_at_origin: Option<Rect>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct LiveRibbonCacheKey {
    preview_generation: u64,
    raw_len: usize,
    preview_len: usize,
    first_pt_bits: Option<[u64; 2]>,
    zoom_bits: u32,
    pan_bits: [u64; 2],
    color_key: (UiTheme, bool, PaperColor),
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct LiveFrozenMeshKey {
    frozen_len: usize,
    first_pt_bits: Option<[u64; 2]>,
    zoom_bits: u32,
    pan_bits: [u64; 2],
    color_key: (UiTheme, bool, PaperColor),
}

#[derive(Clone)]
struct LiveFrozenMeshCache {
    key: LiveFrozenMeshKey,
    mesh: Arc<Mesh>,
    constant_mouse_pressure: bool,
}

#[derive(Clone)]
struct LiveRibbonCache {
    key: LiveRibbonCacheKey,
    frozen: Option<LiveFrozenMeshCache>,
    tail_mesh: Option<Arc<Mesh>>,
    full_mesh: Option<Arc<Mesh>>,
}

/// Cached screen-space geometry for paper ruling, committed ink strokes, shapes, and text.
#[derive(Clone, Default)]
pub(crate) struct CanvasRenderCache {
    paper: PaperShapeCache,
    committed: CommittedMeshCache,
    shapes: CommittedShapeCache,
    texts: CommittedTextCache,
    last_ribbon_sync_key: Option<RibbonSyncKey>,
    paint_steps_key: Option<(usize, usize, u64)>,
    paint_steps: Arc<Vec<PagePaintStep>>,
    live_ribbon: Option<LiveRibbonCache>,
    pub(crate) gpu_scene: crate::gpu_ink::GpuStrokeSceneCache,
    pub(crate) gpu_overlay_hl: Option<Arc<crate::gpu_ink::GpuOverlayHighlighters>>,
    pub(crate) gpu_overlay_ink: Option<Arc<crate::gpu_ink::GpuByteMesh>>,
    selection_bounds: Option<SelectionBoundsCache>,
}

fn append_dot_hex(mesh: &mut Mesh, center: Pos2, r: f32, color: Color32) {
    let base = mesh.vertices.len() as u32;
    mesh.vertices.push(egui::epaint::Vertex {
        pos: center,
        uv: egui::epaint::WHITE_UV,
        color,
    });
    for i in 0..6u32 {
        let angle = (i as f32) * (std::f32::consts::TAU / 6.0);
        mesh.vertices.push(egui::epaint::Vertex {
            pos: pos2(center.x + angle.cos() * r, center.y + angle.sin() * r),
            uv: egui::epaint::WHITE_UV,
            color,
        });
    }
    for i in 0..6u32 {
        let next = (i + 1) % 6;
        mesh.indices
            .extend_from_slice(&[base, base + 1 + i, base + 1 + next]);
    }
}

fn pre_tessellate_shapes(raw_shapes: Vec<Shape>, pixels_per_point: f32) -> Vec<Shape> {
    if raw_shapes.is_empty() {
        return Vec::new();
    }
    let ppp = if pixels_per_point.is_finite() && pixels_per_point > 0.1 {
        pixels_per_point
    } else {
        1.0
    };
    let opts = egui::epaint::TessellationOptions {
        prerasterized_discs: false,
        coarse_tessellation_culling: false,
        round_rects_to_pixels: false,
        round_line_segments_to_pixels: false,
        round_text_to_pixels: false,
        ..Default::default()
    };
    let mut tess = egui::epaint::Tessellator::new(ppp, opts, [1, 1], Vec::new());

    let mut out = Vec::new();
    let mut mesh = Mesh::default();
    let mut scratch = Mesh::default();
    for shape in raw_shapes {
        match shape {
            Shape::Text(_) | Shape::Callback(_) => {
                if !mesh.indices.is_empty() {
                    out.push(Shape::mesh(Arc::new(std::mem::take(&mut mesh))));
                }
                out.push(shape);
            }
            other => {
                scratch.clear();
                tess.tessellate_shape(other, &mut scratch);
                if scratch.indices.is_empty() {
                    continue;
                }
                if !mesh.vertices.is_empty()
                    && mesh.vertices.len().saturating_add(scratch.vertices.len())
                        > MAX_BATCH_VERTICES
                {
                    out.push(Shape::mesh(Arc::new(std::mem::take(&mut mesh))));
                }
                mesh.append_ref(&scratch);
            }
        }
    }
    if !mesh.indices.is_empty() {
        out.push(Shape::mesh(Arc::new(mesh)));
    }
    out
}

fn push_paper_line(shapes: &mut Vec<Shape>, a: Pos2, b: Pos2, stroke: Stroke) {
    shapes.push(Shape::line_segment([a, b], stroke));
}

fn build_dotted_shapes(w: f64, h: f64, line_c: Color32, xf: Affine2) -> Vec<Shape> {
    let step = 24.0;
    let r = (1.25 * app_scale(xf)).clamp(0.7, 2.5);
    let mut out = Vec::new();
    let mut mesh = Mesh::default();
    let mut y = step;
    while y <= h - step {
        let mut x = step;
        while x <= w - step {
            if mesh.vertices.len() + 7 > MAX_BATCH_VERTICES {
                out.push(Shape::mesh(Arc::new(std::mem::take(&mut mesh))));
            }
            let sp = xf.to_screen(Point::new(x, y));
            append_dot_hex(&mut mesh, pos2(sp.x as f32, sp.y as f32), r, line_c);
            x += step;
        }
        y += step;
    }
    if !mesh.indices.is_empty() {
        out.push(Shape::mesh(Arc::new(mesh)));
    }
    out
}

fn build_paper_markings(
    p: &egui::Painter,
    doc: &Document,
    colors: papercraft_doc::ResolvedPaperColors,
    xf: Affine2,
) -> Vec<Shape> {
    let line_c = to_color32(colors.line);
    let margin_c = to_color32(colors.margin);
    let to_s = |px: f64, py: f64| -> Pos2 {
        let sp = xf.to_screen(Point::new(px, py));
        pos2(sp.x as f32, sp.y as f32)
    };
    let w = f64::from(doc.width);
    let h = f64::from(doc.height);
    let lw = (1.0 * app_scale(xf)).clamp(0.6, 2.0);
    let mut shapes = Vec::new();

    match doc.paper_template {
        PaperTemplate::Blank => {}
        PaperTemplate::RuledNarrow | PaperTemplate::RuledWide => {
            let spacing = if doc.paper_template == PaperTemplate::RuledNarrow {
                24.0
            } else {
                34.0
            };
            let mut y = 96.0;
            while y <= h - 48.0 {
                push_paper_line(
                    &mut shapes,
                    to_s(0.0, y),
                    to_s(w, y),
                    Stroke::new(lw, line_c),
                );
                y += spacing;
            }
            push_paper_line(
                &mut shapes,
                to_s(112.0, 0.0),
                to_s(112.0, h),
                Stroke::new(lw * 1.2, margin_c),
            );
        }
        PaperTemplate::Grid => {
            let step = 24.0;
            let mut y = step;
            while y <= h - step {
                push_paper_line(
                    &mut shapes,
                    to_s(0.0, y),
                    to_s(w, y),
                    Stroke::new(lw, line_c),
                );
                y += step;
            }
            let mut x = step;
            while x <= w - step {
                push_paper_line(
                    &mut shapes,
                    to_s(x, 0.0),
                    to_s(x, h),
                    Stroke::new(lw, line_c),
                );
                x += step;
            }
        }
        PaperTemplate::Dotted => return build_dotted_shapes(w, h, line_c, xf),
        PaperTemplate::Cornell => {
            let header_y = 110.0_f64.min(h * 0.25);
            let footer_y = (h - 200.0).max(header_y + 60.0);
            let cue_x = 280.0_f64.min(w / 3.0);
            push_paper_line(
                &mut shapes,
                to_s(0.0, header_y),
                to_s(w, header_y),
                Stroke::new(lw * 1.4, margin_c),
            );
            push_paper_line(
                &mut shapes,
                to_s(0.0, footer_y),
                to_s(w, footer_y),
                Stroke::new(lw * 1.4, margin_c),
            );
            push_paper_line(
                &mut shapes,
                to_s(cue_x, header_y),
                to_s(cue_x, footer_y),
                Stroke::new(lw * 1.4, margin_c),
            );
            let mut y = header_y + 28.0;
            while y <= footer_y - 14.0 {
                push_paper_line(
                    &mut shapes,
                    to_s(cue_x + 12.0, y),
                    to_s(w, y),
                    Stroke::new(lw, line_c),
                );
                y += 28.0;
            }
        }
        PaperTemplate::Isometric
        | PaperTemplate::MusicStaff
        | PaperTemplate::WeeklyPlanner
        | PaperTemplate::MonthlyPlanner
        | PaperTemplate::Checklist => {
            let geom =
                papercraft_doc::paper_template_geometry(doc.width, doc.height, doc.paper_template);
            let scale = app_scale(xf);
            for line in &geom.lines {
                let col = if line.accent { margin_c } else { line_c };
                let sw = (line.stroke_width * scale).clamp(0.55, 3.0);
                push_paper_line(
                    &mut shapes,
                    to_s(f64::from(line.x1), f64::from(line.y1)),
                    to_s(f64::from(line.x2), f64::from(line.y2)),
                    Stroke::new(sw, col),
                );
            }
            for bx in &geom.checkboxes {
                let tl = to_s(f64::from(bx.x), f64::from(bx.y));
                let br = to_s(f64::from(bx.x + bx.size), f64::from(bx.y + bx.size));
                shapes.push(Shape::rect_stroke(
                    Rect::from_min_max(tl, br),
                    CornerRadius::same(2),
                    Stroke::new((1.25 * scale).clamp(0.7, 2.5), margin_c),
                    StrokeKind::Inside,
                ));
            }
            for lbl in &geom.labels {
                let col = if lbl.accent { margin_c } else { line_c };
                let px_size = (lbl.font_size * scale).clamp(4.0, 96.0);
                let galley = p.layout_no_wrap(
                    lbl.text.to_string(),
                    egui::FontId::proportional(px_size),
                    col,
                );
                let origin = to_s(f64::from(lbl.x), f64::from(lbl.y));
                shapes.push(make_unrounded_text_shape(
                    origin,
                    galley,
                    col,
                    0.0,
                    p.pixels_per_point(),
                ));
            }
        }
    }
    pre_tessellate_shapes(shapes, p.pixels_per_point())
}

fn paint_page_sheet_base(p: &egui::Painter, page_rect: Rect, bg: Color32) {
    // Subtle elevation shadow behind the page sheet; disable pixel rounding so zoom stays locked.
    p.add(Shape::Rect(
        egui::epaint::RectShape::filled(
            page_rect.translate(Vec2::new(0.0, 4.0)).expand(2.0),
            CornerRadius::same(4),
            Color32::from_rgba_unmultiplied(20, 28, 45, 28),
        )
        .with_round_to_pixels(false),
    ));
    p.add(Shape::Rect(
        egui::epaint::RectShape::filled(page_rect, CornerRadius::same(2), bg)
            .with_round_to_pixels(false),
    ));
}

fn draw_paper_template(
    app: &mut PaperCraftApp,
    p: &egui::Painter,
    colors: papercraft_doc::ResolvedPaperColors,
    page_rect: Rect,
    xf: Affine2,
) {
    let bg = to_color32(colors.background);
    paint_page_sheet_base(p, page_rect, bg);

    let (auto_contrast, paper_color) = crate::effective_doc_ink_context(app);
    let key = PaperCacheKey {
        page_key: (
            app.session.active_notebook,
            app.session.doc.active_page_index(),
        ),
        template: app.session.doc.paper_template,
        width: app.session.doc.width,
        height: app.session.doc.height,
        color_key: (app.session.prefs.theme, auto_contrast, paper_color),
        zoom_bits: app.view.zoom.to_bits(),
    };
    let cache = &mut app.canvas_cache.paper;
    if cache.key.as_ref() == Some(&key) {
        if cache.rendered_pan != app.view.pan {
            if cache.translate_steps < MAX_CACHE_TRANSLATE_STEPS {
                let dx = (app.view.pan[0] - cache.rendered_pan[0]) as f32;
                let dy = (app.view.pan[1] - cache.rendered_pan[1]) as f32;
                let delta = egui::vec2(dx, dy);
                for s in &mut cache.shapes {
                    s.translate(delta);
                }
                cache.rendered_pan = app.view.pan;
                cache.translate_steps = cache.translate_steps.saturating_add(1);
            } else {
                cache.shapes = build_paper_markings(p, &app.session.doc, colors, xf);
                cache.rendered_pan = app.view.pan;
                cache.translate_steps = 0;
            }
        }
    } else {
        cache.key = Some(key);
        cache.shapes = build_paper_markings(p, &app.session.doc, colors, xf);
        cache.rendered_pan = app.view.pan;
        cache.translate_steps = 0;
    }

    for shape in &cache.shapes {
        p.add(shape.clone());
    }

    p.add(Shape::Rect(
        egui::epaint::RectShape::stroke(
            page_rect,
            CornerRadius::same(2),
            Stroke::new(1.0, Color32::from_rgba_unmultiplied(0, 0, 0, 28)),
            StrokeKind::Outside,
        )
        .with_round_to_pixels(false),
    ));
}

#[inline]
fn app_scale(xf: Affine2) -> f32 {
    xf.scale as f32
}

fn append_ribbon_transformed(batch: &mut Mesh, ribbon: &RibbonMesh, xf: Affine2, is_pencil: bool) {
    let base = batch.vertices.len() as u32;
    batch.vertices.reserve(ribbon.vertices.len());
    batch.indices.reserve(ribbon.indices.len());
    for v in &ribbon.vertices {
        let sp = xf.to_screen(Point::new(f64::from(v.pos[0]), f64::from(v.pos[1])));
        let grain = if is_pencil {
            0.58 + 0.42 * papercraft_paint::graphite_grain_factor(v.pos[0], v.pos[1])
        } else {
            1.0
        };
        let c = Color32::from_rgba_unmultiplied(
            (v.rgba[0].clamp(0.0, 1.0) * 255.0).round() as u8,
            (v.rgba[1].clamp(0.0, 1.0) * 255.0).round() as u8,
            (v.rgba[2].clamp(0.0, 1.0) * 255.0).round() as u8,
            ((v.rgba[3] * grain).clamp(0.0, 1.0) * 255.0).round() as u8,
        );
        batch.vertices.push(egui::epaint::Vertex {
            pos: pos2(sp.x as f32, sp.y as f32),
            uv: egui::epaint::WHITE_UV,
            color: c,
        });
    }
    batch
        .indices
        .extend(ribbon.indices.iter().map(|i| base + *i));
}

fn ribbon_to_egui_mesh(ribbon: &RibbonMesh, xf: Affine2, is_pencil: bool) -> Mesh {
    let mut mesh = Mesh::default();
    append_ribbon_transformed(&mut mesh, ribbon, xf, is_pencil);
    mesh
}

fn scalable_mesh_to_egui_mesh(scalable: &ScalableRibbonMesh, xf: Affine2, feather: f32) -> Mesh {
    let mut mesh = Mesh::default();
    mesh.vertices.reserve(scalable.vertices.len());
    mesh.indices.reserve(scalable.indices.len());
    let feather = if feather.is_finite() {
        feather.max(0.0)
    } else {
        0.0
    };
    for v in &scalable.vertices {
        let px = f64::from(v.pos[0]) + f64::from(v.aa_offset[0] * feather);
        let py = f64::from(v.pos[1]) + f64::from(v.aa_offset[1] * feather);
        if !px.is_finite() || !py.is_finite() {
            mesh.vertices.push(egui::epaint::Vertex {
                pos: Pos2::ZERO,
                uv: egui::epaint::WHITE_UV,
                color: Color32::TRANSPARENT,
            });
            continue;
        }
        let sp = xf.to_screen(Point::new(px, py));
        let c = Color32::from_rgba_unmultiplied(
            (v.rgba[0].clamp(0.0, 1.0) * 255.0).round() as u8,
            (v.rgba[1].clamp(0.0, 1.0) * 255.0).round() as u8,
            (v.rgba[2].clamp(0.0, 1.0) * 255.0).round() as u8,
            (v.rgba[3].clamp(0.0, 1.0) * 255.0).round() as u8,
        );
        mesh.vertices.push(egui::epaint::Vertex {
            pos: pos2(sp.x as f32, sp.y as f32),
            uv: egui::epaint::WHITE_UV,
            color: c,
        });
    }
    mesh.indices.extend_from_slice(&scalable.indices);
    mesh
}

pub(crate) fn build_live_ribbon_mesh(
    pen: &PenSettings,
    samples: &[StrokeSample],
    xf: Affine2,
    feather: f32,
) -> Option<Mesh> {
    if samples.is_empty() {
        return None;
    }
    let nodes = evaluate_spine(pen, samples);
    let ribbon = build_stroke_ribbon(pen, &nodes, feather);
    (!ribbon.indices.is_empty())
        .then(|| ribbon_to_egui_mesh(&ribbon, xf, pen.kind == PenKind::Pencil))
}

fn update_live_ribbon_cache(
    cache: &mut Option<LiveRibbonCache>,
    live: &papercraft_engine::LiveStroke,
    xf: Affine2,
    zoom: f32,
    pan: [f64; 2],
    color_ctx: (UiTheme, bool, PaperColor),
) {
    let (theme, auto_contrast, eff_paper_color) = color_ctx;
    let first_pt_bits = live
        .raw_points
        .first()
        .map(|s| [s.x.to_bits(), s.y.to_bits()]);
    let zoom_bits = zoom.to_bits();
    let pan_bits = [pan[0].to_bits(), pan[1].to_bits()];
    let key = LiveRibbonCacheKey {
        preview_generation: live.preview_generation,
        raw_len: live.raw_points.len(),
        preview_len: live.smoothed_preview.len(),
        first_pt_bits,
        zoom_bits,
        pan_bits,
        color_key: color_ctx,
    };
    if cache.as_ref().is_some_and(|c| c.key == key) {
        return;
    }

    let feather = (0.9 / zoom.max(0.25)).clamp(0.3, 2.5);
    let mut display_pen = live.pen.clone();
    display_pen.color =
        eff_paper_color.resolve_ink_color(theme, auto_contrast, live.pen.color, false);

    let frozen_len = live.frozen_preview_len().min(live.smoothed_preview.len());
    let can_split = !live.straight_line
        && display_pen.kind != PenKind::Pencil
        && display_pen.kind != PenKind::Highlighter
        && display_pen.color.a >= 0.995
        && display_pen.opacity >= 0.995
        && frozen_len >= 16
        && live.smoothed_preview.len() > frozen_len + 4;

    if can_split {
        let frozen_key = LiveFrozenMeshKey {
            frozen_len,
            first_pt_bits,
            zoom_bits,
            pan_bits,
            color_key: color_ctx,
        };
        let existing_frozen = cache
            .take()
            .and_then(|c| c.frozen)
            .filter(|f| f.key == frozen_key);
        let frozen_entry = if let Some(existing) = existing_frozen {
            Some(existing)
        } else {
            let prefix = &live.smoothed_preview[..frozen_len];
            let mut frozen_pen = display_pen.clone();
            frozen_pen.end_taper_px = 0.0;
            let const_p = prefix.iter().all(|s| (s.pressure - 1.0).abs() < 1e-3);
            build_live_ribbon_mesh(&frozen_pen, prefix, xf, feather).map(|mesh| {
                LiveFrozenMeshCache {
                    key: frozen_key,
                    mesh: Arc::new(mesh),
                    constant_mouse_pressure: const_p,
                }
            })
        };

        if let Some(frozen_entry) = frozen_entry {
            let tail_start = frozen_len.saturating_sub(2);
            let tip = live.predicted_tip();
            let mut tail_samples = Vec::with_capacity(
                live.smoothed_preview.len().saturating_sub(tail_start) + usize::from(tip.is_some()),
            );
            tail_samples.extend_from_slice(&live.smoothed_preview[tail_start..]);
            if let Some(tip_sample) = tip {
                tail_samples.push(tip_sample);
            }
            let tail_const_p = tail_samples.iter().all(|s| (s.pressure - 1.0).abs() < 1e-3);
            if tail_const_p == frozen_entry.constant_mouse_pressure {
                let mut tail_pen = display_pen.clone();
                tail_pen.start_taper_px = 0.0;
                let tail_mesh =
                    build_live_ribbon_mesh(&tail_pen, &tail_samples, xf, feather).map(Arc::new);
                *cache = Some(LiveRibbonCache {
                    key,
                    frozen: Some(frozen_entry),
                    tail_mesh,
                    full_mesh: None,
                });
                return;
            }
        }
    }

    let preview = live.preview_samples();
    *cache =
        build_live_ribbon_mesh(&display_pen, &preview, xf, feather).map(|mesh| LiveRibbonCache {
            key,
            frozen: None,
            tail_mesh: None,
            full_mesh: Some(Arc::new(mesh)),
        });
}

fn paint_cached_live_ribbon(p: &egui::Painter, cache: &LiveRibbonCache) {
    if let Some(frozen) = &cache.frozen {
        p.add(Shape::Mesh(Arc::clone(&frozen.mesh)));
    }
    if let Some(tail) = &cache.tail_mesh {
        p.add(Shape::Mesh(Arc::clone(tail)));
    }
    if let Some(full) = &cache.full_mesh {
        p.add(Shape::Mesh(Arc::clone(full)));
    }
}

const MAX_CPU_HL_DIM: f32 = 2048.0;

#[inline]
fn blend_premul_over_color32(dst: Color32, src: Color32) -> Color32 {
    if src.a() == 0 {
        return dst;
    }
    if src.a() == 255 || dst.a() == 0 {
        return src;
    }
    let inv_sa = u16::from(255 - src.a());
    let r = src
        .r()
        .saturating_add(((u16::from(dst.r()) * inv_sa + 127) / 255) as u8);
    let g = src
        .g()
        .saturating_add(((u16::from(dst.g()) * inv_sa + 127) / 255) as u8);
    let b = src
        .b()
        .saturating_add(((u16::from(dst.b()) * inv_sa + 127) / 255) as u8);
    let a = src
        .a()
        .saturating_add(((u16::from(dst.a()) * inv_sa + 127) / 255) as u8);
    Color32::from_rgba_premultiplied(r, g, b, a)
}

fn mesh_screen_bounds(mesh: &Mesh) -> Option<Rect> {
    let mut rect = Rect::NOTHING;
    for v in &mesh.vertices {
        if v.pos.x.is_finite() && v.pos.y.is_finite() {
            rect.extend_with(v.pos);
        }
    }
    rect.is_positive().then_some(rect)
}

fn bounded_texture_dims(rect: Rect, base_ppp: f32) -> ([usize; 2], f32) {
    let ppp = if base_ppp.is_finite() && base_ppp > 0.1 {
        base_ppp.clamp(0.5, 4.0)
    } else {
        1.0
    };
    let w_pts = rect.width().max(1.0);
    let h_pts = rect.height().max(1.0);
    let scale_down = (MAX_CPU_HL_DIM / (w_pts * ppp))
        .min(MAX_CPU_HL_DIM / (h_pts * ppp))
        .min(1.0);
    let eff_ppp = (ppp * scale_down).max(0.1);
    let tex_w = ((w_pts * eff_ppp).ceil() as usize).clamp(1, MAX_CPU_HL_DIM as usize);
    let tex_h = ((h_pts * eff_ppp).ceil() as usize).clamp(1, MAX_CPU_HL_DIM as usize);
    ([tex_w, tex_h], eff_ppp)
}

#[derive(Clone, Copy)]
struct CpuRasterGrid {
    tex_size: [usize; 2],
    origin_pts: Pos2,
    ppp: f32,
}

fn rasterize_mesh_max_premul(
    scratch: &mut [Color32],
    grid: CpuRasterGrid,
    mesh: &Mesh,
) -> Option<[usize; 4]> {
    let [tex_w, tex_h] = grid.tex_size;
    if tex_w == 0 || tex_h == 0 || grid.ppp <= 0.0 || !grid.ppp.is_finite() {
        return None;
    }
    let inv_ppp = 1.0 / grid.ppp;
    let mut dirty_x0 = tex_w;
    let mut dirty_y0 = tex_h;
    let mut dirty_x1 = 0_usize;
    let mut dirty_y1 = 0_usize;

    let (triangles, _) = mesh.indices.as_chunks::<3>();
    for &tri in triangles {
        let (Some(v0), Some(v1), Some(v2)) = (
            mesh.vertices.get(tri[0] as usize),
            mesh.vertices.get(tri[1] as usize),
            mesh.vertices.get(tri[2] as usize),
        ) else {
            continue;
        };
        let (p0, p1, p2) = (v0.pos, v1.pos, v2.pos);
        if !(p0.x.is_finite()
            && p0.y.is_finite()
            && p1.x.is_finite()
            && p1.y.is_finite()
            && p2.x.is_finite()
            && p2.y.is_finite())
        {
            continue;
        }
        let area = (p1.x - p0.x) * (p2.y - p0.y) - (p2.x - p0.x) * (p1.y - p0.y);
        if area.abs() <= 1e-6 {
            continue;
        }
        let inv_area = 1.0 / area;

        let ix0 = (((p0.x.min(p1.x).min(p2.x) - grid.origin_pts.x) * grid.ppp).floor() as isize)
            .max(0) as usize;
        let iy0 = (((p0.y.min(p1.y).min(p2.y) - grid.origin_pts.y) * grid.ppp).floor() as isize)
            .max(0) as usize;
        let ix1 = (((p0.x.max(p1.x).max(p2.x) - grid.origin_pts.x) * grid.ppp).ceil() as isize)
            .min(tex_w as isize - 1);
        let iy1 = (((p0.y.max(p1.y).max(p2.y) - grid.origin_pts.y) * grid.ppp).ceil() as isize)
            .min(tex_h as isize - 1);
        if ix1 < ix0 as isize || iy1 < iy0 as isize {
            continue;
        }
        let (ix1, iy1) = (ix1 as usize, iy1 as usize);
        dirty_x0 = dirty_x0.min(ix0);
        dirty_y0 = dirty_y0.min(iy0);
        dirty_x1 = dirty_x1.max(ix1);
        dirty_y1 = dirty_y1.max(iy1);

        let (c0, c1, c2) = (v0.color, v1.color, v2.color);
        for iy in iy0..=iy1 {
            let py = grid.origin_pts.y + (iy as f32 + 0.5) * inv_ppp;
            let row = iy * tex_w;
            for ix in ix0..=ix1 {
                let px = grid.origin_pts.x + (ix as f32 + 0.5) * inv_ppp;
                let w0 = ((p1.x - px) * (p2.y - py) - (p2.x - px) * (p1.y - py)) * inv_area;
                let w1 = ((p2.x - px) * (p0.y - py) - (p0.x - px) * (p2.y - py)) * inv_area;
                let w2 = 1.0 - w0 - w1;
                if w0 >= -1e-4 && w1 >= -1e-4 && w2 >= -1e-4 {
                    let (w0c, w1c, w2c) = (w0.max(0.0), w1.max(0.0), w2.max(0.0));
                    let sum = (w0c + w1c + w2c).max(1e-6);
                    let (a0, a1, a2) = (w0c / sum, w1c / sum, w2c / sum);
                    let r =
                        (a0 * f32::from(c0.r()) + a1 * f32::from(c1.r()) + a2 * f32::from(c2.r()))
                            .round()
                            .clamp(0.0, 255.0) as u8;
                    let g =
                        (a0 * f32::from(c0.g()) + a1 * f32::from(c1.g()) + a2 * f32::from(c2.g()))
                            .round()
                            .clamp(0.0, 255.0) as u8;
                    let b =
                        (a0 * f32::from(c0.b()) + a1 * f32::from(c1.b()) + a2 * f32::from(c2.b()))
                            .round()
                            .clamp(0.0, 255.0) as u8;
                    let a =
                        (a0 * f32::from(c0.a()) + a1 * f32::from(c1.a()) + a2 * f32::from(c2.a()))
                            .round()
                            .clamp(0.0, 255.0) as u8;
                    let cell = &mut scratch[row + ix];
                    *cell = Color32::from_rgba_premultiplied(
                        cell.r().max(r),
                        cell.g().max(g),
                        cell.b().max(b),
                        cell.a().max(a),
                    );
                }
            }
        }
    }

    (dirty_x0 <= dirty_x1 && dirty_y0 <= dirty_y1)
        .then_some([dirty_x0, dirty_y0, dirty_x1, dirty_y1])
}

fn paint_textured_quad(p: &egui::Painter, rect: Rect, tex_id: egui::TextureId) {
    let mut quad = Mesh::with_texture(tex_id);
    quad.add_rect_with_uv(
        rect,
        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
        Color32::WHITE,
    );
    p.add(Shape::mesh(quad));
}

fn paint_isolated_mesh_via_texture(p: &egui::Painter, tex_id: egui::Id, mesh: &Mesh) {
    let Some(raw_bounds) = mesh_screen_bounds(mesh) else {
        return;
    };
    let bounds = raw_bounds.expand(1.5).intersect(p.clip_rect());
    if !bounds.is_positive() {
        return;
    }
    let (tex_size, eff_ppp) = bounded_texture_dims(bounds, p.pixels_per_point());
    let mut pixels = vec![Color32::TRANSPARENT; tex_size[0] * tex_size[1]];
    let grid = CpuRasterGrid {
        tex_size,
        origin_pts: bounds.min,
        ppp: eff_ppp,
    };
    if rasterize_mesh_max_premul(&mut pixels, grid, mesh).is_none() {
        return;
    }
    let image = egui::ColorImage::new(tex_size, pixels);
    let ctx = p.ctx();
    let existing = ctx.data_mut(|d| d.get_temp::<egui::TextureHandle>(tex_id));
    let handle = match existing {
        Some(mut tex) => {
            tex.set(image, egui::TextureOptions::LINEAR);
            tex
        }
        None => {
            let tex = ctx.load_texture(
                "papercraft_live_hl_tex",
                image,
                egui::TextureOptions::LINEAR,
            );
            ctx.data_mut(|d| d.insert_temp(tex_id, tex.clone()));
            tex
        }
    };
    paint_textured_quad(p, bounds, handle.id());
}

pub(crate) fn paint_live_ribbon(
    p: &egui::Painter,
    pen: &PenSettings,
    samples: &[StrokeSample],
    xf: Affine2,
    feather: f32,
) {
    if let Some(mesh) = build_live_ribbon_mesh(pen, samples, xf, feather) {
        if pen.kind == PenKind::Highlighter {
            paint_isolated_mesh_via_texture(p, egui::Id::unique("papercraft_live_hl_tex"), &mesh);
        } else {
            p.add(Shape::mesh(mesh));
        }
    }
}

fn sync_page_ribbon_cache(
    app: &mut PaperCraftApp,
    page_key: (usize, usize),
    zoom_bucket: f32,
    feather: f32,
    color_key: (UiTheme, bool, PaperColor),
) {
    let sync_key = (
        page_key,
        app.session.revision,
        app.session.doc.strokes.len(),
        app.session.doc.strokes.last().map(|s| s.id),
        zoom_bucket.to_bits(),
        color_key,
    );
    let cache_populated = !app.mesh_cache.is_empty() || app.session.doc.strokes.is_empty();
    if cache_populated && app.canvas_cache.last_ribbon_sync_key == Some(sync_key) {
        return;
    }

    let (theme, auto_contrast, paper_color) = color_key;
    for stroke in &app.session.doc.strokes {
        // Undo can restore the ID allocator, so a new branch may reuse an old stroke ID.
        let needs_rebuild = match app.mesh_cache.get(&stroke.id) {
            Some((cached_stroke, cached_bucket, _)) => {
                !Arc::ptr_eq(cached_stroke, stroke) || (*cached_bucket - zoom_bucket).abs() > 0.05
            }
            None => true,
        };
        if needs_rebuild {
            let mut render_pen = stroke.pen.clone();
            render_pen.color = paper_color.resolve_ink_color(
                theme,
                auto_contrast,
                stroke.pen.color,
                matches!(stroke.pen.kind, papercraft_doc::PenKind::Highlighter),
            );
            let nodes = evaluate_spine(&render_pen, &stroke.smoothed_points);
            let mut ribbon = build_stroke_ribbon(&render_pen, &nodes, feather);
            if render_pen.kind == PenKind::Pencil {
                for v in &mut ribbon.vertices {
                    let grain =
                        0.58 + 0.42 * papercraft_paint::graphite_grain_factor(v.pos[0], v.pos[1]);
                    v.rgba[3] *= grain;
                }
            }
            app.mesh_cache
                .insert(stroke.id, (Arc::clone(stroke), zoom_bucket, ribbon));
        }
    }

    if app.mesh_cache.len() > app.session.doc.strokes.len().saturating_add(32) {
        let active_ids: std::collections::HashSet<_> =
            app.session.doc.strokes.iter().map(|s| s.id).collect();
        app.mesh_cache.retain(|id, _| active_ids.contains(id));
    }
    app.canvas_cache.last_ribbon_sync_key = Some(sync_key);
}

fn valid_stroke_page_bounds(stroke: &InkStroke) -> Option<papercraft_geom::Rect> {
    let b = stroke.bounds;
    if !b.is_empty() && b.x.is_finite() && b.y.is_finite() && b.w.is_finite() && b.h.is_finite() {
        Some(b)
    } else {
        None
    }
}

fn page_rect_for_screen_rect(rect: Rect, xf: Affine2) -> Option<papercraft_geom::Rect> {
    if !rect.is_positive()
        || !xf.scale.is_finite()
        || xf.scale <= 1e-6
        || !rect.left().is_finite()
        || !rect.top().is_finite()
        || !rect.right().is_finite()
        || !rect.bottom().is_finite()
    {
        return None;
    }
    let tl = xf.to_page(Point::new(f64::from(rect.left()), f64::from(rect.top())));
    let br = xf.to_page(Point::new(
        f64::from(rect.right()),
        f64::from(rect.bottom()),
    ));
    Some(papercraft_geom::Rect::new(
        tl.x.min(br.x),
        tl.y.min(br.y),
        (br.x - tl.x).abs(),
        (br.y - tl.y).abs(),
    ))
}

fn rect_contains_rect(outer: papercraft_geom::Rect, inner: papercraft_geom::Rect) -> bool {
    inner.x >= outer.x
        && inner.y >= outer.y
        && inner.right() <= outer.right()
        && inner.bottom() <= outer.bottom()
}

fn build_stroke_ribbon_cached(
    stroke: &InkStroke,
    feather: f32,
    color_key: (UiTheme, bool, PaperColor),
) -> RibbonMesh {
    let (theme, auto_contrast, paper_color) = color_key;
    let mut render_pen = stroke.pen.clone();
    render_pen.color = paper_color.resolve_ink_color(
        theme,
        auto_contrast,
        stroke.pen.color,
        matches!(stroke.pen.kind, papercraft_doc::PenKind::Highlighter),
    );
    let nodes = evaluate_spine(&render_pen, &stroke.smoothed_points);
    let mut ribbon = build_stroke_ribbon(&render_pen, &nodes, feather);
    if render_pen.kind == PenKind::Pencil {
        for v in &mut ribbon.vertices {
            let grain = 0.58 + 0.42 * papercraft_paint::graphite_grain_factor(v.pos[0], v.pos[1]);
            v.rgba[3] *= grain;
        }
    }
    ribbon
}

struct CommittedBuildOutput {
    ink_runs: Vec<Vec<Arc<Mesh>>>,
    hl_rect: Option<Rect>,
    hl_clipped: bool,
    hl_image: Option<egui::ColorImage>,
    culled_any: bool,
    trailing_ink: bool,
}

struct CommittedViewport {
    avail_rect: Rect,
    clip_page: Option<papercraft_geom::Rect>,
}

fn max_fg_non_stroke_z(doc: &Document) -> u64 {
    doc.shapes
        .iter()
        .filter(|s| !s.is_highlighter)
        .map(|s| s.z_order)
        .chain(doc.texts.iter().map(|t| t.z_order))
        .max()
        .unwrap_or(0)
}

fn build_committed_batches_and_hl(
    app: &PaperCraftApp,
    xf: Affine2,
    viewport: CommittedViewport,
    ppp: f32,
    color_key: (UiTheme, bool, PaperColor),
    feather: f32,
    paint_steps: &[papercraft_doc::PagePaintStep],
) -> CommittedBuildOutput {
    let CommittedViewport {
        avail_rect,
        clip_page,
    } = viewport;
    let mut ink_runs = Vec::new();
    let mut hl_meshes = Vec::new();
    let mut hl_raw_union = Rect::NOTHING;
    let mut culled_any = false;
    let trailing_ink = matches!(
        paint_steps.last(),
        Some(papercraft_doc::PagePaintStep::InkRun(_))
    );

    for step in paint_steps {
        match step {
            papercraft_doc::PagePaintStep::Highlighters(indices) => {
                for &idx in indices {
                    let Some(stroke) = app.session.doc.strokes.get(idx) else {
                        continue;
                    };
                    if let Some(clip) = clip_page
                        && let Some(bounds) = valid_stroke_page_bounds(stroke)
                        && !bounds.intersects(clip)
                    {
                        culled_any = true;
                        continue;
                    }
                    let Some((_, _, ribbon)) = app.mesh_cache.get(&stroke.id) else {
                        continue;
                    };
                    if ribbon.indices.is_empty() {
                        continue;
                    }
                    let m = ribbon_to_egui_mesh(ribbon, xf, false);
                    if let Some(b) = mesh_screen_bounds(&m) {
                        hl_raw_union = hl_raw_union.union(b);
                        hl_meshes.push(m);
                    }
                }
            }
            papercraft_doc::PagePaintStep::InkRun(indices) => {
                let mut run_batches = Vec::new();
                let mut current = Mesh::default();
                for &idx in indices {
                    let Some(stroke) = app.session.doc.strokes.get(idx) else {
                        continue;
                    };
                    if let Some(clip) = clip_page
                        && let Some(bounds) = valid_stroke_page_bounds(stroke)
                        && !bounds.intersects(clip)
                    {
                        culled_any = true;
                        continue;
                    }
                    let Some((_, _, ribbon)) = app.mesh_cache.get(&stroke.id) else {
                        continue;
                    };
                    if ribbon.indices.is_empty() {
                        continue;
                    }
                    if !current.vertices.is_empty()
                        && current.vertices.len().saturating_add(ribbon.vertices.len())
                            > MAX_BATCH_VERTICES
                    {
                        run_batches.push(Arc::new(std::mem::take(&mut current)));
                    }
                    append_ribbon_transformed(&mut current, ribbon, xf, false);
                }
                if !current.indices.is_empty() {
                    run_batches.push(Arc::new(current));
                }
                ink_runs.push(run_batches);
            }
            papercraft_doc::PagePaintStep::HighlighterShape(idx) => {
                let Some(item) = app.session.doc.shapes.get(*idx) else {
                    continue;
                };
                if let Some(clip) = clip_page
                    && !shape_broadphase_page_rect(item).intersects(clip)
                {
                    culled_any = true;
                    continue;
                }
                let shape = item.as_ref().sanitized();
                let (theme, auto_contrast, eff_paper) = color_key;
                let stroke_color = if shape.color.a > 0.0 {
                    eff_paper.resolve_ink_color(theme, auto_contrast, shape.color, true)
                } else {
                    papercraft_color::Color::TRANSPARENT
                };
                let fill_color = shape
                    .fill_color
                    .filter(|fc| fc.a > 0.0)
                    .map(|fc| eff_paper.resolve_ink_color(theme, auto_contrast, fc, true));
                let scalable = build_shape_scalable_mesh(&shape, stroke_color, fill_color);
                if scalable.indices.is_empty() {
                    continue;
                }
                let m = scalable_mesh_to_egui_mesh(&scalable, xf, feather);
                if let Some(b) = mesh_screen_bounds(&m) {
                    hl_raw_union = hl_raw_union.union(b);
                    hl_meshes.push(m);
                }
            }
            papercraft_doc::PagePaintStep::Images(_)
            | papercraft_doc::PagePaintStep::Shape(_)
            | papercraft_doc::PagePaintStep::Text(_) => {}
        }
    }

    let (hl_rect, hl_clipped, hl_image) =
        build_committed_highlighter_image(&hl_meshes, hl_raw_union, avail_rect, ppp);
    CommittedBuildOutput {
        ink_runs,
        hl_rect,
        hl_clipped,
        hl_image,
        culled_any,
        trailing_ink,
    }
}

fn build_committed_highlighter_image(
    hl_meshes: &[Mesh],
    raw_union: Rect,
    avail_rect: Rect,
    ppp: f32,
) -> (Option<Rect>, bool, Option<egui::ColorImage>) {
    if hl_meshes.is_empty() || !raw_union.is_positive() {
        return (None, false, None);
    }
    let expanded_raw = raw_union.expand(1.5);
    let target_rect = expanded_raw.intersect(avail_rect.expand(64.0));
    if !target_rect.is_positive() {
        return (None, false, None);
    }
    let hl_clipped = expanded_raw.min.x < target_rect.min.x
        || expanded_raw.min.y < target_rect.min.y
        || expanded_raw.max.x > target_rect.max.x
        || expanded_raw.max.y > target_rect.max.y;

    let (tex_size, eff_ppp) = bounded_texture_dims(target_rect, ppp);
    let len = tex_size[0] * tex_size[1];
    let mut dest_pixels = vec![Color32::TRANSPARENT; len];
    let mut scratch = vec![Color32::TRANSPARENT; len];
    let grid = CpuRasterGrid {
        tex_size,
        origin_pts: target_rect.min,
        ppp: eff_ppp,
    };

    for mesh in hl_meshes {
        let Some([dx0, dy0, dx1, dy1]) = rasterize_mesh_max_premul(&mut scratch, grid, mesh) else {
            continue;
        };
        for iy in dy0..=dy1 {
            let row = iy * tex_size[0];
            for ix in dx0..=dx1 {
                let idx = row + ix;
                let src = scratch[idx];
                if src.a() > 0 {
                    dest_pixels[idx] = blend_premul_over_color32(dest_pixels[idx], src);
                    scratch[idx] = Color32::TRANSPARENT;
                }
            }
        }
    }

    (
        Some(target_rect),
        hl_clipped,
        Some(egui::ColorImage::new(tex_size, dest_pixels)),
    )
}

#[allow(clippy::too_many_arguments)]
fn try_append_last_committed_stroke(
    app: &mut PaperCraftApp,
    xf: Affine2,
    page_key: (usize, usize),
    color_key: (UiTheme, bool, PaperColor),
    zoom_bucket: f32,
    feather: f32,
    batch_key: &CommittedBatchKey,
    visible_page: Option<papercraft_geom::Rect>,
) -> bool {
    let strokes = &app.session.doc.strokes;
    let n = strokes.len();
    if n == 0 {
        return false;
    }
    let Some(last_stroke) = strokes.last() else {
        return false;
    };
    if last_stroke.pen.kind == PenKind::Highlighter {
        return false;
    }
    let cache = &app.canvas_cache.committed;
    let viewport_ok = match (cache.built_clip_page, visible_page) {
        (Some(built), Some(vis)) => {
            !cache.built_has_culled_strokes || rect_contains_rect(built, vis)
        }
        _ => true,
    };
    let cur_max_fg_z = max_fg_non_stroke_z(&app.session.doc);
    let can_append = cache.key.is_some()
        && cache.built_page_key == Some(page_key)
        && cache.built_color_key == Some(color_key)
        && cache.built_zoom_bucket == Some(zoom_bucket)
        && cache.rendered_pan == app.view.pan
        && cache.built_max_fg_non_stroke_z == cur_max_fg_z
        && ((last_stroke.z_order > 0 && last_stroke.z_order >= cur_max_fg_z)
            || (app.session.doc.shapes.iter().all(|s| s.is_highlighter)
                && app.session.doc.texts.is_empty()))
        && viewport_ok
        && n == cache.built_stroke_count.saturating_add(1)
        && cache.built_stroke_refs.len() == cache.built_stroke_count
        && strokes[..cache.built_stroke_count]
            .iter()
            .zip(&cache.built_stroke_refs)
            .all(|(s, &(id, ptr))| s.id == id && (Arc::as_ptr(s) as usize) == ptr);
    if !can_append {
        return false;
    }

    let last_id = last_stroke.id;
    let last_ptr = Arc::as_ptr(last_stroke) as usize;
    let ribbon_empty_or_culled = if let Some(clip) = app.canvas_cache.committed.built_clip_page
        && let Some(bounds) = valid_stroke_page_bounds(last_stroke)
        && !bounds.intersects(clip)
    {
        app.canvas_cache.committed.built_has_culled_strokes = true;
        true
    } else {
        false
    };
    if !app.canvas_cache.committed.built_trailing_ink {
        app.canvas_cache.committed.ink_runs.push(Vec::new());
        app.canvas_cache.committed.built_trailing_ink = true;
    }
    if !ribbon_empty_or_culled {
        let needs_build = match app.mesh_cache.get(&last_id) {
            Some((cached, bucket, _)) => {
                !Arc::ptr_eq(cached, last_stroke) || (*bucket - zoom_bucket).abs() > 0.05
            }
            None => true,
        };
        if needs_build {
            let ribbon = build_stroke_ribbon_cached(last_stroke, feather, color_key);
            app.mesh_cache
                .insert(last_id, (Arc::clone(last_stroke), zoom_bucket, ribbon));
        }
        if let Some((_, _, ribbon)) = app.mesh_cache.get(&last_id)
            && !ribbon.indices.is_empty()
            && let Some(batches) = app.canvas_cache.committed.ink_runs.last_mut()
        {
            let append_existing = batches.last().is_some_and(|b| {
                b.vertices.len().saturating_add(ribbon.vertices.len()) <= MAX_BATCH_VERTICES
            });
            if append_existing && let Some(last_batch) = batches.last_mut() {
                append_ribbon_transformed(Arc::make_mut(last_batch), ribbon, xf, false);
            } else {
                let mut next = Mesh::default();
                append_ribbon_transformed(&mut next, ribbon, xf, false);
                if !next.indices.is_empty() {
                    batches.push(Arc::new(next));
                }
            }
        }
    }
    let cache = &mut app.canvas_cache.committed;
    cache.key = Some(batch_key.clone());
    cache.built_stroke_count = n;
    cache.built_stroke_refs.push((last_id, last_ptr));
    true
}

fn emit_cpu_highlighters(p: &egui::Painter, cache: &CommittedMeshCache) {
    if let (Some(hl_rect), Some(tex)) = (cache.hl_rect, cache.hl_texture.as_ref()) {
        paint_textured_quad(p, hl_rect, tex.id());
    }
}

fn emit_cpu_ink_run(p: &egui::Painter, cache: &CommittedMeshCache, run_idx: usize) {
    if let Some(batches) = cache.ink_runs.get(run_idx) {
        for batch in batches {
            p.add(Shape::mesh(Arc::clone(batch)));
        }
    }
}

fn sync_page_stroke_cache_context(
    app: &mut PaperCraftApp,
) -> ((usize, usize), (UiTheme, bool, PaperColor)) {
    let page_key = (
        app.session.active_notebook,
        app.session.doc.active_page_index(),
    );
    let (auto_contrast, paper_color) = crate::effective_doc_ink_context(app);
    let color_key = (app.session.prefs.theme, auto_contrast, paper_color);
    if app.view.cached_page_key != page_key || app.view.cached_color_key != Some(color_key) {
        if app.view.cached_page_key != page_key {
            app.view.clear_selection();
            app.view.text_style_open = false;
            app.view.text_link_editor_open = false;
            app.view.text_link_draft = None;
            app.view.text_link_input.clear();
        }
        app.mesh_cache.clear();
        app.canvas_cache.committed.key = None;
        app.canvas_cache.last_ribbon_sync_key = None;
        app.canvas_cache.gpu_scene.clear();
        app.canvas_cache.selection_bounds = None;
        app.view.cached_page_key = page_key;
        app.view.cached_color_key = Some(color_key);
    }
    (page_key, color_key)
}

fn prepare_cpu_stroke_scene(
    app: &mut PaperCraftApp,
    p: &egui::Painter,
    avail_rect: Rect,
    xf: Affine2,
    page_key: (usize, usize),
    color_key: (UiTheme, bool, PaperColor),
    paint_steps: &[papercraft_doc::PagePaintStep],
) {
    let visible_page = page_rect_for_screen_rect(avail_rect, xf);
    let fg_object_count = app
        .session
        .doc
        .shapes
        .len()
        .saturating_add(app.session.doc.texts.len());
    let batch_key = CommittedBatchKey {
        page_key,
        color_key,
        revision: app.session.revision,
        stroke_count: app.session.doc.strokes.len(),
        last_stroke_id: app.session.doc.strokes.last().map(|s| s.id),
        fg_object_count,
        zoom_bits: app.view.zoom.to_bits(),
    };
    let page_cache_ready = !app.mesh_cache.is_empty() || app.session.doc.strokes.is_empty();
    let cache_matches =
        page_cache_ready && app.canvas_cache.committed.key.as_ref() == Some(&batch_key);

    if cache_matches {
        let cache = &mut app.canvas_cache.committed;
        let viewport_ok = match (cache.built_clip_page, visible_page) {
            (Some(built), Some(vis)) => {
                !cache.built_has_culled_strokes || rect_contains_rect(built, vis)
            }
            _ => true,
        };
        if viewport_ok && cache.rendered_pan == app.view.pan {
            return;
        }
        let hl_pan_ok = !cache.hl_clipped || cache.rendered_pan == app.view.pan;
        if viewport_ok && hl_pan_ok && cache.translate_steps < MAX_CACHE_TRANSLATE_STEPS {
            let dx = (app.view.pan[0] - cache.rendered_pan[0]) as f32;
            let dy = (app.view.pan[1] - cache.rendered_pan[1]) as f32;
            let delta = egui::vec2(dx, dy);
            for run in &mut cache.ink_runs {
                for batch in run {
                    Arc::make_mut(batch).translate(delta);
                }
            }
            if let Some(hl_rect) = &mut cache.hl_rect {
                *hl_rect = hl_rect.translate(delta);
            }
            cache.rendered_pan = app.view.pan;
            cache.translate_steps = cache.translate_steps.saturating_add(1);
            return;
        }
    }

    let feather = (0.9 / app.view.zoom.max(0.25)).clamp(0.3, 2.5);
    let zoom_bucket = (feather * 4.0).round() / 4.0;
    if page_cache_ready
        && try_append_last_committed_stroke(
            app,
            xf,
            page_key,
            color_key,
            zoom_bucket,
            feather,
            &batch_key,
            visible_page,
        )
    {
        return;
    }

    let clip_page = visible_page.map(|v| {
        let margin = v.w.max(v.h).max(1.0) * 0.5;
        v.inflated(margin)
    });
    sync_page_ribbon_cache(app, page_key, zoom_bucket, feather, color_key);
    let built = build_committed_batches_and_hl(
        app,
        xf,
        CommittedViewport {
            avail_rect,
            clip_page,
        },
        p.pixels_per_point(),
        color_key,
        feather,
        paint_steps,
    );
    let stroke_refs: Vec<(StrokeId, usize)> = app
        .session
        .doc
        .strokes
        .iter()
        .map(|s| (s.id, Arc::as_ptr(s) as usize))
        .collect();
    let max_fg_z = max_fg_non_stroke_z(&app.session.doc);
    let cache = &mut app.canvas_cache.committed;
    cache.key = Some(batch_key);
    cache.rendered_pan = app.view.pan;
    cache.translate_steps = 0;
    cache.ink_runs = built.ink_runs;
    cache.hl_rect = built.hl_rect;
    cache.hl_clipped = built.hl_clipped;
    match built.hl_image {
        Some(image) => match &mut cache.hl_texture {
            Some(tex) => tex.set(image, egui::TextureOptions::LINEAR),
            None => {
                cache.hl_texture = Some(p.ctx().load_texture(
                    "papercraft_cpu_hl_layer",
                    image,
                    egui::TextureOptions::LINEAR,
                ));
            }
        },
        None => {
            cache.hl_texture = None;
        }
    }
    cache.built_page_key = Some(page_key);
    cache.built_clip_page = clip_page;
    cache.built_has_culled_strokes = built.culled_any;
    cache.built_zoom_bucket = Some(zoom_bucket);
    cache.built_color_key = Some(color_key);
    cache.built_stroke_count = stroke_refs.len();
    cache.built_stroke_refs = stroke_refs;
    cache.built_trailing_ink = built.trailing_ink;
    cache.built_max_fg_non_stroke_z = max_fg_z;
}

#[allow(dead_code)]
fn paint_committed_strokes(
    app: &mut PaperCraftApp,
    p: &egui::Painter,
    avail_rect: Rect,
    xf: Affine2,
) {
    let (page_key, color_key) = sync_page_stroke_cache_context(app);
    if app.wgpu_enabled {
        crate::gpu_ink::paint_committed_strokes_gpu(app, p, avail_rect, xf, page_key, color_key);
        return;
    }
    let steps = app.session.doc.page_paint_steps();
    prepare_cpu_stroke_scene(app, p, avail_rect, xf, page_key, color_key, &steps);
    emit_cpu_highlighters(p, &app.canvas_cache.committed);
    for run_idx in 0..app.canvas_cache.committed.ink_runs.len() {
        emit_cpu_ink_run(p, &app.canvas_cache.committed, run_idx);
    }
}

fn apply_zoom_around_anchor(
    app: &mut PaperCraftApp,
    xf: &mut Affine2,
    anchor_pt: Point,
    factor: f64,
) {
    let page_pt = xf.to_page(anchor_pt);
    xf.zoom_around(anchor_pt, factor, 0.15, 6.0);
    let zoom = xf.scale as f32;
    let snapped_scale = f64::from(zoom);
    let offset_x = anchor_pt.x - page_pt.x * snapped_scale;
    let offset_y = anchor_pt.y - page_pt.y * snapped_scale;
    *xf = Affine2::new(snapped_scale, offset_x, offset_y);
    app.view.zoom = zoom;
    app.view.pan = [offset_x, offset_y];
    app.session.zoom = zoom;
}

const FINGER_PAN_DEADZONE_PX: f32 = 13.0;
const MULTI_TOUCH_TAP_MAX_DURATION_S: f64 = 0.38;
const THREE_FINGER_TAP_MAX_DURATION_S: f64 = 0.40;
const MULTI_TOUCH_TAP_MAX_STAGGER_S: f64 = 0.20;
const THREE_FINGER_TAP_MAX_STAGGER_S: f64 = 0.23;
const MULTI_TOUCH_TAP_MAX_MOVE_PX: f32 = 22.0;
const MULTI_TOUCH_TAP_MAX_CENTROID_SHIFT_PX: f32 = 16.0;
const THREE_FINGER_TAP_MAX_CENTROID_SHIFT_PX: f32 = 19.0;
const MULTI_TOUCH_TAP_MAX_SPREAD_CHANGE_PX: f32 = 14.0;
const THREE_FINGER_TAP_MAX_SPREAD_CHANGE_PX: f32 = 18.0;
const MULTI_TOUCH_PAN_DEADZONE_PX: f32 = 18.0;
const THREE_FINGER_PAN_DEADZONE_PX: f32 = 21.0;
const MULTI_TOUCH_PINCH_DEADZONE_PX: f32 = 12.0;
const THREE_FINGER_PINCH_DEADZONE_PX: f32 = 20.0;
const NEWBORN_TOUCH_CANCEL_WINDOW_S: f64 = 0.23;
const NEWBORN_TOUCH_CANCEL_MOVE_PX: f32 = 22.0;
const MAX_TAP_TRACKED_TOUCHES: usize = 16;

fn tap_slop_scale(ctx: &egui::Context) -> f32 {
    let z = ctx.zoom_factor();
    if z.is_finite() && z > 0.0 {
        (1.0 / z).clamp(0.5, 2.0)
    } else {
        1.0
    }
}

/// High-level canvas history action recognized from a quick multi-finger tap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CanvasTapAction {
    Undo,
    Redo,
}

#[derive(Clone, Debug, PartialEq)]
struct TrackedTapTouch {
    id: egui::TouchId,
    start_pos: Pos2,
    current_pos: Pos2,
    active: bool,
    max_move_sq: f32,
}

/// Stateful recognizer for quick simultaneous multi-finger canvas taps (two-finger undo,
/// three-finger redo) across staggered touchdown and lift frames.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct CanvasTapGestureState {
    cluster_device: Option<egui::TouchDeviceId>,
    touches: Vec<TrackedTapTouch>,
    off_canvas_touches: Vec<egui::TouchId>,
    peak_simultaneous: usize,
    cluster_start_s: Option<f64>,
    last_touch_start_s: Option<f64>,
    disqualified: bool,
    newborn_text_opened_by_touch: bool,
}

impl CanvasTapGestureState {
    pub(crate) fn reset_all(&mut self) {
        self.reset_cluster();
    }

    pub(crate) fn note_touch_opened_inline_text(&mut self) {
        self.newborn_text_opened_by_touch = true;
    }

    pub(crate) fn disqualify_current_cluster(&mut self) {
        self.disqualified = true;
    }

    fn reset_cluster(&mut self) {
        self.cluster_device = None;
        self.touches.clear();
        self.off_canvas_touches.clear();
        self.peak_simultaneous = 0;
        self.cluster_start_s = None;
        self.last_touch_start_s = None;
        self.disqualified = false;
        self.newborn_text_opened_by_touch = false;
    }

    fn is_idle(&self) -> bool {
        self.active_canvas_touch_count() == 0 && self.off_canvas_touches.is_empty()
    }

    fn active_canvas_touch_count(&self) -> usize {
        self.touches.iter().filter(|t| t.active).count()
    }

    fn first_recorded_pos(&self) -> Option<Pos2> {
        self.touches.first().map(|t| t.current_pos)
    }

    fn cluster_centroid_and_spread_deltas_px(&self) -> Option<(f32, f32)> {
        let count = self.touches.len();
        if count < 2 {
            return None;
        }
        let n = count as f32;
        let mut sum_start = Vec2::ZERO;
        let mut sum_end = Vec2::ZERO;
        let mut sum_disp = Vec2::ZERO;
        for t in &self.touches {
            if !t.start_pos.x.is_finite()
                || !t.start_pos.y.is_finite()
                || !t.current_pos.x.is_finite()
                || !t.current_pos.y.is_finite()
            {
                return None;
            }
            sum_start += t.start_pos.to_vec2();
            sum_end += t.current_pos.to_vec2();
            sum_disp += t.current_pos - t.start_pos;
        }
        let mean_disp = sum_disp / n;
        let centroid_shift_sq = mean_disp.length_sq();
        let start_centroid = (sum_start / n).to_pos2();
        let end_centroid = (sum_end / n).to_pos2();
        let start_spread = self
            .touches
            .iter()
            .map(|t| t.start_pos.distance(start_centroid))
            .sum::<f32>()
            / n;
        let end_spread = self
            .touches
            .iter()
            .map(|t| t.current_pos.distance(end_centroid))
            .sum::<f32>()
            / n;
        let spread_delta = (end_spread - start_spread).abs();
        (centroid_shift_sq.is_finite() && spread_delta.is_finite())
            .then_some((centroid_shift_sq, spread_delta))
    }

    fn avg_active_spread_px(&self) -> Option<f32> {
        let mut count = 0usize;
        let mut sum = Vec2::ZERO;
        for t in self.touches.iter().filter(|t| t.active) {
            if !t.current_pos.x.is_finite() || !t.current_pos.y.is_finite() {
                return None;
            }
            sum += t.current_pos.to_vec2();
            count += 1;
        }
        if count < 2 {
            return None;
        }
        let n = count as f32;
        let centroid = (sum / n).to_pos2();
        let spread = self
            .touches
            .iter()
            .filter(|t| t.active)
            .map(|t| t.current_pos.distance(centroid))
            .sum::<f32>()
            / n;
        spread.is_finite().then_some(spread)
    }

    fn avg_active_initial_spread_px(&self) -> Option<f32> {
        let mut count = 0usize;
        let mut sum = Vec2::ZERO;
        for t in self.touches.iter().filter(|t| t.active) {
            if !t.start_pos.x.is_finite() || !t.start_pos.y.is_finite() {
                return None;
            }
            sum += t.start_pos.to_vec2();
            count += 1;
        }
        if count < 2 {
            return None;
        }
        let n = count as f32;
        let centroid = (sum / n).to_pos2();
        let spread = self
            .touches
            .iter()
            .filter(|t| t.active)
            .map(|t| t.start_pos.distance(centroid))
            .sum::<f32>()
            / n;
        spread.is_finite().then_some(spread)
    }

    fn remove_pen_touch(&mut self, id: egui::TouchId) {
        self.touches.retain(|t| t.id != id);
        self.off_canvas_touches.retain(|tid| *tid != id);
        self.disqualified = true;
    }

    fn remove_ignored_touch(&mut self, id: egui::TouchId) {
        self.off_canvas_touches.retain(|tid| *tid != id);
        if let Some(existing) = self.touches.iter_mut().find(|t| t.id == id) {
            existing.active = false;
        }
        self.disqualified = true;
        if self.is_idle() {
            self.reset_cluster();
        }
    }

    fn record_touch_start(
        &mut self,
        device_id: egui::TouchDeviceId,
        id: egui::TouchId,
        pos: Pos2,
        now_s: f64,
        on_canvas: bool,
        disqualify_fresh_start: bool,
    ) {
        if self.touches.is_empty() && self.off_canvas_touches.is_empty() {
            self.reset_cluster();
            if disqualify_fresh_start {
                self.disqualified = true;
            }
        }
        if !on_canvas || !pos.x.is_finite() || !pos.y.is_finite() {
            if !self.off_canvas_touches.contains(&id)
                && self.off_canvas_touches.len() < MAX_TAP_TRACKED_TOUCHES
            {
                self.off_canvas_touches.push(id);
            }
            self.disqualified = true;
            return;
        }
        match self.cluster_device {
            None => self.cluster_device = Some(device_id),
            Some(prev) if prev != device_id => {
                if !self.off_canvas_touches.contains(&id)
                    && self.off_canvas_touches.len() < MAX_TAP_TRACKED_TOUCHES
                {
                    self.off_canvas_touches.push(id);
                }
                self.disqualified = true;
                return;
            }
            Some(_) => {}
        }
        if let Some(existing) = self.touches.iter_mut().find(|t| t.id == id) {
            if !existing.active {
                existing.active = true;
                self.disqualified = true;
            }
            existing.current_pos = pos;
            return;
        }
        if self.touches.len() >= MAX_TAP_TRACKED_TOUCHES {
            self.disqualified = true;
            return;
        }
        self.touches.push(TrackedTapTouch {
            id,
            start_pos: pos,
            current_pos: pos,
            active: true,
            max_move_sq: 0.0,
        });
        if !now_s.is_finite() {
            self.disqualified = true;
        } else {
            if self.cluster_start_s.is_none() {
                self.cluster_start_s = Some(now_s);
            }
            self.last_touch_start_s = Some(now_s);
        }
        let active_now = self.active_canvas_touch_count();
        self.peak_simultaneous = self.peak_simultaneous.max(active_now);
        if self.peak_simultaneous >= 4 {
            self.disqualified = true;
        }
    }

    fn record_touch_move(&mut self, id: egui::TouchId, pos: Pos2, slop_scale: f32) {
        if !pos.x.is_finite() || !pos.y.is_finite() {
            self.disqualified = true;
            return;
        }
        let Some(entry) = self.touches.iter_mut().find(|t| t.id == id && t.active) else {
            return;
        };
        entry.current_pos = pos;
        let move_sq = entry.start_pos.distance_sq(pos);
        if move_sq.is_finite() {
            entry.max_move_sq = entry.max_move_sq.max(move_sq);
        } else {
            self.disqualified = true;
        }
        let max_move = MULTI_TOUCH_TAP_MAX_MOVE_PX * slop_scale;
        if entry.max_move_sq > max_move * max_move {
            self.disqualified = true;
            return;
        }
        if self.touches.len() >= 2 {
            let cluster_count = self.peak_simultaneous.max(self.touches.len());
            let max_centroid = tap_max_centroid_shift_px(cluster_count) * slop_scale;
            let max_spread = tap_max_spread_change_px(cluster_count) * slop_scale;
            let Some((centroid_shift_sq, spread_delta)) =
                self.cluster_centroid_and_spread_deltas_px()
            else {
                self.disqualified = true;
                return;
            };
            if centroid_shift_sq > max_centroid * max_centroid || spread_delta > max_spread {
                self.disqualified = true;
            }
        }
    }

    fn record_touch_end(
        &mut self,
        id: egui::TouchId,
        pos: Pos2,
        now_s: f64,
        slop_scale: f32,
    ) -> (bool, Option<CanvasTapAction>) {
        if let Some(off_idx) = self.off_canvas_touches.iter().position(|tid| *tid == id) {
            self.off_canvas_touches.remove(off_idx);
            self.disqualified = true;
        }
        if let Some(entry) = self.touches.iter_mut().find(|t| t.id == id && t.active) {
            if pos.x.is_finite() && pos.y.is_finite() {
                entry.current_pos = pos;
                let move_sq = entry.start_pos.distance_sq(pos);
                if move_sq.is_finite() {
                    entry.max_move_sq = entry.max_move_sq.max(move_sq);
                } else {
                    self.disqualified = true;
                }
            } else {
                self.disqualified = true;
            }
            entry.active = false;
        }
        if !self.is_idle() {
            return (false, None);
        }
        let was_newborn_text = self.newborn_text_opened_by_touch && self.peak_simultaneous >= 2;
        let action = self.evaluate_cluster_tap(now_s, slop_scale);
        self.reset_cluster();
        (was_newborn_text, action)
    }

    fn record_touch_cancel(&mut self, id: egui::TouchId) {
        self.disqualified = true;
        self.off_canvas_touches.retain(|tid| *tid != id);
        if let Some(entry) = self.touches.iter_mut().find(|t| t.id == id && t.active) {
            entry.active = false;
        }
        if self.is_idle() {
            self.reset_cluster();
        }
    }

    fn evaluate_cluster_tap(&self, end_s: f64, slop_scale: f32) -> Option<CanvasTapAction> {
        if self.disqualified || !end_s.is_finite() {
            return None;
        }
        let count = self.touches.len();
        if self.peak_simultaneous != count || !matches!(count, 2 | 3) {
            return None;
        }
        let start_s = self.cluster_start_s?;
        let last_start_s = self.last_touch_start_s?;
        if !start_s.is_finite() || !last_start_s.is_finite() {
            return None;
        }
        let duration_s = end_s - start_s;
        let stagger_s = last_start_s - start_s;
        let max_duration_s = if count >= 3 {
            THREE_FINGER_TAP_MAX_DURATION_S
        } else {
            MULTI_TOUCH_TAP_MAX_DURATION_S
        };
        let max_stagger_s = if count >= 3 {
            THREE_FINGER_TAP_MAX_STAGGER_S
        } else {
            MULTI_TOUCH_TAP_MAX_STAGGER_S
        };
        if !(0.0..=max_duration_s).contains(&duration_s)
            || !(0.0..=max_stagger_s).contains(&stagger_s)
        {
            return None;
        }
        let max_move = MULTI_TOUCH_TAP_MAX_MOVE_PX * slop_scale;
        let max_move_sq = max_move * max_move;
        if self.touches.iter().any(|t| {
            !t.start_pos.x.is_finite()
                || !t.start_pos.y.is_finite()
                || !t.current_pos.x.is_finite()
                || !t.current_pos.y.is_finite()
                || t.max_move_sq > max_move_sq
                || t.start_pos.distance_sq(t.current_pos) > max_move_sq
        }) {
            return None;
        }
        let (centroid_shift_sq, spread_delta) = self.cluster_centroid_and_spread_deltas_px()?;
        let max_centroid = tap_max_centroid_shift_px(count) * slop_scale;
        let max_spread = tap_max_spread_change_px(count) * slop_scale;
        if centroid_shift_sq > max_centroid * max_centroid || spread_delta > max_spread {
            return None;
        }
        match count {
            2 => Some(CanvasTapAction::Undo),
            3 => Some(CanvasTapAction::Redo),
            _ => None,
        }
    }
}

/// Deadzone state preventing micro finger wobble during two/three-finger taps from moving
/// or zooming the canvas camera before an intentional pan or pinch begins.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct MultiTouchCameraState {
    pub(crate) engaged: bool,
    pub(crate) baseline_touch_count: usize,
    pub(crate) baseline_spread_px: Option<f32>,
    pub(crate) cumulative_translation: Vec2,
    pub(crate) cumulative_zoom: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct CanvasTapGestureFrame {
    action: Option<CanvasTapAction>,
    suppress_single_finger_canvas_input: bool,
    suppress_camera_for_constraint: bool,
    cancel_newborn_text_if_unedited: bool,
    cluster_anchor_pos: Option<Pos2>,
}

fn note_live_action_origin(app: &mut PaperCraftApp, pos: Pos2, now_s: f64, is_pen: bool) {
    app.view.live_action_started_s = now_s.is_finite().then_some(now_s);
    app.view.live_action_start_pos = (pos.x.is_finite() && pos.y.is_finite()).then_some(pos);
    app.view.live_action_is_pen = is_pen;
}

fn clear_live_action_origin(app: &mut PaperCraftApp) {
    app.view.live_action_started_s = None;
    app.view.live_action_start_pos = None;
    app.view.live_action_is_pen = false;
    app.view.constraint_arm_touch_seq = None;
    app.view.touch_constraint_active = false;
}

fn selection_drag_mutated_doc(mode: &crate::SelectionDragMode) -> bool {
    match mode {
        crate::SelectionDragMode::Marquee { .. } | crate::SelectionDragMode::Lasso { .. } => false,
        crate::SelectionDragMode::Move { record_history, .. }
        | crate::SelectionDragMode::Resize { record_history, .. }
        | crate::SelectionDragMode::ResizeTextWidth { record_history, .. }
        | crate::SelectionDragMode::Rotate { record_history, .. } => !*record_history,
    }
}

fn is_newborn_single_finger_action(
    app: &PaperCraftApp,
    now_s: f64,
    touch_anchor_pos: Option<Pos2>,
    slop_scale: f32,
) -> bool {
    if app.view.live_action_is_pen {
        return false;
    }
    let time_ok = app.view.live_action_started_s.is_some_and(|started_s| {
        now_s.is_finite()
            && started_s.is_finite()
            && now_s >= started_s
            && (now_s - started_s) <= NEWBORN_TOUCH_CANCEL_WINDOW_S
    });
    if !time_ok {
        return false;
    }
    match (app.view.live_action_start_pos, touch_anchor_pos) {
        (Some(start), Some(cur))
            if start.x.is_finite()
                && start.y.is_finite()
                && cur.x.is_finite()
                && cur.y.is_finite() =>
        {
            let max_move = NEWBORN_TOUCH_CANCEL_MOVE_PX * slop_scale;
            start.distance_sq(cur) <= max_move * max_move
        }
        _ => true,
    }
}

fn reset_text_draft_tracking(view: &mut crate::ViewState) {
    view.text_edit_history_recorded = false;
    view.text_edit_created_by_checkpoint = false;
    view.text_draft_last_edit_ms = 0.0;
    view.text_draft_dirty_since_ms = 0.0;
}

pub(crate) fn clear_inline_text_editor_state(app: &mut PaperCraftApp, close_style_popover: bool) {
    if close_style_popover {
        app.view.text_style_open = false;
    }
    app.view.text_editing = false;
    app.view.text_edit_index = None;
    app.view.text_max_width_draft = None;
    app.view.text_link_draft = None;
    app.view.text_link_input.clear();
    app.view.text_link_editor_open = false;
    app.view.text_editor_needs_focus = false;
    app.view.text_draft.clear();
    app.view.text_prev_draft.clear();
    app.view.text_spans_draft.clear();
    app.view.text_selection_bytes = None;
    app.view.text_selection_needs_restore = false;
    app.view.text_editor_page_size = None;
    app.view.text_insert_error = None;
    app.view.tap_gesture.newborn_text_opened_by_touch = false;
    app.view.pre_drag_selection = None;
    reset_text_draft_tracking(&mut app.view);
    clear_live_action_origin(app);
}

fn cancel_newborn_inline_text_edit(app: &mut PaperCraftApp, restore_selection: bool) {
    app.view.text_editing = false;
    app.view.text_edit_index = None;
    app.view.text_draft.clear();
    app.view.text_prev_draft.clear();
    app.view.text_spans_draft.clear();
    app.view.text_selection_bytes = None;
    app.view.text_selection_needs_restore = false;
    app.view.text_editor_page_size = None;
    app.view.text_link_draft = None;
    app.view.text_link_input.clear();
    app.view.text_link_editor_open = false;
    app.view.text_insert_error = None;
    app.view.text_style_open = false;
    app.view.tap_gesture.newborn_text_opened_by_touch = false;
    reset_text_draft_tracking(&mut app.view);
    clear_live_action_origin(app);
    if restore_selection && let Some(previous) = app.view.pre_drag_selection.take() {
        set_selection(app, previous);
    } else {
        app.view.pre_drag_selection = None;
    }
}

fn tap_max_centroid_shift_px(cluster_count: usize) -> f32 {
    if cluster_count >= 3 {
        THREE_FINGER_TAP_MAX_CENTROID_SHIFT_PX
    } else {
        MULTI_TOUCH_TAP_MAX_CENTROID_SHIFT_PX
    }
}

fn tap_max_spread_change_px(cluster_count: usize) -> f32 {
    if cluster_count >= 3 {
        THREE_FINGER_TAP_MAX_SPREAD_CHANGE_PX
    } else {
        MULTI_TOUCH_TAP_MAX_SPREAD_CHANGE_PX
    }
}

fn is_newborn_finger_pan(app: &PaperCraftApp, now_s: f64, slop_scale: f32) -> bool {
    if !app.view.finger_pan_engaged {
        return true;
    }
    let time_ok = app.view.finger_pan_started_s.is_some_and(|started_s| {
        now_s.is_finite()
            && started_s.is_finite()
            && now_s >= started_s
            && (now_s - started_s) <= NEWBORN_TOUCH_CANCEL_WINDOW_S
    });
    if !time_ok {
        return false;
    }
    match (app.view.finger_pan_start, app.view.finger_pan_last) {
        (Some(start), Some(cur))
            if start.x.is_finite()
                && start.y.is_finite()
                && cur.x.is_finite()
                && cur.y.is_finite() =>
        {
            let max_move = NEWBORN_TOUCH_CANCEL_MOVE_PX * slop_scale;
            start.distance_sq(cur) <= max_move * max_move
        }
        _ => false,
    }
}

fn cancel_or_finish_single_finger_before_multitouch(
    app: &mut PaperCraftApp,
    ui: &egui::Ui,
    frame: &CanvasTapGestureFrame,
) {
    let now_s = ui.input(|i| i.time);
    let slop_scale = tap_slop_scale(ui.ctx());
    if app.view.finger_pan_engaged
        && is_newborn_finger_pan(app, now_s, slop_scale)
        && let Some(origin_pan) = app.view.finger_pan_origin_pan
    {
        cancel_camera_glide(app);
        app.view.pan = origin_pan;
    }
    clear_finger_pan(app);
    let is_newborn =
        is_newborn_single_finger_action(app, now_s, frame.cluster_anchor_pos, slop_scale);

    if has_active_live(app) {
        if is_newborn {
            let prev_laser_len = app.view.pre_drag_laser_len.take();
            cancel_active_stroke(app);
            if app.session.active_tool == ToolKind::LaserPointer
                && let Some(len) = prev_laser_len
                && app.view.laser_points.len() > len
            {
                app.view.laser_points.truncate(len);
            }
        } else {
            finish_active_stroke(app);
        }
    }

    if app.view.shape_drag_start.is_some() {
        app.view.clear_shape_drag();
    }

    if app.view.ruler_drag_mode.is_some() {
        if is_newborn {
            app.view.ruler_center = app.view.ruler_drag_origin_center;
            app.view.ruler_angle = app.view.ruler_drag_origin_angle;
            sync_ruler_dimensions_for_camera(app);
        }
        clear_ruler_drag(app);
    }

    if let Some(drag) = app.view.selection_drag.as_ref() {
        if is_newborn && !selection_drag_mutated_doc(&drag.mode) {
            let restore = app.view.pre_drag_selection.take();
            app.view.selection_drag = None;
            app.view.active_snap_guides.clear();
            clear_live_action_origin(app);
            if let Some(previous) = restore {
                set_selection(app, previous);
            }
        } else {
            let painter = ui.painter_at(app.view.last_canvas_rect.unwrap_or(Rect::NOTHING));
            finish_selection_drag(app, &painter, page_affine(app));
        }
    }

    if frame.cancel_newborn_text_if_unedited
        && app.view.text_editing
        && !app.view.text_link_editor_open
        && app.view.text_draft == app.view.text_prev_draft
    {
        cancel_newborn_inline_text_edit(app, is_newborn);
    }
}

fn eligible_secondary_constraint_drag(
    app: &PaperCraftApp,
    now_s: f64,
    slop_scale: f32,
) -> Option<Option<egui::TouchId>> {
    if let Some(drag) = app.view.selection_drag.as_ref() {
        if matches!(drag.mode, crate::SelectionDragMode::Rotate { .. }) {
            return Some(drag.touch_id);
        }
        if let crate::SelectionDragMode::Resize {
            resize_x,
            resize_y,
            start_last,
            last_pointer,
            applied_scale,
            ..
        } = &drag.mode
            && *resize_x
            && *resize_y
        {
            let dragged_far = (applied_scale[0] - 1.0).abs() > 1e-4
                || (applied_scale[1] - 1.0).abs() > 1e-4
                || pos2(start_last[0], start_last[1])
                    .distance_sq(pos2(last_pointer[0], last_pointer[1]))
                    >= 36.0;
            let engaged = drag.touch_id.is_none()
                || app.view.live_action_is_pen
                || dragged_far
                || !is_newborn_single_finger_action(app, now_s, None, slop_scale);
            return engaged.then_some(drag.touch_id);
        }
    }

    if app.view.shape_insert_mode
        && let (Some(start), Some(end)) = (app.view.shape_drag_start, app.view.shape_drag_end)
    {
        let zoom = f64::from(app.view.zoom.max(0.01));
        let screen_dist_sq =
            ((end[0] - start[0]) * zoom).powi(2) + ((end[1] - start[1]) * zoom).powi(2);
        let engaged = app.view.shape_drag_touch_id.is_none()
            || app.view.live_action_is_pen
            || screen_dist_sq >= 64.0
            || !is_newborn_single_finger_action(app, now_s, None, slop_scale);
        return engaged.then_some(app.view.shape_drag_touch_id);
    }

    if app.view.ruler_stroke_edge.is_none()
        && let Some(live) = app.session.live_stroke.as_ref()
        && live.is_single_straight_line()
    {
        if live.straight_line_locked {
            return Some(app.view.active_touch_id);
        }
        if live.straight_line
            && (app.view.active_touch_id.is_none()
                || app.view.live_action_is_pen
                || live.raw_points.len() > 2
                || !is_newborn_single_finger_action(app, now_s, None, slop_scale))
        {
            return Some(app.view.active_touch_id);
        }
    }

    None
}

fn update_touch_constraint_state(
    app: &mut PaperCraftApp,
    now_s: f64,
    slop_scale: f32,
) -> (bool, bool) {
    let Some(primary_id) = eligible_secondary_constraint_drag(app, now_s, slop_scale) else {
        if app.view.selection_drag.is_none()
            && app.view.shape_drag_start.is_none()
            && app.session.live_stroke.is_none()
        {
            app.view.constraint_arm_touch_seq = None;
        }
        app.view.touch_constraint_active = false;
        return (false, false);
    };
    let held = app.view.constraint_arm_touch_seq.is_some_and(|armed_seq| {
        app.stylus
            .has_secondary_modifier_touch(primary_id, armed_seq)
    });
    app.view.touch_constraint_active = held;
    (true, held)
}

fn effective_shape_drag_modifiers(
    app: &PaperCraftApp,
    mut modifiers: egui::Modifiers,
) -> egui::Modifiers {
    if app.view.touch_constraint_active {
        if matches!(
            app.view.selected_shape_kind,
            ShapeKind::Line | ShapeKind::Arrow
        ) && !modifiers.shift
        {
            modifiers.ctrl = true;
        } else {
            modifiers.shift = true;
        }
    }
    modifiers
}

fn process_canvas_tap_gesture_frame(
    app: &mut PaperCraftApp,
    ui: &egui::Ui,
    resp: &egui::Response,
) -> CanvasTapGestureFrame {
    let (focused, any_touches, events, now_s) =
        ui.input(|i| (i.focused, i.any_touches(), i.events.clone(), i.time));
    let has_touch_events = events
        .iter()
        .any(|ev| matches!(ev, egui::Event::Touch { .. }));

    if !focused {
        app.view.tap_gesture.reset_all();
        app.view.multi_touch_camera = MultiTouchCameraState::default();
        app.view.constraint_arm_touch_seq = None;
        app.view.touch_constraint_active = false;
        return CanvasTapGestureFrame::default();
    }

    let slop_scale = tap_slop_scale(ui.ctx());
    let (constraint_eligible, touch_constraint_held) =
        update_touch_constraint_state(app, now_s, slop_scale);

    if !any_touches && !has_touch_events {
        app.view.tap_gesture.reset_cluster();
        app.view.multi_touch_camera = MultiTouchCameraState::default();
        return CanvasTapGestureFrame {
            suppress_camera_for_constraint: touch_constraint_held,
            ..CanvasTapGestureFrame::default()
        };
    }

    let finger_pan_blocks_tap =
        app.view.finger_pan_engaged && !is_newborn_finger_pan(app, now_s, slop_scale);
    if constraint_eligible
        || finger_pan_blocks_tap
        || app.view.multi_touch_camera.engaged
        || app.view.pan_dragging
        || app.stylus.is_pen_in_proximity()
    {
        app.view.tap_gesture.disqualify_current_cluster();
    }

    let mut saw_multi_touch = app.view.tap_gesture.peak_simultaneous >= 2;
    let mut completed_action = None;
    let mut cancel_newborn_text = false;
    let mut cluster_anchor_pos = app.view.tap_gesture.first_recorded_pos();

    for ev in &events {
        let egui::Event::Touch {
            device_id,
            id,
            phase,
            pos,
            force,
        } = *ev
        else {
            continue;
        };

        if app.stylus.is_pen_touch(id, force) {
            app.view.tap_gesture.remove_pen_touch(id);
            continue;
        }
        if app.stylus.is_ignored_touch(id) {
            app.view.tap_gesture.remove_ignored_touch(id);
            continue;
        }

        match phase {
            egui::TouchPhase::Start => {
                let on_canvas = pos.x.is_finite()
                    && pos.y.is_finite()
                    && can_start_on_canvas(app, ui, resp, pos)
                    && !crate::selection_popup::blocks_canvas_at(app, pos);
                let external_text_edit_focused = !app.view.text_editing
                    && ui.ctx().text_edit_focused()
                    && ui.ctx().memory(|m| {
                        m.focused()
                            .is_some_and(|id| id != egui::Id::unique("inline_page_text_editor"))
                    });
                let disqualify_fresh = constraint_eligible
                    || app.view.text_editing
                    || app.view.text_link_editor_open
                    || external_text_edit_focused
                    || app.session.is_read_only()
                    || app.stylus.is_pen_in_proximity()
                    || finger_pan_blocks_tap
                    || app.view.multi_touch_camera.engaged
                    || app.view.pan_dragging;
                app.view.tap_gesture.record_touch_start(
                    device_id,
                    id,
                    pos,
                    now_s,
                    on_canvas,
                    disqualify_fresh,
                );
                if app.view.tap_gesture.peak_simultaneous >= 2 {
                    saw_multi_touch = true;
                    if cluster_anchor_pos.is_none() {
                        cluster_anchor_pos = app.view.tap_gesture.first_recorded_pos();
                    }
                    if app.view.tap_gesture.newborn_text_opened_by_touch {
                        cancel_newborn_text = true;
                    }
                }
            }
            egui::TouchPhase::Move => {
                app.view.tap_gesture.record_touch_move(id, pos, slop_scale);
            }
            egui::TouchPhase::End => {
                let was_multi = app.view.tap_gesture.peak_simultaneous >= 2;
                saw_multi_touch |= was_multi;
                if cluster_anchor_pos.is_none() {
                    cluster_anchor_pos = app.view.tap_gesture.first_recorded_pos();
                }
                let (was_newborn_text, action) = app
                    .view
                    .tap_gesture
                    .record_touch_end(id, pos, now_s, slop_scale);
                cancel_newborn_text |= was_newborn_text;
                if let Some(act) = action {
                    completed_action = Some(act);
                }
            }
            egui::TouchPhase::Cancel => {
                saw_multi_touch |= app.view.tap_gesture.peak_simultaneous >= 2;
                app.view.tap_gesture.record_touch_cancel(id);
            }
        }
    }

    if constraint_eligible
        || finger_pan_blocks_tap
        || app.view.multi_touch_camera.engaged
        || app.view.pan_dragging
        || app.stylus.is_pen_in_proximity()
    {
        app.view.tap_gesture.disqualify_current_cluster();
        completed_action = None;
    }
    if app.view.tap_gesture.is_idle() && any_touches {
        completed_action = None;
    }

    let multi_touch_seen = saw_multi_touch || app.view.tap_gesture.peak_simultaneous >= 2;
    let suppress_camera_for_constraint =
        touch_constraint_held || (constraint_eligible && multi_touch_seen);
    let suppress_single_finger_canvas_input = !constraint_eligible && multi_touch_seen;

    CanvasTapGestureFrame {
        action: completed_action,
        suppress_single_finger_canvas_input,
        suppress_camera_for_constraint,
        cancel_newborn_text_if_unedited: (cancel_newborn_text
            || (saw_multi_touch && app.view.tap_gesture.newborn_text_opened_by_touch))
            && !constraint_eligible,
        cluster_anchor_pos,
    }
}

fn update_multi_touch_camera_engagement(
    app: &mut PaperCraftApp,
    mt: &egui::MultiTouchInfo,
    slop_scale: f32,
) {
    let current_spread = app.view.tap_gesture.avg_active_spread_px();
    if app.view.multi_touch_camera.baseline_touch_count != mt.num_touches {
        let is_initial = app.view.multi_touch_camera.baseline_touch_count == 0;
        app.view.multi_touch_camera.baseline_touch_count = mt.num_touches;
        app.view.multi_touch_camera.baseline_spread_px = if is_initial {
            app.view
                .tap_gesture
                .avg_active_initial_spread_px()
                .or(current_spread)
        } else {
            current_spread
        };
        app.view.multi_touch_camera.cumulative_translation = Vec2::ZERO;
        app.view.multi_touch_camera.cumulative_zoom = 1.0;
    }
    if mt.translation_delta.x.is_finite() && mt.translation_delta.y.is_finite() {
        app.view.multi_touch_camera.cumulative_translation += mt.translation_delta;
    }
    if mt.zoom_delta.is_finite() && mt.zoom_delta > 0.0 {
        let next = app.view.multi_touch_camera.cumulative_zoom.max(1e-4) * mt.zoom_delta;
        if next.is_finite() && next > 0.0 {
            app.view.multi_touch_camera.cumulative_zoom = next;
        }
    }
    if !app.view.multi_touch_camera.engaged {
        let cluster_touches = mt.num_touches.max(app.view.tap_gesture.peak_simultaneous);
        let pan_deadzone = if cluster_touches >= 3 {
            THREE_FINGER_PAN_DEADZONE_PX
        } else {
            MULTI_TOUCH_PAN_DEADZONE_PX
        } * slop_scale;
        let pinch_deadzone = if cluster_touches >= 3 {
            THREE_FINGER_PINCH_DEADZONE_PX
        } else {
            MULTI_TOUCH_PINCH_DEADZONE_PX
        } * slop_scale;
        let pan_exceeded = app
            .view
            .multi_touch_camera
            .cumulative_translation
            .length_sq()
            >= pan_deadzone * pan_deadzone;
        let spread_exceeded = match (
            app.view.multi_touch_camera.baseline_spread_px,
            current_spread,
        ) {
            (Some(base), Some(cur)) => (cur - base).abs() >= pinch_deadzone,
            _ => (app.view.multi_touch_camera.cumulative_zoom - 1.0).abs() >= 0.12,
        };
        if pan_exceeded || spread_exceeded {
            app.view.multi_touch_camera.engaged = true;
            app.view.tap_gesture.disqualify_current_cluster();
        }
    }
}

pub(crate) fn reconcile_selection_after_history(app: &mut PaperCraftApp, prev_page: usize) {
    app.view.selection_drag = None;
    app.view.pre_drag_selection = None;
    app.view.active_snap_guides.clear();
    clear_live_action_origin(app);
    if app.view.text_editing
        && app
            .view
            .text_edit_index
            .is_some_and(|idx| idx >= app.session.doc.texts.len())
    {
        cancel_newborn_inline_text_edit(app, false);
    }
    if app.session.doc.active_page_index() != prev_page {
        app.view.clear_selection();
        return;
    }
    let valid: Vec<SelectedObject> = app
        .view
        .selected_objects
        .iter()
        .copied()
        .filter(|obj| match obj {
            SelectedObject::Stroke(id) => app.session.doc.strokes.iter().any(|s| s.id == *id),
            SelectedObject::Shape(idx) => *idx < app.session.doc.shapes.len(),
            SelectedObject::Text(idx) => *idx < app.session.doc.texts.len(),
            SelectedObject::Image(idx) => *idx < app.session.doc.images.len(),
        })
        .collect();
    if valid.is_empty() {
        app.view.clear_selection();
    } else {
        set_selection(app, valid);
        app.view.last_selection_anchor = None;
        app.view.selection_popup.reset();
    }
}

fn clear_finger_pan(app: &mut PaperCraftApp) {
    app.view.finger_pan_touch_id = None;
    app.view.finger_pan_start = None;
    app.view.finger_pan_last = None;
    app.view.finger_pan_started_s = None;
    app.view.finger_pan_origin_pan = None;
    app.view.finger_pan_engaged = false;
}

fn ruler_rotate_handle_hit_radius(app: &PaperCraftApp) -> f64 {
    if app.view.touch_ergonomics_active {
        24.0
    } else {
        16.0
    }
}

fn screen_pos_hits_ruler_body_or_handle(app: &PaperCraftApp, screen_pos: Pos2) -> bool {
    let xf = page_affine(app);
    let page_pos = xf.to_page(Point::new(f64::from(screen_pos.x), f64::from(screen_pos.y)));
    let handle = xf.to_screen(ruler_rotation_handle(app));
    let handle_dx = f64::from(screen_pos.x) - handle.x;
    let handle_dy = f64::from(screen_pos.y) - handle.y;
    let (along, across) = ruler_local_position(app, page_pos);
    let (_, _, _, half_length, half_width) = ruler_geometry(app);
    let end_margin = 4.0 / f64::from(app.view.zoom.max(0.05));
    handle_dx.hypot(handle_dy) <= ruler_rotate_handle_hit_radius(app)
        || (along.abs() <= half_length + end_margin
            && across.abs() <= half_width
            && ruler_edge_for_point(app, page_pos).is_none())
}

fn handle_finger_pan(app: &mut PaperCraftApp, ui: &mut egui::Ui, resp: &egui::Response) {
    let read_only_pan_mode =
        app.session.is_read_only() && app.session.active_tool != ToolKind::LaserPointer;
    let allow_finger_pan = (app.session.prefs.stylus_only_drawing || read_only_pan_mode)
        && !app.view.text_editing
        && !app.view.text_insert_mode
        && (read_only_pan_mode || app.session.active_tool != ToolKind::Select)
        && app.view.ruler_drag_mode.is_none()
        && !app.stylus.is_pen_in_proximity()
        && !has_active_live(app);
    if !allow_finger_pan {
        clear_finger_pan(app);
        return;
    }

    let events = ui.input(|i| i.events.clone());
    for ev in events {
        let egui::Event::Touch {
            id,
            phase,
            pos,
            force,
            ..
        } = ev
        else {
            continue;
        };
        if app.stylus.is_ignored_touch(id) || app.stylus.is_pen_touch(id, force) {
            if app.view.finger_pan_touch_id == Some(id) {
                clear_finger_pan(app);
            }
            continue;
        }
        match phase {
            egui::TouchPhase::Start => {
                if app.view.finger_pan_touch_id.is_none()
                    && can_start_on_canvas(app, ui, resp, pos)
                    && !(app.view.ruler_active && screen_pos_hits_ruler_body_or_handle(app, pos))
                {
                    app.view.finger_pan_touch_id = Some(id);
                    app.view.finger_pan_start = Some(pos);
                    app.view.finger_pan_last = Some(pos);
                    app.view.finger_pan_started_s = Some(ui.input(|i| i.time));
                    app.view.finger_pan_origin_pan = Some(app.view.pan);
                    app.view.finger_pan_engaged = false;
                }
            }
            egui::TouchPhase::Move => {
                if app.view.finger_pan_touch_id == Some(id) {
                    if !app.view.finger_pan_engaged {
                        let pan_deadzone = FINGER_PAN_DEADZONE_PX * tap_slop_scale(ui.ctx());
                        let moved_far = app.view.finger_pan_start.is_some_and(|start| {
                            start.x.is_finite()
                                && start.y.is_finite()
                                && pos.x.is_finite()
                                && pos.y.is_finite()
                                && (pos - start).length_sq() >= pan_deadzone * pan_deadzone
                        });
                        if moved_far {
                            app.view.finger_pan_engaged = true;
                        }
                    }
                    if app.view.finger_pan_engaged {
                        if let Some(prev) = app.view.finger_pan_last {
                            let delta = pos - prev;
                            if delta.x.is_finite() && delta.y.is_finite() {
                                cancel_camera_glide(app);
                                app.view.pan[0] += f64::from(delta.x);
                                app.view.pan[1] += f64::from(delta.y);
                            }
                        }
                        app.view.finger_pan_last = Some(pos);
                        ui.ctx().request_repaint();
                    }
                }
            }
            egui::TouchPhase::End | egui::TouchPhase::Cancel => {
                if app.view.finger_pan_touch_id == Some(id) {
                    clear_finger_pan(app);
                }
            }
        }
    }
}

fn handle_pan_and_zoom(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    resp: &egui::Response,
    suppress_single_finger: bool,
    suppress_camera_for_constraint: bool,
) {
    let mut xf = page_affine(app);
    let space_held = !app.view.text_editing && ui.input(|i| i.key_down(egui::Key::Space));
    let stylus_pan_held = !app.view.text_editing && app.stylus.pan_held();
    let mid_drag =
        !app.stylus.suppress_middle_pan() && resp.dragged_by(egui::PointerButton::Middle);
    let space_drag = space_held && resp.dragged_by(egui::PointerButton::Primary);
    let stylus_pan_drag = stylus_pan_held
        && (resp.dragged_by(egui::PointerButton::Primary)
            || resp.dragged_by(egui::PointerButton::Secondary)
            || resp.dragged_by(egui::PointerButton::Middle));

    let read_only_pan = app.session.is_read_only()
        && app.session.active_tool != ToolKind::LaserPointer
        && resp.dragged_by(egui::PointerButton::Primary);

    if !ui.input(|i| i.focused) {
        app.view.pan_dragging = false;
        clear_finger_pan(app);
    } else if mid_drag || space_drag || stylus_pan_drag || read_only_pan {
        clear_finger_pan(app);
        cancel_camera_glide(app);
        let delta = ui.input(|i| i.pointer.delta());
        app.view.pan[0] += f64::from(delta.x);
        app.view.pan[1] += f64::from(delta.y);
        app.view.pan_dragging = true;
    } else if !ui.input(|i| i.pointer.any_down()) {
        app.view.pan_dragging = false;
    }

    let (scroll, zoom_delta, modifiers, hover_pos, multi_touch) = ui.input(|i| {
        (
            i.smooth_scroll_delta,
            i.zoom_delta(),
            i.modifiers,
            i.pointer.hover_pos(),
            i.multi_touch(),
        )
    });

    if suppress_camera_for_constraint {
        clear_finger_pan(app);
        app.view.multi_touch_camera = MultiTouchCameraState::default();
        return;
    }

    if let Some(mt) = multi_touch {
        clear_finger_pan(app);
        update_multi_touch_camera_engagement(app, &mt, tap_slop_scale(ui.ctx()));
        if app.view.multi_touch_camera.engaged {
            let anchor_pt = Point::new(f64::from(mt.center_pos.x), f64::from(mt.center_pos.y));
            let moved = mt.translation_delta.length_sq() > 1e-4;
            let zoomed = (mt.zoom_delta - 1.0).abs() > 1e-4;
            if (moved || zoomed) && (resp.hovered() || resp.rect.contains(mt.center_pos)) {
                cancel_camera_glide(app);
                if moved {
                    app.view.pan[0] += f64::from(mt.translation_delta.x);
                    app.view.pan[1] += f64::from(mt.translation_delta.y);
                    xf = page_affine(app);
                }
                if zoomed {
                    apply_zoom_around_anchor(app, &mut xf, anchor_pt, f64::from(mt.zoom_delta));
                }
            }
        }
        return;
    }

    app.view.multi_touch_camera = MultiTouchCameraState::default();
    if suppress_single_finger {
        clear_finger_pan(app);
    } else {
        handle_finger_pan(app, ui, resp);
    }

    if resp.hovered() && !suppress_single_finger {
        let anchor = hover_pos.unwrap_or_else(|| resp.rect.center());
        let anchor_pt = Point::new(f64::from(anchor.x), f64::from(anchor.y));

        if (zoom_delta - 1.0).abs() > 1e-4 {
            cancel_camera_glide(app);
            apply_zoom_around_anchor(app, &mut xf, anchor_pt, f64::from(zoom_delta));
        } else if modifiers.ctrl && scroll.y.abs() > 0.1 {
            cancel_camera_glide(app);
            let factor = (1.0 + f64::from(scroll.y) * 0.0025).clamp(0.7, 1.4);
            apply_zoom_around_anchor(app, &mut xf, anchor_pt, factor);
        } else if scroll.length_sq() > 0.01 && !modifiers.ctrl {
            cancel_camera_glide(app);
            app.view.pan[0] += f64::from(scroll.x);
            app.view.pan[1] += f64::from(scroll.y);
        }
    }
}

const MIN_TOUCH_CONTACT_PRESSURE: f32 = 0.02;
pub(crate) const RULER_DEPTH: f64 = 64.0;
const RULER_TARGET_SCREEN_DEPTH: f64 = 60.0;
const RULER_MIN_SCREEN_DEPTH: f64 = 26.0;
const RULER_MAX_SCREEN_LENGTH: f64 = 900.0;
const RULER_VIEWPORT_FILL: f64 = 0.68;
const RULER_PAGE_FILL: f64 = 0.72;
const RULER_EDGE_SNAP_SCREEN: f64 = 16.0;

struct SampleCursor {
    idx: usize,
    total: usize,
}

fn has_active_live(app: &PaperCraftApp) -> bool {
    app.session.live_stroke.is_some()
        || app.session.live_eraser.is_some()
        || (app.session.active_tool == ToolKind::LaserPointer
            && (app.view.active_pointer_stroke || app.view.active_touch_id.is_some()))
}

fn push_scribble_erase_ghost(
    app: &mut PaperCraftApp,
    prev_doc: &papercraft_doc::Document,
    scribble_pts: Vec<Point>,
    scribble_color: papercraft_color::Color,
    scribble_width: f32,
    stroke_ids: &[StrokeId],
    shape_indices: &[usize],
) {
    let mut polylines = Vec::new();
    if scribble_pts.len() >= 2 {
        polylines.push((scribble_pts, scribble_width));
    }
    for sid in stroke_ids {
        if let Some(stroke) = prev_doc.strokes.iter().find(|s| s.id == *sid) {
            let pts: Vec<Point> = stroke
                .smoothed_points
                .iter()
                .map(|s| s.point())
                .filter(|p| p.is_finite())
                .collect();
            if pts.len() >= 2 {
                polylines.push((pts, stroke.pen.size));
            }
        }
    }
    for &idx in shape_indices {
        if let Some(shape) = prev_doc.shapes.get(idx) {
            let clean = shape.sanitized();
            for (mut pts, closed) in clean.path_segments() {
                if closed && let Some(&first) = pts.first() {
                    pts.push(first);
                }
                if pts.len() >= 2 {
                    polylines.push((pts, clean.width));
                }
            }
        }
    }
    if polylines.is_empty() {
        return;
    }
    if app.view.scribble_erase_ghosts.len() >= 12 {
        app.view.scribble_erase_ghosts.remove(0);
    }
    app.view
        .scribble_erase_ghosts
        .push(crate::ScribbleEraseGhost {
            page_key: (
                app.session.active_notebook,
                app.session.doc.active_page_index(),
            ),
            polylines,
            color: scribble_color,
            started_s: None,
        });
}

pub(crate) fn finish_active_stroke(app: &mut PaperCraftApp) {
    let scribble_snapshot = app.session.live_stroke.as_ref().and_then(|live| {
        (app.session.prefs.scribble_to_erase_enabled
            && live.pen.kind != PenKind::Highlighter
            && !live.straight_line
            && !live.straight_line_locked
            && live.recognized_shape.is_none()
            && live.raw_points.len() >= 4)
            .then(|| {
                let pts: Vec<Point> = live
                    .raw_points
                    .iter()
                    .map(|s| s.point())
                    .filter(|p| p.is_finite())
                    .collect();
                (
                    Arc::clone(&app.session.doc),
                    pts,
                    live.pen.color,
                    live.pen.size,
                )
            })
    });
    if app.session.live_stroke.is_some() {
        if let Some(papercraft_engine::FinishedLiveDraw::Erased {
            stroke_ids,
            shape_indices,
        }) = app.session.finish_live_stroke_with_shape()
            && let Some((prev_doc, scribble_pts, scribble_color, scribble_width)) =
                scribble_snapshot
        {
            push_scribble_erase_ghost(
                app,
                &prev_doc,
                scribble_pts,
                scribble_color,
                scribble_width,
                &stroke_ids,
                &shape_indices,
            );
        }
    } else if app.session.live_eraser.is_some() {
        let _ = app.session.finish_live_eraser();
    } else if app.session.active_tool == ToolKind::LaserPointer && !app.view.laser_trail_mode {
        app.view.laser_points.clear();
    }
    app.view.active_touch_id = None;
    app.view.active_pointer_stroke = false;
    app.view.straighten_reference_point = None;
    app.view.straighten_candidate_since_s = None;
    app.view.ruler_stroke_edge = None;
    app.view.pre_drag_laser_len = None;
    clear_live_action_origin(app);
}

pub(crate) fn cancel_active_stroke(app: &mut PaperCraftApp) {
    app.session.cancel_live_stroke();
    app.session.cancel_live_eraser();
    if app.session.active_tool == ToolKind::LaserPointer
        && (!app.view.laser_trail_mode || app.view.laser_points.len() == 1)
    {
        app.view.laser_points.clear();
    }
    app.view.active_touch_id = None;
    app.view.active_pointer_stroke = false;
    app.view.straighten_reference_point = None;
    app.view.straighten_candidate_since_s = None;
    app.view.ruler_stroke_edge = None;
    app.view.pre_drag_laser_len = None;
    clear_live_action_origin(app);
}

fn normalized_touch_fallback(force: Option<f32>) -> f32 {
    match force {
        Some(f) if f.is_finite() => f.clamp(0.0, 1.0).max(MIN_TOUCH_CONTACT_PRESSURE),
        _ => 1.0,
    }
}

fn can_start_on_canvas(
    app: &PaperCraftApp,
    ui: &egui::Ui,
    resp: &egui::Response,
    pos: Pos2,
) -> bool {
    !crate::bottom_hud::blocks_canvas_at(app, pos)
        && !crate::toolbar::blocks_canvas_at(app, pos)
        && resp.rect.contains(pos)
        && ui
            .ctx()
            .layer_id_at(pos)
            .is_none_or(|layer| layer == resp.layer_id)
}

const RULER_MAX_PAGE_LENGTH: f64 = 100_000.0;

pub(crate) fn ruler_dimensions_for_view(
    app: &PaperCraftApp,
    zoom: f32,
    canvas_rect: Option<Rect>,
    angle: f64,
) -> (f64, f64) {
    let page_w = f64::from(app.session.doc.width).max(64.0);
    let page_h = f64::from(app.session.doc.height).max(64.0);
    let safe_zoom = if zoom.is_finite() && zoom >= 0.05 {
        f64::from(zoom)
    } else {
        1.0
    };
    let safe_angle = if angle.is_finite() { angle } else { 0.0 };
    let cos_a = safe_angle.cos().abs();
    let sin_a = safe_angle.sin().abs();
    let span_limit = |w: f64, h: f64| -> f64 {
        let lx = if cos_a > 1e-4 {
            w / cos_a
        } else {
            f64::INFINITY
        };
        let ly = if sin_a > 1e-4 {
            h / sin_a
        } else {
            f64::INFINITY
        };
        lx.min(ly)
    };

    let fallback_span = span_limit(
        (page_w * RULER_PAGE_FILL) / safe_zoom,
        (page_h * RULER_PAGE_FILL) / safe_zoom,
    );
    let raw_length = canvas_rect
        .filter(|rect| rect.is_finite() && rect.width() > 32.0 && rect.height() > 32.0)
        .map_or(fallback_span, |rect| {
            let eff_w =
                (f64::from(rect.width()) * RULER_VIEWPORT_FILL).min(RULER_MAX_SCREEN_LENGTH);
            let eff_h =
                (f64::from(rect.height()) * RULER_VIEWPORT_FILL).min(RULER_MAX_SCREEN_LENGTH);
            span_limit(eff_w / safe_zoom, eff_h / safe_zoom)
        });

    let min_length = (64.0 / safe_zoom)
        .min(raw_length)
        .clamp(8.0, RULER_MAX_PAGE_LENGTH);
    let length = if raw_length.is_finite() {
        raw_length.clamp(min_length, RULER_MAX_PAGE_LENGTH)
    } else {
        ((page_w * RULER_PAGE_FILL) / safe_zoom).clamp(64.0, RULER_MAX_PAGE_LENGTH)
    };

    let aspect_cap = (length / 6.5).max(8.0);
    let view_depth_cap = canvas_rect
        .filter(|rect| rect.is_finite() && rect.height() > 32.0)
        .map_or(f64::INFINITY, |rect| {
            (f64::from(rect.height()) * 0.16) / safe_zoom
        });
    let target_depth = RULER_TARGET_SCREEN_DEPTH / safe_zoom;
    let min_depth = (RULER_MIN_SCREEN_DEPTH / safe_zoom)
        .min(length * 0.35)
        .max(6.0);
    let max_depth = target_depth.min(aspect_cap).min(view_depth_cap);
    let depth = max_depth.max(min_depth).max(6.0);
    (length, depth)
}

pub(crate) fn sync_ruler_dimensions_for_camera(app: &mut PaperCraftApp) {
    let angle = if app.view.ruler_angle.is_finite() {
        app.view.ruler_angle
    } else {
        0.0
    };
    let (zoom, canvas_rect) = if let Some((rect, zoom, _)) = app.active_camera_viewport() {
        (zoom, Some(rect))
    } else if let Some(rect) = app
        .view
        .last_canvas_rect
        .filter(|rect| rect.is_finite() && rect.width() > 32.0 && rect.height() > 32.0)
    {
        let zoom = if app.view.fit_requested {
            compute_fit_view(app, rect).0
        } else {
            app.view.zoom
        };
        (zoom, Some(rect))
    } else {
        (app.view.zoom, None)
    };
    let (length, depth) = ruler_dimensions_for_view(app, zoom, canvas_rect, angle);
    app.view.ruler_length = length;
    app.view.ruler_depth = depth;
}

fn sync_ruler_dimensions_for_live_canvas(app: &mut PaperCraftApp, avail: Rect) {
    if !app.view.ruler_active || app.view.ruler_stroke_edge.is_some() || has_active_live(app) {
        return;
    }
    let angle = if app.view.ruler_angle.is_finite() {
        app.view.ruler_angle
    } else {
        0.0
    };
    let (length, depth) = ruler_dimensions_for_view(app, app.view.zoom, Some(avail), angle);
    app.view.ruler_length = length;
    app.view.ruler_depth = depth;
}

fn ruler_geometry(app: &PaperCraftApp) -> (Point, Point, Point, f64, f64) {
    let center = Point::new(app.view.ruler_center[0], app.view.ruler_center[1]);
    let angle = if app.view.ruler_angle.is_finite() {
        app.view.ruler_angle
    } else {
        0.0
    };
    let direction = Point::new(angle.cos(), angle.sin());
    let normal = Point::new(-direction.y, direction.x);
    let length = if app.view.ruler_length.is_finite() && app.view.ruler_length > 0.0 {
        app.view.ruler_length
    } else {
        f64::from(app.session.doc.width) * 0.72
    };
    let depth = if app.view.ruler_depth.is_finite() && app.view.ruler_depth > 0.0 {
        app.view.ruler_depth
    } else {
        RULER_DEPTH
    };
    (center, direction, normal, length * 0.5, depth * 0.5)
}

fn ruler_local_position(app: &PaperCraftApp, point: Point) -> (f64, f64) {
    let (center, direction, normal, _, _) = ruler_geometry(app);
    let delta = Point::new(point.x - center.x, point.y - center.y);
    (
        delta.x * direction.x + delta.y * direction.y,
        delta.x * normal.x + delta.y * normal.y,
    )
}

fn ruler_edge_for_point(app: &PaperCraftApp, point: Point) -> Option<f64> {
    if !app.view.ruler_active || !point.x.is_finite() || !point.y.is_finite() {
        return None;
    }
    let (_, _, _, half_length, half_width) = ruler_geometry(app);
    let (along, across) = ruler_local_position(app, point);
    let tolerance =
        (RULER_EDGE_SNAP_SCREEN / f64::from(app.view.zoom.max(0.05))).min(half_width * 0.6);
    if along.abs() > half_length + tolerance {
        return None;
    }
    let upper_distance = (across + half_width).abs();
    let lower_distance = (across - half_width).abs();
    if upper_distance <= lower_distance && upper_distance <= tolerance {
        Some(-1.0)
    } else if lower_distance <= tolerance {
        Some(1.0)
    } else {
        None
    }
}

fn ruler_project_point(app: &PaperCraftApp, point: Point, edge: f64) -> Point {
    let (center, direction, normal, half_length, half_width) = ruler_geometry(app);
    let (along, _) = ruler_local_position(app, point);
    let distance = along.clamp(-half_length, half_length);
    Point::new(
        center.x + direction.x * distance + normal.x * half_width * edge,
        center.y + direction.y * distance + normal.y * half_width * edge,
    )
}

fn ruler_rotation_handle(app: &PaperCraftApp) -> Point {
    let (center, _, normal, _, half_width) = ruler_geometry(app);
    let offset = half_width + 24.0 / f64::from(app.view.zoom.max(0.05));
    Point::new(center.x - normal.x * offset, center.y - normal.y * offset)
}

pub(crate) fn clamp_ruler_center(app: &PaperCraftApp, point: Point) -> Point {
    let width = f64::from(app.session.doc.width);
    let height = f64::from(app.session.doc.height);
    let x = if point.x.is_finite() {
        point.x.clamp(0.0, width)
    } else {
        width * 0.5
    };
    let y = if point.y.is_finite() {
        point.y.clamp(0.0, height)
    } else {
        height * 0.5
    };
    Point::new(x, y)
}

fn to_stroke_sample(
    app: &PaperCraftApp,
    screen_pos: Pos2,
    xf: Affine2,
    force: Option<f32>,
    sub: (usize, usize),
) -> StrokeSample {
    let mut page_pt = xf.to_page(Point::new(f64::from(screen_pos.x), f64::from(screen_pos.y)));
    if let Some(edge) = app.view.ruler_stroke_edge {
        page_pt = ruler_project_point(app, page_pt, edge);
    }
    let fallback_pressure = normalized_touch_fallback(force);
    let s = app.stylus.sample();
    // Use per-event Touch force verbatim when no separate OS tablet packet stream is active so
    // ignored palm/pointer events never skew Touch pressure interpolation.
    let pressure = if force.is_some() && !app.stylus.has_hardware_samples() {
        fallback_pressure
    } else {
        s.map_or(fallback_pressure, |v| v.pressure)
    };
    let tilt_x = s.map_or(0.0, |v| v.tilt_x);
    let tilt_y = s.map_or(0.0, |v| v.tilt_y);
    let rotation = s.map_or(0.0, |v| v.rotation);
    let sub_offset_ms = (sub.0 as f64) * (4.0 / sub.1.max(1) as f64);
    let time_ms = s
        .and_then(|v| v.time_ms)
        .unwrap_or(app.stylus.clock_ms + sub_offset_ms);

    StrokeSample {
        x: page_pt.x,
        y: page_pt.y,
        pressure,
        tilt_x,
        tilt_y,
        rotation,
        time_ms,
    }
    .sanitized()
}

fn push_laser_sample(app: &mut PaperCraftApp, point: Point, now_s: f64, stroke_break: bool) {
    if !point.x.is_finite() || !point.y.is_finite() || !now_s.is_finite() {
        return;
    }
    if !app.view.laser_trail_mode {
        app.view.laser_points.clear();
        app.view.laser_points.push(crate::LaserPoint {
            x: point.x,
            y: point.y,
            time_s: now_s,
            stroke_break: true,
        });
        return;
    }
    if !stroke_break
        && let Some(prev) = app.view.laser_points.last()
        && !prev.stroke_break
        && (point.x - prev.x).hypot(point.y - prev.y) < 1.25
    {
        return;
    }
    if app.view.laser_points.len() >= 240 {
        app.view.laser_points.remove(0);
    }
    app.view.laser_points.push(crate::LaserPoint {
        x: point.x,
        y: point.y,
        time_s: now_s,
        stroke_break,
    });
}

fn begin_stroke_sample(
    app: &mut PaperCraftApp,
    pos: Pos2,
    xf: Affine2,
    force: Option<f32>,
    cursor: &mut SampleCursor,
    now_s: f64,
    is_pen: bool,
) {
    cancel_camera_glide(app);
    note_live_action_origin(app, pos, now_s, is_pen);
    app.view.ruler_stroke_edge = if matches!(app.session.active_tool, ToolKind::Pen(_)) {
        let point = xf.to_page(Point::new(f64::from(pos.x), f64::from(pos.y)));
        ruler_edge_for_point(app, point)
    } else {
        None
    };
    if app.view.ruler_stroke_edge.is_some() {
        app.session.straight_line_hold = true;
    }
    app.stylus.select(cursor.idx, cursor.total);
    let sample = to_stroke_sample(app, pos, xf, force, (cursor.idx, cursor.total));
    app.stylus.clear_selection();
    cursor.idx += 1;
    app.view.straighten_reference_point = Some(sample.point());
    app.view.straighten_candidate_since_s = None;
    match app.session.active_tool {
        ToolKind::Pen(_) => {
            app.session.begin_live_stroke(sample);
            if app.view.ruler_stroke_edge.is_none()
                && app
                    .session
                    .live_stroke
                    .as_ref()
                    .is_some_and(papercraft_engine::LiveStroke::is_single_straight_line)
            {
                app.view.constraint_arm_touch_seq = Some(app.stylus.frame_start_contact_seq());
            }
        }
        ToolKind::Eraser => app.session.begin_live_eraser(sample.point()),
        ToolKind::LaserPointer => {
            if app.view.pre_drag_laser_len.is_none() {
                app.view.pre_drag_laser_len = Some(app.view.laser_points.len());
            }
            push_laser_sample(app, sample.point(), now_s, true);
        }
        ToolKind::Select => {}
    }
}

fn update_stroke_sample(
    app: &mut PaperCraftApp,
    pos: Pos2,
    xf: Affine2,
    force: Option<f32>,
    cursor: &mut SampleCursor,
    now_s: f64,
) {
    app.stylus.select(cursor.idx, cursor.total);
    let sample = to_stroke_sample(app, pos, xf, force, (cursor.idx, cursor.total));
    app.stylus.clear_selection();
    cursor.idx += 1;
    let draw_and_hold_settled = app.session.live_stroke.as_ref().is_some_and(|live| {
        live.recognized_shape.is_some()
            || live.straight_line_locked
            || app.session.is_straight_line_active(live.pen.kind)
    });
    if draw_and_hold_settled {
        app.view.straighten_candidate_since_s = None;
    } else {
        let movement_threshold = 2.0 / xf.scale.abs().max(0.01);
        if let Some(reference) = app.view.straighten_reference_point
            && reference.distance(sample.point()) >= movement_threshold
        {
            app.view.straighten_reference_point = Some(sample.point());
            app.view.straighten_candidate_since_s = Some(now_s);
        }
    }
    match app.session.active_tool {
        ToolKind::Pen(_) => app.session.update_live_stroke_deferred(sample),
        ToolKind::Eraser => app.session.update_live_eraser(sample.point()),
        ToolKind::LaserPointer => push_laser_sample(app, sample.point(), now_s, false),
        ToolKind::Select => {}
    }
}

fn active_last_page_pos(app: &PaperCraftApp) -> Option<Point> {
    match app.session.active_tool {
        ToolKind::Pen(_) => app
            .session
            .live_stroke
            .as_ref()
            .and_then(|s| s.raw_points.last().copied())
            .map(StrokeSample::point),
        ToolKind::Eraser => app
            .session
            .live_eraser
            .as_ref()
            .and_then(|e| e.path.last().map(|(pt, _)| *pt)),
        ToolKind::LaserPointer => app.view.laser_points.last().map(|p| Point::new(p.x, p.y)),
        ToolKind::Select => None,
    }
}

fn last_live_distance_sq(app: &PaperCraftApp, screen_pos: Pos2, xf: Affine2) -> f64 {
    let page_pt = xf.to_page(Point::new(f64::from(screen_pos.x), f64::from(screen_pos.y)));
    let prev = active_last_page_pos(app);
    prev.map_or(f64::MAX, |p| {
        let dx = page_pt.x - p.x;
        let dy = page_pt.y - p.y;
        dx * dx + dy * dy
    })
}

fn pointer_pos_matches_touch(pointer_pos: Pos2, touch_pos: Pos2) -> bool {
    pointer_pos.x.is_finite()
        && pointer_pos.y.is_finite()
        && touch_pos.x.is_finite()
        && touch_pos.y.is_finite()
        && (pointer_pos - touch_pos).length_sq() <= 4.0
}

fn scan_paired_pointer_press<'a>(
    iter: impl Iterator<Item = &'a egui::Event>,
    touch_pos: Pos2,
) -> bool {
    for ev in iter {
        match ev {
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                ..
            } if pointer_pos_matches_touch(*pos, touch_pos) => return true,
            egui::Event::Touch {
                phase: egui::TouchPhase::Start | egui::TouchPhase::End | egui::TouchPhase::Cancel,
                ..
            }
            | egui::Event::PointerButton {
                button: egui::PointerButton::Primary,
                pressed: false,
                ..
            } => return false,
            _ => {}
        }
    }
    false
}

fn touch_start_has_paired_pointer(events: &[egui::Event], start_idx: usize) -> bool {
    let Some(&egui::Event::Touch { pos: touch_pos, .. }) = events.get(start_idx) else {
        return false;
    };
    let after = events
        .get(start_idx + 1..)
        .is_some_and(|tail| scan_paired_pointer_press(tail.iter(), touch_pos));
    let before = events
        .get(..start_idx)
        .is_some_and(|head| scan_paired_pointer_press(head.iter().rev(), touch_pos));
    after || before
}

fn is_non_pen_touch_for_drawing(
    app: &PaperCraftApp,
    id: egui::TouchId,
    force: Option<f32>,
) -> bool {
    app.session.prefs.stylus_only_drawing && !app.stylus.is_pen_touch(id, force)
}

fn scan_paired_touch_start<'a>(
    iter: impl Iterator<Item = &'a egui::Event>,
    press_pos: Pos2,
) -> Option<(egui::TouchId, Option<f32>)> {
    for ev in iter.take(4) {
        if let egui::Event::Touch {
            id,
            phase: egui::TouchPhase::Start,
            pos,
            force,
            ..
        } = *ev
            && pointer_pos_matches_touch(press_pos, pos)
        {
            return Some((id, force));
        }
    }
    None
}

fn pointer_press_is_hover_phantom(app: &PaperCraftApp) -> bool {
    app.stylus.is_pen_hovering_without_contact()
        && app.stylus.pointer_device_kind() != crate::stylus::PointerDeviceKind::Mouse
        && !app.stylus.has_synthetic_contact()
}

fn pointer_press_is_blocked_touch(
    app: &PaperCraftApp,
    events: &[egui::Event],
    press_idx: usize,
    press_pos: Pos2,
) -> bool {
    if pointer_press_is_hover_phantom(app) {
        return true;
    }
    if !app.session.prefs.stylus_only_drawing {
        return false;
    }
    if app.stylus.is_touch_pointer_blocked_for_drawing()
        || app.stylus.has_emulated_non_pen_press_near(press_pos)
    {
        return true;
    }
    let after = events
        .get(press_idx + 1..)
        .and_then(|tail| scan_paired_touch_start(tail.iter(), press_pos));
    let before = events
        .get(..press_idx)
        .and_then(|head| scan_paired_touch_start(head.iter().rev(), press_pos));
    after
        .or(before)
        .is_some_and(|(id, force)| !app.stylus.is_pen_touch(id, force))
}

fn touch_start_claims_stroke(
    app: &PaperCraftApp,
    events: &[egui::Event],
    start_idx: usize,
    id: egui::TouchId,
    force: Option<f32>,
) -> bool {
    !app.stylus.is_ignored_touch(id)
        && !is_non_pen_touch_for_drawing(app, id, force)
        && (force.is_some() || !touch_start_has_paired_pointer(events, start_idx))
}

fn pointer_press_superseded_by_following_touch(
    app: &PaperCraftApp,
    events: &[egui::Event],
    press_idx: usize,
    press_pos: Pos2,
) -> bool {
    for (offset, ev) in events.iter().skip(press_idx + 1).enumerate() {
        let touch_idx = press_idx + 1 + offset;
        match *ev {
            egui::Event::Touch {
                id,
                phase: egui::TouchPhase::Start,
                pos,
                force,
                ..
            } => {
                if pointer_pos_matches_touch(press_pos, pos) {
                    return app.stylus.is_ignored_touch(id)
                        || touch_start_claims_stroke(app, events, touch_idx, id, force);
                }
                return false;
            }
            egui::Event::Touch {
                phase: egui::TouchPhase::End | egui::TouchPhase::Cancel,
                ..
            }
            | egui::Event::PointerButton {
                button: egui::PointerButton::Primary,
                ..
            } => return false,
            _ => {}
        }
    }
    false
}

fn batch_has_touch_activity(events: &[egui::Event], target: egui::TouchId) -> bool {
    events.iter().any(|ev| {
        matches!(
            ev,
            egui::Event::Touch {
                id,
                phase: egui::TouchPhase::Start | egui::TouchPhase::Move,
                ..
            } if *id == target
        )
    })
}

fn single_live_start_page_pos(app: &PaperCraftApp) -> Option<Point> {
    match app.session.active_tool {
        ToolKind::Pen(_) => app.session.live_stroke.as_ref().and_then(|s| {
            (s.raw_points.len() == 1)
                .then(|| s.raw_points.first().copied().map(StrokeSample::point))
                .flatten()
        }),
        ToolKind::Eraser => app.session.live_eraser.as_ref().and_then(|e| {
            (e.path.len() == 1)
                .then(|| e.path.first().map(|(pt, _)| *pt))
                .flatten()
        }),
        ToolKind::LaserPointer => (app.view.laser_points.len() == 1)
            .then(|| app.view.laser_points.first().map(|p| Point::new(p.x, p.y)))
            .flatten(),
        ToolKind::Select => None,
    }
}

/// True when an unmoved 1-sample pointer stroke is immediately followed by a touch contact at
/// the same screen position (for example, when a browser splits emulated pointer press and
/// touch start across consecutive frames).
fn should_replace_unmoved_pointer_stroke(
    app: &PaperCraftApp,
    touch_pos: Pos2,
    xf: Affine2,
) -> bool {
    if !app.view.active_pointer_stroke
        || app.view.active_touch_id.is_some()
        || !touch_pos.x.is_finite()
        || !touch_pos.y.is_finite()
    {
        return false;
    }
    let Some(start_page) = single_live_start_page_pos(app) else {
        return false;
    };
    let start_screen = xf.to_screen(start_page);
    if !start_screen.x.is_finite() || !start_screen.y.is_finite() {
        return false;
    }
    let dx = f64::from(touch_pos.x) - start_screen.x;
    let dy = f64::from(touch_pos.y) - start_screen.y;
    dx * dx + dy * dy <= 16.0
}

struct DrawingEventCounter {
    touch_id: Option<egui::TouchId>,
    pointer_active: bool,
    has_live: bool,
    saw_touch_start: bool,
    last_page_pos: Option<Point>,
    count: usize,
}

impl DrawingEventCounter {
    fn step_touch(
        &mut self,
        app: &PaperCraftApp,
        ctx: &DrawingEventCtx<'_>,
        idx: usize,
        touch: (egui::TouchId, egui::TouchPhase, Pos2, Option<f32>),
    ) {
        let (id, phase, pos, force) = touch;
        let page_pt = ctx
            .xf
            .to_page(Point::new(f64::from(pos.x), f64::from(pos.y)));
        match phase {
            egui::TouchPhase::Start => {
                self.saw_touch_start = true;
                if touch_start_claims_stroke(app, ctx.events, idx, id, force)
                    && can_start_on_canvas(app, ctx.ui, ctx.resp, pos)
                {
                    self.touch_id = Some(id);
                    self.pointer_active = false;
                    self.has_live = true;
                    self.last_page_pos = Some(page_pt);
                    self.count += 1;
                }
            }
            egui::TouchPhase::Move => {
                if self.touch_id == Some(id) && self.has_live {
                    self.last_page_pos = Some(page_pt);
                    self.count += 1;
                }
            }
            egui::TouchPhase::End => {
                if self.touch_id == Some(id) {
                    let moved_enough = self.last_page_pos.is_none_or(|p| {
                        let dx = page_pt.x - p.x;
                        let dy = page_pt.y - p.y;
                        dx * dx + dy * dy >= 0.0625
                    });
                    if self.has_live && moved_enough {
                        self.count += 1;
                    }
                    self.clear();
                }
            }
            egui::TouchPhase::Cancel => {
                if self.touch_id == Some(id)
                    || (self.touch_id.is_none() && self.pointer_active && ctx.has_pointer_gone)
                {
                    self.clear();
                }
            }
        }
    }

    fn step_pointer_press(
        &mut self,
        app: &PaperCraftApp,
        ctx: &DrawingEventCtx<'_>,
        idx: usize,
        pos: Pos2,
    ) {
        if pointer_press_is_blocked_touch(app, ctx.events, idx, pos)
            || pointer_press_superseded_by_following_touch(app, ctx.events, idx, pos)
        {
            return;
        }
        let touch_device_active =
            app.stylus.pointer_device_kind() == crate::stylus::PointerDeviceKind::Touch;
        if let Some(active_id) = self.touch_id {
            if self.saw_touch_start
                || batch_has_touch_activity(ctx.events, active_id)
                || (touch_device_active && ctx.ui.input(|i| i.any_touches()))
            {
                return;
            }
            self.touch_id = None;
        }
        if touch_device_active && self.pointer_active && self.has_live {
            self.clear();
            return;
        }
        if can_start_on_canvas(app, ctx.ui, ctx.resp, pos) {
            self.pointer_active = true;
            self.touch_id = None;
            self.has_live = true;
            self.last_page_pos = Some(
                ctx.xf
                    .to_page(Point::new(f64::from(pos.x), f64::from(pos.y))),
            );
            self.count += 1;
        }
    }

    fn clear(&mut self) {
        self.touch_id = None;
        self.pointer_active = false;
        self.has_live = false;
        self.last_page_pos = None;
    }
}

/// Counts only the input events that will actually emit a sample into `cursor`,
/// preventing paired mouse-emulation or hover moves from skewing `Stylus::select`.
fn count_drawing_events(app: &PaperCraftApp, ctx: &DrawingEventCtx<'_>) -> usize {
    let mut sim = DrawingEventCounter {
        touch_id: app.view.active_touch_id,
        pointer_active: app.view.active_pointer_stroke,
        has_live: has_active_live(app),
        saw_touch_start: false,
        last_page_pos: active_last_page_pos(app),
        count: 0,
    };

    for (idx, ev) in ctx.events.iter().enumerate() {
        match *ev {
            egui::Event::Touch {
                id,
                phase,
                pos,
                force,
                ..
            } => sim.step_touch(app, ctx, idx, (id, phase, pos, force)),
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                ..
            } => sim.step_pointer_press(app, ctx, idx, pos),
            egui::Event::PointerMoved(pos) => {
                if sim.touch_id.is_none() && sim.pointer_active && sim.has_live {
                    sim.last_page_pos = Some(
                        ctx.xf
                            .to_page(Point::new(f64::from(pos.x), f64::from(pos.y))),
                    );
                    sim.count += 1;
                }
            }
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                ..
            } if sim.touch_id.is_none() && sim.pointer_active => {
                let page_pt = ctx
                    .xf
                    .to_page(Point::new(f64::from(pos.x), f64::from(pos.y)));
                let moved_enough = sim.last_page_pos.is_none_or(|previous| {
                    let dx = page_pt.x - previous.x;
                    let dy = page_pt.y - previous.y;
                    dx * dx + dy * dy >= 0.0625
                });
                if sim.has_live && moved_enough {
                    sim.count += 1;
                }
                sim.clear();
            }
            _ => {}
        }
    }

    sim.count.max(1)
}

struct DrawingEventCtx<'a> {
    ui: &'a egui::Ui,
    resp: &'a egui::Response,
    events: &'a [egui::Event],
    xf: Affine2,
    has_pointer_gone: bool,
    now_s: f64,
}

fn handle_touch_canvas_event(
    app: &mut PaperCraftApp,
    ctx: &DrawingEventCtx<'_>,
    idx: usize,
    cursor: &mut SampleCursor,
) {
    let Some(&egui::Event::Touch {
        id,
        phase,
        pos,
        force,
        ..
    }) = ctx.events.get(idx)
    else {
        return;
    };

    match phase {
        egui::TouchPhase::Start => {
            let secondary_modifier_start = app.view.touch_constraint_active
                && has_active_live(app)
                && app.view.active_touch_id != Some(id);
            if !secondary_modifier_start
                && touch_start_claims_stroke(app, ctx.events, idx, id, force)
                && can_start_on_canvas(app, ctx.ui, ctx.resp, pos)
            {
                if has_active_live(app) {
                    if should_replace_unmoved_pointer_stroke(app, pos, ctx.xf) {
                        cancel_active_stroke(app);
                    } else {
                        finish_active_stroke(app);
                    }
                }
                app.view.active_touch_id = Some(id);
                app.view.active_pointer_stroke = false;
                let is_pen = app.stylus.is_pen_touch(id, force);
                begin_stroke_sample(app, pos, ctx.xf, force, cursor, ctx.now_s, is_pen);
            }
        }
        egui::TouchPhase::Move => {
            if app.view.active_touch_id == Some(id) && has_active_live(app) {
                update_stroke_sample(app, pos, ctx.xf, force, cursor, ctx.now_s);
            }
        }
        egui::TouchPhase::End => {
            if app.view.active_touch_id == Some(id) {
                if has_active_live(app) && last_live_distance_sq(app, pos, ctx.xf) >= 0.0625 {
                    update_stroke_sample(app, pos, ctx.xf, force, cursor, ctx.now_s);
                }
                evaluate_draw_and_hold(app, ctx.ui, ctx.now_s);
                finish_active_stroke(app);
            }
        }
        egui::TouchPhase::Cancel => {
            if app.view.active_touch_id == Some(id)
                || (app.view.active_touch_id.is_none()
                    && app.view.active_pointer_stroke
                    && ctx.has_pointer_gone)
            {
                finish_active_stroke(app);
            }
        }
    }
}

fn handle_pointer_canvas_event(
    app: &mut PaperCraftApp,
    ctx: &DrawingEventCtx<'_>,
    idx: usize,
    cursor: &mut SampleCursor,
    saw_touch_start: bool,
) {
    let Some(ev) = ctx.events.get(idx) else {
        return;
    };
    match ev {
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            ..
        } => {
            if pointer_press_is_blocked_touch(app, ctx.events, idx, *pos)
                || pointer_press_superseded_by_following_touch(app, ctx.events, idx, *pos)
            {
                return;
            }
            let touch_device_active =
                app.stylus.pointer_device_kind() == crate::stylus::PointerDeviceKind::Touch;
            if let Some(active_id) = app.view.active_touch_id {
                if saw_touch_start
                    || batch_has_touch_activity(ctx.events, active_id)
                    || (touch_device_active && ctx.ui.input(|i| i.any_touches()))
                {
                    return;
                }
                finish_active_stroke(app);
            }
            if touch_device_active && app.view.active_pointer_stroke && has_active_live(app) {
                cancel_active_stroke(app);
                return;
            }
            if can_start_on_canvas(app, ctx.ui, ctx.resp, *pos) {
                if has_active_live(app) {
                    finish_active_stroke(app);
                }
                app.view.active_pointer_stroke = true;
                app.view.active_touch_id = None;
                let is_pen = app.stylus.is_pen_in_proximity();
                begin_stroke_sample(app, *pos, ctx.xf, None, cursor, ctx.now_s, is_pen);
            }
        }
        egui::Event::PointerMoved(pos) => {
            if app.view.active_touch_id.is_none()
                && app.view.active_pointer_stroke
                && has_active_live(app)
            {
                update_stroke_sample(app, *pos, ctx.xf, None, cursor, ctx.now_s);
            }
        }
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            ..
        } if app.view.active_touch_id.is_none() && app.view.active_pointer_stroke => {
            if has_active_live(app) && last_live_distance_sq(app, *pos, ctx.xf) >= 0.0625 {
                update_stroke_sample(app, *pos, ctx.xf, None, cursor, ctx.now_s);
            }
            evaluate_draw_and_hold(app, ctx.ui, ctx.now_s);
            finish_active_stroke(app);
        }
        _ => {}
    }
}

fn primary_canvas_press(app: &PaperCraftApp, events: &[egui::Event]) -> Option<Pos2> {
    let pointer_pos = if pointer_press_is_hover_phantom(app) {
        None
    } else {
        events.iter().find_map(|event| match event {
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                ..
            } => Some(*pos),
            _ => None,
        })
    };
    let touch_start = events
        .iter()
        .enumerate()
        .find_map(|(idx, event)| match event {
            egui::Event::Touch {
                id,
                phase: egui::TouchPhase::Start,
                pos,
                force,
                ..
            } => Some((idx, *id, *pos, force.is_some())),
            _ => None,
        });
    match touch_start {
        Some((idx, id, pos, has_force)) if !app.stylus.is_ignored_touch(id) => {
            if has_force || !touch_start_has_paired_pointer(events, idx) {
                Some(pos)
            } else {
                pointer_pos
            }
        }
        Some(_) => None,
        None => pointer_pos,
    }
}

fn find_text_item_at_screen_pos(
    app: &PaperCraftApp,
    painter: &egui::Painter,
    screen_pos: Pos2,
    xf: Affine2,
) -> Option<usize> {
    let mut best: Option<HitCandidate> = None;
    for (index, item) in app.session.doc.texts.iter().enumerate() {
        if let Some(cand) = text_hit_detail(app, painter, index, item, screen_pos, xf)
            && best.is_none_or(|cur| is_better_hit(&cand, &cur))
        {
            best = Some(cand);
        }
    }
    match best.map(|b| b.object) {
        Some(SelectedObject::Text(index)) => Some(index),
        _ => None,
    }
}

pub(crate) fn start_editing_text_item(app: &mut PaperCraftApp, index: usize, item: &TextItem) {
    let item = item.sanitized();
    let primary_link = item.primary_link_url().unwrap_or_default();
    app.view.text_insert_position = [item.x, item.y];
    app.view.text_draft = item.text.clone();
    app.view.text_prev_draft = item.text;
    app.view.text_spans_draft = item.spans;
    app.view.text_alignment_draft = item.alignment;
    app.view.text_selection_bytes = None;
    app.view.text_selection_needs_restore = false;
    app.view.text_editor_page_size = None;
    app.view.text_edit_index = Some(index);
    app.view.text_size_draft = item.size;
    app.view.text_color_draft = item.color;
    app.view.text_font_draft = item.font;
    app.view.text_line_spacing_draft = item.line_spacing;
    app.view.text_letter_spacing_draft = item.letter_spacing;
    app.view.text_max_width_draft = item.max_width;
    app.view.text_link_draft = item.link_url;
    app.view.text_link_input = primary_link;
    app.view.text_link_editor_open = false;
    app.view.text_insert_error = None;
    app.view.text_editing = true;
    app.view.text_editor_needs_focus = true;
    app.view.text_style_open = false;
    app.view.motion.math_render_reveal = None;
    reset_text_draft_tracking(&mut app.view);
    app.view.clear_selection();
}

fn is_mixed_prose_with_math(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() || !papercraft_engine::text_has_mixed_math_delimiters(trimmed) {
        return false;
    }
    if papercraft_engine::strip_math_delimiters(trimmed)
        .1
        .is_some()
    {
        return false;
    }
    papercraft_engine::scan_mixed_math_segments(trimmed)
        .iter()
        .any(|seg| seg.kind != papercraft_engine::MixedMathSegmentKind::PlainText)
}

fn editable_text_source_for_math(math: &papercraft_doc::MathEquation) -> String {
    if is_mixed_prose_with_math(&math.latex) {
        return math.latex.clone();
    }
    let (inner, explicit_disp) = papercraft_engine::strip_math_delimiters(&math.latex);
    if explicit_disp.is_some() {
        return math.latex.trim().to_string();
    }
    if math.display_mode {
        format!("$${inner}$$")
    } else {
        format!("${inner}$")
    }
}

fn matched_text_size_for_math_image(
    image: &papercraft_doc::PageImage,
    math: &papercraft_doc::MathEquation,
    is_mixed: bool,
) -> f32 {
    let intrinsic_w = papercraft_engine::render_math_equation_cached(
        &math.latex,
        math.color.sanitized(),
        math.display_mode,
    )
    .map(|r| r.intrinsic_width)
    .unwrap_or_else(|_| f64::from(image.pixel_width.max(1)));
    papercraft_engine::matching_text_size_for_math_scale(
        image.width,
        intrinsic_w,
        math.display_mode,
        is_mixed,
    )
}

/// Converts the math equation image at `index` into an editable normal `TextItem` and opens the
/// inline canvas text editor directly so double-clicking or clicking Edit edits normal text.
pub(crate) fn edit_math_image_as_text(app: &mut PaperCraftApp, index: usize) -> bool {
    if app.session.is_read_only() {
        return false;
    }
    let Some(image) = app
        .session
        .doc
        .images
        .get(index)
        .map(|im| im.as_ref().sanitized())
    else {
        return false;
    };
    let Some(math) = image.math_equation().cloned() else {
        return false;
    };
    let text = editable_text_source_for_math(&math);
    let is_mixed = is_mixed_prose_with_math(&text);
    let size = matched_text_size_for_math_image(&image, &math, is_mixed);
    let line_spacing = if is_mixed {
        1.35_f32
    } else {
        papercraft_doc::DEFAULT_TEXT_LINE_SPACING
    };
    let mut payload = serde_json::json!({
        "text": text,
        "x": image.x,
        "y": image.y,
        "angle_degrees": image.angle_degrees,
        "color": math.color.sanitized(),
        "size": size,
        "line_spacing": line_spacing,
        "replace_image_index": index,
    });
    let remaining_page_w = f64::from(papercraft_doc::text_max_page_width(
        app.session.doc.width,
        image.x,
    ));
    if is_mixed || image.width > remaining_page_w {
        let max_w = (image.width as f32).clamp(
            papercraft_doc::MIN_TEXT_BOX_WIDTH,
            papercraft_doc::MAX_TEXT_BOX_WIDTH,
        );
        payload["max_width"] = serde_json::json!(max_w);
    }
    match app.session.execute("text.insert", &payload) {
        Ok(result) => {
            app.view.active_modal = None;
            app.view.selection_drag = None;
            app.view.text_insert_mode = false;
            app.image_textures.clear();
            let Some(text_idx) = result["textIndex"]
                .as_u64()
                .and_then(|idx| usize::try_from(idx).ok())
            else {
                return false;
            };
            let Some(item) = app.session.doc.texts.get(text_idx).cloned() else {
                return false;
            };
            start_editing_text_item(app, text_idx, &item);
            true
        }
        Err(_) => false,
    }
}

fn active_inline_text_editor_rect(app: &PaperCraftApp, xf: Affine2, avail: Rect) -> Option<Rect> {
    if !app.view.text_editing {
        return None;
    }
    let safe_zoom = app.view.zoom.max(0.05);
    let screen = xf.to_screen(Point::new(
        app.view.text_insert_position[0],
        app.view.text_insert_position[1],
    ));
    let origin = pos2(screen.x as f32, screen.y as f32);
    let (w, h) = match app.view.text_editor_page_size {
        Some([pw, ph]) if pw.is_finite() && ph.is_finite() => {
            ((pw * safe_zoom).max(24.0), (ph * safe_zoom).max(16.0))
        }
        _ => {
            let max_w = match app.view.text_max_width_draft {
                Some(w) => w.clamp(
                    papercraft_doc::MIN_TEXT_BOX_WIDTH,
                    papercraft_doc::MAX_TEXT_BOX_WIDTH,
                ),
                None => papercraft_doc::text_max_page_width(
                    app.session.doc.width,
                    app.view.text_insert_position[0],
                ),
            };
            (
                (max_w * safe_zoom).max(48.0),
                (app.view.text_size_draft * app.view.text_line_spacing_draft * safe_zoom).max(24.0),
            )
        }
    };
    let clipped = Rect::from_min_size(origin, Vec2::new(w, h))
        .expand(4.0)
        .intersect(avail);
    (clipped.width() > 0.0 && clipped.height() > 0.0).then_some(clipped)
}

fn handle_text_canvas_press(
    app: &mut PaperCraftApp,
    ui: &egui::Ui,
    resp: &egui::Response,
    screen_pos: Pos2,
) {
    if !can_start_on_canvas(app, ui, resp, screen_pos) {
        return;
    }
    if has_active_live(app) {
        finish_active_stroke(app);
    }
    let xf = page_affine(app);
    if ui.input(|i| i.modifiers.command)
        && let Some(url) = link_at_screen_pos(app, &ui.painter_at(resp.rect), screen_pos, xf)
    {
        let _ = crate::open_external_url(app, ui.ctx(), &url);
        return;
    }
    if app.view.text_editing
        && active_inline_text_editor_rect(app, xf, resp.rect)
            .is_some_and(|r| r.contains(screen_pos))
    {
        return;
    }
    if !app.view.text_editing
        && let Some((index, paragraph_index)) =
            checkbox_at_screen_pos(app, &ui.painter_at(resp.rect), screen_pos, xf)
    {
        let _ = app.session.execute(
            "text.toggleCheckbox",
            &serde_json::json!({ "index": index, "paragraph_index": paragraph_index }),
        );
        return;
    }
    if app.view.text_editing {
        commit_inline_text(app);
        app.view.text_insert_mode = false;
        app.view.clear_selection();
        let _ = app
            .session
            .execute("tool.select", &serde_json::json!({ "tool": "Select" }));
        return;
    }
    if !app.view.text_insert_mode {
        return;
    }
    if let Some(index) =
        find_text_item_at_screen_pos(app, &ui.painter_at(resp.rect), screen_pos, xf)
        && let Some(item) = app.session.doc.texts.get(index).cloned()
    {
        start_editing_text_item(app, index, &item);
        app.view.text_insert_mode = false;
        app.view.clear_selection();
        let _ = app
            .session
            .execute("tool.select", &serde_json::json!({ "tool": "Select" }));
        return;
    }
    let page_pos = xf.to_page(Point::new(f64::from(screen_pos.x), f64::from(screen_pos.y)));
    if page_pos.is_finite() {
        app.view.last_canvas_page_pos = Some([page_pos.x, page_pos.y]);
        app.view.text_insert_position = [page_pos.x, page_pos.y];
        app.view.text_draft.clear();
        app.view.text_prev_draft.clear();
        app.view.text_spans_draft.clear();
        app.view.text_selection_bytes = None;
        app.view.text_selection_needs_restore = false;
        app.view.text_editor_page_size = None;
        app.view.text_edit_index = None;
        app.view.text_max_width_draft = None;
        app.view.text_link_draft = None;
        app.view.text_link_input.clear();
        app.view.text_link_editor_open = false;
        app.view.text_insert_error = None;
        app.view.text_insert_mode = false;
        app.view.text_editing = true;
        app.view.text_editor_needs_focus = true;
        reset_text_draft_tracking(&mut app.view);
        app.view.clear_selection();
        app.view.text_style_open = false;
        let _ = app
            .session
            .execute("tool.select", &serde_json::json!({ "tool": "Select" }));
    }
}

fn primary_press_is_pen(app: &PaperCraftApp, events: &[egui::Event]) -> bool {
    if app.stylus.is_pen_in_proximity() {
        return true;
    }
    events.iter().any(|ev| match *ev {
        egui::Event::Touch {
            id,
            phase: egui::TouchPhase::Start,
            force,
            ..
        } => app.stylus.is_pen_touch(id, force),
        _ => false,
    })
}

fn handle_drawing_input(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    resp: &egui::Response,
    suppress_single_finger: bool,
) {
    let (space_held, shift_held, focused, multi_touch_active, events, now_s) = ui.input(|i| {
        (
            i.key_down(egui::Key::Space),
            i.modifiers.shift,
            i.focused,
            i.multi_touch().is_some(),
            i.events.clone(),
            i.time,
        )
    });
    let ruler_active_stroke = app.view.ruler_stroke_edge.is_some();
    app.session.straight_line_hold = shift_held || ruler_active_stroke;
    app.session.set_straight_line_angle_snap(
        !ruler_active_stroke && (shift_held || app.view.touch_constraint_active),
    );

    if !has_active_live(app) {
        app.view.active_touch_id = None;
        app.view.active_pointer_stroke = false;
    }

    let pan_space = !app.view.text_editing && space_held;
    let stylus_pan_held = !app.view.text_editing && app.stylus.pan_held();
    let constraint_owns_multitouch = app.view.touch_constraint_active
        || eligible_secondary_constraint_drag(app, now_s, tap_slop_scale(ui.ctx())).is_some();
    let finger_multi_touch = !app.view.live_action_is_pen
        && !constraint_owns_multitouch
        && (multi_touch_active || suppress_single_finger);
    if !focused
        || pan_space
        || stylus_pan_held
        || app.view.pan_dragging
        || app.view.finger_pan_engaged
        || finger_multi_touch
    {
        clear_ruler_drag(app);
        if app.view.shape_insert_mode {
            app.view.clear_shape_drag();
        }
        if has_active_live(app) {
            let newborn_pinch = finger_multi_touch
                && (is_newborn_single_finger_action(app, now_s, None, tap_slop_scale(ui.ctx()))
                    || app
                        .session
                        .live_stroke
                        .as_ref()
                        .is_some_and(|s| s.raw_points.len() <= 5));
            if newborn_pinch {
                cancel_active_stroke(app);
            } else {
                finish_active_stroke(app);
            }
        }
        return;
    }

    if app.session.is_read_only() {
        clear_ruler_drag(app);
        app.view.ruler_active = false;
        app.view.text_insert_mode = false;
        app.view.text_editing = false;
        app.view.shape_insert_mode = false;
        app.view.clear_shape_drag();
        app.view.clear_selection();
        app.session.cancel_live_stroke();
        app.session.cancel_live_eraser();
        if app.session.active_tool != ToolKind::LaserPointer {
            if has_active_live(app) {
                cancel_active_stroke(app);
            }
            if resp.clicked()
                && !app.view.pan_dragging
                && let Some(screen_pos) = resp.interact_pointer_pos()
                && can_start_on_canvas(app, ui, resp, screen_pos)
                && let Some(url) =
                    link_at_screen_pos(app, &ui.painter_at(resp.rect), screen_pos, page_affine(app))
            {
                let _ = crate::open_external_url(app, ui.ctx(), &url);
            }
            return;
        }
    }

    if app.view.text_editing || app.view.text_insert_mode {
        if has_active_live(app) {
            finish_active_stroke(app);
        }
        if let Some(screen_pos) = primary_canvas_press(app, &events) {
            let was_editing = app.view.text_editing;
            let prev_selection = app.view.selected_objects.clone();
            handle_text_canvas_press(app, ui, resp, screen_pos);
            if !was_editing && app.view.text_editing {
                let is_pen = primary_press_is_pen(app, &events);
                app.view.pre_drag_selection = Some(prev_selection);
                note_live_action_origin(app, screen_pos, now_s, is_pen);
                if !is_pen {
                    app.view.tap_gesture.note_touch_opened_inline_text();
                }
            }
        }
        return;
    }

    if app.view.shape_insert_mode {
        handle_shape_input(app, ui, resp, &events);
        return;
    }

    if app.session.active_tool == ToolKind::Select {
        if has_active_live(app) {
            finish_active_stroke(app);
        }
        handle_selection_input(app, ui, resp, &events);
        return;
    }

    if app.view.ruler_active && handle_ruler_input(app, ui, resp, &events) {
        return;
    }

    let ctx = DrawingEventCtx {
        ui,
        resp,
        events: &events,
        xf: page_affine(app),
        has_pointer_gone: events.iter().any(|e| matches!(e, egui::Event::PointerGone)),
        now_s,
    };
    let mut cursor = SampleCursor {
        idx: 0,
        total: count_drawing_events(app, &ctx),
    };
    let mut saw_touch_start = false;

    for (idx, ev) in events.iter().enumerate() {
        match ev {
            egui::Event::Touch { phase, .. } => {
                if *phase == egui::TouchPhase::Start {
                    saw_touch_start = true;
                }
                handle_touch_canvas_event(app, &ctx, idx, &mut cursor);
            }
            egui::Event::PointerButton { .. } | egui::Event::PointerMoved(_) => {
                handle_pointer_canvas_event(app, &ctx, idx, &mut cursor, saw_touch_start);
            }
            _ => {}
        }
    }
    app.session.refresh_live_stroke_preview();
    evaluate_draw_and_hold(app, ui, now_s);
}

fn evaluate_draw_and_hold(app: &mut PaperCraftApp, ui: &egui::Ui, now_s: f64) {
    if !app.session.prefs.draw_and_hold_enabled
        || !now_s.is_finite()
        || app.session.live_stroke.is_none()
    {
        return;
    }
    let already_settled = app.session.live_stroke.as_ref().is_some_and(|live| {
        live.recognized_shape.is_some()
            || live.straight_line_locked
            || live.straight_line
            || app.session.is_straight_line_active(live.pen.kind)
    });
    if already_settled {
        app.view.straighten_candidate_since_s = None;
        return;
    }
    let Some(since_s) = app.view.straighten_candidate_since_s else {
        return;
    };
    let delay_ms = papercraft_doc::UserStudioConfig::sanitize_draw_and_hold_delay_ms(
        app.session.prefs.draw_and_hold_delay_ms,
    );
    let shape_delay_s = f64::from(delay_ms) / 1000.0;
    let line_delay_s = shape_delay_s + 0.28;
    let held_s = now_s - since_s;
    let has_scribble_plan = app
        .session
        .live_stroke
        .as_ref()
        .is_some_and(|live| live.scribble_erase_plan.is_some());
    if held_s >= shape_delay_s && app.session.lock_live_stroke_recognized_shape() {
        app.view.straighten_candidate_since_s = None;
        ui.ctx().request_repaint();
    } else if held_s >= shape_delay_s && has_scribble_plan {
        app.view.straighten_candidate_since_s = None;
    } else if !has_scribble_plan
        && held_s >= line_delay_s
        && app.session.lock_live_stroke_straight()
    {
        if app
            .session
            .live_stroke
            .as_ref()
            .is_some_and(papercraft_engine::LiveStroke::is_locked_single_straight_line)
        {
            app.view.constraint_arm_touch_seq = Some(app.stylus.current_contact_seq());
        }
        app.view.straighten_candidate_since_s = None;
        ui.ctx().request_repaint();
    } else if held_s < line_delay_s + 0.05 {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(55));
    }
}

fn handle_shape_input(
    app: &mut PaperCraftApp,
    ui: &egui::Ui,
    resp: &egui::Response,
    events: &[egui::Event],
) {
    let (focused, space_held, modifiers) =
        ui.input(|i| (i.focused, i.key_down(egui::Key::Space), i.modifiers));
    let stylus_pan_held = !app.view.text_editing && app.stylus.pan_held();
    if !focused
        || space_held
        || stylus_pan_held
        || app.view.pan_dragging
        || app.view.finger_pan_engaged
    {
        app.view.clear_shape_drag();
        if has_active_live(app) {
            finish_active_stroke(app);
        }
        return;
    }

    let pointer_start = events
        .iter()
        .enumerate()
        .find_map(|(idx, event)| match event {
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                ..
            } if !pointer_press_is_blocked_touch(app, events, idx, *pos) => Some(*pos),
            _ => None,
        });
    let touch_start = events
        .iter()
        .enumerate()
        .find_map(|(idx, event)| match event {
            egui::Event::Touch {
                id,
                phase: egui::TouchPhase::Start,
                pos,
                force,
                ..
            } => Some((idx, *id, *pos, *force)),
            _ => None,
        });

    if app.view.shape_drag_start.is_none() {
        let start = match touch_start {
            Some((idx, id, pos, force))
                if !app.stylus.is_ignored_touch(id)
                    && !is_non_pen_touch_for_drawing(app, id, force) =>
            {
                let is_pen = app.stylus.is_pen_touch(id, force);
                if force.is_some() || !touch_start_has_paired_pointer(events, idx) {
                    Some((pos, Some(id), is_pen))
                } else {
                    pointer_start.map(|pointer| (pointer, None, is_pen))
                }
            }
            Some(_) => None,
            None => pointer_start.map(|pointer| (pointer, None, app.stylus.is_pen_in_proximity())),
        };
        if let Some((screen_pos, touch_id, is_pen)) = start
            && can_start_on_canvas(app, ui, resp, screen_pos)
        {
            let xf = page_affine(app);
            let page_pos = xf.to_page(Point::new(f64::from(screen_pos.x), f64::from(screen_pos.y)));
            if page_pos.is_finite() {
                if has_active_live(app) {
                    finish_active_stroke(app);
                }
                let raw_start = [page_pos.x, page_pos.y];
                let snap_grid = app.session.prefs.snap_to_grid;
                let snap_align = app.session.prefs.snap_to_alignment_guides;
                let snap_enabled = snap_grid || snap_align;
                let targets = if snap_align {
                    collect_alignment_targets(app, &ui.painter_at(resp.rect), xf, false)
                } else {
                    crate::snap::AlignmentTargets::default()
                };
                let mut start = raw_start;
                if snap_enabled && !modifiers.alt {
                    let grid = crate::snap::paper_snap_grid(&app.session.doc);
                    let snap_ctx = crate::snap::SnapContext {
                        grid: &grid,
                        targets: &targets,
                        snap_grid,
                        snap_align,
                        zoom: app.view.zoom,
                    };
                    let (snapped_start, start_guides) =
                        crate::snap::snap_point(raw_start, snap_ctx);
                    start = snapped_start;
                    app.view.active_snap_guides = start_guides;
                } else {
                    app.view.active_snap_guides.clear();
                }
                app.view.shape_snap_targets = if snap_enabled { Some(targets) } else { None };
                app.view.last_canvas_page_pos = Some(raw_start);
                app.view.shape_drag_start = Some(start);
                app.view.shape_drag_end = Some(raw_start);
                app.view.shape_drag_touch_id = touch_id;
                app.view.constraint_arm_touch_seq = Some(app.stylus.frame_start_contact_seq());
                note_live_action_origin(app, screen_pos, ui.input(|i| i.time), is_pen);
            }
        }
    }

    let Some(start) = app.view.shape_drag_start else {
        return;
    };
    let xf = page_affine(app);
    let end_pos = if let Some(active_touch) = app.view.shape_drag_touch_id {
        events.iter().find_map(|event| match event {
            egui::Event::Touch {
                id,
                phase: egui::TouchPhase::Move | egui::TouchPhase::End,
                pos,
                ..
            } if *id == active_touch => Some(*pos),
            _ => None,
        })
    } else {
        events.iter().rev().find_map(|event| match event {
            egui::Event::PointerMoved(pos) => Some(*pos),
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                ..
            } => Some(*pos),
            _ => None,
        })
    };
    if let Some(pos) = end_pos {
        let page = xf.to_page(Point::new(f64::from(pos.x), f64::from(pos.y)));
        if page.is_finite() {
            app.view.shape_drag_end = Some([page.x, page.y]);
        }
        ui.ctx().request_repaint();
    }

    let cancelled = events.iter().any(|event| match event {
        egui::Event::Touch {
            id,
            phase: egui::TouchPhase::Cancel,
            ..
        } => app.view.shape_drag_touch_id == Some(*id),
        egui::Event::PointerGone => app.view.shape_drag_touch_id.is_none(),
        _ => false,
    });
    if cancelled {
        app.view.clear_shape_drag();
        return;
    }

    let released = if let Some(active_touch) = app.view.shape_drag_touch_id {
        events.iter().any(|event| {
            matches!(
                event,
                egui::Event::Touch { id, phase: egui::TouchPhase::End, .. }
                    if *id == active_touch
            )
        })
    } else {
        events.iter().any(|event| {
            matches!(
                event,
                egui::Event::PointerButton {
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    ..
                }
            )
        })
    };
    if released {
        let raw_end = app.view.shape_drag_end.unwrap_or(start);
        let effective_modifiers = effective_shape_drag_modifiers(app, modifiers);
        let (start, end, _) =
            resolve_shape_drag_with_snap(app, start, raw_end, effective_modifiers);
        let border_color = crate::toolbar::effective_shape_insert_border(app)
            .unwrap_or(papercraft_color::Color::TRANSPARENT);
        let fill_color = crate::toolbar::effective_shape_insert_fill(app);
        let mut params = serde_json::json!({
            "kind": app.view.selected_shape_kind,
            "x1": start[0],
            "y1": start[1],
            "x2": end[0],
            "y2": end[1],
            "angle_degrees": app.view.shape_angle_degrees,
            "curve": app.view.shape_curve,
            "color": border_color,
            "line_style": app.view.shape_line_style,
        });
        if let Some(fill) = fill_color {
            params["fill_color"] = serde_json::json!(fill);
        }
        let inserted = app.session.execute("shape.insert", &params);
        app.view.clear_shape_drag();
        if let Ok(result) = inserted {
            let shape_index = result["shapeIndex"]
                .as_u64()
                .and_then(|idx| usize::try_from(idx).ok())
                .or_else(|| app.session.doc.shapes.len().checked_sub(1));
            crate::activate_select_tool(app);
            if let Some(index) = shape_index {
                set_selection(app, vec![SelectedObject::Shape(index)]);
            }
            ui.ctx().request_repaint();
        }
    }
}

fn constrain_shape_drag(
    kind: ShapeKind,
    mut start: [f64; 2],
    mut end: [f64; 2],
    modifiers: egui::Modifiers,
    snap_enabled: bool,
) -> ([f64; 2], [f64; 2]) {
    let center = start;
    let centered = (modifiers.alt && !snap_enabled)
        || (modifiers.ctrl && !matches!(kind, ShapeKind::Line | ShapeKind::Arrow));
    if centered {
        let dx = end[0] - center[0];
        let dy = end[1] - center[1];
        start = [center[0] - dx, center[1] - dy];
        end = [center[0] + dx, center[1] + dy];
    }

    if matches!(kind, ShapeKind::Line | ShapeKind::Arrow) && (modifiers.shift || modifiers.ctrl) {
        let dx = end[0] - start[0];
        let dy = end[1] - start[1];
        let length = dx.hypot(dy);
        if length <= f64::EPSILON {
            return (start, end);
        }
        let step = if modifiers.ctrl {
            std::f64::consts::FRAC_PI_4
        } else {
            std::f64::consts::PI / 12.0
        };
        let angle = (dy.atan2(dx) / step).round() * step;
        let (sin, cos) = angle.sin_cos();
        if centered {
            start = [
                center[0] - cos * length * 0.5,
                center[1] - sin * length * 0.5,
            ];
            end = [
                center[0] + cos * length * 0.5,
                center[1] + sin * length * 0.5,
            ];
        } else {
            end = [start[0] + cos * length, start[1] + sin * length];
        }
        return (start, end);
    }

    if modifiers.shift && !matches!(kind, ShapeKind::Line | ShapeKind::Arrow) {
        let dx = end[0] - start[0];
        let dy = end[1] - start[1];
        let sign_x = if dx < 0.0 { -1.0 } else { 1.0 };
        let sign_y = if dy < 0.0 { -1.0 } else { 1.0 };
        let (width, height) = if kind == ShapeKind::Triangle {
            let ratio = 2.0 / 3.0_f64.sqrt();
            if dx.abs() > dy.abs() * ratio {
                (dx.abs(), dx.abs() / ratio)
            } else {
                (dy.abs() * ratio, dy.abs())
            }
        } else {
            let side = dx.abs().max(dy.abs());
            (side, side)
        };
        if centered {
            start = [
                center[0] - sign_x * width * 0.5,
                center[1] - sign_y * height * 0.5,
            ];
            end = [
                center[0] + sign_x * width * 0.5,
                center[1] + sign_y * height * 0.5,
            ];
        } else {
            end = [start[0] + sign_x * width, start[1] + sign_y * height];
        }
    }
    (start, end)
}

fn resolve_shape_drag_with_snap(
    app: &PaperCraftApp,
    start: [f64; 2],
    raw_end: [f64; 2],
    modifiers: egui::Modifiers,
) -> ([f64; 2], [f64; 2], crate::snap::ActiveSnapGuides) {
    let snap_grid = app.session.prefs.snap_to_grid;
    let snap_align = app.session.prefs.snap_to_alignment_guides;
    let snap_enabled = snap_grid || snap_align;
    let kind = app.view.selected_shape_kind;
    if !snap_enabled || modifiers.alt {
        let (s, e) = constrain_shape_drag(kind, start, raw_end, modifiers, snap_enabled);
        return (s, e, crate::snap::ActiveSnapGuides::default());
    }
    let grid = crate::snap::paper_snap_grid(&app.session.doc);
    let empty_targets = crate::snap::AlignmentTargets::default();
    let targets = app
        .view
        .shape_snap_targets
        .as_ref()
        .unwrap_or(&empty_targets);
    let snap_ctx = crate::snap::SnapContext {
        grid: &grid,
        targets,
        snap_grid,
        snap_align,
        zoom: app.view.zoom,
    };
    if !modifiers.shift && !modifiers.ctrl {
        let (snapped_end, guides) =
            crate::snap::snap_shape_endpoint(kind, start, raw_end, snap_ctx);
        return (start, snapped_end, guides);
    }
    let (s, e) = constrain_shape_drag(kind, start, raw_end, modifiers, true);
    if modifiers.shift && !modifiers.ctrl && !matches!(kind, ShapeKind::Line | ShapeKind::Arrow) {
        let dx = e[0] - s[0];
        let dy = e[1] - s[1];
        let sign_x = if dx < 0.0 { -1.0 } else { 1.0 };
        let sign_y = if dy < 0.0 { -1.0 } else { 1.0 };
        if dx.abs() >= dy.abs() {
            let (snapped_x, guides) = crate::snap::snap_single_axis(
                e[0],
                (s[1].min(e[1]), s[1].max(e[1])),
                true,
                snap_ctx,
            );
            let width = (snapped_x - s[0]).abs().max(1.0);
            let height = if kind == ShapeKind::Triangle {
                width / (2.0 / 3.0_f64.sqrt())
            } else {
                width
            };
            return (s, [s[0] + sign_x * width, s[1] + sign_y * height], guides);
        }
        let (snapped_y, guides) =
            crate::snap::snap_single_axis(e[1], (s[0].min(e[0]), s[0].max(e[0])), false, snap_ctx);
        let height = (snapped_y - s[1]).abs().max(1.0);
        let width = if kind == ShapeKind::Triangle {
            height * (2.0 / 3.0_f64.sqrt())
        } else {
            height
        };
        return (s, [s[0] + sign_x * width, s[1] + sign_y * height], guides);
    }
    (s, e, crate::snap::ActiveSnapGuides::default())
}

fn clear_ruler_drag(app: &mut PaperCraftApp) {
    app.view.ruler_drag_mode = None;
    app.view.ruler_drag_touch_id = None;
    app.view.ruler_drag_anchor = None;
    clear_live_action_origin(app);
}

fn start_ruler_drag(
    app: &mut PaperCraftApp,
    mode: crate::RulerDragMode,
    page_pos: Point,
    screen_pos: Pos2,
    touch_id: Option<egui::TouchId>,
    now_s: f64,
    is_pen: bool,
) {
    app.view.ruler_drag_mode = Some(mode);
    app.view.ruler_drag_touch_id = touch_id;
    app.view.ruler_drag_anchor = Some([page_pos.x, page_pos.y]);
    app.view.ruler_drag_origin_center = app.view.ruler_center;
    app.view.ruler_drag_origin_angle = app.view.ruler_angle;
    note_live_action_origin(app, screen_pos, now_s, is_pen);
}

fn update_ruler_drag(app: &mut PaperCraftApp, page_pos: Point) {
    if !page_pos.x.is_finite() || !page_pos.y.is_finite() {
        return;
    }
    let Some(mode) = app.view.ruler_drag_mode else {
        return;
    };
    match mode {
        crate::RulerDragMode::Move => {
            if let Some(anchor) = app.view.ruler_drag_anchor {
                let candidate = Point::new(
                    app.view.ruler_drag_origin_center[0] + page_pos.x - anchor[0],
                    app.view.ruler_drag_origin_center[1] + page_pos.y - anchor[1],
                );
                let center = clamp_ruler_center(app, candidate);
                app.view.ruler_center = [center.x, center.y];
            }
        }
        crate::RulerDragMode::Rotate => {
            let center = Point::new(
                app.view.ruler_drag_origin_center[0],
                app.view.ruler_drag_origin_center[1],
            );
            let dx = page_pos.x - center.x;
            let dy = page_pos.y - center.y;
            if dx.hypot(dy) > 1.0 {
                let start_handle_angle =
                    app.view.ruler_drag_origin_angle - std::f64::consts::FRAC_PI_2;
                let mut angle_delta = dy.atan2(dx) - start_handle_angle;
                if angle_delta > std::f64::consts::PI {
                    angle_delta -= std::f64::consts::TAU;
                } else if angle_delta < -std::f64::consts::PI {
                    angle_delta += std::f64::consts::TAU;
                }
                app.view.ruler_angle = app.view.ruler_drag_origin_angle + angle_delta;
                sync_ruler_dimensions_for_camera(app);
                let center = clamp_ruler_center(app, center);
                app.view.ruler_center = [center.x, center.y];
            }
        }
    }
}

fn handle_ruler_input(
    app: &mut PaperCraftApp,
    ui: &egui::Ui,
    resp: &egui::Response,
    events: &[egui::Event],
) -> bool {
    if !app.view.ruler_active || has_active_live(app) {
        return false;
    }

    let pointer_start = events.iter().find_map(|event| match event {
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            ..
        } => Some(*pos),
        _ => None,
    });
    let touch_start = events
        .iter()
        .enumerate()
        .find_map(|(idx, event)| match event {
            egui::Event::Touch {
                id,
                phase: egui::TouchPhase::Start,
                pos,
                force,
                ..
            } => Some((idx, *id, *pos, *force)),
            _ => None,
        });

    if app.view.ruler_drag_mode.is_none() {
        let start = match touch_start {
            Some((idx, id, pos, force)) if !app.stylus.is_ignored_touch(id) => {
                let is_pen = app.stylus.is_pen_touch(id, force);
                if force.is_some() || !touch_start_has_paired_pointer(events, idx) {
                    Some((pos, Some(id), is_pen))
                } else {
                    pointer_start.map(|pointer| (pointer, None, is_pen))
                }
            }
            Some(_) => None,
            None => pointer_start.map(|pointer| (pointer, None, app.stylus.is_pen_in_proximity())),
        };
        if let Some((screen_pos, touch_id, is_pen)) = start
            && can_start_on_canvas(app, ui, resp, screen_pos)
        {
            let xf = page_affine(app);
            let page_pos = xf.to_page(Point::new(f64::from(screen_pos.x), f64::from(screen_pos.y)));
            let handle = ruler_rotation_handle(app);
            let handle_screen = xf.to_screen(handle);
            let handle_dx = f64::from(screen_pos.x) - handle_screen.x;
            let handle_dy = f64::from(screen_pos.y) - handle_screen.y;
            let now_s = ui.input(|i| i.time);
            if handle_dx.hypot(handle_dy) <= ruler_rotate_handle_hit_radius(app) {
                start_ruler_drag(
                    app,
                    crate::RulerDragMode::Rotate,
                    page_pos,
                    screen_pos,
                    touch_id,
                    now_s,
                    is_pen,
                );
                return true;
            }
            if ruler_edge_for_point(app, page_pos).is_some() {
                return false;
            }
            let (along, across) = ruler_local_position(app, page_pos);
            let (_, _, _, half_length, half_width) = ruler_geometry(app);
            let end_margin = 4.0 / f64::from(app.view.zoom.max(0.05));
            if along.abs() <= half_length + end_margin && across.abs() <= half_width {
                start_ruler_drag(
                    app,
                    crate::RulerDragMode::Move,
                    page_pos,
                    screen_pos,
                    touch_id,
                    now_s,
                    is_pen,
                );
                return true;
            }
        }
    }

    let Some(_) = app.view.ruler_drag_mode else {
        return false;
    };
    let end_pos = if let Some(active_touch) = app.view.ruler_drag_touch_id {
        events.iter().find_map(|event| match event {
            egui::Event::Touch {
                id,
                phase: egui::TouchPhase::Move | egui::TouchPhase::End,
                pos,
                ..
            } if *id == active_touch => Some(*pos),
            _ => None,
        })
    } else {
        events.iter().rev().find_map(|event| match event {
            egui::Event::PointerMoved(pos) => Some(*pos),
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                ..
            } => Some(*pos),
            _ => None,
        })
    };
    if let Some(screen_pos) = end_pos {
        let page_pos =
            page_affine(app).to_page(Point::new(f64::from(screen_pos.x), f64::from(screen_pos.y)));
        update_ruler_drag(app, page_pos);
        ui.ctx().request_repaint();
    }

    let cancelled = events.iter().any(|event| match event {
        egui::Event::Touch {
            id,
            phase: egui::TouchPhase::Cancel,
            ..
        } => app.view.ruler_drag_touch_id == Some(*id),
        egui::Event::PointerGone => app.view.ruler_drag_touch_id.is_none(),
        _ => false,
    });
    let released = if let Some(active_touch) = app.view.ruler_drag_touch_id {
        events.iter().any(|event| {
            matches!(event, egui::Event::Touch { id, phase: egui::TouchPhase::End, .. } if *id == active_touch)
        })
    } else {
        events.iter().any(|event| {
            matches!(
                event,
                egui::Event::PointerButton {
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    ..
                }
            )
        })
    };
    if cancelled || released {
        clear_ruler_drag(app);
    }
    true
}

#[inline]
fn color_luma(c: Color32) -> f32 {
    0.2126 * f32::from(c.r()) + 0.7152 * f32::from(c.g()) + 0.0722 * f32::from(c.b())
}

fn contrast_halo(ring: Color32, paper_bg: Color32) -> Color32 {
    let luma = if ring.a() >= 96 {
        color_luma(ring)
    } else {
        color_luma(paper_bg)
    };
    if luma < 128.0 {
        Color32::from_rgba_unmultiplied(255, 255, 255, 200)
    } else {
        Color32::from_rgba_unmultiplied(15, 23, 42, 175)
    }
}

fn live_pointer_screen_pos(app: &PaperCraftApp, xf: Affine2) -> Option<Pos2> {
    let pt = match app.session.active_tool {
        ToolKind::Pen(_) => app
            .session
            .live_stroke
            .as_ref()
            .and_then(|s| s.raw_points.last())
            .map(|s| s.point()),
        ToolKind::Eraser => app
            .session
            .live_eraser
            .as_ref()
            .and_then(|e| e.path.last().map(|(pt, _)| *pt)),
        ToolKind::LaserPointer => app.view.laser_points.last().map(|p| Point::new(p.x, p.y)),
        ToolKind::Select => None,
    }?;
    let sp = xf.to_screen(pt);
    let out = pos2(sp.x as f32, sp.y as f32);
    (out.x.is_finite() && out.y.is_finite()).then_some(out)
}

#[cfg(target_os = "windows")]
fn windows_blank_cursor_image() -> Option<egui::CustomCursorImage> {
    static BLANK_CURSOR_RGBA: std::sync::OnceLock<Arc<[u8]>> = std::sync::OnceLock::new();
    let rgba =
        Arc::clone(BLANK_CURSOR_RGBA.get_or_init(|| Arc::from([0u8; 16 * 16 * 4].as_slice())));
    Some(egui::CustomCursorImage {
        rgba,
        size: [16, 16],
        hotspot: [0, 0],
    })
}

#[cfg(not(target_os = "windows"))]
fn windows_blank_cursor_image() -> Option<egui::CustomCursorImage> {
    None
}

fn update_canvas_cursor_icon(app: &PaperCraftApp, ui: &egui::Ui, resp: &egui::Response) {
    if !resp.hovered() {
        return;
    }
    let space_held = !app.view.text_editing && ui.input(|i| i.key_down(egui::Key::Space));
    let stylus_pan_held = !app.view.text_editing && app.stylus.pan_held();
    let selection_cursor = if app.session.active_tool == ToolKind::Select {
        match app.view.selection_drag.as_ref().map(|d| &d.mode) {
            Some(crate::SelectionDragMode::ResizeTextWidth { angle_degrees, .. }) => {
                Some(resize_cursor_for_angle(*angle_degrees))
            }
            Some(crate::SelectionDragMode::Resize { cursor, .. }) => Some(*cursor),
            Some(crate::SelectionDragMode::Rotate { .. }) => Some(egui::CursorIcon::Grabbing),
            _ => ui.input(|i| i.pointer.hover_pos()).and_then(|pos| {
                selection_handle_for_app(app, &ui.painter_at(resp.rect), page_affine(app), pos).map(
                    |handle| match handle {
                        SelectionHandle::Rotate { .. } => egui::CursorIcon::Grab,
                        SelectionHandle::Resize { cursor, .. }
                        | SelectionHandle::ResizeTextWidth { cursor, .. } => cursor,
                    },
                )
            }),
        }
    } else {
        None
    };
    let ruler_move_hover = app.view.ruler_active
        && ui
            .input(|i| i.pointer.hover_pos())
            .is_some_and(|screen_pos| screen_pos_hits_ruler_body_or_handle(app, screen_pos));
    let icon = if app.view.pan_dragging || app.view.finger_pan_engaged {
        egui::CursorIcon::Grabbing
    } else if app.session.is_read_only() && app.session.active_tool != ToolKind::LaserPointer {
        if ui
            .input(|i| i.pointer.hover_pos())
            .and_then(|pos| {
                link_at_screen_pos(app, &ui.painter_at(resp.rect), pos, page_affine(app))
            })
            .is_some()
        {
            egui::CursorIcon::PointingHand
        } else {
            egui::CursorIcon::Grab
        }
    } else if space_held || stylus_pan_held {
        egui::CursorIcon::Grab
    } else if app.view.ruler_drag_mode.is_some() {
        egui::CursorIcon::Grabbing
    } else if ruler_move_hover {
        egui::CursorIcon::Grab
    } else if app.view.shape_insert_mode {
        egui::CursorIcon::Crosshair
    } else if ui.input(|i| i.modifiers.command)
        && ui
            .input(|i| i.pointer.hover_pos())
            .and_then(|pos| {
                link_at_screen_pos(app, &ui.painter_at(resp.rect), pos, page_affine(app))
            })
            .is_some()
    {
        egui::CursorIcon::PointingHand
    } else if app.view.text_insert_mode {
        egui::CursorIcon::Text
    } else if app.view.text_editing {
        let xf = page_affine(app);
        let inside_editor = ui
            .input(|i| i.pointer.hover_pos())
            .zip(active_inline_text_editor_rect(app, xf, resp.rect))
            .is_some_and(|(pos, rect)| rect.contains(pos));
        if inside_editor {
            egui::CursorIcon::Text
        } else {
            egui::CursorIcon::Default
        }
    } else if app.session.active_tool == ToolKind::Select {
        selection_cursor.unwrap_or(if app.view.freeform_lasso_mode {
            egui::CursorIcon::Crosshair
        } else {
            egui::CursorIcon::Default
        })
    } else {
        // Hide the OS arrow over the canvas so only the low-clutter nib/eraser reticle appears.
        egui::CursorIcon::None
    };
    ui.ctx().set_cursor_icon(icon);
    if icon == egui::CursorIcon::None {
        ui.ctx().set_cursor_image(windows_blank_cursor_image());
    } else {
        ui.ctx().set_cursor_image(None);
    }
}

fn text_font_id_styled(font: TextFont, size: f32, bold: bool, italic: bool) -> FontId {
    let family = match (font, bold, italic) {
        (TextFont::Sans, false, false) => egui::FontFamily::Name("RichSansRegular".into()),
        (TextFont::Sans, true, false) => egui::FontFamily::Name("RichSansBold".into()),
        (TextFont::Sans, false, true) => egui::FontFamily::Name("RichSansItalic".into()),
        (TextFont::Sans, true, true) => egui::FontFamily::Name("RichSansBoldItalic".into()),
        (TextFont::Monospace, false, false) => egui::FontFamily::Monospace,
        (TextFont::Monospace, true, false) => egui::FontFamily::Name("RichMonoBold".into()),
        (TextFont::Monospace, false, true) => egui::FontFamily::Name("RichMonoItalic".into()),
        (TextFont::Monospace, true, true) => egui::FontFamily::Name("RichMonoBoldItalic".into()),
    };
    FontId::new(size, family)
}

#[derive(Clone, Copy)]
struct TextInkResolveCtx {
    theme: UiTheme,
    auto_contrast: bool,
    paper_color: PaperColor,
}

#[derive(Clone)]
struct TextLayoutSpec {
    font: TextFont,
    size_px: f32,
    zoom: f32,
    line_spacing: f32,
    letter_spacing_px: f32,
    max_width_px: f32,
    color: Color32,
    ink_ctx: Option<TextInkResolveCtx>,
    alignment: TextAlignment,
    spans: Vec<TextSpan>,
    link_spans: Vec<(usize, usize)>,
    hide_list_prefix: bool,
    highlight_math: Option<crate::math_highlight::LatexHighlightPalette>,
}

fn resolve_span_ink_color(spec: &TextLayoutSpec, raw: papercraft_color::Color) -> Color32 {
    let clean = raw.sanitized();
    if let Some(ctx) = spec.ink_ctx {
        to_color32(
            ctx.paper_color
                .resolve_ink_color(ctx.theme, ctx.auto_contrast, clean, false),
        )
    } else {
        to_color32(clean)
    }
}

fn find_list_prefix_ranges(text: &str) -> Vec<(usize, usize, usize, ListItemKind)> {
    let mut out = Vec::new();
    let mut offset = 0usize;
    for (para_idx, line) in text.split('\n').enumerate() {
        let trimmed_line = line.strip_suffix('\r').unwrap_or(line);
        let (kind_opt, prefix_bytes) = parse_list_line_prefix(trimmed_line);
        if let Some(kind) = kind_opt
            && prefix_bytes > 0
            && offset + prefix_bytes <= text.len()
        {
            out.push((para_idx, offset, offset + prefix_bytes, kind));
        }
        offset = offset.saturating_add(line.len()).saturating_add(1);
    }
    out
}

fn collect_list_prefix_rects(
    galley: &egui::Galley,
    text: &str,
) -> Vec<(usize, ListItemKind, Rect)> {
    let mut out = Vec::new();
    for (para_idx, start_b, end_b, kind) in find_list_prefix_ranges(text) {
        if start_b >= end_b || end_b > text.len() {
            continue;
        }
        let c0 = text[..start_b].chars().count();
        let c1 = text[..end_b].chars().count();
        let r0 = galley.pos_from_cursor(egui::text::CCursor::new(c0));
        let r1 = galley.pos_from_cursor(egui::text::CCursor::new(c1));
        let left = r0.left().min(r1.left());
        let right = r0.right().max(r1.left()).max(left + 4.0);
        let top = r0.top().min(r1.top());
        let bottom = r0.bottom().max(r1.bottom());
        if left.is_finite() && right.is_finite() && top.is_finite() && bottom.is_finite() {
            out.push((
                para_idx,
                kind,
                Rect::from_min_max(pos2(left, top), pos2(right, bottom)),
            ));
        }
    }
    out
}

fn draft_link_byte_spans(text: &str, link_draft: Option<&str>) -> Vec<(usize, usize)> {
    let spans: Vec<(usize, usize)> = papercraft_doc::find_text_url_spans(text)
        .into_iter()
        .map(|s| (s.byte_start, s.byte_end))
        .collect();
    if !spans.is_empty() {
        return spans;
    }
    if !text.is_empty()
        && link_draft
            .and_then(papercraft_doc::sanitize_link_url)
            .is_some()
    {
        return vec![(0, text.len())];
    }
    Vec::new()
}

fn quantize_layout_font_size(size_px: f32) -> f32 {
    if !size_px.is_finite() {
        return 16.0;
    }
    size_px.clamp(1.0, 400.0)
}

fn push_valid_byte_bounds(text: &str, pairs: &[(usize, usize)], bounds: &mut Vec<usize>) {
    for &(a, b) in pairs {
        if a < b
            && a <= text.len()
            && b <= text.len()
            && text.is_char_boundary(a)
            && text.is_char_boundary(b)
        {
            bounds.push(a);
            bounds.push(b);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_inline_math_highlight(
    fmt: &mut egui::TextFormat,
    start: usize,
    end: usize,
    highlights: &[(
        std::ops::Range<usize>,
        crate::math_highlight::LatexHighlightKind,
        crate::math_highlight::FormulaFlavor,
    )],
    pal: crate::math_highlight::LatexHighlightPalette,
    user_hl: Option<papercraft_color::Color>,
    eff_font: TextFont,
    eff_size_px: f32,
    italic: bool,
    eff_color: Color32,
) {
    let Some((_, kind, flavor)) = highlights
        .iter()
        .find(|(mr, _, _)| mr.start <= start && end <= mr.end)
    else {
        return;
    };
    let active_pal = match user_hl {
        Some(bg) => crate::math_highlight::palette_for_user_highlight(bg),
        None => {
            fmt.background = match flavor {
                crate::math_highlight::FormulaFlavor::Latex => pal.pill_bg,
                crate::math_highlight::FormulaFlavor::Chemistry => pal.chem_pill_bg,
            };
            pal
        }
    };
    match kind {
        crate::math_highlight::LatexHighlightKind::Delimiter => {
            fmt.font_id = text_font_id_styled(eff_font, eff_size_px, true, italic);
            fmt.color =
                crate::math_highlight::token_foreground(*kind, *flavor, &active_pal, eff_color);
        }
        crate::math_highlight::LatexHighlightKind::MathBody => {
            if let Some(bg) = user_hl {
                let eff_lum =
                    papercraft_color::relative_luminance(papercraft_color::Color::from_rgba8(
                        eff_color.r(),
                        eff_color.g(),
                        eff_color.b(),
                        eff_color.a(),
                    ));
                let bright_bg = papercraft_color::relative_luminance(bg.sanitized()) > 0.45;
                if (bright_bg && eff_lum > 0.55) || (!bright_bg && eff_lum < 0.35) {
                    fmt.color = crate::math_highlight::token_foreground(
                        *kind,
                        *flavor,
                        &active_pal,
                        eff_color,
                    );
                }
            }
        }
        other => {
            fmt.color =
                crate::math_highlight::token_foreground(*other, *flavor, &active_pal, eff_color);
        }
    }
}

struct SectionSpanStyle {
    bold: bool,
    italic: bool,
    underline: bool,
    highlight: Option<papercraft_color::Color>,
    font: Option<TextFont>,
    size: Option<f32>,
    color: Option<papercraft_color::Color>,
}

fn resolve_section_span_style(
    start: usize,
    end: usize,
    norm_spans: &[TextSpan],
    is_link: bool,
) -> SectionSpanStyle {
    let mut style = SectionSpanStyle {
        bold: false,
        italic: false,
        underline: is_link,
        highlight: None,
        font: None,
        size: None,
        color: None,
    };
    for sp in norm_spans {
        if sp.start <= start && end <= sp.end {
            style.bold |= sp.bold;
            style.italic |= sp.italic;
            style.underline |= sp.underline;
            if sp.highlight.is_some() {
                style.highlight = sp.highlight;
            }
            if sp.font.is_some() {
                style.font = sp.font;
            }
            if sp.size.is_some() {
                style.size = sp.size;
            }
            if sp.color.is_some() {
                style.color = sp.color;
            }
        }
    }
    style
}

fn apply_user_highlight_background(
    fmt: &mut egui::TextFormat,
    bg: papercraft_color::Color,
    eff_color: Color32,
) {
    fmt.background = to_color32(bg);
    let clean_bg = bg.sanitized();
    if clean_bg.a < 0.35 {
        return;
    }
    let bg_lum = papercraft_color::relative_luminance(clean_bg);
    let eff_lum = papercraft_color::relative_luminance(papercraft_color::Color::from_rgba8(
        eff_color.r(),
        eff_color.g(),
        eff_color.b(),
        eff_color.a(),
    ));
    if bg_lum > 0.45 && eff_lum > 0.55 {
        fmt.color = Color32::from_rgb(0x0F, 0x17, 0x2A);
    } else if bg_lum <= 0.45 && eff_lum < 0.35 {
        fmt.color = Color32::from_rgb(0xF8, 0xFA, 0xFC);
    }
}

fn build_text_layout_job(text: &str, spec: &TextLayoutSpec) -> egui::text::LayoutJob {
    let font_size = quantize_layout_font_size(spec.size_px);
    let line_spacing = spec.line_spacing.clamp(0.8, 3.0);
    let base_format = egui::TextFormat {
        font_id: text_font_id_styled(spec.font, font_size, false, false),
        color: spec.color,
        extra_letter_spacing: spec.letter_spacing_px,
        line_height: Some((font_size * line_spacing).max(1.0)),
        ..Default::default()
    };
    let list_prefixes = if spec.hide_list_prefix {
        find_list_prefix_ranges(text)
    } else {
        Vec::new()
    };
    let norm_spans = normalize_text_spans(text, &spec.spans);
    let math_highlights = spec
        .highlight_math
        .map(|_| crate::math_highlight::collect_mixed_math_highlight_spans(text))
        .unwrap_or_default();

    let mut job = if text.is_empty() {
        egui::text::LayoutJob::single_section(String::new(), base_format)
    } else if spec.link_spans.is_empty()
        && norm_spans.is_empty()
        && list_prefixes.is_empty()
        && math_highlights.is_empty()
    {
        egui::text::LayoutJob::single_section(text.to_owned(), base_format)
    } else {
        let mut bounds = vec![0usize, text.len()];
        push_valid_byte_bounds(text, &spec.link_spans, &mut bounds);
        for span in &norm_spans {
            push_valid_byte_bounds(text, &[(span.start, span.end)], &mut bounds);
        }
        for &(_, a, b, _) in &list_prefixes {
            push_valid_byte_bounds(text, &[(a, b)], &mut bounds);
        }
        for (mr, _, _) in &math_highlights {
            push_valid_byte_bounds(text, &[(mr.start, mr.end)], &mut bounds);
        }
        bounds.sort_unstable();
        bounds.dedup();

        let mut built = egui::text::LayoutJob::default();
        for pair in bounds.windows(2) {
            let start = pair[0];
            let end = pair[1];
            if start >= end {
                continue;
            }
            let hidden_kind = list_prefixes
                .iter()
                .find(|&&(_, ps, pe, _)| ps <= start && end <= pe)
                .map(|&(_, _, _, kind)| kind);
            if let Some(kind) = hidden_kind {
                let mut fmt = base_format.clone();
                fmt.color = Color32::TRANSPARENT;
                let slice = &text[start..end];
                if matches!(kind, ListItemKind::Checkbox { .. }) && slice.chars().count() == 4 {
                    // Use identical glyph metrics for checked and unchecked checkboxes so toggling never shifts position.
                    built.append("[x] ", 0.0, fmt);
                } else {
                    built.append(slice, 0.0, fmt);
                }
                continue;
            }
            let is_link = spec
                .link_spans
                .iter()
                .any(|&(ls, le)| ls <= start && end <= le);
            let span_style = resolve_section_span_style(start, end, &norm_spans, is_link);
            let eff_font = span_style.font.unwrap_or(spec.font);
            let eff_size_px = span_style.size.map_or(font_size, |s| {
                quantize_layout_font_size(s.clamp(6.0, 120.0) * spec.zoom.max(0.05))
            });
            let eff_color = span_style
                .color
                .map_or(spec.color, |c| resolve_span_ink_color(spec, c));
            let mut fmt = base_format.clone();
            fmt.font_id =
                text_font_id_styled(eff_font, eff_size_px, span_style.bold, span_style.italic);
            fmt.color = eff_color;
            fmt.line_height = Some((eff_size_px * line_spacing).max(1.0));
            if span_style.underline {
                let u_color = if is_link && span_style.color.is_none() {
                    spec.color
                } else {
                    eff_color
                };
                fmt.underline = Stroke::new((eff_size_px * 0.065).clamp(1.0, 3.0), u_color);
            }
            if let Some(bg) = span_style.highlight {
                apply_user_highlight_background(&mut fmt, bg, eff_color);
            }
            if let Some(pal) = spec.highlight_math {
                apply_inline_math_highlight(
                    &mut fmt,
                    start,
                    end,
                    &math_highlights,
                    pal,
                    span_style.highlight,
                    eff_font,
                    eff_size_px,
                    span_style.italic,
                    eff_color,
                );
            }
            built.append(&text[start..end], 0.0, fmt);
        }
        built
    };
    job.halign = match spec.alignment {
        TextAlignment::Left => egui::Align::LEFT,
        TextAlignment::Center => egui::Align::Center,
        TextAlignment::Right => egui::Align::RIGHT,
    };
    job.keep_trailing_whitespace = true;
    job.wrap = egui::text::TextWrapping {
        max_width: spec.max_width_px.max(8.0),
        ..Default::default()
    };
    job
}

fn build_text_layout_job_for_item(
    p: &egui::Painter,
    doc_width: u32,
    item: &TextItem,
    zoom: f32,
    color: Color32,
    ink_ctx: Option<TextInkResolveCtx>,
) -> egui::text::LayoutJob {
    let size_px = (item.size * zoom).clamp(1.0, 400.0);
    let max_width_px = item.effective_max_width(doc_width) * zoom.max(0.05);
    let link_spans = item
        .resolved_links()
        .into_iter()
        .map(|s| (s.byte_start, s.byte_end))
        .collect();
    let mut spec = TextLayoutSpec {
        font: item.font,
        size_px,
        zoom: zoom.max(0.05),
        line_spacing: item.line_spacing,
        letter_spacing_px: item.letter_spacing * zoom,
        max_width_px,
        color,
        ink_ctx,
        alignment: item.alignment,
        spans: item.spans.clone(),
        link_spans,
        hide_list_prefix: true,
        highlight_math: None,
    };
    if item.max_width.is_none() && item.alignment != TextAlignment::Left {
        let mut measure_spec = spec.clone();
        measure_spec.alignment = TextAlignment::Left;
        let measured = p.layout_job(build_text_layout_job(&item.text, &measure_spec));
        spec.max_width_px = measured.size().x.clamp(24.0, max_width_px.max(24.0));
    }
    build_text_layout_job(&item.text, &spec)
}

fn layout_text_item_galley(
    p: &egui::Painter,
    doc_width: u32,
    item: &TextItem,
    zoom: f32,
    color: Color32,
    ink_ctx: Option<TextInkResolveCtx>,
) -> Arc<egui::Galley> {
    p.layout_job(build_text_layout_job_for_item(
        p, doc_width, item, zoom, color, ink_ctx,
    ))
}

fn text_item_may_have_link(item: &TextItem) -> bool {
    item.link_url.as_ref().is_some_and(|u| !u.trim().is_empty())
        || item.text.contains('.')
        || item.text.contains(':')
}

fn text_item_rough_page_rect(doc_width: u32, item: &TextItem) -> Rect {
    let base_size = if item.size.is_finite() {
        item.size
    } else {
        16.0
    };
    let max_span_size = item
        .spans
        .iter()
        .filter_map(|s| s.size.filter(|sz| sz.is_finite()))
        .fold(base_size, f32::max)
        .clamp(6.0, 120.0);
    let raw_ls = if item.line_spacing.is_finite() {
        item.line_spacing
    } else {
        1.2
    };
    let line_h = (max_span_size * raw_ls.clamp(0.8, 3.0)).max(max_span_size);
    let max_w = item.effective_max_width(doc_width).max(32.0);
    let approx_chars_per_line = ((max_w / (max_span_size * 0.35).max(2.0)).floor() as usize).max(1);
    let explicit_lines = item.text.split('\n').count().max(1);
    let wrapped_extra = item.text.len() / approx_chars_per_line;
    let est_lines = explicit_lines
        .saturating_add(wrapped_extra)
        .saturating_add(2) as f32;
    let letter_extra = if item.letter_spacing.is_finite() && item.letter_spacing > 0.0 {
        item.letter_spacing.clamp(0.0, 40.0) * approx_chars_per_line as f32
    } else {
        0.0
    };
    let box_w = max_w + letter_extra + max_span_size * 2.0 + 32.0;
    let raw_box_h = (est_lines * line_h).max(line_h * 1.5) + 24.0;
    let box_h = if papercraft_engine::text_has_mixed_math_delimiters(&item.text) {
        raw_box_h * 1.45 + 64.0
    } else {
        raw_box_h
    };
    let origin = pos2(
        if item.x.is_finite() {
            item.x as f32
        } else {
            0.0
        },
        if item.y.is_finite() {
            item.y as f32
        } else {
            0.0
        },
    );
    let angle = if item.angle_degrees.is_finite() {
        item.angle_degrees.to_radians() as f32
    } else {
        0.0
    };
    let rot = egui::emath::Rot2::from_angle(angle);
    let corners = [
        origin + rot * Vec2::new(-24.0, -16.0),
        origin + rot * Vec2::new(box_w, -16.0),
        origin + rot * Vec2::new(-24.0, box_h),
        origin + rot * Vec2::new(box_w, box_h),
    ];
    let mut min = pos2(f32::INFINITY, f32::INFINITY);
    let mut max = pos2(f32::NEG_INFINITY, f32::NEG_INFINITY);
    for c in corners {
        min.x = min.x.min(c.x);
        min.y = min.y.min(c.y);
        max.x = max.x.max(c.x);
        max.y = max.y.max(c.y);
    }
    Rect::from_min_max(min, max)
}

fn rough_page_rect_to_screen(page_rect: Rect, xf: Affine2) -> Rect {
    let min_s = xf.to_screen(Point::new(
        f64::from(page_rect.min.x),
        f64::from(page_rect.min.y),
    ));
    let max_s = xf.to_screen(Point::new(
        f64::from(page_rect.max.x),
        f64::from(page_rect.max.y),
    ));
    Rect::from_two_pos(
        pos2(min_s.x as f32, min_s.y as f32),
        pos2(max_s.x as f32, max_s.y as f32),
    )
}

fn mixed_link_at_local_pos(
    mixed: &papercraft_engine::MixedTextLayout,
    spans: &[papercraft_doc::TextUrlSpan],
    local: Pos2,
    zoom: f32,
) -> Option<String> {
    let safe_zoom = zoom.max(0.05);
    for line in &mixed.lines {
        for elem in &line.items {
            let (rect, link_idx) = match elem {
                papercraft_engine::MixedLineItem::Text(run) => {
                    if run.text.is_empty() || run.width <= 0.0 {
                        continue;
                    }
                    (
                        Rect::from_min_size(
                            pos2(run.x as f32 * safe_zoom, line.y_top as f32 * safe_zoom),
                            Vec2::new(
                                run.width as f32 * safe_zoom,
                                (line.height as f32 * safe_zoom).max(4.0),
                            ),
                        ),
                        run.link_index,
                    )
                }
                papercraft_engine::MixedLineItem::Math(mb) => (
                    Rect::from_min_size(
                        pos2(mb.x as f32 * safe_zoom, mb.y as f32 * safe_zoom),
                        Vec2::new(
                            (mb.width as f32 * safe_zoom).max(2.0),
                            (mb.height as f32 * safe_zoom).max(2.0),
                        ),
                    ),
                    mb.link_index,
                ),
            };
            if let Some(li) = link_idx
                && rect.expand(3.0).contains(local)
            {
                return spans.get(li).map(|s| s.url.clone());
            }
        }
    }
    None
}

fn link_at_screen_pos(
    app: &PaperCraftApp,
    painter: &egui::Painter,
    screen_pos: Pos2,
    xf: Affine2,
) -> Option<String> {
    let has_candidate = app.session.doc.texts.iter().any(|item| {
        text_item_may_have_link(item)
            && rough_page_rect_to_screen(text_item_rough_page_rect(app.session.doc.width, item), xf)
                .expand(12.0)
                .contains(screen_pos)
    });
    if !has_candidate {
        return None;
    }
    let index = find_text_item_at_screen_pos(app, painter, screen_pos, xf)?;
    let item = app.session.doc.texts.get(index)?.as_ref().sanitized();
    let spans = item.resolved_links();
    if let Some(mixed) = cached_or_compute_mixed_layout(app, index, &item) {
        let screen_origin = xf.to_screen(Point::new(item.x, item.y));
        let origin = pos2(screen_origin.x as f32, screen_origin.y as f32);
        let rot = egui::emath::Rot2::from_angle(item.angle_degrees.to_radians() as f32);
        let local = (rot.inverse() * (screen_pos - origin)).to_pos2();
        if let Some(url) = mixed_link_at_local_pos(&mixed, &spans, local, app.view.zoom) {
            return Some(url);
        }
        return (spans.len() <= 1)
            .then(|| item.primary_link_url())
            .flatten();
    }
    if spans.len() > 1 {
        let screen_origin = xf.to_screen(Point::new(item.x, item.y));
        let origin = pos2(screen_origin.x as f32, screen_origin.y as f32);
        let rot = egui::emath::Rot2::from_angle(item.angle_degrees.to_radians() as f32);
        let galley = layout_text_item_galley(
            painter,
            app.session.doc.width,
            &item,
            app.view.zoom,
            Color32::WHITE,
            None,
        );
        let local = (rot.inverse() * (screen_pos - origin)) + Vec2::new(galley.rect.left(), 0.0);
        let char_idx: usize = galley.cursor_from_pos(local).index.into();
        let byte_offset = item
            .text
            .char_indices()
            .nth(char_idx)
            .map_or(item.text.len(), |(b, _)| b);
        if let Some(hit) = spans
            .iter()
            .find(|s| byte_offset >= s.byte_start && byte_offset <= s.byte_end)
        {
            return Some(hit.url.clone());
        }
    }
    item.primary_link_url()
}

struct TextSelectionGeometry {
    origin: Pos2,
    box_size: Vec2,
    angle: f32,
    angle_degrees: f64,
    rot: egui::emath::Rot2,
    corners: [Pos2; 4],
    outer_corners: [Pos2; 4],
    handle_corners: [Pos2; 4],
    left_mid: Pos2,
    right_mid: Pos2,
    rotate_handle: Pos2,
    center: Pos2,
    content_width_page: f64,
}

impl TextSelectionGeometry {
    fn aabb(&self) -> Rect {
        let mut min = pos2(f32::INFINITY, f32::INFINITY);
        let mut max = pos2(f32::NEG_INFINITY, f32::NEG_INFINITY);
        for corner in self.corners {
            min.x = min.x.min(corner.x);
            min.y = min.y.min(corner.y);
            max.x = max.x.max(corner.x);
            max.y = max.y.max(corner.y);
        }
        Rect::from_min_max(min, max)
    }

    fn contains_screen_pos(&self, pos: Pos2, pad: f32) -> bool {
        let local = self.rot.inverse() * (pos - self.origin);
        local.x >= -pad
            && local.x <= self.box_size.x + pad
            && local.y >= -pad
            && local.y <= self.box_size.y + pad
    }
}

fn text_rotation_handle_center(
    origin: Pos2,
    box_size: Vec2,
    rot: egui::emath::Rot2,
    angle: f32,
    clip_rect: Rect,
) -> Pos2 {
    if angle.abs() <= f32::EPSILON {
        let bounds = Rect::from_min_size(origin, box_size);
        return rotation_handle_center_in_clip(bounds, clip_rect);
    }
    let bottom_handle = origin
        + rot
            * Vec2::new(
                box_size.x * 0.5,
                box_size.y + SELECTION_ROTATE_HANDLE_OFFSET,
            );
    let top_handle = origin + rot * Vec2::new(box_size.x * 0.5, -SELECTION_ROTATE_HANDLE_OFFSET);
    let margin = SELECTION_ROTATE_HANDLE_RADIUS + 6.0;
    let fits = |pt: Pos2| {
        (!clip_rect.left().is_finite() || pt.x - margin >= clip_rect.left())
            && (!clip_rect.right().is_finite() || pt.x + margin <= clip_rect.right())
            && (!clip_rect.top().is_finite() || pt.y - margin >= clip_rect.top())
            && (!clip_rect.bottom().is_finite() || pt.y + margin <= clip_rect.bottom())
    };
    let fits_below = fits(bottom_handle);
    let fits_above = fits(top_handle);
    if fits_below || !fits_above {
        bottom_handle
    } else {
        top_handle
    }
}

fn text_selection_geometry_from_size_in_clip(
    item: &TextItem,
    xf: Affine2,
    zoom: f32,
    content_size_px: Vec2,
    clip_rect: Rect,
) -> TextSelectionGeometry {
    let safe_zoom = zoom.max(0.05);
    let size_px = (item.size * zoom).clamp(1.0, 400.0);
    let line_spacing = item.line_spacing.clamp(0.8, 3.0);
    let min_h = (size_px * line_spacing).max(size_px);
    let content_w = match item.max_width {
        Some(width) => {
            (width.max(papercraft_doc::MIN_TEXT_BOX_WIDTH) * safe_zoom).max(content_size_px.x)
        }
        None => content_size_px.x.max(8.0),
    };
    let box_w = content_w + 6.0;
    let box_h = content_size_px.y.max(min_h) + 4.0;
    let box_size = Vec2::new(box_w, box_h);
    let screen = xf.to_screen(Point::new(item.x, item.y));
    let origin = pos2(screen.x as f32, screen.y as f32);
    let angle = item.angle_degrees.to_radians() as f32;
    let rot = egui::emath::Rot2::from_angle(angle);
    let corners = [
        origin,
        origin + rot * Vec2::new(box_w, 0.0),
        origin + rot * Vec2::new(0.0, box_h),
        origin + rot * Vec2::new(box_w, box_h),
    ];
    let pad = SELECTION_FRAME_PAD;
    let outer_corners = [
        origin + rot * Vec2::new(-pad, -pad),
        origin + rot * Vec2::new(box_w + pad, -pad),
        origin + rot * Vec2::new(-pad, box_h + pad),
        origin + rot * Vec2::new(box_w + pad, box_h + pad),
    ];
    let handle_corners = outer_corners;
    let left_mid = origin + rot * Vec2::new(-pad, box_h * 0.5);
    let right_mid = origin + rot * Vec2::new(box_w + pad, box_h * 0.5);
    let center = origin + rot * (box_size * 0.5);
    let rotate_handle = text_rotation_handle_center(origin, box_size, rot, angle, clip_rect);
    let content_width_page = match item.max_width {
        Some(width) => f64::from(width).max(f64::from(content_size_px.x) / f64::from(safe_zoom)),
        None => f64::from(content_size_px.x.max(8.0)) / f64::from(safe_zoom),
    };
    TextSelectionGeometry {
        origin,
        box_size,
        angle,
        angle_degrees: item.angle_degrees,
        rot,
        corners,
        outer_corners,
        handle_corners,
        left_mid,
        right_mid,
        rotate_handle,
        center,
        content_width_page,
    }
}

fn text_selection_geometry_from_galley_in_clip(
    item: &TextItem,
    xf: Affine2,
    zoom: f32,
    galley: &egui::Galley,
    clip_rect: Rect,
) -> TextSelectionGeometry {
    text_selection_geometry_from_size_in_clip(item, xf, zoom, galley.size(), clip_rect)
}

fn text_selection_geometry_from_galley(
    item: &TextItem,
    xf: Affine2,
    zoom: f32,
    galley: &egui::Galley,
) -> TextSelectionGeometry {
    text_selection_geometry_from_galley_in_clip(item, xf, zoom, galley, Rect::EVERYTHING)
}

fn cached_or_compute_mixed_layout(
    app: &PaperCraftApp,
    index: usize,
    clean: &TextItem,
) -> Option<Arc<papercraft_engine::MixedTextLayout>> {
    if !papercraft_engine::text_has_mixed_math_delimiters(&clean.text) {
        return None;
    }
    let doc = &app.session.doc;
    let theme = app.session.prefs.theme;
    let (auto_contrast, eff_paper_color) = crate::effective_doc_ink_context(app);
    let page_key = (app.session.active_notebook, doc.active_page_index());
    let color_key = (theme, auto_contrast, eff_paper_color);
    let cache = &app.canvas_cache.texts;
    if let Some(ref k) = cache.key
        && k.page_key == page_key
        && k.color_key == color_key
        && k.doc_width == doc.width
        && let (Some(&cached_ptr), Some(doc_item), Some(entry)) = (
            cache.text_ptrs.get(index),
            doc.texts.get(index),
            cache.items.get(index),
        )
        && cached_ptr == Arc::as_ptr(doc_item) as usize
    {
        return entry.mixed_layout.clone();
    }
    papercraft_engine::layout_mixed_text_item(doc.width, clean, |raw| {
        eff_paper_color.resolve_ink_color(theme, auto_contrast, raw, false)
    })
    .map(Arc::new)
}

fn text_selection_geometry_cached(
    app: &PaperCraftApp,
    p: &egui::Painter,
    index: usize,
    item: &TextItem,
    xf: Affine2,
) -> TextSelectionGeometry {
    let safe_zoom = app.view.zoom.max(0.05);
    let content_size = if let Some(mixed) = cached_or_compute_mixed_layout(app, index, item) {
        Vec2::new(
            mixed.content_width as f32 * safe_zoom,
            mixed.total_height as f32 * safe_zoom,
        )
    } else {
        let galley = layout_text_item_galley(
            p,
            app.session.doc.width,
            item,
            app.view.zoom,
            Color32::WHITE,
            None,
        );
        galley.size()
    };
    text_selection_geometry_from_size_in_clip(item, xf, app.view.zoom, content_size, p.clip_rect())
}

fn text_item_content_size_px(
    p: &egui::Painter,
    doc_width: u32,
    item: &TextItem,
    zoom: f32,
) -> Vec2 {
    let safe_zoom = zoom.max(0.05);
    if papercraft_engine::text_has_mixed_math_delimiters(&item.text)
        && let Some(mixed) = papercraft_engine::layout_mixed_text_item(doc_width, item, |c| c)
    {
        return Vec2::new(
            mixed.content_width as f32 * safe_zoom,
            mixed.total_height as f32 * safe_zoom,
        );
    }
    let galley = layout_text_item_galley(p, doc_width, item, zoom, Color32::WHITE, None);
    galley.size()
}

fn text_selection_geometry(
    p: &egui::Painter,
    doc_width: u32,
    item: &TextItem,
    xf: Affine2,
    zoom: f32,
) -> TextSelectionGeometry {
    let content_size = text_item_content_size_px(p, doc_width, item, zoom);
    text_selection_geometry_from_size_in_clip(item, xf, zoom, content_size, p.clip_rect())
}

fn text_item_bounds(
    p: &egui::Painter,
    doc_width: u32,
    item: &TextItem,
    xf: Affine2,
    zoom: f32,
) -> Rect {
    text_selection_geometry(p, doc_width, item, xf, zoom).aabb()
}

fn point_in_polygon(point: Pos2, polygon: &[Pos2]) -> bool {
    if polygon.len() < 3 {
        return false;
    }
    let px = f64::from(point.x);
    let py = f64::from(point.y);
    let mut inside = false;
    let Some(mut previous) = polygon.last().copied() else {
        return false;
    };
    for current in polygon {
        let ax = f64::from(previous.x);
        let ay = f64::from(previous.y);
        let bx = f64::from(current.x);
        let by = f64::from(current.y);
        let crosses = (ay > py) != (by > py);
        if crosses {
            let edge_x = (bx - ax) * (py - ay) / (by - ay) + ax;
            if px < edge_x {
                inside = !inside;
            }
        }
        previous = *current;
    }
    inside
}

fn distance_sq_to_segment(point: Pos2, start: Pos2, end: Pos2) -> f64 {
    let px = f64::from(point.x);
    let py = f64::from(point.y);
    let ax = f64::from(start.x);
    let ay = f64::from(start.y);
    let dx = f64::from(end.x) - ax;
    let dy = f64::from(end.y) - ay;
    let length_sq = dx * dx + dy * dy;
    let t = if length_sq > f64::EPSILON {
        (((px - ax) * dx + (py - ay) * dy) / length_sq).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let near_x = ax + t * dx;
    let near_y = ay + t * dy;
    (px - near_x).powi(2) + (py - near_y).powi(2)
}

fn rect_distance_sq(point: Pos2, rect: Rect) -> f32 {
    let dx = if point.x < rect.left() {
        rect.left() - point.x
    } else if point.x > rect.right() {
        point.x - rect.right()
    } else {
        0.0
    };
    let dy = if point.y < rect.top() {
        rect.top() - point.y
    } else if point.y > rect.bottom() {
        point.y - rect.bottom()
    } else {
        0.0
    };
    dx * dx + dy * dy
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum HitTier {
    /// Background / large-area elements clicked in interior padding or image area.
    BackgroundArea = 0,
    /// Interior fill of a closed shape (`fill_color.is_some()`).
    FilledShapeInterior = 1,
    /// Wide translucent highlighter stroke rendered behind ink and text.
    HighlighterStroke = 2,
    /// Direct hit on rendered text lines, ink strokes, or shape outlines.
    DirectForeground = 3,
}

#[derive(Clone, Copy, Debug)]
struct HitCandidate {
    object: SelectedObject,
    tier: HitTier,
    core_hit: bool,
    screen_area: f32,
    norm_dist: f32,
    paint_rank: papercraft_doc::LayerPaintRank,
}

fn is_better_hit(cand: &HitCandidate, best: &HitCandidate) -> bool {
    if cand.tier != best.tier {
        return cand.tier > best.tier;
    }
    if cand.tier == HitTier::DirectForeground && cand.core_hit != best.core_hit {
        return cand.core_hit;
    }
    let min_area = cand.screen_area.min(best.screen_area).max(1.0);
    let max_area = cand.screen_area.max(best.screen_area);
    if max_area > min_area * 1.5 {
        return cand.screen_area < best.screen_area;
    }
    if (cand.norm_dist - best.norm_dist).abs() > 0.15 {
        return cand.norm_dist < best.norm_dist;
    }
    cand.paint_rank > best.paint_rank
}

fn shape_broadphase_page_rect(shape: &GeometricShape) -> papercraft_geom::Rect {
    let s = shape.sanitized();
    let min_x = s.x1.min(s.x2);
    let max_x = s.x1.max(s.x2);
    let min_y = s.y1.min(s.y2);
    let max_y = s.y1.max(s.y2);
    let cx = (min_x + max_x) * 0.5;
    let cy = (min_y + max_y) * 0.5;
    let hx = (max_x - min_x) * 0.5;
    let hy = (max_y - min_y) * 0.5;
    let (rx, ry) = if s.angle_degrees.abs() > f64::EPSILON {
        let angle = s.angle_degrees.to_radians();
        let (sin, cos) = angle.sin_cos();
        let ac = cos.abs();
        let as_ = sin.abs();
        (hx * ac + hy * as_, hx * as_ + hy * ac)
    } else {
        (hx, hy)
    };
    let arrow_pad = if s.kind == ShapeKind::Arrow {
        (s.x2 - s.x1).hypot(s.y2 - s.y1) * 0.35 + f64::from(s.width) * 2.5
    } else {
        0.0
    };
    // Account for sharp miter corners up to POLYLINE_MITER_LIMIT * (width / 2) = 3 * width.
    let pad = f64::from(s.width) * 3.0 + 4.0 + arrow_pad;
    papercraft_geom::Rect::new(
        cx - rx - pad,
        cy - ry - pad,
        (rx + pad) * 2.0,
        (ry + pad) * 2.0,
    )
}

fn shape_broadphase_screen_rect(shape: &GeometricShape, xf: Affine2) -> Option<Rect> {
    let b = shape_broadphase_page_rect(shape);
    let min_s = xf.to_screen(Point::new(b.x, b.y));
    let max_s = xf.to_screen(Point::new(b.right(), b.bottom()));
    let left = min_s.x.min(max_s.x) as f32;
    let top = min_s.y.min(max_s.y) as f32;
    let right = min_s.x.max(max_s.x) as f32;
    let bottom = min_s.y.max(max_s.y) as f32;
    if left.is_finite() && top.is_finite() && right.is_finite() && bottom.is_finite() {
        Some(Rect::from_min_max(pos2(left, top), pos2(right, bottom)))
    } else {
        None
    }
}

fn shape_hit_detail(
    index: usize,
    shape: &GeometricShape,
    pointer: Pos2,
    xf: Affine2,
    zoom: f32,
) -> Option<HitCandidate> {
    let shape = shape.sanitized();
    let safe_zoom = zoom.max(0.05);
    let stroke_w = (shape.width * safe_zoom).clamp(0.5, 80.0);
    let tolerance = 8.0 + (shape.width * safe_zoom * 0.5).clamp(0.5, 40.0);
    if let Some(broadphase) = shape_broadphase_screen_rect(&shape, xf)
        && !broadphase.expand(tolerance + 4.0).contains(pointer)
    {
        return None;
    }
    let tolerance_sq = f64::from(tolerance).powi(2);
    let core_tolerance = (stroke_w * 0.5 + 2.0).min(tolerance);
    let has_fill = shape.fill_color.is_some_and(|c| c.a > 0.0);

    let mut min_edge_dist_sq = f64::INFINITY;
    let mut in_fill = false;
    let mut total_len_px = 0.0_f32;
    for (points, closed) in shape.path_segments() {
        let screen_points: Vec<Pos2> = points
            .iter()
            .map(|point| {
                let screen = xf.to_screen(*point);
                pos2(screen.x as f32, screen.y as f32)
            })
            .filter(|point| point.x.is_finite() && point.y.is_finite())
            .collect();
        let (Some(first), Some(last)) = (
            screen_points.first().copied(),
            screen_points.last().copied(),
        ) else {
            continue;
        };
        if screen_points.len() == 1 {
            min_edge_dist_sq = min_edge_dist_sq.min(f64::from(first.distance_sq(pointer)));
        } else {
            for seg in screen_points.windows(2) {
                total_len_px += seg[0].distance(seg[1]);
                min_edge_dist_sq =
                    min_edge_dist_sq.min(distance_sq_to_segment(pointer, seg[0], seg[1]));
            }
            if closed {
                total_len_px += last.distance(first);
                min_edge_dist_sq =
                    min_edge_dist_sq.min(distance_sq_to_segment(pointer, last, first));
            }
        }
        if has_fill
            && closed
            && screen_points.len() >= 3
            && point_in_polygon(pointer, &screen_points)
        {
            in_fill = true;
        }
    }

    let screen_area = if !shape.is_closed() {
        (total_len_px * stroke_w.max(6.0)).max(1.0)
    } else {
        ((shape.x2 - shape.x1).abs() as f32 * safe_zoom).max(1.0)
            * ((shape.y2 - shape.y1).abs() as f32 * safe_zoom).max(1.0)
    };

    let (edge_tier, fill_tier, layer_kind) = if shape.is_highlighter {
        (
            HitTier::HighlighterStroke,
            HitTier::HighlighterStroke,
            papercraft_doc::LayerElementKind::Highlighter,
        )
    } else {
        (
            HitTier::DirectForeground,
            HitTier::FilledShapeInterior,
            papercraft_doc::LayerElementKind::Shape,
        )
    };
    if min_edge_dist_sq <= tolerance_sq {
        let dist = min_edge_dist_sq.sqrt() as f32;
        return Some(HitCandidate {
            object: SelectedObject::Shape(index),
            tier: edge_tier,
            core_hit: dist <= core_tolerance,
            screen_area,
            norm_dist: (dist / tolerance).clamp(0.0, 1.0),
            paint_rank: papercraft_doc::element_layer_rank(layer_kind, shape.z_order, index),
        });
    }
    if in_fill {
        return Some(HitCandidate {
            object: SelectedObject::Shape(index),
            tier: fill_tier,
            core_hit: true,
            screen_area,
            norm_dist: 0.5,
            paint_rank: papercraft_doc::element_layer_rank(layer_kind, shape.z_order, index),
        });
    }
    None
}

fn mixed_text_hit_rects_px(mixed: &papercraft_engine::MixedTextLayout, zoom: f32) -> Vec<Rect> {
    let safe_zoom = zoom.max(0.05);
    let mut rects = Vec::new();
    for line in &mixed.lines {
        if line.list_kind.is_some() {
            rects.push(Rect::from_min_size(
                pos2(0.0, line.y_top as f32 * safe_zoom),
                Vec2::new(
                    line.indent_x as f32 * safe_zoom,
                    (line.base_size * safe_zoom).max(8.0),
                ),
            ));
        }
        for elem in &line.items {
            match elem {
                papercraft_engine::MixedLineItem::Text(run) => {
                    if !run.text.is_empty() && run.width > 0.0 {
                        rects.push(Rect::from_min_size(
                            pos2(run.x as f32 * safe_zoom, line.y_top as f32 * safe_zoom),
                            Vec2::new(
                                run.width as f32 * safe_zoom,
                                (line.height as f32 * safe_zoom).max(4.0),
                            ),
                        ));
                    }
                }
                papercraft_engine::MixedLineItem::Math(mb) => {
                    rects.push(Rect::from_min_size(
                        pos2(mb.x as f32 * safe_zoom, mb.y as f32 * safe_zoom),
                        Vec2::new(
                            (mb.width as f32 * safe_zoom).max(2.0),
                            (mb.height as f32 * safe_zoom).max(2.0),
                        ),
                    ));
                }
            }
        }
    }
    rects
}

fn score_text_hit_candidate(
    index: usize,
    clean: &TextItem,
    geom: &TextSelectionGeometry,
    content_area: f32,
    min_row_dist_sq: f32,
) -> HitCandidate {
    let box_area = (geom.box_size.x.max(8.0) * geom.box_size.y.max(8.0)).max(1.0);
    let (tier, core_hit, norm_dist, screen_area) = if !min_row_dist_sq.is_finite() {
        (HitTier::DirectForeground, true, 0.25, box_area)
    } else if min_row_dist_sq <= 16.0 {
        let dist = min_row_dist_sq.sqrt();
        (
            HitTier::DirectForeground,
            dist <= 0.5,
            (dist / 4.0).clamp(0.0, 1.0),
            content_area,
        )
    } else {
        (HitTier::BackgroundArea, false, 0.85, box_area)
    };
    HitCandidate {
        object: SelectedObject::Text(index),
        tier,
        core_hit,
        screen_area,
        norm_dist,
        paint_rank: papercraft_doc::element_layer_rank(
            papercraft_doc::LayerElementKind::Text,
            clean.z_order,
            index,
        ),
    }
}

fn text_hit_detail(
    app: &PaperCraftApp,
    painter: &egui::Painter,
    index: usize,
    item: &TextItem,
    screen_pos: Pos2,
    xf: Affine2,
) -> Option<HitCandidate> {
    let doc_width = app.session.doc.width;
    let zoom = app.view.zoom;
    let clean = item.sanitized();
    let rough_screen = rough_page_rect_to_screen(text_item_rough_page_rect(doc_width, &clean), xf);
    if !rough_screen.expand(16.0).contains(screen_pos) {
        return None;
    }
    if let Some(mixed) = cached_or_compute_mixed_layout(app, index, &clean) {
        let safe_zoom = zoom.max(0.05);
        let size_px = Vec2::new(
            mixed.content_width as f32 * safe_zoom,
            mixed.total_height as f32 * safe_zoom,
        );
        let geom =
            text_selection_geometry_from_size_in_clip(&clean, xf, zoom, size_px, Rect::EVERYTHING);
        if !geom.contains_screen_pos(screen_pos, 4.0) {
            return None;
        }
        let local = (geom.rot.inverse() * (screen_pos - geom.origin)).to_pos2();
        let mut min_row_dist_sq = f32::INFINITY;
        for r in mixed_text_hit_rects_px(&mixed, zoom) {
            min_row_dist_sq = min_row_dist_sq.min(rect_distance_sq(local, r));
        }
        let content_area = (size_px.x.max(8.0) * size_px.y.max(8.0)).max(1.0);
        return Some(score_text_hit_candidate(
            index,
            &clean,
            &geom,
            content_area,
            min_row_dist_sq,
        ));
    }
    let galley = layout_text_item_galley(painter, doc_width, &clean, zoom, Color32::WHITE, None);
    let geom = text_selection_geometry_from_galley(&clean, xf, zoom, &galley);
    if !geom.contains_screen_pos(screen_pos, 4.0) {
        return None;
    }
    let aligned_local = (geom.rot.inverse() * (screen_pos - geom.origin)).to_pos2()
        + Vec2::new(galley.rect.left(), 0.0);
    let mut min_row_dist_sq = f32::INFINITY;
    for placed in &galley.rows {
        let r = placed.rect();
        if r.width() > 0.5 || !placed.row.glyphs.is_empty() {
            min_row_dist_sq = min_row_dist_sq.min(rect_distance_sq(aligned_local, r));
        }
    }
    for (_para_idx, _kind, prefix_rect) in collect_list_prefix_rects(&galley, &clean.text) {
        min_row_dist_sq = min_row_dist_sq.min(rect_distance_sq(aligned_local, prefix_rect));
    }
    let content_area = (galley.size().x.max(8.0) * galley.size().y.max(8.0)).max(1.0);
    Some(score_text_hit_candidate(
        index,
        &clean,
        &geom,
        content_area,
        min_row_dist_sq,
    ))
}

fn stroke_broadphase_screen_rect(stroke: &InkStroke, xf: Affine2) -> Option<Rect> {
    let b = valid_stroke_page_bounds(stroke)?;
    let min_s = xf.to_screen(Point::new(b.x, b.y));
    let max_s = xf.to_screen(Point::new(b.right(), b.bottom()));
    let left = min_s.x.min(max_s.x) as f32;
    let top = min_s.y.min(max_s.y) as f32;
    let right = min_s.x.max(max_s.x) as f32;
    let bottom = min_s.y.max(max_s.y) as f32;
    if left.is_finite() && top.is_finite() && right.is_finite() && bottom.is_finite() {
        Some(Rect::from_min_max(pos2(left, top), pos2(right, bottom)))
    } else {
        None
    }
}

fn stroke_hit_detail(
    index: usize,
    stroke: &InkStroke,
    pointer: Pos2,
    xf: Affine2,
    zoom: f32,
) -> Option<HitCandidate> {
    let safe_zoom = zoom.max(0.05);
    let stroke_px = (stroke.pen.size * safe_zoom).clamp(1.0, 96.0);
    let tolerance = 7.0 + (stroke.pen.size * safe_zoom * 0.5).clamp(0.5, 48.0);
    if let Some(broadphase) = stroke_broadphase_screen_rect(stroke, xf)
        && !broadphase.expand(tolerance + 4.0).contains(pointer)
    {
        return None;
    }
    let tolerance_sq = f64::from(tolerance).powi(2);
    let core_tolerance = (stroke_px * 0.5 + 2.0).min(tolerance);

    let mut min_dist_sq = f64::INFINITY;
    let mut total_len_px = 0.0_f32;
    let mut previous: Option<Pos2> = None;
    for sample in stroke.smoothed_points.iter() {
        let screen = xf.to_screen(sample.point());
        let point = pos2(screen.x as f32, screen.y as f32);
        if !point.x.is_finite() || !point.y.is_finite() {
            continue;
        }
        if let Some(start) = previous {
            total_len_px += start.distance(point);
            min_dist_sq = min_dist_sq.min(distance_sq_to_segment(pointer, start, point));
        }
        previous = Some(point);
    }
    if total_len_px == 0.0
        && let Some(point) = previous
    {
        min_dist_sq = min_dist_sq.min(distance_sq_to_segment(pointer, point, point));
    }
    if min_dist_sq > tolerance_sq {
        return None;
    }
    let dist = min_dist_sq.sqrt() as f32;
    let is_hl = stroke.pen.kind == PenKind::Highlighter;
    Some(HitCandidate {
        object: SelectedObject::Stroke(stroke.id),
        tier: if is_hl {
            HitTier::HighlighterStroke
        } else {
            HitTier::DirectForeground
        },
        core_hit: dist <= core_tolerance,
        screen_area: (total_len_px.max(stroke_px) * stroke_px.max(6.0)).max(1.0),
        norm_dist: (dist / tolerance).clamp(0.0, 1.0),
        paint_rank: papercraft_doc::element_layer_rank(
            if is_hl {
                papercraft_doc::LayerElementKind::Highlighter
            } else {
                papercraft_doc::LayerElementKind::Ink
            },
            stroke.z_order,
            index,
        ),
    })
}

fn image_hit_detail(
    index: usize,
    image: &PageImage,
    screen_pos: Pos2,
    xf: Affine2,
    zoom: f32,
) -> Option<HitCandidate> {
    if !image_hit_test(image, screen_pos, xf) {
        return None;
    }
    let clean = image.sanitized();
    let safe_zoom = zoom.max(0.05);
    let screen_area =
        ((clean.width as f32 * safe_zoom).max(1.0)) * ((clean.height as f32 * safe_zoom).max(1.0));
    Some(HitCandidate {
        object: SelectedObject::Image(index),
        tier: HitTier::BackgroundArea,
        core_hit: true,
        screen_area,
        norm_dist: 0.5,
        paint_rank: papercraft_doc::element_layer_rank(
            papercraft_doc::LayerElementKind::Image,
            clean.z_order,
            index,
        ),
    })
}

fn object_at_screen_position(
    app: &PaperCraftApp,
    painter: &egui::Painter,
    screen_pos: Pos2,
    xf: Affine2,
) -> Option<SelectedObject> {
    let mut best: Option<HitCandidate> = None;
    let mut consider = |cand: Option<HitCandidate>| {
        if let Some(cand) = cand
            && best.is_none_or(|cur| is_better_hit(&cand, &cur))
        {
            best = Some(cand);
        }
    };
    for (index, item) in app.session.doc.shapes.iter().enumerate() {
        consider(shape_hit_detail(index, item, screen_pos, xf, app.view.zoom));
    }
    for (index, item) in app.session.doc.texts.iter().enumerate() {
        consider(text_hit_detail(app, painter, index, item, screen_pos, xf));
    }
    for (index, stroke) in app.session.doc.strokes.iter().enumerate() {
        consider(stroke_hit_detail(
            index,
            stroke,
            screen_pos,
            xf,
            app.view.zoom,
        ));
    }
    for (index, image) in app.session.doc.images.iter().enumerate() {
        consider(image_hit_detail(
            index,
            image,
            screen_pos,
            xf,
            app.view.zoom,
        ));
    }
    best.map(|cand| cand.object)
}

fn handle_selection_press(
    app: &mut PaperCraftApp,
    ui: &egui::Ui,
    resp: &egui::Response,
    pos: Pos2,
    modifiers: egui::Modifiers,
    touch_id: Option<egui::TouchId>,
    is_pen: bool,
) -> bool {
    if !can_start_on_canvas(app, ui, resp, pos) {
        return false;
    }
    if crate::selection_popup::blocks_canvas_at(app, pos) {
        return false;
    }
    let painter = ui.painter_at(resp.rect);
    let xf = page_affine(app);
    let page_pt = xf.to_page(Point::new(f64::from(pos.x), f64::from(pos.y)));
    if page_pt.is_finite() {
        app.view.last_canvas_page_pos = Some([page_pt.x, page_pt.y]);
    }
    if touch_id.is_none()
        && modifiers.command
        && !modifiers.shift
        && selection_handle_for_app(app, &painter, xf, pos).is_none()
        && let Some(url) = link_at_screen_pos(app, &painter, pos, xf)
    {
        let _ = crate::open_external_url(app, ui.ctx(), &url);
        return false;
    }
    if touch_id.is_none()
        && !modifiers.command
        && !modifiers.shift
        && selection_handle_for_app(app, &painter, xf, pos).is_none()
        && let Some((index, paragraph_index)) = checkbox_at_screen_pos(app, &painter, pos, xf)
    {
        let _ = app.session.execute(
            "text.toggleCheckbox",
            &serde_json::json!({ "index": index, "paragraph_index": paragraph_index }),
        );
        return false;
    }
    if touch_id.is_none()
        && ui.input(|i| {
            i.pointer
                .button_double_clicked(egui::PointerButton::Primary)
        })
        && selection_handle_for_app(app, &painter, xf, pos).is_none()
    {
        match object_at_screen_position(app, &painter, pos, xf) {
            Some(SelectedObject::Text(index)) => {
                if let Some(item) = app.session.doc.texts.get(index).cloned() {
                    app.view.selection_drag = None;
                    start_editing_text_item(app, index, &item);
                    return false;
                }
            }
            Some(SelectedObject::Image(index))
                if app
                    .session
                    .doc
                    .images
                    .get(index)
                    .is_some_and(|im| im.is_math()) =>
            {
                app.view.selection_drag = None;
                let _ = edit_math_image_as_text(app, index);
                return false;
            }
            _ => {}
        }
    }
    begin_selection_drag(
        app,
        &painter,
        pos,
        modifiers,
        touch_id,
        ui.input(|i| i.time),
        is_pen,
    );
    true
}

fn handle_selection_input(
    app: &mut PaperCraftApp,
    ui: &egui::Ui,
    resp: &egui::Response,
    events: &[egui::Event],
) {
    let ui_rotate_snap = ui.input(|i| i.modifiers.shift || i.modifiers.ctrl || i.modifiers.command)
        || app.view.touch_constraint_active;
    let ui_constrain = ui_rotate_snap || app.session.prefs.lock_proportions_on_resize;
    let ui_bypass_snap = ui.input(|i| i.modifiers.alt);
    let mut active_rotate_snap = ui_rotate_snap;
    let mut active_constrain = ui_constrain;
    let mut active_bypass_snap = ui_bypass_snap;
    let mut saw_touch_start = false;
    for (index, event) in events.iter().enumerate() {
        match *event {
            egui::Event::ModifiersChanged(modifiers) => {
                active_rotate_snap = modifiers.shift
                    || modifiers.ctrl
                    || modifiers.command
                    || app.view.touch_constraint_active;
                active_constrain =
                    active_rotate_snap || app.session.prefs.lock_proportions_on_resize;
                active_bypass_snap = modifiers.alt;
            }
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers,
            } => {
                active_rotate_snap =
                    ui_rotate_snap || modifiers.shift || modifiers.ctrl || modifiers.command;
                active_constrain =
                    active_rotate_snap || app.session.prefs.lock_proportions_on_resize;
                active_bypass_snap = ui_bypass_snap || modifiers.alt;
                if pointer_press_is_hover_phantom(app)
                    || pointer_press_superseded_by_following_touch(app, events, index, pos)
                    || (saw_touch_start
                        && app
                            .view
                            .selection_drag
                            .as_ref()
                            .is_some_and(|d| d.touch_id.is_some()))
                {
                    continue;
                }
                if !handle_selection_press(
                    app,
                    ui,
                    resp,
                    pos,
                    modifiers,
                    None,
                    app.stylus.is_pen_in_proximity(),
                ) {
                    return;
                }
            }
            egui::Event::PointerMoved(pos) => {
                if app
                    .view
                    .selection_drag
                    .as_ref()
                    .is_some_and(|drag| drag.touch_id.is_none())
                {
                    update_selection_drag(
                        app,
                        pos,
                        active_constrain,
                        active_rotate_snap,
                        active_bypass_snap,
                    );
                }
            }
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers,
            } if app
                .view
                .selection_drag
                .as_ref()
                .is_some_and(|drag| drag.touch_id.is_none()) =>
            {
                active_rotate_snap =
                    ui_rotate_snap || modifiers.shift || modifiers.ctrl || modifiers.command;
                active_constrain =
                    active_rotate_snap || app.session.prefs.lock_proportions_on_resize;
                active_bypass_snap = ui_bypass_snap || modifiers.alt;
                let dragged_far = match app.view.selection_drag.as_ref().map(|d| &d.mode) {
                    Some(crate::SelectionDragMode::Lasso { dragged, .. }) => *dragged,
                    Some(crate::SelectionDragMode::Marquee { start, current, .. }) => {
                        pos2(start[0], start[1]).distance_sq(pos2(current[0], current[1])) >= 16.0
                    }
                    _ => false,
                };
                update_selection_drag(
                    app,
                    pos,
                    active_constrain,
                    active_rotate_snap,
                    active_bypass_snap,
                );
                let painter = ui.painter_at(resp.rect);
                let xf = page_affine(app);
                finish_selection_drag(app, &painter, xf);
                if !dragged_far
                    && ui.input(|i| {
                        i.pointer
                            .button_double_clicked(egui::PointerButton::Primary)
                    })
                    && selection_handle_for_app(app, &painter, xf, pos).is_none()
                {
                    match object_at_screen_position(app, &painter, pos, xf) {
                        Some(SelectedObject::Text(index)) => {
                            if let Some(item) = app.session.doc.texts.get(index).cloned() {
                                start_editing_text_item(app, index, &item);
                                return;
                            }
                        }
                        Some(SelectedObject::Image(index))
                            if app
                                .session
                                .doc
                                .images
                                .get(index)
                                .is_some_and(|im| im.is_math()) =>
                        {
                            app.view.selection_drag = None;
                            let _ = edit_math_image_as_text(app, index);
                            return;
                        }
                        _ => {}
                    }
                }
            }
            egui::Event::PointerGone
                if app
                    .view
                    .selection_drag
                    .as_ref()
                    .is_some_and(|drag| drag.touch_id.is_none()) =>
            {
                finish_selection_drag(app, &ui.painter_at(resp.rect), page_affine(app));
            }
            egui::Event::Touch {
                id,
                phase: egui::TouchPhase::Start,
                pos,
                force,
                ..
            } => {
                let secondary_on_active_drag =
                    app.view.selection_drag.as_ref().is_some_and(|drag| {
                        drag.touch_id != Some(id)
                            && (app.view.touch_constraint_active
                                || (matches!(drag.mode, crate::SelectionDragMode::Rotate { .. })
                                    && !app.stylus.is_pen_touch(id, force)))
                    });
                if secondary_on_active_drag {
                    app.view.touch_constraint_active = true;
                    active_rotate_snap = true;
                    active_constrain = true;
                    continue;
                }
                saw_touch_start = true;
                let is_pen = app.stylus.is_pen_touch(id, force);
                if touch_start_claims_stroke(app, events, index, id, force)
                    && !handle_selection_press(
                        app,
                        ui,
                        resp,
                        pos,
                        egui::Modifiers::NONE,
                        Some(id),
                        is_pen,
                    )
                {
                    return;
                }
            }
            egui::Event::Touch {
                id,
                phase: egui::TouchPhase::Move,
                pos,
                ..
            } if app
                .view
                .selection_drag
                .as_ref()
                .is_some_and(|drag| drag.touch_id == Some(id)) =>
            {
                update_selection_drag(
                    app,
                    pos,
                    active_constrain,
                    active_rotate_snap,
                    active_bypass_snap,
                );
            }
            egui::Event::Touch {
                id,
                phase: egui::TouchPhase::End | egui::TouchPhase::Cancel,
                pos,
                ..
            } if app
                .view
                .selection_drag
                .as_ref()
                .is_some_and(|drag| drag.touch_id == Some(id)) =>
            {
                update_selection_drag(
                    app,
                    pos,
                    active_constrain,
                    active_rotate_snap,
                    active_bypass_snap,
                );
                finish_selection_drag(app, &ui.painter_at(resp.rect), page_affine(app));
            }
            _ => {}
        }
    }
    let reeval = app
        .view
        .selection_drag
        .as_ref()
        .and_then(|drag| match &drag.mode {
            crate::SelectionDragMode::Move {
                last_pointer,
                last_bypass_snap,
                ..
            } if active_bypass_snap != *last_bypass_snap => Some(*last_pointer),
            crate::SelectionDragMode::Resize {
                last_pointer,
                last_constrained,
                last_bypass_snap,
                ..
            } if active_constrain != *last_constrained
                || active_bypass_snap != *last_bypass_snap =>
            {
                Some(*last_pointer)
            }
            crate::SelectionDragMode::ResizeTextWidth {
                last_pointer,
                last_bypass_snap,
                ..
            } if active_bypass_snap != *last_bypass_snap => Some(*last_pointer),
            crate::SelectionDragMode::Rotate {
                last_pointer,
                last_snapped,
                ..
            } if active_rotate_snap != *last_snapped => Some(*last_pointer),
            _ => None,
        });
    if let Some(last_ptr) = reeval {
        update_selection_drag(
            app,
            pos2(last_ptr[0], last_ptr[1]),
            active_constrain,
            active_rotate_snap,
            active_bypass_snap,
        );
    }
}

fn bounds_from_page_points(points: impl IntoIterator<Item = Point>, xf: Affine2) -> Option<Rect> {
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    let mut count = 0_usize;
    for point in points {
        let screen = xf.to_screen(point);
        let x = screen.x as f32;
        let y = screen.y as f32;
        if !x.is_finite() || !y.is_finite() {
            continue;
        }
        min_x = min_x.min(x);
        min_y = min_y.min(y);
        max_x = max_x.max(x);
        max_y = max_y.max(y);
        count = count.saturating_add(1);
    }
    (count > 0).then(|| Rect::from_min_max(pos2(min_x, min_y), pos2(max_x, max_y)))
}

fn union_screen_bounds(bounds: Option<Rect>, next: Rect) -> Option<Rect> {
    Some(match bounds {
        Some(current) => Rect::from_min_max(
            pos2(
                current.left().min(next.left()),
                current.top().min(next.top()),
            ),
            pos2(
                current.right().max(next.right()),
                current.bottom().max(next.bottom()),
            ),
        ),
        None => next,
    })
}

fn stroke_screen_bounds(stroke: &InkStroke, app: &PaperCraftApp, xf: Affine2) -> Option<Rect> {
    let bounds = bounds_from_page_points(
        stroke.smoothed_points.iter().map(|sample| sample.point()),
        xf,
    )?;
    Some(bounds.expand((stroke.pen.size * app.view.zoom * 0.5).clamp(1.0, 64.0)))
}

fn shape_screen_bounds(shape: &GeometricShape, app: &PaperCraftApp, xf: Affine2) -> Option<Rect> {
    let bounds = bounds_from_page_points(
        shape
            .path_segments()
            .into_iter()
            .flat_map(|(points, _)| points),
        xf,
    )?;
    Some(bounds.expand((shape.width * app.view.zoom * 0.5).clamp(1.0, 48.0)))
}

fn image_screen_bounds(image: &PageImage, xf: Affine2) -> Option<Rect> {
    bounds_from_page_points(image.corners(), xf)
}

fn image_hit_test(image: &PageImage, screen_pos: Pos2, xf: Affine2) -> bool {
    let clean = image.sanitized();
    let page_pt = xf.to_page(Point::new(f64::from(screen_pos.x), f64::from(screen_pos.y)));
    let center = clean.center();
    let dx = page_pt.x - center.x;
    let dy = page_pt.y - center.y;
    let (sin, cos) = (-clean.angle_degrees.to_radians()).sin_cos();
    let lx = dx * cos - dy * sin;
    let ly = dx * sin + dy * cos;
    lx.abs() <= clean.width * 0.5 && ly.abs() <= clean.height * 0.5
}

fn selected_object_bounds(
    app: &PaperCraftApp,
    painter: &egui::Painter,
    object: SelectedObject,
    xf: Affine2,
) -> Option<Rect> {
    match object {
        SelectedObject::Stroke(id) => {
            let stroke = app
                .session
                .doc
                .strokes
                .iter()
                .find(|stroke| stroke.id == id)?;
            stroke_screen_bounds(stroke, app, xf)
        }
        SelectedObject::Shape(index) => {
            let shape = app.session.doc.shapes.get(index)?.as_ref().sanitized();
            shape_screen_bounds(&shape, app, xf)
        }
        SelectedObject::Text(index) => {
            let item = app.session.doc.texts.get(index)?.as_ref().sanitized();
            Some(text_item_bounds(
                painter,
                app.session.doc.width,
                &item,
                xf,
                app.view.zoom,
            ))
        }
        SelectedObject::Image(index) => {
            let image = app.session.doc.images.get(index)?.as_ref().sanitized();
            image_screen_bounds(&image, xf)
        }
    }
}

fn selected_objects_bounds(
    app: &PaperCraftApp,
    painter: &egui::Painter,
    xf: Affine2,
) -> Option<Rect> {
    let mut bounds: Option<Rect> = None;
    if app.view.selected_objects.is_empty() {
        return app
            .view
            .selected_object
            .and_then(|object| selected_object_bounds(app, painter, object, xf));
    }
    let mut stroke_ids = HashSet::new();
    for &object in &app.view.selected_objects {
        match object {
            SelectedObject::Stroke(id) => {
                stroke_ids.insert(id);
            }
            SelectedObject::Shape(index) => {
                if let Some(shape) = app.session.doc.shapes.get(index)
                    && let Some(next) = shape_screen_bounds(&shape.as_ref().sanitized(), app, xf)
                {
                    bounds = union_screen_bounds(bounds, next);
                }
            }
            SelectedObject::Text(index) => {
                if let Some(item) = app.session.doc.texts.get(index) {
                    let next = text_item_bounds(
                        painter,
                        app.session.doc.width,
                        &item.as_ref().sanitized(),
                        xf,
                        app.view.zoom,
                    );
                    bounds = union_screen_bounds(bounds, next);
                }
            }
            SelectedObject::Image(index) => {
                if let Some(image) = app.session.doc.images.get(index)
                    && let Some(next) = image_screen_bounds(&image.as_ref().sanitized(), xf)
                {
                    bounds = union_screen_bounds(bounds, next);
                }
            }
        }
    }
    for stroke in &app.session.doc.strokes {
        if stroke_ids.contains(&stroke.id)
            && let Some(next) = stroke_screen_bounds(stroke, app, xf)
        {
            bounds = union_screen_bounds(bounds, next);
        }
    }
    bounds
}

fn page_rect_from_points(points: impl IntoIterator<Item = Point>) -> Option<crate::snap::PageRect> {
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    let mut count = 0_usize;
    for pt in points {
        if !pt.is_finite() {
            continue;
        }
        min_x = min_x.min(pt.x);
        min_y = min_y.min(pt.y);
        max_x = max_x.max(pt.x);
        max_y = max_y.max(pt.y);
        count += 1;
    }
    if count == 0 {
        None
    } else {
        crate::snap::PageRect::from_min_max(min_x, min_y, max_x, max_y)
    }
}

fn shape_page_bounds(shape: &GeometricShape) -> Option<crate::snap::PageRect> {
    page_rect_from_points(shape.path_segments().into_iter().flat_map(|(pts, _)| pts))
}

fn text_page_bounds(
    app: &PaperCraftApp,
    painter: &egui::Painter,
    index: usize,
    item: &TextItem,
    xf: Affine2,
) -> Option<crate::snap::PageRect> {
    let geom = text_selection_geometry_cached(app, painter, index, item, xf);
    page_rect_from_points(
        geom.corners
            .into_iter()
            .map(|c| xf.to_page(Point::new(f64::from(c.x), f64::from(c.y)))),
    )
}

fn stroke_page_bounds(stroke: &InkStroke) -> Option<crate::snap::PageRect> {
    if stroke.smoothed_points.is_empty() {
        page_rect_from_points(stroke.raw_points.iter().map(|s| s.point()))
    } else {
        page_rect_from_points(stroke.smoothed_points.iter().map(|s| s.point()))
    }
}

fn object_page_bounds(
    app: &PaperCraftApp,
    painter: &egui::Painter,
    object: SelectedObject,
    xf: Affine2,
) -> Option<crate::snap::PageRect> {
    match object {
        SelectedObject::Stroke(id) => app
            .session
            .doc
            .strokes
            .iter()
            .find(|s| s.id == id)
            .and_then(|s| stroke_page_bounds(s.as_ref())),
        SelectedObject::Shape(index) => app
            .session
            .doc
            .shapes
            .get(index)
            .and_then(|s| shape_page_bounds(&s.as_ref().sanitized())),
        SelectedObject::Text(index) => app
            .session
            .doc
            .texts
            .get(index)
            .and_then(|t| text_page_bounds(app, painter, index, &t.as_ref().sanitized(), xf)),
        SelectedObject::Image(index) => app
            .session
            .doc
            .images
            .get(index)
            .and_then(|img| page_rect_from_points(img.as_ref().sanitized().corners())),
    }
}

fn selected_objects_page_bounds(
    app: &PaperCraftApp,
    painter: &egui::Painter,
    xf: Affine2,
) -> Option<crate::snap::PageRect> {
    let mut bounds: Option<crate::snap::PageRect> = None;
    let items: Vec<SelectedObject> = if !app.view.selected_objects.is_empty() {
        app.view.selected_objects.clone()
    } else {
        app.view.selected_object.into_iter().collect()
    };
    for obj in items {
        if let Some(next) = object_page_bounds(app, painter, obj, xf) {
            bounds = Some(match bounds {
                Some(cur) => cur.union(next),
                None => next,
            });
        }
    }
    bounds
}

fn push_rect_alignment_targets(
    targets: &mut crate::snap::AlignmentTargets,
    rect: crate::snap::PageRect,
) {
    if !rect.is_valid() {
        return;
    }
    let cx = rect.center_x();
    let cy = rect.center_y();
    for x in [rect.min_x, cx, rect.max_x] {
        targets.x_targets.push(crate::snap::AxisTarget {
            coord: x,
            span_min: rect.min_y,
            span_max: rect.max_y,
        });
    }
    for y in [rect.min_y, cy, rect.max_y] {
        targets.y_targets.push(crate::snap::AxisTarget {
            coord: y,
            span_min: rect.min_x,
            span_max: rect.max_x,
        });
    }
}

fn collect_alignment_targets(
    app: &PaperCraftApp,
    painter: &egui::Painter,
    xf: Affine2,
    exclude_selected: bool,
) -> crate::snap::AlignmentTargets {
    let mut targets = crate::snap::AlignmentTargets::default();
    let w = f64::from(app.session.doc.width.max(1));
    let h = f64::from(app.session.doc.height.max(1));
    for x in [0.0, w * 0.5, w] {
        targets.x_targets.push(crate::snap::AxisTarget {
            coord: x,
            span_min: 0.0,
            span_max: h,
        });
    }
    for y in [0.0, h * 0.5, h] {
        targets.y_targets.push(crate::snap::AxisTarget {
            coord: y,
            span_min: 0.0,
            span_max: w,
        });
    }

    let selected_set: HashSet<SelectedObject> = if exclude_selected {
        let mut set: HashSet<SelectedObject> = app.view.selected_objects.iter().copied().collect();
        if let Some(single) = app.view.selected_object {
            set.insert(single);
        }
        set
    } else {
        HashSet::new()
    };

    const MAX_LAYOUT_TARGET_OBJECTS: usize = 128;
    let mut collected = 0_usize;

    for (idx, shape) in app.session.doc.shapes.iter().enumerate() {
        if collected >= MAX_LAYOUT_TARGET_OBJECTS {
            break;
        }
        if exclude_selected && selected_set.contains(&SelectedObject::Shape(idx)) {
            continue;
        }
        if let Some(rect) = shape_page_bounds(&shape.as_ref().sanitized()) {
            push_rect_alignment_targets(&mut targets, rect);
            collected += 1;
        }
    }
    for (idx, item) in app.session.doc.texts.iter().enumerate() {
        if collected >= MAX_LAYOUT_TARGET_OBJECTS {
            break;
        }
        if exclude_selected && selected_set.contains(&SelectedObject::Text(idx)) {
            continue;
        }
        if let Some(rect) = text_page_bounds(app, painter, idx, &item.as_ref().sanitized(), xf) {
            push_rect_alignment_targets(&mut targets, rect);
            collected += 1;
        }
    }
    for (idx, image) in app.session.doc.images.iter().enumerate() {
        if collected >= MAX_LAYOUT_TARGET_OBJECTS {
            break;
        }
        if exclude_selected && selected_set.contains(&SelectedObject::Image(idx)) {
            continue;
        }
        if let Some(rect) = page_rect_from_points(image.as_ref().sanitized().corners()) {
            push_rect_alignment_targets(&mut targets, rect);
            collected += 1;
        }
    }
    if app.session.doc.strokes.len() <= 32 {
        for stroke in &app.session.doc.strokes {
            if exclude_selected && selected_set.contains(&SelectedObject::Stroke(stroke.id)) {
                continue;
            }
            if let Some(rect) = stroke_page_bounds(stroke) {
                push_rect_alignment_targets(&mut targets, rect);
            }
        }
    }

    targets
}

const SELECTION_FRAME_PAD: f32 = 4.0;
const SELECTION_CORNER_HANDLE_RADIUS: f32 = 5.5;
const SELECTION_CORNER_HANDLE_OFFSET: f32 = SELECTION_FRAME_PAD;
const SELECTION_SIDE_HANDLE_THICKNESS: f32 = 6.5;
const SELECTION_SIDE_HANDLE_MIN_LEN: f32 = 8.0;
const SELECTION_SIDE_HANDLE_MAX_LEN: f32 = 20.0;
const SELECTION_SIDE_HANDLE_MIN_EDGE: f32 = 24.0;
const SELECTION_SIDE_HANDLE_OFFSET: f32 = SELECTION_FRAME_PAD;
const SELECTION_ROTATE_HANDLE_RADIUS: f32 = 12.0;
const SELECTION_ROTATE_HANDLE_OFFSET: f32 = 34.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum SelectionHandleVisual {
    Corner(usize),
    Side(usize),
    Rotate,
}

#[derive(Clone, Copy)]
struct HandleStyle<'a> {
    angle: f32,
    rot: egui::emath::Rot2,
    t: &'a Tokens,
    active: bool,
}

fn non_text_corner_handles(bounds: Rect) -> [Pos2; 4] {
    let frame = bounds.expand(SELECTION_CORNER_HANDLE_OFFSET);
    [
        frame.left_top(),
        frame.right_top(),
        frame.left_bottom(),
        frame.right_bottom(),
    ]
}

fn non_text_side_handles(bounds: Rect) -> [(Pos2, Vec2); 4] {
    let frame = bounds.expand(SELECTION_SIDE_HANDLE_OFFSET);
    let pill_h =
        (frame.height() - 18.0).clamp(SELECTION_SIDE_HANDLE_MIN_LEN, SELECTION_SIDE_HANDLE_MAX_LEN);
    let pill_w =
        (frame.width() - 18.0).clamp(SELECTION_SIDE_HANDLE_MIN_LEN, SELECTION_SIDE_HANDLE_MAX_LEN);
    let th = SELECTION_SIDE_HANDLE_THICKNESS;
    [
        (pos2(frame.left(), frame.center().y), Vec2::new(th, pill_h)),
        (pos2(frame.right(), frame.center().y), Vec2::new(th, pill_h)),
        (pos2(frame.center().x, frame.top()), Vec2::new(pill_w, th)),
        (
            pos2(frame.center().x, frame.bottom()),
            Vec2::new(pill_w, th),
        ),
    ]
}

fn non_text_side_handle_visible(bounds: Rect, idx: usize) -> bool {
    let frame = bounds.expand(SELECTION_SIDE_HANDLE_OFFSET);
    if idx < 2 {
        frame.height() >= SELECTION_SIDE_HANDLE_MIN_EDGE
    } else {
        frame.width() >= SELECTION_SIDE_HANDLE_MIN_EDGE
    }
}

fn rotation_handle_center_in_clip(bounds: Rect, clip_rect: Rect) -> Pos2 {
    let below_y = bounds.bottom() + SELECTION_ROTATE_HANDLE_OFFSET;
    let above_y = bounds.top() - SELECTION_ROTATE_HANDLE_OFFSET;
    let margin = SELECTION_ROTATE_HANDLE_RADIUS + 6.0;
    let fits_below = !clip_rect.bottom().is_finite() || below_y + margin <= clip_rect.bottom();
    let fits_above = !clip_rect.top().is_finite() || above_y - margin >= clip_rect.top();
    let y = if fits_below || !fits_above {
        below_y
    } else {
        above_y
    };
    pos2(bounds.center().x, y)
}

#[cfg_attr(not(test), allow(dead_code))]
fn non_text_rotation_handle_center(bounds: Rect) -> Pos2 {
    rotation_handle_center_in_clip(bounds, Rect::EVERYTHING)
}

fn resize_cursor_for_angle(angle_degrees: f64) -> egui::CursorIcon {
    let a = angle_degrees.rem_euclid(180.0);
    if !(22.5..157.5).contains(&a) {
        egui::CursorIcon::ResizeHorizontal
    } else if a < 67.5 {
        egui::CursorIcon::ResizeNwSe
    } else if a < 112.5 {
        egui::CursorIcon::ResizeVertical
    } else {
        egui::CursorIcon::ResizeNeSw
    }
}

fn rotated_capsule_points(center: Pos2, size: Vec2, rot: egui::emath::Rot2) -> Vec<Pos2> {
    let w = if size.x.is_finite() {
        size.x.max(1.0)
    } else {
        1.0
    };
    let h = if size.y.is_finite() {
        size.y.max(1.0)
    } else {
        1.0
    };
    let radius = (w.min(h) * 0.5).max(0.5);
    const ARC_STEPS: usize = 6;
    let mut pts = Vec::with_capacity((ARC_STEPS + 1) * 2);
    if h >= w {
        let half_spine = ((h - w) * 0.5).max(0.0);
        for step in 0..=ARC_STEPS {
            let frac = step as f32 / ARC_STEPS as f32;
            let theta = std::f32::consts::PI + frac * std::f32::consts::PI;
            let local = Vec2::new(radius * theta.cos(), -half_spine + radius * theta.sin());
            pts.push(center + rot * local);
        }
        for step in 0..=ARC_STEPS {
            let frac = step as f32 / ARC_STEPS as f32;
            let theta = frac * std::f32::consts::PI;
            let local = Vec2::new(radius * theta.cos(), half_spine + radius * theta.sin());
            pts.push(center + rot * local);
        }
    } else {
        let half_spine = ((w - h) * 0.5).max(0.0);
        for step in 0..=ARC_STEPS {
            let frac = step as f32 / ARC_STEPS as f32;
            let theta = -std::f32::consts::FRAC_PI_2 + frac * std::f32::consts::PI;
            let local = Vec2::new(half_spine + radius * theta.cos(), radius * theta.sin());
            pts.push(center + rot * local);
        }
        for step in 0..=ARC_STEPS {
            let frac = step as f32 / ARC_STEPS as f32;
            let theta = std::f32::consts::FRAC_PI_2 + frac * std::f32::consts::PI;
            let local = Vec2::new(-half_spine + radius * theta.cos(), radius * theta.sin());
            pts.push(center + rot * local);
        }
    }
    pts
}

fn paint_corner_handle(painter: &egui::Painter, center: Pos2, style: HandleStyle<'_>) {
    let radius = if style.active {
        SELECTION_CORNER_HANDLE_RADIUS + 1.0
    } else {
        SELECTION_CORNER_HANDLE_RADIUS
    };
    let fill = if style.active {
        style.t.accent_soft
    } else {
        style.t.field_bg
    };
    let stroke_w = if style.active { 1.85 } else { 1.5 };
    let halo = style.t.panel_bg.gamma_multiply(0.7);
    painter.circle_stroke(center, radius + 0.9, Stroke::new(1.3, halo));
    painter.circle_filled(center, radius, fill);
    painter.circle_stroke(center, radius, Stroke::new(stroke_w, style.t.accent));
}

fn paint_edge_pill_handle(
    painter: &egui::Painter,
    center: Pos2,
    size: Vec2,
    style: HandleStyle<'_>,
) {
    let adj_size = if style.active {
        if size.x >= size.y {
            Vec2::new(size.x + 2.0, size.y + 1.2)
        } else {
            Vec2::new(size.x + 1.2, size.y + 2.0)
        }
    } else {
        size
    };
    let fill = if style.active {
        style.t.accent_soft
    } else {
        style.t.field_bg
    };
    let stroke_w = if style.active { 1.85 } else { 1.5 };
    let halo = style.t.panel_bg.gamma_multiply(0.7);
    if style.angle.abs() <= f32::EPSILON {
        let handle = Rect::from_center_size(center, adj_size);
        let full_pill = CornerRadius::same(255);
        painter.rect_stroke(
            handle,
            full_pill,
            Stroke::new(stroke_w + 1.8, halo),
            StrokeKind::Middle,
        );
        painter.rect_filled(handle, full_pill, fill);
        painter.rect_stroke(
            handle,
            full_pill,
            Stroke::new(stroke_w, style.t.accent),
            StrokeKind::Middle,
        );
    } else {
        painter.add(egui::Shape::convex_polygon(
            rotated_capsule_points(center, adj_size + Vec2::splat(1.8), style.rot),
            Color32::TRANSPARENT,
            Stroke::new(1.3, halo),
        ));
        painter.add(egui::Shape::convex_polygon(
            rotated_capsule_points(center, adj_size, style.rot),
            fill,
            Stroke::new(stroke_w, style.t.accent),
        ));
    }
}

fn text_width_pill_len(box_height: f32) -> f32 {
    let frame_h = box_height + SELECTION_FRAME_PAD * 2.0;
    (frame_h - 18.0).clamp(SELECTION_SIDE_HANDLE_MIN_LEN, SELECTION_SIDE_HANDLE_MAX_LEN)
}

fn paint_width_pill_handle(
    painter: &egui::Painter,
    center: Pos2,
    box_height: f32,
    style: HandleStyle<'_>,
) {
    let pill_len = text_width_pill_len(box_height);
    paint_edge_pill_handle(
        painter,
        center,
        Vec2::new(SELECTION_SIDE_HANDLE_THICKNESS, pill_len),
        style,
    );
}

fn paint_rotation_handle(painter: &egui::Painter, handle: Pos2, t: &Tokens, active: bool) {
    let halo = t.panel_bg.gamma_multiply(0.72);
    let shadow = Color32::from_black_alpha(if t.is_dark { 64 } else { 22 });
    let radius = if active {
        SELECTION_ROTATE_HANDLE_RADIUS + 1.0
    } else {
        SELECTION_ROTATE_HANDLE_RADIUS
    };
    let fill = if active { t.accent_soft } else { t.field_bg };
    let stroke_w = if active { 1.85 } else { 1.5 };
    let icon_dim = if active { 13.5 } else { 12.5 };
    let icon_color = if active { t.accent_hover } else { t.accent };

    painter.circle_filled(handle + Vec2::new(0.0, 1.0), radius + 1.0, shadow);
    painter.circle_stroke(handle, radius + 0.9, Stroke::new(1.3, halo));
    painter.circle_filled(handle, radius, fill);
    painter.circle_stroke(handle, radius, Stroke::new(stroke_w, t.accent));
    paint_icon(
        painter,
        Rect::from_center_size(handle, Vec2::splat(icon_dim)),
        Icon::Sync,
        icon_color,
    );
}

const ROTATE_SNAP_STEP_DEGREES: f64 = 15.0;

fn normalize_signed_degrees(deg: f64) -> f64 {
    if !deg.is_finite() {
        return 0.0;
    }
    let norm = (deg + 180.0).rem_euclid(360.0) - 180.0;
    if norm.abs() < 1e-6 { 0.0 } else { norm }
}

fn selected_rotation_base_degrees(app: &PaperCraftApp) -> f64 {
    let single = if app.view.selected_objects.len() == 1 {
        app.view.selected_objects.first().copied()
    } else if app.view.selected_objects.is_empty() {
        app.view.selected_object
    } else {
        None
    };
    let deg = match single {
        Some(SelectedObject::Shape(idx)) => app.session.doc.shapes.get(idx).map_or(0.0, |shape| {
            let clean = shape.as_ref().sanitized();
            if matches!(clean.kind, ShapeKind::Line | ShapeKind::Arrow) {
                let dx = clean.x2 - clean.x1;
                let dy = clean.y2 - clean.y1;
                if dx.hypot(dy) > 1e-6 {
                    dy.atan2(dx).to_degrees() + clean.angle_degrees
                } else {
                    clean.angle_degrees
                }
            } else {
                clean.angle_degrees
            }
        }),
        Some(SelectedObject::Text(idx)) => app
            .session
            .doc
            .texts
            .get(idx)
            .map_or(0.0, |item| item.as_ref().sanitized().angle_degrees),
        Some(SelectedObject::Image(idx)) => app
            .session
            .doc
            .images
            .get(idx)
            .map_or(0.0, |item| item.as_ref().sanitized().angle_degrees),
        _ => 0.0,
    };
    normalize_signed_degrees(deg)
}

fn paint_rotation_angle_badge(
    painter: &egui::Painter,
    handle: Pos2,
    angle_degrees: f64,
    snapped: bool,
    prefer_below: bool,
    t: &Tokens,
) {
    if !handle.x.is_finite() || !handle.y.is_finite() || !angle_degrees.is_finite() {
        return;
    }
    let mut rounded = normalize_signed_degrees(angle_degrees).round() as i32;
    if rounded == -180 {
        rounded = 180;
    }
    let label = format!("{rounded}°");
    let text_col = if snapped { t.on_accent } else { t.text };
    let galley = painter.layout_no_wrap(label, FontId::monospace(11.0), text_col);
    let pad = Vec2::new(7.0, 3.0);
    let size = galley.size() + pad * 2.0;
    let clip = painter.clip_rect();
    let offset_y = SELECTION_ROTATE_HANDLE_RADIUS + 8.0 + size.y * 0.5;
    let below_y = handle.y + offset_y;
    let above_y = handle.y - offset_y;
    let fits_below = !clip.bottom().is_finite() || below_y + size.y * 0.5 <= clip.bottom() - 4.0;
    let fits_above = !clip.top().is_finite() || above_y - size.y * 0.5 >= clip.top() + 4.0;
    let center_y = if prefer_below {
        if fits_below || !fits_above {
            below_y
        } else {
            above_y
        }
    } else if fits_above || !fits_below {
        above_y
    } else {
        below_y
    };
    let min_x = clip.left() + 4.0 + size.x * 0.5;
    let max_x = (clip.right() - 4.0 - size.x * 0.5).max(min_x);
    let badge_rect = Rect::from_center_size(pos2(handle.x.clamp(min_x, max_x), center_y), size);
    let fill = if snapped { t.accent } else { t.panel_bg };
    let border = if snapped { t.accent } else { t.border };
    painter.rect_filled(badge_rect, CornerRadius::same(5), fill);
    painter.rect_stroke(
        badge_rect,
        CornerRadius::same(5),
        Stroke::new(1.0, border),
        StrokeKind::Inside,
    );
    painter.galley(badge_rect.min + pad, galley, text_col);
}

fn active_drag_handle_visual(app: &PaperCraftApp) -> Option<SelectionHandleVisual> {
    match app.view.selection_drag.as_ref().map(|d| &d.mode) {
        Some(crate::SelectionDragMode::Rotate { .. }) => Some(SelectionHandleVisual::Rotate),
        Some(crate::SelectionDragMode::ResizeTextWidth { from_left, .. }) => {
            Some(SelectionHandleVisual::Side(usize::from(!*from_left)))
        }
        Some(crate::SelectionDragMode::Resize {
            resize_x,
            resize_y,
            sign,
            ..
        }) => match (*resize_x, *resize_y) {
            (true, true) => {
                let idx = usize::from(sign[0] > 0.0) + usize::from(sign[1] > 0.0) * 2;
                Some(SelectionHandleVisual::Corner(idx))
            }
            (true, false) => Some(SelectionHandleVisual::Side(usize::from(sign[0] > 0.0))),
            (false, true) => Some(SelectionHandleVisual::Side(2 + usize::from(sign[1] > 0.0))),
            (false, false) => None,
        },
        _ => None,
    }
}

fn paint_selection_handles(
    painter: &egui::Painter,
    bounds: Rect,
    rotate_handle: Pos2,
    t: &Tokens,
    active_handle: Option<SelectionHandleVisual>,
) {
    let identity = egui::emath::Rot2::IDENTITY;
    for (idx, (center, size)) in non_text_side_handles(bounds).into_iter().enumerate() {
        if !non_text_side_handle_visible(bounds, idx) {
            continue;
        }
        paint_edge_pill_handle(
            painter,
            center,
            size,
            HandleStyle {
                angle: 0.0,
                rot: identity,
                t,
                active: active_handle == Some(SelectionHandleVisual::Side(idx)),
            },
        );
    }
    for (idx, corner) in non_text_corner_handles(bounds).into_iter().enumerate() {
        paint_corner_handle(
            painter,
            corner,
            HandleStyle {
                angle: 0.0,
                rot: identity,
                t,
                active: active_handle == Some(SelectionHandleVisual::Corner(idx)),
            },
        );
    }
    paint_rotation_handle(
        painter,
        rotate_handle,
        t,
        active_handle == Some(SelectionHandleVisual::Rotate),
    );
}

fn paint_text_selection_handles(
    painter: &egui::Painter,
    geom: &TextSelectionGeometry,
    t: &Tokens,
    active_handle: Option<SelectionHandleVisual>,
) {
    paint_width_pill_handle(
        painter,
        geom.left_mid,
        geom.box_size.y,
        HandleStyle {
            angle: geom.angle,
            rot: geom.rot,
            t,
            active: active_handle == Some(SelectionHandleVisual::Side(0)),
        },
    );
    paint_width_pill_handle(
        painter,
        geom.right_mid,
        geom.box_size.y,
        HandleStyle {
            angle: geom.angle,
            rot: geom.rot,
            t,
            active: active_handle == Some(SelectionHandleVisual::Side(1)),
        },
    );
    for (idx, corner) in geom.handle_corners.into_iter().enumerate() {
        paint_corner_handle(
            painter,
            corner,
            HandleStyle {
                angle: geom.angle,
                rot: geom.rot,
                t,
                active: active_handle == Some(SelectionHandleVisual::Corner(idx)),
            },
        );
    }
    paint_rotation_handle(
        painter,
        geom.rotate_handle,
        t,
        active_handle == Some(SelectionHandleVisual::Rotate),
    );
}

enum SelectionHandle {
    Rotate {
        pivot: Pos2,
    },
    Resize {
        pivot: Pos2,
        sign: [f32; 2],
        resize_x: bool,
        resize_y: bool,
        proportional: bool,
        cursor: egui::CursorIcon,
    },
    ResizeTextWidth {
        index: usize,
        from_left: bool,
        cursor: egui::CursorIcon,
    },
}

fn selected_single_text(app: &PaperCraftApp) -> Option<(usize, TextItem)> {
    let index = if app.view.selected_objects.len() == 1 {
        match app.view.selected_objects[0] {
            SelectedObject::Text(index) => Some(index),
            _ => None,
        }
    } else if app.view.selected_objects.is_empty() {
        match app.view.selected_object {
            Some(SelectedObject::Text(index)) => Some(index),
            _ => None,
        }
    } else {
        None
    }?;
    app.session
        .doc
        .texts
        .get(index)
        .map(|item| (index, item.as_ref().sanitized()))
}

#[derive(Clone, Copy)]
struct SelectionHandleHitRadii {
    corner_sq: f32,
    corner_priority_sq: f32,
    side_sq: f32,
    rotate_sq: f32,
}

fn selection_handle_hit_radii(app: &PaperCraftApp) -> SelectionHandleHitRadii {
    if app.view.touch_ergonomics_active {
        SelectionHandleHitRadii {
            corner_sq: 18.0 * 18.0,
            corner_priority_sq: 12.0 * 12.0,
            side_sq: 16.0 * 16.0,
            rotate_sq: (SELECTION_ROTATE_HANDLE_RADIUS + 9.0).powi(2),
        }
    } else {
        SelectionHandleHitRadii {
            corner_sq: 11.0 * 11.0,
            corner_priority_sq: (SELECTION_CORNER_HANDLE_RADIUS + 2.5).powi(2),
            side_sq: 9.5 * 9.5,
            rotate_sq: (SELECTION_ROTATE_HANDLE_RADIUS + 4.0).powi(2),
        }
    }
}

fn point_to_segment_dist_sq(pos: Pos2, a: Pos2, b: Pos2) -> f32 {
    if !pos.x.is_finite()
        || !pos.y.is_finite()
        || !a.x.is_finite()
        || !a.y.is_finite()
        || !b.x.is_finite()
        || !b.y.is_finite()
    {
        return f32::INFINITY;
    }
    let ab = b - a;
    let len_sq = ab.length_sq();
    if len_sq <= f32::EPSILON {
        return pos.distance_sq(a);
    }
    let t = ((pos - a).dot(ab) / len_sq).clamp(0.0, 1.0);
    let closest = a + ab * t;
    pos.distance_sq(closest)
}

fn pill_handle_dist_sq(center: Pos2, size: Vec2, rot: egui::emath::Rot2, pos: Pos2) -> f32 {
    let w = size.x.max(0.0);
    let h = size.y.max(0.0);
    let (half_spine, axis) = if w >= h {
        (((w - h) * 0.5).max(0.0), rot * Vec2::new(1.0, 0.0))
    } else {
        (((h - w) * 0.5).max(0.0), rot * Vec2::new(0.0, 1.0))
    };
    let a = center - axis * half_spine;
    let b = center + axis * half_spine;
    point_to_segment_dist_sq(pos, a, b)
}

fn pick_closest_handle(
    best: &mut Option<(f32, SelectionHandleVisual, SelectionHandle)>,
    dist_sq: f32,
    max_dist_sq: f32,
    visual: SelectionHandleVisual,
    handle: SelectionHandle,
) {
    if dist_sq <= max_dist_sq && best.as_ref().is_none_or(|(d, _, _)| dist_sq < *d) {
        *best = Some((dist_sq, visual, handle));
    }
}

fn non_text_handle_hit(
    bounds: Rect,
    clip_rect: Rect,
    pos: Pos2,
    radii: SelectionHandleHitRadii,
) -> Option<(SelectionHandleVisual, SelectionHandle)> {
    let rotate_handle = rotation_handle_center_in_clip(bounds, clip_rect);
    if rotate_handle.distance_sq(pos) <= radii.rotate_sq {
        return Some((
            SelectionHandleVisual::Rotate,
            SelectionHandle::Rotate {
                pivot: bounds.center(),
            },
        ));
    }
    let mut best: Option<(f32, SelectionHandleVisual, SelectionHandle)> = None;
    let handle_corners = non_text_corner_handles(bounds);
    let corner_specs = [
        (
            bounds.right_bottom(),
            [-1.0, -1.0],
            egui::CursorIcon::ResizeNwSe,
        ),
        (
            bounds.left_bottom(),
            [1.0, -1.0],
            egui::CursorIcon::ResizeNeSw,
        ),
        (
            bounds.right_top(),
            [-1.0, 1.0],
            egui::CursorIcon::ResizeNeSw,
        ),
        (bounds.left_top(), [1.0, 1.0], egui::CursorIcon::ResizeNwSe),
    ];
    for (idx, (&corner, (pivot, sign, cursor))) in
        handle_corners.iter().zip(corner_specs).enumerate()
    {
        pick_closest_handle(
            &mut best,
            corner.distance_sq(pos),
            radii.corner_sq,
            SelectionHandleVisual::Corner(idx),
            SelectionHandle::Resize {
                pivot,
                sign,
                resize_x: true,
                resize_y: true,
                proportional: false,
                cursor,
            },
        );
    }
    if best
        .as_ref()
        .is_some_and(|(dist_sq, _, _)| *dist_sq <= radii.corner_priority_sq)
    {
        return best.map(|(_, visual, handle)| (visual, handle));
    }
    let sides = non_text_side_handles(bounds);
    let side_pivots = [
        (
            pos2(bounds.right(), bounds.center().y),
            [-1.0, 0.0],
            true,
            false,
            egui::CursorIcon::ResizeHorizontal,
        ),
        (
            pos2(bounds.left(), bounds.center().y),
            [1.0, 0.0],
            true,
            false,
            egui::CursorIcon::ResizeHorizontal,
        ),
        (
            pos2(bounds.center().x, bounds.bottom()),
            [0.0, -1.0],
            false,
            true,
            egui::CursorIcon::ResizeVertical,
        ),
        (
            pos2(bounds.center().x, bounds.top()),
            [0.0, 1.0],
            false,
            true,
            egui::CursorIcon::ResizeVertical,
        ),
    ];
    let identity = egui::emath::Rot2::IDENTITY;
    for (idx, ((handle_pos, handle_size), (pivot, sign, resize_x, resize_y, cursor))) in
        sides.into_iter().zip(side_pivots).enumerate()
    {
        if !non_text_side_handle_visible(bounds, idx) {
            continue;
        }
        pick_closest_handle(
            &mut best,
            pill_handle_dist_sq(handle_pos, handle_size, identity, pos),
            radii.side_sq,
            SelectionHandleVisual::Side(idx),
            SelectionHandle::Resize {
                pivot,
                sign,
                resize_x,
                resize_y,
                proportional: false,
                cursor,
            },
        );
    }
    best.map(|(_, visual, handle)| (visual, handle))
}

fn text_handle_hit(
    index: usize,
    geom: &TextSelectionGeometry,
    pos: Pos2,
    radii: SelectionHandleHitRadii,
) -> Option<(SelectionHandleVisual, SelectionHandle)> {
    if geom.rotate_handle.distance_sq(pos) <= radii.rotate_sq {
        return Some((
            SelectionHandleVisual::Rotate,
            SelectionHandle::Rotate { pivot: geom.center },
        ));
    }
    let corner_specs = [
        (geom.corners[3], [-1.0, -1.0]),
        (geom.corners[2], [1.0, -1.0]),
        (geom.corners[1], [-1.0, 1.0]),
        (geom.corners[0], [1.0, 1.0]),
    ];
    let mut best: Option<(f32, SelectionHandleVisual, SelectionHandle)> = None;
    for (corner_idx, (&corner, (pivot, sign))) in
        geom.handle_corners.iter().zip(corner_specs).enumerate()
    {
        let diagonal_deg = if corner_idx == 0 || corner_idx == 3 {
            geom.angle_degrees + 45.0
        } else {
            geom.angle_degrees + 135.0
        };
        pick_closest_handle(
            &mut best,
            corner.distance_sq(pos),
            radii.corner_sq,
            SelectionHandleVisual::Corner(corner_idx),
            SelectionHandle::Resize {
                pivot,
                sign,
                resize_x: true,
                resize_y: true,
                proportional: true,
                cursor: resize_cursor_for_angle(diagonal_deg),
            },
        );
    }
    if best
        .as_ref()
        .is_some_and(|(dist_sq, _, _)| *dist_sq <= radii.corner_priority_sq)
    {
        return best.map(|(_, visual, handle)| (visual, handle));
    }
    let width_cursor = resize_cursor_for_angle(geom.angle_degrees);
    let pill_size = Vec2::new(
        SELECTION_SIDE_HANDLE_THICKNESS,
        text_width_pill_len(geom.box_size.y),
    );
    for (idx, (mid, from_left)) in [(geom.left_mid, true), (geom.right_mid, false)]
        .into_iter()
        .enumerate()
    {
        pick_closest_handle(
            &mut best,
            pill_handle_dist_sq(mid, pill_size, geom.rot, pos),
            radii.side_sq,
            SelectionHandleVisual::Side(idx),
            SelectionHandle::ResizeTextWidth {
                index,
                from_left,
                cursor: width_cursor,
            },
        );
    }
    best.map(|(_, visual, handle)| (visual, handle))
}

fn selection_handle_for_app(
    app: &PaperCraftApp,
    painter: &egui::Painter,
    xf: Affine2,
    pos: Pos2,
) -> Option<SelectionHandle> {
    let radii = selection_handle_hit_radii(app);
    if let Some((index, item)) = selected_single_text(app) {
        let geom = text_selection_geometry_cached(app, painter, index, &item, xf);
        return text_handle_hit(index, &geom, pos, radii).map(|(_, h)| h);
    }
    let clip_rect = painter.clip_rect();
    selected_objects_bounds(app, painter, xf)
        .and_then(|bounds| non_text_handle_hit(bounds, clip_rect, pos, radii).map(|(_, h)| h))
}

fn set_selection(app: &mut PaperCraftApp, objects: Vec<SelectedObject>) {
    let objects = crate::expand_selection_for_groups(&app.session.doc, &objects);
    let mut unique = Vec::with_capacity(objects.len());
    let mut seen = HashSet::with_capacity(objects.len());
    for object in objects {
        if seen.insert(object) {
            unique.push(object);
        }
    }
    app.view.selected_object = if unique.len() == 1 {
        unique.first().copied()
    } else {
        None
    };
    app.view.selected_text = match app.view.selected_object {
        Some(SelectedObject::Text(index)) => Some(index),
        _ => None,
    };
    app.view.selected_objects = unique;
    app.view.text_style_open = false;
    app.view.text_insert_error = None;
}

fn toggle_selection_object(app: &mut PaperCraftApp, object: SelectedObject) -> bool {
    let members = crate::expand_selection_for_groups(&app.session.doc, &[object]);
    let mut selection = app.view.selected_objects.clone();
    let remove_members = members.iter().all(|member| selection.contains(member));
    if remove_members {
        selection.retain(|selected| !members.contains(selected));
    } else {
        selection.extend(members);
    }
    set_selection(app, selection);
    remove_members
}

fn build_move_drag_mode(
    app: &PaperCraftApp,
    painter: &egui::Painter,
    xf: Affine2,
    pos: Pos2,
    modifiers: egui::Modifiers,
) -> crate::SelectionDragMode {
    let pointer_page = xf.to_page(Point::new(f64::from(pos.x), f64::from(pos.y)));
    let start_bounds_page =
        selected_objects_page_bounds(app, painter, xf).map(crate::snap::PageRect::to_array);
    let snap_targets = if app.session.prefs.snap_to_alignment_guides {
        collect_alignment_targets(app, painter, xf, true)
    } else {
        crate::snap::AlignmentTargets::default()
    };
    crate::SelectionDragMode::Move {
        start_pointer_page: [pointer_page.x, pointer_page.y],
        start_bounds_page,
        applied_translation: [0.0, 0.0],
        snap_targets,
        last_pointer: [pos.x, pos.y],
        last_bypass_snap: modifiers.alt,
        record_history: true,
    }
}

fn assign_selection_drag(
    app: &mut PaperCraftApp,
    prev_selection: Vec<SelectedObject>,
    pos: Pos2,
    now_s: f64,
    is_pen: bool,
    drag: crate::SelectionDragState,
) {
    app.view.pre_drag_selection = Some(prev_selection);
    note_live_action_origin(app, pos, now_s, is_pen);
    app.view.selection_drag = Some(drag);
}

fn begin_selection_drag(
    app: &mut PaperCraftApp,
    painter: &egui::Painter,
    pos: Pos2,
    modifiers: egui::Modifiers,
    touch_id: Option<egui::TouchId>,
    now_s: f64,
    is_pen: bool,
) {
    let prev_selection = app.view.selected_objects.clone();
    let xf = page_affine(app);
    let bounds = selected_objects_bounds(app, painter, xf);
    if let Some(handle) = selection_handle_for_app(app, painter, xf, pos) {
        let snap_targets = if app.session.prefs.snap_to_alignment_guides {
            collect_alignment_targets(app, painter, xf, true)
        } else {
            crate::snap::AlignmentTargets::default()
        };
        let mode = match handle {
            SelectionHandle::Rotate { pivot } => {
                app.view.constraint_arm_touch_seq = Some(app.stylus.frame_start_contact_seq());
                let initial_snap = modifiers.shift
                    || modifiers.ctrl
                    || modifiers.command
                    || app.view.touch_constraint_active;
                crate::SelectionDragMode::Rotate {
                    pivot: [pivot.x, pivot.y],
                    start_angle: (pos.y - pivot.y).atan2(pos.x - pivot.x),
                    start_base_degrees: selected_rotation_base_degrees(app),
                    applied_delta_degrees: 0.0,
                    last_pointer: [pos.x, pos.y],
                    last_snapped: initial_snap,
                    record_history: true,
                }
            }
            SelectionHandle::Resize {
                pivot,
                sign,
                resize_x,
                resize_y,
                proportional,
                cursor,
            } => {
                if resize_x && resize_y {
                    app.view.constraint_arm_touch_seq = Some(app.stylus.frame_start_contact_seq());
                }
                crate::SelectionDragMode::Resize {
                    pivot: [pivot.x, pivot.y],
                    start_last: [pos.x, pos.y],
                    start_bounds_page: selected_objects_page_bounds(app, painter, xf)
                        .map(crate::snap::PageRect::to_array),
                    snap_targets,
                    last_pointer: [pos.x, pos.y],
                    applied_scale: [1.0, 1.0],
                    last_constrained: proportional
                        || (resize_x
                            && resize_y
                            && (modifiers.shift
                                || modifiers.ctrl
                                || app.view.touch_constraint_active
                                || app.session.prefs.lock_proportions_on_resize)),
                    last_bypass_snap: modifiers.alt,
                    sign,
                    resize_x,
                    resize_y,
                    proportional,
                    cursor,
                    record_history: true,
                }
            }
            SelectionHandle::ResizeTextWidth {
                index, from_left, ..
            } => {
                let Some(item) = app
                    .session
                    .doc
                    .texts
                    .get(index)
                    .map(|item| item.as_ref().sanitized())
                else {
                    return;
                };
                let geom = text_selection_geometry_cached(app, painter, index, &item, xf);
                let pointer_page = xf.to_page(Point::new(f64::from(pos.x), f64::from(pos.y)));
                crate::SelectionDragMode::ResizeTextWidth {
                    index,
                    from_left,
                    start_pointer_page: [pointer_page.x, pointer_page.y],
                    start_origin: [item.x, item.y],
                    start_width: geom.content_width_page,
                    angle_degrees: item.angle_degrees,
                    snap_targets,
                    last_pointer: [pos.x, pos.y],
                    last_bypass_snap: modifiers.alt,
                    record_history: true,
                }
            }
        };
        assign_selection_drag(
            app,
            prev_selection,
            pos,
            now_s,
            is_pen,
            crate::SelectionDragState { mode, touch_id },
        );
        return;
    }

    let hit_object = object_at_screen_position(app, painter, pos, xf);
    if app.view.freeform_lasso_mode {
        let hit_selected = hit_object.is_some_and(|obj| app.view.selected_objects.contains(&obj));
        let single_unfilled_shape = app.view.selected_objects.len() == 1
            && matches!(
                app.view.selected_objects.first(),
                Some(SelectedObject::Shape(idx))
                    if app
                        .session
                        .doc
                        .shapes
                        .get(*idx)
                        .is_some_and(|s| s.fill_color.is_none_or(|c| c.a <= 0.0))
            );
        let inside_move_frame = !app.view.selected_objects.is_empty()
            && !single_unfilled_shape
            && hit_object.is_none_or(|obj| matches!(obj, SelectedObject::Image(_)) && !matches!(app.view.selected_objects.first(), Some(SelectedObject::Image(_)) if app.view.selected_objects.len() == 1))
            && (selected_single_text(app).is_some_and(|(index, item)| {
                text_selection_geometry_cached(app, painter, index, &item, xf)
                    .contains_screen_pos(pos, SELECTION_FRAME_PAD)
            }) || bounds.is_some_and(|bounds| bounds.expand(SELECTION_FRAME_PAD).contains(pos)));
        if !modifiers.shift && (hit_selected || inside_move_frame) {
            let mode = build_move_drag_mode(app, painter, xf, pos, modifiers);
            assign_selection_drag(
                app,
                prev_selection,
                pos,
                now_s,
                is_pen,
                crate::SelectionDragState { mode, touch_id },
            );
            return;
        }
        assign_selection_drag(
            app,
            prev_selection,
            pos,
            now_s,
            is_pen,
            crate::SelectionDragState {
                mode: crate::SelectionDragMode::Lasso {
                    points: vec![[pos.x, pos.y]],
                    additive: modifiers.shift,
                    dragged: false,
                },
                touch_id,
            },
        );
        return;
    }

    if let Some(object) = hit_object {
        if modifiers.shift {
            if toggle_selection_object(app, object) {
                app.view.selection_drag = None;
                app.view.pre_drag_selection = None;
                clear_live_action_origin(app);
                return;
            }
        } else if !app.view.selected_objects.contains(&object) {
            set_selection(app, vec![object]);
        }
        let mode = build_move_drag_mode(app, painter, xf, pos, modifiers);
        assign_selection_drag(
            app,
            prev_selection,
            pos,
            now_s,
            is_pen,
            crate::SelectionDragState { mode, touch_id },
        );
        return;
    }

    let inside_selection = selected_single_text(app).is_some_and(|(index, item)| {
        text_selection_geometry_cached(app, painter, index, &item, xf)
            .contains_screen_pos(pos, SELECTION_FRAME_PAD)
    }) || bounds
        .is_some_and(|bounds| bounds.expand(SELECTION_FRAME_PAD).contains(pos));
    if inside_selection {
        let mode = build_move_drag_mode(app, painter, xf, pos, modifiers);
        assign_selection_drag(
            app,
            prev_selection,
            pos,
            now_s,
            is_pen,
            crate::SelectionDragState { mode, touch_id },
        );
        return;
    }

    if !modifiers.shift {
        set_selection(app, Vec::new());
    }
    assign_selection_drag(
        app,
        prev_selection,
        pos,
        now_s,
        is_pen,
        crate::SelectionDragState {
            mode: crate::SelectionDragMode::Marquee {
                start: [pos.x, pos.y],
                current: [pos.x, pos.y],
                additive: modifiers.shift,
            },
            touch_id,
        },
    );
}

fn selection_targets(app: &PaperCraftApp) -> Vec<serde_json::Value> {
    app.view
        .selected_objects
        .iter()
        .map(|object| match object {
            SelectedObject::Stroke(id) => serde_json::json!({ "kind": "stroke", "id": id.0 }),
            SelectedObject::Shape(index) => {
                serde_json::json!({ "kind": "shape", "index": index })
            }
            SelectedObject::Text(index) => {
                serde_json::json!({ "kind": "text", "index": index })
            }
            SelectedObject::Image(index) => {
                serde_json::json!({ "kind": "image", "index": index })
            }
        })
        .collect()
}

fn apply_selection_transform_axes(
    app: &mut PaperCraftApp,
    pivot: Point,
    translation: Point,
    scale_xy: (f64, f64),
    rotation_degrees: f64,
    record_history: bool,
) -> bool {
    let targets = selection_targets(app);
    if targets.is_empty() {
        return false;
    }
    app.session
        .execute(
            "selection.transform",
            &serde_json::json!({
                "targets": targets,
                "pivot": pivot,
                "translation": translation,
                "scale_x": scale_xy.0,
                "scale_y": scale_xy.1,
                "rotation_degrees": rotation_degrees,
                "record_history": record_history,
            }),
        )
        .is_ok()
}

fn apply_selection_transform(
    app: &mut PaperCraftApp,
    pivot: Point,
    translation: Point,
    scale: f64,
    rotation_degrees: f64,
    record_history: bool,
) -> bool {
    apply_selection_transform_axes(
        app,
        pivot,
        translation,
        (scale, scale),
        rotation_degrees,
        record_history,
    )
}

fn selection_resize_floor(app: &PaperCraftApp) -> (f32, bool) {
    let has_image = app
        .view
        .selected_objects
        .iter()
        .any(|obj| matches!(obj, SelectedObject::Image(_)))
        || (app.view.selected_objects.is_empty()
            && matches!(app.view.selected_object, Some(SelectedObject::Image(_))));
    if has_image {
        ((9.0 * app.view.zoom).clamp(4.0, 64.0), true)
    } else {
        (4.0, false)
    }
}

fn compute_axis_resize(pivot: f32, last: f32, target: f32, sign: f32, min_ext: f32) -> (f64, f32) {
    let prev_ext = f64::from(sign) * f64::from(last - pivot);
    if prev_ext <= 0.5 {
        return (1.0, last);
    }
    let curr_ext = f64::from(sign) * f64::from(target - pivot);
    let eff_min = f64::from(min_ext).min(prev_ext);
    let scale = (curr_ext.max(eff_min) / prev_ext).clamp(0.05, 20.0);
    let next_last = pivot + sign * (prev_ext * scale) as f32;
    (scale, next_last)
}

fn compute_proportional_resize(
    pivot: [f32; 2],
    last: [f32; 2],
    pos: Pos2,
    min_ext: f32,
    strict_axis_floor: bool,
) -> Option<(f64, f64, [f32; 2])> {
    let vx = f64::from(last[0] - pivot[0]);
    let vy = f64::from(last[1] - pivot[1]);
    let len_sq = vx * vx + vy * vy;
    if len_sq <= 1.0 {
        return None;
    }
    let px = f64::from(pos.x - pivot[0]);
    let py = f64::from(pos.y - pivot[1]);
    let proj = (px * vx + py * vy) / len_sq;
    if !proj.is_finite() {
        return None;
    }
    let mut min_scale = (f64::from(min_ext) / len_sq.sqrt()).clamp(0.05, 1.0);
    if strict_axis_floor {
        let min_x = f64::from(min_ext).min(vx.abs().max(0.5)) / vx.abs().max(1.0);
        let min_y = f64::from(min_ext).min(vy.abs().max(0.5)) / vy.abs().max(1.0);
        min_scale = min_scale.max(min_x).max(min_y).clamp(0.05, 1.0);
    }
    let scale = proj.clamp(min_scale, 20.0);
    let next_last = [
        pivot[0] + (vx * scale) as f32,
        pivot[1] + (vy * scale) as f32,
    ];
    Some((scale, scale, next_last))
}

fn update_selection_drag(
    app: &mut PaperCraftApp,
    pos: Pos2,
    constrain_held: bool,
    rotate_snap: bool,
    bypass_snap: bool,
) {
    if !pos.x.is_finite() || !pos.y.is_finite() {
        return;
    }
    let (min_ext, strict_axis_floor) = selection_resize_floor(app);
    let Some(mut drag) = app.view.selection_drag.take() else {
        return;
    };
    app.view.active_snap_guides.clear();
    let xf = page_affine(app);
    match &mut drag.mode {
        crate::SelectionDragMode::Marquee { current, .. } => *current = [pos.x, pos.y],
        crate::SelectionDragMode::Lasso {
            points, dragged, ..
        } => {
            if let Some(&first) = points.first() {
                let dx0 = pos.x - first[0];
                let dy0 = pos.y - first[1];
                if dx0 * dx0 + dy0 * dy0 >= 16.0 {
                    *dragged = true;
                }
            }
            let should_push = points.last().is_none_or(|prev| {
                let dx = pos.x - prev[0];
                let dy = pos.y - prev[1];
                dx * dx + dy * dy >= 4.0
            });
            if should_push && points.len() < 2048 {
                points.push([pos.x, pos.y]);
            }
        }
        crate::SelectionDragMode::Move {
            start_pointer_page,
            start_bounds_page,
            applied_translation,
            snap_targets,
            last_pointer,
            last_bypass_snap,
            record_history,
        } => {
            *last_pointer = [pos.x, pos.y];
            *last_bypass_snap = bypass_snap;
            let pointer_page = xf.to_page(Point::new(f64::from(pos.x), f64::from(pos.y)));
            let raw_dx = pointer_page.x - start_pointer_page[0];
            let raw_dy = pointer_page.y - start_pointer_page[1];
            let snap_grid = app.session.prefs.snap_to_grid;
            let snap_align = app.session.prefs.snap_to_alignment_guides;
            let (target_tx, target_ty) = if !bypass_snap
                && (snap_grid || snap_align)
                && let Some(start_rect) =
                    start_bounds_page.and_then(crate::snap::PageRect::from_array)
            {
                let grid = crate::snap::paper_snap_grid(&app.session.doc);
                let cand = start_rect.translate(raw_dx, raw_dy);
                let (adj_x, adj_y, guides) = crate::snap::snap_move_rect(
                    cand,
                    crate::snap::SnapContext {
                        grid: &grid,
                        targets: snap_targets,
                        snap_grid,
                        snap_align,
                        zoom: app.view.zoom,
                    },
                );
                app.view.active_snap_guides = guides;
                (raw_dx + adj_x, raw_dy + adj_y)
            } else {
                (raw_dx, raw_dy)
            };
            let step_dx = target_tx - applied_translation[0];
            let step_dy = target_ty - applied_translation[1];
            if (step_dx.abs() > 1e-6 || step_dy.abs() > 1e-6)
                && apply_selection_transform(
                    app,
                    Point::ZERO,
                    Point::new(step_dx, step_dy),
                    1.0,
                    0.0,
                    *record_history,
                )
            {
                applied_translation[0] += step_dx;
                applied_translation[1] += step_dy;
                *record_history = false;
            }
        }
        crate::SelectionDragMode::Resize {
            pivot,
            start_last,
            start_bounds_page,
            snap_targets,
            last_pointer,
            applied_scale,
            last_constrained,
            last_bypass_snap,
            sign,
            resize_x,
            resize_y,
            proportional,
            record_history,
            ..
        } => {
            *last_pointer = [pos.x, pos.y];
            *last_bypass_snap = bypass_snap;
            let constrained = *proportional || (*resize_x && *resize_y && constrain_held);
            *last_constrained = constrained;
            let pivot_screen = Point::new(f64::from(pivot[0]), f64::from(pivot[1]));
            let pivot_page = xf.to_page(pivot_screen);
            let target_scale = if constrained {
                compute_proportional_resize(*pivot, *start_last, pos, min_ext, strict_axis_floor)
                    .map(|(s, _, _)| [s, s])
            } else {
                let sx = if *resize_x {
                    compute_axis_resize(pivot[0], start_last[0], pos.x, sign[0], min_ext).0
                } else {
                    1.0
                };
                let sy = if *resize_y {
                    compute_axis_resize(pivot[1], start_last[1], pos.y, sign[1], min_ext).0
                } else {
                    1.0
                };
                Some([sx, sy])
            };
            if let Some(mut final_scale) = target_scale {
                let snap_grid = app.session.prefs.snap_to_grid;
                let snap_align = app.session.prefs.snap_to_alignment_guides;
                let can_snap_resize = !bypass_snap
                    && (snap_grid || snap_align)
                    && selected_single_text(app)
                        .is_none_or(|(_, item)| item.angle_degrees.abs() <= 0.01);
                if can_snap_resize
                    && let Some(start_rect) =
                        start_bounds_page.and_then(crate::snap::PageRect::from_array)
                {
                    let grid = crate::snap::paper_snap_grid(&app.session.doc);
                    let min_s = f64::from(min_ext).min(10.0)
                        / start_rect.width().max(start_rect.height()).max(10.0);
                    let (snapped_scale, guides) = crate::snap::snap_resize_scale(
                        crate::snap::ResizeSnapSpec {
                            start_bounds: start_rect,
                            pivot_page,
                            target_scale: final_scale,
                            sign: *sign,
                            resize_x: *resize_x,
                            resize_y: *resize_y,
                            constrained,
                            min_scale: min_s.clamp(0.05, 0.5),
                        },
                        crate::snap::SnapContext {
                            grid: &grid,
                            targets: snap_targets,
                            snap_grid,
                            snap_align,
                            zoom: app.view.zoom,
                        },
                    );
                    final_scale = snapped_scale;
                    app.view.active_snap_guides = guides;
                }
                let ratio_x = final_scale[0] / applied_scale[0];
                let ratio_y = final_scale[1] / applied_scale[1];
                if (ratio_x - 1.0).abs() > 1e-4 || (ratio_y - 1.0).abs() > 1e-4 {
                    let delta_sx = ratio_x.clamp(0.01, 100.0);
                    let delta_sy = ratio_y.clamp(0.01, 100.0);
                    if apply_selection_transform_axes(
                        app,
                        pivot_page,
                        Point::ZERO,
                        (delta_sx, delta_sy),
                        0.0,
                        *record_history,
                    ) {
                        *applied_scale = [applied_scale[0] * delta_sx, applied_scale[1] * delta_sy];
                        *record_history = false;
                    }
                }
            }
        }
        crate::SelectionDragMode::ResizeTextWidth {
            index,
            from_left,
            start_pointer_page,
            start_origin,
            start_width,
            angle_degrees,
            snap_targets,
            last_pointer,
            last_bypass_snap,
            record_history,
        } => {
            *last_pointer = [pos.x, pos.y];
            *last_bypass_snap = bypass_snap;
            let Some(current) = app.session.doc.texts.get(*index) else {
                app.view.selection_drag = None;
                return;
            };
            let current = current.as_ref().sanitized();
            let pointer_page = xf.to_page(Point::new(f64::from(pos.x), f64::from(pos.y)));
            let theta = angle_degrees.to_radians();
            let (sin, cos) = theta.sin_cos();
            let dx = pointer_page.x - start_pointer_page[0];
            let dy = pointer_page.y - start_pointer_page[1];
            let delta_along = dx * cos + dy * sin;
            let min_w = (f64::from(current.size) * 0.95)
                .max(f64::from(papercraft_doc::MIN_TEXT_BOX_WIDTH))
                .min((*start_width).max(f64::from(papercraft_doc::MIN_TEXT_BOX_WIDTH)));
            let max_w = f64::from(papercraft_doc::MAX_TEXT_BOX_WIDTH).max(min_w);
            let (mut new_x, new_y, mut new_width) = if *from_left {
                let clamped_w = (*start_width - delta_along).clamp(min_w, max_w);
                let shift = *start_width - clamped_w;
                (
                    start_origin[0] + cos * shift,
                    start_origin[1] + sin * shift,
                    clamped_w,
                )
            } else {
                let clamped_w = (*start_width + delta_along).clamp(min_w, max_w);
                (start_origin[0], start_origin[1], clamped_w)
            };
            let snap_grid = app.session.prefs.snap_to_grid;
            let snap_align = app.session.prefs.snap_to_alignment_guides;
            if angle_degrees.abs() <= 0.01 && !bypass_snap && (snap_grid || snap_align) {
                let grid = crate::snap::paper_snap_grid(&app.session.doc);
                let span_min = new_y;
                let span_max = new_y + f64::from(current.size);
                let snap_ctx = crate::snap::SnapContext {
                    grid: &grid,
                    targets: snap_targets,
                    snap_grid,
                    snap_align,
                    zoom: app.view.zoom,
                };
                if *from_left {
                    let right_edge = start_origin[0] + *start_width;
                    let (snapped_left, guides) =
                        crate::snap::snap_single_axis(new_x, (span_min, span_max), true, snap_ctx);
                    let snapped_w = (right_edge - snapped_left).clamp(min_w, max_w);
                    if (snapped_w - (right_edge - snapped_left)).abs() <= 0.5 {
                        new_x = right_edge - snapped_w;
                        new_width = snapped_w;
                        app.view.active_snap_guides = guides;
                    }
                } else {
                    let right_edge = new_x + new_width;
                    let (snapped_right, guides) = crate::snap::snap_single_axis(
                        right_edge,
                        (span_min, span_max),
                        true,
                        snap_ctx,
                    );
                    let snapped_w = (snapped_right - new_x).clamp(min_w, max_w);
                    if ((new_x + snapped_w) - snapped_right).abs() <= 0.5 {
                        new_width = snapped_w;
                        app.view.active_snap_guides = guides;
                    }
                }
            }
            let drag_moved = delta_along.abs() > 0.25 || current.max_width.is_some();
            let changed = drag_moved
                && (current
                    .max_width
                    .is_none_or(|w| (f64::from(w) - new_width).abs() > 1e-2)
                    || (current.x - new_x).abs() > 1e-3
                    || (current.y - new_y).abs() > 1e-3);
            if changed
                && app
                    .session
                    .execute(
                        "text.update",
                        &serde_json::json!({
                            "index": *index,
                            "x": new_x,
                            "y": new_y,
                            "max_width": new_width as f32,
                            "record_history": *record_history,
                        }),
                    )
                    .is_ok()
            {
                *record_history = false;
            }
        }
        crate::SelectionDragMode::Rotate {
            pivot,
            start_angle,
            start_base_degrees,
            applied_delta_degrees,
            last_pointer,
            last_snapped,
            record_history,
        } => {
            *last_pointer = [pos.x, pos.y];
            *last_snapped = rotate_snap;
            let pivot_screen = Point::new(f64::from(pivot[0]), f64::from(pivot[1]));
            let dx = f64::from(pos.x) - pivot_screen.x;
            let dy = f64::from(pos.y) - pivot_screen.y;
            if dx.hypot(dy) > 1.0 {
                let curr_angle = dy.atan2(dx) as f32;
                let raw_delta_rad = (curr_angle - *start_angle + std::f32::consts::PI)
                    .rem_euclid(std::f32::consts::TAU)
                    - std::f32::consts::PI;
                let raw_delta_deg = f64::from(raw_delta_rad.to_degrees());
                let target_delta_deg = if rotate_snap {
                    let target_abs =
                        ((*start_base_degrees + raw_delta_deg) / ROTATE_SNAP_STEP_DEGREES).round()
                            * ROTATE_SNAP_STEP_DEGREES;
                    normalize_signed_degrees(target_abs - *start_base_degrees)
                } else {
                    raw_delta_deg
                };
                let step_delta =
                    normalize_signed_degrees(target_delta_deg - *applied_delta_degrees);
                if step_delta.abs() > 1e-3
                    && apply_selection_transform(
                        app,
                        xf.to_page(pivot_screen),
                        Point::ZERO,
                        1.0,
                        step_delta,
                        *record_history,
                    )
                {
                    *applied_delta_degrees =
                        normalize_signed_degrees(*applied_delta_degrees + step_delta);
                    *record_history = false;
                }
            }
        }
    }
    app.view.selection_drag = Some(drag);
}

fn on_segment_2d(a: Pos2, b: Pos2, p: Pos2) -> bool {
    p.x >= a.x.min(b.x) - 1e-4
        && p.x <= a.x.max(b.x) + 1e-4
        && p.y >= a.y.min(b.y) - 1e-4
        && p.y <= a.y.max(b.y) + 1e-4
}

fn orient_2d(a: Pos2, b: Pos2, c: Pos2) -> f64 {
    (f64::from(b.x) - f64::from(a.x)) * (f64::from(c.y) - f64::from(a.y))
        - (f64::from(b.y) - f64::from(a.y)) * (f64::from(c.x) - f64::from(a.x))
}

fn segments_intersect(a1: Pos2, a2: Pos2, b1: Pos2, b2: Pos2) -> bool {
    if !a1.x.is_finite()
        || !a1.y.is_finite()
        || !a2.x.is_finite()
        || !a2.y.is_finite()
        || !b1.x.is_finite()
        || !b1.y.is_finite()
        || !b2.x.is_finite()
        || !b2.y.is_finite()
    {
        return false;
    }
    if a1.x.max(a2.x) < b1.x.min(b2.x)
        || b1.x.max(b2.x) < a1.x.min(a2.x)
        || a1.y.max(a2.y) < b1.y.min(b2.y)
        || b1.y.max(b2.y) < a1.y.min(a2.y)
    {
        return false;
    }
    let o1 = orient_2d(a1, a2, b1);
    let o2 = orient_2d(a1, a2, b2);
    let o3 = orient_2d(b1, b2, a1);
    let o4 = orient_2d(b1, b2, a2);
    let eps = 1e-6;
    if ((o1 > eps && o2 < -eps) || (o1 < -eps && o2 > eps))
        && ((o3 > eps && o4 < -eps) || (o3 < -eps && o4 > eps))
    {
        return true;
    }
    (o1.abs() <= eps && on_segment_2d(a1, a2, b1))
        || (o2.abs() <= eps && on_segment_2d(a1, a2, b2))
        || (o3.abs() <= eps && on_segment_2d(b1, b2, a1))
        || (o4.abs() <= eps && on_segment_2d(b1, b2, a2))
}

fn segment_intersects_rect(a: Pos2, b: Pos2, rect: Rect) -> bool {
    if rect.contains(a) || rect.contains(b) {
        return true;
    }
    if a.x.max(b.x) < rect.left()
        || a.x.min(b.x) > rect.right()
        || a.y.max(b.y) < rect.top()
        || a.y.min(b.y) > rect.bottom()
    {
        return false;
    }
    let lt = rect.left_top();
    let rt = rect.right_top();
    let rb = rect.right_bottom();
    let lb = rect.left_bottom();
    segments_intersect(a, b, lt, rt)
        || segments_intersect(a, b, rt, rb)
        || segments_intersect(a, b, rb, lb)
        || segments_intersect(a, b, lb, lt)
}

fn polyline_intersects_rect(pts: &[Pos2], closed: bool, rect: Rect) -> bool {
    if pts.is_empty() {
        return false;
    }
    if pts.iter().any(|&p| rect.contains(p)) {
        return true;
    }
    if pts.len() == 1 {
        return false;
    }
    if pts
        .windows(2)
        .any(|seg| segment_intersects_rect(seg[0], seg[1], rect))
    {
        return true;
    }
    if closed
        && let (Some(&first), Some(&last)) = (pts.first(), pts.last())
        && segment_intersects_rect(last, first, rect)
    {
        return true;
    }
    false
}

fn decimated_stroke_screen_points(stroke: &InkStroke, xf: Affine2) -> Vec<Pos2> {
    let mut out = Vec::with_capacity(stroke.smoothed_points.len().min(256));
    let mut last_kept: Option<Pos2> = None;
    for (idx, sample) in stroke.smoothed_points.iter().enumerate() {
        let s = xf.to_screen(sample.point());
        let p = pos2(s.x as f32, s.y as f32);
        if !p.x.is_finite() || !p.y.is_finite() {
            continue;
        }
        let is_last = idx + 1 == stroke.smoothed_points.len();
        if is_last || last_kept.is_none_or(|prev| prev.distance_sq(p) >= 2.25) {
            out.push(p);
            last_kept = Some(p);
        }
    }
    out
}

fn objects_intersecting_rect(
    app: &PaperCraftApp,
    painter: &egui::Painter,
    rect: Rect,
    xf: Affine2,
) -> Vec<SelectedObject> {
    let mut objects = Vec::new();
    for (index, shape) in app.session.doc.shapes.iter().enumerate() {
        let shape = shape.as_ref().sanitized();
        let Some(bounds) = shape_screen_bounds(&shape, app, xf) else {
            continue;
        };
        if !bounds.intersects(rect) {
            continue;
        }
        let hit_rect = rect.expand((shape.width * app.view.zoom * 0.5).clamp(0.5, 40.0));
        let hit = shape.path_segments().into_iter().any(|(pts, closed)| {
            let screen_pts: Vec<Pos2> = pts
                .iter()
                .map(|p| {
                    let s = xf.to_screen(*p);
                    pos2(s.x as f32, s.y as f32)
                })
                .filter(|p| p.x.is_finite() && p.y.is_finite())
                .collect();
            polyline_intersects_rect(&screen_pts, closed, hit_rect)
        });
        if hit {
            objects.push(SelectedObject::Shape(index));
        }
    }
    for (index, item) in app.session.doc.texts.iter().enumerate() {
        let clean = item.as_ref().sanitized();
        let geom = text_selection_geometry_cached(app, painter, index, &clean, xf);
        if !geom.aabb().intersects(rect) {
            continue;
        }
        let cyclic_corners = [
            geom.corners[0],
            geom.corners[1],
            geom.corners[3],
            geom.corners[2],
        ];
        if polyline_intersects_rect(&cyclic_corners, true, rect)
            || geom.contains_screen_pos(rect.center(), 0.0)
        {
            objects.push(SelectedObject::Text(index));
        }
    }
    for stroke in &app.session.doc.strokes {
        let Some(bounds) = stroke_broadphase_screen_rect(stroke, xf)
            .or_else(|| stroke_screen_bounds(stroke, app, xf))
        else {
            continue;
        };
        if !bounds.intersects(rect) {
            continue;
        }
        let hit_rect = rect.expand((stroke.pen.size * app.view.zoom * 0.5).clamp(0.5, 48.0));
        let screen_pts = decimated_stroke_screen_points(stroke, xf);
        if polyline_intersects_rect(&screen_pts, false, hit_rect) {
            objects.push(SelectedObject::Stroke(stroke.id));
        }
    }
    for (index, image) in app.session.doc.images.iter().enumerate() {
        let clean = image.as_ref().sanitized();
        let Some(bounds) = image_screen_bounds(&clean, xf) else {
            continue;
        };
        if !bounds.intersects(rect) {
            continue;
        }
        let corners: Vec<Pos2> = clean
            .corners()
            .into_iter()
            .map(|p| {
                let s = xf.to_screen(p);
                pos2(s.x as f32, s.y as f32)
            })
            .filter(|p| p.x.is_finite() && p.y.is_finite())
            .collect();
        if polyline_intersects_rect(&corners, true, rect) {
            objects.push(SelectedObject::Image(index));
        }
    }
    objects
}

fn point_in_lasso(pt: Pos2, poly: &[[f32; 2]]) -> bool {
    if poly.len() < 3 {
        return false;
    }
    let mut inside = false;
    let mut j = poly.len() - 1;
    for i in 0..poly.len() {
        let xi = poly[i][0];
        let yi = poly[i][1];
        let xj = poly[j][0];
        let yj = poly[j][1];
        let intersect = ((yi > pt.y) != (yj > pt.y))
            && (pt.x
                < (xj - xi) * (pt.y - yi) / ((yj - yi).abs().max(1e-6) * (yj - yi).signum()) + xi);
        if intersect {
            inside = !inside;
        }
        j = i;
    }
    inside
}

fn segment_intersects_lasso(a: Pos2, b: Pos2, poly: &[[f32; 2]], poly_aabb: Rect) -> bool {
    if a.x.max(b.x) < poly_aabb.left()
        || a.x.min(b.x) > poly_aabb.right()
        || a.y.max(b.y) < poly_aabb.top()
        || a.y.min(b.y) > poly_aabb.bottom()
    {
        return false;
    }
    let n = poly.len();
    for i in 0..n {
        let p0 = poly[i];
        let p1 = poly[(i + 1) % n];
        if segments_intersect(a, b, pos2(p0[0], p0[1]), pos2(p1[0], p1[1])) {
            return true;
        }
    }
    false
}

fn polyline_intersects_lasso(
    pts: &[Pos2],
    closed: bool,
    poly: &[[f32; 2]],
    poly_aabb: Rect,
) -> bool {
    if pts.is_empty() || poly.len() < 3 {
        return false;
    }
    if pts.iter().any(|&p| point_in_lasso(p, poly)) {
        return true;
    }
    if pts.len() == 1 {
        return false;
    }
    if pts
        .windows(2)
        .any(|seg| segment_intersects_lasso(seg[0], seg[1], poly, poly_aabb))
    {
        return true;
    }
    if closed
        && let (Some(&first), Some(&last)) = (pts.first(), pts.last())
        && segment_intersects_lasso(last, first, poly, poly_aabb)
    {
        return true;
    }
    false
}

fn point_hits_text_glyphs(
    galley: &egui::Galley,
    item: &TextItem,
    geom: &TextSelectionGeometry,
    screen_pos: Pos2,
) -> bool {
    if !geom.contains_screen_pos(screen_pos, 4.0) {
        return false;
    }
    let aligned_local = (geom.rot.inverse() * (screen_pos - geom.origin)).to_pos2()
        + Vec2::new(galley.rect.left(), 0.0);
    for placed in &galley.rows {
        let r = placed.rect();
        if (r.width() > 0.5 || !placed.row.glyphs.is_empty())
            && r.expand(4.0).contains(aligned_local)
        {
            return true;
        }
    }
    collect_list_prefix_rects(galley, &item.text)
        .into_iter()
        .any(|(_, _, prefix_rect)| prefix_rect.expand(4.0).contains(aligned_local))
}

fn objects_intersecting_lasso(
    app: &PaperCraftApp,
    painter: &egui::Painter,
    poly: &[[f32; 2]],
    xf: Affine2,
) -> Vec<SelectedObject> {
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    let mut cx_sum = 0.0_f32;
    let mut cy_sum = 0.0_f32;
    for &[x, y] in poly {
        min_x = min_x.min(x);
        min_y = min_y.min(y);
        max_x = max_x.max(x);
        max_y = max_y.max(y);
        cx_sum += x;
        cy_sum += y;
    }
    if poly.len() < 3 {
        return Vec::new();
    }
    let poly_aabb = Rect::from_min_max(pos2(min_x, min_y), pos2(max_x, max_y));
    let poly_centroid = pos2(cx_sum / poly.len() as f32, cy_sum / poly.len() as f32);
    let mut objects = Vec::new();

    for (index, shape) in app.session.doc.shapes.iter().enumerate() {
        let shape = shape.as_ref().sanitized();
        let Some(bounds) = shape_screen_bounds(&shape, app, xf) else {
            continue;
        };
        if !bounds.intersects(poly_aabb) {
            continue;
        }
        let hit = shape.path_segments().into_iter().any(|(pts, closed)| {
            let screen_pts: Vec<Pos2> = pts
                .iter()
                .map(|p| {
                    let s = xf.to_screen(*p);
                    pos2(s.x as f32, s.y as f32)
                })
                .filter(|p| p.x.is_finite() && p.y.is_finite())
                .collect();
            polyline_intersects_lasso(&screen_pts, closed, poly, poly_aabb)
        });
        if hit {
            objects.push(SelectedObject::Shape(index));
        }
    }

    for (index, item) in app.session.doc.texts.iter().enumerate() {
        let clean = item.as_ref().sanitized();
        if let Some(mixed) = cached_or_compute_mixed_layout(app, index, &clean) {
            let safe_zoom = app.view.zoom.max(0.05);
            let geom = text_selection_geometry_from_size_in_clip(
                &clean,
                xf,
                app.view.zoom,
                Vec2::new(
                    mixed.content_width as f32 * safe_zoom,
                    mixed.total_height as f32 * safe_zoom,
                ),
                Rect::EVERYTHING,
            );
            if !geom.aabb().intersects(poly_aabb) {
                continue;
            }
            let cyclic_corners = [
                geom.corners[0],
                geom.corners[1],
                geom.corners[3],
                geom.corners[2],
            ];
            let mixed_rects = mixed_text_hit_rects_px(&mixed, app.view.zoom);
            let hits_mixed = |pt: Pos2| {
                if !geom.contains_screen_pos(pt, 4.0) {
                    return false;
                }
                let local = (geom.rot.inverse() * (pt - geom.origin)).to_pos2();
                mixed_rects.iter().any(|r| r.expand(4.0).contains(local))
            };
            let hit = point_in_lasso(geom.center, poly)
                || polyline_intersects_lasso(&cyclic_corners, true, poly, poly_aabb)
                || hits_mixed(poly_centroid)
                || poly.iter().any(|&[x, y]| hits_mixed(pos2(x, y)));
            if hit {
                objects.push(SelectedObject::Text(index));
            }
            continue;
        }
        let galley = layout_text_item_galley(
            painter,
            app.session.doc.width,
            &clean,
            app.view.zoom,
            Color32::WHITE,
            None,
        );
        let geom = text_selection_geometry_from_galley(&clean, xf, app.view.zoom, &galley);
        if !geom.aabb().intersects(poly_aabb) {
            continue;
        }
        let cyclic_corners = [
            geom.corners[0],
            geom.corners[1],
            geom.corners[3],
            geom.corners[2],
        ];
        let hit = point_in_lasso(geom.center, poly)
            || polyline_intersects_lasso(&cyclic_corners, true, poly, poly_aabb)
            || point_hits_text_glyphs(&galley, &clean, &geom, poly_centroid)
            || poly
                .iter()
                .any(|&[x, y]| point_hits_text_glyphs(&galley, &clean, &geom, pos2(x, y)));
        if hit {
            objects.push(SelectedObject::Text(index));
        }
    }

    for stroke in &app.session.doc.strokes {
        let Some(bounds) = stroke_broadphase_screen_rect(stroke, xf)
            .or_else(|| stroke_screen_bounds(stroke, app, xf))
        else {
            continue;
        };
        if !bounds.intersects(poly_aabb) {
            continue;
        }
        let screen_pts = decimated_stroke_screen_points(stroke, xf);
        if polyline_intersects_lasso(&screen_pts, false, poly, poly_aabb) {
            objects.push(SelectedObject::Stroke(stroke.id));
        }
    }

    for (index, image) in app.session.doc.images.iter().enumerate() {
        let clean = image.as_ref().sanitized();
        let Some(bounds) = image_screen_bounds(&clean, xf) else {
            continue;
        };
        if !bounds.intersects(poly_aabb) {
            continue;
        }
        let corners: Vec<Pos2> = clean
            .corners()
            .into_iter()
            .map(|p| {
                let s = xf.to_screen(p);
                pos2(s.x as f32, s.y as f32)
            })
            .filter(|p| p.x.is_finite() && p.y.is_finite())
            .collect();
        if polyline_intersects_lasso(&corners, true, poly, poly_aabb) {
            objects.push(SelectedObject::Image(index));
        }
    }

    objects
}

fn finish_selection_drag(app: &mut PaperCraftApp, painter: &egui::Painter, xf: Affine2) {
    app.view.active_snap_guides.clear();
    app.view.pre_drag_selection = None;
    clear_live_action_origin(app);
    let Some(drag) = app.view.selection_drag.take() else {
        return;
    };
    match drag.mode {
        crate::SelectionDragMode::Marquee {
            start,
            current,
            additive,
        } => {
            let rect = Rect::from_two_pos(pos2(start[0], start[1]), pos2(current[0], current[1]));
            if rect.width() < 3.0 && rect.height() < 3.0 {
                if !additive {
                    set_selection(app, Vec::new());
                }
                return;
            }
            let mut selection = if additive {
                app.view.selected_objects.clone()
            } else {
                Vec::new()
            };
            selection.extend(objects_intersecting_rect(app, painter, rect, xf));
            set_selection(app, selection);
        }
        crate::SelectionDragMode::Lasso {
            points,
            additive,
            dragged,
        } => {
            if !dragged {
                if let Some(&[sx, sy]) = points.first() {
                    let click_pos = pos2(sx, sy);
                    if let Some(object) = object_at_screen_position(app, painter, click_pos, xf) {
                        if additive {
                            let _ = toggle_selection_object(app, object);
                        } else {
                            set_selection(app, vec![object]);
                        }
                        return;
                    }
                }
                if !additive {
                    set_selection(app, Vec::new());
                }
                return;
            }
            if points.len() < 3 {
                if !additive {
                    set_selection(app, Vec::new());
                }
                return;
            }
            let mut selection = if additive {
                app.view.selected_objects.clone()
            } else {
                Vec::new()
            };
            selection.extend(objects_intersecting_lasso(app, painter, &points, xf));
            set_selection(app, selection);
        }
        _ => {}
    }
}

fn render_selected_object_outline(
    app: &mut PaperCraftApp,
    painter: &egui::Painter,
    xf: Affine2,
    t: &Tokens,
) {
    app.view.last_selection_anchor = None;
    if app.view.text_editing {
        return;
    }
    let selection_drag_keeps_active = matches!(
        app.view.selection_drag.as_ref().map(|d| &d.mode),
        Some(crate::SelectionDragMode::Marquee { .. } | crate::SelectionDragMode::Lasso { .. })
    );
    match app.view.selection_drag.as_ref().map(|d| &d.mode) {
        Some(crate::SelectionDragMode::Marquee { start, current, .. }) => {
            let rect = Rect::from_two_pos(pos2(start[0], start[1]), pos2(current[0], current[1]));
            painter.rect_filled(
                rect,
                CornerRadius::same(2),
                t.accent_soft.gamma_multiply(0.45),
            );
            painter.rect_stroke(
                rect,
                CornerRadius::same(2),
                Stroke::new(1.2, t.accent),
                StrokeKind::Inside,
            );
        }
        Some(crate::SelectionDragMode::Lasso {
            points, dragged, ..
        }) if *dragged && points.len() >= 2 => {
            let pts: Vec<Pos2> = points.iter().map(|&[x, y]| pos2(x, y)).collect();
            if pts.len() >= 3 {
                paint_polygon_fill(painter, &pts, t.accent_soft.gamma_multiply(0.32));
                if let (Some(&first), Some(&last)) = (pts.first(), pts.last()) {
                    paint_polyline_with_style(
                        painter,
                        &[last, first],
                        false,
                        1.1,
                        t.accent.gamma_multiply(0.55),
                        papercraft_doc::ShapeLineStyle::Dashed,
                    );
                }
            }
            paint_polyline_with_style(
                painter,
                &pts,
                false,
                1.5,
                t.accent,
                papercraft_doc::ShapeLineStyle::Solid,
            );
        }
        _ => {}
    }
    let pointer_pos = painter.ctx().input(|i| i.pointer.interact_pos());
    let halo = t.panel_bg.gamma_multiply(0.55);
    if let Some((index, item)) = selected_single_text(app) {
        let geom = text_selection_geometry_cached(app, painter, index, &item, xf);
        if geom.angle.abs() <= f32::EPSILON {
            let frame_rect = geom.aabb().expand(SELECTION_FRAME_PAD);
            painter.add(Shape::Rect(
                egui::epaint::RectShape::stroke(
                    frame_rect,
                    CornerRadius::ZERO,
                    Stroke::new(2.6, halo),
                    StrokeKind::Middle,
                )
                .with_round_to_pixels(false),
            ));
            painter.add(Shape::Rect(
                egui::epaint::RectShape::stroke(
                    frame_rect,
                    CornerRadius::ZERO,
                    Stroke::new(1.5, t.accent),
                    StrokeKind::Middle,
                )
                .with_round_to_pixels(false),
            ));
        } else {
            let [lt, rt, lb, rb] = geom.outer_corners;
            let loop_pts = vec![lt, rt, rb, lb, lt];
            painter.add(Shape::line(loop_pts.clone(), Stroke::new(2.6, halo)));
            painter.add(Shape::line(loop_pts, Stroke::new(1.5, t.accent)));
        }
        if app.session.active_tool != ToolKind::Select {
            return;
        }
        let radii = selection_handle_hit_radii(app);
        let active_handle = active_drag_handle_visual(app).or_else(|| {
            pointer_pos.and_then(|pos| text_handle_hit(index, &geom, pos, radii).map(|(v, _)| v))
        });
        paint_text_selection_handles(painter, &geom, t, active_handle);
        if let Some(crate::SelectionDragMode::Rotate {
            start_base_degrees,
            applied_delta_degrees,
            last_snapped,
            ..
        }) = app.view.selection_drag.as_ref().map(|d| &d.mode)
        {
            paint_rotation_angle_badge(
                painter,
                geom.rotate_handle,
                *start_base_degrees + *applied_delta_degrees,
                *last_snapped,
                geom.rotate_handle.y > geom.center.y,
                t,
            );
        }
        let box_rect = geom.aabb();
        let handle_pad = SELECTION_CORNER_HANDLE_RADIUS + 2.0;
        let rotate_pad = SELECTION_ROTATE_HANDLE_RADIUS + 2.0;
        let mut top_y = box_rect.top() - SELECTION_FRAME_PAD - handle_pad;
        let mut bottom_y = box_rect.bottom() + SELECTION_FRAME_PAD + handle_pad;
        for pt in geom
            .outer_corners
            .iter()
            .chain([&geom.left_mid, &geom.right_mid])
        {
            if pt.y.is_finite() {
                top_y = top_y.min(pt.y - handle_pad);
                bottom_y = bottom_y.max(pt.y + handle_pad);
            }
        }
        if geom.rotate_handle.y.is_finite() {
            top_y = top_y.min(geom.rotate_handle.y - rotate_pad);
            bottom_y = bottom_y.max(geom.rotate_handle.y + rotate_pad);
        }
        app.view.last_selection_anchor = Some(crate::selection_popup::SelectionAnchorGeometry {
            box_rect,
            top_clearance_y: top_y,
            bottom_clearance_y: bottom_y,
        });
        return;
    }
    let Some(bounds) = cached_selected_objects_bounds(app, painter, xf) else {
        if !selection_drag_keeps_active {
            app.view.clear_selection();
        } else {
            app.view.selected_text = None;
            app.view.selected_object = None;
            app.view.selected_objects.clear();
        }
        return;
    };
    let frame_rect = bounds.expand(SELECTION_FRAME_PAD);
    painter.add(Shape::Rect(
        egui::epaint::RectShape::stroke(
            frame_rect,
            CornerRadius::ZERO,
            Stroke::new(2.6, halo),
            StrokeKind::Middle,
        )
        .with_round_to_pixels(false),
    ));
    painter.add(Shape::Rect(
        egui::epaint::RectShape::stroke(
            frame_rect,
            CornerRadius::ZERO,
            Stroke::new(1.5, t.accent),
            StrokeKind::Middle,
        )
        .with_round_to_pixels(false),
    ));
    if app.session.active_tool != ToolKind::Select {
        return;
    }
    let clip_rect = painter.clip_rect();
    let radii = selection_handle_hit_radii(app);
    let active_handle = active_drag_handle_visual(app).or_else(|| {
        pointer_pos
            .and_then(|pos| non_text_handle_hit(bounds, clip_rect, pos, radii).map(|(v, _)| v))
    });
    let rotate_handle = rotation_handle_center_in_clip(bounds, clip_rect);
    paint_selection_handles(painter, bounds, rotate_handle, t, active_handle);
    if let Some(crate::SelectionDragMode::Rotate {
        start_base_degrees,
        applied_delta_degrees,
        last_snapped,
        ..
    }) = app.view.selection_drag.as_ref().map(|d| &d.mode)
    {
        paint_rotation_angle_badge(
            painter,
            rotate_handle,
            *start_base_degrees + *applied_delta_degrees,
            *last_snapped,
            rotate_handle.y > bounds.center().y,
            t,
        );
    }
    let handle_pad = SELECTION_CORNER_HANDLE_RADIUS + 2.0;
    let rotate_pad = SELECTION_ROTATE_HANDLE_RADIUS + 2.0;
    app.view.last_selection_anchor = Some(crate::selection_popup::SelectionAnchorGeometry {
        box_rect: bounds,
        top_clearance_y: (frame_rect.top() - handle_pad).min(rotate_handle.y - rotate_pad),
        bottom_clearance_y: (frame_rect.bottom() + handle_pad).max(rotate_handle.y + rotate_pad),
    });
}

fn selection_signature(app: &PaperCraftApp) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    let mix = |h: &mut u64, val: u64| {
        *h ^= val;
        *h = h.wrapping_mul(0x0100_0000_01b3);
    };
    let encode_obj = |obj: SelectedObject| -> u64 {
        match obj {
            SelectedObject::Stroke(id) => (1_u64 << 60) ^ id.0,
            SelectedObject::Shape(idx) => (2_u64 << 60) ^ (idx as u64),
            SelectedObject::Text(idx) => (3_u64 << 60) ^ (idx as u64),
            SelectedObject::Image(idx) => (4_u64 << 60) ^ (idx as u64),
        }
    };
    if let Some(obj) = app.view.selected_object {
        mix(&mut hash, encode_obj(obj));
    }
    mix(&mut hash, app.view.selected_objects.len() as u64);
    for &obj in &app.view.selected_objects {
        mix(&mut hash, encode_obj(obj));
    }
    hash
}

fn cached_selected_objects_bounds(
    app: &mut PaperCraftApp,
    painter: &egui::Painter,
    xf: Affine2,
) -> Option<Rect> {
    let has_stroke = matches!(app.view.selected_object, Some(SelectedObject::Stroke(_)))
        || app
            .view
            .selected_objects
            .iter()
            .any(|o| matches!(o, SelectedObject::Stroke(_)));
    if !has_stroke {
        return selected_objects_bounds(app, painter, xf);
    }

    let sig = selection_signature(app);
    let doc_ptr = Arc::as_ptr(&app.session.doc) as usize;
    let page_index = app.session.doc.active_page_index();
    let zoom_bits = app.view.zoom.to_bits();
    let revision = app.session.revision;
    let stroke_origin_bounds = match &app.canvas_cache.selection_bounds {
        Some(c)
            if c.revision == revision
                && c.doc_ptr == doc_ptr
                && c.page_index == page_index
                && c.selection_sig == sig
                && c.zoom_bits == zoom_bits =>
        {
            c.stroke_bounds_at_origin
        }
        _ => {
            let origin_xf = Affine2 {
                scale: xf.scale,
                offset_x: 0.0,
                offset_y: 0.0,
            };
            let mut stroke_ids = HashSet::new();
            if app.view.selected_objects.is_empty() {
                if let Some(SelectedObject::Stroke(id)) = app.view.selected_object {
                    stroke_ids.insert(id);
                }
            } else {
                for &obj in &app.view.selected_objects {
                    if let SelectedObject::Stroke(id) = obj {
                        stroke_ids.insert(id);
                    }
                }
            }
            let mut sb: Option<Rect> = None;
            for stroke in &app.session.doc.strokes {
                if stroke_ids.contains(&stroke.id)
                    && let Some(next) = stroke_screen_bounds(stroke, app, origin_xf)
                {
                    sb = union_screen_bounds(sb, next);
                }
            }
            app.canvas_cache.selection_bounds = Some(SelectionBoundsCache {
                revision,
                doc_ptr,
                page_index,
                selection_sig: sig,
                zoom_bits,
                stroke_bounds_at_origin: sb,
            });
            sb
        }
    };

    let mut bounds = stroke_origin_bounds
        .map(|r| r.translate(egui::vec2(xf.offset_x as f32, xf.offset_y as f32)));
    for &obj in &app.view.selected_objects {
        if !matches!(obj, SelectedObject::Stroke(_))
            && let Some(next) = selected_object_bounds(app, painter, obj, xf)
        {
            bounds = union_screen_bounds(bounds, next);
        }
    }
    bounds
}

fn text_item_matches_draft(
    item: &TextItem,
    view: &crate::ViewState,
    clean_spans: &[papercraft_doc::TextSpan],
) -> bool {
    item.text == view.text_draft
        && item.spans == clean_spans
        && (item.size - view.text_size_draft).abs() <= f32::EPSILON
        && item.color == view.text_color_draft
        && item.font == view.text_font_draft
        && item.alignment == view.text_alignment_draft
        && (item.line_spacing - view.text_line_spacing_draft).abs() <= f32::EPSILON
        && (item.letter_spacing - view.text_letter_spacing_draft).abs() <= f32::EPSILON
        && item.max_width == view.text_max_width_draft
        && item.link_url == view.text_link_draft
}

fn build_text_update_params(
    index: usize,
    view: &crate::ViewState,
    clean_spans: &[papercraft_doc::TextSpan],
    record_history: bool,
) -> serde_json::Value {
    serde_json::json!({
        "index": index,
        "text": view.text_draft,
        "size": view.text_size_draft,
        "color": view.text_color_draft,
        "font": view.text_font_draft,
        "alignment": view.text_alignment_draft,
        "spans": clean_spans,
        "line_spacing": view.text_line_spacing_draft,
        "letter_spacing": view.text_letter_spacing_draft,
        "max_width": view.text_max_width_draft,
        "link_url": view.text_link_draft,
        "clear_link_url": view.text_link_draft.is_none(),
        "record_history": record_history,
    })
}

fn build_text_insert_params(
    view: &crate::ViewState,
    clean_spans: &[papercraft_doc::TextSpan],
) -> serde_json::Value {
    let [x, y] = view.text_insert_position;
    serde_json::json!({
        "text": view.text_draft,
        "x": x,
        "y": y,
        "size": view.text_size_draft,
        "color": view.text_color_draft,
        "font": view.text_font_draft,
        "alignment": view.text_alignment_draft,
        "spans": clean_spans,
        "line_spacing": view.text_line_spacing_draft,
        "letter_spacing": view.text_letter_spacing_draft,
        "max_width": view.text_max_width_draft,
        "link_url": view.text_link_draft,
    })
}

/// Flushes an active inline text draft into the document without closing the editor.
pub(crate) fn checkpoint_inline_text_draft(app: &mut PaperCraftApp) -> bool {
    if !app.view.text_editing {
        return false;
    }
    if app.view.text_draft.trim().is_empty() {
        app.view.text_draft_dirty_since_ms = 0.0;
        return false;
    }
    let clean_spans = normalize_text_spans(&app.view.text_draft, &app.view.text_spans_draft);
    if let Some(index) = app.view.text_edit_index {
        if app
            .session
            .doc
            .texts
            .get(index)
            .is_some_and(|item| text_item_matches_draft(item, &app.view, &clean_spans))
        {
            app.view.text_draft_dirty_since_ms = 0.0;
            return false;
        }
        let record_history = !app.view.text_edit_history_recorded;
        let params = build_text_update_params(index, &app.view, &clean_spans, record_history);
        match app.session.execute("text.update", &params) {
            Ok(_) => {
                app.view.text_edit_history_recorded = true;
                app.view.text_draft_dirty_since_ms = 0.0;
                app.view.text_insert_error = None;
                true
            }
            Err(error) => {
                app.view.text_insert_error = Some(error.to_string());
                false
            }
        }
    } else {
        let params = build_text_insert_params(&app.view, &clean_spans);
        match app.session.execute("text.insert", &params) {
            Ok(val) => {
                app.view.text_edit_index = val
                    .get("textIndex")
                    .and_then(|v| v.as_u64())
                    .map(|n| n as usize)
                    .or_else(|| app.session.doc.texts.len().checked_sub(1));
                app.view.text_edit_history_recorded = true;
                app.view.text_edit_created_by_checkpoint = true;
                app.view.text_draft_dirty_since_ms = 0.0;
                app.view.text_insert_error = None;
                true
            }
            Err(error) => {
                app.view.text_insert_error = Some(error.to_string());
                false
            }
        }
    }
}

/// Synchronizes an open inline text editor after a background sync merge without dropping user input.
pub(crate) fn reconcile_live_text_editor_after_sync(
    app: &mut PaperCraftApp,
    ctx: &egui::Context,
    prev_nb_id: &str,
    prev_page: usize,
    anchor: [f64; 2],
    prev_draft: &str,
) {
    if !app.view.text_editing {
        return;
    }
    if app.session.doc.id != prev_nb_id || app.session.doc.current_page != prev_page {
        clear_inline_text_editor_state(app, true);
        return;
    }
    let matched_index = app
        .view
        .text_edit_index
        .filter(|&idx| {
            app.session
                .doc
                .texts
                .get(idx)
                .is_some_and(|item| (item.x - anchor[0]).hypot(item.y - anchor[1]) <= 2.0)
        })
        .or_else(|| {
            app.session
                .doc
                .texts
                .iter()
                .enumerate()
                .filter_map(|(idx, item)| {
                    let dist = (item.x - anchor[0]).hypot(item.y - anchor[1]);
                    (dist <= 2.0).then_some((idx, dist))
                })
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(idx, _)| idx)
        });

    if let Some(new_idx) = matched_index {
        app.view.text_edit_index = Some(new_idx);
        let merged = app.session.doc.texts[new_idx].as_ref();
        app.view.text_insert_position = [merged.x, merged.y];
        let clean_spans = normalize_text_spans(&app.view.text_draft, &app.view.text_spans_draft);
        if !text_item_matches_draft(merged, &app.view, &clean_spans) {
            app.view.text_draft = merged.text.clone();
            app.view.text_prev_draft = merged.text.clone();
            app.view.text_spans_draft = merged.spans.clone();
            app.view.text_alignment_draft = merged.alignment;
            app.view.text_size_draft = merged.size;
            app.view.text_color_draft = merged.color;
            app.view.text_font_draft = merged.font;
            app.view.text_line_spacing_draft = merged.line_spacing;
            app.view.text_letter_spacing_draft = merged.letter_spacing;
            app.view.text_max_width_draft = merged.max_width;
            app.view.text_link_draft = merged.link_url.clone();
            app.view.text_link_input = merged.primary_link_url().unwrap_or_default();
            app.view.text_draft_dirty_since_ms = 0.0;
            app.view.text_selection_bytes = None;
            app.view.text_selection_needs_restore = false;
            crate::mark_text_edit_programmatically_mutated(ctx);
        }
    } else if !prev_draft.trim().is_empty() {
        app.view.text_edit_index = None;
        app.view.text_edit_created_by_checkpoint = false;
        app.view.text_draft_dirty_since_ms = papercraft_sync_protocol::now_unix_ms() as f64;
    } else {
        clear_inline_text_editor_state(app, true);
    }
}

pub(crate) fn trigger_math_render_reveal_if_needed(app: &mut PaperCraftApp, text_index: usize) {
    let Some(item_arc) = app.session.doc.texts.get(text_index) else {
        app.view.motion.math_render_reveal = None;
        return;
    };
    let clean = item_arc.as_ref().sanitized();
    if !papercraft_engine::text_has_mixed_math_delimiters(&clean.text) {
        app.view.motion.math_render_reveal = None;
        return;
    }
    let theme = app.session.prefs.theme;
    let (auto_contrast, eff_paper_color) = crate::effective_doc_ink_context(app);
    let has_valid_formula =
        papercraft_engine::layout_mixed_text_item(app.session.doc.width, &clean, |raw| {
            eff_paper_color.resolve_ink_color(theme, auto_contrast, raw, false)
        })
        .is_some();
    if has_valid_formula {
        let page_key = (
            app.session.active_notebook,
            app.session.doc.active_page_index(),
        );
        let text_ptr = Arc::as_ptr(item_arc) as usize;
        app.view.motion.math_render_reveal =
            Some(crate::motion::MathRenderReveal::start(page_key, text_ptr));
    } else {
        app.view.motion.math_render_reveal = None;
    }
}

fn commit_inline_text(app: &mut PaperCraftApp) {
    app.view.text_insert_mode = false;
    if app.view.text_draft.trim().is_empty() {
        if app.view.text_edit_created_by_checkpoint
            && let Some(index) = app.view.text_edit_index
            && index < app.session.doc.texts.len()
        {
            let _ = app.session.execute(
                "selection.delete",
                &serde_json::json!({ "targets": [{ "kind": "text", "index": index }] }),
            );
        }
        clear_inline_text_editor_state(app, false);
        return;
    }
    let clean_spans = normalize_text_spans(&app.view.text_draft, &app.view.text_spans_draft);
    let result = if let Some(index) = app.view.text_edit_index {
        let already_synced = app.view.text_edit_history_recorded
            && app
                .session
                .doc
                .texts
                .get(index)
                .is_some_and(|item| text_item_matches_draft(item, &app.view, &clean_spans));
        if already_synced {
            Ok(serde_json::Value::Null)
        } else {
            let record_history = !app.view.text_edit_history_recorded;
            let params = build_text_update_params(index, &app.view, &clean_spans, record_history);
            app.session.execute("text.update", &params)
        }
    } else {
        let params = build_text_insert_params(&app.view, &clean_spans);
        app.session.execute("text.insert", &params)
    };
    match result {
        Ok(_) => {
            let committed_index = app
                .view
                .text_edit_index
                .or_else(|| app.session.doc.texts.len().checked_sub(1));
            if let Some(idx) = committed_index {
                trigger_math_render_reveal_if_needed(app, idx);
            }
            if app.session.active_tool == ToolKind::Select && !app.view.text_insert_mode {
                app.view.selected_object = committed_index.map(SelectedObject::Text);
                app.view.selected_objects = app.view.selected_object.into_iter().collect();
                app.view.selected_text = committed_index;
            } else {
                app.view.clear_selection();
            }
            clear_inline_text_editor_state(app, true);
        }
        Err(error) => app.view.text_insert_error = Some(error.to_string()),
    }
}

pub(crate) fn commit_pending_text(app: &mut PaperCraftApp) {
    if app.view.text_editing {
        commit_inline_text(app);
    }
}

fn configure_inline_text_visuals(ui: &mut egui::Ui, text_color: Color32) {
    ui.spacing_mut().item_spacing = Vec2::ZERO;
    let visuals = ui.visuals_mut();
    visuals.override_text_color = Some(text_color);
    visuals.extreme_bg_color = Color32::TRANSPARENT;
    visuals.widgets.inactive.bg_fill = Color32::TRANSPARENT;
    visuals.widgets.hovered.bg_fill = Color32::TRANSPARENT;
    visuals.widgets.active.bg_fill = Color32::TRANSPARENT;
    visuals.text_cursor.stroke = Stroke::new(1.5, text_color);
}

fn char_idx_to_byte(text: &str, char_idx: usize) -> usize {
    text.char_indices()
        .nth(char_idx)
        .map_or(text.len(), |(byte_idx, _)| byte_idx)
}

fn auto_continue_list_on_enter(old_text: &str, new_text: &str) -> Option<(String, usize)> {
    if new_text.len() != old_text.len() + 1 {
        return None;
    }
    let prefix = old_text
        .char_indices()
        .zip(new_text.char_indices())
        .find_map(|((i, a), (_, b))| if a != b { Some(i) } else { None })
        .unwrap_or(old_text.len());
    if new_text.as_bytes().get(prefix) != Some(&b'\n') {
        return None;
    }
    if old_text.get(prefix..) != new_text.get(prefix + 1..) {
        return None;
    }
    let line_start = old_text[..prefix].rfind('\n').map_or(0, |idx| idx + 1);
    let prev_line = &old_text[line_start..prefix];
    let (kind_opt, p_len) = parse_list_line_prefix(prev_line);
    let kind = kind_opt?;
    if prev_line.trim().len() <= prev_line[..p_len].trim().len() {
        let mut trimmed = String::with_capacity(old_text.len());
        trimmed.push_str(&old_text[..line_start]);
        trimmed.push('\n');
        trimmed.push_str(&old_text[prefix..]);
        let cursor_char = trimmed[..=line_start].chars().count();
        return Some((trimmed, cursor_char));
    }
    let insert_prefix = match kind {
        ListItemKind::Bullet => "- ",
        ListItemKind::Checkbox { .. } => "[ ] ",
    };
    let mut continued = String::with_capacity(new_text.len() + insert_prefix.len());
    continued.push_str(&new_text[..=prefix]);
    continued.push_str(insert_prefix);
    continued.push_str(&new_text[prefix + 1..]);
    let cursor_byte = prefix + 1 + insert_prefix.len();
    let cursor_char = continued[..cursor_byte].chars().count();
    Some((continued, cursor_char))
}

fn byte_to_char_idx(text: &str, byte_idx: usize) -> usize {
    let mut b = byte_idx.min(text.len());
    while b > 0 && !text.is_char_boundary(b) {
        b -= 1;
    }
    text[..b].chars().count()
}

fn paint_preserved_selection_bg(
    painter: &egui::Painter,
    galley: &egui::Galley,
    galley_pos: Pos2,
    text: &str,
    sel_bytes: [usize; 2],
    fill: Color32,
) {
    let [ba, bb] = sel_bytes;
    if ba >= bb || bb > text.len() || !text.is_char_boundary(ba) || !text.is_char_boundary(bb) {
        return;
    }
    let sel_c0 = text[..ba].chars().count();
    let sel_c1 = text[..bb].chars().count();
    let mut row_c0 = 0usize;
    for placed in &galley.rows {
        let len = placed.row.glyphs.len();
        let row_c1 = row_c0 + len;
        if sel_c1 > row_c0 && sel_c0 <= row_c1 {
            let a = sel_c0.clamp(row_c0, row_c1);
            let b = sel_c1.clamp(row_c0, row_c1);
            if a < b {
                let mut ca = egui::text::CCursor::new(a);
                ca.prefer_next_row = true;
                let mut cb = egui::text::CCursor::new(b);
                cb.prefer_next_row = false;
                let ra = galley.pos_from_cursor(ca);
                let rb = galley.pos_from_cursor(cb);
                let left = ra.left().min(rb.left());
                let right = ra.left().max(rb.left());
                if right > left + 0.5 {
                    let top = placed.rect().top().min(ra.top().min(rb.top()));
                    let bottom = placed.rect().bottom().max(ra.bottom().max(rb.bottom()));
                    let rect = Rect::from_min_max(pos2(left, top), pos2(right, bottom))
                        .translate(galley_pos.to_vec2());
                    painter.rect_filled(rect, CornerRadius::same(2), fill);
                }
            }
        }
        row_c0 = row_c1 + usize::from(placed.ends_with_newline);
    }
}

fn inline_text_wrap_width(
    text: &str,
    spec: &TextLayoutSpec,
    has_explicit_max_width: bool,
    max_width_px: f32,
    layout_fn: &mut dyn FnMut(egui::text::LayoutJob) -> Arc<egui::Galley>,
) -> f32 {
    if !has_explicit_max_width && spec.alignment != TextAlignment::Left {
        let mut measure_spec = spec.clone();
        measure_spec.alignment = TextAlignment::Left;
        measure_spec.max_width_px = max_width_px;
        let measured = layout_fn(build_text_layout_job(text, &measure_spec));
        measured.size().x.clamp(24.0, max_width_px.max(24.0))
    } else {
        max_width_px
    }
}

fn restore_inline_text_selection(
    ctx: &egui::Context,
    editor_id: egui::Id,
    text: &str,
    sel_bytes: Option<[usize; 2]>,
) {
    let Some([a, b]) = sel_bytes else {
        return;
    };
    if a > b || b > text.len() {
        return;
    }
    let mut state = egui::TextEdit::load_state(ctx, editor_id).unwrap_or_default();
    let c0 = byte_to_char_idx(text, a);
    let c1 = byte_to_char_idx(text, b);
    state
        .cursor
        .set_char_range(Some(egui::text::CCursorRange::two(
            egui::text::CCursor::new(c0),
            egui::text::CCursor::new(c1),
        )));
    state.store(ctx, editor_id);
}

fn nudge_pan_to_keep_text_cursor_visible(
    app: &mut PaperCraftApp,
    ctx: &egui::Context,
    avail: Rect,
    galley: &egui::Galley,
    galley_pos: Pos2,
    cursor: egui::text::CCursor,
) {
    let mut clear_rect = avail;
    if let Some(tray) = app.view.last_tray_rect
        && tray.is_positive()
        && tray.intersects(clear_rect)
    {
        if tray.center().y <= clear_rect.center().y {
            clear_rect.min.y = clear_rect.min.y.max(tray.bottom() + 6.0);
        } else {
            clear_rect.max.y = clear_rect.max.y.min(tray.top() - 6.0);
        }
    }
    let dock = app.view.color_dock.last_rect;
    if dock.is_positive() && dock.intersects(clear_rect) && dock.width() < clear_rect.width() * 0.45
    {
        if dock.center().x <= clear_rect.center().x {
            clear_rect.min.x = clear_rect.min.x.max(dock.right() + 6.0);
        } else {
            clear_rect.max.x = clear_rect.max.x.min(dock.left() - 6.0);
        }
    }
    let pad = (clear_rect.width().min(clear_rect.height()) * 0.1).clamp(4.0, 16.0);
    let safe_avail = clear_rect.shrink(pad);
    if safe_avail.width() <= 12.0 || safe_avail.height() <= 12.0 {
        return;
    }
    let cursor_rect = galley
        .pos_from_cursor(cursor)
        .translate(galley_pos.to_vec2());
    let mut dx = 0.0_f32;
    let mut dy = 0.0_f32;
    if cursor_rect.width() >= safe_avail.width() {
        dx = safe_avail.center().x - cursor_rect.center().x;
    } else if cursor_rect.right() > safe_avail.right() {
        dx = safe_avail.right() - cursor_rect.right();
    } else if cursor_rect.left() < safe_avail.left() {
        dx = safe_avail.left() - cursor_rect.left();
    }
    if cursor_rect.height() >= safe_avail.height() {
        dy = safe_avail.center().y - cursor_rect.center().y;
    } else if cursor_rect.bottom() > safe_avail.bottom() {
        dy = safe_avail.bottom() - cursor_rect.bottom();
    } else if cursor_rect.top() < safe_avail.top() {
        dy = safe_avail.top() - cursor_rect.top();
    }
    if (dx.abs() > 0.5 || dy.abs() > 0.5) && dx.is_finite() && dy.is_finite() {
        app.view.pan[0] += f64::from(dx);
        app.view.pan[1] += f64::from(dy);
        ctx.request_repaint();
    }
}

fn handle_inline_style_shortcuts(app: &mut PaperCraftApp, ctx: &egui::Context) {
    let toggle_attr = ctx.input(|i| {
        if !i.modifiers.command || i.modifiers.alt {
            return None;
        }
        if i.key_pressed(egui::Key::B) {
            Some(TextStyleAttr::Bold)
        } else if i.key_pressed(egui::Key::I) {
            Some(TextStyleAttr::Italic)
        } else if i.key_pressed(egui::Key::U) {
            Some(TextStyleAttr::Underline)
        } else {
            None
        }
    });
    let Some(attr) = toggle_attr else {
        return;
    };
    let len = app.view.text_draft.len();
    let (s, e) = app
        .view
        .text_selection_bytes
        .and_then(|[a, b]| (a < b && b <= len).then_some((a, b)))
        .unwrap_or((0, len));
    let mut temp = TextItem {
        text: app.view.text_draft.clone(),
        spans: std::mem::take(&mut app.view.text_spans_draft),
        ..Default::default()
    };
    temp.toggle_span_style(s, e, attr);
    app.view.text_spans_draft = temp.spans;
    ctx.request_repaint();
}

fn render_inline_text_editor(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    p: &egui::Painter,
    xf: Affine2,
    avail: Rect,
    t: &Tokens,
) {
    if !app.view.text_editing {
        return;
    }
    let ctx = ui.ctx().clone();
    if !app.view.color_picker.open
        && app.view.active_modal.is_none()
        && ctx.input(|i| i.key_pressed(egui::Key::Escape))
    {
        commit_inline_text(app);
        app.view.text_insert_mode = false;
        let _ = app
            .session
            .execute("tool.select", &serde_json::json!({ "tool": "Select" }));
        return;
    }

    let screen = xf.to_screen(Point::new(
        app.view.text_insert_position[0],
        app.view.text_insert_position[1],
    ));
    let pos = pos2(screen.x as f32, screen.y as f32);
    let safe_zoom = app.view.zoom.max(0.05);
    let editor_font_size = (app.view.text_size_draft * app.view.zoom).clamp(1.0, 400.0);
    let line_spacing = app.view.text_line_spacing_draft.clamp(0.8, 3.0);
    let letter_spacing_px = app.view.text_letter_spacing_draft.clamp(-4.0, 32.0) * app.view.zoom;
    let has_explicit_max_width = app.view.text_max_width_draft.is_some();
    let max_width_px = match app.view.text_max_width_draft {
        Some(width) => {
            width.clamp(
                papercraft_doc::MIN_TEXT_BOX_WIDTH,
                papercraft_doc::MAX_TEXT_BOX_WIDTH,
            ) * safe_zoom
        }
        None => {
            papercraft_doc::text_max_page_width(
                app.session.doc.width,
                app.view.text_insert_position[0],
            ) * safe_zoom
        }
    };
    let (auto_contrast, paper_color) = crate::effective_doc_ink_context(app);
    let ink_ctx = Some(TextInkResolveCtx {
        theme: app.session.prefs.theme,
        auto_contrast,
        paper_color,
    });
    let resolved_color = paper_color.resolve_ink_color(
        app.session.prefs.theme,
        auto_contrast,
        app.view.text_color_draft,
        false,
    );
    let text_color = to_color32(resolved_color);
    let link_draft = app.view.text_link_draft.clone();
    let alignment_draft = app.view.text_alignment_draft;
    let spans_draft = app.view.text_spans_draft.clone();
    let is_dark_paper = paper_color == PaperColor::DarkSlate
        || (auto_contrast && app.session.prefs.theme == UiTheme::Dark);
    let math_highlight_palette = crate::math_highlight::palette_for_background(is_dark_paper);
    let mut spec = TextLayoutSpec {
        font: app.view.text_font_draft,
        size_px: editor_font_size,
        zoom: safe_zoom,
        line_spacing,
        letter_spacing_px,
        max_width_px,
        color: text_color,
        ink_ctx,
        alignment: alignment_draft,
        spans: spans_draft.clone(),
        link_spans: draft_link_byte_spans(&app.view.text_draft, link_draft.as_deref()),
        hide_list_prefix: false,
        highlight_math: Some(math_highlight_palette),
    };
    spec.max_width_px = inline_text_wrap_width(
        &app.view.text_draft,
        &spec,
        has_explicit_max_width,
        max_width_px,
        &mut |job| p.layout_job(job),
    );
    let preview_galley = p.layout_job(build_text_layout_job(&app.view.text_draft, &spec));
    let min_box_w = (editor_font_size * 0.55).clamp(16.0, max_width_px.max(16.0));
    let box_w = if has_explicit_max_width {
        max_width_px.max(min_box_w)
    } else if alignment_draft != TextAlignment::Left {
        preview_galley
            .size()
            .x
            .clamp(min_box_w.max(24.0), max_width_px.max(24.0))
    } else {
        (preview_galley.size().x + editor_font_size * 0.8 + 8.0)
            .clamp(min_box_w.max(24.0), max_width_px.max(24.0))
    };

    let editor_id = egui::Id::unique("inline_page_text_editor");
    let approx_h = preview_galley.size().y.max(editor_font_size * line_spacing);
    let editor_hit_rect = Rect::from_min_size(pos, Vec2::new(box_w.max(min_box_w), approx_h))
        .expand(4.0)
        .intersect(avail);
    let popup_open = egui::Popup::is_any_open(&ctx);
    let other_widget_focused = ctx.memory(|m| m.focused().is_some_and(|id| id != editor_id));
    let dragging_other_widget = ctx.dragged_id().is_some_and(|id| id != editor_id);
    let toolbar_overlay_active = popup_open
        || other_widget_focused
        || dragging_other_widget
        || app.view.color_picker.open
        || app.view.text_link_editor_open
        || app.view.active_modal.is_some();
    let was_focused = ctx.memory(|m| m.has_focus(editor_id));
    let has_ime_ownership = ctx.memory(|m| m.owns_ime_events(editor_id));
    let canvas_layer_id = ui.layer_id();
    let pressed_pos = ctx.input(|i| {
        i.pointer
            .primary_pressed()
            .then(|| i.pointer.interact_pos())
            .flatten()
    });
    let pointer_pressed_in_editor = pressed_pos.is_some_and(|p_pos| {
        editor_hit_rect.contains(p_pos)
            && ctx.layer_id_at(p_pos).is_none_or(|l| l == canvas_layer_id)
    });

    if toolbar_overlay_active {
        if let Some(sel_bytes) = app.view.text_selection_bytes {
            paint_preserved_selection_bg(
                p,
                &preview_galley,
                pos - Vec2::new(preview_galley.rect.left(), 0.0),
                &app.view.text_draft,
                sel_bytes,
                t.accent.gamma_multiply(0.28),
            );
            app.view.text_selection_needs_restore = true;
        }
    } else if pointer_pressed_in_editor {
        app.view.text_selection_needs_restore = false;
    } else {
        if !was_focused {
            ctx.memory_mut(|m| m.request_focus(editor_id));
        }
        if app.view.text_selection_needs_restore || !was_focused {
            restore_inline_text_selection(
                &ctx,
                editor_id,
                &app.view.text_draft,
                app.view.text_selection_bytes,
            );
            if has_ime_ownership {
                app.view.text_selection_needs_restore = false;
            }
        }
        if !has_ime_ownership && let Some(sel_bytes) = app.view.text_selection_bytes {
            paint_preserved_selection_bg(
                p,
                &preview_galley,
                pos - Vec2::new(preview_galley.rect.left(), 0.0),
                &app.view.text_draft,
                sel_bytes,
                t.accent.gamma_multiply(0.28),
            );
        }
    }

    let extra_top = (avail.top() - pos.y).max(0.0);
    let editor_h = (preview_galley.size().y + editor_font_size * line_spacing * 8.0 + 400.0)
        .max(avail.height() + extra_top + 200.0);
    let editor_max_rect = Rect::from_min_size(pos, Vec2::new(box_w.max(24.0), editor_h));
    let mut editor_ui = ui.new_child(egui::UiBuilder::new().max_rect(editor_max_rect));
    editor_ui.set_clip_rect(avail);
    configure_inline_text_visuals(&mut editor_ui, text_color);

    let mut layouter = |ui: &egui::Ui, buf: &dyn egui::TextBuffer, _wrap_width: f32| {
        let mut live_spec = spec.clone();
        live_spec.spans = normalize_text_spans(buf.as_str(), &spans_draft);
        live_spec.alignment = alignment_draft;
        live_spec.link_spans = draft_link_byte_spans(buf.as_str(), link_draft.as_deref());
        live_spec.max_width_px = inline_text_wrap_width(
            buf.as_str(),
            &live_spec,
            has_explicit_max_width,
            max_width_px,
            &mut |j| ui.fonts_mut(|f| f.layout_job(j)),
        );
        let job = build_text_layout_job(buf.as_str(), &live_spec);
        ui.fonts_mut(|f| f.layout_job(job))
    };
    let mut output = egui::TextEdit::multiline(&mut app.view.text_draft)
        .id(editor_id)
        .frame(egui::Frame::NONE)
        .margin(egui::Margin::ZERO)
        .background_color(Color32::TRANSPARENT)
        .text_color(text_color)
        .desired_rows(1)
        .desired_width(box_w)
        .lock_focus(true)
        .char_limit(papercraft_doc::MAX_TEXT_CHARS)
        .layouter(&mut layouter)
        .show(&mut editor_ui);

    let mut editor_focused = output.response.response.has_focus();
    let toolbar_overlay_after = popup_open
        || ctx.memory(|m| m.focused().is_some_and(|id| id != editor_id))
        || ctx.dragged_id().is_some_and(|id| id != editor_id)
        || app.view.color_picker.open
        || app.view.text_link_editor_open
        || app.view.active_modal.is_some();
    if !toolbar_overlay_after {
        if !editor_focused {
            output.response.response.request_focus();
            editor_focused = true;
        }
        app.view.text_editor_needs_focus = false;
    }
    let mut new_cursor_char: Option<usize> = None;
    let text_changed = app.view.text_draft != app.view.text_prev_draft;
    if text_changed {
        let now_ms = papercraft_sync_protocol::now_unix_ms() as f64;
        app.view.text_draft_last_edit_ms = now_ms;
        if app.view.text_draft_dirty_since_ms <= 0.0 {
            app.view.text_draft_dirty_since_ms = now_ms;
        }
        if let Some((continued, c_idx)) =
            auto_continue_list_on_enter(&app.view.text_prev_draft, &app.view.text_draft)
        {
            app.view.text_draft = continued;
            crate::mark_text_edit_programmatically_mutated(&ctx);
            new_cursor_char = Some(c_idx);
            output
                .state
                .cursor
                .set_char_range(Some(egui::text::CCursorRange::one(
                    egui::text::CCursor::new(c_idx),
                )));
            output
                .state
                .clone()
                .store(&ctx, output.response.response.id);
            ctx.request_repaint();
        }
        let mut temp = TextItem {
            text: app.view.text_draft.clone(),
            spans: std::mem::take(&mut app.view.text_spans_draft),
            ..Default::default()
        };
        temp.adjust_spans_for_edit(&app.view.text_prev_draft, &app.view.text_draft);
        app.view.text_spans_draft = temp.spans;
        app.view.text_prev_draft = app.view.text_draft.clone();
    }

    let growth_pad = if alignment_draft != TextAlignment::Left {
        0.0
    } else {
        4.0
    };
    if !has_explicit_max_width
        && output.galley.size().x + growth_pad > box_w + 0.5
        && box_w + 0.5 < max_width_px
    {
        ctx.request_repaint();
    }
    let ime_shrunk_pan = app.view.safe_insets.ime_bottom > 0.5;
    if (text_changed || ime_shrunk_pan)
        && editor_focused
        && !toolbar_overlay_after
        && let Some(crange) = output.state.cursor.char_range()
    {
        nudge_pan_to_keep_text_cursor_visible(
            app,
            &ctx,
            avail,
            &output.galley,
            output.galley_pos - Vec2::new(output.galley.rect.left(), 0.0),
            crange.primary,
        );
    }
    if let Some(c_idx) = new_cursor_char {
        let b = char_idx_to_byte(&app.view.text_draft, c_idx);
        app.view.text_selection_bytes = Some([b, b]);
        app.view.text_selection_needs_restore = false;
    } else if editor_focused && !toolbar_overlay_after {
        if app.view.text_selection_needs_restore && !has_ime_ownership {
            restore_inline_text_selection(
                &ctx,
                editor_id,
                &app.view.text_draft,
                app.view.text_selection_bytes,
            );
            ctx.request_repaint();
        } else {
            if let Some(crange) = output.state.cursor.char_range() {
                let a = char_idx_to_byte(&app.view.text_draft, crange.primary.index.into());
                let b = char_idx_to_byte(&app.view.text_draft, crange.secondary.index.into());
                app.view.text_selection_bytes = Some([a.min(b), a.max(b)]);
            }
            app.view.text_selection_needs_restore = false;
        }
        handle_inline_style_shortcuts(app, &ctx);
    }
    crate::record_text_edit_snapshot(
        &ctx,
        &output.response.response,
        &app.view.text_draft,
        true,
        false,
    );

    let galley_size = output.galley.size();
    let min_h = (editor_font_size * line_spacing).max(editor_font_size);
    let border_w = if has_explicit_max_width {
        max_width_px.max(galley_size.x).max(min_box_w)
    } else {
        galley_size
            .x
            .max(min_box_w)
            .min(max_width_px.max(min_box_w))
    };
    let border_h = galley_size.y.max(min_h);
    app.view.text_editor_page_size = Some([border_w / safe_zoom, border_h / safe_zoom]);
    let border_rect = Rect::from_min_size(output.galley_pos, Vec2::new(border_w, border_h));
    p.rect_stroke(
        border_rect.expand(3.0),
        CornerRadius::same(3),
        Stroke::new(1.2, t.accent),
        StrokeKind::Outside,
    );
}

fn checkbox_at_screen_pos(
    app: &PaperCraftApp,
    painter: &egui::Painter,
    screen_pos: Pos2,
    xf: Affine2,
) -> Option<(usize, usize)> {
    let doc = &app.session.doc;
    for (index, item) in doc.texts.iter().enumerate().rev() {
        if !item.text.contains('[') {
            continue;
        }
        let clean = item.as_ref().sanitized();
        let rough_screen =
            rough_page_rect_to_screen(text_item_rough_page_rect(doc.width, &clean), xf);
        if !rough_screen.expand(16.0).contains(screen_pos) {
            continue;
        }
        let screen = xf.to_screen(Point::new(clean.x, clean.y));
        let top_left = pos2(screen.x as f32, screen.y as f32);
        let rot = egui::emath::Rot2::from_angle(clean.angle_degrees.to_radians() as f32);
        let local = (rot.inverse() * (screen_pos - top_left)).to_pos2();
        if let Some(mixed) = cached_or_compute_mixed_layout(app, index, &clean) {
            let safe_zoom = app.view.zoom.max(0.05);
            for line in &mixed.lines {
                if let Some(ListItemKind::Checkbox { .. }) = line.list_kind {
                    let prefix_rect = Rect::from_min_size(
                        pos2(0.0, line.y_top as f32 * safe_zoom),
                        Vec2::new(
                            line.indent_x as f32 * safe_zoom,
                            (line.base_size * safe_zoom).max(8.0),
                        ),
                    );
                    if prefix_rect.expand(4.0).contains(local) {
                        return Some((index, line.paragraph_index));
                    }
                }
            }
            continue;
        }
        let galley = layout_text_item_galley(
            painter,
            doc.width,
            &clean,
            app.view.zoom,
            Color32::WHITE,
            None,
        );
        let aligned_local = local + Vec2::new(galley.rect.left(), 0.0);
        for (para_idx, kind, prefix_rect) in collect_list_prefix_rects(&galley, &clean.text) {
            if matches!(kind, ListItemKind::Checkbox { .. })
                && prefix_rect.expand(4.0).contains(aligned_local)
            {
                return Some((index, para_idx));
            }
        }
    }
    None
}

fn rounded_checkbox_points(
    box_c: Pos2,
    half: f32,
    corner_r: f32,
    to_screen: impl Fn(Pos2) -> Pos2,
) -> Vec<Pos2> {
    let r = corner_r.clamp(0.0, half * 0.9);
    const SUBDIVISIONS: usize = 4;
    let corners = [
        (
            Vec2::new(half - r, -half + r),
            -std::f32::consts::FRAC_PI_2,
            0.0,
        ),
        (
            Vec2::new(half - r, half - r),
            0.0,
            std::f32::consts::FRAC_PI_2,
        ),
        (
            Vec2::new(-half + r, half - r),
            std::f32::consts::FRAC_PI_2,
            std::f32::consts::PI,
        ),
        (
            Vec2::new(-half + r, -half + r),
            std::f32::consts::PI,
            3.0 * std::f32::consts::FRAC_PI_2,
        ),
    ];
    let mut pts = Vec::with_capacity(corners.len() * (SUBDIVISIONS + 1));
    for (center_offset, a0, a1) in corners {
        for step in 0..=SUBDIVISIONS {
            let frac = step as f32 / SUBDIVISIONS as f32;
            let angle = a0 + (a1 - a0) * frac;
            let (sin, cos) = angle.sin_cos();
            pts.push(to_screen(
                box_c + center_offset + Vec2::new(r * cos, r * sin),
            ));
        }
    }
    pts
}

fn paint_list_prefix_markers_from_rects(
    painter: &egui::Painter,
    prefix_rects: &[(usize, ListItemKind, Rect)],
    item: &TextItem,
    top_left: Pos2,
    colors: [Color32; 2],
    zoom: f32,
) {
    if prefix_rects.is_empty() {
        return;
    }
    let [color, accent] = colors;
    let rot = egui::emath::Rot2::from_angle(item.angle_degrees.to_radians() as f32);
    let to_screen = |local: Pos2| top_left + rot * local.to_vec2();
    let size_px = (item.size * zoom).clamp(4.0, 200.0);
    for (_para_idx, kind, r) in prefix_rects {
        let cx = r.center().x;
        let cy = r.center().y;
        match *kind {
            ListItemKind::Bullet => {
                let rad = (size_px * 0.14).clamp(1.6, 8.0);
                painter.circle_filled(to_screen(pos2(cx, cy)), rad, color);
            }
            ListItemKind::Checkbox { checked } => {
                let half = (size_px * 0.34).clamp(4.5, 16.0);
                let corner_r = (half * 0.28).clamp(1.6, 4.5);
                let sw = (half * 0.22).clamp(1.1, 2.5);
                let box_c = pos2(cx, cy);
                if checked {
                    let pts = rounded_checkbox_points(box_c, half, corner_r, to_screen);
                    painter.add(Shape::convex_polygon(pts, accent, Stroke::NONE));
                    let stroke_w = (half * 0.28).clamp(1.2, 3.2);
                    let p_a = to_screen(box_c + Vec2::new(-half * 0.52, half * 0.04));
                    let p_b = to_screen(box_c + Vec2::new(-half * 0.10, half * 0.48));
                    let p_c = to_screen(box_c + Vec2::new(half * 0.56, -half * 0.42));
                    painter.add(Shape::line(
                        vec![p_a, p_b, p_c],
                        Stroke::new(stroke_w, Color32::WHITE),
                    ));
                } else {
                    let pts = rounded_checkbox_points(
                        box_c,
                        (half - sw * 0.5).max(1.0),
                        (corner_r - sw * 0.5).max(0.8),
                        to_screen,
                    );
                    painter.add(Shape::closed_line(pts, Stroke::new(sw, color)));
                }
            }
        }
    }
}

fn arc_slice_digest<T>(items: &[Arc<T>]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for item in items {
        hash ^= Arc::as_ptr(item) as usize as u64;
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

fn arc_ptrs_match<T>(cached: &[usize], items: &[Arc<T>]) -> bool {
    cached.len() == items.len()
        && cached
            .iter()
            .zip(items)
            .all(|(&ptr, item)| ptr == Arc::as_ptr(item) as usize)
}

#[inline]
fn scale_rect_uniform(rect: Rect, scale: f32) -> Rect {
    Rect::from_min_max(
        pos2(
            if rect.min.x.is_finite() {
                rect.min.x * scale
            } else {
                rect.min.x
            },
            if rect.min.y.is_finite() {
                rect.min.y * scale
            } else {
                rect.min.y
            },
        ),
        pos2(
            if rect.max.x.is_finite() {
                rect.max.x * scale
            } else {
                rect.max.x
            },
            if rect.max.y.is_finite() {
                rect.max.y * scale
            } else {
                rect.max.y
            },
        ),
    )
}

/// Scales a laid-out [`egui::Galley`] uniformly in point space and folds the subpixel
/// residual into row positions so `Tessellator`'s `round_text_to_pixels` never snaps
/// canvas text by ±1px during zoom or pan.
fn transform_galley_for_subpixel_zoom(
    base: &Arc<egui::Galley>,
    scale: f32,
    local_offset: Vec2,
) -> Arc<egui::Galley> {
    let scale_is_one = (scale - 1.0).abs() <= 1e-5;
    if scale_is_one && local_offset.length_sq() <= 1e-8 {
        return Arc::clone(base);
    }
    let mut g = (**base).clone();
    g.rect = scale_rect_uniform(g.rect, scale).translate(local_offset);
    g.mesh_bounds = scale_rect_uniform(g.mesh_bounds, scale).translate(local_offset);
    for placed_row in &mut g.rows {
        placed_row.pos = pos2(
            placed_row.pos.x * scale + local_offset.x,
            placed_row.pos.y * scale + local_offset.y,
        );
        if !scale_is_one {
            let row = Arc::make_mut(&mut placed_row.row);
            row.size *= scale;
            row.visuals.mesh_bounds = scale_rect_uniform(row.visuals.mesh_bounds, scale);
            for v in &mut row.visuals.mesh.vertices {
                v.pos = (v.pos.to_vec2() * scale).to_pos2();
            }
        }
    }
    Arc::new(g)
}

fn make_unrounded_text_shape(
    galley_origin: Pos2,
    galley: Arc<egui::Galley>,
    color: Color32,
    angle: f32,
    ppp: f32,
) -> Shape {
    let safe_ppp = if ppp.is_finite() && ppp > 0.1 {
        ppp
    } else {
        1.0
    };
    let snapped_pos = egui::emath::GuiRounding::round_to_pixels(galley_origin, safe_ppp);
    let world_residual = galley_origin - snapped_pos;
    let rot = egui::emath::Rot2::from_angle(angle);
    let local_residual = if angle.abs() <= f32::EPSILON {
        world_residual
    } else {
        rot.inverse() * world_residual
    };
    let adjusted = transform_galley_for_subpixel_zoom(&galley, 1.0, local_residual);
    Shape::Text(egui::epaint::TextShape::new(snapped_pos, adjusted, color).with_angle(angle))
}

fn sync_committed_text_cache(
    app: &mut PaperCraftApp,
    p: &egui::Painter,
    key: CommittedTextKey,
    now_s: f64,
    zoom: f32,
) {
    let doc = &app.session.doc;
    let theme = app.session.prefs.theme;
    let (_, auto_contrast, eff_paper_color) = key.color_key;
    let ppp = p.pixels_per_point();
    let ppp_bits = ppp.to_bits();
    let zoom_bits = zoom.to_bits();
    let glide_active = app.view.motion.camera_glide.is_some();

    let cache = &mut app.canvas_cache.texts;
    let text_cache_hit =
        cache.key.as_ref() == Some(&key) && arc_ptrs_match(&cache.text_ptrs, &doc.texts);

    if !text_cache_hit {
        cache.text_ptrs = doc.texts.iter().map(|i| Arc::as_ptr(i) as usize).collect();
        cache.items.clear();
        cache.items.reserve(doc.texts.len());
        for item in &doc.texts {
            let clean = item.as_ref().sanitized();
            let color = to_color32(eff_paper_color.resolve_ink_color(
                theme,
                auto_contrast,
                clean.color,
                false,
            ));
            let angle = clean.angle_degrees.to_radians() as f32;
            let rot = egui::emath::Rot2::from_angle(angle);
            let mixed_layout = if papercraft_engine::text_has_mixed_math_delimiters(&clean.text) {
                papercraft_engine::layout_mixed_text_item(doc.width, &clean, |raw| {
                    eff_paper_color.resolve_ink_color(theme, auto_contrast, raw, false)
                })
                .map(Arc::new)
            } else {
                None
            };
            let rough_page_rect = if let Some(ref ml) = mixed_layout {
                mixed_layout_rough_page_rect(doc.width, &clean, ml)
            } else {
                text_item_rough_page_rect(doc.width, &clean)
            };
            cache.items.push(CachedCommittedTextItem {
                clean,
                color,
                angle,
                rot,
                rough_page_rect,
                mixed_layout,
                mixed_galleys: Vec::new(),
                mixed_galleys_key: None,
                baked_job: None,
                galley: None,
                prefix_rects: Vec::new(),
                emitted_key: None,
                emitted_galley: None,
            });
        }
        cache.key = Some(key);
        cache.baked_zoom = zoom;
        cache.baked_ppp_bits = ppp_bits;
        cache.last_zoom_bits = zoom_bits;
        cache.last_zoom_change_s = now_s;
        cache.pending_zoom_rebake = false;
        return;
    }

    if cache.last_zoom_bits != zoom_bits {
        cache.last_zoom_bits = zoom_bits;
        cache.last_zoom_change_s = now_s;
        cache.pending_zoom_rebake = true;
        p.ctx()
            .request_repaint_after(std::time::Duration::from_millis(85));
    } else if cache.pending_zoom_rebake && (now_s - cache.last_zoom_change_s) < 0.075 {
        p.ctx()
            .request_repaint_after(std::time::Duration::from_millis(85));
    }

    let zoom_active =
        glide_active || (cache.pending_zoom_rebake && (now_s - cache.last_zoom_change_s) < 0.075);
    let ratio = if cache.baked_zoom > 0.0 {
        zoom / cache.baked_zoom
    } else {
        0.0
    };
    let out_of_range = !(0.55..=1.80).contains(&ratio);
    let settled_mismatch =
        !zoom_active && cache.pending_zoom_rebake && (zoom - cache.baked_zoom).abs() > 1e-3;
    let should_rebake = cache.baked_zoom <= 0.0
        || cache.baked_ppp_bits != ppp_bits
        || out_of_range
        || settled_mismatch;

    if should_rebake {
        for entry in &mut cache.items {
            entry.mixed_galleys.clear();
            entry.mixed_galleys_key = None;
            entry.baked_job = None;
            entry.galley = None;
            entry.emitted_key = None;
            entry.emitted_galley = None;
        }
        cache.baked_zoom = zoom;
        cache.baked_ppp_bits = ppp_bits;
        if !zoom_active {
            cache.pending_zoom_rebake = false;
        }
    } else if !zoom_active {
        cache.pending_zoom_rebake = false;
    }
}

struct TextEmitCtx {
    doc_width: u32,
    ink_ctx: Option<TextInkResolveCtx>,
    text_editing: bool,
    text_edit_index: Option<usize>,
    accent: Color32,
    safe_ppp: f32,
    layout_zoom: f32,
    scale_ratio: f32,
    scaled_diff: bool,
    zoom: f32,
    reveal: Option<crate::motion::MathRenderReveal>,
}

fn prepare_committed_text_cache(
    app: &mut PaperCraftApp,
    p: &egui::Painter,
    t: &Tokens,
) -> Option<TextEmitCtx> {
    if app.session.doc.texts.is_empty() {
        app.view.motion.math_render_reveal = None;
        app.canvas_cache.texts.key = None;
        app.canvas_cache.texts.text_ptrs.clear();
        app.canvas_cache.texts.baked_zoom = 0.0;
        app.canvas_cache.texts.pending_zoom_rebake = false;
        app.canvas_cache.texts.items.clear();
        return None;
    }
    let page_key = (
        app.session.active_notebook,
        app.session.doc.active_page_index(),
    );
    let reveal = if let Some(mut rev) = app.view.motion.math_render_reveal {
        let valid_target = rev.page_key == page_key
            && app
                .session
                .doc
                .texts
                .iter()
                .any(|t_arc| Arc::as_ptr(t_arc) as usize == rev.text_ptr);
        if !valid_target {
            app.view.motion.math_render_reveal = None;
            None
        } else {
            let egui_ctx = p.ctx();
            let dt = crate::motion::sanitize_dt(egui_ctx.input(|i| i.stable_dt));
            let pass_nr = egui_ctx.cumulative_pass_nr();
            if rev.advance(dt, pass_nr) {
                app.view.motion.math_render_reveal = Some(rev);
                egui_ctx.request_repaint();
                Some(rev)
            } else {
                app.view.motion.math_render_reveal = None;
                None
            }
        }
    } else {
        None
    };

    let doc = &app.session.doc;
    let theme = app.session.prefs.theme;
    let (auto_contrast, eff_paper_color) = crate::effective_doc_ink_context(app);
    let color_key = (theme, auto_contrast, eff_paper_color);
    let text_digest = arc_slice_digest(&doc.texts);
    let key = CommittedTextKey {
        page_key,
        color_key,
        text_digest,
        text_count: doc.texts.len(),
        doc_width: doc.width,
    };
    let doc_width = doc.width;
    let zoom = app.view.zoom;
    let now_s = p.ctx().input(|i| i.time);
    sync_committed_text_cache(app, p, key, now_s, zoom);

    let layout_zoom = app.canvas_cache.texts.baked_zoom.max(0.05);
    let scale_ratio = (zoom / layout_zoom).clamp(0.25, 4.0);
    Some(TextEmitCtx {
        doc_width,
        ink_ctx: Some(TextInkResolveCtx {
            theme,
            auto_contrast,
            paper_color: eff_paper_color,
        }),
        text_editing: app.view.text_editing,
        text_edit_index: app.view.text_edit_index,
        accent: t.accent,
        safe_ppp: p.pixels_per_point().max(0.1),
        layout_zoom,
        scale_ratio,
        scaled_diff: (scale_ratio - 1.0).abs() > 1e-5,
        zoom,
        reveal,
    })
}

fn emit_committed_text_index(
    app: &mut PaperCraftApp,
    page_painter: &egui::Painter,
    visible_clip: Rect,
    xf: Affine2,
    ctx: &TextEmitCtx,
    index: usize,
) {
    if ctx.text_editing && ctx.text_edit_index == Some(index) {
        return;
    }
    let item_reveal = ctx.reveal.filter(|rev| {
        app.canvas_cache
            .texts
            .text_ptrs
            .get(index)
            .copied()
            .is_some_and(|ptr| ptr == rev.text_ptr)
    });
    let Some(entry) = app.canvas_cache.texts.items.get_mut(index) else {
        return;
    };
    let rough_screen = rough_page_rect_to_screen(entry.rough_page_rect, xf);
    if !rough_screen.intersects(visible_clip) {
        return;
    }
    if let Some(mixed) = entry.mixed_layout.clone() {
        emit_committed_mixed_text_item(page_painter, xf, ctx, entry, &mixed, item_reveal);
        return;
    }
    let base_galley = if let Some(job) = &entry.baked_job {
        let fresh = page_painter.layout_job((**job).clone());
        if entry
            .galley
            .as_ref()
            .is_none_or(|prev| !Arc::ptr_eq(prev, &fresh))
        {
            entry.prefix_rects = collect_list_prefix_rects(&fresh, &entry.clean.text);
            entry.galley = Some(Arc::clone(&fresh));
            entry.emitted_key = None;
            entry.emitted_galley = None;
        }
        fresh
    } else {
        let job = build_text_layout_job_for_item(
            page_painter,
            ctx.doc_width,
            &entry.clean,
            ctx.layout_zoom,
            entry.color,
            ctx.ink_ctx,
        );
        let built = page_painter.layout_job(job.clone());
        entry.prefix_rects = collect_list_prefix_rects(&built, &entry.clean.text);
        entry.baked_job = Some(Arc::new(job));
        entry.galley = Some(Arc::clone(&built));
        entry.emitted_key = None;
        entry.emitted_galley = None;
        built
    };

    let screen = xf.to_screen(Point::new(entry.clean.x, entry.clean.y));
    let top_left = pos2(screen.x as f32, screen.y as f32);
    let galley_origin =
        top_left + entry.rot * Vec2::new(-base_galley.rect.left() * ctx.scale_ratio, 0.0);
    let snapped_pos = egui::emath::GuiRounding::round_to_pixels(galley_origin, ctx.safe_ppp);
    let world_residual = galley_origin - snapped_pos;
    let local_residual = if entry.angle.abs() <= f32::EPSILON {
        world_residual
    } else {
        entry.rot.inverse() * world_residual
    };

    let emit_key = (
        ctx.zoom.to_bits(),
        ctx.safe_ppp.to_bits(),
        local_residual.x.to_bits(),
        local_residual.y.to_bits(),
        Arc::as_ptr(&base_galley) as usize,
    );
    let emitted_galley = if entry.emitted_key == Some(emit_key)
        && let Some(cached) = &entry.emitted_galley
    {
        Arc::clone(cached)
    } else {
        let built =
            transform_galley_for_subpixel_zoom(&base_galley, ctx.scale_ratio, local_residual);
        entry.emitted_key = Some(emit_key);
        entry.emitted_galley = Some(Arc::clone(&built));
        built
    };

    page_painter.add(egui::Shape::Text(
        egui::epaint::TextShape::new(snapped_pos, emitted_galley, entry.color)
            .with_angle(entry.angle),
    ));
    if ctx.scaled_diff && !entry.prefix_rects.is_empty() {
        let scaled_rects: Vec<(usize, ListItemKind, Rect)> = entry
            .prefix_rects
            .iter()
            .map(|&(p_idx, kind, r)| (p_idx, kind, scale_rect_uniform(r, ctx.scale_ratio)))
            .collect();
        paint_list_prefix_markers_from_rects(
            page_painter,
            &scaled_rects,
            &entry.clean,
            galley_origin,
            [entry.color, ctx.accent],
            ctx.zoom,
        );
    } else {
        paint_list_prefix_markers_from_rects(
            page_painter,
            &entry.prefix_rects,
            &entry.clean,
            galley_origin,
            [entry.color, ctx.accent],
            ctx.zoom,
        );
    }
}

fn mixed_layout_rough_page_rect(
    doc_width: u32,
    clean: &TextItem,
    mixed: &papercraft_engine::MixedTextLayout,
) -> Rect {
    let origin = pos2(clean.x as f32, clean.y as f32);
    let rot = egui::emath::Rot2::from_angle(clean.angle_degrees.to_radians() as f32);
    let box_w = mixed
        .content_width
        .max(f64::from(clean.effective_max_width(doc_width))) as f32
        + 32.0;
    let box_h = mixed.total_height as f32 + 24.0;
    let corners = [
        origin + rot * Vec2::new(-24.0, -16.0),
        origin + rot * Vec2::new(box_w, -16.0),
        origin + rot * Vec2::new(-24.0, box_h),
        origin + rot * Vec2::new(box_w, box_h),
    ];
    let mut r = Rect::NOTHING;
    for corner in corners {
        r.extend_with(corner);
    }
    r
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

#[derive(Clone, Default)]
struct MixedMathTexCache {
    tick: u64,
    map: std::collections::HashMap<(u64, usize, u32, u32), (u64, egui::TextureHandle)>,
}

fn cached_mixed_math_texture(
    ctx: &egui::Context,
    svg: &papercraft_engine::RenderedMathSvg,
    px_w: u32,
    px_h: u32,
) -> Option<egui::TextureHandle> {
    if svg.svg_bytes.is_empty() || px_w == 0 || px_h == 0 {
        return None;
    }
    let cache_id = egui::Id::unique("papercraft_mixed_math_tex_cache");
    let key = (fnv1a_64(&svg.svg_bytes), svg.svg_bytes.len(), px_w, px_h);
    if let Some(hit) = ctx.data_mut(|d| {
        let cache = d.get_temp_mut_or_default::<MixedMathTexCache>(cache_id);
        if let Some(entry) = cache.map.get_mut(&key) {
            cache.tick = cache.tick.saturating_add(1);
            entry.0 = cache.tick;
            Some(entry.1.clone())
        } else {
            None
        }
    }) {
        return Some(hit);
    }
    let rgba =
        papercraft_engine::render_svg_to_rgba_premultiplied(&svg.svg_bytes, px_w, px_h, None)?;
    let color_img =
        egui::ColorImage::from_rgba_premultiplied([px_w as usize, px_h as usize], &rgba);
    let handle = ctx.load_texture(
        format!("pc_mixed_math_{}_{}_{}_{}", key.0, key.1, key.2, key.3),
        color_img,
        egui::TextureOptions::LINEAR,
    );
    ctx.data_mut(|d| {
        let cache = d.get_temp_mut_or_default::<MixedMathTexCache>(cache_id);
        if cache.map.len() >= 256
            && let Some(oldest_key) = cache
                .map
                .iter()
                .min_by_key(|(_, (tick, _))| *tick)
                .map(|(k, _)| *k)
        {
            cache.map.remove(&oldest_key);
        }
        cache.tick = cache.tick.saturating_add(1);
        cache.map.insert(key, (cache.tick, handle.clone()));
    });
    Some(handle)
}

fn sync_mixed_text_galleys(
    page_painter: &egui::Painter,
    ctx: &TextEmitCtx,
    entry: &mut CachedCommittedTextItem,
    mixed: &papercraft_engine::MixedTextLayout,
) {
    let galleys_key = (ctx.layout_zoom.to_bits(), ctx.safe_ppp.to_bits());
    if entry.mixed_galleys_key == Some(galleys_key) {
        return;
    }
    entry.mixed_galleys.clear();
    for line in &mixed.lines {
        for elem in &line.items {
            if let papercraft_engine::MixedLineItem::Text(run) = elem {
                let font_size = quantize_layout_font_size(run.size * ctx.layout_zoom);
                let run_color = to_color32(run.color);
                let mut fmt = egui::TextFormat {
                    font_id: text_font_id_styled(run.font, font_size, run.bold, run.italic),
                    color: run_color,
                    extra_letter_spacing: entry.clean.letter_spacing * ctx.layout_zoom,
                    ..Default::default()
                };
                if run.underline || run.is_link {
                    fmt.underline = Stroke::new((font_size * 0.065).clamp(1.0, 3.0), run_color);
                }
                if let Some(hl) = run.highlight {
                    fmt.background = to_color32(hl);
                }
                let mut job = egui::text::LayoutJob::single_section(run.text.clone(), fmt);
                job.wrap = egui::text::TextWrapping::no_max_width();
                entry.mixed_galleys.push(page_painter.layout_job(job));
            }
        }
    }
    entry.mixed_galleys_key = Some(galleys_key);
}

struct MixedMathEmitPos {
    top_left: Pos2,
    rot: egui::emath::Rot2,
    unrotated: bool,
    cursor_x_px: f32,
    baseline_y: f64,
}

fn emit_mixed_math_quad(
    page_painter: &egui::Painter,
    ctx: &TextEmitCtx,
    pos: MixedMathEmitPos,
    mb: &papercraft_engine::MixedMathBox,
    reveal: Option<crate::motion::MathRenderReveal>,
) -> f32 {
    let safe_zoom = ctx.zoom.max(0.05);
    let ppp = ctx.safe_ppp.max(0.5);
    let local_x = (mb.x as f32 * safe_zoom).max(pos.cursor_x_px);
    let local_y = mb.y as f32 * safe_zoom;
    let disp_w = (mb.width as f32 * safe_zoom).max(1.0);
    let disp_h = (mb.height as f32 * safe_zoom).max(1.0);
    let run_size = mb.text_size.clamp(6.0, 120.0);

    if !mb.display_mode
        && let Some(hl) = mb.highlight
        && hl.a > 0.0
        && mb.width > 0.0
    {
        let hl_rect = Rect::from_min_size(
            pos2(
                local_x - 1.0 * safe_zoom,
                (pos.baseline_y as f32 - run_size * 0.85) * safe_zoom,
            ),
            Vec2::new(
                (mb.width as f32 + 2.0) * safe_zoom,
                run_size * 1.05 * safe_zoom,
            ),
        );
        let hl_corners = vec![
            pos.top_left + pos.rot * hl_rect.left_top().to_vec2(),
            pos.top_left + pos.rot * hl_rect.right_top().to_vec2(),
            pos.top_left + pos.rot * hl_rect.right_bottom().to_vec2(),
            pos.top_left + pos.rot * hl_rect.left_bottom().to_vec2(),
        ];
        page_painter.add(Shape::convex_polygon(
            hl_corners,
            to_color32(hl),
            Stroke::NONE,
        ));
    }

    let bake_w = (mb.width as f32 * ctx.layout_zoom * ppp)
        .round()
        .clamp(1.0, 2048.0) as u32;
    let bake_h = (mb.height as f32 * ctx.layout_zoom * ppp)
        .round()
        .clamp(1.0, 2048.0) as u32;
    if let Some(handle) = cached_mixed_math_texture(page_painter.ctx(), &mb.svg, bake_w, bake_h) {
        let mut corners = if pos.unrotated {
            let min = egui::emath::GuiRounding::round_to_pixels(
                pos.top_left + Vec2::new(local_x, local_y),
                ppp,
            );
            let exact_sz = if ctx.scaled_diff {
                Vec2::new(disp_w, disp_h)
            } else {
                Vec2::new(bake_w as f32 / ppp, bake_h as f32 / ppp)
            };
            [
                min,
                min + Vec2::new(exact_sz.x, 0.0),
                min + exact_sz,
                min + Vec2::new(0.0, exact_sz.y),
            ]
        } else {
            [
                pos.top_left + pos.rot * Vec2::new(local_x, local_y),
                pos.top_left + pos.rot * Vec2::new(local_x + disp_w, local_y),
                pos.top_left + pos.rot * Vec2::new(local_x + disp_w, local_y + disp_h),
                pos.top_left + pos.rot * Vec2::new(local_x, local_y + disp_h),
            ]
        };
        if let Some(rev) = reveal {
            let center = Pos2::new(
                (corners[0].x + corners[2].x) * 0.5,
                (corners[0].y + corners[2].y) * 0.5,
            );
            let scale = rev.quad_scale();
            let offset_y = rev.quad_offset_y_px();
            for corner in &mut corners {
                *corner = center + (*corner - center) * scale + Vec2::new(0.0, offset_y);
            }
            let glow = rev.glow_alpha();
            if glow > 0.002 {
                let glow_base = if mb.is_chemistry {
                    Color32::from_rgb(0x0D, 0x94, 0x88)
                } else {
                    Color32::from_rgb(0x4F, 0x46, 0xE5)
                };
                let pad = (3.0 * safe_zoom).clamp(2.0, 8.0);
                let pulse = vec![
                    corners[0] + Vec2::new(-pad, -pad),
                    corners[1] + Vec2::new(pad, -pad),
                    corners[2] + Vec2::new(pad, pad),
                    corners[3] + Vec2::new(-pad, pad),
                ];
                page_painter.add(Shape::convex_polygon(
                    pulse,
                    glow_base.gamma_multiply(glow),
                    Stroke::NONE,
                ));
            }
            let a = (rev.quad_alpha().clamp(0.0, 1.0) * 255.0).round() as u8;
            let tint = Color32::from_rgba_premultiplied(a, a, a, a);
            paint_textured_image_quad_tinted(page_painter, handle.id(), corners, tint);
        } else {
            paint_textured_image_quad(page_painter, handle.id(), corners);
        }
    }

    if !mb.display_mode && (mb.underline || mb.is_link) && mb.width > 0.0 {
        let uy = (pos.baseline_y as f32 + (run_size * 0.14).max(1.5)) * safe_zoom;
        let lw = ((run_size * 0.075).max(1.0) * safe_zoom).clamp(1.0, 4.0);
        let p0 = pos.top_left + pos.rot * Vec2::new(local_x, uy);
        let p1 = pos.top_left + pos.rot * Vec2::new(local_x + disp_w, uy);
        page_painter.add(Shape::line_segment(
            [p0, p1],
            Stroke::new(lw, to_color32(mb.color)),
        ));
    }

    local_x + disp_w
}

fn emit_committed_mixed_text_item(
    page_painter: &egui::Painter,
    xf: Affine2,
    ctx: &TextEmitCtx,
    entry: &mut CachedCommittedTextItem,
    mixed: &papercraft_engine::MixedTextLayout,
    reveal: Option<crate::motion::MathRenderReveal>,
) {
    let safe_zoom = ctx.zoom.max(0.05);
    let ppp = ctx.safe_ppp.max(0.5);
    let screen = xf.to_screen(Point::new(entry.clean.x, entry.clean.y));
    let top_left = pos2(screen.x as f32, screen.y as f32);
    let rot = entry.rot;
    let angle = entry.angle;
    let unrotated = angle.abs() <= 1e-5;

    entry.prefix_rects.clear();
    for line in &mixed.lines {
        if let Some(kind) = line.list_kind {
            entry.prefix_rects.push((
                line.paragraph_index,
                kind,
                Rect::from_min_size(
                    pos2(0.0, line.y_top as f32 * safe_zoom),
                    Vec2::new(
                        line.indent_x as f32 * safe_zoom,
                        (line.base_size * safe_zoom).max(8.0),
                    ),
                ),
            ));
        }
    }
    paint_list_prefix_markers_from_rects(
        page_painter,
        &entry.prefix_rects,
        &entry.clean,
        top_left,
        [entry.color, ctx.accent],
        ctx.zoom,
    );

    sync_mixed_text_galleys(page_painter, ctx, entry, mixed);
    let mut run_idx = 0usize;
    for line in &mixed.lines {
        let mut cursor_x_px = 0.0_f32;
        for elem in &line.items {
            match elem {
                papercraft_engine::MixedLineItem::Text(run) => {
                    let Some(base_galley) = entry.mixed_galleys.get(run_idx).cloned() else {
                        continue;
                    };
                    run_idx += 1;
                    let base_baseline_y = base_galley
                        .rows
                        .first()
                        .and_then(|r| r.row.glyphs.first().map(|g| r.pos.y + g.pos.y))
                        .unwrap_or_else(|| base_galley.size().y * 0.80);
                    let galley_baseline_y = base_baseline_y * ctx.scale_ratio;
                    let adv_w = base_galley.size().x * ctx.scale_ratio;
                    let local_x = (run.x as f32 * safe_zoom).max(cursor_x_px);
                    let local_y = line.baseline_y as f32 * safe_zoom - galley_baseline_y;
                    let world_pos = top_left + rot * Vec2::new(local_x, local_y);
                    let draw_pos = if unrotated {
                        egui::emath::GuiRounding::round_to_pixels(world_pos, ppp)
                    } else {
                        world_pos
                    };
                    if !run.text.is_empty() {
                        let galley = if ctx.scaled_diff {
                            transform_galley_for_subpixel_zoom(
                                &base_galley,
                                ctx.scale_ratio,
                                Vec2::ZERO,
                            )
                        } else {
                            base_galley
                        };
                        page_painter.add(egui::Shape::Text(
                            egui::epaint::TextShape::new(draw_pos, galley, to_color32(run.color))
                                .with_angle(angle),
                        ));
                    }
                    cursor_x_px = local_x + adv_w;
                }
                papercraft_engine::MixedLineItem::Math(mb) => {
                    cursor_x_px = emit_mixed_math_quad(
                        page_painter,
                        ctx,
                        MixedMathEmitPos {
                            top_left,
                            rot,
                            unrotated,
                            cursor_x_px,
                            baseline_y: line.baseline_y,
                        },
                        mb,
                        reveal,
                    );
                }
            }
        }
    }
}

#[allow(dead_code)]
fn paint_committed_text(app: &mut PaperCraftApp, p: &egui::Painter, xf: Affine2, t: &Tokens) {
    let Some(ctx) = prepare_committed_text_cache(app, p, t) else {
        return;
    };
    let visible_clip = p.clip_rect().expand(48.0);
    for index in 0..app.canvas_cache.texts.items.len() {
        emit_committed_text_index(app, p, visible_clip, xf, &ctx, index);
    }
}

/// Sanitizes, deduplicates, and triangulates a simple polygon via safe ear-clipping.
fn ear_clip_polygon_vertices(pts: &[Pos2], min_dist_sq: f32) -> Option<(Vec<Pos2>, Vec<u32>)> {
    if pts.len() < 3 {
        return None;
    }
    let mut clean: Vec<Pos2> = Vec::with_capacity(pts.len());
    for &p in pts {
        if !p.x.is_finite() || !p.y.is_finite() {
            continue;
        }
        if clean
            .last()
            .is_none_or(|prev| prev.distance_sq(p) > min_dist_sq)
        {
            clean.push(p);
        }
    }
    if clean.len() >= 3
        && clean
            .first()
            .zip(clean.last())
            .is_some_and(|(a, b)| a.distance_sq(*b) <= min_dist_sq)
    {
        clean.pop();
    }
    if clean.len() < 3 {
        return None;
    }

    let area2: f32 = clean
        .iter()
        .enumerate()
        .map(|(i, a)| {
            let b = clean[(i + 1) % clean.len()];
            a.x * b.y - b.x * a.y
        })
        .sum();
    if area2.abs() < 1e-4 {
        return None;
    }
    let ccw = area2 > 0.0;

    let mut indices = Vec::with_capacity((clean.len() - 2) * 3);
    let mut rem: Vec<usize> = (0..clean.len()).collect();
    let max_iters = rem
        .len()
        .saturating_mul(rem.len())
        .saturating_mul(2)
        .saturating_add(rem.len());
    let mut iters = 0usize;
    let mut cursor = 0usize;
    let mut steps_since_clip = 0usize;
    while rem.len() > 2 && iters < max_iters {
        iters += 1;
        let n = rem.len();
        cursor %= n;
        let i_prev = rem[(cursor + n - 1) % n];
        let i_curr = rem[cursor];
        let i_next = rem[(cursor + 1) % n];

        let a = clean[i_prev];
        let b = clean[i_curr];
        let c = clean[i_next];
        let cross = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
        let is_convex = if ccw { cross > 1e-4 } else { cross < -1e-4 };
        let can_clip = if steps_since_clip >= 2 * n {
            true
        } else if steps_since_clip >= n {
            is_convex
        } else if is_convex {
            !rem.iter().copied().any(|idx| {
                idx != i_prev
                    && idx != i_curr
                    && idx != i_next
                    && point_in_triangle_2d(clean[idx], a, b, c)
            })
        } else {
            false
        };
        if can_clip {
            indices.extend([i_prev as u32, i_curr as u32, i_next as u32]);
            rem.remove(cursor);
            steps_since_clip = 0;
            continue;
        }
        steps_since_clip = steps_since_clip.saturating_add(1);
        cursor = (cursor + 1) % n;
    }

    if indices.is_empty() && clean.len() >= 3 {
        for i in 1..(clean.len() - 1) {
            indices.extend([0, i as u32, (i + 1) as u32]);
        }
    }
    if indices.is_empty() {
        None
    } else {
        Some((clean, indices))
    }
}

/// Triangulates a simple polygon (including concave shapes such as stars) via safe ear-clipping
/// and constructs its filled `Shape::mesh` if non-degenerate.
pub(crate) fn build_polygon_fill_shape(pts: &[Pos2], fill_color: Color32) -> Option<Shape> {
    if fill_color.a() == 0 {
        return None;
    }
    let (clean, indices) = ear_clip_polygon_vertices(pts, 0.04)?;
    let mut mesh = Mesh::default();
    mesh.vertices
        .extend(clean.into_iter().map(|p| egui::epaint::Vertex {
            pos: p,
            uv: egui::epaint::WHITE_UV,
            color: fill_color,
        }));
    mesh.indices = indices;
    Some(Shape::mesh(Arc::new(mesh)))
}

/// Triangulates a simple polygon (including concave shapes such as stars) via safe ear-clipping
/// and paints its filled interior with `fill_color`.
pub(crate) fn paint_polygon_fill(painter: &egui::Painter, pts: &[Pos2], fill_color: Color32) {
    if let Some(shape) = build_polygon_fill_shape(pts, fill_color) {
        painter.add(shape);
    }
}

fn point_in_triangle_2d(p: Pos2, a: Pos2, b: Pos2, c: Pos2) -> bool {
    let min_x = a.x.min(b.x).min(c.x);
    let max_x = a.x.max(b.x).max(c.x);
    let min_y = a.y.min(b.y).min(c.y);
    let max_y = a.y.max(b.y).max(c.y);
    if p.x < min_x || p.x > max_x || p.y < min_y || p.y > max_y {
        return false;
    }
    let s1 = (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x);
    let s2 = (c.x - b.x) * (p.y - b.y) - (c.y - b.y) * (p.x - b.x);
    let s3 = (a.x - c.x) * (p.y - c.y) - (a.y - c.y) * (p.x - c.x);
    // Use an open-interior test so collinear edge/duplicate vertices do not block ear clipping.
    (s1 > 1e-4 && s2 > 1e-4 && s3 > 1e-4) || (s1 < -1e-4 && s2 < -1e-4 && s3 < -1e-4)
}

pub(crate) trait ShapeSink {
    fn push_shape(&mut self, shape: Shape);
}

impl ShapeSink for Vec<Shape> {
    fn push_shape(&mut self, shape: Shape) {
        self.push(shape);
    }
}

impl ShapeSink for &egui::Painter {
    fn push_shape(&mut self, shape: Shape) {
        self.add(shape);
    }
}

const POLYLINE_STROKE_FEATHER_PT: f32 = 0.75;
/// Handles acute corners down to ~19.2 degrees cleanly without bevel chopping.
const POLYLINE_MITER_LIMIT: f32 = 6.0;
const MAX_POLYLINE_STROKE_VERTICES: usize = 250_000;

#[derive(Clone, Copy)]
struct PolySegGeom {
    a: Pos2,
    b: Pos2,
    d: Vec2,
    n: Vec2,
    len: f32,
}

#[derive(Clone, Copy)]
struct PolyJoinInfo {
    miter: Vec2,
    back: f32,
    can_miter: bool,
}

#[derive(Clone, Copy)]
struct PolyStrokeStyle {
    core_half: f32,
    outer_half: f32,
    feather: f32,
    color: Color32,
}

#[inline]
fn push_stroke_vertex(mesh: &mut Mesh, pos: Pos2, color: Color32) -> Option<u32> {
    if mesh.vertices.len() >= MAX_POLYLINE_STROKE_VERTICES
        || !pos.x.is_finite()
        || !pos.y.is_finite()
    {
        return None;
    }
    let idx = u32::try_from(mesh.vertices.len()).ok()?;
    mesh.vertices.push(egui::epaint::Vertex {
        pos,
        uv: egui::epaint::WHITE_UV,
        color,
    });
    Some(idx)
}

#[inline]
fn push_stroke_quad(mesh: &mut Mesh, a: u32, b: u32, c: u32, d: u32) {
    mesh.indices.extend_from_slice(&[a, b, c, a, c, d]);
}

#[inline]
fn push_stroke_tri(mesh: &mut Mesh, a: u32, b: u32, c: u32) {
    mesh.indices.extend_from_slice(&[a, b, c]);
}

fn append_open_cap_aa(mesh: &mut Mesh, p: Pos2, out_dir: Vec2, n: Vec2, style: PolyStrokeStyle) {
    let c_pos_p = p + n * style.core_half;
    let c_neg_p = p - n * style.core_half;
    let o_pos_p = p + n * style.outer_half;
    let o_neg_p = p - n * style.outer_half;
    let cap_c_pos_p = c_pos_p + out_dir * style.feather;
    let cap_c_neg_p = c_neg_p + out_dir * style.feather;
    let cap_o_pos_p = o_pos_p + out_dir * style.feather;
    let cap_o_neg_p = o_neg_p + out_dir * style.feather;

    let (
        Some(c_pos),
        Some(c_neg),
        Some(o_pos),
        Some(o_neg),
        Some(cap_c_pos),
        Some(cap_c_neg),
        Some(cap_o_pos),
        Some(cap_o_neg),
    ) = (
        push_stroke_vertex(mesh, c_pos_p, style.color),
        push_stroke_vertex(mesh, c_neg_p, style.color),
        push_stroke_vertex(mesh, o_pos_p, Color32::TRANSPARENT),
        push_stroke_vertex(mesh, o_neg_p, Color32::TRANSPARENT),
        push_stroke_vertex(mesh, cap_c_pos_p, Color32::TRANSPARENT),
        push_stroke_vertex(mesh, cap_c_neg_p, Color32::TRANSPARENT),
        push_stroke_vertex(mesh, cap_o_pos_p, Color32::TRANSPARENT),
        push_stroke_vertex(mesh, cap_o_neg_p, Color32::TRANSPARENT),
    )
    else {
        return;
    };

    push_stroke_quad(mesh, c_pos, cap_c_pos, cap_c_neg, c_neg);
    push_stroke_quad(mesh, c_pos, o_pos, cap_o_pos, cap_c_pos);
    push_stroke_quad(mesh, c_neg, cap_c_neg, cap_o_neg, o_neg);
}

/// Zero-overlap continuous mitered strip for closed loops and non-inverted open paths.
fn append_polyline_stroke_regime_a(
    mesh: &mut Mesh,
    clean: &[Pos2],
    segs: &[PolySegGeom],
    joins: &[PolyJoinInfo],
    is_closed: bool,
    style: PolyStrokeStyle,
) {
    let mut ring: Vec<[u32; 4]> = Vec::with_capacity(clean.len());
    for (p, join) in clean.iter().zip(joins.iter()) {
        let m = join.miter;
        let (Some(op), Some(cp), Some(cn), Some(on)) = (
            push_stroke_vertex(mesh, *p + m * style.outer_half, Color32::TRANSPARENT),
            push_stroke_vertex(mesh, *p + m * style.core_half, style.color),
            push_stroke_vertex(mesh, *p - m * style.core_half, style.color),
            push_stroke_vertex(mesh, *p - m * style.outer_half, Color32::TRANSPARENT),
        ) else {
            return;
        };
        ring.push([op, cp, cn, on]);
    }

    for i in 0..segs.len() {
        let j = (i + 1) % ring.len();
        let a = ring[i];
        let b = ring[j];
        push_stroke_quad(mesh, a[1], b[1], b[2], a[2]);
        push_stroke_quad(mesh, a[0], b[0], b[1], a[1]);
        push_stroke_quad(mesh, a[2], b[2], b[3], a[3]);
    }

    if !is_closed
        && let (Some(first_p), Some(first_seg), Some(last_p), Some(last_seg)) =
            (clean.first(), segs.first(), clean.last(), segs.last())
    {
        append_open_cap_aa(mesh, *first_p, -first_seg.d, first_seg.n, style);
        append_open_cap_aa(mesh, *last_p, last_seg.d, last_seg.n, style);
    }
}

/// Fallback builder for extreme needles (< 19 deg), 180-deg foldbacks, and short thick segments.
fn append_polyline_stroke_regime_b(
    mesh: &mut Mesh,
    clean: &[Pos2],
    segs: &[PolySegGeom],
    is_closed: bool,
    style: PolyStrokeStyle,
) {
    for seg in segs {
        let (
            Some(a_op),
            Some(a_cp),
            Some(a_cn),
            Some(a_on),
            Some(b_op),
            Some(b_cp),
            Some(b_cn),
            Some(b_on),
        ) = (
            push_stroke_vertex(mesh, seg.a + seg.n * style.outer_half, Color32::TRANSPARENT),
            push_stroke_vertex(mesh, seg.a + seg.n * style.core_half, style.color),
            push_stroke_vertex(mesh, seg.a - seg.n * style.core_half, style.color),
            push_stroke_vertex(mesh, seg.a - seg.n * style.outer_half, Color32::TRANSPARENT),
            push_stroke_vertex(mesh, seg.b + seg.n * style.outer_half, Color32::TRANSPARENT),
            push_stroke_vertex(mesh, seg.b + seg.n * style.core_half, style.color),
            push_stroke_vertex(mesh, seg.b - seg.n * style.core_half, style.color),
            push_stroke_vertex(mesh, seg.b - seg.n * style.outer_half, Color32::TRANSPARENT),
        )
        else {
            return;
        };
        push_stroke_quad(mesh, a_cp, b_cp, b_cn, a_cn);
        push_stroke_quad(mesh, a_op, b_op, b_cp, a_cp);
        push_stroke_quad(mesh, a_cn, b_cn, b_on, a_on);
    }

    let join_start = usize::from(!is_closed);
    let join_end = if is_closed {
        segs.len()
    } else {
        clean.len().saturating_sub(1)
    };
    for i in join_start..join_end {
        let prev = segs[(i + segs.len() - 1) % segs.len()];
        let next = segs[i];
        let p = clean[i];
        let cross = prev.d.x * next.d.y - prev.d.y * next.d.x;
        let dot = prev.d.x * next.d.x + prev.d.y * next.d.y;
        if cross.abs() <= 1e-4 && dot > 0.0 {
            continue;
        }
        let s_out = if cross >= 0.0 { -1.0 } else { 1.0 };
        let bisector = (prev.n + next.n) * s_out;
        let b_len = bisector.length();
        if !b_len.is_finite() || b_len <= 1e-4 {
            append_open_cap_aa(mesh, p, prev.d, prev.n, style);
            continue;
        }
        let denom = 1.0 + dot;
        let n0 = prev.n * s_out;
        let n1 = next.n * s_out;
        let (Some(vp), Some(c0), Some(c1), Some(o0), Some(o1)) = (
            push_stroke_vertex(mesh, p, style.color),
            push_stroke_vertex(mesh, p + n0 * style.core_half, style.color),
            push_stroke_vertex(mesh, p + n1 * style.core_half, style.color),
            push_stroke_vertex(mesh, p + n0 * style.outer_half, Color32::TRANSPARENT),
            push_stroke_vertex(mesh, p + n1 * style.outer_half, Color32::TRANSPARENT),
        ) else {
            return;
        };
        if denom > 1e-6 && (2.0 / denom).sqrt() <= POLYLINE_MITER_LIMIT {
            let m = (prev.n + next.n) * (s_out / denom);
            let (Some(cm), Some(om)) = (
                push_stroke_vertex(mesh, p + m * style.core_half, style.color),
                push_stroke_vertex(mesh, p + m * style.outer_half, Color32::TRANSPARENT),
            ) else {
                return;
            };
            push_stroke_tri(mesh, vp, c0, cm);
            push_stroke_tri(mesh, vp, cm, c1);
            push_stroke_quad(mesh, c0, o0, om, cm);
            push_stroke_quad(mesh, cm, om, o1, c1);
        } else {
            let bn = bisector / b_len;
            let c0_p = p + n0 * style.core_half;
            let c1_p = p + n1 * style.core_half;
            let (Some(ob0), Some(ob1)) = (
                push_stroke_vertex(mesh, c0_p + bn * style.feather, Color32::TRANSPARENT),
                push_stroke_vertex(mesh, c1_p + bn * style.feather, Color32::TRANSPARENT),
            ) else {
                return;
            };
            push_stroke_tri(mesh, vp, c0, c1);
            push_stroke_quad(mesh, c0, ob0, ob1, c1);
            push_stroke_tri(mesh, c0, o0, ob0);
            push_stroke_tri(mesh, c1, ob1, o1);
        }
    }

    if !is_closed
        && let (Some(first_p), Some(first_seg), Some(last_p), Some(last_seg)) =
            (clean.first(), segs.first(), clean.last(), segs.last())
    {
        append_open_cap_aa(mesh, *first_p, -first_seg.d, first_seg.n, style);
        append_open_cap_aa(mesh, *last_p, last_seg.d, last_seg.n, style);
    }
}

fn append_polyline_stroke_to_mesh(
    mesh: &mut Mesh,
    pts: &[Pos2],
    closed: bool,
    stroke_w: f32,
    stroke_color: Color32,
) {
    if pts.len() < 2 || !stroke_w.is_finite() || stroke_w <= 0.0 || stroke_color.a() == 0 {
        return;
    }

    let mut clean: Vec<Pos2> = Vec::with_capacity(pts.len());
    for &p in pts {
        if !p.x.is_finite() || !p.y.is_finite() {
            continue;
        }
        if clean.last().is_none_or(|prev| prev.distance_sq(p) > 1e-6) {
            clean.push(p);
        }
    }
    if closed {
        while clean.len() >= 2
            && clean
                .first()
                .zip(clean.last())
                .is_some_and(|(a, b)| a.distance_sq(*b) <= 1e-6)
        {
            clean.pop();
        }
    }
    if clean.len() < 2 {
        return;
    }
    let is_closed = closed && clean.len() >= 3;
    let seg_count = if is_closed {
        clean.len()
    } else {
        clean.len() - 1
    };

    let mut segs: Vec<PolySegGeom> = Vec::with_capacity(seg_count);
    for i in 0..seg_count {
        let a = clean[i];
        let b = clean[(i + 1) % clean.len()];
        let dx = b.x - a.x;
        let dy = b.y - a.y;
        let len = dx.hypot(dy);
        if !len.is_finite() || len <= 1e-4 {
            return;
        }
        let d = Vec2::new(dx / len, dy / len);
        let n = Vec2::new(-d.y, d.x);
        segs.push(PolySegGeom { a, b, d, n, len });
    }

    let half_w = stroke_w * 0.5;
    let feather = POLYLINE_STROKE_FEATHER_PT.min(half_w.max(0.25));
    let core_half = (half_w - feather * 0.5).max(0.0);
    let outer_half = core_half + feather;
    let style = PolyStrokeStyle {
        core_half,
        outer_half,
        feather,
        color: stroke_color,
    };

    let mut joins: Vec<PolyJoinInfo> = Vec::with_capacity(clean.len());
    for i in 0..clean.len() {
        if !is_closed && i == 0 {
            joins.push(PolyJoinInfo {
                miter: segs[0].n,
                back: 0.0,
                can_miter: true,
            });
            continue;
        }
        if !is_closed && i == clean.len() - 1 {
            joins.push(PolyJoinInfo {
                miter: segs[segs.len() - 1].n,
                back: 0.0,
                can_miter: true,
            });
            continue;
        }
        let prev = segs[(i + segs.len() - 1) % segs.len()];
        let next = segs[i];
        let dot = prev.d.x * next.d.x + prev.d.y * next.d.y;
        let cross = prev.d.x * next.d.y - prev.d.y * next.d.x;
        let denom = 1.0 + dot;
        if denom > 1e-6 && (2.0 / denom).sqrt() <= POLYLINE_MITER_LIMIT {
            let miter = (prev.n + next.n) / denom;
            let back = outer_half * cross.abs() / denom;
            let can_miter = miter.x.is_finite() && miter.y.is_finite() && back.is_finite();
            joins.push(PolyJoinInfo {
                miter,
                back,
                can_miter,
            });
        } else {
            joins.push(PolyJoinInfo {
                miter: Vec2::ZERO,
                back: 0.0,
                can_miter: false,
            });
        }
    }

    let use_regime_a = joins.iter().all(|j| j.can_miter)
        && segs.iter().enumerate().all(|(i, seg)| {
            let j = (i + 1) % joins.len();
            joins[i].back + joins[j].back <= seg.len * 0.99
        });

    if use_regime_a {
        append_polyline_stroke_regime_a(mesh, &clean, &segs, &joins, is_closed, style);
    } else {
        append_polyline_stroke_regime_b(mesh, &clean, &segs, is_closed, style);
    }
}

#[inline]
fn push_dash_point(cur_dash: &mut Vec<Pos2>, pt: Pos2) {
    if cur_dash
        .last()
        .is_none_or(|prev| prev.distance_sq(pt) > 1e-4)
    {
        cur_dash.push(pt);
    }
}

fn collect_dot_centers(path: &[Pos2], (dash, cycle): (f64, f64)) -> Vec<Pos2> {
    let mut dots = Vec::new();
    let mut phase = 0.0_f64;
    let mut seg_count = 0usize;
    for pair in path.windows(2) {
        if seg_count >= 10_000 {
            break;
        }
        let (a, b) = (pair[0], pair[1]);
        let (dx, dy) = (f64::from(b.x - a.x), f64::from(b.y - a.y));
        let len = dx.hypot(dy);
        if len <= 1e-3 || !len.is_finite() {
            continue;
        }
        let (ux, uy) = (dx / len, dy / len);
        let mut d = 0.0_f64;
        while d + 1e-4 < len && seg_count < 10_000 {
            phase = phase.rem_euclid(cycle);
            if phase < dash - 1e-3 {
                let take = (dash - phase).min(len - d).max(0.0);
                if phase < 0.5 || d == 0.0 {
                    dots.push(pos2(a.x + (ux * d) as f32, a.y + (uy * d) as f32));
                    seg_count += 1;
                }
                let advance = take.max((len - d).min(1e-2));
                d = (d + advance).min(len);
                phase = (phase + advance).rem_euclid(cycle);
                if (phase - dash).abs() <= 1e-3 {
                    phase = dash;
                }
            } else {
                let skip = (cycle - phase).min(len - d).max(0.0);
                let advance = skip.max((len - d).min(1e-2));
                d = (d + advance).min(len);
                phase = (phase + advance).rem_euclid(cycle);
                if phase >= cycle - 1e-3 {
                    phase = 0.0;
                }
            }
        }
    }
    dots
}

fn emit_dotted_polyline<S: ShapeSink>(
    sink: &mut S,
    path: &[Pos2],
    pattern: (f64, f64),
    dot_r: f32,
    stroke_color: Color32,
) {
    for center in collect_dot_centers(path, pattern) {
        sink.push_shape(Shape::circle_filled(center, dot_r, stroke_color));
    }
}

fn collect_dashed_polylines(
    path: &[Pos2],
    closed: bool,
    (dash, cycle): (f64, f64),
) -> Vec<(Vec<Pos2>, bool)> {
    let mut phase = 0.0_f64;
    let mut seg_count = 0usize;
    let mut dashes: Vec<Vec<Pos2>> = Vec::new();
    let mut cur_dash: Vec<Pos2> = Vec::new();
    for pair in path.windows(2) {
        if seg_count >= 10_000 {
            break;
        }
        let (a, b) = (pair[0], pair[1]);
        let (dx, dy) = (f64::from(b.x - a.x), f64::from(b.y - a.y));
        let len = dx.hypot(dy);
        if len <= 1e-3 || !len.is_finite() {
            continue;
        }
        let (ux, uy) = (dx / len, dy / len);
        let mut d = 0.0_f64;
        while d + 1e-4 < len && seg_count < 10_000 {
            phase = phase.rem_euclid(cycle);
            if phase < dash - 1e-3 {
                let take = (dash - phase).min(len - d).max(0.0);
                if take > 1e-3 {
                    let p0 = pos2(a.x + (ux * d) as f32, a.y + (uy * d) as f32);
                    let p1 = pos2(
                        a.x + (ux * (d + take)) as f32,
                        a.y + (uy * (d + take)) as f32,
                    );
                    push_dash_point(&mut cur_dash, p0);
                    push_dash_point(&mut cur_dash, p1);
                    seg_count += 1;
                }
                let finished_dash = take >= (dash - phase) - 1e-3;
                let advance = take.max((len - d).min(1e-2));
                d = (d + advance).min(len);
                phase = (phase + advance).rem_euclid(cycle);
                if (phase - dash).abs() <= 1e-3 {
                    phase = dash;
                }
                if finished_dash {
                    if cur_dash.len() >= 2 {
                        dashes.push(std::mem::take(&mut cur_dash));
                    } else {
                        cur_dash.clear();
                    }
                }
            } else {
                if cur_dash.len() >= 2 {
                    dashes.push(std::mem::take(&mut cur_dash));
                } else {
                    cur_dash.clear();
                }
                let skip = (cycle - phase).min(len - d).max(0.0);
                let advance = skip.max((len - d).min(1e-2));
                d = (d + advance).min(len);
                phase = (phase + advance).rem_euclid(cycle);
                if phase >= cycle - 1e-3 {
                    phase = 0.0;
                }
            }
        }
    }
    if cur_dash.len() >= 2 {
        dashes.push(cur_dash);
    }
    if closed
        && dashes.len() >= 2
        && let (Some(first_pt), Some(last_pt)) = (
            dashes.first().and_then(|d| d.first()).copied(),
            dashes.last().and_then(|d| d.last()).copied(),
        )
        && first_pt.distance_sq(last_pt) <= 1e-2
        && let Some(tail) = dashes.pop()
    {
        let mut merged = tail;
        if let Some(first_dash) = dashes.first_mut() {
            merged.extend(first_dash.iter().skip(1).copied());
            *first_dash = merged;
        }
    }
    let single_dash = dashes.len() == 1;
    dashes
        .into_iter()
        .map(|mut dash_pts| {
            let is_closed_dash = closed
                && single_dash
                && dash_pts.len() >= 3
                && dash_pts
                    .first()
                    .zip(dash_pts.last())
                    .is_some_and(|(a, b)| a.distance_sq(*b) <= 1e-2);
            if is_closed_dash {
                dash_pts.pop();
            }
            (dash_pts, is_closed_dash)
        })
        .collect()
}

fn emit_dashed_polyline<S: ShapeSink>(
    sink: &mut S,
    path: &[Pos2],
    closed: bool,
    pattern: (f64, f64),
    stroke_w: f32,
    stroke_color: Color32,
) {
    let dashes = collect_dashed_polylines(path, closed, pattern);
    if dashes.is_empty() {
        return;
    }
    let mut mesh = Mesh::default();
    for (dash_pts, is_closed_dash) in dashes {
        append_polyline_stroke_to_mesh(
            &mut mesh,
            &dash_pts,
            is_closed_dash,
            stroke_w,
            stroke_color,
        );
    }
    if !mesh.indices.is_empty() {
        sink.push_shape(Shape::mesh(Arc::new(mesh)));
    }
}

fn emit_polyline_with_style<S: ShapeSink>(
    sink: &mut S,
    pts: &[Pos2],
    closed: bool,
    stroke_w: f32,
    stroke_color: Color32,
    line_style: papercraft_doc::ShapeLineStyle,
) {
    if pts.len() < 2 || !stroke_w.is_finite() || stroke_w <= 0.0 || stroke_color.a() == 0 {
        return;
    }
    let Some((dash_raw, gap_raw)) = line_style.dash_pattern(stroke_w) else {
        let mut mesh = Mesh::default();
        append_polyline_stroke_to_mesh(&mut mesh, pts, closed, stroke_w, stroke_color);
        if !mesh.indices.is_empty() {
            sink.push_shape(Shape::mesh(Arc::new(mesh)));
        }
        return;
    };
    let dash = f64::from(dash_raw.max(1.5));
    let gap = f64::from(gap_raw.max(2.0));
    let cycle = (dash + gap).max(2.0);
    let mut path = pts.to_vec();
    if closed && let Some(first) = path.first().copied() {
        path.push(first);
    }
    if line_style == papercraft_doc::ShapeLineStyle::Dotted {
        let dot_r = (stroke_w * 0.54).clamp(1.0, 24.0);
        emit_dotted_polyline(sink, &path, (dash, cycle), dot_r, stroke_color);
    } else {
        emit_dashed_polyline(sink, &path, closed, (dash, cycle), stroke_w, stroke_color);
    }
}

/// Paints a polyline stroke using `Solid`, `Dashed`, or `Dotted` style.
pub(crate) fn paint_polyline_with_style(
    painter: &egui::Painter,
    pts: &[Pos2],
    closed: bool,
    stroke_w: f32,
    stroke_color: Color32,
    line_style: papercraft_doc::ShapeLineStyle,
) {
    let mut sink = painter;
    emit_polyline_with_style(&mut sink, pts, closed, stroke_w, stroke_color, line_style);
}

fn emit_shape_outline<S: ShapeSink>(
    sink: &mut S,
    shape: &GeometricShape,
    xf: Affine2,
    zoom: f32,
    color: Color32,
    fill_color: Option<Color32>,
) {
    let shape = shape.sanitized();
    let stroke_w = (shape.width * zoom).clamp(0.5, 80.0);
    for (points, closed) in shape.path_segments() {
        if points.len() < 2 {
            continue;
        }
        let screen_points: Vec<Pos2> = points
            .iter()
            .map(|point| {
                let screen = xf.to_screen(*point);
                pos2(screen.x as f32, screen.y as f32)
            })
            .collect();
        if closed
            && let Some(fc) = fill_color
            && let Some(fill_shape) = build_polygon_fill_shape(&screen_points, fc)
        {
            sink.push_shape(fill_shape);
        }
        if color.a() > 0 {
            emit_polyline_with_style(
                sink,
                &screen_points,
                closed,
                stroke_w,
                color,
                shape.line_style,
            );
        }
    }
}

fn paint_shape_outline(
    painter: &egui::Painter,
    shape: &GeometricShape,
    xf: Affine2,
    zoom: f32,
    color: Color32,
    fill_color: Option<Color32>,
) {
    let mut sink = painter;
    emit_shape_outline(&mut sink, shape, xf, zoom, color, fill_color);
}

#[inline]
fn push_scalable_vertex(
    mesh: &mut ScalableRibbonMesh,
    pos: Pos2,
    aa_offset: Vec2,
    rgba: [f32; 4],
) -> Option<u32> {
    if mesh.vertices.len() >= MAX_POLYLINE_STROKE_VERTICES
        || !pos.x.is_finite()
        || !pos.y.is_finite()
        || !aa_offset.x.is_finite()
        || !aa_offset.y.is_finite()
    {
        return None;
    }
    let idx = u32::try_from(mesh.vertices.len()).ok()?;
    mesh.vertices.push(ScalableRibbonVertex {
        pos: [pos.x, pos.y],
        aa_offset: [aa_offset.x, aa_offset.y],
        rgba,
    });
    Some(idx)
}

#[inline]
fn push_scalable_quad(mesh: &mut ScalableRibbonMesh, a: u32, b: u32, c: u32, d: u32) {
    mesh.indices.extend_from_slice(&[a, b, c, a, c, d]);
}

#[inline]
fn push_scalable_tri(mesh: &mut ScalableRibbonMesh, a: u32, b: u32, c: u32) {
    mesh.indices.extend_from_slice(&[a, b, c]);
}

fn append_scalable_open_cap_aa(
    mesh: &mut ScalableRibbonMesh,
    p: Pos2,
    out_dir: Vec2,
    n: Vec2,
    half_w: f32,
    rgba: [f32; 4],
    fringe: [f32; 4],
) {
    let c_pos_p = p + n * half_w;
    let c_neg_p = p - n * half_w;
    let (
        Some(c_pos),
        Some(c_neg),
        Some(o_pos),
        Some(o_neg),
        Some(cap_c_pos),
        Some(cap_c_neg),
        Some(cap_o_pos),
        Some(cap_o_neg),
    ) = (
        push_scalable_vertex(mesh, c_pos_p, Vec2::ZERO, rgba),
        push_scalable_vertex(mesh, c_neg_p, Vec2::ZERO, rgba),
        push_scalable_vertex(mesh, c_pos_p, n, fringe),
        push_scalable_vertex(mesh, c_neg_p, -n, fringe),
        push_scalable_vertex(mesh, c_pos_p, out_dir, fringe),
        push_scalable_vertex(mesh, c_neg_p, out_dir, fringe),
        push_scalable_vertex(mesh, c_pos_p, out_dir + n, fringe),
        push_scalable_vertex(mesh, c_neg_p, out_dir - n, fringe),
    )
    else {
        return;
    };
    push_scalable_quad(mesh, c_pos, o_pos, cap_o_pos, cap_c_pos);
    push_scalable_quad(mesh, c_pos, cap_c_pos, cap_c_neg, c_neg);
    push_scalable_quad(mesh, c_neg, cap_c_neg, cap_o_neg, o_neg);
}

fn append_scalable_polyline_stroke(
    mesh: &mut ScalableRibbonMesh,
    pts: &[Pos2],
    closed: bool,
    half_w: f32,
    rgba: [f32; 4],
) {
    if pts.len() < 2 || !half_w.is_finite() || half_w < 0.0 || rgba[3] <= 0.0 {
        return;
    }
    let mut clean: Vec<Pos2> = Vec::with_capacity(pts.len());
    for &p in pts {
        if !p.x.is_finite() || !p.y.is_finite() {
            continue;
        }
        if clean.last().is_none_or(|prev| prev.distance_sq(p) > 1e-6) {
            clean.push(p);
        }
    }
    if closed {
        while clean.len() >= 2
            && clean
                .first()
                .zip(clean.last())
                .is_some_and(|(a, b)| a.distance_sq(*b) <= 1e-6)
        {
            clean.pop();
        }
    }
    if clean.len() < 2 {
        return;
    }
    let is_closed = closed && clean.len() >= 3;
    let seg_count = if is_closed {
        clean.len()
    } else {
        clean.len() - 1
    };

    let mut segs: Vec<PolySegGeom> = Vec::with_capacity(seg_count);
    for i in 0..seg_count {
        let a = clean[i];
        let b = clean[(i + 1) % clean.len()];
        let dx = b.x - a.x;
        let dy = b.y - a.y;
        let len = dx.hypot(dy);
        if !len.is_finite() || len <= 1e-4 {
            return;
        }
        let d = Vec2::new(dx / len, dy / len);
        let n = Vec2::new(-d.y, d.x);
        segs.push(PolySegGeom { a, b, d, n, len });
    }

    let fringe = [rgba[0], rgba[1], rgba[2], 0.0];
    for seg in &segs {
        let a_cp_p = seg.a + seg.n * half_w;
        let a_cn_p = seg.a - seg.n * half_w;
        let b_cp_p = seg.b + seg.n * half_w;
        let b_cn_p = seg.b - seg.n * half_w;
        let (
            Some(a_op),
            Some(a_cp),
            Some(a_cn),
            Some(a_on),
            Some(b_op),
            Some(b_cp),
            Some(b_cn),
            Some(b_on),
        ) = (
            push_scalable_vertex(mesh, a_cp_p, seg.n, fringe),
            push_scalable_vertex(mesh, a_cp_p, Vec2::ZERO, rgba),
            push_scalable_vertex(mesh, a_cn_p, Vec2::ZERO, rgba),
            push_scalable_vertex(mesh, a_cn_p, -seg.n, fringe),
            push_scalable_vertex(mesh, b_cp_p, seg.n, fringe),
            push_scalable_vertex(mesh, b_cp_p, Vec2::ZERO, rgba),
            push_scalable_vertex(mesh, b_cn_p, Vec2::ZERO, rgba),
            push_scalable_vertex(mesh, b_cn_p, -seg.n, fringe),
        )
        else {
            return;
        };
        if half_w > 0.0 {
            push_scalable_quad(mesh, a_cp, b_cp, b_cn, a_cn);
        }
        push_scalable_quad(mesh, a_op, b_op, b_cp, a_cp);
        push_scalable_quad(mesh, a_cn, b_cn, b_on, a_on);
    }

    let join_start = usize::from(!is_closed);
    let join_end = if is_closed {
        segs.len()
    } else {
        clean.len().saturating_sub(1)
    };
    for i in join_start..join_end {
        let prev = segs[(i + segs.len() - 1) % segs.len()];
        let next = segs[i];
        let p = clean[i];
        let cross = prev.d.x * next.d.y - prev.d.y * next.d.x;
        let dot = prev.d.x * next.d.x + prev.d.y * next.d.y;
        if cross.abs() <= 1e-4 && dot > 0.0 {
            continue;
        }
        let s_out = if cross >= 0.0 { -1.0 } else { 1.0 };
        let bisector = (prev.n + next.n) * s_out;
        let b_len = bisector.length();
        if !b_len.is_finite() || b_len <= 1e-4 {
            append_scalable_open_cap_aa(mesh, p, prev.d, prev.n, half_w, rgba, fringe);
            continue;
        }
        let denom = 1.0 + dot;
        let n0 = prev.n * s_out;
        let n1 = next.n * s_out;
        let c0_p = p + n0 * half_w;
        let c1_p = p + n1 * half_w;
        let (Some(vp), Some(c0), Some(c1), Some(o0), Some(o1)) = (
            push_scalable_vertex(mesh, p, Vec2::ZERO, rgba),
            push_scalable_vertex(mesh, c0_p, Vec2::ZERO, rgba),
            push_scalable_vertex(mesh, c1_p, Vec2::ZERO, rgba),
            push_scalable_vertex(mesh, c0_p, n0, fringe),
            push_scalable_vertex(mesh, c1_p, n1, fringe),
        ) else {
            return;
        };
        if denom > 1e-6 && (2.0 / denom).sqrt() <= POLYLINE_MITER_LIMIT {
            let m = (prev.n + next.n) * (s_out / denom);
            let cm_p = p + m * half_w;
            let (Some(cm), Some(om)) = (
                push_scalable_vertex(mesh, cm_p, Vec2::ZERO, rgba),
                push_scalable_vertex(mesh, cm_p, m, fringe),
            ) else {
                return;
            };
            push_scalable_tri(mesh, vp, c0, cm);
            push_scalable_tri(mesh, vp, cm, c1);
            push_scalable_quad(mesh, c0, o0, om, cm);
            push_scalable_quad(mesh, cm, om, o1, c1);
        } else {
            let bn = bisector / b_len;
            let (Some(ob0), Some(ob1)) = (
                push_scalable_vertex(mesh, c0_p, bn, fringe),
                push_scalable_vertex(mesh, c1_p, bn, fringe),
            ) else {
                return;
            };
            push_scalable_tri(mesh, vp, c0, c1);
            push_scalable_quad(mesh, c0, ob0, ob1, c1);
            push_scalable_tri(mesh, c0, o0, ob0);
            push_scalable_tri(mesh, c1, ob1, o1);
        }
    }

    if !is_closed
        && let (Some(first_p), Some(first_seg), Some(last_p), Some(last_seg)) =
            (clean.first(), segs.first(), clean.last(), segs.last())
    {
        append_scalable_open_cap_aa(
            mesh,
            *first_p,
            -first_seg.d,
            first_seg.n,
            half_w,
            rgba,
            fringe,
        );
        append_scalable_open_cap_aa(mesh, *last_p, last_seg.d, last_seg.n, half_w, rgba, fringe);
    }
}

fn append_scalable_dot(mesh: &mut ScalableRibbonMesh, center: Pos2, radius: f32, rgba: [f32; 4]) {
    if !radius.is_finite() || radius <= 0.0 || rgba[3] <= 0.0 {
        return;
    }
    const SEGMENTS: usize = 12;
    let fringe = [rgba[0], rgba[1], rgba[2], 0.0];
    let Some(center_idx) = push_scalable_vertex(mesh, center, Vec2::ZERO, rgba) else {
        return;
    };
    let mut core_ring = [0_u32; SEGMENTS];
    let mut outer_ring = [0_u32; SEGMENTS];
    for i in 0..SEGMENTS {
        let angle = (i as f32) * (std::f32::consts::TAU / (SEGMENTS as f32));
        let dir = Vec2::new(angle.cos(), angle.sin());
        let p = center + dir * radius;
        let (Some(c_idx), Some(o_idx)) = (
            push_scalable_vertex(mesh, p, Vec2::ZERO, rgba),
            push_scalable_vertex(mesh, p, dir, fringe),
        ) else {
            return;
        };
        core_ring[i] = c_idx;
        outer_ring[i] = o_idx;
    }
    for i in 0..SEGMENTS {
        let next = (i + 1) % SEGMENTS;
        push_scalable_tri(mesh, center_idx, core_ring[i], core_ring[next]);
        push_scalable_quad(
            mesh,
            core_ring[i],
            outer_ring[i],
            outer_ring[next],
            core_ring[next],
        );
    }
}

/// Builds a zoom-invariant page-space mesh for `shape` (used for Band 1 highlighter isolation).
pub(crate) fn build_shape_scalable_mesh(
    shape: &GeometricShape,
    stroke_color: papercraft_color::Color,
    fill_color: Option<papercraft_color::Color>,
) -> ScalableRibbonMesh {
    let shape = shape.sanitized();
    let mut mesh = ScalableRibbonMesh::default();
    let stroke_w = shape.width.clamp(0.5, 500.0);
    let half_w = stroke_w * 0.5;
    let s_rgba = [
        stroke_color.r,
        stroke_color.g,
        stroke_color.b,
        stroke_color.a,
    ];
    let f_rgba = fill_color
        .filter(|fc| fc.a > 0.0)
        .map(|fc| [fc.r, fc.g, fc.b, fc.a]);

    for (points, closed) in shape.path_segments() {
        if points.len() < 2 {
            continue;
        }
        let pts: Vec<Pos2> = points
            .iter()
            .map(|pt| pos2(pt.x as f32, pt.y as f32))
            .collect();
        if closed
            && let Some(fill_rgba) = f_rgba
            && let Some((clean_fill, fill_indices)) = ear_clip_polygon_vertices(&pts, 1e-4)
            && mesh.vertices.len().saturating_add(clean_fill.len()) <= MAX_POLYLINE_STROKE_VERTICES
        {
            let base = mesh.vertices.len() as u32;
            mesh.vertices
                .extend(clean_fill.iter().map(|&p| ScalableRibbonVertex {
                    pos: [p.x, p.y],
                    aa_offset: [0.0, 0.0],
                    rgba: fill_rgba,
                }));
            mesh.indices
                .extend(fill_indices.into_iter().map(|idx| base + idx));
            if s_rgba[3] <= 0.0 {
                append_scalable_polyline_stroke(&mut mesh, &clean_fill, true, 0.0, fill_rgba);
            }
        }
        if s_rgba[3] > 0.0 {
            if let Some((dash_raw, gap_raw)) = shape.line_style.dash_pattern(stroke_w) {
                let dash = f64::from(dash_raw.max(1.5));
                let gap = f64::from(gap_raw.max(2.0));
                let cycle = (dash + gap).max(2.0);
                let mut path = pts;
                if closed && let Some(first) = path.first().copied() {
                    path.push(first);
                }
                if shape.line_style == ShapeLineStyle::Dotted {
                    let dot_r = (stroke_w * 0.54).clamp(1.0, 48.0);
                    for center in collect_dot_centers(&path, (dash, cycle)) {
                        append_scalable_dot(&mut mesh, center, dot_r, s_rgba);
                    }
                } else {
                    for (dash_pts, is_closed_dash) in
                        collect_dashed_polylines(&path, closed, (dash, cycle))
                    {
                        append_scalable_polyline_stroke(
                            &mut mesh,
                            &dash_pts,
                            is_closed_dash,
                            half_w,
                            s_rgba,
                        );
                    }
                }
            } else {
                append_scalable_polyline_stroke(&mut mesh, &pts, closed, half_w, s_rgba);
            }
        }
    }
    mesh
}

fn prepare_committed_shapes_cache(app: &mut PaperCraftApp, p: &egui::Painter, xf: Affine2) {
    let doc = &app.session.doc;
    if doc.shapes.is_empty() {
        app.canvas_cache.shapes.key = None;
        app.canvas_cache.shapes.shape_ptrs.clear();
        app.canvas_cache.shapes.items.clear();
        return;
    }
    let visible_clip = p.clip_rect();
    if !visible_clip.is_positive() {
        return;
    }
    let visible_page = page_rect_for_screen_rect(visible_clip, xf);
    let page_key = (
        app.session.active_notebook,
        app.session.doc.active_page_index(),
    );
    let (auto_contrast, eff_paper_color) = crate::effective_doc_ink_context(app);
    let color_key = (app.session.prefs.theme, auto_contrast, eff_paper_color);
    let shape_digest = arc_slice_digest(&doc.shapes);
    let key = CommittedShapeKey {
        page_key,
        color_key,
        shape_digest,
        shape_count: doc.shapes.len(),
        zoom_bits: app.view.zoom.to_bits(),
    };

    let shapes_cache_hit = app.canvas_cache.shapes.key.as_ref() == Some(&key)
        && arc_ptrs_match(&app.canvas_cache.shapes.shape_ptrs, &doc.shapes);
    if shapes_cache_hit {
        let cache = &mut app.canvas_cache.shapes;
        let viewport_ok = match (cache.built_clip_page, visible_page) {
            (Some(built), Some(vis)) => !cache.built_has_culled || rect_contains_rect(built, vis),
            _ => true,
        };
        if viewport_ok && cache.rendered_pan == app.view.pan {
            return;
        }
        if viewport_ok && cache.translate_steps < MAX_CACHE_TRANSLATE_STEPS {
            let dx = (app.view.pan[0] - cache.rendered_pan[0]) as f32;
            let dy = (app.view.pan[1] - cache.rendered_pan[1]) as f32;
            let delta = egui::vec2(dx, dy);
            for item_shapes in &mut cache.items {
                for shape in item_shapes {
                    shape.translate(delta);
                }
            }
            cache.rendered_pan = app.view.pan;
            cache.translate_steps = cache.translate_steps.saturating_add(1);
            return;
        }
    }

    let clip_page = visible_page.map(|v| {
        let margin = v.w.max(v.h).max(1.0) * 0.5;
        v.inflated(margin)
    });
    let mut culled_any = false;
    let ppp = p.pixels_per_point();
    let mut items = Vec::with_capacity(doc.shapes.len());
    for item in &doc.shapes {
        if item.is_highlighter {
            items.push(Vec::new());
            continue;
        }
        if let Some(clip_rect) = clip_page {
            let page_bounds = shape_broadphase_page_rect(item);
            if !page_bounds.intersects(clip_rect) {
                culled_any = true;
                items.push(Vec::new());
                continue;
            }
        }
        let shape = item.as_ref().sanitized();
        let color = if shape.color.a > 0.0 {
            eff_paper_color.resolve_ink_color(
                app.session.prefs.theme,
                auto_contrast,
                shape.color,
                false,
            )
        } else {
            papercraft_color::Color::TRANSPARENT
        };
        let fill = shape.fill_color.map(|fc| {
            let resolved = eff_paper_color.resolve_ink_color(
                app.session.prefs.theme,
                auto_contrast,
                fc,
                false,
            );
            to_color32(resolved)
        });
        let mut raw_shapes = Vec::with_capacity(2);
        emit_shape_outline(
            &mut raw_shapes,
            &shape,
            xf,
            app.view.zoom,
            to_color32(color),
            fill,
        );
        items.push(pre_tessellate_shapes(raw_shapes, ppp));
    }
    let shape_ptrs: Vec<usize> = doc.shapes.iter().map(|s| Arc::as_ptr(s) as usize).collect();
    let cache = &mut app.canvas_cache.shapes;
    cache.key = Some(key);
    cache.shape_ptrs = shape_ptrs;
    cache.built_clip_page = clip_page;
    cache.built_has_culled = culled_any;
    cache.rendered_pan = app.view.pan;
    cache.translate_steps = 0;
    cache.items = items;
}

fn emit_committed_shape_index(p: &egui::Painter, cache: &CommittedShapeCache, index: usize) {
    if let Some(shapes) = cache.items.get(index) {
        for shape in shapes {
            p.add(shape.clone());
        }
    }
}

#[allow(dead_code)]
fn paint_committed_shapes(app: &mut PaperCraftApp, p: &egui::Painter, xf: Affine2) {
    prepare_committed_shapes_cache(app, p, xf);
    for index in 0..app.canvas_cache.shapes.items.len() {
        emit_committed_shape_index(p, &app.canvas_cache.shapes, index);
    }
}

fn paint_shape_preview(
    app: &mut PaperCraftApp,
    p: &egui::Painter,
    xf: Affine2,
    modifiers: egui::Modifiers,
) {
    let (Some(start), Some(end)) = (app.view.shape_drag_start, app.view.shape_drag_end) else {
        return;
    };
    let effective_modifiers = effective_shape_drag_modifiers(app, modifiers);
    let (start, end, guides) = resolve_shape_drag_with_snap(app, start, end, effective_modifiers);
    app.view.active_snap_guides = guides;
    let pen = app.session.active_pen();
    let eff_border = crate::toolbar::effective_shape_insert_border(app);
    let fill_color = crate::toolbar::effective_shape_insert_fill(app);
    let (auto_contrast, eff_paper_color) = crate::effective_doc_ink_context(app);
    let mut shape = GeometricShape {
        kind: app.view.selected_shape_kind,
        x1: start[0],
        y1: start[1],
        x2: end[0],
        y2: end[1],
        angle_degrees: app.view.shape_angle_degrees,
        curve: app.view.shape_curve,
        color: eff_border.unwrap_or(papercraft_color::Color::TRANSPARENT),
        width: pen.size,
        fill_color,
        line_style: app.view.shape_line_style,
        points: Vec::new(),
        open: false,
        is_highlighter: false,
        z_order: 0,
        group_id: 0,
    };
    let preview_border = if let Some(border) = eff_border {
        to_color32(eff_paper_color.resolve_ink_color(
            app.session.prefs.theme,
            auto_contrast,
            border,
            false,
        ))
    } else if fill_color.is_none() {
        shape.line_style = papercraft_doc::ShapeLineStyle::Dashed;
        Color32::from_rgba_unmultiplied(128, 128, 128, 140)
    } else {
        Color32::TRANSPARENT
    };
    let fill = shape.fill_color.map(|fc| {
        to_color32(eff_paper_color.resolve_ink_color(
            app.session.prefs.theme,
            auto_contrast,
            fc,
            false,
        ))
    });
    paint_shape_outline(p, &shape, xf, app.view.zoom, preview_border, fill);
}

enum RulerSnapVisual {
    Hover {
        edge: f64,
        along: f64,
    },
    Drawing {
        edge: f64,
        start_along: f64,
        end_along: f64,
        distance: f64,
    },
}

fn ruler_tick_intervals(zoom: f32) -> (f64, f64, f64, usize, usize) {
    // `(major, medium, fine_minor, coarse_minor)` in real page points (`pt`).
    const TABLE: &[(f64, f64, f64, f64)] = &[
        (5.0, 1.0, 0.5, 1.0),
        (10.0, 5.0, 1.0, 2.0),
        (20.0, 10.0, 2.0, 5.0),
        (50.0, 10.0, 5.0, 10.0),
        (100.0, 50.0, 10.0, 20.0),
        (200.0, 100.0, 20.0, 50.0),
        (500.0, 100.0, 50.0, 100.0),
        (1000.0, 500.0, 100.0, 200.0),
        (2000.0, 1000.0, 200.0, 500.0),
    ];
    let z = f64::from(zoom.max(0.05));
    let min_major_page = 58.0 / z;
    let &(major, medium, fine_minor, coarse_minor) = TABLE
        .iter()
        .find(|&&(maj, _, _, _)| maj >= min_major_page)
        .unwrap_or(&TABLE[TABLE.len() - 1]);
    let minor = if fine_minor * z >= 5.5 {
        fine_minor
    } else if coarse_minor * z >= 5.5 {
        coarse_minor
    } else {
        medium
    };
    let major_mod = (major / minor).round().max(1.0) as usize;
    let medium_mod = if (medium / minor - (medium / minor).round()).abs() < 1e-4 {
        (medium / minor).round().max(1.0) as usize
    } else {
        major_mod
    };
    (major, medium, minor, major_mod, medium_mod)
}

fn format_ruler_measure(value: f64) -> String {
    if value < 10.0 && (value - value.round()).abs() >= 0.05 {
        format!("{value:.1}")
    } else {
        format!("{:.0}", value.round())
    }
}

fn ruler_snap_preview(
    app: &PaperCraftApp,
    ui: &egui::Ui,
    resp: &egui::Response,
    xf: Affine2,
) -> Option<RulerSnapVisual> {
    if !app.view.ruler_active
        || app.session.is_read_only()
        || !matches!(app.session.active_tool, ToolKind::Pen(_))
    {
        return None;
    }
    if let Some(edge) = app.view.ruler_stroke_edge
        && let Some(live) = app.session.live_stroke.as_ref()
        && let (Some(first), Some(last)) = (live.raw_points.first(), live.raw_points.last())
    {
        let start_pt = first.point();
        let end_pt = last.point();
        let (start_along, _) = ruler_local_position(app, start_pt);
        let (end_along, _) = ruler_local_position(app, end_pt);
        return Some(RulerSnapVisual::Drawing {
            edge,
            start_along,
            end_along,
            distance: start_pt.distance(end_pt),
        });
    }
    let screen_pos = ui.input(|input| input.pointer.hover_pos())?;
    if !can_start_on_canvas(app, ui, resp, screen_pos) {
        return None;
    }
    let page_pos = xf.to_page(Point::new(f64::from(screen_pos.x), f64::from(screen_pos.y)));
    let edge = ruler_edge_for_point(app, page_pos)?;
    let (along, _) = ruler_local_position(app, page_pos);
    Some(RulerSnapVisual::Hover { edge, along })
}

fn paint_ruler_callout(
    p: &egui::Painter,
    anchor: Pos2,
    direction: Point,
    normal: Point,
    edge: f64,
    label: String,
    t: &Tokens,
) {
    let galley = p.layout_no_wrap(label, FontId::proportional(10.0), t.text);
    let direction_screen = Vec2::new(direction.x as f32, direction.y as f32);
    let normal_screen = Vec2::new(normal.x as f32, normal.y as f32);
    let label_center = anchor + direction_screen * 12.0 + normal_screen * (edge as f32 * 16.0);
    let mut label_rect = Rect::from_center_size(label_center, galley.size() + Vec2::splat(10.0));
    let clip = p.clip_rect();
    if clip.is_finite() && clip.width() > label_rect.width() + 8.0 {
        let dx = if label_rect.left() < clip.left() + 4.0 {
            clip.left() + 4.0 - label_rect.left()
        } else if label_rect.right() > clip.right() - 4.0 {
            clip.right() - 4.0 - label_rect.right()
        } else {
            0.0
        };
        let dy = if label_rect.top() < clip.top() + 4.0 {
            clip.top() + 4.0 - label_rect.top()
        } else if label_rect.bottom() > clip.bottom() - 4.0 {
            clip.bottom() - 4.0 - label_rect.bottom()
        } else {
            0.0
        };
        label_rect = label_rect.translate(Vec2::new(dx, dy));
    }
    p.rect_filled(label_rect, CornerRadius::same(5), t.panel_bg);
    p.rect_stroke(
        label_rect,
        CornerRadius::same(5),
        Stroke::new(1.0, t.accent),
        StrokeKind::Inside,
    );
    p.galley(label_rect.min + Vec2::splat(5.0), galley, t.text);
}

struct RulerPaintFrame {
    center: Point,
    direction: Point,
    normal: Point,
    half_length: f64,
    half_width: f64,
    xf: Affine2,
    zoom: f32,
    reading_dir: f64,
    display_angle_rad: f32,
}

impl RulerPaintFrame {
    fn corner_pos2(&self, along: f64, across: f64) -> Pos2 {
        let pt = self.xf.to_screen(Point::new(
            self.center.x + self.direction.x * along + self.normal.x * across,
            self.center.y + self.direction.y * along + self.normal.y * across,
        ));
        pos2(pt.x as f32, pt.y as f32)
    }

    fn paint_rotated(
        &self,
        p: &egui::Painter,
        target_center: Pos2,
        galley: std::sync::Arc<egui::Galley>,
        color: Color32,
    ) {
        let rot = egui::emath::Rot2::from_angle(self.display_angle_rad);
        let local_center = Vec2::new(galley.size().x * 0.5, galley.size().y * 0.5);
        let origin = target_center - rot * local_center;
        p.add(make_unrounded_text_shape(
            origin,
            galley,
            color,
            self.display_angle_rad,
            p.pixels_per_point(),
        ));
    }
}

fn paint_ruler_graduations(
    frame: &RulerPaintFrame,
    p: &egui::Painter,
    t: &Tokens,
    badge_half_w_px: f32,
) {
    let total_length = frame.half_length * 2.0;
    let zoom_f64 = f64::from(frame.zoom);
    let length_px = total_length as f32 * frame.zoom;
    let half_width_px = frame.half_width as f32 * frame.zoom;
    let depth_px = half_width_px * 2.0;

    let (_, _, minor_step, major_mod, medium_mod) = ruler_tick_intervals(frame.zoom);
    let tick_count = (total_length / minor_step).floor().clamp(0.0, 2048.0) as usize;
    let tick_color = t.text.gamma_multiply(0.76);
    let minor_tick_color = t.text.gamma_multiply(0.48);
    let label_color = t.text.gamma_multiply(0.86);
    let show_tick_numbers = depth_px >= 42.0 && length_px >= 120.0;
    let label_edge_sign = frame.reading_dir;

    for idx in 0..=tick_count {
        let dist = idx as f64 * minor_step;
        if dist > total_length + 1e-4 {
            break;
        }
        let along = (-frame.half_length + dist) * frame.reading_dir;
        let is_major = idx % major_mod == 0;
        let is_medium = !is_major && idx % medium_mod == 0;

        if dist > 1e-4 && dist < total_length - 1e-4 {
            let (primary_px, secondary_px, width, color) = if is_major {
                (9.0, 7.0, 1.2, tick_color)
            } else if is_medium {
                (6.0, 4.8, 0.95, tick_color)
            } else {
                (3.5, 2.8, 0.75, minor_tick_color)
            };
            let primary_len = (primary_px / zoom_f64).min(frame.half_width * 0.38);
            let secondary_len = (secondary_px / zoom_f64).min(frame.half_width * 0.32);
            let stroke = Stroke::new(width, color);

            p.line_segment(
                [
                    frame.corner_pos2(along, frame.half_width * label_edge_sign),
                    frame.corner_pos2(along, (frame.half_width - primary_len) * label_edge_sign),
                ],
                stroke,
            );
            p.line_segment(
                [
                    frame.corner_pos2(along, -frame.half_width * label_edge_sign),
                    frame.corner_pos2(along, -(frame.half_width - secondary_len) * label_edge_sign),
                ],
                stroke,
            );
        }

        if !is_major || !show_tick_numbers {
            continue;
        }
        let num_galley = p.layout_no_wrap(
            format_ruler_measure(dist),
            FontId::monospace(8.5),
            label_color,
        );
        let num_half_w = f64::from(num_galley.size().x) * 0.5;
        let rem_px = (total_length - dist) * zoom_f64;
        let adj_dist = if idx == 0 {
            (num_half_w + 5.0) / zoom_f64
        } else if rem_px < num_half_w + 5.0 || dist * zoom_f64 < num_half_w + 14.0 {
            continue;
        } else {
            dist
        };
        let adj_along = (-frame.half_length + adj_dist) * frame.reading_dir;
        if (adj_along * zoom_f64).abs() < f64::from(badge_half_w_px) + num_half_w + 8.0 {
            continue;
        }
        let label_across = (f64::from(half_width_px - 15.0) / zoom_f64) * label_edge_sign;
        frame.paint_rotated(
            p,
            frame.corner_pos2(adj_along, label_across),
            num_galley,
            label_color,
        );
    }
}

fn paint_ruler_snap_visual(
    frame: &RulerPaintFrame,
    p: &egui::Painter,
    t: &Tokens,
    snap: RulerSnapVisual,
) {
    let total_length = frame.half_length * 2.0;
    match snap {
        RulerSnapVisual::Hover { edge, along } => {
            let edge_start = frame.corner_pos2(-frame.half_length, frame.half_width * edge);
            let edge_end = frame.corner_pos2(frame.half_length, frame.half_width * edge);
            p.line_segment(
                [edge_start, edge_end],
                Stroke::new(9.0, t.accent.gamma_multiply(0.28)),
            );
            p.line_segment([edge_start, edge_end], Stroke::new(3.0, t.accent));
            let clamped_along = along.clamp(-frame.half_length, frame.half_length);
            let marker = frame.corner_pos2(clamped_along, frame.half_width * edge);
            p.circle_filled(marker, 6.0, t.accent);
            p.circle_stroke(marker, 6.0, Stroke::new(2.0, t.toolbar_bg));
            let mark_pt =
                (clamped_along * frame.reading_dir + frame.half_length).clamp(0.0, total_length);
            paint_ruler_callout(
                p,
                marker,
                frame.direction,
                frame.normal,
                edge,
                format!("STRAIGHT LINE · {} pt", format_ruler_measure(mark_pt)),
                t,
            );
        }
        RulerSnapVisual::Drawing {
            edge,
            start_along,
            end_along,
            distance,
        } => {
            let edge_start = frame.corner_pos2(-frame.half_length, frame.half_width * edge);
            let edge_end = frame.corner_pos2(frame.half_length, frame.half_width * edge);
            p.line_segment(
                [edge_start, edge_end],
                Stroke::new(8.0, t.accent.gamma_multiply(0.24)),
            );
            let seg_start = frame.corner_pos2(
                start_along.clamp(-frame.half_length, frame.half_length),
                frame.half_width * edge,
            );
            let seg_end = frame.corner_pos2(
                end_along.clamp(-frame.half_length, frame.half_length),
                frame.half_width * edge,
            );
            p.line_segment([seg_start, seg_end], Stroke::new(3.0, t.accent));
            p.circle_filled(seg_start, 4.5, t.accent);
            p.circle_filled(seg_end, 5.5, t.accent);
            p.circle_stroke(seg_end, 5.5, Stroke::new(2.0, t.toolbar_bg));
            paint_ruler_callout(
                p,
                seg_end,
                frame.direction,
                frame.normal,
                edge,
                format!("{} pt", format_ruler_measure(distance)),
                t,
            );
        }
    }
}

fn paint_ruler(
    app: &PaperCraftApp,
    p: &egui::Painter,
    xf: Affine2,
    t: &Tokens,
    snap_preview: Option<RulerSnapVisual>,
) {
    if !app.view.ruler_active || app.session.is_read_only() {
        return;
    }
    let (center, direction, normal, half_length, half_width) = ruler_geometry(app);
    let total_length = half_length * 2.0;
    let zoom = app.view.zoom.max(0.05);
    let length_px = total_length as f32 * zoom;
    let half_width_px = half_width as f32 * zoom;
    let depth_px = half_width_px * 2.0;

    let angle = if app.view.ruler_angle.is_finite() {
        app.view.ruler_angle
    } else {
        0.0
    };
    let flip_reading = direction.x < -1e-4 || (direction.x.abs() <= 1e-4 && direction.y < 0.0);
    let reading_dir = if flip_reading { -1.0 } else { 1.0 };
    let display_angle_rad = {
        let raw = if flip_reading {
            angle + std::f64::consts::PI
        } else {
            angle
        };
        ((raw + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU) - std::f64::consts::PI)
            as f32
    };
    let frame = RulerPaintFrame {
        center,
        direction,
        normal,
        half_length,
        half_width,
        xf,
        zoom,
        reading_dir,
        display_angle_rad,
    };

    let corners = [
        frame.corner_pos2(-half_length, -half_width),
        frame.corner_pos2(half_length, -half_width),
        frame.corner_pos2(half_length, half_width),
        frame.corner_pos2(-half_length, half_width),
    ];
    let base_fill = crate::motion::lerp_color(t.toolbar_bg, t.accent_soft, 0.45);
    let fill = Color32::from_rgba_unmultiplied(
        base_fill.r(),
        base_fill.g(),
        base_fill.b(),
        if t.is_dark { 210 } else { 215 },
    );
    p.add(Shape::convex_polygon(
        corners.to_vec(),
        fill,
        Stroke::new(1.5, t.accent),
    ));
    for idx in 0..4 {
        p.line_segment(
            [corners[idx], corners[(idx + 1) % 4]],
            Stroke::new(1.2, t.accent),
        );
    }

    let angle_degrees = (angle.to_degrees() + 180.0).rem_euclid(360.0) - 180.0;
    let angle_degrees = if angle_degrees.abs() < 0.5 {
        0.0
    } else {
        angle_degrees
    };
    let center_badge_info = (depth_px >= 18.0).then(|| {
        let label_size = (10.5_f32 * (zoom / 0.7).sqrt()).clamp(8.5, 13.0);
        let text = if length_px >= 165.0 {
            format!("{angle_degrees:+.0}° · {:.0} pt", total_length.round())
        } else {
            format!("{angle_degrees:+.0}°")
        };
        let galley = p.layout_no_wrap(text, FontId::monospace(label_size), t.text);
        let size = galley.size() + Vec2::new(10.0, 4.0);
        (galley, size, label_size)
    });
    let badge_half_w_px = center_badge_info
        .as_ref()
        .map_or(0.0, |(_, size, _)| size.x * 0.5);

    paint_ruler_graduations(&frame, p, t, badge_half_w_px);
    if let Some(snap) = snap_preview {
        paint_ruler_snap_visual(&frame, p, t, snap);
    }

    if let Some((angle_galley, badge_size, label_size)) = center_badge_info {
        let center_screen = xf.to_screen(center);
        let center_screen = pos2(center_screen.x as f32, center_screen.y as f32);
        let angle_badge = Rect::from_center_size(center_screen, badge_size);
        p.rect_filled(angle_badge, CornerRadius::same(4), t.panel_bg);
        p.rect_stroke(
            angle_badge,
            CornerRadius::same(4),
            Stroke::new(1.0, t.border),
            StrokeKind::Inside,
        );
        p.galley(angle_badge.min + Vec2::new(5.0, 2.0), angle_galley, t.text);
        if length_px >= 240.0 && depth_px >= 42.0 {
            let move_across = -(f64::from(half_width_px - 13.5) / f64::from(zoom)) * reading_dir;
            let move_galley = p.layout_no_wrap(
                "MOVE".to_string(),
                FontId::proportional(label_size.min(9.0)),
                t.text_muted,
            );
            frame.paint_rotated(
                p,
                frame.corner_pos2(half_length * 0.72 * reading_dir, move_across),
                move_galley,
                t.text_muted,
            );
        }
    }

    let handle_screen = xf.to_screen(ruler_rotation_handle(app));
    let handle = pos2(handle_screen.x as f32, handle_screen.y as f32);
    let edge_center = frame.corner_pos2(0.0, -half_width);
    p.line_segment(
        [edge_center, handle],
        Stroke::new(1.0, t.accent.gamma_multiply(0.8)),
    );
    p.circle_filled(handle, 8.0, t.accent);
    p.circle_stroke(handle, 8.0, Stroke::new(1.5, t.toolbar_bg));
    p.circle_filled(handle, 2.0, t.toolbar_bg);
    p.text(
        handle + Vec2::new(11.0, 0.0),
        egui::Align2::LEFT_CENTER,
        "ROTATE",
        FontId::proportional(9.5),
        t.text_muted,
    );
}

fn draw_locator_ticks(p: &egui::Painter, center: Pos2, r: f32, fg: Color32, halo: Color32) {
    let inner = r + 2.5;
    let outer = r + 6.0;
    let offsets = [
        (Vec2::new(inner, 0.0), Vec2::new(outer, 0.0)),
        (Vec2::new(-inner, 0.0), Vec2::new(-outer, 0.0)),
        (Vec2::new(0.0, inner), Vec2::new(0.0, outer)),
        (Vec2::new(0.0, -inner), Vec2::new(0.0, -outer)),
    ];
    for (a, b) in offsets {
        p.line_segment([center + a, center + b], Stroke::new(2.0, halo));
        p.line_segment([center + a, center + b], Stroke::new(1.0, fg));
    }
}

fn draw_pen_cursor(
    app: &PaperCraftApp,
    p: &egui::Painter,
    hover: Pos2,
    paper_bg: Color32,
    t: &Tokens,
) {
    let pen = app.session.active_pen();
    let cur_p = if has_active_live(app) {
        app.stylus.sample().map_or(1.0, |s| s.pressure)
    } else {
        1.0
    };
    let p_factor = if pen.pressure_enabled {
        pen.pressure_size_min + (1.0 - pen.pressure_size_min) * pen.pressure_curve.eval(cur_p)
    } else {
        1.0
    };
    let r = (pen.size * 0.5 * p_factor * app.view.zoom).clamp(2.0, 120.0);
    let (auto_contrast, eff_paper_color) = crate::effective_doc_ink_context(app);
    let resolved = eff_paper_color.resolve_ink_color(
        app.session.prefs.theme,
        auto_contrast,
        pen.color,
        matches!(pen.kind, papercraft_doc::PenKind::Highlighter),
    );
    let base = to_color32(resolved);
    let ring = Color32::from_rgba_unmultiplied(base.r(), base.g(), base.b(), base.a().max(210));
    let halo = contrast_halo(ring, paper_bg);

    p.circle_stroke(hover, r, Stroke::new(2.6, halo));
    p.circle_stroke(hover, r, Stroke::new(1.3, ring));
    if pen.kind == PenKind::Pencil {
        let off = (r + 3.0).clamp(5.0, 14.0);
        for [dx, dy] in [[-1.0_f32, -1.0], [1.0, -1.0], [-1.0, 1.0], [1.0, 1.0]] {
            p.circle_filled(hover + Vec2::new(dx * off * 0.7, dy * off * 0.7), 1.1, ring);
        }
    }
    if r < 6.5 {
        draw_locator_ticks(p, hover, r, ring, halo);
    }
    p.circle_filled(hover, 2.1, halo);
    p.circle_filled(hover, 1.35, t.accent);
}

fn draw_cursor_and_tether(
    app: &PaperCraftApp,
    ui: &egui::Ui,
    p: &egui::Painter,
    resp: &egui::Response,
    xf: Affine2,
    paper_bg: Color32,
    t: &Tokens,
) {
    if app.view.pan_dragging
        || app.view.finger_pan_engaged
        || app.view.ruler_drag_mode.is_some()
        || (app.session.is_read_only() && app.session.active_tool != ToolKind::LaserPointer)
        || (!app.view.text_editing
            && (ui.input(|i| i.key_down(egui::Key::Space)) || app.stylus.pan_held()))
    {
        return;
    }

    if let Some(live) = &app.session.live_stroke
        && let Some((brush_pt, pointer_pt)) = live.string_tether()
    {
        let sb = xf.to_screen(brush_pt);
        let sp = xf.to_screen(pointer_pt);
        let a = pos2(sb.x as f32, sb.y as f32);
        let b = pos2(sp.x as f32, sp.y as f32);
        p.line_segment([a, b], Stroke::new(1.2, t.accent.gamma_multiply(0.7)));
        p.circle_stroke(b, 4.0, Stroke::new(1.2, t.accent));
    }

    let hover = resp
        .hover_pos()
        .filter(|pos| resp.rect.contains(*pos))
        .or_else(|| {
            has_active_live(app)
                .then(|| live_pointer_screen_pos(app, xf))
                .flatten()
                .filter(|pos| resp.rect.contains(*pos))
        });

    let Some(hover) = hover else {
        return;
    };

    if app.view.text_insert_mode || app.view.text_editing {
        return;
    }

    if app.view.shape_insert_mode {
        p.text(
            hover + Vec2::new(7.0, 6.0),
            egui::Align2::LEFT_TOP,
            app.view.selected_shape_kind.label(),
            FontId::proportional(13.0),
            t.accent,
        );
        return;
    }

    match app.session.active_tool {
        ToolKind::Pen(_) => draw_pen_cursor(app, p, hover, paper_bg, t),
        ToolKind::Eraser => {
            let r = (app.session.eraser_size * 0.5 * app.view.zoom).clamp(3.0, 140.0);
            let ring = if app.session.eraser_highlighter_only {
                Color32::from_rgb(0xD9, 0x77, 0x06)
            } else {
                Color32::from_rgb(0xD9, 0x3E, 0x3E)
            };
            let halo = contrast_halo(ring, paper_bg);
            p.circle_filled(hover, r, t.field_bg.gamma_multiply(0.28));
            p.circle_stroke(hover, r, Stroke::new(2.8, halo));
            p.circle_stroke(hover, r, Stroke::new(1.45, ring));
            p.circle_filled(hover, 2.0, halo);
            p.circle_filled(hover, 1.25, ring);
        }
        ToolKind::LaserPointer => {
            let laser = to_color32(app.view.laser_color);
            p.circle_filled(hover, 8.0, laser.gamma_multiply(0.22));
            p.circle_filled(hover, 3.6, laser);
            p.circle_filled(hover, 1.6, Color32::WHITE);
        }
        ToolKind::Select => {}
    }
}

pub(crate) struct CachedPageImageTexture {
    payload: Arc<Vec<u8>>,
    is_svg: bool,
    color_rgba: Option<[u8; 4]>,
    tex_size: [u32; 2],
    region: [f32; 4],
    handle: egui::TextureHandle,
}

pub(crate) fn decode_png_color_image(png_bytes: &[u8]) -> Option<egui::ColorImage> {
    if png_bytes.is_empty() {
        return None;
    }
    let decoded = image::load_from_memory(png_bytes).ok()?;
    let rgba = decoded.to_rgba8();
    let w = usize::try_from(rgba.width()).ok()?;
    let h = usize::try_from(rgba.height()).ok()?;
    if w == 0 || h == 0 {
        return None;
    }
    Some(egui::ColorImage::from_rgba_unmultiplied(
        [w, h],
        rgba.as_raw(),
    ))
}

fn decode_svg_color_image(
    svg_bytes: &[u8],
    width: u32,
    height: u32,
    region: Option<[f32; 4]>,
) -> Option<egui::ColorImage> {
    if svg_bytes.is_empty() || width == 0 || height == 0 {
        return None;
    }
    let rgba =
        papercraft_engine::render_svg_to_rgba_premultiplied(svg_bytes, width, height, region)?;
    Some(egui::ColorImage::from_rgba_premultiplied(
        [width as usize, height as usize],
        &rgba,
    ))
}

fn fit_thumb_dimensions(w: f64, h: f64, max_side: u32) -> (u32, u32) {
    let safe_w = w.max(1.0);
    let safe_h = h.max(1.0);
    let cap = f64::from(max_side.max(16));
    let scale = cap / safe_w.max(safe_h);
    let out_w = (safe_w * scale).round().clamp(1.0, cap) as u32;
    let out_h = (safe_h * scale).round().clamp(1.0, cap) as u32;
    (out_w, out_h)
}

/// Looks up or decodes and caches an `egui::TextureHandle` for `image` in `ctx` temp storage.
pub(crate) fn cached_page_image_texture(
    ctx: &egui::Context,
    cache_salt: &str,
    image: &PageImage,
) -> Option<egui::TextureHandle> {
    let clean = image.sanitized();
    if !clean.has_payload() {
        return None;
    }
    let is_svg = clean.is_svg();
    let payload_arc = if is_svg {
        &image.svg_bytes
    } else {
        &image.png_bytes
    };
    let cache_id = egui::Id::unique((cache_salt, is_svg));
    let key = (Arc::as_ptr(payload_arc) as usize, payload_arc.len());
    if let Some(existing) = ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<std::collections::HashMap<(usize, usize), egui::TextureHandle>>(
            cache_id,
        )
        .get(&key)
        .cloned()
    }) {
        return Some(existing);
    }
    let color_image = if is_svg {
        let (tw, th) = fit_thumb_dimensions(clean.width, clean.height, 256);
        decode_svg_color_image(&clean.svg_bytes, tw, th, None)?
    } else {
        decode_png_color_image(&clean.png_bytes)?
    };
    let loaded = ctx.load_texture(
        format!("{cache_salt}_{}_{}", key.0, key.1),
        color_image,
        egui::TextureOptions::LINEAR,
    );
    ctx.data_mut(|d| {
        let cache = d.get_temp_mut_or_default::<std::collections::HashMap<(usize, usize), egui::TextureHandle>>(cache_id);
        if cache.len() > 256 {
            cache.clear();
        }
        cache.insert(key, loaded.clone());
    });
    Some(loaded)
}

pub(crate) fn paint_textured_image_quad(
    painter: &egui::Painter,
    texture_id: egui::TextureId,
    corners: [Pos2; 4],
) {
    paint_textured_image_quad_tinted(painter, texture_id, corners, Color32::WHITE);
}

pub(crate) fn paint_textured_image_quad_tinted(
    painter: &egui::Painter,
    texture_id: egui::TextureId,
    corners: [Pos2; 4],
    tint: Color32,
) {
    let mut mesh = Mesh::with_texture(texture_id);
    mesh.vertices = vec![
        egui::epaint::Vertex {
            pos: corners[0],
            uv: pos2(0.0, 0.0),
            color: tint,
        },
        egui::epaint::Vertex {
            pos: corners[1],
            uv: pos2(1.0, 0.0),
            color: tint,
        },
        egui::epaint::Vertex {
            pos: corners[2],
            uv: pos2(1.0, 1.0),
            color: tint,
        },
        egui::epaint::Vertex {
            pos: corners[3],
            uv: pos2(0.0, 1.0),
            color: tint,
        },
    ];
    mesh.indices = vec![0, 1, 2, 0, 2, 3];
    painter.add(Shape::mesh(mesh));
}

struct SvgRenderPlan {
    req_region: [f32; 4],
    render_region: [f32; 4],
    target_w: u32,
    target_h: u32,
    full_svg: bool,
}

fn compute_svg_render_plan(
    clean: &PageImage,
    clip_rect: Rect,
    xf: Affine2,
    zoom: f32,
    ppp: f32,
    max_tex_side: u32,
) -> Option<SvgRenderPlan> {
    let full_w = (clean.width * f64::from(zoom) * f64::from(ppp)).max(1.0);
    let full_h = (clean.height * f64::from(zoom) * f64::from(ppp)).max(1.0);
    let max_tex_f = f64::from(max_tex_side.max(64));
    if full_w.max(full_h) <= max_tex_f {
        let target_w = (full_w.ceil() as u32).clamp(16, max_tex_side);
        let target_h = (full_h.ceil() as u32).clamp(16, max_tex_side);
        return Some(SvgRenderPlan {
            req_region: [0.0, 0.0, 1.0, 1.0],
            render_region: [0.0, 0.0, 1.0, 1.0],
            target_w,
            target_h,
            full_svg: true,
        });
    }

    let expanded_clip = clip_rect.expand(16.0);
    let screen_pts = [
        expanded_clip.left_top(),
        expanded_clip.right_top(),
        expanded_clip.right_bottom(),
        expanded_clip.left_bottom(),
    ];
    let center = clean.center();
    let (sin, cos) = clean.angle_degrees.to_radians().sin_cos();
    let inv_w = 1.0 / clean.width.max(1.0);
    let inv_h = 1.0 / clean.height.max(1.0);
    let mut u_min = f64::INFINITY;
    let mut v_min = f64::INFINITY;
    let mut u_max = f64::NEG_INFINITY;
    let mut v_max = f64::NEG_INFINITY;
    for sp in screen_pts {
        let pp = xf.to_page(Point::new(f64::from(sp.x), f64::from(sp.y)));
        let dx = pp.x - center.x;
        let dy = pp.y - center.y;
        let lx = dx * cos + dy * sin;
        let ly = -dx * sin + dy * cos;
        let u = lx * inv_w + 0.5;
        let v = ly * inv_h + 0.5;
        u_min = u_min.min(u);
        v_min = v_min.min(v);
        u_max = u_max.max(u);
        v_max = v_max.max(v);
    }
    let ru0 = u_min.clamp(0.0, 1.0);
    let rv0 = v_min.clamp(0.0, 1.0);
    let ru1 = u_max.clamp(0.0, 1.0);
    let rv1 = v_max.clamp(0.0, 1.0);
    if ru1 - ru0 <= 1e-5 || rv1 - rv0 <= 1e-5 {
        return None;
    }

    let pad_u = (ru1 - ru0) * 0.25;
    let pad_v = (rv1 - rv0) * 0.25;
    let eu0 = (ru0 - pad_u).clamp(0.0, 1.0);
    let ev0 = (rv0 - pad_v).clamp(0.0, 1.0);
    let eu1 = (ru1 + pad_u).clamp(0.0, 1.0);
    let ev1 = (rv1 + pad_v).clamp(0.0, 1.0);
    let raw_sub_w = ((eu1 - eu0) * full_w).max(1.0);
    let raw_sub_h = ((ev1 - ev0) * full_h).max(1.0);
    let cap_scale = (max_tex_f / raw_sub_w.max(raw_sub_h)).min(1.0);
    let target_w = (raw_sub_w * cap_scale).ceil().clamp(16.0, max_tex_f) as u32;
    let target_h = (raw_sub_h * cap_scale).ceil().clamp(16.0, max_tex_f) as u32;

    Some(SvgRenderPlan {
        req_region: [ru0 as f32, rv0 as f32, ru1 as f32, rv1 as f32],
        render_region: [eu0 as f32, ev0 as f32, eu1 as f32, ev1 as f32],
        target_w,
        target_h,
        full_svg: false,
    })
}

fn svg_cached_entry_is_fresh(
    cached: &CachedPageImageTexture,
    image: &PageImage,
    color_rgba: Option<[u8; 4]>,
    plan: &SvgRenderPlan,
    dragging: bool,
) -> bool {
    if !cached.is_svg
        || !Arc::ptr_eq(&cached.payload, &image.svg_bytes)
        || cached.color_rgba != color_rgba
    {
        return false;
    }
    let eps = 1e-4_f32;
    let covers_region = cached.region[0] <= plan.req_region[0] + eps
        && cached.region[1] <= plan.req_region[1] + eps
        && cached.region[2] >= plan.req_region[2] - eps
        && cached.region[3] >= plan.req_region[3] - eps;
    if !covers_region {
        return false;
    }
    if plan.full_svg && cached.region == [0.0, 0.0, 1.0, 1.0] {
        let within_w = plan.target_w <= cached.tex_size[0].saturating_add(cached.tex_size[0] / 6);
        let within_h = plan.target_h <= cached.tex_size[1].saturating_add(cached.tex_size[1] / 6);
        let cached_aspect = cached.tex_size[0] as f32 / cached.tex_size[1].max(1) as f32;
        let target_aspect = plan.target_w as f32 / plan.target_h.max(1) as f32;
        let aspect_tol = if dragging { 0.25 } else { 0.06 };
        let aspect_ok = ((cached_aspect / target_aspect.max(1e-4)) - 1.0).abs() <= aspect_tol;
        return within_w && within_h && aspect_ok;
    }
    if !plan.full_svg {
        let c_du = f64::from((cached.region[2] - cached.region[0]).max(1e-5));
        let p_du = f64::from((plan.render_region[2] - plan.render_region[0]).max(1e-5));
        let c_density = f64::from(cached.tex_size[0]) / c_du;
        let p_density = f64::from(plan.target_w) / p_du;
        let ratio = c_density / p_density.max(1e-3);
        return (0.80..=1.60).contains(&ratio);
    }
    false
}

fn ensure_image_texture(
    app: &mut PaperCraftApp,
    ctx: &egui::Context,
    idx: usize,
    clip_rect: Rect,
    xf: Affine2,
) -> Option<[f32; 4]> {
    let image = app.session.doc.images.get(idx)?.clone();
    if image.is_svg() {
        let clean = image.sanitized();
        let math_eq = image.math_equation();
        let resolved_math_color = math_eq.map(|math| {
            let theme = app.session.prefs.theme;
            let (auto_contrast, paper) = crate::effective_doc_ink_context(app);
            paper
                .resolve_ink_color(theme, auto_contrast, math.color, false)
                .sanitized()
        });
        let color_key = resolved_math_color.map(|c| c.to_rgba8());
        let ppp = ctx.pixels_per_point().clamp(1.0, 4.0);
        let max_tex_side = u32::try_from(ctx.input(|i| i.max_texture_side))
            .unwrap_or(2048)
            .clamp(512, 2048);
        let plan =
            compute_svg_render_plan(&clean, clip_rect, xf, app.view.zoom, ppp, max_tex_side)?;
        let dragging = app.view.selection_drag.is_some();
        let is_fresh = app.image_textures.get(&idx).is_some_and(|cached| {
            svg_cached_entry_is_fresh(cached, &image, color_key, &plan, dragging)
        });
        if !is_fresh {
            let region_opt = (!plan.full_svg).then_some(plan.render_region);
            let recolored_svg;
            let svg_bytes: &[u8] = if let (Some(math), Some(resolved)) =
                (math_eq, resolved_math_color)
                && resolved.to_rgba8() != math.color.sanitized().to_rgba8()
                && let Ok(rendered) = papercraft_engine::render_math_equation_cached(
                    &math.latex,
                    resolved,
                    math.display_mode,
                ) {
                recolored_svg = rendered;
                &recolored_svg.svg_bytes
            } else {
                &clean.svg_bytes
            };
            let color_image =
                decode_svg_color_image(svg_bytes, plan.target_w, plan.target_h, region_opt)?;
            let handle = ctx.load_texture(
                format!("papercraft_page_svg_{idx}"),
                color_image,
                egui::TextureOptions::LINEAR,
            );
            app.image_textures.insert(
                idx,
                CachedPageImageTexture {
                    payload: Arc::clone(&image.svg_bytes),
                    is_svg: true,
                    color_rgba: color_key,
                    tex_size: [plan.target_w, plan.target_h],
                    region: plan.render_region,
                    handle,
                },
            );
        }
        return app.image_textures.get(&idx).map(|entry| entry.region);
    }

    let needs_reload = app
        .image_textures
        .get(&idx)
        .is_none_or(|cached| cached.is_svg || !Arc::ptr_eq(&cached.payload, &image.png_bytes));
    if needs_reload {
        let clean = image.sanitized();
        let color_image = decode_png_color_image(&clean.png_bytes)?;
        let tex_size = [
            u32::try_from(color_image.size[0]).unwrap_or(1),
            u32::try_from(color_image.size[1]).unwrap_or(1),
        ];
        let handle = ctx.load_texture(
            format!("papercraft_page_img_{idx}"),
            color_image,
            egui::TextureOptions::LINEAR,
        );
        app.image_textures.insert(
            idx,
            CachedPageImageTexture {
                payload: Arc::clone(&image.png_bytes),
                is_svg: false,
                color_rgba: None,
                tex_size,
                region: [0.0, 0.0, 1.0, 1.0],
                handle,
            },
        );
    }
    Some([0.0, 0.0, 1.0, 1.0])
}

fn image_region_page_corners(clean: &PageImage, region: [f32; 4]) -> [Point; 4] {
    if region == [0.0, 0.0, 1.0, 1.0] {
        return clean.corners();
    }
    let center = clean.center();
    let (sin, cos) = clean.angle_degrees.to_radians().sin_cos();
    let pt = |u: f32, v: f32| {
        let lx = (f64::from(u) - 0.5) * clean.width;
        let ly = (f64::from(v) - 0.5) * clean.height;
        Point::new(
            center.x + lx * cos - ly * sin,
            center.y + lx * sin + ly * cos,
        )
    };
    [
        pt(region[0], region[1]),
        pt(region[2], region[1]),
        pt(region[2], region[3]),
        pt(region[0], region[3]),
    ]
}

fn paint_committed_image_indices(
    app: &mut PaperCraftApp,
    ctx: &egui::Context,
    painter: &egui::Painter,
    xf: Affine2,
    indices: &[usize],
) {
    let img_count = app.session.doc.images.len();
    app.image_textures.retain(|idx, _| *idx < img_count);
    let clip_rect = painter.clip_rect();
    for &idx in indices {
        let Some(region) = ensure_image_texture(app, ctx, idx, clip_rect, xf) else {
            continue;
        };
        let Some(image) = app.session.doc.images.get(idx) else {
            continue;
        };
        let Some(cached) = app.image_textures.get(&idx) else {
            continue;
        };
        let clean = image.sanitized();
        let corners_page = image_region_page_corners(&clean, region);
        let to_pos = |pt: Point| {
            let s = xf.to_screen(pt);
            pos2(s.x as f32, s.y as f32)
        };
        let corners = [
            to_pos(corners_page[0]),
            to_pos(corners_page[1]),
            to_pos(corners_page[2]),
            to_pos(corners_page[3]),
        ];
        paint_textured_image_quad(painter, cached.handle.id(), corners);
    }
}

#[allow(dead_code)]
#[allow(clippy::too_many_arguments)]
fn paint_committed_page_scene(
    app: &mut PaperCraftApp,
    ctx: &egui::Context,
    p: &egui::Painter,
    avail_rect: Rect,
    xf: Affine2,
    t: &Tokens,
    modifiers: egui::Modifiers,
) {
    let (page_key, color_key) = sync_page_stroke_cache_context(app);
    let steps_key = (page_key.0, page_key.1, app.session.revision);
    if app.canvas_cache.paint_steps_key != Some(steps_key) {
        app.canvas_cache.paint_steps = Arc::new(app.session.doc.page_paint_steps());
        app.canvas_cache.paint_steps_key = Some(steps_key);
    }
    let steps = Arc::clone(&app.canvas_cache.paint_steps);
    let gpu_scene = if app.wgpu_enabled {
        crate::gpu_ink::prepare_gpu_stroke_scene(
            app, p, avail_rect, xf, page_key, color_key, &steps,
        )
    } else {
        prepare_cpu_stroke_scene(app, p, avail_rect, xf, page_key, color_key, &steps);
        None
    };

    prepare_committed_shapes_cache(app, p, xf);
    let text_ctx = prepare_committed_text_cache(app, p, t);
    let visible_clip = p.clip_rect().expand(48.0);
    if app.session.doc.images.is_empty() {
        app.image_textures.clear();
    }

    let emit_cpu_live_highlighter = |app: &PaperCraftApp| {
        if !app.wgpu_enabled
            && let Some(live) = &app.session.live_stroke
            && (live.pen.kind == PenKind::Highlighter
                || live
                    .recognized_shape
                    .as_ref()
                    .is_some_and(|s| s.is_highlighter))
        {
            let (_, auto_contrast, eff_paper_color) = color_key;
            let theme = app.session.prefs.theme;
            let feather = (0.9 / app.view.zoom.max(0.25)).clamp(0.3, 2.5);
            if let Some(shape) = &live.recognized_shape {
                let stroke_c = if shape.color.a > 0.0 {
                    eff_paper_color.resolve_ink_color(theme, auto_contrast, shape.color, true)
                } else {
                    papercraft_color::Color::TRANSPARENT
                };
                let fill_c = shape
                    .fill_color
                    .filter(|fc| fc.a > 0.0)
                    .map(|fc| eff_paper_color.resolve_ink_color(theme, auto_contrast, fc, true));
                let scalable = build_shape_scalable_mesh(shape, stroke_c, fill_c);
                if !scalable.indices.is_empty() {
                    let mesh = scalable_mesh_to_egui_mesh(&scalable, xf, feather);
                    if let Some(bounds) = mesh_screen_bounds(&mesh) {
                        let (hl_rect, _, hl_image) = build_committed_highlighter_image(
                            &[mesh],
                            bounds,
                            visible_clip,
                            p.pixels_per_point(),
                        );
                        if let (Some(rect), Some(image)) = (hl_rect, hl_image) {
                            let tex = p.ctx().load_texture(
                                "papercraft_live_hl_shape",
                                image,
                                egui::TextureOptions::LINEAR,
                            );
                            p.image(
                                tex.id(),
                                rect,
                                egui::Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                                Color32::WHITE,
                            );
                            // Keep handle alive in egui context memory so texture isn't freed before frame draw.
                            p.ctx().data_mut(|d| {
                                d.insert_temp(
                                    egui::Id::unique("papercraft_live_hl_shape_tex"),
                                    tex,
                                );
                            });
                        }
                    }
                }
            } else {
                let preview = live.preview_samples();
                let mut display_pen = live.pen.clone();
                display_pen.color =
                    eff_paper_color.resolve_ink_color(theme, auto_contrast, live.pen.color, true);
                paint_live_ribbon(p, &display_pen, &preview, xf, feather);
            }
        }
    };

    let mut emitted_band1 = false;
    let mut ink_run_cursor = 0_usize;

    for step in steps.iter() {
        match step {
            papercraft_doc::PagePaintStep::Images(indices) => {
                paint_committed_image_indices(app, ctx, p, xf, indices);
            }
            papercraft_doc::PagePaintStep::Highlighters(_)
            | papercraft_doc::PagePaintStep::HighlighterShape(_) => {
                if !emitted_band1 {
                    if let Some(scene) = &gpu_scene {
                        crate::gpu_ink::emit_gpu_scene_phase(
                            p,
                            scene,
                            crate::gpu_ink::GpuInkPhase::FrameSyncAndHighlighters,
                        );
                    } else {
                        emit_cpu_highlighters(p, &app.canvas_cache.committed);
                        emit_cpu_live_highlighter(app);
                    }
                    emitted_band1 = true;
                }
            }
            papercraft_doc::PagePaintStep::InkRun(_)
            | papercraft_doc::PagePaintStep::Shape(_)
            | papercraft_doc::PagePaintStep::Text(_) => {
                if !emitted_band1 {
                    if let Some(scene) = &gpu_scene {
                        crate::gpu_ink::emit_gpu_scene_phase(
                            p,
                            scene,
                            crate::gpu_ink::GpuInkPhase::FrameSyncAndHighlighters,
                        );
                    } else {
                        emit_cpu_highlighters(p, &app.canvas_cache.committed);
                        emit_cpu_live_highlighter(app);
                    }
                    emitted_band1 = true;
                }
                match step {
                    papercraft_doc::PagePaintStep::InkRun(_) => {
                        if let Some(scene) = &gpu_scene {
                            if scene.single_ink_run {
                                crate::gpu_ink::emit_gpu_scene_phase(
                                    p,
                                    scene,
                                    crate::gpu_ink::GpuInkPhase::BakedInk,
                                );
                            } else if let Some(range) = scene.ink_run_ranges.get(ink_run_cursor) {
                                crate::gpu_ink::emit_gpu_scene_phase(
                                    p,
                                    scene,
                                    crate::gpu_ink::GpuInkPhase::InkRunChunks {
                                        start: range.start,
                                        end: range.end,
                                    },
                                );
                            }
                        } else {
                            emit_cpu_ink_run(p, &app.canvas_cache.committed, ink_run_cursor);
                        }
                        ink_run_cursor += 1;
                    }
                    papercraft_doc::PagePaintStep::Shape(idx) => {
                        emit_committed_shape_index(p, &app.canvas_cache.shapes, *idx);
                    }
                    papercraft_doc::PagePaintStep::Text(idx) => {
                        if let Some(ref tctx) = text_ctx {
                            emit_committed_text_index(app, p, visible_clip, xf, tctx, *idx);
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    if !emitted_band1 {
        if let Some(scene) = &gpu_scene {
            crate::gpu_ink::emit_gpu_scene_phase(
                p,
                scene,
                crate::gpu_ink::GpuInkPhase::FrameSyncAndHighlighters,
            );
        } else {
            emit_cpu_highlighters(p, &app.canvas_cache.committed);
            emit_cpu_live_highlighter(app);
        }
    }
    if let Some(scene) = &gpu_scene
        && scene.has_overlay_ink
    {
        crate::gpu_ink::emit_gpu_scene_phase(p, scene, crate::gpu_ink::GpuInkPhase::InkOverlay);
    }
    paint_shape_preview(app, p, xf, modifiers);
}

#[allow(dead_code)]
fn paint_committed_images(
    app: &mut PaperCraftApp,
    ctx: &egui::Context,
    painter: &egui::Painter,
    _page_rect: Rect,
    xf: Affine2,
) {
    if app.session.doc.images.is_empty() {
        app.image_textures.clear();
        return;
    }
    let mut order: Vec<usize> = (0..app.session.doc.images.len()).collect();
    order.sort_by_key(|&idx| {
        papercraft_doc::element_layer_rank(
            papercraft_doc::LayerElementKind::Image,
            app.session.doc.images[idx].z_order,
            idx,
        )
    });
    paint_committed_image_indices(app, ctx, painter, xf, &order);
}

fn smooth_laser_run(
    run: &[crate::LaserPoint],
    xf: Affine2,
    now_s: f64,
    lifetime_s: f64,
) -> Vec<StrokeSample> {
    let mut raw = Vec::with_capacity(run.len());
    for pt in run {
        if !pt.x.is_finite() || !pt.y.is_finite() || !pt.time_s.is_finite() {
            continue;
        }
        let sp = xf.to_screen(Point::new(pt.x, pt.y));
        if !sp.x.is_finite() || !sp.y.is_finite() {
            continue;
        }
        let age = ((now_s - pt.time_s) / lifetime_s).clamp(0.0, 1.0) as f32;
        let fade = (1.0 - age) * (1.0 - age);
        raw.push(StrokeSample::from_xy_pressure(sp.x, sp.y, fade));
    }
    if raw.len() < 2 {
        return raw;
    }

    let faired = apply_streamline(&raw, 0.40);
    let mut thinned: Vec<StrokeSample> = Vec::with_capacity(faired.len());
    for (idx, &s) in faired.iter().enumerate() {
        let is_last = idx + 1 == faired.len();
        if is_last {
            if thinned.len() > 1
                && let Some(prev) = thinned.last_mut()
                && prev.point().distance(s.point()) < 2.0
            {
                *prev = s;
            } else {
                thinned.push(s);
            }
        } else if thinned
            .last()
            .is_none_or(|prev: &StrokeSample| prev.point().distance(s.point()) >= 4.5)
        {
            thinned.push(s);
        }
    }
    if thinned.len() < 2 {
        return thinned;
    }
    resample_centripetal_catmull_rom(&thinned, 0.5, 3.8)
}

#[allow(clippy::too_many_arguments)]
fn append_laser_layer(
    p: &egui::Painter,
    mesh: &mut Mesh,
    pen: &PenSettings,
    samples: &[StrokeSample],
    color: papercraft_color::Color,
    zoom_scale: f32,
    base_radius: f32,
    base_alpha: f32,
    feather: f32,
) {
    let nodes: Vec<SpineNode> = samples
        .iter()
        .map(|s| {
            let fade = s.pressure.clamp(0.0, 1.0);
            let glow_scale = zoom_scale * (0.4 + 0.6 * fade);
            SpineNode {
                point: s.point(),
                radius: (base_radius * glow_scale).max(0.25),
                alpha: (base_alpha * fade).clamp(0.0, 1.0),
                color,
                angle_rad: 0.0,
                roundness: 1.0,
                direction_rad: 0.0,
                arc_length: 0.0,
            }
        })
        .collect();
    let ribbon = build_stroke_ribbon(pen, &nodes, feather);
    if ribbon.indices.is_empty() {
        return;
    }
    if !mesh.vertices.is_empty()
        && mesh.vertices.len().saturating_add(ribbon.vertices.len()) > MAX_BATCH_VERTICES
    {
        p.add(Shape::mesh(std::mem::take(mesh)));
    }
    append_ribbon_transformed(mesh, &ribbon, Affine2::IDENTITY, false);
}

fn paint_laser_pointer(
    app: &mut PaperCraftApp,
    ctx: &egui::Context,
    p: &egui::Painter,
    xf: Affine2,
) {
    let now_s = ctx.input(|i| i.time);
    const TRAIL_LIFETIME_S: f64 = 2.2;
    app.view.laser_points.retain(|pt| {
        pt.x.is_finite()
            && pt.y.is_finite()
            && pt.time_s.is_finite()
            && (now_s - pt.time_s) <= TRAIL_LIFETIME_S
    });
    if app.view.laser_points.is_empty() {
        return;
    }
    ctx.request_repaint();

    let laser = to_color32(app.view.laser_color);
    let pts = &app.view.laser_points;
    let to_screen = |pt: &crate::LaserPoint| {
        let s = xf.to_screen(Point::new(pt.x, pt.y));
        pos2(s.x as f32, s.y as f32)
    };

    if app.view.laser_trail_mode && pts.len() >= 2 {
        let zoom = if app.view.zoom.is_finite() {
            app.view.zoom.clamp(0.4, 3.0)
        } else {
            1.0
        };
        let zoom_scale = zoom * 0.75 + 0.25;
        let ribbon_pen = PenSettings::ball_pen();
        let laser_doc = app.view.laser_color.sanitized();

        let mut runs: Vec<Vec<StrokeSample>> = Vec::new();
        let mut start = 0usize;
        for (idx, pt) in pts.iter().enumerate().skip(1) {
            if pt.stroke_break {
                let smoothed = smooth_laser_run(&pts[start..idx], xf, now_s, TRAIL_LIFETIME_S);
                if smoothed.len() >= 2 && smoothed.iter().any(|s| s.pressure > 0.01) {
                    runs.push(smoothed);
                }
                start = idx;
            }
        }
        let tail = smooth_laser_run(&pts[start..], xf, now_s, TRAIL_LIFETIME_S);
        if tail.len() >= 2 && tail.iter().any(|s| s.pressure > 0.01) {
            runs.push(tail);
        }

        if !runs.is_empty() {
            let mut mesh = Mesh::default();
            // Render outer halo, mid glow, and crisp core as continuous round-joined ribbons
            // across all runs so the trail fades smoothly without per-segment joints or dashes.
            let layers = [
                (4.2_f32, 0.16_f32, 3.2 * zoom_scale),
                (2.4_f32, 0.38_f32, 1.8 * zoom_scale),
                (1.3_f32, 0.95_f32, 0.9_f32),
            ];
            for (base_radius, base_alpha, feather) in layers {
                for run_samples in &runs {
                    append_laser_layer(
                        p,
                        &mut mesh,
                        &ribbon_pen,
                        run_samples,
                        laser_doc,
                        zoom_scale,
                        base_radius,
                        base_alpha,
                        feather,
                    );
                }
            }
            if !mesh.indices.is_empty() {
                p.add(Shape::mesh(mesh));
            }
        }
    }

    if let Some(tip) = pts.last() {
        let age = ((now_s - tip.time_s) / TRAIL_LIFETIME_S).clamp(0.0, 1.0) as f32;
        let fade = (1.0 - age) * (1.0 - age);
        let c = to_screen(tip);
        if c.x.is_finite() && c.y.is_finite() {
            p.circle_filled(c, 12.0, laser.gamma_multiply(0.22 * fade));
            p.circle_filled(c, 5.2, laser.gamma_multiply(0.85 * fade));
            p.circle_filled(c, 2.2, Color32::WHITE.gamma_multiply(0.92 * fade));
        }
    }
}

fn paint_scribble_erase_ghosts(
    app: &mut PaperCraftApp,
    ctx: &egui::Context,
    p: &egui::Painter,
    xf: Affine2,
) {
    let now_s = ctx.input(|i| i.time);
    let current_page_key = (
        app.session.active_notebook,
        app.session.doc.active_page_index(),
    );
    const GHOST_LIFETIME_S: f64 = 0.15;

    app.view.scribble_erase_ghosts.retain_mut(|ghost| {
        if ghost.page_key != current_page_key {
            return false;
        }
        let started = *ghost.started_s.get_or_insert(now_s);
        if !now_s.is_finite() || !started.is_finite() {
            return false;
        }
        let elapsed = (now_s - started).max(0.0);
        elapsed < GHOST_LIFETIME_S
    });

    if app.view.scribble_erase_ghosts.is_empty() {
        return;
    }

    ctx.request_repaint();
    for ghost in &app.view.scribble_erase_ghosts {
        let started = ghost.started_s.unwrap_or(now_s);
        let elapsed = (now_s - started).clamp(0.0, GHOST_LIFETIME_S);
        let fade = (1.0 - (elapsed / GHOST_LIFETIME_S) as f32).powi(2);
        let ghost_color = to_color32(ghost.color).gamma_multiply(0.55 * fade);
        for (pts, width) in &ghost.polylines {
            let screen_pts: Vec<Pos2> = pts
                .iter()
                .map(|pt| {
                    let sp = xf.to_screen(*pt);
                    pos2(sp.x as f32, sp.y as f32)
                })
                .filter(|sp| sp.x.is_finite() && sp.y.is_finite())
                .collect();
            if screen_pts.len() >= 2 {
                let stroke_w = (*width * app.view.zoom).clamp(1.2, 32.0);
                p.add(Shape::line(screen_pts, Stroke::new(stroke_w, ghost_color)));
            }
        }
    }
}

pub fn show(app: &mut PaperCraftApp, ui: &mut egui::Ui) {
    app.install_rich_fonts_if_needed(ui.ctx());
    let t = Tokens::for_prefs(&app.session.prefs);
    egui::CentralPanel::default()
        .frame(egui::Frame::NONE.fill(t.canvas_bg))
        .show(ui, |ui| {
            let avail = ui.available_rect_before_wrap();
            let dt = ui.ctx().input(|i| i.stable_dt);
            let prev_zoom = app.view.zoom;
            let prev_pan = app.view.pan;
            advance_canvas_camera(app, ui, avail, dt);
            app.view.last_canvas_rect = Some(avail);

            let page_key = (
                app.session.active_notebook,
                app.session.doc.active_page_index(),
            );
            if app.view.motion.page_fade.advance(page_key, dt) {
                ui.ctx().request_repaint();
            }

            let resp = ui.allocate_rect(avail, Sense::click_and_drag());
            let input_active =
                app.view.active_modal.is_none() && !app.view.motion.screen.is_exiting();
            if input_active {
                let tap_frame = process_canvas_tap_gesture_frame(app, ui, &resp);
                if tap_frame.suppress_single_finger_canvas_input {
                    cancel_or_finish_single_finger_before_multitouch(app, ui, &tap_frame);
                }
                handle_pan_and_zoom(
                    app,
                    ui,
                    &resp,
                    tap_frame.suppress_single_finger_canvas_input,
                    tap_frame.suppress_camera_for_constraint,
                );
                sync_ruler_dimensions_for_live_canvas(app, avail);
                handle_drawing_input(
                    app,
                    ui,
                    &resp,
                    tap_frame.suppress_single_finger_canvas_input,
                );
                if let Some(action) = tap_frame.action
                    && !app.session.is_read_only()
                    && !app.view.text_editing
                    && !app.view.text_link_editor_open
                    && app.view.active_modal.is_none()
                {
                    let redo = matches!(action, CanvasTapAction::Redo);
                    if app.execute_history_step(redo) {
                        ui.ctx().request_repaint();
                    }
                }
            } else {
                app.view.tap_gesture.reset_all();
                app.view.multi_touch_camera = MultiTouchCameraState::default();
                app.view.constraint_arm_touch_seq = None;
                app.view.touch_constraint_active = false;
                sync_ruler_dimensions_for_live_canvas(app, avail);
                clear_finger_pan(app);
                if has_active_live(app) {
                    finish_active_stroke(app);
                }
            }
            if app.view.selection_drag.is_none() && app.view.shape_drag_start.is_none() {
                app.view.active_snap_guides.clear();
                app.view.shape_snap_targets = None;
            }
            if app.view.pan_dragging
                || app.view.motion.camera_glide.is_some()
                || (app.view.zoom - prev_zoom).abs() > 1e-6
                || (app.view.pan[0] - prev_pan[0]).abs() > 0.25
                || (app.view.pan[1] - prev_pan[1]).abs() > 0.25
            {
                crate::pdf_view::note_canvas_camera_motion(ui.ctx());
            }

            let xf = page_affine(app);
            let p = ui.painter_at(avail);

            let top_left = xf.to_screen(Point::ZERO);
            let bot_right = xf.to_screen(Point::new(
                f64::from(app.session.doc.width),
                f64::from(app.session.doc.height),
            ));
            let page_rect = Rect::from_min_max(
                pos2(top_left.x as f32, top_left.y as f32),
                pos2(bot_right.x as f32, bot_right.y as f32),
            );

            let theme = app.session.prefs.theme;
            let (auto_contrast, eff_paper_color) = crate::effective_doc_ink_context(app);
            let paper_colors = eff_paper_color.resolved_colors(theme, auto_contrast);
            if app.session.doc.pdf_backdrop.is_some()
                || app.session.doc.custom_image_backdrop.is_some()
            {
                let base_bg = if app.session.doc.pdf_backdrop.is_some() {
                    Color32::WHITE
                } else {
                    to_color32(paper_colors.background)
                };
                paint_page_sheet_base(&p, page_rect, base_bg);
                let tier_dim = crate::pdf_view::canvas_pdf_tier_dim(ui.ctx(), page_rect);
                crate::pdf_view::paint_doc_pdf_backdrop_if_present(
                    ui.ctx(),
                    &p,
                    page_rect,
                    &app.session.doc,
                    tier_dim,
                );
            } else {
                draw_paper_template(app, &p, paper_colors, page_rect, xf);
            }
            paint_committed_page_scene(app, ui.ctx(), &p, avail, xf, &t, ui.input(|i| i.modifiers));
            let snap_preview = ruler_snap_preview(app, ui, &resp, xf);
            paint_ruler(app, &p, xf, &t, snap_preview);

            let page_veil = app.view.motion.page_fade.veil_alpha();
            if page_veil > 0.001 {
                let paper_tint = to_color32(paper_colors.background);
                p.add(Shape::Rect(
                    egui::epaint::RectShape::filled(
                        page_rect,
                        CornerRadius::same(2),
                        paper_tint.gamma_multiply(page_veil),
                    )
                    .with_round_to_pixels(false),
                ));
            }

            if let Some(live) = &app.session.live_stroke {
                if let Some(shape) = &live.recognized_shape {
                    if !shape.is_highlighter && live.pen.kind != PenKind::Highlighter {
                        let display_c = eff_paper_color.resolve_ink_color(
                            theme,
                            auto_contrast,
                            shape.color,
                            false,
                        );
                        let display_fill = shape.fill_color.map(|fc| {
                            to_color32(eff_paper_color.resolve_ink_color(
                                theme,
                                auto_contrast,
                                fc,
                                false,
                            ))
                        });
                        paint_shape_outline(
                            &p,
                            shape,
                            xf,
                            app.view.zoom,
                            to_color32(display_c),
                            display_fill,
                        );
                    }
                    let top_mid = xf.to_screen(Point::new(
                        (shape.x1 + shape.x2) * 0.5,
                        shape.y1.min(shape.y2),
                    ));
                    let snap_label = if shape.kind == ShapeKind::Polygon && shape.open {
                        "Open Polygon"
                    } else {
                        shape.kind.label()
                    };
                    p.text(
                        pos2(top_mid.x as f32, (top_mid.y as f32) - 10.0),
                        egui::Align2::CENTER_BOTTOM,
                        format!("Snapped: {snap_label}"),
                        FontId::proportional(11.5),
                        t.accent,
                    );
                } else if live.pen.kind != PenKind::Highlighter {
                    update_live_ribbon_cache(
                        &mut app.canvas_cache.live_ribbon,
                        live,
                        xf,
                        app.view.zoom,
                        app.view.pan,
                        (theme, auto_contrast, eff_paper_color),
                    );
                    if let Some(cached) = &app.canvas_cache.live_ribbon {
                        paint_cached_live_ribbon(&p, cached);
                    }
                } else {
                    app.canvas_cache.live_ribbon = None;
                }
            } else {
                app.canvas_cache.live_ribbon = None;
            }
            paint_laser_pointer(app, ui.ctx(), &p, xf);
            paint_scribble_erase_ghosts(app, ui.ctx(), &p, xf);

            if input_active {
                update_canvas_cursor_icon(app, ui, &resp);
                let paper_bg = to_color32(paper_colors.background);
                draw_cursor_and_tether(app, ui, &p, &resp, xf, paper_bg, &t);
            }
            render_selected_object_outline(app, &p, xf, &t);
            crate::snap::paint_snap_guides(&p, &app.view.active_snap_guides, page_rect, xf, &t);
            render_inline_text_editor(app, ui, &p, xf, avail, &t);
            render_canvas_error_banners(app, ui.ctx(), avail, &t);
        });
}

fn render_canvas_error_banners(
    app: &mut PaperCraftApp,
    ctx: &egui::Context,
    avail: Rect,
    t: &Tokens,
) {
    let mut banner_avail = avail;
    if let Some(tray) = app.view.last_tray_rect
        && tray.is_positive()
        && tray.intersects(banner_avail)
        && tray.center().y <= banner_avail.center().y
    {
        banner_avail.min.y = banner_avail.min.y.max(tray.bottom() + 4.0);
    }
    if let Some(message) = app.view.image_insert_error.as_deref()
        && crate::pdf_view::render_floating_error_banner(
            ctx,
            banner_avail,
            "canvas_image_insert_error",
            message,
            t,
        )
    {
        app.view.image_insert_error = None;
    }
    if let Some(message) = app.view.pdf_import_error.as_deref()
        && crate::pdf_view::render_floating_error_banner(
            ctx,
            banner_avail,
            "canvas_pdf_import_error",
            message,
            t,
        )
    {
        app.view.pdf_import_error = None;
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::AppScreen;

    fn run_editor_frame(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        time: f64,
        events: Vec<egui::Event>,
    ) {
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1280.0, 800.0))),
            time: Some(time),
            predicted_dt: 0.016,
            events,
            ..Default::default()
        };
        let out = ctx.run_ui(raw, |ui| app.show_ui(ui));
        out.drop_without_applying_deltas();
    }

    fn setup_editor_app(ctx: &egui::Context) -> PaperCraftApp {
        let mut app = PaperCraftApp::default();
        app.view.screen = AppScreen::Editor;
        app.view.motion.screen = crate::motion::ScreenTransition::new(AppScreen::Editor);
        app.view.pages_sidebar_open = false;
        app.view.inspector_open = false;
        run_editor_frame(ctx, &mut app, 0.0, Vec::new());
        app
    }

    #[test]
    fn same_frame_release_then_press_commits_previous_stroke_and_keeps_new_stroke_live() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);

        run_editor_frame(
            &ctx,
            &mut app,
            0.016,
            vec![
                egui::Event::PointerButton {
                    pos: pos2(400.0, 300.0),
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerMoved(pos2(440.0, 310.0)),
            ],
        );
        assert!(app.session.live_stroke.is_some());

        // Fast lift and immediate re-touch in the same frame must commit Stroke 1 and keep Stroke 2 live.
        run_editor_frame(
            &ctx,
            &mut app,
            0.032,
            vec![
                egui::Event::PointerMoved(pos2(460.0, 315.0)),
                egui::Event::PointerButton {
                    pos: pos2(460.0, 315.0),
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerMoved(pos2(500.0, 340.0)),
                egui::Event::PointerButton {
                    pos: pos2(520.0, 350.0),
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerMoved(pos2(550.0, 360.0)),
            ],
        );
        assert_eq!(app.session.doc.strokes.len(), 1);
        assert!(app.session.live_stroke.is_some());
        assert_eq!(
            app.session.live_stroke.as_ref().unwrap().raw_points.len(),
            2
        );

        // Next frame continues Stroke 2 cleanly.
        run_editor_frame(
            &ctx,
            &mut app,
            0.048,
            vec![
                egui::Event::PointerMoved(pos2(590.0, 380.0)),
                egui::Event::PointerButton {
                    pos: pos2(590.0, 380.0),
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        assert_eq!(app.session.doc.strokes.len(), 2);
        assert!(app.session.live_stroke.is_none());
    }

    #[test]
    fn single_frame_press_move_release_preserves_intermediate_points_and_excludes_hover() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        let xf = page_affine(&app);
        let expected_start = xf.to_page(Point::new(500.0, 300.0));

        run_editor_frame(
            &ctx,
            &mut app,
            0.016,
            vec![
                egui::Event::PointerMoved(pos2(200.0, 200.0)),
                egui::Event::PointerButton {
                    pos: pos2(500.0, 300.0),
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerMoved(pos2(540.0, 320.0)),
                egui::Event::PointerMoved(pos2(580.0, 340.0)),
                egui::Event::PointerButton {
                    pos: pos2(580.0, 340.0),
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        assert_eq!(app.session.doc.strokes.len(), 1);
        let stroke = &app.session.doc.strokes[0];
        assert_eq!(stroke.raw_points.len(), 3);
        assert!(stroke.raw_points[0].point().distance(expected_start) < 1e-4);
    }

    #[test]
    fn stylus_touch_with_pressure_draws_even_when_palm_holds_pointer_and_cancels() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        app.session.prefs.stylus_only_drawing = true;
        let palm_id = egui::TouchId(1);
        let pen_id = egui::TouchId(2);
        let dev = egui::TouchDeviceId(1);

        // Palm holds pointer button; stylus Touch starts without any paired PointerButton.
        run_editor_frame(
            &ctx,
            &mut app,
            0.016,
            vec![
                egui::Event::Touch {
                    device_id: dev,
                    id: palm_id,
                    phase: egui::TouchPhase::Start,
                    pos: pos2(300.0, 500.0),
                    force: None,
                },
                egui::Event::PointerButton {
                    pos: pos2(300.0, 500.0),
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::Touch {
                    device_id: dev,
                    id: pen_id,
                    phase: egui::TouchPhase::Start,
                    pos: pos2(500.0, 300.0),
                    force: Some(0.45),
                },
                egui::Event::Touch {
                    device_id: dev,
                    id: pen_id,
                    phase: egui::TouchPhase::Move,
                    pos: pos2(550.0, 320.0),
                    force: Some(0.6),
                },
                // Palm lifting emits PointerButton(Primary, false) — must not interrupt active stylus!
                egui::Event::Touch {
                    device_id: dev,
                    id: palm_id,
                    phase: egui::TouchPhase::End,
                    pos: pos2(300.0, 500.0),
                    force: None,
                },
                egui::Event::PointerButton {
                    pos: pos2(300.0, 500.0),
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        assert!(app.session.live_stroke.is_some());

        // Stylus Move then Cancel must commit smoothly with stylus pressure preserved.
        run_editor_frame(
            &ctx,
            &mut app,
            0.032,
            vec![
                egui::Event::Touch {
                    device_id: dev,
                    id: pen_id,
                    phase: egui::TouchPhase::Move,
                    pos: pos2(600.0, 340.0),
                    force: Some(0.8),
                },
                egui::Event::Touch {
                    device_id: dev,
                    id: pen_id,
                    phase: egui::TouchPhase::Cancel,
                    pos: pos2(600.0, 340.0),
                    force: None,
                },
                egui::Event::PointerGone,
            ],
        );
        assert!(app.session.live_stroke.is_none());
        let last_stroke = app.session.doc.strokes.last().unwrap();
        assert_eq!(last_stroke.raw_points.len(), 3);
        assert!((last_stroke.raw_points[0].pressure - 0.45).abs() < 1e-3);
        assert!((last_stroke.raw_points[2].pressure - 0.8).abs() < 1e-3);
    }

    fn collect_circles(shape: &egui::Shape, out: &mut Vec<egui::epaint::CircleShape>) {
        match shape {
            egui::Shape::Circle(c) => out.push(*c),
            egui::Shape::Vec(shapes) => {
                for s in shapes {
                    collect_circles(s, out);
                }
            }
            _ => {}
        }
    }

    fn run_editor_frame_with_hooks(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        time: f64,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        let mut raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1280.0, 800.0))),
            time: Some(time),
            predicted_dt: 0.016,
            events,
            ..Default::default()
        };
        <PaperCraftApp as eframe::App>::raw_input_hook(app, ctx, &mut raw);
        ctx.run_ui(raw, |ui| app.show_ui(ui))
    }

    #[test]
    fn hover_cursor_stays_glued_to_pen_after_contact_ends_without_palm_or_mouse_jumps() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

        let ctx = egui::Context::default();
        let os_pen = Arc::new(AtomicU64::new(9));
        let os_pen_hook = Arc::clone(&os_pen);
        let pen_proximity = Arc::new(AtomicBool::new(true));
        let pen_proximity_hook = Arc::clone(&pen_proximity);

        let mut app = setup_editor_app(&ctx);
        app.hooks.pen_pointer_id = Some(Box::new(move || {
            let v = os_pen_hook.load(Ordering::Relaxed);
            (v != u64::MAX).then_some(v)
        }));
        app.hooks.pen_in_proximity =
            Some(Box::new(move || pen_proximity_hook.load(Ordering::Relaxed)));

        let dev = egui::TouchDeviceId(1);
        let pen_id = egui::TouchId(9);
        let palm_id = egui::TouchId(1);

        // Nominal hovering cursor radius (cur_p = 1.0).
        let pen_cfg = app.session.active_pen();
        let nominal_r = (pen_cfg.size * 0.5 * app.view.zoom).clamp(2.0, 120.0);

        // 1. Stylus draws a stroke with low pressure at lift transition.
        let out_draw = run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.016,
            vec![
                egui::Event::Touch {
                    device_id: dev,
                    id: pen_id,
                    phase: egui::TouchPhase::Start,
                    pos: pos2(500.0, 300.0),
                    force: Some(0.45),
                },
                egui::Event::PointerMoved(pos2(500.0, 300.0)),
                egui::Event::PointerButton {
                    pos: pos2(500.0, 300.0),
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::Touch {
                    device_id: dev,
                    id: pen_id,
                    phase: egui::TouchPhase::Move,
                    pos: pos2(520.0, 310.0),
                    force: Some(0.15),
                },
                egui::Event::PointerMoved(pos2(520.0, 310.0)),
            ],
        );
        out_draw.drop_without_applying_deltas();
        assert!(app.session.live_stroke.is_some());

        // 2. Browser contact end clears its touch id before the raw-input hook runs, while
        // explicit pen proximity remains true. The hover cursor must survive PointerGone.
        os_pen.store(u64::MAX, Ordering::Relaxed);
        let out_lift = run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.032,
            vec![
                egui::Event::Touch {
                    device_id: dev,
                    id: pen_id,
                    phase: egui::TouchPhase::End,
                    pos: pos2(525.0, 312.0),
                    force: None,
                },
                egui::Event::PointerButton {
                    pos: pos2(525.0, 312.0),
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerGone,
            ],
        );
        assert!(app.session.live_stroke.is_none());
        assert_eq!(app.session.doc.strokes.len(), 1);
        assert_eq!(
            ctx.input(|i| i.pointer.latest_pos()),
            Some(pos2(525.0, 312.0))
        );
        let mut lift_circles = Vec::new();
        for cs in &out_lift.shapes {
            collect_circles(&cs.shape, &mut lift_circles);
        }
        assert!(
            lift_circles
                .iter()
                .any(|c| c.center.distance(pos2(525.0, 312.0)) < 0.5
                    && (c.radius - nominal_r).abs() < 0.5),
            "expected stabilized nominal hover circle at lift position"
        );
        out_lift.drop_without_applying_deltas();

        // 3. Immediate browser hover motion must not be held back by the post-contact
        // stale-mouse grace period while explicit pen proximity is still active.
        let out_immediate_hover = run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.040,
            vec![egui::Event::PointerMoved(pos2(532.0, 318.0))],
        );
        assert_eq!(
            ctx.input(|i| i.pointer.latest_pos()),
            Some(pos2(532.0, 318.0))
        );
        let mut immediate_hover_circles = Vec::new();
        for cs in &out_immediate_hover.shapes {
            collect_circles(&cs.shape, &mut immediate_hover_circles);
        }
        assert!(
            immediate_hover_circles
                .iter()
                .any(|c| c.center.distance(pos2(532.0, 318.0)) < 0.5),
            "expected immediate hover cursor motion after pen lift"
        );
        out_immediate_hover.drop_without_applying_deltas();

        // 4. After contact ends, palm touch + stale OS PointerMoved + hovering pen Move arrive together.
        os_pen.store(9, Ordering::Relaxed);
        let out_hover = run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.048,
            vec![
                egui::Event::Touch {
                    device_id: dev,
                    id: palm_id,
                    phase: egui::TouchPhase::Start,
                    pos: pos2(250.0, 520.0),
                    force: None,
                },
                egui::Event::PointerMoved(pos2(250.0, 520.0)),
                egui::Event::PointerButton {
                    pos: pos2(250.0, 520.0),
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::Touch {
                    device_id: dev,
                    id: pen_id,
                    phase: egui::TouchPhase::Move,
                    pos: pos2(540.0, 325.0),
                    force: None,
                },
                egui::Event::Touch {
                    device_id: dev,
                    id: palm_id,
                    phase: egui::TouchPhase::End,
                    pos: pos2(252.0, 522.0),
                    force: None,
                },
                egui::Event::PointerButton {
                    pos: pos2(252.0, 522.0),
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerGone,
                egui::Event::PointerMoved(pos2(160.0, 180.0)),
            ],
        );
        assert_eq!(app.session.doc.strokes.len(), 1);
        assert!(app.session.live_stroke.is_none());
        assert_eq!(
            ctx.input(|i| i.pointer.latest_pos()),
            Some(pos2(540.0, 325.0))
        );
        let mut hover_circles = Vec::new();
        for cs in &out_hover.shapes {
            collect_circles(&cs.shape, &mut hover_circles);
        }
        assert!(
            hover_circles
                .iter()
                .any(|c| c.center.distance(pos2(540.0, 325.0)) < 0.5),
            "expected hover cursor ring at pen position"
        );
        assert!(
            !hover_circles
                .iter()
                .any(|c| c.center.distance(pos2(250.0, 520.0)) < 2.0
                    || c.center.distance(pos2(160.0, 180.0)) < 2.0),
            "hover cursor must never jump to palm or stale OS cursor position"
        );
        out_hover.drop_without_applying_deltas();

        // 5. Pen leaves explicit proximity -> hover cursor disappears cleanly, then mouse resumes.
        os_pen.store(u64::MAX, Ordering::Relaxed);
        pen_proximity.store(false, Ordering::Relaxed);
        let out_exit = run_editor_frame_with_hooks(&ctx, &mut app, 0.064, Vec::new());
        out_exit.drop_without_applying_deltas();
        assert_eq!(ctx.input(|i| i.pointer.latest_pos()), None);

        let out_mouse = run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.25,
            vec![egui::Event::PointerMoved(pos2(610.0, 360.0))],
        );
        out_mouse.drop_without_applying_deltas();
        assert_eq!(
            ctx.input(|i| i.pointer.latest_pos()),
            Some(pos2(610.0, 360.0))
        );
    }

    fn collect_line_segments(shape: &egui::Shape, out: &mut Vec<[Pos2; 2]>) {
        match shape {
            egui::Shape::LineSegment { points, .. } => out.push(*points),
            egui::Shape::Vec(shapes) => {
                for s in shapes {
                    collect_line_segments(s, out);
                }
            }
            _ => {}
        }
    }

    fn count_meshes(shape: &egui::Shape) -> usize {
        match shape {
            egui::Shape::Mesh(_) => 1,
            egui::Shape::Vec(shapes) => shapes.iter().map(count_meshes).sum(),
            _ => 0,
        }
    }

    #[test]
    fn canvas_cursor_hides_os_arrow_and_shows_hand_while_panning() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);

        let out_hover = run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.016,
            vec![egui::Event::PointerMoved(pos2(640.0, 400.0))],
        );
        assert_eq!(
            out_hover.platform_output.cursor_icon,
            egui::CursorIcon::None
        );
        out_hover.drop_without_applying_deltas();

        let out_space = run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.032,
            vec![
                egui::Event::Key {
                    key: egui::Key::Space,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerMoved(pos2(645.0, 400.0)),
            ],
        );
        assert_eq!(
            out_space.platform_output.cursor_icon,
            egui::CursorIcon::Grab
        );
        out_space.drop_without_applying_deltas();

        let out_mid_down = run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.048,
            vec![
                egui::Event::Key {
                    key: egui::Key::Space,
                    physical_key: None,
                    pressed: false,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerButton {
                    pos: pos2(645.0, 400.0),
                    button: egui::PointerButton::Middle,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        out_mid_down.drop_without_applying_deltas();

        let out_pan = run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.064,
            vec![egui::Event::PointerMoved(pos2(685.0, 425.0))],
        );
        assert!(app.view.pan_dragging);
        assert_eq!(
            out_pan.platform_output.cursor_icon,
            egui::CursorIcon::Grabbing
        );
        out_pan.drop_without_applying_deltas();

        let out_mid_up = run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.080,
            vec![egui::Event::PointerButton {
                pos: pos2(685.0, 425.0),
                button: egui::PointerButton::Middle,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        out_mid_up.drop_without_applying_deltas();

        crate::modal::open(&mut app, crate::modal::ActiveModal::Export);
        let out_modal = run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.096,
            vec![egui::Event::PointerMoved(pos2(640.0, 400.0))],
        );
        assert_ne!(
            out_modal.platform_output.cursor_icon,
            egui::CursorIcon::None
        );
        out_modal.drop_without_applying_deltas();
    }

    #[test]
    fn fine_nib_draws_high_contrast_locator_ticks_and_same_frame_live_ink() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        app.session
            .execute(
                "page.setTemplate",
                &serde_json::json!({ "template": "Blank" }),
            )
            .unwrap();
        let active_kind = app.session.active_pen().kind;
        app.session
            .execute(
                "pen.setSettings",
                &serde_json::json!({
                    "kind": active_kind,
                    "size": 1.6,
                    "color": papercraft_color::Color { r: 0.06, g: 0.06, b: 0.06, a: 0.15 },
                }),
            )
            .unwrap();

        let hover_pos = pos2(640.0, 400.0);
        let out_hover = run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.016,
            vec![egui::Event::PointerMoved(hover_pos)],
        );
        let mut circles = Vec::new();
        let mut segments = Vec::new();
        for cs in &out_hover.shapes {
            collect_circles(&cs.shape, &mut circles);
            collect_line_segments(&cs.shape, &mut segments);
        }
        assert!(
            circles
                .iter()
                .any(|c| c.center.distance(hover_pos) < 0.5 && c.stroke.color.a() >= 210),
            "expected high-contrast reticle ring with minimum alpha >= 210"
        );
        let tick_count = segments
            .iter()
            .filter(|[a, b]| a.distance(hover_pos) < 16.0 && b.distance(hover_pos) < 16.0)
            .count();
        assert!(
            tick_count >= 8,
            "expected 4 locator ticks (halo + foreground) for fine nib, got {tick_count}"
        );
        out_hover.drop_without_applying_deltas();

        // Drawing input and live-ribbon rendering must run on the exact same frame.
        let out_draw = run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.032,
            vec![
                egui::Event::PointerButton {
                    pos: pos2(520.0, 350.0),
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerMoved(pos2(575.0, 375.0)),
            ],
        );
        assert!(app.session.live_stroke.is_some());
        let live_meshes: usize = out_draw
            .shapes
            .iter()
            .map(|cs| count_meshes(&cs.shape))
            .sum();
        assert!(
            live_meshes >= 1,
            "expected same-frame live stroke mesh without 1-frame delay"
        );
        out_draw.drop_without_applying_deltas();
    }

    #[test]
    fn canvas_render_cache_batches_dotted_paper_and_reuses_batches_across_hover_and_pan() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        app.session
            .execute(
                "page.setTemplate",
                &serde_json::json!({ "template": "Dotted" }),
            )
            .unwrap();

        // Commit one stroke across press+move+release.
        let out_press = run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.016,
            vec![
                egui::Event::PointerButton {
                    pos: pos2(500.0, 350.0),
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerMoved(pos2(560.0, 380.0)),
            ],
        );
        out_press.drop_without_applying_deltas();

        let out_rel = run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.032,
            vec![egui::Event::PointerButton {
                pos: pos2(560.0, 380.0),
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        out_rel.drop_without_applying_deltas();
        assert_eq!(app.session.doc.strokes.len(), 1);
        assert!(
            app.canvas_cache
                .paper
                .shapes
                .iter()
                .any(|s| count_meshes(s) > 0),
            "expected Dotted paper dots to batch into GPU mesh shapes"
        );
        assert_eq!(app.canvas_cache.committed.ink_runs.len(), 1);
        assert_eq!(app.canvas_cache.committed.ink_runs[0].len(), 1);
        let batch_ptr = Arc::as_ptr(&app.canvas_cache.committed.ink_runs[0][0]);
        assert_eq!(app.canvas_cache.committed.translate_steps, 0);

        // Cursor hover alone must reuse cached batches with zero rebuild or translation.
        let out_hover = run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.048,
            vec![egui::Event::PointerMoved(pos2(610.0, 395.0))],
        );
        out_hover.drop_without_applying_deltas();
        assert_eq!(
            Arc::as_ptr(&app.canvas_cache.committed.ink_runs[0][0]),
            batch_ptr
        );
        assert_eq!(app.canvas_cache.committed.translate_steps, 0);

        // Middle-drag panning must incrementally translate cached paper & committed batches.
        let out_mid = run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.064,
            vec![egui::Event::PointerButton {
                pos: pos2(610.0, 395.0),
                button: egui::PointerButton::Middle,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        out_mid.drop_without_applying_deltas();

        let pan_before = app.view.pan;
        let out_pan = run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.080,
            vec![egui::Event::PointerMoved(pos2(650.0, 420.0))],
        );
        out_pan.drop_without_applying_deltas();
        assert_ne!(app.view.pan, pan_before);
        assert_eq!(app.canvas_cache.committed.translate_steps, 1);
        assert_eq!(app.canvas_cache.paper.translate_steps, 1);
        assert_eq!(app.canvas_cache.committed.rendered_pan, app.view.pan);
    }

    #[test]
    fn paired_pointer_events_do_not_truncate_tail_light_pressure_samples() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        let feed = app.stylus.feed.clone();
        let pen_id = egui::TouchId::from(77_u64);

        // Hardware feed sends two samples ending in very light 0.05 pressure while OS
        // also dispatches paired PointerMoved / PointerButton events on the same frame.
        feed.push(Some(crate::stylus::PenSample {
            pressure: 0.45,
            time_ms: Some(16.0),
            ..Default::default()
        }));
        feed.push(Some(crate::stylus::PenSample {
            pressure: 0.05,
            time_ms: Some(24.0),
            ..Default::default()
        }));
        let f1 = run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.016,
            vec![
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: pen_id,
                    phase: egui::TouchPhase::Start,
                    pos: pos2(520.0, 360.0),
                    force: Some(0.45),
                },
                egui::Event::PointerMoved(pos2(520.0, 360.0)),
                egui::Event::PointerButton {
                    pos: pos2(520.0, 360.0),
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: pen_id,
                    phase: egui::TouchPhase::Move,
                    pos: pos2(560.0, 360.0),
                    force: Some(0.05),
                },
                egui::Event::PointerMoved(pos2(560.0, 360.0)),
            ],
        );
        f1.drop_without_applying_deltas();

        let live = app
            .session
            .live_stroke
            .as_ref()
            .expect("active live stroke");
        assert_eq!(live.raw_points.len(), 2);
        assert!(
            (live.raw_points[1].pressure - 0.05).abs() < 1e-4,
            "second sample must preserve tail light pressure 0.05, got {}",
            live.raw_points[1].pressure
        );

        let f_end = run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.032,
            vec![egui::Event::Touch {
                device_id: egui::TouchDeviceId(1),
                id: pen_id,
                phase: egui::TouchPhase::End,
                pos: pos2(560.0, 360.0),
                force: Some(0.05),
            }],
        );
        f_end.drop_without_applying_deltas();
        assert_eq!(app.session.doc.strokes.len(), 1);
    }

    fn collect_text_strings(shape: &egui::Shape, out: &mut Vec<String>) {
        match shape {
            egui::Shape::Text(text) => out.push(text.galley.text().to_string()),
            egui::Shape::Vec(shapes) => {
                for s in shapes {
                    collect_text_strings(s, out);
                }
            }
            _ => {}
        }
    }

    fn collect_rect_strokes(shape: &egui::Shape, out: &mut Vec<egui::epaint::RectShape>) {
        match shape {
            egui::Shape::Rect(r) => out.push(r.clone()),
            egui::Shape::Vec(shapes) => {
                for s in shapes {
                    collect_rect_strokes(s, out);
                }
            }
            _ => {}
        }
    }

    #[test]
    fn text_tool_starts_on_single_click_without_popups_and_wraps_at_page_edge() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        crate::activate_select_tool(&mut app);
        app.view.text_insert_mode = true;
        app.view.text_size_draft = 24.0;
        app.view.text_line_spacing_draft = 1.4;
        app.view.text_letter_spacing_draft = 2.0;

        let xf = page_affine(&app);
        let start_page_x = f64::from(app.session.doc.width) - 180.0;
        let click_screen = xf.to_screen(Point::new(start_page_x, 220.0));
        let click_pos = pos2(click_screen.x as f32, click_screen.y as f32);
        let page_right_screen = xf
            .to_screen(Point::new(f64::from(app.session.doc.width), 220.0))
            .x as f32;

        // 1. Single press + release (no drag!) immediately activates inline typing even from Select tool.
        let out_press = run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.016,
            vec![
                egui::Event::PointerMoved(click_pos),
                egui::Event::PointerButton {
                    pos: click_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        out_press.drop_without_applying_deltas();
        assert!(app.view.text_editing);

        let out_release = run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.032,
            vec![egui::Event::PointerButton {
                pos: click_pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        out_release.drop_without_applying_deltas();
        assert!(
            app.view.text_editing,
            "single click release must not drop inline text editing"
        );
        assert!(
            ctx.memory(|m| m.has_focus(egui::Id::unique("inline_page_text_editor"))),
            "inline text editor must keep keyboard focus after click release"
        );

        let accent = crate::theme::Tokens::for_theme(app.session.prefs.theme).accent;
        // 2. Type short text and check border expands dynamically without any popup buttons.
        let out_short = run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.048,
            vec![egui::Event::Text("Hi".to_string())],
        );
        let mut short_rects = Vec::new();
        for cs in &out_short.shapes {
            collect_rect_strokes(&cs.shape, &mut short_rects);
        }
        let short_border = short_rects
            .iter()
            .find(|r| {
                r.stroke.color == accent
                    && r.stroke.width > 0.5
                    && r.fill == Color32::TRANSPARENT
                    && r.rect.contains(click_pos)
            })
            .cloned()
            .expect("expected dynamic accent border around short inline text");
        out_short.drop_without_applying_deltas();
        assert_eq!(app.view.text_draft, "Hi");

        // 3. Type long text across the remaining page width and verify wrapping inside page bounds.
        let out_long = run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.064,
            vec![egui::Event::Text(
                " there this sentence should wrap cleanly inside the page margin".to_string(),
            )],
        );
        let mut texts = Vec::new();
        let mut long_rects = Vec::new();
        for cs in &out_long.shapes {
            collect_text_strings(&cs.shape, &mut texts);
            collect_rect_strokes(&cs.shape, &mut long_rects);
        }
        let long_border = long_rects
            .iter()
            .find(|r| {
                r.stroke.color == accent
                    && r.stroke.width > 0.5
                    && r.fill == Color32::TRANSPARENT
                    && r.rect.contains(click_pos)
            })
            .cloned()
            .expect("expected dynamic accent border around wrapped inline text");
        out_long.drop_without_applying_deltas();

        assert!(
            long_border.rect.width() > short_border.rect.width() + 20.0,
            "expected inline text border width to expand as user types (short={}, long={})",
            short_border.rect.width(),
            long_border.rect.width()
        );
        assert!(long_border.rect.height() > short_border.rect.height() + 8.0);
        assert!(
            long_border.rect.right() <= page_right_screen + 4.0,
            "wrapped inline text border ({}) must stay inside page right edge ({page_right_screen})",
            long_border.rect.right()
        );
        for forbidden in [
            "Done",
            "Cancel",
            "Click outside to finish.",
            "Edit on page",
            "Style",
        ] {
            assert!(
                !texts.iter().any(|t| t == forbidden),
                "unexpected floating text popup label {forbidden:?} in {texts:?}"
            );
        }

        // 4. Clicking another position outside the active box commits the first item and returns to Select mode
        //    without creating a second text block.
        let second_screen = xf.to_screen(Point::new(140.0, 480.0));
        let second_pos = pos2(second_screen.x as f32, second_screen.y as f32);
        let out_next = run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.080,
            vec![
                egui::Event::PointerMoved(second_pos),
                egui::Event::PointerButton {
                    pos: second_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerButton {
                    pos: second_pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        out_next.drop_without_applying_deltas();
        assert_eq!(app.session.doc.texts.len(), 1);
        assert_eq!(app.session.doc.texts[0].line_spacing, 1.4);
        assert_eq!(app.session.doc.texts[0].letter_spacing, 2.0);
        assert!(!app.view.text_editing);
        assert!(!app.view.text_insert_mode);
        assert_eq!(app.session.active_tool, ToolKind::Select);
        assert!(app.view.text_draft.is_empty());

        // 5. Clicking outside again in Select mode does not create any stray text block.
        let third_screen = xf.to_screen(Point::new(220.0, 560.0));
        let third_pos = pos2(third_screen.x as f32, third_screen.y as f32);
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.100,
            vec![
                egui::Event::PointerMoved(third_pos),
                egui::Event::PointerButton {
                    pos: third_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerButton {
                    pos: third_pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        )
        .drop_without_applying_deltas();
        assert_eq!(app.session.doc.texts.len(), 1);
        assert!(!app.view.text_editing);
    }

    #[test]
    fn text_selection_has_side_width_handles_without_height_handles_and_reflows_when_edited() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        crate::activate_select_tool(&mut app);

        app.session
            .execute(
                "text.insert",
                &serde_json::json!({
                    "text": "alpha beta gamma delta epsilon zeta",
                    "x": 100.0,
                    "y": 140.0,
                    "size": 24.0,
                }),
            )
            .unwrap();
        app.view.selected_object = Some(SelectedObject::Text(0));
        app.view.selected_objects = vec![SelectedObject::Text(0)];
        app.view.selected_text = Some(0);

        let initial_frame = run_editor_frame_with_hooks(&ctx, &mut app, 0.016, Vec::new());
        initial_frame.drop_without_applying_deltas();

        let xf = page_affine(&app);
        let painter = ctx.layer_painter(egui::LayerId::background());
        let item = app.session.doc.texts[0].as_ref().sanitized();
        let initial_geom =
            text_selection_geometry(&painter, app.session.doc.width, &item, xf, app.view.zoom);
        let initial_bounds = initial_geom.aabb();

        // Top and bottom midpoints must NOT expose height-resize handles; left/right midpoints MUST expose width handles.
        let top_mid = pos2(
            initial_bounds.center().x,
            initial_bounds.top() - SELECTION_SIDE_HANDLE_OFFSET,
        );
        let bottom_mid = pos2(
            initial_bounds.center().x,
            initial_bounds.bottom() + SELECTION_SIDE_HANDLE_OFFSET,
        );
        assert!(
            selection_handle_for_app(&app, &painter, xf, top_mid).is_none(),
            "top edge must not have a height resize handle"
        );
        assert!(
            selection_handle_for_app(&app, &painter, xf, bottom_mid).is_none(),
            "bottom edge must not have a height resize handle"
        );
        assert!(matches!(
            selection_handle_for_app(&app, &painter, xf, initial_geom.right_mid),
            Some(SelectionHandle::ResizeTextWidth {
                index: 0,
                from_left: false,
                cursor: egui::CursorIcon::ResizeHorizontal
            })
        ));
        assert!(matches!(
            selection_handle_for_app(&app, &painter, xf, initial_geom.left_mid),
            Some(SelectionHandle::ResizeTextWidth {
                index: 0,
                from_left: true,
                cursor: egui::CursorIcon::ResizeHorizontal
            })
        ));

        // Dragging the right width handle inward narrows the box, keeps font size & left edge fixed, and wraps taller.
        let drag_dx_screen = -140.0 * app.view.zoom;
        let drag_target = pos2(
            initial_geom.right_mid.x + drag_dx_screen,
            initial_geom.right_mid.y,
        );
        let f_drag = run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.032,
            vec![
                egui::Event::PointerMoved(initial_geom.right_mid),
                egui::Event::PointerButton {
                    pos: initial_geom.right_mid,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerMoved(drag_target),
                egui::Event::PointerButton {
                    pos: drag_target,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        f_drag.drop_without_applying_deltas();

        let resized = app.session.doc.texts[0].as_ref().sanitized();
        let established_width = resized
            .max_width
            .expect("right width drag should establish explicit max_width");
        assert!(
            (resized.x - 100.0).abs() < 1e-4,
            "right width drag must keep left anchor x=100, got {}",
            resized.x
        );
        assert_eq!(resized.size, 24.0, "width resize must not scale font size");
        assert!(established_width < initial_geom.content_width_page as f32 - 100.0);

        let resized_geom =
            text_selection_geometry(&painter, app.session.doc.width, &resized, xf, app.view.zoom);
        assert!(
            resized_geom.box_size.y > initial_geom.box_size.y + 8.0,
            "narrowing text width must grow box height automatically (before={}, after={})",
            initial_geom.box_size.y,
            resized_geom.box_size.y
        );

        // Dragging the left width handle keeps the right edge fixed while shifting x and widening max_width.
        let right_edge_before = resized.x + f64::from(established_width);
        let left_drag_target = pos2(
            resized_geom.left_mid.x - 40.0 * app.view.zoom,
            resized_geom.left_mid.y,
        );
        let f_left = run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.048,
            vec![
                egui::Event::PointerMoved(resized_geom.left_mid),
                egui::Event::PointerButton {
                    pos: resized_geom.left_mid,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerMoved(left_drag_target),
                egui::Event::PointerButton {
                    pos: left_drag_target,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        f_left.drop_without_applying_deltas();

        let after_left = app.session.doc.texts[0].as_ref().sanitized();
        let after_left_w = after_left.max_width.expect("max_width after left drag");
        assert!(after_left.x < resized.x - 20.0);
        assert!(
            ((after_left.x + f64::from(after_left_w)) - right_edge_before).abs() < 0.1,
            "left handle drag must anchor right edge"
        );

        // Editing the resized text box preserves the established width and grows vertically as more text is typed.
        let accent = crate::theme::Tokens::for_theme(app.session.prefs.theme).accent;
        start_editing_text_item(&mut app, 0, &after_left);
        assert_eq!(app.view.text_max_width_draft, Some(after_left_w));

        let edit_before = run_editor_frame_with_hooks(&ctx, &mut app, 0.064, Vec::new());
        let mut edit_rects_before = Vec::new();
        for cs in &edit_before.shapes {
            collect_rect_strokes(&cs.shape, &mut edit_rects_before);
        }
        let border_before = edit_rects_before
            .iter()
            .find(|r| {
                r.stroke.color == accent && r.stroke.width > 0.5 && r.fill == Color32::TRANSPARENT
            })
            .cloned()
            .expect("expected inline editor accent border before typing");
        edit_before.drop_without_applying_deltas();

        let edit_after = run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.080,
            vec![egui::Event::Text(
                " theta iota kappa lambda mu nu xi omicron pi rho".to_string(),
            )],
        );
        let mut edit_rects_after = Vec::new();
        for cs in &edit_after.shapes {
            collect_rect_strokes(&cs.shape, &mut edit_rects_after);
        }
        let border_after = edit_rects_after
            .iter()
            .find(|r| {
                r.stroke.color == accent && r.stroke.width > 0.5 && r.fill == Color32::TRANSPARENT
            })
            .cloned()
            .expect("expected inline editor accent border after typing");
        edit_after.drop_without_applying_deltas();

        assert!(
            (border_after.rect.width() - border_before.rect.width()).abs() <= 2.0,
            "editing a width-constrained text box must preserve its width (before={}, after={})",
            border_before.rect.width(),
            border_after.rect.width()
        );
        assert!(
            border_after.rect.height() > border_before.rect.height() + 10.0,
            "editing a width-constrained text box must grow vertically as text wraps"
        );

        commit_pending_text(&mut app);
        assert_eq!(app.session.doc.texts[0].max_width, Some(after_left_w));
    }

    #[test]
    fn non_text_selection_exposes_all_side_stretch_handles_and_not_text_width() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        crate::activate_select_tool(&mut app);
        app.session
            .execute(
                "shape.insert",
                &serde_json::json!({
                    "kind": "Rectangle",
                    "x1": 120.0,
                    "y1": 160.0,
                    "x2": 320.0,
                    "y2": 280.0,
                }),
            )
            .unwrap();
        app.view.selected_object = Some(SelectedObject::Shape(0));
        app.view.selected_objects = vec![SelectedObject::Shape(0)];

        let out = run_editor_frame_with_hooks(&ctx, &mut app, 0.016, Vec::new());
        out.drop_without_applying_deltas();

        let xf = page_affine(&app);
        let painter = ctx.layer_painter(egui::LayerId::background());
        let bounds = selected_objects_bounds(&app, &painter, xf).expect("shape bounds");
        let frame_rect = bounds.expand(SELECTION_FRAME_PAD);

        let [
            (left_mid, left_size),
            (right_mid, _),
            (top_mid, top_size),
            (bottom_mid, _),
        ] = non_text_side_handles(bounds);
        let corner_handles = non_text_corner_handles(bounds);
        let rotate_pos = non_text_rotation_handle_center(bounds);

        // Corner circular handles sit directly on the 4 corners of the selection frame.
        let expected_corners = [
            frame_rect.left_top(),
            frame_rect.right_top(),
            frame_rect.left_bottom(),
            frame_rect.right_bottom(),
        ];
        for (corner_center, expected) in corner_handles.into_iter().zip(expected_corners) {
            assert!(
                corner_center.distance(expected) < 0.5,
                "corner handle {corner_center:?} must sit directly on frame corner {expected:?}"
            );
        }

        // Side pill handles sit directly on the 4 edge midpoints of the selection frame.
        assert!(left_mid.distance(pos2(frame_rect.left(), frame_rect.center().y)) < 0.5);
        assert!(right_mid.distance(pos2(frame_rect.right(), frame_rect.center().y)) < 0.5);
        assert!(top_mid.distance(pos2(frame_rect.center().x, frame_rect.top())) < 0.5);
        assert!(bottom_mid.distance(pos2(frame_rect.center().x, frame_rect.bottom())) < 0.5);

        // Detached rotation button sits cleanly below the bottom edge of the frame.
        assert!(
            rotate_pos.y - SELECTION_ROTATE_HANDLE_RADIUS > frame_rect.bottom() + 8.0,
            "rotation handle {rotate_pos:?} must sit cleanly below frame {frame_rect:?}"
        );

        assert!(matches!(
            selection_handle_for_app(&app, &painter, xf, right_mid),
            Some(SelectionHandle::Resize {
                resize_x: true,
                resize_y: false,
                proportional: false,
                cursor: egui::CursorIcon::ResizeHorizontal,
                ..
            })
        ));
        // Clicking near the end of a vertical side pill still hits the pill via capsule distance.
        assert!(matches!(
            selection_handle_for_app(
                &app,
                &painter,
                xf,
                pos2(left_mid.x, left_mid.y + left_size.y * 0.45)
            ),
            Some(SelectionHandle::Resize {
                resize_x: true,
                resize_y: false,
                proportional: false,
                cursor: egui::CursorIcon::ResizeHorizontal,
                ..
            })
        ));
        // Clicking near the end of a horizontal side pill still hits the pill via capsule distance.
        assert!(matches!(
            selection_handle_for_app(
                &app,
                &painter,
                xf,
                pos2(top_mid.x + top_size.x * 0.45, top_mid.y)
            ),
            Some(SelectionHandle::Resize {
                resize_x: false,
                resize_y: true,
                proportional: false,
                cursor: egui::CursorIcon::ResizeVertical,
                ..
            })
        ));
        assert!(matches!(
            selection_handle_for_app(&app, &painter, xf, bottom_mid),
            Some(SelectionHandle::Resize {
                resize_x: false,
                resize_y: true,
                proportional: false,
                cursor: egui::CursorIcon::ResizeVertical,
                ..
            })
        ));
        assert!(matches!(
            selection_handle_for_app(&app, &painter, xf, corner_handles[3]),
            Some(SelectionHandle::Resize {
                resize_x: true,
                resize_y: true,
                proportional: false,
                cursor: egui::CursorIcon::ResizeNwSe,
                ..
            })
        ));
        // Clicking near the rim of the circular rotation button hits Rotate.
        assert!(matches!(
            selection_handle_for_app(
                &app,
                &painter,
                xf,
                pos2(rotate_pos.x + SELECTION_ROTATE_HANDLE_RADIUS, rotate_pos.y)
            ),
            Some(SelectionHandle::Rotate { .. })
        ));
    }

    #[test]
    fn non_text_selection_stretches_on_all_sides_and_free_or_shift_corners() {
        fn drag_handle(
            ctx: &egui::Context,
            app: &mut PaperCraftApp,
            time: &mut f64,
            from: Pos2,
            to: Pos2,
            modifiers: egui::Modifiers,
        ) {
            *time += 0.016;
            let out = run_editor_frame_with_hooks(
                ctx,
                app,
                *time,
                vec![
                    egui::Event::PointerMoved(from),
                    egui::Event::PointerButton {
                        pos: from,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers,
                    },
                    egui::Event::PointerMoved(to),
                    egui::Event::PointerButton {
                        pos: to,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers,
                    },
                ],
            );
            out.drop_without_applying_deltas();
        }

        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        crate::activate_select_tool(&mut app);
        app.session
            .execute(
                "shape.insert",
                &serde_json::json!({
                    "kind": "Rectangle",
                    "x1": 140.0,
                    "y1": 180.0,
                    "x2": 340.0,
                    "y2": 300.0,
                }),
            )
            .unwrap();
        app.view.selected_object = Some(SelectedObject::Shape(0));
        app.view.selected_objects = vec![SelectedObject::Shape(0)];

        let mut time = 0.016;
        run_editor_frame_with_hooks(&ctx, &mut app, time, Vec::new())
            .drop_without_applying_deltas();

        let painter = ctx.layer_painter(egui::LayerId::background());
        let zoom = app.view.zoom;

        // 1. Top handle stretches upward while keeping bottom edge anchored.
        let b0 = selected_objects_bounds(&app, &painter, page_affine(&app)).unwrap();
        let top0 = non_text_side_handles(b0)[2].0;
        let s0 = app.session.doc.shapes[0].clone();
        drag_handle(
            &ctx,
            &mut app,
            &mut time,
            top0,
            pos2(top0.x, top0.y - 40.0 * zoom),
            egui::Modifiers::NONE,
        );
        let s1 = &app.session.doc.shapes[0];
        assert!(s1.y1 < s0.y1 - 25.0, "top drag must move y1 upward");
        assert!((s1.y2 - s0.y2).abs() < 1.5, "top drag must anchor y2");
        assert!((s1.x1 - s0.x1).abs() < 0.5 && (s1.x2 - s0.x2).abs() < 0.5);

        // 2. Bottom handle stretches downward while keeping top edge anchored.
        let b1 = selected_objects_bounds(&app, &painter, page_affine(&app)).unwrap();
        let bottom1 = non_text_side_handles(b1)[3].0;
        let y1_before = app.session.doc.shapes[0].y1;
        let y2_before = app.session.doc.shapes[0].y2;
        drag_handle(
            &ctx,
            &mut app,
            &mut time,
            bottom1,
            pos2(bottom1.x, bottom1.y + 35.0 * zoom),
            egui::Modifiers::NONE,
        );
        let s2 = &app.session.doc.shapes[0];
        assert!(
            s2.y2 > y2_before + 20.0,
            "bottom drag must move y2 downward"
        );
        assert!(
            (s2.y1 - y1_before).abs() < 1.5,
            "bottom drag must anchor y1"
        );

        // 3. Left handle stretches leftward while keeping right edge anchored.
        let b2 = selected_objects_bounds(&app, &painter, page_affine(&app)).unwrap();
        let left2 = non_text_side_handles(b2)[0].0;
        let x1_before = app.session.doc.shapes[0].x1;
        let x2_before = app.session.doc.shapes[0].x2;
        drag_handle(
            &ctx,
            &mut app,
            &mut time,
            left2,
            pos2(left2.x - 30.0 * zoom, left2.y),
            egui::Modifiers::NONE,
        );
        let s3 = &app.session.doc.shapes[0];
        assert!(s3.x1 < x1_before - 18.0, "left drag must move x1 leftward");
        assert!((s3.x2 - x2_before).abs() < 1.5, "left drag must anchor x2");

        // 4. Right handle stretches rightward while keeping left edge anchored.
        let b3 = selected_objects_bounds(&app, &painter, page_affine(&app)).unwrap();
        let right3 = non_text_side_handles(b3)[1].0;
        let x1_before = app.session.doc.shapes[0].x1;
        let x2_before = app.session.doc.shapes[0].x2;
        drag_handle(
            &ctx,
            &mut app,
            &mut time,
            right3,
            pos2(right3.x + 45.0 * zoom, right3.y),
            egui::Modifiers::NONE,
        );
        let s4 = &app.session.doc.shapes[0];
        assert!(
            s4.x2 > x2_before + 30.0,
            "right drag must move x2 rightward"
        );
        assert!((s4.x1 - x1_before).abs() < 1.5, "right drag must anchor x1");

        // 5. Corner drag without Shift stretches width and height independently.
        let b4 = selected_objects_bounds(&app, &painter, page_affine(&app)).unwrap();
        let rb4 = non_text_corner_handles(b4)[3];
        let w_before = s4.x2 - s4.x1;
        let h_before = s4.y2 - s4.y1;
        drag_handle(
            &ctx,
            &mut app,
            &mut time,
            rb4,
            pos2(rb4.x + 100.0 * zoom, rb4.y + 5.0 * zoom),
            egui::Modifiers::NONE,
        );
        let s5 = &app.session.doc.shapes[0];
        let x_ratio = (s5.x2 - s5.x1) / w_before;
        let y_ratio = (s5.y2 - s5.y1) / h_before;
        assert!(
            x_ratio > y_ratio + 0.15,
            "corner drag without Shift must stretch freely (x_ratio={x_ratio}, y_ratio={y_ratio})"
        );

        // 6. Corner drag with Shift preserves aspect ratio.
        let b5 = selected_objects_bounds(&app, &painter, page_affine(&app)).unwrap();
        let rb5 = non_text_corner_handles(b5)[3];
        let aspect_before = (s5.x2 - s5.x1) / (s5.y2 - s5.y1);
        drag_handle(
            &ctx,
            &mut app,
            &mut time,
            rb5,
            pos2(rb5.x + 80.0 * zoom, rb5.y - 20.0 * zoom),
            egui::Modifiers::SHIFT,
        );
        let s6 = &app.session.doc.shapes[0];
        let aspect_after = (s6.x2 - s6.x1) / (s6.y2 - s6.y1);
        assert!(
            (aspect_after - aspect_before).abs() < 0.05,
            "Shift+corner drag must keep aspect ratio (before={aspect_before}, after={aspect_after})"
        );
    }

    #[test]
    fn ctrl_and_shift_corner_resize_preserves_stroke_and_shape_path_width() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        crate::activate_select_tool(&mut app);

        let mut ball_pen = papercraft_doc::PenSettings::ball_pen();
        ball_pen.size = 2.2;
        let stroke_res = app
            .session
            .execute(
                "stroke.draw",
                &serde_json::json!({
                    "pen": ball_pen,
                    "points": [
                        { "x": 160.0, "y": 160.0, "pressure": 0.5 },
                        { "x": 180.0, "y": 195.0, "pressure": 0.5 },
                        { "x": 200.0, "y": 230.0, "pressure": 0.5 },
                        { "x": 230.0, "y": 200.0, "pressure": 0.5 },
                        { "x": 260.0, "y": 170.0, "pressure": 0.5 },
                    ],
                }),
            )
            .unwrap();
        let stroke_id = StrokeId(stroke_res["strokeId"].as_u64().unwrap());

        app.session
            .execute(
                "shape.insert",
                &serde_json::json!({
                    "kind": "Rectangle",
                    "x1": 160.0,
                    "y1": 300.0,
                    "x2": 260.0,
                    "y2": 360.0,
                    "width": 2.2,
                }),
            )
            .unwrap();

        let painter = ctx.layer_painter(egui::LayerId::background());
        let zoom = app.view.zoom;
        let mut time = 0.016;

        let drag_corner = |app: &mut PaperCraftApp, time: &mut f64, modifiers: egui::Modifiers| {
            run_editor_frame_with_hooks(&ctx, app, *time, Vec::new())
                .drop_without_applying_deltas();
            let bounds = selected_objects_bounds(app, &painter, page_affine(app)).unwrap();
            let corner = non_text_corner_handles(bounds)[3];
            let target = pos2(corner.x + 120.0 * zoom, corner.y + 40.0 * zoom);
            *time += 0.016;
            run_editor_frame_with_hooks(
                &ctx,
                app,
                *time,
                vec![
                    egui::Event::PointerMoved(corner),
                    egui::Event::PointerButton {
                        pos: corner,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers,
                    },
                    egui::Event::PointerMoved(target),
                    egui::Event::PointerButton {
                        pos: target,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers,
                    },
                ],
            )
            .drop_without_applying_deltas();
        };

        // Ctrl+corner drag scales stroke dimensions proportionally without changing pen.size.
        app.view.selected_object = Some(SelectedObject::Stroke(stroke_id));
        app.view.selected_objects = vec![SelectedObject::Stroke(stroke_id)];
        let stroke_span_before = papercraft_geom::Rect::from_point_iter(
            app.session.doc.strokes[0]
                .smoothed_points
                .iter()
                .map(|pt| pt.point()),
        );
        let stroke_aspect_before = stroke_span_before.w / stroke_span_before.h;
        drag_corner(&mut app, &mut time, egui::Modifiers::CTRL);
        let stroke_after = &app.session.doc.strokes[0];
        let stroke_span_after = papercraft_geom::Rect::from_point_iter(
            stroke_after.smoothed_points.iter().map(|pt| pt.point()),
        );
        let stroke_aspect_after = stroke_span_after.w / stroke_span_after.h;
        assert!(
            stroke_span_after.w > stroke_span_before.w * 1.5,
            "Ctrl+corner drag must enlarge stroke dimensions"
        );
        assert!(
            (stroke_aspect_after - stroke_aspect_before).abs() < 0.01,
            "Ctrl+corner drag must preserve stroke aspect ratio (before={stroke_aspect_before}, after={stroke_aspect_after})"
        );
        assert!(
            (stroke_after.pen.size - 2.2).abs() < 1e-5,
            "Ctrl+corner drag must keep stroke path size at 2.2, got {}",
            stroke_after.pen.size
        );

        // Shift+corner drag scales shape dimensions proportionally without changing shape.width.
        app.view.selected_object = Some(SelectedObject::Shape(0));
        app.view.selected_objects = vec![SelectedObject::Shape(0)];
        let shape_before = app.session.doc.shapes[0].as_ref().clone();
        drag_corner(&mut app, &mut time, egui::Modifiers::SHIFT);
        let shape_after = &app.session.doc.shapes[0];
        assert!(
            (shape_after.x2 - shape_after.x1) > (shape_before.x2 - shape_before.x1) * 1.5,
            "Shift+corner drag must enlarge shape dimensions"
        );
        assert!(
            (shape_after.width - 2.2).abs() < 1e-5,
            "Shift+corner drag must keep shape path width at 2.2, got {}",
            shape_after.width
        );
    }

    #[test]
    fn lasso_drag_selects_enclosed_objects_and_excludes_outside() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        crate::activate_select_tool(&mut app);
        app.view.freeform_lasso_mode = true;
        app.session
            .execute(
                "shape.insert",
                &serde_json::json!({
                    "kind": "Rectangle",
                    "x1": 160.0,
                    "y1": 160.0,
                    "x2": 220.0,
                    "y2": 220.0,
                }),
            )
            .unwrap();
        app.session
            .execute(
                "shape.insert",
                &serde_json::json!({
                    "kind": "Ellipse",
                    "x1": 520.0,
                    "y1": 520.0,
                    "x2": 620.0,
                    "y2": 620.0,
                }),
            )
            .unwrap();

        let xf = page_affine(&app);
        let loop_pts = [
            Point::new(120.0, 120.0),
            Point::new(260.0, 120.0),
            Point::new(260.0, 260.0),
            Point::new(120.0, 260.0),
            Point::new(120.0, 140.0),
        ];
        let to_scr = |p: Point| {
            let s = xf.to_screen(p);
            pos2(s.x as f32, s.y as f32)
        };
        let mut events = vec![
            egui::Event::PointerMoved(to_scr(loop_pts[0])),
            egui::Event::PointerButton {
                pos: to_scr(loop_pts[0]),
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ];
        for p in &loop_pts[1..] {
            events.push(egui::Event::PointerMoved(to_scr(*p)));
        }
        let end = to_scr(loop_pts[loop_pts.len() - 1]);
        events.push(egui::Event::PointerButton {
            pos: end,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        });

        let out = run_editor_frame_with_hooks(&ctx, &mut app, 0.25, events);
        out.drop_without_applying_deltas();
        assert_eq!(app.view.selected_objects, vec![SelectedObject::Shape(0)]);
    }

    #[test]
    fn multiframe_mouse_and_stylus_lasso_with_empty_initial_selection_selects_strokes() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        crate::activate_select_tool(&mut app);
        app.view.freeform_lasso_mode = true;

        let draw_stroke = |app: &mut PaperCraftApp, pts: &[(f64, f64)]| -> StrokeId {
            let json_pts: Vec<_> = pts
                .iter()
                .enumerate()
                .map(|(i, &(x, y))| {
                    serde_json::json!({
                        "x": x,
                        "y": y,
                        "pressure": 0.7,
                        "time_ms": (i as f64) * 16.0,
                    })
                })
                .collect();
            let res = app
                .session
                .execute(
                    "stroke.draw",
                    &serde_json::json!({
                        "kind": "FountainPen",
                        "points": json_pts,
                    }),
                )
                .unwrap();
            StrokeId(res["strokeId"].as_u64().unwrap())
        };

        let inside_id = draw_stroke(&mut app, &[(180.0, 180.0), (210.0, 200.0), (235.0, 215.0)]);
        let _outside_id = draw_stroke(&mut app, &[(520.0, 520.0), (570.0, 540.0), (610.0, 560.0)]);

        let xf = page_affine(&app);
        let to_scr = |x: f64, y: f64| {
            let s = xf.to_screen(Point::new(x, y));
            pos2(s.x as f32, s.y as f32)
        };
        let p0 = to_scr(130.0, 130.0);
        let p_tiny = pos2(p0.x + 1.5, p0.y + 1.0);
        let p1 = to_scr(280.0, 130.0);
        let p2 = to_scr(280.0, 270.0);
        let p3 = to_scr(130.0, 270.0);

        // Frame 1: pointer down on empty selection must survive end-of-frame outline rendering.
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.016,
            vec![
                egui::Event::PointerMoved(p0),
                egui::Event::PointerButton {
                    pos: p0,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        )
        .drop_without_applying_deltas();
        assert!(
            matches!(
                app.view.selection_drag.as_ref().map(|d| &d.mode),
                Some(crate::SelectionDragMode::Lasso { dragged: false, .. })
            ),
            "initial lasso press with no prior selection must persist across frames"
        );

        // Frame 2: sub-threshold micro-move (<4px) must also keep lasso drag alive.
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.032,
            vec![egui::Event::PointerMoved(p_tiny)],
        )
        .drop_without_applying_deltas();
        assert!(matches!(
            app.view.selection_drag.as_ref().map(|d| &d.mode),
            Some(crate::SelectionDragMode::Lasso { .. })
        ));

        // Frames 3-5: sweep loop across multiple frames around `inside_id`.
        for (idx, pos) in [p1, p2, p3].into_iter().enumerate() {
            run_editor_frame_with_hooks(
                &ctx,
                &mut app,
                0.048 + (idx as f64) * 0.016,
                vec![egui::Event::PointerMoved(pos)],
            )
            .drop_without_applying_deltas();
        }
        assert!(matches!(
            app.view.selection_drag.as_ref().map(|d| &d.mode),
            Some(crate::SelectionDragMode::Lasso {
                dragged: true,
                points,
                ..
            }) if points.len() >= 4
        ));

        // Frame 6: release commits lasso selection of the enclosed stroke.
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.096,
            vec![egui::Event::PointerButton {
                pos: p3,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        )
        .drop_without_applying_deltas();
        assert!(app.view.selection_drag.is_none());
        assert_eq!(
            app.view.selected_objects,
            vec![SelectedObject::Stroke(inside_id)]
        );

        // Now clear selection and verify multi-frame stylus Touch lasso works as well.
        app.view.clear_selection();
        let dev = egui::TouchDeviceId(1);
        let pen_id = egui::TouchId(77);
        let send_pen_frame = |app: &mut PaperCraftApp,
                              t: f64,
                              phase: egui::TouchPhase,
                              pos: Pos2,
                              force: Option<f32>,
                              btn: Option<bool>| {
            let mut evs = vec![
                egui::Event::Touch {
                    device_id: dev,
                    id: pen_id,
                    phase,
                    pos,
                    force,
                },
                egui::Event::PointerMoved(pos),
            ];
            if let Some(pressed) = btn {
                evs.push(egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                });
            }
            run_editor_frame_with_hooks(&ctx, app, t, evs).drop_without_applying_deltas();
        };

        send_pen_frame(
            &mut app,
            0.200,
            egui::TouchPhase::Start,
            p0,
            Some(0.35),
            Some(true),
        );
        assert!(matches!(
            app.view.selection_drag.as_ref().map(|d| (&d.mode, d.touch_id)),
            Some((crate::SelectionDragMode::Lasso { .. }, Some(id))) if id == pen_id
        ));
        send_pen_frame(
            &mut app,
            0.216,
            egui::TouchPhase::Move,
            p1,
            Some(0.55),
            None,
        );
        send_pen_frame(
            &mut app,
            0.232,
            egui::TouchPhase::Move,
            p2,
            Some(0.55),
            None,
        );
        send_pen_frame(
            &mut app,
            0.248,
            egui::TouchPhase::Move,
            p3,
            Some(0.50),
            None,
        );
        send_pen_frame(
            &mut app,
            0.264,
            egui::TouchPhase::End,
            p3,
            Some(0.0),
            Some(false),
        );
        assert!(app.view.selection_drag.is_none());
        assert_eq!(
            app.view.selected_objects,
            vec![SelectedObject::Stroke(inside_id)]
        );
    }

    #[test]
    fn pencil_stroke_and_highlighter_only_eraser_workflow() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        app.session
            .execute("tool.select", &serde_json::json!({ "tool": "Pencil" }))
            .unwrap();
        let xf = page_affine(&app);
        let p0 = xf.to_screen(Point::new(150.0, 200.0));
        let p1 = xf.to_screen(Point::new(320.0, 200.0));
        let s0 = pos2(p0.x as f32, p0.y as f32);
        let s1 = pos2(p1.x as f32, p1.y as f32);

        let out = run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.25,
            vec![
                egui::Event::PointerMoved(s0),
                egui::Event::PointerButton {
                    pos: s0,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerMoved(s1),
                egui::Event::PointerButton {
                    pos: s1,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        out.drop_without_applying_deltas();
        assert_eq!(app.session.doc.strokes.len(), 1);
        assert_eq!(app.session.doc.strokes[0].pen.kind, PenKind::Pencil);

        app.session
            .execute("tool.select", &serde_json::json!({ "tool": "Highlighter" }))
            .unwrap();
        let out = run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.35,
            vec![
                egui::Event::PointerMoved(s0),
                egui::Event::PointerButton {
                    pos: s0,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerMoved(s1),
                egui::Event::PointerButton {
                    pos: s1,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        out.drop_without_applying_deltas();
        assert_eq!(app.session.doc.strokes.len(), 2);

        app.session
            .execute("tool.select", &serde_json::json!({ "tool": "Eraser" }))
            .unwrap();
        app.session
            .execute(
                "eraser.setSettings",
                &serde_json::json!({
                    "mode": "PrecisionEraser",
                    "size": 48.0,
                    "highlighter_only": true,
                }),
            )
            .unwrap();
        let mid_a = xf.to_screen(Point::new(200.0, 200.0));
        let mid_b = xf.to_screen(Point::new(260.0, 200.0));
        let pencil_id = app.session.doc.strokes[0].id;
        let out = run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.45,
            vec![
                egui::Event::PointerMoved(pos2(mid_a.x as f32, mid_a.y as f32)),
                egui::Event::PointerButton {
                    pos: pos2(mid_a.x as f32, mid_a.y as f32),
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerMoved(pos2(mid_b.x as f32, mid_b.y as f32)),
                egui::Event::PointerButton {
                    pos: pos2(mid_b.x as f32, mid_b.y as f32),
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        out.drop_without_applying_deltas();
        assert!(
            app.session
                .doc
                .strokes
                .iter()
                .any(|s| s.id == pencil_id && s.pen.kind == PenKind::Pencil),
            "pencil stroke must stay intact when PrecisionEraser is in highlighter_only mode"
        );

        // Now test StrokeEraser with highlighter_only=true removes all remaining highlighter fragments while leaving Pencil intact.
        app.session
            .execute(
                "eraser.setSettings",
                &serde_json::json!({
                    "mode": "StrokeEraser",
                    "size": 48.0,
                    "highlighter_only": true,
                }),
            )
            .unwrap();
        let left_end = xf.to_screen(Point::new(155.0, 200.0));
        let right_end = xf.to_screen(Point::new(315.0, 200.0));
        let out = run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.55,
            vec![
                egui::Event::PointerMoved(pos2(left_end.x as f32, left_end.y as f32)),
                egui::Event::PointerButton {
                    pos: pos2(left_end.x as f32, left_end.y as f32),
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerMoved(pos2(right_end.x as f32, right_end.y as f32)),
                egui::Event::PointerButton {
                    pos: pos2(right_end.x as f32, right_end.y as f32),
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        out.drop_without_applying_deltas();
        assert_eq!(app.session.doc.strokes.len(), 1);
        assert_eq!(app.session.doc.strokes[0].pen.kind, PenKind::Pencil);
    }

    #[test]
    fn draw_and_hold_snaps_circle_into_geometric_shape() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        app.session
            .execute("tool.select", &serde_json::json!({ "tool": "FountainPen" }))
            .unwrap();
        let xf = page_affine(&app);
        let center = Point::new(320.0, 320.0);
        let radius = 85.0_f64;
        let count = 36usize;
        let pts: Vec<Pos2> = (0..=count)
            .map(|i| {
                let ang = (i as f64 / count as f64) * std::f64::consts::TAU;
                let s = xf.to_screen(Point::new(
                    center.x + radius * ang.cos(),
                    center.y + radius * ang.sin(),
                ));
                pos2(s.x as f32, s.y as f32)
            })
            .collect();

        let mut events = vec![
            egui::Event::PointerMoved(pts[0]),
            egui::Event::PointerButton {
                pos: pts[0],
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ];
        for p in &pts[1..] {
            events.push(egui::Event::PointerMoved(*p));
        }
        let out = run_editor_frame_with_hooks(&ctx, &mut app, 1.0, events);
        out.drop_without_applying_deltas();
        assert!(app.session.live_stroke.is_some());

        // Hold motionless for >0.72s to trigger shape recognition.
        let out = run_editor_frame_with_hooks(&ctx, &mut app, 1.85, Vec::new());
        out.drop_without_applying_deltas();
        assert!(
            app.session
                .live_stroke
                .as_ref()
                .is_some_and(|l| l.recognized_shape.is_some()),
            "expected Draw & Hold to snap circle before pointer release"
        );

        let last = *pts.last().unwrap();
        let out = run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            1.90,
            vec![egui::Event::PointerButton {
                pos: last,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        out.drop_without_applying_deltas();
        assert!(app.session.doc.strokes.is_empty());
        assert_eq!(app.session.doc.shapes.len(), 1);
        assert_eq!(app.session.doc.shapes[0].kind, ShapeKind::Ellipse);
        assert_eq!(
            app.session.active_tool,
            ToolKind::Pen(PenKind::FountainPen),
            "Draw & Hold must keep the active pen tool selected"
        );
        assert!(app.view.selected_objects.is_empty());
    }

    #[test]
    fn draw_and_hold_runs_despite_tentative_scribble_preview() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        let target_id = app
            .session
            .commit_raw_stroke(
                papercraft_doc::PenSettings::ball_pen(),
                vec![
                    StrokeSample::from_xy_pressure(200.0, 320.0, 0.7),
                    StrokeSample::from_xy_pressure(440.0, 320.0, 0.7),
                ],
            )
            .unwrap();
        let xf = page_affine(&app);
        let pts: Vec<Pos2> = (0..=48)
            .map(|i| {
                let angle = i as f64 / 48.0 * std::f64::consts::TAU;
                let screen = xf.to_screen(Point::new(
                    320.0 + 85.0 * angle.cos(),
                    320.0 + 85.0 * angle.sin(),
                ));
                pos2(screen.x as f32, screen.y as f32)
            })
            .collect();
        let mut events = vec![
            egui::Event::PointerMoved(pts[0]),
            egui::Event::PointerButton {
                pos: pts[0],
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ];
        events.extend(pts.iter().skip(1).map(|&pt| egui::Event::PointerMoved(pt)));
        run_editor_frame_with_hooks(&ctx, &mut app, 1.0, events).drop_without_applying_deltas();

        if let Some(live) = app.session.live_stroke.as_mut() {
            live.scribble_erase_plan = Some(papercraft_paint::ScribbleErasePlan {
                stroke_ids: vec![target_id],
                shape_indices: Vec::new(),
            });
        }
        run_editor_frame_with_hooks(&ctx, &mut app, 1.1, Vec::new()).drop_without_applying_deltas();
        assert!(app.view.straighten_candidate_since_s.is_some());
        run_editor_frame_with_hooks(&ctx, &mut app, 1.5, Vec::new()).drop_without_applying_deltas();
        assert!(
            app.session
                .live_stroke
                .as_ref()
                .is_some_and(|live| live.recognized_shape.is_some()),
            "a tentative erase preview must not suppress Draw & Hold recognition"
        );

        let last = *pts.last().unwrap();
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            1.55,
            vec![egui::Event::PointerButton {
                pos: last,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        )
        .drop_without_applying_deltas();
        assert_eq!(app.session.doc.shapes.len(), 1);
        assert!(
            app.session
                .doc
                .strokes
                .iter()
                .any(|stroke| stroke.id == target_id)
        );
    }

    #[test]
    fn pointer_release_without_move_commits_terminal_coordinate() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        let xf = page_affine(&app);
        let to_screen = |point: Point| {
            let screen = xf.to_screen(point);
            pos2(screen.x as f32, screen.y as f32)
        };
        let start_page = Point::new(220.0, 240.0);
        let end_page = Point::new(340.0, 280.0);
        let start = to_screen(start_page);
        let end = to_screen(end_page);

        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            1.0,
            vec![
                egui::Event::PointerButton {
                    pos: start,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerButton {
                    pos: end,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        )
        .drop_without_applying_deltas();

        assert_eq!(app.session.doc.strokes.len(), 1);
        let points = &app.session.doc.strokes[0].raw_points;
        assert_eq!(points.len(), 2);
        assert!(points[0].point().distance(start_page) < 0.01);
        assert!(points[1].point().distance(end_page) < 0.01);
    }

    #[test]
    fn draw_and_hold_recognizes_when_release_crosses_hold_threshold() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        let xf = page_affine(&app);
        let pts: Vec<Pos2> = (0..=48)
            .map(|i| {
                let angle = i as f64 / 48.0 * std::f64::consts::TAU;
                let screen = xf.to_screen(Point::new(
                    320.0 + 85.0 * angle.cos(),
                    320.0 + 85.0 * angle.sin(),
                ));
                pos2(screen.x as f32, screen.y as f32)
            })
            .collect();
        let mut events = vec![
            egui::Event::PointerMoved(pts[0]),
            egui::Event::PointerButton {
                pos: pts[0],
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ];
        events.extend(pts.iter().skip(1).map(|&pt| egui::Event::PointerMoved(pt)));
        run_editor_frame_with_hooks(&ctx, &mut app, 1.0, events).drop_without_applying_deltas();

        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            1.5,
            vec![egui::Event::PointerButton {
                pos: *pts.last().unwrap(),
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        )
        .drop_without_applying_deltas();

        assert!(app.session.doc.strokes.is_empty());
        assert_eq!(app.session.doc.shapes.len(), 1);
        assert_eq!(app.session.doc.shapes[0].kind, ShapeKind::Ellipse);
    }

    #[test]
    fn draw_and_hold_open_polyline_snaps_to_open_polygon_with_adjustable_corners() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        let xf = page_affine(&app);
        let vertices = [
            (100.0, 100.0),
            (100.0, 180.0),
            (150.0, 180.0),
            (150.0, 140.0),
            (210.0, 140.0),
            (250.0, 220.0),
        ];
        let to_screen = |x: f64, y: f64| {
            let screen = xf.to_screen(Point::new(x, y));
            pos2(screen.x as f32, screen.y as f32)
        };
        let mut points = Vec::new();
        for edge in vertices.windows(2) {
            for step in 0..8 {
                let t = step as f64 / 8.0;
                points.push(to_screen(
                    edge[0].0 + (edge[1].0 - edge[0].0) * t,
                    edge[0].1 + (edge[1].1 - edge[0].1) * t,
                ));
            }
        }
        points.push(to_screen(250.0, 220.0));
        let mut events = vec![
            egui::Event::PointerMoved(points[0]),
            egui::Event::PointerButton {
                pos: points[0],
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ];
        events.extend(
            points
                .iter()
                .skip(1)
                .map(|&point| egui::Event::PointerMoved(point)),
        );
        run_editor_frame_with_hooks(&ctx, &mut app, 1.0, events).drop_without_applying_deltas();
        run_editor_frame_with_hooks(&ctx, &mut app, 1.7, Vec::new()).drop_without_applying_deltas();

        assert!(
            app.session
                .live_stroke
                .as_ref()
                .and_then(|live| live.recognized_shape.as_ref())
                .is_some_and(|shape| {
                    shape.kind == ShapeKind::Polygon
                        && shape.open
                        && !shape.is_closed()
                        && (shape.curve - GeometricShape::DEFAULT_SOFT_CORNER_CURVE).abs() < 1e-6
                        && shape.points.len() == vertices.len()
                })
        );

        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            1.75,
            vec![egui::Event::PointerButton {
                pos: *points.last().unwrap(),
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        )
        .drop_without_applying_deltas();
        assert!(app.session.doc.strokes.is_empty());
        assert_eq!(app.session.doc.shapes.len(), 1);
        let committed = &app.session.doc.shapes[0];
        assert_eq!(committed.kind, ShapeKind::Polygon);
        assert!(committed.open);
        assert!(!committed.is_closed());
        assert_eq!(committed.curve, GeometricShape::DEFAULT_SOFT_CORNER_CURVE);
        for (pt, &(x, y)) in committed.points.iter().zip(vertices.iter()) {
            assert!(
                (pt.x - x).abs() < 0.11 && (pt.y - y).abs() < 0.11,
                "missing committed corner at ({x}, {y})"
            );
        }

        // Open shape allows adjusting interior corner curve (including down to 0) without closing.
        app.session
            .execute(
                "shape.update",
                &serde_json::json!({ "index": 0, "curve": 0.0 }),
            )
            .unwrap();
        let (sharp_pts, sharp_closed) = &app.session.doc.shapes[0].path_segments()[0];
        assert!(!sharp_closed);
        assert_eq!(sharp_pts.len(), vertices.len());
    }

    #[test]
    fn draw_and_hold_straight_line_stays_straight_when_dragged_and_held_again() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        let xf = page_affine(&app);
        let to_screen = |x: f64, y: f64| {
            let screen = xf.to_screen(Point::new(x, y));
            pos2(screen.x as f32, screen.y as f32)
        };

        let start = to_screen(120.0, 260.0);
        let adjusted_end = to_screen(270.0, 200.0);
        let mut events = vec![
            egui::Event::PointerMoved(start),
            egui::Event::PointerButton {
                pos: start,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ];
        for step in 1..=10 {
            let t = f64::from(step) / 10.0;
            events.push(egui::Event::PointerMoved(to_screen(
                120.0 + 200.0 * t,
                260.0,
            )));
        }
        run_editor_frame_with_hooks(&ctx, &mut app, 1.0, events).drop_without_applying_deltas();
        // Hold past line_delay_s to lock as a straight line.
        run_editor_frame_with_hooks(&ctx, &mut app, 1.75, Vec::new())
            .drop_without_applying_deltas();
        assert!(
            app.session
                .live_stroke
                .as_ref()
                .is_some_and(|live| live.straight_line && live.straight_line_locked)
        );
        assert!(app.view.straighten_candidate_since_s.is_none());

        // Drag the locked straight line's endpoint back up-left and hold again past line_delay_s.
        let mut adjust_events = Vec::new();
        for step in 1..=8 {
            let t = f64::from(step) / 8.0;
            adjust_events.push(egui::Event::PointerMoved(to_screen(
                320.0 - 50.0 * t,
                260.0 - 60.0 * t,
            )));
        }
        run_editor_frame_with_hooks(&ctx, &mut app, 1.85, adjust_events)
            .drop_without_applying_deltas();
        assert!(app.view.straighten_candidate_since_s.is_none());
        run_editor_frame_with_hooks(&ctx, &mut app, 2.75, Vec::new())
            .drop_without_applying_deltas();
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            2.80,
            vec![egui::Event::PointerButton {
                pos: adjusted_end,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        )
        .drop_without_applying_deltas();

        assert!(app.session.doc.shapes.is_empty());
        assert_eq!(app.session.doc.strokes.len(), 1);
        let committed = &app.session.doc.strokes[0].smoothed_points;
        let expected_start = xf.to_page(Point::new(f64::from(start.x), f64::from(start.y)));
        let expected_end = xf.to_page(Point::new(
            f64::from(adjusted_end.x),
            f64::from(adjusted_end.y),
        ));
        let chord = expected_start.distance(expected_end);
        for sample in committed.iter() {
            let cross = ((sample.x - expected_start.x) * (expected_end.y - expected_start.y)
                - (sample.y - expected_start.y) * (expected_end.x - expected_start.x))
                .abs();
            assert!(
                cross / chord < 0.5,
                "straight line bent after second hold at ({}, {})",
                sample.x,
                sample.y
            );
        }
    }

    #[test]
    fn finishing_shape_insert_switches_to_select_and_opens_shape_editing() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        app.session
            .execute("tool.select", &serde_json::json!({ "tool": "BallPen" }))
            .unwrap();
        app.view.shape_insert_mode = true;
        app.view.selected_shape_kind = ShapeKind::Rectangle;

        let xf = page_affine(&app);
        let to_scr = |x: f64, y: f64| {
            let s = xf.to_screen(Point::new(x, y));
            pos2(s.x as f32, s.y as f32)
        };

        // 1. Clicking without dragging (< 1 pt) must not insert or exit shape insert mode.
        let tap = to_scr(200.0, 200.0);
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.016,
            vec![
                egui::Event::PointerMoved(tap),
                egui::Event::PointerButton {
                    pos: tap,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerButton {
                    pos: tap,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        )
        .drop_without_applying_deltas();
        assert!(app.session.doc.shapes.is_empty());
        assert!(app.view.shape_insert_mode);
        assert_eq!(app.session.active_tool, ToolKind::Pen(PenKind::BallPen));

        // 2. Dragging out a rectangle inserts Shape(0), switches to Select, and selects it.
        let p0 = to_scr(160.0, 180.0);
        let p1 = to_scr(320.0, 280.0);
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.032,
            vec![
                egui::Event::PointerMoved(p0),
                egui::Event::PointerButton {
                    pos: p0,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerMoved(p1),
                egui::Event::PointerButton {
                    pos: p1,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        )
        .drop_without_applying_deltas();

        assert_eq!(app.session.doc.shapes.len(), 1);
        assert!(!app.view.shape_insert_mode);
        assert_eq!(app.session.active_tool, ToolKind::Select);
        assert_eq!(app.view.selected_object, Some(SelectedObject::Shape(0)));
        assert_eq!(app.view.selected_objects, vec![SelectedObject::Shape(0)]);

        // Selection resize handles are immediately interactive on the newly inserted shape.
        let painter = ctx.layer_painter(egui::LayerId::background());
        let bounds = selected_objects_bounds(&app, &painter, page_affine(&app)).unwrap();
        let right_mid = non_text_side_handles(bounds)[1].0;
        let resized_right = pos2(right_mid.x + 40.0 * app.view.zoom, right_mid.y);
        let x2_before = app.session.doc.shapes[0].x2;
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.048,
            vec![
                egui::Event::PointerMoved(right_mid),
                egui::Event::PointerButton {
                    pos: right_mid,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerMoved(resized_right),
                egui::Event::PointerButton {
                    pos: resized_right,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        )
        .drop_without_applying_deltas();
        assert!(
            app.session.doc.shapes[0].x2 > x2_before + 20.0,
            "expected immediate handle resize on newly inserted shape"
        );

        // 3. Re-entering Shapes and drawing a second shape via touch selects Shape(1).
        app.view.shape_insert_mode = true;
        app.view.selected_shape_kind = ShapeKind::Ellipse;
        app.view.clear_selection();
        let dev = egui::TouchDeviceId(0);
        let pen_touch = egui::TouchId(9);
        let t0 = to_scr(420.0, 200.0);
        let t1 = to_scr(520.0, 300.0);
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.064,
            vec![
                egui::Event::Touch {
                    device_id: dev,
                    id: pen_touch,
                    phase: egui::TouchPhase::Start,
                    pos: t0,
                    force: Some(0.5),
                },
                egui::Event::Touch {
                    device_id: dev,
                    id: pen_touch,
                    phase: egui::TouchPhase::Move,
                    pos: t1,
                    force: Some(0.5),
                },
                egui::Event::Touch {
                    device_id: dev,
                    id: pen_touch,
                    phase: egui::TouchPhase::End,
                    pos: t1,
                    force: Some(0.5),
                },
            ],
        )
        .drop_without_applying_deltas();

        assert_eq!(app.session.doc.shapes.len(), 2);
        assert_eq!(app.session.doc.shapes[1].kind, ShapeKind::Ellipse);
        assert!(!app.view.shape_insert_mode);
        assert_eq!(app.session.active_tool, ToolKind::Select);
        assert_eq!(app.view.selected_object, Some(SelectedObject::Shape(1)));
        assert_eq!(app.view.selected_objects, vec![SelectedObject::Shape(1)]);
    }

    #[test]
    fn shape_fill_line_styles_and_concave_polygon_render_without_panics() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        app.view.shape_fill_enabled = true;
        app.view.shape_fill_color =
            Some(papercraft_color::Color::from_rgba8(0x28, 0x66, 0xE8, 115));
        app.view.shape_line_style = papercraft_doc::ShapeLineStyle::Dashed;
        let star_pts: Vec<Point> = (0..10)
            .map(|i| {
                let r = if i % 2 == 0 { 52.0 } else { 22.0 };
                let a = -std::f64::consts::FRAC_PI_2 + std::f64::consts::TAU * (i as f64 / 10.0);
                Point::new(256.0 + r * a.cos(), 256.0 + r * a.sin())
            })
            .collect();
        app.session
            .execute(
                "shape.insert",
                &serde_json::json!({
                    "kind": "Polygon",
                    "x1": 204.0,
                    "y1": 204.0,
                    "x2": 308.0,
                    "y2": 308.0,
                    "points": star_pts,
                }),
            )
            .unwrap();
        app.view.selected_objects = vec![SelectedObject::Shape(0)];
        assert_eq!(app.session.doc.shapes.len(), 1);
        assert_eq!(app.session.doc.shapes[0].kind, ShapeKind::Polygon);

        app.session
            .execute(
                "shape.update",
                &serde_json::json!({
                    "index": 0,
                    "fill_color": papercraft_color::Color::from_rgba8(0x38, 0xBD, 0xF8, 128),
                    "line_style": "Dashed",
                }),
            )
            .unwrap();
        let out = run_editor_frame_with_hooks(&ctx, &mut app, 0.25, Vec::new());
        assert!(!out.shapes.is_empty());
        out.drop_without_applying_deltas();
    }

    #[test]
    fn copy_cut_paste_and_duplicate_work_across_pages_and_notebooks() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        app.session
            .execute(
                "shape.insert",
                &serde_json::json!({
                    "kind": "Rectangle",
                    "x1": 100.0,
                    "y1": 100.0,
                    "x2": 220.0,
                    "y2": 180.0,
                    "line_style": "Dotted",
                }),
            )
            .unwrap();
        app.session
            .execute(
                "text.insert",
                &serde_json::json!({
                    "text": "Shared note",
                    "x": 110.0,
                    "y": 210.0,
                    "alignment": "Center",
                }),
            )
            .unwrap();
        crate::activate_select_tool(&mut app);
        app.view.selected_objects = vec![SelectedObject::Shape(0), SelectedObject::Text(0)];

        assert!(crate::duplicate_selection(&mut app));
        assert_eq!(app.session.doc.shapes.len(), 2);
        assert_eq!(app.session.doc.texts.len(), 2);

        app.view.selected_objects = vec![SelectedObject::Shape(0), SelectedObject::Text(0)];
        assert!(crate::copy_selection(&mut app, Some(&ctx), false));

        // Paste onto newly added page 2.
        app.session
            .execute("page.add", &serde_json::json!({}))
            .unwrap();
        app.session
            .execute("page.select", &serde_json::json!({ "index": 1 }))
            .unwrap();
        assert!(crate::trigger_paste_on_page(&mut app, &[]));
        assert_eq!(app.session.doc.shapes.len(), 1);
        assert_eq!(app.session.doc.texts.len(), 1);
        assert_eq!(
            app.session.doc.shapes[0].line_style,
            papercraft_doc::ShapeLineStyle::Dotted
        );

        // Paste onto a second notebook.
        app.session
            .execute(
                "notebook.create",
                &serde_json::json!({ "title": "Target NB" }),
            )
            .unwrap();
        assert!(crate::trigger_paste_on_page(&mut app, &[]));
        assert_eq!(app.session.doc.shapes.len(), 1);
        assert_eq!(app.session.doc.texts.len(), 1);
        assert_eq!(app.session.doc.texts[0].text, "Shared note");
        assert_eq!(app.session.doc.texts[0].alignment, TextAlignment::Center);

        // Cut removes selection from active page while preserving clipboard.
        app.view.selected_objects = vec![SelectedObject::Shape(0)];
        assert!(crate::copy_selection(&mut app, Some(&ctx), true));
        assert!(app.session.doc.shapes.is_empty());
        assert!(app.session.clipboard.is_some());
    }

    #[test]
    fn rich_text_spans_alignment_and_checkbox_click_toggle() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        crate::activate_select_tool(&mut app);
        app.session
            .execute(
                "text.insert",
                &serde_json::json!({
                    "text": "[ ] Buy milk\n- Bread",
                    "x": 160.0,
                    "y": 160.0,
                    "size": 24.0,
                    "spans": [
                        { "start": 4, "end": 12, "bold": true, "italic": false, "underline": true }
                    ]
                }),
            )
            .unwrap();

        // Warm frame so fonts are installed and checkbox rects can be hit-tested.
        let out = run_editor_frame_with_hooks(&ctx, &mut app, 0.25, Vec::new());
        out.drop_without_applying_deltas();

        let xf = page_affine(&app);
        let item = app.session.doc.texts[0].as_ref().sanitized();
        let doc_width = app.session.doc.width;
        let zoom = app.view.zoom;
        let measure_prefix_rect = |target: &TextItem, time: f64| -> Rect {
            let mut found = None;
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0))),
                time: Some(time),
                ..Default::default()
            };
            let measure = ctx.run_ui(raw, |ui| {
                let painter = ui.painter();
                let galley =
                    layout_text_item_galley(painter, doc_width, target, zoom, Color32::BLACK, None);
                let rects = collect_list_prefix_rects(&galley, &target.text);
                if let Some((_, _, r)) = rects.first() {
                    found = Some(*r);
                }
            });
            measure.drop_without_applying_deltas();
            found.expect("expected rendered checkbox prefix rect")
        };
        let r_before = measure_prefix_rect(&item, 0.30);
        let origin_s = xf.to_screen(Point::new(item.x, item.y));
        let origin = pos2(origin_s.x as f32, origin_s.y as f32);
        let checkbox_click = origin + r_before.center().to_vec2();

        let out = run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.35,
            vec![
                egui::Event::PointerMoved(checkbox_click),
                egui::Event::PointerButton {
                    pos: checkbox_click,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerButton {
                    pos: checkbox_click,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        out.drop_without_applying_deltas();
        assert_eq!(app.session.doc.texts[0].text, "[x] Buy milk\n- Bread");

        let checked_item = app.session.doc.texts[0].as_ref().sanitized();
        let r_after = measure_prefix_rect(&checked_item, 0.40);
        assert!(
            (r_after.center().x - r_before.center().x).abs() < 1e-4
                && (r_after.width() - r_before.width()).abs() < 1e-4,
            "checkbox prefix rect must not shift horizontally when toggled: before={r_before:?}, after={r_after:?}"
        );
    }

    fn collect_popover_text_and_label(
        shapes: &[egui::epaint::ClippedShape],
        find_label: &str,
    ) -> (String, Option<Pos2>) {
        fn visit(
            s: &egui::Shape,
            buf: &mut String,
            find_label: &str,
            found_pos: &mut Option<Pos2>,
        ) {
            match s {
                egui::Shape::Text(t) => {
                    let txt = t.galley.text();
                    buf.push_str(txt);
                    buf.push('\n');
                    if txt == find_label {
                        *found_pos = Some(t.pos + t.galley.size() * 0.5);
                    }
                }
                egui::Shape::Vec(v) => v.iter().for_each(|c| visit(c, buf, find_label, found_pos)),
                _ => {}
            }
        }

        let mut rendered = String::new();
        let mut found_pos = None;
        for clipped in shapes {
            visit(&clipped.shape, &mut rendered, find_label, &mut found_pos);
        }
        (rendered, found_pos)
    }

    #[test]
    fn elements_popover_renders_stamps_starter_and_saves_deletes_user_sticker() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        app.view.elements_popover_open = true;
        // Frame 0 initializes egui::Area state; frame 1 paints the popover layer.
        let warmup = run_editor_frame_with_hooks(&ctx, &mut app, 0.20, Vec::new());
        warmup.drop_without_applying_deltas();
        let out = run_editor_frame_with_hooks(&ctx, &mut app, 0.25, Vec::new());
        let (rendered, my_tab_pos) = collect_popover_text_and_label(&out.shapes, "My Stickers (0)");
        out.drop_without_applying_deltas();
        let expected_presets = format!(
            "App Presets ({})",
            papercraft_doc::SavedElement::built_ins().len()
        );
        assert!(rendered.contains("Stickers & Elements"), "got:\n{rendered}");
        assert!(rendered.contains(&expected_presets), "got:\n{rendered}");
        assert!(rendered.contains("My Stickers (0)"), "got:\n{rendered}");
        assert!(rendered.contains("Reminder"), "got:\n{rendered}");
        assert!(rendered.contains("Idea Bulb"), "got:\n{rendered}");
        assert!(rendered.contains("Gold Star"), "got:\n{rendered}");

        // Click the My Stickers switch segment and confirm the popover stays open and switches tabs.
        let tab_pos = my_tab_pos.expect("expected My Stickers tab label position");
        let click_out = run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.28,
            vec![
                egui::Event::PointerMoved(tab_pos),
                egui::Event::PointerButton {
                    pos: tab_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerButton {
                    pos: tab_pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        click_out.drop_without_applying_deltas();
        assert!(app.view.elements_popover_open);
        assert_eq!(app.view.stickers_tab, crate::StickersTab::Saved);
        app.view.stickers_tab = crate::StickersTab::Starter;

        let val = app
            .session
            .execute(
                "element.place",
                &serde_json::json!({ "id": "builtin_study_cat" }),
            )
            .unwrap();
        crate::select_stamped_result(&mut app, &val);
        assert!(!app.session.doc.images.is_empty());

        let targets = crate::toolbar::selected_targets_json(&app.view.selected_objects);
        app.session
            .execute(
                "element.folderCreate",
                &serde_json::json!({ "path": "Study Icons" }),
            )
            .unwrap();
        let saved = app
            .session
            .execute(
                "element.save",
                &serde_json::json!({ "targets": targets, "folder_path": "Study Icons" }),
            )
            .unwrap();
        let saved_id = saved["element"]["id"].as_str().unwrap().to_string();
        assert!(!saved_id.is_empty());
        assert_eq!(app.session.prefs.saved_elements.len(), 1);
        assert!(app.session.prefs.saved_elements[0].name.is_empty());
        let images_before_delete = app.session.doc.images.len();

        // Switch to the My Stickers tab and confirm grouped collection divider + nameless custom card render.
        app.view.stickers_tab = crate::StickersTab::Saved;
        app.view.sticker_folder_filter = crate::StickerFolderFilter::All;
        app.view.elements_popover_open = true;
        let out2 = run_editor_frame_with_hooks(&ctx, &mut app, 0.35, Vec::new());
        let (rendered2, header_pos) = collect_popover_text_and_label(&out2.shapes, "Study Icons");
        let study_header_pos =
            header_pos.expect("expected Study Icons group divider header in All stickers view");
        fn find_card_rect_below(s: &egui::Shape, min_y: f32) -> Option<Rect> {
            match s {
                egui::Shape::Rect(r)
                    if (80.0..=190.0).contains(&r.rect.width())
                        && (r.rect.height() - 108.0).abs() <= 0.5
                        && r.rect.top() >= min_y =>
                {
                    Some(r.rect)
                }
                egui::Shape::Vec(v) => v.iter().find_map(|c| find_card_rect_below(c, min_y)),
                _ => None,
            }
        }
        let card_rect = out2
            .shapes
            .iter()
            .find_map(|c| find_card_rect_below(&c.shape, study_header_pos.y))
            .expect("expected responsive sticker card rect below Study Icons group divider");
        out2.drop_without_applying_deltas();
        assert!(rendered2.contains("My Stickers (1)"), "got:\n{rendered2}");
        assert!(rendered2.contains("Study Icons"), "got:\n{rendered2}");
        assert!(
            !rendered2.contains("Import Image") && !rendered2.contains("Image adds one sticker"),
            "sticker image import UI should be removed:\n{rendered2}"
        );
        assert!(
            !rendered2.contains("Save current selection") && !rendered2.contains("Save Selection"),
            "inline selection save UI should not render inside My Stickers:\n{rendered2}"
        );
        assert!(
            !rendered2.contains("Idea Bulb"),
            "starter presets should stay hidden on My Stickers tab:\n{rendered2}"
        );

        // Click the minimalist delete icon on the saved card: deletes without placing onto page.
        let del_center = pos2(card_rect.right() - 14.0, card_rect.top() + 14.0);
        let del_out = run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.40,
            vec![
                egui::Event::PointerMoved(del_center),
                egui::Event::PointerButton {
                    pos: del_center,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerButton {
                    pos: del_center,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        del_out.drop_without_applying_deltas();
        assert!(app.session.prefs.saved_elements.is_empty());
        assert_eq!(app.session.doc.images.len(), images_before_delete);

        // With no custom stickers left, My Stickers tab renders the empty-state guidance.
        app.view.elements_popover_open = true;
        let out3 = run_editor_frame_with_hooks(&ctx, &mut app, 0.45, Vec::new());
        let (rendered3, _) = collect_popover_text_and_label(&out3.shapes, "");
        out3.drop_without_applying_deltas();
        assert!(
            rendered3.contains("No custom stickers yet."),
            "got:\n{rendered3}"
        );
        assert!(
            rendered3.contains("Save as Sticker"),
            "expected updated Save as Sticker guidance, got:\n{rendered3}"
        );
        assert!(
            !rendered3.contains("Save Selection"),
            "unexpected inline Save Selection in empty state:\n{rendered3}"
        );
    }

    #[test]
    fn laser_pointer_draws_glow_trail_and_expires_without_modifying_doc() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        let rev_before = app.session.revision;
        app.session
            .execute(
                "tool.select",
                &serde_json::json!({ "tool": "LaserPointer" }),
            )
            .unwrap();
        let xf = page_affine(&app);
        let a = xf.to_screen(Point::new(140.0, 140.0));
        let b = xf.to_screen(Point::new(260.0, 220.0));
        let sa = pos2(a.x as f32, a.y as f32);
        let sb = pos2(b.x as f32, b.y as f32);

        let out = run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            1.0,
            vec![
                egui::Event::PointerMoved(sa),
                egui::Event::PointerButton {
                    pos: sa,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerMoved(sb),
                egui::Event::PointerButton {
                    pos: sb,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        out.drop_without_applying_deltas();
        assert!(!app.view.laser_points.is_empty());

        let out = run_editor_frame_with_hooks(&ctx, &mut app, 4.0, Vec::new());
        out.drop_without_applying_deltas();
        assert!(app.view.laser_points.is_empty());
        assert!(app.session.doc.strokes.is_empty());
        assert!(app.session.doc.shapes.is_empty());
        assert!(!app.session.history.can_undo());
        assert_eq!(app.session.revision, rev_before);
    }

    #[test]
    fn laser_pointer_renders_continuous_ribbon_mesh_without_line_segments() {
        fn collect_meshes_info(shape: &egui::Shape, out: &mut Vec<(usize, usize)>) {
            match shape {
                egui::Shape::Mesh(m) => {
                    assert_eq!(m.indices.len() % 3, 0);
                    for &idx in &m.indices {
                        assert!((idx as usize) < m.vertices.len());
                    }
                    for v in &m.vertices {
                        assert!(v.pos.x.is_finite() && v.pos.y.is_finite());
                    }
                    out.push((m.vertices.len(), m.indices.len()));
                }
                egui::Shape::Vec(shapes) => {
                    for s in shapes {
                        collect_meshes_info(s, out);
                    }
                }
                _ => {}
            }
        }

        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        app.session
            .execute(
                "tool.select",
                &serde_json::json!({ "tool": "LaserPointer" }),
            )
            .unwrap();

        let base_out = run_editor_frame_with_hooks(&ctx, &mut app, 0.5, Vec::new());
        let mut base_lines = Vec::new();
        let mut base_meshes = Vec::new();
        for cs in &base_out.shapes {
            collect_line_segments(&cs.shape, &mut base_lines);
            collect_meshes_info(&cs.shape, &mut base_meshes);
        }
        base_out.drop_without_applying_deltas();

        // Draw a curved multi-point laser stroke + a second disconnected stroke.
        let xf = page_affine(&app);
        let to_pos = |px: f64, py: f64| {
            let s = xf.to_screen(Point::new(px, py));
            pos2(s.x as f32, s.y as f32)
        };
        let mut events = vec![
            egui::Event::PointerMoved(to_pos(120.0, 140.0)),
            egui::Event::PointerButton {
                pos: to_pos(120.0, 140.0),
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ];
        for step in 1..=12 {
            let t = f64::from(step) / 12.0;
            let px = 120.0 + 180.0 * t;
            let py = 140.0 + (t * std::f64::consts::PI).sin() * 55.0;
            events.push(egui::Event::PointerMoved(to_pos(px, py)));
        }
        events.push(egui::Event::PointerButton {
            pos: to_pos(300.0, 140.0),
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        });
        events.push(egui::Event::PointerButton {
            pos: to_pos(150.0, 260.0),
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        });
        events.push(egui::Event::PointerMoved(to_pos(260.0, 290.0)));
        events.push(egui::Event::PointerButton {
            pos: to_pos(260.0, 290.0),
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        });

        let trail_out = run_editor_frame_with_hooks(&ctx, &mut app, 1.0, events);
        let mut trail_lines = Vec::new();
        let mut trail_meshes = Vec::new();
        for cs in &trail_out.shapes {
            collect_line_segments(&cs.shape, &mut trail_lines);
            collect_meshes_info(&cs.shape, &mut trail_meshes);
        }
        trail_out.drop_without_applying_deltas();

        assert_eq!(
            trail_lines.len(),
            base_lines.len(),
            "laser trail must not emit segmented line_segment primitives"
        );
        assert!(
            trail_meshes.len() > base_meshes.len(),
            "expected continuous laser ribbon mesh(es)"
        );

        // Verify smoothing helper filters non-finite coordinates and preserves run endpoints.
        let run = vec![
            crate::LaserPoint {
                x: 100.0,
                y: 100.0,
                time_s: 0.9,
                stroke_break: true,
            },
            crate::LaserPoint {
                x: f64::NAN,
                y: 110.0,
                time_s: 0.92,
                stroke_break: false,
            },
            crate::LaserPoint {
                x: 130.0,
                y: 125.0,
                time_s: 0.95,
                stroke_break: false,
            },
            crate::LaserPoint {
                x: 180.0,
                y: 115.0,
                time_s: 1.0,
                stroke_break: false,
            },
        ];
        let smoothed = smooth_laser_run(&run, Affine2::IDENTITY, 1.0, 2.2);
        assert!(smoothed.len() > 3);
        assert_eq!(smoothed.first().unwrap().point(), Point::new(100.0, 100.0));
        assert_eq!(smoothed.last().unwrap().point(), Point::new(180.0, 115.0));
        assert!(smoothed.iter().all(|s| s.point().is_finite()));
    }

    #[test]
    fn inline_text_editor_clips_to_canvas_viewport_and_aligns_without_clamping_to_zero() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        app.view.pages_sidebar_open = true;
        app.view.text_insert_mode = true;
        run_editor_frame_with_hooks(&ctx, &mut app, 0.02, Vec::new())
            .drop_without_applying_deltas();

        // Zoom in to 181% around canvas center and click inside the visible page.
        let mut xf = page_affine(&app);
        xf.zoom_around(
            Point::new(780.0, 400.0),
            1.81 / f64::from(app.view.zoom),
            0.15,
            6.0,
        );
        app.view.zoom = xf.scale as f32;
        app.view.pan = [xf.offset_x, xf.offset_y];
        app.session.zoom = app.view.zoom;
        run_editor_frame_with_hooks(&ctx, &mut app, 0.04, Vec::new())
            .drop_without_applying_deltas();

        let click_pos = pos2(700.0, 300.0);
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.06,
            vec![
                egui::Event::PointerMoved(click_pos),
                egui::Event::PointerButton {
                    pos: click_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerButton {
                    pos: click_pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        )
        .drop_without_applying_deltas();
        assert!(app.view.text_editing);

        let sample = "3rdfwqfdqwdqw_visible_tail_extension_beyond_sidebar";
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.08,
            vec![egui::Event::Text(sample.to_string())],
        )
        .drop_without_applying_deltas();

        // Pan viewport right by 800px (so page origin shifts far left, x < 0 behind sidebar).
        app.view.pan[0] -= 800.0;
        let xf_panned = page_affine(&app);
        let expected_x = xf_panned
            .to_screen(Point::new(
                app.view.text_insert_position[0],
                app.view.text_insert_position[1],
            ))
            .x as f32;
        assert!(
            expected_x < 0.0,
            "expected panned text x < 0, got {expected_x}"
        );

        let out = run_editor_frame_with_hooks(&ctx, &mut app, 0.10, Vec::new());
        let mut found: Vec<(Pos2, Rect)> = Vec::new();
        fn visit_clipped(
            shape: &egui::Shape,
            clip: Rect,
            needle: &str,
            out: &mut Vec<(Pos2, Rect)>,
        ) {
            match shape {
                egui::Shape::Text(t) if t.galley.text().contains(needle) => {
                    out.push((t.pos, clip));
                }
                egui::Shape::Vec(v) => v.iter().for_each(|c| visit_clipped(c, clip, needle, out)),
                _ => {}
            }
        }
        for cs in &out.shapes {
            visit_clipped(&cs.shape, cs.clip_rect, sample, &mut found);
        }
        out.drop_without_applying_deltas();

        assert!(!found.is_empty(), "expected inline editor text shape");
        for (pos, clip) in found {
            assert!(
                (pos.x - expected_x).abs() < 2.0,
                "editor text x={:.1} drifted from true page coordinate expected_x={:.1}",
                pos.x,
                expected_x
            );
            assert!(
                clip.left() >= 150.0,
                "inline editor clip_rect.left()={:.1} overflowed into left sidebar",
                clip.left()
            );
        }

        // Center alignment without explicit max_width must match live and committed layout widths.
        app.view.pan = [40.0, 24.0];
        app.view.zoom = 1.0;
        app.session.zoom = 1.0;
        app.view.text_alignment_draft = TextAlignment::Center;
        app.view.text_max_width_draft = None;
        let out_center_live = run_editor_frame_with_hooks(&ctx, &mut app, 0.12, Vec::new());
        fn find_rect(shapes: &[egui::epaint::ClippedShape], needle: &str) -> Option<Rect> {
            fn visit(shape: &egui::Shape, needle: &str) -> Option<Rect> {
                match shape {
                    egui::Shape::Text(t) if t.galley.text().contains(needle) => {
                        Some(t.galley.rect.translate(t.pos.to_vec2()))
                    }
                    egui::Shape::Vec(v) => v.iter().find_map(|c| visit(c, needle)),
                    _ => None,
                }
            }
            shapes.iter().find_map(|cs| visit(&cs.shape, needle))
        }
        let live_center_rect = find_rect(&out_center_live.shapes, sample);
        out_center_live.drop_without_applying_deltas();
        commit_inline_text(&mut app);
        let out_center_committed = run_editor_frame_with_hooks(&ctx, &mut app, 0.14, Vec::new());
        let committed_center_rect = find_rect(&out_center_committed.shapes, sample);
        out_center_committed.drop_without_applying_deltas();
        let live_r = live_center_rect.expect("live center rect");
        let com_r = committed_center_rect.expect("committed center rect");
        assert!(
            (live_r.left() - com_r.left()).abs() < 2.0
                && (live_r.width() - com_r.width()).abs() < 2.0,
            "Center alignment jumped between live {live_r:?} and committed {com_r:?}"
        );
    }

    #[test]
    fn bold_monospace_uses_fixed_advance_distinct_from_bold_sans() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        app.install_rich_fonts_if_needed(&ctx);

        let measure_width = |font: TextFont, sample: &str| -> f32 {
            let mut item = TextItem {
                text: sample.to_string(),
                size: 24.0,
                font,
                ..TextItem::default()
            };
            item.toggle_span_style(0, sample.len(), TextStyleAttr::Bold);
            let mut width = 0.0_f32;
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(800.0, 200.0))),
                ..Default::default()
            };
            ctx.run_ui(raw, |ui| {
                let g = layout_text_item_galley(
                    ui.painter(),
                    app.session.doc.width,
                    &item,
                    1.0,
                    Color32::BLACK,
                    None,
                );
                width = g.size().x;
            })
            .drop_without_applying_deltas();
            width
        };

        let sans_i = measure_width(TextFont::Sans, "iiiiii");
        let sans_m = measure_width(TextFont::Sans, "mmmmmm");
        let mono_i = measure_width(TextFont::Monospace, "iiiiii");
        let mono_m = measure_width(TextFont::Monospace, "mmmmmm");

        assert!(
            sans_m > sans_i * 1.4,
            "expected proportional Bold Sans to vary in width (i={sans_i}, m={sans_m})"
        );
        assert!(
            (mono_m - mono_i).abs() <= 0.5,
            "expected Bold Monospace to have fixed glyph advance (i={mono_i}, m={mono_m})"
        );
        assert!(
            (mono_i - sans_i).abs() > 10.0,
            "expected Bold Monospace to differ visually from Bold Sans"
        );
    }

    #[test]
    fn inline_text_selection_persists_across_toolbar_controls_and_styles_spans_and_whole_boxes() {
        fn find_label_center(shapes: &[egui::epaint::ClippedShape], exact: &str) -> Option<Pos2> {
            fn visit(shape: &egui::Shape, exact: &str) -> Option<Pos2> {
                match shape {
                    egui::Shape::Text(t) if t.galley.text() == exact => {
                        Some(t.pos + t.galley.size() * 0.5)
                    }
                    egui::Shape::Text(t) if t.galley.text().contains(exact) => {
                        Some(t.pos + t.galley.size() * 0.5)
                    }
                    egui::Shape::Vec(v) => v.iter().find_map(|c| visit(c, exact)),
                    _ => None,
                }
            }
            shapes.iter().find_map(|cs| visit(&cs.shape, exact))
        }
        fn find_galley_rect(shapes: &[egui::epaint::ClippedShape], needle: &str) -> Option<Rect> {
            fn visit(shape: &egui::Shape, needle: &str) -> Option<Rect> {
                match shape {
                    egui::Shape::Text(t) if t.galley.text().contains(needle) => {
                        Some(Rect::from_min_size(t.pos, t.galley.size()))
                    }
                    egui::Shape::Vec(v) => v.iter().find_map(|c| visit(c, needle)),
                    _ => None,
                }
            }
            shapes.iter().find_map(|cs| visit(&cs.shape, needle))
        }

        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        app.view.text_insert_mode = true;
        run_editor_frame_with_hooks(&ctx, &mut app, 0.02, Vec::new())
            .drop_without_applying_deltas();

        let xf = page_affine(&app);
        let p_sc = xf.to_screen(Point::new(150.0, 220.0));
        let cp = pos2(p_sc.x as f32, p_sc.y as f32);
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.04,
            vec![
                egui::Event::PointerMoved(cp),
                egui::Event::PointerButton {
                    pos: cp,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerButton {
                    pos: cp,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        )
        .drop_without_applying_deltas();

        let out_typed = run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.06,
            vec![egui::Event::Text("hello world".to_string())],
        );
        let text_rect = find_galley_rect(&out_typed.shapes, "hello world").expect("draft galley");
        out_typed.drop_without_applying_deltas();

        // Drag-select "world" (second half of "hello world").
        let drag_start = pos2(text_rect.right() - 1.0, text_rect.center().y);
        let drag_end = pos2(
            text_rect.left() + text_rect.width() * 0.52,
            text_rect.center().y,
        );
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.08,
            vec![
                egui::Event::PointerMoved(drag_start),
                egui::Event::PointerButton {
                    pos: drag_start,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        )
        .drop_without_applying_deltas();
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.10,
            vec![egui::Event::PointerMoved(drag_end)],
        )
        .drop_without_applying_deltas();
        let out_sel = run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.12,
            vec![egui::Event::PointerButton {
                pos: drag_end,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        let sel_after_drag = app.view.text_selection_bytes.expect("drag selection");
        assert!(
            sel_after_drag[0] < sel_after_drag[1] && sel_after_drag[1] == "hello world".len(),
            "expected tail selection, got {sel_after_drag:?}"
        );
        let font_btn = find_label_center(&out_sel.shapes, "Sans").expect("Font dropdown");
        let size_btn = find_label_center(&out_sel.shapes, "24").expect("Size DragValue");
        out_sel.drop_without_applying_deltas();

        // 1. Open Font ComboBox popup (press frame -> release frame -> popup settle frame):
        // selection must stay intact while popup is open.
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.14,
            vec![
                egui::Event::PointerMoved(font_btn),
                egui::Event::PointerButton {
                    pos: font_btn,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        )
        .drop_without_applying_deltas();
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.15,
            vec![egui::Event::PointerButton {
                pos: font_btn,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        )
        .drop_without_applying_deltas();
        let out_open_font = run_editor_frame_with_hooks(&ctx, &mut app, 0.16, Vec::new());
        let mono_opt = find_label_center(&out_open_font.shapes, "Monospace");
        out_open_font.drop_without_applying_deltas();
        let mono_opt = mono_opt.expect("Monospace option in popup");
        assert_eq!(app.view.text_selection_bytes, Some(sel_after_drag));

        // Pick Monospace in popup -> applies only to selected span, preserves selection!
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.17,
            vec![
                egui::Event::PointerMoved(mono_opt),
                egui::Event::PointerButton {
                    pos: mono_opt,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        )
        .drop_without_applying_deltas();
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.18,
            vec![egui::Event::PointerButton {
                pos: mono_opt,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        )
        .drop_without_applying_deltas();
        assert_eq!(app.view.text_font_draft, TextFont::Sans);
        assert_eq!(app.view.text_selection_bytes, Some(sel_after_drag));
        let snap = TextItem {
            text: app.view.text_draft.clone(),
            font: app.view.text_font_draft,
            size: app.view.text_size_draft,
            color: app.view.text_color_draft,
            spans: app.view.text_spans_draft.clone(),
            ..TextItem::default()
        };
        assert_eq!(
            snap.effective_font_across(sel_after_drag[0], sel_after_drag[1]),
            Some(TextFont::Monospace)
        );
        assert_eq!(snap.effective_font_across(0, "hello world".len()), None);

        // 2. Click Size DragValue, type 40 + Enter -> changes selected span size only, keeps selection!
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.19,
            vec![
                egui::Event::PointerMoved(size_btn),
                egui::Event::PointerButton {
                    pos: size_btn,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        )
        .drop_without_applying_deltas();
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.20,
            vec![egui::Event::PointerButton {
                pos: size_btn,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        )
        .drop_without_applying_deltas();
        assert_eq!(app.view.text_selection_bytes, Some(sel_after_drag));
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.22,
            vec![
                egui::Event::Text("40".to_string()),
                egui::Event::Key {
                    key: egui::Key::Enter,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        )
        .drop_without_applying_deltas();
        assert_eq!(app.view.text_size_draft, 24.0);
        assert_eq!(app.view.text_selection_bytes, Some(sel_after_drag));

        // 3. Apply color to draft selection via toolbar helper & commit -> doc stores span overrides!
        let red = papercraft_color::Color::from_rgba8(220, 38, 38, 255);
        crate::toolbar::apply_draft_text_color(&mut app, red);
        commit_inline_text(&mut app);
        let item = &app.session.doc.texts[0];
        assert_eq!(item.font, TextFont::Sans);
        assert_eq!(item.size, 24.0);
        assert_eq!(
            item.effective_font_across(sel_after_drag[0], sel_after_drag[1]),
            Some(TextFont::Monospace)
        );
        assert_eq!(
            item.effective_size_across(sel_after_drag[0], sel_after_drag[1]),
            Some(40.0)
        );
        assert_eq!(
            item.effective_color_across(sel_after_drag[0], sel_after_drag[1]),
            Some(red)
        );

        // 4. Whole-box Select-mode update clears conflicting span overrides & toolbar shows Mixed before.
        let out_mixed = {
            app.view.text_insert_mode = false;
            app.session
                .execute("tool.select", &serde_json::json!({ "tool": "select" }))
                .unwrap();
            app.view.selected_object = Some(SelectedObject::Text(0));
            app.view.selected_objects = vec![SelectedObject::Text(0)];
            app.view.selected_text = Some(0);
            run_editor_frame_with_hooks(&ctx, &mut app, 0.22, Vec::new())
        };
        assert!(
            find_label_center(&out_mixed.shapes, "Mixed").is_some(),
            "expected Mixed font label when spans differ"
        );
        out_mixed.drop_without_applying_deltas();

        app.session
            .execute(
                "text.update",
                &serde_json::json!({ "index": 0, "font": TextFont::Monospace }),
            )
            .unwrap();
        let unified = &app.session.doc.texts[0];
        assert_eq!(
            unified.effective_font_across(0, unified.text.len()),
            Some(TextFont::Monospace)
        );
    }

    #[test]
    fn selected_stroke_renders_on_frame_circular_corner_pill_side_and_detached_rotation_handles() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        crate::activate_select_tool(&mut app);

        let mut next = (*app.session.doc).clone();
        let id = next.alloc_stroke_id();
        let samples = vec![
            StrokeSample::from_xy_pressure(180.0, 180.0, 0.7),
            StrokeSample::from_xy_pressure(280.0, 310.0, 0.75),
            StrokeSample::from_xy_pressure(210.0, 440.0, 0.7),
        ];
        next.strokes.push(std::sync::Arc::new(InkStroke::new(
            id,
            app.session.active_pen().clone(),
            samples.clone(),
            samples,
        )));
        next.sync_active_to_pages();
        app.session.doc = std::sync::Arc::new(next);
        set_selection(&mut app, vec![SelectedObject::Stroke(id)]);

        let out = run_editor_frame_with_hooks(&ctx, &mut app, 0.016, Vec::new());
        let mut rect_strokes = Vec::new();
        let mut circles = Vec::new();
        for cs in &out.shapes {
            collect_rect_strokes(&cs.shape, &mut rect_strokes);
            collect_circles(&cs.shape, &mut circles);
        }
        out.drop_without_applying_deltas();

        let xf = page_affine(&app);
        let painter = ctx.layer_painter(egui::LayerId::background());
        let bounds = selected_objects_bounds(&app, &painter, xf).expect("stroke bounds");
        let frame_rect = bounds.expand(SELECTION_FRAME_PAD);
        let accent = crate::theme::Tokens::for_theme(app.session.prefs.theme).accent;

        let expected_corners = [
            frame_rect.left_top(),
            frame_rect.right_top(),
            frame_rect.left_bottom(),
            frame_rect.right_bottom(),
        ];
        for (corner_center, expected) in non_text_corner_handles(bounds)
            .into_iter()
            .zip(expected_corners)
        {
            assert!(
                corner_center.distance(expected) < 0.5,
                "corner handle {corner_center:?} must sit on frame corner {expected:?}"
            );
            assert!(
                circles.iter().any(|c| {
                    c.stroke.color == accent
                        && (c.center - corner_center).length() < 1.0
                        && (c.radius - SELECTION_CORNER_HANDLE_RADIUS).abs() < 1.0
                }),
                "expected rendered circular corner handle at {corner_center:?}"
            );
        }

        for (side_center, side_size) in non_text_side_handles(bounds) {
            assert!(
                rect_strokes.iter().any(|r| {
                    r.stroke.color == accent
                        && (r.rect.center() - side_center).length() < 1.0
                        && (r.rect.width() - side_size.x).abs() < 1.5
                        && (r.rect.height() - side_size.y).abs() < 1.5
                }),
                "expected rendered capsule side handle at {side_center:?}"
            );
        }

        let rotate_pos = non_text_rotation_handle_center(bounds);
        assert!(rotate_pos.y > frame_rect.bottom() + SELECTION_ROTATE_HANDLE_RADIUS);
        assert!(
            circles.iter().any(|c| {
                c.stroke.color == accent
                    && (c.center - rotate_pos).length() < 1.0
                    && (c.radius - SELECTION_ROTATE_HANDLE_RADIUS).abs() < 1.0
            }),
            "expected rendered circular rotation button at {rotate_pos:?}"
        );
    }

    #[test]
    fn image_stretch_resets_to_pre_drag_aspect_when_ctrl_or_shift_held_mid_drag() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        crate::activate_select_tool(&mut app);

        let mut img = papercraft_doc::SavedElement::built_ins()
            .into_iter()
            .next()
            .and_then(|el| el.images.into_iter().next())
            .expect("built-in sticker image");
        img.x = 180.0;
        img.y = 200.0;
        img.width = 120.0;
        img.height = 120.0;
        let mut next = (*app.session.doc).clone();
        next.images.push(std::sync::Arc::new(img));
        next.sync_active_to_pages();
        app.session.doc = std::sync::Arc::new(next);
        set_selection(&mut app, vec![SelectedObject::Image(0)]);

        run_editor_frame_with_hooks(&ctx, &mut app, 0.016, Vec::new())
            .drop_without_applying_deltas();

        let painter = ctx.layer_painter(egui::LayerId::background());
        let b0 = selected_objects_bounds(&app, &painter, page_affine(&app)).unwrap();
        let corner = non_text_corner_handles(b0)[3];
        let stretched_pos = pos2(corner.x + 120.0, corner.y - 30.0);

        // 1. Start corner resize without modifier and stretch horizontally + squash vertically.
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.032,
            vec![
                egui::Event::PointerMoved(corner),
                egui::Event::PointerButton {
                    pos: corner,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerMoved(stretched_pos),
            ],
        )
        .drop_without_applying_deltas();
        let img_stretched = &app.session.doc.images[0];
        let stretched_ratio = img_stretched.width / img_stretched.height;
        assert!(
            stretched_ratio > 1.8,
            "expected horizontally stretched image, got ratio={stretched_ratio}"
        );

        // 2. Press Ctrl mid-drag (even without moving pointer): must snap back to 1:1 pre-stretch aspect!
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.048,
            vec![egui::Event::ModifiersChanged(egui::Modifiers::CTRL)],
        )
        .drop_without_applying_deltas();
        let img_ctrl = &app.session.doc.images[0];
        let ctrl_ratio = img_ctrl.width / img_ctrl.height;
        assert!(
            (ctrl_ratio - 1.0).abs() < 1e-3,
            "holding Ctrl mid-drag must restore pre-stretch 1:1 ratio, got {ctrl_ratio}"
        );
        assert!(
            (img_ctrl.x - 180.0).abs() < 1e-3 && (img_ctrl.y - 200.0).abs() < 1e-3,
            "top-left pivot must stay anchored at (180, 200), got ({}, {})",
            img_ctrl.x,
            img_ctrl.y
        );

        // 3. Move pointer while holding Ctrl -> stays locked at 1:1.
        let diag_pos = pos2(stretched_pos.x + 40.0, stretched_pos.y + 40.0);
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.064,
            vec![egui::Event::PointerMoved(diag_pos)],
        )
        .drop_without_applying_deltas();
        let img_ctrl_move = &app.session.doc.images[0];
        assert!(
            ((img_ctrl_move.width / img_ctrl_move.height) - 1.0).abs() < 1e-3,
            "moving with Ctrl held must keep pre-stretch 1:1 ratio"
        );

        // 4. Release Ctrl without moving pointer -> resumes free stretch at current pointer.
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.080,
            vec![egui::Event::ModifiersChanged(egui::Modifiers::NONE)],
        )
        .drop_without_applying_deltas();
        let img_released = &app.session.doc.images[0];
        assert!(
            (img_released.width / img_released.height) > 1.5,
            "releasing Ctrl mid-drag should resume free stretch"
        );

        // 5. Hold Shift mid-drag -> also snaps cleanly back to pre-stretch 1:1 ratio and commit.
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.096,
            vec![
                egui::Event::ModifiersChanged(egui::Modifiers::SHIFT),
                egui::Event::PointerButton {
                    pos: diag_pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::SHIFT,
                },
            ],
        )
        .drop_without_applying_deltas();
        let img_final = &app.session.doc.images[0];
        assert!(
            ((img_final.width / img_final.height) - 1.0).abs() < 1e-3,
            "Shift mid-drag must also restore pre-stretch 1:1 ratio"
        );
    }

    #[test]
    fn smart_selection_prefers_text_and_inner_content_over_enclosing_shapes_and_backdrops() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        crate::activate_select_tool(&mut app);

        const Y_OFF: f64 = 120.0;

        // Background image covering the cell area (bottom layer).
        let mut bg_img = papercraft_doc::SavedElement::built_ins()
            .into_iter()
            .next()
            .and_then(|el| el.images.into_iter().next())
            .expect("built-in sticker image");
        bg_img.x = 80.0;
        bg_img.y = 80.0 + Y_OFF;
        bg_img.width = 460.0;
        bg_img.height = 360.0;
        let mut next = (*app.session.doc).clone();
        next.images.push(std::sync::Arc::new(bg_img));
        next.sync_active_to_pages();
        app.session.doc = std::sync::Arc::new(next);

        // Unfilled rectangle (Shape 0) enclosing text "Weekly\nReview" (Text 0).
        app.session
            .execute(
                "shape.insert",
                &serde_json::json!({
                    "kind": "Rectangle",
                    "x1": 140.0,
                    "y1": 140.0 + Y_OFF,
                    "x2": 380.0,
                    "y2": 330.0 + Y_OFF,
                    "curve": 8.0,
                }),
            )
            .unwrap();
        app.session
            .execute(
                "text.insert",
                &serde_json::json!({
                    "text": "Weekly\nReview",
                    "x": 180.0,
                    "y": 175.0 + Y_OFF,
                    "size": 24.0,
                }),
            )
            .unwrap();

        // Wide highlighter stroke across the text (Highlighter must not mask the text).
        let hl_pen = PenSettings {
            kind: PenKind::Highlighter,
            size: 28.0,
            color: papercraft_color::Color::from_rgba8(250, 204, 21, 140),
            ..PenSettings::default()
        };
        let mut doc_mut = (*app.session.doc).clone();
        let hl_id = doc_mut.alloc_stroke_id();
        let hl_pts = vec![
            StrokeSample::from_xy_pressure(170.0, 195.0 + Y_OFF, 0.7),
            StrokeSample::from_xy_pressure(310.0, 195.0 + Y_OFF, 0.7),
        ];
        doc_mut.strokes.push(std::sync::Arc::new(InkStroke::new(
            hl_id,
            hl_pen,
            hl_pts.clone(),
            hl_pts,
        )));

        // Small ink stroke inside the rectangle below the text (clear of Text(0)'s rotate handle).
        let ink_id = doc_mut.alloc_stroke_id();
        let ink_pts = vec![
            StrokeSample::from_xy_pressure(285.0, 305.0 + Y_OFF, 0.7),
            StrokeSample::from_xy_pressure(360.0, 305.0 + Y_OFF, 0.7),
        ];
        doc_mut.strokes.push(std::sync::Arc::new(InkStroke::new(
            ink_id,
            app.session.active_pen().clone(),
            ink_pts.clone(),
            ink_pts,
        )));
        doc_mut.sync_active_to_pages();
        app.session.doc = std::sync::Arc::new(doc_mut);

        run_editor_frame_with_hooks(&ctx, &mut app, 0.016, Vec::new())
            .drop_without_applying_deltas();

        let xf = page_affine(&app);
        let to_scr = |x: f64, y: f64| {
            let s = xf.to_screen(Point::new(x, y));
            pos2(s.x as f32, s.y as f32)
        };
        let click = |ctx: &egui::Context, app: &mut PaperCraftApp, t: f64, p: Pos2| {
            let out = run_editor_frame_with_hooks(
                ctx,
                app,
                t,
                vec![
                    egui::Event::PointerMoved(p),
                    egui::Event::PointerButton {
                        pos: p,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                    egui::Event::PointerButton {
                        pos: p,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
            out.drop_without_applying_deltas();
        };

        // 1. Clicking on "Weekly" inside the unfilled rectangle & over highlighter & image selects Text(0).
        click(&ctx, &mut app, 0.032, to_scr(198.0, 190.0 + Y_OFF));
        assert_eq!(app.view.selected_object, Some(SelectedObject::Text(0)));

        // 2. Clicking on the highlighter outside the text selects Highlighter stroke.
        click(&ctx, &mut app, 0.048, to_scr(300.0, 195.0 + Y_OFF));
        assert_eq!(
            app.view.selected_object,
            Some(SelectedObject::Stroke(hl_id))
        );

        // 3. Clicking on the ink stroke inside the unfilled rectangle & over image selects Stroke(ink_id).
        click(&ctx, &mut app, 0.064, to_scr(325.0, 305.0 + Y_OFF));
        assert_eq!(
            app.view.selected_object,
            Some(SelectedObject::Stroke(ink_id))
        );

        // 4. Clicking on the rectangle's outline border selects Shape(0).
        click(&ctx, &mut app, 0.080, to_scr(220.0, 330.0 + Y_OFF));
        assert_eq!(app.view.selected_object, Some(SelectedObject::Shape(0)));

        // 5. Make the enclosing rectangle FILLED (translucent card) -> clicking "Weekly" STILL picks Text(0)!
        app.session
            .execute(
                "shape.update",
                &serde_json::json!({
                    "index": 0,
                    "fill_color": { "r": 0.2, "g": 0.7, "b": 0.4, "a": 0.25 },
                }),
            )
            .unwrap();
        click(&ctx, &mut app, 0.096, to_scr(198.0, 190.0 + Y_OFF));
        assert_eq!(app.view.selected_object, Some(SelectedObject::Text(0)));

        // 6. Clicking empty filled interior away from text/strokes selects the filled Shape(0).
        click(&ctx, &mut app, 0.112, to_scr(350.0, 255.0 + Y_OFF));
        assert_eq!(app.view.selected_object, Some(SelectedObject::Shape(0)));

        // 7. Double-clicking "Weekly" while Shape(0) is selected opens inline text editing for Text(0)!
        let text_pt = to_scr(198.0, 190.0 + Y_OFF);
        let mut send_btn = |t: f64, pressed: bool| {
            run_editor_frame_with_hooks(
                &ctx,
                &mut app,
                t,
                vec![
                    egui::Event::PointerMoved(text_pt),
                    egui::Event::PointerButton {
                        pos: text_pt,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            )
            .drop_without_applying_deltas();
        };
        send_btn(0.600, true);
        send_btn(0.616, false);
        send_btn(0.640, true);
        send_btn(0.656, false);
        assert!(
            app.view.text_editing && app.view.text_edit_index == Some(0),
            "double-clicking text inside filled shape must edit Text(0)"
        );
        commit_inline_text(&mut app);

        // 8. Smaller nested filled shape created BEFORE larger filled shape still wins when clicked inside!
        app.session
            .execute(
                "shape.insert",
                &serde_json::json!({
                    "kind": "Rectangle",
                    "x1": 430.0,
                    "y1": 160.0 + Y_OFF,
                    "x2": 480.0,
                    "y2": 210.0 + Y_OFF,
                    "fill_color": { "r": 0.9, "g": 0.3, "b": 0.3, "a": 0.8 },
                }),
            )
            .unwrap();
        app.session
            .execute(
                "shape.insert",
                &serde_json::json!({
                    "kind": "Rectangle",
                    "x1": 400.0,
                    "y1": 120.0 + Y_OFF,
                    "x2": 580.0,
                    "y2": 320.0 + Y_OFF,
                    "fill_color": { "r": 0.2, "g": 0.4, "b": 0.9, "a": 0.3 },
                }),
            )
            .unwrap();
        click(&ctx, &mut app, 1.100, to_scr(455.0, 185.0 + Y_OFF));
        assert_eq!(
            app.view.selected_object,
            Some(SelectedObject::Shape(1)),
            "smaller inner shape must win over larger overlapping outer shape created later"
        );

        // 9. Wide max_width text box yields its empty trailing whitespace to shapes inside that margin.
        app.session
            .execute(
                "text.insert",
                &serde_json::json!({
                    "text": "Hi",
                    "x": 100.0,
                    "y": 500.0 + Y_OFF,
                    "size": 24.0,
                    "max_width": 360.0,
                }),
            )
            .unwrap();
        app.session
            .execute(
                "shape.insert",
                &serde_json::json!({
                    "kind": "Rectangle",
                    "x1": 340.0,
                    "y1": 502.0 + Y_OFF,
                    "x2": 390.0,
                    "y2": 532.0 + Y_OFF,
                    "fill_color": { "r": 0.1, "g": 0.6, "b": 0.8, "a": 0.9 },
                }),
            )
            .unwrap();
        click(&ctx, &mut app, 1.500, to_scr(365.0, 517.0 + Y_OFF));
        assert_eq!(
            app.view.selected_object,
            Some(SelectedObject::Shape(3)),
            "small shape sitting inside empty trailing margin of wide text box must be selected"
        );
        click(&ctx, &mut app, 1.900, to_scr(108.0, 514.0 + Y_OFF));
        assert_eq!(
            app.view.selected_object,
            Some(SelectedObject::Text(1)),
            "clicking directly on text glyphs must select Text(1)"
        );
    }

    #[test]
    fn lasso_starts_inside_shapes_and_images_and_selects_crossed_or_inner_items_cleanly() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        crate::activate_select_tool(&mut app);
        app.view.freeform_lasso_mode = true;

        // Large background image + unfilled rectangle + inner text + crossing line.
        let mut bg_img = papercraft_doc::SavedElement::built_ins()
            .into_iter()
            .next()
            .and_then(|el| el.images.into_iter().next())
            .expect("built-in sticker image");
        bg_img.x = 60.0;
        bg_img.y = 60.0;
        bg_img.width = 520.0;
        bg_img.height = 420.0;
        let mut next = (*app.session.doc).clone();
        next.images.push(std::sync::Arc::new(bg_img));
        next.sync_active_to_pages();
        app.session.doc = std::sync::Arc::new(next);

        app.session
            .execute(
                "shape.insert",
                &serde_json::json!({
                    "kind": "Rectangle",
                    "x1": 100.0,
                    "y1": 100.0,
                    "x2": 420.0,
                    "y2": 360.0,
                }),
            )
            .unwrap();
        app.session
            .execute(
                "text.insert",
                &serde_json::json!({
                    "text": "Weekly\nReview",
                    "x": 180.0,
                    "y": 175.0,
                    "size": 24.0,
                }),
            )
            .unwrap();
        // Shape(1): a line far from center whose midpoint can be crossed by a lasso.
        app.session
            .execute(
                "shape.insert",
                &serde_json::json!({
                    "kind": "Line",
                    "x1": 450.0,
                    "y1": 120.0,
                    "x2": 450.0,
                    "y2": 420.0,
                }),
            )
            .unwrap();

        run_editor_frame_with_hooks(&ctx, &mut app, 0.016, Vec::new())
            .drop_without_applying_deltas();

        let xf = page_affine(&app);
        let to_scr = |x: f64, y: f64| {
            let s = xf.to_screen(Point::new(x, y));
            pos2(s.x as f32, s.y as f32)
        };
        let drag_lasso = |ctx: &egui::Context, app: &mut PaperCraftApp, t: f64, pts: &[Pos2]| {
            let mut events = vec![
                egui::Event::PointerMoved(pts[0]),
                egui::Event::PointerButton {
                    pos: pts[0],
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ];
            for &p in &pts[1..] {
                events.push(egui::Event::PointerMoved(p));
            }
            events.push(egui::Event::PointerButton {
                pos: pts[pts.len() - 1],
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            });
            run_editor_frame_with_hooks(ctx, app, t, events).drop_without_applying_deltas();
        };

        // 1. Even with Shape(0) (unfilled rectangle) ALREADY selected, starting a lasso INSIDE it
        //    around "Weekly Review" must draw a Lasso and select ONLY Text(0) (not Shape(0) or Image(0))!
        set_selection(&mut app, vec![SelectedObject::Shape(0)]);
        let inner_loop = [
            to_scr(160.0, 160.0),
            to_scr(300.0, 160.0),
            to_scr(300.0, 260.0),
            to_scr(160.0, 260.0),
            to_scr(160.0, 175.0),
        ];
        drag_lasso(&ctx, &mut app, 0.032, &inner_loop);
        assert_eq!(
            app.view.selected_objects,
            vec![SelectedObject::Text(0)],
            "lasso strictly inside outer rectangle & image must select only enclosed text"
        );
        // Ensure outer rectangle was NOT moved by dragging inside it in lasso mode.
        assert!((app.session.doc.shapes[0].x1 - 100.0).abs() < 1e-6);

        // 2. Single-click (no drag) in Lasso mode on Shape(0)'s border selects Shape(0).
        let border_pt = to_scr(100.0, 200.0);
        drag_lasso(&ctx, &mut app, 0.048, &[border_pt, border_pt]);
        assert_eq!(app.view.selected_objects, vec![SelectedObject::Shape(0)]);

        // 3. Lasso crossing only the middle of Line Shape(1) (without enclosing endpoints!) selects Shape(1).
        set_selection(&mut app, Vec::new());
        let line_cross_loop = [
            to_scr(430.0, 250.0),
            to_scr(470.0, 250.0),
            to_scr(470.0, 290.0),
            to_scr(430.0, 290.0),
            to_scr(430.0, 260.0),
        ];
        drag_lasso(&ctx, &mut app, 0.064, &line_cross_loop);
        assert_eq!(
            app.view.selected_objects,
            vec![SelectedObject::Shape(1)],
            "lasso crossing line segment between endpoints must select the line"
        );

        // 4. Box marquee strictly inside outer unfilled Shape(0) (without a backdrop image under
        //    the press point, which Box mode would directly grab) selects only Text(0), not Shape(0).
        let mut without_bg = (*app.session.doc).clone();
        without_bg.images.clear();
        without_bg.sync_active_to_pages();
        app.session.doc = std::sync::Arc::new(without_bg);
        app.view.freeform_lasso_mode = false;
        set_selection(&mut app, Vec::new());
        let box_start = to_scr(160.0, 160.0);
        let box_end = to_scr(300.0, 260.0);
        drag_lasso(&ctx, &mut app, 0.080, &[box_start, box_end]);
        assert_eq!(
            app.view.selected_objects,
            vec![SelectedObject::Text(0)],
            "box marquee inside unfilled outer rectangle must select only enclosed text"
        );
    }

    fn assert_no_duplicate_polygon_vertices(shape: &GeometricShape) {
        for (pts, closed) in shape.sanitized().path_segments() {
            for pair in pts.windows(2) {
                let d2 = (pair[0].x - pair[1].x).powi(2) + (pair[0].y - pair[1].y).powi(2);
                assert!(d2 > 1e-6, "duplicate consecutive polygon vertex: {pts:?}");
            }
            if closed && pts.len() >= 2 {
                let first = pts[0];
                let last = pts[pts.len() - 1];
                let d2 = (first.x - last.x).powi(2) + (first.y - last.y).powi(2);
                assert!(d2 > 1e-6, "duplicate closing polygon vertex: {pts:?}");
            }
        }
    }

    fn assert_cached_galleys_reused(
        app: &PaperCraftApp,
        expected: &[Option<*const egui::Galley>],
        stage: &str,
    ) {
        for (idx, prev_ptr) in expected.iter().enumerate() {
            if let Some(expected_ptr) = prev_ptr {
                assert_eq!(
                    app.canvas_cache.texts.items[idx]
                        .galley
                        .as_ref()
                        .map(Arc::as_ptr),
                    Some(*expected_ptr),
                    "visible text galley {idx} should be reused on {stage}"
                );
            }
        }
    }

    fn cached_shape_mesh_ptrs(app: &PaperCraftApp) -> Vec<*const Mesh> {
        app.canvas_cache
            .shapes
            .items
            .iter()
            .flatten()
            .filter_map(|s| match s {
                Shape::Mesh(m) => Some(Arc::as_ptr(m)),
                _ => None,
            })
            .collect()
    }

    const SHOWCASE_FIXTURE_PATH: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../notebook-exemplo/00_Showcase_All_Examples.ncraft"
    );

    fn setup_synthetic_page_two_for_cache_tests(app: &mut PaperCraftApp) {
        app.session
            .execute("page.add", &serde_json::json!({}))
            .unwrap();
        app.session
            .execute("page.select", &serde_json::json!({ "index": 1 }))
            .unwrap();

        let mut next = (*app.session.doc).clone();
        next.shapes.push(Arc::new(GeometricShape {
            kind: papercraft_doc::ShapeKind::Polygon,
            x1: 190.0,
            y1: 110.0,
            x2: 310.0,
            y2: 210.0,
            angle_degrees: 0.0,
            curve: 24.0,
            color: papercraft_color::Color::from_rgba8(24, 64, 128, 255),
            width: 2.0,
            fill_color: Some(papercraft_color::Color::from_rgba8(220, 235, 255, 180)),
            line_style: papercraft_doc::ShapeLineStyle::Solid,
            points: vec![
                Point::new(190.0, 110.0),
                Point::new(310.0, 110.0),
                Point::new(310.0, 210.0),
                Point::new(190.0, 210.0),
            ],
            open: false,
            is_highlighter: false,
            z_order: 0,
            group_id: 0,
        }));
        next.shapes.push(Arc::new(GeometricShape {
            kind: papercraft_doc::ShapeKind::Rectangle,
            x1: 330.0,
            y1: 120.0,
            x2: 430.0,
            y2: 210.0,
            angle_degrees: 0.0,
            curve: 0.0,
            color: papercraft_color::Color::from_rgba8(140, 82, 20, 255),
            width: 2.0,
            fill_color: Some(papercraft_color::Color::from_rgba8(245, 225, 195, 180)),
            line_style: papercraft_doc::ShapeLineStyle::Solid,
            points: Vec::new(),
            open: false,
            is_highlighter: false,
            z_order: 0,
            group_id: 0,
        }));
        next.shapes.push(Arc::new(GeometricShape {
            kind: papercraft_doc::ShapeKind::Line,
            x1: 190.0,
            y1: 255.0,
            x2: 430.0,
            y2: 275.0,
            angle_degrees: 0.0,
            curve: 0.0,
            color: papercraft_color::Color::from_rgba8(32, 32, 32, 255),
            width: 2.0,
            fill_color: None,
            line_style: papercraft_doc::ShapeLineStyle::Dashed,
            points: Vec::new(),
            open: false,
            is_highlighter: false,
            z_order: 0,
            group_id: 0,
        }));
        // Off-screen shape exercises broadphase culling and `rect_contains_rect` pan checks.
        next.shapes.push(Arc::new(GeometricShape {
            kind: papercraft_doc::ShapeKind::Rectangle,
            x1: 620.0,
            y1: 760.0,
            x2: 740.0,
            y2: 920.0,
            angle_degrees: 0.0,
            curve: 0.0,
            color: papercraft_color::Color::from_rgba8(32, 32, 32, 255),
            width: 2.0,
            fill_color: None,
            line_style: papercraft_doc::ShapeLineStyle::Solid,
            points: Vec::new(),
            open: false,
            is_highlighter: false,
            z_order: 0,
            group_id: 0,
        }));
        next.sync_active_to_pages();
        app.session.doc = Arc::new(next);

        app.session
            .execute(
                "text.insert",
                &serde_json::json!({
                    "x": 200.0,
                    "y": 125.0,
                    "text": "Zoom Cache Heading",
                    "size": 18.0
                }),
            )
            .unwrap();
        app.session
            .execute(
                "text.insert",
                &serde_json::json!({
                    "x": 200.0,
                    "y": 185.0,
                    "text": "Reference link https://example.com",
                    "size": 16.0
                }),
            )
            .unwrap();

        let pen = app.session.active_pen().sanitized();
        let pts: Vec<_> = (0..12)
            .map(|i| StrokeSample::from_xy_pressure(200.0 + (i as f64) * 10.0, 290.0, 0.7))
            .collect();
        assert!(app.session.commit_raw_stroke(pen, pts).is_some());
    }

    fn assert_page_two_zoom_cache_reuse(ctx: &egui::Context, app: &mut PaperCraftApp) {
        // Check both synthetic large-radius rounding and every Page 2 polygon for
        // consecutive/closing duplicate endpoints emitted by `round_polygon`.
        let rounded_rect = GeometricShape {
            kind: papercraft_doc::ShapeKind::Polygon,
            x1: 0.0,
            y1: 0.0,
            x2: 100.0,
            y2: 100.0,
            angle_degrees: 0.0,
            curve: 100.0,
            color: papercraft_color::Color::from_rgba8(0, 0, 0, 255),
            width: 2.0,
            fill_color: Some(papercraft_color::Color::from_rgba8(255, 0, 0, 128)),
            line_style: papercraft_doc::ShapeLineStyle::Solid,
            points: vec![
                Point::new(0.0, 0.0),
                Point::new(100.0, 0.0),
                Point::new(100.0, 100.0),
                Point::new(0.0, 100.0),
            ],
            open: false,
            is_highlighter: false,
            z_order: 0,
            group_id: 0,
        };
        for item in
            std::iter::once(&rounded_rect).chain(app.session.doc.shapes.iter().map(AsRef::as_ref))
        {
            assert_no_duplicate_polygon_vertices(item);
        }

        // Prime Page 2 layout and settle camera before setting zoom = 2.85 with sidebar open.
        app.view.pages_sidebar_open = true;
        run_editor_frame(ctx, app, 0.016, Vec::new());

        app.view.zoom = 2.85;
        app.session.zoom = 2.85;
        app.view.pan = [-220.0, -180.0];
        app.view.motion.camera_glide = None;
        app.view.motion.fit_glide_requested = false;

        // 1. Warmup frame at zoom = 2.85 with stationary hover + Pages sidebar visible.
        run_editor_frame(
            ctx,
            app,
            0.032,
            vec![egui::Event::PointerMoved(pos2(720.0, 420.0))],
        );
        assert!(app.canvas_cache.shapes.key.is_some());
        assert!(app.canvas_cache.shapes.items.iter().any(|s| !s.is_empty()));
        assert_eq!(app.canvas_cache.shapes.translate_steps, 0);
        assert!(app.canvas_cache.texts.key.is_some());
        assert!(!app.canvas_cache.texts.items.is_empty());

        let initial_mesh_ptrs = cached_shape_mesh_ptrs(app);
        assert!(!initial_mesh_ptrs.is_empty());

        let initial_galley_ptrs: Vec<Option<*const egui::Galley>> = app
            .canvas_cache
            .texts
            .items
            .iter()
            .map(|entry| entry.galley.as_ref().map(Arc::as_ptr))
            .collect();
        assert!(initial_galley_ptrs.iter().any(Option::is_some));

        // 2. Stationary Ctrl+hover frame exercises link_at_screen_pos without rebuilding caches.
        run_editor_frame(
            ctx,
            app,
            0.048,
            vec![
                egui::Event::ModifiersChanged(egui::Modifiers::CTRL),
                egui::Event::PointerMoved(pos2(730.0, 425.0)),
            ],
        );

        assert_eq!(app.canvas_cache.shapes.translate_steps, 0);
        assert_eq!(cached_shape_mesh_ptrs(app), initial_mesh_ptrs);
        assert_cached_galleys_reused(app, &initial_galley_ptrs, "Ctrl+hover");

        // 3. Pan frame translates cached shapes and preserves laid-out text galleys.
        app.view.pan = [-260.0, -210.0];
        run_editor_frame(ctx, app, 0.064, Vec::new());
        assert!(app.canvas_cache.shapes.key.is_some());
        assert_eq!(app.canvas_cache.shapes.translate_steps, 1);
        assert_cached_galleys_reused(app, &initial_galley_ptrs, "pan");

        // 4. Active zoom preserves baked text galleys cleanly without mid-zoom re-layout, then
        //    rebakes crisp at the settled zoom after the settle delay elapses.
        app.view.zoom = 2.95;
        app.session.zoom = 2.95;
        run_editor_frame(ctx, app, 0.080, Vec::new());
        assert_eq!(
            app.canvas_cache.shapes.key.as_ref().map(|k| k.zoom_bits),
            Some(2.95_f32.to_bits())
        );
        assert_eq!(app.canvas_cache.shapes.translate_steps, 0);
        assert_eq!(app.canvas_cache.texts.last_zoom_bits, 2.95_f32.to_bits());
        assert_eq!(app.canvas_cache.texts.baked_zoom, 2.85);
        assert!(app.canvas_cache.texts.pending_zoom_rebake);
        assert_cached_galleys_reused(app, &initial_galley_ptrs, "active zoom");

        run_editor_frame(ctx, app, 0.170, Vec::new());
        assert_eq!(app.canvas_cache.texts.baked_zoom, 2.95);
        assert!(!app.canvas_cache.texts.pending_zoom_rebake);
    }

    #[test]
    fn showcase_page_two_zoomed_reuses_shape_text_and_stroke_caches() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        setup_synthetic_page_two_for_cache_tests(&mut app);
        assert_page_two_zoom_cache_reuse(&ctx, &mut app);

        if let Ok(raw) = std::fs::read(SHOWCASE_FIXTURE_PATH) {
            let fixture_ctx = egui::Context::default();
            let mut fixture_app = setup_editor_app(&fixture_ctx);
            fixture_app
                .session
                .load_notebook_bytes(&raw, Some("00_Showcase_All_Examples.ncraft"), true)
                .unwrap();
            fixture_app
                .session
                .execute("page.select", &serde_json::json!({ "index": 1 }))
                .unwrap();
            assert_page_two_zoom_cache_reuse(&fixture_ctx, &mut fixture_app);
        }
    }

    #[test]
    fn cpu_fallback_appending_single_ink_stroke_reuses_batch_prefix() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        assert!(!app.wgpu_enabled);
        let pen = app.session.active_pen().sanitized();
        let mk_pts = |y: f64| {
            (0..20)
                .map(|i| StrokeSample::from_xy_pressure(100.0 + (i as f64) * 6.0, y, 0.7))
                .collect::<Vec<_>>()
        };
        assert!(
            app.session
                .commit_raw_stroke(pen.clone(), mk_pts(150.0))
                .is_some()
        );
        run_editor_frame(&ctx, &mut app, 0.016, Vec::new());
        assert_eq!(app.canvas_cache.committed.ink_runs.len(), 1);
        assert_eq!(app.canvas_cache.committed.ink_runs[0].len(), 1);
        let batch_ptr_before = Arc::as_ptr(&app.canvas_cache.committed.ink_runs[0][0]);
        let verts_before = app.canvas_cache.committed.ink_runs[0][0].vertices.len();

        assert!(app.session.commit_raw_stroke(pen, mk_pts(260.0)).is_some());
        run_editor_frame(&ctx, &mut app, 0.032, Vec::new());
        assert_eq!(app.canvas_cache.committed.ink_runs.len(), 1);
        assert_eq!(app.canvas_cache.committed.ink_runs[0].len(), 1);
        assert_eq!(
            Arc::as_ptr(&app.canvas_cache.committed.ink_runs[0][0]),
            batch_ptr_before
        );
        assert!(app.canvas_cache.committed.ink_runs[0][0].vertices.len() > verts_before);
    }

    #[test]
    fn dashed_and_dotted_polylines_never_stagnate_at_fractional_widths() {
        for width in [1.5_f32 * 1.9, 1.5_f32 * 2.7, 1.0_f32 * 2.7, 0.5_f32] {
            for style in [
                papercraft_doc::ShapeLineStyle::Dashed,
                papercraft_doc::ShapeLineStyle::Dotted,
            ] {
                let mut out = Vec::new();
                emit_polyline_with_style(
                    &mut out,
                    &[pos2(10.0, 20.0), pos2(350.0, 42.0)],
                    false,
                    width,
                    Color32::BLACK,
                    style,
                );
                assert!(
                    out.len() <= 128,
                    "expected bounded segments for width {width} style {style:?}, got {}",
                    out.len()
                );
            }
        }
    }

    fn collect_solid_mesh_vertices(shapes: &[Shape], solid_color: Color32) -> (Vec<Pos2>, usize) {
        let mut verts = Vec::new();
        let mut mesh_count = 0usize;
        for shape in shapes {
            if let Shape::Mesh(mesh) = shape {
                mesh_count += 1;
                for v in &mesh.vertices {
                    if v.color == solid_color {
                        verts.push(v.pos);
                    }
                }
            }
        }
        (verts, mesh_count)
    }

    fn has_vertex_near(verts: &[Pos2], target: Pos2, tol: f32) -> bool {
        verts
            .iter()
            .any(|p| (p.x - target.x).abs() <= tol && (p.y - target.y).abs() <= tol)
    }

    #[test]
    fn closed_rectangle_stroke_joins_start_corner_symmetrically_without_notch() {
        let stroke_w = 20.0_f32;
        let feather = POLYLINE_STROKE_FEATHER_PT.min((stroke_w * 0.5).max(0.25));
        let core_half = (stroke_w * 0.5 - feather * 0.5).max(0.0);
        let rect_pts = [
            pos2(100.0, 100.0),
            pos2(260.0, 100.0),
            pos2(260.0, 220.0),
            pos2(100.0, 220.0),
        ];
        let mut out = Vec::new();
        emit_polyline_with_style(
            &mut out,
            &rect_pts,
            true,
            stroke_w,
            Color32::RED,
            papercraft_doc::ShapeLineStyle::Solid,
        );
        let (core_verts, mesh_count) = collect_solid_mesh_vertices(&out, Color32::RED);
        assert_eq!(mesh_count, 1, "expected single joined mesh");
        for (x, y) in [
            (100.0, 100.0),
            (260.0, 100.0),
            (260.0, 220.0),
            (100.0, 220.0),
        ] {
            let sx = if x < 180.0 { -1.0 } else { 1.0 };
            let sy = if y < 160.0 { -1.0 } else { 1.0 };
            let outer = pos2(x + sx * core_half, y + sy * core_half);
            let inner = pos2(x - sx * core_half, y - sy * core_half);
            assert!(
                has_vertex_near(&core_verts, outer, 0.1),
                "missing outer corner near {outer:?} in {core_verts:?}"
            );
            assert!(
                has_vertex_near(&core_verts, inner, 0.1),
                "missing inner corner near {inner:?} in {core_verts:?}"
            );
        }
    }

    #[test]
    fn triangle_and_arrow_strokes_keep_sharp_pointed_tips_without_bevel_chopping() {
        let stroke_w = 18.0_f32;
        let feather = POLYLINE_STROKE_FEATHER_PT.min((stroke_w * 0.5).max(0.25));
        let core_half = (stroke_w * 0.5 - feather * 0.5).max(0.0);
        let tri_pts = [pos2(180.0, 100.0), pos2(260.0, 310.0), pos2(100.0, 310.0)];
        let mut tri_out = Vec::new();
        emit_polyline_with_style(
            &mut tri_out,
            &tri_pts,
            true,
            stroke_w,
            Color32::YELLOW,
            papercraft_doc::ShapeLineStyle::Solid,
        );
        let (tri_verts, tri_meshes) = collect_solid_mesh_vertices(&tri_out, Color32::YELLOW);
        assert_eq!(tri_meshes, 1);
        let apex_ext = core_half / 80.0_f32.atan2(210.0).sin();
        let apex_tip = pos2(180.0, 100.0 - apex_ext);
        assert!(
            has_vertex_near(&tri_verts, apex_tip, 0.1),
            "expected pointed apex near {apex_tip:?}, got {tri_verts:?}"
        );
        let base_half_angle = 210.0_f32.atan2(80.0) * 0.5;
        let base_x_ext = core_half / base_half_angle.tan();
        let bl_tip = pos2(100.0 - base_x_ext, 310.0 + core_half);
        let br_tip = pos2(260.0 + base_x_ext, 310.0 + core_half);
        assert!(
            has_vertex_near(&tri_verts, bl_tip, 0.1),
            "expected pointed bottom-left miter near {bl_tip:?}, got {tri_verts:?}"
        );
        assert!(
            has_vertex_near(&tri_verts, br_tip, 0.1),
            "expected pointed bottom-right miter near {br_tip:?}, got {tri_verts:?}"
        );

        let arrow_w = 14.0_f32;
        let arrow_feather = POLYLINE_STROKE_FEATHER_PT.min((arrow_w * 0.5).max(0.25));
        let arrow_core_half = (arrow_w * 0.5 - arrow_feather * 0.5).max(0.0);
        let arrow_head = [pos2(60.0, 120.0), pos2(180.0, 150.0), pos2(60.0, 180.0)];
        let mut arrow_out = Vec::new();
        emit_polyline_with_style(
            &mut arrow_out,
            &arrow_head,
            false,
            arrow_w,
            Color32::YELLOW,
            papercraft_doc::ShapeLineStyle::Solid,
        );
        let (arrow_verts, arrow_meshes) = collect_solid_mesh_vertices(&arrow_out, Color32::YELLOW);
        assert_eq!(arrow_meshes, 1);
        let tip_ext = arrow_core_half / 30.0_f32.atan2(120.0).sin();
        let arrow_tip = pos2(180.0 + tip_ext, 150.0);
        assert!(
            has_vertex_near(&arrow_verts, arrow_tip, 0.1),
            "expected sharp arrowhead tip near {arrow_tip:?}, got {arrow_verts:?}"
        );
    }

    #[test]
    fn extreme_sharp_tiny_and_hostile_polylines_stay_bounded_without_panicking() {
        let cases: [(&[Pos2], bool, f32, Color32); 6] = [
            // Acute needle (< 19 deg): Regime B AA bevel fallback without long miter spike.
            (
                &[pos2(0.0, 0.0), pos2(200.0, 4.0), pos2(0.0, 8.0)],
                false,
                20.0,
                Color32::WHITE,
            ),
            // Tiny thick rectangle: Regime B fallback without miter self-inversion.
            (
                &[
                    pos2(10.0, 10.0),
                    pos2(16.0, 10.0),
                    pos2(16.0, 16.0),
                    pos2(10.0, 16.0),
                ],
                true,
                24.0,
                Color32::WHITE,
            ),
            // 180-degree foldback.
            (
                &[pos2(0.0, 0.0), pos2(100.0, 0.0), pos2(0.0, 0.0)],
                false,
                12.0,
                Color32::WHITE,
            ),
            // Non-finite point coordinates.
            (
                &[
                    pos2(f32::NAN, 0.0),
                    pos2(10.0, 10.0),
                    pos2(50.0, 10.0),
                    pos2(f32::INFINITY, 20.0),
                ],
                true,
                10.0,
                Color32::WHITE,
            ),
            // Zero and negative widths.
            (
                &[pos2(0.0, 0.0), pos2(20.0, 20.0)],
                false,
                0.0,
                Color32::WHITE,
            ),
            (
                &[pos2(0.0, 0.0), pos2(20.0, 20.0)],
                false,
                -5.0,
                Color32::WHITE,
            ),
        ];

        for (idx, (pts, closed, width, color)) in cases.into_iter().enumerate() {
            let mut out = Vec::new();
            emit_polyline_with_style(
                &mut out,
                pts,
                closed,
                width,
                color,
                papercraft_doc::ShapeLineStyle::Solid,
            );
            for shape in &out {
                if let Shape::Mesh(mesh) = shape {
                    assert!(
                        mesh.vertices.len() <= MAX_POLYLINE_STROKE_VERTICES,
                        "case {idx}: too many vertices {}",
                        mesh.vertices.len()
                    );
                    for v in &mesh.vertices {
                        assert!(
                            v.pos.x.is_finite() && v.pos.y.is_finite(),
                            "case {idx}: non-finite vertex {:?}",
                            v.pos
                        );
                        assert!(
                            v.pos.x.abs() < 500.0 && v.pos.y.abs() < 500.0,
                            "case {idx}: unbounded miter spike {:?}",
                            v.pos
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn dashed_closed_rectangle_wraps_corners_cleanly() {
        let rect_pts = [
            pos2(100.0, 100.0),
            pos2(240.0, 100.0),
            pos2(240.0, 200.0),
            pos2(100.0, 200.0),
        ];
        let mut out = Vec::new();
        emit_polyline_with_style(
            &mut out,
            &rect_pts,
            true,
            10.0,
            Color32::BLUE,
            papercraft_doc::ShapeLineStyle::Dashed,
        );
        let (verts, mesh_count) = collect_solid_mesh_vertices(&out, Color32::BLUE);
        assert_eq!(mesh_count, 1, "expected single dashed polyline mesh");
        assert!(!verts.is_empty());
        assert!(
            verts.iter().all(|v| v.x.is_finite() && v.y.is_finite()),
            "dashed vertices must remain finite"
        );
        // Start corner wraps cleanly and emits outer vertices beyond the rectangle boundary.
        assert!(
            verts.iter().any(|v| v.x < 100.0 && v.y < 100.0),
            "expected closed dash corner miter outside top-left vertex, got {verts:?}"
        );
    }

    fn assert_shape_and_text_caches_persist_on_ink_commit(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
    ) {
        app.view.zoom = 1.90;
        app.session.zoom = 1.90;
        app.view.motion.camera_glide = None;
        app.view.motion.fit_glide_requested = false;
        run_editor_frame(ctx, app, 0.016, Vec::new());

        let initial_shape_ptrs = cached_shape_mesh_ptrs(app);
        assert!(!initial_shape_ptrs.is_empty());
        let initial_galley_ptrs: Vec<Option<*const egui::Galley>> = app
            .canvas_cache
            .texts
            .items
            .iter()
            .map(|entry| entry.galley.as_ref().map(Arc::as_ptr))
            .collect();
        assert!(initial_galley_ptrs.iter().any(Option::is_some));

        let pen = app.session.active_pen().sanitized();
        let pts: Vec<_> = (0..12)
            .map(|i| StrokeSample::from_xy_pressure(250.0 + (i as f64) * 5.0, 400.0, 0.6))
            .collect();
        assert!(app.session.commit_raw_stroke(pen, pts).is_some());
        run_editor_frame(ctx, app, 0.032, Vec::new());

        assert_eq!(cached_shape_mesh_ptrs(app), initial_shape_ptrs);
        assert_cached_galleys_reused(app, &initial_galley_ptrs, "ink commit");
    }

    #[test]
    fn shape_and_text_caches_persist_when_ink_strokes_change() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        setup_synthetic_page_two_for_cache_tests(&mut app);
        assert_shape_and_text_caches_persist_on_ink_commit(&ctx, &mut app);

        if let Ok(raw) = std::fs::read(SHOWCASE_FIXTURE_PATH) {
            let fixture_ctx = egui::Context::default();
            let mut fixture_app = setup_editor_app(&fixture_ctx);
            assert!(
                fixture_app
                    .session
                    .load_notebook_bytes(&raw, Some("00_Showcase_All_Examples.ncraft"), true)
                    .is_ok()
            );
            assert!(
                fixture_app
                    .session
                    .execute("page.select", &serde_json::json!({ "index": 1 }))
                    .is_ok()
            );
            assert_shape_and_text_caches_persist_on_ink_commit(&fixture_ctx, &mut fixture_app);
        }
    }

    #[test]
    fn zoom_anchor_and_pinch_preserve_cursor_page_point_without_drawing() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        app.view.zoom = 1.25;
        app.session.zoom = 1.25;
        app.view.pan = [-120.0, -90.0];
        app.view.motion.camera_glide = None;
        app.view.motion.fit_glide_requested = false;

        let cursor = pos2(680.0, 410.0);
        run_editor_frame(
            &ctx,
            &mut app,
            0.016,
            vec![egui::Event::PointerMoved(cursor)],
        );
        let expected_page =
            page_affine(&app).to_page(Point::new(f64::from(cursor.x), f64::from(cursor.y)));

        // Continuous Ctrl+MouseWheel zoom ticks must stay locked on the cursor's page coordinate
        // and keep `view.zoom` / `session.zoom` bit-exact across every intermediate frame.
        for step in 1..=6 {
            let t = 0.016 * ((step + 1) as f64);
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1280.0, 800.0))),
                time: Some(t),
                predicted_dt: 0.016,
                events: vec![
                    egui::Event::ModifiersChanged(egui::Modifiers::CTRL),
                    egui::Event::PointerMoved(cursor),
                    egui::Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Line,
                        delta: egui::vec2(0.0, 0.6),
                        phase: egui::TouchPhase::Move,
                        source: egui::MouseWheelSource::Wheel,
                        modifiers: egui::Modifiers::CTRL,
                    },
                ],
                ..Default::default()
            };
            run_editor_frame_with_hooks(&ctx, &mut app, t, raw.events)
                .drop_without_applying_deltas();

            assert!(
                (app.view.zoom - app.session.zoom).abs() < 1e-6,
                "view/session zoom diverged at step {step}"
            );
            let drifted =
                page_affine(&app).to_page(Point::new(f64::from(cursor.x), f64::from(cursor.y)));
            assert!(
                (drifted.x - expected_page.x).abs() < 1e-3
                    && (drifted.y - expected_page.y).abs() < 1e-3,
                "cursor page anchor drifted on wheel step {step}: before={expected_page:?}, after={drifted:?}"
            );
        }
        assert!(app.view.zoom > 1.25, "expected Ctrl+Wheel to increase zoom");

        // Active two-finger pinch must zoom smoothly across Touch Start -> Move and never commit
        // stray pen strokes. (`TouchState` clears `previous` on the TouchPhase::Start frame so
        // zoom deltas begin on the subsequent Move frame.)
        let zoom_before_pinch = app.view.zoom;
        let pinch_center = pos2(600.0, 380.0);
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.140,
            vec![
                egui::Event::PointerMoved(pinch_center),
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(1),
                    phase: egui::TouchPhase::Start,
                    pos: pos2(pinch_center.x - 40.0, pinch_center.y),
                    force: None,
                },
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(2),
                    phase: egui::TouchPhase::Start,
                    pos: pos2(pinch_center.x + 40.0, pinch_center.y),
                    force: None,
                },
            ],
        )
        .drop_without_applying_deltas();
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.156,
            vec![
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(1),
                    phase: egui::TouchPhase::Move,
                    pos: pos2(pinch_center.x - 52.0, pinch_center.y),
                    force: None,
                },
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(2),
                    phase: egui::TouchPhase::Move,
                    pos: pos2(pinch_center.x + 52.0, pinch_center.y),
                    force: None,
                },
            ],
        )
        .drop_without_applying_deltas();
        assert!(app.view.zoom > zoom_before_pinch);
        assert!(app.session.doc.strokes.is_empty());
        assert!(app.session.live_stroke.is_none());
    }

    #[test]
    fn zoom_tessellation_emits_unrounded_paper_ruling_and_stable_text_quads() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        assert!(
            app.session
                .execute(
                    "page.add",
                    &serde_json::json!({ "template": "RuledNarrow" })
                )
                .is_ok()
        );
        assert!(
            app.session
                .execute(
                    "text.insert",
                    &serde_json::json!({
                        "x": 140.0,
                        "y": 140.0,
                        "text": "Cardiac physiology & subpixel zoom invariance",
                        "size": 16.0
                    }),
                )
                .is_ok()
        );
        app.view.motion.camera_glide = None;
        app.view.motion.fit_glide_requested = false;
        app.view.pan = [60.0, 80.0];

        let mut text_min_ys = Vec::new();
        let mut ruled_ys = Vec::new();
        let mut initial_galley_ptrs = Vec::new();

        for (step, zoom) in [1.000_f32, 1.003, 1.006, 1.009, 1.012, 1.015, 1.018, 1.021]
            .into_iter()
            .enumerate()
        {
            app.view.zoom = zoom;
            app.session.zoom = zoom;
            let mut raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1280.0, 800.0))),
                time: Some(0.016 * ((step + 1) as f64)),
                predicted_dt: 0.016,
                ..Default::default()
            };
            raw.viewports.insert(
                egui::ViewportId::ROOT,
                egui::ViewportInfo {
                    native_pixels_per_point: Some(1.25),
                    ..Default::default()
                },
            );
            <PaperCraftApp as eframe::App>::raw_input_hook(&mut app, &ctx, &mut raw);
            let mut out = ctx.run_ui(raw, |ui| app.show_ui(ui));
            let ppp = out.pixels_per_point;
            assert!((ppp - 1.25).abs() < 1e-4);
            let shapes = std::mem::take(&mut out.shapes);
            out.drop_without_applying_deltas();

            if step == 0 {
                initial_galley_ptrs = app
                    .canvas_cache
                    .texts
                    .items
                    .iter()
                    .map(|entry| entry.galley.as_ref().map(Arc::as_ptr))
                    .collect();
                assert!(initial_galley_ptrs.iter().any(Option::is_some));
            } else {
                assert_eq!(app.canvas_cache.texts.baked_zoom, 1.000);
                assert_cached_galleys_reused(&app, &initial_galley_ptrs, "fractional zoom");
            }

            let xf = page_affine(&app);
            let page_left_approx = (xf.to_screen(Point::new(0.0, 96.0)).x) as f32;
            let rule_screen_y_approx = (xf.to_screen(Point::new(0.0, 96.0)).y) as f32;
            let text_top_approx = (xf.to_screen(Point::new(140.0, 140.0)).y) as f32;
            let text_left_approx = (xf.to_screen(Point::new(140.0, 140.0)).x) as f32;

            let primitives = ctx.tessellate(shapes, ppp);
            let mut step_ruled_y: Option<f32> = None;
            let mut step_text_min_y: Option<f32> = None;

            for prim in &primitives {
                if prim.clip_rect.min.y < 40.0 || prim.clip_rect.height() < 500.0 {
                    continue;
                }
                let egui::epaint::Primitive::Mesh(mesh) = &prim.primitive else {
                    continue;
                };
                for v in &mesh.vertices {
                    if v.color.a() == 0 {
                        continue;
                    }
                    // Left endpoint of the top horizontal ruled line at page y = 96.0 (no text or
                    // margin line starts at page x = 0.0, y = 96.0).
                    if (v.pos.x - page_left_approx).abs() < 4.0
                        && (v.pos.y - rule_screen_y_approx).abs() < 2.0
                    {
                        step_ruled_y = Some(match step_ruled_y {
                            Some(cur) => cur.min(v.pos.y),
                            None => v.pos.y,
                        });
                    }
                    // Ink-colored glyph quad vertices strictly inside the committed text box.
                    if v.pos.x >= text_left_approx - 2.0
                        && v.pos.x <= text_left_approx + 200.0
                        && (v.pos.y - text_top_approx).abs() < 20.0
                        && v.color.r() < 120
                    {
                        step_text_min_y = Some(match step_text_min_y {
                            Some(cur) => cur.min(v.pos.y),
                            None => v.pos.y,
                        });
                    }
                }
            }

            let ry = step_ruled_y.expect("expected tessellated ruled line vertices in canvas");
            let ty = step_text_min_y.expect("expected tessellated text vertices in canvas");
            ruled_ys.push(ry);
            text_min_ys.push(ty);
        }

        // Across uniform +0.003 zoom increments at 1.25 HiDPI, ruled line Y and text quad Y must
        // advance smoothly on every single step without pixel-snapping stalls (dy == 0) or jumps.
        let rule_deltas: Vec<f32> = ruled_ys.windows(2).map(|w| w[1] - w[0]).collect();
        let text_deltas: Vec<f32> = text_min_ys.windows(2).map(|w| w[1] - w[0]).collect();
        for (i, &dy) in rule_deltas.iter().enumerate() {
            assert!(
                (0.20..=0.35).contains(&dy),
                "ruled line Y delta jittered at step {i}: deltas={rule_deltas:?}"
            );
        }
        for (i, &dy) in text_deltas.iter().enumerate() {
            assert!(
                (0.32..=0.52).contains(&dy),
                "text quad Y delta jittered at step {i}: deltas={text_deltas:?}"
            );
        }

        // Once zoom holds still past the settle delay, text rebakes crisp at 1.021.
        let mut settle_raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1280.0, 800.0))),
            time: Some(0.250),
            predicted_dt: 0.016,
            ..Default::default()
        };
        settle_raw.viewports.insert(
            egui::ViewportId::ROOT,
            egui::ViewportInfo {
                native_pixels_per_point: Some(1.25),
                ..Default::default()
            },
        );
        <PaperCraftApp as eframe::App>::raw_input_hook(&mut app, &ctx, &mut settle_raw);
        ctx.run_ui(settle_raw, |ui| app.show_ui(ui))
            .drop_without_applying_deltas();
        assert_eq!(app.canvas_cache.texts.baked_zoom, 1.021);
        assert!(!app.canvas_cache.texts.pending_zoom_rebake);
    }

    #[test]
    fn highlighter_self_overlap_stays_uniform_while_separate_passes_layer() {
        let mut hl_pen = PenSettings::highlighter();
        hl_pen.size = 24.0;
        hl_pen.opacity = 0.42;

        // Single folded-back continuous stroke: goes right along y=150, U-turns at x=240,
        // and passes back over itself along y=156 from x=240..80.
        let mut folded_pts = Vec::new();
        for i in 0..=16 {
            folded_pts.push(StrokeSample::from_xy_pressure(
                80.0 + (i as f64) * 10.0,
                150.0,
                0.5,
            ));
        }
        for i in 1..=8 {
            let theta = (i as f64 / 8.0) * std::f64::consts::PI;
            folded_pts.push(StrokeSample::from_xy_pressure(
                240.0 + theta.sin() * 8.0,
                153.0 - theta.cos() * 3.0,
                0.5,
            ));
        }
        for i in 1..=16 {
            folded_pts.push(StrokeSample::from_xy_pressure(
                240.0 - (i as f64) * 10.0,
                156.0,
                0.5,
            ));
        }

        let xf = Affine2::new(1.0, 0.0, 0.0);
        let nodes = evaluate_spine(&hl_pen, &folded_pts);
        let ribbon = build_stroke_ribbon(&hl_pen, &nodes, 0.75);
        let mesh1 = ribbon_to_egui_mesh(&ribbon, xf, false);
        let raw_union = mesh_screen_bounds(&mesh1).unwrap();
        let avail = Rect::from_min_size(Pos2::ZERO, egui::vec2(400.0, 320.0));

        // 1. Single folded-back stroke must have uniform interior alpha (no self-summing).
        let (_, _, img_single) =
            build_committed_highlighter_image(std::slice::from_ref(&mesh1), raw_union, avail, 1.0);
        let img_single = img_single.expect("expected rasterized highlighter image");
        let expected_alpha = (0.42_f32 * 255.0).round() as u8;
        let max_alpha_single = img_single.pixels.iter().map(|c| c.a()).max().unwrap_or(0);
        assert!(
            (i16::from(max_alpha_single) - i16::from(expected_alpha)).abs() <= 1,
            "single self-overlapping highlighter summed alpha: max={max_alpha_single}, expected~={expected_alpha}"
        );

        // 2. Adding a second separate highlighter stroke crossing the first must layer (> single alpha).
        let cross_pts = (0..=16)
            .map(|i| StrokeSample::from_xy_pressure(160.0, 90.0 + (i as f64) * 8.0, 0.5))
            .collect::<Vec<_>>();
        let nodes2 = evaluate_spine(&hl_pen, &cross_pts);
        let ribbon2 = build_stroke_ribbon(&hl_pen, &nodes2, 0.75);
        let mesh2 = ribbon_to_egui_mesh(&ribbon2, xf, false);
        let union2 = raw_union.union(mesh_screen_bounds(&mesh2).unwrap());
        let (_, _, img_two) =
            build_committed_highlighter_image(&[mesh1, mesh2], union2, avail, 1.0);
        let img_two = img_two.expect("expected rasterized layered highlighter image");
        let max_alpha_layered = img_two.pixels.iter().map(|c| c.a()).max().unwrap_or(0);
        assert!(
            max_alpha_layered > expected_alpha + 25,
            "subsequent highlighter pass did not layer: layered={max_alpha_layered}, single={expected_alpha}"
        );
    }

    #[test]
    fn stylus_pan_canvas_hold_pans_without_drawing_and_updates_cursor() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, Ordering};

        let ctx = egui::Context::default();
        let sec_down = Arc::new(AtomicBool::new(false));
        let sec_hook = Arc::clone(&sec_down);
        let mut app = setup_editor_app(&ctx);
        app.hooks.secondary_barrel_down = Some(Box::new(move || sec_hook.load(Ordering::Relaxed)));
        app.session
            .execute(
                "stylus.setButtons",
                &serde_json::json!({ "secondary_barrel_button": "PanCanvasHold" }),
            )
            .unwrap();

        let initial_pan = app.view.pan;
        assert_eq!(app.session.doc.strokes.len(), 0);

        // Hold secondary stylus button while hovering -> cursor switches to Grab.
        sec_down.store(true, Ordering::Relaxed);
        let out_grab = run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.016,
            vec![egui::Event::PointerMoved(pos2(600.0, 400.0))],
        );
        assert!(app.stylus.pan_held());
        assert_eq!(out_grab.platform_output.cursor_icon, egui::CursorIcon::Grab);
        out_grab.drop_without_applying_deltas();

        // Press and drag with Primary pointer while PanCanvasHold is active -> pans canvas without drawing ink.
        let out_down = run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.032,
            vec![egui::Event::PointerButton {
                pos: pos2(600.0, 400.0),
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        out_down.drop_without_applying_deltas();

        let out_drag = run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.048,
            vec![egui::Event::PointerMoved(pos2(660.0, 445.0))],
        );
        assert!(app.view.pan_dragging);
        assert_eq!(
            out_drag.platform_output.cursor_icon,
            egui::CursorIcon::Grabbing
        );
        assert!((app.view.pan[0] - (initial_pan[0] + 60.0)).abs() < 0.5);
        assert!((app.view.pan[1] - (initial_pan[1] + 45.0)).abs() < 0.5);
        assert_eq!(app.session.doc.strokes.len(), 0);
        assert!(app.session.live_stroke.is_none());
        out_drag.drop_without_applying_deltas();

        // Release pointer and stylus button cleanly restores normal cursor without drawing.
        sec_down.store(false, Ordering::Relaxed);
        let out_up = run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.064,
            vec![egui::Event::PointerButton {
                pos: pos2(660.0, 445.0),
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(!app.stylus.pan_held());
        assert!(!app.view.pan_dragging);
        assert_eq!(out_up.platform_output.cursor_icon, egui::CursorIcon::None);
        assert_eq!(app.session.doc.strokes.len(), 0);
        out_up.drop_without_applying_deltas();
    }

    #[test]
    fn read_only_mode_blocks_drawing_and_pans_with_primary_drag() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        app.session
            .execute(
                "editor.setReadOnly",
                &serde_json::json!({ "enabled": true }),
            )
            .unwrap();
        let initial_pan = app.view.pan;

        let run_frame_out = |app: &mut PaperCraftApp, time: f64, events: Vec<egui::Event>| {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1280.0, 800.0))),
                time: Some(time),
                predicted_dt: 0.016,
                events,
                ..Default::default()
            };
            ctx.run_ui(raw, |ui| app.show_ui(ui))
        };

        // Hover over canvas in Read-Only mode displays the Grab cursor instead of hiding it.
        let out_hover = run_frame_out(
            &mut app,
            0.016,
            vec![egui::Event::PointerMoved(pos2(600.0, 400.0))],
        );
        assert_eq!(
            out_hover.platform_output.cursor_icon,
            egui::CursorIcon::Grab
        );
        out_hover.drop_without_applying_deltas();

        // Drag with Primary mouse/pointer -> pans viewport and never commits ink strokes.
        run_editor_frame(
            &ctx,
            &mut app,
            0.032,
            vec![egui::Event::PointerButton {
                pos: pos2(600.0, 400.0),
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        let out_drag = run_frame_out(
            &mut app,
            0.048,
            vec![egui::Event::PointerMoved(pos2(655.0, 435.0))],
        );
        assert_eq!(
            out_drag.platform_output.cursor_icon,
            egui::CursorIcon::Grabbing
        );
        out_drag.drop_without_applying_deltas();
        run_editor_frame(
            &ctx,
            &mut app,
            0.064,
            vec![egui::Event::PointerButton {
                pos: pos2(655.0, 435.0),
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );

        assert!((app.view.pan[0] - (initial_pan[0] + 55.0)).abs() < 0.5);
        assert!((app.view.pan[1] - (initial_pan[1] + 35.0)).abs() < 0.5);
        assert_eq!(app.session.doc.strokes.len(), 0);
        assert!(app.session.live_stroke.is_none());
    }

    #[test]
    fn read_only_mode_allows_laser_pointer_without_panning_or_mutating_doc() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        app.session
            .execute(
                "editor.setReadOnly",
                &serde_json::json!({ "enabled": true }),
            )
            .unwrap();
        let initial_pan = app.view.pan;
        let rev_before = app.session.revision;

        let run_frame_out = |app: &mut PaperCraftApp, time: f64, events: Vec<egui::Event>| {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1280.0, 800.0))),
                time: Some(time),
                predicted_dt: 0.016,
                events,
                ..Default::default()
            };
            ctx.run_ui(raw, |ui| app.show_ui(ui))
        };

        // Non-laser pen shortcuts remain blocked in Read-Only Mode.
        run_editor_frame(
            &ctx,
            &mut app,
            0.016,
            vec![egui::Event::Key {
                key: egui::Key::Num2,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert_ne!(app.session.active_tool, ToolKind::Pen(PenKind::BallPen));

        // Pressing 7 selects LaserPointer even in Read-Only Mode.
        run_editor_frame(
            &ctx,
            &mut app,
            0.032,
            vec![egui::Event::Key {
                key: egui::Key::Num7,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert_eq!(app.session.active_tool, ToolKind::LaserPointer);

        // Hovering over the canvas hides the OS cursor so the laser reticle is visible.
        let out_hover = run_frame_out(
            &mut app,
            0.048,
            vec![egui::Event::PointerMoved(pos2(600.0, 400.0))],
        );
        assert_eq!(
            out_hover.platform_output.cursor_icon,
            egui::CursorIcon::None
        );
        out_hover.drop_without_applying_deltas();

        // Primary drag draws ephemeral laser samples without panning or mutating the notebook.
        run_editor_frame(
            &ctx,
            &mut app,
            1.0,
            vec![
                egui::Event::PointerButton {
                    pos: pos2(600.0, 400.0),
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerMoved(pos2(665.0, 445.0)),
                egui::Event::PointerButton {
                    pos: pos2(665.0, 445.0),
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        assert!(!app.view.laser_points.is_empty());
        assert!(!app.view.pan_dragging);
        assert!((app.view.pan[0] - initial_pan[0]).abs() < 0.5);
        assert!((app.view.pan[1] - initial_pan[1]).abs() < 0.5);
        assert!(app.session.doc.strokes.is_empty());
        assert!(!app.session.history.can_undo());
        assert_eq!(app.session.revision, rev_before);

        // Laser trail fades out cleanly in Read-Only Mode.
        run_editor_frame(&ctx, &mut app, 4.5, Vec::new());
        assert!(app.view.laser_points.is_empty());

        // Pressing 7 again toggles LaserPointer back off to Read-Only pan mode.
        run_editor_frame(
            &ctx,
            &mut app,
            4.55,
            vec![egui::Event::Key {
                key: egui::Key::Num7,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert_ne!(app.session.active_tool, ToolKind::LaserPointer);

        run_editor_frame(
            &ctx,
            &mut app,
            4.6,
            vec![egui::Event::PointerMoved(pos2(600.0, 400.0))],
        );
        run_editor_frame(
            &ctx,
            &mut app,
            4.616,
            vec![egui::Event::PointerButton {
                pos: pos2(600.0, 400.0),
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        run_editor_frame(
            &ctx,
            &mut app,
            4.632,
            vec![egui::Event::PointerMoved(pos2(640.0, 425.0))],
        );
        run_editor_frame(
            &ctx,
            &mut app,
            4.648,
            vec![egui::Event::PointerButton {
                pos: pos2(640.0, 425.0),
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!((app.view.pan[0] - (initial_pan[0] + 40.0)).abs() < 0.5);
        assert!((app.view.pan[1] - (initial_pan[1] + 25.0)).abs() < 0.5);
        assert!(app.session.doc.strokes.is_empty());
    }

    #[test]
    fn web_ordered_pen_touch_events_commit_single_stroke_without_initial_dot() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        app.session.prefs.stylus_only_drawing = false;
        let dev = egui::TouchDeviceId(0);

        // Stroke 1: web eframe event ordering with stylus pressure (PointerMoved + PointerButton
        // emitted before Touch::Start, PointerMoved before Touch::Move, PointerButton(false) +
        // PointerGone before Touch::End).
        let pen_id_1 = egui::TouchId(11);
        let p0 = pos2(460.0, 320.0);
        let p1 = pos2(520.0, 345.0);
        let p2 = pos2(590.0, 370.0);

        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.016,
            vec![
                egui::Event::PointerMoved(p0),
                egui::Event::PointerButton {
                    pos: p0,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::Touch {
                    device_id: dev,
                    id: pen_id_1,
                    phase: egui::TouchPhase::Start,
                    pos: p0,
                    force: Some(0.15),
                },
            ],
        )
        .drop_without_applying_deltas();
        assert_eq!(
            app.session.doc.strokes.len(),
            0,
            "touchstart must not commit a 1-point dot before drag"
        );
        assert!(app.session.live_stroke.is_some());

        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.032,
            vec![
                egui::Event::PointerMoved(p1),
                egui::Event::Touch {
                    device_id: dev,
                    id: pen_id_1,
                    phase: egui::TouchPhase::Move,
                    pos: p1,
                    force: Some(0.55),
                },
            ],
        )
        .drop_without_applying_deltas();
        assert_eq!(app.session.doc.strokes.len(), 0);

        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.048,
            vec![
                egui::Event::PointerButton {
                    pos: p2,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerGone,
                egui::Event::Touch {
                    device_id: dev,
                    id: pen_id_1,
                    phase: egui::TouchPhase::End,
                    pos: p2,
                    force: Some(0.05),
                },
            ],
        )
        .drop_without_applying_deltas();
        assert!(app.session.live_stroke.is_none());
        assert_eq!(
            app.session.doc.strokes.len(),
            1,
            "web stylus stroke must commit exactly one stroke with no stray starting dot"
        );
        assert_eq!(app.session.doc.strokes[0].raw_points.len(), 3);
        assert!((app.session.doc.strokes[0].raw_points[0].pressure - 0.15).abs() < 1e-3);

        // Stroke 2: web touchstart reporting force: Some(0.0) (non-pressure touch or initial zero
        // force before ramp-up) must also commit a single stroke with no stray starting dot.
        let pen_id_2 = egui::TouchId(12);
        let q0 = pos2(460.0, 420.0);
        let q1 = pos2(540.0, 445.0);

        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.080,
            vec![
                egui::Event::PointerMoved(q0),
                egui::Event::PointerButton {
                    pos: q0,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::Touch {
                    device_id: dev,
                    id: pen_id_2,
                    phase: egui::TouchPhase::Start,
                    pos: q0,
                    force: Some(0.0),
                },
                egui::Event::PointerMoved(q1),
                egui::Event::Touch {
                    device_id: dev,
                    id: pen_id_2,
                    phase: egui::TouchPhase::Move,
                    pos: q1,
                    force: Some(0.0),
                },
                egui::Event::PointerButton {
                    pos: q1,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerGone,
                egui::Event::Touch {
                    device_id: dev,
                    id: pen_id_2,
                    phase: egui::TouchPhase::End,
                    pos: q1,
                    force: Some(0.0),
                },
            ],
        )
        .drop_without_applying_deltas();
        assert!(app.session.live_stroke.is_none());
        assert_eq!(app.session.doc.strokes.len(), 2);
        assert_eq!(app.session.doc.strokes[1].raw_points.len(), 2);
    }

    #[test]
    fn web_ordered_single_frame_and_cross_frame_pointer_touch_never_commit_initial_dot() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        app.session.prefs.stylus_only_drawing = false;
        let dev = egui::TouchDeviceId(0);

        // Case A: direct canvas input (without raw_input_hook) receiving web-ordered PointerButton
        // before Touch::Start with force: Some(0.0).
        let a0 = pos2(450.0, 310.0);
        let a1 = pos2(530.0, 340.0);
        run_editor_frame(
            &ctx,
            &mut app,
            0.016,
            vec![
                egui::Event::PointerMoved(a0),
                egui::Event::PointerButton {
                    pos: a0,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::Touch {
                    device_id: dev,
                    id: egui::TouchId(21),
                    phase: egui::TouchPhase::Start,
                    pos: a0,
                    force: Some(0.0),
                },
                egui::Event::PointerMoved(a1),
                egui::Event::Touch {
                    device_id: dev,
                    id: egui::TouchId(21),
                    phase: egui::TouchPhase::Move,
                    pos: a1,
                    force: Some(0.4),
                },
                egui::Event::PointerButton {
                    pos: a1,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerGone,
                egui::Event::Touch {
                    device_id: dev,
                    id: egui::TouchId(21),
                    phase: egui::TouchPhase::End,
                    pos: a1,
                    force: Some(0.0),
                },
            ],
        );
        assert_eq!(app.session.doc.strokes.len(), 1);
        assert_eq!(app.session.doc.strokes[0].raw_points.len(), 2);

        // Case B: direct canvas input with web-ordered PointerButton before Touch::Start where
        // force is None — pointer owns the stroke without duplicating on Touch::Start.
        let b0 = pos2(450.0, 390.0);
        let b1 = pos2(530.0, 415.0);
        run_editor_frame(
            &ctx,
            &mut app,
            0.048,
            vec![
                egui::Event::PointerMoved(b0),
                egui::Event::PointerButton {
                    pos: b0,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::Touch {
                    device_id: dev,
                    id: egui::TouchId(22),
                    phase: egui::TouchPhase::Start,
                    pos: b0,
                    force: None,
                },
                egui::Event::PointerMoved(b1),
                egui::Event::Touch {
                    device_id: dev,
                    id: egui::TouchId(22),
                    phase: egui::TouchPhase::Move,
                    pos: b1,
                    force: None,
                },
                egui::Event::PointerButton {
                    pos: b1,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerGone,
                egui::Event::Touch {
                    device_id: dev,
                    id: egui::TouchId(22),
                    phase: egui::TouchPhase::End,
                    pos: b1,
                    force: None,
                },
            ],
        );
        assert_eq!(app.session.doc.strokes.len(), 2);
        assert_eq!(app.session.doc.strokes[1].raw_points.len(), 2);

        // Case C: emulated PointerButton(true) arrives at the end of frame 1 and its paired
        // Touch::Start at the same coordinates arrives at the start of frame 2 — the unmoved
        // 1-point pointer stroke must be cancelled instead of committed as a dot.
        let c0 = pos2(450.0, 470.0);
        let c1 = pos2(550.0, 500.0);
        run_editor_frame(
            &ctx,
            &mut app,
            0.080,
            vec![
                egui::Event::PointerMoved(c0),
                egui::Event::PointerButton {
                    pos: c0,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        assert!(app.session.live_stroke.is_some());
        assert_eq!(app.session.doc.strokes.len(), 2);

        run_editor_frame(
            &ctx,
            &mut app,
            0.096,
            vec![
                egui::Event::Touch {
                    device_id: dev,
                    id: egui::TouchId(23),
                    phase: egui::TouchPhase::Start,
                    pos: c0,
                    force: Some(0.25),
                },
                egui::Event::Touch {
                    device_id: dev,
                    id: egui::TouchId(23),
                    phase: egui::TouchPhase::Move,
                    pos: c1,
                    force: Some(0.6),
                },
                egui::Event::Touch {
                    device_id: dev,
                    id: egui::TouchId(23),
                    phase: egui::TouchPhase::End,
                    pos: c1,
                    force: Some(0.1),
                },
            ],
        );
        assert!(app.session.live_stroke.is_none());
        assert_eq!(
            app.session.doc.strokes.len(),
            3,
            "cross-frame pointer-to-touch handoff must cancel the 1-point pointer stroke instead of committing a dot"
        );
        assert_eq!(app.session.doc.strokes[2].raw_points.len(), 2);
        assert!((app.session.doc.strokes[2].raw_points[0].pressure - 0.25).abs() < 1e-3);
    }

    #[test]
    fn zoomed_ruler_clamping_and_edge_snapping_work_near_page_corners() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        app.view.fit_requested = false;
        app.view.zoom = 3.0;
        let corner_center = Point::new(50.0, 60.0);
        app.view.pan = [640.0 - corner_center.x * 3.0, 400.0 - corner_center.y * 3.0];
        app.view.ruler_active = true;
        app.view.ruler_initialized = true;
        app.view.ruler_center = [corner_center.x, corner_center.y];
        app.view.ruler_angle = 0.0;
        app.view.ruler_length = 300.0;
        app.view.ruler_depth = 20.0;

        // Even when half_length (150) exceeds distance to the left/top margin (50, 60),
        // clamping keeps the ruler center anchored at the corner instead of pushing it off-screen.
        let clamped = clamp_ruler_center(&app, corner_center);
        assert!((clamped.x - 50.0).abs() < 1e-6);
        assert!((clamped.y - 60.0).abs() < 1e-6);

        // Hover/press along the ruler's upper edge (y = 60 - 10 = 50) snaps cleanly onto that edge.
        let xf = page_affine(&app);
        let p0 = xf.to_screen(Point::new(20.0, 50.0));
        let p1 = xf.to_screen(Point::new(90.0, 50.0));
        run_editor_frame(
            &ctx,
            &mut app,
            0.032,
            vec![
                egui::Event::PointerMoved(pos2(p0.x as f32, p0.y as f32)),
                egui::Event::PointerButton {
                    pos: pos2(p0.x as f32, p0.y as f32),
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerMoved(pos2(p1.x as f32, p1.y as f32)),
                egui::Event::PointerButton {
                    pos: pos2(p1.x as f32, p1.y as f32),
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        assert_eq!(app.session.doc.strokes.len(), 1);
        for pt in app.session.doc.strokes[0].raw_points.iter() {
            assert!(
                (pt.y - 50.0).abs() < 1e-3,
                "expected ruler edge projection at y=50.0, got {}",
                pt.y
            );
        }
    }

    #[test]
    fn ruler_scales_dynamically_with_live_zoom_and_keeps_proportional_screen_space() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        app.view.fit_requested = false;
        app.view.zoom = 0.45;
        app.session.zoom = 0.45;
        app.view.ruler_active = true;
        app.view.ruler_initialized = true;
        app.view.ruler_center = [600.0, 800.0];
        app.view.ruler_angle = 0.0;
        sync_ruler_dimensions_for_camera(&mut app);

        run_editor_frame(&ctx, &mut app, 0.016, Vec::new());
        let len_fit = app.view.ruler_length;
        let depth_fit = app.view.ruler_depth;
        let canvas_w = f64::from(app.view.last_canvas_rect.expect("canvas rect").width());
        let expected_screen_w = (canvas_w * RULER_VIEWPORT_FILL).min(RULER_MAX_SCREEN_LENGTH);
        assert!(
            len_fit > 864.0 && (len_fit * 0.45 - expected_screen_w).abs() < 1.0,
            "expected ruler at 45% zoom to scale beyond page cap to viewport proportion ({expected_screen_w} px), got len={len_fit} ({} px)",
            len_fit * 0.45
        );
        assert!(
            (depth_fit * 0.45 - RULER_TARGET_SCREEN_DEPTH).abs() < 1e-3,
            "expected ruler screen depth ~{RULER_TARGET_SCREEN_DEPTH} at 45% zoom, got {}",
            depth_fit * 0.45
        );

        // Zoom in via Ctrl+MouseWheel while ruler stays open -> page-space length & depth scale down.
        let zoom_anchor = pos2(640.0, 400.0);
        run_editor_frame(
            &ctx,
            &mut app,
            0.032,
            vec![
                egui::Event::PointerMoved(zoom_anchor),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: egui::vec2(0.0, 320.0),
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Wheel,
                    modifiers: egui::Modifiers::CTRL,
                },
            ],
        );
        let zoom_mid = f64::from(app.view.zoom);
        assert!(zoom_mid > 0.6);
        let len_mid = app.view.ruler_length;
        let depth_mid = app.view.ruler_depth;

        // Jump to 3.0x zoom (with a fresh time step after smooth wheel decay) and verify full dynamic scaling.
        run_editor_frame(&ctx, &mut app, 0.30, Vec::new());
        app.view.zoom = 3.0;
        app.session.zoom = 3.0;
        run_editor_frame(&ctx, &mut app, 0.32, Vec::new());
        let z_3x = f64::from(app.view.zoom);
        let len_3x = app.view.ruler_length;
        let depth_3x = app.view.ruler_depth;
        assert!(
            len_3x < len_mid && len_mid <= len_fit,
            "expected ruler length to shrink in page units as zoom increases: fit={len_fit}, mid={len_mid}, 3x={len_3x}"
        );
        assert!(
            depth_3x < depth_mid && depth_mid < depth_fit,
            "expected ruler depth to shrink in page units as zoom increases: fit={depth_fit}, mid={depth_mid}, 3x={depth_3x}"
        );
        let screen_len_3x = len_3x * z_3x;
        let screen_depth_3x = depth_3x * z_3x;
        assert!(
            screen_len_3x <= canvas_w * 0.70 + 1.0 && screen_len_3x >= 200.0,
            "expected 3x zoomed ruler screen length proportional to canvas ({canvas_w}), got {screen_len_3x}"
        );
        assert!(
            (screen_depth_3x - 60.0).abs() < 1e-3,
            "expected 3x zoomed ruler screen depth 60.0 (zoom={z_3x}), got {screen_depth_3x}"
        );

        // Zooming back out restores larger page-space dimensions smoothly all the way to min zoom (15%).
        app.view.zoom = 0.5;
        app.session.zoom = 0.5;
        run_editor_frame(&ctx, &mut app, 0.34, Vec::new());
        assert!(app.view.ruler_length > len_3x);
        assert!(app.view.ruler_depth > depth_3x);

        run_editor_frame(&ctx, &mut app, 1.48, Vec::new());
        app.view.zoom = 0.15;
        app.session.zoom = 0.15;
        run_editor_frame(&ctx, &mut app, 1.50, Vec::new());
        let z_min = f64::from(app.view.zoom);
        assert!(
            (z_min - 0.15).abs() < 1e-3,
            "expected zoom settled at 15% min zoom, got {z_min}"
        );
        let canvas_w_min = f64::from(app.view.last_canvas_rect.expect("canvas rect").width());
        let expected_screen_w_min =
            (canvas_w_min * RULER_VIEWPORT_FILL).min(RULER_MAX_SCREEN_LENGTH);
        let len_min_zoom = app.view.ruler_length;
        let depth_min_zoom = app.view.ruler_depth;
        assert!(
            len_min_zoom > len_fit && len_min_zoom > 1200.0,
            "expected ruler length in page units to keep growing down to 15% min zoom (fit={len_fit}, min={len_min_zoom})"
        );
        assert!(
            (len_min_zoom * z_min - expected_screen_w_min).abs() < 1.0,
            "expected 15% zoomed ruler screen length {expected_screen_w_min}, got {}",
            len_min_zoom * z_min
        );
        assert!(
            (depth_min_zoom * z_min - RULER_TARGET_SCREEN_DEPTH).abs() < 1e-3,
            "expected 15% zoomed ruler screen depth {RULER_TARGET_SCREEN_DEPTH}, got {}",
            depth_min_zoom * z_min
        );
    }

    #[test]
    fn ruler_tick_intervals_adapt_cleanly_to_zoom_and_preserve_real_scale() {
        let mut prev_major = f64::INFINITY;
        for zoom in [0.15_f32, 0.42, 1.0, 2.0, 3.5, 6.0] {
            let (major, _medium, minor, major_mod, medium_mod) = ruler_tick_intervals(zoom);
            let z = f64::from(zoom);
            assert!(
                major <= prev_major,
                "major tick step should refine monotonically with zoom: zoom={zoom}, major={major}, prev={prev_major}"
            );
            prev_major = major;
            assert!(
                major * z >= 58.0,
                "major ticks too crowded on screen at zoom={zoom}: {} px",
                major * z
            );
            assert!(
                minor * z >= 5.5,
                "minor ticks too crowded on screen at zoom={zoom}: {} px",
                minor * z
            );
            assert!(major_mod >= 2 && medium_mod >= 1);
            assert!(((major / minor) - major_mod as f64).abs() < 1e-6);
        }
    }

    #[test]
    fn zoomed_ruler_edge_snap_and_live_length_measurement_are_accurate() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        app.view.fit_requested = false;
        app.view.zoom = 2.5;
        app.session.zoom = 2.5;
        let center = Point::new(500.0, 600.0);
        app.view.pan = [640.0 - center.x * 2.5, 400.0 - center.y * 2.5];
        app.view.ruler_active = true;
        app.view.ruler_initialized = true;
        app.view.ruler_center = [center.x, center.y];
        app.view.ruler_angle = 0.0;
        run_editor_frame(&ctx, &mut app, 0.016, Vec::new());

        let expected_upper_y = center.y - app.view.ruler_depth * 0.5;
        let xf = page_affine(&app);
        let p0 = xf.to_screen(Point::new(450.0, expected_upper_y));
        let p1 = xf.to_screen(Point::new(550.0, expected_upper_y));

        run_editor_frame(
            &ctx,
            &mut app,
            0.032,
            vec![
                egui::Event::PointerMoved(pos2(p0.x as f32, p0.y as f32)),
                egui::Event::PointerButton {
                    pos: pos2(p0.x as f32, p0.y as f32),
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerMoved(pos2(p1.x as f32, p1.y as f32)),
            ],
        );
        assert!(app.view.ruler_stroke_edge.is_some());
        let live = app
            .session
            .live_stroke
            .as_ref()
            .expect("live stroke active");
        let first = live.raw_points.first().unwrap().point();
        let last = live.raw_points.last().unwrap().point();
        assert!((first.distance(last) - 100.0).abs() < 1e-2);

        run_editor_frame(
            &ctx,
            &mut app,
            0.048,
            vec![egui::Event::PointerButton {
                pos: pos2(p1.x as f32, p1.y as f32),
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert_eq!(app.session.doc.strokes.len(), 1);
        let committed = &app.session.doc.strokes[0];
        let c_start = committed.raw_points.first().unwrap().point();
        let c_end = committed.raw_points.last().unwrap().point();
        assert!((c_start.distance(c_end) - 100.0).abs() < 1e-2);
    }

    #[test]
    fn ruler_renders_real_scale_labels_and_total_span_across_zooms_and_angles() {
        fn collect_rendered_text(
            ctx: &egui::Context,
            app: &mut PaperCraftApp,
            time: f64,
        ) -> Vec<String> {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1280.0, 800.0))),
                time: Some(time),
                predicted_dt: 0.016,
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| app.show_ui(ui));
            let mut texts = Vec::new();
            for clipped in &out.shapes {
                if let Shape::Text(ts) = &clipped.shape {
                    texts.push(ts.galley.text().to_string());
                }
            }
            out.drop_without_applying_deltas();
            texts
        }

        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        app.view.fit_requested = false;
        app.view.zoom = 1.0;
        app.session.zoom = 1.0;
        app.view.pan = [40.0, 24.0];
        app.view.ruler_active = true;
        app.view.ruler_initialized = true;
        app.view.ruler_center = [600.0, 400.0];
        app.view.ruler_angle = 0.0;

        let texts_1x = collect_rendered_text(&ctx, &mut app, 0.016);
        let expected_span_1x = format!("+0° · {:.0} pt", app.view.ruler_length.round());
        assert!(
            texts_1x.iter().any(|s| s == &expected_span_1x),
            "expected ruler badge {expected_span_1x:?} in {texts_1x:?}"
        );
        assert!(texts_1x.iter().any(|s| s == "0"));
        assert!(texts_1x.iter().any(|s| s == "100"));

        // Zooming in to 3.0x shrinks the span badge and reveals finer 20 pt subdivisions.
        app.view.zoom = 3.0;
        app.session.zoom = 3.0;
        app.view.pan = [640.0 - 600.0 * 3.0, 400.0 - 400.0 * 3.0];
        app.view.ruler_angle = std::f64::consts::PI;
        let texts_3x = collect_rendered_text(&ctx, &mut app, 0.032);
        let expected_span_3x = format!("-180° · {:.0} pt", app.view.ruler_length.round());
        assert!(
            texts_3x.iter().any(|s| s == &expected_span_3x),
            "expected zoomed rotated ruler badge {expected_span_3x:?} in {texts_3x:?}"
        );
        assert!(texts_3x.iter().any(|s| s == "20"));
        assert!(texts_3x.iter().any(|s| s == "40"));

        // Zooming all the way out to 15% grows the ruler proportionally in pt and keeps labels readable.
        app.view.zoom = 0.15;
        app.session.zoom = 0.15;
        app.view.pan = [640.0 - 600.0 * 0.15, 400.0 - 400.0 * 0.15];
        app.view.ruler_angle = 0.0;
        let texts_min = collect_rendered_text(&ctx, &mut app, 0.048);
        let expected_span_min = format!("+0° · {:.0} pt", app.view.ruler_length.round());
        assert!(
            texts_min.iter().any(|s| s == &expected_span_min),
            "expected min-zoom ruler badge {expected_span_min:?} in {texts_min:?}"
        );
        assert!(texts_min.iter().any(|s| s == "500"));
        assert!(texts_min.iter().any(|s| s == "1000"));
    }

    #[test]
    fn stylus_only_drawing_pans_with_finger_and_blocks_finger_and_shape_strokes() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicU8, Ordering};

        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        app.session.prefs.stylus_only_drawing = true;

        let kind_flag = Arc::new(AtomicU8::new(3)); // Touch
        let kind_hook = Arc::clone(&kind_flag);
        app.hooks.pointer_device_kind =
            Some(Box::new(move || match kind_hook.load(Ordering::Relaxed) {
                1 => crate::stylus::PointerDeviceKind::Mouse,
                2 => crate::stylus::PointerDeviceKind::Pen,
                3 => crate::stylus::PointerDeviceKind::Touch,
                _ => crate::stylus::PointerDeviceKind::Unknown,
            }));

        // 1. Synchronous web-style pointerdown before touchstart with Touch kind must not start a stroke.
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.016,
            vec![
                egui::Event::PointerMoved(pos2(500.0, 350.0)),
                egui::Event::PointerButton {
                    pos: pos2(500.0, 350.0),
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        )
        .drop_without_applying_deltas();
        assert!(app.session.live_stroke.is_none());
        assert_eq!(app.session.doc.strokes.len(), 0);

        // 2. Finger touch jitter (< 6 px deadzone) must not move camera pan or draw.
        let dev = egui::TouchDeviceId(0);
        let finger = egui::TouchId(5);
        let initial_pan = app.view.pan;
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.032,
            vec![
                egui::Event::Touch {
                    device_id: dev,
                    id: finger,
                    phase: egui::TouchPhase::Start,
                    pos: pos2(500.0, 350.0),
                    force: Some(0.0),
                },
                egui::Event::Touch {
                    device_id: dev,
                    id: finger,
                    phase: egui::TouchPhase::Move,
                    pos: pos2(503.0, 350.0),
                    force: Some(0.0),
                },
            ],
        )
        .drop_without_applying_deltas();
        assert_eq!(app.view.pan, initial_pan);
        assert_eq!(app.session.doc.strokes.len(), 0);

        // 3. Dragging finger past 6 px pans canvas cleanly without drawing.
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.048,
            vec![
                egui::Event::Touch {
                    device_id: dev,
                    id: finger,
                    phase: egui::TouchPhase::Move,
                    pos: pos2(530.0, 370.0),
                    force: Some(0.0),
                },
                egui::Event::Touch {
                    device_id: dev,
                    id: finger,
                    phase: egui::TouchPhase::End,
                    pos: pos2(530.0, 370.0),
                    force: Some(0.0),
                },
            ],
        )
        .drop_without_applying_deltas();
        assert!((app.view.pan[0] - (initial_pan[0] + 30.0)).abs() < 1e-3);
        assert!((app.view.pan[1] - (initial_pan[1] + 20.0)).abs() < 1e-3);
        assert_eq!(app.session.doc.strokes.len(), 0);

        // 4. Finger touch in shape insert mode must not create a shape.
        app.view.shape_insert_mode = true;
        let shape_touch = egui::TouchId(6);
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.064,
            vec![
                egui::Event::PointerMoved(pos2(480.0, 320.0)),
                egui::Event::PointerButton {
                    pos: pos2(480.0, 320.0),
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::Touch {
                    device_id: dev,
                    id: shape_touch,
                    phase: egui::TouchPhase::Start,
                    pos: pos2(480.0, 320.0),
                    force: Some(0.0),
                },
                egui::Event::Touch {
                    device_id: dev,
                    id: shape_touch,
                    phase: egui::TouchPhase::Move,
                    pos: pos2(560.0, 400.0),
                    force: Some(0.0),
                },
                egui::Event::PointerButton {
                    pos: pos2(560.0, 400.0),
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::Touch {
                    device_id: dev,
                    id: shape_touch,
                    phase: egui::TouchPhase::End,
                    pos: pos2(560.0, 400.0),
                    force: Some(0.0),
                },
            ],
        )
        .drop_without_applying_deltas();
        assert!(app.view.shape_drag_start.is_none());
        assert_eq!(app.session.doc.shapes.len(), 0);
    }

    #[test]
    fn pressure_bearing_finger_pinch_after_pen_hover_never_draws() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        app.session.prefs.stylus_only_drawing = true;
        app.view.fit_requested = false;
        app.view.zoom = 1.0;
        app.session.zoom = 1.0;

        // Android can report pressure for fingers. A stale latest-device `Pen` value after hover
        // must not turn either finger into a stylus when no platform pen contact ID exists.
        app.hooks.pen_pointer_id = Some(Box::new(|| None));
        app.hooks.pen_in_proximity = Some(Box::new(|| false));
        app.hooks.pointer_device_kind = Some(Box::new(|| crate::stylus::PointerDeviceKind::Pen));

        let dev = egui::TouchDeviceId(0);
        let finger_a = egui::TouchId(5);
        let finger_b = egui::TouchId(6);
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.016,
            vec![
                egui::Event::PointerMoved(pos2(500.0, 350.0)),
                egui::Event::Touch {
                    device_id: dev,
                    id: finger_a,
                    phase: egui::TouchPhase::Start,
                    pos: pos2(450.0, 350.0),
                    force: Some(1.0),
                },
                egui::Event::Touch {
                    device_id: dev,
                    id: finger_b,
                    phase: egui::TouchPhase::Start,
                    pos: pos2(550.0, 350.0),
                    force: Some(1.0),
                },
            ],
        )
        .drop_without_applying_deltas();
        assert!(app.session.live_stroke.is_none());
        assert!(app.session.doc.strokes.is_empty());

        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.032,
            vec![
                egui::Event::Touch {
                    device_id: dev,
                    id: finger_a,
                    phase: egui::TouchPhase::Move,
                    pos: pos2(400.0, 350.0),
                    force: Some(1.0),
                },
                egui::Event::Touch {
                    device_id: dev,
                    id: finger_b,
                    phase: egui::TouchPhase::Move,
                    pos: pos2(600.0, 350.0),
                    force: Some(1.0),
                },
            ],
        )
        .drop_without_applying_deltas();

        // With no previous pointer position, `egui` uses the first Move frame as the pinch
        // baseline. A second Move frame produces the actual zoom delta.
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.048,
            vec![
                egui::Event::Touch {
                    device_id: dev,
                    id: finger_a,
                    phase: egui::TouchPhase::Move,
                    pos: pos2(300.0, 350.0),
                    force: Some(1.0),
                },
                egui::Event::Touch {
                    device_id: dev,
                    id: finger_b,
                    phase: egui::TouchPhase::Move,
                    pos: pos2(700.0, 350.0),
                    force: Some(1.0),
                },
            ],
        )
        .drop_without_applying_deltas();

        let multi_touch = ctx.input(|i| i.multi_touch());
        assert!(
            multi_touch.is_some(),
            "expected an active two-finger gesture, events: {:?}",
            ctx.input(|i| i.events.clone())
        );
        assert!(
            app.view.zoom > 1.5,
            "two fingers should pinch-zoom instead of drawing, got zoom {} ({multi_touch:?})",
            app.view.zoom
        );
        assert!(app.session.live_stroke.is_none());
        assert!(app.session.doc.strokes.is_empty());
    }

    #[test]
    fn stylus_only_drawing_allows_stylus_zero_force_and_mouse_to_draw() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};

        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        app.session.prefs.stylus_only_drawing = true;

        let pen_id_slot = Arc::new(AtomicU64::new(33));
        let pen_prox = Arc::new(AtomicBool::new(true));
        let kind_flag = Arc::new(AtomicU8::new(2)); // Pen
        let p_id = Arc::clone(&pen_id_slot);
        let p_prox = Arc::clone(&pen_prox);
        let p_kind = Arc::clone(&kind_flag);

        app.hooks.pen_pointer_id = Some(Box::new(move || {
            let v = p_id.load(Ordering::Relaxed);
            (v != u64::MAX).then_some(v)
        }));
        app.hooks.pen_in_proximity = Some(Box::new(move || p_prox.load(Ordering::Relaxed)));
        app.hooks.pointer_device_kind =
            Some(Box::new(move || match p_kind.load(Ordering::Relaxed) {
                1 => crate::stylus::PointerDeviceKind::Mouse,
                2 => crate::stylus::PointerDeviceKind::Pen,
                3 => crate::stylus::PointerDeviceKind::Touch,
                _ => crate::stylus::PointerDeviceKind::Unknown,
            }));

        // Zero-force stylus (such as USB-C pencil) draws normally when matched via pen_pointer_id.
        let dev = egui::TouchDeviceId(0);
        let pen_touch = egui::TouchId(33);
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.016,
            vec![
                egui::Event::PointerMoved(pos2(460.0, 320.0)),
                egui::Event::PointerButton {
                    pos: pos2(460.0, 320.0),
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::Touch {
                    device_id: dev,
                    id: pen_touch,
                    phase: egui::TouchPhase::Start,
                    pos: pos2(460.0, 320.0),
                    force: Some(0.0),
                },
                egui::Event::PointerMoved(pos2(540.0, 360.0)),
                egui::Event::Touch {
                    device_id: dev,
                    id: pen_touch,
                    phase: egui::TouchPhase::Move,
                    pos: pos2(540.0, 360.0),
                    force: Some(0.0),
                },
                egui::Event::PointerButton {
                    pos: pos2(540.0, 360.0),
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerGone,
                egui::Event::Touch {
                    device_id: dev,
                    id: pen_touch,
                    phase: egui::TouchPhase::End,
                    pos: pos2(540.0, 360.0),
                    force: Some(0.0),
                },
            ],
        )
        .drop_without_applying_deltas();
        assert_eq!(app.session.doc.strokes.len(), 1);

        // Mouse input still draws normally in stylus-only mode.
        pen_id_slot.store(u64::MAX, Ordering::Relaxed);
        pen_prox.store(false, Ordering::Relaxed);
        kind_flag.store(1, Ordering::Relaxed); // Mouse
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.25,
            vec![
                egui::Event::PointerMoved(pos2(460.0, 420.0)),
                egui::Event::PointerButton {
                    pos: pos2(460.0, 420.0),
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerMoved(pos2(560.0, 450.0)),
                egui::Event::PointerButton {
                    pos: pos2(560.0, 450.0),
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        )
        .drop_without_applying_deltas();
        assert_eq!(app.session.doc.strokes.len(), 2);
    }

    #[test]
    fn resting_palm_before_stylus_touchdown_is_cancelled_without_aborting_stroke() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};

        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        app.session.prefs.stylus_only_drawing = true;

        let pen_id_slot = Arc::new(AtomicU64::new(u64::MAX));
        let pen_prox = Arc::new(AtomicBool::new(false));
        let kind_flag = Arc::new(AtomicU8::new(3)); // Touch initially
        let p_id = Arc::clone(&pen_id_slot);
        let p_prox = Arc::clone(&pen_prox);
        let p_kind = Arc::clone(&kind_flag);

        app.hooks.pen_pointer_id = Some(Box::new(move || {
            let v = p_id.load(Ordering::Relaxed);
            (v != u64::MAX).then_some(v)
        }));
        app.hooks.pen_in_proximity = Some(Box::new(move || p_prox.load(Ordering::Relaxed)));
        app.hooks.pointer_device_kind =
            Some(Box::new(move || match p_kind.load(Ordering::Relaxed) {
                2 => crate::stylus::PointerDeviceKind::Pen,
                3 => crate::stylus::PointerDeviceKind::Touch,
                _ => crate::stylus::PointerDeviceKind::Unknown,
            }));

        let dev = egui::TouchDeviceId(0);
        let palm = egui::TouchId(1);
        let pen = egui::TouchId(2);

        // Frame 1: Palm touches down before stylus enters proximity.
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.016,
            vec![
                egui::Event::PointerMoved(pos2(240.0, 480.0)),
                egui::Event::PointerButton {
                    pos: pos2(240.0, 480.0),
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::Touch {
                    device_id: dev,
                    id: palm,
                    phase: egui::TouchPhase::Start,
                    pos: pos2(240.0, 480.0),
                    force: Some(0.0),
                },
            ],
        )
        .drop_without_applying_deltas();
        assert_eq!(app.session.doc.strokes.len(), 0);
        assert!(app.session.live_stroke.is_none());

        // Frame 2: Stylus enters proximity and draws a 3-point stroke while palm rests.
        pen_id_slot.store(2, Ordering::Relaxed);
        pen_prox.store(true, Ordering::Relaxed);
        kind_flag.store(2, Ordering::Relaxed);
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.032,
            vec![
                egui::Event::Touch {
                    device_id: dev,
                    id: palm,
                    phase: egui::TouchPhase::Move,
                    pos: pos2(242.0, 482.0),
                    force: Some(0.0),
                },
                egui::Event::PointerMoved(pos2(500.0, 300.0)),
                egui::Event::PointerButton {
                    pos: pos2(500.0, 300.0),
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::Touch {
                    device_id: dev,
                    id: pen,
                    phase: egui::TouchPhase::Start,
                    pos: pos2(500.0, 300.0),
                    force: Some(0.35),
                },
                egui::Event::PointerMoved(pos2(560.0, 330.0)),
                egui::Event::Touch {
                    device_id: dev,
                    id: pen,
                    phase: egui::TouchPhase::Move,
                    pos: pos2(560.0, 330.0),
                    force: Some(0.65),
                },
                egui::Event::PointerButton {
                    pos: pos2(590.0, 350.0),
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerGone,
                egui::Event::Touch {
                    device_id: dev,
                    id: pen,
                    phase: egui::TouchPhase::End,
                    pos: pos2(590.0, 350.0),
                    force: Some(0.15),
                },
            ],
        )
        .drop_without_applying_deltas();

        assert!(ctx.input(|i| i.multi_touch()).is_none());
        assert!(app.stylus.is_ignored_touch(palm));
        assert_eq!(app.session.doc.strokes.len(), 1);
        assert_eq!(app.session.doc.strokes[0].raw_points.len(), 3);
    }

    #[test]
    fn reentering_canvas_after_grab_and_pointer_gone_syncs_hidden_cursor_and_clears_focus_pan() {
        fn run_raw(
            ctx: &egui::Context,
            app: &mut PaperCraftApp,
            time: f64,
            focused: bool,
            events: Vec<egui::Event>,
        ) -> (egui::CursorIcon, Option<egui::CustomCursorImage>) {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1280.0, 800.0))),
                    time: Some(time),
                    predicted_dt: 0.016,
                    focused,
                    events,
                    ..Default::default()
                },
                |ui| app.show_ui(ui),
            );
            let cursor_icon = out.platform_output.cursor_icon;
            let cursor_image = out.platform_output.cursor_image.clone();
            out.drop_without_applying_deltas();
            (cursor_icon, cursor_image)
        }

        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);

        // 1. Hovering canvas with a writing tool hides the OS cursor (`CursorIcon::None`).
        let (icon_canvas, img_canvas) = run_raw(
            &ctx,
            &mut app,
            0.016,
            true,
            vec![egui::Event::PointerMoved(pos2(640.0, 400.0))],
        );
        assert_eq!(icon_canvas, egui::CursorIcon::None);
        let first_blank_rgba = if cfg!(target_os = "windows") {
            let img =
                img_canvas.expect("Windows should emit blank cursor image for CursorIcon::None");
            assert_eq!(img.size, [16, 16]);
            assert_eq!(img.hotspot, [0, 0]);
            assert_eq!(img.rgba.len(), 16 * 16 * 4);
            assert!(img.rgba.iter().all(|&b| b == 0));
            Some(img.rgba)
        } else {
            assert!(img_canvas.is_none());
            None
        };

        // 2a. Holding Space + pressing Primary shows Grab and clears any custom blank image.
        let (icon_grab, img_grab) = run_raw(
            &ctx,
            &mut app,
            0.032,
            true,
            vec![
                egui::Event::Key {
                    key: egui::Key::Space,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerButton {
                    pos: pos2(640.0, 400.0),
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        assert_eq!(icon_grab, egui::CursorIcon::Grab);
        assert!(img_grab.is_none());

        // 2b. Dragging while holding Space shows Grabbing and activates pan dragging.
        let (icon_grabbing, img_grabbing) = run_raw(
            &ctx,
            &mut app,
            0.048,
            true,
            vec![egui::Event::PointerMoved(pos2(660.0, 410.0))],
        );
        assert_eq!(icon_grabbing, egui::CursorIcon::Grabbing);
        assert!(img_grabbing.is_none());
        assert!(app.view.pan_dragging);

        // 3. Leaving window & losing focus clears stuck pan drag and restores non-None cursor.
        let (icon_outside, img_outside) =
            run_raw(&ctx, &mut app, 0.064, false, vec![egui::Event::PointerGone]);
        assert_ne!(icon_outside, egui::CursorIcon::None);
        assert!(img_outside.is_none());
        assert!(!app.view.pan_dragging);
        assert!(app.view.finger_pan_touch_id.is_none());

        // 4. Re-entering canvas while regaining focus returns to `CursorIcon::None` and re-emits
        // the exact same cached blank cursor image on Windows.
        let (icon_reenter, img_reenter) = run_raw(
            &ctx,
            &mut app,
            0.080,
            true,
            vec![
                egui::Event::Key {
                    key: egui::Key::Space,
                    physical_key: None,
                    pressed: false,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerButton {
                    pos: pos2(680.0, 420.0),
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerMoved(pos2(680.0, 420.0)),
            ],
        );
        assert_eq!(icon_reenter, egui::CursorIcon::None);
        if let Some(first_rgba) = first_blank_rgba {
            let img = img_reenter.expect("Windows should re-emit blank cursor image on re-entry");
            assert!(std::sync::Arc::ptr_eq(&first_rgba, &img.rgba));
        } else {
            assert!(img_reenter.is_none());
        }
    }

    #[test]
    fn shape_can_start_and_extend_outside_page_bounds_while_thumbnail_stays_cropped_to_sheet() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        app.session
            .execute(
                "canvas.setSnapSettings",
                &serde_json::json!({
                    "snap_to_grid": false,
                    "snap_to_alignment_guides": false,
                }),
            )
            .unwrap();
        app.view.shape_insert_mode = true;
        app.view.selected_shape_kind = ShapeKind::Rectangle;
        app.view.fit_requested = false;
        app.view.motion.camera_glide = None;

        // First frame to capture canvas layout & fitted pan/zoom.
        run_editor_frame_with_hooks(&ctx, &mut app, 0.016, Vec::new())
            .drop_without_applying_deltas();
        let canvas_rect = app.view.last_canvas_rect.expect("canvas rect recorded");
        // Align page left edge `(x = 0.0)` with `canvas_rect.center().x` so both
        // an off-page start `(-80.0, 80.0)` and an in-page end `(140.0, 260.0)` sit inside `canvas_rect`.
        app.view.zoom = 0.5;
        app.session.zoom = 0.5;
        app.view.pan = [
            f64::from(canvas_rect.center().x),
            f64::from(canvas_rect.top()) + 40.0,
        ];
        run_editor_frame_with_hooks(&ctx, &mut app, 0.032, Vec::new())
            .drop_without_applying_deltas();

        let xf = page_affine(&app);
        let p_start = xf.to_screen(Point::new(-80.0, 80.0));
        let p_end = xf.to_screen(Point::new(140.0, 260.0));
        let scr_start = pos2(p_start.x as f32, p_start.y as f32);
        let scr_end = pos2(p_end.x as f32, p_end.y as f32);
        assert!(
            canvas_rect.contains(scr_start) && canvas_rect.contains(scr_end),
            "off-page start & in-page end must both be inside interactive canvas rect"
        );

        let preview_out = run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.048,
            vec![
                egui::Event::PointerMoved(scr_start),
                egui::Event::PointerButton {
                    pos: scr_start,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerMoved(scr_end),
            ],
        );
        // Mid-drag preview must extend left of page_rect (not clipped to page boundary!).
        let page_left_x = xf.offset_x as f32;
        let has_overhang_preview = preview_out.shapes.iter().any(|cs| {
            let mut min_x = f32::INFINITY;
            fn scan_min_x(shape: &egui::Shape, min_x: &mut f32) {
                match shape {
                    egui::Shape::Mesh(m) => {
                        for v in &m.vertices {
                            *min_x = min_x.min(v.pos.x);
                        }
                    }
                    egui::Shape::Path(p) => {
                        for pt in &p.points {
                            *min_x = min_x.min(pt.x);
                        }
                    }
                    egui::Shape::Vec(v) => v.iter().for_each(|c| scan_min_x(c, min_x)),
                    _ => {}
                }
            }
            scan_min_x(&cs.shape, &mut min_x);
            min_x < page_left_x - 20.0
        });
        preview_out.drop_without_applying_deltas();
        assert!(
            has_overhang_preview,
            "interactive shape preview must remain visible outside the white page border"
        );

        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.064,
            vec![egui::Event::PointerButton {
                pos: scr_end,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        )
        .drop_without_applying_deltas();

        assert_eq!(app.session.doc.shapes.len(), 1);
        let committed = &app.session.doc.shapes[0];
        assert!(
            (committed.x1 - (-80.0)).abs() < 2.0 && (committed.x2 - 140.0).abs() < 2.0,
            "shape coordinates must not clamp to page boundary: got x1={}, x2={}",
            committed.x1,
            committed.x2
        );
    }

    #[test]
    fn canvas_hit_testing_selects_most_recently_drawn_overlapping_element() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        crate::activate_select_tool(&mut app);

        // Case A: Draw Line Shape 0 FIRST, then crossing FountainPen Stroke SECOND -> Stroke wins at `(200, 210)`.
        app.session
            .execute(
                "shape.insert",
                &serde_json::json!({
                    "kind": "Line",
                    "x1": 140.0,
                    "y1": 200.0,
                    "x2": 260.0,
                    "y2": 220.0,
                }),
            )
            .unwrap();
        let stroke_top = app
            .session
            .execute(
                "stroke.draw",
                &serde_json::json!({
                    "kind": "FountainPen",
                    "points": [
                        { "x": 140.0, "y": 220.0, "pressure": 0.7 },
                        { "x": 260.0, "y": 200.0, "pressure": 0.7 }
                    ]
                }),
            )
            .unwrap()["strokeId"]
            .as_u64()
            .unwrap();

        // Case B: Draw FountainPen Stroke FIRST, then crossing Line Shape 1 SECOND -> Shape 1 wins at `(400, 210)`.
        app.session
            .execute(
                "stroke.draw",
                &serde_json::json!({
                    "kind": "FountainPen",
                    "points": [
                        { "x": 340.0, "y": 220.0, "pressure": 0.7 },
                        { "x": 460.0, "y": 200.0, "pressure": 0.7 }
                    ]
                }),
            )
            .unwrap();
        app.session
            .execute(
                "shape.insert",
                &serde_json::json!({
                    "kind": "Line",
                    "x1": 340.0,
                    "y1": 200.0,
                    "x2": 460.0,
                    "y2": 220.0,
                }),
            )
            .unwrap();

        // Case C: Overlapping filled squares of equal size -> newer Shape 3 wins at `(275, 400)`.
        for x_offset in [200.0_f64, 230.0_f64] {
            app.session
                .execute(
                    "shape.insert",
                    &serde_json::json!({
                        "kind": "Rectangle",
                        "x1": x_offset,
                        "y1": 340.0,
                        "x2": x_offset + 120.0,
                        "y2": 460.0,
                        "fill_color": papercraft_color::Color::from_rgba8(0x44, 0x88, 0xCC, 255),
                    }),
                )
                .unwrap();
        }

        // Render once so caches populate cleanly.
        run_editor_frame_with_hooks(&ctx, &mut app, 0.016, Vec::new())
            .drop_without_applying_deltas();

        let xf = page_affine(&app);
        let click_at = |ctx: &egui::Context, app: &mut PaperCraftApp, t: f64, px: f64, py: f64| {
            let s = xf.to_screen(Point::new(px, py));
            let pos = pos2(s.x as f32, s.y as f32);
            run_editor_frame_with_hooks(
                ctx,
                app,
                t,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            )
            .drop_without_applying_deltas();
        };

        // At `(200, 210)`, stroke_top (`z=2`) was drawn AFTER Shape 0 (`z=1`) -> must win!
        click_at(&ctx, &mut app, 0.032, 200.0, 210.0);
        assert_eq!(
            app.view.selected_object,
            Some(SelectedObject::Stroke(StrokeId(stroke_top)))
        );

        app.view.clear_selection();
        run_editor_frame_with_hooks(&ctx, &mut app, 0.040, Vec::new())
            .drop_without_applying_deltas();

        // At `(400, 210)`, Shape 1 (`z=4`) was drawn AFTER the second stroke (`z=3`) -> Shape 1 must win!
        click_at(&ctx, &mut app, 0.048, 400.0, 210.0);
        assert_eq!(app.view.selected_object, Some(SelectedObject::Shape(1)));

        app.view.clear_selection();
        run_editor_frame_with_hooks(&ctx, &mut app, 0.056, Vec::new())
            .drop_without_applying_deltas();

        // At `(275, 400)`, filled Shape 3 (`z=6`) sits on top of same-sized filled Shape 2 (`z=5`).
        click_at(&ctx, &mut app, 0.064, 275.0, 400.0);
        assert_eq!(app.view.selected_object, Some(SelectedObject::Shape(3)));
    }

    #[test]
    fn live_ribbon_cache_reuses_frozen_prefix_mesh_across_tail_updates() {
        let mut session = papercraft_engine::Session::default();
        session.begin_live_stroke(StrokeSample::from_xy_pressure(20.0, 20.0, 0.7));
        for i in 1..120 {
            let x = 20.0 + f64::from(i) * 4.0;
            let y = 20.0 + (f64::from(i) * 0.1).sin() * 12.0;
            let mut sample = StrokeSample::from_xy_pressure(x, y, 0.7);
            sample.time_ms = f64::from(i) * 4.0;
            session.update_live_stroke(sample);
        }
        let xf = Affine2::new(1.0, 0.0, 0.0);
        let color_ctx = (UiTheme::Light, false, PaperColor::PureWhite);
        let mut cache: Option<LiveRibbonCache> = None;

        {
            let live = session.live_stroke.as_ref().expect("live stroke active");
            assert!(live.frozen_preview_len() >= 16);
            update_live_ribbon_cache(&mut cache, live, xf, 1.0, [0.0, 0.0], color_ctx);
        }
        let first_frozen_arc = Arc::clone(
            &cache
                .as_ref()
                .expect("cached live ribbon")
                .frozen
                .as_ref()
                .expect("frozen prefix mesh")
                .mesh,
        );
        assert!(cache.as_ref().unwrap().tail_mesh.is_some());
        assert!(cache.as_ref().unwrap().full_mesh.is_none());

        // Append a few tail samples (fewer than needed to advance frozen boundary).
        for i in 120..124 {
            let x = 20.0 + f64::from(i) * 4.0;
            let mut sample = StrokeSample::from_xy_pressure(x, 25.0, 0.7);
            sample.time_ms = f64::from(i) * 4.0;
            session.update_live_stroke(sample);
        }
        {
            let live = session.live_stroke.as_ref().expect("live stroke active");
            update_live_ribbon_cache(&mut cache, live, xf, 1.0, [0.0, 0.0], color_ctx);
        }
        let second_frozen_arc = Arc::clone(
            &cache
                .as_ref()
                .expect("cached live ribbon")
                .frozen
                .as_ref()
                .expect("frozen prefix mesh")
                .mesh,
        );
        assert!(
            Arc::ptr_eq(&first_frozen_arc, &second_frozen_arc),
            "expected frozen prefix mesh Arc to be reused without re-tessellating"
        );
    }

    #[test]
    fn draw_and_hold_respects_custom_hold_delay_and_disable_toggle() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        app.session
            .execute("tool.select", &serde_json::json!({ "tool": "FountainPen" }))
            .unwrap();
        let xf = page_affine(&app);
        let circle_events = |center: Point, radius: f64| -> (Vec<egui::Event>, Pos2) {
            let count = 36usize;
            let pts: Vec<Pos2> = (0..=count)
                .map(|i| {
                    let ang = (i as f64 / count as f64) * std::f64::consts::TAU;
                    let s = xf.to_screen(Point::new(
                        center.x + radius * ang.cos(),
                        center.y + radius * ang.sin(),
                    ));
                    pos2(s.x as f32, s.y as f32)
                })
                .collect();
            let mut events = vec![
                egui::Event::PointerMoved(pts[0]),
                egui::Event::PointerButton {
                    pos: pts[0],
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ];
            for p in &pts[1..] {
                events.push(egui::Event::PointerMoved(*p));
            }
            (events, *pts.last().unwrap())
        };

        // 1. Fast hold delay (250 ms) snaps promptly after 0.30s.
        app.session
            .execute(
                "pen.setDrawAndHold",
                &serde_json::json!({ "enabled": true, "delay_ms": 250 }),
            )
            .unwrap();
        let (ev1, last1) = circle_events(Point::new(300.0, 300.0), 80.0);
        run_editor_frame_with_hooks(&ctx, &mut app, 1.0, ev1).drop_without_applying_deltas();
        run_editor_frame_with_hooks(&ctx, &mut app, 1.30, Vec::new())
            .drop_without_applying_deltas();
        assert!(
            app.session
                .live_stroke
                .as_ref()
                .is_some_and(|l| l.recognized_shape.is_some()),
            "250ms hold delay must snap circle after 0.30s"
        );
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            1.35,
            vec![egui::Event::PointerButton {
                pos: last1,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        )
        .drop_without_applying_deltas();
        assert_eq!(app.session.doc.shapes.len(), 1);

        // 2. Slow hold delay (1500 ms) must not snap at 0.85s, but must snap at 1.55s.
        app.session
            .execute(
                "pen.setDrawAndHold",
                &serde_json::json!({ "enabled": true, "delay_ms": 1500 }),
            )
            .unwrap();
        let (ev2, last2) = circle_events(Point::new(480.0, 300.0), 80.0);
        run_editor_frame_with_hooks(&ctx, &mut app, 2.0, ev2).drop_without_applying_deltas();
        run_editor_frame_with_hooks(&ctx, &mut app, 2.85, Vec::new())
            .drop_without_applying_deltas();
        assert!(
            app.session
                .live_stroke
                .as_ref()
                .is_some_and(|l| l.recognized_shape.is_none()),
            "1500ms hold delay must not snap at 0.85s"
        );
        run_editor_frame_with_hooks(&ctx, &mut app, 3.55, Vec::new())
            .drop_without_applying_deltas();
        assert!(
            app.session
                .live_stroke
                .as_ref()
                .is_some_and(|l| l.recognized_shape.is_some()),
            "1500ms hold delay must snap after 1.55s"
        );
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            3.60,
            vec![egui::Event::PointerButton {
                pos: last2,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        )
        .drop_without_applying_deltas();
        assert_eq!(app.session.doc.shapes.len(), 2);

        // 3. Disabled Draw & Hold keeps stroke freehand even after >2s.
        app.session
            .execute(
                "pen.setDrawAndHold",
                &serde_json::json!({ "enabled": false, "delay_ms": 200 }),
            )
            .unwrap();
        let (ev3, last3) = circle_events(Point::new(360.0, 520.0), 80.0);
        run_editor_frame_with_hooks(&ctx, &mut app, 4.0, ev3).drop_without_applying_deltas();
        run_editor_frame_with_hooks(&ctx, &mut app, 6.20, Vec::new())
            .drop_without_applying_deltas();
        assert!(
            app.session
                .live_stroke
                .as_ref()
                .is_some_and(|l| l.recognized_shape.is_none()),
            "disabled Draw & Hold must not recognize shape"
        );
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            6.25,
            vec![egui::Event::PointerButton {
                pos: last3,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        )
        .drop_without_applying_deltas();
        assert_eq!(app.session.doc.shapes.len(), 2);
        assert_eq!(app.session.doc.strokes.len(), 1);
    }

    #[test]
    fn selection_move_snaps_to_grid_and_alignment_guides_and_alt_bypasses() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        app.session
            .execute(
                "page.setTemplate",
                &serde_json::json!({ "template": "Grid" }),
            )
            .unwrap();
        app.session
            .execute(
                "shape.insert",
                &serde_json::json!({
                    "kind": "Rectangle",
                    "x1": 100.0,
                    "y1": 100.0,
                    "x2": 180.0,
                    "y2": 180.0,
                }),
            )
            .unwrap();
        app.session
            .execute(
                "shape.insert",
                &serde_json::json!({
                    "kind": "Rectangle",
                    "x1": 200.0,
                    "y1": 220.0,
                    "x2": 300.0,
                    "y2": 320.0,
                }),
            )
            .unwrap();
        app.session
            .execute(
                "canvas.setSnapSettings",
                &serde_json::json!({
                    "snap_to_grid": true,
                    "snap_to_alignment_guides": false,
                }),
            )
            .unwrap();
        crate::activate_select_tool(&mut app);
        set_selection(&mut app, vec![SelectedObject::Shape(0)]);
        run_editor_frame_with_hooks(&ctx, &mut app, 0.02, Vec::new())
            .drop_without_applying_deltas();

        let xf = page_affine(&app);
        let to_scr = |px: f64, py: f64| -> Pos2 {
            let s = xf.to_screen(Point::new(px, py));
            pos2(s.x as f32, s.y as f32)
        };
        let p0 = to_scr(140.0, 140.0);
        let p1 = to_scr(162.0, 159.0); // delta (+22, +19) -> raw (122, 119), grid snap -> (120, 120)
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.05,
            vec![
                egui::Event::PointerMoved(p0),
                egui::Event::PointerButton {
                    pos: p0,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerMoved(p1),
            ],
        )
        .drop_without_applying_deltas();
        assert!((app.session.doc.shapes[0].x1 - 120.0).abs() < 1e-3);
        assert!((app.session.doc.shapes[0].y1 - 120.0).abs() < 1e-3);
        assert!(!app.view.active_snap_guides.is_empty());

        // Hold Alt mid-drag without moving pointer -> bypasses snap cleanly.
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.08,
            vec![egui::Event::ModifiersChanged(egui::Modifiers::ALT)],
        )
        .drop_without_applying_deltas();
        assert!((app.session.doc.shapes[0].x1 - 122.0).abs() < 1e-3);
        assert!((app.session.doc.shapes[0].y1 - 119.0).abs() < 1e-3);
        assert!(app.view.active_snap_guides.is_empty());

        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.10,
            vec![
                egui::Event::ModifiersChanged(egui::Modifiers::NONE),
                egui::Event::PointerButton {
                    pos: p1,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        )
        .drop_without_applying_deltas();

        // Enable alignment guides only and align rect_a's left edge (200) and center Y (270) with rect_b.
        app.session
            .execute(
                "canvas.setSnapSettings",
                &serde_json::json!({
                    "snap_to_grid": false,
                    "snap_to_alignment_guides": true,
                }),
            )
            .unwrap();
        let cur_cx = (app.session.doc.shapes[0].x1 + app.session.doc.shapes[0].x2) * 0.5;
        let cur_cy = (app.session.doc.shapes[0].y1 + app.session.doc.shapes[0].y2) * 0.5;
        let start_pt = to_scr(cur_cx, cur_cy);
        // Move so raw min_x = 203.0 (near 200.0) and raw center_y = 272.0 (near 270.0).
        let target_pt = to_scr(cur_cx + (203.0 - app.session.doc.shapes[0].x1), 272.0);
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.14,
            vec![
                egui::Event::PointerMoved(start_pt),
                egui::Event::PointerButton {
                    pos: start_pt,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerMoved(target_pt),
            ],
        )
        .drop_without_applying_deltas();
        let moved = &app.session.doc.shapes[0];
        let moved_cy = (moved.y1 + moved.y2) * 0.5;
        assert!((moved.x1 - 200.0).abs() < 1e-3, "got x1={}", moved.x1);
        assert!((moved_cy - 270.0).abs() < 1e-3, "got cy={moved_cy}");
        assert!(app.view.active_snap_guides.lines.iter().any(|l| matches!(
            l,
            crate::snap::SnapGuideLine::Vertical {
                kind: crate::snap::SnapGuideKind::Alignment,
                ..
            }
        )));

        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.16,
            vec![egui::Event::PointerButton {
                pos: target_pt,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        )
        .drop_without_applying_deltas();
        assert!(app.view.active_snap_guides.is_empty());
    }

    #[test]
    fn selection_resize_snaps_edges_to_grid_and_sibling_alignment() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        app.session
            .execute(
                "page.setTemplate",
                &serde_json::json!({ "template": "Grid" }),
            )
            .unwrap();
        app.session
            .execute(
                "shape.insert",
                &serde_json::json!({
                    "kind": "Rectangle",
                    "x1": 96.0,
                    "y1": 96.0,
                    "x2": 192.0,
                    "y2": 192.0,
                    "width": 2.0,
                }),
            )
            .unwrap();
        app.session
            .execute(
                "canvas.setSnapSettings",
                &serde_json::json!({
                    "snap_to_grid": true,
                    "snap_to_alignment_guides": true,
                }),
            )
            .unwrap();
        crate::activate_select_tool(&mut app);
        set_selection(&mut app, vec![SelectedObject::Shape(0)]);
        run_editor_frame_with_hooks(&ctx, &mut app, 0.02, Vec::new())
            .drop_without_applying_deltas();

        let painter = ctx.layer_painter(egui::LayerId::background());
        let xf = page_affine(&app);
        let b0 = selected_objects_bounds(&app, &painter, xf).unwrap();
        let pivot = b0.left_top();
        let corner = non_text_corner_handles(b0)[3];
        let to_corner = corner - pivot;
        let dragged = pos2(pivot.x + to_corner.x * 1.23, pivot.y + to_corner.y * 1.48);

        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.05,
            vec![
                egui::Event::PointerMoved(corner),
                egui::Event::PointerButton {
                    pos: corner,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerMoved(dragged),
            ],
        )
        .drop_without_applying_deltas();
        let s = &app.session.doc.shapes[0];
        assert!(
            (s.x2 - 216.0).abs() < 1e-2,
            "expected snapped x2=216, got {}",
            s.x2
        );
        assert!(
            (s.y2 - 240.0).abs() < 1e-2,
            "expected snapped y2=240, got {}",
            s.y2
        );

        // Shift mid-drag keeps 1:1 square aspect ratio while snapping.
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.08,
            vec![egui::Event::ModifiersChanged(egui::Modifiers::SHIFT)],
        )
        .drop_without_applying_deltas();
        let s_prop = &app.session.doc.shapes[0];
        let w = (s_prop.x2 - s_prop.x1).abs();
        let h = (s_prop.y2 - s_prop.y1).abs();
        assert!((w - h).abs() < 1e-2, "expected 1:1 ratio, got w={w}, h={h}");

        // Alt mid-drag bypasses snapping cleanly.
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.10,
            vec![egui::Event::ModifiersChanged(egui::Modifiers::ALT)],
        )
        .drop_without_applying_deltas();
        let s_alt = &app.session.doc.shapes[0];
        assert!((s_alt.x2 - 216.0).abs() > 0.5, "Alt must bypass grid snap");
        assert!(app.view.active_snap_guides.is_empty());

        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.12,
            vec![egui::Event::PointerButton {
                pos: dragged,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::ALT,
            }],
        )
        .drop_without_applying_deltas();
    }

    #[test]
    fn shape_draw_snaps_start_and_end_to_grid_and_alt_bypasses_without_centering() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        app.session
            .execute(
                "page.setTemplate",
                &serde_json::json!({ "template": "Grid" }),
            )
            .unwrap();
        app.session
            .execute(
                "canvas.setSnapSettings",
                &serde_json::json!({
                    "snap_to_grid": true,
                    "snap_to_alignment_guides": false,
                }),
            )
            .unwrap();
        app.view.shape_insert_mode = true;
        app.view.selected_shape_kind = ShapeKind::Rectangle;
        let xf = page_affine(&app);
        let to_scr = |px: f64, py: f64| -> Pos2 {
            let s = xf.to_screen(Point::new(px, py));
            pos2(s.x as f32, s.y as f32)
        };

        let p0 = to_scr(98.0, 122.0);
        let p1 = to_scr(190.0, 219.0);
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.05,
            vec![
                egui::Event::PointerMoved(p0),
                egui::Event::PointerButton {
                    pos: p0,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerMoved(p1),
                egui::Event::PointerButton {
                    pos: p1,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        )
        .drop_without_applying_deltas();
        assert_eq!(app.session.doc.shapes.len(), 1);
        let snapped = &app.session.doc.shapes[0];
        assert!((snapped.x1 - 96.0).abs() < 1e-2);
        assert!((snapped.y1 - 120.0).abs() < 1e-2);
        assert!((snapped.x2 - 192.0).abs() < 1e-2);
        assert!((snapped.y2 - 216.0).abs() < 1e-2);

        // With Alt held while snap is enabled: bypasses snap AND does not draw from center.
        app.view.shape_insert_mode = true;
        app.view.selected_shape_kind = ShapeKind::Rectangle;
        let a0 = to_scr(100.0, 100.0);
        let a1 = to_scr(190.0, 219.0);
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.10,
            vec![
                egui::Event::ModifiersChanged(egui::Modifiers::ALT),
                egui::Event::PointerMoved(a0),
                egui::Event::PointerButton {
                    pos: a0,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::ALT,
                },
                egui::Event::PointerMoved(a1),
                egui::Event::PointerButton {
                    pos: a1,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::ALT,
                },
            ],
        )
        .drop_without_applying_deltas();
        assert_eq!(app.session.doc.shapes.len(), 2);
        let free = &app.session.doc.shapes[1];
        assert!((free.x1 - 100.0).abs() < 1e-1, "got x1={}", free.x1);
        assert!((free.y1 - 100.0).abs() < 1e-1, "got y1={}", free.y1);
        assert!((free.x2 - 190.0).abs() < 1e-1, "got x2={}", free.x2);
        assert!((free.y2 - 219.0).abs() < 1e-1, "got y2={}", free.y2);
    }

    #[test]
    fn draw_and_hold_defaults_to_fast_active_and_preserves_stylus_line_and_shape_thickness() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        assert!(app.session.prefs.draw_and_hold_enabled);
        assert_eq!(app.session.prefs.draw_and_hold_delay_ms, 350);

        app.session
            .execute("tool.select", &serde_json::json!({ "tool": "FountainPen" }))
            .unwrap();
        app.session
            .execute(
                "pen.setSettings",
                &serde_json::json!({ "kind": "FountainPen", "size": 14.0 }),
            )
            .unwrap();

        let xf = page_affine(&app);
        let to_scr = |px: f64, py: f64| -> Pos2 {
            let s = xf.to_screen(Point::new(px, py));
            pos2(s.x as f32, s.y as f32)
        };

        // 1. Default native Fast (350 ms) snaps a circle at 0.40s while keeping 14.0 pt width.
        let center = Point::new(280.0, 260.0);
        let radius = 75.0_f64;
        let circle_pts: Vec<Pos2> = (0..=36)
            .map(|i| {
                let ang = (i as f64 / 36.0) * std::f64::consts::TAU;
                to_scr(center.x + radius * ang.cos(), center.y + radius * ang.sin())
            })
            .collect();
        let mut circle_events = vec![
            egui::Event::PointerMoved(circle_pts[0]),
            egui::Event::PointerButton {
                pos: circle_pts[0],
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ];
        for p in &circle_pts[1..] {
            circle_events.push(egui::Event::PointerMoved(*p));
        }
        run_editor_frame_with_hooks(&ctx, &mut app, 1.0, circle_events)
            .drop_without_applying_deltas();
        run_editor_frame_with_hooks(&ctx, &mut app, 1.40, Vec::new())
            .drop_without_applying_deltas();
        assert!(
            app.session
                .live_stroke
                .as_ref()
                .and_then(|l| l.recognized_shape.as_ref())
                .is_some_and(|s| (s.width - 14.0).abs() < 0.05),
            "default native Fast Draw & Hold should snap circle with 14.0 width by 0.40s"
        );
        let last_circle = *circle_pts.last().unwrap();
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            1.45,
            vec![egui::Event::PointerButton {
                pos: last_circle,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        )
        .drop_without_applying_deltas();
        assert_eq!(app.session.doc.shapes.len(), 1);
        assert!(
            (app.session.doc.shapes[0].width - 14.0).abs() < 0.05,
            "committed recognized shape must keep 14.0 width, got {}",
            app.session.doc.shapes[0].width
        );

        // 2. Stylus straight line hold preserves body pressure (~0.85) despite low touchdown/lift-off force.
        let dev = egui::TouchDeviceId(0);
        let pen_id = egui::TouchId(7);
        let mut touch_events = vec![egui::Event::Touch {
            device_id: dev,
            id: pen_id,
            phase: egui::TouchPhase::Start,
            pos: to_scr(100.0, 420.0),
            force: Some(0.04),
        }];
        for step in 1..=9 {
            touch_events.push(egui::Event::Touch {
                device_id: dev,
                id: pen_id,
                phase: egui::TouchPhase::Move,
                pos: to_scr(100.0 + f64::from(step) * 30.0, 420.0),
                force: Some(0.85),
            });
        }
        run_editor_frame_with_hooks(&ctx, &mut app, 2.0, touch_events)
            .drop_without_applying_deltas();
        // Hold motionless for 0.68s (>= 0.35s + 0.28s) to trigger straight-line lock.
        run_editor_frame_with_hooks(&ctx, &mut app, 2.68, Vec::new())
            .drop_without_applying_deltas();
        assert!(
            app.session
                .live_stroke
                .as_ref()
                .is_some_and(|l| l.straight_line_locked),
            "expected stylus hold to lock straight line by 0.68s under default Fast preset"
        );
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            2.72,
            vec![egui::Event::Touch {
                device_id: dev,
                id: pen_id,
                phase: egui::TouchPhase::End,
                pos: to_scr(371.0, 420.0),
                force: Some(0.03),
            }],
        )
        .drop_without_applying_deltas();
        assert_eq!(app.session.doc.strokes.len(), 1);
        let straight = &app.session.doc.strokes[0];
        assert!((straight.pen.size - 14.0).abs() < 1e-4);
        assert!(
            straight.smoothed_points.iter().all(|s| s.pressure >= 0.75),
            "straightened stylus line must preserve body pressure (>= 0.75), got {:?}",
            straight.smoothed_points
        );
    }

    #[test]
    fn draw_and_hold_tilted_oval_and_default_soft_corners_behave_smoothly() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        assert_eq!(
            app.view.shape_curve,
            GeometricShape::DEFAULT_SOFT_CORNER_CURVE
        );

        app.session
            .execute("tool.select", &serde_json::json!({ "tool": "FountainPen" }))
            .unwrap();
        let xf = page_affine(&app);
        let to_scr = |px: f64, py: f64| -> Pos2 {
            let s = xf.to_screen(Point::new(px, py));
            pos2(s.x as f32, s.y as f32)
        };

        // 1. Draw & Hold a tilted, slightly imperfect oval -> snaps to smooth Ellipse (not Polygon/Rectangle).
        let theta = (-68.0_f64).to_radians();
        let (st, ct) = theta.sin_cos();
        let oval_pts: Vec<Pos2> = (0..=44)
            .map(|i| {
                let a = std::f64::consts::TAU * (i as f64 / 44.0);
                let x = (88.0 + 4.0 * (3.0 * a).sin()) * a.cos();
                let y = (46.0 + 3.0 * (2.0 * a).cos()) * a.sin();
                to_scr(240.0 + x * ct - y * st, 240.0 + x * st + y * ct)
            })
            .collect();
        let mut oval_events = vec![
            egui::Event::PointerMoved(oval_pts[0]),
            egui::Event::PointerButton {
                pos: oval_pts[0],
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ];
        for p in &oval_pts[1..] {
            oval_events.push(egui::Event::PointerMoved(*p));
        }
        run_editor_frame_with_hooks(&ctx, &mut app, 1.0, oval_events)
            .drop_without_applying_deltas();
        run_editor_frame_with_hooks(&ctx, &mut app, 1.50, Vec::new())
            .drop_without_applying_deltas();
        assert!(
            app.session
                .live_stroke
                .as_ref()
                .and_then(|l| l.recognized_shape.as_ref())
                .is_some_and(|s| s.kind == ShapeKind::Ellipse),
            "expected tilted imperfect oval to snap to Ellipse"
        );
        let last_oval = *oval_pts.last().unwrap();
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            1.55,
            vec![egui::Event::PointerButton {
                pos: last_oval,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        )
        .drop_without_applying_deltas();
        assert_eq!(app.session.doc.shapes.len(), 1);
        assert_eq!(app.session.doc.shapes[0].kind, ShapeKind::Ellipse);

        // 2. Draw & Hold a rectangle -> defaults to subtle corner curve > 0, adjustable down to 0.
        let rect_verts = [
            (120.0, 360.0),
            (280.0, 360.0),
            (280.0, 460.0),
            (120.0, 460.0),
            (120.0, 360.0),
        ];
        let mut rect_pts = Vec::new();
        for w in rect_verts.windows(2) {
            for s in 0..8 {
                let t = f64::from(s) / 8.0;
                rect_pts.push(to_scr(
                    w[0].0 + (w[1].0 - w[0].0) * t,
                    w[0].1 + (w[1].1 - w[0].1) * t,
                ));
            }
        }
        rect_pts.push(to_scr(rect_verts[0].0, rect_verts[0].1));
        let mut rect_events = vec![
            egui::Event::PointerMoved(rect_pts[0]),
            egui::Event::PointerButton {
                pos: rect_pts[0],
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ];
        for p in &rect_pts[1..] {
            rect_events.push(egui::Event::PointerMoved(*p));
        }
        run_editor_frame_with_hooks(&ctx, &mut app, 2.0, rect_events)
            .drop_without_applying_deltas();
        run_editor_frame_with_hooks(&ctx, &mut app, 2.50, Vec::new())
            .drop_without_applying_deltas();
        assert!(
            app.session
                .live_stroke
                .as_ref()
                .and_then(|l| l.recognized_shape.as_ref())
                .is_some_and(|s| s.kind == ShapeKind::Rectangle && s.curve > 0.0),
            "expected Draw & Hold rectangle to default to subtle corner curve"
        );
        let last_rect = *rect_pts.last().unwrap();
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            2.55,
            vec![egui::Event::PointerButton {
                pos: last_rect,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        )
        .drop_without_applying_deltas();
        assert_eq!(app.session.doc.shapes.len(), 2);
        assert_eq!(app.session.doc.shapes[1].kind, ShapeKind::Rectangle);
        assert!(
            (3.0..=12.0).contains(&app.session.doc.shapes[1].curve),
            "got curve={}",
            app.session.doc.shapes[1].curve
        );
        assert_no_duplicate_polygon_vertices(&app.session.doc.shapes[1]);

        app.session
            .execute(
                "shape.update",
                &serde_json::json!({ "index": 1, "curve": 0.0 }),
            )
            .unwrap();
        assert_eq!(app.session.doc.shapes[1].curve, 0.0);
        assert_eq!(app.session.doc.shapes[1].path_segments()[0].0.len(), 4);

        // 3. Interactive Shape tool defaults to DEFAULT_SOFT_CORNER_CURVE for new rectangles.
        app.view.shape_insert_mode = true;
        app.view.selected_shape_kind = ShapeKind::Rectangle;
        let s0 = to_scr(320.0, 360.0);
        let s1 = to_scr(460.0, 460.0);
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            2.60,
            vec![
                egui::Event::PointerMoved(s0),
                egui::Event::PointerButton {
                    pos: s0,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerMoved(s1),
                egui::Event::PointerButton {
                    pos: s1,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        )
        .drop_without_applying_deltas();
        assert_eq!(app.session.doc.shapes.len(), 3);
        assert_eq!(app.session.doc.shapes[2].kind, ShapeKind::Rectangle);
        assert!(
            (app.session.doc.shapes[2].curve - GeometricShape::DEFAULT_SOFT_CORNER_CURVE).abs()
                < 1e-6
        );
        assert_no_duplicate_polygon_vertices(&app.session.doc.shapes[2]);
    }

    #[test]
    fn scribble_to_erase_erases_strokes_on_lift_supports_undo_and_respects_toggle() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        app.session
            .execute("tool.select", &serde_json::json!({ "tool": "BallPen" }))
            .unwrap();
        let target_id = app
            .session
            .commit_raw_stroke(
                PenSettings::ball_pen(),
                vec![
                    StrokeSample::from_xy_pressure(180.0, 220.0, 0.7),
                    StrokeSample::from_xy_pressure(280.0, 220.0, 0.7),
                ],
            )
            .unwrap();
        assert_eq!(app.session.doc.strokes.len(), 1);

        let xf = page_affine(&app);
        let to_scr = |x: f64, y: f64| {
            let s = xf.to_screen(Point::new(x, y));
            pos2(s.x as f32, s.y as f32)
        };
        let scribble = [
            to_scr(185.0, 210.0),
            to_scr(275.0, 214.0),
            to_scr(188.0, 221.0),
            to_scr(272.0, 226.0),
            to_scr(190.0, 232.0),
        ];
        let mut time_s = 1.0_f64;
        for (idx, &pt) in scribble.iter().enumerate() {
            let mut evs = vec![egui::Event::PointerMoved(pt)];
            if idx == 0 {
                evs.push(egui::Event::PointerButton {
                    pos: pt,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                });
            }
            time_s += 0.06;
            let out_step = run_editor_frame_with_hooks(&ctx, &mut app, time_s, evs);
            let mut step_texts = Vec::new();
            for cs in &out_step.shapes {
                collect_text_strings(&cs.shape, &mut step_texts);
            }
            assert!(
                !step_texts.iter().any(|t| t.contains("Release to erase")),
                "scribble-to-erase must not show selection/release popup text"
            );
            out_step.drop_without_applying_deltas();
        }
        assert_eq!(
            app.session
                .live_stroke
                .as_ref()
                .and_then(|l| l.scribble_erase_plan.as_ref())
                .map(|p| p.stroke_ids.clone()),
            Some(vec![target_id])
        );

        // Holding after scribble must not snap into Draw & Hold shape/line.
        let out_hold = run_editor_frame_with_hooks(&ctx, &mut app, time_s + 0.9, Vec::new());
        out_hold.drop_without_applying_deltas();
        assert!(
            app.session
                .live_stroke
                .as_ref()
                .is_some_and(|l| l.recognized_shape.is_none() && !l.straight_line_locked)
        );

        // Lifting the pen immediately erases the touched stroke without committing the scribble.
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            time_s + 0.95,
            vec![egui::Event::PointerButton {
                pos: *scribble.last().unwrap(),
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        )
        .drop_without_applying_deltas();
        assert!(app.session.doc.strokes.is_empty());
        assert!(!app.view.scribble_erase_ghosts.is_empty());

        // Undo restores the erased stroke cleanly.
        app.session
            .execute("edit.undo", &serde_json::Value::Null)
            .unwrap();
        assert_eq!(app.session.doc.strokes.len(), 1);
        assert_eq!(app.session.doc.strokes[0].id, target_id);

        // Drawing the same zigzag slowly (> 450ms per pass) keeps both strokes intact as ink.
        for (idx, &pt) in scribble.iter().enumerate() {
            let mut evs = vec![egui::Event::PointerMoved(pt)];
            if idx == 0 {
                evs.push(egui::Event::PointerButton {
                    pos: pt,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                });
            }
            time_s += 0.55;
            run_editor_frame_with_hooks(&ctx, &mut app, time_s, evs).drop_without_applying_deltas();
        }
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            time_s + 0.05,
            vec![egui::Event::PointerButton {
                pos: *scribble.last().unwrap(),
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        )
        .drop_without_applying_deltas();
        assert_eq!(app.session.doc.strokes.len(), 2);
    }

    fn test_touch(id: u64, phase: egui::TouchPhase, pos: Pos2) -> egui::Event {
        egui::Event::Touch {
            device_id: egui::TouchDeviceId(1),
            id: egui::TouchId(id),
            phase,
            pos,
            force: None,
        }
    }

    fn run_multi_finger_tap(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        start_t: f64,
        positions: &[Pos2],
        base_id: u64,
        stagger_s: f64,
        hold_s: f64,
    ) -> f64 {
        let mut t = start_t;
        if stagger_s <= 0.0 {
            let start_events: Vec<_> = positions
                .iter()
                .enumerate()
                .map(|(i, &pos)| test_touch(base_id + i as u64, egui::TouchPhase::Start, pos))
                .collect();
            run_editor_frame_with_hooks(ctx, app, t, start_events).drop_without_applying_deltas();
        } else {
            for (i, &pos) in positions.iter().enumerate() {
                if i > 0 {
                    t += stagger_s;
                }
                run_editor_frame_with_hooks(
                    ctx,
                    app,
                    t,
                    vec![test_touch(base_id + i as u64, egui::TouchPhase::Start, pos)],
                )
                .drop_without_applying_deltas();
            }
        }
        t += hold_s.max(0.016);
        let end_events: Vec<_> = positions
            .iter()
            .enumerate()
            .map(|(i, &pos)| test_touch(base_id + i as u64, egui::TouchPhase::End, pos))
            .collect();
        run_editor_frame_with_hooks(ctx, app, t, end_events).drop_without_applying_deltas();
        t + 0.016
    }

    #[test]
    fn two_finger_tap_undoes_and_three_finger_tap_redoes_in_both_stylus_modes() {
        for stylus_only in [true, false] {
            let ctx = egui::Context::default();
            let mut app = setup_editor_app(&ctx);
            app.session.prefs.stylus_only_drawing = stylus_only;
            app.view.motion.camera_glide = None;
            app.view.motion.fit_glide_requested = false;
            run_editor_frame_with_hooks(&ctx, &mut app, 0.016, Vec::new())
                .drop_without_applying_deltas();

            let s1 = app
                .session
                .commit_raw_stroke(
                    PenSettings::fountain_pen(),
                    vec![
                        StrokeSample::from_xy_pressure(100.0, 140.0, 0.7),
                        StrokeSample::from_xy_pressure(180.0, 140.0, 0.7),
                    ],
                )
                .unwrap();
            let s2 = app
                .session
                .commit_raw_stroke(
                    PenSettings::fountain_pen(),
                    vec![
                        StrokeSample::from_xy_pressure(100.0, 200.0, 0.7),
                        StrokeSample::from_xy_pressure(180.0, 200.0, 0.7),
                    ],
                )
                .unwrap();
            assert_eq!(app.session.doc.strokes.len(), 2);

            let zoom_before = app.view.zoom;
            let pan_before = app.view.pan;

            // Simultaneous two-finger tap undoes the second stroke without moving camera.
            let mut t = run_multi_finger_tap(
                &ctx,
                &mut app,
                0.10,
                &[pos2(420.0, 320.0), pos2(490.0, 320.0)],
                10,
                0.0,
                0.04,
            );
            assert_eq!(app.session.doc.strokes.len(), 1);
            assert_eq!(app.session.doc.strokes[0].id, s1);
            assert!(app.session.history.can_redo());
            assert!((app.view.zoom - zoom_before).abs() < 1e-6);
            assert!((app.view.pan[0] - pan_before[0]).abs() < 1e-6);
            assert!((app.view.pan[1] - pan_before[1]).abs() < 1e-6);

            // Staggered second two-finger tap undoes the first stroke as well.
            t = run_multi_finger_tap(
                &ctx,
                &mut app,
                t + 0.05,
                &[pos2(430.0, 330.0), pos2(510.0, 335.0)],
                20,
                0.04,
                0.04,
            );
            assert!(app.session.doc.strokes.is_empty());

            // Tapping again with an empty undo stack is a safe no-op.
            t = run_multi_finger_tap(
                &ctx,
                &mut app,
                t + 0.05,
                &[pos2(430.0, 330.0), pos2(510.0, 335.0)],
                30,
                0.0,
                0.03,
            );
            assert!(app.session.doc.strokes.is_empty());

            // Staggered three-finger tap (even with asymmetric third-finger placement) redoes cleanly.
            t = run_multi_finger_tap(
                &ctx,
                &mut app,
                t + 0.05,
                &[pos2(380.0, 310.0), pos2(445.0, 310.0), pos2(540.0, 360.0)],
                40,
                0.035,
                0.04,
            );
            assert_eq!(app.session.doc.strokes.len(), 1);
            assert_eq!(app.session.doc.strokes[0].id, s1);
            assert!((app.view.zoom - zoom_before).abs() < 1e-6);
            assert!((app.view.pan[0] - pan_before[0]).abs() < 1e-6);
            assert!((app.view.pan[1] - pan_before[1]).abs() < 1e-6);

            // Second three-finger tap (same-frame down & up) redoes the remaining stroke.
            run_editor_frame_with_hooks(
                &ctx,
                &mut app,
                t + 0.05,
                vec![
                    test_touch(50, egui::TouchPhase::Start, pos2(400.0, 320.0)),
                    test_touch(51, egui::TouchPhase::Start, pos2(460.0, 320.0)),
                    test_touch(52, egui::TouchPhase::Start, pos2(520.0, 320.0)),
                    test_touch(50, egui::TouchPhase::End, pos2(400.0, 320.0)),
                    test_touch(51, egui::TouchPhase::End, pos2(460.0, 320.0)),
                    test_touch(52, egui::TouchPhase::End, pos2(520.0, 320.0)),
                ],
            )
            .drop_without_applying_deltas();
            assert_eq!(app.session.doc.strokes.len(), 2);
            assert_eq!(app.session.doc.strokes[1].id, s2);
        }
    }

    #[test]
    fn two_finger_tap_with_touch_drawing_cancels_pen_eraser_and_shape_marks() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        app.session.prefs.stylus_only_drawing = false;
        run_editor_frame_with_hooks(&ctx, &mut app, 0.016, Vec::new())
            .drop_without_applying_deltas();

        // Prepare two strokes: one positioned away from taps, one directly under the eraser test tap.
        let s1 = app
            .session
            .commit_raw_stroke(
                PenSettings::fountain_pen(),
                vec![
                    StrokeSample::from_xy_pressure(100.0, 120.0, 0.7),
                    StrokeSample::from_xy_pressure(220.0, 120.0, 0.7),
                ],
            )
            .unwrap();
        let tap_page = page_affine(&app).to_page(Point::new(450.0, 320.0));
        let s2 = app
            .session
            .commit_raw_stroke(
                PenSettings::fountain_pen(),
                vec![
                    StrokeSample::from_xy_pressure(tap_page.x - 20.0, tap_page.y, 0.7),
                    StrokeSample::from_xy_pressure(tap_page.x + 20.0, tap_page.y, 0.7),
                ],
            )
            .unwrap();
        let s3 = app
            .session
            .commit_raw_stroke(
                PenSettings::fountain_pen(),
                vec![
                    StrokeSample::from_xy_pressure(120.0, 160.0, 0.7),
                    StrokeSample::from_xy_pressure(220.0, 160.0, 0.7),
                ],
            )
            .unwrap();
        assert_eq!(app.session.doc.strokes.len(), 3);

        // 1. Pen tool: staggered 2-finger tap must cancel finger-1 dot and undo s3.
        let mut t = run_multi_finger_tap(
            &ctx,
            &mut app,
            0.10,
            &[pos2(450.0, 320.0), pos2(510.0, 320.0)],
            100,
            0.03,
            0.03,
        );
        assert!(app.session.live_stroke.is_none());
        assert_eq!(
            app.session
                .doc
                .strokes
                .iter()
                .map(|s| s.id)
                .collect::<Vec<_>>(),
            vec![s1, s2]
        );

        // Redo s3 so we can test Eraser landing directly on s2 without erasing s2!
        t = run_multi_finger_tap(
            &ctx,
            &mut app,
            t + 0.05,
            &[pos2(400.0, 260.0), pos2(460.0, 260.0), pos2(520.0, 260.0)],
            110,
            0.02,
            0.03,
        );
        assert_eq!(app.session.doc.strokes.len(), 3);

        // 2. Eraser tool: finger 1 lands right on s2, finger 2 follows 30ms later -> s2 survives, s3 undone!
        app.session
            .execute("tool.select", &serde_json::json!({ "tool": "Eraser" }))
            .unwrap();
        t = run_multi_finger_tap(
            &ctx,
            &mut app,
            t + 0.05,
            &[pos2(450.0, 320.0), pos2(510.0, 320.0)],
            120,
            0.03,
            0.03,
        );
        assert!(app.session.live_eraser.is_none());
        assert_eq!(
            app.session
                .doc
                .strokes
                .iter()
                .map(|s| s.id)
                .collect::<Vec<_>>(),
            vec![s1, s2]
        );
        // Redo back to 3 strokes before remaining tool tests.
        t = run_multi_finger_tap(
            &ctx,
            &mut app,
            t + 0.05,
            &[pos2(360.0, 220.0), pos2(420.0, 220.0), pos2(480.0, 220.0)],
            130,
            0.02,
            0.03,
        );
        assert_eq!(app.session.doc.strokes.len(), 3);

        // 3. Shape insert mode: staggered 2-finger tap inserts no shape and undoes s3.
        app.view.shape_insert_mode = true;
        let _ = run_multi_finger_tap(
            &ctx,
            &mut app,
            t + 0.05,
            &[pos2(420.0, 280.0), pos2(490.0, 280.0)],
            140,
            0.03,
            0.03,
        );
        app.view.shape_insert_mode = false;
        assert!(app.session.doc.shapes.is_empty());
        assert!(app.view.shape_drag_start.is_none());
        assert_eq!(app.session.doc.strokes.len(), 2);
        let _ = (s1, s2, s3);
    }

    #[test]
    fn two_finger_tap_with_touch_drawing_cancels_select_text_ruler_and_post_gone() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        app.session.prefs.stylus_only_drawing = false;
        run_editor_frame_with_hooks(&ctx, &mut app, 0.016, Vec::new())
            .drop_without_applying_deltas();

        let s1 = app
            .session
            .commit_raw_stroke(
                PenSettings::fountain_pen(),
                vec![
                    StrokeSample::from_xy_pressure(100.0, 120.0, 0.7),
                    StrokeSample::from_xy_pressure(220.0, 120.0, 0.7),
                ],
            )
            .unwrap();
        let s2 = app
            .session
            .commit_raw_stroke(
                PenSettings::fountain_pen(),
                vec![
                    StrokeSample::from_xy_pressure(120.0, 160.0, 0.7),
                    StrokeSample::from_xy_pressure(220.0, 160.0, 0.7),
                ],
            )
            .unwrap();
        assert_eq!(app.session.doc.strokes.len(), 2);

        // 4. Select tool: existing selection on s1 must be preserved when staggered 2-finger tap lands on empty canvas!
        app.session
            .execute("tool.select", &serde_json::json!({ "tool": "Select" }))
            .unwrap();
        set_selection(&mut app, vec![SelectedObject::Stroke(s1)]);
        let mut t = run_multi_finger_tap(
            &ctx,
            &mut app,
            0.10,
            &[pos2(600.0, 420.0), pos2(660.0, 420.0)],
            150,
            0.03,
            0.03,
        );
        assert_eq!(app.session.doc.strokes.len(), 1);
        assert_eq!(app.session.doc.strokes[0].id, s1);
        assert_eq!(app.view.selected_objects, vec![SelectedObject::Stroke(s1)]);
        assert!(app.view.selection_drag.is_none());

        // Redo s2 (tapping open canvas away from `s1`'s selection popup) and test Text Insert mode.
        t = run_multi_finger_tap(
            &ctx,
            &mut app,
            t + 0.05,
            &[pos2(540.0, 420.0), pos2(600.0, 420.0), pos2(660.0, 420.0)],
            160,
            0.02,
            0.03,
        );
        assert_eq!(app.session.doc.strokes.len(), 2);
        assert_eq!(app.session.doc.strokes[1].id, s2);
        app.view.text_insert_mode = true;
        t = run_multi_finger_tap(
            &ctx,
            &mut app,
            t + 0.05,
            &[pos2(430.0, 350.0), pos2(500.0, 350.0)],
            170,
            0.03,
            0.03,
        );
        app.view.text_insert_mode = false;
        assert!(!app.view.text_editing);
        assert!(app.session.doc.texts.is_empty());
        assert_eq!(app.session.doc.strokes.len(), 1);

        // 5. Ruler active with drawing tool: staggered 3-finger tap starting directly on ruler center
        // does not displace the ruler and redoes cleanly.
        app.session
            .execute("tool.select", &serde_json::json!({ "tool": "FountainPen" }))
            .unwrap();
        app.view.ruler_active = true;
        app.view.ruler_center = [
            f64::from(app.session.doc.width) * 0.5,
            f64::from(app.session.doc.height) * 0.5,
        ];
        sync_ruler_dimensions_for_camera(&mut app);
        let ruler_origin = app.view.ruler_center;
        let ruler_screen_pt =
            page_affine(&app).to_screen(Point::new(ruler_origin[0], ruler_origin[1]));
        let rpos = pos2(ruler_screen_pt.x as f32, ruler_screen_pt.y as f32);
        t = run_multi_finger_tap(
            &ctx,
            &mut app,
            t + 0.05,
            &[
                rpos,
                pos2(rpos.x + 60.0, rpos.y),
                pos2(rpos.x + 120.0, rpos.y),
            ],
            180,
            0.03,
            0.03,
        );
        assert_eq!(app.session.doc.strokes.len(), 2);
        assert!((app.view.ruler_center[0] - ruler_origin[0]).abs() < 1e-4);
        assert!((app.view.ruler_center[1] - ruler_origin[1]).abs() < 1e-4);
        assert!(app.view.ruler_drag_mode.is_none());

        // 6. Pen tool immediately after PointerGone (simultaneous start where egui `multi_touch()` is None): zero dots!
        app.view.ruler_active = false;
        let after_gone_t = t + 0.25;
        run_editor_frame_with_hooks(&ctx, &mut app, after_gone_t, vec![egui::Event::PointerGone])
            .drop_without_applying_deltas();
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            after_gone_t + 0.02,
            vec![
                test_touch(190, egui::TouchPhase::Start, pos2(420.0, 320.0)),
                test_touch(191, egui::TouchPhase::Start, pos2(480.0, 320.0)),
            ],
        )
        .drop_without_applying_deltas();
        assert!(app.session.live_stroke.is_none());
        assert_eq!(app.session.doc.strokes.len(), 2);
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            after_gone_t + 0.06,
            vec![
                test_touch(190, egui::TouchPhase::End, pos2(420.0, 320.0)),
                test_touch(191, egui::TouchPhase::End, pos2(480.0, 320.0)),
            ],
        )
        .drop_without_applying_deltas();
        assert_eq!(app.session.doc.strokes.len(), 1);
    }

    #[test]
    fn multi_finger_taps_never_conflict_with_pinch_pan_holds_bounces_or_off_canvas() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        app.session.prefs.stylus_only_drawing = false;
        app.view.motion.camera_glide = None;
        app.view.motion.fit_glide_requested = false;
        run_editor_frame_with_hooks(&ctx, &mut app, 0.016, Vec::new())
            .drop_without_applying_deltas();

        app.session
            .commit_raw_stroke(
                PenSettings::fountain_pen(),
                vec![
                    StrokeSample::from_xy_pressure(120.0, 160.0, 0.7),
                    StrokeSample::from_xy_pressure(220.0, 160.0, 0.7),
                ],
            )
            .unwrap();
        assert_eq!(app.session.doc.strokes.len(), 1);

        // 1. Small finger roll (3px pan, 4px spread) still undoes without wobbling camera pan or zoom.
        let zoom_0 = app.view.zoom;
        let pan_0 = app.view.pan;
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.10,
            vec![
                test_touch(1, egui::TouchPhase::Start, pos2(400.0, 300.0)),
                test_touch(2, egui::TouchPhase::Start, pos2(460.0, 300.0)),
            ],
        )
        .drop_without_applying_deltas();
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.13,
            vec![
                test_touch(1, egui::TouchPhase::Move, pos2(402.0, 301.0)),
                test_touch(2, egui::TouchPhase::Move, pos2(464.0, 301.0)),
            ],
        )
        .drop_without_applying_deltas();
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.16,
            vec![
                test_touch(1, egui::TouchPhase::End, pos2(402.0, 301.0)),
                test_touch(2, egui::TouchPhase::End, pos2(464.0, 301.0)),
            ],
        )
        .drop_without_applying_deltas();
        assert!(app.session.doc.strokes.is_empty());
        assert!((app.view.zoom - zoom_0).abs() < 1e-6);
        assert!((app.view.pan[0] - pan_0[0]).abs() < 1e-6);
        assert!((app.view.pan[1] - pan_0[1]).abs() < 1e-6);

        // Restore stroke with 3-finger tap.
        let mut t = run_multi_finger_tap(
            &ctx,
            &mut app,
            0.25,
            &[pos2(380.0, 300.0), pos2(440.0, 300.0), pos2(500.0, 300.0)],
            10,
            0.0,
            0.03,
        );
        assert_eq!(app.session.doc.strokes.len(), 1);

        // 2. Pinch-to-zoom zooms camera and never undoes on release. (The first Move initializes
        // `egui::TouchState::previous` when `interact_pos` starts unset after touch end; the
        // second Move produces the zoom delta.)
        let zoom_before_pinch = app.view.zoom;
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            t + 0.05,
            vec![
                egui::Event::PointerMoved(pos2(450.0, 320.0)),
                test_touch(20, egui::TouchPhase::Start, pos2(410.0, 320.0)),
                test_touch(21, egui::TouchPhase::Start, pos2(490.0, 320.0)),
            ],
        )
        .drop_without_applying_deltas();
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            t + 0.07,
            vec![
                test_touch(20, egui::TouchPhase::Move, pos2(405.0, 320.0)),
                test_touch(21, egui::TouchPhase::Move, pos2(495.0, 320.0)),
            ],
        )
        .drop_without_applying_deltas();
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            t + 0.09,
            vec![
                test_touch(20, egui::TouchPhase::Move, pos2(385.0, 320.0)),
                test_touch(21, egui::TouchPhase::Move, pos2(515.0, 320.0)),
            ],
        )
        .drop_without_applying_deltas();
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            t + 0.11,
            vec![
                test_touch(20, egui::TouchPhase::End, pos2(385.0, 320.0)),
                test_touch(21, egui::TouchPhase::End, pos2(515.0, 320.0)),
            ],
        )
        .drop_without_applying_deltas();
        assert!(app.view.zoom > zoom_before_pinch);
        assert_eq!(app.session.doc.strokes.len(), 1);
        t += 0.18;

        // 2b. Two-finger pan (> 6px translation) pans camera and never undoes on release.
        let pan_before_two = app.view.pan;
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            t + 0.02,
            vec![
                egui::Event::PointerMoved(pos2(450.0, 320.0)),
                test_touch(22, egui::TouchPhase::Start, pos2(420.0, 320.0)),
                test_touch(23, egui::TouchPhase::Start, pos2(480.0, 320.0)),
            ],
        )
        .drop_without_applying_deltas();
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            t + 0.04,
            vec![
                test_touch(22, egui::TouchPhase::Move, pos2(422.0, 320.0)),
                test_touch(23, egui::TouchPhase::Move, pos2(482.0, 320.0)),
            ],
        )
        .drop_without_applying_deltas();
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            t + 0.06,
            vec![
                test_touch(22, egui::TouchPhase::Move, pos2(448.0, 320.0)),
                test_touch(23, egui::TouchPhase::Move, pos2(508.0, 320.0)),
            ],
        )
        .drop_without_applying_deltas();
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            t + 0.08,
            vec![
                test_touch(22, egui::TouchPhase::End, pos2(448.0, 320.0)),
                test_touch(23, egui::TouchPhase::End, pos2(508.0, 320.0)),
            ],
        )
        .drop_without_applying_deltas();
        assert!((app.view.pan[0] - pan_before_two[0]).abs() > 10.0);
        assert_eq!(app.session.doc.strokes.len(), 1);
        t += 0.14;

        // 2c. One-finger pan (`stylus_only_drawing = true`) followed by second finger never undoes.
        app.session.prefs.stylus_only_drawing = true;
        let pan_before_one = app.view.pan;
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            t,
            vec![test_touch(24, egui::TouchPhase::Start, pos2(420.0, 320.0))],
        )
        .drop_without_applying_deltas();
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            t + 0.02,
            vec![test_touch(24, egui::TouchPhase::Move, pos2(460.0, 320.0))],
        )
        .drop_without_applying_deltas();
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            t + 0.04,
            vec![test_touch(25, egui::TouchPhase::Start, pos2(510.0, 320.0))],
        )
        .drop_without_applying_deltas();
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            t + 0.06,
            vec![
                test_touch(24, egui::TouchPhase::End, pos2(460.0, 320.0)),
                test_touch(25, egui::TouchPhase::End, pos2(510.0, 320.0)),
            ],
        )
        .drop_without_applying_deltas();
        assert!((app.view.pan[0] - pan_before_one[0]).abs() > 10.0);
        assert_eq!(app.session.doc.strokes.len(), 1);
        app.session.prefs.stylus_only_drawing = false;
        t += 0.10;

        // 3. Long hold (> 350ms) never undoes.
        t = run_multi_finger_tap(
            &ctx,
            &mut app,
            t,
            &[pos2(420.0, 320.0), pos2(480.0, 320.0)],
            30,
            0.0,
            0.42,
        );
        assert_eq!(app.session.doc.strokes.len(), 1);

        // 4. Long stagger (> 180ms before second finger lands) finishes finger-1 stroke and never undoes.
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            t + 0.05,
            vec![test_touch(40, egui::TouchPhase::Start, pos2(420.0, 320.0))],
        )
        .drop_without_applying_deltas();
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            t + 0.15,
            vec![test_touch(40, egui::TouchPhase::Move, pos2(465.0, 320.0))],
        )
        .drop_without_applying_deltas();
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            t + 0.30,
            vec![test_touch(41, egui::TouchPhase::Start, pos2(540.0, 320.0))],
        )
        .drop_without_applying_deltas();
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            t + 0.33,
            vec![
                test_touch(40, egui::TouchPhase::End, pos2(465.0, 320.0)),
                test_touch(41, egui::TouchPhase::End, pos2(540.0, 320.0)),
            ],
        )
        .drop_without_applying_deltas();
        assert_eq!(app.session.doc.strokes.len(), 2);
        t += 0.40;

        // 5. Sequential one-finger double tap never triggers 2-finger undo: in stylus-only mode
        // strokes stay unchanged, and in touch-drawing mode both single-finger dots draw normally.
        app.session.prefs.stylus_only_drawing = true;
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            t,
            vec![
                test_touch(50, egui::TouchPhase::Start, pos2(420.0, 320.0)),
                test_touch(50, egui::TouchPhase::End, pos2(420.0, 320.0)),
            ],
        )
        .drop_without_applying_deltas();
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            t + 0.05,
            vec![
                test_touch(51, egui::TouchPhase::Start, pos2(420.0, 320.0)),
                test_touch(51, egui::TouchPhase::End, pos2(420.0, 320.0)),
            ],
        )
        .drop_without_applying_deltas();
        assert_eq!(app.session.doc.strokes.len(), 2);
        app.session.prefs.stylus_only_drawing = false;
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            t + 0.12,
            vec![
                test_touch(52, egui::TouchPhase::Start, pos2(420.0, 320.0)),
                test_touch(52, egui::TouchPhase::End, pos2(420.0, 320.0)),
            ],
        )
        .drop_without_applying_deltas();
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            t + 0.17,
            vec![
                test_touch(53, egui::TouchPhase::Start, pos2(420.0, 320.0)),
                test_touch(53, egui::TouchPhase::End, pos2(420.0, 320.0)),
            ],
        )
        .drop_without_applying_deltas();
        assert_eq!(app.session.doc.strokes.len(), 4);
        assert!(!app.session.history.can_redo());
        t += 0.25;

        // 6. Bouncy finger (Start 1, Start 2, End 1, Start 3, End 2, End 3) never triggers undo or redo.
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            t,
            vec![
                test_touch(60, egui::TouchPhase::Start, pos2(400.0, 320.0)),
                test_touch(61, egui::TouchPhase::Start, pos2(460.0, 320.0)),
            ],
        )
        .drop_without_applying_deltas();
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            t + 0.02,
            vec![
                test_touch(60, egui::TouchPhase::End, pos2(400.0, 320.0)),
                test_touch(62, egui::TouchPhase::Start, pos2(402.0, 320.0)),
            ],
        )
        .drop_without_applying_deltas();
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            t + 0.04,
            vec![
                test_touch(61, egui::TouchPhase::End, pos2(460.0, 320.0)),
                test_touch(62, egui::TouchPhase::End, pos2(402.0, 320.0)),
            ],
        )
        .drop_without_applying_deltas();
        assert_eq!(app.session.doc.strokes.len(), 4);
        t += 0.10;

        // 7. Four-finger tap never triggers undo or redo.
        t = run_multi_finger_tap(
            &ctx,
            &mut app,
            t,
            &[
                pos2(360.0, 320.0),
                pos2(420.0, 320.0),
                pos2(480.0, 320.0),
                pos2(540.0, 320.0),
            ],
            70,
            0.0,
            0.03,
        );
        assert_eq!(app.session.doc.strokes.len(), 4);

        // 8. Off-canvas touch on toolbar (y = 12) + canvas touch never triggers undo.
        let _ = run_multi_finger_tap(
            &ctx,
            &mut app,
            t,
            &[pos2(420.0, 12.0), pos2(460.0, 320.0)],
            80,
            0.0,
            0.03,
        );
        assert_eq!(app.session.doc.strokes.len(), 4);
    }

    #[test]
    fn multi_finger_taps_respect_palm_rejection_read_only_text_edit_and_selection_prune() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        app.session.prefs.stylus_only_drawing = false;
        run_editor_frame_with_hooks(&ctx, &mut app, 0.016, Vec::new())
            .drop_without_applying_deltas();

        // Insert a shape and select it so we can verify selection pruning + restoration.
        let res = app
            .session
            .execute(
                "shape.insert",
                &serde_json::json!({
                    "kind": "Rectangle",
                    "x1": 120.0,
                    "y1": 120.0,
                    "x2": 240.0,
                    "y2": 220.0
                }),
            )
            .unwrap();
        let shape_idx = res["shapeIndex"].as_u64().unwrap() as usize;
        set_selection(&mut app, vec![SelectedObject::Shape(shape_idx)]);
        assert_eq!(app.session.doc.shapes.len(), 1);

        // 1. TouchPhase::Cancel cancels gesture cleanly (shape remains).
        let mut t = 0.10;
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            t,
            vec![
                test_touch(1, egui::TouchPhase::Start, pos2(500.0, 400.0)),
                test_touch(2, egui::TouchPhase::Start, pos2(560.0, 400.0)),
            ],
        )
        .drop_without_applying_deltas();
        t += 0.03;
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            t,
            vec![
                test_touch(1, egui::TouchPhase::Cancel, pos2(500.0, 400.0)),
                test_touch(2, egui::TouchPhase::End, pos2(560.0, 400.0)),
            ],
        )
        .drop_without_applying_deltas();
        assert_eq!(app.session.doc.shapes.len(), 1);

        // 2. Active pen proximity blocks 2-finger palm touches from undoing.
        app.hooks.pen_in_proximity = Some(Box::new(|| true));
        t = run_multi_finger_tap(
            &ctx,
            &mut app,
            t + 0.05,
            &[pos2(500.0, 400.0), pos2(560.0, 400.0)],
            10,
            0.0,
            0.03,
        );
        assert_eq!(app.session.doc.shapes.len(), 1);
        app.hooks.pen_in_proximity = Some(Box::new(|| false));

        // 3. Read-Only mode blocks 2-finger tap undo.
        app.session
            .execute(
                "editor.setReadOnly",
                &serde_json::json!({ "read_only": true }),
            )
            .unwrap();
        t = run_multi_finger_tap(
            &ctx,
            &mut app,
            t + 0.05,
            &[pos2(500.0, 400.0), pos2(560.0, 400.0)],
            20,
            0.0,
            0.03,
        );
        assert_eq!(app.session.doc.shapes.len(), 1);
        app.session
            .execute(
                "editor.setReadOnly",
                &serde_json::json!({ "read_only": false }),
            )
            .unwrap();

        // 4. Active inline text editor (already open before tap) blocks 2-finger tap undo.
        app.view.text_editing = true;
        app.view.text_draft = "Typing...".to_string();
        app.view.text_prev_draft.clear();
        t = run_multi_finger_tap(
            &ctx,
            &mut app,
            t + 0.05,
            &[pos2(500.0, 400.0), pos2(560.0, 400.0)],
            30,
            0.0,
            0.03,
        );
        assert_eq!(app.session.doc.shapes.len(), 1);
        assert!(app.view.text_editing);
        app.view.text_editing = false;
        app.view.text_draft.clear();

        // 5. Tapping directly inside the floating selection popup never triggers undo.
        if let Some(popup_rect) = app.view.selection_popup.last_rect {
            let p = popup_rect.center();
            t = run_multi_finger_tap(
                &ctx,
                &mut app,
                t + 0.05,
                &[pos2(p.x - 10.0, p.y), pos2(p.x + 10.0, p.y)],
                35,
                0.0,
                0.03,
            );
            assert_eq!(app.session.doc.shapes.len(), 1);
        }

        // 6. Real 2-finger tap undoes shape.insert and prunes the stale SelectedObject::Shape(0)!
        t = run_multi_finger_tap(
            &ctx,
            &mut app,
            t + 0.05,
            &[pos2(540.0, 420.0), pos2(600.0, 420.0)],
            40,
            0.0,
            0.03,
        );
        assert!(app.session.doc.shapes.is_empty());
        assert!(app.view.selected_objects.is_empty());
        assert!(app.view.selected_object.is_none());

        // 7. 3-finger tap restores shape.insert cleanly.
        t = run_multi_finger_tap(
            &ctx,
            &mut app,
            t + 0.05,
            &[pos2(440.0, 420.0), pos2(500.0, 420.0), pos2(560.0, 420.0)],
            50,
            0.02,
            0.03,
        );
        assert_eq!(app.session.doc.shapes.len(), 1);

        // 8. Paired emulated PointerButton + staggered 2-finger tap leaves zero stray marks and undoes cleanly.
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            t + 0.05,
            vec![
                egui::Event::PointerMoved(pos2(500.0, 420.0)),
                egui::Event::PointerButton {
                    pos: pos2(500.0, 420.0),
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                test_touch(60, egui::TouchPhase::Start, pos2(500.0, 420.0)),
            ],
        )
        .drop_without_applying_deltas();
        t += 0.08;
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            t,
            vec![test_touch(61, egui::TouchPhase::Start, pos2(560.0, 420.0))],
        )
        .drop_without_applying_deltas();
        t += 0.03;
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            t,
            vec![
                test_touch(60, egui::TouchPhase::End, pos2(500.0, 420.0)),
                test_touch(61, egui::TouchPhase::End, pos2(560.0, 420.0)),
                egui::Event::PointerButton {
                    pos: pos2(560.0, 420.0),
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        )
        .drop_without_applying_deltas();
        assert!(app.session.doc.shapes.is_empty());
        assert!(app.session.doc.strokes.is_empty());

        // 9. Concurrent resting palm + pressure-bearing pen draws pen stroke without triggering 2-finger undo.
        app.hooks.pen_pointer_id = None;
        app.hooks.pen_in_proximity = None;
        run_multi_finger_tap(
            &ctx,
            &mut app,
            t + 0.05,
            &[pos2(440.0, 420.0), pos2(500.0, 420.0), pos2(560.0, 420.0)],
            70,
            0.0,
            0.03,
        );
        assert_eq!(app.session.doc.shapes.len(), 1);
        t += 0.14;
        app.session.prefs.stylus_only_drawing = true;
        run_editor_frame(
            &ctx,
            &mut app,
            t,
            vec![
                test_touch(80, egui::TouchPhase::Start, pos2(350.0, 450.0)),
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(81),
                    phase: egui::TouchPhase::Start,
                    pos: pos2(520.0, 360.0),
                    force: Some(0.5),
                },
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(81),
                    phase: egui::TouchPhase::Move,
                    pos: pos2(580.0, 380.0),
                    force: Some(0.6),
                },
                test_touch(80, egui::TouchPhase::End, pos2(350.0, 450.0)),
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(81),
                    phase: egui::TouchPhase::End,
                    pos: pos2(580.0, 380.0),
                    force: Some(0.0),
                },
            ],
        );
        assert_eq!(app.session.doc.shapes.len(), 1);
        assert_eq!(app.session.doc.strokes.len(), 1);

        // 9b. With touch drawing enabled and OS/Web stylus proximity hooks, concurrent palm + pen
        // cancels palm input and still neither draws a palm dot nor triggers 2-finger undo.
        app.session.prefs.stylus_only_drawing = false;
        app.hooks.pen_pointer_id = Some(Box::new(|| Some(82)));
        app.hooks.pen_in_proximity = Some(Box::new(|| true));
        t += 0.08;
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            t,
            vec![
                test_touch(83, egui::TouchPhase::Start, pos2(350.0, 450.0)),
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(82),
                    phase: egui::TouchPhase::Start,
                    pos: pos2(520.0, 400.0),
                    force: Some(0.5),
                },
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(82),
                    phase: egui::TouchPhase::Move,
                    pos: pos2(580.0, 410.0),
                    force: Some(0.6),
                },
                test_touch(83, egui::TouchPhase::End, pos2(350.0, 450.0)),
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(82),
                    phase: egui::TouchPhase::End,
                    pos: pos2(580.0, 410.0),
                    force: Some(0.0),
                },
            ],
        )
        .drop_without_applying_deltas();
        assert_eq!(app.session.doc.shapes.len(), 1);
        assert_eq!(app.session.doc.strokes.len(), 2);
    }

    #[test]
    fn hover_phantom_never_draws_and_promotes_cleanly_to_pen_stroke() {
        use std::sync::{
            Arc, Mutex,
            atomic::{AtomicBool, AtomicU64, Ordering},
        };

        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        app.session.prefs.stylus_only_drawing = false;

        let pen_id_slot = Arc::new(AtomicU64::new(u64::MAX));
        let hover_id_slot = Arc::new(AtomicU64::new(5));
        let pen_prox = Arc::new(AtomicBool::new(true));
        let pen_contact = Arc::new(AtomicBool::new(false));
        let transitions_q: Arc<Mutex<Vec<crate::stylus::PlatformTouchTransition>>> =
            Arc::new(Mutex::new(Vec::new()));

        let p_id = Arc::clone(&pen_id_slot);
        let h_id = Arc::clone(&hover_id_slot);
        let p_prox = Arc::clone(&pen_prox);
        let p_contact = Arc::clone(&pen_contact);
        let t_q = Arc::clone(&transitions_q);

        app.hooks.pen_pointer_id = Some(Box::new(move || {
            let v = p_id.load(Ordering::Relaxed);
            (v != u64::MAX).then_some(v)
        }));
        app.hooks.hover_pen_pointer_id = Some(Box::new(move || {
            let v = h_id.load(Ordering::Relaxed);
            (v != u64::MAX).then_some(v)
        }));
        app.hooks.pen_in_proximity = Some(Box::new(move || p_prox.load(Ordering::Relaxed)));
        app.hooks.pen_in_contact = Some(Box::new(move || p_contact.load(Ordering::Relaxed)));
        app.hooks.pointer_device_kind = Some(Box::new(|| crate::stylus::PointerDeviceKind::Pen));
        app.hooks.touch_transitions = Some(Box::new(move || {
            t_q.lock()
                .map(|mut g| std::mem::take(&mut *g))
                .unwrap_or_default()
        }));

        let dev = egui::TouchDeviceId(1);
        let id = egui::TouchId(5);
        transitions_q
            .lock()
            .unwrap()
            .push(crate::stylus::PlatformTouchTransition {
                pointer_id: 5,
                kind: crate::stylus::PlatformTouchTransitionKind::Start,
                class: crate::stylus::PlatformTouchClass::HoverPhantom,
                pos_px: Some([500.0, 340.0]),
            });
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.016,
            vec![
                egui::Event::Touch {
                    device_id: dev,
                    id,
                    phase: egui::TouchPhase::Start,
                    pos: pos2(500.0, 340.0),
                    force: Some(0.0),
                },
                egui::Event::PointerMoved(pos2(500.0, 340.0)),
                egui::Event::PointerButton {
                    pos: pos2(500.0, 340.0),
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::Touch {
                    device_id: dev,
                    id,
                    phase: egui::TouchPhase::Move,
                    pos: pos2(540.0, 360.0),
                    force: Some(0.0),
                },
            ],
        )
        .drop_without_applying_deltas();
        assert!(app.session.doc.strokes.is_empty());

        // Real glass contact on the same pointer ID promotes seamlessly and draws one stroke.
        pen_id_slot.store(5, Ordering::Relaxed);
        hover_id_slot.store(u64::MAX, Ordering::Relaxed);
        pen_contact.store(true, Ordering::Relaxed);
        transitions_q
            .lock()
            .unwrap()
            .push(crate::stylus::PlatformTouchTransition {
                pointer_id: 5,
                kind: crate::stylus::PlatformTouchTransitionKind::Start,
                class: crate::stylus::PlatformTouchClass::Pen,
                pos_px: Some([550.0, 365.0]),
            });
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.032,
            vec![
                egui::Event::Touch {
                    device_id: dev,
                    id,
                    phase: egui::TouchPhase::Move,
                    pos: pos2(550.0, 365.0),
                    force: Some(0.35),
                },
                egui::Event::Touch {
                    device_id: dev,
                    id,
                    phase: egui::TouchPhase::Move,
                    pos: pos2(600.0, 390.0),
                    force: Some(0.45),
                },
                egui::Event::Touch {
                    device_id: dev,
                    id,
                    phase: egui::TouchPhase::End,
                    pos: pos2(600.0, 390.0),
                    force: Some(0.0),
                },
            ],
        )
        .drop_without_applying_deltas();
        assert_eq!(app.session.doc.strokes.len(), 1);
    }

    #[test]
    fn finger_reusing_pen_pointer_id_in_stylus_only_mode_pans_instead_of_drawing() {
        use std::sync::{
            Arc, Mutex,
            atomic::{AtomicBool, AtomicU64, Ordering},
        };

        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        app.session.prefs.stylus_only_drawing = true;

        let pen_id_slot = Arc::new(AtomicU64::new(0));
        let pen_prox = Arc::new(AtomicBool::new(true));
        let pen_contact = Arc::new(AtomicBool::new(true));
        let transitions_q: Arc<Mutex<Vec<crate::stylus::PlatformTouchTransition>>> =
            Arc::new(Mutex::new(Vec::new()));

        let p_id = Arc::clone(&pen_id_slot);
        let p_prox = Arc::clone(&pen_prox);
        let p_contact = Arc::clone(&pen_contact);
        let t_q = Arc::clone(&transitions_q);

        app.hooks.pen_pointer_id = Some(Box::new(move || {
            let v = p_id.load(Ordering::Relaxed);
            (v != u64::MAX).then_some(v)
        }));
        app.hooks.pen_in_proximity = Some(Box::new(move || p_prox.load(Ordering::Relaxed)));
        app.hooks.pen_in_contact = Some(Box::new(move || p_contact.load(Ordering::Relaxed)));
        app.hooks.pointer_device_kind =
            Some(Box::new(|| crate::stylus::PointerDeviceKind::Unknown));
        app.hooks.touch_transitions = Some(Box::new(move || {
            t_q.lock()
                .map(|mut g| std::mem::take(&mut *g))
                .unwrap_or_default()
        }));

        let dev = egui::TouchDeviceId(1);
        let id = egui::TouchId(0);
        transitions_q
            .lock()
            .unwrap()
            .push(crate::stylus::PlatformTouchTransition {
                pointer_id: 0,
                kind: crate::stylus::PlatformTouchTransitionKind::Start,
                class: crate::stylus::PlatformTouchClass::Pen,
                pos_px: Some([480.0, 320.0]),
            });
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.016,
            vec![
                egui::Event::Touch {
                    device_id: dev,
                    id,
                    phase: egui::TouchPhase::Start,
                    pos: pos2(480.0, 320.0),
                    force: Some(0.5),
                },
                egui::Event::Touch {
                    device_id: dev,
                    id,
                    phase: egui::TouchPhase::Move,
                    pos: pos2(540.0, 350.0),
                    force: Some(0.5),
                },
                egui::Event::Touch {
                    device_id: dev,
                    id,
                    phase: egui::TouchPhase::End,
                    pos: pos2(540.0, 350.0),
                    force: Some(0.0),
                },
            ],
        )
        .drop_without_applying_deltas();
        assert_eq!(app.session.doc.strokes.len(), 1);

        // Finger immediately reuses TouchId(0) with residual force; must pan instead of drawing.
        pen_id_slot.store(u64::MAX, Ordering::Relaxed);
        pen_prox.store(false, Ordering::Relaxed);
        pen_contact.store(false, Ordering::Relaxed);
        let pan_before = app.view.pan;
        transitions_q
            .lock()
            .unwrap()
            .push(crate::stylus::PlatformTouchTransition {
                pointer_id: 0,
                kind: crate::stylus::PlatformTouchTransitionKind::Start,
                class: crate::stylus::PlatformTouchClass::NonPen,
                pos_px: Some([480.0, 380.0]),
            });
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.05,
            vec![
                egui::Event::Touch {
                    device_id: dev,
                    id,
                    phase: egui::TouchPhase::Start,
                    pos: pos2(480.0, 380.0),
                    force: Some(0.45),
                },
                egui::Event::PointerMoved(pos2(480.0, 380.0)),
                egui::Event::PointerButton {
                    pos: pos2(480.0, 380.0),
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::Touch {
                    device_id: dev,
                    id,
                    phase: egui::TouchPhase::Move,
                    pos: pos2(550.0, 420.0),
                    force: Some(0.45),
                },
                egui::Event::PointerMoved(pos2(550.0, 420.0)),
                egui::Event::Touch {
                    device_id: dev,
                    id,
                    phase: egui::TouchPhase::End,
                    pos: pos2(550.0, 420.0),
                    force: Some(0.0),
                },
                egui::Event::PointerButton {
                    pos: pos2(550.0, 420.0),
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        )
        .drop_without_applying_deltas();
        assert_eq!(app.session.doc.strokes.len(), 1);
        assert_ne!(app.view.pan, pan_before);
    }

    #[test]
    fn emulated_non_pen_press_is_blocked_with_unknown_device_kind_and_hover_blocks_stray_press() {
        use std::sync::{
            Arc, Mutex,
            atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering},
        };

        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        app.session.prefs.stylus_only_drawing = true;

        let pen_id_slot = Arc::new(AtomicU64::new(u64::MAX));
        let hover_id_slot = Arc::new(AtomicU64::new(u64::MAX));
        let pen_prox = Arc::new(AtomicBool::new(false));
        let pen_contact = Arc::new(AtomicBool::new(false));
        let kind_flag = Arc::new(AtomicU8::new(0));
        let transitions_q: Arc<Mutex<Vec<crate::stylus::PlatformTouchTransition>>> =
            Arc::new(Mutex::new(Vec::new()));

        let p_id = Arc::clone(&pen_id_slot);
        let h_id = Arc::clone(&hover_id_slot);
        let p_prox = Arc::clone(&pen_prox);
        let p_contact = Arc::clone(&pen_contact);
        let p_kind = Arc::clone(&kind_flag);
        let t_q = Arc::clone(&transitions_q);

        app.hooks.pen_pointer_id = Some(Box::new(move || {
            let v = p_id.load(Ordering::Relaxed);
            (v != u64::MAX).then_some(v)
        }));
        app.hooks.hover_pen_pointer_id = Some(Box::new(move || {
            let v = h_id.load(Ordering::Relaxed);
            (v != u64::MAX).then_some(v)
        }));
        app.hooks.pen_in_proximity = Some(Box::new(move || p_prox.load(Ordering::Relaxed)));
        app.hooks.pen_in_contact = Some(Box::new(move || p_contact.load(Ordering::Relaxed)));
        app.hooks.pointer_device_kind =
            Some(Box::new(move || match p_kind.load(Ordering::Relaxed) {
                1 => crate::stylus::PointerDeviceKind::Mouse,
                2 => crate::stylus::PointerDeviceKind::Pen,
                _ => crate::stylus::PointerDeviceKind::Unknown,
            }));
        app.hooks.touch_transitions = Some(Box::new(move || {
            t_q.lock()
                .map(|mut g| std::mem::take(&mut *g))
                .unwrap_or_default()
        }));

        // Emulated non-pen press in stylus-only mode with PointerDeviceKind::Unknown must not draw.
        let dev = egui::TouchDeviceId(1);
        let finger = egui::TouchId(4);
        transitions_q
            .lock()
            .unwrap()
            .push(crate::stylus::PlatformTouchTransition {
                pointer_id: 4,
                kind: crate::stylus::PlatformTouchTransitionKind::Start,
                class: crate::stylus::PlatformTouchClass::NonPen,
                pos_px: Some([500.0, 340.0]),
            });
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.016,
            vec![
                egui::Event::PointerMoved(pos2(500.0, 340.0)),
                egui::Event::PointerButton {
                    pos: pos2(500.0, 340.0),
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::Touch {
                    device_id: dev,
                    id: finger,
                    phase: egui::TouchPhase::Start,
                    pos: pos2(500.0, 340.0),
                    force: None,
                },
                egui::Event::Touch {
                    device_id: dev,
                    id: finger,
                    phase: egui::TouchPhase::End,
                    pos: pos2(500.0, 340.0),
                    force: None,
                },
                egui::Event::PointerButton {
                    pos: pos2(500.0, 340.0),
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        )
        .drop_without_applying_deltas();
        assert!(app.session.doc.strokes.is_empty());

        // Stray Primary press while hovering without contact is blocked even when stylus_only_drawing = false.
        app.session.prefs.stylus_only_drawing = false;
        hover_id_slot.store(9, Ordering::Relaxed);
        pen_prox.store(true, Ordering::Relaxed);
        pen_contact.store(false, Ordering::Relaxed);
        kind_flag.store(2, Ordering::Relaxed); // Pen
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.05,
            vec![
                egui::Event::PointerMoved(pos2(500.0, 340.0)),
                egui::Event::PointerButton {
                    pos: pos2(500.0, 340.0),
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerMoved(pos2(560.0, 370.0)),
                egui::Event::PointerButton {
                    pos: pos2(560.0, 370.0),
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        )
        .drop_without_applying_deltas();
        assert!(app.session.doc.strokes.is_empty());

        // Real mouse click still draws cleanly.
        hover_id_slot.store(u64::MAX, Ordering::Relaxed);
        pen_prox.store(false, Ordering::Relaxed);
        kind_flag.store(1, Ordering::Relaxed); // Mouse
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.10,
            vec![
                egui::Event::PointerMoved(pos2(500.0, 340.0)),
                egui::Event::PointerButton {
                    pos: pos2(500.0, 340.0),
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerMoved(pos2(580.0, 380.0)),
                egui::Event::PointerButton {
                    pos: pos2(580.0, 380.0),
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        )
        .drop_without_applying_deltas();
        assert_eq!(app.session.doc.strokes.len(), 1);
    }

    #[test]
    fn close_adjacent_two_finger_tap_undoes_without_engaging_pinch_zoom() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        app.session.prefs.stylus_only_drawing = false;
        app.view.motion.camera_glide = None;
        app.view.motion.fit_glide_requested = false;
        run_editor_frame_with_hooks(&ctx, &mut app, 0.016, Vec::new())
            .drop_without_applying_deltas();

        app.session
            .commit_raw_stroke(
                PenSettings::fountain_pen(),
                vec![
                    StrokeSample::from_xy_pressure(120.0, 160.0, 0.7),
                    StrokeSample::from_xy_pressure(220.0, 160.0, 0.7),
                ],
            )
            .unwrap();
        assert_eq!(app.session.doc.strokes.len(), 1);
        let zoom_before = app.view.zoom;
        let pan_before = app.view.pan;

        // Adjacent fingers ~40px apart flattening outward by 2.5px (>12% zoom ratio, <12px spread)
        // must undo cleanly without engaging pinch zoom.
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.10,
            vec![
                egui::Event::PointerMoved(pos2(440.0, 300.0)),
                test_touch(1, egui::TouchPhase::Start, pos2(420.0, 300.0)),
                test_touch(2, egui::TouchPhase::Start, pos2(460.0, 300.0)),
            ],
        )
        .drop_without_applying_deltas();
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.12,
            vec![
                test_touch(1, egui::TouchPhase::Move, pos2(418.75, 300.0)),
                test_touch(2, egui::TouchPhase::Move, pos2(461.25, 300.0)),
            ],
        )
        .drop_without_applying_deltas();
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.14,
            vec![
                test_touch(1, egui::TouchPhase::Move, pos2(417.5, 300.0)),
                test_touch(2, egui::TouchPhase::Move, pos2(462.5, 300.0)),
            ],
        )
        .drop_without_applying_deltas();
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.16,
            vec![
                test_touch(1, egui::TouchPhase::End, pos2(417.5, 300.0)),
                test_touch(2, egui::TouchPhase::End, pos2(462.5, 300.0)),
            ],
        )
        .drop_without_applying_deltas();

        assert!(app.session.doc.strokes.is_empty());
        assert!((app.view.zoom - zoom_before).abs() < 1e-6);
        assert!((app.view.pan[0] - pan_before[0]).abs() < 1e-6);
        assert!((app.view.pan[1] - pan_before[1]).abs() < 1e-6);
    }

    #[test]
    fn capacitive_fingertip_roll_and_interface_scale_two_and_three_finger_taps() {
        for stylus_only in [true, false] {
            let ctx = egui::Context::default();
            let mut app = setup_editor_app(&ctx);
            app.session.prefs.stylus_only_drawing = stylus_only;
            app.view.motion.camera_glide = None;
            app.view.motion.fit_glide_requested = false;
            run_editor_frame_with_hooks(&ctx, &mut app, 0.016, Vec::new())
                .drop_without_applying_deltas();

            app.session
                .commit_raw_stroke(
                    PenSettings::fountain_pen(),
                    vec![
                        StrokeSample::from_xy_pressure(100.0, 140.0, 0.7),
                        StrokeSample::from_xy_pressure(180.0, 140.0, 0.7),
                    ],
                )
                .unwrap();
            let zoom_0 = app.view.zoom;
            let pan_0 = app.view.pan;

            // Realistic 8px finger roll / 7px centroid shift / 7px spread -> undoes without panning or zooming.
            run_editor_frame_with_hooks(
                &ctx,
                &mut app,
                0.10,
                vec![
                    egui::Event::PointerMoved(pos2(440.0, 300.0)),
                    test_touch(10, egui::TouchPhase::Start, pos2(400.0, 300.0)),
                    test_touch(11, egui::TouchPhase::Start, pos2(480.0, 300.0)),
                ],
            )
            .drop_without_applying_deltas();
            run_editor_frame_with_hooks(
                &ctx,
                &mut app,
                0.13,
                vec![
                    test_touch(10, egui::TouchPhase::Move, pos2(400.0, 307.0)),
                    test_touch(11, egui::TouchPhase::Move, pos2(494.0, 307.0)),
                ],
            )
            .drop_without_applying_deltas();
            run_editor_frame_with_hooks(
                &ctx,
                &mut app,
                0.16,
                vec![
                    test_touch(10, egui::TouchPhase::End, pos2(400.0, 307.0)),
                    test_touch(11, egui::TouchPhase::End, pos2(494.0, 307.0)),
                ],
            )
            .drop_without_applying_deltas();
            assert!(app.session.doc.strokes.is_empty());
            assert!((app.view.zoom - zoom_0).abs() < 1e-6);
            assert!((app.view.pan[0] - pan_0[0]).abs() < 1e-6);
            assert!((app.view.pan[1] - pan_0[1]).abs() < 1e-6);

            // 3-finger tap with fingertip roll redoes cleanly.
            run_editor_frame_with_hooks(
                &ctx,
                &mut app,
                0.24,
                vec![
                    test_touch(20, egui::TouchPhase::Start, pos2(380.0, 300.0)),
                    test_touch(21, egui::TouchPhase::Start, pos2(450.0, 300.0)),
                    test_touch(22, egui::TouchPhase::Start, pos2(520.0, 300.0)),
                ],
            )
            .drop_without_applying_deltas();
            run_editor_frame_with_hooks(
                &ctx,
                &mut app,
                0.27,
                vec![
                    test_touch(20, egui::TouchPhase::Move, pos2(387.0, 304.0)),
                    test_touch(21, egui::TouchPhase::Move, pos2(456.0, 305.0)),
                    test_touch(22, egui::TouchPhase::Move, pos2(527.0, 304.0)),
                ],
            )
            .drop_without_applying_deltas();
            run_editor_frame_with_hooks(
                &ctx,
                &mut app,
                0.30,
                vec![
                    test_touch(20, egui::TouchPhase::End, pos2(387.0, 304.0)),
                    test_touch(21, egui::TouchPhase::End, pos2(456.0, 305.0)),
                    test_touch(22, egui::TouchPhase::End, pos2(527.0, 304.0)),
                ],
            )
            .drop_without_applying_deltas();
            assert_eq!(app.session.doc.strokes.len(), 1);
            assert!((app.view.zoom - zoom_0).abs() < 1e-6);
        }

        // Interface scale 0.75 scales tap slop up cleanly (24pt drift in logical points = 18 CSS px < 22 CSS px).
        let ctx_small = egui::Context::default();
        let mut app_small = setup_editor_app(&ctx_small);
        app_small.session.prefs.ui_scale = 0.75;
        ctx_small.set_zoom_factor(0.75);
        app_small.session.prefs.stylus_only_drawing = false;
        run_editor_frame_with_hooks(&ctx_small, &mut app_small, 0.016, Vec::new())
            .drop_without_applying_deltas();
        assert!((ctx_small.zoom_factor() - 0.75).abs() < 0.001);
        app_small
            .session
            .commit_raw_stroke(
                PenSettings::fountain_pen(),
                vec![
                    StrokeSample::from_xy_pressure(100.0, 140.0, 0.7),
                    StrokeSample::from_xy_pressure(180.0, 140.0, 0.7),
                ],
            )
            .unwrap();
        run_editor_frame_with_hooks(
            &ctx_small,
            &mut app_small,
            0.10,
            vec![
                test_touch(1, egui::TouchPhase::Start, pos2(400.0, 300.0)),
                test_touch(2, egui::TouchPhase::Start, pos2(480.0, 300.0)),
            ],
        )
        .drop_without_applying_deltas();
        run_editor_frame_with_hooks(
            &ctx_small,
            &mut app_small,
            0.13,
            vec![
                test_touch(1, egui::TouchPhase::Move, pos2(424.0, 300.0)),
                test_touch(2, egui::TouchPhase::Move, pos2(476.0, 300.0)),
            ],
        )
        .drop_without_applying_deltas();
        run_editor_frame_with_hooks(
            &ctx_small,
            &mut app_small,
            0.15,
            vec![
                test_touch(1, egui::TouchPhase::End, pos2(424.0, 300.0)),
                test_touch(2, egui::TouchPhase::End, pos2(476.0, 300.0)),
            ],
        )
        .drop_without_applying_deltas();
        assert!(app_small.session.doc.strokes.is_empty());

        // Interface scale 1.5 scales tap slop down (18pt drift = 27 CSS px > 22 CSS px, rejected).
        let ctx_large = egui::Context::default();
        let mut app_large = setup_editor_app(&ctx_large);
        app_large.session.prefs.ui_scale = 1.5;
        ctx_large.set_zoom_factor(1.5);
        app_large.session.prefs.stylus_only_drawing = false;
        run_editor_frame_with_hooks(&ctx_large, &mut app_large, 0.016, Vec::new())
            .drop_without_applying_deltas();
        assert!((ctx_large.zoom_factor() - 1.5).abs() < 0.001);
        app_large
            .session
            .commit_raw_stroke(
                PenSettings::fountain_pen(),
                vec![
                    StrokeSample::from_xy_pressure(100.0, 140.0, 0.7),
                    StrokeSample::from_xy_pressure(180.0, 140.0, 0.7),
                ],
            )
            .unwrap();
        run_editor_frame_with_hooks(
            &ctx_large,
            &mut app_large,
            0.10,
            vec![
                test_touch(1, egui::TouchPhase::Start, pos2(300.0, 220.0)),
                test_touch(2, egui::TouchPhase::Start, pos2(360.0, 220.0)),
            ],
        )
        .drop_without_applying_deltas();
        run_editor_frame_with_hooks(
            &ctx_large,
            &mut app_large,
            0.13,
            vec![
                test_touch(1, egui::TouchPhase::Move, pos2(318.0, 220.0)),
                test_touch(2, egui::TouchPhase::Move, pos2(360.0, 220.0)),
            ],
        )
        .drop_without_applying_deltas();
        run_editor_frame_with_hooks(
            &ctx_large,
            &mut app_large,
            0.15,
            vec![
                test_touch(1, egui::TouchPhase::End, pos2(318.0, 220.0)),
                test_touch(2, egui::TouchPhase::End, pos2(360.0, 220.0)),
            ],
        )
        .drop_without_applying_deltas();
        assert_eq!(app_large.session.doc.strokes.len(), 1);
    }

    #[test]
    fn staggered_two_finger_tap_after_stylus_lift_rescues_finger_one_and_undoes() {
        use std::sync::{
            Arc, Mutex,
            atomic::{AtomicBool, Ordering},
        };

        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        app.session.prefs.stylus_only_drawing = false;

        let pen_prox = Arc::new(AtomicBool::new(true));
        let transitions_q: Arc<Mutex<Vec<crate::stylus::PlatformTouchTransition>>> =
            Arc::new(Mutex::new(Vec::new()));
        let p_prox = Arc::clone(&pen_prox);
        let t_q = Arc::clone(&transitions_q);
        app.hooks.pen_pointer_id = Some(Box::new(|| None));
        app.hooks.pen_in_proximity = Some(Box::new(move || p_prox.load(Ordering::Relaxed)));
        app.hooks.pen_in_contact = Some(Box::new(|| false));
        app.hooks.pointer_device_kind = Some(Box::new(|| crate::stylus::PointerDeviceKind::Touch));
        app.hooks.touch_transitions = Some(Box::new(move || {
            t_q.lock()
                .map(|mut g| std::mem::take(&mut *g))
                .unwrap_or_default()
        }));

        run_editor_frame_with_hooks(&ctx, &mut app, 0.016, Vec::new())
            .drop_without_applying_deltas();
        app.session
            .commit_raw_stroke(
                PenSettings::fountain_pen(),
                vec![
                    StrokeSample::from_xy_pressure(100.0, 140.0, 0.7),
                    StrokeSample::from_xy_pressure(180.0, 140.0, 0.7),
                ],
            )
            .unwrap();
        assert_eq!(app.session.doc.strokes.len(), 1);

        // Finger 1 lands during non-contact PostLift proximity grace.
        transitions_q
            .lock()
            .unwrap()
            .push(crate::stylus::PlatformTouchTransition {
                pointer_id: 31,
                kind: crate::stylus::PlatformTouchTransitionKind::Start,
                class: crate::stylus::PlatformTouchClass::NonPen,
                pos_px: Some([420.0, 320.0]),
            });
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.10,
            vec![test_touch(31, egui::TouchPhase::Start, pos2(420.0, 320.0))],
        )
        .drop_without_applying_deltas();

        // Finger 2 lands 30ms later and expires PostLift -> Finger 1 is rescued and both complete undo!
        pen_prox.store(false, Ordering::Relaxed);
        transitions_q
            .lock()
            .unwrap()
            .push(crate::stylus::PlatformTouchTransition {
                pointer_id: 32,
                kind: crate::stylus::PlatformTouchTransitionKind::Start,
                class: crate::stylus::PlatformTouchClass::NonPen,
                pos_px: Some([480.0, 320.0]),
            });
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.13,
            vec![test_touch(32, egui::TouchPhase::Start, pos2(480.0, 320.0))],
        )
        .drop_without_applying_deltas();
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.16,
            vec![
                test_touch(31, egui::TouchPhase::End, pos2(420.0, 320.0)),
                test_touch(32, egui::TouchPhase::End, pos2(480.0, 320.0)),
            ],
        )
        .drop_without_applying_deltas();

        assert!(app.session.doc.strokes.is_empty());
    }

    #[test]
    fn android_flag_canceled_transition_cancels_tap_gesture_without_undo() {
        use std::sync::{Arc, Mutex};

        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        app.session.prefs.stylus_only_drawing = false;
        let transitions_q: Arc<Mutex<Vec<crate::stylus::PlatformTouchTransition>>> =
            Arc::new(Mutex::new(Vec::new()));
        let t_q = Arc::clone(&transitions_q);
        app.hooks.pointer_device_kind = Some(Box::new(|| crate::stylus::PointerDeviceKind::Touch));
        app.hooks.touch_transitions = Some(Box::new(move || {
            t_q.lock()
                .map(|mut g| std::mem::take(&mut *g))
                .unwrap_or_default()
        }));
        run_editor_frame_with_hooks(&ctx, &mut app, 0.016, Vec::new())
            .drop_without_applying_deltas();

        app.session
            .commit_raw_stroke(
                PenSettings::fountain_pen(),
                vec![
                    StrokeSample::from_xy_pressure(100.0, 140.0, 0.7),
                    StrokeSample::from_xy_pressure(180.0, 140.0, 0.7),
                ],
            )
            .unwrap();
        assert_eq!(app.session.doc.strokes.len(), 1);

        transitions_q.lock().unwrap().extend([
            crate::stylus::PlatformTouchTransition {
                pointer_id: 41,
                kind: crate::stylus::PlatformTouchTransitionKind::Start,
                class: crate::stylus::PlatformTouchClass::NonPen,
                pos_px: Some([420.0, 320.0]),
            },
            crate::stylus::PlatformTouchTransition {
                pointer_id: 42,
                kind: crate::stylus::PlatformTouchTransitionKind::Start,
                class: crate::stylus::PlatformTouchClass::NonPen,
                pos_px: Some([480.0, 320.0]),
            },
        ]);
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.10,
            vec![
                test_touch(41, egui::TouchPhase::Start, pos2(420.0, 320.0)),
                test_touch(42, egui::TouchPhase::Start, pos2(480.0, 320.0)),
            ],
        )
        .drop_without_applying_deltas();

        // Android FLAG_CANCELED reports Cancel while winit forwards TouchPhase::End -> must not undo!
        transitions_q.lock().unwrap().extend([
            crate::stylus::PlatformTouchTransition {
                pointer_id: 41,
                kind: crate::stylus::PlatformTouchTransitionKind::Cancel,
                class: crate::stylus::PlatformTouchClass::NonPen,
                pos_px: Some([420.0, 320.0]),
            },
            crate::stylus::PlatformTouchTransition {
                pointer_id: 42,
                kind: crate::stylus::PlatformTouchTransitionKind::End,
                class: crate::stylus::PlatformTouchClass::NonPen,
                pos_px: Some([480.0, 320.0]),
            },
        ]);
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.14,
            vec![
                test_touch(41, egui::TouchPhase::End, pos2(420.0, 320.0)),
                test_touch(42, egui::TouchPhase::End, pos2(480.0, 320.0)),
            ],
        )
        .drop_without_applying_deltas();

        assert_eq!(app.session.doc.strokes.len(), 1);
    }

    #[test]
    fn split_frame_bare_touch_pointer_press_never_commits_dot_or_wipes_redo() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        app.session.prefs.stylus_only_drawing = false;
        app.hooks.pointer_device_kind = Some(Box::new(|| crate::stylus::PointerDeviceKind::Touch));
        run_editor_frame_with_hooks(&ctx, &mut app, 0.016, Vec::new())
            .drop_without_applying_deltas();

        app.session
            .commit_raw_stroke(
                PenSettings::fountain_pen(),
                vec![
                    StrokeSample::from_xy_pressure(100.0, 140.0, 0.7),
                    StrokeSample::from_xy_pressure(180.0, 140.0, 0.7),
                ],
            )
            .unwrap();
        assert!(app.execute_history_step(false));
        assert!(app.session.doc.strokes.is_empty());
        assert!(app.session.history.can_redo());

        // Frame 1: Finger 1 starts a touch stroke; Frame 2: bare PointerButton::Primary arrives
        // split before Finger 2's TouchPhase::Start -> must NOT commit Finger 1's dot or wipe redo!
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.10,
            vec![test_touch(50, egui::TouchPhase::Start, pos2(420.0, 320.0))],
        )
        .drop_without_applying_deltas();
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.11,
            vec![egui::Event::PointerButton {
                pos: pos2(480.0, 320.0),
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
        )
        .drop_without_applying_deltas();
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.12,
            vec![
                test_touch(51, egui::TouchPhase::Start, pos2(480.0, 320.0)),
                test_touch(52, egui::TouchPhase::Start, pos2(540.0, 320.0)),
            ],
        )
        .drop_without_applying_deltas();
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.15,
            vec![
                test_touch(50, egui::TouchPhase::End, pos2(420.0, 320.0)),
                test_touch(51, egui::TouchPhase::End, pos2(480.0, 320.0)),
                test_touch(52, egui::TouchPhase::End, pos2(540.0, 320.0)),
            ],
        )
        .drop_without_applying_deltas();

        assert!(app.session.live_stroke.is_none());
        assert_eq!(app.session.doc.strokes.len(), 1);
    }

    #[test]
    fn trailing_safari_zoom_event_during_two_finger_tap_lift_never_zooms_camera() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        app.session.prefs.stylus_only_drawing = false;
        app.view.motion.camera_glide = None;
        app.view.motion.fit_glide_requested = false;
        run_editor_frame_with_hooks(&ctx, &mut app, 0.016, Vec::new())
            .drop_without_applying_deltas();

        app.session
            .commit_raw_stroke(
                PenSettings::fountain_pen(),
                vec![
                    StrokeSample::from_xy_pressure(100.0, 140.0, 0.7),
                    StrokeSample::from_xy_pressure(180.0, 140.0, 0.7),
                ],
            )
            .unwrap();
        let zoom_before = app.view.zoom;

        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.10,
            vec![
                egui::Event::PointerMoved(pos2(450.0, 320.0)),
                test_touch(60, egui::TouchPhase::Start, pos2(420.0, 320.0)),
                test_touch(61, egui::TouchPhase::Start, pos2(480.0, 320.0)),
            ],
        )
        .drop_without_applying_deltas();
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.14,
            vec![
                test_touch(60, egui::TouchPhase::End, pos2(420.0, 320.0)),
                test_touch(61, egui::TouchPhase::End, pos2(480.0, 320.0)),
                egui::Event::Zoom(1.005),
            ],
        )
        .drop_without_applying_deltas();

        assert!(app.session.doc.strokes.is_empty());
        assert!((app.view.zoom - zoom_before).abs() < 1e-6);
    }

    #[test]
    fn quick_pinch_out_and_back_within_duration_window_never_undoes() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        app.session.prefs.stylus_only_drawing = false;
        run_editor_frame_with_hooks(&ctx, &mut app, 0.016, Vec::new())
            .drop_without_applying_deltas();

        app.session
            .commit_raw_stroke(
                PenSettings::fountain_pen(),
                vec![
                    StrokeSample::from_xy_pressure(100.0, 140.0, 0.7),
                    StrokeSample::from_xy_pressure(180.0, 140.0, 0.7),
                ],
            )
            .unwrap();

        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.10,
            vec![
                test_touch(70, egui::TouchPhase::Start, pos2(400.0, 300.0)),
                test_touch(71, egui::TouchPhase::Start, pos2(460.0, 300.0)),
            ],
        )
        .drop_without_applying_deltas();
        // Quick spread outward (+16px spread delta > 14px) and back to exact initial positions within 0.12s.
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.14,
            vec![
                test_touch(70, egui::TouchPhase::Move, pos2(384.0, 300.0)),
                test_touch(71, egui::TouchPhase::Move, pos2(476.0, 300.0)),
            ],
        )
        .drop_without_applying_deltas();
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.18,
            vec![
                test_touch(70, egui::TouchPhase::End, pos2(400.0, 300.0)),
                test_touch(71, egui::TouchPhase::End, pos2(460.0, 300.0)),
            ],
        )
        .drop_without_applying_deltas();

        assert_eq!(app.session.doc.strokes.len(), 1);
    }

    #[test]
    fn unrelated_held_touch_across_modal_close_never_triggers_undo() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        app.session.prefs.stylus_only_drawing = false;
        run_editor_frame_with_hooks(&ctx, &mut app, 0.016, Vec::new())
            .drop_without_applying_deltas();

        app.session
            .commit_raw_stroke(
                PenSettings::fountain_pen(),
                vec![
                    StrokeSample::from_xy_pressure(100.0, 140.0, 0.7),
                    StrokeSample::from_xy_pressure(180.0, 140.0, 0.7),
                ],
            )
            .unwrap();

        // Modal is open while touch 80 starts and remains held down in egui InputState.
        app.view.active_modal = Some(crate::modal::ActiveModal::Export);
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.05,
            vec![test_touch(80, egui::TouchPhase::Start, pos2(200.0, 200.0))],
        )
        .drop_without_applying_deltas();

        // Modal closes while touch 80 is still held down; two more fingers tap and lift, leaving 80 down.
        app.view.active_modal = None;
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.10,
            vec![
                test_touch(81, egui::TouchPhase::Start, pos2(420.0, 320.0)),
                test_touch(82, egui::TouchPhase::Start, pos2(480.0, 320.0)),
            ],
        )
        .drop_without_applying_deltas();
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.14,
            vec![
                test_touch(81, egui::TouchPhase::End, pos2(420.0, 320.0)),
                test_touch(82, egui::TouchPhase::End, pos2(480.0, 320.0)),
            ],
        )
        .drop_without_applying_deltas();

        assert_eq!(app.session.doc.strokes.len(), 1);
    }

    #[test]
    fn staggered_three_finger_tap_in_stylus_only_mode_cancels_newborn_pan_and_redoes() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        app.session.prefs.stylus_only_drawing = true;
        run_editor_frame_with_hooks(&ctx, &mut app, 0.016, Vec::new())
            .drop_without_applying_deltas();

        app.session
            .commit_raw_stroke(
                PenSettings::fountain_pen(),
                vec![
                    StrokeSample::from_xy_pressure(100.0, 140.0, 0.7),
                    StrokeSample::from_xy_pressure(180.0, 140.0, 0.7),
                ],
            )
            .unwrap();
        let mut t = run_multi_finger_tap(
            &ctx,
            &mut app,
            0.10,
            &[pos2(410.0, 320.0), pos2(470.0, 320.0)],
            1,
            0.0,
            0.04,
        );
        assert!(app.session.doc.strokes.is_empty());
        assert!(app.session.history.can_redo());

        let pan_before = app.view.pan;
        t += 0.10;
        // Finger 1 lands and rolls 14.5px (> FINGER_PAN_DEADZONE_PX) before Fingers 2 & 3 descend.
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            t,
            vec![test_touch(10, egui::TouchPhase::Start, pos2(380.0, 320.0))],
        )
        .drop_without_applying_deltas();
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            t + 0.04,
            vec![test_touch(10, egui::TouchPhase::Move, pos2(394.0, 323.5))],
        )
        .drop_without_applying_deltas();
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            t + 0.09,
            vec![
                test_touch(11, egui::TouchPhase::Start, pos2(455.0, 315.0)),
                test_touch(12, egui::TouchPhase::Start, pos2(525.0, 345.0)),
            ],
        )
        .drop_without_applying_deltas();
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            t + 0.14,
            vec![
                test_touch(10, egui::TouchPhase::End, pos2(394.0, 323.5)),
                test_touch(11, egui::TouchPhase::End, pos2(455.0, 315.0)),
                test_touch(12, egui::TouchPhase::End, pos2(525.0, 345.0)),
            ],
        )
        .drop_without_applying_deltas();

        assert_eq!(app.session.doc.strokes.len(), 1);
        assert!((app.view.pan[0] - pan_before[0]).abs() < 1e-6);
        assert!((app.view.pan[1] - pan_before[1]).abs() < 1e-6);
    }

    #[test]
    fn staggered_three_finger_tap_in_touch_draw_mode_with_early_finger_end_preserves_redo_and_redoes()
     {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        app.session.prefs.stylus_only_drawing = false;
        run_editor_frame_with_hooks(&ctx, &mut app, 0.016, Vec::new())
            .drop_without_applying_deltas();

        app.session
            .commit_raw_stroke(
                PenSettings::fountain_pen(),
                vec![
                    StrokeSample::from_xy_pressure(100.0, 140.0, 0.7),
                    StrokeSample::from_xy_pressure(180.0, 140.0, 0.7),
                ],
            )
            .unwrap();
        let mut t = run_multi_finger_tap(
            &ctx,
            &mut app,
            0.10,
            &[pos2(410.0, 320.0), pos2(470.0, 320.0)],
            1,
            0.0,
            0.04,
        );
        assert!(app.session.doc.strokes.is_empty());
        assert!(app.session.history.can_redo());

        t += 0.10;
        // Finger 1 starts a newborn stroke, rolls slightly when Fingers 2 & 3 join, then lifts early
        // while Fingers 2 & 3 still finish their release shift.
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            t,
            vec![
                egui::Event::PointerMoved(pos2(360.0, 310.0)),
                test_touch(20, egui::TouchPhase::Start, pos2(360.0, 310.0)),
            ],
        )
        .drop_without_applying_deltas();
        assert!(app.session.live_stroke.is_some());
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            t + 0.03,
            vec![
                test_touch(20, egui::TouchPhase::Move, pos2(366.0, 313.0)),
                test_touch(21, egui::TouchPhase::Start, pos2(440.0, 305.0)),
                test_touch(22, egui::TouchPhase::Start, pos2(515.0, 345.0)),
            ],
        )
        .drop_without_applying_deltas();
        assert!(app.session.live_stroke.is_none());
        assert!(app.session.doc.strokes.is_empty());
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            t + 0.06,
            vec![
                test_touch(20, egui::TouchPhase::End, pos2(366.0, 313.0)),
                test_touch(21, egui::TouchPhase::Move, pos2(454.0, 318.0)),
                test_touch(22, egui::TouchPhase::Move, pos2(529.0, 358.0)),
            ],
        )
        .drop_without_applying_deltas();
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            t + 0.09,
            vec![
                test_touch(21, egui::TouchPhase::End, pos2(454.0, 318.0)),
                test_touch(22, egui::TouchPhase::End, pos2(529.0, 358.0)),
            ],
        )
        .drop_without_applying_deltas();

        assert_eq!(app.session.doc.strokes.len(), 1);
    }

    #[test]
    fn capacitive_three_finger_tap_with_wider_arc_spread_and_stagger_redoes_without_camera_drift() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        app.session.prefs.stylus_only_drawing = false;
        run_editor_frame_with_hooks(&ctx, &mut app, 0.016, Vec::new())
            .drop_without_applying_deltas();

        app.session
            .commit_raw_stroke(
                PenSettings::fountain_pen(),
                vec![
                    StrokeSample::from_xy_pressure(100.0, 140.0, 0.7),
                    StrokeSample::from_xy_pressure(180.0, 140.0, 0.7),
                ],
            )
            .unwrap();
        let mut t = run_multi_finger_tap(
            &ctx,
            &mut app,
            0.10,
            &[pos2(410.0, 320.0), pos2(470.0, 320.0)],
            1,
            0.0,
            0.04,
        );
        assert!(app.session.doc.strokes.is_empty());

        let pan_0 = app.view.pan;
        let zoom_0 = app.view.zoom;
        t += 0.12;
        // Arched 3-finger landing with 0.21s stagger and outer flatten/roll (~16px spread/centroid delta).
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            t,
            vec![test_touch(30, egui::TouchPhase::Start, pos2(370.0, 330.0))],
        )
        .drop_without_applying_deltas();
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            t + 0.11,
            vec![test_touch(31, egui::TouchPhase::Start, pos2(445.0, 300.0))],
        )
        .drop_without_applying_deltas();
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            t + 0.21,
            vec![test_touch(32, egui::TouchPhase::Start, pos2(530.0, 355.0))],
        )
        .drop_without_applying_deltas();
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            t + 0.27,
            vec![
                test_touch(30, egui::TouchPhase::Move, pos2(362.0, 344.0)),
                test_touch(31, egui::TouchPhase::Move, pos2(449.0, 316.0)),
                test_touch(32, egui::TouchPhase::Move, pos2(544.0, 368.0)),
            ],
        )
        .drop_without_applying_deltas();
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            t + 0.34,
            vec![test_touch(30, egui::TouchPhase::End, pos2(362.0, 344.0))],
        )
        .drop_without_applying_deltas();
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            t + 0.38,
            vec![
                test_touch(31, egui::TouchPhase::End, pos2(449.0, 316.0)),
                test_touch(32, egui::TouchPhase::End, pos2(544.0, 368.0)),
            ],
        )
        .drop_without_applying_deltas();

        assert_eq!(app.session.doc.strokes.len(), 1);
        assert!((app.view.zoom - zoom_0).abs() < 1e-6);
        assert!((app.view.pan[0] - pan_0[0]).abs() < 1e-6);
        assert!((app.view.pan[1] - pan_0[1]).abs() < 1e-6);
    }

    #[test]
    fn staggered_three_finger_tap_after_stylus_lift_rescues_finger_one_and_redoes() {
        use std::sync::{
            Arc, Mutex,
            atomic::{AtomicBool, Ordering},
        };

        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        app.session.prefs.stylus_only_drawing = false;

        let pen_prox = Arc::new(AtomicBool::new(false));
        let transitions_q: Arc<Mutex<Vec<crate::stylus::PlatformTouchTransition>>> =
            Arc::new(Mutex::new(Vec::new()));
        let p_prox = Arc::clone(&pen_prox);
        let t_q = Arc::clone(&transitions_q);
        app.hooks.pen_pointer_id = Some(Box::new(|| None));
        app.hooks.pen_in_proximity = Some(Box::new(move || p_prox.load(Ordering::Relaxed)));
        app.hooks.pen_in_contact = Some(Box::new(|| false));
        app.hooks.pointer_device_kind = Some(Box::new(|| crate::stylus::PointerDeviceKind::Touch));
        app.hooks.touch_transitions = Some(Box::new(move || {
            t_q.lock()
                .map(|mut g| std::mem::take(&mut *g))
                .unwrap_or_default()
        }));

        run_editor_frame_with_hooks(&ctx, &mut app, 0.016, Vec::new())
            .drop_without_applying_deltas();
        app.session
            .commit_raw_stroke(
                PenSettings::fountain_pen(),
                vec![
                    StrokeSample::from_xy_pressure(100.0, 140.0, 0.7),
                    StrokeSample::from_xy_pressure(180.0, 140.0, 0.7),
                ],
            )
            .unwrap();
        let mut t = run_multi_finger_tap(
            &ctx,
            &mut app,
            0.10,
            &[pos2(410.0, 320.0), pos2(470.0, 320.0)],
            1,
            0.0,
            0.04,
        );
        assert!(app.session.doc.strokes.is_empty());

        // Finger 1 arrives while PostLift stylus proximity grace is still active, then Fingers 2 & 3 join.
        pen_prox.store(true, Ordering::Relaxed);
        t += 0.10;
        transitions_q
            .lock()
            .unwrap()
            .push(crate::stylus::PlatformTouchTransition {
                pointer_id: 41,
                kind: crate::stylus::PlatformTouchTransitionKind::Start,
                class: crate::stylus::PlatformTouchClass::NonPen,
                pos_px: Some([380.0, 320.0]),
            });
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            t,
            vec![test_touch(41, egui::TouchPhase::Start, pos2(380.0, 320.0))],
        )
        .drop_without_applying_deltas();

        pen_prox.store(false, Ordering::Relaxed);
        {
            let mut q = transitions_q.lock().unwrap();
            q.push(crate::stylus::PlatformTouchTransition {
                pointer_id: 42,
                kind: crate::stylus::PlatformTouchTransitionKind::Start,
                class: crate::stylus::PlatformTouchClass::NonPen,
                pos_px: Some([450.0, 310.0]),
            });
            q.push(crate::stylus::PlatformTouchTransition {
                pointer_id: 43,
                kind: crate::stylus::PlatformTouchTransitionKind::Start,
                class: crate::stylus::PlatformTouchClass::NonPen,
                pos_px: Some([520.0, 340.0]),
            });
        }
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            t + 0.04,
            vec![
                test_touch(42, egui::TouchPhase::Start, pos2(450.0, 310.0)),
                test_touch(43, egui::TouchPhase::Start, pos2(520.0, 340.0)),
            ],
        )
        .drop_without_applying_deltas();

        {
            let mut q = transitions_q.lock().unwrap();
            q.push(crate::stylus::PlatformTouchTransition {
                pointer_id: 41,
                kind: crate::stylus::PlatformTouchTransitionKind::End,
                class: crate::stylus::PlatformTouchClass::NonPen,
                pos_px: Some([380.0, 320.0]),
            });
            q.push(crate::stylus::PlatformTouchTransition {
                pointer_id: 42,
                kind: crate::stylus::PlatformTouchTransitionKind::End,
                class: crate::stylus::PlatformTouchClass::NonPen,
                pos_px: Some([450.0, 310.0]),
            });
            q.push(crate::stylus::PlatformTouchTransition {
                pointer_id: 43,
                kind: crate::stylus::PlatformTouchTransitionKind::End,
                class: crate::stylus::PlatformTouchClass::NonPen,
                pos_px: Some([520.0, 340.0]),
            });
        }
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            t + 0.08,
            vec![
                test_touch(41, egui::TouchPhase::End, pos2(380.0, 320.0)),
                test_touch(42, egui::TouchPhase::End, pos2(450.0, 310.0)),
                test_touch(43, egui::TouchPhase::End, pos2(520.0, 340.0)),
            ],
        )
        .drop_without_applying_deltas();

        assert_eq!(app.session.doc.strokes.len(), 1);
    }

    #[test]
    fn draw_and_hold_straight_line_snaps_to_horizontal_vertical_and_45_on_shift_and_touch_hold() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        app.session.prefs.stylus_only_drawing = false;
        app.session.prefs.snap_to_grid = false;
        app.session.prefs.snap_to_alignment_guides = false;
        let xf = page_affine(&app);
        let to_screen = |x: f64, y: f64| {
            let screen = xf.to_screen(Point::new(x, y));
            pos2(screen.x as f32, screen.y as f32)
        };
        let run_mods = |ctx: &egui::Context,
                        app: &mut PaperCraftApp,
                        time: f64,
                        modifiers: egui::Modifiers,
                        events: Vec<egui::Event>| {
            let mut full_events = vec![egui::Event::ModifiersChanged(modifiers)];
            full_events.extend(events);
            let mut raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1280.0, 800.0))),
                time: Some(time),
                predicted_dt: 0.016,
                events: full_events,
                ..Default::default()
            };
            <PaperCraftApp as eframe::App>::raw_input_hook(app, ctx, &mut raw);
            ctx.run_ui(raw, |ui| app.show_ui(ui))
                .drop_without_applying_deltas();
        };

        // 1. Desktop Shift: draw freehand -> hold to lock straight line -> press Shift mid-hold -> sweep near 0, 45, 90 deg -> commit snapped!
        let start = to_screen(160.0, 260.0);
        let off_horiz = to_screen(320.0, 284.0); // ~8.5 deg off horizontal
        let mut events = vec![
            egui::Event::PointerMoved(start),
            egui::Event::PointerButton {
                pos: start,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ];
        for step in 1..=8 {
            let frac = f64::from(step) / 8.0;
            events.push(egui::Event::PointerMoved(to_screen(
                160.0 + 160.0 * frac,
                260.0 + 24.0 * frac,
            )));
        }
        run_mods(&ctx, &mut app, 1.0, egui::Modifiers::NONE, events);
        run_mods(&ctx, &mut app, 1.75, egui::Modifiers::NONE, Vec::new());
        assert!(
            app.session
                .live_stroke
                .as_ref()
                .is_some_and(papercraft_engine::LiveStroke::is_locked_single_straight_line)
        );

        // Press Shift without moving pointer yet: must snap preview immediately to exact horizontal (y == 260.0).
        run_mods(&ctx, &mut app, 1.80, egui::Modifiers::SHIFT, Vec::new());
        let h_end = app
            .session
            .live_stroke
            .as_ref()
            .unwrap()
            .smoothed_preview
            .last()
            .unwrap()
            .point();
        assert!(
            (h_end.y - 260.0).abs() < 1e-3,
            "expected horizontal snap, got {h_end:?}"
        );
        assert!(h_end.x > 300.0);

        // Sweep smoothly toward ~45 deg while holding Shift.
        run_mods(
            &ctx,
            &mut app,
            1.85,
            egui::Modifiers::SHIFT,
            vec![egui::Event::PointerMoved(to_screen(280.0, 360.0))],
        );
        let d_end = app
            .session
            .live_stroke
            .as_ref()
            .unwrap()
            .smoothed_preview
            .last()
            .unwrap()
            .point();
        assert!(
            ((d_end.x - 160.0) - (d_end.y - 260.0)).abs() < 1e-2,
            "expected 45-degree snap, got {d_end:?}"
        );

        // Sweep near vertical (~80 deg) while still holding Shift -> snaps to exact vertical (x == 160.0).
        let near_vert = to_screen(180.0, 420.0);
        run_mods(
            &ctx,
            &mut app,
            1.90,
            egui::Modifiers::SHIFT,
            vec![egui::Event::PointerMoved(near_vert)],
        );
        let v_end = app
            .session
            .live_stroke
            .as_ref()
            .unwrap()
            .smoothed_preview
            .last()
            .unwrap()
            .point();
        assert!(
            (v_end.x - 160.0).abs() < 1e-3,
            "expected vertical snap, got {v_end:?}"
        );

        // Release Shift mid-hold -> returns preview to cursor coordinate (x ~ 180.0).
        run_mods(&ctx, &mut app, 1.95, egui::Modifiers::NONE, Vec::new());
        let free_end = app
            .session
            .live_stroke
            .as_ref()
            .unwrap()
            .smoothed_preview
            .last()
            .unwrap()
            .point();
        assert!(
            (free_end.x - 180.0).abs() < 0.25,
            "expected unlocked endpoint near 180, got {free_end:?}"
        );

        // Press Shift again and release pointer -> commits exact vertical line!
        run_mods(
            &ctx,
            &mut app,
            2.00,
            egui::Modifiers::SHIFT,
            vec![egui::Event::PointerButton {
                pos: near_vert,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::SHIFT,
            }],
        );
        assert_eq!(app.session.doc.strokes.len(), 1);
        let committed_v = &app.session.doc.strokes[0].smoothed_points;
        assert!(
            committed_v.iter().all(|pt| (pt.x - 160.0).abs() < 1e-2),
            "committed Shift line must stay strictly vertical"
        );
        let _ = off_horiz;

        // 2. Touch screen Finger 1 + Finger 2 hold (no keyboard): locking straight line then holding 2nd finger snaps live without zoom/pan or Undo!
        let zoom_0 = app.view.zoom;
        let pan_0 = app.view.pan;
        let t_start = to_screen(220.0, 180.0);
        let t_draw_end = to_screen(380.0, 196.0);
        let mut t_events = vec![test_touch(1, egui::TouchPhase::Start, t_start)];
        for step in 1..=6 {
            let frac = f64::from(step) / 6.0;
            t_events.push(test_touch(
                1,
                egui::TouchPhase::Move,
                to_screen(220.0 + 160.0 * frac, 180.0 + 16.0 * frac),
            ));
        }
        run_mods(&ctx, &mut app, 3.0, egui::Modifiers::NONE, t_events);
        run_mods(&ctx, &mut app, 3.75, egui::Modifiers::NONE, Vec::new());
        assert!(
            app.session
                .live_stroke
                .as_ref()
                .is_some_and(papercraft_engine::LiveStroke::is_locked_single_straight_line)
        );

        // Place Finger 2 anywhere on canvas while Finger 1 remains down -> must snap cleanly without aborting or panning!
        run_mods(
            &ctx,
            &mut app,
            3.80,
            egui::Modifiers::NONE,
            vec![test_touch(2, egui::TouchPhase::Start, pos2(120.0, 420.0))],
        );
        assert!(app.session.live_stroke.is_some());
        let t_snap_h = app
            .session
            .live_stroke
            .as_ref()
            .unwrap()
            .smoothed_preview
            .last()
            .unwrap()
            .point();
        assert!(
            (t_snap_h.y - 180.0).abs() < 1e-3,
            "2nd finger hold must snap horizontal, got {t_snap_h:?}"
        );

        // Move Finger 2 slightly while sweeping Finger 1 to near-vertical, then lift Finger 2 -> unlocks cleanly without canceling Finger 1!
        let near_vert_2 = to_screen(232.0, 340.0);
        run_mods(
            &ctx,
            &mut app,
            3.85,
            egui::Modifiers::NONE,
            vec![
                test_touch(1, egui::TouchPhase::Move, near_vert_2),
                test_touch(2, egui::TouchPhase::Move, pos2(130.0, 430.0)),
            ],
        );
        let t_snap_v = app
            .session
            .live_stroke
            .as_ref()
            .unwrap()
            .smoothed_preview
            .last()
            .unwrap()
            .point();
        assert!(
            (t_snap_v.x - 220.0).abs() < 1e-3,
            "2nd finger hold must track vertical sweep, got {t_snap_v:?}"
        );
        run_mods(
            &ctx,
            &mut app,
            3.90,
            egui::Modifiers::NONE,
            vec![test_touch(2, egui::TouchPhase::End, pos2(130.0, 430.0))],
        );
        assert!(
            app.session.live_stroke.is_some(),
            "lifting 2nd finger must keep line drag alive"
        );

        // Re-hold a fresh 2nd finger (id=3) and lift Finger 1 -> commits snapped vertical stroke, then lift Finger 3 without triggering Undo!
        run_mods(
            &ctx,
            &mut app,
            3.95,
            egui::Modifiers::NONE,
            vec![test_touch(3, egui::TouchPhase::Start, pos2(120.0, 420.0))],
        );
        run_mods(
            &ctx,
            &mut app,
            4.00,
            egui::Modifiers::NONE,
            vec![test_touch(1, egui::TouchPhase::End, near_vert_2)],
        );
        run_mods(
            &ctx,
            &mut app,
            4.04,
            egui::Modifiers::NONE,
            vec![test_touch(3, egui::TouchPhase::End, pos2(120.0, 420.0))],
        );
        assert_eq!(
            app.session.doc.strokes.len(),
            2,
            "must commit snapped stroke and never trigger 2-finger Undo"
        );
        assert!((app.view.zoom - zoom_0).abs() < 1e-6);
        assert!((app.view.pan[0] - pan_0[0]).abs() < 1e-6);
        assert!((app.view.pan[1] - pan_0[1]).abs() < 1e-6);
        assert!(
            app.session.doc.strokes[1]
                .smoothed_points
                .iter()
                .all(|pt| (pt.x - 220.0).abs() < 1e-2)
        );
        let _ = t_draw_end;
    }

    #[test]
    fn draw_and_hold_stylus_line_ignores_resting_palm_and_snaps_on_fresh_finger() {
        let ctx = egui::Context::default();
        let run_mods = |ctx: &egui::Context,
                        app: &mut PaperCraftApp,
                        time: f64,
                        modifiers: egui::Modifiers,
                        events: Vec<egui::Event>| {
            let mut full_events = vec![egui::Event::ModifiersChanged(modifiers)];
            full_events.extend(events);
            let mut raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1280.0, 800.0))),
                time: Some(time),
                predicted_dt: 0.016,
                events: full_events,
                ..Default::default()
            };
            <PaperCraftApp as eframe::App>::raw_input_hook(app, ctx, &mut raw);
            ctx.run_ui(raw, |ui| app.show_ui(ui))
                .drop_without_applying_deltas();
        };

        // 3. Stylus + pre-existing resting palm vs deliberate opposite-hand finger touch after lock.
        use std::sync::{
            Arc, Mutex,
            atomic::{AtomicBool, Ordering},
        };
        let mut s_app = setup_editor_app(&ctx);
        s_app.session.prefs.stylus_only_drawing = true;
        s_app.session.prefs.snap_to_grid = false;
        s_app.session.prefs.snap_to_alignment_guides = false;
        let pen_contact = Arc::new(AtomicBool::new(false));
        let pen_id_flag = Arc::new(AtomicBool::new(false));
        let transitions_q: Arc<Mutex<Vec<crate::stylus::PlatformTouchTransition>>> =
            Arc::new(Mutex::new(Vec::new()));
        let pc = Arc::clone(&pen_contact);
        let pi_id = Arc::clone(&pen_id_flag);
        let pi_prox = Arc::clone(&pen_id_flag);
        let pi_kind = Arc::clone(&pen_id_flag);
        let tq = Arc::clone(&transitions_q);
        s_app.hooks.pen_pointer_id = Some(Box::new(move || {
            pi_id.load(Ordering::Relaxed).then_some(77)
        }));
        s_app.hooks.pen_in_proximity = Some(Box::new(move || pi_prox.load(Ordering::Relaxed)));
        s_app.hooks.pen_in_contact = Some(Box::new(move || pc.load(Ordering::Relaxed)));
        s_app.hooks.pointer_device_kind = Some(Box::new(move || {
            if pi_kind.load(Ordering::Relaxed) {
                crate::stylus::PointerDeviceKind::Pen
            } else {
                crate::stylus::PointerDeviceKind::Touch
            }
        }));
        s_app.hooks.touch_transitions = Some(Box::new(move || {
            tq.lock()
                .map(|mut g| std::mem::take(&mut *g))
                .unwrap_or_default()
        }));

        run_mods(&ctx, &mut s_app, 0.016, egui::Modifiers::NONE, Vec::new());
        // Pre-existing resting palm (id=90) while stylus starts drawing.
        pen_contact.store(true, Ordering::Relaxed);
        pen_id_flag.store(true, Ordering::Relaxed);
        let s_xf = page_affine(&s_app);
        let s_to_screen = |x: f64, y: f64| {
            let scr = s_xf.to_screen(Point::new(x, y));
            pos2(scr.x as f32, scr.y as f32)
        };
        let p0 = s_to_screen(150.0, 220.0);
        let p_end = s_to_screen(310.0, 240.0);
        let mut s_events = vec![
            egui::Event::Touch {
                device_id: egui::TouchDeviceId(0),
                id: egui::TouchId(77),
                phase: egui::TouchPhase::Start,
                pos: p0,
                force: Some(0.6),
            },
            egui::Event::PointerMoved(p0),
            egui::Event::PointerButton {
                pos: p0,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
            test_touch(90, egui::TouchPhase::Start, pos2(420.0, 420.0)),
        ];
        for step in 1..=6 {
            let frac = f64::from(step) / 6.0;
            let pt = s_to_screen(150.0 + 160.0 * frac, 220.0 + 20.0 * frac);
            s_events.push(egui::Event::Touch {
                device_id: egui::TouchDeviceId(0),
                id: egui::TouchId(77),
                phase: egui::TouchPhase::Move,
                pos: pt,
                force: Some(0.6),
            });
            s_events.push(egui::Event::PointerMoved(pt));
        }
        run_mods(&ctx, &mut s_app, 1.0, egui::Modifiers::NONE, s_events);
        run_mods(&ctx, &mut s_app, 1.75, egui::Modifiers::NONE, Vec::new());
        assert!(
            s_app
                .session
                .live_stroke
                .as_ref()
                .is_some_and(papercraft_engine::LiveStroke::is_locked_single_straight_line)
        );
        // Pre-existing palm 90 MUST NOT trigger angle snap!
        let palm_ignored_end = s_app
            .session
            .live_stroke
            .as_ref()
            .unwrap()
            .smoothed_preview
            .last()
            .unwrap()
            .point();
        assert!(
            (palm_ignored_end.y - 240.0).abs() < 0.5,
            "pre-existing resting palm must not snap angle, got {palm_ignored_end:?}"
        );

        // Fresh deliberate finger (id=91) touching down AFTER lock snaps cleanly to horizontal!
        run_mods(
            &ctx,
            &mut s_app,
            1.80,
            egui::Modifiers::NONE,
            vec![test_touch(91, egui::TouchPhase::Start, pos2(90.0, 320.0))],
        );
        let pen_snapped = s_app
            .session
            .live_stroke
            .as_ref()
            .unwrap()
            .smoothed_preview
            .last()
            .unwrap()
            .point();
        assert!(
            (pen_snapped.y - 220.0).abs() < 1e-3,
            "fresh 2nd finger after lock must snap stylus line horizontal, got {pen_snapped:?}"
        );

        // OS FLAG_CANCELED on 91 immediately cancels the modifier safely!
        transitions_q
            .lock()
            .unwrap()
            .push(crate::stylus::PlatformTouchTransition {
                pointer_id: 91,
                kind: crate::stylus::PlatformTouchTransitionKind::Cancel,
                class: crate::stylus::PlatformTouchClass::NonPen,
                pos_px: Some([90.0, 320.0]),
            });
        run_mods(
            &ctx,
            &mut s_app,
            1.84,
            egui::Modifiers::NONE,
            vec![test_touch(91, egui::TouchPhase::End, pos2(90.0, 320.0))],
        );
        let after_cancel = s_app
            .session
            .live_stroke
            .as_ref()
            .unwrap()
            .smoothed_preview
            .last()
            .unwrap()
            .point();
        assert!(
            (after_cancel.y - 240.0).abs() < 0.5,
            "OS palm cancel must unlock snap, got {after_cancel:?}"
        );
        let _ = p_end;
    }

    #[test]
    fn resize_corner_locks_proportions_with_ui_toggle_and_second_finger_hold() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        app.session.prefs.stylus_only_drawing = false;
        app.session.prefs.snap_to_grid = false;
        app.session.prefs.snap_to_alignment_guides = false;
        crate::activate_select_tool(&mut app);

        let mut img = papercraft_doc::SavedElement::built_ins()
            .into_iter()
            .next()
            .and_then(|el| el.images.into_iter().next())
            .expect("built-in sticker image");
        img.x = 180.0;
        img.y = 200.0;
        img.width = 200.0;
        img.height = 100.0; // 2:1 aspect ratio
        let mut next = (*app.session.doc).clone();
        next.images.push(std::sync::Arc::new(img));
        next.sync_active_to_pages();
        app.session.doc = std::sync::Arc::new(next);
        set_selection(&mut app, vec![SelectedObject::Image(0)]);

        run_editor_frame_with_hooks(&ctx, &mut app, 0.016, Vec::new())
            .drop_without_applying_deltas();

        // 1. Toggle UI Lock Proportions command ON -> corner resize stays 2:1 without Shift/Ctrl.
        app.session
            .execute(
                "selection.setLockProportions",
                &serde_json::json!({ "locked": true }),
            )
            .unwrap();
        assert!(app.session.prefs.lock_proportions_on_resize);

        let painter = ctx.layer_painter(egui::LayerId::background());
        let b0 = selected_objects_bounds(&app, &painter, page_affine(&app)).unwrap();
        let corner0 = non_text_corner_handles(b0)[3];
        let uneven_drag = pos2(corner0.x + 120.0, corner0.y - 25.0);
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.032,
            vec![
                egui::Event::PointerMoved(corner0),
                egui::Event::PointerButton {
                    pos: corner0,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerMoved(uneven_drag),
                egui::Event::PointerButton {
                    pos: uneven_drag,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        )
        .drop_without_applying_deltas();
        let img_locked = &app.session.doc.images[0];
        let locked_ratio = img_locked.width / img_locked.height;
        assert!(
            (locked_ratio - 2.0).abs() < 1e-2,
            "UI lock_proportions_on_resize must keep 2:1 ratio on corner drag, got {locked_ratio}"
        );

        // Side handle STILL allows single-axis stretching even while corner Lock Proportions is ON.
        let b1 = selected_objects_bounds(&app, &painter, page_affine(&app)).unwrap();
        let side_right = non_text_side_handles(b1)[1].0;
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.064,
            vec![
                egui::Event::PointerMoved(side_right),
                egui::Event::PointerButton {
                    pos: side_right,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerMoved(pos2(side_right.x + 60.0, side_right.y)),
                egui::Event::PointerButton {
                    pos: pos2(side_right.x + 60.0, side_right.y),
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        )
        .drop_without_applying_deltas();
        let img_side = &app.session.doc.images[0];
        assert!(img_side.width / img_side.height > 2.2);

        // Reset lock OFF and test Touch Finger 1 corner drag + Finger 2 held on canvas.
        app.session
            .execute(
                "selection.setLockProportions",
                &serde_json::json!({ "locked": false }),
            )
            .unwrap();
        let base_ratio = app.session.doc.images[0].width / app.session.doc.images[0].height;
        let zoom_0 = app.view.zoom;
        let pan_0 = app.view.pan;
        let b2 = selected_objects_bounds(&app, &painter, page_affine(&app)).unwrap();
        let corner2 = non_text_corner_handles(b2)[3];
        let touch_stretch = pos2(corner2.x + 110.0, corner2.y - 20.0);

        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.10,
            vec![test_touch(50, egui::TouchPhase::Start, corner2)],
        )
        .drop_without_applying_deltas();
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.12,
            vec![test_touch(50, egui::TouchPhase::Move, touch_stretch)],
        )
        .drop_without_applying_deltas();
        let free_ratio = app.session.doc.images[0].width / app.session.doc.images[0].height;
        assert!(
            (free_ratio - base_ratio).abs() > 0.4,
            "touch corner drag without 2nd finger must stretch freely"
        );

        // Put Finger 2 on screen mid-drag -> must snap back to exact base_ratio without canceling resize or panning/zooming!
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.14,
            vec![test_touch(51, egui::TouchPhase::Start, pos2(110.0, 420.0))],
        )
        .drop_without_applying_deltas();
        assert!(app.view.selection_drag.is_some());
        let snapped_ratio = app.session.doc.images[0].width / app.session.doc.images[0].height;
        assert!(
            (snapped_ratio - base_ratio).abs() < 1e-2,
            "holding 2nd finger mid-drag must restore base ratio {base_ratio}, got {snapped_ratio}"
        );

        // Keep dragging Finger 1 while Finger 2 is held -> ratio stays locked, camera stays still.
        let touch_diag = pos2(touch_stretch.x + 30.0, touch_stretch.y + 30.0);
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.16,
            vec![test_touch(50, egui::TouchPhase::Move, touch_diag)],
        )
        .drop_without_applying_deltas();
        let held_move_ratio = app.session.doc.images[0].width / app.session.doc.images[0].height;
        assert!((held_move_ratio - base_ratio).abs() < 1e-2);

        // Release Finger 2 while Finger 1 stays down -> returns to free aspect without ending drag!
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.18,
            vec![test_touch(51, egui::TouchPhase::End, pos2(110.0, 420.0))],
        )
        .drop_without_applying_deltas();
        assert!(app.view.selection_drag.is_some());
        let released_ratio = app.session.doc.images[0].width / app.session.doc.images[0].height;
        assert!((released_ratio - base_ratio).abs() > 0.3);

        // Re-press Finger 2 and finish Finger 1 -> commits locked ratio cleanly without zooming/panning.
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.20,
            vec![test_touch(52, egui::TouchPhase::Start, pos2(110.0, 420.0))],
        )
        .drop_without_applying_deltas();
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.22,
            vec![test_touch(50, egui::TouchPhase::End, touch_diag)],
        )
        .drop_without_applying_deltas();
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.24,
            vec![test_touch(52, egui::TouchPhase::End, pos2(110.0, 420.0))],
        )
        .drop_without_applying_deltas();
        let final_ratio = app.session.doc.images[0].width / app.session.doc.images[0].height;
        assert!((final_ratio - base_ratio).abs() < 1e-2);
        assert!((app.view.zoom - zoom_0).abs() < 1e-6);
        assert!((app.view.pan[0] - pan_0[0]).abs() < 1e-6);
        assert!((app.view.pan[1] - pan_0[1]).abs() < 1e-6);
    }

    #[test]
    fn shape_insert_drag_constrains_to_square_and_45_deg_on_second_finger_hold() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        app.session.prefs.stylus_only_drawing = false;
        app.session.prefs.snap_to_grid = false;
        app.session.prefs.snap_to_alignment_guides = false;
        run_editor_frame_with_hooks(&ctx, &mut app, 0.016, Vec::new())
            .drop_without_applying_deltas();

        // 1. Rectangle shape constrained to 1:1 square via 2nd finger hold.
        app.view.shape_insert_mode = true;
        app.view.selected_shape_kind = ShapeKind::Rectangle;
        let r0 = pos2(300.0, 240.0);
        let r1 = pos2(440.0, 310.0);
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.05,
            vec![test_touch(60, egui::TouchPhase::Start, r0)],
        )
        .drop_without_applying_deltas();
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.08,
            vec![test_touch(60, egui::TouchPhase::Move, r1)],
        )
        .drop_without_applying_deltas();
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.10,
            vec![test_touch(61, egui::TouchPhase::Start, pos2(120.0, 420.0))],
        )
        .drop_without_applying_deltas();
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.12,
            vec![test_touch(60, egui::TouchPhase::End, r1)],
        )
        .drop_without_applying_deltas();
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.14,
            vec![test_touch(61, egui::TouchPhase::End, pos2(120.0, 420.0))],
        )
        .drop_without_applying_deltas();
        assert_eq!(app.session.doc.shapes.len(), 1);
        let rect_shape = &app.session.doc.shapes[0];
        let w = (rect_shape.x2 - rect_shape.x1).abs();
        let h = (rect_shape.y2 - rect_shape.y1).abs();
        assert!(
            (w - h).abs() < 1e-2,
            "expected 1:1 square with 2nd finger, got {w}x{h}"
        );

        // 2. Line shape constrained to exact horizontal via 2nd finger hold.
        app.view.clear_selection();
        app.view.shape_insert_mode = true;
        app.view.selected_shape_kind = ShapeKind::Line;
        run_editor_frame_with_hooks(&ctx, &mut app, 0.16, Vec::new())
            .drop_without_applying_deltas();
        let l0 = pos2(560.0, 240.0);
        let l1 = pos2(720.0, 258.0);
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.20,
            vec![test_touch(62, egui::TouchPhase::Start, l0)],
        )
        .drop_without_applying_deltas();
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.22,
            vec![test_touch(62, egui::TouchPhase::Move, l1)],
        )
        .drop_without_applying_deltas();
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.24,
            vec![test_touch(63, egui::TouchPhase::Start, pos2(120.0, 260.0))],
        )
        .drop_without_applying_deltas();
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.26,
            vec![test_touch(62, egui::TouchPhase::End, l1)],
        )
        .drop_without_applying_deltas();
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.28,
            vec![test_touch(63, egui::TouchPhase::End, pos2(120.0, 260.0))],
        )
        .drop_without_applying_deltas();
        assert_eq!(app.session.doc.shapes.len(), 2);
        let line_shape = &app.session.doc.shapes[1];
        assert!(
            (line_shape.y2 - line_shape.y1).abs() < 1e-2,
            "expected horizontal snapped line shape, got y1={} y2={}",
            line_shape.y1,
            line_shape.y2
        );
    }

    fn collect_leaf_shapes<'a>(shape: &'a egui::Shape, out: &mut Vec<&'a egui::Shape>) {
        if let egui::Shape::Vec(children) = shape {
            for ch in children {
                collect_leaf_shapes(ch, out);
            }
        } else {
            out.push(shape);
        }
    }

    #[test]
    fn highlighter_draw_and_hold_live_and_committed_render_behind_foreground_ink() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        app.wgpu_enabled = false;
        let orange = papercraft_color::Color::from_rgba8(255, 110, 0, 255);
        let mut next_doc = (*app.session.doc).clone();
        next_doc.paper_color = PaperColor::PureWhite;
        next_doc.sync_active_to_pages();
        app.session.doc = Arc::new(next_doc);
        let xf = page_affine(&app);
        let to_scr = |px: f64, py: f64| -> Pos2 {
            let s = xf.to_screen(Point::new(px, py));
            pos2(s.x as f32, s.y as f32)
        };

        // 1. Commit an orange foreground stroke (`160..360, 260`).
        let mut fg_pen = app.session.pen(PenKind::FountainPen).clone();
        fg_pen.color = orange;
        fg_pen.size = 6.0;
        let fg_pts = vec![
            StrokeSample::from_xy_pressure(160.0, 260.0, 0.8),
            StrokeSample::from_xy_pressure(360.0, 260.0, 0.8),
        ];
        assert!(app.session.commit_raw_stroke(fg_pen, fg_pts).is_some());

        // 2. Select Highlighter and perform Draw & Hold with a sharp bend -> Snapped: Open Polygon.
        app.session
            .execute("tool.select", &serde_json::json!({ "tool": "Highlighter" }))
            .unwrap();
        let hl_pts = [
            to_scr(190.0, 260.0),
            to_scr(235.0, 260.0),
            to_scr(280.0, 260.0),
            to_scr(305.0, 290.0),
            to_scr(330.0, 320.0),
        ];
        let mut draw_events = vec![
            egui::Event::PointerMoved(hl_pts[0]),
            egui::Event::PointerButton {
                pos: hl_pts[0],
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ];
        for p in &hl_pts[1..] {
            draw_events.push(egui::Event::PointerMoved(*p));
        }
        run_editor_frame_with_hooks(&ctx, &mut app, 1.0, draw_events)
            .drop_without_applying_deltas();
        let mut out_hold = run_editor_frame_with_hooks(&ctx, &mut app, 1.70, Vec::new());
        let hold_shapes = std::mem::take(&mut out_hold.shapes);
        let hold_set = std::mem::take(&mut out_hold.textures_delta.set);
        out_hold.drop_without_applying_deltas();

        let live_shape = app
            .session
            .live_stroke
            .as_ref()
            .and_then(|l| l.recognized_shape.as_ref())
            .expect("expected Highlighter Open Polygon lock on hold");
        assert!(live_shape.open);
        assert!(live_shape.is_highlighter);

        let yellow_tex_ids: Vec<egui::TextureId> = hold_set
            .iter()
            .filter_map(|(id, deltas)| {
                let has_yellow_hl = deltas.iter().any(|delta| {
                    let egui::ImageData::Color(img) = &delta.image;
                    img.pixels.iter().any(|px| {
                        let [r, g, b, a] = px.to_srgba_unmultiplied();
                        a > 20 && a < 200 && r > 180 && g > 150 && b < 120
                    })
                });
                has_yellow_hl.then_some(*id)
            })
            .collect();
        assert!(
            !yellow_tex_ids.is_empty(),
            "expected isolated live highlighter shape texture upload in Band 1 while holding"
        );

        let mut leaves = Vec::new();
        for cs in &hold_shapes {
            collect_leaf_shapes(&cs.shape, &mut leaves);
        }
        assert!(
            leaves.iter().any(|s| matches!(
                s,
                egui::Shape::Text(t) if t.galley.text() == "Snapped: Open Polygon"
            )),
            "expected Snapped: Open Polygon HUD label while holding"
        );
        let orange_idx = leaves
            .iter()
            .position(|s| {
                matches!(
                    s,
                    egui::Shape::Mesh(m)
                        if m.texture_id == egui::TextureId::Managed(0)
                            && m.vertices.iter().any(|v| v.color.r() > 240 && v.color.g() < 140 && v.color.b() < 30)
                )
            })
            .expect("expected orange foreground ink mesh");
        let live_hl_idx = leaves
            .iter()
            .position(
                |s| matches!(s, egui::Shape::Mesh(m) if yellow_tex_ids.contains(&m.texture_id)),
            )
            .expect("expected live highlighter shape textured quad");
        assert!(
            live_hl_idx < orange_idx,
            "live Draw & Hold highlighter shape ({live_hl_idx}) must render strictly BEFORE foreground orange ink ({orange_idx})"
        );
        let dock_rect = app.view.color_dock.last_rect;
        let has_fg_yellow_after_ink = leaves.iter().skip(orange_idx + 1).any(|s| {
            matches!(
                s,
                egui::Shape::Mesh(m)
                    if m.texture_id == egui::TextureId::Managed(0)
                        && m.vertices.iter().any(|v| {
                            !dock_rect.contains(v.pos)
                                && v.color.a() > 20
                                && v.color.r() > 230
                                && v.color.g() > 200
                                && v.color.b() < 100
                        })
            )
        });
        assert!(
            !has_fg_yellow_after_ink,
            "live highlighter shape must not emit foreground shape mesh on top of ink"
        );

        // 3. Release -> committed shape stays in Band 1 (`hl_image`) and omitted from Band 2 shape cache.
        let last_hl = *hl_pts.last().unwrap();
        let mut out_commit = run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            1.75,
            vec![egui::Event::PointerButton {
                pos: last_hl,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        let commit_shapes = std::mem::take(&mut out_commit.shapes);
        out_commit.drop_without_applying_deltas();

        assert_eq!(app.session.doc.shapes.len(), 1);
        assert!(app.session.doc.shapes[0].is_highlighter);
        assert!(
            app.canvas_cache
                .shapes
                .items
                .first()
                .is_some_and(Vec::is_empty),
            "committed highlighter shape must be skipped by Band 2 shapes cache"
        );
        assert!(
            app.canvas_cache.committed.hl_rect.is_some(),
            "committed highlighter shape must bake into Band 1 hl_rect/texture"
        );
        let mut commit_leaves = Vec::new();
        for cs in &commit_shapes {
            collect_leaf_shapes(&cs.shape, &mut commit_leaves);
        }
        let commit_orange_idx = commit_leaves
            .iter()
            .position(|s| {
                matches!(
                    s,
                    egui::Shape::Mesh(m)
                        if m.texture_id == egui::TextureId::Managed(0)
                            && m.vertices.iter().any(|v| v.color.r() > 240 && v.color.g() < 140 && v.color.b() < 30)
                )
            })
            .expect("expected committed orange ink mesh");
        let commit_hl_idx = commit_leaves
            .iter()
            .position(|s| {
                matches!(
                    s,
                    egui::Shape::Mesh(m) if !matches!(m.texture_id, egui::TextureId::Managed(0))
                )
            })
            .expect("expected committed Band 1 highlighter texture quad");
        assert!(
            commit_hl_idx < commit_orange_idx,
            "committed Band 1 highlighter image ({commit_hl_idx}) must render before orange ink ({commit_orange_idx})"
        );
    }

    #[test]
    fn shape_rotation_handle_snaps_to_15_degree_increments_with_shift_ctrl_and_second_finger() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        app.session.prefs.stylus_only_drawing = false;
        app.session.prefs.snap_to_grid = false;
        app.session.prefs.snap_to_alignment_guides = false;
        app.session.prefs.lock_proportions_on_resize = true;
        crate::activate_select_tool(&mut app);

        let mut next = (*app.session.doc).clone();
        next.shapes.push(Arc::new(GeometricShape {
            kind: papercraft_doc::ShapeKind::Rectangle,
            x1: 220.0,
            y1: 200.0,
            x2: 380.0,
            y2: 300.0,
            angle_degrees: 0.0,
            curve: 0.0,
            color: papercraft_color::Color::from_rgba8(32, 82, 160, 255),
            width: 2.0,
            fill_color: None,
            line_style: papercraft_doc::ShapeLineStyle::Solid,
            points: Vec::new(),
            open: false,
            is_highlighter: false,
            z_order: 0,
            group_id: 0,
        }));
        next.sync_active_to_pages();
        app.session.doc = std::sync::Arc::new(next);
        set_selection(&mut app, vec![SelectedObject::Shape(0)]);

        run_editor_frame_with_hooks(&ctx, &mut app, 0.016, Vec::new())
            .drop_without_applying_deltas();

        let painter = ctx.layer_painter(egui::LayerId::background());
        let orbit_point = |pivot: Pos2, handle: Pos2, delta_deg: f32| -> Pos2 {
            let base = (handle.y - pivot.y).atan2(handle.x - pivot.x);
            let r = handle.distance(pivot).max(40.0);
            let angle = base + delta_deg.to_radians();
            pos2(pivot.x + r * angle.cos(), pivot.y + r * angle.sin())
        };

        // 1. Free drag without Shift/Ctrl rotates smoothly (NOT snapped) even while lock_proportions_on_resize is ON.
        let b0 = selected_objects_bounds(&app, &painter, page_affine(&app)).unwrap();
        let pivot0 = b0.center();
        let handle0 = non_text_rotation_handle_center(b0);
        let free_target = orbit_point(pivot0, handle0, 22.0);
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.032,
            vec![
                egui::Event::PointerMoved(handle0),
                egui::Event::PointerButton {
                    pos: handle0,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerMoved(free_target),
                egui::Event::PointerButton {
                    pos: free_target,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        )
        .drop_without_applying_deltas();
        let free_angle = normalize_signed_degrees(app.session.doc.shapes[0].angle_degrees);
        assert!(
            (free_angle - 22.0).abs() < 1.5,
            "free drag without Shift/Ctrl should land near 22 deg, got {free_angle}"
        );

        // 2. Shift snaps rotation from the crooked ~22 deg angle onto a true global 15 deg multiple (45 deg)
        //    and displays the live "45°" angle badge while dragging.
        let b1 = selected_objects_bounds(&app, &painter, page_affine(&app)).unwrap();
        let pivot1 = b1.center();
        let handle1 = non_text_rotation_handle_center(b1);
        let shift_target = orbit_point(pivot1, handle1, 21.0); // ~22 + 21 = 43 -> snaps to 45 deg
        let mut out_shift = run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.064,
            vec![
                egui::Event::ModifiersChanged(egui::Modifiers::SHIFT),
                egui::Event::PointerMoved(handle1),
                egui::Event::PointerButton {
                    pos: handle1,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::SHIFT,
                },
                egui::Event::PointerMoved(shift_target),
            ],
        );
        let shift_shapes = std::mem::take(&mut out_shift.shapes);
        out_shift.drop_without_applying_deltas();
        let shift_angle = normalize_signed_degrees(app.session.doc.shapes[0].angle_degrees);
        assert!(
            (shift_angle - 45.0).abs() < 0.25,
            "Shift rotation must snap to exact global 45 deg, got {shift_angle}"
        );
        let mut shift_leaves = Vec::new();
        for cs in &shift_shapes {
            collect_leaf_shapes(&cs.shape, &mut shift_leaves);
        }
        assert!(
            shift_leaves
                .iter()
                .any(|s| matches!(s, egui::Shape::Text(t) if t.galley.text() == "45°")),
            "expected live 45° angle badge during snapped rotation"
        );
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.080,
            vec![
                egui::Event::PointerButton {
                    pos: shift_target,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::SHIFT,
                },
                egui::Event::ModifiersChanged(egui::Modifiers::NONE),
            ],
        )
        .drop_without_applying_deltas();

        // 3. Ctrl snaps rotation to exact 15 deg multiples as well (45 + 42 = 87 -> snaps to 90 deg).
        let b2 = selected_objects_bounds(&app, &painter, page_affine(&app)).unwrap();
        let pivot2 = b2.center();
        let handle2 = non_text_rotation_handle_center(b2);
        let ctrl_target = orbit_point(pivot2, handle2, 42.0);
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.112,
            vec![
                egui::Event::ModifiersChanged(egui::Modifiers::CTRL),
                egui::Event::PointerMoved(handle2),
                egui::Event::PointerButton {
                    pos: handle2,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::CTRL,
                },
                egui::Event::PointerMoved(ctrl_target),
                egui::Event::PointerButton {
                    pos: ctrl_target,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::CTRL,
                },
                egui::Event::ModifiersChanged(egui::Modifiers::NONE),
            ],
        )
        .drop_without_applying_deltas();
        let ctrl_angle = normalize_signed_degrees(app.session.doc.shapes[0].angle_degrees);
        assert!(
            (ctrl_angle - 90.0).abs() < 0.25,
            "Ctrl rotation must snap to exact global 90 deg, got {ctrl_angle}"
        );

        // 4. Mobile two-finger touch: Finger 1 drags rotation handle; holding Finger 2 anywhere on screen
        //    snaps to 15 deg multiples without zooming/panning, and lifting Finger 2 returns to free rotation.
        let zoom_0 = app.view.zoom;
        let pan_0 = app.view.pan;
        let b3 = selected_objects_bounds(&app, &painter, page_affine(&app)).unwrap();
        let pivot3 = b3.center();
        let handle3 = non_text_rotation_handle_center(b3);
        let touch_free_target = orbit_point(pivot3, handle3, 22.0); // 90 + 22 = 112 deg
        let touch_second_target = orbit_point(pivot3, handle3, 38.0); // 90 + 38 = 128 -> snaps to 135 deg

        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.140,
            vec![test_touch(70, egui::TouchPhase::Start, handle3)],
        )
        .drop_without_applying_deltas();
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.160,
            vec![test_touch(70, egui::TouchPhase::Move, touch_free_target)],
        )
        .drop_without_applying_deltas();
        let touch_free_angle = normalize_signed_degrees(app.session.doc.shapes[0].angle_degrees);
        assert!(
            (touch_free_angle - 112.0).abs() < 1.5,
            "single-finger touch rotation should stay free (~112 deg), got {touch_free_angle}"
        );

        // Place Finger 2 anywhere on screen -> snaps immediately to 105 deg without moving Finger 1 or camera.
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.180,
            vec![test_touch(71, egui::TouchPhase::Start, pos2(110.0, 420.0))],
        )
        .drop_without_applying_deltas();
        assert!(app.view.selection_drag.is_some());
        assert!(app.view.touch_constraint_active);
        let touch_snapped_1 = normalize_signed_degrees(app.session.doc.shapes[0].angle_degrees);
        assert!(
            (touch_snapped_1 - 105.0).abs() < 0.25,
            "holding 2nd finger mid-drag must snap 112 deg to 105 deg, got {touch_snapped_1}"
        );

        // Drag Finger 1 while Finger 2 stays held -> snaps to 135 deg, camera stays untouched.
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.200,
            vec![test_touch(70, egui::TouchPhase::Move, touch_second_target)],
        )
        .drop_without_applying_deltas();
        let touch_snapped_2 = normalize_signed_degrees(app.session.doc.shapes[0].angle_degrees);
        assert!(
            (touch_snapped_2 - 135.0).abs() < 0.25,
            "dragging with 2nd finger held must snap 128 deg to 135 deg, got {touch_snapped_2}"
        );

        // Lift Finger 2 while Finger 1 stays down -> returns to free ~128 deg without ending drag.
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.220,
            vec![test_touch(71, egui::TouchPhase::End, pos2(110.0, 420.0))],
        )
        .drop_without_applying_deltas();
        assert!(app.view.selection_drag.is_some());
        let touch_unsnapped = normalize_signed_degrees(app.session.doc.shapes[0].angle_degrees);
        assert!(
            (touch_unsnapped - 128.0).abs() < 1.5,
            "lifting 2nd finger should return to free ~128 deg, got {touch_unsnapped}"
        );

        // Hold Finger 2 again and release Finger 1 -> commits snapped 135 deg with zero camera drift.
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.240,
            vec![test_touch(72, egui::TouchPhase::Start, pos2(110.0, 420.0))],
        )
        .drop_without_applying_deltas();
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.260,
            vec![test_touch(70, egui::TouchPhase::End, touch_second_target)],
        )
        .drop_without_applying_deltas();
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.280,
            vec![test_touch(72, egui::TouchPhase::End, pos2(110.0, 420.0))],
        )
        .drop_without_applying_deltas();
        let final_angle = normalize_signed_degrees(app.session.doc.shapes[0].angle_degrees);
        assert!(
            (final_angle - 135.0).abs() < 0.25,
            "releasing rotation while 2nd finger is held must commit 135 deg, got {final_angle}"
        );
        assert!((app.view.zoom - zoom_0).abs() < 1e-6);
        assert!((app.view.pan[0] - pan_0[0]).abs() < 1e-6);
        assert!((app.view.pan[1] - pan_0[1]).abs() < 1e-6);
    }

    #[test]
    fn inline_editor_highlights_latex_and_canvas_renders_mixed_text_math_cleanly() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        let input = r"Valor R$50 e $(x, y)$ mais \ce{H2O} e $$B(t) = P_0 + t^2$$ fim.";
        let pal = crate::math_highlight::palette_for_background(false);
        let hl_yellow = papercraft_color::Color::from_rgba8(0xFE, 0xF0, 0x8A, 0xCC);
        let hl_start = input.find("Valor R$50").unwrap();
        let hl_end = hl_start + "Valor R$50 e $(x, y)$".len();
        let highlighted = build_text_layout_job(
            input,
            &TextLayoutSpec {
                font: TextFont::Sans,
                size_px: 18.0,
                zoom: 1.0,
                line_spacing: 1.25,
                letter_spacing_px: 0.0,
                max_width_px: 480.0,
                color: Color32::BLACK,
                ink_ctx: None,
                alignment: TextAlignment::Left,
                spans: vec![papercraft_doc::TextSpan {
                    start: hl_start,
                    end: hl_end,
                    highlight: Some(hl_yellow),
                    ..Default::default()
                }],
                link_spans: Vec::new(),
                hide_list_prefix: false,
                highlight_math: Some(pal),
            },
        );
        assert_eq!(highlighted.text, input);
        assert!(
            highlighted
                .sections
                .iter()
                .any(|s| s.format.background == pal.pill_bg && s.format.color == pal.delimiter),
            "expected unhighlighted display math to use indigo pill_bg"
        );
        assert!(
            highlighted
                .sections
                .iter()
                .any(|s| s.format.background == pal.chem_pill_bg
                    && s.format.color == pal.chem_command),
            "expected unhighlighted mhchem to use teal chem_pill_bg"
        );
        let user_hl_inline_math = highlighted
            .sections
            .iter()
            .find(|s| {
                let start: usize = s.byte_range.start.into();
                let end: usize = s.byte_range.end.into();
                start >= hl_start && end <= hl_end && &highlighted.text[start..end] == "$"
            })
            .expect("user-highlighted inline math delimiter");
        assert_eq!(
            user_hl_inline_math.format.background,
            to_color32(hl_yellow),
            "user text highlight must stay clearly separated from formula syntax pills"
        );
        let currency_section = highlighted
            .sections
            .iter()
            .find(|s| {
                let start: usize = s.byte_range.start.into();
                let end: usize = s.byte_range.end.into();
                highlighted.text[start..end].contains("R$50")
            })
            .expect("currency text present");
        assert_eq!(currency_section.format.background, to_color32(hl_yellow));

        app.session
            .execute(
                "text.insert",
                &serde_json::json!({
                    "text": input,
                    "x": 120.0,
                    "y": 140.0,
                    "size": 18.0,
                    "max_width": 440.0,
                }),
            )
            .expect("insert mixed item");
        let item = app.session.doc.texts[0].as_ref().clone();

        let mut frame_out = run_editor_frame_with_hooks(&ctx, &mut app, 0.05, Vec::new());
        let frame_shapes = std::mem::take(&mut frame_out.shapes);
        let mut frame_leaves = Vec::new();
        for cs in &frame_shapes {
            collect_leaf_shapes(&cs.shape, &mut frame_leaves);
        }
        frame_out.drop_without_applying_deltas();
        assert!(
            frame_leaves
                .iter()
                .any(|s| matches!(s, egui::Shape::Mesh(_))),
            "expected mixed math formulas to emit textured GPU mesh quads"
        );
        assert!(
            frame_leaves
                .iter()
                .any(|s| matches!(s, egui::Shape::Text(_))),
            "expected mixed prose runs to emit text shapes"
        );

        assert_eq!(app.canvas_cache.texts.items.len(), 1);
        let mixed = app.canvas_cache.texts.items[0]
            .mixed_layout
            .as_ref()
            .expect("cached mixed layout built")
            .clone();
        assert_eq!(mixed.math_count, 3);
        assert!(mixed.total_height > 45.0);

        let mut mixed_geom_h = 0.0_f32;
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0))),
            ..Default::default()
        };
        ctx.run_ui(raw, |ui| {
            let geom = text_selection_geometry(
                ui.painter(),
                app.session.doc.width,
                &item,
                page_affine(&app),
                app.view.zoom,
            );
            mixed_geom_h = geom.box_size.y;
        })
        .drop_without_applying_deltas();
        let expected_h = mixed.total_height as f32 * app.view.zoom.max(0.05) + 4.0;
        assert!(
            (mixed_geom_h - expected_h).abs() <= 2.0,
            "expected screen geom height ~{expected_h}, got {mixed_geom_h}"
        );
    }

    #[test]
    fn double_clicking_math_block_opens_normal_inline_text_editor_not_latex_modal() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        app.session.prefs.stylus_only_drawing = false;
        crate::activate_select_tool(&mut app);
        app.session
            .execute(
                "math.insert",
                &serde_json::json!({
                    "latex": r"E = mc^2",
                    "display_mode": true,
                    "center_x": 360.0,
                    "center_y": 280.0,
                }),
            )
            .expect("insert math image");
        run_editor_frame_with_hooks(&ctx, &mut app, 0.016, Vec::new())
            .drop_without_applying_deltas();

        let img = app.session.doc.images[0].as_ref().sanitized();
        let center_s = page_affine(&app).to_screen(Point::new(
            img.x + img.width * 0.5,
            img.y + img.height * 0.5,
        ));
        let click_pos = pos2(center_s.x as f32, center_s.y as f32);
        let double_click_events = vec![
            egui::Event::PointerMoved(click_pos),
            egui::Event::PointerButton {
                pos: click_pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
            egui::Event::PointerButton {
                pos: click_pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
            egui::Event::PointerButton {
                pos: click_pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
            egui::Event::PointerButton {
                pos: click_pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ];
        run_editor_frame_with_hooks(&ctx, &mut app, 0.050, double_click_events)
            .drop_without_applying_deltas();

        assert_eq!(app.view.active_modal, None);
        assert!(app.view.text_editing);
        assert_eq!(app.view.text_draft, "$$E = mc^2$$");
        assert!(app.session.doc.images.is_empty());
        assert_eq!(app.session.doc.texts.len(), 1);
    }

    #[test]
    fn standalone_math_texture_adapts_to_dark_mode_auto_contrast_while_keeping_logical_color() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        let dark_ink = papercraft_color::Color::from_rgba8(15, 23, 42, 255);
        app.session
            .execute(
                "math.insert",
                &serde_json::json!({
                    "latex": r"x^2 + y^2",
                    "color": dark_ink,
                    "display_mode": true,
                    "center_x": 320.0,
                    "center_y": 240.0,
                }),
            )
            .expect("insert math");

        run_editor_frame_with_hooks(&ctx, &mut app, 0.02, Vec::new())
            .drop_without_applying_deltas();
        assert_eq!(
            app.image_textures.get(&0).and_then(|t| t.color_rgba),
            Some([15, 23, 42, 255])
        );

        app.session
            .execute(
                "theme.set",
                &serde_json::json!({ "theme": "Dark", "auto_contrast_with_theme": true }),
            )
            .expect("enable dark mode auto contrast");
        run_editor_frame_with_hooks(&ctx, &mut app, 0.04, Vec::new())
            .drop_without_applying_deltas();

        let dark_tex_rgba = app
            .image_textures
            .get(&0)
            .and_then(|t| t.color_rgba)
            .expect("cached math texture color in dark mode");
        assert!(
            dark_tex_rgba[0] > 180 && dark_tex_rgba[1] > 180 && dark_tex_rgba[2] > 180,
            "expected dark-mode auto-contrast math texture to invert light, got {dark_tex_rgba:?}"
        );
        assert_eq!(
            app.session.doc.images[0]
                .math_equation()
                .unwrap()
                .color
                .to_rgba8(),
            [15, 23, 42, 255],
            "logical equation color in document must stay unchanged"
        );
    }

    #[test]
    fn link_at_screen_pos_resolves_multiple_links_in_mixed_math_text() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        let text = "See https://alpha.example and $x^2$ or https://beta.example";
        app.session
            .execute(
                "text.insert",
                &serde_json::json!({
                    "text": text,
                    "x": 100.0,
                    "y": 120.0,
                    "size": 16.0,
                    "max_width": 520.0,
                }),
            )
            .expect("insert mixed text with multiple links");

        run_editor_frame_with_hooks(&ctx, &mut app, 0.02, Vec::new())
            .drop_without_applying_deltas();

        let item = app.session.doc.texts[0].as_ref().sanitized();
        let mixed = cached_or_compute_mixed_layout(&app, 0, &item).expect("mixed layout");
        let xf = page_affine(&app);
        let mut pts_by_link: [Option<Pos2>; 2] = [None, None];
        for line in &mixed.lines {
            for elem in &line.items {
                if let papercraft_engine::MixedLineItem::Text(run) = elem
                    && let Some(li) = run.link_index
                    && li < 2
                {
                    let mid_x = item.x + run.x + run.width * 0.5;
                    let mid_y = item.y + line.y_top + line.height * 0.5;
                    let s = xf.to_screen(Point::new(mid_x, mid_y));
                    pts_by_link[li] = Some(pos2(s.x as f32, s.y as f32));
                }
            }
        }
        let p0 = pts_by_link[0].expect("alpha link screen point");
        let p1 = pts_by_link[1].expect("beta link screen point");

        let mut hit0 = None;
        let mut hit1 = None;
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0))),
            ..Default::default()
        };
        ctx.run_ui(raw, |ui| {
            hit0 = link_at_screen_pos(&app, ui.painter(), p0, xf);
            hit1 = link_at_screen_pos(&app, ui.painter(), p1, xf);
        })
        .drop_without_applying_deltas();

        assert_eq!(hit0.as_deref(), Some("https://alpha.example"));
        assert_eq!(hit1.as_deref(), Some("https://beta.example"));
    }

    #[test]
    fn mixed_math_caches_galleys_and_holds_tex_cache_across_mid_zoom_frames() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        app.view.zoom = 1.0;
        app.session.zoom = 1.0;
        app.view.motion.camera_glide = None;
        app.view.motion.fit_glide_requested = false;
        app.session
            .execute(
                "text.insert",
                &serde_json::json!({
                    "text": "Curve $x^2 + y^2$ end",
                    "x": 120.0,
                    "y": 140.0,
                    "size": 16.0,
                }),
            )
            .expect("insert mixed text");

        run_editor_frame_with_hooks(&ctx, &mut app, 0.02, Vec::new())
            .drop_without_applying_deltas();
        assert_eq!(app.canvas_cache.texts.baked_zoom, 1.0);
        let first_galley_ptr = Arc::as_ptr(&app.canvas_cache.texts.items[0].mixed_galleys[0]);
        let cache_id = egui::Id::unique("papercraft_mixed_math_tex_cache");
        let count_before = ctx.data(|d| {
            d.get_temp::<MixedMathTexCache>(cache_id)
                .map_or(0, |c| c.map.len())
        });
        assert_eq!(count_before, 1);

        app.view.zoom = 1.15;
        app.session.zoom = 1.15;
        run_editor_frame_with_hooks(&ctx, &mut app, 0.036, Vec::new())
            .drop_without_applying_deltas();
        assert_eq!(app.canvas_cache.texts.baked_zoom, 1.0);
        assert!(app.canvas_cache.texts.pending_zoom_rebake);
        let second_galley_ptr = Arc::as_ptr(&app.canvas_cache.texts.items[0].mixed_galleys[0]);
        let count_after = ctx.data(|d| {
            d.get_temp::<MixedMathTexCache>(cache_id)
                .map_or(0, |c| c.map.len())
        });
        assert_eq!(
            first_galley_ptr, second_galley_ptr,
            "mixed text galleys must stay cached during zoom hysteresis window"
        );
        assert_eq!(
            count_after, 1,
            "MixedMathTexCache must not re-rasterize mid-zoom during hysteresis window"
        );

        run_editor_frame_with_hooks(&ctx, &mut app, 0.130, Vec::new())
            .drop_without_applying_deltas();
        assert_eq!(app.canvas_cache.texts.baked_zoom, 1.15);
        assert!(!app.canvas_cache.texts.pending_zoom_rebake);
    }

    #[test]
    fn one_shot_text_tool_renders_latex_and_mhchem_with_reveal_and_exits_to_select() {
        let ctx = egui::Context::default();
        let mut app = setup_editor_app(&ctx);
        app.session
            .execute("tool.select", &serde_json::json!({ "tool": "FountainPen" }))
            .unwrap();
        app.view.text_insert_mode = true;
        run_editor_frame_with_hooks(&ctx, &mut app, 0.016, Vec::new())
            .drop_without_applying_deltas();

        let xf = page_affine(&app);
        let place_pt = xf.to_screen(Point::new(140.0, 200.0));
        let place_pos = pos2(place_pt.x as f32, place_pt.y as f32);
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.032,
            vec![
                egui::Event::PointerMoved(place_pos),
                egui::Event::PointerButton {
                    pos: place_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerButton {
                    pos: place_pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        )
        .drop_without_applying_deltas();
        assert!(!app.view.text_insert_mode);
        assert!(app.view.text_editing);
        assert_eq!(app.session.active_tool, ToolKind::Select);

        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.048,
            vec![egui::Event::Text(
                r"Water: \ce{H2O} and $\frac{1}{2}$".to_string(),
            )],
        )
        .drop_without_applying_deltas();

        // Moving pointer outside the active text box returns cursor from Text I-beam to Default.
        let outside_pt = xf.to_screen(Point::new(140.0, 480.0));
        let outside_pos = pos2(outside_pt.x as f32, outside_pt.y as f32);
        let out_hover = run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.064,
            vec![egui::Event::PointerMoved(outside_pos)],
        );
        assert_ne!(
            out_hover.platform_output.cursor_icon,
            egui::CursorIcon::Text
        );
        out_hover.drop_without_applying_deltas();

        // Clicking outside closes editing, renders formulas with smooth reveal, and stays in Select.
        let mut out_close = run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.080,
            vec![
                egui::Event::PointerMoved(outside_pos),
                egui::Event::PointerButton {
                    pos: outside_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerButton {
                    pos: outside_pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        let close_shapes = std::mem::take(&mut out_close.shapes);
        out_close.drop_without_applying_deltas();
        let mut close_leaves = Vec::new();
        for cs in &close_shapes {
            collect_leaf_shapes(&cs.shape, &mut close_leaves);
        }
        assert!(!app.view.text_editing);
        assert!(!app.view.text_insert_mode);
        assert_eq!(app.session.active_tool, ToolKind::Select);
        assert_eq!(app.session.doc.texts.len(), 1);
        assert!(app.view.motion.math_render_reveal.is_some());
        assert!(
            close_leaves
                .iter()
                .any(|s| matches!(s, egui::Shape::Mesh(_))),
            "expected formula textures on close"
        );

        // Reveal finishes cleanly after > 420ms without creating any new text box on extra clicks.
        for t in [0.160_f64, 0.240, 0.320, 0.400, 0.480, 0.560] {
            run_editor_frame_with_hooks(&ctx, &mut app, t, Vec::new())
                .drop_without_applying_deltas();
        }
        assert!(app.view.motion.math_render_reveal.is_none());

        let extra_pt = xf.to_screen(Point::new(200.0, 560.0));
        let extra_pos = pos2(extra_pt.x as f32, extra_pt.y as f32);
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.580,
            vec![
                egui::Event::PointerMoved(extra_pos),
                egui::Event::PointerButton {
                    pos: extra_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerButton {
                    pos: extra_pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        )
        .drop_without_applying_deltas();
        assert_eq!(app.session.doc.texts.len(), 1);
        assert!(!app.view.text_editing);

        // Plain-text block exit via Escape returns to Select without triggering math_render_reveal.
        app.view.text_insert_mode = true;
        let plain_pt = xf.to_screen(Point::new(140.0, 340.0));
        let plain_pos = pos2(plain_pt.x as f32, plain_pt.y as f32);
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.600,
            vec![
                egui::Event::PointerMoved(plain_pos),
                egui::Event::PointerButton {
                    pos: plain_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerButton {
                    pos: plain_pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        )
        .drop_without_applying_deltas();
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.620,
            vec![egui::Event::Text("Just plain text".to_string())],
        )
        .drop_without_applying_deltas();
        run_editor_frame_with_hooks(
            &ctx,
            &mut app,
            0.640,
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        )
        .drop_without_applying_deltas();
        assert!(!app.view.text_editing);
        assert!(!app.view.text_insert_mode);
        assert_eq!(app.session.active_tool, ToolKind::Select);
        assert_eq!(app.session.doc.texts.len(), 2);
        assert!(app.view.motion.math_render_reveal.is_none());
    }
}

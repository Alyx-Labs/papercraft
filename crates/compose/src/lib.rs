//! L3 deterministic CPU page compositor (the rendering oracle).

#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

pub mod cover;
pub mod export;
pub mod fonts;
pub mod math;
pub mod math_layout;
pub mod pdf;
mod pdf_metadata;
mod pdf_passthrough;
pub mod svg;

pub use export::{
    PdfExportSession, PdfExportStep, export_notebook_pdf, export_notebook_pdf_pages,
    render_document_svg,
};
pub use fonts::{
    MAX_SYSTEM_FONT_BYTES, SystemFontFaceData, SystemFontFamilyInfo, SystemFontFamilyVariants,
    list_system_font_families, load_system_font_face, load_system_font_family_variants,
    rasterize_font_preview_alpha, system_font_exists, try_cached_system_font_families,
};
pub use math::{
    DEFAULT_MATH_FONT_SIZE_PT, DEFAULT_MATH_PADDING_PT, DetectedLatexFormula,
    INLINE_MATH_PADDING_PT, MathRenderBackend, MathRenderError, MathRenderRequest, RenderedMathSvg,
    detect_pasted_latex_formula, is_valid_math_segment, normalize_math_delimiters,
    preprocess_latex_formula, render_math_equation, render_math_equation_cached,
    strip_math_delimiters,
};
pub use math_layout::{
    MAX_MIXED_MATH_SEGMENTS, MixedLayoutLine, MixedLineItem, MixedMathBox, MixedMathSegment,
    MixedMathSegmentKind, MixedTextLayout, MixedTextRun, is_mhchem_formula, layout_mixed_text_item,
    matching_text_size_for_math_scale, scan_mixed_math_segments, text_has_mixed_math_delimiters,
};
pub use pdf::{
    PdfDocumentSummary, PdfError, PdfPageMetrics, PdfPageRenderer, RenderedPdfPage,
    clear_pdf_cache, inspect_pdf, pdf_pt_to_page_size, render_pdf_batch_exact_rgba,
    render_pdf_page_exact_rgba, render_pdf_page_png, render_pdf_page_rgba, with_pdf_renderer,
};
pub use svg::{
    SvgDocumentInfo, looks_like_svg_bytes, normalize_and_validate_svg,
    render_svg_to_rgba_premultiplied, render_svg_to_rgba_unmultiplied,
};

use papercraft_color::BlendMode;
use papercraft_doc::{
    Document, GeometricShape, MAX_TEXT_SIZE, MIN_TEXT_SIZE, PageImage, PaperTemplate, PenSettings,
    StrokeSample, TextItem,
};
use papercraft_geom::{IRect, Point};
use papercraft_paint::render_stroke_to_surface;
use papercraft_raster::Surface;
use std::sync::OnceLock;

pub const ROBOTO_REGULAR_TTF: &[u8] = include_bytes!("../assets/fonts/Roboto-Regular.ttf");
pub const ROBOTO_MEDIUM_TTF: &[u8] = include_bytes!("../assets/fonts/Roboto-Medium.ttf");
pub const ROBOTO_BOLD_TTF: &[u8] = include_bytes!("../assets/fonts/Roboto-Bold.ttf");
pub const ROBOTO_ITALIC_TTF: &[u8] = include_bytes!("../assets/fonts/Roboto-Italic.ttf");
pub const ROBOTO_BOLD_ITALIC_TTF: &[u8] = include_bytes!("../assets/fonts/Roboto-BoldItalic.ttf");

static TEXT_FONT: OnceLock<Option<fontdue::Font>> = OnceLock::new();
static TEXT_FONT_BOLD: OnceLock<Option<fontdue::Font>> = OnceLock::new();
static TEXT_FONT_ITALIC: OnceLock<Option<fontdue::Font>> = OnceLock::new();
static TEXT_FONT_BOLD_ITALIC: OnceLock<Option<fontdue::Font>> = OnceLock::new();

pub(crate) fn text_font() -> Option<&'static fontdue::Font> {
    TEXT_FONT
        .get_or_init(|| {
            fontdue::Font::from_bytes(ROBOTO_REGULAR_TTF, fontdue::FontSettings::default()).ok()
        })
        .as_ref()
}

pub(crate) fn text_font_variant(bold: bool, italic: bool) -> Option<&'static fontdue::Font> {
    match (bold, italic) {
        (false, false) => text_font(),
        (true, false) => TEXT_FONT_BOLD
            .get_or_init(|| {
                fontdue::Font::from_bytes(ROBOTO_BOLD_TTF, fontdue::FontSettings::default()).ok()
            })
            .as_ref()
            .or_else(text_font),
        (false, true) => TEXT_FONT_ITALIC
            .get_or_init(|| {
                fontdue::Font::from_bytes(ROBOTO_ITALIC_TTF, fontdue::FontSettings::default()).ok()
            })
            .as_ref()
            .or_else(text_font),
        (true, true) => TEXT_FONT_BOLD_ITALIC
            .get_or_init(|| {
                fontdue::Font::from_bytes(ROBOTO_BOLD_ITALIC_TTF, fontdue::FontSettings::default())
                    .ok()
            })
            .as_ref()
            .or_else(text_font),
    }
}

struct TextGlyphContext {
    origin_x: f64,
    origin_y: f64,
    sin: f64,
    cos: f64,
    color: papercraft_color::Color,
}

fn blend_rasterized_glyph(
    surface: &mut Surface,
    metrics: &fontdue::Metrics,
    bitmap: &[u8],
    left: f64,
    top: f64,
    ctx: &TextGlyphContext,
) {
    for row in 0..metrics.height {
        for col in 0..metrics.width {
            let idx = row.saturating_mul(metrics.width).saturating_add(col);
            let Some(&coverage) = bitmap.get(idx) else {
                continue;
            };
            let alpha = ctx.color.a * f32::from(coverage) / 255.0;
            if alpha <= 0.0 {
                continue;
            }
            let dx = left + col as f64 - ctx.origin_x;
            let dy = top + row as f64 - ctx.origin_y;
            let x = (ctx.origin_x + dx * ctx.cos - dy * ctx.sin).round() as i32;
            let y = (ctx.origin_y + dx * ctx.sin + dy * ctx.cos).round() as i32;
            surface.blend_pixel(
                x,
                y,
                [ctx.color.r, ctx.color.g, ctx.color.b, alpha],
                BlendMode::Normal,
            );
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct RunGlyphFont<'a> {
    pub primary: &'a fontdue::Font,
    pub fallback: &'a fontdue::Font,
    pub is_system: bool,
}

impl<'a> RunGlyphFont<'a> {
    pub(crate) fn new(
        primary: &'a fontdue::Font,
        fallback: &'a fontdue::Font,
        is_system: bool,
    ) -> Self {
        Self {
            primary,
            fallback,
            is_system,
        }
    }

    pub(crate) fn resolve_char(self, ch: char) -> (&'a fontdue::Font, bool) {
        if self.is_system && !self.primary.has_glyph(ch) {
            (self.fallback, true)
        } else {
            (self.primary, false)
        }
    }
}

pub(crate) fn char_advance_width(
    glyph_font: RunGlyphFont<'_>,
    ch: char,
    item: &TextItem,
    font_kind: papercraft_doc::TextFont,
    size: f32,
) -> f32 {
    let (font, used_fallback) = glyph_font.resolve_char(ch);
    let base = if (!glyph_font.is_system || used_fallback)
        && font_kind == papercraft_doc::TextFont::Monospace
    {
        size * 0.62
    } else {
        font.metrics(ch, size).advance_width
    };
    base + item.letter_spacing
}

fn rotate_about_text_origin(
    x: f64,
    y: f64,
    origin_x: f64,
    origin_y: f64,
    sin: f64,
    cos: f64,
) -> Point {
    let dx = x - origin_x;
    let dy = y - origin_y;
    Point::new(
        origin_x + dx * cos - dy * sin,
        origin_y + dx * sin + dy * cos,
    )
}

#[allow(clippy::too_many_arguments)]
fn fill_local_rect_rotated(
    surface: &mut Surface,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    color: papercraft_color::Color,
    origin_x: f64,
    origin_y: f64,
    sin: f64,
    cos: f64,
) {
    if w <= 0.0 || h <= 0.0 || color.a <= 0.0 {
        return;
    }
    let poly = [
        rotate_about_text_origin(x, y, origin_x, origin_y, sin, cos),
        rotate_about_text_origin(x + w, y, origin_x, origin_y, sin, cos),
        rotate_about_text_origin(x + w, y + h, origin_x, origin_y, sin, cos),
        rotate_about_text_origin(x, y + h, origin_x, origin_y, sin, cos),
    ];
    fill_polygon_scanline(surface, &poly, color);
}

fn fill_polygon_scanline(surface: &mut Surface, poly: &[Point], color: papercraft_color::Color) {
    if poly.len() < 3 || color.a <= 0.0 {
        return;
    }
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for p in poly {
        if !p.x.is_finite() || !p.y.is_finite() {
            return;
        }
        min_x = min_x.min(p.x);
        min_y = min_y.min(p.y);
        max_x = max_x.max(p.x);
        max_y = max_y.max(p.y);
    }
    let ix0 = (min_x.floor() as i32).max(0);
    let iy0 = (min_y.floor() as i32).max(0);
    let ix1 = (max_x.ceil() as i32).min(surface.width() as i32 - 1);
    let iy1 = (max_y.ceil() as i32).min(surface.height() as i32 - 1);
    if ix0 > ix1 || iy0 > iy1 {
        return;
    }
    let rgba = [color.r, color.g, color.b, color.a.clamp(0.0, 1.0)];
    let mut nodes: Vec<f64> = Vec::with_capacity(poly.len());
    for py in iy0..=iy1 {
        let sy = f64::from(py) + 0.5;
        nodes.clear();
        let n = poly.len();
        for i in 0..n {
            let a = poly[i];
            let b = poly[(i + 1) % n];
            if (a.y <= sy && b.y > sy) || (b.y <= sy && a.y > sy) {
                let x = a.x + (sy - a.y) * (b.x - a.x) / (b.y - a.y);
                nodes.push(x);
            }
        }
        nodes.sort_by(f64::total_cmp);
        for &[x0, x1] in nodes.as_chunks::<2>().0 {
            let sx0 = (x0.ceil() as i32).max(ix0);
            let sx1 = (x1.floor() as i32).min(ix1);
            for px in sx0..=sx1 {
                surface.blend_pixel(px, py, rgba, BlendMode::Normal);
            }
        }
    }
}

fn measure_run_width(
    item: &TextItem,
    glyph_font: RunGlyphFont<'_>,
    font_kind: papercraft_doc::TextFont,
    size: f32,
    text: &str,
) -> f64 {
    let mut w = 0.0_f64;
    for ch in text.chars() {
        let repeats = if ch == '\t' { 4 } else { 1 };
        let glyph_ch = if ch == '\t' { ' ' } else { ch };
        let adv = char_advance_width(glyph_font, glyph_ch, item, font_kind, size);
        w += f64::from(repeats) * f64::from(adv);
    }
    w
}

#[allow(clippy::too_many_arguments)]
fn draw_text_list_marker(
    surface: &mut Surface,
    kind: papercraft_doc::ListItemKind,
    item: &TextItem,
    line_top: f64,
    gutter_w: f64,
    size: f32,
    color: papercraft_color::Color,
    sin: f64,
    cos: f64,
) {
    match kind {
        papercraft_doc::ListItemKind::Bullet => {
            let cy = line_top + f64::from(size) * 0.56;
            let cx = item.x + gutter_w * 0.45;
            let r = f64::from((size * 0.14).clamp(1.8, 6.0));
            fill_local_rect_rotated(
                surface,
                cx - r,
                cy - r,
                r * 2.0,
                r * 2.0,
                color,
                item.x,
                item.y,
                sin,
                cos,
            );
        }
        papercraft_doc::ListItemKind::Checkbox { checked } => {
            let box_sz = f64::from((size * 0.68).clamp(8.0, 44.0));
            let bx = item.x + (gutter_w - box_sz) * 0.4;
            let by = line_top + f64::from(size) * 0.16;
            let corners = [
                rotate_about_text_origin(bx, by, item.x, item.y, sin, cos),
                rotate_about_text_origin(bx + box_sz, by, item.x, item.y, sin, cos),
                rotate_about_text_origin(bx + box_sz, by + box_sz, item.x, item.y, sin, cos),
                rotate_about_text_origin(bx, by + box_sz, item.x, item.y, sin, cos),
            ];
            if checked {
                fill_polygon_scanline(surface, &corners, color);
                let check_col = if papercraft_color::relative_luminance(color) > 0.45 {
                    papercraft_color::Color::from_rgba8(20, 24, 32, 255)
                } else {
                    papercraft_color::Color::WHITE
                };
                let p1 = rotate_about_text_origin(
                    bx + box_sz * 0.22,
                    by + box_sz * 0.54,
                    item.x,
                    item.y,
                    sin,
                    cos,
                );
                let p2 = rotate_about_text_origin(
                    bx + box_sz * 0.44,
                    by + box_sz * 0.76,
                    item.x,
                    item.y,
                    sin,
                    cos,
                );
                let p3 = rotate_about_text_origin(
                    bx + box_sz * 0.80,
                    by + box_sz * 0.28,
                    item.x,
                    item.y,
                    sin,
                    cos,
                );
                let sw = (box_sz * 0.14).max(1.2);
                surface.draw_line_aa(p1, p2, check_col, sw);
                surface.draw_line_aa(p2, p3, check_col, sw);
            } else {
                let sw = (box_sz * 0.11).max(1.1);
                for i in 0..4 {
                    surface.draw_line_aa(corners[i], corners[(i + 1) % 4], color, sw);
                }
            }
        }
    }
}

/// Measures the rendered page-space `(width, height)` of `item` for layout and centering.
#[must_use]
pub fn measure_text_item_size(doc_width: u32, item: &TextItem) -> (f64, f64) {
    let clean = item.sanitized();
    let size = clean.size.clamp(MIN_TEXT_SIZE, MAX_TEXT_SIZE);
    let min_h = f64::from((size * clean.line_spacing).max(size));
    if math_layout::text_has_mixed_math_delimiters(&clean.text)
        && let Some(mixed) = math_layout::layout_mixed_text_item(doc_width, &clean, |c| c)
    {
        return (
            mixed.content_width.max(8.0),
            mixed.total_height.max(f64::from(size)),
        );
    }
    let Some(base_font) = text_font() else {
        let chars = clean.text.chars().count().max(1) as f64;
        return ((chars * f64::from(size) * 0.52).max(8.0), min_h);
    };
    let max_width = clean.effective_max_width(doc_width);
    let lines = papercraft_doc::wrap_styled_text_lines_with_font(
        &clean,
        max_width,
        |ch, ch_font, ch_family, ch_size| {
            let sys_font = fonts::resolve_fontdue_font(ch_family, false, false);
            let rfont = sys_font.as_deref().unwrap_or(base_font);
            let glyph_font = RunGlyphFont::new(rfont, base_font, sys_font.is_some());
            let gch = if ch == '\t' { ' ' } else { ch };
            let mult = if ch == '\t' { 4.0 } else { 1.0 };
            char_advance_width(glyph_font, gch, &clean, ch_font, ch_size) * mult
        },
    );
    let gutter_w = f64::from((size * 1.15).max(14.0));
    let mut max_w = 0.0_f64;
    let mut total_h = 0.0_f64;
    for line in &lines {
        let line_max_size = line
            .runs
            .iter()
            .filter_map(|r| r.size)
            .fold(size, f32::max)
            .clamp(MIN_TEXT_SIZE, MAX_TEXT_SIZE);
        let line_h = f64::from((line_max_size * clean.line_spacing).max(1.0));
        let has_list_indent = line.list_kind.is_some() || line.is_continuation;
        let indent_w = if has_list_indent { gutter_w } else { 0.0 };
        let line_w: f64 = line
            .runs
            .iter()
            .map(|run| {
                let (run_font, run_family) =
                    fonts::resolve_run_font(&clean, run.font, run.font_family.as_deref());
                let sys_font = fonts::resolve_fontdue_font(run_family, run.bold, run.italic);
                let fallback_font = text_font_variant(run.bold, run.italic).unwrap_or(base_font);
                let rfont = sys_font.as_deref().unwrap_or(fallback_font);
                let glyph_font = RunGlyphFont::new(rfont, fallback_font, sys_font.is_some());
                let run_size = run.size.unwrap_or(size).clamp(MIN_TEXT_SIZE, MAX_TEXT_SIZE);
                measure_run_width(&clean, glyph_font, run_font, run_size, &run.text)
            })
            .sum();
        max_w = max_w.max(indent_w + line_w);
        total_h += line_h;
    }
    (max_w.max(8.0), total_h.max(min_h))
}

fn sticky_note_card_polygon_local(
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    radius: f64,
    fold: Option<f64>,
) -> Vec<(f64, f64)> {
    let r = radius.clamp(0.0, (w.min(h) * 0.45).max(0.0));
    let mut pts = Vec::with_capacity(24);
    let push_arc = |out: &mut Vec<(f64, f64)>, cx: f64, cy: f64, start: f64, end: f64| {
        const STEPS: usize = 4;
        for i in 0..=STEPS {
            let t = i as f64 / STEPS as f64;
            let a = start + (end - start) * t;
            out.push((cx + r * a.cos(), cy + r * a.sin()));
        }
    };
    let pi = std::f64::consts::PI;
    let half_pi = std::f64::consts::FRAC_PI_2;
    // Top-left corner
    push_arc(&mut pts, x + r, y + r, pi, 1.5 * pi);
    // Top-right corner
    push_arc(&mut pts, x + w - r, y + r, 1.5 * pi, 2.0 * pi);
    // Bottom-right corner (folded or rounded)
    if let Some(f) = fold.filter(|&f| f > 0.5) {
        let clamped_f = f.min(w * 0.45).min(h * 0.45);
        pts.push((x + w, y + h - clamped_f));
        pts.push((x + w - clamped_f, y + h));
    } else {
        push_arc(&mut pts, x + w - r, y + h - r, 0.0, half_pi);
    }
    // Bottom-left corner
    push_arc(&mut pts, x + r, y + h - r, half_pi, pi);
    pts
}

#[allow(clippy::too_many_arguments)]
fn draw_sticky_note_card(
    surface: &mut Surface,
    origin_x: f64,
    origin_y: f64,
    card_w: f64,
    card_h: f64,
    style: &papercraft_doc::StickyNoteStyle,
    sin: f64,
    cos: f64,
) {
    let clean = style.sanitized();
    let fold = clean.folded_corner.then(|| {
        f64::from(papercraft_doc::StickyNoteStyle::corner_fold_size(
            card_w as f32,
            card_h as f32,
        ))
    });
    let r = f64::from(papercraft_doc::STICKY_NOTE_CORNER_RADIUS);
    let to_world =
        |lx: f64, ly: f64| rotate_about_text_origin(lx, ly, origin_x, origin_y, sin, cos);

    // Subtle soft drop shadow offset slightly downward-right.
    let shadow_color = papercraft_color::Color::new(0.0, 0.0, 0.0, 0.12 * clean.color.a);
    let shadow_local =
        sticky_note_card_polygon_local(origin_x + 1.5, origin_y + 2.5, card_w, card_h, r, fold);
    let shadow_poly: Vec<Point> = shadow_local
        .into_iter()
        .map(|(lx, ly)| to_world(lx, ly))
        .collect();
    fill_polygon_scanline(surface, &shadow_poly, shadow_color);

    // Card fill.
    let card_local = sticky_note_card_polygon_local(origin_x, origin_y, card_w, card_h, r, fold);
    let card_poly: Vec<Point> = card_local
        .into_iter()
        .map(|(lx, ly)| to_world(lx, ly))
        .collect();
    fill_polygon_scanline(surface, &card_poly, clean.color);

    // Subtle border stroke.
    let border = clean.border_color();
    if card_poly.len() >= 2 {
        for i in 0..card_poly.len() {
            let a = card_poly[i];
            let b = card_poly[(i + 1) % card_poly.len()];
            surface.draw_line_aa(a, b, border, 1.0);
        }
    }

    // Classic bottom-right folded flap.
    if let Some(f) = fold.filter(|&f| f > 0.5) {
        let f = f.min(card_w * 0.45).min(card_h * 0.45);
        let rx = origin_x + card_w;
        let by = origin_y + card_h;
        let p_top = to_world(rx, by - f);
        let p_left = to_world(rx - f, by);
        let p_corner = to_world(rx - f, by - f);
        fill_polygon_scanline(surface, &[p_top, p_corner, p_left], clean.fold_flap_color());
        surface.draw_line_aa(p_corner, p_top, border, 0.9);
        surface.draw_line_aa(p_corner, p_left, border, 0.9);
        surface.draw_line_aa(p_top, p_left, border, 0.9);
    }
}

fn draw_text_item(surface: &mut Surface, doc_width: u32, item: &TextItem) {
    let Some(base_font) = text_font() else {
        return;
    };
    let item = item.sanitized();
    let color = item.color.sanitized();
    let size = item.size.clamp(MIN_TEXT_SIZE, MAX_TEXT_SIZE);
    let angle = item.angle_degrees.to_radians();
    let (sin, cos) = angle.sin_cos();
    let sticky_style = item.sticky_note.clone();
    let max_width = item.effective_max_width(doc_width);
    if let Some(mixed) = math_layout::layout_mixed_text_item(doc_width, &item, |c| c) {
        let mut draw_item = item.clone();
        if let Some(ref sticky) = sticky_style {
            let (card_w, card_h, pad) =
                item.sticky_note_box_metrics(doc_width, mixed.total_height as f32);
            draw_sticky_note_card(
                surface,
                item.x,
                item.y,
                f64::from(card_w),
                f64::from(card_h),
                sticky,
                sin,
                cos,
            );
            let shifted = rotate_about_text_origin(
                item.x + f64::from(pad),
                item.y + f64::from(pad),
                item.x,
                item.y,
                sin,
                cos,
            );
            draw_item.x = shifted.x;
            draw_item.y = shifted.y;
        }
        draw_mixed_text_item(surface, &draw_item, &mixed, base_font, color, sin, cos);
        return;
    }
    let lines = papercraft_doc::wrap_styled_text_lines_with_font(
        &item,
        max_width,
        |ch, ch_font, ch_family, ch_size| {
            let sys_font = fonts::resolve_fontdue_font(ch_family, false, false);
            let rfont = sys_font.as_deref().unwrap_or(base_font);
            let glyph_font = RunGlyphFont::new(rfont, base_font, sys_font.is_some());
            if ch == '\t' {
                char_advance_width(glyph_font, ' ', &item, ch_font, ch_size) * 4.0
            } else {
                char_advance_width(glyph_font, ch, &item, ch_font, ch_size)
            }
        },
    );
    let mut text_origin_x = item.x;
    let mut text_origin_y = item.y;
    if let Some(ref sticky) = sticky_style {
        let total_content_h: f32 = lines
            .iter()
            .map(|line| {
                let line_max_size = line
                    .runs
                    .iter()
                    .filter_map(|r| r.size)
                    .fold(size, f32::max)
                    .clamp(MIN_TEXT_SIZE, MAX_TEXT_SIZE);
                (line_max_size * item.line_spacing).max(1.0)
            })
            .sum();
        let (card_w, card_h, pad) = item.sticky_note_box_metrics(doc_width, total_content_h);
        draw_sticky_note_card(
            surface,
            item.x,
            item.y,
            f64::from(card_w),
            f64::from(card_h),
            sticky,
            sin,
            cos,
        );
        if item.text.trim().is_empty() {
            return;
        }
        text_origin_x += f64::from(pad);
        text_origin_y += f64::from(pad);
    }
    let glyph_ctx = TextGlyphContext {
        origin_x: item.x,
        origin_y: item.y,
        sin,
        cos,
        color,
    };
    let gutter_w = f64::from((size * 1.15).max(14.0));
    let mut cur_top = text_origin_y;

    for line in &lines {
        let line_max_size = line
            .runs
            .iter()
            .filter_map(|r| r.size)
            .fold(size, f32::max)
            .clamp(MIN_TEXT_SIZE, MAX_TEXT_SIZE);
        let ascent = base_font
            .horizontal_line_metrics(line_max_size)
            .map_or(line_max_size, |metrics| metrics.ascent);
        let line_height = (line_max_size * item.line_spacing).max(1.0);
        let line_top = cur_top;
        let baseline = line_top + f64::from(ascent);
        cur_top += f64::from(line_height);
        let has_list_indent = line.list_kind.is_some() || line.is_continuation;
        let indent_w = if has_list_indent { gutter_w } else { 0.0 };
        let avail_w = (f64::from(max_width) - indent_w).max(24.0);

        let line_w: f64 = line
            .runs
            .iter()
            .map(|run| {
                let (run_font, run_family) =
                    fonts::resolve_run_font(&item, run.font, run.font_family.as_deref());
                let sys_font = fonts::resolve_fontdue_font(run_family, run.bold, run.italic);
                let fallback_font = text_font_variant(run.bold, run.italic).unwrap_or(base_font);
                let rfont = sys_font.as_deref().unwrap_or(fallback_font);
                let glyph_font = RunGlyphFont::new(rfont, fallback_font, sys_font.is_some());
                let run_size = run.size.unwrap_or(size).clamp(MIN_TEXT_SIZE, MAX_TEXT_SIZE);
                measure_run_width(&item, glyph_font, run_font, run_size, &run.text)
            })
            .sum();
        let align_offset = match item.alignment {
            papercraft_doc::TextAlignment::Left => 0.0,
            papercraft_doc::TextAlignment::Center => ((avail_w - line_w) * 0.5).max(0.0),
            papercraft_doc::TextAlignment::Right => (avail_w - line_w).max(0.0),
        };
        let content_start_x = text_origin_x + indent_w + align_offset;

        if let Some(kind) = line.list_kind {
            let mut list_item = item.clone();
            list_item.x = text_origin_x;
            list_item.y = text_origin_y;
            draw_text_list_marker(
                surface, kind, &list_item, line_top, gutter_w, size, color, sin, cos,
            );
        }

        let mut pen_x = content_start_x;
        for run in &line.runs {
            let (run_font, run_family) =
                fonts::resolve_run_font(&item, run.font, run.font_family.as_deref());
            let sys_font = fonts::resolve_fontdue_font(run_family, run.bold, run.italic);
            let fallback_font = text_font_variant(run.bold, run.italic).unwrap_or(base_font);
            let rfont = sys_font.as_deref().unwrap_or(fallback_font);
            let run_glyph_font = RunGlyphFont::new(rfont, fallback_font, sys_font.is_some());
            let run_size = run.size.unwrap_or(size).clamp(MIN_TEXT_SIZE, MAX_TEXT_SIZE);
            let run_color = run.color.map_or(color, |c| c.sanitized());
            let run_ctx = TextGlyphContext {
                color: run_color,
                ..glyph_ctx
            };
            let run_start_x = pen_x;
            let run_w = measure_run_width(&item, run_glyph_font, run_font, run_size, &run.text);
            if let Some(hl) = run.highlight {
                fill_local_rect_rotated(
                    surface,
                    run_start_x - 1.0,
                    baseline - f64::from(run_size) * 0.85,
                    run_w + 2.0,
                    f64::from(run_size) * 1.05,
                    hl,
                    item.x,
                    item.y,
                    sin,
                    cos,
                );
            }
            for ch in run.text.chars() {
                let repeats = if ch == '\t' { 4 } else { 1 };
                let glyph_ch = if ch == '\t' { ' ' } else { ch };
                let (char_font, used_fallback) = run_glyph_font.resolve_char(glyph_ch);
                for _ in 0..repeats {
                    let (metrics, bitmap) = char_font.rasterize(glyph_ch, run_size);
                    let advance = if (!run_glyph_font.is_system || used_fallback)
                        && run_font == papercraft_doc::TextFont::Monospace
                    {
                        run_size * 0.62
                    } else {
                        metrics.advance_width
                    };
                    let left = pen_x
                        + f64::from((advance - metrics.advance_width) * 0.5)
                        + f64::from(metrics.xmin);
                    let top = baseline - f64::from(metrics.ymin) - metrics.height as f64;
                    blend_rasterized_glyph(surface, &metrics, &bitmap, left, top, &run_ctx);
                    pen_x += f64::from(advance + item.letter_spacing);
                }
            }
            if run.underline && run_w > 0.0 {
                let uy = baseline + f64::from((run_size * 0.14).max(1.5));
                let p0 = rotate_about_text_origin(run_start_x, uy, item.x, item.y, sin, cos);
                let p1 =
                    rotate_about_text_origin(run_start_x + run_w, uy, item.x, item.y, sin, cos);
                surface.draw_line_aa(p0, p1, run_color, f64::from((run_size * 0.075).max(1.0)));
            }
        }
    }
}

fn draw_mixed_text_item(
    surface: &mut Surface,
    item: &TextItem,
    mixed: &math_layout::MixedTextLayout,
    base_font: &fontdue::Font,
    color: papercraft_color::Color,
    sin: f64,
    cos: f64,
) {
    for line in &mixed.lines {
        if let Some(kind) = line.list_kind {
            draw_text_list_marker(
                surface,
                kind,
                item,
                item.y + line.y_top,
                line.indent_x,
                line.base_size,
                color,
                sin,
                cos,
            );
        }
        let baseline = item.y + line.baseline_y;
        for elem in &line.items {
            match elem {
                math_layout::MixedLineItem::Text(run) => {
                    draw_mixed_text_run(surface, item, run, base_font, baseline, sin, cos);
                }
                math_layout::MixedLineItem::Math(mb) => {
                    draw_mixed_math_box(surface, item, mb, baseline, sin, cos);
                }
            }
        }
    }
}

fn draw_mixed_text_run(
    surface: &mut Surface,
    item: &TextItem,
    run: &math_layout::MixedTextRun,
    base_font: &fontdue::Font,
    baseline: f64,
    sin: f64,
    cos: f64,
) {
    let sys_font = fonts::resolve_fontdue_font(run.font_family.as_deref(), run.bold, run.italic);
    let fallback_font = text_font_variant(run.bold, run.italic).unwrap_or(base_font);
    let rfont = sys_font.as_deref().unwrap_or(fallback_font);
    let run_glyph_font = RunGlyphFont::new(rfont, fallback_font, sys_font.is_some());
    let run_color = run.color.sanitized();
    let run_ctx = TextGlyphContext {
        origin_x: item.x,
        origin_y: item.y,
        sin,
        cos,
        color: run_color,
    };
    let run_start_x = item.x + run.x;
    let run_size = run.size.clamp(MIN_TEXT_SIZE, MAX_TEXT_SIZE);
    if let Some(hl) = run.highlight {
        fill_local_rect_rotated(
            surface,
            run_start_x - 1.0,
            baseline - f64::from(run_size) * 0.85,
            run.width + 2.0,
            f64::from(run_size) * 1.05,
            hl,
            item.x,
            item.y,
            sin,
            cos,
        );
    }
    let mut pen_x = run_start_x;
    for ch in run.text.chars() {
        let repeats = if ch == '\t' { 4 } else { 1 };
        let glyph_ch = if ch == '\t' { ' ' } else { ch };
        let (char_font, used_fallback) = run_glyph_font.resolve_char(glyph_ch);
        for _ in 0..repeats {
            let (metrics, bitmap) = char_font.rasterize(glyph_ch, run_size);
            let advance = if (!run_glyph_font.is_system || used_fallback)
                && run.font == papercraft_doc::TextFont::Monospace
            {
                run_size * 0.62
            } else {
                metrics.advance_width
            };
            let left = pen_x
                + f64::from((advance - metrics.advance_width) * 0.5)
                + f64::from(metrics.xmin);
            let top = baseline - f64::from(metrics.ymin) - metrics.height as f64;
            blend_rasterized_glyph(surface, &metrics, &bitmap, left, top, &run_ctx);
            pen_x += f64::from(advance + item.letter_spacing);
        }
    }
    if run.underline && run.width > 0.0 {
        let uy = baseline + f64::from((run_size * 0.14).max(1.5));
        let p0 = rotate_about_text_origin(run_start_x, uy, item.x, item.y, sin, cos);
        let p1 = rotate_about_text_origin(run_start_x + run.width, uy, item.x, item.y, sin, cos);
        surface.draw_line_aa(p0, p1, run_color, f64::from((run_size * 0.075).max(1.0)));
    }
}

fn draw_mixed_math_box(
    surface: &mut Surface,
    item: &TextItem,
    mb: &math_layout::MixedMathBox,
    baseline: f64,
    sin: f64,
    cos: f64,
) {
    let lx = item.x + mb.x;
    let ly = item.y + mb.y;
    let run_size = mb.text_size.clamp(MIN_TEXT_SIZE, MAX_TEXT_SIZE);
    if !mb.display_mode
        && let Some(hl) = mb.highlight
        && hl.a > 0.0
        && mb.width > 0.0
    {
        fill_local_rect_rotated(
            surface,
            lx,
            baseline - f64::from(run_size) * 0.85,
            mb.width,
            f64::from(run_size) * 1.05,
            hl,
            item.x,
            item.y,
            sin,
            cos,
        );
    }
    let corners = [
        rotate_about_text_origin(lx, ly, item.x, item.y, sin, cos),
        rotate_about_text_origin(lx + mb.width, ly, item.x, item.y, sin, cos),
        rotate_about_text_origin(lx + mb.width, ly + mb.height, item.x, item.y, sin, cos),
        rotate_about_text_origin(lx, ly + mb.height, item.x, item.y, sin, cos),
    ];
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for pt in corners {
        min_x = min_x.min(pt.x);
        min_y = min_y.min(pt.y);
        max_x = max_x.max(pt.x);
        max_y = max_y.max(pt.y);
    }
    let ix0 = (min_x.floor() as i32 - 1).max(0);
    let iy0 = (min_y.floor() as i32 - 1).max(0);
    let ix1 = (max_x.ceil() as i32 + 1).min(surface.width() as i32 - 1);
    let iy1 = (max_y.ceil() as i32 + 1).min(surface.height() as i32 - 1);
    if ix0 <= ix1 && iy0 <= iy1 {
        let out_w = (ix1 - ix0 + 1) as u32;
        let out_h = (iy1 - iy0 + 1) as u32;
        let center = rotate_about_text_origin(
            lx + mb.width * 0.5,
            ly + mb.height * 0.5,
            item.x,
            item.y,
            sin,
            cos,
        );
        let page_box = [
            center.x - mb.width * 0.5,
            center.y - mb.height * 0.5,
            mb.width,
            mb.height,
        ];
        if let Some(rgba) = crate::svg::render_svg_transformed_unmultiplied(
            &mb.svg.svg_bytes,
            page_box,
            item.angle_degrees,
            [ix0, iy0],
            out_w,
            out_h,
        ) {
            let w_usize = out_w as usize;
            for (idx, px) in rgba.as_chunks::<4>().0.iter().enumerate() {
                if px[3] == 0 {
                    continue;
                }
                let col = (idx % w_usize) as i32;
                let row = (idx / w_usize) as i32;
                surface.blend_pixel(
                    ix0 + col,
                    iy0 + row,
                    [
                        f32::from(px[0]) / 255.0,
                        f32::from(px[1]) / 255.0,
                        f32::from(px[2]) / 255.0,
                        f32::from(px[3]) / 255.0,
                    ],
                    BlendMode::Normal,
                );
            }
        }
    }
    if !mb.display_mode && (mb.underline || mb.is_link) && mb.width > 0.0 {
        let uy = baseline + f64::from((run_size * 0.14).max(1.5));
        let p0 = rotate_about_text_origin(lx, uy, item.x, item.y, sin, cos);
        let p1 = rotate_about_text_origin(lx + mb.width, uy, item.x, item.y, sin, cos);
        surface.draw_line_aa(
            p0,
            p1,
            mb.color.sanitized(),
            f64::from((run_size * 0.075).max(1.0)),
        );
    }
}

fn draw_shape_raw(
    surface: &mut Surface,
    segments: &[(Vec<Point>, bool)],
    closed_fill_pts: Option<&[Point]>,
    fill_color: Option<papercraft_color::Color>,
    stroke_color: papercraft_color::Color,
    width: f32,
    line_style: papercraft_doc::ShapeLineStyle,
) {
    if let (Some(fill_pts), Some(fill)) = (closed_fill_pts, fill_color)
        && fill.a > 0.0
    {
        fill_polygon_scanline(surface, fill_pts, fill);
    }

    if stroke_color.a > 0.0 {
        let dash = line_style.dash_pattern(width);
        for (points, closed) in segments {
            if points.len() < 2 {
                continue;
            }
            if let Some((dash_len, gap_len)) = dash {
                draw_dashed_polyline(
                    surface,
                    points,
                    *closed,
                    stroke_color,
                    f64::from(width),
                    f64::from(dash_len),
                    f64::from(gap_len),
                );
            } else {
                for pair in points.windows(2) {
                    surface.draw_line_aa(pair[0], pair[1], stroke_color, f64::from(width));
                }
                if *closed && let (Some(first), Some(last)) = (points.first(), points.last()) {
                    surface.draw_line_aa(*last, *first, stroke_color, f64::from(width));
                }
            }
        }
    }
}

fn shift_shape_segments(
    segments: &[(Vec<Point>, bool)],
    ox: f64,
    oy: f64,
) -> Vec<(Vec<Point>, bool)> {
    segments
        .iter()
        .map(|(pts, closed)| {
            (
                pts.iter().map(|p| Point::new(p.x - ox, p.y - oy)).collect(),
                *closed,
            )
        })
        .collect()
}

fn blend_scratch_multiply(
    surface: &mut Surface,
    scratch: &Surface,
    x0: i32,
    y0: i32,
    color: papercraft_color::Color,
) {
    let w = scratch.width() as i32;
    let h = scratch.height() as i32;
    for ly in 0..h {
        for lx in 0..w {
            let cov = scratch.pixel(lx, ly)[3];
            if cov > 0.0 {
                let src = [color.r, color.g, color.b, (color.a * cov).clamp(0.0, 1.0)];
                surface.blend_pixel(x0 + lx, y0 + ly, src, BlendMode::Multiply);
            }
        }
    }
}

fn draw_highlighter_shape(surface: &mut Surface, shape: &GeometricShape) {
    let segments = shape.path_segments();
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for (points, _) in &segments {
        for p in points {
            if p.is_finite() {
                min_x = min_x.min(p.x);
                min_y = min_y.min(p.y);
                max_x = max_x.max(p.x);
                max_y = max_y.max(p.y);
            }
        }
    }
    if !(min_x.is_finite() && min_y.is_finite() && max_x.is_finite() && max_y.is_finite()) {
        return;
    }
    let pad = f64::from(shape.width) * 0.5 + 3.0;
    let x0 = (min_x - pad).floor().max(0.0) as i32;
    let y0 = (min_y - pad).floor().max(0.0) as i32;
    let x1 = ((max_x + pad).ceil() as i32).min(surface.width() as i32);
    let y1 = ((max_y + pad).ceil() as i32).min(surface.height() as i32);
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let bw = (x1 - x0) as u32;
    let bh = (y1 - y0) as u32;
    if (bw as usize).saturating_mul(bh as usize) > 16_000_000 {
        return;
    }

    let ox = f64::from(x0);
    let oy = f64::from(y0);
    let local_segments = shift_shape_segments(&segments, ox, oy);
    if shape.is_closed()
        && let Some(fill) = shape.fill_color
        && fill.a > 0.0
        && let Some((fill_pts, true)) = local_segments.first()
    {
        let mut fill_scratch = Surface::new(bw, bh, papercraft_color::Color::TRANSPARENT);
        fill_polygon_scanline(&mut fill_scratch, fill_pts, fill.with_alpha(1.0));
        blend_scratch_multiply(surface, &fill_scratch, x0, y0, fill);
    }

    if shape.color.a > 0.0 {
        let mut stroke_scratch = Surface::new(bw, bh, papercraft_color::Color::TRANSPARENT);
        draw_shape_raw(
            &mut stroke_scratch,
            &local_segments,
            None,
            None,
            shape.color.with_alpha(1.0),
            shape.width,
            shape.line_style,
        );
        blend_scratch_multiply(surface, &stroke_scratch, x0, y0, shape.color);
    }
}

fn draw_shape(surface: &mut Surface, item: &GeometricShape) {
    let shape = item.sanitized();
    if shape.is_highlighter {
        draw_highlighter_shape(surface, &shape);
        return;
    }
    let segments = shape.path_segments();
    let closed_fill_pts = if shape.is_closed()
        && let Some((fill_pts, true)) = segments.first()
    {
        Some(fill_pts.as_slice())
    } else {
        None
    };
    draw_shape_raw(
        surface,
        &segments,
        closed_fill_pts,
        shape.fill_color,
        shape.color,
        shape.width,
        shape.line_style,
    );
}

fn draw_dashed_polyline(
    surface: &mut Surface,
    points: &[Point],
    closed: bool,
    color: papercraft_color::Color,
    width: f64,
    dash_len: f64,
    gap_len: f64,
) {
    let period = (dash_len + gap_len).max(1.0);
    let seg_count = if closed {
        points.len()
    } else {
        points.len().saturating_sub(1)
    };
    let mut dist_in_cycle = 0.0_f64;
    for i in 0..seg_count {
        let a = points[i];
        let b = points[(i + 1) % points.len()];
        let len = a.distance(b);
        if len <= 1e-6 {
            continue;
        }
        let ux = (b.x - a.x) / len;
        let uy = (b.y - a.y) / len;
        let mut cursor = 0.0_f64;
        while cursor < len - 1e-6 {
            let phase = dist_in_cycle % period;
            if phase < dash_len {
                let take = (dash_len - phase).min(len - cursor);
                let p0 = Point::new(a.x + ux * cursor, a.y + uy * cursor);
                let p1 = Point::new(a.x + ux * (cursor + take), a.y + uy * (cursor + take));
                surface.draw_line_aa(p0, p1, color, width);
                cursor += take;
                dist_in_cycle += take;
            } else {
                let skip = (period - phase).min(len - cursor);
                cursor += skip;
                dist_in_cycle += skip;
            }
        }
    }
}

fn draw_horizontal_rules(
    surface: &mut Surface,
    doc: &Document,
    spacing: i32,
    start_x: f64,
    start_y: i32,
    end_y: i32,
) {
    let line_c = doc.paper_color.line_color();
    let end_x = f64::from(doc.width).max(start_x);
    let mut y = start_y;
    while y <= end_y {
        let fy = f64::from(y) + 0.5;
        surface.draw_line_aa(Point::new(start_x, fy), Point::new(end_x, fy), line_c, 1.0);
        y = y.saturating_add(spacing.max(8));
    }
}

fn draw_dot(surface: &mut Surface, cx: i32, cy: i32, color: papercraft_color::Color) {
    let c = color.sanitized();
    for dy in -1..=1 {
        for dx in -1..=1 {
            let dist = f64::hypot(f64::from(dx), f64::from(dy));
            let cov = (1.35 - dist).clamp(0.0, 1.0) as f32;
            if cov > 0.0 {
                surface.blend_pixel(
                    cx + dx,
                    cy + dy,
                    [c.r, c.g, c.b, c.a * cov],
                    BlendMode::Normal,
                );
            }
        }
    }
}

/// Renders the paper background and ruling lines for `doc` onto `surface`.
pub fn render_paper(surface: &mut Surface, doc: &Document) {
    let w = surface.width() as i32;
    let h = surface.height() as i32;
    surface.fill_rect(IRect::new(0, 0, w, h), doc.paper_color.background_color());

    let line_c = doc.paper_color.line_color();
    let margin_c = doc.paper_color.margin_color();

    match doc.paper_template {
        PaperTemplate::Blank => {}
        PaperTemplate::RuledNarrow => {
            draw_horizontal_rules(surface, doc, 24, 0.0, 96, h - 48);
            surface.draw_line_aa(
                Point::new(112.5, 0.0),
                Point::new(112.5, f64::from(h)),
                margin_c,
                1.2,
            );
        }
        PaperTemplate::RuledWide => {
            draw_horizontal_rules(surface, doc, 34, 0.0, 96, h - 48);
            surface.draw_line_aa(
                Point::new(112.5, 0.0),
                Point::new(112.5, f64::from(h)),
                margin_c,
                1.2,
            );
        }
        PaperTemplate::Grid => {
            let step = 24;
            draw_horizontal_rules(surface, doc, step, 0.0, step, h - step);
            let mut x = step;
            while x <= w - step {
                let fx = f64::from(x) + 0.5;
                surface.draw_line_aa(
                    Point::new(fx, 0.0),
                    Point::new(fx, f64::from(h)),
                    line_c,
                    1.0,
                );
                x += step;
            }
        }
        PaperTemplate::Dotted => {
            let step = 24;
            let mut y = step;
            while y <= h - step {
                let mut x = step;
                while x <= w - step {
                    draw_dot(surface, x, y, line_c);
                    x += step;
                }
                y += step;
            }
        }
        PaperTemplate::Cornell => {
            let header_y = 110.min(h / 4);
            let footer_y = (h - 200).max(header_y + 60);
            let cue_x = 280.min(w / 3);
            surface.draw_line_aa(
                Point::new(0.0, f64::from(header_y) + 0.5),
                Point::new(f64::from(w), f64::from(header_y) + 0.5),
                margin_c,
                1.4,
            );
            surface.draw_line_aa(
                Point::new(0.0, f64::from(footer_y) + 0.5),
                Point::new(f64::from(w), f64::from(footer_y) + 0.5),
                margin_c,
                1.4,
            );
            surface.draw_line_aa(
                Point::new(f64::from(cue_x) + 0.5, f64::from(header_y)),
                Point::new(f64::from(cue_x) + 0.5, f64::from(footer_y)),
                margin_c,
                1.4,
            );
            draw_horizontal_rules(
                surface,
                doc,
                28,
                f64::from(cue_x) + 12.0,
                header_y + 28,
                footer_y - 14,
            );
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
            render_structured_paper_geometry(surface, doc, line_c, margin_c);
        }
    }
}

fn render_structured_paper_geometry(
    surface: &mut Surface,
    doc: &Document,
    line_c: papercraft_color::Color,
    margin_c: papercraft_color::Color,
) {
    let geom = papercraft_doc::paper_template_geometry(doc.width, doc.height, doc.paper_template);
    for line in &geom.lines {
        let color = if line.accent { margin_c } else { line_c };
        surface.draw_line_aa(
            Point::new(f64::from(line.x1), f64::from(line.y1)),
            Point::new(f64::from(line.x2), f64::from(line.y2)),
            color,
            f64::from(line.stroke_width),
        );
    }
    for box_item in &geom.checkboxes {
        let x0 = f64::from(box_item.x);
        let y0 = f64::from(box_item.y);
        let x1 = x0 + f64::from(box_item.size);
        let y1 = y0 + f64::from(box_item.size);
        surface.draw_line_aa(Point::new(x0, y0), Point::new(x1, y0), margin_c, 1.25);
        surface.draw_line_aa(Point::new(x1, y0), Point::new(x1, y1), margin_c, 1.25);
        surface.draw_line_aa(Point::new(x1, y1), Point::new(x0, y1), margin_c, 1.25);
        surface.draw_line_aa(Point::new(x0, y1), Point::new(x0, y0), margin_c, 1.25);
    }
    for label in &geom.labels {
        let item = TextItem {
            text: label.text.to_string(),
            x: f64::from(label.x),
            y: f64::from(label.y),
            size: label.font_size,
            color: if label.accent { margin_c } else { line_c },
            ..TextItem::default()
        };
        draw_text_item(surface, doc.width, &item);
    }
}

fn draw_page_image_svg(surface: &mut Surface, clean: &PageImage) {
    let bounds = clean.bounds();
    let sw = surface.width() as i32;
    let sh = surface.height() as i32;
    let min_x = (bounds.x.floor() as i32).max(0);
    let max_x = (bounds.right().ceil() as i32).min(sw.saturating_sub(1));
    let min_y = (bounds.y.floor() as i32).max(0);
    let max_y = (bounds.bottom().ceil() as i32).min(sh.saturating_sub(1));
    if min_x > max_x || min_y > max_y {
        return;
    }
    let out_w = (max_x - min_x + 1) as u32;
    let out_h = (max_y - min_y + 1) as u32;
    let Some(rgba) = svg::render_svg_transformed_unmultiplied(
        &clean.svg_bytes,
        [clean.x, clean.y, clean.width, clean.height],
        clean.angle_degrees,
        [min_x, min_y],
        out_w,
        out_h,
    ) else {
        return;
    };
    let stride = out_w as usize;
    for ry in 0..out_h {
        let py = min_y + ry as i32;
        for rx in 0..out_w {
            let offset = (ry as usize * stride + rx as usize) * 4;
            let Some(p) = rgba.get(offset..offset + 4) else {
                continue;
            };
            if p[3] == 0 {
                continue;
            }
            surface.blend_pixel(
                min_x + rx as i32,
                py,
                [
                    f32::from(p[0]) / 255.0,
                    f32::from(p[1]) / 255.0,
                    f32::from(p[2]) / 255.0,
                    f32::from(p[3]) / 255.0,
                ],
                BlendMode::Normal,
            );
        }
    }
}

fn draw_page_image(surface: &mut Surface, item: &PageImage) {
    let clean = item.sanitized();
    if clean.is_svg() {
        draw_page_image_svg(surface, &clean);
        return;
    }
    if clean.png_bytes.is_empty() {
        return;
    }
    let Ok(decoded) = image::load_from_memory(&clean.png_bytes) else {
        return;
    };
    let rgba = decoded.to_rgba8();
    let img_w = rgba.width();
    let img_h = rgba.height();
    if img_w == 0 || img_h == 0 {
        return;
    }

    let bounds = clean.bounds();
    let sw = surface.width() as i32;
    let sh = surface.height() as i32;
    let min_x = (bounds.x.floor() as i32).max(0);
    let max_x = (bounds.right().ceil() as i32).min(sw.saturating_sub(1));
    let min_y = (bounds.y.floor() as i32).max(0);
    let max_y = (bounds.bottom().ceil() as i32).min(sh.saturating_sub(1));
    if min_x > max_x || min_y > max_y {
        return;
    }

    let center = clean.center();
    let (sin, cos) = clean.angle_degrees.to_radians().sin_cos();
    let inv_w = 1.0 / clean.width;
    let inv_h = 1.0 / clean.height;

    for py in min_y..=max_y {
        let dy = f64::from(py) + 0.5 - center.y;
        for px in min_x..=max_x {
            let dx = f64::from(px) + 0.5 - center.x;
            let lx = dx * cos + dy * sin;
            let ly = -dx * sin + dy * cos;
            let u = lx * inv_w + 0.5;
            let v = ly * inv_h + 0.5;
            if !(0.0..1.0).contains(&u) || !(0.0..1.0).contains(&v) {
                continue;
            }
            let sx = ((u * f64::from(img_w)).floor() as u32).min(img_w - 1);
            let sy = ((v * f64::from(img_h)).floor() as u32).min(img_h - 1);
            let p = rgba.get_pixel(sx, sy).0;
            if p[3] == 0 {
                continue;
            }
            surface.blend_pixel(
                px,
                py,
                [
                    f32::from(p[0]) / 255.0,
                    f32::from(p[1]) / 255.0,
                    f32::from(p[2]) / 255.0,
                    f32::from(p[3]) / 255.0,
                ],
                BlendMode::Normal,
            );
        }
    }
}

fn blit_opaque_rgba(surface: &mut Surface, rgba: &[u8], w: u32, h: u32) {
    let max_x = surface.width().min(w);
    let max_y = surface.height().min(h);
    let row_stride = w as usize;
    for y in 0..max_y {
        let row_offset = (y as usize) * row_stride;
        for x in 0..max_x {
            let idx = (row_offset + x as usize) * 4;
            if let Some(px) = rgba.get(idx..idx + 4) {
                surface.set_pixel_u8(x as i32, y as i32, [px[0], px[1], px[2], px[3]]);
            }
        }
    }
}

fn rotate_rgba_quarter_turns(rgba: &[u8], w: u32, h: u32, turns: u8) -> (Vec<u8>, u32, u32) {
    let t = turns % 4;
    if t == 0 || w == 0 || h == 0 {
        return (rgba.to_vec(), w, h);
    }
    let (out_w, out_h) = if t.is_multiple_of(2) { (w, h) } else { (h, w) };
    let mut out = vec![0u8; rgba.len()];
    let w_usize = w as usize;
    let out_w_usize = out_w as usize;
    for y in 0..h {
        for x in 0..w {
            let (nx, ny) = match t {
                1 => (h - 1 - y, x),
                2 => (w - 1 - x, h - 1 - y),
                3 => (y, w - 1 - x),
                _ => (x, y),
            };
            let src = ((y as usize) * w_usize + (x as usize)) * 4;
            let dst = ((ny as usize) * out_w_usize + (nx as usize)) * 4;
            if let (Some(sp), Some(dp)) = (rgba.get(src..src + 4), out.get_mut(dst..dst + 4)) {
                dp.copy_from_slice(sp);
            }
        }
    }
    (out, out_w, out_h)
}

fn render_document_backdrop_with_spaces(
    surface: &mut Surface,
    doc: &Document,
    bg: papercraft_color::Color,
    spaces: &[papercraft_doc::PageSpaceBand],
    pdf_backdrop_source: Option<(&papercraft_doc::EmbeddedPdf, usize)>,
    custom_image_source: Option<&papercraft_doc::EmbeddedImageTemplate>,
) {
    let sw = surface.width();
    let sh = surface.height();
    let rot = doc.backdrop_rotation % 4;
    let base_h = papercraft_doc::page_base_height(sh, spaces)
        .round()
        .clamp(16.0, f64::from(sh)) as u32;
    let mut base_doc = doc.clone();
    base_doc.height = base_h;
    base_doc.page_spaces = Vec::new();
    let mut base_surface = Surface::new(sw, base_h, bg);
    if let Some((pdf, page_index)) = pdf_backdrop_source {
        let (req_w, req_h) = if rot.is_multiple_of(2) {
            (sw, base_h)
        } else {
            (base_h, sw)
        };
        if let Ok(rendered) = pdf::render_pdf_page_exact_rgba(
            std::sync::Arc::clone(&pdf.bytes),
            page_index,
            req_w,
            req_h,
        ) {
            let (rgba, rw, rh) =
                rotate_rgba_quarter_turns(&rendered.rgba, rendered.width, rendered.height, rot);
            blit_opaque_rgba(&mut base_surface, &rgba, rw, rh);
        }
    } else if let Some(tpl) = custom_image_source {
        let sw_f = f64::from(sw);
        let bh_f = f64::from(base_h);
        let (unrot_w, unrot_h) = if rot.is_multiple_of(2) {
            (sw_f, bh_f)
        } else {
            (bh_f, sw_f)
        };
        let bg_img = PageImage {
            x: (sw_f - unrot_w) * 0.5,
            y: (bh_f - unrot_h) * 0.5,
            width: unrot_w,
            height: unrot_h,
            angle_degrees: f64::from(rot) * 90.0,
            pixel_width: sw,
            pixel_height: base_h,
            png_bytes: std::sync::Arc::clone(&tpl.png_bytes),
            svg_bytes: std::sync::Arc::new(Vec::new()),
            math: None,
            z_order: 0,
            group_id: 0,
        };
        draw_page_image(&mut base_surface, &bg_img);
    } else {
        render_paper(&mut base_surface, &base_doc);
    }
    for slice in papercraft_doc::page_backdrop_slices(sh, spaces) {
        let y0 = (slice.dst_y0.round() as i32).max(0);
        let y1 = (slice.dst_y1.round() as i32).min(sh as i32);
        let slice_h = (y1 - y0).max(1) as f64;
        for dst_y in y0..y1 {
            let t = (f64::from(dst_y - y0) + 0.5) / slice_h;
            let src_v = slice.src_v0 + (slice.src_v1 - slice.src_v0) * t;
            let src_y = ((src_v * f64::from(base_h)).floor() as i32)
                .clamp(0, base_h.saturating_sub(1) as i32);
            for x in 0..sw as i32 {
                let px = base_surface.pixel(x, src_y);
                surface.set_pixel(x, dst_y, px);
            }
        }
    }
    for band in spaces {
        let y0 = (band.y.round() as i32).max(0);
        let y1 = (band.bottom().round() as i32).min(sh as i32);
        if y1 > y0 {
            surface.fill_rect(
                papercraft_geom::IRect {
                    x: 0,
                    y: y0,
                    w: sw as i32,
                    h: y1 - y0,
                },
                band.color.sanitized(),
            );
        }
    }
}

fn render_document_standard_backdrop(
    surface: &mut Surface,
    doc: &Document,
    pdf_backdrop_source: Option<(&papercraft_doc::EmbeddedPdf, usize)>,
    custom_image_source: Option<&papercraft_doc::EmbeddedImageTemplate>,
) {
    let sw = surface.width();
    let sh = surface.height();
    let rot = doc.backdrop_rotation % 4;
    if doc.is_cover {
        if let Some(rgba) =
            crate::cover::render_cover_page_rgba(doc.cover, doc.custom_cover.as_ref(), sw, sh)
        {
            blit_opaque_rgba(surface, &rgba, sw, sh);
        }
    } else if let Some((pdf, page_index)) = pdf_backdrop_source {
        let (req_w, req_h) = if rot.is_multiple_of(2) {
            (sw, sh)
        } else {
            (sh, sw)
        };
        if let Ok(rendered) = pdf::render_pdf_page_exact_rgba(
            std::sync::Arc::clone(&pdf.bytes),
            page_index,
            req_w,
            req_h,
        ) {
            let (rgba, rw, rh) =
                rotate_rgba_quarter_turns(&rendered.rgba, rendered.width, rendered.height, rot);
            blit_opaque_rgba(surface, &rgba, rw, rh);
        }
    } else if let Some(tpl) = custom_image_source {
        let sw_f = f64::from(sw);
        let sh_f = f64::from(sh);
        let (unrot_w, unrot_h) = if rot.is_multiple_of(2) {
            (sw_f, sh_f)
        } else {
            (sh_f, sw_f)
        };
        let bg_img = PageImage {
            x: (sw_f - unrot_w) * 0.5,
            y: (sh_f - unrot_h) * 0.5,
            width: unrot_w,
            height: unrot_h,
            angle_degrees: f64::from(rot) * 90.0,
            pixel_width: sw,
            pixel_height: sh,
            png_bytes: std::sync::Arc::clone(&tpl.png_bytes),
            svg_bytes: std::sync::Arc::new(Vec::new()),
            math: None,
            z_order: 0,
            group_id: 0,
        };
        draw_page_image(surface, &bg_img);
    } else {
        render_paper(surface, doc);
    }
}

/// Renders the entire `doc` (PDF or custom backdrop or paper template + images + committed strokes + optional active live stroke).
pub fn render_document(
    doc: &Document,
    live_stroke: Option<(&PenSettings, &[StrokeSample])>,
) -> Surface {
    let pdf_backdrop_source = doc.pdf_backdrop.and_then(|backdrop| {
        doc.pdf_documents
            .get(backdrop.pdf_index)
            .map(|pdf| (pdf, backdrop.page_index))
    });
    let custom_image_source = doc
        .custom_image_backdrop
        .and_then(|idx| doc.image_templates.get(idx))
        .filter(|tpl| !tpl.png_bytes.is_empty());
    let bg = if doc.is_cover {
        doc.cover.primary_color()
    } else if pdf_backdrop_source.is_some() {
        papercraft_color::Color::WHITE
    } else {
        doc.paper_color.background_color()
    };
    let mut surface = Surface::new(doc.width, doc.height, bg);
    let sh = surface.height();
    let spaces = papercraft_doc::normalize_page_spaces(&doc.page_spaces, sh);
    if !doc.is_cover && !spaces.is_empty() {
        render_document_backdrop_with_spaces(
            &mut surface,
            doc,
            bg,
            &spaces,
            pdf_backdrop_source,
            custom_image_source,
        );
    } else {
        render_document_standard_backdrop(
            &mut surface,
            doc,
            pdf_backdrop_source,
            custom_image_source,
        );
    }
    let live_is_hl =
        live_stroke.is_some_and(|(pen, _)| pen.kind == papercraft_doc::PenKind::Highlighter);
    let mut drew_live_hl = false;
    for step in doc.page_paint_steps() {
        match step {
            papercraft_doc::PagePaintStep::Images(indices) => {
                for idx in indices {
                    if let Some(image) = doc.images.get(idx) {
                        draw_page_image(&mut surface, image);
                    }
                }
            }
            papercraft_doc::PagePaintStep::Highlighters(indices) => {
                for idx in indices {
                    if let Some(stroke) = doc.strokes.get(idx) {
                        render_stroke_to_surface(
                            &mut surface,
                            &stroke.pen,
                            &stroke.smoothed_points,
                        );
                    }
                }
            }
            papercraft_doc::PagePaintStep::HighlighterShape(idx) => {
                if let Some(shape) = doc.shapes.get(idx) {
                    draw_shape(&mut surface, shape);
                }
            }
            papercraft_doc::PagePaintStep::InkRun(indices) => {
                if live_is_hl
                    && !drew_live_hl
                    && let Some((pen, samples)) = live_stroke
                {
                    render_stroke_to_surface(&mut surface, pen, samples);
                    drew_live_hl = true;
                }
                for idx in indices {
                    if let Some(stroke) = doc.strokes.get(idx) {
                        render_stroke_to_surface(
                            &mut surface,
                            &stroke.pen,
                            &stroke.smoothed_points,
                        );
                    }
                }
            }
            papercraft_doc::PagePaintStep::Text(idx) => {
                if live_is_hl
                    && !drew_live_hl
                    && let Some((pen, samples)) = live_stroke
                {
                    render_stroke_to_surface(&mut surface, pen, samples);
                    drew_live_hl = true;
                }
                if let Some(item) = doc.texts.get(idx) {
                    draw_text_item(&mut surface, doc.width, item);
                }
            }
            papercraft_doc::PagePaintStep::Shape(idx) => {
                if live_is_hl
                    && !drew_live_hl
                    && let Some((pen, samples)) = live_stroke
                {
                    render_stroke_to_surface(&mut surface, pen, samples);
                    drew_live_hl = true;
                }
                if let Some(shape) = doc.shapes.get(idx) {
                    draw_shape(&mut surface, shape);
                }
            }
        }
    }
    if let Some((pen, samples)) = live_stroke
        && (!live_is_hl || !drew_live_hl)
    {
        render_stroke_to_surface(&mut surface, pen, samples);
    }
    surface
}

#[cfg(test)]
mod pdf_render_tests {
    use std::sync::Arc;

    use super::*;
    use papercraft_doc::{EmbeddedPdf, InkStroke, PdfPageBackdrop};

    fn minimal_blue_rect_pdf() -> Vec<u8> {
        let objects = [
            b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n".as_slice(),
            b"2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n".as_slice(),
            b"3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 4 0 R /Resources << >> >>\nendobj\n".as_slice(),
            b"4 0 obj\n<< /Length 28 >>\nstream\n0 0 1 rg 0 0 100 100 re f\nendstream\nendobj\n".as_slice(),
        ];
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = vec![0usize];
        for obj in objects {
            offsets.push(pdf.len());
            pdf.extend_from_slice(obj);
        }
        let xref_offset = pdf.len();
        pdf.extend_from_slice(b"xref\n0 5\n0000000000 65535 f \n");
        for off in &offsets[1..] {
            pdf.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!("trailer\n<< /Size 5 /Root 1 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n")
                .as_bytes(),
        );
        pdf
    }

    #[test]
    fn render_document_composites_ink_over_pdf_backdrop() {
        let pdf_bytes = Arc::new(minimal_blue_rect_pdf());
        let summary = pdf::inspect_pdf(Arc::clone(&pdf_bytes), 16).expect("valid pdf");
        assert_eq!(summary.pages.len(), 1);
        assert_eq!(summary.pages[0].page_width, 200);
        assert_eq!(summary.pages[0].page_height, 200);

        let mut doc = Document::new(200, 200);
        doc.pdf_documents.push(EmbeddedPdf {
            name: "sample.pdf".to_string(),
            bytes: pdf_bytes,
        });
        doc.pdf_backdrop = Some(PdfPageBackdrop {
            pdf_index: 0,
            page_index: 0,
        });
        let id = doc.alloc_stroke_id();
        let mut pen = PenSettings::ball_pen();
        pen.color = papercraft_color::Color::from_rgba8(255, 0, 0, 255);
        pen.size = 14.0;
        let pts = vec![
            StrokeSample::from_xy_pressure(90.0, 100.0, 0.8),
            StrokeSample::from_xy_pressure(115.0, 100.0, 0.8),
        ];
        doc.strokes
            .push(Arc::new(InkStroke::new(id, pen, pts.clone(), pts)));
        doc.sync_active_to_pages();

        let surface = render_document(&doc, None);
        let corner = surface.pixel_u8(5, 5);
        assert!(
            corner[2] > 200 && corner[0] < 40,
            "expected blue PDF backdrop at corner, got {corner:?}"
        );
        let center = surface.pixel_u8(105, 100);
        assert!(
            center[0] > 200 && center[2] < 40,
            "expected red stroke over PDF backdrop, got {center:?}"
        );
    }

    #[test]
    fn with_pdf_renderer_reuses_parsed_pdf_across_renders() {
        let pdf_bytes = Arc::new(minimal_blue_rect_pdf());
        let (count, thumb, hi_res) = pdf::with_pdf_renderer(pdf_bytes, |renderer| {
            let count = renderer.page_count();
            let thumb = renderer.render_page_rgba(0, 120, 120).expect("thumb");
            let hi_res = renderer.render_page_rgba(0, 400, 400).expect("hi_res");
            (count, thumb, hi_res)
        })
        .expect("with_pdf_renderer succeeds");
        assert_eq!(count, 1);
        assert_eq!((thumb.width, thumb.height), (120, 120));
        assert_eq!((hi_res.width, hi_res.height), (400, 400));
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use papercraft_color::Color;
    use papercraft_doc::{InkStroke, PaperColor};
    use std::sync::Arc;

    #[test]
    fn renders_paper_and_strokes_cleanly_to_png() {
        let mut doc = Document::new(300, 400);
        doc.paper_template = PaperTemplate::Cornell;
        doc.paper_color = PaperColor::WarmCream;
        let id = doc.alloc_stroke_id();
        let pts = vec![
            StrokeSample::from_xy_pressure(50.0, 150.0, 0.3),
            StrokeSample::from_xy_pressure(180.0, 180.0, 0.9),
            StrokeSample::from_xy_pressure(240.0, 160.0, 0.5),
        ];
        doc.strokes.push(Arc::new(InkStroke::new(
            id,
            PenSettings::fountain_pen(),
            pts.clone(),
            pts,
        )));

        let surface = render_document(&doc, None);
        assert_ne!(surface.pixel_u8(10, 10), Color::BLACK.to_rgba8());
        let png = surface.encode_png().unwrap();
        assert!(png.len() > 100);
    }

    #[test]
    fn renders_placed_page_image_beneath_ink_strokes() {
        let mut doc = Document::new(240, 240);
        doc.paper_color = PaperColor::PureWhite;
        let png_bytes = papercraft_raster::png_encode(
            2,
            2,
            &[
                220, 40, 40, 255, // red
                220, 40, 40, 255, // red
                220, 40, 40, 255, // red
                220, 40, 40, 255, // red
            ],
        )
        .unwrap();
        doc.images.push(Arc::new(PageImage {
            x: 40.0,
            y: 40.0,
            width: 80.0,
            height: 80.0,
            angle_degrees: 0.0,
            pixel_width: 2,
            pixel_height: 2,
            png_bytes: Arc::new(png_bytes),
            svg_bytes: Arc::new(Vec::new()),
            math: None,
            z_order: 0,
            group_id: 0,
        }));

        let id = doc.alloc_stroke_id();
        let mut pen = PenSettings::ball_pen();
        pen.color = Color::from_rgba8(20, 40, 220, 255);
        pen.size = 6.0;
        let pts = vec![
            StrokeSample::from_xy_pressure(50.0, 80.0, 1.0),
            StrokeSample::from_xy_pressure(110.0, 80.0, 1.0),
        ];
        doc.strokes
            .push(Arc::new(InkStroke::new(id, pen, pts.clone(), pts)));

        let surface = render_document(&doc, None);
        // Inside image away from stroke should be red
        assert_eq!(surface.pixel_u8(60, 55), [220, 40, 40, 255]);
        // On stroke over image should be ink blue (composite on top)
        assert_eq!(surface.pixel_u8(80, 80), [20, 40, 220, 255]);
        // Outside image stays paper white
        assert_eq!(surface.pixel_u8(10, 10), [255, 255, 255, 255]);
    }

    #[test]
    fn renders_all_new_paper_templates_and_custom_rotated_image_template() {
        use papercraft_doc::{CustomPaperTemplate, CustomTemplateKind};

        for &tpl in PaperTemplate::ALL {
            let mut doc = Document::new(400, 500);
            doc.paper_template = tpl;
            let surface = render_document(&doc, None);
            assert_eq!(surface.width(), 400);
            assert_eq!(surface.height(), 500);
            assert!(!surface.encode_png().unwrap().is_empty());
        }

        // Custom image backdrop: left half red, right half blue. After 90 deg CW rotation,
        // top half should be red and bottom half blue.
        let png = papercraft_raster::png_encode(
            2,
            1,
            &[
                220, 30, 30, 255, // left red
                30, 30, 220, 255, // right blue
            ],
        )
        .unwrap();
        let mut doc = Document::new(100, 200);
        let tpl = CustomPaperTemplate {
            id: "split".to_string(),
            name: "Split".to_string(),
            kind: CustomTemplateKind::Image,
            width: 100,
            height: 200,
            pdf_page_index: 0,
            bytes: Arc::new(png),
        };
        doc.apply_custom_template_to_page(0, &tpl).unwrap();
        assert!(doc.rotate_page_quarter_turns(0, 1));
        assert_eq!((doc.width, doc.height), (200, 100));
        let surface = render_document(&doc, None);
        assert_eq!(surface.pixel_u8(100, 15), [220, 30, 30, 255]);
        assert_eq!(surface.pixel_u8(100, 85), [30, 30, 220, 255]);
    }

    #[test]
    fn cpu_compositor_renders_draw_order_keeps_highlighter_below_foreground_and_clips_to_sheet() {
        use papercraft_doc::{GeometricShape, PenKind, ShapeKind};

        let mut doc = Document::new(240, 200);
        doc.paper_color = PaperColor::PureWhite;

        // 1. Filled red rectangle crossing left boundary (`-40..120`), z_order = 1.
        doc.shapes.push(Arc::new(GeometricShape {
            kind: ShapeKind::Rectangle,
            x1: -40.0,
            y1: 60.0,
            x2: 120.0,
            y2: 140.0,
            fill_color: Some(Color::from_rgba8(220, 30, 30, 255)),
            color: Color::from_rgba8(220, 30, 30, 255),
            width: 2.0,
            z_order: 1,
            ..GeometricShape::default()
        }));

        // 2. Blue ink stroke drawn AFTER square across `(40, 100)..(160, 100)`, z_order = 2.
        let mut pen_blue = PenSettings::ball_pen();
        pen_blue.color = Color::from_rgba8(20, 60, 230, 255);
        pen_blue.size = 10.0;
        let blue_id = doc.alloc_stroke_id();
        let blue_pts = vec![
            StrokeSample::from_xy_pressure(40.0, 100.0, 1.0),
            StrokeSample::from_xy_pressure(160.0, 100.0, 1.0),
        ];
        doc.strokes.push(Arc::new(
            InkStroke::new(blue_id, pen_blue, blue_pts.clone(), blue_pts).with_z_order(2),
        ));

        // 3. Green filled circle drawn AFTER blue stroke at `(100, 100)` region (`90..150, 75..125`), z_order = 3.
        doc.shapes.push(Arc::new(GeometricShape {
            kind: ShapeKind::Ellipse,
            x1: 90.0,
            y1: 75.0,
            x2: 150.0,
            y2: 125.0,
            fill_color: Some(Color::from_rgba8(20, 190, 60, 255)),
            color: Color::from_rgba8(20, 190, 60, 255),
            width: 2.0,
            z_order: 3,
            ..GeometricShape::default()
        }));

        // 4. Yellow highlighter drawn LAST across `(10, 40)..(210, 40)` and overlapping shapes, z_order = 4.
        let mut hl = PenSettings {
            kind: PenKind::Highlighter,
            size: 32.0,
            color: Color::from_rgba8(255, 230, 0, 160),
            ..PenSettings::default()
        };
        hl.pressure_enabled = false;
        let hl_id = doc.alloc_stroke_id();
        let hl_pts = vec![
            StrokeSample::from_xy_pressure(10.0, 65.0, 1.0),
            StrokeSample::from_xy_pressure(210.0, 65.0, 1.0),
        ];
        doc.strokes.push(Arc::new(
            InkStroke::new(hl_id, hl, hl_pts.clone(), hl_pts).with_z_order(4),
        ));

        let surface = render_document(&doc, None);
        assert_eq!(surface.width(), 240);
        assert_eq!(surface.height(), 200);
        // Inside red square away from blue line & green ellipse (`x=60, y=120`) -> solid red
        assert_eq!(surface.pixel_u8(60, 120), [220, 30, 30, 255]);
        // At `(60, 100)`: blue ink stroke sits ON TOP of red square!
        assert_eq!(surface.pixel_u8(60, 100), [20, 60, 230, 255]);
        // At `(115, 100)`: green ellipse sits ON TOP of BOTH red square and blue ink!
        assert_eq!(surface.pixel_u8(115, 100), [20, 190, 60, 255]);
        // At `(40, 65)`: opaque red square (`z=1`) sits ON TOP of yellow highlighter (`z=4`)!
        assert_eq!(surface.pixel_u8(40, 65), [220, 30, 30, 255]);
        // Outside square on paper `(180, 65)`: highlighter is visible on paper!
        let hl_px = surface.pixel_u8(180, 65);
        assert!(hl_px[0] > 240 && hl_px[1] > 220 && hl_px[2] < 160);
    }

    #[test]
    fn cpu_compositor_renders_highlighter_shape_below_foreground_ink_with_multiply_and_no_double_overlap()
     {
        use papercraft_doc::{GeometricShape, ShapeKind};

        let mut doc = Document::new(240, 200);
        doc.paper_color = PaperColor::PureWhite;

        // 1. Orange ink stroke across `(40, 100)..(180, 100)` (`z = 1`) and black ink crossing at `x = 60` (`z = 1`).
        let mut pen_orange = PenSettings::ball_pen();
        pen_orange.color = Color::from_rgba8(255, 110, 0, 255);
        pen_orange.size = 10.0;
        let orange_id = doc.alloc_stroke_id();
        let orange_pts = vec![
            StrokeSample::from_xy_pressure(40.0, 100.0, 1.0),
            StrokeSample::from_xy_pressure(180.0, 100.0, 1.0),
        ];
        doc.strokes.push(Arc::new(
            InkStroke::new(orange_id, pen_orange, orange_pts.clone(), orange_pts).with_z_order(1),
        ));

        let mut pen_black = PenSettings::ball_pen();
        pen_black.color = Color::BLACK;
        pen_black.size = 8.0;
        let black_id = doc.alloc_stroke_id();
        let black_pts = vec![
            StrokeSample::from_xy_pressure(60.0, 80.0, 1.0),
            StrokeSample::from_xy_pressure(60.0, 120.0, 1.0),
        ];
        doc.strokes.push(Arc::new(
            InkStroke::new(black_id, pen_black, black_pts.clone(), black_pts).with_z_order(1),
        ));

        // 2. Yellow Highlighter Open Polygon drawn AFTER ink (`z = 5`), bending right at `(140, 100)`.
        doc.shapes.push(Arc::new(
            GeometricShape {
                kind: ShapeKind::Polygon,
                open: true,
                points: vec![
                    papercraft_geom::Point::new(50.0, 100.0),
                    papercraft_geom::Point::new(140.0, 100.0),
                    papercraft_geom::Point::new(190.0, 150.0),
                ],
                color: Color::from_rgba8(255, 230, 0, 107),
                width: 22.0,
                is_highlighter: true,
                z_order: 5,
                ..GeometricShape::default()
            }
            .sanitized(),
        ));

        let surface = render_document(&doc, None);
        // Black ink remains crisp black under multiply + Band 2 on top.
        assert_eq!(surface.pixel_u8(60, 100), [0, 0, 0, 255]);
        // Orange ink at `(110, 100)` stays crisp orange ON TOP of yellow highlighter shape!
        assert_eq!(surface.pixel_u8(110, 100), [255, 110, 0, 255]);
        // Yellow highlighter shape on white paper off-ink shows yellow multiply tint uniformly across segment & bend.
        let straight_hl = surface.pixel_u8(100, 91);
        let corner_hl = surface.pixel_u8(140, 91);
        assert!(straight_hl[0] > 245 && straight_hl[1] > 235 && straight_hl[2] < 180);
        assert!(
            straight_hl[2].abs_diff(corner_hl[2]) <= 4,
            "highlighter shape bend should not double-darken overlap: straight={straight_hl:?}, corner={corner_hl:?}"
        );
    }
}

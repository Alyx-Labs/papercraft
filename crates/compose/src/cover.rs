//! Shared notebook cover artwork SVG definitions and flat/cropped cover rasterization.

use papercraft_doc::{EmbeddedCoverImage, NotebookCover};

/// Returns the embedded shell-free artwork SVG (`viewBox="0 0 1536 1960"`) for illustrated covers,
/// or `None` for plain satin covers (`Classic` and `Custom`).
fn cover_artwork_svg(cover: NotebookCover) -> Option<&'static str> {
    match cover {
        NotebookCover::RisographArch => Some(include_str!("../assets/covers/risograph-arch.svg")),
        NotebookCover::SoftDusk => Some(include_str!("../assets/covers/soft-dusk.svg")),
        NotebookCover::BrutalistMonolith => {
            Some(include_str!("../assets/covers/brutalist-monolith.svg"))
        }
        NotebookCover::SunburstWaves => Some(include_str!("../assets/covers/sunburst-waves.svg")),
        NotebookCover::Sunblast => Some(include_str!("../assets/covers/sunblast.svg")),
        NotebookCover::BauhausBalance => Some(include_str!("../assets/covers/bauhaus-balance.svg")),
        NotebookCover::NordicAurora => Some(include_str!("../assets/covers/nordic-aurora.svg")),
        NotebookCover::IsometricCubes => Some(include_str!("../assets/covers/isometric-cubes.svg")),
        NotebookCover::CopperTopography => {
            Some(include_str!("../assets/covers/copper-topography.svg"))
        }
        NotebookCover::GoldenCircuit => Some(include_str!("../assets/covers/golden-circuit.svg")),
        NotebookCover::BlueprintGrid => Some(include_str!("../assets/covers/blueprint-grid.svg")),
        NotebookCover::OrbitalGeometry => {
            Some(include_str!("../assets/covers/orbital-geometry.svg"))
        }
        NotebookCover::DraftingVellum => Some(include_str!("../assets/covers/drafting-vellum.svg")),
        NotebookCover::BurgundyCorduroy => {
            Some(include_str!("../assets/covers/burgundy-corduroy.svg"))
        }
        NotebookCover::SageCheck => Some(include_str!("../assets/covers/sage-check.svg")),
        NotebookCover::LinenGrid => Some(include_str!("../assets/covers/linen-grid.svg")),
        NotebookCover::BotanicalFern => Some(include_str!("../assets/covers/botanical-fern.svg")),
        NotebookCover::TerrazzoStone => Some(include_str!("../assets/covers/terrazzo-stone.svg")),
        NotebookCover::WovenHerringbone => {
            Some(include_str!("../assets/covers/woven-herringbone.svg"))
        }
        NotebookCover::ClassicNavy
        | NotebookCover::SageGreen
        | NotebookCover::Terracotta
        | NotebookCover::SlateGraphite
        | NotebookCover::WarmSand
        | NotebookCover::PlumStudio
        | NotebookCover::Custom { .. } => {
            Some(include_str!("../assets/covers/classic-hardcover.svg"))
        }
        NotebookCover::NoCover => None,
    }
}

fn rgb_hex(rgb: [u8; 3]) -> String {
    format!("#{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2])
}

fn mix_rgb(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    let f = if t.is_finite() {
        t.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let ch = |x: u8, y: u8| -> u8 {
        (f32::from(x) + (f32::from(y) - f32::from(x)) * f)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    [ch(a[0], b[0]), ch(a[1], b[1]), ch(a[2], b[2])]
}

fn extract_svg_inner(raw: &str) -> &str {
    let after_open = raw.find('>').map_or(raw, |idx| &raw[idx + 1..]);
    after_open
        .rfind("</svg>")
        .map_or(after_open, |idx| &after_open[..idx])
}

/// Generates the dynamic satin-gradient artwork (modeled on the graphite reference cover)
/// for plain `Classic` and `Custom { r, g, b }` covers.
fn build_plain_satin_artwork(cover: NotebookCover) -> String {
    let p_rgba = cover.primary_color().to_rgba8();
    let s_rgba = cover.spine_color().to_rgba8();
    let primary = [p_rgba[0], p_rgba[1], p_rgba[2]];
    let spine = [s_rgba[0], s_rgba[1], s_rgba[2]];

    let (grad_end, spine_left, spine_mid, spine_right, crease_dark, crease_hi) =
        if cover == NotebookCover::SlateGraphite {
            (
                [0x20, 0x23, 0x29],
                [0x17, 0x19, 0x1E],
                [0x22, 0x25, 0x2B],
                [0x13, 0x15, 0x19],
                [0x0F, 0x11, 0x14],
                [0x4B, 0x55, 0x63],
            )
        } else {
            (
                mix_rgb(primary, [0, 0, 0], 0.24),
                mix_rgb(spine, [0, 0, 0], 0.14),
                mix_rgb(spine, [255, 255, 255], 0.08),
                mix_rgb(spine, [0, 0, 0], 0.24),
                mix_rgb(spine, [0, 0, 0], 0.36),
                mix_rgb(primary, [255, 255, 255], 0.28),
            )
        };

    format!(
        "<defs>\
           <linearGradient id=\"pcSatinGrad\" x1=\"0\" y1=\"0\" x2=\"1\" y2=\"1\">\
             <stop offset=\"0%\" stop-color=\"{}\"/>\
             <stop offset=\"100%\" stop-color=\"{}\"/>\
           </linearGradient>\
           <linearGradient id=\"pcSatinSpine\" x1=\"0\" y1=\"0\" x2=\"1\" y2=\"0\">\
             <stop offset=\"0%\" stop-color=\"{}\"/>\
             <stop offset=\"80%\" stop-color=\"{}\"/>\
             <stop offset=\"100%\" stop-color=\"{}\"/>\
           </linearGradient>\
         </defs>\
         <rect width=\"1536\" height=\"1960\" fill=\"url(#pcSatinGrad)\"/>\
         <rect x=\"0\" y=\"0\" width=\"210\" height=\"1960\" fill=\"url(#pcSatinSpine)\"/>\
         <line x1=\"210\" y1=\"0\" x2=\"210\" y2=\"1960\" stroke=\"{}\" stroke-width=\"4\" opacity=\"0.85\"/>\
         <line x1=\"216\" y1=\"0\" x2=\"216\" y2=\"1960\" stroke=\"{}\" stroke-width=\"2\" opacity=\"0.35\"/>",
        rgb_hex(primary),
        rgb_hex(grad_end),
        rgb_hex(spine_left),
        rgb_hex(spine_mid),
        rgb_hex(spine_right),
        rgb_hex(crease_dark),
        rgb_hex(crease_hi),
    )
}

fn build_no_cover_artwork() -> &'static str {
    "<rect width=\"1536\" height=\"1960\" fill=\"#F8FAFC\"/>\
     <rect x=\"48\" y=\"48\" width=\"1440\" height=\"1864\" rx=\"32\" fill=\"none\" stroke=\"#CBD5E1\" stroke-width=\"10\" stroke-dasharray=\"34 26\"/>\
     <line x1=\"196\" y1=\"64\" x2=\"196\" y2=\"1896\" stroke=\"#CBD5E1\" stroke-width=\"8\" stroke-dasharray=\"22 22\" opacity=\"0.65\"/>"
}

/// Returns inner SVG elements (`viewBox="0 0 1536 1960"` coordinates) for `cover`.
#[must_use]
pub fn cover_artwork_inner_svg(cover: NotebookCover) -> String {
    if cover == NotebookCover::NoCover {
        return build_no_cover_artwork().to_string();
    }
    match cover_artwork_svg(cover) {
        Some(raw) => {
            let inner = extract_svg_inner(raw);
            if matches!(
                cover,
                NotebookCover::ClassicNavy
                    | NotebookCover::SageGreen
                    | NotebookCover::Terracotta
                    | NotebookCover::SlateGraphite
                    | NotebookCover::WarmSand
                    | NotebookCover::PlumStudio
                    | NotebookCover::Custom { .. }
            ) {
                let p = cover.primary_color();
                let s = cover.spine_color();
                format!(
                    "<rect x=\"0\" y=\"0\" width=\"1536\" height=\"1960\" fill=\"#{:02X}{:02X}{:02X}\"/><rect x=\"0\" y=\"0\" width=\"160\" height=\"1960\" fill=\"#{:02X}{:02X}{:02X}\"/>{inner}",
                    (p.r * 255.0) as u8,
                    (p.g * 255.0) as u8,
                    (p.b * 255.0) as u8,
                    (s.r * 255.0) as u8,
                    (s.g * 255.0) as u8,
                    (s.b * 255.0) as u8,
                )
            } else {
                inner.to_string()
            }
        }
        None => build_plain_satin_artwork(cover),
    }
}

/// Composes a flat full-bleed SVG for a notebook's Page 1 cover (no rounded corners or page stack).
#[must_use]
pub fn compose_flat_cover_page_svg(cover: NotebookCover, w: u32, h: u32) -> String {
    let w_clamped = w.max(1);
    let h_clamped = h.max(1);
    let inner = cover_artwork_inner_svg(cover);
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {w_clamped} {h_clamped}\" width=\"{w_clamped}\" height=\"{h_clamped}\">\
           <svg x=\"0\" y=\"0\" width=\"{w_clamped}\" height=\"{h_clamped}\" viewBox=\"0 0 1536 1960\" preserveAspectRatio=\"xMinYMid slice\">\
             {inner}\
           </svg>\
         </svg>"
    )
}

/// Center-crops (`xMidYMid slice`) and resizes `src` into unpremultiplied RGBA8 pixels of size `dst_w x dst_h`.
#[must_use]
pub fn crop_cover_rgba_slice(src: &image::RgbaImage, dst_w: u32, dst_h: u32) -> Vec<u8> {
    let (sw, sh) = (src.width(), src.height());
    if sw == 0 || sh == 0 || dst_w == 0 || dst_h == 0 {
        return Vec::new();
    }
    let sw_f = f64::from(sw);
    let sh_f = f64::from(sh);
    let dst_aspect = f64::from(dst_w) / f64::from(dst_h);
    let src_aspect = sw_f / sh_f;
    if !dst_aspect.is_finite() || !src_aspect.is_finite() || dst_aspect <= 0.0 {
        return Vec::new();
    }
    let (crop_x, crop_y, crop_w, crop_h) = if src_aspect > dst_aspect {
        let cw = (sh_f * dst_aspect).round().clamp(1.0, sw_f);
        let cx = ((sw_f - cw) * 0.5).floor().clamp(0.0, (sw_f - cw).max(0.0));
        (cx as u32, 0, cw as u32, sh)
    } else {
        let ch = (sw_f / dst_aspect).round().clamp(1.0, sh_f);
        let cy = ((sh_f - ch) * 0.5).floor().clamp(0.0, (sh_f - ch).max(0.0));
        (0, cy as u32, sw, ch as u32)
    };
    let cropped = image::imageops::crop_imm(src, crop_x, crop_y, crop_w, crop_h).to_image();
    image::imageops::resize(
        &cropped,
        dst_w,
        dst_h,
        image::imageops::FilterType::Triangle,
    )
    .into_raw()
}

/// Rasterizes a notebook's flat Page 1 cover backdrop into unpremultiplied RGBA8 pixels (`w_px x h_px`).
#[must_use]
pub fn render_cover_page_rgba(
    cover: NotebookCover,
    custom_cover: Option<&EmbeddedCoverImage>,
    w_px: u32,
    h_px: u32,
) -> Option<Vec<u8>> {
    if w_px == 0 || h_px == 0 {
        return None;
    }
    if let Some(cov) = custom_cover.and_then(EmbeddedCoverImage::sanitized)
        && let Ok(decoded) = image::load_from_memory(&cov.png_bytes)
    {
        let out = crop_cover_rgba_slice(&decoded.to_rgba8(), w_px, h_px);
        if out.len()
            == (w_px as usize)
                .saturating_mul(h_px as usize)
                .saturating_mul(4)
        {
            return Some(out);
        }
    }
    let svg = compose_flat_cover_page_svg(cover, w_px, h_px);
    crate::svg::render_svg_to_rgba_unmultiplied(svg.as_bytes(), w_px, h_px, None)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use papercraft_color::Color;
    use papercraft_doc::{Document, InkStroke, PenSettings, StrokeSample};
    use std::sync::Arc;

    #[test]
    fn renders_builtin_and_custom_covers_in_png_svg_and_pdf_with_ink_on_top() {
        let mut doc = Document::new(200, 260);
        doc.cover = NotebookCover::RisographArch;
        assert!(doc.ensure_cover_page());
        let id = doc.alloc_stroke_id();
        let mut pen = PenSettings::ball_pen();
        pen.color = Color::from_rgba8(20, 220, 40, 255);
        pen.size = 16.0;
        let pts = vec![
            StrokeSample::from_xy_pressure(80.0, 130.0, 1.0),
            StrokeSample::from_xy_pressure(120.0, 130.0, 1.0),
        ];
        doc.strokes
            .push(Arc::new(InkStroke::new(id, pen, pts.clone(), pts)));
        doc.sync_active_to_pages();

        let builtin_surface = crate::render_document(&doc, None);
        assert_eq!(
            (builtin_surface.width(), builtin_surface.height()),
            (200, 260)
        );
        let ink_px = builtin_surface.pixel_u8(100, 130);
        assert!(
            ink_px[1] > 180 && ink_px[0] < 60,
            "expected green ink over cover: {ink_px:?}"
        );
        let builtin_svg = crate::export::render_document_svg(&doc);
        assert!(builtin_svg.contains("id=\"cover-backdrop\""));
        let builtin_pdf = crate::export::export_notebook_pdf(&doc);
        let builtin_pdf_text = String::from_utf8_lossy(&builtin_pdf);
        assert!(builtin_pdf_text.contains("/Bg0"));

        // Uploaded custom cover (solid red PNG) fills the page edge-to-edge while preserving ink on top.
        let red_png = papercraft_raster::png_encode(4, 2, &[220, 30, 30, 255].repeat(8)).unwrap();
        doc.custom_cover = Some(EmbeddedCoverImage {
            id: "cov_1".to_string(),
            name: "Red Cover".to_string(),
            png_bytes: Arc::new(red_png),
        });
        let custom_surface = crate::render_document(&doc, None);
        assert_eq!(custom_surface.pixel_u8(10, 10), [220, 30, 30, 255]);
        let custom_ink_px = custom_surface.pixel_u8(100, 130);
        assert!(custom_ink_px[1] > 180 && custom_ink_px[0] < 60);
        let custom_svg = crate::export::render_document_svg(&doc);
        assert!(custom_svg.contains("preserveAspectRatio=\"xMidYMid slice\""));
        let custom_pdf = Arc::new(crate::export::export_notebook_pdf(&doc));
        assert!(String::from_utf8_lossy(&custom_pdf).contains("/Bg0"));
        let pdf_rendered = crate::pdf::render_pdf_page_exact_rgba(custom_pdf, 0, 200, 260).unwrap();
        let corner = &pdf_rendered.rgba[(10 * 200 + 10) * 4..(10 * 200 + 10) * 4 + 4];
        assert!(
            corner[0] > 180 && corner[1] < 60,
            "expected red custom cover in PDF: {corner:?}"
        );
    }
}

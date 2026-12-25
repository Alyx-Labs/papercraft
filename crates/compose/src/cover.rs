//! Shared notebook cover artwork SVG definitions and flat/cropped cover rasterization.

use papercraft_doc::{EmbeddedCoverImage, NotebookCover};

/// Returns the embedded shell-free artwork SVG (`viewBox="0 0 1536 1960"`) for illustrated covers,
/// or `None` for `NoCover`. Plain tinted covers share the classic hardcover overlay.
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
        NotebookCover::StudioClassicLabel => {
            Some(include_str!("../assets/covers/studio-classic-label.svg"))
        }
        NotebookCover::StudioRibbonBand => {
            Some(include_str!("../assets/covers/studio-ribbon-band.svg"))
        }
        NotebookCover::StudioArchivalIndex => {
            Some(include_str!("../assets/covers/studio-archival-index.svg"))
        }
        NotebookCover::StudioCornerFrame => {
            Some(include_str!("../assets/covers/studio-corner-frame.svg"))
        }
        NotebookCover::StudioCompositionClassic => Some(include_str!(
            "../assets/covers/studio-composition-classic.svg"
        )),
        NotebookCover::StudioOvalCrest => {
            Some(include_str!("../assets/covers/studio-oval-crest.svg"))
        }
        NotebookCover::BindingSpiralWire => {
            Some(include_str!("../assets/covers/bindings-spiral-wire.svg"))
        }
        NotebookCover::BindingJapaneseStabBound => Some(include_str!(
            "../assets/covers/bindings-japanese-stab-bound.svg"
        )),
        NotebookCover::BindingFieldNotesKraft => Some(include_str!(
            "../assets/covers/bindings-field-notes-kraft.svg"
        )),
        NotebookCover::BindingLeatherSnapBinder => Some(include_str!(
            "../assets/covers/bindings-leather-snap-binder.svg"
        )),
        NotebookCover::BindingDieCutTabbed => {
            Some(include_str!("../assets/covers/bindings-die-cut-tabbed.svg"))
        }
        NotebookCover::SolsticeEclipse => {
            Some(include_str!("../assets/covers/solstice-eclipse.svg"))
        }
        NotebookCover::CalderMobile => Some(include_str!("../assets/covers/calder-mobile.svg")),
        NotebookCover::StainedGlass => Some(include_str!("../assets/covers/stained-glass.svg")),
        NotebookCover::MonsteraTerracotta => {
            Some(include_str!("../assets/covers/monstera-terracotta.svg"))
        }
        NotebookCover::SynthwaveHorizon => {
            Some(include_str!("../assets/covers/synthwave-horizon.svg"))
        }
        NotebookCover::KyotoTorii => Some(include_str!("../assets/covers/kyoto-torii.svg")),
        NotebookCover::LunarPhases => Some(include_str!("../assets/covers/lunar-phases.svg")),
        NotebookCover::SeigaihaIndigo => Some(include_str!("../assets/covers/seigaiha-indigo.svg")),
        NotebookCover::ArtDecoGatsby => Some(include_str!("../assets/covers/art-deco-gatsby.svg")),
        NotebookCover::KintsugiNoir => Some(include_str!("../assets/covers/kintsugi-noir.svg")),
        NotebookCover::MemphisConfetti => {
            Some(include_str!("../assets/covers/memphis-confetti.svg"))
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

/// Plain hardcovers that are tinted from `primary_color` / `spine_color` instead of carrying
/// their own full-colour artwork.
fn is_plain_tinted_cover(cover: NotebookCover) -> bool {
    matches!(
        cover,
        NotebookCover::ClassicNavy
            | NotebookCover::SageGreen
            | NotebookCover::Terracotta
            | NotebookCover::SlateGraphite
            | NotebookCover::WarmSand
            | NotebookCover::PlumStudio
            | NotebookCover::Custom { .. }
    )
}

fn extract_svg_inner(raw: &str) -> String {
    let Some(open_end) = raw.find('>') else {
        return raw.to_string();
    };
    let after_open = &raw[open_end + 1..];
    let inner = after_open
        .rfind("</svg>")
        .map_or(after_open, |idx| &after_open[..idx]);

    // The generated cloth and binding covers use `currentColor` for their base layer.
    // Preserve the root color when embedding only the artwork contents in the shell SVG.
    let root = &raw[..open_end];
    let color = root
        .split_once("style=\"")
        .and_then(|(_, style)| style.split_once('"').map(|(value, _)| value))
        .and_then(|style| {
            style.split(';').find_map(|declaration| {
                let (property, value) = declaration.split_once(':')?;
                (property.trim() == "color").then(|| value.trim())
            })
        })
        .filter(|value| !value.is_empty());
    match color {
        Some(color) => format!("<g color=\"{color}\">{inner}</g>"),
        None => inner.to_string(),
    }
}

fn build_no_cover_artwork() -> &'static str {
    "<rect width=\"1536\" height=\"1960\" fill=\"#F8FAFC\"/>\
     <rect x=\"48\" y=\"48\" width=\"1440\" height=\"1864\" rx=\"32\" fill=\"none\" stroke=\"#CBD5E1\" stroke-width=\"10\" stroke-dasharray=\"34 26\"/>\
     <line x1=\"196\" y1=\"64\" x2=\"196\" y2=\"1896\" stroke=\"#CBD5E1\" stroke-width=\"8\" stroke-dasharray=\"22 22\" opacity=\"0.65\"/>"
}

/// Returns inner SVG elements (`viewBox="0 0 1536 1960"` coordinates) for `cover`.
#[must_use]
pub fn cover_artwork_inner_svg(cover: NotebookCover) -> String {
    match cover_artwork_svg(cover) {
        Some(raw) => {
            let inner = extract_svg_inner(raw);
            if is_plain_tinted_cover(cover) {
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
                inner
            }
        }
        None => build_no_cover_artwork().to_string(),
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

    #[test]
    fn plain_tinted_covers_match_the_classic_hardcover_artwork() {
        let classic = include_str!("../assets/covers/classic-hardcover.svg");
        let mut covers = NotebookCover::ALL.to_vec();
        covers.push(NotebookCover::Custom { r: 1, g: 2, b: 3 });
        for cover in covers {
            let uses_classic = cover_artwork_svg(cover).is_some_and(|svg| svg == classic);
            assert_eq!(
                is_plain_tinted_cover(cover),
                uses_classic,
                "{cover:?} tinting and artwork selection must agree"
            );
        }
    }

    #[test]
    fn every_built_in_cover_renders_with_an_opaque_spine_column() {
        let mut covers = NotebookCover::ALL.to_vec();
        covers.push(NotebookCover::Custom {
            r: 200,
            g: 40,
            b: 40,
        });
        for cover in covers {
            if cover == NotebookCover::NoCover {
                continue;
            }
            let rgba = render_cover_page_rgba(cover, None, 192, 245).unwrap();
            let spine_px = &rgba[(122 * 192 + 4) * 4..(122 * 192 + 4) * 4 + 4];
            let face_px = &rgba[(122 * 192 + 150) * 4..(122 * 192 + 150) * 4 + 4];
            if matches!(
                cover,
                NotebookCover::BindingSpiralWire
                    | NotebookCover::BindingJapaneseStabBound
                    | NotebookCover::BindingFieldNotesKraft
            ) {
                // Specialty exposed bindings (twin-wire spiral, stab cord, saddle-stitch kraft)
                // intentionally omit the solid dark cloth spine strip.
                assert_eq!(face_px[3], 255, "{cover:?} face must be opaque");
                continue;
            }
            assert_eq!(spine_px[3], 255, "{cover:?} spine must be opaque");
            assert!(
                spine_px[..3] != face_px[..3],
                "{cover:?} spine must differ from the cover face: {spine_px:?} vs {face_px:?}"
            );
            let lum = |px: &[u8]| u32::from(px[0]) * 3 + u32::from(px[1]) * 6 + u32::from(px[2]);
            assert!(
                lum(spine_px) < 6 * 200,
                "{cover:?} spine should be a dark strip, got {spine_px:?}"
            );
        }
    }
}

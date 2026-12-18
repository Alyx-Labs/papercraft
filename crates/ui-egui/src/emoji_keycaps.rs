//! Color keycap emoji support without changing normal text font fallback.
//!
//! `epaint` chooses a cluster's face from its first character. A keycap starts
//! with an ASCII digit, `#`, or `*`, so the primary UI face would otherwise win
//! and shape the sequence without the emoji font's `ccmp` substitutions.

use std::cell::RefCell;
use std::sync::Arc;

use epaint::text::{
    FontPriority, GlyphBitmap, GlyphRasterizer, GlyphRasterizerRequest, MAX_GLYPH_SIZE,
    RasterizedGlyph,
};

const RASTERIZER_KEY: &str = "papercraft.ui_egui.emoji_keycaps";
const EMOJI_FACE: &str = "NotoColorEmoji";

thread_local! {
    // Layout can run on more than one UI worker thread. A small independent
    // font collection per thread avoids locking and keeps keycap shaping out of
    // the application's primary font fallback chains.
    static KEYCAP_FONTS: RefCell<Option<epaint::Fonts>> = const { RefCell::new(None) };
}

/// Installs the narrow keycap override while preserving all other rasterizers,
/// including the browser-backed rasterizer used by `eframe` on the web.
pub(crate) fn install(ctx: &egui::Context) {
    ctx.add_glyph_rasterizer(
        GlyphRasterizer::new(RASTERIZER_KEY, rasterize_keycap).with_priority(FontPriority::Highest),
    );
}

fn is_keycap_cluster(cluster: &str) -> bool {
    let mut chars = cluster.chars();
    let Some(base) = chars.next() else {
        return false;
    };
    if !matches!(base, '0'..='9' | '#' | '*') {
        return false;
    }

    let mut saw_variation_selector = false;
    let mut saw_keycap_mark = false;
    for ch in chars {
        match ch {
            '\u{FE0F}' if !saw_variation_selector && !saw_keycap_mark => {
                saw_variation_selector = true;
            }
            '\u{20E3}' if !saw_keycap_mark => saw_keycap_mark = true,
            _ => return false,
        }
    }
    saw_keycap_mark
}

fn dedicated_fonts() -> epaint::Fonts {
    let mut definitions = egui::FontDefinitions::empty();
    definitions.font_data.insert(
        EMOJI_FACE.to_owned(),
        Arc::new(egui::FontData::from_static(super::NOTO_COLOR_EMOJI_TTF)),
    );
    definitions
        .families
        .insert(egui::FontFamily::Proportional, vec![EMOJI_FACE.to_owned()]);
    epaint::Fonts::new(epaint::TextOptions::default(), definitions)
}

fn rasterize_keycap(request: &GlyphRasterizerRequest<'_>) -> Option<RasterizedGlyph> {
    if !is_keycap_cluster(request.cluster)
        || !request.font_size_px.is_finite()
        || request.font_size_px <= 0.0
        || request.font_size_px > MAX_GLYPH_SIZE as f32
    {
        return None;
    }

    KEYCAP_FONTS
        .try_with(|fonts| {
            let mut borrowed = fonts.try_borrow_mut().ok()?;
            let fonts = borrowed.get_or_insert_with(dedicated_fonts);
            rasterize_with_dedicated_fonts(fonts, request.cluster, request.font_size_px)
        })
        .ok()
        .flatten()
}

fn rasterize_with_dedicated_fonts(
    fonts: &mut epaint::Fonts,
    cluster: &str,
    font_size_px: f32,
) -> Option<RasterizedGlyph> {
    // The main atlas caches the resulting keycap bitmap. Advancing the auxiliary
    // pass keeps its own galley/atlas caches bounded across zoom levels.
    fonts.begin_pass(
        epaint::TextOptions::default(),
        epaint::text::ViewportKey::default(),
    );
    let galley = fonts.with_pixels_per_point(1.0).layout_no_wrap(
        cluster.to_owned(),
        egui::FontId::new(font_size_px, egui::FontFamily::Proportional),
        egui::Color32::WHITE,
    );

    // Only replace the normal layout when the emoji face shapes the complete
    // sequence into exactly one visible color glyph. Otherwise retain the
    // existing pipeline instead of drawing a partial or incorrect keycap.
    let mut visible = galley
        .rows
        .iter()
        .flat_map(|row| &row.row.glyphs)
        .filter(|glyph| !glyph.uv_rect.is_nothing());
    let glyph = visible.next()?;
    if !glyph.is_color
        || visible.next().is_some()
        || !glyph.advance_width.is_finite()
        || glyph.advance_width <= 0.0
        || !glyph.uv_rect.offset.is_finite()
    {
        return None;
    }

    let atlas = fonts.image();
    let min_x = usize::from(glyph.uv_rect.min[0]);
    let min_y = usize::from(glyph.uv_rect.min[1]);
    let max_x = usize::from(glyph.uv_rect.max[0]);
    let max_y = usize::from(glyph.uv_rect.max[1]);
    if min_x >= max_x || min_y >= max_y || max_x > atlas.size[0] || max_y > atlas.size[1] {
        return None;
    }
    let width = max_x - min_x;
    let height = max_y - min_y;
    if width > MAX_GLYPH_SIZE || height > MAX_GLYPH_SIZE {
        return None;
    }

    let mut pixels = Vec::with_capacity(width.checked_mul(height)?);
    for y in min_y..max_y {
        let row_start = y.checked_mul(atlas.size[0])?;
        for x in min_x..max_x {
            pixels.push(*atlas.pixels.get(row_start + x)?);
        }
    }

    Some(RasterizedGlyph {
        bitmap: GlyphBitmap {
            image: egui::ColorImage::new([width, height], pixels),
            // The auxiliary layout used 1 physical pixel per point.
            offset_px: glyph.uv_rect.offset,
            is_color: true,
        },
        advance_px: glyph.advance_width,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(cluster: &str) -> GlyphRasterizerRequest<'_> {
        GlyphRasterizerRequest {
            cluster,
            family: &egui::FontFamily::Proportional,
            font_size_px: 24.0,
            subpixel_offset_px: 0.0,
        }
    }

    #[test]
    fn keycap_detection_is_limited_to_unicode_keycap_sequences() {
        for valid in ["1️⃣", "1⃣", "#️⃣", "*️⃣", "0️⃣", "9️⃣"] {
            assert!(is_keycap_cluster(valid), "{valid:?}");
        }
        for invalid in ["", "1", "12", "😀", "❤️", "A️⃣", "1️⃣2️⃣", "1️⃣️", "1︎⃣", "1‍⃣", "⃣"]
        {
            assert!(!is_keycap_cluster(invalid), "{invalid:?}");
        }
    }

    #[test]
    fn every_keycap_base_rasterizes_in_color_with_the_bundled_font() {
        for base in ['#', '*', '0', '1', '2', '3', '4', '5', '6', '7', '8', '9'] {
            for cluster in [format!("{base}️⃣"), format!("{base}⃣")] {
                let rasterized = rasterize_keycap(&request(&cluster))
                    .unwrap_or_else(|| panic!("no color raster for {cluster:?}"));
                assert!(rasterized.bitmap.is_color, "{cluster:?}");
                assert!(rasterized.advance_px > 0.0, "{cluster:?}");
                assert!(!rasterized.bitmap.image.pixels.is_empty(), "{cluster:?}");
                assert!(
                    rasterized
                        .bitmap
                        .image
                        .pixels
                        .iter()
                        .any(|pixel| { pixel.r() != pixel.g() || pixel.g() != pixel.b() }),
                    "{cluster:?} must contain actual color pixels"
                );
            }
        }
    }

    #[test]
    fn ordinary_text_and_non_keycap_sequences_fall_through() {
        for cluster in ["1", "#", "*", "12", "😀", "❤️", "A️⃣", "1︎⃣"] {
            assert!(rasterize_keycap(&request(cluster)).is_none(), "{cluster:?}");
        }
    }
}

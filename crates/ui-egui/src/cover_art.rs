//! Adaptive notebook cover SVG compositor, flat Cover Page renderer, and bounded LRU caches.
//!
//! Book thumbnails render with a sharp left spine edge, rounded right outer corners, and a clean
//! white stacked-paper edge on the right — adapting smoothly to portrait, square, landscape,
//! and custom page dimensions without distorting the underlying artwork. Page 1 in the editor and
//! Pages sidebar uses the flat full-bleed renderer.

use std::collections::HashMap;

use egui::{Color32, CornerRadius, Pos2, Rect, Stroke, StrokeKind, Vec2, pos2};
use papercraft_doc::{EmbeddedCoverImage, NotebookCover};

const MAX_COVER_RASTER_PX: u32 = 384;
const MAX_COVER_CACHE_ENTRIES: usize = 128;
const MAX_COVER_CACHE_BYTES: usize = 24 * 1024 * 1024;
const CUSTOM_COVER_CACHE_CAPACITY: usize = 16;
const STALE_SCALE_GRACE_PASSES: u64 = 2;

const MAX_FLAT_COVER_ENTRIES: usize = 24;
const MAX_FLAT_COVER_BYTES: usize = 32 * 1024 * 1024;
const MAX_FLAT_CUSTOM_ENTRIES: usize = 16;
#[cfg(target_arch = "wasm32")]
const MAX_FLAT_CUSTOM_TEX_DIM: u32 = 1280;
#[cfg(not(target_arch = "wasm32"))]
const MAX_FLAT_CUSTOM_TEX_DIM: u32 = 2048;

const FLAT_COVER_ART_W: u32 = 1536;
const FLAT_COVER_ART_H: u32 = 1960;
#[cfg(target_arch = "wasm32")]
const FLAT_COVER_THUMB_MAX_DIM: u32 = 160;
#[cfg(not(target_arch = "wasm32"))]
const FLAT_COVER_THUMB_MAX_DIM: u32 = 240;
#[cfg(target_arch = "wasm32")]
const FLAT_COVER_CANVAS_MAX_DIM: u32 = 960;
#[cfg(not(target_arch = "wasm32"))]
const FLAT_COVER_CANVAS_MAX_DIM: u32 = 1280;
pub(crate) const FLAT_COVER_CANVAS_HINT: u32 = FLAT_COVER_CANVAS_MAX_DIM;

fn rgb_hex(rgb: [u8; 3]) -> String {
    format!("#{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2])
}

fn fnv1a_extend(mut hash: u64, bytes: &[u8]) -> u64 {
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

fn bytes_signature(bytes: &[u8]) -> (u64, usize) {
    let mut hash = 0xcbf29ce484222325_u64;
    hash = fnv1a_extend(hash, &bytes.len().to_le_bytes());
    let head = &bytes[..bytes.len().min(128)];
    hash = fnv1a_extend(hash, head);
    if bytes.len() > 256 {
        let mid_start = bytes.len() / 2 - 64;
        hash = fnv1a_extend(hash, &bytes[mid_start..mid_start + 128]);
    }
    if bytes.len() > 128 {
        let tail_start = bytes.len() - 128;
        hash = fnv1a_extend(hash, &bytes[tail_start..]);
    }
    (hash, bytes.len())
}

fn page_stack_depth_px(w: f32, h: f32) -> f32 {
    if w >= 12.0 && h >= 12.0 {
        (w * 0.048).clamp(2.0, 11.0)
    } else {
        0.0
    }
}

/// Returns the front cover face rectangle excluding the right-side white stacked-paper edge.
#[must_use]
pub(crate) fn cover_face_rect(cover_rect: Rect) -> Rect {
    if !cover_rect.is_positive() {
        return cover_rect;
    }
    let page_depth = page_stack_depth_px(cover_rect.width(), cover_rect.height());
    let face_right = (cover_rect.right() - page_depth).max(cover_rect.left() + 2.0);
    Rect::from_min_max(cover_rect.min, pos2(face_right, cover_rect.bottom()))
}

struct CoverShellGeom {
    w_px: u32,
    h_px: u32,
    cover_w: f32,
    h: f32,
    page_stack_svg: String,
    cover_clip_path: String,
    cover_rim_path: String,
    border_hex: String,
    border_op: f32,
    stroke_w: f32,
}

impl CoverShellGeom {
    fn new(w_px: u32, h_px: u32, border: Color32) -> Self {
        let w = w_px.max(1) as f32;
        let h = h_px.max(1) as f32;
        let show_pages = w >= 12.0 && h >= 12.0;
        let page_depth = page_stack_depth_px(w, h);
        let cover_w = (w - page_depth).max(2.0);
        let r = (cover_w.min(h) * 0.085)
            .clamp(1.5, 24.0)
            .min(cover_w * 0.42)
            .min(h * 0.42);
        let stroke_w = (w.min(h) * 0.008).clamp(0.8, 1.5);
        let inset = stroke_w * 0.5;

        let page_stack_svg = if show_pages {
            let pad_left = (cover_w * 0.14).max(1.0);
            let page_r = r.min((w - pad_left) * 0.45).min(h * 0.42);
            let right_edge = w - inset;
            let top_edge = inset;
            let bot_edge = h - inset;
            let inner_off = (page_depth * 0.45).max(1.0);
            let inner_x = (w - inner_off - inset).max(cover_w - 0.5);
            let inner_r = (page_r - inner_off * 0.5).max(1.0);
            let inner_top = top_edge + stroke_w * 1.1;
            let inner_bot = bot_edge - stroke_w * 1.1;
            format!(
                "<path d=\"M {pad_left:.2},{top_edge:.2} L {:.2},{top_edge:.2} A {page_r:.2},{page_r:.2} 0 0 1 {right_edge:.2},{:.2} L {right_edge:.2},{:.2} A {page_r:.2},{page_r:.2} 0 0 1 {:.2},{bot_edge:.2} L {pad_left:.2},{bot_edge:.2} Z\" fill=\"#FFFFFF\" stroke=\"#D1D5DB\" stroke-width=\"{stroke_w:.2}\"/>\
                 <path d=\"M {:.2},{inner_top:.2} A {inner_r:.2},{inner_r:.2} 0 0 1 {inner_x:.2},{:.2} L {inner_x:.2},{:.2} A {inner_r:.2},{inner_r:.2} 0 0 1 {:.2},{inner_bot:.2}\" fill=\"none\" stroke=\"#E5E7EB\" stroke-width=\"{stroke_w:.2}\"/>",
                right_edge - page_r,
                top_edge + page_r,
                bot_edge - page_r,
                right_edge - page_r,
                inner_x - inner_r,
                inner_top + inner_r,
                inner_bot - inner_r,
                inner_x - inner_r,
            )
        } else {
            String::new()
        };

        let c_right = (cover_w - inset).max(inset + 1.0);
        let c_top = inset;
        let c_bot = (h - inset).max(inset + 1.0);
        let c_r = r.min(c_right - inset).min((c_bot - c_top) * 0.45);
        let cover_clip_path = format!(
            "M 0,0 L {:.2},0 A {r:.2},{r:.2} 0 0 1 {cover_w:.2},{r:.2} L {cover_w:.2},{:.2} A {r:.2},{r:.2} 0 0 1 {:.2},{h:.2} L 0,{h:.2} Z",
            cover_w - r,
            h - r,
            cover_w - r,
        );
        let cover_rim_path = format!(
            "M {inset:.2},{c_top:.2} L {:.2},{c_top:.2} A {c_r:.2},{c_r:.2} 0 0 1 {c_right:.2},{:.2} L {c_right:.2},{:.2} A {c_r:.2},{c_r:.2} 0 0 1 {:.2},{c_bot:.2} L {inset:.2},{c_bot:.2} Z",
            c_right - c_r,
            c_top + c_r,
            c_bot - c_r,
            c_right - c_r,
        );

        let [br, bg, bb, ba] = border.to_srgba_unmultiplied();
        Self {
            w_px: w_px.max(1),
            h_px: h_px.max(1),
            cover_w,
            h,
            page_stack_svg,
            cover_clip_path,
            cover_rim_path,
            border_hex: rgb_hex([br, bg, bb]),
            border_op: (f32::from(ba) / 255.0).clamp(0.0, 1.0),
            stroke_w,
        }
    }
}

fn compose_no_cover_svg(w_px: u32, h_px: u32, border: Color32) -> String {
    let g = CoverShellGeom::new(w_px, h_px, border);
    let [br, bg, bb, _] = border.to_srgba_unmultiplied();
    let stroke_hex = rgb_hex([br, bg, bb]);
    let spine_x = (g.cover_w * 0.14).max(2.0);
    let dash = (g.w_px.min(g.h_px) as f32 * 0.06).clamp(3.0, 8.0);
    let gap = (dash * 0.68).clamp(2.2, 6.0);
    let rim_w = (g.stroke_w * 1.4).clamp(1.25, 2.2);
    let stack_x = (g.w_px as f32 - g.stroke_w * 0.7).max(g.cover_w + 0.5);
    let stack_r = (g.cover_w.min(g.h) * 0.085)
        .clamp(1.5, 24.0)
        .min((g.w_px as f32 - spine_x) * 0.45)
        .min(g.h * 0.42);
    let stack_top = g.stroke_w * 0.7;
    let stack_bot = (g.h - g.stroke_w * 0.7).max(stack_top + 1.0);
    let stack_path = format!(
        "M {:.2},{stack_top:.2} A {stack_r:.2},{stack_r:.2} 0 0 1 {stack_x:.2},{:.2} L {stack_x:.2},{:.2} A {stack_r:.2},{stack_r:.2} 0 0 1 {:.2},{stack_bot:.2}",
        stack_x - stack_r,
        stack_top + stack_r,
        stack_bot - stack_r,
        stack_x - stack_r,
    );
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {} {}\" width=\"{}\" height=\"{}\">\
           <path d=\"{}\" fill=\"{stroke_hex}\" fill-opacity=\"0.05\"/>\
           <path d=\"{stack_path}\" fill=\"none\" stroke=\"{stroke_hex}\" stroke-opacity=\"0.48\" stroke-width=\"{:.2}\"/>\
           <path d=\"{}\" fill=\"none\" stroke=\"{stroke_hex}\" stroke-opacity=\"0.90\" stroke-width=\"{rim_w:.2}\" stroke-dasharray=\"{dash:.2} {gap:.2}\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>\
           <line x1=\"{spine_x:.2}\" y1=\"{:.2}\" x2=\"{spine_x:.2}\" y2=\"{:.2}\" stroke=\"{stroke_hex}\" stroke-opacity=\"0.50\" stroke-width=\"{:.2}\" stroke-dasharray=\"{:.2} {:.2}\"/>\
         </svg>",
        g.w_px,
        g.h_px,
        g.w_px,
        g.h_px,
        g.cover_clip_path,
        g.stroke_w.max(1.0),
        g.cover_rim_path,
        stack_top + 2.0,
        stack_bot - 2.0,
        g.stroke_w.max(0.95),
        dash * 0.72,
        gap * 0.85,
    )
}

fn compose_multicolor_picker_svg(w_px: u32, h_px: u32, border: Color32) -> String {
    let g = CoverShellGeom::new(w_px, h_px, border);
    let inner_artwork = "<defs>\
           <linearGradient id=\"pcMeshBase\" x1=\"0\" y1=\"0\" x2=\"1\" y2=\"1\">\
             <stop offset=\"0%\" stop-color=\"#D95B96\"/>\
             <stop offset=\"100%\" stop-color=\"#3B82F6\"/>\
           </linearGradient>\
           <radialGradient id=\"pcSpotCoral\" cx=\"0.18\" cy=\"0.18\" r=\"0.56\">\
             <stop offset=\"0%\" stop-color=\"#F45D7A\" stop-opacity=\"0.92\"/>\
             <stop offset=\"100%\" stop-color=\"#F45D7A\" stop-opacity=\"0\"/>\
           </radialGradient>\
           <radialGradient id=\"pcSpotAmber\" cx=\"0.84\" cy=\"0.22\" r=\"0.58\">\
             <stop offset=\"0%\" stop-color=\"#F5A642\" stop-opacity=\"0.92\"/>\
             <stop offset=\"100%\" stop-color=\"#F5A642\" stop-opacity=\"0\"/>\
           </radialGradient>\
           <radialGradient id=\"pcSpotTeal\" cx=\"0.80\" cy=\"0.82\" r=\"0.58\">\
             <stop offset=\"0%\" stop-color=\"#2DD4BF\" stop-opacity=\"0.92\"/>\
             <stop offset=\"100%\" stop-color=\"#2DD4BF\" stop-opacity=\"0\"/>\
           </radialGradient>\
           <radialGradient id=\"pcSpotViolet\" cx=\"0.20\" cy=\"0.84\" r=\"0.58\">\
             <stop offset=\"0%\" stop-color=\"#7C5CFF\" stop-opacity=\"0.92\"/>\
             <stop offset=\"100%\" stop-color=\"#7C5CFF\" stop-opacity=\"0\"/>\
           </radialGradient>\
           <linearGradient id=\"pcRainbowSheen\" x1=\"0\" y1=\"0\" x2=\"0\" y2=\"1\">\
             <stop offset=\"0%\" stop-color=\"#FFFFFF\" stop-opacity=\"0.14\"/>\
             <stop offset=\"100%\" stop-color=\"#0F172A\" stop-opacity=\"0.12\"/>\
           </linearGradient>\
         </defs>\
         <rect width=\"1536\" height=\"1960\" fill=\"url(#pcMeshBase)\"/>\
         <rect width=\"1536\" height=\"1960\" fill=\"url(#pcSpotViolet)\"/>\
         <rect width=\"1536\" height=\"1960\" fill=\"url(#pcSpotTeal)\"/>\
         <rect width=\"1536\" height=\"1960\" fill=\"url(#pcSpotAmber)\"/>\
         <rect width=\"1536\" height=\"1960\" fill=\"url(#pcSpotCoral)\"/>\
         <rect width=\"1536\" height=\"1960\" fill=\"url(#pcRainbowSheen)\"/>\
         <rect x=\"0\" y=\"0\" width=\"210\" height=\"1960\" fill=\"#0F172A\" fill-opacity=\"0.20\"/>\
         <line x1=\"210\" y1=\"0\" x2=\"210\" y2=\"1960\" stroke=\"#0F172A\" stroke-opacity=\"0.35\" stroke-width=\"4\"/>\
         <line x1=\"216\" y1=\"0\" x2=\"216\" y2=\"1960\" stroke=\"#FFFFFF\" stroke-opacity=\"0.42\" stroke-width=\"2\"/>";
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {} {}\" width=\"{}\" height=\"{}\">\
           <defs>\
             <clipPath id=\"pcCoverClip\">\
               <path d=\"{}\"/>\
             </clipPath>\
           </defs>\
           {}\
           <g clip-path=\"url(#pcCoverClip)\">\
             <svg x=\"0\" y=\"0\" width=\"{:.2}\" height=\"{:.2}\" viewBox=\"0 0 1536 1960\" preserveAspectRatio=\"xMinYMid slice\">\
               {inner_artwork}\
             </svg>\
           </g>\
           <path d=\"{}\" fill=\"none\" stroke=\"{}\" stroke-opacity=\"{:.2}\" stroke-width=\"{:.2}\"/>\
         </svg>",
        g.w_px,
        g.h_px,
        g.w_px,
        g.h_px,
        g.cover_clip_path,
        g.page_stack_svg,
        g.cover_w,
        g.h,
        g.cover_rim_path,
        g.border_hex,
        g.border_op,
        g.stroke_w,
    )
}

/// Composes a complete adaptive SVG for `cover` at physical pixel size `[w_px, h_px]`
/// with sharp left corners, rounded right corners, and a clean right-side page stack.
pub(crate) fn compose_notebook_cover_svg(
    cover: NotebookCover,
    w_px: u32,
    h_px: u32,
    border: Color32,
) -> String {
    if cover == NotebookCover::NoCover {
        return compose_no_cover_svg(w_px, h_px, border);
    }
    let g = CoverShellGeom::new(w_px, h_px, border);
    let inner_artwork = papercraft_engine::cover_artwork_inner_svg(cover);
    let classic_base_svg = match cover {
        NotebookCover::ClassicNavy
        | NotebookCover::SageGreen
        | NotebookCover::Terracotta
        | NotebookCover::SlateGraphite
        | NotebookCover::WarmSand
        | NotebookCover::PlumStudio
        | NotebookCover::Custom { .. } => {
            let p = crate::theme::to_color32(cover.primary_color());
            let s = crate::theme::to_color32(cover.spine_color());
            format!(
                "<rect x=\"0\" y=\"0\" width=\"1536\" height=\"1960\" fill=\"#{:02X}{:02X}{:02X}\"/><rect x=\"0\" y=\"0\" width=\"160\" height=\"1960\" fill=\"#{:02X}{:02X}{:02X}\"/>",
                p.r(),
                p.g(),
                p.b(),
                s.r(),
                s.g(),
                s.b()
            )
        }
        _ => String::new(),
    };
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {} {}\" width=\"{}\" height=\"{}\">\
           <defs>\
             <clipPath id=\"pcCoverClip\">\
               <path d=\"{}\"/>\
             </clipPath>\
           </defs>\
           {}\
           <g clip-path=\"url(#pcCoverClip)\">\
             <svg x=\"0\" y=\"0\" width=\"{:.2}\" height=\"{:.2}\" viewBox=\"0 0 1536 1960\" preserveAspectRatio=\"xMinYMid slice\">\
               {classic_base_svg}{inner_artwork}\
             </svg>\
           </g>\
           <path d=\"{}\" fill=\"none\" stroke=\"{}\" stroke-opacity=\"{:.2}\" stroke-width=\"{:.2}\"/>\
         </svg>",
        g.w_px,
        g.h_px,
        g.w_px,
        g.h_px,
        g.cover_clip_path,
        g.page_stack_svg,
        g.cover_w,
        g.h,
        g.cover_rim_path,
        g.border_hex,
        g.border_op,
        g.stroke_w,
    )
}

fn load_svg_layer(svg: &str, w: u32, h: u32) -> Option<egui::ColorImage> {
    egui_extras::image::load_svg_bytes_with_size(
        svg.as_bytes(),
        egui::SizeHint::Size {
            width: w,
            height: h,
            maintain_aspect_ratio: false,
        },
        &Default::default(),
    )
    .ok()
}

fn blend_pixel_over(dst: Color32, src_unmul: [u8; 4]) -> Color32 {
    let sa = f32::from(src_unmul[3]) / 255.0;
    if sa <= 0.0 {
        return dst;
    }
    if sa >= 0.999 {
        return Color32::from_rgba_unmultiplied(src_unmul[0], src_unmul[1], src_unmul[2], 255);
    }
    let [dr, dg, db, da_u8] = dst.to_srgba_unmultiplied();
    let da = f32::from(da_u8) / 255.0;
    let out_a = sa + da * (1.0 - sa);
    if out_a <= 1e-6 {
        return Color32::TRANSPARENT;
    }
    let mix = |s: u8, d: u8| -> u8 {
        ((f32::from(s) * sa + f32::from(d) * da * (1.0 - sa)) / out_a)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    Color32::from_rgba_unmultiplied(
        mix(src_unmul[0], dr),
        mix(src_unmul[1], dg),
        mix(src_unmul[2], db),
        (out_a * 255.0).round().clamp(0.0, 255.0) as u8,
    )
}

fn rasterize_custom_cover_image(
    custom_cover: &EmbeddedCoverImage,
    sig: (u64, usize),
    size_px: [u32; 2],
    border: Color32,
) -> Option<(egui::ColorImage, String)> {
    let w = size_px[0].clamp(1, MAX_COVER_RASTER_PX);
    let h = size_px[1].clamp(1, MAX_COVER_RASTER_PX);
    let decoded = image::load_from_memory(&custom_cover.png_bytes).ok()?;
    let g = CoverShellGeom::new(w, h, border);
    let cover_w_px = (g.cover_w.ceil() as u32).clamp(1, w);
    let cropped = papercraft_engine::crop_cover_rgba_slice(&decoded.to_rgba8(), cover_w_px, h);
    if cropped.len()
        != (cover_w_px as usize)
            .saturating_mul(h as usize)
            .saturating_mul(4)
    {
        return None;
    }

    let bg_svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {w} {h}\" width=\"{w}\" height=\"{h}\">{}</svg>",
        g.page_stack_svg
    );
    let mask_svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {w} {h}\" width=\"{w}\" height=\"{h}\"><path d=\"{}\" fill=\"#FFFFFF\"/></svg>",
        g.cover_clip_path
    );
    let rim_svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {w} {h}\" width=\"{w}\" height=\"{h}\"><path d=\"{}\" fill=\"none\" stroke=\"{}\" stroke-opacity=\"{:.2}\" stroke-width=\"{:.2}\"/></svg>",
        g.cover_rim_path, g.border_hex, g.border_op, g.stroke_w
    );

    let mut out = load_svg_layer(&bg_svg, w, h)?;
    let mask = load_svg_layer(&mask_svg, w, h)?;
    let rim = load_svg_layer(&rim_svg, w, h)?;
    if out.size != [w as usize, h as usize]
        || mask.size != [w as usize, h as usize]
        || rim.size != [w as usize, h as usize]
    {
        return None;
    }

    let w_usize = w as usize;
    let cw_usize = cover_w_px as usize;
    for y in 0..h as usize {
        for x in 0..w_usize {
            let idx = y * w_usize + x;
            if x < cw_usize {
                let mask_a = mask.pixels[idx].a();
                if mask_a > 0 {
                    let s_off = (y * cw_usize + x) * 4;
                    let src = [
                        cropped[s_off],
                        cropped[s_off + 1],
                        cropped[s_off + 2],
                        ((u16::from(cropped[s_off + 3]) * u16::from(mask_a) + 127) / 255) as u8,
                    ];
                    out.pixels[idx] = blend_pixel_over(out.pixels[idx], src);
                }
            }
            let rim_px = rim.pixels[idx];
            if rim_px.a() > 0 {
                out.pixels[idx] = blend_pixel_over(out.pixels[idx], rim_px.to_srgba_unmultiplied());
            }
        }
    }

    let [br, bg, bb, ba] = border.to_srgba_unmultiplied();
    let name = format!(
        "papercraft-custom-cover-{:016x}-{}-{w}x{h}-{br:02x}{bg:02x}{bb:02x}{ba:02x}",
        sig.0, sig.1
    );
    Some((out, name))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum CoverCacheVariant {
    Cover(NotebookCover),
    MulticolorPicker,
}

impl CoverCacheVariant {
    const fn is_custom_cover(self) -> bool {
        matches!(self, Self::Cover(c) if c.is_custom())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct CoverCacheKey {
    variant: CoverCacheVariant,
    custom_sig: Option<(u64, usize)>,
    size_px: [u32; 2],
    border_rgba: [u8; 4],
}

#[derive(Clone)]
struct CoverCacheEntry {
    texture: egui::TextureHandle,
    byte_size: usize,
    last_used_pass: u64,
    last_used_seq: u64,
    last_used_ppp_milli: u32,
}

#[derive(Clone, Default)]
struct CoverTextureCache {
    entries: HashMap<CoverCacheKey, CoverCacheEntry>,
    total_bytes: usize,
    use_seq: u64,
    active_ppp_milli: u32,
}

impl CoverTextureCache {
    fn remove_key(&mut self, key: &CoverCacheKey) {
        if let Some(removed) = self.entries.remove(key) {
            self.total_bytes = self.total_bytes.saturating_sub(removed.byte_size);
        }
    }

    fn touch(&mut self, key: CoverCacheKey, current_pass: u64, current_ppp_milli: u32) -> bool {
        self.use_seq = self.use_seq.saturating_add(1);
        self.active_ppp_milli = current_ppp_milli;
        if let Some(entry) = self.entries.get_mut(&key) {
            entry.last_used_pass = current_pass;
            entry.last_used_seq = self.use_seq;
            entry.last_used_ppp_milli = current_ppp_milli;
            true
        } else {
            false
        }
    }

    fn evict_stale_scales(&mut self, current_pass: u64, current_ppp_milli: u32) {
        let stale: Vec<CoverCacheKey> = self
            .entries
            .iter()
            .filter(|(_, entry)| {
                entry.last_used_ppp_milli != current_ppp_milli
                    && current_pass.saturating_sub(entry.last_used_pass) >= STALE_SCALE_GRACE_PASSES
            })
            .map(|(k, _)| *k)
            .collect();
        for key in stale {
            self.remove_key(&key);
        }
    }

    fn evict_excess_custom(&mut self, keep_key: CoverCacheKey) {
        let mut custom_keys: Vec<(u64, CoverCacheKey)> = self
            .entries
            .iter()
            .filter(|(k, _)| k.variant.is_custom_cover() || k.custom_sig.is_some())
            .map(|(k, entry)| (entry.last_used_seq, *k))
            .collect();
        if custom_keys.len() <= CUSTOM_COVER_CACHE_CAPACITY {
            return;
        }
        custom_keys.sort_by_key(|(seq, _)| *seq);
        let mut excess = custom_keys.len() - CUSTOM_COVER_CACHE_CAPACITY;
        for (_, key) in custom_keys {
            if excess == 0 {
                break;
            }
            if key == keep_key {
                continue;
            }
            self.remove_key(&key);
            excess -= 1;
        }
    }

    fn enforce_budget(&mut self, keep_key: CoverCacheKey, current_pass: u64) {
        while self.entries.len() > MAX_COVER_CACHE_ENTRIES
            || self.total_bytes > MAX_COVER_CACHE_BYTES
        {
            let victim = self
                .entries
                .iter()
                .filter(|(k, _)| **k != keep_key)
                .min_by_key(|(_, entry)| {
                    (entry.last_used_pass >= current_pass, entry.last_used_seq)
                })
                .map(|(k, _)| *k);
            let Some(victim) = victim else {
                break;
            };
            self.remove_key(&victim);
        }
    }

    fn insert(
        &mut self,
        key: CoverCacheKey,
        texture: egui::TextureHandle,
        byte_size: usize,
        current_pass: u64,
        current_ppp_milli: u32,
    ) {
        self.use_seq = self.use_seq.saturating_add(1);
        self.active_ppp_milli = current_ppp_milli;
        if let Some(prev) = self.entries.insert(
            key,
            CoverCacheEntry {
                texture,
                byte_size,
                last_used_pass: current_pass,
                last_used_seq: self.use_seq,
                last_used_ppp_milli: current_ppp_milli,
            },
        ) {
            self.total_bytes = self.total_bytes.saturating_sub(prev.byte_size);
        }
        self.total_bytes = self.total_bytes.saturating_add(byte_size);

        if key.variant.is_custom_cover() || key.custom_sig.is_some() {
            self.evict_excess_custom(key);
        }
        self.enforce_budget(key, current_pass);
    }
}

fn cover_cache_id() -> egui::Id {
    egui::Id::unique("papercraft-notebook-cover-cache")
}

fn ppp_to_milli(ppp: f32) -> u32 {
    if ppp.is_finite() && ppp > 0.0 {
        (ppp * 1000.0).round().clamp(1.0, u32::MAX as f32) as u32
    } else {
        1000
    }
}

fn rasterize_cover_svg(
    cover: NotebookCover,
    size_px: [u32; 2],
    border: Color32,
) -> Option<(egui::ColorImage, String)> {
    let w = size_px[0].clamp(1, MAX_COVER_RASTER_PX);
    let h = size_px[1].clamp(1, MAX_COVER_RASTER_PX);
    let svg = compose_notebook_cover_svg(cover, w, h, border);
    let [br, bg, bb, ba] = border.to_srgba_unmultiplied();
    let name = format!(
        "papercraft-cover-{}-{w}x{h}-{br:02x}{bg:02x}{bb:02x}{ba:02x}",
        cover.display_label()
    );
    match egui_extras::image::load_svg_bytes_with_size(
        svg.as_bytes(),
        egui::SizeHint::Size {
            width: w,
            height: h,
            maintain_aspect_ratio: false,
        },
        &Default::default(),
    ) {
        Ok(image) => Some((image, name)),
        Err(error) => {
            log::warn!("Could not rasterize notebook cover {cover:?} ({w}x{h}): {error}");
            None
        }
    }
}

fn rasterize_multicolor_picker_svg(
    size_px: [u32; 2],
    border: Color32,
) -> Option<(egui::ColorImage, String)> {
    let w = size_px[0].clamp(1, MAX_COVER_RASTER_PX);
    let h = size_px[1].clamp(1, MAX_COVER_RASTER_PX);
    let svg = compose_multicolor_picker_svg(w, h, border);
    let [br, bg, bb, ba] = border.to_srgba_unmultiplied();
    let name =
        format!("papercraft-cover-multicolor-picker-{w}x{h}-{br:02x}{bg:02x}{bb:02x}{ba:02x}");
    egui_extras::image::load_svg_bytes_with_size(
        svg.as_bytes(),
        egui::SizeHint::Size {
            width: w,
            height: h,
            maintain_aspect_ratio: false,
        },
        &Default::default(),
    )
    .ok()
    .map(|image| (image, name))
}

fn cover_texture(
    ctx: &egui::Context,
    cover: NotebookCover,
    custom_cover: Option<&EmbeddedCoverImage>,
    size_px: [u32; 2],
    border: Color32,
    ppp: f32,
) -> Option<egui::TextureHandle> {
    let clean_custom = custom_cover.and_then(EmbeddedCoverImage::sanitized);
    let custom_sig = clean_custom
        .as_ref()
        .map(|cov| bytes_signature(&cov.png_bytes));
    let key = CoverCacheKey {
        variant: CoverCacheVariant::Cover(cover),
        custom_sig,
        size_px,
        border_rgba: border.to_srgba_unmultiplied(),
    };
    let current_pass = ctx.cumulative_pass_nr();
    let current_ppp_milli = ppp_to_milli(ppp);

    let cached = ctx.data_mut(|d| {
        let cache = d.get_temp_mut_or_default::<CoverTextureCache>(cover_cache_id());
        if cache.active_ppp_milli != current_ppp_milli {
            cache.evict_stale_scales(current_pass, current_ppp_milli);
        }
        if cache.touch(key, current_pass, current_ppp_milli) {
            cache.entries.get(&key).map(|e| e.texture.clone())
        } else {
            None
        }
    });
    if cached.is_some() {
        return cached;
    }

    let (image, tex_name) = match (clean_custom.as_ref(), custom_sig) {
        (Some(cov), Some(sig)) => rasterize_custom_cover_image(cov, sig, size_px, border)
            .or_else(|| rasterize_cover_svg(cover, size_px, border))?,
        _ => rasterize_cover_svg(cover, size_px, border)?,
    };
    let byte_size = image.size[0]
        .saturating_mul(image.size[1])
        .saturating_mul(4);
    let texture = ctx.load_texture(tex_name, image, egui::TextureOptions::LINEAR);
    ctx.data_mut(|d| {
        let cache = d.get_temp_mut_or_default::<CoverTextureCache>(cover_cache_id());
        cache.insert(
            key,
            texture.clone(),
            byte_size,
            current_pass,
            current_ppp_milli,
        );
    });
    Some(texture)
}

fn multicolor_picker_texture(
    ctx: &egui::Context,
    size_px: [u32; 2],
    border: Color32,
    ppp: f32,
) -> Option<egui::TextureHandle> {
    let key = CoverCacheKey {
        variant: CoverCacheVariant::MulticolorPicker,
        custom_sig: None,
        size_px,
        border_rgba: border.to_srgba_unmultiplied(),
    };
    let current_pass = ctx.cumulative_pass_nr();
    let current_ppp_milli = ppp_to_milli(ppp);
    let cached = ctx.data_mut(|d| {
        let cache = d.get_temp_mut_or_default::<CoverTextureCache>(cover_cache_id());
        if cache.active_ppp_milli != current_ppp_milli {
            cache.evict_stale_scales(current_pass, current_ppp_milli);
        }
        if cache.touch(key, current_pass, current_ppp_milli) {
            cache.entries.get(&key).map(|e| e.texture.clone())
        } else {
            None
        }
    });
    if cached.is_some() {
        return cached;
    }
    let (image, tex_name) = rasterize_multicolor_picker_svg(size_px, border)?;
    let byte_size = image.size[0]
        .saturating_mul(image.size[1])
        .saturating_mul(4);
    let texture = ctx.load_texture(tex_name, image, egui::TextureOptions::LINEAR);
    ctx.data_mut(|d| {
        let cache = d.get_temp_mut_or_default::<CoverTextureCache>(cover_cache_id());
        cache.insert(
            key,
            texture.clone(),
            byte_size,
            current_pass,
            current_ppp_milli,
        );
    });
    Some(texture)
}

/// Paints the multicolor gradient notebook book card representing Custom Color in the Cover gallery.
pub(crate) fn paint_custom_color_cover_card(p: &egui::Painter, rect: Rect, border: Color32) {
    if !rect.is_positive() {
        return;
    }
    let ppp = p.pixels_per_point();
    let Some(mut placement) = crate::icons::snap_icon_rect_to_pixels(rect, ppp) else {
        return;
    };
    let max_px = placement.raster_px[0].max(placement.raster_px[1]);
    if max_px > MAX_COVER_RASTER_PX {
        let scale = MAX_COVER_RASTER_PX as f32 / max_px as f32;
        placement.raster_px = [
            ((placement.raster_px[0] as f32 * scale).round() as u32).clamp(1, MAX_COVER_RASTER_PX),
            ((placement.raster_px[1] as f32 * scale).round() as u32).clamp(1, MAX_COVER_RASTER_PX),
        ];
    }
    if let Some(texture) = multicolor_picker_texture(p.ctx(), placement.raster_px, border, ppp) {
        p.image(
            texture.id(),
            placement.paint_rect,
            Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
            Color32::WHITE,
        );
    } else {
        paint_notebook_cover_fallback(p, rect, NotebookCover::custom_rgb(0xEC, 0x48, 0x99), border);
    }
}

fn paint_notebook_cover_fallback(
    p: &egui::Painter,
    rect: Rect,
    cover: NotebookCover,
    border: Color32,
) {
    let show_pages = rect.width() >= 12.0 && rect.height() >= 12.0;
    let page_depth = if show_pages {
        (rect.width() * 0.048).clamp(2.0, 6.0)
    } else {
        0.0
    };
    let cover_w = (rect.width() - page_depth).max(2.0);
    let r = (cover_w.min(rect.height()) * 0.085)
        .clamp(1.0, 12.0)
        .round() as u8;
    let radius = CornerRadius {
        nw: 0,
        sw: 0,
        ne: r,
        se: r,
    };
    if show_pages {
        let page_rect =
            Rect::from_min_max(pos2(rect.left() + cover_w * 0.14, rect.top()), rect.max);
        p.rect_filled(page_rect, radius, Color32::WHITE);
        p.rect_stroke(
            page_rect,
            radius,
            Stroke::new(1.0, Color32::from_rgb(0xD1, 0xD5, 0xDB)),
            StrokeKind::Inside,
        );
    }
    let cover_rect = Rect::from_min_size(rect.min, Vec2::new(cover_w, rect.height()));
    if cover == NotebookCover::NoCover {
        p.rect_filled(cover_rect, radius, border.gamma_multiply(0.05));
        p.rect_stroke(
            cover_rect,
            radius,
            Stroke::new(1.25, border.gamma_multiply(0.85)),
            StrokeKind::Inside,
        );
        return;
    }
    let primary = crate::theme::to_color32(cover.primary_color());
    let spine = crate::theme::to_color32(cover.spine_color());
    p.rect_filled(cover_rect, radius, primary);
    let spine_w = (cover_w * 0.12).clamp(2.0, 12.0);
    p.rect_filled(
        Rect::from_min_size(cover_rect.min, Vec2::new(spine_w, cover_rect.height())),
        CornerRadius::ZERO,
        spine,
    );
    p.rect_stroke(
        cover_rect,
        radius,
        Stroke::new(1.0, border),
        StrokeKind::Inside,
    );
}

/// Paints a notebook cover (built-in preset, custom RGB, or uploaded custom image) using the
/// clean sharp-left / rounded-right + right-page-stack silhouette at exact `1:1` physical pixels.
pub(crate) fn paint_notebook_cover_with_custom(
    p: &egui::Painter,
    rect: Rect,
    cover: NotebookCover,
    custom_cover: Option<&EmbeddedCoverImage>,
    border: Color32,
) {
    if !rect.is_positive() {
        return;
    }
    let ppp = p.pixels_per_point();
    let Some(mut placement) = crate::icons::snap_icon_rect_to_pixels(rect, ppp) else {
        return;
    };
    let max_px = placement.raster_px[0].max(placement.raster_px[1]);
    if max_px > MAX_COVER_RASTER_PX {
        let scale = MAX_COVER_RASTER_PX as f32 / max_px as f32;
        placement.raster_px = [
            ((placement.raster_px[0] as f32 * scale).round() as u32).clamp(1, MAX_COVER_RASTER_PX),
            ((placement.raster_px[1] as f32 * scale).round() as u32).clamp(1, MAX_COVER_RASTER_PX),
        ];
    }
    if let Some(texture) = cover_texture(
        p.ctx(),
        cover,
        custom_cover,
        placement.raster_px,
        border,
        ppp,
    ) {
        p.image(
            texture.id(),
            placement.paint_rect,
            Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
            Color32::WHITE,
        );
    } else {
        paint_notebook_cover_fallback(p, rect, cover, border);
    }
}

/// Paints a built-in or custom RGB notebook cover silhouette.
pub(crate) fn paint_notebook_cover(
    p: &egui::Painter,
    rect: Rect,
    cover: NotebookCover,
    border: Color32,
) {
    paint_notebook_cover_with_custom(p, rect, cover, None, border);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct FlatCoverKey {
    cover: NotebookCover,
    size_px: [u32; 2],
}

#[derive(Clone)]
struct FlatTexEntry {
    texture: egui::TextureHandle,
    byte_size: usize,
    last_used_seq: u64,
}

#[derive(Clone, Default)]
struct FlatCoverCache {
    entries: HashMap<FlatCoverKey, FlatTexEntry>,
    total_bytes: usize,
    seq: u64,
}

impl FlatCoverCache {
    fn get_or_insert(
        ctx: &egui::Context,
        cover: NotebookCover,
        size_px: [u32; 2],
    ) -> Option<egui::TextureHandle> {
        let id = egui::Id::unique("papercraft-flat-cover-cache");
        let key = FlatCoverKey { cover, size_px };
        let hit = ctx.data_mut(|d| {
            let cache = d.get_temp_mut_or_default::<Self>(id);
            cache.seq = cache.seq.saturating_add(1);
            let seq = cache.seq;
            if let Some(entry) = cache.entries.get_mut(&key) {
                entry.last_used_seq = seq;
                Some(entry.texture.clone())
            } else {
                None
            }
        });
        if hit.is_some() {
            return hit;
        }
        let svg = papercraft_engine::compose_flat_cover_page_svg(cover, size_px[0], size_px[1]);
        let image = load_svg_layer(&svg, size_px[0], size_px[1])?;
        let byte_size = image.size[0]
            .saturating_mul(image.size[1])
            .saturating_mul(4);
        let tex_name = format!(
            "papercraft-flat-cover-{}-{}x{}",
            cover.display_label(),
            size_px[0],
            size_px[1]
        );
        let texture = ctx.load_texture(tex_name, image, egui::TextureOptions::LINEAR);
        ctx.data_mut(|d| {
            let cache = d.get_temp_mut_or_default::<Self>(id);
            cache.seq = cache.seq.saturating_add(1);
            let seq = cache.seq;
            if let Some(prev) = cache.entries.insert(
                key,
                FlatTexEntry {
                    texture: texture.clone(),
                    byte_size,
                    last_used_seq: seq,
                },
            ) {
                cache.total_bytes = cache.total_bytes.saturating_sub(prev.byte_size);
            }
            cache.total_bytes = cache.total_bytes.saturating_add(byte_size);
            while cache.entries.len() > MAX_FLAT_COVER_ENTRIES
                || cache.total_bytes > MAX_FLAT_COVER_BYTES
            {
                let victim = cache
                    .entries
                    .iter()
                    .filter(|(k, _)| **k != key)
                    .min_by_key(|(_, e)| e.last_used_seq)
                    .map(|(k, _)| *k);
                let Some(victim) = victim else {
                    break;
                };
                if let Some(removed) = cache.entries.remove(&victim) {
                    cache.total_bytes = cache.total_bytes.saturating_sub(removed.byte_size);
                }
            }
        });
        Some(texture)
    }
}

#[derive(Clone, Default)]
struct FlatCustomCoverCache {
    entries: HashMap<(u64, usize), FlatTexEntry>,
    total_bytes: usize,
    seq: u64,
}

impl FlatCustomCoverCache {
    fn get_or_insert(
        ctx: &egui::Context,
        custom_cover: &EmbeddedCoverImage,
    ) -> Option<egui::TextureHandle> {
        let id = egui::Id::unique("papercraft-flat-custom-cover-cache");
        let sig = bytes_signature(&custom_cover.png_bytes);
        let hit = ctx.data_mut(|d| {
            let cache = d.get_temp_mut_or_default::<Self>(id);
            cache.seq = cache.seq.saturating_add(1);
            let seq = cache.seq;
            if let Some(entry) = cache.entries.get_mut(&sig) {
                entry.last_used_seq = seq;
                Some(entry.texture.clone())
            } else {
                None
            }
        });
        if hit.is_some() {
            return hit;
        }
        let decoded = image::load_from_memory(&custom_cover.png_bytes).ok()?;
        let mut rgba = decoded.to_rgba8();
        let (sw, sh) = (rgba.width(), rgba.height());
        if sw == 0 || sh == 0 {
            return None;
        }
        let max_side = sw.max(sh);
        if max_side > MAX_FLAT_CUSTOM_TEX_DIM {
            let scale = MAX_FLAT_CUSTOM_TEX_DIM as f64 / f64::from(max_side);
            let tw = (f64::from(sw) * scale)
                .round()
                .clamp(1.0, f64::from(MAX_FLAT_CUSTOM_TEX_DIM)) as u32;
            let th = (f64::from(sh) * scale)
                .round()
                .clamp(1.0, f64::from(MAX_FLAT_CUSTOM_TEX_DIM)) as u32;
            rgba = image::imageops::resize(&rgba, tw, th, image::imageops::FilterType::Triangle);
        }
        let (tw, th) = (rgba.width(), rgba.height());
        let byte_size = rgba.as_raw().len();
        let color_image =
            egui::ColorImage::from_rgba_unmultiplied([tw as usize, th as usize], rgba.as_raw());
        let tex_name = format!("papercraft-flat-custom-cover-{:016x}-{}", sig.0, sig.1);
        let texture = ctx.load_texture(tex_name, color_image, egui::TextureOptions::LINEAR);
        ctx.data_mut(|d| {
            let cache = d.get_temp_mut_or_default::<Self>(id);
            cache.seq = cache.seq.saturating_add(1);
            let seq = cache.seq;
            if let Some(prev) = cache.entries.insert(
                sig,
                FlatTexEntry {
                    texture: texture.clone(),
                    byte_size,
                    last_used_seq: seq,
                },
            ) {
                cache.total_bytes = cache.total_bytes.saturating_sub(prev.byte_size);
            }
            cache.total_bytes = cache.total_bytes.saturating_add(byte_size);
            while cache.entries.len() > MAX_FLAT_CUSTOM_ENTRIES
                || cache.total_bytes > MAX_FLAT_COVER_BYTES
            {
                let victim = cache
                    .entries
                    .iter()
                    .filter(|(k, _)| **k != sig)
                    .min_by_key(|(_, e)| e.last_used_seq)
                    .map(|(k, _)| *k);
                let Some(victim) = victim else {
                    break;
                };
                if let Some(removed) = cache.entries.remove(&victim) {
                    cache.total_bytes = cache.total_bytes.saturating_sub(removed.byte_size);
                }
            }
        });
        Some(texture)
    }
}

fn slice_uv_rect(tex_size: [usize; 2], target_rect: Rect) -> Rect {
    let tw = tex_size[0].max(1) as f32;
    let th = tex_size[1].max(1) as f32;
    let rw = target_rect.width().max(1.0);
    let rh = target_rect.height().max(1.0);
    let tex_aspect = tw / th;
    let dst_aspect = rw / rh;
    if !tex_aspect.is_finite() || !dst_aspect.is_finite() || tex_aspect <= 0.0 || dst_aspect <= 0.0
    {
        return Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
    }
    if tex_aspect > dst_aspect {
        let frac = (dst_aspect / tex_aspect).clamp(0.01, 1.0);
        let pad = (1.0 - frac) * 0.5;
        Rect::from_min_max(pos2(pad, 0.0), pos2(1.0 - pad, 1.0))
    } else {
        let frac = (tex_aspect / dst_aspect).clamp(0.01, 1.0);
        let pad = (1.0 - frac) * 0.5;
        Rect::from_min_max(pos2(0.0, pad), pos2(1.0, 1.0 - pad))
    }
}

fn canonical_flat_cover_size(max_dim: u32) -> [u32; 2] {
    let cap = if max_dim <= 320 {
        FLAT_COVER_THUMB_MAX_DIM
    } else {
        FLAT_COVER_CANVAS_MAX_DIM
    };
    let w_px = ((cap as f32 * FLAT_COVER_ART_W as f32) / FLAT_COVER_ART_H as f32)
        .round()
        .clamp(16.0, cap as f32) as u32;
    [w_px, cap]
}

fn slice_uv_rect_left_aligned(tex_size: [usize; 2], target_rect: Rect) -> Rect {
    let tw = tex_size[0].max(1) as f32;
    let th = tex_size[1].max(1) as f32;
    let rw = target_rect.width().max(1.0);
    let rh = target_rect.height().max(1.0);
    let tex_aspect = tw / th;
    let dst_aspect = rw / rh;
    if !tex_aspect.is_finite() || !dst_aspect.is_finite() || tex_aspect <= 0.0 || dst_aspect <= 0.0
    {
        return Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
    }
    if tex_aspect > dst_aspect {
        let frac = (dst_aspect / tex_aspect).clamp(0.01, 1.0);
        Rect::from_min_max(Pos2::ZERO, pos2(frac, 1.0))
    } else {
        let frac = (tex_aspect / dst_aspect).clamp(0.01, 1.0);
        let pad = (1.0 - frac) * 0.5;
        Rect::from_min_max(pos2(0.0, pad), pos2(1.0, 1.0 - pad))
    }
}

/// Paints a flat full-bleed notebook Cover Page onto `rect` (used by the Editor canvas) using
/// a canonical zoom-invariant GPU texture sliced on the GPU, with sharp borderless edges.
pub(crate) fn paint_flat_cover_page(
    ctx: &egui::Context,
    p: &egui::Painter,
    rect: Rect,
    cover: NotebookCover,
    custom_cover: Option<&EmbeddedCoverImage>,
    max_dim: u32,
) {
    paint_flat_cover_page_rounded(ctx, p, rect, cover, custom_cover, max_dim, 0.0);
}

/// Paints a flat notebook Cover Page clipped to uniform circular corner `radius` (used by
/// thumbnail previews; pass `0.0` for sharp canvas sheets).
pub(crate) fn paint_flat_cover_page_rounded(
    ctx: &egui::Context,
    p: &egui::Painter,
    rect: Rect,
    cover: NotebookCover,
    custom_cover: Option<&EmbeddedCoverImage>,
    max_dim: u32,
    radius: f32,
) {
    if !rect.is_positive() {
        return;
    }
    let clip = p.clip_rect().intersect(rect.expand(0.5));
    if !clip.is_positive() {
        return;
    }
    let radii = [radius; 4];
    let paint_tex = |tex_id: egui::TextureId, uv: Rect| {
        let uvs = [
            uv.left_top(),
            uv.right_top(),
            uv.right_bottom(),
            uv.left_bottom(),
        ];
        let clipped = p.with_clip_rect(if radius <= 0.25 {
            p.clip_rect().intersect(rect)
        } else {
            clip
        });
        crate::squircle::paint_rounded_textured_quad(&clipped, rect, tex_id, uvs, radii);
    };
    if let Some(cov) = custom_cover.and_then(EmbeddedCoverImage::sanitized)
        && let Some(tex) = FlatCustomCoverCache::get_or_insert(ctx, &cov)
    {
        paint_tex(tex.id(), slice_uv_rect(tex.size(), rect));
        return;
    }
    let size_px = canonical_flat_cover_size(max_dim);
    if let Some(tex) = FlatCoverCache::get_or_insert(ctx, cover, size_px) {
        paint_tex(tex.id(), slice_uv_rect_left_aligned(tex.size(), rect));
    } else if radius <= 0.25 {
        p.with_clip_rect(p.clip_rect().intersect(rect)).rect_filled(
            rect,
            CornerRadius::ZERO,
            crate::theme::to_color32(cover.primary_color()),
        );
    } else {
        crate::squircle::paint_rounded_rect_filled(
            &p.with_clip_rect(clip),
            rect,
            radii,
            crate::theme::to_color32(cover.primary_color()),
        );
    }
}

/// Computes an aspect-ratio-adaptive notebook cover rectangle inside `bounds` matching
/// `page_dims` (`(width, height)`). When `anchor_bottom` is `true` (Home grid shelf),
/// notebooks share an equalized perceptual area and align along the same bottom baseline.
pub(crate) fn adaptive_notebook_cover_rect(
    bounds: Rect,
    page_dims: (u32, u32),
    anchor_bottom: bool,
    hover_lift: f32,
) -> Rect {
    let aspect = (page_dims.0.max(1) as f32 / page_dims.1.max(1) as f32).clamp(0.52, 1.85);
    if anchor_bottom {
        let max_h = (bounds.height() - 10.0)
            .clamp(96.0, 148.0)
            .min(bounds.height().max(1.0));
        let max_w = (bounds.width() - 24.0)
            .clamp(72.0, 178.0)
            .min(bounds.width().max(1.0));
        let ref_area = max_h * (max_h * 0.78);
        let mut h = (ref_area / aspect).sqrt().min(max_h);
        let mut w = h * aspect;
        if w > max_w {
            w = max_w;
            h = (w / aspect).min(max_h);
        }
        let w = w.round().clamp(16.0_f32.min(max_w), max_w);
        let h = h.round().clamp(16.0_f32.min(max_h), max_h);
        let bottom_y = bounds.bottom() - 4.0 - hover_lift;
        Rect::from_min_size(
            pos2((bounds.center().x - w * 0.5).round(), bottom_y - h),
            Vec2::new(w, h),
        )
    } else {
        let cw = bounds.width().max(1.0);
        let ch = bounds.height().max(1.0);
        let scale = (cw / aspect).min(ch);
        let min_side = 14.0_f32.min(cw.min(ch));
        let w = (aspect * scale).clamp(min_side, cw);
        let h = scale.clamp(min_side, ch);
        Rect::from_center_size(bounds.center(), Vec2::new(w, h))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn all_covers_rasterize_with_sharp_left_rounded_right_and_page_stack() {
        let border = Color32::from_rgb(0xD1, 0xD5, 0xDB);
        let sizes = [[120, 154], [136, 136], [176, 100]];
        let mut samples = NotebookCover::ALL.to_vec();
        samples.push(NotebookCover::custom_rgb(0x2A, 0x78, 0xB4));

        for cover in samples {
            for [w, h] in sizes {
                let (img, _) = rasterize_cover_svg(cover, [w, h], border)
                    .unwrap_or_else(|| panic!("cover {cover:?} failed to rasterize at {w}x{h}"));
                assert_eq!(img.size, [w as usize, h as usize]);

                let outer_top_right = img[(w as usize - 1, 0)];
                assert!(
                    outer_top_right.a() < 64,
                    "cover {cover:?} at {w}x{h} must have rounded top-right corner, got {outer_top_right:?}"
                );

                if cover == NotebookCover::NoCover {
                    let center = img[(w as usize / 2, h as usize / 2)];
                    assert!(
                        center.a() < 64,
                        "NoCover at {w}x{h} must stay hollow/transparent inside, got {center:?}"
                    );
                    let has_outline_px = (0..w as usize).any(|x| img[(x, 1)].a() > 80)
                        || (0..h as usize).any(|y| img[(1, y)].a() > 80);
                    assert!(
                        has_outline_px,
                        "NoCover at {w}x{h} must paint a visible dashed outline"
                    );
                    continue;
                }

                if cover == NotebookCover::BindingSpiralWire {
                    // Twin-wire spiral binding leaves the left edge transparent between coils.
                    let face = img[(w as usize * 3 / 4, h as usize / 2)];
                    assert!(
                        face.a() > 220,
                        "cover {cover:?} at {w}x{h} must have opaque cover face, got {face:?}"
                    );
                } else {
                    let top_left = img[(1, 1)];
                    assert!(
                        top_left.a() > 220,
                        "cover {cover:?} at {w}x{h} must have sharp opaque top-left corner, got {top_left:?}"
                    );
                }

                let page_edge = img[(w as usize - 3, h as usize / 2)];
                assert!(
                    page_edge.a() > 200
                        && page_edge.r() > 210
                        && page_edge.g() > 210
                        && page_edge.b() > 210,
                    "cover {cover:?} at {w}x{h} must show white stacked page edge on right, got {page_edge:?}"
                );
            }
        }

        // Multicolor Custom Color picker card uses the same book silhouette with a gradient fill.
        for [w, h] in sizes {
            let (img, _) = rasterize_multicolor_picker_svg([w, h], border)
                .expect("multicolor picker card rasterizes");
            assert_eq!(img.size, [w as usize, h as usize]);
            assert!(img[(1, 1)].a() > 220);
            assert!(img[(w as usize - 1, 0)].a() < 64);
            assert_ne!(
                img[(w as usize / 4, h as usize / 4)],
                img[(w as usize * 3 / 5, h as usize * 3 / 4)]
            );
        }
    }

    #[test]
    fn custom_cover_image_rasterizes_with_matching_silhouette_and_flat_cache() {
        let png = papercraft_raster::png_encode(4, 4, &[210, 35, 35, 255].repeat(16)).unwrap();
        let cov = EmbeddedCoverImage {
            id: "cov_1".to_string(),
            name: "Red Print".to_string(),
            png_bytes: Arc::new(png),
        };
        let border = Color32::from_rgb(0xD1, 0xD5, 0xDB);
        let sig = bytes_signature(&cov.png_bytes);
        let (img, _) = rasterize_custom_cover_image(&cov, sig, [120, 154], border)
            .expect("custom cover silhouette rasterizes");
        assert_eq!(img.size, [120, 154]);
        let tl = img[(1, 1)];
        assert!(tl.a() > 220 && tl.r() > 170 && tl.g() < 80);
        assert!(img[(119, 0)].a() < 64);
        let page_edge = img[(117, 77)];
        assert!(page_edge.a() > 200 && page_edge.r() > 210 && page_edge.g() > 210);

        let full = Rect::from_min_size(Pos2::ZERO, Vec2::new(120.0, 154.0));
        let face = cover_face_rect(full);
        assert!(face.width() < full.width() && face.left() == full.left());

        let ctx = egui::Context::default();
        assert!(
            FlatCoverCache::get_or_insert(&ctx, NotebookCover::RisographArch, [120, 154]).is_some()
        );
        assert!(FlatCustomCoverCache::get_or_insert(&ctx, &cov).is_some());
    }

    #[test]
    fn adaptive_cover_rect_reflects_portrait_square_and_landscape_dimensions() {
        let bounds = Rect::from_min_size(Pos2::ZERO, Vec2::new(220.0, 160.0));
        let portrait = adaptive_notebook_cover_rect(bounds, (1200, 1600), true, 0.0);
        let square = adaptive_notebook_cover_rect(bounds, (1400, 1400), true, 0.0);
        let landscape = adaptive_notebook_cover_rect(bounds, (1920, 1080), true, 0.0);

        assert!(portrait.height() > portrait.width());
        assert!((square.width() - square.height()).abs() <= 2.0);
        assert!(landscape.width() > landscape.height());

        assert!((portrait.bottom() - square.bottom()).abs() <= 0.5);
        assert!((square.bottom() - landscape.bottom()).abs() <= 0.5);
    }

    #[test]
    fn custom_cover_cache_evicts_excess_variants() {
        let ctx = egui::Context::default();
        let border = Color32::from_rgb(0xD1, 0xD5, 0xDB);
        for i in 0_u8..24 {
            let cover = NotebookCover::custom_rgb(10 + i.saturating_mul(9), 80, 220 - i * 6);
            let _ = cover_texture(&ctx, cover, None, [96, 124], border, 1.0);
        }
        let custom_count = ctx.data(|d| {
            d.get_temp::<CoverTextureCache>(cover_cache_id())
                .map_or(0, |c| {
                    c.entries
                        .keys()
                        .filter(|k| k.variant.is_custom_cover() || k.custom_sig.is_some())
                        .count()
                })
        });
        assert_eq!(custom_count, CUSTOM_COVER_CACHE_CAPACITY);
    }

    #[test]
    fn flat_cover_cache_reuses_single_canonical_texture_across_zoom_levels() {
        let ctx = egui::Context::default();
        let zoom_levels = [0.25_f32, 0.5, 1.0, 1.37, 2.5, 4.0];
        for zoom in zoom_levels {
            let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(1200.0 * zoom, 1600.0 * zoom));
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0))),
                    ..Default::default()
                },
                |ui| {
                    paint_flat_cover_page(
                        ui.ctx(),
                        ui.painter(),
                        rect,
                        NotebookCover::TerrazzoStone,
                        None,
                        FLAT_COVER_CANVAS_HINT,
                    );
                },
            );
            out.drop_without_applying_deltas();
        }
        let cache_id = egui::Id::unique("papercraft-flat-cover-cache");
        let (entry_count, total_bytes) = ctx.data(|d| {
            d.get_temp::<FlatCoverCache>(cache_id)
                .map_or((0, 0), |c| (c.entries.len(), c.total_bytes))
        });
        assert_eq!(
            entry_count, 1,
            "zooming across 0.25x..=4.0x must reuse a single canonical flat cover texture"
        );
        let expected_size = canonical_flat_cover_size(FLAT_COVER_CANVAS_HINT);
        assert_eq!(
            total_bytes,
            expected_size[0] as usize * expected_size[1] as usize * 4
        );

        // Rendering the Pages sidebar thumbnail keeps a small separate entry without evicting Canvas.
        let thumb_out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(320.0, 400.0))),
                ..Default::default()
            },
            |ui| {
                paint_flat_cover_page(
                    ui.ctx(),
                    ui.painter(),
                    Rect::from_min_size(Pos2::ZERO, Vec2::new(120.0, 160.0)),
                    NotebookCover::TerrazzoStone,
                    None,
                    240,
                );
            },
        );
        thumb_out.drop_without_applying_deltas();
        let entry_count = ctx.data(|d| {
            d.get_temp::<FlatCoverCache>(cache_id)
                .map_or(0, |c| c.entries.len())
        });
        assert_eq!(entry_count, 2);

        // Verify left-aligned UV slicing preserves spine edge in portrait and centers landscape.
        let portrait_uv = slice_uv_rect_left_aligned(
            [1003, 1280],
            Rect::from_min_size(Pos2::ZERO, Vec2::new(1200.0, 1600.0)),
        );
        assert_eq!(portrait_uv.left(), 0.0);
        assert!(portrait_uv.right() < 1.0 && portrait_uv.right() > 0.9);
        assert_eq!(portrait_uv.top(), 0.0);
        assert_eq!(portrait_uv.bottom(), 1.0);

        let landscape_uv = slice_uv_rect_left_aligned(
            [1003, 1280],
            Rect::from_min_size(Pos2::ZERO, Vec2::new(1684.0, 1190.0)),
        );
        assert_eq!(landscape_uv.left(), 0.0);
        assert_eq!(landscape_uv.right(), 1.0);
        assert!((landscape_uv.top() - (1.0 - landscape_uv.bottom())).abs() <= 0.001);
        assert!(landscape_uv.top() > 0.15);
    }
}

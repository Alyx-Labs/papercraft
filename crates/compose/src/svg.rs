//! Pure-Rust SVG validation, dynamic vector rasterization, PDF vector emission,
//! and structure-preserving SVG export embedding.

use std::collections::HashSet;
use std::fmt::Write as _;
use std::io::Read as _;
use std::sync::{Arc, OnceLock};

use flate2::read::GzDecoder;
use papercraft_color::Color;
use papercraft_doc::{MAX_IMAGE_SVG_BYTES, PageImage};
use resvg::tiny_skia;
use resvg::usvg;

const MAX_SVG_DEPTH: usize = 64;
const MAX_SVG_PIXMAP_DIM: u32 = 4096;

/// Validated UTF-8 SVG document bytes along with resolved intrinsic viewBox/user dimensions.
#[derive(Clone, Debug, PartialEq)]
pub struct SvgDocumentInfo {
    pub svg_bytes: Vec<u8>,
    pub intrinsic_width: f64,
    pub intrinsic_height: f64,
}

/// Returns `true` when `raw_bytes` appear to be UTF-8 SVG markup or gzipped `.svgz` bytes.
#[must_use]
pub fn looks_like_svg_bytes(raw_bytes: &[u8]) -> bool {
    if raw_bytes.starts_with(&[0x1f, 0x8b]) {
        return true;
    }
    let prefix = &raw_bytes[..raw_bytes.len().min(16_384)];
    let text = match std::str::from_utf8(prefix) {
        Ok(s) => s,
        Err(err) => {
            let valid = err.valid_up_to();
            let Ok(s) = std::str::from_utf8(&prefix[..valid]) else {
                return false;
            };
            s
        }
    };
    let trimmed = text.trim_start_matches('\u{FEFF}');
    contains_svg_open_tag(trimmed)
}

fn contains_svg_open_tag(text: &str) -> bool {
    let mut search_from = 0usize;
    while let Some(rel) = text[search_from..].find("<svg") {
        let idx = search_from + rel;
        let after = &text[idx + 4..];
        if after
            .chars()
            .next()
            .is_some_and(|ch| ch.is_ascii_whitespace() || matches!(ch, '>' | '/'))
        {
            return true;
        }
        search_from = idx + 4;
    }
    false
}

fn shared_svg_font_database() -> Arc<usvg::fontdb::Database> {
    static FONTS: OnceLock<Arc<usvg::fontdb::Database>> = OnceLock::new();
    Arc::clone(FONTS.get_or_init(|| {
        let mut fonts = usvg::fontdb::Database::new();
        fonts.load_font_data(crate::ROBOTO_REGULAR_TTF.to_vec());
        fonts.load_font_data(crate::ROBOTO_BOLD_TTF.to_vec());
        fonts.load_font_data(crate::ROBOTO_ITALIC_TTF.to_vec());
        fonts.load_font_data(crate::ROBOTO_BOLD_ITALIC_TTF.to_vec());
        #[cfg(not(target_arch = "wasm32"))]
        fonts.load_system_fonts();
        fonts.set_sans_serif_family("Roboto");
        Arc::new(fonts)
    }))
}

fn svg_usvg_options() -> usvg::Options<'static> {
    let mut options = usvg::Options::default();
    options.image_href_resolver.resolve_string = Box::new(|_, _| None);
    options.fontdb = shared_svg_font_database();
    options
}

fn gunzip_bounded(raw_bytes: &[u8], max_bytes: usize) -> Result<Vec<u8>, String> {
    let decoder = GzDecoder::new(raw_bytes);
    let mut out = Vec::new();
    let limit = (max_bytes as u64).saturating_add(1);
    decoder
        .take(limit)
        .read_to_end(&mut out)
        .map_err(|err| format!("unsupported or corrupted SVGZ archive: {err}"))?;
    if out.len() > max_bytes {
        return Err("decompressed SVG payload exceeds maximum limit".to_string());
    }
    Ok(out)
}

/// Validates and normalizes raw `.svg` / `.svgz` bytes while preserving the original SVG markup.
pub fn normalize_and_validate_svg(
    raw_bytes: &[u8],
    max_bytes: usize,
) -> Result<SvgDocumentInfo, String> {
    if raw_bytes.is_empty() {
        return Err("SVG payload must not be empty".to_string());
    }
    let decompressed;
    let payload: &[u8] = if raw_bytes.starts_with(&[0x1f, 0x8b]) {
        decompressed = gunzip_bounded(raw_bytes, max_bytes)?;
        &decompressed
    } else {
        if raw_bytes.len() > max_bytes {
            return Err("SVG payload exceeds maximum size limit".to_string());
        }
        raw_bytes
    };

    let raw_text = std::str::from_utf8(payload)
        .map_err(|_| "SVG payload must be valid UTF-8 text".to_string())?;
    let trimmed_bom = raw_text.trim_start_matches('\u{FEFF}');
    if locate_root_svg(trimmed_bom).is_none() {
        return Err("SVG markup is missing a valid <svg> root element".to_string());
    }
    let clean_text = if may_contain_active_scripting(trimmed_bom) {
        strip_active_svg_scripting(trimmed_bom)
    } else {
        trimmed_bom.to_string()
    };
    let clean_bytes = clean_text.into_bytes();
    if clean_bytes.len() > max_bytes {
        return Err("SVG payload exceeds maximum size limit".to_string());
    }
    let tree = parse_svg_tree(&clean_bytes)
        .ok_or_else(|| "unsupported or corrupted SVG markup".to_string())?;
    let size = tree.size();
    let intrinsic_width = f64::from(size.width());
    let intrinsic_height = f64::from(size.height());
    if !intrinsic_width.is_finite()
        || !intrinsic_height.is_finite()
        || intrinsic_width <= 0.0
        || intrinsic_height <= 0.0
    {
        return Err("SVG dimensions must be finite and non-zero".to_string());
    }

    Ok(SvgDocumentInfo {
        svg_bytes: clean_bytes,
        intrinsic_width,
        intrinsic_height,
    })
}

/// Parses validated UTF-8 SVG bytes into a `usvg::Tree` using PaperCraft's shared font database
/// and local-filesystem isolation.
#[must_use]
pub fn parse_svg_tree(svg_bytes: &[u8]) -> Option<usvg::Tree> {
    if svg_bytes.is_empty() || svg_bytes.len() > MAX_IMAGE_SVG_BYTES {
        return None;
    }
    usvg::Tree::from_data(svg_bytes, &svg_usvg_options()).ok()
}

fn unpremultiply_rgba_in_place(rgba: &mut [u8]) {
    for pixel in rgba.as_chunks_mut::<4>().0 {
        let alpha = u32::from(pixel[3]);
        if alpha == 0 {
            pixel[0] = 0;
            pixel[1] = 0;
            pixel[2] = 0;
        } else if alpha < 255 {
            for channel in &mut pixel[..3] {
                let value = (u32::from(*channel) * 255 + alpha / 2) / alpha;
                *channel = value.min(255) as u8;
            }
        }
    }
}

fn render_svg_tree_pixmap(
    tree: &usvg::Tree,
    width: u32,
    height: u32,
    region: Option<[f32; 4]>,
) -> Option<tiny_skia::Pixmap> {
    let w = width.clamp(1, MAX_SVG_PIXMAP_DIM);
    let h = height.clamp(1, MAX_SVG_PIXMAP_DIM);
    let src_w = tree.size().width();
    let src_h = tree.size().height();
    if !src_w.is_finite() || !src_h.is_finite() || src_w <= 0.0 || src_h <= 0.0 {
        return None;
    }
    let transform = match region {
        Some([u0, v0, u1, v1]) => {
            let du = u1 - u0;
            let dv = v1 - v0;
            if !du.is_finite() || !dv.is_finite() || du <= 1e-6 || dv <= 1e-6 {
                return None;
            }
            let sx = w as f32 / (du * src_w);
            let sy = h as f32 / (dv * src_h);
            let tx = -u0 * src_w * sx;
            let ty = -v0 * src_h * sy;
            tiny_skia::Transform::from_row(sx, 0.0, 0.0, sy, tx, ty)
        }
        None => tiny_skia::Transform::from_scale(w as f32 / src_w, h as f32 / src_h),
    };
    let mut pixmap = tiny_skia::Pixmap::new(w, h)?;
    resvg::render(tree, transform, &mut pixmap.as_mut());
    Some(pixmap)
}

/// Renders `svg_bytes` at `width x height` (optionally cropped to normalized `[u0, v0, u1, v1]`)
/// into premultiplied RGBA8 bytes ready for GPU upload.
#[must_use]
pub fn render_svg_to_rgba_premultiplied(
    svg_bytes: &[u8],
    width: u32,
    height: u32,
    region: Option<[f32; 4]>,
) -> Option<Vec<u8>> {
    let tree = parse_svg_tree(svg_bytes)?;
    let pixmap = render_svg_tree_pixmap(&tree, width, height, region)?;
    Some(pixmap.take())
}

/// Renders `svg_bytes` at `width x height` (optionally cropped to normalized `[u0, v0, u1, v1]`)
/// into unpremultiplied RGBA8 bytes.
#[must_use]
pub fn render_svg_to_rgba_unmultiplied(
    svg_bytes: &[u8],
    width: u32,
    height: u32,
    region: Option<[f32; 4]>,
) -> Option<Vec<u8>> {
    let mut rgba = render_svg_to_rgba_premultiplied(svg_bytes, width, height, region)?;
    unpremultiply_rgba_in_place(&mut rgba);
    Some(rgba)
}

/// Renders `svg_bytes` mapped directly into `page_box = [x, y, width, height]` rotated by
/// `angle_degrees`, clipped to surface window `(origin_px[0], origin_px[1], out_w, out_h)`.
/// Returns unpremultiplied RGBA8 pixels.
#[must_use]
pub fn render_svg_transformed_unmultiplied(
    svg_bytes: &[u8],
    page_box: [f64; 4],
    angle_degrees: f64,
    origin_px: [i32; 2],
    out_w: u32,
    out_h: u32,
) -> Option<Vec<u8>> {
    let tree = parse_svg_tree(svg_bytes)?;
    let src_w = f64::from(tree.size().width());
    let src_h = f64::from(tree.size().height());
    let [x, y, box_w, box_h] = page_box;
    if !src_w.is_finite()
        || !src_h.is_finite()
        || src_w <= 0.0
        || src_h <= 0.0
        || !box_w.is_finite()
        || !box_h.is_finite()
        || box_w <= 0.0
        || box_h <= 0.0
        || out_w == 0
        || out_h == 0
    {
        return None;
    }
    let sx = box_w / src_w;
    let sy = box_h / src_h;
    let cx = x + box_w * 0.5 - f64::from(origin_px[0]);
    let cy = y + box_h * 0.5 - f64::from(origin_px[1]);
    let (sin, cos) = angle_degrees.to_radians().sin_cos();
    let a = (sx * cos) as f32;
    let b = (sx * sin) as f32;
    let c = (-sy * sin) as f32;
    let d = (sy * cos) as f32;
    let e = (cx - 0.5 * box_w * cos + 0.5 * box_h * sin) as f32;
    let f = (cy - 0.5 * box_w * sin - 0.5 * box_h * cos) as f32;
    let transform = tiny_skia::Transform::from_row(a, b, c, d, e, f);
    let mut pixmap = tiny_skia::Pixmap::new(out_w, out_h)?;
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    let mut rgba = pixmap.take();
    unpremultiply_rgba_in_place(&mut rgba);
    Some(rgba)
}

// ============================================================================
// XML Scanner & Original SVG Structure Preserving Embedder
// ============================================================================

fn may_contain_active_scripting(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("<script") || lower.contains("javascript:") || lower.contains(" on")
}

fn find_closing_quote(bytes: &[u8], start: usize, quote: u8) -> usize {
    let mut i = start;
    while i < bytes.len() {
        if bytes[i] == quote {
            return i + 1;
        }
        i += 1;
    }
    bytes.len()
}

fn skip_doctype_end(bytes: &[u8], mut i: usize) -> usize {
    let mut bracket_depth = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'"' | b'\'' => i = find_closing_quote(bytes, i + 1, bytes[i]),
            b'[' => {
                bracket_depth += 1;
                i += 1;
            }
            b']' => {
                bracket_depth = bracket_depth.saturating_sub(1);
                i += 1;
            }
            b'>' if bracket_depth == 0 => return i + 1,
            _ => i += 1,
        }
    }
    bytes.len()
}

fn find_tag_end(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() {
        match bytes[i] {
            b'"' | b'\'' => i = find_closing_quote(bytes, i + 1, bytes[i]),
            b'>' => return i + 1,
            _ => i += 1,
        }
    }
    bytes.len()
}

fn find_bytes(haystack: &[u8], needle: &[u8], start: usize) -> Option<usize> {
    if needle.is_empty() || start >= haystack.len() {
        return None;
    }
    haystack[start..]
        .windows(needle.len())
        .position(|w| w == needle)
        .map(|pos| start + pos)
}

fn tag_name_matches_svg(bytes: &[u8], name_start: usize) -> bool {
    bytes
        .get(name_start..name_start + 3)
        .is_some_and(|s| s == b"svg")
        && bytes
            .get(name_start + 3)
            .is_some_and(|&b| b.is_ascii_whitespace() || matches!(b, b'>' | b'/'))
}

fn tag_name_is_close_svg(bytes: &[u8], name_start: usize) -> bool {
    if !bytes
        .get(name_start..name_start + 3)
        .is_some_and(|s| s == b"svg")
    {
        return false;
    }
    let mut i = name_start + 3;
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    bytes.get(i) == Some(&b'>')
}

struct RootSvgSlice<'a> {
    attrs_raw: &'a str,
    inner_body: Option<&'a str>,
}

fn locate_root_svg(text: &str) -> Option<RootSvgSlice<'_>> {
    let bytes = text.as_bytes();
    let mut i = 0usize;
    let mut root_open_end = None;
    let mut attrs_start = 0usize;
    let mut attrs_end = 0usize;

    while i < bytes.len() {
        if bytes[i] != b'<' {
            i += 1;
            continue;
        }
        if bytes[i..].starts_with(b"<!--") {
            i = find_bytes(bytes, b"-->", i + 4).map_or(bytes.len(), |p| p + 3);
            continue;
        }
        if bytes[i..].starts_with(b"<![CDATA[") {
            i = find_bytes(bytes, b"]]>", i + 9).map_or(bytes.len(), |p| p + 3);
            continue;
        }
        if bytes[i..].starts_with(b"<?") {
            i = find_bytes(bytes, b"?>", i + 2).map_or(bytes.len(), |p| p + 2);
            continue;
        }
        if bytes[i..].starts_with(b"<!DOCTYPE") || bytes[i..].starts_with(b"<!doctype") {
            i = skip_doctype_end(bytes, i + 9);
            continue;
        }
        if tag_name_matches_svg(bytes, i + 1) {
            let tag_end = find_tag_end(bytes, i + 4);
            let self_closing = tag_end >= 2 && bytes[tag_end - 2] == b'/';
            attrs_start = i + 4;
            attrs_end = if self_closing {
                tag_end - 2
            } else {
                tag_end - 1
            };
            if self_closing {
                return Some(RootSvgSlice {
                    attrs_raw: text.get(attrs_start..attrs_end)?,
                    inner_body: None,
                });
            }
            root_open_end = Some(tag_end);
            i = tag_end;
            break;
        }
        i += 1;
    }

    let body_start = root_open_end?;
    let mut depth = 1usize;
    while i < bytes.len() {
        if bytes[i] != b'<' {
            i += 1;
            continue;
        }
        if bytes[i..].starts_with(b"<!--") {
            i = find_bytes(bytes, b"-->", i + 4).map_or(bytes.len(), |p| p + 3);
            continue;
        }
        if bytes[i..].starts_with(b"<![CDATA[") {
            i = find_bytes(bytes, b"]]>", i + 9).map_or(bytes.len(), |p| p + 3);
            continue;
        }
        if bytes[i..].starts_with(b"<?") {
            i = find_bytes(bytes, b"?>", i + 2).map_or(bytes.len(), |p| p + 2);
            continue;
        }
        if bytes.get(i + 1) == Some(&b'/') {
            if tag_name_is_close_svg(bytes, i + 2) {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(RootSvgSlice {
                        attrs_raw: text.get(attrs_start..attrs_end)?,
                        inner_body: Some(text.get(body_start..i)?),
                    });
                }
            }
            i = find_tag_end(bytes, i + 2);
            continue;
        }
        let tag_end = find_tag_end(bytes, i + 1);
        let self_closing = tag_end >= 2 && bytes[tag_end - 2] == b'/';
        if !self_closing && tag_name_matches_svg(bytes, i + 1) {
            depth += 1;
        }
        i = tag_end;
    }
    None
}

fn tag_is_ascii_ci(bytes: &[u8], start: usize, target_lower: &[u8]) -> bool {
    let Some(slice) = bytes.get(start..start + target_lower.len()) else {
        return false;
    };
    if !slice.eq_ignore_ascii_case(target_lower) {
        return false;
    }
    bytes
        .get(start + target_lower.len())
        .is_some_and(|&b| b.is_ascii_whitespace() || matches!(b, b'>' | b'/'))
}

fn strip_active_svg_scripting(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] != b'<' {
            let next = bytes[i..]
                .iter()
                .position(|&b| b == b'<')
                .map_or(bytes.len(), |p| i + p);
            out.push_str(&text[i..next]);
            i = next;
            continue;
        }
        if bytes[i..].starts_with(b"<!--") {
            let end = find_bytes(bytes, b"-->", i + 4).map_or(bytes.len(), |p| p + 3);
            out.push_str(&text[i..end]);
            i = end;
            continue;
        }
        if bytes[i..].starts_with(b"<![CDATA[") {
            let end = find_bytes(bytes, b"]]>", i + 9).map_or(bytes.len(), |p| p + 3);
            out.push_str(&text[i..end]);
            i = end;
            continue;
        }
        if bytes[i..].starts_with(b"<?") || bytes[i..].starts_with(b"<!") {
            let end = if bytes[i..].starts_with(b"<?") {
                find_bytes(bytes, b"?>", i + 2).map_or(bytes.len(), |p| p + 2)
            } else {
                skip_doctype_end(bytes, i + 2)
            };
            out.push_str(&text[i..end]);
            i = end;
            continue;
        }
        if tag_is_ascii_ci(bytes, i + 1, b"script") {
            let open_end = find_tag_end(bytes, i + 7);
            if open_end >= 2 && bytes[open_end - 2] == b'/' {
                i = open_end;
                continue;
            }
            let mut j = open_end;
            while j < bytes.len() {
                if bytes[j] == b'<'
                    && bytes.get(j + 1) == Some(&b'/')
                    && tag_is_ascii_ci(bytes, j + 2, b"script")
                {
                    j = find_tag_end(bytes, j + 8);
                    break;
                }
                j += 1;
            }
            i = j;
            continue;
        }
        if bytes.get(i + 1) == Some(&b'/') {
            let end = find_tag_end(bytes, i + 2);
            out.push_str(&text[i..end]);
            i = end;
            continue;
        }
        let end = find_tag_end(bytes, i + 1);
        scrub_tag_attributes(&text[i..end], &mut out);
        i = end;
    }
    out
}

#[derive(Clone, Copy)]
struct ParsedAttr<'a> {
    name: &'a str,
    raw_value: Option<(&'a str, char)>,
}

fn scan_tag_attributes(attrs_slice: &str) -> Vec<ParsedAttr<'_>> {
    let bytes = attrs_slice.as_bytes();
    let mut attrs = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let name_start = i;
        while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'=' {
            i += 1;
        }
        let name = &attrs_slice[name_start..i];
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if bytes.get(i) == Some(&b'=') {
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            if let Some(&q @ (b'"' | b'\'')) = bytes.get(i) {
                let val_start = i + 1;
                let end_with_q = find_closing_quote(bytes, val_start, q);
                let val_end = if end_with_q > val_start && bytes[end_with_q - 1] == q {
                    end_with_q - 1
                } else {
                    end_with_q
                };
                attrs.push(ParsedAttr {
                    name,
                    raw_value: Some((&attrs_slice[val_start..val_end], char::from(q))),
                });
                i = end_with_q;
            } else {
                let val_start = i;
                while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
                    i += 1;
                }
                attrs.push(ParsedAttr {
                    name,
                    raw_value: Some((&attrs_slice[val_start..i], '"')),
                });
            }
        } else {
            attrs.push(ParsedAttr {
                name,
                raw_value: None,
            });
        }
    }
    attrs
}

fn is_unsafe_event_or_uri(name: &str, val: Option<&str>) -> bool {
    let lower_name = name.to_ascii_lowercase();
    if lower_name.starts_with("on") && lower_name.len() > 2 {
        return true;
    }
    if matches!(
        lower_name.as_str(),
        "href" | "xlink:href" | "src" | "action" | "formaction"
    ) && let Some(v) = val
    {
        let trimmed: String = v
            .chars()
            .filter(|c| !c.is_whitespace() && !c.is_control())
            .collect();
        if trimmed.to_ascii_lowercase().starts_with("javascript:") {
            return true;
        }
    }
    false
}

fn scrub_tag_attributes(tag: &str, out: &mut String) {
    let Some(name_len) = tag[1..]
        .bytes()
        .position(|b| b.is_ascii_whitespace() || matches!(b, b'>' | b'/'))
    else {
        out.push_str(tag);
        return;
    };
    let head = &tag[..1 + name_len];
    let self_closing = tag.ends_with("/>");
    let suffix_len = if self_closing { 2 } else { 1 };
    let attrs_slice = &tag[1 + name_len..tag.len() - suffix_len];
    out.push_str(head);
    for attr in scan_tag_attributes(attrs_slice) {
        if is_unsafe_event_or_uri(attr.name, attr.raw_value.map(|(v, _)| v)) {
            continue;
        }
        out.push(' ');
        out.push_str(attr.name);
        if let Some((val, quote)) = attr.raw_value {
            out.push('=');
            out.push(quote);
            out.push_str(val);
            out.push(quote);
        }
    }
    out.push_str(if self_closing { "/>" } else { ">" });
}

/// Collects all `id="..."` attribute values inside an SVG document slice.
pub fn collect_svg_ids(svg_text: &str, out: &mut HashSet<String>) {
    let bytes = svg_text.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] != b'<' {
            i += 1;
            continue;
        }
        if bytes[i..].starts_with(b"<!--") {
            i = find_bytes(bytes, b"-->", i + 4).map_or(bytes.len(), |p| p + 3);
            continue;
        }
        if bytes[i..].starts_with(b"<![CDATA[") {
            i = find_bytes(bytes, b"]]>", i + 9).map_or(bytes.len(), |p| p + 3);
            continue;
        }
        if bytes[i..].starts_with(b"<?") || bytes[i..].starts_with(b"<!") {
            i = find_tag_end(bytes, i + 2);
            continue;
        }
        if bytes.get(i + 1) == Some(&b'/') {
            i = find_tag_end(bytes, i + 2);
            continue;
        }
        let end = find_tag_end(bytes, i + 1);
        let tag = &svg_text[i..end];
        if let Some(name_len) = tag[1..]
            .bytes()
            .position(|b| b.is_ascii_whitespace() || matches!(b, b'>' | b'/'))
        {
            let suffix_len = if tag.ends_with("/>") { 2 } else { 1 };
            let attrs_slice = &tag[1 + name_len..tag.len() - suffix_len];
            for attr in scan_tag_attributes(attrs_slice) {
                if attr.name == "id"
                    && let Some((val, _)) = attr.raw_value
                    && !val.is_empty()
                {
                    out.insert(val.to_string());
                }
            }
        }
        i = end;
    }
}

fn rewrite_url_refs_in_str(text: &str, colliding: &HashSet<String>, prefix: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut i = 0usize;
    while let Some(rel) = text[i..].find("url(") {
        let start = i + rel;
        out.push_str(&text[i..start + 4]);
        let rest = &text[start + 4..];
        if let Some(close) = rest.find(')') {
            let inner = rest[..close].trim();
            let (quote, unquoted) = if let Some(s) =
                inner.strip_prefix('"').and_then(|v| v.strip_suffix('"'))
            {
                ("\"", s)
            } else if let Some(s) = inner.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')) {
                ("'", s)
            } else {
                ("", inner)
            };
            if let Some(id) = unquoted.trim().strip_prefix('#')
                && colliding.contains(id)
            {
                let _ = write!(out, "{quote}#{prefix}{id}{quote})");
            } else {
                out.push_str(&rest[..close + 1]);
            }
            i = start + 4 + close + 1;
        } else {
            out.push_str(rest);
            return out;
        }
    }
    out.push_str(&text[i..]);
    out
}

fn rewrite_attr_value(name: &str, val: &str, colliding: &HashSet<String>, prefix: &str) -> String {
    if name == "id" && colliding.contains(val) {
        return format!("{prefix}{val}");
    }
    if matches!(name, "href" | "xlink:href")
        && let Some(id) = val.trim().strip_prefix('#')
        && colliding.contains(id)
    {
        return format!("#{prefix}{id}");
    }
    if val.contains("url(") {
        return rewrite_url_refs_in_str(val, colliding, prefix);
    }
    val.to_string()
}

fn rewrite_tag_colliding_ids(
    tag: &str,
    colliding: &HashSet<String>,
    prefix: &str,
    out: &mut String,
) {
    let Some(name_len) = tag[1..]
        .bytes()
        .position(|b| b.is_ascii_whitespace() || matches!(b, b'>' | b'/'))
    else {
        out.push_str(tag);
        return;
    };
    let head = &tag[..1 + name_len];
    let self_closing = tag.ends_with("/>");
    let suffix_len = if self_closing { 2 } else { 1 };
    let attrs_slice = &tag[1 + name_len..tag.len() - suffix_len];
    out.push_str(head);
    for attr in scan_tag_attributes(attrs_slice) {
        out.push(' ');
        out.push_str(attr.name);
        if let Some((val, quote)) = attr.raw_value {
            out.push('=');
            out.push(quote);
            out.push_str(&rewrite_attr_value(attr.name, val, colliding, prefix));
            out.push(quote);
        }
    }
    out.push_str(if self_closing { "/>" } else { ">" });
}

fn rewrite_colliding_ids_in_body(body: &str, colliding: &HashSet<String>, prefix: &str) -> String {
    if colliding.is_empty() {
        return body.to_string();
    }
    let bytes = body.as_bytes();
    let mut out = String::with_capacity(body.len());
    let mut i = 0usize;
    let mut in_style = false;
    while i < bytes.len() {
        if bytes[i] != b'<' {
            let next = bytes[i..]
                .iter()
                .position(|&b| b == b'<')
                .map_or(bytes.len(), |p| i + p);
            let text_chunk = &body[i..next];
            if in_style {
                out.push_str(&rewrite_url_refs_in_str(text_chunk, colliding, prefix));
            } else {
                out.push_str(text_chunk);
            }
            i = next;
            continue;
        }
        if bytes[i..].starts_with(b"<!--") {
            let end = find_bytes(bytes, b"-->", i + 4).map_or(bytes.len(), |p| p + 3);
            out.push_str(&body[i..end]);
            i = end;
            continue;
        }
        if bytes[i..].starts_with(b"<![CDATA[") {
            let end = find_bytes(bytes, b"]]>", i + 9).map_or(bytes.len(), |p| p + 3);
            let cdata = &body[i..end];
            if in_style {
                out.push_str(&rewrite_url_refs_in_str(cdata, colliding, prefix));
            } else {
                out.push_str(cdata);
            }
            i = end;
            continue;
        }
        if bytes[i..].starts_with(b"<?") || bytes[i..].starts_with(b"<!") {
            let end = find_tag_end(bytes, i + 2);
            out.push_str(&body[i..end]);
            i = end;
            continue;
        }
        if bytes.get(i + 1) == Some(&b'/') {
            if tag_is_ascii_ci(bytes, i + 2, b"style") {
                in_style = false;
            }
            let end = find_tag_end(bytes, i + 2);
            out.push_str(&body[i..end]);
            i = end;
            continue;
        }
        let end = find_tag_end(bytes, i + 1);
        let tag = &body[i..end];
        if tag_is_ascii_ci(bytes, i + 1, b"style") && !tag.ends_with("/>") {
            in_style = true;
        }
        rewrite_tag_colliding_ids(tag, colliding, prefix, &mut out);
        i = end;
    }
    out
}

fn fmt_svg_num(value: f64) -> String {
    let mut s = format!("{value:.3}");
    if s.contains('.') {
        while s.ends_with('0') {
            s.pop();
        }
        if s.ends_with('.') {
            s.pop();
        }
    }
    if s == "-0" { "0".to_string() } else { s }
}

/// Appends an embedded `<svg ...>...</svg>` element (preserving original SVG markup, groups,
/// gradients, defs, text, paths, and attributes) positioned/scaled/rotated to match `page_box`,
/// preserving sub-8 pt dimensions for inline math formulas.
pub fn append_embedded_svg_box(
    out: &mut String,
    svg_bytes: &[u8],
    page_box: [f64; 4],
    angle_degrees: f64,
    colliding_ids: &HashSet<String>,
    instance_idx: usize,
) -> bool {
    if svg_bytes.is_empty() || svg_bytes.len() > MAX_IMAGE_SVG_BYTES {
        return false;
    }
    let clean_pos = |v: f64| {
        if v.is_finite() {
            v.clamp(-1e6, 1e6)
        } else {
            0.0
        }
    };
    let clean_dim = |v: f64| {
        if v.is_finite() {
            v.clamp(0.5, 8192.0)
        } else {
            120.0
        }
    };
    let x = clean_pos(page_box[0]);
    let y = clean_pos(page_box[1]);
    let width = clean_dim(page_box[2]);
    let height = clean_dim(page_box[3]);
    let clean_angle = if angle_degrees.is_finite() {
        (angle_degrees + 180.0).rem_euclid(360.0) - 180.0
    } else {
        0.0
    };

    let Ok(raw_text) = std::str::from_utf8(svg_bytes) else {
        return false;
    };
    let trimmed = raw_text.trim_start_matches('\u{FEFF}');
    let Some(root) = locate_root_svg(trimmed) else {
        return false;
    };
    let (intrinsic_w, intrinsic_h) = parse_svg_tree(svg_bytes)
        .map(|t| (f64::from(t.size().width()), f64::from(t.size().height())))
        .unwrap_or((width, height));

    let prefix = format!("pc-svg-{instance_idx}-");
    let rotated = clean_angle.abs() > 1e-3;
    let indent = if rotated { "      " } else { "    " };
    if rotated {
        let cx = x + width * 0.5;
        let cy = y + height * 0.5;
        let _ = writeln!(
            out,
            "    <g transform=\"rotate({} {} {})\">",
            fmt_svg_num(clean_angle),
            fmt_svg_num(cx),
            fmt_svg_num(cy),
        );
    }

    let mut has_viewbox = false;
    let _ = write!(out, "{indent}<svg");
    for attr in scan_tag_attributes(root.attrs_raw) {
        if matches!(
            attr.name,
            "x" | "y" | "width" | "height" | "preserveAspectRatio"
        ) {
            continue;
        }
        if attr.name == "viewBox" {
            has_viewbox = true;
        }
        out.push(' ');
        out.push_str(attr.name);
        if let Some((val, quote)) = attr.raw_value {
            out.push('=');
            out.push(quote);
            if colliding_ids.is_empty() {
                out.push_str(val);
            } else {
                out.push_str(&rewrite_attr_value(attr.name, val, colliding_ids, &prefix));
            }
            out.push(quote);
        }
    }
    let _ = write!(
        out,
        " x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" preserveAspectRatio=\"none\"",
        fmt_svg_num(x),
        fmt_svg_num(y),
        fmt_svg_num(width),
        fmt_svg_num(height),
    );
    if !has_viewbox {
        let _ = write!(
            out,
            " viewBox=\"0 0 {} {}\"",
            fmt_svg_num(intrinsic_w.max(0.5)),
            fmt_svg_num(intrinsic_h.max(0.5)),
        );
    }

    match root.inner_body {
        Some(body) => {
            out.push('>');
            if colliding_ids.is_empty() {
                out.push_str(body);
            } else {
                out.push_str(&rewrite_colliding_ids_in_body(body, colliding_ids, &prefix));
            }
            let _ = writeln!(out, "</svg>");
        }
        None => {
            out.push_str("/>");
            out.push('\n');
        }
    }
    if rotated {
        let _ = writeln!(out, "    </g>");
    }
    true
}

/// Appends an embedded `<svg ...>...</svg>` element (preserving original SVG markup, groups,
/// gradients, defs, text, paths, and attributes) positioned/scaled/rotated to match `image`.
pub fn append_embedded_svg_item(
    out: &mut String,
    image: &PageImage,
    colliding_ids: &HashSet<String>,
    instance_idx: usize,
) -> bool {
    let clean = image.sanitized();
    append_embedded_svg_box(
        out,
        &clean.svg_bytes,
        [clean.x, clean.y, clean.width, clean.height],
        clean.angle_degrees,
        colliding_ids,
        instance_idx,
    )
}

// ============================================================================
// PDF Vector Path Emission for Vector-Compatible SVGs
// ============================================================================

fn path_has_fill_and_stroke(path: &usvg::Path) -> bool {
    path.fill().is_some() && path.stroke().is_some()
}

fn count_visible_pdf_leaves(group: &usvg::Group, depth: usize) -> Option<usize> {
    if depth > MAX_SVG_DEPTH {
        return None;
    }
    let mut count = 0usize;
    for child in group.children() {
        match child {
            usvg::Node::Group(sub) => {
                if !sub.filters().is_empty()
                    || sub.mask().is_some()
                    || sub.blend_mode() != usvg::BlendMode::Normal
                    || sub.clip_path().is_some()
                    || sub.opacity().get() < 0.995
                {
                    return None;
                }
                count = count.saturating_add(count_visible_pdf_leaves(sub, depth + 1)?);
            }
            usvg::Node::Path(path) => {
                if !path.is_visible() {
                    continue;
                }
                if path_has_fill_and_stroke(path) {
                    return None;
                }
                let fill_ok = path
                    .fill()
                    .is_none_or(|f| matches!(f.paint(), usvg::Paint::Color(_)));
                let stroke_ok = path
                    .stroke()
                    .is_none_or(|s| matches!(s.paint(), usvg::Paint::Color(_)));
                if !fill_ok || !stroke_ok {
                    return None;
                }
                count = count.saturating_add(1);
            }
            usvg::Node::Text(text) => {
                count =
                    count.saturating_add(count_visible_pdf_leaves(text.flattened(), depth + 1)?);
            }
            usvg::Node::Image(_) => return None,
        }
        if count > 1 {
            return None;
        }
    }
    Some(count)
}

fn node_is_pdf_vector_compatible(node: &usvg::Node, depth: usize) -> bool {
    if depth > MAX_SVG_DEPTH {
        return false;
    }
    match node {
        usvg::Node::Group(group) => group_is_pdf_vector_compatible(group, depth),
        usvg::Node::Path(path) => {
            if !path.is_visible() {
                return true;
            }
            let fill_ok = path
                .fill()
                .is_none_or(|f| matches!(f.paint(), usvg::Paint::Color(_)));
            let stroke_ok = path
                .stroke()
                .is_none_or(|s| matches!(s.paint(), usvg::Paint::Color(_)));
            fill_ok && stroke_ok
        }
        usvg::Node::Text(text) => group_is_pdf_vector_compatible(text.flattened(), depth + 1),
        usvg::Node::Image(_) => false,
    }
}

fn clip_group_is_pdf_compatible(group: &usvg::Group, depth: usize) -> bool {
    if depth > MAX_SVG_DEPTH || group.clip_path().is_some() || group.mask().is_some() {
        return false;
    }
    if group.children().len() != 1 {
        return false;
    }
    match &group.children()[0] {
        usvg::Node::Path(path) => path.is_visible(),
        usvg::Node::Group(sub) => clip_group_is_pdf_compatible(sub, depth + 1),
        usvg::Node::Text(text) => clip_group_is_pdf_compatible(text.flattened(), depth + 1),
        usvg::Node::Image(_) => false,
    }
}

fn group_is_pdf_vector_compatible(group: &usvg::Group, depth: usize) -> bool {
    if depth > MAX_SVG_DEPTH
        || !group.filters().is_empty()
        || group.mask().is_some()
        || group.blend_mode() != usvg::BlendMode::Normal
    {
        return false;
    }
    if let Some(cp) = group.clip_path()
        && (cp.clip_path().is_some() || !clip_group_is_pdf_compatible(cp.root(), depth + 1))
    {
        return false;
    }
    if group.opacity().get() < 0.995 {
        return count_visible_pdf_leaves(group, depth + 1).is_some();
    }
    group
        .children()
        .iter()
        .all(|child| node_is_pdf_vector_compatible(child, depth + 1))
}

/// Returns `true` when every visible element in `tree` can be emitted as pure PDF 1.4 vectors
/// with exact visual parity (solid colors, clip paths, Bezier paths, and text outlines).
#[must_use]
pub fn tree_is_pdf_vector_compatible(tree: &usvg::Tree) -> bool {
    group_is_pdf_vector_compatible(tree.root(), 0)
}

fn register_pdf_opacity(states: &mut Vec<(bool, u8)>, alpha: f32) -> Option<usize> {
    if alpha >= 0.995 {
        return None;
    }
    let q = (alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
    let key = (false, q);
    if let Some(pos) = states.iter().position(|&item| item == key) {
        return Some(pos);
    }
    let idx = states.len();
    states.push(key);
    Some(idx)
}

fn append_pdf_cm(out: &mut String, ts: tiny_skia::Transform) {
    if ts.is_identity() {
        return;
    }
    let _ = writeln!(
        out,
        "{:.6} {:.6} {:.6} {:.6} {:.4} {:.4} cm",
        ts.sx, ts.ky, ts.kx, ts.sy, ts.tx, ts.ty
    );
}

fn append_tiny_skia_path_ops(out: &mut String, path: &tiny_skia::Path) {
    let mut cur_x = 0.0_f32;
    let mut cur_y = 0.0_f32;
    let mut sub_start_x = 0.0_f32;
    let mut sub_start_y = 0.0_f32;
    for seg in path.segments() {
        match seg {
            tiny_skia::PathSegment::MoveTo(p) => {
                let _ = write!(out, "{:.3} {:.3} m ", p.x, p.y);
                cur_x = p.x;
                cur_y = p.y;
                sub_start_x = p.x;
                sub_start_y = p.y;
            }
            tiny_skia::PathSegment::LineTo(p) => {
                let _ = write!(out, "{:.3} {:.3} l ", p.x, p.y);
                cur_x = p.x;
                cur_y = p.y;
            }
            tiny_skia::PathSegment::QuadTo(p1, p2) => {
                let c1x = cur_x + (2.0 / 3.0) * (p1.x - cur_x);
                let c1y = cur_y + (2.0 / 3.0) * (p1.y - cur_y);
                let c2x = p2.x + (2.0 / 3.0) * (p1.x - p2.x);
                let c2y = p2.y + (2.0 / 3.0) * (p1.y - p2.y);
                let _ = write!(
                    out,
                    "{c1x:.3} {c1y:.3} {c2x:.3} {c2y:.3} {:.3} {:.3} c ",
                    p2.x, p2.y
                );
                cur_x = p2.x;
                cur_y = p2.y;
            }
            tiny_skia::PathSegment::CubicTo(p1, p2, p3) => {
                let _ = write!(
                    out,
                    "{:.3} {:.3} {:.3} {:.3} {:.3} {:.3} c ",
                    p1.x, p1.y, p2.x, p2.y, p3.x, p3.y
                );
                cur_x = p3.x;
                cur_y = p3.y;
            }
            tiny_skia::PathSegment::Close => {
                out.push_str("h ");
                cur_x = sub_start_x;
                cur_y = sub_start_y;
            }
        }
    }
}

fn pdf_rgb(color: usvg::Color) -> String {
    let c = Color::from_rgba8(color.red, color.green, color.blue, 255);
    format!(
        "{:.3} {:.3} {:.3}",
        c.r.clamp(0.0, 1.0),
        c.g.clamp(0.0, 1.0),
        c.b.clamp(0.0, 1.0)
    )
}

fn append_pdf_clip_group(
    out: &mut String,
    group: &usvg::Group,
    acc: tiny_skia::Transform,
    depth: usize,
) {
    if depth > MAX_SVG_DEPTH {
        return;
    }
    let next = acc.pre_concat(group.transform());
    for child in group.children() {
        match child {
            usvg::Node::Path(path) if path.is_visible() => {
                append_pdf_cm(out, next);
                append_tiny_skia_path_ops(out, path.data());
                let rule_op = match path.fill().map(usvg::Fill::rule) {
                    Some(usvg::FillRule::EvenOdd) => "W* n\n",
                    _ => "W n\n",
                };
                out.push_str(rule_op);
            }
            usvg::Node::Group(sub) => append_pdf_clip_group(out, sub, next, depth + 1),
            usvg::Node::Text(text) => {
                append_pdf_clip_group(out, text.flattened(), next, depth + 1);
            }
            _ => {}
        }
    }
}

fn emit_pdf_path_fill(
    out: &mut String,
    path: &usvg::Path,
    group_opacity: f32,
    states: &mut Vec<(bool, u8)>,
) {
    let Some(fill) = path.fill() else {
        return;
    };
    let usvg::Paint::Color(color) = fill.paint() else {
        return;
    };
    let alpha = (fill.opacity().get() * group_opacity).clamp(0.0, 1.0);
    if alpha <= 1e-4 {
        return;
    }
    out.push_str("q\n");
    if let Some(gs) = register_pdf_opacity(states, alpha) {
        let _ = writeln!(out, "/GS{gs} gs");
    }
    let _ = writeln!(out, "{} rg", pdf_rgb(*color));
    append_tiny_skia_path_ops(out, path.data());
    let op = match fill.rule() {
        usvg::FillRule::NonZero => "f\nQ\n",
        usvg::FillRule::EvenOdd => "f*\nQ\n",
    };
    out.push_str(op);
}

fn emit_pdf_path_stroke(
    out: &mut String,
    path: &usvg::Path,
    group_opacity: f32,
    states: &mut Vec<(bool, u8)>,
) {
    let Some(stroke) = path.stroke() else {
        return;
    };
    let usvg::Paint::Color(color) = stroke.paint() else {
        return;
    };
    let alpha = (stroke.opacity().get() * group_opacity).clamp(0.0, 1.0);
    if alpha <= 1e-4 {
        return;
    }
    out.push_str("q\n");
    if let Some(gs) = register_pdf_opacity(states, alpha) {
        let _ = writeln!(out, "/GS{gs} gs");
    }
    let cap = match stroke.linecap() {
        usvg::LineCap::Butt => 0,
        usvg::LineCap::Round => 1,
        usvg::LineCap::Square => 2,
    };
    let join = match stroke.linejoin() {
        usvg::LineJoin::Miter | usvg::LineJoin::MiterClip => 0,
        usvg::LineJoin::Round => 1,
        usvg::LineJoin::Bevel => 2,
    };
    let _ = write!(
        out,
        "{} RG {:.4} w {cap} J {join} j {:.3} M ",
        pdf_rgb(*color),
        stroke.width().get(),
        stroke.miterlimit().get()
    );
    if let Some(dash) = stroke.dasharray()
        && !dash.is_empty()
    {
        out.push('[');
        for (idx, val) in dash.iter().enumerate() {
            if idx > 0 {
                out.push(' ');
            }
            let _ = write!(out, "{:.3}", val.max(0.0));
        }
        let _ = write!(out, "] {:.3} d ", stroke.dashoffset().max(0.0));
    }
    out.push('\n');
    append_tiny_skia_path_ops(out, path.data());
    out.push_str("S\nQ\n");
}

fn emit_pdf_group_vectors(
    out: &mut String,
    group: &usvg::Group,
    parent_opacity: f32,
    states: &mut Vec<(bool, u8)>,
    depth: usize,
) {
    if depth > MAX_SVG_DEPTH {
        return;
    }
    let needs_q = !group.transform().is_identity() || group.clip_path().is_some();
    if needs_q {
        out.push_str("q\n");
        append_pdf_cm(out, group.transform());
        if let Some(cp) = group.clip_path() {
            append_pdf_clip_group(out, cp.root(), cp.transform(), depth + 1);
        }
    }
    let opacity = (parent_opacity * group.opacity().get()).clamp(0.0, 1.0);
    for child in group.children() {
        match child {
            usvg::Node::Group(sub) => emit_pdf_group_vectors(out, sub, opacity, states, depth + 1),
            usvg::Node::Path(path) if path.is_visible() => {
                if path.paint_order() == usvg::PaintOrder::FillAndStroke {
                    emit_pdf_path_fill(out, path, opacity, states);
                    emit_pdf_path_stroke(out, path, opacity, states);
                } else {
                    emit_pdf_path_stroke(out, path, opacity, states);
                    emit_pdf_path_fill(out, path, opacity, states);
                }
            }
            usvg::Node::Text(text) => {
                emit_pdf_group_vectors(out, text.flattened(), opacity, states, depth + 1);
            }
            _ => {}
        }
    }
    if needs_q {
        out.push_str("Q\n");
    }
}

/// Emits raw `svg_bytes` directly as PDF vector paths inside `page_box = [x, y, width, height]`
/// rotated around its center by `angle_degrees` when vector-compatible.
pub fn try_append_svg_bytes_pdf_vectors(
    out: &mut String,
    svg_bytes: &[u8],
    page_box: [f64; 4],
    angle_degrees: f64,
    states: &mut Vec<(bool, u8)>,
) -> bool {
    let Some(tree) = parse_svg_tree(svg_bytes) else {
        return false;
    };
    if !tree_is_pdf_vector_compatible(&tree) {
        return false;
    }
    let src_w = f64::from(tree.size().width());
    let src_h = f64::from(tree.size().height());
    let [x, y, width, height] = page_box;
    if !src_w.is_finite()
        || !src_h.is_finite()
        || src_w <= 0.0
        || src_h <= 0.0
        || !width.is_finite()
        || !height.is_finite()
        || width <= 0.0
        || height <= 0.0
    {
        return false;
    }
    let sx = width / src_w;
    let sy = height / src_h;
    let center_x = x + width * 0.5;
    let center_y = y + height * 0.5;
    let (sin, cos) = angle_degrees.to_radians().sin_cos();
    let a = sx * cos;
    let b = sx * sin;
    let c = -sy * sin;
    let d = sy * cos;
    let e = center_x - 0.5 * width * cos + 0.5 * height * sin;
    let f = center_y - 0.5 * width * sin - 0.5 * height * cos;
    let _ = writeln!(
        out,
        "q {a:.6} {b:.6} {c:.6} {d:.6} {e:.4} {f:.4} cm 0 0 {src_w:.3} {src_h:.3} re W n"
    );
    emit_pdf_group_vectors(out, tree.root(), 1.0, states, 0);
    out.push_str("Q\n");
    true
}

/// Emits `image.svg_bytes` directly as PDF vector paths when vector-compatible, returning `true`
/// if emitted (so no raster Image XObject is required).
pub fn try_append_svg_pdf_vectors(
    out: &mut String,
    image: &PageImage,
    states: &mut Vec<(bool, u8)>,
) -> bool {
    let clean = image.sanitized();
    try_append_svg_bytes_pdf_vectors(
        out,
        &clean.svg_bytes,
        [clean.x, clean.y, clean.width, clean.height],
        clean.angle_degrees,
        states,
    )
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use flate2::Compression;
    use flate2::write::GzEncoder;

    use super::*;

    #[test]
    fn normalize_and_validate_svg_preserves_structure_and_handles_svgz_and_scripts() {
        let raw_svg = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 80 40"><defs><linearGradient id="grad"><stop offset="0%" stop-color="#e63946"/><stop offset="100%" stop-color="#1d3557"/></linearGradient></defs><g id="grp"><path id="p1" fill="url(#grad)" d="M0 0 H80 V40 Z"/><text x="4" y="20">Vec</text></g></svg>"##;
        let info =
            normalize_and_validate_svg(raw_svg, MAX_IMAGE_SVG_BYTES).expect("clean SVG validates");
        assert_eq!(info.svg_bytes, raw_svg);
        assert!((info.intrinsic_width - 80.0).abs() < 1e-3);
        assert!((info.intrinsic_height - 40.0).abs() < 1e-3);

        let mut ids = HashSet::new();
        collect_svg_ids(std::str::from_utf8(&info.svg_bytes).unwrap(), &mut ids);
        assert!(ids.contains("grad"));
        assert!(ids.contains("grp"));
        assert!(ids.contains("p1"));

        let mut gz = GzEncoder::new(Vec::new(), Compression::default());
        gz.write_all(raw_svg).unwrap();
        let compressed = gz.finish().unwrap();
        assert!(looks_like_svg_bytes(&compressed));
        let gz_info = normalize_and_validate_svg(&compressed, MAX_IMAGE_SVG_BYTES)
            .expect("SVGZ decompresses cleanly");
        assert_eq!(gz_info.svg_bytes, raw_svg);

        let scripted = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" onload="alert(1)"><script>alert(1)</script><rect id="safe" width="20" height="20" onclick="evil()"/><a href="javascript:alert(1)"><path d="M0 0 L10 10"/></a></svg>"#;
        let scrubbed = normalize_and_validate_svg(scripted, MAX_IMAGE_SVG_BYTES)
            .expect("scripted SVG scrubs cleanly");
        let text = std::str::from_utf8(&scrubbed.svg_bytes).unwrap();
        assert!(!text.contains("<script"));
        assert!(!text.contains("onload="));
        assert!(!text.contains("onclick="));
        assert!(!text.contains("javascript:"));
        assert!(text.contains("<rect"));

        assert!(normalize_and_validate_svg(b"<not-an-svg/>", MAX_IMAGE_SVG_BYTES).is_err());
    }

    #[test]
    fn append_embedded_svg_item_scopes_colliding_ids_without_corrupting_structure() {
        let svg_doc = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><defs><linearGradient id="grad"><stop offset="0%" stop-color="#f00"/></linearGradient><path id="logo" d="M2 2 H22 V22 Z"/></defs><rect width="24" height="24" fill="url(#grad)"/><use href="#logo"/></svg>"##;
        let first = PageImage {
            x: 10.0,
            y: 12.0,
            width: 48.0,
            height: 48.0,
            svg_bytes: Arc::new(svg_doc.to_vec()),
            ..PageImage::default()
        };
        let second = PageImage {
            x: 80.0,
            y: 12.0,
            width: 48.0,
            height: 48.0,
            angle_degrees: 20.0,
            svg_bytes: Arc::new(svg_doc.to_vec()),
            ..PageImage::default()
        };

        let mut combined = String::from(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"200\" height=\"100\" viewBox=\"0 0 200 100\">",
        );
        let colliding: HashSet<String> = ["grad".to_string(), "logo".to_string()]
            .into_iter()
            .collect();
        append_embedded_svg_item(&mut combined, &first, &colliding, 0);
        append_embedded_svg_item(&mut combined, &second, &colliding, 1);
        combined.push_str("</svg>");

        assert!(combined.contains("id=\"pc-svg-0-grad\""));
        assert!(combined.contains("id=\"pc-svg-1-grad\""));
        assert!(combined.contains("url(#pc-svg-0-grad)"));
        assert!(combined.contains("url(#pc-svg-1-grad)"));
        assert!(combined.contains("href=\"#pc-svg-0-logo\""));
        assert!(combined.contains("href=\"#pc-svg-1-logo\""));
        assert!(!combined.contains("id=\"grad\""));
        assert!(!combined.contains("id=\"logo\""));
        assert!(parse_svg_tree(combined.as_bytes()).is_some());
    }

    #[test]
    fn render_svg_transformed_and_premultiplied_produce_visible_pixels() {
        let svg_doc = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><rect x="2" y="2" width="16" height="16" fill="#2a9d8f"/></svg>"##;
        let premul =
            render_svg_to_rgba_premultiplied(svg_doc, 40, 40, None).expect("render premul");
        assert_eq!(premul.len(), 40 * 40 * 4);
        assert!(premul.as_chunks::<4>().0.iter().any(|px| px[3] > 200));

        let unmul = render_svg_transformed_unmultiplied(
            svg_doc,
            [0.0, 0.0, 32.0, 32.0],
            0.0,
            [0, 0],
            32,
            32,
        )
        .expect("render transformed");
        assert_eq!(unmul.len(), 32 * 32 * 4);
        assert!(
            unmul
                .as_chunks::<4>()
                .0
                .iter()
                .any(|px| px[1] > 100 && px[3] > 200)
        );
    }

    #[test]
    fn append_embedded_svg_box_preserves_sub_8pt_dimensions() {
        let svg_doc = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 11 14"><path d="M0 0 H11 V14 Z"/></svg>"##;
        let mut combined = String::from(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"50\" height=\"50\" viewBox=\"0 0 50 50\">",
        );
        let ids = HashSet::new();
        assert!(append_embedded_svg_box(
            &mut combined,
            svg_doc,
            [12.25, 8.5, 5.5, 7.2],
            0.0,
            &ids,
            0,
        ));
        combined.push_str("</svg>");
        assert!(
            combined.contains("width=\"5.5\" height=\"7.2\""),
            "expected exact sub-8pt dimensions, got: {combined}"
        );
        assert!(parse_svg_tree(combined.as_bytes()).is_some());
    }
}

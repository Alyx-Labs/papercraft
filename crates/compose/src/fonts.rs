//! Shared font database, safe OS system font discovery, bounded loading caches,
//! and crisp alpha preview rasterization for PaperCraft text rendering and export.

use std::collections::{HashMap, HashSet};
#[cfg(not(target_arch = "wasm32"))]
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

use papercraft_doc::{TextFont, TextItem, sanitize_font_family_name};
use resvg::usvg::fontdb;

/// Maximum bytes accepted when reading a single system font file from disk (32 MiB).
pub const MAX_SYSTEM_FONT_BYTES: u64 = 32 * 1024 * 1024;
#[cfg(not(target_arch = "wasm32"))]
const MAX_FILE_BYTES_CACHE_ENTRIES: usize = 64;
#[cfg(not(target_arch = "wasm32"))]
const MAX_FILE_BYTES_CACHE_TOTAL_BYTES: usize = 64 * 1024 * 1024;
const MAX_FONTDUE_CACHE_ENTRIES: usize = 64;
const MAX_PREVIEW_CHARS: usize = 64;

type FontdueCacheMap = HashMap<(String, bool, bool), (u64, Option<Arc<fontdue::Font>>)>;

struct SystemFontCatalogIndex {
    list: Arc<[SystemFontFamilyInfo]>,
    by_lower: HashMap<String, usize>,
}

impl SystemFontCatalogIndex {
    fn from_list(list: Arc<[SystemFontFamilyInfo]>) -> Self {
        let mut by_lower = HashMap::with_capacity(list.len());
        for (idx, info) in list.iter().enumerate() {
            by_lower.insert(info.name.to_ascii_lowercase(), idx);
        }
        Self { list, by_lower }
    }

    fn get_by_family(&self, clean: &str) -> Option<&SystemFontFamilyInfo> {
        let idx = *self.by_lower.get(&clean.to_ascii_lowercase())?;
        self.list.get(idx)
    }
}

/// Summary metadata for one installed system font family.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SystemFontFamilyInfo {
    pub name: String,
    pub monospaced: bool,
    pub has_bold: bool,
    pub has_italic: bool,
}

/// Safely loaded font file bytes and collection face index for one OS font face.
#[derive(Clone, Debug)]
pub struct SystemFontFaceData {
    pub family: String,
    pub bytes: Arc<Vec<u8>>,
    pub face_index: u32,
    pub is_bold_face: bool,
    pub is_italic_face: bool,
}

/// Resolved style variants for a single system font family.
#[derive(Clone, Debug)]
pub struct SystemFontFamilyVariants {
    pub canonical_name: String,
    pub monospaced: bool,
    pub regular: SystemFontFaceData,
    pub bold: Option<SystemFontFaceData>,
    pub italic: Option<SystemFontFaceData>,
    pub bold_italic: Option<SystemFontFaceData>,
}

/// Resolves the effective `(fallback_builtin, optional_system_family)` for a styled run.
#[must_use]
pub(crate) fn resolve_run_font<'a>(
    item: &'a TextItem,
    run_font: Option<TextFont>,
    run_family: Option<&'a str>,
) -> (TextFont, Option<&'a str>) {
    if let Some(family) = run_family {
        (run_font.unwrap_or(item.font), Some(family))
    } else if let Some(font) = run_font {
        (font, None)
    } else {
        (item.font, item.font_family.as_deref())
    }
}

/// Returns the process-wide shared `fontdb::Database` populated with embedded Roboto
/// faces plus OS system fonts on native targets.
pub(crate) fn shared_font_database() -> Arc<fontdb::Database> {
    static FONTS: OnceLock<Arc<fontdb::Database>> = OnceLock::new();
    Arc::clone(FONTS.get_or_init(|| {
        let mut fonts = fontdb::Database::new();
        fonts.load_font_data(crate::ROBOTO_REGULAR_TTF.to_vec());
        fonts.load_font_data(crate::ROBOTO_BOLD_TTF.to_vec());
        fonts.load_font_data(crate::ROBOTO_ITALIC_TTF.to_vec());
        fonts.load_font_data(crate::ROBOTO_BOLD_ITALIC_TTF.to_vec());
        #[cfg(not(target_arch = "wasm32"))]
        fonts.load_system_fonts();
        #[cfg(target_os = "android")]
        {
            fonts.load_fonts_dir("/system/fonts");
            fonts.load_fonts_dir("/product/fonts");
            fonts.load_fonts_dir("/vendor/fonts");
        }
        fonts.set_sans_serif_family("Roboto");
        Arc::new(fonts)
    }))
}

#[cfg(not(target_arch = "wasm32"))]
fn is_disk_face(source: &fontdb::Source) -> Option<PathBuf> {
    match source {
        fontdb::Source::File(path) => Some(path.clone()),
        fontdb::Source::SharedFile(path, _) => Some(path.clone()),
        fontdb::Source::Binary(_) => None,
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn should_skip_family_name(name: &str) -> bool {
    name.starts_with('.') || name.starts_with('@')
}

#[cfg(not(target_arch = "wasm32"))]
fn catalog_index_cell() -> &'static OnceLock<SystemFontCatalogIndex> {
    static CATALOG_INDEX: OnceLock<SystemFontCatalogIndex> = OnceLock::new();
    &CATALOG_INDEX
}

fn catalog_index() -> &'static SystemFontCatalogIndex {
    #[cfg(target_arch = "wasm32")]
    {
        static EMPTY: OnceLock<SystemFontCatalogIndex> = OnceLock::new();
        EMPTY.get_or_init(|| SystemFontCatalogIndex::from_list(Arc::from([])))
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        catalog_index_cell()
            .get_or_init(|| SystemFontCatalogIndex::from_list(build_system_font_catalog()))
    }
}

/// Returns the cached OS system font catalog if it has already been scanned, without blocking.
///
/// Returns `Some(empty)` immediately on WebAssembly where OS font enumeration is unavailable.
#[must_use]
pub fn try_cached_system_font_families() -> Option<Arc<[SystemFontFamilyInfo]>> {
    #[cfg(target_arch = "wasm32")]
    {
        Some(Arc::from([]))
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        catalog_index_cell().get().map(|idx| Arc::clone(&idx.list))
    }
}

/// Lists all discovered OS system font families sorted alphabetically (case-insensitive).
///
/// Returns an empty slice on WebAssembly where direct OS font enumeration is unavailable.
#[must_use]
pub fn list_system_font_families() -> Arc<[SystemFontFamilyInfo]> {
    Arc::clone(&catalog_index().list)
}

#[cfg(not(target_arch = "wasm32"))]
fn build_system_font_catalog() -> Arc<[SystemFontFamilyInfo]> {
    let db = shared_font_database();
    let mut by_key: HashMap<String, SystemFontFamilyInfo> = HashMap::new();
    for face in db.faces() {
        if is_disk_face(&face.source).is_none() {
            continue;
        }
        let Some((raw_name, _)) = face.families.first() else {
            continue;
        };
        let Some(clean_name) = sanitize_font_family_name(raw_name) else {
            continue;
        };
        if should_skip_family_name(&clean_name) {
            continue;
        }
        let key = clean_name.to_ascii_lowercase();
        let is_bold = face.weight.0 >= 600;
        let is_italic = matches!(face.style, fontdb::Style::Italic | fontdb::Style::Oblique);
        by_key
            .entry(key)
            .and_modify(|info| {
                info.monospaced |= face.monospaced;
                info.has_bold |= is_bold;
                info.has_italic |= is_italic;
            })
            .or_insert(SystemFontFamilyInfo {
                name: clean_name,
                monospaced: face.monospaced,
                has_bold: is_bold,
                has_italic: is_italic,
            });
    }
    let mut list: Vec<SystemFontFamilyInfo> = by_key.into_values().collect();
    list.sort_by(|a, b| {
        a.name
            .to_ascii_lowercase()
            .cmp(&b.name.to_ascii_lowercase())
            .then_with(|| a.name.cmp(&b.name))
    });
    Arc::from(list)
}

/// Returns `true` when `family` matches an installed OS system font (case-insensitively).
#[must_use]
pub fn system_font_exists(family: &str) -> bool {
    let Some(clean) = sanitize_font_family_name(family) else {
        return false;
    };
    catalog_index().get_by_family(&clean).is_some()
}

#[cfg(not(target_arch = "wasm32"))]
struct FontBytesCache {
    entries: HashMap<PathBuf, (u64, Arc<Vec<u8>>)>,
    total_bytes: usize,
    seq: u64,
}

#[cfg(not(target_arch = "wasm32"))]
impl FontBytesCache {
    fn new() -> Self {
        Self {
            entries: HashMap::new(),
            total_bytes: 0,
            seq: 0,
        }
    }

    fn get(&mut self, path: &PathBuf) -> Option<Arc<Vec<u8>>> {
        let entry = self.entries.get_mut(path)?;
        self.seq = self.seq.saturating_add(1);
        entry.0 = self.seq;
        Some(Arc::clone(&entry.1))
    }

    fn insert(&mut self, path: PathBuf, bytes: Arc<Vec<u8>>) {
        let added = bytes.len();
        if let Some((_, prev)) = self.entries.remove(&path) {
            self.total_bytes = self.total_bytes.saturating_sub(prev.len());
        }
        while !self.entries.is_empty()
            && (self.entries.len() >= MAX_FILE_BYTES_CACHE_ENTRIES
                || self.total_bytes.saturating_add(added) > MAX_FILE_BYTES_CACHE_TOTAL_BYTES)
        {
            let Some(old_key) = self
                .entries
                .iter()
                .min_by_key(|(_, (used, _))| *used)
                .map(|(k, _)| k.clone())
            else {
                break;
            };
            if let Some((_, removed)) = self.entries.remove(&old_key) {
                self.total_bytes = self.total_bytes.saturating_sub(removed.len());
            }
        }
        self.seq = self.seq.saturating_add(1);
        self.total_bytes = self.total_bytes.saturating_add(added);
        self.entries.insert(path, (self.seq, bytes));
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn read_font_file_bytes_cached(path: &PathBuf) -> Option<Arc<Vec<u8>>> {
    static CACHE: OnceLock<Mutex<FontBytesCache>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(FontBytesCache::new()));
    if let Ok(mut guard) = cache.lock()
        && let Some(bytes) = guard.get(path)
    {
        return Some(bytes);
    }

    let metadata = std::fs::metadata(path).ok()?;
    if !metadata.is_file() || metadata.len() == 0 || metadata.len() > MAX_SYSTEM_FONT_BYTES {
        return None;
    }
    let bytes = Arc::new(std::fs::read(path).ok()?);

    if let Ok(mut guard) = cache.lock() {
        guard.insert(path.clone(), Arc::clone(&bytes));
    }
    Some(bytes)
}

#[cfg(not(target_arch = "wasm32"))]
fn resolve_canonical_system_family(db: &fontdb::Database, family: &str) -> Option<String> {
    let clean = sanitize_font_family_name(family)?;
    if let Some(info) = catalog_index().get_by_family(&clean) {
        return Some(info.name.clone());
    }
    for face in db.faces() {
        if is_disk_face(&face.source).is_none() {
            continue;
        }
        if let Some((raw, _)) = face
            .families
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(&clean))
        {
            return sanitize_font_family_name(raw);
        }
    }
    None
}

/// Safely loads the closest installed OS font face matching `(family, bold, italic)`.
#[cfg(target_arch = "wasm32")]
#[must_use]
pub fn load_system_font_face(
    _family: &str,
    _bold: bool,
    _italic: bool,
) -> Option<SystemFontFaceData> {
    None
}

/// Safely loads the closest installed OS font face matching `(family, bold, italic)`.
#[cfg(not(target_arch = "wasm32"))]
#[must_use]
pub fn load_system_font_face(family: &str, bold: bool, italic: bool) -> Option<SystemFontFaceData> {
    let db = shared_font_database();
    let canonical = resolve_canonical_system_family(&db, family)?;
    let weight = if bold {
        fontdb::Weight::BOLD
    } else {
        fontdb::Weight::NORMAL
    };
    let style = if italic {
        fontdb::Style::Italic
    } else {
        fontdb::Style::Normal
    };
    let query = fontdb::Query {
        families: &[fontdb::Family::Name(&canonical)],
        weight,
        style,
        stretch: fontdb::Stretch::Normal,
    };
    let face_id = db.query(&query)?;
    let face = db.face(face_id)?;
    let path = is_disk_face(&face.source)?;
    let bytes = read_font_file_bytes_cached(&path)?;
    Some(SystemFontFaceData {
        family: canonical,
        bytes,
        face_index: face.index,
        is_bold_face: face.weight.0 >= 600,
        is_italic_face: matches!(face.style, fontdb::Style::Italic | fontdb::Style::Oblique),
    })
}

fn is_distinct_face(base: &SystemFontFaceData, candidate: &SystemFontFaceData) -> bool {
    !Arc::ptr_eq(&base.bytes, &candidate.bytes) || base.face_index != candidate.face_index
}

/// Loads regular plus any distinct bold, italic, and bold-italic faces for `family`.
#[must_use]
pub fn load_system_font_family_variants(family: &str) -> Option<SystemFontFamilyVariants> {
    let regular = load_system_font_face(family, false, false)?;
    let canonical_name = regular.family.clone();
    let monospaced = catalog_index()
        .get_by_family(&canonical_name)
        .is_some_and(|info| info.monospaced);
    let bold = load_system_font_face(&canonical_name, true, false)
        .filter(|face| is_distinct_face(&regular, face));
    let italic = load_system_font_face(&canonical_name, false, true)
        .filter(|face| is_distinct_face(&regular, face));
    let bold_italic = load_system_font_face(&canonical_name, true, true).filter(|face| {
        is_distinct_face(&regular, face)
            && bold.as_ref().is_none_or(|b| is_distinct_face(b, face))
            && italic.as_ref().is_none_or(|i| is_distinct_face(i, face))
    });
    Some(SystemFontFamilyVariants {
        canonical_name,
        monospaced,
        regular,
        bold,
        italic,
        bold_italic,
    })
}

fn fontdue_cache() -> (&'static Mutex<FontdueCacheMap>, &'static Mutex<u64>) {
    static CACHE: OnceLock<Mutex<FontdueCacheMap>> = OnceLock::new();
    static SEQ: OnceLock<Mutex<u64>> = OnceLock::new();
    (
        CACHE.get_or_init(|| Mutex::new(HashMap::new())),
        SEQ.get_or_init(|| Mutex::new(0)),
    )
}

fn peek_cached_fontdue_font(
    clean: &str,
    bold: bool,
    italic: bool,
) -> Option<Option<Arc<fontdue::Font>>> {
    let key = (clean.to_ascii_lowercase(), bold, italic);
    let (cache, _) = fontdue_cache();
    let map = cache.lock().ok()?;
    map.get(&key).map(|(_, font)| font.clone())
}

/// Resolves and caches a `fontdue::Font` for an installed system font family.
///
/// Returns `None` when `font_family` is `None`, missing on this device, or unparseable,
/// allowing callers to fall back cleanly to the bundled Roboto typeface.
pub(crate) fn resolve_fontdue_font(
    font_family: Option<&str>,
    bold: bool,
    italic: bool,
) -> Option<Arc<fontdue::Font>> {
    let clean = font_family.and_then(sanitize_font_family_name)?;
    let key = (clean.to_ascii_lowercase(), bold, italic);
    let (cache, seq_lock) = fontdue_cache();
    if let Ok(mut map) = cache.lock()
        && let Some(entry) = map.get_mut(&key)
    {
        if let Ok(mut seq) = seq_lock.lock() {
            *seq = seq.saturating_add(1);
            entry.0 = *seq;
        }
        return entry.1.clone();
    }

    let parsed = load_system_font_face(&clean, bold, italic).and_then(|face| {
        let settings = fontdue::FontSettings {
            collection_index: face.face_index,
            ..fontdue::FontSettings::default()
        };
        fontdue::Font::from_bytes(face.bytes.as_slice(), settings)
            .ok()
            .map(Arc::new)
    });

    if let Ok(mut map) = cache.lock() {
        if !map.contains_key(&key) && map.len() >= MAX_FONTDUE_CACHE_ENTRIES {
            let evict_key = map
                .iter()
                .min_by_key(|(_, (used, _))| *used)
                .map(|(k, _)| k.clone());
            if let Some(old_key) = evict_key {
                map.remove(&old_key);
            }
        }
        let next_seq = seq_lock
            .lock()
            .map(|mut s| {
                *s = s.saturating_add(1);
                *s
            })
            .unwrap_or(0);
        map.insert(key, (next_seq, parsed.clone()));
    }
    parsed
}

struct PreviewGlyph {
    metrics: fontdue::Metrics,
    bitmap: Vec<u8>,
    x_f32: f32,
}

fn blit_preview_glyphs(
    glyphs: &[PreviewGlyph],
    out_w: u32,
    height: u32,
    baseline: f32,
) -> Option<Vec<u8>> {
    let buf_len = (out_w as usize).saturating_mul(height as usize);
    let mut alpha = vec![0_u8; buf_len];
    let mut any_ink = false;
    for g in glyphs {
        if g.metrics.width == 0 || g.metrics.height == 0 {
            continue;
        }
        let left = (g.x_f32 + g.metrics.xmin as f32).round() as i32;
        let top = (baseline - g.metrics.ymin as f32 - g.metrics.height as f32).round() as i32;
        for row in 0..g.metrics.height {
            let dy = top + row as i32;
            if dy < 0 || dy >= height as i32 {
                continue;
            }
            blit_preview_glyph_row(g, row, left, dy as usize, out_w, &mut alpha, &mut any_ink);
        }
    }
    any_ink.then_some(alpha)
}

fn blit_preview_glyph_row(
    g: &PreviewGlyph,
    row: usize,
    left: i32,
    dy: usize,
    out_w: u32,
    alpha: &mut [u8],
    any_ink: &mut bool,
) {
    let w_usize = out_w as usize;
    for col in 0..g.metrics.width {
        let dx = left + col as i32;
        if dx < 0 || dx >= out_w as i32 {
            continue;
        }
        let src_idx = row.saturating_mul(g.metrics.width).saturating_add(col);
        let Some(&cov) = g.bitmap.get(src_idx) else {
            continue;
        };
        if cov == 0 {
            continue;
        }
        let dst_idx = dy.saturating_mul(w_usize).saturating_add(dx as usize);
        if let Some(slot) = alpha.get_mut(dst_idx) {
            *slot = (*slot).max(cov);
            *any_ink = true;
        }
    }
}

fn apply_right_edge_fade(alpha: &mut [u8], out_w: u32, height: u32) {
    if out_w < 8 {
        return;
    }
    let fade_w = 18_u32.min(out_w / 2).max(4);
    let start_x = out_w.saturating_sub(fade_w);
    let w_usize = out_w as usize;
    for x in start_x..out_w {
        let remain = out_w.saturating_sub(x) as f32 / fade_w as f32;
        let scale = remain.clamp(0.0, 1.0);
        for y in 0..height {
            let idx = (y as usize)
                .saturating_mul(w_usize)
                .saturating_add(x as usize);
            if let Some(slot) = alpha.get_mut(idx) {
                *slot = (f32::from(*slot) * scale).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
}

fn preview_font_covers_text(font: &fontdue::Font, clean_text: &str) -> bool {
    let fallback = crate::text_font();
    let mut supported_non_ws = 0usize;
    let mut distinct_alnum_chars = HashSet::new();
    let mut distinct_alnum_glyphs = HashSet::new();

    for ch in clean_text.chars() {
        if ch.is_whitespace() {
            continue;
        }
        let glyph_idx = font.lookup_glyph_index(ch);
        if ch.is_alphanumeric() {
            if glyph_idx == 0 {
                return false;
            }
            supported_non_ws += 1;
            distinct_alnum_chars.insert(ch.to_lowercase().next().unwrap_or(ch));
            distinct_alnum_glyphs.insert(glyph_idx);
        } else if glyph_idx != 0 {
            supported_non_ws += 1;
        } else if fallback.is_some_and(|fb| fb.has_glyph(ch)) {
            continue;
        } else {
            return false;
        }
    }

    if supported_non_ws == 0 {
        return false;
    }
    if distinct_alnum_chars.len() >= 2 && distinct_alnum_glyphs.len() < 2 {
        return false;
    }
    true
}

fn preview_whitespace_advance(
    font: &fontdue::Font,
    fallback: Option<&fontdue::Font>,
    ch: char,
    size: f32,
) -> f32 {
    let raw = if font.has_glyph(ch) {
        font.metrics(ch, size).advance_width
    } else if let Some(fb) = fallback
        && fb.has_glyph(ch)
    {
        fb.metrics(ch, size).advance_width
    } else {
        size * 0.28
    };
    if raw.is_finite() { raw.max(0.0) } else { 0.0 }
}

fn rasterize_preview_char(
    font: &fontdue::Font,
    fallback: Option<&fontdue::Font>,
    ch: char,
    size: f32,
) -> Option<(fontdue::Metrics, Vec<u8>)> {
    let raster_font = if font.has_glyph(ch) {
        font
    } else if let Some(fb) = fallback
        && fb.has_glyph(ch)
    {
        fb
    } else {
        return None;
    };
    let (metrics, bitmap) = raster_font.rasterize(ch, size);
    if ch.is_alphanumeric()
        && (metrics.width == 0 || metrics.height == 0 || !bitmap.iter().any(|&v| v > 0))
    {
        return None;
    }
    Some((metrics, bitmap))
}

struct PreviewLayoutBounds {
    glyphs: Vec<PreviewGlyph>,
    max_right: f32,
    min_y: f32,
    max_y: f32,
    clipped: bool,
}

fn layout_preview_glyphs(
    font: &fontdue::Font,
    clean_text: &str,
    size: f32,
    max_w: u32,
) -> Option<PreviewLayoutBounds> {
    let fallback_font = crate::text_font();
    let mut glyphs = Vec::new();
    let mut pen_x = 0.0_f32;
    let mut max_right = 0.0_f32;
    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    let mut clipped = false;

    for ch in clean_text.chars() {
        if ch.is_whitespace() {
            let adv = preview_whitespace_advance(font, fallback_font, ch, size);
            pen_x += adv;
            max_right = max_right.max(pen_x);
            if pen_x > max_w as f32 + size {
                clipped = true;
                break;
            }
            continue;
        }
        let (metrics, bitmap) = rasterize_preview_char(font, fallback_font, ch, size)?;
        let adv = if metrics.advance_width.is_finite() {
            metrics.advance_width.max(0.0)
        } else {
            0.0
        };
        let gx_left = pen_x + metrics.xmin as f32;
        let gx_right = gx_left + metrics.width as f32;
        if metrics.width > 0 && metrics.height > 0 {
            min_y = min_y.min(metrics.ymin as f32);
            max_y = max_y.max((metrics.ymin + metrics.height as i32) as f32);
        }
        max_right = max_right.max(gx_right).max(pen_x + adv);
        glyphs.push(PreviewGlyph {
            metrics,
            bitmap,
            x_f32: pen_x,
        });
        pen_x += adv;
        if pen_x > max_w as f32 + size {
            clipped = true;
            break;
        }
    }

    if max_right > max_w as f32 {
        clipped = true;
    }
    Some(PreviewLayoutBounds {
        glyphs,
        max_right,
        min_y,
        max_y,
        clipped,
    })
}

pub(crate) fn rasterize_font_preview_with_font(
    font: &fontdue::Font,
    text: &str,
    font_size_px: f32,
    max_width_px: u32,
    height_px: u32,
) -> Option<(u32, u32, Vec<u8>)> {
    if !font_size_px.is_finite() {
        return None;
    }
    let clean_text: String = text
        .chars()
        .filter(|ch| !ch.is_control())
        .take(MAX_PREVIEW_CHARS)
        .collect();
    if clean_text.trim().is_empty() || !preview_font_covers_text(font, &clean_text) {
        return None;
    }
    let size = font_size_px.clamp(8.0, 96.0);
    let max_w = max_width_px.clamp(16, 1024);
    let height = height_px.clamp(12, 128);
    let layout = layout_preview_glyphs(font, &clean_text, size, max_w)?;

    let out_w = (layout.max_right.ceil() as i64).clamp(1, i64::from(max_w)) as u32;
    let baseline = if let Some(lm) = font.horizontal_line_metrics(size)
        && lm.ascent.is_finite()
        && lm.descent.is_finite()
    {
        let span = (lm.ascent - lm.descent).max(1.0);
        (height as f32 - span) * 0.5 + lm.ascent
    } else if layout.min_y.is_finite() && layout.max_y.is_finite() {
        let ink_h = (layout.max_y - layout.min_y).max(1.0);
        (height as f32 - ink_h) * 0.5 + layout.max_y
    } else {
        height as f32 * 0.72
    };

    let mut alpha = blit_preview_glyphs(&layout.glyphs, out_w, height, baseline)?;
    if layout.clipped {
        apply_right_edge_fade(&mut alpha, out_w, height);
    }
    Some((out_w, height, alpha))
}

/// Rasterizes a tight single-line grayscale alpha bitmap preview of `text` using the
/// installed system font `family`, suitable for tinting to any theme foreground color.
///
/// Returns `Some((width_px, height_px, alpha))` or `None` when the font is unavailable,
/// missing glyphs for `text`, hostile/empty, or produces zero visible coverage.
#[must_use]
pub fn rasterize_font_preview_alpha(
    family: &str,
    text: &str,
    font_size_px: f32,
    max_width_px: u32,
    height_px: u32,
) -> Option<(u32, u32, Vec<u8>)> {
    if !font_size_px.is_finite() || text.trim().is_empty() {
        return None;
    }
    let size = font_size_px.clamp(8.0, 96.0);
    let clean_family = sanitize_font_family_name(family)?;
    let font = match peek_cached_fontdue_font(&clean_family, false, false) {
        Some(Some(cached)) => cached,
        Some(None) => return None,
        None => {
            let face = load_system_font_face(&clean_family, false, false)?;
            let settings = fontdue::FontSettings {
                collection_index: face.face_index,
                scale: size,
                load_substitutions: false,
            };
            Arc::new(fontdue::Font::from_bytes(face.bytes.as_slice(), settings).ok()?)
        }
    };
    rasterize_font_preview_with_font(&font, text, font_size_px, max_width_px, height_px)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn missing_and_hostile_font_names_return_none() {
        assert!(!system_font_exists(""));
        assert!(!system_font_exists("DefinitelyNonExistentFontXYZ12345"));
        assert!(load_system_font_face("DefinitelyNonExistentFontXYZ12345", false, false).is_none());
        assert!(load_system_font_family_variants("DefinitelyNonExistentFontXYZ12345").is_none());
        assert!(rasterize_font_preview_alpha("MissingFontXYZ", "Preview", 14.0, 200, 24).is_none());
        assert!(rasterize_font_preview_alpha("Arial", "   ", 14.0, 200, 24).is_none());
        assert!(rasterize_font_preview_alpha("Arial", "Hi", f32::NAN, 200, 24).is_none());
    }

    #[test]
    fn preview_rejects_missing_alphanumeric_glyphs_instead_of_rasterizing_notdef() {
        let roboto = crate::text_font().expect("bundled Roboto font");
        let valid = rasterize_font_preview_with_font(roboto, "Roboto", 14.0, 240, 26)
            .expect("Roboto must cover its own name");
        assert!(valid.0 > 0 && valid.1 == 26);
        assert!(valid.2.iter().any(|&a| a > 0));

        assert!(
            rasterize_font_preview_with_font(
                roboto,
                "\u{11AC0}\u{11AC1}\u{11AC2}\u{11AC3}",
                14.0,
                240,
                26
            )
            .is_none(),
            "missing script glyphs must fall back instead of rasterizing .notdef boxes"
        );
        assert!(
            rasterize_font_preview_with_font(roboto, "Roboto \u{11AC0}", 14.0, 240, 26).is_none(),
            "partial missing alphanumeric glyphs must fall back cleanly"
        );
        assert!(rasterize_font_preview_with_font(roboto, "   ", 14.0, 240, 26).is_none());
        assert!(rasterize_font_preview_with_font(roboto, "\u{11AF8}", 14.0, 240, 26).is_none());
    }

    #[test]
    fn run_glyph_font_falls_back_only_for_missing_system_glyphs() {
        let roboto = crate::text_font().expect("bundled Roboto font");
        let bold = crate::text_font_variant(true, false).expect("bundled Roboto Bold");
        let sys_pair = crate::RunGlyphFont::new(roboto, bold, true);
        let (present_font, present_fb) = sys_pair.resolve_char('A');
        assert!(std::ptr::eq(present_font, roboto));
        assert!(!present_fb);

        let (missing_font, missing_fb) = sys_pair.resolve_char('\u{11AC0}');
        assert!(std::ptr::eq(missing_font, bold));
        assert!(missing_fb);

        let builtin_pair = crate::RunGlyphFont::new(roboto, bold, false);
        let (builtin_font, builtin_fb) = builtin_pair.resolve_char('\u{11AC0}');
        assert!(std::ptr::eq(builtin_font, roboto));
        assert!(!builtin_fb);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn system_font_catalog_lists_and_rasterizes_installed_font() {
        let families = list_system_font_families();
        if families.is_empty() {
            return;
        }
        for pair in families.windows(2) {
            assert!(pair[0].name.to_ascii_lowercase() <= pair[1].name.to_ascii_lowercase());
            assert!(!pair[0].name.starts_with('.') && !pair[0].name.starts_with('@'));
        }
        let first = &families[0];
        assert!(system_font_exists(&first.name));
        let loaded = load_system_font_family_variants(&first.name)
            .expect("first listed font should load safely");
        assert!(!loaded.regular.bytes.is_empty());

        // Find a font that has ASCII glyphs for preview test, and verify fonts lacking
        // alphanumeric name glyphs return None instead of .notdef boxes.
        let mut saw_ascii_preview = false;
        for info in families.iter().take(48) {
            let Some(face) = load_system_font_face(&info.name, false, false) else {
                continue;
            };
            let settings = fontdue::FontSettings {
                collection_index: face.face_index,
                load_substitutions: false,
                ..fontdue::FontSettings::default()
            };
            let Ok(parsed) = fontdue::Font::from_bytes(face.bytes.as_slice(), settings) else {
                continue;
            };
            let covers_name = info
                .name
                .chars()
                .filter(|ch| ch.is_alphanumeric())
                .all(|ch| parsed.has_glyph(ch));
            let preview = rasterize_font_preview_alpha(&info.name, &info.name, 14.0, 240, 26);
            if !covers_name {
                assert!(
                    preview.is_none(),
                    "font `{}` lacks name glyphs and must not rasterize .notdef preview",
                    info.name
                );
            } else if let Some((w, h, alpha)) = preview {
                assert!(w > 0 && w <= 240);
                assert_eq!(h, 26);
                assert_eq!(alpha.len(), (w * h) as usize);
                assert!(alpha.iter().any(|&a| a > 0));
                saw_ascii_preview = true;
            }
        }
        if !saw_ascii_preview {
            for info in families.iter().take(24) {
                if let Some((w, h, alpha)) =
                    rasterize_font_preview_alpha(&info.name, &info.name, 14.0, 240, 26)
                {
                    assert!(w > 0 && w <= 240);
                    assert_eq!(h, 26);
                    assert_eq!(alpha.len(), (w * h) as usize);
                    assert!(alpha.iter().any(|&a| a > 0));
                    break;
                }
            }
        }
    }
}

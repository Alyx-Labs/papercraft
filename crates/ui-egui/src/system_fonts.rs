//! Background OS system font discovery, unified async font worker, dynamic
//! `egui::FontDefinitions` registration, and width-independent 1:1 physical-pixel
//! typeface preview texture caching.

#[cfg(not(target_arch = "wasm32"))]
use std::collections::VecDeque;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::{Condvar, Mutex, mpsc};

use egui::{Color32, FontFamily, FontId, Rect};
#[cfg(not(target_arch = "wasm32"))]
use egui::{ColorImage, Mesh, TextureHandle, TextureOptions, pos2};
use papercraft_doc::{TextFont, sanitize_font_family_name};
#[cfg(not(target_arch = "wasm32"))]
use papercraft_engine::SystemFontFamilyVariants;
use papercraft_engine::{
    SystemFontFaceData, SystemFontFamilyInfo, load_system_font_family_variants,
};

const MAX_REGISTERED_UI_SYSTEM_FONTS: usize = 48;
#[cfg(not(target_arch = "wasm32"))]
const MAX_PREVIEW_ENTRIES: usize = 256;
#[cfg(not(target_arch = "wasm32"))]
const CANONICAL_PREVIEW_MAX_WIDTH_PT: f32 = 288.0;
#[cfg(not(target_arch = "wasm32"))]
const MAX_PREVIEW_UPLOADS_PER_FRAME: usize = 16;
#[cfg(not(target_arch = "wasm32"))]
const PREVIEW_FADE_WIDTH_PT: f32 = 16.0;
const REGISTERED_SYSTEM_FONTS_DATA_ID: &str = "papercraft_registered_system_fonts";
const FONT_GENERATION_DATA_ID: &str = "papercraft_system_font_generation";

type FontBlob = Arc<dyn AsRef<[u8]> + Send + Sync>;

/// Reads the live set of registered system font family keys (lowercased) from `ctx`.
#[must_use]
pub(crate) fn registered_families_from_ctx(ctx: &egui::Context) -> Arc<HashSet<String>> {
    ctx.data(|d| {
        d.get_temp::<Arc<HashSet<String>>>(egui::Id::unique(REGISTERED_SYSTEM_FONTS_DATA_ID))
    })
    .unwrap_or_default()
}

/// Reads the monotonic system-font registration generation counter from `ctx`.
#[must_use]
pub(crate) fn font_generation_from_ctx(ctx: &egui::Context) -> u64 {
    ctx.data(|d| d.get_temp::<u64>(egui::Id::unique(FONT_GENERATION_DATA_ID)))
        .unwrap_or(0)
}

fn publish_registered_families_to_ctx(
    ctx: &egui::Context,
    set: &Arc<HashSet<String>>,
    generation: u64,
) {
    let cloned = Arc::clone(set);
    ctx.data_mut(|d| {
        d.insert_temp(egui::Id::unique(REGISTERED_SYSTEM_FONTS_DATA_ID), cloned);
        d.insert_temp(egui::Id::unique(FONT_GENERATION_DATA_ID), generation);
    });
}

struct CatalogReadyData {
    families: Arc<[SystemFontFamilyInfo]>,
    names_lower: Vec<String>,
    by_lower: HashMap<String, usize>,
}

impl CatalogReadyData {
    fn from_list(families: Arc<[SystemFontFamilyInfo]>) -> Self {
        let mut names_lower = Vec::with_capacity(families.len());
        let mut by_lower = HashMap::with_capacity(families.len());
        for (idx, info) in families.iter().enumerate() {
            let lower = info.name.to_ascii_lowercase();
            by_lower.insert(lower.clone(), idx);
            names_lower.push(lower);
        }
        Self {
            families,
            names_lower,
            by_lower,
        }
    }

    fn empty() -> Self {
        Self::from_list(Arc::from([]))
    }
}

#[derive(Default)]
enum CatalogState {
    #[default]
    Idle,
    #[cfg(not(target_arch = "wasm32"))]
    Loading(mpsc::Receiver<Arc<[SystemFontFamilyInfo]>>),
    Ready(CatalogReadyData),
}

/// Asynchronous, O(1)-indexed catalog of installed OS system font families.
///
/// Never blocks the UI thread on OS font scanning; lookup methods return optimistic/default
/// results while discovery is still running.
#[derive(Default)]
pub(crate) struct SystemFontCatalog {
    state: CatalogState,
    ready_gen: u64,
}

impl SystemFontCatalog {
    /// Starts scanning OS system fonts once on a background thread (instant empty on WASM).
    ///
    /// Reuses an already-populated compose cache immediately without spawning a thread.
    pub(crate) fn ensure_catalog_started(&mut self, ctx: &egui::Context) {
        if !matches!(self.state, CatalogState::Idle) {
            return;
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = ctx;
            self.state = CatalogState::Ready(CatalogReadyData::empty());
            self.ready_gen = self.ready_gen.wrapping_add(1);
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            if let Some(cached) = papercraft_engine::try_cached_system_font_families() {
                self.state = CatalogState::Ready(CatalogReadyData::from_list(cached));
                self.ready_gen = self.ready_gen.wrapping_add(1);
                return;
            }
            let (tx, rx) = mpsc::channel();
            let repaint_ctx = ctx.clone();
            let spawned = std::thread::Builder::new()
                .name("papercraft-font-scan".to_string())
                .spawn(move || {
                    let list = papercraft_engine::list_system_font_families();
                    let _ = tx.send(list);
                    repaint_ctx.request_repaint();
                });
            if spawned.is_ok() {
                self.state = CatalogState::Loading(rx);
            }
        }
    }

    /// Polls any in-flight catalog scan without blocking the UI thread.
    pub(crate) fn poll_catalog(&mut self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        if let CatalogState::Loading(rx) = &self.state {
            match rx.try_recv() {
                Ok(list) => {
                    self.state = CatalogState::Ready(CatalogReadyData::from_list(list));
                    self.ready_gen = self.ready_gen.wrapping_add(1);
                    return true;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.state = CatalogState::Ready(CatalogReadyData::empty());
                    self.ready_gen = self.ready_gen.wrapping_add(1);
                    return true;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        false
    }

    #[must_use]
    pub(crate) fn is_loading(&self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        {
            matches!(self.state, CatalogState::Loading(_))
        }
        #[cfg(target_arch = "wasm32")]
        {
            false
        }
    }

    #[cfg(test)]
    #[must_use]
    pub(crate) fn is_ready(&self) -> bool {
        matches!(self.state, CatalogState::Ready(_))
    }

    #[must_use]
    pub(crate) fn ready_gen(&self) -> u64 {
        self.ready_gen
    }

    #[must_use]
    pub(crate) fn families(&self) -> &[SystemFontFamilyInfo] {
        match &self.state {
            CatalogState::Ready(data) => data.families.as_ref(),
            _ => &[],
        }
    }

    #[must_use]
    pub(crate) fn names_lower(&self) -> &[String] {
        match &self.state {
            CatalogState::Ready(data) => &data.names_lower,
            _ => &[],
        }
    }

    /// Returns `true` when `family` is installed according to the ready catalog, or
    /// optimistically `true` while discovery has not finished so the UI thread never blocks.
    #[must_use]
    pub(crate) fn is_installed(&self, family: &str) -> bool {
        let Some(clean) = sanitize_font_family_name(family) else {
            return false;
        };
        match &self.state {
            CatalogState::Ready(data) => data.by_lower.contains_key(&clean.to_ascii_lowercase()),
            _ => true,
        }
    }

    #[must_use]
    pub(crate) fn is_monospaced(&self, family: &str) -> bool {
        let Some(clean) = sanitize_font_family_name(family) else {
            return false;
        };
        match &self.state {
            CatalogState::Ready(data) => data
                .by_lower
                .get(&clean.to_ascii_lowercase())
                .and_then(|&idx| data.families.get(idx))
                .is_some_and(|info| info.monospaced),
            _ => false,
        }
    }

    #[cfg(test)]
    fn set_ready_for_test(&mut self, list: Arc<[SystemFontFamilyInfo]>) {
        self.state = CatalogState::Ready(CatalogReadyData::from_list(list));
        self.ready_gen = self.ready_gen.wrapping_add(1);
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct PreviewCacheKey {
    family_lower: String,
    height_px: u32,
    font_size_dpx: u32,
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Debug)]
struct PreviewJob {
    key: PreviewCacheKey,
    family: String,
    font_size_px: f32,
    max_width_px: u32,
    height_px: u32,
}

#[cfg(not(target_arch = "wasm32"))]
type PreviewAlphaBitmap = (u32, u32, Vec<u8>);
#[cfg(not(target_arch = "wasm32"))]
type CompletedPreview = (PreviewCacheKey, Option<PreviewAlphaBitmap>);

#[cfg(not(target_arch = "wasm32"))]
struct PreviewCacheEntry {
    texture: Option<TextureHandle>,
    last_used_seq: u64,
}

/// Bounded, width-independent LRU cache of crisp physical-pixel typeface preview masks.
///
/// Cache misses enqueue background rasterization requests instead of doing disk I/O or
/// glyph rasterization on the UI thread.
#[derive(Default)]
pub(crate) struct FontPreviewCache {
    #[cfg(not(target_arch = "wasm32"))]
    entries: HashMap<PreviewCacheKey, PreviewCacheEntry>,
    #[cfg(not(target_arch = "wasm32"))]
    seq: u64,
    #[cfg(not(target_arch = "wasm32"))]
    last_pass_nr: u64,
    #[cfg(not(target_arch = "wasm32"))]
    frame_requests: Vec<PreviewJob>,
}

#[cfg(not(target_arch = "wasm32"))]
struct PreviewQuad {
    x0: f32,
    x1: f32,
    y0: f32,
    y1: f32,
    u0: f32,
    u1: f32,
    left_color: Color32,
    right_color: Color32,
}

#[cfg(not(target_arch = "wasm32"))]
fn push_preview_quad(mesh: &mut Mesh, q: PreviewQuad) {
    let base = mesh.vertices.len() as u32;
    mesh.vertices.push(egui::epaint::Vertex {
        pos: pos2(q.x0, q.y0),
        uv: pos2(q.u0, 0.0),
        color: q.left_color,
    });
    mesh.vertices.push(egui::epaint::Vertex {
        pos: pos2(q.x1, q.y0),
        uv: pos2(q.u1, 0.0),
        color: q.right_color,
    });
    mesh.vertices.push(egui::epaint::Vertex {
        pos: pos2(q.x1, q.y1),
        uv: pos2(q.u1, 1.0),
        color: q.right_color,
    });
    mesh.vertices.push(egui::epaint::Vertex {
        pos: pos2(q.x0, q.y1),
        uv: pos2(q.u0, 1.0),
        color: q.left_color,
    });
    mesh.add_triangle(base, base + 1, base + 2);
    mesh.add_triangle(base, base + 2, base + 3);
}

#[cfg(not(target_arch = "wasm32"))]
fn paint_cropped_preview_texture(
    painter: &egui::Painter,
    tex: &TextureHandle,
    rect: Rect,
    ppp: f32,
    fg: Color32,
) {
    let [tw, th] = tex.size();
    if tw == 0 || th == 0 {
        return;
    }
    let max_w_px = (rect.width().max(1.0) * ppp).floor().max(1.0);
    let clipped = (tw as f32) > max_w_px + 0.5;
    let visible_w_px = (tw as f32).min(max_w_px);
    let u_max = (visible_w_px / tw as f32).clamp(0.0, 1.0);
    let min_x = (rect.left() * ppp).round() / ppp;
    let min_y = ((rect.center().y * ppp) - (th as f32) * 0.5).round() / ppp;
    let paint_w = visible_w_px / ppp;
    let paint_h = th as f32 / ppp;
    let y0 = min_y;
    let y1 = min_y + paint_h;

    let mut mesh = Mesh::with_texture(tex.id());
    if !clipped {
        push_preview_quad(
            &mut mesh,
            PreviewQuad {
                x0: min_x,
                x1: min_x + paint_w,
                y0,
                y1,
                u0: 0.0,
                u1: 1.0,
                left_color: fg,
                right_color: fg,
            },
        );
    } else {
        let fade_w_pt = PREVIEW_FADE_WIDTH_PT.min(paint_w * 0.5).max(0.0);
        let solid_w_pt = (paint_w - fade_w_pt).max(0.0);
        let u_split = if paint_w > 0.0 {
            u_max * (solid_w_pt / paint_w)
        } else {
            u_max
        };
        let x_split = min_x + solid_w_pt;
        if solid_w_pt > 0.0 {
            push_preview_quad(
                &mut mesh,
                PreviewQuad {
                    x0: min_x,
                    x1: x_split,
                    y0,
                    y1,
                    u0: 0.0,
                    u1: u_split,
                    left_color: fg,
                    right_color: fg,
                },
            );
        }
        if fade_w_pt > 0.0 {
            push_preview_quad(
                &mut mesh,
                PreviewQuad {
                    x0: x_split,
                    x1: min_x + paint_w,
                    y0,
                    y1,
                    u0: u_split,
                    u1: u_max,
                    left_color: fg,
                    right_color: Color32::TRANSPARENT,
                },
            );
        }
    }
    painter.add(egui::Shape::mesh(mesh));
}

fn truncate_preview_label(
    painter: &egui::Painter,
    label: &str,
    font: &FontId,
    max_w: f32,
) -> String {
    let full = painter.layout_no_wrap(label.to_owned(), font.clone(), Color32::WHITE);
    if full.size().x <= max_w {
        return label.to_owned();
    }
    let ellipsis = "…";
    let chars: Vec<char> = label.chars().collect();
    let mut lo = 1usize;
    let mut hi = chars.len();
    let mut best = 0usize;
    while lo <= hi {
        let mid = lo + (hi - lo) / 2;
        let mut candidate: String = chars.iter().take(mid).collect();
        candidate.push_str(ellipsis);
        let w = painter
            .layout_no_wrap(candidate, font.clone(), Color32::WHITE)
            .size()
            .x;
        if w <= max_w {
            best = mid;
            lo = mid.saturating_add(1);
        } else {
            let Some(next_hi) = mid.checked_sub(1) else {
                break;
            };
            hi = next_hi;
        }
    }
    if best == 0 {
        ellipsis.to_owned()
    } else {
        let mut out: String = chars.iter().take(best).collect();
        out.push_str(ellipsis);
        out
    }
}

fn paint_fallback_preview_label(
    painter: &egui::Painter,
    family: &str,
    rect: Rect,
    font_size: f32,
    fg: Color32,
) {
    let clipped = painter.with_clip_rect(rect);
    let font = FontId::proportional(font_size);
    let text = truncate_preview_label(&clipped, family, &font, rect.width().max(0.0));
    clipped.text(
        rect.left_center(),
        egui::Align2::LEFT_CENTER,
        text,
        font,
        fg,
    );
}

impl FontPreviewCache {
    #[cfg(not(target_arch = "wasm32"))]
    fn sync_pass(&mut self, pass_nr: u64) {
        if self.last_pass_nr != pass_nr {
            self.last_pass_nr = pass_nr;
            self.frame_requests.clear();
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn evict_if_full(&mut self) {
        while self.entries.len() >= MAX_PREVIEW_ENTRIES {
            let oldest = self
                .entries
                .iter()
                .min_by_key(|(_, entry)| entry.last_used_seq)
                .map(|(k, _)| k.clone());
            let Some(key) = oldest else {
                break;
            };
            self.entries.remove(&key);
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn take_frame_requests(&mut self) -> Vec<PreviewJob> {
        std::mem::take(&mut self.frame_requests)
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn ingest_completed_preview(
        &mut self,
        ctx: &egui::Context,
        key: PreviewCacheKey,
        bitmap: Option<PreviewAlphaBitmap>,
    ) {
        if let Some(existing) = self.entries.get_mut(&key) {
            self.seq = self.seq.saturating_add(1);
            existing.last_used_seq = self.seq;
            return;
        }
        let tex = bitmap.map(|(w, h, alpha)| {
            let pixels: Vec<Color32> = alpha.into_iter().map(Color32::from_white_alpha).collect();
            let image = ColorImage::new([w as usize, h as usize], pixels);
            ctx.load_texture(
                format!("font_preview_{}_{}", key.family_lower, key.height_px),
                image,
                TextureOptions::LINEAR,
            )
        });
        self.evict_if_full();
        self.seq = self.seq.saturating_add(1);
        self.entries.insert(
            key,
            PreviewCacheEntry {
                texture: tex,
                last_used_seq: self.seq,
            },
        );
    }

    #[cfg(all(test, not(target_arch = "wasm32")))]
    fn insert_entry_for_test(&mut self, key: PreviewCacheKey, texture: Option<TextureHandle>) {
        if let Some(existing) = self.entries.get_mut(&key) {
            self.seq = self.seq.saturating_add(1);
            existing.last_used_seq = self.seq;
            existing.texture = texture;
            return;
        }
        self.evict_if_full();
        self.seq = self.seq.saturating_add(1);
        self.entries.insert(
            key,
            PreviewCacheEntry {
                texture,
                last_used_seq: self.seq,
            },
        );
    }

    /// Paints `family` rendered in its real typeface inside `rect` at exact 1:1 physical pixels.
    ///
    /// Never blocks the UI thread: cache misses enqueue a background rasterization request and
    /// immediately paint a clipped proportional fallback label.
    pub(crate) fn paint_font_preview_row_label(
        &mut self,
        ui: &egui::Ui,
        family: &str,
        rect: Rect,
        fg: Color32,
        font_size: f32,
    ) {
        #[cfg(target_arch = "wasm32")]
        {
            paint_fallback_preview_label(ui.painter(), family, rect, font_size, fg);
            return;
        }

        #[cfg(not(target_arch = "wasm32"))]
        {
            let ctx = ui.ctx();
            self.sync_pass(ctx.cumulative_pass_nr());

            let ppp = crate::icons::sanitize_pixels_per_point(ctx.pixels_per_point());
            let height_px = (rect.height().max(1.0) * ppp).round().clamp(12.0, 128.0) as u32;
            let font_size_px = (font_size * ppp).clamp(8.0, 96.0);
            let key = PreviewCacheKey {
                family_lower: family.to_ascii_lowercase(),
                height_px,
                font_size_dpx: (font_size_px * 10.0).round() as u32,
            };

            if let Some(entry) = self.entries.get_mut(&key) {
                self.seq = self.seq.saturating_add(1);
                entry.last_used_seq = self.seq;
                if let Some(ref tex) = entry.texture {
                    paint_cropped_preview_texture(ui.painter(), tex, rect, ppp, fg);
                    return;
                }
            } else if !self.frame_requests.iter().any(|job| job.key == key) {
                let max_width_px = (CANONICAL_PREVIEW_MAX_WIDTH_PT * ppp)
                    .round()
                    .clamp(16.0, 1024.0) as u32;
                self.frame_requests.push(PreviewJob {
                    key,
                    family: family.to_string(),
                    font_size_px,
                    max_width_px,
                    height_px,
                });
            }

            paint_fallback_preview_label(ui.painter(), family, rect, font_size, fg);
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
struct FontWorkerState {
    high_priority_loads: VecDeque<(String, String)>,
    pending_previews: VecDeque<PreviewJob>,
    active_preview_key: Option<PreviewCacheKey>,
    completed_loads: Vec<(String, Option<SystemFontFamilyVariants>)>,
    completed_previews: Vec<CompletedPreview>,
    shutdown: bool,
}

#[cfg(not(target_arch = "wasm32"))]
impl FontWorkerState {
    fn new() -> Self {
        Self {
            high_priority_loads: VecDeque::new(),
            pending_previews: VecDeque::new(),
            active_preview_key: None,
            completed_loads: Vec::new(),
            completed_previews: Vec::new(),
            shutdown: false,
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
enum WorkerTask {
    LoadFamily(String, String),
    RasterPreview(PreviewJob),
    Shutdown,
}

#[cfg(not(target_arch = "wasm32"))]
struct FontWorkerHandle {
    shared: Arc<(Mutex<FontWorkerState>, Condvar)>,
}

#[cfg(not(target_arch = "wasm32"))]
impl FontWorkerHandle {
    fn spawn(ctx: egui::Context) -> Option<Self> {
        let shared = Arc::new((Mutex::new(FontWorkerState::new()), Condvar::new()));
        let worker_shared = Arc::clone(&shared);
        let spawned = std::thread::Builder::new()
            .name("papercraft-font-worker".to_string())
            .spawn(move || run_font_worker_loop(&worker_shared, ctx));
        spawned.ok().map(|_| Self { shared })
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Drop for FontWorkerHandle {
    fn drop(&mut self) {
        let (lock, cvar) = &*self.shared;
        if let Ok(mut state) = lock.lock() {
            state.shutdown = true;
            state.high_priority_loads.clear();
            state.pending_previews.clear();
            cvar.notify_all();
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn next_font_worker_task(state: &mut FontWorkerState) -> Option<WorkerTask> {
    if state.shutdown {
        return Some(WorkerTask::Shutdown);
    }
    if let Some((key_lower, family)) = state.high_priority_loads.pop_front() {
        return Some(WorkerTask::LoadFamily(key_lower, family));
    }
    if let Some(job) = state.pending_previews.pop_front() {
        state.active_preview_key = Some(job.key.clone());
        return Some(WorkerTask::RasterPreview(job));
    }
    None
}

#[cfg(not(target_arch = "wasm32"))]
fn run_font_worker_loop(
    shared: &Arc<(Mutex<FontWorkerState>, Condvar)>,
    repaint_ctx: egui::Context,
) {
    let (lock, cvar) = &**shared;
    loop {
        let task = {
            let Ok(mut state) = lock.lock() else {
                return;
            };
            loop {
                if let Some(task) = next_font_worker_task(&mut state) {
                    break task;
                }
                match cvar.wait(state) {
                    Ok(next_state) => state = next_state,
                    Err(_) => return,
                }
            }
        };

        match task {
            WorkerTask::Shutdown => return,
            WorkerTask::LoadFamily(key_lower, family) => {
                let loaded = load_system_font_family_variants(&family);
                if let Ok(mut state) = lock.lock() {
                    if state.shutdown {
                        return;
                    }
                    state.completed_loads.push((key_lower, loaded));
                }
                repaint_ctx.request_repaint();
            }
            WorkerTask::RasterPreview(job) => {
                let bitmap = papercraft_engine::rasterize_font_preview_alpha(
                    &job.family,
                    &job.family,
                    job.font_size_px,
                    job.max_width_px,
                    job.height_px,
                );
                if let Ok(mut state) = lock.lock() {
                    if state.active_preview_key.as_ref() == Some(&job.key) {
                        state.active_preview_key = None;
                    }
                    if state.shutdown {
                        return;
                    }
                    state.completed_previews.push((job.key, bitmap));
                }
                repaint_ctx.request_repaint();
            }
        }
    }
}

/// Returns the deterministic `egui::FontFamily::Name` key for an installed system font variant.
#[must_use]
pub(crate) fn sys_font_family_key(family: &str, bold: bool, italic: bool) -> String {
    let suffix = match (bold, italic) {
        (false, false) => "r",
        (true, false) => "b",
        (false, true) => "i",
        (true, true) => "bi",
    };
    format!("SysFont:{}:{suffix}", family.to_ascii_lowercase())
}

/// Resolves an `egui::FontId` for `(font, font_family, size, bold, italic)`.
///
/// Only references `FontFamily::Name("SysFont:...")` when the family is currently registered
/// in `registered`, falling back cleanly to bundled Roboto / Monospace otherwise.
#[must_use]
pub(crate) fn resolve_font_id(
    registered: &HashSet<String>,
    font: TextFont,
    font_family: Option<&str>,
    size: f32,
    bold: bool,
    italic: bool,
) -> FontId {
    if let Some(clean) = font_family.and_then(sanitize_font_family_name) {
        let key = clean.to_ascii_lowercase();
        if registered.contains(&key) {
            return FontId::new(
                size,
                FontFamily::Name(sys_font_family_key(&key, bold, italic).into()),
            );
        }
    }
    let family = match (font, bold, italic) {
        (TextFont::Sans, false, false) => FontFamily::Name("RichSansRegular".into()),
        (TextFont::Sans, true, false) => FontFamily::Name("RichSansBold".into()),
        (TextFont::Sans, false, true) => FontFamily::Name("RichSansItalic".into()),
        (TextFont::Sans, true, true) => FontFamily::Name("RichSansBoldItalic".into()),
        (TextFont::Monospace, false, false) => FontFamily::Monospace,
        (TextFont::Monospace, true, false) => FontFamily::Name("RichMonoBold".into()),
        (TextFont::Monospace, false, true) => FontFamily::Name("RichMonoItalic".into()),
        (TextFont::Monospace, true, true) => FontFamily::Name("RichMonoBoldItalic".into()),
    };
    FontId::new(size, family)
}

/// Manages dynamic registration of OS system fonts into `egui::Context` alongside
/// the background font catalog, unified font worker, and preview bitmap cache.
#[derive(Default)]
pub(crate) struct SystemFontUiManager {
    base_fonts: Option<egui::FontDefinitions>,
    prop_fallback: Vec<String>,
    registered_families: Arc<HashSet<String>>,
    missing_families: HashSet<String>,
    loading_families: HashSet<String>,
    generation: u64,
    last_scanned_doc_rev: Option<u64>,
    #[cfg(not(target_arch = "wasm32"))]
    worker: Option<FontWorkerHandle>,
    pub(crate) catalog: SystemFontCatalog,
    pub(crate) previews: FontPreviewCache,
}

impl SystemFontUiManager {
    /// Stores the base bundled + platform Unicode `FontDefinitions` created during startup.
    pub(crate) fn set_base_fonts(
        &mut self,
        ctx: &egui::Context,
        defs: egui::FontDefinitions,
        prop_fallback: Vec<String>,
    ) {
        self.base_fonts = Some(defs);
        self.prop_fallback = prop_fallback;
        self.registered_families = Arc::new(HashSet::new());
        self.missing_families.clear();
        self.loading_families.clear();
        self.last_scanned_doc_rev = None;
        self.generation = self.generation.saturating_add(1);
        publish_registered_families_to_ctx(ctx, &self.registered_families, self.generation);
    }

    #[must_use]
    pub(crate) fn registered_families(&self) -> Arc<HashSet<String>> {
        Arc::clone(&self.registered_families)
    }

    #[must_use]
    pub(crate) fn generation(&self) -> u64 {
        self.generation
    }

    #[must_use]
    pub(crate) fn needs_doc_rescan(&self, doc_revision: u64) -> bool {
        self.last_scanned_doc_rev != Some(doc_revision)
    }

    pub(crate) fn mark_doc_scanned(&mut self, doc_revision: u64) {
        self.last_scanned_doc_rev = Some(doc_revision);
    }

    #[must_use]
    pub(crate) fn is_family_known_or_loading(&self, raw: &str) -> bool {
        let Some(clean) = sanitize_font_family_name(raw) else {
            return true;
        };
        let key_lower = clean.to_ascii_lowercase();
        self.registered_families.contains(&key_lower)
            || self.missing_families.contains(&key_lower)
            || self.loading_families.contains(&key_lower)
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn ensure_worker(&mut self, ctx: &egui::Context) -> Option<&FontWorkerHandle> {
        if self.worker.is_none() {
            self.worker = FontWorkerHandle::spawn(ctx.clone());
        }
        self.worker.as_ref()
    }

    /// Queues missing system font families for high-priority background loading.
    pub(crate) fn request_families_async(&mut self, ctx: &egui::Context, requested: &[String]) {
        #[cfg(target_arch = "wasm32")]
        {
            let _ = (ctx, requested);
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            if requested.is_empty() || self.base_fonts.is_none() {
                return;
            }
            let mut to_queue: Vec<(String, String)> = Vec::new();
            let projected_total = self
                .registered_families
                .len()
                .saturating_add(self.loading_families.len());
            let mut remaining = MAX_REGISTERED_UI_SYSTEM_FONTS.saturating_sub(projected_total);
            for raw in requested {
                if remaining == 0 {
                    break;
                }
                let Some(clean) = sanitize_font_family_name(raw) else {
                    continue;
                };
                let key_lower = clean.to_ascii_lowercase();
                if self.registered_families.contains(&key_lower)
                    || self.missing_families.contains(&key_lower)
                    || self.loading_families.contains(&key_lower)
                {
                    continue;
                }
                self.loading_families.insert(key_lower.clone());
                to_queue.push((key_lower, clean));
                remaining = remaining.saturating_sub(1);
            }
            if to_queue.is_empty() {
                return;
            }
            let Some(worker) = self.ensure_worker(ctx) else {
                for (key_lower, _) in to_queue {
                    self.loading_families.remove(&key_lower);
                }
                return;
            };
            let (lock, cvar) = &*worker.shared;
            if let Ok(mut state) = lock.lock() {
                for item in to_queue {
                    state.high_priority_loads.push_back(item);
                }
                cvar.notify_one();
            }
        }
    }

    /// Drains any completed background family loads, applying them in a single `set_fonts` call.
    pub(crate) fn poll_loaded_families(&mut self, ctx: &egui::Context) -> bool {
        #[cfg(target_arch = "wasm32")]
        {
            let _ = ctx;
            false
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let completed = {
                let Some(ref worker) = self.worker else {
                    return false;
                };
                let (lock, _) = &*worker.shared;
                let Ok(mut state) = lock.lock() else {
                    return false;
                };
                if state.completed_loads.is_empty() {
                    return false;
                }
                std::mem::take(&mut state.completed_loads)
            };

            let Some(mut defs) = self.base_fonts.clone() else {
                for (key_lower, _) in completed {
                    self.loading_families.remove(&key_lower);
                }
                return false;
            };

            let mut added_any = false;
            for (key_lower, variants_opt) in completed {
                self.loading_families.remove(&key_lower);
                if self.registered_families.contains(&key_lower) {
                    continue;
                }
                let Some(variants) = variants_opt else {
                    self.missing_families.insert(key_lower);
                    continue;
                };
                if self.registered_families.len() >= MAX_REGISTERED_UI_SYSTEM_FONTS {
                    continue;
                }
                Self::install_one_family_variants(
                    &mut defs,
                    &self.prop_fallback,
                    &key_lower,
                    &variants,
                );
                Arc::make_mut(&mut self.registered_families).insert(key_lower);
                added_any = true;
            }

            if added_any {
                self.base_fonts = Some(defs.clone());
                ctx.set_fonts(defs);
                self.generation = self.generation.saturating_add(1);
                publish_registered_families_to_ctx(ctx, &self.registered_families, self.generation);
            }
            added_any
        }
    }

    /// Uploads a bounded batch of completed background font preview bitmaps to GPU textures.
    pub(crate) fn poll_completed_previews(&mut self, ctx: &egui::Context) {
        #[cfg(target_arch = "wasm32")]
        {
            let _ = ctx;
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let (batch, has_more) = {
                let Some(ref worker) = self.worker else {
                    return;
                };
                let (lock, _) = &*worker.shared;
                let Ok(mut state) = lock.lock() else {
                    return;
                };
                if state.completed_previews.is_empty() {
                    return;
                }
                let take_n = state
                    .completed_previews
                    .len()
                    .min(MAX_PREVIEW_UPLOADS_PER_FRAME);
                let batch: Vec<_> = state.completed_previews.drain(..take_n).collect();
                let has_more = !state.completed_previews.is_empty();
                (batch, has_more)
            };

            for (key, bitmap) in batch {
                self.previews.ingest_completed_preview(ctx, key, bitmap);
            }
            if has_more {
                ctx.request_repaint();
            }
        }
    }

    /// Replaces the worker's pending preview queue with the visible uncached rows collected
    /// during the current frame. Call once per frame after all font popovers have rendered.
    pub(crate) fn flush_preview_requests(&mut self, ctx: &egui::Context) {
        #[cfg(target_arch = "wasm32")]
        {
            let _ = ctx;
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let requests = self.previews.take_frame_requests();
            if requests.is_empty() && self.worker.is_none() {
                return;
            }
            let Some(worker) = self.ensure_worker(ctx) else {
                return;
            };
            let (lock, cvar) = &*worker.shared;
            if let Ok(mut state) = lock.lock() {
                state.pending_previews.clear();
                for job in requests {
                    let is_active = state.active_preview_key.as_ref() == Some(&job.key);
                    let is_completed = state
                        .completed_previews
                        .iter()
                        .any(|(done_key, _)| done_key == &job.key);
                    if !is_active && !is_completed {
                        state.pending_previews.push_back(job);
                    }
                }
                if !state.pending_previews.is_empty() {
                    cvar.notify_one();
                }
            }
        }
    }

    fn insert_face_data(
        defs: &mut egui::FontDefinitions,
        data_key: String,
        face: &SystemFontFaceData,
    ) {
        let raw: Arc<Vec<u8>> = Arc::clone(&face.bytes);
        let blob: FontBlob = raw;
        defs.font_data.insert(
            data_key,
            Arc::new(egui::FontData::from_blob(blob, face.face_index)),
        );
    }

    fn register_variant_chain(
        defs: &mut egui::FontDefinitions,
        prop_fallback: &[String],
        family_key: String,
        primary_data_key: String,
        roboto_fallback_key: &str,
    ) {
        let mut chain = Vec::with_capacity(prop_fallback.len() + 2);
        chain.push(primary_data_key);
        if defs.font_data.contains_key(roboto_fallback_key)
            && !prop_fallback.iter().any(|name| name == roboto_fallback_key)
        {
            chain.push(roboto_fallback_key.to_owned());
        }
        chain.extend(prop_fallback.iter().cloned());
        defs.families
            .insert(FontFamily::Name(family_key.into()), chain);
    }

    fn install_one_family_variants(
        defs: &mut egui::FontDefinitions,
        prop_fallback: &[String],
        key_lower: &str,
        variants: &papercraft_engine::SystemFontFamilyVariants,
    ) {
        let reg_data_key = format!("sysfont_data:{key_lower}:r");
        Self::insert_face_data(defs, reg_data_key.clone(), &variants.regular);

        let bold_data_key = if let Some(ref bold) = variants.bold {
            let k = format!("sysfont_data:{key_lower}:b");
            Self::insert_face_data(defs, k.clone(), bold);
            k
        } else {
            reg_data_key.clone()
        };
        let italic_data_key = if let Some(ref italic) = variants.italic {
            let k = format!("sysfont_data:{key_lower}:i");
            Self::insert_face_data(defs, k.clone(), italic);
            k
        } else {
            reg_data_key.clone()
        };
        let bold_italic_data_key = if let Some(ref bi) = variants.bold_italic {
            let k = format!("sysfont_data:{key_lower}:bi");
            Self::insert_face_data(defs, k.clone(), bi);
            k
        } else if variants.bold.is_some() {
            bold_data_key.clone()
        } else if variants.italic.is_some() {
            italic_data_key.clone()
        } else {
            reg_data_key.clone()
        };

        for (bold, italic, data_key, roboto_key) in [
            (false, false, reg_data_key, "roboto_regular"),
            (true, false, bold_data_key, "roboto_bold"),
            (false, true, italic_data_key, "roboto_italic"),
            (true, true, bold_italic_data_key, "roboto_bold_italic"),
        ] {
            Self::register_variant_chain(
                defs,
                prop_fallback,
                sys_font_family_key(key_lower, bold, italic),
                data_key,
                roboto_key,
            );
        }
    }

    /// Synchronously ensures every requested system font family that exists on this OS is loaded
    /// into `ctx`'s `FontDefinitions`. Returns `true` if at least one new family was installed.
    #[allow(dead_code)]
    pub(crate) fn ensure_families_installed(
        &mut self,
        ctx: &egui::Context,
        requested: &[String],
    ) -> bool {
        if requested.is_empty() || self.base_fonts.is_none() {
            return false;
        }
        let mut added_any = false;
        let Some(mut defs) = self.base_fonts.clone() else {
            return false;
        };

        for raw in requested {
            if self.registered_families.len() >= MAX_REGISTERED_UI_SYSTEM_FONTS {
                break;
            }
            let Some(clean) = sanitize_font_family_name(raw) else {
                continue;
            };
            let key_lower = clean.to_ascii_lowercase();
            if self.registered_families.contains(&key_lower)
                || self.missing_families.contains(&key_lower)
            {
                continue;
            }
            self.loading_families.remove(&key_lower);
            let Some(variants) = load_system_font_family_variants(&clean) else {
                self.missing_families.insert(key_lower);
                continue;
            };
            Self::install_one_family_variants(
                &mut defs,
                &self.prop_fallback,
                &key_lower,
                &variants,
            );
            Arc::make_mut(&mut self.registered_families).insert(key_lower);
            added_any = true;
        }

        if added_any {
            self.base_fonts = Some(defs.clone());
            ctx.set_fonts(defs);
            self.generation = self.generation.saturating_add(1);
            publish_registered_families_to_ctx(ctx, &self.registered_families, self.generation);
        }
        added_any
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn resolve_font_id_falls_back_when_family_unregistered() {
        let empty = HashSet::new();
        let fallback = resolve_font_id(
            &empty,
            TextFont::Sans,
            Some("MissingFont"),
            20.0,
            false,
            false,
        );
        assert_eq!(fallback.family, FontFamily::Name("RichSansRegular".into()));

        let mono_fb = resolve_font_id(
            &empty,
            TextFont::Monospace,
            Some("MissingFont"),
            16.0,
            false,
            false,
        );
        assert_eq!(mono_fb.family, FontFamily::Monospace);

        let mut registered = HashSet::new();
        registered.insert("georgia".to_string());
        let resolved = resolve_font_id(
            &registered,
            TextFont::Sans,
            Some("Georgia"),
            24.0,
            true,
            false,
        );
        assert_eq!(
            resolved.family,
            FontFamily::Name("SysFont:georgia:b".into())
        );
    }

    #[test]
    fn missing_family_is_memoized_and_never_panics() {
        let ctx = egui::Context::default();
        let mut mgr = SystemFontUiManager::default();
        mgr.set_base_fonts(&ctx, egui::FontDefinitions::default(), Vec::new());
        let gen_before = mgr.generation();
        assert!(!mgr.ensure_families_installed(&ctx, &["NoSuchFontXYZ98765".to_string()]));
        assert_eq!(mgr.generation(), gen_before);
        assert!(mgr.missing_families.contains("nosuchfontxyz98765"));
    }

    #[test]
    fn catalog_is_non_blocking_when_idle_and_indexed_when_ready() {
        let mut catalog = SystemFontCatalog::default();
        assert!(!catalog.is_ready());
        // Optimistic lookup when idle/loading must never block or report false.
        assert!(catalog.is_installed("AnyFontWhileIdle"));
        assert!(!catalog.is_installed("   "));
        assert!(!catalog.is_monospaced("AnyFontWhileIdle"));

        let gen0 = catalog.ready_gen();
        catalog.set_ready_for_test(Arc::from([
            SystemFontFamilyInfo {
                name: "Consolas".to_string(),
                monospaced: true,
                has_bold: true,
                has_italic: true,
            },
            SystemFontFamilyInfo {
                name: "Georgia".to_string(),
                monospaced: false,
                has_bold: true,
                has_italic: true,
            },
        ]));
        assert!(catalog.is_ready());
        assert!(catalog.ready_gen() > gen0);
        assert!(catalog.is_installed("consolas"));
        assert!(catalog.is_installed("GEORGIA"));
        assert!(!catalog.is_installed("MissingFont"));
        assert!(catalog.is_monospaced("CONSOLAS"));
        assert!(!catalog.is_monospaced("Georgia"));
        assert_eq!(catalog.names_lower(), &["consolas", "georgia"]);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn preview_cache_is_width_independent_and_lru_bounded() {
        let ctx = egui::Context::default();
        let mut cache = FontPreviewCache::default();
        let wide = Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(260.0, 30.0));
        let narrow = Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(150.0, 30.0));

        let mut raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                pos2(0.0, 0.0),
                egui::vec2(800.0, 600.0),
            )),
            ..Default::default()
        };
        raw.viewports
            .entry(egui::ViewportId::ROOT)
            .or_default()
            .native_pixels_per_point = Some(1.0);
        ctx.run_ui(raw, |ui| {
            cache.paint_font_preview_row_label(ui, "Georgia", wide, Color32::WHITE, 14.5);
            cache.paint_font_preview_row_label(ui, "Georgia", narrow, Color32::WHITE, 14.5);
        })
        .drop_without_applying_deltas();

        #[cfg(not(target_arch = "wasm32"))]
        {
            let requests = cache.take_frame_requests();
            assert_eq!(requests.len(), 1, "different widths must share one key");
        }

        // Fill beyond MAX_PREVIEW_ENTRIES and ensure LRU eviction enforces the cap.
        for i in 0..(MAX_PREVIEW_ENTRIES + 24) {
            cache.insert_entry_for_test(
                PreviewCacheKey {
                    family_lower: format!("font_{i}"),
                    height_px: 30,
                    font_size_dpx: 145,
                },
                None,
            );
        }
        assert_eq!(cache.entries.len(), MAX_PREVIEW_ENTRIES);
        assert!(!cache.entries.contains_key(&PreviewCacheKey {
            family_lower: "font_0".to_string(),
            height_px: 30,
            font_size_dpx: 145,
        }));
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn missing_preview_falls_back_to_ellipsis_label_without_requeueing() {
        let ctx = egui::Context::default();
        let mut cache = FontPreviewCache::default();
        let family = "Noto Sans Egyptian Hieroglyphs";
        let rect = Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(92.0, 30.0));
        let key = PreviewCacheKey {
            family_lower: family.to_ascii_lowercase(),
            height_px: 30,
            font_size_dpx: 145,
        };
        cache.insert_entry_for_test(key, None);

        let mut raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                pos2(0.0, 0.0),
                egui::vec2(800.0, 600.0),
            )),
            ..Default::default()
        };
        raw.viewports
            .entry(egui::ViewportId::ROOT)
            .or_default()
            .native_pixels_per_point = Some(1.0);
        let out = ctx.run_ui(raw, |ui| {
            cache.paint_font_preview_row_label(ui, family, rect, Color32::WHITE, 14.5);
        });
        let painted_text = out.shapes.iter().find_map(|cs| {
            if let egui::Shape::Text(ts) = &cs.shape {
                Some(ts.galley.job.text.clone())
            } else {
                None
            }
        });
        out.drop_without_applying_deltas();

        let label = painted_text.expect("fallback label should be painted");
        assert!(
            label.ends_with('…'),
            "expected ellipsis truncation on narrow rect, got `{label}`"
        );
        assert!(
            label.starts_with("Noto"),
            "expected readable prefix in fallback label, got `{label}`"
        );
        assert!(
            cache.take_frame_requests().is_empty(),
            "cached None preview entry must not re-enqueue a worker request"
        );
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn async_font_worker_memoizes_missing_and_shuts_down_cleanly() {
        let ctx = egui::Context::default();
        let mut mgr = SystemFontUiManager::default();
        mgr.set_base_fonts(&ctx, egui::FontDefinitions::default(), Vec::new());

        let missing = "DefinitelyMissingWorkerFontXYZ99".to_string();
        mgr.request_families_async(&ctx, std::slice::from_ref(&missing));
        assert!(mgr.is_family_known_or_loading(&missing));

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while mgr.loading_families.contains(&missing.to_ascii_lowercase())
            && std::time::Instant::now() < deadline
        {
            let _ = mgr.poll_loaded_families(&ctx);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(!mgr.loading_families.contains(&missing.to_ascii_lowercase()));
        assert!(mgr.missing_families.contains(&missing.to_ascii_lowercase()));

        let shared = mgr
            .worker
            .as_ref()
            .map(|w| Arc::clone(&w.shared))
            .expect("worker spawned");
        drop(mgr);
        let (lock, _) = &*shared;
        let state = lock.lock().expect("lock worker state");
        assert!(state.shutdown);
    }
}

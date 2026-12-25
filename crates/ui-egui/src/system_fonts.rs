//! Background OS system font discovery, dynamic `egui::FontDefinitions` registration,
//! and bounded 1:1 physical-pixel typeface preview texture caching.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::mpsc;

use egui::{
    Color32, ColorImage, FontFamily, FontId, Mesh, Rect, TextureHandle, TextureOptions, pos2,
};
use papercraft_doc::{TextFont, sanitize_font_family_name};
use papercraft_engine::{
    SystemFontFaceData, SystemFontFamilyInfo, load_system_font_family_variants,
    rasterize_font_preview_alpha,
};

const MAX_REGISTERED_UI_SYSTEM_FONTS: usize = 48;
const MAX_PREVIEW_ENTRIES: usize = 96;
const MAX_PREVIEW_RASTERS_PER_FRAME: usize = 6;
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

/// Asynchronous catalog of installed OS system font families.
#[derive(Default)]
pub(crate) enum SystemFontCatalog {
    #[default]
    Idle,
    #[cfg(not(target_arch = "wasm32"))]
    Loading(mpsc::Receiver<Arc<[SystemFontFamilyInfo]>>),
    Ready(Arc<[SystemFontFamilyInfo]>),
}

impl SystemFontCatalog {
    /// Starts scanning OS system fonts once on a background thread (instant empty on WASM).
    pub(crate) fn ensure_catalog_started(&mut self, ctx: &egui::Context) {
        if !matches!(self, Self::Idle) {
            return;
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = ctx;
            *self = Self::Ready(Arc::from([]));
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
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
                *self = Self::Loading(rx);
            } else {
                *self = Self::Ready(papercraft_engine::list_system_font_families());
            }
        }
    }

    /// Polls any in-flight catalog scan without blocking the UI thread.
    pub(crate) fn poll_catalog(&mut self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        if let Self::Loading(rx) = self {
            match rx.try_recv() {
                Ok(list) => {
                    *self = Self::Ready(list);
                    return true;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    *self = Self::Ready(Arc::from([]));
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
            matches!(self, Self::Loading(_))
        }
        #[cfg(target_arch = "wasm32")]
        {
            false
        }
    }

    #[must_use]
    pub(crate) fn families(&self) -> &[SystemFontFamilyInfo] {
        match self {
            Self::Ready(list) => list.as_ref(),
            _ => &[],
        }
    }

    #[must_use]
    pub(crate) fn is_installed(&self, family: &str) -> bool {
        let Some(clean) = sanitize_font_family_name(family) else {
            return false;
        };
        match self {
            Self::Ready(list) => list
                .iter()
                .any(|info| info.name.eq_ignore_ascii_case(&clean)),
            _ => papercraft_engine::system_font_exists(&clean),
        }
    }

    #[must_use]
    pub(crate) fn is_monospaced(&self, family: &str) -> bool {
        let Some(clean) = sanitize_font_family_name(family) else {
            return false;
        };
        self.families()
            .iter()
            .find(|info| info.name.eq_ignore_ascii_case(&clean))
            .is_some_and(|info| info.monospaced)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct PreviewCacheKey {
    family_lower: String,
    max_width_px: u32,
    height_px: u32,
    font_size_dpx: u32,
}

struct PreviewCacheEntry {
    texture: Option<TextureHandle>,
    last_used_seq: u64,
}

/// Bounded LRU cache of crisp physical-pixel typeface preview masks.
#[derive(Default)]
pub(crate) struct FontPreviewCache {
    entries: HashMap<PreviewCacheKey, PreviewCacheEntry>,
    seq: u64,
    last_pass_nr: u64,
    rasters_this_pass: usize,
}

impl FontPreviewCache {
    fn sync_pass(&mut self, pass_nr: u64) {
        if self.last_pass_nr != pass_nr {
            self.last_pass_nr = pass_nr;
            self.rasters_this_pass = 0;
        }
    }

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

    /// Paints `family` rendered in its real typeface inside `rect` at exact 1:1 physical pixels,
    /// falling back cleanly to proportional UI text when unavailable, pending frame budget, or empty.
    pub(crate) fn paint_font_preview_row_label(
        &mut self,
        ui: &egui::Ui,
        family: &str,
        rect: Rect,
        fg: Color32,
        font_size: f32,
    ) {
        let ctx = ui.ctx();
        self.sync_pass(ctx.cumulative_pass_nr());

        let ppp = crate::icons::sanitize_pixels_per_point(ctx.pixels_per_point());
        let max_w_px = (rect.width().max(1.0) * ppp).round().clamp(16.0, 1024.0) as u32;
        let height_px = (rect.height().max(1.0) * ppp).round().clamp(12.0, 128.0) as u32;
        let font_size_px = (font_size * ppp).clamp(8.0, 96.0);
        let key = PreviewCacheKey {
            family_lower: family.to_ascii_lowercase(),
            max_width_px: max_w_px,
            height_px,
            font_size_dpx: (font_size_px * 10.0).round() as u32,
        };

        let cached_texture = if let Some(entry) = self.entries.get_mut(&key) {
            self.seq = self.seq.saturating_add(1);
            entry.last_used_seq = self.seq;
            Some(entry.texture.clone())
        } else if self.rasters_this_pass < MAX_PREVIEW_RASTERS_PER_FRAME {
            self.rasters_this_pass = self.rasters_this_pass.saturating_add(1);
            let tex =
                rasterize_font_preview_alpha(family, family, font_size_px, max_w_px, height_px)
                    .map(|(w, h, alpha)| {
                        let pixels: Vec<Color32> =
                            alpha.into_iter().map(Color32::from_white_alpha).collect();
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
                    texture: tex.clone(),
                    last_used_seq: self.seq,
                },
            );
            Some(tex)
        } else {
            ctx.request_repaint();
            None
        };

        if let Some(Some(tex)) = cached_texture {
            let [tw, th] = tex.size();
            if tw > 0 && th > 0 {
                let min_x = (rect.left() * ppp).round() / ppp;
                let min_y = ((rect.center().y * ppp) - (th as f32) * 0.5).round() / ppp;
                let paint_rect = Rect::from_min_size(
                    pos2(min_x, min_y),
                    egui::vec2(tw as f32 / ppp, th as f32 / ppp),
                );
                let mut mesh = Mesh::with_texture(tex.id());
                mesh.add_rect_with_uv(
                    paint_rect,
                    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                    fg,
                );
                ui.painter().add(egui::Shape::mesh(mesh));
                return;
            }
        }

        // Fallback to standard UI text while loading or if font has no printable preview glyphs.
        ui.painter().text(
            rect.left_center(),
            egui::Align2::LEFT_CENTER,
            family,
            FontId::proportional(font_size),
            fg,
        );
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
/// the background font catalog and preview bitmap cache.
#[derive(Default)]
pub(crate) struct SystemFontUiManager {
    base_fonts: Option<egui::FontDefinitions>,
    prop_fallback: Vec<String>,
    registered_families: Arc<HashSet<String>>,
    missing_families: HashSet<String>,
    generation: u64,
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

    /// Ensures every requested system font family that exists on this OS is loaded into
    /// `ctx`'s `FontDefinitions`. Returns `true` if at least one new family was installed.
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
}

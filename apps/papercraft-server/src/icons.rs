//! Semantic Lucide SVG icon registry for Paper Craft Sync.

use std::collections::HashMap;

use egui::{
    Color32, CornerRadius, FontId, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Vec2, pos2,
};

use crate::theme::{Tokens, hover_factor, lerp_color, lerp_f32};

/// Semantic icon variants backed by vendored Lucide 1.72.0 outline SVGs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Icon {
    Server,
    CheckCircle,
    Square,
    RotateCw,
    Reset,
    FolderOpen,
    Copy,
    Check,
    Link,
    Account,
    Notebook,
    Settings,
    Sun,
    Moon,
    AlertCircle,
    Info,
    Close,
    Search,
    Trash,
    MoveDown,
    ExternalLink,
    Globe,
    Lock,
    LockOpen,
}

fn icon_svg(icon: Icon) -> &'static str {
    match icon {
        Icon::Server => include_str!("../../../crates/ui-egui/assets/icons/lucide/server.svg"),
        Icon::CheckCircle => {
            include_str!("../../../crates/ui-egui/assets/icons/lucide/circle-check.svg")
        }
        Icon::Square => include_str!("../../../crates/ui-egui/assets/icons/lucide/square.svg"),
        Icon::RotateCw => {
            include_str!("../../../crates/ui-egui/assets/icons/lucide/rotate-cw.svg")
        }
        Icon::Reset => include_str!("../../../crates/ui-egui/assets/icons/lucide/rotate-ccw.svg"),
        Icon::FolderOpen => {
            include_str!("../../../crates/ui-egui/assets/icons/lucide/folder-open.svg")
        }
        Icon::Copy => include_str!("../../../crates/ui-egui/assets/icons/lucide/copy.svg"),
        Icon::Check => include_str!("../../../crates/ui-egui/assets/icons/lucide/check.svg"),
        Icon::Link => include_str!("../../../crates/ui-egui/assets/icons/lucide/link.svg"),
        Icon::Account => {
            include_str!("../../../crates/ui-egui/assets/icons/lucide/user-round.svg")
        }
        Icon::Notebook => {
            include_str!("../../../crates/ui-egui/assets/icons/lucide/book-open.svg")
        }
        Icon::Settings => {
            include_str!("../../../crates/ui-egui/assets/icons/lucide/settings-2.svg")
        }
        Icon::Sun => include_str!("../../../crates/ui-egui/assets/icons/lucide/sun.svg"),
        Icon::Moon => include_str!("../../../crates/ui-egui/assets/icons/lucide/moon.svg"),
        Icon::AlertCircle => {
            include_str!("../../../crates/ui-egui/assets/icons/lucide/circle-exclamation-point.svg")
        }
        Icon::Info => include_str!("../../../crates/ui-egui/assets/icons/lucide/info.svg"),
        Icon::Close => include_str!("../../../crates/ui-egui/assets/icons/lucide/x.svg"),
        Icon::Search => include_str!("../../../crates/ui-egui/assets/icons/lucide/search.svg"),
        Icon::Trash => include_str!("../../../crates/ui-egui/assets/icons/lucide/trash.svg"),
        Icon::MoveDown => {
            include_str!("../../../crates/ui-egui/assets/icons/lucide/arrow-down.svg")
        }
        Icon::ExternalLink => {
            include_str!("../../../crates/ui-egui/assets/icons/lucide/arrow-up-right.svg")
        }
        Icon::Globe => include_str!("../../../crates/ui-egui/assets/icons/lucide/globe.svg"),
        Icon::Lock => include_str!("../../../crates/ui-egui/assets/icons/lucide/lock.svg"),
        Icon::LockOpen => {
            include_str!("../../../crates/ui-egui/assets/icons/lucide/lock-open.svg")
        }
    }
}

const MAX_ICON_RASTER_PX: u32 = 512;
const MAX_ICON_CACHE_ENTRIES: usize = 96;
const MAX_ICON_CACHE_BYTES: usize = 4 * 1024 * 1024;
const STALE_SCALE_GRACE_PASSES: u64 = 2;
const MAX_HOT_SIZES_PER_ICON: usize = 2;

fn sanitize_pixels_per_point(ppp: f32) -> f32 {
    if ppp.is_finite() && ppp > 0.0 {
        ppp.clamp(0.1, 16.0)
    } else {
        1.0
    }
}

fn ppp_milli(ppp: f32) -> u32 {
    (sanitize_pixels_per_point(ppp) * 1000.0)
        .round()
        .clamp(100.0, 16_000.0) as u32
}

fn is_finite_positive_rect(rect: Rect) -> bool {
    rect.min.x.is_finite()
        && rect.min.y.is_finite()
        && rect.max.x.is_finite()
        && rect.max.y.is_finite()
        && rect.width().is_finite()
        && rect.height().is_finite()
        && rect.width() > 0.0
        && rect.height() > 0.0
}

#[derive(Clone, Copy)]
struct SnappedIconPlacement {
    paint_rect: Rect,
    raster_px: [u32; 2],
}

fn snap_icon_rect_to_pixels(rect: Rect, pixels_per_point: f32) -> Option<SnappedIconPlacement> {
    if !is_finite_positive_rect(rect) {
        return None;
    }
    let ppp = sanitize_pixels_per_point(pixels_per_point);
    let w = rect.width();
    let h = rect.height();
    let (disp_w_px, disp_h_px) = if (w - h).abs() <= 1e-3 {
        let side = (w * ppp).round().max(1.0);
        (side, side)
    } else {
        ((w * ppp).round().max(1.0), (h * ppp).round().max(1.0))
    };
    if !disp_w_px.is_finite() || !disp_h_px.is_finite() {
        return None;
    }

    let max_disp_px = disp_w_px.max(disp_h_px);
    let raster_px = if max_disp_px <= MAX_ICON_RASTER_PX as f32 {
        [disp_w_px as u32, disp_h_px as u32]
    } else {
        let scale = MAX_ICON_RASTER_PX as f32 / max_disp_px;
        let rw = ((disp_w_px * scale).round() as u32).clamp(1, MAX_ICON_RASTER_PX);
        let rh = ((disp_h_px * scale).round() as u32).clamp(1, MAX_ICON_RASTER_PX);
        [rw, rh]
    };

    let center = rect.center();
    if !center.x.is_finite() || !center.y.is_finite() {
        return None;
    }
    let min_x_px = (center.x * ppp - disp_w_px * 0.5).round();
    let min_y_px = (center.y * ppp - disp_h_px * 0.5).round();
    let paint_rect = Rect::from_min_size(
        pos2(min_x_px / ppp, min_y_px / ppp),
        Vec2::new(disp_w_px / ppp, disp_h_px / ppp),
    );
    is_finite_positive_rect(paint_rect).then_some(SnappedIconPlacement {
        paint_rect,
        raster_px,
    })
}

#[derive(Clone)]
enum CachedIconTexture {
    Ready(egui::TextureHandle),
    Failed,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct IconCacheKey {
    icon: Icon,
    size_px: [u32; 2],
}

#[derive(Clone)]
struct IconCacheEntry {
    texture: CachedIconTexture,
    byte_size: usize,
    last_used_pass: u64,
    last_used_seq: u64,
    last_used_ppp_milli: u32,
}

#[derive(Clone, Default)]
struct IconTextureCache {
    entries: HashMap<IconCacheKey, IconCacheEntry>,
    total_bytes: usize,
    use_seq: u64,
    last_sweep_pass: Option<u64>,
}

impl IconTextureCache {
    fn remove_key(&mut self, key: &IconCacheKey) {
        if let Some(removed) = self.entries.remove(key) {
            self.total_bytes = self.total_bytes.saturating_sub(removed.byte_size);
        }
    }

    fn evict_stale_scale_entries(&mut self, current_pass: u64, current_ppp_milli: u32) {
        let stale: Vec<IconCacheKey> = self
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

    fn evict_stale_multi_size_entries(&mut self, current_pass: u64) {
        let mut counts: HashMap<Icon, usize> = HashMap::new();
        for key in self.entries.keys() {
            *counts.entry(key.icon).or_insert(0) += 1;
        }
        let mut removals: Vec<IconCacheKey> = Vec::new();
        for (icon, total_count) in counts {
            if total_count <= MAX_HOT_SIZES_PER_ICON {
                continue;
            }
            let mut candidates: Vec<(u64, IconCacheKey)> = self
                .entries
                .iter()
                .filter(|(k, e)| {
                    k.icon == icon
                        && current_pass.saturating_sub(e.last_used_pass) >= STALE_SCALE_GRACE_PASSES
                })
                .map(|(k, e)| (e.last_used_seq, *k))
                .collect();
            candidates.sort_unstable_by_key(|(seq, _)| *seq);
            let mut remaining = total_count;
            for (_, key) in candidates {
                if remaining <= MAX_HOT_SIZES_PER_ICON {
                    break;
                }
                removals.push(key);
                remaining -= 1;
            }
        }
        for key in removals {
            self.remove_key(&key);
        }
    }

    fn maybe_sweep(&mut self, current_pass: u64, current_ppp_milli: u32) {
        if self.last_sweep_pass == Some(current_pass) {
            return;
        }
        self.last_sweep_pass = Some(current_pass);
        self.evict_stale_scale_entries(current_pass, current_ppp_milli);
        self.evict_stale_multi_size_entries(current_pass);
    }

    fn get_and_touch(
        &mut self,
        key: IconCacheKey,
        current_pass: u64,
        current_ppp_milli: u32,
    ) -> Option<CachedIconTexture> {
        let entry = self.entries.get_mut(&key)?;
        self.use_seq = self.use_seq.saturating_add(1);
        entry.last_used_pass = current_pass;
        entry.last_used_seq = self.use_seq;
        entry.last_used_ppp_milli = current_ppp_milli;
        Some(entry.texture.clone())
    }

    fn insert(
        &mut self,
        key: IconCacheKey,
        texture: CachedIconTexture,
        byte_size: usize,
        current_pass: u64,
        current_ppp_milli: u32,
    ) {
        self.use_seq = self.use_seq.saturating_add(1);
        if let Some(prev) = self.entries.insert(
            key,
            IconCacheEntry {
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

        while self.entries.len() > MAX_ICON_CACHE_ENTRIES || self.total_bytes > MAX_ICON_CACHE_BYTES
        {
            let victim = self
                .entries
                .iter()
                .filter(|(k, _)| **k != key)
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
}

fn server_icon_cache_id() -> egui::Id {
    egui::Id::unique("pc-server-lucide-cache")
}

fn icon_texture(
    ctx: &egui::Context,
    icon: Icon,
    size_px: [u32; 2],
    pixels_per_point: f32,
) -> Option<egui::TextureHandle> {
    let clamped_px = [
        size_px[0].clamp(1, MAX_ICON_RASTER_PX),
        size_px[1].clamp(1, MAX_ICON_RASTER_PX),
    ];
    let key = IconCacheKey {
        icon,
        size_px: clamped_px,
    };
    let current_pass = ctx.cumulative_pass_nr();
    let current_ppp = ppp_milli(pixels_per_point);
    let cache_id = server_icon_cache_id();

    let hit = ctx.data_mut(|data| {
        let cache = data.get_temp_mut_or_default::<IconTextureCache>(cache_id);
        cache.maybe_sweep(current_pass, current_ppp);
        cache.get_and_touch(key, current_pass, current_ppp)
    });
    if let Some(cached) = hit {
        return match cached {
            CachedIconTexture::Ready(texture) => Some(texture),
            CachedIconTexture::Failed => None,
        };
    }

    let svg = icon_svg(icon).replace("currentColor", "#ffffff");
    let (entry, result) = match egui_extras::image::load_svg_bytes_with_size(
        svg.as_bytes(),
        egui::SizeHint::Size {
            width: clamped_px[0],
            height: clamped_px[1],
            maintain_aspect_ratio: false,
        },
        &Default::default(),
    ) {
        Ok(image) => {
            let byte_size = image.size[0]
                .saturating_mul(image.size[1])
                .saturating_mul(4);
            let texture = ctx.load_texture(
                format!(
                    "pc-server-lucide-{icon:?}-{}x{}",
                    clamped_px[0], clamped_px[1]
                ),
                image,
                egui::TextureOptions::LINEAR,
            );
            (
                CachedIconTexture::Ready(texture.clone()),
                (byte_size, Some(texture)),
            )
        }
        Err(error) => {
            log::warn!(
                "Could not render embedded Lucide SVG {icon:?} ({}x{}): {error}",
                clamped_px[0],
                clamped_px[1]
            );
            (CachedIconTexture::Failed, (0, None))
        }
    };

    ctx.data_mut(|data| {
        let cache = data.get_temp_mut_or_default::<IconTextureCache>(cache_id);
        cache.insert(key, entry, result.0, current_pass, current_ppp);
    });
    result.1
}

/// Paints a theme-tinted Lucide outline icon centered inside `rect` aligned to physical pixels.
pub fn paint_icon(painter: &egui::Painter, rect: Rect, icon: Icon, color: Color32) {
    let ppp = painter.pixels_per_point();
    let Some(placement) = snap_icon_rect_to_pixels(rect, ppp) else {
        return;
    };
    if let Some(texture) = icon_texture(painter.ctx(), icon, placement.raster_px, ppp) {
        painter.image(
            texture.id(),
            placement.paint_rect,
            Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
            color,
        );
    }
}

/// Measures the rendered width of an [`icon_button`] with `label`.
pub fn icon_button_width(ui: &egui::Ui, label: Option<&str>) -> f32 {
    let icon_dim = 15.0_f32;
    let pad_left = 10.0_f32;
    let gap = 6.0_f32;
    let pad_right = 11.0_f32;
    match label.filter(|txt| !txt.is_empty()) {
        Some(txt) => {
            let galley = crate::theme::layout_button_label(ui.painter(), txt, 12.5, Color32::WHITE);
            (pad_left + icon_dim + gap + galley.size().x + pad_right).max(30.0)
        }
        None => 30.0,
    }
}

/// Tactile button with an aligned Lucide icon and optional label.
pub fn icon_button(
    ui: &mut egui::Ui,
    icon: Icon,
    label: Option<&str>,
    selected: bool,
    enabled: bool,
    t: &Tokens,
) -> Response {
    draw_icon_button(ui, icon, label, selected, enabled, false, t)
}

/// Flat borderless top-header variant of [`icon_button`] matching PaperCraft's toolbar controls.
pub fn header_icon_button(
    ui: &mut egui::Ui,
    icon: Icon,
    label: Option<&str>,
    selected: bool,
    enabled: bool,
    t: &Tokens,
) -> Response {
    draw_icon_button(ui, icon, label, selected, enabled, true, t)
}

fn draw_icon_button(
    ui: &mut egui::Ui,
    icon: Icon,
    label: Option<&str>,
    selected: bool,
    enabled: bool,
    on_header: bool,
    t: &Tokens,
) -> Response {
    let icon_dim = if on_header && label.is_none() {
        17.0_f32
    } else {
        15.0_f32
    };
    let height = if on_header { 34.0_f32 } else { 30.0_f32 };
    let pad_left = 10.0_f32;
    let gap = 6.0_f32;
    let pad_right = 11.0_f32;
    let (rest_fg, muted_fg) = if on_header {
        (t.header_fg, t.header_fg_muted)
    } else {
        (t.text, t.text_muted)
    };
    let disabled_fg = muted_fg.gamma_multiply(0.65);

    let label = label.filter(|txt| !txt.is_empty());
    let galley = label.map(|txt| {
        crate::theme::layout_button_label(
            ui.painter(),
            txt,
            12.5,
            if enabled { rest_fg } else { disabled_fg },
        )
    });
    let width = match &galley {
        Some(g) => (pad_left + icon_dim + gap + g.size().x + pad_right).max(height),
        None => height,
    };

    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), sense);
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let hovered = enabled && response.hovered();
        let pressed = enabled && response.is_pointer_button_down_on();
        let hover_t = hover_factor(ui.ctx(), response.id.with("hov"), hovered && !selected);
        let select_t = if enabled {
            hover_factor(ui.ctx(), response.id.with("sel"), selected)
        } else {
            0.0
        };
        let press_t = crate::theme::press_factor(ui.ctx(), response.id.with("prs"), pressed);
        let enabled_t = crate::theme::enabled_factor(ui.ctx(), response.id.with("en"), enabled);

        let paint_rect = rect.shrink(0.5 * press_t);
        if on_header {
            let rest_fill = lerp_color(
                Color32::TRANSPARENT,
                t.header_control_hover,
                (hover_t + press_t * 0.35).clamp(0.0, 1.0),
            );
            let fill = lerp_color(rest_fill, t.header_active_bg, select_t);
            if fill.a() > 0 {
                crate::squircle::paint_squircle_filled(painter, paint_rect, 9.0, fill);
            }
            let icon_fg = lerp_color(
                disabled_fg,
                lerp_color(t.header_fg, t.header_active_fg, select_t),
                enabled_t,
            );
            let icon_rect = match &galley {
                Some(g) => {
                    let ir = Rect::from_center_size(
                        pos2(
                            paint_rect.left() + pad_left + icon_dim * 0.5,
                            paint_rect.center().y,
                        ),
                        Vec2::splat(icon_dim),
                    );
                    let text_pos = pos2(ir.right() + gap, paint_rect.center().y - g.size().y * 0.5);
                    painter.galley_with_override_text_color(text_pos, g.clone(), icon_fg);
                    ir
                }
                None => Rect::from_center_size(paint_rect.center(), Vec2::splat(icon_dim)),
            };
            paint_icon(painter, icon_rect, icon, icon_fg);
        } else {
            let hover_fill = lerp_color(t.secondary_btn_bg(), t.secondary_btn_hover_bg(), hover_t);
            let active_fill = lerp_color(hover_fill, t.accent_soft, select_t);
            let mut fill = lerp_color(t.secondary_btn_disabled_bg(), active_fill, enabled_t);
            if press_t > 0.001 {
                fill = lerp_color(fill, t.text.gamma_multiply(0.10), press_t * 0.40);
            }
            let hov_border = lerp_color(t.control_border(), t.text_muted, 0.32);
            let on_border = lerp_color(
                lerp_color(t.control_border(), hov_border, hover_t),
                t.accent,
                select_t,
            );
            let border = lerp_color(t.hairline(), on_border, enabled_t);
            let stroke = Stroke::new(lerp_f32(1.0, 1.35, select_t), border);
            let elev = enabled_t * (1.0 - press_t * 0.85);
            crate::squircle::paint_squircle_surface(
                painter,
                paint_rect,
                crate::squircle::SquircleSurface {
                    fill,
                    stroke,
                    corner_radius: 9,
                    shadow: (elev > 0.02).then(|| t.button_shadow(elev)),
                },
            );
            if enabled && response.has_focus() {
                crate::squircle::paint_squircle_stroke(
                    painter,
                    paint_rect.expand(1.5),
                    10.0,
                    Stroke::new(2.0, t.focus_ring_color()),
                );
            }
            let label_fg = lerp_color(
                disabled_fg,
                lerp_color(t.text, t.accent, select_t),
                enabled_t,
            );
            let icon_fg = lerp_color(
                disabled_fg,
                lerp_color(
                    lerp_color(t.icon_fg_muted, t.icon_fg, hover_t.max(0.45)),
                    t.accent_icon_fg(),
                    select_t,
                ),
                enabled_t,
            );
            let icon_rect = match &galley {
                Some(g) => {
                    let ir = Rect::from_center_size(
                        pos2(
                            paint_rect.left() + pad_left + icon_dim * 0.5,
                            paint_rect.center().y,
                        ),
                        Vec2::splat(icon_dim),
                    );
                    let text_pos = pos2(ir.right() + gap, paint_rect.center().y - g.size().y * 0.5);
                    painter.galley_with_override_text_color(text_pos, g.clone(), label_fg);
                    ir
                }
                None => Rect::from_center_size(paint_rect.center(), Vec2::splat(icon_dim)),
            };
            paint_icon(painter, icon_rect, icon, icon_fg);
        }
    }

    if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

/// One segment in [`segmented_switch`].
#[derive(Clone, Copy, Debug)]
pub struct SwitchOption<'a> {
    pub icon: Option<Icon>,
    pub label: &'a str,
    pub tooltip: &'a str,
}

impl<'a> SwitchOption<'a> {
    pub const fn new(icon: Option<Icon>, label: &'a str, tooltip: &'a str) -> Self {
        Self {
            icon,
            label,
            tooltip,
        }
    }
}

/// Renders a borderless, recessed segmented control with an elevated gliding squircle pill
/// matching PaperCraft's current Settings and Account tab switches.
pub fn segmented_switch(
    ui: &mut egui::Ui,
    id_salt: impl egui::AsIdSalt,
    options: &[SwitchOption<'_>],
    active: usize,
    t: &Tokens,
) -> Option<usize> {
    if options.is_empty() {
        return None;
    }

    let track_h = 34.0_f32;
    let track_pad = 3.0_f32;
    let seg_gap = 2.0_f32;
    let seg_h = track_h - track_pad * 2.0;
    let n = options.len();
    let gaps_total = seg_gap * n.saturating_sub(1) as f32;
    let track_w = ui.available_width().max(n as f32 * 64.0);
    let inner_w = (track_w - track_pad * 2.0 - gaps_total).max(n as f32 * 24.0);

    let natural_widths: Vec<f32> = options
        .iter()
        .map(|opt| {
            let text_w =
                crate::theme::layout_button_label(ui.painter(), opt.label, 12.2, Color32::WHITE)
                    .size()
                    .x;
            let icon_w = if opt.icon.is_some() { 14.0 + 6.0 } else { 0.0 };
            (icon_w + text_w + 18.0).max(24.0)
        })
        .collect();
    let sum_natural: f32 = natural_widths.iter().sum();

    let track_id = ui.make_persistent_id(id_salt);
    let (track_rect, _) = ui.allocate_exact_size(Vec2::new(track_w, track_h), Sense::hover());

    let mut seg_rects = Vec::with_capacity(n);
    let mut x = track_rect.left() + track_pad;
    let seg_top = track_rect.top() + track_pad;
    let slack_each = if sum_natural <= inner_w {
        (inner_w - sum_natural) / n as f32
    } else {
        0.0
    };
    let scale = if sum_natural > inner_w && sum_natural > 0.0 {
        inner_w / sum_natural
    } else {
        1.0
    };
    for &nat_w in &natural_widths {
        let seg_w = if sum_natural <= inner_w {
            nat_w + slack_each
        } else {
            (nat_w * scale).max(24.0)
        };
        seg_rects.push(Rect::from_min_size(
            pos2(x, seg_top),
            Vec2::new(seg_w, seg_h),
        ));
        x += seg_w + seg_gap;
    }

    let mut clicked = None;
    let mut hovered = Vec::with_capacity(n);
    let mut pressed = Vec::with_capacity(n);
    for (idx, opt) in options.iter().enumerate() {
        let mut resp = ui
            .interact(seg_rects[idx], track_id.with(("seg", idx)), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if !opt.tooltip.is_empty() {
            resp = resp.on_hover_text(opt.tooltip);
        }
        if resp.clicked() {
            clicked = Some(idx);
        }
        hovered.push(resp.hovered());
        pressed.push(resp.is_pointer_button_down_on());
    }

    if ui.is_rect_visible(track_rect) {
        crate::squircle::paint_squircle_filled(
            ui.painter(),
            track_rect,
            10.0,
            t.segmented_track_bg(),
        );

        paint_switch_pill_and_labels(
            ui,
            SwitchPaintArgs {
                track_id,
                track_rect,
                seg_rects: &seg_rects,
                options,
                active: clicked.unwrap_or(active),
                hovered: &hovered,
                pressed: &pressed,
                t,
            },
        );
    }

    clicked
}

struct SwitchPaintArgs<'a> {
    track_id: egui::Id,
    track_rect: Rect,
    seg_rects: &'a [Rect],
    options: &'a [SwitchOption<'a>],
    active: usize,
    hovered: &'a [bool],
    pressed: &'a [bool],
    t: &'a Tokens,
}

fn paint_switch_pill_and_labels(ui: &egui::Ui, args: SwitchPaintArgs<'_>) {
    let p = ui.painter();
    let t = args.t;
    for (idx, _) in args.options.iter().enumerate() {
        let hover_t = hover_factor(
            ui.ctx(),
            args.track_id.with(("hov", idx)),
            args.hovered[idx] && idx != args.active,
        );
        let press_t = crate::theme::press_factor(
            ui.ctx(),
            args.track_id.with(("prs", idx)),
            args.pressed[idx] && idx != args.active,
        );
        let intensity = (hover_t + press_t * 0.45).clamp(0.0, 1.0);
        if intensity > 0.02 {
            let hov_fill = if t.is_dark {
                Color32::from_white_alpha((14.0 * intensity).round() as u8)
            } else {
                Color32::from_black_alpha((12.0 * intensity).round() as u8)
            };
            crate::squircle::paint_squircle_filled(p, args.seg_rects[idx], 8.0, hov_fill);
        }
    }

    if let Some(target_r) = args.seg_rects.get(args.active) {
        let rel_x0 = target_r.left() - args.track_rect.left();
        let rel_x1 = target_r.right() - args.track_rect.left();
        let anim_x0 = args.track_rect.left()
            + crate::theme::eased_value_with_easing(
                ui.ctx(),
                args.track_id.with("pill_x0"),
                rel_x0,
                crate::theme::SWITCH_DURATION_S,
                crate::theme::ease_standard,
            );
        let anim_x1 = args.track_rect.left()
            + crate::theme::eased_value_with_easing(
                ui.ctx(),
                args.track_id.with("pill_x1"),
                rel_x1,
                crate::theme::SWITCH_DURATION_S,
                crate::theme::ease_standard,
            );
        let pill_rect = Rect::from_min_max(
            pos2(anim_x0, target_r.top()),
            pos2(anim_x1, target_r.bottom()),
        );
        let rim = if t.is_dark {
            Color32::from_white_alpha(18)
        } else {
            t.surface_rim().gamma_multiply(0.55)
        };
        crate::squircle::paint_squircle_surface(
            p,
            pill_rect,
            crate::squircle::SquircleSurface {
                fill: t.segmented_pill_bg(),
                stroke: Stroke::new(0.75, rim),
                corner_radius: 8,
                shadow: Some(t.segmented_pill_shadow(1.0)),
            },
        );
    }

    for (idx, opt) in args.options.iter().enumerate() {
        let is_active = idx == args.active;
        let select_t =
            crate::theme::select_factor(ui.ctx(), args.track_id.with(("sel", idx)), is_active);
        let hover_t = hover_factor(
            ui.ctx(),
            args.track_id.with(("hov", idx)),
            args.hovered[idx] && !is_active,
        );
        let rest_fg = lerp_color(t.text_muted, t.text, 0.58);
        let hovered_fg = lerp_color(rest_fg, t.text, hover_t);
        let fg = lerp_color(hovered_fg, t.text, select_t);
        let icon_fg = lerp_color(
            lerp_color(t.icon_fg_muted, t.icon_fg, hover_t),
            t.accent_icon_fg(),
            select_t,
        );
        let galley = if select_t >= 0.5 {
            crate::theme::layout_button_label(p, opt.label, 12.2, fg)
        } else {
            p.layout_no_wrap(opt.label.to_string(), FontId::proportional(12.2), fg)
        };
        let seg_rect = args.seg_rects[idx];
        let seg_painter = p.with_clip_rect(seg_rect);
        match opt.icon {
            Some(icon) => {
                let icon_dim = 14.0_f32;
                let gap = 6.0_f32;
                let total_w = icon_dim + gap + galley.size().x;
                let start_x = seg_rect.center().x - total_w * 0.5;
                let icon_rect = Rect::from_center_size(
                    pos2(start_x + icon_dim * 0.5, seg_rect.center().y),
                    Vec2::splat(icon_dim),
                );
                paint_icon(&seg_painter, icon_rect, icon, icon_fg);
                let text_pos = pos2(
                    start_x + icon_dim + gap,
                    seg_rect.center().y - galley.size().y * 0.5,
                );
                seg_painter.galley(text_pos, galley, fg);
            }
            None => {
                let text_pos = pos2(
                    seg_rect.center().x - galley.size().x * 0.5,
                    seg_rect.center().y - galley.size().y * 0.5,
                );
                seg_painter.galley(text_pos, galley, fg);
            }
        }
    }
}

/// Outer width (in logical points) of the capsule boolean toggle switch.
pub const TOGGLE_SWITCH_WIDTH: f32 = 50.0;
/// Outer height (in logical points) of the capsule boolean toggle switch.
pub const TOGGLE_SWITCH_HEIGHT: f32 = 24.0;
const TOGGLE_THUMB_PAD: f32 = 2.0;
const TOGGLE_THUMB_WIDTH: f32 = 28.0;
const TOGGLE_THUMB_HEIGHT: f32 = 20.0;
const TOGGLE_THUMB_PRESS_EXPAND_W: f32 = 3.0;
const TOGGLE_THUMB_PRESS_EXPAND_H: f32 = 1.0;

/// Renders an animated boolean capsule toggle switch (`50x24`) with a wide elongated thumb,
/// borderless pill track, and soft elevation shadow styled with active theme tokens.
pub fn toggle_switch(
    ui: &mut egui::Ui,
    id_salt: impl egui::AsIdSalt,
    on: &mut bool,
    enabled: bool,
    t: &Tokens,
) -> egui::Response {
    let interactive = enabled && ui.is_enabled();
    let sense = if interactive {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, mut resp) =
        ui.allocate_exact_size(Vec2::new(TOGGLE_SWITCH_WIDTH, TOGGLE_SWITCH_HEIGHT), sense);
    if interactive && resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, interactive, *on, ""));

    if ui.is_rect_visible(rect) {
        let base_id = ui.make_persistent_id(id_salt);
        let anim_t = crate::theme::select_factor(ui.ctx(), base_id, *on);
        let hov_t = hover_factor(ui.ctx(), base_id.with("hov"), interactive && resp.hovered());
        let press_t = crate::theme::press_factor(
            ui.ctx(),
            base_id.with("prs"),
            interactive && resp.is_pointer_button_down_on(),
        );
        // When `!ui.is_enabled()`, an outer `add_enabled_ui(false, ...)` already fades painter opacity.
        let alpha = if !ui.is_enabled() {
            1.0
        } else {
            let enabled_t = crate::theme::enabled_factor(ui.ctx(), base_id.with("en"), enabled);
            lerp_f32(0.55, 1.0, enabled_t)
        };
        let base_track = if t.is_dark {
            lerp_color(t.field_bg, t.border, 0.72)
        } else {
            lerp_color(t.toolbar_bg, t.border, 0.58)
        };
        let track_fill = if hov_t > 0.01 {
            let hover_target = if t.is_dark { t.text_muted } else { t.border };
            lerp_color(base_track, hover_target, hov_t * 0.25)
        } else {
            base_track
        }
        .gamma_multiply(alpha);

        let p = ui.painter();
        let track_cr = CornerRadius::same((TOGGLE_SWITCH_HEIGHT * 0.5).round() as u8);
        p.rect_filled(rect, track_cr, track_fill);

        let thumb_w = TOGGLE_THUMB_WIDTH + press_t * TOGGLE_THUMB_PRESS_EXPAND_W;
        let thumb_h = TOGGLE_THUMB_HEIGHT + press_t * TOGGLE_THUMB_PRESS_EXPAND_H;
        let thumb_min_cx = rect.left() + TOGGLE_THUMB_PAD + TOGGLE_THUMB_WIDTH * 0.5;
        let thumb_max_cx = rect.right() - TOGGLE_THUMB_PAD - TOGGLE_THUMB_WIDTH * 0.5;
        let thumb_cx = egui::lerp(thumb_min_cx..=thumb_max_cx, anim_t);
        let press_shift = if *on {
            -press_t * (TOGGLE_THUMB_PRESS_EXPAND_W * 0.5)
        } else {
            press_t * (TOGGLE_THUMB_PRESS_EXPAND_W * 0.5)
        };
        let knob_rect = Rect::from_center_size(
            pos2(thumb_cx + press_shift, rect.center().y),
            Vec2::new(thumb_w, thumb_h),
        );
        let knob_cr = CornerRadius::same((TOGGLE_THUMB_HEIGHT * 0.5).round() as u8);

        let base_shadow_a = if t.is_dark { 72.0 } else { 28.0 };
        let shadow_a = (base_shadow_a * alpha * (1.0 + 0.25 * hov_t))
            .round()
            .clamp(0.0, 255.0) as u8;
        if shadow_a > 0 {
            let shadow = egui::Shadow {
                offset: [0, 1],
                blur: if press_t > 0.05 { 5 } else { 4 },
                spread: 0,
                color: Color32::from_black_alpha(shadow_a),
            };
            p.add(egui::Shape::Rect(shadow.as_shape(knob_rect, knob_cr)));
        }

        let off_knob_fill = if t.is_dark { t.text } else { t.field_bg };
        let on_knob_fill = if hov_t > 0.01 {
            lerp_color(t.accent, t.accent_hover, hov_t * 0.65)
        } else {
            t.accent
        };
        let knob_fill = lerp_color(off_knob_fill, on_knob_fill, anim_t).gamma_multiply(alpha);
        let off_rim_a = if t.is_dark {
            0.0
        } else {
            14.0 * alpha * (1.0 - anim_t)
        };
        let knob_stroke = if off_rim_a >= 1.0 {
            let [r, g, b, _] = t.text.to_srgba_unmultiplied();
            Stroke::new(
                0.5,
                Color32::from_rgba_unmultiplied(r, g, b, off_rim_a.round() as u8),
            )
        } else {
            Stroke::NONE
        };
        p.rect(
            knob_rect,
            knob_cr,
            knob_fill,
            knob_stroke,
            StrokeKind::Inside,
        );
    }

    if interactive {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

/// Renders a labeled settings row using right-to-left auto layout so every pill switch aligns
/// flush to the right edge regardless of label length or wrapping, with explicit `enabled` control.
pub fn toggle_switch_row_enabled(
    ui: &mut egui::Ui,
    id_salt: impl egui::AsIdSalt,
    label: &str,
    tooltip: &str,
    on: &mut bool,
    enabled: bool,
    t: &Tokens,
) -> egui::Response {
    let was_on = *on;
    let interactive = enabled && ui.is_enabled();
    let gap = 10.0_f32;
    let row_w = ui.available_width().max(TOGGLE_SWITCH_WIDTH);
    let label_w = (row_w - TOGGLE_SWITCH_WIDTH - gap).max(24.0);
    let label_color = if interactive { t.text } else { t.text_muted };
    let label_sense = if interactive {
        Sense::click()
    } else {
        Sense::hover()
    };
    let text_h = egui::WidgetText::from(egui::RichText::new(label).size(13.0))
        .into_galley(
            ui,
            Some(egui::TextWrapMode::Wrap),
            label_w,
            egui::TextStyle::Body,
        )
        .size()
        .y;
    let row_h = text_h.max(TOGGLE_SWITCH_HEIGHT);

    ui.allocate_ui_with_layout(
        Vec2::new(row_w, row_h),
        egui::Layout::right_to_left(egui::Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let mut switch_resp = toggle_switch(ui, id_salt, on, enabled, t);
            if !tooltip.is_empty() {
                switch_resp = switch_resp.on_hover_text(tooltip);
            }

            ui.add_space(gap);
            let mut label_resp = ui
                .allocate_ui_with_layout(
                    Vec2::new(label_w, row_h),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(label).size(13.0).color(label_color),
                            )
                            .wrap()
                            .sense(label_sense),
                        )
                    },
                )
                .inner;
            if interactive {
                label_resp = label_resp.on_hover_cursor(egui::CursorIcon::PointingHand);
            }
            if !tooltip.is_empty() {
                label_resp = label_resp.on_hover_text(tooltip);
            }
            if interactive && label_resp.clicked() {
                *on = !*on;
            }

            let mut combined = label_resp.union(switch_resp);
            if *on != was_on {
                combined.mark_changed();
            }
            combined
        },
    )
    .inner
}

/// Renders a labeled settings row with a clickable label on the left and a right-aligned pill switch.
pub fn toggle_switch_row(
    ui: &mut egui::Ui,
    id_salt: impl egui::AsIdSalt,
    label: &str,
    tooltip: &str,
    on: &mut bool,
    t: &Tokens,
) -> egui::Response {
    toggle_switch_row_enabled(ui, id_salt, label, tooltip, on, true, t)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use egui::{RawInput, epaint::Primitive};

    #[test]
    fn all_server_lucide_icons_render_cleanly() {
        let all = [
            Icon::Server,
            Icon::CheckCircle,
            Icon::Square,
            Icon::RotateCw,
            Icon::Reset,
            Icon::FolderOpen,
            Icon::Copy,
            Icon::Check,
            Icon::Link,
            Icon::Account,
            Icon::Notebook,
            Icon::Settings,
            Icon::Sun,
            Icon::Moon,
            Icon::AlertCircle,
            Icon::Info,
            Icon::Close,
            Icon::Search,
            Icon::Trash,
            Icon::MoveDown,
            Icon::ExternalLink,
            Icon::Globe,
            Icon::Lock,
            Icon::LockOpen,
        ];
        let rect = Rect::from_min_size(pos2(16.0, 16.0), Vec2::splat(16.0));
        for icon in all {
            let ctx = egui::Context::default();
            let out = ctx.run_ui(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::splat(64.0))),
                    ..Default::default()
                },
                |ui| {
                    paint_icon(ui.painter(), rect, icon, Color32::WHITE);
                },
            );
            let primitives = ctx.tessellate(out.shapes.clone(), 1.0);
            out.drop_without_applying_deltas();
            let vertices: usize = primitives
                .iter()
                .filter_map(|c| match &c.primitive {
                    Primitive::Mesh(m) => Some(m.vertices.len()),
                    _ => None,
                })
                .sum();
            assert!(vertices > 0, "icon {icon:?} produced zero vertices");
        }
    }

    #[test]
    fn server_icons_rasterize_1_to_1_align_to_pixels_and_evict_stale_scales() {
        let ctx = egui::Context::default();
        let scales = [1.0_f32, 1.25, 1.5, 2.0];
        let mut alloc_counts = Vec::new();
        for &ppp in &scales {
            for _ in 0..=super::STALE_SCALE_GRACE_PASSES {
                let out = ctx.run_ui(
                    RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::splat(100.0))),
                        viewports: std::iter::once((
                            egui::ViewportId::ROOT,
                            egui::ViewportInfo {
                                native_pixels_per_point: Some(ppp),
                                ..Default::default()
                            },
                        ))
                        .collect(),
                        ..Default::default()
                    },
                    |ui| {
                        let r = Rect::from_min_size(pos2(12.3, 14.7), Vec2::splat(15.0));
                        paint_icon(ui.painter(), r, Icon::Server, Color32::WHITE);
                        paint_icon(
                            ui.painter(),
                            Rect::from_min_size(pos2(44.0, 14.0), Vec2::splat(15.0)),
                            Icon::Settings,
                            Color32::WHITE,
                        );
                    },
                );
                let effective_ppp = out.pixels_per_point;
                let primitives = ctx.tessellate(out.shapes.clone(), effective_ppp);
                out.drop_without_applying_deltas();

                let tex_mgr = ctx.tex_manager();
                let tex_guard = tex_mgr.read();
                let mut seen = 0usize;
                for clipped in &primitives {
                    let Primitive::Mesh(mesh) = &clipped.primitive else {
                        continue;
                    };
                    if mesh.texture_id == egui::TextureId::Managed(0) {
                        continue;
                    }
                    let meta = tex_guard
                        .meta(mesh.texture_id)
                        .expect("server icon texture meta");
                    for quad in mesh.vertices.as_chunks::<4>().0 {
                        seen += 1;
                        let mut bounds = Rect::NOTHING;
                        for v in quad {
                            bounds.extend_with(v.pos);
                            let px_x = v.pos.x * effective_ppp;
                            let px_y = v.pos.y * effective_ppp;
                            assert!(
                                (px_x - px_x.round()).abs() < 1e-2
                                    && (px_y - px_y.round()).abs() < 1e-2,
                                "unaligned server icon vertex at ppp={effective_ppp}: ({px_x}, {px_y})"
                            );
                        }
                        let pw = (bounds.width() * effective_ppp).round() as usize;
                        let ph = (bounds.height() * effective_ppp).round() as usize;
                        assert_eq!(meta.size, [pw, ph]);
                    }
                }
                assert_eq!(seen, 2);
            }
            alloc_counts.push(ctx.tex_manager().read().num_allocated());
        }

        let cache_len = ctx.data(|d| {
            d.get_temp::<super::IconTextureCache>(super::server_icon_cache_id())
                .map_or(0, |c| c.entries.len())
        });
        assert_eq!(
            cache_len, 2,
            "stale server icon textures from previous scales must evict"
        );
        let final_alloc = alloc_counts.last().copied().unwrap_or(0);
        assert!(
            final_alloc <= 4,
            "server TextureManager leaked old-DPI textures: {alloc_counts:?}"
        );
    }

    #[test]
    fn toggle_switch_row_enabled_toggles_and_respects_disabled_state() {
        for theme in [
            papercraft_doc::UiTheme::Light,
            papercraft_doc::UiTheme::Dark,
        ] {
            let ctx = egui::Context::default();
            let t = crate::theme::Tokens::for_theme(theme);
            let mut value = false;
            let mut row_rect = Rect::NOTHING;

            let warm = ctx.run_ui(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(360.0, 120.0))),
                    time: Some(0.05),
                    ..Default::default()
                },
                |ui| {
                    row_rect = toggle_switch_row_enabled(
                        ui,
                        ("srv_ts_row_test", theme),
                        "Open control window at system startup",
                        "Tooltip",
                        &mut value,
                        true,
                        &t,
                    )
                    .rect;
                },
            );
            warm.drop_without_applying_deltas();

            let pt = Pos2::new(row_rect.right() - 10.0, row_rect.center().y);
            for (pressed, time) in [(true, 0.08), (false, 0.12)] {
                let out = ctx.run_ui(
                    RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(360.0, 120.0))),
                        time: Some(time),
                        events: vec![
                            egui::Event::PointerMoved(pt),
                            egui::Event::PointerButton {
                                pos: pt,
                                button: egui::PointerButton::Primary,
                                pressed,
                                modifiers: egui::Modifiers::NONE,
                            },
                        ],
                        ..Default::default()
                    },
                    |ui| {
                        let _ = toggle_switch_row_enabled(
                            ui,
                            ("srv_ts_row_test", theme),
                            "Open control window at system startup",
                            "Tooltip",
                            &mut value,
                            true,
                            &t,
                        );
                    },
                );
                out.drop_without_applying_deltas();
            }
            assert!(value);

            for (pressed, time) in [(true, 0.16), (false, 0.20)] {
                let out = ctx.run_ui(
                    RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(360.0, 120.0))),
                        time: Some(time),
                        events: vec![
                            egui::Event::PointerMoved(pt),
                            egui::Event::PointerButton {
                                pos: pt,
                                button: egui::PointerButton::Primary,
                                pressed,
                                modifiers: egui::Modifiers::NONE,
                            },
                        ],
                        ..Default::default()
                    },
                    |ui| {
                        let _ = toggle_switch_row_enabled(
                            ui,
                            ("srv_ts_row_test", theme),
                            "Open control window at system startup",
                            "Tooltip",
                            &mut value,
                            false,
                            &t,
                        );
                    },
                );
                out.drop_without_applying_deltas();
            }
            assert!(value, "disabled switch must ignore clicks");
        }
    }

    #[test]
    fn toggle_switch_rows_align_flush_right_including_indented_row() {
        let ctx = egui::Context::default();
        let t = crate::theme::Tokens::light();
        let mut a = false;
        let mut b = true;
        let mut c = false;
        let mut container_right = 0.0_f32;

        let out = ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(320.0, 220.0))),
                time: Some(0.05),
                ..Default::default()
            },
            |ui| {
                ui.set_width(280.0);
                container_right = ui.available_rect_before_wrap().right();
                let _ = toggle_switch_row(ui, "srv_align_a", "On", "tip", &mut a, &t);
                let _ = toggle_switch_row(
                    ui,
                    "srv_align_b",
                    "A much longer server toggle label that wraps across two lines",
                    "tip",
                    &mut b,
                    &t,
                );
                ui.indent("srv_align_indent", |ui| {
                    let _ = toggle_switch_row_enabled(
                        ui,
                        "srv_align_c",
                        "Open control window at system startup",
                        "tip",
                        &mut c,
                        true,
                        &t,
                    );
                });
            },
        );

        let mut tracks = Vec::new();
        fn collect_tracks(shape: &egui::Shape, out: &mut Vec<Rect>) {
            match shape {
                egui::Shape::Rect(rs)
                    if rs.blur_width == 0.0
                        && (rs.rect.width() - TOGGLE_SWITCH_WIDTH).abs() < 0.5
                        && (rs.rect.height() - TOGGLE_SWITCH_HEIGHT).abs() < 0.5 =>
                {
                    out.push(rs.rect);
                }
                egui::Shape::Vec(items) => {
                    for item in items {
                        collect_tracks(item, out);
                    }
                }
                _ => {}
            }
        }
        for clipped in &out.shapes {
            collect_tracks(&clipped.shape, &mut tracks);
        }
        out.drop_without_applying_deltas();

        assert_eq!(tracks.len(), 3, "expected 3 switch tracks, got {tracks:?}");
        let expected_right = tracks[0].right();
        for rect in &tracks {
            assert!(
                (rect.right() - expected_right).abs() < 0.05,
                "server switches must stay right-aligned without zigzag: expected {expected_right}, got {rect:?}"
            );
            assert!(
                (rect.right() - container_right).abs() < 0.5,
                "server switch right edge ({}) should match container right ({container_right})",
                rect.right()
            );
        }
    }
}

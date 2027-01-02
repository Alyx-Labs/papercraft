//! UI design tokens, typography, and Light/Dark studio theme matching PaperCraft.

use egui::Color32;
use papercraft_color::{
    Color, adjust_oklch_lightness_for_contrast, contrast_ratio, oklch_lightness,
    with_oklch_lightness,
};
use papercraft_doc::{InfiniteThemeConfig, InfiniteThemePreset, UiTheme};

pub const MICRO_DURATION_S: f32 = 0.14;
pub const BUTTON_DURATION_S: f32 = 0.20;
pub const SWITCH_DURATION_S: f32 = 0.22;
pub const STANDARD_DURATION_S: f32 = 0.20;
pub const PRESS_DURATION_S: f32 = 0.12;
pub const TOOLTIP_DELAY_S: f32 = 0.40;
pub const TOOLTIP_GRACE_S: f32 = 0.16;
pub const MAX_FRAME_DT_S: f32 = 0.10;

pub const UI_MEDIUM_FONT_FAMILY: &str = "RichSansMedium";
pub const UI_BOLD_FONT_FAMILY: &str = "RichSansBold";
pub const BRAND_DISPLAY_FAMILY: &str = "BrandDisplay";

const UI_FONTS_READY_KEY: &str = "papercraft_srv_ui_fonts_ready";
const ROBOTO_REGULAR_TTF: &[u8] =
    include_bytes!("../../../crates/compose/assets/fonts/Roboto-Regular.ttf");
const ROBOTO_MEDIUM_TTF: &[u8] =
    include_bytes!("../../../crates/compose/assets/fonts/Roboto-Medium.ttf");
const ROBOTO_BOLD_TTF: &[u8] =
    include_bytes!("../../../crates/compose/assets/fonts/Roboto-Bold.ttf");
const BRAND_DISPLAY_BOLD_TTF: &[u8] =
    include_bytes!("../../../crates/ui-egui/assets/fonts/BricolageGrotesque-Bold.ttf");

#[inline]
fn to_color32(c: Color) -> Color32 {
    let [r, g, b, a] = c.to_rgba8();
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

#[inline]
fn to_doc_color(c: Color32) -> Color {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    Color::from_rgba8(r, g, b, a)
}

#[inline]
pub fn wcag_contrast(a: Color32, b: Color32) -> f32 {
    contrast_ratio(to_doc_color(a), to_doc_color(b))
}

fn ensure_contrast_against(
    fg: Color32,
    bgs: &[Color32],
    min_ratio: f32,
    prefer_lighter: Option<bool>,
) -> Color32 {
    if bgs.iter().all(|&bg| wcag_contrast(fg, bg) >= min_ratio) {
        return fg;
    }
    let bg_docs: Vec<Color> = bgs.iter().copied().map(to_doc_color).collect();
    to_color32(adjust_oklch_lightness_for_contrast(
        to_doc_color(fg),
        &bg_docs,
        min_ratio + 0.08,
        prefer_lighter,
    ))
}

#[inline]
fn with_oklch_l(c: Color32, target_ok_l: f32) -> Color32 {
    to_color32(with_oklch_lightness(to_doc_color(c), target_ok_l))
}

#[inline]
fn lerp_c32(a: Color32, b: Color32, t: f32) -> Color32 {
    let f = if t.is_finite() {
        t.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let [ar, ag, ab, aa] = a.to_srgba_unmultiplied();
    let [br, bg, bb, ba] = b.to_srgba_unmultiplied();
    let mix = |u: u8, v: u8| -> u8 {
        (f32::from(u) + (f32::from(v) - f32::from(u)) * f)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    Color32::from_rgba_unmultiplied(mix(ar, br), mix(ag, bg), mix(ab, bb), mix(aa, ba))
}

/// Color token set matching PaperCraft's current Light and Dark studio palettes.
#[derive(Clone, Copy, Debug)]
pub struct Tokens {
    pub is_dark: bool,
    pub toolbar_bg: Color32,
    pub panel_bg: Color32,
    pub canvas_bg: Color32,
    pub border: Color32,
    pub text: Color32,
    pub text_muted: Color32,
    pub icon_fg: Color32,
    pub icon_fg_muted: Color32,
    pub has_custom_icon_color: bool,
    pub accent: Color32,
    pub accent_hover: Color32,
    pub accent_soft: Color32,
    pub on_accent: Color32,
    pub primary_btn_bg: Color32,
    pub primary_btn_hover: Color32,
    pub primary_btn_fg: Color32,
    pub field_bg: Color32,
    pub tab_strip_bg: Color32,
    pub header_bg: Color32,
    pub header_border: Color32,
    pub header_fg: Color32,
    pub header_fg_muted: Color32,
    pub header_track_bg: Color32,
    pub header_control_hover: Color32,
    pub header_active_bg: Color32,
    pub header_active_fg: Color32,
    pub brand_craft: Color32,
    pub danger_fg: Color32,
    pub danger_border: Color32,
    pub danger_bg: Color32,
    pub success_fg: Color32,
    pub success_border: Color32,
    pub success_bg: Color32,
    pub warning_fg: Color32,
    pub warning_border: Color32,
    pub warning_bg: Color32,
}

impl Tokens {
    /// Returns the token set for the active [`UiTheme`].
    pub fn for_theme(theme: UiTheme) -> Self {
        match theme {
            UiTheme::Light => Self::light(),
            UiTheme::Dark => Self::dark(),
        }
    }

    /// Calm daylight studio palette resolved directly from [`papercraft_doc::builtin_light_theme_preset`].
    pub fn light() -> Self {
        Self::from_theme_preset(&papercraft_doc::builtin_light_theme_preset())
    }

    /// Low-glare slate-charcoal dark studio palette resolved directly from [`papercraft_doc::builtin_dark_theme_preset`].
    pub fn dark() -> Self {
        Self::from_theme_preset(&papercraft_doc::builtin_dark_theme_preset())
    }

    /// Resolves a [`papercraft_doc::InfiniteThemePreset`] with the exact same OKLCH contrast and
    /// surface math used by PaperCraft's main UI.
    #[must_use]
    pub fn from_theme_preset(preset: &InfiniteThemePreset) -> Self {
        let clean = preset.sanitized();
        let cfg = clean.to_infinite_config();
        Self::neutral_base(clean.base_theme).with_infinite_unchecked(cfg)
    }

    /// Foreground color for semantic chrome icons (section headers, active sidebar items),
    /// honoring a Light/Infinite custom icon tint when present.
    #[inline]
    #[must_use]
    pub const fn accent_icon_fg(&self) -> Color32 {
        if self.has_custom_icon_color {
            self.icon_fg
        } else {
            self.accent
        }
    }

    /// Softest structural seam for internal dividers, separators, and sidebar edges.
    #[inline]
    #[must_use]
    pub fn hairline(&self) -> Color32 {
        let factor = if self.is_dark { 0.46 } else { 0.54 };
        self.border.gamma_multiply(factor)
    }

    /// Subtle translucent perimeter for cards, nested panels, and elevated containers.
    #[inline]
    #[must_use]
    pub fn surface_rim(&self) -> Color32 {
        let factor = if self.is_dark { 0.56 } else { 0.62 };
        self.border.gamma_multiply(factor)
    }

    /// Softened resting border for interactive inputs and inactive surface controls.
    #[inline]
    #[must_use]
    pub fn control_border(&self) -> Color32 {
        let factor = if self.is_dark { 0.72 } else { 0.78 };
        self.border.gamma_multiply(factor)
    }

    /// Subtle translucent hairline divider used inside top headers.
    #[inline]
    #[must_use]
    pub fn header_hairline(&self) -> Color32 {
        if self.is_dark {
            self.header_fg.gamma_multiply(0.16)
        } else {
            self.header_fg.gamma_multiply(0.24)
        }
    }

    /// Whisper-subtle outer seam separating the top header from the workspace surface.
    #[inline]
    #[must_use]
    pub fn header_outer_edge(&self) -> Color32 {
        if self.is_dark {
            self.header_border.gamma_multiply(0.55)
        } else {
            Color32::from_black_alpha(28)
        }
    }

    /// Centered ambient shadow for popovers and menus.
    #[inline]
    #[must_use]
    pub const fn popover_shadow(&self) -> egui::Shadow {
        egui::Shadow {
            offset: [0, 6],
            blur: 18,
            spread: 0,
            color: Color32::from_black_alpha(if self.is_dark { 104 } else { 28 }),
        }
    }

    /// Centered wide ambient shadow for dialogs.
    #[inline]
    #[must_use]
    pub const fn modal_shadow(&self) -> egui::Shadow {
        egui::Shadow {
            offset: [0, 10],
            blur: 28,
            spread: 0,
            color: Color32::from_black_alpha(if self.is_dark { 128 } else { 36 }),
        }
    }

    /// Recessed neutral track fill for borderless segmented controls.
    #[inline]
    #[must_use]
    pub fn segmented_track_bg(&self) -> Color32 {
        if self.is_dark {
            lerp_color(self.canvas_bg, self.panel_bg, 0.42)
        } else {
            lerp_color(self.toolbar_bg, self.border, 0.32)
        }
    }

    /// Elevated active pill surface fill for borderless segmented controls.
    #[inline]
    #[must_use]
    pub fn segmented_pill_bg(&self) -> Color32 {
        if self.is_dark {
            lerp_color(self.field_bg, self.border, 0.36)
        } else {
            self.field_bg
        }
    }

    /// Tight ambient shadow lifting the active pill inside segmented controls.
    #[inline]
    #[must_use]
    pub fn segmented_pill_shadow(&self, alpha_scale: f32) -> egui::Shadow {
        let base = if self.is_dark { 72.0 } else { 26.0 };
        let alpha = (base * clamp01(alpha_scale)).round().clamp(0.0, 255.0) as u8;
        egui::Shadow {
            offset: [0, 1],
            blur: 4,
            spread: 0,
            color: Color32::from_black_alpha(alpha),
        }
    }

    /// Elevated resting surface fill for tactile secondary buttons.
    #[inline]
    #[must_use]
    pub fn secondary_btn_bg(&self) -> Color32 {
        if self.is_dark {
            lerp_color(self.field_bg, self.border, 0.18)
        } else {
            lerp_color(self.field_bg, self.panel_bg, 0.35)
        }
    }

    /// Hover surface fill for tactile secondary buttons.
    #[inline]
    #[must_use]
    pub fn secondary_btn_hover_bg(&self) -> Color32 {
        if self.is_dark {
            lerp_color(self.field_bg, self.border, 0.44)
        } else {
            lerp_color(self.field_bg, self.toolbar_bg, 0.88)
        }
    }

    /// Quiet recessed fill for disabled secondary buttons.
    #[inline]
    #[must_use]
    pub fn secondary_btn_disabled_bg(&self) -> Color32 {
        if self.is_dark {
            lerp_color(self.panel_bg, self.toolbar_bg, 0.45)
        } else {
            lerp_color(self.panel_bg, self.toolbar_bg, 0.65)
        }
    }

    /// Quiet muted fill for disabled primary CTA buttons.
    #[inline]
    #[must_use]
    pub fn primary_btn_disabled_bg(&self) -> Color32 {
        if self.is_dark {
            lerp_color(self.toolbar_bg, self.border, 0.28)
        } else {
            lerp_color(self.toolbar_bg, self.border, 0.42)
        }
    }

    /// Subtle ambient contact shadow giving surface-backed buttons crisp tactile lift.
    #[inline]
    #[must_use]
    pub fn button_shadow(&self, alpha_scale: f32) -> egui::Shadow {
        let base = if self.is_dark { 54.0 } else { 20.0 };
        let alpha = (base * clamp01(alpha_scale)).round().clamp(0.0, 255.0) as u8;
        egui::Shadow {
            offset: [0, 1],
            blur: 3,
            spread: 0,
            color: Color32::from_black_alpha(alpha),
        }
    }

    /// Soft elevation shadow lifting primary CTA buttons cleanly above cards and panels.
    #[inline]
    #[must_use]
    pub fn primary_button_shadow(&self, alpha_scale: f32) -> egui::Shadow {
        let base = if self.is_dark { 74.0 } else { 34.0 };
        let alpha = (base * clamp01(alpha_scale)).round().clamp(0.0, 255.0) as u8;
        egui::Shadow {
            offset: [0, 1],
            blur: 5,
            spread: 0,
            color: Color32::from_black_alpha(alpha),
        }
    }

    /// Subtle top-edge highlight rim adding physical thickness to raised buttons.
    #[inline]
    #[must_use]
    pub fn button_inner_rim(&self, is_primary: bool) -> Color32 {
        if is_primary {
            Color32::from_white_alpha(if self.is_dark { 22 } else { 38 })
        } else {
            Color32::from_white_alpha(if self.is_dark { 18 } else { 0 })
        }
    }

    /// Accessible keyboard focus ring tint matching the active theme accent.
    #[inline]
    #[must_use]
    pub fn focus_ring_color(&self) -> Color32 {
        self.accent
            .gamma_multiply(if self.is_dark { 0.78 } else { 0.68 })
    }

    fn neutral_base(theme: UiTheme) -> Self {
        match theme {
            UiTheme::Light => Self::light_neutral_base(),
            UiTheme::Dark => Self::dark_neutral_base(),
        }
    }

    fn light_neutral_base() -> Self {
        Self {
            is_dark: false,
            toolbar_bg: Color32::from_rgb(0xF3, 0xF5, 0xF7),
            panel_bg: Color32::from_rgb(0xFA, 0xFB, 0xFC),
            canvas_bg: Color32::from_rgb(0xEA, 0xED, 0xF1),
            border: Color32::from_rgb(0xD8, 0xDD, 0xE4),
            text: Color32::from_rgb(0x1B, 0x20, 0x28),
            text_muted: Color32::from_rgb(0x5B, 0x62, 0x6E),
            icon_fg: Color32::from_rgb(0x1B, 0x20, 0x28),
            icon_fg_muted: Color32::from_rgb(0x5B, 0x62, 0x6E),
            has_custom_icon_color: false,
            accent: Color32::from_rgb(0x29, 0x74, 0x97),
            accent_hover: Color32::from_rgb(0x11, 0x62, 0x85),
            accent_soft: Color32::from_rgb(0xEB, 0xF1, 0xF6),
            on_accent: Color32::WHITE,
            primary_btn_bg: Color32::from_rgb(0x29, 0x74, 0x97),
            primary_btn_hover: Color32::from_rgb(0x11, 0x62, 0x85),
            primary_btn_fg: Color32::WHITE,
            field_bg: Color32::from_rgb(0xFF, 0xFF, 0xFF),
            tab_strip_bg: Color32::from_rgb(0xE6, 0xE9, 0xEE),
            header_bg: Color32::from_rgb(0xF0, 0xF2, 0xF5),
            header_border: Color32::from_rgb(0xCA, 0xCE, 0xD2),
            header_fg: Color32::from_rgb(0x1B, 0x20, 0x28),
            header_fg_muted: Color32::from_rgb(0x5B, 0x62, 0x6E),
            header_track_bg: Color32::from_rgb(0xE2, 0xE4, 0xE8),
            header_control_hover: Color32::from_rgb(0xD3, 0xD7, 0xDB),
            header_active_bg: Color32::from_rgb(0xC5, 0xC9, 0xCD),
            header_active_fg: Color32::from_rgb(0x1B, 0x20, 0x28),
            brand_craft: Color32::from_rgb(0x29, 0x74, 0x97),
            danger_fg: Color32::from_rgb(0xB4, 0x28, 0x28),
            danger_border: Color32::from_rgb(0xE4, 0xBE, 0xBE),
            danger_bg: Color32::from_rgb(0xFD, 0xF5, 0xF5),
            success_fg: Color32::from_rgb(0x15, 0x80, 0x3D),
            success_border: Color32::from_rgb(0x9E, 0xDE, 0xB8),
            success_bg: Color32::from_rgb(0xEC, 0xFD, 0xF3),
            warning_fg: Color32::from_rgb(0xB4, 0x53, 0x09),
            warning_border: Color32::from_rgb(0xE8, 0xC5, 0x9B),
            warning_bg: Color32::from_rgb(0xFE, 0xF7, 0xEC),
        }
    }

    fn dark_neutral_base() -> Self {
        Self {
            is_dark: true,
            toolbar_bg: Color32::from_rgb(0x27, 0x2B, 0x32),
            panel_bg: Color32::from_rgb(0x20, 0x23, 0x29),
            canvas_bg: Color32::from_rgb(0x19, 0x1B, 0x20),
            border: Color32::from_rgb(0x3E, 0x45, 0x52),
            text: Color32::from_rgb(0xEF, 0xF2, 0xF7),
            text_muted: Color32::from_rgb(0xA3, 0xAC, 0xB9),
            icon_fg: Color32::from_rgb(0xEF, 0xF2, 0xF7),
            icon_fg_muted: Color32::from_rgb(0xA3, 0xAC, 0xB9),
            has_custom_icon_color: false,
            accent: Color32::from_rgb(0x82, 0xCA, 0xF2),
            accent_hover: Color32::from_rgb(0x9F, 0xD7, 0xF7),
            accent_soft: Color32::from_rgb(0x1F, 0x3A, 0x4A),
            on_accent: Color32::from_rgb(0x09, 0x24, 0x34),
            primary_btn_bg: Color32::from_rgb(0x82, 0xCA, 0xF2),
            primary_btn_hover: Color32::from_rgb(0x9F, 0xD7, 0xF7),
            primary_btn_fg: Color32::from_rgb(0x09, 0x24, 0x34),
            field_bg: Color32::from_rgb(0x2F, 0x34, 0x3D),
            tab_strip_bg: Color32::from_rgb(0x19, 0x1B, 0x20),
            header_bg: Color32::from_rgb(0x27, 0x2B, 0x32),
            header_border: Color32::from_rgb(0x3E, 0x45, 0x52),
            header_fg: Color32::from_rgb(0xEF, 0xF2, 0xF7),
            header_fg_muted: Color32::from_rgb(0xA3, 0xAC, 0xB9),
            header_track_bg: Color32::from_rgb(0x27, 0x2B, 0x32),
            header_control_hover: Color32::from_rgb(0x33, 0x38, 0x42),
            header_active_bg: Color32::from_rgb(0x1F, 0x3A, 0x4A),
            header_active_fg: Color32::from_rgb(0x82, 0xCA, 0xF2),
            brand_craft: Color32::from_rgb(0x82, 0xCA, 0xF2),
            danger_fg: Color32::from_rgb(0xF0, 0x7A, 0x7A),
            danger_border: Color32::from_rgb(0x5E, 0x31, 0x36),
            danger_bg: Color32::from_rgb(0x2D, 0x1C, 0x20),
            success_fg: Color32::from_rgb(0x3E, 0xD0, 0x76),
            success_border: Color32::from_rgb(0x23, 0x5B, 0x3B),
            success_bg: Color32::from_rgb(0x14, 0x2B, 0x1E),
            warning_fg: Color32::from_rgb(0xF5, 0x9E, 0x0B),
            warning_border: Color32::from_rgb(0x61, 0x44, 0x17),
            warning_bg: Color32::from_rgb(0x2B, 0x22, 0x14),
        }
    }

    fn with_infinite_unchecked(self, infinite: InfiniteThemeConfig) -> Self {
        let clean = infinite.sanitized();
        let has_manual_bg = clean.background_color.is_some();
        let mut out = if let Some(target_color) = clean.custom_color {
            self.with_infinite_custom_color(
                target_color,
                clean.tint_intensity,
                clean.auto_contrast,
                has_manual_bg,
            )
        } else {
            self
        };
        if let Some(background_color) = clean.background_color {
            out.apply_manual_background_color(background_color, clean.auto_contrast);
        }
        if let Some(toolbar_color) = clean.toolbar_color {
            out.apply_chrome_bar_color(
                to_color32(InfiniteThemeConfig::sanitize_custom_color(toolbar_color)),
                clean.auto_contrast,
            );
        }
        if let Some(icon_color) = clean.icon_color {
            out.apply_manual_icon_color(icon_color, clean.auto_contrast);
        }
        if let Some(button_color) = clean.button_color {
            out.apply_manual_button_color(button_color, clean.auto_contrast);
        }
        if let Some(canvas_color) = clean.canvas_color {
            out.canvas_bg = to_color32(InfiniteThemeConfig::sanitize_custom_color(canvas_color));
        }
        out
    }

    fn apply_chrome_bar_color(&mut self, header_bg: Color32, auto_contrast: bool) {
        let maybe_contrast =
            |fg: Color32, bgs: &[Color32], min_ratio: f32, prefer: Option<bool>| {
                if auto_contrast {
                    ensure_contrast_against(fg, bgs, min_ratio, prefer)
                } else {
                    fg
                }
            };
        let hdr_ok_l = oklch_lightness(to_doc_color(header_bg));
        let tab_tier_target = if hdr_ok_l >= 0.72 {
            with_oklch_l(header_bg, (hdr_ok_l - 0.055).max(0.55))
        } else if hdr_ok_l <= 0.25 {
            with_oklch_l(header_bg, (hdr_ok_l + 0.12).clamp(0.22, 0.36))
        } else if hdr_ok_l <= 0.34 {
            with_oklch_l(header_bg, (hdr_ok_l - 0.065).max(0.12))
        } else {
            with_oklch_l(header_bg, (hdr_ok_l + 0.08).min(0.88))
        };

        let header_fg_is_light = if auto_contrast {
            wcag_contrast(Color32::WHITE, header_bg) >= 4.6
        } else {
            self.is_dark
        };

        let (
            header_track_bg,
            header_control_hover,
            header_active_bg,
            header_border,
            header_fg,
            header_fg_muted,
            header_active_fg,
            brand_craft,
        ) = if header_fg_is_light {
            let track = maybe_contrast(
                lerp_c32(header_bg, Color32::WHITE, 0.07),
                &[Color32::WHITE],
                4.55,
                Some(false),
            );
            let hover = maybe_contrast(
                lerp_c32(header_bg, Color32::WHITE, 0.14),
                &[Color32::WHITE],
                4.5,
                Some(false),
            );
            let active = if hdr_ok_l <= 0.22 {
                lerp_c32(header_bg, Color32::WHITE, 0.14)
            } else if self.is_dark && hdr_ok_l <= 0.36 {
                lerp_c32(header_bg, self.accent, 0.18)
            } else {
                lerp_c32(header_bg, Color32::from_rgb(0x0C, 0x10, 0x16), 0.22)
            };
            let h_border = lerp_c32(header_bg, Color32::WHITE, 0.18);
            let h_bgs = [header_bg, track, hover];
            let fg = maybe_contrast(Color32::WHITE, &h_bgs, 6.0, Some(true));
            let fg_muted = maybe_contrast(
                lerp_c32(header_bg, Color32::WHITE, 0.88),
                &h_bgs,
                4.5,
                Some(true),
            );
            let active_fg_seed = if self.is_dark && hdr_ok_l <= 0.36 {
                self.accent
            } else {
                Color32::WHITE
            };
            let active_fg = maybe_contrast(active_fg_seed, &[active], 5.5, Some(true));
            let craft_seed = if self.is_dark {
                self.accent
            } else {
                Color32::WHITE
            };
            let craft = maybe_contrast(craft_seed, &[header_bg], 4.5, Some(true));
            (
                track, hover, active, h_border, fg, fg_muted, active_fg, craft,
            )
        } else {
            let dark_ink_seed = with_oklch_l(header_bg, 0.16);
            let dark_ink = if auto_contrast {
                ensure_contrast_against(dark_ink_seed, &[header_bg], 6.5, Some(false))
            } else {
                dark_ink_seed
            };
            let track = if auto_contrast {
                ensure_contrast_against(
                    lerp_c32(header_bg, dark_ink, 0.06),
                    &[dark_ink],
                    4.6,
                    Some(true),
                )
            } else {
                lerp_c32(header_bg, dark_ink, 0.06)
            };
            let hover = if auto_contrast {
                ensure_contrast_against(
                    lerp_c32(header_bg, dark_ink, 0.12),
                    &[dark_ink],
                    4.5,
                    Some(true),
                )
            } else {
                lerp_c32(header_bg, dark_ink, 0.12)
            };
            let active = if auto_contrast {
                ensure_contrast_against(
                    lerp_c32(header_bg, dark_ink, 0.18),
                    &[dark_ink],
                    4.5,
                    Some(true),
                )
            } else {
                lerp_c32(header_bg, dark_ink, 0.18)
            };
            let h_border = lerp_c32(header_bg, dark_ink, 0.16);
            let h_bgs = [header_bg, track, hover];
            let fg = maybe_contrast(dark_ink, &h_bgs, 6.0, Some(false));
            let fg_muted = maybe_contrast(
                lerp_c32(dark_ink, header_bg, 0.24),
                &h_bgs,
                4.5,
                Some(false),
            );
            let active_fg = maybe_contrast(dark_ink, &[active], 6.0, Some(false));
            let craft = maybe_contrast(self.accent, &[header_bg], 4.5, Some(false));
            (
                track, hover, active, h_border, fg, fg_muted, active_fg, craft,
            )
        };

        let tab_strip_bg = if !auto_contrast {
            tab_tier_target
        } else if header_fg_is_light {
            if wcag_contrast(Color32::WHITE, tab_tier_target) >= 4.55 {
                tab_tier_target
            } else {
                ensure_contrast_against(
                    with_oklch_l(header_bg, (hdr_ok_l - 0.06).max(0.12)),
                    &[Color32::WHITE],
                    4.6,
                    Some(false),
                )
            }
        } else {
            ensure_contrast_against(tab_tier_target, &[header_fg], 5.0, Some(true))
        };

        self.header_bg = header_bg;
        self.header_border = header_border;
        self.header_fg = header_fg;
        self.header_fg_muted = header_fg_muted;
        self.header_track_bg = header_track_bg;
        self.header_control_hover = header_control_hover;
        self.header_active_bg = header_active_bg;
        self.header_active_fg = header_active_fg;
        self.brand_craft = brand_craft;
        self.tab_strip_bg = tab_strip_bg;
    }

    fn apply_manual_background_color(&mut self, background_color: Color, auto_contrast: bool) {
        let clean_raw = InfiniteThemeConfig::sanitize_custom_color(background_color);
        let raw = to_color32(clean_raw);
        let bg_ok_l = oklch_lightness(clean_raw);
        let dark_ink = Color32::from_rgb(0x18, 0x1A, 0x1F);
        let surface_is_dark = wcag_contrast(Color32::WHITE, raw) > wcag_contrast(dark_ink, raw);

        let panel_bg = raw;
        let (toolbar_bg, field_bg) = if surface_is_dark {
            let mut tb = with_oklch_l(raw, (bg_ok_l + 0.037).clamp(0.16, 0.92));
            let mut fb = with_oklch_l(raw, (bg_ok_l + 0.070).clamp(0.22, 0.95));
            if auto_contrast {
                if wcag_contrast(Color32::WHITE, tb) < 4.6 {
                    tb = with_oklch_l(raw, (bg_ok_l - 0.045).max(0.10));
                }
                if wcag_contrast(Color32::WHITE, fb) < 4.6 {
                    fb = with_oklch_l(raw, (bg_ok_l - 0.085).max(0.08));
                }
            }
            (tb, fb)
        } else {
            let mut tb = with_oklch_l(raw, (bg_ok_l - 0.020).max(0.18));
            let fb = lerp_c32(raw, Color32::WHITE, 0.42);
            if auto_contrast && wcag_contrast(dark_ink, tb) < 4.6 {
                tb = lerp_c32(raw, Color32::WHITE, 0.18);
            }
            (tb, fb)
        };

        let border_raw = if surface_is_dark {
            with_oklch_l(raw, (bg_ok_l + 0.16).clamp(0.32, 0.85))
        } else {
            with_oklch_l(raw, (bg_ok_l - 0.14).max(0.18))
        };
        let border = if auto_contrast {
            ensure_contrast_against(
                border_raw,
                &[panel_bg, field_bg],
                1.28,
                Some(surface_is_dark),
            )
        } else {
            border_raw
        };

        let raw_soft = lerp_c32(
            panel_bg,
            self.accent,
            if surface_is_dark { 0.14 } else { 0.04 },
        );
        let accent_soft = if auto_contrast {
            if surface_is_dark && wcag_contrast(Color32::WHITE, raw_soft) < 7.0 {
                ensure_contrast_against(raw_soft, &[Color32::WHITE], 7.0, Some(false))
            } else if !surface_is_dark && wcag_contrast(dark_ink, raw_soft) < 7.0 {
                ensure_contrast_against(raw_soft, &[dark_ink], 7.0, Some(true))
            } else {
                raw_soft
            }
        } else {
            raw_soft
        };

        let body_bgs = [panel_bg, toolbar_bg, field_bg, accent_soft];
        let raw_chroma = raw.r().max(raw.g()).max(raw.b()) - raw.r().min(raw.g()).min(raw.b());
        let tint_weight = if raw_chroma <= 12 { 0.0 } else { 1.0 };
        let (text_seed, muted_seed) = if surface_is_dark {
            (
                lerp_c32(
                    Color32::from_rgb(0xEF, 0xF2, 0xF7),
                    with_oklch_l(raw, 0.94),
                    0.14 * tint_weight,
                ),
                lerp_c32(
                    Color32::from_rgb(0xA3, 0xAC, 0xB9),
                    with_oklch_l(raw, 0.75),
                    0.18 * tint_weight,
                ),
            )
        } else {
            (
                lerp_c32(
                    Color32::from_rgb(0x1B, 0x20, 0x28),
                    with_oklch_l(raw, 0.22),
                    0.12 * tint_weight,
                ),
                lerp_c32(
                    Color32::from_rgb(0x5B, 0x62, 0x6E),
                    with_oklch_l(raw, 0.45),
                    0.16 * tint_weight,
                ),
            )
        };

        let (text, text_muted) = if auto_contrast {
            (
                ensure_contrast_against(text_seed, &body_bgs, 7.0, Some(surface_is_dark)),
                ensure_contrast_against(muted_seed, &body_bgs, 4.5, Some(surface_is_dark)),
            )
        } else {
            (text_seed, muted_seed)
        };

        if auto_contrast {
            let accent =
                ensure_contrast_against(self.accent, &body_bgs, 4.5, Some(surface_is_dark));
            let accent_ok_l = oklch_lightness(to_doc_color(accent));
            let next_hover_l = if surface_is_dark {
                (accent_ok_l + 0.06).min(0.95)
            } else {
                (accent_ok_l - 0.06).max(0.18)
            };
            let accent_hover = ensure_contrast_against(
                with_oklch_l(accent, next_hover_l),
                &body_bgs,
                4.5,
                Some(surface_is_dark),
            );
            let on_accent =
                if wcag_contrast(Color32::WHITE, accent) >= wcag_contrast(dark_ink, accent) {
                    ensure_contrast_against(Color32::WHITE, &[accent], 4.5, Some(true))
                } else {
                    ensure_contrast_against(dark_ink, &[accent], 4.5, Some(false))
                };
            self.accent = accent;
            self.accent_hover = accent_hover;
            self.on_accent = on_accent;
            self.primary_btn_bg = accent;
            self.primary_btn_hover = accent_hover;
            self.primary_btn_fg = on_accent;
        }

        self.panel_bg = panel_bg;
        self.toolbar_bg = toolbar_bg;
        self.field_bg = field_bg;
        self.border = border;
        self.accent_soft = accent_soft;
        self.text = text;
        self.text_muted = text_muted;
        self.icon_fg = text;
        self.icon_fg_muted = text_muted;
    }

    fn apply_manual_icon_color(&mut self, icon_color: Color, auto_contrast: bool) {
        let raw = to_color32(InfiniteThemeConfig::sanitize_custom_color(icon_color));
        let header_bgs = [
            self.header_bg,
            self.header_track_bg,
            self.header_control_hover,
        ];
        let body_bgs = [
            self.panel_bg,
            self.toolbar_bg,
            self.field_bg,
            self.accent_soft,
        ];

        let header_fg = if auto_contrast {
            ensure_contrast_against(raw, &header_bgs, 4.5, None)
        } else {
            raw
        };
        let header_fg_muted = if auto_contrast {
            ensure_contrast_against(
                lerp_c32(header_fg, self.header_bg, 0.24),
                &header_bgs,
                4.5,
                None,
            )
        } else {
            lerp_c32(header_fg, self.header_bg, 0.24)
        };
        let header_active_fg = if auto_contrast {
            ensure_contrast_against(raw, &[self.header_active_bg], 4.5, None)
        } else {
            raw
        };
        let brand_craft = if auto_contrast {
            ensure_contrast_against(raw, &[self.header_bg], 4.5, None)
        } else {
            raw
        };
        let icon_fg = if auto_contrast {
            ensure_contrast_against(raw, &body_bgs, 3.5, None)
        } else {
            raw
        };
        let icon_fg_muted = if auto_contrast {
            ensure_contrast_against(lerp_c32(icon_fg, self.panel_bg, 0.25), &body_bgs, 3.0, None)
        } else {
            lerp_c32(icon_fg, self.panel_bg, 0.25)
        };

        self.header_fg = header_fg;
        self.header_fg_muted = header_fg_muted;
        self.header_active_fg = header_active_fg;
        self.brand_craft = brand_craft;
        self.icon_fg = icon_fg;
        self.icon_fg_muted = icon_fg_muted;
        self.has_custom_icon_color = true;
    }

    fn apply_manual_button_color(&mut self, button_color: Color, auto_contrast: bool) {
        let raw = to_color32(InfiniteThemeConfig::sanitize_custom_color(button_color));
        let body_bgs = [self.panel_bg, self.toolbar_bg, self.field_bg];
        let bg = if auto_contrast {
            ensure_contrast_against(raw, &body_bgs, 1.30, Some(self.is_dark))
        } else {
            raw
        };
        let bg_ok_l = oklch_lightness(to_doc_color(bg));
        let hover_target_l = if bg_ok_l < 0.35 {
            (bg_ok_l + 0.08).min(0.95)
        } else {
            (bg_ok_l - 0.06).max(0.18)
        };
        let hover = with_oklch_l(bg, hover_target_l);
        let dark_fg = Color32::from_rgb(0x14, 0x18, 0x20);
        let pick_fg = if wcag_contrast(Color32::WHITE, bg) >= wcag_contrast(dark_fg, bg) {
            Color32::WHITE
        } else {
            dark_fg
        };
        let fg = if auto_contrast {
            ensure_contrast_against(pick_fg, &[bg, hover], 4.5, None)
        } else {
            pick_fg
        };
        self.primary_btn_bg = bg;
        self.primary_btn_hover = hover;
        self.primary_btn_fg = fg;
    }

    fn with_infinite_custom_color(
        self,
        target: Color,
        tint_intensity: f32,
        auto_contrast: bool,
        defer_accent_contrast: bool,
    ) -> Self {
        let clean_target = InfiniteThemeConfig::sanitize_custom_color(target);
        let picked_c32 = to_color32(clean_target);
        let t_int =
            (InfiniteThemeConfig::sanitize_tint_intensity(tint_intensity) / 100.0).clamp(0.0, 1.0);
        let maybe_contrast =
            |fg: Color32, bgs: &[Color32], min_ratio: f32, prefer: Option<bool>| {
                if auto_contrast {
                    ensure_contrast_against(fg, bgs, min_ratio, prefer)
                } else {
                    fg
                }
            };

        let mut out = if !self.is_dark {
            let neutral_field = Color32::WHITE;
            let neutral_panel = Color32::from_rgb(0xFA, 0xFB, 0xFC);
            let neutral_toolbar = Color32::from_rgb(0xF3, 0xF5, 0xF7);
            let neutral_canvas = Color32::from_rgb(0xEA, 0xED, 0xF1);
            let neutral_border = Color32::from_rgb(0xD8, 0xDD, 0xE4);
            let neutral_header = Color32::from_rgb(0xF0, 0xF2, 0xF5);
            let neutral_text = Color32::from_rgb(0x1B, 0x20, 0x28);
            let neutral_muted = Color32::from_rgb(0x5B, 0x62, 0x6E);

            let field_bg = lerp_c32(
                neutral_field,
                lerp_c32(Color32::WHITE, picked_c32, 0.03),
                t_int,
            );
            let panel_bg = lerp_c32(
                neutral_panel,
                lerp_c32(Color32::WHITE, picked_c32, 0.06),
                t_int,
            );
            let toolbar_bg = lerp_c32(
                neutral_toolbar,
                lerp_c32(Color32::WHITE, picked_c32, 0.10),
                t_int,
            );
            let canvas_bg = lerp_c32(
                neutral_canvas,
                lerp_c32(Color32::WHITE, picked_c32, 0.14),
                t_int,
            );
            let accent_soft_target = lerp_c32(Color32::WHITE, picked_c32, 0.17);
            let accent_soft = lerp_c32(
                Color32::from_rgb(0xEB, 0xEE, 0xF2),
                accent_soft_target,
                0.35 + 0.65 * t_int,
            );
            let border_target = lerp_c32(Color32::from_rgb(0xDC, 0xE0, 0xE6), picked_c32, 0.28);
            let border = maybe_contrast(
                lerp_c32(neutral_border, border_target, t_int),
                &[panel_bg, field_bg],
                1.28,
                Some(false),
            );
            let header_bg = lerp_c32(neutral_header, picked_c32, t_int);

            let body_bgs = [panel_bg, toolbar_bg, field_bg, accent_soft];
            let text = maybe_contrast(
                lerp_c32(neutral_text, with_oklch_l(picked_c32, 0.22), 0.12 * t_int),
                &body_bgs,
                7.0,
                Some(false),
            );
            let text_muted = maybe_contrast(
                lerp_c32(neutral_muted, with_oklch_l(picked_c32, 0.45), 0.16 * t_int),
                &body_bgs,
                4.5,
                Some(false),
            );
            let accent = if defer_accent_contrast {
                picked_c32
            } else {
                maybe_contrast(picked_c32, &body_bgs, 4.5, Some(false))
            };
            let accent_ok_l = oklch_lightness(to_doc_color(accent));
            let accent_hover = if defer_accent_contrast {
                with_oklch_l(accent, (accent_ok_l - 0.06).max(0.18))
            } else {
                maybe_contrast(
                    with_oklch_l(accent, (accent_ok_l - 0.06).max(0.18)),
                    &body_bgs,
                    4.5,
                    Some(false),
                )
            };
            let on_accent = if wcag_contrast(Color32::WHITE, accent) >= 4.5 {
                Color32::WHITE
            } else {
                maybe_contrast(
                    Color32::from_rgb(0x18, 0x1A, 0x1F),
                    &[accent],
                    4.5,
                    Some(false),
                )
            };

            let mut tokens = Self {
                is_dark: false,
                toolbar_bg,
                panel_bg,
                canvas_bg,
                border,
                text,
                text_muted,
                icon_fg: text,
                icon_fg_muted: text_muted,
                has_custom_icon_color: false,
                accent,
                accent_hover,
                accent_soft,
                on_accent,
                primary_btn_bg: accent,
                primary_btn_hover: accent_hover,
                primary_btn_fg: on_accent,
                field_bg,
                header_bg,
                ..self
            };
            tokens.apply_chrome_bar_color(header_bg, auto_contrast);
            tokens
        } else {
            let neutral_canvas = Color32::from_rgb(0x18, 0x19, 0x1C);
            let neutral_panel = Color32::from_rgb(0x20, 0x22, 0x26);
            let neutral_toolbar = Color32::from_rgb(0x26, 0x29, 0x2E);
            let neutral_header = Color32::from_rgb(0x27, 0x2B, 0x32);
            let neutral_field = Color32::from_rgb(0x2E, 0x31, 0x38);
            let neutral_border = Color32::from_rgb(0x3D, 0x41, 0x4A);
            let neutral_text = Color32::from_rgb(0xEF, 0xF2, 0xF7);
            let neutral_muted = Color32::from_rgb(0xA3, 0xAC, 0xB9);

            let canvas_bg = lerp_c32(neutral_canvas, with_oklch_l(picked_c32, 0.21), 0.52 * t_int);
            let panel_bg = lerp_c32(neutral_panel, with_oklch_l(picked_c32, 0.25), 0.62 * t_int);
            let toolbar_bg = lerp_c32(
                neutral_toolbar,
                with_oklch_l(picked_c32, 0.29),
                0.66 * t_int,
            );
            let header_bg = lerp_c32(neutral_header, picked_c32, t_int);
            let field_bg = lerp_c32(neutral_field, with_oklch_l(picked_c32, 0.33), 0.58 * t_int);
            let border_raw = lerp_c32(neutral_border, with_oklch_l(picked_c32, 0.42), 0.64 * t_int);
            let border = maybe_contrast(border_raw, &[panel_bg, field_bg], 1.28, Some(true));

            let prelim_bgs = [panel_bg, toolbar_bg, field_bg];
            let prelim_accent = if defer_accent_contrast {
                picked_c32
            } else {
                maybe_contrast(picked_c32, &prelim_bgs, 4.7, Some(true))
            };
            let accent_soft_raw = lerp_c32(panel_bg, prelim_accent, 0.14 + 0.12 * t_int);
            let accent_soft =
                if auto_contrast && wcag_contrast(Color32::WHITE, accent_soft_raw) < 7.5 {
                    ensure_contrast_against(accent_soft_raw, &[Color32::WHITE], 7.5, Some(false))
                } else {
                    accent_soft_raw
                };
            let accent_bgs = [panel_bg, toolbar_bg, field_bg, accent_soft];
            let accent = if defer_accent_contrast {
                picked_c32
            } else {
                maybe_contrast(prelim_accent, &accent_bgs, 4.5, Some(true))
            };
            let accent_ok_l = oklch_lightness(to_doc_color(accent));
            let accent_hover = maybe_contrast(
                with_oklch_l(accent, (accent_ok_l + 0.06).min(0.95)),
                &accent_bgs,
                4.5,
                Some(true),
            );
            let dark_on_accent = Color32::from_rgb(0x10, 0x13, 0x18);
            let on_accent =
                if wcag_contrast(dark_on_accent, accent) >= wcag_contrast(Color32::WHITE, accent) {
                    maybe_contrast(dark_on_accent, &[accent], 4.5, Some(false))
                } else {
                    maybe_contrast(Color32::WHITE, &[accent], 4.5, Some(true))
                };

            let text = maybe_contrast(
                lerp_c32(neutral_text, with_oklch_l(picked_c32, 0.94), 0.14 * t_int),
                &accent_bgs,
                7.0,
                Some(true),
            );
            let text_muted = maybe_contrast(
                lerp_c32(neutral_muted, with_oklch_l(picked_c32, 0.75), 0.18 * t_int),
                &accent_bgs,
                4.5,
                Some(true),
            );

            let mut tokens = Self {
                is_dark: true,
                toolbar_bg,
                panel_bg,
                canvas_bg,
                border,
                text,
                text_muted,
                icon_fg: text,
                icon_fg_muted: text_muted,
                has_custom_icon_color: false,
                accent,
                accent_hover,
                accent_soft,
                on_accent,
                primary_btn_bg: accent,
                primary_btn_hover: accent_hover,
                primary_btn_fg: on_accent,
                field_bg,
                header_bg,
                ..self
            };
            tokens.apply_chrome_bar_color(header_bg, auto_contrast);
            tokens
        };
        if !auto_contrast {
            out.has_custom_icon_color = false;
        }
        out
    }
}

/// Ensures PaperCraft's bundled Roboto (Regular/Medium/Bold) and Bricolage Grotesque Bold display
/// font are installed into `ctx`.
pub fn ensure_ui_fonts_installed(ctx: &egui::Context) {
    let ready_id = egui::Id::unique(UI_FONTS_READY_KEY);
    if ctx.data(|d| d.get_temp::<bool>(ready_id)).unwrap_or(false) {
        return;
    }
    let medium_family = egui::FontFamily::Name(UI_MEDIUM_FONT_FAMILY.into());
    let bold_family = egui::FontFamily::Name(UI_BOLD_FONT_FAMILY.into());
    let brand_family = egui::FontFamily::Name(BRAND_DISPLAY_FAMILY.into());

    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        "roboto_regular".to_owned(),
        std::sync::Arc::new(egui::FontData::from_static(ROBOTO_REGULAR_TTF)),
    );
    fonts.font_data.insert(
        "roboto_medium".to_owned(),
        std::sync::Arc::new(egui::FontData::from_static(ROBOTO_MEDIUM_TTF)),
    );
    fonts.font_data.insert(
        "roboto_bold".to_owned(),
        std::sync::Arc::new(egui::FontData::from_static(ROBOTO_BOLD_TTF)),
    );
    fonts.font_data.insert(
        "bricolage_bold".to_owned(),
        std::sync::Arc::new(egui::FontData::from_static(BRAND_DISPLAY_BOLD_TTF)),
    );

    let base_prop_fallback = fonts
        .families
        .get(&egui::FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();

    let mut ui_prop = vec!["roboto_regular".to_owned()];
    ui_prop.extend(base_prop_fallback.iter().cloned());
    fonts
        .families
        .insert(egui::FontFamily::Proportional, ui_prop);

    let mut ui_medium = vec!["roboto_medium".to_owned()];
    ui_medium.extend(base_prop_fallback.iter().cloned());
    fonts.families.insert(medium_family, ui_medium);

    let mut ui_bold = vec!["roboto_bold".to_owned()];
    ui_bold.extend(base_prop_fallback.iter().cloned());
    fonts.families.insert(bold_family, ui_bold);

    let mut brand_list = vec!["bricolage_bold".to_owned()];
    brand_list.extend(base_prop_fallback);
    fonts.families.insert(brand_family, brand_list);

    ctx.set_fonts(fonts);
    ctx.data_mut(|d| d.insert_temp(ready_id, true));
}

#[inline]
#[must_use]
pub fn ui_regular_font(size: f32) -> egui::FontId {
    egui::FontId::proportional(size)
}

#[inline]
#[must_use]
pub fn ui_medium_font(size: f32) -> egui::FontId {
    egui::FontId::new(size, egui::FontFamily::Name(UI_MEDIUM_FONT_FAMILY.into()))
}

#[inline]
#[must_use]
pub fn ui_bold_font(size: f32) -> egui::FontId {
    egui::FontId::new(size, egui::FontFamily::Name(UI_BOLD_FONT_FAMILY.into()))
}

#[inline]
#[must_use]
pub fn ui_button_text_format(size: f32, color: Color32) -> egui::TextFormat {
    egui::TextFormat {
        font_id: ui_medium_font(size),
        color,
        extra_letter_spacing: 0.1,
        ..Default::default()
    }
}

#[must_use]
pub fn layout_button_label(
    painter: &egui::Painter,
    text: &str,
    size: f32,
    color: Color32,
) -> std::sync::Arc<egui::Galley> {
    let mut job =
        egui::text::LayoutJob::single_section(text.to_owned(), ui_button_text_format(size, color));
    job.wrap.max_width = f32::INFINITY;
    job.wrap.max_rows = 1;
    painter.layout_job(job)
}

#[inline]
#[must_use]
pub fn ui_heading(text: impl Into<String>, size: f32, color: Color32) -> egui::RichText {
    egui::RichText::new(text)
        .font(ui_bold_font(size))
        .color(color)
}

#[inline]
#[must_use]
pub fn ui_label_strong(text: impl Into<String>, size: f32, color: Color32) -> egui::RichText {
    egui::RichText::new(text)
        .font(ui_medium_font(size))
        .color(color)
}

#[inline]
#[must_use]
pub fn ui_label(text: impl Into<String>, size: f32, color: Color32) -> egui::RichText {
    egui::RichText::new(text)
        .font(ui_regular_font(size))
        .color(color)
}

#[inline]
#[must_use]
pub fn ui_subtitle(text: impl Into<String>, color: Color32) -> egui::RichText {
    ui_label(text, 12.5, color)
}

#[inline]
#[must_use]
pub fn ui_caption(text: impl Into<String>, color: Color32) -> egui::RichText {
    ui_label(text, 12.0, color)
}

/// Builds the single-line `"Paper Craft Sync"` header wordmark in PaperCraft's display font
/// (`Bricolage Grotesque Bold`) with theme-harmonized accent tint on `"Craft"`.
pub fn brand_wordmark_job(font_size: f32, t: &Tokens) -> egui::text::LayoutJob {
    let family = egui::FontFamily::Name(BRAND_DISPLAY_FAMILY.into());
    let primary_ink = ensure_contrast_against(t.text, &[t.header_bg], 6.5, Some(t.is_dark));
    let base = egui::TextFormat {
        font_id: egui::FontId::new(font_size, family),
        color: primary_ink,
        extra_letter_spacing: -0.25,
        ..Default::default()
    };
    let mut craft = base.clone();
    craft.color = t.brand_craft;
    let mut sync = base.clone();
    sync.color = primary_ink;

    let mut job = egui::text::LayoutJob::default();
    job.append("Paper ", 0.0, base);
    job.append("Craft", 0.0, craft);
    job.append(" Sync", 0.0, sync);
    job
}

/// Applies the active PaperCraft studio palette (`Light` or `Dark`), fonts, shadows, and soft
/// floating scrollbar style to standard `egui` widgets.
pub fn apply_visuals(ctx: &egui::Context, theme: UiTheme) {
    ensure_ui_fonts_installed(ctx);
    let t = Tokens::for_theme(theme);
    let hairline = t.hairline();
    let surface_rim = t.surface_rim();
    let control_border = t.control_border();
    let modal_shadow = t.modal_shadow();
    let popover_shadow = t.popover_shadow();
    let egui_theme = match theme {
        UiTheme::Light => egui::Theme::Light,
        UiTheme::Dark => egui::Theme::Dark,
    };
    let active_style = ctx.style_of(egui_theme);
    let needs_apply = ctx.theme() != egui_theme
        || active_style.visuals.dark_mode != t.is_dark
        || active_style.visuals.panel_fill != t.panel_bg
        || active_style.visuals.extreme_bg_color != t.field_bg
        || active_style.visuals.faint_bg_color != t.toolbar_bg
        || active_style.visuals.override_text_color != Some(t.text)
        || active_style.visuals.widgets.noninteractive.bg_stroke.color != hairline
        || active_style.visuals.widgets.inactive.bg_stroke.color != control_border
        || active_style.visuals.window_stroke.color != surface_rim
        || active_style.interaction.selectable_labels
        || (active_style.animation_time - STANDARD_DURATION_S).abs() > 1e-4;
    if !needs_apply {
        return;
    }

    ctx.set_theme(egui_theme);
    let mut visuals = if t.is_dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    visuals.override_text_color = Some(t.text);
    visuals.panel_fill = t.panel_bg;
    visuals.window_fill = t.field_bg;
    visuals.window_stroke = egui::Stroke::new(1.0, surface_rim);
    visuals.window_shadow = modal_shadow;
    visuals.popup_shadow = popover_shadow;
    visuals.faint_bg_color = t.toolbar_bg;
    visuals.extreme_bg_color = t.field_bg;
    visuals.selection.bg_fill = t.accent_soft;
    visuals.selection.stroke = egui::Stroke::new(1.5, t.accent);

    let control_radius = egui::CornerRadius::same(9);
    visuals.widgets.noninteractive.bg_fill = t.panel_bg;
    visuals.widgets.noninteractive.weak_bg_fill = t.toolbar_bg;
    visuals.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, hairline);
    visuals.widgets.noninteractive.fg_stroke = egui::Stroke::new(1.0, t.text);
    visuals.widgets.noninteractive.corner_radius = control_radius;

    visuals.widgets.inactive.bg_fill = t.field_bg;
    visuals.widgets.inactive.weak_bg_fill = t.field_bg;
    visuals.widgets.inactive.bg_stroke = egui::Stroke::new(1.0, control_border);
    visuals.widgets.inactive.fg_stroke = egui::Stroke::new(1.0, t.text);
    visuals.widgets.inactive.corner_radius = control_radius;

    visuals.widgets.hovered.bg_fill = t.accent_soft;
    visuals.widgets.hovered.weak_bg_fill = t.accent_soft;
    visuals.widgets.hovered.bg_stroke = egui::Stroke::new(1.0, t.accent);
    visuals.widgets.hovered.fg_stroke = egui::Stroke::new(1.0, t.text);
    visuals.widgets.hovered.corner_radius = control_radius;

    visuals.widgets.active.bg_fill = t.accent;
    visuals.widgets.active.weak_bg_fill = t.accent;
    visuals.widgets.active.bg_stroke = egui::Stroke::new(1.0, t.accent);
    visuals.widgets.active.fg_stroke = egui::Stroke::new(1.0, t.on_accent);
    visuals.widgets.active.corner_radius = control_radius;

    visuals.widgets.open.bg_fill = t.accent_soft;
    visuals.widgets.open.weak_bg_fill = t.accent_soft;
    visuals.widgets.open.bg_stroke = egui::Stroke::new(1.0, t.accent);
    visuals.widgets.open.fg_stroke = egui::Stroke::new(1.0, t.text);
    visuals.widgets.open.corner_radius = control_radius;

    ctx.set_visuals(visuals);
    ctx.all_styles_mut(|style| {
        style.animation_time = STANDARD_DURATION_S;
        style.scroll_animation =
            egui::style::ScrollAnimation::new(1100.0, egui::Rangef::new(0.10, 0.24));
        style.interaction.tooltip_delay = TOOLTIP_DELAY_S;
        style.interaction.tooltip_grace_time = TOOLTIP_GRACE_S;
        style.interaction.selectable_labels = false;

        let mut scroll = egui::style::ScrollStyle::floating();
        scroll.bar_width = 7.5;
        scroll.floating_width = 4.5;
        scroll.handle_min_length = 46.0;
        scroll.bar_inner_margin = 2.0;
        scroll.bar_outer_margin = 2.0;
        scroll.floating_allocated_width = 0.0;
        scroll.foreground_color = true;
        scroll.dormant_background_opacity = 0.0;
        scroll.active_background_opacity = 0.04;
        scroll.interact_background_opacity = 0.08;
        scroll.dormant_handle_opacity = 0.22;
        scroll.active_handle_opacity = 0.38;
        scroll.interact_handle_opacity = 0.58;
        style.spacing.scroll = scroll;
    });
}

#[inline]
pub fn clamp01(x: f32) -> f32 {
    if x.is_finite() {
        x.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

#[inline]
pub fn sanitize_dt(dt: f32) -> f32 {
    if dt.is_finite() && dt > 0.0 {
        dt.min(MAX_FRAME_DT_S)
    } else {
        0.0
    }
}

#[inline]
pub fn ease_out_cubic(t: f32) -> f32 {
    let t = clamp01(t);
    let inv = 1.0 - t;
    1.0 - inv * inv * inv
}

#[inline]
pub fn smoothstep(t: f32) -> f32 {
    let t = clamp01(t);
    t * t * (3.0 - 2.0 * t)
}

/// Standard UI button & option-switch easing (`cubic-bezier(0.4, 0.0, 0.2, 1.0)`).
#[inline]
pub fn ease_standard(t: f32) -> f32 {
    let t = clamp01(t);
    if t <= 0.0 {
        return 0.0;
    }
    if t >= 1.0 {
        return 1.0;
    }
    let mut lo = 0.0_f32;
    let mut hi = 1.0_f32;
    let mut u = t;
    for _ in 0..6 {
        let x = ((1.6 * u - 1.8) * u + 1.2) * u;
        let err = x - t;
        if err < 0.0 {
            lo = u;
        } else {
            hi = u;
        }
        if err.abs() <= 1e-6 {
            break;
        }
        let dx = (4.8 * u - 3.6) * u + 1.2;
        let next = u - err / dx.max(0.5);
        u = if next > lo && next < hi {
            next
        } else {
            0.5 * (lo + hi)
        };
    }
    smoothstep(u)
}

#[inline]
pub fn hover_factor(ctx: &egui::Context, id: egui::Id, active: bool) -> f32 {
    ctx.animate_bool_with_time_and_easing(id, active, BUTTON_DURATION_S, ease_standard)
}

#[inline]
pub fn select_factor(ctx: &egui::Context, id: egui::Id, selected: bool) -> f32 {
    ctx.animate_bool_with_time_and_easing(id, selected, SWITCH_DURATION_S, ease_standard)
}

#[inline]
pub fn press_factor(ctx: &egui::Context, id: egui::Id, pressed: bool) -> f32 {
    ctx.animate_bool_with_time_and_easing(id, pressed, PRESS_DURATION_S, ease_standard)
}

#[inline]
pub fn enabled_factor(ctx: &egui::Context, id: egui::Id, enabled: bool) -> f32 {
    ctx.animate_bool_with_time_and_easing(id, enabled, BUTTON_DURATION_S, ease_standard)
}

#[inline]
pub fn lerp_f32(a: f32, b: f32, t: f32) -> f32 {
    let u = clamp01(t);
    a + (b - a) * u
}

#[inline]
pub fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    a.lerp_to_gamma(b, clamp01(t))
}

#[derive(Clone, Copy, Debug)]
struct EasedScalarState {
    start: f32,
    current: f32,
    target: f32,
    progress: f32,
    last_pass_nr: u64,
}

pub fn eased_value(ctx: &egui::Context, id: egui::Id, target: f32, duration_s: f32) -> f32 {
    eased_value_with_easing(ctx, id, target, duration_s, ease_out_cubic)
}

pub fn eased_value_with_easing(
    ctx: &egui::Context,
    id: egui::Id,
    target: f32,
    duration_s: f32,
    easing: fn(f32) -> f32,
) -> f32 {
    if !target.is_finite() {
        return 0.0;
    }
    if !duration_s.is_finite() || duration_s <= 0.0 {
        return target;
    }
    let pass = ctx.cumulative_pass_nr();
    let dt = sanitize_dt(ctx.input(|i| i.stable_dt));
    let next = match ctx.data(|d| d.get_temp::<EasedScalarState>(id)) {
        None => EasedScalarState {
            start: target,
            current: target,
            target,
            progress: 1.0,
            last_pass_nr: pass,
        },
        Some(mut st) => {
            if !st.current.is_finite() || !st.target.is_finite() {
                st = EasedScalarState {
                    start: target,
                    current: target,
                    target,
                    progress: 1.0,
                    last_pass_nr: pass,
                };
            } else if (st.target - target).abs() > 1e-4 {
                st.start = st.current;
                st.target = target;
                st.progress = 0.0;
                st.last_pass_nr = pass;
            } else if st.progress < 1.0 && st.last_pass_nr != pass {
                st.progress = (st.progress + dt / duration_s).min(1.0);
                st.current = if st.progress >= 1.0 {
                    st.target
                } else {
                    lerp_f32(st.start, st.target, clamp01(easing(st.progress)))
                };
                st.last_pass_nr = pass;
            }
            st
        }
    };
    ctx.data_mut(|d| d.insert_temp(id, next));
    if next.progress < 1.0 {
        ctx.request_repaint();
    }
    next.current
}

#[derive(Clone, Debug)]
struct RevealKeyState<K> {
    last_key: K,
    progress: f32,
    last_pass_nr: u64,
}

pub fn step_reveal_key<K: Clone + PartialEq + Send + Sync + 'static>(
    ctx: &egui::Context,
    id: egui::Id,
    key: K,
    duration_s: f32,
) -> f32 {
    let storage_id = id.with("papercraft_srv_reveal_key");
    let pass = ctx.cumulative_pass_nr();
    let dt = sanitize_dt(ctx.input(|i| i.stable_dt));
    let next = match ctx.data(|d| d.get_temp::<RevealKeyState<K>>(storage_id)) {
        None => RevealKeyState {
            last_key: key,
            progress: 1.0,
            last_pass_nr: pass,
        },
        Some(mut st) => {
            if st.last_key != key {
                st.last_key = key;
                st.progress = 0.0;
                st.last_pass_nr = pass;
            } else if st.progress < 1.0 && st.last_pass_nr != pass {
                st.progress = (st.progress + dt / duration_s.max(0.001)).min(1.0);
                st.last_pass_nr = pass;
            }
            st
        }
    };
    let animating = next.progress < 1.0;
    let p = next.progress;
    ctx.data_mut(|d| d.insert_temp(storage_id, next));
    if animating {
        ctx.request_repaint();
    }
    lerp_f32(0.86, 1.0, ease_out_cubic(p))
}

pub fn animated_collapse(
    ui: &mut egui::Ui,
    id: egui::Id,
    open: bool,
    fallback_h: f32,
    add_contents: impl FnOnce(&mut egui::Ui),
) {
    let reveal =
        ui.ctx()
            .animate_bool_with_time_and_easing(id, open, MICRO_DURATION_S, ease_out_cubic);
    if !open && reveal <= 0.001 {
        return;
    }
    let height_id = id.with("collapse_h");
    let cached_h = ui
        .ctx()
        .data(|d| d.get_temp::<f32>(height_id))
        .filter(|h| h.is_finite() && *h > 1.0);
    let content_scope_id = id.with("collapse_content");

    if open && reveal >= 0.999 {
        let resp = ui.scope_builder(egui::UiBuilder::new().scope_id(content_scope_id), |ui| {
            add_contents(ui);
        });
        let natural_h = resp.response.rect.height();
        if natural_h.is_finite() && natural_h > 1.0 {
            ui.ctx().data_mut(|d| d.insert_temp(height_id, natural_h));
        }
        return;
    }

    let avail_w = ui.available_width().max(1.0);
    let known_h = cached_h.unwrap_or_else(|| fallback_h.max(1.0));
    let target_h = (known_h * smoothstep(reveal)).max(0.0);
    if target_h <= 0.5 {
        return;
    }
    let (slot_rect, _) =
        ui.allocate_exact_size(egui::vec2(avail_w, target_h), egui::Sense::hover());
    let clip_rect = ui.clip_rect().intersect(slot_rect);
    let child_max = egui::Rect::from_min_size(
        slot_rect.min,
        egui::vec2(avail_w, (known_h.max(fallback_h) + 64.0).max(200.0)),
    );
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .scope_id(content_scope_id)
            .max_rect(child_max)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    child.set_clip_rect(clip_rect);
    child.set_width(avail_w);
    child.multiply_opacity(lerp_f32(0.08, 1.0, ease_out_cubic(reveal)));
    if !open {
        child.disable();
    }
    add_contents(&mut child);
    let measured_h = child.min_rect().height();
    if measured_h.is_finite() && measured_h > 1.0 {
        ui.ctx().data_mut(|d| d.insert_temp(height_id, measured_h));
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::{Tokens, apply_visuals, wcag_contrast};
    use egui::Color32;
    use papercraft_doc::UiTheme;

    #[test]
    fn light_and_dark_tokens_match_main_app_builtin_presets_and_contrast() {
        let light = Tokens::light();
        let dark = Tokens::dark();

        // Exact Light preset anchor colors matching PaperCraft's current daylight theme.
        assert!(!light.is_dark);
        assert!(light.has_custom_icon_color);
        assert_eq!(light.header_bg, Color32::from_rgb(0xF0, 0xF2, 0xF5));
        assert_eq!(light.panel_bg, Color32::from_rgb(0xFA, 0xFB, 0xFC));
        assert_eq!(light.primary_btn_bg, Color32::from_rgb(0x00, 0x7D, 0xC0));
        assert_eq!(light.canvas_bg, Color32::from_rgb(0xCC, 0xCC, 0xCC));
        assert!(wcag_contrast(light.text, light.panel_bg) >= 7.0);
        assert!(wcag_contrast(light.text_muted, light.panel_bg) >= 4.5);
        assert!(wcag_contrast(light.primary_btn_fg, light.primary_btn_bg) >= 4.45);
        assert!(wcag_contrast(light.brand_craft, light.header_bg) >= 4.5);
        assert!(wcag_contrast(light.icon_fg, light.panel_bg) >= 3.5);

        // Exact Dark preset anchor colors matching PaperCraft's current dark studio theme.
        assert!(dark.is_dark);
        assert_eq!(dark.header_bg, Color32::from_rgb(0x27, 0x2B, 0x32));
        assert_eq!(dark.panel_bg, Color32::from_rgb(0x20, 0x23, 0x29));
        assert_eq!(dark.canvas_bg, Color32::from_rgb(0x19, 0x1B, 0x20));
        assert_eq!(dark.accent, Color32::from_rgb(0x82, 0xCA, 0xF2));
        assert_eq!(dark.primary_btn_bg, Color32::from_rgb(0x82, 0xCA, 0xF2));
        assert_eq!(dark.brand_craft, Color32::from_rgb(0x82, 0xCA, 0xF2));
        assert!(wcag_contrast(dark.text, dark.panel_bg) >= 7.0);
        assert!(wcag_contrast(dark.text_muted, dark.panel_bg) >= 4.5);
        assert!(wcag_contrast(dark.primary_btn_fg, dark.primary_btn_bg) >= 7.0);
    }

    #[test]
    fn apply_visuals_installs_bundled_fonts_and_toggles_light_and_dark() {
        let ctx = egui::Context::default();
        apply_visuals(&ctx, UiTheme::Light);
        assert_eq!(ctx.theme(), egui::Theme::Light);
        assert!(!ctx.style_of(egui::Theme::Light).visuals.dark_mode);
        assert!(
            !ctx.style_of(egui::Theme::Light)
                .interaction
                .selectable_labels
        );

        apply_visuals(&ctx, UiTheme::Dark);
        assert_eq!(ctx.theme(), egui::Theme::Dark);
        assert!(ctx.style_of(egui::Theme::Dark).visuals.dark_mode);
    }
}

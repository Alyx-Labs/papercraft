//! UI design tokens and Light/Dark theme visual styling for PaperCraft.

use egui::Color32;
use papercraft_color::{
    Color, adjust_oklch_lightness_for_contrast, contrast_ratio, oklch_lightness,
    relative_luminance, with_oklch_lightness,
};
use papercraft_doc::{InfiniteThemeConfig, UiTheme, UserStudioConfig};

#[inline]
pub fn to_color32(c: Color) -> Color32 {
    let [r, g, b, a] = c.to_rgba8();
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

#[inline]
pub(crate) fn to_doc_color(c: Color32) -> Color {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    Color::from_rgba8(r, g, b, a)
}

#[inline]
pub(crate) fn wcag_contrast(a: Color32, b: Color32) -> f32 {
    contrast_ratio(to_doc_color(a), to_doc_color(b))
}

/// Adjusts `fg` along its perceptual OKLCH lightness so it achieves at least `min_ratio` WCAG
/// contrast against every color in `bgs` (or the highest achievable contrast).
pub(crate) fn ensure_contrast_against(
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

/// Color token set backing every PaperCraft shell, sidebar, dialog, and canvas backdrop.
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
    pub tab_strip_fg: Color32,
    pub tab_strip_fg_muted: Color32,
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
}

/// Applies W3C CSS `hue-rotate(hue_degrees) saturate(saturation_percent%)` to a UI color
/// while preserving alpha and leaving neutral grayscale values untouched.
pub(crate) fn apply_hue_saturation(
    color: Color32,
    hue_degrees: f32,
    saturation_percent: f32,
) -> Color32 {
    let clean_hue = InfiniteThemeConfig::sanitize_hue_degrees(hue_degrees);
    let clean_sat = InfiniteThemeConfig::sanitize_saturation_percent(saturation_percent);
    let hue_is_zero = (clean_hue - InfiniteThemeConfig::DEFAULT_HUE_DEGREES).abs() < 0.01
        || (clean_hue - InfiniteThemeConfig::MAX_HUE_DEGREES).abs() < 0.01;
    let sat_is_default = (clean_sat - InfiniteThemeConfig::DEFAULT_SATURATION_PERCENT).abs() < 0.01;
    if hue_is_zero && sat_is_default {
        return color;
    }

    let theta = clean_hue.to_radians();
    let cos = theta.cos();
    let sin = theta.sin();
    let sat = (clean_sat / 100.0).clamp(0.0, 2.5);

    let [r8, g8, b8, a8] = color.to_srgba_unmultiplied();
    let r = f32::from(r8) / 255.0;
    let g = f32::from(g8) / 255.0;
    let b = f32::from(b8) / 255.0;

    let hr = (0.213 + 0.787 * cos - 0.213 * sin) * r
        + (0.715 - 0.715 * cos - 0.715 * sin) * g
        + (0.072 - 0.072 * cos + 0.928 * sin) * b;
    let hg = (0.213 - 0.213 * cos + 0.143 * sin) * r
        + (0.715 + 0.285 * cos + 0.140 * sin) * g
        + (0.072 - 0.072 * cos - 0.283 * sin) * b;
    let hb = (0.213 - 0.213 * cos - 0.787 * sin) * r
        + (0.715 - 0.715 * cos + 0.715 * sin) * g
        + (0.072 + 0.928 * cos + 0.072 * sin) * b;

    let lum = 0.213 * hr + 0.715 * hg + 0.072 * hb;
    let out_r = ((lum + sat * (hr - lum)).clamp(0.0, 1.0) * 255.0).round() as u8;
    let out_g = ((lum + sat * (hg - lum)).clamp(0.0, 1.0) * 255.0).round() as u8;
    let out_b = ((lum + sat * (hb - lum)).clamp(0.0, 1.0) * 255.0).round() as u8;
    Color32::from_rgba_unmultiplied(out_r, out_g, out_b, a8)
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

impl Tokens {
    /// Returns the token set for the active [`UiTheme`].
    pub fn for_theme(theme: UiTheme) -> Self {
        match theme {
            UiTheme::Light => Self::light(),
            UiTheme::Dark => Self::dark(),
        }
    }

    /// Returns the token set for `theme` with the optional [`InfiniteThemeConfig`] UI tint applied.
    pub fn for_theme_with_infinite(theme: UiTheme, infinite: InfiniteThemeConfig) -> Self {
        if infinite.is_identity() {
            return Self::for_theme(theme);
        }
        Self::neutral_base(theme).with_infinite_unchecked(infinite)
    }

    /// Resolves any [`papercraft_doc::InfiniteThemePreset`] (built-in Light/Dark, Starter, or custom)
    /// through the exact same unified variable resolver.
    #[must_use]
    pub fn from_theme_preset(preset: &papercraft_doc::InfiniteThemePreset) -> Self {
        let clean = preset.sanitized();
        Self::neutral_base(clean.base_theme).with_infinite_unchecked(clean.to_infinite_config())
    }

    /// Returns the active UI token set derived from `prefs` (respecting Light/Dark + Infinite tint).
    pub fn for_prefs(prefs: &UserStudioConfig) -> Self {
        Self::for_theme_with_infinite(prefs.theme, prefs.infinite_theme)
    }

    /// Foreground color for chrome icons that normally highlight with `accent`
    /// (section headers, modal badges, selection checks) while honoring a manual
    /// Infinite `icon_color` override when set.
    #[inline]
    #[must_use]
    pub const fn accent_icon_fg(&self) -> Color32 {
        if self.has_custom_icon_color {
            self.icon_fg
        } else {
            self.accent
        }
    }

    /// Fixed signature PaperCraft blue for the Blueprint mode icon and out-of-bounds
    /// page indicators, kept consistently blue across Light, Dark, and Infinite themes.
    #[inline]
    #[must_use]
    pub const fn blueprint_blue(&self) -> Color32 {
        if self.is_dark {
            Color32::from_rgb(0x82, 0xCA, 0xF2)
        } else {
            Color32::from_rgb(0x29, 0x74, 0x97)
        }
    }

    /// Subtle recessed surface for preview wells and thumbnail trays inside chrome cards and modals.
    /// Derived exclusively from UI chrome tokens so manual `InfiniteThemeConfig::canvas_color`
    /// overrides never bleed into dialogs, popovers, or preview tiles.
    #[must_use]
    pub fn preview_well_bg(self) -> Color32 {
        if self.is_dark {
            crate::motion::lerp_color(self.panel_bg, self.field_bg, 0.35)
        } else {
            crate::motion::lerp_color(self.field_bg, self.toolbar_bg, 0.55)
        }
    }

    /// Recessed trough fill for horizontal sliders (path size, smoothing) inside toolbars/popovers.
    /// Derived exclusively from UI chrome tokens so manual `InfiniteThemeConfig::canvas_color`
    /// overrides never tint slider tracks.
    #[must_use]
    pub fn slider_track_bg(self) -> Color32 {
        if self.is_dark {
            self.field_bg
        } else {
            crate::motion::lerp_color(self.toolbar_bg, self.border, 0.45)
        }
    }

    /// Softest structural seam for internal dividers, separators, and sidebar edges.
    #[inline]
    #[must_use]
    pub fn hairline(&self) -> Color32 {
        let factor = if self.is_dark { 0.46 } else { 0.54 };
        self.border.gamma_multiply(factor)
    }

    /// Subtle translucent perimeter for cards, nested panels, popovers, trays, and modal shells.
    #[inline]
    #[must_use]
    pub fn surface_rim(&self) -> Color32 {
        let factor = if self.is_dark { 0.56 } else { 0.62 };
        self.border.gamma_multiply(factor)
    }

    /// Softened resting border for interactive inputs, combo boxes, and inactive controls.
    #[inline]
    #[must_use]
    pub fn control_border(&self) -> Color32 {
        let factor = if self.is_dark { 0.72 } else { 0.78 };
        self.border.gamma_multiply(factor)
    }

    /// Centered soft ambient shadow for floating canvas controls.
    #[inline]
    #[must_use]
    pub const fn floating_shadow(&self) -> egui::Shadow {
        egui::Shadow {
            offset: [0, 4],
            blur: 14,
            spread: 0,
            color: Color32::from_black_alpha(if self.is_dark { 88 } else { 22 }),
        }
    }

    /// Centered soft ambient shadow for menus and popovers.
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

    /// Centered wide ambient shadow for centered modal dialogs.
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

    /// Smooth feathered edge shadow for sliding overlay drawers, scaled by `reveal` in `0.0..=1.0`.
    #[inline]
    #[must_use]
    pub fn drawer_edge_shadow(&self, reveal: f32) -> egui::Shadow {
        let base = if self.is_dark { 104.0 } else { 40.0 };
        let alpha = (base * crate::motion::clamp01(reveal))
            .round()
            .clamp(0.0, 255.0) as u8;
        egui::Shadow {
            offset: [0, 0],
            blur: 18,
            spread: 0,
            color: Color32::from_black_alpha(alpha),
        }
    }

    /// Recessed neutral track fill for borderless segmented controls.
    #[inline]
    #[must_use]
    pub fn segmented_track_bg(&self) -> Color32 {
        if self.is_dark {
            crate::motion::lerp_color(self.canvas_bg, self.panel_bg, 0.42)
        } else {
            crate::motion::lerp_color(self.toolbar_bg, self.border, 0.32)
        }
    }

    /// Elevated active pill surface fill for borderless segmented controls.
    #[inline]
    #[must_use]
    pub fn segmented_pill_bg(&self) -> Color32 {
        if self.is_dark {
            crate::motion::lerp_color(self.field_bg, self.border, 0.36)
        } else {
            self.field_bg
        }
    }

    /// Tight ambient shadow lifting the active pill inside segmented controls.
    #[inline]
    #[must_use]
    pub fn segmented_pill_shadow(&self, alpha_scale: f32) -> egui::Shadow {
        let base = if self.is_dark { 72.0 } else { 26.0 };
        let alpha = (base * crate::motion::clamp01(alpha_scale))
            .round()
            .clamp(0.0, 255.0) as u8;
        egui::Shadow {
            offset: [0, 1],
            blur: 4,
            spread: 0,
            color: Color32::from_black_alpha(alpha),
        }
    }

    /// Elevated resting surface fill for tactile secondary and surface-backed buttons.
    #[inline]
    #[must_use]
    pub fn secondary_btn_bg(&self) -> Color32 {
        if self.is_dark {
            crate::motion::lerp_color(self.field_bg, self.border, 0.18)
        } else {
            crate::motion::lerp_color(self.field_bg, self.panel_bg, 0.35)
        }
    }

    /// Hover surface fill for tactile secondary and surface-backed buttons.
    #[inline]
    #[must_use]
    pub fn secondary_btn_hover_bg(&self) -> Color32 {
        if self.is_dark {
            crate::motion::lerp_color(self.field_bg, self.border, 0.44)
        } else {
            crate::motion::lerp_color(self.field_bg, self.toolbar_bg, 0.88)
        }
    }

    /// Quiet recessed fill for disabled secondary and surface-backed buttons.
    #[inline]
    #[must_use]
    pub fn secondary_btn_disabled_bg(&self) -> Color32 {
        if self.is_dark {
            crate::motion::lerp_color(self.panel_bg, self.toolbar_bg, 0.45)
        } else {
            crate::motion::lerp_color(self.panel_bg, self.toolbar_bg, 0.65)
        }
    }

    /// Quiet muted fill for disabled primary CTA buttons.
    #[inline]
    #[must_use]
    pub fn primary_btn_disabled_bg(&self) -> Color32 {
        if self.is_dark {
            crate::motion::lerp_color(self.toolbar_bg, self.border, 0.28)
        } else {
            crate::motion::lerp_color(self.toolbar_bg, self.border, 0.42)
        }
    }

    /// Subtle ambient contact shadow giving surface-backed buttons crisp tactile lift.
    #[inline]
    #[must_use]
    pub fn button_shadow(&self, alpha_scale: f32) -> egui::Shadow {
        let base = if self.is_dark { 54.0 } else { 20.0 };
        let alpha = (base * crate::motion::clamp01(alpha_scale))
            .round()
            .clamp(0.0, 255.0) as u8;
        egui::Shadow {
            offset: [0, 1],
            blur: 3,
            spread: 0,
            color: Color32::from_black_alpha(alpha),
        }
    }

    /// Soft elevation shadow lifting primary CTA buttons cleanly above cards and modals.
    #[inline]
    #[must_use]
    pub fn primary_button_shadow(&self, alpha_scale: f32) -> egui::Shadow {
        let base = if self.is_dark { 74.0 } else { 34.0 };
        let alpha = (base * crate::motion::clamp01(alpha_scale))
            .round()
            .clamp(0.0, 255.0) as u8;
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

    /// Soft, theme-harmonized scrollbar thumb color at rest (blends muted UI ink toward accent).
    #[inline]
    #[must_use]
    pub fn scrollbar_thumb_rest(&self) -> Color32 {
        let accent_mix = if self.is_dark { 0.42 } else { 0.45 };
        lerp_c32(self.text_muted, self.accent, accent_mix)
    }

    /// Gently heightened theme-harmonized scrollbar thumb color while scroll offset is moving.
    #[inline]
    #[must_use]
    pub fn scrollbar_thumb_scroll(&self) -> Color32 {
        let accent_mix = if self.is_dark { 0.58 } else { 0.62 };
        lerp_c32(self.text_muted, self.accent, accent_mix)
    }

    /// Clear theme-harmonized scrollbar thumb color on mouse or stylus hover.
    #[inline]
    #[must_use]
    pub fn scrollbar_thumb_hover(&self) -> Color32 {
        let accent_mix = if self.is_dark { 0.76 } else { 0.80 };
        lerp_c32(self.text_muted, self.accent, accent_mix)
    }

    /// Accent-anchored scrollbar thumb color while pressing or dragging.
    #[inline]
    #[must_use]
    pub fn scrollbar_thumb_active(&self) -> Color32 {
        let hover_mix = if self.is_dark { 0.12 } else { 0.16 };
        lerp_c32(self.accent, self.accent_hover, hover_mix)
    }

    /// Subtle theme-tinted rail color revealed gently behind scrollbars on hover or drag.
    #[inline]
    #[must_use]
    pub fn scrollbar_track(&self) -> Color32 {
        self.accent
    }

    /// Applies Infinite Theme customization to UI chrome tokens while optionally enforcing
    /// perceptual WCAG contrast and applying optional manual surface, toolbar, icon, button,
    /// and canvas backdrop overrides.
    #[must_use]
    pub fn with_infinite(self, infinite: InfiniteThemeConfig) -> Self {
        if infinite.is_identity() {
            return self;
        }
        self.with_infinite_unchecked(infinite)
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
            // Start from the canonical built-in theme so single-field overrides (e.g.
            // canvas_color only) never drift from Tokens::light() / Tokens::dark().
            let canonical = Self::for_theme(if self.is_dark {
                UiTheme::Dark
            } else {
                UiTheme::Light
            });
            let hue_is_zero = (clean.hue_degrees - InfiniteThemeConfig::DEFAULT_HUE_DEGREES).abs()
                < 0.5
                || (clean.hue_degrees - InfiniteThemeConfig::MAX_HUE_DEGREES).abs() < 0.5;
            let sat_is_default =
                (clean.saturation_percent - InfiniteThemeConfig::DEFAULT_SATURATION_PERCENT).abs()
                    < 0.5;
            if hue_is_zero && sat_is_default {
                canonical
            } else {
                let shift = |c: Color32| {
                    apply_hue_saturation(c, clean.hue_degrees, clean.saturation_percent)
                };
                let status_sat = clean.saturation_percent.min(100.0);
                let shift_status = |c: Color32| apply_hue_saturation(c, 0.0, status_sat);

                let text = shift(canonical.text);
                let text_muted = shift(canonical.text_muted);
                let accent = shift(canonical.accent);
                let accent_hover = shift(canonical.accent_hover);
                let on_accent = shift(canonical.on_accent);
                let mut base = Self {
                    is_dark: canonical.is_dark,
                    toolbar_bg: shift(canonical.toolbar_bg),
                    panel_bg: shift(canonical.panel_bg),
                    canvas_bg: shift(canonical.canvas_bg),
                    border: shift(canonical.border),
                    text,
                    text_muted,
                    icon_fg: text,
                    icon_fg_muted: text_muted,
                    has_custom_icon_color: false,
                    accent,
                    accent_hover,
                    accent_soft: shift(canonical.accent_soft),
                    on_accent,
                    primary_btn_bg: accent,
                    primary_btn_hover: accent_hover,
                    primary_btn_fg: on_accent,
                    field_bg: shift(canonical.field_bg),
                    tab_strip_bg: shift(canonical.tab_strip_bg),
                    tab_strip_fg: shift(canonical.tab_strip_fg),
                    tab_strip_fg_muted: shift(canonical.tab_strip_fg_muted),
                    header_bg: shift(canonical.header_bg),
                    header_border: shift(canonical.header_border),
                    header_fg: shift(canonical.header_fg),
                    header_fg_muted: shift(canonical.header_fg_muted),
                    header_track_bg: shift(canonical.header_track_bg),
                    header_control_hover: shift(canonical.header_control_hover),
                    header_active_bg: shift(canonical.header_active_bg),
                    header_active_fg: shift(canonical.header_active_fg),
                    brand_craft: shift(canonical.brand_craft),
                    danger_fg: shift_status(canonical.danger_fg),
                    danger_border: shift_status(canonical.danger_border),
                    danger_bg: shift_status(canonical.danger_bg),
                    success_fg: shift_status(canonical.success_fg),
                    success_border: shift_status(canonical.success_border),
                    success_bg: shift_status(canonical.success_bg),
                    warning_fg: shift_status(canonical.warning_fg),
                };
                if clean.auto_contrast {
                    base.enforce_infinite_contrast();
                }
                base
            }
        };
        if let Some(background_color) = clean.background_color {
            out.apply_manual_background_color(background_color, clean.auto_contrast);
        }
        if let Some(toolbar_color) = clean.toolbar_color {
            out.apply_manual_toolbar_color(toolbar_color, clean.auto_contrast);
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

    /// Unified toolbar + tab strip color resolver shared by both Light and Dark themes,
    /// whether driven by `custom_color` (UI Color) or overridden explicitly via `toolbar_color`.
    /// Always pairs `header_bg` and `tab_strip_bg` with a lighter/darker contrast step,
    /// unified foreground polarity, and WCAG-readable controls.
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
            // Near-black and midnight toolbars step clearly lighter so tabs stay distinct.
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

        let (tab_strip_fg, tab_strip_fg_muted) = if header_fg_is_light {
            let fg = maybe_contrast(Color32::WHITE, &[tab_strip_bg], 6.0, Some(true));
            let muted = maybe_contrast(
                lerp_c32(tab_strip_bg, Color32::WHITE, 0.88),
                &[tab_strip_bg],
                4.5,
                Some(true),
            );
            (fg, muted)
        } else {
            let dark_tab_seed = with_oklch_l(header_bg, 0.16);
            let dark_tab = if auto_contrast {
                ensure_contrast_against(dark_tab_seed, &[tab_strip_bg], 7.0, Some(false))
            } else {
                dark_tab_seed
            };
            let muted = if auto_contrast {
                ensure_contrast_against(
                    lerp_c32(dark_tab, tab_strip_bg, 0.24),
                    &[tab_strip_bg],
                    4.5,
                    Some(false),
                )
            } else {
                lerp_c32(dark_tab, tab_strip_bg, 0.24)
            };
            (dark_tab, muted)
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
        self.tab_strip_fg = tab_strip_fg;
        self.tab_strip_fg_muted = tab_strip_fg_muted;
    }

    fn apply_manual_toolbar_color(&mut self, toolbar_color: Color, auto_contrast: bool) {
        let raw = to_color32(InfiniteThemeConfig::sanitize_custom_color(toolbar_color));
        self.apply_chrome_bar_color(raw, auto_contrast);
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
        let tab_strip_fg = if auto_contrast {
            ensure_contrast_against(raw, &[self.tab_strip_bg], 4.5, None)
        } else {
            raw
        };
        let tab_strip_fg_muted = if auto_contrast {
            ensure_contrast_against(
                lerp_c32(tab_strip_fg, self.tab_strip_bg, 0.24),
                &[self.tab_strip_bg],
                4.5,
                None,
            )
        } else {
            lerp_c32(tab_strip_fg, self.tab_strip_bg, 0.24)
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
        self.tab_strip_fg = tab_strip_fg;
        self.tab_strip_fg_muted = tab_strip_fg_muted;
        self.brand_craft = brand_craft;
        self.icon_fg = icon_fg;
        self.icon_fg_muted = icon_fg_muted;
        self.has_custom_icon_color = true;
    }

    fn apply_manual_button_color(&mut self, button_color: Color, auto_contrast: bool) {
        let raw = to_color32(InfiniteThemeConfig::sanitize_custom_color(button_color));
        let body_bgs = [self.panel_bg, self.toolbar_bg, self.field_bg];
        let bg = if auto_contrast {
            // Preserve vivid picked button hues while lifting pure white-on-white or
            // black-on-black buttons off surrounding chrome surfaces.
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
            // Dark mode: deep charcoal surfaces infused with the picked hue + luminous accents,
            // while using the exact same toolbar + tab strip resolver as Light mode.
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
            // Preserve the existing unadjusted chrome identity flag when no icon override is set.
            out.has_custom_icon_color = false;
        }
        out
    }

    fn enforce_infinite_contrast(&mut self) {
        if !self.is_dark {
            self.apply_light_infinite_style();
            return;
        }
        let hdr_doc = to_doc_color(self.header_bg);
        let hdr_lum = relative_luminance(hdr_doc);
        let hdr_ok_l = oklch_lightness(hdr_doc);
        let hdr_fg_probe = adjust_oklch_lightness_for_contrast(
            to_doc_color(self.header_fg),
            &[hdr_doc],
            6.0,
            None,
        );
        let header_fg_is_light = relative_luminance(hdr_fg_probe) > hdr_lum;

        if header_fg_is_light {
            let track_lum = relative_luminance(to_doc_color(self.header_track_bg));
            if track_lum > hdr_lum + 0.03 || track_lum + 0.03 < hdr_lum {
                self.header_track_bg =
                    with_oklch_l(self.header_track_bg, (hdr_ok_l + 0.02).clamp(0.0, 0.44));
            }
            self.header_track_bg =
                ensure_contrast_against(self.header_track_bg, &[Color32::WHITE], 4.8, Some(false));

            let hover_ok_l = oklch_lightness(to_doc_color(self.header_control_hover));
            let hover_lum = relative_luminance(to_doc_color(self.header_control_hover));
            if hover_lum > hdr_lum + 0.06 || hover_ok_l < hdr_ok_l + 0.04 {
                self.header_control_hover = with_oklch_l(
                    self.header_control_hover,
                    (hdr_ok_l + 0.07).clamp(0.0, 0.48),
                );
            }
            self.header_control_hover = ensure_contrast_against(
                self.header_control_hover,
                &[Color32::WHITE],
                4.8,
                Some(false),
            );

            if wcag_contrast(self.header_border, self.header_bg) < 1.28
                || relative_luminance(to_doc_color(self.header_border)) < hdr_lum
            {
                self.header_border = ensure_contrast_against(
                    with_oklch_l(self.header_border, (hdr_ok_l + 0.11).clamp(0.0, 0.70)),
                    &[self.header_bg],
                    1.32,
                    Some(true),
                );
            }
        } else {
            if oklch_lightness(to_doc_color(self.header_track_bg)) < hdr_ok_l {
                self.header_track_bg =
                    with_oklch_l(self.header_track_bg, (hdr_ok_l + 0.05).min(0.96));
            }
            if oklch_lightness(to_doc_color(self.header_control_hover)) < hdr_ok_l + 0.04 {
                self.header_control_hover =
                    with_oklch_l(self.header_control_hover, (hdr_ok_l + 0.10).min(0.98));
            }
            self.header_border =
                ensure_contrast_against(self.header_border, &[self.header_bg], 1.32, Some(false));
        }

        let header_bgs = [
            self.header_bg,
            self.header_track_bg,
            self.header_control_hover,
        ];
        self.header_fg =
            ensure_contrast_against(self.header_fg, &header_bgs, 6.0, Some(header_fg_is_light));
        self.header_fg_muted = ensure_contrast_against(
            self.header_fg_muted,
            &header_bgs,
            4.5,
            Some(header_fg_is_light),
        );
        self.brand_craft = ensure_contrast_against(
            self.brand_craft,
            &[self.header_bg],
            4.5,
            Some(header_fg_is_light),
        );
        let min_active_ratio = if self.is_dark { 5.5 } else { 7.0 };
        self.header_active_fg = ensure_contrast_against(
            self.header_active_fg,
            &[self.header_active_bg],
            min_active_ratio,
            None,
        );

        let tab_probe = ensure_contrast_against(self.tab_strip_fg, &[self.tab_strip_bg], 7.0, None);
        let tab_fg_is_light = relative_luminance(to_doc_color(tab_probe))
            > relative_luminance(to_doc_color(self.tab_strip_bg));
        self.tab_strip_fg = tab_probe;
        self.tab_strip_fg_muted = ensure_contrast_against(
            self.tab_strip_fg_muted,
            &[self.tab_strip_bg],
            4.5,
            Some(tab_fg_is_light),
        );

        let body_bgs = [
            self.panel_bg,
            self.toolbar_bg,
            self.field_bg,
            self.accent_soft,
        ];
        let accent_bgs = [
            self.panel_bg,
            self.toolbar_bg,
            self.field_bg,
            self.accent_soft,
            self.header_active_bg,
        ];
        let body_fg_is_light = self.is_dark;
        self.text = ensure_contrast_against(self.text, &body_bgs, 7.0, Some(body_fg_is_light));
        self.text_muted =
            ensure_contrast_against(self.text_muted, &body_bgs, 4.5, Some(body_fg_is_light));
        self.icon_fg = self.text;
        self.icon_fg_muted = self.text_muted;
        self.accent =
            ensure_contrast_against(self.accent, &accent_bgs, 4.5, Some(body_fg_is_light));
        self.accent_hover =
            ensure_contrast_against(self.accent_hover, &body_bgs, 4.5, Some(body_fg_is_light));
        self.on_accent = ensure_contrast_against(self.on_accent, &[self.accent], 4.5, None);
        self.primary_btn_bg = self.accent;
        self.primary_btn_hover = self.accent_hover;
        self.primary_btn_fg = self.on_accent;
        self.border = ensure_contrast_against(
            self.border,
            &[self.panel_bg, self.field_bg],
            1.28,
            Some(body_fg_is_light),
        );
    }

    fn apply_light_infinite_style(&mut self) {
        // Light chrome uses neutral light surfaces with ocean-blue icons/wordmark; preserve
        // readable WCAG contrast on every chrome and body surface after hue/saturation shifts.
        let header_bgs = [
            self.header_bg,
            self.header_track_bg,
            self.header_control_hover,
        ];
        self.header_fg = ensure_contrast_against(self.header_fg, &header_bgs, 6.0, None);
        self.header_fg_muted =
            ensure_contrast_against(self.header_fg_muted, &header_bgs, 4.5, None);
        self.header_active_fg =
            ensure_contrast_against(self.header_active_fg, &[self.header_active_bg], 4.5, None);
        self.tab_strip_fg =
            ensure_contrast_against(self.tab_strip_fg, &[self.tab_strip_bg], 4.5, None);
        self.tab_strip_fg_muted =
            ensure_contrast_against(self.tab_strip_fg_muted, &[self.tab_strip_bg], 4.5, None);
        self.brand_craft = ensure_contrast_against(self.brand_craft, &[self.header_bg], 4.5, None);

        let body_bgs = [
            self.panel_bg,
            self.toolbar_bg,
            self.field_bg,
            self.accent_soft,
        ];
        let accent_bgs = [
            self.panel_bg,
            self.toolbar_bg,
            self.field_bg,
            self.accent_soft,
        ];
        self.text = ensure_contrast_against(self.text, &body_bgs, 7.0, Some(false));
        self.text_muted = ensure_contrast_against(self.text_muted, &body_bgs, 4.5, Some(false));
        self.icon_fg = self.text;
        self.icon_fg_muted = self.text_muted;
        self.accent = ensure_contrast_against(self.accent, &accent_bgs, 4.5, Some(false));
        self.accent_hover = ensure_contrast_against(self.accent_hover, &body_bgs, 4.5, Some(false));
        self.on_accent = if wcag_contrast(Color32::WHITE, self.accent) >= 4.5 {
            Color32::WHITE
        } else {
            ensure_contrast_against(
                Color32::from_rgb(0x24, 0x25, 0x28),
                &[self.accent],
                4.5,
                Some(false),
            )
        };
        self.primary_btn_bg = self.accent;
        self.primary_btn_hover = self.accent_hover;
        self.primary_btn_fg = self.on_accent;
        self.border = ensure_contrast_against(
            self.border,
            &[self.panel_bg, self.field_bg],
            1.28,
            Some(false),
        );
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
            tab_strip_fg: Color32::from_rgb(0x1B, 0x20, 0x28),
            tab_strip_fg_muted: Color32::from_rgb(0x5B, 0x62, 0x6E),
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
            tab_strip_fg: Color32::from_rgb(0xEF, 0xF2, 0xF7),
            tab_strip_fg_muted: Color32::from_rgb(0xA3, 0xAC, 0xB9),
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
        }
    }

    /// Calm bright daylight studio palette, resolved from [`papercraft_doc::builtin_light_theme_preset`].
    pub fn light() -> Self {
        Self::from_theme_preset(&papercraft_doc::builtin_light_theme_preset())
    }

    /// Low-glare slate-charcoal dark studio palette, resolved from [`papercraft_doc::builtin_dark_theme_preset`].
    pub fn dark() -> Self {
        Self::from_theme_preset(&papercraft_doc::builtin_dark_theme_preset())
    }
}

/// Applies PaperCraft's active studio palette (`Light` or `Dark`) to standard `egui` widgets.
pub fn apply_visuals(ctx: &egui::Context, theme: UiTheme) {
    apply_visuals_with_infinite(ctx, theme, InfiniteThemeConfig::default());
}

/// Applies PaperCraft's active studio palette and Infinite Theme modifier from `prefs` to `egui` widgets.
pub fn apply_prefs_visuals(ctx: &egui::Context, prefs: &UserStudioConfig) {
    apply_visuals_with_infinite(ctx, prefs.theme, prefs.infinite_theme);
}

/// Applies `theme` with an optional [`InfiniteThemeConfig`] modifier to standard `egui` widgets.
pub fn apply_visuals_with_infinite(
    ctx: &egui::Context,
    theme: UiTheme,
    infinite: InfiniteThemeConfig,
) {
    ensure_ui_fonts_installed(ctx);
    let t = Tokens::for_theme_with_infinite(theme, infinite);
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
        || active_style.visuals.selection.bg_fill != t.accent_soft
        || active_style.visuals.selection.stroke.color != t.accent
        || active_style.visuals.widgets.active.fg_stroke.color != t.on_accent
        || active_style.visuals.widgets.noninteractive.bg_stroke.color != hairline
        || active_style.visuals.widgets.inactive.bg_stroke.color != control_border
        || active_style.visuals.window_stroke.color != surface_rim
        || active_style.visuals.window_shadow != modal_shadow
        || active_style.visuals.popup_shadow != popover_shadow
        || active_style.interaction.selectable_labels
        || (active_style.animation_time - crate::motion::STANDARD_DURATION_S).abs() > 1e-4
        || (active_style.interaction.tooltip_delay - crate::motion::TOOLTIP_DELAY_S).abs() > 1e-4
        || (active_style.interaction.tooltip_grace_time - crate::motion::TOOLTIP_GRACE_S).abs()
            > 1e-4
        || (active_style.scroll_animation.points_per_second - 1100.0).abs() > 1e-2
        || crate::scrollbar::needs_global_scroll_style(&active_style.spacing.scroll);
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
        crate::motion::apply_motion_style(style);
        style.interaction.selectable_labels = false;
    });
}

/// Renders a `ComboBox` matching PaperCraft's standard 30px control height,
/// 9px corner radius, crisp border, and pointing-hand hover cursor.
pub(crate) fn studio_combo_box<R>(
    ui: &mut egui::Ui,
    id_salt: impl egui::AsIdSalt,
    selected_text: impl Into<egui::WidgetText>,
    width: f32,
    menu_contents: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<Option<R>> {
    let selected_text: egui::WidgetText = selected_text.into();
    ui.scope(|ui| {
        let spacing = ui.spacing_mut();
        spacing.interact_size.y = 30.0;
        spacing.button_padding = egui::vec2(11.0, 5.0);
        let out = egui::ComboBox::from_id_salt(id_salt)
            .selected_text(selected_text)
            .width(width)
            .show_ui(ui, menu_contents);
        let resp = out.response.on_hover_cursor(egui::CursorIcon::PointingHand);
        egui::InnerResponse::new(out.inner, resp)
    })
    .inner
}

fn studio_row_label_galley(
    ui: &egui::Ui,
    text: impl Into<egui::WidgetText>,
) -> std::sync::Arc<egui::Galley> {
    let text: egui::WidgetText = text.into();
    text.into_galley(
        ui,
        Some(egui::TextWrapMode::Extend),
        f32::INFINITY,
        egui::TextStyle::Body,
    )
}

/// Measures the horizontal width of a [`studio_row_label`].
pub(crate) fn studio_row_label_width(ui: &egui::Ui, text: impl Into<egui::WidgetText>) -> f32 {
    studio_row_label_galley(ui, text).size().x
}

/// Renders a single-line label vertically centered inside `row_height` so it aligns
/// with adjacent fixed-height controls (`studio_combo_box`, `DragValue`, buttons).
pub(crate) fn studio_row_label(
    ui: &mut egui::Ui,
    text: impl Into<egui::WidgetText>,
    row_height: f32,
) -> egui::Response {
    let galley = studio_row_label_galley(ui, text);
    let desired_size = egui::vec2(galley.size().x, row_height.max(galley.size().y));
    let (rect, response) = ui.allocate_exact_size(desired_size, egui::Sense::hover());
    if ui.is_rect_visible(rect) {
        let pos = egui::pos2(rect.min.x, rect.center().y - galley.size().y * 0.5);
        ui.painter().galley(pos, galley, ui.visuals().text_color());
    }
    response
}

/// Runs `add_contents` inside a wrapping horizontal row with vertical center
/// alignment and a minimum row height so leading labels never start shifted high.
pub(crate) fn studio_wrapped_row<R>(
    ui: &mut egui::Ui,
    spacing: egui::Vec2,
    row_height: f32,
    add_contents: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<R> {
    let initial_size = egui::vec2(
        ui.available_size_before_wrap().x,
        ui.spacing().interact_size.y.max(row_height),
    );
    ui.allocate_ui_with_layout(
        initial_size,
        egui::Layout::left_to_right(egui::Align::Center).with_main_wrap(true),
        |ui| {
            ui.spacing_mut().item_spacing = spacing;
            add_contents(ui)
        },
    )
}

/// Subtle translucent hairline divider used between flat header/toolbar tool groups and tabs.
#[inline]
pub(crate) fn header_hairline(t: &Tokens) -> Color32 {
    if t.is_dark {
        t.header_fg.gamma_multiply(0.16)
    } else {
        t.header_fg.gamma_multiply(0.24)
    }
}

/// Whisper-subtle outer seam separating the flat header/toolbar from the workspace surface.
#[inline]
pub(crate) fn header_outer_edge(t: &Tokens) -> Color32 {
    if t.is_dark {
        t.header_border.gamma_multiply(0.55)
    } else {
        Color32::from_black_alpha(28)
    }
}

/// Brand color used for the `"Craft"` accent in the `"Paper Craft"` header wordmark.
pub(crate) fn brand_craft_color(t: &Tokens) -> Color32 {
    t.brand_craft
}

/// Builds the single-line `"Paper Craft"` header wordmark in the display font (`Bricolage Grotesque`).
pub(crate) fn brand_wordmark_job(font_size: f32, t: &Tokens) -> egui::text::LayoutJob {
    let family = egui::FontFamily::Name(crate::BRAND_DISPLAY_FAMILY.into());
    let base = egui::TextFormat {
        font_id: egui::FontId::new(font_size, family),
        color: t.header_fg,
        extra_letter_spacing: -0.25,
        ..Default::default()
    };
    let mut craft = base.clone();
    craft.color = brand_craft_color(t);

    let mut job = egui::text::LayoutJob::default();
    job.append("Paper ", 0.0, base);
    job.append("Craft", 0.0, craft);
    job
}

/// Builds the single-line `"Paper Craft"` wordmark sized and contrast-adjusted for interior
/// surfaces such as modal rails (`t.panel_bg`), independent of header foreground colors.
pub(crate) fn brand_wordmark_on_surface_job(
    font_size: f32,
    surface_bg: Color32,
    t: &Tokens,
) -> egui::text::LayoutJob {
    let family = egui::FontFamily::Name(crate::BRAND_DISPLAY_FAMILY.into());
    let base = egui::TextFormat {
        font_id: egui::FontId::new(font_size, family),
        color: t.text,
        extra_letter_spacing: -0.25,
        ..Default::default()
    };
    let mut craft = base.clone();
    craft.color = ensure_contrast_against(t.accent, &[surface_bg], 4.5, None);

    let mut job = egui::text::LayoutJob::default();
    job.append("Paper ", 0.0, base);
    job.append("Craft", 0.0, craft);
    job
}

/// Registered medium (500) sans-serif UI font family for interactive controls and emphasis.
pub(crate) const UI_MEDIUM_FONT_FAMILY: &str = "RichSansMedium";

/// Registered bold (700) sans-serif UI font family paired with `FontFamily::Proportional`.
pub(crate) const UI_BOLD_FONT_FAMILY: &str = "RichSansBold";

const UI_FONTS_READY_KEY: &str = "papercraft_ui_fonts_ready";

/// Marks `ctx` as having the bundled UI regular/medium/bold sans-serif fonts installed.
pub(crate) fn mark_ui_fonts_ready(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::unique(UI_FONTS_READY_KEY), true));
}

/// Ensures bundled UI regular, medium, and bold sans-serif fonts are registered in `ctx` so
/// headings, buttons, segmented switches, and tests never silently fall back to monospace.
pub(crate) fn ensure_ui_fonts_installed(ctx: &egui::Context) {
    let ready_id = egui::Id::unique(UI_FONTS_READY_KEY);
    if ctx.data(|d| d.get_temp::<bool>(ready_id)).unwrap_or(false) {
        return;
    }
    let medium_family = egui::FontFamily::Name(UI_MEDIUM_FONT_FAMILY.into());
    let bold_family = egui::FontFamily::Name(UI_BOLD_FONT_FAMILY.into());
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        "roboto_regular".to_owned(),
        std::sync::Arc::new(egui::FontData::from_static(
            papercraft_engine::ROBOTO_REGULAR_TTF,
        )),
    );
    fonts.font_data.insert(
        "roboto_medium".to_owned(),
        std::sync::Arc::new(egui::FontData::from_static(
            papercraft_engine::ROBOTO_MEDIUM_TTF,
        )),
    );
    fonts.font_data.insert(
        "roboto_bold".to_owned(),
        std::sync::Arc::new(egui::FontData::from_static(
            papercraft_engine::ROBOTO_BOLD_TTF,
        )),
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
    ui_bold.extend(base_prop_fallback);
    fonts.families.insert(bold_family, ui_bold);
    ctx.set_fonts(fonts);
    mark_ui_fonts_ready(ctx);
}

/// Regular (400) UI body/control font descriptor.
#[inline]
#[must_use]
pub(crate) fn ui_regular_font(size: f32) -> egui::FontId {
    egui::FontId::proportional(size)
}

/// Medium (500) UI control/emphasis font descriptor using the bundled Roboto Medium face.
#[inline]
#[must_use]
pub(crate) fn ui_medium_font(size: f32) -> egui::FontId {
    egui::FontId::new(size, egui::FontFamily::Name(UI_MEDIUM_FONT_FAMILY.into()))
}

/// Standard interactive button label font descriptor (Roboto Medium 500).
#[inline]
#[must_use]
pub(crate) fn ui_button_font(size: f32) -> egui::FontId {
    ui_medium_font(size)
}

/// Standard interactive button text format with Roboto Medium (500) and gentle +0.1 tracking.
#[inline]
#[must_use]
pub(crate) fn ui_button_text_format(size: f32, color: Color32) -> egui::TextFormat {
    egui::TextFormat {
        font_id: ui_button_font(size),
        color,
        extra_letter_spacing: 0.1,
        ..Default::default()
    }
}

/// Lays out a single-line interactive button label using [`ui_button_text_format`].
#[must_use]
pub(crate) fn layout_button_label(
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

/// Bold (700) UI heading/title font descriptor using the bundled bold sans face.
#[inline]
#[must_use]
pub(crate) fn ui_bold_font(size: f32) -> egui::FontId {
    egui::FontId::new(size, egui::FontFamily::Name(UI_BOLD_FONT_FAMILY.into()))
}

/// Styled bold heading text that preserves weight independently of its color.
#[inline]
#[must_use]
pub(crate) fn ui_heading(text: impl Into<String>, size: f32, color: Color32) -> egui::RichText {
    egui::RichText::new(text)
        .font(ui_bold_font(size))
        .color(color)
}

/// Emphasized UI label/readout text using bundled Roboto Medium (500) so pills, badges,
/// active segments, buttons, and table values stand out cleanly without heavy 700 bold.
#[inline]
#[must_use]
pub(crate) fn ui_label_strong(
    text: impl Into<String>,
    size: f32,
    color: Color32,
) -> egui::RichText {
    egui::RichText::new(text)
        .font(ui_medium_font(size))
        .color(color)
}

/// Styled regular UI label text using the unified proportional font family.
#[inline]
#[must_use]
pub(crate) fn ui_label(text: impl Into<String>, size: f32, color: Color32) -> egui::RichText {
    egui::RichText::new(text)
        .font(ui_regular_font(size))
        .color(color)
}

/// Standard muted subtitle text for card, drawer, and modal headers.
#[inline]
#[must_use]
pub(crate) fn ui_subtitle(text: impl Into<String>, color: Color32) -> egui::RichText {
    ui_label(text, 12.5, color)
}

/// Standard muted caption text for secondary UI descriptions.
#[inline]
#[must_use]
pub(crate) fn ui_caption(text: impl Into<String>, color: Color32) -> egui::RichText {
    ui_label(text, 12.0, color)
}

/// Builds the single-line release-stage label (e.g. `"DEV PREVIEW"`, `"DEV"`, `"ALPHA"`, `"BETA"`)
/// shown next to the `"Paper Craft"` wordmark in a neutral header color that maintains contrast
/// across Light, Dark, and Infinite themes.
pub(crate) fn brand_stage_job(label: &str, t: &Tokens) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    job.append(
        label,
        0.0,
        egui::TextFormat {
            font_id: ui_regular_font(11.0),
            color: t.header_fg_muted,
            extra_letter_spacing: 0.7,
            ..Default::default()
        },
    );
    job
}

/// Applies the Light studio palette cleanly (used by theme-neutral unit tests).
#[cfg(test)]
pub fn apply_light_visuals(ctx: &egui::Context) {
    apply_visuals(ctx, UiTheme::Light);
}

#[cfg(test)]
mod tests {
    use super::{Tokens, apply_visuals};
    use crate::{AppScreen, PaperCraftApp, SettingsTab, modal, motion, open_notebook_in_editor};
    use egui::{Color32, Pos2, RawInput, Rect, Shape, Vec2};
    use papercraft_doc::UiTheme;

    fn channel_sum(c: Color32) -> u16 {
        u16::from(c.r()) + u16::from(c.g()) + u16::from(c.b())
    }

    fn collect_text_shapes(shapes: &[egui::epaint::ClippedShape]) -> String {
        let mut out = String::new();
        fn visit(shape: &Shape, buf: &mut String) {
            match shape {
                Shape::Text(text) => {
                    buf.push_str(text.galley.text());
                    buf.push('\n');
                }
                Shape::Vec(items) => {
                    for s in items {
                        visit(s, buf);
                    }
                }
                _ => {}
            }
        }
        for clipped in shapes {
            visit(&clipped.shape, &mut out);
        }
        out
    }

    fn run_app_frame(ctx: &egui::Context, app: &mut PaperCraftApp) -> String {
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1440.0, 900.0))),
            ..Default::default()
        };
        let out = ctx.run_ui(raw, |ui| app.show_ui(ui));
        let texts = collect_text_shapes(&out.shapes);
        assert!(!out.shapes.is_empty(), "rendered frame must emit shapes");
        out.drop_without_applying_deltas();
        texts
    }

    #[test]
    fn tokens_for_theme_distinguish_light_and_dark_palettes() {
        let light = Tokens::for_theme(UiTheme::Light);
        let dark = Tokens::for_theme(UiTheme::Dark);

        assert!(!light.is_dark);
        assert!(dark.is_dark);
        assert_ne!(light.canvas_bg, dark.canvas_bg);
        assert_ne!(light.panel_bg, dark.panel_bg);
        assert_ne!(light.toolbar_bg, dark.toolbar_bg);
        assert_ne!(light.text, dark.text);
        assert_ne!(light.danger_fg, dark.danger_fg);
        assert_ne!(light.success_fg, dark.success_fg);
        assert_ne!(light.warning_fg, dark.warning_fg);

        assert!(channel_sum(light.panel_bg) > channel_sum(light.text));
        assert!(channel_sum(light.canvas_bg) > channel_sum(light.text));
        assert!(channel_sum(dark.panel_bg) < channel_sum(dark.text));
        assert!(channel_sum(dark.canvas_bg) < channel_sum(dark.text));
    }

    fn relative_luminance(c: Color32) -> f32 {
        fn channel(v: u8) -> f32 {
            let s = f32::from(v) / 255.0;
            if s <= 0.03928 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            }
        }
        0.2126 * channel(c.r()) + 0.7152 * channel(c.g()) + 0.0722 * channel(c.b())
    }

    fn contrast_ratio(a: Color32, b: Color32) -> f32 {
        let la = relative_luminance(a);
        let lb = relative_luminance(b);
        let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
        (hi + 0.05) / (lo + 0.05)
    }

    fn assert_light_cyan_contrast(light: &Tokens) {
        let preset = Tokens::from_theme_preset(&papercraft_doc::builtin_light_theme_preset());
        assert!(light.has_custom_icon_color);
        let pairs: Vec<(&str, Color32, Color32)> = vec![
            ("toolbar_bg", light.toolbar_bg, preset.toolbar_bg),
            ("panel_bg", light.panel_bg, preset.panel_bg),
            (
                "canvas_bg",
                light.canvas_bg,
                Color32::from_rgb(0xCC, 0xCC, 0xCC),
            ),
            ("border", light.border, preset.border),
            ("text", light.text, preset.text),
            ("text_muted", light.text_muted, preset.text_muted),
            ("icon_fg", light.icon_fg, preset.icon_fg),
            ("icon_fg_muted", light.icon_fg_muted, preset.icon_fg_muted),
            ("accent", light.accent, preset.accent),
            ("accent_hover", light.accent_hover, preset.accent_hover),
            ("accent_soft", light.accent_soft, preset.accent_soft),
            ("on_accent", light.on_accent, preset.on_accent),
            (
                "primary_btn_bg",
                light.primary_btn_bg,
                Color32::from_rgb(0x00, 0x7D, 0xC0),
            ),
            (
                "primary_btn_hover",
                light.primary_btn_hover,
                preset.primary_btn_hover,
            ),
            (
                "primary_btn_fg",
                light.primary_btn_fg,
                preset.primary_btn_fg,
            ),
            ("field_bg", light.field_bg, preset.field_bg),
            ("tab_strip_bg", light.tab_strip_bg, preset.tab_strip_bg),
            ("tab_strip_fg", light.tab_strip_fg, preset.tab_strip_fg),
            (
                "tab_strip_fg_muted",
                light.tab_strip_fg_muted,
                preset.tab_strip_fg_muted,
            ),
            ("header_bg", light.header_bg, preset.header_bg),
            ("header_border", light.header_border, preset.header_border),
            ("header_fg", light.header_fg, preset.header_fg),
            (
                "header_fg_muted",
                light.header_fg_muted,
                preset.header_fg_muted,
            ),
            (
                "header_track_bg",
                light.header_track_bg,
                preset.header_track_bg,
            ),
            (
                "header_control_hover",
                light.header_control_hover,
                preset.header_control_hover,
            ),
            (
                "header_active_bg",
                light.header_active_bg,
                preset.header_active_bg,
            ),
            (
                "header_active_fg",
                light.header_active_fg,
                preset.header_active_fg,
            ),
            ("brand_craft", light.brand_craft, preset.brand_craft),
        ];
        let diffs: Vec<_> = pairs.into_iter().filter(|&(_, a, b)| a != b).collect();
        assert!(
            diffs.is_empty(),
            "Tokens::light() diverged from Light Infinite preset: {diffs:?}"
        );

        // Neutral light chrome hierarchy: brighter header bar -> slightly recessed tab strip.
        assert!(relative_luminance(light.header_bg) > relative_luminance(light.tab_strip_bg));
        assert!(contrast_ratio(light.tab_strip_fg, light.tab_strip_bg) >= 4.5);
        assert!(contrast_ratio(light.tab_strip_fg_muted, light.tab_strip_bg) >= 4.5);
        assert!(contrast_ratio(light.header_fg, light.header_bg) >= 5.5);
        assert!(contrast_ratio(light.header_fg_muted, light.header_bg) >= 5.5);
        assert!(contrast_ratio(light.header_fg, light.header_track_bg) >= 4.5);
        assert!(contrast_ratio(light.header_fg_muted, light.header_track_bg) >= 4.5);
        assert!(contrast_ratio(light.header_fg, light.header_control_hover) >= 4.5);
        assert!(contrast_ratio(light.header_active_fg, light.header_active_bg) >= 4.5);
        assert!(contrast_ratio(super::brand_craft_color(light), light.header_bg) >= 4.5);

        // Light body cyan scale, icons, and primary button readability.
        assert!(contrast_ratio(light.accent, light.field_bg) >= 4.5);
        assert!(contrast_ratio(light.accent, light.toolbar_bg) >= 4.5);
        assert!(contrast_ratio(light.accent, light.accent_soft) >= 4.5);
        assert!(contrast_ratio(light.on_accent, light.accent) >= 4.5);
        assert!(contrast_ratio(light.icon_fg, light.panel_bg) >= 3.5);
        assert!(contrast_ratio(light.primary_btn_fg, light.primary_btn_bg) >= 4.45);
        assert!(contrast_ratio(light.text, light.panel_bg) >= 7.0);
    }

    fn assert_dark_cyan_contrast(dark: &Tokens) {
        let brand_cyan = Color32::from_rgb(0x82, 0xCA, 0xF2);
        assert_eq!(super::brand_craft_color(dark), brand_cyan);
        assert_eq!(dark.accent, brand_cyan);

        // Dark charcoal surfaces and brand cyan accents.
        assert!(contrast_ratio(dark.text, dark.panel_bg) >= 7.0);
        assert!(contrast_ratio(dark.text_muted, dark.panel_bg) >= 4.5);
        assert!(contrast_ratio(dark.accent, dark.toolbar_bg) >= 7.0);
        assert!(contrast_ratio(dark.on_accent, dark.accent) >= 7.0);
        assert!(contrast_ratio(dark.header_active_fg, dark.header_active_bg) >= 4.5);
    }

    #[test]
    fn cyan_scale_and_header_hierarchy_meet_contrast_targets() {
        let light = Tokens::for_theme(UiTheme::Light);
        let dark = Tokens::for_theme(UiTheme::Dark);
        assert_light_cyan_contrast(&light);
        assert_dark_cyan_contrast(&dark);
    }

    #[test]
    fn theme_switching_updates_egui_visuals_and_renders_home_editor_and_modal() {
        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();
        assert_eq!(app.session.prefs.theme, UiTheme::Light);

        // Light Home frame (initial default).
        let home_light_init = run_app_frame(&ctx, &mut app);
        assert_eq!(ctx.theme(), egui::Theme::Light);
        assert!(!ctx.style_of(ctx.theme()).visuals.dark_mode);
        assert!(home_light_init.contains("New Notebook"));

        // Switch to Dark via engine command and verify Home updates.
        assert!(
            app.session
                .execute("theme.set", &serde_json::json!({ "theme": "Dark" }))
                .is_ok()
        );
        assert_eq!(app.session.prefs.theme, UiTheme::Dark);
        let home_dark = run_app_frame(&ctx, &mut app);
        assert_eq!(ctx.theme(), egui::Theme::Dark);
        assert!(ctx.style_of(ctx.theme()).visuals.dark_mode);
        assert!(home_dark.contains("New Notebook"));

        // Enter Editor on Appearance tab in Dark mode.
        assert!(
            app.session
                .execute("theme.set", &serde_json::json!({ "theme": "Dark" }))
                .is_ok()
        );
        open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = motion::ScreenTransition::new(AppScreen::Editor);
        app.view.inspector_open = true;
        app.view.settings_tab = SettingsTab::Appearance;
        let _ = run_app_frame(&ctx, &mut app);
        let editor_dark = run_app_frame(&ctx, &mut app);
        assert!(editor_dark.contains("Appearance"));
        assert!(editor_dark.contains("Dark"));
        assert!(editor_dark.contains("Light"));

        // Open Export modal in Dark mode, then toggle back to Light and re-render cleanly.
        modal::open(&mut app, modal::ActiveModal::Export);
        let _ = run_app_frame(&ctx, &mut app);
        let modal_dark = run_app_frame(&ctx, &mut app);
        assert!(modal_dark.contains("Export Notebook"));

        apply_visuals(&ctx, UiTheme::Light);
        assert_eq!(ctx.theme(), egui::Theme::Light);
        assert!(
            app.session
                .execute("theme.set", &serde_json::json!({ "theme": "Light" }))
                .is_ok()
        );
        let modal_light = run_app_frame(&ctx, &mut app);
        assert_eq!(ctx.theme(), egui::Theme::Light);
        assert!(!ctx.style_of(ctx.theme()).visuals.dark_mode);
        assert!(modal_light.contains("Export Notebook"));
    }

    #[test]
    fn apply_visuals_disables_ui_label_text_selection_in_light_and_dark() {
        let ctx = egui::Context::default();
        assert!(
            ctx.style_of(egui::Theme::Light)
                .interaction
                .selectable_labels
        );
        assert!(
            ctx.style_of(egui::Theme::Dark)
                .interaction
                .selectable_labels
        );

        apply_visuals(&ctx, UiTheme::Light);
        assert!(
            !ctx.style_of(egui::Theme::Light)
                .interaction
                .selectable_labels
        );
        assert!(
            !ctx.style_of(egui::Theme::Dark)
                .interaction
                .selectable_labels
        );

        apply_visuals(&ctx, UiTheme::Dark);
        assert!(
            !ctx.style_of(egui::Theme::Light)
                .interaction
                .selectable_labels
        );
        assert!(
            !ctx.style_of(egui::Theme::Dark)
                .interaction
                .selectable_labels
        );
    }

    #[test]
    fn infinite_theme_identity_and_shifts_apply_to_light_and_dark_preserving_contrast() {
        use papercraft_doc::InfiniteThemeConfig;

        for theme in [UiTheme::Light, UiTheme::Dark] {
            let base = Tokens::for_theme(theme);
            let disabled = Tokens::for_theme_with_infinite(
                theme,
                InfiniteThemeConfig {
                    enabled: false,
                    hue_degrees: 140.0,
                    saturation_percent: 200.0,
                    ..InfiniteThemeConfig::default()
                },
            );
            assert_eq!(disabled.panel_bg, base.panel_bg);
            assert_eq!(disabled.accent, base.accent);
            assert_eq!(disabled.header_bg, base.header_bg);

            let identity = Tokens::for_theme_with_infinite(
                theme,
                InfiniteThemeConfig {
                    enabled: true,
                    hue_degrees: 0.0,
                    saturation_percent: 100.0,
                    ..InfiniteThemeConfig::default()
                },
            );
            assert_eq!(identity.accent, base.accent);
            assert_eq!(identity.brand_craft, base.brand_craft);

            let shifted = Tokens::for_theme_with_infinite(
                theme,
                InfiniteThemeConfig {
                    enabled: true,
                    hue_degrees: 150.0,
                    saturation_percent: 180.0,
                    ..InfiniteThemeConfig::default()
                },
            );
            assert_eq!(shifted.is_dark, base.is_dark);
            assert_ne!(shifted.accent, base.accent);
            assert_ne!(shifted.brand_craft, base.brand_craft);
            // Semantic danger/success hues stay intact when only hue rotates.
            assert_eq!(shifted.danger_fg, base.danger_fg);
            assert_eq!(shifted.success_fg, base.success_fg);
            assert!(
                contrast_ratio(shifted.text, shifted.panel_bg) >= 7.0,
                "expected high text contrast in {theme:?} shifted theme"
            );
            assert!(
                contrast_ratio(shifted.on_accent, shifted.accent) >= 4.0,
                "expected clear accent button contrast in {theme:?} shifted theme"
            );

            // 0% saturation produces clean monochrome neutral RGB across UI tokens.
            let mono = Tokens::for_theme_with_infinite(
                theme,
                InfiniteThemeConfig {
                    enabled: true,
                    hue_degrees: 90.0,
                    saturation_percent: 0.0,
                    ..InfiniteThemeConfig::default()
                },
            );
            assert_eq!(mono.accent.r(), mono.accent.g());
            assert_eq!(mono.accent.g(), mono.accent.b());
            assert_eq!(mono.panel_bg.r(), mono.panel_bg.g());
            assert_eq!(mono.danger_fg.r(), mono.danger_fg.g());
        }
    }

    #[test]
    fn apply_prefs_visuals_updates_egui_visuals_when_infinite_theme_changes() {
        use papercraft_doc::{InfiniteThemeConfig, UserStudioConfig};

        let ctx = egui::Context::default();
        let mut prefs = UserStudioConfig {
            theme: UiTheme::Dark,
            ..UserStudioConfig::default()
        };
        super::apply_prefs_visuals(&ctx, &prefs);
        let base_accent = ctx
            .style_of(egui::Theme::Dark)
            .visuals
            .selection
            .stroke
            .color;
        assert_eq!(base_accent, Tokens::dark().accent);

        prefs.infinite_theme = InfiniteThemeConfig {
            enabled: true,
            hue_degrees: 135.0,
            saturation_percent: 175.0,
            ..InfiniteThemeConfig::default()
        };
        super::apply_prefs_visuals(&ctx, &prefs);
        let expected = Tokens::for_prefs(&prefs);
        let style = ctx.style_of(egui::Theme::Dark);
        assert_eq!(style.visuals.selection.stroke.color, expected.accent);
        assert_eq!(style.visuals.selection.bg_fill, expected.accent_soft);
        assert_eq!(style.visuals.panel_fill, expected.panel_bg);
        assert_ne!(style.visuals.selection.stroke.color, base_accent);
    }

    #[test]
    fn infinite_theme_preserves_body_and_dark_chrome_contrast_across_all_hues_and_saturations() {
        use papercraft_doc::InfiniteThemeConfig;

        for theme in [UiTheme::Light, UiTheme::Dark] {
            for hue_step in 0..=24 {
                let hue = hue_step as f32 * 15.0;
                for sat in [0.0_f32, 50.0, 100.0, 150.0, 200.0, 250.0] {
                    let cfg = InfiniteThemeConfig {
                        enabled: true,
                        hue_degrees: hue,
                        saturation_percent: sat,
                        ..InfiniteThemeConfig::default()
                    };
                    if cfg.is_identity() {
                        continue;
                    }
                    let t = Tokens::for_theme_with_infinite(theme, cfg);
                    if theme == UiTheme::Dark {
                        for bg in [t.header_bg, t.header_track_bg, t.header_control_hover] {
                            let cr_fg = contrast_ratio(t.header_fg, bg);
                            let cr_muted = contrast_ratio(t.header_fg_muted, bg);
                            assert!(
                                cr_fg >= 4.5,
                                "{theme:?} hue={hue} sat={sat}: header_fg contrast {cr_fg:.2} too low"
                            );
                            assert!(
                                cr_muted >= 4.45,
                                "{theme:?} hue={hue} sat={sat}: header_fg_muted contrast {cr_muted:.2} too low"
                            );
                        }
                        let cr_craft = contrast_ratio(t.brand_craft, t.header_bg);
                        assert!(
                            cr_craft >= 4.45,
                            "{theme:?} hue={hue} sat={sat}: brand_craft contrast {cr_craft:.2} too low"
                        );
                        assert!(
                            contrast_ratio(t.header_active_fg, t.header_active_bg) >= 5.5,
                            "{theme:?} hue={hue} sat={sat}: header_active_fg contrast too low"
                        );
                        assert!(
                            contrast_ratio(t.tab_strip_fg, t.tab_strip_bg) >= 4.5,
                            "{theme:?} hue={hue} sat={sat}: tab_strip_fg contrast too low"
                        );
                        assert!(
                            contrast_ratio(t.tab_strip_fg_muted, t.tab_strip_bg) >= 4.45,
                            "{theme:?} hue={hue} sat={sat}: tab_strip_fg_muted contrast too low"
                        );
                    }
                    for bg in [t.panel_bg, t.toolbar_bg, t.field_bg, t.accent_soft] {
                        assert!(
                            contrast_ratio(t.text, bg) >= 7.0,
                            "{theme:?} hue={hue} sat={sat}: text contrast too low"
                        );
                        assert!(
                            contrast_ratio(t.text_muted, bg) >= 4.45,
                            "{theme:?} hue={hue} sat={sat}: text_muted contrast too low"
                        );
                        assert!(
                            contrast_ratio(t.accent, bg) >= 4.45,
                            "{theme:?} hue={hue} sat={sat}: accent contrast too low"
                        );
                    }
                    if theme == UiTheme::Dark {
                        assert!(
                            contrast_ratio(t.accent, t.header_active_bg) >= 4.45,
                            "{theme:?} hue={hue} sat={sat}: accent vs header_active_bg contrast too low"
                        );
                    }
                    assert!(
                        contrast_ratio(t.on_accent, t.accent) >= 4.45,
                        "{theme:?} hue={hue} sat={sat}: on_accent vs accent contrast too low"
                    );
                }
            }
        }
    }

    #[test]
    fn light_chrome_foregrounds_preserve_contrast_across_infinite_tints() {
        use papercraft_doc::InfiniteThemeConfig;

        for hue_step in 0..=24 {
            let hue = hue_step as f32 * 15.0;
            for sat in [0.0_f32, 50.0, 100.0, 150.0, 200.0, 250.0] {
                let cfg = InfiniteThemeConfig {
                    enabled: true,
                    hue_degrees: hue,
                    saturation_percent: sat,
                    ..InfiniteThemeConfig::default()
                };
                let t = Tokens::for_theme_with_infinite(UiTheme::Light, cfg);
                for bg in [t.header_bg, t.header_track_bg, t.header_control_hover] {
                    assert!(
                        contrast_ratio(t.header_fg, bg) >= 4.5,
                        "Light header_fg contrast too low at hue={hue} sat={sat}"
                    );
                    assert!(
                        contrast_ratio(t.header_fg_muted, bg) >= 4.45,
                        "Light header_fg_muted contrast too low at hue={hue} sat={sat}"
                    );
                }
                assert!(
                    contrast_ratio(t.header_active_fg, t.header_active_bg) >= 4.45,
                    "Light header_active_fg contrast too low at hue={hue} sat={sat}"
                );
                assert!(
                    contrast_ratio(t.tab_strip_fg, t.tab_strip_bg) >= 4.45,
                    "Light tab_strip_fg contrast too low at hue={hue} sat={sat}"
                );
                assert!(
                    contrast_ratio(t.tab_strip_fg_muted, t.tab_strip_bg) >= 4.45,
                    "Light tab_strip_fg_muted contrast too low at hue={hue} sat={sat}"
                );
                assert!(
                    contrast_ratio(t.brand_craft, t.header_bg) >= 4.45,
                    "Light brand_craft contrast too low at hue={hue} sat={sat}"
                );
            }
        }
    }

    #[test]
    fn custom_color_infinite_theme_preserves_picked_hue_and_wcag_contrast_across_light_and_dark() {
        use papercraft_color::Color;
        use papercraft_doc::InfiniteThemeConfig;

        let swatches = [
            "#E11D48", // vivid crimson rose
            "#F9A8D4", // bright pastel pink
            "#FEF08A", // light lemon yellow
            "#10B981", // emerald green
            "#6366F1", // indigo
            "#1E3A8A", // deep navy
            "#FFFFFF", // pure white
            "#000000", // pure black
        ];
        for theme in [UiTheme::Light, UiTheme::Dark] {
            for hex in swatches {
                let picked = Color::from_hex(hex).expect("valid swatch hex");
                for tint_intensity in [0.0_f32, 50.0, 100.0] {
                    let cfg = InfiniteThemeConfig {
                        enabled: true,
                        custom_color: Some(picked),
                        tint_intensity,
                        ..InfiniteThemeConfig::default()
                    };
                    let t = Tokens::for_theme_with_infinite(theme, cfg);
                    if tint_intensity > 99.0 {
                        assert_eq!(
                            t.header_bg,
                            super::to_color32(picked),
                            "{theme:?} {hex}: UI Color must set header_bg identically in Light and Dark"
                        );
                    }
                    for bg in [t.panel_bg, t.toolbar_bg, t.field_bg, t.accent_soft] {
                        assert!(
                            contrast_ratio(t.text, bg) >= 7.0,
                            "{theme:?} {hex} tint={tint_intensity}: low text contrast"
                        );
                        assert!(
                            contrast_ratio(t.text_muted, bg) >= 4.45,
                            "{theme:?} {hex} tint={tint_intensity}: low muted text contrast"
                        );
                        assert!(
                            contrast_ratio(t.accent, bg) >= 4.45,
                            "{theme:?} {hex} tint={tint_intensity}: low accent contrast"
                        );
                    }
                    for bg in [t.header_bg, t.header_track_bg, t.header_control_hover] {
                        assert!(
                            contrast_ratio(t.header_fg, bg) >= 4.45,
                            "{theme:?} {hex} tint={tint_intensity}: low header_fg contrast"
                        );
                        assert!(
                            contrast_ratio(t.header_fg_muted, bg) >= 4.45,
                            "{theme:?} {hex} tint={tint_intensity}: low header_fg_muted contrast"
                        );
                    }
                    assert!(
                        contrast_ratio(t.tab_strip_fg, t.tab_strip_bg) >= 4.45,
                        "{theme:?} {hex} tint={tint_intensity}: low tab_strip_fg contrast"
                    );
                    assert!(
                        contrast_ratio(t.on_accent, t.accent) >= 4.45,
                        "{theme:?} {hex} tint={tint_intensity}: low on_accent contrast"
                    );
                }
            }
        }
    }

    #[test]
    fn chrome_foregrounds_unify_polarity_across_mid_luminance_and_bright_infinite_colors() {
        use papercraft_color::Color;
        use papercraft_doc::InfiniteThemeConfig;

        for hex in [
            "#807822", "#FFF257", "#78701E", "#6B7280", "#10B981", "#245F7C", "#E11D48", "#FFFFFF",
            "#000000",
        ] {
            let picked = Color::from_hex(hex).expect("valid swatch hex");
            for theme in [UiTheme::Light, UiTheme::Dark] {
                for tint_intensity in [25.0_f32, 50.0, 75.0, 100.0] {
                    let cfg = InfiniteThemeConfig {
                        enabled: true,
                        custom_color: Some(picked),
                        tint_intensity,
                        ..InfiniteThemeConfig::default()
                    };
                    let t = Tokens::for_theme_with_infinite(theme, cfg);
                    let header_is_light =
                        relative_luminance(t.header_fg) > relative_luminance(t.header_bg);
                    let tab_is_light =
                        relative_luminance(t.tab_strip_fg) > relative_luminance(t.tab_strip_bg);
                    assert_eq!(
                        header_is_light, tab_is_light,
                        "{theme:?} {hex} tint={tint_intensity}: header_fg and tab_strip_fg polarity diverged"
                    );
                    assert_eq!(
                        relative_luminance(t.tab_strip_fg_muted)
                            > relative_luminance(t.tab_strip_bg),
                        tab_is_light,
                        "{theme:?} {hex} tint={tint_intensity}: tab_strip_fg_muted polarity diverged"
                    );
                    assert!(
                        contrast_ratio(t.tab_strip_fg, t.tab_strip_bg) >= 4.45,
                        "{theme:?} {hex} tint={tint_intensity}: low tab_strip_fg contrast"
                    );
                    assert!(
                        contrast_ratio(t.tab_strip_fg_muted, t.tab_strip_bg) >= 4.45,
                        "{theme:?} {hex} tint={tint_intensity}: low tab_strip_fg_muted contrast"
                    );
                    assert!(
                        contrast_ratio(t.header_active_fg, t.header_active_bg) >= 4.45,
                        "{theme:?} {hex} tint={tint_intensity}: low header_active_fg contrast"
                    );
                    assert!(
                        contrast_ratio(t.brand_craft, t.header_bg) >= 4.45,
                        "{theme:?} {hex} tint={tint_intensity}: low brand_craft contrast"
                    );
                }
            }
        }
    }

    #[test]
    fn manual_icon_color_and_auto_contrast_toggle_apply_cleanly_in_infinite_mode() {
        use papercraft_color::Color;
        use papercraft_doc::InfiniteThemeConfig;

        let lime = Color::from_hex("#87FF3D").unwrap();
        let rose_icon = Color::from_hex("#DB2777").unwrap();
        let white_icon = Color::WHITE;

        // With auto_contrast OFF, Light lime theme preserves raw accent & exact manual icon color.
        let cfg_manual_off = InfiniteThemeConfig {
            enabled: true,
            custom_color: Some(lime),
            tint_intensity: 100.0,
            auto_contrast: false,
            icon_color: Some(white_icon),
            ..InfiniteThemeConfig::default()
        };
        let t_off = Tokens::for_theme_with_infinite(UiTheme::Light, cfg_manual_off);
        assert!(t_off.has_custom_icon_color);
        assert_eq!(t_off.accent, super::to_color32(lime));
        assert_eq!(t_off.header_fg, Color32::WHITE);
        assert_eq!(t_off.tab_strip_fg, Color32::WHITE);
        assert_eq!(t_off.icon_fg, Color32::WHITE);

        // With auto_contrast OFF and custom rose icon color, every icon foreground uses rose verbatim.
        let cfg_rose_off = InfiniteThemeConfig {
            enabled: true,
            custom_color: Some(lime),
            tint_intensity: 45.0,
            auto_contrast: false,
            icon_color: Some(rose_icon),
            ..InfiniteThemeConfig::default()
        };
        let t_rose_off = Tokens::for_theme_with_infinite(UiTheme::Light, cfg_rose_off);
        let rose_32 = super::to_color32(rose_icon);
        assert_eq!(t_rose_off.header_fg, rose_32);
        assert_eq!(t_rose_off.header_active_fg, rose_32);
        assert_eq!(t_rose_off.tab_strip_fg, rose_32);
        assert_eq!(t_rose_off.icon_fg, rose_32);
        assert_eq!(t_rose_off.brand_craft, rose_32);

        // Turning auto_contrast back ON preserves readable WCAG contrast on headers & body panels.
        let cfg_white_on = InfiniteThemeConfig {
            enabled: true,
            custom_color: Some(lime),
            tint_intensity: 100.0,
            auto_contrast: true,
            icon_color: Some(white_icon),
            ..InfiniteThemeConfig::default()
        };
        let t_white_on = Tokens::for_theme_with_infinite(UiTheme::Light, cfg_white_on);
        assert!(contrast_ratio(t_white_on.header_fg, t_white_on.header_bg) >= 4.45);
        assert!(contrast_ratio(t_white_on.icon_fg, t_white_on.panel_bg) >= 3.45);
    }

    fn assert_toolbar_swatch_contrast(
        theme: UiTheme,
        hex: &str,
        base_cfg: papercraft_doc::InfiniteThemeConfig,
        base_tokens: &Tokens,
    ) {
        use papercraft_color::Color;
        use papercraft_doc::InfiniteThemeConfig;

        let tb = Color::from_hex(hex).unwrap();
        let tb32 = super::to_color32(tb);
        let custom = Tokens::for_theme_with_infinite(
            theme,
            InfiniteThemeConfig {
                toolbar_color: Some(tb),
                ..base_cfg
            },
        );
        assert_eq!(
            custom.header_bg, tb32,
            "{theme:?} {hex}: header_bg mismatch"
        );
        assert_ne!(
            custom.tab_strip_bg, custom.header_bg,
            "{theme:?} {hex}: tab strip must separate from toolbar"
        );
        let hdr_lum = relative_luminance(custom.header_bg);
        let tab_lum = relative_luminance(custom.tab_strip_bg);
        assert!(
            (hdr_lum - tab_lum).abs() > 0.008,
            "{theme:?} {hex}: toolbar ({hdr_lum:.3}) and tabs ({tab_lum:.3}) must visibly contrast"
        );
        assert_eq!(custom.panel_bg, base_tokens.panel_bg);
        assert_eq!(custom.canvas_bg, base_tokens.canvas_bg);
        assert_eq!(custom.primary_btn_bg, base_tokens.primary_btn_bg);

        let header_is_light = relative_luminance(custom.header_fg) > hdr_lum;
        let tab_is_light = relative_luminance(custom.tab_strip_fg) > tab_lum;
        assert_eq!(
            header_is_light, tab_is_light,
            "{theme:?} {hex}: header and tab strip polarity must match"
        );
        for bg in [
            custom.header_bg,
            custom.header_track_bg,
            custom.header_control_hover,
        ] {
            assert!(
                contrast_ratio(custom.header_fg, bg) >= 4.45,
                "{theme:?} {hex}: header_fg contrast too low"
            );
            assert!(
                contrast_ratio(custom.header_fg_muted, bg) >= 4.45,
                "{theme:?} {hex}: header_fg_muted contrast too low"
            );
        }
        assert!(
            contrast_ratio(custom.tab_strip_fg, custom.tab_strip_bg) >= 4.45,
            "{theme:?} {hex}: tab_strip_fg contrast too low"
        );
        assert!(
            contrast_ratio(custom.tab_strip_fg_muted, custom.tab_strip_bg) >= 4.45,
            "{theme:?} {hex}: tab_strip_fg_muted contrast too low"
        );
        assert!(
            contrast_ratio(custom.header_active_fg, custom.header_active_bg) >= 4.45,
            "{theme:?} {hex}: header_active_fg contrast too low"
        );
        assert!(
            contrast_ratio(custom.brand_craft, custom.header_bg) >= 4.45,
            "{theme:?} {hex}: brand_craft contrast too low"
        );
    }

    fn assert_toolbar_overrides_compose(
        theme: UiTheme,
        base_cfg: papercraft_doc::InfiniteThemeConfig,
    ) {
        use papercraft_color::Color;
        use papercraft_doc::InfiniteThemeConfig;

        let tb = Color::from_hex("#0F172A").unwrap();
        let bg = Color::from_hex("#FCE7F3").unwrap();
        let icon_col = Color::from_hex("#FACC15").unwrap();
        let btn_col = Color::from_hex("#CD0909").unwrap();
        let composed = Tokens::for_theme_with_infinite(
            theme,
            InfiniteThemeConfig {
                toolbar_color: Some(tb),
                background_color: Some(bg),
                icon_color: Some(icon_col),
                button_color: Some(btn_col),
                ..base_cfg
            },
        );
        assert_eq!(composed.header_bg, super::to_color32(tb));
        assert_eq!(composed.panel_bg, super::to_color32(bg));
        assert!(contrast_ratio(composed.header_fg, composed.header_bg) >= 4.45);
        assert!(contrast_ratio(composed.tab_strip_fg, composed.tab_strip_bg) >= 4.45);
        assert!(contrast_ratio(composed.icon_fg, composed.panel_bg) >= 3.45);
        assert_eq!(composed.primary_btn_bg, super::to_color32(btn_col));
    }

    #[test]
    fn manual_toolbar_color_overrides_header_and_derives_contrasting_tab_strip() {
        use papercraft_color::Color;
        use papercraft_doc::InfiniteThemeConfig;

        let ui_blue = Color::from_hex("#245F7C").unwrap();
        let swatches = [
            "#F0F2F5", "#272B32", "#0F172A", "#2563EB", "#E11D48", "#10B981", "#FFF257", "#FFFFFF",
            "#000000",
        ];

        for theme in [UiTheme::Light, UiTheme::Dark] {
            let base_cfg = InfiniteThemeConfig {
                enabled: true,
                custom_color: Some(ui_blue),
                tint_intensity: 100.0,
                ..InfiniteThemeConfig::default()
            };
            let base_tokens = Tokens::for_theme_with_infinite(theme, base_cfg);
            for hex in swatches {
                assert_toolbar_swatch_contrast(theme, hex, base_cfg, &base_tokens);
            }
            assert_toolbar_overrides_compose(theme, base_cfg);
        }

        // Built-in Light and Dark resolve identically from the canonical preset structs.
        assert_eq!(
            Tokens::light().header_bg,
            Tokens::from_theme_preset(&papercraft_doc::builtin_light_theme_preset()).header_bg
        );
        assert_eq!(
            Tokens::dark().header_bg,
            Tokens::from_theme_preset(&papercraft_doc::builtin_dark_theme_preset()).header_bg
        );
        assert_eq!(
            Tokens::dark().tab_strip_bg,
            Tokens::from_theme_preset(&papercraft_doc::builtin_dark_theme_preset()).tab_strip_bg
        );
        assert!(
            relative_luminance(Tokens::dark().header_bg)
                > relative_luminance(Tokens::dark().tab_strip_bg)
        );
    }

    #[test]
    fn manual_background_color_overrides_ui_frame_surfaces_with_readable_contrast() {
        use papercraft_color::Color;
        use papercraft_doc::InfiniteThemeConfig;

        let ui_blue = Color::from_hex("#245F7C").unwrap();
        let swatches = [
            "#FCE7F3", "#FAF5EC", "#0F172A", "#14221C", "#FFFFFF", "#000000", "#CD0909",
        ];

        for theme in [UiTheme::Light, UiTheme::Dark] {
            let base_cfg = InfiniteThemeConfig {
                enabled: true,
                custom_color: Some(ui_blue),
                tint_intensity: 60.0,
                ..InfiniteThemeConfig::default()
            };
            let base_tokens = Tokens::for_theme_with_infinite(theme, base_cfg);

            for hex in swatches {
                let bg = Color::from_hex(hex).unwrap();
                let bg32 = super::to_color32(bg);
                let custom = Tokens::for_theme_with_infinite(
                    theme,
                    InfiniteThemeConfig {
                        background_color: Some(bg),
                        ..base_cfg
                    },
                );
                assert_eq!(custom.panel_bg, bg32, "{theme:?} {hex}: panel_bg mismatch");
                assert_eq!(custom.header_bg, base_tokens.header_bg);
                assert_eq!(custom.tab_strip_bg, base_tokens.tab_strip_bg);
                assert_eq!(custom.canvas_bg, base_tokens.canvas_bg);
                assert!(
                    contrast_ratio(custom.border, custom.panel_bg) >= 1.25,
                    "{theme:?} {hex}: border contrast too low"
                );
                for (name, surf) in [
                    ("panel_bg", custom.panel_bg),
                    ("toolbar_bg", custom.toolbar_bg),
                    ("field_bg", custom.field_bg),
                ] {
                    assert!(
                        contrast_ratio(custom.text, surf) >= 4.45,
                        "{theme:?} {hex}: text contrast too low on {name}"
                    );
                    assert!(
                        contrast_ratio(custom.text_muted, surf) >= 4.45,
                        "{theme:?} {hex}: text_muted contrast too low on {name}"
                    );
                    assert!(
                        contrast_ratio(custom.accent, surf) >= 4.45,
                        "{theme:?} {hex}: accent contrast too low on {name}"
                    );
                }
            }

            // Manual icon_color and button_color still compose on top of background_color.
            let icon_col = Color::from_hex("#FACC15").unwrap();
            let btn_col = Color::from_hex("#CD0909").unwrap();
            let bg = Color::from_hex("#0F172A").unwrap();
            let composed = Tokens::for_theme_with_infinite(
                theme,
                InfiniteThemeConfig {
                    background_color: Some(bg),
                    icon_color: Some(icon_col),
                    button_color: Some(btn_col),
                    ..base_cfg
                },
            );
            assert_eq!(composed.panel_bg, super::to_color32(bg));
            assert!(composed.has_custom_icon_color);
            assert!(contrast_ratio(composed.icon_fg, composed.panel_bg) >= 3.45);
            assert_eq!(composed.primary_btn_bg, super::to_color32(btn_col));
        }
    }

    #[test]
    fn manual_canvas_color_overrides_canvas_bg_without_altering_chrome() {
        use papercraft_color::Color;
        use papercraft_doc::InfiniteThemeConfig;

        let ui_blue = Color::from_hex("#245F7C").unwrap();
        let backdrop_forest = Color::from_hex("#14221C").unwrap();
        let backdrop_warm = Color::from_hex("#E8E4DC").unwrap();
        let asuka_red = Color::from_hex("#CD0909").unwrap();

        for (theme, backdrop) in [
            (UiTheme::Dark, backdrop_forest),
            (UiTheme::Light, backdrop_warm),
            (UiTheme::Light, asuka_red),
            (UiTheme::Dark, asuka_red),
        ] {
            let base_cfg = InfiniteThemeConfig {
                enabled: true,
                custom_color: Some(ui_blue),
                tint_intensity: 60.0,
                ..InfiniteThemeConfig::default()
            };
            let base_tokens = Tokens::for_theme_with_infinite(theme, base_cfg);

            let custom_cfg = InfiniteThemeConfig {
                canvas_color: Some(backdrop),
                ..base_cfg
            };
            let custom_tokens = Tokens::for_theme_with_infinite(theme, custom_cfg);

            assert_eq!(custom_tokens.canvas_bg, super::to_color32(backdrop));
            assert_ne!(custom_tokens.canvas_bg, base_tokens.canvas_bg);
            assert_eq!(custom_tokens.header_bg, base_tokens.header_bg);
            assert_eq!(custom_tokens.panel_bg, base_tokens.panel_bg);
            assert_eq!(custom_tokens.toolbar_bg, base_tokens.toolbar_bg);
            assert_eq!(custom_tokens.accent, base_tokens.accent);
            assert_eq!(
                custom_tokens.preview_well_bg(),
                base_tokens.preview_well_bg()
            );
            assert_eq!(
                custom_tokens.slider_track_bg(),
                base_tokens.slider_track_bg()
            );
        }
    }

    #[test]
    fn manual_button_color_overrides_primary_buttons_without_altering_chrome() {
        use papercraft_color::Color;
        use papercraft_doc::InfiniteThemeConfig;

        let ui_white = Color::WHITE;
        let crimson = Color::from_hex("#CD0909").unwrap();
        let yellow = Color::from_hex("#FACC15").unwrap();
        let pure_white = Color::WHITE;
        let pure_black = Color::BLACK;

        for (theme, btn_col) in [
            (UiTheme::Light, crimson),
            (UiTheme::Dark, crimson),
            (UiTheme::Light, yellow),
            (UiTheme::Dark, yellow),
            (UiTheme::Light, pure_white),
            (UiTheme::Dark, pure_black),
        ] {
            let base_cfg = InfiniteThemeConfig {
                enabled: true,
                custom_color: Some(ui_white),
                tint_intensity: 0.0,
                ..InfiniteThemeConfig::default()
            };
            let base = Tokens::for_theme_with_infinite(theme, base_cfg);
            let custom = Tokens::for_theme_with_infinite(
                theme,
                InfiniteThemeConfig {
                    button_color: Some(btn_col),
                    ..base_cfg
                },
            );

            assert_eq!(custom.header_bg, base.header_bg);
            assert_eq!(custom.panel_bg, base.panel_bg);
            assert_eq!(custom.toolbar_bg, base.toolbar_bg);
            assert_eq!(custom.accent, base.accent);
            assert_eq!(custom.canvas_bg, base.canvas_bg);
            assert_ne!(custom.primary_btn_bg, base.primary_btn_bg);
            assert_ne!(custom.primary_btn_hover, custom.primary_btn_bg);
            assert!(
                contrast_ratio(custom.primary_btn_fg, custom.primary_btn_bg) >= 4.45,
                "{theme:?} button {:?}: low fg contrast",
                btn_col.to_hex()
            );
            assert!(
                contrast_ratio(custom.primary_btn_bg, custom.panel_bg) >= 1.28,
                "{theme:?} button {:?}: blends into panel_bg",
                btn_col.to_hex()
            );
        }

        // With auto_contrast off, picked primary button color is preserved verbatim.
        let raw_cfg = InfiniteThemeConfig {
            enabled: true,
            custom_color: Some(ui_white),
            tint_intensity: 0.0,
            auto_contrast: false,
            button_color: Some(crimson),
            ..InfiniteThemeConfig::default()
        };
        let raw_tokens = Tokens::for_theme_with_infinite(UiTheme::Light, raw_cfg);
        assert_eq!(raw_tokens.primary_btn_bg, super::to_color32(crimson));
        assert_eq!(raw_tokens.primary_btn_fg, Color32::WHITE);
    }

    #[test]
    fn accent_icon_fg_honors_custom_icon_color_and_accent_soft_contrast() {
        use papercraft_color::Color;
        use papercraft_doc::InfiniteThemeConfig;

        let default_dark = Tokens::dark();
        assert_eq!(default_dark.accent_icon_fg(), default_dark.accent);

        let asuka = Tokens::for_theme_with_infinite(
            UiTheme::Light,
            InfiniteThemeConfig {
                enabled: true,
                custom_color: Some(Color::WHITE),
                tint_intensity: 0.0,
                auto_contrast: true,
                icon_color: Some(Color::from_hex("#CD0909").unwrap()),
                ..InfiniteThemeConfig::default()
            },
        );
        assert_eq!(asuka.accent_icon_fg(), asuka.icon_fg);
        assert_ne!(asuka.accent_icon_fg(), asuka.accent);
        assert!(contrast_ratio(asuka.accent_icon_fg(), asuka.accent_soft) >= 3.45);
    }

    #[test]
    fn blueprint_blue_stays_signature_blue_across_light_dark_and_infinite_themes() {
        use papercraft_color::Color;
        use papercraft_doc::InfiniteThemeConfig;

        let light = Tokens::light();
        let dark = Tokens::dark();
        assert_eq!(light.blueprint_blue(), light.accent);
        assert_eq!(dark.blueprint_blue(), dark.accent);

        let inf_light = Tokens::for_theme_with_infinite(
            UiTheme::Light,
            InfiniteThemeConfig {
                enabled: true,
                custom_color: Some(Color::from_hex("#DC2626").unwrap()),
                tint_intensity: 100.0,
                auto_contrast: true,
                icon_color: Some(Color::from_hex("#16A34A").unwrap()),
                ..InfiniteThemeConfig::default()
            },
        );
        let inf_dark = Tokens::for_theme_with_infinite(
            UiTheme::Dark,
            InfiniteThemeConfig {
                enabled: true,
                custom_color: Some(Color::from_hex("#DC2626").unwrap()),
                tint_intensity: 100.0,
                auto_contrast: true,
                icon_color: Some(Color::from_hex("#FACC15").unwrap()),
                ..InfiniteThemeConfig::default()
            },
        );
        assert_eq!(inf_light.blueprint_blue(), light.accent);
        assert_eq!(inf_dark.blueprint_blue(), dark.accent);
    }

    #[test]
    fn all_starter_infinite_theme_presets_satisfy_contrast_and_distinctness() {
        let starters = papercraft_doc::starter_infinite_theme_presets();
        assert_eq!(starters.len(), 20);
        assert_eq!(starters.len() % 2, 0, "starter grid should have full rows");

        let mut seen_ids = std::collections::HashSet::new();
        let mut seen_names = std::collections::HashSet::new();
        for (idx, preset) in starters.iter().enumerate() {
            assert!(seen_ids.insert(preset.id.as_str()));
            assert!(seen_names.insert(preset.name.as_str()));
            assert!(preset.auto_contrast);
            let t = Tokens::for_theme_with_infinite(preset.base_theme, preset.to_infinite_config());
            let name = &preset.name;
            if idx >= 8 && preset.base_theme == UiTheme::Light {
                assert_eq!(
                    t.header_fg,
                    Color32::WHITE,
                    "{name}: Light starter header icons must stay pure white"
                );
                assert_eq!(
                    t.header_active_fg,
                    Color32::WHITE,
                    "{name}: Light starter active header icons must stay pure white"
                );
                assert_eq!(
                    t.tab_strip_fg,
                    Color32::WHITE,
                    "{name}: Light starter tab strip icons must stay pure white"
                );
                assert_eq!(
                    t.brand_craft,
                    Color32::WHITE,
                    "{name}: Light starter wordmark accent must stay pure white"
                );
            }
            for bg in [t.panel_bg, t.toolbar_bg, t.field_bg, t.accent_soft] {
                assert!(
                    contrast_ratio(t.text, bg) >= 7.0,
                    "{name}: text contrast too low"
                );
                assert!(
                    contrast_ratio(t.text_muted, bg) >= 4.45,
                    "{name}: text_muted contrast too low"
                );
                assert!(
                    contrast_ratio(t.accent, bg) >= 4.45,
                    "{name}: accent contrast too low"
                );
            }
            for bg in [t.header_bg, t.header_track_bg, t.header_control_hover] {
                assert!(
                    contrast_ratio(t.header_fg, bg) >= 4.45,
                    "{name}: header_fg contrast too low"
                );
                assert!(
                    contrast_ratio(t.header_fg_muted, bg) >= 4.45,
                    "{name}: header_fg_muted contrast too low"
                );
            }
            assert!(
                contrast_ratio(t.tab_strip_fg, t.tab_strip_bg) >= 4.45,
                "{name}: tab_strip_fg contrast too low"
            );
            assert!(
                contrast_ratio(t.header_active_fg, t.header_active_bg) >= 4.45,
                "{name}: header_active_fg contrast too low"
            );
            assert!(
                contrast_ratio(t.brand_craft, t.header_bg) >= 4.45,
                "{name}: brand_craft contrast too low"
            );
            assert!(
                contrast_ratio(t.primary_btn_fg, t.primary_btn_bg) >= 4.45,
                "{name}: primary_btn_fg contrast too low"
            );
            assert!(
                contrast_ratio(t.primary_btn_bg, t.panel_bg) >= 1.28,
                "{name}: primary_btn_bg blends into panel_bg"
            );
        }
    }

    #[test]
    fn soft_edge_tiers_preserve_monotonic_hierarchy_across_light_dark_and_infinite() {
        use papercraft_color::Color;
        use papercraft_doc::InfiniteThemeConfig;

        let cases = [
            Tokens::light(),
            Tokens::dark(),
            Tokens::for_theme_with_infinite(
                UiTheme::Dark,
                InfiniteThemeConfig {
                    enabled: true,
                    hue_degrees: 140.0,
                    saturation_percent: 165.0,
                    ..InfiniteThemeConfig::default()
                },
            ),
            Tokens::for_theme_with_infinite(
                UiTheme::Light,
                InfiniteThemeConfig {
                    enabled: true,
                    custom_color: Some(Color::from_hex("#245F7C").unwrap()),
                    tint_intensity: 75.0,
                    ..InfiniteThemeConfig::default()
                },
            ),
        ];

        for t in cases {
            let hairline_a = t.hairline().a();
            let rim_a = t.surface_rim().a();
            let ctrl_a = t.control_border().a();
            let border_a = t.border.a();
            assert!(
                0 < hairline_a && hairline_a < rim_a && rim_a < ctrl_a && ctrl_a < border_a,
                "expected 0 < hairline ({hairline_a}) < surface_rim ({rim_a}) < control_border ({ctrl_a}) < border ({border_a})"
            );

            let floating = t.floating_shadow();
            let popover = t.popover_shadow();
            let modal = t.modal_shadow();
            for shadow in [floating, popover, modal] {
                assert_eq!(shadow.offset[0], 0);
                assert!(shadow.blur > 0);
                assert!(shadow.color.a() > 0);
            }
            assert!(floating.blur < popover.blur && popover.blur < modal.blur);

            assert_eq!(t.drawer_edge_shadow(0.0).color.a(), 0);
            assert_eq!(t.drawer_edge_shadow(-1.0).color.a(), 0);
            assert_eq!(t.drawer_edge_shadow(f32::NAN).color.a(), 0);
            assert_eq!(t.drawer_edge_shadow(f32::INFINITY).color.a(), 0);
            let full = t.drawer_edge_shadow(1.0);
            assert_eq!(full.offset, [0, 0]);
            assert!(full.blur > 0);
            assert!(full.color.a() > 0);
            assert_eq!(t.drawer_edge_shadow(2.0).color.a(), full.color.a());
        }
    }

    #[test]
    fn apply_visuals_wires_soft_strokes_and_unified_shadows() {
        use papercraft_color::Color;
        use papercraft_doc::InfiniteThemeConfig;

        let ctx = egui::Context::default();
        let cases = [
            (
                UiTheme::Light,
                InfiniteThemeConfig::default(),
                egui::Theme::Light,
            ),
            (
                UiTheme::Dark,
                InfiniteThemeConfig::default(),
                egui::Theme::Dark,
            ),
            (
                UiTheme::Dark,
                InfiniteThemeConfig {
                    enabled: true,
                    custom_color: Some(Color::from_hex("#10B981").unwrap()),
                    tint_intensity: 65.0,
                    ..InfiniteThemeConfig::default()
                },
                egui::Theme::Dark,
            ),
        ];

        for (ui_theme, infinite, egui_theme) in cases {
            super::apply_visuals_with_infinite(&ctx, ui_theme, infinite);
            let t = Tokens::for_theme_with_infinite(ui_theme, infinite);
            let visuals = &ctx.style_of(egui_theme).visuals;
            assert_eq!(visuals.window_stroke.color, t.surface_rim());
            assert_eq!(visuals.widgets.noninteractive.bg_stroke.color, t.hairline());
            assert_eq!(visuals.widgets.inactive.bg_stroke.color, t.control_border());
            assert_eq!(visuals.window_shadow, t.modal_shadow());
            assert_eq!(visuals.popup_shadow, t.popover_shadow());
        }
    }

    #[test]
    fn segmented_surface_tokens_preserve_separation_and_contrast_across_all_starter_themes() {
        let mut tokens = vec![Tokens::light(), Tokens::dark()];
        for preset in papercraft_doc::starter_infinite_theme_presets() {
            tokens.push(Tokens::for_theme_with_infinite(
                preset.base_theme,
                preset.to_infinite_config(),
            ));
        }
        for t in tokens {
            let track = t.segmented_track_bg();
            let pill = t.segmented_pill_bg();
            assert_ne!(track, pill, "segmented track and active pill must separate");
            assert!(
                contrast_ratio(t.text, pill) >= 7.0,
                "active segmented label must stay crisp on pill background"
            );
            let unselected_fg = crate::motion::lerp_color(t.text_muted, t.text, 0.58);
            assert!(
                contrast_ratio(unselected_fg, track) >= 4.45,
                "unselected segmented label contrast too low on recessed track"
            );
        }
    }

    #[test]
    fn ui_typography_helpers_select_regular_medium_and_bold_families() {
        let medium_family = egui::FontFamily::Name(super::UI_MEDIUM_FONT_FAMILY.into());
        let bold_family = egui::FontFamily::Name(super::UI_BOLD_FONT_FAMILY.into());
        assert_eq!(super::ui_bold_font(15.0).family, bold_family);
        assert_eq!(super::ui_medium_font(13.0).family, medium_family);
        assert_eq!(super::ui_button_font(13.0).family, medium_family);
        assert_eq!(
            super::ui_regular_font(12.0).family,
            egui::FontFamily::Proportional
        );

        let ctx = egui::Context::default();
        let out = ctx.run_ui(RawInput::default(), |ui| {
            let layout = |text: egui::RichText| {
                egui::WidgetText::from(text).into_galley(
                    ui,
                    None,
                    f32::INFINITY,
                    egui::TextStyle::Body,
                )
            };
            let h = layout(super::ui_heading("Title", 15.0, Color32::WHITE));
            let s = layout(super::ui_label_strong("100%", 12.0, Color32::WHITE));
            let btn = super::layout_button_label(ui.painter(), "Save", 13.0, Color32::WHITE);
            let r = layout(super::ui_label("Body", 12.0, Color32::WHITE));
            let sub = layout(super::ui_subtitle("Subtitle", Color32::WHITE));
            let cap = layout(super::ui_caption("Caption", Color32::WHITE));
            assert_eq!(h.job.sections[0].format.font_id.family, bold_family);
            assert_eq!(s.job.sections[0].format.font_id.family, medium_family);
            assert_eq!(btn.job.sections[0].format.font_id.family, medium_family);
            assert!(
                (btn.job.sections[0].format.extra_letter_spacing - 0.1).abs() < 1e-4,
                "button labels should apply gentle +0.1 tracking"
            );
            assert_eq!(
                r.job.sections[0].format.font_id.family,
                egui::FontFamily::Proportional
            );
            assert_eq!(
                sub.job.sections[0].format.font_id.family,
                egui::FontFamily::Proportional
            );
            assert_eq!(
                cap.job.sections[0].format.font_id.family,
                egui::FontFamily::Proportional
            );
        });
        out.drop_without_applying_deltas();
    }

    #[test]
    fn apply_visuals_ensures_ui_sans_regular_medium_and_bold_fonts_installed() {
        let ctx = egui::Context::default();
        super::apply_visuals(&ctx, UiTheme::Light);
        let out = ctx.run_ui(RawInput::default(), |_| {});
        out.drop_without_applying_deltas();
        let defs = ctx.fonts(|f| f.definitions().clone());
        let prop = defs
            .families
            .get(&egui::FontFamily::Proportional)
            .expect("proportional family");
        assert_eq!(prop.first().map(String::as_str), Some("roboto_regular"));
        let medium = defs
            .families
            .get(&egui::FontFamily::Name(super::UI_MEDIUM_FONT_FAMILY.into()))
            .expect("medium UI family");
        assert_eq!(medium.first().map(String::as_str), Some("roboto_medium"));
        let bold = defs
            .families
            .get(&egui::FontFamily::Name(super::UI_BOLD_FONT_FAMILY.into()))
            .expect("bold UI family");
        assert_eq!(bold.first().map(String::as_str), Some("roboto_bold"));
    }

    #[test]
    fn button_surface_and_elevation_tokens_preserve_contrast_across_all_starter_themes() {
        let mut cases = vec![Tokens::light(), Tokens::dark()];
        for preset in papercraft_doc::starter_infinite_theme_presets() {
            cases.push(Tokens::for_theme_with_infinite(
                preset.base_theme,
                preset.to_infinite_config(),
            ));
        }

        for t in cases {
            let rest = t.secondary_btn_bg();
            let hover = t.secondary_btn_hover_bg();
            let disabled = t.secondary_btn_disabled_bg();
            let primary_disabled = t.primary_btn_disabled_bg();

            assert!(
                contrast_ratio(t.text, rest) >= 4.5,
                "secondary_btn_bg contrast too low for t.text (is_dark={})",
                t.is_dark
            );
            assert!(
                contrast_ratio(t.text, hover) >= 4.5,
                "secondary_btn_hover_bg contrast too low for t.text (is_dark={})",
                t.is_dark
            );
            assert_ne!(
                rest, hover,
                "secondary button hover must visibly shift from rest"
            );
            assert_ne!(
                rest, disabled,
                "secondary disabled button fill must differ from enabled rest"
            );
            assert_ne!(
                t.primary_btn_bg, primary_disabled,
                "primary disabled button fill must differ from enabled primary CTA"
            );

            assert_eq!(t.button_shadow(0.0).color.a(), 0);
            assert_eq!(t.button_shadow(-1.0).color.a(), 0);
            assert_eq!(t.button_shadow(f32::NAN).color.a(), 0);
            assert_eq!(t.primary_button_shadow(0.0).color.a(), 0);
            assert_eq!(t.primary_button_shadow(f32::INFINITY).color.a(), 0);
            assert!(t.button_shadow(1.0).color.a() > 0);
            assert!(t.primary_button_shadow(1.0).color.a() > t.button_shadow(1.0).color.a());
            assert!(t.primary_button_shadow(1.0).blur >= t.button_shadow(1.0).blur);
            assert_eq!(
                t.button_shadow(2.0).color.a(),
                t.button_shadow(1.0).color.a()
            );
            assert!(t.button_inner_rim(true).a() > 0);
            assert!(t.focus_ring_color().a() > 0);
        }
    }

    #[test]
    fn scrollbar_tokens_harmonize_softly_across_themes_and_ignore_canvas_override() {
        use papercraft_color::Color;
        use papercraft_doc::InfiniteThemeConfig;

        let magenta = Color::from_hex("#B81A6B").unwrap();
        let canvas_green = Color::from_hex("#0E7C4D").unwrap();
        let mut cases = vec![
            Tokens::light(),
            Tokens::dark(),
            Tokens::for_theme_with_infinite(
                UiTheme::Light,
                InfiniteThemeConfig {
                    enabled: true,
                    custom_color: Some(magenta),
                    tint_intensity: 85.0,
                    ..InfiniteThemeConfig::default()
                },
            ),
            Tokens::for_theme_with_infinite(
                UiTheme::Dark,
                InfiniteThemeConfig {
                    enabled: true,
                    custom_color: Some(magenta),
                    tint_intensity: 85.0,
                    ..InfiniteThemeConfig::default()
                },
            ),
        ];
        for preset in papercraft_doc::starter_infinite_theme_presets() {
            cases.push(Tokens::for_theme_with_infinite(
                preset.base_theme,
                preset.to_infinite_config(),
            ));
        }

        for t in cases {
            let rest = t.scrollbar_thumb_rest();
            let scroll = t.scrollbar_thumb_scroll();
            let hover = t.scrollbar_thumb_hover();
            let active = t.scrollbar_thumb_active();
            let track = t.scrollbar_track();

            // Rest scrollbar must never fall back to stark body text color.
            assert_ne!(
                rest, t.text,
                "scrollbar rest thumb must stay softer than text"
            );
            // Track always reuses the theme accent rather than pure black/white.
            assert_eq!(track, t.accent);
            // Active thumb stays anchored close to the theme accent.
            assert!(
                (i16::from(active.r()) - i16::from(t.accent.r())).abs()
                    + (i16::from(active.g()) - i16::from(t.accent.g())).abs()
                    + (i16::from(active.b()) - i16::from(t.accent.b())).abs()
                    <= 40,
                "active scrollbar thumb diverged from theme accent"
            );
            // Resting, scroll, and hover states progress smoothly toward accent.
            let dist = |a: Color32, b: Color32| {
                i32::from(a.r()).abs_diff(i32::from(b.r()))
                    + i32::from(a.g()).abs_diff(i32::from(b.g()))
                    + i32::from(a.b()).abs_diff(i32::from(b.b()))
            };
            assert!(dist(hover, t.accent) <= dist(scroll, t.accent) + 2);
            assert!(dist(scroll, t.accent) <= dist(rest, t.accent) + 2);
        }

        // Manual canvas backdrop override must never tint UI chrome scrollbars.
        let base_cfg = InfiniteThemeConfig {
            enabled: true,
            custom_color: Some(magenta),
            tint_intensity: 70.0,
            ..InfiniteThemeConfig::default()
        };
        let base = Tokens::for_theme_with_infinite(UiTheme::Light, base_cfg);
        let custom_canvas = Tokens::for_theme_with_infinite(
            UiTheme::Light,
            InfiniteThemeConfig {
                canvas_color: Some(canvas_green),
                ..base_cfg
            },
        );
        assert_eq!(
            custom_canvas.scrollbar_thumb_rest(),
            base.scrollbar_thumb_rest()
        );
        assert_eq!(
            custom_canvas.scrollbar_thumb_active(),
            base.scrollbar_thumb_active()
        );
        assert_eq!(custom_canvas.scrollbar_track(), base.scrollbar_track());
    }
}

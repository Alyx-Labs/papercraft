//! L1 pure-data document model for PaperCraft.

#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

pub mod session_state;

pub use session_state::{
    LogicalSessionState, MAX_SESSION_CAMERA_PAN_ABS, MAX_SESSION_CAMERA_ZOOM,
    MIN_SESSION_CAMERA_ZOOM, NotebookViewPosition,
};

use papercraft_color::{
    Color, EARTH_HIGHLIGHTER_PALETTE, EARTH_INK_PALETTE, HIGHLIGHTER_PALETTE, INK_PALETTE,
    PASTEL_HIGHLIGHTER_PALETTE, PASTEL_INK_PALETTE,
};
pub use papercraft_geom::Point;
use papercraft_geom::Rect;
use serde::{Deserialize, Serialize};

/// Unique identifier for a committed ink stroke within a document.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
pub struct StrokeId(pub u64);

/// Default multiplier applied to text size for line height.
pub const DEFAULT_TEXT_LINE_SPACING: f32 = 1.2;
/// Default extra spacing in page points between characters.
pub const DEFAULT_TEXT_LETTER_SPACING: f32 = 0.0;
/// Right margin kept clear when wrapping text inside a page.
pub const TEXT_PAGE_RIGHT_MARGIN_PT: f64 = 8.0;
/// Minimum user-defined text wrap width in page points.
pub const MIN_TEXT_BOX_WIDTH: f32 = 16.0;
/// Maximum user-defined text wrap width in page points.
pub const MAX_TEXT_BOX_WIDTH: f32 = 8192.0;
/// Minimum permitted font size for notebook text, in page pixels.
pub const MIN_TEXT_SIZE: f32 = 6.0;
/// Maximum permitted font size for notebook text, in page pixels.
pub const MAX_TEXT_SIZE: f32 = 1024.0;
/// Maximum length in characters accepted for a text hyperlink URL.
pub const MAX_LINK_URL_CHARS: usize = 2048;
/// Maximum length in characters accepted for a system font family name.
pub const MAX_FONT_FAMILY_CHARS: usize = 96;
/// Maximum number of recently used system fonts stored in user preferences.
pub const MAX_RECENT_FONTS: usize = 12;

/// Sanitizes a font family name by stripping control characters, trimming whitespace,
/// and capping length to [`MAX_FONT_FAMILY_CHARS`] characters.
#[must_use]
pub fn sanitize_font_family_name(raw: &str) -> Option<String> {
    let cleaned: String = raw
        .trim()
        .chars()
        .filter(|ch| !ch.is_control())
        .take(MAX_FONT_FAMILY_CHARS)
        .collect();
    let trimmed = cleaned.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

/// Sanitizes, case-insensitively deduplicates (preserving first occurrence order),
/// and truncates a list of recently used font family names.
#[must_use]
pub fn sanitize_recent_fonts(raw: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for entry in raw {
        let Some(clean) = sanitize_font_family_name(entry) else {
            continue;
        };
        if out.iter().any(|prev| prev.eq_ignore_ascii_case(&clean)) {
            continue;
        }
        out.push(clean);
        if out.len() >= MAX_RECENT_FONTS {
            break;
        }
    }
    out
}
/// Default outer card width of a newly inserted sticky note, in page points.
pub const DEFAULT_STICKY_NOTE_WIDTH: f32 = 220.0;
/// Default minimum outer card height of a newly inserted sticky note, in page points.
pub const DEFAULT_STICKY_NOTE_HEIGHT: f32 = 220.0;
/// Inner horizontal and vertical padding inside a sticky note card, in page points.
pub const STICKY_NOTE_PADDING: f32 = 16.0;
/// Outer corner radius for a sticky note card, in page points.
pub const STICKY_NOTE_CORNER_RADIUS: f32 = 6.0;
/// Minimum outer width for a sticky note card, in page points.
pub const MIN_STICKY_NOTE_WIDTH: f32 = 96.0;
/// Minimum outer height for a sticky note card, in page points.
pub const MIN_STICKY_NOTE_HEIGHT: f32 = 64.0;
/// Maximum outer height for a sticky note card, in page points.
pub const MAX_STICKY_NOTE_HEIGHT: f32 = 2048.0;
/// Default font size for text typed inside a sticky note, in page pixels.
pub const DEFAULT_STICKY_NOTE_TEXT_SIZE: f32 = 18.0;
/// Default sticky note background hex color (Sunshine Yellow).
pub const DEFAULT_STICKY_NOTE_COLOR_HEX: &str = "#FFF08A";
/// Default dark ink color used on light/pastel sticky notes.
pub const DEFAULT_STICKY_NOTE_DARK_INK_HEX: &str = "#1F2328";
/// Default light ink color used on dark custom sticky notes.
pub const DEFAULT_STICKY_NOTE_LIGHT_INK_HEX: &str = "#F8FAFC";
/// Quick pastel sticky note preset swatches `(hex, label)` shown in the context tray.
pub const STICKY_NOTE_PRESET_COLORS: [(&str, &str); 9] = [
    ("#FFB3B3", "Coral Pink"),
    ("#FFD1A3", "Soft Peach"),
    ("#FFF08A", "Sunshine Yellow"),
    ("#B7F5A6", "Mint Green"),
    ("#B5F2EA", "Aqua Cyan"),
    ("#C7E3FF", "Sky Blue"),
    ("#E6D4FF", "Lavender"),
    ("#FFCFE6", "Blush Pink"),
    ("#E4E4E2", "Mist Gray"),
];

/// Default height in page points when inserting a new horizontal space band on a single click.
pub const DEFAULT_PAGE_SPACE_HEIGHT: f64 = 160.0;
/// Minimum allowed height of an inserted horizontal space band in page points.
pub const MIN_PAGE_SPACE_HEIGHT: f64 = 24.0;
/// Maximum allowed height of a single inserted horizontal space band in page points.
pub const MAX_PAGE_SPACE_HEIGHT: f64 = 4096.0;
/// Maximum number of inserted horizontal space bands allowed on one page.
pub const MAX_PAGE_SPACES_PER_PAGE: usize = 64;
/// Default warm cream background color for newly inserted horizontal space bands.
pub const DEFAULT_PAGE_SPACE_COLOR_HEX: &str = "#FDF6E7";
/// Quick background color presets `(hex, label)` shown when inserting or selecting a space band.
pub const PAGE_SPACE_PRESET_COLORS: [(&str, &str); 9] = [
    ("#FFFFFF", "Pure White"),
    ("#FDF6E7", "Warm Cream"),
    ("#FFF5B8", "Soft Yellow"),
    ("#E5F7E0", "Soft Mint"),
    ("#E0F2FE", "Soft Sky"),
    ("#F0E7FF", "Soft Lavender"),
    ("#FCE7F3", "Soft Blush"),
    ("#F1F5F9", "Cool Gray"),
    ("#1E2430", "Dark Slate"),
];

fn default_page_space_height() -> f64 {
    DEFAULT_PAGE_SPACE_HEIGHT
}

fn default_page_space_color() -> Color {
    Color::from_hex(DEFAULT_PAGE_SPACE_COLOR_HEX)
        .unwrap_or_else(|| Color::new(0.992, 0.965, 0.906, 1.0))
}

/// Horizontal writable space band inserted into any page (including PDF pages), pushing lower
/// backdrop content and annotations downward without mutating source PDF bytes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PageSpaceBand {
    /// Vertical top coordinate (`y`) of the band in the expanded page coordinate space.
    pub y: f64,
    /// Vertical height of the band in page points.
    #[serde(default = "default_page_space_height")]
    pub height: f64,
    /// Solid background color painted across the full page width inside the band.
    #[serde(default = "default_page_space_color")]
    pub color: Color,
}

impl Default for PageSpaceBand {
    fn default() -> Self {
        Self {
            y: 0.0,
            height: DEFAULT_PAGE_SPACE_HEIGHT,
            color: default_page_space_color(),
        }
    }
}

impl PageSpaceBand {
    /// Default warm cream color matching classic study paper space bands.
    #[must_use]
    pub fn default_color() -> Color {
        default_page_space_color()
    }

    /// Sanitizes finite coordinates, bounds height, and cleans color channels.
    #[must_use]
    pub fn sanitized(&self) -> Self {
        let y = if self.y.is_finite() {
            self.y.clamp(0.0, 8192.0)
        } else {
            0.0
        };
        let height = if self.height.is_finite() && self.height > 0.0 {
            self.height
                .clamp(MIN_PAGE_SPACE_HEIGHT, MAX_PAGE_SPACE_HEIGHT)
        } else {
            DEFAULT_PAGE_SPACE_HEIGHT
        };
        let color = if self.color.r.is_finite()
            && self.color.g.is_finite()
            && self.color.b.is_finite()
            && self.color.a.is_finite()
        {
            self.color.sanitized()
        } else {
            default_page_space_color()
        };
        Self { y, height, color }
    }

    /// Bottom vertical coordinate (`y + height`) in expanded page space.
    #[must_use]
    pub fn bottom(&self) -> f64 {
        self.y + self.height
    }
}

/// Vertical slice mapping a band of the unexpanded backdrop (`src_v0..src_v1` in `[0, 1]`)
/// into expanded page coordinates (`dst_y0..dst_y1`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BackdropSlice {
    pub dst_y0: f64,
    pub dst_y1: f64,
    pub src_v0: f64,
    pub src_v1: f64,
}

/// Returns sanitized, sorted, non-overlapping space bands that leave at least `16 pt` of backdrop.
#[must_use]
pub fn normalize_page_spaces(spaces: &[PageSpaceBand], page_height: u32) -> Vec<PageSpaceBand> {
    if spaces.is_empty() {
        return Vec::new();
    }
    let h = f64::from(page_height.clamp(64, 8192));
    let max_total = (h - 16.0).max(0.0);
    let mut sorted: Vec<PageSpaceBand> = spaces
        .iter()
        .take(MAX_PAGE_SPACES_PER_PAGE)
        .map(PageSpaceBand::sanitized)
        .collect();
    sorted.sort_by(|a, b| a.y.total_cmp(&b.y));

    let mut out = Vec::with_capacity(sorted.len());
    let mut used_h = 0.0_f64;
    let mut prev_bottom = 0.0_f64;
    for mut band in sorted {
        if used_h >= max_total - 1e-6 {
            break;
        }
        let max_avail_h = (max_total - used_h).min(MAX_PAGE_SPACE_HEIGHT);
        if band.y < prev_bottom {
            band.y = prev_bottom;
        }
        if band.y >= h - 1e-6 {
            break;
        }
        let room_below = (h - band.y).max(0.0);
        let eff_h = band.height.min(max_avail_h).min(room_below);
        if eff_h < 1.0 {
            continue;
        }
        band.height = eff_h;
        prev_bottom = band.bottom();
        used_h += eff_h;
        out.push(band);
    }
    out
}

/// Computes the unexpanded original backdrop height before inserted space bands.
#[must_use]
pub fn page_base_height(page_height: u32, spaces: &[PageSpaceBand]) -> f64 {
    let h = f64::from(page_height.clamp(64, 8192));
    let normalized = normalize_page_spaces(spaces, page_height);
    let total_space: f64 = normalized.iter().map(|b| b.height).sum();
    (h - total_space).max(16.0)
}

/// Splits the expanded page height around `spaces` into ordered backdrop strips with normalized
/// source V coordinates (`0.0..=1.0`) referencing the unexpanded original backdrop.
#[must_use]
pub fn page_backdrop_slices(page_height: u32, spaces: &[PageSpaceBand]) -> Vec<BackdropSlice> {
    let h = f64::from(page_height.clamp(64, 8192));
    let normalized = normalize_page_spaces(spaces, page_height);
    if normalized.is_empty() {
        return vec![BackdropSlice {
            dst_y0: 0.0,
            dst_y1: h,
            src_v0: 0.0,
            src_v1: 1.0,
        }];
    }
    let total_space: f64 = normalized.iter().map(|b| b.height).sum();
    let base_h = (h - total_space).max(1.0);
    let mut slices = Vec::with_capacity(normalized.len() + 1);
    let mut dst_cursor = 0.0_f64;
    let mut src_cursor = 0.0_f64;
    for band in &normalized {
        if band.y > dst_cursor + 0.01 {
            let seg_h = band.y - dst_cursor;
            let src_end = (src_cursor + seg_h).min(base_h);
            slices.push(BackdropSlice {
                dst_y0: dst_cursor,
                dst_y1: band.y,
                src_v0: (src_cursor / base_h).clamp(0.0, 1.0),
                src_v1: (src_end / base_h).clamp(0.0, 1.0),
            });
            src_cursor = src_end;
        }
        dst_cursor = band.bottom().min(h);
    }
    if h > dst_cursor + 0.01 {
        slices.push(BackdropSlice {
            dst_y0: dst_cursor,
            dst_y1: h,
            src_v0: (src_cursor / base_h).clamp(0.0, 1.0),
            src_v1: 1.0,
        });
    }
    slices
}

fn default_sticky_note_folded() -> bool {
    true
}

fn default_sticky_note_min_height() -> f32 {
    DEFAULT_STICKY_NOTE_HEIGHT
}

/// Visual card styling applied when a [`TextItem`] is rendered as a sticky note.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StickyNoteStyle {
    /// Background fill color of the sticky note card.
    pub color: Color,
    /// Minimum outer card height in page points; taller text expands the card automatically.
    #[serde(default = "default_sticky_note_min_height")]
    pub min_height: f32,
    /// Whether the bottom-right corner renders a classic folded paper flap.
    #[serde(default = "default_sticky_note_folded")]
    pub folded_corner: bool,
}

impl Default for StickyNoteStyle {
    fn default() -> Self {
        Self {
            color: Self::default_color(),
            min_height: DEFAULT_STICKY_NOTE_HEIGHT,
            folded_corner: true,
        }
    }
}

impl StickyNoteStyle {
    /// Default Sunshine Yellow sticky note background color.
    #[must_use]
    pub fn default_color() -> Color {
        Color::from_hex(DEFAULT_STICKY_NOTE_COLOR_HEX)
            .unwrap_or_else(|| Color::new(1.0, 0.941, 0.541, 1.0))
    }

    /// Creates a sticky note style with the given background color and default size/fold.
    #[must_use]
    pub fn with_color(color: Color) -> Self {
        Self {
            color,
            min_height: DEFAULT_STICKY_NOTE_HEIGHT,
            folded_corner: true,
        }
        .sanitized()
    }

    /// Sanitizes color channels and bounds minimum card height.
    #[must_use]
    pub fn sanitized(&self) -> Self {
        let color = if self.color.r.is_finite()
            && self.color.g.is_finite()
            && self.color.b.is_finite()
            && self.color.a.is_finite()
        {
            self.color.sanitized()
        } else {
            Self::default_color()
        };
        let min_height = if self.min_height.is_finite() && self.min_height > 0.0 {
            self.min_height
                .clamp(MIN_STICKY_NOTE_HEIGHT, MAX_STICKY_NOTE_HEIGHT)
        } else {
            DEFAULT_STICKY_NOTE_HEIGHT
        };
        Self {
            color,
            min_height,
            folded_corner: self.folded_corner,
        }
    }

    /// Chooses crisp high-contrast ink color suitable for writing on `bg`.
    #[must_use]
    pub fn ideal_ink_color(bg: Color) -> Color {
        let c = bg.sanitized();
        let lum = 0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b;
        if lum >= 0.52 {
            Color::from_hex(DEFAULT_STICKY_NOTE_DARK_INK_HEX)
                .unwrap_or_else(|| Color::new(0.122, 0.137, 0.157, 1.0))
        } else {
            Color::from_hex(DEFAULT_STICKY_NOTE_LIGHT_INK_HEX)
                .unwrap_or_else(|| Color::new(0.973, 0.980, 0.988, 1.0))
        }
    }

    /// Subtle darkened outline harmonizing with the note fill color.
    #[must_use]
    pub fn border_color(&self) -> Color {
        let c = self.sanitized().color;
        Color::new(
            (c.r * 0.80).clamp(0.0, 1.0),
            (c.g * 0.80).clamp(0.0, 1.0),
            (c.b * 0.80).clamp(0.0, 1.0),
            (c.a * 0.88).clamp(0.0, 1.0),
        )
    }

    /// Lighter underside color for the curled bottom-right corner flap.
    #[must_use]
    pub fn fold_flap_color(&self) -> Color {
        let c = self.sanitized().color;
        let lum = 0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b;
        if lum >= 0.25 {
            Color::new(
                (c.r + (1.0 - c.r) * 0.42).clamp(0.0, 1.0),
                (c.g + (1.0 - c.g) * 0.42).clamp(0.0, 1.0),
                (c.b + (1.0 - c.b) * 0.42).clamp(0.0, 1.0),
                c.a.clamp(0.0, 1.0),
            )
        } else {
            Color::new(
                (c.r + (1.0 - c.r) * 0.22).clamp(0.0, 1.0),
                (c.g + (1.0 - c.g) * 0.22).clamp(0.0, 1.0),
                (c.b + (1.0 - c.b) * 0.22).clamp(0.0, 1.0),
                c.a.clamp(0.0, 1.0),
            )
        }
    }

    /// Subtle shaded backing visible in the cut-off bottom-right triangle beneath the fold flap.
    #[must_use]
    pub fn fold_shadow_color(&self) -> Color {
        let c = self.sanitized().color;
        Color::new(
            (c.r * 0.68).clamp(0.0, 1.0),
            (c.g * 0.68).clamp(0.0, 1.0),
            (c.b * 0.68).clamp(0.0, 1.0),
            (c.a * 0.42).clamp(0.0, 1.0),
        )
    }

    /// Folded bottom-right corner leg size in page points for a card of `(card_w, card_h)`.
    #[must_use]
    pub fn corner_fold_size(card_w: f32, card_h: f32) -> f32 {
        let shortest = card_w.min(card_h);
        if shortest.is_finite() {
            (shortest * 0.14).clamp(14.0, 28.0)
        } else {
            22.0
        }
    }
}

/// A positioned block of page text entered from the keyboard.
pub const MAX_TEXT_SPANS: usize = 256;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TextAlignment {
    #[default]
    Left,
    Center,
    Right,
}

impl TextAlignment {
    pub const ALL: [Self; 3] = [Self::Left, Self::Center, Self::Right];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Left => "Left",
            Self::Center => "Center",
            Self::Right => "Right",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TextStyleAttr {
    Bold,
    Italic,
    Underline,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TextSpan {
    /// UTF-8 byte start offset in `TextItem::text`.
    pub start: usize,
    /// UTF-8 byte end offset (exclusive) in `TextItem::text`.
    pub end: usize,
    #[serde(default)]
    pub bold: bool,
    #[serde(default)]
    pub italic: bool,
    #[serde(default)]
    pub underline: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub highlight: Option<Color>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font: Option<TextFont>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_family: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<Color>,
}

impl TextSpan {
    /// Returns `true` when this span carries any style attribute other than `font_family`.
    #[inline]
    pub fn has_legacy_style(&self) -> bool {
        self.bold
            || self.italic
            || self.underline
            || self.highlight.is_some()
            || self.font.is_some()
            || self.size.is_some()
            || self.color.is_some()
    }

    #[inline]
    pub fn has_style(&self) -> bool {
        self.has_legacy_style() || self.font_family.is_some()
    }

    #[inline]
    pub fn same_style(&self, other: &Self) -> bool {
        let same_size = match (self.size, other.size) {
            (None, None) => true,
            (Some(a), Some(b)) => (a - b).abs() <= 1e-4,
            _ => false,
        };
        self.bold == other.bold
            && self.italic == other.italic
            && self.underline == other.underline
            && self.highlight == other.highlight
            && self.font == other.font
            && self.font_family == other.font_family
            && same_size
            && self.color == other.color
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListItemKind {
    Bullet,
    Checkbox { checked: bool },
}

#[derive(Clone, Debug, PartialEq)]
pub struct StyledTextRun {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub highlight: Option<Color>,
    pub font: Option<TextFont>,
    pub font_family: Option<String>,
    pub size: Option<f32>,
    pub color: Option<Color>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StyledWrappedLine {
    pub paragraph_index: usize,
    pub list_kind: Option<ListItemKind>,
    pub is_continuation: bool,
    pub runs: Vec<StyledTextRun>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TextItem {
    pub text: String,
    pub x: f64,
    pub y: f64,
    pub size: f32,
    /// Rotation in degrees around the text's top-left anchor.
    pub angle_degrees: f64,
    pub color: Color,
    pub font: TextFont,
    /// Optional installed system font family name overriding `font` when available on the device.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_family: Option<String>,
    /// Multiplier applied to font size to compute line height.
    pub line_spacing: f32,
    /// Extra spacing in page points added after each character.
    pub letter_spacing: f32,
    /// Optional user-defined wrap width in page points (`None` wraps at the page right margin).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_width: Option<f32>,
    /// Optional target URL attached to this text item (`https://...`, `http://...`, or `mailto:...`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link_url: Option<String>,
    /// Paragraph horizontal alignment (`Left`, `Center`, or `Right`).
    #[serde(default)]
    pub alignment: TextAlignment,
    /// Span-level rich formatting ranges over `text` UTF-8 byte offsets.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub spans: Vec<TextSpan>,
    /// Monotonic per-page creation draw order (`0` indicates legacy default layer order).
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub z_order: u64,
    /// Persistent page-local group membership (`0` means ungrouped).
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub group_id: u64,
    /// Optional sticky note card style (`None` renders ordinary borderless text).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sticky_note: Option<StickyNoteStyle>,
}

/// Font families available for page text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TextFont {
    #[default]
    Sans,
    Monospace,
}

impl TextFont {
    pub const ALL: &[Self] = &[Self::Sans, Self::Monospace];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Sans => "Sans",
            Self::Monospace => "Monospace",
        }
    }
}

/// Selected font choice combining built-in families and arbitrary installed system fonts.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TextFontChoice {
    BuiltIn(TextFont),
    System(String),
}

impl Default for TextFontChoice {
    fn default() -> Self {
        Self::BuiltIn(TextFont::Sans)
    }
}

impl TextFontChoice {
    /// Returns a sanitized copy, falling back to [`TextFont::Sans`] when a system family name
    /// is empty or invalid.
    #[must_use]
    pub fn sanitized(&self) -> Self {
        match self {
            Self::BuiltIn(font) => Self::BuiltIn(*font),
            Self::System(raw) => {
                sanitize_font_family_name(raw).map_or_else(Self::default, Self::System)
            }
        }
    }

    /// Returns `true` when this choice matches the default built-in sans font.
    #[must_use]
    pub const fn is_default(&self) -> bool {
        matches!(self, Self::BuiltIn(TextFont::Sans))
    }

    /// Human-readable display label shown in toolbars and pickers.
    #[must_use]
    pub fn label(&self) -> &str {
        match self {
            Self::BuiltIn(font) => font.label(),
            Self::System(name) => name.as_str(),
        }
    }

    /// Semantic built-in fallback used when a system font is unavailable or in PDF Type1 export.
    #[must_use]
    pub const fn fallback_builtin(&self) -> TextFont {
        match self {
            Self::BuiltIn(font) => *font,
            Self::System(_) => TextFont::Sans,
        }
    }

    /// Returns the system font family name when this choice selects an installed OS font.
    #[must_use]
    pub fn system_family(&self) -> Option<&str> {
        match self {
            Self::BuiltIn(_) => None,
            Self::System(name) => Some(name.as_str()),
        }
    }

    /// Resolves a `(TextFont, Option<&str>)` pair into a canonical [`TextFontChoice`].
    #[must_use]
    pub fn from_parts(font: TextFont, font_family: Option<&str>) -> Self {
        match font_family.and_then(sanitize_font_family_name) {
            Some(name) => Self::System(name),
            None => Self::BuiltIn(font),
        }
    }

    /// Returns the explicit font override carried by `span`, if any.
    #[must_use]
    pub fn from_span(span: &TextSpan) -> Option<Self> {
        if let Some(name) = span
            .font_family
            .as_deref()
            .and_then(sanitize_font_family_name)
        {
            Some(Self::System(name))
        } else {
            span.font.map(Self::BuiltIn)
        }
    }

    /// Case-insensitive comparison matching OS font family semantics.
    #[must_use]
    pub fn same_choice(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::BuiltIn(a), Self::BuiltIn(b)) => a == b,
            (Self::System(a), Self::System(b)) => a.eq_ignore_ascii_case(b),
            _ => false,
        }
    }
}

impl Default for TextItem {
    fn default() -> Self {
        Self {
            text: String::new(),
            x: 0.0,
            y: 0.0,
            size: 24.0,
            angle_degrees: 0.0,
            color: Color::BLACK,
            font: TextFont::Sans,
            font_family: None,
            line_spacing: DEFAULT_TEXT_LINE_SPACING,
            letter_spacing: DEFAULT_TEXT_LETTER_SPACING,
            max_width: None,
            link_url: None,
            alignment: TextAlignment::Left,
            spans: Vec::new(),
            z_order: 0,
            group_id: 0,
            sticky_note: None,
        }
    }
}

/// Byte range of a recognized hyperlink inside a [`TextItem::text`] string.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextUrlSpan {
    pub byte_start: usize,
    pub byte_end: usize,
    pub url: String,
}

fn is_valid_host_and_tld(candidate: &str) -> bool {
    let authority = candidate.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return false;
    }
    let host = if let Some((h, port)) = authority.rsplit_once(':') {
        if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
            return false;
        }
        h
    } else {
        authority
    };
    let labels: Vec<&str> = host.split('.').collect();
    if labels.len() < 2 {
        return false;
    }
    let valid_labels = labels.iter().all(|label| {
        !label.is_empty()
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    });
    let tld_ok = labels.last().is_some_and(|tld| {
        (2..=24).contains(&tld.len()) && tld.bytes().all(|b| b.is_ascii_alphabetic())
    });
    valid_labels && tld_ok
}

/// Development lifecycle stage derived from a SemVer version or tag.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReleaseStage {
    Alpha,
    Beta,
    Stable,
}

fn parse_semver_major_minor(core: &str) -> Option<(u64, u64)> {
    let mut parts = core.split('.');
    let major: u64 = parts.next()?.parse().ok()?;
    let minor: u64 = parts.next()?.parse().ok()?;
    let _patch: u64 = parts.next()?.parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor))
}

fn matches_stage_token(lower_pre: &str, keyword: &str) -> bool {
    lower_pre.split(['.', '-']).any(|seg| {
        let Some(rest) = seg.strip_prefix(keyword) else {
            return false;
        };
        rest.is_empty() || rest.bytes().all(|b| b.is_ascii_digit())
    })
}

fn explicit_prerelease_stage(pre: &str) -> Option<ReleaseStage> {
    let lower = pre.trim().to_ascii_lowercase();
    if matches_stage_token(&lower, "alpha") {
        Some(ReleaseStage::Alpha)
    } else if matches_stage_token(&lower, "beta") {
        Some(ReleaseStage::Beta)
    } else {
        None
    }
}

fn split_version_parts(raw: &str) -> Option<(&str, Option<&str>, Option<&str>)> {
    let clean = raw.trim().trim_start_matches(['v', 'V']);
    if clean.is_empty() || clean.len() > 128 {
        return None;
    }
    let (before_build, build_suffix) = match clean.split_once('+') {
        Some((before, build)) => (before, Some(build)),
        None => (clean, None),
    };
    let (core, pre) = match before_build.split_once('-') {
        Some((c, p)) => (c, Some(p).filter(|s| !s.trim().is_empty())),
        None => (before_build, None),
    };
    Some((core, pre, build_suffix))
}

/// Returns `true` when a version or tag carries a SemVer prerelease suffix
/// (such as `0.10.0-rc.2` or `0.10.1-dev`), distinguishing dev builds from public releases.
#[must_use]
pub fn is_dev_prerelease(raw: &str) -> bool {
    split_version_parts(raw).is_some_and(|(_, pre, _)| pre.is_some())
}

/// Resolves the [`ReleaseStage`] from a version or tag string (`<0.11.0` = Alpha,
/// `0.11.x..0.99.x` = Beta, `>=1.0.0` without prerelease = Stable).
#[must_use]
pub fn release_stage(raw: &str) -> ReleaseStage {
    let Some((core, pre, _)) = split_version_parts(raw) else {
        return ReleaseStage::Alpha;
    };
    if let Some(stage) = pre.and_then(explicit_prerelease_stage) {
        return stage;
    }
    let Some((major, minor)) = parse_semver_major_minor(core) else {
        return ReleaseStage::Alpha;
    };
    if major >= 1 {
        if pre.is_some() {
            ReleaseStage::Beta
        } else {
            ReleaseStage::Stable
        }
    } else if minor >= 11 {
        ReleaseStage::Beta
    } else {
        ReleaseStage::Alpha
    }
}

/// Formats the header stage label shown next to the PaperCraft wordmark (`"DEV PREVIEW"` /
/// `"DEV"` for dev/prerelease builds, `"ALPHA"` / `"BETA"` for public pre-1.0 releases, and
/// `None` for public `>= 1.0.0` stable releases).
#[must_use]
pub fn header_stage_badge_label(raw: &str, compact: bool) -> Option<&'static str> {
    if is_dev_prerelease(raw) {
        return Some(if compact { "DEV" } else { "DEV PREVIEW" });
    }
    match release_stage(raw) {
        ReleaseStage::Alpha => Some("ALPHA"),
        ReleaseStage::Beta => Some("BETA"),
        ReleaseStage::Stable => None,
    }
}

/// Plain-English tooltip for the header stage badge.
#[must_use]
pub fn header_stage_badge_tooltip(raw: &str) -> &'static str {
    if is_dev_prerelease(raw) {
        return "Development pre-release build — intended for testing only, not a public release.";
    }
    match release_stage(raw) {
        ReleaseStage::Alpha => {
            "Alpha preview — PaperCraft is in early active development ahead of Beta."
        }
        ReleaseStage::Beta => {
            "Beta release — core features are in place while polish continues ahead of 1.0."
        }
        ReleaseStage::Stable => "Stable release of PaperCraft.",
    }
}

/// Formats a user-visible version label (`<0.11.0` -> `vX.Y.Z-alpha`,
/// `0.11.x..0.99.x` -> `vX.Y.Z-beta`, `>=1.0.0` -> `vX.Y.Z`), preserving explicit
/// prerelease suffixes verbatim when present.
#[must_use]
pub fn format_release_version(raw: &str) -> String {
    let clean = raw.trim().trim_start_matches(['v', 'V']);
    let Some((core, pre, build_suffix)) = split_version_parts(clean) else {
        return "v0.0.0-alpha".to_string();
    };
    if pre.is_some() || clean.split_once('+').is_some_and(|(b, _)| b.contains('-')) {
        return format!("v{clean}");
    }
    let stage_suffix = match release_stage(clean) {
        ReleaseStage::Alpha => "-alpha",
        ReleaseStage::Beta => "-beta",
        ReleaseStage::Stable => "",
    };
    match build_suffix {
        Some(build) => format!("v{core}{stage_suffix}+{build}"),
        None => format!("v{core}{stage_suffix}"),
    }
}

/// Compatibility wrapper for [`format_release_version`].
#[must_use]
pub fn format_alpha_version(raw: &str) -> String {
    format_release_version(raw)
}

/// Validates and normalizes an external link URL (`http://`, `https://`, `mailto:`, `www.`, or bare domain).
pub fn sanitize_link_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.chars().count() > MAX_LINK_URL_CHARS
        || trimmed
            .chars()
            .any(|ch| ch.is_whitespace() || ch.is_control() || matches!(ch, '"' | '<' | '>'))
    {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    for blocked in ["javascript:", "data:", "vbscript:", "file:"] {
        if lower.starts_with(blocked) {
            return None;
        }
    }
    for scheme in ["https://", "http://"] {
        if lower.starts_with(scheme) {
            let rest = &trimmed[scheme.len()..];
            let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
            if authority.is_empty() {
                return None;
            }
            return Some(format!("{scheme}{rest}"));
        }
    }
    if lower.starts_with("mailto:") {
        let rest = &trimmed["mailto:".len()..];
        let (local, domain) = rest.split_once('@')?;
        if local.is_empty() || !is_valid_host_and_tld(domain) {
            return None;
        }
        return Some(format!("mailto:{rest}"));
    }
    if lower.starts_with("www.") && is_valid_host_and_tld(trimmed) {
        return Some(format!("https://{trimmed}"));
    }
    if (!trimmed.contains(':') || is_valid_host_and_tld(trimmed)) && is_valid_host_and_tld(trimmed)
    {
        return Some(format!("https://{trimmed}"));
    }
    None
}

fn trim_url_token(token: &str) -> (usize, usize) {
    let mut start = 0usize;
    let mut end = token.len();
    while let Some(ch) = token[start..end].chars().next() {
        if matches!(ch, '(' | '[' | '<' | '"' | '\'' | '‘' | '“') {
            start += ch.len_utf8();
        } else {
            break;
        }
    }
    while let Some(ch) = token[start..end].chars().next_back() {
        if matches!(
            ch,
            '.' | ',' | ';' | ':' | '!' | '?' | '"' | '\'' | '>' | ']' | '’' | '”'
        ) {
            end -= ch.len_utf8();
        } else if ch == ')' {
            let slice = &token[start..end];
            let opens = slice.bytes().filter(|&b| b == b'(').count();
            let closes = slice.bytes().filter(|&b| b == b')').count();
            if closes > opens {
                end -= 1;
            } else {
                break;
            }
        } else {
            break;
        }
    }
    (start, end)
}

/// Scans `text` for inline URLs and domains, returning byte spans and normalized target URLs.
pub fn find_text_url_spans(text: &str) -> Vec<TextUrlSpan> {
    let mut spans = Vec::new();
    let mut pos = 0usize;
    let bytes = text.as_bytes();
    while pos < bytes.len() {
        while pos < text.len() {
            let Some(ch) = text[pos..].chars().next() else {
                break;
            };
            if ch.is_whitespace() {
                pos += ch.len_utf8();
            } else {
                break;
            }
        }
        if pos >= text.len() {
            break;
        }
        let tok_start = pos;
        while pos < text.len() {
            let Some(ch) = text[pos..].chars().next() else {
                break;
            };
            if ch.is_whitespace() {
                break;
            }
            pos += ch.len_utf8();
        }
        let token = &text[tok_start..pos];
        let (rel_start, rel_end) = trim_url_token(token);
        if rel_start >= rel_end {
            continue;
        }
        let candidate = &token[rel_start..rel_end];
        let lower = candidate.to_ascii_lowercase();
        let looks_like_link = lower.starts_with("https://")
            || lower.starts_with("http://")
            || lower.starts_with("mailto:")
            || lower.starts_with("www.")
            || is_valid_host_and_tld(candidate);
        if looks_like_link && let Some(url) = sanitize_link_url(candidate) {
            spans.push(TextUrlSpan {
                byte_start: tok_start + rel_start,
                byte_end: tok_start + rel_end,
                url,
            });
        }
    }
    spans
}

fn snap_char_boundary(s: &str, idx: usize) -> usize {
    let mut i = idx.min(s.len());
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

fn merge_span_fields(dst: &mut TextSpan, src: &TextSpan) {
    dst.bold |= src.bold;
    dst.italic |= src.italic;
    dst.underline |= src.underline;
    if let Some(hl) = src.highlight {
        dst.highlight = Some(hl);
    }
    if let Some(ref family) = src.font_family {
        dst.font_family = Some(family.clone());
        dst.font = src.font;
    } else if let Some(font) = src.font {
        dst.font = Some(font);
        dst.font_family = None;
    }
    if let Some(size) = src.size {
        dst.size = Some(size);
    }
    if let Some(color) = src.color {
        dst.color = Some(color);
    }
}

/// Normalizes rich text spans against `text` so they are sorted, disjoint, char-boundary aligned,
/// non-empty, and capped to [`MAX_TEXT_SPANS`].
pub fn normalize_text_spans(text: &str, raw: &[TextSpan]) -> Vec<TextSpan> {
    if text.is_empty() || raw.is_empty() {
        return Vec::new();
    }
    let clean_raw: Vec<TextSpan> = raw
        .iter()
        .take(MAX_TEXT_SPANS.saturating_mul(2))
        .filter_map(|span| {
            let start = snap_char_boundary(text, span.start);
            let end = snap_char_boundary(text, span.end);
            let highlight = span.highlight.map(|c| c.sanitized()).filter(|c| c.a > 0.0);
            let size = span
                .size
                .filter(|s| s.is_finite())
                .map(|s| s.clamp(MIN_TEXT_SIZE, MAX_TEXT_SIZE));
            let color = span.color.map(|c| c.sanitized());
            let clean = TextSpan {
                start,
                end,
                bold: span.bold,
                italic: span.italic,
                underline: span.underline,
                highlight,
                font: span.font,
                font_family: span
                    .font_family
                    .as_deref()
                    .and_then(sanitize_font_family_name),
                size,
                color,
            };
            (start < end && clean.has_style()).then_some(clean)
        })
        .collect();
    if clean_raw.is_empty() {
        return Vec::new();
    }

    let mut cuts: Vec<usize> = Vec::with_capacity(clean_raw.len() * 2);
    for span in &clean_raw {
        cuts.push(span.start);
        cuts.push(span.end);
    }
    cuts.sort_unstable();
    cuts.dedup();

    let mut out: Vec<TextSpan> = Vec::new();
    for pair in cuts.windows(2) {
        let a = pair[0];
        let b = pair[1];
        if a >= b {
            continue;
        }
        let mut merged = TextSpan {
            start: a,
            end: b,
            ..TextSpan::default()
        };
        for span in &clean_raw {
            if span.start <= a && span.end >= b {
                merge_span_fields(&mut merged, span);
            }
        }
        if !merged.has_style() {
            continue;
        }
        if let Some(prev) = out.last_mut()
            && prev.end == merged.start
            && prev.same_style(&merged)
        {
            prev.end = merged.end;
        } else {
            out.push(merged);
            if out.len() >= MAX_TEXT_SPANS {
                break;
            }
        }
    }
    out
}

/// Parses an optional bullet (`- `, `* `, `• `) or checkbox (`[ ] `, `[x] `) prefix on a line.
pub fn parse_list_line_prefix(line: &str) -> (Option<ListItemKind>, usize) {
    if let Some(_rest) = line.strip_prefix("[ ] ") {
        return (Some(ListItemKind::Checkbox { checked: false }), 4);
    }
    if line.starts_with("[x] ") || line.starts_with("[X] ") {
        return (Some(ListItemKind::Checkbox { checked: true }), 4);
    }
    if line.starts_with("- ") || line.starts_with("* ") {
        return (Some(ListItemKind::Bullet), 2);
    }
    if line.starts_with("• ") {
        return (Some(ListItemKind::Bullet), "• ".len());
    }
    (None, 0)
}

impl TextItem {
    /// Removes hostile control characters and bounds the stored text and geometry.
    pub fn sanitized(&self) -> Self {
        let text: String = self
            .text
            .chars()
            .filter(|ch| !ch.is_control() || matches!(ch, '\n' | '\t'))
            .take(MAX_TEXT_CHARS)
            .collect();
        let spans = normalize_text_spans(&text, &self.spans);
        Self {
            text,
            x: if self.x.is_finite() {
                self.x.clamp(-1e6, 1e6)
            } else {
                0.0
            },
            y: if self.y.is_finite() {
                self.y.clamp(-1e6, 1e6)
            } else {
                0.0
            },
            size: if self.size.is_finite() {
                self.size.clamp(MIN_TEXT_SIZE, MAX_TEXT_SIZE)
            } else {
                24.0
            },
            angle_degrees: if self.angle_degrees.is_finite() {
                (self.angle_degrees + 180.0).rem_euclid(360.0) - 180.0
            } else {
                0.0
            },
            color: self.color.sanitized(),
            font: self.font,
            font_family: self
                .font_family
                .as_deref()
                .and_then(sanitize_font_family_name),
            line_spacing: if self.line_spacing.is_finite() {
                self.line_spacing.clamp(0.8, 3.0)
            } else {
                DEFAULT_TEXT_LINE_SPACING
            },
            letter_spacing: if self.letter_spacing.is_finite() {
                self.letter_spacing.clamp(-4.0, 32.0)
            } else {
                DEFAULT_TEXT_LETTER_SPACING
            },
            max_width: {
                let min_w = if self.sticky_note.is_some() {
                    MIN_STICKY_NOTE_WIDTH
                } else {
                    MIN_TEXT_BOX_WIDTH
                };
                self.max_width
                    .filter(|w| w.is_finite())
                    .map(|w| w.clamp(min_w, MAX_TEXT_BOX_WIDTH))
            },
            link_url: self.link_url.as_deref().and_then(sanitize_link_url),
            alignment: self.alignment,
            spans,
            z_order: self.z_order,
            group_id: self.group_id,
            sticky_note: self.sticky_note.as_ref().map(StickyNoteStyle::sanitized),
        }
    }

    /// Queries the active style attributes across `range_start..range_end` (all bytes covered).
    pub fn style_active_across(
        &self,
        range_start: usize,
        range_end: usize,
    ) -> (bool, bool, bool, Option<Color>) {
        let s = snap_char_boundary(&self.text, range_start);
        let e = snap_char_boundary(&self.text, range_end);
        if s >= e {
            return (false, false, false, None);
        }
        let spans = normalize_text_spans(&self.text, &self.spans);
        let mut bold_cov = 0usize;
        let mut italic_cov = 0usize;
        let mut underline_cov = 0usize;
        let mut hl: Option<Color> = None;
        for span in &spans {
            let ov_a = span.start.max(s);
            let ov_b = span.end.min(e);
            if ov_a >= ov_b {
                continue;
            }
            let len = ov_b - ov_a;
            if span.bold {
                bold_cov += len;
            }
            if span.italic {
                italic_cov += len;
            }
            if span.underline {
                underline_cov += len;
            }
            if hl.is_none() {
                hl = span.highlight;
            }
        }
        let target_len = e - s;
        (
            bold_cov == target_len,
            italic_cov == target_len,
            underline_cov == target_len,
            hl,
        )
    }

    fn mutate_spans_in_range(
        &mut self,
        range_start: usize,
        range_end: usize,
        mut apply: impl FnMut(&mut TextSpan),
    ) -> bool {
        let s = snap_char_boundary(&self.text, range_start);
        let e = snap_char_boundary(&self.text, range_end);
        if s >= e {
            return false;
        }
        let base = normalize_text_spans(&self.text, &self.spans);
        let mut updated: Vec<TextSpan> = Vec::new();
        let mut cuts = vec![s, e];
        for sp in &base {
            cuts.push(sp.start);
            cuts.push(sp.end);
        }
        cuts.sort_unstable();
        cuts.dedup();
        for win in cuts.windows(2) {
            let (a, b) = (win[0], win[1]);
            if a >= b {
                continue;
            }
            let mut seg = TextSpan {
                start: a,
                end: b,
                ..TextSpan::default()
            };
            for sp in &base {
                if sp.start <= a && sp.end >= b {
                    merge_span_fields(&mut seg, sp);
                }
            }
            if a >= s && b <= e {
                apply(&mut seg);
            }
            if seg.has_style() {
                updated.push(seg);
            }
        }
        self.spans = normalize_text_spans(&self.text, &updated);
        true
    }

    fn uniform_attr_across<T: Copy>(
        &self,
        range_start: usize,
        range_end: usize,
        default_val: T,
        extract: impl Fn(&TextSpan) -> Option<T>,
        same: impl Fn(T, T) -> bool,
    ) -> Option<T> {
        let s = snap_char_boundary(&self.text, range_start);
        let e = snap_char_boundary(&self.text, range_end);
        if s >= e {
            return Some(default_val);
        }
        let spans = normalize_text_spans(&self.text, &self.spans);
        let mut cursor = s;
        let mut resolved: Option<T> = None;
        for sp in &spans {
            if sp.end <= s || sp.start >= e {
                continue;
            }
            let ov_a = sp.start.max(s);
            let ov_b = sp.end.min(e);
            if ov_a > cursor {
                match resolved {
                    None => resolved = Some(default_val),
                    Some(prev) if !same(prev, default_val) => return None,
                    _ => {}
                }
            }
            let val = extract(sp).unwrap_or(default_val);
            match resolved {
                None => resolved = Some(val),
                Some(prev) if !same(prev, val) => return None,
                _ => {}
            }
            cursor = ov_b;
        }
        if cursor < e {
            match resolved {
                None => resolved = Some(default_val),
                Some(prev) if !same(prev, default_val) => return None,
                _ => {}
            }
        }
        resolved
    }

    /// Returns the base font choice configured on this text box.
    #[must_use]
    pub fn resolved_font(&self) -> TextFontChoice {
        TextFontChoice::from_parts(self.font, self.font_family.as_deref())
    }

    /// Queries the active font choice across `range_start..range_end`, or `None` if mixed.
    pub fn effective_font_choice_across(
        &self,
        range_start: usize,
        range_end: usize,
    ) -> Option<TextFontChoice> {
        let default_choice = self.resolved_font();
        let s = snap_char_boundary(&self.text, range_start);
        let e = snap_char_boundary(&self.text, range_end);
        if s >= e {
            return Some(default_choice);
        }
        let spans = normalize_text_spans(&self.text, &self.spans);
        let mut cursor = s;
        let mut resolved: Option<TextFontChoice> = None;
        for sp in &spans {
            if sp.end <= s || sp.start >= e {
                continue;
            }
            let ov_a = sp.start.max(s);
            let ov_b = sp.end.min(e);
            if ov_a > cursor {
                match &resolved {
                    None => resolved = Some(default_choice.clone()),
                    Some(prev) if !prev.same_choice(&default_choice) => return None,
                    _ => {}
                }
            }
            let val = TextFontChoice::from_span(sp).unwrap_or_else(|| default_choice.clone());
            match &resolved {
                None => resolved = Some(val),
                Some(prev) if !prev.same_choice(&val) => return None,
                _ => {}
            }
            cursor = ov_b;
        }
        if cursor < e {
            match &resolved {
                None => resolved = Some(default_choice),
                Some(prev) if !prev.same_choice(&default_choice) => return None,
                _ => {}
            }
        }
        resolved
    }

    /// Queries the active font across `range_start..range_end`, or `None` if mixed.
    pub fn effective_font_across(&self, range_start: usize, range_end: usize) -> Option<TextFont> {
        self.uniform_attr_across(
            range_start,
            range_end,
            self.font,
            |sp| sp.font,
            |a, b| a == b,
        )
    }

    /// Queries the active size across `range_start..range_end`, or `None` if mixed.
    pub fn effective_size_across(&self, range_start: usize, range_end: usize) -> Option<f32> {
        let base_size = if self.size.is_finite() {
            self.size.clamp(MIN_TEXT_SIZE, MAX_TEXT_SIZE)
        } else {
            24.0
        };
        self.uniform_attr_across(
            range_start,
            range_end,
            base_size,
            |sp| sp.size,
            |a, b| (a - b).abs() <= 0.05,
        )
    }

    /// Queries the active color across `range_start..range_end`, or `None` if mixed.
    pub fn effective_color_across(&self, range_start: usize, range_end: usize) -> Option<Color> {
        self.uniform_attr_across(
            range_start,
            range_end,
            self.color.sanitized(),
            |sp| sp.color,
            |a, b| a == b,
        )
    }

    /// Toggles `attr` on `range_start..range_end` (`0..self.text.len()` if inverted/empty range given by caller).
    pub fn toggle_span_style(
        &mut self,
        range_start: usize,
        range_end: usize,
        attr: TextStyleAttr,
    ) -> bool {
        let s = snap_char_boundary(&self.text, range_start);
        let e = snap_char_boundary(&self.text, range_end);
        if s >= e {
            return false;
        }
        let (all_b, all_i, all_u, _) = self.style_active_across(s, e);
        let currently_on = match attr {
            TextStyleAttr::Bold => all_b,
            TextStyleAttr::Italic => all_i,
            TextStyleAttr::Underline => all_u,
        };
        let target_on = !currently_on;
        self.mutate_spans_in_range(s, e, |seg| match attr {
            TextStyleAttr::Bold => seg.bold = target_on,
            TextStyleAttr::Italic => seg.italic = target_on,
            TextStyleAttr::Underline => seg.underline = target_on,
        })
    }

    /// Sets or clears a highlight background color on `range_start..range_end`.
    pub fn set_span_highlight(
        &mut self,
        range_start: usize,
        range_end: usize,
        highlight: Option<Color>,
    ) -> bool {
        let clean_hl = highlight.map(|c| c.sanitized()).filter(|c| c.a > 0.0);
        self.mutate_spans_in_range(range_start, range_end, |seg| {
            seg.highlight = clean_hl;
        })
    }

    /// Sets or clears a font family override on `range_start..range_end`.
    pub fn set_span_font(
        &mut self,
        range_start: usize,
        range_end: usize,
        font: Option<TextFont>,
    ) -> bool {
        self.mutate_spans_in_range(range_start, range_end, |seg| {
            seg.font = font;
            seg.font_family = None;
        })
    }

    /// Sets or clears a built-in or system font choice override on `range_start..range_end`.
    pub fn set_span_font_choice(
        &mut self,
        range_start: usize,
        range_end: usize,
        choice: Option<TextFontChoice>,
    ) -> bool {
        let clean_choice = match choice {
            Some(TextFontChoice::System(name)) => {
                sanitize_font_family_name(&name).map(TextFontChoice::System)
            }
            other => other,
        };
        self.mutate_spans_in_range(range_start, range_end, |seg| match &clean_choice {
            Some(TextFontChoice::System(name)) => {
                seg.font = None;
                seg.font_family = Some(name.clone());
            }
            Some(TextFontChoice::BuiltIn(font)) => {
                seg.font = Some(*font);
                seg.font_family = None;
            }
            None => {
                seg.font = None;
                seg.font_family = None;
            }
        })
    }

    /// Sets `font_family` on `range_start..range_end` without altering existing `font` fallback tags.
    pub fn set_span_font_family_only(
        &mut self,
        range_start: usize,
        range_end: usize,
        family: String,
    ) -> bool {
        let Some(clean) = sanitize_font_family_name(&family) else {
            return false;
        };
        self.mutate_spans_in_range(range_start, range_end, |seg| {
            seg.font_family = Some(clean.clone());
        })
    }

    /// Sets or clears a font size override on `range_start..range_end`.
    pub fn set_span_size(
        &mut self,
        range_start: usize,
        range_end: usize,
        size: Option<f32>,
    ) -> bool {
        let clean_size = size
            .filter(|s| s.is_finite())
            .map(|s| s.clamp(MIN_TEXT_SIZE, MAX_TEXT_SIZE));
        self.mutate_spans_in_range(range_start, range_end, |seg| {
            seg.size = clean_size;
        })
    }

    /// Sets or clears a foreground color override on `range_start..range_end`.
    pub fn set_span_color(
        &mut self,
        range_start: usize,
        range_end: usize,
        color: Option<Color>,
    ) -> bool {
        let clean_color = color.map(|c| c.sanitized());
        self.mutate_spans_in_range(range_start, range_end, |seg| {
            seg.color = clean_color;
        })
    }

    /// Adjusts [`Self::spans`] byte offsets after editing `old_text` into `new_text`.
    pub fn adjust_spans_for_edit(&mut self, old_text: &str, new_text: &str) {
        if self.spans.is_empty() || old_text == new_text {
            self.spans = normalize_text_spans(new_text, &self.spans);
            return;
        }
        let mut prefix = 0usize;
        for (a, b) in old_text.chars().zip(new_text.chars()) {
            if a == b {
                prefix += a.len_utf8();
            } else {
                break;
            }
        }
        let old_rem = &old_text[prefix..];
        let new_rem = &new_text[prefix..];
        let mut suffix = 0usize;
        for (a, b) in old_rem.chars().rev().zip(new_rem.chars().rev()) {
            if a == b {
                suffix += a.len_utf8();
            } else {
                break;
            }
        }
        let old_end = old_text.len().saturating_sub(suffix);
        let new_end = new_text.len().saturating_sub(suffix);
        let delta = new_end as isize - old_end as isize;

        let mut adjusted = Vec::with_capacity(self.spans.len());
        for mut span in self.spans.drain(..) {
            if span.end <= prefix {
                adjusted.push(span);
            } else if span.start >= old_end {
                span.start = (span.start as isize + delta).max(0) as usize;
                span.end = (span.end as isize + delta).max(0) as usize;
                if span.start < span.end {
                    adjusted.push(span);
                }
            } else {
                let is_pure_insert_inside = prefix == old_end;
                if is_pure_insert_inside && span.start <= prefix && prefix <= span.end {
                    span.end = (span.end as isize + delta).max(0) as usize;
                } else {
                    if span.start > prefix {
                        span.start = new_end;
                    }
                    if span.end >= old_end {
                        span.end = (span.end as isize + delta).max(0) as usize;
                    } else {
                        span.end = span.end.min(prefix);
                    }
                }
                if span.start < span.end {
                    adjusted.push(span);
                }
            }
        }
        self.spans = normalize_text_spans(new_text, &adjusted);
    }

    /// Toggles `[ ] ` <-> `[x] ` on `paragraph_index`. Returns `true` if toggled.
    pub fn toggle_checkbox_at_paragraph(&mut self, paragraph_index: usize) -> bool {
        let mut line_start = 0usize;
        for (idx, part) in self.text.split('\n').enumerate() {
            if idx == paragraph_index {
                let replacement = if part.starts_with("[ ] ") {
                    Some("[x] ")
                } else if part.starts_with("[x] ") || part.starts_with("[X] ") {
                    Some("[ ] ")
                } else {
                    None
                };
                if let Some(new_prefix) = replacement {
                    let mut next = String::with_capacity(self.text.len());
                    next.push_str(&self.text[..line_start]);
                    next.push_str(new_prefix);
                    next.push_str(&self.text[line_start + 4..]);
                    self.text = next;
                    return true;
                }
                return false;
            }
            line_start += part.len() + 1;
        }
        false
    }

    /// Toggles bullet or checkbox list formatting across paragraphs intersecting `range_start..range_end`.
    pub fn toggle_list_in_range(
        &mut self,
        range_start: usize,
        range_end: usize,
        want_checkbox: bool,
    ) -> bool {
        let old_text = self.text.clone();
        let target_prefix = if want_checkbox { "[ ] " } else { "- " };
        let s = range_start.min(old_text.len());
        let e = range_end.min(old_text.len()).max(s);

        let lines: Vec<&str> = if old_text.is_empty() {
            vec![""]
        } else {
            old_text.split('\n').collect()
        };
        let mut cursor = 0usize;
        let mut selected_indices = Vec::new();
        for (idx, line) in lines.iter().enumerate() {
            let line_end = cursor + line.len();
            if e >= cursor && s <= line_end {
                selected_indices.push(idx);
            }
            cursor = line_end + 1;
        }
        if selected_indices.is_empty() {
            selected_indices.push(0);
        }

        let all_already_target = selected_indices.iter().all(|&idx| {
            let (kind, _) = parse_list_line_prefix(lines[idx]);
            matches!(
                (want_checkbox, kind),
                (true, Some(ListItemKind::Checkbox { .. })) | (false, Some(ListItemKind::Bullet))
            )
        });

        let mut rebuilt_lines = Vec::with_capacity(lines.len());
        for (idx, line) in lines.iter().enumerate() {
            if selected_indices.contains(&idx) {
                let (_, prefix_bytes) = parse_list_line_prefix(line);
                let body = &line[prefix_bytes..];
                if all_already_target {
                    rebuilt_lines.push(body.to_string());
                } else {
                    rebuilt_lines.push(format!("{target_prefix}{body}"));
                }
            } else {
                rebuilt_lines.push((*line).to_string());
            }
        }
        let next_text = rebuilt_lines.join("\n");
        if next_text == old_text {
            return false;
        }
        self.text = next_text.clone();
        self.adjust_spans_for_edit(&old_text, &next_text);
        *self = self.sanitized();
        true
    }

    /// Returns recognized inline URL spans in [`Self::text`], falling back to the whole text span
    /// when an explicit [`Self::link_url`] is attached without inline URLs.
    pub fn resolved_links(&self) -> Vec<TextUrlSpan> {
        let spans = find_text_url_spans(&self.text);
        if !spans.is_empty() {
            return spans;
        }
        if !self.text.is_empty()
            && let Some(url) = self.link_url.as_deref().and_then(sanitize_link_url)
        {
            return vec![TextUrlSpan {
                byte_start: 0,
                byte_end: self.text.len(),
                url,
            }];
        }
        Vec::new()
    }

    /// Returns the explicit [`Self::link_url`] if valid, or the first inline URL found in [`Self::text`].
    pub fn primary_link_url(&self) -> Option<String> {
        self.link_url
            .as_deref()
            .and_then(sanitize_link_url)
            .or_else(|| {
                find_text_url_spans(&self.text)
                    .into_iter()
                    .next()
                    .map(|span| span.url)
            })
    }

    /// Returns `true` when this text item renders inside a sticky note card.
    #[must_use]
    pub fn is_sticky_note(&self) -> bool {
        self.sticky_note.is_some()
    }

    /// Returns inner text padding in page points (`0.0` for plain text items).
    #[must_use]
    pub fn sticky_note_padding(&self) -> f32 {
        if self.sticky_note.is_some() {
            STICKY_NOTE_PADDING
        } else {
            0.0
        }
    }

    /// Outer card width in page points when styled as a sticky note.
    #[must_use]
    pub fn sticky_note_card_width(&self) -> f32 {
        match self.max_width {
            Some(width) if width.is_finite() => {
                width.clamp(MIN_STICKY_NOTE_WIDTH, MAX_TEXT_BOX_WIDTH)
            }
            _ => DEFAULT_STICKY_NOTE_WIDTH,
        }
    }

    /// Returns `(card_width, card_height, padding)` in page points for sticky note rendering.
    ///
    /// For plain text items, returns `(self.effective_max_width(page_width), content_height_page, 0.0)`.
    #[must_use]
    pub fn sticky_note_box_metrics(
        &self,
        page_width: u32,
        content_height_page: f32,
    ) -> (f32, f32, f32) {
        let Some(ref sticky) = self.sticky_note else {
            return (
                self.effective_max_width(page_width),
                content_height_page.max(0.0),
                0.0,
            );
        };
        let clean = sticky.sanitized();
        let card_w = self.sticky_note_card_width();
        let safe_content_h = if content_height_page.is_finite() {
            content_height_page.max(0.0)
        } else {
            0.0
        };
        let card_h = clean
            .min_height
            .max(safe_content_h + STICKY_NOTE_PADDING * 2.0);
        (card_w, card_h, STICKY_NOTE_PADDING)
    }

    /// Returns the horizontal wrap width in page points for a page of `page_width`.
    pub fn effective_max_width(&self, page_width: u32) -> f32 {
        if self.sticky_note.is_some() {
            let card_w = self.sticky_note_card_width();
            return (card_w - STICKY_NOTE_PADDING * 2.0).max(MIN_TEXT_BOX_WIDTH);
        }
        match self.max_width {
            Some(width) if width.is_finite() => width.clamp(MIN_TEXT_BOX_WIDTH, MAX_TEXT_BOX_WIDTH),
            _ => text_max_page_width(page_width, self.x),
        }
    }
}

/// Computes the maximum horizontal text width from `x` to the page's right margin.
///
/// When `x` sits beyond the right edge of the sheet, returns a sensible default wrap
/// column width instead of collapsing to the minimum text box width.
pub fn text_max_page_width(page_width: u32, x: f64) -> f32 {
    let width = f64::from(page_width);
    if !x.is_finite() {
        return (width - TEXT_PAGE_RIGHT_MARGIN_PT).max(16.0) as f32;
    }
    if x >= width {
        return (width - TEXT_PAGE_RIGHT_MARGIN_PT).clamp(f64::from(MIN_TEXT_BOX_WIDTH), 360.0)
            as f32;
    }
    let safe_x = x.clamp(0.0, width);
    (width - safe_x - TEXT_PAGE_RIGHT_MARGIN_PT).max(16.0) as f32
}

struct WrapLineState {
    lines: Vec<String>,
    current: String,
    current_w: f32,
    limit: f32,
}

impl WrapLineState {
    fn push_word(&mut self, word: &str, word_w: f32, measure_char: &mut impl FnMut(char) -> f32) {
        if word.is_empty() {
            return;
        }
        if !self.current.is_empty() && self.current_w + word_w > self.limit {
            self.lines.push(std::mem::take(&mut self.current));
            self.current_w = 0.0;
        }
        for ch in word.chars() {
            let cw = measure_char(ch).max(0.0);
            if !self.current.is_empty() && self.current_w + cw > self.limit {
                self.lines.push(std::mem::take(&mut self.current));
                self.current_w = 0.0;
            }
            self.current.push(ch);
            self.current_w += cw;
        }
    }
}

/// Splits `text` into wrapped lines bounded by `max_width` using `measure_char` widths.
pub fn wrap_text_lines(
    text: &str,
    max_width: f32,
    mut measure_char: impl FnMut(char) -> f32,
) -> Vec<String> {
    let limit = if max_width.is_finite() {
        max_width.max(1.0)
    } else {
        f32::MAX
    };
    let mut state = WrapLineState {
        lines: Vec::new(),
        current: String::new(),
        current_w: 0.0,
        limit,
    };
    for raw_line in text.split('\n') {
        if raw_line.is_empty() {
            state.lines.push(String::new());
            continue;
        }
        let mut word = String::new();
        let mut word_w = 0.0_f32;
        for ch in raw_line.chars() {
            if ch.is_whitespace() {
                state.push_word(&word, word_w, &mut measure_char);
                word.clear();
                word_w = 0.0;
                let cw = measure_char(ch).max(0.0);
                if !state.current.is_empty() && state.current_w + cw > state.limit {
                    state.lines.push(std::mem::take(&mut state.current));
                    state.current_w = 0.0;
                } else {
                    state.current.push(ch);
                    state.current_w += cw;
                }
            } else {
                word.push(ch);
                word_w += measure_char(ch).max(0.0);
            }
        }
        state.push_word(&word, word_w, &mut measure_char);
        state.lines.push(std::mem::take(&mut state.current));
        state.current_w = 0.0;
    }
    if state.lines.is_empty() {
        state.lines.push(String::new());
    }
    state.lines
}

fn font_spec_at_byte<'a>(
    spans: &'a [TextSpan],
    byte_idx: usize,
    base_font: TextFont,
    base_font_family: Option<&'a str>,
    base_size: f32,
) -> (TextFont, Option<&'a str>, f32) {
    let mut font = base_font;
    let mut font_family = base_font_family;
    let mut size = base_size;
    for sp in spans {
        if sp.start <= byte_idx && byte_idx < sp.end {
            if let Some(ref family) = sp.font_family {
                font_family = Some(family.as_str());
                if let Some(f) = sp.font {
                    font = f;
                }
            } else if let Some(f) = sp.font {
                font = f;
                font_family = None;
            }
            if let Some(s) = sp.size {
                size = s;
            }
        }
    }
    (font, font_family, size)
}

struct WrapLineCursor<'a> {
    body_start_global: usize,
    body: &'a str,
    effective_w: f32,
    spans: &'a [TextSpan],
    base_font: TextFont,
    base_font_family: Option<&'a str>,
    base_size: f32,
    lines: Vec<(usize, usize)>,
    c_start: usize,
    c_end: usize,
    c_w: f32,
}

type FontCharMeasure<'a> = dyn FnMut(char, TextFont, Option<&str>, f32) -> f32 + 'a;

fn flush_wrap_token(
    tok_s: usize,
    tok_e: usize,
    tok_w: f32,
    is_ws: bool,
    cur: &mut WrapLineCursor<'_>,
    measure: &mut FontCharMeasure<'_>,
) {
    if tok_s >= tok_e {
        return;
    }
    if is_ws {
        if cur.c_start == cur.c_end || cur.c_w + tok_w <= cur.effective_w {
            if cur.c_start == cur.c_end {
                cur.c_start = tok_s;
            }
            cur.c_end = tok_e;
            cur.c_w += tok_w;
        } else {
            cur.lines.push((cur.c_start, cur.c_end));
            cur.c_start = tok_s;
            cur.c_end = tok_e;
            cur.c_w = tok_w;
        }
        return;
    }
    if cur.c_w > 0.0 && cur.c_w + tok_w <= cur.effective_w {
        cur.c_end = tok_e;
        cur.c_w += tok_w;
        return;
    }
    if cur.c_w > 0.0 && tok_w <= cur.effective_w {
        cur.lines.push((cur.c_start, cur.c_end));
        cur.c_start = tok_s;
        cur.c_end = tok_e;
        cur.c_w = tok_w;
        return;
    }
    if cur.c_w > 0.0 {
        cur.lines.push((cur.c_start, cur.c_end));
        cur.c_start = tok_s;
        cur.c_end = tok_s;
        cur.c_w = 0.0;
    }
    let local_s = tok_s - cur.body_start_global;
    let local_e = tok_e - cur.body_start_global;
    for (rel_idx, ch) in cur.body[local_s..local_e].char_indices() {
        let g_idx = tok_s + rel_idx;
        let (ch_font, ch_family, ch_size) = font_spec_at_byte(
            cur.spans,
            g_idx,
            cur.base_font,
            cur.base_font_family,
            cur.base_size,
        );
        let cw = measure(ch, ch_font, ch_family, ch_size).max(0.0);
        if cur.c_w > 0.0 && cur.c_w + cw > cur.effective_w {
            cur.lines.push((cur.c_start, cur.c_end));
            cur.c_start = g_idx;
            cur.c_w = 0.0;
        }
        if cur.c_start == cur.c_end && cur.c_w == 0.0 {
            cur.c_start = g_idx;
        }
        cur.c_end = g_idx + ch.len_utf8();
        cur.c_w += cw;
    }
}

/// Breaks `item.text` into wrapped lines while preserving list markers and slicing [`TextItem::spans`]
/// into styled runs, passing each character's effective [`TextFont`], optional system font family,
/// and size to `measure_char`.
pub fn wrap_styled_text_lines_with_font(
    item: &TextItem,
    max_width: f32,
    mut measure_char: impl FnMut(char, TextFont, Option<&str>, f32) -> f32,
) -> Vec<StyledWrappedLine> {
    let clean = item.sanitized();
    let max_w = if max_width.is_finite() {
        max_width.max(16.0)
    } else {
        400.0
    };
    let spans = normalize_text_spans(&clean.text, &clean.spans);
    let gutter_w = (clean.size * 1.15).max(14.0);
    let mut out = Vec::new();
    let mut raw_offset = 0usize;

    for (paragraph_index, raw_line) in clean.text.split('\n').enumerate() {
        let (list_kind, prefix_bytes) = parse_list_line_prefix(raw_line);
        let body_start_global = raw_offset + prefix_bytes;
        let body = &raw_line[prefix_bytes..];
        let effective_w = if list_kind.is_some() {
            (max_w - gutter_w).max(24.0)
        } else {
            max_w
        };

        let mut cur = WrapLineCursor {
            body_start_global,
            body,
            effective_w,
            spans: &spans,
            base_font: clean.font,
            base_font_family: clean.font_family.as_deref(),
            base_size: clean.size,
            lines: Vec::new(),
            c_start: body_start_global,
            c_end: body_start_global,
            c_w: 0.0,
        };
        let mut token_start: Option<usize> = None;
        let mut token_is_ws = false;
        let mut token_w = 0.0_f32;

        for (rel_idx, ch) in body.char_indices() {
            let g_idx = body_start_global + rel_idx;
            let (ch_font, ch_family, ch_size) = font_spec_at_byte(
                &spans,
                g_idx,
                clean.font,
                clean.font_family.as_deref(),
                clean.size,
            );
            let cw = measure_char(ch, ch_font, ch_family, ch_size).max(0.0);
            let is_ws = ch.is_whitespace();
            match token_start {
                None => {
                    token_start = Some(g_idx);
                    token_is_ws = is_ws;
                    token_w = cw;
                }
                Some(_ts) if token_is_ws == is_ws => {
                    token_w += cw;
                }
                Some(ts) => {
                    flush_wrap_token(ts, g_idx, token_w, token_is_ws, &mut cur, &mut measure_char);
                    token_start = Some(g_idx);
                    token_is_ws = is_ws;
                    token_w = cw;
                }
            }
        }
        if let Some(ts) = token_start {
            flush_wrap_token(
                ts,
                body_start_global + body.len(),
                token_w,
                token_is_ws,
                &mut cur,
                &mut measure_char,
            );
        }
        cur.lines.push((cur.c_start, cur.c_end));

        for (wrap_idx, (seg_start, seg_end)) in cur.lines.into_iter().enumerate() {
            let runs = slice_styled_runs(&clean.text, &spans, seg_start, seg_end);
            out.push(StyledWrappedLine {
                paragraph_index,
                list_kind: if wrap_idx == 0 { list_kind } else { None },
                is_continuation: wrap_idx > 0 && list_kind.is_some(),
                runs,
            });
        }
        raw_offset += raw_line.len() + 1;
    }

    if out.is_empty() {
        out.push(StyledWrappedLine {
            paragraph_index: 0,
            list_kind: None,
            is_continuation: false,
            runs: Vec::new(),
        });
    }
    out
}

/// Breaks `item.text` into wrapped lines while preserving list markers and slicing [`TextItem::spans`]
/// into styled runs, passing each character's effective [`TextFont`] and size to `measure_char`.
pub fn wrap_styled_text_lines_with(
    item: &TextItem,
    max_width: f32,
    mut measure_char: impl FnMut(char, TextFont, f32) -> f32,
) -> Vec<StyledWrappedLine> {
    wrap_styled_text_lines_with_font(item, max_width, |ch, font, _, size| {
        measure_char(ch, font, size)
    })
}

/// Breaks `item.text` into wrapped lines while preserving list markers and slicing [`TextItem::spans`]
/// into styled runs for consistent rendering across Canvas, PNG, SVG, and PDF.
pub fn wrap_styled_text_lines(
    item: &TextItem,
    max_width: f32,
    mut measure_char: impl FnMut(char) -> f32,
) -> Vec<StyledWrappedLine> {
    wrap_styled_text_lines_with(item, max_width, |ch, _, _| measure_char(ch))
}

fn slice_styled_runs(
    full_text: &str,
    spans: &[TextSpan],
    seg_start: usize,
    seg_end: usize,
) -> Vec<StyledTextRun> {
    if seg_start >= seg_end {
        return Vec::new();
    }
    let mut cuts = vec![seg_start, seg_end];
    for sp in spans {
        if sp.end <= seg_start || sp.start >= seg_end {
            continue;
        }
        cuts.push(sp.start.clamp(seg_start, seg_end));
        cuts.push(sp.end.clamp(seg_start, seg_end));
    }
    cuts.sort_unstable();
    cuts.dedup();

    let mut runs = Vec::new();
    for win in cuts.windows(2) {
        let (a, b) = (win[0], win[1]);
        if a >= b {
            continue;
        }
        let mut bold = false;
        let mut italic = false;
        let mut underline = false;
        let mut highlight = None;
        let mut font = None;
        let mut font_family: Option<String> = None;
        let mut size = None;
        let mut color = None;
        for sp in spans {
            if sp.start <= a && sp.end >= b {
                bold |= sp.bold;
                italic |= sp.italic;
                underline |= sp.underline;
                if let Some(hl) = sp.highlight {
                    highlight = Some(hl);
                }
                if let Some(ref family) = sp.font_family {
                    font_family = Some(family.clone());
                    font = sp.font;
                } else if let Some(f) = sp.font {
                    font = Some(f);
                    font_family = None;
                }
                if let Some(sz) = sp.size {
                    size = Some(sz);
                }
                if let Some(c) = sp.color {
                    color = Some(c);
                }
            }
        }
        runs.push(StyledTextRun {
            text: full_text[a..b].to_string(),
            bold,
            italic,
            underline,
            highlight,
            font,
            font_family,
            size,
            color,
        });
    }
    runs
}

/// Maximum number of Unicode scalar values stored in one text item.
pub const MAX_TEXT_CHARS: usize = 4096;
/// Maximum number of text items accepted on one page.
pub const MAX_PAGE_TEXT_ITEMS: usize = 512;
/// Maximum combined number of Unicode scalar values accepted on one page.
pub const MAX_PAGE_TEXT_CHARS: usize = 16_384;

/// Outline shape tools available on the page canvas.
pub const MAX_POLYGON_VERTICES: usize = 64;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ShapeKind {
    Line,
    #[default]
    Rectangle,
    Ellipse,
    Triangle,
    Arrow,
    Polygon,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ShapeLineStyle {
    #[default]
    Solid,
    Dashed,
    Dotted,
}

impl ShapeLineStyle {
    pub const ALL: [Self; 3] = [Self::Solid, Self::Dashed, Self::Dotted];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Solid => "Solid",
            Self::Dashed => "Dashed",
            Self::Dotted => "Dotted",
        }
    }

    /// Returns `(dash_len, gap_len)` in page points for stroked outlines, or `None` for solid.
    pub fn dash_pattern(self, width: f32) -> Option<(f32, f32)> {
        let w = if width.is_finite() {
            width.clamp(0.5, 40.0)
        } else {
            2.0
        };
        match self {
            Self::Solid => None,
            Self::Dashed => Some(((w * 4.0).max(8.0), (w * 2.8).max(6.0))),
            Self::Dotted => Some(((w * 1.1).max(2.0), (w * 2.2).max(4.5))),
        }
    }
}

impl ShapeKind {
    pub const ALL: &[Self] = &[
        Self::Line,
        Self::Rectangle,
        Self::Ellipse,
        Self::Triangle,
        Self::Arrow,
        Self::Polygon,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Line => "Line",
            Self::Rectangle => "Rectangle",
            Self::Ellipse => "Ellipse",
            Self::Triangle => "Triangle",
            Self::Arrow => "Arrow",
            Self::Polygon => "Polygon",
        }
    }
}

/// A positioned geometric outline stored on a notebook page.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GeometricShape {
    pub kind: ShapeKind,
    pub x1: f64,
    pub y1: f64,
    pub x2: f64,
    pub y2: f64,
    /// Rotation in degrees around the center of the shape's bounding box.
    pub angle_degrees: f64,
    /// Corner rounding radius in page points for polygons that support curves.
    pub curve: f64,
    pub color: Color,
    pub width: f32,
    /// Optional fill tint (`Some(color)` fills closed shapes before stroking the border).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fill_color: Option<Color>,
    /// Outline stroke pattern (`Solid`, `Dashed`, or `Dotted`).
    #[serde(default)]
    pub line_style: ShapeLineStyle,
    /// Vertices in page coordinates for `ShapeKind::Polygon` prior to `angle_degrees` rotation.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub points: Vec<Point>,
    /// When `true` on `ShapeKind::Polygon`, keeps start/end endpoints unjoined and rounds only interior corners.
    #[serde(default, skip_serializing_if = "is_false")]
    pub open: bool,
    /// When `true`, renders in the isolated highlighter band behind ink, text, and foreground shapes.
    #[serde(default, skip_serializing_if = "is_false")]
    pub is_highlighter: bool,
    /// Monotonic per-page creation draw order (`0` indicates legacy default layer order).
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub z_order: u64,
    /// Persistent page-local group membership (`0` means ungrouped).
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub group_id: u64,
}

impl Default for GeometricShape {
    fn default() -> Self {
        Self {
            kind: ShapeKind::default(),
            x1: 0.0,
            y1: 0.0,
            x2: 1.0,
            y2: 1.0,
            angle_degrees: 0.0,
            curve: 0.0,
            color: Color::BLACK,
            width: 2.0,
            fill_color: None,
            line_style: ShapeLineStyle::Solid,
            points: Vec::new(),
            open: false,
            is_highlighter: false,
            z_order: 0,
            group_id: 0,
        }
    }
}

impl GeometricShape {
    /// Default subtle corner rounding (in page points) for newly created straight-edged shapes.
    pub const DEFAULT_SOFT_CORNER_CURVE: f64 = 6.0;

    pub fn sanitized(&self) -> Self {
        let clean_coord = |value: f64| {
            if value.is_finite() {
                value.clamp(-1e6, 1e6)
            } else {
                0.0
            }
        };
        let points: Vec<Point> = if self.kind == ShapeKind::Polygon {
            self.points
                .iter()
                .take(MAX_POLYGON_VERTICES)
                .map(|p| Point::new(clean_coord(p.x), clean_coord(p.y)))
                .collect()
        } else {
            Vec::new()
        };
        let open = self.kind == ShapeKind::Polygon && self.open && points.len() >= 2;
        let (x1, y1, x2, y2) = if self.kind == ShapeKind::Polygon
            && (points.len() >= 3 || (open && points.len() >= 2))
        {
            let mut min_x = f64::INFINITY;
            let mut min_y = f64::INFINITY;
            let mut max_x = f64::NEG_INFINITY;
            let mut max_y = f64::NEG_INFINITY;
            for p in &points {
                min_x = min_x.min(p.x);
                min_y = min_y.min(p.y);
                max_x = max_x.max(p.x);
                max_y = max_y.max(p.y);
            }
            (min_x, min_y, max_x, max_y)
        } else {
            (
                clean_coord(self.x1),
                clean_coord(self.y1),
                clean_coord(self.x2),
                clean_coord(self.y2),
            )
        };
        Self {
            kind: self.kind,
            x1,
            y1,
            x2,
            y2,
            angle_degrees: if self.angle_degrees.is_finite() {
                (self.angle_degrees + 180.0).rem_euclid(360.0) - 180.0
            } else {
                0.0
            },
            curve: if self.curve.is_finite() {
                self.curve.clamp(0.0, 256.0)
            } else {
                0.0
            },
            color: self.color.sanitized(),
            width: if self.width.is_finite() {
                self.width.clamp(0.5, 64.0)
            } else {
                2.0
            },
            fill_color: self.fill_color.map(|c| c.sanitized()).filter(|c| c.a > 0.0),
            line_style: self.line_style,
            points,
            open,
            is_highlighter: self.is_highlighter,
            z_order: self.z_order,
            group_id: self.group_id,
        }
    }

    /// Returns a flattened outline and whether it should be closed.
    /// Use `path_segments` when drawing shapes with separate subpaths, such as arrows.
    pub fn path_points(&self) -> (Vec<Point>, bool) {
        let shape = self.sanitized();
        let segments = shape.path_segments();
        if shape.kind == ShapeKind::Arrow {
            if let (Some((shaft, _)), Some((head, _))) = (segments.first(), segments.get(1))
                && let (Some(start), Some(tip), Some(left), Some(right)) =
                    (shaft.first(), head.get(1), head.first(), head.get(2))
            {
                return (vec![*start, *tip, *left, *tip, *right], false);
            }
            return (Vec::new(), false);
        }
        segments.into_iter().next().unwrap_or_default()
    }

    /// Returns separate outline paths, keeping arrow shafts and heads from sharing a sharp join.
    pub fn path_segments(&self) -> Vec<(Vec<Point>, bool)> {
        let shape = self.sanitized();
        let start = Point::new(shape.x1, shape.y1);
        let end = Point::new(shape.x2, shape.y2);
        let left = shape.x1.min(shape.x2);
        let right = shape.x1.max(shape.x2);
        let top = shape.y1.min(shape.y2);
        let bottom = shape.y1.max(shape.y2);

        let mut segments = match shape.kind {
            ShapeKind::Line => vec![(vec![start, end], false)],
            ShapeKind::Rectangle => vec![(
                round_polyline_corners(
                    vec![
                        Point::new(left, top),
                        Point::new(right, top),
                        Point::new(right, bottom),
                        Point::new(left, bottom),
                    ],
                    shape.curve,
                    true,
                ),
                true,
            )],
            ShapeKind::Ellipse => {
                let center_x = (left + right) * 0.5;
                let center_y = (top + bottom) * 0.5;
                let radius_x = (right - left) * 0.5;
                let radius_y = (bottom - top) * 0.5;
                let radius = radius_x.max(radius_y).max(1.0);
                let count = ((std::f64::consts::PI * (radius / 0.25).sqrt()).ceil() as usize)
                    .clamp(48, 360);
                let points = (0..count)
                    .map(|idx| {
                        let angle = std::f64::consts::TAU * idx as f64 / count as f64;
                        Point::new(
                            center_x + radius_x * angle.cos(),
                            center_y + radius_y * angle.sin(),
                        )
                    })
                    .collect();
                vec![(points, true)]
            }
            ShapeKind::Triangle => vec![(
                round_polyline_corners(
                    vec![
                        Point::new((left + right) * 0.5, top),
                        Point::new(right, bottom),
                        Point::new(left, bottom),
                    ],
                    shape.curve,
                    true,
                ),
                true,
            )],
            ShapeKind::Arrow => {
                let dx = end.x - start.x;
                let dy = end.y - start.y;
                let length = dx.hypot(dy);
                if length <= 1e-6 {
                    return vec![(vec![start, end], false)];
                }
                let unit_x = dx / length;
                let unit_y = dy / length;
                let head = (length * 0.22)
                    .max(f64::from(shape.width) * 2.5)
                    .min(length * 0.6);
                let half_width = head * 0.48;
                let base_x = end.x - unit_x * head;
                let base_y = end.y - unit_y * head;
                let left_head =
                    Point::new(base_x - unit_y * half_width, base_y + unit_x * half_width);
                let right_head =
                    Point::new(base_x + unit_y * half_width, base_y - unit_x * half_width);
                vec![
                    (vec![start, end], false),
                    (vec![left_head, end, right_head], false),
                ]
            }
            ShapeKind::Polygon => {
                let raw_pts = if shape.points.len() >= 3 || (shape.open && shape.points.len() >= 2)
                {
                    shape.points.clone()
                } else {
                    let cx = (left + right) * 0.5;
                    let cy = (top + bottom) * 0.5;
                    let rx = ((right - left) * 0.5).max(1.0);
                    let ry = ((bottom - top) * 0.5).max(1.0);
                    (0..5)
                        .map(|i| {
                            let angle = -std::f64::consts::FRAC_PI_2
                                + std::f64::consts::TAU * (i as f64 / 5.0);
                            Point::new(cx + rx * angle.cos(), cy + ry * angle.sin())
                        })
                        .collect()
                };
                let closed = !shape.open;
                vec![(round_polyline_corners(raw_pts, shape.curve, closed), closed)]
            }
        };

        if shape.angle_degrees.abs() > f64::EPSILON {
            let center = Point::new((left + right) * 0.5, (top + bottom) * 0.5);
            let angle = shape.angle_degrees.to_radians();
            let (sin, cos) = angle.sin_cos();
            for (points, _) in &mut segments {
                for point in points {
                    let dx = point.x - center.x;
                    let dy = point.y - center.y;
                    *point = Point::new(
                        center.x + dx * cos - dy * sin,
                        center.y + dx * sin + dy * cos,
                    );
                }
            }
        }
        segments
    }

    pub fn is_closed(&self) -> bool {
        match self.kind {
            ShapeKind::Rectangle | ShapeKind::Ellipse | ShapeKind::Triangle => true,
            ShapeKind::Polygon => !self.open,
            ShapeKind::Line | ShapeKind::Arrow => false,
        }
    }
}

fn round_polyline_corners(points: Vec<Point>, radius: f64, closed: bool) -> Vec<Point> {
    if points.len() < 3 || !radius.is_finite() || radius <= 0.0 {
        return points;
    }
    let n = points.len();
    let max_samples = ((radius.min(256.0) * 0.5).ceil() as usize).clamp(8, 20);
    let mut rounded = Vec::with_capacity(n * (max_samples + 1));
    let push_unique = |out: &mut Vec<Point>, pt: Point| {
        if out
            .last()
            .is_none_or(|prev: &Point| (prev.x - pt.x).hypot(prev.y - pt.y) > 2e-3)
        {
            out.push(pt);
        }
    };
    if !closed {
        push_unique(&mut rounded, points[0]);
    }
    let start_idx = usize::from(!closed);
    let end_idx = if closed { n } else { n - 1 };
    for idx in start_idx..end_idx {
        let previous = points[(idx + n - 1) % n];
        let corner = points[idx];
        let next = points[(idx + 1) % n];
        let to_previous = Point::new(previous.x - corner.x, previous.y - corner.y);
        let to_next = Point::new(next.x - corner.x, next.y - corner.y);
        let previous_length = to_previous.x.hypot(to_previous.y);
        let next_length = to_next.x.hypot(to_next.y);
        if previous_length <= f64::EPSILON || next_length <= f64::EPSILON {
            continue;
        }
        let corner_radius = radius.min(previous_length * 0.5).min(next_length * 0.5);
        if corner_radius <= 1e-2 {
            push_unique(&mut rounded, corner);
            continue;
        }
        let samples = ((corner_radius * 0.5).ceil() as usize).clamp(8, 20);
        let entry = Point::new(
            corner.x + to_previous.x / previous_length * corner_radius,
            corner.y + to_previous.y / previous_length * corner_radius,
        );
        let exit = Point::new(
            corner.x + to_next.x / next_length * corner_radius,
            corner.y + to_next.y / next_length * corner_radius,
        );
        for step in 0..=samples {
            let t = step as f64 / samples as f64;
            let inverse = 1.0 - t;
            let pt = Point::new(
                inverse * inverse * entry.x + 2.0 * inverse * t * corner.x + t * t * exit.x,
                inverse * inverse * entry.y + 2.0 * inverse * t * corner.y + t * t * exit.y,
            );
            push_unique(&mut rounded, pt);
        }
    }
    if !closed {
        push_unique(&mut rounded, points[n - 1]);
    } else if rounded.len() >= 3
        && rounded
            .first()
            .zip(rounded.last())
            .is_some_and(|(a, b)| (a.x - b.x).hypot(a.y - b.y) <= 2e-3)
    {
        rounded.pop();
    }
    let min_len = if closed { 3 } else { 2 };
    if rounded.len() < min_len {
        points
    } else {
        rounded
    }
}

/// Maximum number of geometric shapes accepted on one page.
pub const MAX_PAGE_SHAPES: usize = 512;

/// Maximum number of raster images accepted on one page.
pub const MAX_PAGE_IMAGES: usize = 128;
/// Maximum PNG payload size for a single placed page image (16 MiB).
pub const MAX_IMAGE_PNG_BYTES: usize = 16 * 1024 * 1024;
/// Maximum SVG markup payload size for a single placed page SVG item (16 MiB).
pub const MAX_IMAGE_SVG_BYTES: usize = 16 * 1024 * 1024;
/// Maximum UTF-8 character count stored in an equation's LaTeX source.
pub const MAX_MATH_LATEX_CHARS: usize = 4096;
/// Maximum combined PNG payload size for all images on a single page (64 MiB).
pub const MAX_PAGE_IMAGE_BYTES: usize = 64 * 1024 * 1024;
/// Maximum stored pixel dimension (width or height) for a placed page image.
pub const MAX_IMAGE_PIXEL_DIM: u32 = 4096;

/// Encodes arbitrary bytes into standard Base64 without line breaks.
pub fn base64_encode_bytes(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3).saturating_mul(4));
    for chunk in bytes.chunks(3) {
        let a = chunk.first().copied().unwrap_or(0);
        let b = chunk.get(1).copied().unwrap_or(0);
        let c = chunk.get(2).copied().unwrap_or(0);
        let n = (u32::from(a) << 16) | (u32::from(b) << 8) | u32::from(c);
        out.push(char::from(TABLE[((n >> 18) & 0x3f) as usize]));
        out.push(char::from(TABLE[((n >> 12) & 0x3f) as usize]));
        if chunk.len() > 1 {
            out.push(char::from(TABLE[((n >> 6) & 0x3f) as usize]));
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(char::from(TABLE[(n & 0x3f) as usize]));
        } else {
            out.push('=');
        }
    }
    out
}

fn base64_val(byte: u8) -> Option<u8> {
    match byte {
        b'A'..=b'Z' => Some(byte - b'A'),
        b'a'..=b'z' => Some(byte - b'a' + 26),
        b'0'..=b'9' => Some(byte - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

/// Decodes a Base64 string into raw bytes, rejecting malformed encodings and payloads
/// exceeding [`MAX_IMAGE_PNG_BYTES`].
pub fn base64_decode_bytes(raw: &str) -> Result<Vec<u8>, String> {
    base64_decode_bytes_inner(raw, Some(MAX_IMAGE_PNG_BYTES))
}

/// Decodes a Base64 string into raw bytes without an arbitrary payload size cap.
pub fn base64_decode_bytes_unbounded(raw: &str) -> Result<Vec<u8>, String> {
    base64_decode_bytes_inner(raw, None)
}

/// Decodes a Base64 string into raw bytes, rejecting malformed encodings and payloads
/// exceeding `max_decoded_bytes`.
pub fn base64_decode_bytes_with_limit(
    raw: &str,
    max_decoded_bytes: usize,
) -> Result<Vec<u8>, String> {
    base64_decode_bytes_inner(raw, Some(max_decoded_bytes))
}

fn base64_decode_bytes_inner(
    raw: &str,
    max_decoded_bytes: Option<usize>,
) -> Result<Vec<u8>, String> {
    let max_b64_chars = max_decoded_bytes.map(|limit| limit.div_ceil(3).saturating_mul(4));
    let mut clean = Vec::with_capacity(raw.len().min(65_536));
    for byte in raw.bytes() {
        if byte.is_ascii_whitespace() {
            continue;
        }
        if max_b64_chars.is_some_and(|limit| clean.len() >= limit) {
            return Err("base64 payload exceeds maximum size limit".to_string());
        }
        clean.push(byte);
    }
    if clean.is_empty() {
        return Ok(Vec::new());
    }
    if !clean.len().is_multiple_of(4) {
        return Err("invalid base64 length".to_string());
    }
    let mut out = Vec::with_capacity((clean.len() / 4).saturating_mul(3));
    let (chunks, _) = clean.as_chunks::<4>();
    let total_chunks = chunks.len();
    for (idx, chunk) in chunks.iter().enumerate() {
        let a = base64_val(chunk[0]).ok_or_else(|| "invalid base64 character".to_string())?;
        let b = base64_val(chunk[1]).ok_or_else(|| "invalid base64 character".to_string())?;
        let is_last = idx + 1 == total_chunks;
        let pad_c = chunk[2] == b'=';
        let pad_d = chunk[3] == b'=';
        if (pad_c || pad_d) && !is_last {
            return Err("unexpected base64 padding before end of input".to_string());
        }
        if pad_c && !pad_d {
            return Err("malformed base64 padding".to_string());
        }
        out.push((a << 2) | (b >> 4));
        if !pad_c {
            let c = base64_val(chunk[2]).ok_or_else(|| "invalid base64 character".to_string())?;
            out.push((b << 4) | (c >> 2));
            if !pad_d {
                let d =
                    base64_val(chunk[3]).ok_or_else(|| "invalid base64 character".to_string())?;
                out.push((c << 6) | d);
            }
        }
        if max_decoded_bytes.is_some_and(|limit| out.len() > limit) {
            return Err("decoded base64 payload exceeds maximum size limit".to_string());
        }
    }
    Ok(out)
}

fn serialize_arc_base64<S>(bytes: &Arc<Vec<u8>>, serializer: S) -> Result<S::Ok, S::Error>
where
    S: serde::Serializer,
{
    let encoded = base64_encode_bytes(bytes.as_slice());
    serializer.serialize_str(&encoded)
}

fn deserialize_arc_base64<'de, D>(
    deserializer: D,
    max_bytes: usize,
    limit_err: &'static str,
) -> Result<Arc<Vec<u8>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let encoded = String::deserialize(deserializer)?;
    let decoded =
        base64_decode_bytes_with_limit(&encoded, max_bytes).map_err(serde::de::Error::custom)?;
    if decoded.len() > max_bytes {
        return Err(serde::de::Error::custom(limit_err));
    }
    Ok(Arc::new(decoded))
}

fn arc_bytes_is_empty(bytes: &Arc<Vec<u8>>) -> bool {
    bytes.is_empty()
}

mod arc_base64_bytes {
    use super::{MAX_IMAGE_PNG_BYTES, deserialize_arc_base64, serialize_arc_base64};
    use serde::{Deserializer, Serializer};
    use std::sync::Arc;

    pub fn serialize<S>(bytes: &Arc<Vec<u8>>, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serialize_arc_base64(bytes, serializer)
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<Arc<Vec<u8>>, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserialize_arc_base64(
            deserializer,
            MAX_IMAGE_PNG_BYTES,
            "image PNG payload exceeds maximum limit",
        )
    }
}

mod arc_svg_base64_bytes {
    use super::{MAX_IMAGE_SVG_BYTES, deserialize_arc_base64, serialize_arc_base64};
    use serde::{Deserializer, Serializer};
    use std::sync::Arc;

    pub fn serialize<S>(bytes: &Arc<Vec<u8>>, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serialize_arc_base64(bytes, serializer)
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<Arc<Vec<u8>>, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserialize_arc_base64(
            deserializer,
            MAX_IMAGE_SVG_BYTES,
            "image SVG payload exceeds maximum limit",
        )
    }
}

/// Maximum display name length for an embedded PDF attachment.
pub const MAX_PDF_NAME_CHARS: usize = 128;

mod arc_pdf_base64_bytes {
    use super::{base64_decode_bytes_unbounded, serialize_arc_base64};
    use serde::{Deserialize, Deserializer, Serializer};
    use std::sync::Arc;

    pub fn serialize<S>(bytes: &Arc<Vec<u8>>, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serialize_arc_base64(bytes, serializer)
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<Arc<Vec<u8>>, D::Error>
    where
        D: Deserializer<'de>,
    {
        let encoded = String::deserialize(deserializer)?;
        let decoded = base64_decode_bytes_unbounded(&encoded).map_err(serde::de::Error::custom)?;
        Ok(Arc::new(decoded))
    }
}

/// Returns `true` when `bytes` begins with a PDF `%PDF-` header within the standard 1 KiB preamble.
#[must_use]
pub fn looks_like_pdf_bytes(bytes: &[u8]) -> bool {
    let head = &bytes[..bytes.len().min(1024)];
    head.windows(5).any(|w| w == b"%PDF-")
}

/// Sanitizes an embedded PDF filename.
#[must_use]
pub fn sanitize_pdf_name(raw: &str) -> String {
    let cleaned: String = raw
        .trim()
        .chars()
        .filter(|ch| !ch.is_control())
        .take(MAX_PDF_NAME_CHARS)
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        "Imported.pdf".to_string()
    } else {
        trimmed.to_string()
    }
}

/// Source PDF payload stored once on a [`Document`] and shared across annotated pages.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct EmbeddedPdf {
    pub name: String,
    #[serde(with = "arc_pdf_base64_bytes")]
    pub bytes: Arc<Vec<u8>>,
}

impl EmbeddedPdf {
    /// Clamps display name and drops empty or non-PDF payloads.
    #[must_use]
    pub fn sanitized(&self) -> Self {
        let valid = !self.bytes.is_empty() && looks_like_pdf_bytes(&self.bytes);
        Self {
            name: sanitize_pdf_name(&self.name),
            bytes: if valid {
                Arc::clone(&self.bytes)
            } else {
                Arc::new(Vec::new())
            },
        }
    }
}

/// Links a [`NotebookPage`] to a specific 0-based page of an [`EmbeddedPdf`] on the parent [`Document`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PdfPageBackdrop {
    /// Index into [`Document::pdf_documents`].
    pub pdf_index: usize,
    /// 0-based page index inside that PDF.
    pub page_index: usize,
}

fn default_math_display_mode() -> bool {
    true
}

/// Engine-agnostic LaTeX math equation source metadata stored alongside its rendered SVG.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MathEquation {
    /// Raw LaTeX mathematical expression source.
    pub latex: String,
    /// Primary foreground color applied when rendering the equation.
    pub color: Color,
    /// Whether typeset in display style (`true`) or compact inline style (`false`).
    #[serde(default = "default_math_display_mode")]
    pub display_mode: bool,
}

impl Default for MathEquation {
    fn default() -> Self {
        Self {
            latex: String::new(),
            color: Color::BLACK,
            display_mode: true,
        }
    }
}

impl MathEquation {
    /// Strips disallowed control characters, bounds `latex` length, and sanitizes `color`.
    #[must_use]
    pub fn sanitized(&self) -> Self {
        let latex: String = self
            .latex
            .chars()
            .filter(|ch| !ch.is_control() || matches!(ch, '\n' | '\t'))
            .take(MAX_MATH_LATEX_CHARS)
            .collect();
        Self {
            latex,
            color: self.color.sanitized(),
            display_mode: self.display_mode,
        }
    }
}

/// A positioned, resizable, rotatable image or vector SVG item stored on a notebook page.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PageImage {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    /// Rotation in degrees around the center of the image's bounding box.
    pub angle_degrees: f64,
    pub pixel_width: u32,
    pub pixel_height: u32,
    #[serde(
        default,
        skip_serializing_if = "arc_bytes_is_empty",
        with = "arc_base64_bytes"
    )]
    pub png_bytes: Arc<Vec<u8>>,
    /// Original UTF-8 SVG vector markup bytes when imported or pasted as SVG.
    /// When non-empty, rendering and SVG/PDF export use this SVG structure directly.
    #[serde(
        default,
        skip_serializing_if = "arc_bytes_is_empty",
        with = "arc_svg_base64_bytes"
    )]
    pub svg_bytes: Arc<Vec<u8>>,
    /// Optional engine-agnostic LaTeX math metadata when this vector item represents an equation.
    /// The decoupled rendered vector output lives in `svg_bytes`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub math: Option<MathEquation>,
    /// Monotonic per-page creation draw order (`0` indicates legacy default layer order).
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub z_order: u64,
    /// Persistent page-local group membership (`0` means ungrouped).
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub group_id: u64,
}

impl Default for PageImage {
    fn default() -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            width: 120.0,
            height: 120.0,
            angle_degrees: 0.0,
            pixel_width: 1,
            pixel_height: 1,
            png_bytes: Arc::new(Vec::new()),
            svg_bytes: Arc::new(Vec::new()),
            math: None,
            z_order: 0,
            group_id: 0,
        }
    }
}

impl PageImage {
    /// Returns `true` when this item carries preserved vector SVG markup.
    #[must_use]
    pub fn is_svg(&self) -> bool {
        !self.svg_bytes.is_empty()
    }

    /// Returns `true` when this item represents a LaTeX math equation.
    #[must_use]
    pub fn is_math(&self) -> bool {
        self.math
            .as_ref()
            .is_some_and(|m| !m.latex.trim().is_empty())
    }

    /// Returns the equation metadata when this item represents a LaTeX math equation.
    #[must_use]
    pub fn math_equation(&self) -> Option<&MathEquation> {
        self.math.as_ref().filter(|m| !m.latex.trim().is_empty())
    }

    /// Returns `true` when this item carries either raster PNG bytes or SVG vector markup.
    #[must_use]
    pub fn has_payload(&self) -> bool {
        !self.png_bytes.is_empty() || !self.svg_bytes.is_empty()
    }

    /// Returns the combined stored payload byte length (`png_bytes + svg_bytes`).
    #[must_use]
    pub fn payload_byte_len(&self) -> usize {
        self.png_bytes.len().saturating_add(self.svg_bytes.len())
    }

    /// Clamps coordinates, dimensions, rotation, and image/SVG payload bounds.
    pub fn sanitized(&self) -> Self {
        let clean_pos = |value: f64| {
            if value.is_finite() {
                value.clamp(-1e6, 1e6)
            } else {
                0.0
            }
        };
        let clean_dim = |value: f64| {
            if value.is_finite() {
                value.clamp(8.0, 8192.0)
            } else {
                120.0
            }
        };
        Self {
            x: clean_pos(self.x),
            y: clean_pos(self.y),
            width: clean_dim(self.width),
            height: clean_dim(self.height),
            angle_degrees: if self.angle_degrees.is_finite() {
                (self.angle_degrees + 180.0).rem_euclid(360.0) - 180.0
            } else {
                0.0
            },
            pixel_width: self.pixel_width.clamp(1, MAX_IMAGE_PIXEL_DIM),
            pixel_height: self.pixel_height.clamp(1, MAX_IMAGE_PIXEL_DIM),
            png_bytes: if self.png_bytes.len() > MAX_IMAGE_PNG_BYTES {
                Arc::new(Vec::new())
            } else {
                Arc::clone(&self.png_bytes)
            },
            svg_bytes: if self.svg_bytes.len() > MAX_IMAGE_SVG_BYTES {
                Arc::new(Vec::new())
            } else {
                Arc::clone(&self.svg_bytes)
            },
            math: self
                .math
                .as_ref()
                .map(MathEquation::sanitized)
                .filter(|m| !m.latex.trim().is_empty()),
            z_order: self.z_order,
            group_id: self.group_id,
        }
    }

    /// Returns the rotation pivot center of this image in page coordinates.
    pub fn center(&self) -> Point {
        let clean = self.sanitized();
        Point::new(clean.x + clean.width * 0.5, clean.y + clean.height * 0.5)
    }

    /// Returns the four corners `[top_left, top_right, bottom_right, bottom_left]`
    /// in page coordinates after applying `angle_degrees` around [`Self::center`].
    pub fn corners(&self) -> [Point; 4] {
        let clean = self.sanitized();
        let cx = clean.x + clean.width * 0.5;
        let cy = clean.y + clean.height * 0.5;
        let hw = clean.width * 0.5;
        let hh = clean.height * 0.5;
        let (sin, cos) = clean.angle_degrees.to_radians().sin_cos();
        let rotate =
            |lx: f64, ly: f64| Point::new(cx + lx * cos - ly * sin, cy + lx * sin + ly * cos);
        [
            rotate(-hw, -hh),
            rotate(hw, -hh),
            rotate(hw, hh),
            rotate(-hw, hh),
        ]
    }

    /// Returns the axis-aligned bounding box enclosing the rotated image corners.
    pub fn bounds(&self) -> Rect {
        Rect::from_point_iter(self.corners())
    }
}

/// Page ruling templates.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PaperTemplate {
    Blank,
    #[default]
    RuledNarrow,
    RuledWide,
    Grid,
    Dotted,
    Cornell,
    Isometric,
    MusicStaff,
    WeeklyPlanner,
    MonthlyPlanner,
    Checklist,
    RuledPlain,
    EngineeringGrid,
    CrossGrid,
    MeetingNotes,
    CornellGrid,
    TwoColumn,
    HandwritingGuide,
    CharacterGrid,
    DailyPlanner,
    HabitTracker,
    PriorityMatrix,
    KanbanBoard,
    HexGrid,
    GuitarTab,
    Storyboard,
    CoordinateGrid,
}

impl PaperTemplate {
    pub const ALL: &[Self] = &[
        Self::RuledNarrow,
        Self::RuledWide,
        Self::RuledPlain,
        Self::Grid,
        Self::EngineeringGrid,
        Self::Dotted,
        Self::CrossGrid,
        Self::Cornell,
        Self::CornellGrid,
        Self::MeetingNotes,
        Self::TwoColumn,
        Self::HandwritingGuide,
        Self::CharacterGrid,
        Self::Isometric,
        Self::HexGrid,
        Self::CoordinateGrid,
        Self::MusicStaff,
        Self::GuitarTab,
        Self::Storyboard,
        Self::DailyPlanner,
        Self::WeeklyPlanner,
        Self::MonthlyPlanner,
        Self::HabitTracker,
        Self::PriorityMatrix,
        Self::KanbanBoard,
        Self::Checklist,
        Self::Blank,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Blank => "Blank",
            Self::RuledNarrow => "Ruled (Narrow)",
            Self::RuledWide => "Ruled (Wide)",
            Self::Grid => "Grid",
            Self::Dotted => "Dotted",
            Self::Cornell => "Cornell",
            Self::Isometric => "Isometric Grid",
            Self::MusicStaff => "Music Staff",
            Self::WeeklyPlanner => "Weekly Planner",
            Self::MonthlyPlanner => "Monthly Planner",
            Self::Checklist => "Checklist",
            Self::RuledPlain => "Ruled (No Margin)",
            Self::EngineeringGrid => "Engineering Grid",
            Self::CrossGrid => "Cross Grid",
            Self::MeetingNotes => "Meeting Notes",
            Self::CornellGrid => "Cornell Grid",
            Self::TwoColumn => "Two-Column Notes",
            Self::HandwritingGuide => "Handwriting Guide",
            Self::CharacterGrid => "Character Grid",
            Self::DailyPlanner => "Daily Planner",
            Self::HabitTracker => "Habit Tracker",
            Self::PriorityMatrix => "Priority Matrix",
            Self::KanbanBoard => "Kanban Board",
            Self::HexGrid => "Hexagonal Grid",
            Self::GuitarTab => "Guitar Tab",
            Self::Storyboard => "Storyboard",
            Self::CoordinateGrid => "Coordinate Axes",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Blank => "Unruled open canvas for freeform sketching and mind maps.",
            Self::RuledNarrow => {
                "Compact horizontal ruling with left margin line for everyday notes."
            }
            Self::RuledWide => "Generous line spacing for larger handwriting and lecture notes.",
            Self::Grid => "Square engineering grid for math, tables, and technical diagrams.",
            Self::Dotted => "Subtle dot matrix that guides alignment without visual clutter.",
            Self::Cornell => "Structured cue column, main notes area, and bottom summary section.",
            Self::Isometric => {
                "Equilateral 60-degree isometric grid for 3D sketching and technical layouts."
            }
            Self::MusicStaff => {
                "Five-line musical staves with crisp barlines for composition and notation."
            }
            Self::WeeklyPlanner => {
                "Structured seven-day schedule grid with dedicated weekly notes space."
            }
            Self::MonthlyPlanner => {
                "Full monthly calendar grid with weekday headers and bottom notes section."
            }
            Self::Checklist => {
                "Dedicated checkbox margin paired with clean ruled lines for tasks and lists."
            }
            Self::RuledPlain => {
                "Clean edge-to-edge horizontal ruling without a vertical margin line."
            }
            Self::EngineeringGrid => {
                "Fine 5x5 sub-grid with emphasized major divisions for technical work."
            }
            Self::CrossGrid => {
                "Minimalist crosshair markers that guide alignment with maximum white space."
            }
            Self::MeetingNotes => {
                "Structured header for date and attendees, ruled notes, and bottom action items."
            }
            Self::CornellGrid => {
                "Cornell cue column and summary paired with a square grid for diagrams and math."
            }
            Self::TwoColumn => {
                "Split dual-column layout for vocabulary, comparisons, and side-by-side notes."
            }
            Self::HandwritingGuide => {
                "Four-line lettering bands with dashed midlines for calligraphy and penmanship."
            }
            Self::CharacterGrid => {
                "Square practice boxes with dashed quadrant guides for character writing."
            }
            Self::DailyPlanner => {
                "Hourly timeline paired with top priorities, task checkboxes, and daily notes."
            }
            Self::HabitTracker => {
                "Monthly 31-day habit grid with rows for tracking daily routines and streaks."
            }
            Self::PriorityMatrix => {
                "Four-quadrant urgency and importance grid for prioritizing tasks and decisions."
            }
            Self::KanbanBoard => {
                "Three-column workflow board for organizing tasks across To Do, In Progress, and Done."
            }
            Self::HexGrid => {
                "Regular hexagonal mesh for organic chemistry rings, diagrams, and spatial maps."
            }
            Self::GuitarTab => {
                "Six-string tablature staves with barlines for guitar, bass, and fretted instruments."
            }
            Self::Storyboard => {
                "Widescreen 16:9 panels paired with caption lines for visual planning and scripts."
            }
            Self::CoordinateGrid => {
                "Cartesian square grid with centered X and Y axes and tick marks for graphing."
            }
        }
    }
}

/// Vector ruling segment clipped strictly within `[0, width] x [0, height]`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PaperLine {
    pub x1: f32,
    pub y1: f32,
    pub x2: f32,
    pub y2: f32,
    pub accent: bool,
    pub dashed: bool,
    pub stroke_width: f32,
}

/// Square checkbox primitive emitted by structured checklist templates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PaperBox {
    pub x: f32,
    pub y: f32,
    pub size: f32,
}

/// Optional crisp printed section heading or weekday header inside structured templates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PaperLabel {
    pub x: f32,
    pub y: f32,
    pub font_size: f32,
    pub text: &'static str,
    pub accent: bool,
}

/// Shared paper template geometry consumed uniformly by canvas, raster compositor, SVG, and PDF.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PaperGeometry {
    pub lines: Vec<PaperLine>,
    pub dots: Vec<(f32, f32)>,
    pub checkboxes: Vec<PaperBox>,
    pub labels: Vec<PaperLabel>,
}

fn clip_segment_to_bounds(
    x1: f32,
    y1: f32,
    x2: f32,
    y2: f32,
    width: f32,
    height: f32,
) -> Option<(f32, f32, f32, f32)> {
    let dx = x2 - x1;
    let dy = y2 - y1;
    let mut t0 = 0.0_f32;
    let mut t1 = 1.0_f32;
    for (p, q) in [(-dx, x1), (dx, width - x1), (-dy, y1), (dy, height - y1)] {
        if p.abs() <= 1e-6 {
            if q < 0.0 {
                return None;
            }
        } else {
            let t = q / p;
            if p < 0.0 {
                if t > t1 {
                    return None;
                }
                t0 = t0.max(t);
            } else {
                if t < t0 {
                    return None;
                }
                t1 = t1.min(t);
            }
        }
    }
    let cx1 = (x1 + t0 * dx).clamp(0.0, width);
    let cy1 = (y1 + t0 * dy).clamp(0.0, height);
    let cx2 = (x1 + t1 * dx).clamp(0.0, width);
    let cy2 = (y1 + t1 * dy).clamp(0.0, height);
    if (cx2 - cx1).hypot(cy2 - cy1) < 0.5 {
        return None;
    }
    Some((cx1, cy1, cx2, cy2))
}

fn push_clipped_line(
    geom: &mut PaperGeometry,
    start: [f32; 2],
    end: [f32; 2],
    bounds: (f32, f32),
    accent: bool,
    stroke_width: f32,
) {
    if let Some((cx1, cy1, cx2, cy2)) =
        clip_segment_to_bounds(start[0], start[1], end[0], end[1], bounds.0, bounds.1)
    {
        geom.lines.push(PaperLine {
            x1: cx1,
            y1: cy1,
            x2: cx2,
            y2: cy2,
            accent,
            dashed: false,
            stroke_width,
        });
    }
}

fn push_clipped_dashed_line(
    geom: &mut PaperGeometry,
    start: [f32; 2],
    end: [f32; 2],
    bounds: (f32, f32),
    dash_gap: (f32, f32),
    stroke_width: f32,
) {
    let Some((cx1, cy1, cx2, cy2)) =
        clip_segment_to_bounds(start[0], start[1], end[0], end[1], bounds.0, bounds.1)
    else {
        return;
    };
    let dx = cx2 - cx1;
    let dy = cy2 - cy1;
    let len = dx.hypot(dy);
    let dash = dash_gap.0.max(2.0);
    let gap = dash_gap.1.max(2.0);
    let pitch = dash + gap;
    if !len.is_finite() || len < 1.0 || !pitch.is_finite() {
        return;
    }
    let ux = dx / len;
    let uy = dy / len;
    let max_dashes = 512_usize;
    let effective_pitch = pitch.max(len / max_dashes as f32);
    let effective_dash = dash.min(effective_pitch * 0.7);
    let mut dist = 0.0_f32;
    let mut emitted = 0_usize;
    while dist < len && emitted < max_dashes {
        let seg_end = (dist + effective_dash).min(len);
        if seg_end - dist >= 0.5 {
            geom.lines.push(PaperLine {
                x1: cx1 + ux * dist,
                y1: cy1 + uy * dist,
                x2: cx1 + ux * seg_end,
                y2: cy1 + uy * seg_end,
                accent: false,
                dashed: true,
                stroke_width,
            });
        }
        dist += effective_pitch;
        emitted += 1;
    }
}

fn push_clipped_rect(
    geom: &mut PaperGeometry,
    rect: [f32; 4],
    bounds: (f32, f32),
    accent: bool,
    stroke_width: f32,
) {
    let [x0, y0, x1, y1] = rect;
    push_clipped_line(geom, [x0, y0], [x1, y0], bounds, accent, stroke_width);
    push_clipped_line(geom, [x1, y0], [x1, y1], bounds, accent, stroke_width);
    push_clipped_line(geom, [x1, y1], [x0, y1], bounds, accent, stroke_width);
    push_clipped_line(geom, [x0, y1], [x0, y0], bounds, accent, stroke_width);
}

/// Computes deterministic vector paper geometry for `template` sized to `(width, height)`.
#[must_use]
pub fn paper_template_geometry(width: u32, height: u32, template: PaperTemplate) -> PaperGeometry {
    let mut geom = PaperGeometry::default();
    if width < 16 || height < 16 {
        return geom;
    }
    let w = width as f32;
    let h = height as f32;
    let b = (w, h);

    match template {
        PaperTemplate::Blank => {}
        PaperTemplate::RuledNarrow | PaperTemplate::RuledWide => {
            let spacing = if template == PaperTemplate::RuledNarrow {
                36.0_f32
            } else {
                52.0_f32
            };
            let margin_x = (w * 0.1).clamp(64.0, 140.0).min(w - 16.0);
            let top_y = (h * 0.08).clamp(48.0, 132.0);
            push_clipped_line(&mut geom, [margin_x, 0.0], [margin_x, h], b, true, 1.4);
            let mut y = top_y;
            while y < h - 16.0 {
                push_clipped_line(&mut geom, [0.0, y], [w, y], b, false, 1.0);
                y += spacing;
            }
        }
        PaperTemplate::Grid => {
            let step = 40.0_f32;
            let mut x = step;
            while x < w {
                push_clipped_line(&mut geom, [x, 0.0], [x, h], b, false, 1.0);
                x += step;
            }
            let mut y = step;
            while y < h {
                push_clipped_line(&mut geom, [0.0, y], [w, y], b, false, 1.0);
                y += step;
            }
        }
        PaperTemplate::Dotted => {
            let step = 40.0_f32;
            let mut y = step;
            while y < h {
                let mut x = step;
                while x < w {
                    geom.dots.push((x, y));
                    x += step;
                }
                y += step;
            }
        }
        PaperTemplate::Cornell => push_cornell_template(&mut geom, w, h),
        PaperTemplate::Isometric => {
            let side = 36.0_f32;
            let half_sqrt3 = 3.0_f32.sqrt() * 0.5;
            let dx = side * half_sqrt3;
            let slope = 1.0_f32 / 3.0_f32.sqrt();
            let mut x = dx;
            while x < w {
                push_clipped_line(&mut geom, [x, 0.0], [x, h], b, false, 0.9);
                x += dx;
            }
            let max_y_span = w * slope;
            let mut y0 = -max_y_span;
            while y0 <= h + max_y_span {
                // Ascending +30 deg from left to right.
                push_clipped_line(&mut geom, [0.0, y0], [w, y0 + w * slope], b, false, 0.9);
                // Descending -30 deg from left to right.
                push_clipped_line(&mut geom, [0.0, y0], [w, y0 - w * slope], b, false, 0.9);
                y0 += side;
            }
        }
        PaperTemplate::MusicStaff => {
            let margin_x = (w * 0.065).clamp(24.0, 76.0).min(w * 0.2);
            let top_y = (h * 0.06).clamp(32.0, 96.0);
            let bottom_limit = h - (h * 0.045).clamp(24.0, 72.0);
            let line_gap = 8.5_f32;
            let staff_height = line_gap * 4.0;
            let staff_pitch = staff_height + 46.0;
            let right_x = w - margin_x;
            let mut staff_top = top_y;
            while staff_top + staff_height <= bottom_limit {
                for i in 0..5 {
                    let ly = staff_top + i as f32 * line_gap;
                    push_clipped_line(&mut geom, [margin_x, ly], [right_x, ly], b, false, 1.05);
                }
                push_clipped_line(
                    &mut geom,
                    [margin_x, staff_top],
                    [margin_x, staff_top + staff_height],
                    b,
                    true,
                    1.4,
                );
                push_clipped_line(
                    &mut geom,
                    [right_x, staff_top],
                    [right_x, staff_top + staff_height],
                    b,
                    true,
                    1.4,
                );
                staff_top += staff_pitch;
            }
        }
        PaperTemplate::WeeklyPlanner => {
            let margin_x = (w * 0.05).clamp(24.0, 64.0);
            let top_y = (h * 0.045).clamp(28.0, 68.0);
            let bottom_y = h - (h * 0.04).clamp(20.0, 56.0);
            let right_x = w - margin_x;
            let grid_top = top_y + 42.0;
            if right_x - margin_x < 64.0 || bottom_y - grid_top < 80.0 {
                return geom;
            }
            geom.labels.push(PaperLabel {
                x: margin_x,
                y: top_y,
                font_size: 20.0,
                text: "WEEKLY PLANNER",
                accent: true,
            });
            push_clipped_line(
                &mut geom,
                [margin_x, top_y + 28.0],
                [right_x, top_y + 28.0],
                b,
                true,
                1.6,
            );
            let col_w = (right_x - margin_x) * 0.5;
            let row_h = (bottom_y - grid_top) / 4.0;
            let mid_x = margin_x + col_w;
            push_clipped_line(
                &mut geom,
                [margin_x, grid_top],
                [right_x, grid_top],
                b,
                true,
                1.4,
            );
            push_clipped_line(
                &mut geom,
                [margin_x, bottom_y],
                [right_x, bottom_y],
                b,
                true,
                1.4,
            );
            push_clipped_line(
                &mut geom,
                [margin_x, grid_top],
                [margin_x, bottom_y],
                b,
                true,
                1.4,
            );
            push_clipped_line(
                &mut geom,
                [right_x, grid_top],
                [right_x, bottom_y],
                b,
                true,
                1.4,
            );
            push_clipped_line(
                &mut geom,
                [mid_x, grid_top],
                [mid_x, bottom_y],
                b,
                true,
                1.3,
            );
            for r in 1..4 {
                let y = grid_top + r as f32 * row_h;
                push_clipped_line(&mut geom, [margin_x, y], [right_x, y], b, true, 1.3);
            }
            let day_names = [["MON", "TUE", "WED", "THU"], ["FRI", "SAT", "SUN", "NOTES"]];
            for (c, col_labels) in day_names.iter().enumerate() {
                let cell_x = margin_x + c as f32 * col_w;
                for (r, &label) in col_labels.iter().enumerate() {
                    let cell_y = grid_top + r as f32 * row_h;
                    geom.labels.push(PaperLabel {
                        x: cell_x + 12.0,
                        y: cell_y + 8.0,
                        font_size: 13.0,
                        text: label,
                        accent: true,
                    });
                    let header_line_y = (cell_y + 28.0).min(cell_y + row_h - 4.0);
                    push_clipped_line(
                        &mut geom,
                        [cell_x + 8.0, header_line_y],
                        [cell_x + col_w - 8.0, header_line_y],
                        b,
                        true,
                        1.0,
                    );
                    let mut ly = header_line_y + 28.0;
                    while ly < cell_y + row_h - 10.0 {
                        push_clipped_line(
                            &mut geom,
                            [cell_x + 10.0, ly],
                            [cell_x + col_w - 10.0, ly],
                            b,
                            false,
                            0.85,
                        );
                        ly += 28.0;
                    }
                }
            }
        }
        PaperTemplate::MonthlyPlanner => {
            let margin_x = (w * 0.05).clamp(24.0, 64.0);
            let top_y = (h * 0.045).clamp(28.0, 68.0);
            let bottom_y = h - (h * 0.04).clamp(20.0, 56.0);
            let right_x = w - margin_x;
            let weekday_y = top_y + 42.0;
            let cal_top = weekday_y + 26.0;
            let notes_top = (cal_top + (bottom_y - cal_top) * 0.78).min(bottom_y - 40.0);
            if right_x - margin_x < 140.0 || notes_top - cal_top < 80.0 {
                return geom;
            }
            geom.labels.push(PaperLabel {
                x: margin_x,
                y: top_y,
                font_size: 20.0,
                text: "MONTHLY PLANNER",
                accent: true,
            });
            push_clipped_line(
                &mut geom,
                [margin_x, top_y + 28.0],
                [right_x, top_y + 28.0],
                b,
                true,
                1.6,
            );
            let col_w = (right_x - margin_x) / 7.0;
            let row_h = (notes_top - cal_top) / 5.0;
            let weekdays = ["MON", "TUE", "WED", "THU", "FRI", "SAT", "SUN"];
            for (c, &day) in weekdays.iter().enumerate() {
                let cx = margin_x + c as f32 * col_w;
                geom.labels.push(PaperLabel {
                    x: cx + 8.0,
                    y: weekday_y + 4.0,
                    font_size: 12.0,
                    text: day,
                    accent: true,
                });
            }
            for c in 0..=7 {
                let x = margin_x + c as f32 * col_w;
                push_clipped_line(&mut geom, [x, cal_top], [x, notes_top], b, true, 1.15);
            }
            for r in 0..=5 {
                let y = cal_top + r as f32 * row_h;
                push_clipped_line(&mut geom, [margin_x, y], [right_x, y], b, true, 1.15);
            }
            let notes_label_y = notes_top + 14.0;
            geom.labels.push(PaperLabel {
                x: margin_x,
                y: notes_label_y,
                font_size: 14.0,
                text: "NOTES",
                accent: true,
            });
            let mut ly = notes_label_y + 26.0;
            while ly < bottom_y - 8.0 {
                push_clipped_line(&mut geom, [margin_x, ly], [right_x, ly], b, false, 0.95);
                ly += 30.0;
            }
        }
        PaperTemplate::Checklist => {
            let margin_x = (w * 0.055).clamp(24.0, 68.0);
            let top_y = (h * 0.05).clamp(28.0, 72.0);
            let right_x = w - margin_x;
            let divider_x = (margin_x + 44.0).min(right_x - 32.0);
            let header_line_y = top_y + 30.0;
            if right_x - margin_x < 48.0 || h - header_line_y < 32.0 {
                return geom;
            }
            geom.labels.push(PaperLabel {
                x: margin_x,
                y: top_y,
                font_size: 20.0,
                text: "CHECKLIST",
                accent: true,
            });
            push_clipped_line(
                &mut geom,
                [margin_x, header_line_y],
                [right_x, header_line_y],
                b,
                true,
                1.6,
            );
            push_clipped_line(
                &mut geom,
                [divider_x, header_line_y],
                [divider_x, h - 24.0],
                b,
                true,
                1.3,
            );
            let box_size = 16.0_f32;
            let row_spacing = 36.0_f32;
            let mut y = header_line_y + row_spacing;
            while y < h - 24.0 {
                push_clipped_line(&mut geom, [margin_x, y], [right_x, y], b, false, 1.0);
                geom.checkboxes.push(PaperBox {
                    x: margin_x + (divider_x - margin_x - box_size) * 0.5,
                    y: y - box_size - 6.0,
                    size: box_size,
                });
                y += row_spacing;
            }
        }
        PaperTemplate::RuledPlain => push_ruled_plain_template(&mut geom, w, h),
        PaperTemplate::EngineeringGrid => push_engineering_grid_template(&mut geom, w, h),
        PaperTemplate::CrossGrid => push_cross_grid_template(&mut geom, w, h),
        PaperTemplate::MeetingNotes => push_meeting_notes_template(&mut geom, w, h),
        PaperTemplate::CornellGrid => push_cornell_grid_template(&mut geom, w, h),
        PaperTemplate::TwoColumn => push_two_column_template(&mut geom, w, h),
        PaperTemplate::HandwritingGuide => push_handwriting_guide_template(&mut geom, w, h),
        PaperTemplate::CharacterGrid => push_character_grid_template(&mut geom, w, h),
        PaperTemplate::DailyPlanner => push_daily_planner_template(&mut geom, w, h),
        PaperTemplate::HabitTracker => push_habit_tracker_template(&mut geom, w, h),
        PaperTemplate::PriorityMatrix => push_priority_matrix_template(&mut geom, w, h),
        PaperTemplate::KanbanBoard => push_kanban_board_template(&mut geom, w, h),
        PaperTemplate::HexGrid => push_hex_grid_template(&mut geom, w, h),
        PaperTemplate::GuitarTab => push_guitar_tab_template(&mut geom, w, h),
        PaperTemplate::Storyboard => push_storyboard_template(&mut geom, w, h),
        PaperTemplate::CoordinateGrid => push_coordinate_grid_template(&mut geom, w, h),
    }
    geom
}

fn push_cornell_template(geom: &mut PaperGeometry, w: f32, h: f32) {
    let b = (w, h);
    let top_y = (h * 0.09).clamp(64.0, 148.0).min(h * 0.25);
    let min_summary = (top_y + 40.0).min(h * 0.65);
    let max_summary = (h - 48.0).max(min_summary).min(h);
    let summary_y = (h * 0.80).clamp(min_summary, max_summary);
    let cue_x = if w >= 240.0 {
        (w * 0.27).clamp(120.0, w - 120.0)
    } else {
        (w * 0.27).clamp(0.0, w)
    };
    push_clipped_line(geom, [0.0, top_y], [w, top_y], b, true, 1.5);
    push_clipped_line(geom, [0.0, summary_y], [w, summary_y], b, true, 1.5);
    push_clipped_line(geom, [cue_x, top_y], [cue_x, summary_y], b, true, 1.5);
    let mut y = top_y + 40.0;
    while y < summary_y - 12.0 {
        push_clipped_line(geom, [cue_x, y], [w, y], b, false, 1.0);
        y += 40.0;
    }
    let mut sy = summary_y + 40.0;
    while sy < h - 16.0 {
        push_clipped_line(geom, [0.0, sy], [w, sy], b, false, 1.0);
        sy += 40.0;
    }
}

fn push_ruled_plain_template(geom: &mut PaperGeometry, w: f32, h: f32) {
    let b = (w, h);
    let spacing = 38.0_f32;
    let top_y = (h * 0.06).clamp(32.0, 96.0).min(h * 0.25);
    let mut y = top_y;
    while y <= h - 20.0 {
        push_clipped_line(geom, [0.0, y], [w, y], b, false, 1.0);
        y += spacing;
    }
}

fn push_engineering_grid_template(geom: &mut PaperGeometry, w: f32, h: f32) {
    let b = (w, h);
    let step = 20.0_f32;
    let mut col = 1_u32;
    while (col as f32) * step < w {
        let x = (col as f32) * step;
        let major = col.is_multiple_of(5);
        push_clipped_line(
            geom,
            [x, 0.0],
            [x, h],
            b,
            major,
            if major { 1.25 } else { 0.7 },
        );
        col += 1;
    }
    let mut row = 1_u32;
    while (row as f32) * step < h {
        let y = (row as f32) * step;
        let major = row.is_multiple_of(5);
        push_clipped_line(
            geom,
            [0.0, y],
            [w, y],
            b,
            major,
            if major { 1.25 } else { 0.7 },
        );
        row += 1;
    }
}

fn push_cross_grid_template(geom: &mut PaperGeometry, w: f32, h: f32) {
    let b = (w, h);
    let step = 40.0_f32;
    let arm = 4.0_f32;
    let mut y = step;
    while y < h - 8.0 {
        let mut x = step;
        while x < w - 8.0 {
            push_clipped_line(geom, [x - arm, y], [x + arm, y], b, false, 0.9);
            push_clipped_line(geom, [x, y - arm], [x, y + arm], b, false, 0.9);
            x += step;
        }
        y += step;
    }
}

fn push_meeting_notes_template(geom: &mut PaperGeometry, w: f32, h: f32) {
    let b = (w, h);
    let margin_x = (w * 0.055).clamp(24.0, 68.0);
    let right_x = w - margin_x;
    let top_y = (h * 0.045).clamp(28.0, 68.0);
    let bottom_y = h - (h * 0.04).clamp(20.0, 56.0);
    if right_x - margin_x < 120.0 || bottom_y - top_y < 180.0 {
        return;
    }
    geom.labels.push(PaperLabel {
        x: margin_x,
        y: top_y,
        font_size: 20.0,
        text: "MEETING NOTES",
        accent: true,
    });
    push_clipped_line(
        geom,
        [margin_x, top_y + 28.0],
        [right_x, top_y + 28.0],
        b,
        true,
        1.6,
    );

    let date_x = margin_x + (right_x - margin_x) * 0.68;
    geom.labels.push(PaperLabel {
        x: margin_x,
        y: top_y + 40.0,
        font_size: 12.0,
        text: "TOPIC",
        accent: true,
    });
    geom.labels.push(PaperLabel {
        x: date_x,
        y: top_y + 40.0,
        font_size: 12.0,
        text: "DATE",
        accent: true,
    });
    push_clipped_line(
        geom,
        [margin_x, top_y + 68.0],
        [right_x, top_y + 68.0],
        b,
        false,
        1.0,
    );

    geom.labels.push(PaperLabel {
        x: margin_x,
        y: top_y + 78.0,
        font_size: 12.0,
        text: "ATTENDEES",
        accent: true,
    });
    let notes_top = top_y + 106.0;
    push_clipped_line(
        geom,
        [margin_x, notes_top],
        [right_x, notes_top],
        b,
        true,
        1.4,
    );

    let actions_top = (notes_top + (bottom_y - notes_top) * 0.72)
        .min(bottom_y - 110.0)
        .max(notes_top + 60.0);
    geom.labels.push(PaperLabel {
        x: margin_x,
        y: notes_top + 10.0,
        font_size: 13.0,
        text: "NOTES",
        accent: true,
    });
    let mut ly = notes_top + 40.0;
    while ly < actions_top - 12.0 {
        push_clipped_line(geom, [margin_x, ly], [right_x, ly], b, false, 0.95);
        ly += 32.0;
    }

    push_clipped_line(
        geom,
        [margin_x, actions_top],
        [right_x, actions_top],
        b,
        true,
        1.4,
    );
    geom.labels.push(PaperLabel {
        x: margin_x,
        y: actions_top + 10.0,
        font_size: 13.0,
        text: "ACTION ITEMS",
        accent: true,
    });
    let box_size = 15.0_f32;
    let mut ay = actions_top + 44.0;
    while ay <= bottom_y - 6.0 {
        geom.checkboxes.push(PaperBox {
            x: margin_x + 4.0,
            y: ay - box_size - 4.0,
            size: box_size,
        });
        push_clipped_line(geom, [margin_x + 28.0, ay], [right_x, ay], b, false, 0.95);
        ay += 34.0;
    }
}

fn push_cornell_grid_template(geom: &mut PaperGeometry, w: f32, h: f32) {
    let b = (w, h);
    let top_y = (h * 0.09).clamp(64.0, 148.0).min(h * 0.25);
    let min_summary = (top_y + 40.0).min(h * 0.65);
    let max_summary = (h - 48.0).max(min_summary).min(h);
    let summary_y = (h * 0.80).clamp(min_summary, max_summary);
    let cue_x = if w >= 240.0 {
        (w * 0.27).clamp(120.0, w - 120.0)
    } else {
        (w * 0.27).clamp(0.0, w)
    };
    push_clipped_line(geom, [0.0, top_y], [w, top_y], b, true, 1.5);
    push_clipped_line(geom, [0.0, summary_y], [w, summary_y], b, true, 1.5);
    push_clipped_line(geom, [cue_x, top_y], [cue_x, summary_y], b, true, 1.5);

    let step = 32.0_f32;
    let mut gx = cue_x + step;
    while gx < w - 6.0 {
        push_clipped_line(geom, [gx, top_y], [gx, summary_y], b, false, 0.85);
        gx += step;
    }
    let mut gy = top_y + step;
    while gy < summary_y - 6.0 {
        push_clipped_line(geom, [cue_x, gy], [w, gy], b, false, 0.85);
        gy += step;
    }
    let mut sy = summary_y + 36.0;
    while sy < h - 16.0 {
        push_clipped_line(geom, [0.0, sy], [w, sy], b, false, 0.95);
        sy += 36.0;
    }
}

fn push_two_column_template(geom: &mut PaperGeometry, w: f32, h: f32) {
    let b = (w, h);
    let margin_x = (w * 0.05).clamp(20.0, 60.0);
    let right_x = w - margin_x;
    let top_y = (h * 0.075).clamp(40.0, 112.0).min(h * 0.25);
    let bottom_y = h - (h * 0.04).clamp(20.0, 52.0);
    if right_x - margin_x < 64.0 || bottom_y - top_y < 48.0 {
        return;
    }
    let mid_x = w * 0.5;
    let gutter = ((right_x - margin_x) * 0.02).clamp(6.0, 14.0);
    push_clipped_line(geom, [margin_x, top_y], [right_x, top_y], b, true, 1.5);
    push_clipped_line(geom, [mid_x, top_y], [mid_x, bottom_y], b, true, 1.4);
    let mut y = top_y + 34.0;
    while y <= bottom_y - 8.0 {
        push_clipped_line(geom, [margin_x, y], [mid_x - gutter, y], b, false, 0.95);
        push_clipped_line(geom, [mid_x + gutter, y], [right_x, y], b, false, 0.95);
        y += 34.0;
    }
}

fn push_handwriting_guide_template(geom: &mut PaperGeometry, w: f32, h: f32) {
    let b = (w, h);
    let margin_x = (w * 0.055).clamp(20.0, 64.0);
    let right_x = w - margin_x;
    let top_y = (h * 0.055).clamp(28.0, 76.0);
    let bottom_y = h - (h * 0.045).clamp(20.0, 60.0);
    if right_x - margin_x < 48.0 || bottom_y - top_y < 60.0 {
        return;
    }
    let band_h = 60.0_f32;
    let band_pitch = 86.0_f32;
    let mut band_top = top_y;
    while band_top + band_h <= bottom_y {
        let y_asc = band_top;
        let y_mid = band_top + 18.0;
        let y_base = band_top + 42.0;
        let y_desc = band_top + band_h;
        push_clipped_line(geom, [margin_x, y_asc], [right_x, y_asc], b, false, 0.85);
        push_clipped_dashed_line(
            geom,
            [margin_x, y_mid],
            [right_x, y_mid],
            b,
            (10.0, 8.0),
            0.9,
        );
        push_clipped_line(geom, [margin_x, y_base], [right_x, y_base], b, true, 1.35);
        push_clipped_line(geom, [margin_x, y_desc], [right_x, y_desc], b, false, 0.85);
        band_top += band_pitch;
    }
}

fn push_character_grid_template(geom: &mut PaperGeometry, w: f32, h: f32) {
    let b = (w, h);
    let margin_x = (w * 0.055).clamp(20.0, 64.0);
    let top_y = (h * 0.055).clamp(24.0, 72.0);
    let bottom_y = h - (h * 0.045).clamp(20.0, 56.0);
    let cell = 72.0_f32;
    let col_gap = 12.0_f32;
    let row_gap = 14.0_f32;
    let pitch_x = cell + col_gap;
    let pitch_y = cell + row_gap;
    let avail_w = w - 2.0 * margin_x;
    let avail_h = bottom_y - top_y;
    if avail_w < cell || avail_h < cell {
        return;
    }
    let cols = (((avail_w + col_gap) / pitch_x).floor() as usize).clamp(1, 32);
    let rows = (((avail_h + row_gap) / pitch_y).floor() as usize).clamp(1, 40);
    let total_w = cols as f32 * pitch_x - col_gap;
    let start_x = ((w - total_w) * 0.5).max(margin_x);
    for r in 0..rows {
        let y0 = top_y + r as f32 * pitch_y;
        let y1 = y0 + cell;
        let ym = y0 + cell * 0.5;
        for c in 0..cols {
            let x0 = start_x + c as f32 * pitch_x;
            let x1 = x0 + cell;
            let xm = x0 + cell * 0.5;
            push_clipped_rect(geom, [x0, y0, x1, y1], b, true, 1.15);
            push_clipped_dashed_line(geom, [x0 + 3.0, ym], [x1 - 3.0, ym], b, (7.0, 5.0), 0.75);
            push_clipped_dashed_line(geom, [xm, y0 + 3.0], [xm, y1 - 3.0], b, (7.0, 5.0), 0.75);
        }
    }
}

fn push_daily_planner_template(geom: &mut PaperGeometry, w: f32, h: f32) {
    let b = (w, h);
    let margin_x = (w * 0.05).clamp(24.0, 64.0);
    let right_x = w - margin_x;
    let top_y = (h * 0.045).clamp(28.0, 68.0);
    let bottom_y = h - (h * 0.04).clamp(20.0, 56.0);
    let header_y = top_y + 30.0;
    let body_top = header_y + 16.0;
    if right_x - margin_x < 180.0 || bottom_y - body_top < 180.0 {
        return;
    }
    geom.labels.push(PaperLabel {
        x: margin_x,
        y: top_y,
        font_size: 20.0,
        text: "DAILY PLANNER",
        accent: true,
    });
    geom.labels.push(PaperLabel {
        x: (right_x - 160.0).max(margin_x + 180.0),
        y: top_y + 6.0,
        font_size: 13.0,
        text: "DATE",
        accent: true,
    });
    push_clipped_line(
        geom,
        [margin_x, header_y],
        [right_x, header_y],
        b,
        true,
        1.6,
    );

    let split_x = margin_x + (right_x - margin_x) * 0.48;
    push_clipped_line(geom, [split_x, body_top], [split_x, bottom_y], b, true, 1.3);

    push_daily_schedule_column(geom, [margin_x, body_top, split_x - 14.0, bottom_y], b);
    push_daily_tasks_column(geom, [split_x + 16.0, body_top, right_x, bottom_y], b);
}

fn push_daily_schedule_column(geom: &mut PaperGeometry, rect: [f32; 4], b: (f32, f32)) {
    let [left, top, right, bottom] = rect;
    geom.labels.push(PaperLabel {
        x: left,
        y: top,
        font_size: 13.0,
        text: "SCHEDULE",
        accent: true,
    });
    let hours = [
        "06:00", "07:00", "08:00", "09:00", "10:00", "11:00", "12:00", "13:00", "14:00", "15:00",
        "16:00", "17:00", "18:00", "19:00", "20:00", "21:00", "22:00",
    ];
    let list_top = top + 28.0;
    let slot_h = ((bottom - list_top) / hours.len() as f32).max(16.0);
    for (idx, &hour) in hours.iter().enumerate() {
        let y = list_top + idx as f32 * slot_h;
        if y + 10.0 > bottom {
            break;
        }
        geom.labels.push(PaperLabel {
            x: left + 2.0,
            y,
            font_size: 11.0,
            text: hour,
            accent: false,
        });
        let line_y = y + 14.0;
        push_clipped_line(geom, [left + 46.0, line_y], [right, line_y], b, false, 0.9);
    }
}

fn push_daily_tasks_column(geom: &mut PaperGeometry, rect: [f32; 4], b: (f32, f32)) {
    let [left, top, right, bottom] = rect;
    let span = bottom - top;
    let todo_top = top + span * 0.27;
    let notes_top = top + span * 0.66;
    let box_size = 14.0_f32;

    geom.labels.push(PaperLabel {
        x: left,
        y: top,
        font_size: 13.0,
        text: "TOP PRIORITIES",
        accent: true,
    });
    let mut py = top + 34.0;
    for _ in 0..3 {
        if py > todo_top - 10.0 {
            break;
        }
        geom.checkboxes.push(PaperBox {
            x: left + 2.0,
            y: py - box_size - 4.0,
            size: box_size,
        });
        push_clipped_line(geom, [left + 24.0, py], [right, py], b, false, 0.95);
        py += 34.0;
    }

    push_clipped_line(
        geom,
        [left, todo_top - 6.0],
        [right, todo_top - 6.0],
        b,
        true,
        1.2,
    );
    geom.labels.push(PaperLabel {
        x: left,
        y: todo_top + 4.0,
        font_size: 13.0,
        text: "TO-DO",
        accent: true,
    });
    let mut ty = todo_top + 38.0;
    while ty < notes_top - 12.0 {
        geom.checkboxes.push(PaperBox {
            x: left + 2.0,
            y: ty - box_size - 4.0,
            size: box_size,
        });
        push_clipped_line(geom, [left + 24.0, ty], [right, ty], b, false, 0.95);
        ty += 34.0;
    }

    push_clipped_line(
        geom,
        [left, notes_top - 6.0],
        [right, notes_top - 6.0],
        b,
        true,
        1.2,
    );
    geom.labels.push(PaperLabel {
        x: left,
        y: notes_top + 4.0,
        font_size: 13.0,
        text: "NOTES",
        accent: true,
    });
    let mut ny = notes_top + 36.0;
    while ny <= bottom - 6.0 {
        push_clipped_line(geom, [left, ny], [right, ny], b, false, 0.95);
        ny += 32.0;
    }
}

fn push_habit_tracker_template(geom: &mut PaperGeometry, w: f32, h: f32) {
    let b = (w, h);
    let margin_x = (w * 0.045).clamp(20.0, 56.0);
    let right_x = w - margin_x;
    let top_y = (h * 0.045).clamp(28.0, 68.0);
    let bottom_y = h - (h * 0.04).clamp(20.0, 56.0);
    let grid_top = top_y + 44.0;
    if right_x - margin_x < 220.0 || bottom_y - grid_top < 120.0 {
        return;
    }
    geom.labels.push(PaperLabel {
        x: margin_x,
        y: top_y,
        font_size: 20.0,
        text: "HABIT TRACKER",
        accent: true,
    });
    push_clipped_line(
        geom,
        [margin_x, top_y + 28.0],
        [right_x, top_y + 28.0],
        b,
        true,
        1.6,
    );

    let habit_w = ((right_x - margin_x) * 0.28).clamp(110.0, 280.0);
    let days_left = margin_x + habit_w;
    let day_w = (right_x - days_left) / 31.0;
    let header_h = 28.0_f32;
    let row_h = 34.0_f32;
    let notes_reserve = if bottom_y - grid_top > 360.0 {
        110.0
    } else {
        0.0
    };
    let max_rows =
        (((bottom_y - notes_reserve - grid_top - header_h) / row_h).floor() as usize).clamp(1, 28);
    let grid_bottom = grid_top + header_h + max_rows as f32 * row_h;

    push_clipped_rect(
        geom,
        [margin_x, grid_top, right_x, grid_bottom],
        b,
        true,
        1.35,
    );
    push_clipped_line(
        geom,
        [days_left, grid_top],
        [days_left, grid_bottom],
        b,
        true,
        1.3,
    );
    push_clipped_line(
        geom,
        [margin_x, grid_top + header_h],
        [right_x, grid_top + header_h],
        b,
        true,
        1.25,
    );
    geom.labels.push(PaperLabel {
        x: margin_x + 8.0,
        y: grid_top + 7.0,
        font_size: 12.0,
        text: "HABIT",
        accent: true,
    });

    let day_labels = [
        "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15", "16",
        "17", "18", "19", "20", "21", "22", "23", "24", "25", "26", "27", "28", "29", "30", "31",
    ];
    for (idx, &day_text) in day_labels.iter().enumerate() {
        let x = days_left + idx as f32 * day_w;
        if idx > 0 {
            let week_div = idx.is_multiple_of(7);
            push_clipped_line(
                geom,
                [x, grid_top],
                [x, grid_bottom],
                b,
                week_div,
                if week_div { 1.05 } else { 0.75 },
            );
        }
        let show_label = day_w >= 18.0 || idx == 0 || (idx + 1).is_multiple_of(5);
        if show_label {
            geom.labels.push(PaperLabel {
                x: x + 2.5,
                y: grid_top + 8.0,
                font_size: if day_w >= 22.0 { 10.5 } else { 9.0 },
                text: day_text,
                accent: false,
            });
        }
    }
    for r in 1..max_rows {
        let y = grid_top + header_h + r as f32 * row_h;
        push_clipped_line(geom, [margin_x, y], [right_x, y], b, false, 0.85);
    }
    if notes_reserve > 0.0 {
        let notes_y = grid_bottom + 18.0;
        geom.labels.push(PaperLabel {
            x: margin_x,
            y: notes_y,
            font_size: 13.0,
            text: "NOTES",
            accent: true,
        });
        let mut ly = notes_y + 28.0;
        while ly <= bottom_y - 6.0 {
            push_clipped_line(geom, [margin_x, ly], [right_x, ly], b, false, 0.9);
            ly += 30.0;
        }
    }
}

fn push_priority_matrix_template(geom: &mut PaperGeometry, w: f32, h: f32) {
    let b = (w, h);
    let margin_x = (w * 0.05).clamp(24.0, 64.0);
    let right_x = w - margin_x;
    let top_y = (h * 0.045).clamp(28.0, 68.0);
    let bottom_y = h - (h * 0.04).clamp(20.0, 56.0);
    let grid_top = top_y + 44.0;
    if right_x - margin_x < 120.0 || bottom_y - grid_top < 120.0 {
        return;
    }
    geom.labels.push(PaperLabel {
        x: margin_x,
        y: top_y,
        font_size: 20.0,
        text: "PRIORITY MATRIX",
        accent: true,
    });
    push_clipped_line(
        geom,
        [margin_x, top_y + 28.0],
        [right_x, top_y + 28.0],
        b,
        true,
        1.6,
    );

    let mid_x = (margin_x + right_x) * 0.5;
    let mid_y = (grid_top + bottom_y) * 0.5;
    push_clipped_rect(geom, [margin_x, grid_top, right_x, bottom_y], b, true, 1.4);
    push_clipped_line(geom, [mid_x, grid_top], [mid_x, bottom_y], b, true, 1.4);
    push_clipped_line(geom, [margin_x, mid_y], [right_x, mid_y], b, true, 1.4);

    let quadrants = [
        ([margin_x, grid_top, mid_x, mid_y], "DO FIRST"),
        ([mid_x, grid_top, right_x, mid_y], "SCHEDULE"),
        ([margin_x, mid_y, mid_x, bottom_y], "DELEGATE"),
        ([mid_x, mid_y, right_x, bottom_y], "LATER"),
    ];
    let box_size = 14.0_f32;
    for ([qx0, qy0, qx1, qy1], title) in quadrants {
        geom.labels.push(PaperLabel {
            x: qx0 + 12.0,
            y: qy0 + 10.0,
            font_size: 13.0,
            text: title,
            accent: true,
        });
        let head_line = (qy0 + 30.0).min(qy1 - 4.0);
        push_clipped_line(
            geom,
            [qx0 + 8.0, head_line],
            [qx1 - 8.0, head_line],
            b,
            true,
            1.0,
        );
        let mut ly = head_line + 32.0;
        while ly < qy1 - 10.0 {
            geom.checkboxes.push(PaperBox {
                x: qx0 + 12.0,
                y: ly - box_size - 4.0,
                size: box_size,
            });
            push_clipped_line(geom, [qx0 + 34.0, ly], [qx1 - 10.0, ly], b, false, 0.85);
            ly += 32.0;
        }
    }
}

fn push_kanban_board_template(geom: &mut PaperGeometry, w: f32, h: f32) {
    let b = (w, h);
    let margin_x = (w * 0.045).clamp(20.0, 56.0);
    let right_x = w - margin_x;
    let top_y = (h * 0.045).clamp(28.0, 68.0);
    let bottom_y = h - (h * 0.04).clamp(20.0, 56.0);
    let board_top = top_y + 44.0;
    if right_x - margin_x < 150.0 || bottom_y - board_top < 120.0 {
        return;
    }
    geom.labels.push(PaperLabel {
        x: margin_x,
        y: top_y,
        font_size: 20.0,
        text: "KANBAN BOARD",
        accent: true,
    });
    push_clipped_line(
        geom,
        [margin_x, top_y + 28.0],
        [right_x, top_y + 28.0],
        b,
        true,
        1.6,
    );

    let gap = 14.0_f32;
    let col_w = ((right_x - margin_x) - 2.0 * gap) / 3.0;
    let cols = ["TO DO", "IN PROGRESS", "DONE"];
    let header_h = 30.0_f32;
    let card_h = 104.0_f32;
    let box_size = 13.0_f32;
    for (idx, &title) in cols.iter().enumerate() {
        let x0 = margin_x + idx as f32 * (col_w + gap);
        let x1 = x0 + col_w;
        push_clipped_rect(geom, [x0, board_top, x1, bottom_y], b, true, 1.3);
        push_clipped_line(
            geom,
            [x0, board_top + header_h],
            [x1, board_top + header_h],
            b,
            true,
            1.2,
        );
        geom.labels.push(PaperLabel {
            x: x0 + 10.0,
            y: board_top + 8.0,
            font_size: 13.0,
            text: title,
            accent: true,
        });
        let mut cy = board_top + header_h;
        while cy + 36.0 < bottom_y {
            geom.checkboxes.push(PaperBox {
                x: x0 + 10.0,
                y: cy + 12.0,
                size: box_size,
            });
            let next_y = cy + card_h;
            if next_y < bottom_y - 12.0 {
                push_clipped_dashed_line(
                    geom,
                    [x0 + 8.0, next_y],
                    [x1 - 8.0, next_y],
                    b,
                    (8.0, 6.0),
                    0.85,
                );
            }
            cy = next_y;
        }
    }
}

fn push_hex_grid_template(geom: &mut PaperGeometry, w: f32, h: f32) {
    let b = (w, h);
    let r = 28.0_f32;
    let hex_w = 3.0_f32.sqrt() * r;
    let half_w = hex_w * 0.5;
    let row_step = 1.5 * r;
    let max_rows = ((h / row_step).ceil() as i32).clamp(0, 120);
    let max_cols = ((w / hex_w).ceil() as i32).clamp(0, 120);
    for row in -1..=(max_rows + 1) {
        let cy = row as f32 * row_step;
        let x_offset = if row.rem_euclid(2) == 1 { half_w } else { 0.0 };
        for col in -1..=(max_cols + 1) {
            let cx = col as f32 * hex_w + x_offset;
            let v_bl = [cx - half_w, cy + r * 0.5];
            let v_tl = [cx - half_w, cy - r * 0.5];
            let v_top = [cx, cy - r];
            let v_tr = [cx + half_w, cy - r * 0.5];
            push_clipped_line(geom, v_bl, v_tl, b, false, 0.9);
            push_clipped_line(geom, v_tl, v_top, b, false, 0.9);
            push_clipped_line(geom, v_top, v_tr, b, false, 0.9);
        }
    }
}

fn push_guitar_tab_template(geom: &mut PaperGeometry, w: f32, h: f32) {
    let b = (w, h);
    let margin_x = (w * 0.065).clamp(24.0, 76.0).min(w * 0.2);
    let right_x = w - margin_x;
    let top_y = (h * 0.06).clamp(32.0, 96.0);
    let bottom_limit = h - (h * 0.045).clamp(24.0, 72.0);
    let line_gap = 10.0_f32;
    let staff_h = line_gap * 5.0;
    let staff_pitch = staff_h + 52.0;
    let usable_w = right_x - margin_x;
    if usable_w < 64.0 {
        return;
    }
    let mut staff_top = top_y;
    while staff_top + staff_h <= bottom_limit {
        for i in 0..6 {
            let ly = staff_top + i as f32 * line_gap;
            push_clipped_line(geom, [margin_x, ly], [right_x, ly], b, false, 1.0);
        }
        push_clipped_line(
            geom,
            [margin_x, staff_top],
            [margin_x, staff_top + staff_h],
            b,
            true,
            1.4,
        );
        push_clipped_line(
            geom,
            [right_x, staff_top],
            [right_x, staff_top + staff_h],
            b,
            true,
            1.4,
        );
        for m in 1..4 {
            let mx = margin_x + usable_w * (m as f32 / 4.0);
            push_clipped_line(
                geom,
                [mx, staff_top],
                [mx, staff_top + staff_h],
                b,
                true,
                1.0,
            );
        }
        for (idx, letter) in ["T", "A", "B"].iter().enumerate() {
            geom.labels.push(PaperLabel {
                x: margin_x + 7.0,
                y: staff_top + 4.0 + idx as f32 * 14.5,
                font_size: 11.0,
                text: letter,
                accent: true,
            });
        }
        staff_top += staff_pitch;
    }
}

fn push_storyboard_template(geom: &mut PaperGeometry, w: f32, h: f32) {
    let b = (w, h);
    let margin_x = (w * 0.05).clamp(24.0, 64.0);
    let right_x = w - margin_x;
    let top_y = (h * 0.045).clamp(28.0, 68.0);
    let bottom_y = h - (h * 0.04).clamp(20.0, 56.0);
    let body_top = top_y + 44.0;
    if right_x - margin_x < 160.0 || bottom_y - body_top < 160.0 {
        return;
    }
    geom.labels.push(PaperLabel {
        x: margin_x,
        y: top_y,
        font_size: 20.0,
        text: "STORYBOARD",
        accent: true,
    });
    push_clipped_line(
        geom,
        [margin_x, top_y + 28.0],
        [right_x, top_y + 28.0],
        b,
        true,
        1.6,
    );

    let (cols, rows) = if w > h {
        (3_usize, 2_usize)
    } else {
        (2_usize, 3_usize)
    };
    let col_gap = 24.0_f32;
    let row_gap = 22.0_f32;
    let slot_w = ((right_x - margin_x) - (cols - 1) as f32 * col_gap) / cols as f32;
    let slot_h = ((bottom_y - body_top) - (rows - 1) as f32 * row_gap) / rows as f32;
    let scene_labels = [
        "SCENE 1", "SCENE 2", "SCENE 3", "SCENE 4", "SCENE 5", "SCENE 6",
    ];
    let caption_h = (slot_h * 0.34).clamp(36.0, 96.0);
    let max_frame_h = (slot_h - caption_h - 18.0).max(24.0);
    let frame_w = slot_w.min(max_frame_h * (16.0 / 9.0));
    let frame_h = frame_w * (9.0 / 16.0);

    for r in 0..rows {
        for c in 0..cols {
            let idx = r * cols + c;
            let sx = margin_x + c as f32 * (slot_w + col_gap);
            let sy = body_top + r as f32 * (slot_h + row_gap);
            let fx = sx + (slot_w - frame_w) * 0.5;
            let fy = sy + 16.0;
            if let Some(&label) = scene_labels.get(idx) {
                geom.labels.push(PaperLabel {
                    x: fx,
                    y: sy,
                    font_size: 11.0,
                    text: label,
                    accent: true,
                });
            }
            push_clipped_rect(geom, [fx, fy, fx + frame_w, fy + frame_h], b, true, 1.4);
            let cap_top = fy + frame_h + 18.0;
            let cap_bottom = sy + slot_h;
            let line_step = ((cap_bottom - cap_top) / 2.5).clamp(16.0, 26.0);
            for line_idx in 0..3 {
                let ly = cap_top + line_idx as f32 * line_step;
                if ly > cap_bottom {
                    break;
                }
                push_clipped_line(geom, [fx, ly], [fx + frame_w, ly], b, false, 0.9);
            }
        }
    }
}

fn push_coordinate_grid_template(geom: &mut PaperGeometry, w: f32, h: f32) {
    let b = (w, h);
    let step = 32.0_f32;
    if w < step * 2.0 || h < step * 2.0 {
        return;
    }
    let cx = ((w * 0.5) / step).round() * step;
    let cy = ((h * 0.5) / step).round() * step;
    let cx = cx.clamp(step, w - step);
    let cy = cy.clamp(step, h - step);

    let mut x = cx - step;
    while x > 0.0 {
        push_clipped_line(geom, [x, 0.0], [x, h], b, false, 0.75);
        push_clipped_line(geom, [x, cy - 5.0], [x, cy + 5.0], b, true, 1.15);
        x -= step;
    }
    let mut x = cx + step;
    while x < w {
        push_clipped_line(geom, [x, 0.0], [x, h], b, false, 0.75);
        push_clipped_line(geom, [x, cy - 5.0], [x, cy + 5.0], b, true, 1.15);
        x += step;
    }
    let mut y = cy - step;
    while y > 0.0 {
        push_clipped_line(geom, [0.0, y], [w, y], b, false, 0.75);
        push_clipped_line(geom, [cx - 5.0, y], [cx + 5.0, y], b, true, 1.15);
        y -= step;
    }
    let mut y = cy + step;
    while y < h {
        push_clipped_line(geom, [0.0, y], [w, y], b, false, 0.75);
        push_clipped_line(geom, [cx - 5.0, y], [cx + 5.0, y], b, true, 1.15);
        y += step;
    }

    push_clipped_line(geom, [0.0, cy], [w, cy], b, true, 1.8);
    push_clipped_line(geom, [cx, 0.0], [cx, h], b, true, 1.8);

    // Axis arrowheads at the positive ends (+X right, +Y top).
    push_clipped_line(geom, [w - 14.0, cy - 6.0], [w - 2.0, cy], b, true, 1.5);
    push_clipped_line(geom, [w - 14.0, cy + 6.0], [w - 2.0, cy], b, true, 1.5);
    push_clipped_line(geom, [cx - 6.0, 14.0], [cx, 2.0], b, true, 1.5);
    push_clipped_line(geom, [cx + 6.0, 14.0], [cx, 2.0], b, true, 1.5);

    geom.labels.push(PaperLabel {
        x: (w - 24.0).max(4.0),
        y: (cy - 22.0).max(4.0),
        font_size: 13.0,
        text: "X",
        accent: true,
    });
    geom.labels.push(PaperLabel {
        x: (cx + 10.0).min(w - 16.0),
        y: 8.0,
        font_size: 13.0,
        text: "Y",
        accent: true,
    });
}

/// Paper surface tint presets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PaperColor {
    WarmCream,
    #[default]
    PureWhite,
    DarkSlate,
    Sepia,
    LightGray,
    YellowPaper,
    SageGreen,
    MistBlue,
    SoftRose,
    WarmNight,
    DeepNavy,
    OledBlack,
}

impl PaperColor {
    pub const ALL: &[Self] = &[
        // Light & classic e-reader surfaces
        Self::PureWhite,
        Self::WarmCream,
        Self::Sepia,
        Self::LightGray,
        // Subtle muted stationery tints
        Self::YellowPaper,
        Self::SageGreen,
        Self::MistBlue,
        Self::SoftRose,
        // Dark & night-reading surfaces
        Self::DarkSlate,
        Self::WarmNight,
        Self::DeepNavy,
        Self::OledBlack,
    ];

    /// Returns `true` for dark and night-reading paper surfaces.
    #[must_use]
    pub const fn is_dark(self) -> bool {
        matches!(
            self,
            Self::DarkSlate | Self::WarmNight | Self::DeepNavy | Self::OledBlack
        )
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::WarmCream => "Warm Cream",
            Self::PureWhite => "Pure White",
            Self::DarkSlate => "Dark Slate",
            Self::Sepia => "Sepia",
            Self::LightGray => "Light Gray",
            Self::YellowPaper => "Yellow Paper",
            Self::SageGreen => "Sage Green",
            Self::MistBlue => "Mist Blue",
            Self::SoftRose => "Soft Rose",
            Self::WarmNight => "Warm Night",
            Self::DeepNavy => "Deep Navy",
            Self::OledBlack => "OLED Black",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::WarmCream => {
                "Low-glare ivory paper tint designed for comfortable long reading and writing sessions."
            }
            Self::PureWhite => {
                "High-contrast bright white sheet for crisp ink and vibrant highlighter colors."
            }
            Self::DarkSlate => "Dark mode charcoal sheet engineered for low-light environments.",
            Self::Sepia => {
                "Classic warm book-page tone that softens glare for extended reading and note-taking."
            }
            Self::LightGray => {
                "Neutral light gray sheet inspired by matte e-paper for reduced screen brightness."
            }
            Self::YellowPaper => {
                "Soft muted yellow pad tint for clear contrast without harsh white glare."
            }
            Self::SageGreen => {
                "Gentle muted green surface that stays easy on the eyes during long study sessions."
            }
            Self::MistBlue => {
                "Calm cool blue tint suited for clean structured notes, diagrams, and math."
            }
            Self::SoftRose => {
                "Understated dusty blush stationery tint with a soft, warm feel for daily writing."
            }
            Self::WarmNight => {
                "Warm dark sepia surface crafted for relaxed evening reading and low-light writing."
            }
            Self::DeepNavy => {
                "Subdued midnight blue dark sheet for high-contrast light ink and diagrams."
            }
            Self::OledBlack => {
                "Near-black low-glare surface designed for dim rooms and crisp light ink."
            }
        }
    }

    pub fn background_color(self) -> Color {
        match self {
            Self::WarmCream => Color::from_rgba8(0xFC, 0xF9, 0xF0, 0xFF),
            Self::PureWhite => Color::from_rgba8(0xFF, 0xFF, 0xFF, 0xFF),
            Self::DarkSlate => Color::from_rgba8(0x22, 0x25, 0x2A, 0xFF),
            Self::Sepia => Color::from_rgba8(0xF2, 0xE8, 0xD2, 0xFF),
            Self::LightGray => Color::from_rgba8(0xEC, 0xED, 0xF0, 0xFF),
            Self::YellowPaper => Color::from_rgba8(0xFB, 0xF1, 0xC7, 0xFF),
            Self::SageGreen => Color::from_rgba8(0xE5, 0xEF, 0xE7, 0xFF),
            Self::MistBlue => Color::from_rgba8(0xE6, 0xEE, 0xF6, 0xFF),
            Self::SoftRose => Color::from_rgba8(0xF5, 0xEB, 0xED, 0xFF),
            Self::WarmNight => Color::from_rgba8(0x26, 0x21, 0x1C, 0xFF),
            Self::DeepNavy => Color::from_rgba8(0x1B, 0x24, 0x33, 0xFF),
            Self::OledBlack => Color::from_rgba8(0x10, 0x11, 0x14, 0xFF),
        }
    }

    pub fn line_color(self) -> Color {
        match self {
            Self::WarmCream => Color::from_rgba8(0xDD, 0xD6, 0xC7, 0xFF),
            Self::PureWhite => Color::from_rgba8(0xDC, 0xE1, 0xE8, 0xFF),
            Self::DarkSlate => Color::from_rgba8(0x36, 0x3B, 0x43, 0xFF),
            Self::Sepia => Color::from_rgba8(0xD5, 0xC8, 0xAE, 0xFF),
            Self::LightGray => Color::from_rgba8(0xCF, 0xD3, 0xDA, 0xFF),
            Self::YellowPaper => Color::from_rgba8(0xDC, 0xD0, 0x9F, 0xFF),
            Self::SageGreen => Color::from_rgba8(0xC2, 0xD4, 0xC6, 0xFF),
            Self::MistBlue => Color::from_rgba8(0xC2, 0xD1, 0xE0, 0xFF),
            Self::SoftRose => Color::from_rgba8(0xDA, 0xC7, 0xCB, 0xFF),
            Self::WarmNight => Color::from_rgba8(0x3D, 0x35, 0x2E, 0xFF),
            Self::DeepNavy => Color::from_rgba8(0x2E, 0x3B, 0x50, 0xFF),
            Self::OledBlack => Color::from_rgba8(0x26, 0x29, 0x30, 0xFF),
        }
    }

    pub fn margin_color(self) -> Color {
        match self {
            Self::WarmCream | Self::PureWhite => Color::from_rgba8(0xE0, 0x8B, 0x8B, 0xD8),
            Self::Sepia => Color::from_rgba8(0xCE, 0x84, 0x7C, 0xD8),
            Self::LightGray => Color::from_rgba8(0xCC, 0x86, 0x86, 0xD8),
            Self::YellowPaper => Color::from_rgba8(0xD9, 0x7F, 0x7F, 0xD8),
            Self::SageGreen => Color::from_rgba8(0xBC, 0x83, 0x83, 0xD8),
            Self::MistBlue => Color::from_rgba8(0xC2, 0x83, 0x8A, 0xD8),
            Self::SoftRose => Color::from_rgba8(0xC9, 0x7E, 0x88, 0xD8),
            Self::DarkSlate => Color::from_rgba8(0x9E, 0x52, 0x52, 0xD8),
            Self::WarmNight => Color::from_rgba8(0x95, 0x54, 0x4B, 0xD8),
            Self::DeepNavy => Color::from_rgba8(0x96, 0x54, 0x5D, 0xD8),
            Self::OledBlack => Color::from_rgba8(0x85, 0x48, 0x48, 0xD8),
        }
    }
}

/// Pen engine styles.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PenKind {
    #[default]
    FountainPen,
    BallPen,
    BrushPen,
    Highlighter,
    Pencil,
}

impl PenKind {
    pub const ALL: &[Self] = &[
        Self::FountainPen,
        Self::BallPen,
        Self::BrushPen,
        Self::Highlighter,
        Self::Pencil,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::FountainPen => "Fountain Pen",
            Self::BallPen => "Ball Pen",
            Self::BrushPen => "Brush Pen",
            Self::Highlighter => "Highlighter",
            Self::Pencil => "Pencil",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::FountainPen => "Fountain",
            Self::BallPen => "Ball",
            Self::BrushPen => "Brush",
            Self::Highlighter => "Highlight",
            Self::Pencil => "Pencil",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::FountainPen => {
                "Direction- and pressure-sensitive calligraphic nib that creates expressive thick-and-thin strokes. Draw and hold at the end to snap shapes or straighten lines."
            }
            Self::BallPen => {
                "Consistent rollerball tip for uniform everyday handwriting, formulas, and technical notes. Draw and hold at the end to snap shapes or straighten lines."
            }
            Self::BrushPen => {
                "Flexible art brush tip with wide pressure and stylus-tilt modulation. Draw and hold at the end to snap shapes or straighten lines."
            }
            Self::Highlighter => {
                "Flat chisel marker with squared ends aligned to each stroke; dark ink underneath stays sharp and legible. Draw a line, then hold at the end to straighten it."
            }
            Self::Pencil => {
                "Textured graphite lead with natural pressure shading and wide stylus tilt angle response. Draw and hold at the end to snap shapes or straighten lines."
            }
        }
    }

    pub const fn index(self) -> usize {
        match self {
            Self::FountainPen => 0,
            Self::BallPen => 1,
            Self::BrushPen => 2,
            Self::Highlighter => 3,
            Self::Pencil => 4,
        }
    }
}

/// Eraser behavior modes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum EraserMode {
    #[default]
    StrokeEraser,
    PrecisionEraser,
}

impl EraserMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::StrokeEraser => "Stroke Eraser",
            Self::PrecisionEraser => "Precision Eraser",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::StrokeEraser => {
                "Removes an entire ink stroke the moment the eraser touches any part of it."
            }
            Self::PrecisionEraser => {
                "Erases only the exact section touched, cleanly splitting strokes and rebuilding tapered tips."
            }
        }
    }
}

/// Highlighter drawing modes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum HighlighterMode {
    #[default]
    Freehand,
    Straight,
}

impl HighlighterMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Freehand => "Freehand Highlighter",
            Self::Straight => "Straight Highlighter",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Freehand => {
                "Follows your hand freely for curved highlights, circles, and organic annotations."
            }
            Self::Straight => {
                "Locks each highlight into a crisp straight line from start to finish—ideal for underlining or highlighting text lines."
            }
        }
    }
}

/// Live stroke stabilization algorithms.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum StabilizerMode {
    None,
    #[default]
    OneEuro,
    PulledString,
    ExponentialMovingAverage,
    GaussianWindow,
    CircularBuffer,
    ModeledSpring,
    CurvedBezier,
    SimpleDirect,
}

impl StabilizerMode {
    pub const ALL: &[Self] = &[
        Self::CircularBuffer,
        Self::ModeledSpring,
        Self::CurvedBezier,
        Self::SimpleDirect,
        Self::OneEuro,
        Self::PulledString,
        Self::ExponentialMovingAverage,
        Self::GaussianWindow,
        Self::None,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::None => "Off",
            Self::OneEuro => "1€ Adaptive",
            Self::PulledString => "Pulled String",
            Self::ExponentialMovingAverage => "EMA Catch-Up",
            Self::GaussianWindow => "Gaussian Window",
            Self::CircularBuffer => "Circular Buffer",
            Self::ModeledSpring => "Modeled Spring-Mass",
            Self::CurvedBezier => "Curved Cubic Spline",
            Self::SimpleDirect => "Simple Direct",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::OneEuro => {
                "Speed-adaptive low-pass filter: removes hand tremor on slow strokes while staying instant on fast strokes."
            }
            Self::PulledString => {
                "Tethers the ink tip behind your cursor on a virtual string for deliberate curves and line art."
            }
            Self::ExponentialMovingAverage => {
                "Smooths input with exponential momentum and glides to the pen tip at stroke end."
            }
            Self::GaussianWindow => {
                "Applies a symmetric bell-curve moving window for uniform, silk-like curve polishing."
            }
            Self::CircularBuffer => {
                "Circular event buffer averaging (Arithmetic Mean or Velocity Gaussian) with optional Deadzone/Inertia preprocessing and C1 quadratic spline finalization."
            }
            Self::ModeledSpring => {
                "Three-stage physical stroke modeler combining velocity wobble filtering, 180 Hz spring-mass tip dynamics, and arc-projected stylus state."
            }
            Self::CurvedBezier => {
                "Sliding 4-point Catmull-Rom to C1 cubic Bézier curve builder with adaptive flatness subdivision."
            }
            Self::SimpleDirect => {
                "Low-latency direct segment builder with sub-pixel noise filtering and linear pressure interpolation."
            }
            Self::None => {
                "Bypasses live stabilization filters for raw 1:1 hardware cursor tracking."
            }
        }
    }
}

/// Curated 1-click stroke stabilization presets exposed in the Pen settings drawer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum StabilizationPreset {
    Adaptive,
    #[serde(alias = "QuickNotes")]
    ModeledSpring,
    #[serde(alias = "PrecisionPulledString")]
    CurvedBezier,
    #[default]
    #[serde(alias = "ArithmeticBuffer20")]
    ArithmeticBuffer10,
    #[serde(alias = "RawUnfiltered")]
    SimpleDirect,
}

impl StabilizationPreset {
    pub const ALL: &[Self] = &[
        Self::Adaptive,
        Self::ModeledSpring,
        Self::CurvedBezier,
        Self::ArithmeticBuffer10,
        Self::SimpleDirect,
    ];

    /// The 4 stabilization presets available to the engine and CLI alongside percentage strength.
    pub const UI_STYLES: &[Self] = &[
        Self::Adaptive,
        Self::ModeledSpring,
        Self::CurvedBezier,
        Self::ArithmeticBuffer10,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Adaptive => "Adaptive Handwriting",
            Self::ModeledSpring => "Modeled Spring-Mass",
            Self::CurvedBezier => "Curved Cubic Spline",
            Self::ArithmeticBuffer10 => "Averaged Buffer",
            Self::SimpleDirect => "Off (Direct 1:1)",
        }
    }

    pub const fn badge(self) -> &'static str {
        match self {
            Self::Adaptive => "Speed-Adaptive · Sharp Turns",
            Self::ModeledSpring => "180 Hz Spring · Fluid",
            Self::CurvedBezier => "4-Knot Catmull · Silky",
            Self::ArithmeticBuffer10 => "Circular Buffer · Classic",
            Self::SimpleDirect => "1:1 Direct · Zero Lag",
        }
    }

    pub const fn description(self) -> &'static str {
        match self {
            Self::Adaptive => {
                "Smooths slow precision strokes while reacting instantly during fast writing so sharp corners stay crisp."
            }
            Self::ModeledSpring => {
                "Dampens slow-speed hand tremor while pulling a spring-mass virtual nib with natural momentum."
            }
            Self::CurvedBezier => {
                "Fits continuous C1 cubic Bézier curves through a sliding 4-point window for flowing cursive and smooth curves."
            }
            Self::ArithmeticBuffer10 => {
                "Uniformly averages recent samples in a circular buffer and finishes the tail with a smooth C1 spline."
            }
            Self::SimpleDirect => {
                "Connects pointer samples directly with sub-pixel noise filtering and zero corner rounding."
            }
        }
    }

    /// Default smoothing strength (`0.0..=1.0`) for this style.
    pub const fn default_strength(self) -> f32 {
        match self {
            Self::Adaptive => SmoothingConfig::DEFAULT_ADAPTIVE_STRENGTH,
            Self::ModeledSpring => 0.50,
            Self::CurvedBezier => 0.55,
            Self::ArithmeticBuffer10 => SmoothingConfig::DEFAULT_SMOOTHING_STRENGTH,
            Self::SimpleDirect => 0.0,
        }
    }

    /// Builds a [`SmoothingConfig`] for this preset at the given normalized `strength` (`0.0..=1.0`).
    pub fn to_smoothing_config_with_strength(self, strength: f32) -> SmoothingConfig {
        let s = if strength.is_finite() {
            strength.clamp(0.0, 1.0)
        } else {
            self.default_strength()
        };
        let base = SmoothingConfig::classic_arithmetic_buffer_base();
        match self {
            Self::Adaptive => SmoothingConfig {
                stabilizer_mode: StabilizerMode::OneEuro,
                stabilizer_strength: s,
                catmull_rom_subdivision: false,
                spline_tension: 0.5,
                adjust_for_zoom: true,
                catch_up: false,
                catch_up_on_end: true,
                streamline_amount: (0.30 * s).clamp(0.0, 0.32),
                prediction_ms: 0.0,
                ..base
            },
            Self::ModeledSpring => SmoothingConfig {
                stabilizer_mode: StabilizerMode::ModeledSpring,
                stabilizer_strength: s,
                catmull_rom_subdivision: false,
                spline_tension: 0.5,
                adjust_for_zoom: true,
                catch_up: true,
                catch_up_on_end: true,
                streamline_amount: 0.0,
                prediction_ms: if s > SmoothingConfig::SMOOTHING_OFF_EPSILON {
                    4.0 * s
                } else {
                    0.0
                },
                ..base
            },
            Self::CurvedBezier => SmoothingConfig {
                stabilizer_mode: StabilizerMode::CurvedBezier,
                stabilizer_strength: s,
                catmull_rom_subdivision: false,
                spline_tension: 0.5,
                adjust_for_zoom: true,
                catch_up: false,
                catch_up_on_end: true,
                streamline_amount: (0.22 * s).clamp(0.0, 0.25),
                prediction_ms: 0.0,
                ..base
            },
            Self::ArithmeticBuffer10 => SmoothingConfig {
                stabilizer_mode: StabilizerMode::CircularBuffer,
                stabilizer_strength: s,
                buffer_averaging: BufferAveraging::ArithmeticMean,
                buffer_preprocessor: BufferPreprocessor::None,
                buffer_size: SmoothingConfig::buffer_size_for_strength(s),
                buffer_finalize_stroke: true,
                catch_up_on_end: true,
                catmull_rom_subdivision: false,
                streamline_amount: 0.0,
                prediction_ms: 0.0,
                adjust_for_zoom: false,
                ..base
            },
            Self::SimpleDirect => SmoothingConfig {
                stabilizer_mode: StabilizerMode::SimpleDirect,
                stabilizer_strength: 0.0,
                catmull_rom_subdivision: false,
                spline_tension: 0.0,
                adjust_for_zoom: true,
                catch_up: false,
                catch_up_on_end: false,
                streamline_amount: 0.0,
                prediction_ms: 0.0,
                buffer_averaging: BufferAveraging::None,
                buffer_preprocessor: BufferPreprocessor::None,
                buffer_finalize_stroke: false,
                ..base
            },
        }
    }

    pub fn to_smoothing_config(self) -> SmoothingConfig {
        self.to_smoothing_config_with_strength(self.default_strength())
    }

    pub fn from_smoothing_config(cfg: &SmoothingConfig) -> Self {
        match cfg.stabilizer_mode {
            StabilizerMode::OneEuro => Self::Adaptive,
            StabilizerMode::CircularBuffer => {
                if cfg.buffer_averaging == BufferAveraging::None
                    && cfg.buffer_preprocessor == BufferPreprocessor::None
                {
                    Self::SimpleDirect
                } else {
                    Self::ArithmeticBuffer10
                }
            }
            StabilizerMode::ModeledSpring | StabilizerMode::ExponentialMovingAverage => {
                Self::ModeledSpring
            }
            StabilizerMode::CurvedBezier
            | StabilizerMode::GaussianWindow
            | StabilizerMode::PulledString => Self::CurvedBezier,
            StabilizerMode::SimpleDirect | StabilizerMode::None => Self::SimpleDirect,
        }
    }
}

/// Averaging backend used when [`StabilizerMode::CircularBuffer`] is active.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BufferAveraging {
    #[default]
    ArithmeticMean,
    VelocityGaussian,
    None,
}

impl BufferAveraging {
    pub const ALL: &[Self] = &[Self::None, Self::ArithmeticMean, Self::VelocityGaussian];

    pub fn label(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::ArithmeticMean => "Arithmetic mean",
            Self::VelocityGaussian => "Velocity based Gaussian weights",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::None => {
                "Disables coordinate averaging while still applying any active preprocessor and optional stroke finalization."
            }
            Self::ArithmeticMean => {
                "Uniformly averages the last N samples in a circular buffer pre-filled on pen down for calm, consistent lines."
            }
            Self::VelocityGaussian => {
                "Weights recent pointer samples with a Gaussian falloff scaled by pointer velocity and sigma."
            }
        }
    }
}

/// Optional spatial/physics preprocessor stage before [`BufferAveraging`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BufferPreprocessor {
    #[default]
    None,
    Deadzone,
    Inertia,
}

impl BufferPreprocessor {
    pub const ALL: &[Self] = &[Self::None, Self::Deadzone, Self::Inertia];

    pub fn label(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::Deadzone => "Deadzone",
            Self::Inertia => "Inertia",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::None => {
                "Feeds raw pointer positions directly into the averaging buffer without pre-filtering."
            }
            Self::Deadzone => {
                "Ignores jitter inside a radial deadzone until movement exits the circle; supports sharp-corner cusp detection."
            }
            Self::Inertia => {
                "Models virtual stylus mass and surface drag as a damped spring pulled toward the cursor."
            }
        }
    }
}

/// Stabilization, spline subdivision, fairing, and tip prediction parameters.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SmoothingConfig {
    pub stabilizer_mode: StabilizerMode,
    pub stabilizer_strength: f32,
    pub catmull_rom_subdivision: bool,
    pub spline_tension: f32,
    pub adjust_for_zoom: bool,
    pub catch_up: bool,
    pub catch_up_on_end: bool,
    pub streamline_amount: f32,
    pub prediction_ms: f32,
    pub buffer_averaging: BufferAveraging,
    pub buffer_preprocessor: BufferPreprocessor,
    pub buffer_size: u16,
    pub buffer_sigma: f32,
    pub buffer_deadzone_radius: f32,
    pub buffer_cusp_detection: bool,
    pub buffer_drag: f32,
    pub buffer_mass: f32,
    pub buffer_finalize_stroke: bool,
}

impl Default for SmoothingConfig {
    fn default() -> Self {
        Self::input_stabilization_default()
    }
}

impl SmoothingConfig {
    /// Threshold below which smoothing behaves as direct 1:1 tracking (`Off`).
    pub const SMOOTHING_OFF_EPSILON: f32 = 0.005;
    /// Default adaptive smoothing strength (`25%`) balancing tremor reduction and crisp corners.
    pub const DEFAULT_ADAPTIVE_STRENGTH: f32 = 0.25;
    /// Maximum arithmetic circular-buffer window (`100%` smoothing).
    pub const MAX_ARITHMETIC_BUFFER_SIZE: u16 = 20;
    /// Default smoothing strength (`50%`, corresponding to arithmetic buffer size `10`).
    pub const DEFAULT_SMOOTHING_STRENGTH: f32 = 0.50;

    const fn classic_arithmetic_buffer_base() -> Self {
        Self {
            stabilizer_mode: StabilizerMode::CircularBuffer,
            stabilizer_strength: 0.5,
            catmull_rom_subdivision: false,
            spline_tension: 0.0,
            adjust_for_zoom: false,
            catch_up: false,
            catch_up_on_end: true,
            streamline_amount: 0.0,
            prediction_ms: 0.0,
            buffer_averaging: BufferAveraging::ArithmeticMean,
            buffer_preprocessor: BufferPreprocessor::None,
            buffer_size: 10,
            buffer_sigma: 0.5,
            buffer_deadzone_radius: 1.3,
            buffer_cusp_detection: true,
            buffer_drag: 0.4,
            buffer_mass: 5.0,
            buffer_finalize_stroke: true,
        }
    }

    /// Maps normalized smoothing strength (`0.0..=1.0`) onto a circular buffer size (`2..=20`),
    /// where `50%` maps to `10` and `100%` maps to `20`.
    pub fn buffer_size_for_strength(strength: f32) -> u16 {
        let s = if strength.is_finite() {
            strength.clamp(0.0, 1.0)
        } else {
            Self::DEFAULT_SMOOTHING_STRENGTH
        };
        ((s * f32::from(Self::MAX_ARITHMETIC_BUFFER_SIZE)).round() as u16)
            .clamp(2, Self::MAX_ARITHMETIC_BUFFER_SIZE)
    }

    /// Classic circular-buffer configuration (`Arithmetic mean`, buffer size `10`,
    /// preprocessor `None`, `Finalize the stroke` enabled).
    pub fn classic_arithmetic_buffer() -> Self {
        Self::classic_arithmetic_buffer_base()
    }

    /// Default input stabilization configuration (`Arithmetic mean` circular buffer at `50%` / window `10`).
    pub fn input_stabilization_default() -> Self {
        StabilizationPreset::ArithmeticBuffer10.to_smoothing_config()
    }

    /// Maps this configuration onto the closest curated [`StabilizationPreset`].
    pub fn preset(&self) -> StabilizationPreset {
        StabilizationPreset::from_smoothing_config(self)
    }

    /// Returns `true` when smoothing is disabled or zero-strength (`1:1` direct tracking).
    pub fn is_smoothing_disabled(&self) -> bool {
        let clean = self.sanitized();
        match clean.stabilizer_mode {
            StabilizerMode::None | StabilizerMode::SimpleDirect => true,
            StabilizerMode::CircularBuffer => {
                !clean.is_buffer_active()
                    || clean.stabilizer_strength <= Self::SMOOTHING_OFF_EPSILON
            }
            _ => clean.stabilizer_strength <= Self::SMOOTHING_OFF_EPSILON,
        }
    }

    /// Effective normalized smoothing strength (`0.0..=1.0`), returning `0.0` when disabled.
    pub fn effective_strength(&self) -> f32 {
        if self.is_smoothing_disabled() {
            0.0
        } else {
            self.sanitized().stabilizer_strength
        }
    }

    /// Effective smoothing strength as a rounded whole-number percentage (`0..=100`).
    pub fn strength_percent(&self) -> u8 {
        (self.effective_strength() * 100.0)
            .round()
            .clamp(0.0, 100.0) as u8
    }

    /// Plain-English explanation of how the given normalized smoothing strength affects writing feel.
    pub fn strength_guidance(strength: f32) -> &'static str {
        let s = if strength.is_finite() {
            strength.clamp(0.0, 1.0)
        } else {
            Self::DEFAULT_SMOOTHING_STRENGTH
        };
        if s <= Self::SMOOTHING_OFF_EPSILON {
            "Off — 1:1 direct tracking with zero lag and exact sharp corners."
        } else if s <= 0.35 {
            "Light — ideal for fast handwriting, preserving sharp turns while trimming micro-jitter."
        } else if s <= 0.65 {
            "Balanced — smooth everyday writing with responsive corner tracking."
        } else {
            "Strong — maximum steadiness for deliberate curves, diagrams, and precision lines."
        }
    }

    /// Returns `true` when either an averaging method or a preprocessor is enabled.
    pub fn is_buffer_active(&self) -> bool {
        self.stabilizer_mode == StabilizerMode::CircularBuffer
            && (self.buffer_averaging != BufferAveraging::None
                || self.buffer_preprocessor != BufferPreprocessor::None)
    }

    /// Concise summary label describing the active stabilization pipeline and key parameters.
    pub fn stabilization_summary(&self) -> String {
        let clean = self.sanitized();
        if clean.stabilizer_mode == StabilizerMode::CircularBuffer && !clean.is_buffer_active() {
            return "None".to_string();
        }
        if clean.is_smoothing_disabled() {
            return "Off (Direct 1:1)".to_string();
        }
        if clean.stabilizer_mode != StabilizerMode::CircularBuffer {
            return format!("{} · {}%", clean.preset().label(), clean.strength_percent());
        }
        let avg_part = match clean.buffer_averaging {
            BufferAveraging::None => None,
            BufferAveraging::ArithmeticMean => {
                Some(format!("Arithmetic mean ({})", clean.buffer_size))
            }
            BufferAveraging::VelocityGaussian => {
                Some(format!("Velocity Gaussian (σ {:.2})", clean.buffer_sigma))
            }
        };
        let pre_part = match clean.buffer_preprocessor {
            BufferPreprocessor::None => None,
            BufferPreprocessor::Deadzone => {
                Some(format!("Deadzone ({:.2})", clean.buffer_deadzone_radius))
            }
            BufferPreprocessor::Inertia => Some(format!(
                "Inertia ({:.2}, {:.1})",
                clean.buffer_drag, clean.buffer_mass
            )),
        };
        let base = match (avg_part, pre_part) {
            (Some(a), Some(p)) => format!("{a} + {p}"),
            (Some(a), None) => a,
            (None, Some(p)) => p,
            (None, None) => "None".to_string(),
        };
        format!("{base} · {}%", clean.strength_percent())
    }

    pub fn sanitized(&self) -> Self {
        let clamp = |v: f32, lo: f32, hi: f32, d: f32| {
            if v.is_finite() { v.clamp(lo, hi) } else { d }
        };
        Self {
            stabilizer_mode: self.stabilizer_mode,
            stabilizer_strength: clamp(self.stabilizer_strength, 0.0, 1.0, 0.45),
            catmull_rom_subdivision: self.catmull_rom_subdivision,
            spline_tension: clamp(self.spline_tension, 0.0, 1.0, 0.5),
            adjust_for_zoom: self.adjust_for_zoom,
            catch_up: self.catch_up,
            catch_up_on_end: self.catch_up_on_end,
            streamline_amount: clamp(self.streamline_amount, 0.0, 1.0, 0.25),
            prediction_ms: clamp(self.prediction_ms, 0.0, 32.0, 8.0),
            buffer_averaging: self.buffer_averaging,
            buffer_preprocessor: self.buffer_preprocessor,
            buffer_size: self.buffer_size.clamp(2, 100),
            buffer_sigma: clamp(self.buffer_sigma, 0.05, 5.0, 0.5),
            buffer_deadzone_radius: clamp(self.buffer_deadzone_radius, 0.1, 50.0, 1.3),
            buffer_cusp_detection: self.buffer_cusp_detection,
            buffer_drag: clamp(self.buffer_drag, 0.0, 1.0, 0.4),
            buffer_mass: clamp(self.buffer_mass, 1.0, 30.0, 5.0),
            buffer_finalize_stroke: self.buffer_finalize_stroke,
        }
    }

    /// Returns `true` when two smoothing configs represent the exact same stabilization setup.
    pub fn approx_eq(&self, other: &Self) -> bool {
        if self.is_smoothing_disabled() && other.is_smoothing_disabled() {
            return true;
        }
        let a = self.sanitized();
        let b = other.sanitized();
        a.stabilizer_mode == b.stabilizer_mode
            && a.buffer_averaging == b.buffer_averaging
            && a.buffer_preprocessor == b.buffer_preprocessor
            && a.catmull_rom_subdivision == b.catmull_rom_subdivision
            && a.adjust_for_zoom == b.adjust_for_zoom
            && a.catch_up == b.catch_up
            && a.catch_up_on_end == b.catch_up_on_end
            && a.buffer_cusp_detection == b.buffer_cusp_detection
            && a.buffer_finalize_stroke == b.buffer_finalize_stroke
            && a.buffer_size == b.buffer_size
            && approx_eq_f32(a.stabilizer_strength, b.stabilizer_strength, 0.002)
            && approx_eq_f32(a.spline_tension, b.spline_tension, 0.002)
            && approx_eq_f32(a.streamline_amount, b.streamline_amount, 0.002)
            && approx_eq_f32(a.prediction_ms, b.prediction_ms, 0.05)
            && approx_eq_f32(a.buffer_sigma, b.buffer_sigma, 0.002)
            && approx_eq_f32(a.buffer_deadzone_radius, b.buffer_deadzone_radius, 0.05)
            && approx_eq_f32(a.buffer_drag, b.buffer_drag, 0.002)
            && approx_eq_f32(a.buffer_mass, b.buffer_mass, 0.05)
    }
}

#[inline]
fn approx_eq_f32(a: f32, b: f32, eps: f32) -> bool {
    a.is_finite() && b.is_finite() && (a - b).abs() <= eps
}

/// Built-in pressure response curve presets.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PressureCurvePreset {
    Linear,
    GentleStart,
    Soft,
    Firm,
    SCurve,
    Constant,
}

impl PressureCurvePreset {
    pub const ALL: &[Self] = &[
        Self::Linear,
        Self::GentleStart,
        Self::Soft,
        Self::Firm,
        Self::SCurve,
        Self::Constant,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Linear => "Linear",
            Self::GentleStart => "Gentle Start",
            Self::Soft => "Soft",
            Self::Firm => "Firm",
            Self::SCurve => "S-Curve",
            Self::Constant => "Constant",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Linear => {
                "Direct 1:1 response between physical stylus force and stroke thickness."
            }
            Self::GentleStart => {
                "Light touches draw fine, delicate lines; the stroke widens naturally at normal writing pressure."
            }
            Self::Soft => "Reaches full stroke width with a lighter touch to reduce hand fatigue.",
            Self::Firm => {
                "Requires deliberate downward pressure before widening, ideal for heavy-handed writers."
            }
            Self::SCurve => {
                "Gentle transitions at both light and heavy extremes with responsive midrange control."
            }
            Self::Constant => "Locks output to a fixed full level regardless of stylus pressure.",
        }
    }
}

fn quick_notes_smoothing() -> SmoothingConfig {
    SmoothingConfig {
        stabilizer_mode: StabilizerMode::OneEuro,
        stabilizer_strength: 0.28,
        catmull_rom_subdivision: true,
        spline_tension: 0.5,
        adjust_for_zoom: true,
        catch_up: true,
        catch_up_on_end: true,
        streamline_amount: 0.12,
        prediction_ms: 8.0,
        ..SmoothingConfig::default()
    }
}

fn calligraphy_silky_smoothing() -> SmoothingConfig {
    SmoothingConfig {
        stabilizer_mode: StabilizerMode::GaussianWindow,
        stabilizer_strength: 0.70,
        catmull_rom_subdivision: true,
        spline_tension: 0.5,
        adjust_for_zoom: true,
        catch_up: true,
        catch_up_on_end: true,
        streamline_amount: 0.55,
        prediction_ms: 10.0,
        ..SmoothingConfig::default()
    }
}

fn velocity_gaussian_smoothing() -> SmoothingConfig {
    SmoothingConfig {
        stabilizer_mode: StabilizerMode::CircularBuffer,
        buffer_averaging: BufferAveraging::VelocityGaussian,
        ..SmoothingConfig::classic_arithmetic_buffer()
    }
}

fn pulled_string_smoothing() -> SmoothingConfig {
    SmoothingConfig {
        stabilizer_mode: StabilizerMode::PulledString,
        stabilizer_strength: 0.30,
        catmull_rom_subdivision: true,
        spline_tension: 0.45,
        adjust_for_zoom: true,
        catch_up: false,
        catch_up_on_end: true,
        streamline_amount: 0.20,
        prediction_ms: 4.0,
        ..SmoothingConfig::default()
    }
}

/// Curated ready-to-write pen presets pairing nib physics and stroke stabilization.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PenPreset {
    FountainEveryday,
    FountainCalligraphy,
    FountainFineSketch,
    BallpointFine,
    BallpointGel,
    BallpointBold,
    BrushFude,
    BrushSoftWash,
    HighlighterNarrow,
    HighlighterBroad,
    PencilSketch,
    PencilShading,
}

impl PenPreset {
    pub const ALL: &[Self] = &[
        Self::FountainEveryday,
        Self::FountainCalligraphy,
        Self::FountainFineSketch,
        Self::BallpointFine,
        Self::BallpointGel,
        Self::BallpointBold,
        Self::BrushFude,
        Self::BrushSoftWash,
        Self::HighlighterNarrow,
        Self::HighlighterBroad,
        Self::PencilSketch,
        Self::PencilShading,
    ];

    const FOUNTAIN_LIST: &[Self] = &[
        Self::FountainEveryday,
        Self::FountainCalligraphy,
        Self::FountainFineSketch,
    ];
    const BALL_LIST: &[Self] = &[Self::BallpointFine, Self::BallpointGel, Self::BallpointBold];
    const BRUSH_LIST: &[Self] = &[Self::BrushFude, Self::BrushSoftWash];
    const HIGHLIGHTER_LIST: &[Self] = &[Self::HighlighterNarrow, Self::HighlighterBroad];
    const PENCIL_LIST: &[Self] = &[Self::PencilSketch, Self::PencilShading];

    pub fn for_kind(kind: PenKind) -> &'static [Self] {
        match kind {
            PenKind::FountainPen => Self::FOUNTAIN_LIST,
            PenKind::BallPen => Self::BALL_LIST,
            PenKind::BrushPen => Self::BRUSH_LIST,
            PenKind::Highlighter => Self::HIGHLIGHTER_LIST,
            PenKind::Pencil => Self::PENCIL_LIST,
        }
    }

    pub fn kind(self) -> PenKind {
        match self {
            Self::FountainEveryday | Self::FountainCalligraphy | Self::FountainFineSketch => {
                PenKind::FountainPen
            }
            Self::BallpointFine | Self::BallpointGel | Self::BallpointBold => PenKind::BallPen,
            Self::BrushFude | Self::BrushSoftWash => PenKind::BrushPen,
            Self::HighlighterNarrow | Self::HighlighterBroad => PenKind::Highlighter,
            Self::PencilSketch | Self::PencilShading => PenKind::Pencil,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::FountainEveryday => "Everyday Fountain",
            Self::FountainCalligraphy => "Broad Calligraphy",
            Self::FountainFineSketch => "Fine Technical Nib",
            Self::BallpointFine => "Fine 0.5mm Ball",
            Self::BallpointGel => "Smooth Gel Note",
            Self::BallpointBold => "Bold Roller Marker",
            Self::BrushFude => "Fude Brush Pen",
            Self::BrushSoftWash => "Broad Art Brush",
            Self::HighlighterNarrow => "Narrow Text Marker",
            Self::HighlighterBroad => "Wide Passage Highlighter",
            Self::PencilSketch => "HB Graphite Pencil",
            Self::PencilShading => "2B Tilted Shader",
        }
    }

    pub fn badge(self) -> &'static str {
        match self {
            Self::FountainEveryday => "4.5 pt · Balanced",
            Self::FountainCalligraphy => "8.0 pt · Silky Ribbon",
            Self::FountainFineSketch => "2.4 pt · Crisp",
            Self::BallpointFine => "2.2 pt · Fine",
            Self::BallpointGel => "3.2 pt · Everyday",
            Self::BallpointBold => "5.6 pt · Pulled String",
            Self::BrushFude => "12.0 pt · Expressive",
            Self::BrushSoftWash => "22.0 pt · Silky Tilt",
            Self::HighlighterNarrow => "14.0 pt · Precise",
            Self::HighlighterBroad => "24.0 pt · Standard",
            Self::PencilSketch => "2.8 pt · Graphite",
            Self::PencilShading => "8.0 pt · Wide Tilt",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::FountainEveryday => {
                "Balanced calligraphic nib with subtle directional flair and Adaptive Handwriting smoothing for daily notes."
            }
            Self::FountainCalligraphy => {
                "Wide flat nib paired with silky Gaussian smoothing for ribbon-like headers and cursive flourishes."
            }
            Self::FountainFineSketch => {
                "Crisp fine fountain tip with firm pressure response for neat annotations and margins."
            }
            Self::BallpointFine => {
                "Ultra-consistent fine rollerball line ideal for formulas, small labels, and compact grids."
            }
            Self::BallpointGel => {
                "Classic smooth ballpoint with Adaptive Handwriting smoothing for effortless everyday writing."
            }
            Self::BallpointBold => {
                "Thick steady marker line with Pulled-String stabilization for bold diagrams and underlines."
            }
            Self::BrushFude => {
                "Responsive tapered brush responding dynamically to pressure and stylus tilt with smooth circular buffering."
            }
            Self::BrushSoftWash => {
                "Wide, velvety art brush with heavy smoothing and expressive tilt-flattening."
            }
            Self::HighlighterNarrow => {
                "Compact flat chisel marker with Velocity Gaussian smoothing calibrated for highlighting single lines of text."
            }
            Self::HighlighterBroad => {
                "Standard translucent chisel highlighter with Multiply blend so dark ink underneath never washes out."
            }
            Self::PencilSketch => {
                "Textured graphite lead with natural light-touch transparency and crisp sketch response."
            }
            Self::PencilShading => {
                "Soft wide pencil tip that fans smoothly into grainy shading when the stylus is tilted."
            }
        }
    }

    pub fn settings(self) -> PenSettings {
        match self {
            Self::FountainEveryday => PenSettings::fountain_pen(),
            Self::FountainCalligraphy => PenSettings {
                size: 8.0,
                nib_flatness: 0.68,
                nib_angle_deg: -40.0,
                pressure_size_min: 0.24,
                smoothing: calligraphy_silky_smoothing(),
                pressure_curve: PressureCurve::from_preset(PressureCurvePreset::SCurve),
                ..PenSettings::fountain_pen()
            },
            Self::FountainFineSketch => PenSettings {
                size: 2.4,
                nib_flatness: 0.22,
                nib_angle_deg: -30.0,
                pressure_size_min: 0.42,
                smoothing: quick_notes_smoothing(),
                pressure_curve: PressureCurve::from_preset(PressureCurvePreset::Firm),
                ..PenSettings::fountain_pen()
            },
            Self::BallpointFine => PenSettings {
                size: 2.2,
                nib_flatness: 0.0,
                pressure_enabled: false,
                smoothing: quick_notes_smoothing(),
                ..PenSettings::ball_pen()
            },
            Self::BallpointGel => PenSettings::ball_pen(),
            Self::BallpointBold => PenSettings {
                size: 5.6,
                nib_flatness: 0.0,
                pressure_enabled: false,
                smoothing: pulled_string_smoothing(),
                ..PenSettings::ball_pen()
            },
            Self::BrushFude => PenSettings::brush_pen(),
            Self::BrushSoftWash => PenSettings {
                size: 22.0,
                opacity: 0.88,
                hardness: 0.72,
                nib_flatness: 0.28,
                tilt_sensitivity: 0.85,
                smoothing: calligraphy_silky_smoothing(),
                pressure_curve: PressureCurve::from_preset(PressureCurvePreset::Soft),
                ..PenSettings::brush_pen()
            },
            Self::HighlighterNarrow => PenSettings {
                size: 14.0,
                nib_flatness: 0.65,
                smoothing: velocity_gaussian_smoothing(),
                ..PenSettings::highlighter()
            },
            Self::HighlighterBroad => PenSettings::highlighter(),
            Self::PencilSketch => PenSettings::pencil(),
            Self::PencilShading => PenSettings {
                size: 8.0,
                opacity: 0.72,
                tilt_sensitivity: 1.0,
                ..PenSettings::pencil()
            },
        }
    }

    pub fn apply_preserving_color(self, current_color: Color) -> PenSettings {
        let mut s = self.settings();
        s.color = current_color.sanitized();
        s
    }

    pub fn matching(pen: &PenSettings) -> Option<Self> {
        let clean = pen.sanitized();
        Self::for_kind(clean.kind).iter().copied().find(|&preset| {
            let ref_pen = preset.settings();
            (clean.size - ref_pen.size).abs() <= 0.25
                && (clean.nib_flatness - ref_pen.nib_flatness).abs() <= 0.04
                && clean.pressure_enabled == ref_pen.pressure_enabled
                && clean.smoothing.stabilizer_mode == ref_pen.smoothing.stabilizer_mode
        })
    }
}

/// Monotone cubic Hermite (Fritsch-Carlson) response curve mapping raw stylus pressure `0..=1`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PressureCurve {
    pub points: Vec<[f32; 2]>,
}

impl Default for PressureCurve {
    fn default() -> Self {
        Self::from_preset(PressureCurvePreset::Linear)
    }
}

impl PressureCurve {
    pub const MAX_POINTS: usize = 16;

    pub fn from_preset(preset: PressureCurvePreset) -> Self {
        let pts = match preset {
            PressureCurvePreset::Linear => vec![[0.0, 0.0], [1.0, 1.0]],
            PressureCurvePreset::GentleStart => vec![
                [0.0, 0.0],
                [0.1, 0.03],
                [0.25, 0.12],
                [0.5, 0.48],
                [0.75, 0.80],
                [1.0, 1.0],
            ],
            PressureCurvePreset::Soft => {
                vec![
                    [0.0, 0.0],
                    [0.06, 0.10],
                    [0.28, 0.62],
                    [0.62, 0.88],
                    [1.0, 1.0],
                ]
            }
            PressureCurvePreset::Firm => vec![[0.0, 0.0], [0.4, 0.16], [0.75, 0.54], [1.0, 1.0]],
            PressureCurvePreset::SCurve => vec![
                [0.0, 0.0],
                [0.25, 0.14],
                [0.5, 0.5],
                [0.75, 0.86],
                [1.0, 1.0],
            ],
            PressureCurvePreset::Constant => vec![[0.0, 0.75], [1.0, 0.75]],
        };
        Self::new(pts)
    }

    pub fn new(raw_points: Vec<[f32; 2]>) -> Self {
        let mut pts: Vec<[f32; 2]> = raw_points
            .into_iter()
            .filter(|p| p[0].is_finite() && p[1].is_finite())
            .take(Self::MAX_POINTS)
            .map(|p| [p[0].clamp(0.0, 1.0), p[1].clamp(0.0, 1.0)])
            .collect();

        if pts.len() < 2 {
            return Self {
                points: vec![[0.0, 0.0], [1.0, 1.0]],
            };
        }

        pts.sort_by(|a, b| a[0].total_cmp(&b[0]));

        // Deduplicate nearly-identical x positions while keeping endpoints bounded.
        let mut clean: Vec<[f32; 2]> = Vec::with_capacity(pts.len());
        for pt in pts {
            if let Some(last) = clean.last_mut()
                && (pt[0] - last[0]).abs() < 1e-4
            {
                last[1] = pt[1];
                continue;
            }
            clean.push(pt);
        }

        if clean.len() < 2 {
            let y = clean.first().map_or(0.5, |p| p[1]);
            clean = vec![[0.0, y], [1.0, y]];
        }
        if let Some(first) = clean.first_mut() {
            first[0] = 0.0;
        }
        if let Some(last) = clean.last_mut() {
            last[0] = 1.0;
        }
        Self { points: clean }
    }

    pub fn is_linear(&self) -> bool {
        self.points.len() == 2
            && (self.points[0][0] - 0.0).abs() < 1e-4
            && (self.points[0][1] - 0.0).abs() < 1e-4
            && (self.points[1][0] - 1.0).abs() < 1e-4
            && (self.points[1][1] - 1.0).abs() < 1e-4
    }

    /// Returns `true` when two pressure curves contain matching control points.
    pub fn approx_eq(&self, other: &Self) -> bool {
        let a = Self::new(self.points.clone());
        let b = Self::new(other.points.clone());
        a.points.len() == b.points.len()
            && a.points
                .iter()
                .zip(b.points.iter())
                .all(|(p, q)| approx_eq_f32(p[0], q[0], 0.002) && approx_eq_f32(p[1], q[1], 0.002))
    }

    /// Evaluates the pressure curve using Fritsch-Carlson monotone cubic Hermite interpolation.
    pub fn eval(&self, pressure: f32) -> f32 {
        let p = if pressure.is_finite() {
            pressure.clamp(0.0, 1.0)
        } else {
            1.0
        };
        let pts = &self.points;
        let n = pts.len();
        if n == 0 {
            return p;
        }
        if n == 1 {
            return pts[0][1].clamp(0.0, 1.0);
        }
        if p <= pts[0][0] {
            return pts[0][1].clamp(0.0, 1.0);
        }
        if p >= pts[n - 1][0] {
            return pts[n - 1][1].clamp(0.0, 1.0);
        }

        let mut h = Vec::with_capacity(n - 1);
        let mut delta = Vec::with_capacity(n - 1);
        for i in 0..(n - 1) {
            let dx = (pts[i + 1][0] - pts[i][0]).max(1e-5);
            let dy = pts[i + 1][1] - pts[i][1];
            h.push(dx);
            delta.push(dy / dx);
        }

        let mut m = vec![0.0_f32; n];
        m[0] = delta[0];
        m[n - 1] = delta[n - 2];
        for i in 1..(n - 1) {
            if delta[i - 1] * delta[i] <= 0.0 {
                m[i] = 0.0;
            } else {
                m[i] = 0.5 * (delta[i - 1] + delta[i]);
            }
        }

        // Fritsch-Carlson monotonicity clamp.
        for i in 0..(n - 1) {
            if delta[i].abs() < 1e-6 {
                m[i] = 0.0;
                m[i + 1] = 0.0;
            } else {
                let alpha = m[i] / delta[i];
                let beta = m[i + 1] / delta[i];
                let norm_sq = alpha * alpha + beta * beta;
                if norm_sq > 9.0 {
                    let tau = 3.0 / norm_sq.sqrt();
                    m[i] = tau * alpha * delta[i];
                    m[i + 1] = tau * beta * delta[i];
                }
            }
        }

        let seg = (0..(n - 1))
            .find(|&i| p >= pts[i][0] && p <= pts[i + 1][0])
            .unwrap_or(n - 2);
        let dx = h[seg];
        let t = ((p - pts[seg][0]) / dx).clamp(0.0, 1.0);
        let t2 = t * t;
        let t3 = t2 * t;
        let h00 = 2.0 * t3 - 3.0 * t2 + 1.0;
        let h10 = t3 - 2.0 * t2 + t;
        let h01 = -2.0 * t3 + 3.0 * t2;
        let h11 = t3 - t2;

        let y =
            h00 * pts[seg][1] + h10 * dx * m[seg] + h01 * pts[seg + 1][1] + h11 * dx * m[seg + 1];
        if y.is_finite() { y.clamp(0.0, 1.0) } else { p }
    }
}

/// Complete configuration for an ink or highlighter pen.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PenSettings {
    pub kind: PenKind,
    pub color: Color,
    pub size: f32,
    pub opacity: f32,
    pub hardness: f32,
    pub pressure_enabled: bool,
    /// Stroke width at zero pressure as a fraction of `size`; lower values make pressure changes more visible.
    pub pressure_size_min: f32,
    /// Minimum ink color strength at light stylus pressure, clamped to keep strokes readable.
    /// Retains its serialized legacy name for saved-document compatibility.
    pub pressure_opacity_min: f32,
    pub velocity_pressure_simulation: bool,
    pub tilt_sensitivity: f32,
    pub nib_flatness: f32,
    pub nib_angle_deg: f32,
    pub start_taper_px: f32,
    pub end_taper_px: f32,
    pub smoothing: SmoothingConfig,
    pub pressure_curve: PressureCurve,
}

impl Default for PenSettings {
    fn default() -> Self {
        Self::fountain_pen()
    }
}

impl PenSettings {
    pub fn for_kind(kind: PenKind) -> Self {
        match kind {
            PenKind::FountainPen => Self::fountain_pen(),
            PenKind::BallPen => Self::ball_pen(),
            PenKind::BrushPen => Self::brush_pen(),
            PenKind::Highlighter => Self::highlighter(),
            PenKind::Pencil => Self::pencil(),
        }
    }

    pub fn fountain_pen() -> Self {
        Self {
            kind: PenKind::FountainPen,
            color: INK_PALETTE[1].color,
            size: 4.5,
            opacity: 1.0,
            hardness: 0.95,
            pressure_enabled: true,
            pressure_size_min: 0.10,
            pressure_opacity_min: 0.50,
            velocity_pressure_simulation: true,
            tilt_sensitivity: 0.25,
            nib_flatness: 0.68,
            nib_angle_deg: -35.0,
            start_taper_px: 0.0,
            end_taper_px: 0.0,
            smoothing: SmoothingConfig::default(),
            pressure_curve: PressureCurve::from_preset(PressureCurvePreset::GentleStart),
        }
    }

    pub fn ball_pen() -> Self {
        Self {
            kind: PenKind::BallPen,
            color: INK_PALETTE[2].color,
            size: 3.2,
            opacity: 1.0,
            hardness: 0.98,
            pressure_enabled: true,
            pressure_size_min: 0.30,
            pressure_opacity_min: 0.50,
            velocity_pressure_simulation: false,
            tilt_sensitivity: 0.0,
            nib_flatness: 0.0,
            nib_angle_deg: 0.0,
            start_taper_px: 0.0,
            end_taper_px: 0.0,
            smoothing: SmoothingConfig::default(),
            pressure_curve: PressureCurve::from_preset(PressureCurvePreset::GentleStart),
        }
    }

    pub fn brush_pen() -> Self {
        Self {
            kind: PenKind::BrushPen,
            color: INK_PALETTE[1].color,
            size: 12.0,
            opacity: 1.0,
            hardness: 0.88,
            pressure_enabled: true,
            pressure_size_min: 0.06,
            pressure_opacity_min: 0.50,
            velocity_pressure_simulation: true,
            tilt_sensitivity: 0.85,
            nib_flatness: 0.15,
            nib_angle_deg: -30.0,
            start_taper_px: 0.0,
            end_taper_px: 0.0,
            smoothing: SmoothingConfig::default(),
            pressure_curve: PressureCurve::from_preset(PressureCurvePreset::GentleStart),
        }
    }

    pub fn highlighter() -> Self {
        Self {
            kind: PenKind::Highlighter,
            color: HIGHLIGHTER_PALETTE[0].color,
            size: 24.0,
            opacity: 0.42,
            hardness: 0.94,
            pressure_enabled: false,
            pressure_size_min: 0.92,
            pressure_opacity_min: 1.0,
            velocity_pressure_simulation: false,
            tilt_sensitivity: 0.0,
            nib_flatness: 0.68,
            nib_angle_deg: -25.0,
            start_taper_px: 0.0,
            end_taper_px: 0.0,
            smoothing: SmoothingConfig::default(),
            pressure_curve: PressureCurve::from_preset(PressureCurvePreset::Constant),
        }
    }

    pub fn pencil() -> Self {
        Self {
            kind: PenKind::Pencil,
            color: Color::from_rgba8(0x6A, 0x6A, 0x6A, 0xFF),
            size: 2.8,
            opacity: 0.78,
            hardness: 0.72,
            pressure_enabled: true,
            pressure_size_min: 0.25,
            pressure_opacity_min: 0.35,
            velocity_pressure_simulation: true,
            tilt_sensitivity: 0.90,
            nib_flatness: 0.25,
            nib_angle_deg: -35.0,
            start_taper_px: 0.0,
            end_taper_px: 0.0,
            smoothing: SmoothingConfig::default(),
            pressure_curve: PressureCurve::from_preset(PressureCurvePreset::GentleStart),
        }
    }

    pub fn sanitized(&self) -> Self {
        let clamp = |v: f32, lo: f32, hi: f32, d: f32| {
            if v.is_finite() { v.clamp(lo, hi) } else { d }
        };
        let (op_min_floor, op_min_fallback) = if matches!(self.kind, PenKind::Pencil) {
            (0.15, 0.35)
        } else {
            (0.45, 0.50)
        };
        Self {
            kind: self.kind,
            color: self.color.sanitized(),
            size: clamp(self.size, 0.5, 120.0, 4.0),
            opacity: clamp(self.opacity, 0.05, 1.0, 1.0),
            hardness: clamp(self.hardness, 0.0, 1.0, 0.9),
            pressure_enabled: self.pressure_enabled,
            pressure_size_min: clamp(self.pressure_size_min, 0.0, 1.0, 0.25),
            pressure_opacity_min: clamp(
                self.pressure_opacity_min,
                op_min_floor,
                1.0,
                op_min_fallback,
            ),
            velocity_pressure_simulation: self.velocity_pressure_simulation,
            tilt_sensitivity: clamp(self.tilt_sensitivity, 0.0, 1.0, 0.25),
            nib_flatness: clamp(self.nib_flatness, 0.0, 0.9, 0.0),
            nib_angle_deg: clamp(self.nib_angle_deg, -180.0, 180.0, 0.0),
            start_taper_px: clamp(self.start_taper_px, 0.0, 100.0, 0.0),
            end_taper_px: clamp(self.end_taper_px, 0.0, 100.0, 0.0),
            smoothing: self.smoothing.sanitized(),
            pressure_curve: PressureCurve::new(self.pressure_curve.points.clone()),
        }
    }
}

fn is_zero_f32(v: &f32) -> bool {
    *v == 0.0
}

fn is_zero_f64(v: &f64) -> bool {
    *v == 0.0
}

/// One captured input sample along a stroke.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StrokeSample {
    pub x: f64,
    pub y: f64,
    pub pressure: f32,
    #[serde(default, skip_serializing_if = "is_zero_f32")]
    pub tilt_x: f32,
    #[serde(default, skip_serializing_if = "is_zero_f32")]
    pub tilt_y: f32,
    #[serde(default, skip_serializing_if = "is_zero_f32")]
    pub rotation: f32,
    #[serde(default, skip_serializing_if = "is_zero_f64")]
    pub time_ms: f64,
}

impl StrokeSample {
    #[inline]
    pub fn from_xy_pressure(x: f64, y: f64, pressure: f32) -> Self {
        Self {
            x,
            y,
            pressure,
            tilt_x: 0.0,
            tilt_y: 0.0,
            rotation: 0.0,
            time_ms: 0.0,
        }
        .sanitized()
    }

    #[inline]
    pub fn point(self) -> Point {
        Point::new(self.x, self.y)
    }

    #[inline]
    pub fn sanitized(self) -> Self {
        let f32_clean = |v: f32, lo: f32, hi: f32, d: f32| {
            if v.is_finite() { v.clamp(lo, hi) } else { d }
        };
        let rot = if self.rotation.is_finite() {
            let r = self.rotation.rem_euclid(360.0);
            if r >= 360.0 { 0.0 } else { r }
        } else {
            0.0
        };
        Self {
            x: if self.x.is_finite() {
                self.x.clamp(-1e6, 1e6)
            } else {
                0.0
            },
            y: if self.y.is_finite() {
                self.y.clamp(-1e6, 1e6)
            } else {
                0.0
            },
            pressure: f32_clean(self.pressure, 0.0, 1.0, 1.0),
            tilt_x: f32_clean(self.tilt_x, -90.0, 90.0, 0.0),
            tilt_y: f32_clean(self.tilt_y, -90.0, 90.0, 0.0),
            rotation: rot,
            time_ms: if self.time_ms.is_finite() && self.time_ms >= 0.0 {
                self.time_ms
            } else {
                0.0
            },
        }
    }

    /// Quantizes this sample onto a fixed lossless-visual grid for compact storage & canonical hashing.
    pub fn quantize(self) -> QuantizedSample {
        let s = self.sanitized();
        let rot_cdeg = ((f64::from(s.rotation) * 100.0).round() as i32).rem_euclid(36_000) as u16;
        QuantizedSample {
            x_centipx: (s.x * 100.0).round() as i64,
            y_centipx: (s.y * 100.0).round() as i64,
            pressure_q16: (f64::from(s.pressure) * 65535.0)
                .round()
                .clamp(0.0, 65535.0) as u16,
            tilt_x_cdeg: (f64::from(s.tilt_x) * 100.0).round().clamp(-9000.0, 9000.0) as i16,
            tilt_y_cdeg: (f64::from(s.tilt_y) * 100.0).round().clamp(-9000.0, 9000.0) as i16,
            rot_cdeg,
            time_ms: s.time_ms.clamp(0.0, 1e12).round() as u64,
        }
    }

    /// Reconstructs a `StrokeSample` from its quantized storage representation.
    pub fn from_quantized(q: QuantizedSample) -> Self {
        Self {
            x: (q.x_centipx as f64) / 100.0,
            y: (q.y_centipx as f64) / 100.0,
            pressure: f32::from(q.pressure_q16) / 65535.0,
            tilt_x: f32::from(q.tilt_x_cdeg) / 100.0,
            tilt_y: f32::from(q.tilt_y_cdeg) / 100.0,
            rotation: f32::from(q.rot_cdeg) / 100.0,
            time_ms: q.time_ms as f64,
        }
        .sanitized()
    }
}

/// Fixed-point sample representation shared by binary `.ncraft` v2 encoding and canonical sync hashing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QuantizedSample {
    pub x_centipx: i64,
    pub y_centipx: i64,
    pub pressure_q16: u16,
    pub tilt_x_cdeg: i16,
    pub tilt_y_cdeg: i16,
    pub rot_cdeg: u16,
    pub time_ms: u64,
}

/// Computes an inflated bounding rectangle covering all samples and max pen radius.
pub fn compute_stroke_bounds(points: &[StrokeSample], size: f32) -> Rect {
    let base = Rect::from_point_iter(points.iter().map(|s| s.point()));
    let pad = f64::from(if size.is_finite() { size.max(1.0) } else { 4.0 }) * 0.75 + 2.0;
    base.inflated(pad)
}

#[derive(Deserialize)]
struct InkStrokeWire {
    id: StrokeId,
    pen: PenSettings,
    #[serde(default)]
    raw_points: Arc<Vec<StrokeSample>>,
    #[serde(default)]
    smoothed_points: Arc<Vec<StrokeSample>>,
    #[serde(default)]
    bounds: Option<Rect>,
    #[serde(default)]
    z_order: u64,
    #[serde(default)]
    group_id: u64,
}

/// One committed ink stroke in a PaperCraft page.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct InkStroke {
    pub id: StrokeId,
    pub pen: PenSettings,
    #[serde(skip_serializing)]
    pub raw_points: Arc<Vec<StrokeSample>>,
    pub smoothed_points: Arc<Vec<StrokeSample>>,
    #[serde(skip_serializing)]
    pub bounds: Rect,
    /// Monotonic per-page creation draw order (`0` indicates legacy default layer order).
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub z_order: u64,
    /// Persistent page-local group membership (`0` means ungrouped).
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub group_id: u64,
}

impl<'de> Deserialize<'de> for InkStroke {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let wire = InkStrokeWire::deserialize(deserializer)?;
        let pen = wire.pen.sanitized();
        let bounds = wire
            .bounds
            .unwrap_or_else(|| compute_stroke_bounds(&wire.smoothed_points, pen.size));
        Ok(Self {
            id: wire.id,
            pen,
            raw_points: wire.raw_points,
            smoothed_points: wire.smoothed_points,
            bounds,
            z_order: wire.z_order,
            group_id: wire.group_id,
        })
    }
}

impl InkStroke {
    pub fn new(
        id: StrokeId,
        pen: PenSettings,
        raw_points: Vec<StrokeSample>,
        smoothed_points: Vec<StrokeSample>,
    ) -> Self {
        let pen = pen.sanitized();
        let bounds = compute_stroke_bounds(&smoothed_points, pen.size);
        Self {
            id,
            pen,
            raw_points: Arc::new(raw_points),
            smoothed_points: Arc::new(smoothed_points),
            bounds,
            z_order: 0,
            group_id: 0,
        }
    }

    /// Assigns an explicit per-page draw-order rank to this stroke.
    #[must_use]
    pub fn with_z_order(mut self, z_order: u64) -> Self {
        self.z_order = z_order;
        self
    }

    /// Assigns persistent group membership to this stroke (`0` means ungrouped).
    #[must_use]
    pub fn with_group_id(mut self, group_id: u64) -> Self {
        self.group_id = group_id;
        self
    }

    /// Returns a copy with sanitized pen settings and finite point coordinates.
    pub fn sanitized(&self) -> Self {
        let clean_pts = |pts: &[StrokeSample]| -> Vec<StrokeSample> {
            pts.iter()
                .map(|s| StrokeSample {
                    x: if s.x.is_finite() {
                        s.x.clamp(-1e6, 1e6)
                    } else {
                        0.0
                    },
                    y: if s.y.is_finite() {
                        s.y.clamp(-1e6, 1e6)
                    } else {
                        0.0
                    },
                    pressure: if s.pressure.is_finite() {
                        s.pressure.clamp(0.0, 1.0)
                    } else {
                        0.5
                    },
                    tilt_x: if s.tilt_x.is_finite() {
                        s.tilt_x.clamp(-90.0, 90.0)
                    } else {
                        0.0
                    },
                    tilt_y: if s.tilt_y.is_finite() {
                        s.tilt_y.clamp(-90.0, 90.0)
                    } else {
                        0.0
                    },
                    rotation: if s.rotation.is_finite() {
                        s.rotation.rem_euclid(360.0)
                    } else {
                        0.0
                    },
                    time_ms: s.time_ms,
                })
                .collect()
        };
        Self::new(
            self.id,
            self.pen.sanitized(),
            clean_pts(self.raw_points.as_slice()),
            clean_pts(self.smoothed_points.as_slice()),
        )
        .with_z_order(self.z_order)
        .with_group_id(self.group_id)
    }
}

fn is_false(value: &bool) -> bool {
    !*value
}

fn is_zero_u8(value: &u8) -> bool {
    *value == 0
}

fn is_zero_i64(value: &i64) -> bool {
    *value == 0
}

fn is_zero_u64(value: &u64) -> bool {
    *value == 0
}

/// Visual stacking band on a page (`Images -> Highlighters -> Foreground`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PageLayerBand {
    /// Raster images sit above paper/PDF backgrounds and below highlighters and foreground items.
    Image = 0,
    /// Highlighter strokes remain in an isolated layer behind normal ink, shapes, and text.
    Highlighter = 1,
    /// Normal ink strokes, geometric shapes, and rich text boxes interleaved in creation draw order.
    Foreground = 2,
}

/// Kind of drawable element on a page for layer-rank sorting and hit-test ranking.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LayerElementKind {
    Image,
    Highlighter,
    Ink,
    Text,
    Shape,
}

/// Totally-ordered sort key `(band, explicit_flag, legacy_tier, z_order, kind_tie, index)`
/// so greater values always paint later (higher / on top).
pub type LayerPaintRank = (u8, u8, u8, u64, u8, usize);

/// Contiguous paint batch produced after ordering all elements on a page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PagePaintStep {
    /// Sorted image indices in `page.images` (Band 0).
    Images(Vec<usize>),
    /// Sorted highlighter stroke indices in `page.strokes` (Band 1).
    Highlighters(Vec<usize>),
    /// Highlighter-mode geometric shape index in `page.shapes` (Band 1).
    HighlighterShape(usize),
    /// Contiguous run of non-highlighter stroke indices in `page.strokes` (Band 2).
    InkRun(Vec<usize>),
    /// Geometric shape index in `page.shapes` (Band 2).
    Shape(usize),
    /// Rich text item index in `page.texts` (Band 2).
    Text(usize),
}

/// Computes the canonical back-to-front draw rank for an element on a page.
#[must_use]
pub const fn element_layer_rank(
    kind: LayerElementKind,
    z_order: u64,
    index: usize,
) -> LayerPaintRank {
    let band = match kind {
        LayerElementKind::Image => PageLayerBand::Image as u8,
        LayerElementKind::Highlighter => PageLayerBand::Highlighter as u8,
        LayerElementKind::Ink | LayerElementKind::Text | LayerElementKind::Shape => {
            PageLayerBand::Foreground as u8
        }
    };
    let kind_tie = match kind {
        LayerElementKind::Image | LayerElementKind::Highlighter | LayerElementKind::Ink => 0,
        LayerElementKind::Text => 1,
        LayerElementKind::Shape => 2,
    };
    let explicit = if z_order > 0 { 1 } else { 0 };
    let legacy_tier = if explicit != 0 { 0 } else { kind_tie };
    (band, explicit, legacy_tier, z_order, kind_tie, index)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum HighlighterKind {
    Stroke = 0,
    Shape = 1,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ForegroundKind {
    Ink,
    Shape,
    Text,
}

/// Orders all elements in a page or sticker back-to-front using automatic draw order
/// with the fixed highlighter band (`Images -> Highlighters -> Foreground [Ink/Shape/Text]`).
pub fn page_paint_steps<St, Sh, Tx, Im>(
    strokes: &[St],
    shapes: &[Sh],
    texts: &[Tx],
    images: &[Im],
) -> Vec<PagePaintStep>
where
    St: std::borrow::Borrow<InkStroke>,
    Sh: std::borrow::Borrow<GeometricShape>,
    Tx: std::borrow::Borrow<TextItem>,
    Im: std::borrow::Borrow<PageImage>,
{
    let mut steps = Vec::new();

    if !images.is_empty() {
        let mut img_ranked: Vec<(LayerPaintRank, usize)> = images
            .iter()
            .enumerate()
            .map(|(idx, im)| {
                (
                    element_layer_rank(LayerElementKind::Image, im.borrow().z_order, idx),
                    idx,
                )
            })
            .collect();
        img_ranked.sort_unstable_by_key(|a| a.0);
        steps.push(PagePaintStep::Images(
            img_ranked.into_iter().map(|(_, idx)| idx).collect(),
        ));
    }

    let mut hl_ranked: Vec<(LayerPaintRank, HighlighterKind, usize)> = Vec::new();
    let mut fg_ranked: Vec<(LayerPaintRank, ForegroundKind, usize)> =
        Vec::with_capacity(strokes.len() + shapes.len() + texts.len());

    for (idx, st) in strokes.iter().enumerate() {
        let st = st.borrow();
        if st.pen.kind == PenKind::Highlighter {
            hl_ranked.push((
                element_layer_rank(LayerElementKind::Highlighter, st.z_order, idx),
                HighlighterKind::Stroke,
                idx,
            ));
        } else {
            fg_ranked.push((
                element_layer_rank(LayerElementKind::Ink, st.z_order, idx),
                ForegroundKind::Ink,
                idx,
            ));
        }
    }
    for (idx, sh) in shapes.iter().enumerate() {
        let sh = sh.borrow();
        if sh.is_highlighter {
            hl_ranked.push((
                element_layer_rank(LayerElementKind::Highlighter, sh.z_order, idx),
                HighlighterKind::Shape,
                idx,
            ));
        } else {
            fg_ranked.push((
                element_layer_rank(LayerElementKind::Shape, sh.z_order, idx),
                ForegroundKind::Shape,
                idx,
            ));
        }
    }
    for (idx, tx) in texts.iter().enumerate() {
        fg_ranked.push((
            element_layer_rank(LayerElementKind::Text, tx.borrow().z_order, idx),
            ForegroundKind::Text,
            idx,
        ));
    }

    if !hl_ranked.is_empty() {
        hl_ranked.sort_unstable_by_key(|a| (a.0, a.1 as u8));
        let mut hl_run: Vec<usize> = Vec::new();
        for (_, kind, idx) in hl_ranked {
            match kind {
                HighlighterKind::Stroke => hl_run.push(idx),
                HighlighterKind::Shape => {
                    if !hl_run.is_empty() {
                        steps.push(PagePaintStep::Highlighters(std::mem::take(&mut hl_run)));
                    }
                    steps.push(PagePaintStep::HighlighterShape(idx));
                }
            }
        }
        if !hl_run.is_empty() {
            steps.push(PagePaintStep::Highlighters(hl_run));
        }
    }

    if !fg_ranked.is_empty() {
        fg_ranked.sort_unstable_by_key(|a| a.0);
        let mut ink_run: Vec<usize> = Vec::new();
        for (_, kind, idx) in fg_ranked {
            match kind {
                ForegroundKind::Ink => ink_run.push(idx),
                ForegroundKind::Shape => {
                    if !ink_run.is_empty() {
                        steps.push(PagePaintStep::InkRun(std::mem::take(&mut ink_run)));
                    }
                    steps.push(PagePaintStep::Shape(idx));
                }
                ForegroundKind::Text => {
                    if !ink_run.is_empty() {
                        steps.push(PagePaintStep::InkRun(std::mem::take(&mut ink_run)));
                    }
                    steps.push(PagePaintStep::Text(idx));
                }
            }
        }
        if !ink_run.is_empty() {
            steps.push(PagePaintStep::InkRun(ink_run));
        }
    }

    steps
}

/// Returns the maximum `z_order` present across a page's slices.
pub fn max_z_order_across<St, Sh, Tx, Im>(
    strokes: &[St],
    shapes: &[Sh],
    texts: &[Tx],
    images: &[Im],
) -> u64
where
    St: std::borrow::Borrow<InkStroke>,
    Sh: std::borrow::Borrow<GeometricShape>,
    Tx: std::borrow::Borrow<TextItem>,
    Im: std::borrow::Borrow<PageImage>,
{
    let s_max = strokes
        .iter()
        .map(|s| s.borrow().z_order)
        .max()
        .unwrap_or(0);
    let sh_max = shapes.iter().map(|s| s.borrow().z_order).max().unwrap_or(0);
    let t_max = texts.iter().map(|t| t.borrow().z_order).max().unwrap_or(0);
    let im_max = images.iter().map(|i| i.borrow().z_order).max().unwrap_or(0);
    s_max.max(sh_max).max(t_max).max(im_max)
}

/// Maximum sanitized title length for a notebook.
pub const MAX_NOTEBOOK_TITLE_LEN: usize = 120;

/// Maximum length for a hierarchical library folder path (e.g. `"School/Math"`).
pub const MAX_FOLDER_PATH_CHARS: usize = 160;

/// Maximum nested folder depth in library paths.
pub const MAX_FOLDER_DEPTH: usize = 8;

/// Maximum number of explicitly tracked library folders in studio configuration.
pub const MAX_LIBRARY_FOLDERS: usize = 128;
/// Maximum Unicode scalar values allowed in a folder icon value (emoji cluster
/// or `lucide:<name>` preset token).
pub const MAX_FOLDER_ICON_CHARS: usize = 32;
/// Maximum UTF-8 bytes allowed in a folder icon value.
pub const MAX_FOLDER_ICON_BYTES: usize = 96;

/// Maximum number of tags attached to a single notebook.
pub const MAX_TAGS_PER_NOTEBOOK: usize = 16;

/// Maximum characters allowed per notebook tag.
pub const MAX_TAG_CHARS: usize = 32;

/// Maximum number of custom tag color entries tracked in studio configuration.
pub const MAX_LIBRARY_TAG_COLORS: usize = 256;

/// Maximum saved user custom paper templates.
pub const MAX_CUSTOM_TEMPLATES: usize = 24;

/// Maximum characters for a custom paper template display name.
pub const MAX_TEMPLATE_NAME_CHARS: usize = 48;

/// Maximum characters for a custom paper template identifier.
pub const MAX_TEMPLATE_ID_LEN: usize = 64;

/// Maximum PNG payload size for a reusable custom image template (3 MiB).
pub const MAX_CUSTOM_TEMPLATE_IMAGE_BYTES: usize = 3 * 1024 * 1024;

/// Maximum PDF payload size for a reusable custom PDF template (4 MiB).
pub const MAX_CUSTOM_TEMPLATE_PDF_BYTES: usize = 4 * 1024 * 1024;

/// Maximum embedded image templates stored on a single notebook document.
pub const MAX_DOCUMENT_IMAGE_TEMPLATES: usize = 24;

/// Maximum combined bytes for embedded custom image templates on a notebook (24 MiB).
pub const MAX_DOCUMENT_IMAGE_TEMPLATE_BYTES: usize = 24 * 1024 * 1024;

/// Maximum saved user custom notebook covers.
pub const MAX_CUSTOM_COVERS: usize = 24;

/// Maximum PNG payload size for a custom notebook cover image (3 MiB).
pub const MAX_CUSTOM_COVER_IMAGE_BYTES: usize = 3 * 1024 * 1024;

/// Maximum combined PNG bytes for all saved custom covers in studio preferences (24 MiB).
pub const MAX_CUSTOM_COVERS_TOTAL_BYTES: usize = 24 * 1024 * 1024;

mod arc_custom_template_bytes {
    use super::{MAX_CUSTOM_TEMPLATE_PDF_BYTES, deserialize_arc_base64, serialize_arc_base64};
    use serde::{Deserializer, Serializer};
    use std::sync::Arc;

    pub fn serialize<S>(bytes: &Arc<Vec<u8>>, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serialize_arc_base64(bytes, serializer)
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<Arc<Vec<u8>>, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserialize_arc_base64(
            deserializer,
            MAX_CUSTOM_TEMPLATE_PDF_BYTES,
            "custom template payload exceeds maximum limit",
        )
    }
}

fn default_notebook_title() -> String {
    "Quick Notes".to_string()
}

/// Sanitizes a notebook title by stripping control characters and bounding length.
pub fn sanitize_notebook_title(raw: &str) -> String {
    let cleaned: String = raw
        .trim()
        .chars()
        .filter(|ch| !ch.is_control())
        .take(MAX_NOTEBOOK_TITLE_LEN)
        .collect();
    if cleaned.trim().is_empty() {
        default_notebook_title()
    } else {
        cleaned.trim().to_string()
    }
}

/// Trims surrounding whitespace and strips a trailing ASCII case-insensitive `.pdf` suffix
/// without slicing inside a multi-byte UTF-8 character.
#[must_use]
pub fn strip_pdf_extension(name: &str) -> &str {
    let trimmed = name.trim();
    let bytes = trimmed.as_bytes();
    if bytes.len() >= 4 && bytes[bytes.len() - 4..].eq_ignore_ascii_case(b".pdf") {
        trimmed.get(..bytes.len() - 4).unwrap_or(trimmed)
    } else {
        trimmed
    }
}

/// Normalizes a nested library folder path (forward-slash delimited, no traversal segments).
#[must_use]
pub fn sanitize_folder_path(raw: &str) -> String {
    let normalized = raw.replace('\\', "/");
    let mut segments = Vec::new();
    for part in normalized.split('/') {
        let cleaned: String = part
            .trim()
            .chars()
            .filter(|ch| !ch.is_control())
            .take(48)
            .collect();
        let trimmed = cleaned.trim();
        if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
            continue;
        }
        segments.push(trimmed.to_string());
        if segments.len() >= MAX_FOLDER_DEPTH {
            break;
        }
    }
    let joined = segments.join("/");
    if joined.chars().count() > MAX_FOLDER_PATH_CHARS {
        let mut out = String::new();
        for seg in segments {
            let needed = seg.chars().count() + usize::from(!out.is_empty());
            if out.chars().count() + needed > MAX_FOLDER_PATH_CHARS {
                break;
            }
            if !out.is_empty() {
                out.push('/');
            }
            out.push_str(&seg);
        }
        out
    } else {
        joined
    }
}

/// Normalizes and case-insensitively deduplicates a list of explicit folder paths,
/// automatically ensuring parent folders exist for nested subfolders.
#[must_use]
pub fn sanitize_library_folders(raw: &[String]) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for entry in raw {
        let clean = sanitize_folder_path(entry);
        if clean.is_empty() {
            continue;
        }
        let mut prefix = String::new();
        for seg in clean.split('/') {
            if !prefix.is_empty() {
                prefix.push('/');
            }
            prefix.push_str(seg);
            if out.len() >= MAX_LIBRARY_FOLDERS {
                break;
            }
            let key = prefix.to_ascii_lowercase();
            if seen.insert(key) {
                out.push(prefix.clone());
            }
        }
        if out.len() >= MAX_LIBRARY_FOLDERS {
            break;
        }
    }
    out
}

/// Normalizes and case-insensitively deduplicates a list of explicit sticker collection paths,
/// automatically ensuring parent collections exist for nested subcollections without a count cap.
#[must_use]
pub fn sanitize_sticker_folders(raw: &[String]) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for entry in raw {
        let clean = sanitize_folder_path(entry);
        if clean.is_empty() {
            continue;
        }
        let mut prefix = String::new();
        for seg in clean.split('/') {
            if !prefix.is_empty() {
                prefix.push('/');
            }
            prefix.push_str(seg);
            let key = prefix.to_ascii_lowercase();
            if seen.insert(key) {
                out.push(prefix.clone());
            }
        }
    }
    out
}

/// Curated quick-pick colors for library folders (`(label, #RRGGBB)`).
pub const FOLDER_COLOR_PRESETS: &[(&str, &str)] = &[
    ("Blue", "#2563EB"),
    ("Teal", "#0D9488"),
    ("Green", "#16A34A"),
    ("Amber", "#D97706"),
    ("Orange", "#EA580C"),
    ("Red", "#DC2626"),
    ("Rose", "#DB2777"),
    ("Purple", "#7C3AED"),
];

/// Returns `Some("")` when `candidate` matches `prefix` case-insensitively,
/// `Some(relative_suffix)` when `candidate` is nested inside `prefix`, or `None` otherwise.
#[must_use]
pub fn folder_path_suffix(candidate: &str, prefix: &str) -> Option<String> {
    if candidate.is_empty() || prefix.is_empty() {
        return None;
    }
    if candidate.eq_ignore_ascii_case(prefix) {
        return Some(String::new());
    }
    let candidate_chars: Vec<char> = candidate.chars().collect();
    let prefix_chars: Vec<char> = prefix.chars().collect();
    if candidate_chars.len() <= prefix_chars.len() {
        return None;
    }
    let matches_head = candidate_chars[..prefix_chars.len()]
        .iter()
        .zip(&prefix_chars)
        .all(|(a, b)| a.eq_ignore_ascii_case(b));
    if matches_head && candidate_chars[prefix_chars.len()] == '/' {
        let rest: String = candidate_chars[prefix_chars.len() + 1..].iter().collect();
        return Some(rest);
    }
    None
}

fn sanitize_keyed_colors<F>(
    raw: &BTreeMap<String, Color>,
    max_entries: usize,
    mut normalize_key: F,
) -> BTreeMap<String, Color>
where
    F: FnMut(&str) -> Option<String>,
{
    let mut out = BTreeMap::new();
    for (raw_key, raw_color) in raw {
        let Some(key) = normalize_key(raw_key) else {
            continue;
        };
        if !out.contains_key(&key) && out.len() >= max_entries {
            break;
        }
        out.insert(key, raw_color.sanitized().with_alpha(1.0));
    }
    out
}

/// Normalizes folder color mappings to lowercase sanitized folder paths and finite opaque colors.
#[must_use]
pub fn sanitize_library_folder_colors(raw: &BTreeMap<String, Color>) -> BTreeMap<String, Color> {
    sanitize_keyed_colors(raw, MAX_LIBRARY_FOLDERS, |raw_path| {
        let clean = sanitize_folder_path(raw_path).to_ascii_lowercase();
        (!clean.is_empty()).then_some(clean)
    })
}

/// Validates and trims a single folder icon value (legacy emoji or `lucide:<name>` preset),
/// rejecting empty, path-separator, whitespace, control, or oversized values.
#[must_use]
pub fn sanitize_folder_icon(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > MAX_FOLDER_ICON_BYTES
        || trimmed.chars().count() > MAX_FOLDER_ICON_CHARS
        || trimmed
            .chars()
            .any(|ch| ch.is_control() || ch.is_whitespace() || matches!(ch, '/' | '\\'))
    {
        return None;
    }
    Some(trimmed.to_string())
}

/// Normalizes folder icon mappings to lowercase sanitized folder paths and bounded emoji strings.
#[must_use]
pub fn sanitize_library_folder_icons(raw: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for (raw_path, raw_icon) in raw {
        let key = sanitize_folder_path(raw_path).to_ascii_lowercase();
        if key.is_empty() {
            continue;
        }
        let Some(icon) = sanitize_folder_icon(raw_icon) else {
            continue;
        };
        if !out.contains_key(&key) && out.len() >= MAX_LIBRARY_FOLDERS {
            break;
        }
        out.insert(key, icon);
    }
    out
}

/// Normalizes tag color mappings to lowercase sanitized tag names and finite opaque colors.
#[must_use]
pub fn sanitize_library_tag_colors(raw: &BTreeMap<String, Color>) -> BTreeMap<String, Color> {
    sanitize_keyed_colors(raw, MAX_LIBRARY_TAG_COLORS, |raw_tag| {
        sanitize_notebook_tag(raw_tag).map(|clean| clean.to_ascii_lowercase())
    })
}

fn sanitize_custom_covers(raw: &[CustomNotebookCover]) -> Vec<CustomNotebookCover> {
    let mut cov_ids = std::collections::HashSet::new();
    let mut next_cov_seq = 1usize;
    let mut custom_covers = Vec::with_capacity(raw.len().min(MAX_CUSTOM_COVERS));
    let mut total_cov_bytes = 0usize;
    for raw_cov in raw.iter().take(MAX_CUSTOM_COVERS) {
        let Some(mut cov) = raw_cov.sanitized() else {
            continue;
        };
        let next_bytes = total_cov_bytes.saturating_add(cov.png_bytes.len());
        if next_bytes > MAX_CUSTOM_COVERS_TOTAL_BYTES {
            continue;
        }
        total_cov_bytes = next_bytes;
        if cov.id.is_empty() || !cov_ids.insert(cov.id.clone()) {
            loop {
                let candidate = format!("cov_{next_cov_seq}");
                next_cov_seq = next_cov_seq.saturating_add(1);
                if cov_ids.insert(candidate.clone()) {
                    cov.id = candidate;
                    break;
                }
            }
        }
        custom_covers.push(cov);
    }
    custom_covers
}

/// Sanitizes a single notebook label tag. Returns `None` if empty after trimming.
#[must_use]
pub fn sanitize_notebook_tag(raw: &str) -> Option<String> {
    let stripped = raw.trim().trim_start_matches('#');
    let mut out = String::new();
    let mut prev_space = false;
    for ch in stripped.chars() {
        if ch.is_control() {
            continue;
        }
        if ch.is_whitespace() {
            if !out.is_empty() && !prev_space {
                out.push(' ');
                prev_space = true;
            }
        } else {
            out.push(ch);
            prev_space = false;
        }
        if out.chars().count() >= MAX_TAG_CHARS {
            break;
        }
    }
    let trimmed = out.trim().to_string();
    (!trimmed.is_empty()).then_some(trimmed)
}

/// Sanitizes and deduplicates a list of notebook tags.
#[must_use]
pub fn sanitize_notebook_tags(raw: &[String]) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::with_capacity(raw.len().min(MAX_TAGS_PER_NOTEBOOK));
    for item in raw {
        if let Some(clean) = sanitize_notebook_tag(item)
            && seen.insert(clean.to_ascii_lowercase())
        {
            out.push(clean);
            if out.len() >= MAX_TAGS_PER_NOTEBOOK {
                break;
            }
        }
    }
    out
}

/// Library notebook presentation layout mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LibraryViewMode {
    #[default]
    Grid,
    List,
}

impl LibraryViewMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Grid => "Grid",
            Self::List => "List",
        }
    }
}

/// Canvas page layout and boundary interaction mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CanvasPageMode {
    /// Continuous vertically stacked pages with drawing kept inside page boundaries.
    #[default]
    InfiniteFlow,
    /// Single-page open drafting board allowing annotations beyond page boundaries.
    Blueprint,
}

impl CanvasPageMode {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::InfiniteFlow => "Infinite Flow",
            Self::Blueprint => "Blueprint",
        }
    }
}

/// Library sorting criterion.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LibrarySortBy {
    #[default]
    ModifiedDate,
    /// Content type, using the legacy `created_date` wire value for save compatibility.
    #[serde(rename = "created_date")]
    Type,
    Name,
}

impl LibrarySortBy {
    pub const ALL: &[Self] = &[Self::Type, Self::ModifiedDate, Self::Name];

    pub fn label(self) -> &'static str {
        match self {
            Self::ModifiedDate => "Date",
            Self::Type => "Type",
            Self::Name => "Name",
        }
    }
}

/// Underlying asset format of a user-saved custom paper template.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CustomTemplateKind {
    #[default]
    Image,
    Pdf,
}

/// Deduplicated PNG custom template payload embedded inside a notebook document.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct EmbeddedImageTemplate {
    pub name: String,
    #[serde(with = "arc_base64_bytes")]
    pub png_bytes: Arc<Vec<u8>>,
}

impl EmbeddedImageTemplate {
    /// Clamps display name and drops empty or oversized payloads.
    #[must_use]
    pub fn sanitized(&self) -> Self {
        let valid =
            !self.png_bytes.is_empty() && self.png_bytes.len() <= MAX_CUSTOM_TEMPLATE_IMAGE_BYTES;
        Self {
            name: sanitize_trimmed_text(&self.name, MAX_TEMPLATE_NAME_CHARS, "Custom Template"),
            png_bytes: if valid {
                Arc::clone(&self.png_bytes)
            } else {
                Arc::new(Vec::new())
            },
        }
    }
}

/// User-saved reusable paper template backed by an image or a single PDF page.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CustomPaperTemplate {
    pub id: String,
    pub name: String,
    pub kind: CustomTemplateKind,
    pub width: u32,
    pub height: u32,
    pub pdf_page_index: usize,
    #[serde(with = "arc_custom_template_bytes")]
    pub bytes: Arc<Vec<u8>>,
}

impl CustomPaperTemplate {
    /// Validates payload size, dimensions, and identifier bounds; returns `None` when empty/corrupt.
    #[must_use]
    pub fn sanitized(&self) -> Option<Self> {
        let valid_payload = match self.kind {
            CustomTemplateKind::Image => {
                !self.bytes.is_empty() && self.bytes.len() <= MAX_CUSTOM_TEMPLATE_IMAGE_BYTES
            }
            CustomTemplateKind::Pdf => {
                !self.bytes.is_empty()
                    && self.bytes.len() <= MAX_CUSTOM_TEMPLATE_PDF_BYTES
                    && looks_like_pdf_bytes(&self.bytes)
            }
        };
        if !valid_payload {
            return None;
        }
        Some(Self {
            id: sanitize_template_id(&self.id),
            name: sanitize_trimmed_text(&self.name, MAX_TEMPLATE_NAME_CHARS, "Custom Template"),
            kind: self.kind,
            width: self.width.clamp(64, 8192),
            height: self.height.clamp(64, 8192),
            pdf_page_index: if self.kind == CustomTemplateKind::Pdf {
                self.pdf_page_index
            } else {
                0
            },
            bytes: Arc::clone(&self.bytes),
        })
    }
}

/// Embedded custom cover image carried directly inside a notebook document.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct EmbeddedCoverImage {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub id: String,
    pub name: String,
    #[serde(with = "arc_base64_bytes")]
    pub png_bytes: Arc<Vec<u8>>,
}

impl EmbeddedCoverImage {
    /// Validates payload size and sanitizes identifier and display name.
    #[must_use]
    pub fn sanitized(&self) -> Option<Self> {
        if self.png_bytes.is_empty() || self.png_bytes.len() > MAX_CUSTOM_COVER_IMAGE_BYTES {
            return None;
        }
        Some(Self {
            id: sanitize_template_id(&self.id),
            name: sanitize_trimmed_text(&self.name, MAX_TEMPLATE_NAME_CHARS, "Custom Cover"),
            png_bytes: Arc::clone(&self.png_bytes),
        })
    }
}

/// User-saved reusable custom notebook cover stored in studio preferences.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CustomNotebookCover {
    pub id: String,
    pub name: String,
    pub width: u32,
    pub height: u32,
    #[serde(with = "arc_custom_template_bytes")]
    pub png_bytes: Arc<Vec<u8>>,
}

impl CustomNotebookCover {
    /// Validates payload size, dimensions, and identifier bounds; returns `None` when empty/oversized.
    #[must_use]
    pub fn sanitized(&self) -> Option<Self> {
        if self.png_bytes.is_empty() || self.png_bytes.len() > MAX_CUSTOM_COVER_IMAGE_BYTES {
            return None;
        }
        Some(Self {
            id: sanitize_template_id(&self.id),
            name: sanitize_trimmed_text(&self.name, MAX_TEMPLATE_NAME_CHARS, "Custom Cover"),
            width: self.width.clamp(64, 8192),
            height: self.height.clamp(64, 8192),
            png_bytes: Arc::clone(&self.png_bytes),
        })
    }

    /// Converts this reusable cover preset into a self-contained embedded cover payload.
    #[must_use]
    pub fn to_embedded(&self) -> Option<EmbeddedCoverImage> {
        let clean = self.sanitized()?;
        Some(EmbeddedCoverImage {
            id: clean.id,
            name: clean.name,
            png_bytes: clean.png_bytes,
        })
    }
}

pub const MAX_NOTEBOOK_ID_LEN: usize = 64;

/// Sanitizes a stable client-generated notebook identifier (`UUID` or ASCII slug).
#[must_use]
pub fn sanitize_notebook_id(raw: &str) -> String {
    raw.trim()
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric() || *ch == '-' || *ch == '_')
        .take(MAX_NOTEBOOK_ID_LEN)
        .collect()
}

/// Sanitizes a custom paper template ID to safe identifier characters.
#[must_use]
pub fn sanitize_template_id(raw: &str) -> String {
    let cleaned: String = raw
        .trim()
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric() || *ch == '-' || *ch == '_')
        .take(MAX_TEMPLATE_ID_LEN)
        .collect();
    cleaned
}

/// Visual grouping of built-in notebook covers in the cover gallery.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CoverCategory {
    NoCover,
    Classic,
    Studio,
    Bindings,
    Editorial,
    Technical,
    Textured,
}

impl CoverCategory {
    pub const ALL: &[Self] = &[
        Self::NoCover,
        Self::Classic,
        Self::Studio,
        Self::Bindings,
        Self::Editorial,
        Self::Technical,
        Self::Textured,
    ];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::NoCover => "No Cover",
            Self::Classic => "Classic Hardcovers",
            Self::Studio => "Studio & Labels",
            Self::Bindings => "Specialty Bindings",
            Self::Editorial => "Artistic & Editorial",
            Self::Technical => "Technical & Precision",
            Self::Textured => "Textured & Pattern",
        }
    }

    #[must_use]
    pub const fn id_key(self) -> &'static str {
        match self {
            Self::NoCover => "cover_none",
            Self::Classic => "cover_classic",
            Self::Studio => "cover_studio",
            Self::Bindings => "cover_bindings",
            Self::Editorial => "cover_editorial",
            Self::Technical => "cover_technical",
            Self::Textured => "cover_textured",
        }
    }

    #[must_use]
    pub const fn covers(self) -> &'static [NotebookCover] {
        match self {
            Self::NoCover => NotebookCover::NO_COVER,
            Self::Classic => NotebookCover::CLASSIC,
            Self::Studio => NotebookCover::STUDIO,
            Self::Bindings => NotebookCover::BINDINGS,
            Self::Editorial => NotebookCover::EDITORIAL,
            Self::Technical => NotebookCover::TECHNICAL,
            Self::Textured => NotebookCover::TEXTURED,
        }
    }
}

/// Notebook cover theme presets shown in the library and cover switcher, plus custom RGB covers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum NotebookCover {
    #[default]
    ClassicNavy,
    SageGreen,
    Terracotta,
    SlateGraphite,
    WarmSand,
    PlumStudio,
    RisographArch,
    SoftDusk,
    BrutalistMonolith,
    SunburstWaves,
    Sunblast,
    BauhausBalance,
    NordicAurora,
    IsometricCubes,
    CopperTopography,
    GoldenCircuit,
    BlueprintGrid,
    OrbitalGeometry,
    DraftingVellum,
    BurgundyCorduroy,
    SageCheck,
    LinenGrid,
    BotanicalFern,
    TerrazzoStone,
    WovenHerringbone,
    StudioClassicLabel,
    StudioRibbonBand,
    StudioArchivalIndex,
    StudioCornerFrame,
    StudioCompositionClassic,
    StudioOvalCrest,
    BindingSpiralWire,
    BindingJapaneseStabBound,
    BindingFieldNotesKraft,
    BindingLeatherSnapBinder,
    BindingDieCutTabbed,
    SolsticeEclipse,
    CalderMobile,
    StainedGlass,
    MonsteraTerracotta,
    SynthwaveHorizon,
    KyotoTorii,
    LunarPhases,
    SeigaihaIndigo,
    ArtDecoGatsby,
    KintsugiNoir,
    MemphisConfetti,
    Custom {
        r: u8,
        g: u8,
        b: u8,
    },
    NoCover,
}

impl NotebookCover {
    pub const NO_COVER: &[Self] = &[Self::NoCover];

    pub const CLASSIC: &[Self] = &[
        Self::ClassicNavy,
        Self::SageGreen,
        Self::Terracotta,
        Self::SlateGraphite,
        Self::WarmSand,
        Self::PlumStudio,
    ];

    pub const EDITORIAL: &[Self] = &[
        Self::RisographArch,
        Self::SoftDusk,
        Self::BrutalistMonolith,
        Self::SunburstWaves,
        Self::Sunblast,
        Self::BauhausBalance,
        Self::NordicAurora,
        Self::SolsticeEclipse,
        Self::CalderMobile,
        Self::StainedGlass,
        Self::MonsteraTerracotta,
        Self::SynthwaveHorizon,
        Self::KyotoTorii,
        Self::LunarPhases,
    ];

    pub const STUDIO: &[Self] = &[
        Self::StudioClassicLabel,
        Self::StudioRibbonBand,
        Self::StudioArchivalIndex,
        Self::StudioCornerFrame,
        Self::StudioCompositionClassic,
        Self::StudioOvalCrest,
    ];

    pub const BINDINGS: &[Self] = &[
        Self::BindingSpiralWire,
        Self::BindingJapaneseStabBound,
        Self::BindingFieldNotesKraft,
        Self::BindingLeatherSnapBinder,
        Self::BindingDieCutTabbed,
    ];

    pub const TECHNICAL: &[Self] = &[
        Self::IsometricCubes,
        Self::CopperTopography,
        Self::GoldenCircuit,
        Self::BlueprintGrid,
        Self::OrbitalGeometry,
        Self::DraftingVellum,
    ];

    pub const TEXTURED: &[Self] = &[
        Self::BurgundyCorduroy,
        Self::SageCheck,
        Self::LinenGrid,
        Self::BotanicalFern,
        Self::TerrazzoStone,
        Self::WovenHerringbone,
        Self::SeigaihaIndigo,
        Self::ArtDecoGatsby,
        Self::KintsugiNoir,
        Self::MemphisConfetti,
    ];

    pub const ALL: &[Self] = &[
        Self::ClassicNavy,
        Self::SageGreen,
        Self::Terracotta,
        Self::SlateGraphite,
        Self::WarmSand,
        Self::PlumStudio,
        Self::RisographArch,
        Self::SoftDusk,
        Self::BrutalistMonolith,
        Self::SunburstWaves,
        Self::Sunblast,
        Self::BauhausBalance,
        Self::NordicAurora,
        Self::IsometricCubes,
        Self::CopperTopography,
        Self::GoldenCircuit,
        Self::BlueprintGrid,
        Self::OrbitalGeometry,
        Self::DraftingVellum,
        Self::BurgundyCorduroy,
        Self::SageCheck,
        Self::LinenGrid,
        Self::BotanicalFern,
        Self::TerrazzoStone,
        Self::WovenHerringbone,
        Self::StudioClassicLabel,
        Self::StudioRibbonBand,
        Self::StudioArchivalIndex,
        Self::StudioCornerFrame,
        Self::StudioCompositionClassic,
        Self::StudioOvalCrest,
        Self::BindingSpiralWire,
        Self::BindingJapaneseStabBound,
        Self::BindingFieldNotesKraft,
        Self::BindingLeatherSnapBinder,
        Self::BindingDieCutTabbed,
        Self::SolsticeEclipse,
        Self::CalderMobile,
        Self::StainedGlass,
        Self::MonsteraTerracotta,
        Self::SynthwaveHorizon,
        Self::KyotoTorii,
        Self::LunarPhases,
        Self::SeigaihaIndigo,
        Self::ArtDecoGatsby,
        Self::KintsugiNoir,
        Self::MemphisConfetti,
        Self::NoCover,
    ];

    #[must_use]
    pub const fn category(self) -> Option<CoverCategory> {
        match self {
            Self::NoCover => Some(CoverCategory::NoCover),
            Self::ClassicNavy
            | Self::SageGreen
            | Self::Terracotta
            | Self::SlateGraphite
            | Self::WarmSand
            | Self::PlumStudio => Some(CoverCategory::Classic),
            Self::StudioClassicLabel
            | Self::StudioRibbonBand
            | Self::StudioArchivalIndex
            | Self::StudioCornerFrame
            | Self::StudioCompositionClassic
            | Self::StudioOvalCrest => Some(CoverCategory::Studio),
            Self::BindingSpiralWire
            | Self::BindingJapaneseStabBound
            | Self::BindingFieldNotesKraft
            | Self::BindingLeatherSnapBinder
            | Self::BindingDieCutTabbed => Some(CoverCategory::Bindings),
            Self::RisographArch
            | Self::SoftDusk
            | Self::BrutalistMonolith
            | Self::SunburstWaves
            | Self::Sunblast
            | Self::BauhausBalance
            | Self::NordicAurora
            | Self::SolsticeEclipse
            | Self::CalderMobile
            | Self::StainedGlass
            | Self::MonsteraTerracotta
            | Self::SynthwaveHorizon
            | Self::KyotoTorii
            | Self::LunarPhases => Some(CoverCategory::Editorial),
            Self::IsometricCubes
            | Self::CopperTopography
            | Self::GoldenCircuit
            | Self::BlueprintGrid
            | Self::OrbitalGeometry
            | Self::DraftingVellum => Some(CoverCategory::Technical),
            Self::BurgundyCorduroy
            | Self::SageCheck
            | Self::LinenGrid
            | Self::BotanicalFern
            | Self::TerrazzoStone
            | Self::WovenHerringbone
            | Self::SeigaihaIndigo
            | Self::ArtDecoGatsby
            | Self::KintsugiNoir
            | Self::MemphisConfetti => Some(CoverCategory::Textured),
            Self::Custom { .. } => None,
        }
    }

    /// Builds a custom cover from 8-bit sRGB channels.
    #[inline]
    pub const fn custom_rgb(r: u8, g: u8, b: u8) -> Self {
        Self::Custom { r, g, b }
    }

    /// Builds a custom cover from an opaque [`Color`].
    #[inline]
    pub fn from_color(color: Color) -> Self {
        let [r, g, b, _] = color.to_rgba8();
        Self::Custom { r, g, b }
    }

    /// Parses `#RRGGBB` or `RRGGBB` hex notation into a custom cover.
    pub fn from_hex(hex: &str) -> Option<Self> {
        let trimmed = hex.trim();
        let raw = trimmed.strip_prefix('#').unwrap_or(trimmed);
        if raw.len() != 6 {
            return None;
        }
        Color::from_hex(raw).map(Self::from_color)
    }

    #[inline]
    pub const fn is_custom(self) -> bool {
        matches!(self, Self::Custom { .. })
    }

    #[inline]
    pub const fn custom_rgb_channels(self) -> Option<[u8; 3]> {
        match self {
            Self::Custom { r, g, b } => Some([r, g, b]),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::ClassicNavy => "Classic Navy",
            Self::SageGreen => "Sage Green",
            Self::Terracotta => "Terracotta",
            Self::SlateGraphite => "Slate Graphite",
            Self::WarmSand => "Warm Sand",
            Self::PlumStudio => "Plum Studio",
            Self::RisographArch => "Risograph Arch",
            Self::SoftDusk => "Soft Dusk",
            Self::BrutalistMonolith => "Brutalist Monolith",
            Self::SunburstWaves => "Sunburst Waves",
            Self::Sunblast => "Sunblast",
            Self::BauhausBalance => "Bauhaus Balance",
            Self::NordicAurora => "Nordic Aurora",
            Self::IsometricCubes => "Isometric Cubes",
            Self::CopperTopography => "Copper Topography",
            Self::GoldenCircuit => "Golden Circuit",
            Self::BlueprintGrid => "Blueprint Grid",
            Self::OrbitalGeometry => "Orbital Geometry",
            Self::DraftingVellum => "Drafting Vellum",
            Self::BurgundyCorduroy => "Burgundy Corduroy",
            Self::SageCheck => "Sage Check",
            Self::LinenGrid => "Linen Grid",
            Self::BotanicalFern => "Botanical Fern",
            Self::TerrazzoStone => "Terrazzo Stone",
            Self::WovenHerringbone => "Woven Herringbone",
            Self::StudioClassicLabel => "Classic Label",
            Self::StudioRibbonBand => "Ribbon Band",
            Self::StudioArchivalIndex => "Archival Index",
            Self::StudioCornerFrame => "Corner Frame",
            Self::StudioCompositionClassic => "Composition Classic",
            Self::StudioOvalCrest => "Oval Crest",
            Self::BindingSpiralWire => "Spiral Wire",
            Self::BindingJapaneseStabBound => "Japanese Stab Bound",
            Self::BindingFieldNotesKraft => "Field Notes Kraft",
            Self::BindingLeatherSnapBinder => "Leather Snap Binder",
            Self::BindingDieCutTabbed => "Die-Cut Tabbed",
            Self::SolsticeEclipse => "Solstice Eclipse",
            Self::CalderMobile => "Calder Mobile",
            Self::StainedGlass => "Stained Glass",
            Self::MonsteraTerracotta => "Monstera Terracotta",
            Self::SynthwaveHorizon => "Synthwave Horizon",
            Self::KyotoTorii => "Kyoto Torii",
            Self::LunarPhases => "Lunar Phases",
            Self::SeigaihaIndigo => "Seigaiha Indigo",
            Self::ArtDecoGatsby => "Art Deco Gatsby",
            Self::KintsugiNoir => "Kintsugi Noir",
            Self::MemphisConfetti => "Memphis Confetti",
            Self::Custom { .. } => "Custom",
            Self::NoCover => "No Cover",
        }
    }

    /// Human-readable label including the `#RRGGBB` hex code for custom covers.
    pub fn display_label(self) -> String {
        match self {
            Self::Custom { r, g, b } => format!("Custom (#{r:02X}{g:02X}{b:02X})"),
            _ => self.label().to_string(),
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::ClassicNavy => {
                "Deep indigo satin binding for everyday lecture and meeting notes."
            }
            Self::SageGreen => "Calm botanical sage cover for study journals and reading notes.",
            Self::Terracotta => "Warm clay cover designed for creative sketching and idea logs.",
            Self::SlateGraphite => {
                "Low-glare charcoal satin binding suited for diagrams and dark sheets."
            }
            Self::WarmSand => "Soft linen-sand cover for minimal planners and clean handouts.",
            Self::PlumStudio => {
                "Rich studio plum binding for reference binders and project notebooks."
            }
            Self::RisographArch => {
                "Overlapping terracotta and cobalt architectural arches on warm cream paper."
            }
            Self::SoftDusk => {
                "Warm amber, rose, and deep indigo horizon gradient with a soft halo."
            }
            Self::BrutalistMonolith => {
                "High-contrast stone and charcoal angled blocks accented with a crimson rule."
            }
            Self::SunburstWaves => {
                "Layered cobalt-to-vermilion circular wave arcs over crisp off-white stock."
            }
            Self::Sunblast => {
                "Rhythmic scalloped retro wave bands over cream stock with a crisp cobalt spine."
            }
            Self::BauhausBalance => {
                "Primary cobalt, ochre, and vermilion geometric blocks with crisp charcoal lines."
            }
            Self::NordicAurora => {
                "Translucent emerald and violet aurora ribbons over a starry twilight indigo sky."
            }
            Self::IsometricCubes => {
                "Repeating cool-slate isometric cube grid with a cobalt-trimmed navy spine."
            }
            Self::CopperTopography => {
                "Fine concentric copper contour ellipses etched over deep charcoal stock."
            }
            Self::GoldenCircuit => {
                "Minimal gold trace paths and node dots over a deep forest-green surface."
            }
            Self::BlueprintGrid => {
                "Architectural Prussian blue drafting grid with crisp cyan circle and crosshairs."
            }
            Self::OrbitalGeometry => {
                "Fine silver-blue intersecting orbital ellipses over midnight indigo stock."
            }
            Self::DraftingVellum => {
                "Warm architectural vellum with graphite compass arcs and a terracotta focal dot."
            }
            Self::BurgundyCorduroy => {
                "Ribbed burgundy corduroy texture with a deep wine spine and gilded label frame."
            }
            Self::SageCheck => {
                "Muted sage and cream checkerboard weave framed by a dark eucalyptus spine."
            }
            Self::LinenGrid => {
                "Slate-teal cloth surface crossed with a crisp warm-ochre windowpane grid."
            }
            Self::BotanicalFern => {
                "Minimal cream fern fronds arranged on a deep eucalyptus botanical background."
            }
            Self::TerrazzoStone => {
                "Warm stone base inlaid with terracotta, sage, slate, and ochre terrazzo chips."
            }
            Self::WovenHerringbone => {
                "Warm oatmeal diagonal herringbone weave paired with an espresso-brown spine."
            }
            Self::StudioClassicLabel => {
                "Classic cloth cover with a centered label for tidy project notebooks."
            }
            Self::StudioRibbonBand => {
                "Deep green cloth cover with a clean horizontal ribbon band and title plate."
            }
            Self::StudioArchivalIndex => {
                "Archival cloth cover with a spine index and a quiet reference-book layout."
            }
            Self::StudioCornerFrame => {
                "Slate cloth cover with a restrained corner frame for structured notes."
            }
            Self::StudioCompositionClassic => {
                "Warm classic cover with a balanced label composition for everyday writing."
            }
            Self::StudioOvalCrest => {
                "Blue-gray cloth cover with an oval crest for journals and collections."
            }
            Self::BindingSpiralWire => {
                "Wire-bound notebook cover with a practical label and visible spiral edge."
            }
            Self::BindingJapaneseStabBound => {
                "Japanese stab-bound cover with a calm cloth surface and stitched spine detail."
            }
            Self::BindingFieldNotesKraft => {
                "Kraft field notebook cover with compact labels for quick outdoor notes."
            }
            Self::BindingLeatherSnapBinder => {
                "Leather organizer cover with a snap tab for reference pages and plans."
            }
            Self::BindingDieCutTabbed => {
                "Tabbed notebook cover with an indexed edge for fast section finding."
            }
            Self::SolsticeEclipse => {
                "Dark celestial eclipse artwork with fine orbit lines and a warm golden accent."
            }
            Self::CalderMobile => {
                "Warm modernist mobile with floating geometric forms on a paper-toned ground."
            }
            Self::StainedGlass => {
                "Deep stained-glass composition with jewel tones and geometric lead lines."
            }
            Self::MonsteraTerracotta => {
                "Terracotta botanical cover with bold monstera leaves and a calm editorial feel."
            }
            Self::SynthwaveHorizon => {
                "Retro synthwave horizon with neon gradients and a crisp geometric grid."
            }
            Self::KyotoTorii => {
                "Minimal Kyoto-inspired torii composition in warm cream, red, and charcoal."
            }
            Self::LunarPhases => {
                "Midnight lunar-phase study with a quiet rhythm for reflective writing."
            }
            Self::SeigaihaIndigo => {
                "Indigo seigaiha wave pattern with a calm repeating rhythm and fine texture."
            }
            Self::ArtDecoGatsby => {
                "Black and gold Art Deco fan pattern with a refined geometric finish."
            }
            Self::KintsugiNoir => {
                "Noir marble texture crossed with warm kintsugi-style gold repair lines."
            }
            Self::MemphisConfetti => {
                "Playful Memphis pattern with confetti shapes on a bright editorial background."
            }
            Self::Custom { .. } => "Custom cover color chosen specifically for this notebook.",
            Self::NoCover => "Open coverless style with no cover page on Page 1.",
        }
    }

    pub fn primary_color(self) -> Color {
        match self {
            Self::ClassicNavy => Color::from_rgba8(0x23, 0x3D, 0x63, 0xFF),
            Self::SageGreen => Color::from_rgba8(0x3D, 0x6B, 0x58, 0xFF),
            Self::Terracotta => Color::from_rgba8(0xB8, 0x56, 0x3D, 0xFF),
            Self::SlateGraphite => Color::from_rgba8(0x31, 0x35, 0x3D, 0xFF),
            Self::WarmSand => Color::from_rgba8(0xC9, 0xB4, 0x91, 0xFF),
            Self::PlumStudio => Color::from_rgba8(0x63, 0x37, 0x5E, 0xFF),
            Self::RisographArch => Color::from_rgba8(0xD9, 0x5D, 0x39, 0xFF),
            Self::SoftDusk => Color::from_rgba8(0xF4, 0x72, 0xB6, 0xFF),
            Self::BrutalistMonolith => Color::from_rgba8(0xD6, 0xD3, 0xCD, 0xFF),
            Self::SunburstWaves => Color::from_rgba8(0xF4, 0xBA, 0x00, 0xFF),
            Self::Sunblast => Color::from_rgba8(0x28, 0x54, 0x8C, 0xFF),
            Self::BauhausBalance => Color::from_rgba8(0x1D, 0x4E, 0xD8, 0xFF),
            Self::NordicAurora => Color::from_rgba8(0x1E, 0x1B, 0x4B, 0xFF),
            Self::IsometricCubes => Color::from_rgba8(0xCB, 0xD5, 0xE1, 0xFF),
            Self::CopperTopography => Color::from_rgba8(0x16, 0x18, 0x1D, 0xFF),
            Self::GoldenCircuit => Color::from_rgba8(0x0F, 0x29, 0x22, 0xFF),
            Self::BlueprintGrid => Color::from_rgba8(0x1B, 0x49, 0x65, 0xFF),
            Self::OrbitalGeometry => Color::from_rgba8(0x14, 0x19, 0x2D, 0xFF),
            Self::DraftingVellum => Color::from_rgba8(0xF3, 0xEF, 0xE6, 0xFF),
            Self::BurgundyCorduroy => Color::from_rgba8(0x5B, 0x23, 0x33, 0xFF),
            Self::SageCheck => Color::from_rgba8(0x7A, 0x91, 0x8D, 0xFF),
            Self::LinenGrid => Color::from_rgba8(0x42, 0x72, 0x8C, 0xFF),
            Self::BotanicalFern => Color::from_rgba8(0x2D, 0x4A, 0x3E, 0xFF),
            Self::TerrazzoStone => Color::from_rgba8(0xF4, 0xEF, 0xE6, 0xFF),
            Self::WovenHerringbone => Color::from_rgba8(0xE6, 0xDF, 0xD3, 0xFF),
            Self::StudioClassicLabel => Color::from_rgba8(0x3B, 0x6E, 0x8C, 0xFF),
            Self::StudioRibbonBand => Color::from_rgba8(0x2F, 0x5D, 0x50, 0xFF),
            Self::StudioArchivalIndex => Color::from_rgba8(0x6B, 0x3A, 0x44, 0xFF),
            Self::StudioCornerFrame => Color::from_rgba8(0x3F, 0x4E, 0x5A, 0xFF),
            Self::StudioCompositionClassic => Color::from_rgba8(0xC4, 0x7B, 0x47, 0xFF),
            Self::StudioOvalCrest => Color::from_rgba8(0x4A, 0x5D, 0x73, 0xFF),
            Self::BindingSpiralWire => Color::from_rgba8(0x2E, 0x5A, 0x78, 0xFF),
            Self::BindingJapaneseStabBound => Color::from_rgba8(0x3D, 0x4E, 0x47, 0xFF),
            Self::BindingFieldNotesKraft => Color::from_rgba8(0xB8, 0x8B, 0x5E, 0xFF),
            Self::BindingLeatherSnapBinder => Color::from_rgba8(0x5C, 0x3A, 0x2E, 0xFF),
            Self::BindingDieCutTabbed => Color::from_rgba8(0x2B, 0x3A, 0x4A, 0xFF),
            Self::SolsticeEclipse => Color::from_rgba8(0x13, 0x1A, 0x26, 0xFF),
            Self::CalderMobile => Color::from_rgba8(0xF4, 0xEF, 0xE6, 0xFF),
            Self::StainedGlass => Color::from_rgba8(0x1F, 0x24, 0x2D, 0xFF),
            Self::MonsteraTerracotta => Color::from_rgba8(0xB9, 0x67, 0x4A, 0xFF),
            Self::SynthwaveHorizon => Color::from_rgba8(0x4C, 0x1D, 0x95, 0xFF),
            Self::KyotoTorii => Color::from_rgba8(0xF5, 0xEF, 0xE6, 0xFF),
            Self::LunarPhases => Color::from_rgba8(0x13, 0x1A, 0x26, 0xFF),
            Self::SeigaihaIndigo => Color::from_rgba8(0x1E, 0x3A, 0x5F, 0xFF),
            Self::ArtDecoGatsby => Color::from_rgba8(0x1B, 0x1B, 0x1B, 0xFF),
            Self::KintsugiNoir => Color::from_rgba8(0x1A, 0x1A, 0x1A, 0xFF),
            Self::MemphisConfetti => Color::from_rgba8(0xF2, 0xE8, 0xD5, 0xFF),
            Self::Custom { r, g, b } => Color::from_rgba8(r, g, b, 0xFF),
            Self::NoCover => Color::from_rgba8(0xF8, 0xFA, 0xFC, 0xFF),
        }
    }

    pub fn spine_color(self) -> Color {
        match self {
            Self::ClassicNavy => Color::from_rgba8(0x16, 0x28, 0x44, 0xFF),
            Self::SageGreen => Color::from_rgba8(0x29, 0x4B, 0x3C, 0xFF),
            Self::Terracotta => Color::from_rgba8(0x8E, 0x3D, 0x29, 0xFF),
            Self::SlateGraphite => Color::from_rgba8(0x19, 0x1B, 0x20, 0xFF),
            Self::WarmSand => Color::from_rgba8(0xA3, 0x8C, 0x67, 0xFF),
            Self::PlumStudio => Color::from_rgba8(0x45, 0x23, 0x41, 0xFF),
            Self::RisographArch => Color::from_rgba8(0x1D, 0x35, 0x57, 0xFF),
            Self::SoftDusk => Color::from_rgba8(0x1E, 0x1B, 0x4B, 0xFF),
            Self::BrutalistMonolith => Color::from_rgba8(0x1F, 0x22, 0x28, 0xFF),
            Self::SunburstWaves => Color::from_rgba8(0x28, 0x54, 0x8C, 0xFF),
            Self::Sunblast => Color::from_rgba8(0x1B, 0x36, 0x5D, 0xFF),
            Self::BauhausBalance => Color::from_rgba8(0x1F, 0x24, 0x2D, 0xFF),
            Self::NordicAurora => Color::from_rgba8(0x09, 0x0D, 0x16, 0xFF),
            Self::IsometricCubes => Color::from_rgba8(0x1E, 0x29, 0x3B, 0xFF),
            Self::CopperTopography => Color::from_rgba8(0x0E, 0x10, 0x14, 0xFF),
            Self::GoldenCircuit => Color::from_rgba8(0x09, 0x1B, 0x16, 0xFF),
            Self::BlueprintGrid => Color::from_rgba8(0x11, 0x2F, 0x42, 0xFF),
            Self::OrbitalGeometry => Color::from_rgba8(0x0C, 0x10, 0x1E, 0xFF),
            Self::DraftingVellum => Color::from_rgba8(0x33, 0x41, 0x55, 0xFF),
            Self::BurgundyCorduroy => Color::from_rgba8(0x3D, 0x14, 0x20, 0xFF),
            Self::SageCheck => Color::from_rgba8(0x4E, 0x61, 0x5E, 0xFF),
            Self::LinenGrid => Color::from_rgba8(0x2E, 0x54, 0x68, 0xFF),
            Self::BotanicalFern => Color::from_rgba8(0x1D, 0x33, 0x2A, 0xFF),
            Self::TerrazzoStone => Color::from_rgba8(0x37, 0x41, 0x51, 0xFF),
            Self::WovenHerringbone => Color::from_rgba8(0x4A, 0x3B, 0x31, 0xFF),
            Self::StudioClassicLabel => Color::from_rgba8(0x24, 0x45, 0x5C, 0xFF),
            Self::StudioRibbonBand => Color::from_rgba8(0x1D, 0x3B, 0x32, 0xFF),
            Self::StudioArchivalIndex => Color::from_rgba8(0x46, 0x25, 0x2D, 0xFF),
            Self::StudioCornerFrame => Color::from_rgba8(0x26, 0x30, 0x37, 0xFF),
            Self::StudioCompositionClassic => Color::from_rgba8(0x83, 0x4F, 0x2E, 0xFF),
            Self::StudioOvalCrest => Color::from_rgba8(0x2E, 0x3A, 0x49, 0xFF),
            Self::BindingSpiralWire => Color::from_rgba8(0x1C, 0x3B, 0x50, 0xFF),
            Self::BindingJapaneseStabBound => Color::from_rgba8(0x24, 0x2E, 0x2A, 0xFF),
            Self::BindingFieldNotesKraft => Color::from_rgba8(0x79, 0x5B, 0x3D, 0xFF),
            Self::BindingLeatherSnapBinder => Color::from_rgba8(0x3E, 0x27, 0x20, 0xFF),
            Self::BindingDieCutTabbed => Color::from_rgba8(0x1B, 0x25, 0x31, 0xFF),
            Self::SolsticeEclipse => Color::from_rgba8(0x0D, 0x0C, 0x18, 0xFF),
            Self::CalderMobile => Color::from_rgba8(0xA8, 0x9D, 0x8B, 0xFF),
            Self::StainedGlass => Color::from_rgba8(0x0F, 0x12, 0x18, 0xFF),
            Self::MonsteraTerracotta => Color::from_rgba8(0x72, 0x3D, 0x32, 0xFF),
            Self::SynthwaveHorizon => Color::from_rgba8(0x23, 0x0B, 0x4D, 0xFF),
            Self::KyotoTorii => Color::from_rgba8(0x33, 0x29, 0x26, 0xFF),
            Self::LunarPhases => Color::from_rgba8(0x08, 0x0B, 0x12, 0xFF),
            Self::SeigaihaIndigo => Color::from_rgba8(0x0F, 0x24, 0x3D, 0xFF),
            Self::ArtDecoGatsby => Color::from_rgba8(0x08, 0x08, 0x08, 0xFF),
            Self::KintsugiNoir => Color::from_rgba8(0x08, 0x08, 0x08, 0xFF),
            Self::MemphisConfetti => Color::from_rgba8(0x9C, 0x5A, 0x46, 0xFF),
            Self::Custom { r, g, b } => derive_custom_spine_color(r, g, b),
            Self::NoCover => Color::from_rgba8(0xCB, 0xD5, 0xE1, 0xFF),
        }
    }
}

fn derive_custom_spine_color(r: u8, g: u8, b: u8) -> Color {
    let [h, s, v] = Color::from_rgba8(r, g, b, 0xFF).to_hsv();
    if v < 0.16 {
        // Lift very dark covers slightly so the binding spine remains visually distinct.
        Color::from_hsv(
            h,
            (s * 0.85).clamp(0.0, 1.0),
            (v + 0.10).clamp(0.08, 0.28),
            1.0,
        )
    } else {
        Color::from_hsv(
            h,
            (s * 1.12).clamp(0.0, 1.0),
            (v * 0.68).clamp(0.04, 0.86),
            1.0,
        )
    }
}

/// Curated 1-click notebook presets pairing cover art, paper template, and sheet tint.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum NotebookPreset {
    #[default]
    EverydayLined,
    LectureCornell,
    EngineeringGrid,
    BulletDotted,
    SketchBlank,
    MidnightSlate,
}

impl NotebookPreset {
    pub const ALL: &[Self] = &[
        Self::EverydayLined,
        Self::LectureCornell,
        Self::EngineeringGrid,
        Self::BulletDotted,
        Self::SketchBlank,
        Self::MidnightSlate,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::EverydayLined => "Everyday Lined",
            Self::LectureCornell => "Lecture Cornell",
            Self::EngineeringGrid => "Engineering Grid",
            Self::BulletDotted => "Bullet Dotted",
            Self::SketchBlank => "Sketchbook Blank",
            Self::MidnightSlate => "Midnight Dark Notes",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::EverydayLined => {
                "Narrow-ruled warm cream pages with a classic navy cover for daily writing."
            }
            Self::LectureCornell => {
                "Structured cue column and summary sheets ideal for classes and reading notes."
            }
            Self::EngineeringGrid => {
                "Crisp pure white engineering grid paired with a graphite binder."
            }
            Self::BulletDotted => {
                "Subtle dot-matrix cream sheets in a sage green cover for structured plans."
            }
            Self::SketchBlank => {
                "Unruled open canvas in a warm terracotta cover for diagrams and freehand work."
            }
            Self::MidnightSlate => {
                "Dark slate grid sheets designed for low-glare late-night problem solving."
            }
        }
    }

    pub fn default_title(self) -> &'static str {
        match self {
            Self::EverydayLined => "Daily Notebook",
            Self::LectureCornell => "Lecture Notes",
            Self::EngineeringGrid => "Engineering Pad",
            Self::BulletDotted => "Planner & Ideas",
            Self::SketchBlank => "Sketchbook",
            Self::MidnightSlate => "Night Study Pad",
        }
    }

    pub fn cover(self) -> NotebookCover {
        match self {
            Self::EverydayLined => NotebookCover::ClassicNavy,
            Self::LectureCornell => NotebookCover::PlumStudio,
            Self::EngineeringGrid => NotebookCover::SlateGraphite,
            Self::BulletDotted => NotebookCover::SageGreen,
            Self::SketchBlank => NotebookCover::Terracotta,
            Self::MidnightSlate => NotebookCover::SlateGraphite,
        }
    }

    pub fn template(self) -> PaperTemplate {
        match self {
            Self::EverydayLined => PaperTemplate::RuledNarrow,
            Self::LectureCornell => PaperTemplate::Cornell,
            Self::EngineeringGrid => PaperTemplate::Grid,
            Self::BulletDotted => PaperTemplate::Dotted,
            Self::SketchBlank => PaperTemplate::Blank,
            Self::MidnightSlate => PaperTemplate::Grid,
        }
    }

    pub fn paper_color(self) -> PaperColor {
        match self {
            Self::EverydayLined
            | Self::LectureCornell
            | Self::BulletDotted
            | Self::EngineeringGrid
            | Self::SketchBlank => PaperColor::PureWhite,
            Self::MidnightSlate => PaperColor::DarkSlate,
        }
    }

    /// Creates a new notebook configured from this preset.
    pub fn create_document(self) -> Document {
        let mut doc = Document::new(1200, 1600);
        doc.title = self.default_title().to_string();
        doc.cover = self.cover();
        doc.paper_template = self.template();
        doc.paper_color = self.paper_color();
        doc.sync_active_to_pages();
        doc
    }
}

/// Orientation of a page sheet (Portrait or Landscape).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PageOrientation {
    #[default]
    Portrait,
    Landscape,
}

impl PageOrientation {
    pub const ALL: &[Self] = &[Self::Portrait, Self::Landscape];

    /// Display label used in pickers and accessibility strings.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Portrait => "Portrait",
            Self::Landscape => "Landscape",
        }
    }

    /// Plain-English explanation of what this orientation sets.
    #[must_use]
    pub const fn short_hint(self) -> &'static str {
        match self {
            Self::Portrait => "Vertical sheet (taller than wide)",
            Self::Landscape => "Horizontal sheet (wider than tall)",
        }
    }

    /// Returns the opposite orientation.
    #[must_use]
    pub const fn toggled(self) -> Self {
        match self {
            Self::Portrait => Self::Landscape,
            Self::Landscape => Self::Portrait,
        }
    }

    /// Infers orientation from `(width, height)` (`Portrait` when `width <= height`).
    #[must_use]
    pub const fn from_dimensions(width: u32, height: u32) -> Self {
        if width > height {
            Self::Landscape
        } else {
            Self::Portrait
        }
    }

    /// Rearranges `(width, height)` into `(w, h)` matching this orientation.
    #[must_use]
    pub const fn apply(self, width: u32, height: u32) -> (u32, u32) {
        let short = if width <= height { width } else { height };
        let long = if width >= height { width } else { height };
        match self {
            Self::Portrait => (short, long),
            Self::Landscape => (long, short),
        }
    }
}

/// Standard sheet resolution presets paired with user-defined custom dimensions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PageResolutionPreset {
    #[default]
    Standard,
    A4,
    UsLetter,
    A5Compact,
    Widescreen,
    Square,
    Custom,
}

impl PageResolutionPreset {
    pub const ALL: &[Self] = &[
        Self::Standard,
        Self::A4,
        Self::UsLetter,
        Self::A5Compact,
        Self::Widescreen,
        Self::Square,
        Self::Custom,
    ];

    /// Short title for visual preset cards without embedded pixel numbers.
    #[must_use]
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Standard => "Standard",
            Self::A4 => "A4",
            Self::UsLetter => "US Letter",
            Self::A5Compact => "A5 Compact",
            Self::Widescreen => "16:9 Wide",
            Self::Square => "Square",
            Self::Custom => "Custom Size",
        }
    }

    /// Compact aspect/standard badge shown on visual format cards.
    #[must_use]
    pub const fn ratio_badge(self) -> &'static str {
        match self {
            Self::Standard => "3:4",
            Self::A4 => "ISO 216",
            Self::UsLetter => "ANSI",
            Self::A5Compact => "Pocket",
            Self::Widescreen => "16:9",
            Self::Square => "1:1",
            Self::Custom => "W × H",
        }
    }

    /// Short display name for dropdowns and summary pills.
    #[must_use]
    pub const fn short_label(self) -> &'static str {
        match self {
            Self::Standard => "Standard (3:4)",
            Self::A4 => "A4",
            Self::UsLetter => "US Letter",
            Self::A5Compact => "A5 Compact",
            Self::Widescreen => "Widescreen (16:9)",
            Self::Square => "Square (1:1)",
            Self::Custom => "Custom",
        }
    }

    /// Full label including pixel/point dimensions for presets.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Standard => "Standard (1200 × 1600)",
            Self::A4 => "A4 (1190 × 1684)",
            Self::UsLetter => "US Letter (1224 × 1584)",
            Self::A5Compact => "A5 Compact (840 × 1190)",
            Self::Widescreen => "Widescreen 16:9 (1920 × 1080)",
            Self::Square => "Square (1400 × 1400)",
            Self::Custom => "Custom Size",
        }
    }

    /// Plain-English explanation of this page resolution preset.
    #[must_use]
    pub const fn description(self) -> &'static str {
        match self {
            Self::Standard => {
                "Default 3:4 studio sheet sized for everyday note-taking and crisp exports."
            }
            Self::A4 => "International ISO A4 proportions scaled for natural handwriting.",
            Self::UsLetter => {
                "North American US Letter proportions scaled for printing and handouts."
            }
            Self::A5Compact => "Compact pocket notebook dimensions for focused lists and memos.",
            Self::Widescreen => "Wide 16:9 HD canvas suited for slides, diagrams, and boards.",
            Self::Square => "Balanced 1:1 square sheet for sketches, charts, and mind maps.",
            Self::Custom => "Enter any custom page width and height between 64 and 8192 pt.",
        }
    }

    /// Default `(width, height)` dimensions in page points for this preset.
    #[must_use]
    pub const fn dimensions(self) -> (u32, u32) {
        match self {
            Self::Standard | Self::Custom => (1200, 1600),
            Self::A4 => (1190, 1684),
            Self::UsLetter => (1224, 1584),
            Self::A5Compact => (840, 1190),
            Self::Widescreen => (1920, 1080),
            Self::Square => (1400, 1400),
        }
    }

    /// Default orientation for this preset (`Landscape` for 16:9 Widescreen, `Portrait` otherwise).
    #[must_use]
    pub const fn default_orientation(self) -> PageOrientation {
        match self {
            Self::Widescreen => PageOrientation::Landscape,
            Self::Standard
            | Self::A4
            | Self::UsLetter
            | Self::A5Compact
            | Self::Square
            | Self::Custom => PageOrientation::Portrait,
        }
    }

    /// Whether switching between Portrait and Landscape changes this preset's dimensions.
    #[must_use]
    pub const fn supports_orientation(self) -> bool {
        !matches!(self, Self::Square)
    }

    /// Returns `(width, height)` for this preset in the requested `orientation`.
    #[must_use]
    pub const fn dimensions_with_orientation(self, orientation: PageOrientation) -> (u32, u32) {
        let (w, h) = self.dimensions();
        orientation.apply(w, h)
    }

    /// Detects the matching built-in preset (in either orientation) and active [`PageOrientation`].
    #[must_use]
    pub fn detect(width: u32, height: u32) -> (Self, PageOrientation) {
        let orientation = PageOrientation::from_dimensions(width, height);
        for &preset in Self::ALL {
            if preset == Self::Custom {
                continue;
            }
            let (pw, ph) = preset.dimensions();
            if (pw == width && ph == height) || (ph == width && pw == height) {
                return (preset, orientation);
            }
        }
        (Self::Custom, orientation)
    }

    /// Matches `(width, height)` dimensions (Portrait or Landscape) to a built-in preset, or [`Self::Custom`].
    #[must_use]
    pub fn from_dimensions(width: u32, height: u32) -> Self {
        Self::detect(width, height).0
    }
}

/// Individual page stored inside a multi-page notebook document.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NotebookPage {
    pub width: u32,
    pub height: u32,
    pub paper_template: PaperTemplate,
    pub paper_color: PaperColor,
    pub strokes: Vec<Arc<InkStroke>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub texts: Vec<Arc<TextItem>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shapes: Vec<Arc<GeometricShape>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<Arc<PageImage>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pdf_backdrop: Option<PdfPageBackdrop>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub bookmarked: bool,
    #[serde(default, skip_serializing_if = "is_zero_u8")]
    pub backdrop_rotation: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_image_backdrop: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_template_id: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub is_cover: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub page_spaces: Vec<PageSpaceBand>,
}

impl NotebookPage {
    pub fn new(
        width: u32,
        height: u32,
        paper_template: PaperTemplate,
        paper_color: PaperColor,
    ) -> Self {
        Self {
            width: width.clamp(64, 8192),
            height: height.clamp(64, 8192),
            paper_template,
            paper_color,
            strokes: Vec::new(),
            texts: Vec::new(),
            shapes: Vec::new(),
            images: Vec::new(),
            pdf_backdrop: None,
            bookmarked: false,
            backdrop_rotation: 0,
            custom_image_backdrop: None,
            custom_template_id: None,
            is_cover: false,
            page_spaces: Vec::new(),
        }
    }

    /// Returns the highest draw-order rank currently present on this page.
    pub fn max_z_order(&self) -> u64 {
        max_z_order_across(&self.strokes, &self.shapes, &self.texts, &self.images)
    }

    /// Returns the highest persistent group identifier used on this page.
    #[must_use]
    pub fn max_group_id(&self) -> u64 {
        self.strokes
            .iter()
            .map(|item| item.group_id)
            .chain(self.shapes.iter().map(|item| item.group_id))
            .chain(self.texts.iter().map(|item| item.group_id))
            .chain(self.images.iter().map(|item| item.group_id))
            .max()
            .unwrap_or(0)
    }

    /// Builds sorted back-to-front draw batches for this page.
    pub fn paint_steps(&self) -> Vec<PagePaintStep> {
        page_paint_steps(&self.strokes, &self.shapes, &self.texts, &self.images)
    }

    /// Returns `true` when the page contains any user annotations (strokes, text boxes, shapes, or images).
    #[must_use]
    pub fn has_annotations(&self) -> bool {
        !self.strokes.is_empty()
            || !self.texts.is_empty()
            || !self.shapes.is_empty()
            || !self.images.is_empty()
    }

    /// Returns `true` when any stroke, shape, image, or text box extends beyond this page's bounds.
    #[must_use]
    pub fn has_out_of_bounds_annotations(&self) -> bool {
        let w = f64::from(self.width.max(1));
        let h = f64::from(self.height.max(1));
        strokes_out_of_bounds(&self.strokes, w, h)
            || shapes_out_of_bounds(&self.shapes, w, h)
            || images_out_of_bounds(&self.images, w, h)
            || texts_out_of_bounds(&self.texts, self.width.max(1), w, h)
    }
}

const OUT_OF_BOUNDS_EPS: f64 = 1.0;

#[inline]
fn point_outside_page_bounds(x: f64, y: f64, width: f64, height: f64) -> bool {
    x.is_finite()
        && y.is_finite()
        && (x < -OUT_OF_BOUNDS_EPS
            || y < -OUT_OF_BOUNDS_EPS
            || x > width + OUT_OF_BOUNDS_EPS
            || y > height + OUT_OF_BOUNDS_EPS)
}

fn strokes_out_of_bounds(strokes: &[Arc<InkStroke>], w: f64, h: f64) -> bool {
    for stroke in strokes {
        // Fast-path: `stroke.bounds` is strictly inflated by stroke size padding, so a fully
        // contained `bounds` guarantees every smoothed point sits strictly inside the page.
        if stroke.bounds.x >= 0.0
            && stroke.bounds.y >= 0.0
            && stroke.bounds.right() <= w
            && stroke.bounds.bottom() <= h
        {
            continue;
        }
        if stroke
            .smoothed_points
            .iter()
            .any(|s| point_outside_page_bounds(s.x, s.y, w, h))
        {
            return true;
        }
    }
    false
}

fn shapes_out_of_bounds(shapes: &[Arc<GeometricShape>], w: f64, h: f64) -> bool {
    for shape in shapes {
        for (pts, _) in shape.sanitized().path_segments() {
            if pts
                .iter()
                .any(|pt| point_outside_page_bounds(pt.x, pt.y, w, h))
            {
                return true;
            }
        }
    }
    false
}

fn images_out_of_bounds(images: &[Arc<PageImage>], w: f64, h: f64) -> bool {
    images.iter().any(|img| {
        img.corners()
            .into_iter()
            .any(|pt| point_outside_page_bounds(pt.x, pt.y, w, h))
    })
}

fn estimate_text_char_advance(item: &TextItem, ch: char) -> f32 {
    let base = if item.font == TextFont::Monospace {
        item.size * 0.62
    } else if ch == ' ' {
        item.size * 0.28
    } else {
        item.size * 0.54
    };
    (base + item.letter_spacing).max(1.0)
}

fn texts_out_of_bounds(texts: &[Arc<TextItem>], page_width_u32: u32, w: f64, h: f64) -> bool {
    for text in texts {
        let clean = text.sanitized();
        if clean.text.trim().is_empty() && !clean.is_sticky_note() {
            continue;
        }
        if point_outside_page_bounds(clean.x, clean.y, w, h) {
            return true;
        }
        let max_w = clean.effective_max_width(page_width_u32);
        let lines = wrap_text_lines(&clean.text, max_w, |ch| {
            estimate_text_char_advance(&clean, ch)
        });
        let measured_w = lines
            .iter()
            .map(|line| {
                line.chars()
                    .map(|ch| estimate_text_char_advance(&clean, ch))
                    .sum::<f32>()
            })
            .fold(0.0_f32, f32::max)
            .min(max_w);
        let content_h = (lines.len().max(1) as f32) * clean.size * clean.line_spacing;
        let (box_w, box_h) = if clean.is_sticky_note() {
            let (cw, ch, _pad) = clean.sticky_note_box_metrics(page_width_u32, content_h);
            (f64::from(cw), f64::from(ch))
        } else {
            (f64::from(measured_w.max(0.0)), f64::from(content_h))
        };
        let (sin, cos) = clean.angle_degrees.to_radians().sin_cos();
        for (lx, ly) in [(box_w, 0.0), (box_w, box_h), (0.0, box_h)] {
            let px = clean.x + lx * cos - ly * sin;
            let py = clean.y + lx * sin + ly * cos;
            if point_outside_page_bounds(px, py, w, h) {
                return true;
            }
        }
    }
    false
}

/// Pure PaperCraft multi-page notebook document.
#[derive(Clone, Debug, PartialEq)]
pub struct Document {
    /// Client-generated stable identifier (UUID) preserved across `.ncraft` saves and sync.
    pub id: String,
    pub title: String,
    pub cover: NotebookCover,
    pub custom_cover: Option<EmbeddedCoverImage>,
    pub folder_path: String,
    pub favorite: bool,
    pub tags: Vec<String>,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
    /// UTC timestamp of the latest metadata-only change (`title`, `cover`, `folder_path`, `favorite`, `tags`).
    pub meta_updated_at_ms: i64,
    pub width: u32,
    pub height: u32,
    pub paper_template: PaperTemplate,
    pub paper_color: PaperColor,
    pub strokes: Vec<Arc<InkStroke>>,
    pub texts: Vec<Arc<TextItem>>,
    pub shapes: Vec<Arc<GeometricShape>>,
    pub images: Vec<Arc<PageImage>>,
    pub pdf_backdrop: Option<PdfPageBackdrop>,
    pub pdf_documents: Vec<EmbeddedPdf>,
    pub bookmarked: bool,
    pub backdrop_rotation: u8,
    pub custom_image_backdrop: Option<usize>,
    pub custom_template_id: Option<String>,
    pub is_cover: bool,
    pub page_spaces: Vec<PageSpaceBand>,
    pub image_templates: Vec<EmbeddedImageTemplate>,
    pub next_stroke_id: u64,
    pub pages: Vec<NotebookPage>,
    pub current_page: usize,
}

#[derive(Serialize)]
struct DocumentWireSer<'a> {
    #[serde(skip_serializing_if = "str::is_empty")]
    id: &'a str,
    title: &'a str,
    cover: NotebookCover,
    #[serde(skip_serializing_if = "Option::is_none")]
    custom_cover: Option<&'a EmbeddedCoverImage>,
    #[serde(skip_serializing_if = "String::is_empty")]
    folder_path: String,
    #[serde(skip_serializing_if = "is_false")]
    favorite: bool,
    #[serde(skip_serializing_if = "<[String]>::is_empty")]
    tags: &'a [String],
    #[serde(skip_serializing_if = "is_zero_i64")]
    created_at_ms: i64,
    #[serde(skip_serializing_if = "is_zero_i64")]
    updated_at_ms: i64,
    #[serde(skip_serializing_if = "is_zero_i64")]
    meta_updated_at_ms: i64,
    width: u32,
    height: u32,
    paper_template: PaperTemplate,
    paper_color: PaperColor,
    #[serde(skip_serializing_if = "Option::is_none")]
    strokes: Option<&'a [Arc<InkStroke>]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    texts: Option<&'a [Arc<TextItem>]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    shapes: Option<&'a [Arc<GeometricShape>]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    images: Option<&'a [Arc<PageImage>]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pdf_backdrop: Option<PdfPageBackdrop>,
    #[serde(skip_serializing_if = "Option::is_none")]
    bookmarked: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    backdrop_rotation: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    custom_image_backdrop: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    custom_template_id: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    is_cover: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    page_spaces: Option<&'a [PageSpaceBand]>,
    #[serde(skip_serializing_if = "<[EmbeddedPdf]>::is_empty")]
    pdf_documents: &'a [EmbeddedPdf],
    #[serde(skip_serializing_if = "<[EmbeddedImageTemplate]>::is_empty")]
    image_templates: &'a [EmbeddedImageTemplate],
    next_stroke_id: u64,
    pages: &'a [NotebookPage],
    current_page: usize,
}

#[derive(Deserialize)]
struct DocumentWireDe {
    #[serde(default)]
    id: String,
    #[serde(default = "default_notebook_title")]
    title: String,
    #[serde(default)]
    cover: NotebookCover,
    #[serde(default)]
    custom_cover: Option<EmbeddedCoverImage>,
    #[serde(default)]
    folder_path: String,
    #[serde(default)]
    favorite: bool,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    created_at_ms: i64,
    #[serde(default)]
    updated_at_ms: i64,
    #[serde(default)]
    meta_updated_at_ms: i64,
    width: u32,
    height: u32,
    paper_template: PaperTemplate,
    paper_color: PaperColor,
    #[serde(default)]
    strokes: Option<Vec<Arc<InkStroke>>>,
    #[serde(default)]
    texts: Option<Vec<Arc<TextItem>>>,
    #[serde(default)]
    shapes: Option<Vec<Arc<GeometricShape>>>,
    #[serde(default)]
    images: Option<Vec<Arc<PageImage>>>,
    #[serde(default)]
    pdf_backdrop: Option<PdfPageBackdrop>,
    #[serde(default)]
    bookmarked: Option<bool>,
    #[serde(default)]
    backdrop_rotation: Option<u8>,
    #[serde(default)]
    custom_image_backdrop: Option<usize>,
    #[serde(default)]
    custom_template_id: Option<String>,
    #[serde(default)]
    is_cover: Option<bool>,
    #[serde(default)]
    page_spaces: Option<Vec<PageSpaceBand>>,
    #[serde(default)]
    pdf_documents: Vec<EmbeddedPdf>,
    #[serde(default)]
    image_templates: Vec<EmbeddedImageTemplate>,
    next_stroke_id: u64,
    #[serde(default)]
    pages: Vec<NotebookPage>,
    #[serde(default)]
    current_page: usize,
}

fn sanitize_text_items(items: &mut Vec<Arc<TextItem>>) {
    items.truncate(MAX_PAGE_TEXT_ITEMS);
    let mut remaining_chars = MAX_PAGE_TEXT_CHARS;
    for item in items.iter_mut() {
        let mut clean = item.as_ref().sanitized();
        if clean.text.chars().count() > remaining_chars {
            clean.text = clean.text.chars().take(remaining_chars).collect();
        }
        remaining_chars = remaining_chars.saturating_sub(clean.text.chars().count());
        *item = Arc::new(clean);
    }
}

fn sanitize_document_text(doc: &mut Document) {
    sanitize_text_items(&mut doc.texts);
    for page in &mut doc.pages {
        sanitize_text_items(&mut page.texts);
    }
}

fn sanitize_shape_items(items: &mut Vec<Arc<GeometricShape>>) {
    items.truncate(MAX_PAGE_SHAPES);
    for item in items.iter_mut() {
        *item = Arc::new(item.as_ref().sanitized());
    }
}

fn sanitize_document_shapes(doc: &mut Document) {
    sanitize_shape_items(&mut doc.shapes);
    for page in &mut doc.pages {
        sanitize_shape_items(&mut page.shapes);
    }
}

fn sanitize_image_items(items: &mut Vec<Arc<PageImage>>) {
    let mut clean_list = Vec::with_capacity(items.len().min(MAX_PAGE_IMAGES));
    let mut total_bytes = 0_usize;
    for item in items.iter().take(MAX_PAGE_IMAGES) {
        let clean = item.as_ref().sanitized();
        if !clean.has_payload() {
            continue;
        }
        let next_total = total_bytes.saturating_add(clean.payload_byte_len());
        if next_total > MAX_PAGE_IMAGE_BYTES {
            break;
        }
        total_bytes = next_total;
        clean_list.push(Arc::new(clean));
    }
    *items = clean_list;
}

fn sanitize_document_images(doc: &mut Document) {
    sanitize_image_items(&mut doc.images);
    for page in &mut doc.pages {
        sanitize_image_items(&mut page.images);
    }
}

fn remap_pdf_backdrop(
    backdrop: Option<PdfPageBackdrop>,
    remap: &[Option<usize>],
) -> Option<PdfPageBackdrop> {
    let b = backdrop?;
    let new_idx = remap.get(b.pdf_index).copied().flatten()?;
    Some(PdfPageBackdrop {
        pdf_index: new_idx,
        page_index: b.page_index,
    })
}

fn sanitize_template_id_opt(raw: Option<&str>) -> Option<String> {
    let clean = sanitize_template_id(raw?);
    (!clean.is_empty()).then_some(clean)
}

fn remap_image_backdrop(backdrop: Option<usize>, remap: &[Option<usize>]) -> Option<usize> {
    let idx = backdrop?;
    remap.get(idx).copied().flatten()
}

fn sanitize_document_image_templates(doc: &mut Document) {
    let mut clean_templates =
        Vec::with_capacity(doc.image_templates.len().min(MAX_DOCUMENT_IMAGE_TEMPLATES));
    let mut remap: Vec<Option<usize>> = Vec::with_capacity(doc.image_templates.len());
    let mut total_bytes = 0_usize;

    for tpl in doc
        .image_templates
        .iter()
        .take(MAX_DOCUMENT_IMAGE_TEMPLATES)
    {
        let clean = tpl.sanitized();
        if clean.png_bytes.is_empty() {
            remap.push(None);
            continue;
        }
        let next_total = total_bytes.saturating_add(clean.png_bytes.len());
        if next_total > MAX_DOCUMENT_IMAGE_TEMPLATE_BYTES {
            remap.push(None);
            continue;
        }
        total_bytes = next_total;
        let new_idx = clean_templates.len();
        clean_templates.push(clean);
        remap.push(Some(new_idx));
    }

    doc.image_templates = clean_templates;
    doc.custom_image_backdrop = remap_image_backdrop(doc.custom_image_backdrop, &remap);
    doc.custom_template_id = sanitize_template_id_opt(doc.custom_template_id.as_deref());
    doc.backdrop_rotation %= 4;
    for page in &mut doc.pages {
        page.custom_image_backdrop = remap_image_backdrop(page.custom_image_backdrop, &remap);
        page.custom_template_id = sanitize_template_id_opt(page.custom_template_id.as_deref());
        page.backdrop_rotation %= 4;
    }
}

fn sanitize_document_pdfs(doc: &mut Document) {
    let mut clean_pdfs = Vec::with_capacity(doc.pdf_documents.len());
    let mut remap: Vec<Option<usize>> = Vec::with_capacity(doc.pdf_documents.len());

    for pdf in &doc.pdf_documents {
        let clean = pdf.sanitized();
        if clean.bytes.is_empty() {
            remap.push(None);
            continue;
        }
        let new_idx = clean_pdfs.len();
        clean_pdfs.push(clean);
        remap.push(Some(new_idx));
    }

    doc.pdf_documents = clean_pdfs;
    doc.pdf_backdrop = remap_pdf_backdrop(doc.pdf_backdrop, &remap);
    for page in &mut doc.pages {
        page.pdf_backdrop = remap_pdf_backdrop(page.pdf_backdrop, &remap);
    }
}

fn sanitize_document_cover(doc: &mut Document) {
    doc.custom_cover = doc
        .custom_cover
        .as_ref()
        .and_then(EmbeddedCoverImage::sanitized);
    for (idx, page) in doc.pages.iter_mut().enumerate() {
        if idx > 0 {
            page.is_cover = false;
        }
    }
    if !doc.pages.is_empty() {
        let active = doc.active_page_index();
        doc.is_cover = doc.pages.get(active).is_some_and(|p| p.is_cover);
    }
}

impl Serialize for Document {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        // When `pages` already holds the exact active page snapshot, omit redundant top-level
        // stroke and text copies to avoid duplicating active-page payloads.
        let active_synced = !self.pages.is_empty()
            && self.pages.get(self.active_page_index()) == Some(&self.active_page_snapshot());
        let strokes = (!active_synced).then_some(self.strokes.as_slice());
        let texts = (!active_synced).then_some(self.texts.as_slice());
        let shapes = (!active_synced).then_some(self.shapes.as_slice());
        let images = (!active_synced).then_some(self.images.as_slice());
        let pdf_backdrop = (!active_synced).then_some(self.pdf_backdrop).flatten();
        let bookmarked = (!active_synced && self.bookmarked).then_some(true);
        let backdrop_rotation = (!active_synced && !self.backdrop_rotation.is_multiple_of(4))
            .then_some(self.backdrop_rotation % 4);
        let custom_image_backdrop = (!active_synced)
            .then_some(self.custom_image_backdrop)
            .flatten();
        let custom_template_id = (!active_synced)
            .then_some(self.custom_template_id.as_deref())
            .flatten();
        let is_cover = (!active_synced && self.is_cover).then_some(true);
        let page_spaces =
            (!active_synced && !self.page_spaces.is_empty()).then_some(self.page_spaces.as_slice());
        let clean_id = sanitize_notebook_id(&self.id);
        let wire = DocumentWireSer {
            id: &clean_id,
            title: &self.title,
            cover: self.cover,
            custom_cover: self.custom_cover.as_ref(),
            folder_path: sanitize_folder_path(&self.folder_path),
            favorite: self.favorite,
            tags: &self.tags,
            created_at_ms: self.created_at_ms.max(0),
            updated_at_ms: self.updated_at_ms.max(0),
            meta_updated_at_ms: self.meta_updated_at_ms.max(0),
            width: self.width,
            height: self.height,
            paper_template: self.paper_template,
            paper_color: self.paper_color,
            strokes,
            texts,
            shapes,
            images,
            pdf_backdrop,
            bookmarked,
            backdrop_rotation,
            custom_image_backdrop,
            custom_template_id,
            is_cover,
            page_spaces,
            pdf_documents: &self.pdf_documents,
            image_templates: &self.image_templates,
            next_stroke_id: self.next_stroke_id,
            pages: &self.pages,
            current_page: self.current_page,
        };
        wire.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Document {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let wire = DocumentWireDe::deserialize(deserializer)?;
        let active_from_pages = wire.strokes.is_none()
            && wire.texts.is_none()
            && wire.shapes.is_none()
            && wire.images.is_none()
            && wire.pdf_backdrop.is_none()
            && wire.bookmarked.is_none()
            && wire.backdrop_rotation.is_none()
            && wire.custom_image_backdrop.is_none()
            && wire.custom_template_id.is_none()
            && wire.is_cover.is_none()
            && wire.page_spaces.is_none()
            && !wire.pages.is_empty();
        let mut doc = Self {
            id: sanitize_notebook_id(&wire.id),
            title: sanitize_notebook_title(&wire.title),
            cover: wire.cover,
            custom_cover: wire.custom_cover.and_then(|c| c.sanitized()),
            folder_path: sanitize_folder_path(&wire.folder_path),
            favorite: wire.favorite,
            tags: sanitize_notebook_tags(&wire.tags),
            created_at_ms: wire.created_at_ms.max(0),
            updated_at_ms: wire.updated_at_ms.max(0),
            meta_updated_at_ms: wire.meta_updated_at_ms.max(0),
            width: wire.width.clamp(64, 8192),
            height: wire.height.clamp(64, 8192),
            paper_template: wire.paper_template,
            paper_color: wire.paper_color,
            strokes: wire.strokes.unwrap_or_default(),
            texts: wire.texts.unwrap_or_default(),
            shapes: wire.shapes.unwrap_or_default(),
            images: wire.images.unwrap_or_default(),
            pdf_backdrop: wire.pdf_backdrop,
            pdf_documents: wire.pdf_documents,
            bookmarked: wire.bookmarked.unwrap_or(false),
            backdrop_rotation: wire.backdrop_rotation.unwrap_or(0) % 4,
            custom_image_backdrop: wire.custom_image_backdrop,
            custom_template_id: wire.custom_template_id,
            is_cover: wire.is_cover.unwrap_or(false),
            page_spaces: wire
                .page_spaces
                .map(|s| normalize_page_spaces(&s, wire.height))
                .unwrap_or_default(),
            image_templates: wire.image_templates,
            next_stroke_id: wire.next_stroke_id,
            pages: wire.pages,
            current_page: wire.current_page,
        };
        if active_from_pages {
            doc.load_active_from_pages();
        }
        sanitize_document_text(&mut doc);
        sanitize_document_shapes(&mut doc);
        sanitize_document_images(&mut doc);
        sanitize_document_pdfs(&mut doc);
        sanitize_document_image_templates(&mut doc);
        sanitize_document_cover(&mut doc);
        Ok(doc)
    }
}

impl Default for Document {
    fn default() -> Self {
        Self::new(1200, 1600)
    }
}

impl Document {
    pub fn new(width: u32, height: u32) -> Self {
        let w = width.clamp(64, 8192);
        let h = height.clamp(64, 8192);
        let template = PaperTemplate::RuledNarrow;
        let color = PaperColor::PureWhite;
        Self {
            id: String::new(),
            title: default_notebook_title(),
            cover: NotebookCover::default(),
            custom_cover: None,
            folder_path: String::new(),
            favorite: false,
            tags: Vec::new(),
            created_at_ms: 0,
            updated_at_ms: 0,
            meta_updated_at_ms: 0,
            width: w,
            height: h,
            paper_template: template,
            paper_color: color,
            strokes: Vec::new(),
            texts: Vec::new(),
            shapes: Vec::new(),
            images: Vec::new(),
            pdf_backdrop: None,
            pdf_documents: Vec::new(),
            bookmarked: false,
            backdrop_rotation: 0,
            custom_image_backdrop: None,
            custom_template_id: None,
            is_cover: false,
            page_spaces: Vec::new(),
            image_templates: Vec::new(),
            next_stroke_id: 1,
            pages: vec![NotebookPage::new(w, h, template, color)],
            current_page: 0,
        }
    }

    /// Returns `true` when Page 1 (`pages[0]`) is pinned as the notebook cover page.
    #[must_use]
    pub fn has_cover_page(&self) -> bool {
        if self.pages.is_empty() {
            return self.is_cover;
        }
        if self.active_page_index() == 0 {
            self.is_cover
        } else {
            self.pages.first().is_some_and(|p| p.is_cover)
        }
    }

    /// Returns the index of the first non-cover writing sheet (`1` when a cover page exists and
    /// at least one content page follows, otherwise `0`).
    #[must_use]
    pub fn first_content_page_index(&self) -> usize {
        if self.has_cover_page() && self.page_count() > 1 {
            1
        } else {
            0
        }
    }

    /// Human-readable cover name preferring an uploaded custom cover's label.
    #[must_use]
    pub fn cover_display_label(&self) -> String {
        if let Some(cov) = self
            .custom_cover
            .as_ref()
            .and_then(EmbeddedCoverImage::sanitized)
        {
            cov.name
        } else {
            self.cover.display_label()
        }
    }

    /// Idempotently ensures Page 1 (`pages[0]`) is a pinned drawable cover page.
    ///
    /// Existing pages and annotations are preserved; returns `true` when a cover page was added.
    pub fn ensure_cover_page(&mut self) -> bool {
        self.sync_active_to_pages();
        for page in self.pages.iter_mut().skip(1) {
            page.is_cover = false;
        }
        if self.pages.first().is_some_and(|p| p.is_cover) {
            self.load_active_from_pages();
            return false;
        }
        let first = self
            .pages
            .first()
            .map(|p| (p.width, p.height, p.paper_template, p.paper_color))
            .unwrap_or((
                self.width,
                self.height,
                self.paper_template,
                self.paper_color,
            ));
        let mut cover_page = NotebookPage::new(first.0, first.1, first.2, first.3);
        cover_page.is_cover = true;
        self.pages.insert(0, cover_page);
        if self.current_page > 0 {
            self.current_page = self.current_page.saturating_add(1);
        }
        self.load_active_from_pages();
        true
    }

    pub fn alloc_stroke_id(&mut self) -> StrokeId {
        let id = StrokeId(self.next_stroke_id);
        self.next_stroke_id = self.next_stroke_id.saturating_add(1);
        id
    }

    /// Captures the currently active top-level page state as a `NotebookPage`.
    pub fn active_page_snapshot(&self) -> NotebookPage {
        NotebookPage {
            width: self.width.clamp(64, 8192),
            height: self.height.clamp(64, 8192),
            paper_template: self.paper_template,
            paper_color: self.paper_color,
            strokes: self.strokes.clone(),
            texts: self.texts.clone(),
            shapes: self.shapes.clone(),
            images: self.images.clone(),
            pdf_backdrop: self.pdf_backdrop,
            bookmarked: self.bookmarked,
            backdrop_rotation: self.backdrop_rotation % 4,
            custom_image_backdrop: self.custom_image_backdrop,
            custom_template_id: sanitize_template_id_opt(self.custom_template_id.as_deref()),
            is_cover: self.is_cover,
            page_spaces: normalize_page_spaces(&self.page_spaces, self.height),
        }
    }

    fn ensure_pages_initialized(&mut self) {
        if self.pages.is_empty() {
            self.pages.push(self.active_page_snapshot());
            self.current_page = 0;
        }
        let max_idx = self.pages.len().saturating_sub(1);
        if self.current_page > max_idx {
            self.current_page = max_idx;
        }
    }

    /// Writes the active top-level page fields back into `self.pages[self.current_page]`.
    pub fn sync_active_to_pages(&mut self) {
        self.ensure_pages_initialized();
        let snap = self.active_page_snapshot();
        if let Some(slot) = self.pages.get_mut(self.current_page) {
            *slot = snap;
        }
    }

    /// Loads `self.pages[self.current_page]` into the top-level active page fields.
    pub fn load_active_from_pages(&mut self) {
        self.ensure_pages_initialized();
        if let Some(page) = self.pages.get(self.current_page).cloned() {
            self.width = page.width.clamp(64, 8192);
            self.height = page.height.clamp(64, 8192);
            self.paper_template = page.paper_template;
            self.paper_color = page.paper_color;
            self.strokes = page.strokes;
            self.texts = page.texts;
            self.shapes = page.shapes;
            self.images = page.images;
            self.pdf_backdrop = page.pdf_backdrop;
            self.bookmarked = page.bookmarked;
            self.backdrop_rotation = page.backdrop_rotation % 4;
            self.custom_image_backdrop = page.custom_image_backdrop;
            self.custom_template_id = page.custom_template_id;
            self.is_cover = page.is_cover;
            self.page_spaces = normalize_page_spaces(&page.page_spaces, self.height);
        }
    }

    /// Returns the highest draw-order rank currently used on the active page.
    pub fn max_z_order_on_page(&self) -> u64 {
        max_z_order_across(&self.strokes, &self.shapes, &self.texts, &self.images)
    }

    /// Allocates the next strictly-increasing draw-order rank for the active page.
    pub fn alloc_z_order(&self) -> u64 {
        self.max_z_order_on_page().saturating_add(1).max(1)
    }

    /// Returns the highest group identifier used anywhere in this notebook.
    #[must_use]
    pub fn max_group_id(&self) -> u64 {
        self.pages
            .iter()
            .map(NotebookPage::max_group_id)
            .chain(std::iter::once(
                self.strokes
                    .iter()
                    .map(|item| item.group_id)
                    .chain(self.shapes.iter().map(|item| item.group_id))
                    .chain(self.texts.iter().map(|item| item.group_id))
                    .chain(self.images.iter().map(|item| item.group_id))
                    .max()
                    .unwrap_or(0),
            ))
            .max()
            .unwrap_or(0)
    }

    fn used_group_ids(&self) -> HashSet<u64> {
        fn extend_page(ids: &mut HashSet<u64>, page: &NotebookPage) {
            ids.extend(page.strokes.iter().map(|item| item.group_id));
            ids.extend(page.shapes.iter().map(|item| item.group_id));
            ids.extend(page.texts.iter().map(|item| item.group_id));
            ids.extend(page.images.iter().map(|item| item.group_id));
        }

        let mut used = HashSet::new();
        for page in &self.pages {
            extend_page(&mut used, page);
        }
        let active = self.active_page_snapshot();
        extend_page(&mut used, &active);
        used.remove(&0);
        used
    }

    /// Returns fresh, non-zero group identifiers without changing the document.
    #[must_use]
    pub fn alloc_group_ids(&self, count: usize) -> Vec<u64> {
        let mut used = self.used_group_ids();
        let mut allocated = Vec::with_capacity(count);
        let mut candidate = used
            .iter()
            .copied()
            .max()
            .unwrap_or(0)
            .saturating_add(1)
            .max(1);
        while allocated.len() < count {
            while candidate == 0 || used.contains(&candidate) {
                candidate = if candidate == u64::MAX {
                    1
                } else {
                    candidate + 1
                };
            }
            used.insert(candidate);
            allocated.push(candidate);
            candidate = candidate.saturating_add(1);
        }
        allocated
    }

    /// Returns a fresh group identifier without changing the document.
    #[must_use]
    pub fn alloc_group_id(&self) -> u64 {
        self.alloc_group_ids(1).first().copied().unwrap_or(1)
    }

    /// Builds sorted back-to-front draw batches for the active page.
    pub fn page_paint_steps(&self) -> Vec<PagePaintStep> {
        page_paint_steps(&self.strokes, &self.shapes, &self.texts, &self.images)
    }

    /// Returns the embedded PDF and 0-based PDF page index referenced by `page`, if any.
    pub fn page_pdf_source(&self, page: &NotebookPage) -> Option<(&EmbeddedPdf, usize)> {
        let backdrop = page.pdf_backdrop?;
        let pdf = self.pdf_documents.get(backdrop.pdf_index)?;
        Some((pdf, backdrop.page_index))
    }

    /// Returns the embedded custom image template referenced by `page`, if any.
    pub fn page_custom_image_source(&self, page: &NotebookPage) -> Option<&EmbeddedImageTemplate> {
        let idx = page.custom_image_backdrop?;
        self.image_templates.get(idx)
    }

    /// Drops unreferenced entries in [`Self::pdf_documents`] and remaps page indices compactly.
    pub fn prune_unused_pdfs(&mut self) {
        self.sync_active_to_pages();
        if self.pdf_documents.is_empty() {
            self.pdf_backdrop = None;
            for page in &mut self.pages {
                page.pdf_backdrop = None;
            }
            return;
        }
        let mut used = vec![false; self.pdf_documents.len()];
        for page in &self.pages {
            if let Some(b) = page.pdf_backdrop
                && let Some(flag) = used.get_mut(b.pdf_index)
            {
                *flag = true;
            }
        }
        if used.iter().all(|&u| u) {
            return;
        }
        let mut remap = vec![None; self.pdf_documents.len()];
        let mut kept = Vec::new();
        for (idx, pdf) in std::mem::take(&mut self.pdf_documents)
            .into_iter()
            .enumerate()
        {
            if used.get(idx).copied().unwrap_or(false) {
                remap[idx] = Some(kept.len());
                kept.push(pdf);
            }
        }
        self.pdf_documents = kept;
        for page in &mut self.pages {
            page.pdf_backdrop = remap_pdf_backdrop(page.pdf_backdrop, &remap);
        }
        self.pdf_backdrop = remap_pdf_backdrop(self.pdf_backdrop, &remap);
    }

    /// Drops unreferenced entries in [`Self::image_templates`] and remaps page indices compactly.
    pub fn prune_unused_image_templates(&mut self) {
        self.sync_active_to_pages();
        if self.image_templates.is_empty() {
            self.custom_image_backdrop = None;
            for page in &mut self.pages {
                page.custom_image_backdrop = None;
            }
            return;
        }
        let mut used = vec![false; self.image_templates.len()];
        for page in &self.pages {
            if let Some(idx) = page.custom_image_backdrop
                && let Some(flag) = used.get_mut(idx)
            {
                *flag = true;
            }
        }
        if used.iter().all(|&u| u) {
            return;
        }
        let mut remap = vec![None; self.image_templates.len()];
        let mut kept = Vec::new();
        for (idx, tpl) in std::mem::take(&mut self.image_templates)
            .into_iter()
            .enumerate()
        {
            if used.get(idx).copied().unwrap_or(false) {
                remap[idx] = Some(kept.len());
                kept.push(tpl);
            }
        }
        self.image_templates = kept;
        for page in &mut self.pages {
            page.custom_image_backdrop = remap_image_backdrop(page.custom_image_backdrop, &remap);
        }
        self.custom_image_backdrop = remap_image_backdrop(self.custom_image_backdrop, &remap);
    }

    /// Prunes both unreferenced PDF documents and custom image templates.
    pub fn prune_unused_backdrops(&mut self) {
        self.prune_unused_pdfs();
        self.prune_unused_image_templates();
    }

    /// Inserts or deduplicates an embedded PDF on this document, returning its index.
    pub fn upsert_embedded_pdf(&mut self, pdf: EmbeddedPdf) -> Option<usize> {
        let clean = pdf.sanitized();
        if clean.bytes.is_empty() {
            return None;
        }
        if let Some(existing) = self
            .pdf_documents
            .iter()
            .position(|entry| entry.bytes.as_slice() == clean.bytes.as_slice())
        {
            return Some(existing);
        }
        let idx = self.pdf_documents.len();
        self.pdf_documents.push(clean);
        Some(idx)
    }

    /// Inserts or deduplicates an embedded custom image template on this document, returning its index.
    pub fn upsert_embedded_image_template(
        &mut self,
        template: EmbeddedImageTemplate,
    ) -> Option<usize> {
        let clean = template.sanitized();
        if clean.png_bytes.is_empty() {
            return None;
        }
        if let Some(existing) = self
            .image_templates
            .iter()
            .position(|entry| entry.png_bytes.as_slice() == clean.png_bytes.as_slice())
        {
            return Some(existing);
        }
        if self.image_templates.len() >= MAX_DOCUMENT_IMAGE_TEMPLATES {
            return None;
        }
        let used_bytes: usize = self
            .image_templates
            .iter()
            .map(|entry| entry.png_bytes.len())
            .sum();
        if used_bytes.saturating_add(clean.png_bytes.len()) > MAX_DOCUMENT_IMAGE_TEMPLATE_BYTES {
            return None;
        }
        let idx = self.image_templates.len();
        self.image_templates.push(clean);
        Some(idx)
    }

    /// Applies a saved [`CustomPaperTemplate`] as the paper backdrop of `page_index`.
    pub fn apply_custom_template_to_page(
        &mut self,
        page_index: usize,
        template: &CustomPaperTemplate,
    ) -> Result<(), String> {
        let clean_tpl = template
            .sanitized()
            .ok_or_else(|| "custom paper template payload is invalid or empty".to_string())?;
        self.sync_active_to_pages();
        if page_index >= self.pages.len() {
            return Err("target page index out of bounds".to_string());
        }
        if self.pages.get(page_index).is_some_and(|p| p.is_cover) {
            return Err("cannot replace the notebook cover page with a paper template".to_string());
        }
        match clean_tpl.kind {
            CustomTemplateKind::Image => {
                let img_idx = self
                    .upsert_embedded_image_template(EmbeddedImageTemplate {
                        name: clean_tpl.name,
                        png_bytes: clean_tpl.bytes,
                    })
                    .ok_or_else(|| "notebook custom image template limit reached".to_string())?;
                if let Some(page) = self.pages.get_mut(page_index) {
                    page.pdf_backdrop = None;
                    page.custom_image_backdrop = Some(img_idx);
                    page.custom_template_id = sanitize_template_id_opt(Some(&clean_tpl.id));
                    page.paper_template = PaperTemplate::Blank;
                    page.backdrop_rotation = 0;
                    page.width = clean_tpl.width.clamp(64, 8192);
                    page.height = clean_tpl.height.clamp(64, 8192);
                }
            }
            CustomTemplateKind::Pdf => {
                let pdf_idx = self
                    .upsert_embedded_pdf(EmbeddedPdf {
                        name: format!("{}.pdf", clean_tpl.name),
                        bytes: clean_tpl.bytes,
                    })
                    .ok_or_else(|| "notebook embedded PDF limit reached".to_string())?;
                if let Some(page) = self.pages.get_mut(page_index) {
                    page.custom_image_backdrop = None;
                    page.pdf_backdrop = Some(PdfPageBackdrop {
                        pdf_index: pdf_idx,
                        page_index: clean_tpl.pdf_page_index,
                    });
                    page.custom_template_id = sanitize_template_id_opt(Some(&clean_tpl.id));
                    page.paper_template = PaperTemplate::Blank;
                    page.backdrop_rotation = 0;
                    page.width = clean_tpl.width.clamp(64, 8192);
                    page.height = clean_tpl.height.clamp(64, 8192);
                }
            }
        }
        self.load_active_from_pages();
        self.prune_unused_backdrops();
        Ok(())
    }

    /// Clears any PDF or custom image template attached to `page_index`.
    pub fn clear_page_custom_template(&mut self, page_index: usize) -> bool {
        self.sync_active_to_pages();
        let Some(page) = self.pages.get_mut(page_index) else {
            return false;
        };
        page.pdf_backdrop = None;
        page.custom_image_backdrop = None;
        page.custom_template_id = None;
        page.backdrop_rotation = 0;
        self.load_active_from_pages();
        self.prune_unused_backdrops();
        true
    }

    /// Total page count in the notebook (always at least 1).
    pub fn page_count(&self) -> usize {
        self.pages.len().max(1)
    }

    /// 0-based index of the active page, guaranteed `< self.page_count()`.
    pub fn active_page_index(&self) -> usize {
        if self.pages.is_empty() {
            0
        } else {
            self.current_page.min(self.pages.len().saturating_sub(1))
        }
    }

    /// Switches to `index`, returning `false` if `index` is out of bounds.
    pub fn select_page(&mut self, index: usize) -> bool {
        self.sync_active_to_pages();
        if index >= self.pages.len() {
            return false;
        }
        self.current_page = index;
        self.load_active_from_pages();
        true
    }

    /// Reorders page `from` to index `to`, preserving the active page reference.
    pub fn move_page(&mut self, from: usize, to: usize) -> bool {
        self.sync_active_to_pages();
        if from >= self.pages.len()
            || to >= self.pages.len()
            || from == to
            || (self.has_cover_page() && (from == 0 || to == 0))
        {
            return false;
        }
        let page = self.pages.remove(from);
        self.pages.insert(to, page);
        self.current_page = if self.current_page == from {
            to
        } else if from < self.current_page && self.current_page <= to {
            self.current_page.saturating_sub(1)
        } else if to <= self.current_page && self.current_page < from {
            self.current_page.saturating_add(1)
        } else {
            self.current_page
        };
        self.load_active_from_pages();
        true
    }

    /// Rotates page `index` clockwise by `quarter_turns` 90-degree steps (negative values rotate CCW).
    pub fn rotate_page_quarter_turns(&mut self, index: usize, quarter_turns: i32) -> bool {
        let turns = quarter_turns.rem_euclid(4) as usize;
        if turns == 0 {
            return false;
        }
        self.sync_active_to_pages();
        let Some(page) = self.pages.get_mut(index) else {
            return false;
        };
        for _ in 0..turns {
            rotate_page_90_cw(page);
        }
        self.load_active_from_pages();
        true
    }

    /// Applies optional ruling `template` and/or `paper_color` across every page in the notebook.
    pub fn apply_template_to_all_pages(
        &mut self,
        template: Option<PaperTemplate>,
        paper_color: Option<PaperColor>,
        clear_custom_template: bool,
    ) {
        self.sync_active_to_pages();
        for page in &mut self.pages {
            if let Some(tpl) = template {
                page.paper_template = tpl;
            }
            if let Some(col) = paper_color {
                page.paper_color = col;
            }
            if clear_custom_template && !page.is_cover {
                page.pdf_backdrop = None;
                page.custom_image_backdrop = None;
                page.custom_template_id = None;
                page.backdrop_rotation = 0;
            }
        }
        self.load_active_from_pages();
        if clear_custom_template {
            self.prune_unused_backdrops();
        }
    }

    /// Applies a saved [`CustomPaperTemplate`] across every page in the notebook.
    pub fn apply_custom_template_to_all_pages(
        &mut self,
        template: &CustomPaperTemplate,
    ) -> Result<(), String> {
        let prev = self.active_page_index();
        self.sync_active_to_pages();
        let cover_pinned = self.pages.first().is_some_and(|p| p.is_cover);
        for idx in 0..self.pages.len() {
            if idx == 0 && cover_pinned {
                self.pages[0].width = template.width.clamp(64, 8192);
                self.pages[0].height = template.height.clamp(64, 8192);
                if self.current_page == 0 {
                    self.load_active_from_pages();
                }
                continue;
            }
            self.apply_custom_template_to_page(idx, template)?;
        }
        self.current_page = prev.min(self.pages.len().saturating_sub(1));
        self.load_active_from_pages();
        Ok(())
    }

    /// Updates the sheet width and height of `page_index` (clamped to `64..=8192`).
    ///
    /// Returns `true` when `page_index` exists and its dimensions changed.
    pub fn set_page_dimensions(&mut self, page_index: usize, width: u32, height: u32) -> bool {
        let w = width.clamp(64, 8192);
        let h = height.clamp(64, 8192);
        self.sync_active_to_pages();
        let Some(page) = self.pages.get_mut(page_index) else {
            return false;
        };
        if page.width == w && page.height == h {
            return false;
        }
        page.width = w;
        page.height = h;
        self.load_active_from_pages();
        true
    }

    /// Updates sheet dimensions across every page in the notebook.
    ///
    /// Returns `true` when at least one page dimension changed.
    pub fn set_all_pages_dimensions(&mut self, width: u32, height: u32) -> bool {
        let w = width.clamp(64, 8192);
        let h = height.clamp(64, 8192);
        self.sync_active_to_pages();
        let mut changed = false;
        for page in &mut self.pages {
            if page.width != w || page.height != h {
                page.width = w;
                page.height = h;
                changed = true;
            }
        }
        if changed {
            self.load_active_from_pages();
        }
        changed
    }

    /// Applies `orientation` across every page while preserving each sheet's size ratio.
    pub fn set_all_pages_orientation(&mut self, orientation: PageOrientation) -> bool {
        self.sync_active_to_pages();
        let mut changed = false;
        for page in &mut self.pages {
            let (w, h) = orientation.apply(page.width, page.height);
            if page.width != w || page.height != h {
                page.width = w;
                page.height = h;
                changed = true;
            }
        }
        if changed {
            self.load_active_from_pages();
        }
        changed
    }

    /// Inserts a fresh blank page right after the active page and selects it.
    pub fn add_page(
        &mut self,
        template: Option<PaperTemplate>,
        paper_color: Option<PaperColor>,
    ) -> Option<usize> {
        self.add_page_with_size(None, None, template, paper_color)
    }

    /// Inserts a fresh blank page with explicit optional dimensions right after the active page.
    pub fn add_page_with_size(
        &mut self,
        width: Option<u32>,
        height: Option<u32>,
        template: Option<PaperTemplate>,
        paper_color: Option<PaperColor>,
    ) -> Option<usize> {
        self.sync_active_to_pages();
        let fallback_style = if self.is_cover {
            self.pages
                .get(1)
                .or_else(|| self.pages.first())
                .map(|p| (p.paper_template, p.paper_color))
                .unwrap_or((self.paper_template, self.paper_color))
        } else {
            (self.paper_template, self.paper_color)
        };
        let page = NotebookPage::new(
            width.unwrap_or(self.width).clamp(64, 8192),
            height.unwrap_or(self.height).clamp(64, 8192),
            template.unwrap_or(fallback_style.0),
            paper_color.unwrap_or(fallback_style.1),
        );
        let insert_at = self.current_page.saturating_add(1).min(self.pages.len());
        self.pages.insert(insert_at, page);
        self.current_page = insert_at;
        self.load_active_from_pages();
        Some(insert_at)
    }

    /// Duplicates `page_index` right after itself with freshly allocated stroke IDs.
    pub fn duplicate_page_at(&mut self, page_index: usize) -> Option<usize> {
        self.sync_active_to_pages();
        let source = self.pages.get(page_index)?.clone();
        if source.is_cover {
            return None;
        }
        let mut duplicated_strokes = Vec::with_capacity(source.strokes.len());
        for stroke in &source.strokes {
            let mut copy = (**stroke).clone();
            copy.id = self.alloc_stroke_id();
            duplicated_strokes.push(Arc::new(copy));
        }
        let page = NotebookPage {
            width: source.width,
            height: source.height,
            paper_template: source.paper_template,
            paper_color: source.paper_color,
            strokes: duplicated_strokes,
            texts: source.texts,
            shapes: source.shapes,
            images: source.images,
            pdf_backdrop: source.pdf_backdrop,
            bookmarked: source.bookmarked,
            backdrop_rotation: source.backdrop_rotation,
            custom_image_backdrop: source.custom_image_backdrop,
            custom_template_id: source.custom_template_id,
            is_cover: false,
            page_spaces: normalize_page_spaces(&source.page_spaces, source.height),
        };
        let insert_at = page_index.saturating_add(1).min(self.pages.len());
        self.pages.insert(insert_at, page);
        self.current_page = insert_at;
        self.load_active_from_pages();
        Some(insert_at)
    }

    /// Duplicates the active page right after itself with freshly allocated stroke IDs.
    pub fn duplicate_active_page(&mut self) -> Option<usize> {
        let active = self.active_page_index();
        self.duplicate_page_at(active)
    }

    /// Appends a cloned page from `source_doc` into `self`, remapping stroke IDs and backdrops.
    pub fn append_cloned_page(
        &mut self,
        source: &NotebookPage,
        source_doc: &Document,
    ) -> Result<usize, String> {
        self.sync_active_to_pages();
        let mut cloned_strokes = Vec::with_capacity(source.strokes.len());
        for stroke in &source.strokes {
            let mut copy = (**stroke).clone();
            copy.id = self.alloc_stroke_id();
            cloned_strokes.push(Arc::new(copy));
        }
        let pdf_backdrop = match source.pdf_backdrop {
            Some(b) => {
                let pdf = source_doc
                    .pdf_documents
                    .get(b.pdf_index)
                    .ok_or_else(|| "missing source PDF backdrop".to_string())?;
                let target_idx = self
                    .upsert_embedded_pdf(pdf.clone())
                    .ok_or_else(|| "destination notebook PDF limit reached".to_string())?;
                Some(PdfPageBackdrop {
                    pdf_index: target_idx,
                    page_index: b.page_index,
                })
            }
            None => None,
        };
        let custom_image_backdrop = match source.custom_image_backdrop {
            Some(img_idx) => {
                let tpl = source_doc
                    .image_templates
                    .get(img_idx)
                    .ok_or_else(|| "missing source custom image template".to_string())?;
                let target_idx = self
                    .upsert_embedded_image_template(tpl.clone())
                    .ok_or_else(|| {
                        "destination notebook image template limit reached".to_string()
                    })?;
                Some(target_idx)
            }
            None => None,
        };
        let page = NotebookPage {
            width: source.width.clamp(64, 8192),
            height: source.height.clamp(64, 8192),
            paper_template: source.paper_template,
            paper_color: source.paper_color,
            strokes: cloned_strokes,
            texts: source.texts.clone(),
            shapes: source.shapes.clone(),
            images: source.images.clone(),
            pdf_backdrop,
            bookmarked: source.bookmarked,
            backdrop_rotation: source.backdrop_rotation % 4,
            custom_image_backdrop,
            custom_template_id: sanitize_template_id_opt(source.custom_template_id.as_deref()),
            is_cover: false,
            page_spaces: normalize_page_spaces(&source.page_spaces, source.height),
        };
        let new_idx = self.pages.len();
        self.pages.push(page);
        Ok(new_idx)
    }

    /// Removes the page at `index` if at least two pages exist, keeping `current_page` valid.
    ///
    /// Removing the Cover page (`index == 0` when [`Self::has_cover_page`] is `true`) switches the
    /// notebook to [`NotebookCover::NoCover`] and clears any custom cover while keeping all
    /// remaining writing or PDF pages intact.
    pub fn remove_page(&mut self, index: usize) -> bool {
        self.sync_active_to_pages();
        if self.pages.len() <= 1 || index >= self.pages.len() {
            return false;
        }
        let removing_cover = self.has_cover_page() && index == 0;
        if self.has_cover_page() && !removing_cover && self.pages.len() <= 2 {
            return false;
        }
        self.pages.remove(index);
        if removing_cover {
            self.cover = NotebookCover::NoCover;
            self.custom_cover = None;
        }
        if index < self.current_page {
            self.current_page = self.current_page.saturating_sub(1);
        } else if self.current_page >= self.pages.len() {
            self.current_page = self.pages.len().saturating_sub(1);
        }
        self.load_active_from_pages();
        self.prune_unused_backdrops();
        true
    }

    /// Non-mutating view of all pages with any live active-page changes applied.
    pub fn resolved_pages(&self) -> Vec<NotebookPage> {
        if self.pages.is_empty() {
            return vec![self.active_page_snapshot()];
        }
        let mut pages = self.pages.clone();
        let active_idx = self.active_page_index();
        if let Some(slot) = pages.get_mut(active_idx) {
            *slot = self.active_page_snapshot();
        }
        pages
    }

    /// Returns the 0-based page indices containing at least one stroke, text box, shape, or image.
    #[must_use]
    pub fn annotated_page_indices(&self) -> Vec<usize> {
        self.resolved_pages()
            .into_iter()
            .enumerate()
            .filter_map(|(idx, page)| page.has_annotations().then_some(idx))
            .collect()
    }

    /// Returns `true` when page `index` contains any annotation extending outside page boundaries.
    #[must_use]
    pub fn page_has_out_of_bounds_annotations(&self, index: usize) -> bool {
        self.with_resolved_page(index, NotebookPage::has_out_of_bounds_annotations)
            .unwrap_or(false)
    }

    /// Invokes `f` on resolved page `index` without cloning the full page list.
    pub fn with_resolved_page<R>(
        &self,
        index: usize,
        f: impl FnOnce(&NotebookPage) -> R,
    ) -> Option<R> {
        if self.pages.is_empty() {
            if index == 0 {
                let snap = self.active_page_snapshot();
                return Some(f(&snap));
            }
            return None;
        }
        if index >= self.pages.len() {
            return None;
        }
        if index == self.active_page_index() {
            let snap = self.active_page_snapshot();
            Some(f(&snap))
        } else {
            self.pages.get(index).map(f)
        }
    }

    /// Returns `(width, height)` for `index` without cloning page vectors.
    pub fn page_dimensions(&self, index: usize) -> Option<(u32, u32)> {
        if self.pages.is_empty() {
            return (index == 0).then(|| (self.width.clamp(64, 8192), self.height.clamp(64, 8192)));
        }
        if index == self.active_page_index() && index < self.pages.len() {
            Some((self.width.clamp(64, 8192), self.height.clamp(64, 8192)))
        } else {
            self.pages
                .get(index)
                .map(|p| (p.width.clamp(64, 8192), p.height.clamp(64, 8192)))
        }
    }

    /// Counts bookmarked pages without cloning the page list.
    pub fn bookmarked_page_count(&self) -> usize {
        if self.pages.is_empty() {
            return usize::from(self.bookmarked);
        }
        let active = self.active_page_index();
        self.pages
            .iter()
            .enumerate()
            .filter(|&(idx, p)| {
                if idx == active {
                    self.bookmarked
                } else {
                    p.bookmarked
                }
            })
            .count()
    }

    /// Returns the 0-based indices of bookmarked pages without cloning pages.
    pub fn bookmarked_page_indices(&self) -> Vec<usize> {
        if self.pages.is_empty() {
            return if self.bookmarked { vec![0] } else { Vec::new() };
        }
        let active = self.active_page_index();
        self.pages
            .iter()
            .enumerate()
            .filter_map(|(idx, p)| {
                let marked = if idx == active {
                    self.bookmarked
                } else {
                    p.bookmarked
                };
                marked.then_some(idx)
            })
            .collect()
    }

    /// Counts committed ink strokes across all pages without cloning the page list.
    pub fn total_stroke_count(&self) -> usize {
        if self.pages.is_empty() {
            return self.strokes.len();
        }
        let active = self.active_page_index();
        self.pages
            .iter()
            .enumerate()
            .map(|(idx, p)| {
                if idx == active {
                    self.strokes.len()
                } else {
                    p.strokes.len()
                }
            })
            .sum()
    }

    /// Builds a standalone single-page `Document` snapshot for rendering or exporting `index`.
    pub fn document_for_page(&self, index: usize) -> Option<Document> {
        let page = self.resolved_pages().into_iter().nth(index)?;
        let mut doc = Document::new(page.width, page.height);
        doc.title = self.title.clone();
        doc.cover = self.cover;
        doc.custom_cover = self.custom_cover.clone();
        doc.folder_path = self.folder_path.clone();
        doc.favorite = self.favorite;
        doc.tags = self.tags.clone();
        doc.created_at_ms = self.created_at_ms;
        doc.updated_at_ms = self.updated_at_ms;
        doc.paper_template = page.paper_template;
        doc.paper_color = page.paper_color;
        doc.strokes = page.strokes;
        doc.texts = page.texts;
        doc.shapes = page.shapes;
        doc.images = page.images;
        doc.bookmarked = page.bookmarked;
        doc.backdrop_rotation = page.backdrop_rotation % 4;
        doc.custom_template_id = page.custom_template_id;
        doc.is_cover = page.is_cover;
        if let Some(backdrop) = page.pdf_backdrop
            && let Some(pdf) = self.pdf_documents.get(backdrop.pdf_index)
        {
            doc.pdf_documents.push(pdf.clone());
            doc.pdf_backdrop = Some(PdfPageBackdrop {
                pdf_index: 0,
                page_index: backdrop.page_index,
            });
        }
        if let Some(img_idx) = page.custom_image_backdrop
            && let Some(tpl) = self.image_templates.get(img_idx)
        {
            doc.image_templates.push(tpl.clone());
            doc.custom_image_backdrop = Some(0);
        }
        doc.next_stroke_id = self.next_stroke_id;
        doc.sync_active_to_pages();
        Some(doc)
    }
}

fn rotate_sample_90_cw(sample: StrokeSample, old_height: f64) -> StrokeSample {
    let mut rotated = sample;
    rotated.x = old_height - sample.y;
    rotated.y = sample.x;
    rotated.tilt_x = -sample.tilt_y;
    rotated.tilt_y = sample.tilt_x;
    rotated.rotation = (sample.rotation + 90.0).rem_euclid(360.0);
    if rotated.rotation >= 360.0 {
        rotated.rotation = 0.0;
    }
    rotated
}

fn normalize_signed_angle_deg(angle: f64) -> f64 {
    if !angle.is_finite() {
        return 0.0;
    }
    let wrapped = (angle + 180.0).rem_euclid(360.0) - 180.0;
    if wrapped <= -180.0 { 180.0 } else { wrapped }
}

fn rotate_page_90_cw(page: &mut NotebookPage) {
    let old_w = page.width.clamp(64, 8192);
    let old_h = page.height.clamp(64, 8192);
    let old_h_f64 = f64::from(old_h);
    page.width = old_h;
    page.height = old_w;
    page.backdrop_rotation = (page.backdrop_rotation + 1) % 4;

    for stroke in &mut page.strokes {
        let raw_points: Vec<StrokeSample> = stroke
            .raw_points
            .iter()
            .copied()
            .map(|s| rotate_sample_90_cw(s, old_h_f64))
            .collect();
        let smoothed_points: Vec<StrokeSample> = stroke
            .smoothed_points
            .iter()
            .copied()
            .map(|s| rotate_sample_90_cw(s, old_h_f64))
            .collect();
        *stroke = Arc::new(
            InkStroke::new(stroke.id, stroke.pen.clone(), raw_points, smoothed_points)
                .with_z_order(stroke.z_order)
                .with_group_id(stroke.group_id),
        );
    }

    for text in &mut page.texts {
        let mut updated = (**text).clone();
        if updated.max_width.is_none() {
            updated.max_width = Some(updated.effective_max_width(old_w));
        }
        let nx = old_h_f64 - updated.y;
        let ny = updated.x;
        updated.x = nx;
        updated.y = ny;
        updated.angle_degrees = normalize_signed_angle_deg(updated.angle_degrees + 90.0);
        *text = Arc::new(updated.sanitized());
    }

    for shape in &mut page.shapes {
        let mut updated = (**shape).clone();
        let cx = (updated.x1 + updated.x2) * 0.5;
        let cy = (updated.y1 + updated.y2) * 0.5;
        let ncx = old_h_f64 - cy;
        let ncy = cx;
        let dx1 = updated.x1 - cx;
        let dy1 = updated.y1 - cy;
        let dx2 = updated.x2 - cx;
        let dy2 = updated.y2 - cy;
        updated.x1 = ncx + dx1;
        updated.y1 = ncy + dy1;
        updated.x2 = ncx + dx2;
        updated.y2 = ncy + dy2;
        for pt in &mut updated.points {
            pt.x += ncx - cx;
            pt.y += ncy - cy;
        }
        updated.angle_degrees = normalize_signed_angle_deg(updated.angle_degrees + 90.0);
        *shape = Arc::new(updated.sanitized());
    }

    for img in &mut page.images {
        let mut updated = (**img).clone();
        let cx = updated.x + updated.width * 0.5;
        let cy = updated.y + updated.height * 0.5;
        let ncx = old_h_f64 - cy;
        let ncy = cx;
        updated.x = ncx - updated.width * 0.5;
        updated.y = ncy - updated.height * 0.5;
        updated.angle_degrees = normalize_signed_angle_deg(updated.angle_degrees + 90.0);
        *img = Arc::new(updated.sanitized());
    }
}

/// Maximum number of swatches permitted in a user ink or highlighter palette.
pub const MAX_PALETTE_COLORS: usize = 12;

/// Maximum number of saved color palette presets (including the 3 built-ins).
pub const MAX_PALETTE_PRESETS: usize = 32;

/// Maximum length for a color palette group name.
pub const MAX_PALETTE_NAME_LEN: usize = 32;

/// Built-in immutable palette preset IDs.
pub const BUILTIN_PALETTE_CLASSIC_ID: &str = "builtin_classic";
pub const BUILTIN_PALETTE_PASTEL_ID: &str = "builtin_pastel";
pub const BUILTIN_PALETTE_EARTH_ID: &str = "builtin_earth";

/// Maximum number of saved user custom pen presets.
pub const MAX_CUSTOM_PRESETS: usize = 64;

/// Maximum length for a custom preset name.
pub const MAX_PRESET_NAME_LEN: usize = 48;

/// Maximum length for a custom preset description.
pub const MAX_PRESET_DESC_LEN: usize = 160;

/// Maximum length for a custom preset ID.
pub const MAX_PRESET_ID_LEN: usize = 64;

/// Selects which quick color palette is being targeted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PaletteTarget {
    #[default]
    Ink,
    Highlighter,
}

impl PaletteTarget {
    pub const fn for_pen(kind: PenKind) -> Self {
        match kind {
            PenKind::Highlighter => Self::Highlighter,
            PenKind::FountainPen | PenKind::BallPen | PenKind::BrushPen | PenKind::Pencil => {
                Self::Ink
            }
        }
    }
}

fn sanitize_trimmed_text(raw: &str, max_len: usize, fallback: &str) -> String {
    let cleaned: String = raw
        .trim()
        .chars()
        .filter(|ch| !ch.is_control())
        .take(max_len)
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        fallback.to_string()
    } else {
        trimmed.to_string()
    }
}

/// Sanitizes a user custom preset name.
pub fn sanitize_preset_name(raw: &str) -> String {
    sanitize_trimmed_text(raw, MAX_PRESET_NAME_LEN, "Custom Preset")
}

/// Sanitizes a color palette group name.
pub fn sanitize_palette_name(raw: &str) -> String {
    sanitize_trimmed_text(raw, MAX_PALETTE_NAME_LEN, "Custom Palette")
}

fn sanitize_swatch_list(raw: &[Color], fallback: fn() -> Vec<Color>) -> Vec<Color> {
    let mut out: Vec<Color> = raw
        .iter()
        .take(MAX_PALETTE_COLORS)
        .map(|c| c.sanitized())
        .collect();
    if out.is_empty() {
        out = fallback();
    }
    out
}

fn builtin_palette_slot(id: &str) -> Option<usize> {
    match id {
        BUILTIN_PALETTE_CLASSIC_ID => Some(0),
        BUILTIN_PALETTE_PASTEL_ID => Some(1),
        BUILTIN_PALETTE_EARTH_ID => Some(2),
        _ => None,
    }
}

/// Named color palette group pairing ink and highlighter quick swatches.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ColorPalettePreset {
    pub id: String,
    pub name: String,
    pub built_in: bool,
    pub ink_colors: Vec<Color>,
    pub highlighter_colors: Vec<Color>,
}

impl Default for ColorPalettePreset {
    fn default() -> Self {
        Self::builtin_classic()
    }
}

fn is_legacy_unmodified_builtin_ink(id: &str, colors: &[Color]) -> bool {
    const LEGACY_CLASSIC_2024: [[u8; 3]; 8] = [
        [0x1A, 0x1A, 0x1E],
        [0x1B, 0x3B, 0x6F],
        [0x1E, 0x63, 0xE9],
        [0xD9, 0x2B, 0x2B],
        [0x1D, 0x7A, 0x46],
        [0x6B, 0x2F, 0x8A],
        [0xD9, 0x6B, 0x1E],
        [0x0E, 0x7C, 0x7B],
    ];
    const LEGACY_CLASSIC_V2: [[u8; 3]; 8] = [
        [0x11, 0x18, 0x27],
        [0x00, 0x52, 0xFF],
        [0x00, 0x96, 0xFF],
        [0xF5, 0x17, 0x20],
        [0x00, 0xB8, 0x4C],
        [0x7C, 0x1E, 0xF5],
        [0xFF, 0x6D, 0x00],
        [0x00, 0xB4, 0xB8],
    ];
    const LEGACY_PASTEL_2024: [[u8; 3]; 8] = [
        [0x6E, 0x5A, 0x7A],
        [0xDE, 0x7C, 0x9C],
        [0xE8, 0x96, 0x7A],
        [0xD4, 0xA8, 0x57],
        [0x68, 0xB3, 0x90],
        [0x6F, 0xA3, 0xD8],
        [0x98, 0x86, 0xD2],
        [0x5E, 0xAE, 0xB2],
    ];
    const LEGACY_PASTEL_V2: [[u8; 3]; 8] = [
        [0x9B, 0x72, 0xF2],
        [0x5B, 0x7C, 0xFA],
        [0x38, 0xB6, 0xFF],
        [0xFF, 0x6B, 0x8B],
        [0x2E, 0xD1, 0x99],
        [0xC7, 0x6B, 0xFF],
        [0xFF, 0x9E, 0x44],
        [0x22, 0xC7, 0xD6],
    ];
    const LEGACY_EARTH_2024: [[u8; 3]; 8] = [
        [0x3B, 0x28, 0x20],
        [0xB8, 0x53, 0x3E],
        [0xC6, 0x8B, 0x2C],
        [0x5E, 0x71, 0x3A],
        [0x2F, 0x5D, 0x5E],
        [0x42, 0x56, 0x73],
        [0x7D, 0x44, 0x57],
        [0x8C, 0x72, 0x62],
    ];
    const LEGACY_EARTH_V2: [[u8; 3]; 8] = [
        [0x23, 0x1E, 0x1A],
        [0x2B, 0x65, 0x9E],
        [0xE0, 0x53, 0x28],
        [0x2D, 0x8C, 0x4E],
        [0xD9, 0x86, 0x16],
        [0xA6, 0x3D, 0x33],
        [0x16, 0x82, 0x72],
        [0x7D, 0x4A, 0x8C],
    ];
    let candidates: &[&[[u8; 3]; 8]] = match id {
        BUILTIN_PALETTE_CLASSIC_ID => &[&LEGACY_CLASSIC_2024, &LEGACY_CLASSIC_V2],
        BUILTIN_PALETTE_PASTEL_ID => &[&LEGACY_PASTEL_2024, &LEGACY_PASTEL_V2],
        BUILTIN_PALETTE_EARTH_ID => &[&LEGACY_EARTH_2024, &LEGACY_EARTH_V2],
        _ => return false,
    };
    candidates.iter().any(|legacy| {
        colors.len() == legacy.len()
            && colors.iter().zip(legacy.iter()).all(|(c, rgb)| {
                let [r, g, b, _] = c.to_rgba8();
                [r, g, b] == *rgb
            })
    })
}

impl ColorPalettePreset {
    pub fn builtin_classic() -> Self {
        Self {
            id: BUILTIN_PALETTE_CLASSIC_ID.to_string(),
            name: "Classic".to_string(),
            built_in: true,
            ink_colors: INK_PALETTE.iter().map(|s| s.color).collect(),
            highlighter_colors: HIGHLIGHTER_PALETTE.iter().map(|s| s.color).collect(),
        }
    }

    pub fn builtin_pastel() -> Self {
        Self {
            id: BUILTIN_PALETTE_PASTEL_ID.to_string(),
            name: "Pastel".to_string(),
            built_in: true,
            ink_colors: PASTEL_INK_PALETTE.iter().map(|s| s.color).collect(),
            highlighter_colors: PASTEL_HIGHLIGHTER_PALETTE.iter().map(|s| s.color).collect(),
        }
    }

    pub fn builtin_earth() -> Self {
        Self {
            id: BUILTIN_PALETTE_EARTH_ID.to_string(),
            name: "Earth Tones".to_string(),
            built_in: true,
            ink_colors: EARTH_INK_PALETTE.iter().map(|s| s.color).collect(),
            highlighter_colors: EARTH_HIGHLIGHTER_PALETTE.iter().map(|s| s.color).collect(),
        }
    }

    pub fn built_ins() -> Vec<Self> {
        vec![
            Self::builtin_classic(),
            Self::builtin_pastel(),
            Self::builtin_earth(),
        ]
    }

    pub fn builtin_by_id(id: &str) -> Option<Self> {
        match id {
            BUILTIN_PALETTE_CLASSIC_ID => Some(Self::builtin_classic()),
            BUILTIN_PALETTE_PASTEL_ID => Some(Self::builtin_pastel()),
            BUILTIN_PALETTE_EARTH_ID => Some(Self::builtin_earth()),
            _ => None,
        }
    }

    pub fn colors(&self, target: PaletteTarget) -> &[Color] {
        match target {
            PaletteTarget::Ink => &self.ink_colors,
            PaletteTarget::Highlighter => &self.highlighter_colors,
        }
    }

    pub fn colors_mut(&mut self, target: PaletteTarget) -> &mut Vec<Color> {
        match target {
            PaletteTarget::Ink => &mut self.ink_colors,
            PaletteTarget::Highlighter => &mut self.highlighter_colors,
        }
    }

    pub fn sanitized(&self) -> Self {
        let id = sanitize_preset_id(&self.id);
        if let Some(base) = Self::builtin_by_id(&id) {
            return base;
        }
        let name = sanitize_palette_name(&self.name);
        let mut ink_colors: Vec<Color> = self
            .ink_colors
            .iter()
            .take(MAX_PALETTE_COLORS)
            .map(|c| c.sanitized())
            .collect();
        if ink_colors.is_empty() {
            ink_colors = UserStudioConfig::default_ink_palette();
        }
        let mut highlighter_colors: Vec<Color> = self
            .highlighter_colors
            .iter()
            .take(MAX_PALETTE_COLORS)
            .map(|c| c.sanitized())
            .collect();
        if highlighter_colors.is_empty() {
            highlighter_colors = UserStudioConfig::default_highlighter_palette();
        }
        Self {
            id,
            name,
            built_in: false,
            ink_colors,
            highlighter_colors,
        }
    }
}

/// Sanitizes a user custom preset description.
pub fn sanitize_preset_description(raw: &str) -> String {
    raw.trim()
        .chars()
        .filter(|ch| !ch.is_control())
        .take(MAX_PRESET_DESC_LEN)
        .collect::<String>()
        .trim()
        .to_string()
}

/// Sanitizes a custom preset ID to safe ASCII slug characters.
pub fn sanitize_preset_id(raw: &str) -> String {
    raw.trim()
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric() || *ch == '_' || *ch == '-')
        .take(MAX_PRESET_ID_LEN)
        .collect()
}

/// User-authored pen preset pairing nib geometry, pressure dynamics, smoothing, and optional color.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CustomPenPreset {
    pub id: String,
    pub name: String,
    pub description: String,
    pub settings: PenSettings,
    pub include_color: bool,
}

impl Default for CustomPenPreset {
    fn default() -> Self {
        Self {
            id: "custom_1".to_string(),
            name: "Custom Preset".to_string(),
            description: String::new(),
            settings: PenSettings::fountain_pen(),
            include_color: false,
        }
    }
}

impl CustomPenPreset {
    /// Returns a sanitized copy with bounded strings and valid pen settings.
    pub fn sanitized(&self) -> Self {
        Self {
            id: sanitize_preset_id(&self.id),
            name: sanitize_preset_name(&self.name),
            description: sanitize_preset_description(&self.description),
            settings: self.settings.sanitized(),
            include_color: self.include_color,
        }
    }

    /// Short concise summary badge for Settings cards.
    pub fn badge(&self) -> String {
        format!(
            "{} · {:.1} pt · {}",
            self.settings.kind.short_label(),
            self.settings.size,
            self.settings.smoothing.stabilization_summary()
        )
    }

    /// Plain-English description shown beneath the preset title.
    pub fn summary_description(&self) -> String {
        if !self.description.trim().is_empty() {
            return self.description.clone();
        }
        let color_note = if self.include_color {
            format!("Saved color {}", self.settings.color.to_hex())
        } else {
            "Keeps active ink color".to_string()
        };
        let pressure_note = if self.settings.pressure_enabled {
            "pressure-sensitive"
        } else {
            "uniform width"
        };
        format!(
            "{} ({pressure_note}, {:.0}% opacity) · {color_note}.",
            self.settings.kind.label(),
            self.settings.opacity * 100.0
        )
    }

    /// Builds `PenSettings` ready to apply, preserving `current_color` unless bound or overridden.
    pub fn to_applied_settings(
        &self,
        current_color: Color,
        preserve_color: Option<bool>,
    ) -> PenSettings {
        let mut s = self.settings.sanitized();
        let keep_current = preserve_color.unwrap_or(!self.include_color);
        if keep_current {
            s.color = current_color.sanitized();
        }
        s
    }

    /// Returns `true` when `pen` matches this preset's configured parameters.
    pub fn matches_pen(&self, pen: &PenSettings) -> bool {
        let clean = pen.sanitized();
        let ref_pen = self.settings.sanitized();
        let color_ok = !self.include_color
            || ((clean.color.r - ref_pen.color.r).abs() <= 0.015
                && (clean.color.g - ref_pen.color.g).abs() <= 0.015
                && (clean.color.b - ref_pen.color.b).abs() <= 0.015
                && (clean.color.a - ref_pen.color.a).abs() <= 0.02);
        color_ok
            && clean.kind == ref_pen.kind
            && (clean.size - ref_pen.size).abs() <= 0.15
            && (clean.opacity - ref_pen.opacity).abs() <= 0.02
            && (clean.hardness - ref_pen.hardness).abs() <= 0.02
            && (clean.nib_flatness - ref_pen.nib_flatness).abs() <= 0.02
            && (clean.nib_angle_deg - ref_pen.nib_angle_deg).abs() <= 1.0
            && (clean.start_taper_px - ref_pen.start_taper_px).abs() <= 0.5
            && (clean.end_taper_px - ref_pen.end_taper_px).abs() <= 0.5
            && clean.pressure_enabled == ref_pen.pressure_enabled
            && clean.velocity_pressure_simulation == ref_pen.velocity_pressure_simulation
            && (clean.pressure_size_min - ref_pen.pressure_size_min).abs() <= 0.02
            && (clean.pressure_opacity_min - ref_pen.pressure_opacity_min).abs() <= 0.02
            && (clean.tilt_sensitivity - ref_pen.tilt_sensitivity).abs() <= 0.02
            && clean.pressure_curve == ref_pen.pressure_curve
            && clean.smoothing == ref_pen.smoothing
    }

    /// Returns `true` when `(settings, include_color)` produces the exact same preset configuration.
    pub fn has_equivalent_config(&self, settings: &PenSettings, include_color: bool) -> bool {
        if self.include_color != include_color {
            return false;
        }
        let a = self.settings.sanitized();
        let b = settings.sanitized();
        let color_ok = !self.include_color
            || (approx_eq_f32(a.color.r, b.color.r, 0.002)
                && approx_eq_f32(a.color.g, b.color.g, 0.002)
                && approx_eq_f32(a.color.b, b.color.b, 0.002)
                && approx_eq_f32(a.color.a, b.color.a, 0.005));
        color_ok
            && a.kind == b.kind
            && approx_eq_f32(a.size, b.size, 0.01)
            && approx_eq_f32(a.opacity, b.opacity, 0.002)
            && approx_eq_f32(a.hardness, b.hardness, 0.002)
            && approx_eq_f32(a.nib_flatness, b.nib_flatness, 0.002)
            && approx_eq_f32(a.nib_angle_deg, b.nib_angle_deg, 0.05)
            && approx_eq_f32(a.start_taper_px, b.start_taper_px, 0.05)
            && approx_eq_f32(a.end_taper_px, b.end_taper_px, 0.05)
            && a.pressure_enabled == b.pressure_enabled
            && a.velocity_pressure_simulation == b.velocity_pressure_simulation
            && approx_eq_f32(a.pressure_size_min, b.pressure_size_min, 0.002)
            && approx_eq_f32(a.pressure_opacity_min, b.pressure_opacity_min, 0.002)
            && approx_eq_f32(a.tilt_sensitivity, b.tilt_sensitivity, 0.002)
            && a.smoothing.approx_eq(&b.smoothing)
            && a.pressure_curve.approx_eq(&b.pressure_curve)
    }
}

/// Application workspace UI color theme.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum UiTheme {
    #[default]
    Light,
    Dark,
}

impl UiTheme {
    pub const ALL: &[Self] = &[Self::Light, Self::Dark];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Light => "Light",
            Self::Dark => "Dark",
        }
    }

    pub const fn description(self) -> &'static str {
        match self {
            Self::Light => "Bright daylight workspace with subtle cool-gray framing.",
            Self::Dark => {
                "Low-glare charcoal studio workspace ideal for dim rooms and long sessions."
            }
        }
    }

    pub const fn toggled(self) -> Self {
        match self {
            Self::Light => Self::Dark,
            Self::Dark => Self::Light,
        }
    }
}

/// Screen edge where the editor toolbar and open notebook tab strip are docked.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ToolbarPosition {
    #[default]
    Top,
    Bottom,
    Left,
    Right,
}

impl ToolbarPosition {
    pub const ALL: &[Self] = &[Self::Top, Self::Bottom, Self::Left, Self::Right];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Top => "Top",
            Self::Bottom => "Bottom",
            Self::Left => "Left",
            Self::Right => "Right",
        }
    }

    pub const fn is_horizontal(self) -> bool {
        matches!(self, Self::Top | Self::Bottom)
    }

    pub const fn is_vertical(self) -> bool {
        matches!(self, Self::Left | Self::Right)
    }
}

/// Visual style of the canvas cursor when using writing pen tools.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PenPointerStyle {
    /// Dynamic nib-size ring with fine-nib locator ticks and center accent dot (default).
    #[default]
    NibRing,
    /// Clean open ring matching the active pen width without center dot or locator ticks.
    HollowRing,
    /// Compact fixed-size high-contrast dot at the tip for minimal distraction.
    Dot,
    /// Precision open-center crosshair for diagrams, math, and aligned handwriting.
    Crosshair,
    /// No custom canvas pointer; falls back to the native mouse cursor and standard stylus hover.
    None,
}

impl PenPointerStyle {
    pub const ALL: &'static [Self] = &[
        Self::NibRing,
        Self::HollowRing,
        Self::Dot,
        Self::Crosshair,
        Self::None,
    ];

    pub const CUSTOM_STYLES: &'static [Self] =
        &[Self::NibRing, Self::HollowRing, Self::Dot, Self::Crosshair];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::NibRing => "Nib Ring",
            Self::HollowRing => "Hollow Ring",
            Self::Dot => "Dot",
            Self::Crosshair => "Crosshair",
            Self::None => "None",
        }
    }

    #[must_use]
    pub const fn description(self) -> &'static str {
        match self {
            Self::NibRing => {
                "Shows a true-to-size ring matching your pen width and ink color, with fine-tip locator ticks and a center dot."
            }
            Self::HollowRing => {
                "Shows a clean open ring matching your pen width with no center dot or ticks, keeping the tip unobstructed."
            }
            Self::Dot => {
                "Shows a compact, fixed-size precision dot that stays clean and consistent at every pen thickness."
            }
            Self::Crosshair => {
                "Shows an open-center precision crosshair for aligning handwriting, math, grids, and diagrams."
            }
            Self::None => {
                "Hides the custom canvas pointer and falls back to the native mouse cursor or standard system stylus hover."
            }
        }
    }

    #[must_use]
    pub const fn uses_custom_canvas_pointer(self) -> bool {
        !matches!(self, Self::None)
    }
}

/// Customizable tool or accessory entry in the main editor toolbar.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum ToolbarTool {
    Select,
    FountainPen,
    BallPen,
    BrushPen,
    Pencil,
    Highlighter,
    Eraser,
    LaserPointer,
    Text,
    Shapes,
    Ruler,
    Image,
    Stickers,
    StickyNote,
    InsertSpace,
    ShapeLine,
    ShapeRectangle,
    ShapeEllipse,
    ShapeTriangle,
    ShapeArrow,
    ShapePolygon,
}

impl ToolbarTool {
    /// All toolbar entries in canonical display order.
    pub const ALL: &'static [Self] = &[
        Self::Select,
        Self::FountainPen,
        Self::BallPen,
        Self::BrushPen,
        Self::Pencil,
        Self::Highlighter,
        Self::Eraser,
        Self::LaserPointer,
        Self::Text,
        Self::Shapes,
        Self::StickyNote,
        Self::InsertSpace,
        Self::Ruler,
        Self::Image,
        Self::Stickers,
        Self::ShapeLine,
        Self::ShapeRectangle,
        Self::ShapeEllipse,
        Self::ShapeTriangle,
        Self::ShapeArrow,
        Self::ShapePolygon,
    ];

    /// Primary tools rendered in the main segmented tool strip.
    pub const PRIMARY_TOOLS: &'static [Self] = &[
        Self::Select,
        Self::FountainPen,
        Self::BallPen,
        Self::BrushPen,
        Self::Pencil,
        Self::Highlighter,
        Self::Eraser,
        Self::LaserPointer,
        Self::Text,
        Self::Shapes,
    ];

    /// Pen types where at least one must remain visible on the toolbar.
    pub const PENS: &'static [Self] = &[
        Self::FountainPen,
        Self::BallPen,
        Self::BrushPen,
        Self::Pencil,
        Self::Highlighter,
    ];

    /// Secondary accessory and insert buttons rendered after the primary tool strip.
    pub const ACCESSORIES: &'static [Self] = &[
        Self::StickyNote,
        Self::InsertSpace,
        Self::Ruler,
        Self::Image,
        Self::Stickers,
    ];

    /// Optional individual geometric shape buttons shown in the Customize Toolbar Shapes tab.
    pub const QUICK_SHAPES: &'static [Self] = &[
        Self::ShapeLine,
        Self::ShapeRectangle,
        Self::ShapeEllipse,
        Self::ShapeTriangle,
        Self::ShapeArrow,
        Self::ShapePolygon,
    ];

    #[must_use]
    pub const fn is_locked(self) -> bool {
        matches!(self, Self::Select)
    }

    /// Returns `true` for individual geometric shape quick-insert buttons.
    #[must_use]
    pub const fn is_quick_shape(self) -> bool {
        matches!(
            self,
            Self::ShapeLine
                | Self::ShapeRectangle
                | Self::ShapeEllipse
                | Self::ShapeTriangle
                | Self::ShapeArrow
                | Self::ShapePolygon
        )
    }

    /// Returns the matching [`ShapeKind`] when `self` is an individual quick-shape button.
    #[must_use]
    pub const fn shape_kind(self) -> Option<ShapeKind> {
        match self {
            Self::ShapeLine => Some(ShapeKind::Line),
            Self::ShapeRectangle => Some(ShapeKind::Rectangle),
            Self::ShapeEllipse => Some(ShapeKind::Ellipse),
            Self::ShapeTriangle => Some(ShapeKind::Triangle),
            Self::ShapeArrow => Some(ShapeKind::Arrow),
            Self::ShapePolygon => Some(ShapeKind::Polygon),
            _ => None,
        }
    }

    /// Returns the individual toolbar button corresponding to `kind`.
    #[must_use]
    pub const fn from_shape_kind(kind: ShapeKind) -> Self {
        match kind {
            ShapeKind::Line => Self::ShapeLine,
            ShapeKind::Rectangle => Self::ShapeRectangle,
            ShapeKind::Ellipse => Self::ShapeEllipse,
            ShapeKind::Triangle => Self::ShapeTriangle,
            ShapeKind::Arrow => Self::ShapeArrow,
            ShapeKind::Polygon => Self::ShapePolygon,
        }
    }

    /// Returns `true` for optional tools that stay disabled (off both the toolbar and overflow
    /// menu) until explicitly enabled by the user in Customize Toolbar.
    #[must_use]
    pub const fn is_default_hidden(self) -> bool {
        self.is_quick_shape()
    }

    #[must_use]
    pub const fn is_pen(self) -> bool {
        matches!(
            self,
            Self::FountainPen | Self::BallPen | Self::BrushPen | Self::Pencil | Self::Highlighter
        )
    }

    #[must_use]
    pub const fn is_accessory(self) -> bool {
        matches!(
            self,
            Self::StickyNote | Self::InsertSpace | Self::Ruler | Self::Image | Self::Stickers
        )
    }

    #[must_use]
    pub const fn is_primary(self) -> bool {
        !self.is_accessory() && !self.is_quick_shape()
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Select => "Select",
            Self::FountainPen => "Fountain Pen",
            Self::BallPen => "Ball Pen",
            Self::BrushPen => "Brush Pen",
            Self::Pencil => "Pencil",
            Self::Highlighter => "Highlighter",
            Self::Eraser => "Eraser",
            Self::LaserPointer => "Laser Pointer",
            Self::Text => "Text Box",
            Self::Shapes => "Shapes",
            Self::Ruler => "Ruler",
            Self::Image => "Image",
            Self::Stickers => "Stickers & Elements",
            Self::StickyNote => "Sticky Note",
            Self::InsertSpace => "Insert Space",
            Self::ShapeLine => "Line",
            Self::ShapeRectangle => "Rectangle",
            Self::ShapeEllipse => "Ellipse",
            Self::ShapeTriangle => "Triangle",
            Self::ShapeArrow => "Arrow",
            Self::ShapePolygon => "Polygon",
        }
    }

    #[must_use]
    pub const fn description(self) -> &'static str {
        match self {
            Self::Select => "Select, move, resize, or rotate page items with box or lasso.",
            Self::FountainPen => "Expressive ink with smooth pressure-sensitive line taper.",
            Self::BallPen => "Crisp, consistent ink for everyday notes and diagrams.",
            Self::BrushPen => "Bold variable-width strokes for titles, sketches, and shading.",
            Self::Pencil => "Textured graphite strokes with natural tilt and shading feel.",
            Self::Highlighter => "Translucent marker strokes that keep text legible underneath.",
            Self::Eraser => "Remove whole strokes, slice paths, or clear highlighter marks.",
            Self::LaserPointer => "Temporary fading trail or spotlight for presenting pages.",
            Self::Text => "Add rich text boxes, lists, links, math, and chemistry formulas.",
            Self::Shapes => "Draw lines, boxes, ellipses, arrows, and polygons cleanly.",
            Self::Ruler => "On-page straightedge for crisp angled lines and measurements.",
            Self::Image => "Insert photos, scans, or SVG graphics from your device.",
            Self::Stickers => "Stamp saved notes, diagrams, and reusable stickers.",
            Self::StickyNote => "Drop colorful note cards for typed notes or handwritten ink.",
            Self::InsertSpace => {
                "Split any page or PDF horizontally to insert colored writing space."
            }
            Self::ShapeLine => "Click to drop a straight line or drag to draw at any angle.",
            Self::ShapeRectangle => {
                "Click to drop a square or drag to draw a rectangle of any size."
            }
            Self::ShapeEllipse => "Click to drop a circle or drag to draw an ellipse of any size.",
            Self::ShapeTriangle => "Click to drop a triangle or drag to draw at any size.",
            Self::ShapeArrow => "Click to drop a directional arrow or drag to draw at any angle.",
            Self::ShapePolygon => "Click to drop a pentagon or drag to draw a polygon of any size.",
        }
    }

    #[must_use]
    fn from_serialized_name(name: &str) -> Option<Self> {
        match name {
            "Select" => Some(Self::Select),
            "FountainPen" => Some(Self::FountainPen),
            "BallPen" => Some(Self::BallPen),
            "BrushPen" => Some(Self::BrushPen),
            "Pencil" => Some(Self::Pencil),
            "Highlighter" => Some(Self::Highlighter),
            "Eraser" => Some(Self::Eraser),
            "LaserPointer" => Some(Self::LaserPointer),
            "Text" => Some(Self::Text),
            "Shapes" => Some(Self::Shapes),
            "Ruler" => Some(Self::Ruler),
            "Image" => Some(Self::Image),
            "Stickers" => Some(Self::Stickers),
            "StickyNote" => Some(Self::StickyNote),
            "InsertSpace" => Some(Self::InsertSpace),
            "ShapeLine" => Some(Self::ShapeLine),
            "ShapeRectangle" => Some(Self::ShapeRectangle),
            "ShapeEllipse" => Some(Self::ShapeEllipse),
            "ShapeTriangle" => Some(Self::ShapeTriangle),
            "ShapeArrow" => Some(Self::ShapeArrow),
            "ShapePolygon" => Some(Self::ShapePolygon),
            _ => None,
        }
    }
}

/// Normalizes a toolbar tool order into a complete permutation of [`ToolbarTool::ALL`] with
/// locked `Select` pinned at index 0 and duplicates removed.
fn normalize_toolbar_tool_order(order: &[ToolbarTool]) -> Vec<ToolbarTool> {
    let mut out = Vec::with_capacity(ToolbarTool::ALL.len());
    out.push(ToolbarTool::Select);
    for &tool in order {
        if !tool.is_locked() && !out.contains(&tool) {
            out.push(tool);
        }
    }
    for &tool in ToolbarTool::ALL {
        if !out.contains(&tool) {
            out.push(tool);
        }
    }
    out
}

/// Sanitizes a persisted toolbar tool order. Returns an empty `Vec` when it matches the canonical
/// [`ToolbarTool::ALL`] order so default preferences omit the field cleanly.
#[must_use]
pub fn sanitize_toolbar_tool_order(order: &[ToolbarTool]) -> Vec<ToolbarTool> {
    let full = normalize_toolbar_tool_order(order);
    if full.as_slice() == ToolbarTool::ALL {
        Vec::new()
    } else {
        full
    }
}

/// Repositions `moving_tool` inside `section` (a slice of tools displayed together in order) so
/// it lands before index `insert_idx` in `section`, preserving `Select` at index 0 and keeping
/// tools outside `section` in their existing slots within the full toolbar order.
#[must_use]
pub fn reorder_toolbar_tool_in_section(
    current_order: &[ToolbarTool],
    section: &[ToolbarTool],
    moving_tool: ToolbarTool,
    insert_idx: usize,
) -> Vec<ToolbarTool> {
    let mut full = normalize_toolbar_tool_order(current_order);
    if moving_tool.is_locked() || section.len() < 2 {
        return sanitize_toolbar_tool_order(&full);
    }
    let Some(from_idx) = section.iter().position(|&t| t == moving_tool) else {
        return sanitize_toolbar_tool_order(&full);
    };
    let mut reordered = section.to_vec();
    let item = reordered.remove(from_idx);
    let min_idx = usize::from(section.first().is_some_and(|t| t.is_locked()));
    let adjusted = if insert_idx > from_idx {
        insert_idx.saturating_sub(1)
    } else {
        insert_idx
    };
    let target = adjusted.clamp(min_idx, reordered.len());
    reordered.insert(target, item);

    let slot_indices: Vec<usize> = full
        .iter()
        .enumerate()
        .filter_map(|(idx, tool)| section.contains(tool).then_some(idx))
        .collect();
    if slot_indices.len() == reordered.len() {
        for (slot_idx, tool) in slot_indices.into_iter().zip(reordered) {
            full[slot_idx] = tool;
        }
    }
    sanitize_toolbar_tool_order(&full)
}

fn deserialize_toolbar_tool_order<'de, D>(deserializer: D) -> Result<Vec<ToolbarTool>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    struct ToolOrderVisitor;

    impl<'de> serde::de::Visitor<'de> for ToolOrderVisitor {
        type Value = Vec<ToolbarTool>;

        fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter.write_str("a sequence of toolbar tool identifiers")
        }

        fn visit_seq<A>(self, mut seq: A) -> Result<Self::Value, A::Error>
        where
            A: serde::de::SeqAccess<'de>,
        {
            const MAX_SCAN_ENTRIES: usize = 256;
            let mut parsed = Vec::with_capacity(ToolbarTool::ALL.len());
            let mut scanned = 0usize;
            while let Some(name) = seq.next_element::<String>()? {
                if scanned < MAX_SCAN_ENTRIES
                    && let Some(tool) = ToolbarTool::from_serialized_name(&name)
                    && !parsed.contains(&tool)
                {
                    parsed.push(tool);
                }
                scanned = scanned.saturating_add(1);
                if scanned >= MAX_SCAN_ENTRIES {
                    while seq.next_element::<serde::de::IgnoredAny>()?.is_some() {}
                    break;
                }
            }
            Ok(sanitize_toolbar_tool_order(&parsed))
        }
    }

    deserializer.deserialize_seq(ToolOrderVisitor)
}

/// Normalizes a hidden toolbar tool list so `Select` and default-hidden optional tools are
/// excluded, entries are deduplicated in canonical [`ToolbarTool::ALL`] order, and at least one
/// pen type always stays visible.
#[must_use]
pub fn sanitize_hidden_toolbar_tools(hidden: &[ToolbarTool]) -> Vec<ToolbarTool> {
    let mut out = Vec::new();
    for &tool in ToolbarTool::ALL {
        if !tool.is_locked() && !tool.is_default_hidden() && hidden.contains(&tool) {
            out.push(tool);
        }
    }
    if ToolbarTool::PENS.iter().all(|pen| out.contains(pen)) {
        out.retain(|&tool| tool != ToolbarTool::FountainPen);
    }
    out
}

/// Normalizes explicitly enabled default-hidden optional toolbar tools, keeping only entries
/// where [`ToolbarTool::is_default_hidden`] is `true`, deduplicated in canonical
/// [`ToolbarTool::ALL`] order.
#[must_use]
pub fn sanitize_enabled_optional_toolbar_tools(enabled: &[ToolbarTool]) -> Vec<ToolbarTool> {
    let mut out = Vec::new();
    for &tool in ToolbarTool::ALL {
        if tool.is_default_hidden() && enabled.contains(&tool) {
            out.push(tool);
        }
    }
    out
}

fn deserialize_enabled_optional_toolbar_tools<'de, D>(
    deserializer: D,
) -> Result<Vec<ToolbarTool>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    struct EnabledOptionalToolsVisitor;

    impl<'de> serde::de::Visitor<'de> for EnabledOptionalToolsVisitor {
        type Value = Vec<ToolbarTool>;

        fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter.write_str("a sequence of optional toolbar tool identifiers")
        }

        fn visit_seq<A>(self, mut seq: A) -> Result<Self::Value, A::Error>
        where
            A: serde::de::SeqAccess<'de>,
        {
            const MAX_SCAN_ENTRIES: usize = 256;
            let mut parsed = Vec::with_capacity(ToolbarTool::ALL.len());
            let mut scanned = 0usize;
            while let Some(name) = seq.next_element::<String>()? {
                if scanned < MAX_SCAN_ENTRIES
                    && let Some(tool) = ToolbarTool::from_serialized_name(&name)
                    && tool.is_default_hidden()
                    && !parsed.contains(&tool)
                {
                    parsed.push(tool);
                }
                scanned = scanned.saturating_add(1);
                if scanned >= MAX_SCAN_ENTRIES {
                    while seq.next_element::<serde::de::IgnoredAny>()?.is_some() {}
                    break;
                }
            }
            Ok(sanitize_enabled_optional_toolbar_tools(&parsed))
        }
    }

    deserializer.deserialize_seq(EnabledOptionalToolsVisitor)
}

fn deserialize_hidden_toolbar_tools<'de, D>(deserializer: D) -> Result<Vec<ToolbarTool>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    struct HiddenToolsVisitor;

    impl<'de> serde::de::Visitor<'de> for HiddenToolsVisitor {
        type Value = Vec<ToolbarTool>;

        fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter.write_str("a sequence of toolbar tool identifiers")
        }

        fn visit_seq<A>(self, mut seq: A) -> Result<Self::Value, A::Error>
        where
            A: serde::de::SeqAccess<'de>,
        {
            const MAX_SCAN_ENTRIES: usize = 256;
            let mut parsed = Vec::with_capacity(ToolbarTool::ALL.len());
            let mut scanned = 0usize;
            while let Some(name) = seq.next_element::<String>()? {
                if scanned < MAX_SCAN_ENTRIES
                    && let Some(tool) = ToolbarTool::from_serialized_name(&name)
                    && !parsed.contains(&tool)
                {
                    parsed.push(tool);
                }
                scanned = scanned.saturating_add(1);
                if scanned >= MAX_SCAN_ENTRIES {
                    while seq.next_element::<serde::de::IgnoredAny>()?.is_some() {}
                    break;
                }
            }
            Ok(sanitize_hidden_toolbar_tools(&parsed))
        }
    }

    deserializer.deserialize_seq(HiddenToolsVisitor)
}

fn default_infinite_hue_degrees() -> f32 {
    InfiniteThemeConfig::DEFAULT_HUE_DEGREES
}

fn default_infinite_saturation_percent() -> f32 {
    InfiniteThemeConfig::DEFAULT_SATURATION_PERCENT
}

fn default_infinite_tint_intensity() -> f32 {
    InfiniteThemeConfig::DEFAULT_TINT_INTENSITY
}

fn default_infinite_auto_contrast() -> bool {
    true
}

/// Studio UI appearance modifier layered atop [`UiTheme::Light`] or [`UiTheme::Dark`]
/// (never affecting document paper, ink, or exports). Supports exact custom UI color
/// theming (`custom_color` + `tint_intensity`), custom `toolbar_color` for the toolbar
/// and tab strip (with automatic lighter/darker contrast between them), custom
/// `background_color` for UI frame surfaces (panels, sidebars, cards, and modals),
/// manual `icon_color`, manual `button_color` for primary action buttons, custom
/// `canvas_color` for the workspace backdrop outside the page, `auto_contrast` toggle,
/// and legacy hue/saturation adjustments.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct InfiniteThemeConfig {
    pub enabled: bool,
    /// Legacy hue rotation angle in degrees (`0.0..=360.0`, default `0.0`).
    #[serde(default = "default_infinite_hue_degrees")]
    pub hue_degrees: f32,
    /// Legacy color saturation percentage (`0.0..=250.0`, default `100.0`).
    #[serde(default = "default_infinite_saturation_percent")]
    pub saturation_percent: f32,
    /// Optional exact target color chosen by the user for studio UI theming.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_color: Option<Color>,
    /// Surface tint intensity percentage (`0.0..=100.0`, default `100.0`) when using `custom_color`.
    #[serde(default = "default_infinite_tint_intensity")]
    pub tint_intensity: f32,
    /// When true (default), Infinite adjusts foregrounds, icons, and accents automatically for contrast.
    #[serde(default = "default_infinite_auto_contrast")]
    pub auto_contrast: bool,
    /// Optional custom toolbar color (also derives the companion tab strip with automatic contrast).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub toolbar_color: Option<Color>,
    /// Optional custom UI background / frame surface color (panels, sidebars, cards, and modals).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background_color: Option<Color>,
    /// Optional manual icon & chrome foreground color chosen by the user in Infinite mode.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon_color: Option<Color>,
    /// Optional manual fill color for primary action buttons (e.g. New, Add Page, Save, Sync, Switch).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub button_color: Option<Color>,
    /// Optional custom canvas workspace background color (area outside the paper sheet).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub canvas_color: Option<Color>,
}

impl Default for InfiniteThemeConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            hue_degrees: Self::DEFAULT_HUE_DEGREES,
            saturation_percent: Self::DEFAULT_SATURATION_PERCENT,
            custom_color: None,
            tint_intensity: Self::DEFAULT_TINT_INTENSITY,
            auto_contrast: true,
            toolbar_color: None,
            background_color: None,
            icon_color: None,
            button_color: None,
            canvas_color: None,
        }
    }
}

impl InfiniteThemeConfig {
    pub const MIN_HUE_DEGREES: f32 = 0.0;
    pub const MAX_HUE_DEGREES: f32 = 360.0;
    pub const DEFAULT_HUE_DEGREES: f32 = 0.0;
    pub const MIN_SATURATION_PERCENT: f32 = 0.0;
    pub const MAX_SATURATION_PERCENT: f32 = 250.0;
    pub const DEFAULT_SATURATION_PERCENT: f32 = 100.0;
    pub const MIN_TINT_INTENSITY: f32 = 0.0;
    pub const MAX_TINT_INTENSITY: f32 = 100.0;
    pub const DEFAULT_TINT_INTENSITY: f32 = 100.0;

    /// Clamps and rounds `hue` to deterministic whole degrees (`0.0..=360.0`).
    #[must_use]
    pub fn sanitize_hue_degrees(hue: f32) -> f32 {
        if hue.is_finite() {
            hue.round()
                .clamp(Self::MIN_HUE_DEGREES, Self::MAX_HUE_DEGREES)
        } else {
            Self::DEFAULT_HUE_DEGREES
        }
    }

    /// Clamps and rounds `saturation` to deterministic whole percentages (`0.0..=250.0`).
    #[must_use]
    pub fn sanitize_saturation_percent(saturation: f32) -> f32 {
        if saturation.is_finite() {
            saturation
                .round()
                .clamp(Self::MIN_SATURATION_PERCENT, Self::MAX_SATURATION_PERCENT)
        } else {
            Self::DEFAULT_SATURATION_PERCENT
        }
    }

    /// Clamps and rounds `intensity` to deterministic whole percentages (`0.0..=100.0`).
    #[must_use]
    pub fn sanitize_tint_intensity(intensity: f32) -> f32 {
        if intensity.is_finite() {
            intensity
                .round()
                .clamp(Self::MIN_TINT_INTENSITY, Self::MAX_TINT_INTENSITY)
        } else {
            Self::DEFAULT_TINT_INTENSITY
        }
    }

    /// Sanitizes a user-picked exact theme color to opaque finite sRGB channels.
    #[must_use]
    pub fn sanitize_custom_color(color: Color) -> Color {
        color.sanitized().with_alpha(1.0)
    }

    /// Returns a sanitized copy with finite, bounded hue, saturation, custom colors, and intensity values.
    #[must_use]
    pub fn sanitized(self) -> Self {
        Self {
            enabled: self.enabled,
            hue_degrees: Self::sanitize_hue_degrees(self.hue_degrees),
            saturation_percent: Self::sanitize_saturation_percent(self.saturation_percent),
            custom_color: self.custom_color.map(Self::sanitize_custom_color),
            tint_intensity: Self::sanitize_tint_intensity(self.tint_intensity),
            auto_contrast: self.auto_contrast,
            toolbar_color: self.toolbar_color.map(Self::sanitize_custom_color),
            background_color: self.background_color.map(Self::sanitize_custom_color),
            icon_color: self.icon_color.map(Self::sanitize_custom_color),
            button_color: self.button_color.map(Self::sanitize_custom_color),
            canvas_color: self.canvas_color.map(Self::sanitize_custom_color),
        }
    }

    /// True when the modifier leaves base Light/Dark UI colors visually unchanged.
    #[must_use]
    pub fn is_identity(self) -> bool {
        if !self.enabled {
            return true;
        }
        let clean = self.sanitized();
        if clean.custom_color.is_some()
            || clean.toolbar_color.is_some()
            || clean.background_color.is_some()
            || clean.icon_color.is_some()
            || clean.button_color.is_some()
            || clean.canvas_color.is_some()
            || !clean.auto_contrast
        {
            return false;
        }
        let hue_is_zero = (clean.hue_degrees - Self::DEFAULT_HUE_DEGREES).abs() < 0.5
            || (clean.hue_degrees - Self::MAX_HUE_DEGREES).abs() < 0.5;
        let sat_is_default =
            (clean.saturation_percent - Self::DEFAULT_SATURATION_PERCENT).abs() < 0.5;
        hue_is_zero && sat_is_default
    }

    /// True when custom color, toolbar color, background color, icon color, button color, canvas backdrop color, auto-contrast toggle, intensity, or hue/saturation differs from baseline defaults.
    #[must_use]
    pub fn is_customized(self) -> bool {
        let clean = self.sanitized();
        clean.custom_color.is_some()
            || clean.toolbar_color.is_some()
            || clean.background_color.is_some()
            || clean.icon_color.is_some()
            || clean.button_color.is_some()
            || clean.canvas_color.is_some()
            || !clean.auto_contrast
            || (clean.hue_degrees - Self::DEFAULT_HUE_DEGREES).abs() >= 0.5
            || (clean.saturation_percent - Self::DEFAULT_SATURATION_PERCENT).abs() >= 0.5
            || (clean.tint_intensity - Self::DEFAULT_TINT_INTENSITY).abs() >= 0.5
    }
}

/// Maximum number of saved user Infinite theme color presets.
pub const MAX_INFINITE_THEME_PRESETS: usize = 32;

/// Maximum length for an Infinite theme color preset name.
pub const MAX_INFINITE_PRESET_NAME_LEN: usize = 32;

/// Sanitizes a user Infinite theme preset name.
#[must_use]
pub fn sanitize_infinite_preset_name(raw: &str) -> String {
    sanitize_trimmed_text(raw, MAX_INFINITE_PRESET_NAME_LEN, "Custom Color")
}

/// Named user-saved Infinite theme preset storing UI color, base mode, surface tint, toolbar/tab color, UI background color, icon color, primary button color, canvas backdrop color, and contrast mode.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct InfiniteThemePreset {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub base_theme: UiTheme,
    pub color: Color,
    #[serde(default = "default_infinite_tint_intensity")]
    pub tint_intensity: f32,
    #[serde(default = "default_infinite_auto_contrast")]
    pub auto_contrast: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub toolbar_color: Option<Color>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background_color: Option<Color>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon_color: Option<Color>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub button_color: Option<Color>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub canvas_color: Option<Color>,
}

impl Default for InfiniteThemePreset {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: "Custom Color".to_string(),
            base_theme: UiTheme::Dark,
            color: Color::from_rgba8(0x7C, 0x3A, 0xED, 0xFF),
            tint_intensity: InfiniteThemeConfig::DEFAULT_TINT_INTENSITY,
            auto_contrast: true,
            toolbar_color: None,
            background_color: None,
            icon_color: None,
            button_color: None,
            canvas_color: None,
        }
    }
}

impl InfiniteThemePreset {
    /// Returns a sanitized copy with clean ID, bounded name, finite opaque colors, and clamped tint intensity.
    #[must_use]
    pub fn sanitized(&self) -> Self {
        Self {
            id: sanitize_preset_id(&self.id),
            name: sanitize_infinite_preset_name(&self.name),
            base_theme: self.base_theme,
            color: InfiniteThemeConfig::sanitize_custom_color(self.color),
            tint_intensity: InfiniteThemeConfig::sanitize_tint_intensity(self.tint_intensity),
            auto_contrast: self.auto_contrast,
            toolbar_color: self
                .toolbar_color
                .map(InfiniteThemeConfig::sanitize_custom_color),
            background_color: self
                .background_color
                .map(InfiniteThemeConfig::sanitize_custom_color),
            icon_color: self
                .icon_color
                .map(InfiniteThemeConfig::sanitize_custom_color),
            button_color: self
                .button_color
                .map(InfiniteThemeConfig::sanitize_custom_color),
            canvas_color: self
                .canvas_color
                .map(InfiniteThemeConfig::sanitize_custom_color),
        }
    }

    /// Converts this preset into the active [`InfiniteThemeConfig`] applied when selected.
    #[must_use]
    pub fn to_infinite_config(&self) -> InfiniteThemeConfig {
        let clean = self.sanitized();
        InfiniteThemeConfig {
            enabled: true,
            hue_degrees: InfiniteThemeConfig::DEFAULT_HUE_DEGREES,
            saturation_percent: InfiniteThemeConfig::DEFAULT_SATURATION_PERCENT,
            custom_color: Some(clean.color),
            tint_intensity: clean.tint_intensity,
            auto_contrast: clean.auto_contrast,
            toolbar_color: clean.toolbar_color,
            background_color: clean.background_color,
            icon_color: clean.icon_color,
            button_color: clean.button_color,
            canvas_color: clean.canvas_color,
        }
    }

    /// True when the active theme and Infinite configuration match this preset.
    #[must_use]
    pub fn matches_active(&self, theme: UiTheme, infinite: InfiniteThemeConfig) -> bool {
        let clean_inf = infinite.sanitized();
        if !clean_inf.enabled || self.base_theme != theme {
            return false;
        }
        let clean = self.sanitized();
        let same_rgb = |a: Color, b: Color| {
            (a.r - b.r).abs() < 0.02 && (a.g - b.g).abs() < 0.02 && (a.b - b.b).abs() < 0.02
        };
        let color_matches = clean_inf
            .custom_color
            .is_some_and(|c| same_rgb(c, clean.color));
        let tint_matches = (clean_inf.tint_intensity - clean.tint_intensity).abs() < 0.5;
        let toolbar_matches = match (clean_inf.toolbar_color, clean.toolbar_color) {
            (None, None) => true,
            (Some(a), Some(b)) => same_rgb(a, b),
            _ => false,
        };
        let background_matches = match (clean_inf.background_color, clean.background_color) {
            (None, None) => true,
            (Some(a), Some(b)) => same_rgb(a, b),
            _ => false,
        };
        let icon_matches = match (clean_inf.icon_color, clean.icon_color) {
            (None, None) => true,
            (Some(a), Some(b)) => same_rgb(a, b),
            _ => false,
        };
        let button_matches = match (clean_inf.button_color, clean.button_color) {
            (None, None) => true,
            (Some(a), Some(b)) => same_rgb(a, b),
            _ => false,
        };
        let canvas_matches = match (clean_inf.canvas_color, clean.canvas_color) {
            (None, None) => true,
            (Some(a), Some(b)) => same_rgb(a, b),
            _ => false,
        };
        color_matches
            && tint_matches
            && clean_inf.auto_contrast == clean.auto_contrast
            && toolbar_matches
            && background_matches
            && icon_matches
            && button_matches
            && canvas_matches
    }
}

/// Built-in starter preset ID (`Asuka`, formerly `Light Pink`).
pub const BUILTIN_INFINITE_LIGHT_PINK_ID: &str = "starter_light_pink";

/// Built-in starter preset ID (`Magenta Pop`).
pub const BUILTIN_INFINITE_MAGENTA_POP_ID: &str = "starter_magenta_pop";

/// Monotonic revision for starter Infinite theme preset migrations so legacy seeded
/// presets are removed once from mutable user presets without losing user-created presets.
pub const INFINITE_PRESETS_MIGRATION_REV: u32 = 3;

/// Deserialization default when reading legacy configs that predate `infinite_starter_presets_rev`.
#[must_use]
pub const fn default_legacy_infinite_presets_rev() -> u32 {
    0
}

const REMOVED_STARTER_INFINITE_PRESET_IDS: &[&str] = &[
    "starter_ocean_dusk",
    "starter_rose_paper",
    "starter_forest_study",
    "starter_midnight_violet",
    "starter_cyber_cyan",
    "starter_cobalt_sky",
    "starter_sunset_coral",
    "starter_aurora_magenta",
    "starter_github_dark",
    "starter_catppuccin_mocha",
];

/// Canonical default Light theme expressed with the exact same [`InfiniteThemePreset`]
/// variables used by built-in Starter Presets and user-created custom presets.
#[must_use]
pub fn builtin_light_theme_preset() -> InfiniteThemePreset {
    InfiniteThemePreset {
        id: "builtin_light".to_string(),
        name: "Light".to_string(),
        base_theme: UiTheme::Light,
        color: Color::from_rgba8(0x29, 0x74, 0x97, 0xFF),
        tint_intensity: InfiniteThemeConfig::DEFAULT_TINT_INTENSITY,
        auto_contrast: true,
        toolbar_color: Some(Color::from_rgba8(0xF0, 0xF2, 0xF5, 0xFF)),
        background_color: Some(Color::from_rgba8(0xFA, 0xFB, 0xFC, 0xFF)),
        icon_color: Some(Color::from_rgba8(0x82, 0xCA, 0xF1, 0xFF)),
        button_color: Some(Color::from_rgba8(0x00, 0x7D, 0xC0, 0xFF)),
        canvas_color: Some(Color::from_rgba8(0xCC, 0xCC, 0xCC, 0xFF)),
    }
}

/// Canonical default Dark theme expressed with the exact same [`InfiniteThemePreset`]
/// variables used by built-in Starter Presets and user-created custom presets.
#[must_use]
pub fn builtin_dark_theme_preset() -> InfiniteThemePreset {
    InfiniteThemePreset {
        id: "builtin_dark".to_string(),
        name: "Dark".to_string(),
        base_theme: UiTheme::Dark,
        color: Color::from_rgba8(0x82, 0xCA, 0xF2, 0xFF),
        tint_intensity: InfiniteThemeConfig::DEFAULT_TINT_INTENSITY,
        auto_contrast: true,
        toolbar_color: Some(Color::from_rgba8(0x27, 0x2B, 0x32, 0xFF)),
        background_color: Some(Color::from_rgba8(0x20, 0x23, 0x29, 0xFF)),
        icon_color: None,
        button_color: Some(Color::from_rgba8(0x82, 0xCA, 0xF2, 0xFF)),
        canvas_color: Some(Color::from_rgba8(0x19, 0x1B, 0x20, 0xFF)),
    }
}

fn neutral_toolbar_rgb(base_theme: UiTheme) -> [u8; 3] {
    match base_theme {
        UiTheme::Light => [0xF0, 0xF2, 0xF5],
        UiTheme::Dark => [0x27, 0x2B, 0x32],
    }
}

fn neutral_background_rgb(base_theme: UiTheme) -> [u8; 3] {
    match base_theme {
        UiTheme::Light => [0xFA, 0xFB, 0xFC],
        UiTheme::Dark => [0x20, 0x23, 0x29],
    }
}

fn starter_preset(
    id: &str,
    name: &str,
    base_theme: UiTheme,
    [ur, ug, ub]: [u8; 3],
    [ir, ig, ib]: [u8; 3],
    [cr, cg, cb]: [u8; 3],
) -> InfiniteThemePreset {
    let [tr, tg, tb] = neutral_toolbar_rgb(base_theme);
    let [bgr, bgg, bgb] = neutral_background_rgb(base_theme);
    InfiniteThemePreset {
        id: id.to_string(),
        name: name.to_string(),
        base_theme,
        color: Color::from_rgba8(ur, ug, ub, 0xFF),
        tint_intensity: InfiniteThemeConfig::DEFAULT_TINT_INTENSITY,
        auto_contrast: true,
        toolbar_color: Some(Color::from_rgba8(tr, tg, tb, 0xFF)),
        background_color: Some(Color::from_rgba8(bgr, bgg, bgb, 0xFF)),
        icon_color: Some(Color::from_rgba8(ir, ig, ib, 0xFF)),
        button_color: None,
        canvas_color: Some(Color::from_rgba8(cr, cg, cb, 0xFF)),
    }
}

struct ColorfulStarterSpec {
    id: &'static str,
    name: &'static str,
    base_theme: UiTheme,
    ui_rgb: [u8; 3],
    toolbar_rgb: Option<[u8; 3]>,
    icon_rgb: Option<[u8; 3]>,
    button_rgb: [u8; 3],
    canvas_rgb: [u8; 3],
}

fn colorful_starter_preset(spec: ColorfulStarterSpec) -> InfiniteThemePreset {
    let [ur, ug, ub] = spec.ui_rgb;
    let [br, bg, bb] = spec.button_rgb;
    let [cr, cg, cb] = spec.canvas_rgb;
    InfiniteThemePreset {
        id: spec.id.to_string(),
        name: spec.name.to_string(),
        base_theme: spec.base_theme,
        color: Color::from_rgba8(ur, ug, ub, 0xFF),
        tint_intensity: InfiniteThemeConfig::DEFAULT_TINT_INTENSITY,
        auto_contrast: true,
        toolbar_color: spec
            .toolbar_rgb
            .map(|[r, g, b]| Color::from_rgba8(r, g, b, 0xFF)),
        background_color: None,
        icon_color: spec
            .icon_rgb
            .map(|[r, g, b]| Color::from_rgba8(r, g, b, 0xFF)),
        button_color: Some(Color::from_rgba8(br, bg, bb, 0xFF)),
        canvas_color: Some(Color::from_rgba8(cr, cg, cb, 0xFF)),
    }
}

/// Curated immutable Starter Presets provided by the studio across Dark and Light modes.
#[must_use]
pub fn starter_infinite_theme_presets() -> Vec<InfiniteThemePreset> {
    vec![
        onboarding_infinite_theme_preset(),
        starter_preset(
            "starter_orange_dark",
            "Orange Dark",
            UiTheme::Dark,
            [0xD0, 0x00, 0x00],
            [0xFF, 0xFF, 0xFF],
            [0x59, 0x59, 0x59],
        ),
        starter_preset(
            "starter_discord_dark",
            "Discord Dark",
            UiTheme::Dark,
            [0x58, 0x65, 0xF2],
            [0xFF, 0xFF, 0xFF],
            [0x2B, 0x2D, 0x31],
        ),
        starter_preset(
            "starter_spotify_dark",
            "Spotify Dark",
            UiTheme::Dark,
            [0x1D, 0xB9, 0x54],
            [0xFF, 0xFF, 0xFF],
            [0x12, 0x12, 0x12],
        ),
        starter_preset(
            "starter_nord",
            "Nord",
            UiTheme::Dark,
            [0x88, 0xC0, 0xD0],
            [0xEC, 0xEF, 0xF4],
            [0x2E, 0x34, 0x40],
        ),
        starter_preset(
            "starter_dracula",
            "Dracula",
            UiTheme::Dark,
            [0xBD, 0x93, 0xF9],
            [0xFF, 0x79, 0xC6],
            [0x28, 0x2A, 0x36],
        ),
        starter_preset(
            "starter_solarized_light",
            "Solarized Light",
            UiTheme::Light,
            [0x27, 0x77, 0xAF],
            [0x2A, 0xA1, 0x98],
            [0xFD, 0xF6, 0xE3],
        ),
        starter_preset(
            "starter_notion_light",
            "Notion Light",
            UiTheme::Light,
            [0xFF, 0xFF, 0xFF],
            [0x37, 0x35, 0x2F],
            [0xF7, 0xF6, 0xF3],
        ),
        // Soft Pastel Light themes (muted dusty headers tuned for pure white icons + airy pastel desks).
        colorful_starter_preset(ColorfulStarterSpec {
            id: "starter_sakura_mist",
            name: "Sakura Mist",
            base_theme: UiTheme::Light,
            ui_rgb: [0xB7, 0x50, 0x6F],
            toolbar_rgb: None,
            icon_rgb: None,
            button_rgb: [0xC2, 0x38, 0x62],
            canvas_rgb: [0xFA, 0xDC, 0xE6],
        }),
        colorful_starter_preset(ColorfulStarterSpec {
            id: "starter_honey_latte",
            name: "Honey Latte",
            base_theme: UiTheme::Light,
            ui_rgb: [0x8E, 0x6C, 0x3A],
            toolbar_rgb: None,
            icon_rgb: None,
            button_rgb: [0x8C, 0x65, 0x2C],
            canvas_rgb: [0xF6, 0xE9, 0xCB],
        }),
        colorful_starter_preset(ColorfulStarterSpec {
            id: "starter_sage_mint",
            name: "Sage Mint",
            base_theme: UiTheme::Light,
            ui_rgb: [0x44, 0x7D, 0x62],
            toolbar_rgb: None,
            icon_rgb: None,
            button_rgb: [0x32, 0x79, 0x58],
            canvas_rgb: [0xD9, 0xEC, 0xE2],
        }),
        colorful_starter_preset(ColorfulStarterSpec {
            id: "starter_lilac_cloud",
            name: "Lilac Cloud",
            base_theme: UiTheme::Light,
            ui_rgb: [0x87, 0x61, 0xB1],
            toolbar_rgb: None,
            icon_rgb: None,
            button_rgb: [0x87, 0x52, 0xC2],
            canvas_rgb: [0xE9, 0xDF, 0xFB],
        }),
        // Vivid Pop Light themes (high-saturation headers with pure white icons + vibrant canvas backdrops).
        colorful_starter_preset(ColorfulStarterSpec {
            id: "starter_amber_citrus",
            name: "Amber Citrus",
            base_theme: UiTheme::Light,
            ui_rgb: [0xBF, 0x52, 0x06],
            toolbar_rgb: None,
            icon_rgb: None,
            button_rgb: [0xC7, 0x46, 0x05],
            canvas_rgb: [0xF5, 0x9E, 0x0B],
        }),
        colorful_starter_preset(ColorfulStarterSpec {
            id: "starter_emerald_pop",
            name: "Emerald Pop",
            base_theme: UiTheme::Light,
            ui_rgb: [0x0B, 0x84, 0x4B],
            toolbar_rgb: None,
            icon_rgb: None,
            button_rgb: [0x08, 0x69, 0x3B],
            canvas_rgb: [0x12, 0xA8, 0x63],
        }),
        colorful_starter_preset(ColorfulStarterSpec {
            id: "starter_solar_cobalt",
            name: "Solar Cobalt",
            base_theme: UiTheme::Light,
            ui_rgb: [0x18, 0x67, 0xF2],
            toolbar_rgb: None,
            icon_rgb: None,
            button_rgb: [0xF5, 0x9E, 0x0B],
            canvas_rgb: [0x38, 0xBD, 0xF8],
        }),
        colorful_starter_preset(ColorfulStarterSpec {
            id: BUILTIN_INFINITE_MAGENTA_POP_ID,
            name: "Magenta Pop",
            base_theme: UiTheme::Light,
            ui_rgb: [0xD6, 0x10, 0x8D],
            toolbar_rgb: None,
            icon_rgb: None,
            button_rgb: [0xAE, 0x0B, 0x72],
            canvas_rgb: [0xEC, 0x2F, 0xA4],
        }),
        // Standout vibrant Dark themes (distinct hues with deep tinted toolbars and glowing canvas backdrops).
        colorful_starter_preset(ColorfulStarterSpec {
            id: "starter_synthwave",
            name: "Synthwave",
            base_theme: UiTheme::Dark,
            ui_rgb: [0xD9, 0x46, 0xEF],
            toolbar_rgb: Some([0x39, 0x22, 0x41]),
            icon_rgb: Some([0x67, 0xE8, 0xF9]),
            button_rgb: [0xEC, 0x48, 0x99],
            canvas_rgb: [0x3B, 0x13, 0x66],
        }),
        colorful_starter_preset(ColorfulStarterSpec {
            id: "starter_sunset_ember",
            name: "Sunset Ember",
            base_theme: UiTheme::Dark,
            ui_rgb: [0xF9, 0x73, 0x16],
            toolbar_rgb: Some([0x40, 0x27, 0x19]),
            icon_rgb: Some([0xFF, 0xED, 0xD5]),
            button_rgb: [0xEA, 0x58, 0x0C],
            canvas_rgb: [0x59, 0x22, 0x0F],
        }),
        colorful_starter_preset(ColorfulStarterSpec {
            id: "starter_lagoon_teal",
            name: "Lagoon Teal",
            base_theme: UiTheme::Dark,
            ui_rgb: [0x14, 0xB8, 0xA6],
            toolbar_rgb: Some([0x19, 0x32, 0x30]),
            icon_rgb: Some([0xCC, 0xFB, 0xF1]),
            button_rgb: [0x0D, 0x94, 0x88],
            canvas_rgb: [0x0E, 0x4C, 0x4A],
        }),
        colorful_starter_preset(ColorfulStarterSpec {
            id: "starter_cyber_lime",
            name: "Cyber Lime",
            base_theme: UiTheme::Dark,
            ui_rgb: [0x84, 0xCC, 0x16],
            toolbar_rgb: Some([0x2B, 0x34, 0x1C]),
            icon_rgb: Some([0xEC, 0xFC, 0xCB]),
            button_rgb: [0x65, 0xA3, 0x0D],
            canvas_rgb: [0x2D, 0x47, 0x11],
        }),
    ]
}

/// Returns `true` when `id` belongs to a fixed built-in Starter Preset.
#[must_use]
pub fn is_starter_infinite_preset_id(id: &str) -> bool {
    starter_infinite_theme_presets()
        .iter()
        .any(|preset| preset.id == id)
}

/// Finds a fixed built-in Starter Preset by its canonical ID.
#[must_use]
pub fn find_starter_infinite_preset(id: &str) -> Option<InfiniteThemePreset> {
    starter_infinite_theme_presets()
        .into_iter()
        .find(|preset| preset.id == id)
}

/// Returns the built-in Starter Preset (`Asuka`) applied during Infinite theme onboarding.
#[must_use]
pub fn onboarding_infinite_theme_preset() -> InfiniteThemePreset {
    starter_preset(
        BUILTIN_INFINITE_LIGHT_PINK_ID,
        "Asuka",
        UiTheme::Light,
        [0xFF, 0xFF, 0xFF],
        [0xCD, 0x09, 0x09],
        [0xCD, 0x09, 0x09],
    )
}

/// Default mutable user custom preset list for fresh studio configs (empty, since Starter Presets are built-in).
#[must_use]
pub fn default_infinite_theme_presets() -> Vec<InfiniteThemePreset> {
    Vec::new()
}

/// Migrates legacy starter Infinite presets once (`rev < INFINITE_PRESETS_MIGRATION_REV`),
/// removing deprecated seeded starter IDs while preserving all user-created custom presets.
pub fn migrate_infinite_appearance_presets(
    rev: &mut u32,
    presets: &mut Vec<InfiniteThemePreset>,
    _theme: &mut UiTheme,
    infinite_theme: &mut InfiniteThemeConfig,
) {
    let clean_infinite = infinite_theme.sanitized();
    *infinite_theme = clean_infinite;
    if *rev >= INFINITE_PRESETS_MIGRATION_REV {
        *presets = sanitize_infinite_theme_presets(presets);
        return;
    }
    let custom_only: Vec<InfiniteThemePreset> = presets
        .iter()
        .filter(|item| {
            !REMOVED_STARTER_INFINITE_PRESET_IDS.contains(&item.id.as_str())
                && !is_starter_infinite_preset_id(&item.id)
        })
        .cloned()
        .collect();
    *presets = sanitize_infinite_theme_presets(&custom_only);
    *rev = INFINITE_PRESETS_MIGRATION_REV;
}

/// Concrete canvas paper background, ruling line, and margin colors for rendering.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ResolvedPaperColors {
    pub background: Color,
    pub line: Color,
    pub margin: Color,
}

impl PaperColor {
    /// Resolves paper colors for workspace display, optionally adapting polarity and contrast
    /// to match `theme`. Canonical document colors remain untouched for export.
    #[must_use]
    pub fn resolved_colors(self, theme: UiTheme, auto_contrast: bool) -> ResolvedPaperColors {
        if !auto_contrast {
            return ResolvedPaperColors {
                background: self.background_color(),
                line: self.line_color(),
                margin: self.margin_color(),
            };
        }
        match (self, theme) {
            (Self::WarmCream, UiTheme::Dark) => ResolvedPaperColors {
                background: Color::from_rgba8(0x1E, 0x1D, 0x1B, 255),
                line: Color::from_rgba8(0x34, 0x31, 0x2C, 255),
                margin: Color::from_rgba8(0x94, 0x4D, 0x4D, 216),
            },
            (Self::PureWhite, UiTheme::Dark) => ResolvedPaperColors {
                background: Color::from_rgba8(0x17, 0x19, 0x20, 255),
                line: Color::from_rgba8(0x2B, 0x2F, 0x3A, 255),
                margin: Color::from_rgba8(0x8E, 0x4A, 0x4A, 216),
            },
            (Self::Sepia, UiTheme::Dark) => ResolvedPaperColors {
                background: Color::from_rgba8(0x22, 0x1D, 0x16, 255),
                line: Color::from_rgba8(0x39, 0x30, 0x26, 255),
                margin: Color::from_rgba8(0x94, 0x52, 0x49, 216),
            },
            (Self::LightGray, UiTheme::Dark) => ResolvedPaperColors {
                background: Color::from_rgba8(0x1D, 0x1F, 0x24, 255),
                line: Color::from_rgba8(0x31, 0x35, 0x3D, 255),
                margin: Color::from_rgba8(0x8E, 0x4D, 0x4D, 216),
            },
            (Self::YellowPaper, UiTheme::Dark) => ResolvedPaperColors {
                background: Color::from_rgba8(0x23, 0x20, 0x16, 255),
                line: Color::from_rgba8(0x3A, 0x35, 0x25, 255),
                margin: Color::from_rgba8(0x95, 0x51, 0x4C, 216),
            },
            (Self::SageGreen, UiTheme::Dark) => ResolvedPaperColors {
                background: Color::from_rgba8(0x18, 0x20, 0x1B, 255),
                line: Color::from_rgba8(0x2A, 0x37, 0x2F, 255),
                margin: Color::from_rgba8(0x89, 0x4D, 0x4D, 216),
            },
            (Self::MistBlue, UiTheme::Dark) => ResolvedPaperColors {
                background: Color::from_rgba8(0x18, 0x1F, 0x28, 255),
                line: Color::from_rgba8(0x2A, 0x35, 0x44, 255),
                margin: Color::from_rgba8(0x8E, 0x4D, 0x54, 216),
            },
            (Self::SoftRose, UiTheme::Dark) => ResolvedPaperColors {
                background: Color::from_rgba8(0x22, 0x1B, 0x1E, 255),
                line: Color::from_rgba8(0x38, 0x2C, 0x31, 255),
                margin: Color::from_rgba8(0x92, 0x4D, 0x55, 216),
            },
            (Self::DarkSlate, UiTheme::Light) => ResolvedPaperColors {
                background: Color::from_rgba8(0xF4, 0xF6, 0xFA, 255),
                line: Color::from_rgba8(0xD5, 0xDC, 0xE6, 255),
                margin: Color::from_rgba8(0xE0, 0x8B, 0x8B, 216),
            },
            (Self::WarmNight, UiTheme::Light) => ResolvedPaperColors {
                background: Color::from_rgba8(0xF7, 0xF1, 0xE8, 255),
                line: Color::from_rgba8(0xDB, 0xD1, 0xC3, 255),
                margin: Color::from_rgba8(0xD4, 0x89, 0x7D, 216),
            },
            (Self::DeepNavy, UiTheme::Light) => ResolvedPaperColors {
                background: Color::from_rgba8(0xEF, 0xF3, 0xFA, 255),
                line: Color::from_rgba8(0xCF, 0xD8, 0xE6, 255),
                margin: Color::from_rgba8(0xD4, 0x87, 0x90, 216),
            },
            (Self::OledBlack, UiTheme::Light) => ResolvedPaperColors {
                background: Color::from_rgba8(0xF7, 0xF8, 0xFA, 255),
                line: Color::from_rgba8(0xD8, 0xDC, 0xE3, 255),
                margin: Color::from_rgba8(0xE0, 0x8B, 0x8B, 216),
            },
            _ => ResolvedPaperColors {
                background: self.background_color(),
                line: self.line_color(),
                margin: self.margin_color(),
            },
        }
    }

    /// Resolves an ink or highlighter color for workspace display against this paper color.
    #[must_use]
    pub fn resolve_ink_color(
        self,
        theme: UiTheme,
        auto_contrast: bool,
        color: Color,
        is_highlighter: bool,
    ) -> Color {
        if !auto_contrast {
            return color.sanitized();
        }
        let source_bg = self.background_color();
        let target_bg = self.resolved_colors(theme, true).background;
        papercraft_color::adapt_color_for_background(color, source_bg, target_bg, is_highlighter)
    }
}

#[cfg(test)]
mod theme_contrast_tests {
    use super::*;

    #[test]
    fn paper_and_ink_unchanged_when_auto_contrast_disabled() {
        let green = Color::from_rgba8(0x1D, 0x7A, 0x46, 255);
        for &paper in PaperColor::ALL {
            for &theme in UiTheme::ALL {
                let resolved = paper.resolved_colors(theme, false);
                assert_eq!(resolved.background, paper.background_color());
                assert_eq!(resolved.line, paper.line_color());
                assert_eq!(resolved.margin, paper.margin_color());
                assert_eq!(paper.resolve_ink_color(theme, false, green, false), green);
            }
        }
    }

    #[test]
    fn auto_contrast_adapts_paper_and_green_ink_to_active_theme() {
        let warm = PaperColor::WarmCream.resolved_colors(UiTheme::Dark, true);
        assert!(papercraft_color::relative_luminance(warm.background) < 0.05);

        let green = Color::from_rgba8(0x1D, 0x7A, 0x46, 255);
        let adapted = PaperColor::WarmCream.resolve_ink_color(UiTheme::Dark, true, green, false);
        assert!(papercraft_color::contrast_ratio(adapted, warm.background) >= 6.49);
        assert!(adapted.g > adapted.r && adapted.g > adapted.b);

        let light_from_dark = PaperColor::DarkSlate.resolved_colors(UiTheme::Light, true);
        assert!(papercraft_color::relative_luminance(light_from_dark.background) > 0.85);
    }

    #[test]
    fn all_paper_colors_match_polarity_and_adapt_under_auto_contrast() {
        for &paper in PaperColor::ALL {
            let native_lum = papercraft_color::relative_luminance(paper.background_color());
            if paper.is_dark() {
                assert!(
                    native_lum < 0.05,
                    "dark paper {:?} should have low luminance, got {native_lum}",
                    paper
                );
                let light = paper.resolved_colors(UiTheme::Light, true);
                assert!(
                    papercraft_color::relative_luminance(light.background) > 0.80,
                    "dark paper {:?} should adapt to light theme",
                    paper
                );
            } else {
                assert!(
                    native_lum > 0.70,
                    "light paper {:?} should have high luminance, got {native_lum}",
                    paper
                );
                let dark = paper.resolved_colors(UiTheme::Dark, true);
                assert!(
                    papercraft_color::relative_luminance(dark.background) < 0.05,
                    "light paper {:?} should adapt to dark theme",
                    paper
                );
            }
        }
    }

    #[test]
    fn user_studio_config_defaults_auto_contrast_off() {
        let cfg = UserStudioConfig::default();
        assert!(!cfg.auto_contrast_with_theme);
        assert!(cfg.sanitized().auto_contrast_with_theme == cfg.auto_contrast_with_theme);
    }
}

pub const MAX_STYLE_FAVORITES: usize = 8;
pub const MAX_ELEMENT_NAME_LEN: usize = 48;
pub const MAX_ELEMENT_STROKES: usize = 128;
pub const MAX_ELEMENT_SHAPES: usize = 64;
pub const MAX_ELEMENT_TEXTS: usize = 16;
pub const MAX_ELEMENT_IMAGES: usize = 16;

/// Saved toolbar quick-access writing style combining tool, color, and stroke thickness.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StyleFavorite {
    pub id: String,
    pub kind: PenKind,
    pub color: Color,
    pub size: f32,
}

impl Default for StyleFavorite {
    fn default() -> Self {
        Self {
            id: String::new(),
            kind: PenKind::FountainPen,
            color: INK_PALETTE[1].color,
            size: 2.2,
        }
    }
}

impl StyleFavorite {
    pub fn sanitized(&self) -> Self {
        let size = if self.size.is_finite() {
            self.size.clamp(0.5, 120.0)
        } else {
            2.2
        };
        Self {
            id: sanitize_preset_id(&self.id),
            kind: self.kind,
            color: self.color.sanitized(),
            size,
        }
    }
}

/// Reusable sticker, diagram, or stamp normalized with local origin `(0.0, 0.0)`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedElement {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub built_in: bool,
    pub width: f64,
    pub height: f64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub strokes: Vec<InkStroke>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shapes: Vec<GeometricShape>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub texts: Vec<TextItem>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<PageImage>,
    /// Optional user sticker-library folder path (`None` means unfiled).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder_path: Option<String>,
    /// Last local modification timestamp used to reconcile folder changes during sync.
    #[serde(default, skip_serializing_if = "is_zero_i64")]
    pub updated_at_ms: i64,
}

impl Default for SavedElement {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            built_in: false,
            width: 120.0,
            height: 120.0,
            strokes: Vec::new(),
            shapes: Vec::new(),
            texts: Vec::new(),
            images: Vec::new(),
            folder_path: None,
            updated_at_ms: 0,
        }
    }
}

fn png_ihdr_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    const PNG_SIG: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
    if bytes.len() < 24 || &bytes[..8] != PNG_SIG || &bytes[12..16] != b"IHDR" {
        return None;
    }
    let w = u32::from_be_bytes(bytes[16..20].try_into().ok()?);
    let h = u32::from_be_bytes(bytes[20..24].try_into().ok()?);
    if w == 0 || h == 0 {
        return None;
    }
    Some((w, h))
}

fn builtin_image_sticker(id: &str, name: &str, size: f64, png_bytes: &[u8]) -> SavedElement {
    let (pixel_width, pixel_height) = png_ihdr_dimensions(png_bytes).unwrap_or((320, 320));
    SavedElement {
        id: id.to_string(),
        name: name.to_string(),
        built_in: true,
        width: size,
        height: size,
        strokes: Vec::new(),
        shapes: Vec::new(),
        texts: Vec::new(),
        images: vec![PageImage {
            x: 0.0,
            y: 0.0,
            width: size,
            height: size,
            angle_degrees: 0.0,
            pixel_width,
            pixel_height,
            png_bytes: Arc::new(png_bytes.to_vec()),
            svg_bytes: Arc::new(Vec::new()),
            math: None,
            z_order: 0,
            group_id: 0,
        }],
        folder_path: None,
        updated_at_ms: 0,
    }
}

impl SavedElement {
    pub fn sanitized(&self) -> Option<Self> {
        let mut strokes = Vec::with_capacity(self.strokes.len().min(MAX_ELEMENT_STROKES));
        for st in self.strokes.iter().take(MAX_ELEMENT_STROKES) {
            if st.smoothed_points.len() >= 2 {
                strokes.push(st.sanitized());
            }
        }
        let shapes: Vec<GeometricShape> = self
            .shapes
            .iter()
            .take(MAX_ELEMENT_SHAPES)
            .map(GeometricShape::sanitized)
            .collect();
        let texts: Vec<TextItem> = self
            .texts
            .iter()
            .take(MAX_ELEMENT_TEXTS)
            .map(TextItem::sanitized)
            .collect();
        let images: Vec<PageImage> = self
            .images
            .iter()
            .take(MAX_ELEMENT_IMAGES)
            .map(PageImage::sanitized)
            .filter(PageImage::has_payload)
            .collect();
        if strokes.is_empty() && shapes.is_empty() && texts.is_empty() && images.is_empty() {
            return None;
        }
        let name = if self.built_in {
            sanitize_trimmed_text(&self.name, MAX_ELEMENT_NAME_LEN, "Element")
        } else {
            self.name
                .trim()
                .chars()
                .filter(|c| !c.is_control())
                .take(MAX_ELEMENT_NAME_LEN)
                .collect::<String>()
                .trim()
                .to_string()
        };
        Some(Self {
            id: sanitize_preset_id(&self.id),
            name,
            built_in: self.built_in,
            width: if self.width.is_finite() {
                self.width.clamp(8.0, 2000.0)
            } else {
                120.0
            },
            height: if self.height.is_finite() {
                self.height.clamp(8.0, 2000.0)
            } else {
                120.0
            },
            strokes,
            shapes,
            texts,
            images,
            folder_path: self
                .folder_path
                .as_deref()
                .map(sanitize_folder_path)
                .filter(|path| !path.is_empty()),
            updated_at_ms: self.updated_at_ms.max(0),
        })
    }

    /// Built-in starter stickers available out of the box.
    pub fn built_ins() -> Vec<Self> {
        static BUILTIN_STICKERS: std::sync::OnceLock<Vec<SavedElement>> =
            std::sync::OnceLock::new();
        BUILTIN_STICKERS
            .get_or_init(|| {
                let specs: &[(&str, &str, f64, &[u8])] = &[
                    (
                        "builtin_reminder",
                        "Reminder",
                        164.0,
                        include_bytes!("../assets/stickers/reminder_note.png"),
                    ),
                    (
                        "builtin_todo",
                        "To Do",
                        164.0,
                        include_bytes!("../assets/stickers/todo_checklist.png"),
                    ),
                    (
                        "builtin_important",
                        "Important",
                        172.0,
                        include_bytes!("../assets/stickers/important_alert.png"),
                    ),
                    (
                        "builtin_done",
                        "Done!",
                        164.0,
                        include_bytes!("../assets/stickers/done_stamp.png"),
                    ),
                    (
                        "builtin_deadline",
                        "Deadline",
                        168.0,
                        include_bytes!("../assets/stickers/deadline_clock.png"),
                    ),
                    (
                        "builtin_key_note",
                        "Key Note",
                        164.0,
                        include_bytes!("../assets/stickers/key_note.png"),
                    ),
                    (
                        "builtin_question",
                        "Question?",
                        168.0,
                        include_bytes!("../assets/stickers/question_note.png"),
                    ),
                    (
                        "builtin_idea_bulb",
                        "Idea Bulb",
                        156.0,
                        include_bytes!("../assets/stickers/idea_bulb.png"),
                    ),
                    (
                        "builtin_gold_star",
                        "Gold Star",
                        156.0,
                        include_bytes!("../assets/stickers/gold_star.png"),
                    ),
                    (
                        "builtin_streak_fire",
                        "On Fire",
                        156.0,
                        include_bytes!("../assets/stickers/streak_fire.png"),
                    ),
                    (
                        "builtin_rocket_boost",
                        "Rocket",
                        168.0,
                        include_bytes!("../assets/stickers/rocket_boost.png"),
                    ),
                    (
                        "builtin_study_cat",
                        "Study Cat",
                        168.0,
                        include_bytes!("../assets/stickers/study_cat.png"),
                    ),
                    (
                        "builtin_coffee_cup",
                        "Coffee",
                        156.0,
                        include_bytes!("../assets/stickers/coffee_cup.png"),
                    ),
                    (
                        "builtin_desk_plant",
                        "Desk Plant",
                        164.0,
                        include_bytes!("../assets/stickers/desk_plant.png"),
                    ),
                    (
                        "builtin_cosmic_planet",
                        "Planet",
                        168.0,
                        include_bytes!("../assets/stickers/cosmic_planet.png"),
                    ),
                ];
                specs
                    .iter()
                    .map(|&(id, name, size, bytes)| builtin_image_sticker(id, name, size, bytes))
                    .collect()
            })
            .clone()
    }
}

/// Multi-object clipboard payload supporting copy/cut/paste across pages and notebooks.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PageSelectionClipboard {
    pub origin_x: f64,
    pub origin_y: f64,
    pub width: f64,
    pub height: f64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub strokes: Vec<InkStroke>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shapes: Vec<GeometricShape>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub texts: Vec<TextItem>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<PageImage>,
}

impl PageSelectionClipboard {
    pub fn is_empty(&self) -> bool {
        self.strokes.is_empty()
            && self.shapes.is_empty()
            && self.texts.is_empty()
            && self.images.is_empty()
    }
}

fn default_ui_scale() -> f32 {
    UserStudioConfig::DEFAULT_UI_SCALE
}

fn default_auto_check_updates() -> bool {
    true
}

fn default_auto_create_desktop_shortcut() -> bool {
    true
}

fn default_stylus_only_drawing() -> bool {
    false
}

fn default_draw_and_hold_enabled() -> bool {
    true
}

fn default_scribble_to_erase_enabled() -> bool {
    true
}

fn default_pressure_sensitivity_enabled() -> bool {
    true
}

fn default_pen_pointer_scale() -> f32 {
    UserStudioConfig::DEFAULT_PEN_POINTER_SCALE
}

fn default_snap_to_grid() -> bool {
    true
}

fn default_snap_to_alignment_guides() -> bool {
    true
}

fn default_lock_proportions_on_resize() -> bool {
    false
}

fn default_show_sticker_names() -> bool {
    true
}

fn default_draw_and_hold_delay_ms() -> u16 {
    UserStudioConfig::DEFAULT_DRAW_AND_HOLD_DELAY_MS
}

fn default_pen_sizes() -> [f32; 5] {
    UserStudioConfig::DEFAULT_PEN_SIZES
}

fn default_pen_smoothings() -> [SmoothingConfig; 5] {
    UserStudioConfig::default_pen_smoothings()
}

fn default_wildcard_ink() -> Color {
    UserStudioConfig::default_wildcard_ink()
}

fn default_wildcard_highlighter() -> Color {
    UserStudioConfig::default_wildcard_highlighter()
}

fn deserialize_pen_sizes<'de, D>(deserializer: D) -> Result<[f32; 5], D::Error>
where
    D: serde::Deserializer<'de>,
{
    let raw = Vec::<f32>::deserialize(deserializer)?;
    let mut out = UserStudioConfig::DEFAULT_PEN_SIZES;
    for (idx, val) in raw.into_iter().take(5).enumerate() {
        out[idx] = val;
    }
    Ok(out)
}

fn deserialize_pen_smoothings<'de, D>(deserializer: D) -> Result<[SmoothingConfig; 5], D::Error>
where
    D: serde::Deserializer<'de>,
{
    let raw = Vec::<SmoothingConfig>::deserialize(deserializer)?;
    let mut out = UserStudioConfig::default_pen_smoothings();
    for (idx, val) in raw.into_iter().take(5).enumerate() {
        out[idx] = val;
    }
    Ok(out)
}

/// Action bound to a connected stylus shortcut button or inverted eraser end.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum StylusButtonAction {
    None,
    #[default]
    EraserHold,
    ToggleEraser,
    LassoSelectHold,
    ToggleSelect,
    PanCanvasHold,
    HighlighterHold,
    ToggleHighlighter,
    Undo,
    Redo,
}

impl StylusButtonAction {
    pub const ALL: &[Self] = &[
        Self::EraserHold,
        Self::ToggleEraser,
        Self::LassoSelectHold,
        Self::ToggleSelect,
        Self::PanCanvasHold,
        Self::HighlighterHold,
        Self::ToggleHighlighter,
        Self::Undo,
        Self::Redo,
        Self::None,
    ];

    pub const ERASER_END_OPTIONS: &[Self] = &[
        Self::EraserHold,
        Self::LassoSelectHold,
        Self::PanCanvasHold,
        Self::HighlighterHold,
        Self::None,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::None => "Disabled",
            Self::EraserHold => "Eraser (Hold)",
            Self::ToggleEraser => "Toggle Pen / Eraser",
            Self::LassoSelectHold => "Lasso Select (Hold)",
            Self::ToggleSelect => "Toggle Lasso Select",
            Self::PanCanvasHold => "Pan Canvas (Hold)",
            Self::HighlighterHold => "Highlighter (Hold)",
            Self::ToggleHighlighter => "Toggle Pen / Highlighter",
            Self::Undo => "Undo",
            Self::Redo => "Redo",
        }
    }

    pub const fn description(self) -> &'static str {
        match self {
            Self::None => "Disables this input so pressing it triggers no shortcut action.",
            Self::EraserHold => {
                "Temporarily switches to the Eraser while held and returns to your active pen on release."
            }
            Self::ToggleEraser => {
                "Switches between your active pen and the Eraser each time you press the button."
            }
            Self::LassoSelectHold => {
                "Temporarily activates the Freeform Lasso tool while held so you can circle and move strokes."
            }
            Self::ToggleSelect => {
                "Switches between your active pen and the Freeform Lasso selection tool each time you press."
            }
            Self::PanCanvasHold => {
                "Pans and drags the page while held without drawing ink, returning to writing on release."
            }
            Self::HighlighterHold => {
                "Temporarily switches to the Highlighter while held and restores your active pen on release."
            }
            Self::ToggleHighlighter => {
                "Switches between your active pen and the Highlighter each time you press the button."
            }
            Self::Undo => {
                "Reverts the most recent stroke or page edit each time the button is pressed."
            }
            Self::Redo => {
                "Re-applies the last undone stroke or page edit each time the button is pressed."
            }
        }
    }

    pub const fn is_hold_action(self) -> bool {
        matches!(
            self,
            Self::EraserHold | Self::LassoSelectHold | Self::PanCanvasHold | Self::HighlighterHold
        )
    }

    pub const fn supports_eraser_end(self) -> bool {
        self.is_hold_action() || matches!(self, Self::None)
    }

    pub const fn sanitized_for_eraser_end(self) -> Self {
        if self.supports_eraser_end() {
            self
        } else {
            Self::EraserHold
        }
    }
}

fn default_barrel_button_action() -> StylusButtonAction {
    StylusButtonAction::EraserHold
}

fn default_secondary_barrel_action() -> StylusButtonAction {
    StylusButtonAction::PanCanvasHold
}

fn default_eraser_end_action() -> StylusButtonAction {
    StylusButtonAction::EraserHold
}

/// Persistent shortcut assignments for connected stylus side buttons and inverted eraser end.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct StylusButtonConfig {
    #[serde(default = "default_barrel_button_action")]
    pub barrel_button: StylusButtonAction,
    #[serde(default = "default_secondary_barrel_action")]
    pub secondary_barrel_button: StylusButtonAction,
    #[serde(default = "default_eraser_end_action")]
    pub eraser_end: StylusButtonAction,
}

impl Default for StylusButtonConfig {
    fn default() -> Self {
        Self {
            barrel_button: default_barrel_button_action(),
            secondary_barrel_button: default_secondary_barrel_action(),
            eraser_end: default_eraser_end_action(),
        }
    }
}

impl StylusButtonConfig {
    #[must_use]
    pub const fn sanitized(&self) -> Self {
        Self {
            barrel_button: self.barrel_button,
            secondary_barrel_button: self.secondary_barrel_button,
            eraser_end: self.eraser_end.sanitized_for_eraser_end(),
        }
    }
}

/// Persistent studio configuration (`studio_prefs.json`) holding workspace preferences: theme,
/// UI scale, palettes, pen sizes, library layout, user pen presets, saved custom paper templates,
/// toolbar style favorites, stylus shortcuts, and reusable elements.
///
/// Intentionally excludes startup session restoration state ([`LogicalSessionState`]) and
/// desktop window metadata so sharing or syncing a notebook folder never overwrites per-device
/// startup state across devices.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UserStudioConfig {
    pub theme: UiTheme,
    #[serde(default)]
    pub infinite_theme: InfiniteThemeConfig,
    #[serde(default = "default_infinite_theme_presets")]
    pub infinite_theme_presets: Vec<InfiniteThemePreset>,
    #[serde(default = "default_legacy_infinite_presets_rev")]
    pub infinite_starter_presets_rev: u32,
    pub auto_contrast_with_theme: bool,
    #[serde(default = "default_ui_scale")]
    pub ui_scale: f32,
    #[serde(default)]
    pub toolbar_position: ToolbarPosition,
    #[serde(default, skip_serializing_if = "is_false")]
    pub toolbar_position_customized: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub toolbar_auto_hide: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub dock_presets_pinned: bool,
    /// Toolbar tools and accessories moved into the overflow menu behind the right arrow button.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "deserialize_hidden_toolbar_tools"
    )]
    pub hidden_toolbar_tools: Vec<ToolbarTool>,
    /// Optional default-hidden toolbar items explicitly enabled by the user.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "deserialize_enabled_optional_toolbar_tools"
    )]
    pub enabled_optional_toolbar_tools: Vec<ToolbarTool>,
    /// Custom display order for toolbar tools and accessories (empty means canonical default order).
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "deserialize_toolbar_tool_order"
    )]
    pub toolbar_tool_order: Vec<ToolbarTool>,
    /// Last selected stroke size for fountain, ball, brush, highlighter, and pencil tools.
    #[serde(
        default = "default_pen_sizes",
        deserialize_with = "deserialize_pen_sizes"
    )]
    pub pen_sizes: [f32; 5],
    /// Last selected stroke smoothing configuration for fountain, ball, brush, highlighter, and pencil tools.
    #[serde(
        default = "default_pen_smoothings",
        deserialize_with = "deserialize_pen_smoothings"
    )]
    pub pen_smoothings: [SmoothingConfig; 5],
    pub ink_palette: Vec<Color>,
    pub highlighter_palette: Vec<Color>,
    #[serde(default = "default_wildcard_ink")]
    pub wildcard_ink: Color,
    #[serde(default = "default_wildcard_highlighter")]
    pub wildcard_highlighter: Color,
    #[serde(default)]
    pub palette_presets: Vec<ColorPalettePreset>,
    #[serde(default)]
    pub active_palette_id: String,
    pub custom_presets: Vec<CustomPenPreset>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub library_folders: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub library_folder_colors: BTreeMap<String, Color>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub library_folder_icons: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub library_tag_colors: BTreeMap<String, Color>,
    #[serde(default)]
    pub library_view_mode: LibraryViewMode,
    #[serde(default)]
    pub canvas_page_mode: CanvasPageMode,
    #[serde(default)]
    pub library_sort_by: LibrarySortBy,
    #[serde(default)]
    pub library_sort_ascending: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub custom_templates: Vec<CustomPaperTemplate>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub custom_covers: Vec<CustomNotebookCover>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub style_favorites: Vec<StyleFavorite>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub saved_elements: Vec<SavedElement>,
    /// Explicit user-created sticker folders, including folders that are currently empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sticker_folders: Vec<String>,
    /// Whether sticker labels are visible below sticker previews in the library popover.
    #[serde(default = "default_show_sticker_names")]
    pub show_sticker_names: bool,
    #[serde(default)]
    pub stylus_buttons: StylusButtonConfig,
    #[serde(default = "default_stylus_only_drawing")]
    pub stylus_only_drawing: bool,
    #[serde(default = "default_draw_and_hold_enabled")]
    pub draw_and_hold_enabled: bool,
    #[serde(default = "default_draw_and_hold_delay_ms")]
    pub draw_and_hold_delay_ms: u16,
    #[serde(default = "default_scribble_to_erase_enabled")]
    pub scribble_to_erase_enabled: bool,
    #[serde(default = "default_pressure_sensitivity_enabled")]
    pub pressure_sensitivity_enabled: bool,
    #[serde(default)]
    pub pen_pointer_style: PenPointerStyle,
    #[serde(default = "default_pen_pointer_scale")]
    pub pen_pointer_scale: f32,
    #[serde(default)]
    pub hide_pointer_while_writing: bool,
    #[serde(default = "default_snap_to_grid")]
    pub snap_to_grid: bool,
    #[serde(default = "default_snap_to_alignment_guides")]
    pub snap_to_alignment_guides: bool,
    #[serde(default = "default_lock_proportions_on_resize")]
    pub lock_proportions_on_resize: bool,
    #[serde(default = "default_auto_check_updates")]
    pub auto_check_updates: bool,
    #[serde(default = "default_auto_create_desktop_shortcut")]
    pub auto_create_desktop_shortcut: bool,
    /// Recently selected installed system font families, ordered most-recent-first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recent_fonts: Vec<String>,
    /// Last selected text font automatically used as the default when inserting new text.
    #[serde(default, skip_serializing_if = "TextFontChoice::is_default")]
    pub default_text_font: TextFontChoice,
}

impl Default for UserStudioConfig {
    fn default() -> Self {
        Self {
            theme: UiTheme::default(),
            infinite_theme: InfiniteThemeConfig::default(),
            infinite_theme_presets: default_infinite_theme_presets(),
            infinite_starter_presets_rev: INFINITE_PRESETS_MIGRATION_REV,
            auto_contrast_with_theme: false,
            ui_scale: Self::DEFAULT_UI_SCALE,
            toolbar_position: ToolbarPosition::default(),
            toolbar_position_customized: false,
            toolbar_auto_hide: false,
            dock_presets_pinned: false,
            hidden_toolbar_tools: Vec::new(),
            enabled_optional_toolbar_tools: Vec::new(),
            toolbar_tool_order: Vec::new(),
            pen_sizes: Self::DEFAULT_PEN_SIZES,
            pen_smoothings: Self::default_pen_smoothings(),
            ink_palette: Self::default_ink_palette(),
            highlighter_palette: Self::default_highlighter_palette(),
            wildcard_ink: Self::default_wildcard_ink(),
            wildcard_highlighter: Self::default_wildcard_highlighter(),
            palette_presets: ColorPalettePreset::built_ins(),
            active_palette_id: BUILTIN_PALETTE_CLASSIC_ID.to_string(),
            custom_presets: Vec::new(),
            library_folders: Vec::new(),
            library_folder_colors: BTreeMap::new(),
            library_folder_icons: BTreeMap::new(),
            library_tag_colors: BTreeMap::new(),
            library_view_mode: LibraryViewMode::Grid,
            canvas_page_mode: CanvasPageMode::default(),
            library_sort_by: LibrarySortBy::ModifiedDate,
            library_sort_ascending: false,
            custom_templates: Vec::new(),
            custom_covers: Vec::new(),
            style_favorites: Vec::new(),
            saved_elements: Vec::new(),
            sticker_folders: Vec::new(),
            show_sticker_names: default_show_sticker_names(),
            stylus_buttons: StylusButtonConfig::default(),
            stylus_only_drawing: default_stylus_only_drawing(),
            draw_and_hold_enabled: default_draw_and_hold_enabled(),
            draw_and_hold_delay_ms: Self::DEFAULT_DRAW_AND_HOLD_DELAY_MS,
            scribble_to_erase_enabled: default_scribble_to_erase_enabled(),
            pressure_sensitivity_enabled: default_pressure_sensitivity_enabled(),
            pen_pointer_style: PenPointerStyle::default(),
            pen_pointer_scale: Self::DEFAULT_PEN_POINTER_SCALE,
            hide_pointer_while_writing: false,
            snap_to_grid: default_snap_to_grid(),
            snap_to_alignment_guides: default_snap_to_alignment_guides(),
            lock_proportions_on_resize: default_lock_proportions_on_resize(),
            auto_check_updates: default_auto_check_updates(),
            auto_create_desktop_shortcut: default_auto_create_desktop_shortcut(),
            recent_fonts: Vec::new(),
            default_text_font: TextFontChoice::default(),
        }
    }
}

impl UserStudioConfig {
    pub const DEFAULT_PEN_SIZES: [f32; 5] = [2.2, 2.2, 2.2, 14.0, 1.6];
    pub const DEFAULT_UI_SCALE: f32 = 1.0;
    pub const MIN_UI_SCALE: f32 = 0.5;
    pub const MAX_UI_SCALE: f32 = 2.5;
    pub const DEFAULT_PEN_POINTER_SCALE: f32 = 1.0;
    pub const MIN_PEN_POINTER_SCALE: f32 = 0.5;
    pub const MAX_PEN_POINTER_SCALE: f32 = 2.5;
    pub const DEFAULT_DRAW_AND_HOLD_DELAY_MS: u16 = 350;
    pub const MIN_DRAW_AND_HOLD_DELAY_MS: u16 = 200;
    pub const MAX_DRAW_AND_HOLD_DELAY_MS: u16 = 2000;

    /// Clamps Draw & Hold trigger delay in milliseconds to `200..=2000`.
    #[must_use]
    pub fn sanitize_draw_and_hold_delay_ms(delay_ms: u16) -> u16 {
        delay_ms.clamp(
            Self::MIN_DRAW_AND_HOLD_DELAY_MS,
            Self::MAX_DRAW_AND_HOLD_DELAY_MS,
        )
    }

    pub fn default_pen_smoothings() -> [SmoothingConfig; 5] {
        std::array::from_fn(|_| SmoothingConfig::default())
    }

    /// Clamps and rounds `scale` to a safe, deterministic percentage step (`0.50..=2.50`).
    #[must_use]
    pub fn sanitize_ui_scale(scale: f32) -> f32 {
        if scale.is_finite() {
            let clamped = scale.clamp(Self::MIN_UI_SCALE, Self::MAX_UI_SCALE);
            ((clamped * 100.0).round() / 100.0).clamp(Self::MIN_UI_SCALE, Self::MAX_UI_SCALE)
        } else {
            Self::DEFAULT_UI_SCALE
        }
    }

    /// Clamps and rounds custom canvas pointer `scale` to 5% steps within `0.50..=2.50`.
    #[must_use]
    pub fn sanitize_pen_pointer_scale(scale: f32) -> f32 {
        if scale.is_finite() {
            let clamped = scale.clamp(Self::MIN_PEN_POINTER_SCALE, Self::MAX_PEN_POINTER_SCALE);
            ((clamped * 20.0).round() / 20.0)
                .clamp(Self::MIN_PEN_POINTER_SCALE, Self::MAX_PEN_POINTER_SCALE)
        } else {
            Self::DEFAULT_PEN_POINTER_SCALE
        }
    }

    pub fn default_ink_palette() -> Vec<Color> {
        INK_PALETTE.iter().map(|sw| sw.color).collect()
    }

    pub fn default_highlighter_palette() -> Vec<Color> {
        HIGHLIGHTER_PALETTE.iter().map(|sw| sw.color).collect()
    }

    pub fn default_wildcard_ink() -> Color {
        Color::from_rgba8(0xE1, 0x1D, 0x48, 0xFF)
    }

    pub fn default_wildcard_highlighter() -> Color {
        Color::from_rgba8(0xFF, 0xAB, 0x40, 0xFF)
    }

    #[must_use]
    pub fn wildcard_color(&self, target: PaletteTarget) -> Color {
        match target {
            PaletteTarget::Ink => self.wildcard_ink,
            PaletteTarget::Highlighter => self.wildcard_highlighter,
        }
    }

    pub fn set_wildcard_color(&mut self, target: PaletteTarget, color: Color) {
        let clean = color.sanitized();
        match target {
            PaletteTarget::Ink => self.wildcard_ink = clean,
            PaletteTarget::Highlighter => self.wildcard_highlighter = clean,
        }
    }

    pub fn palette(&self, target: PaletteTarget) -> &[Color] {
        match target {
            PaletteTarget::Ink => &self.ink_palette,
            PaletteTarget::Highlighter => &self.highlighter_palette,
        }
    }

    pub fn palette_mut(&mut self, target: PaletteTarget) -> &mut Vec<Color> {
        match target {
            PaletteTarget::Ink => &mut self.ink_palette,
            PaletteTarget::Highlighter => &mut self.highlighter_palette,
        }
    }

    pub fn palette_by_id(&self, id: &str) -> Option<&ColorPalettePreset> {
        self.palette_presets.iter().find(|p| p.id == id)
    }

    pub fn palette_by_id_mut(&mut self, id: &str) -> Option<&mut ColorPalettePreset> {
        self.palette_presets.iter_mut().find(|p| p.id == id)
    }

    pub fn active_palette(&self) -> Option<&ColorPalettePreset> {
        self.palette_by_id(&self.active_palette_id)
            .or_else(|| self.palette_presets.first())
    }

    pub fn active_palette_mut(&mut self) -> Option<&mut ColorPalettePreset> {
        let target_id = self.active_palette_id.clone();
        if let Some(pos) = self.palette_presets.iter().position(|p| p.id == target_id) {
            self.palette_presets.get_mut(pos)
        } else {
            self.palette_presets.first_mut()
        }
    }

    /// Synchronizes quick-access `ink_palette` / `highlighter_palette` from the active palette group.
    pub fn sync_active_palettes(&mut self) {
        if let Some(active) = self.active_palette() {
            let ink = active.ink_colors.clone();
            let hi = active.highlighter_colors.clone();
            self.ink_palette = ink;
            self.highlighter_palette = hi;
        }
    }

    fn normalize_folder_key(raw: &str) -> Option<String> {
        let clean = sanitize_folder_path(raw);
        (!clean.is_empty()).then_some(clean)
    }

    fn lookup_keyed_color<F>(
        map: &BTreeMap<String, Color>,
        raw_key: &str,
        normalize: F,
    ) -> Option<Color>
    where
        F: Fn(&str) -> Option<String>,
    {
        let clean = normalize(raw_key)?;
        let key = clean.to_ascii_lowercase();
        map.get(&key)
            .or_else(|| {
                map.iter()
                    .find(|(k, _)| normalize(k).is_some_and(|c| c.eq_ignore_ascii_case(&clean)))
                    .map(|(_, c)| c)
            })
            .map(|c| c.sanitized().with_alpha(1.0))
    }

    fn set_keyed_color<F>(
        map: &mut BTreeMap<String, Color>,
        raw_key: &str,
        color: Option<Color>,
        max_entries: usize,
        normalize: F,
    ) -> bool
    where
        F: Fn(&str) -> Option<String> + Copy,
    {
        let Some(clean) = normalize(raw_key) else {
            return false;
        };
        let prev = Self::lookup_keyed_color(map, &clean, normalize);
        let key = clean.to_ascii_lowercase();
        map.retain(|k, _| !normalize(k).is_some_and(|c| c.eq_ignore_ascii_case(&clean)));
        match color {
            Some(raw) => {
                if map.len() >= max_entries {
                    if let Some(old) = prev {
                        map.insert(key, old);
                    }
                    return false;
                }
                let next = raw.sanitized().with_alpha(1.0);
                map.insert(key, next);
                prev != Some(next)
            }
            None => prev.is_some(),
        }
    }

    /// Returns the custom color assigned to `path` (case-insensitively), if any.
    #[must_use]
    pub fn folder_color(&self, path: &str) -> Option<Color> {
        Self::lookup_keyed_color(
            &self.library_folder_colors,
            path,
            Self::normalize_folder_key,
        )
    }

    /// Assigns or clears a custom color on `path`. Returns `true` when the mapping changed.
    pub fn set_folder_color(&mut self, path: &str, color: Option<Color>) -> bool {
        Self::set_keyed_color(
            &mut self.library_folder_colors,
            path,
            color,
            MAX_LIBRARY_FOLDERS,
            Self::normalize_folder_key,
        )
    }

    /// Returns the custom color assigned to `tag` (case-insensitively), if any.
    #[must_use]
    pub fn tag_color(&self, tag: &str) -> Option<Color> {
        Self::lookup_keyed_color(&self.library_tag_colors, tag, sanitize_notebook_tag)
    }

    /// Assigns or clears a custom color on `tag`. Returns `true` when the mapping changed.
    pub fn set_tag_color(&mut self, tag: &str, color: Option<Color>) -> bool {
        Self::set_keyed_color(
            &mut self.library_tag_colors,
            tag,
            color,
            MAX_LIBRARY_TAG_COLORS,
            sanitize_notebook_tag,
        )
    }

    /// Moves folder color mappings from `old_path` (and its subfolders) to `new_path`.
    pub fn remap_folder_colors(&mut self, old_path: &str, new_path: &str) {
        let old_clean = sanitize_folder_path(old_path);
        let new_clean = sanitize_folder_path(new_path);
        if old_clean.is_empty()
            || new_clean.is_empty()
            || old_clean.eq_ignore_ascii_case(&new_clean)
        {
            return;
        }
        let mut kept = BTreeMap::new();
        let mut moved = BTreeMap::new();
        for (raw_key, color) in &self.library_folder_colors {
            let clean_key = sanitize_folder_path(raw_key);
            if clean_key.is_empty() {
                continue;
            }
            let clean_color = color.sanitized().with_alpha(1.0);
            if let Some(suffix) = folder_path_suffix(&clean_key, &old_clean) {
                let next_key = if suffix.is_empty() {
                    new_clean.to_ascii_lowercase()
                } else {
                    format!("{new_clean}/{suffix}").to_ascii_lowercase()
                };
                moved.insert(next_key, clean_color);
            } else {
                kept.insert(clean_key.to_ascii_lowercase(), clean_color);
            }
        }
        kept.extend(moved);
        self.library_folder_colors = sanitize_library_folder_colors(&kept);
    }

    /// Removes color mappings for `target_path` and any nested subfolders inside it.
    pub fn remove_folder_colors(&mut self, target_path: &str) {
        let clean = sanitize_folder_path(target_path);
        if clean.is_empty() {
            return;
        }
        self.library_folder_colors
            .retain(|k, _| folder_path_suffix(&sanitize_folder_path(k), &clean).is_none());
    }

    /// Returns the custom emoji/icon assigned to `path` (case-insensitively), if any.
    #[must_use]
    pub fn folder_icon(&self, path: &str) -> Option<&str> {
        let clean = Self::normalize_folder_key(path)?;
        let key = clean.to_ascii_lowercase();
        self.library_folder_icons
            .get(&key)
            .map(String::as_str)
            .or_else(|| {
                self.library_folder_icons
                    .iter()
                    .find(|(k, _)| {
                        Self::normalize_folder_key(k)
                            .is_some_and(|c| c.eq_ignore_ascii_case(&clean))
                    })
                    .map(|(_, v)| v.as_str())
            })
    }

    /// Assigns or clears a custom emoji/icon on `path`. Returns `true` when the mapping changed.
    pub fn set_folder_icon(&mut self, path: &str, icon: Option<&str>) -> bool {
        let Some(clean) = Self::normalize_folder_key(path) else {
            return false;
        };
        let next = icon.and_then(sanitize_folder_icon);
        if icon.is_some() && next.is_none() {
            return false;
        }
        let prev = self.folder_icon(&clean).map(str::to_string);
        let key = clean.to_ascii_lowercase();
        self.library_folder_icons.retain(|k, _| {
            !Self::normalize_folder_key(k).is_some_and(|c| c.eq_ignore_ascii_case(&clean))
        });
        match next {
            Some(val) => {
                if self.library_folder_icons.len() >= MAX_LIBRARY_FOLDERS {
                    if let Some(old) = prev {
                        self.library_folder_icons.insert(key, old);
                    }
                    return false;
                }
                let changed = prev.as_deref() != Some(val.as_str());
                self.library_folder_icons.insert(key, val);
                changed
            }
            None => prev.is_some(),
        }
    }

    /// Moves folder icon mappings from `old_path` (and its subfolders) to `new_path`.
    pub fn remap_folder_icons(&mut self, old_path: &str, new_path: &str) {
        let old_clean = sanitize_folder_path(old_path);
        let new_clean = sanitize_folder_path(new_path);
        if old_clean.is_empty()
            || new_clean.is_empty()
            || old_clean.eq_ignore_ascii_case(&new_clean)
        {
            return;
        }
        let mut kept = BTreeMap::new();
        let mut moved = BTreeMap::new();
        for (raw_key, icon) in &self.library_folder_icons {
            let clean_key = sanitize_folder_path(raw_key);
            if clean_key.is_empty() {
                continue;
            }
            let Some(clean_icon) = sanitize_folder_icon(icon) else {
                continue;
            };
            if let Some(suffix) = folder_path_suffix(&clean_key, &old_clean) {
                let next_key = if suffix.is_empty() {
                    new_clean.to_ascii_lowercase()
                } else {
                    format!("{new_clean}/{suffix}").to_ascii_lowercase()
                };
                moved.insert(next_key, clean_icon);
            } else {
                kept.insert(clean_key.to_ascii_lowercase(), clean_icon);
            }
        }
        kept.extend(moved);
        self.library_folder_icons = sanitize_library_folder_icons(&kept);
    }

    /// Removes icon mappings for `target_path` and any nested subfolders inside it.
    pub fn remove_folder_icons(&mut self, target_path: &str) {
        let clean = sanitize_folder_path(target_path);
        if clean.is_empty() {
            return;
        }
        self.library_folder_icons
            .retain(|k, _| folder_path_suffix(&sanitize_folder_path(k), &clean).is_none());
    }

    /// Returns a sanitized copy with bounded palettes, unique preset IDs, and clean settings.
    pub fn sanitized(&self) -> Self {
        let mut clean_ink = sanitize_swatch_list(&self.ink_palette, Self::default_ink_palette);
        if is_legacy_unmodified_builtin_ink(BUILTIN_PALETTE_CLASSIC_ID, &clean_ink) {
            clean_ink = Self::default_ink_palette();
        }
        let clean_hi =
            sanitize_swatch_list(&self.highlighter_palette, Self::default_highlighter_palette);
        let mut pen_sizes = Self::DEFAULT_PEN_SIZES;
        for (index, raw_size) in self.pen_sizes.iter().enumerate() {
            if let Some(clean_size) = pen_sizes.get_mut(index) {
                let fallback = Self::DEFAULT_PEN_SIZES.get(index).copied().unwrap_or(2.2);
                *clean_size = if raw_size.is_finite() {
                    raw_size.clamp(0.5, 120.0)
                } else {
                    fallback
                };
            }
        }

        let pen_smoothings = std::array::from_fn(|index| self.pen_smoothings[index].sanitized());

        let had_explicit_presets = !self.palette_presets.is_empty();
        let mut built_in_slots: [Option<ColorPalettePreset>; 3] = [None, None, None];
        let mut custom_list: Vec<ColorPalettePreset> = Vec::new();
        let mut pal_ids: std::collections::HashSet<String> = [
            BUILTIN_PALETTE_CLASSIC_ID.to_string(),
            BUILTIN_PALETTE_PASTEL_ID.to_string(),
            BUILTIN_PALETTE_EARTH_ID.to_string(),
        ]
        .into_iter()
        .collect();
        let mut next_pal_seq = 1usize;

        for raw_pal in self.palette_presets.iter().take(MAX_PALETTE_PRESETS) {
            let mut pal = raw_pal.sanitized();
            if let Some(slot_idx) = builtin_palette_slot(&pal.id) {
                if built_in_slots[slot_idx].is_none() {
                    built_in_slots[slot_idx] = Some(pal);
                }
                continue;
            }
            pal.built_in = false;
            if pal.id.is_empty() || !pal_ids.insert(pal.id.clone()) {
                loop {
                    let candidate = format!("palette_{next_pal_seq}");
                    next_pal_seq = next_pal_seq.saturating_add(1);
                    if pal_ids.insert(candidate.clone()) {
                        pal.id = candidate;
                        break;
                    }
                }
            }
            custom_list.push(pal);
        }

        let mut palette_presets = Vec::with_capacity(MAX_PALETTE_PRESETS);
        palette_presets.push(
            built_in_slots[0]
                .take()
                .unwrap_or_else(ColorPalettePreset::builtin_classic),
        );
        palette_presets.push(
            built_in_slots[1]
                .take()
                .unwrap_or_else(ColorPalettePreset::builtin_pastel),
        );
        palette_presets.push(
            built_in_slots[2]
                .take()
                .unwrap_or_else(ColorPalettePreset::builtin_earth),
        );
        for custom in custom_list {
            if palette_presets.len() >= MAX_PALETTE_PRESETS {
                break;
            }
            palette_presets.push(custom);
        }

        let mut active_palette_id = sanitize_preset_id(&self.active_palette_id);
        let mut migrated_legacy = false;
        if !had_explicit_presets
            && (clean_ink != Self::default_ink_palette()
                || clean_hi != Self::default_highlighter_palette())
            && palette_presets.len() < MAX_PALETTE_PRESETS
        {
            loop {
                let candidate = format!("palette_{next_pal_seq}");
                next_pal_seq = next_pal_seq.saturating_add(1);
                if pal_ids.insert(candidate.clone()) {
                    palette_presets.push(ColorPalettePreset {
                        id: candidate.clone(),
                        name: "Custom Palette".to_string(),
                        built_in: false,
                        ink_colors: clean_ink.clone(),
                        highlighter_colors: clean_hi.clone(),
                    });
                    active_palette_id = candidate;
                    migrated_legacy = true;
                    break;
                }
            }
        }

        if !palette_presets.iter().any(|p| p.id == active_palette_id) {
            active_palette_id = BUILTIN_PALETTE_CLASSIC_ID.to_string();
        }

        let (synced_ink, synced_hi) = if had_explicit_presets || migrated_legacy {
            if let Some(active) = palette_presets.iter().find(|p| p.id == active_palette_id) {
                (active.ink_colors.clone(), active.highlighter_colors.clone())
            } else {
                (clean_ink, clean_hi)
            }
        } else {
            (clean_ink, clean_hi)
        };

        let mut used_ids = std::collections::HashSet::new();
        let mut next_seq = 1usize;
        let mut presets = Vec::with_capacity(self.custom_presets.len().min(MAX_CUSTOM_PRESETS));
        for raw_preset in self.custom_presets.iter().take(MAX_CUSTOM_PRESETS) {
            let mut preset = raw_preset.sanitized();
            if presets.iter().any(|existing: &CustomPenPreset| {
                existing.has_equivalent_config(&preset.settings, preset.include_color)
            }) {
                continue;
            }
            if preset.id.is_empty() || !used_ids.insert(preset.id.clone()) {
                loop {
                    let candidate = format!("custom_{next_seq}");
                    next_seq = next_seq.saturating_add(1);
                    if used_ids.insert(candidate.clone()) {
                        preset.id = candidate;
                        break;
                    }
                }
            }
            presets.push(preset);
        }

        let library_folders = sanitize_library_folders(&self.library_folders);
        let library_folder_colors = sanitize_library_folder_colors(&self.library_folder_colors);
        let library_folder_icons = sanitize_library_folder_icons(&self.library_folder_icons);
        let library_tag_colors = sanitize_library_tag_colors(&self.library_tag_colors);
        let mut tpl_ids = std::collections::HashSet::new();
        let mut next_tpl_seq = 1usize;
        let mut custom_templates =
            Vec::with_capacity(self.custom_templates.len().min(MAX_CUSTOM_TEMPLATES));
        let mut total_tpl_bytes = 0usize;
        const MAX_TOTAL_TEMPLATE_BYTES: usize = 12 * 1024 * 1024;
        for raw_tpl in self.custom_templates.iter().take(MAX_CUSTOM_TEMPLATES) {
            let Some(mut tpl) = raw_tpl.sanitized() else {
                continue;
            };
            let next_bytes = total_tpl_bytes.saturating_add(tpl.bytes.len());
            if next_bytes > MAX_TOTAL_TEMPLATE_BYTES {
                continue;
            }
            total_tpl_bytes = next_bytes;
            if tpl.id.is_empty() || !tpl_ids.insert(tpl.id.clone()) {
                loop {
                    let candidate = format!("tpl_{next_tpl_seq}");
                    next_tpl_seq = next_tpl_seq.saturating_add(1);
                    if tpl_ids.insert(candidate.clone()) {
                        tpl.id = candidate;
                        break;
                    }
                }
            }
            custom_templates.push(tpl);
        }

        let custom_covers = sanitize_custom_covers(&self.custom_covers);

        let style_favorites = sanitize_style_favorites(&self.style_favorites);
        let mut saved_elements = sanitize_saved_elements(&self.saved_elements);
        let sticker_folders =
            normalize_sticker_folders_and_elements(&self.sticker_folders, &mut saved_elements);

        let mut infinite_starter_presets_rev = self.infinite_starter_presets_rev;
        let mut migrated_theme = self.theme;
        let mut migrated_infinite_theme = self.infinite_theme.sanitized();
        let mut infinite_theme_presets = self.infinite_theme_presets.clone();
        migrate_infinite_appearance_presets(
            &mut infinite_starter_presets_rev,
            &mut infinite_theme_presets,
            &mut migrated_theme,
            &mut migrated_infinite_theme,
        );

        Self {
            theme: migrated_theme,
            infinite_theme: migrated_infinite_theme,
            infinite_theme_presets,
            infinite_starter_presets_rev,
            auto_contrast_with_theme: self.auto_contrast_with_theme,
            ui_scale: Self::sanitize_ui_scale(self.ui_scale),
            toolbar_position: self.toolbar_position,
            toolbar_position_customized: self.toolbar_position_customized,
            toolbar_auto_hide: self.toolbar_auto_hide,
            dock_presets_pinned: self.dock_presets_pinned,
            hidden_toolbar_tools: sanitize_hidden_toolbar_tools(&self.hidden_toolbar_tools),
            enabled_optional_toolbar_tools: sanitize_enabled_optional_toolbar_tools(
                &self.enabled_optional_toolbar_tools,
            ),
            toolbar_tool_order: sanitize_toolbar_tool_order(&self.toolbar_tool_order),
            pen_sizes,
            pen_smoothings,
            ink_palette: synced_ink,
            highlighter_palette: synced_hi,
            wildcard_ink: self.wildcard_ink.sanitized(),
            wildcard_highlighter: self.wildcard_highlighter.sanitized(),
            palette_presets,
            active_palette_id,
            custom_presets: presets,
            library_folders,
            library_folder_colors,
            library_folder_icons,
            library_tag_colors,
            library_view_mode: self.library_view_mode,
            canvas_page_mode: self.canvas_page_mode,
            library_sort_by: self.library_sort_by,
            library_sort_ascending: self.library_sort_ascending,
            custom_templates,
            custom_covers,
            style_favorites,
            saved_elements,
            sticker_folders,
            show_sticker_names: self.show_sticker_names,
            stylus_buttons: self.stylus_buttons.sanitized(),
            stylus_only_drawing: self.stylus_only_drawing,
            draw_and_hold_enabled: self.draw_and_hold_enabled,
            draw_and_hold_delay_ms: Self::sanitize_draw_and_hold_delay_ms(
                self.draw_and_hold_delay_ms,
            ),
            scribble_to_erase_enabled: self.scribble_to_erase_enabled,
            pressure_sensitivity_enabled: self.pressure_sensitivity_enabled,
            pen_pointer_style: self.pen_pointer_style,
            pen_pointer_scale: Self::sanitize_pen_pointer_scale(self.pen_pointer_scale),
            hide_pointer_while_writing: self.hide_pointer_while_writing,
            snap_to_grid: self.snap_to_grid,
            snap_to_alignment_guides: self.snap_to_alignment_guides,
            lock_proportions_on_resize: self.lock_proportions_on_resize,
            auto_check_updates: self.auto_check_updates,
            auto_create_desktop_shortcut: self.auto_create_desktop_shortcut,
            recent_fonts: sanitize_recent_fonts(&self.recent_fonts),
            default_text_font: self.default_text_font.sanitized(),
        }
    }

    /// Updates [`Self::default_text_font`] with a sanitized copy. Returns `true` if changed.
    pub fn set_default_text_font(&mut self, choice: TextFontChoice) -> bool {
        let clean = choice.sanitized();
        let changed = self.default_text_font != clean;
        self.default_text_font = clean;
        changed
    }

    /// Moves or inserts `family` at the front of [`Self::recent_fonts`], deduplicating
    /// case-insensitively and capping to [`MAX_RECENT_FONTS`]. Returns `true` if changed.
    pub fn record_recent_font(&mut self, family: &str) -> bool {
        let Some(clean) = sanitize_font_family_name(family) else {
            return false;
        };
        let mut next = sanitize_recent_fonts(&self.recent_fonts);
        let prev = next.clone();
        next.retain(|item| !item.eq_ignore_ascii_case(&clean));
        next.insert(0, clean);
        next.truncate(MAX_RECENT_FONTS);
        let changed = next != prev || self.recent_fonts != prev;
        self.recent_fonts = next;
        changed
    }

    /// Returns `true` when the user has explicitly selected a toolbar position (including choosing
    /// `Top` explicitly on a phone) or already persisted a non-default edge in preferences.
    #[must_use]
    pub const fn has_explicit_toolbar_position(&self) -> bool {
        self.toolbar_position_customized || !matches!(self.toolbar_position, ToolbarPosition::Top)
    }

    /// Returns the sanitized, canonically ordered list of tools moved into the overflow menu.
    #[must_use]
    pub fn hidden_toolbar_tools_clean(&self) -> Vec<ToolbarTool> {
        sanitize_hidden_toolbar_tools(&self.hidden_toolbar_tools)
    }

    /// Returns the sanitized, canonically ordered list of enabled default-hidden optional tools.
    #[must_use]
    pub fn enabled_optional_toolbar_tools_clean(&self) -> Vec<ToolbarTool> {
        sanitize_enabled_optional_toolbar_tools(&self.enabled_optional_toolbar_tools)
    }

    /// Returns the complete toolbar tool order (always a permutation of [`ToolbarTool::ALL`] with
    /// locked `Select` at index 0).
    #[must_use]
    pub fn toolbar_tool_order_clean(&self) -> Vec<ToolbarTool> {
        normalize_toolbar_tool_order(&self.toolbar_tool_order)
    }

    /// Returns primary toolbar tools in the user's configured order (`Select` always first).
    #[must_use]
    pub fn ordered_primary_tools(&self) -> Vec<ToolbarTool> {
        self.toolbar_tool_order_clean()
            .into_iter()
            .filter(|tool| tool.is_primary())
            .collect()
    }

    /// Returns accessory toolbar buttons in the user's configured order.
    #[must_use]
    pub fn ordered_accessories(&self) -> Vec<ToolbarTool> {
        self.toolbar_tool_order_clean()
            .into_iter()
            .filter(|tool| tool.is_accessory())
            .collect()
    }

    /// Returns individual quick-shape toolbar buttons in the user's configured order.
    #[must_use]
    pub fn ordered_quick_shapes(&self) -> Vec<ToolbarTool> {
        self.toolbar_tool_order_clean()
            .into_iter()
            .filter(|tool| tool.is_quick_shape())
            .collect()
    }

    /// Returns hidden toolbar items ordered with primary tools first, then accessories, each
    /// following the user's configured [`Self::toolbar_tool_order`].
    #[must_use]
    pub fn hidden_toolbar_tools_ordered(&self) -> Vec<ToolbarTool> {
        let hidden = self.hidden_toolbar_tools_clean();
        let order = self.toolbar_tool_order_clean();
        let mut out = Vec::with_capacity(hidden.len());
        for &tool in &order {
            if tool.is_primary() && hidden.contains(&tool) {
                out.push(tool);
            }
        }
        for &tool in &order {
            if tool.is_accessory() && hidden.contains(&tool) {
                out.push(tool);
            }
        }
        out
    }

    /// Returns `true` if `tool` is currently shown on the main toolbar instead of hidden or disabled.
    #[must_use]
    pub fn is_toolbar_tool_visible(&self, tool: ToolbarTool) -> bool {
        if tool.is_locked() {
            return true;
        }
        if tool.is_default_hidden() {
            return self.enabled_optional_toolbar_tools_clean().contains(&tool);
        }
        let clean = self.hidden_toolbar_tools_clean();
        !clean.contains(&tool)
    }

    /// Counts how many pen types are currently visible on the main toolbar.
    #[must_use]
    pub fn visible_pen_count(&self) -> usize {
        let clean = self.hidden_toolbar_tools_clean();
        ToolbarTool::PENS
            .iter()
            .filter(|pen| !clean.contains(pen))
            .count()
    }

    /// Returns `true` when `tool` can be moved to the overflow menu without violating toolbar rules.
    #[must_use]
    pub fn can_hide_toolbar_tool(&self, tool: ToolbarTool) -> bool {
        if tool.is_locked() || tool.is_default_hidden() {
            return false;
        }
        if tool.is_pen() && self.is_toolbar_tool_visible(tool) {
            return self.visible_pen_count() > 1;
        }
        true
    }
}

fn ensure_unique_item_id(
    id: &mut String,
    used: &mut std::collections::HashSet<String>,
    prefix: &str,
    seq: &mut usize,
) {
    if !id.is_empty() && used.insert(id.clone()) {
        return;
    }
    loop {
        let candidate = format!("{prefix}_{seq}");
        *seq = seq.saturating_add(1);
        if used.insert(candidate.clone()) {
            *id = candidate;
            return;
        }
    }
}

fn sanitize_style_favorites(raw: &[StyleFavorite]) -> Vec<StyleFavorite> {
    let mut used = std::collections::HashSet::new();
    let mut seq = 1usize;
    let mut out = Vec::with_capacity(raw.len().min(MAX_STYLE_FAVORITES));
    for item in raw.iter().take(MAX_STYLE_FAVORITES) {
        let mut clean = item.sanitized();
        ensure_unique_item_id(&mut clean.id, &mut used, "fav", &mut seq);
        out.push(clean);
    }
    out
}

/// Sanitizes and assigns unique IDs to saved custom Infinite theme color presets, filtering
/// out any built-in Starter Preset IDs so fixed starters never duplicate into user presets.
#[must_use]
pub fn sanitize_infinite_theme_presets(raw: &[InfiniteThemePreset]) -> Vec<InfiniteThemePreset> {
    let mut used = std::collections::HashSet::new();
    let mut seq = 1usize;
    let mut out = Vec::with_capacity(raw.len().min(MAX_INFINITE_THEME_PRESETS));
    for item in raw.iter().take(MAX_INFINITE_THEME_PRESETS) {
        let mut clean = item.sanitized();
        if is_starter_infinite_preset_id(&clean.id) {
            continue;
        }
        ensure_unique_item_id(&mut clean.id, &mut used, "inf_preset", &mut seq);
        out.push(clean);
    }
    out
}

/// Sanitizes and deduplicates a collection of user-saved stickers.
#[must_use]
pub fn sanitize_saved_elements(raw: &[SavedElement]) -> Vec<SavedElement> {
    let mut used = std::collections::HashSet::with_capacity(raw.len());
    let mut seq = 1usize;
    let mut out = Vec::with_capacity(raw.len());
    for item in raw {
        let Some(mut clean) = item.sanitized() else {
            continue;
        };
        clean.built_in = false;
        ensure_unique_item_id(&mut clean.id, &mut used, "el", &mut seq);
        out.push(clean);
    }
    out
}

/// Ensures every sticker's `folder_path` is tracked in the returned sanitized folder list and
/// aligns each sticker's `folder_path` casing to match the canonical folder entry.
#[must_use]
pub fn normalize_sticker_folders_and_elements(
    raw_folders: &[String],
    elements: &mut [SavedElement],
) -> Vec<String> {
    let mut combined = raw_folders.to_vec();
    combined.extend(elements.iter().filter_map(|el| el.folder_path.clone()));
    let folders = sanitize_sticker_folders(&combined);
    let canonical_by_lower: std::collections::HashMap<String, &str> = folders
        .iter()
        .map(|f| (f.to_ascii_lowercase(), f.as_str()))
        .collect();
    for el in elements.iter_mut() {
        let Some(ref raw_path) = el.folder_path else {
            continue;
        };
        let clean = sanitize_folder_path(raw_path);
        if clean.is_empty() {
            el.folder_path = None;
            continue;
        }
        el.folder_path = canonical_by_lower
            .get(&clean.to_ascii_lowercase())
            .map(|canonical| (*canonical).to_string())
            .or(Some(clean));
    }
    folders
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn text_size_max_is_1024_and_sanitizes_hostile_values() {
        assert_eq!(MAX_TEXT_SIZE, 1024.0);

        let mut item = TextItem {
            text: "Large".into(),
            size: MAX_TEXT_SIZE,
            ..TextItem::default()
        };
        assert_eq!(item.sanitized().size, MAX_TEXT_SIZE);

        item.size = 4096.0;
        assert_eq!(item.sanitized().size, MAX_TEXT_SIZE);
        item.size = f32::NAN;
        assert_eq!(item.sanitized().size, 24.0);

        assert!(item.set_span_size(0, 5, Some(2000.0)));
        assert_eq!(item.spans[0].size, Some(MAX_TEXT_SIZE));
        assert_eq!(
            normalize_text_spans(&item.text, &item.spans)[0].size,
            Some(MAX_TEXT_SIZE)
        );
    }

    #[test]
    fn pressure_curve_monotone_hermite_stays_within_unit_bounds() {
        for preset in PressureCurvePreset::ALL {
            let curve = PressureCurve::from_preset(*preset);
            let mut prev = -0.1_f32;
            for i in 0..=100 {
                let x = i as f32 / 100.0;
                let y = curve.eval(x);
                assert!((0.0..=1.0).contains(&y), "{preset:?} at {x}: {y}");
                assert!(
                    y + 1e-5 >= prev,
                    "{preset:?} non-monotone at {x}: {y} < {prev}"
                );
                prev = y;
            }
        }
    }

    #[test]
    fn gentle_start_curve_keeps_light_touch_fine() {
        let curve = PressureCurve::from_preset(PressureCurvePreset::GentleStart);
        assert!(curve.eval(0.1) <= 0.05);
        assert!(curve.eval(0.25) <= 0.15);
        assert!((0.40..=0.60).contains(&curve.eval(0.5)));
        assert!((curve.eval(1.0) - 1.0).abs() < 1e-5);

        for pen in [
            PenSettings::fountain_pen(),
            PenSettings::ball_pen(),
            PenSettings::brush_pen(),
            PenSettings::pencil(),
        ] {
            assert_eq!(pen.pressure_curve, curve, "{:?}", pen.kind);
        }
        assert_eq!(
            PenSettings::highlighter().pressure_curve,
            PressureCurve::from_preset(PressureCurvePreset::Constant)
        );
    }

    #[test]
    fn pressure_curve_handles_hostile_points_without_panicking() {
        let c = PressureCurve::new(vec![
            [f32::NAN, 0.5],
            [0.3, 2.0],
            [0.3, -1.0],
            [f32::INFINITY, 0.1],
        ]);
        let y = c.eval(0.5);
        assert!(y.is_finite() && (0.0..=1.0).contains(&y));
        assert!(c.eval(f32::NAN).is_finite());
    }

    #[test]
    fn document_snapshot_clone_shares_stroke_arcs() {
        let mut doc = Document::default();
        let id = doc.alloc_stroke_id();
        let stroke = Arc::new(InkStroke::new(
            id,
            PenSettings::fountain_pen(),
            vec![StrokeSample::from_xy_pressure(10.0, 20.0, 0.5)],
            vec![StrokeSample::from_xy_pressure(10.0, 20.0, 0.5)],
        ));
        doc.strokes.push(stroke);
        let snap = doc.clone();
        assert_eq!(Arc::strong_count(&doc.strokes[0]), 2);
        assert_eq!(snap.strokes.len(), 1);
    }

    #[test]
    fn input_stabilization_config_defaults_and_sanitization() {
        assert_eq!(
            BufferAveraging::ALL,
            &[
                BufferAveraging::None,
                BufferAveraging::ArithmeticMean,
                BufferAveraging::VelocityGaussian
            ]
        );
        assert_eq!(BufferAveraging::None.label(), "None");
        assert_eq!(BufferAveraging::ArithmeticMean.label(), "Arithmetic mean");
        assert_eq!(
            BufferAveraging::VelocityGaussian.label(),
            "Velocity based Gaussian weights"
        );
        assert_eq!(
            BufferPreprocessor::ALL,
            &[
                BufferPreprocessor::None,
                BufferPreprocessor::Deadzone,
                BufferPreprocessor::Inertia
            ]
        );
        let def_sm = SmoothingConfig::default();
        assert_eq!(def_sm.stabilizer_mode, StabilizerMode::CircularBuffer);
        assert_eq!(def_sm.buffer_averaging, BufferAveraging::ArithmeticMean);
        assert_eq!(def_sm.buffer_size, 10);
        assert_eq!(def_sm.preset(), StabilizationPreset::ArithmeticBuffer10);
        assert!((def_sm.effective_strength() - 0.50).abs() < 1e-6);
        assert_eq!(def_sm.strength_percent(), 50);
        assert_eq!(SmoothingConfig::buffer_size_for_strength(0.0), 2);
        assert_eq!(SmoothingConfig::buffer_size_for_strength(0.25), 5);
        assert_eq!(SmoothingConfig::buffer_size_for_strength(0.50), 10);
        assert_eq!(SmoothingConfig::buffer_size_for_strength(0.80), 16);
        assert_eq!(SmoothingConfig::buffer_size_for_strength(1.00), 20);
        assert!(
            StabilizationPreset::ArithmeticBuffer10
                .to_smoothing_config_with_strength(0.0)
                .is_smoothing_disabled()
        );
    }

    #[test]
    fn classic_arithmetic_buffer_defaults_and_sanitization() {
        let classic_sm = SmoothingConfig::classic_arithmetic_buffer();
        assert_eq!(classic_sm.stabilizer_mode, StabilizerMode::CircularBuffer);
        assert_eq!(classic_sm.buffer_averaging, BufferAveraging::ArithmeticMean);
        assert_eq!(classic_sm.buffer_preprocessor, BufferPreprocessor::None);
        assert_eq!(classic_sm.buffer_size, 10);
        assert_eq!(classic_sm.preset(), StabilizationPreset::ArithmeticBuffer10);
        assert!((classic_sm.buffer_sigma - 0.5).abs() < 1e-6);
        assert!((classic_sm.buffer_deadzone_radius - 1.3).abs() < 1e-6);
        assert!(classic_sm.buffer_cusp_detection);
        assert!((classic_sm.buffer_drag - 0.4).abs() < 1e-6);
        assert!((classic_sm.buffer_mass - 5.0).abs() < 1e-6);
        assert!(classic_sm.buffer_finalize_stroke);
        assert!(classic_sm.is_buffer_active());

        let hostile_sm = SmoothingConfig {
            buffer_size: 1,
            buffer_sigma: f32::NAN,
            buffer_deadzone_radius: 999.0,
            buffer_drag: -1.0,
            buffer_mass: 0.1,
            ..classic_sm
        }
        .sanitized();
        assert_eq!(hostile_sm.buffer_size, 2);
        assert!((hostile_sm.buffer_sigma - 0.5).abs() < 1e-6);
        assert!((hostile_sm.buffer_deadzone_radius - 50.0).abs() < 1e-6);
        assert!((hostile_sm.buffer_drag - 0.0).abs() < 1e-6);
        assert!((hostile_sm.buffer_mass - 1.0).abs() < 1e-6);

        let inactive_sm = SmoothingConfig {
            buffer_averaging: BufferAveraging::None,
            buffer_preprocessor: BufferPreprocessor::None,
            ..classic_sm
        };
        assert!(!inactive_sm.is_buffer_active());
        assert_eq!(inactive_sm.stabilization_summary(), "None");
    }

    #[test]
    fn zero_strength_smoothing_config_reports_disabled() {
        let zero_adaptive = StabilizationPreset::Adaptive.to_smoothing_config_with_strength(0.0);
        assert!(zero_adaptive.is_smoothing_disabled());
        assert_eq!(zero_adaptive.effective_strength(), 0.0);
        assert_eq!(zero_adaptive.strength_percent(), 0);
        assert_eq!(zero_adaptive.stabilization_summary(), "Off (Direct 1:1)");
    }

    #[test]
    fn studio_config_persists_pen_smoothings_with_legacy_fallback_and_sanitization() {
        let legacy_json = r#"{ "theme": "Dark" }"#;
        let legacy: UserStudioConfig = serde_json::from_str(legacy_json).unwrap();
        assert_eq!(
            legacy.pen_smoothings,
            UserStudioConfig::default_pen_smoothings()
        );

        let mut cfg = UserStudioConfig::default();
        cfg.pen_smoothings[PenKind::FountainPen.index()] =
            StabilizationPreset::CurvedBezier.to_smoothing_config_with_strength(0.80);
        cfg.pen_smoothings[PenKind::BallPen.index()] =
            StabilizationPreset::SimpleDirect.to_smoothing_config();
        let encoded = serde_json::to_string(&cfg).unwrap();
        let decoded: UserStudioConfig = serde_json::from_str(&encoded).unwrap();
        assert_eq!(
            decoded.pen_smoothings[PenKind::FountainPen.index()].preset(),
            StabilizationPreset::CurvedBezier
        );
        assert_eq!(
            decoded.pen_smoothings[PenKind::FountainPen.index()].strength_percent(),
            80
        );
        assert!(decoded.pen_smoothings[PenKind::BallPen.index()].is_smoothing_disabled());

        let mut dirty = UserStudioConfig::default();
        dirty.pen_smoothings[0].stabilizer_strength = f32::NAN;
        dirty.pen_smoothings[0].buffer_size = 0;
        let clean = dirty.sanitized();
        assert!(clean.pen_smoothings[0].stabilizer_strength.is_finite());
        assert_eq!(clean.pen_smoothings[0].buffer_size, 2);
    }

    #[test]
    fn stabilization_presets_roundtrip() {
        for &preset in StabilizationPreset::ALL {
            assert!(!preset.label().is_empty());
            assert!(!preset.badge().is_empty());
            assert!(!preset.description().is_empty());
            let sm = preset.to_smoothing_config().sanitized();
            assert_eq!(StabilizationPreset::from_smoothing_config(&sm), preset);
            assert_eq!(sm.preset(), preset);
        }
    }

    #[test]
    fn pen_presets_roundtrip_matching() {
        for &pp in PenPreset::ALL {
            let mut settings = pp.settings();
            settings.color = Color::from_rgba8(0x11, 0x22, 0x33, 0xFF);
            assert_eq!(PenPreset::matching(&settings), Some(pp));
        }
        for pen in [
            PenSettings::fountain_pen(),
            PenSettings::ball_pen(),
            PenSettings::brush_pen(),
            PenSettings::highlighter(),
        ] {
            assert_eq!(pen.smoothing, SmoothingConfig::default());
        }
        assert_eq!(
            PenPreset::matching(&PenSettings::fountain_pen()),
            Some(PenPreset::FountainEveryday)
        );
        assert_eq!(
            PenPreset::matching(&PenSettings::ball_pen()),
            Some(PenPreset::BallpointGel)
        );
        assert_eq!(
            PenPreset::matching(&PenSettings::brush_pen()),
            Some(PenPreset::BrushFude)
        );
        assert_eq!(
            PenPreset::matching(&PenSettings::highlighter()),
            Some(PenPreset::HighlighterBroad)
        );
    }

    #[test]
    fn notebook_multipage_lifecycle_and_presets() {
        let mut doc = NotebookPreset::LectureCornell.create_document();
        assert_eq!(doc.title, "Lecture Notes");
        assert_eq!(doc.page_count(), 1);
        assert_eq!(doc.paper_template, PaperTemplate::Cornell);

        let id1 = doc.alloc_stroke_id();
        doc.strokes.push(Arc::new(InkStroke::new(
            id1,
            PenSettings::fountain_pen(),
            vec![StrokeSample::from_xy_pressure(24.0, 48.0, 0.7)],
            vec![StrokeSample::from_xy_pressure(24.0, 48.0, 0.7)],
        )));

        let second = doc.add_page(Some(PaperTemplate::Grid), Some(PaperColor::PureWhite));
        assert_eq!(second, Some(1));
        assert_eq!(doc.page_count(), 2);
        assert_eq!(doc.active_page_index(), 1);
        assert_eq!(doc.paper_template, PaperTemplate::Grid);
        assert!(doc.strokes.is_empty());

        assert!(doc.select_page(0));
        assert_eq!(doc.paper_template, PaperTemplate::Cornell);
        assert_eq!(doc.strokes.len(), 1);

        let dup = doc.duplicate_active_page();
        assert_eq!(dup, Some(1));
        assert_eq!(doc.page_count(), 3);
        assert_eq!(doc.strokes.len(), 1);
        assert_ne!(doc.strokes[0].id, id1);

        assert!(!doc.select_page(99));
        assert!(doc.remove_page(1));
        assert!(doc.remove_page(1));
        assert!(!doc.remove_page(0));
        assert_eq!(doc.page_count(), 1);

        assert_eq!(sanitize_notebook_title("  \n\t  "), "Quick Notes");
        assert_eq!(sanitize_notebook_title("  Calculus II  "), "Calculus II");
    }

    #[test]
    fn user_studio_config_sanitizes_hostile_palettes_and_custom_presets() {
        let hostile = UserStudioConfig {
            theme: UiTheme::Dark,
            auto_contrast_with_theme: true,
            pen_sizes: UserStudioConfig::DEFAULT_PEN_SIZES,
            ink_palette: Vec::new(),
            highlighter_palette: vec![Color::new(f32::NAN, 2.0, -1.0, 0.2); 20],
            palette_presets: Vec::new(),
            active_palette_id: String::new(),
            custom_presets: vec![
                CustomPenPreset {
                    id: "  !!! ".to_string(),
                    name: " \n\t ".to_string(),
                    description: "Hello\x07World".to_string(),
                    settings: PenSettings {
                        size: f32::NAN,
                        opacity: 10.0,
                        ..PenSettings::fountain_pen()
                    },
                    include_color: true,
                },
                CustomPenPreset {
                    id: "custom_1".to_string(),
                    name: "Blue Ink".to_string(),
                    description: String::new(),
                    settings: PenSettings::ball_pen(),
                    include_color: false,
                },
            ],
            ..UserStudioConfig::default()
        };
        let clean = hostile.sanitized();
        assert_eq!(clean.ink_palette.len(), INK_PALETTE.len());
        assert_eq!(clean.highlighter_palette.len(), MAX_PALETTE_COLORS);
        assert!((clean.highlighter_palette[0].a - 0.2).abs() < 1e-6);
        assert_eq!(clean.highlighter_palette[0].r, 0.0);
        assert_eq!(clean.highlighter_palette[0].g, 1.0);
        assert_eq!(clean.highlighter_palette[0].b, 0.0);
        assert_eq!(clean.custom_presets.len(), 2);
        assert_eq!(clean.custom_presets[0].name, "Custom Preset");
        assert_eq!(clean.custom_presets[0].description, "HelloWorld");
        assert_ne!(clean.custom_presets[0].id, clean.custom_presets[1].id);
        assert!(clean.custom_presets[0].settings.size.is_finite());

        let current_color = Color::from_rgba8(0xD9, 0x2B, 0x2B, 0xFF);
        let applied_without_color =
            clean.custom_presets[1].to_applied_settings(current_color, None);
        assert_eq!(applied_without_color.color, current_color);
        assert!(clean.custom_presets[1].matches_pen(&applied_without_color));

        let alpha_preset = CustomPenPreset {
            id: "alpha_preset".to_string(),
            name: "Translucent Teal".to_string(),
            description: String::new(),
            settings: PenSettings {
                color: Color::from_rgba8(0x12, 0x88, 0x77, 0x80),
                ..PenSettings::brush_pen()
            },
            include_color: true,
        };
        let mut matching_pen = alpha_preset.settings.clone();
        assert!(alpha_preset.matches_pen(&matching_pen));
        matching_pen.color.a = 1.0;
        assert!(
            !alpha_preset.matches_pen(&matching_pen),
            "include_color presets must distinguish translucent alpha differences"
        );

        let mut dup_cfg = clean.custom_presets.clone();
        let dup_clone = CustomPenPreset {
            id: "dup_copy".to_string(),
            name: "Duplicate Copy".to_string(),
            ..clean.custom_presets[1].clone()
        };
        dup_cfg.push(dup_clone);
        let deduped = UserStudioConfig {
            custom_presets: dup_cfg,
            ..clean
        }
        .sanitized();
        assert_eq!(deduped.custom_presets.len(), 2);
    }

    #[test]
    fn studio_config_always_preserves_three_builtin_color_palettes() {
        let def = UserStudioConfig::default();
        assert_eq!(def.palette_presets.len(), 3);
        assert_eq!(def.palette_presets[0].id, BUILTIN_PALETTE_CLASSIC_ID);
        assert_eq!(def.palette_presets[1].id, BUILTIN_PALETTE_PASTEL_ID);
        assert_eq!(def.palette_presets[2].id, BUILTIN_PALETTE_EARTH_ID);
        assert!(def.palette_presets.iter().all(|p| p.built_in));
        assert_eq!(def.active_palette_id, BUILTIN_PALETTE_CLASSIC_ID);

        // Even if built-ins are stripped or a user preset claims built_in=true, sanitized restores all 3.
        let tampered = UserStudioConfig {
            palette_presets: vec![ColorPalettePreset {
                id: "my_palette".to_string(),
                name: " \n ".to_string(),
                built_in: true,
                ink_colors: Vec::new(),
                highlighter_colors: Vec::new(),
            }],
            active_palette_id: "missing_id".to_string(),
            ..UserStudioConfig::default()
        };
        let clean = tampered.sanitized();
        assert_eq!(clean.palette_presets.len(), 4);
        assert!(clean.palette_presets[0..3].iter().all(|p| p.built_in));
        assert!(!clean.palette_presets[3].built_in);
        assert_eq!(clean.palette_presets[3].name, "Custom Palette");
        assert_eq!(clean.active_palette_id, BUILTIN_PALETTE_CLASSIC_ID);
    }

    #[test]
    fn text_item_sanitizes_spacing_and_wraps_within_page_width() {
        let dirty = TextItem {
            text: "Hello\x07 world".to_string(),
            x: f64::NAN,
            y: f64::INFINITY,
            size: f32::NAN,
            angle_degrees: 370.0,
            color: Color::BLACK,
            font: TextFont::Sans,
            line_spacing: f32::NAN,
            letter_spacing: 999.0,
            max_width: Some(f32::NAN),
            link_url: None,
            ..TextItem::default()
        };
        let clean = dirty.sanitized();
        assert_eq!(clean.text, "Hello world");
        assert_eq!(clean.x, 0.0);
        assert_eq!(clean.y, 0.0);
        assert_eq!(clean.size, 24.0);
        assert_eq!(clean.line_spacing, DEFAULT_TEXT_LINE_SPACING);
        assert_eq!(clean.letter_spacing, 32.0);
        assert_eq!(clean.max_width, None);
        assert_eq!(clean.effective_max_width(800), 792.0);

        let low = TextItem {
            line_spacing: 0.1,
            letter_spacing: -50.0,
            max_width: Some(2.0),
            ..TextItem::default()
        }
        .sanitized();
        assert_eq!(low.line_spacing, 0.8);
        assert_eq!(low.letter_spacing, -4.0);
        assert_eq!(low.max_width, Some(MIN_TEXT_BOX_WIDTH));
        assert_eq!(low.effective_max_width(800), MIN_TEXT_BOX_WIDTH);

        let wrapped = wrap_text_lines("alpha beta gamma", 65.0, |_| 10.0);
        assert_eq!(wrapped, vec!["alpha ", "beta ", "gamma"]);

        let long_word = wrap_text_lines("abcdefghij", 35.0, |_| 10.0);
        assert_eq!(long_word, vec!["abc", "def", "ghi", "j"]);
        assert_eq!(text_max_page_width(800, 750.0), 42.0);
    }

    #[test]
    fn group_id_allocator_skips_existing_and_extreme_identifiers() {
        let mut doc = Document::new(800, 600);
        doc.shapes.push(Arc::new(GeometricShape {
            group_id: u64::MAX,
            ..GeometricShape::default()
        }));
        doc.shapes.push(Arc::new(GeometricShape {
            group_id: 1,
            ..GeometricShape::default()
        }));
        doc.sync_active_to_pages();

        let allocated = doc.alloc_group_ids(3);
        assert_eq!(allocated, vec![2, 3, 4]);
        assert!(allocated.iter().all(|id| *id > 0 && *id != u64::MAX));
        assert_eq!(doc.alloc_group_id(), 2);
    }

    #[test]
    fn page_image_sanitizes_computes_rotated_bounds_and_base64_roundtrips() {
        let dirty = PageImage {
            x: f64::NAN,
            y: f64::INFINITY,
            width: 2.0,
            height: 20_000.0,
            angle_degrees: 450.0,
            pixel_width: 0,
            pixel_height: 99999,
            png_bytes: Arc::new(vec![137, 80, 78, 71, 13, 10, 26, 10]),
            svg_bytes: Arc::new(Vec::new()),
            math: None,
            z_order: 0,
            group_id: 0,
        };
        let clean = dirty.sanitized();
        assert_eq!(clean.x, 0.0);
        assert_eq!(clean.y, 0.0);
        assert_eq!(clean.width, 8.0);
        assert_eq!(clean.height, 8192.0);
        assert!((clean.angle_degrees - 90.0).abs() < 1e-9);
        assert_eq!(clean.pixel_width, 1);
        assert_eq!(clean.pixel_height, MAX_IMAGE_PIXEL_DIM);

        let rotated = PageImage {
            x: 100.0,
            y: 200.0,
            width: 100.0,
            height: 40.0,
            angle_degrees: 90.0,
            pixel_width: 4,
            pixel_height: 2,
            png_bytes: Arc::new(vec![1, 2, 3, 4, 5]),
            svg_bytes: Arc::new(Vec::new()),
            math: None,
            z_order: 0,
            group_id: 0,
        };
        let b = rotated.bounds();
        assert!((b.x - 130.0).abs() < 1e-6);
        assert!((b.right() - 170.0).abs() < 1e-6);
        assert!((b.y - 170.0).abs() < 1e-6);
        assert!((b.bottom() - 270.0).abs() < 1e-6);

        let raw = [137u8, 80, 78, 71, 13, 10, 26, 10];
        let encoded = base64_encode_bytes(&raw);
        let decoded = base64_decode_bytes(&encoded).expect("decode base64");
        assert_eq!(decoded, raw);

        let mut doc = Document::new(800, 600);
        doc.images.push(Arc::new(rotated.clone()));
        let duplicated = doc.duplicate_active_page();
        assert_eq!(duplicated, Some(1));
        assert_eq!(doc.page_count(), 2);
        assert_eq!(doc.pages[1].images.len(), 1);
        assert_eq!(doc.pages[1].images[0].as_ref(), &rotated);
    }

    #[test]
    fn math_equation_sanitizes_and_deserializes_backward_compatibly() {
        let huge = format!("a\x00\x07\nb\t{}", "x".repeat(MAX_MATH_LATEX_CHARS + 50));
        let dirty = MathEquation {
            latex: huge,
            color: Color::new(f32::NAN, 0.5, 2.0, -1.0),
            display_mode: false,
        };
        let clean = dirty.sanitized();
        assert!(!clean.latex.contains('\0'));
        assert!(!clean.latex.contains('\x07'));
        assert!(clean.latex.contains('\n'));
        assert!(clean.latex.contains('\t'));
        assert_eq!(clean.latex.chars().count(), MAX_MATH_LATEX_CHARS);
        assert!(!clean.display_mode);
        assert!(clean.color.r.is_finite() && clean.color.b <= 1.0 && clean.color.a >= 0.0);

        let legacy_json = r#"{"x":10.0,"y":20.0,"width":100.0,"height":50.0}"#;
        let legacy: PageImage = serde_json::from_str(legacy_json).expect("legacy PageImage JSON");
        assert!(legacy.math.is_none());
        assert!(!legacy.is_math());

        let blank_math = PageImage {
            math: Some(MathEquation {
                latex: "   \n\t ".to_string(),
                color: Color::BLACK,
                display_mode: true,
            }),
            ..PageImage::default()
        };
        assert!(!blank_math.is_math());
        assert!(blank_math.sanitized().math.is_none());
    }

    #[test]
    fn custom_notebook_cover_parses_derives_distinct_spine_and_roundtrips() {
        let parsed = NotebookCover::from_hex("#2A78B4").expect("valid custom hex");
        assert_eq!(parsed, NotebookCover::custom_rgb(0x2A, 0x78, 0xB4));
        assert!(parsed.is_custom());
        assert_eq!(parsed.label(), "Custom");
        assert_eq!(parsed.display_label(), "Custom (#2A78B4)");
        assert_eq!(parsed.custom_rgb_channels(), Some([0x2A, 0x78, 0xB4]));
        assert_ne!(parsed.primary_color(), parsed.spine_color());
        assert_eq!(NotebookCover::from_hex("bad"), None);
        assert_eq!(NotebookCover::from_hex("#12345678"), None);

        // Even pure black and pure white covers keep a visible spine contrast.
        let black = NotebookCover::custom_rgb(0, 0, 0);
        assert_ne!(black.primary_color(), black.spine_color());
        let white = NotebookCover::custom_rgb(255, 255, 255);
        assert_ne!(white.primary_color(), white.spine_color());

        // Legacy preset JSON and custom cover JSON both round-trip cleanly.
        let legacy: NotebookCover = serde_json::from_str("\"ClassicNavy\"").expect("legacy preset");
        assert_eq!(legacy, NotebookCover::ClassicNavy);
        let json = serde_json::to_string(&parsed).expect("serialize custom cover");
        let restored: NotebookCover = serde_json::from_str(&json).expect("deserialize custom");
        assert_eq!(restored, parsed);
        assert_eq!(parsed.category(), None);
    }

    #[test]
    fn cover_categories_place_no_cover_first_and_group_all_covers() {
        // Every built-in cover belongs to a category, has a unique label, and round-trips JSON.
        let mut labels = std::collections::HashSet::new();
        assert_eq!(CoverCategory::ALL[0], CoverCategory::NoCover);
        for &category in CoverCategory::ALL {
            let expected_len = match category {
                CoverCategory::NoCover => 1,
                CoverCategory::Classic => 6,
                CoverCategory::Studio => 6,
                CoverCategory::Bindings => 5,
                CoverCategory::Editorial => 14,
                CoverCategory::Technical => 6,
                CoverCategory::Textured => 10,
            };
            assert_eq!(category.covers().len(), expected_len);
            for &cover in category.covers() {
                assert_eq!(cover.category(), Some(category));
            }
        }
        assert_eq!(NotebookCover::ALL.len(), 48);
        assert_eq!(
            NotebookCover::NoCover.category(),
            Some(CoverCategory::NoCover)
        );
        for &cover in NotebookCover::ALL {
            assert!(
                labels.insert(cover.label()),
                "duplicate cover label: {}",
                cover.label()
            );
            assert!(!cover.description().is_empty());
            let encoded = serde_json::to_string(&cover).expect("serialize cover");
            let decoded: NotebookCover = serde_json::from_str(&encoded).expect("deserialize cover");
            assert_eq!(decoded, cover);
        }
    }

    #[test]
    fn cover_page_invariants_and_legacy_json_compatibility() {
        let legacy_doc: Document = serde_json::from_str(
            &serde_json::to_string(&Document::new(800, 1000)).expect("serialize doc"),
        )
        .expect("deserialize legacy doc");
        assert!(!legacy_doc.has_cover_page());
        assert_eq!(legacy_doc.first_content_page_index(), 0);
        assert!(legacy_doc.custom_cover.is_none());

        let legacy_cfg: UserStudioConfig = serde_json::from_str("{}").expect("legacy cfg");
        assert!(legacy_cfg.custom_covers.is_empty());

        let mut doc = Document::new(800, 1000);
        doc.paper_template = PaperTemplate::Grid;
        doc.paper_color = PaperColor::WarmCream;
        let id = doc.alloc_stroke_id();
        doc.strokes.push(Arc::new(InkStroke::new(
            id,
            PenSettings::ball_pen(),
            vec![StrokeSample::from_xy_pressure(10.0, 20.0, 0.5)],
            vec![StrokeSample::from_xy_pressure(10.0, 20.0, 0.5)],
        )));
        assert!(doc.ensure_cover_page());
        assert!(doc.has_cover_page());
        assert_eq!(doc.page_count(), 2);
        assert_eq!(doc.active_page_index(), 0);
        assert!(doc.is_cover);
        assert_eq!(doc.first_content_page_index(), 1);
        assert_eq!(doc.pages[1].strokes.len(), 1);
        assert!(!doc.pages[1].is_cover);
        assert!(!doc.ensure_cover_page());

        assert_cover_page_pinning_invariants(&mut doc);

        // Adding a page from the cover inherits the content page style, not is_cover.
        let added = doc.add_page(None, None).expect("add page from cover");
        assert_eq!(added, 1);
        assert!(!doc.is_cover);
        assert_eq!(doc.paper_template, PaperTemplate::Blank);
        assert_eq!(doc.paper_color, PaperColor::WarmCream);

        // Document snapshot propagates custom_cover and is_cover.
        doc.custom_cover = Some(EmbeddedCoverImage {
            id: "cov_1".to_string(),
            name: "My Cover".to_string(),
            png_bytes: Arc::new(vec![137, 80, 78, 71]),
        });
        assert_eq!(doc.cover_display_label(), "My Cover");
        let cover_snap = doc.document_for_page(0).expect("cover snapshot");
        assert!(cover_snap.is_cover);
        assert_eq!(cover_snap.custom_cover, doc.custom_cover);
        let roundtrip: Document =
            serde_json::from_str(&serde_json::to_string(&doc).expect("ser")).expect("de");
        assert!(roundtrip.has_cover_page());
        assert_eq!(roundtrip.custom_cover, doc.custom_cover);
    }

    fn assert_cover_page_pinning_invariants(doc: &mut Document) {
        // Removing index 1 while only Cover + 1 writing page remain would leave a cover-only book.
        assert!(!doc.remove_page(1));
        assert!(!doc.move_page(0, 1));
        assert!(!doc.move_page(1, 0));
        assert!(doc.duplicate_page_at(0).is_none());
        let tpl = CustomPaperTemplate {
            id: "tpl_1".to_string(),
            name: "Img".to_string(),
            kind: CustomTemplateKind::Image,
            width: 900,
            height: 1200,
            pdf_page_index: 0,
            bytes: Arc::new(vec![1, 2, 3]),
        };
        assert!(doc.apply_custom_template_to_page(0, &tpl).is_err());
        doc.apply_custom_template_to_all_pages(&tpl)
            .expect("apply all skips cover");
        assert!(doc.pages[0].is_cover);
        assert_eq!((doc.pages[0].width, doc.pages[0].height), (900, 1200));
        assert!(doc.pages[0].custom_image_backdrop.is_none());
        assert!(doc.pages[1].custom_image_backdrop.is_some());

        // Removing the Cover page itself succeeds when a writing page follows, switching to NoCover.
        let mut cover_removable = doc.clone();
        cover_removable.custom_cover = Some(EmbeddedCoverImage {
            id: "cov_rm".to_string(),
            name: "Removable".to_string(),
            png_bytes: Arc::new(vec![137, 80, 78, 71]),
        });
        assert!(cover_removable.remove_page(0));
        assert!(!cover_removable.has_cover_page());
        assert_eq!(cover_removable.page_count(), 1);
        assert_eq!(cover_removable.cover, NotebookCover::NoCover);
        assert!(cover_removable.custom_cover.is_none());
        assert!(!cover_removable.remove_page(0));
    }

    #[test]
    fn custom_cover_budget_sanitization_enforces_unique_ids_and_caps() {
        let mut cfg = UserStudioConfig::default();
        for _ in 0..(MAX_CUSTOM_COVERS + 3) {
            cfg.custom_covers.push(CustomNotebookCover {
                id: "dup".to_string(),
                name: "Cover".to_string(),
                width: 1000,
                height: 1400,
                png_bytes: Arc::new(vec![1, 2, 3, 4]),
            });
        }
        cfg.custom_covers.push(CustomNotebookCover {
            id: "empty".to_string(),
            name: "Empty".to_string(),
            width: 1000,
            height: 1400,
            png_bytes: Arc::new(Vec::new()),
        });
        let clean_cfg = cfg.sanitized();
        assert_eq!(clean_cfg.custom_covers.len(), MAX_CUSTOM_COVERS);
        let unique_ids: std::collections::HashSet<&str> = clean_cfg
            .custom_covers
            .iter()
            .map(|c| c.id.as_str())
            .collect();
        assert_eq!(unique_ids.len(), MAX_CUSTOM_COVERS);
    }

    #[test]
    fn link_url_sanitization_and_inline_recognition_handle_valid_and_hostile_inputs() {
        assert_eq!(
            sanitize_link_url("https://example.com/docs?q=1"),
            Some("https://example.com/docs?q=1".to_string())
        );
        assert_eq!(
            sanitize_link_url("www.rust-lang.org"),
            Some("https://www.rust-lang.org".to_string())
        );
        assert_eq!(
            sanitize_link_url("docs.rs/egui"),
            Some("https://docs.rs/egui".to_string())
        );
        assert_eq!(
            sanitize_link_url("mailto:hello@example.com"),
            Some("mailto:hello@example.com".to_string())
        );
        assert_eq!(sanitize_link_url("javascript:alert(1)"), None);
        assert_eq!(sanitize_link_url("data:text/html,hi"), None);
        assert_eq!(sanitize_link_url("not a link"), None);

        let sample = "See (https://en.wikipedia.org/wiki/Rust_(programming_language)), and www.example.com! Avoid e.g. or v1.2.";
        let spans = find_text_url_spans(sample);
        assert_eq!(spans.len(), 2);
        assert_eq!(
            spans[0].url,
            "https://en.wikipedia.org/wiki/Rust_(programming_language)"
        );
        assert_eq!(spans[1].url, "https://www.example.com");

        let attached = TextItem {
            text: "Reference manual".to_string(),
            link_url: Some("docs.rs".to_string()),
            ..TextItem::default()
        }
        .sanitized();
        assert_eq!(attached.link_url.as_deref(), Some("https://docs.rs"));
        assert_eq!(
            attached.primary_link_url().as_deref(),
            Some("https://docs.rs")
        );
        assert_eq!(attached.resolved_links().len(), 1);
    }

    #[test]
    fn embedded_pdfs_sanitize_prune_duplicate_and_roundtrip() {
        let mut doc = Document::new(1190, 1684);
        doc.pdf_documents.push(EmbeddedPdf {
            name: "Lecture.pdf".to_string(),
            bytes: Arc::new(b"%PDF-1.4\n%%EOF\n".to_vec()),
        });
        doc.pdf_documents.push(EmbeddedPdf {
            name: "Invalid.pdf".to_string(),
            bytes: Arc::new(b"not a pdf".to_vec()),
        });
        doc.pdf_backdrop = Some(PdfPageBackdrop {
            pdf_index: 0,
            page_index: 0,
        });
        doc.sync_active_to_pages();

        // Duplicate keeps the PDF backdrop and shares the same Arc payload.
        assert_eq!(doc.duplicate_active_page(), Some(1));
        assert_eq!(doc.page_count(), 2);
        assert_eq!(
            doc.pages[1].pdf_backdrop,
            Some(PdfPageBackdrop {
                pdf_index: 0,
                page_index: 0,
            })
        );

        // JSON round-trip strips the invalid PDF entry and keeps valid backdrops intact.
        let json = serde_json::to_string(&doc).expect("serialize doc with pdf");
        let mut decoded: Document = serde_json::from_str(&json).expect("deserialize doc with pdf");
        assert_eq!(decoded.pdf_documents.len(), 1);
        assert_eq!(decoded.pdf_documents[0].name, "Lecture.pdf");
        assert_eq!(
            decoded.pdf_backdrop,
            Some(PdfPageBackdrop {
                pdf_index: 0,
                page_index: 0,
            })
        );

        // Single-page snapshot brings only the referenced PDF.
        let page0 = decoded.document_for_page(0).expect("page 0 snapshot");
        assert_eq!(page0.pdf_documents.len(), 1);
        assert_eq!(
            page0.pdf_backdrop,
            Some(PdfPageBackdrop {
                pdf_index: 0,
                page_index: 0,
            })
        );

        // Removing all PDF-backed pages prunes the unused PDF attachment.
        assert!(decoded.add_page(None, None).is_some());
        assert!(decoded.remove_page(0));
        assert!(decoded.remove_page(0));
        assert_eq!(decoded.page_count(), 1);
        assert!(decoded.pdf_documents.is_empty());
        assert_eq!(decoded.pdf_backdrop, None);
    }

    #[test]
    fn paper_template_geometry_covers_new_templates_within_page_bounds() {
        assert_eq!(PaperTemplate::ALL.len(), 27);
        for &tpl in PaperTemplate::ALL {
            assert!(!tpl.label().is_empty());
            assert!(!tpl.description().is_empty());
            let geom = paper_template_geometry(1200, 1600, tpl);
            for line in &geom.lines {
                assert!((0.0..=1200.0).contains(&line.x1));
                assert!((0.0..=1200.0).contains(&line.x2));
                assert!((0.0..=1600.0).contains(&line.y1));
                assert!((0.0..=1600.0).contains(&line.y2));
            }
            match tpl {
                PaperTemplate::Blank => {
                    assert!(geom.lines.is_empty());
                }
                PaperTemplate::Dotted => {
                    assert!(!geom.dots.is_empty());
                }
                PaperTemplate::Isometric
                | PaperTemplate::MusicStaff
                | PaperTemplate::RuledPlain
                | PaperTemplate::EngineeringGrid
                | PaperTemplate::CrossGrid
                | PaperTemplate::CornellGrid
                | PaperTemplate::TwoColumn
                | PaperTemplate::HandwritingGuide
                | PaperTemplate::CharacterGrid
                | PaperTemplate::HexGrid => {
                    assert!(!geom.lines.is_empty());
                }
                PaperTemplate::WeeklyPlanner
                | PaperTemplate::MonthlyPlanner
                | PaperTemplate::HabitTracker
                | PaperTemplate::GuitarTab
                | PaperTemplate::Storyboard
                | PaperTemplate::CoordinateGrid => {
                    assert!(!geom.lines.is_empty());
                    assert!(!geom.labels.is_empty());
                }
                PaperTemplate::Checklist
                | PaperTemplate::MeetingNotes
                | PaperTemplate::DailyPlanner
                | PaperTemplate::PriorityMatrix
                | PaperTemplate::KanbanBoard => {
                    assert!(!geom.lines.is_empty());
                    assert!(!geom.checkboxes.is_empty());
                    assert!(!geom.labels.is_empty());
                }
                _ => {
                    assert!(!geom.lines.is_empty());
                }
            }
        }
        let tiny = paper_template_geometry(8, 8, PaperTemplate::Checklist);
        assert!(tiny.lines.is_empty());
    }

    #[test]
    fn library_type_sort_preserves_legacy_saved_preference_wire_format() {
        assert_eq!(
            serde_json::to_string(&LibrarySortBy::Type).expect("serialize Type sort"),
            "\"created_date\""
        );
        assert_eq!(
            serde_json::from_str::<LibrarySortBy>("\"created_date\"")
                .expect("deserialize legacy Type sort"),
            LibrarySortBy::Type
        );
        let labels: Vec<&str> = LibrarySortBy::ALL.iter().map(|sort| sort.label()).collect();
        assert_eq!(labels, vec!["Type", "Date", "Name"]);
    }

    #[test]
    fn folder_sanitizing_preserves_unicode_emoji_and_utf8_boundaries() {
        assert_eq!(
            sanitize_folder_path("  Estudos 📚/Atenção 🩷/中文  "),
            "Estudos 📚/Atenção 🩷/中文"
        );
        assert_eq!(
            folder_path_suffix("Estudos 📚/Atenção 🩷", "Estudos 📚").as_deref(),
            Some("Atenção 🩷")
        );

        let long = "🩷".repeat(60);
        let clean = sanitize_folder_path(&long);
        assert_eq!(clean, "🩷".repeat(48));
        assert_eq!(clean.chars().count(), 48);
        assert!(clean.is_char_boundary(clean.len()));
        assert!(std::str::from_utf8(clean.as_bytes()).is_ok());
    }

    #[test]
    fn library_sanitizers_clean_nested_folders_tags_and_custom_templates() {
        assert_eq!(
            sanitize_folder_path(r"..\School\\Math\.\Calculus\"),
            "School/Math/Calculus"
        );
        assert_eq!(sanitize_folder_path("  /..// "), "");
        let folders = sanitize_library_folders(&[
            "Work/Projects/2026".to_string(),
            "work/projects/2026".to_string(),
            "../Bad".to_string(),
        ]);
        assert_eq!(
            folders,
            vec!["Work", "Work/Projects", "Work/Projects/2026", "Bad"]
        );

        let tags = sanitize_notebook_tags(&[
            "#math".to_string(),
            "MATH".to_string(),
            "  calculus\x07   notes ".to_string(),
            "   ".to_string(),
        ]);
        assert_eq!(tags, vec!["math", "calculus notes"]);

        let cfg = UserStudioConfig {
            library_folders: vec!["Lectures/CS101".to_string()],
            library_view_mode: LibraryViewMode::List,
            library_sort_by: LibrarySortBy::Name,
            library_sort_ascending: true,
            custom_templates: vec![
                CustomPaperTemplate {
                    id: "  ".to_string(),
                    name: "  Dot Sheet  ".to_string(),
                    kind: CustomTemplateKind::Image,
                    width: 1200,
                    height: 1600,
                    pdf_page_index: 0,
                    bytes: Arc::new(vec![1, 2, 3, 4]),
                },
                CustomPaperTemplate {
                    id: "bad_pdf".to_string(),
                    name: "Not a PDF".to_string(),
                    kind: CustomTemplateKind::Pdf,
                    width: 1200,
                    height: 1600,
                    pdf_page_index: 0,
                    bytes: Arc::new(b"not a pdf".to_vec()),
                },
            ],
            ..UserStudioConfig::default()
        };
        let clean = cfg.sanitized();
        assert_eq!(clean.library_folders, vec!["Lectures", "Lectures/CS101"]);
        assert_eq!(clean.library_view_mode, LibraryViewMode::List);
        assert_eq!(clean.library_sort_by, LibrarySortBy::Name);
        assert!(clean.library_sort_ascending);
        assert_eq!(clean.custom_templates.len(), 1);
        assert_eq!(clean.custom_templates[0].id, "tpl_1");
        assert_eq!(clean.custom_templates[0].name, "Dot Sheet");
    }

    #[test]
    fn document_rotation_preserves_geometry() {
        let mut doc = Document::new(800, 1200);
        let s_id = doc.alloc_stroke_id();
        doc.strokes.push(Arc::new(InkStroke::new(
            s_id,
            PenSettings::fountain_pen(),
            vec![StrokeSample::from_xy_pressure(100.0, 200.0, 0.7)],
            vec![StrokeSample::from_xy_pressure(100.0, 200.0, 0.7)],
        )));
        doc.texts.push(Arc::new(TextItem {
            text: "Hello".to_string(),
            x: 100.0,
            y: 200.0,
            angle_degrees: 0.0,
            ..TextItem::default()
        }));
        doc.shapes.push(Arc::new(GeometricShape {
            kind: ShapeKind::Triangle,
            x1: 100.0,
            y1: 200.0,
            x2: 200.0,
            y2: 260.0,
            angle_degrees: 0.0,
            ..GeometricShape::default()
        }));

        // Rotate 90 CW: (800, 1200) -> (1200, 800), (100, 200) -> (1000, 100).
        assert!(doc.rotate_page_quarter_turns(0, 1));
        assert_eq!((doc.width, doc.height), (1200, 800));
        let p0 = doc.strokes[0].smoothed_points[0];
        assert!((p0.x - 1000.0).abs() < 1e-6);
        assert!((p0.y - 100.0).abs() < 1e-6);
        assert!((doc.texts[0].x - 1000.0).abs() < 1e-6);
        assert!((doc.texts[0].angle_degrees - 90.0).abs() < 1e-6);
        assert!((doc.shapes[0].angle_degrees - 90.0).abs() < 1e-6);
        assert_eq!(doc.backdrop_rotation, 1);

        // Three more 90 CW turns restore original dimensions and positions.
        assert!(doc.rotate_page_quarter_turns(0, 3));
        assert_eq!((doc.width, doc.height), (800, 1200));
        let restored = doc.strokes[0].smoothed_points[0];
        assert!((restored.x - 100.0).abs() < 1e-6);
        assert!((restored.y - 200.0).abs() < 1e-6);
        assert_eq!(doc.backdrop_rotation, 0);
    }

    #[test]
    fn document_move_bookmark_transfer_and_custom_templates() {
        let mut doc = Document::new(800, 1200);
        doc.folder_path = "Work/Q1".to_string();
        doc.favorite = true;
        doc.tags = vec!["draft".to_string(), "geometry".to_string()];
        doc.created_at_ms = 1_700_000_000_000;
        doc.updated_at_ms = 1_700_000_005_000;
        doc.bookmarked = true;

        let tpl = CustomPaperTemplate {
            id: "tpl_grid".to_string(),
            name: "Custom Graph".to_string(),
            kind: CustomTemplateKind::Image,
            width: 800,
            height: 1200,
            pdf_page_index: 0,
            bytes: Arc::new(vec![0x89, b'P', b'N', b'G', 1, 2, 3]),
        };
        assert_eq!(doc.add_page(Some(PaperTemplate::Checklist), None), Some(1));
        assert!(doc.apply_custom_template_to_all_pages(&tpl).is_ok());
        assert_eq!(doc.image_templates.len(), 1);
        assert_eq!(doc.pages[0].custom_image_backdrop, Some(0));
        assert_eq!(doc.pages[1].custom_image_backdrop, Some(0));

        // Reorder page 1 -> 0 while tracking active page.
        doc.select_page(1);
        assert!(doc.move_page(1, 0));
        assert_eq!(doc.active_page_index(), 0);

        let json = serde_json::to_string(&doc).expect("serialize");
        let back: Document = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(back.folder_path, "Work/Q1");
        assert!(back.favorite);
        assert_eq!(back.tags, vec!["draft", "geometry"]);
        assert_eq!(back.image_templates.len(), 1);
        assert!(back.pages.iter().any(|p| p.bookmarked));
    }

    #[test]
    fn library_folder_colors_sanitize_remap_and_remove_cleanly() {
        let mut raw_colors = BTreeMap::new();
        raw_colors.insert(
            r"..\School\\Math\".to_string(),
            Color::new(f32::NAN, 0.4, 2.0, 0.2),
        );
        raw_colors.insert("  /..// ".to_string(), Color::BLACK);
        let cfg = UserStudioConfig {
            library_folder_colors: raw_colors,
            ..UserStudioConfig::default()
        };
        let mut clean = cfg.sanitized();
        assert_eq!(
            clean.folder_color("school/MATH"),
            Some(Color::new(0.0, 0.4, 1.0, 1.0))
        );

        let blue = Color::from_hex("#2563EB").unwrap();
        let green = Color::from_hex("#16A34A").unwrap();
        assert!(clean.set_folder_color("School", Some(blue)));
        assert!(!clean.set_folder_color("school", Some(blue)));
        assert!(clean.set_folder_color("School/Physics", Some(green)));
        assert_eq!(clean.folder_color("SCHOOL"), Some(blue));

        clean.remap_folder_colors("School", "Archive/College");
        assert_eq!(clean.folder_color("School"), None);
        assert_eq!(clean.folder_color("Archive/College"), Some(blue));
        assert_eq!(clean.folder_color("archive/college/physics"), Some(green));

        clean.remove_folder_colors("Archive/College");
        assert_eq!(clean.folder_color("Archive/College"), None);
        assert_eq!(clean.folder_color("Archive/College/Physics"), None);

        // Legacy studio config without `library_folder_colors` or `ui_scale` deserializes cleanly.
        let legacy: UserStudioConfig = serde_json::from_str("{}").expect("legacy json");
        assert!(legacy.library_folder_colors.is_empty());
        assert!((legacy.ui_scale - 1.0).abs() < 1e-6);

        assert!((UserStudioConfig::sanitize_ui_scale(f32::NAN) - 1.0).abs() < 1e-6);
        assert!((UserStudioConfig::sanitize_ui_scale(f32::INFINITY) - 1.0).abs() < 1e-6);
        assert!(
            (UserStudioConfig::sanitize_ui_scale(0.1) - UserStudioConfig::MIN_UI_SCALE).abs()
                < 1e-6
        );
        assert!(
            (UserStudioConfig::sanitize_ui_scale(9.0) - UserStudioConfig::MAX_UI_SCALE).abs()
                < 1e-6
        );
        assert!((UserStudioConfig::sanitize_ui_scale(1.254) - 1.25).abs() < 1e-6);
    }

    #[test]
    fn library_folder_icons_sanitize_remap_remove_and_deserialize_legacy() {
        assert_eq!(sanitize_folder_icon("  📚  "), Some("📚".to_string()));
        assert_eq!(sanitize_folder_icon("⚛️"), Some("⚛️".to_string()));
        assert_eq!(sanitize_folder_icon(""), None);
        assert_eq!(sanitize_folder_icon("a b"), None);
        assert_eq!(sanitize_folder_icon("a/b"), None);
        assert_eq!(sanitize_folder_icon("a\nb"), None);
        assert_eq!(sanitize_folder_icon(&"⭐".repeat(40)), None);
        assert_eq!(
            sanitize_folder_icon(" lucide:graduation-cap "),
            Some("lucide:graduation-cap".to_string())
        );

        let mut raw_icons = BTreeMap::new();
        raw_icons.insert(r"..\School\\Math\".to_string(), " 🧮 ".to_string());
        raw_icons.insert("Bad/Icon".to_string(), "a/b".to_string());
        raw_icons.insert("  /..// ".to_string(), "⭐".to_string());
        let mut clean = UserStudioConfig {
            library_folder_icons: raw_icons,
            ..UserStudioConfig::default()
        }
        .sanitized();
        assert_eq!(clean.folder_icon("school/MATH"), Some("🧮"));
        assert_eq!(clean.folder_icon("Bad/Icon"), None);

        assert!(clean.set_folder_icon("School", Some("🎓")));
        assert!(!clean.set_folder_icon("school", Some("🎓")));
        assert!(!clean.set_folder_icon("School", Some("bad/slash")));
        assert_eq!(clean.folder_icon("SCHOOL"), Some("🎓"));

        clean.remap_folder_icons("School", "Archive/College");
        assert_eq!(clean.folder_icon("School"), None);
        assert_eq!(clean.folder_icon("Archive/College"), Some("🎓"));
        assert_eq!(clean.folder_icon("archive/college/math"), Some("🧮"));

        clean.remove_folder_icons("Archive/College");
        assert_eq!(clean.folder_icon("Archive/College"), None);
        assert_eq!(clean.folder_icon("Archive/College/Math"), None);

        let legacy: UserStudioConfig = serde_json::from_str("{}").expect("legacy json");
        assert!(legacy.library_folder_icons.is_empty());
        let empty_json = serde_json::to_string(&legacy).expect("serialize empty");
        assert!(!empty_json.contains("library_folder_icons"));
    }

    #[test]
    fn library_folder_icons_roundtrip_lucide_tokens_and_legacy_emoji() {
        let mixed_json =
            r#"{"library_folder_icons":{"school":"lucide:trophy","old":"📚","bad":"a/b"}}"#;
        let mixed = serde_json::from_str::<UserStudioConfig>(mixed_json)
            .expect("mixed folder icon json")
            .sanitized();
        assert_eq!(mixed.folder_icon("school"), Some("lucide:trophy"));
        assert_eq!(mixed.folder_icon("old"), Some("📚"));
        assert_eq!(mixed.folder_icon("bad"), None);
        let roundtrip = serde_json::to_string(&mixed).expect("serialize mixed");
        let reparsed: UserStudioConfig = serde_json::from_str(&roundtrip).expect("roundtrip json");
        assert_eq!(reparsed.folder_icon("school"), Some("lucide:trophy"));
        assert_eq!(reparsed.folder_icon("old"), Some("📚"));
    }

    #[test]
    fn library_tag_colors_sanitize_and_update_cleanly() {
        let mut raw_colors = BTreeMap::new();
        raw_colors.insert(
            "  #Exam  Notes\x07 ".to_string(),
            Color::new(f32::NAN, 0.4, 2.0, 0.2),
        );
        raw_colors.insert("  ###  ".to_string(), Color::BLACK);
        let cfg = UserStudioConfig {
            library_tag_colors: raw_colors,
            ..UserStudioConfig::default()
        };
        let mut clean = cfg.sanitized();
        assert_eq!(
            clean.tag_color("#exam notes"),
            Some(Color::new(0.0, 0.4, 1.0, 1.0))
        );
        assert_eq!(clean.library_tag_colors.len(), 1);

        let blue = Color::from_hex("#2563EB").unwrap();
        let rose = Color::from_hex("#DB2777").unwrap();
        assert!(clean.set_tag_color("Study", Some(blue)));
        assert!(!clean.set_tag_color("#study", Some(blue)));
        assert_eq!(clean.tag_color("STUDY"), Some(blue));
        assert!(clean.set_tag_color("study", Some(rose)));
        assert_eq!(clean.tag_color("Study"), Some(rose));
        assert!(clean.set_tag_color("#Study", None));
        assert_eq!(clean.tag_color("study"), None);
        assert!(!clean.set_tag_color("study", None));

        let legacy: UserStudioConfig = serde_json::from_str("{}").expect("legacy json");
        assert!(legacy.library_tag_colors.is_empty());
    }

    #[test]
    fn page_resolution_presets_stay_within_bounds_and_roundtrip_dimensions() {
        for &preset in PageResolutionPreset::ALL {
            let (w, h) = preset.dimensions();
            assert!((64..=8192).contains(&w));
            assert!((64..=8192).contains(&h));
            if preset != PageResolutionPreset::Custom {
                assert_eq!(PageResolutionPreset::from_dimensions(w, h), preset);
                let (pw, ph) = preset.dimensions_with_orientation(PageOrientation::Portrait);
                let (lw, lh) = preset.dimensions_with_orientation(PageOrientation::Landscape);
                assert!(pw <= ph);
                assert!(lw >= lh);
                assert_eq!(PageResolutionPreset::detect(pw, ph).0, preset);
                assert_eq!(PageResolutionPreset::detect(lw, lh).0, preset);
                if preset != PageResolutionPreset::Square {
                    assert_eq!(
                        PageResolutionPreset::detect(pw, ph).1,
                        PageOrientation::Portrait
                    );
                    assert_eq!(
                        PageResolutionPreset::detect(lw, lh).1,
                        PageOrientation::Landscape
                    );
                }
            }
        }
        assert_eq!(
            PageResolutionPreset::from_dimensions(2560, 1440),
            PageResolutionPreset::Custom
        );
        assert_eq!(
            PageResolutionPreset::detect(2560, 1440),
            (PageResolutionPreset::Custom, PageOrientation::Landscape)
        );
    }

    #[test]
    fn document_page_dimensions_and_orientation_helpers_respect_per_page_sizes() {
        let mut doc = Document::new(1200, 1600);
        let idx = doc
            .add_page_with_size(
                Some(1684),
                Some(1190),
                Some(PaperTemplate::Grid),
                Some(PaperColor::PureWhite),
            )
            .expect("second page added");
        assert_eq!(idx, 1);
        assert_eq!(doc.width, 1684);
        assert_eq!(doc.height, 1190);
        assert_eq!(doc.pages[0].width, 1200);
        assert_eq!(doc.pages[0].height, 1600);

        // Resizing page 0 leaves page 1 independent and clamps bounds.
        assert!(doc.set_page_dimensions(0, 16, 20000));
        assert_eq!(doc.pages[0].width, 64);
        assert_eq!(doc.pages[0].height, 8192);
        assert_eq!(doc.pages[1].width, 1684);
        assert_eq!(doc.pages[1].height, 1190);

        // Out-of-bounds page returns false cleanly.
        assert!(!doc.set_page_dimensions(99, 800, 600));

        // Orientation-only apply flips both pages independently.
        assert!(doc.set_all_pages_orientation(PageOrientation::Portrait));
        assert_eq!((doc.pages[0].width, doc.pages[0].height), (64, 8192));
        assert_eq!((doc.pages[1].width, doc.pages[1].height), (1190, 1684));
        assert!(!doc.set_all_pages_orientation(PageOrientation::Portrait));

        // Setting uniform dimensions across all pages updates all sheets.
        assert!(doc.set_all_pages_dimensions(1920, 1080));
        assert_eq!((doc.pages[0].width, doc.pages[0].height), (1920, 1080));
        assert_eq!((doc.pages[1].width, doc.pages[1].height), (1920, 1080));
    }

    #[test]
    fn pencil_pen_and_legacy_4_element_pen_sizes_deserialize_cleanly() {
        let legacy: UserStudioConfig =
            serde_json::from_str(r#"{ "pen_sizes": [1.8, 2.4, 9.0, 18.0] }"#)
                .expect("legacy 4-element pen_sizes should deserialize");
        assert_eq!(
            legacy.pen_sizes,
            [1.8, 2.4, 9.0, 18.0, UserStudioConfig::DEFAULT_PEN_SIZES[4]]
        );

        let pencil = PenSettings::pencil().sanitized();
        assert_eq!(pencil.kind, PenKind::Pencil);
        assert_eq!(pencil.color, Color::from_rgba8(0x6A, 0x6A, 0x6A, 0xFF));
        assert!((pencil.pressure_opacity_min - 0.35).abs() < 1e-5);
        assert_eq!(PaletteTarget::for_pen(PenKind::Pencil), PaletteTarget::Ink);
        assert_eq!(PenPreset::for_kind(PenKind::Pencil).len(), 2);
    }

    #[test]
    fn polygon_shape_fill_and_line_style_sanitize_and_rotate() {
        let poly = GeometricShape {
            kind: ShapeKind::Polygon,
            fill_color: Some(Color::from_rgba8(0x28, 0x66, 0xE8, 64)),
            line_style: ShapeLineStyle::Dashed,
            points: vec![
                Point::new(100.0, 100.0),
                Point::new(220.0, 100.0),
                Point::new(260.0, 180.0),
                Point::new(140.0, 180.0),
            ],
            ..GeometricShape::default()
        }
        .sanitized();
        assert!(poly.is_closed());
        assert_eq!(poly.x1, 100.0);
        assert_eq!(poly.x2, 260.0);
        assert_eq!(poly.y1, 100.0);
        assert_eq!(poly.y2, 180.0);
        assert!(poly.line_style.dash_pattern(4.0).is_some());
        let segs = poly.path_segments();
        assert_eq!(segs.len(), 1);
        assert!(segs[0].1);
        assert_eq!(segs[0].0.len(), 4);

        let mut doc = Document::default();
        doc.shapes.push(Arc::new(poly.clone()));
        assert!(doc.rotate_page_quarter_turns(0, 1));
        let rot = &doc.shapes[0];
        assert_eq!(rot.angle_degrees, 90.0);
        assert_eq!(rot.points.len(), 4);
    }

    #[test]
    fn shape_soft_corner_curve_and_ellipse_paths_are_smooth_and_duplicate_free() {
        assert_eq!(GeometricShape::default().curve, 0.0);
        assert_eq!(GeometricShape::DEFAULT_SOFT_CORNER_CURVE, 6.0);

        for curve in [GeometricShape::DEFAULT_SOFT_CORNER_CURVE, 100.0] {
            let rect = GeometricShape {
                kind: ShapeKind::Rectangle,
                x1: 10.0,
                y1: 20.0,
                x2: 110.0,
                y2: 120.0,
                curve,
                ..GeometricShape::default()
            };
            let segs = rect.path_segments();
            assert_eq!(segs.len(), 1);
            let (pts, closed) = &segs[0];
            assert!(*closed);
            assert!(
                pts.len() >= 32,
                "expected smooth corner curve points, got {}",
                pts.len()
            );
            for pair in pts.windows(2) {
                assert!(pair[0].distance(pair[1]) > 1e-3);
            }
            assert!(pts[0].distance(pts[pts.len() - 1]) > 1e-3);
        }

        let small_ellipse = GeometricShape {
            kind: ShapeKind::Ellipse,
            x1: 0.0,
            y1: 0.0,
            x2: 32.0,
            y2: 16.0,
            ..GeometricShape::default()
        };
        let (ellipse_pts, closed) = &small_ellipse.path_segments()[0];
        assert!(*closed);
        assert!(ellipse_pts.len() >= 48);
    }

    #[test]
    fn open_polygon_keeps_endpoints_unclosed_and_rounds_only_interior_corners() {
        let open_poly = GeometricShape {
            kind: ShapeKind::Polygon,
            open: true,
            curve: GeometricShape::DEFAULT_SOFT_CORNER_CURVE,
            points: vec![
                Point::new(100.0, 260.0),
                Point::new(120.0, 100.0),
                Point::new(260.0, 60.0),
                Point::new(260.0, 240.0),
            ],
            ..GeometricShape::default()
        }
        .sanitized();
        assert!(!open_poly.is_closed());
        assert!(open_poly.open);

        let segs = open_poly.path_segments();
        assert_eq!(segs.len(), 1);
        let (pts, closed) = &segs[0];
        assert!(!closed);
        assert!(pts.len() > 4);
        assert!(pts.first().unwrap().distance(open_poly.points[0]) < 1e-6);
        assert!(pts.last().unwrap().distance(open_poly.points[3]) < 1e-6);
        for pair in pts.windows(2) {
            assert!(pair[0].distance(pair[1]) > 1e-3);
        }

        let sharp = GeometricShape {
            curve: 0.0,
            ..open_poly.clone()
        }
        .sanitized();
        let (sharp_pts, sharp_closed) = &sharp.path_segments()[0];
        assert!(!sharp_closed);
        assert_eq!(sharp_pts, &open_poly.points);

        let converted = GeometricShape {
            kind: ShapeKind::Rectangle,
            ..open_poly
        }
        .sanitized();
        assert!(!converted.open);
        assert!(converted.is_closed());
        assert!(converted.points.is_empty());
    }

    #[test]
    fn rich_text_spans_lists_checkboxes_and_wrapping_work_cleanly() {
        let mut item = TextItem {
            text: "Title line\n[ ] First task".to_string(),
            alignment: TextAlignment::Center,
            ..TextItem::default()
        };
        assert!(item.toggle_span_style(0, 5, TextStyleAttr::Bold));
        assert!(item.toggle_span_style(0, 5, TextStyleAttr::Underline));
        assert!(item.set_span_highlight(0, 5, Some(Color::from_rgba8(0xFF, 0xEE, 0x58, 180))));
        let (b, i, u, hl) = item.style_active_across(0, 5);
        assert!(b && !i && u && hl.is_some());

        let old = item.text.clone();
        item.text = format!("My {old}");
        item.adjust_spans_for_edit(&old, &item.text.clone());
        assert_eq!(item.spans[0].start, 3);
        assert_eq!(item.spans[0].end, 8);

        assert!(item.toggle_checkbox_at_paragraph(1));
        assert!(item.text.ends_with("[x] First task"));

        let wrapped = wrap_styled_text_lines(&item, 400.0, |_| 10.0);
        assert_eq!(wrapped.len(), 2);
        assert_eq!(wrapped[0].list_kind, None);
        assert_eq!(
            wrapped[1].list_kind,
            Some(ListItemKind::Checkbox { checked: true })
        );

        let red = Color::from_rgba8(220, 40, 40, 255);
        assert!(item.set_span_font(0, 5, Some(TextFont::Monospace)));
        assert!(item.set_span_size(0, 5, Some(36.0)));
        assert!(item.set_span_color(0, 5, Some(red)));
        assert_eq!(item.effective_font_across(0, 5), Some(TextFont::Monospace));
        assert_eq!(item.effective_font_across(0, 8), None);
        assert_eq!(item.effective_size_across(0, 5), Some(36.0));
        assert_eq!(item.effective_size_across(0, 8), None);
        assert_eq!(item.effective_color_across(0, 5), Some(red));
        assert_eq!(item.effective_color_across(0, 8), None);

        let custom_wrapped = wrap_styled_text_lines_with(&item, 400.0, |_ch, font, sz| {
            if font == TextFont::Monospace {
                sz * 0.62
            } else {
                sz * 0.5
            }
        });
        assert_eq!(custom_wrapped[0].runs[0].font, Some(TextFont::Monospace));
        assert_eq!(custom_wrapped[0].runs[0].size, Some(36.0));
        assert_eq!(custom_wrapped[0].runs[0].color, Some(red));
    }

    #[test]
    fn style_favorites_and_saved_elements_sanitize_bounds_and_builtins() {
        let builtins = SavedElement::built_ins();
        assert_eq!(builtins.len(), 15);
        for b in &builtins {
            assert!(b.built_in);
            assert!(b.sanitized().is_some());
            assert_eq!(b.images.len(), 1);
            assert_eq!(b.images[0].pixel_width, 320);
            assert_eq!(b.images[0].pixel_height, 320);
            assert!(!b.images[0].png_bytes.is_empty());
        }

        let empty_el = SavedElement {
            name: "Empty".to_string(),
            ..SavedElement::default()
        };
        assert!(empty_el.sanitized().is_none());

        let fav = StyleFavorite {
            id: String::new(),
            kind: PenKind::Pencil,
            color: Color::from_rgba8(0x22, 0x33, 0x44, 100),
            size: 999.0,
        };
        let cfg = UserStudioConfig {
            style_favorites: vec![fav],
            saved_elements: builtins,
            ..UserStudioConfig::default()
        }
        .sanitized();
        assert_eq!(cfg.style_favorites.len(), 1);
        assert_eq!(cfg.style_favorites[0].id, "fav_1");
        assert_eq!(cfg.style_favorites[0].size, 120.0);
        assert!(!cfg.saved_elements[0].built_in);
    }

    #[test]
    fn saved_elements_and_sticker_folders_have_no_count_cap() {
        let points = vec![
            StrokeSample::from_xy_pressure(1.0, 2.0, 0.5),
            StrokeSample::from_xy_pressure(8.0, 12.0, 0.8),
        ];
        let mut folders: Vec<String> = (0..145).map(|i| format!("Collection {i}")).collect();
        folders.push("Parent/Child/Leaf".to_string());
        folders.push("Extra A".to_string());
        folders.push("Extra B".to_string());

        let elements: Vec<SavedElement> = (0..100)
            .map(|i| SavedElement {
                id: if i % 2 == 0 {
                    format!("custom_{i}")
                } else {
                    String::new()
                },
                name: format!("Sticker {i}"),
                width: 40.0,
                height: 32.0,
                folder_path: if i == 0 {
                    Some("parent/child/leaf".to_string())
                } else {
                    Some(format!("collection {i}"))
                },
                strokes: vec![InkStroke::new(
                    StrokeId(1),
                    PenSettings::default(),
                    points.clone(),
                    points.clone(),
                )],
                ..SavedElement::default()
            })
            .collect();

        let cfg = UserStudioConfig {
            saved_elements: elements,
            sticker_folders: folders,
            ..UserStudioConfig::default()
        }
        .sanitized();

        assert_eq!(cfg.saved_elements.len(), 100);
        assert_eq!(cfg.sticker_folders.len(), 150);
        let unique_ids: std::collections::HashSet<&str> =
            cfg.saved_elements.iter().map(|el| el.id.as_str()).collect();
        assert_eq!(unique_ids.len(), 100);
        assert_eq!(
            cfg.saved_elements[0].folder_path.as_deref(),
            Some("Parent/Child/Leaf")
        );
        assert_eq!(
            cfg.saved_elements[99].folder_path.as_deref(),
            Some("Collection 99")
        );
    }

    #[test]
    fn wildcard_colors_and_readonly_builtin_palettes_sanitize_cleanly() {
        let def = UserStudioConfig::default();
        assert_eq!(
            def.wildcard_color(PaletteTarget::Ink),
            UserStudioConfig::default_wildcard_ink()
        );
        assert_eq!(
            def.wildcard_color(PaletteTarget::Highlighter),
            UserStudioConfig::default_wildcard_highlighter()
        );

        let legacy: UserStudioConfig = serde_json::from_str("{}").expect("legacy json");
        assert_eq!(
            legacy.wildcard_ink,
            UserStudioConfig::default_wildcard_ink()
        );
        assert_eq!(
            legacy.wildcard_highlighter,
            UserStudioConfig::default_wildcard_highlighter()
        );

        let mut tampered_classic = ColorPalettePreset::builtin_classic();
        tampered_classic.name = "Hijacked".to_string();
        tampered_classic.ink_colors = vec![Color::BLACK];
        tampered_classic.highlighter_colors = vec![Color::WHITE];

        let mut tampered_pastel = ColorPalettePreset::builtin_pastel();
        tampered_pastel.ink_colors = vec![Color::BLACK];

        let mut tampered_earth = ColorPalettePreset::builtin_earth();
        tampered_earth.highlighter_colors = vec![Color::WHITE];

        let dirty = UserStudioConfig {
            wildcard_ink: Color::new(f32::NAN, 2.0, -1.0, 0.25),
            wildcard_highlighter: Color::new(0.5, f32::INFINITY, 0.25, 0.1),
            palette_presets: vec![tampered_classic, tampered_pastel, tampered_earth],
            ..UserStudioConfig::default()
        };
        let mut clean = dirty.sanitized();
        assert_eq!(clean.wildcard_ink, Color::new(0.0, 1.0, 0.0, 0.25));
        assert_eq!(clean.wildcard_highlighter, Color::new(0.5, 0.0, 0.25, 0.1));
        assert_eq!(clean.palette_presets, ColorPalettePreset::built_ins());

        let blue = Color::from_hex("#2563EB").unwrap();
        let lime = Color::from_hex("#84CC16").unwrap();
        clean.set_wildcard_color(PaletteTarget::Ink, blue.with_alpha(0.3));
        clean.set_wildcard_color(PaletteTarget::Highlighter, lime.with_alpha(0.5));
        assert_eq!(
            clean.wildcard_color(PaletteTarget::Ink),
            blue.with_alpha(0.3)
        );
        assert_eq!(
            clean.wildcard_color(PaletteTarget::Highlighter),
            lime.with_alpha(0.5)
        );
    }

    #[test]
    fn stylus_button_config_defaults_roundtrip_and_sanitizes_eraser_end() {
        let def = StylusButtonConfig::default();
        assert_eq!(def.barrel_button, StylusButtonAction::EraserHold);
        assert_eq!(
            def.secondary_barrel_button,
            StylusButtonAction::PanCanvasHold
        );
        assert_eq!(def.eraser_end, StylusButtonAction::EraserHold);

        let legacy: UserStudioConfig = serde_json::from_str("{}").expect("legacy studio config");
        assert_eq!(legacy.stylus_buttons, def);
        assert!(!legacy.stylus_only_drawing);

        let custom = UserStudioConfig {
            stylus_buttons: StylusButtonConfig {
                barrel_button: StylusButtonAction::Undo,
                secondary_barrel_button: StylusButtonAction::LassoSelectHold,
                eraser_end: StylusButtonAction::HighlighterHold,
            },
            stylus_only_drawing: true,
            ..UserStudioConfig::default()
        };
        let encoded = serde_json::to_string(&custom).expect("serialize stylus config");
        let decoded: UserStudioConfig =
            serde_json::from_str(&encoded).expect("deserialize stylus config");
        assert_eq!(decoded.stylus_buttons, custom.stylus_buttons);
        assert!(decoded.stylus_only_drawing);
        assert!(decoded.sanitized().stylus_only_drawing);

        // Non-hold actions on the inverted eraser end sanitize back to EraserHold.
        let dirty = UserStudioConfig {
            stylus_buttons: StylusButtonConfig {
                barrel_button: StylusButtonAction::Redo,
                secondary_barrel_button: StylusButtonAction::ToggleEraser,
                eraser_end: StylusButtonAction::Undo,
            },
            ..UserStudioConfig::default()
        };
        let clean = dirty.sanitized();
        assert_eq!(clean.stylus_buttons.barrel_button, StylusButtonAction::Redo);
        assert_eq!(
            clean.stylus_buttons.secondary_barrel_button,
            StylusButtonAction::ToggleEraser
        );
        assert_eq!(
            clean.stylus_buttons.eraser_end,
            StylusButtonAction::EraserHold
        );
    }

    #[test]
    fn ui_theme_defaults_to_light_and_preserves_explicit_dark() {
        assert_eq!(UiTheme::default(), UiTheme::Light);
        assert_eq!(UserStudioConfig::default().theme, UiTheme::Light);

        let legacy: UserStudioConfig = serde_json::from_str("{}").expect("legacy studio config");
        assert_eq!(legacy.theme, UiTheme::Light);

        let saved_dark: UserStudioConfig =
            serde_json::from_str(r#"{"theme":"Dark"}"#).expect("saved dark config");
        assert_eq!(saved_dark.theme, UiTheme::Dark);
    }

    #[test]
    fn auto_create_desktop_shortcut_defaults_true_and_roundtrips() {
        let def = UserStudioConfig::default();
        assert!(def.auto_create_desktop_shortcut);

        let legacy: UserStudioConfig = serde_json::from_str("{}").expect("legacy studio config");
        assert!(legacy.auto_create_desktop_shortcut);

        let disabled = UserStudioConfig {
            auto_create_desktop_shortcut: false,
            ..UserStudioConfig::default()
        };
        let encoded = serde_json::to_string(&disabled).expect("serialize studio config");
        let decoded: UserStudioConfig =
            serde_json::from_str(&encoded).expect("deserialize studio config");
        assert!(!decoded.auto_create_desktop_shortcut);
        assert!(!decoded.sanitized().auto_create_desktop_shortcut);
    }

    fn assert_infinite_theme_defaults() {
        let def = UserStudioConfig::default();
        assert!(!def.infinite_theme.enabled);
        assert!((def.infinite_theme.hue_degrees - 0.0).abs() < 1e-6);
        assert!((def.infinite_theme.saturation_percent - 100.0).abs() < 1e-6);
        assert!(def.infinite_theme.custom_color.is_none());
        assert!((def.infinite_theme.tint_intensity - 100.0).abs() < 1e-6);
        assert!(def.infinite_theme.auto_contrast);
        assert!(def.infinite_theme.toolbar_color.is_none());
        assert!(def.infinite_theme.background_color.is_none());
        assert!(def.infinite_theme.icon_color.is_none());
        assert!(def.infinite_theme.button_color.is_none());
        assert!(def.infinite_theme.canvas_color.is_none());
        assert!(def.infinite_theme.is_identity());
        assert!(!def.infinite_theme.is_customized());

        let legacy: UserStudioConfig = serde_json::from_str("{}").expect("legacy studio config");
        assert_eq!(legacy.infinite_theme, InfiniteThemeConfig::default());
        assert!(legacy.infinite_theme.auto_contrast);
        assert!(legacy.infinite_theme.toolbar_color.is_none());
        assert!(legacy.infinite_theme.background_color.is_none());
        assert!(legacy.infinite_theme.icon_color.is_none());
        assert!(legacy.infinite_theme.button_color.is_none());
        assert!(legacy.infinite_theme.canvas_color.is_none());
    }

    fn assert_infinite_theme_sanitization() {
        let hostile = InfiniteThemeConfig {
            enabled: true,
            hue_degrees: f32::NAN,
            saturation_percent: f32::INFINITY,
            custom_color: Some(Color::new(2.0, f32::NAN, -0.5, 0.25)),
            tint_intensity: f32::NAN,
            auto_contrast: false,
            toolbar_color: Some(Color::new(1.5, -0.3, f32::NAN, 0.2)),
            background_color: Some(Color::new(f32::NAN, 1.4, -0.2, 0.3)),
            icon_color: Some(Color::new(-1.0, 2.0, f32::INFINITY, 0.1)),
            button_color: Some(Color::new(0.9, -0.4, f32::INFINITY, 0.2)),
            canvas_color: Some(Color::new(0.25, f32::NAN, 1.8, 0.4)),
        };
        let cleaned = hostile.sanitized();
        assert!(cleaned.enabled);
        assert!((cleaned.hue_degrees - 0.0).abs() < 1e-6);
        assert!((cleaned.saturation_percent - 100.0).abs() < 1e-6);
        assert!((cleaned.tint_intensity - 100.0).abs() < 1e-6);
        assert_eq!(cleaned.custom_color, Some(Color::new(1.0, 0.0, 0.0, 1.0)));
        assert!(!cleaned.auto_contrast);
        assert_eq!(cleaned.toolbar_color, Some(Color::new(1.0, 0.0, 0.0, 1.0)));
        assert_eq!(
            cleaned.background_color,
            Some(Color::new(0.0, 1.0, 0.0, 1.0))
        );
        assert_eq!(cleaned.icon_color, Some(Color::new(0.0, 1.0, 0.0, 1.0)));
        assert_eq!(cleaned.button_color, Some(Color::new(0.9, 0.0, 0.0, 1.0)));
        assert_eq!(cleaned.canvas_color, Some(Color::new(0.25, 0.0, 1.0, 1.0)));
        assert!(!cleaned.is_identity());
        assert!(cleaned.is_customized());

        let clamped = InfiniteThemeConfig {
            enabled: true,
            hue_degrees: 999.0,
            saturation_percent: -50.0,
            custom_color: None,
            tint_intensity: 240.0,
            auto_contrast: true,
            toolbar_color: None,
            background_color: None,
            icon_color: None,
            button_color: None,
            canvas_color: None,
        }
        .sanitized();
        assert!((clamped.hue_degrees - 360.0).abs() < 1e-6);
        assert!((clamped.saturation_percent - 0.0).abs() < 1e-6);
        assert!((clamped.tint_intensity - 100.0).abs() < 1e-6);
        assert!(clamped.is_customized());

        assert_single_color_override_flags();
    }

    fn assert_single_color_override_flags() {
        let toolbar_only = InfiniteThemeConfig {
            enabled: true,
            toolbar_color: Some(Color::from_hex("#2563EB").expect("cobalt toolbar hex")),
            ..InfiniteThemeConfig::default()
        };
        assert!(!toolbar_only.is_identity());
        assert!(toolbar_only.is_customized());

        let background_only = InfiniteThemeConfig {
            enabled: true,
            background_color: Some(Color::from_hex("#FAF5EC").expect("warm cream bg hex")),
            ..InfiniteThemeConfig::default()
        };
        assert!(!background_only.is_identity());
        assert!(background_only.is_customized());

        let button_only = InfiniteThemeConfig {
            enabled: true,
            button_color: Some(Color::from_hex("#CD0909").expect("crimson button hex")),
            ..InfiniteThemeConfig::default()
        };
        assert!(!button_only.is_identity());
        assert!(button_only.is_customized());

        let canvas_only = InfiniteThemeConfig {
            enabled: true,
            canvas_color: Some(Color::from_hex("#14221C").expect("forest canvas hex")),
            ..InfiniteThemeConfig::default()
        };
        assert!(!canvas_only.is_identity());
        assert!(canvas_only.is_customized());
    }

    fn assert_infinite_theme_roundtrip_and_presets() {
        let rose = Color::from_hex("#E11D48").expect("rose hex");
        let tb_navy = Color::from_hex("#1E3A8A").expect("navy toolbar hex");
        let bg_cream = Color::from_hex("#FAF5EC").expect("warm cream hex");
        let icon_indigo = Color::from_hex("#312E81").expect("indigo hex");
        let button_crimson = Color::from_hex("#CD0909").expect("crimson hex");
        let canvas_slate = Color::from_hex("#1E293B").expect("slate hex");
        let custom = UserStudioConfig {
            theme: UiTheme::Light,
            infinite_theme: InfiniteThemeConfig {
                enabled: true,
                hue_degrees: 145.0,
                saturation_percent: 185.0,
                custom_color: Some(rose),
                tint_intensity: 75.0,
                auto_contrast: false,
                toolbar_color: Some(tb_navy),
                background_color: Some(bg_cream),
                icon_color: Some(icon_indigo),
                button_color: Some(button_crimson),
                canvas_color: Some(canvas_slate),
            },
            infinite_theme_presets: vec![InfiniteThemePreset {
                id: "inf_1".to_string(),
                name: "  Sunset   Rose \n ".to_string(),
                base_theme: UiTheme::Light,
                color: Color::new(2.0, 0.25, -0.4, 0.3),
                tint_intensity: 145.0,
                auto_contrast: false,
                toolbar_color: Some(Color::new(1.2, -0.1, 0.5, 0.2)),
                background_color: Some(Color::new(-0.3, 1.2, 0.6, 0.4)),
                icon_color: Some(Color::new(-0.2, 0.5, 1.5, 0.2)),
                button_color: Some(Color::new(0.8, 1.6, -0.2, 0.4)),
                canvas_color: Some(Color::new(1.5, -0.3, 0.4, 0.1)),
            }],
            ..UserStudioConfig::default()
        };
        let encoded = serde_json::to_string(&custom).expect("serialize infinite config");
        let decoded: UserStudioConfig =
            serde_json::from_str(&encoded).expect("deserialize infinite config");
        assert_eq!(decoded.infinite_theme, custom.infinite_theme);
        assert_eq!(decoded.sanitized().infinite_theme, custom.infinite_theme);
        assert!(!decoded.infinite_theme.is_identity());
        let clean_presets = decoded.sanitized().infinite_theme_presets;
        assert_eq!(clean_presets.len(), 1);
        assert_eq!(clean_presets[0].id, "inf_1");
        assert_eq!(clean_presets[0].name, "Sunset   Rose");
        assert_eq!(clean_presets[0].base_theme, UiTheme::Light);
        assert_eq!(clean_presets[0].color, Color::new(1.0, 0.25, 0.0, 1.0));
        assert!((clean_presets[0].tint_intensity - 100.0).abs() < 1e-6);
        assert!(!clean_presets[0].auto_contrast);
        assert_eq!(
            clean_presets[0].toolbar_color,
            Some(Color::new(1.0, 0.0, 0.5, 1.0))
        );
        assert_eq!(
            clean_presets[0].background_color,
            Some(Color::new(0.0, 1.0, 0.6, 1.0))
        );
        assert_eq!(
            clean_presets[0].icon_color,
            Some(Color::new(0.0, 0.5, 1.0, 1.0))
        );
        assert_eq!(
            clean_presets[0].button_color,
            Some(Color::new(0.8, 1.0, 0.0, 1.0))
        );
        assert_eq!(
            clean_presets[0].canvas_color,
            Some(Color::new(1.0, 0.0, 0.4, 1.0))
        );
        let active_cfg = clean_presets[0].to_infinite_config();
        assert!(clean_presets[0].matches_active(UiTheme::Light, active_cfg));
        let mut mismatched_toolbar = active_cfg;
        mismatched_toolbar.toolbar_color = None;
        assert!(!clean_presets[0].matches_active(UiTheme::Light, mismatched_toolbar));
        let mut mismatched_background = active_cfg;
        mismatched_background.background_color = None;
        assert!(!clean_presets[0].matches_active(UiTheme::Light, mismatched_background));
        let mut mismatched_button = active_cfg;
        mismatched_button.button_color = None;
        assert!(!clean_presets[0].matches_active(UiTheme::Light, mismatched_button));
        let mut mismatched_canvas = active_cfg;
        mismatched_canvas.canvas_color = None;
        assert!(!clean_presets[0].matches_active(UiTheme::Light, mismatched_canvas));
    }

    fn assert_legacy_starter_presets_migrate_cleanly() {
        let legacy_json = serde_json::json!({
            "theme": "Dark",
            "infinite_theme": {
                "enabled": true,
                "custom_color": Color::from_rgba8(0x05, 0x96, 0x69, 0xFF),
                "tint_intensity": 60.0,
                "auto_contrast": true,
                "icon_color": Color::from_rgba8(0xD1, 0xFA, 0xE5, 0xFF)
            },
            "infinite_theme_presets": [
                {
                    "id": "starter_ocean_dusk",
                    "name": "Ocean Dusk",
                    "base_theme": "Dark",
                    "color": Color::from_rgba8(0x24, 0x5F, 0x7C, 0xFF),
                    "tint_intensity": 55.0
                },
                {
                    "id": "starter_midnight_violet",
                    "name": "Midnight Violet",
                    "base_theme": "Dark",
                    "color": Color::from_rgba8(0x7C, 0x3A, 0xED, 0xFF),
                    "tint_intensity": 75.0
                },
                {
                    "id": "starter_forest_study",
                    "name": "Forest Study",
                    "base_theme": "Dark",
                    "color": Color::from_rgba8(0x05, 0x96, 0x69, 0xFF),
                    "tint_intensity": 60.0
                },
                {
                    "id": "user_custom_1",
                    "name": "My Studio",
                    "base_theme": "Light",
                    "color": Color::from_rgba8(0x0E, 0xA5, 0xE9, 0xFF),
                    "tint_intensity": 65.0
                }
            ]
        })
        .to_string();

        let decoded: UserStudioConfig =
            serde_json::from_str(&legacy_json).expect("deserialize legacy prefs");
        assert_eq!(decoded.infinite_starter_presets_rev, 0);

        let migrated = decoded.sanitized();
        assert_eq!(
            migrated.infinite_starter_presets_rev,
            INFINITE_PRESETS_MIGRATION_REV
        );
        let names: Vec<&str> = migrated
            .infinite_theme_presets
            .iter()
            .map(|p| p.name.as_str())
            .collect();
        assert_eq!(names, vec!["My Studio"]);
        assert!(migrated.infinite_theme.enabled);

        assert_builtin_and_starter_presets();
    }

    fn assert_builtin_and_starter_presets() {
        assert_builtin_presets();
        assert_starter_presets_uniform();
    }

    fn assert_builtin_presets() {
        // The default Light and Dark presets use the exact same unified variables as Starter
        // and custom presets, with full 100% tint intensity (no 0% tint special cases).
        let builtin_light = builtin_light_theme_preset();
        let builtin_dark = builtin_dark_theme_preset();
        assert_eq!(builtin_light.base_theme, UiTheme::Light);
        assert_eq!(builtin_dark.base_theme, UiTheme::Dark);
        for builtin in [&builtin_light, &builtin_dark] {
            assert!((builtin.tint_intensity - 100.0).abs() < 1e-6);
            assert!(builtin.toolbar_color.is_some());
            assert!(builtin.background_color.is_some());
            assert!(builtin.button_color.is_some());
            assert!(builtin.canvas_color.is_some());
            assert!(builtin.auto_contrast);
        }
    }

    fn assert_starter_presets_uniform() {
        let starters = starter_infinite_theme_presets();
        let starter_names: Vec<&str> = starters.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(
            starter_names,
            vec![
                "Asuka",
                "Orange Dark",
                "Discord Dark",
                "Spotify Dark",
                "Nord",
                "Dracula",
                "Solarized Light",
                "Notion Light",
                "Sakura Mist",
                "Honey Latte",
                "Sage Mint",
                "Lilac Cloud",
                "Amber Citrus",
                "Emerald Pop",
                "Solar Cobalt",
                "Magenta Pop",
                "Synthwave",
                "Sunset Ember",
                "Lagoon Teal",
                "Cyber Lime",
            ]
        );
        let mut seen_ids = std::collections::HashSet::new();
        for (idx, starter) in starters.iter().enumerate() {
            assert!(
                seen_ids.insert(starter.id.as_str()),
                "duplicate starter preset id `{}`",
                starter.id
            );
            assert!(
                !REMOVED_STARTER_INFINITE_PRESET_IDS.contains(&starter.id.as_str()),
                "starter preset id `{}` collides with removed legacy id",
                starter.id
            );
            assert!(
                (starter.tint_intensity - 100.0).abs() < 1e-6,
                "starter preset `{}` should use unified 100% tint intensity",
                starter.name
            );
            if idx < 8 {
                assert!(starter.toolbar_color.is_some());
                assert!(starter.background_color.is_some());
            } else if idx < 16 {
                assert!(starter.toolbar_color.is_none());
                assert!(starter.button_color.is_some());
                assert!(starter.canvas_color.is_some());
            } else {
                assert!(starter.toolbar_color.is_some());
                assert!(starter.button_color.is_some());
                assert!(starter.canvas_color.is_some());
            }
            assert!(starter.auto_contrast);
            assert!(is_starter_infinite_preset_id(&starter.id));
        }
        assert_onboarding_preset_fields();
    }

    fn assert_onboarding_preset_fields() {
        let onboard = onboarding_infinite_theme_preset();
        assert_eq!(onboard.id, BUILTIN_INFINITE_LIGHT_PINK_ID);
        assert_eq!(onboard.name, "Asuka");
        assert_eq!(onboard.base_theme, UiTheme::Light);
        assert_eq!(onboard.color.to_hex(), "#FFFFFF");
        assert_eq!(
            onboard.icon_color.map(Color::to_hex).as_deref(),
            Some("#CD0909")
        );
        assert_eq!(
            onboard.canvas_color.map(Color::to_hex).as_deref(),
            Some("#CD0909")
        );
    }

    #[test]
    fn infinite_theme_defaults_sanitizes_hostile_values_and_roundtrips() {
        assert_infinite_theme_defaults();
        assert_infinite_theme_sanitization();
        assert_infinite_theme_roundtrip_and_presets();
        assert_legacy_starter_presets_migrate_cleanly();
    }

    #[test]
    fn layer_ordering_ranks_interleaved_elements_and_keeps_highlighters_below_foreground() {
        let mut doc = Document::new(800, 1000);
        // Legacy elements (z_order == 0) always follow legacy order: Image -> HL -> Ink -> Text -> Shape.
        doc.shapes.push(Arc::new(GeometricShape {
            kind: ShapeKind::Rectangle,
            x1: 10.0,
            y1: 10.0,
            x2: 100.0,
            y2: 100.0,
            z_order: 0,
            ..GeometricShape::default()
        }));
        doc.texts.push(Arc::new(TextItem {
            text: "Legacy".into(),
            z_order: 0,
            ..TextItem::default()
        }));
        let legacy_ink = InkStroke::new(
            StrokeId(1),
            PenSettings::ball_pen(),
            vec![StrokeSample::from_xy_pressure(20.0, 20.0, 0.5)],
            vec![StrokeSample::from_xy_pressure(40.0, 40.0, 0.5)],
        );
        doc.strokes.push(Arc::new(legacy_ink));
        assert_eq!(
            doc.page_paint_steps(),
            vec![
                PagePaintStep::InkRun(vec![0]),
                PagePaintStep::Text(0),
                PagePaintStep::Shape(0),
            ]
        );

        // Explicit creation order interleaves Ink, Shape, and Text while pinning highlighters to Band 1.
        let mut ordered = Document::new(800, 1000);
        let png = vec![137, 80, 78, 71, 13, 10, 26, 10];
        ordered.images.push(Arc::new(PageImage {
            png_bytes: Arc::new(png),
            z_order: 10,
            ..PageImage::default()
        }));
        ordered.shapes.push(Arc::new(GeometricShape {
            kind: ShapeKind::Rectangle,
            x1: 20.0,
            y1: 20.0,
            x2: 120.0,
            y2: 120.0,
            z_order: 1,
            ..GeometricShape::default()
        }));
        let s_ink_1 = InkStroke::new(
            StrokeId(1),
            PenSettings::fountain_pen(),
            vec![StrokeSample::from_xy_pressure(20.0, 20.0, 0.7)],
            vec![StrokeSample::from_xy_pressure(60.0, 60.0, 0.7)],
        )
        .with_z_order(2);
        ordered.strokes.push(Arc::new(s_ink_1));
        ordered.texts.push(Arc::new(TextItem {
            text: "Middle".into(),
            z_order: 3,
            ..TextItem::default()
        }));
        let s_ink_2 = InkStroke::new(
            StrokeId(2),
            PenSettings::ball_pen(),
            vec![StrokeSample::from_xy_pressure(30.0, 30.0, 0.7)],
            vec![StrokeSample::from_xy_pressure(80.0, 80.0, 0.7)],
        )
        .with_z_order(4);
        ordered.strokes.push(Arc::new(s_ink_2));
        // Highlighter drawn LAST (`z_order = 99`) still paints above images and behind ink/shapes/text.
        let hl_pen = PenSettings {
            kind: PenKind::Highlighter,
            ..PenSettings::default()
        };
        let s_hl = InkStroke::new(
            StrokeId(3),
            hl_pen,
            vec![StrokeSample::from_xy_pressure(20.0, 40.0, 0.7)],
            vec![StrokeSample::from_xy_pressure(100.0, 40.0, 0.7)],
        )
        .with_z_order(99);
        ordered.strokes.push(Arc::new(s_hl));

        assert_eq!(
            ordered.page_paint_steps(),
            vec![
                PagePaintStep::Images(vec![0]),
                PagePaintStep::Highlighters(vec![2]),
                PagePaintStep::Shape(0),
                PagePaintStep::InkRun(vec![0]),
                PagePaintStep::Text(0),
                PagePaintStep::InkRun(vec![1]),
            ]
        );
    }

    #[test]
    fn highlighter_shapes_interleave_in_highlighter_band_below_foreground_elements() {
        let mut page = Document::new(800, 1000);
        page.images.push(Arc::new(PageImage {
            x: 10.0,
            y: 10.0,
            width: 80.0,
            height: 80.0,
            z_order: 10,
            ..PageImage::default()
        }));
        // Non-highlighter foreground shape (`z = 5`).
        page.shapes.push(Arc::new(GeometricShape {
            kind: ShapeKind::Rectangle,
            x1: 20.0,
            y1: 20.0,
            x2: 120.0,
            y2: 80.0,
            z_order: 5,
            ..GeometricShape::default()
        }));
        // Foreground ink stroke (`z = 6`).
        let s_ink = InkStroke::new(
            StrokeId(1),
            PenSettings::fountain_pen(),
            vec![StrokeSample::from_xy_pressure(20.0, 50.0, 0.7)],
            vec![StrokeSample::from_xy_pressure(180.0, 50.0, 0.7)],
        )
        .with_z_order(6);
        page.strokes.push(Arc::new(s_ink));
        // Highlighter freehand stroke (`z = 15`).
        let s_hl = InkStroke::new(
            StrokeId(2),
            PenSettings::highlighter(),
            vec![StrokeSample::from_xy_pressure(20.0, 120.0, 0.7)],
            vec![StrokeSample::from_xy_pressure(180.0, 120.0, 0.7)],
        )
        .with_z_order(15);
        page.strokes.push(Arc::new(s_hl));
        // Highlighter Open Polygon shape drawn LAST (`z = 99`) -> stays in Band 1 after `s_hl`,
        // strictly BEFORE foreground Text (`z = 2`), Shape (`z = 5`), and Ink (`z = 6`).
        page.shapes.push(Arc::new(GeometricShape {
            kind: ShapeKind::Polygon,
            open: true,
            points: vec![
                Point::new(30.0, 50.0),
                Point::new(110.0, 50.0),
                Point::new(160.0, 90.0),
            ],
            is_highlighter: true,
            z_order: 99,
            ..GeometricShape::default()
        }));
        page.texts.push(Arc::new(TextItem {
            text: "fg text".to_string(),
            x: 30.0,
            y: 30.0,
            size: 16.0,
            z_order: 2,
            ..TextItem::default()
        }));

        assert_eq!(
            page.page_paint_steps(),
            vec![
                PagePaintStep::Images(vec![0]),
                PagePaintStep::Highlighters(vec![1]),
                PagePaintStep::HighlighterShape(1),
                PagePaintStep::Text(0),
                PagePaintStep::Shape(0),
                PagePaintStep::InkRun(vec![0]),
            ]
        );
    }

    #[test]
    fn text_max_page_width_handles_offpage_positions_cleanly() {
        assert_eq!(text_max_page_width(800, 750.0), 42.0);
        assert_eq!(text_max_page_width(800, -120.0), 792.0);
        assert_eq!(text_max_page_width(800, 920.0), 360.0);
    }

    #[test]
    fn format_alpha_version_normalizes_bare_and_prerelease_tags() {
        assert_eq!(format_alpha_version("0.5.1"), "v0.5.1-alpha");
        assert_eq!(format_alpha_version("v0.5.1"), "v0.5.1-alpha");
        assert_eq!(format_alpha_version("0.5.2-alpha"), "v0.5.2-alpha");
        assert_eq!(format_alpha_version("V0.6.0-rc.1"), "v0.6.0-rc.1");
        assert_eq!(format_alpha_version(""), "v0.0.0-alpha");
    }

    #[test]
    fn release_stage_and_format_cover_alpha_beta_stable_and_prereleases() {
        assert_eq!(release_stage("0.9.6"), ReleaseStage::Alpha);
        assert_eq!(format_release_version("0.9.6"), "v0.9.6-alpha");

        assert_eq!(release_stage("0.10.0"), ReleaseStage::Alpha);
        assert_eq!(format_release_version("v0.10.0"), "v0.10.0-alpha");
        assert_eq!(release_stage("0.11.0"), ReleaseStage::Beta);
        assert_eq!(format_release_version("v0.11.0"), "v0.11.0-beta");
        assert_eq!(release_stage("0.99.4"), ReleaseStage::Beta);
        assert_eq!(format_release_version("0.99.4"), "v0.99.4-beta");

        assert_eq!(release_stage("1.0.0"), ReleaseStage::Stable);
        assert_eq!(format_release_version("1.0.0"), "v1.0.0");
        assert_eq!(release_stage("v2.1.3"), ReleaseStage::Stable);
        assert_eq!(format_release_version("V2.1.3"), "v2.1.3");

        assert_eq!(release_stage("0.10.0-rc.1"), ReleaseStage::Alpha);
        assert_eq!(format_release_version("0.10.0-rc.1"), "v0.10.0-rc.1");
        assert_eq!(release_stage("1.0.0-rc.1"), ReleaseStage::Beta);
        assert_eq!(format_release_version("1.0.0-rc.1"), "v1.0.0-rc.1");
        assert_eq!(release_stage("0.10.0-alpha.1"), ReleaseStage::Alpha);
        assert_eq!(format_release_version("0.10.0-alpha.1"), "v0.10.0-alpha.1");
        assert_eq!(release_stage("0.9.6-beta.1"), ReleaseStage::Beta);
        assert_eq!(format_release_version("0.9.6-beta.1"), "v0.9.6-beta.1");
        assert_eq!(
            format_release_version("0.10.0+build.5"),
            "v0.10.0-alpha+build.5"
        );
        assert_eq!(release_stage("not-a-semver"), ReleaseStage::Alpha);
    }

    #[test]
    fn dev_prerelease_and_header_stage_badge_labels_match_version() {
        assert!(!is_dev_prerelease("0.9.6"));
        assert!(!is_dev_prerelease("0.10.0"));
        assert!(!is_dev_prerelease("1.0.0"));
        assert!(!is_dev_prerelease("0.10.0+build.5"));
        assert!(is_dev_prerelease("0.10.0-rc.2"));
        assert!(is_dev_prerelease("v0.10.1-dev"));

        assert_eq!(header_stage_badge_label("0.9.6", false), Some("ALPHA"));
        assert_eq!(header_stage_badge_label("0.10.0", false), Some("ALPHA"));
        assert_eq!(header_stage_badge_label("0.11.0", false), Some("BETA"));
        assert_eq!(header_stage_badge_label("1.0.0", false), None);
        assert_eq!(
            header_stage_badge_label("0.10.0-rc.2", false),
            Some("DEV PREVIEW")
        );
        assert_eq!(header_stage_badge_label("0.10.0-rc.2", true), Some("DEV"));
        assert!(header_stage_badge_tooltip("0.10.0-rc.2").contains("not a public release"));
    }

    #[test]
    fn draw_and_hold_and_snap_config_defaults_roundtrip_and_clamp() {
        let legacy: UserStudioConfig = serde_json::from_str("{}").expect("legacy studio config");
        assert!(legacy.draw_and_hold_enabled);
        assert_eq!(
            legacy.draw_and_hold_delay_ms,
            UserStudioConfig::DEFAULT_DRAW_AND_HOLD_DELAY_MS
        );
        assert_eq!(legacy.draw_and_hold_delay_ms, 350);
        assert!(legacy.snap_to_grid);
        assert!(legacy.snap_to_alignment_guides);
        assert!(!legacy.lock_proportions_on_resize);

        let custom = UserStudioConfig {
            draw_and_hold_enabled: false,
            draw_and_hold_delay_ms: 1450,
            snap_to_grid: false,
            snap_to_alignment_guides: false,
            lock_proportions_on_resize: true,
            ..UserStudioConfig::default()
        };
        let encoded = serde_json::to_string(&custom).expect("serialize studio config");
        let decoded: UserStudioConfig =
            serde_json::from_str(&encoded).expect("deserialize studio config");
        assert!(!decoded.draw_and_hold_enabled);
        assert_eq!(decoded.draw_and_hold_delay_ms, 1450);
        assert!(!decoded.snap_to_grid);
        assert!(!decoded.snap_to_alignment_guides);
        assert!(decoded.lock_proportions_on_resize);
        assert!(!decoded.sanitized().snap_to_grid);
        assert!(!decoded.sanitized().snap_to_alignment_guides);
        assert!(decoded.sanitized().lock_proportions_on_resize);

        let low_clamped = UserStudioConfig {
            draw_and_hold_delay_ms: 25,
            ..UserStudioConfig::default()
        }
        .sanitized();
        assert_eq!(
            low_clamped.draw_and_hold_delay_ms,
            UserStudioConfig::MIN_DRAW_AND_HOLD_DELAY_MS
        );

        let high_clamped = UserStudioConfig {
            draw_and_hold_delay_ms: 9999,
            ..UserStudioConfig::default()
        }
        .sanitized();
        assert_eq!(
            high_clamped.draw_and_hold_delay_ms,
            UserStudioConfig::MAX_DRAW_AND_HOLD_DELAY_MS
        );
    }

    #[test]
    fn scribble_to_erase_defaults_true_and_roundtrips() {
        let legacy: UserStudioConfig = serde_json::from_str("{}").expect("legacy studio config");
        assert!(legacy.scribble_to_erase_enabled);

        let custom = UserStudioConfig {
            scribble_to_erase_enabled: false,
            ..UserStudioConfig::default()
        };
        let encoded = serde_json::to_string(&custom).expect("serialize studio config");
        let decoded: UserStudioConfig =
            serde_json::from_str(&encoded).expect("deserialize studio config");
        assert!(!decoded.scribble_to_erase_enabled);
        assert!(!decoded.sanitized().scribble_to_erase_enabled);
    }

    #[test]
    fn pressure_sensitivity_defaults_true_and_roundtrips() {
        let legacy: UserStudioConfig = serde_json::from_str("{}").expect("legacy studio config");
        assert!(legacy.pressure_sensitivity_enabled);

        let custom = UserStudioConfig {
            pressure_sensitivity_enabled: false,
            ..UserStudioConfig::default()
        };
        let encoded = serde_json::to_string(&custom).expect("serialize studio config");
        let decoded: UserStudioConfig =
            serde_json::from_str(&encoded).expect("deserialize studio config");
        assert!(!decoded.pressure_sensitivity_enabled);
        assert!(!decoded.sanitized().pressure_sensitivity_enabled);
    }

    #[test]
    fn pen_pointer_style_and_hide_while_writing_default_and_roundtrip() {
        let legacy: UserStudioConfig = serde_json::from_str("{}").expect("legacy studio config");
        assert_eq!(legacy.pen_pointer_style, PenPointerStyle::NibRing);
        assert!((legacy.pen_pointer_scale - 1.0).abs() < 1e-6);
        assert!(!legacy.hide_pointer_while_writing);

        assert!((UserStudioConfig::sanitize_pen_pointer_scale(f32::NAN) - 1.0).abs() < 1e-6);
        assert!((UserStudioConfig::sanitize_pen_pointer_scale(f32::INFINITY) - 1.0).abs() < 1e-6);
        assert!((UserStudioConfig::sanitize_pen_pointer_scale(0.1) - 0.5).abs() < 1e-6);
        assert!((UserStudioConfig::sanitize_pen_pointer_scale(5.0) - 2.5).abs() < 1e-6);
        assert!((UserStudioConfig::sanitize_pen_pointer_scale(1.63) - 1.65).abs() < 1e-6);

        for &style in PenPointerStyle::CUSTOM_STYLES {
            assert!(style.uses_custom_canvas_pointer());
        }
        assert!(!PenPointerStyle::None.uses_custom_canvas_pointer());

        for &style in PenPointerStyle::ALL {
            let custom = UserStudioConfig {
                pen_pointer_style: style,
                pen_pointer_scale: 1.65,
                hide_pointer_while_writing: true,
                ..UserStudioConfig::default()
            };
            let encoded = serde_json::to_string(&custom).expect("serialize studio config");
            let decoded: UserStudioConfig =
                serde_json::from_str(&encoded).expect("deserialize studio config");
            assert_eq!(decoded.pen_pointer_style, style);
            assert!((decoded.pen_pointer_scale - 1.65).abs() < 1e-6);
            assert!(decoded.hide_pointer_while_writing);
            let sanitized = decoded.sanitized();
            assert_eq!(sanitized.pen_pointer_style, style);
            assert!((sanitized.pen_pointer_scale - 1.65).abs() < 1e-6);
            assert!(sanitized.hide_pointer_while_writing);
        }
    }

    #[test]
    fn toolbar_position_defaults_top_and_roundtrips() {
        let def = UserStudioConfig::default();
        assert_eq!(def.toolbar_position, ToolbarPosition::Top);
        assert!(ToolbarPosition::Top.is_horizontal());
        assert!(ToolbarPosition::Bottom.is_horizontal());
        assert!(ToolbarPosition::Left.is_vertical());
        assert!(ToolbarPosition::Right.is_vertical());

        let legacy: UserStudioConfig = serde_json::from_str("{}").expect("legacy studio config");
        assert_eq!(legacy.toolbar_position, ToolbarPosition::Top);

        for &pos in ToolbarPosition::ALL {
            let cfg = UserStudioConfig {
                toolbar_position: pos,
                ..UserStudioConfig::default()
            };
            let encoded = serde_json::to_string(&cfg).expect("serialize studio config");
            let decoded: UserStudioConfig =
                serde_json::from_str(&encoded).expect("deserialize studio config");
            assert_eq!(decoded.toolbar_position, pos);
            assert_eq!(decoded.sanitized().toolbar_position, pos);
        }

        assert!(!def.has_explicit_toolbar_position());
        assert!(!legacy.has_explicit_toolbar_position());
        let legacy_left: UserStudioConfig =
            serde_json::from_str(r#"{"toolbar_position":"Left"}"#).expect("legacy left config");
        assert!(legacy_left.has_explicit_toolbar_position());
        let explicit_top = UserStudioConfig {
            toolbar_position: ToolbarPosition::Top,
            toolbar_position_customized: true,
            ..UserStudioConfig::default()
        };
        assert!(explicit_top.has_explicit_toolbar_position());
        let encoded_top = serde_json::to_string(&explicit_top).expect("serialize explicit top");
        let decoded_top: UserStudioConfig =
            serde_json::from_str(&encoded_top).expect("deserialize explicit top");
        assert!(decoded_top.toolbar_position_customized);
        assert!(decoded_top.has_explicit_toolbar_position());
    }

    #[test]
    fn dock_presets_pinned_defaults_false_and_roundtrips() {
        let def = UserStudioConfig::default();
        assert!(!def.dock_presets_pinned);

        let legacy: UserStudioConfig = serde_json::from_str("{}").expect("legacy studio config");
        assert!(!legacy.dock_presets_pinned);

        let pinned = UserStudioConfig {
            dock_presets_pinned: true,
            ..UserStudioConfig::default()
        };
        let encoded = serde_json::to_string(&pinned).expect("serialize pinned config");
        let decoded: UserStudioConfig =
            serde_json::from_str(&encoded).expect("deserialize pinned config");
        assert!(decoded.dock_presets_pinned);
        assert!(decoded.sanitized().dock_presets_pinned);
    }

    #[test]
    fn toolbar_auto_hide_defaults_false_and_roundtrips() {
        let def = UserStudioConfig::default();
        assert!(!def.toolbar_auto_hide);

        let legacy: UserStudioConfig = serde_json::from_str("{}").expect("legacy studio config");
        assert!(!legacy.toolbar_auto_hide);

        let enabled = UserStudioConfig {
            toolbar_auto_hide: true,
            ..UserStudioConfig::default()
        };
        let encoded = serde_json::to_string(&enabled).expect("serialize auto-hide config");
        let decoded: UserStudioConfig =
            serde_json::from_str(&encoded).expect("deserialize auto-hide config");
        assert!(decoded.toolbar_auto_hide);
        assert!(decoded.sanitized().toolbar_auto_hide);
    }

    #[test]
    fn strip_pdf_extension_handles_ascii_and_multibyte_boundaries_without_panicking() {
        assert_eq!(strip_pdf_extension("notes.pdf"), "notes");
        assert_eq!(strip_pdf_extension("NOTES.PDF"), "NOTES");
        assert_eq!(strip_pdf_extension("  report.PdF  "), "report");
        assert_eq!(strip_pdf_extension(".pdf"), "");
        assert_eq!(strip_pdf_extension(""), "");
        assert_eq!(strip_pdf_extension("a"), "a");
        // Byte offsets `len - 4` sit inside multi-byte UTF-8 characters (`ç`, `本`, `😀`).
        assert_eq!(strip_pdf_extension("anotação"), "anotação");
        assert_eq!(strip_pdf_extension("日本語"), "日本語");
        assert_eq!(strip_pdf_extension("a😀b"), "a😀b");
        assert_eq!(strip_pdf_extension("anotação.PDF"), "anotação");
    }

    #[test]
    fn show_sticker_names_defaults_true_and_roundtrips() {
        let def = UserStudioConfig::default();
        assert!(def.show_sticker_names);

        let legacy: UserStudioConfig = serde_json::from_str("{}").expect("legacy studio config");
        assert!(legacy.show_sticker_names);

        let hidden = UserStudioConfig {
            show_sticker_names: false,
            ..UserStudioConfig::default()
        };
        let encoded = serde_json::to_string(&hidden).expect("serialize hidden names config");
        let decoded: UserStudioConfig =
            serde_json::from_str(&encoded).expect("deserialize hidden names config");
        assert!(!decoded.show_sticker_names);
        assert!(!decoded.sanitized().show_sticker_names);
    }

    #[test]
    fn paper_template_geometry_handles_tiny_custom_page_sizes_without_panicking() {
        for &template in PaperTemplate::ALL {
            for (w, h) in [(64, 64), (120, 120), (200, 140), (140, 200)] {
                let geom = paper_template_geometry(w, h, template);
                for line in geom.lines {
                    assert!(line.x1.is_finite() && line.y1.is_finite());
                    assert!(line.x2.is_finite() && line.y2.is_finite());
                }
            }
        }
    }

    #[test]
    fn canvas_page_mode_defaults_to_infinite_flow_and_roundtrips() {
        assert_eq!(CanvasPageMode::default(), CanvasPageMode::InfiniteFlow);
        assert_eq!(CanvasPageMode::InfiniteFlow.label(), "Infinite Flow");
        assert_eq!(CanvasPageMode::Blueprint.label(), "Blueprint");

        let legacy: UserStudioConfig = serde_json::from_str("{}").expect("legacy studio config");
        assert_eq!(legacy.canvas_page_mode, CanvasPageMode::InfiniteFlow);

        for mode in [CanvasPageMode::InfiniteFlow, CanvasPageMode::Blueprint] {
            let cfg = UserStudioConfig {
                canvas_page_mode: mode,
                ..UserStudioConfig::default()
            };
            let encoded = serde_json::to_string(&cfg).expect("serialize canvas page mode");
            let decoded: UserStudioConfig =
                serde_json::from_str(&encoded).expect("deserialize canvas page mode");
            assert_eq!(decoded.canvas_page_mode, mode);
            assert_eq!(decoded.sanitized().canvas_page_mode, mode);
        }
    }

    #[test]
    fn hidden_toolbar_tools_enforce_select_and_one_pen_and_roundtrip() {
        let def = UserStudioConfig::default();
        assert!(def.hidden_toolbar_tools.is_empty());
        assert!(def.is_toolbar_tool_visible(ToolbarTool::Select));
        assert!(!def.can_hide_toolbar_tool(ToolbarTool::Select));
        assert_eq!(def.visible_pen_count(), ToolbarTool::PENS.len());

        // Legacy payloads omit the field and keep every tool visible.
        let legacy: UserStudioConfig = serde_json::from_str("{}").expect("legacy studio config");
        assert!(legacy.hidden_toolbar_tools.is_empty());

        // Roundtrip valid subset in canonical order, skipping duplicates and Select.
        let cfg = UserStudioConfig {
            hidden_toolbar_tools: vec![
                ToolbarTool::Stickers,
                ToolbarTool::Select,
                ToolbarTool::Eraser,
                ToolbarTool::Eraser,
                ToolbarTool::BallPen,
            ],
            ..UserStudioConfig::default()
        };
        let clean = cfg.sanitized();
        assert_eq!(
            clean.hidden_toolbar_tools,
            vec![
                ToolbarTool::BallPen,
                ToolbarTool::Eraser,
                ToolbarTool::Stickers
            ]
        );
        let encoded = serde_json::to_string(&clean).expect("serialize hidden toolbar tools");
        let decoded: UserStudioConfig =
            serde_json::from_str(&encoded).expect("deserialize hidden toolbar tools");
        assert_eq!(decoded.hidden_toolbar_tools, clean.hidden_toolbar_tools);

        // Hiding all five pens keeps FountainPen visible as the fallback.
        let all_pens_hidden = sanitize_hidden_toolbar_tools(ToolbarTool::PENS);
        assert!(!all_pens_hidden.contains(&ToolbarTool::FountainPen));
        assert_eq!(all_pens_hidden.len(), ToolbarTool::PENS.len() - 1);

        let one_pen_left = UserStudioConfig {
            hidden_toolbar_tools: all_pens_hidden,
            ..UserStudioConfig::default()
        };
        assert_eq!(one_pen_left.visible_pen_count(), 1);
        assert!(one_pen_left.is_toolbar_tool_visible(ToolbarTool::FountainPen));
        assert!(!one_pen_left.can_hide_toolbar_tool(ToolbarTool::FountainPen));
        assert!(one_pen_left.can_hide_toolbar_tool(ToolbarTool::Eraser));

        // Unknown future tool strings are ignored without failing config decode.
        let future_json = r#"{"hidden_toolbar_tools":["FutureTool","Ruler","Select","Ruler"]}"#;
        let future_cfg: UserStudioConfig =
            serde_json::from_str(future_json).expect("decode with unknown future tool");
        assert_eq!(future_cfg.hidden_toolbar_tools, vec![ToolbarTool::Ruler]);

        // Corrupt non-array values return an explicit error instead of silently resetting.
        let corrupt = serde_json::from_str::<UserStudioConfig>(r#"{"hidden_toolbar_tools":42}"#);
        assert!(corrupt.is_err());

        // Default empty list is omitted on serialization.
        let def_json = serde_json::to_string(&def).expect("serialize default config");
        assert!(!def_json.contains("hidden_toolbar_tools"));
        assert!(!def_json.contains("enabled_optional_toolbar_tools"));
    }

    #[test]
    fn quick_shapes_is_disabled_by_default_and_roundtrips() {
        let def = UserStudioConfig::default();
        assert!(def.enabled_optional_toolbar_tools.is_empty());
        assert_eq!(ToolbarTool::QUICK_SHAPES.len(), 6);
        for &tool in ToolbarTool::QUICK_SHAPES {
            assert!(tool.is_quick_shape());
            assert!(tool.is_default_hidden());
            assert!(!tool.is_primary());
            assert!(!tool.is_accessory());
            let kind = tool.shape_kind().expect("quick shape maps to ShapeKind");
            assert_eq!(ToolbarTool::from_shape_kind(kind), tool);
            assert!(!def.is_toolbar_tool_visible(tool));
            assert!(!def.can_hide_toolbar_tool(tool));
            assert!(!def.hidden_toolbar_tools_ordered().contains(&tool));
        }
        assert_eq!(def.ordered_quick_shapes(), ToolbarTool::QUICK_SHAPES);
        assert_eq!(
            ToolbarTool::from_serialized_name("ShapeRectangle"),
            Some(ToolbarTool::ShapeRectangle)
        );
        assert_eq!(
            ToolbarTool::from_serialized_name("ShapeTriangle"),
            Some(ToolbarTool::ShapeTriangle)
        );
        assert_eq!(ToolbarTool::from_serialized_name("QuickShapes"), None);
    }

    #[test]
    fn quick_shapes_legacy_decode_and_ordering_roundtrip() {
        // Legacy configs omit the field and keep every quick shape disabled.
        let legacy: UserStudioConfig = serde_json::from_str("{}").expect("legacy config");
        assert!(legacy.enabled_optional_toolbar_tools.is_empty());
        assert!(
            ToolbarTool::QUICK_SHAPES
                .iter()
                .all(|&tool| !legacy.is_toolbar_tool_visible(tool))
        );

        // Passing quick shapes in hidden_toolbar_tools is safely ignored during sanitization/decode.
        let ignored_hidden: UserStudioConfig = serde_json::from_str(
            r#"{"hidden_toolbar_tools":["ShapeRectangle","ShapeTriangle","Ruler"]}"#,
        )
        .expect("decode hidden with optional tools");
        assert_eq!(
            ignored_hidden.hidden_toolbar_tools,
            vec![ToolbarTool::Ruler]
        );
        assert!(!ignored_hidden.is_toolbar_tool_visible(ToolbarTool::ShapeRectangle));
        assert!(!ignored_hidden.is_toolbar_tool_visible(ToolbarTool::ShapeTriangle));

        // Enabling a subset persists and restores cleanly while rejecting non-optional entries.
        let cfg = UserStudioConfig {
            enabled_optional_toolbar_tools: vec![
                ToolbarTool::Ruler,
                ToolbarTool::ShapeTriangle,
                ToolbarTool::ShapeRectangle,
                ToolbarTool::ShapeRectangle,
            ],
            toolbar_tool_order: sanitize_toolbar_tool_order(&[
                ToolbarTool::Select,
                ToolbarTool::ShapeTriangle,
                ToolbarTool::ShapeRectangle,
            ]),
            ..UserStudioConfig::default()
        };
        let clean = cfg.sanitized();
        assert_eq!(
            clean.enabled_optional_toolbar_tools,
            vec![ToolbarTool::ShapeRectangle, ToolbarTool::ShapeTriangle]
        );
        assert!(clean.is_toolbar_tool_visible(ToolbarTool::ShapeRectangle));
        assert!(clean.is_toolbar_tool_visible(ToolbarTool::ShapeTriangle));
        assert!(!clean.is_toolbar_tool_visible(ToolbarTool::ShapeEllipse));
        assert_eq!(
            &clean.ordered_quick_shapes()[..2],
            &[ToolbarTool::ShapeTriangle, ToolbarTool::ShapeRectangle]
        );
        let encoded = serde_json::to_string(&clean).expect("serialize enabled optional tools");
        let decoded: UserStudioConfig =
            serde_json::from_str(&encoded).expect("deserialize enabled optional tools");
        assert_eq!(
            decoded.enabled_optional_toolbar_tools,
            vec![ToolbarTool::ShapeRectangle, ToolbarTool::ShapeTriangle]
        );

        // Legacy/unknown tool strings (including old "QuickShapes") are ignored on decode.
        let future_cfg: UserStudioConfig = serde_json::from_str(
            r#"{"enabled_optional_toolbar_tools":["QuickShapes","FutureTool","Ruler","ShapePolygon"]}"#,
        )
        .expect("decode with unknown future optional tool");
        assert_eq!(
            future_cfg.enabled_optional_toolbar_tools,
            vec![ToolbarTool::ShapePolygon]
        );

        // Corrupt non-array values return an explicit error instead of silently resetting.
        let corrupt =
            serde_json::from_str::<UserStudioConfig>(r#"{"enabled_optional_toolbar_tools":true}"#);
        assert!(corrupt.is_err());
    }

    #[test]
    fn out_of_bounds_detection_handles_strokes_shapes_images_and_text() {
        let mut page = NotebookPage::new(800, 1000, PaperTemplate::Blank, PaperColor::PureWhite);
        assert!(!page.has_out_of_bounds_annotations());

        // Thick highlighter strictly inside near the edge must not false-positive despite inflated bounds.
        let mut hl_pen = PenSettings::highlighter();
        hl_pen.size = 40.0;
        let inside_hl = InkStroke::new(
            StrokeId(1),
            hl_pen,
            vec![
                StrokeSample::from_xy_pressure(10.0, 10.0, 1.0),
                StrokeSample::from_xy_pressure(100.0, 10.0, 1.0),
            ],
            vec![
                StrokeSample::from_xy_pressure(10.0, 10.0, 1.0),
                StrokeSample::from_xy_pressure(100.0, 10.0, 1.0),
            ],
        );
        assert!(inside_hl.bounds.x < 0.0);
        page.strokes.push(Arc::new(inside_hl));
        assert!(!page.has_out_of_bounds_annotations());

        // Exact edge (0.0, 1000.0) and tiny subpixel drift (<= 1.0 pt) stay in bounds.
        let edge_stroke = InkStroke::new(
            StrokeId(2),
            PenSettings::ball_pen(),
            vec![StrokeSample::from_xy_pressure(-0.5, 1000.5, 1.0)],
            vec![StrokeSample::from_xy_pressure(-0.5, 1000.5, 1.0)],
        );
        page.strokes.push(Arc::new(edge_stroke));
        assert!(!page.has_out_of_bounds_annotations());

        // Stroke crossing each border flags out-of-bounds.
        for (x, y) in [(-5.0, 50.0), (805.0, 50.0), (50.0, -5.0), (50.0, 1005.0)] {
            let mut p = page.clone();
            p.strokes.push(Arc::new(InkStroke::new(
                StrokeId(3),
                PenSettings::ball_pen(),
                vec![
                    StrokeSample::from_xy_pressure(100.0, 100.0, 1.0),
                    StrokeSample::from_xy_pressure(x, y, 1.0),
                ],
                vec![
                    StrokeSample::from_xy_pressure(100.0, 100.0, 1.0),
                    StrokeSample::from_xy_pressure(x, y, 1.0),
                ],
            )));
            assert!(
                p.has_out_of_bounds_annotations(),
                "expected OOB for ({x}, {y})"
            );
        }

        // Rotated shape sticking outside flags out-of-bounds; unrotated inside does not.
        let mut p_shape = NotebookPage::new(800, 1000, PaperTemplate::Blank, PaperColor::PureWhite);
        p_shape.shapes.push(Arc::new(GeometricShape {
            kind: ShapeKind::Rectangle,
            x1: 5.0,
            y1: 5.0,
            x2: 120.0,
            y2: 120.0,
            angle_degrees: 0.0,
            ..GeometricShape::default()
        }));
        assert!(!p_shape.has_out_of_bounds_annotations());
        p_shape.shapes[0] = Arc::new(GeometricShape {
            angle_degrees: 45.0,
            ..(*p_shape.shapes[0]).clone()
        });
        assert!(p_shape.has_out_of_bounds_annotations());

        // Rotated image sticking outside flags out-of-bounds; inside does not.
        let mut p_img = NotebookPage::new(800, 1000, PaperTemplate::Blank, PaperColor::PureWhite);
        let img = PageImage {
            x: 5.0,
            y: 5.0,
            width: 100.0,
            height: 100.0,
            angle_degrees: 0.0,
            png_bytes: Arc::new(vec![1, 2, 3]),
            ..PageImage::default()
        };
        p_img.images.push(Arc::new(img.clone()));
        assert!(!p_img.has_out_of_bounds_annotations());
        p_img.images[0] = Arc::new(PageImage {
            angle_degrees: 45.0,
            ..img
        });
        assert!(p_img.has_out_of_bounds_annotations());

        // Text inside vs outside origin vs overflowing bottom.
        let mut p_text = NotebookPage::new(800, 1000, PaperTemplate::Blank, PaperColor::PureWhite);
        p_text.texts.push(Arc::new(TextItem {
            text: "Hello world".to_string(),
            x: 40.0,
            y: 40.0,
            size: 24.0,
            ..TextItem::default()
        }));
        assert!(!p_text.has_out_of_bounds_annotations());
        p_text.texts.push(Arc::new(TextItem {
            text: "   ".to_string(),
            x: -50.0,
            y: -50.0,
            size: 24.0,
            ..TextItem::default()
        }));
        assert!(!p_text.has_out_of_bounds_annotations());
        p_text.texts.push(Arc::new(TextItem {
            text: "Overflow".to_string(),
            x: 40.0,
            y: 990.0,
            size: 24.0,
            ..TextItem::default()
        }));
        assert!(p_text.has_out_of_bounds_annotations());
    }

    #[test]
    fn sticky_note_style_sanitizes_computes_metrics_and_deserializes_legacy_text() {
        // Legacy TextItem JSON without sticky_note defaults to None.
        let legacy_json = r#"{"text":"Legacy","x":10.0,"y":20.0,"size":24.0,"angle_degrees":0.0,"color":{"r":0.0,"g":0.0,"b":0.0,"a":1.0},"font":"Sans","line_spacing":1.2,"letter_spacing":0.0}"#;
        let legacy: TextItem = serde_json::from_str(legacy_json).expect("legacy text decodes");
        assert!(legacy.sticky_note.is_none());
        assert!(!legacy.is_sticky_note());
        assert_eq!(legacy.sticky_note_padding(), 0.0);

        // Hostile NaN/Inf/out-of-range values sanitize cleanly.
        let dirty = StickyNoteStyle {
            color: Color::new(f32::NAN, 0.5, f32::INFINITY, -1.0),
            min_height: f32::NEG_INFINITY,
            folded_corner: false,
        };
        let clean = dirty.sanitized();
        assert_eq!(clean.color, StickyNoteStyle::default_color());
        assert_eq!(clean.min_height, DEFAULT_STICKY_NOTE_HEIGHT);
        assert!(!clean.folded_corner);

        let clamped_low = StickyNoteStyle {
            min_height: 4.0,
            ..StickyNoteStyle::default()
        }
        .sanitized();
        assert_eq!(clamped_low.min_height, MIN_STICKY_NOTE_HEIGHT);
        let clamped_high = StickyNoteStyle {
            min_height: 99999.0,
            ..StickyNoteStyle::default()
        }
        .sanitized();
        assert_eq!(clamped_high.min_height, MAX_STICKY_NOTE_HEIGHT);

        // Pastel presets pick dark ink; dark custom fills pick light ink.
        for (hex, _) in STICKY_NOTE_PRESET_COLORS {
            let bg = Color::from_hex(hex).expect("valid preset hex");
            let ink = StickyNoteStyle::ideal_ink_color(bg);
            assert!(
                0.2126 * ink.r + 0.7152 * ink.g + 0.0722 * ink.b < 0.25,
                "preset {hex} should pair with dark ink"
            );
        }
        let dark_bg = Color::from_hex("#182032").expect("dark hex");
        let light_ink = StickyNoteStyle::ideal_ink_color(dark_bg);
        assert!(0.2126 * light_ink.r + 0.7152 * light_ink.g + 0.0722 * light_ink.b > 0.85);

        // Box metrics account for padding and auto-grow past min_height.
        let note = TextItem {
            max_width: Some(220.0),
            sticky_note: Some(StickyNoteStyle::default()),
            ..TextItem::default()
        };
        assert_eq!(
            note.effective_max_width(800),
            220.0 - STICKY_NOTE_PADDING * 2.0
        );
        assert_eq!(
            note.sticky_note_box_metrics(800, 40.0),
            (220.0, 220.0, STICKY_NOTE_PADDING)
        );
        assert_eq!(
            note.sticky_note_box_metrics(800, 260.0),
            (
                220.0,
                260.0 + STICKY_NOTE_PADDING * 2.0,
                STICKY_NOTE_PADDING
            )
        );

        // Blank sticky note extending beyond page bounds still counts as out-of-bounds.
        let mut page = NotebookPage::new(400, 400, PaperTemplate::Blank, PaperColor::PureWhite);
        page.texts.push(Arc::new(TextItem {
            text: String::new(),
            x: 250.0,
            y: 250.0,
            max_width: Some(220.0),
            sticky_note: Some(StickyNoteStyle::default()),
            ..TextItem::default()
        }));
        assert!(page.has_out_of_bounds_annotations());
        assert_eq!(
            ToolbarTool::from_serialized_name("StickyNote"),
            Some(ToolbarTool::StickyNote)
        );
    }

    #[test]
    fn page_spaces_normalize_and_slice_backdrops_accurately() {
        let spaces = vec![
            PageSpaceBand {
                y: 600.0,
                height: 150.0,
                color: Color::from_hex("#E0F2FE").expect("sky"),
            },
            PageSpaceBand {
                y: 200.0,
                height: 100.0,
                color: PageSpaceBand::default_color(),
            },
        ];
        let clean = normalize_page_spaces(&spaces, 1250);
        assert_eq!(clean.len(), 2);
        assert_eq!(clean[0].y, 200.0);
        assert_eq!(clean[1].y, 600.0);
        assert!((page_base_height(1250, &spaces) - 1000.0).abs() < 1e-6);

        let slices = page_backdrop_slices(1250, &spaces);
        assert_eq!(slices.len(), 3);
        assert!((slices[0].dst_y0 - 0.0).abs() < 1e-6);
        assert!((slices[0].dst_y1 - 200.0).abs() < 1e-6);
        assert!((slices[0].src_v1 - 0.2).abs() < 1e-6);
        assert!((slices[1].dst_y0 - 300.0).abs() < 1e-6);
        assert!((slices[1].dst_y1 - 600.0).abs() < 1e-6);
        assert!((slices[1].src_v0 - 0.2).abs() < 1e-6);
        assert!((slices[1].src_v1 - 0.5).abs() < 1e-6);
        assert!((slices[2].dst_y0 - 750.0).abs() < 1e-6);
        assert!((slices[2].dst_y1 - 1250.0).abs() < 1e-6);
        assert!((slices[2].src_v0 - 0.5).abs() < 1e-6);
        assert!((slices[2].src_v1 - 1.0).abs() < 1e-6);
        assert_eq!(
            ToolbarTool::from_serialized_name("InsertSpace"),
            Some(ToolbarTool::InsertSpace)
        );
    }

    #[test]
    fn default_text_font_legacy_serde_roundtrip_and_sanitization() {
        // Legacy payload without `default_text_font` defaults cleanly to BuiltIn(Sans).
        let legacy: UserStudioConfig = serde_json::from_str("{}").expect("legacy prefs");
        assert_eq!(
            legacy.default_text_font,
            TextFontChoice::BuiltIn(TextFont::Sans)
        );
        let serialized_default = serde_json::to_value(&legacy).expect("serialize default");
        assert!(serialized_default.get("default_text_font").is_none());

        let mut prefs = UserStudioConfig::default();
        assert!(prefs.set_default_text_font(TextFontChoice::BuiltIn(TextFont::Monospace)));
        assert!(!prefs.set_default_text_font(TextFontChoice::BuiltIn(TextFont::Monospace)));
        let mono_json = serde_json::to_string(&prefs).expect("serialize mono");
        let mono_rt: UserStudioConfig = serde_json::from_str(&mono_json).expect("deserialize mono");
        assert_eq!(
            mono_rt.default_text_font,
            TextFontChoice::BuiltIn(TextFont::Monospace)
        );

        assert!(prefs.set_default_text_font(TextFontChoice::System("  Georgia\t ".to_string())));
        assert_eq!(
            prefs.default_text_font,
            TextFontChoice::System("Georgia".to_string())
        );
        let sys_json = serde_json::to_string(&prefs).expect("serialize sys");
        let sys_rt: UserStudioConfig = serde_json::from_str(&sys_json).expect("deserialize sys");
        assert_eq!(
            sys_rt.default_text_font,
            TextFontChoice::System("Georgia".to_string())
        );

        // Blank/control-only system font names sanitize back to BuiltIn(Sans).
        assert!(prefs.set_default_text_font(TextFontChoice::System("   \n\t ".to_string())));
        assert_eq!(
            prefs.default_text_font,
            TextFontChoice::BuiltIn(TextFont::Sans)
        );
    }
}

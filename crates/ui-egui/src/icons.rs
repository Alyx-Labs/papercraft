//! Semantic icon registry backed by vendored Lucide outline SVGs and custom tool SVGs.

use egui::{
    Color32, CornerRadius, FontId, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Vec2, pos2,
};

use crate::theme::Tokens;

/// Semantic icon names used throughout the interface.
///
/// Primary canvas tools use line-art outline SVGs when inactive and switch to
/// illustrated full-color SVGs when selected; chrome and navigation controls map
/// to local Lucide outline SVGs in [`icon_svg`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Icon {
    FountainPen,
    BallPen,
    BrushPen,
    Highlighter,
    HighlighterFreehand,
    HighlighterStraight,
    Eraser,
    StrokeEraser,
    PrecisionEraser,
    Undo,
    Redo,
    ClearPage,
    FitPage,
    ZoomIn,
    ZoomOut,
    Settings,
    Preset,
    Stabilizer,
    Pressure,
    Paper,
    Reset,
    Info,
    Notebook,
    Library,
    Search,
    Plus,
    Export,
    Print,
    Download,
    Package,
    AddPage,
    Duplicate,
    PrevPage,
    NextPage,
    Close,
    Palette,
    Edit,
    Trash,
    Check,
    Sun,
    Moon,
    Account,
    Sync,
    SyncOff,
    CheckCircle,
    AlertCircle,
    Server,
    Eye,
    EyeOff,
    ShapeTool,
    LineShape,
    RectangleShape,
    EllipseShape,
    TriangleShape,
    ArrowShape,
    Ruler,
    Select,
    Image,
    Link,
    Folder,
    FolderOpen,
    FolderPlus,
    FolderPen,
    MoveToFolder,
    Inbox,
    ChevronUp,
    ChevronDown,
    More,
    Star,
    Tag,
    ListView,
    GridView,
    Sort,
    MoveUp,
    MoveDown,
    Bookmark,
    RotateCw,
    CheckSquare,
    Transfer,
    Pencil,
    Lasso,
    PolygonShape,
    FillBucket,
    Paste,
    Bold,
    Italic,
    Underline,
    AlignLeft,
    AlignCenter,
    AlignRight,
    CheckList,
    Sticker,
    LaserPointer,
    GripHorizontal,
    Text,
    Globe,
    Home,
    Help,
    Keyboard,
    Lock,
    LockOpen,
    PageLock,
    PageLockOpen,
    Cut,
    Group,
    Ungroup,
    PanelTop,
    PanelBottom,
    PanelLeft,
    PanelRight,
    Minus,
}

impl Icon {
    /// Returns `true` for illustrated multi-color canvas tool icons whose custom
    /// palette is preserved instead of monochrome theme-tinting.
    #[must_use]
    pub const fn is_multicolor(self) -> bool {
        matches!(
            self,
            Self::Select
                | Self::Lasso
                | Self::FountainPen
                | Self::BallPen
                | Self::BrushPen
                | Self::Pencil
                | Self::Highlighter
                | Self::Eraser
                | Self::LaserPointer
                | Self::Text
                | Self::ShapeTool
                | Self::Ruler
                | Self::Image
                | Self::Sticker
        )
    }

    /// Returns `true` for canvas tool icons whose primary color dynamically reflects
    /// the currently selected color from the color picker / dock.
    #[must_use]
    pub const fn supports_dynamic_color(self) -> bool {
        matches!(
            self,
            Self::FountainPen
                | Self::BallPen
                | Self::BrushPen
                | Self::Pencil
                | Self::Highlighter
                | Self::LaserPointer
                | Self::Text
                | Self::ShapeTool
        )
    }
}

/// Load the local SVG asset assigned to a semantic icon.
fn icon_svg(icon: Icon) -> &'static str {
    match icon {
        Icon::FountainPen => include_str!("../assets/icons/tools/fountain-pen.svg"),
        Icon::BallPen => include_str!("../assets/icons/tools/ball-pen.svg"),
        Icon::BrushPen => include_str!("../assets/icons/tools/brush-pen.svg"),
        Icon::Highlighter => include_str!("../assets/icons/tools/highlighter.svg"),
        Icon::HighlighterFreehand => include_str!("../assets/icons/lucide/signature.svg"),
        Icon::HighlighterStraight => include_str!("../assets/icons/lucide/ruler.svg"),
        Icon::Eraser => include_str!("../assets/icons/tools/eraser.svg"),
        Icon::StrokeEraser => include_str!("../assets/icons/lucide/scissors.svg"),
        Icon::PrecisionEraser => include_str!("../assets/icons/lucide/crosshair.svg"),
        Icon::Undo => include_str!("../assets/icons/lucide/undo-2.svg"),
        Icon::Redo => include_str!("../assets/icons/lucide/redo-2.svg"),
        Icon::ClearPage => include_str!("../assets/icons/lucide/file-x.svg"),
        Icon::FitPage => include_str!("../assets/icons/lucide/maximize.svg"),
        Icon::ZoomIn => include_str!("../assets/icons/lucide/zoom-in.svg"),
        Icon::ZoomOut => include_str!("../assets/icons/lucide/zoom-out.svg"),
        Icon::Settings => include_str!("../assets/icons/lucide/settings-2.svg"),
        Icon::Preset => include_str!("../assets/icons/lucide/sparkles.svg"),
        Icon::Stabilizer => include_str!("../assets/icons/lucide/spline.svg"),
        Icon::Pressure => include_str!("../assets/icons/lucide/activity.svg"),
        Icon::Paper => include_str!("../assets/icons/lucide/file.svg"),
        Icon::Reset => include_str!("../assets/icons/lucide/rotate-ccw.svg"),
        Icon::Info => include_str!("../assets/icons/lucide/info.svg"),
        Icon::Notebook => include_str!("../assets/icons/lucide/book-open.svg"),
        Icon::Library => include_str!("../assets/icons/lucide/library.svg"),
        Icon::Search => include_str!("../assets/icons/lucide/search.svg"),
        Icon::Plus => include_str!("../assets/icons/lucide/plus.svg"),
        Icon::Export => include_str!("../assets/icons/lucide/upload.svg"),
        Icon::Print => include_str!("../assets/icons/lucide/printer.svg"),
        Icon::Download => include_str!("../assets/icons/lucide/download.svg"),
        Icon::Package => include_str!("../assets/icons/lucide/package.svg"),
        Icon::AddPage => include_str!("../assets/icons/lucide/file-plus.svg"),
        Icon::Duplicate => include_str!("../assets/icons/lucide/copy.svg"),
        Icon::PrevPage => include_str!("../assets/icons/lucide/chevron-left.svg"),
        Icon::NextPage => include_str!("../assets/icons/lucide/chevron-right.svg"),
        Icon::Close => include_str!("../assets/icons/lucide/x.svg"),
        Icon::Palette => include_str!("../assets/icons/lucide/palette.svg"),
        Icon::Edit => include_str!("../assets/icons/lucide/pencil.svg"),
        Icon::Trash => include_str!("../assets/icons/lucide/trash.svg"),
        Icon::Check => include_str!("../assets/icons/lucide/check.svg"),
        Icon::Sun => include_str!("../assets/icons/lucide/sun.svg"),
        Icon::Moon => include_str!("../assets/icons/lucide/moon.svg"),
        Icon::Account => include_str!("../assets/icons/lucide/user-round.svg"),
        Icon::Sync => include_str!("../assets/icons/lucide/refresh-cw.svg"),
        Icon::SyncOff => include_str!("../assets/icons/lucide/refresh-cw-off.svg"),
        Icon::CheckCircle => include_str!("../assets/icons/lucide/circle-check.svg"),
        Icon::AlertCircle => include_str!("../assets/icons/lucide/circle-exclamation-point.svg"),
        Icon::Server => include_str!("../assets/icons/lucide/server.svg"),
        Icon::Eye => include_str!("../assets/icons/lucide/eye.svg"),
        Icon::EyeOff => include_str!("../assets/icons/lucide/eye-off.svg"),
        Icon::ShapeTool => include_str!("../assets/icons/tools/shapes.svg"),
        Icon::LineShape => include_str!("../assets/icons/lucide/minus.svg"),
        Icon::RectangleShape => include_str!("../assets/icons/lucide/square.svg"),
        Icon::EllipseShape => include_str!("../assets/icons/lucide/circle.svg"),
        Icon::TriangleShape => include_str!("../assets/icons/lucide/triangle.svg"),
        Icon::ArrowShape => include_str!("../assets/icons/lucide/arrow-up-right.svg"),
        Icon::Ruler => include_str!("../assets/icons/tools/ruler.svg"),
        Icon::Select => include_str!("../assets/icons/tools/select.svg"),
        Icon::Image => include_str!("../assets/icons/tools/image.svg"),
        Icon::Link => include_str!("../assets/icons/lucide/link.svg"),
        Icon::Folder => include_str!("../assets/icons/lucide/folder.svg"),
        Icon::FolderOpen => include_str!("../assets/icons/lucide/folder-open.svg"),
        Icon::FolderPlus => include_str!("../assets/icons/lucide/folder-plus.svg"),
        Icon::FolderPen => include_str!("../assets/icons/lucide/folder-pen.svg"),
        Icon::MoveToFolder => include_str!("../assets/icons/lucide/folder-input.svg"),
        Icon::Inbox => include_str!("../assets/icons/lucide/inbox.svg"),
        Icon::ChevronUp => include_str!("../assets/icons/lucide/chevron-up.svg"),
        Icon::ChevronDown => include_str!("../assets/icons/lucide/chevron-down.svg"),
        Icon::More => include_str!("../assets/icons/lucide/ellipsis.svg"),
        Icon::Star => include_str!("../assets/icons/lucide/star.svg"),
        Icon::Tag => include_str!("../assets/icons/lucide/tag.svg"),
        Icon::ListView => include_str!("../assets/icons/lucide/list.svg"),
        Icon::GridView => include_str!("../assets/icons/lucide/layout-grid.svg"),
        Icon::Sort => include_str!("../assets/icons/lucide/arrow-up-down.svg"),
        Icon::MoveUp => include_str!("../assets/icons/lucide/arrow-up.svg"),
        Icon::MoveDown => include_str!("../assets/icons/lucide/arrow-down.svg"),
        Icon::Bookmark => include_str!("../assets/icons/lucide/bookmark.svg"),
        Icon::RotateCw => include_str!("../assets/icons/lucide/rotate-cw.svg"),
        Icon::CheckSquare => include_str!("../assets/icons/lucide/square-check.svg"),
        Icon::Transfer => include_str!("../assets/icons/lucide/arrow-right-left.svg"),
        Icon::Pencil => include_str!("../assets/icons/tools/pencil.svg"),
        Icon::Lasso => include_str!("../assets/icons/tools/lasso.svg"),
        Icon::PolygonShape => include_str!("../assets/icons/lucide/pentagon.svg"),
        Icon::FillBucket => include_str!("../assets/icons/lucide/paint-bucket.svg"),
        Icon::Paste => include_str!("../assets/icons/lucide/clipboard-paste.svg"),
        Icon::Bold => include_str!("../assets/icons/lucide/letter-b.svg"),
        Icon::Italic => include_str!("../assets/icons/lucide/italic.svg"),
        Icon::Underline => include_str!("../assets/icons/lucide/underline.svg"),
        Icon::AlignLeft => include_str!("../assets/icons/lucide/text-align-start.svg"),
        Icon::AlignCenter => include_str!("../assets/icons/lucide/text-align-center.svg"),
        Icon::AlignRight => include_str!("../assets/icons/lucide/text-align-end.svg"),
        Icon::CheckList => include_str!("../assets/icons/lucide/list-todo.svg"),
        Icon::Sticker => include_str!("../assets/icons/tools/sticker.svg"),
        Icon::LaserPointer => include_str!("../assets/icons/tools/laser-pointer.svg"),
        Icon::GripHorizontal => include_str!("../assets/icons/lucide/grip-horizontal.svg"),
        Icon::Text => include_str!("../assets/icons/tools/text.svg"),
        Icon::Globe => include_str!("../assets/icons/lucide/globe.svg"),
        Icon::Home => include_str!("../assets/icons/lucide/house.svg"),
        Icon::Help => include_str!("../assets/icons/lucide/circle-question-mark.svg"),
        Icon::Keyboard => include_str!("../assets/icons/lucide/keyboard.svg"),
        Icon::Lock => include_str!("../assets/icons/lucide/lock.svg"),
        Icon::LockOpen => include_str!("../assets/icons/lucide/lock-open.svg"),
        Icon::PageLock => include_str!("../assets/icons/lucide/page-lock.svg"),
        Icon::PageLockOpen => include_str!("../assets/icons/lucide/page-lock-open.svg"),
        Icon::Cut => include_str!("../assets/icons/lucide/scissors.svg"),
        Icon::Group => include_str!("../assets/icons/lucide/group.svg"),
        Icon::Ungroup => include_str!("../assets/icons/lucide/ungroup.svg"),
        Icon::PanelTop => include_str!("../assets/icons/lucide/panel-top.svg"),
        Icon::PanelBottom => include_str!("../assets/icons/lucide/panel-bottom.svg"),
        Icon::PanelLeft => include_str!("../assets/icons/lucide/panel-left.svg"),
        Icon::PanelRight => include_str!("../assets/icons/lucide/panel-right.svg"),
        Icon::Minus => include_str!("../assets/icons/lucide/minus.svg"),
    }
}

fn icon_outline_svg(icon: Icon) -> Option<&'static str> {
    match icon {
        Icon::Select => Some(include_str!("../assets/icons/tools/outline/select.svg")),
        Icon::Lasso => Some(include_str!("../assets/icons/tools/outline/lasso.svg")),
        Icon::FountainPen => Some(include_str!("../assets/icons/tools/outline/fountain-pen.svg")),
        Icon::BallPen => Some(include_str!("../assets/icons/tools/outline/ball-pen.svg")),
        Icon::BrushPen => Some(include_str!("../assets/icons/tools/outline/brush-pen.svg")),
        Icon::Pencil => Some(include_str!("../assets/icons/tools/outline/pencil.svg")),
        Icon::Highlighter => Some(include_str!("../assets/icons/tools/outline/highlighter.svg")),
        Icon::Eraser => Some(include_str!("../assets/icons/tools/outline/eraser.svg")),
        Icon::LaserPointer => Some(include_str!("../assets/icons/tools/outline/laser-pointer.svg")),
        Icon::Text => Some(include_str!("../assets/icons/tools/outline/text.svg")),
        Icon::ShapeTool => Some(include_str!("../assets/icons/tools/outline/shapes.svg")),
        Icon::Ruler => Some(include_str!("../assets/icons/tools/outline/ruler.svg")),
        Icon::Image => Some(include_str!("../assets/icons/tools/outline/image.svg")),
        Icon::Sticker => Some(include_str!("../assets/icons/tools/outline/sticker.svg")),
        _ => None,
    }
}

#[derive(Clone)]
enum CachedIconTexture {
    Ready(egui::TextureHandle),
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum MulticolorOutline {
    DarkInk,
    LightInk,
}

impl MulticolorOutline {
    fn from_foreground(color: Color32) -> Self {
        let [r, g, b, _] = color.to_srgba_unmultiplied();
        let luma = 0.2126 * f32::from(r) + 0.7152 * f32::from(g) + 0.0722 * f32::from(b);
        if luma >= 132.0 {
            Self::LightInk
        } else {
            Self::DarkInk
        }
    }

    const fn hex(self) -> &'static str {
        match self {
            Self::DarkInk => "#0F172A",
            Self::LightInk => "#F1F5F9",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DynamicToolPalette {
    primary: [u8; 3],
    light: [u8; 3],
    deep: [u8; 3],
    soft_core: [u8; 3],
    text_card_bg: [u8; 3],
}

fn mix_rgb(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    let t = t.clamp(0.0, 1.0);
    let ch = |x: u8, y: u8| -> u8 {
        (f32::from(x) + (f32::from(y) - f32::from(x)) * t)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    [ch(a[0], b[0]), ch(a[1], b[1]), ch(a[2], b[2])]
}

fn rgb_luma(rgb: [u8; 3]) -> f32 {
    0.2126 * f32::from(rgb[0]) + 0.7152 * f32::from(rgb[1]) + 0.0722 * f32::from(rgb[2])
}

fn rgb_hex(rgb: [u8; 3]) -> String {
    format!("#{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2])
}

impl DynamicToolPalette {
    fn from_rgb(rgb: [u8; 3]) -> Self {
        let luma = rgb_luma(rgb);
        let light = if luma > 228.0 {
            mix_rgb(rgb, [226, 232, 240], 0.45)
        } else if luma < 32.0 {
            mix_rgb(rgb, [148, 163, 184], 0.42)
        } else {
            mix_rgb(rgb, [255, 255, 255], 0.36)
        };
        let deep = if luma < 32.0 {
            rgb
        } else {
            mix_rgb(rgb, [0, 0, 0], 0.18)
        };
        let soft_core = mix_rgb(rgb, [255, 255, 255], 0.78);
        let text_card_bg = if luma > 195.0 {
            [51, 65, 85]
        } else {
            mix_rgb(rgb, [255, 255, 255], 0.84)
        };
        Self {
            primary: rgb,
            light,
            deep,
            soft_core,
            text_card_bg,
        }
    }
}

fn apply_dynamic_tool_color(icon: Icon, raw_svg: &str, rgb: [u8; 3]) -> String {
    let pal = DynamicToolPalette::from_rgb(rgb);
    let tagged = match icon {
        Icon::FountainPen => raw_svg
            .replace("#60A5FA", "__PC_LIGHT__")
            .replace("#2563EB", "__PC_PRIMARY__"),
        Icon::BallPen => raw_svg
            .replace("#38BDF8", "__PC_LIGHT__")
            .replace("#0284C7", "__PC_PRIMARY__"),
        Icon::BrushPen => raw_svg
            .replace("#A78BFA", "__PC_LIGHT__")
            .replace("#7C3AED", "__PC_PRIMARY__"),
        Icon::Pencil => raw_svg
            .replace("#FB7185", "__PC_LIGHT__")
            .replace("#E11D48", "__PC_PRIMARY__"),
        Icon::Highlighter => raw_svg
            .replace("#FEF9C3", "__PC_LIGHT__")
            .replace("#FDE047", "__PC_PRIMARY__")
            .replace("#FACC15", "__PC_PRIMARY__")
            .replace("#EAB308", "__PC_DEEP__"),
        Icon::LaserPointer => raw_svg
            .replace("#EF4444", "__PC_PRIMARY__")
            .replace("#FEE2E2", "__PC_SOFT__"),
        Icon::Text => raw_svg
            .replace("#E0F2FE", "__PC_CARD__")
            .replace("#38BDF8", "__PC_PRIMARY__")
            .replace("#1E293B", "__PC_PRIMARY__"),
        Icon::ShapeTool => raw_svg
            .replace("#FCD34D", "__PC_LIGHT__")
            .replace("#FB7185", "__PC_PRIMARY__")
            .replace("#FFE4E6", "__PC_SOFT__")
            .replace("#34D399", "__PC_DEEP__")
            .replace("#38BDF8", "__PC_PRIMARY__"),
        _ => return raw_svg.to_string(),
    };
    tagged
        .replace("__PC_PRIMARY__", &rgb_hex(pal.primary))
        .replace("__PC_LIGHT__", &rgb_hex(pal.light))
        .replace("__PC_DEEP__", &rgb_hex(pal.deep))
        .replace("__PC_SOFT__", &rgb_hex(pal.soft_core))
        .replace("__PC_CARD__", &rgb_hex(pal.text_card_bg))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum IconAssetVariant {
    Lucide,
    ToolOutline,
    ToolColor(MulticolorOutline),
    ToolColorDynamic {
        outline: MulticolorOutline,
        rgb: [u8; 3],
    },
}

const DYNAMIC_ICON_CACHE_CAPACITY: usize = 8;

#[derive(Clone, Default)]
struct DynamicIconLru {
    entries: Vec<([u8; 3], egui::TextureHandle)>,
}

fn icon_texture(
    ctx: &egui::Context,
    icon: Icon,
    variant: IconAssetVariant,
) -> Option<egui::TextureHandle> {
    if let IconAssetVariant::ToolColorDynamic { outline, rgb } = variant {
        let lru_id = egui::Id::unique(("papercraft-svg-dyn", icon, outline));
        let mut lru = ctx
            .data_mut(|data| data.get_temp::<DynamicIconLru>(lru_id))
            .unwrap_or_default();
        if let Some(pos) = lru.entries.iter().position(|(c, _)| *c == rgb) {
            let entry = lru.entries.remove(pos);
            let tex = entry.1.clone();
            lru.entries.push(entry);
            ctx.data_mut(|data| data.insert_temp(lru_id, lru));
            return Some(tex);
        }

        let recolored = apply_dynamic_tool_color(icon, icon_svg(icon), rgb);
        let svg = recolored.replace("currentColor", outline.hex());
        let image = match egui_extras::image::load_svg_bytes_with_size(
            svg.as_bytes(),
            egui::SizeHint::Width(96),
            &Default::default(),
        ) {
            Ok(image) => image,
            Err(error) => {
                log::warn!("Could not render dynamic embedded SVG {icon:?}: {error}");
                return None;
            }
        };
        let tex_name = format!(
            "papercraft-tool-{icon:?}-{outline:?}-{:02x}{:02x}{:02x}",
            rgb[0], rgb[1], rgb[2]
        );
        let texture = ctx.load_texture(tex_name, image, egui::TextureOptions::LINEAR);
        if lru.entries.len() >= DYNAMIC_ICON_CACHE_CAPACITY {
            let _ = lru.entries.remove(0);
        }
        lru.entries.push((rgb, texture.clone()));
        ctx.data_mut(|data| data.insert_temp(lru_id, lru));
        return Some(texture);
    }

    let cache_id = egui::Id::unique(("papercraft-svg", icon, variant));
    if let Some(cached) = ctx.data_mut(|data| data.get_temp::<CachedIconTexture>(cache_id)) {
        return match cached {
            CachedIconTexture::Ready(texture) => Some(texture),
            CachedIconTexture::Failed => None,
        };
    }

    // Monochrome Lucide and inactive tool outline assets replace currentColor with white
    // so Painter's tint applies the active theme color. Active multi-color tool SVGs
    // replace currentColor with an adaptive light/dark ink while preserving colored fills.
    let (raw_svg, current_hex, size_hint, tex_name) = match variant {
        IconAssetVariant::ToolColor(mode) => (
            icon_svg(icon),
            mode.hex(),
            egui::SizeHint::Width(96),
            format!("papercraft-tool-{icon:?}-{mode:?}"),
        ),
        IconAssetVariant::ToolOutline => {
            let outline_svg = match icon_outline_svg(icon) {
                Some(svg) => svg,
                None => icon_svg(icon),
            };
            (
                outline_svg,
                "#ffffff",
                egui::SizeHint::Width(96),
                format!("papercraft-tool-outline-{icon:?}"),
            )
        }
        IconAssetVariant::Lucide => (
            icon_svg(icon),
            "#ffffff",
            egui::SizeHint::Width(72),
            format!("papercraft-lucide-{icon:?}"),
        ),
        IconAssetVariant::ToolColorDynamic { .. } => unreachable!(),
    };
    let svg = raw_svg.replace("currentColor", current_hex);
    let image = match egui_extras::image::load_svg_bytes_with_size(
        svg.as_bytes(),
        size_hint,
        &Default::default(),
    ) {
        Ok(image) => image,
        Err(error) => {
            log::warn!("Could not render embedded SVG {icon:?}: {error}");
            ctx.data_mut(|data| data.insert_temp(cache_id, CachedIconTexture::Failed));
            return None;
        }
    };

    let texture = ctx.load_texture(tex_name, image, egui::TextureOptions::LINEAR);
    ctx.data_mut(|data| {
        data.insert_temp(cache_id, CachedIconTexture::Ready(texture.clone()));
    });
    Some(texture)
}

/// Paints an embedded SVG icon centered inside `rect`, optionally recoloring the primary
/// color of active multi-color tool icons to reflect the currently selected color.
pub fn paint_icon_styled(
    painter: &egui::Painter,
    rect: Rect,
    icon: Icon,
    color: Color32,
    active: bool,
    dynamic_color: Option<Color32>,
) {
    let (variant, tint) = if icon.is_multicolor() && active {
        let [_, _, _, alpha] = color.to_srgba_unmultiplied();
        let outline = MulticolorOutline::from_foreground(color);
        let variant = match dynamic_color {
            Some(dyn_c) if icon.supports_dynamic_color() => {
                let [r, g, b, _] = dyn_c.to_srgba_unmultiplied();
                IconAssetVariant::ToolColorDynamic {
                    outline,
                    rgb: [r, g, b],
                }
            }
            _ => IconAssetVariant::ToolColor(outline),
        };
        (variant, Color32::from_white_alpha(alpha))
    } else if icon.is_multicolor() {
        (IconAssetVariant::ToolOutline, color)
    } else {
        (IconAssetVariant::Lucide, color)
    };
    if let Some(texture) = icon_texture(painter.ctx(), icon, variant) {
        painter.image(
            texture.id(),
            rect,
            Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
            tint,
        );
    }
}

/// Paints an embedded SVG icon centered inside `rect`.
///
/// Primary tool icons render in clean monochrome outline at rest (`active = false`) and
/// switch to their full-color illustrated SVG when selected (`active = true`).
pub fn paint_icon_with_active(
    painter: &egui::Painter,
    rect: Rect,
    icon: Icon,
    color: Color32,
    active: bool,
) {
    paint_icon_styled(painter, rect, icon, color, active, None);
}

/// Paints an embedded SVG icon centered inside `rect` in its default resting appearance.
pub fn paint_icon(painter: &egui::Painter, rect: Rect, icon: Icon, color: Color32) {
    paint_icon_with_active(painter, rect, icon, color, false);
}

struct ButtonStyle {
    max_width: Option<f32>,
    height: f32,
    min_width: f32,
    corner_radius: u8,
    icon_dim: f32,
    font_size: f32,
    pad_left: f32,
    gap: f32,
    pad_right: f32,
    on_header: bool,
    borderless_at_rest: bool,
}

impl ButtonStyle {
    const fn standard(max_width: Option<f32>) -> Self {
        Self {
            max_width,
            height: 28.0,
            min_width: 28.0,
            corner_radius: 7,
            icon_dim: 15.0,
            font_size: 12.5,
            pad_left: 9.0,
            gap: 6.0,
            pad_right: 10.0,
            on_header: false,
            borderless_at_rest: false,
        }
    }

    const fn compact() -> Self {
        Self {
            max_width: None,
            height: 28.0,
            min_width: 28.0,
            corner_radius: 7,
            icon_dim: 14.0,
            font_size: 11.8,
            pad_left: 7.0,
            gap: 4.5,
            pad_right: 8.0,
            on_header: false,
            borderless_at_rest: false,
        }
    }

    const fn compact_pill() -> Self {
        Self {
            max_width: None,
            height: 28.0,
            min_width: 28.0,
            corner_radius: 14,
            icon_dim: 14.0,
            font_size: 11.8,
            pad_left: 9.0,
            gap: 5.0,
            pad_right: 10.0,
            on_header: false,
            borderless_at_rest: false,
        }
    }

    const fn tray_compact() -> Self {
        Self {
            max_width: None,
            height: 32.0,
            min_width: 32.0,
            corner_radius: 8,
            icon_dim: 16.0,
            font_size: 13.0,
            pad_left: 8.5,
            gap: 5.5,
            pad_right: 9.5,
            on_header: false,
            borderless_at_rest: false,
        }
    }

    const fn toolbar() -> Self {
        Self {
            max_width: None,
            height: TOOLBAR_CONTROL_HEIGHT,
            min_width: TOOLBAR_CONTROL_HEIGHT,
            corner_radius: 9,
            icon_dim: TOOLBAR_ICON_DIM,
            font_size: 13.0,
            pad_left: 9.0,
            gap: 6.0,
            pad_right: 10.0,
            on_header: true,
            borderless_at_rest: false,
        }
    }

    fn square(size: f32, icon_dim: f32, corner_radius: u8, borderless_at_rest: bool) -> Self {
        let safe_size = if size.is_finite() {
            size.clamp(16.0, 96.0)
        } else {
            28.0
        };
        let safe_icon = if icon_dim.is_finite() {
            icon_dim.clamp(10.0, safe_size)
        } else {
            16.0
        };
        Self {
            max_width: None,
            height: safe_size,
            min_width: safe_size,
            corner_radius,
            icon_dim: safe_icon,
            font_size: 12.5,
            pad_left: 9.0,
            gap: 6.0,
            pad_right: 10.0,
            on_header: false,
            borderless_at_rest,
        }
    }
}

fn layout_button_label_and_width(
    ui: &egui::Ui,
    label: Option<&str>,
    style: &ButtonStyle,
    text_color: Color32,
) -> (Option<std::sync::Arc<egui::Galley>>, f32) {
    let icon_dim = style.icon_dim;
    let min_width = style.min_width;
    let chrome_w = style.pad_left + icon_dim + style.gap + style.pad_right;
    let max_width = style
        .max_width
        .filter(|w| w.is_finite())
        .map(|w| w.max(min_width));
    let label = label.filter(|txt| !txt.is_empty());
    let galley = label.map(|txt| {
        let font = FontId::proportional(style.font_size);
        match max_width {
            Some(limit_w) => {
                let max_text_w = (limit_w - chrome_w).max(12.0);
                let mut job = egui::text::LayoutJob::single_section(
                    txt.to_string(),
                    egui::TextFormat {
                        font_id: font,
                        color: text_color,
                        ..Default::default()
                    },
                );
                job.wrap.max_width = max_text_w;
                job.wrap.max_rows = 1;
                job.wrap.break_anywhere = true;
                job.wrap.overflow_character = Some('…');
                ui.painter().layout_job(job)
            }
            None => ui
                .painter()
                .layout_no_wrap(txt.to_string(), font, text_color),
        }
    });

    let width = match (max_width, &galley) {
        (Some(limit_w), Some(galley)) => (chrome_w + galley.size().x).min(limit_w).max(min_width),
        (Some(limit_w), None) => min_width.min(limit_w),
        (None, Some(galley)) => (chrome_w + galley.size().x).max(min_width),
        (None, None) => min_width,
    };

    (galley, width)
}

/// Measures the rendered width of a [`compact_icon_button`] with `label`.
pub fn compact_icon_button_width(ui: &egui::Ui, label: &str) -> f32 {
    layout_button_label_and_width(ui, Some(label), &ButtonStyle::compact(), Color32::BLACK).1
}

/// Measures the rendered width of a [`tray_icon_button`] with `label`.
pub fn tray_icon_button_width(ui: &egui::Ui, label: &str) -> f32 {
    layout_button_label_and_width(
        ui,
        Some(label),
        &ButtonStyle::tray_compact(),
        Color32::BLACK,
    )
    .1
}

/// Measures the rendered width of a [`toolbar_icon_button`] with `label`.
pub fn toolbar_icon_button_width(ui: &egui::Ui, label: &str) -> f32 {
    layout_button_label_and_width(ui, Some(label), &ButtonStyle::toolbar(), Color32::BLACK).1
}

/// Measures the rendered width of a [`max_width_icon_button`] with `label` and `max_width`.
pub fn max_width_icon_button_width(ui: &egui::Ui, label: &str, max_width: f32) -> f32 {
    layout_button_label_and_width(
        ui,
        Some(label),
        &ButtonStyle::standard(Some(max_width)),
        Color32::BLACK,
    )
    .1
}

/// Tactile toolbar or segmented-tab button with an aligned icon and optional label.
pub fn icon_button(
    ui: &mut egui::Ui,
    icon: Icon,
    label: Option<&str>,
    selected: bool,
    enabled: bool,
    t: &Tokens,
) -> Response {
    let mut style = ButtonStyle::standard(None);
    if icon == Icon::Palette {
        style.icon_dim = 20.0;
    }
    draw_styled_icon_button(ui, icon, label, selected, enabled, &style, t)
}

/// Optional click-to-reject configuration for tactile icon buttons.
#[derive(Clone, Copy, Debug, Default)]
pub struct RejectClickOptions {
    pub allow_reject_click: bool,
    pub explicit_id: Option<egui::Id>,
}

/// Tactile toolbar button supporting disabled-click rejection shake and optional explicit ID.
pub fn icon_button_rejectable(
    ui: &mut egui::Ui,
    icon: Icon,
    label: Option<&str>,
    selected: bool,
    enabled: bool,
    opts: RejectClickOptions,
    t: &Tokens,
) -> Response {
    let mut style = ButtonStyle::standard(None);
    if icon == Icon::Palette {
        style.icon_dim = 20.0;
    }
    draw_styled_icon_button_with_opts(
        ui,
        icon,
        label,
        ButtonInteractState {
            selected,
            enabled,
            opts,
            dynamic_color: None,
        },
        &style,
        t,
    )
}

/// Dimensions for [`sized_icon_button`].
#[derive(Clone, Copy, Debug)]
pub struct SquareButtonSpec {
    pub size: f32,
    pub icon_dim: f32,
    pub corner_radius: u8,
}

/// Tactile icon-only square button with configurable outer size, icon size, and corner radius.
pub fn sized_icon_button(
    ui: &mut egui::Ui,
    icon: Icon,
    spec: SquareButtonSpec,
    selected: bool,
    enabled: bool,
    t: &Tokens,
) -> Response {
    draw_styled_icon_button(
        ui,
        icon,
        None,
        selected,
        enabled,
        &ButtonStyle::square(spec.size, spec.icon_dim, spec.corner_radius, false),
        t,
    )
}

/// Borderless-at-rest icon-only square button that gently reveals a hover fill and border.
pub fn sized_borderless_icon_button(
    ui: &mut egui::Ui,
    icon: Icon,
    spec: SquareButtonSpec,
    selected: bool,
    enabled: bool,
    t: &Tokens,
) -> Response {
    sized_borderless_icon_button_with_color(ui, icon, spec, selected, enabled, None, t)
}

/// [`sized_borderless_icon_button`] with an optional dynamic primary color for active tool icons.
pub fn sized_borderless_icon_button_with_color(
    ui: &mut egui::Ui,
    icon: Icon,
    spec: SquareButtonSpec,
    selected: bool,
    enabled: bool,
    dynamic_color: Option<Color32>,
    t: &Tokens,
) -> Response {
    draw_styled_icon_button_with_opts(
        ui,
        icon,
        None,
        ButtonInteractState {
            selected,
            enabled,
            opts: RejectClickOptions::default(),
            dynamic_color,
        },
        &ButtonStyle::square(spec.size, spec.icon_dim, spec.corner_radius, true),
        t,
    )
}

/// Compact tactile toolbar button used for denser segmented controls.
pub fn compact_icon_button(
    ui: &mut egui::Ui,
    icon: Icon,
    label: Option<&str>,
    selected: bool,
    enabled: bool,
    t: &Tokens,
) -> Response {
    draw_styled_icon_button(
        ui,
        icon,
        label,
        selected,
        enabled,
        &ButtonStyle::compact(),
        t,
    )
}

/// Compact pill-shaped tactile button (`28.0` px tall, full capsule radius) used in dense toolbars.
pub fn compact_pill_icon_button(
    ui: &mut egui::Ui,
    icon: Icon,
    label: Option<&str>,
    selected: bool,
    enabled: bool,
    t: &Tokens,
) -> Response {
    draw_styled_icon_button(
        ui,
        icon,
        label,
        selected,
        enabled,
        &ButtonStyle::compact_pill(),
        t,
    )
}

/// Compact tactile toolbar button supporting disabled-click rejection shake and optional explicit ID.
pub fn compact_icon_button_rejectable(
    ui: &mut egui::Ui,
    icon: Icon,
    label: Option<&str>,
    selected: bool,
    enabled: bool,
    opts: RejectClickOptions,
    t: &Tokens,
) -> Response {
    draw_styled_icon_button_with_opts(
        ui,
        icon,
        label,
        ButtonInteractState {
            selected,
            enabled,
            opts,
            dynamic_color: None,
        },
        &ButtonStyle::compact(),
        t,
    )
}

/// Tactile button scaled proportionally (`32.0` px tall) for the floating context tray.
pub fn tray_icon_button(
    ui: &mut egui::Ui,
    icon: Icon,
    label: Option<&str>,
    selected: bool,
    enabled: bool,
    t: &Tokens,
) -> Response {
    draw_styled_icon_button(
        ui,
        icon,
        label,
        selected,
        enabled,
        &ButtonStyle::tray_compact(),
        t,
    )
}

/// Outer height of every control in the main editor toolbar row.
pub const TOOLBAR_CONTROL_HEIGHT: f32 = 36.0;
/// Icon size used by main editor toolbar controls.
pub const TOOLBAR_ICON_DIM: f32 = 25.0;

/// Large tactile button (`36.0` px tall, `25.0` px icon) for the main editor toolbar row.
pub fn toolbar_icon_button(
    ui: &mut egui::Ui,
    icon: Icon,
    label: Option<&str>,
    selected: bool,
    enabled: bool,
    t: &Tokens,
) -> Response {
    draw_styled_icon_button(
        ui,
        icon,
        label,
        selected,
        enabled,
        &ButtonStyle::toolbar(),
        t,
    )
}

/// Tactile toolbar button that fits its label closely and truncates with an
/// ellipsis once it reaches `max_width`.
pub fn max_width_icon_button(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    max_width: f32,
    selected: bool,
    enabled: bool,
    t: &Tokens,
) -> Response {
    draw_styled_icon_button(
        ui,
        icon,
        Some(label),
        selected,
        enabled,
        &ButtonStyle::standard(Some(max_width)),
        t,
    )
}

#[derive(Clone, Copy)]
struct ButtonInteractState {
    selected: bool,
    enabled: bool,
    opts: RejectClickOptions,
    dynamic_color: Option<Color32>,
}

fn draw_styled_icon_button(
    ui: &mut egui::Ui,
    icon: Icon,
    label: Option<&str>,
    selected: bool,
    enabled: bool,
    style: &ButtonStyle,
    t: &Tokens,
) -> Response {
    draw_styled_icon_button_with_opts(
        ui,
        icon,
        label,
        ButtonInteractState {
            selected,
            enabled,
            opts: RejectClickOptions::default(),
            dynamic_color: None,
        },
        style,
        t,
    )
}

fn draw_styled_icon_button_with_opts(
    ui: &mut egui::Ui,
    icon: Icon,
    label: Option<&str>,
    state: ButtonInteractState,
    style: &ButtonStyle,
    t: &Tokens,
) -> Response {
    let selected = state.selected;
    let enabled = state.enabled;
    let icon_dim = style.icon_dim;
    let height = style.height;
    let (text_rest, text_muted_base) = if style.on_header {
        (t.header_fg, t.header_fg_muted)
    } else {
        (t.text, t.text_muted)
    };
    let base_color = if !enabled {
        text_muted_base.gamma_multiply(0.55)
    } else {
        text_rest
    };

    let (galley, width) = layout_button_label_and_width(ui, label, style, base_color);

    let sense = if enabled || state.opts.allow_reject_click {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = if let Some(explicit_id) = state.opts.explicit_id {
        let (_, space_rect) = ui.allocate_space(Vec2::new(width, height));
        (space_rect, ui.interact(space_rect, explicit_id, sense))
    } else {
        ui.allocate_exact_size(Vec2::new(width, height), sense)
    };
    if let Some(lbl) = label {
        response.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::Role::Button,
                enabled || state.opts.allow_reject_click,
                lbl,
            )
        });
    }
    if ui.is_rect_visible(rect) {
        let (shake_x, reject_t) =
            crate::motion::step_reject_shake(ui.ctx(), response.id).unwrap_or((0.0, 0.0));
        let paint_rect = rect.translate(Vec2::new(shake_x, 0.0));
        let painter = ui.painter();
        let hovered = enabled && response.hovered();
        let hover_t =
            crate::motion::hover_factor(ui.ctx(), response.id.with("hov"), hovered && !selected);
        let select_t = if enabled {
            crate::motion::hover_factor(ui.ctx(), response.id.with("sel"), selected)
        } else {
            0.0
        };
        let (hover_fill, active_fill, rest_stroke_base, hover_stroke, active_stroke, active_fg) =
            if style.on_header {
                (
                    t.header_control_hover,
                    t.header_active_bg,
                    Color32::TRANSPARENT,
                    Color32::TRANSPARENT,
                    Color32::TRANSPARENT,
                    t.header_active_fg,
                )
            } else {
                let (rest_s, hover_s) = if style.borderless_at_rest {
                    (Color32::TRANSPARENT, t.text_muted.gamma_multiply(0.42))
                } else {
                    (t.border, t.text_muted.gamma_multiply(0.5))
                };
                (
                    t.border.gamma_multiply(0.45),
                    t.accent_soft,
                    rest_s,
                    hover_s,
                    t.accent,
                    t.accent,
                )
            };
        let rest_fill = crate::motion::lerp_color(Color32::TRANSPARENT, hover_fill, hover_t);
        let base_fill = crate::motion::lerp_color(rest_fill, active_fill, select_t);
        let rest_stroke = crate::motion::lerp_color(rest_stroke_base, hover_stroke, hover_t);
        let base_stroke_color = crate::motion::lerp_color(rest_stroke, active_stroke, select_t);
        let (base_foreground, base_icon_foreground) = if !enabled {
            (base_color, if style.on_header {
                t.header_fg_muted.gamma_multiply(0.55)
            } else {
                t.icon_fg_muted.gamma_multiply(0.55)
            })
        } else if style.on_header && !t.is_dark && text_rest == Color32::WHITE {
            let quiet = text_rest.gamma_multiply(0.92);
            let hovered_fg = crate::motion::lerp_color(quiet, text_rest, hover_t);
            let c = crate::motion::lerp_color(hovered_fg, active_fg, select_t);
            (c, c)
        } else if style.on_header {
            let c = crate::motion::lerp_color(text_rest, active_fg, select_t);
            (c, c)
        } else {
            let text_c = crate::motion::lerp_color(text_rest, active_fg, select_t);
            let icon_active = if t.has_custom_icon_color {
                t.icon_fg
            } else {
                active_fg
            };
            let icon_c = crate::motion::lerp_color(t.icon_fg, icon_active, select_t);
            (text_c, icon_c)
        };
        let (fill, stroke_color, foreground) = crate::motion::lerp_reject_colors(
            base_fill,
            base_stroke_color,
            base_foreground,
            t,
            reject_t,
        );
        let (_, _, icon_foreground) = crate::motion::lerp_reject_colors(
            base_fill,
            base_stroke_color,
            base_icon_foreground,
            t,
            reject_t,
        );
        painter.rect_filled(paint_rect, CornerRadius::same(style.corner_radius), fill);
        if stroke_color.a() > 0 {
            let stroke = Stroke::new(
                crate::motion::lerp_f32(1.0, 1.5, select_t.max(reject_t * 0.5)),
                stroke_color,
            );
            painter.rect_stroke(
                paint_rect,
                CornerRadius::same(style.corner_radius),
                stroke,
                StrokeKind::Inside,
            );
        }

        let icon_rect = match &galley {
            Some(galley) => {
                let icon_rect = Rect::from_center_size(
                    pos2(
                        paint_rect.left() + style.pad_left + icon_dim * 0.5,
                        paint_rect.center().y,
                    ),
                    Vec2::splat(icon_dim),
                );
                let text_pos = pos2(
                    icon_rect.right() + style.gap,
                    paint_rect.center().y - galley.size().y * 0.5,
                );
                painter.galley_with_override_text_color(text_pos, galley.clone(), foreground);
                icon_rect
            }
            None => Rect::from_center_size(paint_rect.center(), Vec2::splat(icon_dim)),
        };
        paint_icon_styled(
            painter,
            icon_rect,
            icon,
            icon_foreground,
            selected,
            state.dynamic_color,
        );
    }
    if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

/// Size variant for [`sidebar_edge_button_sized`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SidebarEdgeSize {
    /// Standard `28.0` px pull-tab used by Home and Profile headers.
    #[default]
    Standard,
    /// Large `36.0` px pull-tab matching the main editor toolbar controls.
    Toolbar,
    /// Compact `44.0×36.0` px pull-tab used in vertical editor toolbar rails.
    ToolbarCompact,
}

#[derive(Clone, Copy, Debug)]
struct EdgeMetrics {
    height: f32,
    min_width: f32,
    pad_outer: f32,
    icon_dim: f32,
    icon_gap: f32,
    chevron_gap: f32,
    chevron_dim: f32,
    pad_inner: f32,
    font_size: f32,
    inner_radius: u8,
}

impl EdgeMetrics {
    fn chrome_with_label(&self) -> f32 {
        self.pad_outer
            + self.icon_dim
            + self.icon_gap
            + self.chevron_gap
            + self.chevron_dim
            + self.pad_inner
    }

    fn chrome_no_label(&self) -> f32 {
        self.pad_outer + self.icon_dim + self.chevron_gap + self.chevron_dim + self.pad_inner
    }
}

impl SidebarEdgeSize {
    const fn metrics(self) -> EdgeMetrics {
        match self {
            Self::Standard => EdgeMetrics {
                height: 28.0,
                min_width: 36.0,
                pad_outer: 9.0,
                icon_dim: 14.0,
                icon_gap: 5.0,
                chevron_gap: 4.0,
                chevron_dim: 12.0,
                pad_inner: 8.0,
                font_size: 12.0,
                inner_radius: 14,
            },
            Self::Toolbar => EdgeMetrics {
                height: TOOLBAR_CONTROL_HEIGHT,
                min_width: 44.0,
                pad_outer: 11.0,
                icon_dim: 20.0,
                icon_gap: 6.0,
                chevron_gap: 4.0,
                chevron_dim: 14.0,
                pad_inner: 9.0,
                font_size: 13.0,
                inner_radius: 18,
            },
            Self::ToolbarCompact => EdgeMetrics {
                height: TOOLBAR_CONTROL_HEIGHT,
                min_width: 44.0,
                pad_outer: 7.0,
                icon_dim: 18.0,
                icon_gap: 4.0,
                chevron_gap: 2.0,
                chevron_dim: 12.0,
                pad_inner: 5.0,
                font_size: 12.0,
                inner_radius: 18,
            },
        }
    }
}

/// Which window edge a flush sidebar drawer pull-tab attaches to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SidebarEdge {
    Left,
    Right,
}

/// Visual and behavioral configuration for [`sidebar_edge_button`].
#[derive(Clone, Copy, Debug)]
pub struct SidebarEdgeButtonSpec<'a> {
    pub edge: SidebarEdge,
    pub icon: Icon,
    pub label: &'a str,
    pub max_width: Option<f32>,
    pub open: bool,
    pub enabled: bool,
}

fn layout_sidebar_edge_button(
    ui: &egui::Ui,
    label: &str,
    max_width: Option<f32>,
    text_color: Color32,
    m: &EdgeMetrics,
) -> (Option<std::sync::Arc<egui::Galley>>, f32) {
    let chrome_with_label = m.chrome_with_label();
    let chrome_no_label = m.chrome_no_label();
    let max_width = max_width
        .filter(|w| w.is_finite())
        .map(|w| w.max(m.min_width));
    let show_label =
        !label.is_empty() && max_width.is_none_or(|limit| limit >= chrome_with_label + 12.0);
    let galley = if show_label {
        let font = FontId::proportional(m.font_size);
        Some(match max_width {
            Some(limit_w) => {
                let max_text_w = (limit_w - chrome_with_label).max(12.0);
                let mut job = egui::text::LayoutJob::single_section(
                    label.to_string(),
                    egui::TextFormat {
                        font_id: font,
                        color: text_color,
                        ..Default::default()
                    },
                );
                job.wrap.max_width = max_text_w;
                job.wrap.max_rows = 1;
                job.wrap.break_anywhere = true;
                job.wrap.overflow_character = Some('…');
                ui.painter().layout_job(job)
            }
            None => ui
                .painter()
                .layout_no_wrap(label.to_string(), font, text_color),
        })
    } else {
        None
    };

    let width = match (max_width, &galley) {
        (Some(limit_w), Some(galley)) => (chrome_with_label + galley.size().x)
            .min(limit_w)
            .max(m.min_width),
        (Some(limit_w), None) => chrome_no_label.min(limit_w).max(m.min_width),
        (None, Some(galley)) => (chrome_with_label + galley.size().x).max(m.min_width),
        (None, None) => chrome_no_label.max(m.min_width),
    };

    (galley, width)
}

/// Measures the rendered width of a [`sidebar_edge_button`].
pub fn sidebar_edge_button_width(ui: &egui::Ui, label: &str, max_width: Option<f32>) -> f32 {
    sidebar_edge_button_sized_width(ui, label, max_width, SidebarEdgeSize::Standard)
}

/// Measures the rendered width of a [`sidebar_edge_button_sized`].
pub fn sidebar_edge_button_sized_width(
    ui: &egui::Ui,
    label: &str,
    max_width: Option<f32>,
    size: SidebarEdgeSize,
) -> f32 {
    layout_sidebar_edge_button(ui, label, max_width, Color32::BLACK, &size.metrics()).1
}

struct SidebarEdgeChromeDraw<'a> {
    rect: Rect,
    edge: SidebarEdge,
    hover_t: f32,
    open_t: f32,
    on_header: bool,
    m: &'a EdgeMetrics,
}

fn paint_sidebar_edge_chrome(
    painter: &egui::Painter,
    chrome: &SidebarEdgeChromeDraw<'_>,
    t: &Tokens,
) {
    let rect = chrome.rect;
    let hover_t = chrome.hover_t;
    let open_t = chrome.open_t;
    let m = chrome.m;
    let (hover_fill, active_fill) = if chrome.on_header {
        (t.header_control_hover, t.header_active_bg)
    } else {
        (t.border.gamma_multiply(0.45), t.accent_soft)
    };
    let closed_fill = crate::motion::lerp_color(Color32::TRANSPARENT, hover_fill, hover_t);
    let fill = crate::motion::lerp_color(closed_fill, active_fill, open_t);

    let (draw_rect, radii) = match chrome.edge {
        SidebarEdge::Left => (
            Rect::from_min_max(pos2(rect.left() - 2.0, rect.top()), rect.max),
            CornerRadius {
                nw: 0,
                sw: 0,
                ne: m.inner_radius,
                se: m.inner_radius,
            },
        ),
        SidebarEdge::Right => (
            Rect::from_min_max(rect.min, pos2(rect.right() + 2.0, rect.bottom())),
            CornerRadius {
                nw: m.inner_radius,
                sw: m.inner_radius,
                ne: 0,
                se: 0,
            },
        ),
    };

    let clipped = painter.with_clip_rect(painter.clip_rect().intersect(rect));
    clipped.rect_filled(draw_rect, radii, fill);
}

struct SidebarEdgeContentDraw<'a> {
    rect: Rect,
    spec: &'a SidebarEdgeButtonSpec<'a>,
    galley: Option<&'a std::sync::Arc<egui::Galley>>,
    hover_t: f32,
    open_t: f32,
    on_header: bool,
    m: EdgeMetrics,
}

fn paint_sidebar_edge_contents(
    painter: &egui::Painter,
    draw: &SidebarEdgeContentDraw<'_>,
    t: &Tokens,
) {
    let m = &draw.m;
    let rect = draw.rect;
    let spec = draw.spec;
    let cy = rect.center().y;
    let (rest_fg, muted_fg, open_fg, chev_hover_fg) = if draw.on_header {
        (
            t.header_fg,
            t.header_fg_muted,
            t.header_active_fg,
            if t.is_dark && !t.has_custom_icon_color {
                t.accent
            } else {
                t.header_fg
            },
        )
    } else {
        (t.text, t.text_muted, t.accent, t.accent)
    };
    let foreground = if !spec.enabled {
        muted_fg.gamma_multiply(0.55)
    } else {
        crate::motion::lerp_color(rest_fg, open_fg, draw.open_t)
    };
    let icon_foreground = if draw.on_header || !t.has_custom_icon_color {
        foreground
    } else if !spec.enabled {
        t.icon_fg_muted.gamma_multiply(0.55)
    } else {
        t.icon_fg
    };
    let chevron_color = if !spec.enabled {
        if draw.on_header || !t.has_custom_icon_color {
            muted_fg.gamma_multiply(0.45)
        } else {
            t.icon_fg_muted.gamma_multiply(0.45)
        }
    } else if !draw.on_header && t.has_custom_icon_color {
        crate::motion::lerp_color(t.icon_fg_muted, t.icon_fg, draw.hover_t.max(draw.open_t))
    } else {
        let rest_chev = crate::motion::lerp_color(muted_fg, chev_hover_fg, draw.hover_t);
        crate::motion::lerp_color(rest_chev, open_fg, draw.open_t)
    };

    let (chevron_icon, nudge_x) = match (spec.edge, spec.open) {
        (SidebarEdge::Left, false) => (Icon::NextPage, 1.5 * draw.hover_t),
        (SidebarEdge::Left, true) => (Icon::PrevPage, -1.5 * draw.hover_t),
        (SidebarEdge::Right, false) => (Icon::PrevPage, -1.5 * draw.hover_t),
        (SidebarEdge::Right, true) => (Icon::NextPage, 1.5 * draw.hover_t),
    };

    let (icon_rect, chevron_rect, text_clip_max_x) = match spec.edge {
        SidebarEdge::Left => {
            let icon_cx = rect.left() + m.pad_outer + m.icon_dim * 0.5;
            let chevron_cx = rect.right() - m.pad_inner - m.chevron_dim * 0.5 + nudge_x;
            let icon_rect = Rect::from_center_size(pos2(icon_cx, cy), Vec2::splat(m.icon_dim));
            let chevron_rect =
                Rect::from_center_size(pos2(chevron_cx, cy), Vec2::splat(m.chevron_dim));
            let clip_max_x = (rect.right() - m.pad_inner - m.chevron_dim + nudge_x.min(0.0) - 2.0)
                .max(icon_rect.right());
            (icon_rect, chevron_rect, clip_max_x)
        }
        SidebarEdge::Right => {
            let chevron_cx = rect.left() + m.pad_inner + m.chevron_dim * 0.5 + nudge_x;
            let icon_cx =
                rect.left() + m.pad_inner + m.chevron_dim + m.chevron_gap + m.icon_dim * 0.5;
            let chevron_rect =
                Rect::from_center_size(pos2(chevron_cx, cy), Vec2::splat(m.chevron_dim));
            let icon_rect = Rect::from_center_size(pos2(icon_cx, cy), Vec2::splat(m.icon_dim));
            let clip_max_x = (rect.right() - m.pad_outer + 2.0).max(icon_rect.right());
            (icon_rect, chevron_rect, clip_max_x)
        }
    };

    let content_painter = painter.with_clip_rect(painter.clip_rect().intersect(rect));
    paint_icon(&content_painter, icon_rect, spec.icon, icon_foreground);
    if let Some(galley) = draw.galley {
        let text_x = icon_rect.right() + m.icon_gap;
        let text_pos = pos2(text_x, cy - galley.size().y * 0.5);
        let text_clip = Rect::from_min_max(
            pos2(text_x - 1.0, rect.top()),
            pos2(text_clip_max_x, rect.bottom()),
        );
        let text_painter = painter.with_clip_rect(painter.clip_rect().intersect(text_clip));
        text_painter.galley_with_override_text_color(text_pos, (*galley).clone(), foreground);
    }
    paint_icon(&content_painter, chevron_rect, chevron_icon, chevron_color);
}

/// Flush-to-edge sidebar pull-tab toggle button with docked anchor rail,
/// rounded inner half-pill end, optional truncated label, and directional chevron.
pub fn sidebar_edge_button(
    ui: &mut egui::Ui,
    spec: SidebarEdgeButtonSpec<'_>,
    t: &Tokens,
) -> Response {
    sidebar_edge_button_sized(ui, spec, SidebarEdgeSize::Standard, t)
}

/// [`sidebar_edge_button`] rendered at an explicit [`SidebarEdgeSize`].
pub fn sidebar_edge_button_sized(
    ui: &mut egui::Ui,
    spec: SidebarEdgeButtonSpec<'_>,
    size: SidebarEdgeSize,
    t: &Tokens,
) -> Response {
    let m = size.metrics();
    let on_header = matches!(
        size,
        SidebarEdgeSize::Toolbar | SidebarEdgeSize::ToolbarCompact
    );
    let base_color = if !spec.enabled {
        if on_header {
            t.header_fg_muted.gamma_multiply(0.55)
        } else {
            t.text_muted.gamma_multiply(0.55)
        }
    } else if on_header {
        t.header_fg
    } else {
        t.text
    };
    let (galley, width) =
        layout_sidebar_edge_button(ui, spec.label, spec.max_width, base_color, &m);

    let sense = if spec.enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, m.height), sense);
    if ui.is_rect_visible(rect) {
        let hovered = spec.enabled && response.hovered();
        let hover_t = crate::motion::hover_factor(ui.ctx(), response.id.with("hov"), hovered);
        let open_t = if spec.enabled {
            crate::motion::hover_factor(ui.ctx(), response.id.with("open"), spec.open)
        } else {
            0.0
        };
        let painter = ui.painter();
        paint_sidebar_edge_chrome(
            painter,
            &SidebarEdgeChromeDraw {
                rect,
                edge: spec.edge,
                hover_t,
                open_t,
                on_header,
                m: &m,
            },
            t,
        );
        paint_sidebar_edge_contents(
            painter,
            &SidebarEdgeContentDraw {
                rect,
                spec: &spec,
                galley: galley.as_ref(),
                hover_t,
                open_t,
                on_header,
                m,
            },
            t,
        );
    }
    if spec.enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

/// Layout strategy for [`segmented_switch`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SwitchLayout {
    /// Inline compact switch (`28.0` px tall) hugging its segment labels and icons.
    Compact,
    /// Inline floating-tray switch (`32.0` px tall) proportionally scaled for the context tray.
    TrayCompact,
    /// Inline main-toolbar switch (`36.0` px tall) with large `25.0` px icons.
    Toolbar,
    /// Full-width switch dividing `ui.available_width()` equally across all segments (`32.0` px tall).
    EqualWidth,
}

struct SwitchMetrics {
    track_h: f32,
    track_radius: u8,
    pill_radius: u8,
    font_size: f32,
    icon_dim: f32,
    pad_x: f32,
    gap: f32,
    equal_width: bool,
}

impl SwitchLayout {
    const fn metrics(self) -> SwitchMetrics {
        match self {
            Self::Compact => SwitchMetrics {
                track_h: 28.0,
                track_radius: 7,
                pill_radius: 5,
                font_size: 11.8,
                icon_dim: 14.0,
                pad_x: 7.0,
                gap: 4.5,
                equal_width: false,
            },
            Self::TrayCompact => SwitchMetrics {
                track_h: 32.0,
                track_radius: 8,
                pill_radius: 6,
                font_size: 13.0,
                icon_dim: 16.0,
                pad_x: 8.5,
                gap: 5.5,
                equal_width: false,
            },
            Self::Toolbar => SwitchMetrics {
                track_h: TOOLBAR_CONTROL_HEIGHT,
                track_radius: 9,
                pill_radius: 8,
                font_size: 13.0,
                icon_dim: TOOLBAR_ICON_DIM,
                pad_x: 8.0,
                gap: 5.5,
                equal_width: false,
            },
            Self::EqualWidth => SwitchMetrics {
                track_h: 32.0,
                track_radius: 8,
                pill_radius: 6,
                font_size: 12.0,
                icon_dim: 14.0,
                pad_x: 7.0,
                gap: 4.5,
                equal_width: true,
            },
        }
    }
}

/// One mutually exclusive option rendered inside [`segmented_switch`].
#[derive(Clone, Copy, Debug)]
pub struct SwitchOption<'a> {
    pub icon: Option<Icon>,
    pub label: Option<&'a str>,
    pub tooltip: &'a str,
    pub enabled: bool,
    pub dynamic_color: Option<Color32>,
}

impl<'a> SwitchOption<'a> {
    pub const fn new(
        icon: Option<Icon>,
        label: Option<&'a str>,
        tooltip: &'a str,
        enabled: bool,
    ) -> Self {
        Self {
            icon,
            label,
            tooltip,
            enabled,
            dynamic_color: None,
        }
    }

    /// Attaches a live color used to tint the primary color of color-capable tool icons.
    #[must_use]
    pub const fn with_dynamic_color(mut self, color: Option<Color32>) -> Self {
        self.dynamic_color = color;
        self
    }
}

struct MeasuredSegment {
    galley: Option<std::sync::Arc<egui::Galley>>,
    compact_width: f32,
}

fn measure_switch_segment(
    ui: &egui::Ui,
    opt: &SwitchOption<'_>,
    metrics: &SwitchMetrics,
    seg_h: f32,
) -> MeasuredSegment {
    let galley = opt.label.filter(|txt| !txt.is_empty()).map(|txt| {
        ui.painter().layout_no_wrap(
            txt.to_string(),
            FontId::proportional(metrics.font_size),
            Color32::WHITE,
        )
    });
    let compact_width = match (opt.icon.is_some(), &galley) {
        (true, Some(g)) => {
            (metrics.pad_x + metrics.icon_dim + metrics.gap + g.size().x + metrics.pad_x).max(seg_h)
        }
        (true, None) => seg_h,
        (false, Some(g)) => (metrics.pad_x + 2.0 + g.size().x + metrics.pad_x + 2.0).max(34.0),
        (false, None) => seg_h,
    };
    MeasuredSegment {
        galley,
        compact_width,
    }
}

struct SegmentContentDraw<'a> {
    seg_rect: Rect,
    icon: Option<Icon>,
    galley: Option<&'a std::sync::Arc<egui::Galley>>,
    fg: Color32,
    icon_fg: Color32,
    active: bool,
    dynamic_color: Option<Color32>,
}

fn paint_switch_segment_content(
    painter: &egui::Painter,
    draw: &SegmentContentDraw<'_>,
    metrics: &SwitchMetrics,
) {
    let icon_dim = metrics.icon_dim;
    let gap = metrics.gap;
    let cy = draw.seg_rect.center().y;
    let p = painter.with_clip_rect(draw.seg_rect.shrink2(Vec2::new(2.0, 0.0)));
    match (draw.icon, draw.galley) {
        (Some(icon), Some(g)) => {
            let total_w = icon_dim + gap + g.size().x;
            if total_w <= draw.seg_rect.width() - 4.0 {
                let start_x = draw.seg_rect.center().x - total_w * 0.5;
                let icon_rect = Rect::from_center_size(
                    pos2(start_x + icon_dim * 0.5, cy),
                    Vec2::splat(icon_dim),
                );
                paint_icon_styled(
                    &p,
                    icon_rect,
                    icon,
                    draw.icon_fg,
                    draw.active,
                    draw.dynamic_color,
                );
                let text_pos = pos2(start_x + icon_dim + gap, cy - g.size().y * 0.5);
                p.galley_with_override_text_color(text_pos, g.clone(), draw.fg);
            } else if g.size().x <= draw.seg_rect.width() - 4.0 {
                let text_pos = pos2(
                    draw.seg_rect.center().x - g.size().x * 0.5,
                    cy - g.size().y * 0.5,
                );
                p.galley_with_override_text_color(text_pos, g.clone(), draw.fg);
            } else {
                let icon_rect =
                    Rect::from_center_size(draw.seg_rect.center(), Vec2::splat(icon_dim));
                paint_icon_styled(
                    &p,
                    icon_rect,
                    icon,
                    draw.icon_fg,
                    draw.active,
                    draw.dynamic_color,
                );
            }
        }
        (Some(icon), None) => {
            let icon_rect = Rect::from_center_size(draw.seg_rect.center(), Vec2::splat(icon_dim));
            paint_icon_styled(
                &p,
                icon_rect,
                icon,
                draw.icon_fg,
                draw.active,
                draw.dynamic_color,
            );
        }
        (None, Some(g)) => {
            let text_pos = pos2(
                draw.seg_rect.center().x - g.size().x * 0.5,
                cy - g.size().y * 0.5,
            );
            p.galley_with_override_text_color(text_pos, g.clone(), draw.fg);
        }
        (None, None) => {}
    }
}

fn compute_switch_track_width(
    ui: &egui::Ui,
    measured: &[MeasuredSegment],
    metrics: &SwitchMetrics,
    track_pad: f32,
    gaps_total: f32,
) -> f32 {
    let n = measured.len();
    if metrics.equal_width {
        ui.available_width().max(n as f32 * 20.0)
    } else {
        let sum_w: f32 = measured.iter().map(|m| m.compact_width).sum();
        track_pad * 2.0 + sum_w + gaps_total
    }
}

const SWITCH_DIVIDER_WIDTH: f32 = 12.0;

fn count_valid_dividers(n: usize, dividers_after: &[usize]) -> usize {
    if n < 2 {
        return 0;
    }
    (0..n - 1)
        .filter(|idx| dividers_after.contains(idx))
        .count()
}

/// Measures the exact rendered track width of a [`segmented_switch`].
pub fn segmented_switch_width(
    ui: &egui::Ui,
    options: &[SwitchOption<'_>],
    layout: SwitchLayout,
) -> f32 {
    segmented_switch_width_with_dividers(ui, options, layout, &[])
}

/// Measures the exact rendered width of a [`segmented_switch_with_dividers`].
pub fn segmented_switch_width_with_dividers(
    ui: &egui::Ui,
    options: &[SwitchOption<'_>],
    layout: SwitchLayout,
    dividers_after: &[usize],
) -> f32 {
    if options.is_empty() {
        return 0.0;
    }
    let metrics = layout.metrics();
    let track_pad = 2.0_f32;
    let seg_gap = 2.0_f32;
    let seg_h = metrics.track_h - track_pad * 2.0;
    let measured: Vec<MeasuredSegment> = options
        .iter()
        .map(|opt| measure_switch_segment(ui, opt, &metrics, seg_h))
        .collect();
    let divider_count = count_valid_dividers(options.len(), dividers_after);
    let gaps_total = seg_gap * options.len().saturating_sub(1) as f32
        + SWITCH_DIVIDER_WIDTH * divider_count as f32;
    compute_switch_track_width(ui, &measured, &metrics, track_pad, gaps_total)
}

struct SwitchPalette {
    track_bg: Color32,
    track_border: Color32,
    active_fill: Color32,
    active_border: Color32,
    fg_muted: Color32,
    fg_rest: Color32,
    active_fg: Color32,
    on_header: bool,
}

impl SwitchPalette {
    fn for_layout(layout: SwitchLayout, t: &Tokens) -> Self {
        let on_header = matches!(layout, SwitchLayout::Toolbar);
        if on_header {
            let active_border = if t.is_dark {
                t.accent
            } else {
                t.header_active_fg
            };
            Self {
                track_bg: t.header_track_bg,
                track_border: t.header_border,
                active_fill: t.header_active_bg,
                active_border,
                fg_muted: t.header_fg_muted,
                fg_rest: t.header_fg,
                active_fg: t.header_active_fg,
                on_header: true,
            }
        } else {
            Self {
                track_bg: t.toolbar_bg,
                track_border: t.border,
                active_fill: t.accent_soft,
                active_border: t.accent,
                fg_muted: t.text_muted,
                fg_rest: t.text,
                active_fg: t.accent,
                on_header: false,
            }
        }
    }
}

struct SwitchPaintCtx<'a> {
    track_id: egui::Id,
    track_rect: Rect,
    seg_rects: &'a [Rect],
    divider_xs: &'a [f32],
    options: &'a [SwitchOption<'a>],
    measured: &'a [MeasuredSegment],
    active: Option<usize>,
    hovered_flags: &'a [bool],
    metrics: &'a SwitchMetrics,
    layout: SwitchLayout,
}

fn interact_switch_segments(
    ui: &mut egui::Ui,
    track_id: egui::Id,
    options: &[SwitchOption<'_>],
    seg_rects: &[Rect],
) -> (Option<usize>, Vec<bool>) {
    let mut clicked = None;
    let mut hovered_flags = Vec::with_capacity(options.len());
    for (idx, opt) in options.iter().enumerate() {
        let seg_id = track_id.with(("seg", idx));
        let sense = if opt.enabled {
            Sense::click()
        } else {
            Sense::hover()
        };
        let mut resp = ui.interact(seg_rects[idx], seg_id, sense);
        if opt.enabled {
            resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
        }
        if !opt.tooltip.is_empty() {
            resp = resp.on_hover_text(opt.tooltip);
        }
        if opt.enabled && resp.clicked() {
            clicked = Some(idx);
        }
        hovered_flags.push(opt.enabled && resp.hovered());
    }
    (clicked, hovered_flags)
}

fn animate_active_pill(
    ctx: &egui::Context,
    track_id: egui::Id,
    track_rect: Rect,
    target_r: Rect,
    animate_y: bool,
) -> Rect {
    let rel_x0 = target_r.left() - track_rect.left();
    let rel_x1 = target_r.right() - track_rect.left();
    let anim_x0 = track_rect.left()
        + ctx.animate_value_with_time(
            track_id.with("pill_x0"),
            rel_x0,
            crate::motion::MICRO_DURATION_S,
        );
    let anim_x1 = track_rect.left()
        + ctx.animate_value_with_time(
            track_id.with("pill_x1"),
            rel_x1,
            crate::motion::MICRO_DURATION_S,
        );
    if !animate_y {
        return Rect::from_min_max(
            pos2(anim_x0, target_r.top()),
            pos2(anim_x1, target_r.bottom()),
        );
    }
    let rel_y0 = target_r.top() - track_rect.top();
    let rel_y1 = target_r.bottom() - track_rect.top();
    let anim_y0 = track_rect.top()
        + ctx.animate_value_with_time(
            track_id.with("pill_y0"),
            rel_y0,
            crate::motion::MICRO_DURATION_S,
        );
    let anim_y1 = track_rect.top()
        + ctx.animate_value_with_time(
            track_id.with("pill_y1"),
            rel_y1,
            crate::motion::MICRO_DURATION_S,
        );
    Rect::from_min_max(pos2(anim_x0, anim_y0), pos2(anim_x1, anim_y1))
}

fn paint_switch_track_and_segments(
    ui: &egui::Ui,
    paint: &SwitchPaintCtx<'_>,
    animate_y: bool,
    t: &Tokens,
) {
    if !ui.is_rect_visible(paint.track_rect) {
        return;
    }
    let pal = SwitchPalette::for_layout(paint.layout, t);
    let p = ui.painter();
    if !pal.on_header {
        p.rect(
            paint.track_rect,
            CornerRadius::same(paint.metrics.track_radius),
            pal.track_bg,
            Stroke::new(1.0, pal.track_border),
            StrokeKind::Inside,
        );
    }

    if !paint.divider_xs.is_empty() {
        let div_color = if pal.on_header {
            crate::theme::header_hairline(t)
        } else {
            t.border.gamma_multiply(0.75)
        };
        let pad_y = if paint.track_rect.height() > 30.0 {
            8.0
        } else {
            6.0
        };
        for &div_x in paint.divider_xs {
            p.line_segment(
                [
                    pos2(div_x, paint.track_rect.top() + pad_y),
                    pos2(div_x, paint.track_rect.bottom() - pad_y),
                ],
                Stroke::new(1.0, div_color),
            );
        }
    }

    for (idx, opt) in paint.options.iter().enumerate() {
        let is_active = paint.active == Some(idx);
        let hover_t = crate::motion::hover_factor(
            ui.ctx(),
            paint.track_id.with(("hov", idx)),
            paint.hovered_flags[idx] && !is_active,
        );
        if opt.enabled && hover_t > 0.02 {
            let hov_fill = if pal.on_header {
                t.header_control_hover.gamma_multiply(hover_t)
            } else {
                t.border.gamma_multiply(0.35 * hover_t)
            };
            p.rect_filled(
                paint.seg_rects[idx],
                CornerRadius::same(paint.metrics.pill_radius),
                hov_fill,
            );
        }
    }

    if let Some(active_idx) = paint.active.filter(|&i| i < paint.options.len()) {
        let pill_rect = animate_active_pill(
            ui.ctx(),
            paint.track_id,
            paint.track_rect,
            paint.seg_rects[active_idx],
            animate_y,
        );
        if pal.on_header {
            p.rect_filled(
                pill_rect,
                CornerRadius::same(paint.metrics.pill_radius),
                pal.active_fill,
            );
        } else {
            p.rect(
                pill_rect,
                CornerRadius::same(paint.metrics.pill_radius),
                pal.active_fill,
                Stroke::new(1.2, pal.active_border),
                StrokeKind::Inside,
            );
        }
    }

    for (idx, opt) in paint.options.iter().enumerate() {
        let is_active = paint.active == Some(idx);
        let fg = if !opt.enabled {
            pal.fg_muted.gamma_multiply(0.55)
        } else {
            let select_t =
                crate::motion::hover_factor(ui.ctx(), paint.track_id.with(("sel", idx)), is_active);
            let hover_t = crate::motion::hover_factor(
                ui.ctx(),
                paint.track_id.with(("hov", idx)),
                paint.hovered_flags[idx] && !is_active,
            );
            let rest_fg = if pal.on_header && !t.is_dark {
                pal.fg_rest.gamma_multiply(0.90)
            } else {
                let mix = if pal.on_header { 0.7 } else { 0.35 };
                crate::motion::lerp_color(pal.fg_muted, pal.fg_rest, mix)
            };
            let hovered_fg = crate::motion::lerp_color(rest_fg, pal.fg_rest, hover_t);
            crate::motion::lerp_color(hovered_fg, pal.active_fg, select_t)
        };
        let icon_fg = if !pal.on_header && t.has_custom_icon_color {
            if !opt.enabled {
                t.icon_fg_muted.gamma_multiply(0.55)
            } else {
                t.icon_fg
            }
        } else {
            fg
        };
        paint_switch_segment_content(
            p,
            &SegmentContentDraw {
                seg_rect: paint.seg_rects[idx],
                icon: opt.icon,
                galley: paint.measured[idx].galley.as_ref(),
                fg,
                icon_fg,
                active: is_active,
                dynamic_color: opt.dynamic_color,
            },
            paint.metrics,
        );
    }
}

/// Renders an animated segmented switch for 2, 3, or more mutually exclusive options.
///
/// Returns `(clicked_index, track_response)` so callers can handle both switching and
/// optional re-click actions while animating the active pill smoothly across segments.
pub fn segmented_switch(
    ui: &mut egui::Ui,
    id_salt: impl egui::AsIdSalt,
    options: &[SwitchOption<'_>],
    active: Option<usize>,
    layout: SwitchLayout,
    t: &Tokens,
) -> (Option<usize>, Response) {
    segmented_switch_with_dividers(ui, id_salt, options, active, layout, &[], t)
}

/// Renders an animated segmented switch with subtle vertical hairline dividers inserted
/// after each segment index listed in `dividers_after`.
pub fn segmented_switch_with_dividers(
    ui: &mut egui::Ui,
    id_salt: impl egui::AsIdSalt,
    options: &[SwitchOption<'_>],
    active: Option<usize>,
    layout: SwitchLayout,
    dividers_after: &[usize],
    t: &Tokens,
) -> (Option<usize>, Response) {
    if options.is_empty() {
        let (_, empty_resp) = ui.allocate_exact_size(Vec2::ZERO, Sense::hover());
        return (None, empty_resp);
    }

    let metrics = layout.metrics();
    let track_h = metrics.track_h;
    let track_pad = 2.0_f32;
    let seg_gap = 2.0_f32;
    let seg_h = track_h - track_pad * 2.0;

    let measured: Vec<MeasuredSegment> = options
        .iter()
        .map(|opt| measure_switch_segment(ui, opt, &metrics, seg_h))
        .collect();

    let n = options.len();
    let divider_count = count_valid_dividers(n, dividers_after);
    let gaps_total =
        seg_gap * n.saturating_sub(1) as f32 + SWITCH_DIVIDER_WIDTH * divider_count as f32;
    let track_w = compute_switch_track_width(ui, &measured, &metrics, track_pad, gaps_total);
    let inner_track_w = (track_w - track_pad * 2.0 - gaps_total).max(20.0);
    let equal_seg_w = inner_track_w / n as f32;
    let max_compact_w = measured
        .iter()
        .map(|m| m.compact_width)
        .fold(0.0_f32, f32::max);
    let sum_compact_w: f32 = measured.iter().map(|m| m.compact_width).sum();
    let use_proportional = metrics.equal_width && max_compact_w > equal_seg_w + 0.5;

    let track_id = ui.make_persistent_id(id_salt);
    let (track_rect, track_resp) =
        ui.allocate_exact_size(Vec2::new(track_w, track_h), Sense::hover());

    let mut seg_rects = Vec::with_capacity(n);
    let mut divider_xs = Vec::with_capacity(divider_count);
    let mut x = track_rect.left() + track_pad;
    let seg_top = track_rect.top() + track_pad;
    for (idx, item) in measured.iter().enumerate() {
        let w = if use_proportional {
            if sum_compact_w <= inner_track_w {
                item.compact_width + (inner_track_w - sum_compact_w) / n as f32
            } else if sum_compact_w > 0.0 {
                inner_track_w * (item.compact_width / sum_compact_w)
            } else {
                equal_seg_w
            }
        } else if metrics.equal_width {
            equal_seg_w
        } else {
            item.compact_width
        };
        seg_rects.push(Rect::from_min_size(pos2(x, seg_top), Vec2::new(w, seg_h)));
        x += w + seg_gap;
        if idx + 1 < n && dividers_after.contains(&idx) {
            divider_xs.push(x - seg_gap * 0.5 + SWITCH_DIVIDER_WIDTH * 0.5);
            x += SWITCH_DIVIDER_WIDTH;
        }
    }

    let (clicked, hovered_flags) = interact_switch_segments(ui, track_id, options, &seg_rects);
    paint_switch_track_and_segments(
        ui,
        &SwitchPaintCtx {
            track_id,
            track_rect,
            seg_rects: &seg_rects,
            divider_xs: &divider_xs,
            options,
            measured: &measured,
            active,
            hovered_flags: &hovered_flags,
            metrics: &metrics,
            layout,
        },
        false,
        t,
    );

    (clicked, track_resp)
}

/// Measures the exact rendered size of [`segmented_switch_grid`] for `count` items in `cols` columns.
pub fn segmented_switch_grid_size(count: usize, cols: usize, layout: SwitchLayout) -> Vec2 {
    if count == 0 {
        return Vec2::ZERO;
    }
    let metrics = layout.metrics();
    let cols = cols.max(1);
    let rows = count.div_ceil(cols);
    let track_pad = 2.0_f32;
    let seg_gap = 2.0_f32;
    let seg_size = (metrics.track_h - track_pad * 2.0).max(16.0);
    let w = track_pad * 2.0 + cols as f32 * seg_size + cols.saturating_sub(1) as f32 * seg_gap;
    let h = track_pad * 2.0 + rows as f32 * seg_size + rows.saturating_sub(1) as f32 * seg_gap;
    Vec2::new(w, h)
}

/// Renders an icon-grid segmented switch (`1×N` vertical or `2×N` compact rail) with smooth 2D pill glide.
pub fn segmented_switch_grid(
    ui: &mut egui::Ui,
    id_salt: impl egui::AsIdSalt,
    options: &[SwitchOption<'_>],
    active: Option<usize>,
    cols: usize,
    layout: SwitchLayout,
    t: &Tokens,
) -> (Option<usize>, Response) {
    if options.is_empty() {
        let (_, empty_resp) = ui.allocate_exact_size(Vec2::ZERO, Sense::hover());
        return (None, empty_resp);
    }
    let metrics = layout.metrics();
    let cols = cols.max(1);
    let track_pad = 2.0_f32;
    let seg_gap = 2.0_f32;
    let seg_size = (metrics.track_h - track_pad * 2.0).max(16.0);
    let track_size = segmented_switch_grid_size(options.len(), cols, layout);

    let measured: Vec<MeasuredSegment> = options
        .iter()
        .map(|opt| measure_switch_segment(ui, opt, &metrics, seg_size))
        .collect();

    let track_id = ui.make_persistent_id(id_salt);
    let (track_rect, track_resp) = ui.allocate_exact_size(track_size, Sense::hover());
    let mut seg_rects = Vec::with_capacity(options.len());
    for idx in 0..options.len() {
        let col = idx % cols;
        let row = idx / cols;
        let x = track_rect.left() + track_pad + col as f32 * (seg_size + seg_gap);
        let y = track_rect.top() + track_pad + row as f32 * (seg_size + seg_gap);
        seg_rects.push(Rect::from_min_size(pos2(x, y), Vec2::splat(seg_size)));
    }

    let (clicked, hovered_flags) = interact_switch_segments(ui, track_id, options, &seg_rects);
    paint_switch_track_and_segments(
        ui,
        &SwitchPaintCtx {
            track_id,
            track_rect,
            seg_rects: &seg_rects,
            divider_xs: &[],
            options,
            measured: &measured,
            active,
            hovered_flags: &hovered_flags,
            metrics: &metrics,
            layout,
        },
        true,
        t,
    );

    (clicked, track_resp)
}

/// Renders a compact Lucide close/remove icon button (used inside tag and template chips).
pub fn chip_close_button(ui: &mut egui::Ui, tooltip: &str, color: Color32, t: &Tokens) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::click());
    if ui.is_rect_visible(rect) {
        if resp.hovered() {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(4), t.border.gamma_multiply(0.45));
        }
        let fg = if resp.hovered() { t.text } else { color };
        paint_icon(ui.painter(), rect.shrink(2.5), Icon::Close, fg);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tooltip)
}

/// Renders an animated boolean pill toggle switch (`36x20`) styled with active theme tokens.
pub fn toggle_switch(
    ui: &mut egui::Ui,
    id_salt: impl egui::AsIdSalt,
    on: &mut bool,
    enabled: bool,
    t: &Tokens,
) -> Response {
    let interactive = enabled && ui.is_enabled();
    let sense = if interactive {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, mut resp) = ui.allocate_exact_size(Vec2::new(36.0, 20.0), sense);
    if interactive && resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, interactive, *on, ""));

    if ui.is_rect_visible(rect) {
        let anim_t = ui.ctx().animate_value_with_time(
            ui.make_persistent_id(id_salt),
            if *on { 1.0 } else { 0.0 },
            crate::motion::MICRO_DURATION_S,
        );
        // When `!ui.is_enabled()`, an outer `add_enabled_ui(false, ...)` already fades painter opacity.
        let alpha = if !ui.is_enabled() || enabled {
            1.0
        } else {
            0.55
        };
        let track_fill =
            crate::motion::lerp_color(t.field_bg, t.accent, anim_t).gamma_multiply(alpha);
        let track_stroke =
            crate::motion::lerp_color(t.border, t.accent, anim_t).gamma_multiply(alpha);
        let knob_fill =
            crate::motion::lerp_color(t.text_muted, t.on_accent, anim_t).gamma_multiply(alpha);

        let p = ui.painter();
        p.rect(
            rect,
            CornerRadius::same(10),
            track_fill,
            Stroke::new(1.0, track_stroke),
            StrokeKind::Inside,
        );
        let knob_x = egui::lerp((rect.left() + 10.0)..=(rect.right() - 10.0), anim_t);
        p.circle_filled(pos2(knob_x, rect.center().y), 7.0, knob_fill);
    }

    if interactive {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

/// Renders a labeled settings row with a clickable label on the left and a right-aligned pill
/// switch, with explicit `enabled` state control.
pub fn toggle_switch_row_enabled(
    ui: &mut egui::Ui,
    id_salt: impl egui::AsIdSalt,
    label: &str,
    tooltip: &str,
    on: &mut bool,
    enabled: bool,
    t: &Tokens,
) -> Response {
    let was_on = *on;
    let interactive = enabled && ui.is_enabled();
    let switch_w = 36.0_f32;
    let gap = 8.0_f32;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        let label_w = (ui.available_width() - switch_w - gap).max(24.0);
        let label_color = if interactive { t.text } else { t.text_muted };
        let label_sense = if interactive {
            Sense::click()
        } else {
            Sense::hover()
        };
        let mut label_resp = ui
            .allocate_ui_with_layout(
                Vec2::new(label_w, 20.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.add(
                        egui::Label::new(egui::RichText::new(label).size(12.0).color(label_color))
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

        ui.add_space(gap);
        let mut switch_resp = toggle_switch(ui, id_salt, on, enabled, t);
        if !tooltip.is_empty() {
            switch_resp = switch_resp.on_hover_text(tooltip);
        }

        let mut combined = label_resp.union(switch_resp);
        if *on != was_on {
            combined.mark_changed();
        }
        combined
    })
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
) -> Response {
    toggle_switch_row_enabled(ui, id_salt, label, tooltip, on, true, t)
}

/// Renders a section heading with an icon and muted plain-English subtitle.
pub fn section_card_header(ui: &mut egui::Ui, icon: Icon, title: &str, subtitle: &str, t: &Tokens) {
    ui.horizontal(|ui| {
        let (icon_rect, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
        let icon_color = if t.has_custom_icon_color {
            t.icon_fg
        } else {
            t.accent
        };
        paint_icon(ui.painter(), icon_rect, icon, icon_color);
        ui.add(
            egui::Label::new(egui::RichText::new(title).size(15.0).strong().color(t.text)).wrap(),
        );
    });
    ui.add(egui::Label::new(egui::RichText::new(subtitle).size(11.5).color(t.text_muted)).wrap());
    ui.add_space(4.0);
}

#[cfg(test)]
mod tests {
    use super::{
        Icon, MulticolorOutline, SidebarEdge, SidebarEdgeButtonSpec, SidebarEdgeSize,
        SwitchLayout, SwitchOption, TOOLBAR_CONTROL_HEIGHT, TOOLBAR_ICON_DIM,
        max_width_icon_button, max_width_icon_button_width, paint_icon, paint_icon_with_active,
        segmented_switch, segmented_switch_grid, segmented_switch_grid_size, sidebar_edge_button,
        sidebar_edge_button_sized, sidebar_edge_button_sized_width, sidebar_edge_button_width,
        toggle_switch, toggle_switch_row, toggle_switch_row_enabled, toolbar_icon_button,
    };
    use crate::theme::Tokens;
    use egui::{Color32, Pos2, RawInput, Rect, Vec2, epaint::Primitive, pos2};

    fn all_icons() -> &'static [(Icon, &'static str)] {
        &[
            (Icon::FountainPen, "FountainPen"),
            (Icon::BallPen, "BallPen"),
            (Icon::BrushPen, "BrushPen"),
            (Icon::Highlighter, "Highlighter"),
            (Icon::HighlighterFreehand, "HighlighterFreehand"),
            (Icon::HighlighterStraight, "HighlighterStraight"),
            (Icon::Eraser, "Eraser"),
            (Icon::StrokeEraser, "StrokeEraser"),
            (Icon::PrecisionEraser, "PrecisionEraser"),
            (Icon::Undo, "Undo"),
            (Icon::Redo, "Redo"),
            (Icon::ClearPage, "ClearPage"),
            (Icon::FitPage, "FitPage"),
            (Icon::ZoomIn, "ZoomIn"),
            (Icon::ZoomOut, "ZoomOut"),
            (Icon::Settings, "Settings"),
            (Icon::Preset, "Preset"),
            (Icon::Stabilizer, "Stabilizer"),
            (Icon::Pressure, "Pressure"),
            (Icon::Paper, "Paper"),
            (Icon::Reset, "Reset"),
            (Icon::Info, "Info"),
            (Icon::Notebook, "Notebook"),
            (Icon::Library, "Library"),
            (Icon::Search, "Search"),
            (Icon::Plus, "Plus"),
            (Icon::Export, "Export"),
            (Icon::Print, "Print"),
            (Icon::Download, "Download"),
            (Icon::Package, "Package"),
            (Icon::AddPage, "AddPage"),
            (Icon::Duplicate, "Duplicate"),
            (Icon::PrevPage, "PrevPage"),
            (Icon::NextPage, "NextPage"),
            (Icon::Close, "Close"),
            (Icon::Palette, "Palette"),
            (Icon::Edit, "Edit"),
            (Icon::Trash, "Trash"),
            (Icon::Check, "Check"),
            (Icon::Sun, "Sun"),
            (Icon::Moon, "Moon"),
            (Icon::Account, "Account"),
            (Icon::Sync, "Sync"),
            (Icon::SyncOff, "SyncOff"),
            (Icon::CheckCircle, "CheckCircle"),
            (Icon::AlertCircle, "AlertCircle"),
            (Icon::Server, "Server"),
            (Icon::Eye, "Eye"),
            (Icon::EyeOff, "EyeOff"),
            (Icon::ShapeTool, "ShapeTool"),
            (Icon::LineShape, "LineShape"),
            (Icon::RectangleShape, "RectangleShape"),
            (Icon::EllipseShape, "EllipseShape"),
            (Icon::TriangleShape, "TriangleShape"),
            (Icon::ArrowShape, "ArrowShape"),
            (Icon::Ruler, "Ruler"),
            (Icon::Select, "Select"),
            (Icon::Image, "Image"),
            (Icon::Link, "Link"),
            (Icon::Folder, "Folder"),
            (Icon::FolderOpen, "FolderOpen"),
            (Icon::FolderPlus, "FolderPlus"),
            (Icon::FolderPen, "FolderPen"),
            (Icon::MoveToFolder, "MoveToFolder"),
            (Icon::Inbox, "Inbox"),
            (Icon::ChevronUp, "ChevronUp"),
            (Icon::ChevronDown, "ChevronDown"),
            (Icon::More, "More"),
            (Icon::Star, "Star"),
            (Icon::Tag, "Tag"),
            (Icon::ListView, "ListView"),
            (Icon::GridView, "GridView"),
            (Icon::Sort, "Sort"),
            (Icon::MoveUp, "MoveUp"),
            (Icon::MoveDown, "MoveDown"),
            (Icon::Bookmark, "Bookmark"),
            (Icon::RotateCw, "RotateCw"),
            (Icon::CheckSquare, "CheckSquare"),
            (Icon::Transfer, "Transfer"),
            (Icon::Pencil, "Pencil"),
            (Icon::Lasso, "Lasso"),
            (Icon::PolygonShape, "PolygonShape"),
            (Icon::FillBucket, "FillBucket"),
            (Icon::Paste, "Paste"),
            (Icon::Bold, "Bold"),
            (Icon::Italic, "Italic"),
            (Icon::Underline, "Underline"),
            (Icon::AlignLeft, "AlignLeft"),
            (Icon::AlignCenter, "AlignCenter"),
            (Icon::AlignRight, "AlignRight"),
            (Icon::CheckList, "CheckList"),
            (Icon::Sticker, "Sticker"),
            (Icon::LaserPointer, "LaserPointer"),
            (Icon::GripHorizontal, "GripHorizontal"),
            (Icon::Text, "Text"),
            (Icon::Globe, "Globe"),
            (Icon::Home, "Home"),
            (Icon::Lock, "Lock"),
            (Icon::LockOpen, "LockOpen"),
            (Icon::PageLock, "PageLock"),
            (Icon::PageLockOpen, "PageLockOpen"),
            (Icon::Cut, "Cut"),
            (Icon::Group, "Group"),
            (Icon::Ungroup, "Ungroup"),
            (Icon::PanelTop, "PanelTop"),
            (Icon::PanelBottom, "PanelBottom"),
            (Icon::PanelLeft, "PanelLeft"),
            (Icon::PanelRight, "PanelRight"),
            (Icon::Minus, "Minus"),
        ]
    }

    #[test]
    fn all_icons_tessellate_within_bounds_without_miter_spikes() {
        let icon_rect = Rect::from_min_size(Pos2::new(20.0, 20.0), Vec2::splat(15.0));
        let safe_bounds = icon_rect.expand(2.0);
        let moon_bounds = icon_rect.expand(0.5);
        for &(icon, name) in all_icons() {
            for active in [false, true] {
                if active && !icon.is_multicolor() {
                    continue;
                }
                let ctx = egui::Context::default();
                let raw = RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::splat(80.0))),
                    ..Default::default()
                };
                let out = ctx.run_ui(raw, |ui| {
                    if active {
                        paint_icon_with_active(ui.painter(), icon_rect, icon, Color32::WHITE, true);
                    } else {
                        paint_icon(ui.painter(), icon_rect, icon, Color32::WHITE);
                    }
                });
                let primitives = ctx.tessellate(out.shapes.clone(), 1.0);
                out.drop_without_applying_deltas();

                let bounds = if icon == Icon::Moon {
                    moon_bounds
                } else {
                    safe_bounds
                };
                let mut vertex_count = 0usize;
                for clipped in &primitives {
                    if let Primitive::Mesh(mesh) = &clipped.primitive {
                        for vertex in &mesh.vertices {
                            vertex_count += 1;
                            assert!(
                                bounds.contains(vertex.pos),
                                "icon {name} (active={active}) emitted out-of-bounds vertex {:?} outside {:?}",
                                vertex.pos,
                                bounds
                            );
                        }
                    }
                }
                assert!(
                    vertex_count > 0,
                    "icon {name} (active={active}) emitted zero mesh vertices"
                );
            }
        }
    }

    fn collect_galleys(shapes: &[egui::epaint::ClippedShape]) -> Vec<std::sync::Arc<egui::Galley>> {
        let mut galleys = Vec::new();
        fn visit(shape: &egui::Shape, out: &mut Vec<std::sync::Arc<egui::Galley>>) {
            match shape {
                egui::Shape::Text(text) => out.push(text.galley.clone()),
                egui::Shape::Vec(items) => {
                    for s in items {
                        visit(s, out);
                    }
                }
                _ => {}
            }
        }
        for clipped in shapes {
            visit(&clipped.shape, &mut galleys);
        }
        galleys
    }

    fn galley_rendered_text(galley: &egui::Galley) -> String {
        let mut out = String::new();
        for placed in &galley.rows {
            for glyph in &placed.row.glyphs {
                out.push(glyph.chr);
            }
        }
        out
    }

    #[test]
    fn max_width_icon_button_fits_short_text_and_truncates_long_text() {
        let t = crate::theme::Tokens::dark();
        let max_w = 132.0_f32;
        let run_case = |label: &str, cap: f32| -> (Rect, f32, String) {
            let ctx = egui::Context::default();
            let raw = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 80.0))),
                ..Default::default()
            };
            let mut btn_rect = Rect::NOTHING;
            let mut measured_w = 0.0_f32;
            let out = ctx.run_ui(raw, |ui| {
                btn_rect =
                    max_width_icon_button(ui, Icon::Notebook, label, cap, true, true, &t).rect;
                measured_w = max_width_icon_button_width(ui, label, cap);
            });
            let galleys = collect_galleys(&out.shapes);
            let rendered = galleys
                .first()
                .map(|g| galley_rendered_text(g))
                .unwrap_or_default();
            out.drop_without_applying_deltas();
            (btn_rect, measured_w, rendered)
        };

        let (math_rect, math_measured, math_text) = run_case("Math", max_w);
        assert!(
            (math_rect.width() - math_measured).abs() < 0.01,
            "drawn width {} != measured width {}",
            math_rect.width(),
            math_measured
        );
        assert!(
            math_rect.width() < 90.0,
            "expected short label 'Math' to shrink-to-fit below 90px, got {:.1}",
            math_rect.width()
        );
        assert_eq!(math_text, "Math");

        let (calc_rect, _, calc_text) = run_case("Calculus II", max_w);
        assert!(
            calc_rect.width() > math_rect.width() && calc_rect.width() <= max_w,
            "expected 'Calculus II' ({:.1}) wider than 'Math' ({:.1}) and <= {max_w}",
            calc_rect.width(),
            math_rect.width()
        );
        assert_eq!(calc_text, "Calculus II");

        let long = "Mathsssssssssssssssssssssssssssssssssssssssssssssssssssssssss";
        let (long_rect, long_measured, long_text) = run_case(long, max_w);
        assert!(
            (long_rect.width() - long_measured).abs() < 0.01,
            "drawn width {} != measured width {}",
            long_rect.width(),
            long_measured
        );
        assert!(
            long_rect.width() <= max_w + 0.01 && long_rect.width() > 110.0,
            "expected long label to cap near {max_w}, got {:.1}",
            long_rect.width()
        );
        assert!(
            long_text.ends_with('…'),
            "expected truncated text to end with ellipsis, got {long_text:?}"
        );

        // Hostile inputs never panic and remain bounded.
        let (empty_rect, _, empty_text) = run_case("", max_w);
        assert!((empty_rect.width() - 28.0).abs() < 0.01);
        assert!(empty_text.is_empty());

        let (neg_rect, _, _) = run_case("Math", -10.0);
        assert!((neg_rect.width() - 28.0).abs() < 0.01);

        let (nan_rect, _, nan_text) = run_case("Math", f32::NAN);
        assert!(nan_rect.width().is_finite() && nan_rect.width() >= 28.0);
        assert_eq!(nan_text, "Math");

        let (inf_rect, _, inf_text) = run_case("Math", f32::INFINITY);
        assert!(inf_rect.width().is_finite() && inf_rect.width() >= 28.0);
        assert_eq!(inf_text, "Math");
    }

    fn collect_fill_rects(shapes: &[egui::epaint::ClippedShape], fill: Color32) -> Vec<Rect> {
        fn walk(shape: &egui::Shape, fill: Color32, out: &mut Vec<Rect>) {
            match shape {
                egui::Shape::Rect(r) if r.fill == fill => out.push(r.rect),
                egui::Shape::Vec(v) => {
                    for s in v {
                        walk(s, fill, out);
                    }
                }
                _ => {}
            }
        }
        let mut out = Vec::new();
        for clipped in shapes {
            walk(&clipped.shape, fill, &mut out);
        }
        out
    }

    #[test]
    fn segmented_switch_layouts_heights_and_active_none() {
        let t = crate::theme::Tokens::light();
        let ctx = egui::Context::default();
        let opts_2 = [
            SwitchOption::new(Some(Icon::GridView), Some("Grid"), "Grid view", true),
            SwitchOption::new(Some(Icon::ListView), Some("List"), "List view", true),
        ];
        let opts_3 = [
            SwitchOption::new(None, Some("One"), "Option 1", true),
            SwitchOption::new(None, Some("Two"), "Option 2", true),
            SwitchOption::new(None, Some("Three"), "Option 3", true),
        ];
        let opts_5 = [
            SwitchOption::new(Some(Icon::LineShape), None, "Line", true),
            SwitchOption::new(Some(Icon::RectangleShape), None, "Rect", true),
            SwitchOption::new(Some(Icon::EllipseShape), None, "Ellipse", true),
            SwitchOption::new(Some(Icon::TriangleShape), None, "Triangle", true),
            SwitchOption::new(Some(Icon::ArrowShape), None, "Arrow", true),
        ];

        let mut compact_rect = Rect::NOTHING;
        let mut equal_rect = Rect::NOTHING;
        let mut five_rect = Rect::NOTHING;

        let out = ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 200.0))),
                ..Default::default()
            },
            |ui| {
                compact_rect = segmented_switch(
                    ui,
                    "sw_compact_2",
                    &opts_2,
                    Some(0),
                    SwitchLayout::Compact,
                    &t,
                )
                .1
                .rect;
                equal_rect = segmented_switch(
                    ui,
                    "sw_equal_3",
                    &opts_3,
                    None,
                    SwitchLayout::EqualWidth,
                    &t,
                )
                .1
                .rect;
                five_rect = segmented_switch(
                    ui,
                    "sw_compact_5",
                    &opts_5,
                    Some(2),
                    SwitchLayout::Compact,
                    &t,
                )
                .1
                .rect;
            },
        );
        let pill_rects = collect_fill_rects(&out.shapes, t.accent_soft);
        out.drop_without_applying_deltas();

        assert!((compact_rect.height() - 28.0).abs() < 0.01);
        assert!((equal_rect.height() - 32.0).abs() < 0.01);
        assert!((five_rect.height() - 28.0).abs() < 0.01);
        assert!(equal_rect.width() >= 300.0);
        // sw_compact_2 and sw_compact_5 draw active pills; sw_equal_3 (active=None) draws none.
        assert_eq!(pill_rects.len(), 2);
        assert!(pill_rects[0].width() < compact_rect.width() * 0.65);
        assert!(pill_rects[1].width() < five_rect.width() * 0.35);
    }

    #[test]
    fn segmented_switch_clicks_disabled_handling_and_smooth_pill_slide() {
        let t = crate::theme::Tokens::light();
        let ctx = egui::Context::default();
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(360.0, 120.0));
        let options = [
            SwitchOption::new(None, Some("Copy"), "Copy", true),
            SwitchOption::new(None, Some("Disabled"), "Disabled", false),
            SwitchOption::new(None, Some("Move"), "Move", true),
        ];

        let run_frame = |time: f64, events: Vec<egui::Event>, active: Option<usize>| {
            let mut track_rect = Rect::NOTHING;
            let mut clicked = None;
            let out = ctx.run_ui(
                RawInput {
                    screen_rect: Some(screen),
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ui| {
                    ui.set_width(300.0);
                    let (c, r) = segmented_switch(
                        ui,
                        "sw_anim_test",
                        &options,
                        active,
                        SwitchLayout::EqualWidth,
                        &t,
                    );
                    clicked = c;
                    track_rect = r.rect;
                },
            );
            let pills = collect_fill_rects(&out.shapes, t.accent_soft);
            out.drop_without_applying_deltas();
            (track_rect, clicked, pills)
        };

        // Initial settle on segment 0.
        let (track_rect, _, pills_0) = run_frame(0.0, vec![], Some(0));
        assert_eq!(pills_0.len(), 1);
        let pill_start_x = pills_0[0].left();

        // Click disabled middle segment -> must not fire.
        let mid_pt = track_rect.center();
        run_frame(
            0.05,
            vec![
                egui::Event::PointerMoved(mid_pt),
                egui::Event::PointerButton {
                    pos: mid_pt,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            Some(0),
        );
        let (_, disabled_click, _) = run_frame(
            0.06,
            vec![egui::Event::PointerButton {
                pos: mid_pt,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
            Some(0),
        );
        assert_eq!(disabled_click, None);

        // Re-clicking active segment 0 still reports Some(0).
        let left_pt = Pos2::new(track_rect.left() + 30.0, track_rect.center().y);
        run_frame(
            0.10,
            vec![
                egui::Event::PointerMoved(left_pt),
                egui::Event::PointerButton {
                    pos: left_pt,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            Some(0),
        );
        let (_, re_click, _) = run_frame(
            0.11,
            vec![egui::Event::PointerButton {
                pos: left_pt,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
            Some(0),
        );
        assert_eq!(re_click, Some(0));

        // Click segment 2 and switch active to Some(2), checking intermediate pill slide.
        let right_pt = Pos2::new(track_rect.right() - 30.0, track_rect.center().y);
        run_frame(
            0.20,
            vec![
                egui::Event::PointerMoved(right_pt),
                egui::Event::PointerButton {
                    pos: right_pt,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            Some(0),
        );
        let (_, third_click, _) = run_frame(
            0.21,
            vec![egui::Event::PointerButton {
                pos: right_pt,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
            Some(0),
        );
        assert_eq!(third_click, Some(2));

        // Frame switching active to 2 (mid-animation ~0.04s later) then settled.
        run_frame(0.22, vec![], Some(2));
        let (_, _, pills_mid) = run_frame(0.26, vec![], Some(2));
        let (_, _, pills_end) = run_frame(0.50, vec![], Some(2));
        assert_eq!(pills_mid.len(), 1);
        assert_eq!(pills_end.len(), 1);
        assert!(
            pills_mid[0].left() > pill_start_x + 10.0 && pills_mid[0].left() < pills_end[0].left(),
            "expected smooth mid-slide between {pill_start_x:.1} and {:.1}, got {:.1}",
            pills_end[0].left(),
            pills_mid[0].left()
        );
    }

    #[test]
    fn toggle_switch_and_row_render_and_toggle_on_click() {
        for theme in [
            papercraft_doc::UiTheme::Light,
            papercraft_doc::UiTheme::Dark,
        ] {
            let ctx = egui::Context::default();
            let t = crate::theme::Tokens::for_theme(theme);
            let mut value = true;
            let mut switch_rect = Rect::NOTHING;

            let out = ctx.run_ui(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(360.0, 120.0))),
                    time: Some(0.05),
                    ..Default::default()
                },
                |ui| {
                    switch_rect = toggle_switch(ui, ("ts_test", theme), &mut value, true, &t).rect;
                },
            );
            assert!(!out.shapes.is_empty());
            out.drop_without_applying_deltas();

            let switch_pt = switch_rect.center();
            for (pressed, time) in [(true, 0.08), (false, 0.12)] {
                let click_out = ctx.run_ui(
                    RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(360.0, 120.0))),
                        time: Some(time),
                        events: vec![
                            egui::Event::PointerMoved(switch_pt),
                            egui::Event::PointerButton {
                                pos: switch_pt,
                                button: egui::PointerButton::Primary,
                                pressed,
                                modifiers: egui::Modifiers::NONE,
                            },
                        ],
                        ..Default::default()
                    },
                    |ui| {
                        let _ = toggle_switch(ui, ("ts_test", theme), &mut value, true, &t);
                    },
                );
                click_out.drop_without_applying_deltas();
            }
            assert!(!value, "expected toggle_switch click to turn switch off");

            let mut row_rect = Rect::NOTHING;
            let warm_row = ctx.run_ui(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(360.0, 120.0))),
                    time: Some(0.16),
                    ..Default::default()
                },
                |ui| {
                    row_rect = toggle_switch_row(
                        ui,
                        ("ts_row_test", theme),
                        "Create Desktop shortcut automatically",
                        "Tooltip",
                        &mut value,
                        &t,
                    )
                    .rect;
                },
            );
            warm_row.drop_without_applying_deltas();

            let row_pt = Pos2::new(row_rect.right() - 10.0, row_rect.center().y);
            for (pressed, time) in [(true, 0.20), (false, 0.24)] {
                let click_out = ctx.run_ui(
                    RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(360.0, 120.0))),
                        time: Some(time),
                        events: vec![
                            egui::Event::PointerMoved(row_pt),
                            egui::Event::PointerButton {
                                pos: row_pt,
                                button: egui::PointerButton::Primary,
                                pressed,
                                modifiers: egui::Modifiers::NONE,
                            },
                        ],
                        ..Default::default()
                    },
                    |ui| {
                        let _ = toggle_switch_row(
                            ui,
                            ("ts_row_test", theme),
                            "Create Desktop shortcut automatically",
                            "Tooltip",
                            &mut value,
                            &t,
                        );
                    },
                );
                click_out.drop_without_applying_deltas();
            }
            assert!(
                value,
                "expected toggle_switch_row click to turn switch back on"
            );

            // Disabled state ignores clicks on both the label and the pill switch.
            let mut disabled_rect = Rect::NOTHING;
            let warm_disabled = ctx.run_ui(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(360.0, 120.0))),
                    time: Some(0.28),
                    ..Default::default()
                },
                |ui| {
                    disabled_rect = toggle_switch_row_enabled(
                        ui,
                        ("ts_row_disabled_test", theme),
                        "Disabled toggle switch",
                        "Tooltip",
                        &mut value,
                        false,
                        &t,
                    )
                    .rect;
                },
            );
            warm_disabled.drop_without_applying_deltas();

            for pt in [
                Pos2::new(disabled_rect.left() + 24.0, disabled_rect.center().y),
                Pos2::new(disabled_rect.right() - 10.0, disabled_rect.center().y),
            ] {
                for (pressed, time) in [(true, 0.32), (false, 0.36)] {
                    let click_out = ctx.run_ui(
                        RawInput {
                            screen_rect: Some(Rect::from_min_size(
                                Pos2::ZERO,
                                Vec2::new(360.0, 120.0),
                            )),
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
                                ("ts_row_disabled_test", theme),
                                "Disabled toggle switch",
                                "Tooltip",
                                &mut value,
                                false,
                                &t,
                            );
                        },
                    );
                    click_out.drop_without_applying_deltas();
                }
            }
            assert!(
                value,
                "expected disabled toggle_switch_row_enabled click to leave value unchanged"
            );
        }
    }

    #[test]
    fn sidebar_edge_button_matches_measured_width_truncates_and_handles_hostile_inputs() {
        for (edge, theme, open) in [
            (SidebarEdge::Left, papercraft_doc::UiTheme::Dark, true),
            (SidebarEdge::Left, papercraft_doc::UiTheme::Light, false),
            (SidebarEdge::Right, papercraft_doc::UiTheme::Dark, false),
            (SidebarEdge::Right, papercraft_doc::UiTheme::Light, true),
        ] {
            let t = crate::theme::Tokens::for_theme(theme);
            let max_w = Some(148.0_f32);
            let run_case = |label: &str, cap: Option<f32>| -> (Rect, f32, String) {
                let ctx = egui::Context::default();
                let raw = RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 80.0))),
                    ..Default::default()
                };
                let mut btn_rect = Rect::NOTHING;
                let mut measured_w = 0.0_f32;
                let out = ctx.run_ui(raw, |ui| {
                    btn_rect = sidebar_edge_button(
                        ui,
                        SidebarEdgeButtonSpec {
                            edge,
                            icon: if edge == SidebarEdge::Left {
                                Icon::Notebook
                            } else {
                                Icon::Settings
                            },
                            label,
                            max_width: cap,
                            open,
                            enabled: true,
                        },
                        &t,
                    )
                    .rect;
                    measured_w = sidebar_edge_button_width(ui, label, cap);
                });
                let galleys = collect_galleys(&out.shapes);
                let rendered = galleys
                    .first()
                    .map(|g| galley_rendered_text(g))
                    .unwrap_or_default();
                out.drop_without_applying_deltas();
                (btn_rect, measured_w, rendered)
            };

            let (math_rect, math_measured, math_text) = run_case("Math", max_w);
            assert!(
                (math_rect.width() - math_measured).abs() < 0.01,
                "drawn width {} != measured width {}",
                math_rect.width(),
                math_measured
            );
            assert!(
                math_rect.width() < 90.0,
                "expected short label 'Math' to stay below 90px, got {:.1}",
                math_rect.width()
            );
            assert_eq!(math_text, "Math");

            let (settings_rect, settings_measured, settings_text) = run_case("Settings", None);
            assert!((settings_rect.width() - settings_measured).abs() < 0.01);
            assert_eq!(settings_text, "Settings");

            let long = "Differential Calculus & Linear Algebra Study Notes";
            let (long_rect, long_measured, long_text) = run_case(long, max_w);
            assert!((long_rect.width() - long_measured).abs() < 0.01);
            assert!(long_rect.width() <= 148.01 && long_rect.width() > 120.0);
            assert!(
                long_text.ends_with('…'),
                "expected truncated text to end with ellipsis, got {long_text:?}"
            );

            // Empty label and hostile max_width values never panic and remain bounded.
            let (empty_rect, _, empty_text) = run_case("", max_w);
            assert!((empty_rect.width() - 47.0).abs() < 0.01);
            assert!(empty_text.is_empty());

            let (neg_rect, _, neg_text) = run_case("Math", Some(-10.0));
            assert!((neg_rect.width() - 36.0).abs() < 0.01);
            assert!(neg_text.is_empty());

            let (nan_rect, _, nan_text) = run_case("Math", Some(f32::NAN));
            assert!(nan_rect.width().is_finite() && nan_rect.width() >= 36.0);
            assert_eq!(nan_text, "Math");

            let (inf_rect, _, inf_text) = run_case("Math", Some(f32::INFINITY));
            assert!(inf_rect.width().is_finite() && inf_rect.width() >= 36.0);
            assert_eq!(inf_text, "Math");
        }
    }

    #[test]
    fn toolbar_sized_controls_scale_up_and_omit_text_when_unlabeled() {
        let ctx = egui::Context::default();
        let t = Tokens::light();
        let mut btn_rect = Rect::NOTHING;
        let mut switch_rect = Rect::NOTHING;
        let mut edge_left = Rect::NOTHING;
        let mut edge_right = Rect::NOTHING;
        let mut edge_left_w = 0.0_f32;
        let out = ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(640.0, 120.0))),
                ..Default::default()
            },
            |ui| {
                ui.horizontal(|ui| {
                    edge_left = sidebar_edge_button_sized(
                        ui,
                        SidebarEdgeButtonSpec {
                            edge: SidebarEdge::Left,
                            icon: Icon::Notebook,
                            label: "",
                            max_width: None,
                            open: false,
                            enabled: true,
                        },
                        SidebarEdgeSize::Toolbar,
                        &t,
                    )
                    .rect;
                    edge_left_w =
                        sidebar_edge_button_sized_width(ui, "", None, SidebarEdgeSize::Toolbar);
                    btn_rect = toolbar_icon_button(ui, Icon::Library, None, false, true, &t).rect;
                    let opts = [
                        SwitchOption::new(Some(Icon::Select), None, "Select", true),
                        SwitchOption::new(Some(Icon::FountainPen), None, "Pen", true),
                    ];
                    switch_rect = segmented_switch(
                        ui,
                        "tb_sized_sw",
                        &opts,
                        Some(0),
                        SwitchLayout::Toolbar,
                        &t,
                    )
                    .1
                    .rect;
                    edge_right = sidebar_edge_button_sized(
                        ui,
                        SidebarEdgeButtonSpec {
                            edge: SidebarEdge::Right,
                            icon: Icon::Settings,
                            label: "",
                            max_width: None,
                            open: false,
                            enabled: true,
                        },
                        SidebarEdgeSize::Toolbar,
                        &t,
                    )
                    .rect;
                });
            },
        );
        assert!(collect_galleys(&out.shapes).is_empty());
        out.drop_without_applying_deltas();

        assert!((btn_rect.height() - TOOLBAR_CONTROL_HEIGHT).abs() < 0.01);
        assert!((btn_rect.width() - TOOLBAR_CONTROL_HEIGHT).abs() < 0.01);
        assert!((switch_rect.height() - TOOLBAR_CONTROL_HEIGHT).abs() < 0.01);
        assert!((edge_left.height() - TOOLBAR_CONTROL_HEIGHT).abs() < 0.01);
        assert!((edge_right.height() - TOOLBAR_CONTROL_HEIGHT).abs() < 0.01);
        assert!((edge_left.width() - edge_left_w).abs() < 0.01);
        assert!((edge_left.width() - 58.0).abs() < 0.01);
    }

    #[test]
    fn toolbar_compact_edge_and_segmented_switch_grid_measure_and_click() {
        let ctx = egui::Context::default();
        let t = Tokens::dark();
        let mut compact_rect = Rect::NOTHING;
        let mut compact_w = 0.0_f32;
        let mut grid_1_rect = Rect::NOTHING;
        let mut grid_2_rect = Rect::NOTHING;
        let mut grid_2_click = None;
        let opts = [
            SwitchOption::new(Some(Icon::Select), None, "Select", true),
            SwitchOption::new(Some(Icon::FountainPen), None, "Fountain", true),
            SwitchOption::new(Some(Icon::BallPen), None, "Ball", true),
            SwitchOption::new(Some(Icon::BrushPen), None, "Brush", true),
        ];

        let out = ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 400.0))),
                ..Default::default()
            },
            |ui| {
                compact_rect = sidebar_edge_button_sized(
                    ui,
                    SidebarEdgeButtonSpec {
                        edge: SidebarEdge::Left,
                        icon: Icon::Notebook,
                        label: "",
                        max_width: None,
                        open: false,
                        enabled: true,
                    },
                    SidebarEdgeSize::ToolbarCompact,
                    &t,
                )
                .rect;
                compact_w =
                    sidebar_edge_button_sized_width(ui, "", None, SidebarEdgeSize::ToolbarCompact);
                grid_1_rect = segmented_switch_grid(
                    ui,
                    "grid_1",
                    &opts,
                    Some(0),
                    1,
                    SwitchLayout::Toolbar,
                    &t,
                )
                .1
                .rect;
                let (c, r) = segmented_switch_grid(
                    ui,
                    "grid_2",
                    &opts,
                    Some(0),
                    2,
                    SwitchLayout::Toolbar,
                    &t,
                );
                grid_2_click = c;
                grid_2_rect = r.rect;
            },
        );
        out.drop_without_applying_deltas();

        assert!(grid_2_click.is_none());
        assert!((compact_rect.width() - compact_w).abs() < 0.01);
        assert!((compact_rect.width() - 44.0).abs() < 0.01);
        assert!((compact_rect.height() - TOOLBAR_CONTROL_HEIGHT).abs() < 0.01);

        let expected_1 = segmented_switch_grid_size(4, 1, SwitchLayout::Toolbar);
        let expected_2 = segmented_switch_grid_size(4, 2, SwitchLayout::Toolbar);
        assert!((grid_1_rect.size() - expected_1).length() < 0.1);
        assert!((grid_2_rect.size() - expected_2).length() < 0.1);
        assert!((expected_1.x - 36.0).abs() < 0.01);
        assert!((expected_2.x - 70.0).abs() < 0.01);

        // Clicking cell (col=1, row=1) -> index 3 activates item 3 cleanly.
        let target_pt = pos2(grid_2_rect.right() - 12.0, grid_2_rect.bottom() - 12.0);
        for (pressed, time) in [(true, 0.1), (false, 0.15)] {
            let click_out = ctx.run_ui(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 400.0))),
                    time: Some(time),
                    events: vec![
                        egui::Event::PointerMoved(target_pt),
                        egui::Event::PointerButton {
                            pos: target_pt,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |ui| {
                    let _ = sidebar_edge_button_sized(
                        ui,
                        SidebarEdgeButtonSpec {
                            edge: SidebarEdge::Left,
                            icon: Icon::Notebook,
                            label: "",
                            max_width: None,
                            open: false,
                            enabled: true,
                        },
                        SidebarEdgeSize::ToolbarCompact,
                        &t,
                    );
                    let _ = segmented_switch_grid(
                        ui,
                        "grid_1",
                        &opts,
                        Some(0),
                        1,
                        SwitchLayout::Toolbar,
                        &t,
                    );
                    let (c, _) = segmented_switch_grid(
                        ui,
                        "grid_2",
                        &opts,
                        Some(0),
                        2,
                        SwitchLayout::Toolbar,
                        &t,
                    );
                    grid_2_click = c;
                },
            );
            click_out.drop_without_applying_deltas();
        }
        assert_eq!(grid_2_click, Some(3));
    }

    #[test]
    fn multicolor_tool_icons_adapt_outline_independently_of_alpha() {
        assert!(Icon::FountainPen.is_multicolor());
        assert!(Icon::Select.is_multicolor());
        assert!(Icon::Sticker.is_multicolor());
        assert!(!Icon::Undo.is_multicolor());
        assert!(!Icon::Settings.is_multicolor());
        assert!(!Icon::HighlighterStraight.is_multicolor());

        let dark_fg = Color32::from_rgba_unmultiplied(24, 30, 38, 255);
        let dark_disabled = Color32::from_rgba_unmultiplied(24, 30, 38, 96);
        let light_fg = Color32::from_rgba_unmultiplied(240, 245, 252, 255);
        let light_disabled = Color32::from_rgba_unmultiplied(240, 245, 252, 96);

        assert_eq!(
            MulticolorOutline::from_foreground(dark_fg),
            MulticolorOutline::DarkInk
        );
        assert_eq!(
            MulticolorOutline::from_foreground(dark_disabled),
            MulticolorOutline::DarkInk
        );
        assert_eq!(
            MulticolorOutline::from_foreground(light_fg),
            MulticolorOutline::LightInk
        );
        assert!(TOOLBAR_ICON_DIM >= 24.0);
        assert_eq!(
            MulticolorOutline::from_foreground(light_disabled),
            MulticolorOutline::LightInk
        );
    }

    #[test]
    fn dynamic_tool_colors_recolor_primary_swatches_and_preserve_secondary_parts() {
        use super::{DynamicToolPalette, apply_dynamic_tool_color, icon_outline_svg, icon_svg, paint_icon_styled};

        let dynamic_tools = [
            Icon::FountainPen,
            Icon::BallPen,
            Icon::BrushPen,
            Icon::Pencil,
            Icon::Highlighter,
            Icon::LaserPointer,
            Icon::Text,
            Icon::ShapeTool,
        ];
        let static_tools = [
            Icon::Select,
            Icon::Lasso,
            Icon::Eraser,
            Icon::Ruler,
            Icon::Image,
            Icon::Sticker,
            Icon::Undo,
            Icon::Settings,
        ];
        for icon in dynamic_tools {
            assert!(
                icon.supports_dynamic_color(),
                "{icon:?} should support dynamic primary color"
            );
        }
        for icon in static_tools {
            assert!(
                !icon.supports_dynamic_color(),
                "{icon:?} should not support dynamic primary color"
            );
        }

        // Verify color replacement works without sentinel leaks even when selecting a
        // color that matches one of the SVG's default hex values (e.g. #FDE047, #2563EB).
        for rgb in [
            [0x22_u8, 0xC5, 0x5E], // vibrant green
            [0xFD, 0xE0, 0x47],    // default highlighter yellow
            [0x25, 0x63, 0xEB],    // default fountain pen blue
            [0x00, 0x00, 0x00],    // pure black
            [0xFF, 0xFF, 0xFF],    // pure white
        ] {
            let hex = format!("#{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2]);
            for icon in dynamic_tools {
                let recolored = apply_dynamic_tool_color(icon, icon_svg(icon), rgb);
                assert!(
                    !recolored.contains("__PC_"),
                    "unresolved sentinel in {icon:?}: {recolored}"
                );
                assert!(
                    recolored.contains(&hex),
                    "expected primary hex {hex} in dynamic {icon:?} SVG"
                );
                // Structural outline ink remains intact.
                assert!(
                    recolored.contains("#18181B"),
                    "expected #18181B outline preserved in {icon:?}"
                );
            }
        }

        // High-luma text color uses dark slate card background for legibility.
        let white_pal = DynamicToolPalette::from_rgb([255, 255, 255]);
        assert_eq!(white_pal.text_card_bg, [51, 65, 85]);
        let black_pal = DynamicToolPalette::from_rgb([0, 0, 0]);
        assert!(black_pal.light[0] > 40 && black_pal.text_card_bg[0] > 200);

        // Every tool SVG pair shares an identical normalized viewBox tighter than 0 0 24 24
        // so visual dimensions match the side toolbar Lucide icons.
        for icon in [
            Icon::Select,
            Icon::Lasso,
            Icon::FountainPen,
            Icon::BallPen,
            Icon::BrushPen,
            Icon::Pencil,
            Icon::Highlighter,
            Icon::Eraser,
            Icon::LaserPointer,
            Icon::Text,
            Icon::ShapeTool,
            Icon::Ruler,
            Icon::Image,
            Icon::Sticker,
        ] {
            let color_svg = icon_svg(icon);
            let outline_svg = icon_outline_svg(icon).expect("tool outline svg");
            let extract_vb = |s: &str| -> &str {
                let start = s.find("viewBox=\"").expect("viewBox") + 9;
                let end = start + s[start..].find('"').expect("viewBox end");
                &s[start..end]
            };
            let vb_c = extract_vb(color_svg);
            let vb_o = extract_vb(outline_svg);
            assert_eq!(vb_c, vb_o, "mismatched viewBox for {icon:?}");
            assert_ne!(vb_c, "0 0 24 24", "expected tightened viewBox for {icon:?}");
        }

        // Dynamic SVGs rasterize and tessellate cleanly inside bounds.
        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(pos2(16.0, 16.0), Vec2::splat(TOOLBAR_ICON_DIM));
        let out = ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::splat(96.0))),
                ..Default::default()
            },
            |ui| {
                for icon in dynamic_tools {
                    paint_icon_styled(
                        ui.painter(),
                        rect,
                        icon,
                        Color32::WHITE,
                        true,
                        Some(Color32::from_rgb(0x22, 0xC5, 0x5E)),
                    );
                }
            },
        );
        assert!(
            out.shapes.len() >= dynamic_tools.len(),
            "expected painted mesh for every dynamic tool icon"
        );
        out.drop_without_applying_deltas();
    }
}

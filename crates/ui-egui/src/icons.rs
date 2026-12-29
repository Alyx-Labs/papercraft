//! Semantic icon registry backed by vendored Lucide outline SVGs and custom tool SVGs.

use std::collections::HashMap;

use egui::{Color32, CornerRadius, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Vec2, pos2};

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
    PdfFile,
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
    QuickShapes,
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
    FolderSidebar,
    FolderSidebarOpen,
    FolderCard,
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
    StickyNote,
    InsertSpace,
    LaserPointer,
    GripHorizontal,
    GripVertical,
    Text,
    Globe,
    Community,
    Home,
    Help,
    Keyboard,
    Lock,
    LockOpen,
    ShieldKey,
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
    Fullscreen,
    ExitFullscreen,
    Equation,
    Blueprint,
    // Monochrome Lucide presets offered for folder icons. Kept in the semantic
    // registry so folder artwork uses the same rasterization and cache as UI icons.
    FolderBooks,
    FolderOpenBook,
    FolderMemo,
    FolderPencil,
    FolderRuler,
    FolderAbacus,
    FolderMicroscope,
    FolderTestTube,
    FolderAtom,
    FolderBrain,
    FolderLightBulb,
    FolderGlobe,
    FolderCompass,
    FolderGraduation,
    FolderBriefcase,
    FolderLaptop,
    FolderGear,
    FolderChart,
    FolderCalendar,
    FolderClock,
    FolderPin,
    FolderBookmark,
    FolderStar,
    FolderHeart,
    FolderFire,
    FolderLightning,
    FolderTrophy,
    FolderTarget,
    FolderPalette,
    FolderMusic,
    FolderCamera,
    FolderRocket,
    FolderHome,
    FolderCoffee,
    FolderLeaf,
    FolderSparkles,
    FolderCloud,
    FolderLock,
    FolderBell,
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
                | Self::StickyNote
                | Self::InsertSpace
                | Self::Equation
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
        Icon::PdfFile => include_str!("../assets/icons/lucide/file-pdf.svg"),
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
        Icon::QuickShapes => include_str!("../assets/icons/lucide/shapes.svg"),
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
        Icon::FolderSidebar => include_str!("../assets/icons/navigation/folder-closed.svg"),
        Icon::FolderSidebarOpen => include_str!("../assets/icons/navigation/folder-open.svg"),
        Icon::FolderCard => include_str!("../assets/icons/navigation/folder-card.svg"),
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
        Icon::StickyNote => include_str!("../assets/icons/tools/sticky-note.svg"),
        Icon::InsertSpace => include_str!("../assets/icons/tools/insert-space.svg"),
        Icon::LaserPointer => include_str!("../assets/icons/tools/laser-pointer.svg"),
        Icon::GripHorizontal => include_str!("../assets/icons/lucide/grip-horizontal.svg"),
        Icon::GripVertical => include_str!("../assets/icons/lucide/grip-vertical.svg"),
        Icon::Text => include_str!("../assets/icons/tools/text.svg"),
        Icon::Globe => include_str!("../assets/icons/lucide/globe.svg"),
        Icon::Community => include_str!("../assets/icons/social/community.svg"),
        Icon::Home => include_str!("../assets/icons/lucide/house.svg"),
        Icon::Help => include_str!("../assets/icons/lucide/circle-question-mark.svg"),
        Icon::Keyboard => include_str!("../assets/icons/lucide/keyboard.svg"),
        Icon::Lock => include_str!("../assets/icons/lucide/lock.svg"),
        Icon::LockOpen => include_str!("../assets/icons/lucide/lock-open.svg"),
        Icon::ShieldKey => include_str!("../assets/icons/lucide/shield-key.svg"),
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
        Icon::Fullscreen => include_str!("../assets/icons/lucide/maximize-2.svg"),
        Icon::ExitFullscreen => include_str!("../assets/icons/lucide/minimize-2.svg"),
        Icon::Equation => include_str!("../assets/icons/tools/equation.svg"),
        Icon::Blueprint => include_str!("../assets/icons/lucide/blueprint.svg"),
        Icon::FolderBooks => include_str!("../assets/icons/lucide/library.svg"),
        Icon::FolderOpenBook => include_str!("../assets/icons/lucide/book-open.svg"),
        Icon::FolderMemo => include_str!("../assets/icons/lucide/notebook-pen.svg"),
        Icon::FolderPencil => include_str!("../assets/icons/lucide/pencil.svg"),
        Icon::FolderRuler => include_str!("../assets/icons/lucide/ruler.svg"),
        Icon::FolderAbacus => include_str!("../assets/icons/lucide/calculator.svg"),
        Icon::FolderMicroscope => include_str!("../assets/icons/lucide/microscope.svg"),
        Icon::FolderTestTube => include_str!("../assets/icons/lucide/test-tube.svg"),
        Icon::FolderAtom => include_str!("../assets/icons/lucide/atom.svg"),
        Icon::FolderBrain => include_str!("../assets/icons/lucide/brain.svg"),
        Icon::FolderLightBulb => include_str!("../assets/icons/lucide/lightbulb.svg"),
        Icon::FolderGlobe => include_str!("../assets/icons/lucide/globe.svg"),
        Icon::FolderCompass => include_str!("../assets/icons/lucide/compass.svg"),
        Icon::FolderGraduation => include_str!("../assets/icons/lucide/graduation-cap.svg"),
        Icon::FolderBriefcase => include_str!("../assets/icons/lucide/briefcase.svg"),
        Icon::FolderLaptop => include_str!("../assets/icons/lucide/laptop.svg"),
        Icon::FolderGear => include_str!("../assets/icons/lucide/settings-2.svg"),
        Icon::FolderChart => include_str!("../assets/icons/lucide/chart-column.svg"),
        Icon::FolderCalendar => include_str!("../assets/icons/lucide/calendar.svg"),
        Icon::FolderClock => include_str!("../assets/icons/lucide/clock.svg"),
        Icon::FolderPin => include_str!("../assets/icons/lucide/pin.svg"),
        Icon::FolderBookmark => include_str!("../assets/icons/lucide/bookmark.svg"),
        Icon::FolderStar => include_str!("../assets/icons/lucide/star.svg"),
        Icon::FolderHeart => include_str!("../assets/icons/lucide/heart.svg"),
        Icon::FolderFire => include_str!("../assets/icons/lucide/flame.svg"),
        Icon::FolderLightning => include_str!("../assets/icons/lucide/zap.svg"),
        Icon::FolderTrophy => include_str!("../assets/icons/lucide/trophy.svg"),
        Icon::FolderTarget => include_str!("../assets/icons/lucide/target.svg"),
        Icon::FolderPalette => include_str!("../assets/icons/lucide/palette.svg"),
        Icon::FolderMusic => include_str!("../assets/icons/lucide/music-2.svg"),
        Icon::FolderCamera => include_str!("../assets/icons/lucide/camera.svg"),
        Icon::FolderRocket => include_str!("../assets/icons/lucide/rocket.svg"),
        Icon::FolderHome => include_str!("../assets/icons/lucide/house.svg"),
        Icon::FolderCoffee => include_str!("../assets/icons/lucide/coffee.svg"),
        Icon::FolderLeaf => include_str!("../assets/icons/lucide/leaf.svg"),
        Icon::FolderSparkles => include_str!("../assets/icons/lucide/sparkles.svg"),
        Icon::FolderCloud => include_str!("../assets/icons/lucide/cloud.svg"),
        Icon::FolderLock => include_str!("../assets/icons/lucide/lock.svg"),
        Icon::FolderBell => include_str!("../assets/icons/lucide/bell.svg"),
    }
}

fn icon_outline_svg(icon: Icon) -> Option<&'static str> {
    match icon {
        Icon::Select => Some(include_str!("../assets/icons/tools/outline/select.svg")),
        Icon::Lasso => Some(include_str!("../assets/icons/tools/outline/lasso.svg")),
        Icon::FountainPen => Some(include_str!(
            "../assets/icons/tools/outline/fountain-pen.svg"
        )),
        Icon::BallPen => Some(include_str!("../assets/icons/tools/outline/ball-pen.svg")),
        Icon::BrushPen => Some(include_str!("../assets/icons/tools/outline/brush-pen.svg")),
        Icon::Pencil => Some(include_str!("../assets/icons/tools/outline/pencil.svg")),
        Icon::Highlighter => Some(include_str!(
            "../assets/icons/tools/outline/highlighter.svg"
        )),
        Icon::Eraser => Some(include_str!("../assets/icons/tools/outline/eraser.svg")),
        Icon::LaserPointer => Some(include_str!(
            "../assets/icons/tools/outline/laser-pointer.svg"
        )),
        Icon::Text => Some(include_str!("../assets/icons/tools/outline/text.svg")),
        Icon::ShapeTool => Some(include_str!("../assets/icons/tools/outline/shapes.svg")),
        Icon::Ruler => Some(include_str!("../assets/icons/tools/outline/ruler.svg")),
        Icon::Image => Some(include_str!("../assets/icons/tools/outline/image.svg")),
        Icon::Sticker => Some(include_str!("../assets/icons/tools/outline/sticker.svg")),
        Icon::StickyNote => Some(include_str!(
            "../assets/icons/tools/outline/sticky-note.svg"
        )),
        Icon::InsertSpace => Some(include_str!(
            "../assets/icons/tools/outline/insert-space.svg"
        )),
        Icon::Equation => Some(include_str!("../assets/icons/tools/outline/equation.svg")),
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

fn shift_oklch_rgb(rgb: [u8; 3], delta_l: f32) -> [u8; 3] {
    let doc_c = papercraft_color::Color::from_rgba8(rgb[0], rgb[1], rgb[2], 255);
    let ok_l = papercraft_color::oklch_lightness(doc_c);
    let shifted = papercraft_color::with_oklch_lightness(doc_c, (ok_l + delta_l).clamp(0.0, 1.0));
    let [r, g, b, _] = shifted.to_rgba8();
    [r, g, b]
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FolderCardPalette {
    back_top: [u8; 3],
    back_bottom: [u8; 3],
    front_top: [u8; 3],
    front_mid: [u8; 3],
    front_bottom: [u8; 3],
    back_stroke: [u8; 3],
    front_stroke: [u8; 3],
}

impl FolderCardPalette {
    /// Stops matching the un-tinted `navigation/folder-card.svg` artwork.
    const fn default_svg() -> Self {
        Self {
            back_top: [0x3F, 0xA3, 0xF5],
            back_bottom: [0x25, 0x80, 0xD4],
            front_top: [0x7F, 0xD0, 0xFF],
            front_mid: [0x42, 0xA5, 0xF5],
            front_bottom: [0x21, 0x7B, 0xD1],
            back_stroke: [0x8C, 0xD1, 0xFF],
            front_stroke: [0xB8, 0xE7, 0xFF],
        }
    }

    fn from_rgb(rgb: [u8; 3]) -> Self {
        let luma = rgb_luma(rgb);
        let doc_c = papercraft_color::Color::from_rgba8(rgb[0], rgb[1], rgb[2], 255);
        let [_, sat, _] = doc_c.to_hsv();
        let ok_l = papercraft_color::oklch_lightness(doc_c);
        if luma < 32.0 {
            Self {
                back_top: mix_rgb(rgb, [148, 163, 184], 0.28),
                back_bottom: mix_rgb(rgb, [15, 23, 42], 0.35),
                front_top: mix_rgb(rgb, [203, 213, 225], 0.42),
                front_mid: mix_rgb(rgb, [148, 163, 184], 0.22),
                front_bottom: mix_rgb(rgb, [15, 23, 42], 0.20),
                back_stroke: mix_rgb(rgb, [226, 232, 240], 0.48),
                front_stroke: mix_rgb(rgb, [241, 245, 249], 0.62),
            }
        } else if luma > 228.0 && sat < 0.03 {
            Self {
                back_top: mix_rgb(rgb, [203, 213, 225], 0.30),
                back_bottom: mix_rgb(rgb, [148, 163, 184], 0.42),
                front_top: mix_rgb(rgb, [255, 255, 255], 0.55),
                front_mid: mix_rgb(rgb, [203, 213, 225], 0.26),
                front_bottom: mix_rgb(rgb, [148, 163, 184], 0.34),
                back_stroke: mix_rgb(rgb, [100, 116, 139], 0.38),
                front_stroke: mix_rgb(rgb, [148, 163, 184], 0.42),
            }
        } else if ok_l >= 0.78 {
            Self {
                back_top: shift_oklch_rgb(rgb, -0.025),
                back_bottom: shift_oklch_rgb(rgb, -0.085),
                front_top: mix_rgb(rgb, [255, 255, 255], 0.42),
                front_mid: rgb,
                front_bottom: shift_oklch_rgb(rgb, -0.065),
                back_stroke: shift_oklch_rgb(rgb, -0.14),
                front_stroke: if ok_l >= 0.84 {
                    shift_oklch_rgb(rgb, -0.10)
                } else {
                    mix_rgb(rgb, [255, 255, 255], 0.52)
                },
            }
        } else {
            Self {
                back_top: mix_rgb(rgb, [255, 255, 255], 0.14),
                back_bottom: shift_oklch_rgb(rgb, -0.07),
                front_top: mix_rgb(rgb, [255, 255, 255], 0.46),
                front_mid: mix_rgb(rgb, [255, 255, 255], 0.16),
                front_bottom: shift_oklch_rgb(rgb, -0.08),
                back_stroke: mix_rgb(rgb, [255, 255, 255], 0.48),
                front_stroke: mix_rgb(rgb, [255, 255, 255], 0.68),
            }
        }
    }

    /// Approximate opaque pixel color at the center of the folder's front flap
    /// (`frontGlassGrad` 50% stop at `0.62` alpha composited over `backFlapGrad` midpoint).
    fn center_composite(self) -> Color32 {
        let back_mid = mix_rgb(self.back_top, self.back_bottom, 0.5);
        let blended = mix_rgb(back_mid, self.front_mid, 0.62);
        Color32::from_rgb(blended[0], blended[1], blended[2])
    }
}

/// Automatically picks a contrasting monochrome foreground in the same perceptual OKLCH hue
/// family as `bg` (darker for light surfaces such as light yellow, lighter for dark surfaces).
pub(crate) fn same_hue_contrast_fg(bg: Color32) -> Color32 {
    let opaque = Color32::from_rgb(bg.r(), bg.g(), bg.b());
    let prefer_lighter = Some(
        crate::theme::wcag_contrast(Color32::WHITE, opaque)
            > crate::theme::wcag_contrast(Color32::BLACK, opaque),
    );
    crate::theme::ensure_contrast_against(opaque, &[opaque], 3.5, prefer_lighter)
}

/// Automatically picks a contrasting same-hue monochrome foreground for a symbol painted on top
/// of a folder card with `tint` (e.g., darker yellow on light yellow, lighter blue on dark blue).
pub(crate) fn folder_card_icon_fg(tint: Option<Color32>) -> Color32 {
    let pal = match tint {
        Some(c) => {
            let [r, g, b, _] = c.to_srgba_unmultiplied();
            FolderCardPalette::from_rgb([r, g, b])
        }
        None => FolderCardPalette::default_svg(),
    };
    same_hue_contrast_fg(pal.center_composite())
}

fn apply_folder_card_color(raw_svg: &str, rgb: [u8; 3]) -> String {
    let pal = FolderCardPalette::from_rgb(rgb);
    raw_svg
        .replace("#3fa3f5", "__PC_FC_BACK_TOP__")
        .replace("#2580d4", "__PC_FC_BACK_BOTTOM__")
        .replace("#7fd0ff", "__PC_FC_FRONT_TOP__")
        .replace("#42a5f5", "__PC_FC_FRONT_MID__")
        .replace("#217bd1", "__PC_FC_FRONT_BOTTOM__")
        .replace("#8cd1ff", "__PC_FC_BACK_STROKE__")
        .replace("#b8e7ff", "__PC_FC_FRONT_STROKE__")
        .replace("__PC_FC_BACK_TOP__", &rgb_hex(pal.back_top))
        .replace("__PC_FC_BACK_BOTTOM__", &rgb_hex(pal.back_bottom))
        .replace("__PC_FC_FRONT_TOP__", &rgb_hex(pal.front_top))
        .replace("__PC_FC_FRONT_MID__", &rgb_hex(pal.front_mid))
        .replace("__PC_FC_FRONT_BOTTOM__", &rgb_hex(pal.front_bottom))
        .replace("__PC_FC_BACK_STROKE__", &rgb_hex(pal.back_stroke))
        .replace("__PC_FC_FRONT_STROKE__", &rgb_hex(pal.front_stroke))
}

fn apply_thin_lucide_stroke(svg: &str) -> String {
    if svg.contains("stroke-width=\"1.35\"") {
        svg.replace("stroke-width=\"1.35\"", "stroke-width=\"1.15\"")
    } else {
        svg.replace("stroke-width=\"2\"", "stroke-width=\"1.15\"")
    }
}

fn apply_strong_lucide_stroke(svg: &str) -> String {
    if svg.contains("stroke-width=\"1.35\"") {
        svg.replace("stroke-width=\"1.35\"", "stroke-width=\"2.15\"")
    } else {
        svg.replace("stroke-width=\"2\"", "stroke-width=\"2.15\"")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum LucideStroke {
    Regular,
    Thin,
    Strong,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum IconAssetVariant {
    Lucide,
    LucideThin,
    LucideStrong,
    ToolOutline,
    ToolColor(MulticolorOutline),
    ToolColorDynamic {
        outline: MulticolorOutline,
        rgb: [u8; 3],
    },
    FolderCardDynamic {
        rgb: [u8; 3],
    },
}

/// Natural width-to-height aspect ratio of `assets/icons/navigation/folder-card.svg`.
pub(crate) const FOLDER_CARD_SVG_ASPECT: f32 = 360.0 / 310.0;

const DYNAMIC_ICON_CACHE_CAPACITY: usize = 8;
const FOLDER_CARD_CACHE_CAPACITY: usize = 24;
const MAX_FOLDER_CARD_RASTER_PX: u32 = 384;
const MAX_ICON_RASTER_PX: u32 = 512;
const MAX_ICON_CACHE_ENTRIES: usize = 256;
const MAX_ICON_CACHE_BYTES: usize = 16 * 1024 * 1024;
const STALE_SCALE_GRACE_PASSES: u64 = 2;
const MAX_HOT_SIZES_PER_ICON: usize = 2;

/// Clamps `pixels_per_point` (`native_pixels_per_point * ui_scale`) to a valid finite range.
pub(crate) fn sanitize_pixels_per_point(ppp: f32) -> f32 {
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

/// Pixel-aligned icon placement and target raster dimensions in physical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SnappedIconPlacement {
    pub paint_rect: Rect,
    pub raster_px: [u32; 2],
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

/// Snaps `rect` onto the physical pixel grid centered on `rect.center()` with uniform physical size.
pub(crate) fn snap_icon_rect_to_pixels(
    rect: Rect,
    pixels_per_point: f32,
) -> Option<SnappedIconPlacement> {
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct IconCacheKey {
    icon: Icon,
    variant: IconAssetVariant,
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
    active_ppp_milli: u32,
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
        let mut counts: HashMap<(Icon, IconAssetVariant), usize> = HashMap::new();
        for key in self.entries.keys() {
            *counts.entry((key.icon, key.variant)).or_insert(0) += 1;
        }
        let mut removals: Vec<IconCacheKey> = Vec::new();
        for (group, total_count) in counts {
            if total_count <= MAX_HOT_SIZES_PER_ICON {
                continue;
            }
            let mut candidates: Vec<(u64, IconCacheKey)> = self
                .entries
                .iter()
                .filter(|(k, e)| {
                    (k.icon, k.variant) == group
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
        self.active_ppp_milli = current_ppp_milli;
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

    fn evict_excess_dynamic_colors(&mut self, keep_key: IconCacheKey, outline: MulticolorOutline) {
        let mut matching: Vec<(u64, IconCacheKey)> = self
            .entries
            .iter()
            .filter(|(k, _)| {
                k.icon == keep_key.icon
                    && matches!(
                        k.variant,
                        IconAssetVariant::ToolColorDynamic { outline: o, .. } if o == outline
                    )
            })
            .map(|(k, e)| (e.last_used_seq, *k))
            .collect();
        if matching.len() <= DYNAMIC_ICON_CACHE_CAPACITY {
            return;
        }
        matching.sort_unstable_by_key(|(seq, _)| *seq);
        let mut excess = matching.len() - DYNAMIC_ICON_CACHE_CAPACITY;
        for (_, key) in matching {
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

    fn evict_excess_folder_card_colors(&mut self, keep_key: IconCacheKey) {
        let mut matching: Vec<(u64, IconCacheKey)> = self
            .entries
            .iter()
            .filter(|(k, _)| {
                k.icon == keep_key.icon
                    && matches!(k.variant, IconAssetVariant::FolderCardDynamic { .. })
            })
            .map(|(k, e)| (e.last_used_seq, *k))
            .collect();
        if matching.len() <= FOLDER_CARD_CACHE_CAPACITY {
            return;
        }
        matching.sort_unstable_by_key(|(seq, _)| *seq);
        let mut excess = matching.len() - FOLDER_CARD_CACHE_CAPACITY;
        for (_, key) in matching {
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

    fn enforce_budget(&mut self, keep_key: IconCacheKey, current_pass: u64) {
        while self.entries.len() > MAX_ICON_CACHE_ENTRIES || self.total_bytes > MAX_ICON_CACHE_BYTES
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
        key: IconCacheKey,
        texture: CachedIconTexture,
        byte_size: usize,
        current_pass: u64,
        current_ppp_milli: u32,
    ) {
        self.use_seq = self.use_seq.saturating_add(1);
        self.active_ppp_milli = current_ppp_milli;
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

        if let IconAssetVariant::ToolColorDynamic { outline, .. } = key.variant {
            self.evict_excess_dynamic_colors(key, outline);
        } else if matches!(key.variant, IconAssetVariant::FolderCardDynamic { .. }) {
            self.evict_excess_folder_card_colors(key);
        }
        self.enforce_budget(key, current_pass);
    }
}

fn prepare_icon_svg_and_name(
    icon: Icon,
    variant: IconAssetVariant,
    size_px: [u32; 2],
) -> (String, String) {
    let w = size_px[0];
    let h = size_px[1];
    match variant {
        IconAssetVariant::ToolColorDynamic { outline, rgb } => {
            let recolored = apply_dynamic_tool_color(icon, icon_svg(icon), rgb);
            let svg = recolored.replace("currentColor", outline.hex());
            let name = format!(
                "papercraft-tool-{icon:?}-{outline:?}-{:02x}{:02x}{:02x}-{w}x{h}",
                rgb[0], rgb[1], rgb[2]
            );
            (svg, name)
        }
        IconAssetVariant::FolderCardDynamic { rgb } => {
            let svg = apply_folder_card_color(icon_svg(icon), rgb);
            let name = format!(
                "papercraft-folder-card-{:02x}{:02x}{:02x}-{w}x{h}",
                rgb[0], rgb[1], rgb[2]
            );
            (svg, name)
        }
        IconAssetVariant::ToolColor(mode) => (
            icon_svg(icon).replace("currentColor", mode.hex()),
            format!("papercraft-tool-{icon:?}-{mode:?}-{w}x{h}"),
        ),
        IconAssetVariant::ToolOutline => {
            let outline_svg = icon_outline_svg(icon).unwrap_or_else(|| icon_svg(icon));
            (
                outline_svg.replace("currentColor", "#ffffff"),
                format!("papercraft-tool-outline-{icon:?}-{w}x{h}"),
            )
        }
        IconAssetVariant::Lucide => (
            icon_svg(icon).replace("currentColor", "#ffffff"),
            format!("papercraft-lucide-{icon:?}-{w}x{h}"),
        ),
        IconAssetVariant::LucideThin => {
            let replaced = icon_svg(icon).replace("currentColor", "#ffffff");
            (
                apply_thin_lucide_stroke(&replaced),
                format!("papercraft-lucide-thin-{icon:?}-{w}x{h}"),
            )
        }
        IconAssetVariant::LucideStrong => {
            let replaced = icon_svg(icon).replace("currentColor", "#ffffff");
            (
                apply_strong_lucide_stroke(&replaced),
                format!("papercraft-lucide-strong-{icon:?}-{w}x{h}"),
            )
        }
    }
}

fn rasterize_icon_svg(
    icon: Icon,
    variant: IconAssetVariant,
    size_px: [u32; 2],
) -> Option<(egui::ColorImage, String)> {
    let w = size_px[0].clamp(1, MAX_ICON_RASTER_PX);
    let h = size_px[1].clamp(1, MAX_ICON_RASTER_PX);
    let (svg, tex_name) = prepare_icon_svg_and_name(icon, variant, [w, h]);
    match egui_extras::image::load_svg_bytes_with_size(
        svg.as_bytes(),
        egui::SizeHint::Size {
            width: w,
            height: h,
            maintain_aspect_ratio: false,
        },
        &Default::default(),
    ) {
        Ok(image) => Some((image, tex_name)),
        Err(error) => {
            log::warn!("Could not render embedded SVG {icon:?} ({w}x{h}): {error}");
            None
        }
    }
}

fn icon_cache_id() -> egui::Id {
    egui::Id::unique("papercraft-svg-icon-cache")
}

fn icon_texture(
    ctx: &egui::Context,
    icon: Icon,
    variant: IconAssetVariant,
    size_px: [u32; 2],
    pixels_per_point: f32,
) -> Option<egui::TextureHandle> {
    let clamped_px = [
        size_px[0].clamp(1, MAX_ICON_RASTER_PX),
        size_px[1].clamp(1, MAX_ICON_RASTER_PX),
    ];
    let key = IconCacheKey {
        icon,
        variant,
        size_px: clamped_px,
    };
    let current_pass = ctx.cumulative_pass_nr();
    let current_ppp = ppp_milli(pixels_per_point);
    let cache_id = icon_cache_id();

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

    let (entry, result) =
        if let Some((image, tex_name)) = rasterize_icon_svg(icon, variant, clamped_px) {
            let byte_size = image.size[0]
                .saturating_mul(image.size[1])
                .saturating_mul(4);
            let texture = ctx.load_texture(tex_name, image, egui::TextureOptions::LINEAR);
            (
                CachedIconTexture::Ready(texture.clone()),
                (byte_size, Some(texture)),
            )
        } else {
            (CachedIconTexture::Failed, (0, None))
        };

    ctx.data_mut(|data| {
        let cache = data.get_temp_mut_or_default::<IconTextureCache>(cache_id);
        cache.insert(key, entry, result.0, current_pass, current_ppp);
    });
    result.1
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
    paint_icon_styled_ex(
        painter,
        rect,
        icon,
        color,
        active,
        dynamic_color,
        LucideStroke::Regular,
    );
}

fn paint_icon_styled_ex(
    painter: &egui::Painter,
    rect: Rect,
    icon: Icon,
    color: Color32,
    active: bool,
    dynamic_color: Option<Color32>,
    lucide_stroke: LucideStroke,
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
        let variant = match lucide_stroke {
            LucideStroke::Regular => IconAssetVariant::Lucide,
            LucideStroke::Thin => IconAssetVariant::LucideThin,
            LucideStroke::Strong => IconAssetVariant::LucideStrong,
        };
        (variant, color)
    };
    let ppp = painter.pixels_per_point();
    let Some(placement) = snap_icon_rect_to_pixels(rect, ppp) else {
        return;
    };
    if let Some(texture) = icon_texture(painter.ctx(), icon, variant, placement.raster_px, ppp) {
        painter.image(
            texture.id(),
            placement.paint_rect,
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

/// Paints a Lucide SVG icon centered inside `rect` using PaperCraft's fine toolbar stroke weight.
pub(crate) fn paint_thin_icon(painter: &egui::Painter, rect: Rect, icon: Icon, color: Color32) {
    paint_icon_styled_ex(painter, rect, icon, color, false, None, LucideStroke::Thin);
}

/// Paints a Lucide SVG icon centered inside `rect` using a crisp medium-bold stroke weight
/// for primary actions and touch-sized controls.
pub(crate) fn paint_strong_icon(painter: &egui::Painter, rect: Rect, icon: Icon, color: Color32) {
    paint_icon_styled_ex(
        painter,
        rect,
        icon,
        color,
        false,
        None,
        LucideStroke::Strong,
    );
}

/// Paints the Library grid folder card SVG (`navigation/folder-card.svg`)
/// snapped to physical pixels and dynamically recolored when `color` is `Some`.
pub(crate) fn paint_folder_card_icon(
    painter: &egui::Painter,
    rect: Rect,
    color: Option<Color32>,
    alpha: f32,
) {
    let ppp = painter.pixels_per_point();
    let Some(mut placement) = snap_icon_rect_to_pixels(rect, ppp) else {
        return;
    };
    let max_px = placement.raster_px[0].max(placement.raster_px[1]);
    if max_px > MAX_FOLDER_CARD_RASTER_PX {
        let scale = MAX_FOLDER_CARD_RASTER_PX as f32 / max_px as f32;
        placement.raster_px = [
            ((placement.raster_px[0] as f32 * scale).round() as u32)
                .clamp(1, MAX_FOLDER_CARD_RASTER_PX),
            ((placement.raster_px[1] as f32 * scale).round() as u32)
                .clamp(1, MAX_FOLDER_CARD_RASTER_PX),
        ];
    }
    let variant = match color {
        Some(c) => {
            let [r, g, b, _] = c.to_srgba_unmultiplied();
            IconAssetVariant::FolderCardDynamic { rgb: [r, g, b] }
        }
        None => IconAssetVariant::Lucide,
    };
    let tint = Color32::from_white_alpha((alpha.clamp(0.0, 1.0) * 255.0).round() as u8);
    if let Some(texture) = icon_texture(
        painter.ctx(),
        Icon::FolderCard,
        variant,
        placement.raster_px,
        ppp,
    ) {
        painter.image(
            texture.id(),
            placement.paint_rect,
            Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
            tint,
        );
    }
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
    accent_filled: bool,
}

impl ButtonStyle {
    const fn is_surface(&self) -> bool {
        !self.on_header && !self.borderless_at_rest && !self.accent_filled
    }

    const fn standard(max_width: Option<f32>) -> Self {
        Self {
            max_width,
            height: 30.0,
            min_width: 30.0,
            corner_radius: 9,
            icon_dim: 15.5,
            font_size: 13.0,
            pad_left: 10.0,
            gap: 6.0,
            pad_right: 11.5,
            on_header: false,
            borderless_at_rest: false,
            accent_filled: false,
        }
    }

    const fn compact() -> Self {
        Self {
            max_width: None,
            height: 30.0,
            min_width: 30.0,
            corner_radius: 9,
            icon_dim: 14.5,
            font_size: 12.5,
            pad_left: 9.0,
            gap: 5.5,
            pad_right: 10.5,
            on_header: false,
            borderless_at_rest: false,
            accent_filled: false,
        }
    }

    const fn compact_pill() -> Self {
        Self {
            max_width: None,
            height: 30.0,
            min_width: 30.0,
            corner_radius: 15,
            icon_dim: 14.5,
            font_size: 12.5,
            pad_left: 11.0,
            gap: 5.5,
            pad_right: 12.0,
            on_header: false,
            borderless_at_rest: false,
            accent_filled: false,
        }
    }

    const fn tray_compact() -> Self {
        Self {
            max_width: None,
            height: 32.0,
            min_width: 32.0,
            corner_radius: 10,
            icon_dim: 16.0,
            font_size: 13.0,
            pad_left: 10.0,
            gap: 5.5,
            pad_right: 11.0,
            on_header: false,
            borderless_at_rest: false,
            accent_filled: false,
        }
    }

    const fn toolbar() -> Self {
        Self {
            max_width: None,
            height: TOOLBAR_CONTROL_HEIGHT,
            min_width: TOOLBAR_CONTROL_HEIGHT,
            corner_radius: 12,
            icon_dim: TOOLBAR_ICON_DIM,
            font_size: 13.0,
            pad_left: 9.0,
            gap: 6.0,
            pad_right: 10.0,
            on_header: true,
            borderless_at_rest: false,
            accent_filled: false,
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
            accent_filled: false,
        }
    }

    /// Touch-friendly solid theme-accent button with a crisp strong Lucide icon.
    const fn accent_rect() -> Self {
        Self {
            max_width: None,
            height: 36.0,
            min_width: 36.0,
            corner_radius: 10,
            icon_dim: 16.0,
            font_size: 13.5,
            pad_left: 14.0,
            gap: 6.5,
            pad_right: 16.0,
            on_header: false,
            borderless_at_rest: false,
            accent_filled: true,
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
        let fmt = crate::theme::ui_button_text_format(style.font_size, text_color);
        match max_width {
            Some(limit_w) => {
                let max_text_w = (limit_w - chrome_w).max(12.0);
                let mut job = egui::text::LayoutJob::single_section(txt.to_string(), fmt);
                job.wrap.max_width = max_text_w;
                job.wrap.max_rows = 1;
                job.wrap.break_anywhere = true;
                job.wrap.overflow_character = Some('…');
                ui.painter().layout_job(job)
            }
            None => {
                crate::theme::layout_button_label(ui.painter(), txt, style.font_size, text_color)
            }
        }
    });

    let effective_min = if style.accent_filled && galley.is_some() {
        min_width.max(82.0)
    } else {
        min_width
    };
    let width = match (max_width, &galley) {
        (Some(limit_w), Some(galley)) => {
            (chrome_w + galley.size().x).min(limit_w).max(effective_min)
        }
        (Some(limit_w), None) => min_width.min(limit_w),
        (None, Some(galley)) => (chrome_w + galley.size().x).max(effective_min),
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
            icon_active: selected,
            enabled,
            opts,
            dynamic_color: None,
            icon_tint_override: None,
            lucide_stroke: LucideStroke::Regular,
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

/// Tactile icon-only square button with standard surface chrome and an explicit icon tint.
pub fn sized_tinted_icon_button(
    ui: &mut egui::Ui,
    icon: Icon,
    spec: SquareButtonSpec,
    tint: Color32,
    enabled: bool,
    t: &Tokens,
) -> Response {
    draw_styled_icon_button_with_opts(
        ui,
        icon,
        None,
        ButtonInteractState {
            selected: false,
            icon_active: false,
            enabled,
            opts: RejectClickOptions::default(),
            dynamic_color: None,
            icon_tint_override: Some(tint),
            lucide_stroke: LucideStroke::Regular,
        },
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

/// State for [`sized_borderless_icon_button_with_state`].
#[derive(Clone, Copy, Debug)]
pub struct BorderlessButtonState {
    pub selected: bool,
    pub icon_active: bool,
    pub enabled: bool,
    pub dynamic_color: Option<Color32>,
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
    sized_borderless_icon_button_with_state(
        ui,
        icon,
        spec,
        BorderlessButtonState {
            selected,
            icon_active: selected,
            enabled,
            dynamic_color,
        },
        t,
    )
}

/// [`sized_borderless_icon_button`] allowing the button's selection chrome (`selected`) and
/// multi-color tool icon activation (`icon_active`) to vary independently.
pub fn sized_borderless_icon_button_with_state(
    ui: &mut egui::Ui,
    icon: Icon,
    spec: SquareButtonSpec,
    state: BorderlessButtonState,
    t: &Tokens,
) -> Response {
    draw_styled_icon_button_with_opts(
        ui,
        icon,
        None,
        ButtonInteractState {
            selected: state.selected,
            icon_active: state.icon_active,
            enabled: state.enabled,
            opts: RejectClickOptions::default(),
            dynamic_color: state.dynamic_color,
            icon_tint_override: None,
            lucide_stroke: LucideStroke::Regular,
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
            icon_active: selected,
            enabled,
            opts,
            dynamic_color: None,
            icon_tint_override: None,
            lucide_stroke: LucideStroke::Regular,
        },
        &ButtonStyle::compact(),
        t,
    )
}

/// Touch-friendly rectangular button filled with the theme's accent color (`36.0` px tall).
///
/// Used for primary create actions so they inherit the active theme color with comfortable
/// tap area and crisp stroke weight. Supports disabled-click rejection shake and an explicit ID.
pub fn accent_rect_button_rejectable(
    ui: &mut egui::Ui,
    icon: Icon,
    label: Option<&str>,
    enabled: bool,
    opts: RejectClickOptions,
    t: &Tokens,
) -> Response {
    draw_styled_icon_button_with_opts(
        ui,
        icon,
        label,
        ButtonInteractState {
            selected: false,
            icon_active: false,
            enabled,
            opts,
            dynamic_color: None,
            icon_tint_override: None,
            lucide_stroke: LucideStroke::Strong,
        },
        &ButtonStyle::accent_rect(),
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

/// Toolbar button variant using finer stroke weight (`1.15` vs `2.0`) for utility icons
/// inside the main editor toolbar row so their line weight matches the tool strip.
pub(crate) fn toolbar_thin_icon_button(
    ui: &mut egui::Ui,
    icon: Icon,
    label: Option<&str>,
    selected: bool,
    enabled: bool,
    t: &Tokens,
) -> Response {
    draw_styled_icon_button_with_opts(
        ui,
        icon,
        label,
        ButtonInteractState {
            selected,
            icon_active: selected,
            enabled,
            opts: RejectClickOptions::default(),
            dynamic_color: None,
            icon_tint_override: None,
            lucide_stroke: LucideStroke::Thin,
        },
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
    icon_active: bool,
    enabled: bool,
    opts: RejectClickOptions,
    dynamic_color: Option<Color32>,
    icon_tint_override: Option<Color32>,
    lucide_stroke: LucideStroke,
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
            icon_active: selected,
            enabled,
            opts: RejectClickOptions::default(),
            dynamic_color: None,
            icon_tint_override: None,
            lucide_stroke: LucideStroke::Regular,
        },
        style,
        t,
    )
}

struct StyledButtonFactors {
    selected: bool,
    enabled: bool,
    hover_t: f32,
    press_t: f32,
    select_t: f32,
    enabled_t: f32,
    reject_t: f32,
}

struct StyledButtonColors {
    fill: Color32,
    stroke_color: Color32,
    foreground: Color32,
    icon_foreground: Color32,
}

fn resolve_styled_button_colors(
    style: &ButtonStyle,
    factors: &StyledButtonFactors,
    t: &Tokens,
) -> StyledButtonColors {
    let is_surface = style.is_surface();
    let (text_rest, text_muted_base) = if style.on_header {
        (t.header_fg, t.header_fg_muted)
    } else {
        (t.text, t.text_muted)
    };
    let (rest_fill, active_fill, rest_stroke_base, hover_stroke, active_stroke, active_fg) =
        if style.accent_filled {
            let on_fill =
                crate::motion::lerp_color(t.primary_btn_bg, t.primary_btn_hover, factors.hover_t);
            (
                crate::motion::lerp_color(t.primary_btn_disabled_bg(), on_fill, factors.enabled_t),
                t.primary_btn_hover,
                Color32::TRANSPARENT,
                Color32::TRANSPARENT,
                Color32::TRANSPARENT,
                t.primary_btn_fg,
            )
        } else if style.on_header {
            let hov = crate::motion::lerp_color(
                Color32::TRANSPARENT,
                t.header_control_hover,
                factors.hover_t,
            );
            (
                hov,
                t.header_active_bg,
                Color32::TRANSPARENT,
                Color32::TRANSPARENT,
                Color32::TRANSPARENT,
                t.header_active_fg,
            )
        } else if is_surface {
            let on_fill = crate::motion::lerp_color(
                t.secondary_btn_bg(),
                t.secondary_btn_hover_bg(),
                factors.hover_t,
            );
            let rest_s =
                crate::motion::lerp_color(t.hairline(), t.control_border(), factors.enabled_t);
            let hover_s = crate::motion::lerp_color(t.border, t.text_muted, 0.35);
            (
                crate::motion::lerp_color(
                    t.secondary_btn_disabled_bg(),
                    on_fill,
                    factors.enabled_t,
                ),
                t.accent_soft,
                rest_s,
                hover_s,
                t.accent,
                t.accent,
            )
        } else {
            let hov = crate::motion::lerp_color(
                Color32::TRANSPARENT,
                t.border.gamma_multiply(0.45),
                factors.hover_t,
            );
            (
                hov,
                t.accent_soft,
                Color32::TRANSPARENT,
                t.text_muted.gamma_multiply(0.42),
                t.accent,
                t.accent,
            )
        };
    let mut base_fill = crate::motion::lerp_color(rest_fill, active_fill, factors.select_t);
    if factors.enabled
        && factors.selected
        && factors.hover_t > 0.001
        && style.on_header
        && !style.accent_filled
    {
        let sel_hov_tint =
            crate::motion::lerp_color(t.header_active_bg, t.header_control_hover, 0.45);
        base_fill = crate::motion::lerp_color(base_fill, sel_hov_tint, factors.hover_t * 0.45);
    }
    if factors.press_t > 0.001 {
        let press_tint = if style.accent_filled {
            Color32::from_black_alpha(if t.is_dark { 60 } else { 44 })
        } else if style.on_header {
            crate::motion::lerp_color(base_fill, Color32::BLACK, 0.14)
        } else {
            crate::motion::lerp_color(base_fill, t.text, 0.09)
        };
        base_fill = crate::motion::lerp_color(base_fill, press_tint, factors.press_t * 0.42);
    }
    let rest_stroke = crate::motion::lerp_color(rest_stroke_base, hover_stroke, factors.hover_t);
    let mut base_stroke_color =
        crate::motion::lerp_color(rest_stroke, active_stroke, factors.select_t);
    if factors.enabled
        && factors.selected
        && factors.hover_t > 0.001
        && !style.on_header
        && !style.accent_filled
    {
        base_stroke_color =
            crate::motion::lerp_color(base_stroke_color, t.accent, factors.hover_t * 0.35);
    }
    let (base_foreground, base_icon_foreground) = if style.accent_filled {
        let off_fg = t.text_muted.gamma_multiply(0.75);
        let fg = crate::motion::lerp_color(off_fg, t.primary_btn_fg, factors.enabled_t);
        (fg, fg)
    } else if style.on_header && !t.is_dark && text_rest == Color32::WHITE {
        let quiet = text_rest.gamma_multiply(0.92);
        let hovered_fg = crate::motion::lerp_color(quiet, text_rest, factors.hover_t);
        let on_fg = crate::motion::lerp_color(hovered_fg, active_fg, factors.select_t);
        let off_fg = text_muted_base.gamma_multiply(0.55);
        let c = crate::motion::lerp_color(off_fg, on_fg, factors.enabled_t);
        (c, c)
    } else if style.on_header {
        let on_fg = crate::motion::lerp_color(text_rest, active_fg, factors.select_t);
        let off_fg = t.header_fg_muted.gamma_multiply(0.55);
        let c = crate::motion::lerp_color(off_fg, on_fg, factors.enabled_t);
        (c, c)
    } else {
        let on_text_c = crate::motion::lerp_color(text_rest, active_fg, factors.select_t);
        let icon_active = if t.has_custom_icon_color {
            t.icon_fg
        } else {
            active_fg
        };
        let on_icon_c = crate::motion::lerp_color(t.icon_fg, icon_active, factors.select_t);
        let off_text_c = text_muted_base.gamma_multiply(0.55);
        let off_icon_c = t.icon_fg_muted.gamma_multiply(0.55);
        (
            crate::motion::lerp_color(off_text_c, on_text_c, factors.enabled_t),
            crate::motion::lerp_color(off_icon_c, on_icon_c, factors.enabled_t),
        )
    };
    let (fill, stroke_color, foreground) = crate::motion::lerp_reject_colors(
        base_fill,
        base_stroke_color,
        base_foreground,
        t,
        factors.reject_t,
    );
    let (_, _, icon_foreground) = crate::motion::lerp_reject_colors(
        base_fill,
        base_stroke_color,
        base_icon_foreground,
        t,
        factors.reject_t,
    );
    StyledButtonColors {
        fill,
        stroke_color,
        foreground,
        icon_foreground,
    }
}

fn paint_styled_button_chrome(
    painter: &egui::Painter,
    paint_rect: Rect,
    style: &ButtonStyle,
    factors: &StyledButtonFactors,
    colors: &StyledButtonColors,
    has_focus: bool,
    t: &Tokens,
) {
    let is_surface = style.is_surface();
    let elev_scale = factors.enabled_t * (1.0 - factors.press_t * 0.85);
    if style.accent_filled {
        let stroke = if factors.reject_t <= 0.001 && factors.enabled_t > 0.01 {
            Stroke::new(
                0.75,
                t.button_inner_rim(true).gamma_multiply(factors.enabled_t),
            )
        } else if colors.stroke_color.a() > 0 {
            Stroke::new(1.0, colors.stroke_color)
        } else {
            Stroke::NONE
        };
        crate::squircle::paint_squircle_surface(
            painter,
            paint_rect,
            crate::squircle::SquircleSurface {
                fill: colors.fill,
                stroke,
                corner_radius: style.corner_radius,
                shadow: (elev_scale > 0.02).then(|| t.primary_button_shadow(elev_scale)),
            },
        );
    } else if is_surface {
        let stroke_w = if factors.selected {
            crate::motion::lerp_f32(1.0, 1.25, factors.select_t)
        } else {
            crate::motion::lerp_f32(1.0, 1.25, factors.reject_t * 0.5)
        };
        let stroke = if colors.stroke_color.a() > 0 {
            Stroke::new(stroke_w, colors.stroke_color)
        } else {
            Stroke::NONE
        };
        let shadow = (elev_scale > 0.02 && !factors.selected).then(|| t.button_shadow(elev_scale));
        crate::squircle::paint_squircle_surface(
            painter,
            paint_rect,
            crate::squircle::SquircleSurface {
                fill: colors.fill,
                stroke,
                corner_radius: style.corner_radius,
                shadow,
            },
        );
    } else if colors.fill != Color32::TRANSPARENT || colors.stroke_color.a() > 0 {
        let stroke = if colors.stroke_color.a() > 0 {
            Stroke::new(
                crate::motion::lerp_f32(1.0, 1.5, factors.select_t.max(factors.reject_t * 0.5)),
                colors.stroke_color,
            )
        } else {
            Stroke::NONE
        };
        crate::squircle::paint_squircle(
            painter,
            paint_rect,
            f32::from(style.corner_radius),
            colors.fill,
            stroke,
        );
    } else {
        painter.rect_filled(
            paint_rect,
            CornerRadius::same(style.corner_radius),
            colors.fill,
        );
    }
    if factors.enabled && has_focus {
        crate::squircle::paint_squircle_stroke(
            painter,
            paint_rect.expand(1.5),
            f32::from(style.corner_radius.saturating_add(1)),
            Stroke::new(2.0, t.focus_ring_color()),
        );
    }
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
        let painter = ui.painter();
        let factors = StyledButtonFactors {
            selected,
            enabled,
            hover_t: crate::motion::hover_factor(
                ui.ctx(),
                response.id.with("hov"),
                enabled && response.hovered(),
            ),
            press_t: crate::motion::press_factor(
                ui.ctx(),
                response.id.with("prs"),
                enabled && response.is_pointer_button_down_on(),
            ),
            select_t: crate::motion::select_factor(
                ui.ctx(),
                response.id.with("sel"),
                enabled && selected,
            ),
            enabled_t: crate::motion::enabled_factor(ui.ctx(), response.id.with("en"), enabled),
            reject_t,
        };
        let press_inset = if style.accent_filled || style.is_surface() {
            0.45 * factors.press_t
        } else {
            0.0
        };
        let paint_rect = rect.translate(Vec2::new(shake_x, 0.0)).shrink(press_inset);
        let colors = resolve_styled_button_colors(style, &factors, t);
        paint_styled_button_chrome(
            painter,
            paint_rect,
            style,
            &factors,
            &colors,
            response.has_focus(),
            t,
        );

        let icon_rect = match &galley {
            Some(galley) => {
                let inner_w = icon_dim + style.gap + galley.size().x;
                let natural_chrome = style.pad_left + inner_w + style.pad_right;
                let icon_left = if paint_rect.width() > natural_chrome + 0.5 {
                    paint_rect.center().x - inner_w * 0.5
                } else {
                    paint_rect.left() + style.pad_left
                };
                let icon_rect = Rect::from_center_size(
                    pos2(icon_left + icon_dim * 0.5, paint_rect.center().y),
                    Vec2::splat(icon_dim),
                );
                let text_pos = egui::emath::GuiRounding::round_ui(pos2(
                    icon_rect.right() + style.gap,
                    paint_rect.center().y - galley.size().y * 0.5,
                ));
                painter.galley_with_override_text_color(
                    text_pos,
                    galley.clone(),
                    colors.foreground,
                );
                icon_rect
            }
            None => Rect::from_center_size(paint_rect.center(), Vec2::splat(icon_dim)),
        };
        let icon_fg = if let Some(override_tint) = state.icon_tint_override {
            if enabled {
                override_tint
            } else {
                override_tint.gamma_multiply(0.55)
            }
        } else {
            colors.icon_foreground
        };
        paint_icon_styled_ex(
            painter,
            icon_rect,
            icon,
            icon_fg,
            state.icon_active,
            state.dynamic_color,
            state.lucide_stroke,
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
                font_size: 12.5,
                inner_radius: 9,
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
                inner_radius: 12,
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
                inner_radius: 12,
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
        let fmt = crate::theme::ui_button_text_format(m.font_size, text_color);
        Some(match max_width {
            Some(limit_w) => {
                let max_text_w = (limit_w - chrome_with_label).max(12.0);
                let mut job = egui::text::LayoutJob::single_section(label.to_string(), fmt);
                job.wrap.max_width = max_text_w;
                job.wrap.max_rows = 1;
                job.wrap.break_anywhere = true;
                job.wrap.overflow_character = Some('…');
                ui.painter().layout_job(job)
            }
            None => crate::theme::layout_button_label(ui.painter(), label, m.font_size, text_color),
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

    let r = f32::from(m.inner_radius);
    let (draw_rect, radii) = match chrome.edge {
        SidebarEdge::Left => (
            Rect::from_min_max(pos2(rect.left() - 2.0, rect.top()), rect.max),
            [0.0, r, r, 0.0],
        ),
        SidebarEdge::Right => (
            Rect::from_min_max(rect.min, pos2(rect.right() + 2.0, rect.bottom())),
            [r, 0.0, 0.0, r],
        ),
    };

    let clipped = painter.with_clip_rect(painter.clip_rect().intersect(rect));
    crate::squircle::paint_squircle_corners_filled(&clipped, draw_rect, radii, fill);
}

struct SidebarEdgeContentDraw<'a> {
    id: egui::Id,
    rect: Rect,
    spec: &'a SidebarEdgeButtonSpec<'a>,
    galley: Option<&'a std::sync::Arc<egui::Galley>>,
    hover_t: f32,
    open_t: f32,
    enabled_t: f32,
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
    let on_fg = crate::motion::lerp_color(rest_fg, open_fg, draw.open_t);
    let foreground =
        crate::motion::lerp_color(muted_fg.gamma_multiply(0.55), on_fg, draw.enabled_t);
    let icon_foreground = if draw.on_header || !t.has_custom_icon_color {
        foreground
    } else {
        crate::motion::lerp_color(
            t.icon_fg_muted.gamma_multiply(0.55),
            t.icon_fg,
            draw.enabled_t,
        )
    };
    let chevron_off = if draw.on_header || !t.has_custom_icon_color {
        muted_fg.gamma_multiply(0.45)
    } else {
        t.icon_fg_muted.gamma_multiply(0.45)
    };
    let chevron_on = if !draw.on_header && t.has_custom_icon_color {
        crate::motion::lerp_color(t.icon_fg_muted, t.icon_fg, draw.hover_t.max(draw.open_t))
    } else {
        let rest_chev = crate::motion::lerp_color(muted_fg, chev_hover_fg, draw.hover_t);
        crate::motion::lerp_color(rest_chev, open_fg, draw.open_t)
    };
    let chevron_color = crate::motion::lerp_color(chevron_off, chevron_on, draw.enabled_t);

    let (chevron_icon, target_nudge_x) = match (spec.edge, spec.open) {
        (SidebarEdge::Left, false) => (Icon::NextPage, 1.5 * draw.hover_t),
        (SidebarEdge::Left, true) => (Icon::PrevPage, -1.5 * draw.hover_t),
        (SidebarEdge::Right, false) => (Icon::PrevPage, -1.5 * draw.hover_t),
        (SidebarEdge::Right, true) => (Icon::NextPage, 1.5 * draw.hover_t),
    };
    let nudge_x = crate::motion::eased_value(
        painter.ctx(),
        draw.id.with("chev_nudge"),
        target_nudge_x,
        crate::motion::MICRO_DURATION_S,
    );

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
        let pressed = spec.enabled && response.is_pointer_button_down_on();
        let hover_t = crate::motion::hover_factor(ui.ctx(), response.id.with("hov"), hovered);
        let press_t = crate::motion::press_factor(ui.ctx(), response.id.with("prs"), pressed);
        let open_t = crate::motion::hover_factor(
            ui.ctx(),
            response.id.with("open"),
            spec.enabled && spec.open,
        );
        let enabled_t =
            crate::motion::enabled_factor(ui.ctx(), response.id.with("en"), spec.enabled);
        let painter = ui.painter();
        paint_sidebar_edge_chrome(
            painter,
            &SidebarEdgeChromeDraw {
                rect,
                edge: spec.edge,
                hover_t: (hover_t + press_t * 0.35).clamp(0.0, 1.0),
                open_t,
                on_header,
                m: &m,
            },
            t,
        );
        paint_sidebar_edge_contents(
            painter,
            &SidebarEdgeContentDraw {
                id: response.id,
                rect,
                spec: &spec,
                galley: galley.as_ref(),
                hover_t,
                open_t,
                enabled_t,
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
                track_h: 30.0,
                track_radius: 10,
                pill_radius: 8,
                font_size: 12.5,
                icon_dim: 14.5,
                pad_x: 8.0,
                gap: 5.0,
                equal_width: false,
            },
            Self::TrayCompact => SwitchMetrics {
                track_h: 32.0,
                track_radius: 11,
                pill_radius: 9,
                font_size: 13.0,
                icon_dim: 16.0,
                pad_x: 9.0,
                gap: 5.5,
                equal_width: false,
            },
            Self::Toolbar => SwitchMetrics {
                track_h: TOOLBAR_CONTROL_HEIGHT,
                track_radius: 12,
                pill_radius: 10,
                font_size: 13.0,
                icon_dim: TOOLBAR_ICON_DIM,
                pad_x: 8.0,
                gap: 5.5,
                equal_width: false,
            },
            Self::EqualWidth => SwitchMetrics {
                track_h: 34.0,
                track_radius: 11,
                pill_radius: 9,
                font_size: 13.0,
                icon_dim: 15.0,
                pad_x: 8.0,
                gap: 5.0,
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
    regular_galley: Option<std::sync::Arc<egui::Galley>>,
    medium_galley: Option<std::sync::Arc<egui::Galley>>,
    compact_width: f32,
}

fn measure_switch_segment(
    ui: &egui::Ui,
    opt: &SwitchOption<'_>,
    metrics: &SwitchMetrics,
    seg_h: f32,
) -> MeasuredSegment {
    let text = opt.label.filter(|txt| !txt.is_empty());
    let regular_galley = text.map(|txt| {
        ui.painter().layout_no_wrap(
            txt.to_string(),
            crate::theme::ui_regular_font(metrics.font_size),
            Color32::WHITE,
        )
    });
    let medium_galley = text.map(|txt| {
        crate::theme::layout_button_label(ui.painter(), txt, metrics.font_size, Color32::WHITE)
    });
    // Reserve Medium label width so toggling active state never shifts segment widths.
    let label_w = medium_galley.as_ref().map(|med| med.size().x);
    let compact_width = match (opt.icon.is_some(), label_w) {
        (true, Some(w)) => {
            (metrics.pad_x + metrics.icon_dim + metrics.gap + w + metrics.pad_x).max(seg_h)
        }
        (true, None) => seg_h,
        (false, Some(w)) => (metrics.pad_x + 2.0 + w + metrics.pad_x + 2.0).max(36.0),
        (false, None) => seg_h,
    };
    MeasuredSegment {
        regular_galley,
        medium_galley,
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
    active_fill: Color32,
    fg_muted: Color32,
    fg_rest: Color32,
    active_fg: Color32,
    on_header: bool,
}

impl SwitchPalette {
    fn for_layout(layout: SwitchLayout, t: &Tokens) -> Self {
        let on_header = matches!(layout, SwitchLayout::Toolbar);
        if on_header {
            Self {
                track_bg: t.header_track_bg,
                active_fill: t.header_active_bg,
                fg_muted: t.header_fg_muted,
                fg_rest: t.header_fg,
                active_fg: t.header_active_fg,
                on_header: true,
            }
        } else {
            Self {
                track_bg: t.segmented_track_bg(),
                active_fill: t.segmented_pill_bg(),
                fg_muted: t.text_muted,
                fg_rest: t.text,
                active_fg: t.text,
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
    pressed_flags: &'a [bool],
    metrics: &'a SwitchMetrics,
    layout: SwitchLayout,
}

fn interact_switch_segments(
    ui: &mut egui::Ui,
    track_id: egui::Id,
    options: &[SwitchOption<'_>],
    seg_rects: &[Rect],
) -> (Option<usize>, Vec<bool>, Vec<bool>) {
    let mut clicked = None;
    let mut hovered_flags = Vec::with_capacity(options.len());
    let mut pressed_flags = Vec::with_capacity(options.len());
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
        pressed_flags.push(opt.enabled && resp.is_pointer_button_down_on());
    }
    (clicked, hovered_flags, pressed_flags)
}

fn animate_active_pill(
    ctx: &egui::Context,
    track_id: egui::Id,
    track_rect: Rect,
    target_r: Rect,
    animate_y: bool,
    snap_to_target: bool,
) -> Rect {
    let rel_x0 = target_r.left() - track_rect.left();
    let rel_x1 = target_r.right() - track_rect.left();
    let x0_id = track_id.with("pill_x0");
    let x1_id = track_id.with("pill_x1");
    let y0_id = track_id.with("pill_y0");
    let y1_id = track_id.with("pill_y1");
    if snap_to_target {
        crate::motion::reset_eased_value(ctx, x0_id, rel_x0);
        crate::motion::reset_eased_value(ctx, x1_id, rel_x1);
        if animate_y {
            crate::motion::reset_eased_value(ctx, y0_id, target_r.top() - track_rect.top());
            crate::motion::reset_eased_value(ctx, y1_id, target_r.bottom() - track_rect.top());
        }
    }
    let step_pill = |id: egui::Id, target: f32| {
        crate::motion::eased_value_with_easing(
            ctx,
            id,
            target,
            crate::motion::SWITCH_DURATION_S,
            crate::motion::ease_standard,
        )
    };
    let anim_x0 = track_rect.left() + step_pill(x0_id, rel_x0);
    let anim_x1 = track_rect.left() + step_pill(x1_id, rel_x1);
    if !animate_y {
        return Rect::from_min_max(
            pos2(anim_x0, target_r.top()),
            pos2(anim_x1, target_r.bottom()),
        );
    }
    let rel_y0 = target_r.top() - track_rect.top();
    let rel_y1 = target_r.bottom() - track_rect.top();
    let anim_y0 = track_rect.top() + step_pill(y0_id, rel_y0);
    let anim_y1 = track_rect.top() + step_pill(y1_id, rel_y1);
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
        crate::squircle::paint_squircle_filled(
            p,
            paint.track_rect,
            f32::from(paint.metrics.track_radius),
            pal.track_bg,
        );
    }

    if !paint.divider_xs.is_empty() {
        let div_color = if pal.on_header {
            crate::theme::header_hairline(t)
        } else {
            t.hairline()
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
            paint.hovered_flags[idx],
        );
        let press_t = crate::motion::press_factor(
            ui.ctx(),
            paint.track_id.with(("prs", idx)),
            paint.pressed_flags[idx],
        );
        if opt.enabled && !is_active && (hover_t > 0.02 || press_t > 0.02) {
            let intensity = (hover_t + press_t * 0.45).clamp(0.0, 1.0);
            let hov_fill = if pal.on_header {
                t.header_control_hover.gamma_multiply(intensity)
            } else if t.is_dark {
                Color32::from_white_alpha((14.0 * intensity).round() as u8)
            } else {
                Color32::from_black_alpha((12.0 * intensity).round() as u8)
            };
            crate::squircle::paint_squircle_filled(
                p,
                paint.seg_rects[idx],
                f32::from(paint.metrics.pill_radius),
                hov_fill,
            );
        }
    }

    let valid_active = paint.active.filter(|&i| i < paint.options.len());
    let has_active_id = paint.track_id.with("has_active");
    let prev_has_active_id = paint.track_id.with("prev_has_active");
    let last_pill_idx_id = paint.track_id.with("last_pill_idx");
    let prev_has_active = ui
        .ctx()
        .data(|d| d.get_temp::<bool>(prev_has_active_id))
        .unwrap_or(valid_active.is_some());
    let snap_from_none = valid_active.is_some() && !prev_has_active;
    ui.ctx()
        .data_mut(|d| d.insert_temp(prev_has_active_id, valid_active.is_some()));
    let pill_alpha = crate::motion::select_factor(ui.ctx(), has_active_id, valid_active.is_some());
    if let Some(active_idx) = valid_active {
        ui.ctx()
            .data_mut(|d| d.insert_temp(last_pill_idx_id, active_idx));
    }
    let pill_idx = valid_active.or_else(|| {
        (pill_alpha > 0.01)
            .then(|| {
                ui.ctx()
                    .data(|d| d.get_temp::<usize>(last_pill_idx_id))
                    .filter(|&i| i < paint.seg_rects.len())
            })
            .flatten()
    });
    if let Some(active_idx) = pill_idx {
        let pill_rect = animate_active_pill(
            ui.ctx(),
            paint.track_id,
            paint.track_rect,
            paint.seg_rects[active_idx],
            animate_y,
            snap_from_none,
        );
        let fill = pal.active_fill.gamma_multiply(pill_alpha);
        if pal.on_header {
            crate::squircle::paint_squircle_filled(
                p,
                pill_rect,
                f32::from(paint.metrics.pill_radius),
                fill,
            );
        } else {
            let rim = if t.is_dark {
                Color32::from_white_alpha((18.0 * pill_alpha).round() as u8)
            } else {
                t.surface_rim().gamma_multiply(0.55 * pill_alpha)
            };
            crate::squircle::paint_squircle_surface(
                p,
                pill_rect,
                crate::squircle::SquircleSurface {
                    fill,
                    stroke: Stroke::new(0.75, rim),
                    corner_radius: paint.metrics.pill_radius,
                    shadow: Some(t.segmented_pill_shadow(pill_alpha)),
                },
            );
        }
    }

    for (idx, opt) in paint.options.iter().enumerate() {
        let is_active = paint.active == Some(idx);
        let enabled_t =
            crate::motion::enabled_factor(ui.ctx(), paint.track_id.with(("en", idx)), opt.enabled);
        let select_t = crate::motion::select_factor(
            ui.ctx(),
            paint.track_id.with(("sel", idx)),
            opt.enabled && is_active,
        );
        let hover_t = crate::motion::hover_factor(
            ui.ctx(),
            paint.track_id.with(("hov", idx)),
            paint.hovered_flags[idx],
        );
        let rest_fg = if pal.on_header && !t.is_dark {
            pal.fg_rest.gamma_multiply(0.90)
        } else {
            let mix = if pal.on_header { 0.7 } else { 0.58 };
            crate::motion::lerp_color(pal.fg_muted, pal.fg_rest, mix)
        };
        let hovered_fg = crate::motion::lerp_color(rest_fg, pal.fg_rest, hover_t);
        let on_fg = crate::motion::lerp_color(hovered_fg, pal.active_fg, select_t);
        let fg = crate::motion::lerp_color(pal.fg_muted.gamma_multiply(0.55), on_fg, enabled_t);
        let icon_fg = if !pal.on_header {
            let icon_rest = if t.has_custom_icon_color {
                t.icon_fg_muted
            } else {
                rest_fg
            };
            let icon_hovered = if t.has_custom_icon_color {
                t.icon_fg
            } else {
                pal.fg_rest
            };
            let icon_on = crate::motion::lerp_color(
                crate::motion::lerp_color(icon_rest, icon_hovered, hover_t),
                t.accent_icon_fg(),
                select_t,
            );
            crate::motion::lerp_color(t.icon_fg_muted.gamma_multiply(0.55), icon_on, enabled_t)
        } else {
            fg
        };
        let seg_galley = if is_active {
            paint.measured[idx].medium_galley.as_ref()
        } else {
            paint.measured[idx].regular_galley.as_ref()
        };
        let press_t = crate::motion::press_factor(
            ui.ctx(),
            paint.track_id.with(("prs", idx)),
            paint.pressed_flags[idx],
        );
        let seg_rect = if is_active && press_t > 0.001 {
            paint.seg_rects[idx].shrink(0.35 * press_t)
        } else {
            paint.seg_rects[idx]
        };
        paint_switch_segment_content(
            p,
            &SegmentContentDraw {
                seg_rect,
                icon: opt.icon,
                galley: seg_galley,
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

    let (clicked, hovered_flags, pressed_flags) =
        interact_switch_segments(ui, track_id, options, &seg_rects);
    let effective_active = clicked.or(active);
    if clicked.is_some() {
        ui.ctx().request_repaint();
    }
    paint_switch_track_and_segments(
        ui,
        &SwitchPaintCtx {
            track_id,
            track_rect,
            seg_rects: &seg_rects,
            divider_xs: &divider_xs,
            options,
            measured: &measured,
            active: effective_active,
            hovered_flags: &hovered_flags,
            pressed_flags: &pressed_flags,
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

    let (clicked, hovered_flags, pressed_flags) =
        interact_switch_segments(ui, track_id, options, &seg_rects);
    let effective_active = clicked.or(active);
    if clicked.is_some() {
        ui.ctx().request_repaint();
    }
    paint_switch_track_and_segments(
        ui,
        &SwitchPaintCtx {
            track_id,
            track_rect,
            seg_rects: &seg_rects,
            divider_xs: &[],
            options,
            measured: &measured,
            active: effective_active,
            hovered_flags: &hovered_flags,
            pressed_flags: &pressed_flags,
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
        let hov = crate::motion::hover_factor(ui.ctx(), resp.id.with("hov"), resp.hovered());
        let press = crate::motion::press_factor(
            ui.ctx(),
            resp.id.with("prs"),
            resp.is_pointer_button_down_on(),
        );
        let fill_a = (0.45 * hov + 0.20 * press).clamp(0.0, 0.70);
        if fill_a > 0.01 {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(4), t.border.gamma_multiply(fill_a));
        }
        let fg = crate::motion::lerp_color(color, t.icon_fg, hov.max(press));
        paint_icon(ui.painter(), rect.shrink(2.5), Icon::Close, fg);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tooltip)
}

/// Outer width (in logical points) of the capsule boolean toggle switch.
pub const TOGGLE_SWITCH_WIDTH: f32 = 50.0;
/// Outer height (in logical points) of the capsule boolean toggle switch.
pub const TOGGLE_SWITCH_HEIGHT: f32 = 24.0;
const TOGGLE_THUMB_PAD: f32 = 2.0;
pub(crate) const TOGGLE_THUMB_WIDTH: f32 = 28.0;
pub(crate) const TOGGLE_THUMB_HEIGHT: f32 = 20.0;
const TOGGLE_THUMB_PRESS_EXPAND_W: f32 = 3.0;
const TOGGLE_THUMB_PRESS_EXPAND_H: f32 = 1.0;

/// Returns a neutral capsule track color that preserves contrast behind a theme-colored
/// `thumb_color` across Light, Dark, and Infinite themes.
fn neutral_contrast_track(thumb_color: Color32, t: &Tokens) -> Color32 {
    if t.is_dark {
        let dark_base = crate::motion::lerp_color(t.field_bg, t.border, 0.72);
        let light_base = crate::motion::lerp_color(t.text, t.text_muted, 0.35);
        if crate::theme::wcag_contrast(thumb_color, dark_base) >= 2.6 {
            dark_base
        } else {
            light_base
        }
    } else {
        let light_base = crate::motion::lerp_color(t.toolbar_bg, t.border, 0.58);
        let dark_base = crate::motion::lerp_color(t.text, t.panel_bg, 0.16);
        if crate::theme::wcag_contrast(thumb_color, light_base) >= 2.6 {
            light_base
        } else {
            dark_base
        }
    }
}

/// Renders an animated boolean capsule toggle switch (`50x24`) with a theme-colored elongated
/// thumb when ON, borderless neutral contrast pill track, and soft elevation shadow.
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
    let (rect, mut resp) =
        ui.allocate_exact_size(Vec2::new(TOGGLE_SWITCH_WIDTH, TOGGLE_SWITCH_HEIGHT), sense);
    if interactive && resp.clicked() {
        *on = !*on;
        resp.mark_changed();
        ui.ctx().request_repaint();
    }
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, interactive, *on, ""));

    if ui.is_rect_visible(rect) {
        let base_id = ui.make_persistent_id(id_salt);
        let anim_t = crate::motion::select_factor(ui.ctx(), base_id, *on);
        let hover_t = crate::motion::hover_factor(
            ui.ctx(),
            base_id.with("hov"),
            interactive && resp.hovered(),
        );
        let press_t = crate::motion::press_factor(
            ui.ctx(),
            base_id.with("prs"),
            interactive && resp.is_pointer_button_down_on(),
        );
        // When `!ui.is_enabled()`, an outer `add_enabled_ui(false, ...)` already fades painter opacity.
        let alpha = if !ui.is_enabled() {
            1.0
        } else {
            let enabled_t = crate::motion::enabled_factor(ui.ctx(), base_id.with("en"), enabled);
            crate::motion::lerp_f32(0.55, 1.0, enabled_t)
        };
        let off_track = if t.is_dark {
            crate::motion::lerp_color(t.field_bg, t.border, 0.72)
        } else {
            crate::motion::lerp_color(t.toolbar_bg, t.border, 0.58)
        };
        let on_track = neutral_contrast_track(t.primary_btn_bg, t);
        let rest_track_fill = crate::motion::lerp_color(off_track, on_track, anim_t);
        let track_fill = if hover_t > 0.01 {
            let hover_target = if t.is_dark { t.text_muted } else { t.border };
            crate::motion::lerp_color(rest_track_fill, hover_target, hover_t * 0.25)
        } else {
            rest_track_fill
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
        let shadow_a = (base_shadow_a * alpha * (1.0 + 0.25 * hover_t))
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
        let on_knob_fill = if hover_t > 0.01 {
            crate::motion::lerp_color(t.primary_btn_bg, t.primary_btn_hover, hover_t * 0.65)
        } else {
            t.primary_btn_bg
        };
        let knob_fill =
            crate::motion::lerp_color(off_knob_fill, on_knob_fill, anim_t).gamma_multiply(alpha);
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

/// Renders a full-width, word-wrapping checkbox row with smooth standard-easing state transitions.
pub fn animated_checkbox_row(
    ui: &mut egui::Ui,
    id_salt: impl egui::AsIdSalt,
    checked: &mut bool,
    label: &str,
    font_size: f32,
    enabled: bool,
    t: &Tokens,
) -> Response {
    let interactive = enabled && ui.is_enabled();
    let box_size = 18.0_f32;
    let gap = 9.0_f32;
    let avail_w = ui.available_width().max(box_size + gap + 32.0);
    let label_w = (avail_w - box_size - gap).max(32.0);

    let mut job = egui::text::LayoutJob::single_section(
        label.to_string(),
        egui::TextFormat {
            font_id: egui::FontId::proportional(font_size),
            color: t.text,
            ..Default::default()
        },
    );
    job.wrap.max_width = label_w;
    let galley = ui.painter().layout_job(job);
    let line_h = ui.fonts_mut(|f| f.row_height(&egui::FontId::proportional(font_size)));
    let is_multiline = galley.size().y > line_h * 1.35;
    let row_h = galley.size().y.max(box_size) + 4.0;

    let sense = if interactive {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (row_rect, mut resp) = ui.allocate_exact_size(Vec2::new(avail_w, row_h), sense);
    let base_id = ui.make_persistent_id(id_salt);
    if interactive && resp.clicked() {
        *checked = !*checked;
        resp.mark_changed();
        ui.ctx().request_repaint();
    }
    resp.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::CheckBox, interactive, *checked, label)
    });

    if ui.is_rect_visible(row_rect) {
        let sel_t = crate::motion::select_factor(ui.ctx(), base_id.with("sel"), *checked);
        let hov_t = crate::motion::hover_factor(
            ui.ctx(),
            base_id.with("hov"),
            interactive && resp.hovered(),
        );
        let press_t = crate::motion::press_factor(
            ui.ctx(),
            base_id.with("prs"),
            interactive && resp.is_pointer_button_down_on(),
        );
        let enabled_t = crate::motion::enabled_factor(ui.ctx(), base_id.with("en"), interactive);

        let box_top = if is_multiline {
            row_rect.top() + 2.0
        } else {
            row_rect.center().y - box_size * 0.5
        };
        let box_rect = Rect::from_min_size(pos2(row_rect.left(), box_top), Vec2::splat(box_size))
            .shrink(0.75 * press_t);

        let rest_fill = crate::motion::lerp_color(t.field_bg, t.toolbar_bg, hov_t * 0.45);
        let on_fill = crate::motion::lerp_color(t.primary_btn_bg, t.primary_btn_hover, hov_t * 0.5);
        let fill = crate::motion::lerp_color(rest_fill, on_fill, sel_t)
            .gamma_multiply(crate::motion::lerp_f32(0.55, 1.0, enabled_t));
        let rest_border = crate::motion::lerp_color(t.control_border(), t.accent, hov_t * 0.55);
        let border = crate::motion::lerp_color(rest_border, t.primary_btn_bg, sel_t)
            .gamma_multiply(crate::motion::lerp_f32(0.55, 1.0, enabled_t));

        let p = ui.painter();
        if hov_t > 0.02 {
            let halo = t.accent.gamma_multiply(0.10 * hov_t);
            crate::squircle::paint_squircle_filled(p, box_rect.expand(3.0), 8.0, halo);
        }
        crate::squircle::paint_squircle(p, box_rect, 5.0, fill, Stroke::new(1.25, border));
        if sel_t > 0.02 {
            let scale = crate::motion::lerp_f32(0.55, 1.0, sel_t);
            let check_rect = Rect::from_center_size(box_rect.center(), Vec2::splat(12.5 * scale));
            let check_fg = t
                .primary_btn_fg
                .gamma_multiply(sel_t * crate::motion::lerp_f32(0.55, 1.0, enabled_t));
            paint_icon(p, check_rect, Icon::Check, check_fg);
        }
        if interactive && resp.has_focus() {
            crate::squircle::paint_squircle_stroke(
                p,
                box_rect.expand(2.0),
                6.5,
                Stroke::new(2.0, t.focus_ring_color()),
            );
        }

        let text_fg =
            crate::motion::lerp_color(t.text_muted.gamma_multiply(0.70), t.text, enabled_t);
        let text_y = if is_multiline {
            row_rect.top() + 2.0
        } else {
            row_rect.center().y - galley.size().y * 0.5
        };
        p.galley_with_override_text_color(
            pos2(row_rect.left() + box_size + gap, text_y),
            galley,
            text_fg,
        );
    }

    if interactive {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

/// Interaction state for [`paint_animated_radio`].
#[derive(Clone, Copy, Debug)]
pub struct RadioVisualState {
    pub selected: bool,
    pub hovered: bool,
    pub pressed: bool,
    pub enabled: bool,
}

/// Paints a smooth animated radio button dot indicator using standard easing.
pub fn paint_animated_radio(
    ui: &egui::Ui,
    center: Pos2,
    id: egui::Id,
    state: RadioVisualState,
    t: &Tokens,
) {
    let sel_t = crate::motion::select_factor(ui.ctx(), id.with("radio_sel"), state.selected);
    let hov_t = crate::motion::hover_factor(
        ui.ctx(),
        id.with("radio_hov"),
        state.enabled && state.hovered,
    );
    let press_t = crate::motion::press_factor(
        ui.ctx(),
        id.with("radio_prs"),
        state.enabled && state.pressed,
    );
    let enabled_t = crate::motion::enabled_factor(ui.ctx(), id.with("radio_en"), state.enabled);
    let alpha = crate::motion::lerp_f32(0.55, 1.0, enabled_t);
    let radius = 8.0 - 0.6 * press_t;
    let p = ui.painter();

    if hov_t > 0.02 {
        p.circle_filled(center, radius + 3.0, t.accent.gamma_multiply(0.10 * hov_t));
    }
    let rest_border = crate::motion::lerp_color(t.control_border(), t.accent, hov_t * 0.55);
    let border = crate::motion::lerp_color(rest_border, t.accent, sel_t).gamma_multiply(alpha);
    let fill = t.field_bg.gamma_multiply(alpha);
    p.circle_filled(center, radius, fill);
    p.circle_stroke(
        center,
        radius,
        Stroke::new(crate::motion::lerp_f32(1.25, 1.75, sel_t), border),
    );
    if sel_t > 0.02 {
        let dot_r = 4.2 * sel_t;
        p.circle_filled(center, dot_r, t.accent.gamma_multiply(sel_t * alpha));
    }
}

/// Visual configuration for [`paint_capsule_slider`].
pub(crate) struct CapsuleSliderVisuals {
    /// Outer borderless rounded track rectangle.
    pub track_rect: Rect,
    /// Horizontal center of the floating capsule thumb.
    pub thumb_cx: f32,
    /// Resting thumb width and height in logical points.
    pub thumb_size: Vec2,
    /// Optional thumb override; when `None`, uses `t.primary_btn_bg` blended toward `t.primary_btn_hover`.
    pub thumb_color: Option<Color32>,
    /// Whether the neutral progress track segment left of the thumb is painted.
    pub show_fill: bool,
    /// Whether the slider is enabled/interactive.
    pub interactive: bool,
    /// Combined hover/drag emphasis in `0.0..=1.0`.
    pub active_t: f32,
    /// Active drag/press emphasis in `0.0..=1.0`.
    pub drag_t: f32,
}

/// Paints a borderless neutral pill slider track with a theme-colored pill capsule thumb matching
/// [`toggle_switch`] and soft elevation shadow. Returns the painted thumb bounds.
pub(crate) fn paint_capsule_slider(
    painter: &egui::Painter,
    vis: &CapsuleSliderVisuals,
    t: &Tokens,
) -> Rect {
    if !vis.track_rect.is_positive()
        || !vis.track_rect.left().is_finite()
        || !vis.track_rect.right().is_finite()
        || !vis.track_rect.top().is_finite()
        || !vis.track_rect.bottom().is_finite()
    {
        return Rect::NOTHING;
    }

    let active_t = crate::motion::clamp01(vis.active_t);
    let drag_t = crate::motion::clamp01(vis.drag_t);
    let track_h = vis.track_rect.height().max(1.0);
    let track_cr = CornerRadius::same((track_h * 0.5).round().clamp(1.0, 255.0) as u8);
    let disabled_alpha = if vis.interactive { 1.0 } else { 0.55 };

    let thumb_base = if !vis.interactive {
        t.text_muted.gamma_multiply(0.55)
    } else {
        vis.thumb_color.unwrap_or_else(|| {
            crate::motion::lerp_color(t.primary_btn_bg, t.primary_btn_hover, active_t)
        })
    };
    let unfilled_base = if vis.interactive {
        neutral_contrast_track(thumb_base, t)
    } else if t.is_dark {
        crate::motion::lerp_color(t.field_bg, t.border, 0.72)
    } else {
        crate::motion::lerp_color(t.toolbar_bg, t.border, 0.58)
    };
    let progress_fill = if vis.interactive {
        if t.is_dark {
            crate::motion::lerp_color(thumb_base, t.panel_bg, 0.45)
        } else {
            crate::motion::lerp_color(thumb_base, t.field_bg, 0.42)
        }
    } else {
        crate::motion::lerp_color(t.border, t.text_muted, 0.30)
    };

    painter.rect_filled(
        vis.track_rect,
        track_cr,
        unfilled_base.gamma_multiply(disabled_alpha),
    );

    let thumb_cx = if vis.thumb_cx.is_finite() {
        vis.thumb_cx
            .clamp(vis.track_rect.left(), vis.track_rect.right())
    } else {
        vis.track_rect.left()
    };
    if vis.show_fill {
        let fill_right = thumb_cx.clamp(vis.track_rect.left(), vis.track_rect.right());
        if fill_right - vis.track_rect.left() >= 1.0 {
            let fill_rect =
                Rect::from_min_max(vis.track_rect.min, pos2(fill_right, vis.track_rect.max.y));
            painter.rect_filled(
                fill_rect,
                track_cr,
                progress_fill.gamma_multiply(disabled_alpha),
            );
        }
    }

    let base_w = if vis.thumb_size.x.is_finite() {
        vis.thumb_size.x.max(8.0)
    } else {
        TOGGLE_THUMB_WIDTH
    };
    let base_h = if vis.thumb_size.y.is_finite() {
        vis.thumb_size.y.max(8.0)
    } else {
        TOGGLE_THUMB_HEIGHT
    };
    let thumb_w = base_w + drag_t * TOGGLE_THUMB_PRESS_EXPAND_W;
    let thumb_h = base_h + drag_t * TOGGLE_THUMB_PRESS_EXPAND_H;
    let thumb_center = pos2(thumb_cx, vis.track_rect.center().y);
    let thumb_rect = Rect::from_center_size(thumb_center, Vec2::new(thumb_w, thumb_h));
    let thumb_cr = CornerRadius::same((thumb_h * 0.5).round().clamp(1.0, 255.0) as u8);

    let base_shadow_a = if t.is_dark { 72.0 } else { 28.0 };
    let shadow_a = (base_shadow_a * disabled_alpha * (1.0 + 0.25 * active_t))
        .round()
        .clamp(0.0, 255.0) as u8;
    if shadow_a > 0 {
        let shadow = egui::Shadow {
            offset: [0, 1],
            blur: if drag_t > 0.05 { 5 } else { 4 },
            spread: 0,
            color: Color32::from_black_alpha(shadow_a),
        };
        painter.add(egui::Shape::Rect(shadow.as_shape(thumb_rect, thumb_cr)));
    }

    let thumb_fill = if !vis.interactive {
        t.panel_bg.gamma_multiply(0.88)
    } else {
        thumb_base
    };
    let thumb_stroke = if !vis.interactive {
        Stroke::new(1.0, t.border.gamma_multiply(0.75))
    } else {
        Stroke::NONE
    };
    painter.rect(
        thumb_rect,
        thumb_cr,
        thumb_fill,
        thumb_stroke,
        StrokeKind::Inside,
    );

    thumb_rect
}

/// Configuration for a right-aligned capsule toggle switch row.
pub struct ToggleSwitchRowSpec<'a> {
    pub label: &'a str,
    pub subtitle: Option<&'a str>,
    pub tooltip: &'a str,
    pub enabled: bool,
    pub min_height: f32,
}

fn measure_toggle_row_text_height(
    ui: &egui::Ui,
    label: &str,
    subtitle: Option<&str>,
    label_w: f32,
) -> f32 {
    let title_h = egui::WidgetText::from(egui::RichText::new(label).size(13.0))
        .into_galley(
            ui,
            Some(egui::TextWrapMode::Wrap),
            label_w,
            egui::TextStyle::Body,
        )
        .size()
        .y;
    let Some(sub) = subtitle.filter(|s| !s.is_empty()) else {
        return title_h;
    };
    let sub_h = egui::WidgetText::from(egui::RichText::new(sub).size(11.5))
        .into_galley(
            ui,
            Some(egui::TextWrapMode::Wrap),
            label_w,
            egui::TextStyle::Body,
        )
        .size()
        .y;
    title_h + 2.0 + sub_h
}

/// Renders a settings row using right-to-left auto layout so every toggle switch aligns flush
/// to the right edge regardless of label length or wrapping, with optional subtitle and height floor.
pub fn toggle_switch_row_detailed(
    ui: &mut egui::Ui,
    id_salt: impl egui::AsIdSalt,
    spec: ToggleSwitchRowSpec<'_>,
    on: &mut bool,
    t: &Tokens,
) -> Response {
    let was_on = *on;
    let interactive = spec.enabled && ui.is_enabled();
    let gap = 10.0_f32;
    let row_w = ui.available_width().max(TOGGLE_SWITCH_WIDTH);
    let label_w = (row_w - TOGGLE_SWITCH_WIDTH - gap).max(24.0);
    let text_h = measure_toggle_row_text_height(ui, spec.label, spec.subtitle, label_w);
    let min_h = if spec.min_height.is_finite() {
        spec.min_height.max(0.0)
    } else {
        0.0
    };
    let row_h = text_h.max(TOGGLE_SWITCH_HEIGHT).max(min_h);
    let label_color = if interactive { t.text } else { t.text_muted };
    let label_sense = if interactive {
        Sense::click()
    } else {
        Sense::hover()
    };

    ui.allocate_ui_with_layout(
        Vec2::new(row_w, row_h),
        egui::Layout::right_to_left(egui::Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let mut switch_resp = toggle_switch(ui, id_salt, on, spec.enabled, t);
            if !spec.tooltip.is_empty() {
                switch_resp = switch_resp.on_hover_text(spec.tooltip);
            }

            ui.add_space(gap);
            let mut label_resp = ui
                .allocate_ui_with_layout(
                    Vec2::new(label_w, row_h),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        let title_label = egui::Label::new(
                            egui::RichText::new(spec.label)
                                .size(13.0)
                                .color(label_color),
                        )
                        .wrap()
                        .sense(label_sense);
                        if let Some(sub) = spec.subtitle.filter(|s| !s.is_empty()) {
                            let top_pad = ((row_h - text_h) * 0.5).max(0.0);
                            ui.with_layout(egui::Layout::top_down(egui::Align::LEFT), |ui| {
                                ui.spacing_mut().item_spacing.y = 2.0;
                                if top_pad > 0.0 {
                                    ui.add_space(top_pad);
                                }
                                let title_resp = ui.add(title_label);
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(sub).size(11.5).color(t.text_muted),
                                    )
                                    .wrap(),
                                );
                                title_resp
                            })
                            .inner
                        } else {
                            ui.add(title_label)
                        }
                    },
                )
                .inner;
            if interactive {
                label_resp = label_resp.on_hover_cursor(egui::CursorIcon::PointingHand);
            }
            if !spec.tooltip.is_empty() {
                label_resp = label_resp.on_hover_text(spec.tooltip);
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
    toggle_switch_row_detailed(
        ui,
        id_salt,
        ToggleSwitchRowSpec {
            label,
            subtitle: None,
            tooltip,
            enabled,
            min_height: 0.0,
        },
        on,
        t,
    )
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
        paint_icon(ui.painter(), icon_rect, icon, t.accent_icon_fg());
        ui.add(egui::Label::new(crate::theme::ui_heading(title, 15.5, t.text)).wrap());
    });
    ui.add(egui::Label::new(crate::theme::ui_subtitle(subtitle, t.text_muted)).wrap());
    ui.add_space(4.0);
}

#[cfg(test)]
mod tests {
    use super::{
        Icon, IconAssetVariant, MulticolorOutline, SidebarEdge, SidebarEdgeButtonSpec,
        SidebarEdgeSize, SwitchLayout, SwitchOption, TOOLBAR_CONTROL_HEIGHT, TOOLBAR_ICON_DIM,
        icon_texture, max_width_icon_button, max_width_icon_button_width, paint_icon,
        paint_icon_with_active, segmented_switch, segmented_switch_grid,
        segmented_switch_grid_size, sidebar_edge_button, sidebar_edge_button_sized,
        sidebar_edge_button_sized_width, sidebar_edge_button_width, toggle_switch,
        toggle_switch_row, toggle_switch_row_enabled, toolbar_icon_button,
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
            (Icon::PdfFile, "PdfFile"),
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
            (Icon::QuickShapes, "QuickShapes"),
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
            (Icon::FolderSidebar, "FolderSidebar"),
            (Icon::FolderSidebarOpen, "FolderSidebarOpen"),
            (Icon::FolderCard, "FolderCard"),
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
            (Icon::GripVertical, "GripVertical"),
            (Icon::Text, "Text"),
            (Icon::Globe, "Globe"),
            (Icon::Community, "Community"),
            (Icon::Home, "Home"),
            (Icon::Lock, "Lock"),
            (Icon::LockOpen, "LockOpen"),
            (Icon::ShieldKey, "ShieldKey"),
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
            (Icon::Fullscreen, "Fullscreen"),
            (Icon::ExitFullscreen, "ExitFullscreen"),
            (Icon::Equation, "Equation"),
            (Icon::Blueprint, "Blueprint"),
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
            crate::theme::ensure_ui_fonts_installed(&ctx);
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
        assert!((empty_rect.width() - 30.0).abs() < 0.01);
        assert!(empty_text.is_empty());

        let (neg_rect, _, _) = run_case("Math", -10.0);
        assert!((neg_rect.width() - 30.0).abs() < 0.01);

        let (nan_rect, _, nan_text) = run_case("Math", f32::NAN);
        assert!(nan_rect.width().is_finite() && nan_rect.width() >= 30.0);
        assert_eq!(nan_text, "Math");

        let (inf_rect, _, inf_text) = run_case("Math", f32::INFINITY);
        assert!(inf_rect.width().is_finite() && inf_rect.width() >= 30.0);
        assert_eq!(inf_text, "Math");
    }

    fn collect_fill_rects(shapes: &[egui::epaint::ClippedShape], fill: Color32) -> Vec<Rect> {
        fn walk(shape: &egui::Shape, fill: Color32, out: &mut Vec<Rect>) {
            match shape {
                egui::Shape::Rect(r) if r.fill == fill => out.push(r.rect),
                egui::Shape::Path(p) if p.closed && p.fill == fill => {
                    out.push(p.visual_bounding_rect());
                }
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
        let pill_rects = collect_fill_rects(&out.shapes, t.segmented_pill_bg());
        out.drop_without_applying_deltas();

        assert!((compact_rect.height() - 30.0).abs() < 0.01);
        assert!((equal_rect.height() - 34.0).abs() < 0.01);
        assert!((five_rect.height() - 30.0).abs() < 0.01);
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
            let pills = collect_fill_rects(&out.shapes, t.segmented_pill_bg());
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
    fn sidebar_folder_assets_use_light_tintable_fills() {
        for icon in [Icon::FolderSidebar, Icon::FolderSidebarOpen] {
            let svg = super::icon_svg(icon);
            assert!(svg.contains("viewBox=\"0 0 24 20\""));
            assert!(svg.contains("fill=\"currentColor\""));
            assert!(svg.contains("fill-opacity="));
            assert!(svg.contains("stroke=\"currentColor\""));
            assert!(!svg.contains("#342B4B"));
            assert!(!svg.contains("#6F4EC4"));
        }
    }

    #[test]
    fn multicolor_tool_icons_adapt_outline_independently_of_alpha() {
        assert!(Icon::FountainPen.is_multicolor());
        assert!(Icon::Select.is_multicolor());
        assert!(Icon::Sticker.is_multicolor());
        assert!(Icon::StickyNote.is_multicolor());
        assert!(Icon::InsertSpace.is_multicolor());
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
        const {
            assert!(TOOLBAR_ICON_DIM >= 24.0);
        }
        assert_eq!(
            MulticolorOutline::from_foreground(light_disabled),
            MulticolorOutline::LightInk
        );
    }

    #[test]
    fn dynamic_tool_colors_recolor_primary_swatches_and_preserve_secondary_parts() {
        use super::{
            DynamicToolPalette, apply_dynamic_tool_color, icon_outline_svg, icon_svg,
            paint_icon_styled,
        };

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
            Icon::StickyNote,
            Icon::InsertSpace,
            Icon::Equation,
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
        fn extract_vb(s: &str) -> &str {
            let start = s.find("viewBox=\"").expect("viewBox") + 9;
            let end = start + s[start..].find('"').expect("viewBox end");
            &s[start..end]
        }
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
            Icon::StickyNote,
            Icon::InsertSpace,
            Icon::Equation,
        ] {
            let color_svg = icon_svg(icon);
            let outline_svg = icon_outline_svg(icon).expect("tool outline svg");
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
        // Thin toolbar utility Lucide icons rasterize cleanly without touching rest-of-app icons.
        for util_icon in [
            Icon::PageLock,
            Icon::PageLockOpen,
            Icon::ClearPage,
            Icon::Export,
            Icon::Fullscreen,
            Icon::ExitFullscreen,
        ] {
            assert!(
                icon_texture(&ctx, util_icon, IconAssetVariant::LucideThin, [25, 25], 1.0)
                    .is_some(),
                "expected LucideThin texture for {util_icon:?}"
            );
            assert!(
                icon_svg(util_icon).contains("stroke-width=\"1.35\""),
                "rest-of-app Lucide SVG {util_icon:?} should keep base 1.35 stroke-width"
            );
            assert!(
                super::apply_thin_lucide_stroke(icon_svg(util_icon))
                    .contains("stroke-width=\"1.15\""),
                "LucideThin helper must thin {util_icon:?} to 1.15 stroke-width"
            );
        }
        // Strong Lucide stroke variant rasterizes cleanly for touch controls and primary actions.
        for strong_icon in [
            Icon::Plus,
            Icon::GridView,
            Icon::ListView,
            Icon::ChevronDown,
        ] {
            assert!(
                icon_texture(
                    &ctx,
                    strong_icon,
                    IconAssetVariant::LucideStrong,
                    [20, 20],
                    1.0
                )
                .is_some(),
                "expected LucideStrong texture for {strong_icon:?}"
            );
            assert!(
                super::apply_strong_lucide_stroke(icon_svg(strong_icon))
                    .contains("stroke-width=\"2.15\""),
                "LucideStrong helper must strengthen {strong_icon:?} to 2.15 stroke-width"
            );
        }
        out.drop_without_applying_deltas();
    }

    #[test]
    fn icons_snap_to_physical_pixels_and_rasterize_1_to_1_across_scales_and_zooms() {
        let mut meshes_seen = 0usize;
        for (native_ppp, zoom_factor) in [
            (1.0_f32, 1.0_f32),
            (1.25, 1.0),
            (1.5, 1.0),
            (1.75, 1.0),
            (2.0, 1.0),
            (1.0, 0.75),
            (1.25, 1.25),
            (1.5, 2.0),
        ] {
            let ctx = egui::Context::default();
            ctx.set_zoom_factor(zoom_factor);
            let rect_a = Rect::from_min_size(pos2(20.0, 20.0), Vec2::splat(15.0));
            let rect_b = Rect::from_min_size(pos2(54.3, 20.7), Vec2::splat(15.0));
            let tool_rect = Rect::from_min_size(pos2(90.5, 18.5), Vec2::splat(25.0));
            let out = ctx.run_ui(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(200.0, 100.0))),
                    viewports: std::iter::once((
                        egui::ViewportId::ROOT,
                        egui::ViewportInfo {
                            native_pixels_per_point: Some(native_ppp),
                            ..Default::default()
                        },
                    ))
                    .collect(),
                    ..Default::default()
                },
                |ui| {
                    paint_icon(ui.painter(), rect_a, Icon::Settings, Color32::WHITE);
                    paint_icon(ui.painter(), rect_b, Icon::Settings, Color32::WHITE);
                    paint_icon_with_active(
                        ui.painter(),
                        tool_rect,
                        Icon::FountainPen,
                        Color32::BLACK,
                        true,
                    );
                },
            );
            let effective_ppp = out.pixels_per_point;
            let primitives = ctx.tessellate(out.shapes.clone(), effective_ppp);
            out.drop_without_applying_deltas();

            let mut settings_tex_ids = Vec::new();
            let tex_mgr = ctx.tex_manager();
            let tex_guard = tex_mgr.read();
            for clipped in &primitives {
                let Primitive::Mesh(mesh) = &clipped.primitive else {
                    continue;
                };
                if mesh.texture_id == egui::TextureId::Managed(0) {
                    continue;
                }
                let meta = tex_guard
                    .meta(mesh.texture_id)
                    .expect("icon texture metadata should exist");
                for quad in mesh.vertices.as_chunks::<4>().0 {
                    meshes_seen += 1;
                    let mut bounds = Rect::NOTHING;
                    for v in quad {
                        bounds.extend_with(v.pos);
                        let px_x = v.pos.x * effective_ppp;
                        let px_y = v.pos.y * effective_ppp;
                        assert!(
                            (px_x - px_x.round()).abs() < 1e-2
                                && (px_y - px_y.round()).abs() < 1e-2,
                            "expected integer physical pixel vertex at ppp={effective_ppp}, got ({px_x}, {px_y})"
                        );
                    }
                    let phys_w = (bounds.width() * effective_ppp).round() as usize;
                    let phys_h = (bounds.height() * effective_ppp).round() as usize;
                    assert_eq!(
                        phys_w, phys_h,
                        "square icon became non-square at ppp={effective_ppp}"
                    );
                    assert_eq!(
                        meta.size,
                        [phys_w, phys_h],
                        "expected 1:1 texture-to-display size at ppp={effective_ppp}"
                    );
                    if phys_w == (15.0 * effective_ppp).round() as usize {
                        settings_tex_ids.push(mesh.texture_id);
                    }
                }
            }
            assert_eq!(settings_tex_ids.len(), 2);
            assert_eq!(
                settings_tex_ids[0], settings_tex_ids[1],
                "sibling icons at different fractional offsets must share 1 cached TextureId"
            );
        }
        assert!(meshes_seen >= 24);
    }

    #[test]
    fn rasterized_icons_preserve_continuous_strokes_at_desktop_scales() {
        for (icon, variant, [w, h]) in [
            (Icon::Settings, IconAssetVariant::Lucide, [15, 15]),
            (Icon::Settings, IconAssetVariant::Lucide, [19, 19]),
            (Icon::PageLock, IconAssetVariant::LucideThin, [25, 25]),
            (Icon::FountainPen, IconAssetVariant::ToolOutline, [25, 25]),
            (
                Icon::FountainPen,
                IconAssetVariant::ToolColor(MulticolorOutline::DarkInk),
                [31, 31],
            ),
        ] {
            let (image, _) = super::rasterize_icon_svg(icon, variant, [w, h])
                .expect("icon SVG must rasterize at target physical size");
            assert_eq!(image.size, [w as usize, h as usize]);
            assert!(
                image.pixels.iter().any(|p| p.a() > 160),
                "expected solid stroke coverage for {icon:?} at {w}x{h}"
            );
        }

        // Left border of PageLock (`M9 20.5H5.5a2 2 0 0 1-2-2v-14...`) runs vertically along x≈3.5/24
        // and should remain unbroken on every row across the middle 45% of height even at 25x25.
        let (lock_img, _) =
            super::rasterize_icon_svg(Icon::PageLock, IconAssetVariant::LucideThin, [25, 25])
                .expect("PageLock raster");
        let y_start = (lock_img.height() * 25) / 100;
        let y_end = (lock_img.height() * 70) / 100;
        for y in y_start..=y_end {
            let max_alpha = (1..=6).map(|x| lock_img[(x, y)].a()).max().unwrap_or(0);
            assert!(
                max_alpha >= 96,
                "broken vertical stroke in PageLock row {y}: max_alpha={max_alpha}"
            );
        }

        // Settings top slider bar (`M19 7h-9`) runs horizontally around y≈7/24 across x≈10..19
        // (`[6.25..11.875]` in 15px grid, so pixel columns 7..=11 sit cleanly inside the stroke body).
        let (settings_img, _) =
            super::rasterize_icon_svg(Icon::Settings, IconAssetVariant::Lucide, [15, 15])
                .expect("Settings 15x15 raster");
        for x in 7..=11 {
            let max_alpha = (2..=6).map(|y| settings_img[(x, y)].a()).max().unwrap_or(0);
            assert!(
                max_alpha >= 96,
                "broken horizontal stroke in Settings col {x}: max_alpha={max_alpha}"
            );
        }

        // Blueprint drafting compass remains crisp, centered, and tintable at 15x15 and 16x16.
        let bp_svg = super::icon_svg(Icon::Blueprint);
        assert!(
            bp_svg.contains("fill=\"currentColor\"") && !bp_svg.contains("#7DD3FC"),
            "Blueprint SVG must use currentColor so paint_icon applies exact blueprint_blue tint"
        );
        for dim in [15, 16] {
            let (bp_img, _) =
                super::rasterize_icon_svg(Icon::Blueprint, IconAssetVariant::Lucide, [dim, dim])
                    .expect("Blueprint raster");
            assert_eq!(bp_img.size, [dim as usize, dim as usize]);
            assert!(
                bp_img.pixels.iter().any(|p| p.a() > 200),
                "expected solid fill coverage for Blueprint at {dim}x{dim}"
            );
            let mid_x = bp_img.width() / 2;
            let y_leg_start = (bp_img.height() * 55) / 100;
            let y_leg_end = (bp_img.height() * 80) / 100;
            for y in y_leg_start..=y_leg_end {
                let left_alpha = (0..mid_x).map(|x| bp_img[(x, y)].a()).max().unwrap_or(0);
                let right_alpha = (mid_x..bp_img.width())
                    .map(|x| bp_img[(x, y)].a())
                    .max()
                    .unwrap_or(0);
                assert!(
                    left_alpha >= 96 && right_alpha >= 96,
                    "broken compass legs in Blueprint {dim}x{dim} row {y}: left={left_alpha} right={right_alpha}"
                );
            }
            let bp_ref = &bp_img;
            let head_alpha = (0..(bp_img.height() * 45) / 100)
                .flat_map(|y| ((mid_x - 2)..=(mid_x + 2)).map(move |x| bp_ref[(x, y)].a()))
                .max()
                .unwrap_or(0);
            assert!(
                head_alpha >= 160,
                "missing compass crown/hinge in Blueprint {dim}x{dim}: head_alpha={head_alpha}"
            );
        }
    }

    #[test]
    fn icon_cache_evicts_stale_scales_intermediate_sizes_and_dynamic_colors_without_leaking() {
        let ctx = egui::Context::default();
        let icons = [
            (Icon::Undo, false, None),
            (Icon::Settings, false, None),
            (Icon::ClearPage, false, None),
            (Icon::Select, true, None),
            (Icon::Eraser, true, None),
            (
                Icon::FountainPen,
                true,
                Some(Color32::from_rgb(37, 99, 235)),
            ),
        ];
        let scales = [1.0_f32, 1.15, 1.25, 1.35, 1.5, 1.75, 2.0, 2.5];
        let mut alloc_counts = Vec::new();
        for &ppp in &scales {
            for frame in 0..=super::STALE_SCALE_GRACE_PASSES {
                let out = ctx.run_ui(
                    RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(300.0, 80.0))),
                        viewports: std::iter::once((
                            egui::ViewportId::ROOT,
                            egui::ViewportInfo {
                                native_pixels_per_point: Some(ppp),
                                ..Default::default()
                            },
                        ))
                        .collect(),
                        time: Some((alloc_counts.len() as f64) * 0.1 + frame as f64 * 0.02),
                        ..Default::default()
                    },
                    |ui| {
                        for (idx, &(icon, active, dyn_color)) in icons.iter().enumerate() {
                            let r = Rect::from_min_size(
                                pos2(8.0 + idx as f32 * 32.0, 8.0),
                                Vec2::splat(20.0),
                            );
                            super::paint_icon_styled(
                                ui.painter(),
                                r,
                                icon,
                                Color32::WHITE,
                                active,
                                dyn_color,
                            );
                        }
                    },
                );
                out.drop_without_applying_deltas();
            }
            alloc_counts.push(ctx.tex_manager().read().num_allocated());
        }

        let cache_len = ctx.data(|d| {
            d.get_temp::<super::IconTextureCache>(super::icon_cache_id())
                .map_or(0, |c| c.entries.len())
        });
        assert_eq!(
            cache_len,
            icons.len(),
            "stale textures from prior scales must be evicted so only active scale remains"
        );
        let max_alloc = alloc_counts.iter().copied().max().unwrap_or(0);
        let final_alloc = alloc_counts.last().copied().unwrap_or(0);
        assert!(
            final_alloc <= max_alloc && final_alloc <= icons.len() + 2,
            "TextureManager leaked old-DPI textures: alloc_counts={alloc_counts:?}"
        );

        // Resizing one icon through 12 sizes at constant scale evicts intermediate sizes
        // while keeping 2 concurrently-drawn sizes warm.
        for size in 14..=25 {
            let out = ctx.run_ui(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(300.0, 80.0))),
                    viewports: std::iter::once((
                        egui::ViewportId::ROOT,
                        egui::ViewportInfo {
                            native_pixels_per_point: Some(1.0),
                            ..Default::default()
                        },
                    ))
                    .collect(),
                    ..Default::default()
                },
                |ui| {
                    let r = Rect::from_min_size(pos2(10.0, 10.0), Vec2::splat(size as f32));
                    paint_icon(ui.painter(), r, Icon::Search, Color32::WHITE);
                },
            );
            out.drop_without_applying_deltas();
        }
        for _ in 0..=super::STALE_SCALE_GRACE_PASSES {
            let out = ctx.run_ui(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(300.0, 80.0))),
                    viewports: std::iter::once((
                        egui::ViewportId::ROOT,
                        egui::ViewportInfo {
                            native_pixels_per_point: Some(1.0),
                            ..Default::default()
                        },
                    ))
                    .collect(),
                    ..Default::default()
                },
                |ui| {
                    let r1 = Rect::from_min_size(pos2(10.0, 10.0), Vec2::splat(15.0));
                    let r2 = Rect::from_min_size(pos2(40.0, 10.0), Vec2::splat(25.0));
                    paint_icon(ui.painter(), r1, Icon::Search, Color32::WHITE);
                    paint_icon(ui.painter(), r2, Icon::Search, Color32::WHITE);
                },
            );
            out.drop_without_applying_deltas();
        }
        let search_entries: Vec<[u32; 2]> = ctx.data(|d| {
            d.get_temp::<super::IconTextureCache>(super::icon_cache_id())
                .map(|c| {
                    c.entries
                        .keys()
                        .filter(|k| k.icon == Icon::Search && k.variant == IconAssetVariant::Lucide)
                        .map(|k| k.size_px)
                        .collect()
                })
                .unwrap_or_default()
        });
        assert_eq!(search_entries.len(), 2, "got {search_entries:?}");
        assert!(search_entries.contains(&[15, 15]));
        assert!(search_entries.contains(&[25, 25]));

        // Sweeping 20 dynamic tool colors keeps entries bounded by DYNAMIC_ICON_CACHE_CAPACITY.
        for i in 0_u8..20 {
            let dyn_c = Color32::from_rgb(20 + i.saturating_mul(10), 80, 220 - i.saturating_mul(8));
            let _ = icon_texture(
                &ctx,
                Icon::FountainPen,
                IconAssetVariant::ToolColorDynamic {
                    outline: MulticolorOutline::DarkInk,
                    rgb: [dyn_c.r(), dyn_c.g(), dyn_c.b()],
                },
                [25, 25],
                1.0,
            );
        }
        let dyn_count = ctx.data(|d| {
            d.get_temp::<super::IconTextureCache>(super::icon_cache_id())
                .map_or(0, |c| {
                    c.entries
                        .keys()
                        .filter(|k| {
                            k.icon == Icon::FountainPen
                                && matches!(
                                    k.variant,
                                    IconAssetVariant::ToolColorDynamic {
                                        outline: MulticolorOutline::DarkInk,
                                        ..
                                    }
                                )
                        })
                        .count()
                })
        });
        assert_eq!(dyn_count, super::DYNAMIC_ICON_CACHE_CAPACITY);

        // Hostile rects and scale factors never panic and cap raster size cleanly.
        for bad_rect in [
            Rect::from_min_size(pos2(f32::NAN, 10.0), Vec2::splat(16.0)),
            Rect::from_min_size(pos2(10.0, 10.0), Vec2::splat(f32::INFINITY)),
            Rect::from_min_size(pos2(10.0, 10.0), Vec2::splat(-5.0)),
            Rect::from_min_size(pos2(10.0, 10.0), Vec2::ZERO),
        ] {
            assert!(super::snap_icon_rect_to_pixels(bad_rect, 1.0).is_none());
        }
        for bad_ppp in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 0.0, -2.0] {
            assert_eq!(super::sanitize_pixels_per_point(bad_ppp), 1.0);
        }
        let huge = super::snap_icon_rect_to_pixels(
            Rect::from_min_size(Pos2::ZERO, Vec2::splat(100_000.0)),
            2.0,
        )
        .expect("huge finite rect should clamp raster pixels instead of panicking");
        assert!(huge.raster_px[0] <= super::MAX_ICON_RASTER_PX);
        assert!(huge.raster_px[1] <= super::MAX_ICON_RASTER_PX);
    }

    #[test]
    fn segmented_switch_click_targets_clicked_segment_immediately_and_requests_repaint() {
        fn find_pill_left(
            shapes: &[egui::epaint::ClippedShape],
            pill_fill: Color32,
        ) -> Option<f32> {
            fn visit(shape: &egui::Shape, pill_fill: Color32) -> Option<f32> {
                match shape {
                    egui::Shape::Path(path) if path.closed && path.fill == pill_fill => {
                        Some(path.visual_bounding_rect().left())
                    }
                    egui::Shape::Vec(items) => items.iter().find_map(|s| visit(s, pill_fill)),
                    _ => None,
                }
            }
            shapes.iter().find_map(|c| visit(&c.shape, pill_fill))
        }

        let ctx = egui::Context::default();
        let t = Tokens::light();
        let mut active_idx = 0usize;
        let opts = [
            SwitchOption::new(None, Some("Grid"), "Grid", true),
            SwitchOption::new(None, Some("List"), "List", true),
        ];

        let run_frame = |time: f64,
                         events: Vec<egui::Event>,
                         active: &mut usize,
                         seg1_rect: &mut Rect|
         -> (
            Vec<egui::epaint::ClippedShape>,
            Option<usize>,
            std::time::Duration,
        ) {
            let mut clicked = None;
            let raw = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(320.0, 80.0))),
                time: Some(time),
                predicted_dt: 0.02,
                events,
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                let (c, resp) = segmented_switch(
                    ui,
                    "test_switch_immediate_target",
                    &opts,
                    Some(*active),
                    SwitchLayout::Compact,
                    &t,
                );
                let track = resp.rect;
                *seg1_rect = Rect::from_min_max(
                    pos2(track.center().x + 4.0, track.top() + 2.0),
                    pos2(track.right() - 2.0, track.bottom() - 2.0),
                );
                if let Some(idx) = c {
                    *active = idx;
                }
                clicked = c;
            });
            let shapes = out.shapes.clone();
            let repaint_delay = out
                .viewport_output
                .get(&egui::ViewportId::ROOT)
                .map(|o| o.repaint_delay)
                .unwrap_or_default();
            out.drop_without_applying_deltas();
            (shapes, clicked, repaint_delay)
        };

        let mut seg1_rect = Rect::NOTHING;
        let mut settled_shapes = Vec::new();
        for step in 0..4 {
            settled_shapes = run_frame(
                f64::from(step) * 0.05,
                Vec::new(),
                &mut active_idx,
                &mut seg1_rect,
            )
            .0;
        }
        let x0_before = find_pill_left(&settled_shapes, t.segmented_pill_bg())
            .expect("settled active pill shape on segment 0");

        // Press then release on segment 1 ("List").
        let click_pos = seg1_rect.center();
        let _ = run_frame(
            0.25,
            vec![
                egui::Event::PointerMoved(click_pos),
                egui::Event::PointerButton {
                    pos: click_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            &mut active_idx,
            &mut seg1_rect,
        );

        let (release_shapes, clicked, repaint_delay) = run_frame(
            0.27,
            vec![egui::Event::PointerButton {
                pos: click_pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
            &mut active_idx,
            &mut seg1_rect,
        );
        assert_eq!(clicked, Some(1));
        assert_eq!(active_idx, 1);
        assert!(
            repaint_delay <= std::time::Duration::from_millis(20),
            "clicking segmented_switch must schedule immediate animation repaint"
        );

        // On the click frame, the transition begins cleanly with standard ease-in (no snap),
        // moves smoothly partway toward segment 1 over the next frames, and settles at segment 1.
        let x0_click = find_pill_left(&release_shapes, t.segmented_pill_bg())
            .expect("active pill shape on click frame");
        assert!(
            (x0_click - x0_before).abs() <= 1.0,
            "standard ease-in must not jump abruptly on click frame (before={x0_before}, click={x0_click})"
        );
        let mut x0_mid = x0_click;
        for step in 1..=3 {
            let (mid_shapes, _, _) = run_frame(
                0.27 + f64::from(step) * 0.03,
                Vec::new(),
                &mut active_idx,
                &mut seg1_rect,
            );
            x0_mid = find_pill_left(&mid_shapes, t.segmented_pill_bg())
                .expect("active pill shape mid-transition");
        }
        assert!(
            x0_mid > x0_before + 1.0 && x0_mid < seg1_rect.left() - 1.0,
            "pill animation must glide smoothly partway toward segment 1 (before={x0_before}, mid={x0_mid}, target={})",
            seg1_rect.left()
        );
        let mut x0_settled = x0_mid;
        for step in 4..=10 {
            let (settled_shapes, _, _) = run_frame(
                0.27 + f64::from(step) * 0.03,
                Vec::new(),
                &mut active_idx,
                &mut seg1_rect,
            );
            x0_settled = find_pill_left(&settled_shapes, t.segmented_pill_bg())
                .expect("active pill shape settled");
        }
        assert!(
            (x0_settled - seg1_rect.left()).abs() <= 4.0,
            "pill animation must settle on segment 1 (settled={x0_settled}, target={})",
            seg1_rect.left()
        );
    }

    #[test]
    fn segmented_switch_uses_borderless_track_shadowed_pill_and_medium_active_label() {
        let ctx = egui::Context::default();
        let t = Tokens::light();
        let opts = [
            SwitchOption::new(None, Some("80%"), "80%", true),
            SwitchOption::new(None, Some("100%"), "100%", true),
        ];
        let out = ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(320.0, 80.0))),
                ..Default::default()
            },
            |ui| {
                let _ = segmented_switch(
                    ui,
                    "sw_elevated_pill_test",
                    &opts,
                    Some(1),
                    SwitchLayout::Compact,
                    &t,
                );
            },
        );
        let mut has_borderless_track = false;
        let mut has_shadowed_pill = false;
        let mut reg_labels = Vec::new();
        let mut med_labels = Vec::new();
        let mut bold_labels = Vec::new();
        let medium_family = egui::FontFamily::Name(crate::theme::UI_MEDIUM_FONT_FAMILY.into());
        let bold_family = egui::FontFamily::Name(crate::theme::UI_BOLD_FONT_FAMILY.into());

        #[allow(clippy::too_many_arguments)]
        fn visit(
            shape: &egui::Shape,
            t: &Tokens,
            medium_family: &egui::FontFamily,
            bold_family: &egui::FontFamily,
            has_track: &mut bool,
            has_shadow: &mut bool,
            bold_labels: &mut Vec<String>,
            med_labels: &mut Vec<String>,
            reg_labels: &mut Vec<String>,
        ) {
            match shape {
                egui::Shape::Path(p)
                    if p.closed && p.fill == t.segmented_track_bg() && p.stroke.width == 0.0 =>
                {
                    *has_track = true;
                }
                egui::Shape::Vec(items) => {
                    let shadow = items
                        .iter()
                        .any(|s| matches!(s, egui::Shape::Rect(r) if r.blur_width > 0.0));
                    let pill = items.iter().any(|s| {
                        matches!(s, egui::Shape::Path(p) if p.closed && p.fill == t.segmented_pill_bg())
                    });
                    if shadow && pill {
                        *has_shadow = true;
                    }
                    for item in items {
                        visit(
                            item,
                            t,
                            medium_family,
                            bold_family,
                            has_track,
                            has_shadow,
                            bold_labels,
                            med_labels,
                            reg_labels,
                        );
                    }
                }
                egui::Shape::Text(txt) => {
                    let family = &txt.galley.job.sections[0].format.font_id.family;
                    if family == bold_family {
                        bold_labels.push(txt.galley.text().to_owned());
                    } else if family == medium_family {
                        med_labels.push(txt.galley.text().to_owned());
                    } else if *family == egui::FontFamily::Proportional {
                        reg_labels.push(txt.galley.text().to_owned());
                    }
                }
                _ => {}
            }
        }
        for clipped in &out.shapes {
            visit(
                &clipped.shape,
                &t,
                &medium_family,
                &bold_family,
                &mut has_borderless_track,
                &mut has_shadowed_pill,
                &mut bold_labels,
                &mut med_labels,
                &mut reg_labels,
            );
        }
        out.drop_without_applying_deltas();
        assert!(has_borderless_track, "expected borderless recessed track");
        assert!(has_shadowed_pill, "expected shadowed elevated active pill");
        assert!(
            bold_labels.is_empty(),
            "expected no heavy 700 bold on switch labels"
        );
        assert!(
            med_labels.iter().any(|s| s == "100%"),
            "expected Medium (500) weight on active segment label"
        );
        assert!(
            reg_labels.iter().any(|s| s == "80%"),
            "expected Regular (400) weight on inactive segment label"
        );
    }

    #[test]
    fn styled_icon_and_accent_buttons_use_medium_font_and_elevated_surfaces() {
        let ctx = egui::Context::default();
        let t = Tokens::light();
        let medium_family = egui::FontFamily::Name(crate::theme::UI_MEDIUM_FONT_FAMILY.into());
        let mut new_rect = Rect::NOTHING;
        let out = ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 120.0))),
                ..Default::default()
            },
            |ui| {
                crate::theme::apply_light_visuals(ui.ctx());
                let _ = super::icon_button(ui, Icon::Edit, Some("Edit"), false, true, &t);
                let _ = super::compact_icon_button(ui, Icon::Reset, Some("Reset"), false, true, &t);
                new_rect = super::accent_rect_button_rejectable(
                    ui,
                    Icon::Plus,
                    Some("New"),
                    true,
                    super::RejectClickOptions::default(),
                    &t,
                )
                .rect;
            },
        );
        let mut med_labels = Vec::new();
        let mut fills = Vec::new();
        fn visit(
            shape: &egui::Shape,
            medium_family: &egui::FontFamily,
            med_labels: &mut Vec<String>,
            fills: &mut Vec<Color32>,
        ) {
            match shape {
                egui::Shape::Path(p) if p.closed => fills.push(p.fill),
                egui::Shape::Text(txt) => {
                    if txt.galley.job.sections[0].format.font_id.family == *medium_family {
                        med_labels.push(txt.galley.text().to_owned());
                    }
                }
                egui::Shape::Vec(items) => {
                    for s in items {
                        visit(s, medium_family, med_labels, fills);
                    }
                }
                _ => {}
            }
        }
        for cs in &out.shapes {
            visit(&cs.shape, &medium_family, &mut med_labels, &mut fills);
        }
        out.drop_without_applying_deltas();

        assert!(
            new_rect.height() >= 36.0 && new_rect.width() >= 82.0,
            "expected robust hero accent button bounds, got {new_rect:?}"
        );
        assert!(fills.contains(&t.secondary_btn_bg()));
        assert!(fills.contains(&t.primary_btn_bg));
        for lbl in ["Edit", "Reset", "New"] {
            assert!(
                med_labels.iter().any(|s| s == lbl),
                "expected Medium font on button {lbl:?}, got {med_labels:?}"
            );
        }
    }

    #[test]
    fn folder_card_svg_recolors_dynamically_and_rasterizes_without_sentinel_leaks() {
        let raw = super::icon_svg(Icon::FolderCard);
        assert!(raw.contains("viewBox=\"0 0 360 310\""));
        assert!(!Icon::FolderCard.is_multicolor());
        assert!(!Icon::FolderCard.supports_dynamic_color());

        let mut samples = vec![
            [0x00, 0x00, 0x00],
            [0xFF, 0xFF, 0xFF],
            [0x25, 0x89, 0xE6],
            [0x3F, 0xA3, 0xF5],
        ];
        for &(_, hex) in papercraft_doc::FOLDER_COLOR_PRESETS {
            let c = papercraft_color::Color::from_hex(hex).expect("valid preset hex");
            let rgba = c.to_rgba8();
            samples.push([rgba[0], rgba[1], rgba[2]]);
        }
        for rgb in samples {
            let recolored = super::apply_folder_card_color(raw, rgb);
            assert!(
                !recolored.contains("__PC_FC_"),
                "unresolved sentinel for {rgb:?}: {recolored}"
            );
            assert!(recolored.contains("viewBox=\"0 0 360 310\""));
        }

        // Verify actual SVG rasterization produces expected orange and green interior pixels.
        let (orange_img, _) = super::rasterize_icon_svg(
            Icon::FolderCard,
            IconAssetVariant::FolderCardDynamic {
                rgb: [0xEA, 0x58, 0x0C],
            },
            [180, 155],
        )
        .expect("orange folder card raster");
        let orange_center = orange_img[(90, 90)];
        assert!(
            orange_center.a() > 160 && orange_center.r() > orange_center.b().saturating_add(60),
            "expected opaque orange pixel at folder interior, got {orange_center:?}"
        );

        let (green_img, _) = super::rasterize_icon_svg(
            Icon::FolderCard,
            IconAssetVariant::FolderCardDynamic {
                rgb: [0x16, 0xA3, 0x4A],
            },
            [180, 155],
        )
        .expect("green folder card raster");
        let green_center = green_img[(90, 90)];
        assert!(
            green_center.a() > 160 && green_center.g() > green_center.r().saturating_add(40),
            "expected opaque green pixel at folder interior, got {green_center:?}"
        );

        // Sweeping more than FOLDER_CARD_CACHE_CAPACITY colors evicts older entries cleanly.
        let ctx = egui::Context::default();
        for i in 0_u8..30 {
            let _ = icon_texture(
                &ctx,
                Icon::FolderCard,
                IconAssetVariant::FolderCardDynamic {
                    rgb: [20 + i.saturating_mul(7), 90, 220 - i.saturating_mul(6)],
                },
                [90, 78],
                1.0,
            );
        }
        let cached_count = ctx.data(|d| {
            d.get_temp::<super::IconTextureCache>(super::icon_cache_id())
                .map_or(0, |c| {
                    c.entries
                        .keys()
                        .filter(|k| {
                            k.icon == Icon::FolderCard
                                && matches!(k.variant, IconAssetVariant::FolderCardDynamic { .. })
                        })
                        .count()
                })
        });
        assert_eq!(cached_count, super::FOLDER_CARD_CACHE_CAPACITY);
    }

    #[test]
    fn folder_card_icon_fg_picks_contrasting_same_hue_shade() {
        let hue_deg = |c: Color32| -> f32 {
            let [h, _, _] = papercraft_color::Color::from_rgba8(c.r(), c.g(), c.b(), 255).to_hsv();
            h * 360.0
        };
        let hue_diff = |a: Color32, b: Color32| -> f32 {
            let d = (hue_deg(a) - hue_deg(b)).abs();
            d.min(360.0 - d)
        };
        let rel_lum = |c: Color32| -> f32 {
            papercraft_color::relative_luminance(papercraft_color::Color::from_rgba8(
                c.r(),
                c.g(),
                c.b(),
                255,
            ))
        };

        // Light yellow folder -> visibly darker yellow in the same hue spectrum.
        let light_yellow = Color32::from_rgb(0xFE, 0xF0, 0x8A);
        let light_yellow_bg =
            super::FolderCardPalette::from_rgb([0xFE, 0xF0, 0x8A]).center_composite();
        let light_yellow_fg = super::folder_card_icon_fg(Some(light_yellow));
        assert!(crate::theme::wcag_contrast(light_yellow_fg, light_yellow_bg) >= 3.5);
        assert!(rel_lum(light_yellow_fg) < rel_lum(light_yellow_bg));
        assert!(
            hue_diff(light_yellow_fg, light_yellow_bg) < 20.0,
            "expected darker yellow in same hue as {light_yellow_bg:?}, got {light_yellow_fg:?}"
        );
        let [_, ly_s, _] = papercraft_color::Color::from_rgba8(
            light_yellow_fg.r(),
            light_yellow_fg.g(),
            light_yellow_fg.b(),
            255,
        )
        .to_hsv();
        assert!(
            ly_s > 0.25,
            "yellow emoji fg should stay chromatic, got s={ly_s}"
        );

        // Default sky-blue and saturated presets keep high contrast and matching hue family.
        for tint in [
            None,
            Some(Color32::from_rgb(0xFA, 0xCC, 0x15)),
            Some(Color32::from_rgb(0x25, 0x63, 0xEB)),
            Some(Color32::from_rgb(0x0D, 0x94, 0x88)),
            Some(Color32::from_rgb(0x16, 0xA3, 0x4A)),
            Some(Color32::from_rgb(0xEA, 0x58, 0x0C)),
            Some(Color32::from_rgb(0xDC, 0x26, 0x26)),
            Some(Color32::from_rgb(0xDB, 0x27, 0x77)),
            Some(Color32::from_rgb(0x7C, 0x3A, 0xED)),
            Some(Color32::from_rgb(0x1E, 0x29, 0x3B)),
        ] {
            let pal = match tint {
                Some(c) => {
                    let [r, g, b, _] = c.to_srgba_unmultiplied();
                    super::FolderCardPalette::from_rgb([r, g, b])
                }
                None => super::FolderCardPalette::default_svg(),
            };
            let bg = pal.center_composite();
            let fg = super::folder_card_icon_fg(tint);
            let cr = crate::theme::wcag_contrast(fg, bg);
            assert!(
                cr >= 3.5,
                "expected >=3.5 contrast for {tint:?} (bg={bg:?}, fg={fg:?}, cr={cr:.2})"
            );
            assert!(
                hue_diff(fg, bg) < 28.0,
                "expected same-hue fg for {tint:?} (bg={bg:?}, fg={fg:?}, dh={:.1})",
                hue_diff(fg, bg)
            );
        }

        // Neutral white goes darker; neutral black goes lighter.
        let white_fg = super::same_hue_contrast_fg(Color32::WHITE);
        let black_fg = super::same_hue_contrast_fg(Color32::BLACK);
        assert!(crate::theme::wcag_contrast(white_fg, Color32::WHITE) >= 3.5);
        assert!(crate::theme::wcag_contrast(black_fg, Color32::BLACK) >= 3.5);
        assert!(rel_lum(white_fg) < rel_lum(Color32::WHITE));
        assert!(rel_lum(black_fg) > rel_lum(Color32::BLACK));
    }

    #[test]
    fn folder_card_palette_preserves_pastel_hue_and_lightness_without_gray_mud() {
        let to_doc = |c: Color32| papercraft_color::Color::from_rgba8(c.r(), c.g(), c.b(), 255);
        let hue_deg = |c: Color32| -> f32 { to_doc(c).to_hsv()[0] * 360.0 };
        let hue_diff = |a: Color32, b: Color32| -> f32 {
            let d = (hue_deg(a) - hue_deg(b)).abs();
            d.min(360.0 - d)
        };

        for hex in [
            "#FEF08A", "#FBCFE8", "#A7F3D0", "#FCE7F3", "#E0F2FE", "#EDE9FE", "#FFEDD5",
        ] {
            let doc_c = papercraft_color::Color::from_hex(hex).expect("valid pastel hex");
            let [r, g, b, _] = doc_c.to_rgba8();
            let orig_c32 = Color32::from_rgb(r, g, b);
            let orig_sat = doc_c.to_hsv()[1];
            let center = super::FolderCardPalette::from_rgb([r, g, b]).center_composite();
            let center_doc = to_doc(center);
            let center_ok_l = papercraft_color::oklch_lightness(center_doc);
            let center_sat = center_doc.to_hsv()[1];
            let dh = hue_diff(orig_c32, center);
            assert!(
                dh < 15.0,
                "pastel {hex} shifted hue too far: dh={dh:.1} (center={center:?})"
            );
            assert!(
                center_ok_l >= 0.84,
                "pastel {hex} darkened too much: ok_l={center_ok_l:.3} (center={center:?})"
            );
            assert!(
                center_sat >= orig_sat * 0.80,
                "pastel {hex} desaturated into gray mud: sat={center_sat:.3} vs orig={orig_sat:.3}"
            );
        }

        // Rasterize pastel pink and pastel yellow folders and verify bright chromatic interiors.
        let (pink_img, _) = super::rasterize_icon_svg(
            Icon::FolderCard,
            IconAssetVariant::FolderCardDynamic {
                rgb: [0xFB, 0xCF, 0xE8],
            },
            [180, 155],
        )
        .expect("pastel pink folder raster");
        let pink_px = pink_img[(90, 90)];
        let pink_ok_l = papercraft_color::oklch_lightness(to_doc(pink_px));
        assert!(
            pink_px.a() > 160 && pink_ok_l >= 0.82 && pink_px.r() > pink_px.g().saturating_add(15),
            "expected bright pastel pink pixel, got {pink_px:?} (ok_l={pink_ok_l:.3})"
        );

        let (yellow_img, _) = super::rasterize_icon_svg(
            Icon::FolderCard,
            IconAssetVariant::FolderCardDynamic {
                rgb: [0xFE, 0xF0, 0x8A],
            },
            [180, 155],
        )
        .expect("pastel yellow folder raster");
        let yellow_px = yellow_img[(90, 90)];
        let yellow_ok_l = papercraft_color::oklch_lightness(to_doc(yellow_px));
        assert!(
            yellow_px.a() > 160
                && yellow_ok_l >= 0.82
                && yellow_px.r() > yellow_px.b().saturating_add(40)
                && yellow_px.g() > yellow_px.b().saturating_add(30),
            "expected bright pastel yellow pixel, got {yellow_px:?} (ok_l={yellow_ok_l:.3})"
        );

        // Pure white still gets subtle cool-silver shading for definition on white surfaces.
        let white_center = super::FolderCardPalette::from_rgb([255, 255, 255]).center_composite();
        let white_lum = papercraft_color::relative_luminance(to_doc(white_center));
        assert!(
            white_lum < 0.96,
            "pure white folder needs subtle silver depth, got lum={white_lum:.3} ({white_center:?})"
        );
    }

    #[test]
    fn toggle_switch_uses_primary_button_colors_when_on() {
        let mut t = crate::theme::Tokens::light();
        t.accent = Color32::from_rgb(0x0D, 0x94, 0x88);
        t.on_accent = Color32::WHITE;
        t.primary_btn_bg = Color32::from_rgb(0xFA, 0xCC, 0x15);
        t.primary_btn_hover = Color32::from_rgb(0xEA, 0xB3, 0x08);
        t.primary_btn_fg = Color32::from_rgb(0x18, 0x1A, 0x1F);

        let ctx = egui::Context::default();
        let mut on = true;
        let mut shapes = Vec::new();
        for step in 0..4 {
            let out = ctx.run_ui(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(200.0, 80.0))),
                    time: Some(0.05 + f64::from(step) * 0.1),
                    ..Default::default()
                },
                |ui| {
                    let _ = toggle_switch(ui, "custom_btn_switch", &mut on, true, &t);
                },
            );
            shapes = out.shapes.clone();
            out.drop_without_applying_deltas();
        }

        fn find_fills(shape: &egui::Shape, out: &mut Vec<(Color32, Color32, u8, f32)>) {
            match shape {
                egui::Shape::Rect(rect) => {
                    out.push((
                        rect.fill,
                        rect.stroke.color,
                        rect.corner_radius.nw,
                        rect.blur_width,
                    ));
                }
                egui::Shape::Vec(items) => {
                    for item in items {
                        find_fills(item, out);
                    }
                }
                _ => {}
            }
        }
        let mut rects = Vec::new();
        for clipped in &shapes {
            find_fills(&clipped.shape, &mut rects);
        }

        let thumb_r = (super::TOGGLE_THUMB_HEIGHT * 0.5).round() as u8;
        let track_r = (super::TOGGLE_SWITCH_HEIGHT * 0.5).round() as u8;
        assert!(
            rects
                .iter()
                .any(|&(fill, _, r, blur)| blur == 0.0 && r == thumb_r && fill == t.primary_btn_bg),
            "expected ON switch capsule knob to use primary_btn_bg {:?}, got {rects:?}",
            t.primary_btn_bg
        );
        assert!(
            rects.iter().any(|&(fill, stroke, r, blur)| blur == 0.0
                && r == track_r
                && stroke == Color32::TRANSPARENT
                && fill != t.primary_btn_bg
                && fill != t.accent
                && crate::theme::wcag_contrast(t.primary_btn_bg, fill) >= 3.0),
            "expected ON switch borderless track to use a neutral contrasting fill against {:?}, got {rects:?}",
            t.primary_btn_bg
        );
        assert!(
            !rects.iter().any(|&(fill, _, _, _)| fill == t.accent),
            "ON switch must not fall back to accent {:?} when primary_btn_bg is customized",
            t.accent
        );
    }

    #[test]
    fn capsule_switch_and_slider_geometry_across_themes_and_hostile_inputs() {
        for theme in [
            papercraft_doc::UiTheme::Light,
            papercraft_doc::UiTheme::Dark,
        ] {
            let t = crate::theme::Tokens::for_theme(theme);
            let ctx = egui::Context::default();
            let mut on = false;
            let mut switch_rect = Rect::NOTHING;
            let out = ctx.run_ui(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(240.0, 120.0))),
                    time: Some(0.05),
                    ..Default::default()
                },
                |ui| {
                    switch_rect = toggle_switch(ui, ("cap_sw", theme), &mut on, true, &t).rect;
                    let thumb = super::paint_capsule_slider(
                        ui.painter(),
                        &super::CapsuleSliderVisuals {
                            track_rect: Rect::from_min_size(
                                pos2(12.0, 60.0),
                                Vec2::new(140.0, 8.0),
                            ),
                            thumb_cx: 82.0,
                            thumb_size: Vec2::new(
                                super::TOGGLE_THUMB_WIDTH,
                                super::TOGGLE_THUMB_HEIGHT,
                            ),
                            thumb_color: None,
                            show_fill: true,
                            interactive: true,
                            active_t: 0.4,
                            drag_t: 0.8,
                        },
                        &t,
                    );
                    assert!(thumb.width() > thumb.height());
                    assert!(thumb.height() > super::TOGGLE_THUMB_HEIGHT);

                    let hostile = super::paint_capsule_slider(
                        ui.painter(),
                        &super::CapsuleSliderVisuals {
                            track_rect: Rect::from_min_size(
                                pos2(12.0, 90.0),
                                Vec2::new(120.0, 8.0),
                            ),
                            thumb_cx: f32::NAN,
                            thumb_size: Vec2::new(f32::INFINITY, f32::NAN),
                            thumb_color: None,
                            show_fill: true,
                            interactive: false,
                            active_t: f32::NAN,
                            drag_t: f32::INFINITY,
                        },
                        &t,
                    );
                    assert!(hostile.is_finite());
                },
            );
            assert!(!out.shapes.is_empty());
            fn collect_slider_thumbs(shape: &egui::Shape, out: &mut Vec<(Color32, Color32, u8)>) {
                match shape {
                    egui::Shape::Rect(rs)
                        if rs.blur_width == 0.0
                            && rs.corner_radius.nw >= 8
                            && rs.rect.top() >= 45.0
                            && rs.rect.bottom() <= 80.0 =>
                    {
                        out.push((rs.fill, rs.stroke.color, rs.corner_radius.nw));
                    }
                    egui::Shape::Vec(items) => {
                        for item in items {
                            collect_slider_thumbs(item, out);
                        }
                    }
                    _ => {}
                }
            }
            let mut slider_thumbs = Vec::new();
            for clipped in &out.shapes {
                collect_slider_thumbs(&clipped.shape, &mut slider_thumbs);
            }
            assert!(
                slider_thumbs
                    .iter()
                    .any(|&(_, stroke, r)| r >= 8 && stroke == Color32::TRANSPARENT),
                "expected crisp borderless pill slider thumb matching toggle_switch, got {slider_thumbs:?}"
            );
            assert!(
                !out.shapes
                    .iter()
                    .any(|c| matches!(c.shape, egui::Shape::Circle(_))),
                "capsule slider thumb must not render a center dot"
            );
            out.drop_without_applying_deltas();
            assert!((switch_rect.width() - super::TOGGLE_SWITCH_WIDTH).abs() < 0.01);
            assert!((switch_rect.height() - super::TOGGLE_SWITCH_HEIGHT).abs() < 0.01);

            let inf = crate::theme::Tokens::for_theme_with_infinite(
                theme,
                papercraft_doc::InfiniteThemeConfig {
                    enabled: true,
                    custom_color: Some(papercraft_color::Color::from_rgba8(0xB4, 0x3C, 0x78, 0xFF)),
                    tint_intensity: 85.0,
                    ..papercraft_doc::InfiniteThemeConfig::default()
                },
            );
            let inf_out = ctx.run_ui(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(240.0, 120.0))),
                    time: Some(0.10),
                    ..Default::default()
                },
                |ui| {
                    let _ = super::paint_capsule_slider(
                        ui.painter(),
                        &super::CapsuleSliderVisuals {
                            track_rect: Rect::from_min_size(
                                pos2(12.0, 60.0),
                                Vec2::new(140.0, 8.0),
                            ),
                            thumb_cx: 82.0,
                            thumb_size: Vec2::new(
                                super::TOGGLE_THUMB_WIDTH,
                                super::TOGGLE_THUMB_HEIGHT,
                            ),
                            thumb_color: None,
                            show_fill: true,
                            interactive: true,
                            active_t: 0.0,
                            drag_t: 0.0,
                        },
                        &inf,
                    );
                },
            );
            let mut inf_thumbs = Vec::new();
            let mut inf_progress = Vec::new();
            fn collect_progress_fills(shape: &egui::Shape, out: &mut Vec<Color32>) {
                match shape {
                    egui::Shape::Rect(rs)
                        if rs.blur_width == 0.0
                            && (rs.rect.height() - 8.0).abs() <= 0.5
                            && rs.rect.width() < 120.0
                            && rs.rect.top() >= 55.0
                            && rs.rect.bottom() <= 72.0 =>
                    {
                        out.push(rs.fill);
                    }
                    egui::Shape::Vec(items) => {
                        for item in items {
                            collect_progress_fills(item, out);
                        }
                    }
                    _ => {}
                }
            }
            for clipped in &inf_out.shapes {
                collect_slider_thumbs(&clipped.shape, &mut inf_thumbs);
                collect_progress_fills(&clipped.shape, &mut inf_progress);
            }
            inf_out.drop_without_applying_deltas();
            assert!(
                inf_thumbs
                    .iter()
                    .any(|&(fill, _, _)| fill == inf.primary_btn_bg && fill != t.primary_btn_bg),
                "expected Infinite theme slider thumb to use {:?}, got {inf_thumbs:?}",
                inf.primary_btn_bg
            );
            let expected_progress = if inf.is_dark {
                crate::motion::lerp_color(inf.primary_btn_bg, inf.panel_bg, 0.45)
            } else {
                crate::motion::lerp_color(inf.primary_btn_bg, inf.field_bg, 0.42)
            };
            assert!(
                inf_progress.contains(&expected_progress),
                "expected filled slider track to match tinted thumb {:?}, got {inf_progress:?}",
                expected_progress
            );
            let thumb_lum = papercraft_color::relative_luminance(crate::theme::to_doc_color(
                inf.primary_btn_bg,
            ));
            let prog_lum =
                papercraft_color::relative_luminance(crate::theme::to_doc_color(expected_progress));
            if inf.is_dark {
                assert!(
                    prog_lum < thumb_lum,
                    "dark theme filled track ({prog_lum}) must be darker than thumb ({thumb_lum})"
                );
            } else {
                assert!(
                    prog_lum > thumb_lum,
                    "light theme filled track ({prog_lum}) must be lighter than thumb ({thumb_lum})"
                );
            }
        }
    }

    #[test]
    fn toggle_switch_rows_align_flush_right_without_zigzag_across_labels() {
        let ctx = egui::Context::default();
        let t = Tokens::light();
        let mut a = false;
        let mut b = true;
        let mut c = false;
        let mut d = true;
        let mut container_right = 0.0_f32;

        let out = ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(300.0, 260.0))),
                time: Some(0.05),
                ..Default::default()
            },
            |ui| {
                ui.set_width(260.0);
                container_right = ui.available_rect_before_wrap().right();
                let _ = toggle_switch_row(ui, "align_short", "Auto", "tip", &mut a, &t);
                let _ = toggle_switch_row(
                    ui,
                    "align_medium",
                    "Draw with stylus only",
                    "tip",
                    &mut b,
                    &t,
                );
                let _ = toggle_switch_row(
                    ui,
                    "align_wrap",
                    "A very long toggle label that wraps across multiple lines inside the settings card",
                    "tip",
                    &mut c,
                    &t,
                );
                let _ = super::toggle_switch_row_detailed(
                    ui,
                    "align_sub",
                    super::ToggleSwitchRowSpec {
                        label: "Export pages as separate files",
                        subtitle: Some("Saves each selected page as its own numbered file."),
                        tooltip: "tip",
                        enabled: true,
                        min_height: 0.0,
                    },
                    &mut d,
                    &t,
                );
            },
        );

        let mut tracks = Vec::new();
        fn collect_tracks(shape: &egui::Shape, out: &mut Vec<Rect>) {
            match shape {
                egui::Shape::Rect(rs)
                    if rs.blur_width == 0.0
                        && (rs.rect.width() - super::TOGGLE_SWITCH_WIDTH).abs() < 0.5
                        && (rs.rect.height() - super::TOGGLE_SWITCH_HEIGHT).abs() < 0.5 =>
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

        assert_eq!(
            tracks.len(),
            4,
            "expected 4 toggle switch tracks, got {tracks:?}"
        );
        let expected_right = tracks[0].right();
        for rect in &tracks {
            assert!(
                (rect.right() - expected_right).abs() < 0.05,
                "switches must align flush right without zigzag: expected {expected_right}, got {rect:?}"
            );
            assert!(
                (rect.right() - container_right).abs() < 0.5,
                "switch right edge ({}) should match container right ({container_right})",
                rect.right()
            );
        }
        assert!(
            tracks[2].top() > tracks[1].bottom() + 2.0,
            "multi-line wrapping row must expand vertically without overlapping adjacent switch"
        );
        assert!(
            tracks[3].top() > tracks[2].bottom() + 2.0,
            "subtitle row must clear preceding wrapping switch row"
        );
    }
}

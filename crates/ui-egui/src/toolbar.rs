//! Compact 3-zone header with a floating context tray for tool and selection settings.

use std::cell::Cell;
use std::rc::Rc;

use egui::epaint::{Vertex, WHITE_UV};
use egui::{Color32, CornerRadius, FontId, Mesh, Pos2, Sense, Stroke, StrokeKind, Vec2};
use papercraft_color::Color;
use papercraft_doc::{
    CustomPenPreset, EraserMode, HighlighterMode, ListItemKind, MAX_CUSTOM_PRESETS,
    MAX_ELEMENT_NAME_LEN, MAX_SAVED_ELEMENTS, MAX_TEXT_SIZE, MIN_TEXT_SIZE, PaletteTarget, PenKind,
    SavedElement, ShapeKind, ShapeLineStyle, SmoothingConfig, StabilizationPreset, TextAlignment,
    TextFont, TextItem, TextStyleAttr, ToolbarPosition, ToolbarTool, UserStudioConfig,
    find_text_url_spans, folder_path_suffix, parse_list_line_prefix, sanitize_folder_path,
    sanitize_link_url,
};
use papercraft_engine::ToolKind;
use papercraft_geom::Point;
use serde_json::json;

use crate::PaperCraftApp;
use crate::color_picker::{
    ColorPopoverMode, format_color_label, paint_checkerboard_circle, same_rgb, same_rgba,
};
use crate::icons::{
    BorderlessButtonState, Icon, SidebarEdge, SidebarEdgeButtonSpec, SidebarEdgeSize,
    SquareButtonSpec, SwitchLayout, SwitchOption, TOOLBAR_CONTROL_HEIGHT, TOOLBAR_ICON_DIM,
    compact_icon_button, compact_pill_icon_button, paint_icon, paint_icon_styled,
    paint_icon_with_active, paint_thin_icon, segmented_switch, segmented_switch_grid,
    segmented_switch_grid_size, segmented_switch_width, segmented_switch_width_with_dividers,
    segmented_switch_with_dividers, sidebar_edge_button_sized, sidebar_edge_button_sized_width,
    sized_borderless_icon_button, sized_borderless_icon_button_with_state, toggle_switch_row,
    toolbar_icon_button, toolbar_thin_icon_button, tray_icon_button, tray_icon_button_width,
};
use crate::squircle::{SquircleFrame, paint_squircle, paint_squircle_filled};
use crate::theme::{Tokens, to_color32};

const TOOLBAR_ROW_HEIGHT: f32 = TOOLBAR_CONTROL_HEIGHT;
pub(crate) const CONTEXT_TRAY_ROW_HEIGHT: f32 = 32.0;
const CONTEXT_TRAY_TILE_SIZE: f32 = 26.0;
const CONTEXT_TRAY_CORNER_RADIUS: u8 = 16;
const ZONE_ITEM_SPACING: f32 = 3.0;
const EDGE_TAB_NEIGHBOR_GAP: f32 = 6.0;
const DIVIDER_WIDTH: f32 = 8.0;
const OVERFLOW_BUTTON_WIDTH: f32 = 22.0;
const OVERFLOW_BUTTON_VERT_HEIGHT: f32 = 24.0;
const PRIMARY_TOOL_DIVIDERS: &[usize] = &[0, 7];
const VERTICAL_TOOLBAR_SINGLE_WIDTH: f32 = 52.0;
const VERTICAL_TOOLBAR_DUAL_WIDTH: f32 = 88.0;
const VERTICAL_SINGLE_CONTENT_WIDTH: f32 = VERTICAL_TOOLBAR_SINGLE_WIDTH - 2.0;
const VERTICAL_DUAL_CONTENT_WIDTH: f32 = VERTICAL_TOOLBAR_DUAL_WIDTH - 2.0;
const VERTICAL_SINGLE_COL_MIN_H: f32 = 920.0;
const RIGHT_UTILITIES_WIDTH: f32 =
    TOOLBAR_ROW_HEIGHT * 2.0 + DIVIDER_WIDTH + ZONE_ITEM_SPACING * 2.0;
const MOBILE_TOOL_DOCK_MARGIN_Y: i8 = 5;
const MOBILE_TOOL_DOCK_HEIGHT: f32 = TOOLBAR_ROW_HEIGHT + (MOBILE_TOOL_DOCK_MARGIN_Y as f32) * 2.0;
const MOBILE_TOOL_DOCK_OUTER_PAD_X: f32 = 8.0;
const RULER_ANGLE_CONTROL_WIDTH: f32 = 62.0;
const SHAPE_CURVE_CONTROL_WIDTH: f32 = 84.0;
const PATH_SIZE_SLIDER_WIDTH: f32 = 126.0;
const PATH_SIZE_TRACK_HEIGHT: f32 = 14.0;
const PATH_SIZE_THUMB_RADIUS: f32 = 8.8;
const PATH_SIZE_THUMB_HOVER_RADIUS: f32 = 9.8;
const CONTEXT_TRAY_SETTLE_OFFSET_Y: f32 = 8.0;
const COLOR_DOCK_OUTER_MARGIN: f32 = 12.0;
const COLOR_DOCK_TRAY_GAP: f32 = 8.0;
const COLOR_DOCK_INNER_MARGIN_X: f32 = 8.0;
const COLOR_DOCK_INNER_MARGIN_Y: f32 = 8.0;
const COLOR_DOCK_BORDER_WIDTH: f32 = 1.0;
const COLOR_DOCK_CORNER_RADIUS: u8 = 18;
const COLOR_DOCK_INNER_CORNER_RADIUS: u8 = 10;
const COLOR_DOCK_GRIP_SIZE: Vec2 = Vec2::new(32.0, 20.0);
const COLOR_DOCK_GRIP_ICON_SIZE: f32 = 18.0;
const COLOR_DOCK_DIVIDER_H: f32 = 6.0;
const COLOR_DOCK_ITEM_GAP: f32 = 2.0;
const COLOR_DOCK_WILDCARD_SIZE: Vec2 = Vec2::new(32.0, 26.0);
const COLOR_DOCK_SWATCH_SIZE: Vec2 = Vec2::new(32.0, 24.0);
const COLOR_DOCK_GRID_CELL_SIZE: Vec2 = Vec2::new(22.0, 22.0);
const COLOR_DOCK_PALETTE_BTN_SIZE: f32 = 32.0;
const COLOR_DOCK_PALETTE_ICON_SIZE: f32 = 22.0;
const COLOR_DOCK_SHAPE_SWITCH_W: f32 = 54.0;
const COLOR_DOCK_SHAPE_SWITCH_H: f32 = 64.0;
const COLOR_DOCK_SHAPE_SPECIAL_SIZE: Vec2 = Vec2::new(26.0, 26.0);
const COLOR_DOCK_SHAPE_SWATCH_SIZE: Vec2 = Vec2::new(26.0, 24.0);
const COLOR_DOCK_SETTLE_OFFSET_X: f32 = 8.0;
const COLOR_DOCK_DRAG_SMOOTH_RATE: f32 = 34.0;
const COLOR_DOCK_GLIDE_SMOOTH_RATE: f32 = 18.0;
const COLOR_DOCK_SIDE_HYSTERESIS_PX: f32 = 24.0;
const COLOR_DOCK_COL_DIVIDER_W: f32 = 9.0;
const PRESET_DOCK_COL_W: f32 = 54.0;
const PRESET_DOCK_TILE_SIZE: Vec2 = Vec2::new(52.0, 38.0);
const PRESET_DOCK_ITEM_GAP: f32 = 4.0;
const PRESET_DOCK_DIVIDER_H: f32 = 1.0;
const PRESET_DOCK_ADD_BTN_SIZE: f32 = 26.0;
const AUTO_HIDE_REVEAL_DURATION_S: f32 = crate::motion::STANDARD_DURATION_S;
const AUTO_HIDE_HIDE_DURATION_S: f32 = 0.24;
const AUTO_HIDE_LINGER_S: f32 = 0.35;
const AUTO_HIDE_PEEK_LINGER_S: f32 = 0.85;
const AUTO_HIDE_EDGE_STRIP_PX: f32 = 16.0;
const AUTO_HIDE_CORNER_POCKET_LEN: f32 = 52.0;
const AUTO_HIDE_CORNER_POCKET_DEPTH: f32 = 30.0;
const AUTO_HIDE_HANDLE_THICKNESS: f32 = 14.0;
const AUTO_HIDE_HANDLE_LENGTH: f32 = 56.0;
const AUTO_HIDE_HANDLE_HIT_PAD: f32 = 10.0;
const PRESET_DOCK_DELETE_ICON_SIZE: f32 = 18.0;

#[derive(Clone, Debug)]
pub(crate) enum ContextTrayMode {
    Selection(Vec<crate::SelectedObject>),
    SelectEmpty,
    ShapeInsert(PenKind),
    TextInsert,
    StickyNoteInsert,
    InsertSpace,
    SpaceSelection,
    Ruler { tool: ToolKind },
    Pen(PenKind),
    Eraser,
    LaserPointer,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum ChannelPreview {
    Color(Color),
    None,
    Mixed,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct ShapeChannelInfo {
    active_target: crate::ShapeColorTarget,
    border: ChannelPreview,
    fill: ChannelPreview,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct StickyNoteChannelInfo {
    active_target: crate::StickyNoteColorTarget,
    note: ChannelPreview,
    text: ChannelPreview,
}

#[derive(Clone, Debug)]
enum ColorDockMode {
    Pen(PenKind),
    ShapeInsert {
        border: ChannelPreview,
        fill: ChannelPreview,
    },
    StickyNote {
        note: ChannelPreview,
        text: ChannelPreview,
    },
    PageSpace {
        color: ChannelPreview,
    },
    Selection {
        color: Option<Color>,
        color_is_common: bool,
        target: PaletteTarget,
        picker_kind: PenKind,
        shape_channels: Option<ShapeChannelInfo>,
    },
    TextInsert,
    LaserPointer,
}

impl ColorDockMode {
    fn preset_pen_kind(&self) -> Option<PenKind> {
        match self {
            Self::Pen(kind) => Some(*kind),
            _ => None,
        }
    }
}

/// Smooth reveal transition state shared by floating tool trays.
#[derive(Clone, Debug)]
pub(crate) struct TrayTransition<M> {
    progress: f32,
    last_mode: Option<M>,
}

impl<M> Default for TrayTransition<M> {
    fn default() -> Self {
        Self {
            progress: 0.0,
            last_mode: None,
        }
    }
}

impl<M: Clone> TrayTransition<M> {
    fn advance(&mut self, mode: Option<M>, dt: f32) -> (f32, Option<M>, bool) {
        if let Some(mode) = mode.as_ref() {
            self.last_mode = Some(mode.clone());
        }
        let target = if mode.is_some() { 1.0 } else { 0.0 };
        self.progress = crate::motion::step_towards(
            self.progress,
            target,
            dt,
            crate::motion::STANDARD_DURATION_S,
        );
        let animating = (self.progress - target).abs() > 0.001;
        let display_mode = self.last_mode.clone();
        if !animating && target == 0.0 {
            self.last_mode = None;
        }
        (
            crate::motion::smoothstep(self.progress),
            display_mode,
            animating,
        )
    }
}

pub(crate) type ContextTrayTransition = TrayTransition<ContextTrayMode>;

/// Session state for the floating, draggable color dock.
///
/// Opens vertically docked to the left edge of the canvas until dragged by the user,
/// glides smoothly during drags and resets, and stays within the visible workspace.
#[derive(Clone, Debug)]
pub(crate) struct ColorDockState {
    transition: TrayTransition<ColorDockMode>,
    custom_pos: Option<egui::Pos2>,
    visual_pos: Option<egui::Pos2>,
    drag_grab_offset: Option<egui::Vec2>,
    is_dragging: bool,
    pub(crate) last_rect: egui::Rect,
    pub(crate) selected_wildcard: Option<PaletteTarget>,
    scroll_presets_to_bottom: Option<PenKind>,
    presets_hover_open: bool,
    presets_hover_suppressed: bool,
    presets_on_left: bool,
    presets_side_progress: f32,
    presets_side_initialized: bool,
    presets_expand_progress: f32,
    presets_expand_initialized: bool,
    presets_hover_anchor: Option<egui::Pos2>,
    presets_hover_last_direct_s: f64,
    preset_add_shake: Option<(PenKind, f32)>,
}

impl Default for ColorDockState {
    fn default() -> Self {
        Self {
            transition: TrayTransition::default(),
            custom_pos: None,
            visual_pos: None,
            drag_grab_offset: None,
            is_dragging: false,
            last_rect: egui::Rect::NOTHING,
            selected_wildcard: None,
            scroll_presets_to_bottom: None,
            presets_hover_open: false,
            presets_hover_suppressed: false,
            presets_on_left: false,
            presets_side_progress: 0.0,
            presets_side_initialized: false,
            presets_expand_progress: 0.0,
            presets_expand_initialized: false,
            presets_hover_anchor: None,
            presets_hover_last_direct_s: 0.0,
            preset_add_shake: None,
        }
    }
}

impl ColorDockState {
    fn clear_ephemeral(&mut self) {
        self.visual_pos = None;
        self.drag_grab_offset = None;
        self.is_dragging = false;
        self.last_rect = egui::Rect::NOTHING;
        self.scroll_presets_to_bottom = None;
        self.presets_hover_open = false;
        self.presets_hover_suppressed = false;
        self.presets_on_left = false;
        self.presets_side_progress = 0.0;
        self.presets_side_initialized = false;
        self.presets_expand_progress = 0.0;
        self.presets_expand_initialized = false;
        self.presets_hover_anchor = None;
        self.presets_hover_last_direct_s = 0.0;
        self.preset_add_shake = None;
    }

    fn clamp_pos(pos: egui::Pos2, min_pos: egui::Pos2, max_pos: egui::Pos2) -> egui::Pos2 {
        let x = if pos.x.is_finite() {
            pos.x.clamp(min_pos.x, max_pos.x)
        } else {
            min_pos.x
        };
        let y = if pos.y.is_finite() {
            pos.y.clamp(min_pos.y, max_pos.y)
        } else {
            min_pos.y
        };
        egui::pos2(x, y)
    }
}

fn normalized_degrees(degrees: f64) -> f64 {
    if degrees.is_finite() {
        (degrees + 180.0).rem_euclid(360.0) - 180.0
    } else {
        0.0
    }
}

fn pen_icon(kind: PenKind) -> Icon {
    match kind {
        PenKind::FountainPen => Icon::FountainPen,
        PenKind::BallPen => Icon::BallPen,
        PenKind::BrushPen => Icon::BrushPen,
        PenKind::Highlighter => Icon::Highlighter,
        PenKind::Pencil => Icon::Pencil,
    }
}

fn measure_left_zone(ui: &egui::Ui) -> f32 {
    let notebook_w = sidebar_edge_button_sized_width(ui, "", None, SidebarEdgeSize::Toolbar);
    notebook_w + EDGE_TAB_NEIGHBOR_GAP + TOOLBAR_ROW_HEIGHT * 2.0 + ZONE_ITEM_SPACING
}

fn primary_tool_idx(tool: ToolbarTool) -> Option<usize> {
    match tool {
        ToolbarTool::Select => Some(0),
        ToolbarTool::FountainPen => Some(1),
        ToolbarTool::BallPen => Some(2),
        ToolbarTool::BrushPen => Some(3),
        ToolbarTool::Pencil => Some(4),
        ToolbarTool::Highlighter => Some(5),
        ToolbarTool::Eraser => Some(6),
        ToolbarTool::LaserPointer => Some(7),
        ToolbarTool::Text => Some(8),
        ToolbarTool::Shapes => Some(9),
        ToolbarTool::StickyNote
        | ToolbarTool::InsertSpace
        | ToolbarTool::Ruler
        | ToolbarTool::Image
        | ToolbarTool::Stickers => None,
    }
}

fn visible_primary_tools(prefs: &UserStudioConfig) -> Vec<ToolbarTool> {
    let hidden = prefs.hidden_toolbar_tools_clean();
    prefs
        .ordered_primary_tools()
        .into_iter()
        .filter(|tool| tool.is_locked() || !hidden.contains(tool))
        .collect()
}

fn visible_accessories(prefs: &UserStudioConfig) -> Vec<ToolbarTool> {
    let hidden = prefs.hidden_toolbar_tools_clean();
    prefs
        .ordered_accessories()
        .into_iter()
        .filter(|tool| !hidden.contains(tool))
        .collect()
}

fn primary_dividers_for(visible_primary: &[ToolbarTool]) -> Vec<usize> {
    let mut dividers = Vec::with_capacity(PRIMARY_TOOL_DIVIDERS.len());
    if visible_primary.len() <= 1 {
        return dividers;
    }
    // Group 0 is always Select (locked at index 0).
    dividers.push(0);
    // Insert a divider before Text/Shapes only when they form a contiguous trailing group
    // after at least one other primary tool (avoiding stray dividers in custom tool orders).
    let group2_start = visible_primary
        .iter()
        .position(|t| matches!(t, ToolbarTool::Text | ToolbarTool::Shapes));
    if let Some(start) = group2_start
        && start > 1
        && visible_primary[start..]
            .iter()
            .all(|t| matches!(t, ToolbarTool::Text | ToolbarTool::Shapes))
    {
        dividers.push(start - 1);
    }
    dividers
}

fn measure_primary_tool_switch_width(ui: &egui::Ui, prefs: &UserStudioConfig) -> f32 {
    let visible = visible_primary_tools(prefs);
    let dividers = primary_dividers_for(&visible);
    let dummy_options: Vec<SwitchOption<'_>> = visible
        .iter()
        .map(|_| SwitchOption::new(Some(Icon::Select), None, "", true))
        .collect();
    segmented_switch_width_with_dividers(ui, &dummy_options, SwitchLayout::Toolbar, &dividers)
}

fn measure_center_zone(ui: &egui::Ui, prefs: &UserStudioConfig) -> f32 {
    let tools_w = measure_primary_tool_switch_width(ui, prefs);
    let acc_count = visible_accessories(prefs).len();
    let addons_w = if acc_count > 0 {
        DIVIDER_WIDTH
            + acc_count as f32 * TOOLBAR_ROW_HEIGHT
            + (acc_count as f32 + 1.0) * ZONE_ITEM_SPACING
    } else {
        0.0
    };
    tools_w + addons_w + ZONE_ITEM_SPACING + OVERFLOW_BUTTON_WIDTH
}

fn measure_right_edge_zone(ui: &egui::Ui) -> f32 {
    sidebar_edge_button_sized_width(ui, "", None, SidebarEdgeSize::Toolbar)
}

fn measure_right_zone(ui: &egui::Ui) -> f32 {
    RIGHT_UTILITIES_WIDTH + EDGE_TAB_NEIGHBOR_GAP + measure_right_edge_zone(ui)
}

fn hairline_divider_with_color(ui: &mut egui::Ui, row_height: f32, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(DIVIDER_WIDTH, row_height), Sense::hover());
    if ui.is_rect_visible(rect) {
        let x = rect.center().x;
        let pad_y = if row_height > 30.0 { 8.0 } else { 5.0 };
        ui.painter().line_segment(
            [
                egui::pos2(x, rect.top() + pad_y),
                egui::pos2(x, rect.bottom() - pad_y),
            ],
            Stroke::new(1.0, color),
        );
    }
}

fn hairline_divider(ui: &mut egui::Ui, t: &Tokens) {
    hairline_divider_with_color(ui, TOOLBAR_ROW_HEIGHT, crate::theme::header_hairline(t));
}

fn allocate_size_tile(ui: &mut egui::Ui) -> (egui::Rect, egui::Response) {
    let (rect, resp) = ui.allocate_exact_size(
        Vec2::new(CONTEXT_TRAY_TILE_SIZE, CONTEXT_TRAY_ROW_HEIGHT),
        Sense::click(),
    );
    let tile_rect =
        egui::Rect::from_center_size(rect.center(), Vec2::splat(CONTEXT_TRAY_TILE_SIZE));
    (tile_rect, resp)
}

fn paint_size_tile_bg(
    ui: &egui::Ui,
    tile_rect: egui::Rect,
    resp: &egui::Response,
    t: &Tokens,
    selected: bool,
) -> f32 {
    let hover_t = crate::motion::hover_factor(ui.ctx(), resp.id.with("hov"), resp.hovered());
    let press_t = crate::motion::press_factor(
        ui.ctx(),
        resp.id.with("prs"),
        resp.is_pointer_button_down_on(),
    );
    let select_t = crate::motion::hover_factor(ui.ctx(), resp.id.with("sel"), selected);
    let rest_fill =
        crate::motion::lerp_color(Color32::TRANSPARENT, t.border.gamma_multiply(0.4), hover_t);
    let mut fill = crate::motion::lerp_color(rest_fill, t.accent_soft, select_t);
    if press_t > 0.001 {
        fill = crate::motion::lerp_color(fill, t.text.gamma_multiply(0.10), press_t * 0.45);
    }
    let p = ui.painter();
    if fill != Color32::TRANSPARENT || select_t > 0.01 {
        let stroke = if select_t > 0.01 {
            Stroke::new(1.2, t.accent.gamma_multiply(select_t))
        } else {
            Stroke::NONE
        };
        crate::squircle::paint_squircle(p, tile_rect, 8.5, fill, stroke);
    } else {
        p.rect_filled(tile_rect, CornerRadius::same(9), fill);
    }
    select_t
}

fn pen_path_size_range(kind: PenKind) -> ([(&'static str, f32); 3], f32, f32) {
    match kind {
        PenKind::Highlighter => (
            [
                ("Narrow (14 pt)", 14.0),
                ("Standard (24 pt)", 24.0),
                ("Wide (38 pt)", 38.0),
            ],
            4.0,
            64.0,
        ),
        PenKind::Pencil => (
            [
                ("Fine (1.6 pt)", 1.6),
                ("Medium (2.8 pt)", 2.8),
                ("Bold (5.5 pt)", 5.5),
            ],
            0.5,
            16.0,
        ),
        PenKind::FountainPen | PenKind::BallPen | PenKind::BrushPen => (
            [
                ("Fine (2.2 pt)", 2.2),
                ("Medium (4.5 pt)", 4.5),
                ("Bold (8.0 pt)", 8.0),
            ],
            0.5,
            24.0,
        ),
    }
}

#[derive(Clone, Copy)]
struct PathSizeSpec {
    presets: [(&'static str, f32); 3],
    min: f32,
    max: f32,
    current: f32,
    display_color: Color,
    preset_tooltip_prefix: &'static str,
    slider_tooltip_prefix: &'static str,
}

#[derive(Clone, Copy, Default)]
struct PathSliderDragState {
    active: bool,
    history_recorded: bool,
    needs_persist: bool,
    last_val: Option<f32>,
}

fn color_contrast_dist(a: Color32, b: Color32) -> f32 {
    let dr = (f32::from(a.r()) - f32::from(b.r())) / 255.0;
    let dg = (f32::from(a.g()) - f32::from(b.g())) / 255.0;
    let db = (f32::from(a.b()) - f32::from(b.b())) / 255.0;
    ((dr * dr + dg * dg + db * db) / 3.0).sqrt()
}

fn paint_drag_size_readout(
    ctx: &egui::Context,
    id: egui::Id,
    thumb_center: egui::Pos2,
    label: &str,
    t: &Tokens,
) {
    let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, id));
    let galley = painter.layout_no_wrap(label.to_string(), FontId::proportional(11.0), t.text);
    let pill_size = galley.size() + Vec2::new(12.0, 6.0);
    let screen = crate::context_safe_viewport(ctx).shrink(4.0);
    let min_x = screen.left();
    let max_x = (screen.right() - pill_size.x).max(min_x);
    let left = (thumb_center.x - pill_size.x * 0.5).clamp(min_x, max_x);
    let max_y = (screen.bottom() - pill_size.y).max(screen.top());
    let below_top = thumb_center.y + 15.0;
    let raw_top = if below_top + pill_size.y <= screen.bottom() {
        below_top
    } else {
        thumb_center.y - 15.0 - pill_size.y
    };
    let top = raw_top.clamp(screen.top(), max_y);
    let pill_rect = egui::Rect::from_min_size(egui::pos2(left, top), pill_size);
    crate::squircle::paint_squircle(
        &painter,
        pill_rect,
        8.0,
        t.field_bg,
        Stroke::new(1.0, t.border),
    );
    let text_pos = egui::pos2(
        pill_rect.center().x - galley.size().x * 0.5,
        pill_rect.center().y - galley.size().y * 0.5,
    );
    painter.galley(text_pos, galley, t.text);
}

fn update_path_slider_drag(
    ui: &egui::Ui,
    resp: &egui::Response,
    drag_id: egui::Id,
    spec: &PathSizeSpec,
    travel_min_x: f32,
    travel_w: f32,
) -> Option<(f32, bool, bool)> {
    let span = (spec.max - spec.min).max(f32::EPSILON);
    let current = if spec.current.is_finite() {
        spec.current
    } else {
        spec.min
    };
    let pos_to_size = |pos: egui::Pos2| -> f32 {
        let frac = ((pos.x - travel_min_x) / travel_w).clamp(0.0, 1.0);
        let raw = spec.min + frac * span;
        ((raw * 10.0).round() / 10.0).clamp(spec.min, spec.max)
    };

    let mut drag_state = ui
        .ctx()
        .data(|d| d.get_temp::<PathSliderDragState>(drag_id))
        .unwrap_or_default();
    let mut emission = None;
    let pointer_pos = resp
        .interact_pointer_pos()
        .or_else(|| ui.input(|i| i.pointer.interact_pos()));

    if resp.dragged_by(egui::PointerButton::Primary) {
        drag_state.active = true;
        if let Some(pos) = pointer_pos {
            let next_val = pos_to_size(pos);
            drag_state.last_val = Some(next_val);
            if (next_val - current).abs() >= 0.05 {
                let rec = !drag_state.history_recorded;
                drag_state.history_recorded = true;
                drag_state.needs_persist = true;
                emission = Some((next_val, rec, false));
            }
        }
    } else if drag_state.active {
        let final_val = pointer_pos
            .map(pos_to_size)
            .or(drag_state.last_val)
            .unwrap_or(current);
        if drag_state.needs_persist || (final_val - current).abs() >= 0.05 {
            let rec = !drag_state.history_recorded;
            emission = Some((final_val, rec, true));
        }
        drag_state = PathSliderDragState::default();
    } else if resp.clicked_by(egui::PointerButton::Primary)
        && let Some(pos) = pointer_pos
    {
        let next_val = pos_to_size(pos);
        if (next_val - current).abs() >= 0.05 {
            emission = Some((next_val, true, true));
        }
    }

    ui.ctx().data_mut(|d| d.insert_temp(drag_id, drag_state));
    emission
}

struct PathSliderRenderArgs<'a> {
    track_rect: egui::Rect,
    travel_min_x: f32,
    travel_w: f32,
    drag_id: egui::Id,
    spec: &'a PathSizeSpec,
    display_val: f32,
    is_dragging: bool,
    hovered: bool,
    immediate_target: bool,
}

fn paint_path_size_slider(
    ui: &mut egui::Ui,
    args: &PathSliderRenderArgs<'_>,
    t: &Tokens,
) -> egui::Pos2 {
    let spec = args.spec;
    let span = (spec.max - spec.min).max(f32::EPSILON);
    let target_frac = ((args.display_val - spec.min) / span).clamp(0.0, 1.0);
    let anim_frac = ui.ctx().animate_value_with_time(
        args.drag_id.with("frac"),
        target_frac,
        if args.is_dragging {
            0.0
        } else {
            crate::motion::MICRO_DURATION_S
        },
    );
    let anim_frac = if args.immediate_target && (anim_frac - target_frac).abs() > f32::EPSILON {
        let predicted_half_frame = ui.ctx().input(|i| i.predicted_dt.max(0.0) * 0.5);
        let advance = (predicted_half_frame / crate::motion::MICRO_DURATION_S).clamp(0.0, 1.0);
        crate::motion::lerp_f32(anim_frac, target_frac, advance)
    } else {
        anim_frac
    }
    .clamp(0.0, 1.0);
    let hover_t = crate::motion::hover_factor(
        ui.ctx(),
        args.drag_id.with("hov"),
        args.hovered && !args.is_dragging,
    );
    let drag_t = crate::motion::hover_factor(ui.ctx(), args.drag_id.with("act"), args.is_dragging);
    let active_t = hover_t.max(drag_t);

    let track_rect = args.track_rect;
    let thumb_cx = args.travel_min_x + anim_frac * args.travel_w;
    let thumb_center = egui::pos2(thumb_cx, track_rect.center().y);
    if !ui.is_rect_visible(track_rect) {
        return thumb_center;
    }

    let cap_pad = PATH_SIZE_TRACK_HEIGHT * 0.5;
    let track_bg = t.slider_track_bg();
    let fill_color = crate::motion::lerp_color(t.accent, t.accent_hover, active_t);
    let track_border = crate::motion::lerp_color(t.border, t.accent.gamma_multiply(0.65), active_t);

    let p = ui.painter();
    let track_cr = CornerRadius::same(7);
    p.rect_filled(track_rect, track_cr, track_bg);
    let fill_right = (thumb_cx + cap_pad).clamp(
        (track_rect.left() + PATH_SIZE_TRACK_HEIGHT).min(track_rect.right()),
        track_rect.right(),
    );
    let fill_rect =
        egui::Rect::from_min_max(track_rect.min, egui::pos2(fill_right, track_rect.max.y));
    p.rect_filled(fill_rect, track_cr, fill_color);
    p.rect_stroke(
        track_rect,
        track_cr,
        Stroke::new(1.0, track_border),
        StrokeKind::Inside,
    );

    let thumb_r = crate::motion::lerp_f32(
        PATH_SIZE_THUMB_RADIUS,
        PATH_SIZE_THUMB_HOVER_RADIUS,
        active_t,
    );
    if active_t > 0.01 {
        p.circle_filled(
            thumb_center,
            thumb_r + 2.5 * active_t,
            t.accent.gamma_multiply(0.18 * active_t),
        );
    }
    p.circle(
        thumb_center,
        thumb_r,
        t.field_bg,
        Stroke::new(2.5, fill_color),
    );
    let clean_c = spec.display_color.sanitized();
    let core_color = if clean_c.a <= 0.01 {
        t.text_muted
    } else if clean_c.a < 0.25 {
        to_color32(clean_c.with_alpha(0.25))
    } else {
        let ink_c32 = to_color32(clean_c);
        if color_contrast_dist(ink_c32, t.field_bg) > 0.16 {
            ink_c32
        } else {
            fill_color
        }
    };
    p.circle_filled(thumb_center, 3.0, core_color);
    thumb_center
}

fn draw_path_size_slider(
    ui: &mut egui::Ui,
    id_salt: impl egui::AsIdSalt,
    spec: &PathSizeSpec,
    immediate_target: bool,
    t: &Tokens,
) -> Option<(f32, bool, bool)> {
    let (rect, resp) = ui.allocate_exact_size(
        Vec2::new(PATH_SIZE_SLIDER_WIDTH, CONTEXT_TRAY_ROW_HEIGHT),
        Sense::click_and_drag(),
    );
    let track_rect = egui::Rect::from_min_max(
        egui::pos2(
            rect.left() + 5.0,
            rect.center().y - PATH_SIZE_TRACK_HEIGHT * 0.5,
        ),
        egui::pos2(
            rect.right() - 3.0,
            rect.center().y + PATH_SIZE_TRACK_HEIGHT * 0.5,
        ),
    );
    let cap_pad = PATH_SIZE_TRACK_HEIGHT * 0.5;
    let travel_min_x = track_rect.left() + cap_pad;
    let travel_max_x = (track_rect.right() - cap_pad).max(travel_min_x + 1.0);
    let travel_w = (travel_max_x - travel_min_x).max(1.0);

    let drag_id = ui.make_persistent_id(id_salt);
    let emission = update_path_slider_drag(ui, &resp, drag_id, spec, travel_min_x, travel_w);
    if emission.is_some() {
        ui.ctx().request_repaint();
    }
    let current = if spec.current.is_finite() {
        spec.current
    } else {
        spec.min
    };
    let display_val = emission.map_or(current, |(v, _, _)| v);
    let is_dragging = resp.dragged_by(egui::PointerButton::Primary);
    let thumb_center = paint_path_size_slider(
        ui,
        &PathSliderRenderArgs {
            track_rect,
            travel_min_x,
            travel_w,
            drag_id,
            spec,
            display_val,
            is_dragging,
            hovered: resp.hovered(),
            immediate_target: immediate_target || emission.is_some(),
        },
        t,
    );

    let cursor = if is_dragging {
        egui::CursorIcon::Grabbing
    } else {
        egui::CursorIcon::PointingHand
    };
    let resp = resp.on_hover_cursor(cursor);
    if is_dragging {
        paint_drag_size_readout(
            ui.ctx(),
            drag_id.with("readout"),
            thumb_center,
            &format!("{display_val:.1} pt"),
            t,
        );
    } else {
        resp.on_hover_text(format!(
            "{} ({display_val:.1} pt) — drag or click to adjust",
            spec.slider_tooltip_prefix
        ));
    }
    emission
}

fn push_path_size_controls<'a>(
    flow: &mut DockFlow<'a>,
    id_salt: impl egui::AsIdSalt + Clone + 'a,
    spec: PathSizeSpec,
    on_apply: impl Fn(&mut PaperCraftApp, f32, bool, bool) + Clone + 'a,
) {
    flow.group();
    let live_current = Rc::new(Cell::new(spec.current));
    let live_changed = Rc::new(Cell::new(false));
    for (idx, (label, preset_size)) in spec.presets.iter().copied().enumerate() {
        let dot_r = [3.1_f32, 5.3, 7.8][idx];
        let disp_color = spec.display_color.sanitized();
        let tip = format!("{}{label}", spec.preset_tooltip_prefix);
        let apply = on_apply.clone();
        let live = Rc::clone(&live_current);
        let changed = Rc::clone(&live_changed);
        let draw_fn = move |app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens| {
            let (rect, resp) = allocate_size_tile(ui);
            if resp.clicked() {
                live.set(preset_size);
                changed.set(true);
                apply(app, preset_size, true, true);
                ui.ctx().request_repaint();
            }
            let selected = (live.get() - preset_size).abs() < 0.3;
            let _ = paint_size_tile_bg(ui, rect, &resp, t, selected);
            let dot_col = if disp_color.a <= 0.01 {
                t.text_muted
            } else if disp_color.a < 0.25 {
                to_color32(disp_color.with_alpha(0.25))
            } else {
                to_color32(disp_color)
            };
            ui.painter().circle_filled(rect.center(), dot_r, dot_col);
            let _ = resp.on_hover_text(tip);
        };
        if idx == 0 {
            flow.push(CONTEXT_TRAY_TILE_SIZE, draw_fn);
        } else {
            flow.push_cohesive(CONTEXT_TRAY_TILE_SIZE, draw_fn);
        }
    }

    let apply = on_apply;
    let live = live_current;
    let changed = live_changed;
    flow.push_cohesive(PATH_SIZE_SLIDER_WIDTH, move |app, ui, t| {
        let mut live_spec = spec;
        live_spec.current = live.get();
        let immediate_target = changed.replace(false);
        if let Some((next_size, record_history, persist_size)) =
            draw_path_size_slider(ui, id_salt, &live_spec, immediate_target, t)
        {
            live.set(next_size);
            apply(app, next_size, record_history, persist_size);
            ui.ctx().request_repaint();
        }
    });
}

#[inline]
fn aa_feather_for_painter(p: &egui::Painter) -> f32 {
    let ppp = p.pixels_per_point();
    let safe_ppp = if ppp.is_finite() && ppp > 0.1 {
        ppp
    } else {
        1.0
    };
    (1.0 / safe_ppp).clamp(0.35, 1.0)
}

/// Paints a smooth 64-segment anti-aliased filled disc with 1px physical feathering.
pub(crate) fn paint_aa_disc(p: &egui::Painter, center: Pos2, radius: f32, fill: Color32) {
    if !center.x.is_finite()
        || !center.y.is_finite()
        || !radius.is_finite()
        || radius <= 0.0
        || fill == Color32::TRANSPARENT
    {
        return;
    }
    const SEGMENTS: usize = 64;
    let aa = aa_feather_for_painter(p);
    let r_in = (radius - 0.5 * aa).max(0.0);
    let r_out = radius + 0.5 * aa;

    let mut mesh = Mesh::default();
    mesh.vertices.reserve(1 + SEGMENTS * 2);
    mesh.indices.reserve(SEGMENTS * 9);
    mesh.vertices.push(Vertex {
        pos: center,
        uv: WHITE_UV,
        color: fill,
    });
    for i in 0..SEGMENTS {
        let angle = (i as f32 / SEGMENTS as f32) * std::f32::consts::TAU;
        let dir = Vec2::new(angle.cos(), angle.sin());
        mesh.vertices.push(Vertex {
            pos: center + dir * r_in,
            uv: WHITE_UV,
            color: fill,
        });
        mesh.vertices.push(Vertex {
            pos: center + dir * r_out,
            uv: WHITE_UV,
            color: Color32::TRANSPARENT,
        });
    }
    for i in 0..SEGMENTS {
        let next = (i + 1) % SEGMENTS;
        let in_a = 1 + (i as u32) * 2;
        let out_a = in_a + 1;
        let in_b = 1 + (next as u32) * 2;
        let out_b = in_b + 1;
        mesh.add_triangle(0, in_a, in_b);
        mesh.add_triangle(in_a, out_a, out_b);
        mesh.add_triangle(in_a, out_b, in_b);
    }
    p.add(egui::Shape::mesh(mesh));
}

fn paint_aa_ring_with(
    p: &egui::Painter,
    center: Pos2,
    radius: f32,
    width: f32,
    segments: usize,
    color_at: impl Fn(f32) -> Color32,
) {
    if !center.x.is_finite()
        || !center.y.is_finite()
        || !radius.is_finite()
        || radius <= 0.0
        || !width.is_finite()
        || width <= 0.0
        || segments < 8
    {
        return;
    }
    let aa = aa_feather_for_painter(p);
    let half = width * 0.5;
    let core_half = (half - 0.35 * aa).max(0.0);
    let mut mesh = Mesh::default();

    if core_half > 0.04 {
        let r0 = (radius - half - 0.5 * aa).max(0.0);
        let r1 = (radius - core_half).max(r0);
        let r2 = radius + core_half;
        let r3 = radius + half + 0.5 * aa;
        mesh.vertices.reserve(segments * 4);
        mesh.indices.reserve(segments * 18);
        for i in 0..segments {
            let frac = i as f32 / segments as f32;
            let angle = frac * std::f32::consts::TAU;
            let dir = Vec2::new(angle.cos(), angle.sin());
            let col = color_at(frac);
            mesh.vertices.push(Vertex {
                pos: center + dir * r0,
                uv: WHITE_UV,
                color: Color32::TRANSPARENT,
            });
            mesh.vertices.push(Vertex {
                pos: center + dir * r1,
                uv: WHITE_UV,
                color: col,
            });
            mesh.vertices.push(Vertex {
                pos: center + dir * r2,
                uv: WHITE_UV,
                color: col,
            });
            mesh.vertices.push(Vertex {
                pos: center + dir * r3,
                uv: WHITE_UV,
                color: Color32::TRANSPARENT,
            });
        }
        for i in 0..segments {
            let next = (i + 1) % segments;
            let a = (i as u32) * 4;
            let b = (next as u32) * 4;
            for band in 0..3 {
                let a0 = a + band;
                let a1 = a0 + 1;
                let b0 = b + band;
                let b1 = b0 + 1;
                mesh.add_triangle(a0, a1, b1);
                mesh.add_triangle(a0, b1, b0);
            }
        }
    } else {
        let alpha_scale = (width / (0.7 * aa)).clamp(0.0, 1.0);
        if alpha_scale <= 0.01 {
            return;
        }
        let r0 = (radius - 0.7 * aa).max(0.0);
        let r1 = radius;
        let r2 = radius + 0.7 * aa;
        mesh.vertices.reserve(segments * 3);
        mesh.indices.reserve(segments * 12);
        for i in 0..segments {
            let frac = i as f32 / segments as f32;
            let angle = frac * std::f32::consts::TAU;
            let dir = Vec2::new(angle.cos(), angle.sin());
            let col = color_at(frac).gamma_multiply(alpha_scale);
            mesh.vertices.push(Vertex {
                pos: center + dir * r0,
                uv: WHITE_UV,
                color: Color32::TRANSPARENT,
            });
            mesh.vertices.push(Vertex {
                pos: center + dir * r1,
                uv: WHITE_UV,
                color: col,
            });
            mesh.vertices.push(Vertex {
                pos: center + dir * r2,
                uv: WHITE_UV,
                color: Color32::TRANSPARENT,
            });
        }
        for i in 0..segments {
            let next = (i + 1) % segments;
            let a = (i as u32) * 3;
            let b = (next as u32) * 3;
            for band in 0..2 {
                let a0 = a + band;
                let a1 = a0 + 1;
                let b0 = b + band;
                let b1 = b0 + 1;
                mesh.add_triangle(a0, a1, b1);
                mesh.add_triangle(a0, b1, b0);
            }
        }
    }
    p.add(egui::Shape::mesh(mesh));
}

/// Paints a smooth 64-segment anti-aliased ring with 1px physical feathering.
pub(crate) fn paint_aa_ring(
    p: &egui::Painter,
    center: Pos2,
    radius: f32,
    width: f32,
    color: Color32,
) {
    if color == Color32::TRANSPARENT {
        return;
    }
    paint_aa_ring_with(p, center, radius, width, 64, |_| color);
}

fn paint_aa_rainbow_ring(p: &egui::Painter, center: Pos2, radius: f32, width: f32) {
    paint_aa_ring_with(p, center, radius, width, 72, |frac| {
        to_color32(Color::from_hsv(frac, 0.90, 0.95, 1.0))
    });
}

pub(crate) fn color_dot_sized(
    ui: &mut egui::Ui,
    size: Vec2,
    c: Color,
    selected: bool,
    tooltip: &str,
    t: &Tokens,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let min_dim = if size.x.is_finite() && size.y.is_finite() {
        size.x.min(size.y)
    } else {
        20.0
    };
    let scale = if min_dim > 20.0 {
        (min_dim / 20.0).clamp(1.0, 1.5)
    } else {
        1.0
    };
    let hover_t =
        crate::motion::hover_factor(ui.ctx(), resp.id.with("hov"), resp.hovered() && !selected);
    let select_t = crate::motion::hover_factor(ui.ctx(), resp.id.with("sel"), selected);
    let dot_r = 6.7 * scale;
    let active_t = hover_t.max(select_t);

    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let center = rect.center();
        let clean = c.sanitized();
        if clean.a < 0.99 {
            paint_checkerboard_circle(p, center, dot_r, t);
        }
        paint_aa_disc(p, center, dot_r, to_color32(clean));

        let rim_alpha = (1.0 - active_t).clamp(0.0, 1.0);
        if rim_alpha > 0.01 {
            let rim = if t.is_dark {
                Color32::from_white_alpha(40)
            } else {
                Color32::from_black_alpha(32)
            };
            paint_aa_ring(p, center, dot_r, 1.0 * scale, rim.gamma_multiply(rim_alpha));
        }

        if active_t > 0.01 {
            let hover_c = if t.is_dark { t.text } else { t.text_muted };
            let outer_c =
                crate::motion::lerp_color(hover_c, t.accent, select_t).gamma_multiply(active_t);
            let outer_r = crate::motion::lerp_f32(
                crate::motion::lerp_f32(dot_r + 0.5 * scale, 8.6 * scale, hover_t),
                9.0 * scale,
                select_t,
            );
            let outer_w = crate::motion::lerp_f32(1.3 * scale, 1.75 * scale, select_t);
            paint_aa_ring(p, center, outer_r, outer_w, outer_c);
        }
    }
    resp.on_hover_text(tooltip)
}

pub(crate) fn wildcard_dot_sized(
    ui: &mut egui::Ui,
    size: Vec2,
    c: Color,
    selected: bool,
    tooltip: &str,
    t: &Tokens,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let min_dim = if size.x.is_finite() && size.y.is_finite() {
        size.x.min(size.y)
    } else {
        22.0
    };
    let scale = (min_dim / 22.0).clamp(0.85, 1.5);
    let hover_t =
        crate::motion::hover_factor(ui.ctx(), resp.id.with("hov"), resp.hovered() && !selected);
    let select_t = crate::motion::hover_factor(ui.ctx(), resp.id.with("sel"), selected);

    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let center = rect.center();
        let ring_r = crate::motion::lerp_f32(7.7 * scale, 8.1 * scale, hover_t.max(select_t));
        let ring_w = crate::motion::lerp_f32(1.7 * scale, 1.9 * scale, hover_t.max(select_t));
        paint_aa_rainbow_ring(p, center, ring_r, ring_w);

        let fill_r = 5.4 * scale;
        let clean = c.sanitized();
        if clean.a < 0.99 {
            paint_checkerboard_circle(p, center, fill_r, t);
        }
        paint_aa_disc(p, center, fill_r, to_color32(clean));
        let inner_rim = if t.is_dark {
            Color32::from_white_alpha(44)
        } else {
            Color32::from_black_alpha(36)
        };
        paint_aa_ring(p, center, fill_r, 0.85 * scale, inner_rim);

        if select_t > 0.01 {
            let sel_r = crate::motion::lerp_f32(9.4 * scale, 10.1 * scale, select_t);
            paint_aa_ring(
                p,
                center,
                sel_r,
                1.65 * scale,
                t.accent.gamma_multiply(select_t),
            );
        }
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tooltip)
}

/// Paints a subtle 1 px hairline divider separating the rainbow custom-color dot
/// from preset color swatches in menus, dialogs, and docks.
pub(crate) fn swatch_hairline_divider(ui: &mut egui::Ui, size: Vec2, horizontal: bool, t: &Tokens) {
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let color = t.border.gamma_multiply(0.85);
    if horizontal {
        let pad_x = (rect.width() * 0.14).clamp(2.0, 5.0);
        let y = rect.center().y.round();
        ui.painter().line_segment(
            [
                egui::pos2(rect.left() + pad_x, y),
                egui::pos2(rect.right() - pad_x, y),
            ],
            Stroke::new(1.0, color),
        );
    } else {
        let pad_y = (rect.height() * 0.18).clamp(2.0, 5.0);
        let x = rect.center().x.round();
        ui.painter().line_segment(
            [
                egui::pos2(x, rect.top() + pad_y),
                egui::pos2(x, rect.bottom() - pad_y),
            ],
            Stroke::new(1.0, color),
        );
    }
}

fn no_color_dot_sized(
    ui: &mut egui::Ui,
    size: Vec2,
    selected: bool,
    tooltip: &str,
    t: &Tokens,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let min_dim = if size.x.is_finite() && size.y.is_finite() {
        size.x.min(size.y)
    } else {
        22.0
    };
    let scale = (min_dim / 22.0).clamp(0.85, 1.5);
    let hover_t =
        crate::motion::hover_factor(ui.ctx(), resp.id.with("hov"), resp.hovered() && !selected);
    let select_t = crate::motion::hover_factor(ui.ctx(), resp.id.with("sel"), selected);

    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let center = rect.center();
        let disc_r = 7.6 * scale;
        let neutral_fill = if t.is_dark {
            Color32::from_rgb(44, 48, 56)
        } else {
            Color32::from_rgb(245, 246, 248)
        };
        let rim_rest = if t.is_dark {
            Color32::from_rgba_unmultiplied(255, 255, 255, 52)
        } else {
            t.border
        };
        let rim_c = crate::motion::lerp_color(rim_rest, t.text_muted, hover_t);
        paint_aa_disc(p, center, disc_r, neutral_fill);
        paint_aa_ring(p, center, disc_r, 1.15 * scale, rim_c);

        let slash_c = if t.is_dark {
            Color32::from_rgb(0xEF, 0x44, 0x44)
        } else {
            Color32::from_rgb(0xDC, 0x26, 0x26)
        };
        let d = (disc_r - 1.2 * scale) * std::f32::consts::FRAC_1_SQRT_2;
        p.line_segment(
            [center + Vec2::new(-d, d), center + Vec2::new(d, -d)],
            Stroke::new(2.0 * scale, slash_c),
        );

        if select_t > 0.01 {
            let sel_r = crate::motion::lerp_f32(9.2 * scale, 10.0 * scale, select_t);
            paint_aa_ring(
                p,
                center,
                sel_r,
                1.65 * scale,
                t.accent.gamma_multiply(select_t),
            );
        }
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tooltip)
}

fn draw_pages_edge_button(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    edge: SidebarEdge,
    size: SidebarEdgeSize,
    t: &Tokens,
) {
    let nb_active = app.view.pages_sidebar_open;
    let tip = if nb_active {
        format!(
            "Notebook: {}\nHide Pages & page navigation sidebar (Shortcut: P)",
            app.session.doc.title
        )
    } else {
        format!(
            "Notebook: {}\nShow Pages & page navigation sidebar (Shortcut: P)",
            app.session.doc.title
        )
    };
    if sidebar_edge_button_sized(
        ui,
        SidebarEdgeButtonSpec {
            edge,
            icon: Icon::Notebook,
            label: "",
            max_width: None,
            open: nb_active,
            enabled: true,
        },
        size,
        t,
    )
    .on_hover_text(tip)
    .clicked()
    {
        crate::toggle_pages_sidebar(app, crate::safe_viewport_rect(app, ui.ctx()).width());
    }
}

/// Whether Editor chrome should currently use the auto-hide behavior.
///
/// Read-Only activates the same behavior temporarily without changing the
/// user's persisted toolbar preference.
pub(crate) fn chrome_auto_hide_active(app: &PaperCraftApp) -> bool {
    app.session.prefs.toolbar_auto_hide || app.session.is_read_only()
}

fn sync_read_only_chrome_visibility(app: &mut PaperCraftApp) {
    let read_only = app.session.is_read_only();
    let static_chrome = !read_only && !app.session.prefs.toolbar_auto_hide;
    if !read_only && !static_chrome {
        return;
    }

    let state = &mut app.view.motion.toolbar_auto_hide;
    state.hover_open = false;
    state.activated_by_stylus = false;
    state.pinned_by_click = false;
    state.was_hovered_in_toolbar = false;
    state.position_menu_open = false;
    state.tab_strip_hold = false;
    state.linger_remaining_s = 0.0;
    state.resize_settle_s = 0.0;
    state.last_step_time_s = None;
    state.reveal = if static_chrome { 1.0 } else { 0.0 };
    state.last_target_visible = static_chrome;
    state.prev_enabled = !static_chrome;
    state.initialized = true;
}

pub(crate) fn set_editor_read_only(app: &mut PaperCraftApp, enabled: bool) {
    if enabled {
        clear_overlay_tools(app, true);
        app.view.ruler_active = false;
        clear_ruler_drag(app);
        app.view.elements_popover_open = false;
        app.view.pages_sidebar_open = false;
        app.view.inspector_open = false;
        app.view.pages_select_mode = false;
        app.view.selected_page_indices.clear();
        app.view.pages_drag_source = None;
        app.view.pending_page_reorder = None;
    }
    let _ = app
        .session
        .execute("editor.setReadOnly", &json!({ "enabled": enabled }));
    sync_read_only_chrome_visibility(app);
}

fn draw_read_only_lock_button(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    let read_only = app.session.is_read_only();
    let (lock_icon, lock_tip) = if read_only {
        (
            Icon::PageLock,
            "Read-Only Mode (Active)\nEditing is blocked for this notebook. Click to unlock.",
        )
    } else {
        (
            Icon::PageLockOpen,
            "Read-Only Mode\nClick to lock this notebook and block accidental edits.",
        )
    };
    if toolbar_thin_icon_button(ui, lock_icon, None, read_only, true, t)
        .on_hover_text(lock_tip)
        .clicked()
    {
        set_editor_read_only(app, !read_only);
    }
}

struct FullscreenButtonPalette {
    active_fill: Color32,
    active_border: Color32,
    badge_bg: Color32,
    badge_fg: Color32,
    bar_color: Color32,
    ring_activate: Color32,
    ring_deactivate: Color32,
    ring_track: Color32,
    hint_dot: Color32,
}

fn fullscreen_button_palette(t: &Tokens) -> FullscreenButtonPalette {
    let header_is_dark =
        papercraft_color::relative_luminance(crate::theme::to_doc_color(t.header_bg)) < 0.35;
    if header_is_dark {
        let theme_accent =
            crate::theme::ensure_contrast_against(t.accent, &[t.header_bg], 3.2, Some(true));
        let badge_fg =
            crate::theme::ensure_contrast_against(t.on_accent, &[theme_accent], 4.5, None);
        FullscreenButtonPalette {
            active_fill: crate::motion::lerp_color(t.header_bg, theme_accent, 0.22),
            active_border: theme_accent.gamma_multiply(0.85),
            badge_bg: theme_accent,
            badge_fg,
            bar_color: theme_accent,
            ring_activate: theme_accent,
            ring_deactivate: t.header_fg,
            ring_track: t.header_fg.gamma_multiply(0.24),
            hint_dot: t.header_fg.gamma_multiply(0.55),
        }
    } else {
        let theme_accent =
            crate::theme::ensure_contrast_against(t.accent, &[t.header_bg], 3.5, Some(false));
        let badge_fg =
            crate::theme::ensure_contrast_against(t.on_accent, &[theme_accent], 4.5, None);
        FullscreenButtonPalette {
            active_fill: t.accent_soft,
            active_border: theme_accent.gamma_multiply(0.75),
            badge_bg: theme_accent,
            badge_fg,
            bar_color: theme_accent,
            ring_activate: theme_accent,
            ring_deactivate: t.header_fg,
            ring_track: t.header_fg.gamma_multiply(0.22),
            hint_dot: t.header_fg_muted.gamma_multiply(0.65),
        }
    }
}

fn fullscreen_button_tooltip(
    supported: bool,
    fullscreen: bool,
    auto_hide: bool,
    touch_layout: bool,
) -> String {
    let shortcut_note = if cfg!(not(target_arch = "wasm32")) && !touch_layout {
        " (Shortcut: F11)"
    } else {
        ""
    };
    let status = if auto_hide { "On" } else { "Off" };
    let secondary_line = if touch_layout {
        format!("Press & hold (0.5s): Toggle Auto-hide toolbar ({status}).")
    } else {
        format!("Hold (0.5s) or right-click: Toggle Auto-hide toolbar ({status}).")
    };
    if !supported {
        format!(
            "Fullscreen Unavailable\nThis browser or embedded view does not allow fullscreen mode.\n{secondary_line}"
        )
    } else if fullscreen {
        let action = if touch_layout { "Tap" } else { "Click" };
        format!("Exit Fullscreen{shortcut_note}\n{action}: Restore normal view.\n{secondary_line}")
    } else {
        let action = if touch_layout { "Tap" } else { "Click" };
        format!(
            "Fullscreen{shortcut_note}\n{action}: Expand PaperCraft to fill your screen.\n{secondary_line}"
        )
    }
}

fn toggle_toolbar_auto_hide(app: &mut PaperCraftApp, ctx: &egui::Context) {
    let next = !app.session.prefs.toolbar_auto_hide;
    let _ = app
        .session
        .execute("theme.set", &json!({ "toolbar_auto_hide": next }));
    let state = &mut app.view.motion.toolbar_auto_hide;
    state.hover_open = false;
    state.activated_by_stylus = false;
    state.pinned_by_click = false;
    state.was_hovered_in_toolbar = false;
    state.resize_settle_s = 0.0;
    state.last_target_visible = true;
    state.last_step_time_s = ctx.input(|i| i.time.is_finite().then_some(i.time));
    if next {
        state.prev_enabled = true;
        state.linger_remaining_s = AUTO_HIDE_PEEK_LINGER_S;
    } else {
        state.prev_enabled = false;
        state.reveal = 1.0;
        state.linger_remaining_s = 0.0;
    }
    app.view.motion.auto_hide_toast = Some(crate::motion::AutoHideToastState::start(next));
    ctx.request_repaint();
}

fn paint_hold_progress_ring(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    progress: f32,
    ring_color: Color32,
    track_color: Color32,
) {
    let p = crate::motion::clamp01(progress);
    if !radius.is_finite() || radius <= 1.0 || p <= 0.001 {
        return;
    }
    painter.circle_stroke(center, radius, Stroke::new(2.0, track_color));
    let segs = ((p * 36.0).ceil() as usize).clamp(2, 40);
    let mut pts = Vec::with_capacity(segs + 1);
    let start_angle = -std::f32::consts::FRAC_PI_2;
    let sweep = p * std::f32::consts::TAU;
    for i in 0..=segs {
        let angle = start_angle + sweep * (i as f32 / segs as f32);
        pts.push(egui::pos2(
            center.x + angle.cos() * radius,
            center.y + angle.sin() * radius,
        ));
    }
    if let (Some(&first), Some(&last)) = (pts.first(), pts.last()) {
        painter.add(egui::Shape::line(pts, Stroke::new(2.4, ring_color)));
        painter.circle_filled(first, 1.2, ring_color);
        painter.circle_filled(last, 1.2, ring_color);
    }
}

fn paint_fullscreen_auto_hide_badge(
    painter: &egui::Painter,
    rect: egui::Rect,
    auto_hide_t: f32,
    pal: &FullscreenButtonPalette,
) {
    let badge_r = 5.5_f32;
    let badge_center = egui::pos2(rect.right() - 6.0, rect.bottom() - 6.0);
    let bar_left = rect.left() + 6.5;
    let bar_right = (badge_center.x - badge_r - 2.5).max(bar_left + 6.0);
    let bar_rect = egui::Rect::from_min_max(
        egui::pos2(bar_left, rect.bottom() - 4.2),
        egui::pos2(bar_right, rect.bottom() - 2.0),
    );
    painter.rect_filled(
        bar_rect,
        CornerRadius::same(2),
        pal.bar_color.gamma_multiply(auto_hide_t),
    );

    let scaled_r = badge_r * crate::motion::lerp_f32(0.75, 1.0, auto_hide_t);
    painter.circle_filled(
        badge_center,
        scaled_r + 1.0,
        pal.active_fill.gamma_multiply(auto_hide_t),
    );
    painter.circle_filled(
        badge_center,
        scaled_r,
        pal.badge_bg.gamma_multiply(auto_hide_t),
    );
    let check_rect = egui::Rect::from_center_size(badge_center, Vec2::splat(7.5));
    paint_icon(
        painter,
        check_rect,
        Icon::Check,
        pal.badge_fg.gamma_multiply(auto_hide_t),
    );
}

struct FullscreenButtonPaint<'a> {
    rect: egui::Rect,
    icon: Icon,
    supported: bool,
    fullscreen: bool,
    auto_hide: bool,
    hovered: bool,
    ring_progress: f32,
    ring_alpha: f32,
    ring_activating: Option<bool>,
    id: egui::Id,
    t: &'a Tokens,
}

fn paint_fullscreen_button(ui: &egui::Ui, spec: &FullscreenButtonPaint<'_>) {
    let t = spec.t;
    let pal = fullscreen_button_palette(t);
    let painter = ui.painter();
    let hover_t = crate::motion::hover_factor(
        ui.ctx(),
        spec.id.with("hov"),
        spec.hovered && !spec.fullscreen,
    );
    let select_t = if spec.supported {
        crate::motion::hover_factor(ui.ctx(), spec.id.with("sel"), spec.fullscreen)
    } else {
        0.0
    };
    let auto_hide_t = crate::motion::hover_factor(ui.ctx(), spec.id.with("ah"), spec.auto_hide);
    let ring_p = crate::motion::clamp01(spec.ring_progress);
    let ring_a = crate::motion::clamp01(spec.ring_alpha);
    let ring_vis = ring_a * crate::motion::smoothstep(ring_p / 0.16);
    let rest_vis = 1.0 - ring_vis;
    let ring_activating = spec.ring_activating.unwrap_or(!spec.auto_hide);
    let ring_color = if ring_activating {
        pal.ring_activate
    } else {
        pal.ring_deactivate
    };

    let rest_fill =
        crate::motion::lerp_color(Color32::TRANSPARENT, t.header_control_hover, hover_t);
    let mut fill = crate::motion::lerp_color(rest_fill, t.header_active_bg, select_t);
    if auto_hide_t > 0.001 {
        let tint_strength = crate::motion::lerp_f32(1.0, 0.65, select_t) * auto_hide_t;
        fill = crate::motion::lerp_color(fill, pal.active_fill, tint_strength);
    }
    if ring_p > 0.001 && ring_a > 0.01 {
        fill = crate::motion::lerp_color(fill, ring_color, 0.16 * ring_p * ring_a);
    }

    let border_alpha = auto_hide_t * rest_vis;
    if fill != Color32::TRANSPARENT {
        crate::squircle::paint_squircle_filled(painter, spec.rect, 12.0, fill);
    } else if border_alpha <= 0.01 {
        painter.rect_filled(spec.rect, CornerRadius::same(12), fill);
    }
    if border_alpha > 0.01 {
        crate::squircle::paint_squircle_stroke(
            painter,
            spec.rect.shrink(0.5),
            12.0,
            Stroke::new(1.25, pal.active_border.gamma_multiply(border_alpha)),
        );
    }

    let icon_color = if !spec.supported {
        t.header_fg_muted.gamma_multiply(0.55)
    } else if !t.is_dark && t.header_fg == Color32::WHITE {
        let quiet = t.header_fg.gamma_multiply(0.92);
        let hovered_fg = crate::motion::lerp_color(quiet, t.header_fg, hover_t);
        crate::motion::lerp_color(hovered_fg, t.header_active_fg, select_t)
    } else {
        crate::motion::lerp_color(t.header_fg, t.header_active_fg, select_t)
    };
    let icon_rect = egui::Rect::from_center_size(spec.rect.center(), Vec2::splat(TOOLBAR_ICON_DIM));
    paint_thin_icon(painter, icon_rect, spec.icon, icon_color);

    let dot_alpha = (1.0 - auto_hide_t).powi(2) * rest_vis;
    if dot_alpha > 0.01 {
        let dot_center = egui::pos2(spec.rect.right() - 6.0, spec.rect.bottom() - 6.0);
        painter.circle_filled(dot_center, 2.2, pal.hint_dot.gamma_multiply(dot_alpha));
    }
    let badge_vis = auto_hide_t * rest_vis;
    if badge_vis > 0.01 {
        paint_fullscreen_auto_hide_badge(painter, spec.rect, badge_vis, &pal);
    }
    if ring_p > 0.001 && ring_a > 0.01 {
        let radius = spec.rect.width().min(spec.rect.height()) * 0.5 - 2.0;
        paint_hold_progress_ring(
            painter,
            spec.rect.center(),
            radius,
            ring_p,
            ring_color.gamma_multiply(ring_a),
            pal.ring_track.gamma_multiply(ring_a),
        );
    }
}

fn draw_fullscreen_button(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    let supported = app.is_fullscreen_supported();
    let auto_hide_before = app.session.prefs.toolbar_auto_hide;
    let btn_id = egui::Id::unique((
        "papercraft_toolbar_fullscreen_btn",
        app.session.prefs.toolbar_position,
    ));
    let (_, rect) = ui.allocate_space(Vec2::splat(TOOLBAR_ROW_HEIGHT));
    let resp = ui
        .interact(rect, btn_id, Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);

    let pass_nr = ui.ctx().cumulative_pass_nr();
    let is_pointer_down_on = resp.is_pointer_button_down_on();
    let primary_clicked = resp.clicked();
    let secondary_clicked = resp.clicked_by(egui::PointerButton::Secondary);
    let hold_input = ui.input(|i| {
        let touch_cancelled = i.events.iter().any(|ev| {
            matches!(
                ev,
                egui::Event::Touch {
                    phase: egui::TouchPhase::Cancel,
                    ..
                }
            )
        });
        crate::motion::FullscreenHoldInput {
            now_s: i.time,
            dt_s: i.stable_dt,
            pass_nr,
            button_rect: rect,
            is_pointer_down_on,
            primary_down: i.pointer.primary_down(),
            secondary_down: i.pointer.secondary_down(),
            middle_down: i.pointer.middle_down(),
            primary_clicked,
            secondary_clicked,
            pointer_pos: i.pointer.interact_pos().or_else(|| i.pointer.latest_pos()),
            press_origin: i.pointer.press_origin(),
            press_start_s: i.pointer.press_start_time(),
            multi_touch_active: i.multi_touch().is_some(),
            touch_cancelled,
            escape_pressed: i.key_pressed(egui::Key::Escape),
            fullscreen_supported: supported,
        }
    });
    let action = app.view.motion.fullscreen_hold.step(hold_input);
    match action {
        crate::motion::FullscreenHoldAction::ToggleFullscreen => {
            app.toggle_fullscreen(ui.ctx());
        }
        crate::motion::FullscreenHoldAction::ToggleAutoHide => {
            if app.view.motion.fullscreen_hold.is_pointer_engaged() {
                app.view.motion.fullscreen_hold.start_ring_fade(
                    1.0,
                    Some(!auto_hide_before),
                    pass_nr,
                );
            }
            toggle_toolbar_auto_hide(app, ui.ctx());
        }
        crate::motion::FullscreenHoldAction::None => {}
    }
    if app.view.motion.fullscreen_hold.is_holding()
        || app.view.motion.fullscreen_hold.is_ring_fading()
    {
        ui.ctx().request_repaint();
    }

    let auto_hide_now = app.session.prefs.toolbar_auto_hide;
    let fullscreen_now = supported && app.is_fullscreen(ui.ctx());
    let fs_tip = fullscreen_button_tooltip(
        supported,
        fullscreen_now,
        auto_hide_now,
        app.hooks.prefer_touch_layout,
    );
    let resp = resp.on_hover_text(fs_tip);
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::Role::Button,
            true,
            if fullscreen_now {
                "Exit Fullscreen"
            } else {
                "Fullscreen"
            },
        )
    });
    let icon_now = if fullscreen_now {
        Icon::ExitFullscreen
    } else {
        Icon::Fullscreen
    };
    let (ring_progress, ring_alpha, ring_activating) =
        app.view.motion.fullscreen_hold.ring_visual();
    if ui.is_rect_visible(rect) {
        paint_fullscreen_button(
            ui,
            &FullscreenButtonPaint {
                rect,
                icon: icon_now,
                supported,
                fullscreen: fullscreen_now,
                auto_hide: auto_hide_now,
                hovered: resp.hovered(),
                ring_progress,
                ring_alpha,
                ring_activating,
                id: resp.id,
                t,
            },
        );
    }
}

fn draw_left_zone(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    ui.spacing_mut().item_spacing.x = ZONE_ITEM_SPACING;
    draw_pages_edge_button(app, ui, SidebarEdge::Left, SidebarEdgeSize::Toolbar, t);
    ui.add_space((EDGE_TAB_NEIGHBOR_GAP - ZONE_ITEM_SPACING).max(0.0));
    draw_read_only_lock_button(app, ui, t);
    draw_fullscreen_button(app, ui, t);
}

fn clear_overlay_tools(app: &mut PaperCraftApp, close_color_picker: bool) {
    crate::canvas::commit_pending_text(app);
    app.view.text_insert_mode = false;
    app.view.sticky_note_insert_mode = false;
    app.view.insert_space_mode = false;
    app.view.selected_space_index = None;
    app.view.space_drag = None;
    app.view.clear_selection();
    app.view.text_style_open = false;
    app.view.smoothing_popover_open = false;
    app.view.snap_popover_open = false;
    app.view.toolbar_overflow_popover_open = false;
    app.view.text_link_editor_open = false;
    app.view.text_link_draft = None;
    app.view.text_link_input.clear();
    app.view.shape_insert_mode = false;
    app.view.shape_drag_start = None;
    app.view.shape_drag_end = None;
    app.view.shape_drag_touch_id = None;
    if close_color_picker {
        app.view.color_picker.close();
    }
}

fn pen_tool_name(kind: PenKind) -> &'static str {
    match kind {
        PenKind::FountainPen => "FountainPen",
        PenKind::BallPen => "BallPen",
        PenKind::BrushPen => "BrushPen",
        PenKind::Highlighter => "Highlighter",
        PenKind::Pencil => "Pencil",
    }
}

fn clear_ruler_drag(app: &mut PaperCraftApp) {
    app.view.ruler_active = false;
    app.view.ruler_drag_mode = None;
    app.view.ruler_drag_touch_id = None;
    app.view.ruler_drag_anchor = None;
}

fn toggle_ruler_tool(app: &mut PaperCraftApp) {
    let activating = !app.view.ruler_active;
    if activating {
        let angle = if app.view.ruler_initialized && app.view.ruler_angle.is_finite() {
            app.view.ruler_angle
        } else {
            0.0
        };
        let center = app.camera_center_page_point();
        app.view.ruler_center = [center.x, center.y];
        app.view.ruler_angle = angle;
        crate::canvas::sync_ruler_dimensions_for_camera(app);
        app.view.ruler_initialized = true;
    }
    app.view.ruler_active = activating;
    if activating {
        clear_overlay_tools(app, true);
        if !matches!(app.session.active_tool, ToolKind::Pen(_)) {
            let last_pen = app.session.active_pen_kind();
            let _ = app
                .session
                .execute("tool.select", &json!({ "tool": pen_tool_name(last_pen) }));
        }
    }
    app.view.ruler_drag_mode = None;
    app.view.ruler_drag_touch_id = None;
    app.view.ruler_drag_anchor = None;
}

fn toggle_text_insert_tool(app: &mut PaperCraftApp) {
    let text_active = app.view.text_insert_mode || app.view.text_editing;
    if text_active {
        crate::canvas::commit_pending_text(app);
        app.view.text_insert_mode = false;
        let _ = app
            .session
            .execute("tool.select", &json!({ "tool": "Select" }));
    } else {
        crate::canvas::commit_pending_text(app);
        app.view.text_insert_mode = true;
        app.view.text_color_draft = app.session.active_pen().color;
        app.view.text_size_draft = 24.0;
        app.view.text_font_draft = TextFont::Sans;
        app.view.text_font_family_draft = None;
        app.view.text_line_spacing_draft = papercraft_doc::DEFAULT_TEXT_LINE_SPACING;
        app.view.text_letter_spacing_draft = papercraft_doc::DEFAULT_TEXT_LETTER_SPACING;
        app.view.text_max_width_draft = None;
        app.view.text_sticky_note_draft = None;
    }
    app.view.sticky_note_insert_mode = false;
    app.view.insert_space_mode = false;
    app.view.selected_space_index = None;
    app.view.space_drag = None;
    app.view.insert_space_mode = false;
    app.view.selected_space_index = None;
    app.view.space_drag = None;
    app.view.clear_selection();
    app.view.text_style_open = false;
    app.view.smoothing_popover_open = false;
    app.view.snap_popover_open = false;
    app.view.toolbar_overflow_popover_open = false;
    app.view.text_link_editor_open = false;
    app.view.text_link_draft = None;
    app.view.text_link_input.clear();
    app.view.shape_insert_mode = false;
    clear_ruler_drag(app);
    app.view.shape_drag_start = None;
    app.view.shape_drag_end = None;
    app.view.shape_drag_touch_id = None;
    app.view.color_picker.close();
}

fn tool_tip_text(read_only: bool, normal: &str) -> String {
    if read_only {
        "Read-Only Mode is active — click the lock button in the toolbar to edit.".to_string()
    } else {
        normal.to_string()
    }
}

fn toggle_sticky_note_tool(app: &mut PaperCraftApp) {
    let active = app.view.sticky_note_insert_mode;
    if active {
        crate::canvas::commit_pending_text(app);
        app.view.sticky_note_insert_mode = false;
        let _ = app
            .session
            .execute("tool.select", &json!({ "tool": "Select" }));
    } else {
        crate::canvas::commit_pending_text(app);
        app.view.text_insert_mode = false;
        app.view.shape_insert_mode = false;
        app.view.sticky_note_insert_mode = true;
        app.view.insert_space_mode = false;
        app.view.selected_space_index = None;
        app.view.space_drag = None;
        app.view.sticky_note_color_target = crate::StickyNoteColorTarget::Note;
        clear_ruler_drag(app);
    }
    app.view.clear_selection();
    app.view.text_style_open = false;
    app.view.smoothing_popover_open = false;
    app.view.snap_popover_open = false;
    app.view.elements_popover_open = false;
    app.view.toolbar_overflow_popover_open = false;
    app.view.text_link_editor_open = false;
    app.view.text_link_draft = None;
    app.view.text_link_input.clear();
    app.view.shape_drag_start = None;
    app.view.shape_drag_end = None;
    app.view.shape_drag_touch_id = None;
    app.view.color_picker.close();
}

fn toggle_insert_space_tool(app: &mut PaperCraftApp) {
    let active = app.view.insert_space_mode;
    if active {
        app.view.insert_space_mode = false;
        app.view.space_drag = None;
        let _ = app
            .session
            .execute("tool.select", &json!({ "tool": "Select" }));
    } else {
        crate::canvas::commit_pending_text(app);
        app.view.text_insert_mode = false;
        app.view.sticky_note_insert_mode = false;
        app.view.shape_insert_mode = false;
        app.view.selected_space_index = None;
        app.view.space_drag = None;
        app.view.insert_space_mode = true;
        clear_ruler_drag(app);
    }
    app.view.clear_selection();
    app.view.text_style_open = false;
    app.view.smoothing_popover_open = false;
    app.view.snap_popover_open = false;
    app.view.elements_popover_open = false;
    app.view.toolbar_overflow_popover_open = false;
    app.view.text_link_editor_open = false;
    app.view.text_link_draft = None;
    app.view.text_link_input.clear();
    app.view.shape_drag_start = None;
    app.view.shape_drag_end = None;
    app.view.shape_drag_touch_id = None;
    app.view.color_picker.close();
}

fn active_primary_tool_idx(app: &PaperCraftApp) -> Option<usize> {
    if app.session.is_read_only() {
        return (app.session.active_tool == ToolKind::LaserPointer).then_some(7);
    }
    let text_active = app.view.text_insert_mode || app.view.text_editing;
    let sticky_active = app.view.sticky_note_insert_mode;
    let overlay_tool =
        text_active || sticky_active || app.view.insert_space_mode || app.view.shape_insert_mode;
    if app.view.shape_insert_mode {
        Some(9)
    } else if text_active {
        Some(8)
    } else if !overlay_tool {
        match app.session.active_tool {
            ToolKind::Select => Some(0),
            ToolKind::Pen(PenKind::FountainPen) => Some(1),
            ToolKind::Pen(PenKind::BallPen) => Some(2),
            ToolKind::Pen(PenKind::BrushPen) => Some(3),
            ToolKind::Pen(PenKind::Pencil) => Some(4),
            ToolKind::Pen(PenKind::Highlighter) => Some(5),
            ToolKind::Eraser => Some(6),
            ToolKind::LaserPointer => Some(7),
        }
    } else {
        None
    }
}

fn primary_tool_tips(read_only: bool) -> [String; 10] {
    let pen_tip = |kind: PenKind, key: &str| {
        tool_tip_text(
            read_only,
            &format!("{} (Shortcut: {key})\n{}", kind.label(), kind.description()),
        )
    };
    [
        tool_tip_text(
            read_only,
            "Select (Shortcut: V)\nSelect and move objects with rectangle or freeform lasso, resize, rotate, copy, or duplicate.",
        ),
        pen_tip(PenKind::FountainPen, "1"),
        pen_tip(PenKind::BallPen, "2"),
        pen_tip(PenKind::BrushPen, "3"),
        pen_tip(PenKind::Pencil, "6"),
        pen_tip(PenKind::Highlighter, "4"),
        tool_tip_text(
            read_only,
            "Eraser (Shortcut: 5)\nRemove whole strokes, slice paths, or filter to highlighter marks only.",
        ),
        if read_only {
            "Laser Pointer (Shortcut: 7)\nTemporary fading spotlight or trail for presentations — works in Read-Only Mode (click again to return to drag-to-pan)."
                .to_string()
        } else {
            "Laser Pointer (Shortcut: 7)\nTemporary fading spotlight or trail for presentations (never saved to the page)."
                .to_string()
        },
        tool_tip_text(
            read_only,
            "Text Box\nClick anywhere on the page to write formatted rich text, lists, links, LaTeX math, or chemistry formulas.",
        ),
        tool_tip_text(
            read_only,
            "Shapes\nDraw lines, rectangles, ellipses, triangles, arrows, or polygons with fill and dashed styles.",
        ),
    ]
}

fn apply_primary_tool_click(app: &mut PaperCraftApp, idx: usize) {
    let select_engine_tool = |app: &mut PaperCraftApp, tool: &str| {
        clear_overlay_tools(app, false);
        let _ = app.session.execute("tool.select", &json!({ "tool": tool }));
    };
    match idx {
        0 => crate::activate_select_tool(app),
        1 => select_engine_tool(app, pen_tool_name(PenKind::FountainPen)),
        2 => select_engine_tool(app, pen_tool_name(PenKind::BallPen)),
        3 => select_engine_tool(app, pen_tool_name(PenKind::BrushPen)),
        4 => select_engine_tool(app, pen_tool_name(PenKind::Pencil)),
        5 => select_engine_tool(app, pen_tool_name(PenKind::Highlighter)),
        6 => select_engine_tool(app, "Eraser"),
        7 => {
            if app.session.is_read_only() && app.session.active_tool == ToolKind::LaserPointer {
                let fallback = pen_tool_name(app.session.last_pen_kind);
                select_engine_tool(app, fallback);
                if app.view.color_picker.is_laser_wildcard_mode() {
                    app.view.color_picker.close();
                }
            } else {
                select_engine_tool(app, "LaserPointer");
            }
        }
        8 => toggle_text_insert_tool(app),
        9 => {
            crate::canvas::commit_pending_text(app);
            app.view.shape_insert_mode = !app.view.shape_insert_mode;
            app.view.text_insert_mode = false;
            app.view.sticky_note_insert_mode = false;
            app.view.insert_space_mode = false;
            app.view.selected_space_index = None;
            app.view.space_drag = None;
            app.view.clear_selection();
            app.view.text_style_open = false;
            app.view.text_link_editor_open = false;
            app.view.text_link_draft = None;
            app.view.text_link_input.clear();
            app.view.smoothing_popover_open = false;
            app.view.snap_popover_open = false;
            clear_ruler_drag(app);
            app.view.shape_drag_start = None;
            app.view.shape_drag_end = None;
            app.view.shape_drag_touch_id = None;
            app.view.color_picker.close();
        }
        _ => {}
    }
}

fn primary_tool_dynamic_color(app: &PaperCraftApp, idx: usize) -> Option<Color32> {
    let theme = app.session.prefs.theme;
    let (auto_contrast, paper_color) = crate::effective_doc_ink_context(app);
    let resolve_ink = |raw: Color, is_highlighter: bool| -> Color32 {
        to_color32(
            paper_color
                .resolve_ink_color(theme, auto_contrast, raw, is_highlighter)
                .sanitized(),
        )
    };
    match idx {
        1 => Some(resolve_ink(
            app.session.pen(PenKind::FountainPen).color,
            false,
        )),
        2 => Some(resolve_ink(app.session.pen(PenKind::BallPen).color, false)),
        3 => Some(resolve_ink(app.session.pen(PenKind::BrushPen).color, false)),
        4 => Some(resolve_ink(app.session.pen(PenKind::Pencil).color, false)),
        5 => Some(resolve_ink(
            app.session.pen(PenKind::Highlighter).color,
            true,
        )),
        7 => Some(to_color32(app.view.laser_color.sanitized())),
        8 => {
            let raw = if app.view.text_editing {
                let (_, range_start, range_end) = draft_text_range(app);
                let snapshot = draft_text_snapshot(app);
                snapshot
                    .effective_color_across(range_start, range_end)
                    .unwrap_or(app.view.text_color_draft)
            } else {
                app.view.text_color_draft
            };
            Some(resolve_ink(raw, false))
        }
        9 => {
            let border = effective_shape_insert_border(app);
            let fill = effective_shape_insert_fill(app);
            let raw = match app.view.shape_color_target {
                crate::ShapeColorTarget::Border => border.or(fill),
                crate::ShapeColorTarget::Fill => fill.or(border),
            };
            raw.map(|c| resolve_ink(c, false))
        }
        _ => None,
    }
}

fn is_toolbar_tool_active(app: &PaperCraftApp, tool: ToolbarTool) -> bool {
    match primary_tool_idx(tool) {
        Some(idx) => active_primary_tool_idx(app) == Some(idx),
        None => match tool {
            ToolbarTool::StickyNote => {
                !app.session.is_read_only() && app.view.sticky_note_insert_mode
            }
            ToolbarTool::InsertSpace => !app.session.is_read_only() && app.view.insert_space_mode,
            ToolbarTool::Ruler => !app.session.is_read_only() && app.view.ruler_active,
            ToolbarTool::Stickers => !app.session.is_read_only() && app.view.elements_popover_open,
            _ => false,
        },
    }
}

fn hidden_tool_is_active(app: &PaperCraftApp) -> bool {
    app.session
        .prefs
        .hidden_toolbar_tools_clean()
        .into_iter()
        .any(|tool| is_toolbar_tool_active(app, tool))
}

fn activate_toolbar_tool(app: &mut PaperCraftApp, tool: ToolbarTool) {
    let read_only = app.session.is_read_only();
    if read_only && tool != ToolbarTool::LaserPointer {
        return;
    }
    if let Some(idx) = primary_tool_idx(tool) {
        apply_primary_tool_click(app, idx);
        return;
    }
    match tool {
        ToolbarTool::StickyNote => toggle_sticky_note_tool(app),
        ToolbarTool::InsertSpace => toggle_insert_space_tool(app),
        ToolbarTool::Ruler => toggle_ruler_tool(app),
        ToolbarTool::Image => {
            crate::canvas::commit_pending_text(app);
            let _ = crate::trigger_open_image_dialog(app);
        }
        ToolbarTool::Stickers => {
            crate::canvas::commit_pending_text(app);
            app.view.smoothing_popover_open = false;
            app.view.snap_popover_open = false;
            app.view.toolbar_overflow_popover_open = false;
            app.view.elements_popover_open = !app.view.elements_popover_open;
        }
        _ => {}
    }
}

fn primary_tool_switch_icon(app: &PaperCraftApp, tool: ToolbarTool) -> Icon {
    match tool {
        ToolbarTool::Select
            if app.session.active_tool == ToolKind::Select && app.view.freeform_lasso_mode =>
        {
            Icon::Lasso
        }
        _ => crate::toolbar_customize_modal::tool_icon(tool),
    }
}

fn draw_primary_tool_switch(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    cols: Option<usize>,
    id_salt: &str,
    t: &Tokens,
) {
    let read_only = app.session.is_read_only();
    let active_idx = active_primary_tool_idx(app);
    let tips = primary_tool_tips(read_only);
    let visible = visible_primary_tools(&app.session.prefs);
    let dividers = primary_dividers_for(&visible);
    let tools_enabled = !read_only;

    let mut options = Vec::with_capacity(visible.len());
    let mut active_pos = None;
    for (pos, &tool) in visible.iter().enumerate() {
        let Some(full_idx) = primary_tool_idx(tool) else {
            continue;
        };
        if active_idx == Some(full_idx) {
            active_pos = Some(pos);
        }
        let enabled = tools_enabled || tool == ToolbarTool::LaserPointer;
        let opt = SwitchOption::new(
            Some(primary_tool_switch_icon(app, tool)),
            None,
            &tips[full_idx],
            enabled,
        )
        .with_dynamic_color(primary_tool_dynamic_color(app, full_idx));
        options.push(opt);
    }

    let clicked = match cols {
        Some(c) => {
            segmented_switch_grid(
                ui,
                id_salt,
                &options,
                active_pos,
                c,
                SwitchLayout::Toolbar,
                t,
            )
            .0
        }
        None => {
            segmented_switch_with_dividers(
                ui,
                id_salt,
                &options,
                active_pos,
                SwitchLayout::Toolbar,
                &dividers,
                t,
            )
            .0
        }
    };
    if let Some(pos) = clicked
        && let Some(&tool) = visible.get(pos)
        && let Some(full_idx) = primary_tool_idx(tool)
        && (!read_only || tool == ToolbarTool::LaserPointer)
    {
        apply_primary_tool_click(app, full_idx);
    }
}

fn draw_ruler_button(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    let read_only = app.session.is_read_only();
    let tools_enabled = !read_only;
    if toolbar_icon_button(
        ui,
        Icon::Ruler,
        None,
        !read_only && app.view.ruler_active,
        tools_enabled,
        t,
    )
    .on_hover_text(tool_tip_text(
        read_only,
        "Ruler — draw near either long edge to make a straight line; drag the middle to move it, the round handle to rotate, or set an exact angle in the context tray",
    ))
    .clicked()
    {
        toggle_ruler_tool(app);
    }
}

fn draw_image_button(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    let read_only = app.session.is_read_only();
    let tools_enabled = !read_only;
    if toolbar_icon_button(ui, Icon::Image, None, false, tools_enabled, t)
        .on_hover_text(tool_tip_text(
            read_only,
            "Insert image from file (PNG, SVG, JPEG, WebP, GIF, BMP, ICO, TIFF) — or paste with Ctrl+V",
        ))
        .clicked()
    {
        crate::canvas::commit_pending_text(app);
        let _ = crate::trigger_open_image_dialog(app);
    }
}

fn draw_stickers_button(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    let read_only = app.session.is_read_only();
    let tools_enabled = !read_only;
    let sticker_resp = toolbar_icon_button(
        ui,
        Icon::Sticker,
        None,
        !read_only && app.view.elements_popover_open,
        tools_enabled,
        t,
    )
    .on_hover_text(tool_tip_text(
        read_only,
        "Stickers & Elements — stamp AI stickers or your saved notes and figures",
    ));
    app.view.elements_popover_anchor = Some(sticker_resp.rect);
    if sticker_resp.clicked() {
        crate::canvas::commit_pending_text(app);
        app.view.smoothing_popover_open = false;
        app.view.snap_popover_open = false;
        app.view.toolbar_overflow_popover_open = false;
        app.view.elements_popover_open = !app.view.elements_popover_open;
    }
}

fn draw_sticky_note_button(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    let read_only = app.session.is_read_only();
    let tools_enabled = !read_only;
    let active = !read_only && app.view.sticky_note_insert_mode;
    if toolbar_icon_button(ui, Icon::StickyNote, None, active, tools_enabled, t)
        .on_hover_text(tool_tip_text(
            read_only,
            "Sticky Note — pick a pastel color in the context tray and place a note card for typing or handwriting",
        ))
        .clicked()
    {
        toggle_sticky_note_tool(app);
    }
}

fn draw_insert_space_button(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    let read_only = app.session.is_read_only();
    let tools_enabled = !read_only && !app.session.doc.is_cover;
    let active = !read_only && app.view.insert_space_mode;
    if toolbar_icon_button(ui, Icon::InsertSpace, None, active, tools_enabled, t)
        .on_hover_text(tool_tip_text(
            read_only,
            "Insert Space — click anywhere on a page or PDF to insert colored blank space and drag up or down to resize",
        ))
        .clicked()
    {
        toggle_insert_space_tool(app);
    }
}

fn draw_accessory_button(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    tool: ToolbarTool,
    t: &Tokens,
) {
    match tool {
        ToolbarTool::StickyNote => draw_sticky_note_button(app, ui, t),
        ToolbarTool::InsertSpace => draw_insert_space_button(app, ui, t),
        ToolbarTool::Ruler => draw_ruler_button(app, ui, t),
        ToolbarTool::Image => draw_image_button(app, ui, t),
        ToolbarTool::Stickers => draw_stickers_button(app, ui, t),
        _ => {}
    }
}

fn overflow_chevron_icon(pos: ToolbarPosition) -> Icon {
    match pos {
        ToolbarPosition::Top => Icon::ChevronDown,
        ToolbarPosition::Bottom => Icon::ChevronUp,
        ToolbarPosition::Left => Icon::NextPage,
        ToolbarPosition::Right => Icon::PrevPage,
    }
}

fn draw_toolbar_overflow_button(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    vertical: bool,
    t: &Tokens,
) {
    let hidden = app.session.prefs.hidden_toolbar_tools_ordered();
    let hidden_count = hidden.len();
    let menu_open = app.view.toolbar_overflow_popover_open && hidden_count > 0;
    let active_inside = hidden_tool_is_active(app);
    let size = if vertical {
        Vec2::new(TOOLBAR_ROW_HEIGHT, OVERFLOW_BUTTON_VERT_HEIGHT)
    } else {
        Vec2::new(OVERFLOW_BUTTON_WIDTH, TOOLBAR_ROW_HEIGHT)
    };
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let hovered = resp.hovered();
    let highlight = menu_open || active_inside;
    let hover_t = crate::motion::hover_factor(
        ui.ctx(),
        ui.make_persistent_id(("toolbar_overflow_arrow_btn", vertical)),
        hovered,
    );
    let active_t = crate::motion::hover_factor(
        ui.ctx(),
        ui.make_persistent_id(("toolbar_overflow_arrow_active", vertical)),
        highlight,
    );
    let bg = if active_t > 0.01 || hover_t > 0.01 {
        let base = crate::motion::lerp_color(Color32::TRANSPARENT, t.header_control_hover, hover_t);
        crate::motion::lerp_color(base, t.header_active_bg, active_t)
    } else {
        Color32::TRANSPARENT
    };
    let p = ui.painter();
    if bg.a() > 0 {
        paint_squircle_filled(p, rect, 9.0, bg);
    }
    if active_t > 0.01 {
        let border_col = if t.is_dark {
            t.accent
        } else {
            t.header_active_fg
        }
        .gamma_multiply(active_t * 0.65);
        paint_squircle(
            p,
            rect,
            9.0,
            Color32::TRANSPARENT,
            Stroke::new(1.0, border_col),
        );
    }

    let icon_fg = crate::motion::lerp_color(
        crate::motion::lerp_color(t.header_fg_muted, t.header_fg, hover_t),
        t.header_active_fg,
        active_t,
    );
    let icon_rect = egui::Rect::from_center_size(rect.center(), Vec2::splat(15.0));
    paint_icon(
        p,
        icon_rect,
        overflow_chevron_icon(app.session.prefs.toolbar_position),
        icon_fg,
    );
    if active_inside {
        let dot_center = egui::pos2(rect.right() - 5.0, rect.top() + 5.0);
        paint_aa_disc(p, dot_center, 2.8, t.accent);
    }

    app.view.toolbar_overflow_popover_anchor = Some(rect);
    let tip = if hidden_count == 0 {
        "Customize Toolbar — choose which tools stay visible or move to the overflow menu"
            .to_string()
    } else if hidden_count == 1 {
        "More Tools & Customize Toolbar (1 hidden tool)".to_string()
    } else {
        format!("More Tools & Customize Toolbar ({hidden_count} hidden tools)")
    };
    let clicked = resp
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tip)
        .clicked();
    if clicked {
        crate::canvas::commit_pending_text(app);
        app.view.smoothing_popover_open = false;
        app.view.snap_popover_open = false;
        app.view.elements_popover_open = false;
        if hidden_count == 0 {
            app.view.toolbar_overflow_popover_open = false;
            crate::modal::open(app, crate::modal::ActiveModal::CustomizeToolbar);
        } else {
            app.view.toolbar_overflow_popover_open = !app.view.toolbar_overflow_popover_open;
        }
    }
}

fn draw_tool_section(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    ui.spacing_mut().item_spacing.x = ZONE_ITEM_SPACING;
    draw_primary_tool_switch(app, ui, None, "toolbar_primary_tool_switch", t);
    let accessories = visible_accessories(&app.session.prefs);
    if !accessories.is_empty() {
        hairline_divider(ui, t);
        for tool in accessories {
            draw_accessory_button(app, ui, tool, t);
        }
    }
    draw_toolbar_overflow_button(app, ui, false, t);
}

const CONTEXT_TRAY_OUTER_MARGIN: f32 = 12.0;
const CONTEXT_TRAY_INNER_MARGIN_X: f32 = 12.0;
const CONTEXT_TRAY_INNER_MARGIN_Y: f32 = 8.0;
const CONTEXT_TRAY_ROW_GAP: f32 = 5.0;
const CONTEXT_TRAY_MIN_CANVAS_WIDTH: f32 = 184.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BreakTier {
    /// Preferred break point at a hairline section divider (`|`, omitted if a row breaks here).
    Divider,
    /// Logical group boundary without a visible divider.
    Group,
    /// Individual control boundary inside a group.
    Inner,
    /// Tightly cohesive cluster (e.g. color dots); split only when narrower than the cluster.
    Cohesive,
}

impl BreakTier {
    const fn penalty(self) -> f32 {
        match self {
            Self::Divider => 0.0,
            Self::Group => 350.0,
            Self::Inner => 2_500.0,
            Self::Cohesive => 62_500.0,
        }
    }
}

type DockDrawFn<'a> = Box<dyn FnOnce(&mut PaperCraftApp, &mut egui::Ui, &Tokens) + 'a>;

struct DockEntry<'a> {
    width: f32,
    break_before: BreakTier,
    has_divider_before: bool,
    draw: DockDrawFn<'a>,
}

struct DockFlow<'a> {
    entries: Vec<DockEntry<'a>>,
    max_content_w: f32,
    pending_divider: bool,
    pending_group: bool,
}

impl<'a> DockFlow<'a> {
    fn new(max_content_w: f32) -> Self {
        Self {
            entries: Vec::new(),
            max_content_w: max_content_w.max(120.0),
            pending_divider: false,
            pending_group: false,
        }
    }

    fn divider(&mut self) {
        if !self.entries.is_empty() {
            self.pending_divider = true;
        }
    }

    fn group(&mut self) {
        if !self.entries.is_empty() && !self.pending_divider {
            self.pending_group = true;
        }
    }

    fn push(
        &mut self,
        width: f32,
        draw: impl FnOnce(&mut PaperCraftApp, &mut egui::Ui, &Tokens) + 'a,
    ) {
        self.push_with_tier(width, BreakTier::Inner, draw);
    }

    fn push_cohesive(
        &mut self,
        width: f32,
        draw: impl FnOnce(&mut PaperCraftApp, &mut egui::Ui, &Tokens) + 'a,
    ) {
        self.push_with_tier(width, BreakTier::Cohesive, draw);
    }

    fn push_with_tier(
        &mut self,
        width: f32,
        default_tier: BreakTier,
        draw: impl FnOnce(&mut PaperCraftApp, &mut egui::Ui, &Tokens) + 'a,
    ) {
        let has_divider_before = self.pending_divider && !self.entries.is_empty();
        let break_before = if has_divider_before {
            BreakTier::Divider
        } else if self.pending_group && !self.entries.is_empty() {
            BreakTier::Group
        } else {
            default_tier
        };
        self.pending_divider = false;
        self.pending_group = false;
        self.entries.push(DockEntry {
            width: if width.is_finite() {
                width.max(0.0)
            } else {
                0.0
            },
            break_before,
            has_divider_before,
            draw: Box::new(draw),
        });
    }
}

#[derive(Clone, Debug, PartialEq)]
struct PlannedDockRow {
    start: usize,
    end: usize,
    width: f32,
}

#[derive(Clone, Copy, Debug)]
struct DockSpec {
    width: f32,
    break_before: BreakTier,
    has_divider_before: bool,
}

fn plan_dock_rows(
    specs: &[DockSpec],
    max_w: f32,
    spacing_x: f32,
    divider_extra: f32,
) -> Vec<PlannedDockRow> {
    let n = specs.len();
    if n == 0 {
        return Vec::new();
    }

    let mut prefix_w = Vec::with_capacity(n + 1);
    let mut prefix_div = Vec::with_capacity(n + 1);
    prefix_w.push(0.0_f32);
    prefix_div.push(0usize);
    for spec in specs {
        let prev_w = prefix_w.last().copied().unwrap_or(0.0);
        let prev_d = prefix_div.last().copied().unwrap_or(0);
        prefix_w.push(prev_w + spec.width.max(0.0));
        prefix_div.push(prev_d + usize::from(spec.has_divider_before));
    }

    let row_width = |i: usize, j: usize| -> f32 {
        let items_w = prefix_w[j] - prefix_w[i];
        let gaps = (j - i).saturating_sub(1) as f32 * spacing_x;
        let divs = (prefix_div[j] - prefix_div[i + 1]) as f32 * divider_extra;
        items_w + gaps + divs
    };

    let total_w = row_width(0, n);
    if total_w <= max_w + 0.01 {
        return vec![PlannedDockRow {
            start: 0,
            end: n,
            width: total_w,
        }];
    }

    let mut greedy_rows = Vec::new();
    let mut start = 0usize;
    while start < n {
        let mut end = start + 1;
        while end < n && row_width(start, end + 1) <= max_w + 0.01 {
            end += 1;
        }
        greedy_rows.push(PlannedDockRow {
            start,
            end,
            width: row_width(start, end),
        });
        start = end;
    }

    let min_rows = greedy_rows.len();
    if min_rows <= 1 {
        return greedy_rows;
    }

    let avg_lost_per_break = spacing_x + 0.5 * divider_extra;
    let est_total = (total_w - (min_rows - 1) as f32 * avg_lost_per_break).max(1.0);
    let target_w = (est_total / min_rows as f32).clamp(1.0, max_w.max(1.0));

    let stride = n + 1;
    let mut dp = vec![f32::INFINITY; (min_rows + 1) * stride];
    let mut prev = vec![None::<usize>; (min_rows + 1) * stride];
    dp[0] = 0.0;

    for r in 1..=min_rows {
        for j in r..=n {
            let mut best_cost = f32::INFINITY;
            let mut best_i = None;
            for i in (r - 1)..j {
                let prev_cost = dp[(r - 1) * stride + i];
                if !prev_cost.is_finite() {
                    continue;
                }
                let w = row_width(i, j);
                if j > i + 1 && w > max_w + 0.01 {
                    continue;
                }
                let dev = w - target_w;
                let penalty = if i > 0 {
                    specs[i].break_before.penalty()
                } else {
                    0.0
                };
                let cost = prev_cost + dev * dev + penalty;
                if cost < best_cost {
                    best_cost = cost;
                    best_i = Some(i);
                }
            }
            dp[r * stride + j] = best_cost;
            prev[r * stride + j] = best_i;
        }
    }

    if !dp[min_rows * stride + n].is_finite() {
        return greedy_rows;
    }

    let mut out = Vec::with_capacity(min_rows);
    let mut cur = n;
    for r in (1..=min_rows).rev() {
        let Some(split) = prev[r * stride + cur] else {
            return greedy_rows;
        };
        out.push(PlannedDockRow {
            start: split,
            end: cur,
            width: row_width(split, cur),
        });
        cur = split;
    }
    if cur != 0 {
        return greedy_rows;
    }
    out.reverse();
    out
}

struct DockRowStyle {
    container_width: f32,
    row_height: f32,
    row_gap: f32,
    divider_color: Color32,
}

fn plan_flow_rows(flow: &DockFlow<'_>) -> Vec<PlannedDockRow> {
    let specs: Vec<DockSpec> = flow
        .entries
        .iter()
        .map(|e| DockSpec {
            width: e.width,
            break_before: e.break_before,
            has_divider_before: e.has_divider_before,
        })
        .collect();
    let divider_extra = DIVIDER_WIDTH + ZONE_ITEM_SPACING;
    plan_dock_rows(&specs, flow.max_content_w, ZONE_ITEM_SPACING, divider_extra)
}

fn draw_centered_row_box(
    ui: &mut egui::Ui,
    container_width: f32,
    content_width: f32,
    row_height: f32,
    add_contents: impl FnOnce(&mut egui::Ui),
) {
    let (row_rect, _) =
        ui.allocate_exact_size(Vec2::new(container_width, row_height), Sense::hover());
    let row_left = (row_rect.center().x - content_width * 0.5).max(row_rect.left());
    let child_rect = egui::Rect::from_min_max(
        egui::pos2(row_left, row_rect.top()),
        egui::pos2(row_rect.right(), row_rect.bottom()),
    );
    let mut row_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(child_rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    row_ui.spacing_mut().item_spacing = Vec2::new(ZONE_ITEM_SPACING, 0.0);
    add_contents(&mut row_ui);
}

fn render_dock_rows(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    flow: DockFlow<'_>,
    rows: &[PlannedDockRow],
    style: DockRowStyle,
    t: &Tokens,
) {
    let mut entries: Vec<Option<DockEntry<'_>>> = flow.entries.into_iter().map(Some).collect();
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(ZONE_ITEM_SPACING, style.row_gap);
        for row in rows {
            draw_centered_row_box(
                ui,
                style.container_width,
                row.width,
                style.row_height,
                |row_ui| {
                    for idx in row.start..row.end {
                        let Some(entry) = entries.get_mut(idx).and_then(Option::take) else {
                            continue;
                        };
                        if idx > row.start && entry.has_divider_before {
                            hairline_divider_with_color(
                                row_ui,
                                style.row_height,
                                style.divider_color,
                            );
                        }
                        (entry.draw)(app, row_ui, t);
                    }
                },
            );
        }
    });
}

const SHAPE_KIND_ITEMS: [(ShapeKind, Icon); 6] = [
    (ShapeKind::Line, Icon::LineShape),
    (ShapeKind::Rectangle, Icon::RectangleShape),
    (ShapeKind::Ellipse, Icon::EllipseShape),
    (ShapeKind::Triangle, Icon::TriangleShape),
    (ShapeKind::Arrow, Icon::ArrowShape),
    (ShapeKind::Polygon, Icon::PolygonShape),
];

fn draw_shape_kind_switch(
    ui: &mut egui::Ui,
    id_salt: impl egui::AsIdSalt,
    active: Option<ShapeKind>,
    tooltip_suffix: &str,
    icons_only: bool,
    t: &Tokens,
) -> Option<ShapeKind> {
    let tooltips: Vec<String> = SHAPE_KIND_ITEMS
        .iter()
        .map(|(kind, _)| format!("{}{tooltip_suffix}", kind.label()))
        .collect();
    let options: Vec<SwitchOption<'_>> = SHAPE_KIND_ITEMS
        .iter()
        .enumerate()
        .map(|(idx, (kind, icon))| {
            SwitchOption::new(
                Some(*icon),
                (!icons_only).then_some(kind.label()),
                &tooltips[idx],
                true,
            )
        })
        .collect();
    let active_idx = active.and_then(|cur| SHAPE_KIND_ITEMS.iter().position(|(k, _)| *k == cur));
    let (clicked, _) = segmented_switch(
        ui,
        id_salt,
        &options,
        active_idx,
        SwitchLayout::TrayCompact,
        t,
    );
    clicked.and_then(|idx| SHAPE_KIND_ITEMS.get(idx).map(|(kind, _)| *kind))
}

fn push_shape_kind_controls<'a>(
    flow: &mut DockFlow<'a>,
    ui: &egui::Ui,
    id_salt: impl egui::AsIdSalt + Clone + 'a,
    active: Option<ShapeKind>,
    tooltip_suffix: &'a str,
    on_select: impl Fn(&mut PaperCraftApp, ShapeKind) + Clone + 'a,
) {
    let tooltips: Vec<String> = SHAPE_KIND_ITEMS
        .iter()
        .map(|(kind, _)| format!("{}{tooltip_suffix}", kind.label()))
        .collect();
    let labeled_options: Vec<SwitchOption<'_>> = SHAPE_KIND_ITEMS
        .iter()
        .enumerate()
        .map(|(idx, (kind, icon))| {
            SwitchOption::new(Some(*icon), Some(kind.label()), &tooltips[idx], true)
        })
        .collect();
    let switch_w = segmented_switch_width(ui, &labeled_options, SwitchLayout::TrayCompact);
    if switch_w <= flow.max_content_w && flow.max_content_w >= 320.0 {
        flow.push(switch_w, move |app, ui, t| {
            if let Some(kind) =
                draw_shape_kind_switch(ui, id_salt, active, tooltip_suffix, false, t)
            {
                on_select(app, kind);
                ui.ctx().request_repaint();
            }
        });
        return;
    }

    let icon_options: Vec<SwitchOption<'_>> = SHAPE_KIND_ITEMS
        .iter()
        .enumerate()
        .map(|(idx, (_, icon))| SwitchOption::new(Some(*icon), None, &tooltips[idx], true))
        .collect();
    let compact_switch_w = segmented_switch_width(ui, &icon_options, SwitchLayout::TrayCompact);
    if compact_switch_w <= flow.max_content_w {
        flow.push(compact_switch_w, move |app, ui, t| {
            if let Some(kind) = draw_shape_kind_switch(ui, id_salt, active, tooltip_suffix, true, t)
            {
                on_select(app, kind);
                ui.ctx().request_repaint();
            }
        });
    } else {
        for (idx, (kind, icon)) in SHAPE_KIND_ITEMS.iter().copied().enumerate() {
            let btn_w = CONTEXT_TRAY_ROW_HEIGHT;
            let tip = tooltips[idx].clone();
            let cb = on_select.clone();
            flow.push(btn_w, move |app, ui, t| {
                if tray_icon_button(ui, icon, None, active == Some(kind), true, t)
                    .on_hover_text(tip)
                    .clicked()
                {
                    cb(app, kind);
                    ui.ctx().request_repaint();
                }
            });
        }
    }
}

fn push_shape_quick_bar<'a>(app: &PaperCraftApp, ui: &egui::Ui, flow: &mut DockFlow<'a>) {
    let active_kind = app.view.selected_shape_kind;
    let live_kind = Rc::new(Cell::new(active_kind));
    let live_kind_cb = Rc::clone(&live_kind);
    push_shape_kind_controls(
        flow,
        ui,
        "toolbar_shape_insert_kind_switch",
        Some(active_kind),
        " — drag across the page to draw",
        move |app, kind| {
            live_kind_cb.set(kind);
            app.view.selected_shape_kind = kind;
            app.view.shape_drag_start = None;
            app.view.shape_drag_end = None;
            app.view.shape_drag_touch_id = None;
        },
    );

    let initial_angle = normalized_degrees(app.view.shape_angle_degrees);
    flow.push(RULER_ANGLE_CONTROL_WIDTH, move |app, ui, _t| {
        let mut angle_degrees = initial_angle;
        let angle = ui.add_sized(
            Vec2::new(RULER_ANGLE_CONTROL_WIDTH, CONTEXT_TRAY_ROW_HEIGHT),
            egui::DragValue::new(&mut angle_degrees)
                .range(-180.0..=180.0)
                .fixed_decimals(0)
                .suffix("°")
                .speed(1.0),
        );
        if angle.changed() {
            app.view.shape_angle_degrees = normalized_degrees(angle_degrees);
            ui.ctx().request_repaint();
        }
        angle.on_hover_text(
            "Shape angle in degrees — double-click to type a value or drag to adjust",
        );
    });

    flow.push(SHAPE_CURVE_CONTROL_WIDTH, move |app, ui, _t| {
        let curve_enabled = matches!(
            live_kind.get(),
            ShapeKind::Rectangle | ShapeKind::Triangle | ShapeKind::Polygon
        );
        let curve = ui.add_enabled_ui(curve_enabled, |ui| {
            ui.add_sized(
                Vec2::new(SHAPE_CURVE_CONTROL_WIDTH, CONTEXT_TRAY_ROW_HEIGHT),
                egui::DragValue::new(&mut app.view.shape_curve)
                    .range(0.0..=128.0)
                    .fixed_decimals(0)
                    .prefix("Curve ")
                    .suffix(" pt")
                    .speed(1.0),
            )
        });
        curve.response.on_hover_text(
            "Curve in page points — rounds rectangle, triangle, and polygon corners. Set 0 for sharp corners.",
        );
    });

    flow.divider();
    push_shape_line_style_controls(flow, Some(app.view.shape_line_style), |app, style| {
        app.view.shape_line_style = style;
    });
}

fn paint_line_style_glyph(
    ui: &egui::Ui,
    rect: egui::Rect,
    style: ShapeLineStyle,
    select_t: f32,
    t: &Tokens,
) {
    if !ui.is_rect_visible(rect) {
        return;
    }
    let stroke_c = crate::motion::lerp_color(t.text_muted, t.accent, select_t);
    let y = rect.center().y;
    let x0 = rect.left() + 5.0;
    let x1 = rect.right() - 5.0;
    let p = ui.painter();
    match style {
        ShapeLineStyle::Solid => {
            p.line_segment(
                [egui::pos2(x0, y), egui::pos2(x1, y)],
                Stroke::new(2.0, stroke_c),
            );
        }
        ShapeLineStyle::Dashed => {
            p.line_segment(
                [egui::pos2(x0, y), egui::pos2(x0 + 6.5, y)],
                Stroke::new(2.0, stroke_c),
            );
            p.line_segment(
                [egui::pos2(x1 - 6.5, y), egui::pos2(x1, y)],
                Stroke::new(2.0, stroke_c),
            );
        }
        ShapeLineStyle::Dotted => {
            for frac in [0.0_f32, 0.5, 1.0] {
                let x = x0 + 1.8 + frac * (x1 - x0 - 3.6);
                p.circle_filled(egui::pos2(x, y), 1.55, stroke_c);
            }
        }
    }
}

fn push_shape_line_style_controls<'a>(
    flow: &mut DockFlow<'a>,
    active_line_style: Option<ShapeLineStyle>,
    on_select: impl Fn(&mut PaperCraftApp, ShapeLineStyle) + Clone + 'a,
) {
    let live_style = Rc::new(Cell::new(active_line_style));
    for (idx, &style) in ShapeLineStyle::ALL.iter().enumerate() {
        let cb = on_select.clone();
        let live = Rc::clone(&live_style);
        let tip = match style {
            ShapeLineStyle::Solid => "Solid outline",
            ShapeLineStyle::Dashed => "Dashed outline",
            ShapeLineStyle::Dotted => "Dotted outline",
        };
        let draw_fn = move |app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens| {
            let (rect, resp) = allocate_size_tile(ui);
            if resp.clicked() {
                live.set(Some(style));
                cb(app, style);
                ui.ctx().request_repaint();
            }
            let selected = live.get() == Some(style);
            let select_t = paint_size_tile_bg(ui, rect, &resp, t, selected);
            paint_line_style_glyph(ui, rect, style, select_t, t);
            let _ = resp.on_hover_text(tip);
        };
        if idx == 0 {
            flow.push(CONTEXT_TRAY_TILE_SIZE, draw_fn);
        } else {
            flow.push_cohesive(CONTEXT_TRAY_TILE_SIZE, draw_fn);
        }
    }
}

pub(crate) fn selected_targets_json(objects: &[crate::SelectedObject]) -> Vec<serde_json::Value> {
    objects
        .iter()
        .map(|object| match object {
            crate::SelectedObject::Stroke(id) => json!({ "kind": "stroke", "id": id.0 }),
            crate::SelectedObject::Shape(index) => json!({ "kind": "shape", "index": index }),
            crate::SelectedObject::Text(index) => json!({ "kind": "text", "index": index }),
            crate::SelectedObject::Image(index) => json!({ "kind": "image", "index": index }),
        })
        .collect()
}

fn set_selected_color(app: &mut PaperCraftApp, color: Color) {
    if app.view.selected_objects.len() > 1 {
        let targets = selected_targets_json(&app.view.selected_objects);
        let _ = app.session.execute(
            "selection.update",
            &json!({ "targets": targets, "color": color }),
        );
        return;
    }
    let Some(selected) = app.view.selected_object else {
        return;
    };
    let _ = match selected {
        crate::SelectedObject::Stroke(id) => app
            .session
            .execute("stroke.update", &json!({ "id": id.0, "color": color })),
        crate::SelectedObject::Shape(index) => app
            .session
            .execute("shape.update", &json!({ "index": index, "color": color })),
        crate::SelectedObject::Text(index) => app
            .session
            .execute("text.update", &json!({ "index": index, "color": color })),
        crate::SelectedObject::Image(index) => {
            if app
                .session
                .doc
                .images
                .get(index)
                .is_some_and(|im| im.is_math())
            {
                app.session
                    .execute("math.update", &json!({ "index": index, "color": color }))
            } else {
                Ok(serde_json::Value::Null)
            }
        }
    };
}

pub(crate) fn effective_shape_insert_border(app: &PaperCraftApp) -> Option<Color> {
    app.view
        .shape_border_enabled
        .then(|| {
            app.view
                .shape_border_color
                .unwrap_or_else(|| app.session.active_pen().color)
                .sanitized()
        })
        .filter(|c| c.a > 0.0)
}

pub(crate) fn effective_shape_insert_fill(app: &PaperCraftApp) -> Option<Color> {
    app.view
        .shape_fill_enabled
        .then(|| app.view.shape_fill_color.map(Color::sanitized))
        .flatten()
        .filter(|c| c.a > 0.0)
}

pub(crate) fn is_page_space_color_context(app: &PaperCraftApp) -> bool {
    if app.view.insert_space_mode {
        return true;
    }
    if app.session.active_tool != ToolKind::Select {
        return false;
    }
    app.view
        .selected_space_index
        .is_some_and(|idx| idx < app.session.doc.page_spaces.len())
}

pub(crate) fn apply_page_space_color_from_dock_with_history(
    app: &mut PaperCraftApp,
    color: Color,
    record_history: bool,
) {
    let clean = color.sanitized();
    app.view.insert_space_color_draft = clean;
    if app.view.insert_space_mode {
        return;
    }
    if let Some(idx) = app.view.selected_space_index
        && idx < app.session.doc.page_spaces.len()
    {
        let _ = app.session.execute(
            "space.setColor",
            &json!({
                "index": idx,
                "color": clean,
                "record_history": record_history,
            }),
        );
    }
}

pub(crate) fn is_sticky_note_color_context(app: &PaperCraftApp) -> bool {
    if app.view.sticky_note_insert_mode {
        return true;
    }
    if app.view.insert_space_mode {
        return false;
    }
    if app.view.text_editing && app.view.text_sticky_note_draft.is_some() {
        return true;
    }
    if app.view.text_insert_mode || app.view.text_editing || app.view.shape_insert_mode {
        return false;
    }
    if app.session.active_tool != ToolKind::Select {
        return false;
    }
    selected_sticky_note_indices(app).is_some()
}

fn selected_sticky_note_indices(app: &PaperCraftApp) -> Option<Vec<usize>> {
    if app.session.active_tool != ToolKind::Select {
        return None;
    }
    let selection: Vec<crate::SelectedObject> = if app.view.selected_objects.is_empty() {
        app.view.selected_object.into_iter().collect()
    } else {
        app.view.selected_objects.clone()
    };
    if selection.is_empty() {
        return None;
    }
    let mut indices = Vec::with_capacity(selection.len());
    for obj in selection {
        let crate::SelectedObject::Text(idx) = obj else {
            return None;
        };
        if !app
            .session
            .doc
            .texts
            .get(idx)
            .is_some_and(|item| item.is_sticky_note())
        {
            return None;
        }
        indices.push(idx);
    }
    Some(indices)
}

fn apply_sticky_note_bg_color(app: &mut PaperCraftApp, new_color: Color, record_history: bool) {
    let clean_color = new_color.sanitized();
    app.view.sticky_note_color_draft = clean_color;

    if app.view.text_editing && app.view.text_sticky_note_draft.is_some() {
        if let Some(ref mut style) = app.view.text_sticky_note_draft {
            let old_auto_ink = papercraft_doc::StickyNoteStyle::ideal_ink_color(style.color);
            style.color = clean_color;
            if same_rgba(app.view.text_color_draft, old_auto_ink) {
                app.view.text_color_draft =
                    papercraft_doc::StickyNoteStyle::ideal_ink_color(style.color);
            }
            *style = style.sanitized();
            if let Some(index) = app.view.text_edit_index {
                let next_style = style.clone();
                let next_text_color = app.view.text_color_draft;
                let _ = app.session.execute(
                    "text.update",
                    &json!({
                        "index": index,
                        "sticky_note": next_style,
                        "color": next_text_color,
                        "record_history": record_history,
                    }),
                );
            }
        }
        return;
    }

    if app.view.sticky_note_insert_mode {
        return;
    }

    let Some(indices) = selected_sticky_note_indices(app) else {
        return;
    };
    let mut rec = record_history;
    for idx in indices {
        let Some(current) = app.session.doc.texts.get(idx) else {
            continue;
        };
        let Some(mut style) = current.sticky_note.clone() else {
            continue;
        };
        let old_auto_ink = papercraft_doc::StickyNoteStyle::ideal_ink_color(style.color);
        style.color = clean_color;
        let next_color = same_rgba(current.color, old_auto_ink)
            .then(|| papercraft_doc::StickyNoteStyle::ideal_ink_color(style.color));
        style = style.sanitized();
        let mut params = json!({
            "index": idx,
            "sticky_note": style,
            "record_history": rec,
        });
        if let Some(tc) = next_color {
            params["color"] = json!(tc);
        }
        let _ = app.session.execute("text.update", &params);
        rec = false;
    }
}

pub(crate) fn apply_sticky_note_color_from_dock_with_history(
    app: &mut PaperCraftApp,
    color: Color,
    record_history: bool,
) {
    let clean = color.sanitized();
    match app.view.sticky_note_color_target {
        crate::StickyNoteColorTarget::Note => {
            apply_sticky_note_bg_color(app, clean, record_history);
        }
        crate::StickyNoteColorTarget::Text => {
            if app.view.text_editing && app.view.text_sticky_note_draft.is_some() {
                apply_draft_text_color(app, clean);
            } else if let Some(indices) = selected_sticky_note_indices(app) {
                let mut rec = record_history;
                for idx in indices {
                    let _ = app.session.execute(
                        "text.update",
                        &json!({
                            "index": idx,
                            "color": clean,
                            "record_history": rec,
                        }),
                    );
                    rec = false;
                }
            }
        }
    }
}

pub(crate) fn is_shape_color_context(app: &PaperCraftApp) -> bool {
    if app.view.text_insert_mode
        || app.view.text_editing
        || app.view.sticky_note_insert_mode
        || app.view.insert_space_mode
    {
        return false;
    }
    if app.view.shape_insert_mode {
        return true;
    }
    if app.session.active_tool != ToolKind::Select {
        return false;
    }
    let has_selection = !app.view.selected_objects.is_empty() || app.view.selected_object.is_some();
    if !has_selection {
        return false;
    }
    if app.view.selected_objects.is_empty() {
        matches!(
            app.view.selected_object,
            Some(crate::SelectedObject::Shape(_))
        )
    } else {
        app.view
            .selected_objects
            .iter()
            .all(|object| matches!(object, crate::SelectedObject::Shape(_)))
    }
}

pub(crate) fn apply_shape_color_from_dock(app: &mut PaperCraftApp, color: Option<Color>) {
    apply_shape_color_from_dock_with_history(app, color, true);
}

pub(crate) fn apply_shape_color_from_dock_with_history(
    app: &mut PaperCraftApp,
    color: Option<Color>,
    record_history: bool,
) {
    let target_channel = app.view.shape_color_target;
    if app.view.shape_insert_mode {
        match (target_channel, color) {
            (crate::ShapeColorTarget::Border, Some(c)) => {
                let clean = c.sanitized();
                app.view.shape_border_enabled = clean.a > 0.0;
                app.view.shape_border_color = Some(clean);
            }
            (crate::ShapeColorTarget::Border, None) => {
                app.view.shape_border_enabled = false;
            }
            (crate::ShapeColorTarget::Fill, Some(c)) => {
                let clean = c.sanitized();
                app.view.shape_fill_enabled = clean.a > 0.0;
                app.view.shape_fill_color = Some(clean);
            }
            (crate::ShapeColorTarget::Fill, None) => {
                app.view.shape_fill_enabled = false;
            }
        }
        return;
    }
    if app.session.active_tool != ToolKind::Select {
        return;
    }
    let selection: Vec<crate::SelectedObject> = if app.view.selected_objects.is_empty() {
        app.view.selected_object.into_iter().collect()
    } else {
        app.view.selected_objects.clone()
    };
    if selection.is_empty()
        || !selection
            .iter()
            .all(|object| matches!(object, crate::SelectedObject::Shape(_)))
    {
        return;
    }
    let default_hl_alpha = app
        .session
        .pen(PenKind::Highlighter)
        .opacity
        .clamp(0.05, 1.0);
    if selection.len() > 1 {
        let all_hl_shapes = selection.iter().all(|object| {
            matches!(
                object,
                crate::SelectedObject::Shape(idx)
                    if app.session.doc.shapes.get(*idx).is_some_and(|s| s.is_highlighter)
            )
        });
        let targets = selected_targets_json(&selection);
        let params = match (target_channel, color) {
            (crate::ShapeColorTarget::Border, Some(c)) => {
                let mut clean = c.sanitized();
                if all_hl_shapes && clean.a >= 0.99 {
                    clean.a = default_hl_alpha;
                }
                json!({ "targets": targets, "color": clean, "record_history": record_history })
            }
            (crate::ShapeColorTarget::Border, None) => {
                json!({ "targets": targets, "color": Color::TRANSPARENT, "record_history": record_history })
            }
            (crate::ShapeColorTarget::Fill, Some(c)) => {
                let mut clean = c.sanitized();
                if all_hl_shapes && clean.a >= 0.99 {
                    clean.a = default_hl_alpha;
                }
                if clean.a > 0.0 {
                    json!({ "targets": targets, "fill_color": clean, "record_history": record_history })
                } else {
                    json!({ "targets": targets, "clear_fill": true, "record_history": record_history })
                }
            }
            (crate::ShapeColorTarget::Fill, None) => {
                json!({ "targets": targets, "clear_fill": true, "record_history": record_history })
            }
        };
        let _ = app.session.execute("selection.update", &params);
        return;
    }
    let Some(crate::SelectedObject::Shape(index)) = selection.first().copied() else {
        return;
    };
    let hl_alpha = app
        .session
        .doc
        .shapes
        .get(index)
        .filter(|s| s.is_highlighter)
        .map(|s| {
            if s.color.a > 0.0 && s.color.a < 0.99 {
                s.color.a
            } else {
                default_hl_alpha
            }
        });
    let params = match (target_channel, color) {
        (crate::ShapeColorTarget::Border, Some(c)) => {
            let mut clean = c.sanitized();
            if let Some(a) = hl_alpha
                && clean.a >= 0.99
            {
                clean.a = a;
            }
            json!({ "index": index, "color": clean, "record_history": record_history })
        }
        (crate::ShapeColorTarget::Border, None) => {
            json!({ "index": index, "color": Color::TRANSPARENT, "record_history": record_history })
        }
        (crate::ShapeColorTarget::Fill, Some(c)) => {
            let mut clean = c.sanitized();
            if let Some(a) = hl_alpha
                && clean.a >= 0.99
            {
                clean.a = a;
            }
            if clean.a > 0.0 {
                json!({ "index": index, "fill_color": clean, "record_history": record_history })
            } else {
                json!({ "index": index, "clear_fill": true, "record_history": record_history })
            }
        }
        (crate::ShapeColorTarget::Fill, None) => {
            json!({ "index": index, "clear_fill": true, "record_history": record_history })
        }
    };
    let _ = app.session.execute("shape.update", &params);
}

fn drag_value_should_record_history(ctx: &egui::Context, resp: &egui::Response) -> bool {
    let key = resp.id.with("hist_recorded");
    let already_recorded = ctx.data(|d| d.get_temp::<bool>(key).unwrap_or(false));
    if !resp.dragged() {
        if already_recorded {
            ctx.data_mut(|d| d.remove::<bool>(key));
        }
        if !resp.changed() || (resp.drag_stopped() && already_recorded) {
            return false;
        }
        return true;
    }
    if !resp.changed() {
        return false;
    }
    if !already_recorded {
        ctx.data_mut(|d| d.insert_temp(key, true));
    }
    !already_recorded
}

#[derive(Clone, Copy)]
enum PaletteApplyAction {
    Pen(PenKind),
    Shape,
    StickyNote,
    PageSpace,
    Selection,
    TextDraft,
}

struct PaletteDockSpec {
    color: Option<Color>,
    color_is_common: bool,
    target: PaletteTarget,
    picker_kind: PenKind,
    include_contrast_tip: bool,
    apply_auto_contrast: bool,
    picker_tooltip: &'static str,
    action: PaletteApplyAction,
    shape_channels: Option<ShapeChannelInfo>,
    sticky_channels: Option<StickyNoteChannelInfo>,
}

struct ColorDockLayout {
    cols: usize,
    cell_size: Vec2,
    color_inner_w: f32,
    inner_w: f32,
    body_h: f32,
    frame_w: f32,
    frame_h: f32,
}

struct ColorDockLayoutArgs {
    swatch_count: usize,
    has_wildcard: bool,
    has_palette_btn: bool,
    has_shape_channels: bool,
    has_sticky_channels: bool,
    has_preset_toggle: bool,
    preset_ext_w: f32,
    max_frame_h: f32,
    max_cols_limit: usize,
}

fn plan_color_dock_layout(args: ColorDockLayoutArgs) -> ColorDockLayout {
    let has_channel_switch = args.has_shape_channels || args.has_sticky_channels;
    let shape_block_h = if has_channel_switch {
        COLOR_DOCK_SHAPE_SWITCH_H + COLOR_DOCK_ITEM_GAP + COLOR_DOCK_DIVIDER_H + COLOR_DOCK_ITEM_GAP
    } else {
        0.0
    };
    let special_row_h = if args.has_shape_channels {
        COLOR_DOCK_SHAPE_SPECIAL_SIZE.y
    } else {
        COLOR_DOCK_WILDCARD_SIZE.y
    };
    let wildcard_block_h = if args.has_wildcard {
        special_row_h + COLOR_DOCK_ITEM_GAP + COLOR_DOCK_DIVIDER_H + COLOR_DOCK_ITEM_GAP
    } else {
        0.0
    };
    let palette_block_h = if args.has_palette_btn {
        2.0 + COLOR_DOCK_ITEM_GAP + COLOR_DOCK_PALETTE_BTN_SIZE
    } else {
        0.0
    };
    let preset_toggle_block_h = if args.has_preset_toggle {
        COLOR_DOCK_ITEM_GAP
            + COLOR_DOCK_DIVIDER_H
            + COLOR_DOCK_ITEM_GAP
            + COLOR_DOCK_PALETTE_BTN_SIZE
    } else {
        0.0
    };
    let stroke_pad = COLOR_DOCK_BORDER_WIDTH * 2.0;
    let top_chrome_h = stroke_pad
        + COLOR_DOCK_INNER_MARGIN_Y * 2.0
        + COLOR_DOCK_GRIP_SIZE.y
        + COLOR_DOCK_ITEM_GAP
        + COLOR_DOCK_DIVIDER_H
        + COLOR_DOCK_ITEM_GAP;
    let overhead_h =
        top_chrome_h + shape_block_h + wildcard_block_h + palette_block_h + preset_toggle_block_h;
    let swatch_h = if args.has_shape_channels {
        COLOR_DOCK_SHAPE_SWATCH_SIZE.y
    } else {
        COLOR_DOCK_SWATCH_SIZE.y
    };
    let avail_swatch_h = (args.max_frame_h - overhead_h).max(swatch_h);
    let max_rows = ((avail_swatch_h + COLOR_DOCK_ITEM_GAP) / (swatch_h + COLOR_DOCK_ITEM_GAP))
        .floor()
        .max(1.0) as usize;
    let min_cols = if args.has_shape_channels { 2 } else { 1 };
    let max_cols = args.max_cols_limit.max(min_cols).min(4);
    let cols = if args.swatch_count <= max_rows && min_cols == 1 {
        1
    } else {
        args.swatch_count
            .div_ceil(max_rows)
            .clamp(min_cols, max_cols)
    };
    let rows = if args.swatch_count == 0 {
        0
    } else {
        args.swatch_count.div_ceil(cols)
    };
    let cell_size = if cols == 1 {
        COLOR_DOCK_SWATCH_SIZE
    } else if args.has_shape_channels && cols == 2 {
        COLOR_DOCK_SHAPE_SWATCH_SIZE
    } else {
        COLOR_DOCK_GRID_CELL_SIZE
    };
    let grid_w = if cols == 1 {
        COLOR_DOCK_SWATCH_SIZE.x
    } else {
        cols as f32 * cell_size.x + (cols - 1) as f32 * COLOR_DOCK_ITEM_GAP
    };
    let grid_h = if rows == 0 {
        0.0
    } else {
        rows as f32 * cell_size.y + (rows - 1) as f32 * COLOR_DOCK_ITEM_GAP
    };
    let has_channel_switch = args.has_shape_channels || args.has_sticky_channels;
    let color_inner_w = grid_w
        .max(COLOR_DOCK_GRIP_SIZE.x)
        .max(if has_channel_switch {
            COLOR_DOCK_SHAPE_SWITCH_W
        } else {
            0.0
        })
        .max(if args.has_wildcard {
            if args.has_shape_channels {
                COLOR_DOCK_SHAPE_SPECIAL_SIZE.x * 2.0 + COLOR_DOCK_ITEM_GAP
            } else {
                COLOR_DOCK_WILDCARD_SIZE.x
            }
        } else {
            0.0
        })
        .max(if args.has_palette_btn || args.has_preset_toggle {
            COLOR_DOCK_PALETTE_BTN_SIZE
        } else {
            0.0
        });
    let preset_ext_w = if args.preset_ext_w.is_finite() && args.preset_ext_w > 0.0 {
        args.preset_ext_w
    } else {
        0.0
    };
    let inner_w = color_inner_w + preset_ext_w;
    let body_h =
        shape_block_h + wildcard_block_h + grid_h + palette_block_h + preset_toggle_block_h;
    ColorDockLayout {
        cols,
        cell_size,
        color_inner_w,
        inner_w,
        body_h,
        frame_w: inner_w + COLOR_DOCK_INNER_MARGIN_X * 2.0 + stroke_pad,
        frame_h: top_chrome_h + body_h,
    }
}

fn summarize_channel_preview(mut iter: impl Iterator<Item = Option<Color>>) -> ChannelPreview {
    let Some(first) = iter.next() else {
        return ChannelPreview::None;
    };
    let first_col = first.map(Color::sanitized).filter(|c| c.a > 0.0);
    for next in iter {
        let next_col = next.map(Color::sanitized).filter(|c| c.a > 0.0);
        match (first_col, next_col) {
            (None, None) => {}
            (Some(a), Some(b)) if same_rgba(a, b) => {}
            _ => return ChannelPreview::Mixed,
        }
    }
    match first_col {
        Some(c) => ChannelPreview::Color(c),
        None => ChannelPreview::None,
    }
}

fn active_channel_color(info: ShapeChannelInfo) -> (Option<Color>, bool) {
    let preview = match info.active_target {
        crate::ShapeColorTarget::Border => info.border,
        crate::ShapeColorTarget::Fill => info.fill,
    };
    match preview {
        ChannelPreview::Color(c) => (Some(c), true),
        ChannelPreview::None => (None, true),
        ChannelPreview::Mixed => (None, false),
    }
}

fn color_dock_mode(app: &PaperCraftApp) -> Option<ColorDockMode> {
    if app.session.is_read_only() {
        return (app.session.active_tool == ToolKind::LaserPointer)
            .then_some(ColorDockMode::LaserPointer);
    }
    if app.view.insert_space_mode {
        return Some(ColorDockMode::PageSpace {
            color: ChannelPreview::Color(app.view.insert_space_color_draft.sanitized()),
        });
    }
    if app.session.active_tool == ToolKind::Select
        && let Some(sel_idx) = app.view.selected_space_index
        && let Some(band) = app.session.doc.page_spaces.get(sel_idx)
    {
        return Some(ColorDockMode::PageSpace {
            color: ChannelPreview::Color(band.color.sanitized()),
        });
    }
    if app.view.sticky_note_insert_mode {
        let note = ChannelPreview::Color(app.view.sticky_note_color_draft.sanitized());
        let text = ChannelPreview::Color(papercraft_doc::StickyNoteStyle::ideal_ink_color(
            app.view.sticky_note_color_draft,
        ));
        return Some(ColorDockMode::StickyNote { note, text });
    }
    if app.view.text_editing
        && let Some(ref sticky) = app.view.text_sticky_note_draft
    {
        let (_, range_start, range_end) = draft_text_range(app);
        let snapshot = draft_text_snapshot(app);
        let effective_text = snapshot.effective_color_across(range_start, range_end);
        let text = match effective_text {
            Some(c) => ChannelPreview::Color(c.sanitized()),
            None => ChannelPreview::Mixed,
        };
        return Some(ColorDockMode::StickyNote {
            note: ChannelPreview::Color(sticky.color.sanitized()),
            text,
        });
    }
    if app.view.text_insert_mode || app.view.text_editing {
        return Some(ColorDockMode::TextInsert);
    }
    if app.view.shape_insert_mode {
        let border =
            effective_shape_insert_border(app).map_or(ChannelPreview::None, ChannelPreview::Color);
        let fill =
            effective_shape_insert_fill(app).map_or(ChannelPreview::None, ChannelPreview::Color);
        return Some(ColorDockMode::ShapeInsert { border, fill });
    }
    if let Some(indices) = selected_sticky_note_indices(app) {
        let note = summarize_channel_preview(indices.iter().filter_map(|&idx| {
            app.session
                .doc
                .texts
                .get(idx)
                .and_then(|item| item.sticky_note.as_ref().map(|s| Some(s.color)))
        }));
        let text = summarize_channel_preview(indices.iter().filter_map(|&idx| {
            app.session.doc.texts.get(idx).map(|item| {
                let clean = item.as_ref().sanitized();
                clean.effective_color_across(0, clean.text.len())
            })
        }));
        return Some(ColorDockMode::StickyNote { note, text });
    }
    if app.session.active_tool == ToolKind::Select
        && (!app.view.selected_objects.is_empty() || app.view.selected_object.is_some())
    {
        let selection: Vec<crate::SelectedObject> = if app.view.selected_objects.is_empty() {
            app.view.selected_object.into_iter().collect()
        } else {
            app.view.selected_objects.clone()
        };
        if selection.len() > 1 {
            if selection
                .iter()
                .all(|object| matches!(object, crate::SelectedObject::Shape(_)))
            {
                let shapes: Vec<&papercraft_doc::GeometricShape> = selection
                    .iter()
                    .filter_map(|object| match object {
                        crate::SelectedObject::Shape(idx) => {
                            app.session.doc.shapes.get(*idx).map(|s| s.as_ref())
                        }
                        _ => None,
                    })
                    .collect();
                if shapes.is_empty() {
                    return None;
                }
                let border = summarize_channel_preview(
                    shapes
                        .iter()
                        .map(|s| (s.color.a > 0.0).then_some(s.color.sanitized())),
                );
                let fill = summarize_channel_preview(
                    shapes
                        .iter()
                        .map(|s| s.fill_color.map(Color::sanitized).filter(|fc| fc.a > 0.0)),
                );
                let info = ShapeChannelInfo {
                    active_target: app.view.shape_color_target,
                    border,
                    fill,
                };
                let (color, color_is_common) = active_channel_color(info);
                let all_hl_shapes = shapes.iter().all(|s| s.is_highlighter);
                let (target, picker_kind) = if all_hl_shapes {
                    (PaletteTarget::Highlighter, PenKind::Highlighter)
                } else {
                    (PaletteTarget::Ink, PenKind::FountainPen)
                };
                return Some(ColorDockMode::Selection {
                    color,
                    color_is_common,
                    target,
                    picker_kind,
                    shape_channels: Some(info),
                });
            }
            let all_highlighters = selection.iter().all(|object| match object {
                crate::SelectedObject::Stroke(id) => app
                    .session
                    .doc
                    .strokes
                    .iter()
                    .find(|stroke| stroke.id == *id)
                    .is_some_and(|stroke| stroke.pen.kind == PenKind::Highlighter),
                crate::SelectedObject::Shape(idx) => app
                    .session
                    .doc
                    .shapes
                    .get(*idx)
                    .is_some_and(|shape| shape.is_highlighter),
                _ => false,
            });
            let picker_kind = if all_highlighters {
                PenKind::Highlighter
            } else {
                PenKind::FountainPen
            };
            let first_color = selection
                .iter()
                .find_map(|object| selected_object_color(app, *object))?;
            let color_is_common = selection.iter().all(|object| {
                selected_object_color(app, *object)
                    .is_some_and(|color| same_rgba(color, first_color))
            });
            return Some(ColorDockMode::Selection {
                color: Some(first_color),
                color_is_common,
                target: PaletteTarget::for_pen(picker_kind),
                picker_kind,
                shape_channels: None,
            });
        }
        return match selection.first().copied()? {
            crate::SelectedObject::Stroke(id) => {
                let stroke = app.session.doc.strokes.iter().find(|s| s.id == id)?;
                Some(ColorDockMode::Selection {
                    color: Some(stroke.pen.color),
                    color_is_common: true,
                    target: PaletteTarget::for_pen(stroke.pen.kind),
                    picker_kind: stroke.pen.kind,
                    shape_channels: None,
                })
            }
            crate::SelectedObject::Shape(index) => {
                let shape = app.session.doc.shapes.get(index)?;
                let border = if shape.color.a > 0.0 {
                    ChannelPreview::Color(shape.color.sanitized())
                } else {
                    ChannelPreview::None
                };
                let fill = match shape
                    .fill_color
                    .map(Color::sanitized)
                    .filter(|fc| fc.a > 0.0)
                {
                    Some(fc) => ChannelPreview::Color(fc),
                    None => ChannelPreview::None,
                };
                let info = ShapeChannelInfo {
                    active_target: app.view.shape_color_target,
                    border,
                    fill,
                };
                let (color, color_is_common) = active_channel_color(info);
                let (target, picker_kind) = if shape.is_highlighter {
                    (PaletteTarget::Highlighter, PenKind::Highlighter)
                } else {
                    (PaletteTarget::Ink, PenKind::FountainPen)
                };
                Some(ColorDockMode::Selection {
                    color,
                    color_is_common,
                    target,
                    picker_kind,
                    shape_channels: Some(info),
                })
            }
            crate::SelectedObject::Text(index) => {
                let item = app.session.doc.texts.get(index)?.as_ref().sanitized();
                let effective_color = item.effective_color_across(0, item.text.len());
                Some(ColorDockMode::Selection {
                    color: Some(effective_color.unwrap_or(item.color)),
                    color_is_common: effective_color.is_some(),
                    target: PaletteTarget::Ink,
                    picker_kind: PenKind::FountainPen,
                    shape_channels: None,
                })
            }
            crate::SelectedObject::Image(index) => app
                .session
                .doc
                .images
                .get(index)
                .and_then(|im| im.math_equation())
                .map(|math| ColorDockMode::Selection {
                    color: Some(math.color.sanitized()),
                    color_is_common: true,
                    target: PaletteTarget::Ink,
                    picker_kind: PenKind::FountainPen,
                    shape_channels: None,
                }),
        };
    }
    match app.session.active_tool {
        ToolKind::Pen(kind) => Some(ColorDockMode::Pen(kind)),
        ToolKind::LaserPointer => Some(ColorDockMode::LaserPointer),
        ToolKind::Eraser | ToolKind::Select => None,
    }
}

fn palette_dock_spec(app: &PaperCraftApp, mode: &ColorDockMode) -> Option<PaletteDockSpec> {
    match mode {
        ColorDockMode::Pen(kind) => {
            let pen = app.session.pen(*kind);
            Some(PaletteDockSpec {
                color: Some(pen.color),
                color_is_common: true,
                target: PaletteTarget::for_pen(*kind),
                picker_kind: *kind,
                include_contrast_tip: true,
                apply_auto_contrast: true,
                picker_tooltip: "Palettes — Switch, duplicate, or create custom color palettes",
                action: PaletteApplyAction::Pen(*kind),
                shape_channels: None,
                sticky_channels: None,
            })
        }
        ColorDockMode::ShapeInsert { border, fill } => {
            let info = ShapeChannelInfo {
                active_target: app.view.shape_color_target,
                border: *border,
                fill: *fill,
            };
            let (color, color_is_common) = active_channel_color(info);
            Some(PaletteDockSpec {
                color,
                color_is_common,
                target: PaletteTarget::Ink,
                picker_kind: PenKind::FountainPen,
                include_contrast_tip: false,
                apply_auto_contrast: true,
                picker_tooltip: "Palettes — Switch, duplicate, or create custom color palettes",
                action: PaletteApplyAction::Shape,
                shape_channels: Some(info),
                sticky_channels: None,
            })
        }
        ColorDockMode::StickyNote { note, text } => {
            let active_target = app.view.sticky_note_color_target;
            let info = StickyNoteChannelInfo {
                active_target,
                note: *note,
                text: *text,
            };
            let preview = match active_target {
                crate::StickyNoteColorTarget::Note => *note,
                crate::StickyNoteColorTarget::Text => *text,
            };
            let (color, color_is_common) = match preview {
                ChannelPreview::Color(c) => (Some(c), true),
                ChannelPreview::None => (None, true),
                ChannelPreview::Mixed => (None, false),
            };
            Some(PaletteDockSpec {
                color,
                color_is_common,
                target: PaletteTarget::Ink,
                picker_kind: PenKind::FountainPen,
                include_contrast_tip: false,
                apply_auto_contrast: false,
                picker_tooltip: "Palettes — Switch, duplicate, or create custom color palettes",
                action: PaletteApplyAction::StickyNote,
                shape_channels: None,
                sticky_channels: Some(info),
            })
        }
        ColorDockMode::PageSpace { color } => {
            let (col, is_common) = match *color {
                ChannelPreview::Color(c) => (Some(c), true),
                ChannelPreview::None => (None, true),
                ChannelPreview::Mixed => (None, false),
            };
            Some(PaletteDockSpec {
                color: col,
                color_is_common: is_common,
                target: PaletteTarget::Ink,
                picker_kind: PenKind::FountainPen,
                include_contrast_tip: false,
                apply_auto_contrast: false,
                picker_tooltip: "Palettes — Switch, duplicate, or create custom color palettes",
                action: PaletteApplyAction::PageSpace,
                shape_channels: None,
                sticky_channels: None,
            })
        }
        ColorDockMode::Selection {
            color,
            color_is_common,
            target,
            picker_kind,
            shape_channels,
        } => Some(PaletteDockSpec {
            color: *color,
            color_is_common: *color_is_common,
            target: *target,
            picker_kind: *picker_kind,
            include_contrast_tip: false,
            apply_auto_contrast: true,
            picker_tooltip: "Palettes — Switch, duplicate, or create custom color palettes",
            action: if shape_channels.is_some() {
                PaletteApplyAction::Shape
            } else {
                PaletteApplyAction::Selection
            },
            shape_channels: *shape_channels,
            sticky_channels: None,
        }),
        ColorDockMode::TextInsert => {
            let (_, range_start, range_end) = draft_text_range(app);
            let snapshot = draft_text_snapshot(app);
            let effective_color = snapshot.effective_color_across(range_start, range_end);
            Some(PaletteDockSpec {
                color: Some(effective_color.unwrap_or(app.view.text_color_draft)),
                color_is_common: effective_color.is_some(),
                target: PaletteTarget::Ink,
                picker_kind: PenKind::FountainPen,
                include_contrast_tip: false,
                apply_auto_contrast: true,
                picker_tooltip: "Palettes — Switch, duplicate, or create custom color palettes",
                action: PaletteApplyAction::TextDraft,
                shape_channels: None,
                sticky_channels: None,
            })
        }
        ColorDockMode::LaserPointer => None,
    }
}

fn apply_palette_dock_color(
    app: &mut PaperCraftApp,
    action: PaletteApplyAction,
    sw_color: Option<Color>,
) {
    match action {
        PaletteApplyAction::Shape => {
            apply_shape_color_from_dock(app, sw_color);
        }
        PaletteApplyAction::StickyNote => {
            let Some(color) = sw_color else {
                return;
            };
            apply_sticky_note_color_from_dock_with_history(app, color, true);
            if app.view.text_editing {
                app.view.text_editor_needs_focus = true;
            }
        }
        PaletteApplyAction::PageSpace => {
            let Some(color) = sw_color else {
                return;
            };
            apply_page_space_color_from_dock_with_history(app, color, true);
        }
        PaletteApplyAction::Pen(kind) => {
            let Some(color) = sw_color else {
                return;
            };
            let _ = app
                .session
                .execute("pen.setSettings", &json!({ "kind": kind, "color": color }));
        }
        PaletteApplyAction::Selection => {
            let Some(color) = sw_color else {
                return;
            };
            set_selected_color(app, color);
        }
        PaletteApplyAction::TextDraft => {
            let Some(color) = sw_color else {
                return;
            };
            apply_draft_text_color(app, color);
            if app.view.text_editing {
                app.view.text_editor_needs_focus = true;
            }
        }
    }
}

fn draw_color_dock_grip(
    ui: &mut egui::Ui,
    grip_id: egui::Id,
    inner_w: f32,
    is_dragging: bool,
    dock_on_right: bool,
    t: &Tokens,
) -> egui::Response {
    let (grip_slot, _) =
        ui.allocate_exact_size(Vec2::new(inner_w, COLOR_DOCK_GRIP_SIZE.y), Sense::hover());
    let grip_w = if inner_w.is_finite() {
        inner_w.clamp(COLOR_DOCK_GRIP_SIZE.x, 64.0)
    } else {
        COLOR_DOCK_GRIP_SIZE.x
    };
    let grip_rect = egui::Rect::from_center_size(
        grip_slot.center(),
        Vec2::new(grip_w, COLOR_DOCK_GRIP_SIZE.y),
    );
    let grip_resp = ui.interact(grip_rect, grip_id, Sense::click_and_drag());
    let active_drag = is_dragging || grip_resp.dragged();
    let hov_t = crate::motion::hover_factor(
        ui.ctx(),
        grip_id.with("hov"),
        grip_resp.hovered() && !active_drag,
    );
    let act_t = crate::motion::hover_factor(ui.ctx(), grip_id.with("act"), active_drag);
    let pill_fill = crate::motion::lerp_color(
        crate::motion::lerp_color(Color32::TRANSPARENT, t.border.gamma_multiply(0.45), hov_t),
        t.accent_soft,
        act_t,
    );
    let icon_color = crate::motion::lerp_color(
        crate::motion::lerp_color(t.icon_fg_muted, t.icon_fg, hov_t),
        t.accent_icon_fg(),
        act_t,
    );
    if ui.is_rect_visible(grip_rect) {
        paint_squircle_filled(
            ui.painter(),
            grip_rect,
            f32::from(COLOR_DOCK_INNER_CORNER_RADIUS),
            pill_fill,
        );
        let icon_rect = egui::Rect::from_center_size(
            grip_rect.center(),
            Vec2::splat(COLOR_DOCK_GRIP_ICON_SIZE),
        );
        paint_icon(ui.painter(), icon_rect, Icon::GripHorizontal, icon_color);
    }
    let grip_resp = if active_drag {
        grip_resp.on_hover_cursor(egui::CursorIcon::Grabbing)
    } else {
        grip_resp.on_hover_cursor(egui::CursorIcon::Grab)
    };
    if !active_drag {
        let side_word = if dock_on_right { "right" } else { "left" };
        grip_resp.clone().on_hover_text(format!(
            "Drag to move dock anywhere\nDouble-click to dock back to the {side_word} side"
        ))
    } else {
        grip_resp
    }
}

fn draw_color_dock_divider(ui: &mut egui::Ui, inner_w: f32, t: &Tokens) {
    let (rect, _) =
        ui.allocate_exact_size(Vec2::new(inner_w, COLOR_DOCK_DIVIDER_H), Sense::hover());
    if ui.is_rect_visible(rect) {
        let y = rect.center().y;
        ui.painter().line_segment(
            [
                egui::pos2(rect.left() + 4.0, y),
                egui::pos2(rect.right() - 4.0, y),
            ],
            Stroke::new(1.0, t.border.gamma_multiply(0.8)),
        );
    }
}

fn draw_color_dock_vertical_divider(ui: &mut egui::Ui, height: f32, t: &Tokens) {
    let (rect, _) = ui.allocate_exact_size(
        Vec2::new(COLOR_DOCK_COL_DIVIDER_W, height.max(0.0)),
        Sense::hover(),
    );
    if ui.is_rect_visible(rect) && rect.height() > 8.0 {
        let x = rect.center().x;
        ui.painter().line_segment(
            [
                egui::pos2(x, rect.top() + 4.0),
                egui::pos2(x, rect.bottom() - 4.0),
            ],
            Stroke::new(1.0, t.border.gamma_multiply(0.8)),
        );
    }
}

fn draw_color_dock_swatch_grid(
    ui: &mut egui::Ui,
    layout: &ColorDockLayout,
    count: usize,
    mut draw_cell: impl FnMut(&mut egui::Ui, usize, Vec2),
) {
    if count == 0 {
        return;
    }
    if layout.cols <= 1 {
        for idx in 0..count {
            draw_cell(ui, idx, layout.cell_size);
        }
        return;
    }
    for row_start in (0..count).step_by(layout.cols) {
        let row_end = (row_start + layout.cols).min(count);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = Vec2::splat(COLOR_DOCK_ITEM_GAP);
            for idx in row_start..row_end {
                draw_cell(ui, idx, layout.cell_size);
            }
        });
    }
}

fn draw_channel_indicator_dot(
    painter: &egui::Painter,
    center: egui::Pos2,
    preview: ChannelPreview,
    paper_color: papercraft_doc::PaperColor,
    theme: papercraft_doc::UiTheme,
    auto_contrast: bool,
    t: &Tokens,
) {
    let r = 4.5_f32;
    match preview {
        ChannelPreview::Color(c) => {
            let resolved = paper_color.resolve_ink_color(theme, auto_contrast, c, false);
            if resolved.a < 0.99 {
                paint_checkerboard_circle(painter, center, r, t);
            }
            paint_aa_disc(painter, center, r, to_color32(resolved));
            let rim = if t.is_dark {
                Color32::from_white_alpha(44)
            } else {
                Color32::from_black_alpha(36)
            };
            paint_aa_ring(painter, center, r, 0.85, rim);
        }
        ChannelPreview::None => {
            let neutral_fill = if t.is_dark {
                Color32::from_rgb(44, 48, 56)
            } else {
                Color32::from_rgb(245, 246, 248)
            };
            let rim = if t.is_dark {
                Color32::from_rgba_unmultiplied(255, 255, 255, 52)
            } else {
                t.border
            };
            let slash_c = if t.is_dark {
                Color32::from_rgb(0xEF, 0x44, 0x44)
            } else {
                Color32::from_rgb(0xDC, 0x26, 0x26)
            };
            paint_aa_disc(painter, center, r, neutral_fill);
            paint_aa_ring(painter, center, r, 0.9, rim);
            let d = (r - 0.8) * std::f32::consts::FRAC_1_SQRT_2;
            painter.line_segment(
                [center + Vec2::new(-d, d), center + Vec2::new(d, -d)],
                Stroke::new(1.2, slash_c),
            );
        }
        ChannelPreview::Mixed => {
            paint_aa_ring(painter, center, r - 0.4, 1.2, t.text_muted);
        }
    }
}

struct DockChannelSegment {
    icon: Icon,
    label: &'static str,
    preview: ChannelPreview,
    tip: &'static str,
}

struct TwoChannelSwitchSpec {
    id_salt: &'static str,
    inner_w: f32,
    active_idx: usize,
    segments: [DockChannelSegment; 2],
    paper_color: papercraft_doc::PaperColor,
    theme: papercraft_doc::UiTheme,
    auto_contrast: bool,
}

fn draw_two_channel_switch(
    ui: &mut egui::Ui,
    spec: TwoChannelSwitchSpec,
    t: &Tokens,
) -> Option<usize> {
    let TwoChannelSwitchSpec {
        id_salt,
        inner_w,
        active_idx,
        segments,
        paper_color,
        theme,
        auto_contrast,
    } = spec;
    let track_w = inner_w.max(COLOR_DOCK_SHAPE_SWITCH_W);
    let track_h = COLOR_DOCK_SHAPE_SWITCH_H;
    let track_pad = 2.0_f32;
    let seg_gap = 2.0_f32;
    let seg_w = (track_w - track_pad * 2.0).max(20.0);
    let seg_h = ((track_h - track_pad * 2.0 - seg_gap) * 0.5).max(16.0);

    let track_id = ui.make_persistent_id(id_salt);
    let (track_rect, _) = ui.allocate_exact_size(Vec2::new(track_w, track_h), Sense::hover());

    let seg_x = track_rect.left() + track_pad;
    let seg_rects = [
        egui::Rect::from_min_size(
            egui::pos2(seg_x, track_rect.top() + track_pad),
            Vec2::new(seg_w, seg_h),
        ),
        egui::Rect::from_min_size(
            egui::pos2(seg_x, track_rect.top() + track_pad + seg_h + seg_gap),
            Vec2::new(seg_w, seg_h),
        ),
    ];

    let mut clicked = None;
    let mut hovered = [false; 2];
    for (idx, seg) in segments.iter().enumerate() {
        let seg_id = track_id.with(("seg", idx));
        let resp = ui
            .interact(seg_rects[idx], seg_id, Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(seg.tip);
        if resp.clicked() {
            clicked = Some(idx);
        }
        hovered[idx] = resp.hovered();
    }
    if clicked.is_some() {
        ui.ctx().request_repaint();
    }
    let display_idx = clicked.unwrap_or(active_idx).min(1);

    if ui.is_rect_visible(track_rect) {
        let p = ui.painter();
        crate::squircle::paint_squircle(
            p,
            track_rect,
            11.0,
            t.toolbar_bg,
            Stroke::new(1.0, t.border),
        );

        for idx in 0..2 {
            let is_active = display_idx == idx;
            let hover_t = crate::motion::hover_factor(
                ui.ctx(),
                track_id.with(("hov", idx)),
                hovered[idx] && !is_active,
            );
            if hover_t > 0.02 {
                crate::squircle::paint_squircle_filled(
                    p,
                    seg_rects[idx],
                    9.0,
                    t.border.gamma_multiply(0.35 * hover_t),
                );
            }
        }

        let target_r = seg_rects[display_idx];
        let rel_y0 = target_r.top() - track_rect.top();
        let rel_y1 = target_r.bottom() - track_rect.top();
        let anim_y0 = track_rect.top()
            + ui.ctx().animate_value_with_time(
                track_id.with("pill_y0"),
                rel_y0,
                crate::motion::MICRO_DURATION_S,
            );
        let anim_y1 = track_rect.top()
            + ui.ctx().animate_value_with_time(
                track_id.with("pill_y1"),
                rel_y1,
                crate::motion::MICRO_DURATION_S,
            );
        let pill_rect = egui::Rect::from_min_max(
            egui::pos2(target_r.left(), anim_y0),
            egui::pos2(target_r.right(), anim_y1),
        );
        crate::squircle::paint_squircle(
            p,
            pill_rect,
            9.0,
            t.accent_soft,
            Stroke::new(1.2, t.accent),
        );

        for (idx, seg) in segments.iter().enumerate() {
            let is_active = display_idx == idx;
            let select_t =
                crate::motion::hover_factor(ui.ctx(), track_id.with(("sel", idx)), is_active);
            let hover_t = crate::motion::hover_factor(
                ui.ctx(),
                track_id.with(("hov", idx)),
                hovered[idx] && !is_active,
            );
            let rest_fg = crate::motion::lerp_color(t.text_muted, t.text, 0.35);
            let hovered_fg = crate::motion::lerp_color(rest_fg, t.text, hover_t);
            let fg = crate::motion::lerp_color(hovered_fg, t.accent, select_t);

            let seg_r = seg_rects[idx];
            let label_galley =
                p.layout_no_wrap(seg.label.to_string(), FontId::proportional(9.5), fg);
            let icon_dim = 12.0_f32;
            let dot_d = 9.0_f32;
            let h_gap = 4.0_f32;
            let v_gap = 1.5_f32;
            let total_h = icon_dim + v_gap + label_galley.size().y;
            let start_y = seg_r.center().y - total_h * 0.5;
            let top_cy = start_y + icon_dim * 0.5;
            let top_w = icon_dim + h_gap + dot_d;
            let top_x = seg_r.center().x - top_w * 0.5;

            let icon_rect = egui::Rect::from_center_size(
                egui::pos2(top_x + icon_dim * 0.5, top_cy),
                Vec2::splat(icon_dim),
            );
            paint_icon_with_active(p, icon_rect, seg.icon, fg, is_active);

            let dot_center = egui::pos2(top_x + icon_dim + h_gap + dot_d * 0.5, top_cy);
            draw_channel_indicator_dot(
                p,
                dot_center,
                seg.preview,
                paper_color,
                theme,
                auto_contrast,
                t,
            );

            let text_pos = egui::pos2(
                seg_r.center().x - label_galley.size().x * 0.5,
                start_y + icon_dim + v_gap,
            );
            p.galley_with_override_text_color(text_pos, label_galley, fg);
        }
    }

    clicked
}

fn draw_shape_channel_switch(
    ui: &mut egui::Ui,
    inner_w: f32,
    info: ShapeChannelInfo,
    paper_color: papercraft_doc::PaperColor,
    theme: papercraft_doc::UiTheme,
    auto_contrast: bool,
    t: &Tokens,
) -> Option<crate::ShapeColorTarget> {
    let active_idx = usize::from(info.active_target == crate::ShapeColorTarget::Fill);
    let segments = [
        DockChannelSegment {
            icon: Icon::RectangleShape,
            label: "Border",
            preview: info.border,
            tip: "Border — edit shape outline color",
        },
        DockChannelSegment {
            icon: Icon::FillBucket,
            label: "Fill",
            preview: info.fill,
            tip: "Fill — edit shape interior fill color",
        },
    ];
    draw_two_channel_switch(
        ui,
        TwoChannelSwitchSpec {
            id_salt: "color_dock_shape_channel_switch",
            inner_w,
            active_idx,
            segments,
            paper_color,
            theme,
            auto_contrast,
        },
        t,
    )
    .map(|idx| {
        if idx == 1 {
            crate::ShapeColorTarget::Fill
        } else {
            crate::ShapeColorTarget::Border
        }
    })
}

fn draw_sticky_note_channel_switch(
    ui: &mut egui::Ui,
    inner_w: f32,
    info: StickyNoteChannelInfo,
    paper_color: papercraft_doc::PaperColor,
    theme: papercraft_doc::UiTheme,
    t: &Tokens,
) -> Option<crate::StickyNoteColorTarget> {
    let active_idx = usize::from(info.active_target == crate::StickyNoteColorTarget::Text);
    let segments = [
        DockChannelSegment {
            icon: Icon::StickyNote,
            label: "Note",
            preview: info.note,
            tip: "Note — edit sticky note background color",
        },
        DockChannelSegment {
            icon: Icon::Text,
            label: "Text",
            preview: info.text,
            tip: "Text — edit text color inside the sticky note",
        },
    ];
    draw_two_channel_switch(
        ui,
        TwoChannelSwitchSpec {
            id_salt: "color_dock_sticky_note_channel_switch",
            inner_w,
            active_idx,
            segments,
            paper_color,
            theme,
            auto_contrast: false,
        },
        t,
    )
    .map(|idx| {
        if idx == 1 {
            crate::StickyNoteColorTarget::Text
        } else {
            crate::StickyNoteColorTarget::Note
        }
    })
}

fn draw_color_dock_preset_toggle_button(
    ui: &mut egui::Ui,
    inner_w: f32,
    pen_kind: PenKind,
    presets_pinned: bool,
    has_active_preset: bool,
    dynamic_color: Option<Color32>,
    t: &Tokens,
) -> egui::Response {
    draw_color_dock_divider(ui, inner_w, t);
    let tip = if presets_pinned {
        format!(
            "{} presets (pinned open)\nClick to unpin and collapse",
            pen_kind.label()
        )
    } else {
        format!(
            "{} presets\nHover to preview · Click to pin open",
            pen_kind.label()
        )
    };
    sized_borderless_icon_button_with_state(
        ui,
        pen_icon(pen_kind),
        SquareButtonSpec {
            size: COLOR_DOCK_PALETTE_BTN_SIZE,
            icon_dim: COLOR_DOCK_PALETTE_ICON_SIZE,
            corner_radius: COLOR_DOCK_INNER_CORNER_RADIUS,
        },
        BorderlessButtonState {
            selected: presets_pinned,
            icon_active: has_active_preset,
            enabled: true,
            dynamic_color,
        },
        t,
    )
    .on_hover_text(tip)
}

fn sync_dock_channel_switch_selection(
    app: &mut PaperCraftApp,
    target: PaletteTarget,
    next_preview: ChannelPreview,
    wildcard_color: Color,
    swatches: &[Color],
) {
    let matches_wc =
        matches!(next_preview, ChannelPreview::Color(c) if same_rgba(c, wildcard_color));
    let matches_pal = matches!(
        next_preview,
        ChannelPreview::Color(c) if swatches.iter().any(|&s| same_rgba(c, s))
    );
    app.view.color_dock.selected_wildcard = (matches_wc && !matches_pal).then_some(target);
    if app.view.color_picker.is_wildcard_mode() && app.view.color_picker.target == target {
        let sync_col = match next_preview {
            ChannelPreview::Color(c) => c,
            ChannelPreview::None | ChannelPreview::Mixed => wildcard_color,
        };
        app.view.color_picker.sync_from_color(sync_col);
    }
}

fn draw_palette_dock_controls(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    layout: &ColorDockLayout,
    spec: &PaletteDockSpec,
    preset_toggle_kind: Option<PenKind>,
    presets_pinned: bool,
    t: &Tokens,
) -> Option<egui::Response> {
    let theme = app.session.prefs.theme;
    let (auto_contrast, paper_color) = crate::effective_doc_ink_context(app);
    let is_highlighter = spec.picker_kind == PenKind::Highlighter;
    let active_pal = app.session.prefs.active_palette();
    let active_is_builtin = active_pal.is_some_and(|p| p.built_in);
    let active_id = active_pal.map_or_else(
        || papercraft_doc::BUILTIN_PALETTE_CLASSIC_ID.to_string(),
        |p| p.id.clone(),
    );
    let swatches = app.session.prefs.palette(spec.target).to_vec();
    let wildcard_color = app.session.prefs.wildcard_color(spec.target);
    let dock_auto_contrast = auto_contrast && spec.apply_auto_contrast;
    let display_wildcard =
        paper_color.resolve_ink_color(theme, dock_auto_contrast, wildcard_color, is_highlighter);

    if let Some(channels) = spec.sticky_channels {
        if let Some(next_target) = draw_sticky_note_channel_switch(
            ui,
            layout.color_inner_w,
            channels,
            paper_color,
            theme,
            t,
        ) {
            app.view.sticky_note_color_target = next_target;
            let next_preview = match next_target {
                crate::StickyNoteColorTarget::Note => channels.note,
                crate::StickyNoteColorTarget::Text => channels.text,
            };
            sync_dock_channel_switch_selection(
                app,
                spec.target,
                next_preview,
                wildcard_color,
                &swatches,
            );
            if app.view.text_editing {
                app.view.text_editor_needs_focus = true;
            }
        }
        draw_color_dock_divider(ui, layout.color_inner_w, t);
    }

    if let Some(channels) = spec.shape_channels {
        if let Some(next_target) = draw_shape_channel_switch(
            ui,
            layout.color_inner_w,
            channels,
            paper_color,
            theme,
            auto_contrast,
            t,
        ) {
            app.view.shape_color_target = next_target;
            let next_preview = match next_target {
                crate::ShapeColorTarget::Border => channels.border,
                crate::ShapeColorTarget::Fill => channels.fill,
            };
            sync_dock_channel_switch_selection(
                app,
                spec.target,
                next_preview,
                wildcard_color,
                &swatches,
            );
        }
        draw_color_dock_divider(ui, layout.color_inner_w, t);
    }

    let matches_wildcard =
        spec.color_is_common && spec.color.is_some_and(|c| same_rgba(c, wildcard_color));
    let matches_any_palette = spec.color_is_common
        && spec
            .color
            .is_some_and(|c| swatches.iter().any(|&s| same_rgba(c, s)));
    let zero_alpha_wildcard = spec.shape_channels.is_some()
        && spec.color_is_common
        && spec.color.is_none()
        && wildcard_color.a <= 0.0
        && app.view.color_dock.selected_wildcard == Some(spec.target);
    let wildcard_selected = zero_alpha_wildcard
        || (matches_wildcard
            && (app.view.color_dock.selected_wildcard == Some(spec.target)
                || !matches_any_palette));

    let wildcard_label = format_color_label(wildcard_color);
    let wildcard_tip = if wildcard_selected {
        format!(
            "Custom color ({wildcard_label}) — Independent of palettes\nClick or right-click to change color"
        )
    } else {
        format!(
            "Custom color ({wildcard_label}) — Independent of palettes\nClick to select · Click again or right-click to pick any color"
        )
    };
    let wildcard_resp = if let Some(channels) = spec.shape_channels {
        let no_color_selected = spec.color_is_common && spec.color.is_none() && !wildcard_selected;
        let no_color_tip = match channels.active_target {
            crate::ShapeColorTarget::Border => "No border — remove shape outline color",
            crate::ShapeColorTarget::Fill => "No fill — remove shape interior fill",
        };
        let special_row_w = COLOR_DOCK_SHAPE_SPECIAL_SIZE.x * 2.0 + COLOR_DOCK_ITEM_GAP;
        let side_pad = ((layout.color_inner_w - special_row_w) * 0.5).max(0.0);
        let (wc_resp, no_resp) = ui
            .horizontal(|ui| {
                ui.spacing_mut().item_spacing = Vec2::splat(COLOR_DOCK_ITEM_GAP);
                if side_pad > 0.0 {
                    ui.add_space(side_pad);
                }
                let wc = wildcard_dot_sized(
                    ui,
                    COLOR_DOCK_SHAPE_SPECIAL_SIZE,
                    display_wildcard,
                    wildcard_selected,
                    &wildcard_tip,
                    t,
                );
                let nc = no_color_dot_sized(
                    ui,
                    COLOR_DOCK_SHAPE_SPECIAL_SIZE,
                    no_color_selected,
                    no_color_tip,
                    t,
                );
                (wc, nc)
            })
            .inner;
        if no_resp.clicked() {
            apply_palette_dock_color(app, spec.action, None);
            app.view.color_dock.selected_wildcard = None;
            if app.view.color_picker.open {
                crate::color_picker::commit_palette_name_draft(app);
                app.view.color_picker.close();
            }
        }
        wc_resp
    } else {
        wildcard_dot_sized(
            ui,
            Vec2::new(
                layout.color_inner_w.max(COLOR_DOCK_WILDCARD_SIZE.x),
                COLOR_DOCK_WILDCARD_SIZE.y,
            ),
            display_wildcard,
            wildcard_selected,
            &wildcard_tip,
            t,
        )
    };
    if wildcard_resp.clicked() {
        if !wildcard_selected {
            apply_palette_dock_color(app, spec.action, Some(wildcard_color));
            app.view.color_dock.selected_wildcard = Some(spec.target);
            if app.view.color_picker.open {
                match app.view.color_picker.mode {
                    ColorPopoverMode::Wildcard if app.view.color_picker.target == spec.target => {
                        app.view.color_picker.sync_from_color(wildcard_color);
                    }
                    ColorPopoverMode::EditSwatch { .. }
                    | ColorPopoverMode::PaletteEditor { .. } => {
                        crate::color_picker::commit_palette_name_draft(app);
                        app.view.color_picker.close();
                    }
                    _ => {}
                }
            }
        } else if app.view.color_picker.is_wildcard_mode()
            && app.view.color_picker.target == spec.target
        {
            app.view.color_picker.close();
        } else {
            app.view.color_picker.open_wildcard(
                spec.picker_kind,
                wildcard_color,
                wildcard_resp.rect,
            );
        }
    }
    if wildcard_resp.secondary_clicked() {
        apply_palette_dock_color(app, spec.action, Some(wildcard_color));
        app.view.color_dock.selected_wildcard = Some(spec.target);
        app.view
            .color_picker
            .open_wildcard(spec.picker_kind, wildcard_color, wildcard_resp.rect);
    }

    draw_color_dock_divider(ui, layout.color_inner_w, t);

    draw_color_dock_swatch_grid(ui, layout, swatches.len(), |ui, idx, cell_size| {
        let Some(&sw_color) = swatches.get(idx) else {
            return;
        };
        let selected = !wildcard_selected
            && spec.color_is_common
            && spec.color.is_some_and(|c| same_rgba(c, sw_color));
        let display_sw =
            paper_color.resolve_ink_color(theme, dock_auto_contrast, sw_color, is_highlighter);
        let right_action = if active_is_builtin {
            "Right-click to manage or duplicate palette"
        } else {
            "Right-click to edit or remove"
        };
        let sw_label = format_color_label(sw_color);
        let disp_label = format_color_label(display_sw);
        let tip = if spec.include_contrast_tip
            && dock_auto_contrast
            && !same_rgb(display_sw, sw_color)
        {
            format!(
                "{sw_label} (shown as {disp_label} in {} theme) — Click to select · {right_action}",
                theme.label()
            )
        } else if spec.include_contrast_tip {
            format!("{sw_label} — Click to select · {right_action}")
        } else {
            format!("{sw_label} — Click to apply · {right_action}")
        };
        let resp = color_dot_sized(ui, cell_size, display_sw, selected, &tip, t);
        if resp.clicked() {
            apply_palette_dock_color(app, spec.action, Some(sw_color));
            app.view.color_dock.selected_wildcard = None;
            if app.view.color_picker.open && app.view.color_picker.target == spec.target {
                match &mut app.view.color_picker.mode {
                    ColorPopoverMode::Wildcard => {
                        app.view.color_picker.close();
                    }
                    ColorPopoverMode::EditSwatch {
                        preset_id,
                        slot_index,
                    } if *preset_id == active_id && !active_is_builtin => {
                        *slot_index = idx;
                        app.view.color_picker.sync_from_color(sw_color);
                    }
                    ColorPopoverMode::PaletteEditor {
                        preset_id,
                        selected_slot,
                        confirm_delete,
                    } if *preset_id == active_id && !active_is_builtin => {
                        *selected_slot = idx;
                        *confirm_delete = false;
                        app.view.color_picker.sync_from_color(sw_color);
                    }
                    _ => {}
                }
            }
        }
        if resp.secondary_clicked() {
            if !active_is_builtin {
                apply_palette_dock_color(app, spec.action, Some(sw_color));
                app.view.color_dock.selected_wildcard = None;
                app.view.color_picker.open_edit_swatch(
                    spec.target,
                    active_id.clone(),
                    idx,
                    sw_color,
                    resp.rect,
                );
            } else {
                app.view.color_picker.open_palettes(
                    spec.picker_kind,
                    spec.color.unwrap_or(wildcard_color),
                    resp.rect,
                );
            }
        }
    });

    ui.add_space(2.0);
    let palettes_open =
        app.view.color_picker.is_palette_mode() && app.view.color_picker.target == spec.target;
    let picker_resp = sized_borderless_icon_button(
        ui,
        Icon::Palette,
        SquareButtonSpec {
            size: COLOR_DOCK_PALETTE_BTN_SIZE,
            icon_dim: COLOR_DOCK_PALETTE_ICON_SIZE,
            corner_radius: COLOR_DOCK_INNER_CORNER_RADIUS,
        },
        palettes_open,
        true,
        t,
    )
    .on_hover_text(spec.picker_tooltip);
    if picker_resp.clicked() {
        if palettes_open {
            crate::color_picker::commit_palette_name_draft(app);
            app.view.color_picker.close();
        } else {
            app.view.color_picker.open_palettes(
                spec.picker_kind,
                spec.color.unwrap_or(wildcard_color),
                picker_resp.rect,
            );
        }
    }

    preset_toggle_kind.map(|pen_kind| {
        let has_active_preset = app.session.active_custom_preset(pen_kind).is_some();
        let preset_toggle_color = has_active_preset.then_some(spec.color).flatten().map(|c| {
            to_color32(
                paper_color
                    .resolve_ink_color(theme, auto_contrast, c, is_highlighter)
                    .sanitized(),
            )
        });
        draw_color_dock_preset_toggle_button(
            ui,
            layout.color_inner_w,
            pen_kind,
            presets_pinned,
            has_active_preset,
            preset_toggle_color,
            t,
        )
    })
}

const LASER_COLOR_COUNT: usize = 4;

fn laser_colors() -> [(&'static str, Color); LASER_COLOR_COUNT] {
    [
        ("Red laser", Color::from_rgba8(0xEF, 0x44, 0x44, 255)),
        ("Green laser", Color::from_rgba8(0x22, 0xC5, 0x5E, 255)),
        ("Cyan laser", Color::from_rgba8(0x38, 0xBD, 0xF8, 255)),
        ("Amber laser", Color::from_rgba8(0xFA, 0xCC, 0x15, 255)),
    ]
}

fn draw_laser_dock_controls(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    layout: &ColorDockLayout,
    t: &Tokens,
) {
    let colors = laser_colors();
    let current_color = app.view.laser_color;
    let matches_preset = colors.iter().any(|(_, c)| same_rgb(current_color, *c));
    let wildcard_selected = !matches_preset || app.view.color_picker.is_laser_wildcard_mode();
    let wildcard_label = format_color_label(current_color);
    let wildcard_tip = format!("Custom laser color ({wildcard_label})\nClick to pick any color");
    let wildcard_resp = wildcard_dot_sized(
        ui,
        Vec2::new(
            layout.color_inner_w.max(COLOR_DOCK_SWATCH_SIZE.x),
            COLOR_DOCK_WILDCARD_SIZE.y,
        ),
        current_color,
        wildcard_selected,
        &wildcard_tip,
        t,
    );
    if wildcard_resp.clicked() || wildcard_resp.secondary_clicked() {
        if app.view.color_picker.is_laser_wildcard_mode() {
            app.view.color_picker.close();
        } else {
            app.view
                .color_picker
                .open_laser_wildcard(current_color, wildcard_resp.rect);
        }
    }

    draw_color_dock_divider(ui, layout.color_inner_w, t);

    draw_color_dock_swatch_grid(ui, layout, colors.len(), |ui, idx, cell_size| {
        let (tip, color) = colors[idx];
        let selected = !wildcard_selected && same_rgb(current_color, color);
        if color_dot_sized(ui, cell_size, color, selected, tip, t).clicked() {
            app.view.laser_color = color;
            if app.view.color_picker.is_laser_wildcard_mode() {
                app.view.color_picker.close();
            }
        }
    });
}

enum PresetDockAction {
    Apply(String),
    SaveNew,
    RejectDuplicate,
    Delete(String),
}

fn format_preset_pt_size(size: f32) -> String {
    let clean = if size.is_finite() {
        size.clamp(0.5, 120.0)
    } else {
        4.0
    };
    if (clean - clean.round()).abs() < 0.05 {
        format!("{} pt", clean.round() as i32)
    } else {
        format!("{clean:.1} pt")
    }
}

fn draw_preset_dock_tile(
    ui: &mut egui::Ui,
    preset: &CustomPenPreset,
    selected: bool,
    modified_from_saved: bool,
    display_color: Color,
    t: &Tokens,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(PRESET_DOCK_TILE_SIZE, Sense::click());
    let hover_t =
        crate::motion::hover_factor(ui.ctx(), resp.id.with("hov"), resp.hovered() && !selected);
    let select_t = crate::motion::hover_factor(ui.ctx(), resp.id.with("sel"), selected);

    let clean = preset.settings.sanitized();
    let rest_fill =
        crate::motion::lerp_color(Color32::TRANSPARENT, t.border.gamma_multiply(0.45), hover_t);
    let fill = crate::motion::lerp_color(rest_fill, t.accent_soft, select_t);
    let rest_border = crate::motion::lerp_color(
        Color32::TRANSPARENT,
        t.text_muted.gamma_multiply(0.42),
        hover_t,
    );
    let border_c = crate::motion::lerp_color(rest_border, t.accent, select_t);
    let border_w = crate::motion::lerp_f32(1.0, 1.5, select_t);

    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        paint_squircle(
            p,
            rect,
            f32::from(COLOR_DOCK_INNER_CORNER_RADIUS),
            fill,
            Stroke::new(border_w, border_c),
        );

        let top_cy = rect.top() + 12.5;
        let icon_rect =
            egui::Rect::from_center_size(egui::pos2(rect.left() + 12.0, top_cy), Vec2::splat(14.0));
        let icon_fg = if t.has_custom_icon_color {
            t.icon_fg
        } else {
            crate::motion::lerp_color(t.text, t.accent, select_t)
        };
        let dyn_pen_color = preset
            .include_color
            .then(|| to_color32(display_color.sanitized()));
        paint_icon_styled(
            p,
            icon_rect,
            pen_icon(clean.kind),
            icon_fg,
            selected,
            dyn_pen_color,
        );

        let (_, min_s, max_s) = pen_path_size_range(clean.kind);
        let frac = ((clean.size - min_s) / (max_s - min_s).max(f32::EPSILON)).clamp(0.0, 1.0);
        let stroke_w = 1.6 + frac * 3.2;
        let base_color = if preset.include_color {
            display_color.sanitized()
        } else {
            Color::from_rgba8(t.text_muted.r(), t.text_muted.g(), t.text_muted.b(), 255)
        };
        let eff_alpha = if preset.include_color {
            (base_color.a * clean.opacity).clamp(0.22, 1.0)
        } else {
            0.85
        };
        let stroke_c32 = to_color32(base_color.with_alpha(eff_alpha));

        let x0 = rect.left() + 23.0;
        let x1 = rect.right() - 6.0;
        const STEPS: usize = 10;
        let mut pts = Vec::with_capacity(STEPS + 1);
        for i in 0..=STEPS {
            let u = i as f32 / STEPS as f32;
            let px = x0 + (x1 - x0) * u;
            let py = top_cy - (u * std::f32::consts::TAU).sin() * 3.5;
            pts.push(egui::pos2(px, py));
        }
        let hover_bg = crate::motion::lerp_color(t.panel_bg, t.border, 0.45 * hover_t);
        let effective_bg = crate::motion::lerp_color(hover_bg, t.accent_soft, select_t);
        if color_contrast_dist(stroke_c32, effective_bg) < 0.14 {
            let halo_c = if t.is_dark {
                Color32::from_white_alpha(64)
            } else {
                Color32::from_black_alpha(48)
            };
            for pair in pts.windows(2) {
                p.line_segment([pair[0], pair[1]], Stroke::new(stroke_w + 1.6, halo_c));
            }
        }
        for pair in pts.windows(2) {
            p.line_segment([pair[0], pair[1]], Stroke::new(stroke_w, stroke_c32));
        }
        if let (Some(&first_pt), Some(&last_pt)) = (pts.first(), pts.last()) {
            p.circle_filled(first_pt, stroke_w * 0.5, stroke_c32);
            p.circle_filled(last_pt, stroke_w * 0.5, stroke_c32);
        }

        let pt_label = format_preset_pt_size(clean.size);
        let label_fg = crate::motion::lerp_color(t.text_muted, t.accent, select_t);
        let galley = p.layout_no_wrap(pt_label, FontId::proportional(9.5), label_fg);
        let text_pos = egui::pos2(
            rect.center().x - galley.size().x * 0.5,
            rect.bottom() - 8.5 - galley.size().y * 0.5,
        );
        p.galley(text_pos, galley, label_fg);
    }

    let smooth_label = smoothing_value_label(clean.smoothing.effective_strength());
    let opacity_pct = (clean.opacity * 100.0).round() as u8;
    let color_desc = if preset.include_color {
        format_color_label(clean.color)
    } else {
        "Active color".to_string()
    };
    let status_note = if selected && modified_from_saved {
        "\nSelected (currently adjusted — click to restore original preset)"
    } else if selected {
        "\nSelected preset"
    } else {
        "\nClick to apply preset"
    };
    let tip = format!(
        "{} · {} · {opacity_pct}% opacity · Smooth {smooth_label} · {color_desc}{status_note}",
        clean.kind.label(),
        format_preset_pt_size(clean.size),
    );
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tip)
}

struct PresetDockButtonSpec<'a> {
    icon: Icon,
    outer_size: f32,
    icon_size: f32,
    corner_radius: u8,
    enabled: bool,
    allow_reject_click: bool,
    offset_x: f32,
    shake_strength: f32,
    tooltip: &'a str,
}

fn draw_preset_dock_icon_button(
    ui: &mut egui::Ui,
    spec: PresetDockButtonSpec<'_>,
    t: &Tokens,
) -> egui::Response {
    let sense = if spec.enabled || spec.allow_reject_click {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(spec.outer_size), sense);
    let hover_t = if spec.enabled {
        crate::motion::hover_factor(ui.ctx(), resp.id.with("hov"), resp.hovered())
    } else {
        0.0
    };
    let shake_t = crate::motion::clamp01(spec.shake_strength);
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let paint_offset = if spec.offset_x.is_finite() {
            spec.offset_x
        } else {
            0.0
        };
        let paint_rect = rect.translate(Vec2::new(paint_offset, 0.0));
        let base_fill = if spec.enabled {
            crate::motion::lerp_color(Color32::TRANSPARENT, t.border.gamma_multiply(0.45), hover_t)
        } else {
            Color32::TRANSPARENT
        };
        let base_stroke = if spec.enabled {
            crate::motion::lerp_color(
                Color32::TRANSPARENT,
                t.text_muted.gamma_multiply(0.42),
                hover_t,
            )
        } else {
            Color32::TRANSPARENT
        };
        let base_icon = if spec.enabled {
            t.icon_fg
        } else {
            t.icon_fg_muted.gamma_multiply(0.45)
        };
        let (fill, stroke_c, icon_c) =
            crate::motion::lerp_reject_colors(base_fill, base_stroke, base_icon, t, shake_t);
        let radius_f = f32::from(spec.corner_radius);
        let visible_bg = fill != Color32::TRANSPARENT || stroke_c != Color32::TRANSPARENT;
        if visible_bg && radius_f < spec.outer_size * 0.45 {
            crate::squircle::paint_squircle(
                p,
                paint_rect,
                radius_f,
                fill,
                Stroke::new(1.0, stroke_c),
            );
        } else {
            p.rect(
                paint_rect,
                CornerRadius::same(spec.corner_radius),
                fill,
                Stroke::new(1.0, stroke_c),
                StrokeKind::Inside,
            );
        }
        let icon_rect =
            egui::Rect::from_center_size(paint_rect.center(), Vec2::splat(spec.icon_size));
        paint_icon(p, icon_rect, spec.icon, icon_c);
    }
    let resp = if spec.enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    };
    resp.on_hover_text(spec.tooltip)
}

fn step_preset_add_shake(
    dock: &mut ColorDockState,
    kind: PenKind,
    ctx: &egui::Context,
) -> (f32, f32) {
    let Some((shake_kind, rem)) = dock.preset_add_shake else {
        return (0.0, 0.0);
    };
    if shake_kind != kind || !rem.is_finite() || rem <= 0.0 {
        dock.preset_add_shake = None;
        return (0.0, 0.0);
    }
    let dt = crate::motion::sanitize_dt(ctx.input(|i| i.stable_dt));
    let next_rem = (rem - dt).max(0.0);
    if next_rem <= 0.001 {
        dock.preset_add_shake = None;
        return (0.0, 0.0);
    }
    let elapsed_s = (crate::motion::REJECT_SHAKE_DURATION_S - next_rem).max(0.0);
    let Some(sample) = crate::motion::reject_shake_sample(elapsed_s) else {
        dock.preset_add_shake = None;
        return (0.0, 0.0);
    };
    dock.preset_add_shake = Some((kind, next_rem));
    ctx.request_repaint();
    sample
}

fn draw_preset_dock_add_button(
    ui: &mut egui::Ui,
    kind: PenKind,
    total_count: usize,
    can_add: bool,
    duplicate_exists: bool,
    shake: (f32, f32),
    t: &Tokens,
) -> egui::Response {
    let tip = if !can_add {
        format!(
            "Preset limit reached ({MAX_CUSTOM_PRESETS}/{MAX_CUSTOM_PRESETS}) — delete a preset to add another"
        )
    } else if duplicate_exists {
        format!(
            "Current {} settings are already saved as a preset",
            kind.label()
        )
    } else {
        format!(
            "Save current {} settings as a new preset ({total_count}/{MAX_CUSTOM_PRESETS})",
            kind.label()
        )
    };
    draw_preset_dock_icon_button(
        ui,
        PresetDockButtonSpec {
            icon: Icon::Plus,
            outer_size: PRESET_DOCK_ADD_BTN_SIZE,
            icon_size: 16.0,
            corner_radius: (PRESET_DOCK_ADD_BTN_SIZE * 0.5).round() as u8,
            enabled: can_add,
            allow_reject_click: true,
            offset_x: shake.0,
            shake_strength: shake.1,
            tooltip: &tip,
        },
        t,
    )
}

fn draw_preset_dock_delete_button(
    ui: &mut egui::Ui,
    selected_preset_name: Option<&str>,
    t: &Tokens,
) -> egui::Response {
    let tip = match selected_preset_name {
        Some(name) => format!("Delete selected preset ({name})"),
        None => "Delete preset — select a preset first".to_string(),
    };
    draw_preset_dock_icon_button(
        ui,
        PresetDockButtonSpec {
            icon: Icon::Trash,
            outer_size: COLOR_DOCK_PALETTE_BTN_SIZE,
            icon_size: PRESET_DOCK_DELETE_ICON_SIZE,
            corner_radius: COLOR_DOCK_INNER_CORNER_RADIUS,
            enabled: selected_preset_name.is_some(),
            allow_reject_click: false,
            offset_x: 0.0,
            shake_strength: 0.0,
            tooltip: &tip,
        },
        t,
    )
}

#[derive(Clone, Copy, Default)]
struct PresetScrollSnapState {
    pending_offset: Option<f32>,
    goal_offset: Option<f32>,
}

fn step_preset_scroll_snap(
    ui: &egui::Ui,
    scroll_out: &egui::scroll_area::ScrollAreaOutput<()>,
    snap: &mut PresetScrollSnapState,
    stride: f32,
    visible_slots: usize,
) -> bool {
    let area_drag_id = scroll_out.id.with("area");
    let bar_drag_id = scroll_out.id.with(1_usize);
    let (pointer_down, is_wheel_scrolling, dt_raw) = ui.ctx().input(|i| {
        (
            i.pointer.primary_down(),
            i.is_scrolling() || i.smooth_scroll_delta.y.abs() > 0.01,
            i.stable_dt,
        )
    });
    let pointer_over_scroll = ui.rect_contains_pointer(scroll_out.inner_rect);
    let dragging_area = ui.ctx().is_being_dragged(area_drag_id);
    let dragging_bar =
        ui.ctx().is_being_dragged(bar_drag_id) || (pointer_down && pointer_over_scroll);
    let is_dragging_scroll = dragging_area || dragging_bar;

    let max_offset = (scroll_out.content_size.y - scroll_out.inner_rect.height()).max(0.0);
    if max_offset <= 0.5 || visible_slots == 0 || !stride.is_finite() || stride <= 0.0 {
        *snap = PresetScrollSnapState::default();
        return is_dragging_scroll;
    }

    let wheel_active = is_wheel_scrolling && pointer_over_scroll;
    let rubber_banding = scroll_out.state.overscroll().y.abs() > 0.1;

    if dragging_area || dragging_bar || wheel_active || rubber_banding {
        snap.goal_offset = None;
        snap.pending_offset = None;
        if wheel_active && !dragging_area && !dragging_bar {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(160));
        }
        return is_dragging_scroll;
    }

    let vel_y = scroll_out.state.velocity().y;
    if vel_y.abs() >= 0.5 && snap.goal_offset.is_none() {
        return false;
    }

    let cur_offset = scroll_out.state.unclamped_offset().y;
    let target = if let Some(goal) = snap.goal_offset {
        goal.clamp(0.0, max_offset)
    } else {
        let max_slot = ((max_offset + 1.5) / stride).floor().max(0.0);
        let nearest_slot = (cur_offset / stride).round().clamp(0.0, max_slot);
        (nearest_slot * stride).clamp(0.0, max_offset)
    };

    let delta = target - cur_offset;
    let dt = crate::motion::sanitize_dt(dt_raw);
    if delta.abs() <= 0.25 {
        if delta.abs() > 0.001 {
            snap.pending_offset = Some(target);
            ui.ctx().request_repaint();
        }
        snap.goal_offset = None;
    } else if dt <= 0.0 {
        snap.pending_offset = Some(target);
        snap.goal_offset = None;
    } else {
        let alpha = (1.0 - (-20.0 * dt).exp()).clamp(0.0, 1.0);
        snap.pending_offset = Some(cur_offset + delta * alpha);
        ui.ctx().request_repaint();
    }
    false
}

fn draw_preset_dock_divider(ui: &mut egui::Ui, col_w: f32, t: &Tokens) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(col_w, PRESET_DOCK_DIVIDER_H), Sense::hover());
    if ui.is_rect_visible(rect) {
        let y = rect.center().y;
        ui.painter().line_segment(
            [
                egui::pos2(rect.left() + 6.0, y),
                egui::pos2(rect.right() - 6.0, y),
            ],
            Stroke::new(1.0, t.border.gamma_multiply(0.8)),
        );
    }
}

fn draw_preset_dock_column(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    kind: PenKind,
    col_w: f32,
    body_h: f32,
    t: &Tokens,
) -> bool {
    let total_count = app.session.prefs.custom_presets.len();
    let can_add = total_count < MAX_CUSTOM_PRESETS;
    let tool_presets: Vec<CustomPenPreset> = app
        .session
        .prefs
        .custom_presets
        .iter()
        .filter(|p| p.settings.kind == kind)
        .cloned()
        .collect();
    let active_pen = app.session.pen(kind).sanitized();
    let duplicate_exists = tool_presets
        .iter()
        .any(|p| p.has_equivalent_config(&active_pen, true));
    let add_shake = step_preset_add_shake(&mut app.view.color_dock, kind, ui.ctx());
    let selected_id = app.session.active_custom_preset(kind).map(str::to_string);
    let selected_name = selected_id
        .as_deref()
        .and_then(|id| tool_presets.iter().find(|p| p.id == id))
        .map(|p| p.name.clone());

    let (eff_contrast, eff_paper) = crate::effective_doc_ink_context(app);
    let theme = app.session.prefs.theme;
    let want_scroll_bottom = app.view.color_dock.scroll_presets_to_bottom == Some(kind);

    let footer_h = 2.0 + COLOR_DOCK_PALETTE_BTN_SIZE;
    let top_h = (body_h - footer_h - COLOR_DOCK_ITEM_GAP).max(PRESET_DOCK_ADD_BTN_SIZE);
    let stride = PRESET_DOCK_TILE_SIZE.y + PRESET_DOCK_ITEM_GAP;
    let divider_overhead = PRESET_DOCK_DIVIDER_H + PRESET_DOCK_ITEM_GAP * 2.0;
    let scroll_avail_h = (top_h - PRESET_DOCK_ADD_BTN_SIZE - divider_overhead).max(0.0);
    let visible_slots = ((scroll_avail_h + PRESET_DOCK_ITEM_GAP) / stride)
        .floor()
        .max(0.0) as usize;
    let scroll_max_h = if visible_slots == 0 {
        0.0
    } else {
        let exact_slots_h = visible_slots as f32 * PRESET_DOCK_TILE_SIZE.y
            + (visible_slots - 1) as f32 * PRESET_DOCK_ITEM_GAP;
        (exact_slots_h + 1.0).min(scroll_avail_h)
    };

    let mut action: Option<PresetDockAction> = None;
    let mut scroll_dragging = false;

    ui.allocate_ui_with_layout(
        Vec2::new(col_w, top_h),
        egui::Layout::top_down(egui::Align::Center),
        |ui| {
            ui.set_min_size(Vec2::new(col_w, top_h));
            ui.set_max_size(Vec2::new(col_w, top_h));
            ui.spacing_mut().item_spacing = Vec2::new(0.0, PRESET_DOCK_ITEM_GAP);

            if !tool_presets.is_empty() && scroll_max_h > 0.0 {
                let scroll_id = ui.make_persistent_id(("papercraft_dock_presets_scroll", kind));
                let snap_state_id = scroll_id.with("snap_state");
                let mut snap_state = ui
                    .ctx()
                    .data(|d| d.get_temp::<PresetScrollSnapState>(snap_state_id))
                    .unwrap_or_default();
                if want_scroll_bottom && visible_slots > 0 && tool_presets.len() > visible_slots {
                    let bottom_offset =
                        (tool_presets.len().saturating_sub(visible_slots)) as f32 * stride;
                    snap_state.goal_offset = Some(bottom_offset);
                }

                ui.allocate_ui_with_layout(
                    Vec2::new(col_w, scroll_avail_h),
                    egui::Layout::top_down(egui::Align::Center),
                    |ui| {
                        ui.set_min_size(Vec2::new(col_w, scroll_avail_h));
                        ui.set_max_size(Vec2::new(col_w, scroll_avail_h));
                        ui.scope(|ui| {
                            let mut scroll_style = egui::style::ScrollStyle::floating();
                            scroll_style.content_margin = egui::Margin::ZERO;
                            scroll_style.bar_width = 4.0;
                            scroll_style.bar_inner_margin = 1.0;
                            scroll_style.bar_outer_margin = 0.0;
                            scroll_style.fade.strength = 0.0;
                            scroll_style.kinetic.decay_time = 0.08;
                            ui.spacing_mut().scroll = scroll_style;

                            let mut scroll_area = egui::ScrollArea::vertical()
                                .id_salt(("papercraft_dock_presets_scroll", kind))
                                .min_scrolled_height(0.0)
                                .max_height(scroll_max_h)
                                .auto_shrink([false, true])
                                .content_margin(egui::Margin::ZERO)
                                .scroll_source(egui::scroll_area::ScrollSource::ALL)
                                .scroll_bar_visibility(
                                    egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded,
                                );
                            if let Some(offset_y) = snap_state.pending_offset.take() {
                                scroll_area = scroll_area.vertical_scroll_offset(offset_y);
                            }

                            let scroll_out = scroll_area.show(ui, |ui| {
                                ui.set_width(col_w);
                                ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
                                    ui.spacing_mut().item_spacing =
                                        Vec2::new(0.0, PRESET_DOCK_ITEM_GAP);
                                    for preset in &tool_presets {
                                        let disp_color = eff_paper.resolve_ink_color(
                                            theme,
                                            eff_contrast,
                                            preset.settings.color,
                                            matches!(preset.settings.kind, PenKind::Highlighter),
                                        );
                                        let is_selected =
                                            selected_id.as_deref() == Some(&preset.id);
                                        let modified =
                                            is_selected && !preset.matches_pen(&active_pen);
                                        let resp = draw_preset_dock_tile(
                                            ui,
                                            preset,
                                            is_selected,
                                            modified,
                                            disp_color,
                                            t,
                                        );
                                        if resp.clicked() && action.is_none() {
                                            action =
                                                Some(PresetDockAction::Apply(preset.id.clone()));
                                        }
                                    }
                                });
                            });

                            scroll_dragging = step_preset_scroll_snap(
                                ui,
                                &scroll_out,
                                &mut snap_state,
                                stride,
                                visible_slots,
                            );
                            ui.ctx()
                                .data_mut(|d| d.insert_temp(snap_state_id, snap_state));
                        });
                    },
                );
                draw_preset_dock_divider(ui, col_w, t);
            }

            if draw_preset_dock_add_button(
                ui,
                kind,
                total_count,
                can_add,
                duplicate_exists,
                add_shake,
                t,
            )
            .clicked()
                && action.is_none()
            {
                action = Some(if !can_add || duplicate_exists {
                    PresetDockAction::RejectDuplicate
                } else {
                    PresetDockAction::SaveNew
                });
            }
        },
    );

    ui.add_space(2.0);
    if draw_preset_dock_delete_button(ui, selected_name.as_deref(), t).clicked()
        && let Some(id) = selected_id.as_ref()
        && action.is_none()
    {
        action = Some(PresetDockAction::Delete(id.clone()));
    }

    if want_scroll_bottom {
        app.view.color_dock.scroll_presets_to_bottom = None;
    }

    if let Some(act) = action {
        match act {
            PresetDockAction::Apply(id) => {
                if app
                    .session
                    .execute("preset.applyCustom", &json!({ "id": id }))
                    .is_ok()
                {
                    app.view.color_dock.selected_wildcard = None;
                    let target = PaletteTarget::for_pen(kind);
                    let applied_color = app.session.pen(kind).color;
                    if app.view.color_picker.open && app.view.color_picker.target == target {
                        if app.view.color_picker.is_wildcard_mode() {
                            app.view.color_picker.sync_from_color(applied_color);
                        } else {
                            crate::color_picker::commit_palette_name_draft(app);
                            app.view.color_picker.close();
                        }
                    }
                }
            }
            PresetDockAction::SaveNew => {
                let pen = app.session.pen(kind).sanitized();
                let name = format!(
                    "{} · {}",
                    pen.kind.short_label(),
                    format_preset_pt_size(pen.size)
                );
                if app
                    .session
                    .execute(
                        "preset.save",
                        &json!({
                            "name": name,
                            "settings": pen,
                            "include_color": true,
                            "apply_now": true,
                        }),
                    )
                    .is_ok()
                {
                    app.view.color_dock.scroll_presets_to_bottom = Some(kind);
                    app.view.color_dock.preset_add_shake = None;
                } else {
                    app.view.color_dock.preset_add_shake =
                        Some((kind, crate::motion::REJECT_SHAKE_DURATION_S));
                    ui.ctx().request_repaint();
                }
            }
            PresetDockAction::RejectDuplicate => {
                app.view.color_dock.preset_add_shake =
                    Some((kind, crate::motion::REJECT_SHAKE_DURATION_S));
                ui.ctx().request_repaint();
            }
            PresetDockAction::Delete(id) => {
                let _ = app.session.execute("preset.delete", &json!({ "id": id }));
            }
        }
    }
    scroll_dragging
}

fn push_selected_stroke_controls(
    app: &PaperCraftApp,
    ui: &egui::Ui,
    flow: &mut DockFlow<'_>,
    t: &Tokens,
    id: papercraft_doc::StrokeId,
) -> bool {
    let Some(stroke) = app
        .session
        .doc
        .strokes
        .iter()
        .find(|stroke| stroke.id == id)
        .cloned()
    else {
        return false;
    };

    let short_label = stroke.pen.kind.short_label();
    let label_w = crate::theme::studio_row_label_width(
        ui,
        egui::RichText::new(short_label)
            .size(11.5)
            .color(t.text_muted),
    );
    flow.push(label_w, move |_app, ui, t| {
        crate::theme::studio_row_label(
            ui,
            egui::RichText::new(short_label)
                .size(11.5)
                .color(t.text_muted),
            CONTEXT_TRAY_ROW_HEIGHT,
        );
    });
    let (presets, min_size, max_size) = pen_path_size_range(stroke.pen.kind);
    let (eff_contrast, eff_paper) = crate::effective_doc_ink_context(app);
    let display_color = eff_paper.resolve_ink_color(
        app.session.prefs.theme,
        eff_contrast,
        stroke.pen.color,
        stroke.pen.kind == PenKind::Highlighter,
    );
    let cur_size = stroke.pen.size;
    push_path_size_controls(
        flow,
        ("selected_stroke_size_slider", id.0),
        PathSizeSpec {
            presets,
            min: min_size,
            max: max_size,
            current: cur_size,
            display_color,
            preset_tooltip_prefix: "Set selected stroke thickness to ",
            slider_tooltip_prefix: "Adjust selected stroke thickness",
        },
        move |app, next_size, record_history, _persist_size| {
            if !record_history && (next_size - cur_size).abs() < 0.01 {
                return;
            }
            let _ = app.session.execute(
                "stroke.update",
                &json!({ "id": id.0, "size": next_size, "record_history": record_history }),
            );
        },
    );
    true
}

fn push_selected_shape_controls(
    app: &PaperCraftApp,
    ui: &egui::Ui,
    flow: &mut DockFlow<'_>,
    t: &Tokens,
    index: usize,
) -> bool {
    let Some(shape) = app
        .session
        .doc
        .shapes
        .get(index)
        .map(|shape| shape.as_ref().sanitized())
    else {
        return false;
    };
    push_shape_kind_controls(
        flow,
        ui,
        ("toolbar_selected_shape_kind_switch", index),
        Some(shape.kind),
        " (change selected shape)",
        move |app, kind| {
            let _ = app
                .session
                .execute("shape.update", &json!({ "index": index, "kind": kind }));
        },
    );

    let initial_angle = normalized_degrees(shape.angle_degrees);
    flow.push(RULER_ANGLE_CONTROL_WIDTH, move |app, ui, _t| {
        let mut angle_degrees = initial_angle;
        let angle = ui.add_sized(
            Vec2::new(RULER_ANGLE_CONTROL_WIDTH, CONTEXT_TRAY_ROW_HEIGHT),
            egui::DragValue::new(&mut angle_degrees)
                .range(-180.0..=180.0)
                .fixed_decimals(0)
                .suffix("°")
                .speed(1.0),
        );
        let record_history = drag_value_should_record_history(ui.ctx(), &angle);
        if angle.changed() {
            let _ = app.session.execute(
                "shape.update",
                &json!({ "index": index, "angle_degrees": angle_degrees, "record_history": record_history }),
            );
        }
        angle.on_hover_text("Shape angle — double-click to type a value or drag to adjust");
    });

    let curve_enabled = matches!(
        shape.kind,
        ShapeKind::Rectangle | ShapeKind::Triangle | ShapeKind::Polygon
    );
    let initial_curve = shape.curve;
    flow.push(SHAPE_CURVE_CONTROL_WIDTH, move |app, ui, _t| {
        let mut curve_value = initial_curve;
        let curve = ui.add_enabled_ui(curve_enabled, |ui| {
            ui.add_sized(
                Vec2::new(SHAPE_CURVE_CONTROL_WIDTH, CONTEXT_TRAY_ROW_HEIGHT),
                egui::DragValue::new(&mut curve_value)
                    .range(0.0..=128.0)
                    .fixed_decimals(0)
                    .prefix("Curve ")
                    .suffix(" pt")
                    .speed(1.0),
            )
        });
        let record_history = drag_value_should_record_history(ui.ctx(), &curve.inner);
        if curve.inner.changed() {
            let _ = app.session.execute(
                "shape.update",
                &json!({ "index": index, "curve": curve_value, "record_history": record_history }),
            );
        }
        curve.inner.on_hover_text(
            "Curve — rounds rectangle, triangle, and polygon corners. Set 0 for sharp corners.",
        );
    });

    let size_kind = if shape.is_highlighter {
        PenKind::Highlighter
    } else {
        PenKind::FountainPen
    };
    let (presets, min_width, max_width) = pen_path_size_range(size_kind);
    let shape_color = shape.color;
    let shape_width = shape.width;
    let (eff_contrast, eff_paper) = crate::effective_doc_ink_context(app);
    let display_color = if shape_color.a > 0.0 {
        eff_paper.resolve_ink_color(
            app.session.prefs.theme,
            eff_contrast,
            shape_color,
            shape.is_highlighter,
        )
    } else {
        Color::from_rgba8(t.text_muted.r(), t.text_muted.g(), t.text_muted.b(), 255)
    };
    push_path_size_controls(
        flow,
        ("selected_shape_size_slider", index),
        PathSizeSpec {
            presets,
            min: min_width,
            max: max_width,
            current: shape_width,
            display_color,
            preset_tooltip_prefix: "Set selected shape outline to ",
            slider_tooltip_prefix: "Adjust selected shape outline",
        },
        move |app, next_width, record_history, _persist_size| {
            if !record_history && (next_width - shape_width).abs() < 0.01 {
                return;
            }
            let _ = app.session.execute(
                "shape.update",
                &json!({ "index": index, "width": next_width, "record_history": record_history }),
            );
        },
    );
    flow.divider();
    push_shape_line_style_controls(flow, Some(shape.line_style), move |app, style| {
        let _ = app.session.execute(
            "shape.update",
            &json!({ "index": index, "line_style": style }),
        );
    });
    true
}

fn push_selected_text_controls(
    app: &PaperCraftApp,
    ui: &egui::Ui,
    flow: &mut DockFlow<'_>,
    t: &Tokens,
    index: usize,
) -> bool {
    let Some(item) = app
        .session
        .doc
        .texts
        .get(index)
        .map(|item| item.as_ref().sanitized())
    else {
        return false;
    };

    let text_label_w = crate::theme::studio_row_label_width(
        ui,
        egui::RichText::new("Text").size(11.5).color(t.text_muted),
    );
    let full_len = item.text.len();
    let effective_font = item.effective_font_choice_across(0, full_len);
    let font_label = effective_font
        .as_ref()
        .map_or("Mixed", papercraft_doc::TextFontChoice::label)
        .to_string();
    let trigger_w = crate::font_picker::font_trigger_width(ui, &font_label);
    flow.push(
        text_label_w + ZONE_ITEM_SPACING + trigger_w,
        move |app, ui, t| {
            crate::theme::studio_row_label(
                ui,
                egui::RichText::new("Text").size(11.5).color(t.text_muted),
                CONTEXT_TRAY_ROW_HEIGHT,
            );
            crate::font_picker::show_font_picker_trigger(
                app,
                ui,
                ui.make_persistent_id(("selected_text_toolbar_font", index)),
                &font_label,
                crate::FontPickerTarget::SelectedText(index),
                t,
            );
        },
    );

    let initial_size = item.effective_size_across(0, full_len).unwrap_or(item.size);
    flow.push(68.0, move |app, ui, _t| {
        let mut size = initial_size;
        let size_response = ui.add_sized(
            Vec2::new(68.0, CONTEXT_TRAY_ROW_HEIGHT),
            egui::DragValue::new(&mut size)
                .range(MIN_TEXT_SIZE..=MAX_TEXT_SIZE)
                .speed(1.0)
                .suffix(" px"),
        );
        let record_history = drag_value_should_record_history(ui.ctx(), &size_response);
        if size_response.changed() {
            let _ = app.session.execute(
                "text.update",
                &json!({ "index": index, "size": size, "record_history": record_history }),
            );
        }
        size_response.on_hover_text("Text size — larger text stands out more on the page");
    });

    let initial_line_spacing = item.line_spacing;
    flow.push(82.0, move |app, ui, _t| {
        let mut line_spacing = initial_line_spacing;
        let line_resp = ui.add_sized(
            Vec2::new(82.0, CONTEXT_TRAY_ROW_HEIGHT),
            egui::DragValue::new(&mut line_spacing)
                .range(0.8..=3.0)
                .speed(0.05)
                .fixed_decimals(2)
                .prefix("Line ")
                .suffix("×"),
        );
        let record_history = drag_value_should_record_history(ui.ctx(), &line_resp);
        if line_resp.changed() {
            let _ = app.session.execute(
                "text.update",
                &json!({ "index": index, "line_spacing": line_spacing, "record_history": record_history }),
            );
        }
        line_resp.on_hover_text("Line spacing — adjust vertical distance between lines");
    });

    let initial_letter_spacing = item.letter_spacing;
    flow.push(92.0, move |app, ui, _t| {
        let mut letter_spacing = initial_letter_spacing;
        let letter_resp = ui.add_sized(
            Vec2::new(92.0, CONTEXT_TRAY_ROW_HEIGHT),
            egui::DragValue::new(&mut letter_spacing)
                .range(-4.0..=32.0)
                .speed(0.2)
                .fixed_decimals(1)
                .prefix("Letter ")
                .suffix(" px"),
        );
        let record_history = drag_value_should_record_history(ui.ctx(), &letter_resp);
        if letter_resp.changed() {
            let _ = app.session.execute(
                "text.update",
                &json!({ "index": index, "letter_spacing": letter_spacing, "record_history": record_history }),
            );
        }
        letter_resp.on_hover_text("Letter spacing — adjust horizontal space between characters");
    });

    let full_len = item.text.len();
    let (bold_on, italic_on, underline_on, hl_active) = item.style_active_across(0, full_len);
    let has_bullets = item
        .text
        .lines()
        .any(|l| parse_list_line_prefix(l).0 == Some(ListItemKind::Bullet));
    let has_checks = item.text.lines().any(|l| {
        matches!(
            parse_list_line_prefix(l).0,
            Some(ListItemKind::Checkbox { .. })
        )
    });
    let hl_yellow = Color::from_rgba8(0xFE, 0xF0, 0x8A, 0xCC);
    let item_rc = std::rc::Rc::new(item);
    let item_for_rich = std::rc::Rc::clone(&item_rc);
    let hl_is_active = hl_active.is_some();
    push_rich_text_style_bar(
        flow,
        ui,
        ("selected_text_align", index),
        item_rc.alignment,
        bold_on,
        italic_on,
        underline_on,
        hl_is_active,
        has_bullets,
        has_checks,
        move |app, action| {
            let mut updated = (*item_for_rich).clone();
            let mut update_payload = serde_json::Map::new();
            match action {
                RichTextAction::ToggleBold => {
                    updated.toggle_span_style(0, full_len, TextStyleAttr::Bold);
                    update_payload.insert("spans".into(), json!(updated.spans));
                }
                RichTextAction::ToggleItalic => {
                    updated.toggle_span_style(0, full_len, TextStyleAttr::Italic);
                    update_payload.insert("spans".into(), json!(updated.spans));
                }
                RichTextAction::ToggleUnderline => {
                    updated.toggle_span_style(0, full_len, TextStyleAttr::Underline);
                    update_payload.insert("spans".into(), json!(updated.spans));
                }
                RichTextAction::ToggleHighlight => {
                    updated.set_span_highlight(0, full_len, (!hl_is_active).then_some(hl_yellow));
                    update_payload.insert("spans".into(), json!(updated.spans));
                }
                RichTextAction::SetAlignment(align) => {
                    update_payload.insert("alignment".into(), json!(align));
                }
                RichTextAction::ToggleList(want_checkbox) => {
                    let _ = updated.toggle_list_in_range(0, full_len, want_checkbox);
                    update_payload.insert("text".into(), json!(updated.text));
                    update_payload.insert("spans".into(), json!(updated.spans));
                }
            }
            update_payload.insert("index".into(), json!(index));
            let _ = app
                .session
                .execute("text.update", &serde_json::Value::Object(update_payload));
        },
    );

    flow.divider();
    let existing_link = item_rc.primary_link_url();
    let link_active = app.view.text_link_editor_open || existing_link.is_some();
    let existing_for_link = existing_link.clone();
    flow.push(CONTEXT_TRAY_ROW_HEIGHT, move |app, ui, t| {
        if tray_icon_button(ui, Icon::Link, None, link_active, true, t)
            .on_hover_text("Attach or edit a clickable link URL for this text")
            .clicked()
        {
            app.view.text_link_editor_open = !app.view.text_link_editor_open;
            if app.view.text_link_editor_open {
                app.view.text_link_input = existing_for_link.unwrap_or_default();
            }
        }
    });

    if let Some(url) = existing_link {
        flow.push_cohesive(CONTEXT_TRAY_ROW_HEIGHT, move |app, ui, t| {
            if tray_icon_button(ui, Icon::ArrowShape, None, false, true, t)
                .on_hover_text(format!("Open link: {url}"))
                .clicked()
            {
                let _ = crate::open_external_url(app, ui.ctx(), &url);
            }
        });
    }

    if app.view.text_link_editor_open {
        push_inline_link_editor_bar(app, ui, flow, move |app, action| match action {
            LinkEditorAction::Apply(url) => {
                let _ = app
                    .session
                    .execute("text.update", &json!({ "index": index, "link_url": url }));
                app.view.text_link_editor_open = false;
            }
            LinkEditorAction::Clear => {
                let _ = app.session.execute(
                    "text.update",
                    &json!({ "index": index, "clear_link_url": true }),
                );
                app.view.text_link_input.clear();
                app.view.text_link_editor_open = false;
            }
        });
    }
    true
}

#[derive(Clone, Copy)]
enum RichTextAction {
    ToggleBold,
    ToggleItalic,
    ToggleUnderline,
    ToggleHighlight,
    SetAlignment(TextAlignment),
    ToggleList(bool),
}

#[allow(clippy::too_many_arguments)]
fn push_rich_text_style_bar<'a>(
    flow: &mut DockFlow<'a>,
    ui: &egui::Ui,
    align_id_salt: impl egui::AsIdSalt + 'a,
    alignment: TextAlignment,
    bold_active: bool,
    italic_active: bool,
    underline_active: bool,
    highlight_active: bool,
    bullet_active: bool,
    checkbox_active: bool,
    on_action: impl Fn(&mut PaperCraftApp, RichTextAction) + Clone + 'a,
) {
    flow.divider();

    let style_buttons = [
        (
            Icon::Bold,
            bold_active,
            "Bold — highlight text or apply to the text box",
            RichTextAction::ToggleBold,
        ),
        (
            Icon::Italic,
            italic_active,
            "Italic — highlight text or apply to the text box",
            RichTextAction::ToggleItalic,
        ),
        (
            Icon::Underline,
            underline_active,
            "Underline — highlight text or apply to the text box",
            RichTextAction::ToggleUnderline,
        ),
        (
            Icon::Highlighter,
            highlight_active,
            "Highlight — tint selected text with a soft marker background",
            RichTextAction::ToggleHighlight,
        ),
    ];
    for (idx, (icon, active, tip, action)) in style_buttons.into_iter().enumerate() {
        let cb = on_action.clone();
        let draw_fn = move |app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens| {
            if tray_icon_button(ui, icon, None, active, true, t)
                .on_hover_text(tip)
                .clicked()
            {
                cb(app, action);
            }
        };
        if idx == 0 {
            flow.push(CONTEXT_TRAY_ROW_HEIGHT, draw_fn);
        } else {
            flow.push_cohesive(CONTEXT_TRAY_ROW_HEIGHT, draw_fn);
        }
    }

    flow.divider();
    let align_opts = [
        SwitchOption::new(Some(Icon::AlignLeft), None, "Align left", true),
        SwitchOption::new(Some(Icon::AlignCenter), None, "Align center", true),
        SwitchOption::new(Some(Icon::AlignRight), None, "Align right", true),
    ];
    let align_w = segmented_switch_width(ui, &align_opts, SwitchLayout::TrayCompact);
    let align_idx = match alignment {
        TextAlignment::Left => 0,
        TextAlignment::Center => 1,
        TextAlignment::Right => 2,
    };
    let cb_align = on_action.clone();
    flow.push(align_w, move |app, ui, t| {
        let opts = [
            SwitchOption::new(Some(Icon::AlignLeft), None, "Align left", true),
            SwitchOption::new(Some(Icon::AlignCenter), None, "Align center", true),
            SwitchOption::new(Some(Icon::AlignRight), None, "Align right", true),
        ];
        let (clicked_align, _) = segmented_switch(
            ui,
            align_id_salt,
            &opts,
            Some(align_idx),
            SwitchLayout::TrayCompact,
            t,
        );
        if let Some(idx) = clicked_align {
            let next = match idx {
                0 => TextAlignment::Left,
                1 => TextAlignment::Center,
                _ => TextAlignment::Right,
            };
            cb_align(app, RichTextAction::SetAlignment(next));
        }
    });

    let cb_bullet = on_action.clone();
    flow.push(CONTEXT_TRAY_ROW_HEIGHT, move |app, ui, t| {
        if tray_icon_button(ui, Icon::ListView, None, bullet_active, true, t)
            .on_hover_text("Bullet list — toggle bullet prefixes on selected or all lines")
            .clicked()
        {
            cb_bullet(app, RichTextAction::ToggleList(false));
        }
    });
    flow.push_cohesive(CONTEXT_TRAY_ROW_HEIGHT, move |app, ui, t| {
        if tray_icon_button(ui, Icon::CheckList, None, checkbox_active, true, t)
            .on_hover_text("Checklist — toggle clickable [ ] / [x] tasks on lines")
            .clicked()
        {
            on_action(app, RichTextAction::ToggleList(true));
        }
    });
}

enum LinkEditorAction {
    Apply(String),
    Clear,
}

fn inline_link_editor_widths(
    ui: &egui::Ui,
    text_link_input: &str,
    max_content_w: f32,
) -> (Option<String>, f32, f32) {
    let normalized = sanitize_link_url(text_link_input);
    let apply_w = tray_icon_button_width(ui, "Apply");
    let extra_btns = if normalized.is_some() { 2 } else { 1 };
    let chrome_w =
        apply_w + (extra_btns as f32) * CONTEXT_TRAY_ROW_HEIGHT + (extra_btns as f32 + 1.0) * 4.0;
    let full_bar_w = 190.0 + chrome_w;
    let alloc_w = full_bar_w.min(max_content_w.max(120.0));
    let input_w = (alloc_w - chrome_w).clamp(64.0, 190.0);
    let bar_w = input_w + chrome_w;
    (normalized, input_w, bar_w)
}

fn push_inline_link_editor_bar<'a>(
    app: &PaperCraftApp,
    ui: &egui::Ui,
    flow: &mut DockFlow<'a>,
    on_action: impl FnOnce(&mut PaperCraftApp, LinkEditorAction) + 'a,
) {
    flow.divider();
    let max_content_w = flow.max_content_w;
    if max_content_w < 230.0 {
        let on_action_slot = std::rc::Rc::new(std::cell::Cell::new(Some(on_action)));
        let on_action_input = on_action_slot.clone();
        let row_input_w = max_content_w.max(96.0);
        flow.push(row_input_w, move |app, ui, _t| {
            let edit_resp = ui.add_sized(
                Vec2::new(row_input_w, CONTEXT_TRAY_ROW_HEIGHT),
                egui::TextEdit::singleline(&mut app.view.text_link_input)
                    .id(egui::Id::unique("papercraft_text_dock_link_url_input"))
                    .margin(egui::Margin::symmetric(8, 2))
                    .align(egui::Align2::LEFT_CENTER)
                    .hint_text("Enter URL..."),
            );
            crate::record_text_edit_snapshot(
                ui.ctx(),
                &edit_resp,
                &app.view.text_link_input,
                false,
                false,
            );
            if edit_resp.lost_focus()
                && ui.input(|i| i.key_pressed(egui::Key::Enter))
                && let Some(url) = sanitize_link_url(&app.view.text_link_input)
                && let Some(cb) = on_action_input.take()
            {
                cb(app, LinkEditorAction::Apply(url));
            }
        });
        let normalized = sanitize_link_url(&app.view.text_link_input);
        let apply_w = tray_icon_button_width(ui, "Apply");
        let extra_btns = if normalized.is_some() { 2 } else { 1 };
        let btns_w =
            (apply_w + (extra_btns as f32) * CONTEXT_TRAY_ROW_HEIGHT + (extra_btns as f32) * 4.0)
                .min(row_input_w);
        flow.group();
        flow.push(btns_w, move |app, ui, t| {
            ui.horizontal(|ui| {
                ui.spacing_mut().interact_size.y = CONTEXT_TRAY_ROW_HEIGHT;
                ui.spacing_mut().item_spacing.x = 4.0;
                let normalized = sanitize_link_url(&app.view.text_link_input);
                if tray_icon_button(
                    ui,
                    Icon::Check,
                    Some("Apply"),
                    false,
                    normalized.is_some(),
                    t,
                )
                .on_hover_text("Apply link URL (Enter)")
                .clicked()
                    && let Some(url) = normalized.clone()
                    && let Some(cb) = on_action_slot.take()
                {
                    cb(app, LinkEditorAction::Apply(url));
                }
                if let Some(url) = normalized
                    && tray_icon_button(ui, Icon::ArrowShape, None, false, true, t)
                        .on_hover_text(format!("Test link: {url}"))
                        .clicked()
                {
                    let _ = crate::open_external_url(app, ui.ctx(), &url);
                }
                if tray_icon_button(ui, Icon::Close, None, false, true, t)
                    .on_hover_text("Remove link / close link editor")
                    .clicked()
                    && let Some(cb) = on_action_slot.take()
                {
                    cb(app, LinkEditorAction::Clear);
                }
            });
        });
        return;
    }

    let (_, _, bar_w) = inline_link_editor_widths(ui, &app.view.text_link_input, max_content_w);
    flow.push(bar_w, move |app, ui, t| {
        if let Some(action) = draw_inline_link_editor_bar(app, ui, t, max_content_w) {
            on_action(app, action);
        }
    });
}

fn draw_inline_link_editor_bar(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    t: &Tokens,
    max_content_w: f32,
) -> Option<LinkEditorAction> {
    let mut action = None;
    let (_, input_w, bar_w) =
        inline_link_editor_widths(ui, &app.view.text_link_input, max_content_w);
    let alloc_w = bar_w.min(ui.max_rect().width().max(120.0));
    ui.allocate_ui_with_layout(
        Vec2::new(alloc_w, CONTEXT_TRAY_ROW_HEIGHT),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.spacing_mut().interact_size.y = CONTEXT_TRAY_ROW_HEIGHT;
            ui.spacing_mut().item_spacing.x = 4.0;
            let edit_resp = ui.add_sized(
                Vec2::new(input_w, CONTEXT_TRAY_ROW_HEIGHT),
                egui::TextEdit::singleline(&mut app.view.text_link_input)
                    .id(egui::Id::unique("papercraft_text_dock_link_url_input"))
                    .margin(egui::Margin::symmetric(8, 2))
                    .align(egui::Align2::LEFT_CENTER)
                    .hint_text("Enter URL..."),
            );
            crate::record_text_edit_snapshot(
                ui.ctx(),
                &edit_resp,
                &app.view.text_link_input,
                false,
                false,
            );
            let normalized = sanitize_link_url(&app.view.text_link_input);
            let enter_apply =
                edit_resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let apply_clicked = tray_icon_button(
                ui,
                Icon::Check,
                Some("Apply"),
                false,
                normalized.is_some(),
                t,
            )
            .on_hover_text("Apply link URL (Enter)")
            .clicked();
            if (apply_clicked || enter_apply)
                && let Some(url) = normalized.clone()
            {
                action = Some(LinkEditorAction::Apply(url));
            }
            if let Some(url) = normalized
                && tray_icon_button(ui, Icon::ArrowShape, None, false, true, t)
                    .on_hover_text(format!("Test link: {url}"))
                    .clicked()
            {
                let _ = crate::open_external_url(app, ui.ctx(), &url);
            }
            if tray_icon_button(ui, Icon::Close, None, false, true, t)
                .on_hover_text("Remove link / close link editor")
                .clicked()
            {
                action = Some(LinkEditorAction::Clear);
            }
        },
    );
    action
}

fn push_selected_image_controls(
    app: &PaperCraftApp,
    ui: &egui::Ui,
    flow: &mut DockFlow<'_>,
    t: &Tokens,
    index: usize,
) -> bool {
    let Some(image) = app.session.doc.images.get(index) else {
        return false;
    };
    let is_math = image.is_math();
    let section_label = if is_math { "Math" } else { "Image" };
    let label_w = crate::theme::studio_row_label_width(
        ui,
        egui::RichText::new(section_label)
            .size(11.5)
            .color(t.text_muted),
    );
    let initial_angle = image.angle_degrees;
    flow.push(label_w + ZONE_ITEM_SPACING + 92.0, move |app, ui, t| {
        crate::theme::studio_row_label(
            ui,
            egui::RichText::new(section_label).size(11.5).color(t.text_muted),
            CONTEXT_TRAY_ROW_HEIGHT,
        );
        let mut angle = initial_angle;
        let angle_resp = ui.add_sized(
            Vec2::new(92.0, CONTEXT_TRAY_ROW_HEIGHT),
            egui::DragValue::new(&mut angle)
                .range(-180.0..=180.0)
                .speed(1.0)
                .fixed_decimals(0)
                .prefix("Angle ")
                .suffix("°"),
        );
        let record_history = drag_value_should_record_history(ui.ctx(), &angle_resp);
        if angle_resp.changed() {
            let _ = app.session.execute(
                "image.update",
                &json!({ "index": index, "angle_degrees": angle, "record_history": record_history }),
            );
        }
        angle_resp.on_hover_text("Rotate selected item around its center");
    });
    true
}

fn push_selection_controls<'a>(
    app: &PaperCraftApp,
    ui: &egui::Ui,
    flow: &mut DockFlow<'a>,
    t: &Tokens,
    selected: &'a [crate::SelectedObject],
) -> bool {
    let shown = if selected.len() > 1 {
        push_multi_selection_controls(app, ui, flow, t, selected);
        true
    } else {
        match selected.first().copied() {
            Some(crate::SelectedObject::Stroke(id)) => {
                push_selected_stroke_controls(app, ui, flow, t, id)
            }
            Some(crate::SelectedObject::Shape(index)) => {
                push_selected_shape_controls(app, ui, flow, t, index)
            }
            Some(crate::SelectedObject::Text(index)) => {
                push_selected_text_controls(app, ui, flow, t, index)
            }
            Some(crate::SelectedObject::Image(index)) => {
                push_selected_image_controls(app, ui, flow, t, index)
            }
            None => false,
        }
    };
    if shown {
        flow.divider();
        push_snap_toggle_button(app, ui, flow);
        flow.divider();
        push_select_mode_switch(app, ui, flow, false, "toolbar_selection_mode_switch");
    }
    shown
}

fn selected_object_color(app: &PaperCraftApp, object: crate::SelectedObject) -> Option<Color> {
    match object {
        crate::SelectedObject::Stroke(id) => app
            .session
            .doc
            .strokes
            .iter()
            .find(|stroke| stroke.id == id)
            .map(|stroke| stroke.pen.color),
        crate::SelectedObject::Shape(index) => {
            app.session.doc.shapes.get(index).and_then(|shape| {
                if shape.color.a > 0.0 {
                    Some(shape.color)
                } else {
                    shape.fill_color.filter(|c| c.a > 0.0)
                }
            })
        }
        crate::SelectedObject::Text(index) => {
            app.session.doc.texts.get(index).map(|item| item.color)
        }
        crate::SelectedObject::Image(index) => app
            .session
            .doc
            .images
            .get(index)
            .and_then(|im| im.math_equation())
            .map(|math| math.color),
    }
}

fn push_multi_selection_controls<'a>(
    app: &PaperCraftApp,
    ui: &egui::Ui,
    flow: &mut DockFlow<'a>,
    t: &Tokens,
    selected: &'a [crate::SelectedObject],
) {
    if selected.is_empty() {
        return;
    }

    let all_shapes = selected
        .iter()
        .all(|object| matches!(object, crate::SelectedObject::Shape(_)));
    if all_shapes {
        let mut common_kind = None;
        let mut kinds_match = true;
        for object in selected {
            let crate::SelectedObject::Shape(index) = object else {
                kinds_match = false;
                continue;
            };
            let Some(shape) = app.session.doc.shapes.get(*index) else {
                kinds_match = false;
                continue;
            };
            match common_kind {
                None => common_kind = Some(shape.kind),
                Some(kind) if kind == shape.kind => {}
                Some(_) => kinds_match = false,
            }
        }
        let active_kind = if kinds_match { common_kind } else { None };
        let label_w = crate::theme::studio_row_label_width(
            ui,
            egui::RichText::new("Format").size(11.5).color(t.text_muted),
        );
        flow.push(label_w, |_app, ui, t| {
            crate::theme::studio_row_label(
                ui,
                egui::RichText::new("Format").size(11.5).color(t.text_muted),
                CONTEXT_TRAY_ROW_HEIGHT,
            );
        });
        push_shape_kind_controls(
            flow,
            ui,
            "toolbar_multi_shape_kind_switch",
            active_kind,
            " (convert all selected shapes)",
            move |app, kind| {
                let targets = selected_targets_json(selected);
                let _ = app.session.execute(
                    "selection.update",
                    &json!({ "targets": targets, "shape_kind": kind }),
                );
            },
        );
        flow.divider();
        let common_line_style = {
            let mut first = None;
            let mut all_match = true;
            for object in selected {
                let crate::SelectedObject::Shape(idx) = object else {
                    all_match = false;
                    continue;
                };
                let Some(s) = app.session.doc.shapes.get(*idx) else {
                    all_match = false;
                    continue;
                };
                match first {
                    None => first = Some(s.line_style),
                    Some(ls) if ls == s.line_style => {}
                    Some(_) => all_match = false,
                }
            }
            if all_match { first } else { None }
        };
        push_shape_line_style_controls(flow, common_line_style, move |app, style| {
            let targets = selected_targets_json(selected);
            let _ = app.session.execute(
                "selection.update",
                &json!({ "targets": targets, "line_style": style }),
            );
        });
    } else {
        let label = format!("{} selected", selected.len());
        let label_w = crate::theme::studio_row_label_width(
            ui,
            egui::RichText::new(&label).size(11.5).color(t.text_muted),
        );
        flow.push(label_w, move |_app, ui, t| {
            crate::theme::studio_row_label(
                ui,
                egui::RichText::new(label).size(11.5).color(t.text_muted),
                CONTEXT_TRAY_ROW_HEIGHT,
            );
        });
    }
}

fn push_eraser_quick_bar(app: &PaperCraftApp, ui: &egui::Ui, flow: &mut DockFlow<'_>) {
    let is_stroke = app.session.eraser_mode == EraserMode::StrokeEraser;
    let stroke_desc = EraserMode::StrokeEraser.description();
    let precision_desc = EraserMode::PrecisionEraser.description();
    let labeled_options = [
        SwitchOption::new(Some(Icon::StrokeEraser), Some("Stroke"), stroke_desc, true),
        SwitchOption::new(
            Some(Icon::PrecisionEraser),
            Some("Precision"),
            precision_desc,
            true,
        ),
    ];
    let labeled_w = segmented_switch_width(ui, &labeled_options, SwitchLayout::TrayCompact);
    let compact_icons_only = flow.max_content_w < 196.0 || labeled_w > flow.max_content_w;
    let switch_w = if compact_icons_only {
        let icon_opts = [
            SwitchOption::new(Some(Icon::StrokeEraser), None, stroke_desc, true),
            SwitchOption::new(Some(Icon::PrecisionEraser), None, precision_desc, true),
        ];
        segmented_switch_width(ui, &icon_opts, SwitchLayout::TrayCompact)
    } else {
        labeled_w
    };
    flow.push(switch_w, move |app, ui, t| {
        let label_stroke = (!compact_icons_only).then_some("Stroke");
        let label_precision = (!compact_icons_only).then_some("Precision");
        let opts = [
            SwitchOption::new(Some(Icon::StrokeEraser), label_stroke, stroke_desc, true),
            SwitchOption::new(
                Some(Icon::PrecisionEraser),
                label_precision,
                precision_desc,
                true,
            ),
        ];
        let (clicked, _) = segmented_switch(
            ui,
            "toolbar_eraser_mode_switch",
            &opts,
            Some(usize::from(!is_stroke)),
            SwitchLayout::TrayCompact,
            t,
        );
        if let Some(idx) = clicked {
            let mode = if idx == 0 {
                "StrokeEraser"
            } else {
                "PrecisionEraser"
            };
            let _ = app
                .session
                .execute("eraser.setSettings", &json!({ "mode": mode }));
        }
    });

    let eraser_sizes: [(&str, f32, f32); 3] = [
        ("Small (12 px)", 12.0, 3.5),
        ("Medium (28 px)", 28.0, 6.1),
        ("Large (56 px)", 56.0, 9.0),
    ];
    let live_eraser_size = Rc::new(Cell::new(app.session.eraser_size));
    for (idx, (label, preset_size, icon_r)) in eraser_sizes.into_iter().enumerate() {
        let live = Rc::clone(&live_eraser_size);
        let draw_fn = move |app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens| {
            let (rect, resp) = allocate_size_tile(ui);
            if resp.clicked() {
                live.set(preset_size);
                let _ = app
                    .session
                    .execute("eraser.setSettings", &json!({ "size": preset_size }));
                ui.ctx().request_repaint();
            }
            let selected = (live.get() - preset_size).abs() < 4.0;
            let select_t = paint_size_tile_bg(ui, rect, &resp, t, selected);
            let ring_c = crate::motion::lerp_color(t.text_muted, t.accent, select_t);
            ui.painter()
                .circle(rect.center(), icon_r, t.field_bg, Stroke::new(1.7, ring_c));
            let _ = resp.on_hover_text(format!("Set eraser diameter to {label}"));
        };
        if idx == 0 {
            flow.push(CONTEXT_TRAY_TILE_SIZE, draw_fn);
        } else {
            flow.push_cohesive(CONTEXT_TRAY_TILE_SIZE, draw_fn);
        }
    }
    flow.divider();
    let hl_only = app.session.eraser_highlighter_only;
    flow.push(
        tray_icon_button_width(ui, "Highlighter only"),
        move |app, ui, t| {
            if tray_icon_button(
                ui,
                Icon::Highlighter,
                Some("Highlighter only"),
                hl_only,
                true,
                t,
            )
            .on_hover_text(
                "Highlighter only — erases highlighter strokes while leaving pen and pencil ink untouched",
            )
            .clicked()
            {
                let _ = app.session.execute(
                    "eraser.setSettings",
                    &json!({ "highlighter_only": !app.session.eraser_highlighter_only }),
                );
                ui.ctx().request_repaint();
            }
        },
    );
}

fn push_pen_quick_bar(
    app: &PaperCraftApp,
    ui: &egui::Ui,
    flow: &mut DockFlow<'_>,
    kind: PenKind,
    show_highlighter_modes: bool,
) {
    let pen = app.session.pen(kind).clone();

    if kind == PenKind::Highlighter && show_highlighter_modes {
        let is_freehand = app.session.highlighter_mode == HighlighterMode::Freehand;
        let freehand_tip = format!(
            "{}\n{}",
            HighlighterMode::Freehand.label(),
            HighlighterMode::Freehand.description()
        );
        let straight_tip = format!(
            "{}\n{}",
            HighlighterMode::Straight.label(),
            HighlighterMode::Straight.description()
        );
        let options = [
            SwitchOption::new(Some(Icon::HighlighterFreehand), None, &freehand_tip, true),
            SwitchOption::new(Some(Icon::HighlighterStraight), None, &straight_tip, true),
        ];
        let switch_w = segmented_switch_width(ui, &options, SwitchLayout::TrayCompact);
        flow.push(switch_w, move |app, ui, t| {
            let opts = [
                SwitchOption::new(Some(Icon::HighlighterFreehand), None, &freehand_tip, true),
                SwitchOption::new(Some(Icon::HighlighterStraight), None, &straight_tip, true),
            ];
            let (clicked, _) = segmented_switch(
                ui,
                "toolbar_highlighter_mode_switch",
                &opts,
                Some(usize::from(!is_freehand)),
                SwitchLayout::TrayCompact,
                t,
            );
            if let Some(idx) = clicked {
                let mode = if idx == 0 { "Freehand" } else { "Straight" };
                let _ = app
                    .session
                    .execute("highlighter.setSettings", &json!({ "mode": mode }));
            }
        });
        flow.divider();
    }

    let (presets, min_size, max_size) = pen_path_size_range(kind);
    let (eff_contrast, eff_paper) = crate::effective_doc_ink_context(app);
    let disp_color = eff_paper.resolve_ink_color(
        app.session.prefs.theme,
        eff_contrast,
        pen.color,
        matches!(pen.kind, papercraft_doc::PenKind::Highlighter),
    );
    let cur_size = pen.size;
    push_path_size_controls(
        flow,
        ("pen_size_slider", kind),
        PathSizeSpec {
            presets,
            min: min_size,
            max: max_size,
            current: cur_size,
            display_color: disp_color,
            preset_tooltip_prefix: "Set stroke thickness to ",
            slider_tooltip_prefix: "Adjust stroke thickness",
        },
        move |app, next_size, _record_history, persist_size| {
            if !persist_size && (next_size - cur_size).abs() < 0.01 {
                return;
            }
            let _ = app.session.execute(
                "pen.setSettings",
                &json!({ "kind": kind, "size": next_size, "persist_size": persist_size }),
            );
        },
    );

    if show_highlighter_modes {
        let eff_strength = pen.smoothing.effective_strength();
        let sm_label = smoothing_value_label(eff_strength);
        let sm_tip = format!(
            "Stroke smoothing ({}) — {}\nClick to adjust or disable for faster sharp turns.",
            sm_label,
            papercraft_doc::SmoothingConfig::strength_guidance(eff_strength)
        );
        let btn_w = tray_icon_button_width(ui, &sm_label);
        let is_open = app.view.smoothing_popover_open;
        flow.divider();
        flow.push(btn_w, move |app, ui, t| {
            let resp = tray_icon_button(ui, Icon::Stabilizer, Some(&sm_label), is_open, true, t)
                .on_hover_text(sm_tip);
            if app.view.smoothing_popover_open {
                app.view.smoothing_popover_anchor = Some(resp.rect);
            }
            if resp.clicked() {
                app.view.smoothing_popover_open = !app.view.smoothing_popover_open;
                app.view.smoothing_popover_anchor = Some(resp.rect);
                app.view.snap_popover_open = false;
                app.view.elements_popover_open = false;
                app.view.color_picker.close();
            }
        });
    }
}

fn draw_center_zone(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    ui.spacing_mut().item_spacing.x = ZONE_ITEM_SPACING;
    draw_tool_section(app, ui, t);
}

fn draw_clear_page_button(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    let read_only = app.session.is_read_only();
    let has_content = !app.session.doc.strokes.is_empty()
        || !app.session.doc.texts.is_empty()
        || !app.session.doc.shapes.is_empty()
        || !app.session.doc.images.is_empty();
    if toolbar_thin_icon_button(
        ui,
        Icon::ClearPage,
        None,
        false,
        !read_only && has_content,
        t,
    )
    .on_hover_text(if read_only {
        "Clear page is disabled in Read-Only mode"
    } else {
        "Clear all ink, inserted text, images, and shapes from active page (can be undone)"
    })
    .clicked()
    {
        crate::canvas::commit_pending_text(app);
        if app.session.execute("page.clear", &json!({})).is_ok() {
            app.view.clear_selection();
            app.view.text_editing = false;
            app.view.text_edit_index = None;
            app.view.text_link_editor_open = false;
            app.view.text_link_draft = None;
            app.view.text_link_input.clear();
            app.view.text_style_open = false;
        }
    }
}

fn draw_export_button(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    let export_active = app.view.active_modal == Some(crate::modal::ActiveModal::Export);
    if toolbar_thin_icon_button(ui, Icon::Export, None, export_active, true, t)
        .on_hover_text("Export or print notebook (PDF, PNG, SVG, Print, .pcraft)")
        .clicked()
    {
        if export_active {
            crate::modal::close(app);
        } else {
            app.view.export_print_mode = false;
            crate::modal::open(app, crate::modal::ActiveModal::Export);
        }
    }
}

fn draw_right_utility_controls(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    ui.spacing_mut().item_spacing.x = ZONE_ITEM_SPACING;
    draw_clear_page_button(app, ui, t);
    hairline_divider(ui, t);
    draw_export_button(app, ui, t);
}

fn draw_settings_edge_button_sized(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    edge: SidebarEdge,
    size: SidebarEdgeSize,
    t: &Tokens,
) {
    #[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
    let has_update = app.updater.has_actionable_update();
    #[cfg(any(target_arch = "wasm32", target_os = "android"))]
    let has_update = false;

    let settings_tip = if has_update {
        "Settings (Shortcut: S)\nPen shortcuts, studio appearance, system info, and an available app update."
    } else {
        "Settings (Shortcut: S)\nPen shortcuts, studio appearance, and system info."
    };
    let settings_resp = sidebar_edge_button_sized(
        ui,
        SidebarEdgeButtonSpec {
            edge,
            icon: Icon::Settings,
            label: "",
            max_width: None,
            open: app.view.inspector_open,
            enabled: true,
        },
        size,
        t,
    )
    .on_hover_text(settings_tip);
    if ui.is_rect_visible(settings_resp.rect) {
        let hov_t = crate::motion::hover_factor(
            ui.ctx(),
            settings_resp.id.with("dot_hov"),
            settings_resp.hovered(),
        );
        let open_t = crate::motion::hover_factor(
            ui.ctx(),
            settings_resp.id.with("dot_open"),
            app.view.inspector_open,
        );
        let update_t =
            crate::motion::hover_factor(ui.ctx(), settings_resp.id.with("dot_update"), has_update);
        let rest_ring = crate::motion::lerp_color(t.header_bg, t.header_control_hover, hov_t);
        let ring_bg = crate::motion::lerp_color(rest_ring, t.header_active_bg, open_t);
        if update_t > 0.01 {
            let dot_c = egui::pos2(
                settings_resp.rect.right() - 7.0,
                settings_resp.rect.top() + 6.5,
            );
            let badge_dot = if t.is_dark && !t.has_custom_icon_color {
                t.accent
            } else {
                crate::motion::lerp_color(t.header_fg, t.header_active_fg, open_t)
            };
            ui.painter()
                .circle_filled(dot_c, 4.2, ring_bg.gamma_multiply(update_t));
            ui.painter()
                .circle_filled(dot_c, 3.0, badge_dot.gamma_multiply(update_t));
        }
        let summary = app.session.sync_status_summary();
        let status_dot = if summary.viewing_cloud {
            crate::account_modal::header_status_dot_color(summary.connection, t)
        } else if !t.is_dark {
            crate::motion::lerp_color(t.header_fg, t.header_active_fg, open_t)
        } else {
            t.accent
        };
        let dot_x = match edge {
            SidebarEdge::Right => settings_resp.rect.right() - 8.5,
            SidebarEdge::Left => settings_resp.rect.left() + 23.5,
        };
        let dot_c = egui::pos2(dot_x, settings_resp.rect.bottom() - 7.5);
        ui.painter().circle_filled(dot_c, 4.2, ring_bg);
        ui.painter().circle_filled(dot_c, 3.0, status_dot);
    }
    if settings_resp.clicked() {
        crate::toggle_inspector_sidebar(app, crate::safe_viewport_rect(app, ui.ctx()).width());
    }
}

fn draw_settings_edge_button(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    draw_settings_edge_button_sized(app, ui, SidebarEdge::Right, SidebarEdgeSize::Toolbar, t);
}

fn push_ruler_angle_control(app: &PaperCraftApp, flow: &mut DockFlow<'_>) {
    let initial_angle = if app.view.ruler_angle.is_finite() {
        normalized_degrees(app.view.ruler_angle.to_degrees())
    } else {
        0.0
    };
    flow.push(RULER_ANGLE_CONTROL_WIDTH, move |app, ui, _t| {
        let mut angle_degrees = initial_angle;
        let response = ui.add_sized(
            Vec2::new(RULER_ANGLE_CONTROL_WIDTH, CONTEXT_TRAY_ROW_HEIGHT),
            egui::DragValue::new(&mut angle_degrees)
                .range(-180.0..=180.0)
                .fixed_decimals(0)
                .suffix("°")
                .speed(1.0),
        );
        if response.changed() && angle_degrees.is_finite() {
            app.view.ruler_angle = angle_degrees.to_radians();
            crate::canvas::sync_ruler_dimensions_for_camera(app);
            let center = crate::canvas::clamp_ruler_center(
                app,
                Point::new(app.view.ruler_center[0], app.view.ruler_center[1]),
            );
            app.view.ruler_center = [center.x, center.y];
        }
        response.on_hover_text(
            "Ruler angle in degrees — double-click to type a value or drag to adjust",
        );
    });
}

pub(crate) fn draft_text_range(app: &PaperCraftApp) -> (Option<(usize, usize)>, usize, usize) {
    let len = app.view.text_draft.len();
    let sel = app
        .view
        .text_selection_bytes
        .and_then(|[a, b]| (app.view.text_editing && a < b && b <= len).then_some((a, b)));
    let (start, end) = sel.unwrap_or((0, len));
    (sel, start, end)
}

pub(crate) fn draft_text_snapshot(app: &PaperCraftApp) -> TextItem {
    TextItem {
        text: app.view.text_draft.clone(),
        size: app.view.text_size_draft,
        color: app.view.text_color_draft,
        font: app.view.text_font_draft,
        font_family: app.view.text_font_family_draft.clone(),
        alignment: app.view.text_alignment_draft,
        spans: app.view.text_spans_draft.clone(),
        ..TextItem::default()
    }
}

fn apply_draft_text_span_or_box(
    app: &mut PaperCraftApp,
    set_box: impl FnOnce(&mut crate::ViewState),
    mutate_spans: impl FnOnce(&mut TextItem, usize, usize, bool),
) {
    let len = app.view.text_draft.len();
    let partial = draft_text_range(app)
        .0
        .filter(|&(a, b)| !(a == 0 && b == len));
    let mut item = draft_text_snapshot(app);
    if let Some((a, b)) = partial {
        mutate_spans(&mut item, a, b, true);
    } else {
        set_box(&mut app.view);
        if len > 0 {
            mutate_spans(&mut item, 0, len, false);
        }
    }
    app.view.text_spans_draft = item.spans;
}

pub(crate) fn apply_draft_text_font_choice(
    app: &mut PaperCraftApp,
    fallback: TextFont,
    choice: papercraft_doc::TextFontChoice,
) {
    let family = choice.system_family().map(str::to_string);
    apply_draft_text_span_or_box(
        app,
        move |v| {
            v.text_font_draft = fallback;
            v.text_font_family_draft = family;
        },
        move |item, a, b, is_partial| {
            item.set_span_font_choice(a, b, is_partial.then_some(choice));
        },
    );
}

#[allow(dead_code)]
pub(crate) fn apply_draft_text_font(app: &mut PaperCraftApp, font: TextFont) {
    apply_draft_text_font_choice(app, font, papercraft_doc::TextFontChoice::BuiltIn(font));
}

pub(crate) fn apply_draft_text_size(app: &mut PaperCraftApp, size: f32) {
    let clamped = if size.is_finite() {
        size.clamp(MIN_TEXT_SIZE, MAX_TEXT_SIZE)
    } else {
        24.0
    };
    apply_draft_text_span_or_box(
        app,
        |v| v.text_size_draft = clamped,
        |item, a, b, is_partial| {
            item.set_span_size(a, b, is_partial.then_some(clamped));
        },
    );
}

pub(crate) fn apply_draft_text_color(app: &mut PaperCraftApp, color: Color) {
    let clean = color.sanitized();
    apply_draft_text_span_or_box(
        app,
        |v| v.text_color_draft = clean,
        |item, a, b, is_partial| {
            item.set_span_color(a, b, is_partial.then_some(clean));
        },
    );
}

fn push_text_insert_controls(
    app: &PaperCraftApp,
    ui: &egui::Ui,
    flow: &mut DockFlow<'_>,
    t: &Tokens,
) {
    let (_, range_start, range_end) = draft_text_range(app);
    let snapshot = draft_text_snapshot(app);
    let effective_font = snapshot.effective_font_choice_across(range_start, range_end);
    let font_label = effective_font
        .as_ref()
        .map_or("Mixed", papercraft_doc::TextFontChoice::label)
        .to_string();
    let effective_size = snapshot.effective_size_across(range_start, range_end);

    let font_label_w = crate::theme::studio_row_label_width(
        ui,
        egui::RichText::new("Font").size(11.5).color(t.text_muted),
    );
    let trigger_w = crate::font_picker::font_trigger_width(ui, &font_label);
    flow.push(
        font_label_w + ZONE_ITEM_SPACING + trigger_w,
        move |app, ui, t| {
            crate::theme::studio_row_label(
                ui,
                egui::RichText::new("Font").size(11.5).color(t.text_muted),
                CONTEXT_TRAY_ROW_HEIGHT,
            );
            crate::font_picker::show_font_picker_trigger(
                app,
                ui,
                ui.make_persistent_id("text_insert_font_picker"),
                &font_label,
                crate::FontPickerTarget::Draft,
                t,
            );
        },
    );

    let size_label_w = crate::theme::studio_row_label_width(
        ui,
        egui::RichText::new("Size").size(11.5).color(t.text_muted),
    );
    let initial_size = effective_size.unwrap_or(app.view.text_size_draft);
    flow.push(
        size_label_w + ZONE_ITEM_SPACING + 72.0,
        move |app, ui, t| {
            crate::theme::studio_row_label(
                ui,
                egui::RichText::new("Size").size(11.5).color(t.text_muted),
                CONTEXT_TRAY_ROW_HEIGHT,
            );
            let mut size_val = initial_size;
            let size_resp = ui
                .add_sized(
                    Vec2::new(72.0, CONTEXT_TRAY_ROW_HEIGHT),
                    egui::DragValue::new(&mut size_val)
                        .range(MIN_TEXT_SIZE..=MAX_TEXT_SIZE)
                        .speed(1.0)
                        .suffix(" px"),
                )
                .on_hover_text("Text size — larger text stands out more on the page");
            if size_resp.changed() {
                apply_draft_text_size(app, size_val);
            }
            if (size_resp.drag_stopped() || size_resp.lost_focus()) && app.view.text_editing {
                app.view.text_editor_needs_focus = true;
            }
        },
    );

    flow.push(82.0, |app, ui, _t| {
        let line_resp = ui
            .add_sized(
                Vec2::new(82.0, CONTEXT_TRAY_ROW_HEIGHT),
                egui::DragValue::new(&mut app.view.text_line_spacing_draft)
                    .range(0.8..=3.0)
                    .speed(0.05)
                    .fixed_decimals(2)
                    .prefix("Line ")
                    .suffix("×"),
            )
            .on_hover_text("Line spacing — adjust vertical distance between lines");
        if (line_resp.drag_stopped() || line_resp.lost_focus()) && app.view.text_editing {
            app.view.text_editor_needs_focus = true;
        }
    });

    flow.push(92.0, |app, ui, _t| {
        let letter_resp = ui
            .add_sized(
                Vec2::new(92.0, CONTEXT_TRAY_ROW_HEIGHT),
                egui::DragValue::new(&mut app.view.text_letter_spacing_draft)
                    .range(-4.0..=32.0)
                    .speed(0.2)
                    .fixed_decimals(1)
                    .prefix("Letter ")
                    .suffix(" px"),
            )
            .on_hover_text("Letter spacing — adjust horizontal space between characters");
        if (letter_resp.drag_stopped() || letter_resp.lost_focus()) && app.view.text_editing {
            app.view.text_editor_needs_focus = true;
        }
    });

    let temp_item = snapshot;
    let (bold_on, italic_on, underline_on, hl_active) =
        temp_item.style_active_across(range_start, range_end);
    let has_bullets = temp_item
        .text
        .lines()
        .any(|l| parse_list_line_prefix(l).0 == Some(ListItemKind::Bullet));
    let has_checks = temp_item.text.lines().any(|l| {
        matches!(
            parse_list_line_prefix(l).0,
            Some(ListItemKind::Checkbox { .. })
        )
    });
    let hl_yellow = Color::from_rgba8(0xFE, 0xF0, 0x8A, 0xCC);
    let hl_is_active = hl_active.is_some();
    let temp_rc = std::rc::Rc::new(temp_item);
    push_rich_text_style_bar(
        flow,
        ui,
        "text_insert_align",
        app.view.text_alignment_draft,
        bold_on,
        italic_on,
        underline_on,
        hl_is_active,
        has_bullets,
        has_checks,
        move |app, action| {
            let mut item = (*temp_rc).clone();
            match action {
                RichTextAction::ToggleBold => {
                    item.toggle_span_style(range_start, range_end, TextStyleAttr::Bold);
                    app.view.text_spans_draft = item.spans;
                }
                RichTextAction::ToggleItalic => {
                    item.toggle_span_style(range_start, range_end, TextStyleAttr::Italic);
                    app.view.text_spans_draft = item.spans;
                }
                RichTextAction::ToggleUnderline => {
                    item.toggle_span_style(range_start, range_end, TextStyleAttr::Underline);
                    app.view.text_spans_draft = item.spans;
                }
                RichTextAction::ToggleHighlight => {
                    item.set_span_highlight(
                        range_start,
                        range_end,
                        (!hl_is_active).then_some(hl_yellow),
                    );
                    app.view.text_spans_draft = item.spans;
                }
                RichTextAction::SetAlignment(align) => {
                    app.view.text_alignment_draft = align;
                }
                RichTextAction::ToggleList(want_checkbox) => {
                    let _ = item.toggle_list_in_range(range_start, range_end, want_checkbox);
                    app.view.text_draft = item.text;
                    app.view.text_prev_draft = app.view.text_draft.clone();
                    app.view.text_spans_draft = item.spans;
                }
            }
            if app.view.text_editing {
                app.view.text_editor_needs_focus = true;
            }
        },
    );

    flow.divider();
    let detected_draft_url = find_text_url_spans(&app.view.text_draft)
        .into_iter()
        .next()
        .map(|s| s.url);
    let has_link = app.view.text_link_draft.is_some() || detected_draft_url.is_some();
    let link_active = app.view.text_link_editor_open || has_link;
    flow.push(CONTEXT_TRAY_ROW_HEIGHT, move |app, ui, t| {
        if tray_icon_button(ui, Icon::Link, None, link_active, true, t)
            .on_hover_text("Insert or attach a clickable link URL to this text")
            .clicked()
        {
            app.view.text_link_editor_open = !app.view.text_link_editor_open;
            if app.view.text_link_editor_open {
                app.view.text_link_input = app
                    .view
                    .text_link_draft
                    .clone()
                    .or(detected_draft_url)
                    .unwrap_or_default();
            } else if app.view.text_editing {
                app.view.text_editor_needs_focus = true;
            }
        }
    });

    if app.view.text_link_editor_open {
        push_inline_link_editor_bar(app, ui, flow, |app, action| match action {
            LinkEditorAction::Apply(url) => {
                app.view.text_link_draft = Some(url.clone());
                if app.view.text_editing {
                    if app.view.text_draft.trim().is_empty() {
                        app.view.text_draft = url;
                    }
                    app.view.text_editor_needs_focus = true;
                } else if app.view.text_insert_mode {
                    let _ = crate::insert_text_on_page(app, &url, Some(url.clone()));
                }
                app.view.text_link_editor_open = false;
            }
            LinkEditorAction::Clear => {
                app.view.text_link_draft = None;
                app.view.text_link_input.clear();
                app.view.text_link_editor_open = false;
                if app.view.text_editing {
                    app.view.text_editor_needs_focus = true;
                }
            }
        });
    }
}

fn sticky_note_swatch_button(
    ui: &mut egui::Ui,
    color: Color,
    selected: bool,
    tip: &str,
    t: &Tokens,
) -> egui::Response {
    let tile_size = Vec2::splat(CONTEXT_TRAY_TILE_SIZE);
    let (rect, resp) = ui.allocate_exact_size(
        Vec2::new(CONTEXT_TRAY_TILE_SIZE, CONTEXT_TRAY_ROW_HEIGHT),
        Sense::click(),
    );
    let resp = resp
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tip);
    let square = egui::Rect::from_center_size(rect.center(), tile_size);
    let hover_t = crate::motion::hover_factor(
        ui.ctx(),
        ui.make_persistent_id(("sticky_note_swatch_hov", tip)),
        resp.hovered() && !selected,
    );
    let select_t = crate::motion::hover_factor(
        ui.ctx(),
        ui.make_persistent_id(("sticky_note_swatch_sel", tip)),
        selected,
    );
    let p = ui.painter();
    let pad = crate::motion::lerp_f32(3.5, 2.5, hover_t.max(select_t));
    let chip = square.shrink(pad);
    let radius = 6.0_f32;
    let fill = to_color32(color.sanitized());
    let border_col = to_color32(papercraft_doc::StickyNoteStyle::with_color(color).border_color());
    if select_t > 0.02 {
        crate::squircle::paint_squircle(
            p,
            square.shrink(0.5),
            radius + 2.0,
            Color32::TRANSPARENT,
            Stroke::new(2.0, t.accent.gamma_multiply(select_t)),
        );
    } else if hover_t > 0.02 {
        crate::squircle::paint_squircle(
            p,
            square.shrink(1.0),
            radius + 1.5,
            Color32::TRANSPARENT,
            Stroke::new(1.2, t.text_muted.gamma_multiply(0.45 * hover_t)),
        );
    }
    crate::squircle::paint_squircle(p, chip, radius, fill, Stroke::new(1.0, border_col));
    resp
}

fn push_sticky_note_controls(
    app: &PaperCraftApp,
    _ui: &egui::Ui,
    flow: &mut DockFlow<'_>,
    _t: &Tokens,
) {
    let active_color = app.view.sticky_note_color_draft.sanitized();
    for (hex, label) in papercraft_doc::STICKY_NOTE_PRESET_COLORS {
        let Some(sw_color) = Color::from_hex(hex) else {
            continue;
        };
        let is_selected = same_rgb(active_color, sw_color);
        let tip = format!(
            "{label} ({hex}) — Click to use this color, then click the page to place a sticky note"
        );
        let draw_fn = move |app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens| {
            if sticky_note_swatch_button(ui, sw_color, is_selected, &tip, t).clicked() {
                let prev_target = app.view.sticky_note_color_target;
                app.view.sticky_note_color_target = crate::StickyNoteColorTarget::Note;
                apply_sticky_note_bg_color(app, sw_color, true);
                if app.view.color_picker.is_wildcard_mode()
                    && prev_target == crate::StickyNoteColorTarget::Note
                {
                    app.view.color_picker.sync_from_color(sw_color);
                }
            }
        };
        flow.push_cohesive(CONTEXT_TRAY_TILE_SIZE, draw_fn);
    }
}

fn push_page_space_controls(
    app: &PaperCraftApp,
    _ui: &egui::Ui,
    flow: &mut DockFlow<'_>,
    _t: &Tokens,
    is_selection: bool,
) {
    let active_color = if !is_selection {
        Some(app.view.insert_space_color_draft.sanitized())
    } else {
        app.view
            .selected_space_index
            .and_then(|idx| app.session.doc.page_spaces.get(idx))
            .map(|b| b.color.sanitized())
    };
    for (hex, label) in papercraft_doc::PAGE_SPACE_PRESET_COLORS {
        let Some(sw_color) = Color::from_hex(hex) else {
            continue;
        };
        let is_selected = active_color.is_some_and(|c| same_rgb(c, sw_color));
        let tip = if !is_selection {
            format!("{label} ({hex}) — Background color for the next space band")
        } else {
            format!("{label} ({hex}) — Change selected space background color")
        };
        let draw_fn = move |app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens| {
            if sticky_note_swatch_button(ui, sw_color, is_selected, &tip, t).clicked() {
                apply_page_space_color_from_dock_with_history(app, sw_color, true);
                if app.view.color_picker.is_wildcard_mode() {
                    app.view.color_picker.sync_from_color(sw_color);
                }
            }
        };
        flow.push_cohesive(CONTEXT_TRAY_TILE_SIZE, draw_fn);
    }

    if is_selection {
        flow.divider();
        flow.push(CONTEXT_TRAY_ROW_HEIGHT, |app, ui, t| {
            if tray_icon_button(ui, Icon::Trash, None, false, true, t)
                .on_hover_text(
                    "Remove space — delete this band and pull lower page content back up",
                )
                .clicked()
                && let Some(idx) = app.view.selected_space_index
            {
                let _ = app
                    .session
                    .execute("space.remove", &json!({ "index": idx }));
                app.view.selected_space_index = None;
            }
        });
    }
}

fn context_tray_mode(app: &PaperCraftApp) -> Option<ContextTrayMode> {
    if app.session.is_read_only() {
        return (app.session.active_tool == ToolKind::LaserPointer)
            .then_some(ContextTrayMode::LaserPointer);
    }
    if app.view.insert_space_mode {
        return Some(ContextTrayMode::InsertSpace);
    }
    if app.session.active_tool == ToolKind::Select
        && app
            .view
            .selected_space_index
            .is_some_and(|idx| idx < app.session.doc.page_spaces.len())
    {
        return Some(ContextTrayMode::SpaceSelection);
    }
    if app.view.sticky_note_insert_mode {
        return Some(ContextTrayMode::StickyNoteInsert);
    }
    if app.view.text_insert_mode || app.view.text_editing {
        return Some(ContextTrayMode::TextInsert);
    }
    if app.view.shape_insert_mode {
        return Some(ContextTrayMode::ShapeInsert(app.session.active_pen_kind()));
    }
    if app.session.active_tool == ToolKind::Select
        && (!app.view.selected_objects.is_empty() || app.view.selected_object.is_some())
    {
        let selection = if app.view.selected_objects.is_empty() {
            app.view.selected_object.into_iter().collect()
        } else {
            app.view.selected_objects.clone()
        };
        return Some(ContextTrayMode::Selection(selection));
    }
    if app.view.ruler_active {
        return Some(ContextTrayMode::Ruler {
            tool: app.session.active_tool,
        });
    }
    match app.session.active_tool {
        ToolKind::Pen(kind) => Some(ContextTrayMode::Pen(kind)),
        ToolKind::Eraser => Some(ContextTrayMode::Eraser),
        ToolKind::Select => Some(ContextTrayMode::SelectEmpty),
        ToolKind::LaserPointer => Some(ContextTrayMode::LaserPointer),
    }
}

fn select_mode_switch_options(show_labels: bool) -> [SwitchOption<'static>; 2] {
    [
        SwitchOption::new(
            Some(Icon::Select),
            show_labels.then_some("Box"),
            "Rectangular marquee — drag a box across items to select",
            true,
        ),
        SwitchOption::new(
            Some(Icon::Lasso),
            show_labels.then_some("Lasso"),
            "Freeform lasso — draw around items to select them",
            true,
        ),
    ]
}

fn push_select_mode_switch(
    app: &PaperCraftApp,
    ui: &egui::Ui,
    flow: &mut DockFlow<'_>,
    show_labels: bool,
    id_salt: &'static str,
) {
    let options = select_mode_switch_options(show_labels);
    let switch_w = segmented_switch_width(ui, &options, SwitchLayout::TrayCompact);
    let lasso_mode = app.view.freeform_lasso_mode;
    flow.push(switch_w, move |app, ui, t| {
        let opts = select_mode_switch_options(show_labels);
        let (clicked, _) = segmented_switch(
            ui,
            id_salt,
            &opts,
            Some(usize::from(lasso_mode)),
            SwitchLayout::TrayCompact,
            t,
        );
        if let Some(idx) = clicked {
            app.view.freeform_lasso_mode = idx == 1;
        }
    });
}

fn snap_status_label(snap_grid: bool, snap_align: bool) -> &'static str {
    match (snap_grid, snap_align) {
        (true, true) => "Grid + Guides",
        (true, false) => "Grid",
        (false, true) => "Guides",
        (false, false) => "Off",
    }
}

fn push_snap_toggle_button(app: &PaperCraftApp, ui: &egui::Ui, flow: &mut DockFlow<'_>) {
    let snap_grid = app.session.prefs.snap_to_grid;
    let snap_align = app.session.prefs.snap_to_alignment_guides;
    let is_open = app.view.snap_popover_open;
    let active = is_open || snap_grid || snap_align;
    let btn_w = tray_icon_button_width(ui, "Snap");
    let tip = format!(
        "Snap & Alignment ({}) — align shapes and selections to the paper grid or nearby objects. Hold Alt while dragging to bypass.",
        snap_status_label(snap_grid, snap_align)
    );
    flow.push(btn_w, move |app, ui, t| {
        let resp =
            tray_icon_button(ui, Icon::GridView, Some("Snap"), active, true, t).on_hover_text(tip);
        if app.view.snap_popover_open {
            app.view.snap_popover_anchor = Some(resp.rect);
        }
        if resp.clicked() {
            app.view.snap_popover_open = !app.view.snap_popover_open;
            app.view.snap_popover_anchor = Some(resp.rect);
            app.view.smoothing_popover_open = false;
            app.view.elements_popover_open = false;
            app.view.color_picker.close();
        }
    });
}

fn push_select_empty_bar(app: &PaperCraftApp, ui: &egui::Ui, flow: &mut DockFlow<'_>) {
    push_select_mode_switch(app, ui, flow, true, "toolbar_select_mode_switch");
    flow.divider();
    push_snap_toggle_button(app, ui, flow);
    flow.divider();
    flow.push(tray_icon_button_width(ui, "Paste"), |app, ui, t| {
        if tray_icon_button(ui, Icon::Paste, Some("Paste"), false, true, t)
            .on_hover_text("Paste an image, SVG, or copied selection onto this page (Ctrl+V)")
            .clicked()
        {
            let _ = crate::trigger_paste_on_page(app, &[]);
        }
    });
}

fn push_laser_quick_bar(app: &PaperCraftApp, ui: &egui::Ui, flow: &mut DockFlow<'_>) {
    let options = [
        SwitchOption::new(
            Some(Icon::LaserPointer),
            Some("Trail"),
            "Fading trail — draws a glowing laser line that fades after ~2 seconds",
            true,
        ),
        SwitchOption::new(
            Some(Icon::EllipseShape),
            Some("Dot"),
            "Spotlight dot — projects a temporary laser dot while holding down",
            true,
        ),
    ];
    let switch_w = segmented_switch_width(ui, &options, SwitchLayout::TrayCompact);
    let trail_mode = app.view.laser_trail_mode;
    flow.push(switch_w, move |app, ui, t| {
        let opts = [
            SwitchOption::new(
                Some(Icon::LaserPointer),
                Some("Trail"),
                "Fading trail — draws a glowing laser line that fades after ~2 seconds",
                true,
            ),
            SwitchOption::new(
                Some(Icon::EllipseShape),
                Some("Dot"),
                "Spotlight dot — projects a temporary laser dot while holding down",
                true,
            ),
        ];
        let (clicked, _) = segmented_switch(
            ui,
            "toolbar_laser_mode_switch",
            &opts,
            Some(usize::from(!trail_mode)),
            SwitchLayout::TrayCompact,
            t,
        );
        if let Some(idx) = clicked {
            app.view.laser_trail_mode = idx == 0;
        }
    });
}

fn push_context_controls<'a>(
    app: &PaperCraftApp,
    ui: &egui::Ui,
    flow: &mut DockFlow<'a>,
    t: &Tokens,
    mode: &'a ContextTrayMode,
) {
    match mode {
        ContextTrayMode::Selection(selected) => {
            let _ = push_selection_controls(app, ui, flow, t, selected);
        }
        ContextTrayMode::SelectEmpty => push_select_empty_bar(app, ui, flow),
        ContextTrayMode::ShapeInsert(pen_kind) => {
            push_shape_quick_bar(app, ui, flow);
            flow.divider();
            push_pen_quick_bar(app, ui, flow, *pen_kind, false);
            flow.divider();
            push_snap_toggle_button(app, ui, flow);
        }
        ContextTrayMode::TextInsert => push_text_insert_controls(app, ui, flow, t),
        ContextTrayMode::StickyNoteInsert => {
            push_sticky_note_controls(app, ui, flow, t);
        }
        ContextTrayMode::InsertSpace => {
            push_page_space_controls(app, ui, flow, t, false);
        }
        ContextTrayMode::SpaceSelection => {
            push_page_space_controls(app, ui, flow, t, true);
        }
        ContextTrayMode::Ruler { tool } => {
            push_ruler_angle_control(app, flow);
            flow.divider();
            match tool {
                ToolKind::Pen(kind) => push_pen_quick_bar(app, ui, flow, *kind, true),
                ToolKind::Eraser => push_eraser_quick_bar(app, ui, flow),
                ToolKind::Select => push_select_empty_bar(app, ui, flow),
                ToolKind::LaserPointer => push_laser_quick_bar(app, ui, flow),
            }
        }
        ContextTrayMode::Pen(kind) => push_pen_quick_bar(app, ui, flow, *kind, true),
        ContextTrayMode::Eraser => push_eraser_quick_bar(app, ui, flow),
        ContextTrayMode::LaserPointer => push_laser_quick_bar(app, ui, flow),
    }
}

fn tray_workspace_bounds(
    viewport: egui::Rect,
    header_rect: egui::Rect,
    workspace_rect: egui::Rect,
    toolbar_pos: ToolbarPosition,
) -> egui::Rect {
    if workspace_rect.is_positive() && workspace_rect.width() >= CONTEXT_TRAY_MIN_CANVAS_WIDTH {
        workspace_rect
    } else if !header_rect.is_positive() {
        viewport
    } else {
        match toolbar_pos {
            ToolbarPosition::Top => egui::Rect::from_min_max(
                egui::pos2(viewport.left(), header_rect.bottom().max(viewport.top())),
                viewport.max,
            ),
            ToolbarPosition::Bottom => egui::Rect::from_min_max(
                viewport.min,
                egui::pos2(viewport.right(), header_rect.top().min(viewport.bottom())),
            ),
            ToolbarPosition::Left => egui::Rect::from_min_max(
                egui::pos2(header_rect.right().max(viewport.left()), viewport.top()),
                viewport.max,
            ),
            ToolbarPosition::Right => egui::Rect::from_min_max(
                viewport.min,
                egui::pos2(header_rect.left().min(viewport.right()), viewport.bottom()),
            ),
        }
    }
}

/// Renders the floating context tray centered within `workspace_rect` and the
/// floating draggable color dock (initially docked on the left side of `workspace_rect`,
/// or mirrored to the right side when the toolbar is on the right).
///
/// Returns the screen rectangle occupied by the context tray, if visible.
pub(crate) fn show_context_tray_in_rect(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    header_rect: egui::Rect,
    workspace_rect: egui::Rect,
) -> Option<egui::Rect> {
    let top_tray_rect = show_top_context_tray_in_rect(app, ui, header_rect, workspace_rect);
    show_color_dock_in_rect(app, ui, header_rect, workspace_rect, top_tray_rect);
    top_tray_rect
}

fn show_top_context_tray_in_rect(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    header_rect: egui::Rect,
    workspace_rect: egui::Rect,
) -> Option<egui::Rect> {
    let mode = context_tray_mode(app);
    let tray_open = mode.is_some();
    let area_id = ui.make_persistent_id("papercraft_context_tray");
    let dt = crate::motion::sanitize_dt(ui.ctx().input(|i| i.stable_dt));
    let (reveal, display_mode, animating) = app.view.context_tray.advance(mode, dt);
    if animating {
        ui.ctx().request_repaint();
    }
    let display_mode = display_mode?;
    if reveal <= 0.001 {
        return None;
    }

    let t = Tokens::for_prefs(&app.session.prefs);
    let toolbar_pos = app.session.prefs.toolbar_position;
    let viewport = crate::safe_viewport_rect(app, ui.ctx());
    if (app.view.pages_sidebar_open || app.view.inspector_open)
        && workspace_rect.is_positive()
        && workspace_rect.width() < CONTEXT_TRAY_MIN_CANVAS_WIDTH
    {
        return None;
    }
    let bounds = tray_workspace_bounds(viewport, header_rect, workspace_rect, toolbar_pos);
    let bounds_left = bounds.left() + CONTEXT_TRAY_OUTER_MARGIN;
    let bounds_right = (bounds.right() - CONTEXT_TRAY_OUTER_MARGIN).max(bounds_left + 120.0);
    let max_frame_w = (bounds_right - bounds_left).max(160.0);
    let max_content_w = (max_frame_w - CONTEXT_TRAY_INNER_MARGIN_X * 2.0).max(120.0);

    let mut flow = DockFlow::new(max_content_w);
    push_context_controls(app, ui, &mut flow, &t, &display_mode);
    if flow.entries.is_empty() {
        return None;
    }

    let rows = plan_flow_rows(&flow);
    if rows.is_empty() {
        return None;
    }

    let dock_content_w = rows
        .iter()
        .map(|row| row.width)
        .fold(0.0_f32, f32::max)
        .max(1.0)
        .min(max_content_w);
    let frame_w = (dock_content_w + CONTEXT_TRAY_INNER_MARGIN_X * 2.0).min(max_frame_w);
    let natural_inner_h = rows.len() as f32 * CONTEXT_TRAY_ROW_HEIGHT
        + rows.len().saturating_sub(1) as f32 * CONTEXT_TRAY_ROW_GAP;
    let natural_tray_h = CONTEXT_TRAY_INNER_MARGIN_Y * 2.0 + natural_inner_h;
    let compact_vertical = bounds.height() < 340.0;
    let max_inner_h = if compact_vertical {
        (bounds.height() * 0.45).max(36.0)
    } else {
        natural_inner_h
    };
    let scroll_tray = compact_vertical && natural_inner_h > max_inner_h + 1.0;
    let tray_h = if scroll_tray {
        CONTEXT_TRAY_INNER_MARGIN_Y * 2.0 + max_inner_h
    } else {
        natural_tray_h
    };
    let target_center_x = if workspace_rect.is_positive() {
        workspace_rect.center().x
    } else {
        bounds.center().x
    };
    let max_x = (bounds_right - frame_w).max(bounds_left);
    let x_offset = (target_center_x - frame_w * 0.5).clamp(bounds_left, max_x);

    let header_bottom = if header_rect.is_positive() {
        header_rect.bottom()
    } else {
        viewport.top()
    };
    let header_top = if header_rect.is_positive() {
        header_rect.top()
    } else {
        viewport.bottom()
    };
    let auto_hide_clearance = if chrome_auto_hide_active(app) {
        (1.0 - crate::motion::ease_out_cubic(app.view.motion.toolbar_auto_hide.reveal))
            * (AUTO_HIDE_HANDLE_THICKNESS + 4.0)
    } else {
        0.0
    };
    let y_offset = match toolbar_pos {
        ToolbarPosition::Top => {
            header_bottom.max(bounds.top().max(viewport.top()))
                + 5.0
                + auto_hide_clearance
                + (1.0 - reveal) * CONTEXT_TRAY_SETTLE_OFFSET_Y
        }
        ToolbarPosition::Bottom => {
            let anchor_bottom = bounds.bottom().min(header_top.min(viewport.bottom()));
            (anchor_bottom
                - tray_h
                - 5.0
                - auto_hide_clearance
                - (1.0 - reveal) * CONTEXT_TRAY_SETTLE_OFFSET_Y)
                .max(bounds.top().max(viewport.top()) + 5.0)
        }
        ToolbarPosition::Left | ToolbarPosition::Right => {
            bounds.top().max(viewport.top()) + 8.0 + (1.0 - reveal) * CONTEXT_TRAY_SETTLE_OFFSET_Y
        }
    };

    let mode_tag = std::mem::discriminant(&display_mode);
    let mode_opacity = crate::motion::step_reveal_key(
        ui.ctx(),
        area_id.with("mode_fade"),
        mode_tag,
        crate::motion::MICRO_DURATION_S,
    );
    let area_resp = egui::Area::new(area_id)
        .order(egui::Order::Foreground)
        .fixed_pos(egui::pos2(x_offset, y_offset))
        .constrain_to(viewport.shrink(4.0))
        .interactable(tray_open)
        .fade_in(false)
        .show(ui.ctx(), |ui| {
            ui.set_max_width(max_frame_w);
            ui.multiply_opacity(reveal);
            SquircleFrame::new()
                .fill(t.panel_bg)
                .stroke(Stroke::new(1.0, t.border))
                .corner_radius(CONTEXT_TRAY_CORNER_RADIUS)
                .inner_margin(egui::Margin::symmetric(
                    CONTEXT_TRAY_INNER_MARGIN_X as i8,
                    CONTEXT_TRAY_INNER_MARGIN_Y as i8,
                ))
                .show(ui, |ui| {
                    ui.multiply_opacity(mode_opacity);
                    ui.add_enabled_ui(tray_open, |ui| {
                        let style = DockRowStyle {
                            container_width: dock_content_w,
                            row_height: CONTEXT_TRAY_ROW_HEIGHT,
                            row_gap: CONTEXT_TRAY_ROW_GAP,
                            divider_color: t.border,
                        };
                        if scroll_tray {
                            ui.style_mut().spacing.scroll.floating = true;
                            egui::ScrollArea::vertical()
                                .id_salt("papercraft_context_tray_scroll")
                                .max_height(max_inner_h)
                                .auto_shrink([false, true])
                                .show(ui, |ui| {
                                    render_dock_rows(app, ui, flow, &rows, style, &t);
                                });
                        } else {
                            render_dock_rows(app, ui, flow, &rows, style, &t);
                        }
                    });
                });
        });
    Some(area_resp.response.rect)
}

struct ColorDockGeometryArgs {
    viewport: egui::Rect,
    bounds: egui::Rect,
    header_rect: egui::Rect,
    top_tray_rect: Option<egui::Rect>,
    frame_size: Vec2,
    toolbar_pos: ToolbarPosition,
}

fn rect_is_valid(rect: egui::Rect) -> bool {
    rect.is_positive() && rect.min.is_finite() && rect.max.is_finite()
}

fn color_dock_bounds_and_default(
    args: ColorDockGeometryArgs,
) -> (egui::Pos2, egui::Pos2, egui::Pos2) {
    let header_valid = rect_is_valid(args.header_rect);
    let header_bottom = if header_valid {
        args.header_rect.bottom()
    } else {
        args.viewport.top()
    };
    let header_top = if header_valid {
        args.header_rect.top()
    } else {
        args.viewport.bottom()
    };
    let header_right = if header_valid {
        args.header_rect.right()
    } else {
        args.viewport.left()
    };
    let header_left = if header_valid {
        args.header_rect.left()
    } else {
        args.viewport.right()
    };

    let mut bounds_left = match args.toolbar_pos {
        ToolbarPosition::Left => {
            args.bounds
                .left()
                .max(header_right)
                .max(args.viewport.left())
                + COLOR_DOCK_OUTER_MARGIN
        }
        _ => args.bounds.left().max(args.viewport.left()) + COLOR_DOCK_OUTER_MARGIN,
    };
    let mut bounds_right = match args.toolbar_pos {
        ToolbarPosition::Right => {
            args.bounds
                .right()
                .min(header_left)
                .min(args.viewport.right())
                - COLOR_DOCK_OUTER_MARGIN
        }
        _ => args.bounds.right().min(args.viewport.right()) - COLOR_DOCK_OUTER_MARGIN,
    };
    if bounds_right < bounds_left {
        bounds_right = bounds_left;
    }

    let mut bounds_top = match args.toolbar_pos {
        ToolbarPosition::Top => {
            args.bounds
                .top()
                .max(header_bottom)
                .max(args.viewport.top())
                + 5.0
        }
        _ => args.bounds.top().max(args.viewport.top()) + 5.0,
    };
    let mut bounds_bottom = match args.toolbar_pos {
        ToolbarPosition::Bottom => {
            args.bounds
                .bottom()
                .min(header_top)
                .min(args.viewport.bottom())
                - COLOR_DOCK_OUTER_MARGIN
        }
        _ => args.bounds.bottom().min(args.viewport.bottom()) - COLOR_DOCK_OUTER_MARGIN,
    };
    if let Some(tray) = args.top_tray_rect.filter(|r| rect_is_valid(*r)) {
        if args.toolbar_pos == ToolbarPosition::Bottom {
            bounds_bottom = bounds_bottom.min(tray.top() - COLOR_DOCK_TRAY_GAP);
        } else {
            bounds_top = bounds_top.max(tray.bottom() + COLOR_DOCK_TRAY_GAP);
        }
    }
    if bounds_bottom < bounds_top {
        if args.toolbar_pos == ToolbarPosition::Bottom {
            bounds_top = bounds_bottom;
        } else {
            bounds_bottom = bounds_top;
        }
    }
    bounds_left = bounds_left.min(bounds_right);

    let bounds_min = egui::pos2(bounds_left, bounds_top);
    let bounds_max = egui::pos2(
        (bounds_right - args.frame_size.x).max(bounds_min.x),
        (bounds_bottom - args.frame_size.y).max(bounds_min.y),
    );

    let centered_y = args.bounds.center().y - args.frame_size.y * 0.5;
    let default_y = centered_y.clamp(bounds_min.y, bounds_max.y);
    let default_x = if args.toolbar_pos == ToolbarPosition::Right {
        bounds_max.x
    } else {
        bounds_min.x
    };
    (bounds_min, bounds_max, egui::pos2(default_x, default_y))
}

fn advance_color_dock_visual_pos(
    app: &mut PaperCraftApp,
    ctx: &egui::Context,
    dock_open: bool,
    bounds_min: egui::Pos2,
    bounds_max: egui::Pos2,
    default_pos: egui::Pos2,
    dt: f32,
) -> egui::Pos2 {
    let prev_visual = app.view.color_dock.visual_pos;
    if app.view.color_dock.is_dragging && dock_open {
        let (down, ptr_pos) = ctx.input(|i| (i.pointer.primary_down(), i.pointer.interact_pos()));
        if down
            && let Some(ptr) = ptr_pos
            && ptr.x.is_finite()
            && ptr.y.is_finite()
            && let Some(offset) = app.view.color_dock.drag_grab_offset
        {
            app.view.color_dock.custom_pos = Some(ColorDockState::clamp_pos(
                ptr + offset,
                bounds_min,
                bounds_max,
            ));
        }
    }

    let target_pos = ColorDockState::clamp_pos(
        app.view.color_dock.custom_pos.unwrap_or(default_pos),
        bounds_min,
        bounds_max,
    );
    let next_visual = match prev_visual {
        None => target_pos,
        Some(cur) => {
            let cur_clamped = ColorDockState::clamp_pos(cur, bounds_min, bounds_max);
            let delta = target_pos - cur_clamped;
            if delta.length_sq() <= 0.10 || dt <= 0.0 {
                target_pos
            } else {
                let rate = if app.view.color_dock.is_dragging {
                    COLOR_DOCK_DRAG_SMOOTH_RATE
                } else {
                    COLOR_DOCK_GLIDE_SMOOTH_RATE
                };
                let alpha = (1.0 - (-rate * dt).exp()).clamp(0.0, 1.0);
                ColorDockState::clamp_pos(cur_clamped + delta * alpha, bounds_min, bounds_max)
            }
        }
    };
    app.view.color_dock.visual_pos = Some(next_visual);
    if (target_pos - next_visual).length_sq() > 0.10 {
        ctx.request_repaint();
    }
    if let Some(prev) = prev_visual {
        let moved = next_visual - prev;
        if moved.length_sq() > 0.001
            && app.view.color_picker.open
            && app.view.color_dock.last_rect.is_positive()
            && app
                .view
                .color_dock
                .last_rect
                .intersects(app.view.color_picker.anchor_rect.expand(4.0))
        {
            app.view.color_picker.anchor_rect = app.view.color_picker.anchor_rect.translate(moved);
        }
    }
    next_visual
}

fn handle_color_dock_drag(
    app: &mut PaperCraftApp,
    ctx: &egui::Context,
    grip_resp: &egui::Response,
    dock_open: bool,
    bounds: (egui::Pos2, egui::Pos2),
    next_visual: egui::Pos2,
    dt: f32,
) {
    let (bounds_min, bounds_max) = bounds;
    if !dock_open {
        app.view.color_dock.is_dragging = false;
        app.view.color_dock.drag_grab_offset = None;
        return;
    }
    if grip_resp.double_clicked() {
        app.view.color_dock.custom_pos = None;
        app.view.color_dock.is_dragging = false;
        app.view.color_dock.drag_grab_offset = None;
        ctx.request_repaint();
    } else if grip_resp.dragged() {
        app.view.color_dock.is_dragging = true;
        if app.view.color_dock.drag_grab_offset.is_none() {
            let origin = ctx
                .input(|i| i.pointer.press_origin())
                .or_else(|| grip_resp.interact_pointer_pos())
                .or_else(|| ctx.pointer_interact_pos());
            if let Some(p) = origin
                && p.x.is_finite()
                && p.y.is_finite()
            {
                app.view.color_dock.drag_grab_offset = Some(next_visual - p);
            }
        }
        if let Some(ptr) = grip_resp
            .interact_pointer_pos()
            .or_else(|| ctx.pointer_interact_pos())
            .filter(|p| p.x.is_finite() && p.y.is_finite())
        {
            let offset = *app
                .view
                .color_dock
                .drag_grab_offset
                .get_or_insert(next_visual - ptr);
            let clamped = ColorDockState::clamp_pos(ptr + offset, bounds_min, bounds_max);
            app.view.color_dock.custom_pos = Some(clamped);
            if dt <= 0.0 {
                app.view.color_dock.visual_pos = Some(clamped);
            }
        }
        ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
        ctx.request_repaint();
    } else if grip_resp.is_pointer_button_down_on() {
        app.view.color_dock.is_dragging = false;
        if app.view.color_dock.drag_grab_offset.is_none()
            && let Some(ptr) = grip_resp
                .interact_pointer_pos()
                .or_else(|| ctx.pointer_interact_pos())
                .filter(|p| p.x.is_finite() && p.y.is_finite())
        {
            app.view.color_dock.drag_grab_offset = Some(next_visual - ptr);
        }
    } else {
        app.view.color_dock.is_dragging = false;
        app.view.color_dock.drag_grab_offset = None;
    }
}

fn point_in_preset_hover_corridor(
    pos: egui::Pos2,
    anchor: egui::Pos2,
    expanded_panel: egui::Rect,
    presets_on_left: bool,
) -> bool {
    if !pos.x.is_finite() || !pos.y.is_finite() || !anchor.x.is_finite() || !anchor.y.is_finite() {
        return false;
    }
    let edge_x = if presets_on_left {
        expanded_panel.right()
    } else {
        expanded_panel.left()
    };
    if presets_on_left {
        if pos.x > anchor.x + 1.0 || pos.x < edge_x - 1.0 {
            return false;
        }
    } else if pos.x < anchor.x - 1.0 || pos.x > edge_x + 1.0 {
        return false;
    }
    let dx_total = edge_x - anchor.x;
    let t = if dx_total.abs() <= 0.5 {
        1.0
    } else {
        ((pos.x - anchor.x) / dx_total).clamp(0.0, 1.0)
    };
    let y_min = crate::motion::lerp_f32(anchor.y, expanded_panel.top(), t) - 2.0;
    let y_max = crate::motion::lerp_f32(anchor.y, expanded_panel.bottom(), t) + 2.0;
    pos.y >= y_min && pos.y <= y_max
}

fn area_rect_unoccluded_pointer(
    ctx: &egui::Context,
    area_layer_id: egui::LayerId,
    rect: egui::Rect,
) -> Option<egui::Pos2> {
    let pos = ctx.input(|i| i.pointer.hover_pos())?;
    if !rect.contains(pos) {
        return None;
    }
    let top_ok = ctx
        .layer_id_at(pos)
        .is_none_or(|top| top == area_layer_id || top.order == egui::Order::Background);
    top_ok.then_some(pos)
}

/// Explicit, order-independent scopes for the two floating dock columns.
///
/// egui derives auto widget IDs from the parent's `next_auto_id_salt`, so drawing the
/// presets extension before or after the color column (which happens when the dock mirrors
/// to the right edge) must not change the column widget IDs. Keeping stable IDs preserves
/// click interaction across hover expansion and column-side swaps.
fn color_dock_palette_col_scope_id() -> egui::Id {
    egui::Id::unique("papercraft_color_dock_palette_col")
}

fn color_dock_preset_ext_scope_id() -> egui::Id {
    egui::Id::unique("papercraft_color_dock_preset_ext")
}

struct DockPresetExtArgs {
    pen_kind: PenKind,
    ext_w: f32,
    full_ext_w: f32,
    body_h: f32,
    expand_t: f32,
    want_expanded: bool,
    presets_on_left: bool,
}

fn step_color_dock_preset_expansion(
    ctx: &egui::Context,
    dock: &mut ColorDockState,
    has_preset_toggle: bool,
    presets_pinned: bool,
    dt: f32,
) -> (bool, f32, f32, f32) {
    if !has_preset_toggle {
        dock.presets_hover_open = false;
        dock.presets_hover_suppressed = false;
        dock.presets_hover_anchor = None;
    }
    if !dock.presets_expand_initialized {
        dock.presets_expand_progress = if has_preset_toggle && presets_pinned {
            1.0
        } else {
            0.0
        };
        dock.presets_expand_initialized = true;
    }
    let want_expanded = has_preset_toggle && (presets_pinned || dock.presets_hover_open);
    let target_expand = if want_expanded { 1.0 } else { 0.0 };
    dock.presets_expand_progress = crate::motion::step_towards(
        dock.presets_expand_progress,
        target_expand,
        dt,
        crate::motion::MICRO_DURATION_S,
    );
    if (dock.presets_expand_progress - target_expand).abs() > 0.001 {
        ctx.request_repaint();
    }
    let expand_t = crate::motion::ease_out_cubic(dock.presets_expand_progress);
    let full_ext_w = if has_preset_toggle {
        COLOR_DOCK_COL_DIVIDER_W + PRESET_DOCK_COL_W
    } else {
        0.0
    };
    // Whole-pixel widths keep the color column pixel-stable while the dock area snaps
    // its position to pixels during the animation.
    let ext_w = if has_preset_toggle && expand_t > 0.001 {
        (full_ext_w * expand_t).round().clamp(0.0, full_ext_w)
    } else {
        0.0
    };
    (want_expanded, expand_t, full_ext_w, ext_w)
}

fn draw_color_dock_preset_extension(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    args: DockPresetExtArgs,
    t: &Tokens,
) -> bool {
    let (slot_rect, _) = ui.allocate_exact_size(Vec2::new(args.ext_w, args.body_h), Sense::hover());
    let full_rect = if args.presets_on_left {
        egui::Rect::from_min_max(
            egui::pos2(slot_rect.right() - args.full_ext_w, slot_rect.top()),
            slot_rect.max,
        )
    } else {
        egui::Rect::from_min_max(
            slot_rect.min,
            egui::pos2(slot_rect.left() + args.full_ext_w, slot_rect.bottom()),
        )
    };
    let clip_rect = ui.clip_rect().intersect(slot_rect);
    let mut ext_ui = ui.new_child(
        egui::UiBuilder::new()
            .scope_id(color_dock_preset_ext_scope_id())
            .max_rect(full_rect)
            .layout(egui::Layout::left_to_right(egui::Align::Min)),
    );
    ext_ui.set_clip_rect(clip_rect);
    ext_ui.multiply_opacity(crate::motion::panel_content_opacity(args.expand_t));
    if !args.want_expanded {
        ext_ui.disable();
    }
    ext_ui.spacing_mut().item_spacing = Vec2::ZERO;

    let draw_preset_col = |app: &mut PaperCraftApp, ui: &mut egui::Ui| -> bool {
        ui.allocate_ui_with_layout(
            Vec2::new(PRESET_DOCK_COL_W, args.body_h),
            egui::Layout::top_down(egui::Align::Center),
            |ui| {
                ui.set_min_size(Vec2::new(PRESET_DOCK_COL_W, args.body_h));
                ui.set_max_size(Vec2::new(PRESET_DOCK_COL_W, args.body_h));
                ui.spacing_mut().item_spacing = Vec2::splat(COLOR_DOCK_ITEM_GAP);
                draw_preset_dock_column(app, ui, args.pen_kind, PRESET_DOCK_COL_W, args.body_h, t)
            },
        )
        .inner
    };
    if args.presets_on_left {
        let dragging = draw_preset_col(app, &mut ext_ui);
        draw_color_dock_vertical_divider(&mut ext_ui, args.body_h, t);
        dragging
    } else {
        draw_color_dock_vertical_divider(&mut ext_ui, args.body_h, t);
        draw_preset_col(app, &mut ext_ui)
    }
}

struct ColorDockSideArgs {
    has_custom_pos: bool,
    toolbar_pos: ToolbarPosition,
    prev_presets_on_left: bool,
    render_x: f32,
    frame_w: f32,
    collapsed_x: f32,
    full_frame_w: f32,
    full_ext_w: f32,
    bounds_left: f32,
    bounds_right: f32,
}

fn resolve_color_dock_presets_on_left(args: ColorDockSideArgs) -> bool {
    if !args.has_custom_pos {
        return args.toolbar_pos == ToolbarPosition::Right;
    }
    let span = (args.bounds_right - args.bounds_left).max(0.0);
    if !span.is_finite() || span <= 1.0 {
        return args.prev_presets_on_left;
    }
    let overflow_right = args.collapsed_x + args.full_frame_w > args.bounds_right + 1.0;
    let fits_left = args.collapsed_x - args.full_ext_w >= args.bounds_left - 1.0;
    if overflow_right && fits_left {
        return true;
    }
    let overflow_left = args.collapsed_x - args.full_ext_w < args.bounds_left - 1.0;
    let fits_right = args.collapsed_x + args.full_frame_w <= args.bounds_right + 1.0;
    if overflow_left && fits_right {
        return false;
    }
    let mid_x = args.bounds_left + span * 0.5;
    let hysteresis = (span * 0.08).clamp(4.0, COLOR_DOCK_SIDE_HYSTERESIS_PX);
    let center_x = args.render_x + args.frame_w * 0.5;
    if args.prev_presets_on_left {
        center_x >= mid_x - hysteresis
    } else {
        center_x > mid_x + hysteresis
    }
}

struct DockSwapBodyArgs<'a> {
    layout: &'a ColorDockLayout,
    spec: &'a PaletteDockSpec,
    pen_kind: PenKind,
    presets_pinned: bool,
    ext_w: f32,
    full_ext_w: f32,
    body_h: f32,
    expand_t: f32,
    side_t: f32,
    want_expanded: bool,
}

fn draw_color_dock_swapping_body(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    args: DockSwapBodyArgs<'_>,
    t: &Tokens,
) -> (Option<egui::Response>, bool) {
    let (body_rect, _) =
        ui.allocate_exact_size(Vec2::new(args.layout.inner_w, args.body_h), Sense::hover());
    let body_clip = ui.clip_rect().intersect(body_rect);
    let side_t = crate::motion::clamp01(args.side_t);
    let color_x = crate::motion::lerp_f32(0.0, args.ext_w, side_t);
    let divider_x = crate::motion::lerp_f32(
        args.layout.color_inner_w,
        args.ext_w - COLOR_DOCK_COL_DIVIDER_W,
        side_t,
    );
    let preset_x = crate::motion::lerp_f32(
        args.layout.color_inner_w + COLOR_DOCK_COL_DIVIDER_W,
        args.ext_w - args.full_ext_w,
        side_t,
    );
    let cross_dip = 1.0 - (2.0 * side_t - 1.0).abs();
    let ext_opacity = crate::motion::panel_content_opacity(args.expand_t);
    let preset_opacity = ext_opacity * (1.0 - 0.14 * cross_dip);
    let divider_opacity = ext_opacity * (1.0 - 0.65 * cross_dip);

    let preset_scroll_dragging = {
        let preset_rect = egui::Rect::from_min_size(
            egui::pos2(body_rect.left() + preset_x, body_rect.top()),
            Vec2::new(PRESET_DOCK_COL_W, args.body_h),
        );
        let mut preset_ui = ui.new_child(
            egui::UiBuilder::new()
                .scope_id(color_dock_preset_ext_scope_id())
                .max_rect(preset_rect)
                .layout(egui::Layout::top_down(egui::Align::Center)),
        );
        preset_ui.set_clip_rect(body_clip);
        preset_ui.set_min_size(Vec2::new(PRESET_DOCK_COL_W, args.body_h));
        preset_ui.set_max_size(Vec2::new(PRESET_DOCK_COL_W, args.body_h));
        preset_ui.multiply_opacity(preset_opacity);
        if !args.want_expanded {
            preset_ui.disable();
        }
        preset_ui.spacing_mut().item_spacing = Vec2::splat(COLOR_DOCK_ITEM_GAP);
        draw_preset_dock_column(
            app,
            &mut preset_ui,
            args.pen_kind,
            PRESET_DOCK_COL_W,
            args.body_h,
            t,
        )
    };

    if args.body_h > 8.0 && divider_opacity > 0.01 {
        let div_x = body_rect.left() + divider_x + COLOR_DOCK_COL_DIVIDER_W * 0.5;
        ui.painter().with_clip_rect(body_clip).line_segment(
            [
                egui::pos2(div_x, body_rect.top() + 4.0),
                egui::pos2(div_x, body_rect.bottom() - 4.0),
            ],
            Stroke::new(1.0, t.border.gamma_multiply(0.8 * divider_opacity)),
        );
    }

    let preset_toggle_resp = {
        let color_rect = egui::Rect::from_min_size(
            egui::pos2(body_rect.left() + color_x, body_rect.top()),
            Vec2::new(args.layout.color_inner_w, args.body_h),
        );
        let mut color_ui = ui.new_child(
            egui::UiBuilder::new()
                .scope_id(color_dock_palette_col_scope_id())
                .max_rect(color_rect)
                .layout(egui::Layout::top_down(egui::Align::Center)),
        );
        color_ui.set_clip_rect(body_clip);
        color_ui.set_width(args.layout.color_inner_w);
        color_ui.spacing_mut().item_spacing = Vec2::splat(COLOR_DOCK_ITEM_GAP);
        draw_palette_dock_controls(
            app,
            &mut color_ui,
            args.layout,
            args.spec,
            Some(args.pen_kind),
            args.presets_pinned,
            t,
        )
    };

    (preset_toggle_resp, preset_scroll_dragging)
}

fn draw_color_dock_preset_body(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    args: DockSwapBodyArgs<'_>,
    t: &Tokens,
) -> (Option<egui::Response>, bool) {
    if args.ext_w > 0.05 && args.side_t > 0.001 && args.side_t < 0.999 {
        return draw_color_dock_swapping_body(app, ui, args, t);
    }

    let settled_presets_on_left = args.side_t >= 0.5;
    let mut preset_toggle_resp = None;
    let mut preset_scroll_dragging = false;
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        let ext_args = DockPresetExtArgs {
            pen_kind: args.pen_kind,
            ext_w: args.ext_w,
            full_ext_w: args.full_ext_w,
            body_h: args.body_h,
            expand_t: args.expand_t,
            want_expanded: args.want_expanded,
            presets_on_left: settled_presets_on_left,
        };
        let draw_color_col =
            |app: &mut PaperCraftApp, ui: &mut egui::Ui| -> Option<egui::Response> {
                ui.scope_builder(
                    egui::UiBuilder::new().scope_id(color_dock_palette_col_scope_id()),
                    |ui| {
                        ui.allocate_ui_with_layout(
                            Vec2::new(args.layout.color_inner_w, 0.0),
                            egui::Layout::top_down(egui::Align::Center),
                            |ui| {
                                ui.set_width(args.layout.color_inner_w);
                                ui.spacing_mut().item_spacing = Vec2::splat(COLOR_DOCK_ITEM_GAP);
                                draw_palette_dock_controls(
                                    app,
                                    ui,
                                    args.layout,
                                    args.spec,
                                    Some(args.pen_kind),
                                    args.presets_pinned,
                                    t,
                                )
                            },
                        )
                        .inner
                    },
                )
                .inner
            };
        if args.ext_w > 0.05 && settled_presets_on_left {
            preset_scroll_dragging = draw_color_dock_preset_extension(app, ui, ext_args, t);
            preset_toggle_resp = draw_color_col(app, ui);
        } else {
            preset_toggle_resp = draw_color_col(app, ui);
            if args.ext_w > 0.05 {
                preset_scroll_dragging = draw_color_dock_preset_extension(app, ui, ext_args, t);
            }
        }
    });
    (preset_toggle_resp, preset_scroll_dragging)
}

struct DockPresetHoverArgs {
    dock_open: bool,
    dock_rect: egui::Rect,
    area_layer_id: egui::LayerId,
    toggle_resp: egui::Response,
    preset_scroll_dragging: bool,
    presets_on_left: bool,
    color_inner_w: f32,
    full_ext_w: f32,
}

fn update_color_dock_preset_hover_and_pin(
    app: &mut PaperCraftApp,
    ctx: &egui::Context,
    args: DockPresetHoverArgs,
) {
    let mut toggle_clicked = false;
    if args.toggle_resp.clicked() && args.dock_open {
        toggle_clicked = true;
        let next_pinned = !app.session.prefs.dock_presets_pinned;
        let _ = app
            .session
            .execute("theme.set", &json!({ "dock_presets_pinned": next_pinned }));
        if next_pinned {
            app.view.color_dock.presets_hover_suppressed = false;
        } else {
            app.view.color_dock.presets_hover_open = false;
            app.view.color_dock.presets_hover_suppressed = true;
            app.view.color_dock.presets_hover_anchor = None;
        }
        ctx.request_repaint();
    }

    if app.session.prefs.dock_presets_pinned
        || !args.dock_open
        || app.view.color_dock.is_dragging
        || toggle_clicked
    {
        return;
    }

    let ptr_over_btn = area_rect_unoccluded_pointer(ctx, args.area_layer_id, args.toggle_resp.rect);
    let over_btn = args.toggle_resp.hovered() || ptr_over_btn.is_some();
    if !over_btn {
        app.view.color_dock.presets_hover_suppressed = false;
    }
    let btn_active_hover = over_btn && !app.view.color_dock.presets_hover_suppressed;
    let was_hover_open = app.view.color_dock.presets_hover_open;

    let expanded_panel_hit_rect = if args.presets_on_left {
        let split_x = args.dock_rect.right()
            - COLOR_DOCK_BORDER_WIDTH
            - COLOR_DOCK_INNER_MARGIN_X
            - args.color_inner_w;
        egui::Rect::from_min_max(
            egui::pos2(
                split_x - args.full_ext_w - COLOR_DOCK_INNER_MARGIN_X - COLOR_DOCK_BORDER_WIDTH,
                args.dock_rect.top(),
            ),
            egui::pos2(split_x, args.dock_rect.bottom()),
        )
    } else {
        let split_x = args.dock_rect.left()
            + COLOR_DOCK_BORDER_WIDTH
            + COLOR_DOCK_INNER_MARGIN_X
            + args.color_inner_w;
        egui::Rect::from_min_max(
            egui::pos2(split_x, args.dock_rect.top()),
            egui::pos2(
                split_x + args.full_ext_w + COLOR_DOCK_INNER_MARGIN_X + COLOR_DOCK_BORDER_WIDTH,
                args.dock_rect.bottom(),
            ),
        )
    };

    let ptr_over_expanded = if was_hover_open {
        area_rect_unoccluded_pointer(ctx, args.area_layer_id, expanded_panel_hit_rect)
    } else {
        None
    };
    let over_expanded =
        was_hover_open && (ptr_over_expanded.is_some() || args.preset_scroll_dragging);
    let now_s = ctx.input(|i| i.time);

    if btn_active_hover || over_expanded {
        app.view.color_dock.presets_hover_open = true;
        if let Some(pos) = ptr_over_btn
            .or(ptr_over_expanded)
            .or_else(|| ctx.input(|i| i.pointer.hover_pos()))
        {
            app.view.color_dock.presets_hover_anchor = Some(pos);
        }
        app.view.color_dock.presets_hover_last_direct_s = now_s;
    } else if was_hover_open {
        let ptr_in_dock = area_rect_unoccluded_pointer(ctx, args.area_layer_id, args.dock_rect);
        let in_corridor = ptr_in_dock.is_some_and(|pos| {
            !app.view.color_dock.presets_hover_suppressed
                && app
                    .view
                    .color_dock
                    .presets_hover_anchor
                    .is_some_and(|anchor| {
                        (now_s - app.view.color_dock.presets_hover_last_direct_s) <= 0.35
                            && point_in_preset_hover_corridor(
                                pos,
                                anchor,
                                expanded_panel_hit_rect,
                                args.presets_on_left,
                            )
                    })
        });
        app.view.color_dock.presets_hover_open = in_corridor;
        if in_corridor {
            ctx.request_repaint_after(std::time::Duration::from_millis(60));
        } else {
            app.view.color_dock.presets_hover_anchor = None;
        }
    }

    if app.view.color_dock.presets_hover_open != was_hover_open {
        ctx.request_repaint();
    }
}

fn color_dock_area_constrain_rect(
    viewport: egui::Rect,
    active_tray: Option<egui::Rect>,
    toolbar_pos: ToolbarPosition,
) -> egui::Rect {
    let base = viewport.shrink(4.0);
    let Some(tray) = active_tray else {
        return base;
    };
    if toolbar_pos == ToolbarPosition::Bottom {
        let max_y = (tray.top() - COLOR_DOCK_TRAY_GAP)
            .min(base.bottom())
            .max(base.top());
        egui::Rect::from_min_max(base.min, egui::pos2(base.right(), max_y))
    } else {
        let min_y = (tray.bottom() + COLOR_DOCK_TRAY_GAP)
            .max(base.top())
            .min(base.bottom());
        egui::Rect::from_min_max(egui::pos2(base.left(), min_y), base.max)
    }
}

fn color_dock_available_height(
    toolbar_pos: ToolbarPosition,
    active_tray: Option<egui::Rect>,
    bounds: egui::Rect,
    viewport: egui::Rect,
) -> f32 {
    match (toolbar_pos, active_tray) {
        (ToolbarPosition::Bottom, Some(tray)) => (tray.top()
            - COLOR_DOCK_TRAY_GAP
            - bounds.top().max(viewport.top())
            - COLOR_DOCK_OUTER_MARGIN)
            .max(0.0),
        (_, Some(tray)) => (bounds.bottom().min(viewport.bottom())
            - COLOR_DOCK_OUTER_MARGIN
            - (tray.bottom() + COLOR_DOCK_TRAY_GAP))
            .max(0.0),
        _ => (bounds.height() - COLOR_DOCK_OUTER_MARGIN * 2.0).max(0.0),
    }
}

struct ColorDockPresetsSideArgs {
    target_presets_on_left: bool,
    prev_render_x: f32,
    ext_w: f32,
    c_bounds_min: egui::Pos2,
    c_bounds_max: egui::Pos2,
    dt: f32,
}

fn step_color_dock_presets_side(
    app: &mut PaperCraftApp,
    ctx: &egui::Context,
    collapsed_visual: &mut egui::Pos2,
    args: ColorDockPresetsSideArgs,
) -> f32 {
    if args.target_presets_on_left != app.view.color_dock.presets_on_left {
        app.view.color_dock.presets_on_left = args.target_presets_on_left;
        app.view.color_dock.presets_hover_anchor = None;
        if args.ext_w > 0.05 {
            let new_collapsed_x = if args.target_presets_on_left {
                (args.prev_render_x + args.ext_w).clamp(args.c_bounds_min.x, args.c_bounds_max.x)
            } else {
                args.prev_render_x
                    .clamp(args.c_bounds_min.x, args.c_bounds_max.x)
            };
            let delta_x = new_collapsed_x - collapsed_visual.x;
            collapsed_visual.x = new_collapsed_x;
            if let Some(vis) = app.view.color_dock.visual_pos.as_mut() {
                vis.x = (vis.x + delta_x).clamp(args.c_bounds_min.x, args.c_bounds_max.x);
            }
            if let Some(custom) = app.view.color_dock.custom_pos.as_mut() {
                custom.x = (custom.x + delta_x).clamp(args.c_bounds_min.x, args.c_bounds_max.x);
            }
            if let Some(offset) = app.view.color_dock.drag_grab_offset.as_mut() {
                offset.x += delta_x;
            }
        }
    }
    let target_side = if app.view.color_dock.presets_on_left {
        1.0
    } else {
        0.0
    };
    if !app.view.color_dock.presets_side_initialized || args.ext_w <= 0.05 {
        app.view.color_dock.presets_side_progress = target_side;
        app.view.color_dock.presets_side_initialized = true;
    } else {
        app.view.color_dock.presets_side_progress = crate::motion::step_towards(
            app.view.color_dock.presets_side_progress,
            target_side,
            args.dt,
            crate::motion::STANDARD_DURATION_S,
        );
        if (app.view.color_dock.presets_side_progress - target_side).abs() > 0.001 {
            ctx.request_repaint();
        }
    }
    crate::motion::smoothstep(app.view.color_dock.presets_side_progress)
}

fn show_color_dock_in_rect(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    header_rect: egui::Rect,
    workspace_rect: egui::Rect,
    top_tray_rect: Option<egui::Rect>,
) {
    let mode = color_dock_mode(app);
    let dock_open = mode.is_some();
    let area_id = ui.make_persistent_id("papercraft_color_dock");
    let grip_id = area_id.with("grip");
    let dt = crate::motion::sanitize_dt(ui.ctx().input(|i| i.stable_dt));
    let (reveal, display_mode, animating) = app.view.color_dock.transition.advance(mode, dt);
    if animating {
        ui.ctx().request_repaint();
    }
    let Some(display_mode) = display_mode else {
        app.view.color_dock.clear_ephemeral();
        return;
    };
    if reveal <= 0.001 {
        app.view.color_dock.clear_ephemeral();
        return;
    }

    let palette_spec = palette_dock_spec(app, &display_mode);
    let preset_pen_kind = display_mode.preset_pen_kind();
    let (swatch_count, has_wildcard, has_palette_btn, has_shape_channels, has_sticky_channels) =
        match &palette_spec {
            Some(spec) => (
                app.session.prefs.palette(spec.target).len(),
                true,
                true,
                spec.shape_channels.is_some(),
                spec.sticky_channels.is_some(),
            ),
            None => (LASER_COLOR_COUNT, true, false, false, false),
        };

    let t = Tokens::for_prefs(&app.session.prefs);
    let toolbar_pos = app.session.prefs.toolbar_position;
    let viewport = crate::safe_viewport_rect(app, ui.ctx());
    if (app.view.pages_sidebar_open || app.view.inspector_open)
        && workspace_rect.is_positive()
        && workspace_rect.width() < CONTEXT_TRAY_MIN_CANVAS_WIDTH
    {
        app.view.color_dock.clear_ephemeral();
        return;
    }
    let bounds = tray_workspace_bounds(viewport, header_rect, workspace_rect, toolbar_pos);
    let active_tray = top_tray_rect.filter(|r| rect_is_valid(*r));
    let avail_h_with_tray = color_dock_available_height(toolbar_pos, active_tray, bounds, viewport);
    if avail_h_with_tray < 64.0 {
        app.view.color_dock.clear_ephemeral();
        return;
    }
    let max_frame_h = avail_h_with_tray.max(48.0);
    let max_cols_limit = if bounds.width() < 280.0 { 1 } else { 4 };
    let has_preset_toggle = preset_pen_kind.is_some();
    let presets_pinned = app.session.prefs.dock_presets_pinned;
    let (want_expanded, expand_t, full_ext_w, ext_w) = step_color_dock_preset_expansion(
        ui.ctx(),
        &mut app.view.color_dock,
        has_preset_toggle,
        presets_pinned,
        dt,
    );

    let collapsed_layout = plan_color_dock_layout(ColorDockLayoutArgs {
        swatch_count,
        has_wildcard,
        has_palette_btn,
        has_shape_channels,
        has_sticky_channels,
        has_preset_toggle,
        preset_ext_w: 0.0,
        max_frame_h,
        max_cols_limit,
    });
    let layout = plan_color_dock_layout(ColorDockLayoutArgs {
        swatch_count,
        has_wildcard,
        has_palette_btn,
        has_shape_channels,
        has_sticky_channels,
        has_preset_toggle,
        preset_ext_w: ext_w,
        max_frame_h,
        max_cols_limit,
    });
    let clamped_frame_h = collapsed_layout.frame_h.min(max_frame_h);

    let (c_bounds_min, c_bounds_max, c_default_pos) =
        color_dock_bounds_and_default(ColorDockGeometryArgs {
            viewport,
            bounds,
            header_rect,
            top_tray_rect,
            frame_size: Vec2::new(collapsed_layout.frame_w, clamped_frame_h),
            toolbar_pos,
        });
    let mut collapsed_visual = advance_color_dock_visual_pos(
        app,
        ui.ctx(),
        dock_open,
        c_bounds_min,
        c_bounds_max,
        c_default_pos,
        dt,
    );

    let full_frame_w = collapsed_layout.frame_w + full_ext_w;
    let bounds_right = (c_bounds_max.x + collapsed_layout.frame_w).max(c_bounds_min.x);
    let prev_presets_on_left = app.view.color_dock.presets_on_left;
    let prev_drag_min_x = if prev_presets_on_left {
        (c_bounds_min.x + ext_w).min(c_bounds_max.x)
    } else {
        c_bounds_min.x
    };
    let prev_drag_max_x = if prev_presets_on_left {
        c_bounds_max.x
    } else {
        (bounds_right - layout.frame_w).max(c_bounds_min.x)
    };
    let prev_clamped_x = collapsed_visual.x.clamp(prev_drag_min_x, prev_drag_max_x);
    let prev_render_x = if prev_presets_on_left {
        (prev_clamped_x - ext_w).max(c_bounds_min.x)
    } else {
        prev_clamped_x
    };
    let target_presets_on_left = resolve_color_dock_presets_on_left(ColorDockSideArgs {
        has_custom_pos: app.view.color_dock.custom_pos.is_some(),
        toolbar_pos,
        prev_presets_on_left,
        render_x: prev_render_x,
        frame_w: layout.frame_w,
        collapsed_x: collapsed_visual.x,
        full_frame_w,
        full_ext_w,
        bounds_left: c_bounds_min.x,
        bounds_right,
    });
    let side_t = step_color_dock_presets_side(
        app,
        ui.ctx(),
        &mut collapsed_visual,
        ColorDockPresetsSideArgs {
            target_presets_on_left,
            prev_render_x,
            ext_w,
            c_bounds_min,
            c_bounds_max,
            dt,
        },
    );
    let presets_on_left = app.view.color_dock.presets_on_left;

    let drag_bounds_min = egui::pos2(
        if presets_on_left {
            (c_bounds_min.x + ext_w).min(c_bounds_max.x)
        } else {
            c_bounds_min.x
        },
        c_bounds_min.y,
    );
    let drag_bounds_max = egui::pos2(
        if presets_on_left {
            c_bounds_max.x
        } else {
            (bounds_right - layout.frame_w).max(c_bounds_min.x)
        },
        c_bounds_max.y,
    );
    if ext_w > 0.0 {
        let max_x = drag_bounds_max.x.max(drag_bounds_min.x);
        let max_y = drag_bounds_max.y.max(drag_bounds_min.y);
        collapsed_visual.x = collapsed_visual.x.clamp(drag_bounds_min.x, max_x);
        collapsed_visual.y = collapsed_visual.y.clamp(drag_bounds_min.y, max_y);
        if let Some(vis) = app.view.color_dock.visual_pos.as_mut() {
            *vis = collapsed_visual;
        }
    }
    let clamped_collapsed_x = collapsed_visual
        .x
        .clamp(drag_bounds_min.x, drag_bounds_max.x);
    let raw_render_x = if presets_on_left {
        (clamped_collapsed_x - ext_w).max(c_bounds_min.x)
    } else {
        clamped_collapsed_x
    };

    let settle_x = if app.view.color_dock.custom_pos.is_none() {
        let sign = if toolbar_pos == ToolbarPosition::Right {
            1.0
        } else {
            -1.0
        };
        sign * (1.0 - reveal) * COLOR_DOCK_SETTLE_OFFSET_X
    } else {
        0.0
    };
    let render_pos = egui::pos2(raw_render_x + settle_x, collapsed_visual.y);

    let drag_lift = crate::motion::hover_factor(
        ui.ctx(),
        area_id.with("drag_lift"),
        app.view.color_dock.is_dragging,
    );
    let border_c = crate::motion::lerp_color(t.border, t.accent.gamma_multiply(0.75), drag_lift);

    struct DockAreaOutput {
        grip_resp: egui::Response,
        area_layer_id: egui::LayerId,
        preset_toggle_resp: Option<egui::Response>,
        preset_scroll_dragging: bool,
    }

    let area_constrain_rect = color_dock_area_constrain_rect(viewport, active_tray, toolbar_pos);
    let area_resp = egui::Area::new(area_id)
        .order(egui::Order::Middle)
        .fixed_pos(render_pos)
        .constrain_to(area_constrain_rect)
        // `render_pos` is already clamped to this frame's exact layout bounds; disable egui's
        // stale-size clamping so shrinking the dock in a corner never kicks it inward and snaps
        // back. `constrain_rect` still clips painting and hit-testing.
        .constrain(false)
        .interactable(dock_open)
        .fade_in(false)
        .show(ui.ctx(), |ui| {
            let area_layer_id = ui.layer_id();
            ui.multiply_opacity(reveal);
            let frame_resp = SquircleFrame::new()
                .fill(t.panel_bg)
                .stroke(Stroke::new(COLOR_DOCK_BORDER_WIDTH, border_c))
                .corner_radius(COLOR_DOCK_CORNER_RADIUS)
                .inner_margin(egui::Margin::symmetric(
                    COLOR_DOCK_INNER_MARGIN_X as i8,
                    COLOR_DOCK_INNER_MARGIN_Y as i8,
                ))
                .show(ui, |ui| {
                    // Pin the content width to this frame's layout before centering. The Area's
                    // max rect still reflects last frame's size, so centering against it while the
                    // presets column animates would shift every control sideways (visible shake).
                    ui.set_width(layout.inner_w);
                    ui.add_enabled_ui(dock_open, |ui| {
                        ui.vertical_centered(|ui| {
                            ui.set_width(layout.inner_w);
                            ui.spacing_mut().item_spacing = Vec2::splat(COLOR_DOCK_ITEM_GAP);
                            let grip_resp = draw_color_dock_grip(
                                ui,
                                grip_id,
                                layout.inner_w,
                                app.view.color_dock.is_dragging,
                                toolbar_pos == ToolbarPosition::Right,
                                &t,
                            );
                            draw_color_dock_divider(ui, layout.inner_w, &t);
                            let dock_body_max_h = (max_frame_h
                                - COLOR_DOCK_BORDER_WIDTH * 2.0
                                - COLOR_DOCK_INNER_MARGIN_Y * 2.0
                                - COLOR_DOCK_GRIP_SIZE.y
                                - 12.0)
                                .max(24.0);
                            let mut preset_toggle_resp: Option<egui::Response> = None;
                            let mut preset_scroll_dragging = false;
                            let body_h = layout.body_h.max(COLOR_DOCK_PALETTE_BTN_SIZE);
                            let mut draw_body = |ui: &mut egui::Ui| {
                                if let (Some(spec), Some(pen_kind)) =
                                    (palette_spec.as_ref(), preset_pen_kind)
                                {
                                    let (toggle_resp, scroll_dragging) =
                                        draw_color_dock_preset_body(
                                            app,
                                            ui,
                                            DockSwapBodyArgs {
                                                layout: &layout,
                                                spec,
                                                pen_kind,
                                                presets_pinned,
                                                ext_w,
                                                full_ext_w,
                                                body_h,
                                                expand_t,
                                                side_t,
                                                want_expanded,
                                            },
                                            &t,
                                        );
                                    preset_toggle_resp = toggle_resp;
                                    preset_scroll_dragging = scroll_dragging;
                                } else if let Some(spec) = palette_spec.as_ref() {
                                    let _ = draw_palette_dock_controls(
                                        app, ui, &layout, spec, None, false, &t,
                                    );
                                } else {
                                    draw_laser_dock_controls(app, ui, &layout, &t);
                                }
                            };
                            if layout.frame_h > max_frame_h {
                                ui.style_mut().spacing.scroll.floating = true;
                                egui::ScrollArea::vertical()
                                    .id_salt("papercraft_color_dock_scroll")
                                    .max_height(dock_body_max_h)
                                    .auto_shrink([false, true])
                                    .show(ui, draw_body);
                            } else {
                                draw_body(ui);
                            }
                            DockAreaOutput {
                                grip_resp,
                                area_layer_id,
                                preset_toggle_resp,
                                preset_scroll_dragging,
                            }
                        })
                        .inner
                    })
                    .inner
                });
            frame_resp.inner
        });

    let dock_rect = area_resp.response.rect;
    app.view.color_dock.last_rect = dock_rect;
    let out = area_resp.inner;

    if let Some(toggle_resp) = out.preset_toggle_resp {
        update_color_dock_preset_hover_and_pin(
            app,
            ui.ctx(),
            DockPresetHoverArgs {
                dock_open,
                dock_rect,
                area_layer_id: out.area_layer_id,
                toggle_resp,
                preset_scroll_dragging: out.preset_scroll_dragging,
                presets_on_left,
                color_inner_w: layout.color_inner_w,
                full_ext_w,
            },
        );
    }

    handle_color_dock_drag(
        app,
        ui.ctx(),
        &out.grip_resp,
        dock_open,
        (drag_bounds_min, drag_bounds_max),
        collapsed_visual,
        dt,
    );
}

fn show_context_tray(app: &mut PaperCraftApp, ui: &mut egui::Ui, header_rect: egui::Rect) {
    let viewport = crate::safe_viewport_rect(app, ui.ctx());
    let workspace_rect = tray_workspace_bounds(
        viewport,
        header_rect,
        egui::Rect::NOTHING,
        app.session.prefs.toolbar_position,
    );
    let _ = show_context_tray_in_rect(app, ui, header_rect, workspace_rect);
}

pub fn show(app: &mut PaperCraftApp, ui: &mut egui::Ui) {
    let header_rect = show_inner(app, ui);
    show_context_tray(app, ui, header_rect);
}

pub(crate) fn attach_toolbar_position_menu(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    attach_toolbar_position_menu_with_salt(app, ui, "papercraft_toolbar_bg_ctx", t);
}

fn attach_toolbar_position_menu_with_salt(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    salt: &'static str,
    t: &Tokens,
) {
    let bg_resp = ui.interact(
        ui.max_rect(),
        egui::Id::unique((salt, app.view.screen, app.session.prefs.toolbar_position)),
        Sense::click(),
    );
    let popup_resp = egui::Popup::context_menu(&bg_resp).width(190.0).show(|ui| {
        ui.label(
            egui::RichText::new("Toolbar Position")
                .size(11.5)
                .strong()
                .color(t.text_muted),
        );
        ui.add_space(4.0);
        let current = app.session.prefs.toolbar_position;
        for &(pos, icon, label) in &[
            (ToolbarPosition::Top, Icon::PanelTop, "Top"),
            (ToolbarPosition::Bottom, Icon::PanelBottom, "Bottom"),
            (ToolbarPosition::Left, Icon::PanelLeft, "Left"),
            (ToolbarPosition::Right, Icon::PanelRight, "Right"),
        ] {
            let selected = current == pos;
            let resp = crate::library_folders::menu_item(ui, icon, label, true, false, t);
            if selected {
                let check_rect = egui::Rect::from_center_size(
                    egui::pos2(resp.rect.right() - 14.0, resp.rect.center().y),
                    Vec2::splat(14.0),
                );
                paint_icon(ui.painter(), check_rect, Icon::Check, t.accent_icon_fg());
            }
            if resp.clicked() {
                if !selected {
                    crate::apply_toolbar_position(app, pos);
                }
                ui.close();
            }
        }
    });
    if app.view.screen == crate::AppScreen::Editor {
        app.view.motion.toolbar_auto_hide.position_menu_open = popup_resp.is_some();
    }
}

fn horizontal_hairline_divider(ui: &mut egui::Ui, width: f32, t: &Tokens) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, DIVIDER_WIDTH), Sense::hover());
    if ui.is_rect_visible(rect) {
        let y = rect.center().y;
        let pad_x = ((rect.width() - width.min(rect.width())) * 0.5).max(0.0);
        ui.painter().line_segment(
            [
                egui::pos2(rect.left() + pad_x, y),
                egui::pos2(rect.right() - pad_x, y),
            ],
            Stroke::new(1.0, crate::theme::header_hairline(t)),
        );
    }
}

fn push_right_utility_controls_to_flow(flow: &mut DockFlow<'_>) {
    flow.push(TOOLBAR_ROW_HEIGHT, draw_clear_page_button);
    flow.divider();
    flow.push(TOOLBAR_ROW_HEIGHT, draw_export_button);
}

fn draw_right_edge_zone(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    draw_settings_edge_button(app, ui, t);
}

fn draw_horizontal_edge_row(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    t: &Tokens,
    draw_right: impl FnOnce(&mut PaperCraftApp, &mut egui::Ui, &Tokens),
) {
    ui.horizontal(|ui| {
        ui.set_height(TOOLBAR_ROW_HEIGHT);
        ui.spacing_mut().item_spacing = Vec2::new(ZONE_ITEM_SPACING, 0.0);
        draw_left_zone(app, ui, t);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.set_height(TOOLBAR_ROW_HEIGHT);
            ui.spacing_mut().item_spacing = Vec2::new(ZONE_ITEM_SPACING, 0.0);
            draw_right(app, ui, t);
        });
    });
}

#[allow(clippy::too_many_arguments)]
fn draw_horizontal_centered_row(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    avail_w: f32,
    center_w: f32,
    right_group_w: f32,
    min_gap: f32,
    t: &Tokens,
    draw_right_group: impl FnOnce(&mut PaperCraftApp, &mut egui::Ui, &Tokens),
) {
    ui.horizontal(|ui| {
        ui.set_height(TOOLBAR_ROW_HEIGHT);
        ui.spacing_mut().item_spacing = Vec2::new(ZONE_ITEM_SPACING, 0.0);
        let row_left = ui.cursor().left();

        draw_left_zone(app, ui, t);

        let left_end = (ui.cursor().left() - ZONE_ITEM_SPACING).max(row_left);
        let right_start = row_left + avail_w - right_group_w;
        let slot_center_x = left_end + ((right_start - left_end) - center_w) * 0.5;
        let min_center_x = left_end + min_gap;
        let max_center_x = (right_start - center_w - min_gap).max(min_center_x);
        let target_center_x = slot_center_x.clamp(min_center_x, max_center_x);
        let left_gap = (target_center_x - ui.cursor().left()).max(0.0);
        ui.add_space(left_gap);

        draw_center_zone(app, ui, t);

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.set_height(TOOLBAR_ROW_HEIGHT);
            ui.spacing_mut().item_spacing = Vec2::new(ZONE_ITEM_SPACING, 0.0);
            draw_right_group(app, ui, t);
        });
    });
}

fn draw_horizontal_wrapped_toolbar_rows(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    t: &Tokens,
    include_tools: bool,
) {
    const WRAP_MARGIN_X: i8 = 8;
    const WRAP_ROW_GAP: f32 = 6.0;
    egui::Frame::NONE
        .inner_margin(egui::Margin::symmetric(WRAP_MARGIN_X, 0))
        .show(ui, |ui| {
            let container_w = ui.available_width().max(1.0);
            let switch_w = measure_primary_tool_switch_width(ui, &app.session.prefs);
            let vis_primary_count = visible_primary_tools(&app.session.prefs).len();
            let vis_accessories = visible_accessories(&app.session.prefs);
            let compact_switch_grid =
                include_tools && container_w < switch_w && vis_primary_count > 0;
            if compact_switch_grid {
                let grid_cols = vis_primary_count.min(5);
                let grid_size =
                    segmented_switch_grid_size(vis_primary_count, grid_cols, SwitchLayout::Toolbar);
                draw_centered_row_box(ui, container_w, grid_size.x, grid_size.y, |row_ui| {
                    draw_primary_tool_switch(
                        app,
                        row_ui,
                        Some(grid_cols),
                        "toolbar_primary_tool_switch_compact_grid",
                        t,
                    );
                });
                ui.add_space(WRAP_ROW_GAP);
            }

            let mut flow = DockFlow::new(container_w);
            if include_tools {
                if !compact_switch_grid {
                    flow.push(switch_w, |app, ui, t| {
                        draw_primary_tool_switch(app, ui, None, "toolbar_primary_tool_switch", t);
                    });
                    if !vis_accessories.is_empty() {
                        flow.divider();
                    }
                }
                for (idx, tool) in vis_accessories.iter().copied().enumerate() {
                    let draw_fn: fn(&mut PaperCraftApp, &mut egui::Ui, &Tokens) = match tool {
                        ToolbarTool::Ruler => draw_ruler_button,
                        ToolbarTool::Image => draw_image_button,
                        ToolbarTool::Stickers => draw_stickers_button,
                        _ => continue,
                    };
                    if idx == 0 {
                        flow.push(TOOLBAR_ROW_HEIGHT, draw_fn);
                    } else {
                        flow.push_cohesive(TOOLBAR_ROW_HEIGHT, draw_fn);
                    }
                }
                flow.push_cohesive(OVERFLOW_BUTTON_WIDTH, |app, ui, t| {
                    draw_toolbar_overflow_button(app, ui, false, t);
                });
                flow.divider();
            }
            push_right_utility_controls_to_flow(&mut flow);

            let rows = plan_flow_rows(&flow);
            render_dock_rows(
                app,
                ui,
                flow,
                &rows,
                DockRowStyle {
                    container_width: container_w,
                    row_height: TOOLBAR_ROW_HEIGHT,
                    row_gap: WRAP_ROW_GAP,
                    divider_color: crate::theme::header_hairline(t),
                },
                t,
            );
        });
}

pub(crate) const fn opposite_horizontal_pos(pos: ToolbarPosition) -> ToolbarPosition {
    match pos {
        ToolbarPosition::Top => ToolbarPosition::Bottom,
        ToolbarPosition::Bottom => ToolbarPosition::Top,
        ToolbarPosition::Left => ToolbarPosition::Left,
        ToolbarPosition::Right => ToolbarPosition::Right,
    }
}

pub(crate) fn is_compact_ime_single_bar_mode(app: &PaperCraftApp, ctx: &egui::Context) -> bool {
    let safe_vp = crate::safe_viewport_rect(app, ctx);
    safe_vp.height() < 420.0 && app.view.safe_insets.ime_bottom > 0.5 && app.view.text_editing
}

fn measure_mobile_tool_dock_width(ui: &egui::Ui, prefs: &UserStudioConfig) -> f32 {
    measure_center_zone(ui, prefs)
}

fn toolbar_content_scope_id(pos: ToolbarPosition) -> egui::Id {
    egui::Id::unique(("papercraft_toolbar_content_scope", pos))
}

fn mobile_dock_content_scope_id(pos: ToolbarPosition) -> egui::Id {
    egui::Id::unique(("papercraft_mobile_tool_dock_content_scope", pos))
}

fn draw_mobile_tool_dock(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    let scope_id = mobile_dock_content_scope_id(app.session.prefs.toolbar_position);
    ui.scope_builder(egui::UiBuilder::new().scope_id(scope_id), |ui| {
        attach_toolbar_position_menu_with_salt(app, ui, "papercraft_mobile_tool_dock_bg_ctx", t);
        ui.spacing_mut().item_spacing.y = 0.0;

        let raw_avail = ui.available_width();
        let avail_w = if raw_avail.is_finite() {
            raw_avail.max(0.0)
        } else {
            0.0
        };
        let content_w = measure_mobile_tool_dock_width(ui, &app.session.prefs);
        let outer_pad = if avail_w > content_w + MOBILE_TOOL_DOCK_OUTER_PAD_X * 2.0 {
            (avail_w - content_w) * 0.5
        } else {
            MOBILE_TOOL_DOCK_OUTER_PAD_X
        };
        let edge_spacer = (outer_pad - ZONE_ITEM_SPACING).max(0.0);

        ui.scope(|ui| {
            let mut scroll_style = egui::style::ScrollStyle::floating();
            scroll_style.content_margin = egui::Margin::ZERO;
            scroll_style.bar_width = 3.5;
            scroll_style.bar_inner_margin = 1.0;
            scroll_style.bar_outer_margin = 0.0;
            scroll_style.fade.strength = 0.0;
            scroll_style.kinetic.decay_time = 0.08;
            scroll_style.kinetic.rubber_band = false;
            ui.spacing_mut().scroll = scroll_style;

            egui::ScrollArea::horizontal()
                .id_salt("papercraft_mobile_tool_dock_scroll")
                .max_height(TOOLBAR_ROW_HEIGHT)
                .auto_shrink([false, true])
                .scroll_source(egui::scroll_area::ScrollSource::ALL)
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.set_height(TOOLBAR_ROW_HEIGHT);
                        ui.spacing_mut().item_spacing = Vec2::new(ZONE_ITEM_SPACING, 0.0);
                        ui.add_space(edge_spacer);
                        draw_tool_section(app, ui, t);
                        ui.add_space(edge_spacer);
                    });
                });
        });
    });
}

fn draw_static_mobile_tool_dock_panel(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    primary_pos: ToolbarPosition,
    t: &Tokens,
) -> egui::Rect {
    let (horiz_frame, _) = horizontal_toolbar_frames(t.header_bg);
    match primary_pos {
        ToolbarPosition::Top => {
            egui::Panel::bottom("papercraft_mobile_tool_dock_bottom")
                .resizable(false)
                .show_separator_line(false)
                .exact_size(MOBILE_TOOL_DOCK_HEIGHT)
                .frame(horiz_frame)
                .show(ui, |ui| draw_mobile_tool_dock(app, ui, t))
                .response
                .rect
        }
        ToolbarPosition::Bottom => {
            egui::Panel::top("papercraft_mobile_tool_dock_top")
                .resizable(false)
                .show_separator_line(false)
                .exact_size(MOBILE_TOOL_DOCK_HEIGHT)
                .frame(horiz_frame)
                .show(ui, |ui| draw_mobile_tool_dock(app, ui, t))
                .response
                .rect
        }
        ToolbarPosition::Left | ToolbarPosition::Right => egui::Rect::NOTHING,
    }
}

fn draw_horizontal_toolbar_inner(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    attach_toolbar_position_menu(app, ui, t);
    ui.spacing_mut().item_spacing.y = 0.0;
    let raw_avail = ui.available_width();
    let avail_w = if raw_avail.is_finite() {
        raw_avail.max(0.0)
    } else {
        0.0
    };
    if is_compact_ime_single_bar_mode(app, ui.ctx()) {
        ui.style_mut().spacing.scroll.floating = true;
        egui::ScrollArea::horizontal()
            .id_salt("papercraft_htoolbar_compact_ime_scroll")
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.set_height(TOOLBAR_ROW_HEIGHT);
                    ui.spacing_mut().item_spacing = Vec2::new(ZONE_ITEM_SPACING, 0.0);
                    draw_left_zone(app, ui, t);
                    hairline_divider(ui, t);
                    draw_center_zone(app, ui, t);
                    hairline_divider(ui, t);
                    draw_right_utility_controls(app, ui, t);
                    hairline_divider(ui, t);
                    draw_right_edge_zone(app, ui, t);
                });
            });
        return;
    }
    if app.uses_mobile_split_horizontal_toolbar(ui.ctx()) {
        draw_horizontal_edge_row(app, ui, t, |app, ui, t| {
            draw_right_edge_zone(app, ui, t);
            hairline_divider(ui, t);
            draw_right_utility_controls(app, ui, t);
        });
        return;
    }
    let left_w = measure_left_zone(ui);
    let center_w = measure_center_zone(ui, &app.session.prefs);
    let right_edge_w = measure_right_edge_zone(ui);
    let right_w = measure_right_zone(ui);
    let min_gap = 8.0_f32;

    if avail_w >= left_w + center_w + right_w + min_gap * 2.0 {
        draw_horizontal_centered_row(
            app,
            ui,
            avail_w,
            center_w,
            right_w,
            min_gap,
            t,
            |app, ui, t| {
                draw_right_edge_zone(app, ui, t);
                ui.add_space((EDGE_TAB_NEIGHBOR_GAP - ZONE_ITEM_SPACING).max(0.0));
                ui.allocate_ui_with_layout(
                    Vec2::new(RIGHT_UTILITIES_WIDTH, TOOLBAR_ROW_HEIGHT),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        draw_right_utility_controls(app, ui, t);
                    },
                );
            },
        );
    } else if avail_w >= left_w + center_w + right_edge_w + min_gap * 2.0 {
        draw_horizontal_centered_row(
            app,
            ui,
            avail_w,
            center_w,
            right_edge_w,
            min_gap,
            t,
            draw_right_edge_zone,
        );
        ui.add_space(6.0);
        draw_horizontal_wrapped_toolbar_rows(app, ui, t, false);
    } else {
        draw_horizontal_edge_row(app, ui, t, draw_right_edge_zone);
        ui.add_space(6.0);
        draw_horizontal_wrapped_toolbar_rows(app, ui, t, true);
    }
}

fn draw_horizontal_toolbar(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    let scope_id = toolbar_content_scope_id(app.session.prefs.toolbar_position);
    ui.scope_builder(egui::UiBuilder::new().scope_id(scope_id), |ui| {
        draw_horizontal_toolbar_inner(app, ui, t);
    });
}

fn vertical_toolbar_width(avail_outer_w: f32, avail_outer_h: f32) -> f32 {
    let inner_h = if avail_outer_h.is_finite() {
        (avail_outer_h - 16.0).max(0.0)
    } else {
        0.0
    };
    let outer_w = if avail_outer_w.is_finite() {
        avail_outer_w.max(0.0)
    } else {
        f32::INFINITY
    };
    if inner_h >= VERTICAL_SINGLE_COL_MIN_H || outer_w < 540.0 {
        VERTICAL_TOOLBAR_SINGLE_WIDTH
    } else {
        VERTICAL_TOOLBAR_DUAL_WIDTH
    }
}

fn draw_vertical_single_edge_row(
    ui: &mut egui::Ui,
    edge: SidebarEdge,
    draw_btn: impl FnOnce(&mut egui::Ui),
) {
    ui.horizontal(|ui| {
        ui.set_width(VERTICAL_SINGLE_CONTENT_WIDTH);
        ui.set_height(TOOLBAR_ROW_HEIGHT);
        ui.spacing_mut().item_spacing.x = 0.0;
        if edge == SidebarEdge::Right {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                draw_btn(ui);
            });
        } else {
            draw_btn(ui);
        }
    });
}

fn draw_vertical_dual_row(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    edge: SidebarEdge,
    is_top: bool,
    t: &Tokens,
) {
    let draw_pair = |app: &mut PaperCraftApp, ui: &mut egui::Ui| {
        if is_top {
            draw_pages_edge_button(app, ui, edge, SidebarEdgeSize::ToolbarCompact, t);
            draw_read_only_lock_button(app, ui, t);
        } else {
            draw_settings_edge_button_sized(app, ui, edge, SidebarEdgeSize::ToolbarCompact, t);
        }
    };
    ui.horizontal(|ui| {
        ui.set_width(VERTICAL_DUAL_CONTENT_WIDTH);
        ui.set_height(TOOLBAR_ROW_HEIGHT);
        ui.spacing_mut().item_spacing.x = 4.0;
        if edge == SidebarEdge::Right {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                draw_pair(app, ui);
            });
        } else {
            draw_pair(app, ui);
        }
    });
}

fn draw_vertical_pair_row(ui: &mut egui::Ui, draw_pair: impl FnOnce(&mut egui::Ui)) {
    let pair_w = TOOLBAR_ROW_HEIGHT * 2.0 + ZONE_ITEM_SPACING;
    ui.allocate_ui_with_layout(
        Vec2::new(pair_w, TOOLBAR_ROW_HEIGHT),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = ZONE_ITEM_SPACING;
            draw_pair(ui);
        },
    );
}

fn draw_vertical_single_center_controls(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    let accessories = visible_accessories(&app.session.prefs);
    ui.vertical_centered(|ui| {
        ui.set_width(VERTICAL_SINGLE_CONTENT_WIDTH);
        ui.spacing_mut().item_spacing = Vec2::splat(ZONE_ITEM_SPACING);
        draw_primary_tool_switch(app, ui, Some(1), "toolbar_primary_tool_switch_vert_1col", t);
        if !accessories.is_empty() {
            horizontal_hairline_divider(ui, 20.0, t);
            for tool in accessories {
                draw_accessory_button(app, ui, tool, t);
            }
        }
        draw_toolbar_overflow_button(app, ui, true, t);
    });
}

fn draw_vertical_single_bottom_controls(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    ui.vertical_centered(|ui| {
        ui.set_width(VERTICAL_SINGLE_CONTENT_WIDTH);
        ui.spacing_mut().item_spacing = Vec2::splat(ZONE_ITEM_SPACING);
        draw_clear_page_button(app, ui, t);
        horizontal_hairline_divider(ui, 24.0, t);
        draw_export_button(app, ui, t);
    });
}

fn vertical_single_zone_heights(prefs: &UserStudioConfig) -> (f32, f32, f32, f32) {
    let top_h = TOOLBAR_ROW_HEIGHT * 3.0 + ZONE_ITEM_SPACING * 2.0;
    let vis_primary = visible_primary_tools(prefs).len();
    let acc_count = visible_accessories(prefs).len();
    let switch_h = segmented_switch_grid_size(vis_primary, 1, SwitchLayout::Toolbar).y;
    let acc_h = if acc_count > 0 {
        DIVIDER_WIDTH
            + ZONE_ITEM_SPACING
            + acc_count as f32 * (TOOLBAR_ROW_HEIGHT + ZONE_ITEM_SPACING)
    } else {
        0.0
    };
    let center_h = switch_h + acc_h + ZONE_ITEM_SPACING + OVERFLOW_BUTTON_VERT_HEIGHT;
    let bottom_h =
        TOOLBAR_ROW_HEIGHT * 3.0 + DIVIDER_WIDTH + ZONE_ITEM_SPACING * 2.0 + EDGE_TAB_NEIGHBOR_GAP;
    let min_non_scroll_h = top_h + 8.0 + center_h + 8.0 + bottom_h;
    (top_h, center_h, bottom_h, min_non_scroll_h)
}

fn draw_vertical_toolbar_single(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    edge: SidebarEdge,
    t: &Tokens,
) {
    let rail_rect = ui.available_rect_before_wrap();
    ui.spacing_mut().item_spacing = Vec2::splat(ZONE_ITEM_SPACING);

    draw_vertical_single_edge_row(ui, edge, |ui| {
        draw_pages_edge_button(app, ui, edge, SidebarEdgeSize::ToolbarCompact, t);
    });
    ui.vertical_centered(|ui| {
        ui.set_width(VERTICAL_SINGLE_CONTENT_WIDTH);
        ui.spacing_mut().item_spacing = Vec2::splat(ZONE_ITEM_SPACING);
        draw_read_only_lock_button(app, ui, t);
        draw_fullscreen_button(app, ui, t);
    });

    let (top_h, center_h, bottom_h, min_non_scroll_h) =
        vertical_single_zone_heights(&app.session.prefs);
    if rail_rect.height() < min_non_scroll_h {
        let bottom_reserve = EDGE_TAB_NEIGHBOR_GAP + TOOLBAR_ROW_HEIGHT;
        let body_h = (rail_rect.bottom() - ui.cursor().top() - bottom_reserve).max(0.0);
        if body_h > 0.0 {
            ui.style_mut().spacing.scroll.floating = true;
            egui::ScrollArea::vertical()
                .id_salt("papercraft_vtoolbar_single_scroll")
                .max_height(body_h)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing = Vec2::splat(ZONE_ITEM_SPACING);
                    draw_vertical_single_center_controls(app, ui, t);
                    ui.vertical_centered(|ui| {
                        ui.set_width(VERTICAL_SINGLE_CONTENT_WIDTH);
                        horizontal_hairline_divider(ui, 24.0, t);
                    });
                    draw_vertical_single_bottom_controls(app, ui, t);
                });
            ui.add_space((EDGE_TAB_NEIGHBOR_GAP - ZONE_ITEM_SPACING).max(0.0));
        }
        draw_vertical_single_edge_row(ui, edge, |ui| {
            draw_settings_edge_button_sized(app, ui, edge, SidebarEdgeSize::ToolbarCompact, t);
        });
        return;
    }

    let top_end_y = ui.cursor().top();
    let ideal_center_y = rail_rect.center().y - center_h * 0.5;
    let min_center_y = (rail_rect.top() + top_h + 8.0).max(top_end_y);
    let max_center_y = (rail_rect.bottom() - bottom_h - center_h - 8.0).max(min_center_y);
    let target_center_y = ideal_center_y.clamp(min_center_y, max_center_y);
    ui.add_space((target_center_y - top_end_y).max(0.0));

    draw_vertical_single_center_controls(app, ui, t);

    let rem_h = (rail_rect.bottom() - bottom_h - ui.cursor().top()).max(0.0);
    ui.add_space(rem_h);

    draw_vertical_single_bottom_controls(app, ui, t);
    ui.add_space((EDGE_TAB_NEIGHBOR_GAP - ZONE_ITEM_SPACING).max(0.0));
    draw_vertical_single_edge_row(ui, edge, |ui| {
        draw_settings_edge_button_sized(app, ui, edge, SidebarEdgeSize::ToolbarCompact, t);
    });
}

fn draw_vertical_dual_body(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    let accessories = visible_accessories(&app.session.prefs);
    ui.vertical_centered(|ui| {
        ui.set_width(VERTICAL_DUAL_CONTENT_WIDTH);
        ui.spacing_mut().item_spacing = Vec2::splat(ZONE_ITEM_SPACING);
        draw_primary_tool_switch(app, ui, Some(2), "toolbar_primary_tool_switch_vert_2col", t);
        ui.add_space(1.0);
        for chunk in accessories.chunks(2) {
            if let [first, second] = *chunk {
                draw_vertical_pair_row(ui, |ui| {
                    draw_accessory_button(app, ui, first, t);
                    draw_accessory_button(app, ui, second, t);
                });
            } else if let [only] = *chunk {
                draw_accessory_button(app, ui, only, t);
            }
        }
        draw_toolbar_overflow_button(app, ui, true, t);
        horizontal_hairline_divider(ui, 60.0, t);
        draw_vertical_pair_row(ui, |ui| {
            draw_clear_page_button(app, ui, t);
            draw_export_button(app, ui, t);
        });
        draw_fullscreen_button(app, ui, t);
    });
}

fn vertical_dual_body_height(prefs: &UserStudioConfig) -> f32 {
    let vis_primary = visible_primary_tools(prefs).len();
    let acc_rows = visible_accessories(prefs).len().div_ceil(2);
    let switch_h = segmented_switch_grid_size(vis_primary, 2, SwitchLayout::Toolbar).y;
    let acc_h = acc_rows as f32 * (TOOLBAR_ROW_HEIGHT + ZONE_ITEM_SPACING);
    switch_h
        + 1.0
        + ZONE_ITEM_SPACING
        + acc_h
        + OVERFLOW_BUTTON_VERT_HEIGHT
        + ZONE_ITEM_SPACING
        + DIVIDER_WIDTH
        + ZONE_ITEM_SPACING
        + TOOLBAR_ROW_HEIGHT
        + ZONE_ITEM_SPACING
        + TOOLBAR_ROW_HEIGHT
}

fn draw_vertical_toolbar_dual(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    edge: SidebarEdge,
    t: &Tokens,
) {
    let rail_rect = ui.available_rect_before_wrap();
    ui.spacing_mut().item_spacing = Vec2::splat(0.0);

    draw_vertical_dual_row(app, ui, edge, true, t);
    ui.add_space(6.0);

    let body_h = (rail_rect.height() - TOOLBAR_ROW_HEIGHT * 2.0 - 12.0).max(0.0);
    let dual_body_h = vertical_dual_body_height(&app.session.prefs);
    if body_h < dual_body_h + 6.0 {
        if body_h > 0.0 {
            ui.style_mut().spacing.scroll.floating = true;
            egui::ScrollArea::vertical()
                .id_salt("papercraft_vtoolbar_scroll")
                .max_height(body_h)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    draw_vertical_dual_body(app, ui, t);
                });
        }
    } else {
        ui.allocate_ui_with_layout(
            Vec2::new(VERTICAL_DUAL_CONTENT_WIDTH, body_h),
            egui::Layout::top_down(egui::Align::Center),
            |ui| {
                ui.set_min_size(Vec2::new(VERTICAL_DUAL_CONTENT_WIDTH, body_h));
                let top_pad = ((body_h - dual_body_h) * 0.5).max(0.0);
                ui.add_space(top_pad);
                draw_vertical_dual_body(app, ui, t);
            },
        );
    }

    ui.add_space(6.0);
    draw_vertical_dual_row(app, ui, edge, false, t);
}

fn draw_vertical_toolbar(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    edge: SidebarEdge,
    rail_w: f32,
    t: &Tokens,
) {
    let scope_id = toolbar_content_scope_id(app.session.prefs.toolbar_position);
    ui.scope_builder(egui::UiBuilder::new().scope_id(scope_id), |ui| {
        attach_toolbar_position_menu(app, ui, t);
        if (rail_w - VERTICAL_TOOLBAR_SINGLE_WIDTH).abs() < 1.0 {
            draw_vertical_toolbar_single(app, ui, edge, t);
        } else {
            draw_vertical_toolbar_dual(app, ui, edge, t);
        }
    });
}

/// Paints a single subtle seam along the workspace-facing edge of a header or toolbar panel,
/// leaving the tab-strip seam and outer window edges completely borderless.
pub(crate) fn paint_header_outer_edge(
    ui: &egui::Ui,
    rect: egui::Rect,
    pos: ToolbarPosition,
    t: &Tokens,
) {
    if !rect_is_valid(rect) {
        return;
    }
    let stroke = Stroke::new(1.0, crate::theme::header_outer_edge(t));
    let seg = match pos {
        ToolbarPosition::Top => [
            egui::pos2(rect.left(), rect.bottom() - 0.5),
            egui::pos2(rect.right(), rect.bottom() - 0.5),
        ],
        ToolbarPosition::Bottom => [
            egui::pos2(rect.left(), rect.top() + 0.5),
            egui::pos2(rect.right(), rect.top() + 0.5),
        ],
        ToolbarPosition::Left => [
            egui::pos2(rect.right() - 0.5, rect.top()),
            egui::pos2(rect.right() - 0.5, rect.bottom()),
        ],
        ToolbarPosition::Right => [
            egui::pos2(rect.left() + 0.5, rect.top()),
            egui::pos2(rect.left() + 0.5, rect.bottom()),
        ],
    };
    ui.painter().line_segment(seg, stroke);
}

/// Paints the editor toolbar's workspace-facing seam only across the open canvas span,
/// keeping the transition from the toolbar into open sidebars completely seamless.
pub(crate) fn paint_editor_header_outer_edge(
    ui: &egui::Ui,
    header_rect: egui::Rect,
    canvas_rect: egui::Rect,
    pos: ToolbarPosition,
    t: &Tokens,
) {
    if !rect_is_valid(header_rect) || !rect_is_valid(canvas_rect) {
        return;
    }
    let stroke = Stroke::new(1.0, crate::theme::header_outer_edge(t));
    let seg = match pos {
        ToolbarPosition::Top => {
            let left = canvas_rect.left().max(header_rect.left());
            let right = canvas_rect.right().min(header_rect.right());
            if right <= left {
                return;
            }
            [
                egui::pos2(left, header_rect.bottom() - 0.5),
                egui::pos2(right, header_rect.bottom() - 0.5),
            ]
        }
        ToolbarPosition::Bottom => {
            let left = canvas_rect.left().max(header_rect.left());
            let right = canvas_rect.right().min(header_rect.right());
            if right <= left {
                return;
            }
            [
                egui::pos2(left, header_rect.top() + 0.5),
                egui::pos2(right, header_rect.top() + 0.5),
            ]
        }
        ToolbarPosition::Left => {
            if canvas_rect.left() > header_rect.right() + 1.0 {
                return;
            }
            [
                egui::pos2(header_rect.right() - 0.5, header_rect.top()),
                egui::pos2(header_rect.right() - 0.5, header_rect.bottom()),
            ]
        }
        ToolbarPosition::Right => {
            if canvas_rect.right() < header_rect.left() - 1.0 {
                return;
            }
            [
                egui::pos2(header_rect.left() + 0.5, header_rect.top()),
                egui::pos2(header_rect.left() + 0.5, header_rect.bottom()),
            ]
        }
    };
    ui.painter().line_segment(seg, stroke);
}

/// Returns `true` when `pos` targets the auto-hide edge handle or an active toolbar surface,
/// keeping canvas strokes from starting when revealing or tapping the toolbar.
pub(crate) fn blocks_canvas_at(app: &PaperCraftApp, pos: Pos2) -> bool {
    if app.view.screen != crate::AppScreen::Editor
        || !chrome_auto_hide_active(app)
        || !pos.x.is_finite()
        || !pos.y.is_finite()
    {
        return false;
    }
    let state = &app.view.motion.toolbar_auto_hide;
    let in_handle =
        rect_is_valid(state.last_handle_rect) && state.last_handle_rect.expand(4.0).contains(pos);
    let in_toolbar = state.reveal > 0.01
        && ((rect_is_valid(state.last_toolbar_rect) && state.last_toolbar_rect.contains(pos))
            || (rect_is_valid(state.last_secondary_toolbar_rect)
                && state.last_secondary_toolbar_rect.contains(pos)));
    let in_edge_click = state.reveal < 0.95
        && !point_in_edge_trigger_exclusion(app, pos)
        && state
            .last_edge_click_rects
            .iter()
            .any(|r| rect_is_valid(*r) && r.contains(pos));
    in_handle || in_toolbar || in_edge_click
}

struct AutoHideGeometry {
    pos: ToolbarPosition,
    avail: egui::Rect,
    handle_visual_rect: egui::Rect,
    handle_hit_rect: egui::Rect,
    edge_strip: egui::Rect,
    corner_strips: [egui::Rect; 2],
    full_size: f32,
}

impl AutoHideGeometry {
    fn edge_triggers(&self) -> [egui::Rect; 3] {
        [
            self.edge_strip,
            self.corner_strips[0],
            self.corner_strips[1],
        ]
    }
}

fn horizontal_toolbar_frames(bg: Color32) -> (egui::Frame, egui::Frame) {
    let horiz_frame = egui::Frame::new().fill(bg).inner_margin(egui::Margin {
        left: 0,
        right: 0,
        top: 5,
        bottom: 5,
    });
    let vert_frame = egui::Frame::new().fill(bg).inner_margin(egui::Margin {
        left: 0,
        right: 0,
        top: 8,
        bottom: 8,
    });
    (horiz_frame, vert_frame)
}

fn draw_static_toolbar_panel(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    pos: ToolbarPosition,
    t: &Tokens,
    paint_outer_edge: bool,
) -> egui::Rect {
    let (horiz_frame, vert_frame) = horizontal_toolbar_frames(t.header_bg);
    let rect = match pos {
        ToolbarPosition::Top => {
            egui::Panel::top("papercraft_toolbar")
                .resizable(false)
                .show_separator_line(false)
                .frame(horiz_frame)
                .show(ui, |ui| draw_horizontal_toolbar(app, ui, t))
                .response
                .rect
        }
        ToolbarPosition::Bottom => {
            egui::Panel::bottom("papercraft_toolbar_bottom")
                .resizable(false)
                .show_separator_line(false)
                .frame(horiz_frame)
                .show(ui, |ui| draw_horizontal_toolbar(app, ui, t))
                .response
                .rect
        }
        ToolbarPosition::Left => {
            let avail_rect = ui.available_rect_before_wrap();
            let rail_w = vertical_toolbar_width(avail_rect.width(), avail_rect.height());
            egui::Panel::left("papercraft_toolbar_left")
                .resizable(false)
                .show_separator_line(false)
                .exact_size(rail_w)
                .frame(vert_frame)
                .show(ui, |ui| {
                    draw_vertical_toolbar(app, ui, SidebarEdge::Left, rail_w, t);
                })
                .response
                .rect
        }
        ToolbarPosition::Right => {
            let avail_rect = ui.available_rect_before_wrap();
            let rail_w = vertical_toolbar_width(avail_rect.width(), avail_rect.height());
            egui::Panel::right("papercraft_toolbar_right")
                .resizable(false)
                .show_separator_line(false)
                .exact_size(rail_w)
                .frame(vert_frame)
                .show(ui, |ui| {
                    draw_vertical_toolbar(app, ui, SidebarEdge::Right, rail_w, t);
                })
                .response
                .rect
        }
    };
    if paint_outer_edge {
        paint_header_outer_edge(ui, rect, pos, t);
    }
    rect
}

fn ordered_rect(min: Pos2, max: Pos2) -> egui::Rect {
    egui::Rect::from_min_max(
        egui::pos2(min.x.min(max.x), min.y.min(max.y)),
        egui::pos2(min.x.max(max.x), min.y.max(max.y)),
    )
}

fn union_valid_rects(a: egui::Rect, b: egui::Rect) -> egui::Rect {
    match (rect_is_valid(a), rect_is_valid(b)) {
        (true, true) => a.union(b),
        (true, false) => a,
        (false, true) => b,
        (false, false) => egui::Rect::NOTHING,
    }
}

fn toolbar_extent(rect: egui::Rect, pos: ToolbarPosition) -> f32 {
    if pos.is_horizontal() {
        rect.height()
    } else {
        rect.width()
    }
}

fn active_pages_rect(app: &PaperCraftApp) -> Option<egui::Rect> {
    app.view
        .pages_sidebar_open
        .then_some(app.view.last_pages_rect)
        .flatten()
        .filter(|r| rect_is_valid(*r))
}

fn active_inspector_rect(app: &PaperCraftApp) -> Option<egui::Rect> {
    app.view
        .inspector_open
        .then_some(app.view.last_inspector_rect)
        .flatten()
        .filter(|r| rect_is_valid(*r))
}

fn derive_editor_workspace_rect(app: &PaperCraftApp, avail: egui::Rect) -> egui::Rect {
    if !rect_is_valid(avail) {
        return avail;
    }
    let mid_x = avail.center().x;
    let mut left = avail.left();
    let mut right = avail.right();
    for sidebar in [active_pages_rect(app), active_inspector_rect(app)]
        .into_iter()
        .flatten()
    {
        if sidebar.center().x < mid_x {
            left = left.max(sidebar.right());
        } else {
            right = right.min(sidebar.left());
        }
    }
    if right - left > 24.0 {
        egui::Rect::from_min_max(
            egui::pos2(left, avail.top()),
            egui::pos2(right, avail.bottom()),
        )
    } else {
        avail
    }
}

fn adjust_bottom_handle_left(
    app: &PaperCraftApp,
    center_bounds: egui::Rect,
    avail: egui::Rect,
    len: f32,
) -> f32 {
    let min_x = center_bounds.left();
    let max_x = (center_bounds.right() - len).max(min_x);
    let mut left = (center_bounds.center().x - len * 0.5).clamp(min_x, max_x);
    let auto_hide_state = &app.view.motion.toolbar_auto_hide;
    if auto_hide_state.reveal > 0.01
        && auto_hide_state.last_position == Some(ToolbarPosition::Bottom)
        && rect_is_valid(auto_hide_state.last_handle_rect)
    {
        return (auto_hide_state.last_handle_rect.center().x - len * 0.5).clamp(min_x, max_x);
    }
    if let Some(hud) = app.view.last_bottom_hud_rect.filter(|r| rect_is_valid(*r)) {
        let dock_y = avail.bottom();
        let candidate = egui::Rect::from_min_size(
            egui::pos2(left, (dock_y - AUTO_HIDE_HANDLE_THICKNESS).max(avail.top())),
            Vec2::new(len, AUTO_HIDE_HANDLE_THICKNESS),
        );
        if candidate.expand(6.0).intersects(hud) {
            let shifted = (hud.left() - 8.0 - len).max(min_x + 8.0);
            if shifted + len <= hud.left() - 4.0 {
                left = shifted;
            }
        }
    }
    left
}

fn compute_auto_hide_geometry(
    app: &PaperCraftApp,
    avail: egui::Rect,
    workspace_rect: egui::Rect,
) -> AutoHideGeometry {
    let pos = app.session.prefs.toolbar_position;
    let center_bounds = if rect_is_valid(workspace_rect) {
        workspace_rect
    } else {
        avail
    };
    let full_size = match pos {
        ToolbarPosition::Top | ToolbarPosition::Bottom => app
            .view
            .motion
            .toolbar_auto_hide
            .last_full_size
            .filter(|s| s.is_finite() && *s >= 32.0)
            .unwrap_or(TOOLBAR_ROW_HEIGHT + 10.0),
        ToolbarPosition::Left | ToolbarPosition::Right => {
            let after_tabs_w =
                (avail.width() - crate::tab_strip::TAB_STRIP_VERTICAL_WIDTH).max(0.0);
            vertical_toolbar_width(after_tabs_w, avail.height())
        }
    };

    let (handle_visual_rect, handle_hit_rect, edge_strip, corner_strips) = match pos {
        ToolbarPosition::Top => {
            let dock_y = avail.top();
            let len = AUTO_HIDE_HANDLE_LENGTH.min((center_bounds.width() - 24.0).max(24.0));
            let left = (center_bounds.center().x - len * 0.5).clamp(
                center_bounds.left(),
                (center_bounds.right() - len).max(center_bounds.left()),
            );
            let vis_bottom = (dock_y + AUTO_HIDE_HANDLE_THICKNESS).min(avail.bottom());
            let visual = ordered_rect(egui::pos2(left, dock_y), egui::pos2(left + len, vis_bottom));
            let hit = ordered_rect(
                egui::pos2(
                    (left - AUTO_HIDE_HANDLE_HIT_PAD).max(center_bounds.left()),
                    dock_y,
                ),
                egui::pos2(
                    (left + len + AUTO_HIDE_HANDLE_HIT_PAD).min(center_bounds.right()),
                    (dock_y + AUTO_HIDE_HANDLE_THICKNESS + AUTO_HIDE_HANDLE_HIT_PAD)
                        .min(avail.bottom()),
                ),
            );
            let inner_bottom = (dock_y + AUTO_HIDE_EDGE_STRIP_PX).min(avail.bottom());
            let strip = ordered_rect(
                egui::pos2(avail.left(), dock_y),
                egui::pos2(avail.right(), inner_bottom),
            );
            let corner_len = AUTO_HIDE_CORNER_POCKET_LEN.min(center_bounds.width() * 0.35);
            let corner_bottom =
                (dock_y + AUTO_HIDE_CORNER_POCKET_DEPTH).min(center_bounds.bottom());
            let corners = [
                ordered_rect(
                    egui::pos2(center_bounds.left(), dock_y),
                    egui::pos2(center_bounds.left() + corner_len, corner_bottom),
                ),
                ordered_rect(
                    egui::pos2(center_bounds.right() - corner_len, dock_y),
                    egui::pos2(center_bounds.right(), corner_bottom),
                ),
            ];
            (visual, hit, strip, corners)
        }
        ToolbarPosition::Bottom => {
            let dock_y = avail.bottom();
            let len = AUTO_HIDE_HANDLE_LENGTH.min((center_bounds.width() - 24.0).max(24.0));
            let left = adjust_bottom_handle_left(app, center_bounds, avail, len);
            let vis_top = (dock_y - AUTO_HIDE_HANDLE_THICKNESS).max(avail.top());
            let visual = ordered_rect(egui::pos2(left, vis_top), egui::pos2(left + len, dock_y));
            let hit = ordered_rect(
                egui::pos2(
                    (left - AUTO_HIDE_HANDLE_HIT_PAD).max(center_bounds.left()),
                    (dock_y - AUTO_HIDE_HANDLE_THICKNESS - AUTO_HIDE_HANDLE_HIT_PAD)
                        .max(avail.top()),
                ),
                egui::pos2(
                    (left + len + AUTO_HIDE_HANDLE_HIT_PAD).min(center_bounds.right()),
                    dock_y,
                ),
            );
            let inner_top = (dock_y - AUTO_HIDE_EDGE_STRIP_PX).max(avail.top());
            let strip = ordered_rect(
                egui::pos2(avail.left(), inner_top),
                egui::pos2(avail.right(), dock_y),
            );
            let corner_len = AUTO_HIDE_CORNER_POCKET_LEN.min(center_bounds.width() * 0.35);
            let corner_top = (dock_y - AUTO_HIDE_CORNER_POCKET_DEPTH).max(center_bounds.top());
            let corners = [
                ordered_rect(
                    egui::pos2(center_bounds.left(), corner_top),
                    egui::pos2(center_bounds.left() + corner_len, dock_y),
                ),
                ordered_rect(
                    egui::pos2(center_bounds.right() - corner_len, corner_top),
                    egui::pos2(center_bounds.right(), dock_y),
                ),
            ];
            (visual, hit, strip, corners)
        }
        ToolbarPosition::Left => {
            let dock_x = center_bounds.left();
            let len = AUTO_HIDE_HANDLE_LENGTH.min((center_bounds.height() - 24.0).max(24.0));
            let top = (center_bounds.center().y - len * 0.5).clamp(
                center_bounds.top(),
                (center_bounds.bottom() - len).max(center_bounds.top()),
            );
            let vis_right = (dock_x + AUTO_HIDE_HANDLE_THICKNESS).min(center_bounds.right());
            let visual = ordered_rect(egui::pos2(dock_x, top), egui::pos2(vis_right, top + len));
            let hit = ordered_rect(
                egui::pos2(
                    dock_x,
                    (top - AUTO_HIDE_HANDLE_HIT_PAD).max(center_bounds.top()),
                ),
                egui::pos2(
                    (dock_x + AUTO_HIDE_HANDLE_THICKNESS + AUTO_HIDE_HANDLE_HIT_PAD)
                        .min(center_bounds.right()),
                    (top + len + AUTO_HIDE_HANDLE_HIT_PAD).min(center_bounds.bottom()),
                ),
            );
            let inner_right = (dock_x + AUTO_HIDE_EDGE_STRIP_PX).min(center_bounds.right());
            let strip = ordered_rect(
                egui::pos2(dock_x, center_bounds.top()),
                egui::pos2(inner_right, center_bounds.bottom()),
            );
            let corner_len = AUTO_HIDE_CORNER_POCKET_LEN.min(center_bounds.height() * 0.35);
            let corner_right = (dock_x + AUTO_HIDE_CORNER_POCKET_DEPTH).min(center_bounds.right());
            let corners = [
                ordered_rect(
                    egui::pos2(dock_x, center_bounds.top()),
                    egui::pos2(corner_right, center_bounds.top() + corner_len),
                ),
                ordered_rect(
                    egui::pos2(dock_x, center_bounds.bottom() - corner_len),
                    egui::pos2(corner_right, center_bounds.bottom()),
                ),
            ];
            (visual, hit, strip, corners)
        }
        ToolbarPosition::Right => {
            let dock_x = center_bounds.right();
            let len = AUTO_HIDE_HANDLE_LENGTH.min((center_bounds.height() - 24.0).max(24.0));
            let top = (center_bounds.center().y - len * 0.5).clamp(
                center_bounds.top(),
                (center_bounds.bottom() - len).max(center_bounds.top()),
            );
            let vis_left = (dock_x - AUTO_HIDE_HANDLE_THICKNESS).max(center_bounds.left());
            let visual = ordered_rect(egui::pos2(vis_left, top), egui::pos2(dock_x, top + len));
            let hit = ordered_rect(
                egui::pos2(
                    (dock_x - AUTO_HIDE_HANDLE_THICKNESS - AUTO_HIDE_HANDLE_HIT_PAD)
                        .max(center_bounds.left()),
                    (top - AUTO_HIDE_HANDLE_HIT_PAD).max(center_bounds.top()),
                ),
                egui::pos2(
                    dock_x,
                    (top + len + AUTO_HIDE_HANDLE_HIT_PAD).min(center_bounds.bottom()),
                ),
            );
            let inner_left = (dock_x - AUTO_HIDE_EDGE_STRIP_PX).max(center_bounds.left());
            let strip = ordered_rect(
                egui::pos2(inner_left, center_bounds.top()),
                egui::pos2(dock_x, center_bounds.bottom()),
            );
            let corner_len = AUTO_HIDE_CORNER_POCKET_LEN.min(center_bounds.height() * 0.35);
            let corner_left = (dock_x - AUTO_HIDE_CORNER_POCKET_DEPTH).max(center_bounds.left());
            let corners = [
                ordered_rect(
                    egui::pos2(corner_left, center_bounds.top()),
                    egui::pos2(dock_x, center_bounds.top() + corner_len),
                ),
                ordered_rect(
                    egui::pos2(corner_left, center_bounds.bottom() - corner_len),
                    egui::pos2(dock_x, center_bounds.bottom()),
                ),
            ];
            (visual, hit, strip, corners)
        }
    };

    AutoHideGeometry {
        pos,
        avail,
        handle_visual_rect,
        handle_hit_rect,
        edge_strip,
        corner_strips,
        full_size,
    }
}

fn point_in_same_edge_drawer(app: &PaperCraftApp, pos: Pos2) -> bool {
    if !app.session.prefs.toolbar_position.is_vertical() {
        return false;
    }
    active_pages_rect(app).is_some_and(|r| r.contains(pos))
        || active_inspector_rect(app).is_some_and(|r| r.contains(pos))
}

fn point_in_bottom_hud(app: &PaperCraftApp, pos: Pos2) -> bool {
    app.view
        .last_bottom_hud_rect
        .is_some_and(|r| rect_is_valid(r) && r.contains(pos))
}

fn point_in_edge_trigger_exclusion(app: &PaperCraftApp, pos: Pos2) -> bool {
    point_in_same_edge_drawer(app, pos) || point_in_bottom_hud(app, pos)
}

fn primary_press_origin_in_frame(ctx: &egui::Context) -> Option<Pos2> {
    ctx.input(|i| {
        let from_event = i.events.iter().find_map(|ev| match ev {
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                ..
            } => Some(*pos),
            egui::Event::Touch {
                phase: egui::TouchPhase::Start,
                pos,
                ..
            } => Some(*pos),
            _ => None,
        });
        from_event.or_else(|| {
            i.pointer
                .button_pressed(egui::PointerButton::Primary)
                .then(|| {
                    i.pointer
                        .press_origin()
                        .or_else(|| i.pointer.interact_pos())
                })
                .flatten()
        })
    })
}

fn auto_hide_canvas_drawing_busy(app: &PaperCraftApp) -> bool {
    app.session.live_stroke.is_some()
        || app.session.live_eraser.is_some()
        || app.view.pan_dragging
        || app.view.shape_drag_start.is_some()
        || app.view.selection_drag.is_some()
        || app.view.ruler_drag_mode.is_some()
}

fn auto_hide_canvas_busy(app: &PaperCraftApp) -> bool {
    auto_hide_canvas_drawing_busy(app) || app.view.color_dock.is_dragging
}

fn point_in_auto_hide_toolbar(app: &PaperCraftApp, pos: Pos2) -> bool {
    let state = &app.view.motion.toolbar_auto_hide;
    if state.reveal <= 0.05 {
        return false;
    }
    let contains = |r: egui::Rect| {
        if !rect_is_valid(r) {
            return false;
        }
        let hit_rect = if state.reveal >= 0.95 && state.last_target_visible {
            r.expand(4.0)
        } else {
            r
        };
        hit_rect.contains(pos)
    };
    contains(state.last_toolbar_rect) || contains(state.last_secondary_toolbar_rect)
}

fn point_in_auto_hide_edge_trigger(
    app: &PaperCraftApp,
    geom: &AutoHideGeometry,
    pos: Pos2,
) -> bool {
    if point_in_edge_trigger_exclusion(app, pos) {
        return false;
    }
    let prev_handle_rect = app.view.motion.toolbar_auto_hide.last_handle_rect;
    (rect_is_valid(geom.handle_hit_rect) && geom.handle_hit_rect.contains(pos))
        || (rect_is_valid(prev_handle_rect) && prev_handle_rect.contains(pos))
        || geom
            .edge_triggers()
            .into_iter()
            .any(|r| rect_is_valid(r) && r.contains(pos))
}

fn point_in_auto_hide_dismiss_zone(
    app: &PaperCraftApp,
    geom: &AutoHideGeometry,
    pos: Pos2,
) -> bool {
    if !pos.x.is_finite()
        || !pos.y.is_finite()
        || !rect_is_valid(geom.avail)
        || !geom.avail.contains(pos)
    {
        return false;
    }
    if point_in_same_edge_drawer(app, pos) || point_in_auto_hide_toolbar(app, pos) {
        return false;
    }
    !point_in_auto_hide_edge_trigger(app, geom, pos)
}

fn classify_auto_hide_press(
    app: &PaperCraftApp,
    geom: &AutoHideGeometry,
    press_pos: Option<Pos2>,
    modal_open: bool,
    canvas_busy: bool,
    popover_holds_toolbar: bool,
) -> PressAutoHideAction {
    if modal_open {
        return PressAutoHideAction::Dismiss;
    }
    let Some(pos) = press_pos else {
        return PressAutoHideAction::None;
    };
    let reveal_now = app.view.motion.toolbar_auto_hide.reveal;
    let in_edge_or_handle = point_in_auto_hide_edge_trigger(app, geom, pos);
    if reveal_now < 0.95 && !canvas_busy && in_edge_or_handle {
        PressAutoHideAction::PinOpen
    } else if point_in_auto_hide_toolbar(app, pos) {
        PressAutoHideAction::RefreshToolbar
    } else if !point_in_same_edge_drawer(app, pos) && !popover_holds_toolbar && !in_edge_or_handle {
        PressAutoHideAction::Dismiss
    } else {
        PressAutoHideAction::None
    }
}

fn step_auto_hide_resize_settle(
    state: &mut crate::motion::ToolbarAutoHideState,
    avail: egui::Rect,
    dt: f32,
    modal_open: bool,
    canvas_drawing_busy: bool,
    has_press: bool,
) -> Option<bool> {
    if modal_open || canvas_drawing_busy || has_press {
        state.resize_settle_s = 0.0;
        return None;
    }
    if state.initialized
        && state.prev_enabled
        && rect_is_valid(state.last_avail_rect)
        && rect_is_valid(avail)
    {
        let dw = (avail.width() - state.last_avail_rect.width()).abs();
        let dh = (avail.height() - state.last_avail_rect.height()).abs();
        if dw > 12.0 || dh > 12.0 {
            if state.resize_settle_s <= 0.0 {
                state.resize_settle_visible = state.reveal > 0.5;
            }
            state.resize_settle_s = state.resize_settle_s.max(0.25);
        }
    }
    if state.resize_settle_s > 0.0 {
        state.resize_settle_s = (state.resize_settle_s - dt).max(0.0);
        return Some(state.resize_settle_visible);
    }
    None
}

fn init_auto_hide_state_if_needed(
    state: &mut crate::motion::ToolbarAutoHideState,
    pos: ToolbarPosition,
) {
    if !state.initialized || !state.prev_enabled {
        if !state.initialized {
            state.initialized = true;
            state.reveal = 0.0;
        }
        state.prev_enabled = true;
        state.hover_open = false;
        state.activated_by_stylus = false;
        state.pinned_by_click = false;
        state.was_hovered_in_toolbar = false;
        state.position_menu_open = false;
        state.tab_strip_hold = false;
        state.linger_remaining_s = 0.0;
        state.resize_settle_s = 0.0;
        state.last_position = Some(pos);
    }
    if state.last_position != Some(pos) {
        state.last_full_size = None;
        state.last_position = Some(pos);
        state.linger_remaining_s = AUTO_HIDE_PEEK_LINGER_S;
    }
}

struct AutoHideInteraction {
    modal_open: bool,
    canvas_drawing_busy: bool,
    mouse_pos: Option<Pos2>,
    pen_pos: Option<Pos2>,
    pointer_in_toolbar: bool,
    edge_hover_ok: bool,
    pointer_in_dismiss_zone: bool,
    popover_holds_toolbar: bool,
    press_action: PressAutoHideAction,
    resize_settle: Option<bool>,
}

fn apply_auto_hide_interaction(
    state: &mut crate::motion::ToolbarAutoHideState,
    input: &AutoHideInteraction,
) {
    if input.modal_open || input.canvas_drawing_busy {
        state.hover_open = false;
        state.activated_by_stylus = false;
        state.pinned_by_click = false;
        state.was_hovered_in_toolbar = false;
        if input.modal_open {
            state.position_menu_open = false;
            state.tab_strip_hold = false;
        }
        state.linger_remaining_s = 0.0;
        return;
    }
    if input.mouse_pos.is_some() {
        state.activated_by_stylus = false;
    }
    if input.pointer_in_toolbar {
        state.was_hovered_in_toolbar = true;
    }
    if input.edge_hover_ok {
        state.hover_open = true;
        if input.mouse_pos.is_none() && input.pen_pos.is_some() {
            state.activated_by_stylus = true;
        }
    }
    match input.press_action {
        PressAutoHideAction::PinOpen => {
            state.pinned_by_click = true;
            state.hover_open = false;
            state.activated_by_stylus = false;
            state.was_hovered_in_toolbar = false;
            state.linger_remaining_s = AUTO_HIDE_LINGER_S;
        }
        PressAutoHideAction::RefreshToolbar => {
            state.linger_remaining_s = state.linger_remaining_s.max(AUTO_HIDE_LINGER_S);
        }
        PressAutoHideAction::Dismiss => {
            state.pinned_by_click = false;
            state.hover_open = false;
            state.activated_by_stylus = false;
            state.was_hovered_in_toolbar = false;
            state.linger_remaining_s = 0.0;
        }
        PressAutoHideAction::None => {}
    }
    if input.pointer_in_dismiss_zone
        && !input.popover_holds_toolbar
        && input.resize_settle != Some(true)
    {
        state.hover_open = false;
        state.activated_by_stylus = false;
        if state.pinned_by_click && state.was_hovered_in_toolbar {
            state.pinned_by_click = false;
        }
        state.was_hovered_in_toolbar = false;
        state.linger_remaining_s = 0.0;
    }
}

fn step_toolbar_auto_hide(
    app: &mut PaperCraftApp,
    ctx: &egui::Context,
    geom: &AutoHideGeometry,
) -> bool {
    let (now_s, dt) = ctx.input(|i| (i.time, crate::motion::sanitize_dt(i.stable_dt)));
    if app.view.motion.toolbar_auto_hide.prev_enabled
        && now_s.is_finite()
        && app
            .view
            .motion
            .toolbar_auto_hide
            .last_step_time_s
            .is_some_and(|prev| (now_s - prev).abs() <= 1e-9)
    {
        return app.view.motion.toolbar_auto_hide.last_target_visible;
    }

    let canvas_busy = auto_hide_canvas_busy(app);
    let canvas_drawing_busy = auto_hide_canvas_drawing_busy(app);
    let modal_open = app.view.active_modal.is_some() || app.view.motion.modal.rendered.is_some();
    let (primary_down, live_pointer_pos) = ctx.input(|i| {
        let down = i.pointer.primary_down();
        let pos = i
            .pointer
            .hover_pos()
            .or_else(|| down.then(|| i.pointer.interact_pos()).flatten());
        (down, pos)
    });
    let mouse_pos = (!app.stylus.is_pen_in_proximity())
        .then_some(live_pointer_pos)
        .flatten();
    let pen_pos = app
        .stylus
        .is_pen_in_proximity()
        .then(|| app.stylus.last_pen_pos().or(live_pointer_pos))
        .flatten();
    let active_pointer_pos = pen_pos.or(mouse_pos);
    let last_toolbar_rect = app.view.motion.toolbar_auto_hide.last_toolbar_rect;
    app.view.motion.fullscreen_hold.sync_auto_hide_engagement(
        primary_down,
        active_pointer_pos,
        last_toolbar_rect,
    );
    let popover_holds_toolbar = !modal_open
        && (app.view.elements_popover_open
            || app.view.smoothing_popover_open
            || app.view.snap_popover_open
            || app.view.toolbar_overflow_popover_open
            || app.view.color_picker.open
            || app.view.motion.toolbar_auto_hide.position_menu_open
            || app.view.motion.toolbar_auto_hide.tab_strip_hold
            || (primary_down && app.view.motion.fullscreen_hold.is_pointer_engaged()));
    let press_pos = primary_press_origin_in_frame(ctx);
    let excluded = [mouse_pos, pen_pos]
        .into_iter()
        .flatten()
        .any(|p| point_in_edge_trigger_exclusion(app, p));
    let pointer_in_toolbar = [mouse_pos, pen_pos]
        .into_iter()
        .flatten()
        .any(|p| point_in_auto_hide_toolbar(app, p));
    let pointer_in_edge = [mouse_pos, pen_pos]
        .into_iter()
        .flatten()
        .any(|p| point_in_auto_hide_edge_trigger(app, geom, p));
    let pointer_in_dismiss_zone = [mouse_pos, pen_pos]
        .into_iter()
        .flatten()
        .any(|p| point_in_auto_hide_dismiss_zone(app, geom, p));
    let press_action = classify_auto_hide_press(
        app,
        geom,
        press_pos,
        modal_open,
        canvas_busy,
        popover_holds_toolbar,
    );

    let state = &mut app.view.motion.toolbar_auto_hide;
    state.last_edge_click_rects = geom.edge_triggers();
    init_auto_hide_state_if_needed(state, geom.pos);

    let resize_settle = step_auto_hide_resize_settle(
        state,
        geom.avail,
        dt,
        modal_open,
        canvas_drawing_busy,
        !matches!(press_action, PressAutoHideAction::None),
    );
    let edge_hover_ok =
        !canvas_busy && !excluded && pointer_in_edge && resize_settle != Some(false);
    apply_auto_hide_interaction(
        state,
        &AutoHideInteraction {
            modal_open,
            canvas_drawing_busy,
            mouse_pos,
            pen_pos,
            pointer_in_toolbar,
            edge_hover_ok,
            pointer_in_dismiss_zone,
            popover_holds_toolbar,
            press_action,
            resize_settle,
        },
    );

    let pointer_exited = state.hover_open
        && pen_pos.is_none()
        && mouse_pos.is_none()
        && !pointer_in_toolbar
        && !popover_holds_toolbar;
    let stay_open_hold =
        !modal_open && ((state.hover_open && !pointer_exited) || state.pinned_by_click);
    let active_hold = !modal_open
        && (resize_settle == Some(true)
            || popover_holds_toolbar
            || pointer_in_toolbar
            || edge_hover_ok
            || stay_open_hold);
    if active_hold {
        state.linger_remaining_s = state.linger_remaining_s.max(AUTO_HIDE_LINGER_S);
    } else if state.linger_remaining_s > 0.0 {
        state.linger_remaining_s = (state.linger_remaining_s - dt).max(0.0);
        if pointer_exited && state.linger_remaining_s <= 0.0 {
            state.hover_open = false;
            state.activated_by_stylus = false;
        }
    } else if pointer_exited {
        state.hover_open = false;
        state.activated_by_stylus = false;
    }

    let target_visible = !modal_open
        && (resize_settle == Some(true)
            || (resize_settle != Some(false) && (active_hold || state.linger_remaining_s > 0.0)));
    let target = if target_visible { 1.0 } else { 0.0 };
    let dur = if target_visible {
        AUTO_HIDE_REVEAL_DURATION_S
    } else {
        AUTO_HIDE_HIDE_DURATION_S
    };
    state.reveal = crate::motion::step_towards(state.reveal, target, dt, dur);
    state.last_target_visible = target_visible;
    state.last_step_time_s = now_s.is_finite().then_some(now_s);
    if (state.reveal - target).abs() > 0.001 {
        ctx.request_repaint();
    } else if (state.linger_remaining_s > 0.0 && !active_hold) || state.resize_settle_s > 0.0 {
        ctx.request_repaint_after(std::time::Duration::from_millis(33));
    }
    target_visible
}

enum PressAutoHideAction {
    None,
    PinOpen,
    RefreshToolbar,
    Dismiss,
}

fn sliding_chrome_rects(
    pos: ToolbarPosition,
    panel_rect: egui::Rect,
    tab_size: f32,
    toolbar_size: f32,
) -> (egui::Rect, egui::Rect) {
    let combined = tab_size + toolbar_size;
    match pos {
        ToolbarPosition::Top => {
            let y0 = panel_rect.bottom() - combined;
            let tab_rect = egui::Rect::from_min_size(
                egui::pos2(panel_rect.left(), y0),
                Vec2::new(panel_rect.width(), tab_size),
            );
            let bar_rect = egui::Rect::from_min_size(
                egui::pos2(panel_rect.left(), y0 + tab_size),
                Vec2::new(panel_rect.width(), toolbar_size),
            );
            (tab_rect, bar_rect)
        }
        ToolbarPosition::Bottom => {
            let y0 = panel_rect.top();
            let bar_rect = egui::Rect::from_min_size(
                egui::pos2(panel_rect.left(), y0),
                Vec2::new(panel_rect.width(), toolbar_size),
            );
            let tab_rect = egui::Rect::from_min_size(
                egui::pos2(panel_rect.left(), y0 + toolbar_size),
                Vec2::new(panel_rect.width(), tab_size),
            );
            (tab_rect, bar_rect)
        }
        ToolbarPosition::Left => {
            let x0 = panel_rect.right() - combined;
            let tab_rect = egui::Rect::from_min_size(
                egui::pos2(x0, panel_rect.top()),
                Vec2::new(tab_size, panel_rect.height()),
            );
            let bar_rect = egui::Rect::from_min_size(
                egui::pos2(x0 + tab_size, panel_rect.top()),
                Vec2::new(toolbar_size, panel_rect.height()),
            );
            (tab_rect, bar_rect)
        }
        ToolbarPosition::Right => {
            let x0 = panel_rect.left();
            let bar_rect = egui::Rect::from_min_size(
                egui::pos2(x0, panel_rect.top()),
                Vec2::new(toolbar_size, panel_rect.height()),
            );
            let tab_rect = egui::Rect::from_min_size(
                egui::pos2(x0 + toolbar_size, panel_rect.top()),
                Vec2::new(tab_size, panel_rect.height()),
            );
            (tab_rect, bar_rect)
        }
    }
}

fn draw_sliding_editor_chrome(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    geom: &AutoHideGeometry,
    t: &Tokens,
) -> (egui::Rect, Option<f32>, bool) {
    let eased = crate::motion::ease_out_cubic(app.view.motion.toolbar_auto_hide.reveal);
    let tab_size = crate::tab_strip::strip_extent(geom.pos);
    let combined_size = tab_size + geom.full_size;
    let visible_size = (combined_size * eased).round().max(1.0);
    let anim_frame = egui::Frame::NONE.fill(t.header_bg);
    let (horiz_inner, vert_inner) = horizontal_toolbar_frames(Color32::TRANSPARENT);
    let mut measured_horiz_h: Option<f32> = None;
    let mut tab_strip_hold = false;

    let mut render_panel_child = |app: &mut PaperCraftApp, ui: &mut egui::Ui| {
        let panel_rect = ui.max_rect();
        let clip_rect = ui.clip_rect().intersect(panel_rect);
        let (tab_max, bar_max) =
            sliding_chrome_rects(geom.pos, panel_rect, tab_size, geom.full_size);

        let mut tab_child = ui.new_child(
            egui::UiBuilder::new()
                .scope_id(ui.make_persistent_id("papercraft_tab_strip_anim_content"))
                .max_rect(tab_max)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        tab_child.set_clip_rect(clip_rect);
        tab_child.multiply_opacity(eased);
        let tab_out = crate::tab_strip::show_embedded(app, &mut tab_child, geom.pos, t);
        tab_strip_hold = tab_out.interactive_hold;

        let mut bar_child = ui.new_child(
            egui::UiBuilder::new()
                .scope_id(ui.make_persistent_id("papercraft_toolbar_anim_content"))
                .max_rect(bar_max)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        bar_child.set_clip_rect(clip_rect);
        bar_child.multiply_opacity(eased);
        match geom.pos {
            ToolbarPosition::Top | ToolbarPosition::Bottom => {
                let frame_resp = horiz_inner.show(&mut bar_child, |ui| {
                    draw_horizontal_toolbar(app, ui, t);
                });
                let h = frame_resp.response.rect.height();
                if h.is_finite() && h >= 32.0 {
                    measured_horiz_h = Some(h);
                }
            }
            ToolbarPosition::Left => {
                vert_inner.show(&mut bar_child, |ui| {
                    draw_vertical_toolbar(app, ui, SidebarEdge::Left, geom.full_size, t);
                });
            }
            ToolbarPosition::Right => {
                vert_inner.show(&mut bar_child, |ui| {
                    draw_vertical_toolbar(app, ui, SidebarEdge::Right, geom.full_size, t);
                });
            }
        }
        crate::tab_strip::paint_active_tab_bridge(&bar_child, &tab_out, t);
    };

    let rect = match geom.pos {
        ToolbarPosition::Top => {
            egui::Panel::top("papercraft_toolbar_anim")
                .resizable(false)
                .show_separator_line(false)
                .exact_size(visible_size)
                .frame(anim_frame)
                .show(ui, |ui| render_panel_child(app, ui))
                .response
                .rect
        }
        ToolbarPosition::Bottom => {
            egui::Panel::bottom("papercraft_toolbar_bottom_anim")
                .resizable(false)
                .show_separator_line(false)
                .exact_size(visible_size)
                .frame(anim_frame)
                .show(ui, |ui| render_panel_child(app, ui))
                .response
                .rect
        }
        ToolbarPosition::Left => {
            egui::Panel::left("papercraft_toolbar_left_anim")
                .resizable(false)
                .show_separator_line(false)
                .exact_size(visible_size)
                .frame(anim_frame)
                .show(ui, |ui| render_panel_child(app, ui))
                .response
                .rect
        }
        ToolbarPosition::Right => {
            egui::Panel::right("papercraft_toolbar_right_anim")
                .resizable(false)
                .show_separator_line(false)
                .exact_size(visible_size)
                .frame(anim_frame)
                .show(ui, |ui| render_panel_child(app, ui))
                .response
                .rect
        }
    };
    (rect, measured_horiz_h, tab_strip_hold)
}

fn draw_sliding_mobile_tool_dock_panel(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    primary_pos: ToolbarPosition,
    t: &Tokens,
) -> egui::Rect {
    let eased = crate::motion::ease_out_cubic(app.view.motion.toolbar_auto_hide.reveal);
    let visible_h = (MOBILE_TOOL_DOCK_HEIGHT * eased).round().max(1.0);
    let anim_frame = egui::Frame::NONE.fill(t.header_bg);
    let (horiz_inner, _) = horizontal_toolbar_frames(Color32::TRANSPARENT);

    let render_dock = |app: &mut PaperCraftApp, ui: &mut egui::Ui| {
        let panel_rect = ui.max_rect();
        let clip_rect = ui.clip_rect().intersect(panel_rect);
        let dock_y = match primary_pos {
            ToolbarPosition::Top => panel_rect.top(),
            ToolbarPosition::Bottom => panel_rect.bottom() - MOBILE_TOOL_DOCK_HEIGHT,
            ToolbarPosition::Left | ToolbarPosition::Right => panel_rect.top(),
        };
        let dock_max = egui::Rect::from_min_size(
            egui::pos2(panel_rect.left(), dock_y),
            Vec2::new(panel_rect.width(), MOBILE_TOOL_DOCK_HEIGHT),
        );
        let mut dock_child = ui.new_child(
            egui::UiBuilder::new()
                .scope_id(ui.make_persistent_id("papercraft_mobile_tool_dock_anim_content"))
                .max_rect(dock_max)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        dock_child.set_clip_rect(clip_rect);
        dock_child.multiply_opacity(eased);
        horiz_inner.show(&mut dock_child, |ui| {
            draw_mobile_tool_dock(app, ui, t);
        });
    };

    match primary_pos {
        ToolbarPosition::Top => {
            egui::Panel::bottom("papercraft_mobile_tool_dock_bottom_anim")
                .resizable(false)
                .show_separator_line(false)
                .exact_size(visible_h)
                .frame(anim_frame)
                .show(ui, |ui| render_dock(app, ui))
                .response
                .rect
        }
        ToolbarPosition::Bottom => {
            egui::Panel::top("papercraft_mobile_tool_dock_top_anim")
                .resizable(false)
                .show_separator_line(false)
                .exact_size(visible_h)
                .frame(anim_frame)
                .show(ui, |ui| render_dock(app, ui))
                .response
                .rect
        }
        ToolbarPosition::Left | ToolbarPosition::Right => egui::Rect::NOTHING,
    }
}

fn draw_auto_hide_reveal_handle(
    app: &mut PaperCraftApp,
    ui: &egui::Ui,
    geom: &AutoHideGeometry,
    t: &Tokens,
) {
    let modal_open = app.view.active_modal.is_some() || app.view.motion.modal.rendered.is_some();
    let eased = crate::motion::ease_out_cubic(app.view.motion.toolbar_auto_hide.reveal);
    let handle_alpha = crate::motion::clamp01(1.0 - eased * 1.35);
    if modal_open
        || handle_alpha <= 0.01
        || !rect_is_valid(geom.handle_visual_rect)
        || !rect_is_valid(geom.handle_hit_rect)
    {
        app.view.motion.toolbar_auto_hide.last_handle_rect = egui::Rect::NOTHING;
        return;
    }

    let area_id = ui.make_persistent_id("papercraft_toolbar_reveal_handle");
    let visual_offset = geom.handle_visual_rect.min - geom.handle_hit_rect.min;
    let visual_size = geom.handle_visual_rect.size();
    let corners: [f32; 4] = match geom.pos {
        ToolbarPosition::Top => [0.0, 0.0, 8.0, 8.0],
        ToolbarPosition::Bottom => [8.0, 8.0, 0.0, 0.0],
        ToolbarPosition::Left => [0.0, 8.0, 8.0, 0.0],
        ToolbarPosition::Right => [8.0, 0.0, 0.0, 8.0],
    };
    let icon = match geom.pos {
        ToolbarPosition::Top => Icon::ChevronDown,
        ToolbarPosition::Bottom => Icon::ChevronUp,
        ToolbarPosition::Left => Icon::NextPage,
        ToolbarPosition::Right => Icon::PrevPage,
    };
    let canvas_busy = auto_hide_canvas_busy(app);
    let pointer_in_excluded = ui
        .ctx()
        .input(|i| i.pointer.hover_pos())
        .is_some_and(|p| point_in_edge_trigger_exclusion(app, p));
    let interactive = handle_alpha > 0.2 && !canvas_busy && !pointer_in_excluded;
    let mut handle_clicked = false;
    let mut handle_hovered = false;
    let mut handle_focused = false;
    let mut hit_rect = geom.handle_hit_rect;

    egui::Area::new(area_id)
        .order(egui::Order::Middle)
        .fixed_pos(geom.handle_hit_rect.min)
        .default_size(geom.handle_hit_rect.size())
        .constrain_to(geom.avail)
        .interactable(interactive)
        .fade_in(false)
        .show(ui.ctx(), |ui| {
            let (_, resp) = ui.allocate_exact_size(geom.handle_hit_rect.size(), Sense::click());
            let resp = resp
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text("Show toolbar (hover or click)");
            hit_rect = resp.rect;
            handle_clicked = resp.clicked();
            handle_hovered = resp.hovered();
            handle_focused = resp.has_focus();

            let visual_rect = egui::Rect::from_min_size(resp.rect.min + visual_offset, visual_size);
            let hov = if handle_focused {
                1.0
            } else {
                crate::motion::hover_factor(ui.ctx(), resp.id.with("hov"), resp.hovered())
            };
            let rest_fill = t
                .panel_bg
                .gamma_multiply(if t.is_dark { 0.90 } else { 0.94 });
            let fill = crate::motion::lerp_color(rest_fill, t.accent_soft, hov)
                .gamma_multiply(handle_alpha);
            let border = crate::motion::lerp_color(t.border, t.accent, hov * 0.65)
                .gamma_multiply(handle_alpha);
            let icon_color = crate::motion::lerp_color(t.icon_fg_muted, t.accent_icon_fg(), hov)
                .gamma_multiply(handle_alpha);
            let p = ui.painter();
            crate::squircle::paint_squircle_corners(
                p,
                visual_rect,
                corners,
                fill,
                Stroke::new(1.0, border),
            );
            let icon_rect = egui::Rect::from_center_size(visual_rect.center(), Vec2::splat(11.0));
            paint_icon(p, icon_rect, icon, icon_color);
        });

    let state = &mut app.view.motion.toolbar_auto_hide;
    state.last_handle_rect = hit_rect;
    let can_activate =
        handle_alpha > 0.2 && !canvas_busy && (!pointer_in_excluded || handle_focused);
    let settled_for_hover = state.last_target_visible || state.reveal <= 0.15;
    if can_activate && handle_clicked {
        state.pinned_by_click = true;
        state.was_hovered_in_toolbar = false;
        state.linger_remaining_s = AUTO_HIDE_LINGER_S;
        ui.ctx().request_repaint();
    } else if interactive && handle_hovered && settled_for_hover {
        state.hover_open = true;
        state.linger_remaining_s = state.linger_remaining_s.max(AUTO_HIDE_LINGER_S);
        ui.ctx().request_repaint();
    }
}

fn sync_auto_hide_geometry_for_enabled(
    app: &mut PaperCraftApp,
    chrome_rect: egui::Rect,
    bar_rect: egui::Rect,
    avail: egui::Rect,
    pos: ToolbarPosition,
) {
    let state = &mut app.view.motion.toolbar_auto_hide;
    state.last_handle_rect = egui::Rect::NOTHING;
    state.last_edge_click_rects = [egui::Rect::NOTHING; 3];
    state.last_toolbar_rect = chrome_rect;
    state.last_secondary_toolbar_rect = egui::Rect::NOTHING;
    state.last_avail_rect = avail;
    state.last_position = Some(pos);
    state.initialized = true;
    if rect_is_valid(bar_rect) {
        state.last_full_size = Some(toolbar_extent(bar_rect, pos));
    }
}

fn reset_auto_hide_state_for_static(
    app: &mut PaperCraftApp,
    chrome_rect: egui::Rect,
    bar_rect: egui::Rect,
    avail: egui::Rect,
    pos: ToolbarPosition,
) {
    let state = &mut app.view.motion.toolbar_auto_hide;
    state.reveal = 1.0;
    state.hover_open = false;
    state.activated_by_stylus = false;
    state.pinned_by_click = false;
    state.was_hovered_in_toolbar = false;
    state.position_menu_open = false;
    state.tab_strip_hold = false;
    state.linger_remaining_s = 0.0;
    state.last_target_visible = true;
    state.last_step_time_s = None;
    state.resize_settle_s = 0.0;
    state.last_handle_rect = egui::Rect::NOTHING;
    state.last_edge_click_rects = [egui::Rect::NOTHING; 3];
    state.last_toolbar_rect = chrome_rect;
    state.last_secondary_toolbar_rect = egui::Rect::NOTHING;
    state.last_avail_rect = avail;
    state.last_position = Some(pos);
    state.prev_enabled = false;
    state.initialized = true;
    if rect_is_valid(bar_rect) {
        state.last_full_size = Some(toolbar_extent(bar_rect, pos));
    }
}

pub(crate) fn show_inner(app: &mut PaperCraftApp, ui: &mut egui::Ui) -> egui::Rect {
    let t = Tokens::for_prefs(&app.session.prefs);
    if chrome_auto_hide_active(app) {
        show_editor_chrome(app, ui, &t)
    } else {
        let avail = ui.available_rect_before_wrap();
        let pos = app.session.prefs.toolbar_position;
        let split_mobile = app.uses_mobile_split_horizontal_toolbar(ui.ctx());
        let rect = draw_static_toolbar_panel(app, ui, pos, &t, true);
        let dock_rect = if split_mobile {
            let dr = draw_static_mobile_tool_dock_panel(app, ui, pos, &t);
            paint_header_outer_edge(ui, dr, opposite_horizontal_pos(pos), &t);
            app.view.last_mobile_tool_dock_rect = rect_is_valid(dr).then_some(dr);
            dr
        } else {
            app.view.last_mobile_tool_dock_rect = None;
            egui::Rect::NOTHING
        };
        if chrome_auto_hide_active(app) {
            sync_auto_hide_geometry_for_enabled(app, rect, rect, avail, pos);
        } else {
            reset_auto_hide_state_for_static(app, rect, rect, avail, pos);
        }
        app.view
            .motion
            .toolbar_auto_hide
            .last_secondary_toolbar_rect = dock_rect;
        rect
    }
}

/// Renders the Editor's combined tab strip and toolbar chrome, sliding both together when
/// auto-hide is enabled.
pub(crate) fn show_editor_chrome(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    t: &Tokens,
) -> egui::Rect {
    let pos = app.session.prefs.toolbar_position;
    let avail = ui.available_rect_before_wrap();
    let split_mobile = app.uses_mobile_split_horizontal_toolbar(ui.ctx());
    if !chrome_auto_hide_active(app) {
        let tab_out = crate::tab_strip::show(app, ui);
        let bar_rect = draw_static_toolbar_panel(app, ui, pos, t, false);
        crate::tab_strip::paint_active_tab_bridge(ui, &tab_out, t);
        let dock_rect = if split_mobile {
            let dr = draw_static_mobile_tool_dock_panel(app, ui, pos, t);
            app.view.last_mobile_tool_dock_rect = rect_is_valid(dr).then_some(dr);
            dr
        } else {
            app.view.last_mobile_tool_dock_rect = None;
            egui::Rect::NOTHING
        };
        let combined_rect = union_valid_rects(tab_out.rect, bar_rect);
        if chrome_auto_hide_active(app) {
            sync_auto_hide_geometry_for_enabled(app, combined_rect, bar_rect, avail, pos);
        } else {
            reset_auto_hide_state_for_static(app, combined_rect, bar_rect, avail, pos);
        }
        app.view
            .motion
            .toolbar_auto_hide
            .last_secondary_toolbar_rect = dock_rect;
        return combined_rect;
    }

    let workspace_est = derive_editor_workspace_rect(app, avail);
    let geom = compute_auto_hide_geometry(app, avail, workspace_est);
    let target_visible = step_toolbar_auto_hide(app, ui.ctx(), &geom);
    let reveal_now = app.view.motion.toolbar_auto_hide.reveal;
    app.view.motion.toolbar_auto_hide.last_avail_rect = avail;

    let (rect, dock_rect, tab_strip_hold) = if reveal_now >= 0.999 && target_visible {
        let tab_out = crate::tab_strip::show(app, ui);
        let bar_rect = draw_static_toolbar_panel(app, ui, pos, t, false);
        crate::tab_strip::paint_active_tab_bridge(ui, &tab_out, t);
        let dr = if split_mobile {
            draw_static_mobile_tool_dock_panel(app, ui, pos, t)
        } else {
            egui::Rect::NOTHING
        };
        if rect_is_valid(bar_rect) {
            let full = toolbar_extent(bar_rect, pos);
            app.view.motion.toolbar_auto_hide.last_full_size = Some(full);
        }
        (
            union_valid_rects(tab_out.rect, bar_rect),
            dr,
            tab_out.interactive_hold,
        )
    } else if reveal_now > 0.001 {
        let (rect, measured_horiz, hold) = draw_sliding_editor_chrome(app, ui, &geom, t);
        let dr = if split_mobile {
            draw_sliding_mobile_tool_dock_panel(app, ui, pos, t)
        } else {
            egui::Rect::NOTHING
        };
        if let Some(full) = measured_horiz {
            app.view.motion.toolbar_auto_hide.last_full_size = Some(full);
        }
        (rect, dr, hold)
    } else {
        crate::tab_strip::sync_open_tabs(app);
        (egui::Rect::NOTHING, egui::Rect::NOTHING, false)
    };

    if reveal_now > 0.001 {
        app.view.motion.toolbar_auto_hide.last_toolbar_rect = rect;
        app.view
            .motion
            .toolbar_auto_hide
            .last_secondary_toolbar_rect = dock_rect;
        app.view.last_mobile_tool_dock_rect = rect_is_valid(dock_rect).then_some(dock_rect);
        app.view.motion.toolbar_auto_hide.tab_strip_hold = tab_strip_hold;
    } else {
        app.view.motion.toolbar_auto_hide.last_toolbar_rect = egui::Rect::NOTHING;
        app.view
            .motion
            .toolbar_auto_hide
            .last_secondary_toolbar_rect = egui::Rect::NOTHING;
        app.view.last_mobile_tool_dock_rect = None;
        app.view.motion.toolbar_auto_hide.position_menu_open = false;
        app.view.motion.toolbar_auto_hide.tab_strip_hold = false;
        if !ui.ctx().input(|i| i.pointer.primary_down()) {
            app.view.motion.fullscreen_hold.reset();
        }
    }
    rect
}

/// Renders the auto-hide reveal handle aligned to the live canvas/workspace bounds (after
/// sidebars are laid out), matching the horizontal centering of the floating context tray dock.
pub(crate) fn show_auto_hide_reveal_handle(
    app: &mut PaperCraftApp,
    ui: &egui::Ui,
    workspace_rect: egui::Rect,
    t: &Tokens,
) {
    if !chrome_auto_hide_active(app) {
        app.view.motion.toolbar_auto_hide.last_handle_rect = egui::Rect::NOTHING;
        return;
    }
    let avail = if rect_is_valid(app.view.motion.toolbar_auto_hide.last_avail_rect) {
        app.view.motion.toolbar_auto_hide.last_avail_rect
    } else {
        workspace_rect
    };
    let geom = compute_auto_hide_geometry(app, avail, workspace_rect);
    draw_auto_hide_reveal_handle(app, ui, &geom, t);
}

#[derive(Default)]
struct StickerPopoverActions {
    close: bool,
    place_id: Option<String>,
    delete_id: Option<String>,
    move_request: Option<(String, Option<String>)>,
    start_sticker_rename: Option<(String, String)>,
    commit_sticker_rename: Option<(String, String)>,
    cancel_sticker_rename: bool,
    start_folder_rename: Option<String>,
    commit_folder_rename: Option<(String, String)>,
    cancel_folder_rename: bool,
    delete_folder_path: Option<String>,
    toggle_show_names: Option<bool>,
    import_pack: bool,
    export_pack: bool,
}

fn sticker_matches_query(el: &SavedElement, query_lower: &str) -> bool {
    if query_lower.is_empty() {
        return true;
    }
    if el.name.to_lowercase().contains(query_lower) {
        return true;
    }
    if el
        .folder_path
        .as_deref()
        .is_some_and(|folder| folder.to_lowercase().contains(query_lower))
    {
        return true;
    }
    el.texts
        .iter()
        .any(|txt| txt.text.to_lowercase().contains(query_lower))
}

fn draw_sticker_search_input(
    ui: &mut egui::Ui,
    query: &mut String,
    width: f32,
    t: &Tokens,
) -> egui::Response {
    let height = 28.0_f32;
    let (box_rect, box_resp) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    let edit_id = egui::Id::unique("papercraft_sticker_search_input");
    let has_focus = ui.ctx().memory(|m| m.has_focus(edit_id));
    let focus_t = crate::motion::hover_factor(ui.ctx(), edit_id.with("focus"), has_focus);
    let hover_t = crate::motion::hover_factor(
        ui.ctx(),
        edit_id.with("hov"),
        box_resp.hovered() && !has_focus,
    );
    let fill = crate::motion::lerp_color(t.panel_bg, t.field_bg, 0.35);
    let rest_stroke =
        crate::motion::lerp_color(t.border, t.text_muted.gamma_multiply(0.6), hover_t);
    let stroke = Stroke::new(
        crate::motion::lerp_f32(1.0, 1.4, focus_t),
        crate::motion::lerp_color(rest_stroke, t.accent, focus_t),
    );
    if ui.is_rect_visible(box_rect) {
        let p = ui.painter();
        crate::squircle::paint_squircle(p, box_rect, 12.0, fill, stroke);
    }
    let inner_rect = box_rect.shrink2(Vec2::new(10.0, 2.0));
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(inner_rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    child.spacing_mut().item_spacing.x = 6.0;
    let icon_dim = 14.0_f32;
    let (icon_rect, _) = child.allocate_exact_size(Vec2::splat(icon_dim), Sense::hover());
    paint_icon(child.painter(), icon_rect, Icon::Search, t.icon_fg_muted);

    let clear_reserve = if query.is_empty() { 0.0 } else { 18.0 };
    let text_w = (inner_rect.width() - icon_dim - clear_reserve - 8.0).max(36.0);
    let edit_resp = child.add(
        egui::TextEdit::singleline(query)
            .id(edit_id)
            .desired_width(text_w)
            .frame(egui::Frame::NONE)
            .margin(egui::Margin::ZERO)
            .align(egui::Align2::LEFT_CENTER)
            .hint_text("Search..."),
    );
    crate::record_text_edit_snapshot(child.ctx(), &edit_resp, query, false, false);
    if !query.is_empty() {
        let (clear_rect, clear_resp) = child.allocate_exact_size(Vec2::splat(16.0), Sense::click());
        let clear_hov = crate::motion::hover_factor(
            child.ctx(),
            clear_resp.id.with("hov"),
            clear_resp.hovered(),
        );
        paint_icon(
            child.painter(),
            clear_rect,
            Icon::Close,
            crate::motion::lerp_color(t.icon_fg_muted, t.icon_fg, clear_hov),
        );
        if clear_resp
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text("Clear search")
            .clicked()
        {
            query.clear();
            crate::mark_text_edit_programmatically_mutated(child.ctx());
        }
    }
    edit_resp
}

fn draw_sticker_folder_pill_dropdown(
    ui: &mut egui::Ui,
    filter: &mut crate::StickerFolderFilter,
    user_saved: &[SavedElement],
    sticker_folders: &[String],
    max_width: f32,
    t: &Tokens,
) {
    let scope_count = user_saved.iter().filter(|el| filter.matches(el)).count();
    let label_text = format!("{} ({scope_count})", filter.compact_label());
    let unfiled_count = user_saved
        .iter()
        .filter(|el| el.folder_path.is_none())
        .count();

    let font = FontId::proportional(11.8);
    let icon_dim = 14.0_f32;
    let chevron_dim = 12.0_f32;
    let pad_l = 9.0_f32;
    let pad_r = 8.0_f32;
    let gap = 5.0_f32;
    let chrome_w = pad_l + icon_dim + gap + gap + chevron_dim + pad_r;
    let safe_max = if max_width.is_finite() {
        max_width.max(1.0)
    } else {
        160.0
    };
    let max_text_w = (safe_max - chrome_w).max(24.0);
    let mut job = egui::text::LayoutJob::single_section(
        label_text.clone(),
        egui::TextFormat {
            font_id: font,
            color: t.text,
            ..Default::default()
        },
    );
    job.wrap.max_width = max_text_w;
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    job.wrap.overflow_character = Some('…');
    let galley = ui.painter().layout_job(job);
    let pill_w = (chrome_w + galley.size().x).clamp(78.0_f32.min(safe_max), safe_max);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(pill_w, 28.0), Sense::click());
    let resp = resp
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("Filter stickers by collection");
    let hov = crate::motion::hover_factor(ui.ctx(), resp.id.with("hov"), resp.hovered());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let fill = crate::motion::lerp_color(t.panel_bg, t.border.gamma_multiply(0.45), hov);
        let stroke_c = crate::motion::lerp_color(t.border, t.text_muted.gamma_multiply(0.55), hov);
        crate::squircle::paint_squircle(p, rect, 12.0, fill, Stroke::new(1.0, stroke_c));
        let folder_rect = egui::Rect::from_center_size(
            egui::pos2(rect.left() + pad_l + icon_dim * 0.5, rect.center().y),
            Vec2::splat(icon_dim),
        );
        paint_icon(p, folder_rect, Icon::Folder, t.icon_fg_muted);
        let chev_rect = egui::Rect::from_center_size(
            egui::pos2(rect.right() - pad_r - chevron_dim * 0.5, rect.center().y),
            Vec2::splat(chevron_dim),
        );
        paint_icon(p, chev_rect, Icon::ChevronDown, t.icon_fg_muted);
        let text_pos = egui::pos2(
            folder_rect.right() + gap,
            rect.center().y - galley.size().y * 0.5,
        );
        p.galley_with_override_text_color(text_pos, galley, t.text);
    }

    egui::Popup::menu(&resp).width(204.0).show(|ui| {
        if ui
            .selectable_label(
                *filter == crate::StickerFolderFilter::All,
                format!("All stickers ({})", user_saved.len()),
            )
            .clicked()
        {
            *filter = crate::StickerFolderFilter::All;
            ui.close();
        }
        if ui
            .selectable_label(
                *filter == crate::StickerFolderFilter::Unfiled,
                format!("Unfiled ({unfiled_count})"),
            )
            .clicked()
        {
            *filter = crate::StickerFolderFilter::Unfiled;
            ui.close();
        }
        for folder in sticker_folders {
            let count = user_saved
                .iter()
                .filter(|el| {
                    el.folder_path
                        .as_deref()
                        .is_some_and(|p| p.eq_ignore_ascii_case(folder))
                })
                .count();
            let selected = *filter == crate::StickerFolderFilter::Folder(folder.clone());
            if ui
                .selectable_label(selected, format!("{folder} ({count})"))
                .clicked()
            {
                *filter = crate::StickerFolderFilter::Folder(folder.clone());
                ui.close();
            }
        }
    });
}

fn draw_stickers_control_bar(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    inner_w: f32,
    user_saved: &[SavedElement],
    sticker_folders: &[String],
    t: &Tokens,
    actions: &mut StickerPopoverActions,
) {
    let show_names = app.session.prefs.show_sticker_names;
    let is_saved_tab = app.view.stickers_tab == crate::StickersTab::Saved;
    let folder_selected_path = match &app.view.sticker_folder_filter {
        crate::StickerFolderFilter::Folder(path) => Some(path.clone()),
        _ => None,
    };
    let folder_selected = folder_selected_path.is_some();
    let can_import = user_saved.len() < MAX_SAVED_ELEMENTS;
    let export_count = user_saved
        .iter()
        .filter(|el| app.view.sticker_folder_filter.matches(el))
        .count();
    let can_export = export_count > 0;
    let export_tip = match &app.view.sticker_folder_filter {
        crate::StickerFolderFilter::All => {
            if can_export {
                "Export all custom stickers and collections as a .pcraftstickers pack".to_string()
            } else {
                "Save at least one custom sticker before exporting".to_string()
            }
        }
        crate::StickerFolderFilter::Unfiled => {
            if can_export {
                "Export unfiled stickers as a .pcraftstickers pack".to_string()
            } else {
                "No unfiled stickers to export".to_string()
            }
        }
        crate::StickerFolderFilter::Folder(name) => {
            if can_export {
                format!("Export the \"{name}\" collection as a .pcraftstickers pack")
            } else {
                format!("Add at least one sticker to \"{name}\" before exporting")
            }
        }
    };
    let names_tip = if show_names {
        "Sticker names are shown — click to hide names"
    } else {
        "Sticker names are hidden — click to show names"
    };

    let bar_inner_w = (inner_w - 22.0).max(180.0);
    SquircleFrame::new()
        .fill(t.field_bg)
        .stroke(Stroke::new(1.0, t.border))
        .corner_radius(12)
        .inner_margin(egui::Margin::symmetric(10, 7))
        .show(ui, |ui| {
            ui.set_width(bar_inner_w);
            let single_row = !is_saved_tab || bar_inner_w >= 510.0;
            let draw_right_actions_rtl =
                |ui: &mut egui::Ui, actions: &mut StickerPopoverActions| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if is_saved_tab {
                        if compact_pill_icon_button(
                            ui,
                            Icon::Export,
                            Some("Export"),
                            false,
                            can_export,
                            t,
                        )
                        .on_hover_text(&export_tip)
                        .clicked()
                        {
                            actions.export_pack = true;
                        }
                        if compact_pill_icon_button(
                            ui,
                            Icon::Package,
                            Some("Pack"),
                            false,
                            can_import,
                            t,
                        )
                        .on_hover_text(if can_import {
                            "Import a .pcraftstickers pack and merge it into My Stickers"
                        } else {
                            "My Stickers library is full"
                        })
                        .clicked()
                        {
                            actions.import_pack = true;
                        }
                    }
                    if compact_pill_icon_button(ui, Icon::Tag, Some("Names"), show_names, true, t)
                        .on_hover_text(names_tip)
                        .clicked()
                    {
                        actions.toggle_show_names = Some(!show_names);
                    }
                };

            let draw_left_controls =
                |app: &mut PaperCraftApp,
                 ui: &mut egui::Ui,
                 actions: &mut StickerPopoverActions| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let search_w = if !is_saved_tab {
                        (bar_inner_w - 110.0).clamp(110.0, 260.0)
                    } else if single_row {
                        if folder_selected { 122.0 } else { 134.0 }
                    } else {
                        (bar_inner_w * 0.42).clamp(96.0, 180.0)
                    };
                    draw_sticker_search_input(ui, &mut app.view.sticker_search, search_w, t);
                    if is_saved_tab {
                        let max_combo_w = if single_row { 112.0 } else { 136.0 };
                        draw_sticker_folder_pill_dropdown(
                            ui,
                            &mut app.view.sticker_folder_filter,
                            user_saved,
                            sticker_folders,
                            max_combo_w,
                            t,
                        );
                        if let Some(ref path) = folder_selected_path
                            && compact_pill_icon_button(ui, Icon::Edit, None, false, true, t)
                                .on_hover_text("Rename the selected collection")
                                .clicked()
                        {
                            actions.start_folder_rename = Some(path.clone());
                        }
                        if compact_pill_icon_button(
                            ui,
                            Icon::Trash,
                            None,
                            false,
                            folder_selected,
                            t,
                        )
                        .on_hover_text(if folder_selected {
                            "Delete the selected collection and move its stickers to Unfiled"
                        } else {
                            "Select a collection to delete"
                        })
                        .clicked()
                            && let Some(ref path) = folder_selected_path
                        {
                            actions.delete_folder_path = Some(path.clone());
                        }
                    }
                };

            if single_row {
                ui.horizontal(|ui| {
                    draw_left_controls(app, ui, actions);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        draw_right_actions_rtl(ui, actions);
                    });
                });
            } else {
                ui.horizontal_wrapped(|ui| {
                    draw_left_controls(app, ui, actions);
                });
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if compact_pill_icon_button(ui, Icon::Tag, Some("Names"), show_names, true, t)
                        .on_hover_text(names_tip)
                        .clicked()
                    {
                        actions.toggle_show_names = Some(!show_names);
                    }
                    if compact_pill_icon_button(
                        ui,
                        Icon::Package,
                        Some("Pack"),
                        false,
                        can_import,
                        t,
                    )
                    .on_hover_text(if can_import {
                        "Import a .pcraftstickers pack and merge it into My Stickers"
                    } else {
                        "My Stickers library is full"
                    })
                    .clicked()
                    {
                        actions.import_pack = true;
                    }
                    if compact_pill_icon_button(
                        ui,
                        Icon::Export,
                        Some("Export"),
                        false,
                        can_export,
                        t,
                    )
                    .on_hover_text(&export_tip)
                    .clicked()
                    {
                        actions.export_pack = true;
                    }
                });
            }
        });
}

fn draw_inline_folder_rename_row(
    ui: &mut egui::Ui,
    old_path: &str,
    draft: &mut String,
    focus_pending: &mut bool,
    id_salt: &str,
    t: &Tokens,
    actions: &mut StickerPopoverActions,
) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 5.0;
        let edit_w = (ui.available_width() - 56.0).clamp(96.0, 260.0);
        let edit_id = ui.make_persistent_id((id_salt, old_path));
        let edit_resp = ui.add_sized(
            [edit_w, 24.0],
            egui::TextEdit::singleline(draft)
                .id(edit_id)
                .hint_text("Collection name")
                .char_limit(48)
                .margin(egui::Margin::symmetric(8, 1))
                .align(egui::Align2::LEFT_CENTER),
        );
        if *focus_pending {
            edit_resp.request_focus();
            *focus_pending = false;
        }
        crate::record_text_edit_snapshot(ui.ctx(), &edit_resp, draft, false, false);
        let pressed_enter = edit_resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let pressed_escape = ui.input(|i| i.key_pressed(egui::Key::Escape));
        let clean = sanitize_folder_path(draft);
        let can_save = !clean.is_empty();
        if compact_icon_button(ui, Icon::Check, None, true, can_save, t)
            .on_hover_text("Save collection name (Enter)")
            .clicked()
            || (pressed_enter && can_save)
        {
            actions.commit_folder_rename = Some((old_path.to_string(), draft.clone()));
        }
        if compact_icon_button(ui, Icon::Close, None, false, true, t)
            .on_hover_text("Cancel renaming (Esc)")
            .clicked()
            || pressed_escape
        {
            actions.cancel_folder_rename = true;
        }
    });
}

pub(crate) fn show_elements_popover(app: &mut PaperCraftApp, ui: &mut egui::Ui) {
    let ctx = ui.ctx().clone();
    let area_id = ui.make_persistent_id("papercraft_elements_popover");
    let mut open = app.view.elements_popover_open;
    if app.session.is_read_only() {
        app.view.elements_popover_open = false;
        app.view.clear_sticker_renames();
        open = false;
    }
    let popup_open_before = open && egui::Popup::is_any_open(&ctx);
    if open && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        if app.view.sticker_rename_id.is_some() || app.view.sticker_folder_rename_target.is_some() {
            app.view.clear_sticker_renames();
            app.view.sticker_import_error = None;
        } else if !app.view.sticker_search.is_empty()
            && ctx.memory(|m| m.has_focus(egui::Id::unique("papercraft_sticker_search_input")))
        {
            app.view.sticker_search.clear();
            crate::mark_text_edit_programmatically_mutated(&ctx);
        } else if !popup_open_before {
            app.view.elements_popover_open = false;
            app.view.clear_sticker_renames();
            open = false;
        }
    }

    let pop_frame = crate::motion::step_popover_transition(&ctx, area_id, open);
    if !pop_frame.visible {
        return;
    }

    let t = Tokens::for_prefs(&app.session.prefs);
    let theme = app.session.prefs.theme;
    let show_names = app.session.prefs.show_sticker_names;
    let touch_mode = app.view.touch_ergonomics_active;
    let (auto_contrast, paper_color) = crate::effective_doc_ink_context(app);
    let built_ins = SavedElement::built_ins();
    if let crate::StickerFolderFilter::Folder(path) = &app.view.sticker_folder_filter
        && !app
            .session
            .prefs
            .sticker_folders
            .iter()
            .any(|folder| folder.eq_ignore_ascii_case(path))
    {
        app.view.sticker_folder_filter = crate::StickerFolderFilter::All;
    }
    let query_trimmed = app.view.sticker_search.trim().to_string();
    let query_lower = query_trimmed.to_lowercase();
    let searching = !query_lower.is_empty();

    let filtered_built_ins: Vec<SavedElement> = built_ins
        .iter()
        .filter(|el| sticker_matches_query(el, &query_lower))
        .cloned()
        .collect();
    let user_saved = app.session.prefs.saved_elements.clone();
    let filtered_saved: Vec<SavedElement> = user_saved
        .iter()
        .filter(|element| {
            app.view.sticker_folder_filter.matches(element)
                && sticker_matches_query(element, &query_lower)
        })
        .cloned()
        .collect();
    let sticker_folders = app.session.prefs.sticker_folders.clone();
    let visible_count = match app.view.stickers_tab {
        crate::StickersTab::Starter => filtered_built_ins.len(),
        crate::StickersTab::Saved => filtered_saved.len(),
    };
    let page_num = app.session.doc.active_page_index() + 1;

    let mut actions = StickerPopoverActions::default();

    let viewport = crate::safe_viewport_rect(app, &ctx);
    let pop_w = 600.0_f32.min((viewport.width() - 16.0).max(240.0));
    let inner_w = (pop_w - 32.0).max(212.0);
    let scroll_h = (viewport.height() - 210.0).clamp(64.0, 324.0);
    let outer_scroll = viewport.height() < 300.0;
    let outer_max_h = (viewport.height() - 40.0).max(72.0);
    let h_id = ui.make_persistent_id("papercraft_elements_popover_h");
    let pop_h = ctx
        .data(|d| d.get_temp::<f32>(h_id))
        .filter(|h| h.is_finite() && *h > 100.0)
        .unwrap_or(460.0)
        .min((viewport.height() - 16.0).max(96.0));
    let anchor = app.view.elements_popover_anchor;
    let toolbar_pos = app.session.prefs.toolbar_position;
    let (raw_x, raw_y) = match anchor {
        Some(r) if r.is_positive() => match toolbar_pos {
            ToolbarPosition::Top | ToolbarPosition::Bottom => {
                let y = if r.center().y > viewport.center().y {
                    r.top() - pop_h - 8.0
                } else {
                    r.bottom() + 8.0
                };
                (r.center().x - pop_w * 0.5, y)
            }
            ToolbarPosition::Left => (r.right() + 8.0, r.center().y - pop_h * 0.5),
            ToolbarPosition::Right => (r.left() - pop_w - 8.0, r.center().y - pop_h * 0.5),
        },
        _ => (viewport.center().x - pop_w * 0.5, viewport.top() + 56.0),
    };
    let min_x = viewport.left() + 8.0;
    let min_y = viewport.top() + 8.0;
    let pop_x = raw_x.clamp(min_x, (viewport.right() - pop_w - 8.0).max(min_x));
    let pop_y = raw_y.clamp(min_y, (viewport.bottom() - pop_h - 8.0).max(min_y));
    let settle_dir = match toolbar_pos {
        ToolbarPosition::Bottom => -1.0,
        _ => 1.0,
    };
    let render_y = pop_y + pop_frame.settle_offset_y(settle_dir);
    let tab_opacity = crate::motion::step_reveal_key(
        &ctx,
        area_id.with("tab_fade"),
        app.view.stickers_tab,
        crate::motion::MICRO_DURATION_S,
    );
    let area_resp = egui::Area::new(area_id)
        .order(egui::Order::Foreground)
        .fixed_pos(egui::pos2(pop_x, render_y))
        .default_size(Vec2::new(
            pop_w,
            460.0_f32.min((viewport.height() - 24.0).max(96.0)),
        ))
        .constrain_to(viewport.shrink(6.0))
        .interactable(pop_frame.interactive)
        .fade_in(false)
        .show(&ctx, |ui| {
            ui.multiply_opacity(pop_frame.opacity);
            if !pop_frame.interactive {
                ui.disable();
            }
            SquircleFrame::new()
                .fill(t.panel_bg)
                .stroke(Stroke::new(1.0, t.border))
                .corner_radius(16)
                .shadow(egui::Shadow {
                    offset: [0, 8],
                    blur: 22,
                    spread: 0,
                    color: Color32::from_black_alpha(if t.is_dark { 128 } else { 36 }),
                })
                .inner_margin(egui::Margin::same(16))
                .show(ui, |ui| {
                    ui.multiply_opacity(tab_opacity);
                    ui.set_width(inner_w);
                    show_popover_body(
                        ui,
                        "papercraft_elements_popover_outer_scroll",
                        outer_max_h,
                        outer_scroll,
                        |ui| {
                            // Header with icon badge, title/subtitle, and close button.
                            ui.horizontal(|ui| {
                                let (badge_rect, _) =
                                    ui.allocate_exact_size(Vec2::splat(34.0), Sense::hover());
                                ui.painter().rect(
                                    badge_rect,
                                    CornerRadius::same(8),
                                    t.accent_soft,
                                    Stroke::new(
                                        1.0,
                                        crate::motion::lerp_color(t.accent, t.border, 0.6),
                                    ),
                                    StrokeKind::Inside,
                                );
                                paint_icon(
                                    ui.painter(),
                                    egui::Rect::from_center_size(
                                        badge_rect.center(),
                                        Vec2::splat(18.0),
                                    ),
                                    Icon::Preset,
                                    t.accent_icon_fg(),
                                );
                                ui.add_space(4.0);
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 1.0;
                                    ui.label(
                                        egui::RichText::new("Stickers & Elements")
                                            .size(15.0)
                                            .strong()
                                            .color(t.text),
                                    );
                                    ui.label(
                                        egui::RichText::new(
                                            "Click any sticker to place it on the current page.",
                                        )
                                        .size(11.5)
                                        .color(t.text_muted),
                                    );
                                });
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if compact_icon_button(ui, Icon::Close, None, false, true, &t)
                                            .on_hover_text("Close Stickers & Elements library (Esc)")
                                            .clicked()
                                        {
                                            actions.close = true;
                                        }
                                    },
                                );
                            });
                            ui.add_space(8.0);
                            ui.separator();
                            ui.add_space(8.0);

                            // Segmented tabs row + right-aligned item count & page indicator.
                            let starter_label = format!("App Presets ({})", built_ins.len());
                            let saved_label = format!("My Stickers ({})", user_saved.len());
                            let switch_options = [
                                SwitchOption::new(
                                    Some(Icon::Preset),
                                    Some(starter_label.as_str()),
                                    "Built-in sticker presets included with the app",
                                    true,
                                ),
                                SwitchOption::new(
                                    Some(Icon::Sticker),
                                    Some(saved_label.as_str()),
                                    "Custom stickers and collections you saved from your pages",
                                    true,
                                ),
                            ];
                            let active_tab_idx = match app.view.stickers_tab {
                                crate::StickersTab::Starter => 0,
                                crate::StickersTab::Saved => 1,
                            };
                            let status_text = if visible_count == 1 {
                                format!("1 item · Page {page_num}")
                            } else {
                                format!("{visible_count} items · Page {page_num}")
                            };
                            if inner_w >= 400.0 {
                                ui.horizontal(|ui| {
                                    let (clicked_tab, _) = segmented_switch(
                                        ui,
                                        "papercraft_stickers_tab_switch",
                                        &switch_options,
                                        Some(active_tab_idx),
                                        SwitchLayout::Compact,
                                        &t,
                                    );
                                    if let Some(idx) = clicked_tab {
                                        app.view.stickers_tab = match idx {
                                            0 => crate::StickersTab::Starter,
                                            _ => crate::StickersTab::Saved,
                                        };
                                    }
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            ui.label(
                                                egui::RichText::new(&status_text)
                                                    .size(11.0)
                                                    .color(t.text_muted),
                                            );
                                        },
                                    );
                                });
                            } else {
                                let (clicked_tab, _) = segmented_switch(
                                    ui,
                                    "papercraft_stickers_tab_switch",
                                    &switch_options,
                                    Some(active_tab_idx),
                                    SwitchLayout::EqualWidth,
                                    &t,
                                );
                                if let Some(idx) = clicked_tab {
                                    app.view.stickers_tab = match idx {
                                        0 => crate::StickersTab::Starter,
                                        _ => crate::StickersTab::Saved,
                                    };
                                }
                                ui.add_space(4.0);
                                ui.label(
                                    egui::RichText::new(&status_text)
                                        .size(11.0)
                                        .color(t.text_muted),
                                );
                            }
                            ui.add_space(10.0);

                            draw_stickers_control_bar(
                                app,
                                ui,
                                inner_w,
                                &user_saved,
                                &sticker_folders,
                                &t,
                                &mut actions,
                            );

                            if app.view.stickers_tab == crate::StickersTab::Saved
                                && let crate::StickerFolderFilter::Folder(active_folder) =
                                    &app.view.sticker_folder_filter
                                && app
                                    .view
                                    .sticker_folder_rename_target
                                    .as_deref()
                                    .is_some_and(|target| target.eq_ignore_ascii_case(active_folder))
                            {
                                ui.add_space(6.0);
                                SquircleFrame::new()
                                    .fill(t.field_bg)
                                    .stroke(Stroke::new(1.0, t.accent.gamma_multiply(0.75)))
                                    .corner_radius(10)
                                    .inner_margin(egui::Margin::symmetric(10, 6))
                                    .show(ui, |ui| {
                                        ui.set_width((inner_w - 22.0).max(180.0));
                                        draw_inline_folder_rename_row(
                                            ui,
                                            active_folder,
                                            &mut app.view.sticker_folder_rename_draft,
                                            &mut app.view.sticker_folder_rename_focus_pending,
                                            "papercraft_sticker_folder_filter_rename",
                                            &t,
                                            &mut actions,
                                        );
                                    });
                            }

                            if let Some(error) = &app.view.sticker_import_error {
                                ui.add_space(6.0);
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(error)
                                            .size(11.0)
                                            .color(t.danger_fg),
                                    )
                                    .wrap(),
                                );
                            }
                            ui.add_space(10.0);

                            let rename_sticker_id = app.view.sticker_rename_id.clone();
                            let rename_folder_target =
                                app.view.sticker_folder_rename_target.clone();
                            let inner_scroll = egui::ScrollArea::vertical().max_height(scroll_h);
                            let inner_scroll = if outer_scroll {
                                inner_scroll.auto_shrink([false, true])
                            } else {
                                inner_scroll
                                    .min_scrolled_height(scroll_h)
                                    .auto_shrink([false, false])
                            };
                            inner_scroll.show(ui, |ui| match app.view.stickers_tab {
                                crate::StickersTab::Starter => {
                                    if filtered_built_ins.is_empty() {
                                        draw_sticker_empty_search_card(
                                            ui,
                                            &query_trimmed,
                                            &mut app.view.sticker_search,
                                            &t,
                                        );
                                    } else {
                                        let card_ctx = ElementSectionCtx {
                                            t: &t,
                                            theme,
                                            auto_contrast,
                                            paper_color,
                                            allow_delete: false,
                                            show_names,
                                            touch_mode,
                                            folders: &[],
                                            rename_id: None,
                                        };
                                        draw_element_section(
                                            ui,
                                            &card_ctx,
                                            &filtered_built_ins,
                                            &mut app.view.sticker_rename_draft,
                                            &mut app.view.sticker_rename_focus_pending,
                                            &mut actions,
                                        );
                                    }
                                }
                                crate::StickersTab::Saved => {
                                    if user_saved.is_empty() {
                                        SquircleFrame::new()
                                            .fill(t.field_bg)
                                            .stroke(Stroke::new(1.0, t.border))
                                            .corner_radius(12)
                                            .inner_margin(egui::Margin::same(14))
                                            .show(ui, |ui| {
                                                ui.set_width((ui.available_width() - 2.0).max(160.0));
                                                ui.label(
                                                    egui::RichText::new("No custom stickers yet.")
                                                        .size(12.5)
                                                        .strong()
                                                        .color(t.text),
                                                );
                                                ui.add_space(4.0);
                                                ui.add(
                                                    egui::Label::new(
                                                        egui::RichText::new(
                                                            "Select strokes, shapes, text, or images on your page and choose Save as Sticker in the selection popup to create a collection.",
                                                        )
                                                        .size(11.5)
                                                        .color(t.text_muted),
                                                    )
                                                    .wrap(),
                                                );
                                            });
                                    } else if filtered_saved.is_empty() && searching {
                                        draw_sticker_empty_search_card(
                                            ui,
                                            &query_trimmed,
                                            &mut app.view.sticker_search,
                                            &t,
                                        );
                                    } else if filtered_saved.is_empty() {
                                        SquircleFrame::new()
                                            .fill(t.field_bg)
                                            .stroke(Stroke::new(1.0, t.border))
                                            .corner_radius(12)
                                            .inner_margin(egui::Margin::same(14))
                                            .show(ui, |ui| {
                                                ui.set_width((ui.available_width() - 2.0).max(160.0));
                                                ui.label(
                                                    egui::RichText::new("No stickers in this collection yet.")
                                                        .size(12.0)
                                                        .strong()
                                                        .color(t.text),
                                                );
                                                ui.add_space(4.0);
                                                ui.add(
                                                    egui::Label::new(
                                                        egui::RichText::new(
                                                            "Select objects on your page and choose Save as Sticker to add a sticker to this collection.",
                                                        )
                                                        .size(11.5)
                                                        .color(t.text_muted),
                                                    )
                                                    .wrap(),
                                                );
                                            });
                                    } else if app.view.sticker_folder_filter
                                        == crate::StickerFolderFilter::All
                                    {
                                        let mut groups: Vec<(String, bool, Vec<SavedElement>)> =
                                            Vec::new();
                                        for folder in &sticker_folders {
                                            let items: Vec<SavedElement> = filtered_saved
                                                .iter()
                                                .filter(|el| {
                                                    el.folder_path.as_deref().is_some_and(|p| {
                                                        p.eq_ignore_ascii_case(folder)
                                                    })
                                                })
                                                .cloned()
                                                .collect();
                                            if !items.is_empty() {
                                                groups.push((folder.clone(), true, items));
                                            }
                                        }
                                        // Include any folder_path not listed in sticker_folders.
                                        for el in &filtered_saved {
                                            let Some(folder) = el.folder_path.as_deref() else {
                                                continue;
                                            };
                                            if groups
                                                .iter()
                                                .any(|(name, _, _)| name.eq_ignore_ascii_case(folder))
                                            {
                                                continue;
                                            }
                                            let items: Vec<SavedElement> = filtered_saved
                                                .iter()
                                                .filter(|candidate| {
                                                    candidate.folder_path.as_deref().is_some_and(
                                                        |p| p.eq_ignore_ascii_case(folder),
                                                    )
                                                })
                                                .cloned()
                                                .collect();
                                            if !items.is_empty() {
                                                groups.push((folder.to_string(), true, items));
                                            }
                                        }
                                        let unfiled_items: Vec<SavedElement> = filtered_saved
                                            .iter()
                                            .filter(|el| el.folder_path.is_none())
                                            .cloned()
                                            .collect();
                                        if !unfiled_items.is_empty() {
                                            groups.push(("Unfiled".to_string(), false, unfiled_items));
                                        }

                                        let card_ctx = ElementSectionCtx {
                                            t: &t,
                                            theme,
                                            auto_contrast,
                                            paper_color,
                                            allow_delete: true,
                                            show_names,
                                            touch_mode,
                                            folders: &sticker_folders,
                                            rename_id: rename_sticker_id.as_deref(),
                                        };
                                        for (section_idx, (group_name, can_rename_group, group_elements)) in
                                            groups.iter().enumerate()
                                        {
                                            if section_idx > 0 {
                                                ui.add_space(6.0);
                                            }
                                            ui.push_id(("sticker_group", *can_rename_group, group_name), |ui| {
                                                let renaming_this_folder = *can_rename_group
                                                    && rename_folder_target.as_deref().is_some_and(
                                                        |target| {
                                                            target.eq_ignore_ascii_case(group_name)
                                                        },
                                                    );
                                                if renaming_this_folder {
                                                    draw_inline_folder_rename_row(
                                                        ui,
                                                        group_name,
                                                        &mut app.view.sticker_folder_rename_draft,
                                                        &mut app
                                                            .view
                                                            .sticker_folder_rename_focus_pending,
                                                        "papercraft_sticker_group_rename",
                                                        &t,
                                                        &mut actions,
                                                    );
                                                } else {
                                                    draw_sticker_group_divider(
                                                        ui,
                                                        group_name,
                                                        group_elements.len(),
                                                        *can_rename_group,
                                                        &t,
                                                        &mut actions,
                                                    );
                                                }
                                                ui.add_space(5.0);
                                                draw_element_section(
                                                    ui,
                                                    &card_ctx,
                                                    group_elements,
                                                    &mut app.view.sticker_rename_draft,
                                                    &mut app.view.sticker_rename_focus_pending,
                                                    &mut actions,
                                                );
                                            });
                                        }
                                    } else {
                                        let card_ctx = ElementSectionCtx {
                                            t: &t,
                                            theme,
                                            auto_contrast,
                                            paper_color,
                                            allow_delete: true,
                                            show_names,
                                            touch_mode,
                                            folders: &sticker_folders,
                                            rename_id: rename_sticker_id.as_deref(),
                                        };
                                        draw_element_section(
                                            ui,
                                            &card_ctx,
                                            &filtered_saved,
                                            &mut app.view.sticker_rename_draft,
                                            &mut app.view.sticker_rename_focus_pending,
                                            &mut actions,
                                        );
                                    }
                                }
                            });
                        },
                    );
                });
        });

    let measured_h = area_resp.response.rect.height();
    if measured_h.is_finite() && measured_h > 100.0 && (measured_h - pop_h).abs() > 1.0 {
        ctx.data_mut(|d| d.insert_temp(h_id, measured_h));
        ctx.request_repaint();
    }

    if pop_frame.interactive {
        apply_sticker_popover_actions(
            app,
            actions,
            &ctx,
            area_resp.response.rect,
            anchor,
            popup_open_before,
        );
    }
}

fn draw_sticker_empty_search_card(
    ui: &mut egui::Ui,
    query: &str,
    search_buf: &mut String,
    t: &Tokens,
) {
    SquircleFrame::new()
        .fill(t.field_bg)
        .stroke(Stroke::new(1.0, t.border))
        .corner_radius(12)
        .inner_margin(egui::Margin::same(14))
        .show(ui, |ui| {
            ui.set_width((ui.available_width() - 2.0).max(160.0));
            ui.label(
                egui::RichText::new(format!("No stickers match \"{query}\"."))
                    .size(12.5)
                    .strong()
                    .color(t.text),
            );
            ui.add_space(6.0);
            if compact_pill_icon_button(ui, Icon::Close, Some("Clear search"), false, true, t)
                .clicked()
            {
                search_buf.clear();
            }
        });
}

fn apply_sticker_popover_actions(
    app: &mut PaperCraftApp,
    actions: StickerPopoverActions,
    ctx: &egui::Context,
    popover_rect: egui::Rect,
    anchor: Option<egui::Rect>,
    popup_open_before: bool,
) {
    if let Some(show_names) = actions.toggle_show_names {
        let _ = app
            .session
            .execute("element.setViewPrefs", &json!({ "show_names": show_names }));
        ctx.request_repaint();
    }
    if let Some(path) = actions.delete_folder_path {
        match app
            .session
            .execute("element.folderDelete", &json!({ "path": path }))
        {
            Ok(_) => {
                app.view.sticker_folder_filter = crate::StickerFolderFilter::All;
                app.view.clear_sticker_renames();
                app.view.sticker_import_error = None;
            }
            Err(err) => {
                app.view.sticker_import_error = Some(err.to_string());
            }
        }
    }
    if let Some((id, current_name)) = actions.start_sticker_rename {
        app.view.clear_sticker_renames();
        app.view.sticker_rename_id = Some(id);
        app.view.sticker_rename_draft = current_name;
        app.view.sticker_rename_focus_pending = true;
        app.view.sticker_import_error = None;
    }
    if actions.cancel_sticker_rename {
        app.view.sticker_rename_id = None;
        app.view.sticker_rename_draft.clear();
        app.view.sticker_rename_focus_pending = false;
    }
    if let Some((id, new_name)) = actions.commit_sticker_rename {
        match app
            .session
            .execute("element.rename", &json!({ "id": id, "name": new_name }))
        {
            Ok(_) => {
                app.view.sticker_rename_id = None;
                app.view.sticker_rename_draft.clear();
                app.view.sticker_rename_focus_pending = false;
                app.view.sticker_import_error = None;
            }
            Err(err) => {
                app.view.sticker_import_error = Some(err.to_string());
            }
        }
    }
    if let Some(old_path) = actions.start_folder_rename {
        app.view.clear_sticker_renames();
        app.view.sticker_folder_rename_target = Some(old_path.clone());
        app.view.sticker_folder_rename_draft = old_path;
        app.view.sticker_folder_rename_focus_pending = true;
        app.view.sticker_import_error = None;
    }
    if actions.cancel_folder_rename {
        app.view.sticker_folder_rename_target = None;
        app.view.sticker_folder_rename_draft.clear();
        app.view.sticker_folder_rename_focus_pending = false;
        app.view.sticker_import_error = None;
    }
    if let Some((old_path, new_path)) = actions.commit_folder_rename {
        match app.session.execute(
            "element.folderRename",
            &json!({ "old_path": old_path, "new_path": new_path }),
        ) {
            Ok(val) => {
                let final_new = val["newPath"]
                    .as_str()
                    .map(str::to_string)
                    .unwrap_or_else(|| sanitize_folder_path(&new_path));
                if let crate::StickerFolderFilter::Folder(active_path) =
                    &app.view.sticker_folder_filter
                    && let Some(suffix) = folder_path_suffix(active_path, &old_path)
                {
                    let updated = if suffix.is_empty() {
                        final_new
                    } else {
                        format!("{final_new}/{suffix}")
                    };
                    app.view.sticker_folder_filter = crate::StickerFolderFilter::Folder(updated);
                }
                app.view.sticker_folder_rename_target = None;
                app.view.sticker_folder_rename_draft.clear();
                app.view.sticker_folder_rename_focus_pending = false;
                app.view.sticker_import_error = None;
            }
            Err(err) => {
                app.view.sticker_import_error = Some(err.to_string());
            }
        }
    }
    if actions.import_pack {
        let _ = crate::trigger_import_sticker_pack_dialog(app);
    }
    if actions.export_pack {
        let _ = crate::trigger_export_sticker_pack_dialog(app);
    }
    if let Some((element_id, folder_path)) = actions.move_request {
        match app.session.execute(
            "element.setFolder",
            &json!({ "id": element_id, "folder_path": folder_path }),
        ) {
            Ok(_) => app.view.sticker_import_error = None,
            Err(err) => app.view.sticker_import_error = Some(err.to_string()),
        }
    }
    if let Some(id) = actions.place_id {
        let center = app.camera_center_page_point();
        if let Ok(val) = app.session.execute(
            "element.place",
            &json!({
                "id": id,
                "x": center.x,
                "y": center.y,
            }),
        ) {
            crate::select_stamped_result(app, &val);
        }
        app.view.elements_popover_open = false;
        app.view.clear_sticker_renames();
        return;
    }
    if let Some(id) = actions.delete_id {
        if app.view.sticker_rename_id.as_deref() == Some(id.as_str()) {
            app.view.sticker_rename_id = None;
            app.view.sticker_rename_draft.clear();
            app.view.sticker_rename_focus_pending = false;
        }
        let _ = app.session.execute("element.delete", &json!({ "id": id }));
    }
    if actions.close
        || (!popup_open_before
            && !egui::Popup::is_any_open(ctx)
            && pressed_outside_popover(ctx, popover_rect, anchor))
    {
        app.view.elements_popover_open = false;
        app.view.clear_sticker_renames();
    }
}

pub(crate) fn pressed_outside_popover(
    ctx: &egui::Context,
    popover_rect: egui::Rect,
    anchor: Option<egui::Rect>,
) -> bool {
    let pressed_pos = ctx.input(|i| {
        if i.pointer.any_pressed() {
            i.pointer.interact_pos()
        } else {
            None
        }
    });
    let Some(pos) = pressed_pos else {
        return false;
    };
    !popover_rect.contains(pos) && !anchor.is_some_and(|r| r.contains(pos))
}

pub(crate) fn popover_anchor_pos(
    viewport: egui::Rect,
    anchor: Option<egui::Rect>,
    pop_size: Vec2,
    toolbar_pos: ToolbarPosition,
) -> egui::Pos2 {
    let min_x = viewport.left() + 8.0;
    let min_y = viewport.top() + 8.0;
    let pop_x = anchor
        .map_or(viewport.center().x - pop_size.x * 0.5, |r| {
            r.center().x - pop_size.x * 0.5
        })
        .clamp(min_x, (viewport.right() - pop_size.x - 8.0).max(min_x));
    let max_y = (viewport.bottom() - pop_size.y - 8.0).max(min_y);
    let raw_y = match anchor {
        Some(r) => {
            let prefer_above = (toolbar_pos == ToolbarPosition::Bottom
                && r.center().y >= viewport.center().y)
                || r.center().y > viewport.center().y
                || r.bottom() + 6.0 + pop_size.y > viewport.bottom() - 8.0;
            if prefer_above {
                r.top() - pop_size.y - 6.0
            } else {
                r.bottom() + 6.0
            }
        }
        None => viewport.top() + 92.0,
    };
    egui::pos2(pop_x, raw_y.clamp(min_y, max_y))
}

fn show_popover_body(
    ui: &mut egui::Ui,
    id: &str,
    max_h: f32,
    needs_scroll: bool,
    content: impl FnOnce(&mut egui::Ui),
) {
    let body_scope_id = ui.make_persistent_id((id, "body_scope"));
    if needs_scroll {
        egui::ScrollArea::vertical()
            .id_salt(id)
            .max_height(max_h)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.scope_builder(egui::UiBuilder::new().scope_id(body_scope_id), content);
            });
    } else {
        ui.scope_builder(egui::UiBuilder::new().scope_id(body_scope_id), content);
    }
}

const SMOOTHING_QUICK_LEVELS: [(&str, f32, &str); 4] = [
    (
        "Off",
        0.0,
        "Disable smoothing (1:1 direct tracking, zero corner lag)",
    ),
    (
        "Low",
        0.25,
        "Light smoothing for fast handwriting with crisp turns",
    ),
    ("Med", 0.50, "Balanced smoothing for everyday notes"),
    (
        "High",
        0.80,
        "Strong smoothing for deliberate curves and precision lines",
    ),
];

const SMOOTHING_TRACK_H: f32 = 12.0;
const SMOOTHING_THUMB_R: f32 = 7.2;
const SMOOTHING_THUMB_HOVER_R: f32 = 8.2;

#[derive(Clone, Copy, Default)]
struct SmoothingSliderDragState {
    active: bool,
    needs_persist: bool,
    last_val: Option<f32>,
}

fn smoothing_value_label(strength: f32) -> String {
    let clean = if strength.is_finite() {
        strength.clamp(0.0, 1.0)
    } else {
        0.0
    };
    if clean <= SmoothingConfig::SMOOTHING_OFF_EPSILON {
        "Off".to_string()
    } else {
        let pct = (clean * 100.0).round().clamp(1.0, 100.0) as u8;
        format!("{pct}%")
    }
}

fn apply_smoothing_strength(app: &mut PaperCraftApp, kind: PenKind, strength: f32, persist: bool) {
    let clean = if strength.is_finite() {
        strength.clamp(0.0, 1.0)
    } else {
        SmoothingConfig::DEFAULT_SMOOTHING_STRENGTH
    };
    let _ = app.session.execute(
        "pen.setSmoothing",
        &json!({
            "kind": kind,
            "preset": StabilizationPreset::ArithmeticBuffer10,
            "stabilizer_strength": clean,
            "persist": persist,
        }),
    );
}

fn draw_smoothing_quick_switch(
    ui: &mut egui::Ui,
    id_salt: &str,
    strength: f32,
    t: &Tokens,
) -> Option<f32> {
    let s = if strength.is_finite() {
        strength.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let active_idx = if s <= SmoothingConfig::SMOOTHING_OFF_EPSILON {
        Some(0)
    } else {
        SMOOTHING_QUICK_LEVELS
            .iter()
            .enumerate()
            .skip(1)
            .find(|(_, (_, val, _))| (s - *val).abs() <= 0.04)
            .map(|(idx, _)| idx)
    };
    let options: Vec<SwitchOption<'_>> = SMOOTHING_QUICK_LEVELS
        .iter()
        .map(|(label, _, tip)| SwitchOption::new(None, Some(*label), tip, true))
        .collect();
    let (clicked, _) = segmented_switch(
        ui,
        id_salt,
        &options,
        active_idx,
        SwitchLayout::EqualWidth,
        t,
    );
    clicked.and_then(|idx| SMOOTHING_QUICK_LEVELS.get(idx).map(|(_, val, _)| *val))
}

fn update_smoothing_slider_drag(
    ui: &egui::Ui,
    resp: &egui::Response,
    drag_id: egui::Id,
    clean_cur: f32,
    travel_min_x: f32,
    travel_w: f32,
) -> Option<(f32, bool)> {
    let pos_to_val = |pos: egui::Pos2| -> f32 {
        let frac = ((pos.x - travel_min_x) / travel_w).clamp(0.0, 1.0);
        ((frac * 100.0).round() / 100.0).clamp(0.0, 1.0)
    };
    let mut state = ui
        .ctx()
        .data(|d| d.get_temp::<SmoothingSliderDragState>(drag_id))
        .unwrap_or_default();
    let pointer_pos = resp
        .interact_pointer_pos()
        .or_else(|| ui.input(|i| i.pointer.interact_pos()));
    let mut emission = None;

    if resp.dragged_by(egui::PointerButton::Primary) {
        state.active = true;
        if let Some(pos) = pointer_pos {
            let next = pos_to_val(pos);
            state.last_val = Some(next);
            if (next - clean_cur).abs() >= 0.005 {
                state.needs_persist = true;
                emission = Some((next, false));
            }
        }
    } else if state.active {
        let final_val = pointer_pos
            .map(pos_to_val)
            .or(state.last_val)
            .unwrap_or(clean_cur);
        if state.needs_persist || (final_val - clean_cur).abs() >= 0.005 {
            emission = Some((final_val, true));
        }
        state = SmoothingSliderDragState::default();
    } else if resp.clicked_by(egui::PointerButton::Primary)
        && let Some(pos) = pointer_pos
    {
        let next = pos_to_val(pos);
        if (next - clean_cur).abs() >= 0.005 {
            emission = Some((next, true));
        }
    }
    ui.ctx().data_mut(|d| d.insert_temp(drag_id, state));
    emission
}

fn paint_smoothing_slider_readout(
    ctx: &egui::Context,
    id: egui::Id,
    thumb_center: egui::Pos2,
    label: &str,
    t: &Tokens,
) {
    let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, id));
    let galley = painter.layout_no_wrap(label.to_string(), FontId::proportional(11.0), t.text);
    let pill_size = galley.size() + Vec2::new(12.0, 6.0);
    let screen = crate::context_safe_viewport(ctx).shrink(4.0);
    let left = (thumb_center.x - pill_size.x * 0.5).clamp(
        screen.left(),
        (screen.right() - pill_size.x).max(screen.left()),
    );
    let max_y = (screen.bottom() - pill_size.y).max(screen.top());
    let below_top = thumb_center.y + 14.0;
    let raw_top = if below_top + pill_size.y <= screen.bottom() {
        below_top
    } else {
        thumb_center.y - 14.0 - pill_size.y
    };
    let top = raw_top.clamp(screen.top(), max_y);
    let pill_rect = egui::Rect::from_min_size(egui::pos2(left, top), pill_size);
    crate::squircle::paint_squircle(
        &painter,
        pill_rect,
        8.0,
        t.field_bg,
        Stroke::new(1.0, t.border),
    );
    painter.galley(
        egui::pos2(
            pill_rect.center().x - galley.size().x * 0.5,
            pill_rect.center().y - galley.size().y * 0.5,
        ),
        galley,
        t.text,
    );
}

fn draw_smoothing_strength_slider(
    ui: &mut egui::Ui,
    id_salt: impl egui::AsIdSalt,
    current_strength: f32,
    width: f32,
    t: &Tokens,
) -> Option<(f32, bool)> {
    let clean_cur = if current_strength.is_finite() {
        current_strength.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let (rect, resp) =
        ui.allocate_exact_size(Vec2::new(width.max(80.0), 26.0), Sense::click_and_drag());
    let track_rect = egui::Rect::from_min_max(
        egui::pos2(rect.left() + 4.0, rect.center().y - SMOOTHING_TRACK_H * 0.5),
        egui::pos2(
            rect.right() - 4.0,
            rect.center().y + SMOOTHING_TRACK_H * 0.5,
        ),
    );
    let cap_pad = SMOOTHING_TRACK_H * 0.5;
    let travel_min_x = track_rect.left() + cap_pad;
    let travel_max_x = (track_rect.right() - cap_pad).max(travel_min_x + 1.0);
    let travel_w = (travel_max_x - travel_min_x).max(1.0);

    let drag_id = ui.make_persistent_id(id_salt);
    let emission =
        update_smoothing_slider_drag(ui, &resp, drag_id, clean_cur, travel_min_x, travel_w);
    if emission.is_some() {
        ui.ctx().request_repaint();
    }
    let display_val = emission.map_or(clean_cur, |(v, _)| v);
    let is_dragging = resp.dragged_by(egui::PointerButton::Primary);
    let anim_frac = ui
        .ctx()
        .animate_value_with_time(
            drag_id.with("frac"),
            display_val,
            if is_dragging {
                0.0
            } else {
                crate::motion::MICRO_DURATION_S
            },
        )
        .clamp(0.0, 1.0);
    let hover_t = crate::motion::hover_factor(
        ui.ctx(),
        drag_id.with("hov"),
        resp.hovered() && !is_dragging,
    );
    let drag_t = crate::motion::hover_factor(ui.ctx(), drag_id.with("act"), is_dragging);
    let active_t = hover_t.max(drag_t);

    let thumb_cx = travel_min_x + anim_frac * travel_w;
    let thumb_center = egui::pos2(thumb_cx, track_rect.center().y);
    if ui.is_rect_visible(track_rect) {
        let track_bg = if t.is_dark {
            t.panel_bg
        } else {
            t.slider_track_bg()
        };
        let fill_color = if display_val <= SmoothingConfig::SMOOTHING_OFF_EPSILON {
            t.text_muted
        } else {
            crate::motion::lerp_color(t.accent, t.accent_hover, active_t)
        };
        let track_border =
            crate::motion::lerp_color(t.border, t.accent.gamma_multiply(0.65), active_t);
        let p = ui.painter();
        let cr = CornerRadius::same(6);
        p.rect_filled(track_rect, cr, track_bg);
        if display_val > SmoothingConfig::SMOOTHING_OFF_EPSILON {
            let fill_right = (thumb_cx + cap_pad).clamp(
                (track_rect.left() + SMOOTHING_TRACK_H).min(track_rect.right()),
                track_rect.right(),
            );
            p.rect_filled(
                egui::Rect::from_min_max(track_rect.min, egui::pos2(fill_right, track_rect.max.y)),
                cr,
                fill_color,
            );
        }
        p.rect_stroke(
            track_rect,
            cr,
            Stroke::new(1.0, track_border),
            StrokeKind::Inside,
        );

        let thumb_r = crate::motion::lerp_f32(SMOOTHING_THUMB_R, SMOOTHING_THUMB_HOVER_R, active_t);
        if active_t > 0.01 {
            p.circle_filled(
                thumb_center,
                thumb_r + 2.5 * active_t,
                t.accent.gamma_multiply(0.18 * active_t),
            );
        }
        p.circle(
            thumb_center,
            thumb_r,
            t.field_bg,
            Stroke::new(2.2, fill_color),
        );
    }

    let label = smoothing_value_label(display_val);
    let resp = resp.on_hover_cursor(if is_dragging {
        egui::CursorIcon::Grabbing
    } else {
        egui::CursorIcon::PointingHand
    });
    if is_dragging {
        paint_smoothing_slider_readout(ui.ctx(), drag_id.with("readout"), thumb_center, &label, t);
    } else {
        resp.on_hover_text(format!(
            "Stroke smoothing ({label}) — drag or click to adjust"
        ));
    }
    emission
}

pub(crate) fn show_smoothing_popover(app: &mut PaperCraftApp, ui: &mut egui::Ui) {
    let ctx = ui.ctx().clone();
    let area_id = ui.make_persistent_id("papercraft_smoothing_popover");
    let mut open = app.view.smoothing_popover_open;
    if app.session.is_read_only() {
        app.view.smoothing_popover_open = false;
        open = false;
    }
    let active_pen = match app.session.active_tool {
        ToolKind::Pen(kind) => Some(kind),
        _ => None,
    };
    if open
        && (active_pen.is_none()
            || app.view.shape_insert_mode
            || app.view.text_insert_mode
            || app.view.text_editing)
    {
        app.view.smoothing_popover_open = false;
        open = false;
    }
    if open && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        app.view.smoothing_popover_open = false;
        open = false;
    }

    let pop_frame = crate::motion::step_popover_transition(&ctx, area_id, open);
    if !pop_frame.visible {
        return;
    }
    let kind = active_pen.unwrap_or(PenKind::BallPen);

    let t = Tokens::for_prefs(&app.session.prefs);
    let sm = app.session.pen(kind).smoothing.clone();
    let eff_strength = sm.effective_strength();
    let is_off = sm.is_smoothing_disabled();
    let value_label = smoothing_value_label(eff_strength);

    let viewport = crate::safe_viewport_rect(app, &ctx);
    let pop_w = 264.0_f32.min((viewport.width() - 16.0).max(200.0));
    let h_id = ui.make_persistent_id("papercraft_smoothing_popover_h");
    let pop_h = ctx
        .data(|d| d.get_temp::<f32>(h_id))
        .filter(|h| h.is_finite() && *h > 40.0)
        .unwrap_or(138.0);
    let max_inner_h = (viewport.height() - 40.0).max(72.0);
    let needs_scroll = pop_h > max_inner_h;
    let anchor = app.view.smoothing_popover_anchor;
    let pop_pos = popover_anchor_pos(
        viewport,
        anchor,
        Vec2::new(pop_w, pop_h.min(max_inner_h + 24.0)),
        app.session.prefs.toolbar_position,
    );
    let settle_dir = match app.session.prefs.toolbar_position {
        ToolbarPosition::Bottom => -1.0,
        _ => 1.0,
    };
    let render_pos = egui::pos2(pop_pos.x, pop_pos.y + pop_frame.settle_offset_y(settle_dir));
    let badge_t = crate::motion::hover_factor(&ctx, area_id.with("badge_on"), !is_off);

    let mut next_strength: Option<(f32, bool)> = None;

    let area_resp = egui::Area::new(area_id)
        .order(egui::Order::Foreground)
        .fixed_pos(render_pos)
        .default_size(Vec2::new(pop_w, 134.0))
        .constrain_to(viewport.shrink(6.0))
        .interactable(pop_frame.interactive)
        .fade_in(false)
        .show(&ctx, |ui| {
            ui.multiply_opacity(pop_frame.opacity);
            if !pop_frame.interactive {
                ui.disable();
            }
            SquircleFrame::new()
                .fill(t.panel_bg)
                .stroke(Stroke::new(1.0, t.border))
                .corner_radius(16)
                .shadow(egui::Shadow {
                    offset: [0, 6],
                    blur: 18,
                    spread: 0,
                    color: Color32::from_black_alpha(if t.is_dark { 110 } else { 32 }),
                })
                .inner_margin(egui::Margin::same(12))
                .show(ui, |ui| {
                    ui.set_width(pop_w - 24.0);
                    show_popover_body(
                        ui,
                        "papercraft_smoothing_popover_scroll",
                        max_inner_h,
                        needs_scroll,
                        |ui| {
                            ui.horizontal(|ui| {
                                let (ir, _) =
                                    ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                                paint_icon(ui.painter(), ir, Icon::Stabilizer, t.accent_icon_fg());
                                ui.label(
                                    egui::RichText::new("Stroke Smoothing")
                                        .size(13.0)
                                        .strong()
                                        .color(t.text),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        SquircleFrame::new()
                                            .fill(crate::motion::lerp_color(
                                                t.field_bg,
                                                t.accent_soft,
                                                badge_t,
                                            ))
                                            .stroke(Stroke::new(
                                                1.0,
                                                crate::motion::lerp_color(
                                                    t.border, t.accent, badge_t,
                                                ),
                                            ))
                                            .corner_radius(7)
                                            .inner_margin(egui::Margin::symmetric(7, 2))
                                            .show(ui, |ui| {
                                                ui.label(
                                                    egui::RichText::new(&value_label)
                                                        .size(11.0)
                                                        .strong()
                                                        .monospace()
                                                        .color(crate::motion::lerp_color(
                                                            t.text_muted,
                                                            t.accent,
                                                            badge_t,
                                                        )),
                                                );
                                            });
                                    },
                                );
                            });

                            ui.add_space(6.0);
                            if let Some(val) = draw_smoothing_quick_switch(
                                ui,
                                "toolbar_smoothing_quick_levels",
                                eff_strength,
                                &t,
                            ) {
                                next_strength = Some((val, true));
                            }

                            let slider_strength = next_strength.map_or(eff_strength, |(v, _)| v);
                            ui.add_space(4.0);
                            let slider_w = ui.available_width();
                            if let Some((val, persist)) = draw_smoothing_strength_slider(
                                ui,
                                ("toolbar_smoothing_strength_slider", kind),
                                slider_strength,
                                slider_w,
                                &t,
                            ) {
                                next_strength = Some((val, persist));
                            }

                            let guide_strength = next_strength.map_or(slider_strength, |(v, _)| v);
                            ui.add_space(3.0);
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(
                                        papercraft_doc::SmoothingConfig::strength_guidance(
                                            guide_strength,
                                        ),
                                    )
                                    .size(11.0)
                                    .color(t.text_muted),
                                )
                                .wrap(),
                            );
                        },
                    );
                });
        });

    let measured_h = area_resp.response.rect.height();
    if measured_h.is_finite() && measured_h > 40.0 && (measured_h - pop_h).abs() > 1.0 {
        ctx.data_mut(|d| d.insert_temp(h_id, measured_h));
        ctx.request_repaint();
    }

    if pop_frame.interactive {
        if let Some((val, persist)) = next_strength {
            apply_smoothing_strength(app, kind, val, persist);
            ctx.request_repaint();
        }

        if pressed_outside_popover(&ctx, area_resp.response.rect, anchor) {
            app.view.smoothing_popover_open = false;
        }
    }
}

/// Renders the floating Snap & Alignment popover anchored to the context tray's `Snap` button.
pub(crate) fn show_snap_popover(app: &mut PaperCraftApp, ui: &mut egui::Ui) {
    let ctx = ui.ctx().clone();
    let area_id = ui.make_persistent_id("papercraft_snap_popover");
    let mut open = app.view.snap_popover_open;
    if app.session.is_read_only() {
        app.view.snap_popover_open = false;
        open = false;
    }
    let in_snap_context = app.view.shape_insert_mode
        || (app.session.active_tool == ToolKind::Select
            && !app.view.text_insert_mode
            && !app.view.text_editing);
    if open && !in_snap_context {
        app.view.snap_popover_open = false;
        open = false;
    }
    if open && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        app.view.snap_popover_open = false;
        open = false;
    }

    let pop_frame = crate::motion::step_popover_transition(&ctx, area_id, open);
    if !pop_frame.visible {
        return;
    }

    let t = Tokens::for_prefs(&app.session.prefs);
    let snap_grid = app.session.prefs.snap_to_grid;
    let snap_align = app.session.prefs.snap_to_alignment_guides;
    let any_enabled = snap_grid || snap_align;
    let status_label = snap_status_label(snap_grid, snap_align);
    let badge_t = crate::motion::hover_factor(&ctx, area_id.with("badge_on"), any_enabled);

    let viewport = crate::safe_viewport_rect(app, &ctx);
    let pop_w = 272.0_f32.min((viewport.width() - 16.0).max(200.0));
    let h_id = ui.make_persistent_id("papercraft_snap_popover_h");
    let pop_h = ctx
        .data(|d| d.get_temp::<f32>(h_id))
        .filter(|h| h.is_finite() && *h > 40.0)
        .unwrap_or(172.0);
    let max_inner_h = (viewport.height() - 40.0).max(72.0);
    let needs_scroll = pop_h > max_inner_h;
    let anchor = app.view.snap_popover_anchor;
    let pop_pos = popover_anchor_pos(
        viewport,
        anchor,
        Vec2::new(pop_w, pop_h.min(max_inner_h + 24.0)),
        app.session.prefs.toolbar_position,
    );
    let settle_dir = match app.session.prefs.toolbar_position {
        ToolbarPosition::Bottom => -1.0,
        _ => 1.0,
    };
    let render_pos = egui::pos2(pop_pos.x, pop_pos.y + pop_frame.settle_offset_y(settle_dir));

    let mut next_grid = snap_grid;
    let mut next_align = snap_align;
    let mut changed = false;

    let area_resp = egui::Area::new(area_id)
        .order(egui::Order::Foreground)
        .fixed_pos(render_pos)
        .default_size(Vec2::new(pop_w, 168.0))
        .constrain_to(viewport.shrink(6.0))
        .interactable(pop_frame.interactive)
        .fade_in(false)
        .show(&ctx, |ui| {
            ui.multiply_opacity(pop_frame.opacity);
            if !pop_frame.interactive {
                ui.disable();
            }
            SquircleFrame::new()
                .fill(t.panel_bg)
                .stroke(Stroke::new(1.0, t.border))
                .corner_radius(16)
                .shadow(egui::Shadow {
                    offset: [0, 6],
                    blur: 18,
                    spread: 0,
                    color: Color32::from_black_alpha(if t.is_dark { 110 } else { 32 }),
                })
                .inner_margin(egui::Margin::same(12))
                .show(ui, |ui| {
                    ui.set_width(pop_w - 24.0);
                    show_popover_body(
                        ui,
                        "papercraft_snap_popover_scroll",
                        max_inner_h,
                        needs_scroll,
                        |ui| {
                            ui.horizontal(|ui| {
                                let (ir, _) =
                                    ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                                paint_icon(ui.painter(), ir, Icon::GridView, t.accent_icon_fg());
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        SquircleFrame::new()
                                            .fill(crate::motion::lerp_color(
                                                t.field_bg,
                                                t.accent_soft,
                                                badge_t,
                                            ))
                                            .stroke(Stroke::new(
                                                1.0,
                                                crate::motion::lerp_color(
                                                    t.border,
                                                    t.accent,
                                                    badge_t,
                                                ),
                                            ))
                                            .corner_radius(7)
                                            .inner_margin(egui::Margin::symmetric(7, 2))
                                            .show(ui, |ui| {
                                                ui.label(
                                                    egui::RichText::new(status_label)
                                                        .size(11.0)
                                                        .strong()
                                                        .color(crate::motion::lerp_color(
                                                            t.text_muted,
                                                            t.accent,
                                                            badge_t,
                                                        )),
                                                );
                                            });
                                        ui.with_layout(
                                            egui::Layout::left_to_right(egui::Align::Center),
                                            |ui| {
                                                ui.add(
                                                    egui::Label::new(
                                                        egui::RichText::new("Snap & Alignment")
                                                            .size(13.0)
                                                            .strong()
                                                            .color(t.text),
                                                    )
                                                    .truncate(),
                                                );
                                            },
                                        );
                                    },
                                );
                            });

                            ui.add_space(8.0);
                            if toggle_switch_row(
                                ui,
                                "toolbar_snap_grid_switch",
                                "Snap to Grid",
                                "Align edges and endpoints to the active paper grid or ruled lines.",
                                &mut next_grid,
                                &t,
                            )
                            .changed()
                            {
                                changed = true;
                            }
                            ui.add_space(4.0);
                            if toggle_switch_row(
                                ui,
                                "toolbar_snap_align_switch",
                                "Alignment Guides",
                                "Show smart guides when aligning with other objects or the page center.",
                                &mut next_align,
                                &t,
                            )
                            .changed()
                            {
                                changed = true;
                            }
                            ui.add_space(4.0);
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(
                                        "Hold Alt while dragging to bypass snapping.",
                                    )
                                    .size(11.0)
                                    .color(t.text_muted),
                                )
                                .wrap(),
                            );
                        },
                    );
                });
        });

    let measured_h = area_resp.response.rect.height();
    if measured_h.is_finite() && measured_h > 40.0 && (measured_h - pop_h).abs() > 1.0 {
        ctx.data_mut(|d| d.insert_temp(h_id, measured_h));
        ctx.request_repaint();
    }

    if pop_frame.interactive {
        if changed {
            let _ = app.session.execute(
                "canvas.setSnapSettings",
                &json!({
                    "snap_to_grid": next_grid,
                    "snap_to_alignment_guides": next_align,
                }),
            );
        }

        if pressed_outside_popover(&ctx, area_resp.response.rect, anchor) {
            app.view.snap_popover_open = false;
        }
    }
}

fn overflow_popover_pos(
    viewport: egui::Rect,
    anchor: Option<egui::Rect>,
    pop_size: Vec2,
    toolbar_pos: ToolbarPosition,
) -> egui::Pos2 {
    if toolbar_pos.is_horizontal() {
        return popover_anchor_pos(viewport, anchor, pop_size, toolbar_pos);
    }
    let min_x = viewport.left() + 8.0;
    let max_x = (viewport.right() - pop_size.x - 8.0).max(min_x);
    let min_y = viewport.top() + 8.0;
    let max_y = (viewport.bottom() - pop_size.y - 8.0).max(min_y);
    match anchor {
        Some(r) => {
            let raw_x = if toolbar_pos == ToolbarPosition::Left {
                r.right() + 6.0
            } else {
                r.left() - pop_size.x - 6.0
            };
            let raw_y = r.center().y - pop_size.y * 0.5;
            egui::pos2(raw_x.clamp(min_x, max_x), raw_y.clamp(min_y, max_y))
        }
        None => popover_anchor_pos(viewport, None, pop_size, toolbar_pos),
    }
}

struct OverflowMenuRowSpec {
    tool: ToolbarTool,
    active: bool,
    enabled: bool,
    icon: Icon,
    dynamic_color: Option<Color32>,
    tip: String,
}

fn draw_overflow_menu_row(ui: &mut egui::Ui, spec: OverflowMenuRowSpec, t: &Tokens) -> bool {
    let OverflowMenuRowSpec {
        tool,
        active,
        enabled,
        icon,
        dynamic_color,
        tip,
    } = spec;
    let row_w = ui.available_width();
    let row_h = 36.0;
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(row_w, row_h), sense);
    let hovered = enabled && resp.hovered();
    let hover_t = crate::motion::hover_factor(
        ui.ctx(),
        ui.make_persistent_id(("toolbar_overflow_item_hover", tool)),
        hovered,
    );
    let active_t = crate::motion::hover_factor(
        ui.ctx(),
        ui.make_persistent_id(("toolbar_overflow_item_active", tool)),
        active,
    );
    let bg = if active_t > 0.01 || hover_t > 0.01 {
        let base = crate::motion::lerp_color(Color32::TRANSPARENT, t.header_control_hover, hover_t);
        crate::motion::lerp_color(base, t.accent_soft, active_t)
    } else {
        Color32::TRANSPARENT
    };
    let p = ui.painter();
    if bg.a() > 0 {
        paint_squircle_filled(p, rect, 9.0, bg);
    }
    let fg = if !enabled {
        t.text_muted.gamma_multiply(0.55)
    } else {
        crate::motion::lerp_color(t.text, t.accent, active_t)
    };
    let icon_fg = if !enabled {
        t.icon_fg_muted.gamma_multiply(0.55)
    } else {
        crate::motion::lerp_color(t.icon_fg, t.accent, active_t)
    };
    let icon_rect = egui::Rect::from_center_size(
        egui::pos2(rect.left() + 18.0, rect.center().y),
        Vec2::splat(19.0),
    );
    paint_icon_styled(
        p,
        icon_rect,
        icon,
        icon_fg,
        active && enabled,
        dynamic_color,
    );
    let text_x = icon_rect.right() + 10.0;
    let galley = p.layout_no_wrap(tool.label().to_string(), FontId::proportional(13.0), fg);
    p.galley(
        egui::pos2(text_x, rect.center().y - galley.size().y * 0.5),
        galley,
        fg,
    );
    if active {
        let check_rect = egui::Rect::from_center_size(
            egui::pos2(rect.right() - 16.0, rect.center().y),
            Vec2::splat(14.0),
        );
        paint_icon(p, check_rect, Icon::Check, t.accent);
    }
    let resp = if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    };
    resp.on_hover_text(tip).clicked() && enabled
}

fn draw_overflow_customize_button(ui: &mut egui::Ui, t: &Tokens) -> bool {
    let row_w = ui.available_width();
    let row_h = 36.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(row_w, row_h), Sense::click());
    let hover_t = crate::motion::hover_factor(
        ui.ctx(),
        ui.make_persistent_id("toolbar_overflow_customize_btn"),
        resp.hovered(),
    );
    let p = ui.painter();
    if hover_t > 0.01 {
        let bg = crate::motion::lerp_color(Color32::TRANSPARENT, t.header_control_hover, hover_t);
        paint_squircle_filled(p, rect, 9.0, bg);
    }
    let icon_rect = egui::Rect::from_center_size(
        egui::pos2(rect.left() + 18.0, rect.center().y),
        Vec2::splat(16.0),
    );
    let fg = crate::motion::lerp_color(t.text_muted, t.text, hover_t);
    paint_icon(p, icon_rect, Icon::Settings, fg);
    let galley = p.layout_no_wrap(
        "Customize Toolbar".to_string(),
        FontId::proportional(13.0),
        t.text,
    );
    p.galley(
        egui::pos2(
            icon_rect.right() + 10.0,
            rect.center().y - galley.size().y * 0.5,
        ),
        galley,
        t.text,
    );
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("Open Customize Toolbar to show or hide tools and accessories")
        .clicked()
}

/// Renders the overflow menu popover listing hidden tools and a footer button to reopen the
/// Customize Toolbar modal.
pub(crate) fn show_overflow_popover(app: &mut PaperCraftApp, ui: &mut egui::Ui) {
    let ctx = ui.ctx().clone();
    let area_id = ui.make_persistent_id("papercraft_toolbar_overflow_popover");
    let hidden = app.session.prefs.hidden_toolbar_tools_ordered();
    let mut open = app.view.toolbar_overflow_popover_open && !hidden.is_empty();
    if app.view.toolbar_overflow_popover_open && hidden.is_empty() {
        app.view.toolbar_overflow_popover_open = false;
    }
    if open && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        app.view.toolbar_overflow_popover_open = false;
        open = false;
    }

    let pop_frame = crate::motion::step_popover_transition(&ctx, area_id, open);
    if !pop_frame.visible || hidden.is_empty() {
        return;
    }

    let t = Tokens::for_prefs(&app.session.prefs);
    let read_only = app.session.is_read_only();
    let toolbar_pos = app.session.prefs.toolbar_position;
    let viewport = crate::safe_viewport_rect(app, &ctx);
    let pop_w = 244.0_f32.min((viewport.width() - 16.0).max(180.0));
    let h_id = ui.make_persistent_id("papercraft_toolbar_overflow_popover_h");
    let pop_h = ctx
        .data(|d| d.get_temp::<f32>(h_id))
        .filter(|h| h.is_finite() && *h > 40.0)
        .unwrap_or(180.0);
    let max_inner_h = (viewport.height() - 110.0).max(72.0);
    let needs_scroll = pop_h > max_inner_h + 64.0;
    let anchor = app.view.toolbar_overflow_popover_anchor;
    let pop_pos = overflow_popover_pos(
        viewport,
        anchor,
        Vec2::new(pop_w, pop_h.min(max_inner_h + 64.0)),
        toolbar_pos,
    );
    let settle_dir = match toolbar_pos {
        ToolbarPosition::Bottom => -1.0,
        _ => 1.0,
    };
    let render_pos = egui::pos2(pop_pos.x, pop_pos.y + pop_frame.settle_offset_y(settle_dir));

    let mut chosen_tool = None;
    let mut open_customize = false;

    let area_resp = egui::Area::new(area_id)
        .order(egui::Order::Foreground)
        .fixed_pos(render_pos)
        .default_size(Vec2::new(pop_w, 180.0))
        .constrain_to(viewport.shrink(6.0))
        .interactable(pop_frame.interactive)
        .fade_in(false)
        .show(&ctx, |ui| {
            ui.multiply_opacity(pop_frame.opacity);
            if !pop_frame.interactive {
                ui.disable();
            }
            SquircleFrame::new()
                .fill(t.panel_bg)
                .stroke(Stroke::new(1.0, t.border))
                .corner_radius(14)
                .shadow(egui::Shadow {
                    offset: [0, 6],
                    blur: 18,
                    spread: 0,
                    color: Color32::from_black_alpha(if t.is_dark { 110 } else { 32 }),
                })
                .inner_margin(egui::Margin::same(8))
                .show(ui, |ui| {
                    ui.set_width(pop_w - 16.0);
                    ui.horizontal(|ui| {
                        ui.add_space(6.0);
                        ui.label(
                            egui::RichText::new("Tools")
                                .size(13.0)
                                .strong()
                                .color(t.text),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.add_space(4.0);
                            let count_label = format!("{} hidden", hidden.len());
                            ui.label(
                                egui::RichText::new(count_label)
                                    .size(11.0)
                                    .color(t.text_muted),
                            );
                        });
                    });
                    ui.add_space(4.0);

                    let has_primary = hidden.iter().any(|tool| tool.is_primary());
                    let has_accessory = hidden.iter().any(|tool| tool.is_accessory());
                    show_popover_body(
                        ui,
                        "papercraft_toolbar_overflow_scroll",
                        max_inner_h,
                        needs_scroll,
                        |ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            let mut drew_acc_divider = false;
                            for &tool in &hidden {
                                if has_primary
                                    && has_accessory
                                    && tool.is_accessory()
                                    && !drew_acc_divider
                                {
                                    let (sep_rect, _) = ui.allocate_exact_size(
                                        Vec2::new(ui.available_width(), 7.0),
                                        Sense::hover(),
                                    );
                                    ui.painter().hline(
                                        sep_rect.x_range(),
                                        sep_rect.center().y,
                                        Stroke::new(1.0, t.border.gamma_multiply(0.7)),
                                    );
                                    drew_acc_divider = true;
                                }
                                let active = is_toolbar_tool_active(app, tool);
                                let enabled = !read_only || tool == ToolbarTool::LaserPointer;
                                let dynamic_color = primary_tool_idx(tool)
                                    .and_then(|idx| primary_tool_dynamic_color(app, idx));
                                let tip = tool_tip_text(!enabled, tool.description());
                                if draw_overflow_menu_row(
                                    ui,
                                    OverflowMenuRowSpec {
                                        tool,
                                        active,
                                        enabled,
                                        icon: primary_tool_switch_icon(app, tool),
                                        dynamic_color,
                                        tip,
                                    },
                                    &t,
                                ) {
                                    chosen_tool = Some(tool);
                                }
                            }
                        },
                    );

                    let (sep_rect, _) = ui
                        .allocate_exact_size(Vec2::new(ui.available_width(), 9.0), Sense::hover());
                    ui.painter().hline(
                        sep_rect.x_range(),
                        sep_rect.center().y,
                        Stroke::new(1.0, t.border),
                    );
                    if draw_overflow_customize_button(ui, &t) {
                        open_customize = true;
                    }
                });
        });

    let measured_h = area_resp.response.rect.height();
    if measured_h.is_finite() && measured_h > 40.0 && (measured_h - pop_h).abs() > 1.0 {
        ctx.data_mut(|d| d.insert_temp(h_id, measured_h));
        ctx.request_repaint();
    }

    if pop_frame.interactive {
        if open_customize {
            app.view.toolbar_overflow_popover_open = false;
            crate::modal::open(app, crate::modal::ActiveModal::CustomizeToolbar);
        } else if let Some(tool) = chosen_tool {
            app.view.toolbar_overflow_popover_open = false;
            activate_toolbar_tool(app, tool);
        } else if pressed_outside_popover(&ctx, area_resp.response.rect, anchor) {
            app.view.toolbar_overflow_popover_open = false;
        }
    }
}

struct ElementSectionCtx<'a> {
    t: &'a Tokens,
    theme: papercraft_doc::UiTheme,
    auto_contrast: bool,
    paper_color: papercraft_doc::PaperColor,
    allow_delete: bool,
    show_names: bool,
    touch_mode: bool,
    folders: &'a [String],
    rename_id: Option<&'a str>,
}

fn draw_sticker_group_divider(
    ui: &mut egui::Ui,
    label: &str,
    count: usize,
    can_rename: bool,
    t: &Tokens,
    actions: &mut StickerPopoverActions,
) {
    let avail_w = ui.available_width().max(120.0);
    let (row_rect, row_resp) = ui.allocate_exact_size(Vec2::new(avail_w, 22.0), Sense::hover());
    if !ui.is_rect_visible(row_rect) {
        return;
    }
    let p = ui.painter();
    let label_color = crate::motion::lerp_color(t.text_muted, t.text, 0.2);
    let count_color = t.text_muted.gamma_multiply(0.8);
    let name_galley = p.layout_no_wrap(label.to_string(), FontId::proportional(11.5), label_color);
    let count_galley = p.layout_no_wrap(
        format!("({count})"),
        FontId::proportional(10.5),
        count_color,
    );
    let name_size = name_galley.size();
    let count_size = count_galley.size();
    let cy = row_rect.center().y;
    let name_pos = egui::pos2(row_rect.left() + 2.0, cy - name_size.y * 0.5);
    let count_pos = egui::pos2(name_pos.x + name_size.x + 5.0, cy - count_size.y * 0.5);
    p.with_clip_rect(row_rect)
        .galley(name_pos, name_galley, label_color);
    p.with_clip_rect(row_rect)
        .galley(count_pos, count_galley, count_color);

    let mut line_start_x = count_pos.x + count_size.x + 8.0;
    if can_rename {
        let label_hit = egui::Rect::from_min_max(
            row_rect.min,
            egui::pos2(
                (count_pos.x + count_size.x + 2.0).min(row_rect.right()),
                row_rect.bottom(),
            ),
        );
        let label_resp = ui.interact(label_hit, row_resp.id.with("label_dbl"), Sense::click());
        let edit_btn_rect = egui::Rect::from_center_size(
            egui::pos2(
                (count_pos.x + count_size.x + 16.0).min(row_rect.right() - 10.0),
                cy,
            ),
            Vec2::splat(18.0),
        );
        let edit_resp = ui
            .interact(
                edit_btn_rect,
                row_resp.id.with("rename_folder"),
                Sense::click(),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(format!("Rename \"{label}\" collection"));
        let edit_hov =
            crate::motion::hover_factor(ui.ctx(), edit_resp.id.with("hov"), edit_resp.hovered());
        if edit_hov > 0.01 {
            p.rect_filled(
                edit_btn_rect,
                CornerRadius::same(5),
                t.accent_soft.gamma_multiply(edit_hov),
            );
        }
        let icon_color = if edit_resp.hovered() {
            t.accent_icon_fg()
        } else if row_resp.hovered() || label_resp.hovered() {
            t.icon_fg_muted
        } else {
            t.icon_fg_muted.gamma_multiply(0.65)
        };
        paint_icon(
            p,
            egui::Rect::from_center_size(edit_btn_rect.center(), Vec2::splat(11.0)),
            Icon::Edit,
            icon_color,
        );
        if edit_resp.clicked() || label_resp.double_clicked() {
            actions.start_folder_rename = Some(label.to_string());
        }
        line_start_x = edit_btn_rect.right() + 6.0;
    }

    let line_end_x = row_rect.right() - 2.0;
    if line_end_x > line_start_x + 8.0 {
        p.line_segment(
            [egui::pos2(line_start_x, cy), egui::pos2(line_end_x, cy)],
            Stroke::new(1.0, t.border.gamma_multiply(0.75)),
        );
    }
}

fn draw_element_card_label(p: &egui::Painter, label_rect: egui::Rect, name: &str, t: &Tokens) {
    let (display_text, color) = if name.is_empty() {
        ("Untitled", t.text_muted)
    } else {
        (name, t.text)
    };
    let mut job = egui::text::LayoutJob::single_section(
        display_text.to_string(),
        egui::TextFormat {
            font_id: FontId::proportional(11.0),
            color,
            ..Default::default()
        },
    );
    job.wrap.max_width = label_rect.width().max(16.0);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    job.wrap.overflow_character = Some('…');
    let galley = p.layout_job(job);
    let x = (label_rect.center().x - galley.size().x * 0.5).max(label_rect.left());
    p.with_clip_rect(label_rect).galley(
        egui::pos2(x, label_rect.center().y - galley.size().y * 0.5),
        galley,
        color,
    );
}

fn draw_sticker_inline_rename_bar(
    ui: &mut egui::Ui,
    rename_rect: egui::Rect,
    el_id: &str,
    draft: &mut String,
    focus_pending: &mut bool,
    t: &Tokens,
    actions: &mut StickerPopoverActions,
) {
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rename_rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    child.spacing_mut().item_spacing.x = 3.0;
    let show_cancel = rename_rect.width() >= 122.0;
    let btns_w = if show_cancel { 44.0 } else { 22.0 };
    let edit_w = (rename_rect.width() - btns_w - 4.0).max(40.0);
    let edit_id = child.make_persistent_id(("sticker_inline_rename", el_id));
    let edit_resp = child.add_sized(
        [edit_w, 20.0],
        egui::TextEdit::singleline(draft)
            .id(edit_id)
            .hint_text("Sticker name")
            .char_limit(MAX_ELEMENT_NAME_LEN)
            .margin(egui::Margin::symmetric(5, 1))
            .align(egui::Align2::LEFT_CENTER),
    );
    if *focus_pending {
        edit_resp.request_focus();
        *focus_pending = false;
    }
    crate::record_text_edit_snapshot(child.ctx(), &edit_resp, draft, false, false);
    let pressed_enter = edit_resp.lost_focus() && child.input(|i| i.key_pressed(egui::Key::Enter));
    let pressed_escape = child.input(|i| i.key_pressed(egui::Key::Escape));

    let save_rect = child.allocate_exact_size(Vec2::splat(20.0), Sense::click());
    let save_resp = save_rect
        .1
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("Save sticker name (Enter)");
    if child.is_rect_visible(save_rect.0) {
        let hov =
            crate::motion::hover_factor(child.ctx(), save_resp.id.with("hov"), save_resp.hovered());
        let press = crate::motion::press_factor(
            child.ctx(),
            save_resp.id.with("prs"),
            save_resp.is_pointer_button_down_on(),
        );
        let fill = crate::motion::lerp_color(
            t.accent_soft,
            t.accent.gamma_multiply(0.28),
            (hov + press * 0.4).clamp(0.0, 1.0),
        );
        let p = child.painter();
        p.rect(
            save_rect.0,
            CornerRadius::same(5),
            fill,
            Stroke::new(1.0, t.accent),
            StrokeKind::Inside,
        );
        paint_icon(
            p,
            egui::Rect::from_center_size(save_rect.0.center(), Vec2::splat(11.0)),
            Icon::Check,
            t.accent_icon_fg(),
        );
    }
    if save_resp.clicked() || pressed_enter {
        actions.commit_sticker_rename = Some((el_id.to_string(), draft.clone()));
    }
    if show_cancel {
        let cancel_rect = child.allocate_exact_size(Vec2::splat(20.0), Sense::click());
        let cancel_resp = cancel_rect
            .1
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text("Cancel renaming (Esc)");
        if child.is_rect_visible(cancel_rect.0) {
            let hov = crate::motion::hover_factor(
                child.ctx(),
                cancel_resp.id.with("hov"),
                cancel_resp.hovered(),
            );
            let press = crate::motion::press_factor(
                child.ctx(),
                cancel_resp.id.with("prs"),
                cancel_resp.is_pointer_button_down_on(),
            );
            let fill = crate::motion::lerp_color(
                t.panel_bg,
                t.border.gamma_multiply(0.55),
                (hov + press * 0.4).clamp(0.0, 1.0),
            );
            let fg = crate::motion::lerp_color(t.icon_fg_muted, t.icon_fg, hov.max(press));
            let p = child.painter();
            p.rect(
                cancel_rect.0,
                CornerRadius::same(5),
                fill,
                Stroke::new(
                    1.0,
                    crate::motion::lerp_color(t.border, t.text_muted, hov * 0.4),
                ),
                StrokeKind::Inside,
            );
            paint_icon(
                p,
                egui::Rect::from_center_size(cancel_rect.0.center(), Vec2::splat(11.0)),
                Icon::Close,
                fg,
            );
        }
        if cancel_resp.clicked() {
            actions.cancel_sticker_rename = true;
        }
    }
    if pressed_escape {
        actions.cancel_sticker_rename = true;
    }
}

fn draw_element_section(
    ui: &mut egui::Ui,
    ctx: &ElementSectionCtx<'_>,
    elements: &[SavedElement],
    rename_draft: &mut String,
    rename_focus_pending: &mut bool,
    actions: &mut StickerPopoverActions,
) {
    let t = ctx.t;
    let avail_w = ui.available_width().max(120.0);
    let cols = if avail_w >= 336.0 { 3_usize } else { 2_usize };
    let gap = 10.0_f32;
    let card_w = ((avail_w - gap * (cols - 1) as f32) / cols as f32)
        .floor()
        .clamp(80.0, 190.0);
    for chunk in elements.chunks(cols) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for el in chunk {
                let is_renaming = ctx.allow_delete && ctx.rename_id == Some(el.id.as_str());
                let total_h = if ctx.allow_delete {
                    108.0_f32
                } else {
                    102.0_f32
                };
                let (rect, card_resp) =
                    ui.allocate_exact_size(Vec2::new(card_w, total_h), Sense::hover());
                let place_rect = if is_renaming {
                    egui::Rect::from_min_max(
                        rect.min,
                        egui::pos2(rect.right(), rect.bottom() - 28.0),
                    )
                } else {
                    rect
                };
                let resp = ui.interact(place_rect, card_resp.id.with("place"), Sense::click());
                let hov = crate::motion::hover_factor(
                    ui.ctx(),
                    card_resp.id.with("hov"),
                    resp.hovered()
                        || (is_renaming
                            && rect
                                .contains(ui.input(|i| i.pointer.hover_pos()).unwrap_or_default())),
                );
                let fill = crate::motion::lerp_color(t.field_bg, t.accent_soft, hov * 0.45);
                let border_c = if is_renaming {
                    t.accent
                } else {
                    crate::motion::lerp_color(t.border, t.accent, hov)
                };
                if ui.is_rect_visible(rect) {
                    let p = ui.painter();
                    crate::squircle::paint_squircle(
                        p,
                        rect,
                        13.0,
                        fill,
                        Stroke::new(if is_renaming { 1.3 } else { 1.0 }, border_c),
                    );
                    let tray_fill = t.preview_well_bg();
                    let show_label_row = ctx.show_names && !is_renaming;
                    let preview_h = if is_renaming || show_label_row {
                        if ctx.allow_delete { 70.0_f32 } else { 68.0_f32 }
                    } else {
                        total_h - 12.0
                    };
                    let preview_rect = egui::Rect::from_min_size(
                        rect.min + Vec2::new(6.0, 6.0),
                        Vec2::new(card_w - 12.0, preview_h),
                    );
                    crate::squircle::paint_squircle_filled(p, preview_rect, 9.5, tray_fill);
                    let paint_rect = if ctx.allow_delete {
                        preview_rect.shrink(3.0)
                    } else {
                        preview_rect
                    };
                    paint_element_preview(
                        ui,
                        paint_rect,
                        el,
                        t,
                        ctx.theme,
                        ctx.auto_contrast,
                        ctx.paper_color,
                    );
                    if show_label_row {
                        let label_rect = egui::Rect::from_min_max(
                            egui::pos2(rect.left() + 6.0, rect.top() + preview_h + 9.0),
                            egui::pos2(rect.right() - 6.0, rect.bottom() - 4.0),
                        );
                        draw_element_card_label(p, label_rect, &el.name, t);
                    }
                }

                if is_renaming {
                    let rename_rect = egui::Rect::from_min_max(
                        egui::pos2(rect.left() + 6.0, rect.bottom() - 26.0),
                        egui::pos2(rect.right() - 6.0, rect.bottom() - 4.0),
                    );
                    draw_sticker_inline_rename_bar(
                        ui,
                        rename_rect,
                        &el.id,
                        rename_draft,
                        rename_focus_pending,
                        t,
                        actions,
                    );
                }

                if ctx.allow_delete && !is_renaming {
                    let del_rect = egui::Rect::from_center_size(
                        egui::pos2(rect.right() - 14.0, rect.top() + 14.0),
                        Vec2::splat(22.0),
                    );
                    let del_resp = ui
                        .interact(del_rect, card_resp.id.with("del"), Sense::click())
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text("Delete saved sticker");
                    let move_rect = egui::Rect::from_center_size(
                        egui::pos2(rect.right() - 40.0, rect.top() + 14.0),
                        Vec2::splat(22.0),
                    );
                    let move_resp = ui
                        .interact(move_rect, card_resp.id.with("move_folder"), Sense::click())
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text("Move sticker to another collection");
                    let edit_rect = egui::Rect::from_center_size(
                        egui::pos2(rect.right() - 66.0, rect.top() + 14.0),
                        Vec2::splat(22.0),
                    );
                    let edit_resp = ui
                        .interact(edit_rect, card_resp.id.with("rename"), Sense::click())
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text("Rename sticker");
                    let show_actions = !is_renaming
                        && (ctx.touch_mode
                            || resp.hovered()
                            || del_resp.hovered()
                            || move_resp.hovered()
                            || edit_resp.hovered()
                            || egui::Popup::is_any_open(ui.ctx()));
                    let actions_t = crate::motion::hover_factor(
                        ui.ctx(),
                        card_resp.id.with("acts_alpha"),
                        show_actions,
                    );
                    if actions_t > 0.01 && ui.is_rect_visible(del_rect) {
                        let p = ui.painter();
                        for (btn_rect, btn_resp, icon, hover_col) in [
                            (del_rect, &del_resp, Icon::Trash, t.danger_fg),
                            (
                                move_rect,
                                &move_resp,
                                Icon::MoveToFolder,
                                t.accent_icon_fg(),
                            ),
                            (edit_rect, &edit_resp, Icon::Edit, t.accent_icon_fg()),
                        ] {
                            let bhov = crate::motion::hover_factor(
                                ui.ctx(),
                                btn_resp.id.with("hov"),
                                btn_resp.hovered(),
                            );
                            let btn_bg = crate::motion::lerp_color(
                                t.panel_bg.gamma_multiply(0.94),
                                hover_col.gamma_multiply(0.14),
                                bhov,
                            )
                            .gamma_multiply(actions_t);
                            let btn_border = crate::motion::lerp_color(
                                t.border,
                                hover_col.gamma_multiply(0.55),
                                bhov,
                            )
                            .gamma_multiply(actions_t);
                            p.rect(
                                btn_rect,
                                CornerRadius::same(6),
                                btn_bg,
                                Stroke::new(1.0, btn_border),
                                StrokeKind::Inside,
                            );
                            paint_icon(
                                p,
                                egui::Rect::from_center_size(btn_rect.center(), Vec2::splat(12.0)),
                                icon,
                                crate::motion::lerp_color(t.icon_fg_muted, hover_col, bhov)
                                    .gamma_multiply(actions_t),
                            );
                        }
                    }
                    egui::Popup::menu(&move_resp).show(|ui| {
                        ui.set_min_width(168.0);
                        if ui.button("Unfiled").clicked() {
                            actions.move_request = Some((el.id.clone(), None));
                            ui.close();
                        }
                        for folder in ctx.folders {
                            if ui.button(folder).clicked() {
                                actions.move_request = Some((el.id.clone(), Some(folder.clone())));
                                ui.close();
                            }
                        }
                    });
                    egui::Popup::context_menu(&resp).width(172.0).show(|ui| {
                        if crate::library_folders::menu_item(
                            ui,
                            Icon::Edit,
                            "Rename sticker...",
                            true,
                            false,
                            t,
                        )
                        .clicked()
                        {
                            actions.start_sticker_rename = Some((el.id.clone(), el.name.clone()));
                            ui.close();
                        }
                        if crate::library_folders::menu_item(
                            ui,
                            Icon::Sticker,
                            "Place on page",
                            true,
                            false,
                            t,
                        )
                        .clicked()
                        {
                            actions.place_id = Some(el.id.clone());
                            ui.close();
                        }
                        if crate::library_folders::menu_item(
                            ui,
                            Icon::Trash,
                            "Delete sticker",
                            true,
                            true,
                            t,
                        )
                        .clicked()
                        {
                            actions.delete_id = Some(el.id.clone());
                            ui.close();
                        }
                    });
                    if del_resp.clicked() {
                        actions.delete_id = Some(el.id.clone());
                    } else if edit_resp.clicked() {
                        actions.start_sticker_rename = Some((el.id.clone(), el.name.clone()));
                    } else if !is_renaming
                        && !move_resp.clicked()
                        && resp
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .on_hover_text(if el.name.is_empty() {
                                "Click to place sticker onto current page".to_string()
                            } else {
                                format!("Place \"{}\" onto current page", el.name)
                            })
                            .clicked()
                    {
                        actions.place_id = Some(el.id.clone());
                    }
                } else if !is_renaming
                    && resp
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text(format!("Place \"{}\" onto current page", el.name))
                        .clicked()
                {
                    actions.place_id = Some(el.id.clone());
                }
            }
        });
        ui.add_space(8.0);
    }
}

pub(crate) fn paint_element_preview(
    ui: &egui::Ui,
    rect: egui::Rect,
    el: &SavedElement,
    t: &Tokens,
    theme: papercraft_doc::UiTheme,
    auto_contrast: bool,
    paper_color: papercraft_doc::PaperColor,
) {
    let painter = ui.painter();
    let w = el.width.max(8.0) as f32;
    let h = el.height.max(8.0) as f32;
    let pad = 4.0_f32;
    let avail_w = (rect.width() - pad * 2.0).max(8.0);
    let avail_h = (rect.height() - pad * 2.0).max(8.0);
    let scale = (avail_w / w).min(avail_h / h);
    let ox = rect.center().x - w * scale * 0.5;
    let oy = rect.center().y - h * scale * 0.5;
    let to_pos = |pt: Point| egui::pos2(ox + (pt.x as f32) * scale, oy + (pt.y as f32) * scale);

    for step in papercraft_doc::page_paint_steps(&el.strokes, &el.shapes, &el.texts, &el.images) {
        match step {
            papercraft_doc::PagePaintStep::Images(indices) => {
                let clipped = painter.with_clip_rect(rect);
                for idx in indices {
                    let Some(image) = el.images.get(idx) else {
                        continue;
                    };
                    let clean = image.sanitized();
                    let Some(handle) = crate::canvas::cached_page_image_texture(
                        ui.ctx(),
                        "papercraft_elem_prev",
                        image,
                    ) else {
                        continue;
                    };
                    let corners_page = clean.corners();
                    let corners = [
                        to_pos(corners_page[0]),
                        to_pos(corners_page[1]),
                        to_pos(corners_page[2]),
                        to_pos(corners_page[3]),
                    ];
                    crate::canvas::paint_textured_image_quad(&clipped, handle.id(), corners);
                }
            }
            papercraft_doc::PagePaintStep::Highlighters(indices)
            | papercraft_doc::PagePaintStep::InkRun(indices) => {
                for idx in indices {
                    let Some(stroke) = el.strokes.get(idx) else {
                        continue;
                    };
                    let is_hl = stroke.pen.kind == PenKind::Highlighter;
                    let c = to_color32(paper_color.resolve_ink_color(
                        theme,
                        auto_contrast,
                        stroke.pen.color,
                        is_hl,
                    ));
                    let sw = (stroke.pen.size * scale).clamp(1.0, 3.0);
                    if stroke.smoothed_points.len() >= 2 {
                        let pts: Vec<egui::Pos2> = stroke
                            .smoothed_points
                            .iter()
                            .map(|p| to_pos(p.point()))
                            .collect();
                        painter.add(egui::Shape::line(pts, Stroke::new(sw, c)));
                    }
                }
            }
            papercraft_doc::PagePaintStep::Shape(idx)
            | papercraft_doc::PagePaintStep::HighlighterShape(idx) => {
                let Some(shape) = el.shapes.get(idx) else {
                    continue;
                };
                let shape = shape.sanitized();
                let stroke_c = to_color32(paper_color.resolve_ink_color(
                    theme,
                    auto_contrast,
                    shape.color,
                    shape.is_highlighter,
                ));
                let fill_c = shape.fill_color.map(|fc| {
                    to_color32(paper_color.resolve_ink_color(
                        theme,
                        auto_contrast,
                        fc,
                        shape.is_highlighter,
                    ))
                });
                let sw = (shape.width * scale).clamp(1.0, 2.5);
                for (points, closed) in shape.path_segments() {
                    if points.len() < 2 {
                        continue;
                    }
                    let pts: Vec<egui::Pos2> = points.into_iter().map(to_pos).collect();
                    if closed && let Some(fc) = fill_c {
                        crate::canvas::paint_polygon_fill(painter, &pts, fc);
                    }
                    if shape.color.a > 0.0 && stroke_c.a() > 0 {
                        crate::canvas::paint_polyline_with_style(
                            painter,
                            &pts,
                            closed,
                            sw,
                            stroke_c,
                            shape.line_style,
                        );
                    }
                }
            }
            papercraft_doc::PagePaintStep::Text(idx) => {
                let Some(txt) = el.texts.get(idx) else {
                    continue;
                };
                let c = to_color32(paper_color.resolve_ink_color(
                    theme,
                    auto_contrast,
                    txt.color,
                    false,
                ));
                let first_line = txt.text.lines().next().unwrap_or("");
                if !first_line.is_empty() {
                    let preview_txt: String = first_line.chars().take(12).collect();
                    let font_sz = (txt.size * scale).clamp(7.5, 11.5);
                    painter.text(
                        to_pos(Point::new(txt.x, txt.y)),
                        egui::Align2::LEFT_TOP,
                        preview_txt,
                        FontId::proportional(font_sz),
                        c,
                    );
                } else if el.shapes.is_empty() && el.strokes.is_empty() && el.images.is_empty() {
                    painter.text(
                        rect.center(),
                        egui::Align2::CENTER_CENTER,
                        "Text",
                        FontId::proportional(10.0),
                        t.text_muted,
                    );
                }
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn draft_text_size_allows_1024px_and_clamps_hostile_values() {
        let mut app = crate::PaperCraftApp::default();
        apply_draft_text_size(&mut app, MAX_TEXT_SIZE);
        assert_eq!(app.view.text_size_draft, MAX_TEXT_SIZE);
        apply_draft_text_size(&mut app, 4096.0);
        assert_eq!(app.view.text_size_draft, MAX_TEXT_SIZE);
        apply_draft_text_size(&mut app, f32::NAN);
        assert_eq!(app.view.text_size_draft, 24.0);
    }

    fn edge_tab_from_icon_bounds(icon: egui::Rect, header: egui::Rect) -> Option<egui::Rect> {
        if !header.contains(icon.center())
            || !(8.0..=22.0).contains(&icon.width())
            || !(8.0..=22.0).contains(&icon.height())
        {
            return None;
        }
        let top = (icon.top() - 8.0).max(header.top());
        let bottom = (icon.bottom() + 8.0).min(header.bottom());
        if icon.left() <= header.left() + 24.0 {
            Some(egui::Rect::from_min_max(
                egui::pos2(header.left(), top),
                egui::pos2((icon.right() + 27.0).min(header.right()), bottom),
            ))
        } else if icon.right() >= header.right() - 24.0 {
            Some(egui::Rect::from_min_max(
                egui::pos2((icon.left() - 27.0).max(header.left()), top),
                egui::pos2(header.right(), bottom),
            ))
        } else {
            None
        }
    }

    fn collect_text_shapes(shapes: &[egui::epaint::ClippedShape]) -> String {
        let mut out = String::new();
        fn visit(shape: &egui::Shape, buf: &mut String) {
            match shape {
                egui::Shape::Text(text) => {
                    buf.push_str(text.galley.text());
                    buf.push('\n');
                }
                egui::Shape::Vec(items) => {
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

    #[test]
    fn highlighter_toolbar_stays_single_row_at_1280() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        let _ = app
            .session
            .execute("tool.select", &json!({ "tool": "Highlighter" }));

        let ctx = egui::Context::default();
        let mut rect = egui::Rect::NOTHING;
        for _ in 0..2 {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(1280.0, 800.0),
                )),
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                crate::theme::apply_light_visuals(ui.ctx());
                rect = show_inner(&mut app, ui);
            });
            out.drop_without_applying_deltas();
        }
        assert!(
            rect.height() <= 56.0,
            "expected single-row highlighter toolbar at width 1280, got height {:.1}",
            rect.height()
        );
    }

    #[test]
    fn toolbar_uses_single_row_at_1280_and_hides_preset_dropdown() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);

        for width in [1280.0_f32, 1440.0, 1920.0] {
            let ctx = egui::Context::default();
            let mut rect = egui::Rect::NOTHING;
            let mut last_texts = String::new();
            for _ in 0..2 {
                let raw = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        Vec2::new(width, 800.0),
                    )),
                    ..Default::default()
                };
                let out = ctx.run_ui(raw, |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    rect = show_inner(&mut app, ui);
                });
                last_texts = collect_text_shapes(&out.shapes);
                out.drop_without_applying_deltas();
            }
            assert!(
                rect.height() >= 44.0 && rect.height() <= 56.0,
                "expected enlarged single-row toolbar at width {width}, got height {:.1}",
                rect.height()
            );
            assert!(
                !last_texts.contains("Everyday Fountain"),
                "top toolbar must not show preset selector dropdown, rendered text:\n{last_texts}"
            );
            assert!(
                !last_texts.contains("1/1"),
                "top toolbar must not show inline page counter, rendered text:\n{last_texts}"
            );
            assert!(!last_texts.contains("Library"));
            assert!(!last_texts.contains("Settings"));
            assert!(!last_texts.contains(&app.session.doc.title));
        }

        // Narrow window gracefully wraps instead of clipping off-screen.
        let ctx = egui::Context::default();
        let mut narrow_rect = egui::Rect::NOTHING;
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                Vec2::new(720.0, 560.0),
            )),
            ..Default::default()
        };
        let out = ctx.run_ui(raw, |ui| {
            crate::theme::apply_light_visuals(ui.ctx());
            narrow_rect = show_inner(&mut app, ui);
        });
        assert!(narrow_rect.height() > 56.0);
        assert!(narrow_rect.width() <= 720.5);
        out.drop_without_applying_deltas();
    }

    #[test]
    fn notebook_edge_button_is_icon_only_regardless_of_title_length() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);

        let measure_toolbar = |app: &mut PaperCraftApp| -> (egui::Rect, Vec<String>) {
            let ctx = egui::Context::default();
            let mut rect = egui::Rect::NOTHING;
            let mut rendered_rows = Vec::new();
            for _ in 0..2 {
                let raw = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        Vec2::new(1280.0, 800.0),
                    )),
                    ..Default::default()
                };
                let out = ctx.run_ui(raw, |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    rect = show_inner(app, ui);
                });
                rendered_rows.clear();
                fn collect_rows(shape: &egui::Shape, out: &mut Vec<String>) {
                    match shape {
                        egui::Shape::Text(text) => {
                            let s: String = text
                                .galley
                                .rows
                                .iter()
                                .flat_map(|r| r.row.glyphs.iter().map(|g| g.chr))
                                .collect();
                            out.push(s);
                        }
                        egui::Shape::Vec(items) => {
                            for s in items {
                                collect_rows(s, out);
                            }
                        }
                        _ => {}
                    }
                }
                for clipped in &out.shapes {
                    collect_rows(&clipped.shape, &mut rendered_rows);
                }
                out.drop_without_applying_deltas();
            }
            (rect, rendered_rows)
        };

        app.session
            .execute("notebook.rename", &json!({ "title": "Math" }))
            .unwrap();
        let (short_rect, short_rows) = measure_toolbar(&mut app);
        assert!(short_rect.height() <= 56.0);
        assert!(!short_rows.iter().any(|row| row == "Math"));

        app.session
            .execute(
                "notebook.rename",
                &json!({
                    "title": "Mathsssssssssssssssssssssssssssssssssssssssssssssssssssssssss"
                }),
            )
            .unwrap();
        let (long_rect, long_rows) = measure_toolbar(&mut app);
        assert!(long_rect.height() <= 56.0);
        assert!(!long_rows.iter().any(|row| row.starts_with("Math")));
    }

    #[test]
    fn sidebar_edge_buttons_are_flush_and_notebook_precedes_read_only() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        app.session
            .execute("notebook.rename", &json!({ "title": "Calculus Notes" }))
            .unwrap();

        let render_toolbar = |app: &mut PaperCraftApp, width: f32, height: f32| {
            let ctx = egui::Context::default();
            let mut header_rect = egui::Rect::NOTHING;
            let mut texts: Vec<(String, egui::Rect)> = Vec::new();
            let mut edge_tabs: Vec<egui::Rect> = Vec::new();
            let mut square_btns: Vec<egui::Rect> = Vec::new();
            for step in 0..2 {
                let raw = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        Vec2::new(width, height),
                    )),
                    time: Some(f64::from(step) * 0.05),
                    ..Default::default()
                };
                let out = ctx.run_ui(raw, |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    header_rect = show_inner(app, ui);
                });
                texts.clear();
                edge_tabs.clear();
                square_btns.clear();
                fn scan(
                    shape: &egui::Shape,
                    header: egui::Rect,
                    texts: &mut Vec<(String, egui::Rect)>,
                    tabs: &mut Vec<egui::Rect>,
                    squares: &mut Vec<egui::Rect>,
                ) {
                    match shape {
                        egui::Shape::Text(text) => {
                            let r = text.visual_bounding_rect();
                            if header.contains(r.center()) {
                                texts.push((text.galley.text().to_string(), r));
                            }
                        }
                        egui::Shape::Rect(rs)
                            if (rs.rect.height() - TOOLBAR_ROW_HEIGHT).abs() <= 0.5
                                && (rs.corner_radius.ne >= 14 || rs.corner_radius.nw >= 14) =>
                        {
                            tabs.push(rs.rect);
                        }
                        egui::Shape::Rect(rs)
                            if (rs.rect.height() - TOOLBAR_ROW_HEIGHT).abs() <= 0.5
                                && (rs.rect.width() - TOOLBAR_ROW_HEIGHT).abs() <= 0.5 =>
                        {
                            squares.push(rs.rect);
                        }
                        egui::Shape::Path(path) if path.closed => {
                            let r = path.visual_bounding_rect();
                            if (r.height() - TOOLBAR_ROW_HEIGHT).abs() <= 0.6
                                && (r.width() - TOOLBAR_ROW_HEIGHT).abs() <= 0.6
                            {
                                squares.push(r);
                            }
                        }
                        egui::Shape::Mesh(mesh) => {
                            if let Some(tab) = edge_tab_from_icon_bounds(mesh.calc_bounds(), header)
                            {
                                tabs.push(tab);
                            }
                        }
                        egui::Shape::Vec(items) => {
                            for item in items {
                                scan(item, header, texts, tabs, squares);
                            }
                        }
                        _ => {}
                    }
                }
                for clipped in &out.shapes {
                    scan(
                        &clipped.shape,
                        header_rect,
                        &mut texts,
                        &mut edge_tabs,
                        &mut square_btns,
                    );
                }
                out.drop_without_applying_deltas();
            }
            (ctx, header_rect, texts, edge_tabs, square_btns)
        };

        let (ctx, header_rect, texts, edge_tabs, square_btns) =
            render_toolbar(&mut app, 1280.0, 800.0);
        assert!(
            !texts.iter().any(|(label, _)| matches!(
                label.as_str(),
                "Calculus Notes" | "Library" | "Read-Only" | "Settings"
            )),
            "expected icon-only toolbar buttons without text labels, got {texts:?}"
        );

        let left_tab = edge_tabs
            .iter()
            .min_by(|a, b| a.left().total_cmp(&b.left()))
            .copied()
            .expect("left sidebar edge tab rect");
        let right_tab = edge_tabs
            .iter()
            .max_by(|a, b| a.right().total_cmp(&b.right()))
            .copied()
            .expect("right sidebar edge tab rect");
        let read_only_rect = square_btns
            .iter()
            .filter(|r| r.left() > left_tab.right())
            .min_by(|a, b| a.left().total_cmp(&b.left()))
            .copied()
            .expect("Read-Only lock button right of left edge tab");
        assert!(
            left_tab.center().x < read_only_rect.center().x,
            "expected Notebook edge button ({:.1}) to the left of Read-Only ({:.1})",
            left_tab.center().x,
            read_only_rect.center().x
        );
        assert!(
            (left_tab.left() - header_rect.left()).abs() <= 2.5,
            "expected left edge tab flush to header left ({:.1}), got {:.1}",
            header_rect.left(),
            left_tab.left()
        );
        assert!(
            (right_tab.right() - header_rect.right()).abs() <= 2.5,
            "expected right edge tab flush to header right ({:.1}), got {:.1}",
            header_rect.right(),
            right_tab.right()
        );

        let click_at = |pt: egui::Pos2, app: &mut PaperCraftApp| {
            for (pressed, time) in [(true, 0.20), (false, 0.25)] {
                let raw = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        Vec2::new(1280.0, 800.0),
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
                };
                let out = ctx.run_ui(raw, |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    let _ = show_inner(app, ui);
                });
                out.drop_without_applying_deltas();
            }
        };

        assert!(!app.session.is_read_only());
        click_at(read_only_rect.center(), &mut app);
        assert!(app.session.is_read_only());
        // Read-Only hides the chrome; the full-app reveal-flow test covers
        // restoring it before using the lock button again.
        set_editor_read_only(&mut app, false);
        assert!(!app.session.is_read_only());

        let was_pages_open = app.view.pages_sidebar_open;
        click_at(left_tab.center(), &mut app);
        assert_ne!(app.view.pages_sidebar_open, was_pages_open);

        let was_inspector_open = app.view.inspector_open;
        click_at(right_tab.center(), &mut app);
        assert_ne!(app.view.inspector_open, was_inspector_open);

        // Narrow viewport wraps below, while top row keeps edge buttons flush left/right.
        let (_, narrow_header, _, narrow_tabs, narrow_squares) =
            render_toolbar(&mut app, 720.0, 560.0);
        assert!(narrow_header.height() > 56.0);
        let narrow_left = narrow_tabs
            .iter()
            .min_by(|a, b| a.left().total_cmp(&b.left()))
            .copied()
            .expect("narrow left edge tab");
        let narrow_right = narrow_tabs
            .iter()
            .max_by(|a, b| a.right().total_cmp(&b.right()))
            .copied()
            .expect("narrow right edge tab");
        let narrow_lib = narrow_squares
            .iter()
            .filter(|r| r.top() < narrow_left.bottom() && r.left() > narrow_left.right())
            .min_by(|a, b| a.left().total_cmp(&b.left()))
            .copied()
            .expect("narrow Library icon button");
        assert!(narrow_left.center().x < narrow_lib.center().x);
        assert!((narrow_left.left() - narrow_header.left()).abs() <= 2.5);
        assert!((narrow_right.right() - narrow_header.right()).abs() <= 2.5);
    }

    #[test]
    fn fullscreen_button_next_to_read_only_toggles_desktop_viewport_and_f11_shortcut() {
        fn find_left_zone_buttons(
            shapes: &[egui::epaint::ClippedShape],
            header: egui::Rect,
        ) -> (egui::Rect, egui::Rect, egui::Rect) {
            let mut tabs = Vec::new();
            let mut squares = Vec::new();
            fn visit(
                shape: &egui::Shape,
                header: egui::Rect,
                tabs: &mut Vec<egui::Rect>,
                squares: &mut Vec<egui::Rect>,
            ) {
                match shape {
                    egui::Shape::Rect(rs)
                        if header.contains(rs.rect.center())
                            && (rs.rect.height() - TOOLBAR_ROW_HEIGHT).abs() <= 0.5 =>
                    {
                        if rs.corner_radius.ne >= 14 || rs.corner_radius.nw >= 14 {
                            tabs.push(rs.rect);
                        } else if (rs.rect.width() - TOOLBAR_ROW_HEIGHT).abs() <= 0.5 {
                            squares.push(rs.rect);
                        }
                    }
                    egui::Shape::Path(path) if path.closed => {
                        let r = path.visual_bounding_rect();
                        if header.contains(r.center())
                            && (r.height() - TOOLBAR_ROW_HEIGHT).abs() <= 0.6
                            && (r.width() - TOOLBAR_ROW_HEIGHT).abs() <= 0.6
                        {
                            squares.push(r);
                        }
                    }
                    egui::Shape::Mesh(mesh) => {
                        let bounds = mesh.calc_bounds();
                        if let Some(tab) = edge_tab_from_icon_bounds(bounds, header) {
                            tabs.push(tab);
                        }
                    }
                    egui::Shape::Vec(items) => {
                        for item in items {
                            visit(item, header, tabs, squares);
                        }
                    }
                    _ => {}
                }
            }
            for c in shapes {
                visit(&c.shape, header, &mut tabs, &mut squares);
            }
            let left_tab = tabs
                .into_iter()
                .filter(|tab| tab.center().x < header.center().x)
                .max_by(|a, b| a.bottom().total_cmp(&b.bottom()))
                .expect("left edge tab");
            let mut right_of_tab: Vec<egui::Rect> = squares
                .into_iter()
                .filter(|r| r.left() > left_tab.right() && r.center().x < 240.0)
                .collect();
            right_of_tab.sort_by(|a, b| a.left().total_cmp(&b.left()));
            assert!(
                right_of_tab.len() >= 2,
                "expected Read-Only and Fullscreen buttons right of Notebook tab, got {right_of_tab:?}"
            );
            (left_tab, right_of_tab[0], right_of_tab[1])
        }

        fn button_texture(
            shapes: &[egui::epaint::ClippedShape],
            rect: egui::Rect,
        ) -> Option<egui::TextureId> {
            fn visit(shape: &egui::Shape, rect: egui::Rect) -> Option<egui::TextureId> {
                match shape {
                    egui::Shape::Mesh(m) if m.vertices.len() == 4 && m.indices.len() == 6 => {
                        let b = egui::Rect::from_points(&[
                            m.vertices[0].pos,
                            m.vertices[1].pos,
                            m.vertices[2].pos,
                            m.vertices[3].pos,
                        ]);
                        (b.is_positive() && rect.contains(b.center())).then_some(m.texture_id)
                    }
                    egui::Shape::Vec(items) => items.iter().find_map(|s| visit(s, rect)),
                    _ => None,
                }
            }
            shapes.iter().find_map(|c| visit(&c.shape, rect))
        }

        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);

        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 800.0);
        let mut time = 0.0_f64;
        let shapes_init = step_toolbar_frames(&ctx, &mut app, &mut time, 3);
        let (left_tab, read_only_rect, fs_rect) = find_left_zone_buttons(
            &shapes_init,
            app.view.motion.toolbar_auto_hide.last_toolbar_rect,
        );
        assert!(left_tab.right() < read_only_rect.left());
        assert!(read_only_rect.right() < fs_rect.left());
        assert!(
            fs_rect.left() - read_only_rect.right() <= 6.0,
            "Fullscreen button {fs_rect:?} should sit right next to Read-Only {read_only_rect:?}"
        );
        let enter_tex = button_texture(&shapes_init, fs_rect).expect("Fullscreen icon texture");

        // Click Fullscreen -> emits ViewportCommand::Fullscreen(true) and switches icon to ExitFullscreen.
        let mut commands = Vec::new();
        for pressed in [true, false] {
            time += 0.04;
            let mut raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, viewport)),
                time: Some(time),
                events: vec![
                    egui::Event::PointerMoved(fs_rect.center()),
                    egui::Event::PointerButton {
                        pos: fs_rect.center(),
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                ..Default::default()
            };
            raw.viewports.insert(
                egui::ViewportId::ROOT,
                egui::ViewportInfo {
                    fullscreen: Some(false),
                    ..Default::default()
                },
            );
            let out = ctx.run_ui(raw, |ui| app.show_ui(ui));
            if let Some(vo) = out.viewport_output.get(&egui::ViewportId::ROOT) {
                commands.extend(vo.commands.iter().cloned());
            }
            out.drop_without_applying_deltas();
        }
        assert!(
            commands
                .iter()
                .any(|c| matches!(c, egui::ViewportCommand::Fullscreen(true))),
            "expected ViewportCommand::Fullscreen(true), got {commands:?}"
        );

        // Reflect OS viewport entering fullscreen -> icon updates to ExitFullscreen; clicking exits.
        let mut shapes_fs = Vec::new();
        for _ in 0..2 {
            time += 0.04;
            let mut raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, viewport)),
                time: Some(time),
                ..Default::default()
            };
            raw.viewports.insert(
                egui::ViewportId::ROOT,
                egui::ViewportInfo {
                    fullscreen: Some(true),
                    ..Default::default()
                },
            );
            let out = ctx.run_ui(raw, |ui| app.show_ui(ui));
            shapes_fs = out.shapes.clone();
            out.drop_without_applying_deltas();
        }
        let exit_tex = button_texture(&shapes_fs, fs_rect).expect("ExitFullscreen icon texture");
        assert_ne!(
            enter_tex, exit_tex,
            "entering fullscreen must swap icon to ExitFullscreen"
        );

        let mut exit_commands = Vec::new();
        for pressed in [true, false] {
            time += 0.04;
            let mut raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, viewport)),
                time: Some(time),
                events: vec![
                    egui::Event::PointerMoved(fs_rect.center()),
                    egui::Event::PointerButton {
                        pos: fs_rect.center(),
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                ..Default::default()
            };
            raw.viewports.insert(
                egui::ViewportId::ROOT,
                egui::ViewportInfo {
                    fullscreen: Some(true),
                    ..Default::default()
                },
            );
            let out = ctx.run_ui(raw, |ui| app.show_ui(ui));
            if let Some(vo) = out.viewport_output.get(&egui::ViewportId::ROOT) {
                exit_commands.extend(vo.commands.iter().cloned());
            }
            out.drop_without_applying_deltas();
        }
        assert!(
            exit_commands
                .iter()
                .any(|c| matches!(c, egui::ViewportCommand::Fullscreen(false))),
            "expected ViewportCommand::Fullscreen(false), got {exit_commands:?}"
        );

        // Pressing F11 toggles fullscreen via keyboard shortcut across Editor and Home.
        time += 0.05;
        let out_f11 = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, viewport)),
                time: Some(time),
                predicted_dt: 0.05,
                events: vec![egui::Event::Key {
                    key: egui::Key::F11,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                ..Default::default()
            },
            |ui| app.show_ui(ui),
        );
        let f11_commands: Vec<egui::ViewportCommand> = out_f11
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .map(|vo| vo.commands.clone())
            .unwrap_or_default();
        out_f11.drop_without_applying_deltas();
        assert!(
            f11_commands
                .iter()
                .any(|c| matches!(c, egui::ViewportCommand::Fullscreen(true))),
            "expected F11 shortcut to request desktop fullscreen, got {f11_commands:?}"
        );
    }

    #[test]
    fn fullscreen_button_delegates_to_platform_hooks_and_respects_unsupported_browsers() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

        let supported = Arc::new(AtomicBool::new(true));
        let active = Arc::new(AtomicBool::new(false));
        let set_calls = Arc::new(AtomicUsize::new(0));

        let sup_r = Arc::clone(&supported);
        let act_r = Arc::clone(&active);
        let act_w = Arc::clone(&active);
        let calls_w = Arc::clone(&set_calls);

        let hooks = crate::PlatformHooks {
            fullscreen_supported: Some(Box::new(move || sup_r.load(Ordering::Relaxed))),
            is_fullscreen: Some(Box::new(move || act_r.load(Ordering::Relaxed))),
            set_fullscreen: Some(Box::new(move |next| {
                calls_w.fetch_add(1, Ordering::Relaxed);
                act_w.store(next, Ordering::Relaxed);
            })),
            ..crate::PlatformHooks::default()
        };

        let mut app = PaperCraftApp::new(papercraft_engine::Session::default(), hooks);
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);

        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 800.0);
        let mut time = 0.0_f64;
        let shapes = step_toolbar_frames(&ctx, &mut app, &mut time, 3);

        // Locate the Fullscreen button (second square button to the right of the left edge tab).
        let toolbar_rect = app.view.motion.toolbar_auto_hide.last_toolbar_rect;
        let mut squares = Vec::new();
        for c in &shapes {
            let rect_opt = match &c.shape {
                egui::Shape::Rect(rs) => Some(rs.rect),
                egui::Shape::Path(path) if path.closed => Some(path.visual_bounding_rect()),
                _ => None,
            };
            if let Some(r) = rect_opt
                && toolbar_rect.contains(r.center())
                && (r.height() - TOOLBAR_ROW_HEIGHT).abs() <= 0.6
                && (r.width() - TOOLBAR_ROW_HEIGHT).abs() <= 0.6
                && r.center().x > 55.0
                && r.center().x < 240.0
            {
                squares.push(r);
            }
        }
        squares.sort_by(|a, b| a.left().total_cmp(&b.left()));
        assert!(squares.len() >= 2);
        let fs_pos = squares[1].center();

        // 1. Clicking enters fullscreen via PlatformHooks without emitting ViewportCommand::Fullscreen.
        let mut emitted_vp_fs = false;
        for pressed in [true, false] {
            time += 0.04;
            let full = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, viewport)),
                    time: Some(time),
                    predicted_dt: 0.04,
                    events: vec![
                        egui::Event::PointerMoved(fs_pos),
                        egui::Event::PointerButton {
                            pos: fs_pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |ui| app.show_ui(ui),
            );
            if full
                .viewport_output
                .get(&egui::ViewportId::ROOT)
                .is_some_and(|vo| {
                    vo.commands
                        .iter()
                        .any(|c| matches!(c, egui::ViewportCommand::Fullscreen(_)))
                })
            {
                emitted_vp_fs = true;
            }
            full.drop_without_applying_deltas();
        }
        assert!(active.load(Ordering::Relaxed));
        assert_eq!(set_calls.load(Ordering::Relaxed), 1);
        assert!(
            !emitted_vp_fs,
            "platform-hook fullscreen (Web/Android) must not emit unsupported ViewportCommand::Fullscreen"
        );

        // 2. Clicking again exits fullscreen via PlatformHooks.
        click_toolbar_pos(&ctx, &mut app, &mut time, fs_pos);
        assert!(!active.load(Ordering::Relaxed));
        assert_eq!(set_calls.load(Ordering::Relaxed), 2);

        // 3. When platform reports fullscreen unsupported (e.g. restricted iframe/iOS Safari), button is disabled.
        supported.store(false, Ordering::Relaxed);
        let _ = step_toolbar_frames(&ctx, &mut app, &mut time, 2);
        click_toolbar_pos(&ctx, &mut app, &mut time, fs_pos);
        assert!(!active.load(Ordering::Relaxed));
        assert_eq!(set_calls.load(Ordering::Relaxed), 2);
    }

    fn find_fullscreen_toolbar_button_pos(
        shapes: &[egui::epaint::ClippedShape],
        toolbar_rect: egui::Rect,
    ) -> egui::Pos2 {
        let mut squares = Vec::new();
        for c in shapes {
            let rect_opt = match &c.shape {
                egui::Shape::Rect(rs) => Some(rs.rect),
                egui::Shape::Path(path) if path.closed => Some(path.visual_bounding_rect()),
                _ => None,
            };
            if let Some(r) = rect_opt
                && toolbar_rect.contains(r.center())
                && (r.height() - TOOLBAR_ROW_HEIGHT).abs() <= 0.6
                && (r.width() - TOOLBAR_ROW_HEIGHT).abs() <= 0.6
                && r.center().x > 55.0
                && r.center().x < 240.0
            {
                squares.push(r);
            }
        }
        squares.sort_by(|a, b| a.left().total_cmp(&b.left()));
        assert!(squares.len() >= 2);
        squares[1].center()
    }

    fn hold_fullscreen_button_to_toggle_auto_hide(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        viewport: Vec2,
        time: &mut f64,
        fs_pos: egui::Pos2,
    ) -> Vec<egui::epaint::ClippedShape> {
        let mut saw_ring_progress = false;
        let mut saw_ring_fade = false;
        let mut last_shapes = Vec::new();
        for step in 0..9 {
            *time += 0.08;
            let events = if step == 0 {
                vec![
                    egui::Event::PointerMoved(fs_pos),
                    egui::Event::PointerButton {
                        pos: fs_pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                ]
            } else {
                Vec::new()
            };
            let (shapes, _) = step_editor_frame(ctx, app, viewport, *time, 0.08, events);
            last_shapes = shapes;
            if app.view.motion.fullscreen_hold.ring_progress() > 0.15 {
                saw_ring_progress = true;
            }
            if app.view.motion.fullscreen_hold.is_ring_fading() {
                saw_ring_fade = true;
            }
        }
        assert!(
            saw_ring_progress,
            "holding Fullscreen button must advance radial progress ring"
        );
        assert!(
            saw_ring_fade,
            "completing Fullscreen hold must smoothly fade out the progress ring"
        );
        last_shapes
    }

    fn collapse_auto_hide_toolbar_to_reveal_handle(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        viewport: Vec2,
        time: &mut f64,
    ) -> Vec<egui::epaint::ClippedShape> {
        let mut hidden_shapes = Vec::new();
        let mut prev_reveal = app.view.motion.toolbar_auto_hide.reveal;
        let mut prev_bottom = app.view.motion.toolbar_auto_hide.last_toolbar_rect.bottom();
        for step in 0..10 {
            *time += 0.08;
            let (shapes, _) = step_editor_frame(
                ctx,
                app,
                viewport,
                *time,
                0.08,
                vec![egui::Event::PointerMoved(egui::pos2(640.0, 420.0))],
            );
            let cur_reveal = app.view.motion.toolbar_auto_hide.reveal;
            assert!(
                cur_reveal <= prev_reveal + 1e-4,
                "auto-hide collapse must be monotonic on step {step} (prev={prev_reveal}, cur={cur_reveal})"
            );
            let cur_rect = app.view.motion.toolbar_auto_hide.last_toolbar_rect;
            if rect_is_valid(cur_rect) {
                assert!(
                    cur_rect.bottom() <= prev_bottom + 1.0,
                    "toolbar bottom must not jump down during collapse step {step} (prev={prev_bottom}, cur={})",
                    cur_rect.bottom()
                );
                prev_bottom = cur_rect.bottom();
            }
            prev_reveal = cur_reveal;
            hidden_shapes = shapes;
        }
        hidden_shapes
    }

    #[test]
    fn fullscreen_button_hold_and_right_click_toggle_auto_hide_with_toast_and_reveal_pill() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
        app.view.pages_sidebar_open = false;
        app.view.inspector_open = false;

        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 800.0);
        let mut time = 0.1_f64;
        let shapes_init = step_toolbar_frames(&ctx, &mut app, &mut time, 3);
        let toolbar_rect = app.view.motion.toolbar_auto_hide.last_toolbar_rect;
        let fs_pos = find_fullscreen_toolbar_button_pos(&shapes_init, toolbar_rect);

        // 1. Press and hold for ~0.5s: ring progresses mid-hold, then toggles Auto-hide ON with toast
        //    and transitions into a smooth ring fade-out instead of snapping to 0.
        let last_shapes =
            hold_fullscreen_button_to_toggle_auto_hide(&ctx, &mut app, viewport, &mut time, fs_pos);
        assert!(
            app.session.prefs.toolbar_auto_hide,
            "0.5s hold must enable Auto-hide toolbar"
        );
        assert!(
            !app.is_fullscreen(&ctx),
            "holding to toggle Auto-hide must not toggle fullscreen"
        );
        let toast_text = collect_text_shapes(&last_shapes);
        assert!(
            toast_text.contains("Auto-hide: On"),
            "enabling Auto-hide via hold must render confirmation pill, got {toast_text:?}"
        );

        // Release pointer after hold must not trigger fullscreen.
        time += 0.04;
        let _ = step_editor_frame(
            &ctx,
            &mut app,
            viewport,
            time,
            0.04,
            vec![egui::Event::PointerButton {
                pos: fs_pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(!app.is_fullscreen(&ctx));

        // 2. Moving to canvas collapses toolbar monotonically (no bounce or height jump on
        //    static -> sliding handoff) and shows the minimal icon-only reveal tab (no text label).
        let hidden_shapes =
            collapse_auto_hide_toolbar_to_reveal_handle(&ctx, &mut app, viewport, &mut time);
        assert!(app.view.motion.toolbar_auto_hide.reveal <= 0.001);
        assert!(
            rect_is_valid(app.view.motion.toolbar_auto_hide.last_handle_rect),
            "collapsed auto-hide handle tab must remain clickable at the top edge"
        );
        let hidden_text = collect_text_shapes(&hidden_shapes);
        assert!(
            !hidden_text.contains("Show toolbar"),
            "collapsed top auto-hide handle must stay minimal chevron-only without text, got {hidden_text:?}"
        );

        // 3. Click the reveal tab to reopen, then right-click Fullscreen to turn Auto-hide OFF.
        let handle_center = app.view.motion.toolbar_auto_hide.last_handle_rect.center();
        let _ = click_toolbar_pos(&ctx, &mut app, &mut time, handle_center);
        for _ in 0..6 {
            time += 0.08;
            let _ = step_editor_frame(&ctx, &mut app, viewport, time, 0.08, Vec::new());
        }
        assert!(app.view.motion.toolbar_auto_hide.reveal >= 0.99);

        let off_shapes = right_click_toolbar_pos(&ctx, &mut app, viewport, &mut time, fs_pos);
        assert!(
            !app.session.prefs.toolbar_auto_hide,
            "desktop right-click on Fullscreen button must disable Auto-hide toolbar"
        );
        assert!(!app.is_fullscreen(&ctx));
        assert!(
            find_popover_text(&off_shapes, "Toolbar Position").is_none(),
            "right-clicking Fullscreen button must not open the Toolbar Position context menu"
        );
        let off_text = collect_text_shapes(&off_shapes);
        assert!(
            off_text.contains("Auto-hide: Off"),
            "disabling Auto-hide via right-click must render confirmation pill, got {off_text:?}"
        );
        for _ in 0..4 {
            time += 0.08;
            let _ = step_editor_frame(
                &ctx,
                &mut app,
                viewport,
                time,
                0.08,
                vec![egui::Event::PointerMoved(egui::pos2(640.0, 420.0))],
            );
            assert!(
                (app.view.motion.toolbar_auto_hide.reveal - 1.0).abs() < 0.001,
                "disabling Auto-hide must keep toolbar steadily open without any hide pulse"
            );
        }
    }

    #[test]
    fn fullscreen_hold_drag_out_after_activating_auto_hide_collapses_without_flicker() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
        app.view.pages_sidebar_open = true;
        app.view.inspector_open = false;

        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 800.0);
        let mut time = 0.1_f64;
        let shapes_init = step_toolbar_frames(&ctx, &mut app, &mut time, 3);
        let toolbar_rect = app.view.motion.toolbar_auto_hide.last_toolbar_rect;
        let fs_pos = find_fullscreen_toolbar_button_pos(&shapes_init, toolbar_rect);

        // Hold Fullscreen button until Auto-hide activates, keeping primary pointer pressed.
        let _ =
            hold_fullscreen_button_to_toggle_auto_hide(&ctx, &mut app, viewport, &mut time, fs_pos);
        assert!(app.session.prefs.toolbar_auto_hide);

        // Drag smoothly out of the toolbar (including slight border jitter right outside the edge)
        // while still holding the primary mouse/stylus button down.
        let bottom = toolbar_rect.bottom();
        let drag_ys = [
            fs_pos.y + 10.0,
            bottom - 2.0,
            bottom + 6.0,
            bottom + 3.0, // subtle 3px jitter near bottom edge must not re-open toolbar
            bottom + 14.0,
            bottom + 40.0,
            bottom + 80.0,
            bottom + 120.0,
        ];
        let mut started_hiding = false;
        let mut prev_reveal = app.view.motion.toolbar_auto_hide.reveal;
        for step in 0..24 {
            let y = drag_ys[step.min(drag_ys.len() - 1)];
            let dt = 0.016_f32;
            time += f64::from(dt);
            let _ = step_editor_frame(
                &ctx,
                &mut app,
                viewport,
                time,
                dt,
                vec![egui::Event::PointerMoved(egui::pos2(fs_pos.x, y))],
            );
            assert!(
                app.session.prefs.toolbar_auto_hide,
                "dragging out while pressed must never double-toggle Auto-hide"
            );
            let cur_reveal = app.view.motion.toolbar_auto_hide.reveal;
            if cur_reveal < 0.999 {
                started_hiding = true;
            }
            if started_hiding {
                assert!(
                    cur_reveal <= prev_reveal + 1e-4,
                    "auto-hide toolbar flickered back open during drag-out on step {step} (prev={prev_reveal}, cur={cur_reveal})"
                );
            }
            prev_reveal = cur_reveal;
        }
        assert!(
            app.view.motion.toolbar_auto_hide.reveal <= 0.001,
            "toolbar must finish collapsing smoothly when pointer is dragged out after hold activation"
        );
        assert!(!app.view.motion.fullscreen_hold.is_pointer_engaged());

        // Release pointer outside the toolbar afterwards: must not toggle fullscreen.
        time += 0.016;
        let _ = step_editor_frame(
            &ctx,
            &mut app,
            viewport,
            time,
            0.016,
            vec![egui::Event::PointerButton {
                pos: egui::pos2(fs_pos.x, bottom + 120.0),
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(!app.is_fullscreen(&ctx));
        assert!(!app.view.motion.fullscreen_hold.press_consumed);
    }

    #[test]
    fn fullscreen_toggle_while_auto_hide_active_does_not_bounce_toolbar_during_viewport_resize() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
        app.view.pages_sidebar_open = false;
        app.view.inspector_open = false;

        let ctx = egui::Context::default();
        let windowed = Vec2::new(1280.0, 800.0);
        let fullscreen_vp = Vec2::new(1920.0, 1080.0);
        let mut time = 0.1_f64;
        let shapes_init = step_toolbar_frames(&ctx, &mut app, &mut time, 3);
        let toolbar_rect = app.view.motion.toolbar_auto_hide.last_toolbar_rect;
        let mut squares = Vec::new();
        for c in &shapes_init {
            let rect_opt = match &c.shape {
                egui::Shape::Rect(rs) => Some(rs.rect),
                egui::Shape::Path(path) if path.closed => Some(path.visual_bounding_rect()),
                _ => None,
            };
            if let Some(r) = rect_opt
                && toolbar_rect.contains(r.center())
                && (r.height() - TOOLBAR_ROW_HEIGHT).abs() <= 0.6
                && (r.width() - TOOLBAR_ROW_HEIGHT).abs() <= 0.6
                && r.center().x > 55.0
                && r.center().x < 240.0
            {
                squares.push(r);
            }
        }
        squares.sort_by(|a, b| a.left().total_cmp(&b.left()));
        assert!(squares.len() >= 2);
        let fs_pos = squares[1].center();

        // Enable Auto-hide via right-click (first time toast renders) — must stay enabled and steady.
        let _ = right_click_toolbar_pos(&ctx, &mut app, windowed, &mut time, fs_pos);
        assert!(app.session.prefs.toolbar_auto_hide);
        assert!(app.view.motion.toolbar_auto_hide.prev_enabled);

        // Quick-click Fullscreen button to enter fullscreen, then simulate OS viewport resize +
        // transient PointerGone / shifted canvas cursor frames.
        let _ = click_toolbar_pos(&ctx, &mut app, &mut time, fs_pos);
        for step in 0..4 {
            time += 0.06;
            let events = if step == 0 {
                vec![egui::Event::PointerGone]
            } else {
                vec![egui::Event::PointerMoved(egui::pos2(fs_pos.x, 120.0))]
            };
            let _ = step_editor_frame(&ctx, &mut app, fullscreen_vp, time, 0.06, events);
            assert!(
                app.view.motion.toolbar_auto_hide.reveal >= 0.99,
                "toolbar must stay steady during fullscreen viewport resize step {step}, got reveal={}",
                app.view.motion.toolbar_auto_hide.reveal
            );
        }

        // Once the resize settle window ends with pointer on canvas, collapse must be monotonic.
        let mut prev_reveal = app.view.motion.toolbar_auto_hide.reveal;
        for step in 0..12 {
            time += 0.08;
            let _ = step_editor_frame(
                &ctx,
                &mut app,
                fullscreen_vp,
                time,
                0.08,
                vec![egui::Event::PointerMoved(egui::pos2(640.0, 420.0))],
            );
            let cur_reveal = app.view.motion.toolbar_auto_hide.reveal;
            assert!(
                cur_reveal <= prev_reveal + 1e-4,
                "post-fullscreen collapse must be strictly monotonic on step {step} (prev={prev_reveal}, cur={cur_reveal})"
            );
            prev_reveal = cur_reveal;
        }
        assert!(app.view.motion.toolbar_auto_hide.reveal <= 0.001);
    }

    #[test]
    fn context_tray_shows_text_controls_including_line_and_letter_spacing_during_editing() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        crate::activate_select_tool(&mut app);
        app.view.text_insert_mode = true;
        app.view.text_editing = true;
        app.view.text_draft = "Sample".to_string();

        let ctx = egui::Context::default();
        let mut rendered = String::new();
        for frame in 0..2 {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(1280.0, 800.0),
                )),
                time: Some(f64::from(frame) * 0.05 + 0.1),
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                crate::theme::apply_light_visuals(ui.ctx());
                show(&mut app, ui);
            });
            rendered = collect_text_shapes(&out.shapes);
            out.drop_without_applying_deltas();
        }
        assert!(rendered.contains("Font"), "rendered:\n{rendered}");
        assert!(rendered.contains("Size"), "rendered:\n{rendered}");
        assert!(rendered.contains("Line "), "rendered:\n{rendered}");
        assert!(rendered.contains("1.20"), "rendered:\n{rendered}");
        assert!(rendered.contains("Letter "), "rendered:\n{rendered}");
        assert!(rendered.contains("0.0"), "rendered:\n{rendered}");
    }

    fn find_text_center_y(shapes: &[egui::epaint::ClippedShape], needle: &str) -> Option<f32> {
        fn visit(shape: &egui::epaint::Shape, needle: &str) -> Option<f32> {
            match shape {
                egui::epaint::Shape::Text(text) if text.galley.text().contains(needle) => {
                    Some(text.pos.y + text.galley.size().y * 0.5)
                }
                egui::epaint::Shape::Vec(children) => {
                    children.iter().find_map(|child| visit(child, needle))
                }
                _ => None,
            }
        }
        shapes.iter().find_map(|c| visit(&c.shape, needle))
    }

    #[test]
    fn context_tray_text_and_link_controls_vertically_align_single_and_wrapped() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        crate::activate_select_tool(&mut app);
        app.view.text_insert_mode = true;
        app.view.text_editing = true;
        app.view.text_draft = "Sample".to_string();
        app.view.text_link_editor_open = true;

        let ctx = egui::Context::default();
        let mut wide_shapes = Vec::new();
        for frame in 0..3 {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(1280.0, 800.0),
                )),
                time: Some(f64::from(frame) * 0.05 + 0.1),
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                crate::theme::apply_light_visuals(ui.ctx());
                show(&mut app, ui);
            });
            wide_shapes = out.shapes.clone();
            out.drop_without_applying_deltas();
        }

        let wide_labels = [
            "Font",
            "Sans",
            "Size",
            "24",
            "Line ",
            "Letter ",
            "Enter URL...",
            "Apply",
        ];
        assert!(
            find_text_center_y(&wide_shapes, "Math").is_none(),
            "did not expect separate Math modal button in text tray"
        );
        assert!(
            find_text_center_y(&wide_shapes, "Link").is_none(),
            "did not expect Link text label in icon-only button"
        );
        let wide_ys: Vec<(&str, f32)> = wide_labels
            .iter()
            .map(|label| {
                let y = find_text_center_y(&wide_shapes, label).unwrap_or_else(|| {
                    panic!(
                        "expected wide tray text {label:?}; rendered:\n{}",
                        collect_text_shapes(&wide_shapes)
                    )
                });
                (*label, y)
            })
            .collect();
        let min_y = wide_ys
            .iter()
            .map(|(_, y)| *y)
            .fold(f32::INFINITY, f32::min);
        let max_y = wide_ys
            .iter()
            .map(|(_, y)| *y)
            .fold(f32::NEG_INFINITY, f32::max);
        assert!(
            max_y - min_y <= 1.5,
            "single-row tray text centers should align within 1.5px, got {wide_ys:?}"
        );

        // Also check wrapped tray layout at a narrower viewport so first-row and wrapped-row
        // items each share a crisp horizontal centerline.
        let mut narrow_shapes = Vec::new();
        for frame in 0..2 {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(560.0, 800.0),
                )),
                time: Some(f64::from(frame) * 0.05 + 0.4),
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                crate::theme::apply_light_visuals(ui.ctx());
                show(&mut app, ui);
            });
            narrow_shapes = out.shapes.clone();
            out.drop_without_applying_deltas();
        }
        let font_y = find_text_center_y(&narrow_shapes, "Font").unwrap_or_else(|| {
            panic!(
                "Font label missing at 560px; rendered:\n{}",
                collect_text_shapes(&narrow_shapes)
            )
        });
        let sans_y = find_text_center_y(&narrow_shapes, "Sans").expect("Sans combo");
        let size_y = find_text_center_y(&narrow_shapes, "Size").expect("Size label");
        let px_y = find_text_center_y(&narrow_shapes, "24").expect("Size DragValue");
        assert!(
            (font_y - sans_y).abs() <= 1.5
                && (font_y - size_y).abs() <= 1.5
                && (size_y - px_y).abs() <= 1.5,
            "row 1 items should align: font={font_y}, sans={sans_y}, size={size_y}, px={px_y}"
        );
        let hint_y =
            find_text_center_y(&narrow_shapes, "Enter URL...").expect("Link TextEdit hint");
        let apply_y = find_text_center_y(&narrow_shapes, "Apply").expect("Apply button");
        assert!(
            (hint_y - apply_y).abs() <= 1.5,
            "link TextEdit hint and Apply button should align: hint={hint_y}, apply={apply_y}"
        );
    }

    #[test]
    fn toolbar_hides_style_favorites_star_and_stays_single_row_at_1280() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);

        let count_toolbar_shapes = |app: &mut PaperCraftApp| -> (egui::Rect, usize) {
            let ctx = egui::Context::default();
            let mut rect = egui::Rect::NOTHING;
            let mut shape_count = 0;
            for frame in 0..2 {
                let raw = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        Vec2::new(1280.0, 800.0),
                    )),
                    time: Some(f64::from(frame) * 0.05),
                    ..Default::default()
                };
                let out = ctx.run_ui(raw, |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    rect = show_inner(app, ui);
                });
                shape_count = out.shapes.len();
                out.drop_without_applying_deltas();
            }
            (rect, shape_count)
        };

        let (base_rect, base_shapes) = count_toolbar_shapes(&mut app);
        assert!(base_rect.height() <= 56.0);

        let tools = [
            ("FountainPen", 2.2, "#141923"),
            ("BallPen", 4.5, "#1D4ED8"),
            ("BrushPen", 8.0, "#DC2626"),
            ("Highlighter", 24.0, "#FACC15"),
            ("Pencil", 2.8, "#334155"),
            ("FountainPen", 3.5, "#059669"),
            ("BallPen", 1.8, "#7C3AED"),
            ("Pencil", 5.0, "#0F172A"),
        ];
        for (tool, size, hex) in tools {
            app.session
                .execute("tool.select", &json!({ "tool": tool }))
                .unwrap();
            app.session
                .execute(
                    "pen.setSettings",
                    &json!({ "kind": tool, "size": size, "color_hex": hex }),
                )
                .unwrap();
            app.session
                .execute("styleFavorite.save", &json!({}))
                .unwrap();
        }
        assert_eq!(
            app.session.prefs.style_favorites.len(),
            papercraft_doc::MAX_STYLE_FAVORITES
        );

        let (fav_rect, fav_shapes) = count_toolbar_shapes(&mut app);
        assert!(
            fav_rect.height() <= 56.0,
            "expected single-row toolbar at 1280px, got height {:.1}",
            fav_rect.height()
        );
        assert_eq!(
            fav_shapes, base_shapes,
            "toolbar must not render style favorite chips or star pin button"
        );
    }

    fn find_tray_frame_rect(
        shapes: &[egui::epaint::ClippedShape],
        panel_bg: Color32,
        header_bottom: f32,
    ) -> Option<egui::Rect> {
        fn visit(
            shape: &egui::Shape,
            panel_bg: Color32,
            header_bottom: f32,
            best: &mut Option<egui::Rect>,
        ) {
            match shape {
                egui::Shape::Rect(rect_shape)
                    if rect_shape.fill == panel_bg
                        && rect_shape.corner_radius
                            == CornerRadius::same(CONTEXT_TRAY_CORNER_RADIUS)
                        && rect_shape.rect.top() >= header_bottom
                        && rect_shape.rect.top() <= header_bottom + 24.0
                        && rect_shape.rect.width() >= 80.0
                        && rect_shape.rect.height() >= 30.0
                        && rect_shape.rect.height() < 320.0 =>
                {
                    let replace = best.is_none_or(|cur| rect_shape.rect.area() > cur.area());
                    if replace {
                        *best = Some(rect_shape.rect);
                    }
                }
                egui::Shape::Path(path)
                    if path.closed && path.fill == panel_bg && path.points.len() >= 16 =>
                {
                    let rect = path.visual_bounding_rect();
                    if rect.top() >= header_bottom
                        && rect.top() <= header_bottom + 24.0
                        && rect.width() >= 80.0
                        && rect.height() >= 30.0
                        && rect.height() < 320.0
                        && best.is_none_or(|cur| rect.area() > cur.area())
                    {
                        *best = Some(rect);
                    }
                }
                egui::Shape::Vec(items) => {
                    for item in items {
                        visit(item, panel_bg, header_bottom, best);
                    }
                }
                _ => {}
            }
        }
        let mut best = None;
        for clipped in shapes {
            visit(&clipped.shape, panel_bg, header_bottom, &mut best);
        }
        best
    }

    fn collect_text_boxes_inside(
        shapes: &[egui::epaint::ClippedShape],
        bounds: egui::Rect,
    ) -> Vec<(String, egui::Rect)> {
        let mut out = Vec::new();
        fn visit(shape: &egui::Shape, bounds: egui::Rect, out: &mut Vec<(String, egui::Rect)>) {
            match shape {
                egui::Shape::Text(text) => {
                    let r = egui::Rect::from_min_size(text.pos, text.galley.size());
                    if bounds.intersects(r) && !text.galley.text().trim().is_empty() {
                        out.push((text.galley.text().to_string(), r));
                    }
                }
                egui::Shape::Vec(items) => {
                    for item in items {
                        visit(item, bounds, out);
                    }
                }
                _ => {}
            }
        }
        for clipped in shapes {
            visit(&clipped.shape, bounds, &mut out);
        }
        out
    }

    fn collect_tray_widget_bounds_by_row(
        shapes: &[egui::epaint::ClippedShape],
        tray_rect: egui::Rect,
    ) -> Vec<(f32, f32, f32)> {
        // Collect all interactive/visible sub-rects strictly inside the tray frame (excluding the
        // frame rect itself and hairline dividers) and cluster them into horizontal rows by center Y.
        let mut rects = Vec::new();
        fn visit(shape: &egui::Shape, tray_rect: egui::Rect, out: &mut Vec<egui::Rect>) {
            match shape {
                egui::Shape::Rect(rs)
                    if tray_rect.contains_rect(rs.rect.shrink(0.5))
                        && (rs.rect.width() - tray_rect.width()).abs() > 2.0
                        && rs.rect.width() >= 10.0
                        && rs.rect.height() >= 14.0 =>
                {
                    out.push(rs.rect);
                }
                egui::Shape::Path(path) if path.closed => {
                    let r = path.visual_bounding_rect();
                    if tray_rect.contains_rect(r.shrink(0.5))
                        && (r.width() - tray_rect.width()).abs() > 2.0
                        && r.width() >= 10.0
                        && r.height() >= 14.0
                    {
                        out.push(r);
                    }
                }
                egui::Shape::Circle(cs) if tray_rect.contains(cs.center) && cs.radius >= 5.0 => {
                    out.push(egui::Rect::from_center_size(
                        cs.center,
                        Vec2::splat(cs.radius * 2.0),
                    ));
                }
                egui::Shape::Text(text) => {
                    let r = egui::Rect::from_min_size(text.pos, text.galley.size());
                    if tray_rect.contains(r.center()) && !text.galley.text().trim().is_empty() {
                        out.push(r);
                    }
                }
                egui::Shape::Vec(items) => {
                    for item in items {
                        visit(item, tray_rect, out);
                    }
                }
                _ => {}
            }
        }
        for clipped in shapes {
            visit(&clipped.shape, tray_rect, &mut rects);
        }
        rects.sort_by(|a, b| a.center().y.total_cmp(&b.center().y));
        let mut rows: Vec<(f32, f32, f32)> = Vec::new(); // (center_y, min_x, max_x)
        for r in rects {
            let cy = r.center().y;
            if let Some(last) = rows.last_mut()
                && (cy - last.0).abs() <= 14.0
            {
                last.1 = last.1.min(r.left());
                last.2 = last.2.max(r.right());
            } else {
                rows.push((cy, r.left(), r.right()));
            }
        }
        rows
    }

    #[test]
    fn plan_dock_rows_balances_widths_and_suppresses_boundary_dividers() {
        let specs = vec![
            DockSpec {
                width: 120.0,
                break_before: BreakTier::Divider,
                has_divider_before: false,
            },
            DockSpec {
                width: 120.0,
                break_before: BreakTier::Inner,
                has_divider_before: false,
            },
            DockSpec {
                width: 120.0,
                break_before: BreakTier::Divider,
                has_divider_before: true,
            },
            DockSpec {
                width: 120.0,
                break_before: BreakTier::Inner,
                has_divider_before: false,
            },
            DockSpec {
                width: 120.0,
                break_before: BreakTier::Divider,
                has_divider_before: true,
            },
        ];

        // Fits on single row when max_w accommodates total width.
        let single = plan_dock_rows(&specs, 700.0, 2.0, 10.0);
        assert_eq!(single.len(), 1);
        assert_eq!(single[0].start, 0);
        assert_eq!(single[0].end, 5);

        // Slight overflow (560 < 628) must split proportionally near the middle, NOT leave 1 orphan.
        let balanced = plan_dock_rows(&specs, 560.0, 2.0, 10.0);
        assert_eq!(balanced.len(), 2);
        assert_eq!(balanced[0].start, 0);
        assert_eq!(balanced[0].end, 2);
        assert_eq!(balanced[1].start, 2);
        assert_eq!(balanced[1].end, 5);
        // Divider before index 2 is suppressed when row 2 starts at index 2!
        assert!((balanced[0].width - 242.0).abs() < 0.01);
        assert!((balanced[1].width - 374.0).abs() < 0.01);
    }

    #[test]
    fn selected_text_dock_wraps_proportionally_and_centers_inside_canvas_with_open_sidebars() {
        for viewport_w in [1120.0_f32, 1240.0_f32] {
            let mut app = PaperCraftApp::default();
            crate::open_notebook_in_editor(&mut app, 0);
            app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
            app.view.pages_sidebar_open = true;
            app.view.inspector_open = true;
            app.session
                .execute(
                    "text.insert",
                    &json!({ "text": "Notebook Heading", "x": 120.0, "y": 500.0 }),
                )
                .unwrap();
            crate::activate_select_tool(&mut app);
            app.view.selected_object = Some(crate::SelectedObject::Text(0));
            app.view.selected_objects = vec![crate::SelectedObject::Text(0)];

            let ctx = egui::Context::default();
            let mut shapes = Vec::new();
            let mut tray_rect_opt = None;
            let t = Tokens::for_prefs(&app.session.prefs);
            for frame in 0..4 {
                let raw = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        Vec2::new(viewport_w, 860.0),
                    )),
                    time: Some(f64::from(frame) * 0.08 + 0.1),
                    predicted_dt: 0.08,
                    ..Default::default()
                };
                let out = ctx.run_ui(raw, |ui| app.show_ui(ui));
                shapes = out.shapes.clone();
                tray_rect_opt = find_tray_frame_rect(&shapes, t.panel_bg, 90.0);
                out.drop_without_applying_deltas();
            }

            let tray_rect = tray_rect_opt.expect("context tray frame rect");
            let canvas_left = crate::pages_sidebar::DEFAULT_SIDEBAR_WIDTH;
            let canvas_right = viewport_w - crate::inspector::DEFAULT_INSPECTOR_WIDTH;
            let canvas_center_x = (canvas_left + canvas_right) * 0.5;

            assert!(
                tray_rect.left() >= canvas_left + 10.0,
                "viewport {viewport_w}: tray {tray_rect:?} overlapped left sidebar ({canvas_left})"
            );
            assert!(
                tray_rect.right() <= canvas_right - 10.0,
                "viewport {viewport_w}: tray {tray_rect:?} overlapped right inspector ({canvas_right})"
            );
            assert!(
                (tray_rect.center().x - canvas_center_x).abs() <= 2.0,
                "viewport {viewport_w}: tray center {} should match canvas center {}",
                tray_rect.center().x,
                canvas_center_x
            );
            assert!(
                tray_rect.height() > 54.0,
                "viewport {viewport_w}: expected multi-row wrapped text dock, got height {:.1}",
                tray_rect.height()
            );

            let text_boxes = collect_text_boxes_inside(&shapes, tray_rect);
            assert!(
                text_boxes.iter().any(|(txt, _)| txt == "Text"),
                "expected Text control inside selected text tray"
            );
            for hidden in [
                "Edit text",
                "Link",
                "Ratio",
                "Math",
                "Copy",
                "Cut",
                "Duplicate",
                "Save",
                "Paste",
                "Delete",
            ] {
                assert!(
                    !text_boxes.iter().any(|(txt, _)| txt == hidden),
                    "did not expect {hidden:?} button inside selection tray"
                );
            }
            for (label, box_rect) in &text_boxes {
                assert!(
                    box_rect.left() >= tray_rect.left() + 4.0
                        && box_rect.right() <= tray_rect.right() - 4.0,
                    "viewport {viewport_w}: text {label:?} ({box_rect:?}) overflowed tray {tray_rect:?}"
                );
            }

            let rows = collect_tray_widget_bounds_by_row(&shapes, tray_rect);
            assert!(
                rows.len() >= 2,
                "viewport {viewport_w}: expected >= 2 visual rows in wrapped dock, got {rows:?}"
            );
            let mut min_row_w = f32::INFINITY;
            let mut max_row_w = 0.0_f32;
            let mut min_row_cx = f32::INFINITY;
            let mut max_row_cx = f32::NEG_INFINITY;
            for (cy, min_x, max_x) in &rows {
                let row_w = max_x - min_x;
                let row_center = (min_x + max_x) * 0.5;
                min_row_w = min_row_w.min(row_w);
                max_row_w = max_row_w.max(row_w);
                min_row_cx = min_row_cx.min(row_center);
                max_row_cx = max_row_cx.max(row_center);
                assert!(
                    (row_center - tray_rect.center().x).abs() <= 4.0,
                    "viewport {viewport_w}: row at y={cy:.1} [{min_x:.1}..{max_x:.1}] center {row_center:.1} not centered in tray center {:.1}",
                    tray_rect.center().x
                );
            }
            assert!(
                max_row_cx - min_row_cx <= 1.5,
                "viewport {viewport_w}: wrapped rows should share center axis within 1.5px, got span {:.2} in {rows:?}",
                max_row_cx - min_row_cx
            );
            assert!(
                min_row_w / max_row_w >= 0.60,
                "viewport {viewport_w}: expected proportional row widths, got min={min_row_w:.1}, max={max_row_w:.1}, rows={rows:?}"
            );
        }
    }

    #[test]
    fn compact_pen_dock_centers_over_canvas_when_only_left_sidebar_is_open() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
        app.view.pages_sidebar_open = true;
        app.view.inspector_open = false;

        let ctx = egui::Context::default();
        let t = Tokens::for_prefs(&app.session.prefs);
        let mut tray_rect_opt = None;
        for frame in 0..3 {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(1280.0, 800.0),
                )),
                time: Some(f64::from(frame) * 0.08 + 0.1),
                predicted_dt: 0.08,
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| app.show_ui(ui));
            tray_rect_opt = find_tray_frame_rect(&out.shapes, t.panel_bg, 90.0);
            out.drop_without_applying_deltas();
        }
        let tray_rect = tray_rect_opt.expect("pen tray rect");
        let canvas_center_x = (crate::pages_sidebar::DEFAULT_SIDEBAR_WIDTH + 1280.0) * 0.5;
        assert!(
            (tray_rect.center().x - canvas_center_x).abs() <= 2.0,
            "pen dock center {:.1} should match canvas center {:.1} (not viewport center 640.0)",
            tray_rect.center().x,
            canvas_center_x
        );
        assert!(
            (48.0..=54.0).contains(&tray_rect.height()),
            "expected proportional ~50px tray height, got {tray_rect:?}"
        );
    }

    #[test]
    fn shape_insert_dock_wraps_cleanly_even_on_narrow_canvas_with_open_sidebars() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
        app.view.pages_sidebar_open = true;
        app.view.inspector_open = true;
        app.view.shape_insert_mode = true;

        let ctx = egui::Context::default();
        let t = Tokens::for_prefs(&app.session.prefs);
        let viewport_w = 1040.0_f32; // canvas = 1040 - 320 - 372 = 348px (wraps compactly with open sidebars)
        let mut tray_rect_opt = None;
        for frame in 0..4 {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(viewport_w, 800.0),
                )),
                time: Some(f64::from(frame) * 0.08 + 0.1),
                predicted_dt: 0.08,
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| app.show_ui(ui));
            tray_rect_opt = find_tray_frame_rect(&out.shapes, t.panel_bg, 90.0);
            out.drop_without_applying_deltas();
        }
        let tray_rect = tray_rect_opt.expect("shape insert tray rect");
        let canvas_left = crate::pages_sidebar::DEFAULT_SIDEBAR_WIDTH;
        let canvas_right = viewport_w - crate::inspector::DEFAULT_INSPECTOR_WIDTH;
        assert!(
            tray_rect.left() >= canvas_left + 10.0 && tray_rect.right() <= canvas_right - 10.0,
            "narrow shape tray {tray_rect:?} must stay inside canvas [{canvas_left}..{canvas_right}]"
        );
        assert!(tray_rect.height() > 60.0);
    }

    #[test]
    fn activating_ruler_switches_from_non_pen_tools_to_last_used_pen() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);

        // 1. Default session starts on FountainPen; switching to Select then clicking Ruler
        //    returns directly to FountainPen.
        crate::activate_select_tool(&mut app);
        assert_eq!(app.session.active_tool, ToolKind::Select);

        let ctx = egui::Context::default();
        let mut ruler_btn_center = None;
        for frame in 0..2 {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(1280.0, 800.0),
                )),
                time: Some(f64::from(frame) * 0.05),
                ..Default::default()
            };
            let mut header = egui::Rect::NOTHING;
            let mut left_w = 0.0_f32;
            let mut center_w = 0.0_f32;
            let mut right_w = 0.0_f32;
            let mut switch_w = 0.0_f32;
            let out = ctx.run_ui(raw, |ui| {
                crate::theme::apply_light_visuals(ui.ctx());
                left_w = measure_left_zone(ui);
                center_w = measure_center_zone(ui, &app.session.prefs);
                right_w = measure_right_zone(ui);
                switch_w = measure_primary_tool_switch_width(ui, &app.session.prefs);
                header = show_inner(&mut app, ui);
            });
            // Locate the Ruler icon (3rd accessory after StickyNote and InsertSpace).
            let switch_right = left_w + (1280.0 - left_w - right_w - center_w) * 0.5 + switch_w;
            let mut icon_rects = Vec::new();
            fn scan(shape: &egui::Shape, header: egui::Rect, icons: &mut Vec<egui::Rect>) {
                match shape {
                    egui::Shape::Mesh(m) if m.vertices.len() == 4 && m.indices.len() == 6 => {
                        let r = egui::Rect::from_points(&[
                            m.vertices[0].pos,
                            m.vertices[1].pos,
                            m.vertices[2].pos,
                            m.vertices[3].pos,
                        ]);
                        if header.contains(r.center())
                            && (r.width() - crate::icons::TOOLBAR_ICON_DIM).abs() <= 0.5
                            && (r.height() - crate::icons::TOOLBAR_ICON_DIM).abs() <= 0.5
                        {
                            icons.push(r);
                        }
                    }
                    egui::Shape::Vec(items) => {
                        for item in items {
                            scan(item, header, icons);
                        }
                    }
                    _ => {}
                }
            }
            for clipped in &out.shapes {
                scan(&clipped.shape, header, &mut icon_rects);
            }
            let mut accessory_icons: Vec<egui::Rect> = icon_rects
                .into_iter()
                .filter(|r| r.left() >= switch_right - 0.5)
                .collect();
            accessory_icons.sort_by(|a, b| a.left().total_cmp(&b.left()));
            ruler_btn_center = accessory_icons.get(2).map(|r| r.center());
            out.drop_without_applying_deltas();
        }
        let ruler_pos = ruler_btn_center.expect("ruler button center in toolbar");

        for (pressed, time) in [(true, 0.2), (false, 0.25)] {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(1280.0, 800.0),
                )),
                time: Some(time),
                events: vec![
                    egui::Event::PointerMoved(ruler_pos),
                    egui::Event::PointerButton {
                        pos: ruler_pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                crate::theme::apply_light_visuals(ui.ctx());
                let _ = show_inner(&mut app, ui);
            });
            out.drop_without_applying_deltas();
        }
        assert!(app.view.ruler_active);
        assert_eq!(app.session.active_tool, ToolKind::Pen(PenKind::FountainPen));

        // Turn ruler off via toggle; active tool remains unchanged.
        toggle_ruler_tool(&mut app);
        assert!(!app.view.ruler_active);
        assert_eq!(app.session.active_tool, ToolKind::Pen(PenKind::FountainPen));

        // 2. Use BallPen, switch to Eraser / LaserPointer / Select / TextInsert, and confirm
        //    activating ruler switches back to BallPen every time.
        app.session
            .execute("tool.select", &json!({ "tool": "BallPen" }))
            .unwrap();
        for non_pen in ["Eraser", "LaserPointer", "Select"] {
            app.view.ruler_active = false;
            app.session
                .execute("tool.select", &json!({ "tool": non_pen }))
                .unwrap();
            toggle_ruler_tool(&mut app);
            assert!(app.view.ruler_active);
            assert_eq!(
                app.session.active_tool,
                ToolKind::Pen(PenKind::BallPen),
                "activating ruler from {non_pen} must switch to last used pen (BallPen)"
            );
        }

        // 3. Use Pencil via styleFavorite.apply, enter Select + TextInsert, then activate Ruler.
        app.view.ruler_active = false;
        app.session
            .execute("tool.select", &json!({ "tool": "Pencil" }))
            .unwrap();
        crate::activate_select_tool(&mut app);
        app.view.text_insert_mode = true;
        toggle_ruler_tool(&mut app);
        assert!(app.view.ruler_active);
        assert!(!app.view.text_insert_mode);
        assert_eq!(app.session.active_tool, ToolKind::Pen(PenKind::Pencil));

        // 4. When already on a pen (Highlighter), activating ruler keeps Highlighter active.
        app.view.ruler_active = false;
        app.session
            .execute("tool.select", &json!({ "tool": "Highlighter" }))
            .unwrap();
        toggle_ruler_tool(&mut app);
        assert!(app.view.ruler_active);
        assert_eq!(app.session.active_tool, ToolKind::Pen(PenKind::Highlighter));
    }

    #[test]
    fn select_mode_switch_is_interactive_when_empty_and_when_object_selected() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
        crate::activate_select_tool(&mut app);
        assert!(!app.view.freeform_lasso_mode);

        let ctx = egui::Context::default();
        let t = Tokens::for_prefs(&app.session.prefs);
        let mut tray_rect = egui::Rect::NOTHING;
        for frame in 0..3 {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(1280.0, 800.0),
                )),
                time: Some(f64::from(frame) * 0.08 + 0.1),
                predicted_dt: 0.08,
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| app.show_ui(ui));
            if let Some(r) = find_tray_frame_rect(&out.shapes, t.panel_bg, 90.0) {
                tray_rect = r;
            }
            out.drop_without_applying_deltas();
        }
        assert!(tray_rect.is_positive());

        // Click "Lasso" in empty select tray.
        let boxes = {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        Vec2::new(1280.0, 800.0),
                    )),
                    time: Some(0.35),
                    ..Default::default()
                },
                |ui| app.show_ui(ui),
            );
            let b = collect_text_boxes_inside(&out.shapes, tray_rect);
            out.drop_without_applying_deltas();
            b
        };
        assert!(
            boxes.iter().any(|(txt, _)| txt == "Paste"),
            "external image/SVG Paste must be available even without an in-app selection"
        );
        let lasso_center = boxes
            .iter()
            .find(|(txt, _)| txt == "Lasso")
            .map(|(_, r)| r.center())
            .expect("expected Lasso button in select tray");
        let click_lasso = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(1280.0, 800.0),
                )),
                time: Some(0.40),
                events: vec![
                    egui::Event::PointerMoved(lasso_center),
                    egui::Event::PointerButton {
                        pos: lasso_center,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                    egui::Event::PointerButton {
                        pos: lasso_center,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                ..Default::default()
            },
            |ui| app.show_ui(ui),
        );
        click_lasso.drop_without_applying_deltas();
        assert!(
            app.view.freeform_lasso_mode,
            "clicking Lasso in select tray must enable freeform_lasso_mode"
        );

        // Now select a shape and verify the compact [Box | Lasso] toggle remains present & working.
        app.session
            .execute(
                "shape.insert",
                &json!({ "kind": "Rectangle", "x1": 100.0, "y1": 100.0, "x2": 220.0, "y2": 180.0 }),
            )
            .unwrap();
        app.view.selected_object = Some(crate::SelectedObject::Shape(0));
        app.view.selected_objects = vec![crate::SelectedObject::Shape(0)];
        let mut sel_tray = egui::Rect::NOTHING;
        let mut sel_shapes = Vec::new();
        let mut sel_boxes = Vec::new();
        for frame in 0..2 {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        Vec2::new(1280.0, 800.0),
                    )),
                    time: Some(0.48 + f64::from(frame) * 0.08),
                    predicted_dt: 0.08,
                    ..Default::default()
                },
                |ui| app.show_ui(ui),
            );
            if let Some(r) = find_tray_frame_rect(&out.shapes, t.panel_bg, 90.0) {
                sel_tray = r;
                sel_shapes = out.shapes.clone();
                sel_boxes = collect_text_boxes_inside(&out.shapes, sel_tray);
            }
            out.drop_without_applying_deltas();
        }
        assert!(sel_tray.is_positive());
        for hidden in ["Copy", "Cut", "Duplicate", "Save", "Paste", "Delete"] {
            assert!(
                !sel_boxes.iter().any(|(txt, _)| txt == hidden),
                "selection tray should omit {hidden:?}"
            );
        }
        let rows = collect_tray_widget_bounds_by_row(&sel_shapes, sel_tray);
        let (row_cy, _, row_max_x) = rows
            .last()
            .copied()
            .expect("expected widget rows in selection tray");
        // Compact [Box | Lasso] switch sits at the right end of the last row (~62px wide).
        let box_click_pos = egui::pos2(row_max_x - 45.0, row_cy);
        let click_box = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(1280.0, 800.0),
                )),
                time: Some(0.70),
                events: vec![
                    egui::Event::PointerMoved(box_click_pos),
                    egui::Event::PointerButton {
                        pos: box_click_pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                    egui::Event::PointerButton {
                        pos: box_click_pos,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                ..Default::default()
            },
            |ui| app.show_ui(ui),
        );
        click_box.drop_without_applying_deltas();
        assert!(
            !app.view.freeform_lasso_mode,
            "clicking Box in selection tray must switch back to Box marquee mode"
        );
    }

    #[test]
    fn selection_tray_omits_clipboard_and_delete_buttons_while_shortcuts_and_sticker_save_work() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
        app.session
            .execute(
                "shape.insert",
                &json!({ "kind": "Rectangle", "x1": 120.0, "y1": 140.0, "x2": 260.0, "y2": 240.0 }),
            )
            .unwrap();
        crate::activate_select_tool(&mut app);
        app.view.selected_object = Some(crate::SelectedObject::Shape(0));
        app.view.selected_objects = vec![crate::SelectedObject::Shape(0)];
        let ctx = egui::Context::default();
        assert!(crate::copy_selection(&mut app, Some(&ctx), false));
        assert!(app.session.clipboard.is_some());

        let t = Tokens::for_prefs(&app.session.prefs);
        let mut tray_rect = egui::Rect::NOTHING;
        let mut tray_boxes = Vec::new();
        for frame in 0..3 {
            let (shapes, _) = step_editor_frame(
                &ctx,
                &mut app,
                Vec2::new(1280.0, 800.0),
                f64::from(frame) * 0.08 + 0.1,
                0.08,
                Vec::new(),
            );
            if let Some(r) = find_tray_frame_rect(&shapes, t.panel_bg, 90.0) {
                tray_rect = r;
                tray_boxes = collect_text_boxes_inside(&shapes, r);
            }
        }
        assert!(tray_rect.is_positive());
        assert!(
            tray_boxes.iter().any(|(txt, _)| txt == "Rectangle"),
            "expected shape controls in selection tray, got {tray_boxes:?}"
        );
        assert!(
            tray_boxes.iter().any(|(txt, _)| txt.contains("Curve")),
            "expected curve control in selection tray, got {tray_boxes:?}"
        );
        for hidden in ["Copy", "Cut", "Duplicate", "Save", "Paste", "Delete"] {
            assert!(
                !tray_boxes.iter().any(|(txt, _)| txt == hidden),
                "unexpected {hidden:?} button in selection tray: {tray_boxes:?}"
            );
        }

        // Open Stickers & Elements -> My Stickers while the shape is selected: the old inline
        // save form is gone, listing only user-saved stickers.
        app.view.elements_popover_open = true;
        app.view.stickers_tab = crate::StickersTab::Saved;
        let mut pop_shapes = Vec::new();
        for f in 0..3 {
            pop_shapes = step_editor_frame(
                &ctx,
                &mut app,
                Vec2::new(1280.0, 800.0),
                0.36 + f64::from(f) * 0.02,
                0.02,
                Vec::new(),
            )
            .0;
        }
        let viewport = egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(1280.0, 800.0));
        let pop_texts = collect_text_boxes_inside(&pop_shapes, viewport);
        assert!(
            !pop_texts
                .iter()
                .any(|(txt, _)| txt == "Save current selection" || txt == "Save Selection"),
            "inline sticker save form must be removed from My Stickers: {pop_texts:?}"
        );

        // Close popover -> floating selection popup appears; clicking Save as Sticker opens the modal.
        app.view.elements_popover_open = false;
        let mut time = 0.44_f64;
        for _ in 0..4 {
            time += 0.05;
            step_editor_frame(
                &ctx,
                &mut app,
                Vec2::new(1280.0, 800.0),
                time,
                0.05,
                Vec::new(),
            );
        }
        let save_sticker_btn = crate::selection_popup::primary_button_center_for_app(
            &app,
            crate::selection_popup::SelectionPopupAction::SaveAsSticker,
        )
        .expect("expected Save as Sticker button in floating selection popup");
        for pressed in [true, false] {
            time += 0.02;
            step_editor_frame(
                &ctx,
                &mut app,
                Vec2::new(1280.0, 800.0),
                time,
                0.02,
                vec![
                    egui::Event::PointerMoved(save_sticker_btn),
                    egui::Event::PointerButton {
                        pos: save_sticker_btn,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
        assert_eq!(
            app.view.active_modal,
            Some(crate::modal::ActiveModal::SaveSticker)
        );

        let mut modal_shapes = Vec::new();
        for _ in 0..5 {
            time += 0.05;
            modal_shapes = step_editor_frame(
                &ctx,
                &mut app,
                Vec2::new(1280.0, 800.0),
                time,
                0.05,
                Vec::new(),
            )
            .0;
        }
        let new_col_label = collect_text_boxes_inside(&modal_shapes, viewport)
            .into_iter()
            .find(|(txt, _)| txt == "New collection")
            .map(|(_, r)| r.center())
            .expect("expected New collection tile in SaveSticker modal");
        let new_col_card = egui::pos2(new_col_label.x, new_col_label.y - 36.0);
        for pressed in [true, false] {
            time += 0.02;
            step_editor_frame(
                &ctx,
                &mut app,
                Vec2::new(1280.0, 800.0),
                time,
                0.02,
                vec![
                    egui::Event::PointerMoved(new_col_card),
                    egui::Event::PointerButton {
                        pos: new_col_card,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
        assert_eq!(
            app.view.save_sticker_step,
            crate::SaveStickerStep::CreateCollection
        );
        for _ in 0..5 {
            time += 0.05;
            modal_shapes = step_editor_frame(
                &ctx,
                &mut app,
                Vec2::new(1280.0, 800.0),
                time,
                0.05,
                Vec::new(),
            )
            .0;
        }
        app.view.sticker_collection_name_draft = "Tray Shapes".to_string();
        let confirm_pos = collect_text_boxes_inside(&modal_shapes, viewport)
            .into_iter()
            .find(|(txt, _)| txt == "Create collection")
            .map(|(_, r)| r.center())
            .expect("expected Create collection CTA in modal");
        for pressed in [true, false] {
            time += 0.02;
            step_editor_frame(
                &ctx,
                &mut app,
                Vec2::new(1280.0, 800.0),
                time,
                0.02,
                vec![
                    egui::Event::PointerMoved(confirm_pos),
                    egui::Event::PointerButton {
                        pos: confirm_pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
        assert_eq!(app.view.active_modal, None);
        assert_eq!(app.session.prefs.saved_elements.len(), 1);
        assert!(app.session.prefs.saved_elements[0].name.is_empty());
        assert_eq!(
            app.session.prefs.saved_elements[0].folder_path.as_deref(),
            Some("Tray Shapes")
        );

        // Verify keyboard Delete still deletes the selected shape.
        time += 0.04;
        step_editor_frame(
            &ctx,
            &mut app,
            Vec2::new(1280.0, 800.0),
            time,
            0.04,
            vec![egui::Event::Key {
                key: egui::Key::Delete,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(app.session.doc.shapes.is_empty());
    }

    #[test]
    fn selected_open_polygon_exposes_curve_control_starting_at_default_6_pt() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
        app.session
            .execute(
                "shape.insert",
                &json!({
                    "kind": "Polygon",
                    "open": true,
                    "x1": 100.0,
                    "y1": 100.0,
                    "x2": 260.0,
                    "y2": 260.0,
                    "curve": papercraft_doc::GeometricShape::DEFAULT_SOFT_CORNER_CURVE,
                    "points": [
                        { "x": 100.0, "y": 260.0 },
                        { "x": 120.0, "y": 100.0 },
                        { "x": 260.0, "y": 140.0 },
                        { "x": 240.0, "y": 250.0 }
                    ]
                }),
            )
            .unwrap();
        crate::activate_select_tool(&mut app);
        app.view.selected_object = Some(crate::SelectedObject::Shape(0));
        app.view.selected_objects = vec![crate::SelectedObject::Shape(0)];

        let ctx = egui::Context::default();
        let t = Tokens::for_prefs(&app.session.prefs);
        let mut sel_boxes = Vec::new();
        let mut tray_rect = egui::Rect::NOTHING;
        let mut last_shapes = Vec::new();
        for frame in 0..3 {
            let (shapes, _) = step_editor_frame(
                &ctx,
                &mut app,
                Vec2::new(1280.0, 800.0),
                f64::from(frame) * 0.08 + 0.1,
                0.08,
                Vec::new(),
            );
            if let Some(r) = find_tray_frame_rect(&shapes, t.panel_bg, 90.0) {
                tray_rect = r;
                sel_boxes = collect_text_boxes_inside(&shapes, r);
                last_shapes = shapes;
            }
        }
        assert!(tray_rect.is_positive());
        assert!(
            sel_boxes.iter().any(|(txt, _)| txt == "Polygon"),
            "expected Polygon active in selection tray, got {sel_boxes:?}"
        );
        let tray_text: String = last_shapes
            .iter()
            .filter(|cs| tray_rect.intersects(cs.shape.visual_bounding_rect()))
            .map(|cs| collect_text_shapes(std::slice::from_ref(cs)))
            .collect();
        assert!(
            tray_text.contains("Curve ")
                && sel_boxes.iter().any(|(txt, _)| txt == "6")
                && tray_text.contains(" pt"),
            "expected Curve 6 pt control in selection tray for open polygon, got boxes={sel_boxes:?}, text={tray_text:?}"
        );
    }

    fn step_editor_frame(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        viewport: Vec2,
        time: f64,
        dt: f32,
        events: Vec<egui::Event>,
    ) -> (Vec<egui::epaint::ClippedShape>, egui::CursorIcon) {
        let out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, viewport)),
                time: Some(time),
                predicted_dt: dt,
                events,
                ..Default::default()
            },
            |ui| app.show_ui(ui),
        );
        let shapes = out.shapes.clone();
        let cursor = out.platform_output.cursor_icon;
        out.drop_without_applying_deltas();
        (shapes, cursor)
    }

    #[test]
    fn floating_color_dock_opens_on_left_edge_for_color_tools_and_hides_for_non_color_tools() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
        app.view.pages_sidebar_open = false;
        app.view.inspector_open = false;

        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 800.0);
        let mut time = 0.0_f64;
        for _ in 0..4 {
            time += 0.08;
            let _ = step_editor_frame(&ctx, &mut app, viewport, time, 0.08, Vec::new());
        }

        // 1. Pen mode: top tray keeps thickness dots; color dock opens vertically on left edge.
        let t = Tokens::for_prefs(&app.session.prefs);
        let (shapes, _) =
            step_editor_frame(&ctx, &mut app, viewport, time + 0.08, 0.08, Vec::new());
        time += 0.08;
        let top_tray = find_tray_frame_rect(&shapes, t.panel_bg, 90.0).expect("pen top tray");
        assert!(
            top_tray.width() <= 440.0 && (48.0..=54.0).contains(&top_tray.height()),
            "pen top tray should only hold thickness dots + horizontal slider + smoothing pill (no swatches or presets pill), got {top_tray:?}"
        );
        let dock_rect = app.view.color_dock.last_rect;
        assert!(dock_rect.is_positive(), "pen mode must show floating dock");
        assert!(!app.session.prefs.dock_presets_pinned);
        assert!(
            dock_rect.height() > dock_rect.width() && (46.0..=56.0).contains(&dock_rect.width()),
            "pen floating dock should start with presets collapsed (~50 px wide), got {dock_rect:?}"
        );
        assert!(
            (dock_rect.left() - COLOR_DOCK_OUTER_MARGIN).abs() <= 2.0,
            "color dock must open on the left edge of canvas, got {dock_rect:?}"
        );
        assert!(
            dock_rect.top() > top_tray.bottom(),
            "color dock must sit cleanly below top tray"
        );

        // 2. Opening Pages sidebar on the left glides the docked color bar inward so it stays visible.
        app.view.pages_sidebar_open = true;
        for _ in 0..12 {
            time += 0.05;
            let _ = step_editor_frame(&ctx, &mut app, viewport, time, 0.05, Vec::new());
        }
        let shifted_dock = app.view.color_dock.last_rect;
        let canvas_left = crate::pages_sidebar::DEFAULT_SIDEBAR_WIDTH;
        assert!(
            shifted_dock.left() >= canvas_left + COLOR_DOCK_OUTER_MARGIN - 2.0,
            "color dock {shifted_dock:?} must stay clear of left pages sidebar ({canvas_left})"
        );
        app.view.pages_sidebar_open = false;
        for _ in 0..12 {
            time += 0.05;
            let _ = step_editor_frame(&ctx, &mut app, viewport, time, 0.05, Vec::new());
        }

        // 3. Eraser has no colors -> color dock fades out and disappears.
        app.session
            .execute("tool.select", &json!({ "tool": "Eraser" }))
            .unwrap();
        for _ in 0..6 {
            time += 0.08;
            let _ = step_editor_frame(&ctx, &mut app, viewport, time, 0.08, Vec::new());
        }
        assert!(
            !app.view.color_dock.last_rect.is_positive(),
            "eraser must hide color dock"
        );

        // 4. Select empty and Image selection have no colors -> hidden.
        crate::activate_select_tool(&mut app);
        for _ in 0..4 {
            time += 0.08;
            let _ = step_editor_frame(&ctx, &mut app, viewport, time, 0.08, Vec::new());
        }
        assert!(!app.view.color_dock.last_rect.is_positive());

        let img = image::RgbaImage::from_pixel(4, 4, image::Rgba([0x28, 0x66, 0xE8, 0xFF]));
        let mut png_bytes = Vec::new();
        image::DynamicImage::ImageRgba8(img)
            .write_to(
                &mut std::io::Cursor::new(&mut png_bytes),
                image::ImageFormat::Png,
            )
            .unwrap();
        app.session
            .execute(
                "image.insert",
                &json!({
                    "x": 100.0,
                    "y": 100.0,
                    "w": 80.0,
                    "h": 80.0,
                    "base64_bytes": base64_encode_for_test(&png_bytes),
                }),
            )
            .unwrap();
        app.view.selected_object = Some(crate::SelectedObject::Image(0));
        app.view.selected_objects = vec![crate::SelectedObject::Image(0)];
        for _ in 0..4 {
            time += 0.08;
            let _ = step_editor_frame(&ctx, &mut app, viewport, time, 0.08, Vec::new());
        }
        assert!(
            !app.view.color_dock.last_rect.is_positive(),
            "image-only selection must hide color dock"
        );

        // 5. LaserPointer has 4 laser colors -> dock shows on the left side cleanly.
        app.view.clear_selection();
        app.session
            .execute("tool.select", &json!({ "tool": "LaserPointer" }))
            .unwrap();
        for _ in 0..4 {
            time += 0.08;
            let _ = step_editor_frame(&ctx, &mut app, viewport, time, 0.08, Vec::new());
        }
        assert!(
            app.view.color_dock.last_rect.is_positive(),
            "laser pointer must show laser colors in floating color dock"
        );
    }

    fn base64_encode_for_test(bytes: &[u8]) -> String {
        const TABLE: &[u8; 64] =
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::new();
        for chunk in bytes.chunks(3) {
            let b0 = u32::from(chunk[0]);
            let b1 = u32::from(*chunk.get(1).unwrap_or(&0));
            let b2 = u32::from(*chunk.get(2).unwrap_or(&0));
            let n = (b0 << 16) | (b1 << 8) | b2;
            out.push(TABLE[((n >> 18) & 63) as usize] as char);
            out.push(TABLE[((n >> 12) & 63) as usize] as char);
            out.push(if chunk.len() > 1 {
                TABLE[((n >> 6) & 63) as usize] as char
            } else {
                '='
            });
            out.push(if chunk.len() > 2 {
                TABLE[(n & 63) as usize] as char
            } else {
                '='
            });
        }
        out
    }

    #[test]
    fn floating_color_dock_drags_smoothly_via_tip_grip_preserves_pos_and_double_click_redocks() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
        app.view.pages_sidebar_open = true;
        app.view.inspector_open = false;

        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 800.0);
        let mut time = 0.0_f64;
        for _ in 0..4 {
            time += 0.08;
            let _ = step_editor_frame(&ctx, &mut app, viewport, time, 0.08, Vec::new());
        }

        let initial_rect = app.view.color_dock.last_rect;
        assert!(initial_rect.is_positive());
        let grip_pos = egui::pos2(
            initial_rect.center().x,
            initial_rect.top() + COLOR_DOCK_INNER_MARGIN_Y + COLOR_DOCK_GRIP_SIZE.y * 0.5,
        );

        // Hover grip -> Grab cursor.
        time += 0.03;
        let (_, hover_cursor) = step_editor_frame(
            &ctx,
            &mut app,
            viewport,
            time,
            0.03,
            vec![egui::Event::PointerMoved(grip_pos)],
        );
        assert_eq!(hover_cursor, egui::CursorIcon::Grab);

        // Press and drag grip to right-center of canvas (~450px right, ~60px up).
        time += 0.03;
        let _ = step_editor_frame(
            &ctx,
            &mut app,
            viewport,
            time,
            0.03,
            vec![
                egui::Event::PointerMoved(grip_pos),
                egui::Event::PointerButton {
                    pos: grip_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );

        let drag_target = egui::pos2(grip_pos.x + 450.0, grip_pos.y - 60.0);
        time += 0.02;
        let (_, drag_cursor) = step_editor_frame(
            &ctx,
            &mut app,
            viewport,
            time,
            0.02,
            vec![egui::Event::PointerMoved(drag_target)],
        );
        assert_eq!(drag_cursor, egui::CursorIcon::Grabbing);

        // Smooth glide across intermediate frames (not teleporting in one frame, then settling cleanly).
        time += 0.016;
        let _ = step_editor_frame(
            &ctx,
            &mut app,
            viewport,
            time,
            0.016,
            vec![egui::Event::PointerMoved(drag_target)],
        );
        let mid_rect = app.view.color_dock.last_rect;
        assert!(
            mid_rect.left() > initial_rect.left() + 20.0
                && mid_rect.left() < initial_rect.left() + 445.0,
            "expected smooth intermediate drag glide between {initial_rect:?} and target, got {mid_rect:?}"
        );

        // Release and settle smoothly.
        time += 0.02;
        let _ = step_editor_frame(
            &ctx,
            &mut app,
            viewport,
            time,
            0.02,
            vec![
                egui::Event::PointerMoved(drag_target),
                egui::Event::PointerButton {
                    pos: drag_target,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        for _ in 0..15 {
            time += 0.025;
            let _ = step_editor_frame(&ctx, &mut app, viewport, time, 0.025, Vec::new());
        }
        let settled_rect = app.view.color_dock.last_rect;
        assert!(
            (settled_rect.left() - (initial_rect.left() + 450.0)).abs() <= 4.0,
            "expected settled dock near dragged target, got {settled_rect:?} from {initial_rect:?}"
        );
        assert!(
            app.session.doc.strokes.is_empty(),
            "dragging the color dock must never draw strokes on canvas"
        );

        // Click a swatch inside the moved dock -> changes pen color without drawing on canvas.
        let initial_pen_color = app.session.pen(PenKind::FountainPen).color;
        let fourth_swatch_pos = egui::pos2(
            settled_rect.left() + COLOR_DOCK_INNER_MARGIN_X + COLOR_DOCK_SWATCH_SIZE.x * 0.5,
            settled_rect.top()
                + COLOR_DOCK_INNER_MARGIN_Y
                + COLOR_DOCK_GRIP_SIZE.y
                + COLOR_DOCK_DIVIDER_H * 2.0
                + COLOR_DOCK_WILDCARD_SIZE.y
                + COLOR_DOCK_ITEM_GAP * 7.0
                + COLOR_DOCK_SWATCH_SIZE.y * 3.5,
        );
        for pressed in [true, false] {
            time += 0.025;
            let _ = step_editor_frame(
                &ctx,
                &mut app,
                viewport,
                time,
                0.025,
                vec![
                    egui::Event::PointerMoved(fourth_swatch_pos),
                    egui::Event::PointerButton {
                        pos: fourth_swatch_pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
        assert_ne!(
            app.session.pen(PenKind::FountainPen).color,
            initial_pen_color,
            "clicking swatch inside moved dock must change pen color"
        );
        assert!(app.session.doc.strokes.is_empty());

        // Switch to Eraser (hides dock) and back to FountainPen -> keeps user's dragged position!
        app.session
            .execute("tool.select", &json!({ "tool": "Eraser" }))
            .unwrap();
        for _ in 0..6 {
            time += 0.08;
            let _ = step_editor_frame(&ctx, &mut app, viewport, time, 0.08, Vec::new());
        }
        app.session
            .execute("tool.select", &json!({ "tool": "FountainPen" }))
            .unwrap();
        for _ in 0..6 {
            time += 0.08;
            let _ = step_editor_frame(&ctx, &mut app, viewport, time, 0.08, Vec::new());
        }
        assert!(
            (app.view.color_dock.last_rect.left() - settled_rect.left()).abs() <= 2.0,
            "switching tools within the same session must preserve dragged color dock position"
        );

        // Double-click grip handle -> smoothly glides back to the left edge!
        let moved_grip_pos = egui::pos2(
            settled_rect.center().x,
            settled_rect.top() + COLOR_DOCK_INNER_MARGIN_Y + COLOR_DOCK_GRIP_SIZE.y * 0.5,
        );
        for pressed in [true, false, true, false] {
            time += 0.03;
            let _ = step_editor_frame(
                &ctx,
                &mut app,
                viewport,
                time,
                0.03,
                vec![
                    egui::Event::PointerMoved(moved_grip_pos),
                    egui::Event::PointerButton {
                        pos: moved_grip_pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
        assert!(
            app.view.color_dock.custom_pos.is_none(),
            "double-clicking grip handle must reset custom_pos back to side docking"
        );
        for _ in 0..20 {
            time += 0.03;
            let _ = step_editor_frame(&ctx, &mut app, viewport, time, 0.03, Vec::new());
        }
        let redocked_rect = app.view.color_dock.last_rect;
        assert!(
            (redocked_rect.left() - initial_rect.left()).abs() <= 2.0,
            "expected dock to glide back to initial left edge {initial_rect:?}, got {redocked_rect:?}"
        );
    }

    #[test]
    fn color_picker_opened_from_left_color_dock_positions_to_its_right_without_overlapping() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);

        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 800.0);
        let mut time = 0.0_f64;
        for _ in 0..4 {
            time += 0.08;
            let _ = step_editor_frame(&ctx, &mut app, viewport, time, 0.08, Vec::new());
        }

        let dock_rect = app.view.color_dock.last_rect;
        let palette_btn_pos = dock_palette_btn_pos(dock_rect, true, false);
        for pressed in [true, false] {
            time += 0.04;
            let _ = step_editor_frame(
                &ctx,
                &mut app,
                viewport,
                time,
                0.04,
                vec![
                    egui::Event::PointerMoved(palette_btn_pos),
                    egui::Event::PointerButton {
                        pos: palette_btn_pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
        assert!(app.view.color_picker.open);

        // Let the popover Area initialize and finish its fade-in animation.
        let mut shapes = Vec::new();
        for _ in 0..6 {
            time += 0.05;
            shapes = step_editor_frame(&ctx, &mut app, viewport, time, 0.05, Vec::new()).0;
        }
        let t = Tokens::for_prefs(&app.session.prefs);
        let mut picker_rect = None;
        fn find_picker(shape: &egui::Shape, fill: Color32, out: &mut Option<egui::Rect>) {
            match shape {
                egui::Shape::Rect(rs)
                    if rs.fill == fill
                        && rs.corner_radius == CornerRadius::same(10)
                        && rs.rect.width() >= 280.0
                        && rs.rect.height() >= 200.0 =>
                {
                    *out = Some(rs.rect);
                }
                egui::Shape::Path(path)
                    if path.closed && path.fill == fill && path.points.len() >= 16 =>
                {
                    let rect = path.visual_bounding_rect();
                    if rect.width() >= 280.0 && rect.height() >= 200.0 {
                        *out = Some(rect);
                    }
                }
                egui::Shape::Vec(items) => {
                    for s in items {
                        find_picker(s, fill, out);
                    }
                }
                _ => {}
            }
        }
        for c in &shapes {
            find_picker(&c.shape, t.field_bg, &mut picker_rect);
        }
        let picker = picker_rect.expect("color picker popover rect");
        assert!(
            picker.left() >= dock_rect.right(),
            "color picker {picker:?} should open cleanly to the right of left-docked color bar {dock_rect:?}"
        );
    }

    #[test]
    fn placing_sticker_centers_at_active_camera_viewport_not_page_center() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);

        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 800.0);
        let mut time = 0.0_f64;
        for _ in 0..3 {
            time += 0.08;
            let _ = step_editor_frame(&ctx, &mut app, viewport, time, 0.08, Vec::new());
        }

        // Zoom in and pan so the camera center rests over the upper-left quadrant of the page,
        // well away from the geometric page center (page_w * 0.5, page_h * 0.5).
        app.view.fit_requested = false;
        app.view.motion.camera_glide = None;
        app.view.zoom = 1.8;
        let canvas_rect = app.view.last_canvas_rect.expect("canvas rect recorded");
        let target_page = papercraft_geom::Point::new(220.0, 260.0);
        app.view.pan = [
            f64::from(canvas_rect.center().x) - target_page.x * 1.8,
            f64::from(canvas_rect.center().y) - target_page.y * 1.8,
        ];
        app.view.elements_popover_open = true;

        let mut shapes = Vec::new();
        for _ in 0..3 {
            time += 0.06;
            shapes = step_editor_frame(&ctx, &mut app, viewport, time, 0.06, Vec::new()).0;
        }

        let expected_center = app.camera_center_page_point();
        assert!((expected_center.x - target_page.x).abs() < 1.0);
        assert!((expected_center.y - target_page.y).abs() < 1.0);

        // Find and click the "Reminder" starter sticker card in the open popover.
        fn find_text_center(
            shapes: &[egui::epaint::ClippedShape],
            label: &str,
        ) -> Option<egui::Pos2> {
            fn visit(shape: &egui::Shape, label: &str) -> Option<egui::Pos2> {
                match shape {
                    egui::Shape::Text(t) if t.galley.text() == label => {
                        Some(t.pos + t.galley.size() * 0.5)
                    }
                    egui::Shape::Vec(v) => v.iter().find_map(|s| visit(s, label)),
                    _ => None,
                }
            }
            shapes.iter().find_map(|c| visit(&c.shape, label))
        }

        let sticker_pos =
            find_text_center(&shapes, "Reminder").expect("Reminder sticker label should render");
        for pressed in [true, false] {
            time += 0.04;
            let _ = step_editor_frame(
                &ctx,
                &mut app,
                viewport,
                time,
                0.04,
                vec![
                    egui::Event::PointerMoved(sticker_pos),
                    egui::Event::PointerButton {
                        pos: sticker_pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }

        assert!(!app.view.elements_popover_open);
        assert_eq!(app.session.doc.images.len(), 1);
        let placed = &app.session.doc.images[0];
        let placed_cx = placed.x + placed.width * 0.5;
        let placed_cy = placed.y + placed.height * 0.5;
        assert!(
            (placed_cx - expected_center.x).abs() < 1.0
                && (placed_cy - expected_center.y).abs() < 1.0,
            "expected sticker centered near camera {expected_center:?}, got ({placed_cx}, {placed_cy})"
        );
        let page_cx = f64::from(app.session.doc.width) * 0.5;
        let page_cy = f64::from(app.session.doc.height) * 0.5;
        assert!(
            (placed_cx - page_cx).abs() > 100.0 && (placed_cy - page_cy).abs() > 100.0,
            "sticker should not be placed at geometric page center ({page_cx}, {page_cy})"
        );
    }

    #[test]
    fn activating_ruler_centers_and_scales_proportionally_to_active_camera_zoom() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);

        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 800.0);
        let mut time = 0.0_f64;
        for _ in 0..3 {
            time += 0.08;
            let _ = step_editor_frame(&ctx, &mut app, viewport, time, 0.08, Vec::new());
        }

        // 1. Zoom in and pan to the upper-left quadrant, well away from page center.
        app.view.fit_requested = false;
        app.view.motion.camera_glide = None;
        app.view.zoom = 1.8;
        let canvas_rect = app.view.last_canvas_rect.expect("canvas rect recorded");
        let target_page = papercraft_geom::Point::new(220.0, 260.0);
        app.view.pan = [
            f64::from(canvas_rect.center().x) - target_page.x * 1.8,
            f64::from(canvas_rect.center().y) - target_page.y * 1.8,
        ];

        toggle_ruler_tool(&mut app);
        assert!(app.view.ruler_active);
        let expected_center = app.camera_center_page_point();
        assert!((app.view.ruler_center[0] - expected_center.x).abs() < 1.0);
        assert!((app.view.ruler_center[1] - expected_center.y).abs() < 1.0);
        let page_cx = f64::from(app.session.doc.width) * 0.5;
        let page_cy = f64::from(app.session.doc.height) * 0.5;
        assert!(
            (app.view.ruler_center[0] - page_cx).abs() > 100.0
                && (app.view.ruler_center[1] - page_cy).abs() > 100.0,
            "ruler should spawn at active camera center, not page center"
        );
        let len_at_1_8 = app.view.ruler_length;
        let screen_len_1 = len_at_1_8 * 1.8;
        let screen_depth_1 = app.view.ruler_depth * 1.8;
        assert!(
            screen_len_1 <= f64::from(canvas_rect.width()) * 0.70 && screen_len_1 >= 180.0,
            "expected zoomed ruler screen length to fit proportionally in viewport, got {screen_len_1}"
        );
        assert!(
            (26.0..=61.0).contains(&screen_depth_1),
            "expected zoomed ruler screen depth in ergonomic bounds, got {screen_depth_1}"
        );

        // 2. Deactivate, rotate ruler preference, pan/zoom to bottom-right quadrant, and re-activate.
        toggle_ruler_tool(&mut app);
        assert!(!app.view.ruler_active);
        app.view.ruler_angle = std::f64::consts::FRAC_PI_2;
        app.view.zoom = 3.5;
        let target_page_2 = papercraft_geom::Point::new(980.0, 1340.0);
        app.view.pan = [
            f64::from(canvas_rect.center().x) - target_page_2.x * 3.5,
            f64::from(canvas_rect.center().y) - target_page_2.y * 3.5,
        ];

        toggle_ruler_tool(&mut app);
        assert!(app.view.ruler_active);
        let expected_center_2 = app.camera_center_page_point();
        assert!((app.view.ruler_center[0] - expected_center_2.x).abs() < 1.0);
        assert!((app.view.ruler_center[1] - expected_center_2.y).abs() < 1.0);
        assert!(
            (app.view.ruler_angle - std::f64::consts::FRAC_PI_2).abs() < 1e-6,
            "subsequent activation should keep the user's ruler angle"
        );
        assert!(
            app.view.ruler_length < len_at_1_8,
            "expected ruler length in page units to scale down at zoom 3.5 (< {len_at_1_8}), got {}",
            app.view.ruler_length
        );
        let screen_span_y = app.view.ruler_length * 3.5;
        let screen_depth_2 = app.view.ruler_depth * 3.5;
        assert!(
            screen_span_y <= f64::from(canvas_rect.height()) * 0.70 && screen_span_y >= 180.0,
            "vertical zoomed ruler screen span {screen_span_y} must fit canvas height {}",
            canvas_rect.height()
        );
        assert!(
            (26.0..=61.0).contains(&screen_depth_2),
            "vertical ruler screen depth must stay ergonomic at zoom 3.5, got {screen_depth_2}"
        );

        // 3. Active camera_glide uses the glide's target camera center & target zoom for sizing.
        toggle_ruler_tool(&mut app);
        let glide_target = papercraft_geom::Point::new(140.0, 180.0);
        let glide_zoom = 2.5_f32;
        app.view.motion.camera_glide = Some(crate::motion::CameraGlide::new(
            app.view.zoom,
            app.view.pan,
            glide_zoom,
            [
                f64::from(canvas_rect.center().x) - glide_target.x * f64::from(glide_zoom),
                f64::from(canvas_rect.center().y) - glide_target.y * f64::from(glide_zoom),
            ],
            [
                f64::from(canvas_rect.center().x),
                f64::from(canvas_rect.center().y),
            ],
        ));
        toggle_ruler_tool(&mut app);
        assert!((app.view.ruler_center[0] - glide_target.x).abs() < 1.0);
        assert!((app.view.ruler_center[1] - glide_target.y).abs() < 1.0);
        let glide_screen_span_y = app.view.ruler_length * f64::from(glide_zoom);
        let glide_screen_depth = app.view.ruler_depth * f64::from(glide_zoom);
        assert!(
            glide_screen_span_y <= f64::from(canvas_rect.height()) * 0.70
                && glide_screen_span_y >= 180.0
        );
        assert!((26.0..=61.0).contains(&glide_screen_depth));
    }

    #[test]
    fn floating_color_dock_wildcard_is_pinned_separate_for_ink_and_highlighter_and_opens_only_picker()
     {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);

        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 800.0);
        let mut time = 0.0_f64;
        for _ in 0..4 {
            time += 0.08;
            let _ = step_editor_frame(&ctx, &mut app, viewport, time, 0.08, Vec::new());
        }
        let initial_dock_rect = app.view.color_dock.last_rect;
        let initial_ink_wildcard = app.session.prefs.wildcard_ink;
        let initial_hl_wildcard = app.session.prefs.wildcard_highlighter;

        // Click the pinned wildcard dot at the top of the dock (right below grip + divider).
        let wildcard_pos = egui::pos2(
            initial_dock_rect.left() + COLOR_DOCK_INNER_MARGIN_X + COLOR_DOCK_WILDCARD_SIZE.x * 0.5,
            initial_dock_rect.top()
                + COLOR_DOCK_INNER_MARGIN_Y
                + COLOR_DOCK_GRIP_SIZE.y
                + COLOR_DOCK_ITEM_GAP
                + COLOR_DOCK_DIVIDER_H
                + COLOR_DOCK_ITEM_GAP
                + COLOR_DOCK_WILDCARD_SIZE.y * 0.5,
        );
        for pressed in [true, false] {
            time += 0.04;
            let _ = step_editor_frame(
                &ctx,
                &mut app,
                viewport,
                time,
                0.04,
                vec![
                    egui::Event::PointerMoved(wildcard_pos),
                    egui::Event::PointerButton {
                        pos: wildcard_pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
        assert_eq!(app.session.active_pen().color, initial_ink_wildcard);
        assert_eq!(
            app.view.color_dock.selected_wildcard,
            Some(PaletteTarget::Ink)
        );
        assert!(
            !app.view.color_picker.open,
            "first click selects the wildcard color without opening a popover"
        );

        // Click the first Classic palette swatch right below the wildcard divider to switch back.
        let first_swatch_pos = egui::pos2(
            initial_dock_rect.left() + COLOR_DOCK_INNER_MARGIN_X + COLOR_DOCK_SWATCH_SIZE.x * 0.5,
            initial_dock_rect.top()
                + COLOR_DOCK_INNER_MARGIN_Y
                + COLOR_DOCK_GRIP_SIZE.y
                + COLOR_DOCK_DIVIDER_H * 2.0
                + COLOR_DOCK_WILDCARD_SIZE.y
                + COLOR_DOCK_ITEM_GAP * 4.0
                + COLOR_DOCK_SWATCH_SIZE.y * 0.5,
        );
        for pressed in [true, false] {
            time += 0.04;
            let _ = step_editor_frame(
                &ctx,
                &mut app,
                viewport,
                time,
                0.04,
                vec![
                    egui::Event::PointerMoved(first_swatch_pos),
                    egui::Event::PointerButton {
                        pos: first_swatch_pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
        assert_eq!(
            app.session.active_pen().color.to_hex(),
            papercraft_color::INK_PALETTE[0].color.to_hex()
        );
        assert_eq!(app.view.color_dock.selected_wildcard, None);
        assert!(
            (app.view.color_dock.last_rect.height() - initial_dock_rect.height()).abs() <= 1.0,
            "wildcard dot stays pinned in the dock without changing dock height"
        );

        // Click wildcard dot to alternate back, then click again while active to open pure Color Picker.
        for _click in 0..2 {
            for pressed in [true, false] {
                time += 0.04;
                let _ = step_editor_frame(
                    &ctx,
                    &mut app,
                    viewport,
                    time,
                    0.04,
                    vec![
                        egui::Event::PointerMoved(wildcard_pos),
                        egui::Event::PointerButton {
                            pos: wildcard_pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
            }
        }
        assert_eq!(app.session.active_pen().color, initial_ink_wildcard);
        assert!(app.view.color_picker.is_wildcard_mode());
        assert!(!app.view.color_picker.is_palette_mode());

        // Switching to Highlighter keeps a completely separate wildcard color.
        app.view.color_picker.close();
        app.session
            .execute("tool.select", &json!({ "tool": "Highlighter" }))
            .unwrap();
        for _ in 0..6 {
            time += 0.05;
            let _ = step_editor_frame(&ctx, &mut app, viewport, time, 0.05, Vec::new());
        }
        let hl_dock = app.view.color_dock.last_rect;
        let hl_wildcard_pos = egui::pos2(
            hl_dock.left() + COLOR_DOCK_INNER_MARGIN_X + COLOR_DOCK_WILDCARD_SIZE.x * 0.5,
            hl_dock.top()
                + COLOR_DOCK_INNER_MARGIN_Y
                + COLOR_DOCK_GRIP_SIZE.y
                + COLOR_DOCK_ITEM_GAP
                + COLOR_DOCK_DIVIDER_H
                + COLOR_DOCK_ITEM_GAP
                + COLOR_DOCK_WILDCARD_SIZE.y * 0.5,
        );
        for pressed in [true, false] {
            time += 0.04;
            let _ = step_editor_frame(
                &ctx,
                &mut app,
                viewport,
                time,
                0.04,
                vec![
                    egui::Event::PointerMoved(hl_wildcard_pos),
                    egui::Event::PointerButton {
                        pos: hl_wildcard_pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
        assert_eq!(app.session.active_pen().color, initial_hl_wildcard);
        assert_eq!(app.session.prefs.wildcard_ink, initial_ink_wildcard);
        assert_ne!(initial_ink_wildcard, initial_hl_wildcard);
    }

    fn find_slider_track_inside(
        shapes: &[egui::epaint::ClippedShape],
        tray_rect: egui::Rect,
    ) -> Option<egui::Rect> {
        let mut best: Option<egui::Rect> = None;
        fn visit(shape: &egui::Shape, tray_rect: egui::Rect, best: &mut Option<egui::Rect>) {
            match shape {
                egui::Shape::Rect(rs)
                    if tray_rect.contains_rect(rs.rect.shrink(0.5))
                        && (rs.rect.height() - PATH_SIZE_TRACK_HEIGHT).abs() <= 0.5
                        && rs.rect.width() >= 70.0 =>
                {
                    let replace = best.is_none_or(|cur| rs.rect.width() > cur.width());
                    if replace {
                        *best = Some(rs.rect);
                    }
                }
                egui::Shape::Vec(items) => {
                    for item in items {
                        visit(item, tray_rect, best);
                    }
                }
                _ => {}
            }
        }
        for clipped in shapes {
            visit(&clipped.shape, tray_rect, &mut best);
        }
        best
    }

    #[test]
    fn path_size_slider_adjusts_all_pens_shape_insert_and_selected_paths_with_single_undo() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 800.0);
        let t = Tokens::for_prefs(&app.session.prefs);
        let mut time = 0.0_f64;

        let settle_tray = |ctx: &egui::Context,
                           app: &mut PaperCraftApp,
                           time: &mut f64|
         -> (egui::Rect, egui::Rect) {
            let mut shapes = Vec::new();
            for _ in 0..4 {
                *time += 0.08;
                shapes = step_editor_frame(ctx, app, viewport, *time, 0.08, Vec::new()).0;
            }
            let tray = find_tray_frame_rect(&shapes, t.panel_bg, 90.0).expect("tray rect");
            let track = find_slider_track_inside(&shapes, tray).expect("slider track inside tray");
            (tray, track)
        };

        let click_pos =
            |ctx: &egui::Context, app: &mut PaperCraftApp, time: &mut f64, pos: egui::Pos2| {
                for pressed in [true, false] {
                    *time += 0.03;
                    let _ = step_editor_frame(
                        ctx,
                        app,
                        viewport,
                        *time,
                        0.03,
                        vec![
                            egui::Event::PointerMoved(pos),
                            egui::Event::PointerButton {
                                pos,
                                button: egui::PointerButton::Primary,
                                pressed,
                                modifiers: egui::Modifiers::NONE,
                            },
                        ],
                    );
                }
            };

        let drag_across = |ctx: &egui::Context,
                           app: &mut PaperCraftApp,
                           time: &mut f64,
                           start: egui::Pos2,
                           mid: egui::Pos2,
                           end: egui::Pos2| {
            *time += 0.03;
            let _ = step_editor_frame(
                ctx,
                app,
                viewport,
                *time,
                0.03,
                vec![
                    egui::Event::PointerMoved(start),
                    egui::Event::PointerButton {
                        pos: start,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
            for pos in [mid, end] {
                *time += 0.03;
                let _ = step_editor_frame(
                    ctx,
                    app,
                    viewport,
                    *time,
                    0.03,
                    vec![egui::Event::PointerMoved(pos)],
                );
            }
            *time += 0.03;
            let _ = step_editor_frame(
                ctx,
                app,
                viewport,
                *time,
                0.03,
                vec![
                    egui::Event::PointerMoved(end),
                    egui::Event::PointerButton {
                        pos: end,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        };

        // 1. All 5 pen kinds expose the 3 presets + horizontal slider and respond to clicks.
        for (tool_name, kind, expected_min_after_click) in [
            ("FountainPen", PenKind::FountainPen, 16.0_f32),
            ("BallPen", PenKind::BallPen, 16.0),
            ("BrushPen", PenKind::BrushPen, 16.0),
            ("Highlighter", PenKind::Highlighter, 42.0),
            ("Pencil", PenKind::Pencil, 10.0),
        ] {
            app.session
                .execute("tool.select", &json!({ "tool": tool_name }))
                .unwrap();
            let (_, track) = settle_tray(&ctx, &mut app, &mut time);
            let target = egui::pos2(track.left() + track.width() * 0.85, track.center().y);
            click_pos(&ctx, &mut app, &mut time, target);
            let actual = app.session.pen(kind).size;
            assert!(
                actual >= expected_min_after_click,
                "{tool_name}: expected slider click at 85% to raise size >= {expected_min_after_click}, got {actual}"
            );
        }

        // 2. Shape insert mode also exposes the slider and inserts geometric shapes at that width.
        app.session
            .execute("tool.select", &json!({ "tool": "FountainPen" }))
            .unwrap();
        app.view.shape_insert_mode = true;
        let (_, shape_insert_track) = settle_tray(&ctx, &mut app, &mut time);
        let insert_target = egui::pos2(
            shape_insert_track.left() + shape_insert_track.width() * 0.75,
            shape_insert_track.center().y,
        );
        click_pos(&ctx, &mut app, &mut time, insert_target);
        let expected_shape_w = app.session.pen(PenKind::FountainPen).size;
        assert!(expected_shape_w > 12.0);
        app.session
            .execute(
                "shape.insert",
                &json!({ "kind": "Rectangle", "x1": 100.0, "y1": 100.0, "x2": 220.0, "y2": 180.0 }),
            )
            .unwrap();
        assert!((app.session.doc.shapes[0].width - expected_shape_w).abs() < 0.05);
        app.view.shape_insert_mode = false;

        // 3. Selected stroke: dragging slider updates stroke width and coalesces into 1 Undo step.
        app.session
            .execute(
                "stroke.draw",
                &json!({
                    "pen": papercraft_doc::PenSettings::fountain_pen(),
                    "points": [
                        { "x": 80.0, "y": 80.0, "pressure": 0.5 },
                        { "x": 160.0, "y": 110.0, "pressure": 0.6 },
                    ]
                }),
            )
            .unwrap();
        let stroke_id = app.session.doc.strokes[0].id;
        let orig_stroke_size = app.session.doc.strokes[0].pen.size;
        crate::activate_select_tool(&mut app);
        app.view.selected_object = Some(crate::SelectedObject::Stroke(stroke_id));
        app.view.selected_objects = vec![crate::SelectedObject::Stroke(stroke_id)];
        let (_, stroke_track) = settle_tray(&ctx, &mut app, &mut time);
        drag_across(
            &ctx,
            &mut app,
            &mut time,
            egui::pos2(
                stroke_track.left() + stroke_track.width() * 0.25,
                stroke_track.center().y,
            ),
            egui::pos2(
                stroke_track.left() + stroke_track.width() * 0.55,
                stroke_track.center().y,
            ),
            egui::pos2(
                stroke_track.left() + stroke_track.width() * 0.90,
                stroke_track.center().y,
            ),
        );
        let dragged_stroke_size = app.session.doc.strokes[0].pen.size;
        assert!(
            dragged_stroke_size > 18.0,
            "expected selected stroke drag to reach > 18 pt, got {dragged_stroke_size}"
        );
        app.session.execute("edit.undo", &json!({})).unwrap();
        assert!(
            (app.session.doc.strokes[0].pen.size - orig_stroke_size).abs() < 0.05,
            "single edit.undo must restore original stroke size {orig_stroke_size}, got {}",
            app.session.doc.strokes[0].pen.size
        );

        // 4. Selected geometric shape: dragging slider updates shape width and coalesces into 1 Undo step.
        let orig_shape_width = app.session.doc.shapes[0].width;
        app.view.selected_object = Some(crate::SelectedObject::Shape(0));
        app.view.selected_objects = vec![crate::SelectedObject::Shape(0)];
        let (_, sel_shape_track) = settle_tray(&ctx, &mut app, &mut time);
        drag_across(
            &ctx,
            &mut app,
            &mut time,
            egui::pos2(
                sel_shape_track.left() + sel_shape_track.width() * 0.60,
                sel_shape_track.center().y,
            ),
            egui::pos2(
                sel_shape_track.left() + sel_shape_track.width() * 0.35,
                sel_shape_track.center().y,
            ),
            egui::pos2(
                sel_shape_track.left() + sel_shape_track.width() * 0.10,
                sel_shape_track.center().y,
            ),
        );
        let dragged_shape_width = app.session.doc.shapes[0].width;
        assert!(
            dragged_shape_width < 4.5,
            "expected selected shape drag to reach < 4.5 pt, got {dragged_shape_width}"
        );
        app.session.execute("edit.undo", &json!({})).unwrap();
        assert!(
            (app.session.doc.shapes[0].width - orig_shape_width).abs() < 0.05,
            "single edit.undo must restore original shape width {orig_shape_width}, got {}",
            app.session.doc.shapes[0].width
        );
    }

    #[test]
    fn pen_context_tray_smoothing_popover_toggles_and_adjusts_strength() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 800.0);
        let mut time = 0.0_f64;

        let settle = |ctx: &egui::Context, app: &mut PaperCraftApp, time: &mut f64| {
            let mut shapes = Vec::new();
            for _ in 0..4 {
                *time += 0.08;
                shapes = step_editor_frame(ctx, app, viewport, *time, 0.08, Vec::new()).0;
            }
            shapes
        };

        let find_text =
            |shapes: &[egui::epaint::ClippedShape], needle: &str| -> Option<egui::Pos2> {
                fn visit(shape: &egui::Shape, needle: &str) -> Option<egui::Pos2> {
                    match shape {
                        egui::Shape::Text(t) if t.galley.text() == needle => {
                            Some(t.pos + t.galley.rect.center().to_vec2())
                        }
                        egui::Shape::Vec(items) => items.iter().find_map(|s| visit(s, needle)),
                        _ => None,
                    }
                }
                shapes.iter().find_map(|c| visit(&c.shape, needle))
            };

        let click_at =
            |ctx: &egui::Context, app: &mut PaperCraftApp, time: &mut f64, pos: egui::Pos2| {
                for pressed in [true, false] {
                    *time += 0.03;
                    let _ = step_editor_frame(
                        ctx,
                        app,
                        viewport,
                        *time,
                        0.03,
                        vec![
                            egui::Event::PointerMoved(pos),
                            egui::Event::PointerButton {
                                pos,
                                button: egui::PointerButton::Primary,
                                pressed,
                                modifiers: egui::Modifiers::NONE,
                            },
                        ],
                    );
                }
            };

        let collect_all_texts = |shapes: &[egui::epaint::ClippedShape]| -> String {
            let mut out = String::new();
            fn visit(shape: &egui::Shape, buf: &mut String) {
                match shape {
                    egui::Shape::Text(t) => {
                        buf.push_str(t.galley.text());
                        buf.push('\n');
                    }
                    egui::Shape::Vec(items) => {
                        for s in items {
                            visit(s, buf);
                        }
                    }
                    _ => {}
                }
            }
            for c in shapes {
                visit(&c.shape, &mut out);
            }
            out
        };

        let shapes = settle(&ctx, &mut app, &mut time);
        let pill_pos =
            find_text(&shapes, "50%").expect("default 50% smoothing pill in context tray");
        assert_eq!(
            app.session.pen(PenKind::FountainPen).smoothing.preset(),
            papercraft_doc::StabilizationPreset::ArithmeticBuffer10
        );
        assert_eq!(
            app.session.pen(PenKind::FountainPen).smoothing.buffer_size,
            10
        );
        click_at(&ctx, &mut app, &mut time, pill_pos);
        assert!(app.view.smoothing_popover_open);

        let pop_shapes = settle(&ctx, &mut app, &mut time);
        let pop_texts = collect_all_texts(&pop_shapes);
        assert!(!pop_texts.contains("Style:"));
        assert!(!pop_texts.contains("All styles"));
        assert!(!pop_texts.contains("buffer"));
        assert!(!pop_texts.contains("20"));
        let off_pos = find_text(&pop_shapes, "Off").expect("Off level inside smoothing popover");
        click_at(&ctx, &mut app, &mut time, off_pos);
        assert!(
            app.session
                .pen(PenKind::FountainPen)
                .smoothing
                .is_smoothing_disabled()
        );
        assert!(
            app.session.prefs.pen_smoothings[PenKind::FountainPen.index()].is_smoothing_disabled()
        );

        let pop_shapes2 = settle(&ctx, &mut app, &mut time);
        let high_pos =
            find_text(&pop_shapes2, "High").expect("High level inside smoothing popover");
        click_at(&ctx, &mut app, &mut time, high_pos);
        assert_eq!(
            app.session.pen(PenKind::FountainPen).smoothing.preset(),
            papercraft_doc::StabilizationPreset::ArithmeticBuffer10
        );
        assert_eq!(
            app.session
                .pen(PenKind::FountainPen)
                .smoothing
                .strength_percent(),
            80
        );
        assert_eq!(
            app.session.pen(PenKind::FountainPen).smoothing.buffer_size,
            16
        );
        assert_eq!(
            app.session.prefs.pen_smoothings[PenKind::FountainPen.index()].strength_percent(),
            80
        );

        // Switching to BallPen keeps its independent 50% (buffer size 10) smoothing setting.
        time += 0.03;
        let _ = step_editor_frame(
            &ctx,
            &mut app,
            viewport,
            time,
            0.03,
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(!app.view.smoothing_popover_open);

        app.session
            .execute("tool.select", &json!({ "tool": "BallPen" }))
            .unwrap();
        let ball_shapes = settle(&ctx, &mut app, &mut time);
        let ball_pill = find_text(&ball_shapes, "50%").expect("BallPen starts with default 50%");
        assert_eq!(app.session.pen(PenKind::BallPen).smoothing.buffer_size, 10);
        click_at(&ctx, &mut app, &mut time, ball_pill);
        assert!(app.view.smoothing_popover_open);

        let ball_pop = settle(&ctx, &mut app, &mut time);
        let low_pos = find_text(&ball_pop, "Low").expect("Low level inside BallPen popover");
        click_at(&ctx, &mut app, &mut time, low_pos);
        assert_eq!(
            app.session
                .pen(PenKind::BallPen)
                .smoothing
                .strength_percent(),
            25
        );
        assert_eq!(app.session.pen(PenKind::BallPen).smoothing.buffer_size, 5);
        assert_eq!(
            app.session
                .pen(PenKind::FountainPen)
                .smoothing
                .strength_percent(),
            80
        );
        assert_eq!(
            app.session.pen(PenKind::FountainPen).smoothing.buffer_size,
            16
        );

        // Pressing Escape closes the smoothing popover.
        time += 0.03;
        let _ = step_editor_frame(
            &ctx,
            &mut app,
            viewport,
            time,
            0.03,
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(!app.view.smoothing_popover_open);
    }

    #[test]
    fn shape_context_tray_omits_fill_and_opacity_pills_while_keeping_line_styles() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);

        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 800.0);
        let t = Tokens::for_prefs(&app.session.prefs);
        let mut time = 0.0_f64;

        let assert_no_fill_controls =
            |ctx: &egui::Context, app: &mut PaperCraftApp, time: &mut f64, label: &str| {
                let mut shapes = Vec::new();
                for _ in 0..4 {
                    *time += 0.08;
                    shapes = step_editor_frame(ctx, app, viewport, *time, 0.08, Vec::new()).0;
                }
                let tray_rect =
                    find_tray_frame_rect(&shapes, t.panel_bg, 90.0).expect("shape top tray");
                let boxes = collect_text_boxes_inside(&shapes, tray_rect);
                for forbidden in ["Fill", "20%", "45%", "85%"] {
                    assert!(
                        !boxes.iter().any(|(txt, _)| txt == forbidden),
                        "{label}: fixed top tray must not contain {forbidden:?}, got {boxes:?}"
                    );
                }
                assert!(
                    boxes.iter().any(|(txt, _)| txt == "Rectangle"),
                    "{label}: expected shape kind controls in top tray, got {boxes:?}"
                );
                fn count_swatch_dots(shape: &egui::Shape, tray_rect: egui::Rect) -> usize {
                    match shape {
                        egui::Shape::Circle(c)
                            if c.fill != egui::Color32::TRANSPARENT
                                && tray_rect.contains(c.center)
                                && (c.radius - 6.5).abs() < 0.2 =>
                        {
                            1
                        }
                        egui::Shape::Mesh(m)
                            if m.vertices.len() == 129
                                && m.indices.len() == 64 * 9
                                && m.vertices[0].color != egui::Color32::TRANSPARENT
                                && tray_rect.contains(m.vertices[0].pos) =>
                        {
                            let c = m.vertices[0].pos;
                            let r = 0.5
                                * (m.vertices[1].pos.distance(c) + m.vertices[2].pos.distance(c));
                            usize::from((r - 6.5).abs() < 0.2)
                        }
                        egui::Shape::Vec(items) => {
                            items.iter().map(|s| count_swatch_dots(s, tray_rect)).sum()
                        }
                        _ => 0,
                    }
                }
                let swatch_dots: usize = shapes
                    .iter()
                    .map(|c| count_swatch_dots(&c.shape, tray_rect))
                    .sum();
                assert_eq!(
                    swatch_dots, 0,
                    "{label}: fixed top context tray must not contain fill color dots"
                );
            };

        // 1. ShapeInsert mode.
        app.view.shape_insert_mode = true;
        app.view.shape_fill_enabled = true;
        app.view.shape_fill_color =
            Some(papercraft_color::Color::from_rgba8(0x28, 0x66, 0xE8, 115));
        assert_no_fill_controls(&ctx, &mut app, &mut time, "ShapeInsert");
        app.view.shape_insert_mode = false;

        // 2. Single selected shape.
        app.session
            .execute(
                "shape.insert",
                &json!({
                    "kind": "Rectangle",
                    "x1": 100.0,
                    "y1": 100.0,
                    "x2": 220.0,
                    "y2": 180.0,
                    "fill_color": papercraft_color::Color::from_rgba8(0x28, 0x66, 0xE8, 115),
                }),
            )
            .unwrap();
        crate::activate_select_tool(&mut app);
        app.view.selected_object = Some(crate::SelectedObject::Shape(0));
        app.view.selected_objects = vec![crate::SelectedObject::Shape(0)];
        assert_no_fill_controls(&ctx, &mut app, &mut time, "SingleShape");

        // 3. Multi-selected shapes.
        app.session
            .execute(
                "shape.insert",
                &json!({
                    "kind": "Ellipse",
                    "x1": 260.0,
                    "y1": 100.0,
                    "x2": 360.0,
                    "y2": 180.0,
                }),
            )
            .unwrap();
        app.view.selected_objects = vec![
            crate::SelectedObject::Shape(0),
            crate::SelectedObject::Shape(1),
        ];
        assert_no_fill_controls(&ctx, &mut app, &mut time, "MultiShape");
    }

    #[test]
    fn floating_color_dock_shape_selection_switches_border_and_fill_uses_wheel_and_no_color() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);

        let initial_border = papercraft_color::Color::from_rgba8(0x11, 0x18, 0x27, 255);
        app.session
            .execute(
                "shape.insert",
                &json!({
                    "kind": "Rectangle",
                    "x1": 120.0,
                    "y1": 120.0,
                    "x2": 280.0,
                    "y2": 220.0,
                    "color": initial_border,
                }),
            )
            .unwrap();
        crate::activate_select_tool(&mut app);
        app.view.selected_object = Some(crate::SelectedObject::Shape(0));
        app.view.selected_objects = vec![crate::SelectedObject::Shape(0)];

        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 800.0);
        let mut time = 0.0_f64;
        let settle = |ctx: &egui::Context, app: &mut PaperCraftApp, time: &mut f64| {
            let mut shapes = Vec::new();
            for _ in 0..5 {
                *time += 0.08;
                shapes = step_editor_frame(ctx, app, viewport, *time, 0.08, Vec::new()).0;
            }
            shapes
        };
        let click_at =
            |ctx: &egui::Context, app: &mut PaperCraftApp, time: &mut f64, pos: egui::Pos2| {
                for pressed in [true, false] {
                    *time += 0.04;
                    let _ = step_editor_frame(
                        ctx,
                        app,
                        viewport,
                        *time,
                        0.04,
                        vec![
                            egui::Event::PointerMoved(pos),
                            egui::Event::PointerButton {
                                pos,
                                button: egui::PointerButton::Primary,
                                pressed,
                                modifiers: egui::Modifiers::NONE,
                            },
                        ],
                    );
                }
            };

        let shapes = settle(&ctx, &mut app, &mut time);
        let dock_rect = app.view.color_dock.last_rect;
        assert!(dock_rect.is_positive());
        let dock_texts = collect_text_boxes_inside(&shapes, dock_rect);
        let border_pos = dock_texts
            .iter()
            .find(|(txt, _)| txt == "Border")
            .map(|(_, r)| r.center())
            .expect("Border toggle inside floating color dock");
        let fill_pos = dock_texts
            .iter()
            .find(|(txt, _)| txt == "Fill")
            .map(|(_, r)| r.center())
            .expect("Fill toggle inside floating color dock");

        // 1. Switch to Fill and click swatch #3 (Crimson Red) in the 2-column grid.
        click_at(&ctx, &mut app, &mut time, fill_pos);
        assert_eq!(app.view.shape_color_target, crate::ShapeColorTarget::Fill);

        let special_y = dock_rect.top()
            + COLOR_DOCK_INNER_MARGIN_Y
            + COLOR_DOCK_GRIP_SIZE.y
            + COLOR_DOCK_ITEM_GAP
            + COLOR_DOCK_DIVIDER_H
            + COLOR_DOCK_ITEM_GAP
            + COLOR_DOCK_SHAPE_SWITCH_H
            + COLOR_DOCK_ITEM_GAP
            + COLOR_DOCK_DIVIDER_H
            + COLOR_DOCK_ITEM_GAP
            + COLOR_DOCK_SHAPE_SPECIAL_SIZE.y * 0.5;
        let wc_pos = egui::pos2(
            dock_rect.center().x - (COLOR_DOCK_SHAPE_SPECIAL_SIZE.x + COLOR_DOCK_ITEM_GAP) * 0.5,
            special_y,
        );
        let no_color_pos = egui::pos2(
            dock_rect.center().x + (COLOR_DOCK_SHAPE_SPECIAL_SIZE.x + COLOR_DOCK_ITEM_GAP) * 0.5,
            special_y,
        );
        let swatch_row0_y = special_y
            + COLOR_DOCK_SHAPE_SPECIAL_SIZE.y * 0.5
            + COLOR_DOCK_ITEM_GAP
            + COLOR_DOCK_DIVIDER_H
            + COLOR_DOCK_ITEM_GAP
            + COLOR_DOCK_SHAPE_SWATCH_SIZE.y * 0.5;
        let swatch_crimson_pos = egui::pos2(
            dock_rect.center().x + (COLOR_DOCK_SHAPE_SWATCH_SIZE.x + COLOR_DOCK_ITEM_GAP) * 0.5,
            swatch_row0_y + COLOR_DOCK_SHAPE_SWATCH_SIZE.y + COLOR_DOCK_ITEM_GAP,
        );

        click_at(&ctx, &mut app, &mut time, swatch_crimson_pos);
        let fill_after_swatch = app.session.doc.shapes[0]
            .fill_color
            .expect("fill_color set from floating dock swatch");
        assert!(same_rgb(
            fill_after_swatch,
            papercraft_color::INK_PALETTE[3].color
        ));
        assert!(same_rgb(app.session.doc.shapes[0].color, initial_border));

        // 2. Open Custom Color wheel popover on Fill (click 1 selects wildcard, click 2 opens wheel).
        click_at(&ctx, &mut app, &mut time, wc_pos);
        click_at(&ctx, &mut app, &mut time, wc_pos);
        assert!(app.view.color_picker.is_wildcard_mode());
        let pop_shapes = settle(&ctx, &mut app, &mut time);
        assert!(collect_text_shapes(&pop_shapes).contains("Shape Fill Color"));

        let sv_rect = pop_shapes
            .iter()
            .filter_map(|c| match &c.shape {
                egui::Shape::Mesh(m) => {
                    let mut r = egui::Rect::NOTHING;
                    for v in &m.vertices {
                        r.extend_with(v.pos);
                    }
                    if r.height() >= 100.0 { Some(r) } else { None }
                }
                _ => None,
            })
            .next()
            .expect("SV square mesh in Shape Fill Color popover");
        let wheel_pick_pos = egui::pos2(sv_rect.right() - 10.0, sv_rect.top() + 10.0);
        click_at(&ctx, &mut app, &mut time, wheel_pick_pos);
        let fill_after_wheel = app.session.doc.shapes[0]
            .fill_color
            .expect("fill_color set from color wheel");
        assert!(!same_rgb(
            fill_after_wheel,
            papercraft_color::INK_PALETTE[3].color
        ));
        assert!(same_rgb(app.session.doc.shapes[0].color, initial_border));

        // 3. Click No Color on Fill -> clears fill_color while preserving border.
        click_at(&ctx, &mut app, &mut time, no_color_pos);
        assert!(app.session.doc.shapes[0].fill_color.is_none());
        assert!(!app.view.color_picker.open);
        assert!(same_rgb(app.session.doc.shapes[0].color, initial_border));

        // 4. Switch to Border, click No Color -> border alpha becomes 0.0; click swatch -> restored opaque.
        click_at(&ctx, &mut app, &mut time, border_pos);
        assert_eq!(app.view.shape_color_target, crate::ShapeColorTarget::Border);
        click_at(&ctx, &mut app, &mut time, no_color_pos);
        assert_eq!(app.session.doc.shapes[0].color.a, 0.0);

        click_at(&ctx, &mut app, &mut time, swatch_crimson_pos);
        assert!(app.session.doc.shapes[0].color.a > 0.99);
        assert!(same_rgb(
            app.session.doc.shapes[0].color,
            papercraft_color::INK_PALETTE[3].color
        ));
        assert!(app.session.doc.shapes[0].fill_color.is_none());
    }

    #[test]
    fn floating_color_dock_exposes_border_and_fill_for_custom_closed_polygon() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);

        let custom_verts = [
            (200.0, 100.0),
            (320.0, 115.0),
            (305.0, 220.0),
            (255.0, 200.0),
            (260.0, 275.0),
            (330.0, 280.0),
            (300.0, 365.0),
            (250.0, 350.0),
            (248.0, 420.0),
            (170.0, 395.0),
            (185.0, 165.0),
            (240.0, 178.0),
            (200.0, 100.0),
        ];
        let mut samples = Vec::new();
        for w in custom_verts.windows(2) {
            for step in 0..6 {
                let t = f64::from(step) / 6.0;
                samples.push(papercraft_doc::StrokeSample::from_xy_pressure(
                    w[0].0 + (w[1].0 - w[0].0) * t,
                    w[0].1 + (w[1].1 - w[0].1) * t,
                    0.7,
                ));
            }
        }
        samples.push(papercraft_doc::StrokeSample::from_xy_pressure(
            200.0, 100.0, 0.7,
        ));
        app.session.begin_live_stroke(samples[0]);
        for &sample in samples.iter().skip(1) {
            app.session.update_live_stroke(sample);
        }
        assert!(app.session.lock_live_stroke_straight());
        assert!(matches!(
            app.session.finish_live_stroke_with_shape(),
            Some(papercraft_engine::FinishedLiveDraw::Shape { index: 0, .. })
        ));

        app.session
            .execute("tool.select", &json!({ "tool": "Select" }))
            .unwrap();
        app.view.selected_object = Some(crate::SelectedObject::Shape(0));
        app.view.selected_objects = vec![crate::SelectedObject::Shape(0)];
        assert!(is_shape_color_context(&app));

        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 800.0);
        let mut time = 0.0_f64;
        let mut shapes = Vec::new();
        for _ in 0..4 {
            time += 0.08;
            shapes = step_editor_frame(&ctx, &mut app, viewport, time, 0.08, Vec::new()).0;
        }
        let dock_rect = app.view.color_dock.last_rect;
        let dock_texts = collect_text_boxes_inside(&shapes, dock_rect);
        assert!(
            dock_texts.iter().any(|(txt, _)| txt == "Border"),
            "custom closed polygon must expose Border option in color dock"
        );
        assert!(
            dock_texts.iter().any(|(txt, _)| txt == "Fill"),
            "custom closed polygon must expose Fill option in color dock"
        );

        app.view.shape_color_target = crate::ShapeColorTarget::Fill;
        let fill = papercraft_color::Color::from_rgba8(244, 114, 182, 255);
        apply_shape_color_from_dock(&mut app, Some(fill));
        assert_eq!(app.session.doc.shapes[0].fill_color, Some(fill));
    }

    #[test]
    fn floating_color_dock_shape_insert_mode_keeps_pen_color_and_commits_borderless_filled_shape() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
        let orig_pen_color = app.session.active_pen().color;
        assert!(orig_pen_color.a > 0.99);

        app.view.shape_insert_mode = true;
        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 800.0);
        let mut time = 0.0_f64;
        let mut shapes = Vec::new();
        for _ in 0..5 {
            time += 0.08;
            shapes = step_editor_frame(&ctx, &mut app, viewport, time, 0.08, Vec::new()).0;
        }
        let dock_rect = app.view.color_dock.last_rect;
        let dock_texts = collect_text_boxes_inside(&shapes, dock_rect);
        let border_pos = dock_texts
            .iter()
            .find(|(txt, _)| txt == "Border")
            .map(|(_, r)| r.center())
            .expect("Border toggle in ShapeInsert dock");
        let fill_pos = dock_texts
            .iter()
            .find(|(txt, _)| txt == "Fill")
            .map(|(_, r)| r.center())
            .expect("Fill toggle in ShapeInsert dock");

        let click_at =
            |ctx: &egui::Context, app: &mut PaperCraftApp, time: &mut f64, pos: egui::Pos2| {
                for pressed in [true, false] {
                    *time += 0.04;
                    let _ = step_editor_frame(
                        ctx,
                        app,
                        viewport,
                        *time,
                        0.04,
                        vec![
                            egui::Event::PointerMoved(pos),
                            egui::Event::PointerButton {
                                pos,
                                button: egui::PointerButton::Primary,
                                pressed,
                                modifiers: egui::Modifiers::NONE,
                            },
                        ],
                    );
                }
            };

        let special_y = dock_rect.top()
            + COLOR_DOCK_INNER_MARGIN_Y
            + COLOR_DOCK_GRIP_SIZE.y
            + COLOR_DOCK_ITEM_GAP
            + COLOR_DOCK_DIVIDER_H
            + COLOR_DOCK_ITEM_GAP
            + COLOR_DOCK_SHAPE_SWITCH_H
            + COLOR_DOCK_ITEM_GAP
            + COLOR_DOCK_DIVIDER_H
            + COLOR_DOCK_ITEM_GAP
            + COLOR_DOCK_SHAPE_SPECIAL_SIZE.y * 0.5;
        let no_color_pos = egui::pos2(
            dock_rect.center().x + (COLOR_DOCK_SHAPE_SPECIAL_SIZE.x + COLOR_DOCK_ITEM_GAP) * 0.5,
            special_y,
        );
        let swatch_row0_y = special_y
            + COLOR_DOCK_SHAPE_SPECIAL_SIZE.y * 0.5
            + COLOR_DOCK_ITEM_GAP
            + COLOR_DOCK_DIVIDER_H
            + COLOR_DOCK_ITEM_GAP
            + COLOR_DOCK_SHAPE_SWATCH_SIZE.y * 0.5;
        let swatch_crimson_pos = egui::pos2(
            dock_rect.center().x + (COLOR_DOCK_SHAPE_SWATCH_SIZE.x + COLOR_DOCK_ITEM_GAP) * 0.5,
            swatch_row0_y + COLOR_DOCK_SHAPE_SWATCH_SIZE.y + COLOR_DOCK_ITEM_GAP,
        );

        click_at(&ctx, &mut app, &mut time, fill_pos);
        click_at(&ctx, &mut app, &mut time, swatch_crimson_pos);
        click_at(&ctx, &mut app, &mut time, border_pos);
        click_at(&ctx, &mut app, &mut time, no_color_pos);

        assert_eq!(effective_shape_insert_border(&app), None);
        let eff_fill = effective_shape_insert_fill(&app).expect("fill enabled");
        assert!(same_rgb(eff_fill, papercraft_color::INK_PALETTE[3].color));
        assert_eq!(
            app.session.active_pen().color,
            orig_pen_color,
            "setting shape border to No Color must never mutate pen.color"
        );

        // Drag on the canvas to insert a borderless filled shape.
        let canvas_rect = app.view.last_canvas_rect.expect("canvas rect");
        let p0 = canvas_rect.center() - Vec2::new(40.0, 30.0);
        let p1 = canvas_rect.center() + Vec2::new(40.0, 30.0);
        for (pos, pressed) in [(p0, true), (p1, false)] {
            time += 0.04;
            let _ = step_editor_frame(
                &ctx,
                &mut app,
                viewport,
                time,
                0.04,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
        assert_eq!(app.session.doc.shapes.len(), 1);
        assert_eq!(app.session.doc.shapes[0].color.a, 0.0);
        let committed_fill = app.session.doc.shapes[0]
            .fill_color
            .expect("inserted shape carries fill color");
        assert!(same_rgb(
            committed_fill,
            papercraft_color::INK_PALETTE[3].color
        ));
        assert!(!app.view.shape_insert_mode);
        assert_eq!(app.session.active_tool, ToolKind::Select);
        assert_eq!(
            app.view.selected_objects,
            vec![crate::SelectedObject::Shape(0)]
        );

        // Context tray and color dock immediately open editing for the inserted shape.
        for _ in 0..4 {
            time += 0.08;
            shapes = step_editor_frame(&ctx, &mut app, viewport, time, 0.08, Vec::new()).0;
        }
        let sel_dock_rect = app.view.color_dock.last_rect;
        let sel_dock_texts = collect_text_boxes_inside(&shapes, sel_dock_rect);
        let sel_border_pos = sel_dock_texts
            .iter()
            .find(|(txt, _)| txt == "Border")
            .map(|(_, r)| r.center())
            .expect("Border toggle in Selection color dock after shape insert");
        let sel_swatch_ocean_pos = egui::pos2(
            dock_rect.center().x - (COLOR_DOCK_SHAPE_SWATCH_SIZE.x + COLOR_DOCK_ITEM_GAP) * 0.5,
            swatch_row0_y + COLOR_DOCK_SHAPE_SWATCH_SIZE.y + COLOR_DOCK_ITEM_GAP,
        );
        click_at(&ctx, &mut app, &mut time, sel_border_pos);
        click_at(&ctx, &mut app, &mut time, sel_swatch_ocean_pos);
        assert!(
            app.session.doc.shapes[0].color.a > 0.99,
            "clicking Border swatch right after shape creation must style the new shape directly"
        );
    }

    #[test]
    fn floating_color_dock_multi_shape_selection_updates_and_undoes_atomically() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);

        app.session
            .execute(
                "shape.insert",
                &json!({ "kind": "Rectangle", "x1": 80.0, "y1": 80.0, "x2": 180.0, "y2": 160.0 }),
            )
            .unwrap();
        app.session
            .execute(
                "shape.insert",
                &json!({ "kind": "Ellipse", "x1": 220.0, "y1": 80.0, "x2": 320.0, "y2": 160.0 }),
            )
            .unwrap();
        crate::activate_select_tool(&mut app);
        app.view.selected_objects = vec![
            crate::SelectedObject::Shape(0),
            crate::SelectedObject::Shape(1),
        ];

        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 800.0);
        let mut time = 0.0_f64;
        let mut shapes = Vec::new();
        for _ in 0..5 {
            time += 0.08;
            shapes = step_editor_frame(&ctx, &mut app, viewport, time, 0.08, Vec::new()).0;
        }
        let dock_rect = app.view.color_dock.last_rect;
        let dock_texts = collect_text_boxes_inside(&shapes, dock_rect);
        let border_pos = dock_texts
            .iter()
            .find(|(txt, _)| txt == "Border")
            .map(|(_, r)| r.center())
            .expect("Border toggle");
        let fill_pos = dock_texts
            .iter()
            .find(|(txt, _)| txt == "Fill")
            .map(|(_, r)| r.center())
            .expect("Fill toggle");

        let click_at =
            |ctx: &egui::Context, app: &mut PaperCraftApp, time: &mut f64, pos: egui::Pos2| {
                for pressed in [true, false] {
                    *time += 0.04;
                    let _ = step_editor_frame(
                        ctx,
                        app,
                        viewport,
                        *time,
                        0.04,
                        vec![
                            egui::Event::PointerMoved(pos),
                            egui::Event::PointerButton {
                                pos,
                                button: egui::PointerButton::Primary,
                                pressed,
                                modifiers: egui::Modifiers::NONE,
                            },
                        ],
                    );
                }
            };

        let special_y = dock_rect.top()
            + COLOR_DOCK_INNER_MARGIN_Y
            + COLOR_DOCK_GRIP_SIZE.y
            + COLOR_DOCK_ITEM_GAP
            + COLOR_DOCK_DIVIDER_H
            + COLOR_DOCK_ITEM_GAP
            + COLOR_DOCK_SHAPE_SWITCH_H
            + COLOR_DOCK_ITEM_GAP
            + COLOR_DOCK_DIVIDER_H
            + COLOR_DOCK_ITEM_GAP
            + COLOR_DOCK_SHAPE_SPECIAL_SIZE.y * 0.5;
        let no_color_pos = egui::pos2(
            dock_rect.center().x + (COLOR_DOCK_SHAPE_SPECIAL_SIZE.x + COLOR_DOCK_ITEM_GAP) * 0.5,
            special_y,
        );
        let swatch_row0_y = special_y
            + COLOR_DOCK_SHAPE_SPECIAL_SIZE.y * 0.5
            + COLOR_DOCK_ITEM_GAP
            + COLOR_DOCK_DIVIDER_H
            + COLOR_DOCK_ITEM_GAP
            + COLOR_DOCK_SHAPE_SWATCH_SIZE.y * 0.5;
        let swatch_cobalt_pos = egui::pos2(
            dock_rect.center().x + (COLOR_DOCK_SHAPE_SWATCH_SIZE.x + COLOR_DOCK_ITEM_GAP) * 0.5,
            swatch_row0_y,
        );

        click_at(&ctx, &mut app, &mut time, fill_pos);
        click_at(&ctx, &mut app, &mut time, swatch_cobalt_pos);
        assert!(app.session.doc.shapes.iter().all(|s| {
            s.fill_color
                .is_some_and(|fc| same_rgb(fc, papercraft_color::INK_PALETTE[1].color))
        }));

        click_at(&ctx, &mut app, &mut time, no_color_pos);
        assert!(
            app.session
                .doc
                .shapes
                .iter()
                .all(|s| s.fill_color.is_none())
        );
        app.session.execute("edit.undo", &json!({})).unwrap();
        assert!(app.session.doc.shapes.iter().all(|s| {
            s.fill_color
                .is_some_and(|fc| same_rgb(fc, papercraft_color::INK_PALETTE[1].color))
        }));

        click_at(&ctx, &mut app, &mut time, border_pos);
        click_at(&ctx, &mut app, &mut time, no_color_pos);
        assert!(app.session.doc.shapes.iter().all(|s| s.color.a == 0.0));
        app.session.execute("edit.undo", &json!({})).unwrap();
        assert!(app.session.doc.shapes.iter().all(|s| s.color.a > 0.99));
    }

    #[test]
    fn color_picker_alpha_applies_to_shapes_pens_text_and_handles_zero_percent_gracefully() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);

        app.session
            .execute(
                "shape.insert",
                &json!({
                    "kind": "Rectangle",
                    "x1": 100.0,
                    "y1": 100.0,
                    "x2": 260.0,
                    "y2": 200.0,
                }),
            )
            .unwrap();
        crate::activate_select_tool(&mut app);
        app.view.selected_object = Some(crate::SelectedObject::Shape(0));
        app.view.selected_objects = vec![crate::SelectedObject::Shape(0)];

        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 800.0);
        let mut time = 0.0_f64;
        let settle = |ctx: &egui::Context, app: &mut PaperCraftApp, time: &mut f64| {
            let mut shapes = Vec::new();
            for _ in 0..5 {
                *time += 0.08;
                shapes = step_editor_frame(ctx, app, viewport, *time, 0.08, Vec::new()).0;
            }
            shapes
        };
        let click_at =
            |ctx: &egui::Context, app: &mut PaperCraftApp, time: &mut f64, pos: egui::Pos2| {
                for pressed in [true, false] {
                    *time += 0.04;
                    let _ = step_editor_frame(
                        ctx,
                        app,
                        viewport,
                        *time,
                        0.04,
                        vec![
                            egui::Event::PointerMoved(pos),
                            egui::Event::PointerButton {
                                pos,
                                button: egui::PointerButton::Primary,
                                pressed,
                                modifiers: egui::Modifiers::NONE,
                            },
                        ],
                    );
                }
            };
        let find_alpha_bar = |shapes: &[egui::epaint::ClippedShape]| {
            shapes
                .iter()
                .filter_map(|c| match &c.shape {
                    egui::Shape::Mesh(m) => {
                        let mut r = egui::Rect::NOTHING;
                        for v in &m.vertices {
                            r.extend_with(v.pos);
                        }
                        if (r.width() - 232.0).abs() < 2.0 && (r.height() - 14.0).abs() < 2.0 {
                            Some(r)
                        } else {
                            None
                        }
                    }
                    _ => None,
                })
                .next()
        };

        let shapes = settle(&ctx, &mut app, &mut time);
        let dock_rect = app.view.color_dock.last_rect;
        let dock_texts = collect_text_boxes_inside(&shapes, dock_rect);
        let border_pos = dock_texts
            .iter()
            .find(|(txt, _)| txt == "Border")
            .map(|(_, r)| r.center())
            .expect("Border toggle");
        let fill_pos = dock_texts
            .iter()
            .find(|(txt, _)| txt == "Fill")
            .map(|(_, r)| r.center())
            .expect("Fill toggle");

        let special_y = dock_rect.top()
            + COLOR_DOCK_INNER_MARGIN_Y
            + COLOR_DOCK_GRIP_SIZE.y
            + COLOR_DOCK_ITEM_GAP
            + COLOR_DOCK_DIVIDER_H
            + COLOR_DOCK_ITEM_GAP
            + COLOR_DOCK_SHAPE_SWITCH_H
            + COLOR_DOCK_ITEM_GAP
            + COLOR_DOCK_DIVIDER_H
            + COLOR_DOCK_ITEM_GAP
            + COLOR_DOCK_SHAPE_SPECIAL_SIZE.y * 0.5;
        let wc_pos = egui::pos2(
            dock_rect.center().x - (COLOR_DOCK_SHAPE_SPECIAL_SIZE.x + COLOR_DOCK_ITEM_GAP) * 0.5,
            special_y,
        );

        // 1. Switch to Fill, open Wildcard ColorPicker, adjust alpha to 30% -> shape fill gets 0.30 alpha.
        click_at(&ctx, &mut app, &mut time, fill_pos);
        click_at(&ctx, &mut app, &mut time, wc_pos);
        click_at(&ctx, &mut app, &mut time, wc_pos);
        assert!(app.view.color_picker.is_wildcard_mode());

        let pop_shapes = settle(&ctx, &mut app, &mut time);
        let alpha_bar = find_alpha_bar(&pop_shapes).expect("alpha bar in Shape Fill Color");
        click_at(
            &ctx,
            &mut app,
            &mut time,
            egui::pos2(
                alpha_bar.left() + alpha_bar.width() * 0.30,
                alpha_bar.center().y,
            ),
        );
        let fill = app.session.doc.shapes[0].fill_color.expect("fill applied");
        assert!(
            (fill.a - 0.30).abs() < 0.02,
            "expected 0.30 alpha, got {}",
            fill.a
        );

        // 2. Dragging alpha to 0% clears fill_color without closing the picker or trapping wildcard selection.
        click_at(
            &ctx,
            &mut app,
            &mut time,
            egui::pos2(alpha_bar.left() + 0.5, alpha_bar.center().y),
        );
        assert!(app.session.doc.shapes[0].fill_color.is_none());
        assert!(app.view.color_picker.open);
        assert_eq!(
            app.view.color_dock.selected_wildcard,
            Some(PaletteTarget::Ink)
        );

        // Raising alpha to 65% restores fill_color cleanly.
        click_at(
            &ctx,
            &mut app,
            &mut time,
            egui::pos2(
                alpha_bar.left() + alpha_bar.width() * 0.65,
                alpha_bar.center().y,
            ),
        );
        let restored_fill = app.session.doc.shapes[0].fill_color.expect("fill restored");
        assert!(
            (restored_fill.a - 0.65).abs() < 0.02,
            "expected 0.65 alpha, got {}",
            restored_fill.a
        );

        // 3. Switch to Border and set 50% opacity via alpha bar.
        click_at(&ctx, &mut app, &mut time, border_pos);
        click_at(&ctx, &mut app, &mut time, wc_pos);
        if !app.view.color_picker.is_wildcard_mode() {
            click_at(&ctx, &mut app, &mut time, wc_pos);
        }
        let border_pop = settle(&ctx, &mut app, &mut time);
        let border_alpha = find_alpha_bar(&border_pop).expect("alpha bar in Shape Border Color");
        click_at(
            &ctx,
            &mut app,
            &mut time,
            egui::pos2(
                border_alpha.left() + border_alpha.width() * 0.50,
                border_alpha.center().y,
            ),
        );
        assert!(
            (app.session.doc.shapes[0].color.a - 0.50).abs() < 0.02,
            "expected 0.50 border alpha, got {}",
            app.session.doc.shapes[0].color.a
        );

        // 4. Pen wildcard picker preserves alpha on the active pen.
        app.view.color_picker.close();
        app.view.clear_selection();
        app.session
            .execute("tool.select", &json!({ "tool": "FountainPen" }))
            .unwrap();
        let pen_shapes = settle(&ctx, &mut app, &mut time);
        let pen_dock = app.view.color_dock.last_rect;
        let pen_wc_pos = egui::pos2(
            pen_dock.left() + COLOR_DOCK_INNER_MARGIN_X + COLOR_DOCK_WILDCARD_SIZE.x * 0.5,
            pen_dock.top()
                + COLOR_DOCK_INNER_MARGIN_Y
                + COLOR_DOCK_GRIP_SIZE.y
                + COLOR_DOCK_ITEM_GAP
                + COLOR_DOCK_DIVIDER_H
                + COLOR_DOCK_ITEM_GAP
                + COLOR_DOCK_WILDCARD_SIZE.y * 0.5,
        );
        click_at(&ctx, &mut app, &mut time, pen_wc_pos);
        if !app.view.color_picker.is_wildcard_mode() {
            click_at(&ctx, &mut app, &mut time, pen_wc_pos);
        }
        let _ = pen_shapes;
        let pen_pop = settle(&ctx, &mut app, &mut time);
        let pen_alpha = find_alpha_bar(&pen_pop).expect("alpha bar for Pen color");
        click_at(
            &ctx,
            &mut app,
            &mut time,
            egui::pos2(
                pen_alpha.left() + pen_alpha.width() * 0.45,
                pen_alpha.center().y,
            ),
        );
        assert!(
            (app.session.active_pen().color.a - 0.45).abs() < 0.02,
            "expected 0.45 pen alpha, got {}",
            app.session.active_pen().color.a
        );

        // 5. Text insert mode preserves alpha on text_color_draft.
        app.view.color_picker.close();
        app.view.text_insert_mode = true;
        let _ = settle(&ctx, &mut app, &mut time);
        let text_dock = app.view.color_dock.last_rect;
        let text_wc_pos = egui::pos2(
            text_dock.center().x,
            text_dock.top()
                + COLOR_DOCK_INNER_MARGIN_Y
                + COLOR_DOCK_GRIP_SIZE.y
                + COLOR_DOCK_ITEM_GAP
                + COLOR_DOCK_DIVIDER_H
                + COLOR_DOCK_ITEM_GAP
                + COLOR_DOCK_WILDCARD_SIZE.y * 0.5,
        );
        click_at(&ctx, &mut app, &mut time, text_wc_pos);
        if !app.view.color_picker.is_wildcard_mode() {
            click_at(&ctx, &mut app, &mut time, text_wc_pos);
        }
        let text_pop = settle(&ctx, &mut app, &mut time);
        let text_alpha = find_alpha_bar(&text_pop).expect("alpha bar for Text color");
        click_at(
            &ctx,
            &mut app,
            &mut time,
            egui::pos2(
                text_alpha.left() + text_alpha.width() * 0.70,
                text_alpha.center().y,
            ),
        );
        assert!(
            (app.view.text_color_draft.a - 0.70).abs() < 0.02,
            "expected 0.70 text draft alpha, got {}",
            app.view.text_color_draft.a
        );
    }

    #[test]
    fn editor_toolbar_settings_show_sync_status_dot_without_sync_button() {
        use std::sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        };

        let sync_dispatches = Arc::new(AtomicUsize::new(0));
        let sync_dispatches_hook = Arc::clone(&sync_dispatches);
        let hooks = crate::PlatformHooks {
            web_sync_dispatch: Some(Box::new(move |cmd, _, _| {
                if matches!(cmd, crate::sync_worker::SyncWorkerCommand::SyncNow { .. }) {
                    sync_dispatches_hook.fetch_add(1, Ordering::Relaxed);
                }
            })),
            ..crate::PlatformHooks::default()
        };

        let ctx = egui::Context::default();
        let mut session = papercraft_engine::Session::open_web_cache(None);
        session
            .execute(
                "profile.completeFirstAccess",
                &serde_json::json!({ "nickname": "alyx" }),
            )
            .unwrap();
        let mut app = PaperCraftApp::new(session, hooks);
        app.view.active_modal = None;
        crate::open_notebook_in_editor(&mut app, 0);

        let viewport = Vec2::new(1280.0, 800.0);
        let mut settings_w = 0.0_f32;
        let mut bar_rect = egui::Rect::NOTHING;
        let mut bar_text = String::new();
        for step in 0..4 {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, viewport)),
                    time: Some(f64::from(step) * 0.05),
                    predicted_dt: 0.05,
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    settings_w =
                        sidebar_edge_button_sized_width(ui, "", None, SidebarEdgeSize::Toolbar);
                    bar_rect = show_inner(&mut app, ui);
                },
            );
            bar_text = collect_text_shapes(&out.shapes);
            out.drop_without_applying_deltas();
        }
        assert!(
            !bar_text.contains("Sync") && !bar_text.contains("Synced"),
            "editor toolbar sync button must be icon-only without label text: {bar_text}"
        );

        let settings_pos = egui::pos2(bar_rect.right() - settings_w * 0.5, bar_rect.center().y);
        for (idx, pressed) in [true, false].into_iter().enumerate() {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, viewport)),
                    time: Some(0.30 + f64::from(idx as u32) * 0.04),
                    predicted_dt: 0.04,
                    events: vec![
                        egui::Event::PointerMoved(settings_pos),
                        egui::Event::PointerButton {
                            pos: settings_pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    let _ = show_inner(&mut app, ui);
                },
            );
            out.drop_without_applying_deltas();
        }
        assert!(
            app.view.inspector_open,
            "clicking Settings must open the notebook settings drawer"
        );
        assert_eq!(
            sync_dispatches.load(Ordering::Relaxed),
            0,
            "Settings must not trigger manual sync"
        );
        app.view.inspector_open = false;

        let acct = papercraft_sync::ActiveAccountSession {
            server_url: papercraft_sync_protocol::DEFAULT_SERVER_URL.to_string(),
            user: papercraft_sync_protocol::UserProfile {
                user_id: "u-tb-sync".to_string(),
                email: Some("alex@example.com".to_string()),
                username: "alex".to_string(),
                display_name: "Alex".to_string(),
                created_at_ms: 1000,
                must_change_password: false,
            },
            access_token: "a".to_string(),
            refresh_token: "r".to_string(),
            access_expires_at_ms: 99_999,
            refresh_expires_at_ms: 99_999,
            device_name: "PC".to_string(),
            last_auth_ms: 1000,
            server_id: None,
        };
        let pull = papercraft_sync_protocol::SyncPullResponse {
            server_cursor: 0,
            user: acct.user.clone(),
            notebooks: Vec::new(),
            folders: Vec::new(),
            studio_prefs: None,
        };
        app.session.enter_online_server_session(acct, pull);
        let t = Tokens::for_prefs(&app.session.prefs);
        let expected_status_dot = crate::account_modal::header_status_dot_color(
            app.session.sync_status_summary().connection,
            &t,
        );
        let mut status_dots = Vec::new();
        fn collect_status_dots(shape: &egui::Shape, header: egui::Rect, out: &mut Vec<Color32>) {
            match shape {
                egui::Shape::Circle(circle)
                    if header.contains(circle.center) && (circle.radius - 3.0).abs() <= 0.4 =>
                {
                    out.push(circle.fill);
                }
                egui::Shape::Vec(items) => {
                    for item in items {
                        collect_status_dots(item, header, out);
                    }
                }
                _ => {}
            }
        }
        for (idx, pressed) in [true, false].into_iter().enumerate() {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, viewport)),
                    time: Some(0.50 + f64::from(idx as u32) * 0.04),
                    predicted_dt: 0.04,
                    events: vec![
                        egui::Event::PointerMoved(settings_pos),
                        egui::Event::PointerButton {
                            pos: settings_pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    let _ = show_inner(&mut app, ui);
                },
            );
            status_dots.clear();
            for clipped in &out.shapes {
                collect_status_dots(&clipped.shape, bar_rect, &mut status_dots);
            }
            out.drop_without_applying_deltas();
        }
        assert!(
            status_dots.contains(&expected_status_dot),
            "Settings must show the synced status dot {expected_status_dot:?}, got {status_dots:?}"
        );
        assert_eq!(
            sync_dispatches.load(Ordering::Relaxed),
            0,
            "the removed Sync button must not dispatch manual sync"
        );
    }

    #[test]
    fn snap_context_tray_button_and_popover_toggle_grid_and_alignment_guides() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
        crate::activate_select_tool(&mut app);

        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 800.0);
        let mut time = 0.0_f64;

        let step_full = |ctx: &egui::Context,
                         app: &mut PaperCraftApp,
                         time: &mut f64,
                         events: Vec<egui::Event>| {
            *time += 0.04;
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, viewport)),
                time: Some(*time),
                predicted_dt: 0.04,
                events,
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| app.show_ui(ui));
            let shapes = out.shapes.clone();
            out.drop_without_applying_deltas();
            shapes
        };

        let find_text =
            |shapes: &[egui::epaint::ClippedShape], needle: &str| -> Option<egui::Pos2> {
                fn visit(shape: &egui::Shape, needle: &str) -> Option<egui::Pos2> {
                    match shape {
                        egui::Shape::Text(t) if t.galley.text() == needle => {
                            Some(t.pos + t.galley.rect.center().to_vec2())
                        }
                        egui::Shape::Vec(items) => items.iter().find_map(|s| visit(s, needle)),
                        _ => None,
                    }
                }
                shapes.iter().find_map(|c| visit(&c.shape, needle))
            };

        let click_at =
            |ctx: &egui::Context, app: &mut PaperCraftApp, time: &mut f64, pos: egui::Pos2| {
                for pressed in [true, false] {
                    let _ = step_full(
                        ctx,
                        app,
                        time,
                        vec![
                            egui::Event::PointerMoved(pos),
                            egui::Event::PointerButton {
                                pos,
                                button: egui::PointerButton::Primary,
                                pressed,
                                modifiers: egui::Modifiers::NONE,
                            },
                        ],
                    );
                }
            };

        let mut shapes = Vec::new();
        for _ in 0..4 {
            shapes = step_full(&ctx, &mut app, &mut time, Vec::new());
        }
        let snap_btn = find_text(&shapes, "Snap").expect("Snap button in Select context tray");
        click_at(&ctx, &mut app, &mut time, snap_btn);
        assert!(app.view.snap_popover_open);

        let pop_shapes = step_full(&ctx, &mut app, &mut time, Vec::new());
        let pop_text = collect_text_shapes(&pop_shapes);
        assert!(pop_text.contains("Snap & Alignment"));
        assert!(pop_text.contains("Hold Alt while dragging to bypass snapping."));

        assert!(app.session.prefs.snap_to_grid);
        assert!(app.session.prefs.snap_to_alignment_guides);
        assert!(pop_text.contains("Grid + Guides"));

        let grid_pos =
            find_text(&pop_shapes, "Snap to Grid").expect("Snap to Grid switch in popover");
        click_at(&ctx, &mut app, &mut time, grid_pos);
        assert!(!app.session.prefs.snap_to_grid);
        assert!(app.session.prefs.snap_to_alignment_guides);

        let pop_shapes2 = step_full(&ctx, &mut app, &mut time, Vec::new());
        let align_pos = find_text(&pop_shapes2, "Alignment Guides")
            .expect("Alignment Guides switch in popover");
        click_at(&ctx, &mut app, &mut time, align_pos);
        assert!(!app.session.prefs.snap_to_alignment_guides);

        let pop_shapes3 = step_full(&ctx, &mut app, &mut time, Vec::new());
        let grid_pos2 =
            find_text(&pop_shapes3, "Snap to Grid").expect("Snap to Grid switch in popover");
        click_at(&ctx, &mut app, &mut time, grid_pos2);
        assert!(app.session.prefs.snap_to_grid);

        // Also visible in ShapeInsert context tray.
        app.view.snap_popover_open = false;
        app.view.shape_insert_mode = true;
        let shape_tray_shapes = step_full(&ctx, &mut app, &mut time, Vec::new());
        assert!(
            find_text(&shape_tray_shapes, "Snap").is_some(),
            "Snap button must render in ShapeInsert context tray"
        );
    }

    fn find_popover_text(
        shapes: &[egui::epaint::ClippedShape],
        needle: &str,
    ) -> Option<egui::Pos2> {
        fn visit(shape: &egui::Shape, needle: &str) -> Option<egui::Pos2> {
            match shape {
                egui::Shape::Text(t) if t.galley.text() == needle => {
                    Some(t.pos + t.galley.rect.center().to_vec2())
                }
                egui::Shape::Vec(items) => items.iter().find_map(|s| visit(s, needle)),
                _ => None,
            }
        }
        shapes.iter().find_map(|c| visit(&c.shape, needle))
    }

    fn step_toolbar_frames(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        time: &mut f64,
        count: usize,
    ) -> Vec<egui::epaint::ClippedShape> {
        let viewport = Vec2::new(1280.0, 800.0);
        let mut shapes = Vec::new();
        for _ in 0..count {
            *time += 0.08;
            shapes = step_editor_frame(ctx, app, viewport, *time, 0.08, Vec::new()).0;
        }
        shapes
    }

    fn click_toolbar_pos(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        time: &mut f64,
        pos: egui::Pos2,
    ) -> Vec<egui::epaint::ClippedShape> {
        let viewport = Vec2::new(1280.0, 800.0);
        let mut last = Vec::new();
        for pressed in [true, false] {
            *time += 0.03;
            last = step_editor_frame(
                ctx,
                app,
                viewport,
                *time,
                0.03,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            )
            .0;
        }
        last
    }

    fn find_text_inside_rect(
        shapes: &[egui::epaint::ClippedShape],
        container: egui::Rect,
        needle: &str,
    ) -> Option<egui::Pos2> {
        fn visit(shape: &egui::Shape, container: egui::Rect, needle: &str) -> Option<egui::Pos2> {
            match shape {
                egui::Shape::Text(t) if t.galley.text() == needle => {
                    let center = t.pos + t.galley.rect.center().to_vec2();
                    container.contains(center).then_some(center)
                }
                egui::Shape::Vec(items) => items.iter().find_map(|s| visit(s, container, needle)),
                _ => None,
            }
        }
        shapes.iter().find_map(|c| {
            let visible = c.clip_rect.intersect(container);
            visible
                .is_positive()
                .then(|| visit(&c.shape, visible, needle))
                .flatten()
        })
    }

    fn dock_preset_col_x(dock: egui::Rect) -> f32 {
        dock.right() - COLOR_DOCK_BORDER_WIDTH - COLOR_DOCK_INNER_MARGIN_X - PRESET_DOCK_COL_W * 0.5
    }

    fn dock_preset_toggle_btn_pos(dock: egui::Rect, on_right_col: bool) -> egui::Pos2 {
        let x = if on_right_col {
            dock.right()
                - COLOR_DOCK_BORDER_WIDTH
                - COLOR_DOCK_INNER_MARGIN_X
                - COLOR_DOCK_PALETTE_BTN_SIZE * 0.5
        } else {
            dock.left()
                + COLOR_DOCK_BORDER_WIDTH
                + COLOR_DOCK_INNER_MARGIN_X
                + COLOR_DOCK_PALETTE_BTN_SIZE * 0.5
        };
        egui::pos2(
            x,
            dock.bottom()
                - COLOR_DOCK_BORDER_WIDTH
                - COLOR_DOCK_INNER_MARGIN_Y
                - COLOR_DOCK_PALETTE_BTN_SIZE * 0.5,
        )
    }

    fn dock_palette_btn_pos(
        dock: egui::Rect,
        has_preset_toggle: bool,
        on_right_col: bool,
    ) -> egui::Pos2 {
        let x = if on_right_col {
            dock.right()
                - COLOR_DOCK_BORDER_WIDTH
                - COLOR_DOCK_INNER_MARGIN_X
                - COLOR_DOCK_PALETTE_BTN_SIZE * 0.5
        } else {
            dock.left()
                + COLOR_DOCK_BORDER_WIDTH
                + COLOR_DOCK_INNER_MARGIN_X
                + COLOR_DOCK_PALETTE_BTN_SIZE * 0.5
        };
        let toggle_offset = if has_preset_toggle {
            COLOR_DOCK_PALETTE_BTN_SIZE + COLOR_DOCK_ITEM_GAP * 2.0 + COLOR_DOCK_DIVIDER_H
        } else {
            0.0
        };
        egui::pos2(
            x,
            dock.bottom()
                - COLOR_DOCK_BORDER_WIDTH
                - COLOR_DOCK_INNER_MARGIN_Y
                - COLOR_DOCK_PALETTE_BTN_SIZE * 0.5
                - toggle_offset,
        )
    }

    fn dock_body_top_y(dock: egui::Rect) -> f32 {
        dock.top()
            + COLOR_DOCK_BORDER_WIDTH
            + COLOR_DOCK_INNER_MARGIN_Y
            + COLOR_DOCK_GRIP_SIZE.y
            + COLOR_DOCK_ITEM_GAP
            + COLOR_DOCK_DIVIDER_H
            + COLOR_DOCK_ITEM_GAP
    }

    fn dock_delete_btn_pos(dock: egui::Rect) -> egui::Pos2 {
        egui::pos2(
            dock_preset_col_x(dock),
            dock.bottom()
                - COLOR_DOCK_BORDER_WIDTH
                - COLOR_DOCK_INNER_MARGIN_Y
                - COLOR_DOCK_PALETTE_BTN_SIZE * 0.5,
        )
    }

    fn pin_dock_presets_via_button(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        time: &mut f64,
        on_right_col: bool,
    ) {
        let toggle_pos = dock_preset_toggle_btn_pos(app.view.color_dock.last_rect, on_right_col);
        click_toolbar_pos(ctx, app, time, toggle_pos);
        let _ = step_toolbar_frames(ctx, app, time, 4);
        assert!(app.session.prefs.dock_presets_pinned);
    }

    #[test]
    fn floating_dock_presets_column_saves_and_isolates_per_tool() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
        let ctx = egui::Context::default();
        let mut time = 0.0_f64;

        // Top context tray no longer renders a "Presets" pill; dock starts with presets collapsed.
        let initial_shapes = step_toolbar_frames(&ctx, &mut app, &mut time, 5);
        assert!(
            find_popover_text(&initial_shapes, "Presets").is_none(),
            "top context tray must not contain the old Presets pill"
        );
        assert!(app.view.color_dock.last_rect.is_positive());
        pin_dock_presets_via_button(&ctx, &mut app, &mut time, false);

        // Configure BrushPen with #DC2626, 9.5 pt, 0.65 opacity, 75% smoothing and click "+" in dock.
        app.session
            .execute("tool.select", &json!({ "tool": "BrushPen" }))
            .unwrap();
        app.session
            .execute(
                "pen.setSettings",
                &json!({
                    "kind": "BrushPen",
                    "color_hex": "#DC2626",
                    "size": 9.5,
                    "opacity": 0.65,
                }),
            )
            .unwrap();
        app.session
            .execute(
                "pen.setSmoothing",
                &json!({
                    "kind": "BrushPen",
                    "preset": "ArithmeticBuffer10",
                    "stabilizer_strength": 0.75,
                }),
            )
            .unwrap();
        let _ = step_toolbar_frames(&ctx, &mut app, &mut time, 2);
        let brush_dock = app.view.color_dock.last_rect;
        let add_pos_0 = egui::pos2(
            dock_preset_col_x(brush_dock),
            dock_body_top_y(brush_dock) + PRESET_DOCK_ADD_BTN_SIZE * 0.5,
        );
        click_toolbar_pos(&ctx, &mut app, &mut time, add_pos_0);
        assert_eq!(app.session.prefs.custom_presets.len(), 1);
        let brush_preset_id = app.session.prefs.custom_presets[0].id.clone();
        assert_eq!(
            app.session.active_custom_preset(PenKind::BrushPen),
            Some(brush_preset_id.as_str())
        );
        let saved_brush = &app.session.prefs.custom_presets[0];
        assert_eq!(saved_brush.settings.kind, PenKind::BrushPen);
        assert_eq!(saved_brush.settings.color.to_hex(), "#DC2626");
        assert!((saved_brush.settings.size - 9.5).abs() < 1e-4);
        assert!((saved_brush.settings.opacity - 0.65).abs() < 1e-4);
        assert!((saved_brush.settings.smoothing.effective_strength() - 0.75).abs() < 0.02);
        assert!(saved_brush.include_color);

        let brush_shapes = step_toolbar_frames(&ctx, &mut app, &mut time, 2);
        assert!(
            find_text_inside_rect(&brush_shapes, app.view.color_dock.last_rect, "9.5 pt").is_some(),
            "saved BrushPen preset tile must render inside dock"
        );

        // Switch to FountainPen -> BrushPen preset is hidden; FountainPen shows only its own presets.
        app.session
            .execute("tool.select", &json!({ "tool": "FountainPen" }))
            .unwrap();
        let fp_shapes = step_toolbar_frames(&ctx, &mut app, &mut time, 2);
        let fp_dock = app.view.color_dock.last_rect;
        assert!(
            find_text_inside_rect(&fp_shapes, fp_dock, "9.5 pt").is_none(),
            "BrushPen preset must not appear under FountainPen"
        );
        app.session
            .execute(
                "pen.setSettings",
                &json!({ "kind": "FountainPen", "color_hex": "#16A34A", "size": 5.0 }),
            )
            .unwrap();
        let _ = step_toolbar_frames(&ctx, &mut app, &mut time, 2);
        click_toolbar_pos(
            &ctx,
            &mut app,
            &mut time,
            egui::pos2(
                dock_preset_col_x(fp_dock),
                dock_body_top_y(fp_dock) + PRESET_DOCK_ADD_BTN_SIZE * 0.5,
            ),
        );
        assert_eq!(app.session.prefs.custom_presets.len(), 2);

        // Switch back to BrushPen -> BrushPen preset returns selected and visible.
        app.session
            .execute("tool.select", &json!({ "tool": "BrushPen" }))
            .unwrap();
        let back_shapes = step_toolbar_frames(&ctx, &mut app, &mut time, 2);
        assert_eq!(
            app.session.active_custom_preset(PenKind::BrushPen),
            Some(brush_preset_id.as_str())
        );
        assert!(
            find_text_inside_rect(&back_shapes, app.view.color_dock.last_rect, "9.5 pt").is_some()
        );
    }

    #[test]
    fn floating_dock_presets_column_preserves_edits_and_deletes_selected_preset() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
        let ctx = egui::Context::default();
        let mut time = 0.0_f64;

        let mut brush_ps = papercraft_doc::PenSettings::brush_pen();
        brush_ps.color = Color::from_rgba8(0xDC, 0x26, 0x26, 0xFF);
        brush_ps.size = 9.5;
        let brush_saved = app
            .session
            .execute(
                "preset.save",
                &json!({
                    "name": "Brush · 9.5 pt",
                    "settings": brush_ps,
                    "include_color": true,
                    "apply_now": true,
                }),
            )
            .unwrap();
        let brush_preset_id = brush_saved["id"].as_str().unwrap().to_string();

        let fp_saved = app
            .session
            .execute(
                "preset.save",
                &json!({
                    "name": "FP · 5 pt",
                    "settings": papercraft_doc::PenSettings::fountain_pen(),
                    "include_color": true,
                }),
            )
            .unwrap();
        let fp_preset_id = fp_saved["id"].as_str().unwrap().to_string();

        let _ = step_toolbar_frames(&ctx, &mut app, &mut time, 5);
        pin_dock_presets_via_button(&ctx, &mut app, &mut time, false);
        let brush_dock = app.view.color_dock.last_rect;

        // Change color via color dock swatch & change thickness via pen.setSettings.
        let swatch_pos = egui::pos2(
            brush_dock.left() + COLOR_DOCK_INNER_MARGIN_X + COLOR_DOCK_SWATCH_SIZE.x * 0.5,
            brush_dock.top()
                + COLOR_DOCK_INNER_MARGIN_Y
                + COLOR_DOCK_GRIP_SIZE.y
                + COLOR_DOCK_DIVIDER_H * 2.0
                + COLOR_DOCK_WILDCARD_SIZE.y
                + COLOR_DOCK_ITEM_GAP * 4.0
                + COLOR_DOCK_SWATCH_SIZE.y * 0.5,
        );
        click_toolbar_pos(&ctx, &mut app, &mut time, swatch_pos);
        app.session
            .execute(
                "pen.setSettings",
                &json!({ "kind": "BrushPen", "size": 3.0 }),
            )
            .unwrap();
        assert_ne!(app.session.active_pen().color.to_hex(), "#DC2626");
        assert!((app.session.active_pen().size - 3.0).abs() < 1e-4);
        assert_eq!(
            app.session.active_custom_preset(PenKind::BrushPen),
            Some(brush_preset_id.as_str()),
            "editing color/thickness must keep the base preset selected"
        );
        let untouched = app
            .session
            .prefs
            .custom_presets
            .iter()
            .find(|p| p.id == brush_preset_id)
            .unwrap();
        assert_eq!(untouched.settings.color.to_hex(), "#DC2626");
        assert!((untouched.settings.size - 9.5).abs() < 1e-4);

        // Clicking the selected preset tile restores its original saved attributes.
        let after_edit_shapes = step_toolbar_frames(&ctx, &mut app, &mut time, 2);
        let tile_label_pos =
            find_text_inside_rect(&after_edit_shapes, app.view.color_dock.last_rect, "9.5 pt")
                .expect("9.5 pt tile visible");
        click_toolbar_pos(
            &ctx,
            &mut app,
            &mut time,
            egui::pos2(dock_preset_col_x(brush_dock), tile_label_pos.y - 8.0),
        );
        assert_eq!(app.session.active_pen().color.to_hex(), "#DC2626");
        assert!((app.session.active_pen().size - 9.5).abs() < 1e-4);

        // Clicking Delete removes the selected preset; clicking again with none selected is a safe no-op.
        let del_pos = dock_delete_btn_pos(app.view.color_dock.last_rect);
        click_toolbar_pos(&ctx, &mut app, &mut time, del_pos);
        assert_eq!(app.session.active_custom_preset(PenKind::BrushPen), None);
        assert_eq!(app.session.prefs.custom_presets.len(), 1);
        assert_eq!(app.session.prefs.custom_presets[0].id, fp_preset_id);
        let del_pos2 = dock_delete_btn_pos(app.view.color_dock.last_rect);
        click_toolbar_pos(&ctx, &mut app, &mut time, del_pos2);
        assert_eq!(app.session.prefs.custom_presets.len(), 1);
    }

    #[test]
    fn floating_dock_presets_column_scrolls_without_growing_dock_height() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
        app.session
            .execute("tool.select", &json!({ "tool": "BrushPen" }))
            .unwrap();
        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 800.0);
        let mut time = 0.0_f64;

        let _ = step_toolbar_frames(&ctx, &mut app, &mut time, 5);
        pin_dock_presets_via_button(&ctx, &mut app, &mut time, false);
        let height_empty = app.view.color_dock.last_rect.height();
        for i in 1..=10 {
            let size = 1.0 + i as f32;
            let mut ps = papercraft_doc::PenSettings::brush_pen();
            ps.size = size;
            ps.color = Color::from_rgba8(0x1D, 0x4E, 0xD8, 0xFF);
            app.session
                .execute(
                    "preset.save",
                    &json!({
                        "name": format!("Brush · {:.0} pt", size),
                        "settings": ps,
                        "include_color": true,
                    }),
                )
                .unwrap();
        }
        let scroll_shapes_top = step_toolbar_frames(&ctx, &mut app, &mut time, 3);
        let height_many = app.view.color_dock.last_rect.height();
        assert!(
            (height_many - height_empty).abs() <= 1.0,
            "dock height must remain constant with many presets: empty={height_empty}, many={height_many}"
        );
        let overflowing_dock = app.view.color_dock.last_rect;
        assert!(
            find_text_inside_rect(&scroll_shapes_top, overflowing_dock, "2 pt").is_some(),
            "top preset must initially be visible"
        );
        assert!(
            find_text_inside_rect(&scroll_shapes_top, overflowing_dock, "11 pt").is_none(),
            "bottom preset must initially be clipped inside scroll area"
        );

        // Wheel scroll downward reveals the last preset.
        let scroll_probe = egui::pos2(
            dock_preset_col_x(overflowing_dock),
            dock_body_top_y(overflowing_dock) + 50.0,
        );
        for _ in 0..8 {
            time += 0.03;
            let _ = step_editor_frame(
                &ctx,
                &mut app,
                viewport,
                time,
                0.03,
                vec![
                    egui::Event::PointerMoved(scroll_probe),
                    egui::Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: egui::vec2(0.0, -60.0),
                        phase: egui::TouchPhase::Move,
                        source: egui::MouseWheelSource::Wheel,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
        let scroll_shapes_wheel = step_toolbar_frames(&ctx, &mut app, &mut time, 2);
        assert!(
            find_text_inside_rect(&scroll_shapes_wheel, overflowing_dock, "11 pt").is_some(),
            "mouse wheel must scroll preset list to reveal bottom preset"
        );

        // Dragging vertically over the preset tiles scrolls back up without accidentally clicking a preset.
        let selected_before_drag = app
            .session
            .active_custom_preset(PenKind::BrushPen)
            .map(str::to_string);
        time += 0.03;
        let _ = step_editor_frame(
            &ctx,
            &mut app,
            viewport,
            time,
            0.03,
            vec![
                egui::Event::PointerMoved(scroll_probe),
                egui::Event::PointerButton {
                    pos: scroll_probe,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        for step in 1..=6 {
            time += 0.03;
            let drag_y = scroll_probe.y + step as f32 * 40.0;
            let _ = step_editor_frame(
                &ctx,
                &mut app,
                viewport,
                time,
                0.03,
                vec![egui::Event::PointerMoved(egui::pos2(
                    scroll_probe.x,
                    drag_y,
                ))],
            );
        }
        time += 0.03;
        let _ = step_editor_frame(
            &ctx,
            &mut app,
            viewport,
            time,
            0.03,
            vec![egui::Event::PointerButton {
                pos: egui::pos2(scroll_probe.x, scroll_probe.y + 240.0),
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        let scroll_shapes_drag = step_toolbar_frames(&ctx, &mut app, &mut time, 4);
        assert!(
            find_text_inside_rect(&scroll_shapes_drag, overflowing_dock, "2 pt").is_some(),
            "pointer drag must scroll preset list back up to reveal top preset"
        );
        assert_eq!(
            app.session
                .active_custom_preset(PenKind::BrushPen)
                .map(str::to_string),
            selected_before_drag,
            "drag-scrolling over preset tiles must not trigger a false preset selection"
        );
    }

    fn collect_preset_tile_clips(
        shapes: &[egui::epaint::ClippedShape],
        dock_rect: egui::Rect,
    ) -> Vec<(egui::Rect, egui::Rect)> {
        fn visit(
            shape: &egui::Shape,
            clip_rect: egui::Rect,
            dock_rect: egui::Rect,
            out: &mut Vec<(egui::Rect, egui::Rect)>,
        ) {
            match shape {
                egui::Shape::Rect(rs)
                    if (rs.rect.width() - PRESET_DOCK_TILE_SIZE.x).abs() < 0.6
                        && (rs.rect.height() - PRESET_DOCK_TILE_SIZE.y).abs() < 0.6
                        && rs.corner_radius
                            == CornerRadius::same(COLOR_DOCK_INNER_CORNER_RADIUS)
                        && dock_rect.contains(rs.rect.center())
                        && rs.rect.intersects(clip_rect) =>
                {
                    out.push((rs.rect, clip_rect));
                }
                egui::Shape::Path(path) if path.closed && path.points.len() >= 16 => {
                    let rect = path.visual_bounding_rect();
                    if (rect.width() - PRESET_DOCK_TILE_SIZE.x).abs() < 0.6
                        && (rect.height() - PRESET_DOCK_TILE_SIZE.y).abs() < 0.6
                        && dock_rect.contains(rect.center())
                        && rect.intersects(clip_rect)
                    {
                        out.push((rect, clip_rect));
                    }
                }
                egui::Shape::Vec(items) => {
                    for s in items {
                        visit(s, clip_rect, dock_rect, out);
                    }
                }
                _ => {}
            }
        }
        let mut out = Vec::new();
        for c in shapes {
            visit(&c.shape, c.clip_rect, dock_rect, &mut out);
        }
        out
    }

    fn assert_no_clipped_preset_tiles(
        shapes: &[egui::epaint::ClippedShape],
        dock_rect: egui::Rect,
        context_label: &str,
    ) {
        let tiles = collect_preset_tile_clips(shapes, dock_rect);
        // Resting unselected tiles are intentionally borderless, so the squircle renderer emits
        // no background shape for them. When a tile is visible, verify its painted geometry is
        // fully contained by the scroll clip.
        for (tile_rect, clip_rect) in tiles {
            assert!(
                tile_rect.top() >= clip_rect.top() - 0.5
                    && tile_rect.bottom() <= clip_rect.bottom() + 0.5,
                "{context_label}: preset tile {tile_rect:?} must not be clipped by scroll clip {clip_rect:?}"
            );
        }
    }

    #[test]
    fn floating_dock_presets_column_snaps_scroll_on_release_so_no_tile_is_clipped() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
        app.session
            .execute("tool.select", &json!({ "tool": "BrushPen" }))
            .unwrap();
        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 800.0);
        let mut time = 0.0_f64;

        for i in 1..=10 {
            let size = 1.0 + i as f32;
            let mut ps = papercraft_doc::PenSettings::brush_pen();
            ps.size = size;
            app.session
                .execute(
                    "preset.save",
                    &json!({
                        "name": format!("Brush · {:.0} pt", size),
                        "settings": ps,
                        "include_color": true,
                    }),
                )
                .unwrap();
        }

        // 1. At rest (offset 0), every visible preset tile fits completely without clipping.
        let _ = step_toolbar_frames(&ctx, &mut app, &mut time, 5);
        pin_dock_presets_via_button(&ctx, &mut app, &mut time, false);
        let rest_shapes = step_toolbar_frames(&ctx, &mut app, &mut time, 3);
        let dock_rect = app.view.color_dock.last_rect;
        assert_no_clipped_preset_tiles(&rest_shapes, dock_rect, "initial rest");

        // 2. Drag upward by half a tile (~20 px), then release and settle -> snaps to whole tile!
        let probe = egui::pos2(
            dock_preset_col_x(dock_rect),
            dock_body_top_y(dock_rect) + 50.0,
        );
        time += 0.03;
        let _ = step_editor_frame(
            &ctx,
            &mut app,
            viewport,
            time,
            0.03,
            vec![
                egui::Event::PointerMoved(probe),
                egui::Event::PointerButton {
                    pos: probe,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        for step in 1..=2 {
            time += 0.03;
            let _ = step_editor_frame(
                &ctx,
                &mut app,
                viewport,
                time,
                0.03,
                vec![egui::Event::PointerMoved(egui::pos2(
                    probe.x,
                    probe.y - step as f32 * 11.0,
                ))],
            );
        }
        time += 0.03;
        let _ = step_editor_frame(
            &ctx,
            &mut app,
            viewport,
            time,
            0.03,
            vec![egui::Event::PointerButton {
                pos: egui::pos2(probe.x, probe.y - 22.0),
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        let settled_drag_shapes = step_toolbar_frames(&ctx, &mut app, &mut time, 8);
        assert_no_clipped_preset_tiles(
            &settled_drag_shapes,
            dock_rect,
            "after fractional drag release",
        );

        // 3. Scroll by a fractional wheel delta (-22 px) and wait past wheel timeout -> snaps cleanly!
        time += 0.03;
        let _ = step_editor_frame(
            &ctx,
            &mut app,
            viewport,
            time,
            0.03,
            vec![
                egui::Event::PointerMoved(probe),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: egui::vec2(0.0, -22.0),
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Wheel,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        let settled_wheel_shapes = step_toolbar_frames(&ctx, &mut app, &mut time, 8);
        assert_no_clipped_preset_tiles(
            &settled_wheel_shapes,
            dock_rect,
            "after fractional wheel scroll",
        );
    }

    fn right_click_toolbar_pos(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        viewport: Vec2,
        time: &mut f64,
        pos: egui::Pos2,
    ) -> Vec<egui::epaint::ClippedShape> {
        for pressed in [true, false] {
            *time += 0.04;
            let _ = step_editor_frame(
                ctx,
                app,
                viewport,
                *time,
                0.04,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Secondary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
        *time += 0.04;
        step_editor_frame(ctx, app, viewport, *time, 0.04, Vec::new()).0
    }

    fn find_rounded_frame_in_shapes(
        shapes: &[egui::epaint::ClippedShape],
        fill: Color32,
        corner_radius: u8,
        min_size: Vec2,
        max_size: Vec2,
    ) -> Option<egui::Rect> {
        fn visit(
            shape: &egui::Shape,
            fill: Color32,
            cr: CornerRadius,
            min_size: Vec2,
            max_size: Vec2,
            best: &mut Option<egui::Rect>,
        ) {
            match shape {
                egui::Shape::Rect(rs)
                    if rs.fill == fill
                        && rs.corner_radius == cr
                        && rs.rect.width() >= min_size.x
                        && rs.rect.width() <= max_size.x
                        && rs.rect.height() >= min_size.y
                        && rs.rect.height() <= max_size.y =>
                {
                    if best.is_none_or(|cur| rs.rect.area() > cur.area()) {
                        *best = Some(rs.rect);
                    }
                }
                egui::Shape::Path(path)
                    if path.closed && path.fill == fill && path.points.len() >= 16 =>
                {
                    let rect = path.visual_bounding_rect();
                    if rect.width() >= min_size.x
                        && rect.width() <= max_size.x
                        && rect.height() >= min_size.y
                        && rect.height() <= max_size.y
                        && best.is_none_or(|cur| rect.area() > cur.area())
                    {
                        *best = Some(rect);
                    }
                }
                egui::Shape::Vec(items) => {
                    for s in items {
                        visit(s, fill, cr, min_size, max_size, best);
                    }
                }
                _ => {}
            }
        }
        let mut best = None;
        let cr = CornerRadius::same(corner_radius);
        for c in shapes {
            visit(&c.shape, fill, cr, min_size, max_size, &mut best);
        }
        best
    }

    #[test]
    fn toolbar_renders_all_four_positions_across_tall_laptop_and_compact_viewports() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
        app.view.pages_sidebar_open = false;
        app.view.inspector_open = false;

        let ctx = egui::Context::default();
        let mut time = 0.0_f64;
        let viewports = [
            Vec2::new(1440.0, 1000.0),
            Vec2::new(1280.0, 800.0),
            Vec2::new(640.0, 480.0),
        ];

        for &pos in papercraft_doc::ToolbarPosition::ALL {
            crate::apply_toolbar_position(&mut app, pos);
            for viewport in viewports {
                for _ in 0..3 {
                    time += 0.06;
                    let _ = step_editor_frame(&ctx, &mut app, viewport, time, 0.06, Vec::new());
                }
                let canvas = app
                    .view
                    .last_canvas_rect
                    .expect("canvas rect rendered cleanly");
                assert!(
                    canvas.is_positive() && canvas.width() > 200.0 && canvas.height() > 200.0,
                    "pos={pos:?} viewport={viewport:?} produced degenerate canvas {canvas:?}"
                );
                let expected_rail_w = if viewport.y >= 940.0 {
                    VERTICAL_TOOLBAR_SINGLE_WIDTH
                } else {
                    VERTICAL_TOOLBAR_DUAL_WIDTH
                };
                let strip_w = crate::tab_strip::TAB_STRIP_VERTICAL_WIDTH;
                match pos {
                    ToolbarPosition::Left => {
                        assert!(
                            (canvas.left() - (strip_w + expected_rail_w)).abs() <= 2.0,
                            "Left toolbar tier width mismatch at {viewport:?}: canvas.left={}",
                            canvas.left()
                        );
                    }
                    ToolbarPosition::Right => {
                        let right_chrome = viewport.x - canvas.right();
                        assert!(
                            (right_chrome - (strip_w + expected_rail_w)).abs() <= 2.0,
                            "Right toolbar tier width mismatch at {viewport:?}: right_chrome={right_chrome}"
                        );
                    }
                    ToolbarPosition::Top | ToolbarPosition::Bottom => {}
                }
            }
        }

        // In Top mode, normal left-clicking on a toolbar button works alongside the bg context menu.
        crate::apply_toolbar_position(&mut app, ToolbarPosition::Top);
        let laptop = Vec2::new(1280.0, 800.0);
        for _ in 0..3 {
            time += 0.06;
            let _ = step_editor_frame(&ctx, &mut app, laptop, time, 0.06, Vec::new());
        }
        let header_y = app.view.last_canvas_rect.map_or(66.0, |c| {
            (crate::tab_strip::TAB_STRIP_HEIGHT + c.top()) * 0.5
        });
        let pages_edge_btn = egui::pos2(22.0, header_y);
        assert!(!app.view.pages_sidebar_open);
        let _ = click_toolbar_pos(&ctx, &mut app, &mut time, pages_edge_btn);
        assert!(
            app.view.pages_sidebar_open,
            "left-click on toolbar edge button must work normally when bg context menu is attached"
        );
        app.view.pages_sidebar_open = false;

        // Right-clicking empty toolbar background opens the Toolbar Position menu and switches edge.
        let empty_bg = egui::pos2(200.0, header_y);
        let menu_shapes = right_click_toolbar_pos(&ctx, &mut app, laptop, &mut time, empty_bg);
        assert!(
            find_popover_text(&menu_shapes, "Toolbar Position").is_some(),
            "right-clicking empty toolbar background must open Toolbar Position context menu"
        );
        let left_opt =
            find_popover_text(&menu_shapes, "Left").expect("Left option in Toolbar Position menu");
        let _ = click_toolbar_pos(&ctx, &mut app, &mut time, left_opt);
        assert_eq!(app.session.prefs.toolbar_position, ToolbarPosition::Left);
    }

    #[test]
    fn bottom_toolbar_anchors_context_tray_and_popovers_above_bar_and_right_toolbar_mirrors_color_dock()
     {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
        app.view.pages_sidebar_open = false;
        app.view.inspector_open = false;
        crate::apply_toolbar_position(&mut app, ToolbarPosition::Bottom);

        let ctx = egui::Context::default();
        let mut time = 0.0_f64;
        let t = Tokens::for_prefs(&app.session.prefs);

        // 1. Bottom toolbar: Context Tray floats above bottom bar and popovers open upward.
        let shapes = step_toolbar_frames(&ctx, &mut app, &mut time, 6);
        let canvas_bot = app.view.last_canvas_rect.expect("canvas bottom");
        let tray_rect = find_rounded_frame_in_shapes(
            &shapes,
            t.panel_bg,
            CONTEXT_TRAY_CORNER_RADIUS,
            Vec2::new(80.0, 30.0),
            Vec2::new(1200.0, 320.0),
        )
        .expect("bottom context tray rect");
        assert!(
            tray_rect.bottom() <= canvas_bot.bottom() + 1.0
                && tray_rect.top() > canvas_bot.center().y,
            "bottom context tray {tray_rect:?} must sit just above bottom toolbar (canvas bottom={})",
            canvas_bot.bottom()
        );

        let pill_pos = find_popover_text(&shapes, "50%").expect("smoothing 50% pill");
        let _ = click_toolbar_pos(&ctx, &mut app, &mut time, pill_pos);
        assert!(app.view.smoothing_popover_open);
        let sm_shapes = step_toolbar_frames(&ctx, &mut app, &mut time, 4);
        let sm_pop = find_rounded_frame_in_shapes(
            &sm_shapes,
            t.panel_bg,
            10,
            Vec2::new(240.0, 90.0),
            Vec2::new(280.0, 220.0),
        )
        .expect("smoothing popover rect");
        let sm_anchor = app.view.smoothing_popover_anchor.expect("smoothing anchor");
        assert!(
            sm_pop.bottom() <= sm_anchor.top() + 2.0,
            "smoothing popover {sm_pop:?} must open upward above bottom anchor {sm_anchor:?}"
        );
        app.view.smoothing_popover_open = false;

        crate::activate_select_tool(&mut app);
        let sel_shapes = step_toolbar_frames(&ctx, &mut app, &mut time, 5);
        let snap_pos = find_popover_text(&sel_shapes, "Snap").expect("Snap button");
        let _ = click_toolbar_pos(&ctx, &mut app, &mut time, snap_pos);
        assert!(app.view.snap_popover_open);
        let snap_shapes = step_toolbar_frames(&ctx, &mut app, &mut time, 4);
        let snap_pop = find_rounded_frame_in_shapes(
            &snap_shapes,
            t.panel_bg,
            10,
            Vec2::new(250.0, 100.0),
            Vec2::new(290.0, 240.0),
        )
        .expect("snap popover rect");
        let snap_anchor = app.view.snap_popover_anchor.expect("snap anchor");
        assert!(
            snap_pop.bottom() <= snap_anchor.top() + 2.0,
            "snap popover {snap_pop:?} must open upward above bottom anchor {snap_anchor:?}"
        );
        app.view.snap_popover_open = false;

        // 2. Right toolbar: un-dragged Color Dock mirrors to the right side of canvas & picker opens left.
        app.session
            .execute("tool.select", &json!({ "tool": "FountainPen" }))
            .unwrap();
        app.view.color_dock.custom_pos = None;
        crate::apply_toolbar_position(&mut app, ToolbarPosition::Right);
        let _ = step_toolbar_frames(&ctx, &mut app, &mut time, 12);
        let canvas_right = app.view.last_canvas_rect.expect("right-mode canvas rect");
        let dock_rect = app.view.color_dock.last_rect;
        assert!(dock_rect.is_positive());
        assert!(
            dock_rect.center().x > canvas_right.center().x,
            "un-dragged color dock {dock_rect:?} must mirror to right half of canvas {canvas_right:?}"
        );
        assert!(
            (dock_rect.right() - (canvas_right.right() - COLOR_DOCK_OUTER_MARGIN)).abs() <= 2.0,
            "right-docked color dock {dock_rect:?} must hug canvas right edge {}",
            canvas_right.right() - COLOR_DOCK_OUTER_MARGIN
        );

        let palette_btn_pos = dock_palette_btn_pos(dock_rect, true, false);
        let _ = click_toolbar_pos(&ctx, &mut app, &mut time, palette_btn_pos);
        assert!(app.view.color_picker.open);
        let picker_shapes = step_toolbar_frames(&ctx, &mut app, &mut time, 6);
        let picker = find_rounded_frame_in_shapes(
            &picker_shapes,
            t.field_bg,
            10,
            Vec2::new(280.0, 200.0),
            Vec2::new(400.0, 600.0),
        )
        .expect("color picker popover rect");
        assert!(
            picker.right() <= dock_rect.left(),
            "color picker {picker:?} should open cleanly to the left of right-docked color dock {dock_rect:?}"
        );
    }

    #[test]
    fn floating_dock_presets_column_borderless_rest_subtle_hover_normal_trash_and_bottom_footer() {
        fn find_rect_near(
            shapes: &[egui::epaint::ClippedShape],
            center: egui::Pos2,
            expected_size: Vec2,
        ) -> Option<(Color32, Stroke)> {
            fn visit(
                shape: &egui::Shape,
                center: egui::Pos2,
                expected_size: Vec2,
                found: &mut bool,
                fill: &mut Color32,
                stroke: &mut Stroke,
            ) {
                match shape {
                    egui::Shape::Rect(rs)
                        if (rs.rect.width() - expected_size.x).abs() < 0.8
                            && (rs.rect.height() - expected_size.y).abs() < 0.8
                            && (rs.rect.center() - center).length() < 4.0 =>
                    {
                        *found = true;
                        if rs.fill != Color32::TRANSPARENT {
                            *fill = rs.fill;
                        }
                        if rs.stroke.color != Color32::TRANSPARENT && rs.stroke.width > 0.0 {
                            *stroke = rs.stroke;
                        }
                    }
                    egui::Shape::Path(path) if path.closed => {
                        let r = path.visual_bounding_rect();
                        if (r.width() - expected_size.x).abs() < 1.2
                            && (r.height() - expected_size.y).abs() < 1.2
                            && (r.center() - center).length() < 4.0
                        {
                            *found = true;
                            if path.fill != Color32::TRANSPARENT {
                                *fill = path.fill;
                            }
                            if let egui::epaint::ColorMode::Solid(c) = path.stroke.color
                                && c != Color32::TRANSPARENT
                                && path.stroke.width > 0.0
                            {
                                *stroke = Stroke::new(path.stroke.width, c);
                            }
                        }
                    }
                    egui::Shape::Vec(items) => {
                        for s in items {
                            visit(s, center, expected_size, found, fill, stroke);
                        }
                    }
                    _ => {}
                }
            }
            let mut found = false;
            let mut fill = Color32::TRANSPARENT;
            let mut stroke = Stroke::NONE;
            for c in shapes {
                visit(
                    &c.shape,
                    center,
                    expected_size,
                    &mut found,
                    &mut fill,
                    &mut stroke,
                );
            }
            found.then_some((fill, stroke))
        }

        fn find_horizontal_line_in_x_range(
            shapes: &[egui::epaint::ClippedShape],
            x_min: f32,
            x_max: f32,
            y_min: f32,
            y_max: f32,
        ) -> Option<f32> {
            fn visit(
                shape: &egui::Shape,
                x_min: f32,
                x_max: f32,
                y_min: f32,
                y_max: f32,
                out: &mut Option<f32>,
            ) {
                match shape {
                    egui::Shape::LineSegment { points, .. }
                        if (points[0].y - points[1].y).abs() < 0.5
                            && points[0].x >= x_min
                            && points[1].x <= x_max
                            && points[0].y >= y_min
                            && points[0].y <= y_max
                            && (points[1].x - points[0].x) > 20.0 =>
                    {
                        *out = Some(points[0].y);
                    }
                    egui::Shape::Vec(items) => {
                        for s in items {
                            visit(s, x_min, x_max, y_min, y_max, out);
                        }
                    }
                    _ => {}
                }
            }
            let mut out = None;
            for c in shapes {
                visit(&c.shape, x_min, x_max, y_min, y_max, &mut out);
            }
            out
        }

        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
        app.session
            .execute("tool.select", &json!({ "tool": "FountainPen" }))
            .unwrap();
        let t = Tokens::for_prefs(&app.session.prefs);
        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 800.0);
        let mut time = 0.0_f64;

        // Save 4 presets (selecting #1) — "+" and divider must still pair cleanly above trash at bottom.
        let mut first_id = String::new();
        for i in 1..=4 {
            let size = 1.0 + i as f32;
            let mut ps = papercraft_doc::PenSettings::fountain_pen();
            ps.size = size;
            let res = app
                .session
                .execute(
                    "preset.save",
                    &json!({
                        "name": format!("FP · {:.0} pt", size),
                        "settings": ps,
                        "include_color": true,
                        "apply_now": i == 1,
                    }),
                )
                .unwrap();
            if i == 1 {
                first_id = res["id"].as_str().unwrap().to_string();
            }
        }
        assert_eq!(
            app.session.active_custom_preset(PenKind::FountainPen),
            Some(first_id.as_str())
        );

        let _ = step_toolbar_frames(&ctx, &mut app, &mut time, 5);
        pin_dock_presets_via_button(&ctx, &mut app, &mut time, false);
        let rest_shapes_4 = step_toolbar_frames(&ctx, &mut app, &mut time, 5);
        let dock_rect = app.view.color_dock.last_rect;
        let preset_col_x = dock_preset_col_x(dock_rect);
        let palette_center = dock_palette_btn_pos(dock_rect, true, false);
        let del_center = dock_delete_btn_pos(dock_rect);
        let add_center = egui::pos2(
            preset_col_x,
            del_center.y - COLOR_DOCK_PALETTE_BTN_SIZE * 0.5 - 4.0 - PRESET_DOCK_ADD_BTN_SIZE * 0.5,
        );
        let divider_y = find_horizontal_line_in_x_range(
            &rest_shapes_4,
            preset_col_x - PRESET_DOCK_COL_W * 0.5,
            preset_col_x + PRESET_DOCK_COL_W * 0.5,
            add_center.y - PRESET_DOCK_ADD_BTN_SIZE * 0.5 - 12.0,
            add_center.y - PRESET_DOCK_ADD_BTN_SIZE * 0.5,
        )
        .expect("divider line above '+' when presets exist");
        assert!(
            (add_center.y - PRESET_DOCK_ADD_BTN_SIZE * 0.5 - divider_y).abs() <= 8.0,
            "divider at {divider_y} must sit right above '+' button ({add_center:?})"
        );

        // Rest state: unselected preset tile, palette, '+', and trash all have transparent borders.
        let selected_tile_center = egui::pos2(
            preset_col_x,
            dock_body_top_y(dock_rect) + PRESET_DOCK_TILE_SIZE.y * 0.5,
        );
        let unselected_tile_center = egui::pos2(
            preset_col_x,
            selected_tile_center.y + PRESET_DOCK_TILE_SIZE.y + PRESET_DOCK_ITEM_GAP,
        );
        let (selected_fill, selected_stroke) =
            find_rect_near(&rest_shapes_4, selected_tile_center, PRESET_DOCK_TILE_SIZE)
                .expect("selected preset tile");
        assert_eq!(selected_stroke.color, t.accent);
        assert_eq!(selected_fill, t.accent_soft);
        if let Some((unselected_fill, unselected_stroke)) = find_rect_near(
            &rest_shapes_4,
            unselected_tile_center,
            PRESET_DOCK_TILE_SIZE,
        ) {
            assert_eq!(unselected_stroke.color, Color32::TRANSPARENT);
            assert_eq!(unselected_fill, Color32::TRANSPARENT);
        }

        let (_, palette_stroke) = find_rect_near(
            &rest_shapes_4,
            palette_center,
            Vec2::splat(COLOR_DOCK_PALETTE_BTN_SIZE),
        )
        .expect("palette button");
        assert_eq!(palette_stroke.color, Color32::TRANSPARENT);

        let (_, add_stroke) = find_rect_near(
            &rest_shapes_4,
            add_center,
            Vec2::splat(PRESET_DOCK_ADD_BTN_SIZE),
        )
        .expect("'+' button anchored near bottom above trash");
        assert_eq!(add_stroke.color, Color32::TRANSPARENT);

        let (_, del_stroke) = find_rect_near(
            &rest_shapes_4,
            del_center,
            Vec2::splat(COLOR_DOCK_PALETTE_BTN_SIZE),
        )
        .expect("trash button");
        assert_eq!(del_stroke.color, Color32::TRANSPARENT);

        // Hovering each control subtly reveals a neutral border (including non-red trash).
        for (label, target_pos, expected_size) in [
            (
                "unselected tile",
                unselected_tile_center,
                PRESET_DOCK_TILE_SIZE,
            ),
            (
                "palette",
                palette_center,
                Vec2::splat(COLOR_DOCK_PALETTE_BTN_SIZE),
            ),
            ("add", add_center, Vec2::splat(PRESET_DOCK_ADD_BTN_SIZE)),
            (
                "trash",
                del_center,
                Vec2::splat(COLOR_DOCK_PALETTE_BTN_SIZE),
            ),
        ] {
            for _ in 0..8 {
                time += 0.04;
                let _ = step_editor_frame(
                    &ctx,
                    &mut app,
                    viewport,
                    time,
                    0.04,
                    vec![egui::Event::PointerMoved(target_pos)],
                );
            }
            let hovered_shapes = step_editor_frame(
                &ctx,
                &mut app,
                viewport,
                time + 0.04,
                0.04,
                vec![egui::Event::PointerMoved(target_pos)],
            )
            .0;
            time += 0.04;
            let (hov_fill, hov_stroke) = find_rect_near(&hovered_shapes, target_pos, expected_size)
                .unwrap_or_else(|| panic!("{label} rect missing when hovered"));
            assert!(
                hov_stroke.color.a() > 0 && hov_stroke.color != t.danger_border,
                "{label} hover border {:?} should appear subtly and stay neutral",
                hov_stroke.color
            );
            assert!(
                hov_fill.a() > 0 && hov_fill != t.danger_bg,
                "{label} hover fill {:?} should appear subtly and stay neutral",
                hov_fill
            );
        }

        // Adding a 5th preset shows all 5 presets cleanly without clipping on the 7-swatch palette.
        let mut ps5 = papercraft_doc::PenSettings::fountain_pen();
        ps5.size = 6.0;
        app.session
            .execute(
                "preset.save",
                &json!({ "name": "FP · 6 pt", "settings": ps5, "include_color": true }),
            )
            .unwrap();
        let shapes_5 = step_toolbar_frames(&ctx, &mut app, &mut time, 4);
        assert!(
            find_text_inside_rect(&shapes_5, dock_rect, "6 pt").is_some(),
            "5th preset must remain visible without scrolling on the standard 7-swatch palette"
        );
        assert_no_clipped_preset_tiles(&shapes_5, dock_rect, "5 visible presets");
    }

    fn dock_swatch_disc(shape: &egui::Shape) -> Option<(egui::Pos2, f32, Color32)> {
        match shape {
            egui::Shape::Circle(c) if c.fill != Color32::TRANSPARENT => {
                Some((c.center, c.radius, c.fill))
            }
            egui::Shape::Mesh(m) if m.vertices.len() == 129 && m.indices.len() == 64 * 9 => {
                let center = m.vertices[0].pos;
                let fill = m.vertices[0].color;
                if fill == Color32::TRANSPARENT {
                    return None;
                }
                let r =
                    0.5 * (m.vertices[1].pos.distance(center) + m.vertices[2].pos.distance(center));
                Some((center, r, fill))
            }
            _ => None,
        }
    }

    fn count_dock_swatch_circles(
        shapes: &[egui::epaint::ClippedShape],
        dock_rect: egui::Rect,
    ) -> usize {
        fn visit(shape: &egui::Shape, dock_rect: egui::Rect) -> usize {
            if let Some((center, radius, _)) = dock_swatch_disc(shape) {
                return usize::from(dock_rect.contains(center) && (radius - 7.8).abs() <= 0.25);
            }
            match shape {
                egui::Shape::Vec(items) => items.iter().map(|s| visit(s, dock_rect)).sum(),
                _ => 0,
            }
        }
        shapes.iter().map(|c| visit(&c.shape, dock_rect)).sum()
    }

    #[test]
    fn floating_dock_presets_collapse_by_default_show_active_tool_icon_and_divider() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);

        let mut ps = papercraft_doc::PenSettings::fountain_pen();
        ps.size = 9.5;
        app.session
            .execute(
                "preset.save",
                &json!({ "name": "FP · 9.5 pt", "settings": ps, "include_color": true }),
            )
            .unwrap();

        let ctx = egui::Context::default();
        let mut time = 0.0_f64;
        let shapes = step_toolbar_frames(&ctx, &mut app, &mut time, 6);
        let dock_rect = app.view.color_dock.last_rect;
        assert!(dock_rect.is_positive());
        assert!(!app.session.prefs.dock_presets_pinned);
        assert!(
            (46.0..=56.0).contains(&dock_rect.width()),
            "presets must be collapsed by default (~50 px wide), got {dock_rect:?}"
        );
        assert!(
            find_text_inside_rect(&shapes, dock_rect, "9.5 pt").is_none(),
            "saved presets must stay hidden while dock is collapsed"
        );
        assert_eq!(app.session.prefs.ink_palette.len(), 7);
        assert_eq!(
            count_dock_swatch_circles(&shapes, dock_rect),
            7,
            "dock should show 7 ink swatches after removing one color option for the presets button"
        );

        let palette_pos = dock_palette_btn_pos(dock_rect, true, false);
        let toggle_pos = dock_preset_toggle_btn_pos(dock_rect, false);
        let has_divider_between = shapes.iter().any(|c| {
            fn visit(shape: &egui::Shape, x0: f32, x1: f32, y_min: f32, y_max: f32) -> bool {
                match shape {
                    egui::Shape::LineSegment { points, .. } => {
                        (points[0].y - points[1].y).abs() < 0.5
                            && points[0].x >= x0
                            && points[1].x <= x1
                            && points[0].y > y_min
                            && points[0].y < y_max
                            && (points[1].x - points[0].x) >= 20.0
                    }
                    egui::Shape::Vec(items) => items.iter().any(|s| visit(s, x0, x1, y_min, y_max)),
                    _ => false,
                }
            }
            visit(
                &c.shape,
                dock_rect.left(),
                dock_rect.right(),
                palette_pos.y + COLOR_DOCK_PALETTE_BTN_SIZE * 0.5 - 1.0,
                toggle_pos.y - COLOR_DOCK_PALETTE_BTN_SIZE * 0.5 + 1.0,
            )
        });
        assert!(
            has_divider_between,
            "a horizontal divider must separate the new presets button from the palette button above it"
        );

        // Switching pen tools updates the icon texture rendered inside the new presets toggle button.
        let toggle_rect =
            egui::Rect::from_center_size(toggle_pos, Vec2::splat(COLOR_DOCK_PALETTE_BTN_SIZE));
        let button_texture = |shapes: &[egui::epaint::ClippedShape], rect: egui::Rect| {
            fn visit(shape: &egui::Shape, rect: egui::Rect) -> Option<egui::TextureId> {
                match shape {
                    egui::Shape::Mesh(m) => {
                        let mut b = egui::Rect::NOTHING;
                        for v in &m.vertices {
                            b.extend_with(v.pos);
                        }
                        (b.is_positive() && rect.contains(b.center())).then_some(m.texture_id)
                    }
                    egui::Shape::Vec(items) => items.iter().find_map(|s| visit(s, rect)),
                    _ => None,
                }
            }
            shapes.iter().find_map(|c| visit(&c.shape, rect))
        };

        let fp_tex = button_texture(&shapes, toggle_rect).expect("FountainPen icon texture");
        app.session
            .execute("tool.select", &json!({ "tool": "BrushPen" }))
            .unwrap();
        let brush_shapes = step_toolbar_frames(&ctx, &mut app, &mut time, 4);
        let brush_rect = egui::Rect::from_center_size(
            dock_preset_toggle_btn_pos(app.view.color_dock.last_rect, false),
            Vec2::splat(COLOR_DOCK_PALETTE_BTN_SIZE),
        );
        let brush_tex = button_texture(&brush_shapes, brush_rect).expect("BrushPen icon texture");
        assert_ne!(
            fp_tex, brush_tex,
            "presets button icon must update to reflect active BrushPen tool"
        );

        app.session
            .execute("tool.select", &json!({ "tool": "Highlighter" }))
            .unwrap();
        let hl_shapes = step_toolbar_frames(&ctx, &mut app, &mut time, 4);
        let hl_rect = egui::Rect::from_center_size(
            dock_preset_toggle_btn_pos(app.view.color_dock.last_rect, false),
            Vec2::splat(COLOR_DOCK_PALETTE_BTN_SIZE),
        );
        let hl_tex = button_texture(&hl_shapes, hl_rect).expect("Highlighter icon texture");
        assert_ne!(hl_tex, fp_tex);
        assert_ne!(hl_tex, brush_tex);
    }

    #[test]
    fn floating_dock_preset_toggle_colors_icon_only_when_preset_selected_not_on_pin() {
        fn button_texture(
            shapes: &[egui::epaint::ClippedShape],
            rect: egui::Rect,
        ) -> Option<egui::TextureId> {
            fn visit(shape: &egui::Shape, rect: egui::Rect) -> Option<egui::TextureId> {
                match shape {
                    egui::Shape::Mesh(m) => {
                        let mut b = egui::Rect::NOTHING;
                        for v in &m.vertices {
                            b.extend_with(v.pos);
                        }
                        (b.is_positive() && rect.contains(b.center())).then_some(m.texture_id)
                    }
                    egui::Shape::Vec(items) => items.iter().find_map(|s| visit(s, rect)),
                    _ => None,
                }
            }
            shapes.iter().find_map(|c| visit(&c.shape, rect))
        }

        fn button_frame(
            shapes: &[egui::epaint::ClippedShape],
            center: egui::Pos2,
        ) -> Option<(Color32, Stroke)> {
            fn visit(
                shape: &egui::Shape,
                center: egui::Pos2,
                found: &mut bool,
                fill: &mut Color32,
                stroke: &mut Stroke,
            ) {
                match shape {
                    egui::Shape::Rect(rs)
                        if (rs.rect.width() - COLOR_DOCK_PALETTE_BTN_SIZE).abs() < 0.8
                            && (rs.rect.height() - COLOR_DOCK_PALETTE_BTN_SIZE).abs() < 0.8
                            && (rs.rect.center() - center).length() < 4.0 =>
                    {
                        *found = true;
                        if rs.fill != Color32::TRANSPARENT {
                            *fill = rs.fill;
                        }
                        if rs.stroke.color != Color32::TRANSPARENT && rs.stroke.width > 0.0 {
                            *stroke = rs.stroke;
                        }
                    }
                    egui::Shape::Path(path) if path.closed => {
                        let r = path.visual_bounding_rect();
                        if (r.width() - COLOR_DOCK_PALETTE_BTN_SIZE).abs() < 1.2
                            && (r.height() - COLOR_DOCK_PALETTE_BTN_SIZE).abs() < 1.2
                            && (r.center() - center).length() < 4.0
                        {
                            *found = true;
                            if path.fill != Color32::TRANSPARENT {
                                *fill = path.fill;
                            }
                            if let egui::epaint::ColorMode::Solid(c) = path.stroke.color
                                && c != Color32::TRANSPARENT
                                && path.stroke.width > 0.0
                            {
                                *stroke = Stroke::new(path.stroke.width, c);
                            }
                        }
                    }
                    egui::Shape::Vec(items) => {
                        for s in items {
                            visit(s, center, found, fill, stroke);
                        }
                    }
                    _ => {}
                }
            }
            let mut found = false;
            let mut fill = Color32::TRANSPARENT;
            let mut stroke = Stroke::NONE;
            for c in shapes {
                visit(&c.shape, center, &mut found, &mut fill, &mut stroke);
            }
            found.then_some((fill, stroke))
        }

        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
        app.session
            .execute("tool.select", &json!({ "tool": "Pencil" }))
            .unwrap();
        let t = Tokens::for_prefs(&app.session.prefs);

        let mut green_ps = papercraft_doc::PenSettings::pencil();
        green_ps.color = Color::from_rgba8(0x16, 0xA3, 0x4A, 0xFF);
        green_ps.size = 1.6;
        let green_id = app
            .session
            .execute(
                "preset.save",
                &json!({ "name": "Pencil · 1.6 pt", "settings": green_ps, "include_color": true }),
            )
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string();

        let mut red_ps = papercraft_doc::PenSettings::pencil();
        red_ps.color = Color::from_rgba8(0xDC, 0x26, 0x26, 0xFF);
        red_ps.size = 2.4;
        let red_id = app
            .session
            .execute(
                "preset.save",
                &json!({ "name": "Pencil · 2.4 pt", "settings": red_ps, "include_color": true }),
            )
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string();

        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 800.0);
        let mut time = 0.0_f64;

        // 1. Unpinned & no preset selected -> hollow outline icon, transparent rest frame.
        let shapes_rest = step_toolbar_frames(&ctx, &mut app, &mut time, 6);
        let toggle_pos = dock_preset_toggle_btn_pos(app.view.color_dock.last_rect, false);
        let toggle_rect =
            egui::Rect::from_center_size(toggle_pos, Vec2::splat(COLOR_DOCK_PALETTE_BTN_SIZE));
        let outline_tex =
            button_texture(&shapes_rest, toggle_rect).expect("outline Pencil icon texture");
        let (rest_fill, rest_stroke) =
            button_frame(&shapes_rest, toggle_pos).expect("preset toggle button rect");
        assert_eq!(rest_fill, Color32::TRANSPARENT);
        assert_eq!(rest_stroke.color, Color32::TRANSPARENT);

        // 2. Click to pin with NO preset selected -> pinned border/fill appears, icon stays hollow outline.
        click_toolbar_pos(&ctx, &mut app, &mut time, toggle_pos);
        assert!(app.session.prefs.dock_presets_pinned);
        assert_eq!(app.session.active_custom_preset(PenKind::Pencil), None);
        let shapes_pinned_empty = step_toolbar_frames(&ctx, &mut app, &mut time, 6);
        let pinned_pos = dock_preset_toggle_btn_pos(app.view.color_dock.last_rect, false);
        let pinned_rect =
            egui::Rect::from_center_size(pinned_pos, Vec2::splat(COLOR_DOCK_PALETTE_BTN_SIZE));
        let (pin_fill, pin_stroke) =
            button_frame(&shapes_pinned_empty, pinned_pos).expect("pinned preset toggle rect");
        assert_eq!(pin_fill, t.accent_soft);
        assert_eq!(pin_stroke.color, t.accent);
        assert_eq!(
            button_texture(&shapes_pinned_empty, pinned_rect),
            Some(outline_tex),
            "pinning presets without selecting a preset must keep the hollow outline icon"
        );

        // 3. Select green preset while pinned -> icon becomes full-color with preset color.
        app.session
            .execute("preset.applyCustom", &json!({ "id": green_id }))
            .unwrap();
        let shapes_pinned_green = step_toolbar_frames(&ctx, &mut app, &mut time, 4);
        let green_tex = button_texture(&shapes_pinned_green, pinned_rect)
            .expect("colored green Pencil icon texture");
        assert_ne!(
            green_tex, outline_tex,
            "selecting a preset must switch the toggle icon from outline to colored"
        );

        // 4. Unpin while preset remains selected -> pinned frame clears, colored icon remains.
        click_toolbar_pos(&ctx, &mut app, &mut time, pinned_pos);
        assert!(!app.session.prefs.dock_presets_pinned);
        let canvas_pos = egui::pos2(700.0, 420.0);
        let mut shapes_unpinned_green = Vec::new();
        for _ in 0..8 {
            time += 0.06;
            shapes_unpinned_green = step_editor_frame(
                &ctx,
                &mut app,
                viewport,
                time,
                0.06,
                vec![egui::Event::PointerMoved(canvas_pos)],
            )
            .0;
        }
        let unpinned_pos = dock_preset_toggle_btn_pos(app.view.color_dock.last_rect, false);
        let unpinned_rect =
            egui::Rect::from_center_size(unpinned_pos, Vec2::splat(COLOR_DOCK_PALETTE_BTN_SIZE));
        let (unpin_fill, unpin_stroke) =
            button_frame(&shapes_unpinned_green, unpinned_pos).expect("unpinned toggle rect");
        assert_eq!(unpin_fill, Color32::TRANSPARENT);
        assert_eq!(unpin_stroke.color, Color32::TRANSPARENT);
        assert_eq!(
            button_texture(&shapes_unpinned_green, unpinned_rect),
            Some(green_tex),
            "unpinning while a preset is selected must keep the colored preset icon"
        );

        // 5. Selecting another preset updates the colored icon; deleting it reverts to outline.
        app.session
            .execute("preset.applyCustom", &json!({ "id": red_id }))
            .unwrap();
        let shapes_unpinned_red = step_toolbar_frames(&ctx, &mut app, &mut time, 4);
        let red_tex = button_texture(&shapes_unpinned_red, unpinned_rect)
            .expect("colored red Pencil icon texture");
        assert_ne!(red_tex, outline_tex);
        assert_ne!(red_tex, green_tex);

        app.session
            .execute("preset.delete", &json!({ "id": red_id }))
            .unwrap();
        assert_eq!(app.session.active_custom_preset(PenKind::Pencil), None);
        let shapes_after_delete = step_toolbar_frames(&ctx, &mut app, &mut time, 4);
        assert_eq!(
            button_texture(&shapes_after_delete, unpinned_rect),
            Some(outline_tex),
            "deleting the active preset must revert the toggle icon back to hollow outline"
        );
    }

    #[test]
    fn floating_dock_presets_expand_on_hover_and_collapse_on_exit_for_mouse_and_stylus() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);

        let mut ps = papercraft_doc::PenSettings::fountain_pen();
        ps.size = 9.5;
        app.session
            .execute(
                "preset.save",
                &json!({ "name": "FP · 9.5 pt", "settings": ps, "include_color": true }),
            )
            .unwrap();

        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 800.0);
        let mut time = 0.0_f64;
        let _ = step_toolbar_frames(&ctx, &mut app, &mut time, 6);
        let collapsed_dock = app.view.color_dock.last_rect;
        assert!((46.0..=56.0).contains(&collapsed_dock.width()));

        // 1. Hovering a color swatch above the button does NOT expand presets.
        let swatch_pos = egui::pos2(
            collapsed_dock.left() + COLOR_DOCK_INNER_MARGIN_X + COLOR_DOCK_SWATCH_SIZE.x * 0.5,
            dock_body_top_y(collapsed_dock) + COLOR_DOCK_WILDCARD_SIZE.y + 20.0,
        );
        for _ in 0..4 {
            time += 0.06;
            let _ = step_editor_frame(
                &ctx,
                &mut app,
                viewport,
                time,
                0.06,
                vec![egui::Event::PointerMoved(swatch_pos)],
            );
        }
        assert!(
            app.view.color_dock.last_rect.width() <= 56.0,
            "hovering color swatches must keep presets collapsed"
        );

        // 2. Hovering the new presets toggle button expands presets smoothly.
        let toggle_pos = dock_preset_toggle_btn_pos(collapsed_dock, false);
        let mut shapes = Vec::new();
        for _ in 0..5 {
            time += 0.06;
            shapes = step_editor_frame(
                &ctx,
                &mut app,
                viewport,
                time,
                0.06,
                vec![egui::Event::PointerMoved(toggle_pos)],
            )
            .0;
        }
        let expanded_dock = app.view.color_dock.last_rect;
        assert!(
            (104.0..=118.0).contains(&expanded_dock.width()),
            "hovering presets button must expand presets column, got {expanded_dock:?}"
        );
        assert!(find_text_inside_rect(&shapes, expanded_dock, "9.5 pt").is_some());
        assert!(!app.session.prefs.dock_presets_pinned);

        // 3. Moving diagonally through the hover corridor onto the expanded preset tile keeps it open.
        let mid_corridor = egui::pos2(toggle_pos.x + 14.0, toggle_pos.y - 45.0);
        time += 0.04;
        let _ = step_editor_frame(
            &ctx,
            &mut app,
            viewport,
            time,
            0.04,
            vec![egui::Event::PointerMoved(mid_corridor)],
        );
        let tile_pos = egui::pos2(
            dock_preset_col_x(expanded_dock),
            dock_body_top_y(expanded_dock) + PRESET_DOCK_TILE_SIZE.y * 0.5,
        );
        for _ in 0..4 {
            time += 0.06;
            shapes = step_editor_frame(
                &ctx,
                &mut app,
                viewport,
                time,
                0.06,
                vec![egui::Event::PointerMoved(tile_pos)],
            )
            .0;
        }
        assert!(
            app.view.color_dock.last_rect.width() >= 104.0,
            "pointer over expanded presets panel must keep presets open"
        );
        assert!(find_text_inside_rect(&shapes, app.view.color_dock.last_rect, "9.5 pt").is_some());

        // 4. Moving pointer off to the canvas collapses presets automatically.
        let canvas_pos = egui::pos2(640.0, 400.0);
        for _ in 0..8 {
            time += 0.06;
            shapes = step_editor_frame(
                &ctx,
                &mut app,
                viewport,
                time,
                0.06,
                vec![egui::Event::PointerMoved(canvas_pos)],
            )
            .0;
        }
        assert!(
            app.view.color_dock.last_rect.width() <= 56.0,
            "leaving dock onto canvas must collapse presets, got {:?}",
            app.view.color_dock.last_rect
        );
        assert!(find_text_inside_rect(&shapes, app.view.color_dock.last_rect, "9.5 pt").is_none());

        // 5. Stylus HoverMove -> expands, HoverExit (PointerGone) -> collapses automatically.
        let mut hover_raw = egui::RawInput::default();
        app.stylus.apply_platform_stylus_point_events(
            &mut hover_raw,
            1.0,
            &[crate::stylus::PlatformStylusPointEvent::HoverMove {
                x_px: toggle_pos.x,
                y_px: toggle_pos.y,
            }],
        );
        assert!(
            hover_raw
                .events
                .iter()
                .any(|e| matches!(e, egui::Event::PointerMoved(_)))
        );
        for _ in 0..8 {
            time += 0.06;
            let _ = step_editor_frame(
                &ctx,
                &mut app,
                viewport,
                time,
                0.06,
                hover_raw.events.clone(),
            );
        }
        assert!(app.view.color_dock.last_rect.width() >= 104.0);

        let mut exit_raw = egui::RawInput::default();
        app.stylus.apply_platform_stylus_point_events(
            &mut exit_raw,
            1.0,
            &[crate::stylus::PlatformStylusPointEvent::HoverExit],
        );
        assert!(
            exit_raw
                .events
                .iter()
                .any(|e| matches!(e, egui::Event::PointerGone))
        );
        time += 0.06;
        let _ = step_editor_frame(&ctx, &mut app, viewport, time, 0.06, exit_raw.events);
        let _ = step_toolbar_frames(&ctx, &mut app, &mut time, 8);
        assert!(
            app.view.color_dock.last_rect.width() <= 56.0,
            "stylus HoverExit must collapse unpinned presets"
        );
    }

    #[test]
    fn floating_dock_presets_click_pins_unpins_and_persists_across_tools() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);

        let mut fp_ps = papercraft_doc::PenSettings::fountain_pen();
        fp_ps.size = 7.0;
        app.session
            .execute(
                "preset.save",
                &json!({ "name": "FP · 7 pt", "settings": fp_ps, "include_color": true }),
            )
            .unwrap();
        let mut br_ps = papercraft_doc::PenSettings::brush_pen();
        br_ps.size = 11.0;
        app.session
            .execute(
                "preset.save",
                &json!({ "name": "Brush · 11 pt", "settings": br_ps, "include_color": true }),
            )
            .unwrap();
        let mut hl_ps = papercraft_doc::PenSettings::highlighter();
        hl_ps.size = 18.0;
        app.session
            .execute(
                "preset.save",
                &json!({ "name": "HL · 18 pt", "settings": hl_ps, "include_color": true }),
            )
            .unwrap();

        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 800.0);
        let mut time = 0.0_f64;
        let _ = step_toolbar_frames(&ctx, &mut app, &mut time, 5);
        assert!(!app.session.prefs.dock_presets_pinned);

        // 1. Click presets toggle button -> pins open even after moving pointer far away.
        let toggle_pos = dock_preset_toggle_btn_pos(app.view.color_dock.last_rect, false);
        click_toolbar_pos(&ctx, &mut app, &mut time, toggle_pos);
        assert!(app.session.prefs.dock_presets_pinned);

        let canvas_pos = egui::pos2(700.0, 420.0);
        let mut shapes = Vec::new();
        for _ in 0..5 {
            time += 0.06;
            shapes = step_editor_frame(
                &ctx,
                &mut app,
                viewport,
                time,
                0.06,
                vec![egui::Event::PointerMoved(canvas_pos)],
            )
            .0;
        }
        assert!(app.view.color_dock.last_rect.width() >= 104.0);
        assert!(find_text_inside_rect(&shapes, app.view.color_dock.last_rect, "7 pt").is_some());

        // 2. Switching between pen tools keeps presets expanded globally & updates preset list.
        app.session
            .execute("tool.select", &json!({ "tool": "BrushPen" }))
            .unwrap();
        let br_shapes = step_toolbar_frames(&ctx, &mut app, &mut time, 4);
        assert!(app.view.color_dock.last_rect.width() >= 104.0);
        assert!(
            find_text_inside_rect(&br_shapes, app.view.color_dock.last_rect, "11 pt").is_some()
        );

        app.session
            .execute("tool.select", &json!({ "tool": "Highlighter" }))
            .unwrap();
        let hl_shapes = step_toolbar_frames(&ctx, &mut app, &mut time, 4);
        assert!(app.view.color_dock.last_rect.width() >= 104.0);
        assert!(
            find_text_inside_rect(&hl_shapes, app.view.color_dock.last_rect, "18 pt").is_some()
        );

        // 3. Switching through non-preset tools hides presets temporarily without losing global pin.
        app.session
            .execute("tool.select", &json!({ "tool": "LaserPointer" }))
            .unwrap();
        let _ = step_toolbar_frames(&ctx, &mut app, &mut time, 5);
        assert!(app.view.color_dock.last_rect.width() <= 56.0);
        assert!(app.session.prefs.dock_presets_pinned);

        app.session
            .execute("tool.select", &json!({ "tool": "Eraser" }))
            .unwrap();
        let _ = step_toolbar_frames(&ctx, &mut app, &mut time, 6);
        assert!(!app.view.color_dock.last_rect.is_positive());
        assert!(app.session.prefs.dock_presets_pinned);

        app.session
            .execute("tool.select", &json!({ "tool": "FountainPen" }))
            .unwrap();
        let back_shapes = step_toolbar_frames(&ctx, &mut app, &mut time, 6);
        assert!(app.view.color_dock.last_rect.width() >= 104.0);
        assert!(
            find_text_inside_rect(&back_shapes, app.view.color_dock.last_rect, "7 pt").is_some(),
            "global pin must restore expanded presets when returning to a pen tool"
        );

        // 4. Clicking the presets button again unpins and collapses immediately even while pointer stays over button.
        let toggle_pos_2 = dock_preset_toggle_btn_pos(app.view.color_dock.last_rect, false);
        click_toolbar_pos(&ctx, &mut app, &mut time, toggle_pos_2);
        assert!(!app.session.prefs.dock_presets_pinned);
        let unpinned_shapes = step_toolbar_frames(&ctx, &mut app, &mut time, 5);
        assert!(
            app.view.color_dock.last_rect.width() <= 56.0,
            "clicking to unpin must collapse immediately even without moving cursor away, got {:?}",
            app.view.color_dock.last_rect
        );
        assert!(
            find_text_inside_rect(&unpinned_shapes, app.view.color_dock.last_rect, "7 pt")
                .is_none()
        );

        // Moving pointer out and back onto the button re-enables hover expansion cleanly.
        for _ in 0..3 {
            time += 0.05;
            let _ = step_editor_frame(
                &ctx,
                &mut app,
                viewport,
                time,
                0.05,
                vec![egui::Event::PointerMoved(canvas_pos)],
            );
        }
        for _ in 0..5 {
            time += 0.06;
            let _ = step_editor_frame(
                &ctx,
                &mut app,
                viewport,
                time,
                0.06,
                vec![egui::Event::PointerMoved(toggle_pos_2)],
            );
        }
        assert!(app.view.color_dock.last_rect.width() >= 104.0);
    }

    #[test]
    fn floating_dock_presets_expand_inward_on_right_toolbar_without_shifting_toggle_button() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
        crate::apply_toolbar_position(&mut app, ToolbarPosition::Right);

        let mut ps = papercraft_doc::PenSettings::fountain_pen();
        ps.size = 6.5;
        app.session
            .execute(
                "preset.save",
                &json!({ "name": "FP · 6.5 pt", "settings": ps, "include_color": true }),
            )
            .unwrap();

        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 800.0);
        let mut time = 0.0_f64;
        let _ = step_toolbar_frames(&ctx, &mut app, &mut time, 8);

        let collapsed = app.view.color_dock.last_rect;
        assert!((46.0..=56.0).contains(&collapsed.width()));
        let toggle_pos = dock_preset_toggle_btn_pos(collapsed, true);

        // Hovering expands inward (leftward) while keeping dock.right() and the button stationary.
        let mut shapes = Vec::new();
        for _ in 0..5 {
            time += 0.06;
            shapes = step_editor_frame(
                &ctx,
                &mut app,
                viewport,
                time,
                0.06,
                vec![egui::Event::PointerMoved(toggle_pos)],
            )
            .0;
        }
        let expanded = app.view.color_dock.last_rect;
        assert!((104.0..=118.0).contains(&expanded.width()));
        assert!(
            (expanded.right() - collapsed.right()).abs() <= 1.0,
            "right-docked dock must stay pinned to right edge during inward preset expansion"
        );
        assert!(find_text_inside_rect(&shapes, expanded, "6.5 pt").is_some());

        // Clicking at the exact same toggle_pos while hovering pins presets reliably.
        click_toolbar_pos(&ctx, &mut app, &mut time, toggle_pos);
        assert!(
            app.session.prefs.dock_presets_pinned,
            "click at toggle_pos must hit the stationary button and pin presets in Right mode"
        );
    }

    #[test]
    fn horizontal_toolbar_centers_button_blocks_across_responsive_widths() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        app.session
            .execute("theme.set", &json!({ "theme": "Dark" }))
            .unwrap();

        #[derive(Default)]
        struct HeaderShapes {
            icon_quads: Vec<egui::Rect>,
            square_btns: Vec<egui::Rect>,
            edge_tabs: Vec<egui::Rect>,
            dividers: Vec<(f32, f32)>,
        }

        fn scan_header(shape: &egui::Shape, header: egui::Rect, out: &mut HeaderShapes) {
            match shape {
                egui::Shape::Rect(rs) => {
                    if !header.contains(rs.rect.center()) {
                        return;
                    }
                    let w = rs.rect.width();
                    let h = rs.rect.height();
                    if (h - TOOLBAR_ROW_HEIGHT).abs() <= 0.6 {
                        if rs.corner_radius.ne >= 14 || rs.corner_radius.nw >= 14 {
                            out.edge_tabs.push(rs.rect);
                        } else if (w - TOOLBAR_ROW_HEIGHT).abs() <= 0.6 {
                            out.square_btns.push(rs.rect);
                        }
                    }
                }
                egui::Shape::Path(path) if path.closed => {
                    let r = path.visual_bounding_rect();
                    if header.contains(r.center())
                        && (r.height() - TOOLBAR_ROW_HEIGHT).abs() <= 0.8
                        && (r.width() - TOOLBAR_ROW_HEIGHT).abs() <= 0.8
                    {
                        out.square_btns.push(r);
                    }
                }
                egui::Shape::Mesh(m) if m.vertices.len() == 4 && m.indices.len() == 6 => {
                    let r = egui::Rect::from_points(&[
                        m.vertices[0].pos,
                        m.vertices[1].pos,
                        m.vertices[2].pos,
                        m.vertices[3].pos,
                    ]);
                    if header.contains(r.center())
                        && (r.width() - crate::icons::TOOLBAR_ICON_DIM).abs() <= 0.5
                        && (r.height() - crate::icons::TOOLBAR_ICON_DIM).abs() <= 0.5
                    {
                        out.icon_quads.push(r);
                    }
                    if let Some(tab) = edge_tab_from_icon_bounds(r, header) {
                        out.edge_tabs.push(tab);
                    }
                }
                egui::Shape::LineSegment { points, .. } => {
                    let mid = egui::pos2(
                        (points[0].x + points[1].x) * 0.5,
                        (points[0].y + points[1].y) * 0.5,
                    );
                    if header.contains(mid) && (points[0].x - points[1].x).abs() <= 0.5 {
                        out.dividers.push((points[0].x, mid.y));
                    }
                }
                egui::Shape::Vec(items) => {
                    for s in items {
                        scan_header(s, header, out);
                    }
                }
                _ => {}
            }
        }

        let primary_switch_on_row1 =
            |s: &HeaderShapes, left_w: f32, right_limit: f32| -> egui::Rect {
                let mut row1_icons: Vec<egui::Rect> = s
                    .icon_quads
                    .iter()
                    .copied()
                    .filter(|r| {
                        !s.edge_tabs.iter().any(|tab| tab.contains(r.center()))
                            && r.center().x > left_w
                            && r.center().x < right_limit
                    })
                    .collect();
                row1_icons.sort_by(|a, b| a.left().total_cmp(&b.left()));
                assert!(
                    row1_icons.len() >= 10,
                    "expected at least 10 primary tool icons on row 1, got {}",
                    row1_icons.len()
                );
                let pad = (TOOLBAR_ROW_HEIGHT - crate::icons::TOOLBAR_ICON_DIM) * 0.5;
                let first = row1_icons[0];
                let tenth = row1_icons[9];
                egui::Rect::from_min_max(
                    egui::pos2(first.left() - pad, first.top() - pad),
                    egui::pos2(tenth.right() + pad, first.bottom() + pad),
                )
            };

        let render_at =
            |width: f32, app: &mut PaperCraftApp| -> (egui::Rect, HeaderShapes, f32, f32, f32) {
                let ctx = egui::Context::default();
                let mut header = egui::Rect::NOTHING;
                let mut shapes_out = HeaderShapes::default();
                let mut left_w = 0.0;
                let mut center_w = 0.0;
                let mut right_w = 0.0;
                for step in 0..3 {
                    let out = ctx.run_ui(
                        egui::RawInput {
                            screen_rect: Some(egui::Rect::from_min_size(
                                egui::Pos2::ZERO,
                                Vec2::new(width, 800.0),
                            )),
                            time: Some(f64::from(step) * 0.05),
                            ..Default::default()
                        },
                        |ui| {
                            crate::theme::apply_visuals(ui.ctx(), papercraft_doc::UiTheme::Dark);
                            left_w = measure_left_zone(ui);
                            center_w = measure_center_zone(ui, &app.session.prefs);
                            right_w = measure_right_zone(ui);
                            header = show_inner(app, ui);
                        },
                    );
                    shapes_out = HeaderShapes::default();
                    for clipped in &out.shapes {
                        scan_header(&clipped.shape, header, &mut shapes_out);
                    }
                    out.drop_without_applying_deltas();
                }
                (header, shapes_out, left_w, center_w, right_w)
            };

        let icon_pad = (TOOLBAR_ROW_HEIGHT - crate::icons::TOOLBAR_ICON_DIM) * 0.5;

        // 1. Single-row widths keep center tools equidistant from left & right.
        for width in [1440.0_f32, 1280.0, 1090.0, 1024.0, 960.0] {
            let (header, s, left_w, center_w, right_w) = render_at(width, &mut app);
            assert!(
                header.height() <= 56.0,
                "width {width} should be single-row, got {:?}",
                header
            );
            let switch = primary_switch_on_row1(&s, left_w, width - right_w);
            let expected_left = left_w + (width - left_w - right_w - center_w) * 0.5;
            let left_gap = switch.left() - left_w;
            let right_gap = (width - right_w) - (switch.left() + center_w);
            assert!(
                (switch.left() - expected_left).abs() <= 1.5 && (left_gap - right_gap).abs() <= 1.5,
                "width {width}: tool block at {:.1} not centered between left ({left_w:.1}) and right ({:.1}); left_gap={left_gap:.1}, right_gap={right_gap:.1}",
                switch.left(),
                width - right_w
            );
        }

        // 2. Medium split widths keep tools centered on row 1 and center utilities on row 2.
        for width in [900.0_f32, 860.0, 820.0] {
            let (header, s, left_w, center_w, _) = render_at(width, &mut app);
            assert!(
                header.height() > 56.0 && header.height() <= 98.0,
                "width {width} should use 2 toolbar rows, got {:?}",
                header
            );
            let right_edge_tab = s
                .edge_tabs
                .iter()
                .max_by(|a, b| a.right().total_cmp(&b.right()))
                .copied()
                .expect("right edge tab");
            let row1_bottom = right_edge_tab.bottom() + 2.0;
            let row1_only = HeaderShapes {
                icon_quads: s
                    .icon_quads
                    .iter()
                    .copied()
                    .filter(|r| r.center().y < row1_bottom)
                    .collect(),
                square_btns: s.square_btns.clone(),
                edge_tabs: s.edge_tabs.clone(),
                dividers: s.dividers.clone(),
            };
            let switch = primary_switch_on_row1(&row1_only, left_w, right_edge_tab.left());
            let left_gap = switch.left() - left_w;
            let right_gap = right_edge_tab.left() - (switch.left() + center_w);
            assert!(
                (left_gap - right_gap).abs() <= 2.0,
                "width {width}: row-1 tools not centered (left_gap={left_gap:.1}, right_gap={right_gap:.1})"
            );

            // Row 2 controls (below row 1) must be centered across the toolbar width.
            let mut row2_min = f32::INFINITY;
            let mut row2_max = f32::NEG_INFINITY;
            for icon in &s.icon_quads {
                let r = icon.expand(icon_pad);
                if r.top() >= row1_bottom {
                    row2_min = row2_min.min(r.left());
                    row2_max = row2_max.max(r.right());
                }
            }
            assert!(
                row2_min.is_finite() && row2_max.is_finite(),
                "width {width}: expected utility controls on row 2"
            );
            let row2_center = (row2_min + row2_max) * 0.5;
            assert!(
                (row2_center - width * 0.5).abs() <= 2.0,
                "width {width}: row-2 utility block [{row2_min:.1}..{row2_max:.1}] center {row2_center:.1} != {:.1}",
                width * 0.5
            );
        }

        fn assert_narrow_rows_centered(
            width: f32,
            header: egui::Rect,
            s: &HeaderShapes,
            icon_pad: f32,
        ) {
            assert!(
                header.width() <= width + 0.5,
                "width {width}: header {header:?} overflowed viewport"
            );
            let left_tab = s
                .edge_tabs
                .iter()
                .min_by(|a, b| a.left().total_cmp(&b.left()))
                .copied()
                .expect("left edge tab");
            let row1_bottom = left_tab.bottom() + 2.0;

            let mut row_bounds: Vec<(f32, f32, f32)> = Vec::new();
            let mut add_rect = |r: egui::Rect| {
                if r.top() < row1_bottom {
                    return;
                }
                assert!(
                    r.left() >= -0.5 && r.right() <= width + 0.5,
                    "width {width}: control {r:?} overflowed toolbar width"
                );
                let cy = r.center().y;
                if let Some(existing) = row_bounds
                    .iter_mut()
                    .find(|(y, _, _)| (*y - cy).abs() < 6.0)
                {
                    existing.1 = existing.1.min(r.left());
                    existing.2 = existing.2.max(r.right());
                } else {
                    row_bounds.push((cy, r.left(), r.right()));
                }
            };
            for icon in &s.icon_quads {
                if !s.edge_tabs.iter().any(|tab| tab.contains(icon.center())) {
                    add_rect(icon.expand(icon_pad));
                }
            }
            for &r in &s.square_btns {
                add_rect(r);
            }
            let min_rows = if width >= 580.0 { 1 } else { 2 };
            assert!(
                row_bounds.len() >= min_rows,
                "width {width}: expected >= {min_rows} wrapped rows below edge row, got {row_bounds:?}"
            );
            for (cy, min_x, max_x) in &row_bounds {
                let center = (min_x + max_x) * 0.5;
                assert!(
                    (center - width * 0.5).abs() <= 2.0,
                    "width {width}: row y={cy:.1} [{min_x:.1}..{max_x:.1}] center {center:.1} not centered at {:.1}",
                    width * 0.5
                );
            }
            for (div_x, div_y) in &s.dividers {
                let row = row_bounds
                    .iter()
                    .find(|(y, _, _)| (*y - *div_y).abs() < 8.0)
                    .unwrap_or_else(|| {
                        panic!("width {width}: divider at ({div_x:.1},{div_y:.1}) without row")
                    });
                assert!(
                    *div_x > row.1 + 4.0 && *div_x < row.2 - 4.0,
                    "width {width}: orphan boundary divider at x={div_x:.1} on row [{:.1}..{:.1}]",
                    row.1,
                    row.2
                );
            }
        }

        // 3. Narrow widths (< 707) center every wrapped row and never leave orphan boundary dividers.
        for width in [700.0_f32, 640.0, 520.0, 480.0, 400.0, 340.0] {
            let (header, s, _, _, _) = render_at(width, &mut app);
            assert_narrow_rows_centered(width, header, &s, icon_pad);
        }
    }

    #[test]
    fn floating_color_dock_cannot_be_dragged_under_fixed_context_tray_or_stay_trapped() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
        app.view.pages_sidebar_open = false;
        app.view.inspector_open = false;

        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 800.0);
        let mut time = 0.0_f64;

        let drag_dock = |ctx: &egui::Context,
                         app: &mut PaperCraftApp,
                         time: &mut f64,
                         start_grip: egui::Pos2,
                         target_grip: egui::Pos2| {
            *time += 0.03;
            let _ = step_editor_frame(
                ctx,
                app,
                viewport,
                *time,
                0.03,
                vec![
                    egui::Event::PointerMoved(start_grip),
                    egui::Event::PointerButton {
                        pos: start_grip,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
            *time += 0.03;
            let _ = step_editor_frame(
                ctx,
                app,
                viewport,
                *time,
                0.03,
                vec![egui::Event::PointerMoved(target_grip)],
            );
            *time += 0.03;
            let _ = step_editor_frame(
                ctx,
                app,
                viewport,
                *time,
                0.03,
                vec![
                    egui::Event::PointerMoved(target_grip),
                    egui::Event::PointerButton {
                        pos: target_grip,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
            for _ in 0..16 {
                *time += 0.03;
                let _ = step_editor_frame(ctx, app, viewport, *time, 0.03, Vec::new());
            }
        };

        // 1. Top toolbar: dragging the color dock directly into the fixed context tray stops cleanly below it,
        // leaving its grip handle completely visible and draggable afterward.
        crate::apply_toolbar_position(&mut app, ToolbarPosition::Top);
        let mut shapes = Vec::new();
        for _ in 0..6 {
            time += 0.08;
            shapes = step_editor_frame(&ctx, &mut app, viewport, time, 0.08, Vec::new()).0;
        }
        let t = Tokens::for_prefs(&app.session.prefs);
        let top_tray = find_tray_frame_rect(&shapes, t.panel_bg, 90.0).expect("top context tray");
        let initial_rect = app.view.color_dock.last_rect;
        let start_grip = egui::pos2(
            initial_rect.center().x,
            initial_rect.top() + COLOR_DOCK_INNER_MARGIN_Y + COLOR_DOCK_GRIP_SIZE.y * 0.5,
        );
        drag_dock(&ctx, &mut app, &mut time, start_grip, top_tray.center());

        let clamped_rect = app.view.color_dock.last_rect;
        assert!(
            !clamped_rect.intersects(top_tray),
            "color dock {clamped_rect:?} must never overlap fixed top context tray {top_tray:?}"
        );
        assert!(
            clamped_rect.top() >= top_tray.bottom() + 7.5,
            "color dock {clamped_rect:?} must stay cleanly below fixed top tray {top_tray:?}"
        );

        // Grip remains reachable and can be dragged downward again.
        let clamped_grip = egui::pos2(
            clamped_rect.center().x,
            clamped_rect.top() + COLOR_DOCK_INNER_MARGIN_Y + COLOR_DOCK_GRIP_SIZE.y * 0.5,
        );
        drag_dock(
            &ctx,
            &mut app,
            &mut time,
            clamped_grip,
            egui::pos2(clamped_grip.x, clamped_grip.y + 120.0),
        );
        let moved_down = app.view.color_dock.last_rect;
        assert!(
            moved_down.top() >= clamped_rect.top() + 100.0,
            "grip must remain reachable to drag dock away again: before={clamped_rect:?}, after={moved_down:?}"
        );

        // 2. Pre-existing trapped custom_pos inside the context tray is immediately clamped out.
        app.view.color_dock.custom_pos = Some(egui::pos2(top_tray.left() + 8.0, top_tray.top()));
        for _ in 0..8 {
            time += 0.04;
            let _ = step_editor_frame(&ctx, &mut app, viewport, time, 0.04, Vec::new());
        }
        let recovered_rect = app.view.color_dock.last_rect;
        assert!(
            !recovered_rect.intersects(top_tray) && recovered_rect.top() >= top_tray.bottom() + 7.5,
            "trapped custom_pos must be clamped clear of top tray {top_tray:?}, got {recovered_rect:?}"
        );

        // 3. Bottom toolbar: dragging down into the fixed bottom context tray clamps cleanly above it.
        app.view.color_dock.custom_pos = None;
        crate::apply_toolbar_position(&mut app, ToolbarPosition::Bottom);
        for _ in 0..6 {
            time += 0.08;
            shapes = step_editor_frame(&ctx, &mut app, viewport, time, 0.08, Vec::new()).0;
        }
        let bottom_tray = find_rounded_frame_in_shapes(
            &shapes,
            t.panel_bg,
            CONTEXT_TRAY_CORNER_RADIUS,
            Vec2::new(80.0, 30.0),
            Vec2::new(1200.0, 320.0),
        )
        .expect("bottom context tray");
        let bot_initial = app.view.color_dock.last_rect;
        let bot_grip = egui::pos2(
            bot_initial.center().x,
            bot_initial.top() + COLOR_DOCK_INNER_MARGIN_Y + COLOR_DOCK_GRIP_SIZE.y * 0.5,
        );
        drag_dock(
            &ctx,
            &mut app,
            &mut time,
            bot_grip,
            egui::pos2(bottom_tray.center().x, bottom_tray.center().y),
        );
        let bot_clamped = app.view.color_dock.last_rect;
        assert!(
            !bot_clamped.intersects(bottom_tray) && bot_clamped.bottom() <= bottom_tray.top() - 7.5,
            "color dock {bot_clamped:?} must stay cleanly above fixed bottom tray {bottom_tray:?}"
        );

        // 4. Left & Right toolbars: dragging up into the top context tray clamps cleanly below it.
        for pos in [ToolbarPosition::Left, ToolbarPosition::Right] {
            app.view.color_dock.custom_pos = None;
            crate::apply_toolbar_position(&mut app, pos);
            for _ in 0..6 {
                time += 0.08;
                shapes = step_editor_frame(&ctx, &mut app, viewport, time, 0.08, Vec::new()).0;
            }
            let side_tray = find_rounded_frame_in_shapes(
                &shapes,
                t.panel_bg,
                CONTEXT_TRAY_CORNER_RADIUS,
                Vec2::new(80.0, 30.0),
                Vec2::new(1200.0, 320.0),
            )
            .expect("vertical-toolbar top context tray");
            let side_initial = app.view.color_dock.last_rect;
            let side_grip = egui::pos2(
                side_initial.center().x,
                side_initial.top() + COLOR_DOCK_INNER_MARGIN_Y + COLOR_DOCK_GRIP_SIZE.y * 0.5,
            );
            drag_dock(&ctx, &mut app, &mut time, side_grip, side_tray.center());
            let side_clamped = app.view.color_dock.last_rect;
            assert!(
                !side_clamped.intersects(side_tray)
                    && side_clamped.top() >= side_tray.bottom() + 7.5,
                "{pos:?}-mode color dock {side_clamped:?} must stay cleanly below top tray {side_tray:?}"
            );
        }
    }

    #[test]
    fn floating_dock_color_column_stays_still_while_presets_expand_and_collapse() {
        fn swatch_centers_x(shapes: &[egui::epaint::ClippedShape], dock: egui::Rect) -> Vec<f32> {
            fn visit(shape: &egui::Shape, dock: egui::Rect, out: &mut Vec<f32>) {
                if let Some((center, radius, _)) = dock_swatch_disc(shape) {
                    if dock.contains(center) && (6.0..=9.0).contains(&radius) {
                        out.push(center.x);
                    }
                    return;
                }
                if let egui::Shape::Vec(items) = shape {
                    items.iter().for_each(|s| visit(s, dock, out));
                }
            }
            let mut out = Vec::new();
            for c in shapes {
                visit(&c.shape, dock, &mut out);
            }
            out
        }

        for pos in [ToolbarPosition::Top, ToolbarPosition::Right] {
            let mut app = PaperCraftApp::default();
            crate::open_notebook_in_editor(&mut app, 0);
            app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
            app.view.pages_sidebar_open = false;
            app.view.inspector_open = false;
            crate::apply_toolbar_position(&mut app, pos);
            let ctx = egui::Context::default();
            let viewport = Vec2::new(1280.0, 800.0);
            let t = Tokens::for_prefs(&app.session.prefs);
            let mut time = 0.0_f64;
            let mut shapes = Vec::new();
            for _ in 0..10 {
                time += 0.05;
                shapes = step_editor_frame(&ctx, &mut app, viewport, time, 0.05, Vec::new()).0;
            }
            let collapsed = app.view.color_dock.last_rect;
            let rest_xs = swatch_centers_x(&shapes, collapsed);
            assert!(
                !rest_xs.is_empty(),
                "{pos:?}: collapsed dock must paint color swatches"
            );
            let rest_x = rest_xs[0];
            let toggle = dock_preset_toggle_btn_pos(collapsed, pos == ToolbarPosition::Right);

            // Expand via hover at 60 fps, then collapse by leaving the dock.
            let mut frames = 0;
            for (pointer, steps) in [(toggle, 24), (egui::pos2(640.0, 420.0), 24)] {
                for _ in 0..steps {
                    time += 0.016;
                    shapes = step_editor_frame(
                        &ctx,
                        &mut app,
                        viewport,
                        time,
                        0.016,
                        vec![egui::Event::PointerMoved(pointer)],
                    )
                    .0;
                    frames += 1;
                    let dock = app.view.color_dock.last_rect;
                    assert_eq!(
                        dock.min.x.fract(),
                        0.0,
                        "{pos:?} frame {frames}: dock edge must stay pixel-aligned, got {dock:?}"
                    );
                    assert_eq!(
                        dock.width().fract(),
                        0.0,
                        "{pos:?} frame {frames}: animated dock width must be whole pixels, got {dock:?}"
                    );
                    let painted = find_rounded_frame_in_shapes(
                        &shapes,
                        t.panel_bg,
                        COLOR_DOCK_CORNER_RADIUS,
                        Vec2::new(40.0, 200.0),
                        Vec2::new(200.0, 700.0),
                    )
                    .expect("painted dock frame");
                    assert!(
                        (painted.left() - dock.left()).abs() < 0.01
                            && (painted.right() - dock.right()).abs() < 0.01,
                        "{pos:?} frame {frames}: painted frame {painted:?} must match dock area {dock:?}"
                    );
                    for x in swatch_centers_x(&shapes, dock) {
                        if (x - rest_x).abs() < 20.0 {
                            assert!(
                                (x - rest_x).abs() < 0.01,
                                "{pos:?} frame {frames}: color column shook from x={rest_x} to x={x}"
                            );
                        }
                    }
                }
            }
            assert!(
                (app.view.color_dock.last_rect.width() - collapsed.width()).abs() < 0.5,
                "{pos:?}: dock must collapse back after leaving"
            );
        }
    }

    fn click_editor_point(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        viewport: Vec2,
        time: &mut f64,
        dt: f32,
        pos: egui::Pos2,
    ) {
        *time += f64::from(dt);
        let _ = step_editor_frame(
            ctx,
            app,
            viewport,
            *time,
            dt,
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        *time += f64::from(dt);
        let _ = step_editor_frame(
            ctx,
            app,
            viewport,
            *time,
            dt,
            vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
    }

    fn dock_swatch_centers_x(shapes: &[egui::epaint::ClippedShape], dock: egui::Rect) -> Vec<f32> {
        fn visit(shape: &egui::Shape, dock: egui::Rect, out: &mut Vec<f32>) {
            if let Some((center, radius, _)) = dock_swatch_disc(shape) {
                if dock.contains(center) && (6.0..=9.0).contains(&radius) {
                    out.push(center.x);
                }
                return;
            }
            if let egui::Shape::Vec(items) = shape {
                items.iter().for_each(|s| visit(s, dock, out));
            }
        }
        let mut out = Vec::new();
        for c in shapes {
            visit(&c.shape, dock, &mut out);
        }
        out
    }

    fn assert_corner_dock_case(
        label: &str,
        toolbar_pos: ToolbarPosition,
        target_pos: egui::Pos2,
        expect_on_left: bool,
        via_pointer: bool,
        dt: f32,
    ) {
        let viewport = Vec2::new(1280.0, 800.0);
        let mut app = PaperCraftApp::default();
        let t = Tokens::for_prefs(&app.session.prefs);
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
        app.view.pages_sidebar_open = false;
        app.view.inspector_open = false;
        crate::apply_toolbar_position(&mut app, toolbar_pos);
        app.view.color_dock.custom_pos = Some(target_pos);
        let ctx = egui::Context::default();
        let mut time = 0.0_f64;
        for _ in 0..10 {
            time += 0.05;
            let _ = step_editor_frame(&ctx, &mut app, viewport, time, 0.05, Vec::new());
        }
        assert_eq!(
            app.view.color_dock.presets_on_left, expect_on_left,
            "{label} dt={dt}: unexpected presets side"
        );
        let collapsed = app.view.color_dock.last_rect;
        let rest_anchor_x = if expect_on_left {
            collapsed.right()
        } else {
            collapsed.left()
        };
        let rest_y = collapsed.top();
        time += 0.05;
        let rest_shapes = step_editor_frame(&ctx, &mut app, viewport, time, 0.05, Vec::new()).0;
        let rest_swatch_x = dock_swatch_centers_x(&rest_shapes, collapsed)[0];

        // Pin presets open so the dock sits fully expanded in the corner.
        if via_pointer {
            let toggle = dock_preset_toggle_btn_pos(collapsed, expect_on_left);
            click_editor_point(&ctx, &mut app, viewport, &mut time, 0.016, toggle);
        } else {
            app.session
                .execute("theme.set", &json!({ "dock_presets_pinned": true }))
                .expect("pin presets");
        }
        for _ in 0..20 {
            time += 0.02;
            let _ = step_editor_frame(&ctx, &mut app, viewport, time, 0.02, Vec::new());
        }
        let expanded = app.view.color_dock.last_rect;
        assert!(
            expanded.width() >= 104.0,
            "{label} dt={dt}: presets failed to expand, got {expanded:?}"
        );

        // Unpin near the toggle's outer edge (keeping the pointer there when clickable),
        // then step the closing animation.
        let unpin_pos = dock_preset_toggle_btn_pos(expanded, expect_on_left)
            + egui::vec2(if expect_on_left { 10.0 } else { -10.0 }, 0.0);
        if via_pointer {
            click_editor_point(&ctx, &mut app, viewport, &mut time, dt, unpin_pos);
        } else {
            app.session
                .execute("theme.set", &json!({ "dock_presets_pinned": false }))
                .expect("unpin presets");
        }
        assert!(
            !app.session.prefs.dock_presets_pinned,
            "{label} dt={dt}: toggle did not unpin"
        );
        let anchor = CornerDockAnchor {
            label,
            viewport,
            expect_on_left,
            via_pointer,
            dt,
            unpin_pos,
            rest_anchor_x,
            rest_y,
            rest_swatch_x,
            collapsed,
            panel_bg: t.panel_bg,
        };
        assert_corner_dock_close_animation(&ctx, &mut app, &mut time, &anchor);
    }

    struct CornerDockAnchor<'a> {
        label: &'a str,
        viewport: Vec2,
        expect_on_left: bool,
        via_pointer: bool,
        dt: f32,
        unpin_pos: egui::Pos2,
        rest_anchor_x: f32,
        rest_y: f32,
        rest_swatch_x: f32,
        collapsed: egui::Rect,
        panel_bg: Color32,
    }

    fn assert_corner_dock_close_animation(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        time: &mut f64,
        a: &CornerDockAnchor<'_>,
    ) {
        for frame in 1..=30 {
            *time += f64::from(a.dt);
            let events = if a.via_pointer {
                vec![egui::Event::PointerMoved(a.unpin_pos)]
            } else {
                Vec::new()
            };
            let shapes = step_editor_frame(ctx, app, a.viewport, *time, a.dt, events).0;
            let dock = app.view.color_dock.last_rect;
            let anchor_x = if a.expect_on_left {
                dock.right()
            } else {
                dock.left()
            };
            assert!(
                (anchor_x - a.rest_anchor_x).abs() < 0.01,
                "{} dt={} frame {frame}: anchored edge jittered from {} to {anchor_x} (dock={dock:?})",
                a.label,
                a.dt,
                a.rest_anchor_x
            );
            assert!(
                (dock.top() - a.rest_y).abs() < 0.01,
                "{} dt={} frame {frame}: top edge jittered from {} to {} (dock={dock:?})",
                a.label,
                a.dt,
                a.rest_y,
                dock.top()
            );
            assert!(
                !app.view.color_dock.presets_hover_open,
                "{} dt={} frame {frame}: presets reopened via hover while closing",
                a.label, a.dt
            );
            let painted = find_rounded_frame_in_shapes(
                &shapes,
                a.panel_bg,
                COLOR_DOCK_CORNER_RADIUS,
                Vec2::new(40.0, 200.0),
                Vec2::new(200.0, 700.0),
            )
            .expect("painted dock frame");
            assert!(
                (painted.left() - dock.left()).abs() < 0.01
                    && (painted.right() - dock.right()).abs() < 0.01,
                "{} dt={} frame {frame}: painted frame {painted:?} != dock {dock:?}",
                a.label,
                a.dt
            );
            for x in dock_swatch_centers_x(&shapes, dock) {
                if (x - a.rest_swatch_x).abs() < 20.0 {
                    assert!(
                        (x - a.rest_swatch_x).abs() < 0.01,
                        "{} dt={} frame {frame}: color column jittered from {} to {x}",
                        a.label,
                        a.dt,
                        a.rest_swatch_x
                    );
                }
            }
            assert!(
                dock.left() >= 4.0 && dock.right() <= a.viewport.x - 4.0,
                "{} dt={} frame {frame}: dock escaped viewport horizontal margin: {dock:?}",
                a.label,
                a.dt
            );
        }
        assert!(
            (app.view.color_dock.last_rect.width() - a.collapsed.width()).abs() < 0.5,
            "{} dt={}: dock failed to stay collapsed: {:?}",
            a.label,
            a.dt,
            app.view.color_dock.last_rect
        );

        // Also verify closing the dock itself (switching to Eraser) in the corner does not shift.
        app.session.active_tool = ToolKind::Eraser;
        for frame in 1..=20 {
            *time += f64::from(a.dt);
            let _ = step_editor_frame(ctx, app, a.viewport, *time, a.dt, Vec::new());
            let dock = app.view.color_dock.last_rect;
            if dock.is_positive() {
                assert!(
                    (dock.left() - a.collapsed.left()).abs() < 0.01
                        && (dock.right() - a.collapsed.right()).abs() < 0.01
                        && (dock.top() - a.collapsed.top()).abs() < 0.01,
                    "{} dt={} close frame {frame}: dock shifted from {:?} to {dock:?}",
                    a.label,
                    a.dt,
                    a.collapsed
                );
            }
        }
    }

    #[test]
    fn floating_dock_in_corners_does_not_jitter_or_reopen_when_closing() {
        let corners = [
            (
                "top_left",
                ToolbarPosition::Top,
                egui::pos2(0.0, 0.0),
                false,
                true,
            ),
            (
                "top_right",
                ToolbarPosition::Top,
                egui::pos2(1280.0, 0.0),
                true,
                true,
            ),
            (
                "bottom_left",
                ToolbarPosition::Top,
                egui::pos2(0.0, 800.0),
                false,
                true,
            ),
            (
                "bottom_right",
                ToolbarPosition::Top,
                egui::pos2(1280.0, 800.0),
                true,
                false,
            ),
            (
                "bottom_bar_right",
                ToolbarPosition::Bottom,
                egui::pos2(1280.0, 800.0),
                true,
                false,
            ),
        ];

        for (label, toolbar_pos, target_pos, expect_on_left, via_pointer) in corners {
            for dt in [0.016_f32, 0.033_f32] {
                assert_corner_dock_case(
                    label,
                    toolbar_pos,
                    target_pos,
                    expect_on_left,
                    via_pointer,
                    dt,
                );
            }
        }
    }

    #[test]
    fn floating_color_dock_respects_full_width_limit_when_center_tray_varies_and_wraps() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
        app.view.pages_sidebar_open = false;
        app.view.inspector_open = false;
        crate::apply_toolbar_position(&mut app, ToolbarPosition::Top);

        let mut time = 0.0_f64;
        let run_settled = |ctx: &egui::Context,
                           app: &mut PaperCraftApp,
                           viewport: Vec2,
                           time: &mut f64|
         -> Vec<egui::epaint::ClippedShape> {
            let mut shapes = Vec::new();
            for _ in 0..8 {
                *time += 0.06;
                shapes = step_editor_frame(ctx, app, viewport, *time, 0.06, Vec::new()).0;
            }
            shapes
        };

        let drag_dock_in = |ctx: &egui::Context,
                            app: &mut PaperCraftApp,
                            viewport: Vec2,
                            time: &mut f64,
                            start_grip: egui::Pos2,
                            target_grip: egui::Pos2| {
            *time += 0.03;
            let _ = step_editor_frame(
                ctx,
                app,
                viewport,
                *time,
                0.03,
                vec![
                    egui::Event::PointerMoved(start_grip),
                    egui::Event::PointerButton {
                        pos: start_grip,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
            *time += 0.03;
            let _ = step_editor_frame(
                ctx,
                app,
                viewport,
                *time,
                0.03,
                vec![egui::Event::PointerMoved(target_grip)],
            );
            *time += 0.03;
            let _ = step_editor_frame(
                ctx,
                app,
                viewport,
                *time,
                0.03,
                vec![
                    egui::Event::PointerMoved(target_grip),
                    egui::Event::PointerButton {
                        pos: target_grip,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
            for _ in 0..16 {
                *time += 0.03;
                let _ = step_editor_frame(ctx, app, viewport, *time, 0.03, Vec::new());
            }
        };

        let ctx = egui::Context::default();
        let wide_viewport = Vec2::new(1280.0, 800.0);
        let t = Tokens::for_prefs(&app.session.prefs);

        // 1. In Pen mode, the center tray is narrow and centered, leaving empty space on the left.
        // Dragging the left-aligned dock straight up into that empty space still stops below
        // the center tray's bottom edge across the entire workspace width.
        let pen_shapes = run_settled(&ctx, &mut app, wide_viewport, &mut time);
        let pen_tray = find_rounded_frame_in_shapes(
            &pen_shapes,
            t.panel_bg,
            CONTEXT_TRAY_CORNER_RADIUS,
            Vec2::new(80.0, 30.0),
            Vec2::new(1200.0, 320.0),
        )
        .expect("narrow pen center tray");
        let start_dock = app.view.color_dock.last_rect;
        assert!(
            start_dock.right() < pen_tray.left(),
            "dock {start_dock:?} should be laterally outside narrow pen tray {pen_tray:?}"
        );
        let start_grip = egui::pos2(
            start_dock.center().x,
            start_dock.top() + COLOR_DOCK_INNER_MARGIN_Y + COLOR_DOCK_GRIP_SIZE.y * 0.5,
        );
        drag_dock_in(
            &ctx,
            &mut app,
            wide_viewport,
            &mut time,
            start_grip,
            egui::pos2(start_grip.x, 4.0),
        );
        let pen_top_dock = app.view.color_dock.last_rect;
        assert!(
            pen_top_dock.top() >= pen_tray.bottom() + 7.5,
            "full-width ceiling must block climbing above narrow tray bottom: dock={pen_top_dock:?}, tray={pen_tray:?}"
        );

        // 2. Switching to Shape mode widens the center tray dramatically; because the limit spanned
        // the entire width, the dock stays completely clear of the wide Shape tray.
        app.view.shape_insert_mode = true;
        let shape_shapes = run_settled(&ctx, &mut app, wide_viewport, &mut time);
        let shape_tray = find_rounded_frame_in_shapes(
            &shape_shapes,
            t.panel_bg,
            CONTEXT_TRAY_CORNER_RADIUS,
            Vec2::new(80.0, 30.0),
            Vec2::new(1240.0, 320.0),
        )
        .expect("wide shape center tray");
        assert!(
            shape_tray.width() > pen_tray.width() + 150.0,
            "shape tray {shape_tray:?} should be much wider than pen tray {pen_tray:?}"
        );
        let wide_shape_dock = app.view.color_dock.last_rect;
        assert!(
            !wide_shape_dock.intersects(shape_tray)
                && wide_shape_dock.top() >= shape_tray.bottom() + 7.5,
            "dock {wide_shape_dock:?} must stay cleanly below wider shape tray {shape_tray:?}"
        );

        // 3. Shrinking viewport height & width forces the wide Shape tray to wrap onto multiple
        // taller rows AND triggers color dock height clamping/ScrollArea; the dock shifts down
        // below the wrapped tray and never gets pushed up into it by Area constraints.
        let tight_viewport = Vec2::new(720.0, 480.0);
        let tight_shapes = run_settled(&ctx, &mut app, tight_viewport, &mut time);
        let wrapped_tray = find_rounded_frame_in_shapes(
            &tight_shapes,
            t.panel_bg,
            CONTEXT_TRAY_CORNER_RADIUS,
            Vec2::new(80.0, 50.0),
            Vec2::new(700.0, 320.0),
        )
        .expect("wrapped shape center tray");
        assert!(
            wrapped_tray.height() > shape_tray.height() + 20.0,
            "narrow viewport should wrap shape tray taller: wrapped={wrapped_tray:?}, wide={shape_tray:?}"
        );
        let tight_dock = app.view.color_dock.last_rect;
        assert!(
            !tight_dock.intersects(wrapped_tray) && tight_dock.top() >= wrapped_tray.bottom() + 7.5,
            "dock {tight_dock:?} must never overlap or be pushed under wrapped tray {wrapped_tray:?}"
        );

        // 4. Dragging horizontally across the canvas at the top limit with pinned presets keeps
        // the dock safely below the wrapped tray everywhere along the X axis, and still movable down.
        let _ = app
            .session
            .execute("theme.set", &json!({ "dock_presets_pinned": true }));
        let _ = run_settled(&ctx, &mut app, tight_viewport, &mut time);
        let pinned_dock = app.view.color_dock.last_rect;
        assert!(
            !pinned_dock.intersects(wrapped_tray)
                && pinned_dock.top() >= wrapped_tray.bottom() + 7.5,
            "pinned expanded dock {pinned_dock:?} must stay clear of tray {wrapped_tray:?}"
        );
        let pinned_grip = egui::pos2(
            pinned_dock.center().x,
            pinned_dock.top() + COLOR_DOCK_INNER_MARGIN_Y + COLOR_DOCK_GRIP_SIZE.y * 0.5,
        );
        drag_dock_in(
            &ctx,
            &mut app,
            tight_viewport,
            &mut time,
            pinned_grip,
            egui::pos2(tight_viewport.x * 0.6, 8.0),
        );
        let dragged_across = app.view.color_dock.last_rect;
        assert!(
            !dragged_across.intersects(wrapped_tray)
                && dragged_across.top() >= wrapped_tray.bottom() + 7.5,
            "dock {dragged_across:?} dragged across top must remain below {wrapped_tray:?}"
        );

        // 5. Bottom toolbar on a short viewport also keeps the tight dock strictly above the tray.
        app.view.shape_insert_mode = false;
        let _ = app
            .session
            .execute("theme.set", &json!({ "dock_presets_pinned": false }));
        app.view.color_dock.custom_pos = None;
        crate::apply_toolbar_position(&mut app, ToolbarPosition::Bottom);
        let bot_shapes = run_settled(&ctx, &mut app, tight_viewport, &mut time);
        let bot_tray = find_rounded_frame_in_shapes(
            &bot_shapes,
            t.panel_bg,
            CONTEXT_TRAY_CORNER_RADIUS,
            Vec2::new(80.0, 30.0),
            Vec2::new(700.0, 320.0),
        )
        .expect("bottom tray on short viewport");
        let bot_grip_dock = app.view.color_dock.last_rect;
        let bot_grip = egui::pos2(
            bot_grip_dock.center().x,
            bot_grip_dock.top() + COLOR_DOCK_INNER_MARGIN_Y + COLOR_DOCK_GRIP_SIZE.y * 0.5,
        );
        drag_dock_in(
            &ctx,
            &mut app,
            tight_viewport,
            &mut time,
            bot_grip,
            egui::pos2(bot_tray.center().x, tight_viewport.y - 4.0),
        );
        let bot_clamped = app.view.color_dock.last_rect;
        assert!(
            !bot_clamped.intersects(bot_tray) && bot_clamped.bottom() <= bot_tray.top() - 7.5,
            "bottom-mode tight dock {bot_clamped:?} must stay strictly above tray {bot_tray:?}"
        );
    }

    #[test]
    fn floating_dock_presets_reject_duplicates_and_shake_add_button() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
        app.session
            .execute("tool.select", &json!({ "tool": "BrushPen" }))
            .unwrap();
        app.session
            .execute(
                "pen.setSettings",
                &json!({
                    "kind": "BrushPen",
                    "color_hex": "#DC2626",
                    "size": 9.5,
                }),
            )
            .unwrap();

        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 800.0);
        let mut time = 0.0_f64;
        let _ = step_toolbar_frames(&ctx, &mut app, &mut time, 5);
        pin_dock_presets_via_button(&ctx, &mut app, &mut time, false);

        // 1. Saving the initial preset succeeds.
        let dock_0 = app.view.color_dock.last_rect;
        let add_pos_0 = egui::pos2(
            dock_preset_col_x(dock_0),
            dock_body_top_y(dock_0) + PRESET_DOCK_ADD_BTN_SIZE * 0.5,
        );
        click_toolbar_pos(&ctx, &mut app, &mut time, add_pos_0);
        assert_eq!(app.session.prefs.custom_presets.len(), 1);
        assert!(app.view.color_dock.preset_add_shake.is_none());

        // 2. Immediately clicking '+' again with identical settings must NOT duplicate it,
        // and must shake the '+' button smoothly before settling back cleanly.
        let dock_1 = app.view.color_dock.last_rect;
        let del_center = dock_delete_btn_pos(dock_1);
        let add_pos_1 = egui::pos2(
            dock_preset_col_x(dock_1),
            del_center.y - COLOR_DOCK_PALETTE_BTN_SIZE * 0.5 - 4.0 - PRESET_DOCK_ADD_BTN_SIZE * 0.5,
        );
        let find_shaking_add_center =
            |shapes: &[egui::epaint::ClippedShape]| -> Option<(f32, Color32)> {
                fn visit(shape: &egui::Shape, center_y: f32, col_x: f32) -> Option<(f32, Color32)> {
                    match shape {
                        egui::Shape::Rect(rs)
                            if (rs.rect.width() - PRESET_DOCK_ADD_BTN_SIZE).abs() < 0.6
                                && (rs.rect.height() - PRESET_DOCK_ADD_BTN_SIZE).abs() < 0.6
                                && (rs.rect.center().y - center_y).abs() < 2.0
                                && (rs.rect.center().x - col_x).abs() <= 10.0 =>
                        {
                            Some((rs.rect.center().x, rs.stroke.color))
                        }
                        egui::Shape::Vec(items) => {
                            items.iter().find_map(|s| visit(s, center_y, col_x))
                        }
                        _ => None,
                    }
                }
                shapes
                    .iter()
                    .find_map(|c| visit(&c.shape, add_pos_1.y, add_pos_1.x))
            };
        let shapes_before = step_toolbar_frames(&ctx, &mut app, &mut time, 2);
        let (rest_cx, _) = find_shaking_add_center(&shapes_before)
            .unwrap_or_else(|| panic!("add button rect at {add_pos_1:?}"));
        assert!((rest_cx - add_pos_1.x).abs() < 0.05);

        // Click '+' cleanly using fast frames so we capture the shake animation mid-flight.
        time += 0.016;
        let _ = step_editor_frame(
            &ctx,
            &mut app,
            viewport,
            time,
            0.016,
            vec![
                egui::Event::PointerMoved(add_pos_1),
                egui::Event::PointerButton {
                    pos: add_pos_1,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        time += 0.016;
        let _ = step_editor_frame(
            &ctx,
            &mut app,
            viewport,
            time,
            0.016,
            vec![
                egui::Event::PointerMoved(add_pos_1),
                egui::Event::PointerButton {
                    pos: add_pos_1,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );

        assert_eq!(
            app.session.prefs.custom_presets.len(),
            1,
            "clicking '+' on duplicate preset settings must not add a duplicate"
        );
        assert!(
            app.view.color_dock.preset_add_shake.is_some(),
            "duplicate click must trigger shake feedback on '+' button"
        );

        let t = Tokens::for_prefs(&app.session.prefs);
        let mut min_x = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut saw_tint = false;

        for _ in 0..18 {
            time += 0.016;
            let shapes = step_editor_frame(&ctx, &mut app, viewport, time, 0.016, Vec::new()).0;
            if let Some((cx, stroke_c)) = find_shaking_add_center(&shapes) {
                min_x = min_x.min(cx);
                max_x = max_x.max(cx);
                if stroke_c != Color32::TRANSPARENT && stroke_c != t.text_muted.gamma_multiply(0.42)
                {
                    saw_tint = true;
                }
            }
            assert_eq!(
                app.view.color_dock.last_rect, dock_1,
                "button shake must not shift the dock container itself"
            );
        }
        assert!(
            min_x < add_pos_1.x - 1.5 && max_x > add_pos_1.x + 1.5,
            "add button must visibly oscillate left and right of center ({}): min={min_x}, max={max_x}",
            add_pos_1.x
        );
        assert!(
            saw_tint,
            "shake feedback should briefly tint the add button stroke"
        );

        // Let shake settle completely and verify it returns cleanly to center.
        let settled_shapes = step_toolbar_frames(&ctx, &mut app, &mut time, 10);
        assert!(app.view.color_dock.preset_add_shake.is_none());
        let (settled_cx, settled_stroke) =
            find_shaking_add_center(&settled_shapes).expect("settled add button");
        assert!(
            (settled_cx - add_pos_1.x).abs() < 0.05,
            "add button must settle back cleanly at {}, got {settled_cx}",
            add_pos_1.x
        );
        assert_ne!(settled_stroke, t.danger_border);

        // 3. Switching color lets the user save a second distinct preset.
        app.session
            .execute(
                "pen.setSettings",
                &json!({ "kind": "BrushPen", "color_hex": "#2563EB" }),
            )
            .unwrap();
        let _ = step_toolbar_frames(&ctx, &mut app, &mut time, 2);
        click_toolbar_pos(&ctx, &mut app, &mut time, add_pos_1);
        assert_eq!(app.session.prefs.custom_presets.len(), 2);

        // 4. Switching back to the exact first preset config still blocks creating a duplicate.
        app.session
            .execute(
                "pen.setSettings",
                &json!({
                    "kind": "BrushPen",
                    "color_hex": "#DC2626",
                    "size": 9.5,
                }),
            )
            .unwrap();
        let _ = step_toolbar_frames(&ctx, &mut app, &mut time, 2);
        click_toolbar_pos(&ctx, &mut app, &mut time, add_pos_1);
        assert_eq!(
            app.session.prefs.custom_presets.len(),
            2,
            "manually matching an earlier preset must still block duplicate save"
        );
    }

    #[test]
    fn floating_dock_smoothly_swaps_colors_and_presets_between_left_and_right_sides() {
        fn mean_swatch_x(shapes: &[egui::epaint::ClippedShape], dock: egui::Rect) -> Option<f32> {
            fn visit(shape: &egui::Shape, dock: egui::Rect, out: &mut Vec<f32>) {
                if let Some((center, radius, _)) = dock_swatch_disc(shape) {
                    if dock.contains(center) && (6.0..=9.0).contains(&radius) {
                        out.push(center.x);
                    }
                    return;
                }
                if let egui::Shape::Vec(items) = shape {
                    items.iter().for_each(|s| visit(s, dock, out));
                }
            }
            let mut xs = Vec::new();
            for clipped in shapes {
                visit(&clipped.shape, dock, &mut xs);
            }
            (!xs.is_empty()).then(|| xs.iter().sum::<f32>() / xs.len() as f32)
        }

        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
        app.view.pages_sidebar_open = false;
        app.view.inspector_open = false;
        crate::apply_toolbar_position(&mut app, ToolbarPosition::Top);
        app.session
            .execute("theme.set", &json!({ "dock_presets_pinned": true }))
            .unwrap();
        let mut ps = papercraft_doc::PenSettings::fountain_pen();
        ps.size = 4.5;
        app.session
            .execute(
                "preset.save",
                &json!({ "name": "FP · 4.5 pt", "settings": ps, "include_color": true }),
            )
            .unwrap();

        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 800.0);
        let mut time = 0.0_f64;
        let mut shapes = Vec::new();
        for _ in 0..8 {
            time += 0.05;
            shapes = step_editor_frame(&ctx, &mut app, viewport, time, 0.05, Vec::new()).0;
        }

        // Initially on the left side: Colors on left, Presets on right.
        let left_dock = app.view.color_dock.last_rect;
        assert!(!app.view.color_dock.presets_on_left);
        let left_colors_x = mean_swatch_x(&shapes, left_dock).expect("left colors");
        let left_preset_x = find_text_inside_rect(&shapes, left_dock, "4.5 pt")
            .expect("left preset label")
            .x;
        assert!(
            left_colors_x < left_preset_x,
            "left-side dock must place colors ({left_colors_x}) left of presets ({left_preset_x})"
        );

        // Move expanded dock to the right half -> flips smoothly across multiple frames.
        app.view.color_dock.custom_pos = Some(egui::pos2(1080.0, left_dock.top()));
        let mut saw_right_mid_swap = false;
        for _ in 0..20 {
            time += 0.04;
            shapes = step_editor_frame(&ctx, &mut app, viewport, time, 0.04, Vec::new()).0;
            let p = app.view.color_dock.presets_side_progress;
            if p > 0.0 && p < 1.0 {
                saw_right_mid_swap = true;
            }
        }
        assert!(app.view.color_dock.presets_on_left);
        assert!(
            saw_right_mid_swap,
            "moving expanded dock to the right half must animate the column swap smoothly"
        );
        let right_dock = app.view.color_dock.last_rect;
        let right_colors_x = mean_swatch_x(&shapes, right_dock).expect("right colors");
        let right_preset_x = find_text_inside_rect(&shapes, right_dock, "4.5 pt")
            .expect("right preset label")
            .x;
        assert!(
            right_preset_x < right_colors_x,
            "right-side dock must mirror presets ({right_preset_x}) left of colors ({right_colors_x})"
        );

        // Move expanded dock back to the left half -> smoothly swaps back so presets are not on the left.
        app.view.color_dock.custom_pos = Some(egui::pos2(80.0, right_dock.top()));
        let mut saw_left_mid_swap = false;
        for _ in 0..20 {
            time += 0.04;
            shapes = step_editor_frame(&ctx, &mut app, viewport, time, 0.04, Vec::new()).0;
            let p = app.view.color_dock.presets_side_progress;
            if p > 0.0 && p < 1.0 {
                saw_left_mid_swap = true;
            }
        }
        assert!(!app.view.color_dock.presets_on_left);
        assert!(
            saw_left_mid_swap,
            "moving expanded dock back to the left half must animate the column swap smoothly"
        );
        let back_left_dock = app.view.color_dock.last_rect;
        let back_colors_x = mean_swatch_x(&shapes, back_left_dock).expect("back-left colors");
        let back_preset_x = find_text_inside_rect(&shapes, back_left_dock, "4.5 pt")
            .expect("back-left preset label")
            .x;
        assert!(
            back_colors_x < back_preset_x,
            "moving dock back to left side must place colors ({back_colors_x}) left of presets ({back_preset_x})"
        );
    }

    fn find_sticker_label_pos(
        shapes: &[egui::epaint::ClippedShape],
        label: &str,
    ) -> Option<egui::Pos2> {
        fn visit(shape: &egui::Shape, label: &str) -> Option<egui::Pos2> {
            match shape {
                egui::Shape::Text(t) if t.galley.text() == label => {
                    Some(t.pos + t.galley.size() * 0.5)
                }
                egui::Shape::Vec(v) => v.iter().find_map(|s| visit(s, label)),
                _ => None,
            }
        }
        shapes.iter().find_map(|c| visit(&c.shape, label))
    }

    fn click_sticker_ui_point(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        viewport: Vec2,
        time: &mut f64,
        pos: egui::Pos2,
    ) -> Vec<egui::epaint::ClippedShape> {
        let mut shapes = Vec::new();
        for pressed in [true, false] {
            *time += 0.04;
            shapes = step_editor_frame(
                ctx,
                app,
                viewport,
                *time,
                0.04,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            )
            .0;
        }
        shapes
    }

    #[test]
    fn sticker_popover_search_and_names_toggle_work() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 800.0);
        let mut time = 0.0_f64;
        app.view.elements_popover_open = true;

        let mut shapes = Vec::new();
        for _ in 0..3 {
            time += 0.05;
            shapes = step_editor_frame(&ctx, &mut app, viewport, time, 0.05, Vec::new()).0;
        }
        assert!(app.session.prefs.show_sticker_names);
        assert!(find_sticker_label_pos(&shapes, "Reminder").is_some());

        app.view.sticker_search = "cat".to_string();
        time += 0.05;
        shapes = step_editor_frame(&ctx, &mut app, viewport, time, 0.05, Vec::new()).0;
        assert!(find_sticker_label_pos(&shapes, "Study Cat").is_some());
        assert!(find_sticker_label_pos(&shapes, "Reminder").is_none());
        app.view.sticker_search.clear();
        time += 0.05;
        shapes = step_editor_frame(&ctx, &mut app, viewport, time, 0.05, Vec::new()).0;

        let names_btn = find_sticker_label_pos(&shapes, "Names").expect("Names toggle button");
        let _ = click_sticker_ui_point(&ctx, &mut app, viewport, &mut time, names_btn);
        time += 0.05;
        shapes = step_editor_frame(&ctx, &mut app, viewport, time, 0.05, Vec::new()).0;
        assert!(!app.session.prefs.show_sticker_names);
        assert!(find_sticker_label_pos(&shapes, "Reminder").is_none());
    }

    #[test]
    fn sticker_popover_inline_sticker_and_collection_rename_work() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        app.session
            .execute(
                "shape.insert",
                &json!({ "kind": "Rectangle", "x1": 40.0, "y1": 40.0, "x2": 120.0, "y2": 100.0 }),
            )
            .unwrap();
        let saved = app
            .session
            .execute(
                "element.save",
                &json!({
                    "targets": [{ "kind": "shape", "index": 0 }],
                    "folder_path": "Study Icons",
                    "name": "Alpha Box"
                }),
            )
            .unwrap();
        let saved_id = saved["element"]["id"].as_str().unwrap().to_string();
        app.session
            .execute("element.setViewPrefs", &json!({ "show_names": false }))
            .unwrap();

        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 800.0);
        let mut time = 0.0_f64;
        app.view.elements_popover_open = true;
        app.view.stickers_tab = crate::StickersTab::Saved;

        let mut shapes = Vec::new();
        for _ in 0..3 {
            time += 0.05;
            shapes = step_editor_frame(&ctx, &mut app, viewport, time, 0.05, Vec::new()).0;
        }
        assert!(find_sticker_label_pos(&shapes, "Alpha Box").is_none());

        // Rename sticker even when Names toggle is inactive.
        app.view.sticker_rename_id = Some(saved_id);
        app.view.sticker_rename_draft = "Beta Tile".to_string();
        app.view.sticker_rename_focus_pending = true;
        time += 0.05;
        let _ = step_editor_frame(&ctx, &mut app, viewport, time, 0.05, Vec::new());
        time += 0.04;
        shapes = step_editor_frame(
            &ctx,
            &mut app,
            viewport,
            time,
            0.04,
            vec![egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        )
        .0;
        assert_eq!(app.session.prefs.saved_elements[0].name, "Beta Tile");
        assert!(app.view.sticker_rename_id.is_none());

        // Toggle Names ON and confirm "Beta Tile" renders.
        let names_btn = find_sticker_label_pos(&shapes, "Names").expect("Names button on Saved");
        let _ = click_sticker_ui_point(&ctx, &mut app, viewport, &mut time, names_btn);
        time += 0.05;
        shapes = step_editor_frame(&ctx, &mut app, viewport, time, 0.05, Vec::new()).0;
        assert!(app.session.prefs.show_sticker_names);
        assert!(find_sticker_label_pos(&shapes, "Beta Tile").is_some());

        // Search custom stickers by name.
        app.view.sticker_search = "beta".to_string();
        time += 0.05;
        shapes = step_editor_frame(&ctx, &mut app, viewport, time, 0.05, Vec::new()).0;
        assert!(find_sticker_label_pos(&shapes, "Beta Tile").is_some());
        app.view.sticker_search = "nomatch".to_string();
        time += 0.05;
        shapes = step_editor_frame(&ctx, &mut app, viewport, time, 0.05, Vec::new()).0;
        assert!(find_sticker_label_pos(&shapes, "Beta Tile").is_none());
        app.view.sticker_search.clear();

        // Inline rename collection header via Enter.
        app.view.sticker_folder_rename_target = Some("Study Icons".to_string());
        app.view.sticker_folder_rename_draft = "Geometry Pack".to_string();
        app.view.sticker_folder_rename_focus_pending = true;
        time += 0.05;
        let _ = step_editor_frame(&ctx, &mut app, viewport, time, 0.05, Vec::new());
        time += 0.04;
        shapes = step_editor_frame(
            &ctx,
            &mut app,
            viewport,
            time,
            0.04,
            vec![egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        )
        .0;
        assert_eq!(
            app.session.prefs.saved_elements[0].folder_path.as_deref(),
            Some("Geometry Pack")
        );
        assert!(find_sticker_label_pos(&shapes, "Geometry Pack").is_some());
    }

    #[test]
    fn selection_tray_omits_ratio_lock_button_before_snap() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
        app.session
            .execute(
                "shape.insert",
                &json!({ "kind": "Rectangle", "x1": 120.0, "y1": 140.0, "x2": 260.0, "y2": 220.0 }),
            )
            .unwrap();
        crate::activate_select_tool(&mut app);
        app.view.selected_object = Some(crate::SelectedObject::Shape(0));
        app.view.selected_objects = vec![crate::SelectedObject::Shape(0)];
        assert!(!app.session.prefs.lock_proportions_on_resize);

        fn collect_square_tray_buttons(
            shape: &egui::Shape,
            tray_rect: egui::Rect,
            out: &mut Vec<egui::Rect>,
        ) {
            match shape {
                egui::Shape::Rect(rs)
                    if tray_rect.contains_rect(rs.rect.shrink(0.5))
                        && (30.0..=34.0).contains(&rs.rect.width())
                        && (30.0..=34.0).contains(&rs.rect.height()) =>
                {
                    out.push(rs.rect);
                }
                egui::Shape::Path(path) if path.closed => {
                    let r = path.visual_bounding_rect();
                    if tray_rect.contains_rect(r.shrink(0.5))
                        && (29.5..=34.5).contains(&r.width())
                        && (29.5..=34.5).contains(&r.height())
                    {
                        out.push(r);
                    }
                }
                egui::Shape::Vec(items) => {
                    for item in items {
                        collect_square_tray_buttons(item, tray_rect, out);
                    }
                }
                _ => {}
            }
        }
        let ctx = egui::Context::default();
        let t = Tokens::for_prefs(&app.session.prefs);
        let mut before_snap_pos = None;
        for frame in 0..3 {
            let (shapes, _) = step_editor_frame(
                &ctx,
                &mut app,
                Vec2::new(1280.0, 800.0),
                f64::from(frame) * 0.08 + 0.1,
                0.08,
                Vec::new(),
            );
            if let Some(r) = find_tray_frame_rect(&shapes, t.panel_bg, 90.0) {
                let boxes = collect_text_boxes_inside(&shapes, r);
                assert!(
                    boxes.iter().all(|(txt, _)| txt != "Ratio"),
                    "did not expect Ratio text label in selection tray"
                );
                if let Some((_, snap_rect)) = boxes.iter().find(|(txt, _)| txt == "Snap") {
                    let mut squares = Vec::new();
                    for clipped in &shapes {
                        collect_square_tray_buttons(&clipped.shape, r, &mut squares);
                    }
                    if let Some(btn_rect) = squares
                        .into_iter()
                        .filter(|sq| sq.right() < snap_rect.left())
                        .max_by(|a, b| a.center().x.total_cmp(&b.center().x))
                    {
                        before_snap_pos = Some(btn_rect.center());
                    }
                }
            }
        }

        if let Some(click_pos) = before_snap_pos {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        Vec2::new(1280.0, 800.0),
                    )),
                    time: Some(0.40),
                    predicted_dt: 0.04,
                    events: vec![
                        egui::Event::PointerMoved(click_pos),
                        egui::Event::PointerButton {
                            pos: click_pos,
                            button: egui::PointerButton::Primary,
                            pressed: true,
                            modifiers: egui::Modifiers::NONE,
                        },
                        egui::Event::PointerButton {
                            pos: click_pos,
                            button: egui::PointerButton::Primary,
                            pressed: false,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |ui| app.show_ui(ui),
            );
            out.drop_without_applying_deltas();
        }
        assert!(
            !app.session.prefs.lock_proportions_on_resize,
            "selection tray must no longer expose a ratio-lock toggle before Snap"
        );
    }

    #[test]
    fn vertical_toolbar_never_clips_bottom_settings_across_desktop_and_mobile() {
        let viewports = [
            Vec2::new(1920.0, 1080.0),
            Vec2::new(1440.0, 1000.0),
            Vec2::new(1280.0, 800.0),
            Vec2::new(640.0, 480.0),
            Vec2::new(390.0, 844.0),
            Vec2::new(360.0, 800.0),
            Vec2::new(800.0, 360.0),
        ];

        for pos in [ToolbarPosition::Left, ToolbarPosition::Right] {
            for viewport in viewports {
                let mut app = PaperCraftApp::default();
                crate::open_notebook_in_editor(&mut app, 0);
                app.view.motion.screen =
                    crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
                app.view.pages_sidebar_open = false;
                app.view.inspector_open = false;
                crate::apply_toolbar_position(&mut app, pos);

                let ctx = egui::Context::default();
                let mut toolbar_rect = egui::Rect::NOTHING;
                let mut time = 0.05_f64;

                for _ in 0..2 {
                    let out = ctx.run_ui(
                        egui::RawInput {
                            screen_rect: Some(egui::Rect::from_min_size(
                                egui::Pos2::ZERO,
                                viewport,
                            )),
                            time: Some(time),
                            predicted_dt: 0.04,
                            ..Default::default()
                        },
                        |ui| {
                            crate::theme::apply_light_visuals(ui.ctx());
                            toolbar_rect = show_inner(&mut app, ui);
                        },
                    );
                    assert!(
                        toolbar_rect.bottom() <= viewport.y + 0.5,
                        "vertical toolbar ({pos:?} at {viewport:?}) overflowed bottom: {toolbar_rect:?}"
                    );
                    for clipped in &out.shapes {
                        let bounds = clipped.shape.visual_bounding_rect();
                        let visible = bounds.intersect(clipped.clip_rect);
                        if visible.is_positive() {
                            assert!(
                                visible.bottom() <= viewport.y + 1.5,
                                "visible vertical toolbar shape clipped below viewport ({pos:?} at {viewport:?}): visible={visible:?}"
                            );
                        }
                        if bounds.is_positive() && clipped.clip_rect.bottom() >= viewport.y - 1.0 {
                            assert!(
                                bounds.bottom() <= viewport.y + 1.5,
                                "unclipped vertical toolbar shape overflowed viewport bottom ({pos:?} at {viewport:?}): shape={bounds:?}"
                            );
                        }
                    }
                    out.drop_without_applying_deltas();
                    time += 0.05;
                }

                let settings_x = match pos {
                    ToolbarPosition::Left => toolbar_rect.left() + 18.0,
                    ToolbarPosition::Right => toolbar_rect.right() - 18.0,
                    ToolbarPosition::Top | ToolbarPosition::Bottom => toolbar_rect.center().x,
                };
                let settings_y = toolbar_rect.bottom() - 8.0 - TOOLBAR_ROW_HEIGHT * 0.5;
                let click_pos = egui::pos2(settings_x, settings_y);
                assert!(
                    toolbar_rect.contains(click_pos),
                    "Settings click target {click_pos:?} outside toolbar {toolbar_rect:?} ({pos:?} at {viewport:?})"
                );

                for pressed in [true, false] {
                    let out = ctx.run_ui(
                        egui::RawInput {
                            screen_rect: Some(egui::Rect::from_min_size(
                                egui::Pos2::ZERO,
                                viewport,
                            )),
                            time: Some(time),
                            predicted_dt: 0.04,
                            events: vec![
                                egui::Event::PointerMoved(click_pos),
                                egui::Event::PointerButton {
                                    pos: click_pos,
                                    button: egui::PointerButton::Primary,
                                    pressed,
                                    modifiers: egui::Modifiers::NONE,
                                },
                            ],
                            ..Default::default()
                        },
                        |ui| {
                            crate::theme::apply_light_visuals(ui.ctx());
                            let _ = show_inner(&mut app, ui);
                        },
                    );
                    out.drop_without_applying_deltas();
                    time += 0.05;
                }

                assert!(
                    app.view.inspector_open,
                    "clicking bottom Settings edge button at {click_pos:?} should open Settings ({pos:?} at {viewport:?})"
                );
            }
        }
    }

    #[test]
    fn read_only_mode_exposes_laser_pointer_toolbar_color_dock_and_context_tray() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
        app.view.pages_sidebar_open = false;
        app.view.inspector_open = false;
        app.session
            .execute("editor.setReadOnly", &json!({ "enabled": true }))
            .unwrap();

        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 800.0);
        let mut time = 0.1_f64;

        for _ in 0..4 {
            time += 0.08;
            let _ = step_editor_frame(&ctx, &mut app, viewport, time, 0.08, Vec::new());
        }
        assert_eq!(active_primary_tool_idx(&app), None);
        assert!(color_dock_mode(&app).is_none());
        assert!(context_tray_mode(&app).is_none());
        assert!(!app.view.color_dock.last_rect.is_positive());

        apply_primary_tool_click(&mut app, 7);
        assert_eq!(app.session.active_tool, ToolKind::LaserPointer);
        assert_eq!(active_primary_tool_idx(&app), Some(7));
        assert!(matches!(
            color_dock_mode(&app),
            Some(ColorDockMode::LaserPointer)
        ));
        assert!(matches!(
            context_tray_mode(&app),
            Some(ContextTrayMode::LaserPointer)
        ));

        for _ in 0..4 {
            time += 0.08;
            let _ = step_editor_frame(&ctx, &mut app, viewport, time, 0.08, Vec::new());
        }
        assert!(
            app.view.color_dock.last_rect.is_positive(),
            "read-only laser pointer must show laser colors in floating color dock"
        );
        assert!(
            app.view.last_tray_rect.is_some_and(|r| r.is_positive()),
            "read-only laser pointer must show Trail/Dot context tray"
        );

        apply_primary_tool_click(&mut app, 7);
        assert_ne!(app.session.active_tool, ToolKind::LaserPointer);
        assert_eq!(active_primary_tool_idx(&app), None);
        assert!(color_dock_mode(&app).is_none());
        assert!(context_tray_mode(&app).is_none());
    }

    #[test]
    fn color_dock_exposes_and_recolors_selected_math_equation() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        let dark = Color::from_rgba8(15, 23, 42, 255);
        app.session
            .execute(
                "math.insert",
                &json!({
                    "latex": r"\alpha + \beta",
                    "color": dark,
                    "display_mode": true,
                    "center_x": 300.0,
                    "center_y": 240.0,
                }),
            )
            .expect("insert math");

        let _ = app
            .session
            .execute("tool.select", &json!({ "tool": "Select" }));
        app.view.selected_object = Some(crate::SelectedObject::Image(0));
        app.view.selected_objects = vec![crate::SelectedObject::Image(0)];

        assert!(matches!(
            color_dock_mode(&app),
            Some(ColorDockMode::Selection {
                color: Some(c),
                color_is_common: true,
                target: PaletteTarget::Ink,
                picker_kind: PenKind::FountainPen,
                shape_channels: None,
            }) if c.to_rgba8() == dark.to_rgba8()
        ));

        let green = Color::from_rgba8(22, 163, 74, 255);
        set_selected_color(&mut app, green);
        assert_eq!(
            app.session.doc.images[0]
                .math_equation()
                .unwrap()
                .color
                .to_rgba8(),
            green.to_rgba8()
        );
    }

    #[test]
    fn auto_hide_toolbar_smoothly_collapses_and_leaves_home_screen_visible() {
        let mut app = PaperCraftApp::default();
        app.session
            .execute("theme.set", &json!({ "toolbar_auto_hide": true }))
            .expect("enable auto-hide");
        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 800.0);
        let mut time = 0.0_f64;

        for _ in 0..3 {
            time += 0.08;
            let _ = step_editor_frame(&ctx, &mut app, viewport, time, 0.08, Vec::new());
        }
        assert!(
            !app.view
                .motion
                .toolbar_auto_hide
                .last_handle_rect
                .is_positive(),
            "Home screen must never show the editor auto-hide handle"
        );

        crate::open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
        app.view.pages_sidebar_open = false;
        app.view.inspector_open = false;
        app.session
            .execute("theme.set", &json!({ "toolbar_auto_hide": false }))
            .expect("disable auto-hide");
        for _ in 0..2 {
            time += 0.08;
            let _ = step_editor_frame(&ctx, &mut app, viewport, time, 0.08, Vec::new());
        }
        assert!((app.view.motion.toolbar_auto_hide.reveal - 1.0).abs() < 0.001);
        let full_h = app.view.motion.toolbar_auto_hide.last_toolbar_rect.height();
        assert!(full_h >= 36.0);

        app.session
            .execute("theme.set", &json!({ "toolbar_auto_hide": true }))
            .expect("re-enable auto-hide");
        time += 0.08;
        let _ = step_editor_frame(
            &ctx,
            &mut app,
            viewport,
            time,
            0.08,
            vec![egui::Event::PointerMoved(egui::pos2(640.0, 420.0))],
        );
        let mid_reveal = app.view.motion.toolbar_auto_hide.reveal;
        assert!(
            mid_reveal > 0.05 && mid_reveal < 0.95,
            "enabling auto-hide must collapse smoothly instead of snapping, got reveal={mid_reveal}"
        );
        assert!(
            app.view.motion.toolbar_auto_hide.last_toolbar_rect.height() < full_h,
            "sliding toolbar height should shrink progressively"
        );

        for _ in 0..6 {
            time += 0.08;
            let _ = step_editor_frame(
                &ctx,
                &mut app,
                viewport,
                time,
                0.08,
                vec![egui::Event::PointerMoved(egui::pos2(640.0, 420.0))],
            );
        }
        assert!(app.view.motion.toolbar_auto_hide.reveal <= 0.001);
        assert!(
            !app.view
                .motion
                .toolbar_auto_hide
                .last_toolbar_rect
                .is_positive()
        );
        assert!(
            app.view
                .motion
                .toolbar_auto_hide
                .last_handle_rect
                .is_positive()
        );
    }

    #[test]
    fn auto_hide_toolbar_reveals_smoothly_on_mouse_hover_across_all_edges_and_re_hides() {
        let viewport = Vec2::new(1280.0, 800.0);
        let canvas_center = egui::pos2(640.0, 400.0);

        for pos in [
            ToolbarPosition::Top,
            ToolbarPosition::Bottom,
            ToolbarPosition::Left,
            ToolbarPosition::Right,
        ] {
            let mut app = PaperCraftApp::default();
            crate::open_notebook_in_editor(&mut app, 0);
            app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
            app.view.pages_sidebar_open = false;
            app.view.inspector_open = false;
            crate::apply_toolbar_position(&mut app, pos);

            let ctx = egui::Context::default();
            let mut time = 0.1_f64;
            for _ in 0..2 {
                time += 0.08;
                let _ = step_editor_frame(&ctx, &mut app, viewport, time, 0.08, Vec::new());
            }

            app.session
                .execute("theme.set", &json!({ "toolbar_auto_hide": true }))
                .expect("enable auto-hide");
            for _ in 0..8 {
                time += 0.08;
                let _ = step_editor_frame(
                    &ctx,
                    &mut app,
                    viewport,
                    time,
                    0.08,
                    vec![egui::Event::PointerMoved(canvas_center)],
                );
            }
            assert!(
                app.view.motion.toolbar_auto_hide.reveal <= 0.001,
                "{pos:?}: toolbar should settle hidden"
            );
            let handle_rect = app.view.motion.toolbar_auto_hide.last_handle_rect;
            assert!(
                handle_rect.is_positive(),
                "{pos:?}: reveal handle must be visible"
            );

            let handle_center = handle_rect.center();
            for _ in 0..5 {
                time += 0.08;
                let _ = step_editor_frame(
                    &ctx,
                    &mut app,
                    viewport,
                    time,
                    0.08,
                    vec![egui::Event::PointerMoved(handle_center)],
                );
            }
            assert!(
                app.view.motion.toolbar_auto_hide.reveal >= 0.99,
                "{pos:?}: hovering handle/edge must reveal toolbar smoothly"
            );
            assert!(
                app.view
                    .motion
                    .toolbar_auto_hide
                    .last_toolbar_rect
                    .is_positive(),
                "{pos:?}: revealed toolbar must occupy screen rect"
            );

            for _ in 0..12 {
                time += 0.08;
                let _ = step_editor_frame(
                    &ctx,
                    &mut app,
                    viewport,
                    time,
                    0.08,
                    vec![egui::Event::PointerMoved(canvas_center)],
                );
            }
            assert!(
                app.view.motion.toolbar_auto_hide.reveal <= 0.001,
                "{pos:?}: toolbar should smoothly hide again after returning to canvas"
            );
        }
    }

    #[test]
    fn auto_hide_toolbar_reveals_on_stylus_hover_and_hides_after_hover_exit() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
        app.view.pages_sidebar_open = false;
        app.view.inspector_open = false;

        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 800.0);
        let mut time = 0.1_f64;
        for _ in 0..2 {
            time += 0.08;
            let _ = step_editor_frame(&ctx, &mut app, viewport, time, 0.08, Vec::new());
        }

        app.session
            .execute("theme.set", &json!({ "toolbar_auto_hide": true }))
            .expect("enable auto-hide");
        for _ in 0..8 {
            time += 0.08;
            let _ = step_editor_frame(&ctx, &mut app, viewport, time, 0.08, Vec::new());
        }
        assert!(app.view.motion.toolbar_auto_hide.reveal <= 0.001);
        let handle_center = app.view.motion.toolbar_auto_hide.last_handle_rect.center();

        for _ in 0..5 {
            time += 0.08;
            app.stylus.set_platform_contact_state(false, None, true);
            let mut raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, viewport)),
                time: Some(time),
                predicted_dt: 0.08,
                ..Default::default()
            };
            app.stylus.apply_platform_stylus_point_events(
                &mut raw,
                1.0,
                &[crate::stylus::PlatformStylusPointEvent::HoverMove {
                    x_px: handle_center.x,
                    y_px: handle_center.y,
                }],
            );
            let out = ctx.run_ui(raw, |ui| app.show_ui(ui));
            out.drop_without_applying_deltas();
        }
        assert!(app.stylus.last_pen_pos().is_some());
        assert!(
            app.view.motion.toolbar_auto_hide.reveal >= 0.99,
            "stylus hover over the edge handle must reveal toolbar"
        );

        for _ in 0..12 {
            time += 0.08;
            app.stylus.set_platform_contact_state(false, None, false);
            let mut raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, viewport)),
                time: Some(time),
                predicted_dt: 0.08,
                ..Default::default()
            };
            app.stylus.apply_platform_stylus_point_events(
                &mut raw,
                1.0,
                &[crate::stylus::PlatformStylusPointEvent::HoverExit],
            );
            let out = ctx.run_ui(raw, |ui| app.show_ui(ui));
            out.drop_without_applying_deltas();
        }
        assert!(
            app.view.motion.toolbar_auto_hide.reveal <= 0.001,
            "stylus hover exit must allow toolbar to hide smoothly"
        );
    }

    #[test]
    fn auto_hide_toolbar_click_handle_pins_open_without_canvas_stroke_and_canvas_click_dismisses() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
        app.view.pages_sidebar_open = false;
        app.view.inspector_open = false;

        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 800.0);
        let mut time = 0.1_f64;
        for _ in 0..2 {
            time += 0.08;
            let _ = step_editor_frame(&ctx, &mut app, viewport, time, 0.08, Vec::new());
        }

        app.session
            .execute("theme.set", &json!({ "toolbar_auto_hide": true }))
            .expect("enable auto-hide");
        for _ in 0..8 {
            time += 0.08;
            let _ = step_editor_frame(&ctx, &mut app, viewport, time, 0.08, Vec::new());
        }

        let strokes_before = app.session.doc.strokes.len();
        let handle_center = app.view.motion.toolbar_auto_hide.last_handle_rect.center();
        assert!(blocks_canvas_at(&app, handle_center));

        time += 0.08;
        let _ = step_editor_frame(
            &ctx,
            &mut app,
            viewport,
            time,
            0.08,
            vec![
                egui::Event::PointerMoved(handle_center),
                egui::Event::PointerButton {
                    pos: handle_center,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerButton {
                    pos: handle_center,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerGone,
            ],
        );
        assert!(app.view.motion.toolbar_auto_hide.pinned_by_click);
        assert_eq!(app.session.doc.strokes.len(), strokes_before);

        for _ in 0..6 {
            time += 0.08;
            let _ = step_editor_frame(
                &ctx,
                &mut app,
                viewport,
                time,
                0.08,
                vec![egui::Event::PointerGone],
            );
        }
        assert!(
            app.view.motion.toolbar_auto_hide.reveal >= 0.99,
            "clicking edge handle must open and pin toolbar even when pointer leaves (e.g. touch)"
        );

        let canvas_click = egui::pos2(640.0, 420.0);
        time += 0.08;
        let _ = step_editor_frame(
            &ctx,
            &mut app,
            viewport,
            time,
            0.08,
            vec![
                egui::Event::PointerMoved(canvas_click),
                egui::Event::PointerButton {
                    pos: canvas_click,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerButton {
                    pos: canvas_click,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        assert!(!app.view.motion.toolbar_auto_hide.pinned_by_click);

        for _ in 0..8 {
            time += 0.08;
            let _ = step_editor_frame(&ctx, &mut app, viewport, time, 0.08, Vec::new());
        }
        assert!(
            app.view.motion.toolbar_auto_hide.reveal <= 0.001,
            "clicking on the canvas should smoothly dismiss the pinned toolbar"
        );
    }

    #[test]
    fn auto_hide_toolbar_enabling_from_settings_stays_hidden_without_oscillating() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
        app.view.pages_sidebar_open = false;
        app.view.inspector_open = true;
        app.view.settings_tab = crate::SettingsTab::Appearance;

        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 860.0);
        let mut time = 0.1_f64;
        for _ in 0..3 {
            time += 0.08;
            let _ = step_editor_frame(&ctx, &mut app, viewport, time, 0.08, Vec::new());
        }
        let inspector_rect = app
            .view
            .last_inspector_rect
            .expect("settings drawer rect must be recorded");
        let stationary_settings_pos = inspector_rect.center();

        app.session
            .execute("theme.set", &json!({ "toolbar_auto_hide": true }))
            .expect("enable auto-hide");

        for _ in 0..8 {
            time += 0.08;
            let _ = step_editor_frame(
                &ctx,
                &mut app,
                viewport,
                time,
                0.08,
                vec![egui::Event::PointerMoved(stationary_settings_pos)],
            );
        }
        assert!(
            app.view.motion.toolbar_auto_hide.reveal <= 0.001,
            "toolbar must finish hiding while pointer rests in Settings"
        );

        for frame in 0..20 {
            time += 0.08;
            let _ = step_editor_frame(
                &ctx,
                &mut app,
                viewport,
                time,
                0.08,
                vec![egui::Event::PointerMoved(stationary_settings_pos)],
            );
            assert!(
                app.session.prefs.toolbar_auto_hide,
                "auto-hide preference must remain enabled on frame {frame}"
            );
            assert!(
                app.view.motion.toolbar_auto_hide.reveal <= 0.001,
                "toolbar must not oscillate back open on frame {frame} while hovering Settings (reveal={})",
                app.view.motion.toolbar_auto_hide.reveal
            );
        }
    }

    #[test]
    fn auto_hide_toolbar_right_edge_ignores_hover_inside_open_settings_drawer() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
        app.view.pages_sidebar_open = false;
        app.view.inspector_open = true;
        app.view.last_side_drawer = crate::SideDrawerKind::Settings;
        app.view.settings_tab = crate::SettingsTab::Appearance;
        crate::apply_toolbar_position(&mut app, ToolbarPosition::Right);

        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 860.0);
        let mut time = 0.1_f64;
        for _ in 0..3 {
            time += 0.08;
            let _ = step_editor_frame(&ctx, &mut app, viewport, time, 0.08, Vec::new());
        }

        app.session
            .execute("theme.set", &json!({ "toolbar_auto_hide": true }))
            .expect("enable auto-hide");

        for _ in 0..8 {
            time += 0.08;
            let _ = step_editor_frame(&ctx, &mut app, viewport, time, 0.08, Vec::new());
        }
        assert!(app.view.motion.toolbar_auto_hide.reveal <= 0.001);

        let inspector_rect = app
            .view
            .last_inspector_rect
            .expect("settings drawer rect must be recorded");
        let inside_right_edge_of_settings =
            egui::pos2(inspector_rect.right() - 4.0, inspector_rect.center().y);

        for frame in 0..15 {
            time += 0.08;
            let _ = step_editor_frame(
                &ctx,
                &mut app,
                viewport,
                time,
                0.08,
                vec![egui::Event::PointerMoved(inside_right_edge_of_settings)],
            );
            assert!(
                app.view.motion.toolbar_auto_hide.reveal <= 0.001,
                "hovering inside the open Settings drawer near the right edge must not trigger toolbar reveal on frame {frame}"
            );
        }
    }

    #[test]
    fn auto_hide_editor_chrome_hides_tab_strip_together_with_toolbar_and_reveals_both() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
        app.view.pages_sidebar_open = true;
        app.view.inspector_open = false;

        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 800.0);
        let mut time = 0.1_f64;
        for _ in 0..3 {
            time += 0.08;
            let _ = step_editor_frame(&ctx, &mut app, viewport, time, 0.08, Vec::new());
        }
        let open_chrome_h = app.view.motion.toolbar_auto_hide.last_toolbar_rect.height();
        assert!(
            open_chrome_h >= crate::tab_strip::TAB_STRIP_HEIGHT + 36.0,
            "visible editor chrome should include both tab strip and toolbar, got {open_chrome_h}"
        );

        app.session
            .execute("theme.set", &json!({ "toolbar_auto_hide": true }))
            .expect("enable auto-hide");
        for _ in 0..10 {
            time += 0.08;
            let _ = step_editor_frame(
                &ctx,
                &mut app,
                viewport,
                time,
                0.08,
                vec![egui::Event::PointerMoved(egui::pos2(760.0, 420.0))],
            );
        }
        assert!(app.view.motion.toolbar_auto_hide.reveal <= 0.001);
        assert!(
            !app.view
                .motion
                .toolbar_auto_hide
                .last_toolbar_rect
                .is_positive()
        );
        let pages_top_when_hidden = app
            .view
            .last_pages_rect
            .expect("pages sidebar should remain visible")
            .top();
        assert!(
            pages_top_when_hidden <= 1.0,
            "tab strip must collapse with toolbar so sidebars reach top edge, got y={pages_top_when_hidden}"
        );

        let handle_center = app.view.motion.toolbar_auto_hide.last_handle_rect.center();
        for _ in 0..6 {
            time += 0.08;
            let _ = step_editor_frame(
                &ctx,
                &mut app,
                viewport,
                time,
                0.08,
                vec![egui::Event::PointerMoved(handle_center)],
            );
        }
        assert!(app.view.motion.toolbar_auto_hide.reveal >= 0.99);
        let revealed_h = app.view.motion.toolbar_auto_hide.last_toolbar_rect.height();
        assert!(
            revealed_h >= crate::tab_strip::TAB_STRIP_HEIGHT + 36.0,
            "hovering reveal handle must restore both tab strip and toolbar, got {revealed_h}"
        );
    }

    #[test]
    fn auto_hide_reveal_handle_centers_with_canvas_dock_when_single_sidebar_is_open() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
        app.view.pages_sidebar_open = true;
        app.view.inspector_open = false;

        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 800.0);
        let mut time = 0.1_f64;
        for _ in 0..3 {
            time += 0.08;
            let _ = step_editor_frame(&ctx, &mut app, viewport, time, 0.08, Vec::new());
        }

        app.session
            .execute("theme.set", &json!({ "toolbar_auto_hide": true }))
            .expect("enable auto-hide");
        for _ in 0..10 {
            time += 0.08;
            let _ = step_editor_frame(
                &ctx,
                &mut app,
                viewport,
                time,
                0.08,
                vec![egui::Event::PointerMoved(egui::pos2(760.0, 420.0))],
            );
        }
        assert!(app.view.motion.toolbar_auto_hide.reveal <= 0.001);

        let handle_rect = app.view.motion.toolbar_auto_hide.last_handle_rect;
        let tray_rect = app
            .view
            .last_tray_rect
            .expect("pen context tray dock should be visible in editor");
        assert!(handle_rect.is_positive());
        assert!(
            handle_rect.center().x > viewport.x * 0.5 + 40.0,
            "with Pages sidebar open on the left, handle center {} must shift right of full-window center {}",
            handle_rect.center().x,
            viewport.x * 0.5
        );
        assert!(
            (handle_rect.center().x - tray_rect.center().x).abs() <= 2.0,
            "reveal handle center {} must match floating context tray dock center {}",
            handle_rect.center().x,
            tray_rect.center().x
        );
    }

    #[test]
    fn primary_tool_dynamic_color_tracks_live_selected_colors() {
        let mut app = PaperCraftApp::default();
        app.session.prefs.theme = papercraft_doc::UiTheme::Light;
        let emerald = Color::from_rgba8(0x10, 0xB9, 0x81, 255);
        let orange = Color::from_rgba8(0xF9, 0x73, 0x16, 255);
        let cyan = Color::from_rgba8(0x06, 0xB6, 0xD4, 255);
        let violet = Color::from_rgba8(0x8B, 0x5C, 0xF6, 255);

        app.session
            .execute(
                "pen.setSettings",
                &json!({ "kind": PenKind::FountainPen, "color": emerald }),
            )
            .expect("set fountain pen color");
        app.session
            .execute(
                "pen.setSettings",
                &json!({ "kind": PenKind::Highlighter, "color": orange }),
            )
            .expect("set highlighter color");
        app.view.laser_color = cyan;
        app.view.text_color_draft = violet;
        app.view.shape_border_enabled = true;
        app.view.shape_border_color = Some(emerald);
        app.view.shape_fill_enabled = true;
        app.view.shape_fill_color = Some(orange);
        app.view.shape_color_target = crate::ShapeColorTarget::Border;

        assert_eq!(primary_tool_dynamic_color(&app, 0), None);
        assert_eq!(primary_tool_dynamic_color(&app, 6), None);
        assert_eq!(
            primary_tool_dynamic_color(&app, 1),
            Some(to_color32(emerald))
        );
        assert_eq!(
            primary_tool_dynamic_color(&app, 5),
            Some(to_color32(orange))
        );
        assert_eq!(primary_tool_dynamic_color(&app, 7), Some(to_color32(cyan)));
        assert_eq!(
            primary_tool_dynamic_color(&app, 8),
            Some(to_color32(violet))
        );
        assert_eq!(
            primary_tool_dynamic_color(&app, 9),
            Some(to_color32(emerald))
        );

        app.view.shape_color_target = crate::ShapeColorTarget::Fill;
        assert_eq!(
            primary_tool_dynamic_color(&app, 9),
            Some(to_color32(orange))
        );
    }

    #[test]
    fn auto_hide_toolbar_reveals_on_workspace_corners_across_all_edges() {
        let viewport = Vec2::new(1280.0, 800.0);
        let canvas_center = egui::pos2(640.0, 400.0);

        for (pos, corner_pos) in [
            (ToolbarPosition::Top, egui::pos2(1260.0, 18.0)),
            (ToolbarPosition::Bottom, egui::pos2(18.0, 782.0)),
            (ToolbarPosition::Left, egui::pos2(18.0, 20.0)),
            (ToolbarPosition::Right, egui::pos2(1262.0, 780.0)),
        ] {
            let mut app = PaperCraftApp::default();
            crate::open_notebook_in_editor(&mut app, 0);
            app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
            app.view.pages_sidebar_open = false;
            app.view.inspector_open = false;
            crate::apply_toolbar_position(&mut app, pos);

            let ctx = egui::Context::default();
            let mut time = 0.1_f64;
            for _ in 0..2 {
                time += 0.08;
                let _ = step_editor_frame(&ctx, &mut app, viewport, time, 0.08, Vec::new());
            }

            app.session
                .execute("theme.set", &json!({ "toolbar_auto_hide": true }))
                .expect("enable auto-hide");
            for _ in 0..8 {
                time += 0.08;
                let _ = step_editor_frame(
                    &ctx,
                    &mut app,
                    viewport,
                    time,
                    0.08,
                    vec![egui::Event::PointerMoved(canvas_center)],
                );
            }
            assert!(app.view.motion.toolbar_auto_hide.reveal <= 0.001);

            for _ in 0..5 {
                time += 0.08;
                let _ = step_editor_frame(
                    &ctx,
                    &mut app,
                    viewport,
                    time,
                    0.08,
                    vec![egui::Event::PointerMoved(corner_pos)],
                );
            }
            assert!(
                app.view.motion.toolbar_auto_hide.reveal >= 0.99,
                "{pos:?}: hovering corner {corner_pos:?} must reveal toolbar"
            );

            for _ in 0..6 {
                time += 0.08;
                let _ = step_editor_frame(
                    &ctx,
                    &mut app,
                    viewport,
                    time,
                    0.08,
                    vec![egui::Event::PointerMoved(canvas_center)],
                );
            }
            assert!(
                app.view.motion.toolbar_auto_hide.reveal <= 0.001,
                "{pos:?}: returning to drawing canvas must hide toolbar"
            );
        }
    }

    #[test]
    fn auto_hide_toolbar_stays_open_across_side_drawer_until_mouse_returns_to_drawing_canvas() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
        app.view.pages_sidebar_open = false;
        app.view.inspector_open = true;
        app.view.last_side_drawer = crate::SideDrawerKind::Settings;
        app.view.settings_tab = crate::SettingsTab::Appearance;
        crate::apply_toolbar_position(&mut app, ToolbarPosition::Right);

        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 860.0);
        let mut time = 0.1_f64;
        for _ in 0..3 {
            time += 0.08;
            let _ = step_editor_frame(&ctx, &mut app, viewport, time, 0.08, Vec::new());
        }

        app.session
            .execute("theme.set", &json!({ "toolbar_auto_hide": true }))
            .expect("enable auto-hide");
        let canvas_pos = egui::pos2(360.0, 420.0);
        for _ in 0..8 {
            time += 0.08;
            let _ = step_editor_frame(
                &ctx,
                &mut app,
                viewport,
                time,
                0.08,
                vec![egui::Event::PointerMoved(canvas_pos)],
            );
        }
        assert!(app.view.motion.toolbar_auto_hide.reveal <= 0.001);

        // Trigger from the canvas-facing top-right corner next to Settings and keep pointer
        // stationary as Settings shifts left underneath the cursor.
        let inspector_rect = app
            .view
            .last_inspector_rect
            .expect("settings drawer rect must exist");
        let trigger_pos = egui::pos2(inspector_rect.left() - 6.0, 24.0);
        for frame in 0..10 {
            time += 0.08;
            let _ = step_editor_frame(
                &ctx,
                &mut app,
                viewport,
                time,
                0.08,
                vec![egui::Event::PointerMoved(trigger_pos)],
            );
            if frame >= 5 {
                assert!(
                    app.view.motion.toolbar_auto_hide.reveal >= 0.99,
                    "toolbar must stay solidly open while Settings shifts under stationary cursor (frame {frame}, reveal={})",
                    app.view.motion.toolbar_auto_hide.reveal
                );
            }
        }

        // Moving inside Settings or out of window must still keep toolbar active.
        let shifted_inspector = app
            .view
            .last_inspector_rect
            .expect("shifted settings drawer rect");
        for pos in [shifted_inspector.center(), egui::pos2(360.0, 420.0)] {
            if pos == shifted_inspector.center() {
                for _ in 0..8 {
                    time += 0.08;
                    let _ = step_editor_frame(
                        &ctx,
                        &mut app,
                        viewport,
                        time,
                        0.08,
                        vec![egui::Event::PointerMoved(pos)],
                    );
                }
                assert!(
                    app.view.motion.toolbar_auto_hide.reveal >= 0.99,
                    "moving across Settings drawer must NOT dismiss toolbar"
                );
            } else {
                for _ in 0..8 {
                    time += 0.08;
                    let _ = step_editor_frame(
                        &ctx,
                        &mut app,
                        viewport,
                        time,
                        0.08,
                        vec![egui::Event::PointerMoved(pos)],
                    );
                }
                assert!(
                    app.view.motion.toolbar_auto_hide.reveal <= 0.001,
                    "returning mouse to drawing canvas must hide toolbar"
                );
            }
        }
    }

    #[test]
    fn auto_hide_mobile_touch_pin_stays_open_after_tapping_toolbar_until_canvas_tap() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
        app.view.pages_sidebar_open = false;
        app.view.inspector_open = false;

        let ctx = egui::Context::default();
        let viewport = Vec2::new(412.0, 915.0);
        let mut time = 0.1_f64;
        app.session
            .execute("theme.set", &json!({ "toolbar_auto_hide": true }))
            .expect("enable auto-hide");
        for _ in 0..8 {
            time += 0.08;
            let _ = step_editor_frame(&ctx, &mut app, viewport, time, 0.08, Vec::new());
        }
        assert!(app.view.motion.toolbar_auto_hide.reveal <= 0.001);

        let handle_center = app.view.motion.toolbar_auto_hide.last_handle_rect.center();
        for _ in 0..5 {
            time += 0.08;
            let events = if time < 0.85 {
                vec![
                    egui::Event::PointerMoved(handle_center),
                    egui::Event::PointerButton {
                        pos: handle_center,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                    egui::Event::PointerButton {
                        pos: handle_center,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: egui::Modifiers::NONE,
                    },
                    egui::Event::PointerGone,
                ]
            } else {
                vec![egui::Event::PointerGone]
            };
            let _ = step_editor_frame(&ctx, &mut app, viewport, time, 0.08, events);
        }
        assert!(app.view.motion.toolbar_auto_hide.pinned_by_click);
        assert!(app.view.motion.toolbar_auto_hide.reveal >= 0.99);

        // Simulate mobile tap inside the opened toolbar followed by PointerGone.
        let tb_center = app.view.motion.toolbar_auto_hide.last_toolbar_rect.center();
        time += 0.08;
        let _ = step_editor_frame(
            &ctx,
            &mut app,
            viewport,
            time,
            0.08,
            vec![
                egui::Event::PointerMoved(tb_center),
                egui::Event::PointerButton {
                    pos: tb_center,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerButton {
                    pos: tb_center,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerGone,
            ],
        );
        for _ in 0..6 {
            time += 0.08;
            let _ = step_editor_frame(
                &ctx,
                &mut app,
                viewport,
                time,
                0.08,
                vec![egui::Event::PointerGone],
            );
        }
        assert!(
            app.view.motion.toolbar_auto_hide.pinned_by_click
                && app.view.motion.toolbar_auto_hide.reveal >= 0.99,
            "mobile touch inside toolbar + PointerGone must keep toolbar pinned until canvas tap"
        );

        let canvas_tap = egui::pos2(200.0, 500.0);
        time += 0.08;
        let _ = step_editor_frame(
            &ctx,
            &mut app,
            viewport,
            time,
            0.08,
            vec![
                egui::Event::PointerMoved(canvas_tap),
                egui::Event::PointerButton {
                    pos: canvas_tap,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerButton {
                    pos: canvas_tap,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerGone,
            ],
        );
        for _ in 0..8 {
            time += 0.08;
            let _ = step_editor_frame(&ctx, &mut app, viewport, time, 0.08, Vec::new());
        }
        assert!(!app.view.motion.toolbar_auto_hide.pinned_by_click);
        assert!(app.view.motion.toolbar_auto_hide.reveal <= 0.001);
    }

    fn make_phone_editor_app(smallest_dp: u32) -> PaperCraftApp {
        let mut session = papercraft_engine::Session::default();
        session.dismiss_welcome_banner();
        let hooks = crate::PlatformHooks {
            prefer_touch_layout: true,
            prefer_compact_phone_layout: smallest_dp > 0 && smallest_dp < 600,
            smallest_screen_width_dp: Some(Box::new(move || smallest_dp)),
            ..crate::PlatformHooks::default()
        };
        let mut app = PaperCraftApp::new(session, hooks);
        let _ = app
            .session
            .execute("profile.dismissInfiniteThemeNotice", &json!({}));
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
        app.view.pages_sidebar_open = false;
        app.view.inspector_open = false;
        app
    }

    fn step_mobile_editor_frame(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        viewport: Vec2,
        time: f64,
        dt: f32,
        events: Vec<egui::Event>,
    ) -> Vec<egui::epaint::ClippedShape> {
        use eframe::App as _;
        let mut raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, viewport)),
            time: Some(time),
            predicted_dt: dt,
            events,
            ..Default::default()
        };
        app.raw_input_hook(ctx, &mut raw);
        let out = ctx.run_ui(raw, |ui| app.show_ui(ui));
        let shapes = out.shapes.clone();
        out.drop_without_applying_deltas();
        shapes
    }

    fn collect_dock_icon_centers(
        shapes: &[egui::epaint::ClippedShape],
        dock_rect: egui::Rect,
    ) -> Vec<egui::Pos2> {
        fn visit(
            shape: &egui::Shape,
            clip: egui::Rect,
            dock: egui::Rect,
            out: &mut Vec<egui::Pos2>,
        ) {
            match shape {
                egui::Shape::Mesh(m) if m.vertices.len() == 4 && m.indices.len() == 6 => {
                    let r = egui::Rect::from_points(&[
                        m.vertices[0].pos,
                        m.vertices[1].pos,
                        m.vertices[2].pos,
                        m.vertices[3].pos,
                    ]);
                    if dock.contains(r.center())
                        && clip.intersects(r)
                        && (r.width() - crate::icons::TOOLBAR_ICON_DIM).abs() <= 0.6
                        && (r.height() - crate::icons::TOOLBAR_ICON_DIM).abs() <= 0.6
                    {
                        out.push(r.center());
                    }
                }
                egui::Shape::Vec(items) => {
                    for item in items {
                        visit(item, clip, dock, out);
                    }
                }
                _ => {}
            }
        }
        let mut out = Vec::new();
        for c in shapes {
            visit(&c.shape, c.clip_rect, dock_rect, &mut out);
        }
        out.sort_by(|a, b| a.x.total_cmp(&b.x));
        out
    }

    fn find_popover_frame_by_fill_and_width(
        shapes: &[egui::epaint::ClippedShape],
        fill: Color32,
        min_w: f32,
    ) -> Option<egui::Rect> {
        fn visit(shape: &egui::Shape, fill: Color32, min_w: f32) -> Option<egui::Rect> {
            match shape {
                egui::Shape::Rect(rs)
                    if rs.fill == fill
                        && rs.rect.width() >= min_w
                        && rs.rect.height() >= 80.0
                        && rs.corner_radius.nw >= 10 =>
                {
                    Some(rs.rect)
                }
                egui::Shape::Path(path)
                    if path.closed && path.fill == fill && path.points.len() >= 16 =>
                {
                    let rect = path.visual_bounding_rect();
                    (rect.width() >= min_w && rect.height() >= 80.0).then_some(rect)
                }
                egui::Shape::Vec(items) => items.iter().find_map(|s| visit(s, fill, min_w)),
                _ => None,
            }
        }
        shapes
            .iter()
            .filter(|c| c.clip_rect.width() >= min_w)
            .find_map(|c| visit(&c.shape, fill, min_w))
    }

    fn assert_non_mobile_keeps_unified_toolbar(label: &str, dp: u32, touch: bool, viewport: Vec2) {
        let mut app = if dp > 0 {
            make_phone_editor_app(dp)
        } else {
            let mut desktop = PaperCraftApp::default();
            crate::open_notebook_in_editor(&mut desktop, 0);
            desktop.view.motion.screen =
                crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
            desktop.view.pages_sidebar_open = false;
            desktop.view.inspector_open = false;
            desktop.view.touch_ergonomics_active = touch;
            desktop
        };
        let ctx = egui::Context::default();
        let mut time = 0.02_f64;
        for pos in [ToolbarPosition::Top, ToolbarPosition::Bottom] {
            crate::apply_toolbar_position(&mut app, pos);
            for _ in 0..3 {
                time += 0.04;
                let _ = step_mobile_editor_frame(&ctx, &mut app, viewport, time, 0.04, Vec::new());
            }
            assert!(
                !app.uses_mobile_split_horizontal_toolbar(&ctx),
                "{label} ({pos:?}) must NOT activate mobile split toolbar"
            );
            assert!(
                app.view.last_mobile_tool_dock_rect.is_none(),
                "{label} ({pos:?}) must NOT render mobile bottom/top tool dock"
            );
        }
    }

    fn assert_single_row_mobile_dock(
        shapes: &[egui::epaint::ClippedShape],
        dock: egui::Rect,
        context: &str,
    ) {
        let icon_centers = collect_dock_icon_centers(shapes, dock);
        assert!(
            icon_centers.len() >= 10,
            "{context}: expected single-row tools inside dock {dock:?}, got {}",
            icon_centers.len()
        );
        for pt in &icon_centers {
            assert!(
                (pt.y - dock.center().y).abs() <= 1.2,
                "{context}: all tools inside mobile dock must stay in one horizontal row: {pt:?} vs {dock:?}"
            );
        }
    }

    fn assert_mobile_split_for_viewport(viewport: Vec2) {
        let mut app = make_phone_editor_app(390);
        let ctx = egui::Context::default();
        let mut time = 0.02_f64;

        // Top mode: tabs + edge row stay on top; single-row scrollable tool dock at bottom below HUD.
        crate::apply_toolbar_position(&mut app, ToolbarPosition::Top);
        let mut shapes = Vec::new();
        for _ in 0..4 {
            time += 0.04;
            shapes = step_mobile_editor_frame(&ctx, &mut app, viewport, time, 0.04, Vec::new());
        }
        let header = app.view.motion.toolbar_auto_hide.last_toolbar_rect;
        let dock = app
            .view
            .last_mobile_tool_dock_rect
            .expect("mobile Top mode must render bottom tool dock");
        let hud = app
            .view
            .last_bottom_hud_rect
            .expect("mobile Top mode must render bottom HUD");
        let tray = app
            .view
            .last_tray_rect
            .expect("mobile Top mode must render context tray");

        assert!(header.top() <= 0.5 && header.height() <= 94.0);
        assert!(
            (dock.bottom() - viewport.y).abs() <= 0.5
                && (dock.height() - MOBILE_TOOL_DOCK_HEIGHT).abs() <= 0.5,
            "bottom tool dock {dock:?} must sit flush at bottom edge on {viewport:?}"
        );
        assert!(
            hud.bottom() <= dock.top() + 0.5,
            "bottom HUD {hud:?} must sit above bottom tool dock {dock:?}"
        );
        assert!(
            tray.top() >= header.bottom() - 0.5,
            "context tray {tray:?} must sit below top header {header:?}"
        );
        assert_single_row_mobile_dock(&shapes, dock, "Top mode");

        // Bottom mode: tabs + edge row stay at bottom; single-row scrollable tool dock goes to top.
        crate::apply_toolbar_position(&mut app, ToolbarPosition::Bottom);
        for _ in 0..4 {
            time += 0.04;
            shapes = step_mobile_editor_frame(&ctx, &mut app, viewport, time, 0.04, Vec::new());
        }
        let bot_header = app.view.motion.toolbar_auto_hide.last_toolbar_rect;
        let top_dock = app
            .view
            .last_mobile_tool_dock_rect
            .expect("mobile Bottom mode must render top tool dock");
        let bot_hud = app
            .view
            .last_bottom_hud_rect
            .expect("mobile Bottom mode must render bottom HUD");
        let bot_tray = app
            .view
            .last_tray_rect
            .expect("mobile Bottom mode must render context tray");

        assert!(
            (bot_header.bottom() - viewport.y).abs() <= 0.5 && bot_header.height() <= 94.0,
            "bottom header {bot_header:?} must sit flush at bottom on {viewport:?}"
        );
        assert!(
            top_dock.top() <= 0.5 && (top_dock.height() - MOBILE_TOOL_DOCK_HEIGHT).abs() <= 0.5,
            "top tool dock {top_dock:?} must sit flush at top edge on {viewport:?}"
        );
        assert!(
            bot_tray.bottom() <= bot_header.top() + 0.5,
            "context tray {bot_tray:?} must sit above bottom header {bot_header:?}"
        );
        assert!(
            !bot_hud.intersects(bot_tray),
            "bottom HUD {bot_hud:?} must never overlap bottom context tray {bot_tray:?}"
        );
        if viewport.x < 500.0 {
            assert!(
                bot_hud.bottom() <= bot_tray.top() + 0.5,
                "on portrait {viewport:?}, bottom HUD {bot_hud:?} must shift above bottom context tray {bot_tray:?}"
            );
        }
        assert_single_row_mobile_dock(&shapes, top_dock, "Bottom mode");
    }

    #[test]
    fn mobile_top_and_bottom_toolbars_split_into_single_scrollable_row_leaving_tablets_and_desktops_unchanged()
     {
        for (label, dp, touch, viewport) in [
            ("desktop-wide", 0, false, Vec2::new(1280.0, 800.0)),
            ("desktop-narrow", 0, false, Vec2::new(390.0, 844.0)),
            ("tablet-768", 768, true, Vec2::new(768.0, 1024.0)),
            ("tablet-600-split", 600, true, Vec2::new(500.0, 900.0)),
        ] {
            assert_non_mobile_keeps_unified_toolbar(label, dp, touch, viewport);
        }

        for viewport in [Vec2::new(390.0, 844.0), Vec2::new(844.0, 390.0)] {
            assert_mobile_split_for_viewport(viewport);
        }

        // Touch-active Web fallback (without smallest_screen_width_dp) triggers on <600 viewports only.
        let mut web_phone = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut web_phone, 0);
        web_phone.view.motion.screen =
            crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
        web_phone.view.touch_ergonomics_active = true;
        crate::apply_toolbar_position(&mut web_phone, ToolbarPosition::Top);
        let ctx = egui::Context::default();
        for _ in 0..3 {
            let _ = step_mobile_editor_frame(
                &ctx,
                &mut web_phone,
                Vec2::new(390.0, 844.0),
                0.1,
                0.04,
                Vec::new(),
            );
        }
        assert!(web_phone.view.last_mobile_tool_dock_rect.is_some());
    }

    fn swipe_horizontal_touch(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        viewport: Vec2,
        time: &mut f64,
        touch_id: u64,
        start: egui::Pos2,
        delta_x: f32,
    ) -> Vec<egui::epaint::ClippedShape> {
        let steps = [
            (start, true, false),
            (egui::pos2(start.x + delta_x * 0.2, start.y), false, false),
            (egui::pos2(start.x + delta_x * 0.6, start.y), false, false),
            (egui::pos2(start.x + delta_x, start.y), false, false),
            (egui::pos2(start.x + delta_x, start.y), false, true),
        ];
        for (pos, is_start, is_end) in steps {
            *time += 0.03;
            let mut events = vec![egui::Event::PointerMoved(pos)];
            if is_start {
                events.push(egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(touch_id),
                    phase: egui::TouchPhase::Start,
                    pos,
                    force: Some(1.0),
                });
                events.push(egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                });
            } else if is_end {
                events.push(egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(touch_id),
                    phase: egui::TouchPhase::End,
                    pos,
                    force: None,
                });
                events.push(egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                });
                events.push(egui::Event::PointerGone);
            } else {
                events.push(egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(touch_id),
                    phase: egui::TouchPhase::Move,
                    pos,
                    force: Some(1.0),
                });
            }
            let _ = step_mobile_editor_frame(ctx, app, viewport, *time, 0.03, events);
        }
        let mut shapes = Vec::new();
        for _ in 0..8 {
            *time += 0.04;
            shapes = step_mobile_editor_frame(ctx, app, viewport, *time, 0.04, Vec::new());
        }
        shapes
    }

    fn tap_mobile_point(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        viewport: Vec2,
        time: &mut f64,
        pos: egui::Pos2,
        include_pointer_gone: bool,
    ) -> Vec<egui::epaint::ClippedShape> {
        let mut shapes = Vec::new();
        for pressed in [true, false] {
            *time += 0.04;
            let mut events = vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ];
            if !pressed && include_pointer_gone {
                events.push(egui::Event::PointerGone);
            }
            shapes = step_mobile_editor_frame(ctx, app, viewport, *time, 0.04, events);
        }
        shapes
    }

    #[test]
    fn mobile_scrollable_tool_dock_supports_horizontal_touch_swipe_clicks_and_directional_popovers()
    {
        let mut app = make_phone_editor_app(390);
        crate::apply_toolbar_position(&mut app, ToolbarPosition::Top);
        let ctx = egui::Context::default();
        let viewport = Vec2::new(390.0, 844.0);
        let mut time = 0.02_f64;

        let mut shapes = Vec::new();
        for _ in 0..4 {
            time += 0.04;
            shapes = step_mobile_editor_frame(&ctx, &mut app, viewport, time, 0.04, Vec::new());
        }
        let dock = app
            .view
            .last_mobile_tool_dock_rect
            .expect("mobile bottom tool dock");
        let initial_icons = collect_dock_icon_centers(&shapes, dock);
        assert!(
            initial_icons.len() < 15,
            "at 390px initial scroll should clip rightmost tools for swipe scrolling, got {}",
            initial_icons.len()
        );
        let initial_tool = app.session.active_tool;

        // Horizontal swipe starting on BallPen must scroll right to reveal Sticker without selecting BallPen.
        shapes = swipe_horizontal_touch(
            &ctx,
            &mut app,
            viewport,
            &mut time,
            9,
            initial_icons[2],
            -360.0,
        );
        assert_eq!(
            app.session.active_tool, initial_tool,
            "horizontal swipe across dock must scroll without clicking the starting tool"
        );
        let scrolled_icons = collect_dock_icon_centers(&shapes, dock);
        let sticker_pos = *scrolled_icons
            .last()
            .expect("scrolled tool dock should contain Sticker as its last tool");
        assert!(
            sticker_pos.x > 300.0
                && sticker_pos.x < dock.right() - 8.0
                && scrolled_icons.len() >= 5,
            "expected rightmost tools scrolled into view without Export or Clear Page: {scrolled_icons:?}"
        );

        // Tap Sticker -> opens Elements popover ABOVE bottom dock.
        let _ = tap_mobile_point(&ctx, &mut app, viewport, &mut time, sticker_pos, false);
        for _ in 0..6 {
            time += 0.04;
            shapes = step_mobile_editor_frame(&ctx, &mut app, viewport, time, 0.04, Vec::new());
        }
        assert!(
            app.view.elements_popover_open,
            "tapping Sticker in bottom dock must open popover"
        );
        let tokens = Tokens::for_prefs(&app.session.prefs);
        let pop_rect = find_popover_frame_by_fill_and_width(&shapes, tokens.panel_bg, 220.0)
            .expect("expected visible elements popover");
        assert!(
            pop_rect.bottom() <= dock.top() + 4.0,
            "elements popover {pop_rect:?} must open ABOVE bottom dock {dock:?}"
        );

        // Close the popover and tap Export in the top mobile controls -> opens Export modal.
        app.view.elements_popover_open = false;
        time += 0.04;
        let shapes_before_export =
            step_mobile_editor_frame(&ctx, &mut app, viewport, time, 0.04, Vec::new());
        let header = app.view.motion.toolbar_auto_hide.last_toolbar_rect;
        let header_icons = collect_dock_icon_centers(&shapes_before_export, header);
        assert!(
            header_icons.len() >= 2,
            "expected Export and Clear Page in top mobile controls: header={header:?}, icons={header_icons:?}"
        );
        let export_click_pos = header_icons[header_icons.len() - 2];
        let _ = tap_mobile_point(&ctx, &mut app, viewport, &mut time, export_click_pos, false);
        assert_eq!(
            app.view.active_modal,
            Some(crate::modal::ActiveModal::Export),
            "tapping Export in the top mobile controls must open Export modal; header icons: {header_icons:?}"
        );

        // Switch to Bottom mode -> tool dock is at TOP and Stickers popover opens BELOW top dock.
        crate::modal::close(&mut app);
        app.view.motion.modal = crate::motion::SlotTransition::default();
        crate::apply_toolbar_position(&mut app, ToolbarPosition::Bottom);
        for _ in 0..4 {
            time += 0.04;
            shapes = step_mobile_editor_frame(&ctx, &mut app, viewport, time, 0.04, Vec::new());
        }
        let top_dock = app
            .view
            .last_mobile_tool_dock_rect
            .expect("mobile Bottom mode top dock");
        let top_initial_icons = collect_dock_icon_centers(&shapes, top_dock);
        assert!(top_initial_icons.len() >= 5);
        shapes = swipe_horizontal_touch(
            &ctx,
            &mut app,
            viewport,
            &mut time,
            10,
            top_initial_icons[2],
            -240.0,
        );
        let top_icons = collect_dock_icon_centers(&shapes, top_dock);
        assert!(top_icons.len() >= 5);
        let top_sticker_pos = top_icons[top_icons.len() - 1];
        let _ = tap_mobile_point(&ctx, &mut app, viewport, &mut time, top_sticker_pos, false);
        for _ in 0..6 {
            time += 0.04;
            shapes = step_mobile_editor_frame(&ctx, &mut app, viewport, time, 0.04, Vec::new());
        }
        assert!(
            app.view.elements_popover_open,
            "tapping top Sticker must open popover"
        );
        let top_pop_rect = find_popover_frame_by_fill_and_width(&shapes, tokens.panel_bg, 220.0)
            .expect("expected visible elements popover in Bottom mode");
        assert!(
            top_pop_rect.top() >= top_dock.bottom() - 4.0,
            "elements popover {top_pop_rect:?} must open BELOW top dock {top_dock:?}"
        );
    }

    #[test]
    fn mobile_auto_hide_splits_and_pins_both_top_and_bottom_bars_until_canvas_tap() {
        let mut app = make_phone_editor_app(390);
        crate::apply_toolbar_position(&mut app, ToolbarPosition::Top);
        app.session
            .execute("theme.set", &json!({ "toolbar_auto_hide": true }))
            .expect("enable auto-hide");

        let ctx = egui::Context::default();
        let viewport = Vec2::new(390.0, 844.0);
        let mut time = 0.1_f64;

        for _ in 0..10 {
            time += 0.08;
            let _ = step_mobile_editor_frame(&ctx, &mut app, viewport, time, 0.08, Vec::new());
        }
        assert!(app.view.motion.toolbar_auto_hide.reveal <= 0.001);
        assert!(app.view.last_mobile_tool_dock_rect.is_none());

        let handle_center = app.view.motion.toolbar_auto_hide.last_handle_rect.center();
        let _ = tap_mobile_point(&ctx, &mut app, viewport, &mut time, handle_center, true);
        for _ in 0..6 {
            time += 0.08;
            let _ = step_mobile_editor_frame(
                &ctx,
                &mut app,
                viewport,
                time,
                0.08,
                vec![egui::Event::PointerGone],
            );
        }
        assert!(app.view.motion.toolbar_auto_hide.reveal >= 0.99);
        let dock = app
            .view
            .last_mobile_tool_dock_rect
            .expect("revealed auto-hide mobile tool dock");
        assert!(blocks_canvas_at(&app, dock.center()));

        // Tapping inside bottom mobile tool dock keeps auto-hide pinned open.
        let _ = tap_mobile_point(&ctx, &mut app, viewport, &mut time, dock.center(), true);
        for _ in 0..6 {
            time += 0.08;
            let _ = step_mobile_editor_frame(
                &ctx,
                &mut app,
                viewport,
                time,
                0.08,
                vec![egui::Event::PointerGone],
            );
        }
        assert!(
            app.view.motion.toolbar_auto_hide.pinned_by_click
                && app.view.motion.toolbar_auto_hide.reveal >= 0.99
        );

        // Tapping the canvas dismisses both top and bottom bars.
        let _ = tap_mobile_point(
            &ctx,
            &mut app,
            viewport,
            &mut time,
            egui::pos2(200.0, 420.0),
            true,
        );
        for _ in 0..10 {
            time += 0.08;
            let _ = step_mobile_editor_frame(&ctx, &mut app, viewport, time, 0.08, Vec::new());
        }
        assert!(app.view.motion.toolbar_auto_hide.reveal <= 0.001);
        assert!(app.view.last_mobile_tool_dock_rect.is_none());
    }

    #[test]
    fn auto_hide_top_toolbar_reveals_and_dismisses_across_left_and_right_sidebar_regions() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
        app.view.pages_sidebar_open = true;
        app.view.inspector_open = true;
        crate::apply_toolbar_position(&mut app, ToolbarPosition::Top);

        let ctx = egui::Context::default();
        let viewport = Vec2::new(1600.0, 900.0);
        let mut time = 0.1_f64;
        for _ in 0..3 {
            time += 0.08;
            let _ = step_editor_frame(&ctx, &mut app, viewport, time, 0.08, Vec::new());
        }

        app.session
            .execute("theme.set", &json!({ "toolbar_auto_hide": true }))
            .expect("enable auto-hide");
        for _ in 0..10 {
            time += 0.08;
            let _ = step_editor_frame(
                &ctx,
                &mut app,
                viewport,
                time,
                0.08,
                vec![egui::Event::PointerMoved(egui::pos2(800.0, 450.0))],
            );
        }
        assert!(app.view.motion.toolbar_auto_hide.reveal <= 0.001);

        let pages_rect = app
            .view
            .last_pages_rect
            .expect("pages sidebar rect recorded");
        let inspector_rect = app
            .view
            .last_inspector_rect
            .expect("settings sidebar rect recorded");

        for (label, edge_pos, down_pos) in [
            (
                "left Pages region",
                egui::pos2(pages_rect.center().x, 6.0),
                egui::pos2(pages_rect.center().x, 320.0),
            ),
            (
                "right Settings region",
                egui::pos2(inspector_rect.center().x, 6.0),
                egui::pos2(inspector_rect.center().x, 320.0),
            ),
        ] {
            for _ in 0..6 {
                time += 0.08;
                let _ = step_editor_frame(
                    &ctx,
                    &mut app,
                    viewport,
                    time,
                    0.08,
                    vec![egui::Event::PointerMoved(edge_pos)],
                );
            }
            assert!(
                app.view.motion.toolbar_auto_hide.reveal >= 0.99,
                "{label}: hovering top edge at {edge_pos:?} must reveal auto-hide toolbar"
            );

            for _ in 0..10 {
                time += 0.08;
                let _ = step_editor_frame(
                    &ctx,
                    &mut app,
                    viewport,
                    time,
                    0.08,
                    vec![egui::Event::PointerMoved(down_pos)],
                );
            }
            assert!(
                app.view.motion.toolbar_auto_hide.reveal <= 0.001,
                "{label}: moving pointer down to {down_pos:?} must close auto-hide toolbar"
            );
        }
    }

    #[test]
    fn auto_hide_toolbar_dismisses_on_stylus_hover_across_full_viewport_and_sidebar_regions() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
        app.view.pages_sidebar_open = false;
        app.view.inspector_open = false;
        crate::apply_toolbar_position(&mut app, ToolbarPosition::Top);

        let ctx = egui::Context::default();
        let viewport = Vec2::new(1920.0, 1080.0);
        let mut time = 0.1_f64;
        for _ in 0..2 {
            time += 0.08;
            let _ = step_editor_frame(&ctx, &mut app, viewport, time, 0.08, Vec::new());
        }

        app.session
            .execute("theme.set", &json!({ "toolbar_auto_hide": true }))
            .expect("enable auto-hide");
        for _ in 0..8 {
            time += 0.08;
            let _ = step_editor_frame(&ctx, &mut app, viewport, time, 0.08, Vec::new());
        }
        assert!(app.view.motion.toolbar_auto_hide.reveal <= 0.001);

        let step_stylus_hover =
            |ctx: &egui::Context, app: &mut PaperCraftApp, time: &mut f64, pos: egui::Pos2| {
                *time += 0.08;
                app.stylus.set_platform_contact_state(false, None, true);
                let mut raw = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, viewport)),
                    time: Some(*time),
                    predicted_dt: 0.08,
                    ..Default::default()
                };
                app.stylus.apply_platform_stylus_point_events(
                    &mut raw,
                    1.0,
                    &[crate::stylus::PlatformStylusPointEvent::HoverMove {
                        x_px: pos.x,
                        y_px: pos.y,
                    }],
                );
                let out = ctx.run_ui(raw, |ui| app.show_ui(ui));
                out.drop_without_applying_deltas();
            };

        for (label, edge_pos, canvas_pos) in [
            (
                "hidden left sidebar zone",
                egui::pos2(120.0, 6.0),
                egui::pos2(120.0, 420.0),
            ),
            (
                "hidden right sidebar zone",
                egui::pos2(1800.0, 6.0),
                egui::pos2(1800.0, 420.0),
            ),
            (
                "center canvas",
                egui::pos2(960.0, 6.0),
                egui::pos2(960.0, 420.0),
            ),
        ] {
            for _ in 0..6 {
                step_stylus_hover(&ctx, &mut app, &mut time, edge_pos);
            }
            assert!(
                app.view.motion.toolbar_auto_hide.reveal >= 0.99,
                "{label}: stylus hover at {edge_pos:?} must reveal toolbar"
            );

            for _ in 0..10 {
                step_stylus_hover(&ctx, &mut app, &mut time, canvas_pos);
            }
            assert!(
                app.view.motion.toolbar_auto_hide.reveal <= 0.001,
                "{label}: moving stylus hover to {canvas_pos:?} without proximity exit must hide toolbar"
            );
        }
    }

    #[test]
    fn activating_read_only_closes_open_sidebars_for_focus() {
        fn find_read_only_button_pos(
            shapes: &[egui::epaint::ClippedShape],
            header: egui::Rect,
        ) -> egui::Pos2 {
            let mut tabs = Vec::new();
            let mut squares = Vec::new();
            fn visit(
                shape: &egui::Shape,
                header: egui::Rect,
                tabs: &mut Vec<egui::Rect>,
                squares: &mut Vec<egui::Rect>,
            ) {
                match shape {
                    egui::Shape::Rect(rs)
                        if header.contains(rs.rect.center())
                            && (rs.rect.height() - TOOLBAR_ROW_HEIGHT).abs() <= 0.5 =>
                    {
                        if rs.corner_radius.ne >= 14 || rs.corner_radius.nw >= 14 {
                            tabs.push(rs.rect);
                        } else if (rs.rect.width() - TOOLBAR_ROW_HEIGHT).abs() <= 0.5 {
                            squares.push(rs.rect);
                        }
                    }
                    egui::Shape::Path(path) if path.closed => {
                        let r = path.visual_bounding_rect();
                        if header.contains(r.center())
                            && (r.height() - TOOLBAR_ROW_HEIGHT).abs() <= 0.6
                            && (r.width() - TOOLBAR_ROW_HEIGHT).abs() <= 0.6
                        {
                            squares.push(r);
                        }
                    }
                    egui::Shape::Mesh(mesh) => {
                        if let Some(tab) = edge_tab_from_icon_bounds(mesh.calc_bounds(), header) {
                            tabs.push(tab);
                        }
                    }
                    egui::Shape::Vec(items) => {
                        for item in items {
                            visit(item, header, tabs, squares);
                        }
                    }
                    _ => {}
                }
            }
            for c in shapes {
                visit(&c.shape, header, &mut tabs, &mut squares);
            }
            let left_tab = tabs
                .into_iter()
                .filter(|tab| tab.center().x < header.center().x)
                .max_by(|a, b| a.bottom().total_cmp(&b.bottom()))
                .expect("left edge tab");
            squares
                .into_iter()
                .filter(|r| r.left() > left_tab.right() && r.center().x < 240.0)
                .min_by(|a, b| a.left().total_cmp(&b.left()))
                .expect("Read-Only lock button right of Notebook tab")
                .center()
        }

        let mut app = PaperCraftApp::default();
        app.session.dismiss_welcome_banner();
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.active_modal = None;
        app.view.motion.modal = crate::motion::SlotTransition::default();
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);

        // Start with both sidebars open and auxiliary editing state active.
        app.view.pages_sidebar_open = true;
        app.view.inspector_open = true;
        app.view.ruler_active = true;
        app.view.elements_popover_open = true;
        app.view.pages_select_mode = true;
        app.view.selected_page_indices = vec![0];

        let ctx = egui::Context::default();
        let mut time = 0.0_f64;
        let shapes = step_toolbar_frames(&ctx, &mut app, &mut time, 4);
        assert!(app.view.pages_sidebar_open);
        assert!(app.view.inspector_open);
        assert!(app.view.last_pages_rect.is_some());
        assert!(app.view.last_inspector_rect.is_some());

        let lock_pos =
            find_read_only_button_pos(&shapes, app.view.motion.toolbar_auto_hide.last_toolbar_rect);
        let _ = click_toolbar_pos(&ctx, &mut app, &mut time, lock_pos);
        assert!(app.session.is_read_only());
        assert!(
            !app.view.pages_sidebar_open,
            "activating Read-Only must close open Pages sidebar"
        );
        assert!(
            !app.view.inspector_open,
            "activating Read-Only must close open Settings sidebar"
        );
        assert!(!app.view.ruler_active);
        assert!(!app.view.elements_popover_open);
        assert!(!app.view.pages_select_mode);
        assert!(app.view.selected_page_indices.is_empty());

        let _ = step_toolbar_frames(&ctx, &mut app, &mut time, 8);
        assert_eq!(app.view.last_pages_rect, None);
        assert_eq!(app.view.last_inspector_rect, None);

        // Unlocking Read-Only keeps the sidebars closed rather than reopening them unexpectedly.
        // Reveal the hidden chrome first, then use the same lock button again.
        let handle = app.view.motion.toolbar_auto_hide.last_handle_rect;
        assert!(rect_is_valid(handle));
        let _ = click_toolbar_pos(&ctx, &mut app, &mut time, handle.center());
        let _ = step_toolbar_frames(&ctx, &mut app, &mut time, 6);
        let shapes = step_toolbar_frames(&ctx, &mut app, &mut time, 1);
        let lock_pos =
            find_read_only_button_pos(&shapes, app.view.motion.toolbar_auto_hide.last_toolbar_rect);
        let _ = click_toolbar_pos(&ctx, &mut app, &mut time, lock_pos);
        assert!(!app.session.is_read_only());
        assert!(!app.view.pages_sidebar_open);
        assert!(!app.view.inspector_open);

        // Re-activating Read-Only when only one sidebar is open closes it cleanly,
        // including in vertical toolbar layouts.
        app.view.pages_sidebar_open = true;
        set_editor_read_only(&mut app, true);
        assert!(app.session.is_read_only());
        assert!(!app.view.pages_sidebar_open);

        // Users can still open a sidebar manually while in Read-Only mode, and toggling
        // Read-Only off then back on closes whichever sidebar is open.
        crate::toggle_inspector_sidebar(&mut app, 1280.0);
        assert!(app.view.inspector_open);
        set_editor_read_only(&mut app, false);
        assert!(app.view.inspector_open);

        crate::apply_toolbar_position(&mut app, ToolbarPosition::Left);
        set_editor_read_only(&mut app, true);
        assert!(app.session.is_read_only());
        assert!(!app.view.pages_sidebar_open);
        assert!(!app.view.inspector_open);
    }

    #[test]
    fn read_only_hides_and_reveals_chrome_without_changing_auto_hide_preference() {
        let mut app = PaperCraftApp::default();
        app.session.dismiss_welcome_banner();
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
        app.view.pages_sidebar_open = false;
        app.view.inspector_open = false;

        let ctx = egui::Context::default();
        let mut time = 0.0_f64;
        let _ = step_toolbar_frames(&ctx, &mut app, &mut time, 4);
        assert!(!app.session.prefs.toolbar_auto_hide);
        assert!(rect_is_valid(
            app.view.motion.toolbar_auto_hide.last_toolbar_rect
        ));
        assert!(app.view.motion.toolbar_auto_hide.reveal >= 0.999);

        set_editor_read_only(&mut app, true);
        assert!(app.session.is_read_only());
        assert!(!app.session.prefs.toolbar_auto_hide);
        assert_eq!(app.view.motion.toolbar_auto_hide.reveal, 0.0);

        let _ = step_toolbar_frames(&ctx, &mut app, &mut time, 2);
        assert!(app.view.motion.toolbar_auto_hide.reveal <= 0.001);
        assert!(!rect_is_valid(
            app.view.motion.toolbar_auto_hide.last_toolbar_rect
        ));
        let handle = app.view.motion.toolbar_auto_hide.last_handle_rect;
        assert!(
            rect_is_valid(handle),
            "Read-Only must expose the reveal handle"
        );

        let _ = click_toolbar_pos(&ctx, &mut app, &mut time, handle.center());
        let _ = step_toolbar_frames(&ctx, &mut app, &mut time, 6);
        assert!(
            app.view.motion.toolbar_auto_hide.reveal >= 0.99,
            "the existing reveal interaction must restore toolbar and tabs"
        );
        assert!(rect_is_valid(
            app.view.motion.toolbar_auto_hide.last_toolbar_rect
        ));
        assert!(!app.session.prefs.toolbar_auto_hide);

        set_editor_read_only(&mut app, false);
        let _ = step_toolbar_frames(&ctx, &mut app, &mut time, 2);
        assert!(!app.session.is_read_only());
        assert!(app.view.motion.toolbar_auto_hide.reveal >= 0.999);
        assert!(rect_is_valid(
            app.view.motion.toolbar_auto_hide.last_toolbar_rect
        ));
        assert_eq!(
            app.view.motion.toolbar_auto_hide.last_handle_rect,
            egui::Rect::NOTHING
        );
        assert!(!app.session.prefs.toolbar_auto_hide);
    }

    #[test]
    fn size_preset_click_targets_new_size_immediately_on_same_frame() {
        fn find_thumb_center_x(
            shapes: &[egui::epaint::ClippedShape],
            track_rect: egui::Rect,
        ) -> Option<f32> {
            fn visit(shape: &egui::Shape, area: egui::Rect) -> Option<f32> {
                match shape {
                    egui::Shape::Circle(c)
                        if area.contains(c.center)
                            && (c.radius - PATH_SIZE_THUMB_RADIUS).abs() <= 2.0 =>
                    {
                        Some(c.center.x)
                    }
                    egui::Shape::Vec(items) => items.iter().find_map(|s| visit(s, area)),
                    _ => None,
                }
            }
            let area = track_rect.expand(12.0);
            shapes.iter().find_map(|c| visit(&c.shape, area))
        }

        fn find_bold_dot_center(
            shapes: &[egui::epaint::ClippedShape],
            tray_rect: egui::Rect,
        ) -> Option<egui::Pos2> {
            fn visit(shape: &egui::Shape, tray_rect: egui::Rect) -> Option<egui::Pos2> {
                match shape {
                    egui::Shape::Circle(c)
                        if tray_rect.contains(c.center) && (c.radius - 7.8).abs() <= 0.3 =>
                    {
                        Some(c.center)
                    }
                    egui::Shape::Vec(items) => items.iter().find_map(|s| visit(s, tray_rect)),
                    _ => None,
                }
            }
            shapes.iter().find_map(|c| visit(&c.shape, tray_rect))
        }

        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 800.0);
        let t = Tokens::for_prefs(&app.session.prefs);
        let mut time = 0.0_f64;

        let shapes = step_toolbar_frames(&ctx, &mut app, &mut time, 4);
        let tray = find_tray_frame_rect(&shapes, t.panel_bg, 90.0).expect("tray rect");
        let track = find_slider_track_inside(&shapes, tray).expect("slider track");
        let thumb_before_x = find_thumb_center_x(&shapes, track).expect("settled thumb circle");
        let bold_pos = find_bold_dot_center(&shapes, tray).expect("Bold preset dot inside tray");

        let before_size = app.session.pen(PenKind::FountainPen).size;
        assert!((before_size - 2.2).abs() < 0.2);

        let mut click_out = None;
        for pressed in [true, false] {
            time += 0.03;
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, viewport)),
                    time: Some(time),
                    predicted_dt: 0.03,
                    events: vec![
                        egui::Event::PointerMoved(bold_pos),
                        egui::Event::PointerButton {
                            pos: bold_pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |ui| app.show_ui(ui),
            );
            let shapes = out.shapes.clone();
            let root_delay = out
                .viewport_output
                .get(&egui::ViewportId::ROOT)
                .map(|o| o.repaint_delay)
                .unwrap_or_default();
            out.drop_without_applying_deltas();
            click_out = Some((shapes, root_delay));
        }
        let (click_shapes, root_delay) = click_out.expect("click output");
        assert!((app.session.pen(PenKind::FountainPen).size - 8.0).abs() < 0.05);
        assert!(
            root_delay <= std::time::Duration::from_millis(16),
            "preset click must schedule an immediate repaint"
        );
        let thumb_on_click_x =
            find_thumb_center_x(&click_shapes, track).expect("thumb on click frame");
        assert!(
            thumb_on_click_x > thumb_before_x + 1.0,
            "slider thumb must advance toward Bold on the click frame itself (before={thumb_before_x}, click={thumb_on_click_x})"
        );
    }

    fn tap_mobile_touch(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        viewport: Vec2,
        time: &mut f64,
        pos: egui::Pos2,
    ) {
        for (phase, pressed) in [
            (egui::TouchPhase::Start, true),
            (egui::TouchPhase::End, false),
        ] {
            *time += 0.04;
            let events = vec![
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(0),
                    id: egui::TouchId(1),
                    phase,
                    pos,
                    force: Some(1.0),
                },
            ];
            let _ = step_mobile_editor_frame(ctx, app, viewport, *time, 0.04, events);
        }
    }

    #[test]
    fn mobile_floating_dock_presets_toggle_survives_right_side_column_mirror() {
        let viewport = Vec2::new(390.0, 844.0);
        for (label, pos, custom_right) in [
            ("toolbar-left", ToolbarPosition::Left, false),
            ("toolbar-right", ToolbarPosition::Right, false),
            ("dock-dragged-right", ToolbarPosition::Left, true),
        ] {
            let mut app = make_phone_editor_app(390);
            crate::apply_toolbar_position(&mut app, pos);
            let mut ps = papercraft_doc::PenSettings::fountain_pen();
            ps.size = 7.5;
            app.session
                .execute(
                    "preset.save",
                    &json!({ "name": "FP · 7.5 pt", "settings": ps, "include_color": true }),
                )
                .unwrap();
            let ctx = egui::Context::default();
            let mut time = 0.0_f64;
            for _ in 0..10 {
                time += 0.04;
                let _ = step_mobile_editor_frame(&ctx, &mut app, viewport, time, 0.04, Vec::new());
            }
            if custom_right {
                // Drag the floating dock to the right half of the phone canvas.
                app.view.color_dock.custom_pos = Some(egui::pos2(320.0, 251.0));
                for _ in 0..16 {
                    time += 0.04;
                    let _ =
                        step_mobile_editor_frame(&ctx, &mut app, viewport, time, 0.04, Vec::new());
                }
            }
            let on_left = app.view.color_dock.presets_on_left;
            assert_eq!(
                on_left,
                pos == ToolbarPosition::Right || custom_right,
                "{label}: expected presets column side"
            );
            let dock = app.view.color_dock.last_rect;
            let toggle = dock_preset_toggle_btn_pos(dock, on_left);

            // Single touch tap must pin presets open on both sides (egui widget IDs must stay stable).
            tap_mobile_touch(&ctx, &mut app, viewport, &mut time, toggle);
            assert!(
                app.session.prefs.dock_presets_pinned,
                "{label}: presets toggle click was lost"
            );
            let shapes =
                step_mobile_editor_frame(&ctx, &mut app, viewport, time + 0.04, 0.04, Vec::new());
            time += 0.04;
            assert!(
                find_text_inside_rect(&shapes, app.view.color_dock.last_rect, "7.5 pt").is_some(),
                "{label}: pinned presets column must show saved preset"
            );

            // Tapping the toggle again unpins and collapses presets on both sides.
            let expanded = app.view.color_dock.last_rect;
            let toggle2 = dock_preset_toggle_btn_pos(expanded, on_left);
            tap_mobile_touch(&ctx, &mut app, viewport, &mut time, toggle2);
            assert!(
                !app.session.prefs.dock_presets_pinned,
                "{label}: presets toggle did not unpin"
            );
        }
    }

    fn run_overflow_test_frame(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        viewport: Vec2,
        time: &mut f64,
        events: Vec<egui::Event>,
    ) -> Vec<egui::epaint::ClippedShape> {
        *time += 0.04;
        let out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, viewport)),
                time: Some(*time),
                predicted_dt: 0.04,
                events,
                ..Default::default()
            },
            |ui| {
                let t = Tokens::for_prefs(&app.session.prefs);
                let _ = show_editor_chrome(app, ui, &t);
                show_overflow_popover(app, ui);
                crate::modal::show(app, ui);
            },
        );
        let shapes = out.shapes.clone();
        out.drop_without_applying_deltas();
        shapes
    }

    fn click_overflow_test_point(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        viewport: Vec2,
        time: &mut f64,
        pos: egui::Pos2,
    ) {
        run_overflow_test_frame(
            ctx,
            app,
            viewport,
            time,
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        run_overflow_test_frame(
            ctx,
            app,
            viewport,
            time,
            vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
    }

    fn run_overflow_frames(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        viewport: Vec2,
        time: &mut f64,
        count: usize,
    ) -> Vec<egui::epaint::ClippedShape> {
        let mut shapes = Vec::new();
        for _ in 0..count {
            shapes = run_overflow_test_frame(ctx, app, viewport, time, Vec::new());
        }
        shapes
    }

    fn assert_overflow_read_only_behavior(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        viewport: Vec2,
        time: &mut f64,
    ) {
        let popover_rect = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), viewport);
        app.session
            .execute(
                "theme.set",
                &json!({ "hidden_toolbar_tools": ["Eraser", "LaserPointer"] }),
            )
            .unwrap();
        set_editor_read_only(app, true);
        // Reveal the read-only toolbar so the user can open the overflow menu.
        app.view.motion.toolbar_auto_hide.pinned_by_click = true;
        app.view.motion.toolbar_auto_hide.reveal = 1.0;
        let _ = app
            .session
            .execute("tool.select", &json!({ "tool": "FountainPen" }));
        run_overflow_test_frame(ctx, app, viewport, time, Vec::new());
        let arrow3 = app
            .view
            .toolbar_overflow_popover_anchor
            .expect("overflow arrow in read-only")
            .center();
        click_overflow_test_point(ctx, app, viewport, time, arrow3);
        let mut pop_shapes = run_overflow_frames(ctx, app, viewport, time, 8);
        let ro_eraser = find_text_inside_rect(&pop_shapes, popover_rect, "Eraser")
            .expect("Eraser visible in read-only overflow menu");
        click_overflow_test_point(ctx, app, viewport, time, ro_eraser);
        assert_ne!(app.session.active_tool, ToolKind::Eraser);

        if !app.view.toolbar_overflow_popover_open {
            click_overflow_test_point(ctx, app, viewport, time, arrow3);
            pop_shapes = run_overflow_frames(ctx, app, viewport, time, 8);
        }
        let ro_laser = find_text_inside_rect(&pop_shapes, popover_rect, "Laser Pointer")
            .expect("Laser Pointer visible in read-only overflow menu");
        click_overflow_test_point(ctx, app, viewport, time, ro_laser);
        assert_eq!(app.session.active_tool, ToolKind::LaserPointer);
        assert!(!app.view.toolbar_overflow_popover_open);
    }

    #[test]
    fn overflow_arrow_opens_modal_when_empty_and_overflow_menu_when_tools_hidden() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
        app.view.pages_sidebar_open = false;
        app.view.inspector_open = false;

        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 800.0);
        let mut time = 0.0_f64;
        let popover_rect = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), viewport);

        // Warm frame and verify default state has no hidden tools.
        run_overflow_test_frame(&ctx, &mut app, viewport, &mut time, Vec::new());
        let arrow = app
            .view
            .toolbar_overflow_popover_anchor
            .expect("overflow arrow anchor")
            .center();
        assert!(app.session.prefs.hidden_toolbar_tools.is_empty());

        // 1. Clicking the arrow with nothing hidden directly opens the Customize Toolbar modal.
        click_overflow_test_point(&ctx, &mut app, viewport, &mut time, arrow);
        assert_eq!(
            app.view.active_modal,
            Some(crate::modal::ActiveModal::CustomizeToolbar)
        );
        assert!(!app.view.toolbar_overflow_popover_open);

        // Close modal and hide Eraser, LaserPointer, and Ruler via the engine command.
        crate::modal::close(&mut app);
        app.session
            .execute(
                "theme.set",
                &json!({ "hidden_toolbar_tools": ["Eraser", "LaserPointer", "Ruler"] }),
            )
            .unwrap();
        let mut full_w = 0.0_f32;
        let mut reduced_w = 0.0_f32;
        let full_prefs = papercraft_doc::UserStudioConfig::default();
        let _ = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, viewport)),
                ..Default::default()
            },
            |ui| {
                full_w = measure_center_zone(ui, &full_prefs);
                reduced_w = measure_center_zone(ui, &app.session.prefs);
            },
        );
        assert!(reduced_w < full_w);

        // 2. Clicking the arrow with hidden tools opens the overflow popover showing hidden items.
        run_overflow_test_frame(&ctx, &mut app, viewport, &mut time, Vec::new());
        let arrow2 = app
            .view
            .toolbar_overflow_popover_anchor
            .expect("overflow arrow anchor after hiding")
            .center();
        click_overflow_test_point(&ctx, &mut app, viewport, &mut time, arrow2);
        assert!(app.view.toolbar_overflow_popover_open);
        assert_eq!(app.view.active_modal, None);

        let pop_shapes = run_overflow_frames(&ctx, &mut app, viewport, &mut time, 8);
        assert!(find_text_inside_rect(&pop_shapes, popover_rect, "Tools").is_some());
        let eraser_pos = find_text_inside_rect(&pop_shapes, popover_rect, "Eraser")
            .expect("hidden Eraser in overflow menu");
        assert!(find_text_inside_rect(&pop_shapes, popover_rect, "Laser Pointer").is_some());
        assert!(find_text_inside_rect(&pop_shapes, popover_rect, "Ruler").is_some());
        assert!(find_text_inside_rect(&pop_shapes, popover_rect, "Customize Toolbar").is_some());

        // 3. Selecting a hidden tool from the overflow menu activates it and closes the popover.
        click_overflow_test_point(&ctx, &mut app, viewport, &mut time, eraser_pos);
        assert!(!app.view.toolbar_overflow_popover_open);
        assert_eq!(app.session.active_tool, ToolKind::Eraser);
        assert!(hidden_tool_is_active(&app));

        // 4. Reopening the overflow menu and clicking "Customize Toolbar" opens the modal.
        run_overflow_frames(&ctx, &mut app, viewport, &mut time, 8);
        click_overflow_test_point(&ctx, &mut app, viewport, &mut time, arrow2);
        assert!(app.view.toolbar_overflow_popover_open);
        let pop_shapes = run_overflow_frames(&ctx, &mut app, viewport, &mut time, 8);
        let customize_pos = find_text_inside_rect(&pop_shapes, popover_rect, "Customize Toolbar")
            .expect("Customize Toolbar button in overflow footer");
        click_overflow_test_point(&ctx, &mut app, viewport, &mut time, customize_pos);
        assert!(!app.view.toolbar_overflow_popover_open);
        assert_eq!(
            app.view.active_modal,
            Some(crate::modal::ActiveModal::CustomizeToolbar)
        );

        // 5. Clicking "Reset to Default" inside the modal restores all tools and accessories.
        let modal_shapes = run_overflow_frames(&ctx, &mut app, viewport, &mut time, 8);
        let reset_pos = find_text_inside_rect(&modal_shapes, popover_rect, "Reset to Default")
            .expect("Reset to Default button in modal footer");
        click_overflow_test_point(&ctx, &mut app, viewport, &mut time, reset_pos);
        assert!(app.session.prefs.hidden_toolbar_tools.is_empty());
        assert!(!hidden_tool_is_active(&app));
        crate::modal::close(&mut app);

        // 6. Read-Only mode keeps hidden Laser Pointer clickable while disabling hidden Eraser.
        assert_overflow_read_only_behavior(&ctx, &mut app, viewport, &mut time);

        // 7. Dividers omit empty groups cleanly and avoid splitting custom-ordered groups.
        assert_eq!(
            primary_dividers_for(&[
                ToolbarTool::Select,
                ToolbarTool::FountainPen,
                ToolbarTool::Shapes,
            ]),
            vec![0, 1]
        );
        assert_eq!(
            primary_dividers_for(&[ToolbarTool::Select, ToolbarTool::FountainPen]),
            vec![0]
        );
        assert_eq!(
            primary_dividers_for(&[
                ToolbarTool::Select,
                ToolbarTool::FountainPen,
                ToolbarTool::Text,
                ToolbarTool::Eraser,
                ToolbarTool::Shapes,
            ]),
            vec![0]
        );
    }

    fn run_sticky_tray_frames(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        viewport: Vec2,
        time: &mut f64,
        count: usize,
    ) -> Vec<egui::epaint::ClippedShape> {
        let mut shapes = Vec::new();
        for _ in 0..count {
            *time += 0.04;
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, viewport)),
                    time: Some(*time),
                    predicted_dt: 0.04,
                    ..Default::default()
                },
                |ui| {
                    let t = Tokens::for_prefs(&app.session.prefs);
                    let header_rect = show_editor_chrome(app, ui, &t);
                    let canvas_rect = egui::Rect::from_min_max(
                        egui::pos2(0.0, header_rect.bottom()),
                        egui::pos2(viewport.x, viewport.y),
                    );
                    app.view.last_tray_rect =
                        show_context_tray_in_rect(app, ui, header_rect, canvas_rect);
                },
            );
            shapes = out.shapes.clone();
            out.drop_without_applying_deltas();
        }
        shapes
    }

    fn assert_sticky_note_recolor_and_edit_flow(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        viewport: Vec2,
        time: &mut f64,
        idx: usize,
    ) {
        // 3. Recoloring via the floating color dock to a dark custom color flips default ink to light.
        let dark_custom = Color::from_hex("#1E2433").expect("dark custom hex");
        app.view.sticky_note_color_target = crate::StickyNoteColorTarget::Note;
        apply_sticky_note_color_from_dock_with_history(app, dark_custom, true);
        let updated = &app.session.doc.texts[idx];
        assert_eq!(
            updated
                .sticky_note
                .as_ref()
                .expect("sticky")
                .color
                .to_rgba8(),
            dark_custom.to_rgba8()
        );
        assert_eq!(
            updated.color.to_rgba8(),
            papercraft_doc::StickyNoteStyle::ideal_ink_color(dark_custom).to_rgba8()
        );

        // 4. Switching to Text channel changes only the ink color without touching card background.
        let gold = Color::from_hex("#FACC15").expect("gold hex");
        app.view.sticky_note_color_target = crate::StickyNoteColorTarget::Text;
        apply_sticky_note_color_from_dock_with_history(app, gold, true);
        let recolored_text = app.session.doc.texts[idx].clone();
        assert_eq!(recolored_text.color.to_rgba8(), gold.to_rgba8());
        assert_eq!(
            recolored_text
                .sticky_note
                .as_ref()
                .expect("sticky")
                .color
                .to_rgba8(),
            dark_custom.to_rgba8()
        );

        // 5. Editing uses the standard text formatting tray while keeping the sticky note color dock,
        //    and committing an empty sticky note preserves it on the page.
        crate::canvas::start_editing_text_item(app, idx, &recolored_text);
        assert!(matches!(
            context_tray_mode(app),
            Some(ContextTrayMode::TextInsert)
        ));
        assert!(matches!(
            color_dock_mode(app),
            Some(ColorDockMode::StickyNote { .. })
        ));
        let shapes = run_sticky_tray_frames(ctx, app, viewport, time, 8);
        let edit_tray_rect = app.view.last_tray_rect.expect("edit context tray visible");
        assert!(
            find_text_inside_rect(&shapes, edit_tray_rect, "Font").is_some(),
            "inline sticky note editing tray must show Font control"
        );
        assert!(
            find_text_inside_rect(&shapes, edit_tray_rect, "Size").is_some(),
            "inline sticky note editing tray must show Size control"
        );
        app.view.text_draft.clear();
        crate::canvas::commit_pending_text(app);
        assert_eq!(app.session.doc.texts.len(), 1);
        assert!(app.session.doc.texts[0].is_sticky_note());
    }

    #[test]
    fn sticky_note_mode_shows_pastel_context_tray_and_floating_color_dock_with_channels() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
        app.view.pages_sidebar_open = false;
        app.view.inspector_open = false;
        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 800.0);
        let mut time = 0.0_f64;

        // 1. Activating StickyNote tool enters insert mode, exposes pastel swatches in the
        //    floating context tray, and displays the standard floating color dock with Note/Text.
        toggle_sticky_note_tool(&mut app);
        assert!(app.view.sticky_note_insert_mode);
        assert!(matches!(
            context_tray_mode(&app),
            Some(ContextTrayMode::StickyNoteInsert)
        ));
        assert!(matches!(
            color_dock_mode(&app),
            Some(ColorDockMode::StickyNote { .. })
        ));
        assert!(is_sticky_note_color_context(&app));

        let shapes = run_sticky_tray_frames(&ctx, &mut app, viewport, &mut time, 8);
        let tray_rect = app
            .view
            .last_tray_rect
            .expect("sticky note context tray visible");
        assert!(tray_rect.width() > 200.0);
        assert!(app.view.color_dock.last_rect.is_positive());
        assert!(
            find_text_inside_rect(&shapes, app.view.color_dock.last_rect, "Note").is_some(),
            "floating color dock must expose Note channel toggle"
        );
        assert!(
            find_text_inside_rect(&shapes, app.view.color_dock.last_rect, "Text").is_some(),
            "floating color dock must expose Text channel toggle"
        );

        // 2. Picking a preset color updates the draft; inserting creates a blank sticky note.
        let mint = Color::from_hex("#B7F5A6").expect("mint hex");
        apply_sticky_note_bg_color(&mut app, mint, true);
        assert_eq!(app.view.sticky_note_color_draft.to_rgba8(), mint.to_rgba8());

        let idx = crate::canvas::insert_sticky_note_at(&mut app, Point::new(300.0, 300.0), false)
            .expect("insert sticky note");
        assert!(!app.view.sticky_note_insert_mode);
        assert_eq!(app.session.doc.texts[idx].text, "");
        assert_eq!(
            app.session.doc.texts[idx]
                .sticky_note
                .as_ref()
                .expect("sticky note style")
                .color
                .to_rgba8(),
            mint.to_rgba8()
        );
        assert!(matches!(
            context_tray_mode(&app),
            Some(ContextTrayMode::Selection(_))
        ));
        assert!(matches!(
            color_dock_mode(&app),
            Some(ColorDockMode::StickyNote { .. })
        ));
        let shapes = run_sticky_tray_frames(&ctx, &mut app, viewport, &mut time, 8);
        let sel_tray_rect = app
            .view
            .last_tray_rect
            .expect("selection context tray visible");
        assert!(
            find_text_inside_rect(&shapes, sel_tray_rect, "Text").is_some(),
            "selected sticky note tray must show standard text controls"
        );
        assert!(
            find_text_inside_rect(&shapes, app.view.color_dock.last_rect, "Note").is_some(),
            "floating color dock must keep Note channel toggle on selection"
        );

        assert_sticky_note_recolor_and_edit_flow(&ctx, &mut app, viewport, &mut time, idx);
    }

    #[test]
    fn insert_space_mode_shows_presets_dock_and_recolors_or_removes_selected_band() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        if app.session.doc.is_cover {
            app.session
                .execute("page.add", &json!({}))
                .expect("add content page");
        }
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
        app.view.pages_sidebar_open = false;
        app.view.inspector_open = false;

        toggle_insert_space_tool(&mut app);
        assert!(app.view.insert_space_mode);
        assert!(matches!(
            context_tray_mode(&app),
            Some(ContextTrayMode::InsertSpace)
        ));
        assert!(matches!(
            color_dock_mode(&app),
            Some(ColorDockMode::PageSpace { .. })
        ));
        assert!(is_page_space_color_context(&app));

        let orig_h = app.session.doc.height;
        let cream = Color::from_hex("#FDF6E7").expect("cream hex");
        let res = app
            .session
            .execute(
                "space.insert",
                &json!({ "y": 240.0, "height": 160.0, "color": cream }),
            )
            .expect("insert space band");
        let idx = res["spaceIndex"].as_u64().expect("spaceIndex") as usize;
        assert_eq!(app.session.doc.height, orig_h + 160);

        app.view.insert_space_mode = false;
        app.view.selected_space_index = Some(idx);
        let _ = app
            .session
            .execute("tool.select", &json!({ "tool": "Select" }));
        assert!(matches!(
            context_tray_mode(&app),
            Some(ContextTrayMode::SpaceSelection)
        ));
        assert!(matches!(
            color_dock_mode(&app),
            Some(ColorDockMode::PageSpace { .. })
        ));
        assert!(is_page_space_color_context(&app));

        let sky = Color::from_hex("#E0F2FE").expect("sky hex");
        apply_page_space_color_from_dock_with_history(&mut app, sky, true);
        assert_eq!(
            app.session.doc.page_spaces[idx].color.to_rgba8(),
            sky.to_rgba8()
        );

        app.session
            .execute("space.remove", &json!({ "index": idx }))
            .expect("remove space band");
        assert!(app.session.doc.page_spaces.is_empty());
        assert_eq!(app.session.doc.height, orig_h);
    }
}

//! Centered modal for customizing which editor tools and accessories stay visible on the
//! toolbar, dragging rows to reorder them, and moving optional items into the overflow menu.

use egui::{Color32, Margin, RichText, Sense, Stroke, Vec2};
use papercraft_doc::{
    ToolbarTool, UserStudioConfig, reorder_toolbar_tool_in_section,
    sanitize_enabled_optional_toolbar_tools, sanitize_hidden_toolbar_tools,
    sanitize_toolbar_tool_order,
};
use serde_json::json;

use crate::icons::{
    Icon, SwitchLayout, SwitchOption, paint_icon, paint_icon_styled, segmented_switch,
};
use crate::modal::{primary_action_button, secondary_action_button};
use crate::squircle::SquircleFrame;
use crate::theme::Tokens;
use crate::{PaperCraftApp, ToolbarCustomizeTab};

const ROW_MIN_HEIGHT: f32 = 46.0;
const ROW_ITEM_SPACING_X: f32 = 10.0;
const ACTION_DISC_RADIUS: f32 = 11.0;
const ACTION_HIT_SIZE: f32 = 28.0;
const HANDLE_HIT_SIZE: f32 = 28.0;
const HANDLE_ICON_DIM: f32 = 16.0;
const TOOL_ICON_DIM: f32 = 20.0;
const DRAG_THRESHOLD: f32 = 3.0;

/// Returns the semantic icon matching `tool` in the customization modal and overflow menu.
pub(crate) const fn tool_icon(tool: ToolbarTool) -> Icon {
    match tool {
        ToolbarTool::Select => Icon::Select,
        ToolbarTool::FountainPen => Icon::FountainPen,
        ToolbarTool::BallPen => Icon::BallPen,
        ToolbarTool::BrushPen => Icon::BrushPen,
        ToolbarTool::Pencil => Icon::Pencil,
        ToolbarTool::Highlighter => Icon::Highlighter,
        ToolbarTool::Eraser => Icon::Eraser,
        ToolbarTool::LaserPointer => Icon::LaserPointer,
        ToolbarTool::Text => Icon::Text,
        ToolbarTool::Shapes => Icon::ShapeTool,
        ToolbarTool::Ruler => Icon::Ruler,
        ToolbarTool::Image => Icon::Image,
        ToolbarTool::Stickers => Icon::Sticker,
        ToolbarTool::StickyNote => Icon::StickyNote,
        ToolbarTool::InsertSpace => Icon::InsertSpace,
        ToolbarTool::ShapeLine => Icon::LineShape,
        ToolbarTool::ShapeRectangle => Icon::RectangleShape,
        ToolbarTool::ShapeEllipse => Icon::EllipseShape,
        ToolbarTool::ShapeTriangle => Icon::TriangleShape,
        ToolbarTool::ShapeArrow => Icon::ArrowShape,
        ToolbarTool::ShapePolygon => Icon::PolygonShape,
    }
}

/// Dispatches the normalized hidden tool list through the headless engine command registry.
pub(crate) fn set_hidden_tools(app: &mut PaperCraftApp, hidden: Vec<ToolbarTool>) {
    let clean = sanitize_hidden_toolbar_tools(&hidden);
    let _ = app
        .session
        .execute("theme.set", &json!({ "hidden_toolbar_tools": clean }));
}

/// Dispatches the normalized list of enabled default-hidden optional tools through the engine.
pub(crate) fn set_enabled_optional_tools(app: &mut PaperCraftApp, enabled: Vec<ToolbarTool>) {
    let clean = sanitize_enabled_optional_toolbar_tools(&enabled);
    let _ = app.session.execute(
        "theme.set",
        &json!({ "enabled_optional_toolbar_tools": clean }),
    );
}

/// Dispatches the normalized toolbar tool order through the headless engine command registry.
pub(crate) fn set_tool_order(app: &mut PaperCraftApp, order: Vec<ToolbarTool>) {
    let clean = sanitize_toolbar_tool_order(&order);
    let _ = app
        .session
        .execute("theme.set", &json!({ "toolbar_tool_order": clean }));
}

/// Moves `tool` into the overflow menu if allowed by toolbar rules, toggles an optional
/// default-hidden item on/off, or restores a hidden tool to the main toolbar.
pub(crate) fn toggle_tool_visibility(app: &mut PaperCraftApp, tool: ToolbarTool) {
    if tool.is_default_hidden() {
        let mut enabled = app.session.prefs.enabled_optional_toolbar_tools_clean();
        if let Some(idx) = enabled.iter().position(|&item| item == tool) {
            enabled.remove(idx);
            if let Some(kind) = tool.shape_kind()
                && app.view.shape_insert_mode
                && app.view.selected_shape_kind == kind
                && app.view.shape_quick_tap_insert
            {
                app.view.shape_insert_mode = false;
                app.view.shape_quick_tap_insert = false;
                app.view.clear_shape_drag();
            }
        } else {
            enabled.push(tool);
        }
        set_enabled_optional_tools(app, enabled);
        return;
    }
    let mut hidden = app.session.prefs.hidden_toolbar_tools_clean();
    if let Some(idx) = hidden.iter().position(|&item| item == tool) {
        hidden.remove(idx);
        set_hidden_tools(app, hidden);
    } else if app.session.prefs.can_hide_toolbar_tool(tool) {
        hidden.push(tool);
        set_hidden_tools(app, hidden);
    }
}

/// Restores all tools and accessories to their default visibility and canonical order.
pub(crate) fn reset_toolbar_customization(app: &mut PaperCraftApp) {
    app.view.shape_quick_tap_insert = false;
    let _ = app.session.execute(
        "theme.set",
        &json!({
            "hidden_toolbar_tools": [],
            "enabled_optional_toolbar_tools": [],
            "toolbar_tool_order": [],
        }),
    );
}

#[cfg(test)]
pub(crate) fn reset_hidden_tools(app: &mut PaperCraftApp) {
    set_hidden_tools(app, Vec::new());
}

fn tab_tools_ordered(prefs: &UserStudioConfig, tab: ToolbarCustomizeTab) -> Vec<ToolbarTool> {
    match tab {
        ToolbarCustomizeTab::Tools => prefs.ordered_primary_tools(),
        ToolbarCustomizeTab::Accessories => prefs.ordered_accessories(),
        ToolbarCustomizeTab::Shapes => prefs.ordered_quick_shapes(),
    }
}

#[derive(Clone, Copy)]
enum RowAction {
    Hide,
    Show,
    EnableOptional,
    DisableOptional,
    LockedSelect,
    LockedLastPen,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CardSection {
    Visible,
    Hidden,
    DisabledOptional,
}

#[derive(Clone, Copy, Debug)]
struct ToolDragState {
    tab: ToolbarCustomizeTab,
    section: CardSection,
    tool: ToolbarTool,
    from_idx: usize,
    start_pos: egui::Pos2,
    active: bool,
    cancelled: bool,
}

#[derive(Clone, Copy, Debug)]
struct DragInputSnapshot {
    primary_pressed: bool,
    primary_down: bool,
    primary_released: bool,
    escape_pressed: bool,
    pointer_pos: Option<egui::Pos2>,
    press_origin: Option<egui::Pos2>,
}

impl DragInputSnapshot {
    fn capture(ui: &egui::Ui) -> Self {
        ui.input(|i| Self {
            primary_pressed: i.pointer.primary_pressed(),
            primary_down: i.pointer.primary_down(),
            primary_released: i.pointer.primary_released(),
            escape_pressed: i.key_pressed(egui::Key::Escape),
            pointer_pos: i.pointer.latest_pos().or_else(|| i.pointer.interact_pos()),
            press_origin: i.pointer.press_origin(),
        })
    }
}

enum CardAction {
    Toggle(ToolbarTool),
    Reorder {
        section: Vec<ToolbarTool>,
        tool: ToolbarTool,
        insert_idx: usize,
    },
}

struct RowLayoutInfo {
    tool: ToolbarTool,
    row_rect: egui::Rect,
    sep_above_y: Option<f32>,
}

struct ToolDropTarget {
    insert_idx: usize,
    indicator_y: f32,
}

fn drag_state_id() -> egui::Id {
    egui::Id::unique("papercraft_toolbar_customize_drag")
}

fn load_drag_state(
    ctx: &egui::Context,
    tab: ToolbarCustomizeTab,
    section: CardSection,
    tools: &[ToolbarTool],
    snap: &DragInputSnapshot,
) -> Option<ToolDragState> {
    let id = drag_state_id();
    let stored = ctx.data(|d| d.get_temp::<ToolDragState>(id))?;
    if stored.tab != tab || stored.section != section {
        return None;
    }
    if tools.len() < 2 || snap.primary_pressed || (!snap.primary_down && !snap.primary_released) {
        ctx.data_mut(|d| d.remove::<ToolDragState>(id));
        return None;
    }
    let mut ds = stored;
    if tools.get(ds.from_idx) != Some(&ds.tool) {
        let Some(new_idx) = tools.iter().position(|&t| t == ds.tool) else {
            ctx.data_mut(|d| d.remove::<ToolDragState>(id));
            return None;
        };
        ds.from_idx = new_idx;
    }
    if snap.escape_pressed {
        ds.cancelled = true;
        ds.active = false;
        ctx.stop_dragging();
        ctx.data_mut(|d| d.insert_temp(id, ds));
        return Some(ds);
    }
    if ds.cancelled {
        ds.active = false;
        ctx.data_mut(|d| d.insert_temp(id, ds));
        return Some(ds);
    }
    if !ds.active
        && (snap.primary_down || snap.primary_released)
        && let Some(pos) = snap.pointer_pos
        && pos.distance(ds.start_pos) >= DRAG_THRESHOLD
    {
        ds.active = true;
    }
    ctx.data_mut(|d| d.insert_temp(id, ds));
    Some(ds)
}

fn compute_tool_drop_target(rows: &[RowLayoutInfo], pointer_y: f32) -> Option<ToolDropTarget> {
    let first = rows.first()?;
    let last = rows.last()?;
    let min_idx = usize::from(first.tool.is_locked());
    for (idx, row) in rows.iter().enumerate() {
        if idx < min_idx {
            continue;
        }
        if pointer_y < row.row_rect.center().y {
            let indicator_y = row.sep_above_y.unwrap_or_else(|| row.row_rect.top() - 1.0);
            return Some(ToolDropTarget {
                insert_idx: idx,
                indicator_y,
            });
        }
    }
    Some(ToolDropTarget {
        insert_idx: rows.len(),
        indicator_y: last.row_rect.bottom() + 2.0,
    })
}

fn effective_reorder_idx(from_idx: usize, insert_idx: usize) -> usize {
    if insert_idx > from_idx {
        insert_idx.saturating_sub(1)
    } else {
        insert_idx
    }
}

fn paint_row_action_button(
    ui: &mut egui::Ui,
    tool: ToolbarTool,
    action: RowAction,
    t: &Tokens,
) -> egui::Response {
    let interactive = matches!(
        action,
        RowAction::Hide | RowAction::Show | RowAction::EnableOptional | RowAction::DisableOptional
    );
    let sense = if interactive {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(ACTION_HIT_SIZE), sense);
    let hovered = resp.hovered() && interactive;
    let action_kind_tag = u8::from(matches!(
        action,
        RowAction::Show | RowAction::EnableOptional
    ));
    let hover_t = crate::motion::hover_factor(
        ui.ctx(),
        ui.make_persistent_id(("toolbar_customize_action", tool, action_kind_tag)),
        hovered,
    );
    let center = rect.center();
    let p = ui.painter();

    match action {
        RowAction::Hide | RowAction::DisableOptional => {
            let base = Color32::from_rgb(0xDC, 0x26, 0x26);
            let hover = Color32::from_rgb(0xB9, 0x1C, 0x1C);
            let fill = crate::motion::lerp_color(base, hover, hover_t);
            crate::toolbar::paint_aa_disc(p, center, ACTION_DISC_RADIUS, fill);
            let ir = egui::Rect::from_center_size(center, Vec2::splat(13.0));
            paint_icon(p, ir, Icon::Minus, Color32::WHITE);
            let tip = if matches!(action, RowAction::DisableOptional) {
                format!("Disable {} and remove it from the toolbar", tool.label())
            } else {
                format!("Hide {} and move it to the overflow menu", tool.label())
            };
            resp.on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(tip)
        }
        RowAction::Show | RowAction::EnableOptional => {
            let base = Color32::from_rgb(0x04, 0x78, 0x57);
            let hover = Color32::from_rgb(0x06, 0x5F, 0x46);
            let fill = crate::motion::lerp_color(base, hover, hover_t);
            crate::toolbar::paint_aa_disc(p, center, ACTION_DISC_RADIUS, fill);
            let ir = egui::Rect::from_center_size(center, Vec2::splat(13.0));
            paint_icon(p, ir, Icon::Plus, Color32::WHITE);
            let tip = if matches!(action, RowAction::EnableOptional) {
                format!("Enable {} and show it on the toolbar", tool.label())
            } else {
                format!("Show {} on the toolbar", tool.label())
            };
            resp.on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(tip)
        }
        RowAction::LockedSelect | RowAction::LockedLastPen => {
            let fill = if t.is_dark { t.toolbar_bg } else { t.field_bg };
            crate::toolbar::paint_aa_disc(p, center, ACTION_DISC_RADIUS, fill);
            crate::toolbar::paint_aa_ring(p, center, ACTION_DISC_RADIUS, 1.0, t.border);
            let ir = egui::Rect::from_center_size(center, Vec2::splat(12.0));
            paint_icon(p, ir, Icon::Lock, t.icon_fg_muted);
            let tip = match action {
                RowAction::LockedSelect => "Select is always visible and stays first.",
                _ => "At least one pen type must stay visible in the toolbar.",
            };
            resp.on_hover_text(tip)
        }
    }
}

fn paint_drag_handle(
    ui: &mut egui::Ui,
    tool: ToolbarTool,
    draggable: bool,
    is_dragging_self: bool,
    other_drag_active: bool,
    t: &Tokens,
) -> Option<egui::Response> {
    if !draggable {
        ui.allocate_exact_size(Vec2::splat(HANDLE_HIT_SIZE), Sense::hover());
        return None;
    }
    let (rect, resp) =
        ui.allocate_exact_size(Vec2::splat(HANDLE_HIT_SIZE), Sense::click_and_drag());
    #[cfg(test)]
    ui.ctx().data_mut(|d| {
        d.insert_temp(egui::Id::unique(("test_toolbar_handle_rect", tool)), rect);
    });
    let hovered = !other_drag_active && resp.hovered();
    let hover_t = crate::motion::hover_factor(
        ui.ctx(),
        ui.make_persistent_id(("toolbar_customize_handle", tool)),
        hovered,
    );
    let bg = if is_dragging_self {
        t.accent_soft
    } else if hover_t > 0.01 {
        crate::motion::lerp_color(Color32::TRANSPARENT, t.header_control_hover, hover_t)
    } else {
        Color32::TRANSPARENT
    };
    if bg.a() > 0 {
        crate::squircle::paint_squircle_filled(ui.painter(), rect, 7.0, bg);
    }
    let icon_color = if is_dragging_self {
        t.accent
    } else {
        crate::motion::lerp_color(t.icon_fg_muted, t.icon_fg, hover_t)
    };
    let ir = egui::Rect::from_center_size(rect.center(), Vec2::splat(HANDLE_ICON_DIM));
    paint_icon(ui.painter(), ir, Icon::GripVertical, icon_color);
    let resp = if is_dragging_self {
        resp.on_hover_cursor(egui::CursorIcon::Grabbing)
    } else if other_drag_active {
        resp
    } else {
        resp.on_hover_cursor(egui::CursorIcon::Grab)
            .on_hover_text(format!("Drag to reorder {}", tool.label()))
    };
    Some(resp)
}

struct DragOverlaySpec {
    tool: ToolbarTool,
    card_inner: egui::Rect,
    source_height: f32,
    pointer_y: f32,
    drop_indicator_y: Option<f32>,
}

fn paint_drag_overlay(ctx: &egui::Context, spec: DragOverlaySpec, t: &Tokens) {
    let DragOverlaySpec {
        tool,
        card_inner,
        source_height,
        pointer_y,
        drop_indicator_y,
    } = spec;
    let card_x = card_inner.x_range();
    let card_y = card_inner.y_range();
    let overlay = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Tooltip,
        egui::Id::unique("papercraft_toolbar_customize_drag_overlay"),
    ));
    if let Some(line_y) = drop_indicator_y {
        let x0 = card_x.min + 2.0;
        let x1 = card_x.max - 2.0;
        overlay.hline(
            egui::Rangef::new(x0, x1),
            line_y,
            Stroke::new(2.0, t.accent),
        );
        crate::toolbar::paint_aa_disc(&overlay, egui::pos2(x0, line_y), 3.5, t.accent);
        crate::toolbar::paint_aa_disc(&overlay, egui::pos2(x1, line_y), 3.5, t.accent);
    }

    let ghost_h = source_height.max(ROW_MIN_HEIGHT);
    let ghost_top = (pointer_y - ghost_h * 0.5).clamp(
        card_y.min - 8.0,
        (card_y.max - ghost_h + 8.0).max(card_y.min - 8.0),
    );
    let ghost_rect = egui::Rect::from_min_max(
        egui::pos2(card_x.min, ghost_top),
        egui::pos2(card_x.max, ghost_top + ghost_h),
    );
    let shadow = egui::Shadow {
        offset: [0, 4],
        blur: 14,
        spread: 0,
        color: Color32::from_black_alpha(if t.is_dark { 120 } else { 36 }),
    };
    overlay.add(shadow.as_shape(ghost_rect, egui::CornerRadius::same(10)));
    crate::squircle::paint_squircle_filled(
        &overlay,
        ghost_rect,
        10.0,
        t.panel_bg.gamma_multiply(0.97),
    );
    crate::squircle::paint_squircle_stroke(&overlay, ghost_rect, 10.0, Stroke::new(1.25, t.accent));

    let icon_center_x =
        ghost_rect.left() + 12.0 + ACTION_HIT_SIZE + ROW_ITEM_SPACING_X + TOOL_ICON_DIM * 0.5;
    let icon_rect = egui::Rect::from_center_size(
        egui::pos2(icon_center_x, ghost_rect.center().y),
        Vec2::splat(TOOL_ICON_DIM),
    );
    paint_icon_styled(&overlay, icon_rect, tool_icon(tool), t.icon_fg, false, None);

    let text_x = icon_rect.right() + ROW_ITEM_SPACING_X;
    let galley = overlay.layout_no_wrap(
        tool.label().to_string(),
        egui::FontId::proportional(13.0),
        t.text,
    );
    overlay.galley(
        egui::pos2(text_x, ghost_rect.center().y - galley.size().y * 0.5),
        galley,
        t.text,
    );

    let handle_center = egui::pos2(
        ghost_rect.right() - HANDLE_HIT_SIZE * 0.5,
        ghost_rect.center().y,
    );
    let handle_bg = egui::Rect::from_center_size(handle_center, Vec2::splat(HANDLE_HIT_SIZE));
    crate::squircle::paint_squircle_filled(&overlay, handle_bg, 7.0, t.accent_soft);
    let handle_ir = egui::Rect::from_center_size(handle_center, Vec2::splat(HANDLE_ICON_DIM));
    paint_icon(&overlay, handle_ir, Icon::GripVertical, t.accent);
}

fn draw_section_label(ui: &mut egui::Ui, text: &str, t: &Tokens) {
    ui.label(RichText::new(text).size(11.0).strong().color(t.text_muted));
}

struct RowRenderSpec {
    tool: ToolbarTool,
    action: RowAction,
    draggable: bool,
    is_dragging_self: bool,
    other_drag_active: bool,
}

struct RowRenderOutput {
    toggled: bool,
    row_rect: egui::Rect,
    handle_resp: Option<egui::Response>,
}

fn draw_tool_row(ui: &mut egui::Ui, spec: RowRenderSpec, t: &Tokens) -> RowRenderOutput {
    let mut toggled = false;
    let mut handle_resp = None;
    let bg_slot = if spec.is_dragging_self {
        Some(ui.painter().add(egui::Shape::Noop))
    } else {
        None
    };

    let row_resp = ui.horizontal(|ui| {
        ui.set_min_height(ROW_MIN_HEIGHT);
        ui.spacing_mut().item_spacing.x = ROW_ITEM_SPACING_X;
        let action_resp = paint_row_action_button(ui, spec.tool, spec.action, t);
        if action_resp.clicked()
            && matches!(
                spec.action,
                RowAction::Hide
                    | RowAction::Show
                    | RowAction::EnableOptional
                    | RowAction::DisableOptional
            )
        {
            toggled = true;
        }

        let (icon_rect, _) = ui.allocate_exact_size(Vec2::splat(TOOL_ICON_DIM), Sense::hover());
        paint_icon_styled(
            ui.painter(),
            icon_rect,
            tool_icon(spec.tool),
            t.icon_fg,
            false,
            None,
        );

        let text_w = (ui.available_width() - HANDLE_HIT_SIZE - ROW_ITEM_SPACING_X).max(40.0);
        ui.vertical(|ui| {
            ui.set_min_width(text_w);
            ui.set_max_width(text_w);
            ui.spacing_mut().item_spacing.y = 1.0;
            ui.add(
                egui::Label::new(
                    RichText::new(spec.tool.label())
                        .size(13.0)
                        .strong()
                        .color(t.text),
                )
                .truncate(),
            );
            ui.add(
                egui::Label::new(
                    RichText::new(spec.tool.description())
                        .size(11.0)
                        .color(t.text_muted),
                )
                .wrap(),
            );
        });

        handle_resp = paint_drag_handle(
            ui,
            spec.tool,
            spec.draggable,
            spec.is_dragging_self,
            spec.other_drag_active,
            t,
        );
    });

    let row_rect = row_resp.response.rect;
    if let Some(slot) = bg_slot {
        let mut rect = row_rect;
        rect.min.x -= 4.0;
        rect.max.x += 4.0;
        let radius = 8.0_f32.min(rect.height() * 0.5).min(rect.width() * 0.5);
        let shape = if radius > 0.0 {
            egui::Shape::rect_filled(
                rect,
                egui::CornerRadius::same(radius.round() as u8),
                t.accent_soft.gamma_multiply(0.45),
            )
        } else {
            egui::Shape::Noop
        };
        ui.painter().set(slot, shape);
    }

    RowRenderOutput {
        toggled,
        row_rect,
        handle_resp,
    }
}

fn draw_tool_card(
    ui: &mut egui::Ui,
    tab: ToolbarCustomizeTab,
    tools: &[ToolbarTool],
    section: CardSection,
    visible_pen_count: usize,
    t: &Tokens,
) -> Option<CardAction> {
    let ctx = ui.ctx().clone();
    let snap = DragInputSnapshot::capture(ui);
    let mut drag_state = load_drag_state(&ctx, tab, section, tools, &snap);
    let other_card_drag = ctx
        .data(|d| d.get_temp::<ToolDragState>(drag_state_id()))
        .is_some_and(|ds| ds.active && !ds.cancelled && (ds.tab != tab || ds.section != section));
    let reorderable_count = tools.iter().filter(|tool| !tool.is_locked()).count();
    let can_reorder_card = section != CardSection::DisabledOptional && reorderable_count >= 2;
    let active_drag_tool = drag_state
        .filter(|ds| ds.active && !ds.cancelled)
        .map(|ds| ds.tool);

    let mut card_action = None;
    let mut rows: Vec<RowLayoutInfo> = Vec::with_capacity(tools.len());

    let frame_resp = SquircleFrame::new()
        .fill(t.panel_bg)
        .stroke(Stroke::new(1.0, t.border))
        .corner_radius(14)
        .inner_margin(Margin::symmetric(12, 4))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 0.0;
            for (idx, &tool) in tools.iter().enumerate() {
                let sep_above_y = if idx > 0 {
                    let (sep_rect, _) = ui
                        .allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
                    ui.painter().hline(
                        sep_rect.x_range(),
                        sep_rect.center().y,
                        Stroke::new(1.0, t.border.gamma_multiply(0.6)),
                    );
                    Some(sep_rect.center().y)
                } else {
                    None
                };
                let action = match section {
                    CardSection::Hidden => RowAction::Show,
                    CardSection::DisabledOptional => RowAction::EnableOptional,
                    CardSection::Visible if tool.is_locked() => RowAction::LockedSelect,
                    CardSection::Visible if tool.is_pen() && visible_pen_count <= 1 => {
                        RowAction::LockedLastPen
                    }
                    CardSection::Visible if tool.is_default_hidden() => RowAction::DisableOptional,
                    CardSection::Visible => RowAction::Hide,
                };
                let draggable = can_reorder_card && !tool.is_locked();
                let is_dragging_self = active_drag_tool == Some(tool);
                let out = draw_tool_row(
                    ui,
                    RowRenderSpec {
                        tool,
                        action,
                        draggable,
                        is_dragging_self,
                        other_drag_active: other_card_drag
                            || (active_drag_tool.is_some() && !is_dragging_self),
                    },
                    t,
                );
                if out.toggled && active_drag_tool.is_none() {
                    card_action = Some(CardAction::Toggle(tool));
                }
                if draggable
                    && drag_state.is_none()
                    && !other_card_drag
                    && !snap.escape_pressed
                    && snap.primary_down
                    && let Some(handle_resp) = out.handle_resp
                    && (handle_resp.drag_started() || handle_resp.is_pointer_button_down_on())
                {
                    let start_pos = snap
                        .press_origin
                        .or(snap.pointer_pos)
                        .unwrap_or_else(|| handle_resp.rect.center());
                    let active = handle_resp.drag_started()
                        || snap
                            .pointer_pos
                            .is_some_and(|pos| pos.distance(start_pos) >= DRAG_THRESHOLD);
                    let next = ToolDragState {
                        tab,
                        section,
                        tool,
                        from_idx: idx,
                        start_pos,
                        active,
                        cancelled: false,
                    };
                    ctx.data_mut(|d| d.insert_temp(drag_state_id(), next));
                    drag_state = Some(next);
                }
                rows.push(RowLayoutInfo {
                    tool,
                    row_rect: out.row_rect,
                    sep_above_y,
                });
            }
        });

    if let Some(ds) = drag_state {
        let pointer_y = snap.pointer_pos.map_or(ds.start_pos.y, |p| p.y);
        let drop_target = compute_tool_drop_target(&rows, pointer_y);
        if snap.primary_released {
            if ds.active
                && !ds.cancelled
                && let Some(target) = drop_target
                && effective_reorder_idx(ds.from_idx, target.insert_idx) != ds.from_idx
            {
                card_action = Some(CardAction::Reorder {
                    section: tools.to_vec(),
                    tool: ds.tool,
                    insert_idx: target.insert_idx,
                });
            }
            ctx.data_mut(|d| d.remove::<ToolDragState>(drag_state_id()));
        } else if ds.active && !ds.cancelled {
            ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
            let card_inner = frame_resp.response.rect.shrink2(Vec2::new(12.0, 4.0));
            let indicator_y = drop_target
                .filter(|target| {
                    effective_reorder_idx(ds.from_idx, target.insert_idx) != ds.from_idx
                })
                .map(|target| target.indicator_y);
            let source_height = rows
                .get(ds.from_idx)
                .map_or(ROW_MIN_HEIGHT, |r| r.row_rect.height());
            paint_drag_overlay(
                &ctx,
                DragOverlaySpec {
                    tool: ds.tool,
                    card_inner,
                    source_height,
                    pointer_y,
                    drop_indicator_y: indicator_y,
                },
                t,
            );
        }
    }

    card_action
}

pub(crate) fn render_body(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) -> bool {
    let tab = app.view.toolbar_customize_tab;
    let active_idx = match tab {
        ToolbarCustomizeTab::Tools => 0,
        ToolbarCustomizeTab::Accessories => 1,
        ToolbarCustomizeTab::Shapes => 2,
    };
    let hidden = app.session.prefs.hidden_toolbar_tools_clean();
    let enabled_optional = app.session.prefs.enabled_optional_toolbar_tools_clean();
    let hidden_tools_count = ToolbarTool::PRIMARY_TOOLS
        .iter()
        .filter(|tool| hidden.contains(tool))
        .count();
    let hidden_acc_count = ToolbarTool::ACCESSORIES
        .iter()
        .filter(|tool| hidden.contains(tool))
        .count();
    let enabled_shapes_count = ToolbarTool::QUICK_SHAPES
        .iter()
        .filter(|tool| enabled_optional.contains(tool))
        .count();
    let tools_tab_label = if hidden_tools_count > 0 {
        format!("Tools ({hidden_tools_count} hidden)")
    } else {
        "Tools".to_string()
    };
    let acc_tab_label = if hidden_acc_count > 0 {
        format!("Accessories ({hidden_acc_count} hidden)")
    } else {
        "Accessories".to_string()
    };
    let shapes_tab_label = if enabled_shapes_count > 0 {
        format!("Shapes ({enabled_shapes_count} on)")
    } else {
        "Shapes".to_string()
    };
    let options = [
        SwitchOption::new(
            Some(Icon::Edit),
            Some(&tools_tab_label),
            "Show, hide, or reorder the selector, pen types, eraser, laser pointer, text box, and shapes",
            true,
        ),
        SwitchOption::new(
            Some(Icon::Ruler),
            Some(&acc_tab_label),
            "Show, hide, or reorder sticky notes, insert space, the ruler, image insertion, and stickers & elements",
            true,
        ),
        SwitchOption::new(
            Some(Icon::QuickShapes),
            Some(&shapes_tab_label),
            "Show, hide, or reorder individual geometric shapes (line, rectangle, ellipse, triangle, arrow, polygon) directly on the toolbar — off by default",
            true,
        ),
    ];
    if let (Some(idx), _) = segmented_switch(
        ui,
        "toolbar_customize_tabs",
        &options,
        Some(active_idx),
        SwitchLayout::EqualWidth,
        t,
    ) {
        let next_tab = match idx {
            0 => ToolbarCustomizeTab::Tools,
            1 => ToolbarCustomizeTab::Accessories,
            _ => ToolbarCustomizeTab::Shapes,
        };
        if next_tab != app.view.toolbar_customize_tab {
            ui.ctx()
                .data_mut(|d| d.remove::<ToolDragState>(drag_state_id()));
            app.view.toolbar_customize_tab = next_tab;
        }
    }

    ui.add_space(10.0);

    let active_tab = app.view.toolbar_customize_tab;
    let items = tab_tools_ordered(&app.session.prefs, active_tab);
    let visible: Vec<ToolbarTool> = items
        .iter()
        .copied()
        .filter(|tool| {
            if tool.is_locked() {
                true
            } else if tool.is_default_hidden() {
                enabled_optional.contains(tool)
            } else {
                !hidden.contains(tool)
            }
        })
        .collect();
    let hidden_in_tab: Vec<ToolbarTool> = items
        .iter()
        .copied()
        .filter(|tool| !tool.is_locked() && !tool.is_default_hidden() && hidden.contains(tool))
        .collect();
    let disabled_optional: Vec<ToolbarTool> = items
        .iter()
        .copied()
        .filter(|tool| tool.is_default_hidden() && !enabled_optional.contains(tool))
        .collect();
    let visible_pen_count = ToolbarTool::PENS
        .iter()
        .filter(|pen| !hidden.contains(pen))
        .count();

    draw_section_label(ui, &format!("VISIBLE IN TOOLBAR ({})", visible.len()), t);
    ui.add_space(4.0);
    let mut pending_action = if active_tab == ToolbarCustomizeTab::Shapes && visible.is_empty() {
        SquircleFrame::new()
            .fill(t.panel_bg.gamma_multiply(0.65))
            .stroke(Stroke::new(1.0, t.border.gamma_multiply(0.75)))
            .corner_radius(12)
            .inner_margin(Margin::symmetric(12, 10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    RichText::new(
                        "No geometric shapes on the toolbar yet — click the plus button on any shape below to add it directly to the toolbar.",
                    )
                    .size(11.5)
                    .color(t.text_muted),
                );
            });
        None
    } else {
        draw_tool_card(
            ui,
            active_tab,
            &visible,
            CardSection::Visible,
            visible_pen_count,
            t,
        )
    };

    ui.add_space(12.0);
    if active_tab == ToolbarCustomizeTab::Shapes {
        draw_section_label(
            ui,
            &format!("OFF BY DEFAULT ({})", disabled_optional.len()),
            t,
        );
        ui.add_space(4.0);
        if disabled_optional.is_empty() {
            SquircleFrame::new()
                .fill(t.panel_bg.gamma_multiply(0.65))
                .stroke(Stroke::new(1.0, t.border.gamma_multiply(0.75)))
                .corner_radius(12)
                .inner_margin(Margin::symmetric(12, 10))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(
                        RichText::new(
                            "All geometric shapes are shown on the toolbar — click the minus button on any shape above to turn it off.",
                        )
                        .size(11.5)
                        .color(t.text_muted),
                    );
                });
        } else if let Some(action) = draw_tool_card(
            ui,
            active_tab,
            &disabled_optional,
            CardSection::DisabledOptional,
            visible_pen_count,
            t,
        ) {
            pending_action = Some(action);
        }
    } else {
        draw_section_label(
            ui,
            &format!("HIDDEN IN OVERFLOW MENU ({})", hidden_in_tab.len()),
            t,
        );
        ui.add_space(4.0);
        if hidden_in_tab.is_empty() {
            SquircleFrame::new()
                .fill(t.panel_bg.gamma_multiply(0.65))
                .stroke(Stroke::new(1.0, t.border.gamma_multiply(0.75)))
                .corner_radius(12)
                .inner_margin(Margin::symmetric(12, 10))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(
                        RichText::new(
                            "No hidden items in this section — click the minus button on any optional tool above to move it into the overflow menu.",
                        )
                        .size(11.5)
                        .color(t.text_muted),
                    );
                });
        } else if let Some(action) = draw_tool_card(
            ui,
            active_tab,
            &hidden_in_tab,
            CardSection::Hidden,
            visible_pen_count,
            t,
        ) {
            pending_action = Some(action);
        }
    }

    if let Some(action) = pending_action {
        match action {
            CardAction::Toggle(tool) => toggle_tool_visibility(app, tool),
            CardAction::Reorder {
                section,
                tool,
                insert_idx,
            } => {
                let next_order = reorder_toolbar_tool_in_section(
                    &app.session.prefs.toolbar_tool_order,
                    &section,
                    tool,
                    insert_idx,
                );
                set_tool_order(app, next_order);
            }
        }
    }

    ui.add_space(8.0);
    let note = match active_tab {
        ToolbarCustomizeTab::Tools => {
            "Select is always visible and stays first, and at least one pen type must stay visible. Drag the grip handle on the right to reorder items, or click minus to move optional ones to the overflow menu."
        }
        ToolbarCustomizeTab::Accessories => {
            "Drag the grip handle on the right to reorder accessories, or hide them into the overflow menu behind the arrow on the right of the toolbar."
        }
        ToolbarCustomizeTab::Shapes => {
            "Every geometric shape is off by default. Click plus to pin individual shapes directly on the toolbar for quick tap-to-drop or drag-to-draw placement, drag handles to reorder them, or click minus to turn them off."
        }
    };
    ui.add(egui::Label::new(RichText::new(note).size(11.0).color(t.text_muted)).wrap());

    false
}

pub(crate) fn render_footer(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) -> bool {
    let mut should_close = false;
    let has_custom = !app.session.prefs.hidden_toolbar_tools_clean().is_empty()
        || !app
            .session
            .prefs
            .enabled_optional_toolbar_tools_clean()
            .is_empty()
        || !app.session.prefs.toolbar_tool_order.is_empty();
    ui.horizontal(|ui| {
        if secondary_action_button(ui, "Reset to Default", has_custom, t)
            .on_hover_text("Restore every tool and accessory to its default visibility and order")
            .clicked()
        {
            reset_toolbar_customization(app);
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if primary_action_button(ui, "Done", true, t).clicked() {
                should_close = true;
            }
        });
    });
    should_close
}

#[cfg(test)]
mod tests {
    use papercraft_doc::ToolbarTool;

    use super::*;

    fn test_app() -> PaperCraftApp {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        crate::modal::open(&mut app, crate::modal::ActiveModal::CustomizeToolbar);
        app
    }

    fn run_modal_frame(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        time: &mut f64,
        events: Vec<egui::Event>,
    ) -> Vec<egui::epaint::ClippedShape> {
        *time += 1.0 / 60.0;
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                Vec2::new(1280.0, 960.0),
            )),
            time: Some(*time),
            events,
            ..Default::default()
        };
        let out = ctx.run_ui(raw, |ui| {
            crate::modal::show(app, ui);
        });
        let shapes = out.shapes.clone();
        out.drop_without_applying_deltas();
        shapes
    }

    fn find_label_pos(shapes: &[egui::epaint::ClippedShape], label: &str) -> Option<egui::Rect> {
        for clipped in shapes {
            if let egui::Shape::Text(text) = &clipped.shape
                && text.galley.text() == label
            {
                return Some(egui::Rect::from_min_size(text.pos, text.galley.size()));
            }
        }
        None
    }

    fn clear_recorded_handles(ctx: &egui::Context) {
        ctx.data_mut(|d| {
            for &tool in ToolbarTool::ALL {
                d.remove::<egui::Rect>(egui::Id::unique(("test_toolbar_handle_rect", tool)));
            }
        });
    }

    fn recorded_handle_rect(ctx: &egui::Context, tool: ToolbarTool) -> Option<egui::Rect> {
        ctx.data(|d| d.get_temp::<egui::Rect>(egui::Id::unique(("test_toolbar_handle_rect", tool))))
    }

    fn perform_drag(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        time: &mut f64,
        from: egui::Pos2,
        to: egui::Pos2,
        cancel_with_escape: bool,
    ) -> Vec<egui::epaint::ClippedShape> {
        let _ = run_modal_frame(ctx, app, time, vec![egui::Event::PointerMoved(from)]);
        let _ = run_modal_frame(
            ctx,
            app,
            time,
            vec![egui::Event::PointerButton {
                pos: from,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        let mid = egui::pos2(from.x, (from.y + to.y) * 0.5);
        let _ = run_modal_frame(ctx, app, time, vec![egui::Event::PointerMoved(mid)]);
        let mut events = vec![egui::Event::PointerMoved(to)];
        if cancel_with_escape {
            events.push(egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            });
        }
        let drag_shapes = run_modal_frame(ctx, app, time, events);
        let _ = run_modal_frame(
            ctx,
            app,
            time,
            vec![egui::Event::PointerButton {
                pos: to,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        drag_shapes
    }

    #[test]
    fn customize_toolbar_modal_renders_and_enforces_select_and_one_pen() {
        for theme in [
            papercraft_doc::UiTheme::Light,
            papercraft_doc::UiTheme::Dark,
        ] {
            let mut app = test_app();
            app.session.prefs.theme = theme;
            let ctx = egui::Context::default();
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(1280.0, 800.0),
                )),
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                crate::modal::show(&mut app, ui);
            });
            assert!(!out.shapes.is_empty());
            out.drop_without_applying_deltas();

            // Select can never be hidden.
            toggle_tool_visibility(&mut app, ToolbarTool::Select);
            assert!(
                app.session
                    .prefs
                    .is_toolbar_tool_visible(ToolbarTool::Select)
            );

            // Hide every pen except FountainPen; attempting to hide FountainPen must be blocked.
            for &pen in &[
                ToolbarTool::BallPen,
                ToolbarTool::BrushPen,
                ToolbarTool::Pencil,
                ToolbarTool::Highlighter,
            ] {
                toggle_tool_visibility(&mut app, pen);
            }
            assert_eq!(app.session.prefs.visible_pen_count(), 1);
            assert!(
                app.session
                    .prefs
                    .is_toolbar_tool_visible(ToolbarTool::FountainPen)
            );
            toggle_tool_visibility(&mut app, ToolbarTool::FountainPen);
            assert_eq!(app.session.prefs.visible_pen_count(), 1);
            assert!(
                app.session
                    .prefs
                    .is_toolbar_tool_visible(ToolbarTool::FountainPen)
            );

            // Switch to Accessories tab and render cleanly with a hidden accessory.
            app.view.toolbar_customize_tab = ToolbarCustomizeTab::Accessories;
            toggle_tool_visibility(&mut app, ToolbarTool::Ruler);
            assert!(
                !app.session
                    .prefs
                    .is_toolbar_tool_visible(ToolbarTool::Ruler)
            );
            let raw2 = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(1280.0, 800.0),
                )),
                ..Default::default()
            };
            let out2 = ctx.run_ui(raw2, |ui| {
                crate::modal::show(&mut app, ui);
            });
            assert!(!out2.shapes.is_empty());
            out2.drop_without_applying_deltas();

            // Toggling a hidden tool restores it; reset restores everything.
            toggle_tool_visibility(&mut app, ToolbarTool::Ruler);
            assert!(
                app.session
                    .prefs
                    .is_toolbar_tool_visible(ToolbarTool::Ruler)
            );
            reset_hidden_tools(&mut app);
            assert!(app.session.prefs.hidden_toolbar_tools.is_empty());
            assert_eq!(
                app.session.prefs.visible_pen_count(),
                ToolbarTool::PENS.len()
            );
        }
    }

    #[test]
    fn dragging_right_grip_handle_reorders_tools_accessories_and_hidden_items() {
        for theme in [
            papercraft_doc::UiTheme::Light,
            papercraft_doc::UiTheme::Dark,
        ] {
            let mut app = test_app();
            app.session.prefs.theme = theme;
            let ctx = egui::Context::default();
            let mut time = 0.0_f64;

            // Warm modal animation frames so positions settle before hitting the grip handles.
            let mut shapes = Vec::new();
            clear_recorded_handles(&ctx);
            for _ in 0..20 {
                shapes = run_modal_frame(&ctx, &mut app, &mut time, Vec::new());
            }
            assert!(
                recorded_handle_rect(&ctx, ToolbarTool::Select).is_none(),
                "Select is locked and must not render a drag handle"
            );

            // Drag Brush Pen above Fountain Pen (keeping Select locked at index 0).
            let brush_label = find_label_pos(&shapes, "Brush Pen").expect("Brush Pen label");
            let brush_handle_rect =
                recorded_handle_rect(&ctx, ToolbarTool::BrushPen).expect("Brush Pen grip handle");
            assert!(
                brush_handle_rect.left() > brush_label.right(),
                "drag handle must sit on the right side of the row"
            );
            let brush_handle = brush_handle_rect.center();
            let fountain_top = find_label_pos(&shapes, "Fountain Pen")
                .expect("Fountain Pen row")
                .top();
            let drag_shapes = perform_drag(
                &ctx,
                &mut app,
                &mut time,
                brush_handle,
                egui::pos2(brush_handle.x, fountain_top - 2.0),
                false,
            );
            assert!(!drag_shapes.is_empty());
            let ordered = app.session.prefs.ordered_primary_tools();
            assert_eq!(
                &ordered[..4],
                &[
                    ToolbarTool::Select,
                    ToolbarTool::BrushPen,
                    ToolbarTool::FountainPen,
                    ToolbarTool::BallPen,
                ]
            );

            // Pressing Escape mid-drag cancels the reorder without changing order.
            shapes = run_modal_frame(&ctx, &mut app, &mut time, Vec::new());
            let eraser_handle = recorded_handle_rect(&ctx, ToolbarTool::Eraser)
                .expect("Eraser grip handle")
                .center();
            let brush_top = find_label_pos(&shapes, "Brush Pen")
                .expect("Brush Pen row")
                .top();
            let _ = perform_drag(
                &ctx,
                &mut app,
                &mut time,
                eraser_handle,
                egui::pos2(eraser_handle.x, brush_top - 2.0),
                true,
            );
            assert_eq!(app.session.prefs.ordered_primary_tools(), ordered);

            // Accessories tab: drag Ruler above Sticky Note.
            app.view.toolbar_customize_tab = ToolbarCustomizeTab::Accessories;
            clear_recorded_handles(&ctx);
            for _ in 0..20 {
                shapes = run_modal_frame(&ctx, &mut app, &mut time, Vec::new());
            }
            let ruler_handle_rect =
                recorded_handle_rect(&ctx, ToolbarTool::Ruler).expect("Ruler grip handle");
            let ruler_label = find_label_pos(&shapes, "Ruler").expect("Ruler label");
            assert!(
                ruler_handle_rect.left() > ruler_label.right(),
                "accessory drag handle must sit on the right side of the row"
            );
            let ruler_handle = ruler_handle_rect.center();
            let sticky_top = find_label_pos(&shapes, "Sticky Note")
                .expect("Sticky Note row")
                .top();
            let _ = perform_drag(
                &ctx,
                &mut app,
                &mut time,
                ruler_handle,
                egui::pos2(ruler_handle.x, sticky_top - 2.0),
                false,
            );
            assert_eq!(
                &app.session.prefs.ordered_accessories()[..2],
                &[ToolbarTool::Ruler, ToolbarTool::StickyNote]
            );

            // Hidden section: hide two accessories and reorder them via their drag handles.
            toggle_tool_visibility(&mut app, ToolbarTool::Image);
            toggle_tool_visibility(&mut app, ToolbarTool::Stickers);
            clear_recorded_handles(&ctx);
            for _ in 0..20 {
                shapes = run_modal_frame(&ctx, &mut app, &mut time, Vec::new());
            }
            let stickers_handle = recorded_handle_rect(&ctx, ToolbarTool::Stickers)
                .expect("Stickers grip handle")
                .center();
            let image_top = find_label_pos(&shapes, "Image").expect("Image row").top();
            let _ = perform_drag(
                &ctx,
                &mut app,
                &mut time,
                stickers_handle,
                egui::pos2(stickers_handle.x, image_top - 2.0),
                false,
            );
            assert_eq!(
                app.session.prefs.hidden_toolbar_tools_ordered(),
                vec![ToolbarTool::Stickers, ToolbarTool::Image]
            );

            // Reset to Default clears both hidden tools and custom order.
            reset_toolbar_customization(&mut app);
            assert!(app.session.prefs.hidden_toolbar_tools.is_empty());
            assert!(app.session.prefs.enabled_optional_toolbar_tools.is_empty());
            assert!(app.session.prefs.toolbar_tool_order.is_empty());
            assert_eq!(
                app.session.prefs.ordered_primary_tools(),
                ToolbarTool::PRIMARY_TOOLS
            );
            assert_eq!(
                app.session.prefs.ordered_accessories(),
                ToolbarTool::ACCESSORIES
            );
        }
    }

    #[test]
    fn quick_shapes_tab_starts_all_disabled_toggles_and_reorders() {
        for theme in [
            papercraft_doc::UiTheme::Light,
            papercraft_doc::UiTheme::Dark,
        ] {
            let mut app = test_app();
            app.session.prefs.theme = theme;
            app.view.toolbar_customize_tab = ToolbarCustomizeTab::Shapes;
            for &tool in ToolbarTool::QUICK_SHAPES {
                assert!(!app.session.prefs.is_toolbar_tool_visible(tool));
                assert!(
                    !app.session
                        .prefs
                        .hidden_toolbar_tools_ordered()
                        .contains(&tool)
                );
            }

            let ctx = egui::Context::default();
            let mut time = 0.0_f64;
            let mut shapes = Vec::new();
            for _ in 0..20 {
                shapes = run_modal_frame(&ctx, &mut app, &mut time, Vec::new());
            }
            assert!(
                find_label_pos(&shapes, "VISIBLE IN TOOLBAR (0)").is_some(),
                "Shapes tab should start with zero shapes visible"
            );
            assert!(
                find_label_pos(&shapes, "OFF BY DEFAULT (6)").is_some(),
                "All 6 shapes should be listed under OFF BY DEFAULT"
            );
            for label in [
                "Line",
                "Rectangle",
                "Ellipse",
                "Triangle",
                "Arrow",
                "Polygon",
            ] {
                assert!(
                    find_label_pos(&shapes, label).is_some(),
                    "Shapes tab should list {label}"
                );
            }
            for &tool in ToolbarTool::QUICK_SHAPES {
                assert!(
                    recorded_handle_rect(&ctx, tool).is_none(),
                    "Disabled shape {tool:?} must not show a drag handle"
                );
            }

            // Enable Rectangle and Triangle and drag Triangle above Rectangle.
            toggle_tool_visibility(&mut app, ToolbarTool::ShapeRectangle);
            toggle_tool_visibility(&mut app, ToolbarTool::ShapeTriangle);
            assert!(
                app.session
                    .prefs
                    .is_toolbar_tool_visible(ToolbarTool::ShapeRectangle)
            );
            assert!(
                app.session
                    .prefs
                    .is_toolbar_tool_visible(ToolbarTool::ShapeTriangle)
            );
            clear_recorded_handles(&ctx);
            for _ in 0..20 {
                shapes = run_modal_frame(&ctx, &mut app, &mut time, Vec::new());
            }
            assert!(find_label_pos(&shapes, "VISIBLE IN TOOLBAR (2)").is_some());
            assert!(find_label_pos(&shapes, "OFF BY DEFAULT (4)").is_some());
            let tri_handle = recorded_handle_rect(&ctx, ToolbarTool::ShapeTriangle)
                .expect("Triangle grip handle")
                .center();
            let rect_top = find_label_pos(&shapes, "Rectangle")
                .expect("Rectangle row")
                .top();
            let _ = perform_drag(
                &ctx,
                &mut app,
                &mut time,
                tri_handle,
                egui::pos2(tri_handle.x, rect_top - 2.0),
                false,
            );
            let visible_shapes: Vec<ToolbarTool> = app
                .session
                .prefs
                .ordered_quick_shapes()
                .into_iter()
                .filter(|tool| app.session.prefs.is_toolbar_tool_visible(*tool))
                .collect();
            assert_eq!(
                visible_shapes,
                vec![ToolbarTool::ShapeTriangle, ToolbarTool::ShapeRectangle]
            );

            // Disabling the armed quick shape disarms quick-tap insert mode.
            app.view.shape_insert_mode = true;
            app.view.shape_quick_tap_insert = true;
            app.view.selected_shape_kind = papercraft_doc::ShapeKind::Triangle;
            toggle_tool_visibility(&mut app, ToolbarTool::ShapeTriangle);
            assert!(
                !app.session
                    .prefs
                    .is_toolbar_tool_visible(ToolbarTool::ShapeTriangle)
            );
            assert!(!app.view.shape_insert_mode);
            assert!(!app.view.shape_quick_tap_insert);

            // Reset to Default disables all shapes and restores canonical order.
            reset_toolbar_customization(&mut app);
            assert!(app.session.prefs.enabled_optional_toolbar_tools.is_empty());
            assert!(app.session.prefs.toolbar_tool_order.is_empty());
            assert_eq!(
                app.session.prefs.ordered_quick_shapes(),
                ToolbarTool::QUICK_SHAPES
            );
        }
    }
}

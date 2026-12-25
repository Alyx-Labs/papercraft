//! Extensible contextual floating action popup for canvas selections.
//!
//! Renders a compact capsule toolbar anchored near the active selection on the canvas,
//! adapting its actions to the selected object type(s). Color controls are deliberately
//! omitted because they live in the floating color dock.

use egui::emath::GuiRounding as _;
use egui::{Color32, FontId, Margin, Pos2, Rect, Sense, Stroke, Vec2, pos2};
use papercraft_doc::{MAX_SAVED_ELEMENTS, StrokeId};
use papercraft_engine::ToolKind;

use crate::icons::{Icon, paint_icon};
use crate::squircle::{SquircleFrame, paint_squircle_filled, paint_squircle_stroke};
use crate::theme::Tokens;
use crate::{AppScreen, PaperCraftApp, SelectedObject};

const POPUP_INNER_PAD_X: f32 = 10.0;
const POPUP_INNER_PAD_Y: f32 = 6.0;
const POPUP_BTN_SIZE: f32 = 40.0;
const POPUP_BTN_SIZE_TOUCH: f32 = 44.0;
#[cfg(test)]
const POPUP_HEIGHT_DESKTOP: f32 = POPUP_BTN_SIZE + POPUP_INNER_PAD_Y * 2.0;
#[cfg(test)]
const POPUP_HEIGHT_TOUCH: f32 = POPUP_BTN_SIZE_TOUCH + POPUP_INNER_PAD_Y * 2.0;
const POPUP_CORNER_RADIUS_DESKTOP: u8 = 16;
const POPUP_CORNER_RADIUS_TOUCH: u8 = 16;
const POPUP_INNER_CORNER_RADIUS: u8 = 11;
const POPUP_COMPACT_BTN_SIZE: f32 = 34.0;
const POPUP_ITEM_GAP: f32 = 5.0;

fn popup_btn_size(app: &PaperCraftApp) -> f32 {
    if app.view.touch_ergonomics_active {
        POPUP_BTN_SIZE_TOUCH
    } else {
        POPUP_BTN_SIZE
    }
}

fn popup_corner_radius(app: &PaperCraftApp) -> u8 {
    if app.view.touch_ergonomics_active {
        POPUP_CORNER_RADIUS_TOUCH
    } else {
        POPUP_CORNER_RADIUS_DESKTOP
    }
}
const POPUP_DIVIDER_W: f32 = 8.0;
const POPUP_DIVIDER_H: f32 = 24.0;
const POPUP_ANCHOR_GAP: f32 = 10.0;
const POPUP_SETTLE_OFFSET_Y: f32 = 4.0;

/// Screen-space geometry of the active selection chrome used to position the floating popup.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SelectionAnchorGeometry {
    /// Bounding box of the selected object(s) in screen coordinates.
    pub box_rect: Rect,
    /// Topmost Y coordinate of selection chrome including frame padding and handles.
    pub top_clearance_y: f32,
    /// Bottommost Y coordinate of selection chrome including frame padding and handles.
    pub bottom_clearance_y: f32,
}

/// Persistent UI state for the floating selection popup and its overflow menu.
#[derive(Clone, Debug, Default)]
pub(crate) struct SelectionPopupState {
    pub reveal: f32,
    pub overflow_open: bool,
    pub last_selection_sig: u64,
    pub last_rect: Option<Rect>,
    pub last_overflow_rect: Option<Rect>,
}

impl SelectionPopupState {
    pub(crate) fn reset(&mut self) {
        self.reveal = 0.0;
        self.overflow_open = false;
        self.last_rect = None;
        self.last_overflow_rect = None;
    }
}

/// Returns `true` when `pos` lies inside the active selection popup or its open
/// overflow menu, preventing canvas presses from leaking underneath even on the
/// first frame after an `egui::Area` opens.
pub(crate) fn blocks_canvas_at(app: &PaperCraftApp, pos: Pos2) -> bool {
    if !pos.x.is_finite() || !pos.y.is_finite() {
        return false;
    }
    let state = &app.view.selection_popup;
    if state.reveal > 0.001 && state.last_rect.is_some_and(|r| r.contains(pos)) {
        return true;
    }
    state.overflow_open && state.last_overflow_rect.is_some_and(|r| r.contains(pos))
}

/// High-level classification of the active canvas selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SelectionKind {
    SingleStroke(StrokeId),
    SingleShape(usize),
    SingleText(usize),
    SingleImage(usize),
    Multiple {
        strokes: usize,
        shapes: usize,
        texts: usize,
        images: usize,
    },
}

/// Normalized selection context evaluated to construct popup actions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SelectionContext {
    pub kind: SelectionKind,
    #[cfg_attr(not(test), allow(dead_code))]
    pub objects: Vec<SelectedObject>,
    pub single_image_is_math: bool,
    pub can_save_sticker: bool,
    pub can_group: bool,
    pub can_ungroup: bool,
}

impl SelectionContext {
    /// Builds a [`SelectionContext`] from the current editor selection, or `None` if empty.
    pub(crate) fn from_app(app: &PaperCraftApp) -> Option<Self> {
        let objects = crate::active_selection_list(app);
        if objects.is_empty() {
            return None;
        }
        let kind = if objects.len() == 1 {
            match objects[0] {
                SelectedObject::Stroke(id) => SelectionKind::SingleStroke(id),
                SelectedObject::Shape(idx) => SelectionKind::SingleShape(idx),
                SelectedObject::Text(idx) => SelectionKind::SingleText(idx),
                SelectedObject::Image(idx) => SelectionKind::SingleImage(idx),
            }
        } else {
            let mut strokes = 0usize;
            let mut shapes = 0usize;
            let mut texts = 0usize;
            let mut images = 0usize;
            for obj in &objects {
                match obj {
                    SelectedObject::Stroke(_) => strokes += 1,
                    SelectedObject::Shape(_) => shapes += 1,
                    SelectedObject::Text(_) => texts += 1,
                    SelectedObject::Image(_) => images += 1,
                }
            }
            SelectionKind::Multiple {
                strokes,
                shapes,
                texts,
                images,
            }
        };
        let can_save_sticker = app.session.prefs.saved_elements.len() < MAX_SAVED_ELEMENTS;
        let group_ids: std::collections::HashSet<u64> = objects
            .iter()
            .filter_map(|object| {
                let group_id = crate::selected_object_group_id(&app.session.doc, *object);
                (group_id > 0).then_some(group_id)
            })
            .collect();
        let all_in_one_group = group_ids.len() == 1
            && objects
                .iter()
                .all(|object| crate::selected_object_group_id(&app.session.doc, *object) > 0);
        let can_group = objects.len() >= 2 && !all_in_one_group;
        let single_image_is_math = matches!(
            kind,
            SelectionKind::SingleImage(idx)
                if app.session.doc.images.get(idx).is_some_and(|im| im.is_math())
        );
        let can_ungroup = !group_ids.is_empty();
        Some(Self {
            kind,
            objects,
            single_image_is_math,
            can_save_sticker,
            can_group,
            can_ungroup,
        })
    }
}

/// Actions exposed by the floating selection popup.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SelectionPopupAction {
    EditText(usize),
    EditMathAsText(usize),
    SaveAsSticker,
    Group,
    Ungroup,
    Cut,
    Copy,
    Duplicate,
    Delete,
}

/// Visual emphasis for a popup action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ActionTone {
    Normal,
    Danger,
}

/// Single command entry inside a [`SelectionPopupSpec`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SelectionPopupItem {
    pub action: SelectionPopupAction,
    pub icon: Icon,
    pub label: &'static str,
    pub shortcut: Option<&'static str>,
    pub tooltip: &'static str,
    pub tone: ActionTone,
}

/// Declarative layout of primary button groups and overflow items for a selection context.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SelectionPopupSpec {
    pub primary_groups: Vec<Vec<SelectionPopupItem>>,
    pub overflow_items: Vec<SelectionPopupItem>,
}

/// Constructs the contextual popup items for `ctx`.
///
/// Color picking is handled by the floating color dock and is intentionally omitted here.
pub(crate) fn build_selection_popup_spec(ctx: &SelectionContext) -> SelectionPopupSpec {
    let mut primary_creation = Vec::with_capacity(5);
    if let SelectionKind::SingleText(index) = ctx.kind {
        primary_creation.push(SelectionPopupItem {
            action: SelectionPopupAction::EditText(index),
            icon: Icon::Edit,
            label: "Edit Text",
            shortcut: None,
            tooltip: "Edit text (double-click)",
            tone: ActionTone::Normal,
        });
    } else if let SelectionKind::SingleImage(index) = ctx.kind
        && ctx.single_image_is_math
    {
        primary_creation.push(SelectionPopupItem {
            action: SelectionPopupAction::EditMathAsText(index),
            icon: Icon::Edit,
            label: "Edit Text",
            shortcut: None,
            tooltip: "Edit directly on the page (double-click)",
            tone: ActionTone::Normal,
        });
    }
    primary_creation.push(SelectionPopupItem {
        action: SelectionPopupAction::SaveAsSticker,
        icon: Icon::Sticker,
        label: "Save as Sticker",
        shortcut: None,
        tooltip: if ctx.can_save_sticker {
            "Save as Sticker — save selection to My Stickers"
        } else {
            "Save as Sticker — My Stickers library is full"
        },
        tone: ActionTone::Normal,
    });
    if ctx.can_group {
        primary_creation.push(SelectionPopupItem {
            action: SelectionPopupAction::Group,
            icon: Icon::Group,
            label: "Group",
            shortcut: Some("Ctrl+G"),
            tooltip: "Group objects — select and transform them together (Ctrl+G)",
            tone: ActionTone::Normal,
        });
    }
    if ctx.can_ungroup {
        primary_creation.push(SelectionPopupItem {
            action: SelectionPopupAction::Ungroup,
            icon: Icon::Ungroup,
            label: "Ungroup",
            shortcut: Some("Ctrl+Shift+G"),
            tooltip: "Ungroup objects — edit each member independently (Ctrl+Shift+G)",
            tone: ActionTone::Normal,
        });
    }

    let primary_actions = vec![
        SelectionPopupItem {
            action: SelectionPopupAction::Cut,
            icon: Icon::Cut,
            label: "Cut",
            shortcut: Some("Ctrl+X"),
            tooltip: "Cut selection (Ctrl+X)",
            tone: ActionTone::Normal,
        },
        SelectionPopupItem {
            action: SelectionPopupAction::Duplicate,
            icon: Icon::Duplicate,
            label: "Duplicate",
            shortcut: Some("Ctrl+D"),
            tooltip: "Duplicate selection (Ctrl+D)",
            tone: ActionTone::Normal,
        },
        SelectionPopupItem {
            action: SelectionPopupAction::Delete,
            icon: Icon::Trash,
            label: "Delete",
            shortcut: Some("Del"),
            tooltip: "Delete selection (Del)",
            tone: ActionTone::Danger,
        },
    ];

    let overflow_items = vec![SelectionPopupItem {
        action: SelectionPopupAction::Copy,
        icon: Icon::Duplicate,
        label: "Copy",
        shortcut: Some("Ctrl+C"),
        tooltip: "Copy selection to clipboard (Ctrl+C)",
        tone: ActionTone::Normal,
    }];

    SelectionPopupSpec {
        primary_groups: vec![primary_creation, primary_actions],
        overflow_items,
    }
}

/// Returns `true` when the floating selection popup should be active and interactive.
pub(crate) fn should_show_selection_popup(app: &PaperCraftApp, canvas_rect: Rect) -> bool {
    if app.view.screen != AppScreen::Editor
        || app.session.is_read_only()
        || app.session.active_tool != ToolKind::Select
        || app.view.text_editing
        || app.view.text_insert_mode
        || app.view.shape_insert_mode
        || app.view.selection_drag.is_some()
        || app.view.pan_dragging
        || app.view.finger_pan_engaged
        || app.view.active_modal.is_some()
        || app.view.elements_popover_open
        || app.view.color_picker.open
        || app.view.smoothing_popover_open
        || app.view.snap_popover_open
        || app.view.toolbar_overflow_popover_open
        || app.view.quick_shapes_popover_open
        || app.view.motion.screen.is_exiting()
        || crate::active_selection_list(app).is_empty()
    {
        return false;
    }
    let Some(anchor) = app.view.last_selection_anchor else {
        return false;
    };
    anchor.box_rect.is_positive()
        && rect_is_finite(anchor.box_rect)
        && anchor.top_clearance_y.is_finite()
        && anchor.bottom_clearance_y.is_finite()
        && canvas_rect.is_positive()
        && rect_is_finite(canvas_rect)
        && anchor.box_rect.intersects(canvas_rect)
}

fn rect_is_finite(r: Rect) -> bool {
    r.min.x.is_finite() && r.min.y.is_finite() && r.max.x.is_finite() && r.max.y.is_finite()
}

/// Computes the exact logical popup pill size for `spec` and `btn_size`.
pub(crate) fn compute_popup_size_for_btn(spec: &SelectionPopupSpec, btn_size: f32) -> Vec2 {
    let group_count = spec.primary_groups.iter().filter(|g| !g.is_empty()).count();
    let btn_count: usize = spec.primary_groups.iter().map(Vec::len).sum::<usize>()
        + usize::from(!spec.overflow_items.is_empty());
    if btn_count == 0 {
        return Vec2::ZERO;
    }
    let divider_count = group_count.saturating_sub(1);
    let item_count = btn_count + divider_count;
    let inner_w = btn_count as f32 * btn_size
        + divider_count as f32 * POPUP_DIVIDER_W
        + item_count.saturating_sub(1) as f32 * POPUP_ITEM_GAP;
    let w = (inner_w + POPUP_INNER_PAD_X * 2.0).round_ui();
    let h = (btn_size + POPUP_INNER_PAD_Y * 2.0).round_ui();
    Vec2::new(w, h)
}

/// Places the selection popup cleanly above or below `anchor`, avoiding the top tray and color dock.
pub(crate) fn compute_popup_position(
    anchor: SelectionAnchorGeometry,
    popup_size: Vec2,
    canvas_rect: Rect,
    top_tray_rect: Option<Rect>,
    color_dock_rect: Option<Rect>,
) -> Pos2 {
    if !rect_is_finite(canvas_rect) || !canvas_rect.is_positive() {
        return Pos2::ZERO;
    }
    let safe_w = popup_size.x.max(0.0);
    let safe_h = popup_size.y.max(0.0);
    let safe_rect = canvas_rect.shrink(12.0);
    let safe_left = safe_rect.left().min(canvas_rect.right());
    let safe_right = safe_rect.right().max(safe_left);
    let mut safe_top = safe_rect.top().min(canvas_rect.bottom());
    let mut safe_bottom = safe_rect.bottom().max(safe_top);

    if let Some(tr) = top_tray_rect
        && tr.is_positive()
        && rect_is_finite(tr)
        && tr.intersects(canvas_rect)
    {
        if tr.center().y > canvas_rect.center().y {
            safe_bottom = safe_bottom.min(tr.top() - 8.0).max(safe_top);
        } else {
            safe_top = safe_top.max(tr.bottom() + 8.0).min(safe_bottom);
        }
    }

    let top_clear = if anchor.top_clearance_y.is_finite() {
        anchor.top_clearance_y
    } else {
        anchor.box_rect.top()
    };
    let bottom_clear = if anchor.bottom_clearance_y.is_finite() {
        anchor.bottom_clearance_y
    } else {
        anchor.box_rect.bottom()
    };

    let max_y = (safe_bottom - safe_h).max(safe_top);
    let above_y = top_clear - safe_h - POPUP_ANCHOR_GAP;
    let below_y = bottom_clear + POPUP_ANCHOR_GAP;
    let y = if above_y >= safe_top && above_y <= max_y {
        above_y
    } else if below_y >= safe_top && below_y + safe_h <= safe_bottom {
        below_y
    } else {
        above_y.clamp(safe_top, max_y)
    };

    let min_x = safe_left;
    let max_x = (safe_right - safe_w).max(min_x);
    let center_x = if anchor.box_rect.center().x.is_finite() {
        anchor.box_rect.center().x
    } else {
        canvas_rect.center().x
    };
    let mut x = (center_x - safe_w * 0.5).clamp(min_x, max_x);

    if let Some(dr) = color_dock_rect
        && dr.is_positive()
        && rect_is_finite(dr)
    {
        let placed = Rect::from_min_size(pos2(x, y), Vec2::new(safe_w, safe_h));
        if placed.intersects(dr.expand(6.0)) {
            let right_candidate = dr.right() + 8.0;
            let left_candidate = dr.left() - safe_w - 8.0;
            if right_candidate <= max_x {
                x = right_candidate.max(min_x);
            } else if left_candidate >= min_x {
                x = left_candidate.min(max_x);
            }
        }
    }

    pos2(x.round_ui(), y.round_ui())
}

fn selection_signature(objects: &[SelectedObject]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    let mix = |h: &mut u64, val: u64| {
        *h ^= val;
        *h = h.wrapping_mul(0x0100_0000_01b3);
    };
    mix(&mut hash, objects.len() as u64);
    for &obj in objects {
        let code = match obj {
            SelectedObject::Stroke(id) => (1_u64 << 60) ^ id.0,
            SelectedObject::Shape(idx) => (2_u64 << 60) ^ (idx as u64),
            SelectedObject::Text(idx) => (3_u64 << 60) ^ (idx as u64),
            SelectedObject::Image(idx) => (4_u64 << 60) ^ (idx as u64),
        };
        mix(&mut hash, code);
    }
    hash
}

fn clear_ephemeral(state: &mut SelectionPopupState) {
    state.overflow_open = false;
    state.last_rect = None;
    state.last_overflow_rect = None;
}

/// Renders the contextual floating selection popup if a selection is active in Select mode.
pub(crate) fn show(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    canvas_rect: Rect,
    top_tray_rect: Option<Rect>,
) {
    let should_show = should_show_selection_popup(app, canvas_rect);
    let objects = crate::active_selection_list(app);
    let sig = selection_signature(&objects);
    if sig != app.view.selection_popup.last_selection_sig {
        app.view.selection_popup.last_selection_sig = sig;
        app.view.selection_popup.overflow_open = false;
    }

    let immediate_hide = app.view.selection_drag.is_some()
        || app.view.active_modal.is_some()
        || app.view.text_editing
        || app.session.is_read_only()
        || app.view.screen != AppScreen::Editor;
    if !should_show && immediate_hide {
        app.view.selection_popup.reveal = 0.0;
        clear_ephemeral(&mut app.view.selection_popup);
        crate::motion::clear_popover_transition(
            ui.ctx(),
            egui::Id::unique("papercraft_selection_popup_overflow"),
        );
        return;
    }

    let ctx = ui.ctx().clone();
    let dt = crate::motion::sanitize_dt(ctx.input(|i| i.stable_dt));
    let target = if should_show { 1.0 } else { 0.0 };
    app.view.selection_popup.reveal = crate::motion::step_towards(
        app.view.selection_popup.reveal,
        target,
        dt,
        crate::motion::MICRO_DURATION_S,
    );
    let animating = (app.view.selection_popup.reveal - target).abs() > 0.001;
    if animating {
        ctx.request_repaint();
    }

    if !should_show && app.view.selection_popup.reveal <= 0.001 {
        clear_ephemeral(&mut app.view.selection_popup);
        return;
    }
    if app.view.selection_popup.reveal <= 0.001 {
        app.view.selection_popup.last_rect = None;
        app.view.selection_popup.last_overflow_rect = None;
        return;
    }

    let cache_anchor_id = egui::Id::unique("papercraft_selection_popup_last_anchor");
    let Some(anchor) = app.view.last_selection_anchor.or_else(|| {
        (!should_show)
            .then(|| ctx.data(|d| d.get_temp::<SelectionAnchorGeometry>(cache_anchor_id)))
            .flatten()
    }) else {
        app.view.selection_popup.reveal = 0.0;
        clear_ephemeral(&mut app.view.selection_popup);
        return;
    };
    if should_show {
        ctx.data_mut(|d| d.insert_temp(cache_anchor_id, anchor));
    }
    let Some(sel_ctx) = SelectionContext::from_app(app) else {
        app.view.selection_popup.reveal = 0.0;
        clear_ephemeral(&mut app.view.selection_popup);
        return;
    };

    if !should_show
        || (app.view.selection_popup.overflow_open
            && ctx.input(|i| i.key_pressed(egui::Key::Escape)))
    {
        app.view.selection_popup.overflow_open = false;
    }

    let mut spec = build_selection_popup_spec(&sel_ctx);
    let mut btn_size = popup_btn_size(app);
    let max_pill_w = (canvas_rect.width() - 16.0).max(80.0);
    if compute_popup_size_for_btn(&spec, btn_size).x + 8.0 > canvas_rect.width() {
        let mut demoted = Vec::new();
        for group in &mut spec.primary_groups {
            let mut idx = 0;
            while idx < group.len() {
                if matches!(
                    group[idx].action,
                    SelectionPopupAction::Cut | SelectionPopupAction::SaveAsSticker
                ) {
                    demoted.push(group.remove(idx));
                } else {
                    idx += 1;
                }
            }
        }
        spec.primary_groups.retain(|g| !g.is_empty());
        if !demoted.is_empty() {
            demoted.extend(spec.overflow_items);
            spec.overflow_items = demoted;
        }
    }
    let mut popup_size = compute_popup_size_for_btn(&spec, btn_size);
    if popup_size.x > max_pill_w && btn_size > POPUP_COMPACT_BTN_SIZE {
        btn_size = POPUP_COMPACT_BTN_SIZE;
        popup_size = compute_popup_size_for_btn(&spec, btn_size);
    }
    if popup_size.x <= 0.0 || popup_size.y <= 0.0 {
        clear_ephemeral(&mut app.view.selection_popup);
        return;
    }

    let color_dock_rect = app
        .view
        .color_dock
        .last_rect
        .is_positive()
        .then_some(app.view.color_dock.last_rect);
    let base_pos = compute_popup_position(
        anchor,
        popup_size,
        canvas_rect,
        top_tray_rect,
        color_dock_rect,
    );
    let eased = crate::motion::ease_out_cubic(app.view.selection_popup.reveal);
    let settle_y = ((1.0 - eased) * POPUP_SETTLE_OFFSET_Y).round_ui();
    let render_pos = pos2(base_pos.x, (base_pos.y + settle_y).round_ui());

    let t = Tokens::for_prefs(&app.session.prefs);
    let viewport = crate::safe_viewport_rect(app, &ctx);

    let mut triggered_action: Option<SelectionPopupAction> = None;
    let mut toggle_overflow = false;
    let mut more_btn_rect = Rect::NOTHING;

    let corner_radius = popup_corner_radius(app);
    let stroke_w = 1_i8;
    let inner_margin = Margin::symmetric(
        (POPUP_INNER_PAD_X as i8 - stroke_w).max(0),
        (POPUP_INNER_PAD_Y as i8 - stroke_w).max(0),
    );

    let content_opacity = crate::motion::step_reveal_key(
        &ctx,
        egui::Id::unique("papercraft_selection_popup_sig_fade"),
        sig,
        crate::motion::MICRO_DURATION_S,
    );
    let area_resp = egui::Area::new(ui.make_persistent_id("papercraft_selection_popup"))
        .order(egui::Order::Middle)
        .fixed_pos(render_pos)
        .default_size(popup_size)
        .constrain_to(viewport.shrink(6.0))
        .interactable(should_show)
        .fade_in(false)
        .show(&ctx, |ui| {
            ui.multiply_opacity(eased * content_opacity);
            SquircleFrame::new()
                .fill(t.panel_bg)
                .stroke(Stroke::new(1.0, t.border))
                .corner_radius(corner_radius)
                .inner_margin(inner_margin)
                .show(ui, |ui| {
                    ui.add_enabled_ui(should_show, |ui| {
                        ui.horizontal(|ui| {
                            ui.set_height(btn_size);
                            ui.spacing_mut().item_spacing = Vec2::new(POPUP_ITEM_GAP, 0.0);

                            let mut first_group = true;
                            for group in &spec.primary_groups {
                                if group.is_empty() {
                                    continue;
                                }
                                if !first_group {
                                    draw_popup_divider(ui, btn_size, &t);
                                }
                                first_group = false;
                                for item in group {
                                    if draw_popup_icon_button(ui, item, btn_size, &t).clicked() {
                                        triggered_action = Some(item.action);
                                    }
                                }
                            }

                            if !spec.overflow_items.is_empty() {
                                let resp = draw_overflow_trigger_button(
                                    ui,
                                    app.view.selection_popup.overflow_open,
                                    btn_size,
                                    &t,
                                );
                                more_btn_rect = resp.rect;
                                if resp.clicked() {
                                    toggle_overflow = true;
                                }
                            }
                        });
                    });
                });
        });

    let popup_rect = area_resp.response.rect;
    app.view.selection_popup.last_rect = Some(popup_rect);

    let just_opened_overflow =
        toggle_overflow && should_show && !app.view.selection_popup.overflow_open;
    if toggle_overflow && should_show {
        app.view.selection_popup.overflow_open = !app.view.selection_popup.overflow_open;
    }
    if triggered_action.is_some() {
        app.view.selection_popup.overflow_open = false;
    }

    let overflow_id = egui::Id::unique("papercraft_selection_popup_overflow");
    let overflow_want_open =
        app.view.selection_popup.overflow_open && should_show && !spec.overflow_items.is_empty();
    let overflow_frame =
        crate::motion::step_popover_transition(&ctx, overflow_id, overflow_want_open);
    if overflow_frame.visible && !spec.overflow_items.is_empty() {
        let menu_resp = show_overflow_menu(
            &ctx,
            OverflowMenuPlacement {
                anchor_btn_rect: more_btn_rect,
                popup_rect,
                viewport,
            },
            &spec.overflow_items,
            overflow_frame,
            &t,
            &mut triggered_action,
        );
        app.view.selection_popup.last_overflow_rect =
            overflow_frame.interactive.then_some(menu_resp);

        if triggered_action.is_some() {
            app.view.selection_popup.overflow_open = false;
        } else if overflow_frame.interactive
            && !just_opened_overflow
            && ctx.input(|i| i.pointer.any_pressed())
            && let Some(pos) = ctx.input(|i| i.pointer.interact_pos())
            && !popup_rect.contains(pos)
            && !menu_resp.contains(pos)
        {
            app.view.selection_popup.overflow_open = false;
        }
    } else {
        app.view.selection_popup.last_overflow_rect = None;
    }

    if let Some(action) = triggered_action {
        execute_action(app, &ctx, action);
    }
}

#[cfg(test)]
pub(crate) fn primary_button_center_for_app(
    app: &PaperCraftApp,
    action: SelectionPopupAction,
) -> Option<Pos2> {
    let rect = app.view.selection_popup.last_rect?;
    let sel_ctx = SelectionContext::from_app(app)?;
    let spec = build_selection_popup_spec(&sel_ctx);
    let btn_size = popup_btn_size(app);
    let mut x = rect.left() + POPUP_INNER_PAD_X;
    let cy = rect.center().y;
    let mut first_group = true;
    for group in &spec.primary_groups {
        if group.is_empty() {
            continue;
        }
        if !first_group {
            x += POPUP_DIVIDER_W + POPUP_ITEM_GAP;
        }
        first_group = false;
        for item in group {
            if item.action == action {
                return Some(pos2(x + btn_size * 0.5, cy));
            }
            x += btn_size + POPUP_ITEM_GAP;
        }
    }
    None
}

fn draw_popup_divider(ui: &mut egui::Ui, btn_size: f32, t: &Tokens) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(POPUP_DIVIDER_W, btn_size), Sense::hover());
    if ui.is_rect_visible(rect) {
        let x = rect.center().x.round_ui();
        let top = (rect.center().y - POPUP_DIVIDER_H * 0.5).round_ui();
        let bottom = (rect.center().y + POPUP_DIVIDER_H * 0.5).round_ui();
        ui.painter().line_segment(
            [pos2(x, top), pos2(x, bottom)],
            Stroke::new(1.0, t.border.gamma_multiply(0.8)),
        );
    }
}

fn draw_popup_icon_button(
    ui: &mut egui::Ui,
    item: &SelectionPopupItem,
    btn_size: f32,
    t: &Tokens,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(btn_size), Sense::click());
    let resp = resp
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(item.tooltip);
    let hov = crate::motion::hover_factor(ui.ctx(), resp.id.with("hov"), resp.hovered());
    let press = crate::motion::press_factor(
        ui.ctx(),
        resp.id.with("prs"),
        resp.is_pointer_button_down_on(),
    );
    if ui.is_rect_visible(rect) {
        let (hover_bg, fg_rest, fg_hover) = match item.tone {
            ActionTone::Normal => (t.accent_soft, t.icon_fg, t.accent_icon_fg()),
            ActionTone::Danger => (t.danger_bg, t.danger_fg, t.danger_fg),
        };
        let fill_t = (hov + press * 0.35).clamp(0.0, 1.0);
        let fill = crate::motion::lerp_color(Color32::TRANSPARENT, hover_bg, fill_t);
        if fill.a() > 0 {
            paint_squircle_filled(
                ui.painter(),
                rect,
                f32::from(POPUP_INNER_CORNER_RADIUS),
                fill,
            );
        }
        let icon_color = crate::motion::lerp_color(fg_rest, fg_hover, hov.max(press));
        let icon_dim = (btn_size * 0.5).round();
        paint_icon(
            ui.painter(),
            Rect::from_center_size(rect.center(), Vec2::splat(icon_dim)),
            item.icon,
            icon_color,
        );
    }
    resp
}

fn draw_overflow_trigger_button(
    ui: &mut egui::Ui,
    active: bool,
    btn_size: f32,
    t: &Tokens,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(btn_size), Sense::click());
    let resp = resp
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("More selection actions");
    let hov = crate::motion::hover_factor(ui.ctx(), resp.id.with("hov"), resp.hovered());
    let act = crate::motion::hover_factor(ui.ctx(), resp.id.with("act"), active);
    let press = crate::motion::press_factor(
        ui.ctx(),
        resp.id.with("prs"),
        resp.is_pointer_button_down_on(),
    );
    if ui.is_rect_visible(rect) {
        let fill_t = act.max(hov).max(press);
        let fill = crate::motion::lerp_color(Color32::TRANSPARENT, t.accent_soft, fill_t);
        if fill.a() > 0 {
            paint_squircle_filled(
                ui.painter(),
                rect,
                f32::from(POPUP_INNER_CORNER_RADIUS),
                fill,
            );
        }
        let stroke_c = crate::motion::lerp_color(
            t.border.gamma_multiply(0.65),
            t.accent.gamma_multiply(0.55),
            act.max(hov * 0.4),
        );
        let ring_rect = rect.shrink(3.5);
        paint_squircle_stroke(
            ui.painter(),
            ring_rect,
            f32::from(POPUP_INNER_CORNER_RADIUS),
            Stroke::new(1.0, stroke_c),
        );
        let fg = crate::motion::lerp_color(t.text, t.accent, act.max(hov));
        let icon_dim = ((btn_size * 0.5).round() - 1.0).max(12.0);
        paint_icon(
            ui.painter(),
            Rect::from_center_size(rect.center(), Vec2::splat(icon_dim)),
            Icon::More,
            fg,
        );
    }
    resp
}

struct OverflowMenuPlacement {
    anchor_btn_rect: Rect,
    popup_rect: Rect,
    viewport: Rect,
}

fn show_overflow_menu(
    ctx: &egui::Context,
    placement: OverflowMenuPlacement,
    items: &[SelectionPopupItem],
    anim: crate::motion::PopoverFrame,
    t: &Tokens,
    triggered_action: &mut Option<SelectionPopupAction>,
) -> Rect {
    let OverflowMenuPlacement {
        anchor_btn_rect,
        popup_rect,
        viewport,
    } = placement;
    let menu_w = 192.0_f32;
    let row_h = 34.0_f32;
    let menu_h = items.len() as f32 * row_h + 10.0;
    let anchor = if anchor_btn_rect.is_positive() {
        anchor_btn_rect
    } else {
        popup_rect
    };
    let min_x = viewport.left() + 8.0;
    let max_x = (viewport.right() - menu_w - 8.0).max(min_x);
    let x = (anchor.right() - menu_w).clamp(min_x, max_x).round_ui();

    let below_y = popup_rect.bottom() + 6.0;
    let above_y = popup_rect.top() - menu_h - 6.0;
    let place_below = below_y + menu_h <= viewport.bottom() - 8.0;
    let y = if place_below {
        below_y
    } else {
        above_y.max(viewport.top() + 8.0)
    }
    .round_ui();
    let dir = if place_below { 1.0 } else { -1.0 };
    let render_y = (y + anim.settle_offset_y(dir)).round_ui();

    let area_resp = egui::Area::new(egui::Id::unique("papercraft_selection_popup_overflow"))
        .order(egui::Order::Foreground)
        .fixed_pos(pos2(x, render_y))
        .default_size(Vec2::new(menu_w, menu_h))
        .constrain_to(viewport.shrink(6.0))
        .interactable(anim.interactive)
        .fade_in(false)
        .show(ctx, |ui| {
            ui.multiply_opacity(anim.opacity);
            if !anim.interactive {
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
                    color: Color32::from_black_alpha(if t.is_dark { 120 } else { 36 }),
                })
                .inner_margin(Margin::same(5))
                .show(ui, |ui| {
                    ui.set_width(menu_w - 10.0);
                    ui.spacing_mut().item_spacing.y = 2.0;
                    for item in items {
                        if draw_overflow_menu_row(ui, item, row_h, t).clicked() {
                            *triggered_action = Some(item.action);
                        }
                    }
                });
        });
    area_resp.response.rect
}

fn draw_overflow_menu_row(
    ui: &mut egui::Ui,
    item: &SelectionPopupItem,
    row_h: f32,
    t: &Tokens,
) -> egui::Response {
    let width = ui.available_width().max(120.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, row_h), Sense::click());
    let resp = resp
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(item.tooltip);
    let hov = crate::motion::hover_factor(ui.ctx(), resp.id.with("hov"), resp.hovered());
    let press = crate::motion::press_factor(
        ui.ctx(),
        resp.id.with("prs"),
        resp.is_pointer_button_down_on(),
    );
    if ui.is_rect_visible(rect) {
        let (hover_bg, fg_rest, fg_hover) = match item.tone {
            ActionTone::Normal => (t.accent_soft, t.icon_fg, t.accent_icon_fg()),
            ActionTone::Danger => (t.danger_bg, t.danger_fg, t.danger_fg),
        };
        let fill_t = (hov + press * 0.35).clamp(0.0, 1.0);
        let fill = crate::motion::lerp_color(Color32::TRANSPARENT, hover_bg, fill_t);
        if fill.a() > 0 {
            paint_squircle_filled(
                ui.painter(),
                rect,
                f32::from(POPUP_INNER_CORNER_RADIUS),
                fill,
            );
        }
        let fg = crate::motion::lerp_color(fg_rest, fg_hover, hov);
        paint_icon(
            ui.painter(),
            Rect::from_center_size(pos2(rect.left() + 17.0, rect.center().y), Vec2::splat(16.0)),
            item.icon,
            fg,
        );
        let label_galley =
            ui.painter()
                .layout_no_wrap(item.label.to_string(), FontId::proportional(13.0), fg);
        ui.painter().galley(
            pos2(
                rect.left() + 34.0,
                rect.center().y - label_galley.size().y * 0.5,
            ),
            label_galley,
            fg,
        );
        if let Some(shortcut) = item.shortcut {
            let sc_galley = ui.painter().layout_no_wrap(
                shortcut.to_string(),
                FontId::proportional(11.5),
                t.text_muted,
            );
            ui.painter().galley(
                pos2(
                    rect.right() - 10.0 - sc_galley.size().x,
                    rect.center().y - sc_galley.size().y * 0.5,
                ),
                sc_galley,
                t.text_muted,
            );
        }
    }
    resp
}

fn execute_action(app: &mut PaperCraftApp, ctx: &egui::Context, action: SelectionPopupAction) {
    match action {
        SelectionPopupAction::EditText(index) => {
            if let Some(item) = app.session.doc.texts.get(index).cloned() {
                crate::canvas::start_editing_text_item(app, index, &item);
            }
        }
        SelectionPopupAction::EditMathAsText(index) => {
            let _ = crate::canvas::edit_math_image_as_text(app, index);
        }
        SelectionPopupAction::SaveAsSticker => {
            crate::sticker_modal::open_save_sticker(app);
        }
        SelectionPopupAction::Group => {
            let _ = crate::set_selection_grouped(app, true);
        }
        SelectionPopupAction::Ungroup => {
            let _ = crate::set_selection_grouped(app, false);
        }
        SelectionPopupAction::Cut => {
            let _ = crate::copy_selection(app, Some(ctx), true);
        }
        SelectionPopupAction::Copy => {
            let _ = crate::copy_selection(app, Some(ctx), false);
        }
        SelectionPopupAction::Duplicate => {
            let _ = crate::duplicate_selection(app);
        }
        SelectionPopupAction::Delete => {
            let _ = crate::delete_selection(app);
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use serde_json::json;

    fn step_editor(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        viewport: Vec2,
        time: f64,
        dt: f32,
        events: Vec<egui::Event>,
    ) -> Vec<egui::epaint::ClippedShape> {
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
            time: Some(time),
            predicted_dt: dt,
            events,
            ..Default::default()
        };
        let out = ctx.run_ui(raw, |ui| app.show_ui(ui));
        let shapes = out.shapes.clone();
        out.drop_without_applying_deltas();
        shapes
    }

    fn setup_editor_with_shape() -> (egui::Context, PaperCraftApp) {
        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = crate::motion::ScreenTransition::new(AppScreen::Editor);
        app.view.pages_sidebar_open = false;
        app.view.inspector_open = false;
        app.session
            .execute(
                "shape.insert",
                &json!({ "kind": "Rectangle", "x1": 180.0, "y1": 220.0, "x2": 340.0, "y2": 320.0 }),
            )
            .unwrap();
        crate::activate_select_tool(&mut app);
        app.view.selected_object = Some(SelectedObject::Shape(0));
        app.view.selected_objects = vec![SelectedObject::Shape(0)];
        for i in 0..4 {
            step_editor(
                &ctx,
                &mut app,
                Vec2::new(1280.0, 800.0),
                f64::from(i) * 0.06 + 0.05,
                0.06,
                Vec::new(),
            );
        }
        (ctx, app)
    }

    fn overflow_button_center(app: &PaperCraftApp) -> Pos2 {
        let rect = app
            .view
            .selection_popup
            .last_rect
            .expect("selection popup rect should be recorded");
        pos2(
            rect.right() - POPUP_INNER_PAD_X - popup_btn_size(app) * 0.5,
            rect.center().y,
        )
    }

    #[test]
    fn spec_varies_by_selection_type_and_omits_color() {
        let text_ctx = SelectionContext {
            kind: SelectionKind::SingleText(0),
            objects: vec![SelectedObject::Text(0)],
            single_image_is_math: false,
            can_save_sticker: true,
            can_group: false,
            can_ungroup: false,
        };
        let text_spec = build_selection_popup_spec(&text_ctx);
        let text_actions: Vec<SelectionPopupAction> = text_spec
            .primary_groups
            .iter()
            .flatten()
            .map(|i| i.action)
            .collect();
        assert_eq!(
            text_actions,
            vec![
                SelectionPopupAction::EditText(0),
                SelectionPopupAction::SaveAsSticker,
                SelectionPopupAction::Cut,
                SelectionPopupAction::Duplicate,
                SelectionPopupAction::Delete,
            ]
        );
        assert_eq!(text_spec.overflow_items.len(), 1);
        assert_eq!(
            text_spec.overflow_items[0].action,
            SelectionPopupAction::Copy
        );

        for kind in [
            SelectionKind::SingleStroke(StrokeId(1)),
            SelectionKind::SingleShape(0),
            SelectionKind::SingleImage(0),
            SelectionKind::Multiple {
                strokes: 1,
                shapes: 1,
                texts: 0,
                images: 0,
            },
        ] {
            let ctx = SelectionContext {
                kind,
                objects: vec![SelectedObject::Shape(0)],
                single_image_is_math: false,
                can_save_sticker: true,
                can_group: false,
                can_ungroup: false,
            };
            let spec = build_selection_popup_spec(&ctx);
            let actions: Vec<SelectionPopupAction> = spec
                .primary_groups
                .iter()
                .flatten()
                .map(|i| i.action)
                .collect();
            assert_eq!(
                actions,
                vec![
                    SelectionPopupAction::SaveAsSticker,
                    SelectionPopupAction::Cut,
                    SelectionPopupAction::Duplicate,
                    SelectionPopupAction::Delete,
                ],
                "unexpected actions for {kind:?}"
            );
            for item in spec
                .primary_groups
                .iter()
                .flatten()
                .chain(spec.overflow_items.iter())
            {
                assert_ne!(item.icon, Icon::Palette);
                assert_ne!(item.icon, Icon::FillBucket);
                assert!(!item.label.to_ascii_lowercase().contains("color"));
            }
        }

        let math_ctx = SelectionContext {
            kind: SelectionKind::SingleImage(0),
            objects: vec![SelectedObject::Image(0)],
            single_image_is_math: true,
            can_save_sticker: true,
            can_group: false,
            can_ungroup: false,
        };
        let math_spec = build_selection_popup_spec(&math_ctx);
        let math_actions: Vec<SelectionPopupAction> = math_spec
            .primary_groups
            .iter()
            .flatten()
            .map(|i| i.action)
            .collect();
        assert_eq!(
            math_actions,
            vec![
                SelectionPopupAction::EditMathAsText(0),
                SelectionPopupAction::SaveAsSticker,
                SelectionPopupAction::Cut,
                SelectionPopupAction::Duplicate,
                SelectionPopupAction::Delete,
            ]
        );
        let flat: Vec<SelectionPopupItem> =
            math_spec.primary_groups.iter().flatten().copied().collect();
        assert_eq!(flat[0].icon, Icon::Edit);
        assert_eq!(flat[1].icon, Icon::Sticker);
    }

    #[test]
    fn group_context_selects_every_member_and_ungroup_restores_group_action() {
        let (ctx, mut app) = setup_editor_with_shape();
        app.session
            .execute(
                "shape.insert",
                &json!({ "kind": "Ellipse", "x1": 420.0, "y1": 220.0, "x2": 520.0, "y2": 320.0 }),
            )
            .unwrap();
        app.view.selected_objects = vec![SelectedObject::Shape(0), SelectedObject::Shape(1)];
        assert!(crate::set_selection_grouped(&mut app, true));
        let group_id = app.session.doc.shapes[0].group_id;
        assert!(group_id > 0);
        assert_eq!(app.session.doc.shapes[1].group_id, group_id);

        app.view.clear_selection();
        app.view.selected_object = Some(SelectedObject::Shape(1));
        app.view.selected_objects = vec![SelectedObject::Shape(1)];
        let grouped_ctx = SelectionContext::from_app(&app).unwrap();
        assert_eq!(grouped_ctx.objects.len(), 2);
        assert!(grouped_ctx.objects.contains(&SelectedObject::Shape(0)));
        assert!(grouped_ctx.objects.contains(&SelectedObject::Shape(1)));
        assert!(!grouped_ctx.can_group);
        assert!(grouped_ctx.can_ungroup);
        let grouped_spec = build_selection_popup_spec(&grouped_ctx);
        assert!(
            grouped_spec
                .primary_groups
                .iter()
                .flatten()
                .any(|item| item.action == SelectionPopupAction::Ungroup)
        );

        execute_action(&mut app, &ctx, SelectionPopupAction::Ungroup);
        assert_eq!(app.session.doc.shapes[0].group_id, 0);
        assert_eq!(app.session.doc.shapes[1].group_id, 0);
        let ungrouped_ctx = SelectionContext::from_app(&app).unwrap();
        assert!(ungrouped_ctx.can_group);
        assert!(!ungrouped_ctx.can_ungroup);
    }

    #[test]
    fn selection_popup_and_bottom_hud_use_standardized_heights_and_dock_corners() {
        for (touch, expected_popup_h, expected_hud_h) in [
            (
                false,
                POPUP_HEIGHT_DESKTOP,
                crate::bottom_hud::CAPSULE_HEIGHT_DESKTOP,
            ),
            (
                true,
                POPUP_HEIGHT_TOUCH,
                crate::bottom_hud::CAPSULE_HEIGHT_TOUCH,
            ),
        ] {
            let (ctx, mut app) = setup_editor_with_shape();
            app.view.touch_ergonomics_active = touch;
            let mut time = 0.40_f64;
            settle_frames(&ctx, &mut app, 4, &mut time);

            let popup_rect = app
                .view
                .selection_popup
                .last_rect
                .expect("selection popup rect");
            let hud_rect = app.view.last_bottom_hud_rect.expect("bottom hud rect");
            assert!(
                (popup_rect.height() - expected_popup_h).abs() <= 0.5,
                "touch={touch}: expected selection popup height {expected_popup_h}, got {popup_rect:?}"
            );
            assert!(
                (hud_rect.height() - expected_hud_h).abs() <= 0.5,
                "touch={touch}: expected bottom HUD height {expected_hud_h}, got {hud_rect:?}"
            );
            assert!(
                f32::from(popup_corner_radius(&app)) < popup_rect.height() * 0.4,
                "touch={touch}: selection popup corners must match rounded-rect floating dock style"
            );
        }
    }

    #[test]
    fn positioning_respects_rotation_handle_top_tray_and_flips_below() {
        let canvas = Rect::from_min_max(pos2(0.0, 50.0), pos2(1280.0, 800.0));
        let popup_size = Vec2::new(256.0, POPUP_HEIGHT_DESKTOP);
        let top_tray = Rect::from_min_max(pos2(400.0, 56.0), pos2(880.0, 104.0));

        // 1. Plenty of room above selection + rotation handle -> sits above top_clearance_y.
        let mid_anchor = SelectionAnchorGeometry {
            box_rect: Rect::from_min_max(pos2(520.0, 280.0), pos2(680.0, 380.0)),
            top_clearance_y: 237.0,
            bottom_clearance_y: 396.0,
        };
        let pos_above =
            compute_popup_position(mid_anchor, popup_size, canvas, Some(top_tray), None);
        assert!(
            pos_above.y + popup_size.y <= mid_anchor.top_clearance_y - 9.0,
            "expected popup above rotation handle ({:?} vs {})",
            pos_above,
            mid_anchor.top_clearance_y
        );

        // 2. Selection near top tray -> flips below bottom_clearance_y.
        let high_anchor = SelectionAnchorGeometry {
            box_rect: Rect::from_min_max(pos2(520.0, 140.0), pos2(680.0, 220.0)),
            top_clearance_y: 100.0,
            bottom_clearance_y: 236.0,
        };
        let pos_below =
            compute_popup_position(high_anchor, popup_size, canvas, Some(top_tray), None);
        assert!(
            pos_below.y >= high_anchor.bottom_clearance_y + 9.0,
            "expected popup to flip below selection ({:?} vs {})",
            pos_below,
            high_anchor.bottom_clearance_y
        );

        // 3. Oversized selection spanning entire canvas -> clamps cleanly inside safe canvas area.
        let huge_anchor = SelectionAnchorGeometry {
            box_rect: Rect::from_min_max(pos2(40.0, 20.0), pos2(1200.0, 820.0)),
            top_clearance_y: -14.0,
            bottom_clearance_y: 854.0,
        };
        let pos_clamped =
            compute_popup_position(huge_anchor, popup_size, canvas, Some(top_tray), None);
        assert!(pos_clamped.y >= top_tray.bottom() + 8.0);
        assert!(pos_clamped.y + popup_size.y <= canvas.bottom() - 12.0);

        // 4. Selection near left floating color dock -> nudges right of color dock.
        let dock_rect = Rect::from_min_max(pos2(12.0, 220.0), pos2(64.0, 520.0));
        let left_anchor = SelectionAnchorGeometry {
            box_rect: Rect::from_min_max(pos2(20.0, 320.0), pos2(90.0, 400.0)),
            top_clearance_y: 277.0,
            bottom_clearance_y: 416.0,
        };
        let pos_avoid = compute_popup_position(
            left_anchor,
            popup_size,
            canvas,
            Some(top_tray),
            Some(dock_rect),
        );
        let placed = Rect::from_min_size(pos_avoid, popup_size);
        assert!(
            !placed.intersects(dock_rect),
            "popup {placed:?} overlapped color dock {dock_rect:?}"
        );
    }

    #[test]
    fn visibility_suppressed_during_drag_modal_popover_text_edit_and_read_only() {
        let (_ctx, mut app) = setup_editor_with_shape();
        let canvas_rect = app.view.last_canvas_rect.unwrap();
        assert!(should_show_selection_popup(&app, canvas_rect));

        app.view.selection_drag = Some(crate::SelectionDragState {
            touch_id: None,
            mode: crate::SelectionDragMode::Marquee {
                start: [200.0, 240.0],
                current: [240.0, 280.0],
                additive: false,
            },
        });
        assert!(!should_show_selection_popup(&app, canvas_rect));
        app.view.selection_drag = None;

        app.view.elements_popover_open = true;
        assert!(!should_show_selection_popup(&app, canvas_rect));
        app.view.elements_popover_open = false;

        app.view.color_picker.open = true;
        assert!(!should_show_selection_popup(&app, canvas_rect));
        app.view.color_picker.open = false;

        app.view.smoothing_popover_open = true;
        assert!(!should_show_selection_popup(&app, canvas_rect));
        app.view.smoothing_popover_open = false;

        app.view.snap_popover_open = true;
        assert!(!should_show_selection_popup(&app, canvas_rect));
        app.view.snap_popover_open = false;

        app.view.text_editing = true;
        assert!(!should_show_selection_popup(&app, canvas_rect));
        app.view.text_editing = false;

        app.view.active_modal = Some(crate::modal::ActiveModal::Export);
        assert!(!should_show_selection_popup(&app, canvas_rect));
        app.view.active_modal = None;

        app.session.set_read_only(true);
        assert!(!should_show_selection_popup(&app, canvas_rect));
    }

    fn click_point(ctx: &egui::Context, app: &mut PaperCraftApp, pos: Pos2, time: &mut f64) {
        for pressed in [true, false] {
            *time += 0.02;
            step_editor(
                ctx,
                app,
                Vec2::new(1280.0, 800.0),
                *time,
                0.02,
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
    }

    fn settle_frames(ctx: &egui::Context, app: &mut PaperCraftApp, count: usize, time: &mut f64) {
        for _ in 0..count {
            *time += 0.05;
            step_editor(ctx, app, Vec2::new(1280.0, 800.0), *time, 0.05, Vec::new());
        }
    }

    #[test]
    fn popup_buttons_duplicate_cut_copy_delete_save_sticker_and_edit_text() {
        let (ctx, mut app) = setup_editor_with_shape();
        let mut time = 0.40_f64;

        // 1. Click Duplicate -> adds a 2nd shape and keeps selection on the duplicate.
        let dup_pos = primary_button_center_for_app(&app, SelectionPopupAction::Duplicate).unwrap();
        click_point(&ctx, &mut app, dup_pos, &mut time);
        assert_eq!(app.session.doc.shapes.len(), 2);
        assert_eq!(app.view.selected_objects, vec![SelectedObject::Shape(1)]);
        settle_frames(&ctx, &mut app, 3, &mut time);

        // 2. Click overflow (...) and then Copy -> copies to clipboard while keeping shape on page.
        let more_pos = overflow_button_center(&app);
        click_point(&ctx, &mut app, more_pos, &mut time);
        assert!(app.view.selection_popup.overflow_open);
        settle_frames(&ctx, &mut app, 1, &mut time);
        let copy_pos = app
            .view
            .selection_popup
            .last_overflow_rect
            .unwrap()
            .center();
        click_point(&ctx, &mut app, copy_pos, &mut time);
        assert!(!app.view.selection_popup.overflow_open);
        assert!(app.session.clipboard.is_some());
        assert_eq!(app.session.doc.shapes.len(), 2);

        // 3. Click Cut -> removes selected shape (1 left) and clears selection.
        let cut_pos = primary_button_center_for_app(&app, SelectionPopupAction::Cut).unwrap();
        click_point(&ctx, &mut app, cut_pos, &mut time);
        assert_eq!(app.session.doc.shapes.len(), 1);
        assert!(app.view.selected_objects.is_empty());

        // 4. Select remaining shape and click Save as Sticker -> opens SaveSticker modal.
        app.view.selected_object = Some(SelectedObject::Shape(0));
        app.view.selected_objects = vec![SelectedObject::Shape(0)];
        settle_frames(&ctx, &mut app, 4, &mut time);
        let sticker_pos =
            primary_button_center_for_app(&app, SelectionPopupAction::SaveAsSticker).unwrap();
        click_point(&ctx, &mut app, sticker_pos, &mut time);
        assert_eq!(
            app.view.active_modal,
            Some(crate::modal::ActiveModal::SaveSticker)
        );
        assert_eq!(app.view.selected_objects, vec![SelectedObject::Shape(0)]);
        crate::modal::close(&mut app);

        // 5. Click Delete -> removes remaining shape.
        settle_frames(&ctx, &mut app, 4, &mut time);
        let delete_pos = primary_button_center_for_app(&app, SelectionPopupAction::Delete).unwrap();
        click_point(&ctx, &mut app, delete_pos, &mut time);
        assert!(app.session.doc.shapes.is_empty());
    }

    #[test]
    fn popup_exposes_edit_text_for_single_text_selection() {
        let (ctx, mut app) = setup_editor_with_shape();
        let mut time = 0.40_f64;
        app.session
            .execute(
                "text.insert",
                &json!({ "text": "Hello", "x": 200.0, "y": 240.0 }),
            )
            .unwrap();
        app.view.selected_object = Some(SelectedObject::Text(0));
        app.view.selected_objects = vec![SelectedObject::Text(0)];
        app.view.selected_text = Some(0);
        settle_frames(&ctx, &mut app, 4, &mut time);

        let edit_pos =
            primary_button_center_for_app(&app, SelectionPopupAction::EditText(0)).unwrap();
        click_point(&ctx, &mut app, edit_pos, &mut time);
        assert!(app.view.text_editing);
        assert_eq!(app.view.text_edit_index, Some(0));
    }

    #[test]
    fn legacy_math_block_popup_edits_directly_inline_as_text_without_modal() {
        let (ctx, mut app) = setup_editor_with_shape();
        let mut time = 0.60_f64;
        app.session
            .execute(
                "math.insert",
                &json!({
                    "latex": r"x^2 + y^2 = r^2",
                    "display_mode": true,
                    "center_x": 320.0,
                    "center_y": 260.0,
                }),
            )
            .unwrap();
        app.view.selected_object = Some(SelectedObject::Image(0));
        app.view.selected_objects = vec![SelectedObject::Image(0)];
        settle_frames(&ctx, &mut app, 4, &mut time);

        // Clicking floating Edit opens normal inline text editing directly without any separate modal.
        let edit_btn = primary_button_center_for_app(&app, SelectionPopupAction::EditMathAsText(0))
            .expect("floating Edit Text button on selected math block");
        click_point(&ctx, &mut app, edit_btn, &mut time);
        assert_eq!(app.view.active_modal, None);
        assert!(app.view.text_editing);
        assert_eq!(app.view.text_draft, r"$$x^2 + y^2 = r^2$$");
        assert_eq!(app.session.doc.texts.len(), 1);
        assert!(app.session.doc.images.is_empty());
    }
}

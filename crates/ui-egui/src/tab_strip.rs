//! Strip of open notebook tabs shown above the editor toolbar and the Home header.
//!
//! The strip keeps a Home tab pinned to the left edge, one tab per open notebook
//! (cover swatch, title, and close button), and a New Notebook button at the right
//! edge. Open tabs are view-only state: switching and closing go through the same
//! notebook commands used everywhere else in the app.

use std::sync::Arc;

use egui::{Color32, CornerRadius, FontId, Rect, Sense, Stroke, StrokeKind, Vec2, pos2};
use papercraft_doc::{Document, ToolbarPosition};

use crate::icons::{Icon, paint_icon};
use crate::theme::Tokens;
use crate::{AppScreen, PaperCraftApp};

/// Total height of the horizontal tab strip panel.
pub(crate) const TAB_STRIP_HEIGHT: f32 = 46.0;
/// Total width of the vertical tab strip rail when docked Left or Right.
pub(crate) const TAB_STRIP_VERTICAL_WIDTH: f32 = 46.0;
const TAB_TOP_GAP: f32 = 5.0;
const TAB_HEIGHT: f32 = TAB_STRIP_HEIGHT - TAB_TOP_GAP;
const VERT_TAB_WIDTH: f32 = TAB_STRIP_VERTICAL_WIDTH - TAB_TOP_GAP;
const VERT_HOME_HEIGHT: f32 = 42.0;
const VERT_TAB_HEIGHT: f32 = 48.0;
const VERT_COVER_SIZE: Vec2 = Vec2::new(16.0, 22.0);
const VERT_CLOSE_SIZE: f32 = 15.0;
const VERT_CLOSE_ICON_DIM: f32 = 11.0;
const VERT_SEPARATOR_HALF_W: f32 = 9.0;
const HOME_TAB_WIDTH: f32 = 48.0;
const TAB_MAX_WIDTH: f32 = 268.0;
const TAB_MIN_WIDTH: f32 = 56.0;
const TAB_CLOSE_MIN_WIDTH: f32 = 84.0;
const TAB_GAP: f32 = 2.0;
const TAB_RADIUS: u8 = 10;
const HOVER_TAB_RADIUS: u8 = 8;
const TAB_PAD_X: f32 = 12.0;
const TAB_COVER_SIZE: Vec2 = Vec2::new(13.0, 18.0);
const TAB_COVER_GAP: f32 = 8.0;
const TAB_CLOSE_SIZE: f32 = 20.0;
const TAB_CLOSE_ICON_DIM: f32 = 14.0;
const TAB_INFO_SIZE: f32 = 20.0;
const TAB_INFO_ICON_DIM: f32 = 13.0;
const TAB_INFO_MIN_WIDTH: f32 = 96.0;
const TAB_FONT_SIZE: f32 = 13.5;
const TAB_ICON_DIM: f32 = 19.0;
const NEW_TAB_ICON_DIM: f32 = 20.0;
const NEW_TAB_SIZE: f32 = 38.0;
const SEPARATOR_HALF_H: f32 = 10.0;
const TAB_DRAG_THRESHOLD: f32 = 6.0;
/// Upper bound on simultaneously open notebook tabs.
pub(crate) const MAX_OPEN_TABS: usize = 32;

/// One open notebook tab, keyed by notebook id with a cached notebook slot index.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenTab {
    pub id: String,
    pub index: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TabAction {
    Home,
    Activate(usize),
    Rename(usize),
    Close(usize),
    CloseOthers(usize),
    Move { from: usize, to: usize },
    NewNotebook,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TabOfflineState {
    Ready,
    Saving,
    Unavailable,
}

#[derive(Clone, Copy, Debug)]
struct TabMetaInfo {
    updated_at_ms: i64,
    created_at_ms: i64,
    sync_status: papercraft_sync::EntitySyncStatus,
    offline_state: TabOfflineState,
    read_only: bool,
}

/// Rendered strip geometry, used to merge the active tab into the panel adjacent to it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct TabStripOutput {
    pub rect: Rect,
    pub active_span: Option<(f32, f32)>,
    pub position: ToolbarPosition,
    pub bridged: bool,
    pub interactive_hold: bool,
}

impl Default for TabStripOutput {
    fn default() -> Self {
        Self {
            rect: Rect::NOTHING,
            active_span: None,
            position: ToolbarPosition::Top,
            bridged: false,
            interactive_hold: false,
        }
    }
}

/// Returns the fixed thickness (height when horizontal, width when vertical) of the tab strip.
pub(crate) fn strip_extent(pos: ToolbarPosition) -> f32 {
    if pos.is_horizontal() {
        TAB_STRIP_HEIGHT
    } else {
        TAB_STRIP_VERTICAL_WIDTH
    }
}

fn resolve_tab(notebooks: &[Arc<Document>], tab: &OpenTab) -> Option<usize> {
    if tab.id.is_empty() {
        return notebooks
            .get(tab.index)
            .filter(|doc| doc.id.is_empty())
            .map(|_| tab.index);
    }
    if notebooks.get(tab.index).is_some_and(|doc| doc.id == tab.id) {
        return Some(tab.index);
    }
    notebooks.iter().position(|doc| doc.id == tab.id)
}

/// Re-resolves open tabs against the current notebook list, drops tabs whose notebook
/// no longer exists, and makes sure the notebook open in the editor has a tab.
pub(crate) fn sync_open_tabs(app: &mut PaperCraftApp) {
    let notebooks = &app.session.notebooks;
    let mut seen: Vec<usize> = Vec::with_capacity(app.view.open_tabs.len() + 1);
    app.view
        .open_tabs
        .retain_mut(|tab| match resolve_tab(notebooks, tab) {
            Some(index) if !seen.contains(&index) => {
                tab.index = index;
                seen.push(index);
                true
            }
            _ => false,
        });

    let active = app.session.active_notebook;
    if app.view.screen != AppScreen::Editor || active >= app.session.notebooks.len() {
        return;
    }
    if !seen.contains(&active) {
        app.view.open_tabs.push(OpenTab {
            id: app.session.notebooks[active].id.clone(),
            index: active,
        });
    }
    while app.view.open_tabs.len() > MAX_OPEN_TABS {
        match app
            .view
            .open_tabs
            .iter()
            .position(|tab| tab.index != active)
        {
            Some(oldest) => {
                app.view.open_tabs.remove(oldest);
            }
            None => break,
        }
    }
}

/// Closes the tab at `pos`; closing the active tab switches to its neighbor, or
/// returns Home when no other tabs remain open.
pub(crate) fn close_tab(app: &mut PaperCraftApp, pos: usize) {
    if pos >= app.view.open_tabs.len() {
        return;
    }
    let closing = app.view.open_tabs.remove(pos);
    let was_active =
        app.view.screen == AppScreen::Editor && closing.index == app.session.active_notebook;
    if !was_active {
        return;
    }
    if app.view.open_tabs.is_empty() {
        let _ = crate::navigation::navigate_back_from_editor(app);
        app.clear_local_logical_session_state_now();
        return;
    }
    let next_pos = pos.min(app.view.open_tabs.len() - 1);
    let next_index = app.view.open_tabs[next_pos].index;
    crate::open_notebook_in_editor(app, next_index);
}

/// Closes whichever tab corresponds to the active notebook, or returns Home if none.
pub(crate) fn close_active_tab(app: &mut PaperCraftApp) {
    sync_open_tabs(app);
    if let Some(pos) = app
        .view
        .open_tabs
        .iter()
        .position(|tab| tab.index == app.session.active_notebook)
    {
        close_tab(app, pos);
    } else if app.view.screen == AppScreen::Editor {
        let _ = crate::navigation::navigate_back_from_editor(app);
    }
}

/// Reorders the open tab at `from` to position `to` in the strip.
pub(crate) fn move_tab(app: &mut PaperCraftApp, from: usize, to: usize) {
    let len = app.view.open_tabs.len();
    if len < 2 || from >= len || to >= len || from == to {
        return;
    }
    let tab = app.view.open_tabs.remove(from);
    app.view.open_tabs.insert(to, tab);
}

/// Closes every open tab except the one at `keep_pos`, activating the kept tab if needed.
pub(crate) fn close_other_tabs(app: &mut PaperCraftApp, keep_pos: usize) {
    let Some(kept) = app.view.open_tabs.get(keep_pos).cloned() else {
        return;
    };
    let keep_index = kept.index;
    app.view.open_tabs = vec![kept];
    if app.view.screen == AppScreen::Editor && app.session.active_notebook != keep_index {
        crate::open_notebook_in_editor(app, keep_index);
    }
}

fn apply_action(app: &mut PaperCraftApp, action: TabAction) {
    match action {
        TabAction::Home => {
            let at_clean_root = app.view.screen == AppScreen::Home
                && crate::library_folders::current_scope(app)
                    == crate::library_folders::LibraryScope::All
                && app.view.library_history.is_empty()
                && !app.view.library_sidebar_drawer_open;
            if !at_clean_root {
                crate::navigation::navigate_to_home_root(app);
            }
        }
        TabAction::Activate(index) => {
            if app.view.screen != AppScreen::Editor || app.session.active_notebook != index {
                crate::open_notebook_in_editor(app, index);
            }
        }
        TabAction::Rename(index) => {
            if !app.session.is_notebook_read_only(index) {
                crate::folder_modals::open_rename_notebook(app, index);
            }
        }
        TabAction::Close(pos) => close_tab(app, pos),
        TabAction::CloseOthers(keep_pos) => close_other_tabs(app, keep_pos),
        TabAction::Move { from, to } => move_tab(app, from, to),
        TabAction::NewNotebook => {
            crate::modal::open(app, crate::modal::ActiveModal::NewNotebook);
        }
    }
}

fn tab_strip_margin(pos: ToolbarPosition) -> egui::Margin {
    match pos {
        ToolbarPosition::Top => egui::Margin {
            left: 6,
            right: 6,
            top: 5,
            bottom: 0,
        },
        ToolbarPosition::Bottom => egui::Margin {
            left: 6,
            right: 6,
            top: 0,
            bottom: 5,
        },
        ToolbarPosition::Left => egui::Margin {
            left: 5,
            right: 0,
            top: 6,
            bottom: 6,
        },
        ToolbarPosition::Right => egui::Margin {
            left: 0,
            right: 5,
            top: 6,
            bottom: 6,
        },
    }
}

fn tab_strip_content_scope_id(screen: AppScreen, pos: ToolbarPosition) -> egui::Id {
    egui::Id::unique(("papercraft_tab_strip_content_scope", screen, pos))
}

fn draw_strip_in_frame_ui(
    app: &PaperCraftApp,
    ui: &mut egui::Ui,
    pos: ToolbarPosition,
    t: &Tokens,
    out: &mut TabStripOutput,
) -> Option<TabAction> {
    let scope_id = tab_strip_content_scope_id(app.view.screen, pos);
    ui.scope_builder(egui::UiBuilder::new().scope_id(scope_id), |ui| {
        let (action, hold) = if pos.is_horizontal() {
            let (strip_rect, _) = ui.allocate_exact_size(
                Vec2::new(ui.available_width().max(0.0), TAB_HEIGHT),
                Sense::hover(),
            );
            draw_strip(app, ui, strip_rect, pos, t, &mut out.active_span)
        } else {
            let (strip_rect, _) = ui.allocate_exact_size(
                Vec2::new(VERT_TAB_WIDTH, ui.available_height().max(0.0)),
                Sense::hover(),
            );
            draw_vertical_strip(app, ui, strip_rect, pos, t, &mut out.active_span)
        };
        out.interactive_hold = hold;
        action
    })
    .inner
}

/// Renders the tab strip on the active toolbar edge and applies any tab interaction.
pub(crate) fn show(app: &mut PaperCraftApp, ui: &mut egui::Ui) -> TabStripOutput {
    sync_open_tabs(app);
    let t = Tokens::for_prefs(&app.session.prefs);
    let pos = app.session.prefs.toolbar_position;
    let frame = egui::Frame::new()
        .fill(t.tab_strip_bg)
        .inner_margin(tab_strip_margin(pos));
    let mut out = TabStripOutput {
        position: pos,
        bridged: true,
        ..Default::default()
    };
    let mut action = None;
    let panel = match pos {
        ToolbarPosition::Top => egui::Panel::top("papercraft_tab_strip")
            .resizable(false)
            .show_separator_line(false)
            .exact_size(TAB_STRIP_HEIGHT)
            .frame(frame),
        ToolbarPosition::Bottom => egui::Panel::bottom("papercraft_tab_strip_bottom")
            .resizable(false)
            .show_separator_line(false)
            .exact_size(TAB_STRIP_HEIGHT)
            .frame(frame),
        ToolbarPosition::Left => egui::Panel::left("papercraft_tab_strip_left")
            .resizable(false)
            .show_separator_line(false)
            .exact_size(TAB_STRIP_VERTICAL_WIDTH)
            .frame(frame),
        ToolbarPosition::Right => egui::Panel::right("papercraft_tab_strip_right")
            .resizable(false)
            .show_separator_line(false)
            .exact_size(TAB_STRIP_VERTICAL_WIDTH)
            .frame(frame),
    };
    let panel_resp = panel.show(ui, |ui| {
        action = draw_strip_in_frame_ui(app, ui, pos, &t, &mut out);
    });
    out.rect = panel_resp.response.rect;
    app.view.last_tab_strip_rect =
        (out.rect.is_finite() && out.rect.is_positive()).then_some(out.rect);
    if let Some(action) = action {
        apply_action(app, action);
        ui.ctx().request_repaint();
    }
    out
}

/// Renders the tab strip directly inside an already-positioned container (used during combined
/// auto-hide slide transitions so tabs and toolbar glide smoothly as one piece).
pub(crate) fn show_embedded(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    pos: ToolbarPosition,
    t: &Tokens,
) -> TabStripOutput {
    sync_open_tabs(app);
    let frame = egui::Frame::new()
        .fill(t.tab_strip_bg)
        .inner_margin(tab_strip_margin(pos));
    let mut out = TabStripOutput {
        position: pos,
        bridged: true,
        ..Default::default()
    };
    let mut action = None;
    let frame_resp = frame.show(ui, |ui| {
        action = draw_strip_in_frame_ui(app, ui, pos, t, &mut out);
    });
    out.rect = frame_resp.response.rect;
    app.view.last_tab_strip_rect =
        (out.rect.is_finite() && out.rect.is_positive()).then_some(out.rect);
    if let Some(action) = action {
        apply_action(app, action);
        ui.ctx().request_repaint();
    }
    out
}

/// Hides the border between the active tab and the adjacent toolbar/header panel on all four edges.
pub(crate) fn paint_active_tab_bridge(ui: &egui::Ui, out: &TabStripOutput, t: &Tokens) {
    if !out.rect.is_finite() || !out.rect.is_positive() || !out.bridged {
        return;
    }
    let Some((start, end)) = out.active_span else {
        return;
    };
    if end - start <= 2.0 {
        return;
    }
    let bridge = match out.position {
        ToolbarPosition::Top => {
            let y = out.rect.bottom();
            Rect::from_min_max(pos2(start + 1.0, y - 1.0), pos2(end - 1.0, y + 1.0))
        }
        ToolbarPosition::Bottom => {
            let y = out.rect.top();
            Rect::from_min_max(pos2(start + 1.0, y - 1.5), pos2(end - 1.0, y + 1.5))
        }
        ToolbarPosition::Left => {
            let x = out.rect.right();
            Rect::from_min_max(pos2(x - 1.5, start + 1.0), pos2(x + 1.5, end - 1.0))
        }
        ToolbarPosition::Right => {
            let x = out.rect.left();
            Rect::from_min_max(pos2(x - 1.5, start + 1.0), pos2(x + 1.5, end - 1.0))
        }
    };
    ui.painter()
        .rect_filled(bridge, CornerRadius::ZERO, t.header_bg);
}

fn tab_corner_radius(pos: ToolbarPosition) -> CornerRadius {
    match pos {
        ToolbarPosition::Top => CornerRadius {
            nw: TAB_RADIUS,
            ne: TAB_RADIUS,
            sw: 0,
            se: 0,
        },
        ToolbarPosition::Bottom => CornerRadius {
            nw: 0,
            ne: 0,
            sw: TAB_RADIUS,
            se: TAB_RADIUS,
        },
        ToolbarPosition::Left => CornerRadius {
            nw: TAB_RADIUS,
            ne: 0,
            sw: TAB_RADIUS,
            se: 0,
        },
        ToolbarPosition::Right => CornerRadius {
            nw: 0,
            ne: TAB_RADIUS,
            sw: 0,
            se: TAB_RADIUS,
        },
    }
}

struct TabChromeStyle {
    active: bool,
    hover_t: f32,
    pos: ToolbarPosition,
    drag_source: bool,
}

fn paint_tab_chrome(painter: &egui::Painter, rect: Rect, style: TabChromeStyle, t: &Tokens) {
    if style.drag_source {
        let shrink = if style.pos.is_vertical() {
            Vec2::new(2.0, 1.0)
        } else {
            Vec2::new(1.0, 2.0)
        };
        let slot_rect = rect.shrink2(shrink);
        painter.rect_filled(
            slot_rect,
            CornerRadius::same(HOVER_TAB_RADIUS),
            t.tab_strip_fg.gamma_multiply(0.08),
        );
        painter.rect_stroke(
            slot_rect,
            CornerRadius::same(HOVER_TAB_RADIUS),
            Stroke::new(1.0, t.tab_strip_fg.gamma_multiply(0.24)),
            StrokeKind::Inside,
        );
    } else if style.active {
        painter.rect_filled(rect, tab_corner_radius(style.pos), t.header_bg);
    } else if style.hover_t > 0.01 {
        let fill = crate::motion::lerp_color(
            Color32::TRANSPARENT,
            t.header_bg.gamma_multiply(0.55),
            style.hover_t,
        );
        let shrink = if style.pos.is_vertical() {
            Vec2::new(2.0, 0.0)
        } else {
            Vec2::new(0.0, 2.0)
        };
        painter.rect_filled(
            rect.shrink2(shrink),
            CornerRadius::same(HOVER_TAB_RADIUS),
            fill,
        );
    }
}

fn tab_separator_color(t: &Tokens) -> Color32 {
    t.tab_strip_fg
        .gamma_multiply(if t.is_dark { 0.18 } else { 0.22 })
}

fn paint_separator(painter: &egui::Painter, x: f32, cy: f32, t: &Tokens) {
    painter.line_segment(
        [
            pos2(x, cy - SEPARATOR_HALF_H),
            pos2(x, cy + SEPARATOR_HALF_H),
        ],
        Stroke::new(1.0, tab_separator_color(t)),
    );
}

fn paint_horizontal_separator(painter: &egui::Painter, cx: f32, y: f32, t: &Tokens) {
    painter.line_segment(
        [
            pos2(cx - VERT_SEPARATOR_HALF_W, y),
            pos2(cx + VERT_SEPARATOR_HALF_W, y),
        ],
        Stroke::new(1.0, tab_separator_color(t)),
    );
}

fn tab_title_galley(
    ui: &egui::Ui,
    title: &str,
    max_w: f32,
    color: Color32,
    bold: bool,
) -> Arc<egui::Galley> {
    let label = if title.trim().is_empty() {
        "Untitled"
    } else {
        title
    };
    let font_id = if bold {
        crate::theme::ui_bold_font(TAB_FONT_SIZE)
    } else {
        FontId::proportional(TAB_FONT_SIZE)
    };
    let mut job = egui::text::LayoutJob::single_section(
        label.to_string(),
        egui::TextFormat {
            font_id,
            color,
            ..Default::default()
        },
    );
    job.wrap.max_width = max_w.max(8.0);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    job.wrap.overflow_character = Some('…');
    ui.painter().layout_job(job)
}

struct TabSlot {
    pos: usize,
    rect: Rect,
    active: bool,
    hovered: bool,
}

fn inactive_tab_fg(hover_t: f32, muted_at_rest: bool, t: &Tokens) -> Color32 {
    let rest = if muted_at_rest {
        if t.tab_strip_fg_muted == Color32::WHITE {
            t.tab_strip_fg_muted.gamma_multiply(0.78)
        } else {
            t.tab_strip_fg_muted
        }
    } else {
        t.tab_strip_fg
    };
    let hover_bg = crate::motion::lerp_color(t.tab_strip_bg, t.header_bg, 0.55);
    let hover_target = if crate::theme::wcag_contrast(t.header_fg, hover_bg)
        > crate::theme::wcag_contrast(t.tab_strip_fg, hover_bg)
    {
        t.header_fg
    } else {
        t.tab_strip_fg
    };
    crate::motion::lerp_color(rest, hover_target, hover_t)
}

struct HomeTabStyle {
    on_home: bool,
    pos: ToolbarPosition,
}

fn draw_home_tab(
    ui: &mut egui::Ui,
    base_id: egui::Id,
    home_rect: Rect,
    style: HomeTabStyle,
    t: &Tokens,
) -> (egui::Response, Option<TabAction>) {
    let home_resp = ui
        .interact(home_rect, base_id.with("home"), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(
            "Home (Shortcut: H)\nReturn to the main Library root to browse, search, and organize all of your notebooks.",
        );
    let home_hover_t = crate::motion::hover_factor(
        ui.ctx(),
        base_id.with("home_hov"),
        home_resp.contains_pointer() && !style.on_home,
    );
    paint_tab_chrome(
        ui.painter(),
        home_rect,
        TabChromeStyle {
            active: style.on_home,
            hover_t: home_hover_t,
            pos: style.pos,
            drag_source: false,
        },
        t,
    );
    let home_fg = if style.on_home {
        if t.is_dark
            && !t.has_custom_icon_color
            && crate::theme::wcag_contrast(t.accent, t.header_bg) >= 3.0
        {
            t.accent
        } else {
            t.header_active_fg
        }
    } else {
        inactive_tab_fg(home_hover_t, true, t)
    };
    paint_icon(
        ui.painter(),
        Rect::from_center_size(home_rect.center(), Vec2::splat(TAB_ICON_DIM)),
        Icon::Home,
        home_fg,
    );
    let action = home_resp.clicked().then_some(TabAction::Home);
    (home_resp, action)
}

fn draw_new_tab_button(
    ui: &mut egui::Ui,
    base_id: egui::Id,
    new_rect: Rect,
    t: &Tokens,
) -> Option<TabAction> {
    let new_resp = ui
        .interact(new_rect, base_id.with("new"), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("New Notebook\nCreate a notebook and open it in a new tab.");
    let new_hover_t =
        crate::motion::hover_factor(ui.ctx(), base_id.with("new_hov"), new_resp.hovered());
    if new_hover_t > 0.01 {
        ui.painter().rect_filled(
            new_rect,
            CornerRadius::same(TAB_RADIUS),
            crate::motion::lerp_color(
                Color32::TRANSPARENT,
                t.header_bg.gamma_multiply(0.75),
                new_hover_t,
            ),
        );
    }
    crate::icons::paint_strong_icon(
        ui.painter(),
        Rect::from_center_size(new_rect.center(), Vec2::splat(NEW_TAB_ICON_DIM)),
        Icon::Plus,
        inactive_tab_fg(new_hover_t, true, t),
    );
    new_resp.clicked().then_some(TabAction::NewNotebook)
}

struct NotebookTabDraw<'a> {
    pos_idx: usize,
    tab_count: usize,
    tab: &'a OpenTab,
    rect: Rect,
    active: bool,
    bold_title: bool,
    touch_ergonomics: bool,
    require_hold_to_drag: bool,
    is_drag_source: bool,
    suppress_click: bool,
    title: &'a str,
    cover: papercraft_doc::NotebookCover,
    custom_cover: Option<&'a papercraft_doc::EmbeddedCoverImage>,
    doc: &'a papercraft_doc::Document,
    prefs: &'a papercraft_doc::UserStudioConfig,
    meta: TabMetaInfo,
    toolbar_pos: ToolbarPosition,
}

#[derive(Clone, Copy, Debug)]
struct TabDragState {
    from_pos: usize,
    tab_index: usize,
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

fn read_drag_snapshot(ui: &egui::Ui) -> DragInputSnapshot {
    ui.input(|i| DragInputSnapshot {
        primary_pressed: i.pointer.primary_pressed(),
        primary_down: i.pointer.primary_down(),
        primary_released: i.pointer.primary_released(),
        escape_pressed: i.key_pressed(egui::Key::Escape),
        pointer_pos: i.pointer.latest_pos().or_else(|| i.pointer.interact_pos()),
        press_origin: i.pointer.press_origin(),
    })
}

fn load_tab_drag_state(
    ctx: &egui::Context,
    drag_id: egui::Id,
    tabs: &[OpenTab],
    snap: &DragInputSnapshot,
) -> Option<TabDragState> {
    if tabs.len() < 2 || snap.primary_pressed || (!snap.primary_down && !snap.primary_released) {
        ctx.data_mut(|d| d.remove::<TabDragState>(drag_id));
        return None;
    }
    let mut ds = ctx.data(|d| d.get_temp::<TabDragState>(drag_id))?;
    if tabs
        .get(ds.from_pos)
        .is_none_or(|tab| tab.index != ds.tab_index)
    {
        let Some(new_pos) = tabs.iter().position(|tab| tab.index == ds.tab_index) else {
            ctx.data_mut(|d| d.remove::<TabDragState>(drag_id));
            return None;
        };
        ds.from_pos = new_pos;
    }
    if snap.escape_pressed {
        ds.cancelled = true;
        ds.active = false;
        ctx.stop_dragging();
        ctx.data_mut(|d| d.insert_temp(drag_id, ds));
        return Some(ds);
    }
    if ds.cancelled {
        ds.active = false;
        ctx.data_mut(|d| d.insert_temp(drag_id, ds));
        return Some(ds);
    }
    if !ds.active
        && (snap.primary_down || snap.primary_released)
        && let Some(pos) = snap.pointer_pos
        && pos.distance(ds.start_pos) >= TAB_DRAG_THRESHOLD
    {
        ds.active = true;
    }
    ctx.data_mut(|d| d.insert_temp(drag_id, ds));
    Some(ds)
}

fn maybe_begin_tab_drag(
    ctx: &egui::Context,
    drag_id: egui::Id,
    drag_state: &mut Option<TabDragState>,
    spec: &NotebookTabDraw<'_>,
    resp: &egui::Response,
    blocked_down: bool,
    snap: &DragInputSnapshot,
) {
    if spec.tab_count < 2
        || drag_state.is_some()
        || snap.escape_pressed
        || !snap.primary_down
        || blocked_down
    {
        return;
    }
    if !(resp.drag_started() || resp.is_pointer_button_down_on()) {
        return;
    }
    let start_pos = snap
        .press_origin
        .or(snap.pointer_pos)
        .unwrap_or_else(|| spec.rect.center());
    let active = snap
        .pointer_pos
        .is_some_and(|pos| pos.distance(start_pos) >= TAB_DRAG_THRESHOLD);
    let next = TabDragState {
        from_pos: spec.pos_idx,
        tab_index: spec.tab.index,
        start_pos,
        active,
        cancelled: false,
    };
    ctx.data_mut(|d| d.insert_temp(drag_id, next));
    *drag_state = Some(next);
}

fn evaluate_tab_drag_or_hold(
    ui: &egui::Ui,
    drag_id: egui::Id,
    drag_state: &mut Option<TabDragState>,
    spec: &NotebookTabDraw<'_>,
    resp: &egui::Response,
    blocked_down: bool,
    snap: &DragInputSnapshot,
) -> (bool, bool) {
    if !spec.require_hold_to_drag {
        maybe_begin_tab_drag(
            ui.ctx(),
            drag_id,
            drag_state,
            spec,
            resp,
            blocked_down,
            snap,
        );
        return (false, false);
    }
    let can_drag = spec.tab_count >= 2
        && !snap.escape_pressed
        && !blocked_down
        && !drag_state.is_some_and(|ds| ds.cancelled);
    let external_drag_active = drag_state.is_some_and(|ds| ds.active && !ds.cancelled);
    let drag_eval =
        crate::touch_drag::evaluate_drag(ui, resp, true, can_drag, external_drag_active);
    if drag_eval.drag_started && can_drag && drag_state.is_none() && snap.primary_down {
        let start_pos = snap
            .press_origin
            .or(snap.pointer_pos)
            .unwrap_or_else(|| spec.rect.center());
        let next = TabDragState {
            from_pos: spec.pos_idx,
            tab_index: spec.tab.index,
            start_pos,
            active: true,
            cancelled: false,
        };
        ui.ctx().data_mut(|d| d.insert_temp(drag_id, next));
        *drag_state = Some(next);
    }
    (drag_eval.suppress_click, drag_eval.suppress_long_touch_menu)
}

struct TabDropTarget {
    target_pos: usize,
    indicator_coord: f32,
}

fn compute_tab_drop_target(
    slots: &[TabSlot],
    from_pos: usize,
    pointer_pos: egui::Pos2,
    horizontal: bool,
) -> Option<TabDropTarget> {
    let first_slot = slots.first()?;
    let last_slot = slots.last()?;
    let axis = if horizontal {
        pointer_pos.x
    } else {
        pointer_pos.y
    };

    let mut insert_pos = first_slot.pos;
    let mut indicator_coord = if horizontal {
        first_slot.rect.left()
    } else {
        first_slot.rect.top()
    };

    for slot in slots {
        let center = if horizontal {
            slot.rect.center().x
        } else {
            slot.rect.center().y
        };
        if axis < center {
            insert_pos = slot.pos;
            indicator_coord = if slot.pos == first_slot.pos {
                if horizontal {
                    slot.rect.left()
                } else {
                    slot.rect.top()
                }
            } else if horizontal {
                slot.rect.left() - TAB_GAP * 0.5
            } else {
                slot.rect.top() - TAB_GAP * 0.5
            };
            break;
        }
        insert_pos = slot.pos + 1;
        indicator_coord = if horizontal {
            slot.rect.right() + TAB_GAP * 0.5
        } else {
            slot.rect.bottom() + TAB_GAP * 0.5
        };
    }

    if insert_pos > last_slot.pos {
        indicator_coord = if horizontal {
            last_slot.rect.right() + TAB_GAP * 0.5
        } else {
            last_slot.rect.bottom() + TAB_GAP * 0.5
        };
    }

    let target_pos = if insert_pos > from_pos + 1 {
        insert_pos - 1
    } else if insert_pos < from_pos {
        insert_pos
    } else {
        from_pos
    };

    Some(TabDropTarget {
        target_pos,
        indicator_coord,
    })
}

fn drag_indicator_color(t: &Tokens) -> Color32 {
    if crate::theme::wcag_contrast(t.accent, t.tab_strip_bg) >= 3.0 {
        t.accent
    } else {
        t.tab_strip_fg
    }
}

struct TabDragFeedbackArgs<'a> {
    base_id: egui::Id,
    area_rect: Rect,
    slots: &'a [TabSlot],
    ds: TabDragState,
    pointer_pos: egui::Pos2,
    horizontal: bool,
}

fn paint_tab_drag_feedback(
    app: &PaperCraftApp,
    ui: &egui::Ui,
    args: &TabDragFeedbackArgs<'_>,
    t: &Tokens,
) {
    let TabDragFeedbackArgs {
        base_id,
        area_rect,
        slots,
        ds,
        pointer_pos,
        horizontal,
    } = *args;
    let accent = drag_indicator_color(t);
    if let Some(drop) = compute_tab_drop_target(slots, ds.from_pos, pointer_pos, horizontal)
        && drop.target_pos != ds.from_pos
    {
        let painter = ui.painter();
        if horizontal {
            let x = drop.indicator_coord;
            let top = area_rect.top() + 5.0;
            let bottom = area_rect.bottom() - 5.0;
            painter.line_segment([pos2(x, top), pos2(x, bottom)], Stroke::new(2.5, accent));
            painter.circle_filled(pos2(x, top), 3.0, accent);
            painter.circle_filled(pos2(x, bottom), 3.0, accent);
        } else {
            let y = drop.indicator_coord;
            let left = area_rect.left() + 5.0;
            let right = area_rect.right() - 5.0;
            painter.line_segment([pos2(left, y), pos2(right, y)], Stroke::new(2.5, accent));
            painter.circle_filled(pos2(left, y), 3.0, accent);
            painter.circle_filled(pos2(right, y), 3.0, accent);
        }
    }

    if let Some(doc) = tab_display_doc(app, ds.tab_index) {
        let title = doc.title.as_str();
        let cover = doc.cover;
        let custom_cover = doc.custom_cover.as_ref();
        let ghost_painter = ui.ctx().layer_painter(egui::LayerId::new(
            egui::Order::Tooltip,
            base_id.with("drag_ghost"),
        ));
        if horizontal {
            let ghost_w = 172.0_f32.min(area_rect.width().max(84.0));
            let ghost_h = (area_rect.height() - 6.0).max(26.0);
            let half_w = ghost_w * 0.5;
            let min_cx = (area_rect.left() + half_w).min(area_rect.center().x);
            let max_cx = (area_rect.right() - half_w).max(area_rect.center().x);
            let cx = pointer_pos.x.clamp(min_cx, max_cx);
            let ghost_rect =
                Rect::from_center_size(pos2(cx, area_rect.center().y), Vec2::new(ghost_w, ghost_h));
            ghost_painter.rect_filled(
                ghost_rect,
                CornerRadius::same(HOVER_TAB_RADIUS),
                t.header_bg,
            );
            ghost_painter.rect_stroke(
                ghost_rect,
                CornerRadius::same(HOVER_TAB_RADIUS),
                Stroke::new(1.2, accent.gamma_multiply(0.75)),
                StrokeKind::Inside,
            );
            let cover_rect = Rect::from_min_size(
                pos2(
                    ghost_rect.left() + 10.0,
                    ghost_rect.center().y - TAB_COVER_SIZE.y * 0.5,
                ),
                TAB_COVER_SIZE,
            );
            paint_tab_notebook_swatch(
                ui.ctx(),
                &ghost_painter,
                cover_rect,
                doc,
                &app.session.prefs,
                cover,
                custom_cover,
                crate::theme::header_hairline(t),
            );
            let text_left = cover_rect.right() + 7.0;
            let text_w = (ghost_rect.right() - 10.0 - text_left).max(16.0);
            let galley = tab_title_galley(ui, title, text_w, t.header_fg, false);
            let text_pos = pos2(text_left, ghost_rect.center().y - galley.size().y * 0.5);
            ghost_painter.galley_with_override_text_color(text_pos, galley, t.header_fg);
        } else {
            let ghost_w = (area_rect.width() - 6.0).max(28.0);
            let ghost_h = VERT_TAB_HEIGHT.min(area_rect.height().max(28.0));
            let half_h = ghost_h * 0.5;
            let min_cy = (area_rect.top() + half_h).min(area_rect.center().y);
            let max_cy = (area_rect.bottom() - half_h).max(area_rect.center().y);
            let cy = pointer_pos.y.clamp(min_cy, max_cy);
            let ghost_rect =
                Rect::from_center_size(pos2(area_rect.center().x, cy), Vec2::new(ghost_w, ghost_h));
            ghost_painter.rect_filled(
                ghost_rect,
                CornerRadius::same(HOVER_TAB_RADIUS),
                t.header_bg,
            );
            ghost_painter.rect_stroke(
                ghost_rect,
                CornerRadius::same(HOVER_TAB_RADIUS),
                Stroke::new(1.2, accent.gamma_multiply(0.75)),
                StrokeKind::Inside,
            );
            let cover_rect = Rect::from_center_size(ghost_rect.center(), VERT_COVER_SIZE);
            paint_tab_notebook_swatch(
                ui.ctx(),
                &ghost_painter,
                cover_rect,
                doc,
                &app.session.prefs,
                cover,
                custom_cover,
                crate::theme::header_hairline(t),
            );
        }
    }
}

struct TabContextMenuSpec {
    pos_idx: usize,
    tab_index: usize,
    tab_count: usize,
    horizontal: bool,
    include_rename: bool,
    read_only: bool,
}

fn attach_tab_context_menu(
    resp: &egui::Response,
    spec: TabContextMenuSpec,
    suppress_long_touch: bool,
    t: &Tokens,
) -> (Option<TabAction>, bool) {
    let mut menu_action = None;
    let (prev_icon, prev_label, next_icon, next_label) = if spec.horizontal {
        (Icon::PrevPage, "Move Left", Icon::NextPage, "Move Right")
    } else {
        (Icon::MoveUp, "Move Up", Icon::MoveDown, "Move Down")
    };
    let popup_resp = crate::touch_drag::context_menu(resp, suppress_long_touch)
        .width(176.0)
        .show(|ui| {
            if spec.include_rename {
                if crate::library_folders::menu_item(
                    ui,
                    Icon::Edit,
                    "Rename",
                    !spec.read_only,
                    false,
                    t,
                )
                .clicked()
                {
                    menu_action = Some(TabAction::Rename(spec.tab_index));
                    ui.close();
                }
                ui.separator();
            }
            if crate::library_folders::menu_item(
                ui,
                prev_icon,
                prev_label,
                spec.pos_idx > 0,
                false,
                t,
            )
            .clicked()
            {
                menu_action = Some(TabAction::Move {
                    from: spec.pos_idx,
                    to: spec.pos_idx.saturating_sub(1),
                });
                ui.close();
            }
            if crate::library_folders::menu_item(
                ui,
                next_icon,
                next_label,
                spec.pos_idx + 1 < spec.tab_count,
                false,
                t,
            )
            .clicked()
            {
                menu_action = Some(TabAction::Move {
                    from: spec.pos_idx,
                    to: spec.pos_idx + 1,
                });
                ui.close();
            }
            ui.separator();
            if crate::library_folders::menu_item(ui, Icon::Close, "Close Tab", true, false, t)
                .clicked()
            {
                menu_action = Some(TabAction::Close(spec.pos_idx));
                ui.close();
            }
            if crate::library_folders::menu_item(
                ui,
                Icon::Close,
                "Close Other Tabs",
                spec.tab_count > 1,
                false,
                t,
            )
            .clicked()
            {
                menu_action = Some(TabAction::CloseOthers(spec.pos_idx));
                ui.close();
            }
        });
    (menu_action, popup_resp.is_some())
}

fn concise_sync_status_label(status: papercraft_sync::EntitySyncStatus) -> &'static str {
    match status {
        papercraft_sync::EntitySyncStatus::LocalOnly => "On device",
        papercraft_sync::EntitySyncStatus::PendingPush => "Pending sync",
        papercraft_sync::EntitySyncStatus::Synced => "Synced",
        papercraft_sync::EntitySyncStatus::SyncError => "Sync issue",
    }
}

struct TabInfoRow<'a> {
    label: &'a str,
    value: &'a str,
    value_color: Color32,
    bold_value: bool,
    tooltip: Option<&'a str>,
}

fn draw_tab_info_row(ui: &mut egui::Ui, row: &TabInfoRow<'_>, t: &Tokens) {
    let (row_rect, resp) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 28.0), Sense::hover());
    if ui.is_rect_visible(row_rect) {
        let p = ui.painter();
        let left_g = p.layout_no_wrap(row.label.to_string(), FontId::proportional(13.0), t.text);
        let right_font = if row.bold_value {
            crate::theme::ui_bold_font(12.5)
        } else {
            FontId::proportional(12.5)
        };
        let right_g = p.layout_no_wrap(row.value.to_string(), right_font, row.value_color);
        p.galley(
            pos2(
                row_rect.left() + 8.0,
                row_rect.center().y - left_g.size().y * 0.5,
            ),
            left_g,
            t.text,
        );
        p.galley(
            pos2(
                row_rect.right() - 8.0 - right_g.size().x,
                row_rect.center().y - right_g.size().y * 0.5,
            ),
            right_g,
            row.value_color,
        );
    }
    if let Some(tip) = row.tooltip {
        let _ = resp.on_hover_text(tip);
    }
}

fn draw_tab_info_popover(
    info_resp: &egui::Response,
    spec: &NotebookTabDraw<'_>,
    t: &Tokens,
) -> (Option<TabAction>, bool) {
    let align = if spec.toolbar_pos == ToolbarPosition::Bottom {
        egui::RectAlign::TOP_START
    } else {
        egui::RectAlign::BOTTOM_START
    };
    let mut info_action = None;
    let now_ms = papercraft_sync_protocol::now_unix_ms();
    let rel_edit = crate::time_format::format_relative_last_edit(
        spec.meta.updated_at_ms,
        spec.meta.created_at_ms,
        now_ms,
    );
    let abs_edit = crate::time_format::format_edited_date_time(
        spec.meta.updated_at_ms,
        spec.meta.created_at_ms,
    );
    let (_, sync_fg, _, _) =
        crate::account_modal::notebook_status_badge_style(spec.meta.sync_status, t);
    let sync_label = concise_sync_status_label(spec.meta.sync_status);
    let (offline_label, offline_color) = match spec.meta.offline_state {
        TabOfflineState::Ready => ("Ready", t.text_muted),
        TabOfflineState::Saving => ("Saving...", t.text_muted),
        TabOfflineState::Unavailable => ("Read-only", t.danger_fg),
    };
    let popup_resp = egui::Popup::menu(info_resp)
        .align(align)
        .gap(6.0)
        .width(232.0)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            draw_tab_info_row(
                ui,
                &TabInfoRow {
                    label: "Last edit",
                    value: &rel_edit,
                    value_color: t.text_muted,
                    bold_value: false,
                    tooltip: abs_edit.as_deref(),
                },
                t,
            );
            draw_tab_info_row(
                ui,
                &TabInfoRow {
                    label: "Sync status",
                    value: sync_label,
                    value_color: sync_fg,
                    bold_value: spec.bold_title,
                    tooltip: None,
                },
                t,
            );
            draw_tab_info_row(
                ui,
                &TabInfoRow {
                    label: "Saved for offline",
                    value: offline_label,
                    value_color: offline_color,
                    bold_value: false,
                    tooltip: None,
                },
                t,
            );
            ui.add_space(3.0);
            let (sep_rect, _) =
                ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
            ui.painter().hline(
                sep_rect.x_range(),
                sep_rect.center().y,
                Stroke::new(1.0, t.border.gamma_multiply(0.75)),
            );
            ui.add_space(3.0);
            if crate::library_folders::menu_item(
                ui,
                Icon::Edit,
                "Rename",
                !spec.meta.read_only,
                false,
                t,
            )
            .clicked()
            {
                info_action = Some(TabAction::Rename(spec.tab.index));
                ui.close();
            }
        });
    (info_action, popup_resp.is_some())
}

#[allow(clippy::too_many_arguments)]
fn paint_tab_notebook_swatch(
    ctx: &egui::Context,
    painter: &egui::Painter,
    cover_rect: Rect,
    doc: &papercraft_doc::Document,
    prefs: &papercraft_doc::UserStudioConfig,
    cover: papercraft_doc::NotebookCover,
    custom_cover: Option<&papercraft_doc::EmbeddedCoverImage>,
    border: Color32,
) {
    if crate::pages_sidebar::should_preview_first_sheet(doc) {
        let _ = crate::pages_sidebar::paint_first_page_sheet_base(
            ctx, painter, cover_rect, doc, prefs, border, false,
        );
    } else {
        crate::cover_art::paint_notebook_cover_with_custom(
            painter,
            cover_rect,
            cover,
            custom_cover,
            border,
        );
    }
}

fn tab_display_doc(app: &PaperCraftApp, tab_index: usize) -> Option<&papercraft_doc::Document> {
    if tab_index == app.session.active_notebook
        && app.session.active_notebook < app.session.notebooks.len()
    {
        Some(&app.session.doc)
    } else {
        app.session
            .notebooks
            .get(tab_index)
            .map(std::sync::Arc::as_ref)
    }
}

fn tab_offline_state(app: &PaperCraftApp, tab_index: usize) -> TabOfflineState {
    let storage_locked = app.session.is_local_storage_locked()
        || app.session.local_storage_status().has_unsaved_write_error
        || app
            .web_storage_status
            .as_ref()
            .is_some_and(|s| s.storage_locked);
    if storage_locked {
        TabOfflineState::Unavailable
    } else if app.session.is_notebook_dirty(tab_index) {
        TabOfflineState::Saving
    } else {
        TabOfflineState::Ready
    }
}

fn tab_meta_info(app: &PaperCraftApp, tab_index: usize) -> TabMetaInfo {
    let (updated_at_ms, created_at_ms) = if tab_index == app.session.active_notebook
        && app.session.active_notebook < app.session.notebooks.len()
    {
        (app.session.doc.updated_at_ms, app.session.doc.created_at_ms)
    } else {
        app.session
            .notebooks
            .get(tab_index)
            .map_or((0, 0), |doc| (doc.updated_at_ms, doc.created_at_ms))
    };
    TabMetaInfo {
        updated_at_ms,
        created_at_ms,
        sync_status: app.session.notebook_sync_status(tab_index),
        offline_state: tab_offline_state(app, tab_index),
        read_only: app.session.is_notebook_read_only(tab_index),
    }
}

struct CloseBadgeArgs {
    close_rect: Rect,
    icon_dim: f32,
    active: bool,
    hover_t: f32,
}

fn paint_tab_close_badge(
    ui: &egui::Ui,
    close_resp: Option<&egui::Response>,
    args: &CloseBadgeArgs,
    t: &Tokens,
) {
    let Some(close_resp) = close_resp else {
        return;
    };
    let close_hovered = close_resp.hovered();
    let close_hov_t =
        crate::motion::hover_factor(ui.ctx(), close_resp.id.with("close_hov"), close_hovered);
    if close_hov_t > 0.01 {
        let hover_pill = if args.active {
            t.header_fg.gamma_multiply(0.16 * close_hov_t)
        } else {
            t.tab_strip_fg.gamma_multiply(0.16 * close_hov_t)
        };
        ui.painter()
            .rect_filled(args.close_rect, CornerRadius::same(6), hover_pill);
    }
    let close_fg = if args.active {
        crate::motion::lerp_color(t.header_fg_muted, t.header_fg, close_hov_t)
    } else {
        crate::motion::lerp_color(
            inactive_tab_fg(args.hover_t, true, t),
            inactive_tab_fg(args.hover_t, false, t),
            close_hov_t,
        )
    };
    paint_icon(
        ui.painter(),
        Rect::from_center_size(args.close_rect.center(), Vec2::splat(args.icon_dim)),
        Icon::Close,
        close_fg,
    );
}

fn tab_tooltip(title: &str) -> String {
    let display_title = if title.trim().is_empty() {
        "Untitled"
    } else {
        title
    };
    format!("{display_title}\nClick to switch, drag to reorder, or press × to close.")
}

fn draw_notebook_tab(
    ui: &mut egui::Ui,
    base_id: egui::Id,
    drag_id: egui::Id,
    drag_state: &mut Option<TabDragState>,
    snap: &DragInputSnapshot,
    spec: NotebookTabDraw<'_>,
    t: &Tokens,
) -> (TabSlot, Option<TabAction>, bool) {
    let rect = spec.rect;
    let active = spec.active;
    let tab_id = base_id.with(("tab", spec.tab.id.as_str(), spec.tab.index));
    let cursor = if spec.is_drag_source {
        egui::CursorIcon::Grabbing
    } else {
        egui::CursorIcon::PointingHand
    };
    let resp = ui
        .interact(
            rect,
            tab_id,
            crate::touch_drag::item_sense(spec.require_hold_to_drag, true),
        )
        .on_hover_cursor(cursor)
        .on_hover_text(tab_tooltip(spec.title));
    let allow_close = active || rect.width() >= TAB_CLOSE_MIN_WIDTH;
    let close_rect = Rect::from_center_size(
        pos2(
            rect.right() - TAB_PAD_X * 0.5 - TAB_CLOSE_SIZE * 0.5,
            rect.center().y,
        ),
        Vec2::splat(TAB_CLOSE_SIZE),
    );
    let close_hit_rect = if spec.touch_ergonomics {
        close_rect.expand(4.0).intersect(rect)
    } else {
        close_rect
    };
    let close_resp = allow_close.then(|| {
        ui.interact(close_hit_rect, tab_id.with("close"), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text("Close tab")
    });
    let cover_left = if rect.width() < TAB_CLOSE_MIN_WIDTH && !active {
        rect.center().x - TAB_COVER_SIZE.x * 0.5
    } else {
        rect.left() + TAB_PAD_X
    };
    let cover_rect = Rect::from_min_size(
        pos2(cover_left, rect.center().y - TAB_COVER_SIZE.y * 0.5),
        TAB_COVER_SIZE,
    );
    let text_left = cover_rect.right() + TAB_COVER_GAP;
    let text_right = if allow_close {
        close_rect.left() - 4.0
    } else {
        rect.right() - TAB_PAD_X
    };
    let allow_info = active && rect.width() >= TAB_INFO_MIN_WIDTH && text_right - text_left >= 36.0;
    let title_max_w = if allow_info {
        (text_right - text_left - TAB_INFO_SIZE - 4.0).max(16.0)
    } else {
        text_right - text_left
    };
    let close_hovered_pre = close_resp
        .as_ref()
        .is_some_and(egui::Response::contains_pointer);
    let pre_hover_t = crate::motion::hover_factor(
        ui.ctx(),
        tab_id.with("hov"),
        (resp.contains_pointer() || close_hovered_pre) && !active,
    );
    let mut text_color = if active && !spec.is_drag_source {
        t.header_fg
    } else {
        inactive_tab_fg(pre_hover_t, true, t)
    };
    if spec.is_drag_source {
        text_color = text_color.gamma_multiply(0.55);
    }
    let title_galley = (title_max_w >= 16.0)
        .then(|| tab_title_galley(ui, spec.title, title_max_w, text_color, spec.bold_title));
    let info_rect = if allow_info && let Some(ref g) = title_galley {
        let max_cx = close_rect.left() - 2.0 - TAB_INFO_SIZE * 0.5;
        let ideal_cx = text_left + g.size().x + 4.0 + TAB_INFO_SIZE * 0.5;
        Some(Rect::from_center_size(
            pos2(ideal_cx.min(max_cx), rect.center().y),
            Vec2::splat(TAB_INFO_SIZE),
        ))
    } else {
        None
    };
    let info_id = tab_id.with("info");
    let info_open_hint = egui::Popup::is_id_open(ui.ctx(), info_id.with("popup"));
    let info_resp = info_rect.map(|r| {
        let hit = if spec.touch_ergonomics {
            r.expand(4.0).intersect(rect)
        } else {
            r
        };
        ui.interact(hit, info_id, Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text("Notebook details and rename")
    });

    let blocked_down = close_resp
        .as_ref()
        .is_some_and(egui::Response::is_pointer_button_down_on)
        || info_resp
            .as_ref()
            .is_some_and(egui::Response::is_pointer_button_down_on);
    let (hold_suppress_click, suppress_long_touch) =
        evaluate_tab_drag_or_hold(ui, drag_id, drag_state, &spec, &resp, blocked_down, snap);
    let (menu_action, menu_open) = attach_tab_context_menu(
        &resp,
        TabContextMenuSpec {
            pos_idx: spec.pos_idx,
            tab_index: spec.tab.index,
            tab_count: spec.tab_count,
            horizontal: spec.toolbar_pos.is_horizontal(),
            include_rename: false,
            read_only: spec.meta.read_only,
        },
        suppress_long_touch,
        t,
    );
    let (info_action, info_menu_open) = match &info_resp {
        Some(ir) => draw_tab_info_popover(ir, &spec, t),
        None => (None, false),
    };
    let info_hovered = info_resp
        .as_ref()
        .is_some_and(egui::Response::contains_pointer);
    let hovered = resp.contains_pointer() || close_hovered_pre || info_hovered || info_menu_open;

    let hover_t = if info_hovered || info_menu_open {
        crate::motion::hover_factor(ui.ctx(), tab_id.with("hov"), hovered && !active)
    } else {
        pre_hover_t
    };
    let painter = ui.painter();
    paint_tab_chrome(
        painter,
        rect,
        TabChromeStyle {
            active,
            hover_t,
            pos: spec.toolbar_pos,
            drag_source: spec.is_drag_source,
        },
        t,
    );

    let content_painter = painter.with_clip_rect(painter.clip_rect().intersect(rect));
    paint_tab_notebook_swatch(
        ui.ctx(),
        &content_painter,
        cover_rect,
        spec.doc,
        spec.prefs,
        spec.cover,
        spec.custom_cover,
        crate::theme::header_hairline(t),
    );

    if let Some(galley) = title_galley {
        let text_pos = pos2(text_left, rect.center().y - galley.size().y * 0.5);
        content_painter.galley_with_override_text_color(text_pos, galley, text_color);
    }

    if let Some(r) = info_rect {
        let active_info = info_hovered || info_open_hint || info_menu_open;
        let info_t = crate::motion::hover_factor(ui.ctx(), info_id.with("inf_t"), active_info);
        if info_t > 0.01 {
            content_painter.rect_filled(
                r,
                CornerRadius::same(6),
                t.header_fg.gamma_multiply(0.14 * info_t),
            );
        }
        let info_fg = crate::motion::lerp_color(t.header_fg_muted, t.header_fg, info_t);
        paint_icon(
            &content_painter,
            Rect::from_center_size(r.center(), Vec2::splat(TAB_INFO_ICON_DIM)),
            Icon::ChevronDown,
            info_fg,
        );
    }

    paint_tab_close_badge(
        ui,
        close_resp.as_ref(),
        &CloseBadgeArgs {
            close_rect,
            icon_dim: TAB_CLOSE_ICON_DIM,
            active: active && !spec.is_drag_source,
            hover_t,
        },
        t,
    );

    let close_clicked = close_resp.as_ref().is_some_and(egui::Response::clicked);
    let info_clicked = info_resp.as_ref().is_some_and(egui::Response::clicked);
    let action = if info_action.is_some() {
        info_action
    } else if menu_action.is_some() {
        menu_action
    } else if close_clicked || resp.middle_clicked() {
        Some(TabAction::Close(spec.pos_idx))
    } else if resp.clicked()
        && !active
        && !info_clicked
        && !(spec.suppress_click || hold_suppress_click)
    {
        Some(TabAction::Activate(spec.tab.index))
    } else {
        None
    };
    let slot = TabSlot {
        pos: spec.pos_idx,
        rect,
        active: active && !spec.is_drag_source,
        hovered,
    };
    (slot, action, menu_open || info_menu_open)
}

fn draw_vertical_notebook_tab(
    ui: &mut egui::Ui,
    base_id: egui::Id,
    drag_id: egui::Id,
    drag_state: &mut Option<TabDragState>,
    snap: &DragInputSnapshot,
    spec: NotebookTabDraw<'_>,
    t: &Tokens,
) -> (TabSlot, Option<TabAction>, bool) {
    let rect = spec.rect;
    let active = spec.active;
    let tab_id = base_id.with(("vtab", spec.tab.id.as_str(), spec.tab.index));
    let cursor = if spec.is_drag_source {
        egui::CursorIcon::Grabbing
    } else {
        egui::CursorIcon::PointingHand
    };
    let resp = ui
        .interact(
            rect,
            tab_id,
            crate::touch_drag::item_sense(spec.require_hold_to_drag, true),
        )
        .on_hover_cursor(cursor)
        .on_hover_text(tab_tooltip(spec.title));
    let allow_close = active || rect.height() >= 34.0;
    let close_rect = Rect::from_center_size(
        pos2(rect.right() - 8.5, rect.top() + 8.5),
        Vec2::splat(VERT_CLOSE_SIZE),
    );
    let close_resp = allow_close.then(|| {
        let close_hit_rect = if spec.touch_ergonomics {
            close_rect.expand(4.0).intersect(rect)
        } else {
            close_rect
        };
        ui.interact(close_hit_rect, tab_id.with("close"), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text("Close tab")
    });
    let close_down = close_resp
        .as_ref()
        .is_some_and(egui::Response::is_pointer_button_down_on);
    let (hold_suppress_click, suppress_long_touch) =
        evaluate_tab_drag_or_hold(ui, drag_id, drag_state, &spec, &resp, close_down, snap);
    let (menu_action, menu_open) = attach_tab_context_menu(
        &resp,
        TabContextMenuSpec {
            pos_idx: spec.pos_idx,
            tab_index: spec.tab.index,
            tab_count: spec.tab_count,
            horizontal: spec.toolbar_pos.is_horizontal(),
            include_rename: true,
            read_only: spec.meta.read_only,
        },
        suppress_long_touch,
        t,
    );
    let close_hovered = close_resp
        .as_ref()
        .is_some_and(egui::Response::contains_pointer);
    let hovered = resp.contains_pointer() || close_hovered;

    let hover_t = crate::motion::hover_factor(ui.ctx(), tab_id.with("hov"), hovered && !active);
    let painter = ui.painter();
    paint_tab_chrome(
        painter,
        rect,
        TabChromeStyle {
            active,
            hover_t,
            pos: spec.toolbar_pos,
            drag_source: spec.is_drag_source,
        },
        t,
    );

    let content_painter = painter.with_clip_rect(painter.clip_rect().intersect(rect));
    let cover_scale = (rect.height() / VERT_TAB_HEIGHT).clamp(0.65, 1.0);
    let cover_center = pos2(rect.center().x - 1.0, rect.center().y + 3.5 * cover_scale);
    let cover_rect = Rect::from_center_size(cover_center, VERT_COVER_SIZE * cover_scale);
    crate::cover_art::paint_notebook_cover_with_custom(
        &content_painter,
        cover_rect,
        spec.cover,
        spec.custom_cover,
        crate::theme::header_hairline(t),
    );

    paint_tab_close_badge(
        ui,
        close_resp.as_ref(),
        &CloseBadgeArgs {
            close_rect,
            icon_dim: VERT_CLOSE_ICON_DIM,
            active: active && !spec.is_drag_source,
            hover_t,
        },
        t,
    );

    let close_clicked = close_resp.as_ref().is_some_and(egui::Response::clicked);
    let action = if menu_action.is_some() {
        menu_action
    } else if close_clicked || resp.middle_clicked() {
        Some(TabAction::Close(spec.pos_idx))
    } else if resp.clicked() && !active && !(spec.suppress_click || hold_suppress_click) {
        Some(TabAction::Activate(spec.tab.index))
    } else {
        None
    };
    let slot = TabSlot {
        pos: spec.pos_idx,
        rect,
        active: active && !spec.is_drag_source,
        hovered,
    };
    (slot, action, menu_open)
}

fn draw_tab_separators(
    painter: &egui::Painter,
    slots: &[TabSlot],
    home_quiet: bool,
    cy: f32,
    t: &Tokens,
) {
    if let Some(first_slot) = slots.first()
        && home_quiet
        && !first_slot.active
        && !first_slot.hovered
    {
        paint_separator(painter, first_slot.rect.left() - TAB_GAP, cy, t);
    }
    for pair in slots.windows(2) {
        let (a, b) = (&pair[0], &pair[1]);
        if a.pos + 1 == b.pos && !a.active && !a.hovered && !b.active && !b.hovered {
            paint_separator(painter, a.rect.right() + TAB_GAP * 0.5, cy, t);
        }
    }
    if let Some(last_slot) = slots.last()
        && !last_slot.active
        && !last_slot.hovered
    {
        paint_separator(painter, last_slot.rect.right() + TAB_GAP * 0.5, cy, t);
    }
}

fn draw_vertical_tab_separators(
    painter: &egui::Painter,
    slots: &[TabSlot],
    home_quiet: bool,
    cx: f32,
    t: &Tokens,
) {
    if let Some(first_slot) = slots.first()
        && home_quiet
        && !first_slot.active
        && !first_slot.hovered
    {
        paint_horizontal_separator(painter, cx, first_slot.rect.top() - TAB_GAP, t);
    }
    for pair in slots.windows(2) {
        let (a, b) = (&pair[0], &pair[1]);
        if a.pos + 1 == b.pos && !a.active && !a.hovered && !b.active && !b.hovered {
            paint_horizontal_separator(painter, cx, a.rect.bottom() + TAB_GAP * 0.5, t);
        }
    }
    if let Some(last_slot) = slots.last()
        && !last_slot.active
        && !last_slot.hovered
    {
        paint_horizontal_separator(painter, cx, last_slot.rect.bottom() + TAB_GAP * 0.5, t);
    }
}

struct TabScrollWindowSpec<'a> {
    base_id: egui::Id,
    prefix: &'a str,
    area_rect: Rect,
    n: usize,
    visible: usize,
    active_pos: Option<usize>,
    horizontal: bool,
    suppress_pointer_drag: bool,
}

fn update_tab_scroll_window(ui: &egui::Ui, spec: TabScrollWindowSpec<'_>) -> usize {
    let TabScrollWindowSpec {
        base_id,
        prefix,
        area_rect,
        n,
        visible,
        active_pos,
        horizontal,
        suppress_pointer_drag,
    } = spec;
    let max_first = n.saturating_sub(visible);
    let first_id = base_id.with((prefix, "first"));
    let prev_active_id = base_id.with((prefix, "prev_active"));
    let accum_id = base_id.with((prefix, "scroll_accum"));

    let mut first = ui
        .ctx()
        .data(|d| d.get_temp::<usize>(first_id))
        .unwrap_or(0)
        .min(max_first);
    let prev_active = ui
        .ctx()
        .data(|d| d.get_temp::<Option<usize>>(prev_active_id))
        .flatten();
    if active_pos != prev_active
        && let Some(ap) = active_pos
    {
        if ap < first {
            first = ap;
        } else if ap >= first + visible {
            first = (ap + 1 - visible).min(max_first);
        }
    }

    if max_first > 0 {
        let mut step_delta = 0.0_f32;
        ui.ctx().input(|i| {
            let hovered = i.pointer.hover_pos().is_some_and(|p| area_rect.contains(p));
            if hovered {
                let d = if horizontal {
                    if i.smooth_scroll_delta.x.abs() > 0.1 {
                        i.smooth_scroll_delta.x
                    } else {
                        i.smooth_scroll_delta.y
                    }
                } else {
                    i.smooth_scroll_delta.y
                };
                if d.is_finite() && d.abs() > 0.1 {
                    step_delta += d;
                }
            }
            if !suppress_pointer_drag
                && i.pointer.primary_down()
                && i.pointer
                    .press_origin()
                    .is_some_and(|p| area_rect.contains(p))
                && i.pointer
                    .latest_pos()
                    .is_some_and(|p| area_rect.contains(p))
            {
                let d = if horizontal {
                    i.pointer.delta().x
                } else {
                    i.pointer.delta().y
                };
                if d.is_finite() && d.abs() > 0.1 {
                    step_delta += d;
                }
            }
        });
        let mut accum = ui
            .ctx()
            .data(|d| d.get_temp::<f32>(accum_id))
            .filter(|v| v.is_finite())
            .unwrap_or(0.0);
        if step_delta.is_finite() && step_delta.abs() > 0.1 {
            let clamped_delta = step_delta.clamp(-2400.0, 2400.0);
            let next_accum = (accum + clamped_delta).clamp(-2400.0, 2400.0);
            let steps = (next_accum / 24.0).trunc();
            if steps >= 1.0 {
                first = first.saturating_sub(steps as usize);
                accum = next_accum - steps * 24.0;
            } else if steps <= -1.0 {
                first = first.saturating_add((-steps) as usize).min(max_first);
                accum = next_accum - steps * 24.0;
            } else {
                accum = next_accum;
            }
            accum = accum.clamp(-24.0, 24.0);
        } else if !ui.ctx().input(|i| i.pointer.primary_down()) {
            accum = 0.0;
        }
        ui.ctx().data_mut(|d| d.insert_temp(accum_id, accum));
    }

    ui.ctx().data_mut(|d| {
        d.insert_temp(first_id, first);
        d.insert_temp(prev_active_id, active_pos);
    });
    first
}

fn draw_strip(
    app: &PaperCraftApp,
    ui: &mut egui::Ui,
    strip: Rect,
    toolbar_pos: ToolbarPosition,
    t: &Tokens,
    active_span: &mut Option<(f32, f32)>,
) -> (Option<TabAction>, bool) {
    let base_id = egui::Id::unique("papercraft_tab_strip");
    let drag_id = base_id.with("drag_state");
    let screen = if app.view.motion.screen.is_animating() {
        app.view.motion.screen.rendered
    } else {
        app.view.screen
    };
    let on_home = screen == AppScreen::Home;
    let in_editor = screen == AppScreen::Editor;
    let cy = strip.center().y;

    let home_rect = Rect::from_min_size(strip.min, Vec2::new(HOME_TAB_WIDTH, strip.height()));
    let (home_resp, mut action) = draw_home_tab(
        ui,
        base_id,
        home_rect,
        HomeTabStyle {
            on_home,
            pos: toolbar_pos,
        },
        t,
    );
    if on_home {
        *active_span = Some((home_rect.left(), home_rect.right()));
    }

    let new_rect = Rect::from_center_size(
        pos2(strip.right() - NEW_TAB_SIZE * 0.5, cy),
        Vec2::splat(NEW_TAB_SIZE),
    );
    if let Some(new_action) = draw_new_tab_button(ui, base_id, new_rect, t) {
        action = Some(new_action);
    }

    let tabs = &app.view.open_tabs;
    let snap = read_drag_snapshot(ui);
    let mut drag_state = load_tab_drag_state(ui.ctx(), drag_id, tabs, &snap);
    let require_hold_mode = crate::touch_drag::use_touch_hold_to_drag(ui, app);
    let active_drag_pos = drag_state
        .filter(|ds| ds.active && !ds.cancelled)
        .map(|ds| ds.from_pos);

    let area_left = home_rect.right() + TAB_GAP * 2.0;
    let area_right = (new_rect.left() - 6.0).max(area_left);
    let area_w = area_right - area_left;
    let area_rect = Rect::from_min_max(
        pos2(area_left, strip.top()),
        pos2(area_right, strip.bottom()),
    );
    let n = tabs.len();
    let mut slots: Vec<TabSlot> = Vec::new();
    let mut any_menu_open = false;
    let min_tab_w = if area_w < TAB_MIN_WIDTH {
        area_w.clamp(36.0, TAB_MIN_WIDTH)
    } else {
        TAB_MIN_WIDTH
    };
    if n > 0 && area_w.is_finite() && area_w >= min_tab_w {
        let fit = ((area_w + TAB_GAP) / (min_tab_w + TAB_GAP))
            .floor()
            .max(1.0) as usize;
        let visible = n.min(fit);
        let active_pos = in_editor
            .then(|| {
                tabs.iter()
                    .position(|tab| tab.index == app.session.active_notebook)
            })
            .flatten();
        let first = update_tab_scroll_window(
            ui,
            TabScrollWindowSpec {
                base_id,
                prefix: "horiz",
                area_rect,
                n,
                visible,
                active_pos,
                horizontal: true,
                suppress_pointer_drag: if require_hold_mode && n > visible {
                    drag_state.is_some_and(|ds| ds.active && !ds.cancelled)
                } else {
                    drag_state.is_some()
                },
            },
        );
        let gaps = TAB_GAP * visible.saturating_sub(1) as f32;
        let tab_w = ((area_w - gaps) / visible as f32).clamp(min_tab_w, TAB_MAX_WIDTH);

        for (slot_idx, pos_idx) in (first..(first + visible).min(n)).enumerate() {
            let x = area_left + slot_idx as f32 * (tab_w + TAB_GAP);
            let rect = Rect::from_min_size(pos2(x, strip.top()), Vec2::new(tab_w, strip.height()));
            let tab = &tabs[pos_idx];
            let active = active_pos == Some(pos_idx);
            let Some(doc) = tab_display_doc(app, tab.index) else {
                continue;
            };
            let title = doc.title.as_str();
            let cover = doc.cover;
            let custom_cover = doc.custom_cover.as_ref();
            let meta = tab_meta_info(app, tab.index);
            let is_drag_source = active_drag_pos == Some(pos_idx);
            let suppress_click = drag_state.is_some_and(|ds| ds.active || ds.cancelled);

            let (slot, tab_action, menu_open) = draw_notebook_tab(
                ui,
                base_id,
                drag_id,
                &mut drag_state,
                &snap,
                NotebookTabDraw {
                    pos_idx,
                    tab_count: n,
                    tab,
                    rect,
                    active,
                    bold_title: false,
                    touch_ergonomics: app.view.touch_ergonomics_active,
                    require_hold_to_drag: require_hold_mode && n > visible,
                    is_drag_source,
                    suppress_click,
                    title,
                    cover,
                    custom_cover,
                    doc,
                    prefs: &app.session.prefs,
                    meta,
                    toolbar_pos,
                },
                t,
            );
            any_menu_open |= menu_open;
            if let Some(tab_action) = tab_action {
                action = Some(tab_action);
            }
            if active && !is_drag_source {
                *active_span = Some((rect.left(), rect.right()));
            }
            slots.push(slot);
        }
    }

    let home_quiet = !on_home && !home_resp.contains_pointer();
    draw_tab_separators(ui.painter(), &slots, home_quiet, cy, t);

    let mut dragging_active = false;
    if let Some(ds) = drag_state
        && ds.active
        && !ds.cancelled
    {
        if snap.primary_released {
            if let Some(pos) = snap.pointer_pos
                && let Some(drop) = compute_tab_drop_target(&slots, ds.from_pos, pos, true)
                && drop.target_pos != ds.from_pos
            {
                action = Some(TabAction::Move {
                    from: ds.from_pos,
                    to: drop.target_pos,
                });
            }
            ui.ctx().data_mut(|d| d.remove::<TabDragState>(drag_id));
        } else if let Some(pos) = snap.pointer_pos {
            dragging_active = true;
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            paint_tab_drag_feedback(
                app,
                ui,
                &TabDragFeedbackArgs {
                    base_id,
                    area_rect,
                    slots: &slots,
                    ds,
                    pointer_pos: pos,
                    horizontal: true,
                },
                t,
            );
        }
    } else if snap.primary_released || !snap.primary_down {
        ui.ctx().data_mut(|d| d.remove::<TabDragState>(drag_id));
    }

    (action, any_menu_open || dragging_active)
}

fn draw_vertical_strip(
    app: &PaperCraftApp,
    ui: &mut egui::Ui,
    strip: Rect,
    toolbar_pos: ToolbarPosition,
    t: &Tokens,
    active_span: &mut Option<(f32, f32)>,
) -> (Option<TabAction>, bool) {
    let base_id = egui::Id::unique("papercraft_tab_strip_vert");
    let drag_id = base_id.with("drag_state");
    let screen = if app.view.motion.screen.is_animating() {
        app.view.motion.screen.rendered
    } else {
        app.view.screen
    };
    let on_home = screen == AppScreen::Home;
    let in_editor = screen == AppScreen::Editor;
    let cx = strip.center().x;

    let home_rect = Rect::from_min_size(strip.min, Vec2::new(strip.width(), VERT_HOME_HEIGHT));
    let (home_resp, mut action) = draw_home_tab(
        ui,
        base_id,
        home_rect,
        HomeTabStyle {
            on_home,
            pos: toolbar_pos,
        },
        t,
    );
    if on_home {
        *active_span = Some((home_rect.top(), home_rect.bottom()));
    }

    let new_rect = Rect::from_center_size(
        pos2(
            cx,
            (strip.bottom() - NEW_TAB_SIZE * 0.5).max(home_rect.bottom() + NEW_TAB_SIZE * 0.5),
        ),
        Vec2::splat(NEW_TAB_SIZE),
    );
    if let Some(new_action) = draw_new_tab_button(ui, base_id, new_rect, t) {
        action = Some(new_action);
    }

    let tabs = &app.view.open_tabs;
    let snap = read_drag_snapshot(ui);
    let mut drag_state = load_tab_drag_state(ui.ctx(), drag_id, tabs, &snap);
    let require_hold_mode = crate::touch_drag::use_touch_hold_to_drag(ui, app);
    let active_drag_pos = drag_state
        .filter(|ds| ds.active && !ds.cancelled)
        .map(|ds| ds.from_pos);

    let area_top = home_rect.bottom() + TAB_GAP * 2.0;
    let area_bottom = (new_rect.top() - 6.0).max(area_top);
    let area_h = area_bottom - area_top;
    let area_rect = Rect::from_min_max(
        pos2(strip.left(), area_top),
        pos2(strip.right(), area_bottom),
    );
    let n = tabs.len();
    let mut slots: Vec<TabSlot> = Vec::new();
    let mut any_menu_open = false;
    let vert_tab_h = area_h.clamp(24.0, VERT_TAB_HEIGHT);
    if n > 0 && area_h.is_finite() && area_h >= vert_tab_h {
        let fit = ((area_h + TAB_GAP) / (vert_tab_h + TAB_GAP))
            .floor()
            .max(1.0) as usize;
        let visible = n.min(fit);
        let active_pos = in_editor
            .then(|| {
                tabs.iter()
                    .position(|tab| tab.index == app.session.active_notebook)
            })
            .flatten();
        let first = update_tab_scroll_window(
            ui,
            TabScrollWindowSpec {
                base_id,
                prefix: "vert",
                area_rect,
                n,
                visible,
                active_pos,
                horizontal: false,
                suppress_pointer_drag: if require_hold_mode && n > visible {
                    drag_state.is_some_and(|ds| ds.active && !ds.cancelled)
                } else {
                    drag_state.is_some()
                },
            },
        );

        for (slot_idx, pos_idx) in (first..(first + visible).min(n)).enumerate() {
            let y = area_top + slot_idx as f32 * (vert_tab_h + TAB_GAP);
            let rect =
                Rect::from_min_size(pos2(strip.left(), y), Vec2::new(strip.width(), vert_tab_h));
            let tab = &tabs[pos_idx];
            let active = active_pos == Some(pos_idx);
            let Some(doc) = tab_display_doc(app, tab.index) else {
                continue;
            };
            let title = doc.title.as_str();
            let cover = doc.cover;
            let custom_cover = doc.custom_cover.as_ref();
            let meta = tab_meta_info(app, tab.index);
            let is_drag_source = active_drag_pos == Some(pos_idx);
            let suppress_click = drag_state.is_some_and(|ds| ds.active || ds.cancelled);

            let (slot, tab_action, menu_open) = draw_vertical_notebook_tab(
                ui,
                base_id,
                drag_id,
                &mut drag_state,
                &snap,
                NotebookTabDraw {
                    pos_idx,
                    tab_count: n,
                    tab,
                    rect,
                    active,
                    bold_title: false,
                    touch_ergonomics: app.view.touch_ergonomics_active,
                    require_hold_to_drag: require_hold_mode && n > visible,
                    is_drag_source,
                    suppress_click,
                    title,
                    cover,
                    custom_cover,
                    doc,
                    prefs: &app.session.prefs,
                    meta,
                    toolbar_pos,
                },
                t,
            );
            any_menu_open |= menu_open;
            if let Some(tab_action) = tab_action {
                action = Some(tab_action);
            }
            if active && !is_drag_source {
                *active_span = Some((rect.top(), rect.bottom()));
            }
            slots.push(slot);
        }
    }

    let home_quiet = !on_home && !home_resp.contains_pointer();
    draw_vertical_tab_separators(ui.painter(), &slots, home_quiet, cx, t);

    let mut dragging_active = false;
    if let Some(ds) = drag_state
        && ds.active
        && !ds.cancelled
    {
        if snap.primary_released {
            if let Some(pos) = snap.pointer_pos
                && let Some(drop) = compute_tab_drop_target(&slots, ds.from_pos, pos, false)
                && drop.target_pos != ds.from_pos
            {
                action = Some(TabAction::Move {
                    from: ds.from_pos,
                    to: drop.target_pos,
                });
            }
            ui.ctx().data_mut(|d| d.remove::<TabDragState>(drag_id));
        } else if let Some(pos) = snap.pointer_pos {
            dragging_active = true;
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            paint_tab_drag_feedback(
                app,
                ui,
                &TabDragFeedbackArgs {
                    base_id,
                    area_rect,
                    slots: &slots,
                    ds,
                    pointer_pos: pos,
                    horizontal: false,
                },
                t,
            );
        }
    } else if snap.primary_released || !snap.primary_down {
        ui.ctx().data_mut(|d| d.remove::<TabDragState>(drag_id));
    }

    (action, any_menu_open || dragging_active)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn run_frame(
        app: &mut PaperCraftApp,
        ctx: &egui::Context,
        events: Vec<egui::Event>,
        time: f64,
    ) {
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                egui::Pos2::ZERO,
                Vec2::new(1280.0, 800.0),
            )),
            time: Some(time),
            events,
            ..Default::default()
        };
        let out = ctx.run_ui(raw, |ui| app.show_ui(ui));
        out.drop_without_applying_deltas();
    }

    fn click(app: &mut PaperCraftApp, ctx: &egui::Context, pt: egui::Pos2, time: f64) {
        for (pressed, dt) in [(true, 0.0), (false, 0.05)] {
            run_frame(
                app,
                ctx,
                vec![
                    egui::Event::PointerMoved(pt),
                    egui::Event::PointerButton {
                        pos: pt,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                time + dt,
            );
        }
    }

    fn app_with_three_notebooks() -> PaperCraftApp {
        let mut app = PaperCraftApp::default();
        for title in ["Second", "Third"] {
            let _ = app
                .session
                .execute("notebook.create", &json!({ "title": title }));
        }
        app
    }

    #[test]
    fn opening_notebooks_adds_tabs_and_prunes_missing_notebooks() {
        let mut app = app_with_three_notebooks();
        let count = app.session.notebooks.len();
        assert!(count >= 3);
        for index in 0..count {
            crate::open_notebook_in_editor(&mut app, index);
            sync_open_tabs(&mut app);
        }
        assert_eq!(app.view.open_tabs.len(), count);
        // Re-opening an already open notebook never duplicates its tab.
        crate::open_notebook_in_editor(&mut app, 0);
        sync_open_tabs(&mut app);
        assert_eq!(app.view.open_tabs.len(), count);

        // Stale or hostile tab references are dropped instead of crashing.
        app.view.open_tabs.push(OpenTab {
            id: "missing-notebook".to_string(),
            index: usize::MAX,
        });
        sync_open_tabs(&mut app);
        assert_eq!(app.view.open_tabs.len(), count);
    }

    #[test]
    fn closing_tabs_switches_to_neighbor_and_returns_home_when_last_closes() {
        let mut app = app_with_three_notebooks();
        for index in 0..3 {
            crate::open_notebook_in_editor(&mut app, index);
            sync_open_tabs(&mut app);
        }
        assert_eq!(app.session.active_notebook, 2);
        let active_pos = app
            .view
            .open_tabs
            .iter()
            .position(|tab| tab.index == 2)
            .unwrap_or(0);
        close_tab(&mut app, active_pos);
        assert_eq!(app.view.screen, AppScreen::Editor);
        assert_eq!(app.view.open_tabs.len(), 2);
        assert_ne!(app.session.active_notebook, 2);

        // Closing an inactive tab keeps the current notebook open.
        let active = app.session.active_notebook;
        let inactive_pos = app
            .view
            .open_tabs
            .iter()
            .position(|tab| tab.index != active)
            .unwrap_or(0);
        close_tab(&mut app, inactive_pos);
        assert_eq!(app.session.active_notebook, active);
        assert_eq!(app.view.open_tabs.len(), 1);

        close_tab(&mut app, 0);
        assert!(app.view.open_tabs.is_empty());
        assert_eq!(app.view.screen, AppScreen::Home);

        // Out-of-range closes are ignored.
        close_tab(&mut app, 99);
    }

    #[test]
    fn strip_tabs_switch_notebooks_and_home_tab_returns_home() {
        let mut app = app_with_three_notebooks();
        crate::open_notebook_in_editor(&mut app, 0);
        sync_open_tabs(&mut app);
        crate::open_notebook_in_editor(&mut app, 1);
        sync_open_tabs(&mut app);
        app.view.motion.screen = crate::motion::ScreenTransition::new(AppScreen::Editor);

        let ctx = egui::Context::default();
        run_frame(&mut app, &ctx, Vec::new(), 0.0);
        run_frame(&mut app, &ctx, Vec::new(), 0.05);

        // First notebook tab sits right of the Home tab.
        let first_tab = pos2(
            6.0 + HOME_TAB_WIDTH + TAB_GAP * 2.0 + 40.0,
            TAB_TOP_GAP + TAB_HEIGHT * 0.5,
        );
        click(&mut app, &ctx, first_tab, 0.2);
        assert_eq!(app.session.active_notebook, 0);
        assert_eq!(app.view.screen, AppScreen::Editor);

        let home = pos2(6.0 + HOME_TAB_WIDTH * 0.5, TAB_TOP_GAP + TAB_HEIGHT * 0.5);
        click(&mut app, &ctx, home, 0.5);
        assert_eq!(app.view.screen, AppScreen::Home);
        assert_eq!(
            app.view.open_tabs.len(),
            2,
            "tabs stay open while browsing Home"
        );

        // Clicking '+' opens the New Notebook modal.
        let new_btn = pos2(
            1280.0 - 6.0 - NEW_TAB_SIZE * 0.5,
            TAB_TOP_GAP + TAB_HEIGHT * 0.5,
        );
        click(&mut app, &ctx, new_btn, 0.7);
        assert_eq!(
            app.view.active_modal,
            Some(crate::modal::ActiveModal::NewNotebook)
        );
    }

    #[test]
    fn clicking_tab_close_button_closes_tab_and_deleting_notebook_syncs_tabs() {
        let mut app = app_with_three_notebooks();
        for index in 0..3 {
            crate::open_notebook_in_editor(&mut app, index);
        }
        app.view.motion.screen = crate::motion::ScreenTransition::new(AppScreen::Editor);

        let ctx = egui::Context::default();
        run_frame(&mut app, &ctx, Vec::new(), 0.0);
        run_frame(&mut app, &ctx, Vec::new(), 0.05);

        // Tab width for 3 tabs at 1280px hits TAB_MAX_WIDTH (224.0).
        let area_left = 6.0 + HOME_TAB_WIDTH + TAB_GAP * 2.0;
        let first_tab_right = area_left + TAB_MAX_WIDTH;
        let close_pt = pos2(
            first_tab_right - TAB_PAD_X * 0.5 - TAB_CLOSE_SIZE * 0.5,
            TAB_TOP_GAP + TAB_HEIGHT * 0.5,
        );
        click(&mut app, &ctx, close_pt, 0.2);
        assert_eq!(app.view.open_tabs.len(), 2);
        assert_eq!(
            app.session.active_notebook, 2,
            "closing inactive tab keeps active tab"
        );

        // Deleting a remaining open notebook drops its tab and updates indices safely.
        let _ = app
            .session
            .execute("notebook.delete", &json!({ "index": 1 }));
        sync_open_tabs(&mut app);
        assert_eq!(app.view.open_tabs.len(), 1);
    }

    #[test]
    fn long_tab_title_truncates_inside_tab_strip_bounds() {
        let mut app = PaperCraftApp::default();
        let _ = app.session.execute(
            "notebook.create",
            &json!({ "title": "Very Long Multi-Semester Differential Geometry Study Notebook" }),
        );
        let idx = app.session.notebooks.len() - 1;
        crate::open_notebook_in_editor(&mut app, idx);
        app.view.motion.screen = crate::motion::ScreenTransition::new(AppScreen::Editor);

        let ctx = egui::Context::default();
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                egui::Pos2::ZERO,
                Vec2::new(1280.0, 800.0),
            )),
            ..Default::default()
        };
        let mut tab_texts = Vec::new();
        let out = ctx.run_ui(raw, |ui| app.show_ui(ui));
        fn collect_strip_texts(shape: &egui::Shape, out: &mut Vec<String>) {
            match shape {
                egui::Shape::Text(text) if text.pos.y < TAB_STRIP_HEIGHT => {
                    let rendered: String = text
                        .galley
                        .rows
                        .iter()
                        .flat_map(|r| r.row.glyphs.iter().map(|g| g.chr))
                        .collect();
                    out.push(rendered);
                }
                egui::Shape::Vec(items) => {
                    for s in items {
                        collect_strip_texts(s, out);
                    }
                }
                _ => {}
            }
        }
        for clipped in &out.shapes {
            collect_strip_texts(&clipped.shape, &mut tab_texts);
        }
        out.drop_without_applying_deltas();
        assert!(
            tab_texts.iter().any(|t| t.ends_with('…')),
            "expected truncated notebook title in tab strip, got {tab_texts:?}"
        );
    }

    #[test]
    fn editor_top_strip_omits_profile_and_sync_status_pill() {
        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = crate::motion::ScreenTransition::new(AppScreen::Editor);

        let collect_top_text = |app: &mut PaperCraftApp| -> String {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(1280.0, 800.0),
                )),
                ..Default::default()
            };
            let mut buf = String::new();
            let out = ctx.run_ui(raw, |ui| app.show_ui(ui));
            fn visit(shape: &egui::Shape, buf: &mut String) {
                match shape {
                    egui::Shape::Text(text) if text.pos.y < TAB_STRIP_HEIGHT => {
                        buf.push_str(text.galley.text());
                        buf.push('\n');
                    }
                    egui::Shape::Vec(items) => {
                        for item in items {
                            visit(item, buf);
                        }
                    }
                    _ => {}
                }
            }
            for c in &out.shapes {
                visit(&c.shape, &mut buf);
            }
            out.drop_without_applying_deltas();
            buf
        };

        let local_text = collect_top_text(&mut app);
        assert!(
            !local_text.contains("Saved on this device"),
            "unexpected local sync pill in editor tab strip:\n{local_text}"
        );

        let acct = papercraft_sync::ActiveAccountSession {
            server_url: papercraft_sync_protocol::DEFAULT_SERVER_URL.to_string(),
            user: papercraft_sync_protocol::UserProfile {
                user_id: "u-ind".to_string(),
                email: Some("ind@example.com".to_string()),
                username: "induser".to_string(),
                display_name: "IndUser".to_string(),
                created_at_ms: 1000,
                must_change_password: false,
                e2ee_state: Default::default(),
                encryption_mode: Default::default(),
            },
            access_token: "a".to_string(),
            refresh_token: "r".to_string(),
            access_expires_at_ms: 99999,
            refresh_expires_at_ms: 99999,
            device_name: "PC".to_string(),
            last_auth_ms: 1000,
            server_id: None,
        };
        let pull = papercraft_sync_protocol::SyncPullResponse {
            server_cursor: 1,
            user: acct.user.clone(),
            notebooks: Vec::new(),
            folders: Vec::new(),
            studio_prefs: None,
            session_state: None,
            e2ee_state: Default::default(),
            encryption_mode: Default::default(),
            e2ee_key_bundle: None,
        };
        app.session.enter_online_server_session(acct, pull);

        let synced_text = collect_top_text(&mut app);
        assert!(
            !synced_text.contains("Synced to cloud") && !synced_text.contains("Synced to server"),
            "unexpected server sync pill in editor tab strip:\n{synced_text}"
        );
    }

    #[test]
    fn tab_strip_renders_on_bottom_left_and_right_and_handles_vertical_clicks_and_close() {
        let mut app = app_with_three_notebooks();
        for index in 0..3 {
            crate::open_notebook_in_editor(&mut app, index);
            sync_open_tabs(&mut app);
        }
        assert_eq!(app.session.active_notebook, 2);

        let probe_strip = |app: &mut PaperCraftApp, screen: AppScreen| -> TabStripOutput {
            app.view.screen = screen;
            app.view.motion.screen = crate::motion::ScreenTransition::new(screen);
            let ctx = egui::Context::default();
            let mut strip_out = TabStripOutput::default();
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(
                        egui::Pos2::ZERO,
                        Vec2::new(1280.0, 800.0),
                    )),
                    time: Some(0.1),
                    ..Default::default()
                },
                |ui| strip_out = show(app, ui),
            );
            out.drop_without_applying_deltas();
            strip_out
        };

        app.session.prefs.toolbar_position = ToolbarPosition::Bottom;
        let bot_ed = probe_strip(&mut app, AppScreen::Editor);
        assert_eq!(bot_ed.position, ToolbarPosition::Bottom);
        assert!(bot_ed.bridged);
        assert!(bot_ed.rect.bottom() >= 799.0);
        assert!((bot_ed.rect.height() - TAB_STRIP_HEIGHT).abs() <= 1.0);
        let bot_home = probe_strip(&mut app, AppScreen::Home);
        assert!(bot_home.bridged);

        app.session.prefs.toolbar_position = ToolbarPosition::Right;
        let right_ed = probe_strip(&mut app, AppScreen::Editor);
        assert_eq!(right_ed.position, ToolbarPosition::Right);
        assert!(right_ed.bridged);
        assert!(right_ed.rect.right() >= 1279.0);
        assert!((right_ed.rect.width() - TAB_STRIP_VERTICAL_WIDTH).abs() <= 1.0);
        let right_home = probe_strip(&mut app, AppScreen::Home);
        assert!(right_home.bridged);

        app.session.prefs.toolbar_position = ToolbarPosition::Left;
        let left_home = probe_strip(&mut app, AppScreen::Home);
        assert!(left_home.bridged);
        let left_ed = probe_strip(&mut app, AppScreen::Editor);
        assert_eq!(left_ed.position, ToolbarPosition::Left);
        assert!(left_ed.bridged);
        assert!(left_ed.rect.left() <= 1.0);
        assert!((left_ed.rect.width() - TAB_STRIP_VERTICAL_WIDTH).abs() <= 1.0);

        app.view.screen = AppScreen::Editor;
        app.view.motion.screen = crate::motion::ScreenTransition::new(AppScreen::Editor);
        let ctx = egui::Context::default();
        run_frame(&mut app, &ctx, Vec::new(), 0.0);
        run_frame(&mut app, &ctx, Vec::new(), 0.05);

        let first_tab_top = TAB_TOP_GAP + VERT_HOME_HEIGHT + TAB_GAP * 2.0;
        let first_tab_rect = Rect::from_min_size(
            pos2(TAB_TOP_GAP, first_tab_top),
            Vec2::new(VERT_TAB_WIDTH, VERT_TAB_HEIGHT),
        );
        click(&mut app, &ctx, first_tab_rect.center(), 0.2);
        assert_eq!(app.session.active_notebook, 0);

        let close_pt = pos2(first_tab_rect.right() - 8.5, first_tab_rect.top() + 8.5);
        click(&mut app, &ctx, close_pt, 0.45);
        assert_eq!(app.view.open_tabs.len(), 2);
        assert_eq!(app.session.active_notebook, 1);
    }

    #[test]
    fn home_tabs_bridge_flush_with_header_seam_on_all_four_edges() {
        fn find_home_tab_shape(
            shapes: &[egui::epaint::ClippedShape],
            header_bg: Color32,
            strip_rect: Rect,
        ) -> Option<(Rect, CornerRadius)> {
            fn visit(
                shape: &egui::Shape,
                header_bg: Color32,
                strip_rect: Rect,
            ) -> Option<(Rect, CornerRadius)> {
                match shape {
                    egui::Shape::Rect(rs)
                        if rs.fill == header_bg
                            && strip_rect.contains_rect(rs.rect.shrink(0.5))
                            && rs.rect.width() >= 24.0
                            && rs.rect.height() >= 24.0 =>
                    {
                        Some((rs.rect, rs.corner_radius))
                    }
                    egui::Shape::Vec(items) => {
                        items.iter().find_map(|s| visit(s, header_bg, strip_rect))
                    }
                    _ => None,
                }
            }
            shapes
                .iter()
                .find_map(|c| visit(&c.shape, header_bg, strip_rect))
        }

        let mut app = app_with_three_notebooks();
        app.view.screen = AppScreen::Home;
        app.view.motion.screen = crate::motion::ScreenTransition::new(AppScreen::Home);
        let t = Tokens::for_prefs(&app.session.prefs);

        for pos in [
            ToolbarPosition::Top,
            ToolbarPosition::Bottom,
            ToolbarPosition::Left,
            ToolbarPosition::Right,
        ] {
            app.session.prefs.toolbar_position = pos;
            let ctx = egui::Context::default();
            let mut strip_out = TabStripOutput::default();
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(
                        egui::Pos2::ZERO,
                        Vec2::new(1280.0, 800.0),
                    )),
                    time: Some(0.1),
                    ..Default::default()
                },
                |ui| {
                    strip_out = show(&mut app, ui);
                    paint_active_tab_bridge(ui, &strip_out, &t);
                },
            );
            assert!(strip_out.bridged);
            let (tab_rect, corner_radius) =
                find_home_tab_shape(&out.shapes, t.header_bg, strip_out.rect)
                    .expect("Home tab shape");
            out.drop_without_applying_deltas();

            assert_eq!(corner_radius, tab_corner_radius(pos));
            match pos {
                ToolbarPosition::Top => {
                    let top_pad = tab_rect.top() - strip_out.rect.top();
                    let bot_pad = (strip_out.rect.bottom() - tab_rect.bottom()).abs();
                    assert!(
                        bot_pad <= 1.0 && (top_pad - TAB_TOP_GAP).abs() <= 1.0,
                        "Top: expected bottom-bridged Home tab flush with header seam and ~{TAB_TOP_GAP}px top margin, got top={top_pad}, bot={bot_pad}"
                    );
                }
                ToolbarPosition::Bottom => {
                    let top_pad = (tab_rect.top() - strip_out.rect.top()).abs();
                    let bot_pad = strip_out.rect.bottom() - tab_rect.bottom();
                    assert!(
                        top_pad <= 1.0 && (bot_pad - TAB_TOP_GAP).abs() <= 1.0,
                        "Bottom: expected top-bridged Home tab flush with header seam and ~{TAB_TOP_GAP}px bottom margin, got top={top_pad}, bot={bot_pad}"
                    );
                }
                ToolbarPosition::Left => {
                    let left_pad = tab_rect.left() - strip_out.rect.left();
                    let right_pad = (strip_out.rect.right() - tab_rect.right()).abs();
                    assert!(
                        right_pad <= 1.0 && (left_pad - TAB_TOP_GAP).abs() <= 1.0,
                        "Left: expected right-bridged Home tab flush with rail seam and ~{TAB_TOP_GAP}px left margin, got left={left_pad}, right={right_pad}"
                    );
                }
                ToolbarPosition::Right => {
                    let left_pad = (tab_rect.left() - strip_out.rect.left()).abs();
                    let right_pad = strip_out.rect.right() - tab_rect.right();
                    assert!(
                        left_pad <= 1.0 && (right_pad - TAB_TOP_GAP).abs() <= 1.0,
                        "Right: expected left-bridged Home tab flush with rail seam and ~{TAB_TOP_GAP}px right margin, got left={left_pad}, right={right_pad}"
                    );
                }
            }
        }
    }

    fn drag_pointer(
        app: &mut PaperCraftApp,
        ctx: &egui::Context,
        from: egui::Pos2,
        to: egui::Pos2,
        time: f64,
    ) {
        let mid = pos2((from.x + to.x) * 0.5, (from.y + to.y) * 0.5);
        run_frame(
            app,
            ctx,
            vec![
                egui::Event::PointerMoved(from),
                egui::Event::PointerButton {
                    pos: from,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            time,
        );
        run_frame(app, ctx, vec![egui::Event::PointerMoved(mid)], time + 0.03);
        run_frame(app, ctx, vec![egui::Event::PointerMoved(to)], time + 0.06);
        run_frame(
            app,
            ctx,
            vec![
                egui::Event::PointerMoved(to),
                egui::Event::PointerButton {
                    pos: to,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            time + 0.09,
        );
    }

    #[test]
    fn inactive_tabs_always_render_close_button_even_when_unhovered_and_in_touch_mode() {
        let mut app = app_with_three_notebooks();
        crate::open_notebook_in_editor(&mut app, 0);
        crate::open_notebook_in_editor(&mut app, 1);
        sync_open_tabs(&mut app);
        app.view.motion.screen = crate::motion::ScreenTransition::new(AppScreen::Editor);
        app.view.touch_ergonomics_active = true;

        let ctx = egui::Context::default();
        let out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(1280.0, 800.0),
                )),
                time: Some(0.1),
                events: vec![egui::Event::PointerMoved(pos2(640.0, 400.0))],
                ..Default::default()
            },
            |ui| {
                let _ = show(&mut app, ui);
            },
        );

        let area_left = 6.0 + HOME_TAB_WIDTH + TAB_GAP * 2.0;
        let inactive_tab_right = area_left + TAB_MAX_WIDTH;
        let inactive_close_rect = Rect::from_center_size(
            pos2(
                inactive_tab_right - TAB_PAD_X * 0.5 - TAB_CLOSE_SIZE * 0.5,
                TAB_TOP_GAP + TAB_HEIGHT * 0.5,
            ),
            Vec2::splat(TAB_CLOSE_SIZE),
        );

        fn has_mesh_inside(shape: &egui::Shape, target: Rect) -> bool {
            match shape {
                egui::Shape::Mesh(mesh) => {
                    if mesh.vertices.is_empty() {
                        return false;
                    }
                    let mut min_x = f32::INFINITY;
                    let mut min_y = f32::INFINITY;
                    let mut max_x = f32::NEG_INFINITY;
                    let mut max_y = f32::NEG_INFINITY;
                    for v in &mesh.vertices {
                        min_x = min_x.min(v.pos.x);
                        min_y = min_y.min(v.pos.y);
                        max_x = max_x.max(v.pos.x);
                        max_y = max_y.max(v.pos.y);
                    }
                    let bounds = Rect::from_min_max(pos2(min_x, min_y), pos2(max_x, max_y));
                    target.contains_rect(bounds.shrink(0.5))
                }
                egui::Shape::Vec(items) => items.iter().any(|s| has_mesh_inside(s, target)),
                _ => false,
            }
        }

        let rendered_inactive_close = out
            .shapes
            .iter()
            .any(|c| has_mesh_inside(&c.shape, inactive_close_rect));
        out.drop_without_applying_deltas();
        assert!(
            rendered_inactive_close,
            "expected unhovered inactive tab to render close × icon inside {inactive_close_rect:?}"
        );
    }

    #[test]
    fn move_tab_and_close_other_tabs_handle_bounds_and_active_notebook() {
        let mut app = app_with_three_notebooks();
        for index in 0..3 {
            crate::open_notebook_in_editor(&mut app, index);
            sync_open_tabs(&mut app);
        }
        let order = |a: &PaperCraftApp| -> Vec<usize> {
            a.view.open_tabs.iter().map(|t| t.index).collect()
        };
        assert_eq!(order(&app), vec![0, 1, 2]);

        move_tab(&mut app, 0, 2);
        assert_eq!(order(&app), vec![1, 2, 0]);
        assert_eq!(app.session.active_notebook, 2);

        move_tab(&mut app, 2, 0);
        assert_eq!(order(&app), vec![0, 1, 2]);

        // Out-of-bounds and same-index moves are safely ignored.
        move_tab(&mut app, 1, 1);
        move_tab(&mut app, 99, 0);
        move_tab(&mut app, 0, 99);
        assert_eq!(order(&app), vec![0, 1, 2]);

        close_other_tabs(&mut app, 1);
        assert_eq!(order(&app), vec![1]);
        assert_eq!(app.session.active_notebook, 1);
    }

    #[test]
    fn dragging_horizontal_and_vertical_tabs_reorders_open_tabs_without_changing_active() {
        let mut app = app_with_three_notebooks();
        for index in 0..3 {
            crate::open_notebook_in_editor(&mut app, index);
            sync_open_tabs(&mut app);
        }
        app.view.motion.screen = crate::motion::ScreenTransition::new(AppScreen::Editor);

        let ctx = egui::Context::default();
        run_frame(&mut app, &ctx, Vec::new(), 0.0);
        run_frame(&mut app, &ctx, Vec::new(), 0.05);

        let area_left = 6.0 + HOME_TAB_WIDTH + TAB_GAP * 2.0;
        let cy = TAB_TOP_GAP + TAB_HEIGHT * 0.5;
        let tab0_center = pos2(area_left + TAB_MAX_WIDTH * 0.5, cy);
        let past_tab2_center = pos2(
            area_left + 2.0 * (TAB_MAX_WIDTH + TAB_GAP) + TAB_MAX_WIDTH * 0.8,
            cy,
        );
        drag_pointer(&mut app, &ctx, tab0_center, past_tab2_center, 0.2);

        let order = |a: &PaperCraftApp| -> Vec<usize> {
            a.view.open_tabs.iter().map(|t| t.index).collect()
        };
        assert_eq!(order(&app), vec![1, 2, 0]);
        assert_eq!(
            app.session.active_notebook, 2,
            "reordering tabs must keep active notebook unchanged"
        );

        // Dragging vertical tabs when docked Left reorders vertically too.
        app.session.prefs.toolbar_position = ToolbarPosition::Left;
        run_frame(&mut app, &ctx, Vec::new(), 0.5);
        let first_top = TAB_TOP_GAP + VERT_HOME_HEIGHT + TAB_GAP * 2.0;
        let cx = TAB_TOP_GAP + VERT_TAB_WIDTH * 0.5;
        let vtab0_center = pos2(cx, first_top + VERT_TAB_HEIGHT * 0.5);
        let vtab1_lower = pos2(
            cx,
            first_top + VERT_TAB_HEIGHT + TAB_GAP + VERT_TAB_HEIGHT * 0.8,
        );
        drag_pointer(&mut app, &ctx, vtab0_center, vtab1_lower, 0.6);
        assert_eq!(order(&app), vec![2, 1, 0]);
    }

    #[test]
    fn active_tab_chevron_opens_info_popover_and_rename_modal() {
        fn collect_texts(shapes: &[egui::epaint::ClippedShape]) -> Vec<(String, Rect)> {
            fn visit(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
                match shape {
                    egui::Shape::Text(txt) => {
                        out.push((txt.galley.text().to_string(), txt.visual_bounding_rect()));
                    }
                    egui::Shape::Vec(items) => {
                        for item in items {
                            visit(item, out);
                        }
                    }
                    _ => {}
                }
            }
            let mut out = Vec::new();
            for clipped in shapes {
                visit(&clipped.shape, &mut out);
            }
            out
        }

        let mut app = PaperCraftApp::default();
        app.session
            .execute("notebook.rename", &json!({ "title": "test" }))
            .unwrap();
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = crate::motion::ScreenTransition::new(AppScreen::Editor);

        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 800.0);
        let mut title_rect = Rect::NOTHING;
        let mut strip_out = TabStripOutput::default();
        for time in [0.0, 0.05] {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, viewport)),
                    time: Some(time),
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_visuals(ui.ctx(), papercraft_doc::UiTheme::Dark);
                    strip_out = show(&mut app, ui);
                },
            );
            let texts = collect_texts(&out.shapes);
            title_rect = texts
                .iter()
                .find(|(t, _)| t == "test")
                .expect("expected active tab title 'test'")
                .1;
            out.drop_without_applying_deltas();
        }
        assert!(!strip_out.interactive_hold);

        // Click the chevron immediately to the right of the title.
        let chevron_pos = pos2(
            title_rect.right() + 4.0 + TAB_INFO_SIZE * 0.5,
            title_rect.center().y,
        );
        let mut pop_texts = Vec::new();
        for (pressed, time) in [(true, 0.10), (false, 0.15), (false, 0.20)] {
            let mut events = vec![egui::Event::PointerMoved(chevron_pos)];
            if time < 0.18 {
                events.push(egui::Event::PointerButton {
                    pos: chevron_pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                });
            }
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, viewport)),
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_visuals(ui.ctx(), papercraft_doc::UiTheme::Dark);
                    strip_out = show(&mut app, ui);
                },
            );
            pop_texts = collect_texts(&out.shapes);
            out.drop_without_applying_deltas();
        }
        assert!(
            strip_out.interactive_hold,
            "open tab info popover must hold tab strip visible"
        );
        for expected in [
            "Last edit",
            "Sync status",
            "On device",
            "Saved for offline",
            "Ready",
            "Rename",
        ] {
            assert!(
                pop_texts.iter().any(|(t, _)| t == expected),
                "expected tab info popover to display '{expected}', got {pop_texts:?}"
            );
        }

        // Clicking Rename opens ActiveModal::RenameNotebook and closes the popover.
        let rename_pos = pop_texts
            .iter()
            .find(|(t, _)| t == "Rename")
            .expect("Rename item rect")
            .1
            .center();
        for (pressed, time) in [(true, 0.25), (false, 0.30)] {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, viewport)),
                    time: Some(time),
                    events: vec![
                        egui::Event::PointerMoved(rename_pos),
                        egui::Event::PointerButton {
                            pos: rename_pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_visuals(ui.ctx(), papercraft_doc::UiTheme::Dark);
                    let _ = show(&mut app, ui);
                },
            );
            out.drop_without_applying_deltas();
        }
        assert_eq!(
            app.view.active_modal,
            Some(crate::modal::ActiveModal::RenameNotebook)
        );
        assert!(!egui::Popup::is_any_open(&ctx));

        // When the notebook is read-only, clicking Rename in the popover must stay disabled.
        app.view.active_modal = None;
        app.session.set_read_only(true);
        for (pressed, time) in [(true, 0.40), (false, 0.45), (false, 0.50)] {
            let mut events = vec![egui::Event::PointerMoved(chevron_pos)];
            if time < 0.48 {
                events.push(egui::Event::PointerButton {
                    pos: chevron_pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                });
            }
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, viewport)),
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_visuals(ui.ctx(), papercraft_doc::UiTheme::Dark);
                    let _ = show(&mut app, ui);
                },
            );
            pop_texts = collect_texts(&out.shapes);
            out.drop_without_applying_deltas();
        }
        let rename_pos_ro = pop_texts
            .iter()
            .find(|(t, _)| t == "Rename")
            .expect("Rename item rect (read-only)")
            .1
            .center();
        for (pressed, time) in [(true, 0.55), (false, 0.60)] {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, viewport)),
                    time: Some(time),
                    events: vec![
                        egui::Event::PointerMoved(rename_pos_ro),
                        egui::Event::PointerButton {
                            pos: rename_pos_ro,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_visuals(ui.ctx(), papercraft_doc::UiTheme::Dark);
                    let _ = show(&mut app, ui);
                },
            );
            out.drop_without_applying_deltas();
        }
        assert_eq!(
            app.view.active_modal, None,
            "Rename must be disabled when notebook is read-only"
        );
    }
}

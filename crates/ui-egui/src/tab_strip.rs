//! Strip of open notebook tabs shown above the editor toolbar and the Home header.
//!
//! The strip keeps a Home tab pinned to the left edge, one tab per open notebook
//! (cover swatch, title, and close button), and a New Notebook button at the right
//! edge. Open tabs are view-only state: switching and closing go through the same
//! notebook commands used everywhere else in the app.

use std::sync::Arc;

use egui::{Color32, CornerRadius, FontId, Rect, Sense, Stroke, Vec2, pos2};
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
const TAB_FONT_SIZE: f32 = 13.5;
const TAB_ICON_DIM: f32 = 19.0;
const NEW_TAB_SIZE: f32 = 32.0;
const SEPARATOR_HALF_H: f32 = 10.0;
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
    Close(usize),
    NewNotebook,
}

/// Rendered strip geometry, used to merge the active tab into the panel adjacent to it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct TabStripOutput {
    pub rect: Rect,
    pub active_span: Option<(f32, f32)>,
    pub position: ToolbarPosition,
    pub bridged: bool,
}

impl Default for TabStripOutput {
    fn default() -> Self {
        Self {
            rect: Rect::NOTHING,
            active_span: None,
            position: ToolbarPosition::Top,
            bridged: false,
        }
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
        crate::return_to_home(app);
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
        crate::return_to_home(app);
    }
}

fn apply_action(app: &mut PaperCraftApp, action: TabAction) {
    match action {
        TabAction::Home => {
            if app.view.screen != AppScreen::Home {
                crate::return_to_home(app);
            }
        }
        TabAction::Activate(index) => {
            if app.view.screen != AppScreen::Editor || app.session.active_notebook != index {
                crate::open_notebook_in_editor(app, index);
            }
        }
        TabAction::Close(pos) => close_tab(app, pos),
        TabAction::NewNotebook => {
            crate::modal::open(app, crate::modal::ActiveModal::NewNotebook);
        }
    }
}

/// Renders the tab strip on the active toolbar edge and applies any tab interaction.
pub(crate) fn show(app: &mut PaperCraftApp, ui: &mut egui::Ui) -> TabStripOutput {
    sync_open_tabs(app);
    let t = Tokens::for_prefs(&app.session.prefs);
    let pos = app.session.prefs.toolbar_position;
    let margin = match pos {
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
    };
    let frame = egui::Frame::new().fill(t.tab_strip_bg).inner_margin(margin);
    let mut out = TabStripOutput {
        position: pos,
        bridged: true,
        ..Default::default()
    };
    let mut action = None;
    let panel = match pos {
        ToolbarPosition::Top => egui::Panel::top("papercraft_tab_strip")
            .show_separator_line(false)
            .frame(frame),
        ToolbarPosition::Bottom => egui::Panel::bottom("papercraft_tab_strip_bottom")
            .show_separator_line(false)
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
        if pos.is_horizontal() {
            let (strip_rect, _) = ui.allocate_exact_size(
                Vec2::new(ui.available_width().max(0.0), TAB_HEIGHT),
                Sense::hover(),
            );
            action = draw_strip(app, ui, strip_rect, pos, &t, &mut out.active_span);
        } else {
            let (strip_rect, _) = ui.allocate_exact_size(
                Vec2::new(VERT_TAB_WIDTH, ui.available_height().max(0.0)),
                Sense::hover(),
            );
            action = draw_vertical_strip(app, ui, strip_rect, pos, &t, &mut out.active_span);
        }
    });
    out.rect = panel_resp.response.rect;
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
}

fn paint_tab_chrome(painter: &egui::Painter, rect: Rect, style: TabChromeStyle, t: &Tokens) {
    if style.active {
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

fn paint_separator(painter: &egui::Painter, x: f32, cy: f32, t: &Tokens) {
    painter.line_segment(
        [
            pos2(x, cy - SEPARATOR_HALF_H),
            pos2(x, cy + SEPARATOR_HALF_H),
        ],
        Stroke::new(1.0, crate::theme::header_hairline(t)),
    );
}

fn paint_horizontal_separator(painter: &egui::Painter, cx: f32, y: f32, t: &Tokens) {
    painter.line_segment(
        [
            pos2(cx - VERT_SEPARATOR_HALF_W, y),
            pos2(cx + VERT_SEPARATOR_HALF_W, y),
        ],
        Stroke::new(1.0, crate::theme::header_hairline(t)),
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
        FontId::new(TAB_FONT_SIZE, egui::FontFamily::Name("RichSansBold".into()))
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
        if t.is_dark {
            t.tab_strip_fg_muted
        } else {
            t.tab_strip_fg_muted.gamma_multiply(0.76)
        }
    } else {
        t.tab_strip_fg
    };
    let hover_target = if t.is_dark {
        let hover_bg = crate::motion::lerp_color(t.tab_strip_bg, t.header_bg, 0.55);
        if crate::theme::wcag_contrast(t.header_fg, hover_bg)
            > crate::theme::wcag_contrast(t.tab_strip_fg, hover_bg)
        {
            t.header_fg
        } else {
            t.tab_strip_fg
        }
    } else {
        Color32::WHITE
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
        .on_hover_text("Home (Shortcut: H)\nBrowse, search, and organize all of your notebooks.");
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
        },
        t,
    );
    let home_fg = if style.on_home {
        if t.is_dark { t.accent } else { t.header_fg }
    } else {
        inactive_tab_fg(home_hover_t, true, t)
    };
    paint_icon(
        ui.painter(),
        Rect::from_center_size(home_rect.center(), Vec2::splat(TAB_ICON_DIM)),
        Icon::Home,
        home_fg,
    );
    let action = (home_resp.clicked() && !style.on_home).then_some(TabAction::Home);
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
            CornerRadius::same(8),
            crate::motion::lerp_color(
                Color32::TRANSPARENT,
                t.header_bg.gamma_multiply(0.75),
                new_hover_t,
            ),
        );
    }
    paint_icon(
        ui.painter(),
        Rect::from_center_size(new_rect.center(), Vec2::splat(TAB_ICON_DIM)),
        Icon::Plus,
        inactive_tab_fg(new_hover_t, true, t),
    );
    new_resp.clicked().then_some(TabAction::NewNotebook)
}

struct NotebookTabDraw<'a> {
    pos_idx: usize,
    tab: &'a OpenTab,
    rect: Rect,
    active: bool,
    bold_title: bool,
    touch_ergonomics: bool,
    title: &'a str,
    cover: papercraft_doc::NotebookCover,
    toolbar_pos: ToolbarPosition,
}

fn tab_display_info(
    app: &PaperCraftApp,
    tab_index: usize,
) -> Option<(&str, papercraft_doc::NotebookCover)> {
    if tab_index == app.session.active_notebook
        && app.session.active_notebook < app.session.notebooks.len()
    {
        Some((app.session.doc.title.as_str(), app.session.doc.cover))
    } else {
        app.session
            .notebooks
            .get(tab_index)
            .map(|doc| (doc.title.as_str(), doc.cover))
    }
}

struct CloseBadgeArgs {
    close_rect: Rect,
    icon_dim: f32,
    active: bool,
    hovered: bool,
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
    if !args.active && !args.hovered {
        return;
    }
    let close_hovered = close_resp.hovered();
    if close_hovered {
        ui.painter().rect_filled(
            args.close_rect,
            CornerRadius::same(6),
            t.header_fg.gamma_multiply(0.16),
        );
    }
    let close_fg = if args.active {
        if close_hovered {
            t.header_fg
        } else {
            t.header_fg_muted
        }
    } else {
        inactive_tab_fg(args.hover_t, !close_hovered, t)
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
    format!("{display_title}\nClick to switch notebooks. Middle-click or press × to close the tab.")
}

fn draw_notebook_tab(
    ui: &mut egui::Ui,
    base_id: egui::Id,
    spec: NotebookTabDraw<'_>,
    t: &Tokens,
) -> (TabSlot, Option<TabAction>) {
    let rect = spec.rect;
    let active = spec.active;
    let tab_id = base_id.with(("tab", spec.tab.id.as_str(), spec.tab.index));
    let resp = ui
        .interact(rect, tab_id, Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tab_tooltip(spec.title));
    let hovered = resp.contains_pointer();
    let allow_close = active || (!spec.touch_ergonomics && rect.width() >= TAB_CLOSE_MIN_WIDTH);
    let close_rect = Rect::from_center_size(
        pos2(
            rect.right() - TAB_PAD_X * 0.5 - TAB_CLOSE_SIZE * 0.5,
            rect.center().y,
        ),
        Vec2::splat(TAB_CLOSE_SIZE),
    );
    let close_hit_rect = if spec.touch_ergonomics && active {
        close_rect.expand(6.0).intersect(rect)
    } else {
        close_rect
    };
    let close_resp = allow_close.then(|| {
        ui.interact(close_hit_rect, tab_id.with("close"), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text("Close tab")
    });

    let hover_t = crate::motion::hover_factor(ui.ctx(), tab_id.with("hov"), hovered && !active);
    let painter = ui.painter();
    paint_tab_chrome(
        painter,
        rect,
        TabChromeStyle {
            active,
            hover_t,
            pos: spec.toolbar_pos,
        },
        t,
    );

    let content_painter = painter.with_clip_rect(painter.clip_rect().intersect(rect));
    let cover_left = if rect.width() < TAB_CLOSE_MIN_WIDTH && !active {
        rect.center().x - TAB_COVER_SIZE.x * 0.5
    } else {
        rect.left() + TAB_PAD_X
    };
    let cover_rect = Rect::from_min_size(
        pos2(cover_left, rect.center().y - TAB_COVER_SIZE.y * 0.5),
        TAB_COVER_SIZE,
    );
    crate::customization_modals::paint_hardcover_book_cover(
        &content_painter,
        cover_rect,
        spec.cover,
        None,
        crate::theme::header_hairline(t),
    );

    let text_left = cover_rect.right() + TAB_COVER_GAP;
    let text_right = if allow_close {
        close_rect.left() - 4.0
    } else {
        rect.right() - TAB_PAD_X
    };
    if text_right - text_left >= 16.0 {
        let text_color = if active {
            t.header_fg
        } else {
            inactive_tab_fg(hover_t, true, t)
        };
        let galley = tab_title_galley(
            ui,
            spec.title,
            text_right - text_left,
            text_color,
            spec.bold_title,
        );
        let text_pos = pos2(text_left, rect.center().y - galley.size().y * 0.5);
        content_painter.galley_with_override_text_color(text_pos, galley, text_color);
    }

    paint_tab_close_badge(
        ui,
        close_resp.as_ref(),
        &CloseBadgeArgs {
            close_rect,
            icon_dim: TAB_CLOSE_ICON_DIM,
            active,
            hovered,
            hover_t,
        },
        t,
    );

    let close_clicked = close_resp.as_ref().is_some_and(|r| r.clicked());
    let action = if close_clicked || resp.middle_clicked() {
        Some(TabAction::Close(spec.pos_idx))
    } else if resp.clicked() && !active {
        Some(TabAction::Activate(spec.tab.index))
    } else {
        None
    };
    let slot = TabSlot {
        pos: spec.pos_idx,
        rect,
        active,
        hovered,
    };
    (slot, action)
}

fn draw_vertical_notebook_tab(
    ui: &mut egui::Ui,
    base_id: egui::Id,
    spec: NotebookTabDraw<'_>,
    t: &Tokens,
) -> (TabSlot, Option<TabAction>) {
    let rect = spec.rect;
    let active = spec.active;
    let tab_id = base_id.with(("vtab", spec.tab.id.as_str(), spec.tab.index));
    let resp = ui
        .interact(rect, tab_id, Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tab_tooltip(spec.title));
    let hovered = resp.contains_pointer();
    let allow_close = active || !spec.touch_ergonomics;
    let close_rect = Rect::from_center_size(
        pos2(rect.right() - 8.5, rect.top() + 8.5),
        Vec2::splat(VERT_CLOSE_SIZE),
    );
    let close_resp = allow_close.then(|| {
        let close_hit_rect = if spec.touch_ergonomics && active {
            close_rect.expand(6.0).intersect(rect)
        } else {
            close_rect
        };
        ui.interact(close_hit_rect, tab_id.with("close"), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text("Close tab")
    });

    let hover_t = crate::motion::hover_factor(ui.ctx(), tab_id.with("hov"), hovered && !active);
    let painter = ui.painter();
    paint_tab_chrome(
        painter,
        rect,
        TabChromeStyle {
            active,
            hover_t,
            pos: spec.toolbar_pos,
        },
        t,
    );

    let content_painter = painter.with_clip_rect(painter.clip_rect().intersect(rect));
    let cover_scale = (rect.height() / VERT_TAB_HEIGHT).clamp(0.65, 1.0);
    let cover_center = pos2(rect.center().x - 1.0, rect.center().y + 3.5 * cover_scale);
    let cover_rect = Rect::from_center_size(cover_center, VERT_COVER_SIZE * cover_scale);
    crate::customization_modals::paint_hardcover_book_cover(
        &content_painter,
        cover_rect,
        spec.cover,
        None,
        crate::theme::header_hairline(t),
    );

    paint_tab_close_badge(
        ui,
        close_resp.as_ref(),
        &CloseBadgeArgs {
            close_rect,
            icon_dim: VERT_CLOSE_ICON_DIM,
            active,
            hovered,
            hover_t,
        },
        t,
    );

    let action =
        if close_resp.as_ref().is_some_and(egui::Response::clicked) || resp.middle_clicked() {
            Some(TabAction::Close(spec.pos_idx))
        } else if resp.clicked() && !active {
            Some(TabAction::Activate(spec.tab.index))
        } else {
            None
        };
    let slot = TabSlot {
        pos: spec.pos_idx,
        rect,
        active,
        hovered,
    };
    (slot, action)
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
}

struct TabScrollWindowSpec<'a> {
    base_id: egui::Id,
    prefix: &'a str,
    area_rect: Rect,
    n: usize,
    visible: usize,
    active_pos: Option<usize>,
    horizontal: bool,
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
            if i.pointer.primary_down()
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
            .unwrap_or(0.0);
        if step_delta.abs() > 0.1 {
            accum += step_delta;
            while accum >= 24.0 {
                first = first.saturating_sub(1);
                accum -= 24.0;
            }
            while accum <= -24.0 {
                first = (first + 1).min(max_first);
                accum += 24.0;
            }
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
) -> Option<TabAction> {
    let base_id = egui::Id::unique("papercraft_tab_strip");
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
    let area_left = home_rect.right() + TAB_GAP * 2.0;
    let area_right = (new_rect.left() - 6.0).max(area_left);
    let area_w = area_right - area_left;
    let area_rect = Rect::from_min_max(
        pos2(area_left, strip.top()),
        pos2(area_right, strip.bottom()),
    );
    let n = tabs.len();
    let mut slots: Vec<TabSlot> = Vec::new();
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
            },
        );
        let gaps = TAB_GAP * visible.saturating_sub(1) as f32;
        let tab_w = ((area_w - gaps) / visible as f32).clamp(min_tab_w, TAB_MAX_WIDTH);

        for (slot_idx, pos_idx) in (first..(first + visible).min(n)).enumerate() {
            let x = area_left + slot_idx as f32 * (tab_w + TAB_GAP);
            let rect = Rect::from_min_size(pos2(x, strip.top()), Vec2::new(tab_w, strip.height()));
            let tab = &tabs[pos_idx];
            let active = active_pos == Some(pos_idx);
            let Some((title, cover)) = tab_display_info(app, tab.index) else {
                continue;
            };

            let (slot, tab_action) = draw_notebook_tab(
                ui,
                base_id,
                NotebookTabDraw {
                    pos_idx,
                    tab,
                    rect,
                    active,
                    bold_title: active && app.view.rich_fonts_installed,
                    touch_ergonomics: app.view.touch_ergonomics_active,
                    title,
                    cover,
                    toolbar_pos,
                },
                t,
            );
            if let Some(tab_action) = tab_action {
                action = Some(tab_action);
            }
            if active {
                *active_span = Some((rect.left(), rect.right()));
            }
            slots.push(slot);
        }
    }

    let home_quiet = !on_home && !home_resp.contains_pointer();
    draw_tab_separators(ui.painter(), &slots, home_quiet, cy, t);

    action
}

fn draw_vertical_strip(
    app: &PaperCraftApp,
    ui: &mut egui::Ui,
    strip: Rect,
    toolbar_pos: ToolbarPosition,
    t: &Tokens,
    active_span: &mut Option<(f32, f32)>,
) -> Option<TabAction> {
    let base_id = egui::Id::unique("papercraft_tab_strip_vert");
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
    let area_top = home_rect.bottom() + TAB_GAP * 2.0;
    let area_bottom = (new_rect.top() - 6.0).max(area_top);
    let area_h = area_bottom - area_top;
    let area_rect = Rect::from_min_max(
        pos2(strip.left(), area_top),
        pos2(strip.right(), area_bottom),
    );
    let n = tabs.len();
    let mut slots: Vec<TabSlot> = Vec::new();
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
            },
        );

        for (slot_idx, pos_idx) in (first..(first + visible).min(n)).enumerate() {
            let y = area_top + slot_idx as f32 * (vert_tab_h + TAB_GAP);
            let rect =
                Rect::from_min_size(pos2(strip.left(), y), Vec2::new(strip.width(), vert_tab_h));
            let tab = &tabs[pos_idx];
            let active = active_pos == Some(pos_idx);
            let Some((title, cover)) = tab_display_info(app, tab.index) else {
                continue;
            };

            let (slot, tab_action) = draw_vertical_notebook_tab(
                ui,
                base_id,
                NotebookTabDraw {
                    pos_idx,
                    tab,
                    rect,
                    active,
                    bold_title: false,
                    touch_ergonomics: app.view.touch_ergonomics_active,
                    title,
                    cover,
                    toolbar_pos,
                },
                t,
            );
            if let Some(tab_action) = tab_action {
                action = Some(tab_action);
            }
            if active {
                *active_span = Some((rect.top(), rect.bottom()));
            }
            slots.push(slot);
        }
    }

    let home_quiet = !on_home && !home_resp.contains_pointer();
    draw_vertical_tab_separators(ui.painter(), &slots, home_quiet, cx, t);

    action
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
            },
            access_token: "a".to_string(),
            refresh_token: "r".to_string(),
            access_expires_at_ms: 99999,
            refresh_expires_at_ms: 99999,
            device_name: "PC".to_string(),
            last_auth_ms: 1000,
        };
        let pull = papercraft_sync_protocol::SyncPullResponse {
            server_cursor: 1,
            user: acct.user.clone(),
            notebooks: Vec::new(),
            folders: Vec::new(),
            studio_prefs: None,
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
}

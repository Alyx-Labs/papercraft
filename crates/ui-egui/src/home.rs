//! Notebooks Home & Library screen displaying all notebooks with visual covers
//! and live first-page previews. Selecting any notebook opens it in the editor.

use egui::{Color32, CornerRadius, Margin, Rect, RichText, Sense, Stroke, StrokeKind, Vec2, pos2};
use papercraft_doc::{
    Document, LibrarySortBy, LibraryViewMode, MAX_FOLDER_DEPTH, MAX_LIBRARY_FOLDERS,
};
use papercraft_sync::EntitySyncStatus;
use serde_json::json;
use std::sync::Arc;

use crate::PaperCraftApp;
use crate::icons::{
    Icon, SidebarEdge, SidebarEdgeButtonSpec, SidebarEdgeSize, TOOLBAR_CONTROL_HEIGHT,
    compact_icon_button, icon_button, paint_icon, sidebar_edge_button_sized, toolbar_icon_button,
};
use crate::library_folders::{
    BreadcrumbContext, FOLDER_NAV_ICON_ASPECT, FolderGridSpec, FolderListSpec, FolderNode,
    LibraryAction, LibraryScope, NotebookDragPayload, SIDEBAR_MIN_VIEWPORT, apply_library_action,
    current_scope, display_folder_path, draw_scope_breadcrumb, draw_subfolder_list,
    draw_subfolder_tiles, folder_depth, folder_leaf, folder_tree, folder_visual_colors, menu_item,
    move_to_folder_menu_contents, path_within, plural, show_sidebar_panel_in, subfolders_of,
};
use crate::modal::{self, ActiveModal};
use crate::theme::Tokens;

const HEADER_ROW_HEIGHT: f32 = TOOLBAR_CONTROL_HEIGHT;
const UTILITY_BAR_ROW_HEIGHT: f32 = 36.0;
const UNIFIED_HEADER_MIN_W: f32 = 820.0;
const UNIFIED_RIGHT_CONTROLS_W: f32 = 296.0;
const UNIFIED_VIEW_CONTROLS_W: f32 = 188.0;
const BRAND_BADGE_SIZE: f32 = HEADER_ROW_HEIGHT;
const VERTICAL_HOME_HEADER_WIDTH: f32 = 52.0;
const MIN_CARD_WIDTH: f32 = 232.0;
/// Phone-width viewports use narrower cards so folders and notebooks render in a 2-column grid.
const MOBILE_GRID_MAX_W: f32 = 560.0;
const MOBILE_MIN_CARD_WIDTH: f32 = 120.0;
const CARD_HEIGHT: f32 = 236.0;
const NOTEBOOK_CAPTION_HEIGHT: f32 = 70.0;
const CARD_GAP: f32 = 16.0;
const ROW_GAP: f32 = 16.0;
const MIN_SIDE_PAD: f32 = 24.0;
const SCROLLBAR_RESERVE: f32 = 16.0;
const SEARCH_INPUT_WIDTH: f32 = 220.0;

#[cfg_attr(not(test), allow(dead_code))]
#[derive(Clone, Debug)]
pub(crate) struct HomeMetrics {
    pub(crate) header_rect: Rect,
    pub(crate) sidebar_rect: Option<Rect>,
    pub(crate) drawer_rect: Option<Rect>,
    pub(crate) content_rect: Rect,
    pub(crate) folder_tile_rects: Vec<Rect>,
    pub(crate) card_rects: Vec<Rect>,
    pub(crate) create_card_rect: Option<Rect>,
    pub(crate) first_card_actions_rect: Rect,
}

#[derive(Clone, Copy, Debug)]
struct HomeGridLayout {
    cols: usize,
    card_w: f32,
    content_w: f32,
    side_pad: f32,
}

#[derive(Clone, Copy, Debug)]
enum GridSlot {
    Notebook(usize),
    Trash(usize),
    CreateNew,
}

/// Renders the Notebooks Library home screen.
pub fn show(app: &mut PaperCraftApp, ui: &mut egui::Ui) {
    let _ = show_inner(app, ui);
}

struct HomeBodySnapshot {
    scope: LibraryScope,
    tree: Vec<FolderNode>,
    searching: bool,
    show_trash: bool,
    subfolders: Vec<FolderNode>,
    folder_parent_path: String,
    can_add_folder_here: bool,
    show_folders_section: bool,
    matching: Vec<usize>,
    show_create_card: bool,
    show_empty: bool,
}

fn collect_home_body_snapshot(app: &PaperCraftApp) -> HomeBodySnapshot {
    let scope = current_scope(app);
    let tree = folder_tree(app);
    let searching = !app.view.library_search.trim().is_empty();
    let show_trash = scope == LibraryScope::Trash;
    let (subfolders, folder_parent_path) = if searching {
        (Vec::new(), String::new())
    } else {
        match scope {
            LibraryScope::All => (subfolders_of(&tree, ""), String::new()),
            LibraryScope::Folder(ref path) => (subfolders_of(&tree, path), path.clone()),
            _ => (Vec::new(), String::new()),
        }
    };
    let can_add_folder_here =
        tree.len() < MAX_LIBRARY_FOLDERS && folder_depth(&folder_parent_path) < MAX_FOLDER_DEPTH;
    let show_folders_section = !searching
        && (!subfolders.is_empty()
            || (matches!(scope, LibraryScope::All | LibraryScope::Folder(_))
                && can_add_folder_here));
    let matching = if show_trash {
        matching_trash_indices(app)
    } else {
        matching_notebook_indices(app)
    };
    let show_create_card = !searching
        && app.session.notebooks.len() < papercraft_engine::MAX_NOTEBOOKS
        && matches!(
            scope,
            LibraryScope::All | LibraryScope::Folder(_) | LibraryScope::Unfiled
        );
    let show_empty = matching.is_empty() && !show_folders_section && !show_create_card;
    HomeBodySnapshot {
        scope,
        tree,
        searching,
        show_trash,
        subfolders,
        folder_parent_path,
        can_add_folder_here,
        show_folders_section,
        matching,
        show_create_card,
        show_empty,
    }
}

fn advance_home_transitions(
    app: &mut PaperCraftApp,
    ctx: &egui::Context,
    snap: &HomeBodySnapshot,
) -> (f32, f32) {
    let scope_key = snap.scope.motion_key();
    let view_key = (
        app.session.prefs.library_view_mode,
        app.session.prefs.library_sort_by,
        app.session.prefs.library_sort_ascending,
        snap.show_empty,
    );
    let dt = ctx.input(|i| i.stable_dt);
    let scope_changed = app
        .view
        .motion
        .home_scope
        .last_key
        .as_deref()
        .is_some_and(|prev| prev != scope_key);
    if app.view.motion.home_scope.advance(scope_key, dt) {
        ctx.request_repaint();
    }
    if scope_changed {
        app.view.motion.home_view.sync(view_key);
    } else if app.view.motion.home_view.advance(view_key, dt) {
        ctx.request_repaint();
    }
    (
        app.view.motion.home_scope.opacity(),
        app.view.motion.home_view.opacity(),
    )
}

pub(crate) fn show_inner(app: &mut PaperCraftApp, ui: &mut egui::Ui) -> HomeMetrics {
    app.install_rich_fonts_if_needed(ui.ctx());
    crate::touch_drag::handle_frame_start(ui.ctx());
    let t = Tokens::for_prefs(&app.session.prefs);
    let toolbar_pos = app.session.prefs.toolbar_position;
    let inspector_edge = if toolbar_pos == papercraft_doc::ToolbarPosition::Left {
        SidebarEdge::Left
    } else {
        SidebarEdge::Right
    };
    let pre_header_rect = ui.available_rect_before_wrap();
    let sidebar_docked_est = match toolbar_pos {
        papercraft_doc::ToolbarPosition::Top | papercraft_doc::ToolbarPosition::Bottom => {
            pre_header_rect.width() >= SIDEBAR_MIN_VIEWPORT
                && (pre_header_rect.height() - (HEADER_ROW_HEIGHT + 10.0)) >= 460.0
        }
        papercraft_doc::ToolbarPosition::Left | papercraft_doc::ToolbarPosition::Right => {
            (pre_header_rect.width() - VERTICAL_HOME_HEADER_WIDTH) >= SIDEBAR_MIN_VIEWPORT
                && pre_header_rect.height() >= 460.0
        }
    };
    let header_rect = draw_home_header(app, ui, !sidebar_docked_est, &t);
    let avail_rect = ui.available_rect_before_wrap();
    let home_outer_w = avail_rect.width();
    let home_outer_h = avail_rect.height();
    let show_sidebar = home_outer_w >= SIDEBAR_MIN_VIEWPORT && home_outer_h >= 460.0;
    if show_sidebar {
        app.view.library_sidebar_drawer_open = false;
    }
    let sidebar_rect = show_sidebar.then(|| show_sidebar_panel_in(app, ui, &t, home_outer_w));
    let canvas_rect = ui.available_rect_before_wrap();
    crate::toolbar::paint_editor_header_outer_edge(ui, header_rect, canvas_rect, toolbar_pos, &t);

    let mut folder_tile_rects = Vec::new();
    let mut grid_metrics = (Vec::new(), None, Rect::NOTHING);
    let mut content_rect = Rect::NOTHING;

    egui::CentralPanel::default()
        .frame(egui::Frame::NONE.fill(t.panel_bg))
        .show(ui, |ui| {
            let outer_rect = ui.available_rect_before_wrap();
            app.view.last_home_rect = Some(outer_rect);
            let bg_resp = ui.interact(
                outer_rect,
                ui.make_persistent_id("papercraft_home_library_bg"),
                Sense::click(),
            );
            app.view.first_access_bg_widget_ids.push(bg_resp.id);
            let compact_vertical = outer_rect.height() < 520.0;
            let v_pad = if compact_vertical { 8.0 } else { 20.0 };
            let layout = compute_grid_layout(outer_rect.width());
            let content_left = outer_rect.left() + layout.side_pad;
            let content_right =
                (outer_rect.right() - layout.side_pad).max(content_left + layout.content_w);
            let content_top = outer_rect.top() + v_pad;
            let content_bottom = (outer_rect.bottom() - v_pad).max(content_top + 40.0);
            content_rect = Rect::from_min_max(
                pos2(content_left, content_top),
                pos2(content_right, content_bottom),
            );
            let header_snap = collect_home_body_snapshot(app);
            let header_info = SectionHeaderInfo {
                scope: &header_snap.scope,
                tree: &header_snap.tree,
                subfolder_count: header_snap.subfolders.len(),
                shown_count: header_snap.matching.len(),
                searching: header_snap.searching,
            };

            ui.scope_builder(egui::UiBuilder::new().max_rect(content_rect), |ui| {
                let unified_header = show_sidebar
                    && !header_snap.searching
                    && layout.content_w >= UNIFIED_HEADER_MIN_W;
                let draw_top_chrome = |app: &mut PaperCraftApp, ui: &mut egui::Ui| {
                    ui.allocate_ui_with_layout(
                        Vec2::new(layout.content_w, 0.0),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            if let Some(err_msg) = app.view.pdf_import_error.clone() {
                                draw_home_pdf_error_alert(app, ui, &err_msg, &t);
                                ui.add_space(10.0);
                            }
                            let move_add_to_utility = !unified_header
                                && !header_snap.show_trash
                                && layout.content_w < 480.0;
                            draw_library_section_header(
                                app,
                                ui,
                                &header_info,
                                unified_header,
                                !move_add_to_utility,
                                !compact_vertical,
                                &t,
                            );
                            if !unified_header {
                                ui.add_space(if compact_vertical { 6.0 } else { 8.0 });
                                draw_library_utility_bar(
                                    app,
                                    ui,
                                    move_add_to_utility,
                                    header_snap.searching,
                                    &t,
                                );
                            }
                        },
                    );
                };

                if !compact_vertical {
                    draw_top_chrome(app, ui);
                    ui.add_space(14.0);
                }

                let home_scroll_id =
                    ui.make_persistent_id(egui::IdSalt::new("papercraft_home_library_scroll"));
                let pending_home_y =
                    crate::scrollbar::take_pending_offset(ui.ctx(), home_scroll_id);
                let mut home_scroll = egui::ScrollArea::vertical()
                    .id_salt("papercraft_home_library_scroll")
                    .scroll_source(crate::touch_drag::scroll_source(ui, app))
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                    .auto_shrink([false, false]);
                if let Some(y) = pending_home_y {
                    home_scroll = home_scroll.vertical_scroll_offset(y).animated(false);
                }
                let home_scroll_out = home_scroll.show(ui, |ui| {
                    if compact_vertical {
                        draw_top_chrome(app, ui);
                        ui.add_space(10.0);
                    }
                    let body_snap = collect_home_body_snapshot(app);
                    let (scope_opacity, view_opacity) =
                        advance_home_transitions(app, ui.ctx(), &body_snap);
                    ui.multiply_opacity(scope_opacity * view_opacity);
                    if body_snap.show_empty {
                        ui.set_width(layout.content_w);
                        if body_snap.show_trash {
                            draw_empty_trash_state(ui, body_snap.searching, &t);
                        } else if body_snap.searching {
                            draw_empty_search_state(app, ui, &body_snap.scope, &t);
                        } else {
                            draw_empty_scope_state(ui, &body_snap.scope, &t);
                        }
                        return;
                    }

                    if body_snap.show_folders_section {
                        draw_folders_section_heading(ui, &t);
                        ui.add_space(10.0);
                        folder_tile_rects =
                            if app.session.prefs.library_view_mode == LibraryViewMode::List {
                                draw_subfolder_list(
                                    app,
                                    ui,
                                    &FolderListSpec {
                                        nodes: &body_snap.subfolders,
                                        parent_path: &body_snap.folder_parent_path,
                                        show_new_folder_row: body_snap.can_add_folder_here,
                                        list_w: layout.content_w,
                                    },
                                    &t,
                                )
                            } else {
                                draw_subfolder_tiles(
                                    app,
                                    ui,
                                    &FolderGridSpec {
                                        nodes: &body_snap.subfolders,
                                        parent_path: &body_snap.folder_parent_path,
                                        show_new_folder_card: body_snap.can_add_folder_here,
                                        cols: layout.cols,
                                        tile_w: layout.card_w,
                                        gap: CARD_GAP,
                                    },
                                    &t,
                                )
                            };
                        if !body_snap.matching.is_empty() || body_snap.show_create_card {
                            ui.add_space(22.0);
                            draw_notebooks_section_heading(ui, &t);
                            let notebooks_gap =
                                if app.session.prefs.library_view_mode == LibraryViewMode::List {
                                    10.0
                                } else {
                                    6.0
                                };
                            ui.add_space(notebooks_gap);
                        }
                    }

                    let mut slots: Vec<GridSlot> = if body_snap.show_trash {
                        body_snap
                            .matching
                            .iter()
                            .copied()
                            .map(GridSlot::Trash)
                            .collect()
                    } else {
                        body_snap
                            .matching
                            .iter()
                            .copied()
                            .map(GridSlot::Notebook)
                            .collect()
                    };
                    if body_snap.show_create_card {
                        slots.push(GridSlot::CreateNew);
                    }

                    grid_metrics = if app.session.prefs.library_view_mode == LibraryViewMode::List {
                        draw_notebook_list(app, ui, &slots, &body_snap.tree, layout.content_w, &t)
                    } else {
                        draw_notebook_grid(
                            app,
                            ui,
                            &slots,
                            &body_snap.tree,
                            layout.cols,
                            layout.card_w,
                            &t,
                        )
                    };
                    ui.add_space(12.0);
                });
                app.view.first_access_scroll_widget_ids.extend(
                    crate::scrollbar::vertical_scroll_passive_ids(home_scroll_out.id),
                );
                let rail_right = outer_rect.right();
                let rail_top = home_scroll_out.inner_rect.top() + 4.0;
                let mut rail_bottom = (outer_rect.bottom() - 8.0).max(rail_top + 4.0);
                if let Some(hud) = app.view.last_bottom_hud_rect
                    && hud.is_positive()
                    && hud.right() > outer_rect.right() - 60.0
                {
                    rail_bottom = rail_bottom.min(hud.top() - 10.0).max(rail_top);
                }
                let rail_rect = Rect::from_min_max(
                    pos2(rail_right - 18.0, rail_top),
                    pos2(rail_right, rail_bottom),
                );
                let home_interactive =
                    app.view.active_modal.is_none() && !app.view.motion.screen.is_exiting();
                crate::scrollbar::attach_vertical_to_scroll_area(
                    ui,
                    app,
                    &home_scroll_out,
                    rail_rect,
                    3.0,
                    home_interactive,
                    &t,
                );
            });

            if !header_snap.show_trash
                && !header_snap.searching
                && matches!(
                    header_snap.scope,
                    LibraryScope::All | LibraryScope::Folder(_)
                )
            {
                let label = if matches!(header_snap.scope, LibraryScope::Folder(_)) {
                    "New Subfolder..."
                } else {
                    "New Folder..."
                };
                let menu_w = clamped_home_popup_width(app, ui.ctx(), 220.0, false);
                let mut create_parent = None;
                egui::Popup::context_menu(&bg_resp)
                    .width(menu_w)
                    .show(|ui| {
                        if menu_item(
                            ui,
                            Icon::FolderPlus,
                            label,
                            header_snap.can_add_folder_here,
                            false,
                            &t,
                        )
                        .clicked()
                        {
                            create_parent = Some(header_snap.folder_parent_path.clone());
                            ui.close();
                        }
                    });
                if let Some(parent) = create_parent {
                    apply_library_action(
                        app,
                        LibraryAction::NewFolder {
                            parent,
                            move_notebook: None,
                        },
                    );
                }
            }
        });

    let drawer_rect =
        crate::inspector::show_home_overlay_on_edge(app, ui, inspector_edge, avail_rect);
    shrink_home_rect_for_overlay_drawer(&mut app.view.last_home_rect, drawer_rect, inspector_edge);

    let nav_drawer_rect = (!show_sidebar)
        .then(|| crate::library_folders::show_sidebar_overlay(app, ui, avail_rect, &t))
        .flatten();
    shrink_home_rect_for_overlay_drawer(
        &mut app.view.last_home_rect,
        nav_drawer_rect,
        SidebarEdge::Left,
    );
    let sidebar_rect = sidebar_rect.or(nav_drawer_rect);

    if let Some(payload) = egui::DragAndDrop::payload::<NotebookDragPayload>(ui.ctx())
        && let Some(doc) = app.session.notebooks.get(payload.index)
    {
        crate::library_folders::paint_drag_ghost(ui.ctx(), &doc.title, &t);
    }
    crate::touch_drag::cleanup_if_idle(ui.ctx(), app.view.active_modal.is_some());

    HomeMetrics {
        header_rect,
        sidebar_rect,
        drawer_rect,
        content_rect,
        folder_tile_rects,
        card_rects: grid_metrics.0,
        create_card_rect: grid_metrics.1,
        first_card_actions_rect: grid_metrics.2,
    }
}

fn shrink_home_rect_for_overlay_drawer(
    last_home_rect: &mut Option<Rect>,
    drawer_rect: Option<Rect>,
    inspector_edge: SidebarEdge,
) {
    if let Some(dr) = drawer_rect
        && let Some(home_rect) = last_home_rect.as_mut()
    {
        match inspector_edge {
            SidebarEdge::Right => {
                home_rect.max.x = home_rect.max.x.min(dr.left()).max(home_rect.min.x);
            }
            SidebarEdge::Left => {
                home_rect.min.x = home_rect.min.x.max(dr.right()).min(home_rect.max.x);
            }
        }
    }
}

fn compute_grid_layout(avail_w: f32) -> HomeGridLayout {
    let avail_w = if avail_w.is_finite() {
        avail_w.max(0.0)
    } else {
        0.0
    };
    let min_pad = if avail_w < 460.0 { 12.0 } else { MIN_SIDE_PAD };
    let max_inner = (avail_w - min_pad * 2.0).max(1.0);
    let budget = if avail_w < 260.0 {
        max_inner
    } else {
        (avail_w - min_pad * 2.0 - SCROLLBAR_RESERVE).clamp(180.0, max_inner)
    };
    let is_mobile = avail_w < MOBILE_GRID_MAX_W;
    let min_card_w = if is_mobile {
        MOBILE_MIN_CARD_WIDTH
    } else {
        MIN_CARD_WIDTH
    };
    let cols = ((budget + CARD_GAP) / (min_card_w + CARD_GAP))
        .floor()
        .max(1.0) as usize;
    // Keep a readable two-column grid on phones instead of letting narrower cards
    // multiply into three cramped columns just below the desktop breakpoint.
    let cols = if is_mobile { cols.min(2) } else { cols };
    let total_gaps = cols.saturating_sub(1) as f32 * CARD_GAP;
    let card_w = ((budget - total_gaps) / cols as f32).max(1.0);
    let grid_w = cols as f32 * card_w + total_gaps;
    let content_w = budget.max(grid_w).min(avail_w.max(1.0));
    let raw_pad = ((avail_w - (content_w + SCROLLBAR_RESERVE)) * 0.5).max(min_pad);
    let max_pad = ((avail_w - content_w) * 0.5).max(0.0);
    let side_pad = raw_pad.min(max_pad);
    HomeGridLayout {
        cols,
        card_w,
        content_w,
        side_pad,
    }
}

fn draw_notebook_grid(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    slots: &[GridSlot],
    folder_tree: &[FolderNode],
    cols: usize,
    card_w: f32,
    t: &Tokens,
) -> (Vec<Rect>, Option<Rect>, Rect) {
    let mut card_rects = Vec::new();
    let mut create_card_rect = None;
    let mut first_actions_rect = Rect::NOTHING;
    let cols = cols.max(1);
    let grid_w = cols as f32 * card_w + cols.saturating_sub(1) as f32 * CARD_GAP;

    ui.spacing_mut().item_spacing = Vec2::new(CARD_GAP, ROW_GAP);
    for row in slots.chunks(cols) {
        let (row_rect, _) = ui.allocate_exact_size(Vec2::new(grid_w, CARD_HEIGHT), Sense::hover());
        for (col_idx, &slot) in row.iter().enumerate() {
            let cell_min = pos2(
                row_rect.left() + col_idx as f32 * (card_w + CARD_GAP),
                row_rect.top(),
            );
            let cell_rect = Rect::from_min_size(cell_min, Vec2::new(card_w, CARD_HEIGHT));
            let mut cell_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(cell_rect)
                    .layout(egui::Layout::top_down(egui::Align::Min)),
            );
            match slot {
                GridSlot::Notebook(idx) => {
                    let (card_rect, actions_rect) =
                        draw_notebook_card(app, &mut cell_ui, idx, card_w, folder_tree, t);
                    if first_actions_rect == Rect::NOTHING {
                        first_actions_rect = actions_rect;
                    }
                    card_rects.push(card_rect);
                }
                GridSlot::Trash(idx) => {
                    let (card_rect, actions_rect) =
                        draw_trash_card(app, &mut cell_ui, idx, card_w, t);
                    if first_actions_rect == Rect::NOTHING {
                        first_actions_rect = actions_rect;
                    }
                    card_rects.push(card_rect);
                }
                GridSlot::CreateNew => {
                    create_card_rect =
                        Some(draw_create_notebook_card(app, &mut cell_ui, card_w, t));
                }
            }
        }
    }
    (card_rects, create_card_rect, first_actions_rect)
}

#[derive(Clone)]
enum CachedBrandLogo {
    Ready(egui::TextureHandle),
    Failed,
}

#[derive(Clone, Default)]
struct BrandLogoCache {
    target_px: [u32; 2],
    state: Option<CachedBrandLogo>,
}

fn resize_rgba_lanczos3_premultiplied(
    mut decoded: image::RgbaImage,
    target_w: u32,
    target_h: u32,
) -> egui::ColorImage {
    let src_w = decoded.width();
    let src_h = decoded.height();
    if src_w == 0 || src_h == 0 || (target_w == src_w && target_h == src_h) {
        return egui::ColorImage::from_rgba_unmultiplied(
            [src_w as usize, src_h as usize],
            decoded.as_raw(),
        );
    }
    for px in decoded.pixels_mut() {
        let a = u16::from(px[3]);
        px[0] = ((u16::from(px[0]) * a + 127) / 255) as u8;
        px[1] = ((u16::from(px[1]) * a + 127) / 255) as u8;
        px[2] = ((u16::from(px[2]) * a + 127) / 255) as u8;
    }
    let mut resized = image::imageops::resize(
        &decoded,
        target_w,
        target_h,
        image::imageops::FilterType::Lanczos3,
    );
    for px in resized.pixels_mut() {
        let a = px[3];
        px[0] = px[0].min(a);
        px[1] = px[1].min(a);
        px[2] = px[2].min(a);
    }
    egui::ColorImage::from_rgba_premultiplied(
        [target_w as usize, target_h as usize],
        resized.as_raw(),
    )
}

fn brand_logo_texture_for_px(
    ctx: &egui::Context,
    target_px: [u32; 2],
) -> Option<egui::TextureHandle> {
    let clamped_px = [target_px[0].clamp(1, 128), target_px[1].clamp(1, 128)];
    let cache_id = egui::Id::unique("papercraft-brand-logo-cache");
    if let Some(cached) = ctx.data_mut(|d| {
        let cache = d.get_temp_mut_or_default::<BrandLogoCache>(cache_id);
        (cache.target_px == clamped_px)
            .then(|| cache.state.clone())
            .flatten()
    }) {
        return match cached {
            CachedBrandLogo::Ready(tex) => Some(tex),
            CachedBrandLogo::Failed => None,
        };
    }

    const LOGO_PNG: &[u8] =
        include_bytes!("../../../apps/papercraft/assets/branding/papercraft-128.png");
    let (state, out) = match image::load_from_memory(LOGO_PNG) {
        Ok(img) => {
            let decoded = img.into_rgba8();
            let color_image =
                resize_rgba_lanczos3_premultiplied(decoded, clamped_px[0], clamped_px[1]);
            let tex = ctx.load_texture(
                format!("papercraft-brand-logo-{}x{}", clamped_px[0], clamped_px[1]),
                color_image,
                egui::TextureOptions::LINEAR,
            );
            (CachedBrandLogo::Ready(tex.clone()), Some(tex))
        }
        Err(err) => {
            log::warn!("Could not decode embedded PaperCraft logo PNG: {err}");
            (CachedBrandLogo::Failed, None)
        }
    };

    ctx.data_mut(|d| {
        let cache = d.get_temp_mut_or_default::<BrandLogoCache>(cache_id);
        *cache = BrandLogoCache {
            target_px: clamped_px,
            state: Some(state),
        };
    });
    out
}

#[cfg(test)]
fn brand_logo_texture(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    let placement = crate::icons::snap_icon_rect_to_pixels(
        Rect::from_min_size(egui::Pos2::ZERO, Vec2::splat(BRAND_BADGE_SIZE)),
        ctx.pixels_per_point(),
    )?;
    brand_logo_texture_for_px(ctx, placement.raster_px)
}

pub(crate) fn paint_brand_logo_badge(
    painter: &egui::Painter,
    ctx: &egui::Context,
    rect: Rect,
    t: &Tokens,
) {
    let ppp = painter.pixels_per_point();
    if let Some(placement) = crate::icons::snap_icon_rect_to_pixels(rect, ppp)
        && let Some(logo_tex) = brand_logo_texture_for_px(ctx, placement.raster_px)
    {
        painter.image(
            logo_tex.id(),
            placement.paint_rect,
            Rect::from_min_max(egui::Pos2::ZERO, pos2(1.0, 1.0)),
            Color32::WHITE,
        );
    } else {
        let min_dim = rect.width().min(rect.height());
        let radius = if min_dim <= 36.0 {
            9
        } else {
            (min_dim * 0.22).round().clamp(9.0, 16.0) as u8
        };
        painter.rect_filled(rect, CornerRadius::same(radius), t.header_active_bg);
        paint_icon(
            painter,
            rect.shrink(min_dim * 0.25),
            Icon::Library,
            t.header_active_fg,
        );
    }
}

fn draw_home_brand_badge(ui: &mut egui::Ui, t: &Tokens) -> egui::Response {
    let (badge_rect, resp) = ui.allocate_exact_size(Vec2::splat(BRAND_BADGE_SIZE), Sense::hover());
    paint_brand_logo_badge(ui.painter(), ui.ctx(), badge_rect, t);
    resp
}

const HOME_BRAND_ARROW_DIM: f32 = 12.0;
const HOME_BRAND_ARROW_EXTRA_W: f32 = 17.0;

fn draw_home_brand_toggle(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    compact_rail: bool,
    t: &Tokens,
) -> egui::Response {
    let open = app.view.library_sidebar_drawer_open;
    let gap = if compact_rail { 1.0 } else { 2.0 };
    let pad_right = if compact_rail { 0.0 } else { 3.0 };
    let total_w = BRAND_BADGE_SIZE + gap + HOME_BRAND_ARROW_DIM + pad_right;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(total_w, BRAND_BADGE_SIZE), Sense::click());
    if ui.is_rect_visible(rect) {
        let hov_t = crate::motion::hover_factor(ui.ctx(), resp.id.with("hov"), resp.hovered());
        let open_t = crate::motion::hover_factor(ui.ctx(), resp.id.with("open"), open);
        let p = ui.painter();
        let rest_fill =
            crate::motion::lerp_color(Color32::TRANSPARENT, t.header_control_hover, hov_t);
        let bg_fill = crate::motion::lerp_color(rest_fill, t.header_active_bg, open_t);
        if bg_fill.a() > 0 {
            p.rect_filled(rect, CornerRadius::same(10), bg_fill);
        }
        let badge_rect = Rect::from_min_size(rect.min, Vec2::splat(BRAND_BADGE_SIZE));
        let ppp = p.pixels_per_point();
        if let Some(placement) = crate::icons::snap_icon_rect_to_pixels(badge_rect, ppp)
            && let Some(logo_tex) = brand_logo_texture_for_px(ui.ctx(), placement.raster_px)
        {
            p.image(
                logo_tex.id(),
                placement.paint_rect,
                Rect::from_min_max(egui::Pos2::ZERO, pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        } else {
            p.rect_filled(badge_rect, CornerRadius::same(9), t.header_active_bg);
            paint_icon(p, badge_rect.shrink(8.0), Icon::Library, t.header_active_fg);
        }
        let arrow_icon = if open { Icon::PrevPage } else { Icon::NextPage };
        let rest_arrow = crate::motion::lerp_color(t.header_fg_muted, t.header_fg, hov_t);
        let arrow_fg = crate::motion::lerp_color(rest_arrow, t.header_active_fg, open_t);
        let arrow_rect = Rect::from_center_size(
            pos2(
                badge_rect.right() + gap + HOME_BRAND_ARROW_DIM * 0.5,
                rect.center().y,
            ),
            Vec2::splat(HOME_BRAND_ARROW_DIM),
        );
        paint_icon(p, arrow_rect, arrow_icon, arrow_fg);
    }
    let tip = if open {
        "Hide Library sidebar"
    } else {
        "Show Library sidebar"
    };
    let resp = resp
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tip);
    if resp.clicked() {
        app.view.library_sidebar_drawer_open = !app.view.library_sidebar_drawer_open;
        if app.view.library_sidebar_drawer_open {
            app.view.inspector_open = false;
        }
    }
    resp
}

struct HomeBrandVisibility {
    wordmark: bool,
    subtitle: bool,
    stage: bool,
    compact_stage: bool,
    sidebar_toggle: bool,
}

fn draw_home_brand(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    vis: HomeBrandVisibility,
    t: &Tokens,
) {
    if vis.sidebar_toggle {
        let _ = draw_home_brand_toggle(app, ui, false, t);
    } else {
        let _ = draw_home_brand_badge(ui, t);
    }

    if vis.wordmark {
        ui.add_space(2.0);
        ui.add(egui::Label::new(crate::theme::brand_wordmark_job(16.5, t)).selectable(false));
    }
    let raw_ver = env!("CARGO_PKG_VERSION");
    if vis.stage
        && vis.wordmark
        && let Some(stage_label) =
            papercraft_doc::header_stage_badge_label(raw_ver, vis.compact_stage)
    {
        ui.add(egui::Label::new(crate::theme::brand_stage_job(stage_label, t)).selectable(false))
            .on_hover_text(papercraft_doc::header_stage_badge_tooltip(raw_ver));
    }
    if vis.subtitle {
        let (sep_rect, _) =
            ui.allocate_exact_size(Vec2::new(7.0, HEADER_ROW_HEIGHT), Sense::hover());
        if ui.is_rect_visible(sep_rect) {
            let x = sep_rect.center().x;
            ui.painter().line_segment(
                [
                    pos2(x, sep_rect.top() + 8.0),
                    pos2(x, sep_rect.bottom() - 8.0),
                ],
                Stroke::new(1.0, crate::theme::header_hairline(t)),
            );
        }
        ui.label(
            RichText::new("Notebooks Library")
                .size(12.5)
                .color(t.header_fg_muted),
        );
    }
}

fn draw_home_profile_button_for_edge(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    edge: SidebarEdge,
    size: SidebarEdgeSize,
    t: &Tokens,
) {
    let summary = app.session.sync_status_summary();
    let cloud_pending = app.session.cloud_pending_changes_count();
    let (state_label, _) = crate::account_modal::status_badge_style(summary.connection, t);
    let dot_color = if summary.viewing_cloud {
        crate::account_modal::header_status_dot_color(summary.connection, t)
    } else if !t.is_dark {
        if app.view.inspector_open {
            t.header_active_fg
        } else {
            t.header_fg
        }
    } else {
        t.accent
    };
    let tip = if summary.viewing_cloud {
        let handle = summary
            .username
            .as_deref()
            .map_or_else(String::new, |u| format!(" · @{u}"));
        format!(
            "Profile & Settings: {}{handle}\nStatus: {} ({cloud_pending} pending)\nClick to open Profile, sync, studio appearance, and system settings.",
            summary.workspace_badge_text(),
            state_label,
        )
    } else {
        let prof = summary
            .active_local_profile_name
            .as_deref()
            .unwrap_or("Local");
        format!(
            "Profile & Settings: Local ({prof})\nClick to open Profile, sync, studio appearance, and system settings."
        )
    };
    let resp = sidebar_edge_button_sized(
        ui,
        SidebarEdgeButtonSpec {
            edge,
            icon: Icon::Account,
            label: "",
            max_width: None,
            open: app.view.inspector_open,
            enabled: true,
        },
        size,
        t,
    );
    if ui.is_rect_visible(resp.rect) {
        let hov_t = crate::motion::hover_factor(ui.ctx(), resp.id.with("dot_hov"), resp.hovered());
        let open_t = crate::motion::hover_factor(
            ui.ctx(),
            resp.id.with("dot_open"),
            app.view.inspector_open,
        );
        let rest_ring = crate::motion::lerp_color(t.header_bg, t.header_control_hover, hov_t);
        let ring_bg = crate::motion::lerp_color(rest_ring, t.header_active_bg, open_t);
        let dot_x = match edge {
            SidebarEdge::Right => resp.rect.right() - 8.5,
            SidebarEdge::Left => resp.rect.left() + 23.5,
        };
        let dot_c = pos2(dot_x, resp.rect.bottom() - 7.5);
        ui.painter().circle_filled(dot_c, 4.2, ring_bg);
        ui.painter().circle_filled(dot_c, 3.0, dot_color);
    }
    if resp.on_hover_text(tip).clicked() {
        if app.view.inspector_open {
            app.view.inspector_open = false;
        } else {
            crate::open_profile_drawer(app);
        }
    }
}

fn draw_home_package_button(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    draw_home_package_button_with_align(app, ui, None, t);
}

pub(crate) fn clamped_home_popup_width(
    app: &PaperCraftApp,
    ctx: &egui::Context,
    desired_w: f32,
    subtract_vertical_rail: bool,
) -> f32 {
    let mut max_w = (crate::safe_viewport_rect(app, ctx).width() - 16.0).max(140.0);
    if subtract_vertical_rail {
        max_w =
            (max_w - crate::tab_strip::TAB_STRIP_VERTICAL_WIDTH - VERTICAL_HOME_HEADER_WIDTH - 8.0)
                .max(140.0);
    }
    desired_w.min(max_w)
}

fn draw_home_package_button_with_align(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    align: Option<egui::RectAlign>,
    t: &Tokens,
) {
    let pkg_resp = toolbar_icon_button(ui, Icon::Library, None, false, true, t).on_hover_text(
        "Package Backup — export or import a complete backup (.pcraftpkg) with all saves and notebooks",
    );
    let mut export_pkg = false;
    let mut import_pkg = false;
    let menu_w = clamped_home_popup_width(app, ui.ctx(), 270.0, align.is_some());
    let mut popup = egui::Popup::menu(&pkg_resp).width(menu_w);
    if let Some(align) = align {
        popup = popup.align(align).gap(6.0);
    }
    popup.show(|ui| {
        if menu_item(
            ui,
            Icon::Export,
            "Export Complete Package (.pcraftpkg)...",
            true,
            false,
            t,
        )
        .clicked()
        {
            export_pkg = true;
        }
        if menu_item(
            ui,
            Icon::FolderOpen,
            "Import Complete Package (.pcraftpkg)...",
            true,
            false,
            t,
        )
        .clicked()
        {
            import_pkg = true;
        }
    });
    if export_pkg {
        let _ = app.trigger_export_package_dialog();
    } else if import_pkg {
        let _ = app.trigger_import_package_dialog();
    }
}

fn draw_home_open_pcraft_button(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    if toolbar_icon_button(ui, Icon::FolderOpen, None, false, true, t)
        .on_hover_text("Open .pcraft notebook file from disk (Ctrl+O)")
        .clicked()
    {
        app.trigger_open_notebook_dialog();
    }
}

fn home_rail_hairline_divider(ui: &mut egui::Ui, t: &Tokens) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(24.0, 8.0), Sense::hover());
    if ui.is_rect_visible(rect) {
        let y = rect.center().y;
        ui.painter().line_segment(
            [pos2(rect.left(), y), pos2(rect.right(), y)],
            Stroke::new(1.0, crate::theme::header_hairline(t)),
        );
    }
}

fn draw_home_search_button(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    align: egui::RectAlign,
    subtract_vertical_rail: bool,
    t: &Tokens,
) {
    let popup_id = egui::Id::unique("papercraft_home_search_popup");
    let focus_pending_id = popup_id.with("focus_pending");
    let was_open = egui::Popup::is_id_open(ui.ctx(), popup_id);
    let searching = !app.view.library_search.trim().is_empty();
    let tip = if searching {
        format!(
            "Search notebooks — filtering by \"{}\"\nClick to edit or clear.",
            app.view.library_search.trim()
        )
    } else if app.view.library_show_trash {
        "Search Trash...".to_string()
    } else {
        "Search notebooks...".to_string()
    };
    let search_resp = toolbar_icon_button(ui, Icon::Search, None, was_open || searching, true, t)
        .on_hover_text(tip);
    if !was_open && search_resp.clicked() {
        ui.ctx().data_mut(|d| d.insert_temp(focus_pending_id, true));
    }
    let popup_frame = egui::Frame::popup(ui.style())
        .fill(t.header_bg)
        .stroke(Stroke::new(1.0, t.header_border))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::same(8));
    let popup_w =
        clamped_home_popup_width(app, ui.ctx(), SEARCH_INPUT_WIDTH, subtract_vertical_rail);
    egui::Popup::from_toggle_button_response(&search_resp)
        .id(popup_id)
        .align(align)
        .gap(8.0)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .frame(popup_frame)
        .width(popup_w)
        .show(|ui| {
            let focus_now = ui
                .ctx()
                .data_mut(|d| d.remove_temp::<bool>(focus_pending_id))
                .unwrap_or(false);
            draw_search_input_inner(app, ui, t, focus_now, true);
            if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                egui::Popup::close_id(ui.ctx(), popup_id);
            }
        });
}

fn draw_home_header_horizontal(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    sidebar_collapsed: bool,
    t: &Tokens,
) {
    crate::toolbar::attach_toolbar_position_menu(app, ui, t);
    let is_bottom = app.session.prefs.toolbar_position == papercraft_doc::ToolbarPosition::Bottom;
    let avail_w = ui.available_width();
    let is_narrow = avail_w < 460.0;
    let gap = if is_narrow { 4.0 } else { 6.0 };
    let profile_size = if is_narrow {
        SidebarEdgeSize::ToolbarCompact
    } else {
        SidebarEdgeSize::Toolbar
    };
    let search_align = if is_bottom {
        egui::RectAlign::TOP_END
    } else {
        egui::RectAlign::BOTTOM_END
    };

    // Keep all header controls on a single row at every mobile width; trim secondary brand text
    // gracefully before anything could wrap or collide.
    let profile_w = crate::icons::sidebar_edge_button_sized_width(ui, "", None, profile_size);
    let right_w = profile_w + 3.0 * HEADER_ROW_HEIGHT + 3.0 * gap;
    let brand_w = BRAND_BADGE_SIZE
        + if sidebar_collapsed {
            HOME_BRAND_ARROW_EXTRA_W
        } else {
            0.0
        };
    let left_budget = (avail_w - right_w - gap).max(brand_w);
    let compact_stage = avail_w < 430.0;
    let wordmark_w = ui
        .painter()
        .layout_job(crate::theme::brand_wordmark_job(16.5, t))
        .size()
        .x;
    let wordmark_total_w = brand_w + 2.0 + gap + wordmark_w;
    let show_wordmark = wordmark_total_w <= left_budget;
    let stage_w = papercraft_doc::header_stage_badge_label(
        env!("CARGO_PKG_VERSION"),
        compact_stage,
    )
    .map_or(0.0, |lbl| {
        ui.painter()
            .layout_job(crate::theme::brand_stage_job(lbl, t))
            .size()
            .x
            + gap
    });
    let show_stage = show_wordmark && avail_w >= 320.0 && wordmark_total_w + stage_w <= left_budget;

    ui.horizontal(|ui| {
        ui.set_height(HEADER_ROW_HEIGHT);
        ui.spacing_mut().item_spacing = Vec2::new(gap, gap);
        draw_home_brand(
            app,
            ui,
            HomeBrandVisibility {
                wordmark: show_wordmark,
                subtitle: avail_w >= 920.0,
                stage: show_stage,
                compact_stage,
                sidebar_toggle: sidebar_collapsed,
            },
            t,
        );

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.set_height(HEADER_ROW_HEIGHT);
            ui.spacing_mut().item_spacing.x = gap;

            draw_home_profile_button_for_edge(app, ui, SidebarEdge::Right, profile_size, t);
            draw_home_package_button(app, ui, t);
            draw_home_open_pcraft_button(app, ui, t);
            draw_home_search_button(app, ui, search_align, false, t);
        });
    });
}

fn draw_home_header_vertical(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    edge: SidebarEdge,
    sidebar_collapsed: bool,
    t: &Tokens,
) {
    crate::toolbar::attach_toolbar_position_menu(app, ui, t);
    let rail_rect = ui.available_rect_before_wrap();
    let content_w = rail_rect.width().max(VERTICAL_HOME_HEADER_WIDTH - 2.0);
    ui.spacing_mut().item_spacing = Vec2::ZERO;

    let draw_contents = |app: &mut PaperCraftApp, ui: &mut egui::Ui, compact_v: bool| {
        ui.vertical_centered(|ui| {
            ui.set_width(content_w);
            ui.spacing_mut().item_spacing = Vec2::splat(2.0);
            let raw_ver = env!("CARGO_PKG_VERSION");
            let badge_tip = match (
                papercraft_doc::is_dev_prerelease(raw_ver),
                papercraft_doc::release_stage(raw_ver),
            ) {
                (true, _) => "PaperCraft (Dev Preview) — Notebooks Library",
                (false, papercraft_doc::ReleaseStage::Alpha) => {
                    "PaperCraft (Alpha) — Notebooks Library"
                }
                (false, papercraft_doc::ReleaseStage::Beta) => {
                    "PaperCraft (Beta) — Notebooks Library"
                }
                (false, papercraft_doc::ReleaseStage::Stable) => "PaperCraft — Notebooks Library",
            };
            if sidebar_collapsed {
                draw_home_brand_toggle(app, ui, true, t);
            } else {
                draw_home_brand_badge(ui, t).on_hover_text(badge_tip);
            }
            if !compact_v
                && let Some(stage_label) = papercraft_doc::header_stage_badge_label(raw_ver, true)
            {
                ui.add(
                    egui::Label::new(
                        RichText::new(stage_label)
                            .size(9.5)
                            .color(t.header_fg_muted),
                    )
                    .selectable(false),
                )
                .on_hover_text(papercraft_doc::header_stage_badge_tooltip(raw_ver));
            }
            ui.add_space(4.0);
            home_rail_hairline_divider(ui, t);
        });
        ui.add_space(4.0);

        ui.vertical_centered(|ui| {
            ui.set_width(content_w);
            ui.spacing_mut().item_spacing = Vec2::splat(4.0);
            let search_align = if edge == SidebarEdge::Left {
                egui::RectAlign::RIGHT_START
            } else {
                egui::RectAlign::LEFT_START
            };
            draw_home_search_button(app, ui, search_align, true, t);
            draw_home_open_pcraft_button(app, ui, t);
            let menu_align = if edge == SidebarEdge::Left {
                egui::RectAlign::RIGHT_START
            } else {
                egui::RectAlign::LEFT_START
            };
            draw_home_package_button_with_align(app, ui, Some(menu_align), t);
        });

        let bottom_h = 8.0 + 6.0 + HEADER_ROW_HEIGHT;
        let rem_h = if compact_v {
            6.0
        } else {
            (rail_rect.bottom() - bottom_h - ui.cursor().top()).max(6.0)
        };
        ui.add_space(rem_h);

        ui.vertical_centered(|ui| {
            ui.set_width(content_w);
            ui.spacing_mut().item_spacing = Vec2::splat(4.0);
            home_rail_hairline_divider(ui, t);
        });
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.set_width(content_w);
            ui.set_height(HEADER_ROW_HEIGHT);
            ui.spacing_mut().item_spacing.x = 0.0;
            if edge == SidebarEdge::Right {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    draw_home_profile_button_for_edge(
                        app,
                        ui,
                        edge,
                        SidebarEdgeSize::ToolbarCompact,
                        t,
                    );
                });
            } else {
                draw_home_profile_button_for_edge(
                    app,
                    ui,
                    edge,
                    SidebarEdgeSize::ToolbarCompact,
                    t,
                );
            }
        });
    };

    if rail_rect.height() < 300.0 {
        let vscroll_id = ui.make_persistent_id("papercraft_home_vheader_scroll");
        let pending_y = crate::scrollbar::take_pending_offset(ui.ctx(), vscroll_id);
        let mut area = egui::ScrollArea::vertical()
            .id_salt("papercraft_home_vheader_scroll")
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .max_height(rail_rect.height().max(48.0))
            .auto_shrink([false, false]);
        if let Some(y) = pending_y {
            area = area.vertical_scroll_offset(y).animated(false);
        }
        let scroll_out = area.show(ui, |ui| draw_contents(app, ui, true));
        if scroll_out.inner_rect.width() >= 16.0 {
            let rail_right = scroll_out.inner_rect.right();
            let rail_top = scroll_out.inner_rect.top() + 2.0;
            let rail_bottom = (scroll_out.inner_rect.bottom() - 2.0).max(rail_top);
            let bar_rail = Rect::from_min_max(
                pos2(rail_right - 8.0, rail_top),
                pos2(rail_right, rail_bottom),
            );
            crate::scrollbar::attach_vertical_simple(
                ui,
                &scroll_out,
                bar_rail,
                1.0,
                crate::scrollbar::ScrollBarVariant::HeaderSlim,
                t,
            );
        }
    } else {
        draw_contents(app, ui, false);
    }
}

fn draw_home_header(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    sidebar_collapsed: bool,
    t: &Tokens,
) -> Rect {
    let pos = app.session.prefs.toolbar_position;
    let horiz_frame = egui::Frame::new().fill(t.header_bg).inner_margin(Margin {
        left: 12,
        right: 0,
        top: 5,
        bottom: 5,
    });
    let vert_frame = egui::Frame::new().fill(t.header_bg).inner_margin(Margin {
        left: 0,
        right: 0,
        top: 8,
        bottom: 8,
    });

    match pos {
        papercraft_doc::ToolbarPosition::Top => {
            egui::Panel::top("papercraft_home_header")
                .show_separator_line(false)
                .frame(horiz_frame)
                .show(ui, |ui| {
                    draw_home_header_horizontal(app, ui, sidebar_collapsed, t);
                })
                .response
                .rect
        }
        papercraft_doc::ToolbarPosition::Bottom => {
            egui::Panel::bottom("papercraft_home_header_bottom")
                .show_separator_line(false)
                .frame(horiz_frame)
                .show(ui, |ui| {
                    draw_home_header_horizontal(app, ui, sidebar_collapsed, t);
                })
                .response
                .rect
        }
        papercraft_doc::ToolbarPosition::Left => {
            egui::Panel::left("papercraft_home_header_left")
                .resizable(false)
                .show_separator_line(false)
                .exact_size(VERTICAL_HOME_HEADER_WIDTH)
                .frame(vert_frame)
                .show(ui, |ui| {
                    draw_home_header_vertical(app, ui, SidebarEdge::Left, sidebar_collapsed, t);
                })
                .response
                .rect
        }
        papercraft_doc::ToolbarPosition::Right => {
            egui::Panel::right("papercraft_home_header_right")
                .resizable(false)
                .show_separator_line(false)
                .exact_size(VERTICAL_HOME_HEADER_WIDTH)
                .frame(vert_frame)
                .show(ui, |ui| {
                    draw_home_header_vertical(app, ui, SidebarEdge::Right, sidebar_collapsed, t);
                })
                .response
                .rect
        }
    }
}

fn draw_search_input_inner(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    t: &Tokens,
    focus_now: bool,
    flex_fill: bool,
) {
    let avail_w = ui.available_width();
    let search_w = if avail_w.is_finite() {
        if flex_fill {
            avail_w.max(120.0)
        } else {
            avail_w.clamp(120.0, SEARCH_INPUT_WIDTH)
        }
    } else {
        SEARCH_INPUT_WIDTH
    };
    let (box_rect, box_resp) =
        ui.allocate_exact_size(Vec2::new(search_w, HEADER_ROW_HEIGHT), Sense::hover());

    let edit_id = egui::Id::unique("papercraft_home_search_input");
    let has_focus = focus_now || ui.ctx().memory(|m| m.has_focus(edit_id));
    let focus_t = crate::motion::hover_factor(ui.ctx(), edit_id.with("focus_t"), has_focus);
    let hover_t = crate::motion::hover_factor(
        ui.ctx(),
        edit_id.with("hov_t"),
        box_resp.hovered() && !has_focus,
    );
    let rest_stroke = crate::motion::lerp_color(
        crate::theme::header_hairline(t),
        t.header_fg_muted.gamma_multiply(0.55),
        hover_t,
    );
    let focus_stroke = t.accent;
    let stroke = Stroke::new(
        crate::motion::lerp_f32(1.0, 1.5, focus_t),
        crate::motion::lerp_color(rest_stroke, focus_stroke, focus_t),
    );

    let hover_fill = crate::motion::lerp_color(t.field_bg, t.accent_soft, 0.24);
    let fill = crate::motion::lerp_color(t.field_bg, hover_fill, hover_t);
    let p = ui.painter();
    p.rect_filled(
        box_rect,
        CornerRadius::same(crate::form_input::FORM_INPUT_RADIUS),
        fill,
    );
    p.rect_stroke(
        box_rect,
        CornerRadius::same(crate::form_input::FORM_INPUT_RADIUS),
        stroke,
        StrokeKind::Inside,
    );

    let inner_rect = box_rect.shrink2(Vec2::new(11.0, 2.0));
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(inner_rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    child.spacing_mut().item_spacing.x = 7.0;

    let search_icon_dim = 16.0_f32;
    let icon_fg = if has_focus {
        t.accent_icon_fg()
    } else {
        t.icon_fg_muted
    };
    let (icon_rect, _) = child.allocate_exact_size(Vec2::splat(search_icon_dim), Sense::hover());
    paint_icon(child.painter(), icon_rect, Icon::Search, icon_fg);

    let clear_slot_w = 18.0_f32;
    let text_w = (inner_rect.width() - search_icon_dim - clear_slot_w - 14.0).max(60.0);
    let search_resp = child.add(
        egui::TextEdit::singleline(&mut app.view.library_search)
            .id(edit_id)
            .desired_width(text_w)
            .min_size(Vec2::new(text_w, inner_rect.height().max(0.0)))
            .font(egui::FontId::proportional(
                crate::form_input::FORM_INPUT_FONT_SIZE,
            ))
            .frame(egui::Frame::NONE)
            .margin(egui::Margin::ZERO)
            .align(egui::Align2::LEFT_CENTER)
            .hint_text(if app.view.library_show_trash {
                "Search Trash..."
            } else {
                "Search notebooks..."
            }),
    );
    if focus_now {
        search_resp.request_focus();
    }
    crate::record_text_edit_snapshot_with_hit_rect(
        child.ctx(),
        &search_resp,
        box_rect,
        &app.view.library_search,
        false,
        false,
    );

    if !app.view.library_search.is_empty() {
        let (clear_rect, clear_resp) =
            child.allocate_exact_size(Vec2::splat(clear_slot_w), Sense::click());
        let clear_hover_t = crate::motion::hover_factor(
            child.ctx(),
            clear_resp.id.with("hov"),
            clear_resp.hovered(),
        );
        let clear_color = crate::motion::lerp_color(t.text_muted, t.text, clear_hover_t);
        paint_icon(child.painter(), clear_rect, Icon::Close, clear_color);
        if clear_resp
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text("Clear search filter")
            .clicked()
        {
            app.view.library_search.clear();
            crate::mark_text_edit_programmatically_mutated(child.ctx());
        }
    }
}

struct SectionHeaderInfo<'a> {
    scope: &'a LibraryScope,
    tree: &'a [FolderNode],
    subfolder_count: usize,
    shown_count: usize,
    searching: bool,
}

fn scope_matches_notebook(doc: &Document, scope: &LibraryScope, searching: bool) -> bool {
    match scope {
        LibraryScope::All => searching || doc.folder_path.is_empty(),
        LibraryScope::Favorites => doc.favorite,
        LibraryScope::Unfiled => doc.folder_path.is_empty(),
        LibraryScope::Trash => false,
        LibraryScope::Folder(path) => {
            if searching {
                path_within(&doc.folder_path, path)
            } else {
                doc.folder_path.eq_ignore_ascii_case(path)
            }
        }
        LibraryScope::Tag(tag) => doc.tags.iter().any(|t| t.eq_ignore_ascii_case(tag)),
    }
}

fn notebook_matches_search_query(doc: &Document, query: &str) -> bool {
    doc.title.to_ascii_lowercase().contains(query)
        || doc
            .cover
            .display_label()
            .to_ascii_lowercase()
            .contains(query)
        || doc
            .paper_template
            .label()
            .to_ascii_lowercase()
            .contains(query)
        || doc.paper_color.label().to_ascii_lowercase().contains(query)
        || doc.folder_path.to_ascii_lowercase().contains(query)
        || display_folder_path(&doc.folder_path)
            .to_ascii_lowercase()
            .contains(query)
        || doc
            .tags
            .iter()
            .any(|t| t.to_ascii_lowercase().contains(query))
}

fn matching_notebook_indices(app: &PaperCraftApp) -> Vec<usize> {
    let query = app.view.library_search.trim().to_ascii_lowercase();
    let searching = !query.is_empty();
    let scope = current_scope(app);

    let mut matched: Vec<usize> = app
        .session
        .notebooks
        .iter()
        .enumerate()
        .filter(|(_, doc)| {
            scope_matches_notebook(doc, &scope, searching)
                && (!searching || notebook_matches_search_query(doc, &query))
        })
        .map(|(idx, _)| idx)
        .collect();

    let sort_by = app.session.prefs.library_sort_by;
    let asc = app.session.prefs.library_sort_ascending;
    let notebooks = &app.session.notebooks;
    matched.sort_by(|&a, &b| {
        compare_notebook_sort_order(&notebooks[a], &notebooks[b], a, b, sort_by, asc)
    });
    matched
}

fn notebook_content_type_rank(doc: &Document) -> u8 {
    u8::from(
        !doc.pdf_documents.is_empty()
            || doc.pdf_backdrop.is_some()
            || doc.pages.iter().any(|page| page.pdf_backdrop.is_some()),
    )
}

/// Compare two notebooks deterministically for library sorting so instances with
/// different slot orders (e.g. disk mtime vs. server pull order) render the same sequence.
fn compare_notebook_sort_order(
    da: &papercraft_doc::Document,
    db: &papercraft_doc::Document,
    a_idx: usize,
    b_idx: usize,
    sort_by: LibrarySortBy,
    asc: bool,
) -> std::cmp::Ordering {
    let apply_dir = |ord: std::cmp::Ordering| if asc { ord } else { ord.reverse() };
    db.favorite
        .cmp(&da.favorite)
        .then_with(|| {
            let primary = match sort_by {
                LibrarySortBy::ModifiedDate => da.updated_at_ms.cmp(&db.updated_at_ms),
                LibrarySortBy::Type => {
                    notebook_content_type_rank(da).cmp(&notebook_content_type_rank(db))
                }
                LibrarySortBy::Name => da
                    .title
                    .to_ascii_lowercase()
                    .cmp(&db.title.to_ascii_lowercase()),
            };
            apply_dir(primary)
        })
        .then_with(|| match sort_by {
            LibrarySortBy::ModifiedDate => apply_dir(da.created_at_ms.cmp(&db.created_at_ms)),
            LibrarySortBy::Type => apply_dir(da.created_at_ms.cmp(&db.created_at_ms))
                .then_with(|| apply_dir(da.updated_at_ms.cmp(&db.updated_at_ms))),
            LibrarySortBy::Name => da
                .title
                .cmp(&db.title)
                .then_with(|| db.updated_at_ms.cmp(&da.updated_at_ms))
                .then_with(|| db.created_at_ms.cmp(&da.created_at_ms)),
        })
        .then_with(|| {
            da.title
                .to_ascii_lowercase()
                .cmp(&db.title.to_ascii_lowercase())
        })
        .then_with(|| da.title.cmp(&db.title))
        .then_with(|| da.id.cmp(&db.id))
        .then_with(|| a_idx.cmp(&b_idx))
}

fn matching_trash_indices(app: &PaperCraftApp) -> Vec<usize> {
    let query = app.view.library_search.trim().to_ascii_lowercase();
    let searching = !query.is_empty();
    let mut matched: Vec<usize> = app
        .session
        .trashed_notebooks
        .iter()
        .enumerate()
        .filter(|(_, entry)| !searching || notebook_matches_search_query(&entry.doc, &query))
        .map(|(idx, _)| idx)
        .collect();

    let sort_by = app.session.prefs.library_sort_by;
    let asc = app.session.prefs.library_sort_ascending;
    let apply_dir = |ord: std::cmp::Ordering| if asc { ord } else { ord.reverse() };
    let trashed = &app.session.trashed_notebooks;
    matched.sort_by(|&a, &b| {
        let ea = &trashed[a];
        let eb = &trashed[b];
        let primary = match sort_by {
            LibrarySortBy::ModifiedDate => apply_dir(ea.deleted_at_ms.cmp(&eb.deleted_at_ms))
                .then_with(|| apply_dir(ea.doc.updated_at_ms.cmp(&eb.doc.updated_at_ms)))
                .then_with(|| apply_dir(ea.doc.created_at_ms.cmp(&eb.doc.created_at_ms))),
            LibrarySortBy::Type => apply_dir(
                notebook_content_type_rank(&ea.doc).cmp(&notebook_content_type_rank(&eb.doc)),
            )
            .then_with(|| apply_dir(ea.deleted_at_ms.cmp(&eb.deleted_at_ms))),
            LibrarySortBy::Name => apply_dir(
                ea.doc
                    .title
                    .to_ascii_lowercase()
                    .cmp(&eb.doc.title.to_ascii_lowercase()),
            )
            .then_with(|| ea.doc.title.cmp(&eb.doc.title))
            .then_with(|| eb.deleted_at_ms.cmp(&ea.deleted_at_ms)),
        };
        primary
            .then_with(|| ea.doc.title.cmp(&eb.doc.title))
            .then_with(|| ea.doc.id.cmp(&eb.doc.id))
            .then_with(|| a.cmp(&b))
    });
    matched
}

fn scope_badge_text(app: &PaperCraftApp, info: &SectionHeaderInfo<'_>) -> String {
    if info.searching {
        return format!("{} matching", info.shown_count);
    }
    match info.scope {
        LibraryScope::All => plural(app.session.notebooks.len(), "notebook", "notebooks"),
        LibraryScope::Favorites => plural(info.shown_count, "favorite", "favorites"),
        LibraryScope::Unfiled => plural(info.shown_count, "unfiled", "unfiled"),
        LibraryScope::Trash => plural(app.session.trashed_notebooks.len(), "in trash", "in trash"),
        LibraryScope::Tag(_) => plural(info.shown_count, "notebook", "notebooks"),
        LibraryScope::Folder(path) => {
            if info.subfolder_count == 0 {
                plural(info.shown_count, "notebook", "notebooks")
            } else if let Some(node) = info
                .tree
                .iter()
                .find(|node| node.path.eq_ignore_ascii_case(path))
            {
                node.summary()
            } else {
                plural(info.shown_count, "notebook", "notebooks")
            }
        }
    }
}

#[derive(Default)]
struct SectionHeaderClicks {
    actions: Vec<LibraryAction>,
    create_notebook: bool,
    import_pdf: bool,
}

fn draw_add_to_library_button(
    ui: &mut egui::Ui,
    can_create: bool,
    t: &Tokens,
    clicks: &mut SectionHeaderClicks,
) {
    let tip = if can_create {
        "Create a notebook or import PDF files"
    } else {
        "Maximum number of notebooks reached"
    };
    let btn_id = ui.make_persistent_id("home_header_add_btn");
    let response = crate::icons::accent_rect_button_rejectable(
        ui,
        Icon::Plus,
        Some("New"),
        can_create,
        crate::icons::RejectClickOptions {
            allow_reject_click: true,
            explicit_id: Some(btn_id),
        },
        t,
    )
    .on_hover_text(tip);

    if can_create {
        egui::Popup::menu(&response).width(188.0).show(|ui| {
            if menu_item(ui, Icon::Notebook, "Create Notebook", true, false, t).clicked() {
                clicks.create_notebook = true;
                ui.close();
            }
            if menu_item(ui, Icon::AddPage, "Import PDF", true, false, t)
                .on_hover_text("Select one or more PDF files to import as notebooks")
                .clicked()
            {
                clicks.import_pdf = true;
                ui.close();
            }
        });
    } else if response.clicked() {
        crate::motion::trigger_reject_shake(ui.ctx(), btn_id);
    }
}

#[derive(Clone, Copy)]
struct SectionTitleLayout {
    max_group_w: f32,
    allow_badge_wrap: bool,
}

fn section_header_icon(scope: &LibraryScope) -> Icon {
    match scope {
        LibraryScope::Folder(_) => Icon::FolderSidebarOpen,
        _ => scope.icon(),
    }
}

fn draw_section_header_title(
    ui: &mut egui::Ui,
    scope: &LibraryScope,
    badge_text: &str,
    folder_color: Option<papercraft_color::Color>,
    title_layout: SectionTitleLayout,
    t: &Tokens,
) {
    let vis = folder_visual_colors(folder_color, t);
    let row_h = UTILITY_BAR_ROW_HEIGHT;
    let (icon_box, _) = ui.allocate_exact_size(Vec2::splat(row_h), Sense::hover());
    ui.painter()
        .rect_filled(icon_box, CornerRadius::same(8), vis.soft_fill);
    let icon = section_header_icon(scope);
    let icon_rect = icon_box.shrink(7.0);
    let icon_rect = if icon == Icon::FolderSidebarOpen {
        Rect::from_center_size(
            icon_rect.center(),
            Vec2::new(
                icon_rect.width(),
                icon_rect.width() * FOLDER_NAV_ICON_ASPECT,
            ),
        )
    } else {
        icon_rect
    };
    paint_icon(ui.painter(), icon_rect, icon, vis.icon);

    let badge_galley = egui::WidgetText::from(
        RichText::new(badge_text)
            .size(11.5)
            .color(vis.selected_text),
    )
    .into_galley(
        ui,
        Some(egui::TextWrapMode::Extend),
        f32::INFINITY,
        egui::TextStyle::Body,
    );
    let badge_w = (badge_galley.size().x + 18.0).ceil();

    let spacing_x = ui.spacing().item_spacing.x;
    let safe_group_w = if title_layout.max_group_w.is_finite() {
        title_layout.max_group_w
    } else {
        0.0
    };
    let single_line_title_w = (safe_group_w - row_h - badge_w - spacing_x * 2.0).max(56.0);
    let title_max_w = if title_layout.allow_badge_wrap {
        let natural_w = egui::WidgetText::from(
            RichText::new(scope.title())
                .size(20.0)
                .strong()
                .color(t.text),
        )
        .into_galley(
            ui,
            Some(egui::TextWrapMode::Extend),
            f32::INFINITY,
            egui::TextStyle::Body,
        )
        .size()
        .x
        .ceil();
        if row_h + spacing_x + natural_w + spacing_x + badge_w <= safe_group_w {
            single_line_title_w
        } else {
            (safe_group_w - row_h - spacing_x).max(56.0)
        }
    } else {
        single_line_title_w
    };
    let title_galley = egui::WidgetText::from(
        RichText::new(scope.title())
            .size(20.0)
            .strong()
            .color(t.text),
    )
    .into_galley(
        ui,
        Some(egui::TextWrapMode::Truncate),
        title_max_w,
        egui::TextStyle::Body,
    );
    let title_w = title_galley.size().x.min(title_max_w).ceil();
    let (title_rect, _) = ui.allocate_exact_size(Vec2::new(title_w, row_h), Sense::hover());
    if ui.is_rect_visible(title_rect) {
        let title_pos = pos2(
            title_rect.min.x,
            (title_rect.center().y - title_galley.size().y * 0.5).round(),
        );
        ui.painter().galley(title_pos, title_galley, t.text);
    }

    let (badge_slot, _) = ui.allocate_exact_size(Vec2::new(badge_w, row_h), Sense::hover());
    if ui.is_rect_visible(badge_slot) {
        let pill_rect = Rect::from_center_size(badge_slot.center(), Vec2::new(badge_w, 22.0));
        ui.painter()
            .rect_filled(pill_rect, CornerRadius::same(11), vis.soft_fill);
        let text_pos = pos2(
            (pill_rect.center().x - badge_galley.size().x * 0.5).round(),
            (pill_rect.center().y - badge_galley.size().y * 0.5).round(),
        );
        ui.painter()
            .galley(text_pos, badge_galley, vis.selected_text);
    }
}

fn apply_section_header_clicks(app: &mut PaperCraftApp, clicks: SectionHeaderClicks) {
    if clicks.create_notebook {
        modal::open(app, ActiveModal::NewNotebook);
    } else if clicks.import_pdf {
        app.trigger_import_pdf_dialog(crate::PdfImportTarget::NewNotebook);
    }
    for action in clicks.actions {
        apply_library_action(app, action);
    }
}

fn draw_library_section_header(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    info: &SectionHeaderInfo<'_>,
    unified_controls: bool,
    include_add_button: bool,
    show_notice: bool,
    t: &Tokens,
) {
    let mut clicks = SectionHeaderClicks::default();
    let breadcrumb_popup_w = clamped_home_popup_width(app, ui.ctx(), 236.0, false);
    draw_scope_breadcrumb(
        ui,
        BreadcrumbContext {
            scope: info.scope,
            tree: info.tree,
            touch_ergonomics: app.view.touch_ergonomics_active,
            popup_max_width: breadcrumb_popup_w,
        },
        t,
        &mut clicks.actions,
    );
    ui.add_space(4.0);
    let scope_color = match info.scope {
        LibraryScope::Folder(path) => app.session.prefs.folder_color(path),
        LibraryScope::Tag(tag) => app.session.prefs.tag_color(tag),
        _ => None,
    };

    let badge_text = scope_badge_text(app, info);
    let show_add_button = include_add_button && !matches!(info.scope, LibraryScope::Trash);
    let can_create = app.session.notebooks.len() < papercraft_engine::MAX_NOTEBOOKS;
    let avail_w = ui.available_width();
    let wide_row = avail_w >= 480.0;

    if unified_controls {
        let reserved_right_w = if show_add_button {
            UNIFIED_RIGHT_CONTROLS_W
        } else {
            UNIFIED_VIEW_CONTROLS_W
        };
        let max_group_w = (avail_w - reserved_right_w - 16.0).max(160.0);
        ui.horizontal(|ui| {
            ui.set_height(UTILITY_BAR_ROW_HEIGHT);
            ui.spacing_mut().item_spacing = Vec2::new(8.0, 4.0);
            draw_section_header_title(
                ui,
                info.scope,
                &badge_text,
                scope_color,
                SectionTitleLayout {
                    max_group_w,
                    allow_badge_wrap: false,
                },
                t,
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if show_add_button {
                    draw_add_to_library_button(ui, can_create, t, &mut clicks);
                }
                draw_library_view_controls_rtl(app, ui, false, t);
            });
        });
    } else if wide_row || !show_add_button {
        let max_group_w = if show_add_button {
            (avail_w - 132.0).max(160.0)
        } else {
            avail_w
        };
        ui.horizontal(|ui| {
            ui.set_height(UTILITY_BAR_ROW_HEIGHT);
            ui.spacing_mut().item_spacing = Vec2::new(8.0, 4.0);
            draw_section_header_title(
                ui,
                info.scope,
                &badge_text,
                scope_color,
                SectionTitleLayout {
                    max_group_w,
                    allow_badge_wrap: !show_add_button,
                },
                t,
            );
            if show_add_button {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    draw_add_to_library_button(ui, can_create, t, &mut clicks);
                });
            }
        });
    } else {
        crate::theme::studio_wrapped_row(ui, Vec2::new(8.0, 4.0), UTILITY_BAR_ROW_HEIGHT, |ui| {
            draw_section_header_title(
                ui,
                info.scope,
                &badge_text,
                scope_color,
                SectionTitleLayout {
                    max_group_w: avail_w,
                    allow_badge_wrap: true,
                },
                t,
            );
        });
        ui.add_space(6.0);
        crate::theme::studio_wrapped_row(ui, Vec2::new(6.0, 4.0), UTILITY_BAR_ROW_HEIGHT, |ui| {
            draw_add_to_library_button(ui, can_create, t, &mut clicks);
        });
    }

    if show_notice && let Some(description) = info.scope.description() {
        ui.add_space(6.0);
        ui.add(egui::Label::new(RichText::new(description).size(12.0).color(t.text_muted)).wrap());
    }

    apply_section_header_clicks(app, clicks);
}

fn draw_library_utility_bar(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    show_add_button: bool,
    searching: bool,
    t: &Tokens,
) {
    let avail_w = ui.available_width();
    let has_left = show_add_button || searching;
    let compact_controls = avail_w < 380.0;
    let can_create = app.session.notebooks.len() < papercraft_engine::MAX_NOTEBOOKS;
    let mut clicks = SectionHeaderClicks::default();
    let draw_left =
        |app: &mut PaperCraftApp, ui: &mut egui::Ui, clicks: &mut SectionHeaderClicks| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if show_add_button {
                draw_add_to_library_button(ui, can_create, t, clicks);
            }
            if searching {
                let query = app.view.library_search.trim();
                let short_query = if avail_w < 440.0 && query.chars().count() > 12 {
                    format!("{}…", query.chars().take(12).collect::<String>())
                } else {
                    query.to_string()
                };
                if compact_icon_button(
                    ui,
                    Icon::Close,
                    Some(&format!("Clear \"{short_query}\"")),
                    false,
                    true,
                    t,
                )
                .on_hover_text("Clear search text")
                .clicked()
                {
                    app.view.library_search.clear();
                    crate::mark_text_edit_programmatically_mutated(ui.ctx());
                }
            }
        };

    let est_left_w = if show_add_button { 90.0 } else { 0.0 } + if searching { 132.0 } else { 0.0 };
    let est_right_w = if compact_controls { 162.0 } else { 186.0 };
    let single_row_fits = if has_left {
        avail_w >= est_left_w + est_right_w + 16.0
    } else {
        avail_w >= est_right_w
    };
    if single_row_fits {
        ui.horizontal(|ui| {
            ui.set_height(UTILITY_BAR_ROW_HEIGHT);
            if has_left {
                draw_left(app, ui, &mut clicks);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                draw_library_view_controls_rtl(app, ui, compact_controls, t);
            });
        });
    } else {
        if has_left {
            crate::theme::studio_wrapped_row(
                ui,
                Vec2::new(6.0, 4.0),
                UTILITY_BAR_ROW_HEIGHT,
                |ui| {
                    draw_left(app, ui, &mut clicks);
                },
            );
            ui.add_space(6.0);
        }
        crate::theme::studio_wrapped_row(ui, Vec2::new(6.0, 4.0), UTILITY_BAR_ROW_HEIGHT, |ui| {
            draw_library_view_controls_ltr(app, ui, compact_controls, t);
        });
    }
    apply_section_header_clicks(app, clicks);
}

const UTILITY_CONTROL_RADIUS: u8 = 8;

fn paint_ghost_utility_chrome(
    ui: &egui::Ui,
    rect: Rect,
    response: &egui::Response,
    t: &Tokens,
) -> (f32, f32) {
    let hover_t =
        crate::motion::hover_factor(ui.ctx(), response.id.with("hov"), response.hovered());
    let press_t = crate::motion::press_factor(
        ui.ctx(),
        response.id.with("prs"),
        response.is_pointer_button_down_on(),
    );
    let hover_fill = t.border.gamma_multiply(if t.is_dark { 0.28 } else { 0.36 });
    let mut fill = crate::motion::lerp_color(Color32::TRANSPARENT, hover_fill, hover_t);
    if press_t > 0.001 {
        fill = crate::motion::lerp_color(fill, t.text.gamma_multiply(0.10), press_t);
    }
    if fill != Color32::TRANSPARENT {
        crate::squircle::paint_squircle(
            ui.painter(),
            rect,
            f32::from(UTILITY_CONTROL_RADIUS),
            fill,
            Stroke::NONE,
        );
    }
    if response.has_focus() {
        crate::squircle::paint_squircle_stroke(
            ui.painter(),
            rect.expand(1.5),
            f32::from(UTILITY_CONTROL_RADIUS.saturating_add(1)),
            Stroke::new(2.0, t.focus_ring_color()),
        );
    }
    (hover_t, press_t)
}

fn draw_library_view_toggle(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    let view_mode = app.session.prefs.library_view_mode;
    let (icon, tooltip) = match view_mode {
        LibraryViewMode::Grid => (Icon::GridView, "Switch to list view"),
        LibraryViewMode::List => (Icon::ListView, "Switch to grid view"),
    };
    let btn_id = ui.make_persistent_id("home_view_mode_toggle");
    let (_, rect) = ui.allocate_space(Vec2::splat(UTILITY_BAR_ROW_HEIGHT));
    let response = ui
        .interact(rect, btn_id, Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tooltip);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tooltip));
    if ui.is_rect_visible(rect) {
        let (hover_t, press_t) = paint_ghost_utility_chrome(ui, rect, &response, t);
        let icon_color =
            crate::motion::lerp_color(t.icon_fg_muted, t.icon_fg, hover_t.max(press_t));
        let icon_rect = Rect::from_center_size(rect.center(), Vec2::splat(18.0));
        paint_icon(ui.painter(), icon_rect, icon, icon_color);
    }
    if response.clicked() {
        let next = match view_mode {
            LibraryViewMode::Grid => "list",
            LibraryViewMode::List => "grid",
        };
        let _ = app
            .session
            .execute("library.setViewPrefs", &json!({ "view_mode": next }));
    }
}

fn draw_library_sort_combo(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    compact_width: bool,
    t: &Tokens,
) {
    let sort_by = app.session.prefs.library_sort_by;
    let mut selected_sort = sort_by;
    let label_pad_left = 10.0;
    let label_chevron_gap = 2.0; // chevron-down.svg has ~4px built-in side padding at 16px
    let chevron_size = 16.0;
    let chevron_pad_right = 6.0;
    let label_galley = ui.painter().layout_no_wrap(
        sort_by.label().to_string(),
        crate::theme::ui_button_font(13.0),
        t.icon_fg_muted,
    );
    let label_w = if label_galley.size().x.is_finite() {
        label_galley.size().x.max(0.0)
    } else {
        0.0
    };
    let natural_w =
        (label_pad_left + label_w + label_chevron_gap + chevron_size + chevron_pad_right).ceil();
    let combo_w = if compact_width {
        natural_w.min(ui.available_width().max(64.0))
    } else {
        natural_w
    };
    let menu_w = if compact_width {
        combo_w.max(120.0)
    } else {
        combo_w.max(136.0)
    };
    let btn_id = ui.make_persistent_id("home_sort_by_combo");
    let (_, rect) = ui.allocate_space(Vec2::new(combo_w, UTILITY_BAR_ROW_HEIGHT));
    let sort_tooltip = if app.view.library_show_trash {
        "Choose how notebooks in Trash are sorted"
    } else {
        "Choose how notebooks are sorted (favorites always appear first)"
    };
    let response = ui
        .interact(rect, btn_id, Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(sort_tooltip);
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::Role::ComboBox,
            true,
            format!("Sort by {}", sort_by.label()),
        )
    });
    let popup_open = egui::Popup::is_id_open(ui.ctx(), btn_id);
    if ui.is_rect_visible(rect) {
        let (hover_t, _) = paint_ghost_utility_chrome(ui, rect, &response, t);
        let open_t = crate::motion::hover_factor(ui.ctx(), btn_id.with("open"), popup_open);
        let fg_color = crate::motion::lerp_color(t.icon_fg_muted, t.icon_fg, hover_t.max(open_t));
        let text_pos = pos2(
            rect.left() + label_pad_left,
            rect.center().y - label_galley.size().y * 0.5,
        );
        ui.painter()
            .galley_with_override_text_color(text_pos, label_galley, fg_color);
        let chevron_rect = Rect::from_center_size(
            pos2(
                rect.right() - chevron_pad_right - chevron_size * 0.5,
                rect.center().y,
            ),
            Vec2::splat(chevron_size),
        );
        paint_icon(ui.painter(), chevron_rect, Icon::ChevronDown, fg_color);
    }
    let menu_margin: i8 = 5;
    let menu_outer_r: u8 = 12;
    let menu_row_r: u8 = menu_outer_r.saturating_sub(menu_margin as u8);
    let menu_inner_w = (menu_w - f32::from(menu_margin) * 2.0).max(80.0);
    let menu_frame = egui::Frame::NONE
        .fill(t.field_bg)
        .stroke(Stroke::new(1.0, t.surface_rim()))
        .corner_radius(CornerRadius::same(menu_outer_r))
        .inner_margin(Margin::same(menu_margin))
        .shadow(t.popover_shadow());
    egui::Popup::menu(&response)
        .gap(4.0)
        .frame(menu_frame)
        .width(menu_w)
        .show(|ui| {
            ui.set_min_width(menu_inner_w);
            ui.set_max_width(menu_inner_w);
            ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
            for &opt in LibrarySortBy::ALL {
                let is_selected = opt == sort_by;
                let (row_rect, row_resp) =
                    ui.allocate_exact_size(Vec2::new(menu_inner_w, 34.0), Sense::click());
                let row_resp = row_resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                if ui.is_rect_visible(row_rect) {
                    let hov_t = crate::motion::hover_factor(
                        ui.ctx(),
                        row_resp.id.with("hov"),
                        row_resp.hovered(),
                    );
                    let sel_t = crate::motion::select_factor(
                        ui.ctx(),
                        row_resp.id.with("sel"),
                        is_selected,
                    );
                    let hov_fill = crate::motion::lerp_color(
                        Color32::TRANSPARENT,
                        t.border.gamma_multiply(0.35),
                        hov_t,
                    );
                    let row_fill = crate::motion::lerp_color(hov_fill, t.accent_soft, sel_t);
                    if row_fill.a() > 0 {
                        ui.painter().rect_filled(
                            row_rect,
                            CornerRadius::same(menu_row_r),
                            row_fill,
                        );
                    }
                    let text_color = crate::motion::lerp_color(t.text, t.accent, sel_t);
                    let galley = ui.painter().layout_no_wrap(
                        opt.label().to_string(),
                        egui::FontId::proportional(13.0),
                        text_color,
                    );
                    ui.painter().galley(
                        pos2(
                            row_rect.left() + 8.0,
                            row_rect.center().y - galley.size().y * 0.5,
                        ),
                        galley,
                        text_color,
                    );
                    if sel_t > 0.02 {
                        let check_rect = Rect::from_center_size(
                            pos2(row_rect.right() - 14.0, row_rect.center().y),
                            Vec2::splat(14.0),
                        );
                        paint_icon(
                            ui.painter(),
                            check_rect,
                            Icon::Check,
                            t.accent_icon_fg().gamma_multiply(sel_t),
                        );
                    }
                }
                if row_resp.clicked() {
                    selected_sort = opt;
                    ui.close();
                }
            }
        });
    if selected_sort != sort_by {
        let default_asc = matches!(selected_sort, LibrarySortBy::Type | LibrarySortBy::Name);
        let _ = app.session.execute(
            "library.setViewPrefs",
            &json!({ "sort_by": selected_sort, "sort_ascending": default_asc }),
        );
    }
}

fn draw_library_view_controls_rtl(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    compact_controls: bool,
    t: &Tokens,
) {
    ui.spacing_mut().item_spacing.x = 8.0;
    draw_library_view_toggle(app, ui, t);
    draw_library_sort_combo(app, ui, compact_controls, t);
}

fn draw_library_view_controls_ltr(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    compact_controls: bool,
    t: &Tokens,
) {
    ui.spacing_mut().item_spacing = Vec2::new(8.0, 4.0);
    draw_library_sort_combo(app, ui, compact_controls, t);
    draw_library_view_toggle(app, ui, t);
}

fn draw_notebook_list(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    slots: &[GridSlot],
    folder_tree: &[FolderNode],
    list_w: f32,
    t: &Tokens,
) -> (Vec<Rect>, Option<Rect>, Rect) {
    let mut rects = Vec::new();
    let mut create_rect = None;
    for &slot in slots {
        match slot {
            GridSlot::Notebook(idx) => {
                rects.push(draw_notebook_list_row(app, ui, idx, list_w, folder_tree, t));
            }
            GridSlot::CreateNew => {
                create_rect = Some(draw_create_notebook_list_row(app, ui, list_w, t));
            }
            GridSlot::Trash(idx) => {
                rects.push(draw_trash_list_row(app, ui, idx, list_w, t));
            }
        }
        ui.add_space(8.0);
    }
    (rects, create_rect, Rect::NOTHING)
}

#[derive(Default)]
struct CardInteraction {
    open: bool,
    rename: bool,
    settings: bool,
    export: bool,
    favorite: bool,
    deferred: Vec<LibraryAction>,
}

struct NotebookMenuCtx<'a> {
    idx: usize,
    read_only: bool,
    doc: &'a Document,
    folder_tree: &'a [FolderNode],
}

fn draw_notebook_context_menu(
    ui: &mut egui::Ui,
    menu_ctx: NotebookMenuCtx<'_>,
    t: &Tokens,
    out: &mut CardInteraction,
) {
    if menu_item(ui, Icon::Notebook, "Open Notebook", true, false, t).clicked() {
        out.open = true;
        ui.close();
    }
    if menu_item(ui, Icon::Edit, "Rename...", !menu_ctx.read_only, false, t).clicked() {
        out.rename = true;
        ui.close();
    }
    if menu_item(ui, Icon::Settings, "Notebook Settings...", true, false, t).clicked() {
        out.settings = true;
        ui.close();
    }
    if menu_item(ui, Icon::Export, "Export Notebook...", true, false, t).clicked() {
        out.export = true;
        ui.close();
    }
    let fav_label = if menu_ctx.doc.favorite {
        "Remove Favorite"
    } else {
        "Mark Favorite"
    };
    if menu_item(ui, Icon::Star, fav_label, true, false, t).clicked() {
        out.favorite = true;
        ui.close();
    }
    ui.add_space(4.0);
    move_to_folder_menu_contents(
        ui,
        menu_ctx.idx,
        &menu_ctx.doc.folder_path,
        menu_ctx.folder_tree,
        t,
        &mut out.deferred,
    );
    ui.add_space(4.0);
    if menu_item(ui, Icon::Trash, "Move to Trash...", true, true, t).clicked() {
        out.deferred
            .push(LibraryAction::TrashNotebook(menu_ctx.idx));
        ui.close();
    }
}

fn apply_notebook_card_interaction(
    app: &mut PaperCraftApp,
    idx: usize,
    doc: &Document,
    action: CardInteraction,
) {
    if action.favorite {
        let _ = app.session.execute(
            "notebook.setMetadata",
            &json!({ "index": idx, "favorite": !doc.favorite }),
        );
    } else if action.rename {
        crate::folder_modals::open_rename_notebook(app, idx);
    } else if action.settings {
        if app
            .session
            .execute("notebook.select", &json!({ "index": idx }))
            .is_ok()
        {
            crate::sync_view_to_active_notebook(app);
            modal::open(app, ActiveModal::NotebookSettings);
        }
    } else if action.export {
        if app
            .session
            .execute("notebook.select", &json!({ "index": idx }))
            .is_ok()
        {
            crate::sync_view_to_active_notebook(app);
            app.view.export_target_pages = None;
            app.view.export_print_mode = false;
            app.view.export_format = crate::FileDialogKind::Pcraft;
            modal::open(app, ActiveModal::Export);
        }
    } else if action.open {
        crate::open_notebook_in_editor(app, idx);
    }
    for deferred in action.deferred {
        apply_library_action(app, deferred);
    }
}

#[cfg(test)]
const NOTEBOOK_SYNC_BADGE_SIZE: f32 = 22.0;
pub(crate) const INLINE_NOTEBOOK_SYNC_BADGE_SIZE: f32 = 20.0;
pub(crate) const INLINE_SYNC_DOT_SIZE: f32 = 7.0;

pub(crate) fn inline_title_optical_center_y(galley: &egui::Galley, title_top: f32) -> f32 {
    if let Some(first_row) = galley.rows.first()
        && let Some(first_glyph) =
            first_row.row.glyphs.iter().find(|g| {
                !g.chr.is_whitespace() && g.pos.y.is_finite() && g.font_ascent.is_finite()
            })
    {
        let baseline_y = title_top + first_row.pos.y + first_glyph.pos.y;
        // Center on cap-height/x-height band above baseline rather than including blank descender room.
        baseline_y - first_glyph.font_ascent * 0.38
    } else {
        title_top + galley.size().y * 0.5
    }
}

#[cfg(test)]
pub(crate) fn paint_notebook_sync_icon_badge(
    painter: &egui::Painter,
    badge_rect: Rect,
    status: EntitySyncStatus,
    t: &Tokens,
) {
    let side_pts = badge_rect.width().min(badge_rect.height());
    let center = badge_rect.center();
    if !side_pts.is_finite() || side_pts <= 0.0 || !center.x.is_finite() || !center.y.is_finite() {
        return;
    }

    let ppp = crate::icons::sanitize_pixels_per_point(painter.pixels_per_point());
    let badge_side_px = (side_pts * ppp).round().max(4.0);
    let min_x_px = (center.x * ppp - badge_side_px * 0.5).round();
    let min_y_px = (center.y * ppp - badge_side_px * 0.5).round();
    let snapped_badge = Rect::from_min_size(
        pos2(min_x_px / ppp, min_y_px / ppp),
        Vec2::splat(badge_side_px / ppp),
    );

    let (_, fg, fill, border) = crate::account_modal::notebook_status_badge_style(status, t);
    let icon = crate::account_modal::notebook_status_sync_icon(status);
    let radius = ((badge_side_px / ppp) * 0.5).ceil().clamp(1.0, 255.0) as u8;
    painter.rect(
        snapped_badge,
        CornerRadius::same(radius),
        fill,
        Stroke::new(1.0, border),
        StrokeKind::Inside,
    );

    // Match physical pixel parity between badge diameter and inner icon size so padding
    // on top/bottom/left/right is exact across 100%, 125%, 150%, and 200% scaling.
    let badge_px_i = badge_side_px as i32;
    let ring_pad_px = (4.0 * ppp).round().max(2.0) as i32;
    let max_icon_px = (badge_px_i - ring_pad_px).max(4);
    let min_icon_px = (12.0 * ppp).round() as i32;
    let target_icon_px = (badge_side_px * 0.78).round() as i32;
    let mut icon_px_i = target_icon_px.clamp(min_icon_px.min(max_icon_px), max_icon_px);
    if (badge_px_i - icon_px_i).rem_euclid(2) != 0 {
        if icon_px_i < max_icon_px {
            icon_px_i += 1;
        } else if icon_px_i > 1 {
            icon_px_i -= 1;
        }
    }
    let icon_size = icon_px_i.max(1) as f32 / ppp;
    let icon_rect = Rect::from_center_size(snapped_badge.center(), Vec2::splat(icon_size));
    paint_icon(painter, icon_rect, icon, fg);
}

/// Fixed-color sync dot rendered inline before folder and notebook titles, replacing the
/// bordered icon badge so the caption stays minimal while still signaling sync state.
pub(crate) fn paint_notebook_sync_dot(
    painter: &egui::Painter,
    badge_rect: Rect,
    status: EntitySyncStatus,
    t: &Tokens,
) {
    let (_, fg, _, _) = crate::account_modal::notebook_status_badge_style(status, t);
    let center = badge_rect.center();
    if !badge_rect.is_positive() || !center.x.is_finite() || !center.y.is_finite() {
        return;
    }
    painter.circle_filled(center, INLINE_SYNC_DOT_SIZE * 0.5, fg);
}

#[cfg(test)]
fn paint_notebook_sync_corner_badge(
    ui: &egui::Ui,
    well_rect: Rect,
    status: EntitySyncStatus,
    t: &Tokens,
) {
    if !ui.is_rect_visible(well_rect)
        || well_rect.width() < NOTEBOOK_SYNC_BADGE_SIZE
        || well_rect.height() < NOTEBOOK_SYNC_BADGE_SIZE
    {
        return;
    }
    let badge_rect = Rect::from_min_size(
        pos2(
            well_rect.right() - NOTEBOOK_SYNC_BADGE_SIZE - 7.0,
            well_rect.top() + 7.0,
        ),
        Vec2::splat(NOTEBOOK_SYNC_BADGE_SIZE),
    );
    paint_notebook_sync_icon_badge(ui.painter(), badge_rect, status, t);
}

fn draw_folders_section_heading(ui: &mut egui::Ui, t: &Tokens) {
    ui.label(RichText::new("Folders").size(15.0).strong().color(t.text));
}

fn draw_notebooks_section_heading(ui: &mut egui::Ui, t: &Tokens) {
    ui.label(RichText::new("Notebooks").size(15.0).strong().color(t.text));
}

#[cfg(test)]
fn draw_notebook_sync_pill(ui: &mut egui::Ui, status: EntitySyncStatus, t: &Tokens) {
    let (label, _, _, _) = crate::account_modal::notebook_status_badge_style(status, t);
    let (badge_rect, resp) =
        ui.allocate_exact_size(Vec2::splat(NOTEBOOK_SYNC_BADGE_SIZE), Sense::hover());
    if ui.is_rect_visible(badge_rect) {
        paint_notebook_sync_icon_badge(ui.painter(), badge_rect, status, t);
    }
    resp.on_hover_text(format!("Sync status: {label}"));
}

fn rect_hover_factor(ctx: &egui::Context, id: egui::Id) -> (bool, f32) {
    let was_hovered = ctx.data(|d| d.get_temp::<bool>(id).unwrap_or(false));
    let hover_t = crate::motion::hover_factor(ctx, id.with("t"), was_hovered);
    (was_hovered, hover_t)
}

fn update_rect_hover(ui: &egui::Ui, id: egui::Id, rect: Rect, was_hovered: bool) {
    let hovered_now = ui.rect_contains_pointer(rect);
    if hovered_now != was_hovered {
        ui.ctx().data_mut(|d| d.insert_temp(id, hovered_now));
        ui.ctx().request_repaint();
    }
}

struct NotebookDragVisual {
    fill: Color32,
    border: Stroke,
    hold_t: f32,
    is_drag_source: bool,
}

fn notebook_drag_visual(
    ctx: &egui::Context,
    drag_id: egui::Id,
    idx: usize,
    hover_t: f32,
    hover_stroke_w: f32,
    t: &Tokens,
) -> NotebookDragVisual {
    let raw_hold_t = match crate::touch_drag::visual_state(ctx, drag_id) {
        crate::touch_drag::TouchHoldVisual::Idle => 0.0,
        crate::touch_drag::TouchHoldVisual::Holding { progress } => {
            crate::motion::ease_out_cubic(progress)
        }
        crate::touch_drag::TouchHoldVisual::Dragging => 1.0,
    };
    let hold_t = crate::motion::eased_value(
        ctx,
        drag_id.with("hold_vis"),
        raw_hold_t,
        crate::motion::PRESS_DURATION_S,
    );
    let is_drag_source = egui::DragAndDrop::payload::<NotebookDragPayload>(ctx)
        .is_some_and(|payload| payload.index == idx);
    let rest_fill = crate::motion::lerp_color(t.field_bg, t.accent_soft, hover_t * 0.22);
    let border = if hold_t > 0.01 {
        Stroke::new(2.0 * hold_t, t.accent.gamma_multiply(hold_t))
    } else {
        let _ = hover_stroke_w;
        Stroke::NONE
    };
    NotebookDragVisual {
        fill: crate::motion::lerp_color(rest_fill, t.accent_soft, hold_t * 0.35),
        border,
        hold_t,
        is_drag_source,
    }
}

struct NotebookDragMenuSpec<'a> {
    menu_ctx: NotebookMenuCtx<'a>,
    tooltip: String,
    require_hold: bool,
    t: &'a Tokens,
}

fn handle_notebook_drag_and_menu(
    app: &PaperCraftApp,
    ui: &egui::Ui,
    mut resp: egui::Response,
    spec: NotebookDragMenuSpec<'_>,
    interaction: &mut CardInteraction,
) {
    resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    if !egui::DragAndDrop::has_any_payload(ui.ctx()) {
        resp = resp.on_hover_text(spec.tooltip);
    }
    let dnd_active = egui::DragAndDrop::has_payload_of_type::<NotebookDragPayload>(ui.ctx());
    let drag_eval =
        crate::touch_drag::evaluate_drag(ui, &resp, spec.require_hold, true, dnd_active);
    if drag_eval.drag_started {
        egui::DragAndDrop::set_payload(
            ui.ctx(),
            NotebookDragPayload {
                index: spec.menu_ctx.idx,
            },
        );
    }
    if resp.clicked() && !drag_eval.suppress_click {
        interaction.open = true;
    }
    let menu_w = clamped_home_popup_width(app, ui.ctx(), 230.0, false);
    crate::touch_drag::context_menu(
        &resp,
        drag_eval.suppress_long_touch_menu || egui::DragAndDrop::has_any_payload(ui.ctx()),
    )
    .width(menu_w)
    .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
    .show(|ui| {
        draw_notebook_context_menu(ui, spec.menu_ctx, spec.t, interaction);
    });
}

fn draw_notebook_list_row(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    idx: usize,
    list_w: f32,
    folder_tree: &[FolderNode],
    t: &Tokens,
) -> Rect {
    let Some(doc) = app.session.notebooks.get(idx).cloned() else {
        return Rect::NOTHING;
    };
    let status = app.session.notebook_sync_status(idx);
    let (sync_label, _, _, _) = crate::account_modal::notebook_status_badge_style(status, t);
    let hover_id = ui.make_persistent_id(("papercraft_home_list_hover", idx));
    let info_id = ui.make_persistent_id(("papercraft_home_list_open", idx));
    let more_id = ui.make_persistent_id(("papercraft_home_list_more", idx));
    let more_menu_open = egui::Popup::is_id_open(ui.ctx(), more_id.with("popup"));
    let (was_hovered, hover_t) = rect_hover_factor(ui.ctx(), hover_id);
    let drag_vis = notebook_drag_visual(ui.ctx(), info_id, idx, hover_t, 1.4, t);
    let row_h = 64.0_f32;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(list_w, row_h), Sense::hover());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        p.rect_filled(rect, CornerRadius::same(10), drag_vis.fill);
        if drag_vis.border.width > 0.01 && drag_vis.border.color != Color32::TRANSPARENT {
            p.rect_stroke(
                rect,
                CornerRadius::same(10),
                drag_vis.border,
                StrokeKind::Inside,
            );
        }
    }

    let inner = rect.shrink2(Vec2::new(12.0, 8.0));
    let mut interaction = CardInteraction::default();

    let more_rect = Rect::from_center_size(
        pos2(rect.right() - 12.0 - 13.0, rect.center().y),
        Vec2::splat(26.0),
    );
    let more_hit = if app.view.touch_ergonomics_active {
        more_rect.expand(6.0).intersect(rect)
    } else {
        more_rect
    };
    let more_resp = ui
        .interact(more_hit, more_id, Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("Notebook actions: settings, export, favorite, move, or delete");

    let compact_list = list_w < 460.0;
    let text_right = if compact_list {
        more_rect.left() - 8.0
    } else {
        let open_g = crate::theme::layout_button_label(ui.painter(), "Open", 12.5, t.accent);
        let open_w = (open_g.size().x + 24.0).ceil().max(60.0);
        let open_rect = Rect::from_center_size(
            pos2(more_rect.left() - 8.0 - open_w * 0.5, rect.center().y),
            Vec2::new(open_w, 30.0),
        );
        let open_id = ui.make_persistent_id(("papercraft_home_list_open_btn", idx));
        let open_resp = ui
            .interact(open_rect, open_id, Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if ui.is_rect_visible(open_rect) {
            let p = ui.painter();
            let btn_hov =
                crate::motion::hover_factor(ui.ctx(), open_id.with("hov"), open_resp.hovered());
            let btn_prs = crate::motion::press_factor(
                ui.ctx(),
                open_id.with("prs"),
                open_resp.is_pointer_button_down_on(),
            );
            let active_t = hover_t.max(btn_hov);
            let mut pill_fill =
                crate::motion::lerp_color(t.accent_soft, t.primary_btn_bg, active_t);
            if btn_prs > 0.001 {
                pill_fill = crate::motion::lerp_color(
                    pill_fill,
                    Color32::from_black_alpha(if t.is_dark { 60 } else { 44 }),
                    btn_prs * 0.45,
                );
            }
            let pill_fg = crate::motion::lerp_color(t.accent, t.primary_btn_fg, active_t);
            let draw_rect = open_rect.shrink(0.45 * btn_prs);
            let elev_scale = active_t * (1.0 - btn_prs * 0.85);
            crate::squircle::paint_squircle_surface(
                p,
                draw_rect,
                crate::squircle::SquircleSurface {
                    fill: pill_fill,
                    stroke: Stroke::NONE,
                    corner_radius: 9,
                    shadow: (elev_scale > 0.02).then(|| t.primary_button_shadow(elev_scale)),
                },
            );
            p.galley_with_override_text_color(
                egui::emath::GuiRounding::round_ui(pos2(
                    draw_rect.center().x - open_g.size().x * 0.5,
                    draw_rect.center().y - open_g.size().y * 0.5,
                )),
                open_g,
                pill_fg,
            );
        }
        if open_resp.clicked() {
            interaction.open = true;
        }
        open_rect.left() - 10.0
    };

    let cover_slot = Rect::from_center_size(
        pos2(inner.left() + 19.0, rect.center().y),
        Vec2::new(38.0, 42.0),
    );
    let text_left = cover_slot.right() + 10.0;
    let info_w = (text_right - text_left).max(40.0);
    let show_chips = !compact_list && info_w >= 140.0;
    let info_rect = Rect::from_min_max(
        pos2(text_left, inner.top()),
        pos2(text_right, inner.bottom()),
    );

    if ui.is_rect_visible(rect) {
        let mut content_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(Rect::from_min_max(
                    inner.min,
                    pos2(text_right, inner.bottom()),
                ))
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        if drag_vis.is_drag_source {
            content_ui.multiply_opacity(0.45);
        }
        let dims = doc.page_dimensions(0).unwrap_or((1200, 1600));
        let cover_rect =
            crate::cover_art::adaptive_notebook_cover_rect(cover_slot, dims, false, 0.0);
        paint_notebook_card_visual(
            &mut content_ui,
            &doc,
            &app.session.prefs,
            idx,
            "home_list_first_page",
            cover_rect,
            t.border,
            app.frame_counter,
        );
        let cp = content_ui.painter();

        let sync_dot_size = INLINE_SYNC_DOT_SIZE;
        let sync_dot_slot = sync_dot_size + 6.0;
        let has_chips = show_chips && !doc.tags.is_empty();
        let title_max_w = if has_chips {
            ((info_w - sync_dot_slot) * 0.6).max(60.0)
        } else {
            (info_w - sync_dot_slot).max(20.0)
        };
        let title_color = crate::motion::lerp_color(t.text, t.accent, hover_t);
        let title_galley = crate::library_folders::truncated_galley(
            &content_ui,
            &doc.title,
            13.5,
            title_color,
            title_max_w,
        );
        let sub_galley = crate::library_folders::truncated_galley(
            &content_ui,
            &format!(
                "{}  •  {}  •  {}",
                plural(doc.page_count(), "page", "pages"),
                notebook_paper_kind_label(&doc),
                plural(doc.total_stroke_count(), "stroke", "strokes"),
            ),
            11.0,
            t.text_muted,
            info_w,
        );
        let stack_h = title_galley.size().y + 2.0 + sub_galley.size().y;
        let text_top = rect.center().y - stack_h * 0.5;
        let title_center_y = inline_title_optical_center_y(&title_galley, text_top);
        let sync_dot_rect = Rect::from_center_size(
            pos2(text_left + sync_dot_size * 0.5, title_center_y),
            Vec2::splat(sync_dot_size),
        );
        paint_notebook_sync_dot(cp, sync_dot_rect, status, t);
        let title_x = text_left + sync_dot_slot;
        let title_w = title_galley.size().x;
        let title_h = title_galley.size().y;
        cp.galley(pos2(title_x, text_top), title_galley, title_color);
        cp.galley(
            pos2(text_left, text_top + title_h + 2.0),
            sub_galley,
            t.text_muted,
        );

        if has_chips {
            let mut chip_x = title_x + title_w + 6.0;
            for tag in doc.tags.iter().take(3) {
                let avail_chip_w = text_right - chip_x;
                if avail_chip_w <= 20.0 {
                    break;
                }
                let vis = folder_visual_colors(app.session.prefs.tag_color(tag), t);
                let chip_galley = crate::library_folders::truncated_galley(
                    &content_ui,
                    &format!("#{tag}"),
                    10.0,
                    vis.selected_text,
                    (avail_chip_w - 10.0).max(10.0),
                );
                let chip_w = chip_galley.size().x + 10.0;
                let chip_h = chip_galley.size().y + 4.0;
                let chip_rect = Rect::from_center_size(
                    pos2(chip_x + chip_w * 0.5, text_top + title_h * 0.5),
                    Vec2::new(chip_w, chip_h),
                );
                cp.rect_filled(chip_rect, CornerRadius::same(5), vis.soft_fill);
                cp.galley(
                    pos2(chip_rect.left() + 5.0, chip_rect.top() + 2.0),
                    chip_galley,
                    vis.selected_text,
                );
                chip_x += chip_w + 6.0;
            }
        }

        let _ = crate::library_folders::paint_more_slot(
            ui,
            crate::library_folders::MoreSlot {
                rect: more_rect,
                radius: 6,
                id: more_id,
                visible: true,
                hovered: more_resp.hovered() || more_menu_open,
            },
            t,
        );
    }

    let read_only = app.session.is_notebook_read_only(idx);
    let require_hold = crate::touch_drag::use_touch_hold_to_drag(ui, app);
    let info_resp = ui.interact(
        info_rect,
        info_id,
        crate::touch_drag::item_sense(require_hold, true),
    );
    let tip = if require_hold {
        format!(
            "Tap to open \"{}\" — press and hold, then drag onto a folder to move\nSync status: {sync_label}",
            doc.title
        )
    } else {
        format!(
            "Open \"{}\" — or drag onto a folder to move\nSync status: {sync_label}",
            doc.title
        )
    };
    handle_notebook_drag_and_menu(
        app,
        ui,
        info_resp,
        NotebookDragMenuSpec {
            menu_ctx: NotebookMenuCtx {
                idx,
                read_only,
                doc: &doc,
                folder_tree,
            },
            tooltip: tip,
            require_hold,
            t,
        },
        &mut interaction,
    );
    let menu_w = clamped_home_popup_width(app, ui.ctx(), 230.0, false);
    egui::Popup::menu(&more_resp)
        .width(menu_w)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            draw_notebook_context_menu(
                ui,
                NotebookMenuCtx {
                    idx,
                    read_only,
                    doc: &doc,
                    folder_tree,
                },
                t,
                &mut interaction,
            );
        });

    let hovered_now = ui.rect_contains_pointer(rect) || more_menu_open;
    if hovered_now != was_hovered {
        ui.ctx().data_mut(|d| d.insert_temp(hover_id, hovered_now));
        ui.ctx().request_repaint();
    }
    apply_notebook_card_interaction(app, idx, &doc, interaction);
    rect
}

fn draw_create_notebook_list_row(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    list_w: f32,
    t: &Tokens,
) -> Rect {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(list_w, 46.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let hover_t = crate::motion::hover_factor(ui.ctx(), resp.id.with("hov"), resp.hovered());
        let p = ui.painter();
        p.rect_filled(
            rect,
            CornerRadius::same(10),
            crate::motion::lerp_color(t.toolbar_bg, t.accent_soft, hover_t),
        );
        if resp.has_focus() {
            p.rect_stroke(
                rect.expand(1.5),
                CornerRadius::same(11),
                Stroke::new(2.0, t.focus_ring_color()),
                StrokeKind::Outside,
            );
        }
        let ir =
            Rect::from_center_size(pos2(rect.left() + 24.0, rect.center().y), Vec2::splat(16.0));
        paint_icon(p, ir, Icon::Plus, t.accent_icon_fg());
        let g = p.layout_no_wrap(
            "Create New Notebook...".to_string(),
            egui::FontId::proportional(13.0),
            t.accent,
        );
        p.galley(
            pos2(ir.right() + 10.0, rect.center().y - g.size().y * 0.5),
            g,
            t.accent,
        );
    }
    if resp
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
    {
        modal::open(app, ActiveModal::NewNotebook);
    }
    rect
}

fn draw_empty_state_card(
    ui: &mut egui::Ui,
    icon: Icon,
    title: &str,
    description: &str,
    t: &Tokens,
) {
    egui::Frame::NONE
        .fill(t.field_bg)
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::same(24))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.vertical_centered(|ui| {
                let (icon_rect, _) = ui.allocate_exact_size(Vec2::splat(36.0), Sense::hover());
                ui.painter().rect_filled(icon_rect, 10.0, t.accent_soft);
                paint_icon(
                    ui.painter(),
                    icon_rect.shrink(8.0),
                    icon,
                    t.accent_icon_fg(),
                );
                ui.add_space(10.0);
                ui.label(RichText::new(title).size(15.0).strong().color(t.text));
                ui.add_space(4.0);
                ui.add(
                    egui::Label::new(RichText::new(description).size(12.0).color(t.text_muted))
                        .wrap(),
                );
            });
        });
}

fn draw_empty_search_state(
    app: &PaperCraftApp,
    ui: &mut egui::Ui,
    scope: &LibraryScope,
    t: &Tokens,
) {
    let query = app.view.library_search.trim();
    let title = format!("No notebooks match \"{query}\"");
    let description = if *scope != LibraryScope::All {
        "Try another search term, clear the search, or check Library."
    } else {
        "Try another search term, clear the search, or start a fresh notebook."
    };
    draw_empty_state_card(ui, Icon::Search, &title, description, t);
}

fn draw_empty_scope_state(ui: &mut egui::Ui, scope: &LibraryScope, t: &Tokens) {
    let (title, description) = match scope {
        LibraryScope::Favorites => (
            "No favorite notebooks yet".to_string(),
            "Open a notebook's menu and choose Mark Favorite, or drag a notebook onto Favorites in the sidebar."
                .to_string(),
        ),
        LibraryScope::Unfiled => (
            "Every notebook is filed in a folder".to_string(),
            "All your notebooks are organized into folders. Create a new unfiled notebook or browse Library."
                .to_string(),
        ),
        LibraryScope::Tag(tag) => (
            format!("No notebooks tagged #{tag}"),
            "Open a notebook's Settings to attach this tag and group related notes.".to_string(),
        ),
        LibraryScope::Folder(path) => (
            format!("\"{}\" is empty", folder_leaf(path)),
            "Create a notebook here, add a subfolder, or drag an existing notebook onto this folder in the sidebar."
                .to_string(),
        ),
        LibraryScope::All | LibraryScope::Trash => return,
    };
    draw_empty_state_card(ui, scope.icon(), &title, &description, t);
}

fn draw_empty_trash_state(ui: &mut egui::Ui, filtering: bool, t: &Tokens) {
    let title = if filtering {
        "No deleted notebooks match this search"
    } else {
        "Trash is empty"
    };
    let description = if filtering {
        "Try another search term or clear the search to see every item in Trash."
    } else {
        "Notebooks you delete will stay here for 30 days, so you can restore them."
    };
    draw_empty_state_card(ui, Icon::Trash, title, description, t);
}

fn restore_trashed_notebook(app: &mut PaperCraftApp, idx: usize) {
    if app
        .session
        .execute("notebook.restore", &json!({ "index": idx }))
        .is_ok()
    {
        crate::library_folders::set_scope(app, LibraryScope::All);
        crate::sync_view_to_active_notebook(app);
    }
}

fn draw_trash_context_menu(ui: &mut egui::Ui, t: &Tokens) -> bool {
    menu_item(ui, Icon::Undo, "Restore Notebook", true, false, t)
        .on_hover_text("Restore this notebook to your library")
        .clicked()
}

fn draw_trash_list_row(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    idx: usize,
    list_w: f32,
    t: &Tokens,
) -> Rect {
    let Some(entry) = app.session.trashed_notebooks.get(idx).cloned() else {
        return Rect::NOTHING;
    };
    let doc = Arc::clone(&entry.doc);
    let expiration = trash_expiration_label(entry.deleted_at_ms);
    let hover_id = ui.make_persistent_id(("papercraft_home_trash_list_hover", idx));
    let info_id = ui.make_persistent_id(("papercraft_home_trash_list_open", idx));
    let more_id = ui.make_persistent_id(("papercraft_home_trash_list_more", idx));
    let more_menu_open = egui::Popup::is_id_open(ui.ctx(), more_id.with("popup"))
        || egui::Popup::is_id_open(ui.ctx(), info_id.with("popup"));
    let (was_hovered, hover_t) = rect_hover_factor(ui.ctx(), hover_id);
    let row_h = 64.0_f32;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(list_w, row_h), Sense::hover());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        p.rect_filled(
            rect,
            CornerRadius::same(10),
            crate::motion::lerp_color(t.field_bg, t.accent_soft, hover_t * 0.22),
        );
    }

    let inner = rect.shrink2(Vec2::new(12.0, 8.0));
    let mut restore_clicked = false;

    let more_rect = Rect::from_center_size(
        pos2(rect.right() - 12.0 - 13.0, rect.center().y),
        Vec2::splat(26.0),
    );
    let more_hit = if app.view.touch_ergonomics_active {
        more_rect.expand(6.0).intersect(rect)
    } else {
        more_rect
    };
    let more_resp = ui
        .interact(more_hit, more_id, Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("Deleted notebook actions: restore to your library");

    let compact_list = list_w < 460.0;
    let text_right = if compact_list {
        more_rect.left() - 8.0
    } else {
        let restore_g = crate::theme::layout_button_label(ui.painter(), "Restore", 12.5, t.accent);
        let restore_w = (restore_g.size().x + 24.0).ceil().clamp(74.0, 108.0);
        let restore_rect = Rect::from_center_size(
            pos2(more_rect.left() - 8.0 - restore_w * 0.5, rect.center().y),
            Vec2::new(restore_w, 30.0),
        );
        let restore_id = ui.make_persistent_id(("papercraft_home_trash_list_restore_btn", idx));
        let restore_resp = ui
            .interact(restore_rect, restore_id, Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text("Restore this notebook to your library");
        if ui.is_rect_visible(restore_rect) {
            let p = ui.painter();
            let btn_hov = crate::motion::hover_factor(
                ui.ctx(),
                restore_id.with("hov"),
                restore_resp.hovered(),
            );
            let btn_prs = crate::motion::press_factor(
                ui.ctx(),
                restore_id.with("prs"),
                restore_resp.is_pointer_button_down_on(),
            );
            let active_t = hover_t.max(btn_hov);
            let mut pill_fill =
                crate::motion::lerp_color(t.accent_soft, t.primary_btn_bg, active_t);
            if btn_prs > 0.001 {
                pill_fill = crate::motion::lerp_color(
                    pill_fill,
                    Color32::from_black_alpha(if t.is_dark { 60 } else { 44 }),
                    btn_prs * 0.45,
                );
            }
            let pill_fg = crate::motion::lerp_color(t.accent, t.primary_btn_fg, active_t);
            let draw_rect = restore_rect.shrink(0.45 * btn_prs);
            let elev_scale = active_t * (1.0 - btn_prs * 0.85);
            crate::squircle::paint_squircle_surface(
                p,
                draw_rect,
                crate::squircle::SquircleSurface {
                    fill: pill_fill,
                    stroke: Stroke::NONE,
                    corner_radius: 9,
                    shadow: (elev_scale > 0.02).then(|| t.primary_button_shadow(elev_scale)),
                },
            );
            p.galley_with_override_text_color(
                egui::emath::GuiRounding::round_ui(pos2(
                    draw_rect.center().x - restore_g.size().x * 0.5,
                    draw_rect.center().y - restore_g.size().y * 0.5,
                )),
                restore_g,
                pill_fg,
            );
        }
        if restore_resp.clicked() {
            restore_clicked = true;
        }
        restore_rect.left() - 10.0
    };

    let cover_slot = Rect::from_center_size(
        pos2(inner.left() + 19.0, rect.center().y),
        Vec2::new(38.0, 42.0),
    );
    let text_left = cover_slot.right() + 10.0;
    let info_w = (text_right - text_left).max(40.0);
    let show_chips = !compact_list && info_w >= 140.0;
    let info_rect = Rect::from_min_max(
        pos2(inner.left(), inner.top()),
        pos2(text_right, inner.bottom()),
    );

    if ui.is_rect_visible(rect) {
        let mut content_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(Rect::from_min_max(
                    inner.min,
                    pos2(text_right, inner.bottom()),
                ))
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        let dims = doc.page_dimensions(0).unwrap_or((1200, 1600));
        let cover_rect =
            crate::cover_art::adaptive_notebook_cover_rect(cover_slot, dims, false, 0.0);
        paint_notebook_card_visual(
            &mut content_ui,
            &doc,
            &app.session.prefs,
            idx,
            "home_trash_list_first_page",
            cover_rect,
            t.border,
            app.frame_counter,
        );
        let cp = content_ui.painter();

        let has_chips = show_chips && !doc.tags.is_empty();
        let title_max_w = if has_chips {
            (info_w * 0.6).max(60.0)
        } else {
            info_w.max(20.0)
        };
        let title_color = crate::motion::lerp_color(t.text, t.accent, hover_t);
        let title_galley = crate::library_folders::truncated_galley(
            &content_ui,
            &doc.title,
            13.5,
            title_color,
            title_max_w,
        );
        let sub_galley = crate::library_folders::truncated_galley(
            &content_ui,
            &format!(
                "{expiration}  •  {}  •  {}",
                plural(doc.page_count(), "page", "pages"),
                notebook_paper_kind_label(&doc),
            ),
            11.0,
            t.text_muted,
            info_w,
        );
        let stack_h = title_galley.size().y + 2.0 + sub_galley.size().y;
        let text_top = rect.center().y - stack_h * 0.5;
        let title_w = title_galley.size().x;
        let title_h = title_galley.size().y;
        cp.galley(pos2(text_left, text_top), title_galley, title_color);
        cp.galley(
            pos2(text_left, text_top + title_h + 2.0),
            sub_galley,
            t.text_muted,
        );

        if has_chips {
            let mut chip_x = text_left + title_w + 6.0;
            for tag in doc.tags.iter().take(3) {
                let avail_chip_w = text_right - chip_x;
                if avail_chip_w <= 20.0 {
                    break;
                }
                let vis = folder_visual_colors(app.session.prefs.tag_color(tag), t);
                let chip_galley = crate::library_folders::truncated_galley(
                    &content_ui,
                    &format!("#{tag}"),
                    10.0,
                    vis.selected_text,
                    (avail_chip_w - 10.0).max(10.0),
                );
                let chip_w = chip_galley.size().x + 10.0;
                let chip_h = chip_galley.size().y + 4.0;
                let chip_rect = Rect::from_center_size(
                    pos2(chip_x + chip_w * 0.5, text_top + title_h * 0.5),
                    Vec2::new(chip_w, chip_h),
                );
                cp.rect_filled(chip_rect, CornerRadius::same(5), vis.soft_fill);
                cp.galley(
                    pos2(chip_rect.left() + 5.0, chip_rect.top() + 2.0),
                    chip_galley,
                    vis.selected_text,
                );
                chip_x += chip_w + 6.0;
            }
        }

        let _ = crate::library_folders::paint_more_slot(
            ui,
            crate::library_folders::MoreSlot {
                rect: more_rect,
                radius: 6,
                id: more_id,
                visible: true,
                hovered: more_resp.hovered() || more_menu_open,
            },
            t,
        );
    }

    let info_resp = ui
        .interact(info_rect, info_id, Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(format!(
            "\"{}\" — {expiration} · Click for options",
            doc.title
        ));
    let menu_w = clamped_home_popup_width(app, ui.ctx(), 230.0, false);
    egui::Popup::menu(&more_resp)
        .width(menu_w)
        .open_memory(
            (more_resp.clicked() || info_resp.clicked()).then_some(egui::SetOpenCommand::Toggle),
        )
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            if draw_trash_context_menu(ui, t) {
                restore_clicked = true;
                ui.close();
            }
        });
    egui::Popup::context_menu(&info_resp)
        .width(menu_w)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            if draw_trash_context_menu(ui, t) {
                restore_clicked = true;
                ui.close();
            }
        });

    let hovered_now = ui.rect_contains_pointer(rect) || more_menu_open;
    if hovered_now != was_hovered {
        ui.ctx().data_mut(|d| d.insert_temp(hover_id, hovered_now));
        ui.ctx().request_repaint();
    }
    if restore_clicked {
        restore_trashed_notebook(app, idx);
    }
    rect
}

fn draw_trash_card(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    idx: usize,
    card_w: f32,
    t: &Tokens,
) -> (Rect, Rect) {
    let Some(entry) = app.session.trashed_notebooks.get(idx).cloned() else {
        return (Rect::NOTHING, Rect::NOTHING);
    };
    let doc = Arc::clone(&entry.doc);
    let expiration = trash_expiration_label(entry.deleted_at_ms);
    let hover_id = ui.make_persistent_id(("papercraft_home_trash_hover", idx));
    let open_id = ui.make_persistent_id(("papercraft_home_trash_open", idx));
    let chevron_id = ui.make_persistent_id(("papercraft_home_trash_chevron", idx));
    let menu_open = egui::Popup::is_id_open(ui.ctx(), chevron_id.with("popup"))
        || egui::Popup::is_id_open(ui.ctx(), open_id.with("popup"));
    let (was_hovered, hover_t) = rect_hover_factor(ui.ctx(), hover_id);

    let (rect, _) = ui.allocate_exact_size(Vec2::new(card_w, CARD_HEIGHT), Sense::hover());
    let caption_rect = Rect::from_min_max(
        pos2(rect.left(), rect.bottom() - NOTEBOOK_CAPTION_HEIGHT),
        rect.max,
    );
    let showcase_rect = Rect::from_min_max(rect.min, pos2(rect.right(), caption_rect.top() - 6.0));

    {
        let mut showcase_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(showcase_rect)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        let dims = doc.page_dimensions(0).unwrap_or((1200, 1600));
        let cover_rect = crate::cover_art::adaptive_notebook_cover_rect(
            showcase_rect,
            dims,
            true,
            hover_t * 3.0,
        );
        if showcase_ui.is_rect_visible(showcase_rect) {
            let border_col = crate::motion::lerp_color(t.border, t.accent, hover_t * 0.65);
            let _ = paint_notebook_card_visual(
                &mut showcase_ui,
                &doc,
                &app.session.prefs,
                idx,
                "home_trash_first_page",
                cover_rect,
                border_col,
                app.frame_counter,
            );
        }
    }

    let card_resp = ui
        .interact(rect, open_id, Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(format!(
            "\"{}\" — {expiration} · Click to restore",
            doc.title
        ));
    let title_color = crate::motion::lerp_color(t.text, t.accent, hover_t);
    let caption = draw_grid_item_caption(
        ui,
        &GridCaptionSpec {
            caption_rect,
            title: &doc.title,
            title_color,
            subtitle: Some(&expiration),
            sync_status: None,
            badge_id: None,
            chevron_id,
            chevron_tooltip: "Deleted notebook actions: restore to your library",
            touch_ergonomics: app.view.touch_ergonomics_active,
            opacity: 1.0,
        },
        t,
    );

    let card_menu_w = clamped_home_popup_width(app, ui.ctx(), 230.0, false);
    let mut restore_clicked = false;
    egui::Popup::menu(&caption.chevron_resp)
        .width(card_menu_w)
        .open_memory(
            (caption.chevron_resp.clicked() || card_resp.clicked())
                .then_some(egui::SetOpenCommand::Toggle),
        )
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            if draw_trash_context_menu(ui, t) {
                restore_clicked = true;
                ui.close();
            }
        });
    egui::Popup::context_menu(&card_resp)
        .width(card_menu_w)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            if draw_trash_context_menu(ui, t) {
                restore_clicked = true;
                ui.close();
            }
        });

    let hovered_now = ui.rect_contains_pointer(rect) || menu_open;
    if hovered_now != was_hovered {
        ui.ctx().data_mut(|d| d.insert_temp(hover_id, hovered_now));
        ui.ctx().request_repaint();
    }
    if restore_clicked {
        restore_trashed_notebook(app, idx);
    }

    (rect, caption.chevron_rect)
}

fn trash_expiration_label(deleted_at_ms: i64) -> String {
    const DAY_MS: i64 = 24 * 60 * 60 * 1000;
    const RETENTION_MS: i64 = 30 * DAY_MS;
    let now_ms = papercraft_sync_protocol::now_unix_ms();
    let elapsed_ms = now_ms.saturating_sub(deleted_at_ms).max(0);
    let days_left = RETENTION_MS
        .saturating_sub(elapsed_ms)
        .saturating_add(DAY_MS - 1)
        / DAY_MS;
    if days_left <= 0 {
        "Expires today".to_string()
    } else if days_left == 1 {
        "1 day left to restore".to_string()
    } else {
        format!("{days_left} days left to restore")
    }
}

pub(crate) struct GridCaptionSpec<'a> {
    pub(crate) caption_rect: Rect,
    pub(crate) title: &'a str,
    pub(crate) title_color: Color32,
    pub(crate) subtitle: Option<&'a str>,
    pub(crate) sync_status: Option<EntitySyncStatus>,
    pub(crate) badge_id: Option<egui::Id>,
    pub(crate) chevron_id: egui::Id,
    pub(crate) chevron_tooltip: &'a str,
    pub(crate) touch_ergonomics: bool,
    pub(crate) opacity: f32,
}

pub(crate) struct GridCaptionResponse {
    pub(crate) chevron_resp: egui::Response,
    pub(crate) chevron_rect: Rect,
}

fn layout_caption_title(
    ui: &egui::Ui,
    text: &str,
    color: Color32,
    max_width: f32,
) -> (Arc<egui::Galley>, bool) {
    let make_job = |halign: egui::Align| {
        let mut job = egui::text::LayoutJob::single_section(
            text.to_string(),
            egui::TextFormat {
                font_id: egui::FontId::proportional(14.0),
                color,
                ..Default::default()
            },
        );
        job.halign = halign;
        job.wrap.max_width = max_width.max(8.0);
        job.wrap.max_rows = 2;
        job.wrap.break_anywhere = false;
        job.wrap.overflow_character = Some('…');
        job
    };
    let galley = ui.painter().layout_job(make_job(egui::Align::LEFT));
    if galley.rows.len() > 1 {
        (ui.painter().layout_job(make_job(egui::Align::Center)), true)
    } else {
        (galley, false)
    }
}

fn paint_caption_subtitle(
    painter: &egui::Painter,
    caption_rect: Rect,
    sub: &str,
    top_y: f32,
    t: &Tokens,
) {
    let mut sub_job = egui::text::LayoutJob::single_section(
        sub.to_string(),
        egui::TextFormat {
            font_id: egui::FontId::proportional(11.5),
            color: t.text_muted,
            ..Default::default()
        },
    );
    sub_job.halign = egui::Align::Center;
    sub_job.wrap.max_width = caption_rect.width().max(8.0);
    sub_job.wrap.max_rows = 1;
    sub_job.wrap.break_anywhere = true;
    sub_job.wrap.overflow_character = Some('…');
    let sub_galley = painter.layout_job(sub_job);
    painter.galley(
        pos2(caption_rect.center().x, top_y),
        sub_galley,
        t.text_muted,
    );
}

/// Paints a borderless centered Library grid item caption:
/// `[sync dot] Title [⌄]` (or `Title [⌄]` when `sync_status` is `None`) with an optional muted centered subtitle line below.
pub(crate) fn draw_grid_item_caption(
    ui: &mut egui::Ui,
    spec: &GridCaptionSpec<'_>,
    t: &Tokens,
) -> GridCaptionResponse {
    let (badge_size, badge_gap) = if spec.sync_status.is_some() {
        (INLINE_NOTEBOOK_SYNC_BADGE_SIZE, 6.0_f32)
    } else {
        (0.0_f32, 0.0_f32)
    };
    let chevron_side = 22.0_f32;
    let chevron_gap = 3.0_f32;
    let max_title_w =
        (spec.caption_rect.width() - badge_size - badge_gap - chevron_side - chevron_gap).max(32.0);
    let (title_galley, centered_multiline) =
        layout_caption_title(ui, spec.title, spec.title_color, max_title_w);
    let title_w = title_galley.size().x.min(max_title_w);
    let group_w = badge_size + badge_gap + title_w + chevron_gap + chevron_side;
    let group_left = (spec.caption_rect.center().x - group_w * 0.5).max(spec.caption_rect.left());
    let title_left = group_left + badge_size + badge_gap;
    let block_h = title_galley
        .size()
        .y
        .max(INLINE_NOTEBOOK_SYNC_BADGE_SIZE)
        .max(chevron_side);
    let row_top = spec.caption_rect.top();
    let title_top = row_top + (block_h - title_galley.size().y) * 0.5;
    let side_center_y = if centered_multiline {
        row_top + block_h * 0.5
    } else {
        inline_title_optical_center_y(&title_galley, title_top)
    };

    let badge_rect = spec.sync_status.map(|_| {
        Rect::from_center_size(
            pos2(group_left + badge_size * 0.5, side_center_y),
            Vec2::splat(badge_size),
        )
    });
    let chevron_rect = Rect::from_center_size(
        pos2(
            title_left + title_w + chevron_gap + chevron_side * 0.5,
            side_center_y,
        ),
        Vec2::splat(chevron_side),
    );
    let chevron_hit = if spec.touch_ergonomics {
        chevron_rect.expand(4.0).intersect(spec.caption_rect)
    } else {
        chevron_rect
    };

    let menu_open = egui::Popup::is_id_open(ui.ctx(), spec.chevron_id.with("popup"));
    let chevron_resp = ui
        .interact(chevron_hit, spec.chevron_id, Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(spec.chevron_tooltip);
    if let (Some(sync_status), Some(badge_rect)) = (spec.sync_status, badge_rect) {
        let (status_label, _, _, _) =
            crate::account_modal::notebook_status_badge_style(sync_status, t);
        let badge_id = spec
            .badge_id
            .unwrap_or_else(|| spec.chevron_id.with("sync_badge"));
        ui.interact(badge_rect, badge_id, Sense::hover())
            .on_hover_text(format!("Sync status: {status_label}"));
    }

    if ui.is_rect_visible(spec.caption_rect) {
        let mut paint_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(spec.caption_rect)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        let alpha = spec.opacity.clamp(0.0, 1.0);
        if alpha < 0.999 {
            paint_ui.multiply_opacity(alpha);
        }
        let p = paint_ui.painter();
        if let (Some(sync_status), Some(badge_rect)) = (spec.sync_status, badge_rect) {
            paint_notebook_sync_dot(p, badge_rect, sync_status, t);
        }

        let title_pos = if centered_multiline {
            pos2(title_left + title_w * 0.5, title_top)
        } else {
            pos2(title_left, title_top)
        };
        p.galley(title_pos, title_galley, spec.title_color);

        let chev_hover_t = crate::motion::hover_factor(
            ui.ctx(),
            spec.chevron_id.with("hov"),
            chevron_resp.hovered() || menu_open,
        );
        if chev_hover_t > 0.02 {
            let pill_fill = if menu_open {
                t.accent_soft
            } else {
                t.border.gamma_multiply(0.45 * chev_hover_t)
            };
            p.rect_filled(chevron_rect, CornerRadius::same(6), pill_fill);
        }
        let chev_fg = if menu_open {
            t.accent_icon_fg()
        } else {
            crate::motion::lerp_color(t.icon_fg_muted, t.text, chev_hover_t)
        };
        paint_icon(
            p,
            Rect::from_center_size(chevron_rect.center(), Vec2::splat(13.5)),
            Icon::ChevronDown,
            chev_fg,
        );

        if let Some(sub) = spec.subtitle {
            paint_caption_subtitle(p, spec.caption_rect, sub, row_top + block_h + 4.0, t);
        }
    }

    GridCaptionResponse {
        chevron_resp,
        chevron_rect,
    }
}

fn notebook_paper_kind_label(doc: &Document) -> &'static str {
    let idx = doc.first_content_page_index();
    doc.with_resolved_page(idx, |first_page| {
        if first_page.pdf_backdrop.is_some() {
            "PDF"
        } else {
            first_page.paper_template.label()
        }
    })
    .unwrap_or_else(|| doc.paper_template.label())
}

fn draw_notebook_card(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    idx: usize,
    card_w: f32,
    folder_tree: &[FolderNode],
    t: &Tokens,
) -> (Rect, Rect) {
    let Some(doc) = app.session.notebooks.get(idx).cloned() else {
        return (Rect::NOTHING, Rect::NOTHING);
    };
    let status = app.session.notebook_sync_status(idx);
    let (status_label, _, _, _) = crate::account_modal::notebook_status_badge_style(status, t);
    let hover_id = ui.make_persistent_id(("papercraft_home_card_hover", idx));
    let open_id = ui.make_persistent_id(("papercraft_home_card_open", idx));
    let chevron_id = ui.make_persistent_id(("papercraft_home_card_chevron", idx));
    let badge_id = ui.make_persistent_id(("papercraft_home_card_sync_badge", idx));
    let (was_hovered, hover_t) = rect_hover_factor(ui.ctx(), hover_id);
    let drag_vis = notebook_drag_visual(ui.ctx(), open_id, idx, hover_t, 1.5, t);
    let mut interaction = CardInteraction::default();

    let (rect, _) = ui.allocate_exact_size(Vec2::new(card_w, CARD_HEIGHT), Sense::hover());
    let caption_rect = Rect::from_min_max(
        pos2(rect.left(), rect.bottom() - NOTEBOOK_CAPTION_HEIGHT),
        rect.max,
    );
    let showcase_rect = Rect::from_min_max(rect.min, pos2(rect.right(), caption_rect.top() - 6.0));

    if drag_vis.hold_t > 0.0 && ui.is_rect_visible(rect) {
        let p = ui.painter();
        p.rect_filled(
            rect,
            CornerRadius::same(14),
            drag_vis.fill.gamma_multiply(drag_vis.hold_t * 0.45),
        );
        p.rect_stroke(
            rect,
            CornerRadius::same(14),
            Stroke::new(
                1.5 * drag_vis.hold_t,
                t.accent.gamma_multiply(drag_vis.hold_t),
            ),
            StrokeKind::Inside,
        );
    }

    let opacity = if drag_vis.is_drag_source { 0.45 } else { 1.0 };
    {
        let mut showcase_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(showcase_rect)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        if drag_vis.is_drag_source {
            showcase_ui.multiply_opacity(opacity);
        }
        let dims = doc.page_dimensions(0).unwrap_or((1200, 1600));
        let cover_rect = crate::cover_art::adaptive_notebook_cover_rect(
            showcase_rect,
            dims,
            true,
            hover_t * 3.0,
        );
        if showcase_ui.is_rect_visible(showcase_rect) {
            let border_col = crate::motion::lerp_color(t.border, t.accent, hover_t * 0.65);
            let face_rect = paint_notebook_card_visual(
                &mut showcase_ui,
                &doc,
                &app.session.prefs,
                idx,
                "home_first_page",
                cover_rect,
                border_col,
                app.frame_counter,
            );
            let fav_t = crate::motion::hover_factor(
                showcase_ui.ctx(),
                open_id.with("fav_badge"),
                doc.favorite,
            );
            if fav_t > 0.01 {
                let pill_center = pos2(face_rect.right() - 13.0, cover_rect.top() + 13.0);
                showcase_ui.painter().circle_filled(
                    pill_center,
                    crate::motion::lerp_f32(8.0, 9.5, fav_t),
                    Color32::from_black_alpha(120).gamma_multiply(fav_t),
                );
                let star_rect = Rect::from_center_size(
                    pill_center,
                    Vec2::splat(crate::motion::lerp_f32(9.5, 11.5, fav_t)),
                );
                paint_icon(
                    showcase_ui.painter(),
                    star_rect,
                    Icon::Star,
                    Color32::WHITE.gamma_multiply(fav_t),
                );
            }
        }
    }

    let require_hold = crate::touch_drag::use_touch_hold_to_drag(ui, app);
    let open_region = ui.interact(
        rect,
        open_id,
        crate::touch_drag::item_sense(require_hold, true),
    );
    let subtitle =
        crate::time_format::format_edited_date_time(doc.updated_at_ms, doc.created_at_ms)
            .unwrap_or_else(|| {
                let page_count = doc.page_count();
                let page_noun = if page_count == 1 { "page" } else { "pages" };
                format!(
                    "{page_count} {page_noun} · {}",
                    notebook_paper_kind_label(&doc)
                )
            });
    let title_color = crate::motion::lerp_color(t.text, t.accent, hover_t);
    let caption = draw_grid_item_caption(
        ui,
        &GridCaptionSpec {
            caption_rect,
            title: &doc.title,
            title_color,
            subtitle: Some(&subtitle),
            sync_status: Some(status),
            badge_id: Some(badge_id),
            chevron_id,
            chevron_tooltip: "Notebook actions: settings, export, favorite, move, or delete",
            touch_ergonomics: app.view.touch_ergonomics_active,
            opacity,
        },
        t,
    );
    let chevron_clicked = caption.chevron_resp.clicked();
    let read_only = app.session.is_notebook_read_only(idx);
    let card_menu_w = clamped_home_popup_width(app, ui.ctx(), 230.0, false);
    egui::Popup::menu(&caption.chevron_resp)
        .width(card_menu_w)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            draw_notebook_context_menu(
                ui,
                NotebookMenuCtx {
                    idx,
                    read_only,
                    doc: &doc,
                    folder_tree,
                },
                t,
                &mut interaction,
            );
        });

    let tip = if require_hold {
        format!(
            "Tap to open \"{}\" — press and hold, then drag onto a folder to move\nSync status: {status_label}",
            doc.title
        )
    } else {
        format!(
            "Open \"{}\" — or drag onto a folder to move\nSync status: {status_label}",
            doc.title
        )
    };
    handle_notebook_drag_and_menu(
        app,
        ui,
        open_region,
        NotebookDragMenuSpec {
            menu_ctx: NotebookMenuCtx {
                idx,
                read_only,
                doc: &doc,
                folder_tree,
            },
            tooltip: tip,
            require_hold,
            t,
        },
        &mut interaction,
    );
    if chevron_clicked {
        interaction.open = false;
    }

    update_rect_hover(ui, hover_id, rect, was_hovered);
    apply_notebook_card_interaction(app, idx, &doc, interaction);

    (rect, caption.chevron_rect)
}

fn rounded_rect_asym_outline_points(
    rect: Rect,
    left_radius: f32,
    right_radius: f32,
) -> Vec<egui::Pos2> {
    let max_r = (rect.width() * 0.5).min(rect.height() * 0.5).max(0.0);
    let rl = left_radius.clamp(0.0, max_r);
    let rr = right_radius.clamp(0.0, max_r);
    let segments = 6usize;
    let corners = [
        (
            pos2(rect.right() - rr, rect.top() + rr),
            rr,
            -0.5 * std::f32::consts::PI,
            0.0,
        ),
        (
            pos2(rect.right() - rr, rect.bottom() - rr),
            rr,
            0.0,
            0.5 * std::f32::consts::PI,
        ),
        (
            pos2(rect.left() + rl, rect.bottom() - rl),
            rl,
            0.5 * std::f32::consts::PI,
            std::f32::consts::PI,
        ),
        (
            pos2(rect.left() + rl, rect.top() + rl),
            rl,
            std::f32::consts::PI,
            1.5 * std::f32::consts::PI,
        ),
    ];
    let mut pts = Vec::with_capacity(corners.len() * (segments + 1) + 1);
    for (center, r, start_a, end_a) in corners {
        for i in 0..=segments {
            let frac = i as f32 / segments as f32;
            let angle = start_a + (end_a - start_a) * frac;
            pts.push(pos2(center.x + angle.cos() * r, center.y + angle.sin() * r));
        }
    }
    if let Some(&first) = pts.first() {
        pts.push(first);
    }
    pts
}

#[allow(clippy::too_many_arguments)]
fn paint_notebook_card_visual(
    ui: &mut egui::Ui,
    doc: &papercraft_doc::Document,
    prefs: &papercraft_doc::UserStudioConfig,
    notebook_idx: usize,
    first_page_scope: &'static str,
    cover_rect: Rect,
    border_col: Color32,
    frame_counter: u64,
) -> Rect {
    if crate::pages_sidebar::should_preview_first_sheet(doc) {
        return crate::pages_sidebar::paint_notebook_first_page_preview(
            ui,
            cover_rect,
            doc,
            prefs,
            crate::pages_sidebar::FirstPagePreviewOpts {
                notebook_idx,
                scope: first_page_scope,
                border_color: border_col,
                frame_counter,
                paint_stack: true,
                show_foreground: cover_rect.width() >= 28.0,
            },
        );
    }
    crate::cover_art::paint_notebook_cover_with_custom(
        ui.painter(),
        cover_rect,
        doc.cover,
        doc.custom_cover.as_ref(),
        border_col,
    );
    let face_rect = crate::cover_art::cover_face_rect(cover_rect);
    let cover_scope = match first_page_scope {
        "home_first_page" => Some("home_cover"),
        "home_trash_first_page" => Some("home_trash_cover"),
        _ => None,
    };
    if doc.has_cover_page()
        && let Some(scope) = cover_scope
        && doc
            .with_resolved_page(0, |p| p.has_annotations())
            .unwrap_or(false)
    {
        crate::pages_sidebar::paint_cover_page_annotations(
            ui,
            face_rect,
            doc,
            notebook_idx,
            scope,
            frame_counter,
        );
    }
    face_rect
}

fn paint_create_notebook_silhouette(
    ui: &egui::Ui,
    showcase_rect: Rect,
    hover_t: f32,
    fill: Color32,
    dash_stroke: Stroke,
    t: &Tokens,
) {
    let p = ui.painter().with_clip_rect(showcase_rect);
    let book_rect = crate::cover_art::adaptive_notebook_cover_rect(
        showcase_rect,
        (1200, 1600),
        true,
        hover_t * 3.0,
    );
    let page_depth = (book_rect.width() * 0.048).clamp(2.0, 11.0);
    let cover_w = (book_rect.width() - page_depth).max(24.0);
    let cover_rect = Rect::from_min_size(book_rect.min, Vec2::new(cover_w, book_rect.height()));
    let r_right = (cover_w.min(book_rect.height()) * 0.085)
        .clamp(2.0, 12.0)
        .round();
    let cover_radius = CornerRadius {
        nw: 0,
        sw: 0,
        ne: r_right as u8,
        se: r_right as u8,
    };

    // Subtle right-side stacked-paper silhouette matching the adaptive notebook cover style.
    let page_rect = Rect::from_min_max(
        pos2(cover_rect.left() + cover_w * 0.16, book_rect.top()),
        book_rect.max,
    );
    let page_fill = if t.is_dark {
        crate::motion::lerp_color(t.panel_bg, t.field_bg, 0.45)
    } else {
        t.field_bg
    };
    p.rect_filled(page_rect, cover_radius, page_fill);
    let page_pts = rounded_rect_asym_outline_points(page_rect.shrink(0.75), 0.0, r_right);
    p.add(egui::Shape::dashed_line(&page_pts, dash_stroke, 5.5, 4.0));

    // Main cover silhouette: sharp left edge, rounded right outer corners.
    p.rect_filled(cover_rect, cover_radius, fill);
    let spine_w = (cover_w * 0.13).clamp(6.0, 15.0);
    let spine_rect = Rect::from_min_size(cover_rect.min, Vec2::new(spine_w, cover_rect.height()));
    let spine_fill = crate::motion::lerp_color(
        fill,
        if t.is_dark { t.field_bg } else { t.border },
        if t.is_dark { 0.35 } else { 0.22 },
    );
    p.rect_filled(spine_rect, CornerRadius::ZERO, spine_fill);
    let seam_stroke = Stroke::new(
        1.0,
        crate::motion::lerp_color(
            t.border.gamma_multiply(0.65),
            t.accent.gamma_multiply(0.65),
            hover_t,
        ),
    );
    p.add(egui::Shape::dashed_line(
        &[
            pos2(spine_rect.right(), cover_rect.top() + 3.0),
            pos2(spine_rect.right(), cover_rect.bottom() - 3.0),
        ],
        seam_stroke,
        4.0,
        3.5,
    ));

    let cover_pts = rounded_rect_asym_outline_points(cover_rect.shrink(0.75), 0.0, r_right);
    p.add(egui::Shape::dashed_line(&cover_pts, dash_stroke, 5.5, 4.0));

    // Centered circular '+' badge on the front cover face.
    let face_w = (cover_rect.right() - spine_rect.right()).max(24.0);
    let badge_d = (face_w * 0.46).clamp(26.0, 38.0).round();
    let badge_center = pos2(
        ((spine_rect.right() + cover_rect.right()) * 0.5).round(),
        cover_rect.center().y.round(),
    );
    let badge_fill = crate::motion::lerp_color(
        if t.is_dark { t.field_bg } else { t.toolbar_bg },
        t.accent_soft,
        hover_t,
    );
    p.circle_filled(badge_center, badge_d * 0.5, badge_fill);
    let icon_dim = (badge_d * 0.48).round();
    paint_icon(
        &p,
        Rect::from_center_size(badge_center, Vec2::splat(icon_dim)),
        Icon::Plus,
        t.accent,
    );
}

fn draw_create_notebook_card(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    card_w: f32,
    t: &Tokens,
) -> Rect {
    let hover_id = ui.make_persistent_id("papercraft_home_create_card_hover");
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(card_w, CARD_HEIGHT), Sense::click());
    let hover_t = crate::motion::hover_factor(ui.ctx(), hover_id, resp.hovered());

    let base_fill = if t.is_dark {
        crate::motion::lerp_color(t.panel_bg, t.field_bg, 0.25)
    } else {
        crate::motion::lerp_color(t.panel_bg, t.toolbar_bg, 0.35)
    };
    let hover_fill = crate::motion::lerp_color(base_fill, t.accent_soft, 0.45);
    let fill = crate::motion::lerp_color(base_fill, hover_fill, hover_t);
    let dash_stroke = Stroke::new(1.25, crate::motion::lerp_color(t.border, t.accent, hover_t));

    let caption_rect = Rect::from_min_max(
        pos2(rect.left(), rect.bottom() - NOTEBOOK_CAPTION_HEIGHT),
        rect.max,
    );
    let showcase_rect = Rect::from_min_max(rect.min, pos2(rect.right(), caption_rect.top() - 6.0));

    if ui.is_rect_visible(rect) {
        paint_create_notebook_silhouette(ui, showcase_rect, hover_t, fill, dash_stroke, t);

        let p = ui.painter();
        let title_color = crate::motion::lerp_color(t.text, t.accent, hover_t);
        let mut title_job = egui::text::LayoutJob::single_section(
            "New Notebook".to_string(),
            egui::TextFormat {
                font_id: egui::FontId::proportional(14.0),
                color: title_color,
                ..Default::default()
            },
        );
        title_job.halign = egui::Align::Center;
        title_job.wrap.max_width = caption_rect.width().max(8.0);
        title_job.wrap.max_rows = 1;
        title_job.wrap.overflow_character = Some('…');
        let title_galley = p.layout_job(title_job);
        let top_y = caption_rect.top() + 2.0;
        let sub_y = top_y + title_galley.size().y + 4.0;
        p.galley(
            pos2(caption_rect.center().x, top_y),
            title_galley,
            title_color,
        );
        paint_caption_subtitle(
            p,
            caption_rect,
            "Pick a cover, paper ruling, and sheet tint",
            sub_y,
            t,
        );
    }

    if resp
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("Create a new multi-page notebook")
        .clicked()
    {
        modal::open(app, ActiveModal::NewNotebook);
    }
    rect
}

fn draw_home_pdf_error_alert(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    message: &str,
    t: &Tokens,
) {
    let mut dismiss = false;
    egui::Frame::NONE
        .fill(t.danger_bg)
        .stroke(Stroke::new(1.0, t.danger_border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let (icon_rect, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                paint_icon(ui.painter(), icon_rect, Icon::AlertCircle, t.danger_fg);
                let msg_max_w = (ui.available_width() - 56.0).max(80.0);
                ui.scope(|ui| {
                    ui.set_max_width(msg_max_w);
                    ui.add(
                        egui::Label::new(RichText::new(message).size(12.0).color(t.danger_fg))
                            .wrap(),
                    );
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if icon_button(ui, Icon::Close, None, false, true, t)
                        .on_hover_text("Dismiss error")
                        .clicked()
                    {
                        dismiss = true;
                    }
                });
            });
        });
    if dismiss {
        app.view.pdf_import_error = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::Pos2;
    use papercraft_doc::{NotebookPreset, PenSettings, StrokeSample};

    fn run_home_frames(app: &mut PaperCraftApp, size: Vec2, frames: usize) -> HomeMetrics {
        let ctx = egui::Context::default();
        let mut metrics = HomeMetrics {
            header_rect: Rect::NOTHING,
            sidebar_rect: None,
            drawer_rect: None,
            content_rect: Rect::NOTHING,
            folder_tile_rects: Vec::new(),
            card_rects: Vec::new(),
            create_card_rect: None,
            first_card_actions_rect: Rect::NOTHING,
        };
        for _ in 0..frames {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                crate::theme::apply_light_visuals(ui.ctx());
                metrics = show_inner(app, ui);
            });
            out.drop_without_applying_deltas();
        }
        metrics
    }

    #[test]
    fn home_screen_renders_all_notebooks_without_overlap_at_min_and_wide_sizes() {
        let mut app = PaperCraftApp::default();
        for preset in [
            NotebookPreset::LectureCornell,
            NotebookPreset::EngineeringGrid,
            NotebookPreset::SketchBlank,
            NotebookPreset::MidnightSlate,
        ] {
            let _ = app
                .session
                .execute("notebook.create", &json!({ "preset": preset }));
        }
        app.session.commit_raw_stroke(
            PenSettings::fountain_pen(),
            vec![
                StrokeSample::from_xy_pressure(50.0, 50.0, 0.5),
                StrokeSample::from_xy_pressure(240.0, 120.0, 0.8),
            ],
        );

        for size in [Vec2::new(1280.0, 800.0), Vec2::new(840.0, 560.0)] {
            let m = run_home_frames(&mut app, size, 2);
            assert_eq!(m.card_rects.len(), 5);
            assert!(m.create_card_rect.is_some());
            for (i, a) in m.card_rects.iter().enumerate() {
                assert!(a.top() >= m.header_rect.bottom() - 0.5);
                assert!(a.width() >= 170.0 && a.height() >= 230.0);
                for b in m.card_rects.iter().skip(i + 1) {
                    assert!(
                        !a.intersects(*b),
                        "cards {a:?} and {b:?} overlapped at viewport {size:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn search_filter_matches_title_cover_and_paper_template() {
        let mut app = PaperCraftApp::default();
        let _ = app.session.execute(
            "notebook.create",
            &json!({ "preset": "EngineeringGrid", "title": "Physics Lab" }),
        );
        let _ = app.session.execute(
            "notebook.create",
            &json!({ "preset": "LectureCornell", "title": "World History" }),
        );

        assert_eq!(matching_notebook_indices(&app).len(), 3);

        app.view.library_search = "physics".to_string();
        assert_eq!(matching_notebook_indices(&app), vec![1]);

        app.view.library_search = "cornell".to_string();
        assert_eq!(matching_notebook_indices(&app), vec![2]);

        app.view.library_search = "nonexistent-book".to_string();
        assert!(matching_notebook_indices(&app).is_empty());

        let m = run_home_frames(&mut app, Vec2::new(1024.0, 720.0), 2);
        assert!(m.card_rects.is_empty());
        assert!(m.create_card_rect.is_none());
    }

    #[test]
    fn clicking_notebook_card_selects_and_opens_that_notebook_in_editor() {
        let mut app = PaperCraftApp::default();
        let _ = app.session.execute(
            "notebook.create",
            &json!({ "preset": "EngineeringGrid", "title": "Circuit Design" }),
        );
        let _ = app
            .session
            .execute("notebook.select", &json!({ "index": 0 }));
        assert_eq!(app.view.screen, crate::AppScreen::Home);
        assert_eq!(app.session.active_notebook, 0);

        let ctx = egui::Context::default();
        let target_slot = matching_notebook_indices(&app)
            .iter()
            .position(|&idx| idx == 1)
            .expect("second notebook should appear in home list");
        let mut target_card = Rect::NOTHING;
        for _ in 0..2 {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0))),
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                crate::theme::apply_light_visuals(ui.ctx());
                let m = show_inner(&mut app, ui);
                target_card = m.card_rects[target_slot];
            });
            out.drop_without_applying_deltas();
        }

        // Click the upper showcase/title area of the "Circuit Design" notebook card.
        let click_pos = pos2(target_card.center().x, target_card.top() + 56.0);
        for (pressed, time) in [(true, 0.1), (false, 0.2)] {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0))),
                time: Some(time),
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
            };
            let out = ctx.run_ui(raw, |ui| {
                crate::theme::apply_light_visuals(ui.ctx());
                let _ = show_inner(&mut app, ui);
            });
            out.drop_without_applying_deltas();
        }

        assert_eq!(app.view.screen, crate::AppScreen::Editor);
        assert_eq!(app.session.active_notebook, 1);
        assert_eq!(app.session.doc.title, "Circuit Design");
    }

    #[test]
    fn toolbar_read_only_button_replaces_library_return_and_toggles_lock() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        assert_eq!(app.view.screen, crate::AppScreen::Editor);
        assert!(!app.session.is_read_only());

        let ctx = egui::Context::default();
        let mut lock_btn_pos = None;
        let row_h = crate::icons::TOOLBAR_CONTROL_HEIGHT;
        for _ in 0..2 {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0))),
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                crate::theme::apply_light_visuals(ui.ctx());
                crate::toolbar::show(&mut app, ui);
            });
            // Locate the square 36x36 Read-Only lock button right of the left edge tab.
            let mut square_btns = Vec::new();
            fn find_left_squares(shape: &egui::Shape, row_h: f32, out: &mut Vec<Rect>) {
                match shape {
                    egui::Shape::Rect(rs)
                        if rs.rect.left() > 40.0
                            && rs.rect.left() < 120.0
                            && (rs.rect.width() - row_h).abs() <= 1.0
                            && (rs.rect.height() - row_h).abs() <= 1.0 =>
                    {
                        out.push(rs.rect);
                    }
                    egui::Shape::Vec(items) => {
                        for item in items {
                            find_left_squares(item, row_h, out);
                        }
                    }
                    _ => {}
                }
            }
            for clipped in &out.shapes {
                find_left_squares(&clipped.shape, row_h, &mut square_btns);
            }
            lock_btn_pos = square_btns
                .into_iter()
                .min_by(|a, b| a.left().total_cmp(&b.left()))
                .map(|r| r.center());
            out.drop_without_applying_deltas();
        }

        let lock_btn_pos =
            lock_btn_pos.expect("expected icon-only Read-Only button in editor toolbar");
        let click_lock = |t_base: f64, app: &mut PaperCraftApp| {
            for (pressed, time) in [(true, t_base), (false, t_base + 0.1)] {
                let raw = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0))),
                    time: Some(time),
                    events: vec![
                        egui::Event::PointerMoved(lock_btn_pos),
                        egui::Event::PointerButton {
                            pos: lock_btn_pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                };
                let out = ctx.run_ui(raw, |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    crate::toolbar::show(app, ui);
                });
                out.drop_without_applying_deltas();
            }
        };

        click_lock(0.1, &mut app);
        assert!(app.session.is_read_only());
        assert_eq!(app.view.screen, crate::AppScreen::Editor);

        // Read-Only now hides the chrome; the dedicated reveal-flow test covers
        // restoring it before using the lock button again.
        crate::toolbar::set_editor_read_only(&mut app, false);
        assert!(!app.session.is_read_only());
        assert_eq!(app.view.screen, crate::AppScreen::Editor);
    }

    #[test]
    fn header_height_matches_editor_toolbar_and_stays_stable() {
        let mut app = PaperCraftApp::default();
        let _ = app.session.execute(
            "notebook.create",
            &json!({ "preset": "EngineeringGrid", "title": "A" }),
        );
        let _ = app.session.execute(
            "notebook.create",
            &json!({
                "preset": "LectureCornell",
                "title": "Very Long Multi-Semester Differential Geometry Notebook Title"
            }),
        );

        let wide = Vec2::new(1920.0, 1080.0);
        let home_metrics = run_home_frames(&mut app, wide, 2);

        let run_toolbar = |app: &mut PaperCraftApp| -> Rect {
            let ctx = egui::Context::default();
            let mut tb_rect = Rect::NOTHING;
            for _ in 0..2 {
                let raw = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, wide)),
                    ..Default::default()
                };
                let out = ctx.run_ui(raw, |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    tb_rect = crate::toolbar::show_inner(app, ui);
                });
                out.drop_without_applying_deltas();
            }
            tb_rect
        };

        crate::open_notebook_in_editor(&mut app, 1);
        let short_tb = run_toolbar(&mut app);
        assert!(
            home_metrics.header_rect.height() >= 44.0 && home_metrics.header_rect.height() <= 56.0,
            "home header should match enlarged toolbar height, got {:.1}",
            home_metrics.header_rect.height()
        );
        assert!(
            (home_metrics.header_rect.height() - short_tb.height()).abs() <= 1.0,
            "home header ({:.1}) and editor toolbar ({:.1}) heights must match",
            home_metrics.header_rect.height(),
            short_tb.height()
        );

        crate::open_notebook_in_editor(&mut app, 2);
        app.view.zoom = 1.55;
        let long_tb = run_toolbar(&mut app);
        assert!((short_tb.height() - long_tb.height()).abs() <= 0.5);
    }

    #[test]
    fn home_grid_cards_keep_constant_size_across_filters_and_viewports() {
        let mut app = PaperCraftApp::default();
        let titles = [
            "Short",
            "Calculus and Linear Algebra Lecture Notes",
            "Lab Journal",
            "Quarterly Architecture Plan",
        ];
        for (i, title) in titles.iter().enumerate() {
            let preset = if i % 2 == 0 {
                NotebookPreset::EngineeringGrid
            } else {
                NotebookPreset::LectureCornell
            };
            let _ = app.session.execute(
                "notebook.create",
                &json!({ "preset": preset, "title": title }),
            );
        }

        for size in [Vec2::new(1280.0, 800.0), Vec2::new(840.0, 560.0)] {
            let m = run_home_frames(&mut app, size, 2);
            let create = m.create_card_rect.expect("create card visible");
            let expected_w = create.width();
            assert!(
                expected_w >= MIN_CARD_WIDTH - 0.5,
                "expected create card width >= {MIN_CARD_WIDTH}, got {expected_w} (rect={create:?}) at {size:?}"
            );
            assert!(
                (create.height() - CARD_HEIGHT).abs() <= 1.0,
                "expected create card height {CARD_HEIGHT}, got {} (rect={create:?}) at {size:?}",
                create.height()
            );
            for card in &m.card_rects {
                assert!(
                    (card.width() - expected_w).abs() <= 1.0,
                    "expected uniform card width {expected_w}, got {} at {size:?}",
                    card.width()
                );
                assert!(
                    (card.height() - CARD_HEIGHT).abs() <= 1.0,
                    "expected uniform card height {CARD_HEIGHT}, got {} at {size:?}",
                    card.height()
                );
            }
            let grid_budget = (m.content_rect.width() - SCROLLBAR_RESERVE).max(0.0);
            let cols = ((grid_budget + CARD_GAP) / (expected_w + CARD_GAP))
                .round()
                .max(1.0);
            let filled_w = cols * expected_w + (cols - 1.0) * CARD_GAP;
            assert!(
                (filled_w - grid_budget).abs() <= 2.0,
                "expected cards to fill grid budget edge-to-edge at {size:?}: filled={filled_w}, grid_budget={grid_budget}"
            );
        }

        let wide = Vec2::new(1280.0, 800.0);
        let full = run_home_frames(&mut app, wide, 2);
        app.view.library_search = "Short".to_string();
        let filtered = run_home_frames(&mut app, wide, 2);
        assert_eq!(filtered.card_rects.len(), 1);
        assert!((filtered.card_rects[0].width() - full.card_rects[0].width()).abs() <= 0.5);
        assert!((filtered.card_rects[0].height() - full.card_rects[0].height()).abs() <= 0.5);
        assert!((filtered.card_rects[0].left() - full.card_rects[0].left()).abs() <= 0.5);
    }

    #[test]
    fn trash_view_only_offers_restore_and_has_no_delete_button() {
        fn collect_text_rects(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
            match shape {
                egui::Shape::Text(text) => {
                    out.push((text.galley.text().to_string(), text.visual_bounding_rect()));
                }
                egui::Shape::Vec(items) => {
                    for s in items {
                        collect_text_rects(s, out);
                    }
                }
                _ => {}
            }
        }
        fn has_box_fill(shape: &egui::Shape, target: Rect, min_h: f32) -> bool {
            match shape {
                egui::Shape::Rect(r)
                    if r.rect.width() >= target.width() - 4.0
                        && r.rect.height() >= min_h
                        && r.rect.height() <= target.height() + 4.0
                        && (r.rect.top() - target.top()).abs() <= 4.0
                        && r.fill.a() > 0 =>
                {
                    true
                }
                egui::Shape::Vec(items) => items.iter().any(|s| has_box_fill(s, target, min_h)),
                _ => false,
            }
        }
        fn count_sync_dots(shape: &egui::Shape, fg: Color32, bounds: Rect) -> usize {
            match shape {
                egui::Shape::Circle(c)
                    if c.fill == fg
                        && (c.radius - INLINE_SYNC_DOT_SIZE * 0.5).abs() <= 0.5
                        && bounds.contains(c.center) =>
                {
                    1
                }
                egui::Shape::Vec(items) => items
                    .iter()
                    .map(|item| count_sync_dots(item, fg, bounds))
                    .sum(),
                _ => 0,
            }
        }

        let mut app = PaperCraftApp::default();
        app.session
            .execute(
                "notebook.create",
                &json!({ "preset": "SketchBlank", "title": "Sketchbook" }),
            )
            .unwrap();
        app.session
            .execute("notebook.delete", &json!({ "index": 1 }))
            .unwrap();
        assert_eq!(app.session.trashed_notebooks.len(), 1);

        app.view.library_show_trash = true;
        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 800.0);
        let mut text_rects = Vec::new();
        let mut last_shapes = Vec::new();
        let mut card_rect = Rect::NOTHING;
        let mut chevron_rect = Rect::NOTHING;
        let mut content_rect = Rect::NOTHING;
        for _ in 0..3 {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    let m = show_inner(&mut app, ui);
                    card_rect = m.card_rects[0];
                    chevron_rect = m.first_card_actions_rect;
                    content_rect = m.content_rect;
                },
            );
            text_rects.clear();
            for clipped in &out.shapes {
                collect_text_rects(&clipped.shape, &mut text_rects);
            }
            last_shapes = std::mem::take(&mut out.shapes);
            out.drop_without_applying_deltas();
        }

        let rendered: String = text_rects.iter().map(|(s, _)| format!("{s}\n")).collect();
        let caption_rect = Rect::from_min_max(
            pos2(
                card_rect.left(),
                card_rect.bottom() - NOTEBOOK_CAPTION_HEIGHT,
            ),
            card_rect.max,
        );
        let showcase_rect =
            Rect::from_min_max(card_rect.min, pos2(card_rect.right(), caption_rect.top()));
        let t = Tokens::light();
        let (_, sync_fg, _, _) =
            crate::account_modal::notebook_status_badge_style(EntitySyncStatus::LocalOnly, &t);

        assert!(
            (card_rect.height() - CARD_HEIGHT).abs() <= 0.5,
            "expected Trash card height {CARD_HEIGHT}, got {}",
            card_rect.height()
        );
        assert!(
            !last_shapes
                .iter()
                .any(|c| has_box_fill(&c.shape, card_rect, CARD_HEIGHT - 8.0)
                    || has_box_fill(&c.shape, caption_rect, 40.0)),
            "Trash card and caption must render borderless directly on panel background"
        );
        assert!(
            !text_rects
                .iter()
                .any(|(s, r)| s == "Sketchbook" && showcase_rect.contains(r.center())),
            "Trash cover artwork must not stamp title text over the cover"
        );
        assert!(
            text_rects
                .iter()
                .any(|(s, r)| s == "Sketchbook" && caption_rect.contains(r.center())),
            "expected Trash notebook title inside caption area, got:\n{rendered}"
        );
        assert!(
            text_rects
                .iter()
                .any(|(s, r)| caption_rect.contains(r.center())
                    && (s.contains("days left to restore")
                        || s.contains("day left to restore")
                        || s == "Expires today")),
            "expected expiration subtitle inside Trash caption, got:\n{rendered}"
        );
        assert!(
            chevron_rect.is_positive() && caption_rect.contains(chevron_rect.center()),
            "expected Trash caption chevron ({chevron_rect:?}) inside caption ({caption_rect:?})"
        );
        let sync_dots: usize = last_shapes
            .iter()
            .map(|c| count_sync_dots(&c.shape, sync_fg, caption_rect))
            .sum();
        assert_eq!(sync_dots, 0, "Trash cards must not draw a sync status dot");
        assert!(
            text_rects
                .iter()
                .any(|(s, r)| s == "Date" && content_rect.contains(r.center())),
            "expected Sort control ('Date') in Trash header, got:\n{rendered}"
        );
        assert!(
            !text_rects
                .iter()
                .any(|(s, r)| s == "New" && content_rect.contains(r.center())),
            "Trash header must not expose the New button"
        );
        assert!(
            rendered.contains("30 days"),
            "expected 30-day retention notice in Trash header, got:\n{rendered}"
        );
        assert!(
            !rendered.contains("Delete forever"),
            "Trash view must not expose permanent delete button, got:\n{rendered}"
        );
        assert!(
            !rendered.contains("remove it permanently"),
            "Trash subtitle must not mention manual permanent removal, got:\n{rendered}"
        );

        // Clicking the chevron opens the actions menu containing only Restore Notebook.
        let chevron_pos = chevron_rect.center();
        let mut menu_texts = Vec::new();
        for (time, events) in [
            (
                0.10,
                vec![
                    egui::Event::PointerMoved(chevron_pos),
                    egui::Event::PointerButton {
                        pos: chevron_pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            ),
            (
                0.14,
                vec![egui::Event::PointerButton {
                    pos: chevron_pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                }],
            ),
            (0.18, vec![]),
        ] {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    let _ = show_inner(&mut app, ui);
                },
            );
            menu_texts.clear();
            for clipped in &out.shapes {
                collect_text_rects(&clipped.shape, &mut menu_texts);
            }
            out.drop_without_applying_deltas();
        }
        let restore_rect = menu_texts
            .iter()
            .find(|(s, _)| s == "Restore Notebook")
            .map(|(_, r)| *r)
            .expect("expected Restore Notebook menu item in Trash chevron popup");
        assert!(
            !menu_texts.iter().any(|(s, _)| s.contains("Delete forever")),
            "Trash menu must not offer permanent deletion, got {menu_texts:?}"
        );

        // Clicking Restore Notebook returns the notebook to the active library.
        for (pressed, time) in [(true, 0.24), (false, 0.28)] {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                    time: Some(time),
                    events: vec![
                        egui::Event::PointerMoved(restore_rect.center()),
                        egui::Event::PointerButton {
                            pos: restore_rect.center(),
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
        assert!(app.session.trashed_notebooks.is_empty());
        assert!(!app.view.library_show_trash);
        assert!(
            app.session
                .notebooks
                .iter()
                .any(|nb| nb.title == "Sketchbook")
        );
    }

    #[test]
    fn trash_card_body_click_opens_restore_menu_and_restores() {
        fn collect_text_rects(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
            match shape {
                egui::Shape::Text(text) => {
                    out.push((text.galley.text().to_string(), text.visual_bounding_rect()));
                }
                egui::Shape::Vec(items) => {
                    for s in items {
                        collect_text_rects(s, out);
                    }
                }
                _ => {}
            }
        }

        let mut app = PaperCraftApp::default();
        app.session
            .execute("notebook.create", &json!({ "title": "Archived Notes" }))
            .unwrap();
        app.session
            .execute("notebook.delete", &json!({ "index": 1 }))
            .unwrap();
        app.view.library_show_trash = true;

        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 800.0);
        let mut card_rect = Rect::NOTHING;
        for _ in 0..2 {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    card_rect = show_inner(&mut app, ui).card_rects[0];
                },
            );
            out.drop_without_applying_deltas();
        }

        // Click the upper cover showcase region of the Trash card.
        let cover_pos = pos2(card_rect.center().x, card_rect.top() + 60.0);
        let mut menu_texts = Vec::new();
        for (time, events) in [
            (
                0.10,
                vec![
                    egui::Event::PointerMoved(cover_pos),
                    egui::Event::PointerButton {
                        pos: cover_pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            ),
            (
                0.14,
                vec![egui::Event::PointerButton {
                    pos: cover_pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                }],
            ),
            (0.18, vec![]),
        ] {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    let _ = show_inner(&mut app, ui);
                },
            );
            menu_texts.clear();
            for clipped in &out.shapes {
                collect_text_rects(&clipped.shape, &mut menu_texts);
            }
            out.drop_without_applying_deltas();
        }
        let restore_rect = menu_texts
            .iter()
            .find(|(s, _)| s == "Restore Notebook")
            .map(|(_, r)| *r)
            .expect("clicking Trash card body should open Restore Notebook menu");
        assert!(!menu_texts.iter().any(|(s, _)| s.contains("Delete forever")));

        for (pressed, time) in [(true, 0.24), (false, 0.28)] {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                    time: Some(time),
                    events: vec![
                        egui::Event::PointerMoved(restore_rect.center()),
                        egui::Event::PointerButton {
                            pos: restore_rect.center(),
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
        assert!(app.session.trashed_notebooks.is_empty());
        assert!(
            app.session
                .notebooks
                .iter()
                .any(|nb| nb.title == "Archived Notes")
        );
    }

    #[test]
    fn trash_list_view_matches_library_rows_and_restores_across_widths() {
        fn collect_text_rects(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
            match shape {
                egui::Shape::Text(text) => {
                    out.push((text.galley.text().to_string(), text.visual_bounding_rect()));
                }
                egui::Shape::Vec(items) => {
                    for s in items {
                        collect_text_rects(s, out);
                    }
                }
                _ => {}
            }
        }
        fn count_sync_dots(shape: &egui::Shape, fg: Color32, bounds: Rect) -> usize {
            match shape {
                egui::Shape::Circle(c)
                    if c.fill == fg
                        && (c.radius - INLINE_SYNC_DOT_SIZE * 0.5).abs() <= 0.5
                        && bounds.contains(c.center) =>
                {
                    1
                }
                egui::Shape::Vec(items) => items
                    .iter()
                    .map(|item| count_sync_dots(item, fg, bounds))
                    .sum(),
                _ => 0,
            }
        }

        let mut app = PaperCraftApp::default();
        app.session
            .execute(
                "notebook.create",
                &json!({ "title": "Studio Sketch", "tags": ["art"] }),
            )
            .unwrap();
        app.session
            .execute("notebook.delete", &json!({ "index": 1 }))
            .unwrap();
        app.session.prefs.library_view_mode = LibraryViewMode::List;
        app.view.library_show_trash = true;

        let t = Tokens::light();
        let (_, sync_fg, _, _) =
            crate::account_modal::notebook_status_badge_style(EntitySyncStatus::LocalOnly, &t);

        // Wide Trash list row: 64px height, no sync dot, tag chip, expiration subtitle, inline Restore pill.
        let wide_ctx = egui::Context::default();
        let wide_vp = Vec2::new(1280.0, 800.0);
        let mut wide_row = Rect::NOTHING;
        let mut wide_texts = Vec::new();
        let mut wide_shapes = Vec::new();
        for _ in 0..2 {
            let mut out = wide_ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, wide_vp)),
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    wide_row = show_inner(&mut app, ui).card_rects[0];
                },
            );
            wide_texts.clear();
            for c in &out.shapes {
                collect_text_rects(&c.shape, &mut wide_texts);
            }
            wide_shapes = std::mem::take(&mut out.shapes);
            out.drop_without_applying_deltas();
        }
        assert!(
            (wide_row.height() - 64.0).abs() <= 0.5,
            "expected Trash list row height 64px, got {}",
            wide_row.height()
        );
        let wide_dots: usize = wide_shapes
            .iter()
            .map(|c| count_sync_dots(&c.shape, sync_fg, wide_row))
            .sum();
        assert_eq!(wide_dots, 0, "Trash list row must not draw a sync dot");
        assert!(
            wide_texts
                .iter()
                .any(|(s, r)| s == "#art" && wide_row.contains(r.center()))
        );
        assert!(wide_texts.iter().any(|(s, r)| wide_row.contains(r.center())
            && (s.contains("days left to restore")
                || s.contains("day left to restore")
                || s.contains("Expires today"))));
        let restore_pill_rect = wide_texts
            .iter()
            .find(|(s, r)| s == "Restore" && wide_row.contains(r.center()))
            .map(|(_, r)| *r)
            .expect("expected inline Restore pill on wide Trash list row");

        // Clicking inline Restore pill restores the notebook directly.
        for (pressed, time) in [(true, 0.1), (false, 0.15)] {
            let out = wide_ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, wide_vp)),
                    time: Some(time),
                    events: vec![
                        egui::Event::PointerMoved(restore_pill_rect.center()),
                        egui::Event::PointerButton {
                            pos: restore_pill_rect.center(),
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
        assert!(app.session.trashed_notebooks.is_empty());
        assert!(!app.view.library_show_trash);

        // Compact Trash list row (< 460px): hides inline Restore pill, keeps three-dot menu & Sort control.
        let restored_idx = app
            .session
            .notebooks
            .iter()
            .position(|n| n.title == "Studio Sketch")
            .unwrap();
        app.session
            .execute("notebook.delete", &json!({ "index": restored_idx }))
            .unwrap();
        app.view.library_show_trash = true;
        let compact_ctx = egui::Context::default();
        let compact_vp = Vec2::new(400.0, 700.0);
        let mut compact_row = Rect::NOTHING;
        let mut compact_texts = Vec::new();
        for _ in 0..2 {
            let out = compact_ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, compact_vp)),
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    compact_row = show_inner(&mut app, ui).card_rects[0];
                },
            );
            compact_texts.clear();
            for c in &out.shapes {
                collect_text_rects(&c.shape, &mut compact_texts);
            }
            out.drop_without_applying_deltas();
        }
        assert!(
            !compact_texts
                .iter()
                .any(|(s, r)| s == "Restore" && compact_row.contains(r.center())),
            "compact Trash list row should hide inline Restore pill"
        );
        assert!(
            compact_texts.iter().any(|(s, _)| s == "Date"),
            "compact Trash view should still render Sort control in utility bar"
        );

        let more_pos = pos2(compact_row.right() - 12.0 - 13.0, compact_row.center().y);
        let mut menu_texts = Vec::new();
        for (time, events) in [
            (
                0.10,
                vec![
                    egui::Event::PointerMoved(more_pos),
                    egui::Event::PointerButton {
                        pos: more_pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            ),
            (
                0.14,
                vec![egui::Event::PointerButton {
                    pos: more_pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                }],
            ),
            (0.18, vec![]),
        ] {
            let out = compact_ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, compact_vp)),
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    let _ = show_inner(&mut app, ui);
                },
            );
            menu_texts.clear();
            for c in &out.shapes {
                collect_text_rects(&c.shape, &mut menu_texts);
            }
            out.drop_without_applying_deltas();
        }
        let restore_item = menu_texts
            .iter()
            .find(|(s, _)| s == "Restore Notebook")
            .map(|(_, r)| *r)
            .expect("compact Trash list three-dot menu must offer Restore Notebook");
        assert!(!menu_texts.iter().any(|(s, _)| s.contains("Delete forever")));

        for (pressed, time) in [(true, 0.24), (false, 0.28)] {
            let out = compact_ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, compact_vp)),
                    time: Some(time),
                    events: vec![
                        egui::Event::PointerMoved(restore_item.center()),
                        egui::Event::PointerButton {
                            pos: restore_item.center(),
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
        assert!(app.session.trashed_notebooks.is_empty());
    }

    #[test]
    fn trash_sorting_and_extended_search_work_deterministically() {
        let mut app = PaperCraftApp::default();
        app.session
            .execute(
                "notebook.create",
                &json!({
                    "title": "Charlie Notes",
                    "preset": "EngineeringGrid",
                    "folder_path": "Work/Ops",
                    "tags": ["infra"],
                }),
            )
            .unwrap();
        app.session
            .execute(
                "notebook.create",
                &json!({
                    "title": "Alpha Manual",
                    "preset": "SketchBlank",
                    "folder_path": "School/Bio",
                    "tags": ["exam"],
                }),
            )
            .unwrap();
        app.session
            .execute(
                "notebook.create",
                &json!({
                    "title": "Beta Cornell",
                    "preset": "LectureCornell",
                    "folder_path": "Personal",
                    "tags": ["reading"],
                }),
            )
            .unwrap();
        // Mark Alpha Manual as PDF-backed so Type sort separates it from plain notebooks.
        let alpha_idx = app
            .session
            .notebooks
            .iter()
            .position(|d| d.title == "Alpha Manual")
            .unwrap();
        Arc::make_mut(&mut app.session.notebooks[alpha_idx]).pdf_backdrop =
            Some(papercraft_doc::PdfPageBackdrop {
                pdf_index: 0,
                page_index: 0,
            });
        for title in ["Charlie Notes", "Alpha Manual", "Beta Cornell"] {
            let idx = app
                .session
                .notebooks
                .iter()
                .position(|d| d.title == title)
                .unwrap();
            app.session
                .execute("notebook.delete", &json!({ "index": idx }))
                .unwrap();
        }
        // Assign distinct deletion timestamps so Date sort order is strictly deterministic.
        for entry in &mut app.session.trashed_notebooks {
            entry.deleted_at_ms = match entry.doc.title.as_str() {
                "Charlie Notes" => 1_000,
                "Alpha Manual" => 3_000,
                "Beta Cornell" => 2_000,
                _ => 0,
            };
        }
        let ordered = |app: &PaperCraftApp| -> Vec<String> {
            matching_trash_indices(app)
                .into_iter()
                .map(|i| app.session.trashed_notebooks[i].doc.title.clone())
                .collect()
        };

        app.session.prefs.library_sort_by = LibrarySortBy::ModifiedDate;
        app.session.prefs.library_sort_ascending = false;
        assert_eq!(
            ordered(&app),
            vec!["Alpha Manual", "Beta Cornell", "Charlie Notes"]
        );
        app.session.prefs.library_sort_ascending = true;
        assert_eq!(
            ordered(&app),
            vec!["Charlie Notes", "Beta Cornell", "Alpha Manual"]
        );

        app.session.prefs.library_sort_by = LibrarySortBy::Name;
        app.session.prefs.library_sort_ascending = true;
        assert_eq!(
            ordered(&app),
            vec!["Alpha Manual", "Beta Cornell", "Charlie Notes"]
        );
        app.session.prefs.library_sort_ascending = false;
        assert_eq!(
            ordered(&app),
            vec!["Charlie Notes", "Beta Cornell", "Alpha Manual"]
        );

        app.session.prefs.library_sort_by = LibrarySortBy::Type;
        app.session.prefs.library_sort_ascending = true;
        assert_eq!(
            ordered(&app),
            vec!["Charlie Notes", "Beta Cornell", "Alpha Manual"]
        );
        app.session.prefs.library_sort_ascending = false;
        assert_eq!(
            ordered(&app),
            vec!["Alpha Manual", "Beta Cornell", "Charlie Notes"]
        );

        // Extended search matches title, folder path, paper template, and tag.
        app.view.library_search = "bio".to_string();
        assert_eq!(ordered(&app), vec!["Alpha Manual"]);
        app.view.library_search = "cornell".to_string();
        assert_eq!(ordered(&app), vec!["Beta Cornell"]);
        app.view.library_search = "infra".to_string();
        assert_eq!(ordered(&app), vec!["Charlie Notes"]);
        app.view.library_search = "nonexistent".to_string();
        assert!(ordered(&app).is_empty());
    }

    #[test]
    fn trash_cards_adapt_aspect_ratios_and_render_cover_annotations_in_light_and_dark() {
        let mut app = PaperCraftApp::default();
        for (title, cover, w, h) in [
            ("Portrait Trash", "RisographArch", 1200, 1600),
            ("Square Trash", "SunburstWaves", 1400, 1400),
            ("Landscape Trash", "BlueprintGrid", 1920, 1080),
        ] {
            app.session
                .execute(
                    "notebook.create",
                    &json!({ "title": title, "cover": cover, "width": w, "height": h }),
                )
                .unwrap();
        }
        // Add an annotation directly on Page 1 (Cover) of Portrait Trash before deleting.
        let p_idx = app
            .session
            .notebooks
            .iter()
            .position(|d| d.title == "Portrait Trash")
            .unwrap();
        let mut annotated = (*app.session.notebooks[p_idx]).clone();
        annotated.sync_active_to_pages();
        let sid = annotated.alloc_stroke_id();
        if let Some(cover_page) = annotated.pages.get_mut(0) {
            cover_page.is_cover = true;
            cover_page
                .strokes
                .push(Arc::new(papercraft_doc::InkStroke::new(
                    sid,
                    papercraft_doc::PenSettings::ball_pen(),
                    vec![papercraft_doc::StrokeSample::from_xy_pressure(
                        100.0, 120.0, 0.7,
                    )],
                    vec![papercraft_doc::StrokeSample::from_xy_pressure(
                        240.0, 180.0, 0.7,
                    )],
                )));
        }
        app.session.notebooks[p_idx] = Arc::new(annotated);

        for title in ["Portrait Trash", "Square Trash", "Landscape Trash"] {
            let idx = app
                .session
                .notebooks
                .iter()
                .position(|d| d.title == title)
                .unwrap();
            app.session
                .execute("notebook.delete", &json!({ "index": idx }))
                .unwrap();
        }
        app.view.library_show_trash = true;

        let ctx = egui::Context::default();
        let vp = Vec2::new(1280.0, 900.0);
        for theme in [
            papercraft_doc::UiTheme::Light,
            papercraft_doc::UiTheme::Dark,
        ] {
            app.session.prefs.theme = theme;
            let mut card_rects = Vec::new();
            for _ in 0..2 {
                let out = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vp)),
                        ..Default::default()
                    },
                    |ui| {
                        crate::theme::apply_visuals(ui.ctx(), theme);
                        card_rects = show_inner(&mut app, ui).card_rects;
                    },
                );
                out.drop_without_applying_deltas();
            }
            assert_eq!(card_rects.len(), 3);
            for rect in &card_rects {
                assert!((rect.height() - CARD_HEIGHT).abs() <= 0.5);
            }
            let showcase = Rect::from_min_max(
                card_rects[0].min,
                pos2(
                    card_rects[0].right(),
                    card_rects[0].bottom() - NOTEBOOK_CAPTION_HEIGHT - 6.0,
                ),
            );
            let p =
                crate::cover_art::adaptive_notebook_cover_rect(showcase, (1200, 1600), true, 0.0);
            let s =
                crate::cover_art::adaptive_notebook_cover_rect(showcase, (1400, 1400), true, 0.0);
            let l =
                crate::cover_art::adaptive_notebook_cover_rect(showcase, (1920, 1080), true, 0.0);
            assert!(p.height() > p.width());
            assert!((s.width() - s.height()).abs() <= 2.0);
            assert!(l.width() > l.height());
        }
    }

    #[test]
    fn folders_favorites_tags_sorting_and_list_view_work_in_home_library() {
        let mut app = PaperCraftApp::default();
        let _ = app.session.execute(
            "notebook.create",
            &json!({
                "title": "Zeta Notes",
                "folder_path": "School/Math",
                "favorite": true,
                "tags": ["calculus"],
            }),
        );
        let _ = app.session.execute(
            "notebook.create",
            &json!({
                "title": "Alpha Notes",
                "folder_path": "Work",
                "tags": ["planning"],
            }),
        );

        // Opening "School" renders its "Math" subfolder tile and direct notebooks; searching
        // inside "School" searches all nested subfolders too.
        crate::library_folders::set_scope(&mut app, LibraryScope::Folder("School".to_string()));
        assert!(matching_notebook_indices(&app).is_empty());
        let school_metrics = run_home_frames(&mut app, Vec2::new(1280.0, 800.0), 2);
        assert_eq!(school_metrics.folder_tile_rects.len(), 1);
        app.view.library_search = "zeta".to_string();
        assert_eq!(matching_notebook_indices(&app), vec![1]);
        app.view.library_search.clear();

        crate::library_folders::set_scope(
            &mut app,
            LibraryScope::Folder("School/Math".to_string()),
        );
        assert_eq!(matching_notebook_indices(&app), vec![1]);

        crate::library_folders::set_scope(&mut app, LibraryScope::Unfiled);
        assert_eq!(matching_notebook_indices(&app), vec![0]);

        crate::library_folders::set_scope(&mut app, LibraryScope::Favorites);
        assert_eq!(matching_notebook_indices(&app), vec![1]);

        crate::library_folders::set_scope(&mut app, LibraryScope::Tag("planning".to_string()));
        assert_eq!(matching_notebook_indices(&app), vec![2]);

        crate::library_folders::set_scope(&mut app, LibraryScope::All);
        let _ = app.session.execute(
            "library.setViewPrefs",
            &json!({
                "view_mode": "list",
                "sort_by": "name",
                "sort_ascending": true,
            }),
        );
        // Root Library only shows unfiled notebooks below Folders so filed notebooks are not duplicated.
        assert_eq!(matching_notebook_indices(&app), vec![0]);
        let root_m = run_home_frames(&mut app, Vec2::new(1100.0, 720.0), 2);
        assert_eq!(root_m.folder_tile_rects.len(), 2);
        assert_eq!(root_m.card_rects.len(), 1);
        assert!(root_m.create_card_rect.is_some());

        // Searching from Library searches across all folders and preserves sorting.
        app.view.library_search = "notes".to_string();
        let sorted = matching_notebook_indices(&app);
        let sorted_titles: Vec<&str> = sorted
            .iter()
            .map(|&idx| app.session.notebooks[idx].title.as_str())
            .collect();
        assert_eq!(
            sorted_titles,
            vec!["Zeta Notes", "Alpha Notes", "Quick Notes"]
        );

        let m = run_home_frames(&mut app, Vec2::new(1100.0, 720.0), 2);
        assert_eq!(m.card_rects.len(), 3);
        app.view.library_search.clear();
    }

    #[test]
    fn favorites_always_sort_first_in_sequence_across_sort_modes_and_toggles() {
        let mut app = PaperCraftApp::default();
        let _ = app
            .session
            .execute("notebook.create", &json!({ "title": "Alpha Book" }));
        let _ = app
            .session
            .execute("notebook.create", &json!({ "title": "Beta Book" }));
        let _ = app
            .session
            .execute("notebook.create", &json!({ "title": "Charlie Book" }));

        {
            let nb0 = std::sync::Arc::make_mut(&mut app.session.notebooks[0]);
            nb0.title = "Delta Book".to_string();
            nb0.favorite = false;
            nb0.created_at_ms = 4_000;
            nb0.updated_at_ms = 4_000;

            let nb1 = std::sync::Arc::make_mut(&mut app.session.notebooks[1]);
            nb1.favorite = true;
            nb1.created_at_ms = 2_000;
            nb1.updated_at_ms = 2_000;

            let nb2 = std::sync::Arc::make_mut(&mut app.session.notebooks[2]);
            nb2.favorite = false;
            nb2.created_at_ms = 1_000;
            nb2.updated_at_ms = 1_000;

            let nb3 = std::sync::Arc::make_mut(&mut app.session.notebooks[3]);
            nb3.favorite = false;
            nb3.created_at_ms = 3_000;
            nb3.updated_at_ms = 3_000;

            app.session.doc =
                std::sync::Arc::clone(&app.session.notebooks[app.session.active_notebook]);
        }

        let ordered_titles = |app: &PaperCraftApp| -> Vec<String> {
            matching_notebook_indices(app)
                .into_iter()
                .map(|idx| app.session.notebooks[idx].title.clone())
                .collect()
        };

        // Default ModifiedDate (Newest): existing favorite ranks ahead of newer non-favorite.
        assert_eq!(
            ordered_titles(&app),
            vec!["Alpha Book", "Delta Book", "Charlie Book", "Beta Book"]
        );

        // Favoriting "Beta Book" places both favorites first in sequence.
        app.session
            .execute(
                "notebook.setMetadata",
                &json!({ "index": 2, "favorite": true }),
            )
            .expect("favoriting Beta Book should succeed");
        assert_eq!(
            ordered_titles(&app),
            vec!["Beta Book", "Alpha Book", "Delta Book", "Charlie Book"]
        );

        // Modifying a non-favorite newer than all favorites never pushes favorites down.
        let newer_ts = app.session.notebooks[2]
            .updated_at_ms
            .saturating_add(10_000);
        std::sync::Arc::make_mut(&mut app.session.notebooks[0]).updated_at_ms = newer_ts;
        assert_eq!(
            ordered_titles(&app),
            vec!["Beta Book", "Alpha Book", "Delta Book", "Charlie Book"]
        );

        // Unfavoriting "Beta Book" moves it behind the remaining favorite (and Delta Book keeps its newer timestamp).
        app.session
            .execute(
                "notebook.setMetadata",
                &json!({ "index": 2, "favorite": false }),
            )
            .expect("unfavoriting Beta Book should succeed");
        assert_eq!(
            ordered_titles(&app),
            vec!["Alpha Book", "Delta Book", "Beta Book", "Charlie Book"]
        );

        // Set distinct timestamps to verify every sort mode and direction keeps favorites first.
        {
            let nb0 = std::sync::Arc::make_mut(&mut app.session.notebooks[0]);
            nb0.updated_at_ms = 6_000;
            let nb2 = std::sync::Arc::make_mut(&mut app.session.notebooks[2]);
            nb2.favorite = true;
            nb2.updated_at_ms = 5_000;
            app.session.doc =
                std::sync::Arc::clone(&app.session.notebooks[app.session.active_notebook]);
        }

        let expected_orders = [
            (
                "modified_date",
                false,
                vec!["Beta Book", "Alpha Book", "Delta Book", "Charlie Book"],
            ),
            (
                "modified_date",
                true,
                vec!["Alpha Book", "Beta Book", "Charlie Book", "Delta Book"],
            ),
            (
                "created_date",
                false,
                vec!["Alpha Book", "Beta Book", "Delta Book", "Charlie Book"],
            ),
            (
                "created_date",
                true,
                vec!["Beta Book", "Alpha Book", "Charlie Book", "Delta Book"],
            ),
            (
                "name",
                true,
                vec!["Alpha Book", "Beta Book", "Charlie Book", "Delta Book"],
            ),
            (
                "name",
                false,
                vec!["Beta Book", "Alpha Book", "Delta Book", "Charlie Book"],
            ),
        ];

        for (sort_by, sort_ascending, expected) in expected_orders {
            app.session
                .execute(
                    "library.setViewPrefs",
                    &json!({ "sort_by": sort_by, "sort_ascending": sort_ascending }),
                )
                .expect("setting sort prefs should succeed");
            assert_eq!(
                ordered_titles(&app),
                expected,
                "mismatch for sort_by={sort_by}, sort_ascending={sort_ascending}"
            );
        }
    }

    #[test]
    fn home_grid_auto_layout_expands_columns_and_centers_symmetrically_on_wide_screens() {
        let mut app = PaperCraftApp::default();
        for i in 0..6 {
            let _ = app.session.execute(
                "notebook.create",
                &json!({ "preset": "EverydayLined", "title": format!("Book {i}") }),
            );
        }

        // At 1920px wide with the 280px Library sidebar: 6 columns fit in the 1640px content area.
        let full_hd = Vec2::new(1920.0, 1080.0);
        let m_hd = run_home_frames(&mut app, full_hd, 2);
        let sidebar_hd = m_hd
            .sidebar_rect
            .expect("sidebar must be visible on wide screen");
        assert!((sidebar_hd.width() - crate::STANDARD_SIDEBAR_WIDTH).abs() <= 0.5);
        assert_eq!(m_hd.card_rects.len(), 7);
        let row1_y = m_hd.card_rects[0].top();
        let row1_count = m_hd
            .card_rects
            .iter()
            .filter(|r| (r.top() - row1_y).abs() <= 1.0)
            .count();
        assert_eq!(
            row1_count, 6,
            "expected 6 cards in row 1 at 1920px beside sidebar, got {row1_count}"
        );
        let left_margin = m_hd.content_rect.left() - sidebar_hd.right();
        let right_margin = full_hd.x - m_hd.content_rect.right();
        assert!(
            (left_margin - right_margin).abs() <= 1.5,
            "expected symmetric centering beside sidebar at 1920px: left={left_margin}, right={right_margin}"
        );

        // At 1600px wide: 5 fluid columns fill the content budget cleanly without wasted side voids.
        let wide_1600 = Vec2::new(1600.0, 900.0);
        let m_1600 = run_home_frames(&mut app, wide_1600, 2);
        let sidebar_1600 = m_1600
            .sidebar_rect
            .expect("sidebar must be visible at 1600px");
        let left_1600 = m_1600.content_rect.left() - sidebar_1600.right();
        let right_1600 = wide_1600.x - m_1600.content_rect.right();
        assert!(
            left_1600 >= MIN_SIDE_PAD - 0.5,
            "expected left side_pad >= {MIN_SIDE_PAD}, got {left_1600}"
        );
        assert!(
            (left_1600 - right_1600).abs() <= 1.5,
            "expected symmetric margins at 1600px: left={left_1600}, right={right_1600}"
        );
        let row1_y_1600 = m_1600.card_rects[0].top();
        let row1_count_1600 = m_1600
            .card_rects
            .iter()
            .filter(|r| (r.top() - row1_y_1600).abs() <= 1.0)
            .count();
        assert_eq!(
            row1_count_1600, 5,
            "expected 5 columns in row 1 at 1600x900, got {row1_count_1600}"
        );
        let card_w_1600 = m_1600.card_rects[0].width();
        assert!(
            card_w_1600 >= MIN_CARD_WIDTH - 0.5,
            "expected expanded card width >= {MIN_CARD_WIDTH} at 1600x900, got {card_w_1600}"
        );
        let grid_budget_1600 = (m_1600.content_rect.width() - SCROLLBAR_RESERVE).max(0.0);
        let row1_span_1600 =
            row1_count_1600 as f32 * card_w_1600 + (row1_count_1600 - 1) as f32 * CARD_GAP;
        assert!(
            (row1_span_1600 - grid_budget_1600).abs() <= 2.0,
            "expected 5 cards + gaps to fill grid budget edge-to-edge: span={row1_span_1600}, grid_budget={grid_budget_1600}"
        );

        // Narrow viewport (480px) collapses sidebar into Browse menu and wraps cleanly.
        let narrow = Vec2::new(480.0, 640.0);
        let m_narrow = run_home_frames(&mut app, narrow, 2);
        assert!(m_narrow.sidebar_rect.is_none());
        assert!(m_narrow.content_rect.left() >= 0.0);
        assert!(m_narrow.content_rect.right() <= narrow.x + 0.5);
        assert!(m_narrow.content_rect.width() >= 400.0);

        assert_home_overlay_settings_responsive(&mut app);
    }

    #[test]
    fn home_library_grid_uses_two_columns_on_phone_widths() {
        let mut app = PaperCraftApp::default();
        for path in ["Alpha", "Beta"] {
            let _ = app
                .session
                .execute("library.folder.create", &json!({ "path": path }));
        }
        for title in ["First Book", "Second Book"] {
            let _ = app
                .session
                .execute("notebook.create", &json!({ "title": title }));
        }
        let notebook_count = app.session.notebooks.len();

        for width in [320.0, 360.0, 390.0, 412.0, 480.0, 540.0] {
            let m = run_home_frames(&mut app, Vec2::new(width, 844.0), 2);
            let size = Vec2::new(width, 844.0);

            assert_eq!(m.folder_tile_rects.len(), 2, "folders at {size:?}");
            let (f0, f1) = (m.folder_tile_rects[0], m.folder_tile_rects[1]);
            assert!(
                (f0.top() - f1.top()).abs() <= 1.0 && f0.right() < f1.left(),
                "expected two side-by-side folder tiles at {size:?}: {f0:?}, {f1:?}"
            );

            assert!(
                m.card_rects.len() >= 3 && m.card_rects.len() == notebook_count,
                "notebooks at {size:?}: expected {notebook_count}, got {}",
                m.card_rects.len()
            );
            let (c0, c1, c2) = (m.card_rects[0], m.card_rects[1], m.card_rects[2]);
            assert!(
                (c0.top() - c1.top()).abs() <= 1.0 && c0.right() < c1.left(),
                "expected two side-by-side notebook cards at {size:?}: {c0:?}, {c1:?}"
            );
            assert!(
                c2.top() >= c0.bottom(),
                "third notebook should wrap to the next row at {size:?}"
            );
        }
    }

    fn assert_home_overlay_settings_responsive(app: &mut PaperCraftApp) {
        // Responsive check when Settings drawer overlays Home:
        // Opening Settings slides over the right edge without squeezing or reflowing the library grid.
        let m_880_closed = run_home_frames(app, Vec2::new(880.0, 640.0), 4);
        app.view.inspector_open = true;
        let m_940 = run_home_frames(app, Vec2::new(940.0, 640.0), 4);
        assert!(m_940.sidebar_rect.is_some());
        assert!((m_940.sidebar_rect.unwrap().width() - crate::STANDARD_SIDEBAR_WIDTH).abs() <= 0.5);
        assert!(m_940.drawer_rect.is_some());
        assert!(m_940.content_rect.width() >= 220.0);

        let m_880 = run_home_frames(app, Vec2::new(880.0, 640.0), 4);
        assert!(m_880.drawer_rect.is_some());
        assert!(
            (m_880.content_rect.width() - m_880_closed.content_rect.width()).abs() <= 0.5,
            "overlay Settings drawer at 880px should not squeeze or reflow the library grid"
        );
        assert!(m_880.content_rect.width() >= 420.0);

        let m_480_settings = run_home_frames(app, Vec2::new(480.0, 640.0), 4);
        assert!(m_480_settings.sidebar_rect.is_none());
        assert!(m_480_settings.drawer_rect.is_some());
        assert!(m_480_settings.header_rect.right() <= 480.5);
        assert!(m_480_settings.content_rect.right() <= 480.5);
        assert!(m_480_settings.drawer_rect.unwrap().right() <= 480.5);
    }

    #[test]
    fn library_new_button_has_accent_fill_and_sort_combo_matches_compact_toggle() {
        fn collect_texts(shape: &egui::Shape, target: &str, out: &mut Vec<Rect>) {
            match shape {
                egui::Shape::Text(text) if text.galley.text() == target => {
                    out.push(text.visual_bounding_rect());
                }
                egui::Shape::Vec(items) => {
                    for item in items {
                        collect_texts(item, target, out);
                    }
                }
                _ => {}
            }
        }
        fn has_accent_squircle(shape: &egui::Shape, center: Pos2, accent: Color32) -> bool {
            match shape {
                egui::Shape::Path(path)
                    if path.closed
                        && path.fill == accent
                        && (path.visual_bounding_rect().height() - UTILITY_BAR_ROW_HEIGHT)
                            .abs()
                            <= 1.0
                        && path.visual_bounding_rect().contains(center) =>
                {
                    true
                }
                egui::Shape::Vec(items) => items
                    .iter()
                    .any(|item| has_accent_squircle(item, center, accent)),
                _ => false,
            }
        }
        fn has_filled_combo_frame(shape: &egui::Shape, center: Pos2, fill: Color32) -> bool {
            match shape {
                egui::Shape::Rect(rect)
                    if rect.fill == fill
                        && (rect.rect.height() - UTILITY_BAR_ROW_HEIGHT).abs() <= 1.0
                        && (100.0..=140.0).contains(&rect.rect.width())
                        && rect.rect.contains(center) =>
                {
                    true
                }
                egui::Shape::Vec(items) => items
                    .iter()
                    .any(|item| has_filled_combo_frame(item, center, fill)),
                _ => false,
            }
        }

        let mut app = PaperCraftApp::default();
        app.session.prefs.theme = papercraft_doc::UiTheme::Light;
        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 800.0);
        let mut shapes = Vec::new();
        for _ in 0..3 {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    let _ = show_inner(&mut app, ui);
                },
            );
            shapes = out.shapes.clone();
            out.drop_without_applying_deltas();
        }

        let t = Tokens::for_prefs(&app.session.prefs);
        let (mut new_rects, mut date_rects) = (Vec::new(), Vec::new());
        for clipped in &shapes {
            collect_texts(&clipped.shape, "New", &mut new_rects);
            collect_texts(&clipped.shape, "Date", &mut date_rects);
        }
        let new_center = new_rects
            .iter()
            .min_by(|a, b| a.top().total_cmp(&b.top()))
            .expect("header New button label")
            .center();
        let date_center = date_rects.first().expect("sort combo label").center();

        assert!(
            shapes
                .iter()
                .any(|c| has_accent_squircle(&c.shape, new_center, t.primary_btn_bg)),
            "New button must be filled with the theme primary button color"
        );
        assert!(
            !shapes
                .iter()
                .any(|c| has_filled_combo_frame(&c.shape, date_center, t.field_bg)),
            "sort combo must use the compact button styling (transparent rest fill)"
        );
    }

    #[test]
    fn home_utility_controls_share_uniform_36px_height_and_baseline() {
        let mut app = PaperCraftApp::default();
        let ctx = egui::Context::default();
        let mut bar_row_rect = Rect::NOTHING;
        let mut shapes = Vec::new();

        for _ in 0..2 {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0))),
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                crate::theme::apply_visuals(ui.ctx(), papercraft_doc::UiTheme::Light);
                let t = Tokens::light();
                let mut clicks = SectionHeaderClicks::default();
                bar_row_rect = ui
                    .horizontal(|ui| {
                        ui.set_height(UTILITY_BAR_ROW_HEIGHT);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            draw_add_to_library_button(ui, true, &t, &mut clicks);
                            draw_library_view_controls_rtl(&mut app, ui, false, &t);
                        });
                    })
                    .response
                    .rect;
            });
            shapes = out.shapes.clone();
            out.drop_without_applying_deltas();
        }

        assert!(
            (bar_row_rect.height() - UTILITY_BAR_ROW_HEIGHT).abs() <= 1.0,
            "expected {UTILITY_BAR_ROW_HEIGHT}px uniform bar height, got {}",
            bar_row_rect.height()
        );
        let mut control_rects = Vec::new();
        fn collect_squircles(shape: &egui::Shape, h: f32, out: &mut Vec<Rect>) {
            match shape {
                egui::Shape::Path(path) if path.closed => {
                    let r = path.visual_bounding_rect();
                    if (r.height() - h).abs() <= 1.0 {
                        out.push(r);
                    }
                }
                egui::Shape::Vec(items) => {
                    for item in items {
                        collect_squircles(item, h, out);
                    }
                }
                _ => {}
            }
        }
        for cs in &shapes {
            collect_squircles(&cs.shape, UTILITY_BAR_ROW_HEIGHT, &mut control_rects);
        }
        assert_eq!(
            control_rects.len(),
            1,
            "expected only the primary + New button to paint a filled/outlined squircle at rest (sort dropdown and grid/list toggle stay borderless and transparent), got {control_rects:?}"
        );
        for r in &control_rects {
            assert!(
                (r.center().y - bar_row_rect.center().y).abs() <= 0.5,
                "expected control ({r:?}) vertically centered in bar row ({bar_row_rect:?})"
            );
        }

        // Verify the open sort dropdown keeps the trigger borderless/transparent and shows
        // Type / Date / Name with the active row highlighted.
        let mut date_info = None;
        fn find_label(shape: &egui::Shape, label: &str, out: &mut Option<(Rect, Color32)>) {
            match shape {
                egui::Shape::Text(text) if text.galley.text() == label => {
                    let color = text.override_text_color.unwrap_or(text.fallback_color);
                    *out = Some((text.visual_bounding_rect(), color));
                }
                egui::Shape::Vec(items) => {
                    for item in items {
                        find_label(item, label, out);
                    }
                }
                _ => {}
            }
        }
        for cs in &shapes {
            find_label(&cs.shape, "Date", &mut date_info);
        }
        let (date_rect, date_color) = date_info.expect("Date label in utility bar");
        let date_pos = date_rect.center();
        assert_eq!(
            date_color,
            Tokens::light().icon_fg_muted,
            "expected sort dropdown label color at rest to match icons (icon_fg_muted)"
        );
        assert!(
            (date_pos.y - bar_row_rect.center().y).abs() <= 1.0,
            "expected Date label centered vertically in utility bar row"
        );
        let mut chevron_rect = None;
        fn find_icon_mesh(
            shape: &egui::Shape,
            date_rect: Rect,
            target_size: f32,
            out: &mut Option<(Rect, Color32)>,
        ) {
            match shape {
                egui::Shape::Mesh(mesh) => {
                    let r = mesh.calc_bounds();
                    if r.left() >= date_rect.right() - 1.0
                        && (r.center().y - date_rect.center().y).abs() <= 2.0
                        && (r.width() - target_size).abs() <= 1.0
                        && (r.height() - target_size).abs() <= 1.0
                    {
                        let color = mesh
                            .vertices
                            .first()
                            .map(|v| v.color)
                            .unwrap_or(Color32::TRANSPARENT);
                        if out.is_none_or(|(prev, _)| r.left() < prev.left()) {
                            *out = Some((r, color));
                        }
                    }
                }
                egui::Shape::Vec(items) => {
                    for item in items {
                        find_icon_mesh(item, date_rect, target_size, out);
                    }
                }
                _ => {}
            }
        }
        for cs in &shapes {
            find_icon_mesh(&cs.shape, date_rect, 16.0, &mut chevron_rect);
        }
        let (chev_r, chev_color) = chevron_rect.expect("chevron icon mesh right of Date label");
        assert_eq!(
            chev_color, date_color,
            "expected sort dropdown label and chevron icon to share the exact same color at rest"
        );
        assert!(
            chev_r.left() - date_rect.right() <= 6.0,
            "expected Date label close to chevron (got gap {} between {date_rect:?} and {chev_r:?})",
            chev_r.left() - date_rect.right()
        );
        for (time, pressed) in [(0.10, true), (0.14, false)] {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0))),
                    time: Some(time),
                    events: vec![
                        egui::Event::PointerMoved(date_pos),
                        egui::Event::PointerButton {
                            pos: date_pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_visuals(ui.ctx(), papercraft_doc::UiTheme::Dark);
                    let t = Tokens::dark();
                    let mut clicks = SectionHeaderClicks::default();
                    ui.horizontal(|ui| {
                        ui.set_height(UTILITY_BAR_ROW_HEIGHT);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            draw_add_to_library_button(ui, true, &t, &mut clicks);
                            draw_library_view_controls_rtl(&mut app, ui, false, &t);
                        });
                    });
                },
            );
            out.drop_without_applying_deltas();
        }
        // Move pointer off the trigger so hover wash settles and check no border/fill remains.
        let mut settled_open_shapes = Vec::new();
        for frame in 0..10 {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0))),
                    time: Some(0.20 + frame as f64 * 0.05),
                    events: vec![egui::Event::PointerMoved(pos2(10.0, 10.0))],
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_visuals(ui.ctx(), papercraft_doc::UiTheme::Dark);
                    let t = Tokens::dark();
                    let mut clicks = SectionHeaderClicks::default();
                    ui.horizontal(|ui| {
                        ui.set_height(UTILITY_BAR_ROW_HEIGHT);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            draw_add_to_library_button(ui, true, &t, &mut clicks);
                            draw_library_view_controls_rtl(&mut app, ui, false, &t);
                        });
                    });
                },
            );
            settled_open_shapes = out.shapes.clone();
            out.drop_without_applying_deltas();
        }
        let mut open_control_rects = Vec::new();
        for cs in &settled_open_shapes {
            collect_squircles(&cs.shape, UTILITY_BAR_ROW_HEIGHT, &mut open_control_rects);
        }
        assert_eq!(
            open_control_rects.len(),
            1,
            "expected open sort dropdown trigger and view toggle to stay borderless/transparent without hover, got {open_control_rects:?}"
        );
        let t_dark = Tokens::dark();
        let mut menu_labels = Vec::new();
        fn collect_all_labels(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
            match shape {
                egui::Shape::Text(text) => {
                    out.push((text.galley.text().to_string(), text.visual_bounding_rect()));
                }
                egui::Shape::Vec(items) => {
                    for item in items {
                        collect_all_labels(item, out);
                    }
                }
                _ => {}
            }
        }
        for cs in &settled_open_shapes {
            collect_all_labels(&cs.shape, &mut menu_labels);
        }
        for expected in ["Type", "Date", "Name"] {
            assert!(
                menu_labels.iter().any(|(s, _)| s == expected),
                "expected sort dropdown menu item '{expected}', got {menu_labels:?}"
            );
        }
        fn has_rect_fill(shape: &egui::Shape, fill: Color32) -> bool {
            match shape {
                egui::Shape::Rect(rect) => rect.fill == fill,
                egui::Shape::Vec(items) => items.iter().any(|i| has_rect_fill(i, fill)),
                _ => false,
            }
        }
        assert!(
            settled_open_shapes
                .iter()
                .any(|cs| has_rect_fill(&cs.shape, t_dark.accent_soft)),
            "expected selected sort option row to be highlighted with accent_soft"
        );

        let m = run_home_frames(&mut app, Vec2::new(1280.0, 800.0), 2);
        let card = m.card_rects[0];
        let caption_top = card.bottom() - NOTEBOOK_CAPTION_HEIGHT;
        assert!(
            m.first_card_actions_rect.top() >= caption_top - 1.0
                && m.first_card_actions_rect.bottom() <= card.bottom() + 1.0,
            "expected card chevron {:?} inside caption band ({caption_top}..={})",
            m.first_card_actions_rect,
            card.bottom()
        );
    }

    #[test]
    fn dragging_notebook_card_onto_sidebar_folder_moves_notebook() {
        let mut app = PaperCraftApp::default();
        app.session
            .execute("library.folder.create", &json!({ "path": "Projects" }))
            .unwrap();
        assert_eq!(app.session.notebooks[0].folder_path, "");

        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 800.0);
        let mut m = HomeMetrics {
            header_rect: Rect::NOTHING,
            sidebar_rect: None,
            drawer_rect: None,
            content_rect: Rect::NOTHING,
            folder_tile_rects: Vec::new(),
            card_rects: Vec::new(),
            create_card_rect: None,
            first_card_actions_rect: Rect::NOTHING,
        };
        let mut target_folder_pos = None;
        for _ in 0..3 {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                crate::theme::apply_light_visuals(ui.ctx());
                m = show_inner(&mut app, ui);
            });
            if let Some(sidebar) = m.sidebar_rect {
                for clipped in &out.shapes {
                    if let egui::Shape::Text(text) = &clipped.shape
                        && text.galley.text() == "Projects"
                        && sidebar.contains(text.pos)
                    {
                        target_folder_pos = Some(pos2(sidebar.center().x, text.pos.y + 6.0));
                    }
                }
            }
            out.drop_without_applying_deltas();
        }
        let drop_pos = target_folder_pos.expect("Projects folder row should render in sidebar");
        let start_pos = pos2(m.card_rects[0].center().x, m.card_rects[0].top() + 56.0);

        let steps = [
            (0.05, start_pos, Some(true)),
            (0.10, pos2(start_pos.x - 40.0, start_pos.y), None),
            (0.15, drop_pos, None),
            (0.20, drop_pos, Some(false)),
        ];
        for (time, pos, button) in steps {
            let mut events = vec![egui::Event::PointerMoved(pos)];
            if let Some(pressed) = button {
                events.push(egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                });
            }
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                time: Some(time),
                events,
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                crate::theme::apply_light_visuals(ui.ctx());
                let _ = show_inner(&mut app, ui);
            });
            out.drop_without_applying_deltas();
        }

        assert_eq!(app.session.notebooks[0].folder_path, "Projects");
        assert_eq!(app.view.screen, crate::AppScreen::Home);
    }

    #[test]
    fn empty_states_stay_button_free_while_actions_sit_in_section_header() {
        fn collect_content_text_rects(
            shapes: &[egui::epaint::ClippedShape],
            m: &HomeMetrics,
        ) -> Vec<(String, Rect)> {
            fn visit(shape: &egui::Shape, m: &HomeMetrics, out: &mut Vec<(String, Rect)>) {
                match shape {
                    egui::Shape::Text(text) => {
                        let r = text.visual_bounding_rect();
                        if r.left() >= m.content_rect.left() - 4.0
                            && r.top() >= m.header_rect.bottom() - 1.0
                        {
                            out.push((text.galley.text().to_string(), r));
                        }
                    }
                    egui::Shape::Vec(items) => {
                        for item in items {
                            visit(item, m, out);
                        }
                    }
                    _ => {}
                }
            }
            let mut out = Vec::new();
            for clipped in shapes {
                visit(&clipped.shape, m, &mut out);
            }
            out
        }

        fn click_at(ctx: &egui::Context, app: &mut PaperCraftApp, viewport: Vec2, pos: Pos2) {
            let t0 = ctx.input(|i| i.time);
            for (pressed, time) in [(true, t0 + 0.05), (false, t0 + 0.10)] {
                let raw = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                    time: Some(time),
                    events: vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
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
        }

        let mut app = PaperCraftApp::default();
        app.session
            .execute("library.folder.create", &json!({ "path": "test/mk" }))
            .unwrap();
        crate::library_folders::set_scope(&mut app, LibraryScope::Folder("test/mk".to_string()));

        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 800.0);
        let mut metrics = HomeMetrics {
            header_rect: Rect::NOTHING,
            sidebar_rect: None,
            drawer_rect: None,
            content_rect: Rect::NOTHING,
            folder_tile_rects: Vec::new(),
            card_rects: Vec::new(),
            create_card_rect: None,
            first_card_actions_rect: Rect::NOTHING,
        };
        let mut content_texts = Vec::new();
        for _ in 0..2 {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                crate::theme::apply_light_visuals(ui.ctx());
                metrics = show_inner(&mut app, ui);
            });
            content_texts = collect_content_text_rects(&out.shapes, &metrics);
            out.drop_without_applying_deltas();
        }

        // Empty folder without subfolders renders only the '+' New Notebook card instead of an empty block.
        assert!(
            !content_texts
                .iter()
                .any(|(txt, _)| txt == "\"mk\" is empty"),
            "empty folder should not render the large empty-state block"
        );
        let create_rect = metrics
            .create_card_rect
            .expect("expected '+' New Notebook card in empty folder");
        assert!(
            content_texts.iter().any(|(txt, r)| txt
                == "Pick a cover, paper ruling, and sheet tint"
                && create_rect.contains(r.center())),
            "expected '+' create card subtitle inside create_card_rect"
        );

        let add_matches: Vec<Rect> = content_texts
            .iter()
            .filter(|(txt, r)| txt == "New" && !create_rect.contains(r.center()))
            .map(|(_, r)| *r)
            .collect();
        assert_eq!(
            add_matches.len(),
            1,
            "expected single 'New' button in folder header, got {add_matches:?}"
        );
        assert!(
            add_matches[0].bottom() < create_rect.top(),
            "'New' header button ({:?}) must be above '+' card ({create_rect:?})",
            add_matches[0]
        );
        for hidden_action in ["Create Notebook", "Import PDF"] {
            assert!(
                !content_texts.iter().any(|(txt, _)| txt == hidden_action),
                "'{hidden_action}' must stay inside the closed New menu"
            );
        }
        for forbidden in [
            "All Notebooks",
            "New Notebook Here",
            "New Subfolder",
            "Subfolder",
            "Rename",
            "Color",
            "Show All Notebooks",
            "Clear Search",
        ] {
            assert!(
                !content_texts.iter().any(|(txt, _)| txt == forbidden),
                "unexpected button '{forbidden}' rendered in content area"
            );
        }
        assert!(
            !content_texts
                .iter()
                .any(|(txt, r)| txt == "New Notebook" && !create_rect.contains(r.center())),
            "redundant 'New Notebook' button should not appear in folder header"
        );

        // Narrow viewport wraps the New button cleanly without overflowing content_rect.
        let narrow = Vec2::new(420.0, 640.0);
        for _ in 0..2 {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, narrow)),
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                crate::theme::apply_light_visuals(ui.ctx());
                metrics = show_inner(&mut app, ui);
            });
            let narrow_texts = collect_content_text_rects(&out.shapes, &metrics);
            let mk_title_r = narrow_texts
                .iter()
                .find(|(txt, _)| txt == "mk")
                .expect("mk folder title")
                .1;
            let add_r = narrow_texts
                .iter()
                .find(|(txt, _)| txt == "New")
                .expect("New button")
                .1;
            assert!(
                add_r.top() > mk_title_r.bottom(),
                "expected narrow New button ({add_r:?}) to wrap below title ({mk_title_r:?})"
            );
            assert!(add_r.right() <= metrics.content_rect.right() + 2.0);
            out.drop_without_applying_deltas();
        }

        // Empty Search, Favorites, Unfiled, and Trash states also remain free of buttons.
        app.view.library_search = "nonexistent-query".to_string();
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
            ..Default::default()
        };
        let out = ctx.run_ui(raw, |ui| {
            crate::theme::apply_light_visuals(ui.ctx());
            metrics = show_inner(&mut app, ui);
        });
        let search_texts = collect_content_text_rects(&out.shapes, &metrics);
        let no_match_y = search_texts
            .iter()
            .find(|(txt, _)| txt.contains("No notebooks match"))
            .expect("empty search title")
            .1
            .top();
        assert!(
            !search_texts
                .iter()
                .any(|(_, r)| r.top() >= no_match_y + 24.0
                    && [
                        "Clear Search",
                        "Show All Notebooks",
                        "New Notebook",
                        "Import PDF"
                    ]
                    .iter()
                    .any(|b| search_texts.iter().any(|(t, tr)| t == b && *tr == *r))),
            "empty search state should contain no buttons"
        );
        out.drop_without_applying_deltas();
        app.view.library_search.clear();

        // Settle one frame after clearing search so '+' card enters layout before clicking it.
        for _ in 0..2 {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    metrics = show_inner(&mut app, ui);
                },
            );
            out.drop_without_applying_deltas();
        }
        let create_rect = metrics
            .create_card_rect
            .expect("expected '+' card after clearing search");

        // Clicking '+' card in the empty folder opens NewNotebook targeted at that folder,
        // and clicking "Library" in the breadcrumb returns to All Notebooks.
        click_at(&ctx, &mut app, viewport, create_rect.center());
        assert_eq!(app.view.active_modal, Some(ActiveModal::NewNotebook));
        assert_eq!(app.view.new_notebook_folder, "test/mk");
        modal::close(&mut app);

        let library_crumb_pos = content_texts
            .iter()
            .find(|(txt, _)| txt == "Library")
            .expect("Library breadcrumb link")
            .1
            .center();
        click_at(&ctx, &mut app, viewport, library_crumb_pos);
        assert_eq!(current_scope(&app), LibraryScope::All);
    }

    #[test]
    fn add_menu_offers_create_and_import_actions_and_stays_hidden_in_trash() {
        fn header_button_rect(
            shapes: &[egui::epaint::ClippedShape],
            m: &HomeMetrics,
            label: &str,
        ) -> Option<Rect> {
            fn visit(shape: &egui::Shape, m: &HomeMetrics, label: &str) -> Option<Rect> {
                match shape {
                    egui::Shape::Text(text) if text.galley.text() == label => {
                        let r = text.visual_bounding_rect();
                        let in_card = m.create_card_rect.is_some_and(|c| c.contains(r.center()));
                        (!in_card && r.top() >= m.header_rect.bottom() - 1.0).then_some(r)
                    }
                    egui::Shape::Vec(items) => items.iter().find_map(|item| visit(item, m, label)),
                    _ => None,
                }
            }
            shapes.iter().find_map(|c| visit(&c.shape, m, label))
        }

        fn render(
            ctx: &egui::Context,
            app: &mut PaperCraftApp,
            viewport: Vec2,
            time: f64,
        ) -> (Vec<egui::epaint::ClippedShape>, HomeMetrics) {
            let mut metrics = HomeMetrics {
                header_rect: Rect::NOTHING,
                sidebar_rect: None,
                drawer_rect: None,
                content_rect: Rect::NOTHING,
                folder_tile_rects: Vec::new(),
                card_rects: Vec::new(),
                create_card_rect: None,
                first_card_actions_rect: Rect::NOTHING,
            };
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                    time: Some(time),
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    metrics = show_inner(app, ui);
                },
            );
            let shapes = out.shapes.clone();
            out.drop_without_applying_deltas();
            (shapes, metrics)
        }

        fn open_add_menu(
            ctx: &egui::Context,
            app: &mut PaperCraftApp,
            viewport: Vec2,
            time: f64,
        ) -> (Vec<egui::epaint::ClippedShape>, HomeMetrics) {
            let (shapes, metrics) = render(ctx, app, viewport, time);
            let add_rect = header_button_rect(&shapes, &metrics, "New")
                .expect("New button should render before opening its menu");
            click_home_at(ctx, app, viewport, add_rect.center(), time + 0.02);
            render(ctx, app, viewport, time + 0.12)
        }

        let pdf_pick_count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let pdf_pick_count_hook = std::sync::Arc::clone(&pdf_pick_count);
        let hooks = crate::PlatformHooks {
            pick_open_file: Some(Box::new(move |kind| {
                assert_eq!(kind, crate::FileDialogKind::Pdf);
                pdf_pick_count_hook.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                None
            })),
            ..crate::PlatformHooks::default()
        };
        let mut app = PaperCraftApp::new(papercraft_engine::Session::default(), hooks);
        app.session
            .execute("library.folder.create", &json!({ "path": "Math" }))
            .unwrap();
        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 800.0);
        let scopes = [
            LibraryScope::All,
            LibraryScope::Folder("Math".to_string()),
            LibraryScope::Favorites,
            LibraryScope::Unfiled,
            LibraryScope::Tag("work".to_string()),
            LibraryScope::Trash,
        ];
        let mut time = 0.2;
        for scope in scopes {
            crate::library_folders::set_scope(&mut app, scope.clone());
            let (shapes, metrics) = render(&ctx, &mut app, viewport, time);
            let add_rect = header_button_rect(&shapes, &metrics, "New");
            for hidden in ["New Notebook", "Create Notebook", "Import PDF"] {
                assert!(
                    header_button_rect(&shapes, &metrics, hidden).is_none(),
                    "{hidden} must not render outside the New menu in {scope:?}"
                );
            }
            for redundant in ["Subfolder", "Rename", "Color"] {
                assert!(
                    header_button_rect(&shapes, &metrics, redundant).is_none(),
                    "redundant {redundant} header button must not render in {scope:?}"
                );
            }

            if scope == LibraryScope::Trash {
                assert!(add_rect.is_none(), "Trash must not offer the New menu");
                time += 0.25;
                continue;
            }
            assert!(add_rect.is_some(), "missing New button in {scope:?}");

            if scope == LibraryScope::All {
                let (menu_shapes, menu_metrics) = open_add_menu(&ctx, &mut app, viewport, time);
                let create_rect =
                    header_button_rect(&menu_shapes, &menu_metrics, "Create Notebook")
                        .expect("Create Notebook action in New menu");
                assert!(
                    header_button_rect(&menu_shapes, &menu_metrics, "Import PDF").is_some(),
                    "Import PDF action should accompany Create Notebook"
                );
                click_home_at(&ctx, &mut app, viewport, create_rect.center(), time + 0.14);
                assert_eq!(app.view.active_modal, Some(ActiveModal::NewNotebook));
                modal::close(&mut app);
                time += 0.25;
            }

            let before_picks = pdf_pick_count.load(std::sync::atomic::Ordering::Relaxed);
            let (menu_shapes, menu_metrics) = open_add_menu(&ctx, &mut app, viewport, time);
            let import_rect = header_button_rect(&menu_shapes, &menu_metrics, "Import PDF")
                .unwrap_or_else(|| panic!("missing Import PDF menu action in {scope:?}"));
            click_home_at(&ctx, &mut app, viewport, import_rect.center(), time + 0.14);
            assert_eq!(
                pdf_pick_count.load(std::sync::atomic::Ordering::Relaxed),
                before_picks + 1,
                "Import PDF in {scope:?} should open the PDF file picker"
            );
            assert_eq!(
                app.view.pdf_import_target,
                crate::PdfImportTarget::NewNotebook
            );
            time += 0.25;
        }
    }

    #[test]
    fn import_pdf_inside_folder_places_notebook_in_that_folder_instead_of_home_page() {
        fn header_button_rect(
            shapes: &[egui::epaint::ClippedShape],
            m: &HomeMetrics,
            label: &str,
        ) -> Option<Rect> {
            fn visit(shape: &egui::Shape, m: &HomeMetrics, label: &str) -> Option<Rect> {
                match shape {
                    egui::Shape::Text(text) if text.galley.text() == label => {
                        let r = text.visual_bounding_rect();
                        let in_card = m.create_card_rect.is_some_and(|c| c.contains(r.center()));
                        (!in_card && r.top() >= m.header_rect.bottom() - 1.0).then_some(r)
                    }
                    egui::Shape::Vec(items) => items.iter().find_map(|item| visit(item, m, label)),
                    _ => None,
                }
            }
            shapes.iter().find_map(|c| visit(&c.shape, m, label))
        }

        fn render(
            ctx: &egui::Context,
            app: &mut PaperCraftApp,
            viewport: Vec2,
            time: f64,
        ) -> (Vec<egui::epaint::ClippedShape>, HomeMetrics) {
            let mut metrics = HomeMetrics {
                header_rect: Rect::NOTHING,
                sidebar_rect: None,
                drawer_rect: None,
                content_rect: Rect::NOTHING,
                folder_tile_rects: Vec::new(),
                card_rects: Vec::new(),
                create_card_rect: None,
                first_card_actions_rect: Rect::NOTHING,
            };
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                    time: Some(time),
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    metrics = show_inner(app, ui);
                },
            );
            let shapes = out.shapes.clone();
            out.drop_without_applying_deltas();
            (shapes, metrics)
        }

        let sample_pdf = b"%PDF-1.4\n\
            1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
            2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n\
            3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Resources << >> >>\nendobj\n\
            xref\n0 4\n\
            0000000000 65535 f \n\
            0000000009 00000 n \n\
            0000000058 00000 n \n\
            0000000115 00000 n \n\
            trailer\n<< /Size 4 /Root 1 0 R >>\nstartxref\n207\n%%EOF\n"
            .to_vec();

        for (viewport, folder_path, file_name, expected_title) in [
            (
                Vec2::new(1280.0, 800.0),
                "School/Math",
                "Syllabus.pdf",
                "Syllabus",
            ),
            (
                Vec2::new(412.0, 915.0),
                "Lectures",
                "Handout.pdf",
                "Handout",
            ),
        ] {
            let pdf_for_hook = sample_pdf.clone();
            let name_for_hook = file_name.to_string();
            let hooks = crate::PlatformHooks {
                pick_open_file: Some(Box::new(move |kind| {
                    assert_eq!(kind, crate::FileDialogKind::Pdf);
                    Some(crate::PickedOpenFile::Bytes {
                        name: name_for_hook.clone(),
                        bytes: pdf_for_hook.clone(),
                    })
                })),
                ..crate::PlatformHooks::default()
            };
            let mut app = PaperCraftApp::new(papercraft_engine::Session::default(), hooks);
            app.session
                .execute("library.folder.create", &json!({ "path": folder_path }))
                .unwrap();
            crate::library_folders::set_scope(
                &mut app,
                LibraryScope::Folder(folder_path.to_string()),
            );

            let ctx = egui::Context::default();
            let (shapes, metrics) = render(&ctx, &mut app, viewport, 0.1);
            let add_rect = header_button_rect(&shapes, &metrics, "New")
                .expect("New button should appear inside folder");
            click_home_at(&ctx, &mut app, viewport, add_rect.center(), 0.12);
            let (menu_shapes, menu_metrics) = render(&ctx, &mut app, viewport, 0.22);
            let import_rect = header_button_rect(&menu_shapes, &menu_metrics, "Import PDF")
                .expect("Import PDF menu item should render inside New menu");
            click_home_at(&ctx, &mut app, viewport, import_rect.center(), 0.24);

            assert_eq!(app.view.screen, crate::AppScreen::Editor);
            assert_eq!(app.session.doc.title, expected_title);
            assert_eq!(app.session.doc.folder_path, folder_path);
            assert_eq!(app.view.notebook_folder_draft, folder_path);

            // Returning Home keeps the user in that folder and shows the imported PDF there.
            crate::return_to_home(&mut app);
            assert_eq!(
                current_scope(&app),
                LibraryScope::Folder(folder_path.to_string())
            );
            let folder_matches = matching_notebook_indices(&app);
            assert!(
                folder_matches
                    .iter()
                    .any(|&idx| app.session.notebooks[idx].title == expected_title),
                "imported PDF should appear inside {folder_path}"
            );

            // Navigating to the Home page (Library / All) or Unfiled must not show the foldered PDF.
            for root_scope in [LibraryScope::All, LibraryScope::Unfiled] {
                crate::library_folders::set_scope(&mut app, root_scope.clone());
                let root_matches = matching_notebook_indices(&app);
                assert!(
                    !root_matches
                        .iter()
                        .any(|&idx| app.session.notebooks[idx].title == expected_title),
                    "imported PDF inside {folder_path} must not appear in {root_scope:?}"
                );
            }
        }
    }

    #[test]
    fn bulk_importing_multiple_pdfs_inside_folder_adds_all_notebooks_and_stays_in_home_folder() {
        fn header_button_rect(
            shapes: &[egui::epaint::ClippedShape],
            m: &HomeMetrics,
            label: &str,
        ) -> Option<Rect> {
            fn visit(shape: &egui::Shape, m: &HomeMetrics, label: &str) -> Option<Rect> {
                match shape {
                    egui::Shape::Text(text) if text.galley.text() == label => {
                        let r = text.visual_bounding_rect();
                        let in_card = m.create_card_rect.is_some_and(|c| c.contains(r.center()));
                        (!in_card && r.top() >= m.header_rect.bottom() - 1.0).then_some(r)
                    }
                    egui::Shape::Vec(items) => items.iter().find_map(|item| visit(item, m, label)),
                    _ => None,
                }
            }
            shapes.iter().find_map(|c| visit(&c.shape, m, label))
        }

        fn render(
            ctx: &egui::Context,
            app: &mut PaperCraftApp,
            viewport: Vec2,
            time: f64,
        ) -> (Vec<egui::epaint::ClippedShape>, HomeMetrics) {
            let mut metrics = HomeMetrics {
                header_rect: Rect::NOTHING,
                sidebar_rect: None,
                drawer_rect: None,
                content_rect: Rect::NOTHING,
                folder_tile_rects: Vec::new(),
                card_rects: Vec::new(),
                create_card_rect: None,
                first_card_actions_rect: Rect::NOTHING,
            };
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                    time: Some(time),
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    metrics = show_inner(app, ui);
                },
            );
            let shapes = out.shapes.clone();
            out.drop_without_applying_deltas();
            (shapes, metrics)
        }

        let sample_pdf = b"%PDF-1.4\n\
            1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
            2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n\
            3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Resources << >> >>\nendobj\n\
            xref\n0 4\n\
            0000000000 65535 f \n\
            0000000009 00000 n \n\
            0000000058 00000 n \n\
            0000000115 00000 n \n\
            trailer\n<< /Size 4 /Root 1 0 R >>\nstartxref\n207\n%%EOF\n"
            .to_vec();

        let pick_calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let pick_calls_hook = std::sync::Arc::clone(&pick_calls);
        let batch_pdf = sample_pdf.clone();
        let hooks = crate::PlatformHooks {
            pick_open_files: Some(Box::new(move |kind| {
                assert_eq!(kind, crate::FileDialogKind::Pdf);
                pick_calls_hook.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                vec![
                    crate::PickedOpenFile::Bytes {
                        name: "Week1.pdf".to_string(),
                        bytes: batch_pdf.clone(),
                    },
                    crate::PickedOpenFile::Bytes {
                        name: "Week2.pdf".to_string(),
                        bytes: batch_pdf.clone(),
                    },
                    crate::PickedOpenFile::Bytes {
                        name: "Week3.pdf".to_string(),
                        bytes: batch_pdf.clone(),
                    },
                ]
            })),
            ..crate::PlatformHooks::default()
        };

        let mut app = PaperCraftApp::new(papercraft_engine::Session::default(), hooks);
        app.session
            .execute(
                "library.folder.create",
                &json!({ "path": "Courses/Physics" }),
            )
            .unwrap();
        crate::library_folders::set_scope(
            &mut app,
            LibraryScope::Folder("Courses/Physics".to_string()),
        );

        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 800.0);
        let (shapes, metrics) = render(&ctx, &mut app, viewport, 0.1);
        let add_rect = header_button_rect(&shapes, &metrics, "New")
            .expect("New button should render inside Courses/Physics");
        click_home_at(&ctx, &mut app, viewport, add_rect.center(), 0.12);
        let (menu_shapes, menu_metrics) = render(&ctx, &mut app, viewport, 0.22);
        let import_rect = header_button_rect(&menu_shapes, &menu_metrics, "Import PDF")
            .expect("Import PDF menu item should render inside New menu");
        click_home_at(&ctx, &mut app, viewport, import_rect.center(), 0.24);

        assert_eq!(pick_calls.load(std::sync::atomic::Ordering::Relaxed), 1);
        assert_eq!(app.view.screen, crate::AppScreen::Home);
        assert_eq!(
            current_scope(&app),
            LibraryScope::Folder("Courses/Physics".to_string())
        );
        assert_eq!(app.view.pdf_import_error, None);
        assert_eq!(
            app.view.motion.auto_hide_toast.as_ref().map(|t| t.label()),
            Some("Imported 3 PDFs")
        );
        // Toast must remain active on Home frames rather than getting cleared like editor chrome toasts.
        let _ = render(&ctx, &mut app, viewport, 0.30);
        assert_eq!(
            app.view.motion.auto_hide_toast.as_ref().map(|t| t.label()),
            Some("Imported 3 PDFs")
        );
        for expected_title in ["Week1", "Week2", "Week3"] {
            let nb = app
                .session
                .notebooks
                .iter()
                .find(|d| d.title == expected_title)
                .unwrap_or_else(|| panic!("missing imported notebook {expected_title}"));
            assert_eq!(nb.folder_path, "Courses/Physics");
            assert!(!nb.has_cover_page());
            assert_eq!(nb.cover, papercraft_doc::NotebookCover::NoCover);
            assert!(nb.pages[0].pdf_backdrop.is_some());
        }
    }

    #[test]
    fn coverless_pdf_and_notebook_cards_preview_first_sheet_instead_of_dashed_placeholder() {
        let sample_pdf = b"%PDF-1.4\n\
            1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
            2 0 obj\n<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>\nendobj\n\
            3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Resources << >> >>\nendobj\n\
            4 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Resources << >> >>\nendobj\n\
            xref\n0 5\n\
            0000000000 65535 f \n\
            0000000009 00000 n \n\
            0000000058 00000 n \n\
            0000000122 00000 n \n\
            0000000214 00000 n \n\
            trailer\n<< /Size 5 /Root 1 0 R >>\nstartxref\n306\n%%EOF\n"
            .to_vec();

        let mut app = PaperCraftApp::default();
        app.session.prefs.theme = papercraft_doc::UiTheme::Dark;
        app.session
            .execute(
                "notebook.create",
                &json!({ "title": "Ruled Sheet", "template": "RuledNarrow", "cover": "NoCover" }),
            )
            .unwrap();
        app.session.commit_raw_stroke(
            PenSettings::ball_pen(),
            vec![
                StrokeSample::from_xy_pressure(60.0, 80.0, 0.7),
                StrokeSample::from_xy_pressure(240.0, 120.0, 0.8),
            ],
        );
        app.session
            .import_pdf_bytes(
                &sample_pdf,
                Some("Receipt.pdf"),
                papercraft_engine::PdfImportMode::NewNotebook,
                false,
            )
            .unwrap();
        crate::return_to_home(&mut app);

        let pdf_doc = app
            .session
            .notebooks
            .iter()
            .find(|d| d.title == "Receipt")
            .unwrap();
        assert!(crate::pages_sidebar::should_preview_first_sheet(pdf_doc));

        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 800.0);
        let mut metrics = HomeMetrics {
            header_rect: Rect::NOTHING,
            sidebar_rect: None,
            drawer_rect: None,
            content_rect: Rect::NOTHING,
            folder_tile_rects: Vec::new(),
            card_rects: Vec::new(),
            create_card_rect: None,
            first_card_actions_rect: Rect::NOTHING,
        };
        let out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                time: Some(0.1),
                ..Default::default()
            },
            |ui| {
                crate::theme::apply_visuals(ui.ctx(), papercraft_doc::UiTheme::Dark);
                metrics = show_inner(&mut app, ui);
            },
        );
        fn has_white_sheet_rect(shape: &egui::Shape, bounds: Rect) -> bool {
            match shape {
                egui::Shape::Rect(r)
                    if r.fill == Color32::WHITE
                        && r.rect.width() >= 20.0
                        && r.rect.height() >= 20.0
                        && bounds.intersects(r.rect) =>
                {
                    true
                }
                egui::Shape::Vec(items) => items.iter().any(|s| has_white_sheet_rect(s, bounds)),
                _ => false,
            }
        }
        let pdf_card_rect = metrics.card_rects.iter().copied().find(|r| {
            out.shapes
                .iter()
                .any(|c| has_white_sheet_rect(&c.shape, *r))
        });
        out.drop_without_applying_deltas();
        assert!(
            pdf_card_rect.is_some(),
            "coverless PDF notebook card should render a filled white first-sheet preview"
        );

        // Render List view and open tab strip swatch cleanly.
        app.session.prefs.library_view_mode = LibraryViewMode::List;
        let _ = run_home_frames(&mut app, viewport, 2);
        let pdf_idx = app
            .session
            .notebooks
            .iter()
            .position(|d| d.title == "Receipt")
            .unwrap();
        crate::open_notebook_in_editor(&mut app, pdf_idx);
        let out_ed = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                time: Some(0.3),
                ..Default::default()
            },
            |ui| app.show_ui(ui),
        );
        out_ed.drop_without_applying_deltas();
    }

    #[test]
    fn home_scope_and_view_transitions_fade_calmly_without_shifting_layout() {
        let mut app = PaperCraftApp::default();
        app.session
            .execute(
                "notebook.create",
                &json!({ "title": "Studio Notes", "folder_path": "Projects/Active" }),
            )
            .unwrap();
        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 800.0);

        let run_step = |ctx: &egui::Context,
                        app: &mut PaperCraftApp,
                        t: f64,
                        hover: Option<Pos2>|
         -> HomeMetrics {
            let events = hover
                .map(|p| vec![egui::Event::PointerMoved(p)])
                .unwrap_or_default();
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                time: Some(t),
                predicted_dt: 0.04,
                events,
                ..Default::default()
            };
            let mut m = HomeMetrics {
                header_rect: Rect::NOTHING,
                sidebar_rect: None,
                drawer_rect: None,
                content_rect: Rect::NOTHING,
                folder_tile_rects: Vec::new(),
                card_rects: Vec::new(),
                create_card_rect: None,
                first_card_actions_rect: Rect::NOTHING,
            };
            let out = ctx.run_ui(raw, |ui| {
                crate::theme::apply_light_visuals(ui.ctx());
                m = show_inner(app, ui);
            });
            out.drop_without_applying_deltas();
            m
        };

        // Initial render starts completely settled.
        let mut t = 0.0;
        let m0 = run_step(&ctx, &mut app, t, None);
        assert_eq!(app.view.motion.home_scope.opacity(), 1.0);
        assert_eq!(app.view.motion.home_view.opacity(), 1.0);

        // Switching scope starts a calm reveal fade on home_scope without double-fading home_view.
        crate::library_folders::set_scope(&mut app, LibraryScope::Folder("Projects".to_string()));
        t += 0.04;
        let m_mid = run_step(&ctx, &mut app, t, None);
        assert!(app.view.motion.home_scope.opacity() < 1.0);
        assert_eq!(app.view.motion.home_view.opacity(), 1.0);
        assert_eq!(m_mid.content_rect, m0.content_rect);
        assert_eq!(m_mid.folder_tile_rects.len(), 1);

        // Hovering the subfolder tile settles cleanly alongside the scope reveal.
        let tile_center = m_mid.folder_tile_rects[0].center();
        for _ in 0..5 {
            t += 0.04;
            let _ = run_step(&ctx, &mut app, t, Some(tile_center));
        }
        assert_eq!(app.view.motion.home_scope.opacity(), 1.0);

        // Switching Grid -> List triggers home_view fade while keeping home_scope steady at 1.0.
        app.session
            .execute("library.setViewPrefs", &json!({ "view_mode": "list" }))
            .unwrap();
        t += 0.04;
        let _ = run_step(&ctx, &mut app, t, None);
        assert_eq!(app.view.motion.home_scope.opacity(), 1.0);
        assert!(app.view.motion.home_view.opacity() < 1.0);

        for _ in 0..5 {
            t += 0.04;
            let _ = run_step(&ctx, &mut app, t, None);
        }
        assert_eq!(app.view.motion.home_view.opacity(), 1.0);
    }

    #[test]
    fn clicking_grid_list_toggle_updates_home_view_transition_on_click_frame() {
        let mut app = PaperCraftApp::default();
        app.session
            .execute("notebook.create", &json!({ "title": "Studio Notes" }))
            .unwrap();
        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 800.0);

        let find_text = |shapes: &[egui::epaint::ClippedShape], needle: &str| -> Option<Rect> {
            fn visit(shape: &egui::Shape, needle: &str) -> Option<Rect> {
                match shape {
                    egui::Shape::Text(t) if t.galley.text() == needle => {
                        Some(t.visual_bounding_rect())
                    }
                    egui::Shape::Vec(items) => items.iter().find_map(|s| visit(s, needle)),
                    _ => None,
                }
            }
            shapes.iter().find_map(|c| visit(&c.shape, needle))
        };

        let mut t = 0.0;
        let mut settled_shapes = Vec::new();
        for _ in 0..4 {
            t += 0.06;
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                    time: Some(t),
                    predicted_dt: 0.06,
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    let _ = show_inner(&mut app, ui);
                },
            );
            settled_shapes = out.shapes.clone();
            out.drop_without_applying_deltas();
        }
        assert_eq!(
            app.session.prefs.library_view_mode,
            papercraft_doc::LibraryViewMode::Grid
        );
        assert_eq!(app.view.motion.home_view.opacity(), 1.0);

        let date_rect = find_text(&settled_shapes, "Date").expect("Date sort control");
        fn find_view_toggle_center(shape: &egui::Shape, date_rect: Rect, out: &mut Option<Pos2>) {
            match shape {
                egui::Shape::Mesh(mesh) => {
                    let r = mesh.calc_bounds();
                    if r.left() > date_rect.right()
                        && (r.center().y - date_rect.center().y).abs() <= 2.0
                        && (r.width() - 18.0).abs() <= 1.0
                        && (r.height() - 18.0).abs() <= 1.0
                        && out.is_none_or(|prev| r.center().x < prev.x)
                    {
                        *out = Some(r.center());
                    }
                }
                egui::Shape::Vec(items) => {
                    for item in items {
                        find_view_toggle_center(item, date_rect, out);
                    }
                }
                _ => {}
            }
        }
        let mut toggle_center = None;
        for cs in &settled_shapes {
            find_view_toggle_center(&cs.shape, date_rect, &mut toggle_center);
        }
        let view_toggle_pos = toggle_center.expect("view toggle icon right of Date sort control");
        let mut click_out = None;
        for pressed in [true, false] {
            t += 0.02;
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                    time: Some(t),
                    predicted_dt: 0.02,
                    events: vec![
                        egui::Event::PointerMoved(view_toggle_pos),
                        egui::Event::PointerButton {
                            pos: view_toggle_pos,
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
            let vo = out.viewport_output.clone();
            out.drop_without_applying_deltas();
            click_out = Some(vo);
        }
        let vo = click_out.expect("click output");
        assert_eq!(
            app.session.prefs.library_view_mode,
            papercraft_doc::LibraryViewMode::List
        );
        assert!(
            app.view.motion.home_view.opacity() < 1.0,
            "home_view transition must start on the click frame rather than 1 frame late"
        );
        assert!(
            app.view.motion.home_view.opacity() >= 0.80,
            "home_view opacity floor must stay high (>= 0.80) so switching does not flash"
        );
        let root_delay = vo
            .get(&egui::ViewportId::ROOT)
            .map(|o| o.repaint_delay)
            .unwrap_or_default();
        assert!(
            root_delay <= std::time::Duration::from_millis(16),
            "view mode switch click must request immediate repaint"
        );
    }

    fn click_home_at(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        viewport: Vec2,
        pos: Pos2,
        t0: f64,
    ) {
        for (pressed, time) in [(true, t0), (false, t0 + 0.04)] {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                time: Some(time),
                predicted_dt: 0.04,
                events: vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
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
    }

    fn collect_text_rects_from_shape(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
        match shape {
            egui::Shape::Text(text) => {
                out.push((text.galley.text().to_string(), text.visual_bounding_rect()));
            }
            egui::Shape::Vec(items) => {
                for item in items {
                    collect_text_rects_from_shape(item, out);
                }
            }
            _ => {}
        }
    }

    fn settle_home_text_rects(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        viewport: Vec2,
        t0: f64,
        frames: u32,
    ) -> Vec<(String, Rect)> {
        let mut out_rects = Vec::new();
        for f in 1..=frames {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                time: Some(t0 + f as f64 * 0.03),
                predicted_dt: 0.03,
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                crate::theme::apply_light_visuals(ui.ctx());
                let _ = show_inner(app, ui);
            });
            out_rects.clear();
            for clipped in &out.shapes {
                collect_text_rects_from_shape(&clipped.shape, &mut out_rects);
            }
            out.drop_without_applying_deltas();
        }
        out_rects
    }

    fn assert_home_profile_drawer_tabs_and_toggle(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        viewport: Vec2,
        profile_tab_rect: Rect,
    ) {
        let inspector_texts = settle_home_text_rects(ctx, app, viewport, 0.10, 10);
        assert!(
            inspector_texts
                .iter()
                .any(|(label, _)| label == "Profile & Settings"),
            "expected Profile & Settings drawer when clicking Home Profile tab, got {inspector_texts:?}"
        );
        for expected_tab in ["Profile", "Appearance", "System"] {
            assert!(
                inspector_texts
                    .iter()
                    .any(|(label, _)| label == expected_tab),
                "expected {expected_tab:?} tab in Home drawer, got {inspector_texts:?}"
            );
        }
        assert!(
            !inspector_texts.iter().any(|(label, _)| label == "Sync"),
            "Home drawer must not show standalone Sync tab, got {inspector_texts:?}"
        );
        assert!(
            !inspector_texts.iter().any(|(label, _)| label == "Settings"),
            "Home drawer must not show separate Settings switch, got {inspector_texts:?}"
        );
        assert!(
            !inspector_texts.iter().any(|(label, _)| label == "Pen"),
            "Home drawer must not show Editor-only Pen tab, got {inspector_texts:?}"
        );
        assert!(
            inspector_texts
                .iter()
                .any(|(label, _)| label == "Add Account"),
            "expected Add Account button in Profile & Settings header, got {inspector_texts:?}"
        );

        let appearance_tab_pos = inspector_texts
            .iter()
            .find(|(label, _)| label == "Appearance")
            .map(|(_, r)| r.center())
            .expect("Appearance tab in Home drawer");
        click_home_at(ctx, app, viewport, appearance_tab_pos, 0.25);
        assert_eq!(
            app.view.account.profile_section,
            crate::account_modal::ProfileSection::Appearance
        );
        let appearance_texts = settle_home_text_rects(ctx, app, viewport, 0.30, 10);
        assert!(
            appearance_texts
                .iter()
                .any(|(label, _)| label == "App Scale"),
            "expected App Scale card on Home Appearance tab, got {appearance_texts:?}"
        );

        let system_tab_pos = appearance_texts
            .iter()
            .find(|(label, _)| label == "System")
            .map(|(_, r)| r.center())
            .expect("System tab in Home drawer");
        click_home_at(ctx, app, viewport, system_tab_pos, 0.50);
        assert_eq!(
            app.view.account.profile_section,
            crate::account_modal::ProfileSection::System
        );
        let system_texts = settle_home_text_rects(ctx, app, viewport, 0.55, 10);
        assert!(
            system_texts.iter().any(|(label, _)| label == "System Info"),
            "expected System Info card on Home System tab, got {system_texts:?}"
        );

        click_home_at(ctx, app, viewport, profile_tab_rect.center(), 0.75);
        assert!(!app.view.inspector_open);
    }

    #[test]
    fn home_header_seam_starts_after_library_sidebar() {
        let mut app = PaperCraftApp::default();
        app.session.prefs.toolbar_position = papercraft_doc::ToolbarPosition::Top;
        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 800.0);
        let t = Tokens::for_prefs(&app.session.prefs);
        let seam_color = crate::theme::header_outer_edge(&t);
        let mut header_rect = Rect::NOTHING;
        let mut sidebar_rect = None;
        let mut seam_segments = Vec::new();

        fn collect_horizontal_seams(
            shape: &egui::Shape,
            y: f32,
            color: Color32,
            out: &mut Vec<[Pos2; 2]>,
        ) {
            match shape {
                egui::Shape::LineSegment { points, stroke }
                    if stroke.color == color
                        && points.iter().all(|point| (point.y - y).abs() <= 0.1) =>
                {
                    out.push(*points);
                }
                egui::Shape::Vec(items) => {
                    for item in items {
                        collect_horizontal_seams(item, y, color, out);
                    }
                }
                _ => {}
            }
        }

        for _ in 0..2 {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_prefs_visuals(ui.ctx(), &app.session.prefs);
                    let metrics = show_inner(&mut app, ui);
                    header_rect = metrics.header_rect;
                    sidebar_rect = metrics.sidebar_rect;
                },
            );
            seam_segments.clear();
            for clipped in &out.shapes {
                collect_horizontal_seams(
                    &clipped.shape,
                    header_rect.bottom() - 0.5,
                    seam_color,
                    &mut seam_segments,
                );
            }
            out.drop_without_applying_deltas();
        }

        let sidebar_rect = sidebar_rect.expect("wide Home should show its Library sidebar");
        assert!(
            !seam_segments.is_empty(),
            "Home should retain the header seam above its notebook content"
        );
        for points in &seam_segments {
            let left = points[0].x.min(points[1].x);
            assert!(
                left >= sidebar_rect.right() - 0.5,
                "Home header seam must not cross the Library sidebar: {points:?}, sidebar={sidebar_rect:?}"
            );
        }
        assert!(seam_segments.iter().any(|points| {
            let left = points[0].x.min(points[1].x);
            let right = points[0].x.max(points[1].x);
            left <= sidebar_rect.right() + 0.5 && right > sidebar_rect.right() + 100.0
        }));
    }

    #[test]
    fn home_header_renders_brand_logo_omits_new_notebook_and_toggles_profile_drawer() {
        let mut app = PaperCraftApp::default();
        app.session
            .execute(
                "library.folder.create",
                &json!({ "path": "School/Math", "color_hex": "#0D9488" }),
            )
            .unwrap();
        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 800.0);

        let mut header_rect = Rect::NOTHING;
        let mut header_texts: Vec<(String, Rect)> = Vec::new();
        let mut right_edge_tab = None;
        let mut logo_tex_id = None;
        let mut logo_rect = None;
        for _ in 0..2 {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                crate::theme::apply_light_visuals(ui.ctx());
                header_rect = show_inner(&mut app, ui).header_rect;
            });
            header_texts.clear();
            right_edge_tab = None;
            logo_tex_id = brand_logo_texture(&ctx).map(|t| t.id());
            logo_rect = None;
            fn visit(
                shape: &egui::Shape,
                header: Rect,
                logo_tex_id: Option<egui::TextureId>,
                out: &mut Vec<(String, Rect)>,
                edge_tab: &mut Option<Rect>,
                logo_rect: &mut Option<Rect>,
            ) {
                match shape {
                    egui::Shape::Text(text) => {
                        let r = text.visual_bounding_rect();
                        if header.contains(r.center()) {
                            out.push((text.galley.text().to_string(), r));
                        }
                    }
                    egui::Shape::Rect(rs)
                        if logo_tex_id.is_some_and(|id| rs.fill_texture_id() == id)
                            && header.contains(rs.rect.center()) =>
                    {
                        *logo_rect = Some(rs.rect);
                    }
                    egui::Shape::Rect(rs)
                        if header.contains(rs.rect.center())
                            && (rs.rect.height() - HEADER_ROW_HEIGHT).abs() <= 0.5
                            && rs.corner_radius.nw >= 14 =>
                    {
                        *edge_tab = Some(rs.rect);
                    }
                    egui::Shape::Path(path) if path.closed => {
                        let rect = path.visual_bounding_rect();
                        if header.contains(rect.center())
                            && (rect.height() - HEADER_ROW_HEIGHT).abs() <= 0.5
                        {
                            *edge_tab = Some(rect);
                        }
                    }
                    egui::Shape::Mesh(mesh)
                        if logo_tex_id.is_some_and(|id| mesh.texture_id == id)
                            && header.contains(mesh.calc_bounds().center()) =>
                    {
                        *logo_rect = Some(mesh.calc_bounds());
                    }
                    egui::Shape::Mesh(mesh) => {
                        let rect = mesh.calc_bounds();
                        if header.contains(rect.center())
                            && (rect.width() - 20.0).abs() <= 0.5
                            && (rect.height() - 20.0).abs() <= 0.5
                            && rect.right() >= header.right() - 32.0
                        {
                            *edge_tab = Some(Rect::from_min_max(
                                pos2(rect.left() - 27.0, rect.top() - 8.0),
                                pos2(header.right(), rect.bottom() + 8.0),
                            ));
                        }
                    }
                    egui::Shape::Vec(items) => {
                        for item in items {
                            visit(item, header, logo_tex_id, out, edge_tab, logo_rect);
                        }
                    }
                    _ => {}
                }
            }
            for clipped in &out.shapes {
                visit(
                    &clipped.shape,
                    header_rect,
                    logo_tex_id,
                    &mut header_texts,
                    &mut right_edge_tab,
                    &mut logo_rect,
                );
            }
            out.drop_without_applying_deltas();
        }

        assert_eq!(BRAND_BADGE_SIZE, HEADER_ROW_HEIGHT);
        assert!(
            logo_tex_id.is_some(),
            "expected embedded PaperCraft brand logo texture to load"
        );
        let logo_bounds = logo_rect.expect("expected brand logo mesh inside home header");
        assert!((logo_bounds.width() - HEADER_ROW_HEIGHT).abs() <= 0.5);
        assert!((logo_bounds.height() - HEADER_ROW_HEIGHT).abs() <= 0.5);
        if let Some(edge_r) = right_edge_tab {
            assert!((logo_bounds.top() - edge_r.top()).abs() <= 0.5);
            assert!((logo_bounds.bottom() - edge_r.bottom()).abs() <= 0.5);
        }
        assert!(
            header_texts.iter().any(|(label, _)| label == "Paper Craft"),
            "home header must display 'Paper Craft' brand wordmark, got {header_texts:?}"
        );
        assert!(
            header_texts
                .iter()
                .any(|(label, _)| label == "Notebooks Library"),
            "home header must keep 'Notebooks Library' subtitle next to logo, got {header_texts:?}"
        );
        assert!(
            !header_texts.iter().any(|(label, _)| matches!(
                label.as_str(),
                "New Notebook"
                    | "Import PDF"
                    | "Theme"
                    | "Package"
                    | "Open .pcraft"
                    | "Settings"
                    | "Profile"
                    | "Sign In"
            )),
            "home header buttons must be icon-only without text labels, got {header_texts:?}"
        );
        let profile_tab_rect = right_edge_tab.expect("expected Profile edge tab in home header");
        assert!(
            (header_rect.right() - profile_tab_rect.right()).abs() <= 2.5,
            "expected Profile edge tab flush to header right ({:.1}), got {:.1}",
            header_rect.right(),
            profile_tab_rect.right()
        );
        click_home_at(&ctx, &mut app, viewport, profile_tab_rect.center(), 0.05);
        assert!(app.view.inspector_open);
        assert_eq!(
            app.view.account.profile_section,
            crate::account_modal::ProfileSection::Accounts
        );
        assert_eq!(app.view.active_modal, None);

        assert_home_profile_drawer_tabs_and_toggle(&ctx, &mut app, viewport, profile_tab_rect);
    }

    #[test]
    fn tag_scope_header_stays_minimal_and_list_view_renders_colored_tags() {
        let mut app = PaperCraftApp::default();
        app.session
            .execute(
                "notebook.create",
                &json!({ "title": "Lecture Notes", "tags": ["example"] }),
            )
            .unwrap();
        app.session
            .execute(
                "library.tag.setColor",
                &json!({ "tag": "example", "color_hex": "#DC2626" }),
            )
            .unwrap();
        app.session
            .execute("library.setViewPrefs", &json!({ "view_mode": "list" }))
            .unwrap();
        crate::library_folders::set_scope(&mut app, LibraryScope::Tag("example".to_string()));

        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 800.0);
        let mut color_btn_pos = None;
        let mut add_btn_pos = None;
        let mut saw_lecture_notes = false;
        for _ in 0..2 {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                crate::theme::apply_light_visuals(ui.ctx());
                let _ = show_inner(&mut app, ui);
            });
            fn find_label(shape: &egui::Shape, target: &str, out: &mut Option<Pos2>) {
                match shape {
                    egui::Shape::Text(text) if text.galley.text() == target => {
                        *out = Some(text.visual_bounding_rect().center());
                    }
                    egui::Shape::Vec(items) => {
                        for item in items {
                            find_label(item, target, out);
                        }
                    }
                    _ => {}
                }
            }
            let mut lecture_pos = None;
            for clipped in &out.shapes {
                find_label(&clipped.shape, "Color", &mut color_btn_pos);
                find_label(&clipped.shape, "New", &mut add_btn_pos);
                find_label(&clipped.shape, "Lecture Notes", &mut lecture_pos);
            }
            saw_lecture_notes = lecture_pos.is_some();
            out.drop_without_applying_deltas();
        }

        assert!(
            color_btn_pos.is_none(),
            "redundant Color button should not clutter tag section header"
        );
        assert!(
            add_btn_pos.is_some(),
            "expected New button in tag section header"
        );
        assert!(saw_lecture_notes);
        assert_eq!(
            app.session.prefs.tag_color("example"),
            papercraft_color::Color::from_hex("#DC2626")
        );
    }

    #[test]
    fn folder_section_header_keeps_sidebar_folder_icon_when_custom_emoji_is_set() {
        fn has_folder_emoji_glyph(shape: &egui::Shape) -> bool {
            let family = egui::FontFamily::Name(crate::FOLDER_EMOJI_FONT_FAMILY.into());
            match shape {
                egui::Shape::Text(txt) => txt
                    .galley
                    .job
                    .sections
                    .iter()
                    .any(|s| s.format.font_id.family == family),
                egui::Shape::Vec(items) => items.iter().any(has_folder_emoji_glyph),
                _ => false,
            }
        }

        let mut app = PaperCraftApp::default();
        app.session
            .execute("library.folder.create", &json!({ "path": "Sketch" }))
            .unwrap();
        app.session
            .execute(
                "library.folder.setColor",
                &json!({ "path": "Sketch", "color_hex": "#2563EB" }),
            )
            .unwrap();
        app.session
            .execute(
                "library.folder.setIcon",
                &json!({ "path": "Sketch", "icon": "✏" }),
            )
            .unwrap();
        let scope = LibraryScope::Folder("Sketch".to_string());
        let folder_color = app.session.prefs.folder_color("Sketch");
        let t = Tokens::light();
        let vis = folder_visual_colors(folder_color, &t);

        let ctx = egui::Context::default();
        ctx.run_ui(egui::RawInput::default(), |ui| {
            app.install_rich_fonts_if_needed(ui.ctx());
        })
        .drop_without_applying_deltas();
        let out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(640.0, 120.0))),
                ..Default::default()
            },
            |ui| {
                crate::theme::apply_light_visuals(ui.ctx());
                ui.horizontal(|ui| {
                    draw_section_header_title(
                        ui,
                        &scope,
                        "0 notebooks",
                        folder_color,
                        SectionTitleLayout {
                            max_group_w: 500.0,
                            allow_badge_wrap: false,
                        },
                        &t,
                    );
                });
            },
        );
        assert!(
            !out.shapes.iter().any(|c| has_folder_emoji_glyph(&c.shape)),
            "folder scope header must render the sidebar folder icon instead of replacing it with the custom emoji"
        );
        let has_soft_badge = out.shapes.iter().any(|c| match &c.shape {
            egui::Shape::Rect(r) => {
                r.fill == vis.soft_fill
                    && (r.rect.width() - UTILITY_BAR_ROW_HEIGHT).abs() <= 0.5
                    && (r.rect.height() - UTILITY_BAR_ROW_HEIGHT).abs() <= 0.5
            }
            _ => false,
        });
        out.drop_without_applying_deltas();
        assert!(
            has_soft_badge,
            "folder scope header should keep the soft-fill icon container matching other scopes"
        );
    }

    #[test]
    fn notebook_list_rows_match_folder_rows_with_sync_dot_open_pill_and_more_menu() {
        let mut app = PaperCraftApp::default();
        app.session
            .execute("notebook.create", &json!({ "title": "List Book" }))
            .unwrap();
        let idx = app.session.notebooks.len() - 1;
        let t = Tokens::light();
        let status = app.session.notebook_sync_status(idx);
        let (_, expected_fg, expected_fill, expected_border) =
            crate::account_modal::notebook_status_badge_style(status, &t);

        fn count_bordered_badges(shape: &egui::Shape, fill: Color32, border: Color32) -> usize {
            match shape {
                egui::Shape::Rect(r)
                    if r.fill == fill
                        && r.stroke.color == border
                        && r.stroke.width >= 0.9
                        && (r.rect.width() - NOTEBOOK_SYNC_BADGE_SIZE).abs() <= 0.5 =>
                {
                    1
                }
                egui::Shape::Vec(items) => items
                    .iter()
                    .map(|item| count_bordered_badges(item, fill, border))
                    .sum(),
                _ => 0,
            }
        }
        fn count_sync_dots(shape: &egui::Shape, fg: Color32) -> usize {
            match shape {
                egui::Shape::Circle(c) if c.fill == fg && (c.radius - 3.5).abs() <= 0.5 => 1,
                egui::Shape::Vec(items) => items.iter().map(|item| count_sync_dots(item, fg)).sum(),
                _ => 0,
            }
        }
        fn collect_texts(shape: &egui::Shape, out: &mut Vec<String>) {
            match shape {
                egui::Shape::Text(txt) => out.push(txt.galley.text().to_string()),
                egui::Shape::Vec(items) => {
                    for item in items {
                        collect_texts(item, out);
                    }
                }
                _ => {}
            }
        }

        // Wide list row: inline sync dot + Open pill + three-dot menu button, zero bordered sync badge.
        let ctx = egui::Context::default();
        let mut row_rect = Rect::NOTHING;
        let out_wide = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 200.0))),
                ..Default::default()
            },
            |ui| {
                crate::theme::apply_light_visuals(ui.ctx());
                row_rect = draw_notebook_list_row(&mut app, ui, idx, 720.0, &[], &t);
            },
        );
        let wide_badges: usize = out_wide
            .shapes
            .iter()
            .map(|c| count_bordered_badges(&c.shape, expected_fill, expected_border))
            .sum();
        let wide_dots: usize = out_wide
            .shapes
            .iter()
            .map(|c| count_sync_dots(&c.shape, expected_fg))
            .sum();
        let mut wide_texts = Vec::new();
        for c in &out_wide.shapes {
            collect_texts(&c.shape, &mut wide_texts);
        }
        out_wide.drop_without_applying_deltas();
        assert_eq!(
            wide_badges, 0,
            "notebook list row must not draw a bordered sync badge"
        );
        assert_eq!(
            wide_dots, 1,
            "notebook list row must draw one inline sync dot"
        );
        assert!(
            wide_texts.iter().any(|s| s == "Open"),
            "expected Open pill on wide list row"
        );

        // Clicking the three-dot button opens the full notebook actions menu.
        let more_pos = pos2(row_rect.right() - 12.0 - 13.0, row_rect.center().y);
        for (time, events) in [
            (
                0.10,
                vec![
                    egui::Event::PointerMoved(more_pos),
                    egui::Event::PointerButton {
                        pos: more_pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            ),
            (
                0.12,
                vec![egui::Event::PointerButton {
                    pos: more_pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                }],
            ),
            (0.16, vec![]),
        ] {
            let out_menu = ctx.run_ui(
                egui::RawInput {
                    time: Some(time),
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 480.0))),
                    events,
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    let _ = draw_notebook_list_row(&mut app, ui, idx, 720.0, &[], &t);
                },
            );
            let mut menu_texts = Vec::new();
            for c in &out_menu.shapes {
                collect_texts(&c.shape, &mut menu_texts);
            }
            out_menu.drop_without_applying_deltas();
            if time >= 0.16 {
                for expected in [
                    "Open Notebook",
                    "Rename...",
                    "Notebook Settings...",
                    "Export Notebook...",
                    "Mark Favorite",
                    "Move to Trash...",
                ] {
                    assert!(
                        menu_texts.iter().any(|s| s == expected),
                        "expected {expected:?} in notebook list more menu, got {menu_texts:?}"
                    );
                }
            }
        }

        // Compact list row: hides Open pill, keeps sync dot and three-dot menu button.
        let compact_ctx = egui::Context::default();
        let out_compact = compact_ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 200.0))),
                ..Default::default()
            },
            |ui| {
                crate::theme::apply_light_visuals(ui.ctx());
                let _ = draw_notebook_list_row(&mut app, ui, idx, 360.0, &[], &t);
            },
        );
        let compact_dots: usize = out_compact
            .shapes
            .iter()
            .map(|c| count_sync_dots(&c.shape, expected_fg))
            .sum();
        let mut compact_texts = Vec::new();
        for c in &out_compact.shapes {
            collect_texts(&c.shape, &mut compact_texts);
        }
        out_compact.drop_without_applying_deltas();
        assert_eq!(
            compact_dots, 1,
            "compact notebook list row must draw one inline sync dot"
        );
        assert!(
            !compact_texts.iter().any(|s| s == "Open"),
            "compact notebook list row should omit Open pill like folder rows"
        );
    }

    #[test]
    fn home_header_shows_active_workspace_indicator_and_notebook_sync_badges() {
        fn collect_all(
            shape: &egui::Shape,
            out: &mut String,
            dot_colors: &mut Vec<Color32>,
            header: Rect,
        ) {
            match shape {
                egui::Shape::Text(text) => {
                    out.push_str(text.galley.text());
                    out.push('\n');
                }
                egui::Shape::Circle(circle)
                    if header.contains(circle.center) && (circle.radius - 3.0).abs() <= 0.4 =>
                {
                    dot_colors.push(circle.fill);
                }
                egui::Shape::Vec(items) => {
                    for item in items {
                        collect_all(item, out, dot_colors, header);
                    }
                }
                _ => {}
            }
        }

        fn render_home_snapshot(
            ctx: &egui::Context,
            app: &mut PaperCraftApp,
        ) -> (String, Vec<Color32>) {
            let viewport = Vec2::new(1280.0, 800.0);
            let mut text = String::new();
            let mut dots = Vec::new();
            for step in 0..3 {
                let raw = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                    time: Some(f64::from(step) * 0.05),
                    predicted_dt: 0.05,
                    ..Default::default()
                };
                let out = ctx.run_ui(raw, |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    let m = show_inner(app, ui);
                    text.clear();
                    dots.clear();
                    let _ = m.header_rect;
                });
                let header_bounds = Rect::from_min_size(Pos2::ZERO, Vec2::new(viewport.x, 56.0));
                text.clear();
                dots.clear();
                for clipped in &out.shapes {
                    collect_all(&clipped.shape, &mut text, &mut dots, header_bounds);
                }
                out.drop_without_applying_deltas();
            }
            (text, dots)
        }

        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();
        let t = Tokens::for_theme(app.session.prefs.theme);

        let (local_text, local_dots) = render_home_snapshot(&ctx, &mut app);
        assert!(
            !local_text.contains("Local · Personal"),
            "home sync button should be icon-only without pill text:\n{local_text}"
        );
        let expected_local_dot = if t.is_dark { t.accent } else { t.header_fg };
        assert!(
            local_dots.contains(&expected_local_dot),
            "expected local status dot ({expected_local_dot:?}) on header profile button, got {local_dots:?}"
        );
        for forbidden in [
            "On device",
            "Pending sync",
            "Cloud",
            "Synced to server",
            "Sync issue",
        ] {
            assert!(
                !local_text.contains(forbidden),
                "notebook card sync badge must be icon-only without {forbidden:?} text:\n{local_text}"
            );
        }

        let acct = papercraft_sync::ActiveAccountSession {
            server_url: papercraft_sync_protocol::DEFAULT_SERVER_URL.to_string(),
            user: papercraft_sync_protocol::UserProfile {
                user_id: "u-home".to_string(),
                email: Some("alex@example.com".to_string()),
                username: "alex".to_string(),
                display_name: "Alex".to_string(),
                created_at_ms: 1000,
                must_change_password: false,
                e2ee_state: Default::default(),
                encryption_mode: Default::default(),
            },
            access_token: "a".to_string(),
            refresh_token: "r".to_string(),
            access_expires_at_ms: 99_999,
            refresh_expires_at_ms: 99_999,
            device_name: "WinPC".to_string(),
            last_auth_ms: 1000,
            server_id: None,
        };
        let empty_pull = papercraft_sync_protocol::SyncPullResponse {
            server_cursor: 0,
            user: acct.user.clone(),
            notebooks: Vec::new(),
            folders: Vec::new(),
            studio_prefs: None,
            session_state: None,
            e2ee_state: Default::default(),
            encryption_mode: Default::default(),
            e2ee_key_bundle: None,
        };
        app.session.enter_online_server_session(acct, empty_pull);
        app.session
            .execute("notebook.create", &json!({ "title": "Server Notes" }))
            .unwrap();

        let (server_text, server_dots) = render_home_snapshot(&ctx, &mut app);
        let expected_server_dot = crate::account_modal::header_status_dot_color(
            app.session.sync_status_summary().connection,
            &t,
        );
        assert!(
            !server_text.contains("alex@example.com"),
            "home sync button should be icon-only without email text:\n{server_text}"
        );
        assert!(
            server_dots.contains(&expected_server_dot),
            "expected server status dot ({expected_server_dot:?}) on header sync button, got {server_dots:?}"
        );
        for forbidden in [
            "On device",
            "Pending sync",
            "Cloud",
            "Synced to server",
            "Sync issue",
        ] {
            assert!(
                !server_text.contains(forbidden),
                "notebook card sync badge must be icon-only without {forbidden:?} text:\n{server_text}"
            );
        }
    }

    #[test]
    fn notebook_sync_badges_render_icon_only_with_slashed_gray_disabled_state() {
        let statuses = [
            EntitySyncStatus::LocalOnly,
            EntitySyncStatus::PendingPush,
            EntitySyncStatus::Synced,
            EntitySyncStatus::SyncError,
        ];
        for theme in [
            papercraft_doc::UiTheme::Light,
            papercraft_doc::UiTheme::Dark,
        ] {
            let t = Tokens::for_theme(theme);
            assert_eq!(
                crate::account_modal::notebook_status_sync_icon(EntitySyncStatus::LocalOnly),
                Icon::SyncOff
            );
            assert_eq!(
                crate::account_modal::notebook_status_badge_style(EntitySyncStatus::LocalOnly, &t)
                    .1,
                t.text_muted
            );
            assert_eq!(
                crate::account_modal::notebook_status_badge_style(EntitySyncStatus::Synced, &t).0,
                "Synced to server"
            );

            for status in statuses {
                let ctx = egui::Context::default();
                let mut text = String::new();
                let raw = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(320.0, 220.0))),
                    ..Default::default()
                };
                let out = ctx.run_ui(raw, |ui| {
                    crate::theme::apply_visuals(ui.ctx(), theme);
                    let well = Rect::from_min_size(pos2(16.0, 16.0), Vec2::new(220.0, 120.0));
                    paint_notebook_sync_corner_badge(ui, well, status, &t);
                    ui.horizontal(|ui| {
                        draw_notebook_sync_pill(ui, status, &t);
                    });
                });
                fn collect_text(shape: &egui::Shape, buf: &mut String) {
                    match shape {
                        egui::Shape::Text(txt) => buf.push_str(txt.galley.text()),
                        egui::Shape::Vec(items) => {
                            for item in items {
                                collect_text(item, buf);
                            }
                        }
                        _ => {}
                    }
                }
                for clipped in &out.shapes {
                    collect_text(&clipped.shape, &mut text);
                }
                let primitives = ctx.tessellate(out.shapes.clone(), 1.0);
                out.drop_without_applying_deltas();

                assert!(
                    text.is_empty(),
                    "expected zero written text for icon-only sync badge ({status:?}), got {text:?}"
                );
                let expected_fg = crate::account_modal::notebook_status_badge_style(status, &t).1;
                let has_fg_mesh = primitives.iter().any(|clipped| {
                    matches!(
                        &clipped.primitive,
                        egui::epaint::Primitive::Mesh(mesh)
                            if mesh.vertices.iter().any(|v| v.color == expected_fg)
                    )
                });
                assert!(
                    has_fg_mesh,
                    "expected icon mesh tinted with {expected_fg:?} for {status:?} in {theme:?}"
                );
            }
        }
    }

    #[test]
    fn notebook_cards_render_bordered_sync_icon_badge_with_theme_invariant_colors() {
        use papercraft_color::Color;
        use papercraft_doc::{InfiniteThemeConfig, UiTheme};

        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();
        let folder_tree = Vec::new();
        let pink = Color::from_hex("#E11D48").unwrap();
        for base_theme in [UiTheme::Light, UiTheme::Dark] {
            let base_t = Tokens::for_theme(base_theme);
            let inf_t = Tokens::for_theme_with_infinite(
                base_theme,
                InfiniteThemeConfig {
                    enabled: true,
                    custom_color: Some(pink),
                    tint_intensity: 100.0,
                    ..InfiniteThemeConfig::default()
                },
            );
            let status = app.session.notebook_sync_status(0);
            let (_, expected_fg, expected_fill, expected_border) =
                crate::account_modal::notebook_status_badge_style(status, &base_t);
            assert_eq!(
                crate::account_modal::notebook_status_badge_style(status, &inf_t),
                (
                    crate::account_modal::notebook_status_badge_style(status, &base_t).0,
                    expected_fg,
                    expected_fill,
                    expected_border
                )
            );

            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(360.0, 280.0))),
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                crate::theme::apply_visuals_with_infinite(
                    ui.ctx(),
                    base_theme,
                    InfiniteThemeConfig {
                        enabled: true,
                        custom_color: Some(pink),
                        tint_intensity: 100.0,
                        ..InfiniteThemeConfig::default()
                    },
                );
                draw_notebook_card(&mut app, ui, 0, 260.0, &folder_tree, &inf_t);
            });

            fn has_bordered_badge(shape: &egui::Shape, fill: Color32, border: Color32) -> bool {
                match shape {
                    egui::Shape::Rect(r) => {
                        r.fill == fill
                            && r.stroke.color == border
                            && r.stroke.width >= 0.9
                            && (r.rect.width() - INLINE_NOTEBOOK_SYNC_BADGE_SIZE).abs() <= 0.5
                    }
                    egui::Shape::Vec(items) => items
                        .iter()
                        .any(|item| has_bordered_badge(item, fill, border)),
                    _ => false,
                }
            }
            fn has_sync_dot(shape: &egui::Shape, fg: Color32) -> bool {
                match shape {
                    egui::Shape::Circle(c) => c.fill == fg && (c.radius - 3.5).abs() <= 0.5,
                    egui::Shape::Vec(items) => items.iter().any(|item| has_sync_dot(item, fg)),
                    _ => false,
                }
            }

            assert!(
                out.shapes
                    .iter()
                    .any(|c| has_sync_dot(&c.shape, expected_fg)),
                "expected plain sync color dot on notebook card in {base_theme:?}"
            );
            assert!(
                !out.shapes.iter().any(|c| has_bordered_badge(
                    &c.shape,
                    expected_fill,
                    expected_border
                )),
                "notebook card must render sync dot instead of a bordered icon badge"
            );
            out.drop_without_applying_deltas();
        }
    }

    #[test]
    fn sync_badge_centers_icon_symmetrically_across_scales_and_aligns_with_card_title() {
        let t = Tokens::dark();
        let (_, expected_fg, expected_fill, expected_border) =
            crate::account_modal::notebook_status_badge_style(EntitySyncStatus::PendingPush, &t);

        for ppp in [1.0_f32, 1.25, 1.5, 2.0] {
            for size in [INLINE_NOTEBOOK_SYNC_BADGE_SIZE, NOTEBOOK_SYNC_BADGE_SIZE] {
                let ctx = egui::Context::default();
                ctx.set_pixels_per_point(ppp);
                let out = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(120.0, 120.0))),
                        ..Default::default()
                    },
                    |ui| {
                        let rect = Rect::from_center_size(pos2(33.3, 41.7), Vec2::splat(size));
                        paint_notebook_sync_icon_badge(
                            ui.painter(),
                            rect,
                            EntitySyncStatus::PendingPush,
                            &t,
                        );
                    },
                );
                let effective_ppp = out.pixels_per_point;
                let badge_rect = out
                    .shapes
                    .iter()
                    .find_map(|c| match &c.shape {
                        egui::Shape::Rect(r)
                            if r.fill == expected_fill && r.stroke.color == expected_border =>
                        {
                            Some(r.rect)
                        }
                        _ => None,
                    })
                    .expect("expected snapped sync badge rect");

                let expected_px = (size * effective_ppp).round();
                assert!(
                    (badge_rect.width() * effective_ppp - expected_px).abs() <= 1e-3
                        && (badge_rect.height() * effective_ppp - expected_px).abs() <= 1e-3,
                    "badge rect {badge_rect:?} not snapped to {expected_px}px at ppp={effective_ppp}"
                );

                let primitives = ctx.tessellate(out.shapes.clone(), effective_ppp);
                out.drop_without_applying_deltas();
                let icon_rect = primitives
                    .iter()
                    .find_map(|clipped| {
                        let egui::epaint::Primitive::Mesh(mesh) = &clipped.primitive else {
                            return None;
                        };
                        if mesh.texture_id == egui::TextureId::default()
                            || !mesh.vertices.iter().any(|v| v.color == expected_fg)
                        {
                            return None;
                        }
                        let mut b = Rect::NOTHING;
                        for v in &mesh.vertices {
                            b.extend_with(v.pos);
                        }
                        Some(b)
                    })
                    .expect("expected tinted sync icon mesh");

                let left_pad = icon_rect.left() - badge_rect.left();
                let right_pad = badge_rect.right() - icon_rect.right();
                let top_pad = icon_rect.top() - badge_rect.top();
                let bottom_pad = badge_rect.bottom() - icon_rect.bottom();
                assert!(
                    (left_pad - right_pad).abs() * effective_ppp <= 0.05
                        && (top_pad - bottom_pad).abs() * effective_ppp <= 0.05,
                    "sync icon asymmetric inside badge at ppp={effective_ppp}, size={size}: L={left_pad}, R={right_pad}, T={top_pad}, B={bottom_pad}"
                );
                assert!(
                    icon_rect.width() >= size * 0.72,
                    "expected larger inner sync icon (>=72% of badge={size}), got {}",
                    icon_rect.width()
                );
            }
        }

        // Verify card title and sync dot sit vertically aligned with optical title bounds.
        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();
        let _ = app
            .session
            .execute("notebook.rename", &json!({ "title": "Daily Notebook" }));
        let expected_title = app.session.doc.title.clone();
        let card_status = app.session.notebook_sync_status(0);
        let (_, card_fg, _, _) = crate::account_modal::notebook_status_badge_style(card_status, &t);
        let folder_tree = Vec::new();
        let out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(360.0, 280.0))),
                ..Default::default()
            },
            |ui| {
                crate::theme::apply_visuals(ui.ctx(), papercraft_doc::UiTheme::Dark);
                draw_notebook_card(&mut app, ui, 0, 260.0, &folder_tree, &t);
            },
        );
        fn find_card_rects(
            shape: &egui::Shape,
            expected_title: &str,
            card_fg: Color32,
            badge_r: &mut Rect,
            title_r: &mut Rect,
        ) {
            match shape {
                egui::Shape::Circle(c) if c.fill == card_fg => {
                    *badge_r = Rect::from_center_size(c.center, Vec2::splat(c.radius * 2.0));
                }
                egui::Shape::Text(txt) if txt.galley.text() == expected_title => {
                    *title_r = Rect::from_min_size(txt.pos, txt.galley.size());
                }
                egui::Shape::Vec(items) => {
                    for item in items {
                        find_card_rects(item, expected_title, card_fg, badge_r, title_r);
                    }
                }
                _ => {}
            }
        }
        let mut badge_r = Rect::NOTHING;
        let mut title_r = Rect::NOTHING;
        for c in &out.shapes {
            find_card_rects(
                &c.shape,
                &expected_title,
                card_fg,
                &mut badge_r,
                &mut title_r,
            );
        }
        out.drop_without_applying_deltas();
        assert!(badge_r.is_positive() && title_r.is_positive());
        assert!(
            (badge_r.center().y - title_r.center().y).abs() <= 2.5
                && badge_r.right() < title_r.left(),
            "sync dot {badge_r:?} must align cleanly inline before title {title_r:?}"
        );
    }

    #[test]
    fn brand_wordmark_uses_display_font_and_theme_appropriate_craft_color() {
        let brand_cyan = Color32::from_rgb(0x82, 0xCA, 0xF2);
        for (theme, expected_craft_color) in [
            (papercraft_doc::UiTheme::Dark, brand_cyan),
            (
                papercraft_doc::UiTheme::Light,
                Color32::from_rgb(0x2B, 0x75, 0x98),
            ),
        ] {
            let mut app = PaperCraftApp::default();
            app.session
                .execute("theme.set", &json!({ "theme": theme }))
                .unwrap();
            let ctx = egui::Context::default();
            let viewport = Vec2::new(1280.0, 800.0);
            let mut header_rect = Rect::NOTHING;
            let mut wordmark_sections: Vec<(String, egui::FontFamily, Color32)> = Vec::new();
            for _ in 0..2 {
                let raw = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                    ..Default::default()
                };
                let out = ctx.run_ui(raw, |ui| {
                    crate::theme::apply_visuals(ui.ctx(), theme);
                    header_rect = show_inner(&mut app, ui).header_rect;
                });
                wordmark_sections.clear();
                fn find_wordmark(
                    shape: &egui::Shape,
                    header: Rect,
                    out: &mut Vec<(String, egui::FontFamily, Color32)>,
                ) {
                    match shape {
                        egui::Shape::Text(text)
                            if header.contains(text.visual_bounding_rect().center())
                                && text.galley.text() == "Paper Craft" =>
                        {
                            let raw_text = text.galley.job.text.as_str();
                            for sec in &text.galley.job.sections {
                                if let Some(slice) =
                                    raw_text.get(sec.byte_range.start.0..sec.byte_range.end.0)
                                {
                                    out.push((
                                        slice.to_string(),
                                        sec.format.font_id.family.clone(),
                                        sec.format.color,
                                    ));
                                }
                            }
                        }
                        egui::Shape::Vec(items) => {
                            for item in items {
                                find_wordmark(item, header, out);
                            }
                        }
                        _ => {}
                    }
                }
                for clipped in &out.shapes {
                    find_wordmark(&clipped.shape, header_rect, &mut wordmark_sections);
                }
                out.drop_without_applying_deltas();
            }

            let expected_family = egui::FontFamily::Name(crate::BRAND_DISPLAY_FAMILY.into());
            let tokens = Tokens::for_theme(theme);
            let expected_sections = if tokens.header_fg == expected_craft_color {
                vec![(
                    "Paper Craft".to_string(),
                    expected_family,
                    expected_craft_color,
                )]
            } else {
                vec![
                    (
                        "Paper ".to_string(),
                        expected_family.clone(),
                        tokens.header_fg,
                    ),
                    ("Craft".to_string(), expected_family, expected_craft_color),
                ]
            };
            assert_eq!(
                wordmark_sections, expected_sections,
                "unexpected header wordmark styling for {theme:?}"
            );
        }
    }

    fn render_home_theme_view_modes(
        app: &mut PaperCraftApp,
        mut verify: impl FnMut(papercraft_doc::UiTheme, LibraryViewMode, &HomeMetrics, &str),
    ) {
        fn collect_all(shape: &egui::Shape, out: &mut String) {
            match shape {
                egui::Shape::Text(text) => {
                    out.push_str(text.galley.text());
                    out.push('\n');
                }
                egui::Shape::Vec(items) => {
                    for item in items {
                        collect_all(item, out);
                    }
                }
                _ => {}
            }
        }

        for theme in [
            papercraft_doc::UiTheme::Light,
            papercraft_doc::UiTheme::Dark,
        ] {
            app.session
                .execute("theme.set", &json!({ "theme": theme }))
                .unwrap();
            for view_mode in [LibraryViewMode::Grid, LibraryViewMode::List] {
                app.session
                    .execute("library.setViewPrefs", &json!({ "view_mode": view_mode }))
                    .unwrap();
                let ctx = egui::Context::default();
                let viewport = Vec2::new(1280.0, 800.0);
                let mut metrics = HomeMetrics {
                    header_rect: Rect::NOTHING,
                    sidebar_rect: None,
                    drawer_rect: None,
                    content_rect: Rect::NOTHING,
                    folder_tile_rects: Vec::new(),
                    card_rects: Vec::new(),
                    create_card_rect: None,
                    first_card_actions_rect: Rect::NOTHING,
                };
                let mut rendered_text = String::new();
                for step in 0..3 {
                    let raw = egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                        time: Some(f64::from(step) * 0.05),
                        predicted_dt: 0.05,
                        ..Default::default()
                    };
                    let out = ctx.run_ui(raw, |ui| {
                        crate::theme::apply_visuals(ui.ctx(), theme);
                        metrics = show_inner(app, ui);
                    });
                    rendered_text.clear();
                    for clipped in &out.shapes {
                        collect_all(&clipped.shape, &mut rendered_text);
                    }
                    out.drop_without_applying_deltas();
                }
                verify(theme, view_mode, &metrics, &rendered_text);
            }
        }
    }

    #[test]
    fn empty_clean_desktop_library_renders_without_demo_clutter_in_light_and_dark_themes() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!(
            "papercraft_ui_empty_desktop_{}_{}",
            std::process::id(),
            nanos
        ));
        let _ = std::fs::remove_dir_all(&dir);
        struct TempDirGuard(std::path::PathBuf);
        impl Drop for TempDirGuard {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let _guard = TempDirGuard(dir.clone());

        let mut app = PaperCraftApp::new(
            papercraft_engine::Session::open_desktop_library(dir),
            crate::PlatformHooks::default(),
        );
        assert!(app.session.notebooks.is_empty());
        assert!(app.session.prefs.library_folders.is_empty());
        assert!(app.session.prefs.library_tag_colors.is_empty());

        render_home_theme_view_modes(&mut app, |theme, view_mode, metrics, rendered_text| {
            assert!(
                metrics.card_rects.is_empty(),
                "expected zero notebook cards on fresh desktop ({theme:?}, {view_mode:?})"
            );
            assert!(
                metrics.create_card_rect.is_some(),
                "expected New Notebook affordance on fresh desktop ({theme:?}, {view_mode:?})"
            );
            assert!(rendered_text.contains("Library"));
            assert!(rendered_text.contains("0 notebooks"));
            assert!(
                rendered_text.contains("New Notebook")
                    || rendered_text.contains("Create New Notebook...")
            );
            for demo in ["Sample Notebook", "Notes", "#example"] {
                assert!(
                    !rendered_text.contains(demo),
                    "demo item `{demo}` leaked onto clean desktop ({theme:?}, {view_mode:?}):\n{rendered_text}"
                );
            }
        });
    }

    #[test]
    fn web_demo_library_renders_single_notebook_folder_and_tag_in_light_and_dark_themes() {
        let mut app = PaperCraftApp::new(
            papercraft_engine::Session::open_web_storage(None),
            crate::PlatformHooks::default(),
        );
        app.view.active_modal = None;
        assert_eq!(app.session.notebooks.len(), 1);
        assert_eq!(app.session.prefs.library_folders, vec!["Notes".to_string()]);
        assert!(app.session.prefs.library_folder_colors.is_empty());
        assert_eq!(app.session.prefs.library_tag_colors.len(), 1);
        assert!(app.session.prefs.tag_color("example").is_some());

        render_home_theme_view_modes(&mut app, |theme, view_mode, metrics, rendered_text| {
            // Sample Notebook lives inside the "Notes" folder, so root Library shows the folder card
            // without duplicating the filed notebook below.
            assert_eq!(
                metrics.folder_tile_rects.len(),
                1,
                "expected Notes folder card on fresh web ({theme:?}, {view_mode:?})"
            );
            assert!(
                metrics.card_rects.is_empty(),
                "filed demo notebook should not duplicate in root Library ({theme:?}, {view_mode:?})"
            );
            assert!(
                metrics.create_card_rect.is_some(),
                "expected New Notebook affordance on fresh web ({theme:?}, {view_mode:?})"
            );
            assert!(rendered_text.contains("1 notebook"));
            assert!(rendered_text.contains("Notes"));
            assert!(rendered_text.contains("example"));
            for retired in [
                "Data Structures & Algorithms",
                "Linear Algebra",
                "Computer Science",
                "Mathematics",
            ] {
                assert!(
                    !rendered_text.contains(retired),
                    "retired multi-demo item `{retired}` appeared on web ({theme:?}, {view_mode:?}):\n{rendered_text}"
                );
            }
        });
    }

    #[test]
    fn type_sort_separates_plain_notebooks_from_pdf_backed_notebooks() {
        let plain = Document {
            id: "plain".to_string(),
            title: "Plain".to_string(),
            ..Default::default()
        };
        let mut imported = Document {
            id: "imported".to_string(),
            title: "Imported".to_string(),
            ..Default::default()
        };
        imported.pdf_documents.push(papercraft_doc::EmbeddedPdf {
            name: "Imported.pdf".to_string(),
            bytes: std::sync::Arc::new(b"%PDF-1.4\n".to_vec()),
        });

        assert_eq!(notebook_content_type_rank(&plain), 0);
        assert_eq!(notebook_content_type_rank(&imported), 1);
        assert_eq!(
            compare_notebook_sort_order(&plain, &imported, 0, 1, LibrarySortBy::Type, true),
            std::cmp::Ordering::Less
        );
        assert_eq!(
            compare_notebook_sort_order(&plain, &imported, 0, 1, LibrarySortBy::Type, false),
            std::cmp::Ordering::Greater
        );
    }

    #[test]
    fn matching_notebook_indices_is_order_independent_for_inverted_slot_orders() {
        let mut english = papercraft_doc::Document {
            id: "nb-english".to_string(),
            title: "English for Everyone English Grammar".to_string(),
            created_at_ms: 1_000,
            updated_at_ms: 5_000,
            meta_updated_at_ms: 5_000,
            ..Default::default()
        };
        english.sync_active_to_pages();
        let mut daily = papercraft_doc::Document {
            id: "nb-daily".to_string(),
            title: "Daily Notebook".to_string(),
            created_at_ms: 2_000,
            updated_at_ms: 2_000,
            meta_updated_at_ms: 2_000,
            ..Default::default()
        };
        daily.sync_active_to_pages();

        let make_app = |docs: Vec<papercraft_doc::Document>| {
            let mut session = papercraft_engine::Session::open_web_cache(None);
            session.notebooks = docs.into_iter().map(std::sync::Arc::new).collect();
            session.active_notebook = 0;
            session.doc = std::sync::Arc::clone(&session.notebooks[0]);
            PaperCraftApp::new(session, crate::PlatformHooks::default())
        };

        let mut app_a = make_app(vec![english.clone(), daily.clone()]);
        let mut app_b = make_app(vec![daily.clone(), english.clone()]);

        for sort_by in [
            papercraft_doc::LibrarySortBy::ModifiedDate,
            papercraft_doc::LibrarySortBy::Type,
            papercraft_doc::LibrarySortBy::Name,
        ] {
            for asc in [false, true] {
                app_a.session.prefs.library_sort_by = sort_by;
                app_a.session.prefs.library_sort_ascending = asc;
                app_b.session.prefs.library_sort_by = sort_by;
                app_b.session.prefs.library_sort_ascending = asc;

                let ids_a: Vec<&str> = matching_notebook_indices(&app_a)
                    .into_iter()
                    .map(|idx| app_a.session.notebooks[idx].id.as_str())
                    .collect();
                let ids_b: Vec<&str> = matching_notebook_indices(&app_b)
                    .into_iter()
                    .map(|idx| app_b.session.notebooks[idx].id.as_str())
                    .collect();
                assert_eq!(
                    ids_a, ids_b,
                    "sort order diverged on inverted slots for {sort_by:?} asc={asc}"
                );
            }
        }

        // Equal updated_at_ms (such as post-conversion ties) must still sort identically.
        let mut tied_english = english;
        tied_english.updated_at_ms = 9_000;
        let mut tied_daily = daily;
        tied_daily.updated_at_ms = 9_000;
        let mut tied_a = make_app(vec![tied_english.clone(), tied_daily.clone()]);
        let mut tied_b = make_app(vec![tied_daily, tied_english]);
        tied_a.session.prefs.library_sort_by = papercraft_doc::LibrarySortBy::ModifiedDate;
        tied_a.session.prefs.library_sort_ascending = false;
        tied_b.session.prefs.library_sort_by = papercraft_doc::LibrarySortBy::ModifiedDate;
        tied_b.session.prefs.library_sort_ascending = false;

        let ids_a: Vec<&str> = matching_notebook_indices(&tied_a)
            .into_iter()
            .map(|idx| tied_a.session.notebooks[idx].id.as_str())
            .collect();
        let ids_b: Vec<&str> = matching_notebook_indices(&tied_b)
            .into_iter()
            .map(|idx| tied_b.session.notebooks[idx].id.as_str())
            .collect();
        assert_eq!(ids_a, ids_b);
    }

    #[test]
    fn home_header_profile_button_opens_profile_without_sync_shortcut() {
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
        let viewport = Vec2::new(1280.0, 800.0);

        let mut profile_w = 0.0_f32;
        let mut header_rect = Rect::NOTHING;
        let mut header_text = String::new();
        for step in 0..4 {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                    time: Some(f64::from(step) * 0.05),
                    predicted_dt: 0.05,
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    profile_w = crate::icons::sidebar_edge_button_sized_width(
                        ui,
                        "",
                        None,
                        crate::icons::SidebarEdgeSize::Toolbar,
                    );
                    header_rect = draw_home_header(&mut app, ui, false, &Tokens::light());
                },
            );
            header_text.clear();
            for c in &out.shapes {
                fn collect(shape: &egui::Shape, buf: &mut String) {
                    match shape {
                        egui::Shape::Text(t) => {
                            buf.push_str(t.galley.text());
                            buf.push('\n');
                        }
                        egui::Shape::Vec(v) => {
                            for item in v {
                                collect(item, buf);
                            }
                        }
                        _ => {}
                    }
                }
                collect(&c.shape, &mut header_text);
            }
            out.drop_without_applying_deltas();
        }
        assert!(
            !header_text.contains("Sync") && !header_text.contains("Offline"),
            "Home header must not include a Sync shortcut or label: {header_text}"
        );

        let profile_pos = pos2(
            header_rect.right() - profile_w * 0.5,
            header_rect.center().y,
        );
        for (idx, pressed) in [true, false].into_iter().enumerate() {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                    time: Some(0.30 + f64::from(idx as u32) * 0.04),
                    predicted_dt: 0.04,
                    events: vec![
                        egui::Event::PointerMoved(profile_pos),
                        egui::Event::PointerButton {
                            pos: profile_pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    let _ = draw_home_header(&mut app, ui, false, &Tokens::light());
                },
            );
            out.drop_without_applying_deltas();
        }
        assert!(
            app.view.inspector_open,
            "clicking the Home profile button must open Profile & Settings"
        );
        assert_eq!(
            sync_dispatches.load(Ordering::Relaxed),
            0,
            "the removed Home Sync button must not dispatch manual sync"
        );
        app.view.inspector_open = false;

        let acct = papercraft_sync::ActiveAccountSession {
            server_url: papercraft_sync_protocol::DEFAULT_SERVER_URL.to_string(),
            user: papercraft_sync_protocol::UserProfile {
                user_id: "u-home-sync".to_string(),
                email: Some("alex@example.com".to_string()),
                username: "alex".to_string(),
                display_name: "Alex".to_string(),
                created_at_ms: 1000,
                must_change_password: false,
                e2ee_state: Default::default(),
                encryption_mode: Default::default(),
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
            session_state: None,
            e2ee_state: Default::default(),
            encryption_mode: Default::default(),
            e2ee_key_bundle: None,
        };
        app.session.enter_online_server_session(acct, pull);
        for (idx, pressed) in [true, false].into_iter().enumerate() {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                    time: Some(0.50 + f64::from(idx as u32) * 0.04),
                    predicted_dt: 0.04,
                    events: vec![
                        egui::Event::PointerMoved(profile_pos),
                        egui::Event::PointerButton {
                            pos: profile_pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    let _ = draw_home_header(&mut app, ui, false, &Tokens::light());
                },
            );
            out.drop_without_applying_deltas();
        }
        assert_eq!(
            sync_dispatches.load(Ordering::Relaxed),
            0,
            "the Home profile button must not dispatch manual sync"
        );
    }

    #[test]
    fn home_header_alpha_badge_follows_theme_and_infinite_accents() {
        use papercraft_doc::{InfiniteThemeConfig, UiTheme};

        let expected_stage =
            papercraft_doc::header_stage_badge_label(env!("CARGO_PKG_VERSION"), false);
        let cases = [
            (UiTheme::Dark, InfiniteThemeConfig::default()),
            (UiTheme::Light, InfiniteThemeConfig::default()),
            (
                UiTheme::Dark,
                InfiniteThemeConfig {
                    enabled: true,
                    hue_degrees: 140.0,
                    saturation_percent: 175.0,
                    ..InfiniteThemeConfig::default()
                },
            ),
            (
                UiTheme::Light,
                InfiniteThemeConfig {
                    enabled: true,
                    hue_degrees: 140.0,
                    saturation_percent: 175.0,
                    ..InfiniteThemeConfig::default()
                },
            ),
        ];

        for (theme, infinite) in cases {
            let mut app = PaperCraftApp::default();
            app.session
                .execute(
                    "theme.set",
                    &json!({
                        "theme": theme,
                        "infinite_enabled": infinite.enabled,
                        "infinite_hue": infinite.hue_degrees,
                        "infinite_saturation": infinite.saturation_percent,
                    }),
                )
                .unwrap();

            let expected = Tokens::for_prefs(&app.session.prefs);
            let ctx = egui::Context::default();
            let viewport = Vec2::new(1280.0, 800.0);
            let mut header_rect = Rect::NOTHING;
            let mut wordmark_rect = None;
            let mut alpha_text_rect = None;
            let mut alpha_text_color = None;
            let mut subtitle_rect = None;
            let mut header_rects = Vec::new();

            for _ in 0..2 {
                let raw = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                    ..Default::default()
                };
                let out = ctx.run_ui(raw, |ui| {
                    crate::theme::apply_prefs_visuals(ui.ctx(), &app.session.prefs);
                    header_rect = show_inner(&mut app, ui).header_rect;
                });

                wordmark_rect = None;
                alpha_text_rect = None;
                alpha_text_color = None;
                subtitle_rect = None;
                header_rects.clear();

                struct HeaderScan<'a> {
                    header: Rect,
                    expected_stage: Option<&'static str>,
                    wordmark_rect: &'a mut Option<Rect>,
                    alpha_text_rect: &'a mut Option<Rect>,
                    alpha_text_color: &'a mut Option<Color32>,
                    subtitle_rect: &'a mut Option<Rect>,
                    header_rects: &'a mut Vec<Rect>,
                }

                fn scan(shape: &egui::Shape, s: &mut HeaderScan<'_>) {
                    match shape {
                        egui::Shape::Text(text)
                            if s.header.contains(text.visual_bounding_rect().center()) =>
                        {
                            let txt = text.galley.text();
                            if txt == "Paper Craft" {
                                *s.wordmark_rect = Some(text.visual_bounding_rect());
                            } else if s.expected_stage == Some(txt) {
                                *s.alpha_text_rect = Some(text.visual_bounding_rect());
                                *s.alpha_text_color =
                                    text.galley.job.sections.first().map(|sec| sec.format.color);
                            } else if txt == "Notebooks Library" {
                                *s.subtitle_rect = Some(text.visual_bounding_rect());
                            }
                        }
                        egui::Shape::Rect(rs)
                            if s.header.contains(rs.rect.center()) && rs.rect.width() < 120.0 =>
                        {
                            s.header_rects.push(rs.rect);
                        }
                        egui::Shape::Vec(items) => {
                            for item in items {
                                scan(item, s);
                            }
                        }
                        _ => {}
                    }
                }

                let mut scanner = HeaderScan {
                    header: header_rect,
                    expected_stage,
                    wordmark_rect: &mut wordmark_rect,
                    alpha_text_rect: &mut alpha_text_rect,
                    alpha_text_color: &mut alpha_text_color,
                    subtitle_rect: &mut subtitle_rect,
                    header_rects: &mut header_rects,
                };
                for clipped in &out.shapes {
                    scan(&clipped.shape, &mut scanner);
                }
                out.drop_without_applying_deltas();
            }

            let wm_r = wordmark_rect.expect("expected Paper Craft wordmark");
            let sub_r = subtitle_rect.expect("expected Notebooks Library subtitle");

            if let Some(stage) = expected_stage {
                let txt_r = alpha_text_rect.unwrap_or_else(|| {
                    panic!("expected stage label text {stage}");
                });
                assert!(
                    !header_rects.iter().any(|r| r.contains(txt_r.center())),
                    "{stage} label must render as plain borderless text without a pill rect: txt={txt_r:?}, rects={header_rects:?}"
                );
                assert!(
                    txt_r.left() > wm_r.right() && txt_r.right() < sub_r.left(),
                    "expected {stage} text ({txt_r:?}) between wordmark ({wm_r:?}) and subtitle ({sub_r:?})"
                );
                assert!(
                    (txt_r.center().y - header_rect.center().y).abs() <= 2.5,
                    "expected {stage} text vertically centered in header: txt={txt_r:?}, header={header_rect:?}"
                );
                assert_eq!(alpha_text_color, Some(expected.header_fg_muted));
            }
        }

        // Narrow viewport hides the subtitle while keeping the stage badge visible beside Paper Craft.
        let mut narrow_app = PaperCraftApp::default();
        let ctx = egui::Context::default();
        let mut narrow_texts = Vec::new();
        for _ in 0..2 {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(640.0, 640.0))),
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                crate::theme::apply_prefs_visuals(ui.ctx(), &narrow_app.session.prefs);
                let _ = show_inner(&mut narrow_app, ui);
            });
            narrow_texts.clear();
            fn collect(shape: &egui::Shape, out: &mut Vec<String>) {
                match shape {
                    egui::Shape::Text(t) => out.push(t.galley.text().to_string()),
                    egui::Shape::Vec(items) => {
                        for item in items {
                            collect(item, out);
                        }
                    }
                    _ => {}
                }
            }
            for c in &out.shapes {
                collect(&c.shape, &mut narrow_texts);
            }
            out.drop_without_applying_deltas();
        }
        assert!(narrow_texts.iter().any(|t| t == "Paper Craft"));
        if let Some(stage) = expected_stage {
            assert!(narrow_texts.iter().any(|t| t == stage));
        }
        assert!(!narrow_texts.iter().any(|t| t == "Notebooks Library"));
    }

    #[test]
    fn home_header_stays_single_row_on_mobile_widths() {
        for pos in [
            papercraft_doc::ToolbarPosition::Top,
            papercraft_doc::ToolbarPosition::Bottom,
        ] {
            for width in [320.0_f32, 360.0, 390.0, 412.0, 430.0] {
                let mut app = PaperCraftApp::default();
                app.session.prefs.toolbar_position = pos;
                let ctx = egui::Context::default();
                let mut metrics = None;
                let mut wordmark_rect = None;
                let mut last_shapes = Vec::new();
                for _ in 0..2 {
                    let out = ctx.run_ui(
                        egui::RawInput {
                            screen_rect: Some(Rect::from_min_size(
                                Pos2::ZERO,
                                Vec2::new(width, 800.0),
                            )),
                            ..Default::default()
                        },
                        |ui| {
                            app.install_rich_fonts_if_needed(ui.ctx());
                            crate::theme::apply_prefs_visuals(ui.ctx(), &app.session.prefs);
                            metrics = Some(show_inner(&mut app, ui));
                        },
                    );
                    last_shapes = out.shapes.clone();
                    out.drop_without_applying_deltas();
                }
                let m = metrics.expect("home metrics");
                let expected_h = HEADER_ROW_HEIGHT + 10.0;
                assert!(
                    (m.header_rect.height() - expected_h).abs() <= 2.0,
                    "mobile home header ({pos:?}, width={width}) wrapped to height {} instead of single row ~{expected_h}",
                    m.header_rect.height()
                );

                fn find_wordmark(shape: &egui::Shape, header: Rect) -> Option<Rect> {
                    match shape {
                        egui::Shape::Text(text)
                            if text.galley.text() == "Paper Craft"
                                && header.contains(text.visual_bounding_rect().center()) =>
                        {
                            Some(text.visual_bounding_rect())
                        }
                        egui::Shape::Vec(items) => {
                            items.iter().find_map(|item| find_wordmark(item, header))
                        }
                        _ => None,
                    }
                }
                for c in &last_shapes {
                    if let Some(r) = find_wordmark(&c.shape, m.header_rect) {
                        wordmark_rect = Some(r);
                    }
                }
                if width >= 360.0 {
                    let wm = wordmark_rect.unwrap_or_else(|| {
                        panic!("expected 'Paper Craft' wordmark on width={width}")
                    });
                    let icons_left = width - 44.0 - 3.0 * HEADER_ROW_HEIGHT - 12.0;
                    assert!(
                        wm.right() <= icons_left + 1.0,
                        "wordmark {wm:?} overlapped header icons starting at x={icons_left} (width={width})"
                    );
                }
            }
        }
    }

    #[test]
    fn mobile_logo_arrow_toggles_library_sidebar_overlay_and_navigates() {
        let mut app = PaperCraftApp::default();
        app.session
            .execute("library.folder.create", &json!({ "path": "Studies" }))
            .unwrap();
        let ctx = egui::Context::default();
        let mobile = Vec2::new(390.0, 844.0);

        let run_frame = |app: &mut PaperCraftApp,
                         size: Vec2,
                         time: f64,
                         events: Vec<egui::Event>|
         -> (HomeMetrics, Vec<egui::epaint::ClippedShape>) {
            let mut metrics = None;
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ui| {
                    app.install_rich_fonts_if_needed(ui.ctx());
                    crate::theme::apply_prefs_visuals(ui.ctx(), &app.session.prefs);
                    metrics = Some(show_inner(app, ui));
                },
            );
            let shapes = out.shapes.clone();
            out.drop_without_applying_deltas();
            (metrics.expect("home metrics"), shapes)
        };

        let (m0, _) = run_frame(&mut app, mobile, 0.0, Vec::new());
        assert!(m0.sidebar_rect.is_none());
        assert!(!app.view.library_sidebar_drawer_open);

        // Click the brand logo + arrow toggle to open the real Library sidebar overlay.
        let logo_pos = pos2(m0.header_rect.left() + 30.0, m0.header_rect.center().y);
        let _ = run_frame(
            &mut app,
            mobile,
            0.05,
            vec![
                egui::Event::PointerMoved(logo_pos),
                egui::Event::PointerButton {
                    pos: logo_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        let _ = run_frame(
            &mut app,
            mobile,
            0.10,
            vec![egui::Event::PointerButton {
                pos: logo_pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(app.view.library_sidebar_drawer_open);
        assert!(!app.view.inspector_open);

        let mut drawer_m = m0;
        let mut drawer_shapes = Vec::new();
        for step in 0..8 {
            let (m, s) = run_frame(&mut app, mobile, 0.15 + step as f64 * 0.06, Vec::new());
            drawer_m = m;
            drawer_shapes = s;
        }
        let sidebar = drawer_m
            .sidebar_rect
            .expect("expected slide-out Library sidebar drawer rect on mobile");
        assert!(sidebar.width() > 200.0 && sidebar.right() < mobile.x);

        // Clicking a folder inside the overlay navigates and closes the drawer.
        fn find_text_in(shape: &egui::Shape, region: Rect, needle: &str) -> Option<Rect> {
            match shape {
                egui::Shape::Text(t)
                    if t.galley.text() == needle
                        && region.contains(t.visual_bounding_rect().center()) =>
                {
                    Some(t.visual_bounding_rect())
                }
                egui::Shape::Vec(items) => items
                    .iter()
                    .find_map(|item| find_text_in(item, region, needle)),
                _ => None,
            }
        }
        let studies_pos = drawer_shapes
            .iter()
            .rev()
            .find_map(|c| find_text_in(&c.shape, sidebar, "Studies"))
            .expect("expected 'Studies' inside slide-out sidebar")
            .center();
        let _ = run_frame(
            &mut app,
            mobile,
            0.70,
            vec![
                egui::Event::PointerMoved(studies_pos),
                egui::Event::PointerButton {
                    pos: studies_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        let _ = run_frame(
            &mut app,
            mobile,
            0.75,
            vec![egui::Event::PointerButton {
                pos: studies_pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert_eq!(
            current_scope(&app),
            LibraryScope::Folder("Studies".to_string())
        );
        assert!(!app.view.library_sidebar_drawer_open);

        // Re-open sidebar overlay, then verify clicking the scrim closes it.
        app.view.library_sidebar_drawer_open = true;
        for step in 0..8 {
            let _ = run_frame(&mut app, mobile, 0.80 + step as f64 * 0.06, Vec::new());
        }
        let scrim_pos = pos2(mobile.x - 16.0, mobile.y * 0.5);
        let _ = run_frame(
            &mut app,
            mobile,
            1.35,
            vec![
                egui::Event::PointerMoved(scrim_pos),
                egui::Event::PointerButton {
                    pos: scrim_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        let _ = run_frame(
            &mut app,
            mobile,
            1.40,
            vec![egui::Event::PointerButton {
                pos: scrim_pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(!app.view.library_sidebar_drawer_open);

        // Opening Profile closes the sidebar overlay; widening to desktop clears it too.
        app.view.library_sidebar_drawer_open = true;
        crate::open_profile_drawer(&mut app);
        assert!(!app.view.library_sidebar_drawer_open);
        assert!(app.view.inspector_open);

        app.view.library_sidebar_drawer_open = true;
        let (desktop_m, _) = run_frame(&mut app, Vec2::new(1280.0, 800.0), 1.50, Vec::new());
        assert!(!app.view.library_sidebar_drawer_open);
        assert!(desktop_m.sidebar_rect.is_some());
    }

    #[test]
    fn mobile_library_controls_share_single_row_without_browse_tofu() {
        let mut app = PaperCraftApp::default();
        app.session
            .execute("library.folder.create", &json!({ "path": "lknjk" }))
            .unwrap();
        crate::library_folders::set_scope(&mut app, LibraryScope::Folder("lknjk".to_string()));

        fn collect_texts(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
            match shape {
                egui::Shape::Text(text) => {
                    out.push((text.galley.text().to_string(), text.visual_bounding_rect()));
                }
                egui::Shape::Vec(items) => {
                    for item in items {
                        collect_texts(item, out);
                    }
                }
                _ => {}
            }
        }

        for size in [
            Vec2::new(320.0, 800.0),
            Vec2::new(360.0, 800.0),
            Vec2::new(390.0, 844.0),
            Vec2::new(412.0, 915.0),
        ] {
            let ctx = egui::Context::default();
            let mut texts = Vec::new();
            for _ in 0..2 {
                let out = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                        ..Default::default()
                    },
                    |ui| {
                        app.install_rich_fonts_if_needed(ui.ctx());
                        crate::theme::apply_prefs_visuals(ui.ctx(), &app.session.prefs);
                        let _ = show_inner(&mut app, ui);
                    },
                );
                texts.clear();
                for clipped in &out.shapes {
                    collect_texts(&clipped.shape, &mut texts);
                }
                out.drop_without_applying_deltas();
            }

            let new_r = texts
                .iter()
                .find(|(txt, _)| txt == "New")
                .expect("expected '+ New' button on mobile")
                .1;
            let date_r = texts
                .iter()
                .find(|(txt, _)| txt == "Date")
                .expect("expected 'Date' sort combo on mobile")
                .1;
            assert!(
                (new_r.center().y - date_r.center().y).abs() <= 2.5,
                "expected '+ New' ({new_r:?}) and 'Date' ({date_r:?}) on the same row at {size:?}"
            );
            assert!(
                new_r.right() < date_r.left(),
                "expected '+ New' ({new_r:?}) left of 'Date' ({date_r:?}) at {size:?}"
            );
            assert!(
                !texts.iter().any(|(txt, _)| txt.contains('▾')),
                "mobile home must not render missing-glyph Unicode '▾' triangles: {texts:?}"
            );
        }

        // Direct draw_browse_button check ensures no Unicode '▾' tofu remains there either.
        let ctx = egui::Context::default();
        let t = Tokens::dark();
        let mut browse_texts = Vec::new();
        let out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(360.0, 200.0))),
                ..Default::default()
            },
            |ui| {
                crate::library_folders::draw_browse_button(&mut app, ui, &t);
            },
        );
        for clipped in &out.shapes {
            collect_texts(&clipped.shape, &mut browse_texts);
        }
        out.drop_without_applying_deltas();
        assert!(
            !browse_texts.iter().any(|(txt, _)| txt.contains('▾')),
            "draw_browse_button must use Icon::ChevronDown instead of '▾': {browse_texts:?}"
        );
    }

    #[test]
    fn home_header_moves_to_bottom_and_bridges_home_tab_when_toolbar_is_bottom() {
        let mut app = PaperCraftApp::default();
        app.view.screen = crate::AppScreen::Home;
        app.session.prefs.toolbar_position = papercraft_doc::ToolbarPosition::Bottom;
        let t = crate::theme::Tokens::for_prefs(&app.session.prefs);
        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 800.0);

        let mut tab_out = None;
        let mut header_rect = Rect::NOTHING;

        for _ in 0..2 {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                time: Some(0.1),
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                crate::theme::apply_prefs_visuals(ui.ctx(), &app.session.prefs);
                let strip = crate::tab_strip::show(&mut app, ui);
                header_rect = show_inner(&mut app, ui).header_rect;
                crate::tab_strip::paint_active_tab_bridge(ui, &strip, &t);
                tab_out = Some((strip.bridged, strip.rect));
            });
            out.drop_without_applying_deltas();
        }

        let (bridged, tab_rect) = tab_out.expect("expected tab strip output");
        let home_rect = app.view.last_home_rect.expect("expected last_home_rect");

        assert!(bridged, "Home tab should bridge upward into bottom header");
        assert!(
            tab_rect.bottom() >= 799.0,
            "bottom tab strip should dock at bottom of viewport: {tab_rect:?}"
        );
        assert!(
            (header_rect.bottom() - tab_rect.top()).abs() <= 1.0,
            "bottom Home header ({header_rect:?}) should sit flush directly above bottom tab strip ({tab_rect:?})"
        );
        assert!(
            home_rect.top() <= 1.0 && (home_rect.bottom() - header_rect.top()).abs() <= 1.0,
            "Home central panel ({home_rect:?}) should span from top down to bottom header ({header_rect:?})"
        );
    }

    #[test]
    fn home_header_docks_vertically_bridges_tab_and_aligns_drawer_on_left_and_right() {
        let mut app = PaperCraftApp::default();
        app.view.screen = crate::AppScreen::Home;
        let t = crate::theme::Tokens::for_prefs(&app.session.prefs);
        let viewport = Vec2::new(1280.0, 800.0);

        let run_home = |app: &mut PaperCraftApp, ctx: &egui::Context, time_s: &mut f64| {
            let mut metrics = None;
            let mut tab_out = None;
            for _ in 0..6 {
                *time_s += 0.08;
                let raw = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                    time: Some(*time_s),
                    predicted_dt: 0.08,
                    ..Default::default()
                };
                let out = ctx.run_ui(raw, |ui| {
                    crate::theme::apply_prefs_visuals(ui.ctx(), &app.session.prefs);
                    let strip = crate::tab_strip::show(app, ui);
                    let m = show_inner(app, ui);
                    crate::tab_strip::paint_active_tab_bridge(ui, &strip, &t);
                    metrics = Some(m);
                    tab_out = Some((strip.bridged, strip.rect));
                });
                out.drop_without_applying_deltas();
            }
            (
                tab_out.expect("expected tab strip output"),
                metrics.expect("expected home metrics"),
            )
        };

        // Left position: tab strip on Left + 52px vertical Home rail + Library sidebar on Left when drawer closed.
        let ctx_left = egui::Context::default();
        let mut t_left = 0.0;
        app.session.prefs.toolbar_position = papercraft_doc::ToolbarPosition::Left;
        app.view.inspector_open = false;
        let ((left_bridged, left_tab_rect), left_m) = run_home(&mut app, &ctx_left, &mut t_left);
        assert!(left_bridged);
        assert!(left_tab_rect.left() <= 1.0);
        assert!(
            (left_tab_rect.width() - crate::tab_strip::TAB_STRIP_VERTICAL_WIDTH).abs() <= 1.0,
            "unexpected Left tab strip rect: {left_tab_rect:?}"
        );
        assert!(
            (left_m.header_rect.left() - left_tab_rect.right()).abs() <= 1.0
                && (left_m.header_rect.width() - VERTICAL_HOME_HEADER_WIDTH).abs() <= 1.0
                && left_m.header_rect.top() <= 1.0
                && left_m.header_rect.bottom() >= 799.0
                && left_m.header_rect.bottom() <= 800.5,
            "expected 52px vertical Left Home header flush to tab strip, got {:?}",
            left_m.header_rect
        );
        let left_sb = left_m
            .sidebar_rect
            .expect("expected Library sidebar when inspector is closed");
        assert!(
            (left_sb.left() - left_m.header_rect.right()).abs() <= 1.0,
            "Library sidebar ({left_sb:?}) should sit flush after Left Home rail ({:?})",
            left_m.header_rect
        );
        let left_home_rect = app.view.last_home_rect.expect("expected last_home_rect");
        assert!(
            (left_home_rect.left() - left_sb.right()).abs() <= 1.0,
            "Home central area ({left_home_rect:?}) should start right of Library sidebar ({left_sb:?})"
        );

        // Left + Profile & Settings drawer open: overlays cleanly from Left edge beside Left rail without squeezing Home layout.
        app.view.inspector_open = true;
        let ((_, _), left_open_m) = run_home(&mut app, &ctx_left, &mut t_left);
        let left_drawer = left_open_m
            .drawer_rect
            .expect("expected overlay Profile drawer on Left edge");
        assert!(
            (left_drawer.left() - left_open_m.header_rect.right()).abs() <= 1.0
                && left_drawer.width() >= 200.0,
            "expected Profile drawer flush to Left rail ({:?}), got {left_drawer:?}",
            left_open_m.header_rect
        );
        let left_open_home = app.view.last_home_rect.expect("expected last_home_rect");
        assert!(
            (left_open_m.content_rect.width() - left_m.content_rect.width()).abs() <= 1.0,
            "opening Left Profile overlay must not squeeze Home central area: before={:?}, after={:?}",
            left_m.content_rect,
            left_open_m.content_rect
        );
        assert!(
            left_open_home.left() >= left_drawer.right() - 1.0,
            "last_home_rect ({left_open_home:?}) should avoid open Left Profile drawer ({left_drawer:?})"
        );

        // Right position: tab strip on Right + 52px vertical Home rail + Library sidebar on Left edge.
        let ctx_right = egui::Context::default();
        let mut t_right = 0.0;
        app.session.prefs.toolbar_position = papercraft_doc::ToolbarPosition::Right;
        app.view.inspector_open = false;
        let ((right_bridged, right_tab_rect), right_m) =
            run_home(&mut app, &ctx_right, &mut t_right);
        assert!(right_bridged);
        assert!(right_tab_rect.right() >= 1279.0);
        assert!(
            (right_tab_rect.left() - right_m.header_rect.right()).abs() <= 1.0
                && (right_m.header_rect.width() - VERTICAL_HOME_HEADER_WIDTH).abs() <= 1.0
                && right_m.header_rect.top() <= 1.0
                && right_m.header_rect.bottom() >= 799.0
                && right_m.header_rect.bottom() <= 800.5,
            "expected 52px vertical Right Home header flush to tab strip, got {:?}",
            right_m.header_rect
        );
        let right_sb = right_m
            .sidebar_rect
            .expect("expected Library sidebar on Left edge when toolbar is Right");
        assert!(right_sb.left() <= 1.0);
        let right_home_rect = app.view.last_home_rect.expect("expected last_home_rect");
        assert!(
            (right_home_rect.right() - right_m.header_rect.left()).abs() <= 1.0,
            "Home central area ({right_home_rect:?}) should end flush at Right Home rail ({:?})",
            right_m.header_rect
        );

        // Right + Profile & Settings drawer open: overlays cleanly from Right beside Right rail without squeezing Home layout.
        app.view.inspector_open = true;
        let ((_, _), right_open_m) = run_home(&mut app, &ctx_right, &mut t_right);
        assert!(right_open_m.sidebar_rect.is_some());
        let right_drawer = right_open_m
            .drawer_rect
            .expect("expected overlay Profile drawer on Right edge");
        assert!(
            (right_drawer.right() - right_open_m.header_rect.left()).abs() <= 1.0
                && right_drawer.width() >= 200.0,
            "expected Profile drawer flush to Right rail ({:?}), got {right_drawer:?}",
            right_open_m.header_rect
        );
        let right_open_home = app.view.last_home_rect.expect("expected last_home_rect");
        assert!(
            (right_open_m.content_rect.width() - right_m.content_rect.width()).abs() <= 1.0,
            "opening Right Profile overlay must not squeeze Home central area: before={:?}, after={:?}",
            right_m.content_rect,
            right_open_m.content_rect
        );
        assert!(
            right_open_home.right() <= right_drawer.left() + 1.0,
            "last_home_rect ({right_open_home:?}) should avoid open Right Profile drawer ({right_drawer:?})"
        );
    }

    #[test]
    fn touch_swipe_on_notebook_scrolls_without_moving_while_hold_validates_drag() {
        let mut app = PaperCraftApp::new(
            papercraft_engine::Session::default(),
            crate::PlatformHooks {
                prefer_touch_layout: true,
                ..crate::PlatformHooks::default()
            },
        );
        app.session
            .execute("library.folder.create", &json!({ "path": "Projects" }))
            .unwrap();
        for i in 1..=10 {
            app.session
                .execute("notebook.create", &json!({ "title": format!("Note {i}") }))
                .unwrap();
        }
        // Keep newest Note 10 at the top / predictable order by sorting alphabetically.
        app.session.prefs.library_sort_by = LibrarySortBy::Name;
        app.session.prefs.library_sort_ascending = true;

        let ctx = egui::Context::default();
        let viewport = Vec2::new(1120.0, 680.0);

        let run_step = |ctx: &egui::Context,
                        app: &mut PaperCraftApp,
                        time: f64,
                        events: Vec<egui::Event>|
         -> (HomeMetrics, Vec<(String, Rect)>, bool) {
            let mut m = HomeMetrics {
                header_rect: Rect::NOTHING,
                sidebar_rect: None,
                drawer_rect: None,
                content_rect: Rect::NOTHING,
                folder_tile_rects: Vec::new(),
                card_rects: Vec::new(),
                create_card_rect: None,
                first_card_actions_rect: Rect::NOTHING,
            };
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    m = show_inner(app, ui);
                },
            );
            let mut texts = Vec::new();
            fn visit_text(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
                match shape {
                    egui::Shape::Text(text) => {
                        out.push((text.galley.text().to_string(), text.visual_bounding_rect()));
                    }
                    egui::Shape::Vec(items) => {
                        for item in items {
                            visit_text(item, out);
                        }
                    }
                    _ => {}
                }
            }
            for clipped in &out.shapes {
                visit_text(&clipped.shape, &mut texts);
            }
            out.drop_without_applying_deltas();
            let has_dnd = egui::DragAndDrop::has_payload_of_type::<NotebookDragPayload>(ctx);
            (m, texts, has_dnd)
        };

        let mut metrics = run_step(&ctx, &mut app, 0.02, vec![]).0;
        let mut texts = Vec::new();
        for f in 1..4 {
            let (m, t, _) = run_step(&ctx, &mut app, f as f64 * 0.02, vec![]);
            metrics = m;
            texts = t;
        }
        let projects_pos = texts
            .iter()
            .find(|(s, _)| s == "Projects")
            .map(|(_, r)| pos2(metrics.sidebar_rect.unwrap().center().x, r.center().y))
            .expect("Projects folder row in sidebar");

        // 1. Grid view: immediate finger swipe on a notebook card scrolls instead of starting drag.
        let card0 = metrics.card_rects[0];
        let start_pos = pos2(card0.center().x, card0.top() + 60.0);
        let swipe_mid = pos2(start_pos.x, start_pos.y - 36.0);
        let swipe_end = pos2(start_pos.x, start_pos.y - 84.0);
        let card0_top_before = card0.top();

        let _ = run_step(
            &ctx,
            &mut app,
            0.10,
            vec![
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(1),
                    phase: egui::TouchPhase::Start,
                    pos: start_pos,
                    force: None,
                },
                egui::Event::PointerMoved(start_pos),
                egui::Event::PointerButton {
                    pos: start_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        let (_, _, dnd_mid) = run_step(
            &ctx,
            &mut app,
            0.13,
            vec![
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(1),
                    phase: egui::TouchPhase::Move,
                    pos: swipe_mid,
                    force: None,
                },
                egui::Event::PointerMoved(swipe_mid),
            ],
        );
        assert!(
            !dnd_mid,
            "immediate touch swipe must not start notebook drag"
        );
        let (m_swiped, _, dnd_end) = run_step(
            &ctx,
            &mut app,
            0.16,
            vec![
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(1),
                    phase: egui::TouchPhase::Move,
                    pos: swipe_end,
                    force: None,
                },
                egui::Event::PointerMoved(swipe_end),
            ],
        );
        assert!(
            !dnd_end,
            "continued touch swipe must not start notebook drag"
        );
        assert!(
            m_swiped.card_rects[0].top() < card0_top_before - 10.0,
            "expected grid ScrollArea to scroll upward on immediate touch swipe (before={}, after={})",
            card0_top_before,
            m_swiped.card_rects[0].top()
        );
        let _ = run_step(
            &ctx,
            &mut app,
            0.20,
            vec![
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(1),
                    phase: egui::TouchPhase::End,
                    pos: swipe_end,
                    force: None,
                },
                egui::Event::PointerButton {
                    pos: swipe_end,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerGone,
            ],
        );
        assert!(
            app.session
                .notebooks
                .iter()
                .all(|d| d.folder_path.is_empty()),
            "immediate touch swipe must not move any notebook"
        );
        assert_eq!(app.view.screen, crate::AppScreen::Home);

        // 2. Grid view: let kinetic scroll settle, then hold >= 0.28s on a visible card to move it into Projects.
        let mut m_settled = m_swiped;
        for step in 1..=10 {
            m_settled = run_step(&ctx, &mut app, 0.20 + step as f64 * 0.04, vec![]).0;
        }
        let matching_after_scroll = matching_notebook_indices(&app);
        let visible_idx = matching_after_scroll
            .iter()
            .zip(m_settled.card_rects.iter())
            .find(|(_, r)| r.top() >= 150.0 && r.bottom() <= viewport.y - 40.0)
            .map(|(&idx, r)| (idx, *r))
            .expect("visible scrolled card");
        let hold_pos = pos2(visible_idx.1.center().x, visible_idx.1.top() + 56.0);
        let _ = run_step(
            &ctx,
            &mut app,
            0.70,
            vec![
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(2),
                    phase: egui::TouchPhase::Start,
                    pos: hold_pos,
                    force: None,
                },
                egui::Event::PointerMoved(hold_pos),
                egui::Event::PointerButton {
                    pos: hold_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        let (_, _, early_dnd) = run_step(&ctx, &mut app, 0.85, vec![]);
        assert!(!early_dnd, "hold of 0.15s must not arm drag yet");
        let (_, _, armed_dnd) = run_step(&ctx, &mut app, 1.02, vec![]);
        assert!(
            armed_dnd,
            "hold of 0.32s should validate and arm notebook drag"
        );
        let (_, hold_texts, _) = run_step(&ctx, &mut app, 1.04, vec![]);
        assert!(
            hold_texts
                .iter()
                .any(|(s, _)| s == "Drop on a folder to move it"),
            "drag ghost should appear once hold validates drag"
        );

        let _ = run_step(
            &ctx,
            &mut app,
            1.10,
            vec![
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(2),
                    phase: egui::TouchPhase::Move,
                    pos: projects_pos,
                    force: None,
                },
                egui::Event::PointerMoved(projects_pos),
            ],
        );
        let _ = run_step(
            &ctx,
            &mut app,
            1.14,
            vec![
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(2),
                    phase: egui::TouchPhase::End,
                    pos: projects_pos,
                    force: None,
                },
                egui::Event::PointerButton {
                    pos: projects_pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerGone,
            ],
        );
        assert_eq!(app.session.notebooks[visible_idx.0].folder_path, "Projects");
        assert_eq!(app.view.screen, crate::AppScreen::Home);

        // 3. Holding past 0.8s in place and releasing does NOT open notebook or context menu.
        let (m_idle, _, _) = run_step(&ctx, &mut app, 1.20, vec![]);
        let stay_idx = matching_notebook_indices(&app)
            .into_iter()
            .zip(m_idle.card_rects.iter())
            .find(|(_, r)| r.top() >= 150.0 && r.bottom() <= viewport.y - 40.0)
            .map(|(idx, r)| (idx, pos2(r.center().x, r.top() + 56.0)))
            .expect("visible card for stay-in-place hold");
        let _ = run_step(
            &ctx,
            &mut app,
            1.30,
            vec![
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(3),
                    phase: egui::TouchPhase::Start,
                    pos: stay_idx.1,
                    force: None,
                },
                egui::Event::PointerMoved(stay_idx.1),
                egui::Event::PointerButton {
                    pos: stay_idx.1,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        let (_, _, stay_armed) = run_step(&ctx, &mut app, 1.65, vec![]);
        assert!(stay_armed);
        let (_, long_texts, still_armed) = run_step(&ctx, &mut app, 2.20, vec![]);
        assert!(
            still_armed,
            "drag payload must survive past 0.8s long-touch window"
        );
        assert!(
            !long_texts.iter().any(|(s, _)| s == "Open Notebook"),
            "context menu must not pop up over an active hold-drag"
        );
        let _ = run_step(
            &ctx,
            &mut app,
            2.25,
            vec![
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(3),
                    phase: egui::TouchPhase::End,
                    pos: stay_idx.1,
                    force: None,
                },
                egui::Event::PointerButton {
                    pos: stay_idx.1,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerGone,
            ],
        );
        assert_eq!(app.view.screen, crate::AppScreen::Home);

        // 4. List view: immediate touch swipe scrolls without dragging; hold >= 0.28s moves notebook.
        app.session.prefs.library_view_mode = LibraryViewMode::List;
        let _ = run_step(&ctx, &mut app, 2.34, vec![]);
        let (m_list, _, _) = run_step(&ctx, &mut app, 2.38, vec![]);
        let list_visible = m_list
            .card_rects
            .iter()
            .find(|r| r.top() >= 150.0 && r.bottom() <= viewport.y - 40.0)
            .copied()
            .expect("visible list row");
        let list_start = pos2(list_visible.left() + 120.0, list_visible.center().y);
        let list_swipe = pos2(list_start.x, list_start.y + 64.0);
        let _ = run_step(
            &ctx,
            &mut app,
            2.40,
            vec![
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(4),
                    phase: egui::TouchPhase::Start,
                    pos: list_start,
                    force: None,
                },
                egui::Event::PointerMoved(list_start),
                egui::Event::PointerButton {
                    pos: list_start,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        let (_, _, list_early_dnd) = run_step(
            &ctx,
            &mut app,
            2.43,
            vec![
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(4),
                    phase: egui::TouchPhase::Move,
                    pos: list_swipe,
                    force: None,
                },
                egui::Event::PointerMoved(list_swipe),
            ],
        );
        assert!(!list_early_dnd);
        let (m_list_swiped, _, list_still_no_dnd) = run_step(
            &ctx,
            &mut app,
            2.46,
            vec![
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(4),
                    phase: egui::TouchPhase::Move,
                    pos: list_swipe,
                    force: None,
                },
                egui::Event::PointerMoved(list_swipe),
            ],
        );
        assert!(!list_still_no_dnd);
        assert!(
            m_list_swiped.card_rects[0].top() > m_list.card_rects[0].top() + 10.0,
            "list view should scroll on immediate touch swipe (before={}, after={})",
            m_list.card_rects[0].top(),
            m_list_swiped.card_rects[0].top()
        );
        let _ = run_step(
            &ctx,
            &mut app,
            2.50,
            vec![
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(4),
                    phase: egui::TouchPhase::End,
                    pos: list_swipe,
                    force: None,
                },
                egui::Event::PointerButton {
                    pos: list_swipe,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerGone,
            ],
        );

        let mut m_list_settled = m_list_swiped;
        for step in 1..=10 {
            m_list_settled = run_step(&ctx, &mut app, 2.50 + step as f64 * 0.04, vec![]).0;
        }
        let list_target = matching_notebook_indices(&app)
            .into_iter()
            .zip(m_list_settled.card_rects.iter())
            .find(|(idx, r)| {
                app.session.notebooks[*idx].folder_path.is_empty()
                    && r.top() >= 150.0
                    && r.bottom() <= viewport.y - 20.0
            })
            .map(|(idx, r)| (idx, pos2(r.left() + 120.0, r.center().y)))
            .expect("visible unfiled list row");
        let _ = run_step(
            &ctx,
            &mut app,
            3.00,
            vec![
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(5),
                    phase: egui::TouchPhase::Start,
                    pos: list_target.1,
                    force: None,
                },
                egui::Event::PointerMoved(list_target.1),
                egui::Event::PointerButton {
                    pos: list_target.1,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        let (_, _, list_armed) = run_step(&ctx, &mut app, 3.32, vec![]);
        assert!(list_armed);
        let _ = run_step(
            &ctx,
            &mut app,
            3.38,
            vec![
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(5),
                    phase: egui::TouchPhase::Move,
                    pos: projects_pos,
                    force: None,
                },
                egui::Event::PointerMoved(projects_pos),
            ],
        );
        let _ = run_step(
            &ctx,
            &mut app,
            3.42,
            vec![
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(5),
                    phase: egui::TouchPhase::End,
                    pos: projects_pos,
                    force: None,
                },
                egui::Event::PointerButton {
                    pos: projects_pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerGone,
            ],
        );
        assert_eq!(app.session.notebooks[list_target.0].folder_path, "Projects");

        // 5. Brief touch tap (< 0.28s) opens notebook normally.
        let (m_tap, _, _) = run_step(&ctx, &mut app, 3.50, vec![]);
        let tap_row = m_tap
            .card_rects
            .iter()
            .find(|r| r.top() >= 150.0 && r.bottom() <= viewport.y - 20.0)
            .copied()
            .expect("visible row to tap");
        let tap_pos = pos2(tap_row.left() + 120.0, tap_row.center().y);
        let _ = run_step(
            &ctx,
            &mut app,
            3.60,
            vec![
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(6),
                    phase: egui::TouchPhase::Start,
                    pos: tap_pos,
                    force: None,
                },
                egui::Event::PointerMoved(tap_pos),
                egui::Event::PointerButton {
                    pos: tap_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        let _ = run_step(
            &ctx,
            &mut app,
            3.66,
            vec![
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(6),
                    phase: egui::TouchPhase::End,
                    pos: tap_pos,
                    force: None,
                },
                egui::Event::PointerButton {
                    pos: tap_pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerGone,
            ],
        );
        assert_eq!(app.view.screen, crate::AppScreen::Editor);
    }

    #[test]
    fn hybrid_first_touch_swipe_never_drags_notebook_and_mouse_drag_stays_immediate() {
        let mut app = PaperCraftApp::default();
        app.session
            .execute("library.folder.create", &json!({ "path": "Projects" }))
            .unwrap();
        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 800.0);

        let run_step = |ctx: &egui::Context,
                        app: &mut PaperCraftApp,
                        time: f64,
                        events: Vec<egui::Event>|
         -> (HomeMetrics, Option<Pos2>) {
            let mut m = HomeMetrics {
                header_rect: Rect::NOTHING,
                sidebar_rect: None,
                drawer_rect: None,
                content_rect: Rect::NOTHING,
                folder_tile_rects: Vec::new(),
                card_rects: Vec::new(),
                create_card_rect: None,
                first_card_actions_rect: Rect::NOTHING,
            };
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    m = show_inner(app, ui);
                },
            );
            let mut projects_pos = None;
            for clipped in &out.shapes {
                if let egui::Shape::Text(text) = &clipped.shape
                    && text.galley.text() == "Projects"
                    && let Some(sb) = m.sidebar_rect
                    && sb.contains(text.pos)
                {
                    projects_pos =
                        Some(pos2(sb.center().x, text.visual_bounding_rect().center().y));
                }
            }
            out.drop_without_applying_deltas();
            (m, projects_pos)
        };

        let mut m = HomeMetrics {
            header_rect: Rect::NOTHING,
            sidebar_rect: None,
            drawer_rect: None,
            content_rect: Rect::NOTHING,
            folder_tile_rects: Vec::new(),
            card_rects: Vec::new(),
            create_card_rect: None,
            first_card_actions_rect: Rect::NOTHING,
        };
        let mut projects = None;
        for f in 0..3 {
            let (nm, p) = run_step(&ctx, &mut app, f as f64 * 0.02, vec![]);
            m = nm;
            projects = p;
        }
        let drop_pos = projects.expect("Projects folder row");
        let start_pos = pos2(m.card_rects[0].center().x, m.card_rects[0].top() + 56.0);

        // Even on the very first touch in a non-touch desktop session, immediate swipe must NOT drag.
        let _ = run_step(
            &ctx,
            &mut app,
            0.10,
            vec![
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(1),
                    phase: egui::TouchPhase::Start,
                    pos: start_pos,
                    force: None,
                },
                egui::Event::PointerMoved(start_pos),
                egui::Event::PointerButton {
                    pos: start_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        let _ = run_step(
            &ctx,
            &mut app,
            0.14,
            vec![
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(1),
                    phase: egui::TouchPhase::Move,
                    pos: drop_pos,
                    force: None,
                },
                egui::Event::PointerMoved(drop_pos),
            ],
        );
        assert!(!egui::DragAndDrop::has_payload_of_type::<NotebookDragPayload>(&ctx));
        let _ = run_step(
            &ctx,
            &mut app,
            0.18,
            vec![
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(1),
                    phase: egui::TouchPhase::End,
                    pos: drop_pos,
                    force: None,
                },
                egui::Event::PointerButton {
                    pos: drop_pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerGone,
            ],
        );
        assert_eq!(app.session.notebooks[0].folder_path, "");

        // Hovering with a mouse switches back to immediate click-and-drag.
        let _ = run_step(
            &ctx,
            &mut app,
            0.24,
            vec![egui::Event::PointerMoved(start_pos)],
        );
        let _ = run_step(
            &ctx,
            &mut app,
            0.30,
            vec![
                egui::Event::PointerMoved(start_pos),
                egui::Event::PointerButton {
                    pos: start_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        let _ = run_step(
            &ctx,
            &mut app,
            0.34,
            vec![egui::Event::PointerMoved(pos2(
                start_pos.x - 40.0,
                start_pos.y,
            ))],
        );
        assert!(egui::DragAndDrop::has_payload_of_type::<NotebookDragPayload>(&ctx));
        let _ = run_step(
            &ctx,
            &mut app,
            0.38,
            vec![
                egui::Event::PointerMoved(drop_pos),
                egui::Event::PointerButton {
                    pos: drop_pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        assert_eq!(app.session.notebooks[0].folder_path, "Projects");
    }

    #[test]
    fn all_notebooks_shows_folders_section_new_folder_card_and_notebooks_heading() {
        fn collect_texts(shapes: &[egui::epaint::ClippedShape]) -> Vec<(String, Rect)> {
            fn visit(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
                match shape {
                    egui::Shape::Text(text) => {
                        out.push((text.galley.text().to_string(), text.visual_bounding_rect()));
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
            .execute("library.folder.create", &json!({ "path": "test" }))
            .unwrap();
        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 900.0);
        let mut m = HomeMetrics {
            header_rect: Rect::NOTHING,
            sidebar_rect: None,
            drawer_rect: None,
            content_rect: Rect::NOTHING,
            folder_tile_rects: Vec::new(),
            card_rects: Vec::new(),
            create_card_rect: None,
            first_card_actions_rect: Rect::NOTHING,
        };
        let mut texts = Vec::new();
        for _ in 0..3 {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    m = show_inner(&mut app, ui);
                },
            );
            texts = collect_texts(&out.shapes);
            out.drop_without_applying_deltas();
        }

        let in_content = |r: Rect| r.left() >= m.content_rect.left() - 4.0;
        let folders_hdr = texts
            .iter()
            .find(|(t, r)| t == "Folders" && in_content(*r))
            .expect("Folders heading in Library")
            .1;
        let new_folder_lbl = texts
            .iter()
            .find(|(t, r)| t == "New Folder" && in_content(*r))
            .expect("New Folder card in Folders grid")
            .1;
        let notebooks_hdr = texts
            .iter()
            .find(|(t, r)| t == "Notebooks" && in_content(*r))
            .expect("Notebooks heading below Folders")
            .1;

        assert_eq!(m.folder_tile_rects.len(), 1);
        assert!(folders_hdr.bottom() < m.folder_tile_rects[0].top());
        assert!(m.folder_tile_rects[0].bottom() < notebooks_hdr.top());
        assert!(notebooks_hdr.bottom() < m.card_rects[0].top());
        assert!(new_folder_lbl.left() > m.folder_tile_rects[0].right());

        // Clicking the New Folder dashed card opens the NewFolder modal.
        let click_pos = new_folder_lbl.center();
        for (pressed, time) in [(true, 0.1), (false, 0.15)] {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                    time: Some(time),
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
        }
        assert_eq!(app.view.active_modal, Some(ActiveModal::NewFolder));

        // Clicking the folder card opens that folder scope.
        app.view.active_modal = None;
        let folder_pos = m.folder_tile_rects[0].center();
        for (pressed, time) in [(true, 0.25), (false, 0.30)] {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                    time: Some(time),
                    events: vec![
                        egui::Event::PointerMoved(folder_pos),
                        egui::Event::PointerButton {
                            pos: folder_pos,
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
        assert_eq!(
            current_scope(&app),
            LibraryScope::Folder("test".to_string())
        );
    }

    #[test]
    fn home_library_list_view_renders_folders_and_new_folder_as_list_rows() {
        let mut app = PaperCraftApp::new(
            papercraft_engine::Session::default(),
            crate::PlatformHooks::default(),
        );
        app.session
            .execute("library.folder.create", &json!({ "path": "Projects" }))
            .unwrap();
        app.session.prefs.library_view_mode = LibraryViewMode::List;

        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 900.0);
        fn collect_texts(shapes: &[egui::epaint::ClippedShape]) -> Vec<(String, Rect)> {
            fn visit(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
                match shape {
                    egui::Shape::Text(text) => {
                        out.push((text.galley.text().to_string(), text.visual_bounding_rect()));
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

        let mut m = HomeMetrics {
            header_rect: Rect::NOTHING,
            sidebar_rect: None,
            drawer_rect: None,
            content_rect: Rect::NOTHING,
            folder_tile_rects: Vec::new(),
            card_rects: Vec::new(),
            create_card_rect: None,
            first_card_actions_rect: Rect::NOTHING,
        };
        let mut texts = Vec::new();
        for _ in 0..2 {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    m = show_inner(&mut app, ui);
                },
            );
            texts = collect_texts(&out.shapes);
            out.drop_without_applying_deltas();
        }

        let in_content = |r: Rect| r.left() >= m.content_rect.left() - 4.0;
        let new_folder_lbl = texts
            .iter()
            .find(|(t, r)| t == "New Folder..." && in_content(*r))
            .expect("New Folder... list row in Folders list section")
            .1;
        let notebooks_hdr = texts
            .iter()
            .find(|(t, r)| t == "Notebooks" && in_content(*r))
            .expect("Notebooks heading below Folders")
            .1;

        assert_eq!(m.folder_tile_rects.len(), 1);
        let folder_row = m.folder_tile_rects[0];
        assert!(
            folder_row.height() < 72.0,
            "folder must render as a compact list row"
        );
        assert!(
            folder_row.width() > 600.0,
            "folder list row must span full list width (got {})",
            folder_row.width()
        );
        assert!(new_folder_lbl.top() > folder_row.bottom());
        assert!(new_folder_lbl.bottom() < notebooks_hdr.top());

        // Clicking the New Folder... list row opens NewFolder modal.
        let click_new = new_folder_lbl.center();
        for (pressed, time) in [(true, 0.10), (false, 0.15)] {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                    time: Some(time),
                    events: vec![
                        egui::Event::PointerMoved(click_new),
                        egui::Event::PointerButton {
                            pos: click_new,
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
        assert_eq!(app.view.active_modal, Some(ActiveModal::NewFolder));

        // Clicking the folder list row navigates into that folder.
        app.view.active_modal = None;
        let click_folder = pos2(folder_row.left() + 120.0, folder_row.center().y);
        for (pressed, time) in [(true, 0.25), (false, 0.30)] {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                    time: Some(time),
                    events: vec![
                        egui::Event::PointerMoved(click_folder),
                        egui::Event::PointerButton {
                            pos: click_folder,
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
        assert_eq!(
            current_scope(&app),
            LibraryScope::Folder("Projects".to_string())
        );
    }

    #[test]
    fn notebook_cards_render_title_below_cover_with_zero_text_on_cover_and_more_menu() {
        fn collect_texts(shapes: &[egui::epaint::ClippedShape]) -> Vec<(String, Rect)> {
            fn visit(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
                match shape {
                    egui::Shape::Text(text) => {
                        out.push((text.galley.text().to_string(), text.visual_bounding_rect()));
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
            .execute("notebook.rename", &json!({ "title": "Daily Notebook" }))
            .unwrap();
        app.session
            .execute("page.setTemplate", &json!({ "template": "Grid" }))
            .unwrap();
        app.session.execute("page.add", &json!({})).unwrap();

        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 900.0);
        let mut m = HomeMetrics {
            header_rect: Rect::NOTHING,
            sidebar_rect: None,
            drawer_rect: None,
            content_rect: Rect::NOTHING,
            folder_tile_rects: Vec::new(),
            card_rects: Vec::new(),
            create_card_rect: None,
            first_card_actions_rect: Rect::NOTHING,
        };
        let mut texts = Vec::new();
        let mut last_shapes = Vec::new();
        for _ in 0..3 {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    m = show_inner(&mut app, ui);
                },
            );
            texts = collect_texts(&out.shapes);
            last_shapes = std::mem::take(&mut out.shapes);
            out.drop_without_applying_deltas();
        }

        let card = m.card_rects[0];
        let caption_rect = Rect::from_min_max(
            pos2(card.left(), card.bottom() - NOTEBOOK_CAPTION_HEIGHT),
            card.max,
        );
        let showcase_rect = Rect::from_min_max(card.min, pos2(card.right(), caption_rect.top()));

        fn has_caption_box(shape: &egui::Shape, caption: Rect) -> bool {
            match shape {
                egui::Shape::Rect(r)
                    if r.rect.width() >= caption.width() - 4.0
                        && r.rect.height() >= 40.0
                        && r.rect.height() <= caption.height() + 4.0
                        && (r.rect.top() - caption.top()).abs() <= 4.0
                        && r.fill.a() > 0 =>
                {
                    true
                }
                egui::Shape::Vec(items) => items.iter().any(|item| has_caption_box(item, caption)),
                _ => false,
            }
        }
        assert!(
            !last_shapes
                .iter()
                .any(|c| has_caption_box(&c.shape, caption_rect)),
            "notebook caption must render borderless directly on panel background"
        );
        assert!(
            !texts
                .iter()
                .any(|(t, r)| t == "Daily Notebook" && showcase_rect.contains(r.center())),
            "cover artwork must not stamp notebook title text over the cover"
        );
        assert!(
            texts
                .iter()
                .any(|(t, r)| t == "Daily Notebook" && caption_rect.contains(r.center())),
            "expected notebook title inside borderless caption area"
        );
        assert!(
            texts.iter().any(|(t, r)| caption_rect.contains(r.center())
                && t.contains(" at ")
                && (t.ends_with(" AM") || t.ends_with(" PM"))),
            "expected local last-edited date/time subtitle inside notebook caption, got {texts:?}"
        );

        // Clicking the chevron button opens the exact same context menu without opening the notebook.
        let chevron_pos = m.first_card_actions_rect.center();
        let mut menu_texts = Vec::new();
        for (pressed, time) in [(true, 0.1), (false, 0.15), (false, 0.20)] {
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
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    let _ = show_inner(&mut app, ui);
                },
            );
            menu_texts = collect_texts(&out.shapes);
            out.drop_without_applying_deltas();
        }
        assert_eq!(app.view.screen, crate::AppScreen::Home);
        for item in [
            "Open Notebook",
            "Rename...",
            "Notebook Settings...",
            "Export Notebook...",
            "Move to Trash...",
        ] {
            assert!(
                menu_texts.iter().any(|(t, _)| t == item),
                "expected chevron menu to include '{item}', got {menu_texts:?}"
            );
        }
    }

    #[test]
    fn switching_between_library_root_and_folder_keeps_header_vertically_aligned() {
        fn find_utility_bar_y(shapes: &[egui::epaint::ClippedShape]) -> Option<f32> {
            fn visit(shape: &egui::Shape, out: &mut Option<f32>) {
                match shape {
                    egui::Shape::Text(text) if text.galley.text() == "Date" => {
                        *out = Some(text.visual_bounding_rect().center().y);
                    }
                    egui::Shape::Vec(items) => {
                        for item in items {
                            visit(item, out);
                        }
                    }
                    _ => {}
                }
            }
            let mut out = None;
            for clipped in shapes {
                visit(&clipped.shape, &mut out);
            }
            out
        }

        let mut app = PaperCraftApp::default();
        app.session
            .execute("library.folder.create", &json!({ "path": "Math" }))
            .unwrap();
        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 900.0);

        let measure_y = |app: &mut PaperCraftApp| -> f32 {
            let mut y = None;
            for _ in 0..2 {
                let out = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                        ..Default::default()
                    },
                    |ui| {
                        crate::theme::apply_light_visuals(ui.ctx());
                        let _ = show_inner(app, ui);
                    },
                );
                y = find_utility_bar_y(&out.shapes);
                out.drop_without_applying_deltas();
            }
            y.expect("utility bar Date control should render")
        };

        let root_y = measure_y(&mut app);
        crate::library_folders::set_scope(&mut app, LibraryScope::Folder("Math".to_string()));
        let folder_y = measure_y(&mut app);
        crate::library_folders::set_scope(&mut app, LibraryScope::Favorites);
        let fav_y = measure_y(&mut app);

        assert!(
            (root_y - folder_y).abs() <= 0.5,
            "switching from Library ({root_y}) to folder ({folder_y}) must not shift header vertically"
        );
        assert!(
            (root_y - fav_y).abs() <= 0.5,
            "switching from Library ({root_y}) to Favorites ({fav_y}) must not shift header vertically"
        );
    }

    #[test]
    fn notebook_list_row_omits_folder_badge_pill() {
        let mut app = PaperCraftApp::default();
        app.session
            .execute(
                "notebook.create",
                &json!({
                    "title": "Physics Notes",
                    "folder_path": "Science/Physics",
                    "tags": ["lab"]
                }),
            )
            .unwrap();
        app.session
            .execute("library.setViewPrefs", &json!({ "view_mode": "list" }))
            .unwrap();
        crate::library_folders::set_scope(
            &mut app,
            LibraryScope::Folder("Science/Physics".to_string()),
        );

        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 800.0);
        let mut list_row_rect = Rect::NOTHING;
        let mut texts = Vec::new();
        for _ in 0..2 {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    let m = show_inner(&mut app, ui);
                    list_row_rect = *m
                        .card_rects
                        .first()
                        .expect("expected notebook list row rect");
                },
            );
            texts.clear();
            fn visit_text(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
                match shape {
                    egui::Shape::Text(text) => {
                        out.push((text.galley.text().to_string(), text.visual_bounding_rect()));
                    }
                    egui::Shape::Vec(items) => {
                        for item in items {
                            visit_text(item, out);
                        }
                    }
                    _ => {}
                }
            }
            for clipped in &out.shapes {
                visit_text(&clipped.shape, &mut texts);
            }
            out.drop_without_applying_deltas();
        }

        let row_texts: Vec<&str> = texts
            .iter()
            .filter(|(_, r)| list_row_rect.contains(r.center()))
            .map(|(s, _)| s.as_str())
            .collect();
        assert!(row_texts.contains(&"Physics Notes"));
        assert!(row_texts.contains(&"#lab"));
        assert!(
            !row_texts.iter().any(|s| s.contains("Science / Physics")),
            "list row must not display the folder badge pill, got {row_texts:?}"
        );
    }

    #[test]
    fn folder_header_aligns_title_and_controls_on_one_row_without_subtitle() {
        fn collect_all_texts(shapes: &[egui::epaint::ClippedShape]) -> Vec<(String, Rect)> {
            fn visit(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
                match shape {
                    egui::Shape::Text(text) => {
                        out.push((text.galley.text().to_string(), text.visual_bounding_rect()));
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

        assert_eq!(
            section_header_icon(&LibraryScope::Folder("Math/Geometry".to_string())),
            Icon::FolderSidebarOpen
        );
        assert_eq!(section_header_icon(&LibraryScope::All), Icon::Library);

        let mut app = PaperCraftApp::default();
        app.session
            .execute(
                "notebook.create",
                &json!({ "title": "Algebra", "folder_path": "Math" }),
            )
            .unwrap();
        app.session
            .execute("library.folder.create", &json!({ "path": "Math/Geometry" }))
            .unwrap();
        crate::library_folders::set_scope(&mut app, LibraryScope::Folder("Math".to_string()));

        let ctx = egui::Context::default();
        let viewport = Vec2::new(1280.0, 900.0);
        let mut metrics = HomeMetrics {
            header_rect: Rect::NOTHING,
            sidebar_rect: None,
            drawer_rect: None,
            content_rect: Rect::NOTHING,
            folder_tile_rects: Vec::new(),
            card_rects: Vec::new(),
            create_card_rect: None,
            first_card_actions_rect: Rect::NOTHING,
        };
        let mut texts = Vec::new();
        for _ in 0..2 {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    metrics = show_inner(&mut app, ui);
                },
            );
            texts = collect_all_texts(&out.shapes)
                .into_iter()
                .filter(|(_, r)| metrics.content_rect.contains(r.center()))
                .collect();
            out.drop_without_applying_deltas();
        }

        assert!(
            !texts
                .iter()
                .any(|(s, _)| s.contains("Open a subfolder") || s.contains("Drag notebooks")),
            "folder header must not render the cluttered instructional description, got {texts:?}"
        );

        let add_r = texts
            .iter()
            .find(|(s, _)| s == "New")
            .expect("expected New button in folder header")
            .1;
        let title_r = texts
            .iter()
            .filter(|(s, _)| s == "Math")
            .min_by(|(_, a), (_, b)| {
                (a.center().y - add_r.center().y)
                    .abs()
                    .total_cmp(&(b.center().y - add_r.center().y).abs())
            })
            .expect("expected Math folder title")
            .1;
        let badge_r = texts
            .iter()
            .find(|(s, _)| s.contains("1 notebook") && s.contains("1 folder"))
            .expect("expected folder count badge")
            .1;
        let sort_r = texts
            .iter()
            .find(|(s, _)| s == "Date")
            .expect("expected Date selector")
            .1;

        for (name, rect) in [
            ("title", title_r),
            ("badge", badge_r),
            ("Date", sort_r),
            ("New", add_r),
        ] {
            assert!(
                (rect.center().y - add_r.center().y).abs() <= 3.0,
                "expected {name} ({rect:?}) to share the same centerline as New ({add_r:?})"
            );
        }
        assert!(title_r.right() < badge_r.left());
        assert!(badge_r.right() < sort_r.left());
        assert!(sort_r.right() < add_r.left());
        for removed in ["Newest", "Oldest", "A-Z", "Z-A", "Grid", "List"] {
            assert!(
                !texts.iter().any(|(s, _)| s == removed),
                "redundant view/sort control '{removed}' should not render"
            );
        }

        // Trash keeps its 30-day retention notice while non-Trash scopes omit descriptions.
        crate::library_folders::set_scope(&mut app, LibraryScope::Trash);
        let mut trash_texts = Vec::new();
        for _ in 0..2 {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    metrics = show_inner(&mut app, ui);
                },
            );
            trash_texts = collect_all_texts(&out.shapes)
                .into_iter()
                .filter(|(_, r)| metrics.content_rect.contains(r.center()))
                .collect();
            out.drop_without_applying_deltas();
        }
        assert!(
            trash_texts.iter().any(|(s, _)| s.contains("30 days")),
            "expected Trash scope to keep its 30-day expiry notice, got {trash_texts:?}"
        );
    }

    #[test]
    fn home_brand_badge_resizes_1_to_1_and_replaces_stale_scale_without_leaking() {
        let ctx = egui::Context::default();
        let t = Tokens::light();
        let mut seen_tex_ids = std::collections::HashSet::new();
        for (ppp, expected_px) in [(1.0_f32, 36usize), (1.25, 45), (2.0, 72)] {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(240.0, 80.0))),
                    viewports: std::iter::once((
                        egui::ViewportId::ROOT,
                        egui::ViewportInfo {
                            native_pixels_per_point: Some(ppp),
                            ..Default::default()
                        },
                    ))
                    .collect(),
                    ..Default::default()
                },
                |ui| {
                    ui.add_space(3.3);
                    let _ = draw_home_brand_badge(ui, &t);
                },
            );
            let effective_ppp = out.pixels_per_point;
            let primitives = ctx.tessellate(out.shapes.clone(), effective_ppp);
            out.drop_without_applying_deltas();

            let logo_tex = brand_logo_texture(&ctx).expect("brand logo texture should load");
            seen_tex_ids.insert(logo_tex.id());
            assert_eq!(logo_tex.size(), [expected_px, expected_px]);

            let mut badge_quads = 0usize;
            for clipped in &primitives {
                let egui::epaint::Primitive::Mesh(mesh) = &clipped.primitive else {
                    continue;
                };
                if mesh.texture_id != logo_tex.id() {
                    continue;
                }
                for quad in mesh.vertices.as_chunks::<4>().0 {
                    badge_quads += 1;
                    let mut b = Rect::NOTHING;
                    for v in quad {
                        b.extend_with(v.pos);
                        let px_x = v.pos.x * effective_ppp;
                        let px_y = v.pos.y * effective_ppp;
                        assert!(
                            (px_x - px_x.round()).abs() < 1e-2
                                && (px_y - px_y.round()).abs() < 1e-2,
                            "unaligned badge vertex at ppp={effective_ppp}: ({px_x}, {px_y})"
                        );
                    }
                    assert_eq!((b.width() * effective_ppp).round() as usize, expected_px);
                    assert_eq!((b.height() * effective_ppp).round() as usize, expected_px);
                }
            }
            assert_eq!(badge_quads, 1);
            assert!(
                ctx.tex_manager().read().num_allocated() <= 3,
                "brand logo cache leaked old-scale textures at ppp={ppp}"
            );
        }
        assert_eq!(seen_tex_ids.len(), 3);
    }

    #[test]
    fn home_header_search_collapses_to_icon_and_opens_popup_on_click() {
        for pos in [
            papercraft_doc::ToolbarPosition::Top,
            papercraft_doc::ToolbarPosition::Bottom,
        ] {
            let mut app = PaperCraftApp::default();
            app.session.prefs.toolbar_position = pos;
            let ctx = egui::Context::default();
            let viewport = Vec2::new(1280.0, 800.0);
            let popup_id = egui::Id::unique("papercraft_home_search_popup");
            let edit_id = egui::Id::unique("papercraft_home_search_input");

            let collect_texts = |shapes: &[egui::epaint::ClippedShape]| -> Vec<(String, Rect)> {
                let mut out = Vec::new();
                fn visit(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
                    match shape {
                        egui::Shape::Text(t) => {
                            out.push((t.galley.text().to_string(), t.visual_bounding_rect()));
                        }
                        egui::Shape::Vec(items) => {
                            for item in items {
                                visit(item, out);
                            }
                        }
                        _ => {}
                    }
                }
                for clipped in shapes {
                    visit(&clipped.shape, &mut out);
                }
                out
            };

            let collect_icon_rects = |shapes: &[egui::epaint::ClippedShape], header: Rect| {
                let mut rects = Vec::new();
                fn visit(shape: &egui::Shape, header: Rect, out: &mut Vec<Rect>) {
                    match shape {
                        egui::Shape::Rect(rs)
                            if header.contains(rs.rect.center())
                                && (rs.rect.width() - crate::icons::TOOLBAR_ICON_DIM).abs()
                                    <= 1.0
                                && (rs.rect.height() - crate::icons::TOOLBAR_ICON_DIM).abs()
                                    <= 1.0 =>
                        {
                            out.push(rs.rect);
                        }
                        egui::Shape::Mesh(m) => {
                            let r = m.calc_bounds();
                            if header.contains(r.center())
                                && (r.width() - crate::icons::TOOLBAR_ICON_DIM).abs() <= 1.0
                                && (r.height() - crate::icons::TOOLBAR_ICON_DIM).abs() <= 1.0
                            {
                                out.push(r);
                            }
                        }
                        egui::Shape::Vec(items) => {
                            for item in items {
                                visit(item, header, out);
                            }
                        }
                        _ => {}
                    }
                }
                for clipped in shapes {
                    visit(&clipped.shape, header, &mut rects);
                }
                rects.sort_by(|a, b| a.center().x.total_cmp(&b.center().x));
                rects
            };

            let mut header_rect = Rect::NOTHING;
            let mut icon_rects = Vec::new();
            let mut texts = Vec::new();
            for step in 0..2 {
                let raw = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                    time: Some(0.05 * (step + 1) as f64),
                    ..Default::default()
                };
                let out = ctx.run_ui(raw, |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    header_rect = show_inner(&mut app, ui).header_rect;
                });
                texts = collect_texts(&out.shapes);
                icon_rects = collect_icon_rects(&out.shapes, header_rect);
                out.drop_without_applying_deltas();
            }

            assert!(
                !texts.iter().any(|(s, _)| s.contains("Search notebooks")),
                "search input box should stay hidden before clicking icon for {pos:?}"
            );
            assert!(
                !egui::Popup::is_id_open(&ctx, popup_id),
                "search popup should start closed for {pos:?}"
            );

            // Search button is the leftmost of the three toolbar icon buttons (Search, Open, Package).
            let search_center = icon_rects
                .first()
                .expect("expected Search toolbar icon in home header")
                .center();
            click_home_at(&ctx, &mut app, viewport, search_center, 0.2);

            let mut open_texts = Vec::new();
            let mut popup_open = false;
            for step in 0..2 {
                let raw = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                    time: Some(0.25 + 0.05 * step as f64),
                    ..Default::default()
                };
                let out = ctx.run_ui(raw, |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    header_rect = show_inner(&mut app, ui).header_rect;
                });
                open_texts = collect_texts(&out.shapes);
                popup_open = egui::Popup::is_id_open(&ctx, popup_id);
                out.drop_without_applying_deltas();
            }

            assert!(
                popup_open,
                "clicking search icon should open search popup for {pos:?}"
            );
            let (_, hint_rect) = open_texts
                .iter()
                .find(|(s, _)| s == "Search notebooks...")
                .expect("expected search input hint inside open popup");
            if pos == papercraft_doc::ToolbarPosition::Top {
                assert!(
                    hint_rect.top() > header_rect.bottom(),
                    "top header search popup should open below header: hint={hint_rect:?}, header={header_rect:?}"
                );
            } else {
                assert!(
                    hint_rect.bottom() < header_rect.top(),
                    "bottom header search popup should open above header: hint={hint_rect:?}, header={header_rect:?}"
                );
            }
            assert!(
                ctx.memory(|m| m.has_focus(edit_id)),
                "search input should receive focus when popup opens for {pos:?}"
            );

            // Pressing Enter closes the popup.
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                time: Some(0.35),
                events: vec![egui::Event::Key {
                    key: egui::Key::Enter,
                    physical_key: Some(egui::Key::Enter),
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                crate::theme::apply_light_visuals(ui.ctx());
                let _ = show_inner(&mut app, ui);
            });
            out.drop_without_applying_deltas();
            assert!(
                !egui::Popup::is_id_open(&ctx, popup_id),
                "pressing Enter should close search popup for {pos:?}"
            );
        }
    }

    #[test]
    fn library_background_right_click_creates_folder_in_current_scope_without_stealing_tile_menu() {
        fn collect_texts(shapes: &[egui::epaint::ClippedShape]) -> Vec<(String, Rect)> {
            fn visit(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
                match shape {
                    egui::Shape::Text(text) => {
                        out.push((text.galley.text().to_string(), text.visual_bounding_rect()));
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
            .execute("library.folder.create", &json!({ "path": "Math" }))
            .unwrap();
        let viewport = Vec2::new(1280.0, 900.0);

        // 1) Right-click empty area in Library (All) -> "New Folder..." at ""
        let ctx_all = egui::Context::default();
        let mut metrics = HomeMetrics {
            header_rect: Rect::NOTHING,
            sidebar_rect: None,
            drawer_rect: None,
            content_rect: Rect::NOTHING,
            folder_tile_rects: Vec::new(),
            card_rects: Vec::new(),
            create_card_rect: None,
            first_card_actions_rect: Rect::NOTHING,
        };
        for _ in 0..2 {
            let out = ctx_all.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    metrics = show_inner(&mut app, ui);
                },
            );
            out.drop_without_applying_deltas();
        }
        let empty_pos = pos2(
            metrics.content_rect.right() - 24.0,
            metrics.content_rect.bottom() - 24.0,
        );
        let mut menu_texts = Vec::new();
        for (pressed, time) in [(true, 0.05), (false, 0.10), (false, 0.15)] {
            let mut events = vec![egui::Event::PointerMoved(empty_pos)];
            if time < 0.12 {
                events.push(egui::Event::PointerButton {
                    pos: empty_pos,
                    button: egui::PointerButton::Secondary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                });
            }
            let out = ctx_all.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    let _ = show_inner(&mut app, ui);
                },
            );
            menu_texts = collect_texts(&out.shapes);
            out.drop_without_applying_deltas();
        }
        let new_folder_pos = menu_texts
            .iter()
            .find(|(s, _)| s == "New Folder...")
            .expect("expected 'New Folder...' on empty Library background right-click")
            .1
            .center();
        for (pressed, time) in [(true, 0.20), (false, 0.25)] {
            let out = ctx_all.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                    time: Some(time),
                    events: vec![
                        egui::Event::PointerMoved(new_folder_pos),
                        egui::Event::PointerButton {
                            pos: new_folder_pos,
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
        assert_eq!(app.view.active_modal, Some(ActiveModal::NewFolder));
        assert_eq!(app.view.folder_dialog_parent, "");

        // 2) Right-clicking the folder tile itself still opens the folder's own context menu.
        app.view.active_modal = None;
        let ctx_tile = egui::Context::default();
        for _ in 0..2 {
            let out = ctx_tile.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    metrics = show_inner(&mut app, ui);
                },
            );
            out.drop_without_applying_deltas();
        }
        let tile_pos = metrics.folder_tile_rects[0].center();
        let mut tile_menu_texts = Vec::new();
        for (pressed, time) in [(true, 0.05), (false, 0.10), (false, 0.15)] {
            let mut events = vec![egui::Event::PointerMoved(tile_pos)];
            if time < 0.12 {
                events.push(egui::Event::PointerButton {
                    pos: tile_pos,
                    button: egui::PointerButton::Secondary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                });
            }
            let out = ctx_tile.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    let _ = show_inner(&mut app, ui);
                },
            );
            tile_menu_texts = collect_texts(&out.shapes);
            out.drop_without_applying_deltas();
        }
        assert!(
            tile_menu_texts.iter().any(|(s, _)| s == "Delete Folder..."),
            "right-clicking folder tile must still open folder menu: {tile_menu_texts:?}"
        );

        // 3) Inside Folder("Math"), right-clicking empty background offers "New Subfolder..." at "Math".
        crate::library_folders::set_scope(&mut app, LibraryScope::Folder("Math".to_string()));
        let ctx_sub = egui::Context::default();
        for _ in 0..2 {
            let out = ctx_sub.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    metrics = show_inner(&mut app, ui);
                },
            );
            out.drop_without_applying_deltas();
        }
        let sub_empty_pos = pos2(
            metrics.content_rect.right() - 24.0,
            metrics.content_rect.bottom() - 24.0,
        );
        let mut sub_menu_texts = Vec::new();
        for (pressed, time) in [(true, 0.05), (false, 0.10), (false, 0.15)] {
            let mut events = vec![egui::Event::PointerMoved(sub_empty_pos)];
            if time < 0.12 {
                events.push(egui::Event::PointerButton {
                    pos: sub_empty_pos,
                    button: egui::PointerButton::Secondary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                });
            }
            let out = ctx_sub.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    let _ = show_inner(&mut app, ui);
                },
            );
            sub_menu_texts = collect_texts(&out.shapes);
            out.drop_without_applying_deltas();
        }
        let new_sub_pos = sub_menu_texts
            .iter()
            .find(|(s, _)| s == "New Subfolder...")
            .expect("expected 'New Subfolder...' on empty folder background right-click")
            .1
            .center();
        for (pressed, time) in [(true, 0.20), (false, 0.25)] {
            let out = ctx_sub.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                    time: Some(time),
                    events: vec![
                        egui::Event::PointerMoved(new_sub_pos),
                        egui::Event::PointerButton {
                            pos: new_sub_pos,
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
        assert_eq!(app.view.active_modal, Some(ActiveModal::NewFolder));
        assert_eq!(app.view.folder_dialog_parent, "Math");
    }

    #[test]
    fn notebook_cards_adapt_cover_aspect_for_portrait_square_and_landscape() {
        let mut app = PaperCraftApp::default();
        app.session
            .execute(
                "notebook.create",
                &json!({
                    "title": "Portrait Book",
                    "cover": "RisographArch",
                    "width": 1200,
                    "height": 1600,
                }),
            )
            .unwrap();
        app.session
            .execute(
                "notebook.create",
                &json!({
                    "title": "Square Book",
                    "cover": "SunburstWaves",
                    "width": 1400,
                    "height": 1400,
                }),
            )
            .unwrap();
        app.session
            .execute(
                "notebook.create",
                &json!({
                    "title": "Landscape Book",
                    "cover": "BlueprintGrid",
                    "width": 1920,
                    "height": 1080,
                }),
            )
            .unwrap();

        let metrics = run_home_frames(&mut app, Vec2::new(1280.0, 900.0), 3);
        assert!(metrics.card_rects.len() >= 3);
        let first_w = metrics.card_rects[0].width();
        for rect in &metrics.card_rects {
            assert!((rect.width() - first_w).abs() <= 1.0);
            assert!((rect.height() - CARD_HEIGHT).abs() <= 1.0);
        }

        let showcase = Rect::from_min_max(
            metrics.card_rects[0].min,
            pos2(
                metrics.card_rects[0].right(),
                metrics.card_rects[0].bottom() - NOTEBOOK_CAPTION_HEIGHT - 6.0,
            ),
        );
        let p = crate::cover_art::adaptive_notebook_cover_rect(showcase, (1200, 1600), true, 0.0);
        let s = crate::cover_art::adaptive_notebook_cover_rect(showcase, (1400, 1400), true, 0.0);
        let l = crate::cover_art::adaptive_notebook_cover_rect(showcase, (1920, 1080), true, 0.0);
        assert!(p.height() > p.width());
        assert!((s.width() - s.height()).abs() <= 2.0);
        assert!(l.width() > l.height());
    }

    #[test]
    fn open_notebook_ensures_cover_page_on_legacy_single_page_and_renders_cover_annotations() {
        let mut app = PaperCraftApp::default();
        let mut legacy = papercraft_doc::Document::new(800, 1000);
        legacy.title = "Legacy Notes".to_string();
        let stroke_id = legacy.alloc_stroke_id();
        legacy
            .strokes
            .push(std::sync::Arc::new(papercraft_doc::InkStroke::new(
                stroke_id,
                papercraft_doc::PenSettings::ball_pen(),
                vec![papercraft_doc::StrokeSample::from_xy_pressure(
                    40.0, 40.0, 0.6,
                )],
                vec![papercraft_doc::StrokeSample::from_xy_pressure(
                    40.0, 40.0, 0.6,
                )],
            )));
        legacy.sync_active_to_pages();
        assert!(!legacy.has_cover_page());
        let idx = 0;
        let legacy_arc = std::sync::Arc::new(legacy);
        app.session.notebooks[idx] = std::sync::Arc::clone(&legacy_arc);
        app.session.doc = legacy_arc;
        app.session.active_notebook = idx;

        crate::open_notebook_in_editor(&mut app, idx);
        assert!(app.session.doc.has_cover_page());
        assert_eq!(app.session.doc.page_count(), 2);
        assert!(app.session.doc.pages[0].is_cover);
        assert!(app.session.doc.pages[0].strokes.is_empty());
        assert_eq!(app.session.doc.pages[1].strokes.len(), 1);

        // Add a custom cover and an annotation directly on Page 1 (Cover), then render on Home.
        let img = image::RgbaImage::from_pixel(4, 4, image::Rgba([180, 40, 60, 255]));
        let mut png = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .expect("encode png");
        let saved = app
            .session
            .execute(
                "cover.saveFromImage",
                &json!({ "name": "Ruby Cover", "bytes": png }),
            )
            .unwrap();
        let cov_id = saved["id"].as_str().unwrap().to_string();
        app.session
            .execute("notebook.rename", &json!({ "custom_cover_id": cov_id }))
            .unwrap();
        app.session
            .execute("page.select", &json!({ "index": 0 }))
            .unwrap();
        let mut annotated = (*app.session.doc).clone();
        let cover_stroke_id = annotated.alloc_stroke_id();
        annotated
            .strokes
            .push(std::sync::Arc::new(papercraft_doc::InkStroke::new(
                cover_stroke_id,
                papercraft_doc::PenSettings::ball_pen(),
                vec![papercraft_doc::StrokeSample::from_xy_pressure(
                    120.0, 140.0, 0.8,
                )],
                vec![papercraft_doc::StrokeSample::from_xy_pressure(
                    240.0, 180.0, 0.8,
                )],
            )));
        annotated.sync_active_to_pages();
        let arc_doc = std::sync::Arc::new(annotated);
        app.session.notebooks[idx] = std::sync::Arc::clone(&arc_doc);
        app.session.doc = arc_doc;

        app.view.screen = crate::AppScreen::Home;
        let metrics = run_home_frames(&mut app, Vec2::new(1280.0, 900.0), 3);
        assert!(!metrics.card_rects.is_empty());
    }

    fn collect_rect_shapes(shapes: &[egui::epaint::ClippedShape]) -> Vec<(Rect, Color32, Stroke)> {
        fn visit(shape: &egui::Shape, out: &mut Vec<(Rect, Color32, Stroke)>) {
            match shape {
                egui::Shape::Rect(r) => out.push((r.rect, r.fill, r.stroke)),
                egui::Shape::Vec(items) => {
                    for s in items {
                        visit(s, out);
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

    #[test]
    fn home_list_rows_are_borderless_at_rest_in_light_and_dark() {
        fn collect_texts_with_rects(shapes: &[egui::epaint::ClippedShape]) -> Vec<(String, Rect)> {
            fn visit(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
                match shape {
                    egui::Shape::Text(text) => {
                        out.push((text.galley.text().to_string(), text.visual_bounding_rect()));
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

        for theme in [
            papercraft_doc::UiTheme::Light,
            papercraft_doc::UiTheme::Dark,
        ] {
            let ctx = egui::Context::default();
            let mut app = PaperCraftApp::default();
            app.session.prefs.theme = theme;
            app.session.prefs.library_view_mode = LibraryViewMode::List;
            app.session
                .execute("library.folder.create", &json!({ "path": "Study" }))
                .unwrap();
            let t = Tokens::for_theme(theme);
            let viewport = Vec2::new(1280.0, 900.0);

            let mut m = HomeMetrics {
                header_rect: Rect::NOTHING,
                sidebar_rect: None,
                drawer_rect: None,
                content_rect: Rect::NOTHING,
                folder_tile_rects: Vec::new(),
                card_rects: Vec::new(),
                create_card_rect: None,
                first_card_actions_rect: Rect::NOTHING,
            };
            let mut shapes = Vec::new();
            let mut texts = Vec::new();
            for _ in 0..2 {
                let out = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                        ..Default::default()
                    },
                    |ui| {
                        crate::theme::apply_visuals(ui.ctx(), theme);
                        m = show_inner(&mut app, ui);
                    },
                );
                shapes = collect_rect_shapes(&out.shapes);
                texts = collect_texts_with_rects(&out.shapes);
                out.drop_without_applying_deltas();
            }

            let in_content = |r: Rect| r.left() >= m.content_rect.left() - 4.0;
            let new_folder_lbl = texts
                .iter()
                .find(|(txt, r)| txt == "New Folder..." && in_content(*r))
                .expect("New Folder... row label")
                .1;
            let create_rect = m.create_card_rect.expect("Create New Notebook... row rect");
            let folder_row = m.folder_tile_rects[0];
            let notebook_row = m.card_rects[0];

            for (name, target_y, min_h) in [
                ("New Folder...", new_folder_lbl.center().y, 40.0),
                ("Create New Notebook...", create_rect.center().y, 40.0),
                ("Folder list row", folder_row.center().y, 50.0),
                ("Notebook list row", notebook_row.center().y, 56.0),
            ] {
                let row_fills: Vec<_> = shapes
                    .iter()
                    .filter(|(r, fill, _)| {
                        in_content(*r)
                            && r.width() > 500.0
                            && r.height() >= min_h
                            && r.top() <= target_y
                            && r.bottom() >= target_y
                            && *fill != Color32::TRANSPARENT
                    })
                    .collect();
                assert!(
                    !row_fills.is_empty(),
                    "expected filled surface for {name} in {theme:?}"
                );
                for (_, fill, _) in &row_fills {
                    assert_ne!(
                        *fill, t.panel_bg,
                        "{name} in {theme:?} must use tonal separation instead of panel_bg + border"
                    );
                }
                let harsh_strokes: Vec<_> = shapes
                    .iter()
                    .filter(|(r, _, s)| {
                        in_content(*r)
                            && r.width() > 500.0
                            && r.height() >= min_h
                            && r.top() <= target_y
                            && r.bottom() >= target_y
                            && s.width > 0.0
                            && s.color != Color32::TRANSPARENT
                    })
                    .collect();
                assert!(
                    harsh_strokes.is_empty(),
                    "expected borderless {name} at rest in {theme:?}, got {harsh_strokes:?}"
                );
            }
        }
    }
}

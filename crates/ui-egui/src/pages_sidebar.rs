//! Left sidebar showing clean 2-column visual page thumbnails, inline page
//! navigation, and quick active-page actions.

use std::sync::Arc;

use egui::Color32;
use papercraft_doc::{
    InkStroke, LayerElementKind, NotebookPage, PagePaintStep, PenKind, element_layer_rank,
};
use serde_json::json;

use crate::PaperCraftApp;
use crate::customization_modals::paint_paper_preview_colors;
use crate::icons::{
    Icon, SwitchLayout, SwitchOption, compact_icon_button, paint_icon, segmented_switch,
};
use crate::modal::{self, ActiveModal};
use crate::squircle::{
    PAGE_PREVIEW_CORNER_RADIUS, RoundedClipRect, SquircleFrame, paint_clipped_textured_quad,
    paint_rounded_rect_border, paint_rounded_rect_filled, paint_rounded_textured_quad,
    paint_squircle, paint_squircle_filled,
};
use crate::theme::{Tokens, to_color32};

/// Fixed Pages sidebar width: wider than the 280px Library standard, slightly narrower
/// than the 372px Settings drawer (`inspector::DEFAULT_INSPECTOR_WIDTH`).
pub(crate) const DEFAULT_SIDEBAR_WIDTH: f32 = 320.0;
const ACTIVE_FOOTER_COLLAPSED_HEIGHT_ESTIMATE: f32 = 45.0;
const ACTIVE_FOOTER_ACTIONS_HEIGHT_ESTIMATE: f32 = 40.0;
const BATCH_FOOTER_HEIGHT_ESTIMATE: f32 = 141.0;

/// Renders the left-hand Pages sidebar.
pub fn show(app: &mut PaperCraftApp, ui: &mut egui::Ui) {
    let _ = show_inner(app, ui);
}

#[cfg_attr(not(test), allow(dead_code))]
#[derive(Clone, Copy, Debug)]
pub(crate) struct SidebarMetrics {
    pub(crate) panel_rect: egui::Rect,
    pages_header_rect: egui::Rect,
    settings_btn_rect: egui::Rect,
    all_tab_rect: egui::Rect,
    saved_tab_rect: egui::Rect,
    select_btn_rect: egui::Rect,
    blueprint_btn_rect: egui::Rect,
    scroll_rect: egui::Rect,
    first_tile_rect: egui::Rect,
    active_tile_rect: egui::Rect,
    first_bookmark_rect: egui::Rect,
    first_blueprint_badge_rect: egui::Rect,
    footer_rect: egui::Rect,
    insert_pdf_btn_rect: egui::Rect,
    duplicate_btn_rect: egui::Rect,
    rotate_btn_rect: egui::Rect,
    transfer_btn_rect: egui::Rect,
    remove_btn_rect: egui::Rect,
    add_page_btn_rect: egui::Rect,
    add_page_menu_btn_rect: egui::Rect,
    more_actions_btn_rect: egui::Rect,
    batch_dup_btn_rect: egui::Rect,
    batch_rotate_btn_rect: egui::Rect,
    batch_transfer_btn_rect: egui::Rect,
    batch_export_btn_rect: egui::Rect,
}

impl Default for SidebarMetrics {
    fn default() -> Self {
        Self {
            panel_rect: egui::Rect::NOTHING,
            pages_header_rect: egui::Rect::NOTHING,
            settings_btn_rect: egui::Rect::NOTHING,
            all_tab_rect: egui::Rect::NOTHING,
            saved_tab_rect: egui::Rect::NOTHING,
            select_btn_rect: egui::Rect::NOTHING,
            blueprint_btn_rect: egui::Rect::NOTHING,
            scroll_rect: egui::Rect::NOTHING,
            first_tile_rect: egui::Rect::NOTHING,
            active_tile_rect: egui::Rect::NOTHING,
            first_bookmark_rect: egui::Rect::NOTHING,
            first_blueprint_badge_rect: egui::Rect::NOTHING,
            footer_rect: egui::Rect::NOTHING,
            insert_pdf_btn_rect: egui::Rect::NOTHING,
            duplicate_btn_rect: egui::Rect::NOTHING,
            rotate_btn_rect: egui::Rect::NOTHING,
            transfer_btn_rect: egui::Rect::NOTHING,
            remove_btn_rect: egui::Rect::NOTHING,
            add_page_btn_rect: egui::Rect::NOTHING,
            add_page_menu_btn_rect: egui::Rect::NOTHING,
            more_actions_btn_rect: egui::Rect::NOTHING,
            batch_dup_btn_rect: egui::Rect::NOTHING,
            batch_rotate_btn_rect: egui::Rect::NOTHING,
            batch_transfer_btn_rect: egui::Rect::NOTHING,
            batch_export_btn_rect: egui::Rect::NOTHING,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct HeaderLayout {
    header_rect: egui::Rect,
    settings_btn_rect: egui::Rect,
    all_tab_rect: egui::Rect,
    saved_tab_rect: egui::Rect,
    select_btn_rect: egui::Rect,
    blueprint_btn_rect: egui::Rect,
}

#[derive(Clone, Copy, Debug)]
struct FooterLayout {
    footer_rect: egui::Rect,
    insert_pdf_rect: egui::Rect,
    duplicate_rect: egui::Rect,
    rotate_rect: egui::Rect,
    transfer_rect: egui::Rect,
    remove_rect: egui::Rect,
    add_page_rect: egui::Rect,
    add_page_menu_rect: egui::Rect,
    more_actions_rect: egui::Rect,
    batch_dup_rect: egui::Rect,
    batch_rotate_rect: egui::Rect,
    batch_transfer_rect: egui::Rect,
    batch_export_rect: egui::Rect,
}

impl Default for FooterLayout {
    fn default() -> Self {
        Self {
            footer_rect: egui::Rect::NOTHING,
            insert_pdf_rect: egui::Rect::NOTHING,
            duplicate_rect: egui::Rect::NOTHING,
            rotate_rect: egui::Rect::NOTHING,
            transfer_rect: egui::Rect::NOTHING,
            remove_rect: egui::Rect::NOTHING,
            add_page_rect: egui::Rect::NOTHING,
            add_page_menu_rect: egui::Rect::NOTHING,
            more_actions_rect: egui::Rect::NOTHING,
            batch_dup_rect: egui::Rect::NOTHING,
            batch_rotate_rect: egui::Rect::NOTHING,
            batch_transfer_rect: egui::Rect::NOTHING,
            batch_export_rect: egui::Rect::NOTHING,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct GridTiles {
    first_tile_rect: egui::Rect,
    active_tile_rect: egui::Rect,
    first_bookmark_rect: egui::Rect,
    first_blueprint_badge_rect: egui::Rect,
    layout_settled: bool,
    drag_drop_target: Option<usize>,
}

#[derive(Clone, Copy, Debug)]
struct TileDrawResult {
    tile_rect: egui::Rect,
    bookmark_rect: egui::Rect,
    blueprint_badge_rect: egui::Rect,
}

struct TileFooterResult {
    sub_action_taken: bool,
    bookmark_rect: egui::Rect,
    blueprint_badge_rect: egui::Rect,
    label_resp: Option<egui::Response>,
}

pub(crate) fn show_inner(app: &mut PaperCraftApp, ui: &mut egui::Ui) -> SidebarMetrics {
    let t = Tokens::for_prefs(&app.session.prefs);
    let mut metrics = SidebarMetrics::default();

    let prev_open = app.view.pages_sidebar_open;
    let mut panel_open = prev_open;
    let mut drag_drop_target: Option<usize> = None;
    let reveal_id = ui.make_persistent_id("papercraft_pages_sidebar_reveal");
    let reveal = crate::motion::panel_reveal_factor(ui.ctx(), reveal_id, panel_open);
    let content_opacity = crate::motion::panel_content_opacity(reveal);

    let frame = egui::Frame::NONE
        .fill(t.panel_bg)
        .inner_margin(egui::Margin::same(10));
    if let Some(panel_resp) = crate::fixed_side_panel_with_peer_in(
        ui,
        egui::Panel::left("papercraft_pages_sidebar")
            .drag_to_open(false)
            .show_separator_line(false),
        DEFAULT_SIDEBAR_WIDTH,
        app.view.inspector_open,
        crate::safe_viewport_rect(app, ui.ctx()).width(),
        frame,
    )
    .show_collapsible(ui, &mut panel_open, |ui| {
        ui.multiply_opacity(content_opacity);
        drag_drop_target = show_contents(app, ui, &t, &mut metrics);
    }) {
        metrics.panel_rect = panel_resp.response.rect;
        crate::paint_sidebar_inner_edge(
            ui,
            metrics.panel_rect,
            crate::icons::SidebarEdge::Left,
            &t,
        );
    }
    if panel_open != prev_open {
        app.view.pages_sidebar_open = panel_open;
    }
    finish_drag_ghost(app, ui.ctx(), panel_open, drag_drop_target, &t);
    metrics
}

pub(crate) fn show_contents(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    t: &Tokens,
    metrics: &mut SidebarMetrics,
) -> Option<usize> {
    crate::touch_drag::handle_frame_start(ui.ctx());
    let header = draw_pages_header(app, ui, t);
    metrics.pages_header_rect = header.header_rect;
    metrics.settings_btn_rect = header.settings_btn_rect;
    metrics.all_tab_rect = header.all_tab_rect;
    metrics.saved_tab_rect = header.saved_tab_rect;
    metrics.select_btn_rect = header.select_btn_rect;
    metrics.blueprint_btn_rect = header.blueprint_btn_rect;
    ui.add_space(6.0);

    let page_count = app.session.doc.page_count();
    let active_idx = app
        .session
        .doc
        .active_page_index()
        .min(page_count.saturating_sub(1));
    let active_page = app.session.doc.with_resolved_page(active_idx, Clone::clone);

    // Lay out the scroll viewport and docked footer top-down so the
    // footer stays pinned to the bottom at its exact natural height
    // without colliding with the page thumbnail grid.
    let footer_gap = 8.0_f32;
    let item_gap = ui.spacing().item_spacing.y;
    let actions_collapse_id = ui.make_persistent_id("papercraft_pages_footer_actions_collapse");
    let (footer_h_id, expected_footer_h, active_drawer_animating) = if app.view.pages_select_mode {
        let id = ui.make_persistent_id("papercraft_pages_batch_footer_h");
        let h = ui
            .ctx()
            .data(|d| d.get_temp::<f32>(id))
            .unwrap_or(BATCH_FOOTER_HEIGHT_ESTIMATE);
        (id, h, false)
    } else {
        let id = ui.make_persistent_id("papercraft_pages_active_footer_base_h");
        let base_h = ui
            .ctx()
            .data(|d| d.get_temp::<f32>(id))
            .unwrap_or(ACTIVE_FOOTER_COLLAPSED_HEIGHT_ESTIMATE);
        let reveal = ui.ctx().animate_bool_with_time_and_easing(
            actions_collapse_id,
            app.view.pages_footer_actions_open,
            crate::motion::STANDARD_DURATION_S,
            crate::motion::ease_out_cubic,
        );
        let drawer_h = ui
            .ctx()
            .data(|d| d.get_temp::<f32>(actions_collapse_id.with("collapse_h")))
            .filter(|h| h.is_finite() && *h > 1.0)
            .unwrap_or(ACTIVE_FOOTER_ACTIONS_HEIGHT_ESTIMATE);
        let extra_h = if !app.view.pages_footer_actions_open && reveal <= 0.001 {
            0.0
        } else if app.view.pages_footer_actions_open && reveal >= 0.999 {
            drawer_h
        } else {
            let target_h = (drawer_h * crate::motion::smoothstep(reveal))
                .max(0.0)
                .round();
            if target_h <= 0.5 { 0.0 } else { target_h }
        };
        let animating = reveal > 0.001 && reveal < 0.999;
        (id, base_h + extra_h, animating)
    };
    let avail_h = ui.available_height();
    let scroll_h = (avail_h - expected_footer_h - footer_gap - item_gap).max(48.0);

    let current_page_state = LastSidebarPageState {
        notebook_index: app.session.active_notebook,
        notebook_id: app.session.doc.id.clone(),
        active_idx,
        page_count,
    };
    let last_page_state_id = ui.make_persistent_id("papercraft_pages_sidebar_last_page_state");
    let last_page_state = ui
        .ctx()
        .data(|d| d.get_temp::<LastSidebarPageState>(last_page_state_id));
    let scroll_to_active = last_page_state.as_ref() != Some(&current_page_state);
    let jump_immediately = last_page_state.as_ref().is_none_or(|prev| {
        prev.notebook_index != current_page_state.notebook_index
            || prev.notebook_id != current_page_state.notebook_id
    });
    let outer_settled_id = ui.make_persistent_id("papercraft_pages_outer_settled");
    let prev_outer_settled = ui
        .ctx()
        .data(|d| d.get_temp::<bool>(outer_settled_id))
        .unwrap_or(false);

    // Keep selected_page_indices valid after removals/notebook changes.
    app.view
        .selected_page_indices
        .retain(|&idx| idx < page_count);

    let visible_indices: Vec<usize> = if app.view.pages_bookmarked_only {
        app.session.doc.bookmarked_page_indices()
    } else {
        (0..page_count).collect()
    };

    let scroll_source = crate::touch_drag::scroll_source(ui, app);
    let compact_scroll = avail_h < expected_footer_h + 64.0;
    let scroll_id_salt = if compact_scroll {
        "pages_sidebar_compact_scroll"
    } else {
        "pages_thumbnail_scroll"
    };
    let grid_state_base_id = ui.scope_id();
    let jump_active = scroll_to_active && jump_immediately;
    let scroll_id = ui.make_persistent_id(egui::IdSalt::new(scroll_id_salt));
    let dragging_bar = crate::scrollbar::is_scroll_area_bar_dragging(ui.ctx(), scroll_id);
    let jump_offset_y = if jump_active {
        crate::scrollbar::clear_pending_offset(ui.ctx(), scroll_id);
        let target_viewport_h = if compact_scroll {
            avail_h.max(48.0)
        } else {
            scroll_h
        };
        egui::scroll_area::State::default().store(ui.ctx(), scroll_id);
        estimated_active_scroll_offset(
            app,
            ui,
            grid_state_base_id,
            &visible_indices,
            active_idx,
            target_viewport_h,
        )
    } else {
        None
    };
    let pending_scroll_y = if jump_active {
        None
    } else {
        crate::scrollbar::take_pending_offset(ui.ctx(), scroll_id)
    };
    let build_scroll_area = |id_salt: &'static str, max_h: f32| {
        let mut area = egui::ScrollArea::vertical()
            .id_salt(id_salt)
            .scroll_source(scroll_source)
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .max_height(max_h)
            .auto_shrink([false, false])
            .animated(!jump_active && pending_scroll_y.is_none());
        if let Some(offset_y) = pending_scroll_y.or(jump_offset_y) {
            area = area.vertical_scroll_offset(offset_y);
        }
        area
    };
    let sidebar_interactive =
        app.view.active_modal.is_none() && !app.view.motion.screen.is_exiting();
    let (footer_layout, scroll_rect, grid_tiles, drag_drop_target) = if compact_scroll {
        let outer_scroll = build_scroll_area("pages_sidebar_compact_scroll", avail_h.max(48.0))
            .show_viewport(ui, |ui, viewport| {
                let scroll_y_id = ui.make_persistent_id("papercraft_pages_sidebar_scroll_y");
                let prev_scroll_y = ui.ctx().data(|d| d.get_temp::<f32>(scroll_y_id));
                if prev_scroll_y.is_some_and(|y| (y - viewport.min.y).abs() > 0.5) {
                    crate::pdf_view::note_sidebar_scroll_motion(ui.ctx());
                }
                ui.ctx()
                    .data_mut(|d| d.insert_temp(scroll_y_id, viewport.min.y));

                let tiles = draw_thumbnail_grid(
                    app,
                    ui,
                    ThumbnailGridSpec {
                        state_base_id: grid_state_base_id,
                        total_pages: page_count,
                        visible_indices: &visible_indices,
                        active_idx,
                        viewport,
                    },
                    t,
                );
                if scroll_to_active
                    && !dragging_bar
                    && prev_outer_settled
                    && tiles.layout_settled
                    && tiles.active_tile_rect != egui::Rect::NOTHING
                {
                    ui.scroll_to_rect(tiles.active_tile_rect, None);
                }
                ui.add_space(footer_gap);
                let footer = if app.view.pages_select_mode {
                    draw_batch_selection_footer(app, ui, page_count, &visible_indices, t)
                } else {
                    draw_active_page_footer(
                        app,
                        ui,
                        actions_collapse_id,
                        active_idx,
                        page_count,
                        active_page.as_ref(),
                        t,
                    )
                };
                (tiles, footer)
            });
        if outer_scroll.inner_rect.width() >= 24.0 {
            let rail_right = outer_scroll.inner_rect.right() + 10.0;
            let rail_rect = egui::Rect::from_min_max(
                egui::pos2(rail_right - 18.0, outer_scroll.inner_rect.top() + 2.0),
                egui::pos2(
                    rail_right,
                    (outer_scroll.inner_rect.bottom() - 2.0)
                        .max(outer_scroll.inner_rect.top() + 2.0),
                ),
            );
            crate::scrollbar::attach_vertical_to_scroll_area(
                ui,
                app,
                &outer_scroll,
                rail_rect,
                2.0,
                sidebar_interactive,
                t,
            );
        }
        let (tiles_out, footer) = outer_scroll.inner;
        let drag_drop = tiles_out.drag_drop_target;
        (footer, outer_scroll.inner_rect, tiles_out, drag_drop)
    } else {
        let scroll_out = build_scroll_area("pages_thumbnail_scroll", scroll_h).show_viewport(
            ui,
            |ui, viewport| {
                let scroll_y_id = ui.make_persistent_id("papercraft_pages_sidebar_scroll_y");
                let prev_scroll_y = ui.ctx().data(|d| d.get_temp::<f32>(scroll_y_id));
                if prev_scroll_y.is_some_and(|y| (y - viewport.min.y).abs() > 0.5) {
                    crate::pdf_view::note_sidebar_scroll_motion(ui.ctx());
                }
                ui.ctx()
                    .data_mut(|d| d.insert_temp(scroll_y_id, viewport.min.y));

                let tiles = draw_thumbnail_grid(
                    app,
                    ui,
                    ThumbnailGridSpec {
                        state_base_id: grid_state_base_id,
                        total_pages: page_count,
                        visible_indices: &visible_indices,
                        active_idx,
                        viewport,
                    },
                    t,
                );
                if scroll_to_active
                    && !dragging_bar
                    && prev_outer_settled
                    && tiles.layout_settled
                    && tiles.active_tile_rect != egui::Rect::NOTHING
                {
                    ui.scroll_to_rect(tiles.active_tile_rect, None);
                }
                tiles
            },
        );
        if scroll_out.inner_rect.width() >= 24.0 {
            let rail_right = scroll_out.inner_rect.right() + 10.0;
            let rail_rect = egui::Rect::from_min_max(
                egui::pos2(rail_right - 18.0, scroll_out.inner_rect.top() + 2.0),
                egui::pos2(
                    rail_right,
                    (scroll_out.inner_rect.bottom() - 2.0).max(scroll_out.inner_rect.top() + 2.0),
                ),
            );
            crate::scrollbar::attach_vertical_to_scroll_area(
                ui,
                app,
                &scroll_out,
                rail_rect,
                2.0,
                sidebar_interactive,
                t,
            );
        }

        ui.add_space(footer_gap);
        let footer_layout = if app.view.pages_select_mode {
            draw_batch_selection_footer(app, ui, page_count, &visible_indices, t)
        } else {
            draw_active_page_footer(
                app,
                ui,
                actions_collapse_id,
                active_idx,
                page_count,
                active_page.as_ref(),
                t,
            )
        };
        let drag_drop = scroll_out.inner.drag_drop_target;
        (
            footer_layout,
            scroll_out.inner_rect,
            scroll_out.inner,
            drag_drop,
        )
    };
    metrics.scroll_rect = scroll_rect;
    metrics.first_tile_rect = grid_tiles.first_tile_rect;
    metrics.active_tile_rect = grid_tiles.active_tile_rect;
    metrics.first_bookmark_rect = grid_tiles.first_bookmark_rect;
    metrics.first_blueprint_badge_rect = grid_tiles.first_blueprint_badge_rect;
    metrics.footer_rect = footer_layout.footer_rect;
    metrics.insert_pdf_btn_rect = footer_layout.insert_pdf_rect;
    metrics.duplicate_btn_rect = footer_layout.duplicate_rect;
    metrics.rotate_btn_rect = footer_layout.rotate_rect;
    metrics.transfer_btn_rect = footer_layout.transfer_rect;
    metrics.remove_btn_rect = footer_layout.remove_rect;
    metrics.add_page_btn_rect = footer_layout.add_page_rect;
    metrics.add_page_menu_btn_rect = footer_layout.add_page_menu_rect;
    metrics.more_actions_btn_rect = footer_layout.more_actions_rect;
    metrics.batch_dup_btn_rect = footer_layout.batch_dup_rect;
    metrics.batch_rotate_btn_rect = footer_layout.batch_rotate_rect;
    metrics.batch_transfer_btn_rect = footer_layout.batch_transfer_rect;
    metrics.batch_export_btn_rect = footer_layout.batch_export_rect;

    let measured_footer_h = metrics.footer_rect.height();
    let footer_settled = (measured_footer_h - expected_footer_h).abs() <= 0.5;
    if !footer_settled && !active_drawer_animating {
        let cache_h = if app.view.pages_select_mode || !app.view.pages_footer_actions_open {
            measured_footer_h
        } else {
            let drawer_h = ui
                .ctx()
                .data(|d| d.get_temp::<f32>(actions_collapse_id.with("collapse_h")))
                .filter(|h| h.is_finite() && *h > 1.0)
                .unwrap_or(ACTIVE_FOOTER_ACTIONS_HEIGHT_ESTIMATE);
            (measured_footer_h - drawer_h).max(1.0)
        };
        ui.ctx().data_mut(|d| d.insert_temp(footer_h_id, cache_h));
        ui.ctx().request_repaint();
    }
    let outer_settled = footer_settled;
    ui.ctx()
        .data_mut(|d| d.insert_temp(outer_settled_id, outer_settled));
    let all_settled = prev_outer_settled && outer_settled && grid_tiles.layout_settled;
    if scroll_to_active {
        if all_settled {
            ui.ctx()
                .data_mut(|d| d.insert_temp(last_page_state_id, current_page_state));
        } else {
            ui.ctx().request_repaint();
        }
    }
    crate::touch_drag::cleanup_if_idle(ui.ctx(), app.view.active_modal.is_some());
    drag_drop_target
}

#[derive(Clone, PartialEq, Eq)]
struct LastSidebarPageState {
    notebook_index: usize,
    notebook_id: String,
    active_idx: usize,
    page_count: usize,
}

fn grid_avail_w_id(base_id: egui::Id) -> egui::Id {
    base_id.with("papercraft_pages_grid_avail_w")
}

fn estimated_active_scroll_offset(
    app: &PaperCraftApp,
    ui: &egui::Ui,
    grid_state_base_id: egui::Id,
    visible_indices: &[usize],
    active_idx: usize,
    viewport_h: f32,
) -> Option<f32> {
    let vis_pos = visible_indices.iter().position(|&idx| idx == active_idx)?;
    let avail_w = ui
        .ctx()
        .data(|d| d.get_temp::<f32>(grid_avail_w_id(grid_state_base_id)))
        .filter(|w| w.is_finite() && *w > 16.0)
        .unwrap_or_else(|| ui.available_width());
    let (grid_cols, _, _, _, sheet_w, row_gap) = grid_layout_params(ui, avail_w);
    let cached_chrome_h = ui
        .ctx()
        .data(|d| d.get_temp::<f32>(grid_chrome_h_id(grid_state_base_id)))
        .unwrap_or(40.0);
    let (row_tops, row_heights, total_h) = compute_grid_row_metrics(
        &app.session.doc,
        visible_indices,
        grid_cols,
        sheet_w,
        cached_chrome_h,
        row_gap,
    );
    let row = vis_pos / grid_cols.max(1);
    let (&row_top, &row_h) = (row_tops.get(row)?, row_heights.get(row)?);
    let max_offset = (total_h - viewport_h).max(0.0);
    Some(((row_top + row_h * 0.5) - viewport_h * 0.5).clamp(0.0, max_offset))
}

fn grid_layout_params(ui: &egui::Ui, avail_w: f32) -> (usize, f32, f32, f32, f32, f32) {
    let col_gap = ui.spacing().item_spacing.x;
    let item_spacing_y = ui.spacing().item_spacing.y;
    let grid_cols = if avail_w < 190.0 { 1_usize } else { 2_usize };
    let col_w = if grid_cols == 1 {
        avail_w.max(16.0)
    } else {
        ((avail_w - col_gap).max(16.0)) * 0.5
    };
    let sheet_w = (col_w - 14.0).clamp(16.0, 128.0);
    let row_gap = 6.0 + item_spacing_y;
    (grid_cols, col_gap, item_spacing_y, col_w, sheet_w, row_gap)
}

pub(crate) fn finish_drag_ghost(
    app: &mut PaperCraftApp,
    ctx: &egui::Context,
    panel_open: bool,
    drag_drop_target: Option<usize>,
    t: &Tokens,
) {
    if !panel_open
        || app.view.active_modal.is_some()
        || !app.view.pages_select_mode
        || app.session.is_read_only()
        || app.view.pages_bookmarked_only
        || app.session.doc.page_count() <= 1
    {
        app.view.pages_drag_source = None;
    } else if let Some(src) = app.view.pages_drag_source {
        paint_page_drag_ghost(app, ctx, src, drag_drop_target, t);
    }
}

fn draw_page_count_badge(ui: &mut egui::Ui, page_count: usize, t: &Tokens) {
    let label = page_count.to_string();
    let galley = ui
        .painter()
        .layout_no_wrap(label, egui::FontId::proportional(11.0), t.text_muted);
    let width = (galley.size().x + 12.0).max(22.0);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 20.0), egui::Sense::hover());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        paint_squircle(
            p,
            rect,
            10.0,
            t.toolbar_bg,
            egui::Stroke::new(1.0, t.border.gamma_multiply(0.75)),
        );
        p.galley(
            egui::pos2(
                rect.center().x - galley.size().x * 0.5,
                rect.center().y - galley.size().y * 0.5,
            ),
            galley,
            t.text_muted,
        );
    }
}

fn draw_settings_header_button(
    ui: &mut egui::Ui,
    active: bool,
    enabled: bool,
    t: &Tokens,
) -> egui::Response {
    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(30.0, 30.0), sense);
    if ui.is_rect_visible(rect) {
        let hover_t = crate::motion::hover_factor(
            ui.ctx(),
            resp.id.with("hov"),
            enabled && resp.hovered() && !active,
        );
        let press_t = crate::motion::press_factor(
            ui.ctx(),
            resp.id.with("prs"),
            enabled && resp.is_pointer_button_down_on(),
        );
        let (mut fill, stroke_c, stroke_w, icon_c) = if !enabled {
            (
                t.secondary_btn_disabled_bg(),
                t.hairline(),
                1.0,
                t.text_muted.gamma_multiply(0.55),
            )
        } else if active {
            (t.accent_soft, t.accent, 1.5, t.accent)
        } else {
            (
                crate::motion::lerp_color(
                    t.secondary_btn_bg(),
                    t.secondary_btn_hover_bg(),
                    hover_t,
                ),
                crate::motion::lerp_color(
                    t.control_border(),
                    t.accent.gamma_multiply(0.6),
                    hover_t,
                ),
                1.0,
                t.accent_icon_fg(),
            )
        };
        if press_t > 0.001 {
            fill = crate::motion::lerp_color(fill, t.text.gamma_multiply(0.09), press_t * 0.42);
        }
        let draw_rect = rect.shrink(0.45 * press_t);
        let elev_scale = if enabled && !active {
            (1.0 - press_t * 0.85).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let p = ui.painter();
        crate::squircle::paint_squircle_surface(
            p,
            draw_rect,
            crate::squircle::SquircleSurface {
                fill,
                stroke: egui::Stroke::new(stroke_w, stroke_c),
                corner_radius: 10,
                shadow: (elev_scale > 0.02).then(|| t.button_shadow(elev_scale)),
            },
        );
        let icon_rect = egui::Rect::from_center_size(draw_rect.center(), egui::vec2(15.5, 15.5));
        paint_icon(p, icon_rect, Icon::Settings, icon_c);
    }
    if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

fn draw_pages_header_top_row(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    page_count: usize,
    t: &Tokens,
) -> egui::Rect {
    let mut settings_btn_rect = egui::Rect::NOTHING;
    ui.horizontal(|ui| {
        ui.set_height(30.0);
        ui.spacing_mut().item_spacing.x = 6.0;
        let (icon_rect, _) =
            ui.allocate_exact_size(egui::vec2(17.0, 17.0), egui::Sense::hover());
        paint_icon(ui.painter(), icon_rect, Icon::Notebook, t.accent_icon_fg());
        ui.label(
            egui::RichText::new("Pages")
                .size(14.5)
                .strong()
                .color(t.text),
        );
        draw_page_count_badge(ui, page_count, t);

        let show_close = crate::safe_viewport_rect(app, ui.ctx()).width() < 540.0;
        app.view.last_pages_close_rect = None;
        app.view.last_pages_settings_rect = None;
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if show_close {
                let close_resp = compact_icon_button(ui, Icon::Close, None, false, true, t)
                    .on_hover_text("Close Pages sidebar");
                app.view.last_pages_close_rect = Some(close_resp.rect);
                if close_resp.clicked() {
                    app.view.pages_sidebar_open = false;
                    if app.view.motion.toolbar_auto_hide.reveal <= 0.05 {
                        app.view.motion.toolbar_auto_hide.suppress_edge_hover_pos = Some(
                            close_resp
                                .interact_pointer_pos()
                                .unwrap_or_else(|| close_resp.rect.center()),
                        );
                    }
                }
            }
            let nb_settings_open = app.view.active_modal == Some(ActiveModal::NotebookSettings);
            let editable = !app.session.is_read_only();
            let settings_resp = draw_settings_header_button(ui, nb_settings_open, editable, t)
                .on_hover_text(if editable {
                    "Notebook Settings — Customize notebook details, cover, tags, page size, and paper style"
                } else {
                    "Notebook settings are disabled in Read-Only mode"
                });
            settings_btn_rect = settings_resp.rect;
            app.view.last_pages_settings_rect = Some(settings_resp.rect);
            if settings_resp.clicked() {
                modal::open(app, ActiveModal::NotebookSettings);
            }
        });
    });
    settings_btn_rect
}

fn draw_blueprint_mode_button(
    ui: &mut egui::Ui,
    active: bool,
    size: egui::Vec2,
    t: &Tokens,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let hover_t = crate::motion::hover_factor(ui.ctx(), resp.id.with("hov"), resp.hovered());
        let active_t = crate::motion::hover_factor(ui.ctx(), resp.id.with("act"), active);
        let press_t = crate::motion::press_factor(
            ui.ctx(),
            resp.id.with("prs"),
            resp.is_pointer_button_down_on(),
        );
        let blue = t.blueprint_blue();
        let off_fill =
            crate::motion::lerp_color(t.secondary_btn_bg(), t.secondary_btn_hover_bg(), hover_t);
        let on_tint = if t.is_dark { 0.14 } else { 0.10 };
        let on_base = crate::motion::lerp_color(t.field_bg, blue, on_tint);
        let on_fill =
            crate::motion::lerp_color(on_base, blue, hover_t * if t.is_dark { 0.08 } else { 0.06 });
        let mut fill = crate::motion::lerp_color(off_fill, on_fill, active_t);
        if press_t > 0.001 {
            fill = crate::motion::lerp_color(fill, t.text.gamma_multiply(0.09), press_t * 0.42);
        }

        let off_border = crate::motion::lerp_color(
            t.control_border(),
            t.text_muted.gamma_multiply(0.6),
            hover_t,
        );
        let border = crate::motion::lerp_color(off_border, blue, active_t);
        let stroke_w = crate::motion::lerp_f32(1.0, 1.5, active_t);
        let draw_rect = rect.shrink(0.45 * press_t);
        let elev_scale = (1.0 - active_t) * (1.0 - press_t * 0.85);

        crate::squircle::paint_squircle_surface(
            ui.painter(),
            draw_rect,
            crate::squircle::SquircleSurface {
                fill,
                stroke: egui::Stroke::new(stroke_w, border),
                corner_radius: 11,
                shadow: (elev_scale > 0.02).then(|| t.button_shadow(elev_scale)),
            },
        );
        let icon_rect = egui::Rect::from_center_size(draw_rect.center(), egui::vec2(16.0, 16.0));
        paint_icon(ui.painter(), icon_rect, Icon::Blueprint, blue);
    }
    let tip = if active {
        "Blueprint Mode (On) — Return to Infinite Flow mode with stacked pages and drawing kept inside page boundaries"
    } else {
        "Blueprint Mode (Off) — Switch from continuous stacked pages to Blueprint mode to write and draw outside page boundaries"
    };
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tip)
}

fn draw_pages_header_controls_row(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    bookmark_count: usize,
    t: &Tokens,
) -> (egui::Rect, egui::Rect, egui::Rect, egui::Rect) {
    let avail_w = ui.available_width();
    let select_w = 34.0_f32;
    let blueprint_w = 34.0_f32;
    let gap = 6.0_f32;
    let switch_w = (avail_w - select_w - blueprint_w - gap * 2.0).max(64.0);
    let mut all_tab_rect = egui::Rect::NOTHING;
    let mut saved_tab_rect = egui::Rect::NOTHING;
    let mut select_btn_rect = egui::Rect::NOTHING;
    let mut blueprint_btn_rect = egui::Rect::NOTHING;

    ui.horizontal(|ui| {
        ui.set_height(34.0);
        ui.spacing_mut().item_spacing.x = gap;

        let bm_count_str = bookmark_count.to_string();
        let bm_label = (bookmark_count > 0).then_some(bm_count_str.as_str());
        let bm_tip = if bookmark_count > 0 {
            format!("Bookmarked pages — show only bookmarked pages ({bookmark_count} saved)")
        } else {
            "Bookmarked pages — show only bookmarked pages in this notebook".to_string()
        };
        let options = [
            SwitchOption::new(
                Some(Icon::GridView),
                None,
                "All pages — show every page in this notebook",
                true,
            ),
            SwitchOption::new(Some(Icon::Bookmark), bm_label, &bm_tip, true),
        ];
        let active_idx = Some(usize::from(app.view.pages_bookmarked_only));
        let mut clicked_tab = None;
        let switch_resp = ui
            .allocate_ui_with_layout(
                egui::vec2(switch_w, 32.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    let (clicked, resp) = segmented_switch(
                        ui,
                        "papercraft_pages_filter_switch",
                        &options,
                        active_idx,
                        SwitchLayout::EqualWidth,
                        t,
                    );
                    clicked_tab = clicked;
                    resp
                },
            )
            .inner;
        let sw_rect = switch_resp.rect;
        let mid_x = sw_rect.center().x;
        all_tab_rect = egui::Rect::from_min_max(sw_rect.min, egui::pos2(mid_x, sw_rect.bottom()));
        saved_tab_rect =
            egui::Rect::from_min_max(egui::pos2(mid_x, sw_rect.top()), sw_rect.max);
        match clicked_tab {
            Some(0) => app.view.pages_bookmarked_only = false,
            Some(1) => app.view.pages_bookmarked_only = true,
            _ => {}
        }

        let (select_icon, select_tone, select_tip) = if app.view.pages_select_mode {
            (
                Icon::CheckSquare,
                ActionTone::Selected,
                "Done selecting — return to active page actions",
            )
        } else {
            (
                Icon::RectangleShape,
                ActionTone::Surface,
                "Select pages (or Shift+click any page) to drag-reorder, duplicate, rotate, export, transfer, or remove",
            )
        };
        let select_resp = sidebar_icon_tile_button(
            ui,
            select_icon,
            select_tone,
            true,
            egui::vec2(select_w, 32.0),
            t,
        )
        .on_hover_text(select_tip);
        select_btn_rect = select_resp.rect;
        if select_resp.clicked() {
            app.view.pages_select_mode = !app.view.pages_select_mode;
            if !app.view.pages_select_mode {
                app.view.selected_page_indices.clear();
                app.view.pages_drag_source = None;
            }
        }

        let bp_active =
            app.session.prefs.canvas_page_mode == papercraft_doc::CanvasPageMode::Blueprint;
        let bp_resp = draw_blueprint_mode_button(ui, bp_active, egui::vec2(blueprint_w, 32.0), t);
        blueprint_btn_rect = bp_resp.rect;
        if bp_resp.clicked() {
            crate::canvas::commit_pending_text(app);
            if let Ok(res) = app
                .session
                .execute("canvas.setPageMode", &json!({ "toggle": true }))
            {
                let enabled = res.get("mode").and_then(serde_json::Value::as_str)
                    == Some("Blueprint");
                app.view.motion.auto_hide_toast = Some(
                    crate::motion::AutoHideToastState::start_kind(
                        crate::motion::StatusToastKind::Blueprint,
                        enabled,
                    ),
                );
            }
            ui.ctx().request_repaint();
        }
    });

    (
        all_tab_rect,
        saved_tab_rect,
        select_btn_rect,
        blueprint_btn_rect,
    )
}

fn draw_pages_header(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) -> HeaderLayout {
    let page_count = app.session.doc.page_count();
    let bookmark_count = app.session.doc.bookmarked_page_count();
    let mut settings_btn_rect = egui::Rect::NOTHING;
    let mut all_tab_rect = egui::Rect::NOTHING;
    let mut saved_tab_rect = egui::Rect::NOTHING;
    let mut select_btn_rect = egui::Rect::NOTHING;
    let mut blueprint_btn_rect = egui::Rect::NOTHING;

    let header_rect = ui
        .vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            settings_btn_rect = draw_pages_header_top_row(app, ui, page_count, t);
            ui.add_space(6.0);
            (
                all_tab_rect,
                saved_tab_rect,
                select_btn_rect,
                blueprint_btn_rect,
            ) = draw_pages_header_controls_row(app, ui, bookmark_count, t);
            ui.add_space(8.0);
            draw_card_hairline(ui, t);
        })
        .response
        .rect;

    HeaderLayout {
        header_rect,
        settings_btn_rect,
        all_tab_rect,
        saved_tab_rect,
        select_btn_rect,
        blueprint_btn_rect,
    }
}

fn tile_sheet_height(doc: &papercraft_doc::Document, page_idx: usize, sheet_w: f32) -> f32 {
    let (w, h) = doc.page_dimensions(page_idx).unwrap_or((1200, 1600));
    let aspect = (h.max(1) as f32) / (w.max(1) as f32);
    (sheet_w * aspect).clamp(64.0, 168.0)
}

fn compute_grid_row_metrics(
    doc: &papercraft_doc::Document,
    visible_indices: &[usize],
    cols: usize,
    sheet_w: f32,
    chrome_h: f32,
    row_gap: f32,
) -> (Vec<f32>, Vec<f32>, f32) {
    let cols = cols.max(1);
    let total_rows = visible_indices.len().div_ceil(cols);
    let mut row_tops = Vec::with_capacity(total_rows);
    let mut row_heights = Vec::with_capacity(total_rows);
    let mut y = 0.0_f32;
    for pair in visible_indices.chunks(cols) {
        let max_sheet_h = pair
            .iter()
            .map(|&idx| tile_sheet_height(doc, idx, sheet_w))
            .fold(64.0_f32, f32::max);
        let row_h = max_sheet_h + chrome_h;
        row_tops.push(y);
        row_heights.push(row_h);
        y += row_h + row_gap;
    }
    let total_h = if total_rows == 0 { 0.0 } else { y - row_gap };
    (row_tops, row_heights, total_h)
}

fn visible_row_bounds(
    row_tops: &[f32],
    row_heights: &[f32],
    viewport: egui::Rect,
) -> (usize, usize) {
    let total_rows = row_tops.len();
    if total_rows == 0 {
        return (0, 0);
    }
    let vis_top = (viewport.top() - 80.0).max(0.0);
    let vis_bot = viewport.bottom() + 80.0;
    let mut first = row_tops.partition_point(|&top| top + 256.0 < vis_top);
    while first < total_rows && row_tops[first] + row_heights[first] < vis_top {
        first += 1;
    }
    if first >= total_rows {
        let last = total_rows - 1;
        return (last, last);
    }
    let mut last = first;
    while last + 1 < total_rows && row_tops[last + 1] <= vis_bot {
        last += 1;
    }
    (first, last)
}

fn grid_chrome_h_id(base_id: egui::Id) -> egui::Id {
    base_id.with("papercraft_pages_tile_chrome_h")
}

fn update_grid_layout_settled(
    ui: &egui::Ui,
    grid_state_base_id: egui::Id,
    avail_w: f32,
    bar_expected: bool,
    measured_chrome_h: Option<f32>,
) -> bool {
    let avail_w_id = grid_avail_w_id(grid_state_base_id);
    let prev_avail_w = ui.ctx().data(|d| d.get_temp::<f32>(avail_w_id));
    let avail_w_settled = prev_avail_w.is_some_and(|w| (w - avail_w).abs() <= 0.05);
    if !avail_w_settled {
        ui.ctx().data_mut(|d| d.insert_temp(avail_w_id, avail_w));
    }

    let bar_id = grid_state_base_id.with("papercraft_pages_grid_bar_expected");
    let prev_bar = ui.ctx().data(|d| d.get_temp::<bool>(bar_id));
    let bar_settled = prev_bar == Some(bar_expected);
    if !bar_settled {
        ui.ctx().data_mut(|d| d.insert_temp(bar_id, bar_expected));
    }

    let chrome_id = grid_chrome_h_id(grid_state_base_id);
    let cached_chrome = ui.ctx().data(|d| d.get_temp::<f32>(chrome_id));
    let chrome_ref = cached_chrome.unwrap_or(40.0);
    let chrome_settled =
        cached_chrome.is_some() && measured_chrome_h.is_none_or(|m| (m - chrome_ref).abs() <= 0.05);
    if let Some(measured) = measured_chrome_h
        && (cached_chrome.is_none() || (measured - chrome_ref).abs() > 0.05)
    {
        ui.ctx().data_mut(|d| d.insert_temp(chrome_id, measured));
    }

    let settled = avail_w_settled && bar_settled && chrome_settled;
    if !settled {
        ui.ctx().request_repaint();
    }
    settled
}

#[derive(Clone, PartialEq, Eq)]
struct GridRowMetricsKey {
    notebook: usize,
    revision: u64,
    bookmarked_only: bool,
    cols: usize,
    visible_len: usize,
    sheet_w_bits: u32,
    chrome_h_bits: u32,
    row_gap_bits: u32,
}

#[derive(Clone)]
struct CachedGridRowMetrics {
    key: GridRowMetricsKey,
    metrics: std::sync::Arc<(Vec<f32>, Vec<f32>, f32)>,
}

#[derive(Clone)]
struct CachedOobFlags {
    key: (usize, u64, usize),
    flags: std::sync::Arc<Vec<bool>>,
}

fn page_out_of_bounds_flags(
    app: &PaperCraftApp,
    ui: &egui::Ui,
    total_pages: usize,
) -> std::sync::Arc<Vec<bool>> {
    let key = (
        app.session.active_notebook,
        app.session.revision,
        total_pages,
    );
    let cache_id = ui.make_persistent_id("papercraft_pages_oob_flags");
    if let Some(entry) = ui
        .ctx()
        .data(|d| d.get_temp::<CachedOobFlags>(cache_id))
        .filter(|e| e.key == key)
    {
        return entry.flags;
    }
    let flags = std::sync::Arc::new(
        (0..total_pages)
            .map(|idx| app.session.doc.page_has_out_of_bounds_annotations(idx))
            .collect::<Vec<_>>(),
    );
    ui.ctx().data_mut(|d| {
        d.insert_temp(
            cache_id,
            CachedOobFlags {
                key,
                flags: std::sync::Arc::clone(&flags),
            },
        );
    });
    flags
}

struct ThumbnailGridSpec<'a> {
    state_base_id: egui::Id,
    total_pages: usize,
    visible_indices: &'a [usize],
    active_idx: usize,
    viewport: egui::Rect,
}

fn draw_thumbnail_grid(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    spec: ThumbnailGridSpec<'_>,
    t: &Tokens,
) -> GridTiles {
    let ThumbnailGridSpec {
        state_base_id: grid_state_base_id,
        total_pages,
        visible_indices,
        active_idx,
        viewport,
    } = spec;
    let mut tiles = GridTiles {
        first_tile_rect: egui::Rect::NOTHING,
        active_tile_rect: egui::Rect::NOTHING,
        first_bookmark_rect: egui::Rect::NOTHING,
        first_blueprint_badge_rect: egui::Rect::NOTHING,
        layout_settled: true,
        drag_drop_target: None,
    };
    if visible_indices.is_empty() {
        ui.add_space(16.0);
        ui.vertical_centered(|ui| {
            ui.label(
                egui::RichText::new("No bookmarked pages yet")
                    .size(13.0)
                    .color(t.text),
            );
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new(
                    "Click the bookmark icon on any page thumbnail to pin it here.",
                )
                .size(12.0)
                .color(t.text_muted),
            );
        });
        return tiles;
    }

    let avail_w = ui.available_width();
    let (grid_cols, col_gap, item_spacing_y, col_w, sheet_w, row_gap) =
        grid_layout_params(ui, avail_w);

    let cached_chrome_h = ui
        .ctx()
        .data(|d| d.get_temp::<f32>(grid_chrome_h_id(grid_state_base_id)))
        .unwrap_or(40.0);

    let metrics_key = GridRowMetricsKey {
        notebook: app.session.active_notebook,
        revision: app.session.revision,
        bookmarked_only: app.view.pages_bookmarked_only,
        cols: grid_cols,
        visible_len: visible_indices.len(),
        sheet_w_bits: sheet_w.to_bits(),
        chrome_h_bits: cached_chrome_h.to_bits(),
        row_gap_bits: row_gap.to_bits(),
    };
    let metrics_cache_id = ui.make_persistent_id("papercraft_pages_grid_row_metrics");
    let cached_metrics = ui
        .ctx()
        .data(|d| d.get_temp::<CachedGridRowMetrics>(metrics_cache_id))
        .filter(|entry| entry.key == metrics_key)
        .map(|entry| std::sync::Arc::clone(&entry.metrics))
        .unwrap_or_else(|| {
            let computed = std::sync::Arc::new(compute_grid_row_metrics(
                &app.session.doc,
                visible_indices,
                grid_cols,
                sheet_w,
                cached_chrome_h,
                row_gap,
            ));
            ui.ctx().data_mut(|d| {
                d.insert_temp(
                    metrics_cache_id,
                    CachedGridRowMetrics {
                        key: metrics_key,
                        metrics: std::sync::Arc::clone(&computed),
                    },
                );
            });
            computed
        });
    let (row_tops, row_heights, total_h) = (
        cached_metrics.0.as_slice(),
        cached_metrics.1.as_slice(),
        cached_metrics.2,
    );
    let total_rows = row_tops.len();
    let (first_vis, last_vis) = visible_row_bounds(row_tops, row_heights, viewport);
    let content_origin = ui.cursor().left_top();

    if first_vis > 0 {
        let top_skip = (row_tops[first_vis] - item_spacing_y).max(0.0);
        ui.allocate_space(egui::vec2(avail_w, top_skip));
    }

    let mut interaction = GridInteractionState {
        pending_move: None,
        hovered_tile: None,
        pointer_released: ui.input(|i| i.pointer.any_released()),
    };
    let pointer_down = ui.input(|i| i.pointer.any_down());
    let escape_pressed = ui.input(|i| i.key_pressed(egui::Key::Escape));
    let touch_cancelled = ui.input(|i| {
        i.events.iter().any(|ev| {
            matches!(
                ev,
                egui::Event::Touch {
                    phase: egui::TouchPhase::Cancel,
                    ..
                }
            )
        })
    });
    let mut measured_chrome_h: Option<f32> = None;
    let oob_flags = page_out_of_bounds_flags(app, ui, total_pages);

    for row_idx in first_vis..=last_vis {
        if row_idx > first_vis {
            ui.add_space(6.0);
        }
        let start = row_idx * grid_cols;
        let end = (start + grid_cols).min(visible_indices.len());
        let pair = &visible_indices[start..end];
        ui.push_id(row_idx, |ui| {
            ui.columns(grid_cols, |cols| {
                for (col_idx, &page_idx) in pair.iter().enumerate() {
                    let Some(page) = app.session.doc.with_resolved_page(page_idx, Clone::clone)
                    else {
                        continue;
                    };
                    let has_blueprint_notes = oob_flags.get(page_idx).copied().unwrap_or(false);
                    let tile = draw_page_tile(
                        app,
                        &mut cols[col_idx],
                        TileRenderArgs {
                            page: &page,
                            page_idx,
                            total_pages,
                            selected: page_idx == active_idx,
                            has_blueprint_notes,
                        },
                        &mut interaction,
                        t,
                    );
                    let tile_rect = tile.tile_rect;
                    if measured_chrome_h.is_none() {
                        let tile_sheet_h = tile_sheet_height(&app.session.doc, page_idx, sheet_w);
                        measured_chrome_h = Some((tile_rect.height() - tile_sheet_h).max(20.0));
                    }
                    if row_idx == 0 && col_idx == 0 {
                        tiles.first_tile_rect = tile_rect;
                        tiles.first_bookmark_rect = tile.bookmark_rect;
                        tiles.first_blueprint_badge_rect = tile.blueprint_badge_rect;
                    }
                    if page_idx == active_idx {
                        tiles.active_tile_rect = tile_rect;
                    }
                }
            });
        });
    }

    if last_vis + 1 < total_rows {
        let cursor_rel = ui.cursor().top() - content_origin.y;
        let bottom_skip = (total_h - cursor_rel).max(0.0);
        if bottom_skip > 0.0 {
            ui.allocate_space(egui::vec2(avail_w, bottom_skip));
        }
    }

    let bar_expected = total_h > viewport.height() + 0.5;
    tiles.layout_settled = update_grid_layout_settled(
        ui,
        grid_state_base_id,
        avail_w,
        bar_expected,
        measured_chrome_h,
    );

    if tiles.first_tile_rect == egui::Rect::NOTHING && total_rows > 0 {
        tiles.first_tile_rect =
            egui::Rect::from_min_size(content_origin, egui::vec2(col_w, row_heights[0]));
    }
    if tiles.active_tile_rect == egui::Rect::NOTHING
        && let Some(vis_pos) = visible_indices.iter().position(|&idx| idx == active_idx)
    {
        let cols = grid_cols.max(1);
        let r = vis_pos / cols;
        let c = vis_pos % cols;
        if let (Some(&y_off), Some(&row_h)) = (row_tops.get(r), row_heights.get(r)) {
            let x = content_origin.x + (c as f32) * (col_w + col_gap);
            let y = content_origin.y + y_off;
            tiles.active_tile_rect =
                egui::Rect::from_min_size(egui::pos2(x, y), egui::vec2(col_w, row_h));
        }
    }

    if escape_pressed || touch_cancelled {
        interaction.pending_move = None;
        app.view.pages_drag_source = None;
    }
    commit_or_prompt_page_move(app, interaction.pending_move, pointer_down, ui);
    tiles.drag_drop_target = app
        .view
        .pages_drag_source
        .and_then(|src| interaction.hovered_tile.filter(|&dst| dst != src));
    tiles
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PendingPageMove {
    from: usize,
    to: usize,
}

struct GridInteractionState {
    pending_move: Option<PendingPageMove>,
    hovered_tile: Option<usize>,
    pointer_released: bool,
}

struct TileRenderArgs<'a> {
    page: &'a NotebookPage,
    page_idx: usize,
    total_pages: usize,
    selected: bool,
    has_blueprint_notes: bool,
}

struct SheetPreviewOpts {
    page_idx: usize,
    border_color: Color32,
    stroke_cache_scope: &'static str,
}

fn commit_or_prompt_page_move(
    app: &mut PaperCraftApp,
    pending_move: Option<PendingPageMove>,
    pointer_down: bool,
    ui: &egui::Ui,
) {
    match pending_move {
        Some(PendingPageMove { from, to }) => {
            app.view.pages_drag_source = None;
            app.view.pending_page_reorder = Some(crate::PendingPageReorder {
                notebook_index: app.session.active_notebook,
                from,
                to,
            });
            modal::open(app, ActiveModal::ConfirmReorderPage);
            ui.ctx().request_repaint();
        }
        None => {
            if !pointer_down {
                app.view.pages_drag_source = None;
            }
        }
    }
}

/// Renders the miniature paper, backdrop, images, strokes, text, and shapes inside `sheet_rect`.
fn paint_page_sheet_contents(
    app: &PaperCraftApp,
    ui: &mut egui::Ui,
    sheet_rect: egui::Rect,
    page: &NotebookPage,
    opts: SheetPreviewOpts,
) {
    let theme = app.session.prefs.theme;
    let (auto_contrast, eff_paper_color) =
        crate::effective_page_ink_context(page, &app.session.prefs);
    let paper_colors = eff_paper_color.resolved_colors(theme, auto_contrast);
    let has_backdrop = page.pdf_backdrop.is_some() || page.custom_image_backdrop.is_some();
    let preview_r = PAGE_PREVIEW_CORNER_RADIUS;
    let content_rect = if sheet_rect.width() > 4.0 && sheet_rect.height() > 4.0 {
        sheet_rect.shrink(0.5)
    } else {
        sheet_rect
    };
    let inner_r = (preview_r - 0.5).max(0.0);
    let inner_radii = [inner_r; 4];

    if page.is_cover {
        #[cfg(target_arch = "wasm32")]
        let thumb_cover_max_dim = 160;
        #[cfg(not(target_arch = "wasm32"))]
        let thumb_cover_max_dim = 240;
        crate::cover_art::paint_flat_cover_page_rounded(
            ui.ctx(),
            ui.painter(),
            content_rect,
            app.session.doc.cover,
            app.session.doc.custom_cover.as_ref(),
            thumb_cover_max_dim,
            inner_r,
        );
    } else {
        let eff_tpl = if has_backdrop {
            papercraft_doc::PaperTemplate::Blank
        } else {
            page.paper_template
        };
        paint_paper_preview_colors(
            ui.painter(),
            sheet_rect,
            eff_tpl,
            paper_colors,
            Color32::TRANSPARENT,
        );
        if has_backdrop {
            #[cfg(target_arch = "wasm32")]
            let thumb_pdf_max_dim = 160;
            #[cfg(not(target_arch = "wasm32"))]
            let thumb_pdf_max_dim = 240;
            if page.page_spaces.is_empty() {
                crate::pdf_view::paint_page_pdf_backdrop_rounded(
                    ui.ctx(),
                    ui.painter(),
                    content_rect,
                    &app.session.doc,
                    page,
                    thumb_pdf_max_dim,
                    inner_radii,
                );
            } else {
                crate::pdf_view::paint_backdrop_sliced_rounded(
                    ui.ctx(),
                    ui.painter(),
                    content_rect,
                    &crate::pdf_view::SlicedBackdropSpec {
                        page_height: page.height,
                        spaces: &page.page_spaces,
                        pdfs: &app.session.doc.pdf_documents,
                        image_templates: &app.session.doc.image_templates,
                        pdf_backdrop: page.pdf_backdrop,
                        custom_image_backdrop: page.custom_image_backdrop,
                        rotation: page.backdrop_rotation,
                        max_dim: thumb_pdf_max_dim,
                    },
                    inner_r,
                );
            }
        }
        if !page.page_spaces.is_empty() {
            let page_h = page.height.clamp(64, 8192) as f32;
            let sy = content_rect.height() / page_h.max(1.0);
            for band in papercraft_doc::normalize_page_spaces(&page.page_spaces, page.height) {
                let y0 = content_rect.top() + band.y as f32 * sy;
                let y1 = content_rect.top() + band.bottom() as f32 * sy;
                let r = egui::Rect::from_min_max(
                    egui::pos2(content_rect.left(), y0),
                    egui::pos2(content_rect.right(), y1),
                );
                let at_top = band.y <= 0.5;
                let at_bottom = band.bottom() >= f64::from(page_h) - 0.5;
                let band_radii = [
                    if at_top { inner_r } else { 0.0 },
                    if at_top { inner_r } else { 0.0 },
                    if at_bottom { inner_r } else { 0.0 },
                    if at_bottom { inner_r } else { 0.0 },
                ];
                paint_rounded_rect_filled(ui.painter(), r, band_radii, to_color32(band.color));
            }
        }
    }
    paint_thumbnail_images_rounded(ui, content_rect, page, inner_radii);
    paint_thumbnail_foreground_cached(
        ui,
        sheet_rect,
        ThumbForegroundTarget {
            page,
            notebook_idx: app.session.active_notebook,
            page_idx: opts.page_idx,
            scope: opts.stroke_cache_scope,
            theme,
            auto_contrast,
            defer_rebuild: app.view.selection_drag.is_some()
                || app.session.live_stroke.is_some()
                || app.session.live_eraser.is_some()
                || crate::pdf_view::is_sidebar_scroll_active(ui.ctx()),
            frame_counter: app.frame_counter,
            clip_radii: inner_radii,
        },
    );
    paint_rounded_rect_border(
        ui.painter(),
        sheet_rect,
        [preview_r; 4],
        egui::Stroke::new(1.0, opts.border_color),
    );
}

fn paint_page_tile_sheet(
    app: &PaperCraftApp,
    ui: &mut egui::Ui,
    page: &NotebookPage,
    page_idx: usize,
    border_color: Color32,
    batch_selected: bool,
    t: &Tokens,
) {
    let avail_w = ui.available_width().clamp(16.0, 128.0);
    let aspect = (page.height.max(1) as f32) / (page.width.max(1) as f32);
    let sheet_w = avail_w;
    let sheet_h = if aspect.is_finite() {
        (sheet_w * aspect).clamp(64.0, 168.0)
    } else {
        112.0
    };
    let (sheet_rect, _) =
        ui.allocate_exact_size(egui::vec2(sheet_w, sheet_h), egui::Sense::empty());

    if ui.is_rect_visible(sheet_rect) {
        paint_page_sheet_contents(
            app,
            ui,
            sheet_rect,
            page,
            SheetPreviewOpts {
                page_idx,
                border_color,
                stroke_cache_scope: "tile",
            },
        );
    }

    if app.view.pages_select_mode {
        let check_rect = egui::Rect::from_min_size(
            sheet_rect.left_top() + egui::vec2(4.0, 4.0),
            egui::vec2(16.0, 16.0),
        );
        ui.painter().rect_filled(
            check_rect,
            4.0,
            if batch_selected {
                t.accent
            } else {
                t.panel_bg.gamma_multiply(0.9)
            },
        );
        ui.painter().rect_stroke(
            check_rect,
            4.0,
            egui::Stroke::new(1.0, if batch_selected { t.accent } else { t.border }),
            egui::StrokeKind::Inside,
        );
        if batch_selected {
            paint_icon(
                ui.painter(),
                check_rect.shrink(2.5),
                Icon::Check,
                t.on_accent,
            );
        }
    }
}

fn clamp_ghost_pos(raw_pos: egui::Pos2, est_size: egui::Vec2, screen: egui::Rect) -> egui::Pos2 {
    if !screen.is_finite() || screen.width() <= 0.0 || screen.height() <= 0.0 {
        return raw_pos;
    }
    let min_x = screen.left();
    let max_x = (screen.right() - est_size.x.max(0.0)).max(min_x);
    let min_y = screen.top();
    let max_y = (screen.bottom() - est_size.y.max(0.0)).max(min_y);
    egui::pos2(raw_pos.x.clamp(min_x, max_x), raw_pos.y.clamp(min_y, max_y))
}

fn draw_drag_ghost_caption(
    ui: &mut egui::Ui,
    src_idx: usize,
    drop_target: Option<usize>,
    max_w: f32,
    t: &Tokens,
) {
    ui.set_max_width(max_w);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let (icon_rect, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::empty());
        paint_icon(ui.painter(), icon_rect, Icon::Paper, t.accent_icon_fg());
        ui.add(
            egui::Label::new(
                egui::RichText::new(format!("Page {}", src_idx + 1))
                    .size(12.5)
                    .color(t.text),
            )
            .truncate(),
        );
    });
    let (hint_text, hint_color) = if let Some(dst) = drop_target {
        (format!("Move to Pos {}", dst + 1), t.accent)
    } else {
        ("Drop on page".to_string(), t.text_muted)
    };
    ui.add(
        egui::Label::new(egui::RichText::new(hint_text).size(11.0).color(hint_color)).truncate(),
    );
}

/// Floating miniature page card that follows the pointer while reordering pages.
fn paint_page_drag_ghost(
    app: &PaperCraftApp,
    ctx: &egui::Context,
    src_idx: usize,
    drop_target: Option<usize>,
    t: &Tokens,
) {
    let Some(pos) = ctx.input(|i| i.pointer.interact_pos().or_else(|| i.pointer.latest_pos()))
    else {
        return;
    };
    if !pos.x.is_finite() || !pos.y.is_finite() {
        return;
    }
    let Some(page) = app.session.doc.with_resolved_page(src_idx, Clone::clone) else {
        return;
    };
    ctx.set_cursor_icon(egui::CursorIcon::Grabbing);

    let aspect = (page.height.max(1) as f32) / (page.width.max(1) as f32);
    let sheet_w = 88.0_f32;
    let sheet_h = if aspect.is_finite() {
        (sheet_w * aspect).clamp(54.0, 124.0)
    } else {
        117.0
    };
    let ghost_id = egui::Id::unique("papercraft_page_drag_ghost");
    let size_id = ghost_id.with("last_size");
    let est_size = ctx
        .data(|d| d.get_temp::<egui::Vec2>(size_id))
        .unwrap_or_else(|| egui::vec2(sheet_w + 16.0, sheet_h + 48.0));
    let screen_rect = crate::safe_viewport_rect(app, ctx);
    let clamped_pos = clamp_ghost_pos(
        pos + egui::vec2(14.0, 12.0),
        est_size,
        screen_rect.shrink(8.0),
    );

    // Paint directly on a non-interactive Tooltip layer instead of `egui::Area`
    // so there is no invisible 1-frame sizing pass when dragging starts.
    let layer_id = egui::LayerId::new(egui::Order::Tooltip, ghost_id);
    let max_rect =
        egui::Rect::from_min_size(clamped_pos, egui::vec2(sheet_w + 24.0, sheet_h + 80.0));
    let mut ghost_ui = egui::Ui::new(
        ctx.clone(),
        ghost_id,
        egui::UiBuilder::new()
            .layer_id(layer_id)
            .max_rect(max_rect)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    ghost_ui.set_clip_rect(screen_rect);
    ghost_ui.multiply_opacity(0.94);
    let frame_resp = SquircleFrame::new()
        .fill(t.field_bg)
        .stroke(egui::Stroke::new(1.5, t.accent))
        .corner_radius(13)
        .inner_margin(egui::Margin::same(6))
        .shadow(ctx.style_of(ctx.theme()).visuals.popup_shadow)
        .show(&mut ghost_ui, |ui| {
            ui.set_width(sheet_w);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                let (sheet_rect, _) =
                    ui.allocate_exact_size(egui::vec2(sheet_w, sheet_h), egui::Sense::empty());
                paint_page_sheet_contents(
                    app,
                    ui,
                    sheet_rect,
                    &page,
                    SheetPreviewOpts {
                        page_idx: src_idx,
                        border_color: t.accent.gamma_multiply(0.55),
                        stroke_cache_scope: "drag_ghost",
                    },
                );
                draw_drag_ghost_caption(ui, src_idx, drop_target, sheet_w, t);
            });
        });
    ctx.data_mut(|d| d.insert_temp(size_id, frame_resp.response.rect.size()));
}

fn page_tile_tooltip(app: &PaperCraftApp, page: &NotebookPage, page_idx: usize) -> String {
    let (preset, orient) = papercraft_doc::PageResolutionPreset::detect(page.width, page.height);
    let size_summary = format!(
        "{} · {} ({}×{})",
        preset.display_name(),
        orient.label(),
        page.width,
        page.height
    );
    if page.is_cover {
        return if app.view.pages_select_mode {
            "Select or deselect Cover (pinned to Page 1)".to_string()
        } else {
            format!(
                "Jump to Cover ({} • {size_summary})",
                app.session.doc.cover_display_label()
            )
        };
    }
    if app.view.pages_select_mode {
        if !app.session.is_read_only()
            && !app.view.pages_bookmarked_only
            && app.session.doc.page_count() > 1
        {
            format!(
                "Click to select or deselect Page {} — drag thumbnail to reorder",
                page_idx + 1
            )
        } else {
            format!("Select or deselect Page {}", page_idx + 1)
        }
    } else if let Some(backdrop) = page.pdf_backdrop {
        format!(
            "Jump to Page {} (PDF page {} · {size_summary})",
            page_idx + 1,
            backdrop.page_index + 1
        )
    } else {
        format!(
            "Jump to Page {} ({} • {} • {size_summary})",
            page_idx + 1,
            page.paper_template.label(),
            page.paper_color.label()
        )
    }
}

fn handle_page_tile_click(app: &mut PaperCraftApp, ui: &egui::Ui, page_idx: usize) {
    let shift_held = ui.input(|i| i.modifiers.shift);
    if app.view.pages_select_mode || shift_held {
        if !app.view.pages_select_mode {
            app.view.pages_select_mode = true;
        }
        if let Some(pos) = app
            .view
            .selected_page_indices
            .iter()
            .position(|&i| i == page_idx)
        {
            app.view.selected_page_indices.remove(pos);
        } else {
            app.view.selected_page_indices.push(page_idx);
        }
    } else {
        crate::canvas::commit_pending_text(app);
        let _ = app
            .session
            .execute("page.select", &json!({ "index": page_idx }));
        app.mesh_cache.clear();
        ui.ctx().request_repaint();
    }
}

struct TileVisualStyle {
    fill: Color32,
    border_color: Color32,
    stroke_w: f32,
    label_color: Color32,
    is_drag_source: bool,
}

struct TileVisualQuery {
    page_idx: usize,
    is_cover: bool,
    selected: bool,
    batch_selected: bool,
    modal_open: bool,
    drag_source: Option<usize>,
    prev_hovered: bool,
}

fn compute_tile_visual_style(ui: &egui::Ui, q: TileVisualQuery, t: &Tokens) -> TileVisualStyle {
    let anim_base_id = ui.make_persistent_id(("papercraft_page_tile_anim", q.page_idx));
    let select_t = crate::motion::hover_factor(ui.ctx(), anim_base_id.with("sel"), q.selected);
    let batch_t =
        crate::motion::hover_factor(ui.ctx(), anim_base_id.with("batch"), q.batch_selected);
    let hover_t = crate::motion::hover_factor(ui.ctx(), anim_base_id.with("hov"), q.prev_hovered);

    let is_drag_source = !q.modal_open && q.drag_source == Some(q.page_idx);
    let is_drop_target = !q.modal_open
        && !q.is_cover
        && q.drag_source.is_some_and(|src| src != q.page_idx)
        && q.prev_hovered;
    let src_t = crate::motion::hover_factor(ui.ctx(), anim_base_id.with("src"), is_drag_source);
    let drop_t = crate::motion::hover_factor(ui.ctx(), anim_base_id.with("drop"), is_drop_target);

    let rest_fill = crate::motion::lerp_color(t.field_bg, t.border.gamma_multiply(0.32), hover_t);
    let base_fill = crate::motion::lerp_color(rest_fill, t.accent_soft, select_t.max(batch_t));
    let src_fill = crate::motion::lerp_color(base_fill, t.toolbar_bg, src_t);
    let drop_fill = crate::motion::lerp_color(t.field_bg, t.accent_soft, 0.80);
    let fill = crate::motion::lerp_color(src_fill, drop_fill, drop_t);

    let rest_border =
        crate::motion::lerp_color(t.border, t.text_muted.gamma_multiply(0.6), hover_t);
    let base_border = crate::motion::lerp_color(rest_border, t.accent, select_t.max(batch_t));
    let src_border = crate::motion::lerp_color(base_border, t.accent.gamma_multiply(0.45), src_t);
    let border_color = crate::motion::lerp_color(src_border, t.accent, drop_t);
    let base_stroke_w = crate::motion::lerp_f32(1.0, 1.5, select_t);
    let batch_stroke_w = crate::motion::lerp_f32(base_stroke_w, 2.0, batch_t);
    let stroke_w = crate::motion::lerp_f32(batch_stroke_w, 2.0, drop_t);
    let label_color = crate::motion::lerp_color(t.text, t.accent, select_t);

    TileVisualStyle {
        fill,
        border_color,
        stroke_w,
        label_color,
        is_drag_source,
    }
}

struct TileInteractArgs<'a> {
    cursor: egui::CursorIcon,
    tooltip: Option<&'a str>,
    require_hold: bool,
    can_drag: bool,
    drag_active: bool,
}

fn finish_tile_interaction(
    ui: &egui::Ui,
    resp: Option<egui::Response>,
    args: TileInteractArgs<'_>,
) -> (
    crate::touch_drag::DragEvaluation,
    bool,
    bool,
    Option<egui::Response>,
) {
    let Some(r) = resp else {
        return (
            crate::touch_drag::DragEvaluation::default(),
            false,
            false,
            None,
        );
    };
    let holding = r.is_pointer_button_down_on();
    let r = r.on_hover_cursor(args.cursor);
    let r = if let Some(tip) = args.tooltip {
        r.on_hover_text(tip)
    } else {
        r
    };
    let drag_eval = crate::touch_drag::evaluate_drag(
        ui,
        &r,
        args.require_hold,
        args.can_drag,
        args.drag_active,
    );
    let clicked = r.clicked() && !drag_eval.suppress_click;
    (drag_eval, holding, clicked, Some(r))
}

fn execute_page_remove_with_view_sync(app: &mut PaperCraftApp, index: Option<usize>) -> bool {
    crate::canvas::commit_pending_text(app);
    let prev_dims = (app.session.doc.width, app.session.doc.height);
    let payload = match index {
        Some(idx) => json!({ "index": idx }),
        None => json!({}),
    };
    if app.session.execute("page.remove", &payload).is_ok() {
        if let Some(rm_idx) = index {
            app.view.selected_page_indices.retain(|&i| i != rm_idx);
            for sel_idx in &mut app.view.selected_page_indices {
                if *sel_idx > rm_idx {
                    *sel_idx = sel_idx.saturating_sub(1);
                }
            }
        }
        app.view.clear_selection();
        app.mesh_cache.clear();
        if (app.session.doc.width, app.session.doc.height) != prev_dims {
            app.view.fit_requested = true;
        }
        return true;
    }
    false
}

fn attach_page_tile_context_menu(
    app: &mut PaperCraftApp,
    resp: &egui::Response,
    page_idx: usize,
    suppress_long_touch: bool,
    t: &Tokens,
) {
    crate::touch_drag::context_menu(resp, suppress_long_touch)
        .width(196.0)
        .show(|ui| {
            let has_cover = app.session.doc.has_cover_page();
            if has_cover && page_idx == 0 {
                let can_edit = !app.session.is_read_only();
                if crate::library_folders::menu_item(
                    ui,
                    Icon::Notebook,
                    "Change Cover...",
                    can_edit,
                    false,
                    t,
                )
                .on_hover_text(if can_edit {
                    "Open Notebook Settings to change or remove the cover"
                } else {
                    "Disabled in Read-Only mode"
                })
                .clicked()
                {
                    modal::open(app, ActiveModal::NotebookSettings);
                    app.view.notebook_settings_step = 0;
                    ui.close();
                }
                let can_remove_cover = can_edit && app.session.doc.page_count() > 1;
                if crate::library_folders::menu_item(
                    ui,
                    Icon::Trash,
                    "Remove Cover",
                    can_remove_cover,
                    true,
                    t,
                )
                .on_hover_text(if !can_edit {
                    "Disabled in Read-Only mode"
                } else if can_remove_cover {
                    "Delete the Cover page from this notebook"
                } else {
                    "A notebook must keep at least one page"
                })
                .clicked()
                {
                    if execute_page_remove_with_view_sync(app, Some(0)) {
                        ui.ctx().request_repaint();
                    }
                    ui.close();
                }
            }
            let targets =
                if app.view.pages_select_mode && !app.view.selected_page_indices.is_empty() {
                    app.view.selected_page_indices.clone()
                } else {
                    vec![page_idx]
                };
            let tip = if targets.len() > 1 {
                format!("Open Export modal for {} selected pages", targets.len())
            } else if has_cover && page_idx == 0 {
                "Open Export modal for the Cover page".to_string()
            } else {
                format!("Open Export modal for Page {}", page_idx + 1)
            };
            if crate::library_folders::menu_item(ui, Icon::Export, "Export", true, false, t)
                .on_hover_text(tip)
                .clicked()
            {
                crate::export_modal::open_for_pages(app, targets);
                ui.close();
            }
        });
}

fn page_tile_hold_progress(
    ctx: &egui::Context,
    upper: Option<&egui::Response>,
    label: Option<&egui::Response>,
) -> Option<f32> {
    [upper, label].into_iter().flatten().find_map(|r| {
        match crate::touch_drag::visual_state(ctx, r.id) {
            crate::touch_drag::TouchHoldVisual::Holding { progress } => Some(progress),
            crate::touch_drag::TouchHoldVisual::Idle
            | crate::touch_drag::TouchHoldVisual::Dragging => None,
        }
    })
}

fn draw_page_tile(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    args: TileRenderArgs<'_>,
    interaction: &mut GridInteractionState,
    t: &Tokens,
) -> TileDrawResult {
    let page_idx = args.page_idx;
    let hover_mem_id = ui.make_persistent_id(("papercraft_page_tile_hovered", page_idx));
    let prev_hovered = ui
        .ctx()
        .data(|d| d.get_temp::<bool>(hover_mem_id))
        .unwrap_or(false);

    let batch_selected =
        app.view.pages_select_mode && app.view.selected_page_indices.contains(&page_idx);
    let modal_open = app.view.active_modal.is_some();
    let drag_source = app.view.pages_drag_source;
    let is_cover_tile = args.page.is_cover;
    let style = compute_tile_visual_style(
        ui,
        TileVisualQuery {
            page_idx,
            is_cover: is_cover_tile,
            selected: args.selected,
            batch_selected,
            modal_open,
            drag_source,
            prev_hovered,
        },
        t,
    );

    let read_only = app.session.is_read_only();
    let can_drag = !read_only
        && !is_cover_tile
        && app.view.pages_select_mode
        && !app.view.pages_bookmarked_only
        && args.total_pages > 1;
    let require_hold = crate::touch_drag::use_touch_hold_to_drag(ui, app);
    let sense = crate::touch_drag::item_sense(require_hold, can_drag);

    let mut upper_resp: Option<egui::Response> = None;
    let mut footer = TileFooterResult {
        sub_action_taken: false,
        bookmark_rect: egui::Rect::NOTHING,
        blueprint_badge_rect: egui::Rect::NOTHING,
        label_resp: None,
    };

    // Keep the outer Frame hover-only so it never steals clicks from footer buttons
    // (bookmark, move up/down); attach tile click/drag strictly to the sheet preview
    // and page label.
    let resp = SquircleFrame::new()
        .fill(style.fill)
        .stroke(egui::Stroke::new(style.stroke_w, style.border_color))
        .corner_radius(12)
        .inner_margin(egui::Margin::same(7))
        .stroke_pad(1)
        .show(ui, |ui| {
            if style.is_drag_source {
                ui.multiply_opacity(0.42);
            }
            ui.set_width(ui.available_width());
            let body = ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), 0.0),
                egui::Layout::top_down(egui::Align::Center),
                |ui| {
                    paint_page_tile_sheet(
                        app,
                        ui,
                        args.page,
                        page_idx,
                        style.border_color,
                        batch_selected,
                        t,
                    );
                },
            );
            upper_resp = Some(body.response.interact(sense));
            ui.add_space(4.0);
            footer = draw_page_tile_footer(
                app,
                ui,
                args.page,
                page_idx,
                args.total_pages,
                args.selected,
                args.has_blueprint_notes,
                sense,
                style.label_color,
                &mut interaction.pending_move,
                t,
            );
        })
        .response;

    let tile_rect = resp.rect;
    let pointer_on_tile = ui.rect_contains_pointer(tile_rect);
    if pointer_on_tile {
        interaction.hovered_tile = Some(page_idx);
    }
    if pointer_on_tile != prev_hovered {
        ui.ctx().request_repaint();
    }

    let hover_cursor = if drag_source.is_some() {
        egui::CursorIcon::Grabbing
    } else {
        egui::CursorIcon::PointingHand
    };
    let tip = (drag_source.is_none() && pointer_on_tile)
        .then(|| page_tile_tooltip(app, args.page, page_idx));
    let tile_can_drag = can_drag && !footer.sub_action_taken && !modal_open;
    let (upper_eval, upper_hold, upper_click, upper_done) = finish_tile_interaction(
        ui,
        upper_resp,
        TileInteractArgs {
            cursor: hover_cursor,
            tooltip: tip.as_deref(),
            require_hold,
            can_drag: tile_can_drag,
            drag_active: drag_source.is_some(),
        },
    );
    let (label_eval, label_hold, label_click, label_done) = finish_tile_interaction(
        ui,
        footer.label_resp,
        TileInteractArgs {
            cursor: hover_cursor,
            tooltip: tip.as_deref(),
            require_hold,
            can_drag: tile_can_drag,
            drag_active: drag_source.is_some(),
        },
    );

    if let Some(progress) =
        page_tile_hold_progress(ui.ctx(), upper_done.as_ref(), label_done.as_ref())
    {
        ui.painter().rect_stroke(
            tile_rect,
            8.0,
            egui::Stroke::new(crate::motion::lerp_f32(1.0, 2.2, progress), t.accent),
            egui::StrokeKind::Inside,
        );
    }

    let suppress_menu = upper_eval.suppress_long_touch_menu
        || label_eval.suppress_long_touch_menu
        || drag_source.is_some();
    if let Some(ref r) = upper_done {
        attach_page_tile_context_menu(app, r, page_idx, suppress_menu, t);
    }
    if let Some(ref r) = label_done {
        attach_page_tile_context_menu(app, r, page_idx, suppress_menu, t);
    }

    if !require_hold
        && can_drag
        && drag_source.is_none()
        && !modal_open
        && (upper_hold || label_hold)
        && ui.input(|i| i.pointer.button_down(egui::PointerButton::Primary))
    {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(50));
    }

    let drag_started = tile_can_drag && (upper_eval.drag_started || label_eval.drag_started);
    if drag_started {
        app.view.pages_drag_source = Some(page_idx);
        ui.ctx().request_repaint();
    }
    if can_drag
        && interaction.pointer_released
        && pointer_on_tile
        && !modal_open
        && let Some(src) = app.view.pages_drag_source
        && src != page_idx
    {
        interaction.pending_move = Some(PendingPageMove {
            from: src,
            to: page_idx,
        });
    }

    ui.ctx()
        .data_mut(|d| d.insert_temp(hover_mem_id, pointer_on_tile));
    if (upper_click || label_click) && !footer.sub_action_taken && drag_source.is_none() {
        handle_page_tile_click(app, ui, page_idx);
    }
    TileDrawResult {
        tile_rect,
        bookmark_rect: footer.bookmark_rect,
        blueprint_badge_rect: footer.blueprint_badge_rect,
    }
}

fn mini_icon_button(
    ui: &mut egui::Ui,
    icon: Icon,
    size: egui::Vec2,
    shrink: f32,
    tooltip: &str,
    t: &Tokens,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(
            rect,
            egui::CornerRadius::same(4),
            t.border.gamma_multiply(0.35),
        );
    }
    paint_icon(
        ui.painter(),
        rect.shrink(shrink),
        icon,
        if resp.hovered() {
            t.accent_icon_fg()
        } else {
            t.icon_fg_muted
        },
    );
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tooltip)
}

#[allow(clippy::too_many_arguments)]
fn draw_page_tile_footer(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    page: &NotebookPage,
    page_idx: usize,
    total_pages: usize,
    selected: bool,
    has_blueprint_notes: bool,
    tile_sense: egui::Sense,
    label_color: Color32,
    pending_move: &mut Option<PendingPageMove>,
    t: &Tokens,
) -> TileFooterResult {
    let mut sub_action_taken = false;
    let mut bookmark_rect = egui::Rect::NOTHING;
    let mut blueprint_badge_rect = egui::Rect::NOTHING;
    let mut label_resp = None;
    ui.horizontal(|ui| {
        ui.set_width(ui.available_width());
        let read_only = app.session.is_read_only();
        let has_cover = app.session.doc.has_cover_page();
        let min_move_idx = usize::from(has_cover);
        let has_move_arrows = !read_only
            && !page.is_cover
            && (selected || app.view.pages_select_mode)
            && !app.view.pages_bookmarked_only
            && total_pages > 1;
        let can_move_up = has_move_arrows && page_idx > min_move_idx;
        let can_move_down = has_move_arrows && page_idx + 1 < total_pages;
        let arrow_count = usize::from(can_move_up) + usize::from(can_move_down);
        let blueprint_reserve = if has_blueprint_notes { 18.0 } else { 0.0 };
        let right_reserve = match arrow_count {
            2 => 54.0,
            1 => 37.0,
            _ => 20.0,
        } + blueprint_reserve;
        let label_text = if page.is_cover {
            "Cover".to_string()
        } else {
            format!("Page {}", page_idx + 1)
        };
        let label_max_w = (ui.available_width() - right_reserve).max(28.0);
        ui.allocate_ui_with_layout(
            egui::vec2(label_max_w, 18.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                label_resp = Some(
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(label_text)
                                .size(12.0)
                                .color(label_color),
                        )
                        .truncate()
                        .sense(tile_sense),
                    ),
                );
            },
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let bm_sense = if read_only {
                egui::Sense::hover()
            } else {
                egui::Sense::click()
            };
            let (bm_rect, bm_resp) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), bm_sense);
            bookmark_rect = bm_rect;
            let bm_hov = crate::motion::hover_factor(
                ui.ctx(),
                bm_resp.id.with("hov"),
                !read_only && bm_resp.hovered(),
            );
            let bm_on =
                crate::motion::hover_factor(ui.ctx(), bm_resp.id.with("on"), page.bookmarked);
            let rest_bm_fill = crate::motion::lerp_color(
                Color32::TRANSPARENT,
                t.border.gamma_multiply(0.35),
                bm_hov,
            );
            let on_bm_fill = crate::motion::lerp_color(t.danger_bg, t.danger_border, 0.35);
            let bm_fill = crate::motion::lerp_color(rest_bm_fill, on_bm_fill, bm_on);
            if bm_fill.a() > 0 || bm_on > 0.01 {
                let bm_stroke = if bm_on > 0.01 {
                    egui::Stroke::new(1.0, t.danger_border.gamma_multiply(bm_on))
                } else {
                    egui::Stroke::NONE
                };
                ui.painter().rect(
                    bm_rect,
                    egui::CornerRadius::same(4),
                    bm_fill,
                    bm_stroke,
                    egui::StrokeKind::Inside,
                );
            }
            let off_bm_fg = crate::motion::lerp_color(
                t.text_muted
                    .gamma_multiply(if read_only { 0.45 } else { 0.75 }),
                t.text,
                bm_hov,
            );
            let bm_color = crate::motion::lerp_color(off_bm_fg, t.danger_fg, bm_on);
            paint_icon(ui.painter(), bm_rect.shrink(2.0), Icon::Bookmark, bm_color);
            let bm_resp = if read_only {
                bm_resp
            } else {
                bm_resp.on_hover_cursor(egui::CursorIcon::PointingHand)
            };
            if bm_resp
                .on_hover_text(if read_only {
                    "Bookmarks are locked in Read-Only mode"
                } else if page.bookmarked {
                    "Remove bookmark"
                } else {
                    "Bookmark this page"
                })
                .clicked()
                && !read_only
            {
                sub_action_taken = true;
                let _ = app
                    .session
                    .execute("page.setBookmark", &json!({ "index": page_idx }));
            }

            if has_blueprint_notes {
                let (bp_rect, bp_resp) =
                    ui.allocate_exact_size(egui::vec2(16.0, 18.0), egui::Sense::hover());
                blueprint_badge_rect = bp_rect;
                let icon_rect =
                    egui::Rect::from_center_size(bp_rect.center(), egui::vec2(14.0, 14.0));
                paint_icon(ui.painter(), icon_rect, Icon::Blueprint, t.blueprint_blue());
                bp_resp.on_hover_text(
                    "Contains notes outside page boundaries — switch to Blueprint mode to view",
                );
            }

            if has_move_arrows {
                if can_move_down
                    && mini_icon_button(
                        ui,
                        Icon::MoveDown,
                        egui::vec2(15.0, 18.0),
                        1.5,
                        "Move page later",
                        t,
                    )
                    .clicked()
                {
                    sub_action_taken = true;
                    *pending_move = Some(PendingPageMove {
                        from: page_idx,
                        to: page_idx + 1,
                    });
                }
                if can_move_up
                    && mini_icon_button(
                        ui,
                        Icon::MoveUp,
                        egui::vec2(15.0, 18.0),
                        1.5,
                        "Move page earlier",
                        t,
                    )
                    .clicked()
                {
                    sub_action_taken = true;
                    *pending_move = Some(PendingPageMove {
                        from: page_idx,
                        to: page_idx - 1,
                    });
                }
            }
        });
    });
    TileFooterResult {
        sub_action_taken,
        bookmark_rect,
        blueprint_badge_rect,
        label_resp,
    }
}

fn draw_batch_header_row(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    count: usize,
    visible_indices: &[usize],
    t: &Tokens,
) {
    let has_sel = count > 0;
    let all_visible_selected = !visible_indices.is_empty()
        && visible_indices
            .iter()
            .all(|idx| app.view.selected_page_indices.contains(idx));
    let header_avail = ui.available_width();
    if header_avail < 165.0 {
        ui.add(
            egui::Label::new(
                egui::RichText::new(format!("{count} selected"))
                    .size(13.0)
                    .strong()
                    .color(t.text),
            )
            .truncate(),
        );
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            if compact_icon_button(
                ui,
                Icon::Check,
                Some("All"),
                false,
                !visible_indices.is_empty() && !all_visible_selected,
                t,
            )
            .on_hover_text("Select all visible pages")
            .clicked()
            {
                app.view.selected_page_indices = visible_indices.to_vec();
            }
            if compact_icon_button(ui, Icon::Close, Some("Clear"), false, has_sel, t)
                .on_hover_text("Clear selected pages")
                .clicked()
            {
                app.view.selected_page_indices.clear();
            }
        });
    } else {
        ui.horizontal(|ui| {
            ui.set_height(28.0);
            let label_w = (ui.available_width() - 108.0).max(28.0);
            ui.allocate_ui_with_layout(
                egui::vec2(label_w, 28.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(format!("{count} selected"))
                                .size(13.0)
                                .strong()
                                .color(t.text),
                        )
                        .truncate(),
                    );
                },
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                if compact_icon_button(ui, Icon::Close, Some("Clear"), false, has_sel, t)
                    .on_hover_text("Clear selected pages")
                    .clicked()
                {
                    app.view.selected_page_indices.clear();
                }
                if compact_icon_button(
                    ui,
                    Icon::Check,
                    Some("All"),
                    false,
                    !visible_indices.is_empty() && !all_visible_selected,
                    t,
                )
                .on_hover_text("Select all visible pages")
                .clicked()
                {
                    app.view.selected_page_indices = visible_indices.to_vec();
                }
            });
        });
    }
}

fn draw_batch_action_row(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    selected: &[usize],
    t: &Tokens,
) -> [egui::Rect; 4] {
    let editable = !app.session.is_read_only();
    let has_sel = !selected.is_empty();
    let cover_selected = app.session.doc.has_cover_page() && selected.contains(&0);
    let can_dup = editable && has_sel && !cover_selected;
    let gap = 6.0_f32;
    let avail_w = ui.available_width();
    let btn_w = ((avail_w - gap * 3.0) / 4.0).max(24.0);
    let btn_size = egui::vec2(btn_w, 34.0);
    let mut rects = [egui::Rect::NOTHING; 4];

    ui.horizontal(|ui| {
        ui.set_height(34.0);
        ui.spacing_mut().item_spacing.x = gap;

        let dup_resp = sidebar_icon_tile_button(
            ui,
            Icon::Duplicate,
            ActionTone::Surface,
            can_dup,
            btn_size,
            t,
        )
        .on_hover_text(if !editable {
            "Disabled in Read-Only mode"
        } else if cover_selected {
            "Deselect Cover — the Cover page cannot be duplicated"
        } else {
            "Duplicate — duplicate all selected pages"
        });
        rects[0] = dup_resp.rect;
        let dup_id = dup_resp.id;
        if dup_resp.clicked() {
            crate::canvas::commit_pending_text(app);
            if app
                .session
                .execute("page.batchDuplicate", &json!({ "indices": selected }))
                .is_ok()
            {
                crate::motion::clear_reject_shake(ui.ctx(), dup_id);
                app.view.selected_page_indices.clear();
                app.mesh_cache.clear();
            } else {
                crate::motion::trigger_reject_shake(ui.ctx(), dup_id);
            }
        }

        let rot_resp = sidebar_icon_tile_button(
            ui,
            Icon::RotateCw,
            ActionTone::Surface,
            editable && has_sel,
            btn_size,
            t,
        )
        .on_hover_text(if editable {
            "Rotate 90° — rotate selected pages 90° clockwise"
        } else {
            "Disabled in Read-Only mode"
        });
        rects[1] = rot_resp.rect;
        if rot_resp.clicked() {
            crate::canvas::commit_pending_text(app);
            let _ = app.session.execute(
                "page.rotate",
                &json!({ "pages": selected, "quarter_turns": 1 }),
            );
            app.mesh_cache.clear();
            app.view.fit_requested = true;
        }

        let trn_resp = sidebar_icon_tile_button(
            ui,
            Icon::Transfer,
            ActionTone::Surface,
            editable && has_sel,
            btn_size,
            t,
        )
        .on_hover_text(if editable {
            "Transfer — move or copy selected pages to another or new notebook"
        } else {
            "Disabled in Read-Only mode"
        });
        rects[2] = trn_resp.rect;
        if trn_resp.clicked() {
            app.view.transfer_pages_list = selected.to_vec();
            app.view.transfer_merge_whole_notebook = None;
            modal::open(app, ActiveModal::TransferPages);
        }

        let exp_resp =
            sidebar_icon_tile_button(ui, Icon::Export, ActionTone::Surface, has_sel, btn_size, t)
                .on_hover_text("Export — open Export modal for the selected pages");
        rects[3] = exp_resp.rect;
        if exp_resp.clicked() {
            app.view.export_format = crate::FileDialogKind::Pdf;
            crate::export_modal::open_for_pages(app, selected.to_vec());
        }
    });

    rects
}

fn draw_batch_selection_footer(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    page_count: usize,
    visible_indices: &[usize],
    t: &Tokens,
) -> FooterLayout {
    egui::Popup::close_id(
        ui.ctx(),
        ui.make_persistent_id("papercraft_pages_add_quick_menu"),
    );
    let selected = app.view.selected_page_indices.clone();
    let count = selected.len();
    let has_sel = count > 0;
    let has_cover = app.session.doc.has_cover_page();
    let cover_selected = has_cover && selected.contains(&0);
    let leaves_only_cover = has_cover && !cover_selected && count >= page_count.saturating_sub(1);
    let can_delete = has_sel && count < page_count && !leaves_only_cover;
    let editable = !app.session.is_read_only();
    let mut out = FooterLayout::default();

    let footer_rect = ui
        .vertical(|ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 0.0;
            draw_card_hairline(ui, t);
            ui.add_space(8.0);

            draw_batch_header_row(app, ui, count, visible_indices, t);

            ui.add_space(4.0);
            let can_drag_reorder = editable && !app.view.pages_bookmarked_only && page_count > 1;
            let helper_text = match count {
                0 if can_drag_reorder => "Click to select, or drag to reorder.".to_string(),
                0 => "Click pages above to select them.".to_string(),
                1 => format!("1 of {page_count} pages ready for batch action."),
                n => format!("{n} of {page_count} pages ready for batch action."),
            };
            ui.horizontal(|ui| {
                ui.set_height(16.0);
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(helper_text)
                            .size(11.0)
                            .color(t.text_muted),
                    )
                    .truncate(),
                );
            });

            ui.add_space(8.0);
            let [dup_r, rot_r, trn_r, exp_r] = draw_batch_action_row(app, ui, &selected, t);
            out.batch_dup_rect = dup_r;
            out.batch_rotate_rect = rot_r;
            out.batch_transfer_rect = trn_r;
            out.batch_export_rect = exp_r;

            ui.add_space(6.0);
            let remove_label = match count {
                0 => "Remove Selected".to_string(),
                1 => "Remove 1 Page".to_string(),
                n => format!("Remove {n} Pages"),
            };
            let remove_tip = if !editable {
                "Disabled in Read-Only mode".to_string()
            } else if !has_sel {
                "Select one or more pages above to remove them".to_string()
            } else if leaves_only_cover {
                "At least one writing page must remain in the notebook".to_string()
            } else if !can_delete {
                "At least one page must remain in the notebook".to_string()
            } else {
                format!("Delete {count} selected page(s) from this notebook")
            };
            let rem_resp = sidebar_action_button(
                ui,
                Icon::Trash,
                &remove_label,
                ActionTone::DangerFilled,
                editable && can_delete,
                36.0,
                t,
            )
            .on_hover_text(remove_tip);
            out.remove_rect = rem_resp.rect;
            if rem_resp.clicked() {
                crate::canvas::commit_pending_text(app);
                let prev_dims = (app.session.doc.width, app.session.doc.height);
                if app
                    .session
                    .execute("page.batchRemove", &json!({ "indices": selected }))
                    .is_ok()
                {
                    app.view.selected_page_indices.clear();
                    app.view.clear_selection();
                    app.mesh_cache.clear();
                    if (app.session.doc.width, app.session.doc.height) != prev_dims {
                        app.view.fit_requested = true;
                    }
                }
            }
        })
        .response
        .rect;

    out.footer_rect = footer_rect;
    out
}

#[derive(Clone)]
struct CachedThumbStroke {
    color: Color32,
    width: f32,
    #[cfg(test)]
    is_highlighter: bool,
    pts: Vec<egui::Pos2>,
}

#[derive(Clone, PartialEq, Eq)]
struct ThumbCacheKey {
    notebook_idx: usize,
    page_idx: usize,
    width_bits: u32,
    height_bits: u32,
    page_width: u32,
    page_height: u32,
    stroke_count: usize,
    stroke_digest: u64,
    text_count: usize,
    shape_count: usize,
    theme: papercraft_doc::UiTheme,
    auto_contrast: bool,
    paper_color: papercraft_doc::PaperColor,
    font_generation: u64,
}

#[derive(Clone)]
struct ThumbTextItem {
    line: String,
    family: egui::FontFamily,
    font_size: f32,
    color: Color32,
    rel_pos: egui::Vec2,
    angle: f32,
}

#[derive(Clone)]
struct ThumbForegroundCache {
    key: ThumbCacheKey,
    stroke_sources: Vec<Arc<InkStroke>>,
    text_sources: Vec<Arc<papercraft_doc::TextItem>>,
    shape_sources: Vec<Arc<papercraft_doc::GeometricShape>>,
    stroke_image: Option<egui::ColorImage>,
    stroke_texture: Option<egui::TextureHandle>,
    texts: std::sync::Arc<Vec<ThumbTextItem>>,
}

fn arcs_match<T>(cached: &[Arc<T>], current: &[Arc<T>]) -> bool {
    cached.len() == current.len() && cached.iter().zip(current).all(|(a, b)| Arc::ptr_eq(a, b))
}

fn decimate_thumb_points(
    samples: &[papercraft_doc::StrokeSample],
    sx: f32,
    sy: f32,
) -> Vec<egui::Pos2> {
    let mut pts = Vec::with_capacity(samples.len().min(64));
    let mut last_kept: Option<egui::Pos2> = None;
    let last_idx = samples.len().saturating_sub(1);
    for (idx, sample) in samples.iter().enumerate() {
        let pt = sample.point();
        let x = (pt.x as f32) * sx;
        let y = (pt.y as f32) * sy;
        if !x.is_finite() || !y.is_finite() {
            continue;
        }
        let pos = egui::pos2(x, y);
        let keep = match last_kept {
            None => true,
            Some(_) if idx == last_idx => true,
            Some(prev) => prev.distance_sq(pos) >= 1.5625,
        };
        if keep {
            pts.push(pos);
            last_kept = Some(pos);
        }
    }
    pts
}

fn build_single_thumb_stroke(
    sx: f32,
    sy: f32,
    eff_paper: papercraft_doc::PaperColor,
    theme: papercraft_doc::UiTheme,
    eff_contrast: bool,
    stroke: &InkStroke,
) -> Option<CachedThumbStroke> {
    let pts = decimate_thumb_points(&stroke.smoothed_points, sx, sy);
    if pts.is_empty() {
        return None;
    }
    let is_highlighter = stroke.pen.kind == PenKind::Highlighter;
    let resolved_color =
        eff_paper.resolve_ink_color(theme, eff_contrast, stroke.pen.color, is_highlighter);
    let mut color = to_color32(resolved_color);
    if is_highlighter {
        let alpha = ((f32::from(color.a()) * 0.42).round() as u8).max(40);
        color = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha);
    }
    let width = (stroke.pen.size * sx).clamp(0.8, 3.2);
    Some(CachedThumbStroke {
        color,
        width,
        #[cfg(test)]
        is_highlighter,
        pts,
    })
}

#[cfg(test)]
fn build_thumbnail_strokes(
    sheet_size: egui::Vec2,
    page: &NotebookPage,
    theme: papercraft_doc::UiTheme,
    auto_contrast: bool,
) -> Vec<CachedThumbStroke> {
    if page.strokes.is_empty() {
        return Vec::new();
    }
    let sx = sheet_size.x / (page.width.max(1) as f32);
    let sy = sheet_size.y / (page.height.max(1) as f32);
    let (eff_contrast, eff_paper) = if page.pdf_backdrop.is_some() || page.is_cover {
        (false, papercraft_doc::PaperColor::PureWhite)
    } else {
        (auto_contrast, page.paper_color)
    };
    let mut out = Vec::with_capacity(page.strokes.len());
    for stroke in &page.strokes {
        if let Some(built) =
            build_single_thumb_stroke(sx, sy, eff_paper, theme, eff_contrast, stroke)
        {
            out.push(built);
        }
    }
    out
}

#[inline]
fn blend_premul_src_over(dst: Color32, src: Color32, cov: f32) -> Color32 {
    if cov <= 0.002 {
        return dst;
    }
    let src_a = f32::from(src.a()) * cov;
    let inv_sa = (255.0 - src_a) / 255.0;
    let r = (f32::from(src.r()) * cov + f32::from(dst.r()) * inv_sa)
        .round()
        .clamp(0.0, 255.0) as u8;
    let g = (f32::from(src.g()) * cov + f32::from(dst.g()) * inv_sa)
        .round()
        .clamp(0.0, 255.0) as u8;
    let b = (f32::from(src.b()) * cov + f32::from(dst.b()) * inv_sa)
        .round()
        .clamp(0.0, 255.0) as u8;
    let a = (src_a + f32::from(dst.a()) * inv_sa)
        .round()
        .clamp(0.0, 255.0) as u8;
    Color32::from_rgba_premultiplied(r, g, b, a)
}

#[inline]
fn segment_dist_sq(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let dx = bx - ax;
    let dy = by - ay;
    let len_sq = dx * dx + dy * dy;
    let t = if len_sq > 1e-6 {
        (((px - ax) * dx + (py - ay) * dy) / len_sq).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let qx = ax + t * dx - px;
    let qy = ay + t * dy - py;
    qx * qx + qy * qy
}

#[inline]
fn clipped_pixel_span(
    lo: f32,
    hi: f32,
    pad: f32,
    min_bound: isize,
    max_bound: isize,
) -> Option<(usize, usize)> {
    if !(lo.is_finite() && hi.is_finite() && pad.is_finite())
        || min_bound < 0
        || max_bound < min_bound
    {
        return None;
    }
    let (min_v, max_v) = if lo <= hi { (lo, hi) } else { (hi, lo) };
    let safe_pad = pad.max(0.0);
    let start = ((min_v - safe_pad).floor() as isize).max(min_bound);
    let end = ((max_v + safe_pad).ceil() as isize).min(max_bound);
    if end < start {
        return None;
    }
    Some((start as usize, end as usize))
}

fn rasterize_capsule_direct(
    pixels: &mut [Color32],
    tex_size: [usize; 2],
    a: egui::Pos2,
    b: egui::Pos2,
    radius: f32,
    color: Color32,
) {
    let [tex_w, tex_h] = tex_size;
    if tex_w == 0
        || tex_h == 0
        || !radius.is_finite()
        || radius < 0.0
        || !a.x.is_finite()
        || !a.y.is_finite()
        || !b.x.is_finite()
        || !b.y.is_finite()
    {
        return;
    }
    let pad = radius + 0.85;
    let Some((min_x, max_x)) = clipped_pixel_span(a.x, b.x, pad, 0, tex_w as isize - 1) else {
        return;
    };
    let Some((min_y, max_y)) = clipped_pixel_span(a.y, b.y, pad, 0, tex_h as isize - 1) else {
        return;
    };
    let outer_sq = pad * pad;
    for py in min_y..=max_y {
        let cy = py as f32 + 0.5;
        let row = py * tex_w;
        for px in min_x..=max_x {
            let cx = px as f32 + 0.5;
            let d_sq = segment_dist_sq(cx, cy, a.x, a.y, b.x, b.y);
            if d_sq >= outer_sq {
                continue;
            }
            let cov = (radius + 0.65 - d_sq.sqrt()).clamp(0.0, 1.0);
            if let Some(dst) = pixels.get_mut(row + px) {
                *dst = blend_premul_src_over(*dst, color, cov);
            }
        }
    }
}

fn rasterize_stroke_into_mask(
    pixels: &mut [Color32],
    tex_size: [usize; 2],
    scale: [f32; 2],
    stroke: &CachedThumbStroke,
    scratch: &mut Vec<f32>,
) {
    let [tex_w, tex_h] = tex_size;
    let [rx, ry] = scale;
    if tex_w == 0
        || tex_h == 0
        || !rx.is_finite()
        || !ry.is_finite()
        || rx <= 0.0
        || ry <= 0.0
        || !stroke.width.is_finite()
    {
        return;
    }
    let radius = (stroke.width * 0.5 * rx).max(0.75);
    let pad = radius + 0.85;
    let (mut min_xf, mut min_yf) = (f32::INFINITY, f32::INFINITY);
    let (mut max_xf, mut max_yf) = (f32::NEG_INFINITY, f32::NEG_INFINITY);
    for pt in &stroke.pts {
        let x = pt.x * rx;
        let y = pt.y * ry;
        if !x.is_finite() || !y.is_finite() {
            continue;
        }
        min_xf = min_xf.min(x);
        min_yf = min_yf.min(y);
        max_xf = max_xf.max(x);
        max_yf = max_yf.max(y);
    }
    let Some((min_x, max_x)) = clipped_pixel_span(min_xf, max_xf, pad, 0, tex_w as isize - 1)
    else {
        return;
    };
    let Some((min_y, max_y)) = clipped_pixel_span(min_yf, max_yf, pad, 0, tex_h as isize - 1)
    else {
        return;
    };
    let bw = max_x - min_x + 1;
    let bh = max_y - min_y + 1;
    let total = bw.saturating_mul(bh);
    scratch.clear();
    scratch.resize(total, 0.0);

    let outer_sq = pad * pad;
    let seg_count = stroke.pts.len().saturating_sub(1).max(1);
    for idx in 0..seg_count {
        let p0 = stroke.pts[idx];
        let p1 = stroke.pts.get(idx + 1).copied().unwrap_or(p0);
        let ax = p0.x * rx;
        let ay = p0.y * ry;
        let bx = p1.x * rx;
        let by = p1.y * ry;
        if !(ax.is_finite() && ay.is_finite() && bx.is_finite() && by.is_finite()) {
            continue;
        }
        let Some((sx0, sx1)) = clipped_pixel_span(ax, bx, pad, min_x as isize, max_x as isize)
        else {
            continue;
        };
        let Some((sy0, sy1)) = clipped_pixel_span(ay, by, pad, min_y as isize, max_y as isize)
        else {
            continue;
        };
        for py in sy0..=sy1 {
            let cy = py as f32 + 0.5;
            let row = (py - min_y) * bw;
            for px in sx0..=sx1 {
                let cx = px as f32 + 0.5;
                let d_sq = segment_dist_sq(cx, cy, ax, ay, bx, by);
                if d_sq < outer_sq
                    && let Some(cell) = scratch.get_mut(row + (px - min_x))
                {
                    let cov = (radius + 0.65 - d_sq.sqrt()).clamp(0.0, 1.0);
                    *cell = cell.max(cov);
                }
            }
        }
    }

    for ly in 0..bh {
        let py = min_y + ly;
        let dst_row = py * tex_w;
        let src_row = ly * bw;
        for lx in 0..bw {
            let cov = scratch[src_row + lx];
            if cov > 0.002 {
                let px = min_x + lx;
                if let Some(dst) = pixels.get_mut(dst_row + px) {
                    *dst = blend_premul_src_over(*dst, stroke.color, cov);
                }
            }
        }
    }
}

fn rasterize_single_thumb_stroke(
    image: &mut egui::ColorImage,
    sheet_size: egui::Vec2,
    stroke: &CachedThumbStroke,
    scratch: &mut Vec<f32>,
) {
    if stroke.pts.is_empty() {
        return;
    }
    let tex_size = image.size;
    let sx = (tex_size[0] as f32) / sheet_size.x.max(1.0);
    let sy = (tex_size[1] as f32) / sheet_size.y.max(1.0);
    if stroke.color.a() < 255 {
        rasterize_stroke_into_mask(&mut image.pixels, tex_size, [sx, sy], stroke, scratch);
        return;
    }
    let radius = (stroke.width * 0.5 * sx).max(0.75);
    let seg_count = stroke.pts.len().saturating_sub(1).max(1);
    for idx in 0..seg_count {
        let p0 = stroke.pts[idx];
        let p1 = stroke.pts.get(idx + 1).copied().unwrap_or(p0);
        let a = egui::pos2(p0.x * sx, p0.y * sy);
        let b = egui::pos2(p1.x * sx, p1.y * sy);
        rasterize_capsule_direct(&mut image.pixels, tex_size, a, b, radius, stroke.color);
    }
}

#[cfg(test)]
fn rasterize_thumbnail_strokes_image(
    sheet_size: egui::Vec2,
    strokes: &[CachedThumbStroke],
) -> egui::ColorImage {
    let tex_w = ((sheet_size.x * 2.0).round() as usize).clamp(16, 512);
    let tex_h = ((sheet_size.y * 2.0).round() as usize).clamp(16, 512);
    let mut image =
        egui::ColorImage::new([tex_w, tex_h], vec![Color32::TRANSPARENT; tex_w * tex_h]);
    let mut scratch = Vec::new();
    for pass_hl in [true, false] {
        for stroke in strokes {
            if stroke.is_highlighter == pass_hl {
                rasterize_single_thumb_stroke(&mut image, sheet_size, stroke, &mut scratch);
            }
        }
    }
    image
}

fn paint_thumb_texture_quad(
    p: &egui::Painter,
    sheet_rect: egui::Rect,
    tex_id: egui::TextureId,
    clip_radii: [f32; 4],
) {
    let inset = if clip_radii.iter().any(|&r| r > 0.25)
        && sheet_rect.width() > 4.0
        && sheet_rect.height() > 4.0
    {
        0.5
    } else {
        0.0
    };
    let target = sheet_rect.shrink(inset);
    let w = sheet_rect.width().max(1e-5);
    let h = sheet_rect.height().max(1e-5);
    let u0 = inset / w;
    let v0 = inset / h;
    let u1 = 1.0 - u0;
    let v1 = 1.0 - v0;
    let uvs = [
        egui::pos2(u0, v0),
        egui::pos2(u1, v0),
        egui::pos2(u1, v1),
        egui::pos2(u0, v1),
    ];
    paint_rounded_textured_quad(p, target, tex_id, uvs, clip_radii);
}

struct ThumbForegroundTarget<'a> {
    page: &'a NotebookPage,
    notebook_idx: usize,
    page_idx: usize,
    scope: &'static str,
    theme: papercraft_doc::UiTheme,
    auto_contrast: bool,
    defer_rebuild: bool,
    frame_counter: u64,
    clip_radii: [f32; 4],
}

fn try_append_thumb_stroke(
    entry: &mut ThumbForegroundCache,
    key: &ThumbCacheKey,
    sheet_rect: egui::Rect,
    page: &NotebookPage,
) -> bool {
    let prev_n = entry.stroke_sources.len();
    if page.strokes.len() != prev_n + 1
        || !page.shapes.is_empty()
        || !page.texts.is_empty()
        || entry.key.notebook_idx != key.notebook_idx
        || entry.key.page_idx != key.page_idx
        || entry.key.width_bits != key.width_bits
        || entry.key.height_bits != key.height_bits
        || entry.key.page_width != key.page_width
        || entry.key.page_height != key.page_height
        || entry.key.theme != key.theme
        || entry.key.auto_contrast != key.auto_contrast
        || entry.key.paper_color != key.paper_color
        || !arcs_match(&entry.stroke_sources, &page.strokes[..prev_n])
    {
        return false;
    }
    let Some(last) = page.strokes.last() else {
        return false;
    };
    if last.pen.kind == PenKind::Highlighter {
        return false;
    }
    let (Some(img), Some(tex)) = (entry.stroke_image.as_mut(), entry.stroke_texture.as_mut())
    else {
        return false;
    };
    let sx = sheet_rect.width() / (page.width.max(1) as f32);
    let sy = sheet_rect.height() / (page.height.max(1) as f32);
    if let Some(built) =
        build_single_thumb_stroke(sx, sy, key.paper_color, key.theme, key.auto_contrast, last)
    {
        let mut scratch = Vec::new();
        rasterize_single_thumb_stroke(img, sheet_rect.size(), &built, &mut scratch);
        tex.set(img.clone(), egui::TextureOptions::LINEAR);
    }
    entry.key = key.clone();
    entry.stroke_sources.push(Arc::clone(last));
    true
}

fn build_thumbnail_foreground_assets(
    sheet_size: egui::Vec2,
    page: &NotebookPage,
    theme: papercraft_doc::UiTheme,
    auto_contrast: bool,
    registered_fonts: &std::collections::HashSet<String>,
) -> (Option<egui::ColorImage>, Vec<ThumbTextItem>) {
    let tex_w = ((sheet_size.x * 2.0).round() as usize).clamp(16, 512);
    let tex_h = ((sheet_size.y * 2.0).round() as usize).clamp(16, 512);
    let mut image =
        egui::ColorImage::new([tex_w, tex_h], vec![Color32::TRANSPARENT; tex_w * tex_h]);

    let sx = sheet_size.x / (page.width.max(1) as f32);
    let sy = sheet_size.y / (page.height.max(1) as f32);
    let (eff_contrast, eff_paper) = if page.pdf_backdrop.is_some() || page.is_cover {
        (false, papercraft_doc::PaperColor::PureWhite)
    } else {
        (auto_contrast, page.paper_color)
    };
    let mut stroke_scratch = Vec::new();
    let mut text_items = Vec::new();
    let mut shaped_lines_emitted = 0_usize;

    for step in page.paint_steps() {
        match step {
            PagePaintStep::Images(_) => {}
            PagePaintStep::Highlighters(indices) | PagePaintStep::InkRun(indices) => {
                for idx in indices {
                    if let Some(stroke) = page.strokes.get(idx)
                        && let Some(built) = build_single_thumb_stroke(
                            sx,
                            sy,
                            eff_paper,
                            theme,
                            eff_contrast,
                            stroke,
                        )
                    {
                        rasterize_single_thumb_stroke(
                            &mut image,
                            sheet_size,
                            &built,
                            &mut stroke_scratch,
                        );
                    }
                }
            }
            PagePaintStep::Text(idx) => {
                if let Some(item) = page.texts.get(idx) {
                    append_thumbnail_single_text_asset(
                        &mut image,
                        &mut text_items,
                        &mut shaped_lines_emitted,
                        sheet_size,
                        page,
                        item,
                        theme,
                        auto_contrast,
                        registered_fonts,
                    );
                }
            }
            PagePaintStep::Shape(idx) | PagePaintStep::HighlighterShape(idx) => {
                if let Some(shape) = page.shapes.get(idx) {
                    rasterize_single_thumbnail_shape(
                        &mut image,
                        sheet_size,
                        page,
                        shape,
                        theme,
                        auto_contrast,
                    );
                }
            }
        }
    }

    let has_pixels = !page.strokes.is_empty() || !page.shapes.is_empty() || !page.texts.is_empty();
    (has_pixels.then_some(image), text_items)
}

fn paint_thumbnail_foreground_cached(
    ui: &egui::Ui,
    sheet_rect: egui::Rect,
    target: ThumbForegroundTarget<'_>,
) {
    let page = target.page;
    if page.strokes.is_empty() && page.texts.is_empty() && page.shapes.is_empty() {
        return;
    }
    let stroke_digest = page
        .strokes
        .iter()
        .fold(0u64, |acc, s| acc.rotate_left(7) ^ s.id.0);
    let key = ThumbCacheKey {
        notebook_idx: target.notebook_idx,
        page_idx: target.page_idx,
        width_bits: (sheet_rect.width() * 2.0).round().to_bits(),
        height_bits: (sheet_rect.height() * 2.0).round().to_bits(),
        page_width: page.width,
        page_height: page.height,
        stroke_count: page.strokes.len(),
        stroke_digest,
        text_count: page.texts.len(),
        shape_count: page.shapes.len(),
        theme: target.theme,
        auto_contrast: target.auto_contrast && page.pdf_backdrop.is_none() && !page.is_cover,
        paper_color: if page.pdf_backdrop.is_some() || page.is_cover {
            papercraft_doc::PaperColor::PureWhite
        } else {
            page.paper_color
        },
        font_generation: crate::system_fonts::font_generation_from_ctx(ui.ctx()),
    };
    let cache_id =
        ui.make_persistent_id(("papercraft_thumb_fg_cache", target.scope, target.page_idx));
    let mut entry = ui
        .ctx()
        .data(|d| d.get_temp::<ThumbForegroundCache>(cache_id));

    let exact_hit = entry.as_ref().is_some_and(|e| {
        e.key == key
            && arcs_match(&e.stroke_sources, &page.strokes)
            && arcs_match(&e.text_sources, &page.texts)
            && arcs_match(&e.shape_sources, &page.shapes)
    });

    if !exact_hit {
        const MAX_THUMB_FG_BUILDS_PER_FRAME: usize =
            if cfg!(target_arch = "wasm32") { 2 } else { 6 };
        if target.defer_rebuild {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(150));
        } else {
            let appended = entry
                .as_mut()
                .is_some_and(|e| try_append_thumb_stroke(e, &key, sheet_rect, page));
            let within_budget = if appended {
                true
            } else {
                let budget_id = egui::Id::unique("papercraft_thumb_fg_frame_budget");
                ui.ctx().data_mut(|d| {
                    let (frame_id, count) = d
                        .get_temp::<(u64, usize)>(budget_id)
                        .unwrap_or((target.frame_counter, 0));
                    let cur = if frame_id == target.frame_counter {
                        count
                    } else {
                        0
                    };
                    if cur < MAX_THUMB_FG_BUILDS_PER_FRAME {
                        d.insert_temp(budget_id, (target.frame_counter, cur + 1));
                        true
                    } else {
                        false
                    }
                })
            };
            if !appended && !within_budget {
                ui.ctx().request_repaint();
            } else if !appended {
                let registered_fonts = crate::system_fonts::registered_families_from_ctx(ui.ctx());
                let (maybe_img, built_texts) = build_thumbnail_foreground_assets(
                    sheet_rect.size(),
                    page,
                    target.theme,
                    target.auto_contrast,
                    &registered_fonts,
                );
                let (stroke_image, stroke_texture) = if let Some(img) = maybe_img {
                    let tex = ui.ctx().load_texture(
                        format!(
                            "thumb_fg_{}_{}_{}",
                            target.scope, target.notebook_idx, target.page_idx
                        ),
                        img.clone(),
                        egui::TextureOptions::LINEAR,
                    );
                    (Some(img), Some(tex))
                } else {
                    (None, None)
                };
                entry = Some(ThumbForegroundCache {
                    key,
                    stroke_sources: page.strokes.clone(),
                    text_sources: page.texts.clone(),
                    shape_sources: page.shapes.clone(),
                    stroke_image,
                    stroke_texture,
                    texts: std::sync::Arc::new(built_texts),
                });
            }
            if let Some(updated) = &entry {
                ui.ctx()
                    .data_mut(|d| d.insert_temp(cache_id, updated.clone()));
            }
        }
    }

    let Some(entry) = entry else {
        return;
    };
    let clipped = ui.painter().with_clip_rect(sheet_rect);
    if let Some(tex) = &entry.stroke_texture {
        paint_thumb_texture_quad(&clipped, sheet_rect, tex.id(), target.clip_radii);
    }
    if !entry.texts.is_empty() {
        let ppp = clipped.pixels_per_point();
        for txt in entry.texts.iter() {
            // Re-resolve galleys via egui's cache on paint so font-atlas clears or DPI
            // changes can never leave stale UV coordinates inside thumbnail previews.
            let layout_scale = crate::canvas::text_layout_safe_scale(&txt.line, txt.font_size, ppp);
            let safe_font_size = (txt.font_size * layout_scale).max(1.0);
            let galley = clipped.layout_no_wrap(
                txt.line.clone(),
                egui::FontId::new(safe_font_size, txt.family.clone()),
                txt.color,
            );
            let galley = if layout_scale < 1.0 - 1e-5 {
                crate::canvas::transform_galley_for_subpixel_zoom(
                    &galley,
                    1.0 / layout_scale,
                    egui::Vec2::ZERO,
                )
            } else {
                galley
            };
            let pos = sheet_rect.min + txt.rel_pos;
            clipped.add(egui::Shape::Text(
                egui::epaint::TextShape::new(pos, galley, txt.color).with_angle(txt.angle),
            ));
        }
    }
}

#[cfg(target_arch = "wasm32")]
const PDF_THUMB_MAX_DIM: u32 = 160;
#[cfg(not(target_arch = "wasm32"))]
const PDF_THUMB_MAX_DIM: u32 = 240;

/// Options controlling how a coverless notebook's first page preview is rendered.
pub(crate) struct FirstPagePreviewOpts {
    pub notebook_idx: usize,
    pub scope: &'static str,
    pub border_color: Color32,
    pub frame_counter: u64,
    pub paint_stack: bool,
    pub show_foreground: bool,
}

/// Returns `true` when a notebook has no cover (`NoCover`, no custom cover image, and no Cover page)
/// and should preview its first sheet instead of a dashed cover placeholder.
#[must_use]
pub(crate) fn should_preview_first_sheet(doc: &papercraft_doc::Document) -> bool {
    doc.cover == papercraft_doc::NotebookCover::NoCover
        && doc.custom_cover.is_none()
        && !doc.has_cover_page()
}

/// Paints the base of a coverless notebook's first sheet (optional page stack, paper color/template,
/// PDF or custom image backdrop, and outer border) and returns the inner front-sheet rectangle.
pub(crate) fn paint_first_page_sheet_base(
    ctx: &egui::Context,
    painter: &egui::Painter,
    cover_rect: egui::Rect,
    doc: &papercraft_doc::Document,
    prefs: &papercraft_doc::UserStudioConfig,
    border_color: Color32,
    paint_stack: bool,
) -> egui::Rect {
    if !cover_rect.is_positive() {
        return cover_rect;
    }
    let show_stack = paint_stack && doc.page_count() > 1 && cover_rect.width() >= 18.0;
    let sheet_rect = if show_stack {
        let face = crate::cover_art::cover_face_rect(cover_rect);
        let stack_rect = egui::Rect::from_min_max(
            egui::pos2(face.left() + face.width() * 0.2, cover_rect.top() + 2.0),
            egui::pos2(cover_rect.right(), cover_rect.bottom() - 2.0),
        );
        let stack_fill = match prefs.theme {
            papercraft_doc::UiTheme::Dark => Color32::from_rgb(0xE2, 0xE6, 0xEE),
            papercraft_doc::UiTheme::Light => Color32::from_rgb(0xF1, 0xF5, 0xF9),
        };
        let stack_inner = stack_rect.shrink(0.5);
        if stack_inner.is_positive() {
            paint_rounded_rect_filled(painter, stack_inner, [2.5; 4], stack_fill);
        }
        paint_rounded_rect_border(
            painter,
            stack_rect,
            [3.0; 4],
            egui::Stroke::new(1.0, border_color.gamma_multiply(0.85)),
        );
        face
    } else {
        cover_rect
    };
    let radius = if sheet_rect.width() <= 24.0 {
        2.0
    } else {
        PAGE_PREVIEW_CORNER_RADIUS
    };
    let content_rect = if sheet_rect.width() > 4.0 && sheet_rect.height() > 4.0 {
        sheet_rect.shrink(0.5)
    } else {
        sheet_rect
    };
    let inner_r = (radius - 0.5).max(0.0);
    let inner_radii = [inner_r; 4];
    let _ = doc.with_resolved_page(0, |page| {
        let (auto_contrast, eff_paper_color) = crate::effective_page_ink_context(page, prefs);
        let paper_colors = eff_paper_color.resolved_colors(prefs.theme, auto_contrast);
        let has_backdrop = page.pdf_backdrop.is_some() || page.custom_image_backdrop.is_some();
        let bg = crate::theme::to_color32(paper_colors.background);
        if sheet_rect.width() <= 24.0 || has_backdrop {
            painter.rect_filled(content_rect, inner_r.floor(), bg);
            if has_backdrop {
                crate::pdf_view::paint_page_pdf_backdrop_rounded(
                    ctx,
                    painter,
                    content_rect,
                    doc,
                    page,
                    PDF_THUMB_MAX_DIM,
                    inner_radii,
                );
            }
        } else {
            paint_paper_preview_colors(
                painter,
                sheet_rect,
                page.paper_template,
                paper_colors,
                Color32::TRANSPARENT,
            );
        }
    });
    paint_rounded_rect_border(
        painter,
        sheet_rect,
        [radius; 4],
        egui::Stroke::new(1.0, border_color),
    );
    sheet_rect
}

/// Paints a coverless notebook's first page (paper, PDF/image backdrop, images, and cached ink/text/shapes).
pub(crate) fn paint_notebook_first_page_preview(
    ui: &mut egui::Ui,
    cover_rect: egui::Rect,
    doc: &papercraft_doc::Document,
    prefs: &papercraft_doc::UserStudioConfig,
    opts: FirstPagePreviewOpts,
) -> egui::Rect {
    let sheet_rect = paint_first_page_sheet_base(
        ui.ctx(),
        ui.painter(),
        cover_rect,
        doc,
        prefs,
        opts.border_color,
        opts.paint_stack,
    );
    if !opts.show_foreground || !sheet_rect.is_positive() {
        return sheet_rect;
    }
    let radius = if sheet_rect.width() <= 24.0 {
        2.0
    } else {
        PAGE_PREVIEW_CORNER_RADIUS
    };
    let content_rect = if sheet_rect.width() > 4.0 && sheet_rect.height() > 4.0 {
        sheet_rect.shrink(0.5)
    } else {
        sheet_rect
    };
    let inner_radii = [(radius - 0.5).max(0.0); 4];
    let _ = doc.with_resolved_page(0, |page| {
        if !page.has_annotations() {
            return;
        }
        let (auto_contrast, _) = crate::effective_page_ink_context(page, prefs);
        paint_thumbnail_images_rounded(ui, content_rect, page, inner_radii);
        paint_thumbnail_foreground_cached(
            ui,
            sheet_rect,
            ThumbForegroundTarget {
                page,
                notebook_idx: opts.notebook_idx,
                page_idx: 0,
                scope: opts.scope,
                theme: prefs.theme,
                auto_contrast,
                defer_rebuild: false,
                frame_counter: opts.frame_counter,
                clip_radii: inner_radii,
            },
        );
    });
    paint_rounded_rect_border(
        ui.painter(),
        sheet_rect,
        [radius; 4],
        egui::Stroke::new(1.0, opts.border_color),
    );
    sheet_rect
}

/// Paints annotations drawn on Page 1 (Cover) over a Library card's front cover face.
pub(crate) fn paint_cover_page_annotations(
    ui: &mut egui::Ui,
    face_rect: egui::Rect,
    doc: &papercraft_doc::Document,
    notebook_idx: usize,
    scope: &'static str,
    frame_counter: u64,
) {
    if !doc.has_cover_page() || !face_rect.is_positive() {
        return;
    }
    let r = (face_rect.width().min(face_rect.height()) * 0.085)
        .clamp(1.0, 12.0)
        .round();
    let cover_radii = [0.0, r, r, 0.0];
    let _ = doc.with_resolved_page(0, |page| {
        if !page.has_annotations() {
            return;
        }
        paint_thumbnail_images_rounded(ui, face_rect, page, cover_radii);
        paint_thumbnail_foreground_cached(
            ui,
            face_rect,
            ThumbForegroundTarget {
                page,
                notebook_idx,
                page_idx: 0,
                scope,
                theme: papercraft_doc::UiTheme::Light,
                auto_contrast: false,
                defer_rebuild: false,
                frame_counter,
                clip_radii: cover_radii,
            },
        );
    });
}

fn paint_thumbnail_images_rounded(
    ui: &egui::Ui,
    sheet_rect: egui::Rect,
    page: &NotebookPage,
    clip_radii: [f32; 4],
) {
    if page.images.is_empty() {
        return;
    }
    let sx = sheet_rect.width() / page.width.max(1) as f32;
    let sy = sheet_rect.height() / page.height.max(1) as f32;
    let clip = RoundedClipRect {
        rect: sheet_rect,
        radii: clip_radii,
    };
    let mut order: Vec<usize> = (0..page.images.len()).collect();
    order.sort_by_key(|&idx| {
        element_layer_rank(LayerElementKind::Image, page.images[idx].z_order, idx)
    });
    for idx in order {
        let Some(image) = page.images.get(idx) else {
            continue;
        };
        let clean = image.sanitized();
        let Some(handle) =
            crate::canvas::cached_page_image_texture(ui.ctx(), "papercraft_thumb_img", image)
        else {
            continue;
        };
        let corners_page = clean.corners();
        let to_thumb = |pt: papercraft_geom::Point| {
            egui::pos2(
                sheet_rect.left() + pt.x as f32 * sx,
                sheet_rect.top() + pt.y as f32 * sy,
            )
        };
        let corners = [
            to_thumb(corners_page[0]),
            to_thumb(corners_page[1]),
            to_thumb(corners_page[2]),
            to_thumb(corners_page[3]),
        ];
        paint_clipped_textured_quad(ui.painter(), &clip, handle.id(), corners);
    }
}

fn rasterize_thumb_micro_line(
    pixels: &mut [Color32],
    tex_size: [usize; 2],
    origin: [f32; 2],
    line_text: &str,
    char_adv_px: f32,
    bar_h_px: f32,
    color: Color32,
) {
    let [tex_w, tex_h] = tex_size;
    if tex_w == 0
        || tex_h == 0
        || !origin[0].is_finite()
        || !origin[1].is_finite()
        || !char_adv_px.is_finite()
        || char_adv_px <= 0.0
        || !bar_h_px.is_finite()
    {
        return;
    }
    let Some((y0, y1)) = clipped_pixel_span(
        origin[1],
        origin[1] + bar_h_px.max(0.0),
        0.0,
        0,
        tex_h as isize - 1,
    ) else {
        return;
    };
    let mut cursor_x = origin[0];
    let space_w = (char_adv_px * 0.7).max(0.8);
    let soft_c = Color32::from_rgba_unmultiplied(
        color.r(),
        color.g(),
        color.b(),
        ((f32::from(color.a()) * 0.72).round() as u8).max(40),
    );
    for word in line_text.split_whitespace() {
        let w = (word.chars().count() as f32) * char_adv_px;
        if let Some((x0, x1)) =
            clipped_pixel_span(cursor_x, cursor_x + w, 0.0, 0, tex_w as isize - 1)
        {
            for py in y0..=y1 {
                let row = py * tex_w;
                for px in x0..=x1 {
                    if let Some(dst) = pixels.get_mut(row + px) {
                        *dst = blend_premul_src_over(*dst, soft_c, 1.0);
                    }
                }
            }
        }
        cursor_x += w + space_w;
        if cursor_x >= tex_w as f32 {
            break;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn rasterize_thumb_sticky_note_card(
    pixels: &mut [Color32],
    dims: [usize; 2],
    sx_img: f32,
    sy_img: f32,
    item: &papercraft_doc::TextItem,
    card_w: f32,
    card_h: f32,
    style: &papercraft_doc::StickyNoteStyle,
) {
    let [tex_w, tex_h] = dims;
    if tex_w == 0 || tex_h == 0 || card_w <= 0.0 || card_h <= 0.0 {
        return;
    }
    let clean = style.sanitized();
    let fill = to_color32(clean.color);
    let border = to_color32(clean.border_color());
    let (sin, cos) = item.angle_degrees.to_radians().sin_cos();
    let ox = item.x as f32;
    let oy = item.y as f32;
    let sin = sin as f32;
    let cos = cos as f32;
    let corners = [
        (ox, oy),
        (ox + card_w * cos, oy + card_w * sin),
        (
            ox + card_w * cos - card_h * sin,
            oy + card_w * sin + card_h * cos,
        ),
        (ox - card_h * sin, oy + card_h * cos),
    ];
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for (px, py) in corners {
        let sx = px * sx_img;
        let sy = py * sy_img;
        min_x = min_x.min(sx);
        min_y = min_y.min(sy);
        max_x = max_x.max(sx);
        max_y = max_y.max(sy);
    }
    let x0 = (min_x.floor() as i32).max(0);
    let y0 = (min_y.floor() as i32).max(0);
    let x1 = (max_x.ceil() as i32).min(tex_w as i32 - 1);
    let y1 = (max_y.ceil() as i32).min(tex_h as i32 - 1);
    let fold = if clean.folded_corner {
        papercraft_doc::StickyNoteStyle::corner_fold_size(card_w, card_h)
    } else {
        0.0
    };
    let flap = to_color32(clean.fold_flap_color());
    let inv_sx = 1.0 / sx_img.max(1e-5);
    let inv_sy = 1.0 / sy_img.max(1e-5);

    for py in y0..=y1 {
        let wy = (py as f32 + 0.5) * inv_sy - oy;
        for px in x0..=x1 {
            let wx = (px as f32 + 0.5) * inv_sx - ox;
            let lx = wx * cos + wy * sin;
            let ly = -wx * sin + wy * cos;
            if lx < 0.0 || ly < 0.0 || lx > card_w || ly > card_h {
                continue;
            }
            if fold > 0.5 && (lx - (card_w - fold)) + (ly - (card_h - fold)) > fold {
                continue;
            }
            let on_edge = lx < inv_sx * 1.1
                || ly < inv_sy * 1.1
                || card_w - lx < inv_sx * 1.1
                || card_h - ly < inv_sy * 1.1;
            let sample = if fold > 0.5 && lx >= card_w - fold && ly >= card_h - fold {
                flap
            } else if on_edge {
                border
            } else {
                fill
            };
            let idx = (py as usize) * tex_w + (px as usize);
            if let Some(dst) = pixels.get_mut(idx) {
                let sa = f32::from(sample.a()) / 255.0;
                let da = f32::from(dst.a()) / 255.0;
                let out_a = sa + da * (1.0 - sa);
                if out_a > 1e-4 {
                    let blend = |s: u8, d: u8| -> u8 {
                        ((f32::from(s) * sa + f32::from(d) * da * (1.0 - sa)) / out_a)
                            .round()
                            .clamp(0.0, 255.0) as u8
                    };
                    *dst = Color32::from_rgba_unmultiplied(
                        blend(sample.r(), dst.r()),
                        blend(sample.g(), dst.g()),
                        blend(sample.b(), dst.b()),
                        (out_a * 255.0).round().clamp(0.0, 255.0) as u8,
                    );
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn append_thumbnail_single_text_asset(
    image: &mut egui::ColorImage,
    out: &mut Vec<ThumbTextItem>,
    shaped_lines_emitted: &mut usize,
    sheet_size: egui::Vec2,
    page: &NotebookPage,
    item: &papercraft_doc::TextItem,
    theme: papercraft_doc::UiTheme,
    auto_contrast: bool,
    registered_fonts: &std::collections::HashSet<String>,
) {
    let [tex_w, tex_h] = image.size;
    let sx = sheet_size.x / page.width.max(1) as f32;
    let sy = sheet_size.y / page.height.max(1) as f32;
    let scale = sx.min(sy);
    let sx_img = (tex_w as f32) / page.width.max(1) as f32;
    let sy_img = (tex_h as f32) / page.height.max(1) as f32;
    let item = item.sanitized();
    let (eff_contrast, eff_paper) =
        if item.is_sticky_note() || page.pdf_backdrop.is_some() || page.is_cover {
            (false, papercraft_doc::PaperColor::PureWhite)
        } else {
            (auto_contrast, page.paper_color)
        };
    let color = to_color32(eff_paper.resolve_ink_color(theme, eff_contrast, item.color, false));
    let max_thumb_font = sheet_size
        .x
        .max(sheet_size.y)
        .clamp(7.0, papercraft_doc::MAX_TEXT_SIZE);
    let raw_font_size = (item.size * scale).clamp(1.0, max_thumb_font);
    let max_w = item.effective_max_width(page.width);
    let lines = papercraft_doc::wrap_text_lines(&item.text, max_w, |ch| {
        let base = if item.font == papercraft_doc::TextFont::Monospace {
            item.size * 0.62
        } else if ch == ' ' {
            item.size * 0.28
        } else {
            item.size * 0.54
        };
        (base + item.letter_spacing).max(1.0)
    });
    let mut pad = 0.0_f32;
    if let Some(ref sticky) = item.sticky_note {
        let content_h = (lines.len().max(1) as f32) * item.size * item.line_spacing;
        let (card_w, card_h, sticky_pad) = item.sticky_note_box_metrics(page.width, content_h);
        pad = sticky_pad;
        rasterize_thumb_sticky_note_card(
            &mut image.pixels,
            [tex_w, tex_h],
            sx_img,
            sy_img,
            &item,
            card_w,
            card_h,
            sticky,
        );
        if item.text.trim().is_empty() {
            return;
        }
    }
    let angle = item.angle_degrees.to_radians() as f32;
    let rot = egui::emath::Rot2::from_angle(angle);
    let pad_page = rot * egui::vec2(pad, pad);
    if raw_font_size < 2.9 || *shaped_lines_emitted >= 24 {
        let char_adv = ((item.size * 0.52) * sx_img).clamp(0.9, 6.0);
        let line_h_img = (item.size * sy_img * item.line_spacing).max(2.0);
        let bar_h = (item.size * sy_img * 0.68).clamp(1.2, 4.5);
        let base_x = (item.x as f32 + pad_page.x) * sx_img;
        let base_y = (item.y as f32 + pad_page.y) * sy_img;
        for (line_idx, line) in lines.iter().enumerate() {
            let ly = base_y + line_h_img * (line_idx as f32);
            if ly > tex_h as f32 {
                break;
            }
            rasterize_thumb_micro_line(
                &mut image.pixels,
                [tex_w, tex_h],
                [base_x, ly],
                line,
                char_adv,
                bar_h,
                color,
            );
        }
        return;
    }
    let font_size = raw_font_size.clamp(3.0, max_thumb_font);
    let rel_pos = egui::vec2(
        (item.x as f32 + pad_page.x) * sx,
        (item.y as f32 + pad_page.y) * sy,
    );
    let family = if let Some(ref fam) = item.font_family
        && registered_fonts.contains(&fam.to_ascii_lowercase())
    {
        egui::FontFamily::Name(crate::system_fonts::sys_font_family_key(fam, false, false).into())
    } else {
        match item.font {
            papercraft_doc::TextFont::Sans => egui::FontFamily::Proportional,
            papercraft_doc::TextFont::Monospace => egui::FontFamily::Monospace,
        }
    };
    for (line_idx, line) in lines.into_iter().enumerate() {
        if *shaped_lines_emitted >= 24 {
            break;
        }
        let line_offset = rot * egui::vec2(0.0, font_size * item.line_spacing * line_idx as f32);
        out.push(ThumbTextItem {
            line,
            family: family.clone(),
            font_size,
            color,
            rel_pos: rel_pos + line_offset,
            angle,
        });
        *shaped_lines_emitted += 1;
    }
}

fn decimate_thumb_img_points(
    points: &[papercraft_geom::Point],
    sx: f32,
    sy: f32,
) -> Vec<egui::Pos2> {
    let mut out = Vec::with_capacity(points.len().min(64));
    let mut last: Option<egui::Pos2> = None;
    let last_idx = points.len().saturating_sub(1);
    for (idx, pt) in points.iter().enumerate() {
        let x = (pt.x as f32) * sx;
        let y = (pt.y as f32) * sy;
        if !x.is_finite() || !y.is_finite() {
            continue;
        }
        let pos = egui::pos2(x, y);
        let keep = match last {
            None => true,
            Some(_) if idx == last_idx => true,
            Some(prev) => prev.distance_sq(pos) >= 1.5625,
        };
        if keep {
            out.push(pos);
            last = Some(pos);
        }
    }
    out
}

fn rasterize_polygon_fill(
    pixels: &mut [Color32],
    tex_size: [usize; 2],
    pts: &[egui::Pos2],
    fill: Color32,
) {
    let [tex_w, tex_h] = tex_size;
    if tex_w == 0 || tex_h == 0 || pts.len() < 3 || fill.a() == 0 {
        return;
    }
    let (mut min_yf, mut max_yf) = (f32::INFINITY, f32::NEG_INFINITY);
    for p in pts {
        if !p.x.is_finite() || !p.y.is_finite() {
            return;
        }
        min_yf = min_yf.min(p.y);
        max_yf = max_yf.max(p.y);
    }
    let Some((y0, y1)) = clipped_pixel_span(min_yf, max_yf, 0.0, 0, tex_h as isize - 1) else {
        return;
    };
    let mut xs: Vec<f32> = Vec::with_capacity(16);
    for py in y0..=y1 {
        let cy = py as f32 + 0.5;
        xs.clear();
        for i in 0..pts.len() {
            let a = pts[i];
            let b = pts[(i + 1) % pts.len()];
            if (a.y <= cy && b.y > cy) || (b.y <= cy && a.y > cy) {
                let t = (cy - a.y) / (b.y - a.y);
                if t.is_finite() {
                    let x = a.x + t * (b.x - a.x);
                    if x.is_finite() {
                        xs.push(x);
                    }
                }
            }
        }
        xs.sort_unstable_by(f32::total_cmp);
        let row = py * tex_w;
        for &[x0, x1] in xs.as_chunks::<2>().0 {
            let left = x0.min(x1);
            let right = x0.max(x1);
            let Some((px0, px1)) = clipped_pixel_span(left, right, 0.0, 0, tex_w as isize - 1)
            else {
                continue;
            };
            for px in px0..=px1 {
                let cov_l = ((px as f32 + 1.0) - left).clamp(0.0, 1.0);
                let cov_r = (right - (px as f32)).clamp(0.0, 1.0);
                let cov = cov_l.min(cov_r);
                if cov > 0.002
                    && let Some(dst) = pixels.get_mut(row + px)
                {
                    *dst = blend_premul_src_over(*dst, fill, cov);
                }
            }
        }
    }
}

fn rasterize_thumb_polyline(
    pixels: &mut [Color32],
    tex_size: [usize; 2],
    pts: &[egui::Pos2],
    closed: bool,
    radius: f32,
    color: Color32,
    line_style: papercraft_doc::ShapeLineStyle,
) {
    if pts.len() < 2 {
        return;
    }
    let seg_pairs = if closed { pts.len() } else { pts.len() - 1 };
    let Some((dash_raw, gap_raw)) = line_style.dash_pattern((radius * 2.0).max(1.0)) else {
        for i in 0..seg_pairs {
            let a = pts[i];
            let b = pts[(i + 1) % pts.len()];
            rasterize_capsule_direct(pixels, tex_size, a, b, radius, color);
        }
        return;
    };
    let dash = f64::from(dash_raw.max(2.0));
    let gap = f64::from(gap_raw.max(2.5));
    let cycle = (dash + gap).max(3.0);
    let mut phase = 0.0_f64;
    let mut emitted = 0_usize;
    for i in 0..seg_pairs {
        if emitted >= 256 {
            break;
        }
        let a = pts[i];
        let b = pts[(i + 1) % pts.len()];
        let dx = f64::from(b.x - a.x);
        let dy = f64::from(b.y - a.y);
        let len = dx.hypot(dy);
        if len <= 1e-3 || !len.is_finite() {
            continue;
        }
        let ux = dx / len;
        let uy = dy / len;
        let mut d = 0.0_f64;
        while d + 1e-3 < len && emitted < 256 {
            phase = phase.rem_euclid(cycle);
            if phase < dash - 1e-3 {
                let take = (dash - phase).min(len - d).max(0.0);
                let p0 = egui::pos2(a.x + (ux * d) as f32, a.y + (uy * d) as f32);
                let p1 = egui::pos2(
                    a.x + (ux * (d + take)) as f32,
                    a.y + (uy * (d + take)) as f32,
                );
                rasterize_capsule_direct(pixels, tex_size, p0, p1, radius, color);
                emitted += 1;
                let adv = take.max((len - d).min(0.1));
                d = (d + adv).min(len);
                phase = (phase + adv).rem_euclid(cycle);
                if (phase - dash).abs() <= 1e-3 {
                    phase = dash;
                }
            } else {
                let skip = (cycle - phase).min(len - d).max(0.0);
                let adv = skip.max((len - d).min(0.1));
                d = (d + adv).min(len);
                phase = (phase + adv).rem_euclid(cycle);
                if phase >= cycle - 1e-3 {
                    phase = 0.0;
                }
            }
        }
    }
}

fn rasterize_single_thumbnail_shape(
    image: &mut egui::ColorImage,
    sheet_size: egui::Vec2,
    page: &NotebookPage,
    item: &papercraft_doc::GeometricShape,
    theme: papercraft_doc::UiTheme,
    auto_contrast: bool,
) {
    let tex_size = image.size;
    let sx_img = (tex_size[0] as f32) / page.width.max(1) as f32;
    let sy_img = (tex_size[1] as f32) / page.height.max(1) as f32;
    let sx_sheet = sheet_size.x / page.width.max(1) as f32;
    let sy_sheet = sheet_size.y / page.height.max(1) as f32;
    let scale_img = sx_img.min(sy_img);
    let _ = (sx_sheet, sy_sheet);
    let (eff_contrast, eff_paper) = if page.pdf_backdrop.is_some() || page.is_cover {
        (false, papercraft_doc::PaperColor::PureWhite)
    } else {
        (auto_contrast, page.paper_color)
    };
    let shape = item.sanitized();
    let color = to_color32(eff_paper.resolve_ink_color(
        theme,
        eff_contrast,
        shape.color,
        shape.is_highlighter,
    ));
    let fill = shape.fill_color.map(|fc| {
        to_color32(eff_paper.resolve_ink_color(theme, eff_contrast, fc, shape.is_highlighter))
    });
    let radius = ((shape.width * scale_img).clamp(1.0, 4.0) * 0.5).max(0.65);
    for (points, closed) in shape.path_segments() {
        let pts = decimate_thumb_img_points(&points, sx_img, sy_img);
        if pts.len() < 2 {
            continue;
        }
        if closed && let Some(fc) = fill {
            rasterize_polygon_fill(&mut image.pixels, tex_size, &pts, fc);
        }
        if shape.color.a > 0.0 && color.a() > 0 {
            rasterize_thumb_polyline(
                &mut image.pixels,
                tex_size,
                &pts,
                closed,
                radius,
                color,
                shape.line_style,
            );
        }
    }
}

fn draw_active_footer_action_row(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    active_idx: usize,
    page_num: usize,
    t: &Tokens,
) -> [egui::Rect; 4] {
    let editable = !app.session.is_read_only();
    let gap = 6.0_f32;
    let avail_w = ui.available_width();
    let btn_w = ((avail_w - gap * 3.0) / 4.0).max(24.0);
    let btn_size = egui::vec2(btn_w, 34.0);
    let mut rects = [egui::Rect::NOTHING; 4];

    ui.horizontal(|ui| {
        ui.set_height(34.0);
        ui.spacing_mut().item_spacing.x = gap;

        let pdf_resp = sidebar_icon_tile_button(
            ui,
            Icon::PdfFile,
            ActionTone::Surface,
            editable,
            btn_size,
            t,
        )
        .on_hover_text(if editable {
            "Insert PDF — select one or more PDF files and choose where to insert their pages"
                .to_string()
        } else {
            "Disabled in Read-Only mode".to_string()
        });
        rects[0] = pdf_resp.rect;
        if pdf_resp.clicked() {
            app.trigger_import_pdf_dialog(crate::PdfImportTarget::InsertIntoActive);
        }

        let is_cover = app.session.doc.is_cover;
        let can_dup = editable && !is_cover;
        let dup_resp = sidebar_icon_tile_button(
            ui,
            Icon::Duplicate,
            ActionTone::Surface,
            can_dup,
            btn_size,
            t,
        )
        .on_hover_text(if !editable {
            "Disabled in Read-Only mode".to_string()
        } else if is_cover {
            "The Cover page cannot be duplicated".to_string()
        } else {
            format!("Duplicate Page — create a copy of Page {page_num} right after it")
        });
        rects[1] = dup_resp.rect;
        let dup_id = dup_resp.id;
        if dup_resp.clicked() {
            crate::canvas::commit_pending_text(app);
            if app.session.execute("page.duplicate", &json!({})).is_ok() {
                crate::motion::clear_reject_shake(ui.ctx(), dup_id);
                app.mesh_cache.clear();
            } else {
                crate::motion::trigger_reject_shake(ui.ctx(), dup_id);
            }
            ui.ctx().request_repaint();
        }

        let rot_resp = sidebar_icon_tile_button(
            ui,
            Icon::RotateCw,
            ActionTone::Surface,
            editable,
            btn_size,
            t,
        )
        .on_hover_text(if editable {
            format!("Rotate 90° — rotate Page {page_num} 90° clockwise")
        } else {
            "Disabled in Read-Only mode".to_string()
        });
        rects[2] = rot_resp.rect;
        if rot_resp.clicked() {
            crate::canvas::commit_pending_text(app);
            let _ = app
                .session
                .execute("page.rotate", &json!({ "quarter_turns": 1 }));
            app.mesh_cache.clear();
            app.view.fit_requested = true;
        }

        let trn_resp = sidebar_icon_tile_button(
            ui,
            Icon::Transfer,
            ActionTone::Surface,
            editable,
            btn_size,
            t,
        )
        .on_hover_text(if editable {
            format!("Transfer Page — copy or move Page {page_num} to another or new notebook")
        } else {
            "Disabled in Read-Only mode".to_string()
        });
        rects[3] = trn_resp.rect;
        if trn_resp.clicked() {
            app.view.transfer_pages_list = vec![active_idx];
            app.view.transfer_merge_whole_notebook = None;
            modal::open(app, ActiveModal::TransferPages);
        }
    });

    rects
}

fn draw_quick_menu_section_label(ui: &mut egui::Ui, title: &str, t: &Tokens) {
    ui.horizontal(|ui| {
        ui.add_space(6.0);
        ui.label(egui::RichText::new(title).size(11.0).color(t.text_muted));
    });
}

fn draw_quick_template_row(
    ui: &mut egui::Ui,
    tpl: papercraft_doc::PaperTemplate,
    paper_colors: papercraft_doc::ResolvedPaperColors,
    selected: bool,
    t: &Tokens,
) -> egui::Response {
    let width = ui.available_width().max(80.0);
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(width, 26.0), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let hov_t = crate::motion::hover_factor(ui.ctx(), resp.id.with("hov"), resp.hovered());
        let sel_t = crate::motion::select_factor(ui.ctx(), resp.id.with("sel"), selected);
        let base_fill = crate::motion::lerp_color(
            egui::Color32::TRANSPARENT,
            t.accent_soft.gamma_multiply(0.55),
            sel_t,
        );
        let fill = crate::motion::lerp_color(base_fill, t.border.gamma_multiply(0.38), hov_t);
        if fill.a() > 0 {
            paint_squircle_filled(p, rect, 8.5, fill);
        }
        let swatch_rect = egui::Rect::from_center_size(
            egui::pos2(rect.left() + 14.0, rect.center().y),
            egui::vec2(14.0, 18.0),
        );
        paint_paper_preview_colors(
            p,
            swatch_rect,
            tpl,
            paper_colors,
            crate::motion::lerp_color(t.border, t.accent, sel_t),
        );
        let right_pad = crate::motion::lerp_f32(8.0, 22.0, sel_t);
        let fg = crate::motion::lerp_color(t.text, t.accent, sel_t);
        let mut job = egui::text::LayoutJob::single_section(
            tpl.label().to_string(),
            egui::TextFormat {
                font_id: egui::FontId::proportional(12.0),
                color: fg,
                ..Default::default()
            },
        );
        job.wrap.max_width = (rect.width() - 32.0 - right_pad).max(20.0);
        job.wrap.max_rows = 1;
        job.wrap.break_anywhere = true;
        job.wrap.overflow_character = Some('…');
        let galley = p.layout_job(job);
        p.galley(
            egui::pos2(rect.left() + 28.0, rect.center().y - galley.size().y * 0.5),
            galley,
            fg,
        );
        if sel_t > 0.02 {
            paint_icon(
                p,
                egui::Rect::from_center_size(
                    egui::pos2(rect.right() - 12.0, rect.center().y),
                    egui::vec2(12.0, 12.0),
                ),
                Icon::Check,
                t.accent_icon_fg().gamma_multiply(sel_t),
            );
        }
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tpl.description())
}

fn draw_quick_custom_template_row(
    ui: &mut egui::Ui,
    name: &str,
    selected: bool,
    t: &Tokens,
) -> egui::Response {
    let width = ui.available_width().max(80.0);
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(width, 26.0), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let hov_t = crate::motion::hover_factor(ui.ctx(), resp.id.with("hov"), resp.hovered());
        let sel_t = crate::motion::select_factor(ui.ctx(), resp.id.with("sel"), selected);
        let base_fill = crate::motion::lerp_color(
            egui::Color32::TRANSPARENT,
            t.accent_soft.gamma_multiply(0.55),
            sel_t,
        );
        let fill = crate::motion::lerp_color(base_fill, t.border.gamma_multiply(0.38), hov_t);
        if fill.a() > 0 {
            paint_squircle_filled(p, rect, 8.5, fill);
        }
        let fg = crate::motion::lerp_color(t.text, t.accent, sel_t);
        let icon_c = crate::motion::lerp_color(t.icon_fg_muted, t.accent_icon_fg(), sel_t);
        paint_icon(
            p,
            egui::Rect::from_center_size(
                egui::pos2(rect.left() + 14.0, rect.center().y),
                egui::vec2(14.0, 14.0),
            ),
            Icon::Paper,
            icon_c,
        );
        let right_pad = crate::motion::lerp_f32(8.0, 22.0, sel_t);
        let mut job = egui::text::LayoutJob::single_section(
            name.to_string(),
            egui::TextFormat {
                font_id: egui::FontId::proportional(12.0),
                color: fg,
                ..Default::default()
            },
        );
        job.wrap.max_width = (rect.width() - 32.0 - right_pad).max(20.0);
        job.wrap.max_rows = 1;
        job.wrap.break_anywhere = true;
        job.wrap.overflow_character = Some('…');
        let galley = p.layout_job(job);
        p.galley(
            egui::pos2(rect.left() + 28.0, rect.center().y - galley.size().y * 0.5),
            galley,
            fg,
        );
        if sel_t > 0.02 {
            paint_icon(
                p,
                egui::Rect::from_center_size(
                    egui::pos2(rect.right() - 12.0, rect.center().y),
                    egui::vec2(12.0, 12.0),
                ),
                Icon::Check,
                t.accent_icon_fg().gamma_multiply(sel_t),
            );
        }
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn draw_add_page_quick_menu(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    active_page: Option<&NotebookPage>,
    t: &Tokens,
) {
    let theme = app.session.prefs.theme;
    let (auto_contrast, eff_paper) = active_page.map_or(
        (
            app.session.prefs.auto_contrast_with_theme,
            papercraft_doc::PaperColor::PureWhite,
        ),
        |p| crate::effective_page_ink_context(p, &app.session.prefs),
    );
    let active_paper_colors = eff_paper.resolved_colors(theme, auto_contrast);
    let active_tpl = active_page.and_then(|p| {
        (p.pdf_backdrop.is_none()
            && p.custom_image_backdrop.is_none()
            && p.custom_template_id.is_none())
        .then_some(p.paper_template)
    });
    let custom_templates: Vec<(String, String)> = app
        .session
        .prefs
        .custom_templates
        .iter()
        .map(|tpl| (tpl.id.clone(), tpl.name.clone()))
        .collect();

    let mut add_template: Option<papercraft_doc::PaperTemplate> = None;
    let mut add_custom_id: Option<String> = None;

    let screen_h = crate::safe_viewport_rect(app, ui.ctx()).height();
    let max_scroll_h = (screen_h - 240.0).clamp(200.0, 440.0);

    let quick_scroll_id = ui.make_persistent_id("add_page_quick_menu_scroll");
    let pending_y = crate::scrollbar::take_pending_offset(ui.ctx(), quick_scroll_id);
    let mut area = egui::ScrollArea::vertical()
        .id_salt("add_page_quick_menu_scroll")
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .max_height(max_scroll_h);
    if let Some(y) = pending_y {
        area = area.vertical_scroll_offset(y).animated(false);
    }
    let scroll_out = area.show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 2.0;
        draw_quick_menu_section_label(ui, "ADD PAGE WITH TEMPLATE", t);
        ui.add_space(2.0);
        for &tpl in papercraft_doc::PaperTemplate::ALL {
            if draw_quick_template_row(ui, tpl, active_paper_colors, active_tpl == Some(tpl), t)
                .clicked()
            {
                add_template = Some(tpl);
            }
        }
        if !custom_templates.is_empty() {
            ui.add_space(4.0);
            draw_card_hairline(ui, t);
            ui.add_space(4.0);
            draw_quick_menu_section_label(ui, "CUSTOM TEMPLATES", t);
            ui.add_space(2.0);
            for (tpl_id, tpl_name) in &custom_templates {
                let selected = active_page
                    .and_then(|p| p.custom_template_id.as_deref())
                    .is_some_and(|id| id == tpl_id);
                if draw_quick_custom_template_row(ui, tpl_name, selected, t).clicked() {
                    add_custom_id = Some(tpl_id.clone());
                }
            }
        }
    });
    if scroll_out.inner_rect.width() >= 24.0 {
        let rail_right = scroll_out.inner_rect.right() + 4.0;
        let rail_top = scroll_out.inner_rect.top() + 2.0;
        let rail_bottom = (scroll_out.inner_rect.bottom() - 2.0).max(rail_top);
        let rail_rect = egui::Rect::from_min_max(
            egui::pos2(rail_right - 12.0, rail_top),
            egui::pos2(rail_right, rail_bottom),
        );
        crate::scrollbar::attach_vertical_slim(ui, app, &scroll_out, rail_rect, 1.5, true, t);
    }

    ui.add_space(4.0);
    draw_card_hairline(ui, t);
    ui.add_space(4.0);
    if crate::library_folders::menu_item(ui, Icon::PdfFile, "Insert PDF Pages...", true, false, t)
        .on_hover_text("Select one or more PDF files and choose where to insert their pages")
        .clicked()
    {
        app.trigger_import_pdf_dialog(crate::PdfImportTarget::InsertIntoActive);
        ui.close();
        return;
    }

    if let Some(tpl) = add_template {
        crate::canvas::commit_pending_text(app);
        let _ = app.session.execute("page.add", &json!({ "template": tpl }));
        app.mesh_cache.clear();
        ui.ctx().request_repaint();
        ui.close();
    } else if let Some(tpl_id) = add_custom_id {
        crate::canvas::commit_pending_text(app);
        let _ = app
            .session
            .execute("page.add", &json!({ "custom_template_id": tpl_id }));
        app.mesh_cache.clear();
        ui.ctx().request_repaint();
        ui.close();
    }
}

fn paint_split_add_button_visuals(
    ui: &egui::Ui,
    main_resp: &egui::Response,
    menu_resp: &egui::Response,
    editable: bool,
    menu_open: bool,
    t: &Tokens,
) {
    let (shake_x, reject_t) =
        crate::motion::step_reject_shake(ui.ctx(), main_resp.id).unwrap_or((0.0, 0.0));
    let paint_main = main_resp.rect.translate(egui::vec2(shake_x, 0.0));
    let paint_menu = menu_resp.rect.translate(egui::vec2(shake_x, 0.0));
    if !ui.is_rect_visible(paint_main.union(paint_menu)) {
        return;
    }

    let p = ui.painter();
    let union_rect = paint_main.union(paint_menu);
    let add_rect = egui::Rect::from_center_size(paint_main.center(), egui::vec2(17.0, 17.0));
    let chev_rect = egui::Rect::from_center_size(paint_menu.center(), egui::vec2(14.0, 14.0));

    if editable {
        let main_hov =
            crate::motion::hover_factor(ui.ctx(), main_resp.id.with("hov"), main_resp.hovered());
        let main_prs = crate::motion::press_factor(
            ui.ctx(),
            main_resp.id.with("prs"),
            main_resp.is_pointer_button_down_on(),
        );
        let menu_hov = crate::motion::hover_factor(
            ui.ctx(),
            menu_resp.id.with("hov"),
            menu_resp.hovered() && !menu_open,
        );
        let menu_prs = crate::motion::press_factor(
            ui.ctx(),
            menu_resp.id.with("prs"),
            menu_resp.is_pointer_button_down_on(),
        );
        let press_tint = Color32::from_black_alpha(if t.is_dark { 60 } else { 44 });
        let mut base_main =
            crate::motion::lerp_color(t.primary_btn_bg, t.primary_btn_hover, main_hov);
        if main_prs > 0.001 {
            base_main = crate::motion::lerp_color(base_main, press_tint, main_prs * 0.45);
        }
        let (main_fill, _, main_fg) = crate::motion::lerp_reject_colors(
            base_main,
            Color32::TRANSPARENT,
            t.primary_btn_fg,
            t,
            reject_t,
        );
        let mut menu_fill = if menu_open {
            t.primary_btn_hover
        } else {
            crate::motion::lerp_color(t.primary_btn_bg, t.primary_btn_hover, menu_hov)
        };
        if menu_prs > 0.001 {
            menu_fill = crate::motion::lerp_color(menu_fill, press_tint, menu_prs * 0.45);
        }
        let any_prs = main_prs.max(menu_prs);
        let draw_union = union_rect.shrink(0.45 * any_prs);
        let elev_scale = (1.0 - any_prs * 0.85).clamp(0.0, 1.0);
        let rim = if reject_t <= 0.001 {
            egui::Stroke::new(0.75, t.button_inner_rim(true))
        } else {
            egui::Stroke::NONE
        };
        crate::squircle::paint_squircle_surface(
            p,
            draw_union,
            crate::squircle::SquircleSurface {
                fill: main_fill,
                stroke: rim,
                corner_radius: 11,
                shadow: (elev_scale > 0.02).then(|| t.primary_button_shadow(elev_scale)),
            },
        );
        if menu_fill != main_fill {
            let menu_p = p.with_clip_rect(paint_menu.intersect(draw_union));
            paint_squircle_filled(&menu_p, draw_union, 11.0, menu_fill);
            if reject_t <= 0.001 {
                crate::squircle::paint_squircle_stroke(&menu_p, draw_union, 11.0, rim);
            }
        }
        p.line_segment(
            [
                egui::pos2(paint_main.right(), draw_union.top() + 7.0),
                egui::pos2(paint_main.right(), draw_union.bottom() - 7.0),
            ],
            egui::Stroke::new(1.0, t.primary_btn_fg.gamma_multiply(0.28)),
        );
        paint_icon(p, add_rect, Icon::AddPage, main_fg);
        paint_icon(
            p,
            chev_rect,
            if menu_open {
                Icon::ChevronUp
            } else {
                Icon::ChevronDown
            },
            t.primary_btn_fg,
        );
    } else {
        let fill = t.secondary_btn_disabled_bg();
        let stroke = egui::Stroke::new(1.0, t.hairline());
        let fg = t.icon_fg_muted.gamma_multiply(0.55);
        paint_squircle(p, union_rect, 11.0, fill, stroke);
        p.line_segment(
            [
                egui::pos2(paint_main.right(), paint_main.top() + 7.0),
                egui::pos2(paint_main.right(), paint_main.bottom() - 7.0),
            ],
            stroke,
        );
        paint_icon(p, add_rect, Icon::AddPage, fg);
        paint_icon(p, chev_rect, Icon::ChevronDown, fg);
    }
}

fn draw_add_page_split_button(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    size: egui::Vec2,
    page_num: usize,
    active_page: Option<&NotebookPage>,
    t: &Tokens,
) -> (egui::Rect, egui::Rect) {
    let editable = !app.session.is_read_only();
    let total_w = size.x.max(48.0);
    let btn_h = size.y.max(24.0);
    let chevron_w = 34.0_f32.min(total_w * 0.35);
    let main_w = (total_w - chevron_w).max(24.0);
    let popup_id = ui.make_persistent_id("papercraft_pages_add_quick_menu");
    if !editable {
        egui::Popup::close_id(ui.ctx(), popup_id);
    }
    let menu_open = editable && egui::Popup::is_id_open(ui.ctx(), popup_id);

    let (split_rect, _) = ui.allocate_exact_size(egui::vec2(total_w, btn_h), egui::Sense::hover());
    let main_rect = egui::Rect::from_min_size(split_rect.min, egui::vec2(main_w, btn_h));
    let menu_rect = egui::Rect::from_min_size(
        egui::pos2(main_rect.right(), split_rect.top()),
        egui::vec2(chevron_w, btn_h),
    );
    let split_id = ui.make_persistent_id("papercraft_pages_add_split");
    let sense = if editable {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let main_resp = ui.interact(main_rect, split_id.with("main"), sense);
    let menu_resp = ui.interact(menu_rect, split_id.with("menu"), sense);

    paint_split_add_button_visuals(ui, &main_resp, &menu_resp, editable, menu_open, t);

    let main_resp = if editable {
        main_resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        main_resp
    }
    .on_hover_text(if editable {
        format!("Add Page — insert a new sheet after Page {page_num}")
    } else {
        "Read-Only Mode is active — unlock to add pages".to_string()
    });
    let menu_resp = if editable {
        menu_resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        menu_resp
    }
    .on_hover_text(if editable {
        "Choose a paper template or insert PDF pages"
    } else {
        "Read-Only Mode is active — unlock to add pages"
    });

    let main_rect = main_resp.rect;
    let menu_rect = menu_resp.rect;
    if main_resp.clicked() && editable {
        crate::canvas::commit_pending_text(app);
        if app.session.execute("page.add", &json!({})).is_ok() {
            crate::motion::clear_reject_shake(ui.ctx(), main_resp.id);
            app.mesh_cache.clear();
        } else {
            crate::motion::trigger_reject_shake(ui.ctx(), main_resp.id);
        }
        ui.ctx().request_repaint();
    }

    if editable {
        let menu_w =
            228.0_f32.min((crate::safe_viewport_rect(app, ui.ctx()).width() - 16.0).max(160.0));
        egui::Popup::menu(&menu_resp)
            .id(popup_id)
            .align(egui::RectAlign::TOP_END)
            .gap(6.0)
            .width(menu_w)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                draw_add_page_quick_menu(app, ui, active_page, t);
            });
    }

    (main_rect, menu_rect)
}

fn draw_active_footer_bottom_row(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    total_pages: usize,
    page_num: usize,
    active_page: Option<&NotebookPage>,
    t: &Tokens,
) -> [egui::Rect; 4] {
    let editable = !app.session.is_read_only();
    let has_cover = app.session.doc.has_cover_page();
    let is_cover = app.session.doc.is_cover;
    let min_pages = if has_cover && !is_cover { 2 } else { 1 };
    let can_remove = editable && total_pages > min_pages;
    let avail_w = ui.available_width();
    let gap = 6.0_f32;
    let remove_w = 38.0_f32;
    let more_w = 38.0_f32;
    let split_w = (avail_w - remove_w - more_w - gap * 2.0).max(48.0);
    let mut remove_rect = egui::Rect::NOTHING;
    let mut add_rect = egui::Rect::NOTHING;
    let mut menu_rect = egui::Rect::NOTHING;
    let mut more_rect = egui::Rect::NOTHING;

    ui.horizontal(|ui| {
        ui.set_height(36.0);
        ui.spacing_mut().item_spacing.x = gap;

        let remove_tip = if !editable {
            "Disabled in Read-Only mode".to_string()
        } else if is_cover && can_remove {
            "Remove Cover — delete the Cover page from this notebook".to_string()
        } else if is_cover {
            "A notebook must keep at least one page".to_string()
        } else if can_remove {
            format!("Remove Page — delete Page {page_num} from this notebook")
        } else if has_cover {
            "A notebook must keep at least one writing page".to_string()
        } else {
            "A notebook must keep at least one page".to_string()
        };
        let rem_resp = sidebar_icon_tile_button(
            ui,
            Icon::Trash,
            ActionTone::DangerSurface,
            can_remove,
            egui::vec2(remove_w, 36.0),
            t,
        )
        .on_hover_text(remove_tip);
        remove_rect = rem_resp.rect;
        if rem_resp.clicked() && execute_page_remove_with_view_sync(app, None) {
            ui.ctx().request_repaint();
        }

        (add_rect, menu_rect) = draw_add_page_split_button(
            app,
            ui,
            egui::vec2(split_w, 36.0),
            page_num,
            active_page,
            t,
        );

        let actions_open = app.view.pages_footer_actions_open;
        let more_tone = if actions_open {
            ActionTone::Selected
        } else {
            ActionTone::Surface
        };
        let more_tip = if actions_open {
            "Hide page actions"
        } else {
            "More page actions — insert PDF, duplicate, rotate, or transfer"
        };
        let more_resp =
            sidebar_icon_tile_button(ui, Icon::More, more_tone, true, egui::vec2(more_w, 36.0), t)
                .on_hover_text(more_tip);
        more_rect = more_resp.rect;
        if more_resp.clicked() {
            app.view.pages_footer_actions_open = !actions_open;
            ui.ctx().request_repaint();
        }
    });

    [remove_rect, add_rect, menu_rect, more_rect]
}

/// Renders the always-visible docked active-page footer with smoothly collapsible
/// secondary page actions, remove button, split Add Page button, and three-dots toggle.
fn draw_active_page_footer(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    actions_collapse_id: egui::Id,
    active_idx: usize,
    page_count: usize,
    active_page: Option<&NotebookPage>,
    t: &Tokens,
) -> FooterLayout {
    let total_pages = page_count.max(1);
    let page_num = (active_idx + 1).min(total_pages);
    let mut out = FooterLayout::default();

    let footer_rect = ui
        .vertical(|ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 0.0;
            draw_card_hairline(ui, t);
            ui.add_space(8.0);

            crate::motion::animated_collapse(
                ui,
                actions_collapse_id,
                app.view.pages_footer_actions_open,
                ACTIVE_FOOTER_ACTIONS_HEIGHT_ESTIMATE,
                |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    let [pdf_r, dup_r, rot_r, trn_r] =
                        draw_active_footer_action_row(app, ui, active_idx, page_num, t);
                    out.insert_pdf_rect = pdf_r;
                    out.duplicate_rect = dup_r;
                    out.rotate_rect = rot_r;
                    out.transfer_rect = trn_r;
                    ui.add_space(6.0);
                },
            );

            let [rem_r, add_r, menu_r, more_r] =
                draw_active_footer_bottom_row(app, ui, total_pages, page_num, active_page, t);
            out.remove_rect = rem_r;
            out.add_page_rect = add_r;
            out.add_page_menu_rect = menu_r;
            out.more_actions_rect = more_r;
        })
        .response
        .rect;

    out.footer_rect = footer_rect;
    out
}

fn draw_card_hairline(ui: &mut egui::Ui, t: &Tokens) {
    let width = ui.available_width().max(1.0);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 1.0), egui::Sense::hover());
    if ui.is_rect_visible(rect) {
        ui.painter().line_segment(
            [rect.left_center(), rect.right_center()],
            egui::Stroke::new(1.0, t.border.gamma_multiply(0.75)),
        );
    }
}

#[derive(Clone, Copy)]
enum ActionTone {
    Surface,
    Selected,
    DangerSurface,
    DangerFilled,
}

fn footer_pill_colors(
    tone: ActionTone,
    enabled: bool,
    hover_t: f32,
    t: &Tokens,
) -> (Color32, Color32, f32, Color32) {
    if !enabled {
        return (
            t.toolbar_bg.gamma_multiply(0.65),
            t.border.gamma_multiply(0.55),
            1.0,
            t.text_muted.gamma_multiply(0.45),
        );
    }
    match tone {
        ActionTone::Surface => (
            crate::motion::lerp_color(t.field_bg, t.border.gamma_multiply(0.35), hover_t),
            crate::motion::lerp_color(t.border, t.text_muted.gamma_multiply(0.6), hover_t),
            1.0,
            t.text,
        ),
        ActionTone::Selected => (
            crate::motion::lerp_color(t.accent_soft, t.accent.gamma_multiply(0.22), hover_t),
            t.accent,
            1.5,
            t.accent,
        ),
        ActionTone::DangerSurface => (
            crate::motion::lerp_color(t.field_bg, t.danger_bg, hover_t),
            crate::motion::lerp_color(t.border, t.danger_border, hover_t),
            1.0,
            t.danger_fg,
        ),
        ActionTone::DangerFilled => (
            crate::motion::lerp_color(t.danger_bg, t.danger_border.gamma_multiply(0.35), hover_t),
            t.danger_border,
            1.0,
            t.danger_fg,
        ),
    }
}

fn paint_footer_pill_box(
    ui: &egui::Ui,
    rect: egui::Rect,
    resp: &egui::Response,
    tone: ActionTone,
    enabled: bool,
    reject_t: f32,
    t: &Tokens,
) -> Color32 {
    let hover_t =
        crate::motion::hover_factor(ui.ctx(), resp.id.with("hov"), enabled && resp.hovered());
    let (base_fill, base_stroke, stroke_w, base_fg) = footer_pill_colors(tone, enabled, hover_t, t);
    let (fill, stroke_c, fg_c) =
        crate::motion::lerp_reject_colors(base_fill, base_stroke, base_fg, t, reject_t);
    let stroke_w = if reject_t > 0.001 {
        stroke_w.max(1.0)
    } else {
        stroke_w
    };
    let p = ui.painter();
    let stroke = if stroke_w > 0.0 && stroke_c != Color32::TRANSPARENT {
        egui::Stroke::new(stroke_w, stroke_c)
    } else {
        egui::Stroke::NONE
    };
    paint_squircle(p, rect, 11.0, fill, stroke);
    fg_c
}

fn sidebar_icon_tile_button(
    ui: &mut egui::Ui,
    icon: Icon,
    tone: ActionTone,
    enabled: bool,
    size: egui::Vec2,
    t: &Tokens,
) -> egui::Response {
    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(size, sense);
    if ui.is_rect_visible(rect) {
        let (shake_x, reject_t) =
            crate::motion::step_reject_shake(ui.ctx(), resp.id).unwrap_or((0.0, 0.0));
        let paint_rect = rect.translate(egui::vec2(shake_x, 0.0));
        let fg_c = paint_footer_pill_box(ui, paint_rect, &resp, tone, enabled, reject_t, t);
        let icon_rect = egui::Rect::from_center_size(paint_rect.center(), egui::vec2(16.0, 16.0));
        paint_icon(ui.painter(), icon_rect, icon, fg_c);
    }
    if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

fn sidebar_action_button(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    tone: ActionTone,
    enabled: bool,
    height: f32,
    t: &Tokens,
) -> egui::Response {
    let width = ui.available_width().max(1.0);
    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(width, height), sense);
    if ui.is_rect_visible(rect) {
        let (shake_x, reject_t) =
            crate::motion::step_reject_shake(ui.ctx(), resp.id).unwrap_or((0.0, 0.0));
        let paint_rect = rect.translate(egui::vec2(shake_x, 0.0));
        let fg_c = paint_footer_pill_box(ui, paint_rect, &resp, tone, enabled, reject_t, t);
        let p = ui.painter();

        let icon_dim = 14.0_f32;
        let gap = 5.0_f32;
        let max_text_w = (paint_rect.width() - 12.0 - icon_dim - gap).max(16.0);
        let mut job = egui::text::LayoutJob::single_section(
            label.to_string(),
            egui::TextFormat {
                font_id: egui::FontId::proportional(11.5),
                color: fg_c,
                ..Default::default()
            },
        );
        job.wrap.max_width = max_text_w;
        job.wrap.max_rows = 1;
        job.wrap.break_anywhere = true;
        job.wrap.overflow_character = Some('…');
        let galley = p.layout_job(job);
        let content_w = icon_dim + gap + galley.size().x;
        let start_x = (paint_rect.center().x - content_w * 0.5).max(paint_rect.left() + 6.0);
        let icon_rect = egui::Rect::from_center_size(
            egui::pos2(start_x + icon_dim * 0.5, paint_rect.center().y),
            egui::vec2(icon_dim, icon_dim),
        );
        paint_icon(p, icon_rect, icon, fg_c);
        p.galley(
            egui::pos2(
                icon_rect.right() + gap,
                paint_rect.center().y - galley.size().y * 0.5,
            ),
            galley,
            fg_c,
        );
    }

    if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run_sidebar_frames(app: &mut PaperCraftApp, frames: usize) -> SidebarMetrics {
        let ctx = egui::Context::default();
        let mut metrics = SidebarMetrics::default();

        for _ in 0..frames {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 800.0),
                )),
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
    fn active_page_footer_docks_at_bottom_of_sidebar() {
        let mut app = PaperCraftApp::default();
        let m = run_sidebar_frames(&mut app, 3);

        assert!(
            m.footer_rect.bottom() >= 775.0 && m.footer_rect.bottom() <= 795.0,
            "expected footer docked near bottom of 800px sidebar, got {:?}",
            m.footer_rect
        );
        assert!(
            m.footer_rect.height() >= 35.0 && m.footer_rect.height() <= 65.0,
            "expected compact collapsed docked footer by default, got height {} ({:?})",
            m.footer_rect.height(),
            m.footer_rect
        );
        for hidden_rect in [
            m.insert_pdf_btn_rect,
            m.duplicate_btn_rect,
            m.rotate_btn_rect,
            m.transfer_btn_rect,
        ] {
            assert_eq!(
                hidden_rect,
                egui::Rect::NOTHING,
                "secondary footer action should stay hidden until toggled open"
            );
        }
        for action_rect in [
            m.remove_btn_rect,
            m.add_page_btn_rect,
            m.add_page_menu_btn_rect,
            m.more_actions_btn_rect,
        ] {
            assert!(
                action_rect.is_positive() && m.footer_rect.contains(action_rect.center()),
                "footer action {action_rect:?} should lie inside footer {:?}",
                m.footer_rect
            );
        }
        assert!(
            m.scroll_rect.top() >= m.pages_header_rect.bottom() + 4.0,
            "scroll area {:?} overlapped pages header {:?}",
            m.scroll_rect,
            m.pages_header_rect
        );
        assert!(
            m.footer_rect.top() >= m.scroll_rect.bottom() + 6.0,
            "footer {:?} overlapped scroll area {:?}",
            m.footer_rect,
            m.scroll_rect
        );
        assert!(
            m.first_tile_rect.top() >= m.scroll_rect.top() - 0.5
                && m.first_tile_rect.bottom() <= m.scroll_rect.bottom() + 0.5
                && m.first_tile_rect.height() >= 100.0,
            "first page tile {:?} was clipped inside scroll area {:?}",
            m.first_tile_rect,
            m.scroll_rect
        );
        assert!(
            (m.panel_rect.width() - DEFAULT_SIDEBAR_WIDTH).abs() <= 0.5,
            "sidebar width {:?} differed from fixed default {DEFAULT_SIDEBAR_WIDTH}",
            m.panel_rect
        );
    }

    #[test]
    fn many_pages_scroll_cleanly_between_header_and_docked_footer() {
        let mut app = PaperCraftApp::default();
        for _ in 0..11 {
            let _ = app.session.execute("page.add", &json!({}));
        }
        let m = run_sidebar_frames(&mut app, 3);

        assert!(
            m.footer_rect.bottom() >= 775.0 && m.footer_rect.bottom() <= 795.0,
            "expected footer docked near bottom with 12 pages, got {:?}",
            m.footer_rect
        );
        assert!(
            m.footer_rect.height() >= 35.0 && m.footer_rect.height() <= 65.0,
            "expected always-visible docked footer height with 12 pages, got {:?}",
            m.footer_rect
        );
        assert!(
            m.scroll_rect.top() >= m.pages_header_rect.bottom() + 4.0,
            "scroll area {:?} overlapped pages header {:?}",
            m.scroll_rect,
            m.pages_header_rect
        );
        assert!(
            m.footer_rect.top() >= m.scroll_rect.bottom() + 6.0,
            "footer {:?} overlapped scroll area {:?}",
            m.footer_rect,
            m.scroll_rect
        );
        assert!(
            m.first_tile_rect.height() >= 100.0,
            "first page tile {:?} unexpectedly squished",
            m.first_tile_rect
        );
    }

    #[test]
    fn sidebar_with_toolbar_aligns_on_frame_zero_and_steady_state() {
        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();

        for frame_idx in 0..3 {
            let mut m = SidebarMetrics::default();
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 800.0),
                )),
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                crate::theme::apply_light_visuals(ui.ctx());
                crate::toolbar::show(&mut app, ui);
                m = show_inner(&mut app, ui);
            });
            out.drop_without_applying_deltas();

            assert!(
                m.scroll_rect.top() >= m.pages_header_rect.bottom() + 4.0,
                "frame {frame_idx}: scroll {:?} overlapped pages header {:?}",
                m.scroll_rect,
                m.pages_header_rect
            );
            assert!(
                m.footer_rect.top() >= m.scroll_rect.bottom() + 4.0,
                "frame {frame_idx}: footer {:?} overlapped scroll {:?}",
                m.footer_rect,
                m.scroll_rect
            );
            assert!(
                m.footer_rect.bottom() <= m.panel_rect.bottom() && m.footer_rect.bottom() >= 770.0,
                "frame {frame_idx}: footer {:?} not cleanly inside bottom of panel {:?}",
                m.footer_rect,
                m.panel_rect
            );
            assert!(
                m.first_tile_rect.top() >= m.scroll_rect.top() - 0.5
                    && m.first_tile_rect.bottom() <= m.scroll_rect.bottom() + 0.5
                    && m.first_tile_rect.height() >= 100.0,
                "frame {frame_idx}: first tile {:?} clipped in scroll {:?}",
                m.first_tile_rect,
                m.scroll_rect
            );
        }
    }

    #[test]
    fn notebook_settings_button_opens_notebook_settings_modal() {
        let mut app = PaperCraftApp::default();
        app.view.inspector_open = false;
        app.view.settings_tab = crate::SettingsTab::Pen;

        let ctx = egui::Context::default();
        let mut pages_title_right = 0.0_f32;
        let mut badge_right = 0.0_f32;
        let mut sidebar_metrics = SidebarMetrics::default();
        let mut header_badge_labels = Vec::new();
        for _ in 0..2 {
            header_badge_labels.clear();
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 800.0),
                )),
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                crate::theme::apply_light_visuals(ui.ctx());
                sidebar_metrics = show_inner(&mut app, ui);
            });
            for clipped in &out.shapes {
                if let egui::Shape::Text(text) = &clipped.shape {
                    let label = text.galley.text();
                    assert_ne!(label, "+ New Book");
                    assert_ne!(label, "Paper");
                    let text_rect = text.galley.rect.translate(text.pos.to_vec2());
                    if label == "Pages" {
                        pages_title_right = text_rect.right();
                    }
                    if label == "1"
                        && sidebar_metrics
                            .pages_header_rect
                            .contains(text_rect.center())
                    {
                        badge_right = text_rect.right();
                        header_badge_labels.push(label.to_string());
                    }
                }
            }
            out.drop_without_applying_deltas();
        }
        assert_eq!(header_badge_labels, vec!["1"]);
        assert!(
            sidebar_metrics.settings_btn_rect.is_positive()
                && sidebar_metrics
                    .pages_header_rect
                    .contains(sidebar_metrics.settings_btn_rect.center()),
            "settings button {:?} should lie inside header {:?}",
            sidebar_metrics.settings_btn_rect,
            sidebar_metrics.pages_header_rect
        );
        assert!(
            pages_title_right < badge_right
                && badge_right < sidebar_metrics.settings_btn_rect.left() - 8.0,
            "Pages ({pages_title_right}) / badge ({badge_right}) overlapped settings button {:?}",
            sidebar_metrics.settings_btn_rect
        );
        let pos = sidebar_metrics.settings_btn_rect.center();
        for (pressed, time) in [(true, 0.1), (false, 0.15)] {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 800.0),
                )),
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
                let _ = show_inner(&mut app, ui);
            });
            out.drop_without_applying_deltas();
        }

        assert!(!app.view.inspector_open);
        assert_eq!(app.view.active_modal, Some(ActiveModal::NotebookSettings));
    }

    fn find_sidebar_label_center(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        target: &str,
    ) -> (SidebarMetrics, Option<egui::Pos2>, Vec<String>) {
        let mut metrics = SidebarMetrics::default();
        let mut center = None;
        let mut labels = Vec::new();
        for _ in 0..2 {
            labels.clear();
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 800.0),
                )),
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                crate::theme::apply_light_visuals(ui.ctx());
                metrics = show_inner(app, ui);
            });
            for clipped in &out.shapes {
                if let egui::Shape::Text(text) = &clipped.shape {
                    let s = text.galley.text().to_string();
                    if s == target {
                        center = Some(text.pos + text.galley.rect.center().to_vec2());
                    }
                    labels.push(s);
                }
            }
            out.drop_without_applying_deltas();
        }
        (metrics, center, labels)
    }

    fn click_sidebar_pos(ctx: &egui::Context, app: &mut PaperCraftApp, pos: egui::Pos2, t0: f64) {
        for (pressed, time) in [(true, t0), (false, t0 + 0.05)] {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 800.0),
                )),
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

    fn capture_sidebar_text_rects_at(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        start_time: f64,
        frames: usize,
        dt: f64,
    ) -> (SidebarMetrics, Vec<(String, egui::Rect)>) {
        let mut metrics = SidebarMetrics::default();
        let mut rects = Vec::new();
        for step in 0..frames {
            rects.clear();
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 800.0),
                )),
                time: Some(start_time + (step as f64) * dt),
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                crate::theme::apply_light_visuals(ui.ctx());
                metrics = show_inner(app, ui);
            });
            for clipped in &out.shapes {
                if let egui::Shape::Text(text) = &clipped.shape {
                    let rect = text.galley.rect.translate(text.pos.to_vec2());
                    rects.push((text.galley.text().to_string(), rect));
                }
            }
            out.drop_without_applying_deltas();
        }
        (metrics, rects)
    }

    #[test]
    fn footer_page_controls_navigate_add_duplicate_and_remove_pages() {
        let mut app = PaperCraftApp::default();
        let _ = app.session.execute("page.add", &json!({}));
        let _ = app.session.execute("page.select", &json!({ "index": 0 }));
        assert_eq!(app.session.doc.page_count(), 2);
        assert_eq!(app.session.doc.active_page_index(), 0);

        let ctx = egui::Context::default();
        let (m, rects) = capture_sidebar_text_rects_at(&ctx, &mut app, 0.0, 3, 0.025);
        assert!(
            !rects
                .iter()
                .any(|(s, _)| s == "1/2" || s.contains("Ruled (Narrow)")),
            "footer must stay clean without page stepper or paper summary, got {rects:?}"
        );
        for hidden_r in [
            m.insert_pdf_btn_rect,
            m.duplicate_btn_rect,
            m.rotate_btn_rect,
            m.transfer_btn_rect,
        ] {
            assert_eq!(hidden_r, egui::Rect::NOTHING);
        }
        for r in [
            m.remove_btn_rect,
            m.add_page_btn_rect,
            m.add_page_menu_btn_rect,
            m.more_actions_btn_rect,
        ] {
            assert!(r.is_positive() && m.footer_rect.contains(r.center()));
        }

        // Primary Add Page button inserts a new page directly.
        click_sidebar_pos(&ctx, &mut app, m.add_page_btn_rect.center(), 0.2);
        assert_eq!(app.session.doc.page_count(), 3);

        // Clicking the three-dots button smoothly reveals the secondary page actions above the bottom row.
        let (m_before_more, _) = capture_sidebar_text_rects_at(&ctx, &mut app, 0.35, 2, 0.025);
        click_sidebar_pos(
            &ctx,
            &mut app,
            m_before_more.more_actions_btn_rect.center(),
            0.42,
        );
        assert!(app.view.pages_footer_actions_open);

        // Duplicate icon button copies the active page immediately once expanded.
        let (m_dup, _) = capture_sidebar_text_rects_at(&ctx, &mut app, 0.68, 3, 0.025);
        for r in [
            m_dup.insert_pdf_btn_rect,
            m_dup.duplicate_btn_rect,
            m_dup.rotate_btn_rect,
            m_dup.transfer_btn_rect,
        ] {
            assert!(r.is_positive() && m_dup.footer_rect.contains(r.center()));
        }
        click_sidebar_pos(&ctx, &mut app, m_dup.duplicate_btn_rect.center(), 0.85);
        assert_eq!(app.session.doc.page_count(), 4);

        // Remove icon button deletes active pages down to 1, where Remove becomes disabled.
        for step in 0..3 {
            let (m_rem, _) =
                capture_sidebar_text_rects_at(&ctx, &mut app, 1.1 + f64::from(step) * 0.2, 2, 0.02);
            click_sidebar_pos(
                &ctx,
                &mut app,
                m_rem.remove_btn_rect.center(),
                1.15 + f64::from(step) * 0.2,
            );
        }
        assert_eq!(app.session.doc.page_count(), 1);

        let (m_last, _) = capture_sidebar_text_rects_at(&ctx, &mut app, 1.9, 2, 0.02);
        click_sidebar_pos(&ctx, &mut app, m_last.remove_btn_rect.center(), 2.0);
        assert_eq!(app.session.doc.page_count(), 1);
    }

    fn run_timed_sidebar_frames(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        start_time: f64,
        frames: usize,
        dt: f64,
        events_fn: impl Fn(usize) -> Vec<egui::Event>,
    ) -> SidebarMetrics {
        let mut metrics = SidebarMetrics::default();
        for step in 0..frames {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 800.0),
                )),
                time: Some(start_time + (step as f64) * dt),
                events: events_fn(step),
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
    fn adding_and_duplicating_pages_scrolls_new_active_tile_into_view() {
        let mut app = PaperCraftApp::default();
        for _ in 0..11 {
            let _ = app.session.execute("page.add", &json!({}));
        }
        assert_eq!(app.session.doc.page_count(), 12);
        assert_eq!(app.session.doc.active_page_index(), 11);

        let ctx = egui::Context::default();
        let m0 = run_timed_sidebar_frames(&ctx, &mut app, 0.0, 20, 0.025, |_| Vec::new());
        assert!(
            m0.active_tile_rect.top() >= m0.scroll_rect.top() - 0.5
                && m0.active_tile_rect.bottom() <= m0.scroll_rect.bottom() + 0.5,
            "initial active tile {:?} should fit in scroll_rect {:?}",
            m0.active_tile_rect,
            m0.scroll_rect
        );

        // Click Add Page to append Page 13 on a new row below the current viewport.
        click_sidebar_pos(&ctx, &mut app, m0.add_page_btn_rect.center(), 0.6);
        assert_eq!(app.session.doc.page_count(), 13);
        assert_eq!(app.session.doc.active_page_index(), 12);

        let m_after_add = run_timed_sidebar_frames(&ctx, &mut app, 0.7, 24, 0.025, |_| Vec::new());
        assert!(
            m_after_add.active_tile_rect.top() >= m_after_add.scroll_rect.top() - 0.5
                && m_after_add.active_tile_rect.bottom() <= m_after_add.scroll_rect.bottom() + 0.5,
            "newly added Page 13 tile {:?} was not scrolled into scroll_rect {:?}",
            m_after_add.active_tile_rect,
            m_after_add.scroll_rect
        );

        // Reveal the secondary page actions row via the three-dots toggle, then duplicate twice
        // to push into another new row (Page 14 -> Page 15).
        click_sidebar_pos(
            &ctx,
            &mut app,
            m_after_add.more_actions_btn_rect.center(),
            1.35,
        );
        let m_expanded = run_timed_sidebar_frames(&ctx, &mut app, 1.45, 12, 0.025, |_| Vec::new());
        for i in 0..2 {
            click_sidebar_pos(
                &ctx,
                &mut app,
                m_expanded.duplicate_btn_rect.center(),
                1.75 + f64::from(i) * 0.15,
            );
        }
        assert_eq!(app.session.doc.page_count(), 15);
        assert_eq!(app.session.doc.active_page_index(), 14);

        let m_after_dup = run_timed_sidebar_frames(&ctx, &mut app, 2.2, 24, 0.025, |_| Vec::new());
        assert!(
            m_after_dup.active_tile_rect.top() >= m_after_dup.scroll_rect.top() - 0.5
                && m_after_dup.active_tile_rect.bottom() <= m_after_dup.scroll_rect.bottom() + 0.5,
            "duplicated Page 15 tile {:?} was not scrolled into scroll_rect {:?}",
            m_after_dup.active_tile_rect,
            m_after_dup.scroll_rect
        );
    }

    #[test]
    fn manual_scroll_is_preserved_until_page_is_added_offscreen() {
        let mut app = PaperCraftApp::default();
        for _ in 0..13 {
            let _ = app.session.execute("page.add", &json!({}));
        }
        let _ = app.session.execute("page.select", &json!({ "index": 0 }));

        let ctx = egui::Context::default();
        let m_top = run_timed_sidebar_frames(&ctx, &mut app, 0.0, 20, 0.025, |_| Vec::new());
        assert!(
            m_top.first_tile_rect.top() >= m_top.scroll_rect.top() - 0.5
                && m_top.first_tile_rect.bottom() <= m_top.scroll_rect.bottom() + 0.5,
            "Page 1 tile {:?} should start inside scroll_rect {:?}",
            m_top.first_tile_rect,
            m_top.scroll_rect
        );

        // Manually scroll down while Page 1 remains active.
        let wheel_pos = m_top.scroll_rect.center();
        let m_scrolled = run_timed_sidebar_frames(&ctx, &mut app, 0.6, 8, 0.025, |step| {
            if step < 4 {
                vec![
                    egui::Event::PointerMoved(wheel_pos),
                    egui::Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: egui::vec2(0.0, -300.0),
                        phase: egui::TouchPhase::Move,
                        source: egui::MouseWheelSource::Unknown,
                        modifiers: egui::Modifiers::NONE,
                    },
                ]
            } else {
                Vec::new()
            }
        });
        assert!(
            m_scrolled.first_tile_rect.bottom() < m_scrolled.scroll_rect.top(),
            "manual wheel scroll should not be overridden while Page 1 stays selected: first={:?}, scroll={:?}",
            m_scrolled.first_tile_rect,
            m_scrolled.scroll_rect
        );

        // Add Page while scrolled away: inserts Page 2 off-screen above and must scroll back to highlight it.
        click_sidebar_pos(&ctx, &mut app, m_scrolled.add_page_btn_rect.center(), 1.0);
        assert_eq!(app.session.doc.active_page_index(), 1);

        let m_after_add = run_timed_sidebar_frames(&ctx, &mut app, 1.1, 24, 0.025, |_| Vec::new());
        assert!(
            m_after_add.active_tile_rect.top() >= m_after_add.scroll_rect.top() - 0.5
                && m_after_add.active_tile_rect.bottom() <= m_after_add.scroll_rect.bottom() + 0.5,
            "newly inserted Page 2 tile {:?} should scroll back into scroll_rect {:?}",
            m_after_add.active_tile_rect,
            m_after_add.scroll_rect
        );
    }

    #[test]
    fn sidebar_supports_bookmark_filter_and_batch_selection_controls() {
        let mut app = PaperCraftApp::default();
        let _ = app.session.execute("page.add", &json!({}));
        let _ = app.session.execute(
            "page.setBookmark",
            &json!({ "index": 1, "bookmarked": true }),
        );

        app.view.pages_bookmarked_only = true;
        app.view.pages_select_mode = true;
        app.view.selected_page_indices = vec![0, 1];

        let m = run_sidebar_frames(&mut app, 4);
        assert!(m.first_tile_rect.is_positive());
        assert!(m.footer_rect.top() > m.pages_header_rect.bottom());
    }

    #[test]
    fn virtualized_sidebar_handles_many_pages_and_jumps_to_active_tile() {
        let mut app = PaperCraftApp::default();
        let mut doc = papercraft_doc::Document::new(600, 800);
        for _ in 1..600 {
            doc.add_page(None, None).expect("add page");
        }
        assert!(doc.select_page(550));
        app.session.doc = Arc::new(doc);

        let ctx = egui::Context::default();
        let m = run_timed_sidebar_frames(&ctx, &mut app, 0.0, 24, 0.025, |_| Vec::new());
        assert!(m.active_tile_rect.is_positive());
        assert!(
            m.active_tile_rect.top() >= m.scroll_rect.top() - 1.0
                && m.active_tile_rect.bottom() <= m.scroll_rect.bottom() + 1.0,
            "page 551 tile {:?} should scroll into scroll_rect {:?}",
            m.active_tile_rect,
            m.scroll_rect
        );
    }

    #[test]
    fn opening_and_switching_notebooks_jump_sidebar_without_scroll_animation() {
        let mut app = PaperCraftApp::default();
        let mut nb_a = papercraft_doc::Document::new(600, 800);
        nb_a.id = "nb-jump-a".to_owned();
        for _ in 1..120 {
            nb_a.add_page(None, None).expect("add page to A");
        }
        assert!(nb_a.select_page(0));

        let mut nb_b = papercraft_doc::Document::new(600, 800);
        nb_b.id = "nb-jump-b".to_owned();
        for _ in 1..600 {
            nb_b.add_page(None, None).expect("add page to B");
        }
        assert!(nb_b.select_page(550));

        let nb_a = Arc::new(nb_a);
        let nb_b = Arc::new(nb_b);
        app.session.notebooks = vec![Arc::clone(&nb_a), Arc::clone(&nb_b)];
        app.session.active_notebook = 1;
        app.session.doc = Arc::clone(&nb_b);

        let ctx = egui::Context::default();
        let assert_instant_jump = |ctx: &egui::Context, app: &mut PaperCraftApp, t0: f64| {
            let mut landed = false;
            let mut trace = Vec::new();
            for step in 0..4 {
                let mut m = SidebarMetrics::default();
                let raw = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280.0, 800.0),
                    )),
                    time: Some(t0 + (step as f64) * 0.016),
                    ..Default::default()
                };
                let out = ctx.run_ui(raw, |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    ui.ctx().style_mut_of(egui::Theme::Light, |style| {
                        style.scroll_animation = egui::style::ScrollAnimation::new(
                            1100.0,
                            egui::Rangef::new(0.10, 0.24),
                        );
                    });
                    m = show_inner(app, ui);
                });
                out.drop_without_applying_deltas();
                trace.push(format!(
                    "step={step} active={:?} scroll={:?}",
                    m.active_tile_rect, m.scroll_rect
                ));
                // Even on frame 0, the sidebar must not start thousands of pixels away at Page 1.
                if step == 0 {
                    assert!(
                        (m.active_tile_rect.center().y - m.scroll_rect.center().y).abs() < 2500.0,
                        "sidebar started far from active page on frame 0: active={:?}, scroll={:?}",
                        m.active_tile_rect,
                        m.scroll_rect
                    );
                }
                if m.active_tile_rect.is_positive()
                    && m.active_tile_rect.top() >= m.scroll_rect.top() - 1.0
                    && m.active_tile_rect.bottom() <= m.scroll_rect.bottom() + 1.0
                {
                    landed = true;
                    break;
                }
            }
            assert!(
                landed,
                "sidebar did not land on the active tile immediately (within 4 frames): {trace:?}"
            );
        };

        // Initial open of Notebook B (active page 551) must jump immediately.
        assert_instant_jump(&ctx, &mut app, 0.0);

        // Switch to Notebook A (page 1), then switch back to Notebook B (page 551).
        app.session.active_notebook = 0;
        app.session.doc = Arc::clone(&nb_a);
        assert_instant_jump(&ctx, &mut app, 0.5);

        app.session.active_notebook = 1;
        app.session.doc = Arc::clone(&nb_b);
        assert_instant_jump(&ctx, &mut app, 1.0);
    }

    #[test]
    fn clicking_page_bookmark_icon_toggles_bookmark_without_selecting_tile() {
        let mut app = PaperCraftApp::default();
        let _ = app.session.execute("page.add", &json!({}));
        // Active page is Page 2 (index 1); Page 1 (index 0) is inactive.
        assert_eq!(app.session.doc.active_page_index(), 1);
        assert_eq!(app.session.doc.bookmarked_page_count(), 0);

        let ctx = egui::Context::default();
        let m = run_timed_sidebar_frames(&ctx, &mut app, 0.0, 4, 0.025, |_| Vec::new());
        assert!(m.first_bookmark_rect.is_positive());

        // Click bookmark icon on Page 1 (inactive): bookmarks Page 1 without switching away from Page 2.
        click_sidebar_pos(&ctx, &mut app, m.first_bookmark_rect.center(), 0.2);
        assert_eq!(app.session.doc.bookmarked_page_indices(), vec![0]);
        assert_eq!(app.session.doc.active_page_index(), 1);

        // Clicking it again un-bookmarks Page 1.
        click_sidebar_pos(&ctx, &mut app, m.first_bookmark_rect.center(), 0.4);
        assert_eq!(app.session.doc.bookmarked_page_count(), 0);
        assert_eq!(app.session.doc.active_page_index(), 1);

        // Switch to Page 1 (active) and click its bookmark icon: toggles active page bookmark cleanly.
        let _ = app.session.execute("page.select", &json!({ "index": 0 }));
        let m_active = run_timed_sidebar_frames(&ctx, &mut app, 0.6, 4, 0.025, |_| Vec::new());
        click_sidebar_pos(&ctx, &mut app, m_active.first_bookmark_rect.center(), 0.8);
        assert_eq!(app.session.doc.bookmarked_page_indices(), vec![0]);
        assert!(app.session.doc.bookmarked);

        // Bookmarked icon renders with reddish danger tokens instead of selection blue once settled.
        let tokens = crate::theme::Tokens::for_theme(app.session.prefs.theme);
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 800.0),
                )),
                time: Some(0.90),
                predicted_dt: 0.05,
                ..Default::default()
            },
            |ui| {
                crate::theme::apply_visuals(ui.ctx(), app.session.prefs.theme);
                let _ = show_inner(&mut app, ui);
            },
        );
        for step in 1..=5 {
            out.drop_without_applying_deltas();
            out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280.0, 800.0),
                    )),
                    time: Some(0.90 + f64::from(step) * 0.05),
                    predicted_dt: 0.05,
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_visuals(ui.ctx(), app.session.prefs.theme);
                    let _ = show_inner(&mut app, ui);
                },
            );
        }
        fn has_stroke_color(shape: &egui::Shape, target: Color32) -> bool {
            match shape {
                egui::Shape::Rect(r) => r.stroke.color == target,
                egui::Shape::Path(p) => p.stroke.color == egui::epaint::ColorMode::Solid(target),
                egui::Shape::Vec(items) => items.iter().any(|s| has_stroke_color(s, target)),
                _ => false,
            }
        }
        assert!(
            out.shapes
                .iter()
                .any(|c| has_stroke_color(&c.shape, tokens.danger_border)),
            "expected reddish bookmark badge border when page is bookmarked"
        );
        out.drop_without_applying_deltas();

        // Clicking the thumbnail sheet itself still selects Page 1 when Page 2 is active.
        let _ = app.session.execute("page.select", &json!({ "index": 1 }));
        assert_eq!(app.session.doc.active_page_index(), 1);
        let m_jump = run_timed_sidebar_frames(&ctx, &mut app, 1.2, 4, 0.025, |_| Vec::new());
        click_sidebar_pos(&ctx, &mut app, m_jump.first_tile_rect.center(), 1.4);
        assert_eq!(app.session.doc.active_page_index(), 0);
    }

    fn capture_sidebar_text_rects(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
    ) -> (SidebarMetrics, Vec<(String, egui::Rect)>) {
        let mut metrics = SidebarMetrics::default();
        let mut rects = Vec::new();
        for _ in 0..3 {
            rects.clear();
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 800.0),
                )),
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                crate::theme::apply_light_visuals(ui.ctx());
                metrics = show_inner(app, ui);
            });
            for clipped in &out.shapes {
                if let egui::Shape::Text(text) = &clipped.shape {
                    let rect = text.galley.rect.translate(text.pos.to_vec2());
                    rects.push((text.galley.text().to_string(), rect));
                }
            }
            out.drop_without_applying_deltas();
        }
        (metrics, rects)
    }

    fn text_rect(rects: &[(String, egui::Rect)], label: &str) -> egui::Rect {
        rects
            .iter()
            .find(|(text, _)| text == label)
            .map(|(_, rect)| *rect)
            .unwrap_or_else(|| panic!("expected label {label:?} in {rects:?}"))
    }

    #[test]
    fn header_controls_align_on_standardized_two_column_grid() {
        let mut app = PaperCraftApp::default();
        let _ = app.session.execute("page.add", &json!({}));
        let _ = app.session.execute(
            "page.setBookmark",
            &json!({ "index": 0, "bookmarked": true }),
        );

        let ctx = egui::Context::default();
        let (m, rects) = capture_sidebar_text_rects(&ctx, &mut app);
        let pages_r = text_rect(&rects, "Pages");
        let count_badge_r = rects
            .iter()
            .find(|(text, rect)| text == "2" && m.pages_header_rect.contains(rect.center()))
            .map(|(_, rect)| *rect)
            .expect("expected page count badge '2' in Pages header");
        let bm_count_r = rects
            .iter()
            .find(|(text, rect)| text == "1" && m.saved_tab_rect.contains(rect.center()))
            .map(|(_, rect)| *rect)
            .expect("expected bookmark count '1' inside Saved tab");

        assert!((pages_r.center().y - count_badge_r.center().y).abs() <= 1.5);
        assert!((pages_r.center().y - m.settings_btn_rect.center().y).abs() <= 2.0);
        assert!(count_badge_r.left() > pages_r.right());
        assert!(m.settings_btn_rect.left() > count_badge_r.right() + 12.0);

        assert!((m.all_tab_rect.center().y - m.saved_tab_rect.center().y).abs() <= 1.5);
        assert!((m.all_tab_rect.center().y - m.select_btn_rect.center().y).abs() <= 1.5);
        assert!(m.all_tab_rect.top() > pages_r.bottom() + 4.0);
        assert!(m.select_btn_rect.left() >= m.saved_tab_rect.right() + 4.0);
        assert!(m.pages_header_rect.contains(bm_count_r.center()));
        assert!(m.pages_header_rect.contains(m.all_tab_rect.center()));
        assert!(m.pages_header_rect.contains(m.select_btn_rect.center()));

        // Clicking Saved tab filters to bookmarked pages; clicking All restores all pages.
        click_sidebar_pos(&ctx, &mut app, m.saved_tab_rect.center(), 0.2);
        assert!(app.view.pages_bookmarked_only);
        click_sidebar_pos(&ctx, &mut app, m.all_tab_rect.center(), 0.35);
        assert!(!app.view.pages_bookmarked_only);

        // Clicking Select button toggles multi-select mode cleanly.
        click_sidebar_pos(&ctx, &mut app, m.select_btn_rect.center(), 0.5);
        assert!(app.view.pages_select_mode);
        click_sidebar_pos(&ctx, &mut app, m.select_btn_rect.center(), 0.65);
        assert!(!app.view.pages_select_mode);
    }

    #[test]
    #[allow(clippy::cognitive_complexity)]
    fn footer_header_stepper_and_actions_never_overlap_with_many_pages() {
        let mut app = PaperCraftApp::default();
        let mut doc = papercraft_doc::Document::new(600, 800);
        for _ in 1..200 {
            doc.add_page(None, None).expect("add page");
        }
        assert!(doc.select_page(176));
        app.session.doc = Arc::new(doc);

        let ctx = egui::Context::default();
        let (m, rects) = capture_sidebar_text_rects_at(&ctx, &mut app, 0.0, 3, 0.025);
        assert!(
            !rects.iter().any(|(s, _)| s == "177/200"),
            "compact footer must not render page counter pill, got {rects:?}"
        );
        assert!(
            m.footer_rect.height() >= 40.0 && m.footer_rect.height() <= 54.0,
            "expected compact collapsed footer height, got {}",
            m.footer_rect.height()
        );

        // Secondary actions start hidden and the three-dots button sits beside the add-page split button.
        assert_eq!(m.insert_pdf_btn_rect, egui::Rect::NOTHING);
        assert!((m.remove_btn_rect.center().y - m.add_page_btn_rect.center().y).abs() <= 1.5);
        assert!(
            (m.add_page_btn_rect.center().y - m.add_page_menu_btn_rect.center().y).abs() <= 1.5
        );
        assert!(
            (m.add_page_menu_btn_rect.center().y - m.more_actions_btn_rect.center().y).abs() <= 1.5
        );
        assert!(m.remove_btn_rect.right() + 4.0 <= m.add_page_btn_rect.left());
        assert!((m.add_page_btn_rect.right() - m.add_page_menu_btn_rect.left()).abs() <= 0.5);
        assert!(m.add_page_menu_btn_rect.right() + 4.0 <= m.more_actions_btn_rect.left());
        assert!(m.footer_rect.contains(m.remove_btn_rect.center()));
        assert!(m.footer_rect.contains(m.add_page_menu_btn_rect.center()));
        assert!(m.footer_rect.contains(m.more_actions_btn_rect.center()));

        // Clicking the three-dots button smoothly expands the 4 secondary actions directly above the bottom row.
        click_sidebar_pos(&ctx, &mut app, m.more_actions_btn_rect.center(), 0.3);
        assert!(app.view.pages_footer_actions_open);
        let (m_mid, _) = capture_sidebar_text_rects_at(&ctx, &mut app, 0.38, 1, 0.025);
        assert!(
            m_mid.footer_rect.height() > m.footer_rect.height() + 2.0,
            "expected animated expansion mid-transition, got {} vs {}",
            m_mid.footer_rect.height(),
            m.footer_rect.height()
        );
        let (m_open, _) = capture_sidebar_text_rects_at(&ctx, &mut app, 0.60, 3, 0.025);
        assert!(
            m_open.footer_rect.height() >= 78.0 && m_open.footer_rect.height() <= 96.0,
            "expected expanded footer height, got {}",
            m_open.footer_rect.height()
        );

        let action_row = [
            m_open.insert_pdf_btn_rect,
            m_open.duplicate_btn_rect,
            m_open.rotate_btn_rect,
            m_open.transfer_btn_rect,
        ];
        for pair in action_row.windows(2) {
            assert!((pair[0].center().y - pair[1].center().y).abs() <= 1.5);
            assert!(pair[0].right() + 4.0 <= pair[1].left());
        }
        for r in action_row {
            assert!(m_open.footer_rect.contains(r.center()));
        }
        assert!(m_open.remove_btn_rect.top() > m_open.insert_pdf_btn_rect.bottom() + 4.0);

        let (w_before, h_before) = app.session.doc.page_dimensions(176).expect("page dims");
        click_sidebar_pos(&ctx, &mut app, m_open.rotate_btn_rect.center(), 0.75);
        let (w_after, h_after) = app.session.doc.page_dimensions(176).expect("page dims");
        assert_eq!((w_after, h_after), (h_before, w_before));

        // Clicking the three-dots button again smoothly collapses the secondary actions.
        click_sidebar_pos(&ctx, &mut app, m_open.more_actions_btn_rect.center(), 0.9);
        assert!(!app.view.pages_footer_actions_open);
        let (m_closed, _) = capture_sidebar_text_rects_at(&ctx, &mut app, 1.25, 3, 0.025);
        assert_eq!(m_closed.insert_pdf_btn_rect, egui::Rect::NOTHING);
        assert_eq!(m_closed.rotate_btn_rect, egui::Rect::NOTHING);
    }

    fn scroll_sidebar_and_capture_text_rects(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        wheel_pos: egui::Pos2,
        start_time: f64,
        delta_y: f32,
    ) -> (SidebarMetrics, Vec<(String, egui::Rect)>) {
        const WHEEL_FRAMES: usize = 6;
        const SETTLE_FRAMES: usize = 6;
        let mut metrics = SidebarMetrics::default();
        let mut rects = Vec::new();
        for step in 0..(WHEEL_FRAMES + SETTLE_FRAMES) {
            rects.clear();
            let events = if step < WHEEL_FRAMES {
                vec![
                    egui::Event::PointerMoved(wheel_pos),
                    egui::Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: egui::vec2(0.0, delta_y),
                        phase: egui::TouchPhase::Move,
                        source: egui::MouseWheelSource::Unknown,
                        modifiers: egui::Modifiers::NONE,
                    },
                ]
            } else {
                vec![egui::Event::PointerMoved(wheel_pos)]
            };
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 800.0),
                )),
                time: Some(start_time + (step as f64) * 0.025),
                events,
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                crate::theme::apply_light_visuals(ui.ctx());
                metrics = show_inner(app, ui);
            });
            for clipped in &out.shapes {
                if let egui::Shape::Text(text) = &clipped.shape {
                    let rect = text.galley.rect.translate(text.pos.to_vec2());
                    rects.push((text.galley.text().to_string(), rect));
                }
            }
            out.drop_without_applying_deltas();
        }
        (metrics, rects)
    }

    #[test]
    fn add_page_split_menu_inserts_template_custom_template_and_closes_outside() {
        let mut app = PaperCraftApp::default();
        let png = papercraft_raster::png_encode(4, 4, &[245, 238, 220, 255].repeat(16))
            .expect("encode test PNG");
        let saved_tpl = app
            .session
            .execute(
                "template.saveFromImage",
                &json!({ "name": "Cream Card", "bytes": png }),
            )
            .expect("save custom template");
        let custom_id = saved_tpl["id"]
            .as_str()
            .expect("custom template id")
            .to_string();

        let ctx = egui::Context::default();
        let (m, _) = capture_sidebar_text_rects_at(&ctx, &mut app, 0.0, 3, 0.025);

        // Open the quick-add template popover via the chevron half of the split Add Page button.
        click_sidebar_pos(&ctx, &mut app, m.add_page_menu_btn_rect.center(), 0.2);
        let (_, menu_rects) = capture_sidebar_text_rects_at(&ctx, &mut app, 0.3, 4, 0.025);
        assert!(
            menu_rects
                .iter()
                .any(|(s, _)| s == "ADD PAGE WITH TEMPLATE")
        );
        assert!(menu_rects.iter().any(|(s, _)| s == "Grid"));
        assert!(menu_rects.iter().any(|(s, _)| s == "Insert PDF Pages..."));

        let grid_r = text_rect(&menu_rects, "Grid");
        assert!(
            grid_r.bottom() <= m.footer_rect.top() + 2.0,
            "quick menu item {grid_r:?} should open above docked footer {:?}",
            m.footer_rect
        );

        // Clicking Grid inserts a Grid page after Page 1 and closes the popover.
        click_sidebar_pos(&ctx, &mut app, grid_r.center(), 0.5);
        assert_eq!(app.session.doc.page_count(), 2);
        assert_eq!(app.session.doc.active_page_index(), 1);
        assert_eq!(
            app.session.doc.paper_template,
            papercraft_doc::PaperTemplate::Grid
        );
        let (_, after_grid_rects) = capture_sidebar_text_rects_at(&ctx, &mut app, 0.6, 3, 0.025);
        assert!(
            !after_grid_rects
                .iter()
                .any(|(s, _)| s == "Insert PDF Pages...")
        );

        // Re-open menu, scroll to the bottom of the template list, verify Blank + Custom Templates,
        // and insert the custom template page.
        click_sidebar_pos(&ctx, &mut app, m.add_page_menu_btn_rect.center(), 0.8);
        let (_, custom_menu_rects) =
            scroll_sidebar_and_capture_text_rects(&ctx, &mut app, grid_r.center(), 0.9, -300.0);
        assert!(custom_menu_rects.iter().any(|(s, _)| s == "Blank"));
        assert!(custom_menu_rects.iter().any(|(s, _)| s == "Cream Card"));
        let custom_r = text_rect(&custom_menu_rects, "Cream Card");
        click_sidebar_pos(&ctx, &mut app, custom_r.center(), 1.3);
        assert_eq!(app.session.doc.page_count(), 3);
        assert_eq!(app.session.doc.active_page_index(), 2);
        assert_eq!(
            app.session.doc.custom_template_id.as_deref(),
            Some(custom_id.as_str())
        );

        // Re-open menu and click outside to close without adding a page.
        click_sidebar_pos(&ctx, &mut app, m.add_page_menu_btn_rect.center(), 1.5);
        let (_, open_again_rects) = capture_sidebar_text_rects_at(&ctx, &mut app, 1.6, 4, 0.025);
        assert!(
            open_again_rects
                .iter()
                .any(|(s, _)| s == "Insert PDF Pages...")
        );
        click_sidebar_pos(&ctx, &mut app, egui::pos2(760.0, 320.0), 1.8);
        let (_, closed_rects) = capture_sidebar_text_rects_at(&ctx, &mut app, 1.9, 3, 0.025);
        assert!(!closed_rects.iter().any(|(s, _)| s == "Insert PDF Pages..."));
        assert_eq!(app.session.doc.page_count(), 3);

        // Read-Only mode disables opening the quick-add popover.
        let _ = app
            .session
            .execute("editor.setReadOnly", &json!({ "enabled": true }));
        click_sidebar_pos(&ctx, &mut app, m.add_page_menu_btn_rect.center(), 2.1);
        let (_, ro_rects) = capture_sidebar_text_rects_at(&ctx, &mut app, 2.2, 3, 0.025);
        assert!(!ro_rects.iter().any(|(s, _)| s == "Insert PDF Pages..."));
    }

    #[test]
    fn pages_sidebar_omits_dashed_pdf_dropzone_and_keeps_footer_actions() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let mut app = PaperCraftApp::default();
        let pick_calls = Arc::new(AtomicUsize::new(0));
        let pick_calls_hook = Arc::clone(&pick_calls);
        app.hooks.pick_open_file = Some(Box::new(move |_| {
            pick_calls_hook.fetch_add(1, Ordering::SeqCst);
            None
        }));

        let ctx = egui::Context::default();
        let (m, rects) = capture_sidebar_text_rects_at(&ctx, &mut app, 0.0, 3, 0.025);
        assert!(
            !rects
                .iter()
                .any(|(s, _)| s == "Drop a PDF here or add a new sheet below."),
            "dashed PDF dropzone card must stay removed from Pages sidebar"
        );
        assert_eq!(m.insert_pdf_btn_rect, egui::Rect::NOTHING);
        assert!(m.more_actions_btn_rect.is_positive());
        assert!(m.add_page_btn_rect.is_positive());

        // Reveal secondary footer actions and verify Import PDF button triggers PDF import.
        click_sidebar_pos(&ctx, &mut app, m.more_actions_btn_rect.center(), 0.15);
        let (m_open, _) = capture_sidebar_text_rects_at(&ctx, &mut app, 0.42, 3, 0.025);
        assert!(m_open.insert_pdf_btn_rect.is_positive());
        click_sidebar_pos(&ctx, &mut app, m_open.insert_pdf_btn_rect.center(), 0.55);
        assert_eq!(pick_calls.load(Ordering::SeqCst), 1);
        assert_eq!(
            app.view.pdf_import_target,
            crate::PdfImportTarget::InsertIntoActive
        );

        // Footer Add sheet button still appends a new page.
        click_sidebar_pos(&ctx, &mut app, m_open.add_page_btn_rect.center(), 0.75);
        assert_eq!(app.session.doc.page_count(), 2);
    }

    #[test]
    fn footer_omits_page_info_block_and_keeps_only_action_controls() {
        let mut app = PaperCraftApp::default();
        let ctx = egui::Context::default();
        let (m, rects) = capture_sidebar_text_rects_at(&ctx, &mut app, 0.0, 3, 0.025);
        assert!(
            !rects
                .iter()
                .any(|(s, _)| s == "Ruled (Narrow) · Pure White" || s == "1/1"),
            "footer must omit page counter and paper summary info block, got {rects:?}"
        );
        assert!(m.more_actions_btn_rect.is_positive());
        assert!(m.footer_rect.height() < 55.0);
    }

    #[test]
    fn batch_selection_footer_replaces_single_page_actions_and_respects_filter() {
        let mut app = PaperCraftApp::default();
        for _ in 0..4 {
            let _ = app.session.execute("page.add", &json!({}));
        }
        let _ = app.session.execute(
            "page.setBookmark",
            &json!({ "index": 1, "bookmarked": true }),
        );
        let _ = app.session.execute(
            "page.setBookmark",
            &json!({ "index": 3, "bookmarked": true }),
        );

        let ctx = egui::Context::default();
        let (m0, _) = capture_sidebar_text_rects(&ctx, &mut app);
        click_sidebar_pos(&ctx, &mut app, m0.select_btn_rect.center(), 0.2);
        assert!(app.view.pages_select_mode);

        let (m_sel, sel_rects) = capture_sidebar_text_rects(&ctx, &mut app);
        assert_eq!(m_sel.add_page_btn_rect, egui::Rect::NOTHING);
        assert_eq!(m_sel.insert_pdf_btn_rect, egui::Rect::NOTHING);

        let sel_count_r = text_rect(&sel_rects, "0 selected");
        let all_r = text_rect(&sel_rects, "All");
        let clear_r = text_rect(&sel_rects, "Clear");
        let rem_r = text_rect(&sel_rects, "Remove Selected");

        assert!((sel_count_r.center().y - all_r.center().y).abs() <= 1.5);
        assert!((all_r.center().y - clear_r.center().y).abs() <= 1.5);
        let batch_row = [
            m_sel.batch_dup_btn_rect,
            m_sel.batch_rotate_btn_rect,
            m_sel.batch_transfer_btn_rect,
            m_sel.batch_export_btn_rect,
        ];
        for pair in batch_row.windows(2) {
            assert!((pair[0].center().y - pair[1].center().y).abs() <= 1.5);
            assert!(pair[0].right() + 4.0 <= pair[1].left());
        }
        assert!(rem_r.top() > m_sel.batch_transfer_btn_rect.bottom() + 4.0);
        assert!(m_sel.footer_rect.contains(rem_r.center()));

        // Filter to bookmarked pages and click All: selects only the 2 visible bookmarked pages.
        click_sidebar_pos(&ctx, &mut app, m_sel.saved_tab_rect.center(), 0.4);
        assert!(app.view.pages_bookmarked_only);
        click_sidebar_pos(&ctx, &mut app, all_r.center(), 0.6);
        assert_eq!(app.view.selected_page_indices, vec![1, 3]);

        let (_, two_sel_rects) = capture_sidebar_text_rects(&ctx, &mut app);
        assert!(two_sel_rects.iter().any(|(s, _)| s == "Remove 2 Pages"));

        let clear_after_r = text_rect(&two_sel_rects, "Clear");
        click_sidebar_pos(&ctx, &mut app, clear_after_r.center(), 0.8);
        assert!(app.view.selected_page_indices.is_empty());

        click_sidebar_pos(&ctx, &mut app, m_sel.select_btn_rect.center(), 1.0);
        assert!(!app.view.pages_select_mode);
        let (m_normal, _) = capture_sidebar_text_rects(&ctx, &mut app);
        assert!(m_normal.add_page_btn_rect.is_positive());
    }

    fn setup_three_page_reorder_app() -> (PaperCraftApp, egui::Context) {
        use papercraft_doc::PaperTemplate;

        let mut app = PaperCraftApp::default();
        let _ = app
            .session
            .execute("page.add", &json!({ "template": PaperTemplate::Grid }));
        let _ = app
            .session
            .execute("page.add", &json!({ "template": PaperTemplate::Blank }));
        let _ = app.session.execute("page.select", &json!({ "index": 0 }));
        (app, egui::Context::default())
    }

    fn page_templates(app: &PaperCraftApp) -> Vec<papercraft_doc::PaperTemplate> {
        (0..app.session.doc.page_count())
            .filter_map(|i| app.session.doc.with_resolved_page(i, |p| p.paper_template))
            .collect()
    }

    fn run_sidebar_modal_step(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        time: f64,
        events: Vec<egui::Event>,
    ) -> (SidebarMetrics, Vec<(String, egui::Rect)>) {
        let mut metrics = SidebarMetrics::default();
        let mut rects = Vec::new();
        let out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 800.0),
                )),
                time: Some(time),
                events,
                ..Default::default()
            },
            |ui| {
                crate::theme::apply_light_visuals(ui.ctx());
                metrics = show_inner(app, ui);
                modal::show(app, ui);
            },
        );
        fn collect(shape: &egui::Shape, out: &mut Vec<(String, egui::Rect)>) {
            match shape {
                egui::Shape::Text(text) => {
                    let r = text.galley.rect.translate(text.pos.to_vec2());
                    out.push((text.galley.text().to_string(), r));
                }
                egui::Shape::Vec(items) => {
                    for item in items {
                        collect(item, out);
                    }
                }
                _ => {}
            }
        }
        for clipped in &out.shapes {
            collect(&clipped.shape, &mut rects);
        }
        out.drop_without_applying_deltas();
        (metrics, rects)
    }

    fn click_sidebar_modal_pos(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        pos: egui::Pos2,
        t0: f64,
    ) {
        run_sidebar_modal_step(
            ctx,
            app,
            t0,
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
        run_sidebar_modal_step(
            ctx,
            app,
            t0 + 0.02,
            vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
    }

    fn settle_sidebar_modal(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        t0: f64,
    ) -> (SidebarMetrics, Vec<(String, egui::Rect)>) {
        let mut last = (SidebarMetrics::default(), Vec::new());
        for f in 1..=10 {
            last = run_sidebar_modal_step(ctx, app, t0 + f as f64 * 0.03, vec![]);
        }
        last
    }

    fn drag_sidebar_tile(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        from: egui::Pos2,
        to: egui::Pos2,
        t0: f64,
    ) {
        run_sidebar_modal_step(
            ctx,
            app,
            t0,
            vec![
                egui::Event::PointerMoved(from),
                egui::Event::PointerButton {
                    pos: from,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        run_sidebar_modal_step(ctx, app, t0 + 0.02, vec![egui::Event::PointerMoved(to)]);
        run_sidebar_modal_step(
            ctx,
            app,
            t0 + 0.04,
            vec![
                egui::Event::PointerMoved(to),
                egui::Event::PointerButton {
                    pos: to,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
    }

    #[test]
    fn dragging_page_tile_outside_selection_mode_does_not_reorder() {
        use papercraft_doc::PaperTemplate;

        let (mut app, ctx) = setup_three_page_reorder_app();
        let mut rects = Vec::new();
        for f in 0..4 {
            rects = run_sidebar_modal_step(&ctx, &mut app, f as f64 * 0.02, vec![]).1;
        }
        let p1_label = text_rect(&rects, "Page 1");
        let p3_label = text_rect(&rects, "Page 3");
        let p1_drag = egui::pos2(p1_label.center().x, p1_label.top() - 28.0);
        let p3_drop = egui::pos2(p3_label.center().x, p3_label.top() - 28.0);

        assert!(!app.view.pages_select_mode);
        drag_sidebar_tile(&ctx, &mut app, p1_drag, p3_drop, 0.10);
        assert_eq!(app.view.pages_drag_source, None);
        assert_eq!(app.view.active_modal, None);
        assert_eq!(app.view.pending_page_reorder, None);
        assert_eq!(
            page_templates(&app),
            vec![
                PaperTemplate::RuledNarrow,
                PaperTemplate::Grid,
                PaperTemplate::Blank
            ]
        );
    }

    #[test]
    fn dragging_page_tile_requires_confirmation_modal_before_reordering() {
        use papercraft_doc::PaperTemplate;

        let (mut app, ctx) = setup_three_page_reorder_app();
        assert_eq!(
            page_templates(&app),
            vec![
                PaperTemplate::RuledNarrow,
                PaperTemplate::Grid,
                PaperTemplate::Blank
            ]
        );

        let mut m0 = SidebarMetrics::default();
        for f in 0..4 {
            m0 = run_sidebar_modal_step(&ctx, &mut app, f as f64 * 0.02, vec![]).0;
        }

        // Enter selection mode via the Select button: drag-and-drop reorder is now enabled.
        click_sidebar_modal_pos(&ctx, &mut app, m0.select_btn_rect.center(), 0.20);
        assert!(app.view.pages_select_mode);
        let rects = settle_sidebar_modal(&ctx, &mut app, 0.24).1;
        assert!(
            rects
                .iter()
                .any(|(s, _)| s == "Click to select, or drag to reorder.")
        );

        let p1_label = text_rect(&rects, "Page 1");
        let p2_label = text_rect(&rects, "Page 2");
        let p3_label = text_rect(&rects, "Page 3");
        let p1_drag = egui::pos2(p1_label.center().x, p1_label.top() - 28.0);
        let p2_click = egui::pos2(p2_label.center().x, p2_label.top() - 28.0);
        let p3_drop = egui::pos2(p3_label.center().x, p3_label.top() - 28.0);

        // Clicking thumbnails in selection mode still selects pages normally.
        click_sidebar_modal_pos(&ctx, &mut app, p1_drag, 0.60);
        click_sidebar_modal_pos(&ctx, &mut app, p2_click, 0.66);
        assert_eq!(app.view.selected_page_indices, vec![0, 1]);

        // Dropping back onto the same page tile must NOT open the confirmation modal.
        let p1_same = egui::pos2(p1_drag.x + 12.0, p1_drag.y);
        drag_sidebar_tile(&ctx, &mut app, p1_drag, p1_same, 0.72);
        assert_eq!(app.view.active_modal, None);
        assert_eq!(app.view.pending_page_reorder, None);
        assert_eq!(app.view.selected_page_indices, vec![0, 1]);

        // Dragging Page 1 onto Page 3 opens ConfirmReorderPage without mutating order yet.
        drag_sidebar_tile(&ctx, &mut app, p1_drag, p3_drop, 0.80);
        assert_eq!(app.view.active_modal, Some(ActiveModal::ConfirmReorderPage));
        assert_eq!(
            app.view.pending_page_reorder,
            Some(crate::PendingPageReorder {
                notebook_index: 0,
                from: 0,
                to: 2,
            })
        );
        assert_eq!(
            page_templates(&app),
            vec![
                PaperTemplate::RuledNarrow,
                PaperTemplate::Grid,
                PaperTemplate::Blank
            ]
        );

        // Cancel leaves order and selected indices unchanged.
        let rects = settle_sidebar_modal(&ctx, &mut app, 0.86).1;
        click_sidebar_modal_pos(&ctx, &mut app, text_rect(&rects, "Cancel").center(), 1.20);
        settle_sidebar_modal(&ctx, &mut app, 1.24);
        assert_eq!(app.view.active_modal, None);
        assert_eq!(app.view.pending_page_reorder, None);
        assert_eq!(app.view.selected_page_indices, vec![0, 1]);
        assert_eq!(
            page_templates(&app),
            vec![
                PaperTemplate::RuledNarrow,
                PaperTemplate::Grid,
                PaperTemplate::Blank
            ]
        );

        // Drag again and confirm with "Move Page" -> reorders pages and remaps selection.
        drag_sidebar_tile(&ctx, &mut app, p1_drag, p3_drop, 1.60);
        assert_eq!(app.view.active_modal, Some(ActiveModal::ConfirmReorderPage));
        let rects = settle_sidebar_modal(&ctx, &mut app, 1.66).1;
        click_sidebar_modal_pos(
            &ctx,
            &mut app,
            text_rect(&rects, "Move Page").center(),
            2.00,
        );
        settle_sidebar_modal(&ctx, &mut app, 2.04);
        assert_eq!(app.view.active_modal, None);
        assert_eq!(app.view.pending_page_reorder, None);
        assert!(app.view.pages_select_mode);
        assert_eq!(app.view.selected_page_indices, vec![2, 0]);
        assert_eq!(
            page_templates(&app),
            vec![
                PaperTemplate::Grid,
                PaperTemplate::Blank,
                PaperTemplate::RuledNarrow
            ]
        );
    }

    #[test]
    fn clicking_page_reorder_arrows_requires_confirmation_modal_before_reordering() {
        use papercraft_doc::PaperTemplate;

        let (mut app, ctx) = setup_three_page_reorder_app();
        let mut m_arrow = SidebarMetrics::default();
        for f in 0..4 {
            m_arrow = run_sidebar_modal_step(&ctx, &mut app, f as f64 * 0.02, vec![]).0;
        }
        let move_down_pt = egui::pos2(
            m_arrow.first_bookmark_rect.left() - 9.5,
            m_arrow.first_bookmark_rect.center().y,
        );
        click_sidebar_modal_pos(&ctx, &mut app, move_down_pt, 0.20);
        assert_eq!(app.view.active_modal, Some(ActiveModal::ConfirmReorderPage));
        assert_eq!(
            app.view.pending_page_reorder,
            Some(crate::PendingPageReorder {
                notebook_index: 0,
                from: 0,
                to: 1,
            })
        );
        assert_eq!(
            page_templates(&app),
            vec![
                PaperTemplate::RuledNarrow,
                PaperTemplate::Grid,
                PaperTemplate::Blank
            ]
        );

        // Cancel keeps page order unchanged.
        let rects = settle_sidebar_modal(&ctx, &mut app, 0.22).1;
        click_sidebar_modal_pos(&ctx, &mut app, text_rect(&rects, "Cancel").center(), 0.60);
        settle_sidebar_modal(&ctx, &mut app, 0.62);
        assert_eq!(app.view.active_modal, None);
        assert_eq!(
            page_templates(&app),
            vec![
                PaperTemplate::RuledNarrow,
                PaperTemplate::Grid,
                PaperTemplate::Blank
            ]
        );

        // Click MoveDown again and confirm via "Move Page".
        click_sidebar_modal_pos(&ctx, &mut app, move_down_pt, 1.00);
        assert_eq!(app.view.active_modal, Some(ActiveModal::ConfirmReorderPage));
        let rects_confirm = settle_sidebar_modal(&ctx, &mut app, 1.02).1;
        click_sidebar_modal_pos(
            &ctx,
            &mut app,
            text_rect(&rects_confirm, "Move Page").center(),
            1.40,
        );
        settle_sidebar_modal(&ctx, &mut app, 1.42);
        assert_eq!(app.view.active_modal, None);
        assert_eq!(app.view.pending_page_reorder, None);
        assert_eq!(
            page_templates(&app),
            vec![
                PaperTemplate::Grid,
                PaperTemplate::RuledNarrow,
                PaperTemplate::Blank
            ]
        );
    }

    #[test]
    fn selection_mode_shows_reorder_arrows_on_all_pages_for_click_to_move() {
        use papercraft_doc::PaperTemplate;

        let (mut app, ctx) = setup_three_page_reorder_app();
        // Make Page 3 (index 2) active so Page 1 (index 0) is inactive.
        let _ = app.session.execute("page.select", &json!({ "index": 2 }));
        let mut m = SidebarMetrics::default();
        for f in 0..4 {
            m = run_sidebar_modal_step(&ctx, &mut app, f as f64 * 0.02, vec![]).0;
        }
        let p1_move_down_pt = egui::pos2(
            m.first_bookmark_rect.left() - 9.5,
            m.first_bookmark_rect.center().y,
        );

        // Outside selection mode, inactive Page 1 does not show move arrows.
        assert!(!app.view.pages_select_mode);
        click_sidebar_modal_pos(&ctx, &mut app, p1_move_down_pt, 0.20);
        assert_eq!(app.view.active_modal, None);
        assert_eq!(app.view.pending_page_reorder, None);

        // Enter selection mode: inactive Page 1 now exposes its MoveDown arrow.
        app.view.pages_select_mode = true;
        app.view.selected_page_indices = vec![0];
        let m_sel = settle_sidebar_modal(&ctx, &mut app, 0.30).0;
        let p1_sel_move_down_pt = egui::pos2(
            m_sel.first_bookmark_rect.left() - 9.5,
            m_sel.first_bookmark_rect.center().y,
        );
        click_sidebar_modal_pos(&ctx, &mut app, p1_sel_move_down_pt, 0.70);
        assert_eq!(app.view.active_modal, Some(ActiveModal::ConfirmReorderPage));
        assert_eq!(
            app.view.pending_page_reorder,
            Some(crate::PendingPageReorder {
                notebook_index: 0,
                from: 0,
                to: 1,
            })
        );
        // Clicking the arrow must not toggle selection on Page 1.
        assert_eq!(app.view.selected_page_indices, vec![0]);

        let rects_confirm = settle_sidebar_modal(&ctx, &mut app, 0.74).1;
        click_sidebar_modal_pos(
            &ctx,
            &mut app,
            text_rect(&rects_confirm, "Move Page").center(),
            1.10,
        );
        settle_sidebar_modal(&ctx, &mut app, 1.14);
        assert_eq!(app.view.active_modal, None);
        assert_eq!(app.view.selected_page_indices, vec![1]);
        assert_eq!(
            page_templates(&app),
            vec![
                PaperTemplate::Grid,
                PaperTemplate::RuledNarrow,
                PaperTemplate::Blank
            ]
        );

        // Now switch active to Page 1 (index 0) and click MoveUp on inactive Page 3 (index 2).
        let _ = app.session.execute("page.select", &json!({ "index": 0 }));
        let (m_p3, rects_p3) = settle_sidebar_modal(&ctx, &mut app, 1.50);
        let p3_label = text_rect(&rects_p3, "Page 3");
        let p3_move_up_pt = egui::pos2(m_p3.first_bookmark_rect.left() - 9.5, p3_label.center().y);
        click_sidebar_modal_pos(&ctx, &mut app, p3_move_up_pt, 1.90);
        assert_eq!(app.view.active_modal, Some(ActiveModal::ConfirmReorderPage));
        assert_eq!(
            app.view.pending_page_reorder,
            Some(crate::PendingPageReorder {
                notebook_index: 0,
                from: 2,
                to: 1,
            })
        );
    }

    fn count_line_shapes_in_rect(shape: &egui::Shape, region: egui::Rect) -> usize {
        match shape {
            egui::Shape::Path(path) => {
                usize::from(path.points.iter().any(|pt| region.contains(*pt)))
            }
            egui::Shape::LineSegment { points, .. } => {
                usize::from(points.iter().any(|pt| region.contains(*pt)))
            }
            egui::Shape::Vec(items) => items
                .iter()
                .map(|s| count_line_shapes_in_rect(s, region))
                .sum(),
            _ => 0,
        }
    }

    fn run_sidebar_drag_capture(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        time: f64,
        events: Vec<egui::Event>,
    ) -> (Vec<(String, egui::Rect)>, Vec<egui::epaint::ClippedShape>) {
        let mut rects = Vec::new();
        let out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 800.0),
                )),
                time: Some(time),
                events,
                ..Default::default()
            },
            |ui| {
                crate::theme::apply_visuals(ui.ctx(), app.session.prefs.theme);
                let _ = show_inner(app, ui);
                modal::show(app, ui);
            },
        );
        fn collect(shape: &egui::Shape, out: &mut Vec<(String, egui::Rect)>) {
            match shape {
                egui::Shape::Text(text) => {
                    let r = text.galley.rect.translate(text.pos.to_vec2());
                    out.push((text.galley.text().to_string(), r));
                }
                egui::Shape::Vec(items) => {
                    for item in items {
                        collect(item, out);
                    }
                }
                _ => {}
            }
        }
        for clipped in &out.shapes {
            collect(&clipped.shape, &mut rects);
        }
        let shapes = out.shapes.clone();
        out.drop_without_applying_deltas();
        (rects, shapes)
    }

    #[test]
    fn dragging_page_renders_floating_page_preview_that_follows_pointer() {
        let (mut app, ctx) = setup_three_page_reorder_app();
        app.view.pages_select_mode = true;
        // Add a visible stroke to Page 1 so the floating preview renders actual page ink.
        app.session
            .execute(
                "stroke.draw",
                &json!({
                    "points": [
                        { "x": 120.0, "y": 240.0, "pressure": 0.8 },
                        { "x": 980.0, "y": 1160.0, "pressure": 0.8 }
                    ]
                }),
            )
            .expect("draw stroke on Page 1");

        let mut rects = Vec::new();
        for f in 0..4 {
            rects = run_sidebar_drag_capture(&ctx, &mut app, f as f64 * 0.02, vec![]).0;
        }
        let p1_label = text_rect(&rects, "Page 1");
        let p3_label = text_rect(&rects, "Page 3");
        let p1_drag = egui::pos2(p1_label.center().x, p1_label.top() - 28.0);
        let p3_drop = egui::pos2(p3_label.center().x, p3_label.top() - 28.0);

        // Press and move slightly on Page 1 to start dragging.
        run_sidebar_drag_capture(
            &ctx,
            &mut app,
            0.20,
            vec![
                egui::Event::PointerMoved(p1_drag),
                egui::Event::PointerButton {
                    pos: p1_drag,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        let drag_pos_1 = egui::pos2(p1_drag.x + 12.0, p1_drag.y + 4.0);
        let (rects_1, shapes_1) = run_sidebar_drag_capture(
            &ctx,
            &mut app,
            0.22,
            vec![egui::Event::PointerMoved(drag_pos_1)],
        );
        assert_eq!(app.view.pages_drag_source, Some(0));
        let drop_hint_1 = text_rect(&rects_1, "Drop on page");
        assert!(
            drop_hint_1.left() >= drag_pos_1.x + 10.0 && drop_hint_1.top() > drag_pos_1.y + 90.0,
            "floating ghost caption {drop_hint_1:?} should follow near pointer {drag_pos_1:?}"
        );
        // Floating sheet above the caption contains painted lines (ruling + stroke).
        let ghost_sheet_zone = egui::Rect::from_min_max(
            egui::pos2(drag_pos_1.x + 10.0, drag_pos_1.y + 10.0),
            egui::pos2(drop_hint_1.right() + 40.0, drop_hint_1.top()),
        );
        let line_count: usize = shapes_1
            .iter()
            .map(|c| count_line_shapes_in_rect(&c.shape, ghost_sheet_zone))
            .sum();
        assert!(
            line_count > 0,
            "expected miniature paper/stroke lines inside floating page area {ghost_sheet_zone:?}"
        );

        // Drag onto open canvas area outside sidebar: floating preview moves along with pointer.
        let drag_pos_2 = egui::pos2(420.0, 260.0);
        let (rects_2, _) = run_sidebar_drag_capture(
            &ctx,
            &mut app,
            0.24,
            vec![egui::Event::PointerMoved(drag_pos_2)],
        );
        let drop_hint_2 = text_rect(&rects_2, "Drop on page");
        assert!(
            (drop_hint_2.left() - (drag_pos_2.x + 20.0)).abs() < 16.0,
            "floating preview {drop_hint_2:?} did not track pointer to {drag_pos_2:?}"
        );
        let floating_p1 = rects_2
            .iter()
            .filter(|(label, _)| label == "Page 1")
            .map(|(_, rect)| *rect)
            .find(|rect| rect.left() > DEFAULT_SIDEBAR_WIDTH)
            .expect("floating Page 1 badge outside sidebar");
        assert!(floating_p1.left() > drag_pos_2.x);

        // Hover over Page 3 while still dragging (dark theme also renders cleanly): caption shows destination.
        app.session.prefs.theme = papercraft_doc::UiTheme::Dark;
        let (rects_3, _) = run_sidebar_drag_capture(
            &ctx,
            &mut app,
            0.26,
            vec![egui::Event::PointerMoved(p3_drop)],
        );
        let move_hint = text_rect(&rects_3, "Move to Pos 3");
        assert!(move_hint.left() >= p3_drop.x + 10.0);
        assert!(!rects_3.iter().any(|(s, _)| s == "Drop on page"));

        // Release on Page 3 opens confirmation modal and clears floating preview.
        let (rects_done, _) = run_sidebar_drag_capture(
            &ctx,
            &mut app,
            0.28,
            vec![
                egui::Event::PointerMoved(p3_drop),
                egui::Event::PointerButton {
                    pos: p3_drop,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        assert_eq!(app.view.pages_drag_source, None);
        assert_eq!(app.view.active_modal, Some(ActiveModal::ConfirmReorderPage));
        assert!(!rects_done.iter().any(|(s, _)| s == "Move to Pos 3"));
        assert!(!rects_done.iter().any(|(s, _)| s == "Drop on page"));
    }

    #[test]
    fn pressing_escape_cancels_page_drag_and_hides_floating_preview() {
        let (mut app, ctx) = setup_three_page_reorder_app();
        app.view.pages_select_mode = true;
        let mut rects = Vec::new();
        for f in 0..4 {
            rects = run_sidebar_drag_capture(&ctx, &mut app, f as f64 * 0.02, vec![]).0;
        }
        let p1_label = text_rect(&rects, "Page 1");
        let p3_label = text_rect(&rects, "Page 3");
        let p1_drag = egui::pos2(p1_label.center().x, p1_label.top() - 28.0);
        let p3_drop = egui::pos2(p3_label.center().x, p3_label.top() - 28.0);

        run_sidebar_drag_capture(
            &ctx,
            &mut app,
            0.20,
            vec![
                egui::Event::PointerMoved(p1_drag),
                egui::Event::PointerButton {
                    pos: p1_drag,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        let (rects_dragging, _) = run_sidebar_drag_capture(
            &ctx,
            &mut app,
            0.22,
            vec![egui::Event::PointerMoved(egui::pos2(
                p1_drag.x + 12.0,
                p1_drag.y,
            ))],
        );
        assert_eq!(app.view.pages_drag_source, Some(0));
        assert!(rects_dragging.iter().any(|(s, _)| s == "Drop on page"));

        // Escape aborts drag immediately.
        let (rects_esc, _) = run_sidebar_drag_capture(
            &ctx,
            &mut app,
            0.24,
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert_eq!(app.view.pages_drag_source, None);
        assert!(!rects_esc.iter().any(|(s, _)| s == "Drop on page"));

        // Moving to Page 3 and releasing after Escape does NOT trigger reorder.
        run_sidebar_drag_capture(
            &ctx,
            &mut app,
            0.26,
            vec![
                egui::Event::PointerMoved(p3_drop),
                egui::Event::PointerButton {
                    pos: p3_drop,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        assert_eq!(app.view.active_modal, None);
        assert_eq!(app.view.pending_page_reorder, None);

        // Read-only mode blocks drag reorder even while selection mode is active.
        let _ = app
            .session
            .execute("editor.setReadOnly", &json!({ "enabled": true }));
        drag_sidebar_tile(&ctx, &mut app, p1_drag, p3_drop, 0.34);
        assert_eq!(app.view.pages_drag_source, None);
        assert_eq!(app.view.active_modal, None);
        assert_eq!(app.view.pending_page_reorder, None);
    }

    #[test]
    fn clamp_ghost_pos_keeps_floating_preview_within_screen_and_handles_tiny_bounds() {
        let screen = egui::Rect::from_min_max(egui::pos2(8.0, 8.0), egui::pos2(1272.0, 792.0));
        let size = egui::vec2(100.0, 160.0);

        let inside = clamp_ghost_pos(egui::pos2(200.0, 300.0), size, screen);
        assert_eq!(inside, egui::pos2(200.0, 300.0));

        let clipped = clamp_ghost_pos(egui::pos2(1240.0, 760.0), size, screen);
        assert_eq!(clipped, egui::pos2(1172.0, 632.0));

        // Tiny / inverted screen rect never panics.
        let tiny = egui::Rect::from_min_size(egui::pos2(8.0, 8.0), egui::vec2(20.0, 20.0));
        let clamped_tiny = clamp_ghost_pos(egui::pos2(50.0, 50.0), size, tiny);
        assert_eq!(clamped_tiny, egui::pos2(8.0, 8.0));

        let empty = egui::Rect::NOTHING;
        let fallback = clamp_ghost_pos(egui::pos2(40.0, 50.0), size, empty);
        assert_eq!(fallback, egui::pos2(40.0, 50.0));
    }

    #[test]
    fn thumbnail_decimation_reduces_dense_points_and_highlighter_avoids_joint_overdraw() {
        let mut pts = Vec::with_capacity(400);
        for i in 0..400 {
            let mut s = papercraft_doc::StrokeSample::from_xy_pressure(
                100.0 + (i as f64) * 2.0,
                300.0 + ((i as f64) * 0.2).sin() * 20.0,
                0.7,
            );
            s.time_ms = i as f64;
            pts.push(s);
        }
        let mut doc = papercraft_doc::Document::default();
        let hl_pen = papercraft_doc::PenSettings {
            kind: PenKind::Highlighter,
            size: 18.0,
            color: papercraft_color::Color::from_rgba8(250, 210, 40, 255),
            ..papercraft_doc::PenSettings::default()
        };
        let bounds = papercraft_doc::compute_stroke_bounds(&pts, hl_pen.size);
        let pts_arc = Arc::new(pts);
        doc.strokes.push(Arc::new(InkStroke {
            id: papercraft_doc::StrokeId(1),
            pen: hl_pen,
            raw_points: Arc::clone(&pts_arc),
            smoothed_points: pts_arc,
            bounds,
            z_order: 0,
            group_id: 0,
        }));
        let sheet_size = egui::vec2(100.0, 140.0);
        doc.with_resolved_page(0, |page| {
            let built =
                build_thumbnail_strokes(sheet_size, page, papercraft_doc::UiTheme::Light, true);
            assert_eq!(built.len(), 1);
            assert!(built[0].pts.len() < 120);
            assert!(built[0].is_highlighter);
            let max_expected_alpha = built[0].color.a();
            let img = rasterize_thumbnail_strokes_image(sheet_size, &built);
            assert_eq!(img.size, [200, 280]);
            let max_px_alpha = img.pixels.iter().map(|c| c.a()).max().unwrap_or(0);
            assert!(max_px_alpha > 0);
            assert!(max_px_alpha <= max_expected_alpha);
        });
    }

    #[test]
    fn thumbnail_rasterizer_draws_shapes_and_micro_text_into_texture_image() {
        let mut doc = papercraft_doc::Document::default();
        doc.shapes.push(Arc::new(papercraft_doc::GeometricShape {
            kind: papercraft_doc::ShapeKind::Polygon,
            x1: 120.0,
            y1: 160.0,
            x2: 420.0,
            y2: 460.0,
            angle_degrees: 0.0,
            curve: 12.0,
            color: papercraft_color::Color::from_rgba8(200, 40, 40, 255),
            width: 3.0,
            fill_color: Some(papercraft_color::Color::from_rgba8(240, 120, 120, 128)),
            line_style: papercraft_doc::ShapeLineStyle::Dashed,
            points: vec![
                papercraft_geom::Point::new(120.0, 160.0),
                papercraft_geom::Point::new(420.0, 160.0),
                papercraft_geom::Point::new(420.0, 460.0),
                papercraft_geom::Point::new(120.0, 460.0),
            ],
            open: false,
            is_highlighter: false,
            z_order: 0,
            group_id: 0,
        }));
        doc.texts.push(Arc::new(papercraft_doc::TextItem {
            text: "Small dense note body that renders directly into thumbnail raster".into(),
            x: 80.0,
            y: 80.0,
            size: 12.0,
            color: papercraft_color::Color::BLACK,
            font: papercraft_doc::TextFont::Sans,
            font_family: None,
            line_spacing: 1.2,
            letter_spacing: 0.0,
            angle_degrees: 0.0,
            max_width: Some(300.0),
            alignment: papercraft_doc::TextAlignment::Left,
            spans: Vec::new(),
            link_url: None,
            z_order: 0,
            group_id: 0,
            sticky_note: None,
        }));
        let ctx = egui::Context::default();
        let mut img_opt = None;
        let mut overlay_count = 0usize;
        let raw = egui::RawInput::default();
        let out = ctx.run_ui(raw, |_ui| {
            let rect = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(100.0, 140.0));
            doc.with_resolved_page(0, |page| {
                let (img, shapes) = build_thumbnail_foreground_assets(
                    rect.size(),
                    page,
                    papercraft_doc::UiTheme::Light,
                    true,
                    &std::collections::HashSet::new(),
                );
                img_opt = img;
                overlay_count = shapes.len();
            });
        });
        out.drop_without_applying_deltas();
        assert_eq!(overlay_count, 0);
        assert!(
            img_opt.is_some(),
            "expected rasterized foreground thumbnail image"
        );
        if let Some(img) = img_opt {
            assert!(img.pixels.iter().any(|p| p.a() > 0));
        }
    }

    #[test]
    fn thumbnail_preview_renders_large_emoji_proportionally_in_color() {
        let mut app = PaperCraftApp::default();
        app.session
            .execute(
                "text.insert",
                &json!({
                    "x": 60.0,
                    "y": 140.0,
                    "text": "😃",
                    "size": 686.51,
                    "font": "Sans",
                }),
            )
            .unwrap();
        let sheet_rect =
            egui::Rect::from_min_size(egui::pos2(10.0, 20.0), egui::vec2(100.0, 140.0));
        let expected_scale = (sheet_rect.width() / app.session.doc.width.max(1) as f32)
            .min(sheet_rect.height() / app.session.doc.height.max(1) as f32);
        let expected_font_size = 686.51 * expected_scale;

        let ctx = egui::Context::default();
        ctx.run_ui(egui::RawInput::default(), |ui| {
            app.install_rich_fonts_if_needed(ui.ctx());
        })
        .drop_without_applying_deltas();

        let mut emitted = Vec::new();
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(400.0, 400.0),
                )),
                ..Default::default()
            },
            |ui| {
                app.session.doc.with_resolved_page(0, |page| {
                    paint_thumbnail_foreground_cached(
                        ui,
                        sheet_rect,
                        ThumbForegroundTarget {
                            page,
                            notebook_idx: 0,
                            page_idx: 0,
                            scope: "test_emoji_thumb",
                            theme: papercraft_doc::UiTheme::Light,
                            auto_contrast: false,
                            defer_rebuild: false,
                            frame_counter: 1,
                            clip_radii: [3.5; 4],
                        },
                    );
                });
            },
        );
        for c in std::mem::take(&mut out.shapes) {
            if let egui::Shape::Text(ts) = c.shape {
                emitted.push(ts);
            }
        }
        out.drop_without_applying_deltas();

        let emoji_ts = emitted
            .iter()
            .find(|ts| ts.galley.text() == "😃")
            .expect("expected emoji TextShape in page thumbnail preview");
        assert!(
            emoji_ts
                .galley
                .rows
                .iter()
                .flat_map(|r| &r.row.glyphs)
                .any(|g| g.is_color),
            "thumbnail emoji must retain color glyph presentation"
        );
        assert!(
            emoji_ts.galley.size().y >= expected_font_size * 0.7,
            "thumbnail emoji must scale proportionally (expected ~{expected_font_size:.1} pt), got {:?}",
            emoji_ts.galley.size()
        );
    }

    #[test]
    fn shift_click_preserves_selection_sequence_and_right_click_export_opens_export_modal() {
        let mut app = PaperCraftApp::default();
        let _ = app.session.execute("page.add", &json!({}));
        let _ = app.session.execute("page.add", &json!({}));
        let _ = app.session.execute("page.select", &json!({ "index": 0 }));
        let ctx = egui::Context::default();

        let send_sidebar_btn = |ctx: &egui::Context,
                                app: &mut PaperCraftApp,
                                pos: egui::Pos2,
                                time: f64,
                                button: egui::PointerButton,
                                modifiers: egui::Modifiers| {
            for pressed in [true, false] {
                let raw = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280.0, 800.0),
                    )),
                    time: Some(time + if pressed { 0.0 } else { 0.03 }),
                    events: vec![
                        egui::Event::ModifiersChanged(modifiers),
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button,
                            pressed,
                            modifiers,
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

        let (m0, rects) = capture_sidebar_text_rects_at(&ctx, &mut app, 0.0, 4, 0.025);
        let tile_label_center = |label: &str| {
            rects
                .iter()
                .find(|(text, rect)| text == label && m0.scroll_rect.contains(rect.center()))
                .map(|(_, rect)| rect.center())
                .unwrap_or_else(|| panic!("expected tile label {label:?} in scroll_rect"))
        };
        let p3_pos = tile_label_center("Page 3");
        let p1_pos = tile_label_center("Page 1");
        let p2_pos = tile_label_center("Page 2");

        // Shift+Click Page 3 first, then Page 1 -> sequence must remain [2, 0] (unsorted).
        send_sidebar_btn(
            &ctx,
            &mut app,
            p3_pos,
            0.2,
            egui::PointerButton::Primary,
            egui::Modifiers::SHIFT,
        );
        send_sidebar_btn(
            &ctx,
            &mut app,
            p1_pos,
            0.35,
            egui::PointerButton::Primary,
            egui::Modifiers::SHIFT,
        );
        assert!(app.view.pages_select_mode);
        assert_eq!(app.view.selected_page_indices, vec![2, 0]);

        // Right-click any page tile (Page 2) to open context menu and click "Export".
        send_sidebar_btn(
            &ctx,
            &mut app,
            p2_pos,
            0.5,
            egui::PointerButton::Secondary,
            egui::Modifiers::NONE,
        );
        let (_, export_center, _) = find_sidebar_label_center(&ctx, &mut app, "Export");
        let export_pos = export_center.expect("context menu Export button should appear");
        send_sidebar_btn(
            &ctx,
            &mut app,
            export_pos,
            0.7,
            egui::PointerButton::Primary,
            egui::Modifiers::NONE,
        );
        assert_eq!(app.view.active_modal, Some(ActiveModal::Export));
        assert_eq!(app.view.export_target_pages, Some(vec![2, 0]));

        // Exit modal and selection mode, settle frames, then right-click single Page 2 -> targets only Page 2.
        crate::modal::close(&mut app);
        app.view.pages_select_mode = false;
        app.view.selected_page_indices.clear();
        let (m_reset, rects_reset) = capture_sidebar_text_rects_at(&ctx, &mut app, 0.8, 2, 0.025);
        let p2_pos_single = rects_reset
            .iter()
            .find(|(text, rect)| text == "Page 2" && m_reset.scroll_rect.contains(rect.center()))
            .map(|(_, rect)| rect.center())
            .expect("tile Page 2 label after clearing selection");
        send_sidebar_btn(
            &ctx,
            &mut app,
            p2_pos_single,
            0.95,
            egui::PointerButton::Secondary,
            egui::Modifiers::NONE,
        );
        let (_, single_export_center, _) = find_sidebar_label_center(&ctx, &mut app, "Export");
        let single_pos = single_export_center.expect("context menu Export button for single page");
        send_sidebar_btn(
            &ctx,
            &mut app,
            single_pos,
            1.1,
            egui::PointerButton::Primary,
            egui::Modifiers::NONE,
        );
        assert_eq!(app.view.active_modal, Some(ActiveModal::Export));
        assert_eq!(app.view.export_target_pages, Some(vec![1]));

        // Ctrl+Click does not enter multi-page selection; it switches the active page normally.
        crate::modal::close(&mut app);
        let (m_ctrl, rects_ctrl) = capture_sidebar_text_rects_at(&ctx, &mut app, 1.2, 2, 0.025);
        let p2_pos_ctrl = rects_ctrl
            .iter()
            .find(|(text, rect)| text == "Page 2" && m_ctrl.scroll_rect.contains(rect.center()))
            .map(|(_, rect)| rect.center())
            .expect("tile Page 2 label after closing export modal");
        send_sidebar_btn(
            &ctx,
            &mut app,
            p2_pos_ctrl,
            1.3,
            egui::PointerButton::Primary,
            egui::Modifiers::CTRL,
        );
        assert!(!app.view.pages_select_mode);
        assert!(app.view.selected_page_indices.is_empty());
        assert_eq!(app.session.doc.active_page_index(), 1);
    }

    #[test]
    fn thumbnail_highlighter_with_offpage_left_top_segment_completes_without_hanging() {
        let mut doc = papercraft_doc::Document::new(800, 1000);
        let hl_pen = papercraft_doc::PenSettings {
            kind: PenKind::Highlighter,
            size: 18.0,
            color: papercraft_color::Color::from_rgba8(250, 210, 40, 255),
            ..papercraft_doc::PenSettings::default()
        };

        let left_pts = vec![
            papercraft_doc::StrokeSample::from_xy_pressure(-80.0, 220.0, 0.7),
            papercraft_doc::StrokeSample::from_xy_pressure(-40.0, 220.0, 0.7),
            papercraft_doc::StrokeSample::from_xy_pressure(180.0, 220.0, 0.7),
        ];
        let left_arc = Arc::new(left_pts);
        let left_bounds = papercraft_doc::compute_stroke_bounds(&left_arc, hl_pen.size);
        doc.strokes.push(Arc::new(InkStroke {
            id: papercraft_doc::StrokeId(1),
            pen: hl_pen.clone(),
            raw_points: Arc::clone(&left_arc),
            smoothed_points: left_arc,
            bounds: left_bounds,
            z_order: 0,
            group_id: 0,
        }));

        let top_pts = vec![
            papercraft_doc::StrokeSample::from_xy_pressure(240.0, -80.0, 0.7),
            papercraft_doc::StrokeSample::from_xy_pressure(240.0, -40.0, 0.7),
            papercraft_doc::StrokeSample::from_xy_pressure(240.0, 180.0, 0.7),
        ];
        let top_arc = Arc::new(top_pts);
        let top_bounds = papercraft_doc::compute_stroke_bounds(&top_arc, hl_pen.size);
        doc.strokes.push(Arc::new(InkStroke {
            id: papercraft_doc::StrokeId(2),
            pen: hl_pen,
            raw_points: Arc::clone(&top_arc),
            smoothed_points: top_arc,
            bounds: top_bounds,
            z_order: 0,
            group_id: 0,
        }));

        let sheet_size = egui::vec2(100.0, 125.0);
        let built = doc
            .with_resolved_page(0, |page| {
                build_thumbnail_strokes(sheet_size, page, papercraft_doc::UiTheme::Light, true)
            })
            .expect("page 0 should exist");
        assert_eq!(built.len(), 2);

        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let img = rasterize_thumbnail_strokes_image(sheet_size, &built);
            let _ = tx.send(img);
        });

        let img = rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .expect("thumbnail stroke rasterizer froze on off-page segment");
        assert!(img.pixels.iter().any(|px| px.a() > 0));
    }

    #[test]
    fn thumbnail_offpage_all_directions_and_reopen_home_render_cleanly() {
        use std::time::{SystemTime, UNIX_EPOCH};

        let mut doc = papercraft_doc::Document::new(800, 1000);
        let hl_pen = papercraft_doc::PenSettings {
            kind: PenKind::Highlighter,
            size: 18.0,
            color: papercraft_color::Color::from_rgba8(250, 210, 40, 255),
            ..papercraft_doc::PenSettings::default()
        };
        let ink_pen = papercraft_doc::PenSettings::fountain_pen();

        let paths: Vec<(papercraft_doc::PenSettings, Vec<(f64, f64)>)> = vec![
            (
                hl_pen.clone(),
                vec![(-80.0, 200.0), (-30.0, 200.0), (140.0, 200.0)],
            ),
            (
                hl_pen.clone(),
                vec![(300.0, -80.0), (300.0, -30.0), (300.0, 140.0)],
            ),
            (
                hl_pen.clone(),
                vec![(860.0, 300.0), (920.0, 300.0), (700.0, 300.0)],
            ),
            (
                hl_pen.clone(),
                vec![(300.0, 1060.0), (300.0, 1120.0), (300.0, 900.0)],
            ),
            (hl_pen.clone(), vec![(-500.0, -500.0), (-200.0, -200.0)]),
            (hl_pen, vec![(-1e9, 200.0), (1e9, 200.0)]),
            (
                ink_pen,
                vec![(-1e9, -1e9), (-100.0, -100.0), (200.0, 200.0)],
            ),
        ];
        for (idx, (pen, coords)) in paths.into_iter().enumerate() {
            let pts: Vec<_> = coords
                .into_iter()
                .map(|(x, y)| papercraft_doc::StrokeSample::from_xy_pressure(x, y, 0.7))
                .collect();
            let arc = Arc::new(pts);
            let bounds = papercraft_doc::compute_stroke_bounds(&arc, pen.size);
            doc.strokes.push(Arc::new(InkStroke {
                id: papercraft_doc::StrokeId(idx as u64 + 1),
                pen,
                raw_points: Arc::clone(&arc),
                smoothed_points: arc,
                bounds,
                z_order: 0,
                group_id: 0,
            }));
        }
        doc.shapes.push(Arc::new(papercraft_doc::GeometricShape {
            kind: papercraft_doc::ShapeKind::Polygon,
            x1: -200.0,
            y1: -200.0,
            x2: 120.0,
            y2: 120.0,
            angle_degrees: 0.0,
            curve: 0.0,
            color: papercraft_color::Color::from_rgba8(200, 40, 40, 255),
            width: 3.0,
            fill_color: Some(papercraft_color::Color::from_rgba8(240, 120, 120, 128)),
            line_style: papercraft_doc::ShapeLineStyle::Solid,
            points: vec![
                papercraft_geom::Point::new(-200.0, -200.0),
                papercraft_geom::Point::new(120.0, -200.0),
                papercraft_geom::Point::new(120.0, 120.0),
                papercraft_geom::Point::new(-200.0, 120.0),
            ],
            open: false,
            is_highlighter: false,
            z_order: 0,
            group_id: 0,
        }));
        doc.texts.push(Arc::new(papercraft_doc::TextItem {
            text: "Offpage start heading".into(),
            x: -120.0,
            y: -40.0,
            size: 12.0,
            color: papercraft_color::Color::BLACK,
            font: papercraft_doc::TextFont::Sans,
            font_family: None,
            line_spacing: 1.2,
            letter_spacing: 0.0,
            angle_degrees: 0.0,
            max_width: Some(300.0),
            alignment: papercraft_doc::TextAlignment::Left,
            spans: Vec::new(),
            link_url: None,
            z_order: 0,
            group_id: 0,
            sticky_note: None,
        }));
        doc.sync_active_to_pages();

        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!("papercraft_thumb_reopen_{nanos}"));
        let _ = std::fs::remove_dir_all(&dir);
        struct TempDirGuard(std::path::PathBuf);
        impl Drop for TempDirGuard {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let _guard = TempDirGuard(dir.clone());

        {
            let mut session = papercraft_engine::Session::open_desktop_library(dir.clone());
            session
                .execute("notebook.create", &json!({ "title": "Offpage Note" }))
                .unwrap();
            let pen = doc.strokes[0].pen.clone();
            let raw = doc.strokes[0].raw_points.as_ref().clone();
            assert!(session.commit_raw_stroke(pen, raw).is_some());
            session.save_library().unwrap();
        }

        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut app = PaperCraftApp::new(
                papercraft_engine::Session::open_desktop_library(dir),
                crate::PlatformHooks::default(),
            );
            let ctx = egui::Context::default();
            for t in [0.02, 0.05] {
                let raw = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280.0, 800.0),
                    )),
                    time: Some(t),
                    predicted_dt: 0.016,
                    ..Default::default()
                };
                let out = ctx.run_ui(raw, |ui| crate::home::show(&mut app, ui));
                out.drop_without_applying_deltas();
            }

            let rect = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(100.0, 125.0));
            let fg_ctx = egui::Context::default();
            let mut has_fg = false;
            let out2 = fg_ctx.run_ui(egui::RawInput::default(), |_ui| {
                doc.with_resolved_page(0, |page| {
                    let (img, _) = build_thumbnail_foreground_assets(
                        rect.size(),
                        page,
                        papercraft_doc::UiTheme::Light,
                        true,
                        &std::collections::HashSet::new(),
                    );
                    has_fg = img.is_some_and(|im| im.pixels.iter().any(|p| p.a() > 0));
                });
            });
            out2.drop_without_applying_deltas();
            let _ = tx.send(has_fg);
        });

        let has_fg = rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .expect("reopening notebook with off-page highlighter stroke froze Home render");
        assert!(has_fg);
    }

    #[test]
    fn touch_swipe_on_page_tile_in_selection_mode_requires_hold_to_drag_reorder() {
        let (mut app, ctx) = setup_three_page_reorder_app();
        app.hooks.prefer_touch_layout = true;
        app.view.touch_ergonomics_active = true;
        app.view.pages_select_mode = true;

        let mut rects = Vec::new();
        for f in 0..4 {
            rects = run_sidebar_drag_capture(&ctx, &mut app, f as f64 * 0.02, vec![]).0;
        }
        let p1_label = text_rect(&rects, "Page 1");
        let p3_label = text_rect(&rects, "Page 3");
        let p1_drag = egui::pos2(p1_label.center().x, p1_label.top() - 28.0);
        let p3_drop = egui::pos2(p3_label.center().x, p3_label.top() - 28.0);

        // Immediate finger swipe (< 0.28s) must NOT start page reordering.
        run_sidebar_drag_capture(
            &ctx,
            &mut app,
            0.20,
            vec![
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(1),
                    phase: egui::TouchPhase::Start,
                    pos: p1_drag,
                    force: None,
                },
                egui::Event::PointerMoved(p1_drag),
                egui::Event::PointerButton {
                    pos: p1_drag,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        run_sidebar_drag_capture(
            &ctx,
            &mut app,
            0.24,
            vec![
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(1),
                    phase: egui::TouchPhase::Move,
                    pos: p3_drop,
                    force: None,
                },
                egui::Event::PointerMoved(p3_drop),
            ],
        );
        assert_eq!(app.view.pages_drag_source, None);
        run_sidebar_drag_capture(
            &ctx,
            &mut app,
            0.28,
            vec![
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(1),
                    phase: egui::TouchPhase::End,
                    pos: p3_drop,
                    force: None,
                },
                egui::Event::PointerButton {
                    pos: p3_drop,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerGone,
            ],
        );
        assert_eq!(app.view.active_modal, None);
        assert_eq!(app.view.pending_page_reorder, None);

        // Press and hold >= 0.28s validates page drag and prompts reorder on drop.
        run_sidebar_drag_capture(
            &ctx,
            &mut app,
            0.50,
            vec![
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(2),
                    phase: egui::TouchPhase::Start,
                    pos: p1_drag,
                    force: None,
                },
                egui::Event::PointerMoved(p1_drag),
                egui::Event::PointerButton {
                    pos: p1_drag,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        run_sidebar_drag_capture(&ctx, &mut app, 0.82, vec![]);
        assert_eq!(app.view.pages_drag_source, Some(0));

        run_sidebar_drag_capture(
            &ctx,
            &mut app,
            0.88,
            vec![
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(2),
                    phase: egui::TouchPhase::Move,
                    pos: p3_drop,
                    force: None,
                },
                egui::Event::PointerMoved(p3_drop),
            ],
        );
        run_sidebar_drag_capture(
            &ctx,
            &mut app,
            0.92,
            vec![
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(2),
                    phase: egui::TouchPhase::End,
                    pos: p3_drop,
                    force: None,
                },
                egui::Event::PointerButton {
                    pos: p3_drop,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerGone,
            ],
        );
        assert_eq!(app.view.pages_drag_source, None);
        assert_eq!(app.view.active_modal, Some(ActiveModal::ConfirmReorderPage));
    }

    fn run_sidebar_metrics(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        time: f64,
        events: Vec<egui::Event>,
    ) -> (SidebarMetrics, Vec<String>) {
        let mut metrics = SidebarMetrics::default();
        let out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 800.0),
                )),
                time: Some(time),
                events,
                ..Default::default()
            },
            |ui| {
                crate::theme::apply_visuals(ui.ctx(), app.session.prefs.theme);
                metrics = show_inner(app, ui);
            },
        );
        let mut texts = Vec::new();
        fn visit(shape: &egui::Shape, out: &mut Vec<String>) {
            match shape {
                egui::Shape::Text(text) => out.push(text.galley.text().to_string()),
                egui::Shape::Vec(items) => {
                    for item in items {
                        visit(item, out);
                    }
                }
                _ => {}
            }
        }
        for clipped in &out.shapes {
            visit(&clipped.shape, &mut texts);
        }
        out.drop_without_applying_deltas();
        (metrics, texts)
    }

    fn click_sidebar_point(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        pos: egui::Pos2,
        time: f64,
    ) {
        let _ = run_sidebar_metrics(
            ctx,
            app,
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
        let _ = run_sidebar_metrics(
            ctx,
            app,
            time + 0.04,
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
    }

    #[test]
    fn cover_page_tile_shows_cover_label_pins_position_and_switches_pages() {
        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();
        app.session
            .execute("notebook.create", &json!({ "title": "Cover Test" }))
            .unwrap();
        assert!(app.session.doc.has_cover_page());
        assert_eq!(app.session.doc.page_count(), 2);
        assert_eq!(app.session.doc.active_page_index(), 0);
        app.view.pages_footer_actions_open = true;

        let (metrics, texts) = run_sidebar_metrics(&ctx, &mut app, 0.05, vec![]);
        assert!(
            texts.iter().any(|t| t == "Cover"),
            "missing Cover label: {texts:?}"
        );
        assert!(
            texts.iter().any(|t| t == "Page 2"),
            "missing Page 2 label: {texts:?}"
        );

        // Duplicate stays disabled while Cover is active, and Remove is disabled on the last writing page.
        click_sidebar_point(&ctx, &mut app, metrics.duplicate_btn_rect.center(), 0.10);
        assert_eq!(app.session.doc.page_count(), 2);
        assert!(app.session.doc.pages[0].is_cover);

        // Switching to Page 2 keeps Cover pinned at index 0; Remove stays disabled for the last writing page.
        app.session
            .execute("page.select", &json!({ "index": 1 }))
            .unwrap();
        assert_eq!(app.session.doc.active_page_index(), 1);
        assert!(!app.session.doc.is_cover);
        let (p2_metrics, _) = run_sidebar_metrics(&ctx, &mut app, 0.20, vec![]);
        click_sidebar_point(&ctx, &mut app, p2_metrics.remove_btn_rect.center(), 0.25);
        assert_eq!(app.session.doc.page_count(), 2);
        assert!(app.session.doc.pages[0].is_cover);

        // Batch mode selecting Cover keeps Duplicate disabled, while Remove deletes the Cover page.
        app.session.execute("page.add", &json!({})).unwrap();
        app.view.pages_select_mode = true;
        app.view.selected_page_indices = vec![0];
        let (batch_metrics, _) = run_sidebar_metrics(&ctx, &mut app, 0.35, vec![]);
        click_sidebar_point(
            &ctx,
            &mut app,
            batch_metrics.batch_dup_btn_rect.center(),
            0.40,
        );
        assert_eq!(app.session.doc.page_count(), 3);
        click_sidebar_point(&ctx, &mut app, batch_metrics.remove_btn_rect.center(), 0.50);
        assert_eq!(app.session.doc.page_count(), 2);
        assert!(!app.session.doc.has_cover_page());
        assert_eq!(
            app.session.doc.cover,
            papercraft_doc::NotebookCover::NoCover
        );

        // Selecting Cover via footer Remove button also deletes it when at least one writing page follows.
        app.view.pages_select_mode = false;
        app.session
            .execute("notebook.rename", &json!({ "cover": "SageGreen" }))
            .unwrap();
        assert!(app.session.doc.has_cover_page());
        assert_eq!(app.session.doc.page_count(), 3);
        app.session
            .execute("page.select", &json!({ "index": 0 }))
            .unwrap();
        let (cover_metrics, _) = run_sidebar_metrics(&ctx, &mut app, 0.60, vec![]);
        click_sidebar_point(&ctx, &mut app, cover_metrics.remove_btn_rect.center(), 0.65);
        assert_eq!(app.session.doc.page_count(), 2);
        assert!(!app.session.doc.has_cover_page());
        assert_eq!(
            app.session.doc.cover,
            papercraft_doc::NotebookCover::NoCover
        );
    }

    #[test]
    fn blueprint_toggle_button_sits_next_to_select_and_toggles_in_read_only_mode() {
        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();
        app.session.set_read_only(true);
        assert_eq!(
            app.session.prefs.canvas_page_mode,
            papercraft_doc::CanvasPageMode::InfiniteFlow
        );

        let (m, _) = run_sidebar_metrics(&ctx, &mut app, 0.05, vec![]);
        assert!(m.blueprint_btn_rect.is_positive());
        assert!(m.pages_header_rect.contains(m.blueprint_btn_rect.center()));
        assert!((m.select_btn_rect.center().y - m.blueprint_btn_rect.center().y).abs() <= 1.5);
        assert!(m.blueprint_btn_rect.left() >= m.select_btn_rect.right() + 4.0);

        click_sidebar_point(&ctx, &mut app, m.blueprint_btn_rect.center(), 0.12);
        assert_eq!(
            app.session.prefs.canvas_page_mode,
            papercraft_doc::CanvasPageMode::Blueprint
        );
        assert_eq!(
            app.view.motion.auto_hide_toast.as_ref().map(|t| t.label()),
            Some("Blueprint: On"),
            "enabling Blueprint must show the confirmation pill"
        );
        click_sidebar_point(&ctx, &mut app, m.blueprint_btn_rect.center(), 0.25);
        assert_eq!(
            app.session.prefs.canvas_page_mode,
            papercraft_doc::CanvasPageMode::InfiniteFlow
        );
        assert_eq!(
            app.view.motion.auto_hide_toast.as_ref().map(|t| t.label()),
            Some("Blueprint: Off"),
            "disabling Blueprint must show the confirmation pill"
        );
    }

    #[test]
    fn blueprint_badge_appears_only_on_pages_with_out_of_bounds_annotations() {
        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();
        let (m_clean, _) = run_sidebar_metrics(&ctx, &mut app, 0.05, vec![]);
        assert_eq!(m_clean.first_blueprint_badge_rect, egui::Rect::NOTHING);

        app.session
            .execute(
                "stroke.draw",
                &json!({
                    "kind": "BallPen",
                    "points": [
                        { "x": -30.0, "y": 50.0, "pressure": 0.7 },
                        { "x": 40.0, "y": 60.0, "pressure": 0.7 }
                    ]
                }),
            )
            .unwrap();
        let (m_oob, _) = run_sidebar_metrics(&ctx, &mut app, 0.15, vec![]);
        assert!(m_oob.first_blueprint_badge_rect.is_positive());
        assert!(
            m_oob
                .first_tile_rect
                .contains(m_oob.first_blueprint_badge_rect.center())
        );
        assert!(m_oob.first_blueprint_badge_rect.right() <= m_oob.first_bookmark_rect.left() + 0.5);

        app.session.execute("page.clear", &json!({})).unwrap();
        let (m_cleared, _) = run_sidebar_metrics(&ctx, &mut app, 0.25, vec![]);
        assert_eq!(m_cleared.first_blueprint_badge_rect, egui::Rect::NOTHING);
    }

    #[test]
    fn changing_adding_and_removing_pages_preserves_zoom_and_pan() {
        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();
        app.session.execute("page.add", &json!({})).unwrap();
        app.session.execute("page.add", &json!({})).unwrap();
        app.session
            .execute("page.select", &json!({ "index": 2 }))
            .unwrap();
        assert_eq!(app.session.doc.page_count(), 3);
        assert_eq!(app.session.doc.active_page_index(), 2);

        app.view.zoom = 1.9;
        app.view.pan = [123.5, -48.25];
        app.session.zoom = 1.9;
        app.view.fit_requested = false;

        // Selecting a different page via thumbnail click preserves zoom and pan.
        let (m_initial, _) = run_sidebar_metrics(&ctx, &mut app, 0.05, vec![]);
        assert!(m_initial.first_tile_rect.is_positive());
        click_sidebar_point(&ctx, &mut app, m_initial.first_tile_rect.center(), 0.12);
        assert_eq!(app.session.doc.active_page_index(), 0);
        assert!(!app.view.fit_requested);
        assert_eq!(app.view.zoom, 1.9);
        assert_eq!(app.view.pan, [123.5, -48.25]);

        // Adding a page from the sidebar preserves zoom and pan.
        let (m_before_add, _) = run_sidebar_metrics(&ctx, &mut app, 0.20, vec![]);
        click_sidebar_point(
            &ctx,
            &mut app,
            m_before_add.add_page_btn_rect.center(),
            0.25,
        );
        assert_eq!(app.session.doc.page_count(), 4);
        assert!(!app.view.fit_requested);
        assert_eq!(app.view.zoom, 1.9);
        assert_eq!(app.view.pan, [123.5, -48.25]);

        // Removing a page via the sidebar footer Remove button preserves zoom and pan.
        let (m_before_remove, _) = run_sidebar_metrics(&ctx, &mut app, 0.35, vec![]);
        click_sidebar_point(
            &ctx,
            &mut app,
            m_before_remove.remove_btn_rect.center(),
            0.40,
        );
        assert_eq!(app.session.doc.page_count(), 3);
        assert!(!app.view.fit_requested);
        assert_eq!(app.view.zoom, 1.9);
        assert_eq!(app.view.pan, [123.5, -48.25]);

        // Batch-removing selected pages preserves zoom and pan.
        app.view.pages_select_mode = true;
        app.view.selected_page_indices = vec![2];
        let (m_batch, _) = run_sidebar_metrics(&ctx, &mut app, 0.50, vec![]);
        click_sidebar_point(&ctx, &mut app, m_batch.remove_btn_rect.center(), 0.55);
        assert_eq!(app.session.doc.page_count(), 2);
        assert!(!app.view.fit_requested);
        assert_eq!(app.view.zoom, 1.9);
        assert_eq!(app.view.pan, [123.5, -48.25]);
    }

    fn sample_two_page_sidebar_pdf() -> Vec<u8> {
        b"%PDF-1.4\n\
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
            .to_vec()
    }

    fn import_sample_pdf_app() -> (PaperCraftApp, usize) {
        let sample_pdf = sample_two_page_sidebar_pdf();
        let hooks = crate::PlatformHooks {
            pick_open_file: Some(Box::new(move |kind| {
                assert_eq!(kind, crate::FileDialogKind::Pdf);
                Some(crate::PickedOpenFile::Bytes {
                    name: "Slides.pdf".to_string(),
                    bytes: sample_pdf.clone(),
                })
            })),
            ..crate::PlatformHooks::default()
        };
        let mut app = PaperCraftApp::new(papercraft_engine::Session::default(), hooks);
        assert!(app.trigger_import_pdf_dialog(crate::PdfImportTarget::NewNotebook));
        let pdf_nb_idx = app.session.active_notebook;
        (app, pdf_nb_idx)
    }

    #[test]
    fn pdf_import_starts_without_cover_and_added_cover_can_be_removed_via_sidebar_or_no_cover() {
        let (mut app, pdf_nb_idx) = import_sample_pdf_app();
        assert_eq!(app.session.doc.page_count(), 2);
        assert!(!app.session.doc.has_cover_page());
        assert!(!app.session.doc.is_cover);
        assert!(app.session.doc.pages[0].pdf_backdrop.is_some());
        assert_eq!(
            app.session.doc.cover,
            papercraft_doc::NotebookCover::NoCover
        );

        // Returning Home and reopening a coverless imported PDF must NOT add a Cover page.
        crate::return_to_home(&mut app);
        crate::open_notebook_in_editor(&mut app, pdf_nb_idx);
        assert_eq!(app.session.doc.page_count(), 2);
        assert!(!app.session.doc.has_cover_page());
        assert_eq!(
            app.session.doc.cover,
            papercraft_doc::NotebookCover::NoCover
        );

        // Adding a cover later through Notebook Settings prepends the Cover page cleanly.
        crate::modal::open(&mut app, crate::modal::ActiveModal::NotebookSettings);
        app.view.notebook_cover_draft = papercraft_doc::NotebookCover::SlateGraphite;
        app.view.notebook_settings_clear_custom_cover = true;
        crate::customization_modals::save_notebook_settings_from_draft(&mut app);
        assert_eq!(app.session.doc.page_count(), 3);
        assert!(app.session.doc.has_cover_page());
        assert!(app.session.doc.is_cover);

        // Delete the added Cover directly from the Pages sidebar footer Trash button while Cover is active.
        let ctx = egui::Context::default();
        let (cover_m, _) = run_sidebar_metrics(&ctx, &mut app, 0.05, vec![]);
        click_sidebar_point(&ctx, &mut app, cover_m.remove_btn_rect.center(), 0.10);
        assert_eq!(app.session.doc.page_count(), 2);
        assert!(!app.session.doc.has_cover_page());
        assert!(!app.session.doc.is_cover);
        assert!(app.session.doc.pages[0].pdf_backdrop.is_some());
        assert_eq!(
            app.session.doc.cover,
            papercraft_doc::NotebookCover::NoCover
        );

        // Returning Home and reopening the PDF notebook must NOT re-add a Cover page.
        crate::return_to_home(&mut app);
        crate::open_notebook_in_editor(&mut app, pdf_nb_idx);
        assert_eq!(app.session.doc.page_count(), 2);
        assert!(!app.session.doc.has_cover_page());
        assert_eq!(
            app.session.doc.cover,
            papercraft_doc::NotebookCover::NoCover
        );

        // Undo restores the removed Cover page, and selecting No Cover in Notebook Settings removes it too.
        app.session.execute("edit.undo", &json!({})).unwrap();
        assert_eq!(app.session.doc.page_count(), 3);
        assert!(app.session.doc.has_cover_page());
        crate::modal::open(&mut app, crate::modal::ActiveModal::NotebookSettings);
        app.view.notebook_cover_draft = papercraft_doc::NotebookCover::NoCover;
        app.view.notebook_settings_clear_custom_cover = true;
        crate::customization_modals::save_notebook_settings_from_draft(&mut app);
        assert_eq!(app.session.doc.page_count(), 2);
        assert!(!app.session.doc.has_cover_page());
        assert!(app.session.doc.pages[0].pdf_backdrop.is_some());
    }

    #[test]
    fn pdf_import_cover_page_can_be_removed_via_cover_context_menu() {
        let (mut app, _) = import_sample_pdf_app();
        app.session
            .execute("notebook.rename", &json!({ "cover": "SlateGraphite" }))
            .unwrap();
        assert_eq!(app.session.doc.page_count(), 3);
        assert!(app.session.doc.has_cover_page());

        let ctx = egui::Context::default();
        let (m_with_cover, _) = run_sidebar_metrics(&ctx, &mut app, 0.25, vec![]);
        let _ = run_sidebar_metrics(
            &ctx,
            &mut app,
            0.30,
            vec![
                egui::Event::PointerMoved(m_with_cover.first_tile_rect.center()),
                egui::Event::PointerButton {
                    pos: m_with_cover.first_tile_rect.center(),
                    button: egui::PointerButton::Secondary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerButton {
                    pos: m_with_cover.first_tile_rect.center(),
                    button: egui::PointerButton::Secondary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        let menu_out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 800.0),
                )),
                time: Some(0.35),
                ..Default::default()
            },
            |ui| {
                crate::theme::apply_light_visuals(ui.ctx());
                let _ = show_inner(&mut app, ui);
            },
        );
        let mut remove_cover_pos = None;
        fn find_text_rect(shape: &egui::Shape, needle: &str) -> Option<egui::Rect> {
            match shape {
                egui::Shape::Text(t) if t.galley.text() == needle => Some(t.visual_bounding_rect()),
                egui::Shape::Vec(items) => items.iter().find_map(|s| find_text_rect(s, needle)),
                _ => None,
            }
        }
        for c in &menu_out.shapes {
            if let Some(r) = find_text_rect(&c.shape, "Remove Cover") {
                remove_cover_pos = Some(r.center());
            }
        }
        menu_out.drop_without_applying_deltas();
        let rm_pos = remove_cover_pos.expect("Cover context menu should include Remove Cover");
        click_sidebar_point(&ctx, &mut app, rm_pos, 0.40);
        assert_eq!(app.session.doc.page_count(), 2);
        assert!(!app.session.doc.has_cover_page());
        assert_eq!(
            app.session.doc.cover,
            papercraft_doc::NotebookCover::NoCover
        );
    }

    #[test]
    fn switching_active_or_batch_selected_page_keeps_grid_tile_sizes_constant() {
        fn collect_tile_outer_rects(shapes: &[egui::epaint::ClippedShape]) -> Vec<egui::Rect> {
            fn visit(shape: &egui::Shape, out: &mut Vec<egui::Rect>) {
                match shape {
                    egui::Shape::Path(p) if p.closed && p.points.len() >= 36 => {
                        let mut rect = egui::Rect::NOTHING;
                        for &pt in &p.points {
                            rect.extend_with(pt);
                        }
                        let half = p.stroke.width * 0.5;
                        let outer = rect.expand(half);
                        if (110.0..=165.0).contains(&outer.width())
                            && (130.0..=240.0).contains(&outer.height())
                        {
                            out.push(outer);
                        }
                    }
                    egui::Shape::Vec(items) => items.iter().for_each(|s| visit(s, out)),
                    _ => {}
                }
            }
            let mut out = Vec::new();
            for c in shapes {
                visit(&c.shape, &mut out);
            }
            out.sort_by(|a, b| {
                a.top()
                    .total_cmp(&b.top())
                    .then_with(|| a.left().total_cmp(&b.left()))
            });
            out
        }

        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.pages_sidebar_open = true;
        while app.session.doc.page_count() < 4 {
            app.session.execute("page.add", &json!({})).unwrap();
        }
        assert_eq!(app.session.doc.page_count(), 4);
        app.session
            .execute("page.select", &json!({ "index": 0 }))
            .unwrap();

        let ctx = egui::Context::default();
        let mut time = 0.0_f64;
        let mut shapes = Vec::new();
        for _ in 0..16 {
            time += 0.04;
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280.0, 800.0),
                    )),
                    time: Some(time),
                    predicted_dt: 0.04,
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
        let baseline = collect_tile_outer_rects(&shapes);
        assert_eq!(
            baseline.len(),
            4,
            "expected 4 visible page tile frames, got {baseline:?}"
        );
        assert!(
            (baseline[0].height() - baseline[1].height()).abs() <= 0.05
                && (baseline[0].bottom() - baseline[1].bottom()).abs() <= 0.05,
            "row 0 active and inactive tiles must match height/bottom: {baseline:?}"
        );

        // Animate switching active page 0 -> 1 -> 2 and toggling batch selection on page 3.
        for (target_page, select_mode) in [(1, false), (2, false), (2, true)] {
            app.session
                .execute("page.select", &json!({ "index": target_page }))
                .unwrap();
            app.view.pages_select_mode = select_mode;
            app.view.selected_page_indices = if select_mode { vec![3] } else { Vec::new() };
            for frame in 1..=20 {
                time += 0.016;
                let out = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(1280.0, 800.0),
                        )),
                        time: Some(time),
                        predicted_dt: 0.016,
                        ..Default::default()
                    },
                    |ui| {
                        crate::theme::apply_light_visuals(ui.ctx());
                        let _ = show_inner(&mut app, ui);
                    },
                );
                let cur = collect_tile_outer_rects(&out.shapes);
                out.drop_without_applying_deltas();
                assert_eq!(cur.len(), 4, "frame {frame}: got {cur:?}");
                for i in 0..4 {
                    assert!(
                        (cur[i].left() - baseline[i].left()).abs() <= 0.05
                            && (cur[i].right() - baseline[i].right()).abs() <= 0.05
                            && (cur[i].top() - baseline[i].top()).abs() <= 0.05
                            && (cur[i].bottom() - baseline[i].bottom()).abs() <= 0.05,
                        "page={target_page} select_mode={select_mode} frame {frame} tile {i}: shifted from {:?} to {:?}",
                        baseline[i],
                        cur[i]
                    );
                }
            }
        }
    }

    #[test]
    fn tactile_sidebar_scrollbar_sits_in_gutter_and_drag_scrolls_pages() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.pages_sidebar_open = true;
        while app.session.doc.page_count() < 24 {
            app.session.execute("page.add", &json!({})).unwrap();
        }
        app.session
            .execute("page.select", &json!({ "index": 0 }))
            .unwrap();

        let ctx = egui::Context::default();
        let mut time = 0.0_f64;
        let mut run = |events: Vec<egui::Event>| -> SidebarMetrics {
            time += 0.016;
            let mut m = SidebarMetrics::default();
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280.0, 800.0),
                    )),
                    time: Some(time),
                    predicted_dt: 0.016,
                    events,
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_visuals(ui.ctx(), papercraft_doc::UiTheme::Dark);
                    m = show_inner(&mut app, ui);
                },
            );
            out.drop_without_applying_deltas();
            m
        };

        let mut metrics = SidebarMetrics::default();
        for _ in 0..4 {
            metrics = run(Vec::new());
        }
        let initial_top = metrics.first_tile_rect.top();
        let rail_x = metrics.panel_rect.right() - 5.0;
        let down_pos = egui::pos2(rail_x, metrics.scroll_rect.top() + 30.0);
        let end_pos = egui::pos2(rail_x, metrics.scroll_rect.bottom() - 24.0);
        run(vec![
            egui::Event::PointerMoved(down_pos),
            egui::Event::PointerButton {
                pos: down_pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
        for step in 1..=8 {
            let frac = step as f32 / 8.0;
            run(vec![egui::Event::PointerMoved(egui::pos2(
                rail_x,
                down_pos.y + (end_pos.y - down_pos.y) * frac,
            ))]);
        }
        run(vec![egui::Event::PointerButton {
            pos: end_pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }]);
        run(Vec::new());
        metrics = run(Vec::new());

        assert!(
            metrics.first_tile_rect.top() < initial_top - 200.0,
            "dragging tactile sidebar scrollbar must scroll page thumbnails: before={initial_top}, after={}",
            metrics.first_tile_rect.top()
        );
    }

    #[test]
    fn backdrop_and_ruled_page_previews_share_rounded_corners_and_single_border() {
        let mut png_bytes = Vec::new();
        let img = image::RgbaImage::from_pixel(4, 4, image::Rgba([240, 240, 240, 255]));
        image::DynamicImage::ImageRgba8(img)
            .write_to(
                &mut std::io::Cursor::new(&mut png_bytes),
                image::ImageFormat::Png,
            )
            .expect("encode png");

        let mut app = PaperCraftApp::default();
        Arc::make_mut(&mut app.session.doc).image_templates.push(
            papercraft_doc::EmbeddedImageTemplate {
                name: "test.png".to_string(),
                png_bytes: Arc::new(png_bytes),
            },
        );
        let mut backdrop_page = app
            .session
            .doc
            .with_resolved_page(0, Clone::clone)
            .expect("page 0");
        backdrop_page.custom_image_backdrop = Some(0);
        let ruled_page = app
            .session
            .doc
            .with_resolved_page(0, Clone::clone)
            .expect("page 0");

        let ctx = egui::Context::default();
        let sheet_rect =
            egui::Rect::from_min_size(egui::pos2(20.0, 20.0), egui::vec2(100.0, 140.0));
        let border_col = Color32::from_rgba_unmultiplied(0x5A, 0xB4, 0xE6, 0x8C);

        let render_sheet = |page: &NotebookPage| {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(200.0, 200.0),
                    )),
                    ..Default::default()
                },
                |ui| {
                    paint_page_sheet_contents(
                        &app,
                        ui,
                        sheet_rect,
                        page,
                        SheetPreviewOpts {
                            page_idx: 0,
                            border_color: border_col,
                            stroke_cache_scope: "test_rounded_preview",
                        },
                    );
                },
            );
            let shapes = out.shapes.clone();
            out.drop_without_applying_deltas();
            shapes
        };

        let backdrop_shapes = render_sheet(&backdrop_page);
        let mesh = backdrop_shapes
            .iter()
            .find_map(|c| match &c.shape {
                egui::Shape::Mesh(m) => Some(m.clone()),
                _ => None,
            })
            .expect("backdrop mesh");
        assert!(
            mesh.vertices.len() > 20,
            "backdrop preview must emit rounded mesh, got {} vertices",
            mesh.vertices.len()
        );
        for v in &mesh.vertices {
            if v.color == Color32::WHITE {
                assert!(
                    (v.pos - sheet_rect.left_top()).length() > 1.2,
                    "opaque backdrop vertex must stay clipped from sharp corner: {:?}",
                    v.pos
                );
            }
        }
        let backdrop_borders: Vec<_> = backdrop_shapes
            .iter()
            .filter_map(|c| match &c.shape {
                egui::Shape::Path(p)
                    if p.stroke.color == egui::epaint::ColorMode::Solid(border_col) =>
                {
                    Some(p)
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            backdrop_borders.len(),
            1,
            "backdrop preview must emit exactly one rounded border on top"
        );
        assert!(matches!(
            backdrop_shapes.last().map(|c| &c.shape),
            Some(egui::Shape::Path(p)) if p.stroke.color == egui::epaint::ColorMode::Solid(border_col)
        ));

        let ruled_shapes = render_sheet(&ruled_page);
        let ruled_borders: Vec<_> = ruled_shapes
            .iter()
            .filter_map(|c| match &c.shape {
                egui::Shape::Path(p)
                    if p.stroke.color == egui::epaint::ColorMode::Solid(border_col) =>
                {
                    Some(p)
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            ruled_borders.len(),
            1,
            "ruled preview must emit exactly one rounded border"
        );
        assert!(
            (ruled_borders[0].visual_bounding_rect().left()
                - backdrop_borders[0].visual_bounding_rect().left())
            .abs()
                <= 0.1
                && (ruled_borders[0].visual_bounding_rect().top()
                    - backdrop_borders[0].visual_bounding_rect().top())
                .abs()
                    <= 0.1
        );
    }
}

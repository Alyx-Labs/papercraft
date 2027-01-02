//! Split-pane New Notebook and Notebook Settings dialog built with PaperCraft's
//! native UI components.
//!
//! Structure on desktop/tablet (`width >= 660 px`):
//! - **Left sidebar** (`t.panel_bg`): dialog title, notebook title input, interactive **Cover** and
//!   **Paper** preview switcher cards, and bottom-docked organization controls (Folder, Favorite,
//!   inline-editable Tags).
//! - **Right main pane** (`t.field_bg`): top format bar (Page Size dropdown, Paper Color dropdown,
//!   Portrait/Landscape orientation toggle, close `×`), optional inline custom dimensions strip,
//!   optional page-scope switch / custom backdrop banner in Settings, scrollable categorized Cover or
//!   Paper gallery, and sticky footer.
//!
//! Automatically adapts to a compact single-column vertical layout on phones and narrow viewports.

use egui::emath::GuiRounding as _;
use egui::{
    Align, Align2, Color32, CornerRadius, FontId, Id, Layout, Margin, Order, Rect, RichText, Sense,
    Stroke, StrokeKind, Vec2, pos2, vec2,
};
use papercraft_doc::{
    NotebookCover, PageOrientation, PageResolutionPreset, PaperColor, PaperTemplate,
};

use crate::PaperCraftApp;
use crate::customization_modals::{
    TemplatePickerTarget, add_page_with_style_from_draft, can_accept_tag_input,
    can_commit_inline_tag_edit, create_new_notebook_from_draft, draw_custom_templates_section,
    draw_inline_custom_cover_studio, page_setup_effective_dims, page_setup_style_label,
    paint_paper_preview_colors_rotated, paint_tint_chip_swatch, save_notebook_settings_from_draft,
    tile_motion_colors, try_commit_active_tag_edit, try_commit_tag_input_tokens,
};
use crate::icons::{
    Icon, RejectClickOptions, SwitchLayout, SwitchOption, chip_close_button, compact_icon_button,
    compact_icon_button_rejectable, icon_button, paint_icon, segmented_switch,
};
use crate::library_folders::{
    display_folder_path, draw_inline_new_folder, folder_depth, folder_leaf, folder_visual_colors,
    known_library_folders, library_tags_with_counts, picker_option_row,
};
use crate::modal::{
    ActiveModal, ModalMetrics, close, primary_action_button_rejectable, secondary_action_button,
    secondary_action_button_rejectable,
};
use crate::page_format_picker::PageFormatDraft;
use crate::theme::{Tokens, studio_combo_box};

pub(crate) const NEW_NOTEBOOK_MODAL_WIDTH: f32 = 1000.0;
const PREFERRED_HEIGHT: f32 = 716.0;
const EDGE_PAD: f32 = 13.0;
const TOP_BAR_H: f32 = 54.0;
const FOOTER_H: f32 = 56.0;
const GALLERY_CARD_GAP: f32 = 10.0;
const GALLERY_HEADER_GAP: f32 = 10.0;
const GALLERY_SECTION_GAP: f32 = 18.0;
const GALLERY_CARD_PAD_X: i8 = 8;
const GALLERY_CARD_PAD_Y: i8 = 12;
const GALLERY_THUMB_HEIGHT: f32 = 84.0;
const GALLERY_THUMB_LABEL_GAP: f32 = 10.0;
const GALLERY_LABEL_FONT_SIZE: f32 = 11.0;
const GALLERY_LABEL_MAX_ROWS: usize = 2;

#[derive(Clone, Copy, PartialEq, Eq)]
enum NotebookModalMode {
    New,
    Settings,
}

impl NotebookModalMode {
    const fn active_modal(self) -> ActiveModal {
        match self {
            Self::New => ActiveModal::NewNotebook,
            Self::Settings => ActiveModal::NotebookSettings,
        }
    }

    const fn title(self) -> &'static str {
        match self {
            Self::New => "New Notebook",
            Self::Settings => "Notebook Settings",
        }
    }

    const fn title_hint(self) -> &'static str {
        match self {
            Self::New => "Untitled Notebook",
            Self::Settings => "Enter notebook name...",
        }
    }

    const fn id_salt(self) -> &'static str {
        match self {
            Self::New => "new_nb",
            Self::Settings => "nb_settings",
        }
    }

    const fn template_target(self) -> TemplatePickerTarget {
        match self {
            Self::New => TemplatePickerTarget::NewNotebook,
            Self::Settings => TemplatePickerTarget::NotebookSettings,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BrowseSection {
    Cover,
    Paper,
}

impl BrowseSection {
    const fn from_step(step: usize) -> Self {
        if step == 0 { Self::Cover } else { Self::Paper }
    }

    const fn as_step(self) -> usize {
        match self {
            Self::Cover => 0,
            Self::Paper => 1,
        }
    }
}

const PAPER_CATEGORIES: &[(&str, &[PaperTemplate])] = &[
    (
        "Essentials",
        &[
            PaperTemplate::Blank,
            PaperTemplate::Dotted,
            PaperTemplate::RuledNarrow,
            PaperTemplate::RuledWide,
            PaperTemplate::Grid,
            PaperTemplate::RuledPlain,
            PaperTemplate::EngineeringGrid,
            PaperTemplate::CrossGrid,
        ],
    ),
    (
        "Writing & Study",
        &[
            PaperTemplate::Cornell,
            PaperTemplate::Checklist,
            PaperTemplate::CornellGrid,
            PaperTemplate::MeetingNotes,
            PaperTemplate::TwoColumn,
            PaperTemplate::HandwritingGuide,
            PaperTemplate::CharacterGrid,
        ],
    ),
    (
        "Planners",
        &[
            PaperTemplate::WeeklyPlanner,
            PaperTemplate::MonthlyPlanner,
            PaperTemplate::DailyPlanner,
            PaperTemplate::HabitTracker,
            PaperTemplate::PriorityMatrix,
            PaperTemplate::KanbanBoard,
        ],
    ),
    (
        "Specialty",
        &[
            PaperTemplate::Isometric,
            PaperTemplate::MusicStaff,
            PaperTemplate::HexGrid,
            PaperTemplate::CoordinateGrid,
            PaperTemplate::GuitarTab,
            PaperTemplate::Storyboard,
        ],
    ),
];

/// Renders the split-pane New Notebook modal dialog (steady flow state).
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn show(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    eased: f32,
    backdrop_eased: f32,
    interactive: bool,
) -> ModalMetrics {
    show_with_flow(app, ui, eased, backdrop_eased, interactive, 1.0, 0.0)
}

/// Renders the split-pane New Notebook modal dialog with Cover/Paper step-flow motion.
pub(crate) fn show_with_flow(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    eased: f32,
    backdrop_eased: f32,
    interactive: bool,
    flow_opacity: f32,
    flow_offset_x: f32,
) -> ModalMetrics {
    show_mode_with_flow(
        app,
        ui,
        NotebookModalMode::New,
        eased,
        backdrop_eased,
        interactive,
        flow_opacity,
        flow_offset_x,
    )
}

/// Renders the split-pane Notebook Settings modal dialog with Cover/Paper step-flow motion.
pub(crate) fn show_settings_with_flow(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    eased: f32,
    backdrop_eased: f32,
    interactive: bool,
    flow_opacity: f32,
    flow_offset_x: f32,
) -> ModalMetrics {
    show_mode_with_flow(
        app,
        ui,
        NotebookModalMode::Settings,
        eased,
        backdrop_eased,
        interactive,
        flow_opacity,
        flow_offset_x,
    )
}

#[allow(clippy::too_many_arguments)]
fn show_mode_with_flow(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    mode: NotebookModalMode,
    eased: f32,
    backdrop_eased: f32,
    interactive: bool,
    flow_opacity: f32,
    flow_offset_x: f32,
) -> ModalMetrics {
    let ctx = ui.ctx().clone();
    let t = Tokens::for_prefs(&app.session.prefs);
    let full_viewport = ctx.content_rect();
    let viewport = crate::safe_viewport_rect(app, &ctx);

    let narrow_vp = viewport.width() < 480.0;
    let short_vp = viewport.height() < 460.0;
    let h_gutter = if narrow_vp && viewport.width() < 440.0 {
        16.0
    } else {
        32.0
    };
    let max_dialog_w = if viewport.width() >= 300.0 {
        (viewport.width() - h_gutter).max(240.0)
    } else {
        viewport.width().max(120.0)
    };
    let dialog_width = NEW_NOTEBOOK_MODAL_WIDTH.min(max_dialog_w).floor_ui();

    let outer_v_pad = if short_vp {
        16.0
    } else if viewport.height() < 640.0 {
        28.0
    } else {
        60.0
    };
    let safe_vp_h = if viewport.height().is_finite() {
        viewport.height().max(120.0)
    } else {
        480.0
    };
    let max_dialog_h = (safe_vp_h - outer_v_pad)
        .max(120.0)
        .min(safe_vp_h)
        .floor_ui();
    let dialog_height = PREFERRED_HEIGHT.min(max_dialog_h).floor_ui();
    let inner_w = (dialog_width - 2.0).max(160.0).floor_ui();
    let inner_h = (dialog_height - 2.0).max(160.0).floor_ui();
    let non_ime_vp_h = (full_viewport.height() - app.view.safe_insets.top).max(viewport.height());
    let split_min_h = if app.view.safe_insets.ime_bottom > 0.5 && non_ime_vp_h >= 480.0 {
        260.0
    } else {
        420.0
    };
    let split_layout = dialog_width >= 660.0 && dialog_height >= split_min_h;

    let tag = mode.active_modal().id_tag();
    let backdrop_id = ui.make_persistent_id("papercraft_modal_backdrop");
    let modal_id = ui.make_persistent_id(("papercraft_modal_surface", tag));

    let backdrop_resp = egui::Area::new(backdrop_id)
        .order(Order::Middle)
        .fixed_pos(full_viewport.min)
        .fade_in(false)
        .interactable(interactive)
        .show(&ctx, |ui| {
            let (_rect, resp) = ui.allocate_exact_size(full_viewport.size(), Sense::click());
            let backdrop_alpha = if t.is_dark { 145 } else { 92 };
            ui.painter().rect_filled(
                full_viewport,
                0.0,
                Color32::from_black_alpha(backdrop_alpha).gamma_multiply(backdrop_eased),
            );
            resp
        })
        .inner;

    let mut outcome = LayoutOutcome::default();

    let shadow = t.modal_shadow();
    let modal_frame = crate::squircle::SquircleFrame::new()
        .fill(t.field_bg)
        .stroke(Stroke::new(1.0, t.surface_rim()))
        .corner_radius(18)
        .inner_margin(Margin::ZERO)
        .shadow(shadow);

    let settle_offset = vec2(
        0.0,
        ((1.0 - eased) * crate::motion::MODAL_SETTLE_OFFSET_Y).round_ui(),
    );

    let modal_resp = egui::Area::new(modal_id)
        .order(Order::Foreground)
        .anchor(Align2::CENTER_CENTER, settle_offset)
        .default_size(vec2(dialog_width, dialog_height))
        .constrain_to(viewport)
        .fade_in(false)
        .interactable(interactive)
        .show(&ctx, |ui| {
            ui.multiply_opacity(eased);
            modal_frame.show(ui, |ui| {
                ui.set_min_size(vec2(inner_w, inner_h));
                ui.set_max_size(vec2(inner_w, inner_h));
                ui.spacing_mut().item_spacing = Vec2::ZERO;

                outcome = if split_layout {
                    draw_split_layout(
                        app,
                        mode,
                        ui,
                        inner_w,
                        inner_h,
                        flow_opacity,
                        flow_offset_x,
                        &t,
                    )
                } else {
                    draw_compact_layout(
                        app,
                        mode,
                        ui,
                        inner_w,
                        inner_h,
                        flow_opacity,
                        flow_offset_x,
                        &t,
                    )
                };
            });
        });

    let modal_rect = modal_resp.response.rect;
    #[cfg(test)]
    ctx.data_mut(|d| {
        d.insert_temp(Id::unique(("papercraft_test_modal_rect", tag)), modal_rect);
    });

    if interactive {
        if outcome.add_page_clicked {
            if add_page_with_style_from_draft(app) {
                close(app);
            }
        } else if outcome.primary_clicked {
            let ok = match mode {
                NotebookModalMode::New => create_new_notebook_from_draft(app).is_ok(),
                NotebookModalMode::Settings => {
                    save_notebook_settings_from_draft(app);
                    true
                }
            };
            if ok {
                close(app);
            }
        } else {
            let pointer_in_modal = backdrop_resp
                .interact_pointer_pos()
                .is_some_and(|pos| modal_rect.contains(pos));
            if backdrop_resp.clicked() && !pointer_in_modal {
                outcome.close_clicked = true;
            }
            if outcome.close_clicked {
                close(app);
            }
        }
    }

    ModalMetrics {
        modal_rect,
        close_btn_rect: outcome.close_btn_rect,
        body_rect: outcome.body_rect,
        footer_rect: outcome.footer_rect,
        inner_margin: EDGE_PAD + 1.0,
    }
}

struct LayoutOutcome {
    close_clicked: bool,
    primary_clicked: bool,
    add_page_clicked: bool,
    close_btn_rect: Rect,
    body_rect: Rect,
    footer_rect: Rect,
}

impl Default for LayoutOutcome {
    fn default() -> Self {
        Self {
            close_clicked: false,
            primary_clicked: false,
            add_page_clicked: false,
            close_btn_rect: Rect::NOTHING,
            body_rect: Rect::NOTHING,
            footer_rect: Rect::NOTHING,
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_split_layout(
    app: &mut PaperCraftApp,
    mode: NotebookModalMode,
    ui: &mut egui::Ui,
    inner_w: f32,
    inner_h: f32,
    flow_opacity: f32,
    flow_offset_x: f32,
    t: &Tokens,
) -> LayoutOutcome {
    let left_w = (inner_w * 0.268).clamp(220.0, 268.0).floor_ui();
    let right_w = (inner_w - left_w - 1.0).max(320.0).floor_ui();

    let (full_rect, _) = ui.allocate_exact_size(vec2(inner_w, inner_h), Sense::hover());
    let left_rect = Rect::from_min_size(full_rect.min, vec2(left_w, inner_h));
    let sep_x = left_rect.right();
    let right_rect =
        Rect::from_min_size(pos2(sep_x + 1.0, full_rect.top()), vec2(right_w, inner_h));

    // Paint subtle sidebar surface and crisp vertical hairline divider.
    let p = ui.painter();
    p.rect_filled(
        left_rect,
        CornerRadius {
            nw: 11,
            sw: 11,
            ne: 0,
            se: 0,
        },
        t.panel_bg,
    );
    p.vline(
        sep_x + 0.5,
        full_rect.y_range(),
        Stroke::new(1.0, t.hairline()),
    );

    // Left sidebar: title, name field, Cover & Paper switcher cards, and bottom-docked Folder/Favorite/Tags.
    let mut left_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(left_rect)
            .layout(Layout::top_down(Align::Min)),
    );
    left_ui.set_clip_rect(left_rect.intersect(ui.clip_rect()));
    draw_left_sidebar(app, mode, &mut left_ui, left_w, inner_h, t);

    // Right main pane: top format bar, optional custom dims/scope banners, scrollable gallery, footer.
    let mut right_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(right_rect)
            .layout(Layout::top_down(Align::Min)),
    );
    right_ui.set_clip_rect(right_rect.intersect(ui.clip_rect()));
    right_ui.spacing_mut().item_spacing = Vec2::ZERO;

    let top_rect = Rect::from_min_size(right_rect.min, vec2(right_w, TOP_BAR_H));
    let (close_clicked, close_btn_rect) = draw_right_top_bar(app, mode, &mut right_ui, top_rect, t);
    draw_hline(
        right_ui.painter(),
        right_rect.left(),
        right_rect.right(),
        top_rect.bottom(),
        t,
    );

    let footer_top = (right_rect.bottom() - FOOTER_H).max(top_rect.bottom() + 40.0);
    let pinned_top = top_rect.bottom() + 1.0;
    let pinned_max_bottom = (footer_top - 48.0).max(pinned_top);
    let pinned_area = Rect::from_min_max(
        pos2(right_rect.left(), pinned_top),
        pos2(right_rect.right(), pinned_max_bottom),
    );
    let mut pinned_ui = right_ui.new_child(
        egui::UiBuilder::new()
            .max_rect(pinned_area)
            .layout(Layout::top_down(Align::Min)),
    );
    pinned_ui.set_clip_rect(pinned_area.intersect(right_ui.clip_rect()));
    pinned_ui.spacing_mut().item_spacing = Vec2::ZERO;
    let pinned_start_y = pinned_ui.cursor().top();
    draw_custom_dimensions_collapse(app, mode, &mut pinned_ui, true, t);
    let pinned_used_h = (pinned_ui.cursor().top() - pinned_start_y)
        .max(0.0)
        .round_ui();
    let gallery_top = if pinned_used_h > 0.5 {
        let sep_y = (pinned_top + pinned_used_h)
            .min(footer_top - 40.0)
            .floor_ui();
        draw_hline(
            right_ui.painter(),
            right_rect.left(),
            right_rect.right(),
            sep_y,
            t,
        );
        sep_y + 1.0
    } else {
        pinned_top
    };

    let gallery_outer = Rect::from_min_max(
        pos2(right_rect.left(), gallery_top),
        pos2(right_rect.right(), footer_top - 1.0),
    );
    let body_rect = draw_right_gallery(
        app,
        mode,
        &mut right_ui,
        gallery_outer,
        flow_opacity,
        flow_offset_x,
        t,
    );

    draw_hline(
        right_ui.painter(),
        right_rect.left(),
        right_rect.right(),
        footer_top - 0.5,
        t,
    );
    let footer_box = Rect::from_min_max(pos2(right_rect.left(), footer_top), right_rect.max);
    let (cancel_clicked, primary_clicked, add_page_clicked, footer_rect) =
        draw_footer_bar(app, mode, &mut right_ui, footer_box, true, t);

    LayoutOutcome {
        close_clicked: close_clicked || cancel_clicked,
        primary_clicked,
        add_page_clicked,
        close_btn_rect,
        body_rect,
        footer_rect,
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_compact_layout(
    app: &mut PaperCraftApp,
    mode: NotebookModalMode,
    ui: &mut egui::Ui,
    inner_w: f32,
    inner_h: f32,
    flow_opacity: f32,
    flow_offset_x: f32,
    t: &Tokens,
) -> LayoutOutcome {
    let (full_rect, _) = ui.allocate_exact_size(vec2(inner_w, inner_h), Sense::hover());
    let header_h = TOP_BAR_H;
    let footer_h = FOOTER_H.min(inner_h * 0.25).max(48.0);
    let header_rect = Rect::from_min_size(full_rect.min, vec2(inner_w, header_h));
    let footer_top = (full_rect.bottom() - footer_h).max(header_rect.bottom() + 40.0);

    let mut root_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(full_rect)
            .layout(Layout::top_down(Align::Min)),
    );
    root_ui.set_clip_rect(full_rect.intersect(ui.clip_rect()));

    // Header: title + top-right X close button aligned to EDGE_PAD.
    let mut header_ui = root_ui.new_child(
        egui::UiBuilder::new()
            .max_rect(header_rect.shrink2(vec2(EDGE_PAD, EDGE_PAD)))
            .layout(Layout::left_to_right(Align::Center)),
    );
    let (icon_slot, _) = header_ui.allocate_exact_size(vec2(26.0, 26.0), Sense::hover());
    paint_icon(
        header_ui.painter(),
        icon_slot.shrink(1.0),
        Icon::Notebook,
        t.accent_icon_fg(),
    );
    header_ui.add_space(8.0);
    header_ui.label(
        RichText::new(mode.title())
            .size(15.0)
            .strong()
            .color(t.text),
    );
    let (close_clicked, close_btn_rect) = header_ui
        .with_layout(Layout::right_to_left(Align::Center), |ui| {
            let resp = icon_button(ui, Icon::Close, None, false, true, t)
                .on_hover_text("Close dialog (Esc)");
            (resp.clicked(), resp.rect)
        })
        .inner;

    draw_hline(
        root_ui.painter(),
        full_rect.left(),
        full_rect.right(),
        header_rect.bottom(),
        t,
    );

    let scroll_outer = Rect::from_min_max(
        pos2(full_rect.left(), header_rect.bottom() + 1.0),
        pos2(full_rect.right(), footer_top - 1.0),
    );
    let body_rect = scroll_outer.shrink2(vec2(12.0, 10.0));
    let mut scroll_ui = root_ui.new_child(
        egui::UiBuilder::new()
            .max_rect(scroll_outer)
            .layout(Layout::top_down(Align::Min)),
    );
    scroll_ui.set_clip_rect(scroll_outer.intersect(root_ui.clip_rect()));

    let mut add_page_clicked = false;

    let compact_scroll_id = scroll_ui.make_persistent_id((mode.id_salt(), "compact_scroll"));
    let pending_y = crate::scrollbar::take_pending_offset(scroll_ui.ctx(), compact_scroll_id);
    let mut area = egui::ScrollArea::vertical()
        .id_salt((mode.id_salt(), "compact_scroll"))
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .auto_shrink([false, false]);
    if let Some(y) = pending_y {
        area = area.vertical_scroll_offset(y).animated(false);
    }
    let scroll_out = area.show(&mut scroll_ui, |ui| {
        egui::Frame::NONE
            .inner_margin(Margin::symmetric(12, 10))
            .show(ui, |ui| {
                ui.set_width((scroll_outer.width() - 24.0).max(160.0));
                ui.spacing_mut().item_spacing.y = 8.0;

                draw_title_input_block(app, mode, ui, t);

                let section = BrowseSection::from_step(current_step(app, mode));
                let switch_opts = [
                    SwitchOption::new(
                        Some(Icon::Notebook),
                        Some("Cover"),
                        "Browse notebook covers",
                        true,
                    ),
                    SwitchOption::new(
                        Some(Icon::Paper),
                        Some("Paper"),
                        "Browse paper templates",
                        true,
                    ),
                ];
                let (picked, _) = segmented_switch(
                    ui,
                    (mode.id_salt(), "compact_section"),
                    &switch_opts,
                    Some(section.as_step()),
                    SwitchLayout::EqualWidth,
                    t,
                );
                if let Some(idx) = picked {
                    set_step(app, mode, idx);
                }

                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                    draw_page_size_combo(app, mode, ui, 118.0, t);
                    draw_paper_color_combo(app, mode, ui, 116.0, t);
                    draw_orientation_toggle(app, mode, ui, t);
                });

                crate::motion::show_flow_content(ui, flow_opacity, flow_offset_x, |ui| {
                    draw_custom_dimensions_collapse(app, mode, ui, false, t);
                    if mode == NotebookModalMode::Settings {
                        draw_settings_scope_banner(app, ui, t);
                        if BrowseSection::from_step(current_step(app, mode)) == BrowseSection::Paper
                        {
                            draw_settings_custom_backdrop_banner(app, ui, t);
                        }
                    }

                    match BrowseSection::from_step(current_step(app, mode)) {
                        BrowseSection::Cover => draw_cover_gallery(app, mode, ui, t),
                        BrowseSection::Paper => draw_paper_gallery(app, mode, ui, t),
                    }
                });

                ui.add_space(4.0);
                draw_collapsible_category(
                    ui,
                    (mode.id_salt(), "compact_org"),
                    "Folder, Favorite & Tags",
                    false,
                    t,
                    |ui| {
                        draw_organization_controls(app, mode, ui, t);
                    },
                );

                if mode == NotebookModalMode::Settings {
                    ui.add_space(2.0);
                    let read_only = app.session.is_read_only();
                    if draw_add_page_button(ui, !read_only, t) {
                        add_page_clicked = true;
                    }
                }
                if let Some(ref err) = app.view.template_import_error {
                    ui.add_space(6.0);
                    ui.label(RichText::new(err).size(11.0).color(t.danger_fg));
                }
            });
    });
    if scroll_out.inner_rect.width() >= 24.0 {
        let rail_right = scroll_out.inner_rect.right() - 2.0;
        let rail_top = scroll_out.inner_rect.top() + 4.0;
        let rail_bottom = (scroll_out.inner_rect.bottom() - 4.0).max(rail_top);
        let rail_rect = Rect::from_min_max(
            pos2(rail_right - 12.0, rail_top),
            pos2(rail_right, rail_bottom),
        );
        crate::scrollbar::attach_vertical_in_gutter(
            &mut scroll_ui,
            app,
            &scroll_out,
            rail_rect,
            1.5,
            11.0,
            true,
            t,
        );
    }

    draw_hline(
        root_ui.painter(),
        full_rect.left(),
        full_rect.right(),
        footer_top - 0.5,
        t,
    );
    let footer_box = Rect::from_min_max(pos2(full_rect.left(), footer_top), full_rect.max);
    let (cancel_clicked, primary_clicked, footer_add_page, footer_rect) =
        draw_footer_bar(app, mode, &mut root_ui, footer_box, false, t);
    add_page_clicked |= footer_add_page;

    LayoutOutcome {
        close_clicked: close_clicked || cancel_clicked,
        primary_clicked,
        add_page_clicked,
        close_btn_rect,
        body_rect,
        footer_rect,
    }
}

fn draw_sidebar_header_and_cards(
    app: &mut PaperCraftApp,
    mode: NotebookModalMode,
    ui: &mut egui::Ui,
    content_w: f32,
    t: &Tokens,
) {
    // Sidebar Header
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let (icon_slot, _) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::hover());
        paint_icon(
            ui.painter(),
            icon_slot.shrink(1.0),
            Icon::Notebook,
            t.accent_icon_fg(),
        );
        ui.label(
            RichText::new(mode.title())
                .size(15.0)
                .strong()
                .color(t.text),
        );
    });

    ui.add_space(12.0);
    draw_title_input_block(app, mode, ui, t);

    ui.add_space(12.0);
    let section = BrowseSection::from_step(current_step(app, mode));

    // Cover Preview Switcher Card
    ui.label(
        RichText::new("Cover")
            .size(12.5)
            .color(if section == BrowseSection::Cover {
                t.accent
            } else {
                t.text_muted
            }),
    );
    ui.add_space(5.0);
    if draw_sidebar_cover_card(app, mode, ui, content_w, section == BrowseSection::Cover, t)
        .clicked()
    {
        set_step(app, mode, BrowseSection::Cover.as_step());
    }

    ui.add_space(12.0);

    // Paper Preview Switcher Card
    ui.label(
        RichText::new("Paper")
            .size(12.5)
            .color(if section == BrowseSection::Paper {
                t.accent
            } else {
                t.text_muted
            }),
    );
    ui.add_space(5.0);
    if draw_sidebar_paper_card(app, mode, ui, content_w, section == BrowseSection::Paper, t)
        .clicked()
    {
        set_step(app, mode, BrowseSection::Paper.as_step());
    }
}

fn draw_left_sidebar(
    app: &mut PaperCraftApp,
    mode: NotebookModalMode,
    ui: &mut egui::Ui,
    left_w: f32,
    inner_h: f32,
    t: &Tokens,
) {
    let pad_x = 14.0;
    let pad_y = 14.0;
    let min_mid_gap = 14.0;
    let content_w = (left_w - pad_x * 2.0).max(160.0);
    let avail_inner_h = (inner_h - pad_y * 2.0).max(0.0);
    let bottom_h_id = ui.make_persistent_id((mode.id_salt(), "left_sidebar_bottom_h"));
    let cached_bottom_h: Option<f32> = ui.ctx().data(|d| d.get_temp(bottom_h_id));

    let left_scroll_id = ui.make_persistent_id((mode.id_salt(), "left_sidebar_scroll"));
    let pending_y = crate::scrollbar::take_pending_offset(ui.ctx(), left_scroll_id);
    let mut area = egui::ScrollArea::vertical()
        .id_salt((mode.id_salt(), "left_sidebar_scroll"))
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .auto_shrink([false, false]);
    if let Some(y) = pending_y {
        area = area.vertical_scroll_offset(y).animated(false);
    }
    let scroll_out = area.show(ui, |ui| {
        ui.set_min_height(inner_h);
        egui::Frame::NONE
            .inner_margin(Margin::symmetric(pad_x as i8, pad_y as i8))
            .show(ui, |ui| {
                ui.set_width(content_w);
                ui.spacing_mut().item_spacing.y = 0.0;

                let content_start_y = ui.cursor().top();
                draw_sidebar_header_and_cards(app, mode, ui, content_w, t);
                let top_used_h = (ui.cursor().top() - content_start_y).max(0.0);

                // Dock Folder / Favorite / Tags to the sidebar bottom with flex middle spacing
                // while collapsing gracefully to `min_mid_gap` + scroll when content overflows.
                let flex_gap = match cached_bottom_h {
                    Some(bottom_h) => (avail_inner_h - top_used_h - bottom_h)
                        .floor_ui()
                        .max(min_mid_gap),
                    None => min_mid_gap,
                };
                if flex_gap > 0.0 {
                    ui.add_space(flex_gap);
                }

                let bottom_start_y = ui.cursor().top();
                let (sep_rect, _) = ui.allocate_exact_size(vec2(content_w, 1.0), Sense::hover());
                ui.painter().hline(
                    sep_rect.x_range(),
                    sep_rect.center().y,
                    Stroke::new(1.0, t.hairline()),
                );
                ui.add_space(10.0);

                draw_organization_controls(app, mode, ui, t);

                let actual_bottom_h = (ui.cursor().top() - bottom_start_y).max(0.0);
                let changed = match cached_bottom_h {
                    Some(prev) => (prev - actual_bottom_h).abs() > 0.5,
                    None => true,
                };
                if changed {
                    ui.ctx()
                        .data_mut(|d| d.insert_temp(bottom_h_id, actual_bottom_h));
                    if cached_bottom_h.is_none() && ui.is_visible() {
                        ui.ctx().request_discard("left_sidebar_bottom_layout");
                    } else {
                        ui.ctx().request_repaint();
                    }
                }
            });
    });
    if scroll_out.inner_rect.width() >= 24.0 {
        let rail_right = scroll_out.inner_rect.right() - 2.0;
        let rail_top = scroll_out.inner_rect.top() + 4.0;
        let rail_bottom = (scroll_out.inner_rect.bottom() - 4.0).max(rail_top);
        let rail_rect = Rect::from_min_max(
            pos2(rail_right - 12.0, rail_top),
            pos2(rail_right, rail_bottom),
        );
        crate::scrollbar::attach_vertical_in_gutter(
            ui,
            app,
            &scroll_out,
            rail_rect,
            1.5,
            12.0,
            true,
            t,
        );
    }
}

fn notebook_input_id(
    ui: &egui::Ui,
    mode: NotebookModalMode,
    salt: impl std::hash::Hash + std::fmt::Debug,
) -> Id {
    Id::unique((
        "papercraft_notebook_modal_input",
        ui.layer_id().id,
        mode.id_salt(),
        salt,
    ))
}

fn draw_title_input_block(
    app: &mut PaperCraftApp,
    mode: NotebookModalMode,
    ui: &mut egui::Ui,
    t: &Tokens,
) {
    ui.label(RichText::new("Title").size(12.5).color(t.text_muted));
    ui.add_space(5.0);

    let edit_id = notebook_input_id(ui, mode, "title_input");
    let avail_w = ui.available_width().max(120.0);
    let title_buf = title_mut(app, mode);
    let _ = crate::form_input::draw_text_input(
        ui,
        crate::form_input::FormInputSpec::standard(edit_id, avail_w, mode.title_hint())
            .leading_icon(Some(Icon::Edit)),
        title_buf,
        t,
    );
}

fn draw_sidebar_cover_card(
    app: &PaperCraftApp,
    mode: NotebookModalMode,
    ui: &mut egui::Ui,
    width: f32,
    active: bool,
    t: &Tokens,
) -> egui::Response {
    let card_id = ui.make_persistent_id((mode.id_salt(), "sidebar_cover_card"));
    let style = sidebar_card_motion(ui, card_id, active, t);
    let sel_cover = cover(app, mode);
    let custom_preview = active_custom_cover_preview(app, mode);
    let label = custom_preview
        .as_ref()
        .map_or_else(|| sel_cover.display_label(), |c| c.name.clone());
    let dims = paper_effective_dims(app, mode);

    let frame_resp = egui::Frame::NONE
        .fill(style.fill)
        .stroke(style.stroke)
        .corner_radius(10.0)
        .inner_margin(Margin::symmetric(10, 10))
        .show(ui, |ui| {
            ui.set_width((width - 22.0).max(120.0));
            ui.vertical_centered(|ui| {
                let (box_rect, _) = ui.allocate_exact_size(vec2(76.0, 78.0), Sense::hover());
                let book_rect =
                    crate::cover_art::adaptive_notebook_cover_rect(box_rect, dims, false, 0.0);
                crate::cover_art::paint_notebook_cover_with_custom(
                    ui.painter(),
                    book_rect,
                    sel_cover,
                    custom_preview.as_ref(),
                    style.border_color,
                );
                ui.add_space(7.0);
                ui.add(
                    egui::Label::new(
                        RichText::new(&label)
                            .size(11.5)
                            .strong()
                            .color(style.fg_color),
                    )
                    .truncate(),
                );
            });
        })
        .response;

    let resp = ui
        .interact(frame_resp.rect, card_id, Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("Click to browse notebook covers");
    ui.ctx()
        .data_mut(|d| d.insert_temp(card_id.with("hov_mem"), resp.hovered()));
    resp
}

fn draw_sidebar_paper_card(
    app: &PaperCraftApp,
    mode: NotebookModalMode,
    ui: &mut egui::Ui,
    width: f32,
    active: bool,
    t: &Tokens,
) -> egui::Response {
    let card_id = ui.make_persistent_id((mode.id_salt(), "sidebar_paper_card"));
    let style = sidebar_card_motion(ui, card_id, active, t);
    let label = active_paper_style_label(app, mode);
    let (eff_w, eff_h) = paper_effective_dims(app, mode);
    let colors = paper_color(app, mode).resolved_colors(
        app.session.prefs.theme,
        app.session.prefs.auto_contrast_with_theme,
    );
    let turns = if mode == NotebookModalMode::Settings {
        app.view.page_setup_quarter_turns.rem_euclid(4)
    } else {
        0
    };
    let active_custom_id = custom_template_id(app, mode).map(str::to_owned);
    let active_tpl = paper_template(app, mode);

    let frame_resp = egui::Frame::NONE
        .fill(style.fill)
        .stroke(style.stroke)
        .corner_radius(10.0)
        .inner_margin(Margin::symmetric(10, 10))
        .show(ui, |ui| {
            ui.set_width((width - 22.0).max(120.0));
            ui.vertical_centered(|ui| {
                let (box_rect, _) = ui.allocate_exact_size(vec2(76.0, 78.0), Sense::hover());
                let sheet_rect = fit_proportional_rect(box_rect, eff_w, eff_h);
                ui.painter().rect_filled(
                    sheet_rect.translate(vec2(0.0, 2.0)),
                    4.0,
                    Color32::from_black_alpha(if t.is_dark { 65 } else { 22 }),
                );

                let preview_r = crate::squircle::PAGE_PREVIEW_CORNER_RADIUS;
                let inner_sheet = sheet_rect.shrink(0.5);
                let inner_r = (preview_r - 0.5).max(0.0);
                let mut painted_backdrop = false;
                if let Some(ref tpl_id) = active_custom_id
                    && let Some(tpl) = app
                        .session
                        .prefs
                        .custom_templates
                        .iter()
                        .find(|item| &item.id == tpl_id)
                {
                    painted_backdrop = crate::pdf_view::paint_custom_template_preview_rotated(
                        ui.ctx(),
                        ui.painter(),
                        inner_sheet,
                        tpl,
                        220,
                        turns as u8,
                        [inner_r; 4],
                    );
                    if painted_backdrop {
                        crate::squircle::paint_rounded_rect_border(
                            ui.painter(),
                            sheet_rect,
                            [preview_r; 4],
                            Stroke::new(1.0, style.border_color),
                        );
                    }
                } else if mode == NotebookModalMode::Settings
                    && !app.view.page_setup_clear_custom
                    && (app.session.doc.pdf_backdrop.is_some()
                        || app.session.doc.custom_image_backdrop.is_some())
                {
                    painted_backdrop =
                        crate::pdf_view::paint_doc_pdf_backdrop_with_rotation_rounded(
                            ui.ctx(),
                            ui.painter(),
                            inner_sheet,
                            &app.session.doc,
                            220,
                            turns as u8,
                            [inner_r; 4],
                        );
                    if painted_backdrop {
                        crate::squircle::paint_rounded_rect_border(
                            ui.painter(),
                            sheet_rect,
                            [preview_r; 4],
                            Stroke::new(1.0, style.border_color),
                        );
                    }
                }

                if !painted_backdrop {
                    paint_paper_preview_colors_rotated(
                        ui.painter(),
                        sheet_rect,
                        if active_custom_id.is_some() {
                            PaperTemplate::Blank
                        } else {
                            active_tpl
                        },
                        colors,
                        style.border_color,
                        turns,
                    );
                    if active_custom_id.is_some() {
                        paint_icon(
                            ui.painter(),
                            Rect::from_center_size(sheet_rect.center(), vec2(18.0, 18.0)),
                            Icon::Image,
                            t.accent_icon_fg(),
                        );
                    }
                }

                ui.add_space(7.0);
                ui.add(
                    egui::Label::new(
                        RichText::new(&label)
                            .size(11.5)
                            .strong()
                            .color(style.fg_color),
                    )
                    .truncate(),
                );
            });
        })
        .response;

    let resp = ui
        .interact(frame_resp.rect, card_id, Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("Click to browse paper templates");
    ui.ctx()
        .data_mut(|d| d.insert_temp(card_id.with("hov_mem"), resp.hovered()));
    resp
}

struct CardMotion {
    fill: Color32,
    border_color: Color32,
    stroke: Stroke,
    fg_color: Color32,
}

fn sidebar_card_motion(ui: &egui::Ui, id: Id, selected: bool, t: &Tokens) -> CardMotion {
    let prev_hovered = ui
        .ctx()
        .data(|d| d.get_temp::<bool>(id.with("hov_mem")))
        .unwrap_or(false);
    let select_t = crate::motion::hover_factor(ui.ctx(), id.with("sel"), selected);
    let hover_t = crate::motion::hover_factor(ui.ctx(), id.with("hov"), prev_hovered && !selected);
    let rest_fill = crate::motion::lerp_color(t.field_bg, t.border.gamma_multiply(0.28), hover_t);
    let active_tint = crate::motion::lerp_color(t.field_bg, t.accent_soft, 0.45);
    let fill = crate::motion::lerp_color(rest_fill, active_tint, select_t);
    let rest_border =
        crate::motion::lerp_color(t.border, t.text_muted.gamma_multiply(0.55), hover_t);
    let border_color = crate::motion::lerp_color(rest_border, t.accent, select_t);
    let stroke = Stroke::new(crate::motion::lerp_f32(1.0, 1.85, select_t), border_color);
    let fg_color = crate::motion::lerp_color(t.text, t.accent, select_t);
    CardMotion {
        fill,
        border_color,
        stroke,
        fg_color,
    }
}

fn draw_organization_controls(
    app: &mut PaperCraftApp,
    mode: NotebookModalMode,
    ui: &mut egui::Ui,
    t: &Tokens,
) {
    let known_folders = known_library_folders(app);
    let library_tags = library_tags_with_counts(app);
    let avail_w = ui.available_width().max(150.0);

    // Row 1 labels: Folder + Favorite
    ui.horizontal(|ui| {
        ui.label(RichText::new("Folder").size(12.0).color(t.text_muted));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(RichText::new("Favorite").size(12.0).color(t.text_muted));
        });
    });
    ui.add_space(4.0);

    // Row 1 controls: compact folder dropdown + Favorite star toggle button
    let fav_btn_w = 28.0;
    let combo_w = (avail_w - fav_btn_w - 6.0).max(100.0);
    let mut folder_options = known_folders;
    let cur_folder = folder_ref(app, mode).to_string();
    if !cur_folder.is_empty()
        && !folder_options
            .iter()
            .any(|f| f.eq_ignore_ascii_case(&cur_folder))
    {
        folder_options.push(cur_folder.clone());
        folder_options.sort_by_cached_key(|path| {
            path.split('/')
                .map(str::to_lowercase)
                .collect::<Vec<String>>()
        });
    }
    let folder_display = if cur_folder.is_empty() {
        "Unfiled (no folder)".to_string()
    } else {
        display_folder_path(&cur_folder)
    };

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        studio_combo_box(
            ui,
            (mode.id_salt(), "sidebar_folder_combo"),
            RichText::new(&folder_display).size(11.5).color(t.text),
            combo_w,
            |ui| {
                if picker_option_row(
                    ui,
                    Icon::Inbox,
                    None,
                    "Unfiled (no folder)",
                    0,
                    folder_ref(app, mode).is_empty(),
                    t,
                )
                .clicked()
                {
                    folder_mut(app, mode).clear();
                }
                for option in &folder_options {
                    let depth = folder_depth(option).saturating_sub(1);
                    let active = folder_ref(app, mode).eq_ignore_ascii_case(option);
                    let icon = if active {
                        Icon::FolderOpen
                    } else {
                        Icon::Folder
                    };
                    let icon_color =
                        Some(folder_visual_colors(app.session.prefs.folder_color(option), t).icon);
                    if picker_option_row(
                        ui,
                        icon,
                        icon_color,
                        folder_leaf(option),
                        depth,
                        active,
                        t,
                    )
                    .on_hover_text(display_folder_path(option))
                    .clicked()
                    {
                        *folder_mut(app, mode) = option.clone();
                    }
                }
                ui.separator();
                if picker_option_row(
                    ui,
                    Icon::FolderPlus,
                    Some(t.accent),
                    "New Folder...",
                    0,
                    false,
                    t,
                )
                .clicked()
                {
                    app.view.folder_picker_new_open = true;
                    app.view.folder_picker_new_name.clear();
                }
            },
        );

        let fav = favorite_ref(app, mode);
        let fav_tip = if fav {
            "Favorite — click to remove star"
        } else {
            "Mark Favorite — pin in Favorites on Home"
        };
        if icon_button(ui, Icon::Star, None, fav, true, t)
            .on_hover_text(fav_tip)
            .clicked()
        {
            *favorite_mut(app, mode) = !fav;
        }
    });

    // Inline new-folder creation box when triggered from the dropdown.
    let new_folder_id = ui.make_persistent_id((mode.id_salt(), "sidebar_inline_new_folder"));
    let new_open = app.view.folder_picker_new_open;
    crate::motion::animated_collapse(ui, new_folder_id, new_open, 92.0, |ui| {
        let mut folder_buf = std::mem::take(folder_mut(app, mode));
        let mut open_flag = app.view.folder_picker_new_open;
        let mut name_buf = std::mem::take(&mut app.view.folder_picker_new_name);
        draw_inline_new_folder(
            ui,
            &folder_options,
            &mut folder_buf,
            &mut open_flag,
            &mut name_buf,
            t,
        );
        *folder_mut(app, mode) = folder_buf;
        app.view.folder_picker_new_open = open_flag;
        app.view.folder_picker_new_name = name_buf;
    });

    ui.add_space(10.0);
    ui.label(RichText::new("Tags").size(12.0).color(t.text_muted));
    ui.add_space(4.0);

    let add_btn_id = ui.make_persistent_id((mode.id_salt(), "tag_add_btn"));
    let can_add = can_accept_tag_input(tag_input_ref(app, mode), tags_ref(app, mode));
    let add_btn_w = crate::icons::compact_icon_button_width(ui, "Add");
    let input_w = (avail_w - add_btn_w - 6.0).max(80.0);

    let mut tag_enter = false;
    let mut add_clicked = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let tag_buf = tag_input_mut(app, mode);
        let tag_out = crate::form_input::draw_text_input(
            ui,
            crate::form_input::FormInputSpec::compact(
                notebook_input_id(ui, mode, "sidebar_tag_input"),
                input_w,
                "Add tags...",
            )
            .leading_icon(Some(Icon::Tag)),
            tag_buf,
            t,
        );
        tag_enter = tag_out.enter_pressed;

        let add_resp = compact_icon_button_rejectable(
            ui,
            Icon::Plus,
            Some("Add"),
            false,
            can_add,
            RejectClickOptions {
                allow_reject_click: true,
                explicit_id: Some(add_btn_id),
            },
            t,
        )
        .on_hover_text(if can_add {
            "Add entered tags"
        } else {
            "Enter one or more new tags (comma-separated)"
        });
        add_clicked = add_resp.clicked();
    });

    if add_clicked || (tag_enter && !tag_input_ref(app, mode).trim().is_empty()) {
        let mut input_val = std::mem::take(tag_input_mut(app, mode));
        let mut tags_val = std::mem::take(tags_mut(app, mode));
        let accepted = try_commit_tag_input_tokens(&input_val, &mut tags_val);
        *tags_mut(app, mode) = tags_val;
        if accepted {
            input_val.clear();
            crate::motion::clear_reject_shake(ui.ctx(), add_btn_id);
        } else {
            *tag_input_mut(app, mode) = input_val;
            if !tag_input_ref(app, mode).trim().is_empty() || add_clicked {
                crate::motion::trigger_reject_shake(ui.ctx(), add_btn_id);
            }
        }
    }

    // Active tag chips (clickable for inline rename), explicitly row-packed so `Frame`
    // containers wrap predictably within `avail_w` inside `left_sidebar_scroll`.
    let tag_snapshot = tags_ref(app, mode).to_vec();
    if !tag_snapshot.is_empty() {
        ui.add_space(6.0);
        draw_active_tag_chips(app, mode, ui, avail_w, &tag_snapshot, t);
    }

    // Quick 1-click library tag suggestions
    let unused_suggestions: Vec<String> = library_tags
        .iter()
        .map(|(name, _)| name.as_str())
        .filter(|cand| {
            !tags_ref(app, mode)
                .iter()
                .any(|existing| existing.eq_ignore_ascii_case(cand))
        })
        .take(3)
        .map(str::to_owned)
        .collect();
    if !unused_suggestions.is_empty() {
        ui.add_space(5.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
            for suggestion in &unused_suggestions {
                let sug_color = app.session.prefs.tag_color(suggestion);
                let sug_border = sug_color.map_or_else(
                    || t.control_border(),
                    |c| folder_visual_colors(Some(c), t).icon,
                );
                let chip_label = format!("+#{suggestion}");
                let galley = crate::theme::layout_button_label(
                    ui.painter(),
                    &chip_label,
                    11.5,
                    t.text_muted,
                );
                let chip_w = (galley.size().x + 16.0).ceil();
                let (chip_rect, resp) = ui.allocate_exact_size(vec2(chip_w, 24.0), Sense::click());
                if ui.is_rect_visible(chip_rect) {
                    let hov_t =
                        crate::motion::hover_factor(ui.ctx(), resp.id.with("hov"), resp.hovered());
                    let press_t = crate::motion::press_factor(
                        ui.ctx(),
                        resp.id.with("prs"),
                        resp.is_pointer_button_down_on(),
                    );
                    let fill = crate::motion::lerp_color(
                        t.secondary_btn_bg(),
                        t.secondary_btn_hover_bg(),
                        hov_t,
                    );
                    let fg = crate::motion::lerp_color(t.text_muted, t.text, hov_t);
                    let border = crate::motion::lerp_color(
                        sug_border,
                        t.accent,
                        if sug_color.is_some() {
                            hov_t * 0.35
                        } else {
                            hov_t * 0.6
                        },
                    );
                    let draw_rect = chip_rect.shrink(0.35 * press_t);
                    crate::squircle::paint_squircle(
                        ui.painter(),
                        draw_rect,
                        8.0,
                        fill,
                        Stroke::new(1.0, border),
                    );
                    let text_pos = pos2(
                        draw_rect.center().x - galley.size().x * 0.5,
                        draw_rect.center().y - galley.size().y * 0.5,
                    )
                    .round_ui();
                    ui.painter()
                        .galley_with_override_text_color(text_pos, galley, fg);
                }
                let resp = resp
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text("Click to add existing library tag");
                if resp.clicked() {
                    let tags_val = tags_mut(app, mode);
                    tags_val.push(suggestion.clone());
                    *tags_val = papercraft_doc::sanitize_notebook_tags(tags_val);
                }
            }
        });
    }
}

fn measure_tag_chip_width(ui: &egui::Ui, tag_ref: &str, editing: bool, avail_w: f32) -> f32 {
    if editing {
        let box_w = (avail_w - 64.0).clamp(64.0, 130.0);
        // Frame padding (10) + inner gaps (6) + Save icon button (~26) + close icon (16) + stroke (2)
        (box_w + 60.0).min(avail_w)
    } else {
        let text_w = egui::WidgetText::from(RichText::new(format!("#{tag_ref}")).size(11.5))
            .into_galley(
                ui,
                Some(egui::TextWrapMode::Extend),
                f32::INFINITY,
                egui::TextStyle::Body,
            )
            .size()
            .x;
        // Frame padding (12) + inner gap (3) + close icon (16) + stroke/rounding margin (4)
        (text_w + 35.0).ceil().min(avail_w)
    }
}

fn pack_tag_chip_rows(
    ui: &egui::Ui,
    tags: &[String],
    edit_index: Option<usize>,
    avail_w: f32,
    chip_gap: f32,
) -> Vec<Vec<usize>> {
    let mut rows: Vec<Vec<usize>> = Vec::new();
    let mut row_w = 0.0_f32;
    for (idx, tag_ref) in tags.iter().enumerate() {
        let chip_w = measure_tag_chip_width(ui, tag_ref, edit_index == Some(idx), avail_w);
        let fits_current = rows
            .last()
            .is_some_and(|_| row_w + chip_gap + chip_w <= avail_w + 0.5);
        if fits_current && let Some(last) = rows.last_mut() {
            last.push(idx);
            row_w += chip_gap + chip_w;
        } else {
            rows.push(vec![idx]);
            row_w = chip_w;
        }
    }
    rows
}

fn draw_tag_chip_inline_edit(
    app: &mut PaperCraftApp,
    mode: NotebookModalMode,
    ui: &mut egui::Ui,
    avail_w: f32,
    tag_snapshot: &[String],
    idx: usize,
    t: &Tokens,
) -> (bool, bool) {
    let mut cancel_edit = false;
    let mut commit_edit = false;
    let edit_id = notebook_input_id(ui, mode, ("inline_tag_edit", idx));
    let save_btn_id = ui.make_persistent_id((mode.id_salt(), "inline_tag_save", idx));
    let valid_edit = can_commit_inline_tag_edit(tag_snapshot, idx, &app.view.tag_edit_draft);
    let box_w = (avail_w - 64.0).clamp(64.0, 130.0);
    egui::Frame::NONE
        .fill(t.field_bg)
        .stroke(Stroke::new(1.2, t.accent))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(5, 2))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                let edit_resp = ui.add_sized(
                    [box_w, 20.0],
                    egui::TextEdit::singleline(&mut app.view.tag_edit_draft)
                        .id(edit_id)
                        .frame(egui::Frame::NONE)
                        .margin(Margin::ZERO)
                        .align(Align2::LEFT_CENTER)
                        .font(FontId::proportional(11.0)),
                );
                if app.view.tag_edit_focus_pending {
                    edit_resp.request_focus();
                    app.view.tag_edit_focus_pending = false;
                }
                crate::record_text_edit_snapshot(
                    ui.ctx(),
                    &edit_resp,
                    &app.view.tag_edit_draft,
                    false,
                    false,
                );
                if edit_resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    commit_edit = true;
                }
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    cancel_edit = true;
                }

                let ok_resp = compact_icon_button_rejectable(
                    ui,
                    Icon::Check,
                    None,
                    true,
                    valid_edit,
                    RejectClickOptions {
                        allow_reject_click: true,
                        explicit_id: Some(save_btn_id),
                    },
                    t,
                )
                .on_hover_text(if valid_edit {
                    "Save tag edit"
                } else {
                    "Enter a unique non-empty tag name"
                });
                if ok_resp.clicked() {
                    commit_edit = true;
                }
                if chip_close_button(ui, "Cancel tag edit", t.text_muted, t).clicked() {
                    cancel_edit = true;
                }
            });
        });
    (cancel_edit, commit_edit)
}

fn draw_active_tag_chips(
    app: &mut PaperCraftApp,
    mode: NotebookModalMode,
    ui: &mut egui::Ui,
    avail_w: f32,
    tag_snapshot: &[String],
    t: &Tokens,
) {
    let chip_gap = 4.0;
    let rows = pack_tag_chip_rows(ui, tag_snapshot, app.view.tag_edit_index, avail_w, chip_gap);
    let mut remove_idx = None;
    let mut start_edit_idx = None;
    let mut cancel_edit = false;
    let mut commit_edit = false;

    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = chip_gap;
        for row in &rows {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = chip_gap;
                for &idx in row {
                    let tag_ref = &tag_snapshot[idx];
                    if app.view.tag_edit_index == Some(idx) {
                        let (cancel, commit) =
                            draw_tag_chip_inline_edit(app, mode, ui, avail_w, tag_snapshot, idx, t);
                        cancel_edit |= cancel;
                        commit_edit |= commit;
                    } else {
                        let tag_color = app.session.prefs.tag_color(tag_ref);
                        let vis = folder_visual_colors(tag_color, t);
                        let border_color = if tag_color.is_some() {
                            vis.icon
                        } else {
                            t.accent
                        };
                        egui::Frame::NONE
                            .fill(vis.soft_fill)
                            .stroke(Stroke::new(1.0, border_color))
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(Margin::symmetric(6, 2))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 3.0;
                                    if ui
                                        .add(
                                            egui::Label::new(
                                                RichText::new(format!("#{tag_ref}"))
                                                    .size(11.5)
                                                    .color(vis.selected_text),
                                            )
                                            .sense(Sense::click()),
                                        )
                                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                                        .on_hover_text("Click to rename tag")
                                        .clicked()
                                    {
                                        start_edit_idx = Some(idx);
                                    }
                                    if chip_close_button(ui, "Remove tag", vis.selected_text, t)
                                        .clicked()
                                    {
                                        remove_idx = Some(idx);
                                    }
                                });
                            });
                    }
                }
            });
        }
    });

    if cancel_edit {
        app.view.tag_edit_index = None;
        app.view.tag_edit_draft.clear();
        app.view.tag_edit_focus_pending = false;
    } else if commit_edit {
        let save_btn_id = ui.make_persistent_id((
            mode.id_salt(),
            "inline_tag_save",
            app.view.tag_edit_index.unwrap_or(0),
        ));
        let mut tags_val = std::mem::take(tags_mut(app, mode));
        let accepted = try_commit_active_tag_edit(
            &mut tags_val,
            &mut app.view.tag_edit_index,
            &mut app.view.tag_edit_draft,
            &mut app.view.tag_edit_focus_pending,
        );
        *tags_mut(app, mode) = tags_val;
        if accepted {
            crate::motion::clear_reject_shake(ui.ctx(), save_btn_id);
        } else {
            crate::motion::trigger_reject_shake(ui.ctx(), save_btn_id);
        }
    } else if let Some(idx) = start_edit_idx {
        let mut tags_val = std::mem::take(tags_mut(app, mode));
        let _ = try_commit_active_tag_edit(
            &mut tags_val,
            &mut app.view.tag_edit_index,
            &mut app.view.tag_edit_draft,
            &mut app.view.tag_edit_focus_pending,
        );
        if idx < tags_val.len() {
            app.view.tag_edit_index = Some(idx);
            app.view.tag_edit_draft = tags_val[idx].clone();
            app.view.tag_edit_focus_pending = true;
        }
        *tags_mut(app, mode) = tags_val;
    } else if let Some(rm_idx) = remove_idx {
        if rm_idx < tags_ref(app, mode).len() {
            tags_mut(app, mode).remove(rm_idx);
        }
        if app.view.tag_edit_index == Some(rm_idx) {
            app.view.tag_edit_index = None;
            app.view.tag_edit_draft.clear();
        } else if let Some(edit_i) = app.view.tag_edit_index
            && edit_i > rm_idx
        {
            app.view.tag_edit_index = Some(edit_i - 1);
        }
    }
}

fn draw_right_top_bar(
    app: &mut PaperCraftApp,
    mode: NotebookModalMode,
    ui: &mut egui::Ui,
    top_rect: Rect,
    t: &Tokens,
) -> (bool, Rect) {
    let inner = top_rect.shrink2(vec2(EDGE_PAD, 12.0));
    let tight_bar = inner.width() < 550.0;
    let combo_w = if inner.width() < 440.0 {
        96.0
    } else if tight_bar {
        112.0
    } else {
        130.0
    };

    let mut bar_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(inner)
            .layout(Layout::left_to_right(Align::Center)),
    );
    bar_ui.spacing_mut().item_spacing.x = 8.0;

    draw_page_size_combo(app, mode, &mut bar_ui, combo_w, t);
    draw_paper_color_combo(app, mode, &mut bar_ui, combo_w - 2.0, t);

    bar_ui
        .with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let close_resp = icon_button(ui, Icon::Close, None, false, true, t)
                .on_hover_text("Close dialog (Esc)");
            draw_orientation_toggle(app, mode, ui, t);
            (close_resp.clicked(), close_resp.rect)
        })
        .inner
}

fn draw_page_size_combo(
    app: &mut PaperCraftApp,
    mode: NotebookModalMode,
    ui: &mut egui::Ui,
    width: f32,
    t: &Tokens,
) {
    let fmt = *paper_format(app, mode);
    let orient = fmt.orientation;
    let current = fmt.preset;
    let selected_label = page_size_display_label(current, orient);

    studio_combo_box(
        ui,
        (mode.id_salt(), "page_size_combo"),
        RichText::new(selected_label).size(12.0).color(t.text),
        width,
        |ui| {
            for &preset in PageResolutionPreset::ALL {
                let active = preset == current;
                let title = page_size_display_label(preset, orient);
                let dims = if preset == PageResolutionPreset::Custom {
                    format!(
                        "{} × {} pt",
                        fmt.custom_width.clamp(64, 8192),
                        fmt.custom_height.clamp(64, 8192)
                    )
                } else {
                    let (w, h) = preset.dimensions_with_orientation(orient);
                    format!("{w} × {h} pt")
                };
                if draw_combo_option_with_meta(ui, title, &dims, active, t).clicked() {
                    paper_format_mut(app, mode).select_preset(preset);
                }
            }
        },
    )
    .response
    .on_hover_text("Choose sheet size and aspect ratio");
}

fn draw_paper_color_combo(
    app: &mut PaperCraftApp,
    mode: NotebookModalMode,
    ui: &mut egui::Ui,
    width: f32,
    t: &Tokens,
) {
    let current = paper_color(app, mode);
    ui.scope(|ui| {
        let spacing = ui.spacing_mut();
        spacing.interact_size.y = 28.0;
        spacing.button_padding = egui::vec2(10.0, 4.0);
        egui::ComboBox::from_id_salt((mode.id_salt(), "paper_color_combo"))
            .selected_text(RichText::new(current.label()).size(12.0).color(t.text))
            .width(width)
            .height(420.0)
            .show_ui(ui, |ui| {
                for (idx, &color) in PaperColor::ALL.iter().enumerate() {
                    if idx == 4 || idx == 8 {
                        let (sep_rect, _) = ui.allocate_exact_size(
                            vec2(ui.available_width().max(180.0), 7.0),
                            Sense::hover(),
                        );
                        if ui.is_rect_visible(sep_rect) {
                            let y = sep_rect.center().y;
                            ui.painter().line_segment(
                                [
                                    pos2(sep_rect.left() + 8.0, y),
                                    pos2(sep_rect.right() - 8.0, y),
                                ],
                                Stroke::new(1.0, t.border.gamma_multiply(0.65)),
                            );
                        }
                    }
                    let active = color == current;
                    if draw_paper_color_combo_row(ui, color, active, t).clicked() {
                        *paper_color_mut(app, mode) = color;
                    }
                }
            })
            .response
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text("Choose paper sheet tint")
    });
}

fn draw_combo_option_with_meta(
    ui: &mut egui::Ui,
    title: &str,
    meta: &str,
    selected: bool,
    t: &Tokens,
) -> egui::Response {
    let row_w = ui.available_width().max(210.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(row_w, 28.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let hov_t = crate::motion::hover_factor(ui.ctx(), resp.id.with("hov"), resp.hovered());
        let sel_t = crate::motion::select_factor(ui.ctx(), resp.id.with("sel"), selected);
        let hov_fill =
            crate::motion::lerp_color(Color32::TRANSPARENT, t.border.gamma_multiply(0.45), hov_t);
        let row_fill = crate::motion::lerp_color(hov_fill, t.accent_soft, sel_t);
        if row_fill.a() > 0 {
            p.rect_filled(rect, CornerRadius::same(5), row_fill);
        }
        let fg = crate::motion::lerp_color(t.text, t.accent, sel_t);
        let title_galley = p.layout_no_wrap(title.to_string(), FontId::proportional(12.0), fg);
        p.galley(
            pos2(
                rect.left() + 9.0,
                rect.center().y - title_galley.size().y * 0.5,
            ),
            title_galley,
            fg,
        );
        let meta_color =
            crate::motion::lerp_color(t.text_muted, t.accent.gamma_multiply(0.85), sel_t);
        let meta_galley = p.layout_no_wrap(
            meta.to_string(),
            crate::theme::ui_regular_font(10.5),
            meta_color,
        );
        let meta_x =
            rect.right() - crate::motion::lerp_f32(10.0, 26.0, sel_t) - meta_galley.size().x;
        p.galley(
            pos2(meta_x, rect.center().y - meta_galley.size().y * 0.5),
            meta_galley,
            meta_color,
        );
        if sel_t > 0.02 {
            let check = Rect::from_center_size(
                pos2(rect.right() - 13.0, rect.center().y),
                vec2(12.0, 12.0),
            );
            paint_icon(
                p,
                check,
                Icon::Check,
                t.accent_icon_fg().gamma_multiply(sel_t),
            );
        }
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn draw_paper_color_combo_row(
    ui: &mut egui::Ui,
    color: PaperColor,
    selected: bool,
    t: &Tokens,
) -> egui::Response {
    let row_w = ui.available_width().max(180.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(row_w, 28.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let hov_t = crate::motion::hover_factor(ui.ctx(), resp.id.with("hov"), resp.hovered());
        let sel_t = crate::motion::select_factor(ui.ctx(), resp.id.with("sel"), selected);
        let hov_fill =
            crate::motion::lerp_color(Color32::TRANSPARENT, t.border.gamma_multiply(0.45), hov_t);
        let row_fill = crate::motion::lerp_color(hov_fill, t.accent_soft, sel_t);
        if row_fill.a() > 0 {
            p.rect_filled(rect, CornerRadius::same(5), row_fill);
        }
        let swatch_rect =
            Rect::from_center_size(pos2(rect.left() + 18.0, rect.center().y), vec2(18.0, 14.0));
        paint_tint_chip_swatch(
            p,
            swatch_rect,
            color,
            crate::motion::lerp_color(t.border, t.accent, sel_t),
        );
        let fg = crate::motion::lerp_color(t.text, t.accent, sel_t);
        let galley = p.layout_no_wrap(color.label().to_string(), FontId::proportional(12.0), fg);
        p.galley(
            pos2(
                swatch_rect.right() + 8.0,
                rect.center().y - galley.size().y * 0.5,
            ),
            galley,
            fg,
        );
        if sel_t > 0.02 {
            let check = Rect::from_center_size(
                pos2(rect.right() - 13.0, rect.center().y),
                vec2(12.0, 12.0),
            );
            paint_icon(
                p,
                check,
                Icon::Check,
                t.accent_icon_fg().gamma_multiply(sel_t),
            );
        }
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(color.description())
}

fn draw_orientation_toggle(
    app: &mut PaperCraftApp,
    mode: NotebookModalMode,
    ui: &mut egui::Ui,
    t: &Tokens,
) {
    let track_id = ui.make_persistent_id((mode.id_salt(), "orientation_toggle"));
    let seg_w = 28.0;
    let seg_h = 24.0;
    let pad = 2.0;
    let gap = 2.0;
    let track_w = pad * 2.0 + seg_w * 2.0 + gap;
    let track_h = seg_h + pad * 2.0;
    let (track_rect, _) = ui.allocate_exact_size(vec2(track_w, track_h), Sense::hover());

    let seg_rects = [
        Rect::from_min_size(
            pos2(track_rect.left() + pad, track_rect.top() + pad),
            vec2(seg_w, seg_h),
        ),
        Rect::from_min_size(
            pos2(
                track_rect.left() + pad + seg_w + gap,
                track_rect.top() + pad,
            ),
            vec2(seg_w, seg_h),
        ),
    ];
    let orientations = [PageOrientation::Portrait, PageOrientation::Landscape];
    let active_idx = usize::from(paper_format(app, mode).orientation == PageOrientation::Landscape);

    let mut hovered = [false; 2];
    for idx in 0..2 {
        let seg_resp = ui
            .interact(seg_rects[idx], track_id.with(("seg", idx)), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(orientations[idx].short_hint());
        hovered[idx] = seg_resp.hovered();
        if seg_resp.clicked() {
            paper_format_mut(app, mode).set_orientation(orientations[idx]);
        }
    }

    if ui.is_rect_visible(track_rect) {
        let p = ui.painter();
        p.rect_filled(track_rect, CornerRadius::same(7), t.segmented_track_bg());

        let target_x = seg_rects[active_idx].left() - track_rect.left();
        let anim_x = track_rect.left()
            + crate::motion::eased_value_with_easing(
                ui.ctx(),
                track_id.with("pill_x"),
                target_x,
                crate::motion::SWITCH_DURATION_S,
                crate::motion::ease_standard,
            );
        let pill_rect = Rect::from_min_size(pos2(anim_x, seg_rects[0].top()), vec2(seg_w, seg_h));
        p.rect(
            pill_rect,
            CornerRadius::same(5),
            t.accent_soft,
            Stroke::new(1.2, t.accent),
            StrokeKind::Inside,
        );

        for idx in 0..2 {
            let is_active = idx == active_idx;
            let hov_t = crate::motion::hover_factor(
                ui.ctx(),
                track_id.with(("hov", idx)),
                !is_active && hovered[idx],
            );
            let sel_t =
                crate::motion::select_factor(ui.ctx(), track_id.with(("sel", idx)), is_active);
            if hov_t > 0.02 {
                p.rect_filled(
                    seg_rects[idx],
                    CornerRadius::same(5),
                    t.border.gamma_multiply(0.35 * hov_t),
                );
            }
            let glyph_size = if idx == 0 {
                vec2(9.0, 13.0)
            } else {
                vec2(13.0, 9.0)
            };
            let glyph_rect = Rect::from_center_size(seg_rects[idx].center(), glyph_size);
            let fg = crate::motion::lerp_color(t.text_muted, t.accent, sel_t);
            p.rect_stroke(
                glyph_rect,
                CornerRadius::same(2),
                Stroke::new(1.4, fg),
                StrokeKind::Inside,
            );
            let line_y = glyph_rect.top() + 3.2;
            p.line_segment(
                [
                    pos2(glyph_rect.left() + 2.2, line_y),
                    pos2(glyph_rect.right() - 2.2, line_y),
                ],
                Stroke::new(0.9, fg.gamma_multiply(0.75)),
            );
        }
    }
}

fn draw_custom_dimensions_collapse(
    app: &mut PaperCraftApp,
    mode: NotebookModalMode,
    ui: &mut egui::Ui,
    pinned: bool,
    t: &Tokens,
) {
    let custom_open = paper_format(app, mode).preset == PageResolutionPreset::Custom;
    let collapse_id = ui.make_persistent_id((mode.id_salt(), "custom_dims_bar"));
    let target_h = if pinned { 58.0 } else { 42.0 };
    crate::motion::animated_collapse(ui, collapse_id, custom_open, target_h, |ui| {
        let mut draw_dims_card = |ui: &mut egui::Ui| {
            egui::Frame::NONE
                .fill(t.panel_bg)
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    crate::theme::studio_wrapped_row(ui, vec2(8.0, 4.0), 26.0, |ui| {
                        let fmt = *paper_format(app, mode);
                        let mut w_val = fmt.custom_width.clamp(64, 8192);
                        let mut h_val = fmt.custom_height.clamp(64, 8192);
                        ui.label(RichText::new("Width").size(11.0).color(t.text_muted));
                        let w_resp = ui.add(
                            egui::DragValue::new(&mut w_val)
                                .range(64..=8192)
                                .speed(8.0)
                                .suffix(" pt"),
                        );
                        ui.label(RichText::new("×").size(11.5).color(t.text_muted));
                        ui.label(RichText::new("Height").size(11.0).color(t.text_muted));
                        let h_resp = ui.add(
                            egui::DragValue::new(&mut h_val)
                                .range(64..=8192)
                                .speed(8.0)
                                .suffix(" pt"),
                        );
                        if w_resp.changed() || h_resp.changed() {
                            paper_format_mut(app, mode).set_custom_dimensions(w_val, h_val);
                        }
                        if compact_icon_button(ui, Icon::RotateCw, None, false, true, t)
                            .on_hover_text("Swap custom width and height")
                            .clicked()
                        {
                            paper_format_mut(app, mode).swap_dimensions();
                        }
                    });
                });
        };
        if pinned {
            egui::Frame::NONE
                .inner_margin(Margin::symmetric(16, 10))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width().max(160.0));
                    draw_dims_card(ui);
                });
        } else {
            draw_dims_card(ui);
            ui.add_space(10.0);
        }
    });
}

fn draw_settings_scope_banner(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    let page_count = app.session.doc.page_count().max(1);
    if page_count <= 1 {
        return;
    }
    let all_label = format!("All {page_count} Pages");
    let options = [
        SwitchOption::new(
            None,
            Some("This Page Only"),
            "Update only the active page's dimensions, tint, rotation, or template",
            true,
        ),
        SwitchOption::new(
            None,
            Some(all_label.as_str()),
            "Apply paper style, tint, rotation, and size across every page",
            true,
        ),
    ];
    egui::Frame::NONE
        .fill(t.panel_bg)
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            crate::theme::studio_wrapped_row(ui, vec2(8.0, 4.0), 28.0, |ui| {
                crate::theme::studio_row_label(
                    ui,
                    RichText::new("Apply to:").size(11.5).color(t.text_muted),
                    28.0,
                );
                let (picked, _) = segmented_switch(
                    ui,
                    "nb_settings_scope_switch",
                    &options,
                    Some(usize::from(app.view.page_setup_apply_all)),
                    SwitchLayout::Compact,
                    t,
                );
                if let Some(idx) = picked {
                    app.view.page_setup_apply_all = idx == 1;
                }
            });
        });
    ui.add_space(10.0);
}

fn draw_settings_custom_backdrop_banner(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    if app.view.page_setup_clear_custom {
        return;
    }
    let is_pdf = app.session.doc.pdf_backdrop.is_some();
    let is_img = app.session.doc.custom_image_backdrop.is_some();
    if !is_pdf && !is_img {
        return;
    }
    let kind_label = if is_pdf {
        "Custom PDF backdrop active on this page"
    } else {
        "Custom image backdrop active on this page"
    };
    egui::Frame::NONE
        .fill(t.accent_soft)
        .stroke(Stroke::new(1.0, t.accent))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(10, 7))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
                let (ic_rect, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                paint_icon(ui.painter(), ic_rect, Icon::Image, t.accent_icon_fg());
                ui.label(
                    RichText::new(kind_label)
                        .size(11.5)
                        .strong()
                        .color(t.accent),
                );
                if compact_icon_button(ui, Icon::Paper, Some("Use Paper Template"), false, true, t)
                    .on_hover_text(
                        "Clear the imported backdrop and switch back to ruled/blank paper",
                    )
                    .clicked()
                {
                    app.view.page_setup_clear_custom = true;
                    app.view.page_setup_custom_template_id = None;
                }
            });
        });
    ui.add_space(10.0);
}

#[allow(clippy::too_many_arguments)]
fn draw_right_gallery(
    app: &mut PaperCraftApp,
    mode: NotebookModalMode,
    ui: &mut egui::Ui,
    gallery_outer: Rect,
    flow_opacity: f32,
    flow_offset_x: f32,
    t: &Tokens,
) -> Rect {
    let mut gallery_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(gallery_outer)
            .layout(Layout::top_down(Align::Min)),
    );
    gallery_ui.set_clip_rect(gallery_outer.intersect(ui.clip_rect()));

    let pad_x = 16.0;
    let pad_y = 12.0;
    let content_w = (gallery_outer.width() - pad_x * 2.0 - 6.0).max(200.0);
    let section = BrowseSection::from_step(current_step(app, mode));
    let scroll_salt = match section {
        BrowseSection::Cover => "cover_gallery_scroll",
        BrowseSection::Paper => "paper_gallery_scroll",
    };

    let gallery_scroll_id = gallery_ui.make_persistent_id((mode.id_salt(), scroll_salt));
    let pending_y = crate::scrollbar::take_pending_offset(gallery_ui.ctx(), gallery_scroll_id);
    let mut area = egui::ScrollArea::vertical()
        .id_salt((mode.id_salt(), scroll_salt))
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .auto_shrink([false, false]);
    if let Some(y) = pending_y {
        area = area.vertical_scroll_offset(y).animated(false);
    }
    let scroll_out = area.show(&mut gallery_ui, |ui| {
        egui::Frame::NONE
            .inner_margin(Margin::symmetric(pad_x as i8, pad_y as i8))
            .show(ui, |ui| {
                ui.set_width(content_w);
                ui.spacing_mut().item_spacing.y = 0.0;

                crate::motion::show_flow_content(ui, flow_opacity, flow_offset_x, |ui| {
                    if mode == NotebookModalMode::Settings {
                        draw_settings_scope_banner(app, ui, t);
                        if section == BrowseSection::Paper {
                            draw_settings_custom_backdrop_banner(app, ui, t);
                        }
                    }

                    match section {
                        BrowseSection::Cover => draw_cover_gallery(app, mode, ui, t),
                        BrowseSection::Paper => draw_paper_gallery(app, mode, ui, t),
                    }
                });
            });
    });
    if scroll_out.inner_rect.width() >= 24.0 {
        let rail_right = scroll_out.inner_rect.right() - 2.0;
        let rail_top = scroll_out.inner_rect.top() + 4.0;
        let rail_bottom = (scroll_out.inner_rect.bottom() - 4.0).max(rail_top);
        let rail_rect = Rect::from_min_max(
            pos2(rail_right - 14.0, rail_top),
            pos2(rail_right, rail_bottom),
        );
        crate::scrollbar::attach_vertical_in_gutter(
            &mut gallery_ui,
            app,
            &scroll_out,
            rail_rect,
            2.0,
            14.0,
            true,
            t,
        );
    }

    gallery_outer.shrink2(vec2(pad_x, pad_y))
}

struct CustomCoverGalleryItem {
    embedded: papercraft_doc::EmbeddedCoverImage,
    in_prefs: bool,
}

fn collect_custom_cover_items(
    app: &PaperCraftApp,
    mode: NotebookModalMode,
) -> Vec<CustomCoverGalleryItem> {
    let mut items: Vec<CustomCoverGalleryItem> = app
        .session
        .prefs
        .custom_covers
        .iter()
        .filter_map(|cov| {
            cov.to_embedded().map(|embedded| CustomCoverGalleryItem {
                embedded,
                in_prefs: true,
            })
        })
        .collect();
    if mode == NotebookModalMode::Settings
        && !app.view.notebook_settings_clear_custom_cover
        && let Some(emb) = app
            .session
            .doc
            .custom_cover
            .as_ref()
            .and_then(papercraft_doc::EmbeddedCoverImage::sanitized)
        && !items
            .iter()
            .any(|item| !emb.id.is_empty() && item.embedded.id == emb.id)
    {
        items.push(CustomCoverGalleryItem {
            embedded: emb,
            in_prefs: false,
        });
    }
    items
}

#[allow(clippy::too_many_arguments)]
fn draw_custom_cover_card(
    ui: &mut egui::Ui,
    id: Id,
    fallback_cover: NotebookCover,
    item: &CustomCoverGalleryItem,
    dims: (u32, u32),
    selected: bool,
    t: &Tokens,
) -> (bool, bool) {
    let tip = if item.in_prefs {
        format!("Use custom cover \"{}\"", item.embedded.name)
    } else {
        format!(
            "Current embedded cover \"{}\" (kept with this notebook)",
            item.embedded.name
        )
    };
    let card_resp = draw_gallery_card(
        ui,
        id,
        &item.embedded.name,
        &tip,
        selected,
        t,
        |ui, thumb_rect, border_col| {
            let book = crate::cover_art::adaptive_notebook_cover_rect(thumb_rect, dims, false, 0.0);
            crate::cover_art::paint_notebook_cover_with_custom(
                ui.painter(),
                book,
                fallback_cover,
                Some(&item.embedded),
                border_col,
            );
        },
    );
    let mut delete_clicked = false;
    let mut delete_hovered = false;
    if item.in_prefs {
        let card_rect = card_resp.rect;
        let btn_rect = Rect::from_min_size(
            pos2(card_rect.right() - 22.0, card_rect.top() + 4.0),
            vec2(18.0, 18.0),
        );
        let mut del_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(btn_rect)
                .layout(Layout::centered_and_justified(egui::Direction::LeftToRight)),
        );
        let del_resp = chip_close_button(&mut del_ui, "Delete saved cover", t.text_muted, t);
        delete_hovered = del_resp.hovered();
        delete_clicked = del_resp.clicked();
    }
    (
        card_resp.clicked() && !delete_clicked && !delete_hovered,
        delete_clicked,
    )
}

fn collapse_custom_color_studio(app: &mut PaperCraftApp) {
    app.view.cover_color_draft.open = false;
}

fn apply_selected_custom_cover(
    app: &mut PaperCraftApp,
    mode: NotebookModalMode,
    item: &CustomCoverGalleryItem,
) {
    match mode {
        NotebookModalMode::New => {
            if item.in_prefs {
                app.view.new_notebook_custom_cover_id = Some(item.embedded.id.clone());
            }
        }
        NotebookModalMode::Settings => {
            app.view.notebook_settings_custom_cover_id =
                item.in_prefs.then(|| item.embedded.id.clone());
            app.view.notebook_settings_clear_custom_cover = false;
        }
    }
    collapse_custom_color_studio(app);
}

fn draw_custom_covers_section(
    app: &mut PaperCraftApp,
    mode: NotebookModalMode,
    ui: &mut egui::Ui,
    dims: (u32, u32),
    cols: usize,
    t: &Tokens,
) {
    let can_edit = !(mode == NotebookModalMode::Settings && app.session.is_read_only());
    let fallback_cover = cover(app, mode);
    let items = collect_custom_cover_items(app, mode);
    let mut selected_item: Option<CustomCoverGalleryItem> = None;
    let mut delete_id: Option<String> = None;

    draw_collapsible_category(
        ui,
        (mode.id_salt(), "cover_uploaded"),
        "Custom Covers",
        true,
        t,
        |ui| {
            ui.label(
                RichText::new(
                    "Upload PNG, JPG, WebP, GIF, BMP, or SVG artwork to reuse across notebooks.",
                )
                .size(11.0)
                .color(t.text_muted),
            );
            ui.add_space(6.0);
            let upload_tip = if can_edit {
                "Choose an image file to save and apply as a custom notebook cover"
            } else {
                "Disabled in Read-Only mode"
            };
            if secondary_action_button(ui, "Upload Cover Image", can_edit, t)
                .on_hover_text(upload_tip)
                .clicked()
            {
                let target = match mode {
                    NotebookModalMode::New => crate::PendingCoverImport::NewNotebook,
                    NotebookModalMode::Settings => crate::PendingCoverImport::NotebookSettings,
                };
                app.trigger_import_custom_cover(target);
            }
            if let Some(ref err) = app.view.cover_import_error {
                ui.add_space(4.0);
                ui.label(RichText::new(err).size(11.0).color(t.danger_fg));
            }
            if !items.is_empty() {
                ui.add_space(8.0);
                let active_id = active_custom_cover_id(app, mode).map(str::to_owned);
                let embedded_selected = mode == NotebookModalMode::Settings
                    && !app.view.notebook_settings_clear_custom_cover
                    && active_id.is_none();
                draw_card_grid(ui, &items, cols, |col_ui, item| {
                    let is_selected = if item.in_prefs {
                        active_id.as_deref() == Some(item.embedded.id.as_str())
                    } else {
                        embedded_selected
                    };
                    let tile_id = col_ui.make_persistent_id((
                        mode.id_salt(),
                        "cover_uploaded_tile",
                        &item.embedded.id,
                        &item.embedded.name,
                    ));
                    let (sel, del) = draw_custom_cover_card(
                        col_ui,
                        tile_id,
                        fallback_cover,
                        item,
                        dims,
                        is_selected,
                        t,
                    );
                    if sel {
                        selected_item = Some(CustomCoverGalleryItem {
                            embedded: item.embedded.clone(),
                            in_prefs: item.in_prefs,
                        });
                    }
                    if del {
                        delete_id = Some(item.embedded.id.clone());
                    }
                });
            }
        },
    );

    if let Some(item) = selected_item {
        apply_selected_custom_cover(app, mode, &item);
    }
    if let Some(id) = delete_id {
        if app.view.new_notebook_custom_cover_id.as_deref() == Some(id.as_str()) {
            app.view.new_notebook_custom_cover_id = None;
        }
        if app.view.notebook_settings_custom_cover_id.as_deref() == Some(id.as_str()) {
            app.view.notebook_settings_custom_cover_id = None;
        }
        let _ = app
            .session
            .execute("cover.delete", &serde_json::json!({ "id": id }));
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_cover_category_section(
    app: &mut PaperCraftApp,
    mode: NotebookModalMode,
    ui: &mut egui::Ui,
    category: papercraft_doc::CoverCategory,
    has_custom_cover: bool,
    dims: (u32, u32),
    cols: usize,
    t: &Tokens,
) {
    draw_collapsible_category(
        ui,
        (mode.id_salt(), category.id_key()),
        category.label(),
        true,
        t,
        |ui| {
            if category == papercraft_doc::CoverCategory::Classic {
                let mut items: Vec<Option<NotebookCover>> =
                    category.covers().iter().copied().map(Some).collect();
                // Append the multicolor Custom Color card right inside Classic Hardcovers.
                items.push(None);
                draw_card_grid(ui, &items, cols, |col_ui, &entry| match entry {
                    Some(cand) => {
                        let selected = !has_custom_cover && cover(app, mode) == cand;
                        let tile_id = col_ui.make_persistent_id((
                            mode.id_salt(),
                            category.id_key(),
                            cand.label(),
                        ));
                        if draw_gallery_card(
                            col_ui,
                            tile_id,
                            cand.label(),
                            cand.description(),
                            selected,
                            t,
                            |ui, thumb_rect, border_col| {
                                let book = crate::cover_art::adaptive_notebook_cover_rect(
                                    thumb_rect, dims, false, 0.0,
                                );
                                crate::cover_art::paint_notebook_cover(
                                    ui.painter(),
                                    book,
                                    cand,
                                    border_col,
                                );
                            },
                        )
                        .clicked()
                        {
                            clear_custom_cover_selection(app, mode);
                            *cover_mut(app, mode) = cand;
                            app.view.cover_color_draft.set_color(cand.primary_color());
                            collapse_custom_color_studio(app);
                        }
                    }
                    None => {
                        let current = cover(app, mode);
                        let selected = !has_custom_cover && current.is_custom();
                        let tip = if selected {
                            format!(
                                "{} — click to open or hide the custom color picker",
                                current.display_label()
                            )
                        } else {
                            "Pick any solid cover color — click to open the HSV/Hex color picker"
                                .to_string()
                        };
                        let tile_id = col_ui.make_persistent_id((
                            mode.id_salt(),
                            category.id_key(),
                            "custom_color_picker_card",
                        ));
                        if draw_gallery_card(
                            col_ui,
                            tile_id,
                            "Custom Color",
                            &tip,
                            selected,
                            t,
                            |ui, thumb_rect, border_col| {
                                let book = crate::cover_art::adaptive_notebook_cover_rect(
                                    thumb_rect, dims, false, 0.0,
                                );
                                crate::cover_art::paint_custom_color_cover_card(
                                    ui.painter(),
                                    book,
                                    border_col,
                                );
                                if selected {
                                    let dot_c = pos2(book.right() - 6.0, book.bottom() - 6.0);
                                    let dot_fill =
                                        crate::theme::to_color32(current.primary_color());
                                    ui.painter().circle_filled(dot_c, 6.0, t.panel_bg);
                                    ui.painter().circle_filled(dot_c, 4.5, dot_fill);
                                    ui.painter().circle_stroke(
                                        dot_c,
                                        4.5,
                                        Stroke::new(0.8, t.border),
                                    );
                                }
                            },
                        )
                        .clicked()
                        {
                            clear_custom_cover_selection(app, mode);
                            if selected && app.view.cover_color_draft.open {
                                app.view.cover_color_draft.open = false;
                            } else {
                                let picked = app.view.cover_color_draft.current_color();
                                *cover_mut(app, mode) = NotebookCover::from_color(picked);
                                app.view.cover_color_draft.open = true;
                            }
                        }
                    }
                });

                if app.view.cover_color_draft.open {
                    ui.add_space(10.0);
                    ui.label(
                        RichText::new(
                            "Pick any solid cover color with HSV sliders, quick swatches, or a #RRGGBB hex code.",
                        )
                        .size(11.0)
                        .color(t.text_muted),
                    );
                    ui.add_space(6.0);
                    let prev_cover = cover(app, mode);
                    let mut cover_val = prev_cover;
                    let done_clicked = draw_inline_custom_cover_studio(
                        ui,
                        &mut cover_val,
                        &mut app.view.cover_color_draft,
                        t,
                    );
                    if cover_val != prev_cover {
                        clear_custom_cover_selection(app, mode);
                        *cover_mut(app, mode) = cover_val;
                    }
                    if done_clicked {
                        app.view.cover_color_draft.open = false;
                    }
                }
            } else {
                draw_card_grid(ui, category.covers(), cols, |col_ui, &cand| {
                    let selected = !has_custom_cover && cover(app, mode) == cand;
                    let tile_id = col_ui.make_persistent_id((
                        mode.id_salt(),
                        category.id_key(),
                        cand.label(),
                    ));
                    if draw_gallery_card(
                        col_ui,
                        tile_id,
                        cand.label(),
                        cand.description(),
                        selected,
                        t,
                        |ui, thumb_rect, border_col| {
                            let book = crate::cover_art::adaptive_notebook_cover_rect(
                                thumb_rect, dims, false, 0.0,
                            );
                            crate::cover_art::paint_notebook_cover(
                                ui.painter(),
                                book,
                                cand,
                                border_col,
                            );
                        },
                    )
                    .clicked()
                    {
                        clear_custom_cover_selection(app, mode);
                        *cover_mut(app, mode) = cand;
                        app.view.cover_color_draft.set_color(cand.primary_color());
                        collapse_custom_color_studio(app);
                    }
                });
            }
        },
    );
}

fn draw_cover_gallery(
    app: &mut PaperCraftApp,
    mode: NotebookModalMode,
    ui: &mut egui::Ui,
    t: &Tokens,
) {
    let cols = gallery_columns(ui.available_width());
    let dims = paper_effective_dims(app, mode);
    let has_custom_cover = active_custom_cover_preview(app, mode).is_some();

    draw_cover_category_section(
        app,
        mode,
        ui,
        papercraft_doc::CoverCategory::NoCover,
        has_custom_cover,
        dims,
        cols,
        t,
    );
    ui.add_space(GALLERY_SECTION_GAP);

    draw_custom_covers_section(app, mode, ui, dims, cols, t);

    for &category in papercraft_doc::CoverCategory::ALL {
        if category == papercraft_doc::CoverCategory::NoCover {
            continue;
        }
        ui.add_space(GALLERY_SECTION_GAP);
        draw_cover_category_section(app, mode, ui, category, has_custom_cover, dims, cols, t);
    }
}

fn draw_paper_gallery(
    app: &mut PaperCraftApp,
    mode: NotebookModalMode,
    ui: &mut egui::Ui,
    t: &Tokens,
) {
    let cols = gallery_columns(ui.available_width());
    let (eff_w, eff_h) = paper_effective_dims(app, mode);
    let preview_colors = paper_color(app, mode).resolved_colors(
        app.session.prefs.theme,
        app.session.prefs.auto_contrast_with_theme,
    );
    let turns = if mode == NotebookModalMode::Settings {
        app.view.page_setup_quarter_turns.rem_euclid(4)
    } else {
        0
    };
    let has_doc_backdrop = mode == NotebookModalMode::Settings
        && !app.view.page_setup_clear_custom
        && (app.session.doc.pdf_backdrop.is_some()
            || app.session.doc.custom_image_backdrop.is_some());

    if mode == NotebookModalMode::Settings && app.session.doc.is_cover {
        ui.label(
            RichText::new(
                "Paper templates apply to writing pages; your Cover stays pinned on Page 1.",
            )
            .size(11.0)
            .color(t.text_muted),
        );
        ui.add_space(10.0);
    }

    for (cat_idx, &(cat_title, templates)) in PAPER_CATEGORIES.iter().enumerate() {
        if cat_idx > 0 {
            ui.add_space(GALLERY_SECTION_GAP);
        }
        draw_collapsible_category(ui, (mode.id_salt(), cat_title), cat_title, true, t, |ui| {
            draw_card_grid(ui, templates, cols, |col_ui, &template| {
                let selected = paper_template(app, mode) == template
                    && custom_template_id(app, mode).is_none()
                    && !has_doc_backdrop;
                let tile_id =
                    col_ui.make_persistent_id((mode.id_salt(), "paper_tile", template.label()));
                if draw_gallery_card(
                    col_ui,
                    tile_id,
                    template.label(),
                    template.description(),
                    selected,
                    t,
                    |ui, thumb_rect, border_col| {
                        let sheet_rect = fit_proportional_rect(thumb_rect, eff_w, eff_h);
                        ui.painter().rect_filled(
                            sheet_rect.translate(vec2(0.0, 2.0)),
                            4.0,
                            Color32::from_black_alpha(if t.is_dark { 65 } else { 20 }),
                        );
                        paint_paper_preview_colors_rotated(
                            ui.painter(),
                            sheet_rect,
                            template,
                            preview_colors,
                            border_col,
                            turns,
                        );
                    },
                )
                .clicked()
                {
                    *paper_template_mut(app, mode) = template;
                    *custom_template_id_mut(app, mode) = None;
                    if mode == NotebookModalMode::Settings {
                        app.view.page_setup_clear_custom = true;
                    }
                }
            });
        });
    }

    ui.add_space(GALLERY_SECTION_GAP);

    draw_collapsible_category(
        ui,
        (mode.id_salt(), "paper_custom"),
        "Custom Templates",
        true,
        t,
        |ui| {
            draw_custom_templates_section(app, ui, mode.template_target(), t);
        },
    );
}

fn draw_collapsible_category(
    ui: &mut egui::Ui,
    id_key: impl std::hash::Hash + std::fmt::Debug,
    title: &str,
    default_open: bool,
    t: &Tokens,
    add_body: impl FnOnce(&mut egui::Ui),
) {
    let _ = draw_collapsible_category_with_toggle(ui, id_key, title, default_open, t, add_body);
}

fn draw_collapsible_category_with_toggle(
    ui: &mut egui::Ui,
    id_key: impl std::hash::Hash + std::fmt::Debug,
    title: &str,
    default_open: bool,
    t: &Tokens,
    add_body: impl FnOnce(&mut egui::Ui),
) -> (bool, bool) {
    let state_id = ui.make_persistent_id(("notebook_gallery_cat_open", id_key));
    let mut is_open = ui
        .ctx()
        .data(|d| d.get_temp::<bool>(state_id))
        .unwrap_or(default_open);

    let header_w = ui.available_width().max(120.0);
    let (header_rect, resp) = ui.allocate_exact_size(vec2(header_w, 24.0), Sense::click());
    let clicked = resp.clicked();
    if clicked {
        is_open = !is_open;
        ui.ctx().data_mut(|d| d.insert_temp(state_id, is_open));
    }
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);

    if ui.is_rect_visible(header_rect) {
        let p = ui.painter();
        let hov_t = crate::motion::hover_factor(ui.ctx(), resp.id.with("hov"), resp.hovered());
        if hov_t > 0.01 {
            p.rect_filled(
                header_rect.expand2(vec2(4.0, 1.0)),
                CornerRadius::same(6),
                t.border.gamma_multiply(0.28 * hov_t),
            );
        }
        let cx = header_rect.left() + 8.0;
        let cy = header_rect.center().y;
        let icon = if is_open {
            Icon::ChevronDown
        } else {
            Icon::NextPage
        };
        paint_icon(
            p,
            Rect::from_center_size(pos2(cx, cy), vec2(12.0, 12.0)),
            icon,
            crate::motion::lerp_color(t.icon_fg_muted, t.icon_fg, hov_t),
        );

        let galley = p.layout_no_wrap(title.to_string(), FontId::proportional(13.0), t.text);
        p.galley(
            pos2(header_rect.left() + 18.0, cy - galley.size().y * 0.5),
            galley,
            t.text,
        );
    }

    let collapse_id = state_id.with("collapse");
    crate::motion::animated_collapse_with_duration(
        ui,
        collapse_id,
        is_open,
        120.0,
        crate::motion::MICRO_DURATION_S,
        |ui| {
            ui.add_space(GALLERY_HEADER_GAP);
            add_body(ui);
        },
    );
    (is_open, clicked)
}

const fn gallery_columns(avail_w: f32) -> usize {
    if avail_w >= 540.0 {
        5
    } else if avail_w >= 400.0 {
        4
    } else if avail_w >= 260.0 {
        3
    } else {
        2
    }
}

fn draw_card_grid<T>(
    ui: &mut egui::Ui,
    items: &[T],
    cols: usize,
    mut draw_tile: impl FnMut(&mut egui::Ui, &T),
) {
    let cols = cols.max(1);
    let rows: Vec<&[T]> = items.chunks(cols).collect();
    let total_rows = rows.len();
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = vec2(GALLERY_CARD_GAP, 0.0);
        for (row_idx, row) in rows.into_iter().enumerate() {
            ui.columns(cols, |col_uis| {
                for (col_idx, item) in row.iter().enumerate() {
                    draw_tile(&mut col_uis[col_idx], item);
                }
            });
            if row_idx + 1 < total_rows {
                ui.add_space(GALLERY_CARD_GAP);
            }
        }
    });
}

fn draw_gallery_card(
    ui: &mut egui::Ui,
    id: Id,
    label: &str,
    tooltip: &str,
    selected: bool,
    t: &Tokens,
    paint_thumb: impl FnOnce(&mut egui::Ui, Rect, Color32),
) -> egui::Response {
    let style = tile_motion_colors(ui, id, selected, t);
    let sel_t = crate::motion::hover_factor(ui.ctx(), id.with("card_sel"), selected);
    let off_fill = crate::motion::lerp_color(t.field_bg, style.fill, 0.55);
    let card_fill = crate::motion::lerp_color(off_fill, style.fill, sel_t);
    let card_stroke = Stroke::new(
        crate::motion::lerp_f32(style.stroke.width, 1.8, sel_t),
        crate::motion::lerp_color(style.stroke.color, t.accent, sel_t),
    );

    let font_id = egui::FontId::proportional(GALLERY_LABEL_FONT_SIZE);
    let line_h = ui
        .fonts_mut(|f| f.row_height(&font_id))
        .max(GALLERY_LABEL_FONT_SIZE);
    let label_slot_h = (line_h * GALLERY_LABEL_MAX_ROWS as f32).ceil();

    let frame_resp = egui::Frame::NONE
        .fill(card_fill)
        .corner_radius(10.0)
        .inner_margin(Margin::symmetric(GALLERY_CARD_PAD_X, GALLERY_CARD_PAD_Y))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.vertical_centered(|ui| {
                let thumb_w = ui.available_width().clamp(56.0, 88.0);
                let (thumb_rect, _) =
                    ui.allocate_exact_size(vec2(thumb_w, GALLERY_THUMB_HEIGHT), Sense::hover());
                paint_thumb(ui, thumb_rect, style.border_color);
                ui.add_space(GALLERY_THUMB_LABEL_GAP);

                let label_w = ui.available_width().max(8.0);
                let mut job = egui::text::LayoutJob::single_section(
                    label.to_owned(),
                    egui::TextFormat {
                        font_id,
                        color: style.fg_color,
                        ..Default::default()
                    },
                );
                job.halign = Align::Center;
                job.wrap.max_width = label_w;
                job.wrap.max_rows = GALLERY_LABEL_MAX_ROWS;
                job.wrap.break_anywhere = false;
                job.wrap.overflow_character = Some('…');
                let galley = ui.painter().layout_job(job);
                let (label_rect, _) =
                    ui.allocate_exact_size(vec2(label_w, label_slot_h), Sense::hover());
                let text_pos = pos2(
                    label_rect.center().x,
                    (label_rect.center().y - galley.size().y * 0.5).max(label_rect.top()),
                );
                ui.painter().with_clip_rect(label_rect.expand(1.0)).galley(
                    text_pos,
                    galley,
                    style.fg_color,
                );
            });
        })
        .response;
    ui.painter()
        .rect_stroke(frame_resp.rect, 10.0, card_stroke, egui::StrokeKind::Inside);

    let click_resp = ui
        .interact(frame_resp.rect, id, Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tooltip);
    ui.ctx()
        .data_mut(|d| d.insert_temp(id.with("hov_mem"), click_resp.hovered()));
    click_resp
}

fn draw_add_page_button(ui: &mut egui::Ui, can_edit: bool, t: &Tokens) -> bool {
    let add_btn_id = ui.make_persistent_id("nb_settings_add_page_with_style_btn");
    let resp = secondary_action_button_rejectable(
        ui,
        "+ Add Page with Style",
        can_edit,
        true,
        Some(add_btn_id),
        t,
    )
    .on_hover_text(if can_edit {
        "Insert a new page styled with these dimensions and template"
    } else {
        "Disabled in Read-Only mode"
    });
    if resp.clicked() {
        if can_edit {
            crate::motion::clear_reject_shake(ui.ctx(), add_btn_id);
            return true;
        }
        crate::motion::trigger_reject_shake(ui.ctx(), add_btn_id);
    }
    false
}

fn draw_footer_bar(
    app: &PaperCraftApp,
    mode: NotebookModalMode,
    ui: &mut egui::Ui,
    footer_box: Rect,
    desktop_wide: bool,
    t: &Tokens,
) -> (bool, bool, bool, Rect) {
    let inner = footer_box.shrink2(vec2(EDGE_PAD, 11.0));
    let mut cancel_clicked = false;
    let mut primary_clicked = false;
    let mut add_page_clicked = false;

    let mut f_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(inner)
            .layout(Layout::right_to_left(Align::Center)),
    );
    f_ui.spacing_mut().item_spacing.x = 8.0;

    let read_only = mode == NotebookModalMode::Settings && app.session.is_read_only();
    let can_save = !read_only;
    let page_count = app.session.doc.page_count().max(1);
    let primary_label = match mode {
        NotebookModalMode::New => "Create Notebook",
        NotebookModalMode::Settings => {
            if page_count > 1 && app.view.page_setup_apply_all {
                "Apply to All Pages"
            } else {
                "Save Changes"
            }
        }
    };
    let primary_id = f_ui.make_persistent_id((mode.id_salt(), "primary_cta_btn"));
    let primary_resp = primary_action_button_rejectable(
        &mut f_ui,
        primary_label,
        can_save,
        true,
        Some(primary_id),
        t,
    );
    let primary_resp = if read_only {
        primary_resp.on_hover_text("Disabled in Read-Only mode")
    } else {
        primary_resp
    };
    if primary_resp.clicked() {
        if can_save {
            crate::motion::clear_reject_shake(f_ui.ctx(), primary_id);
            primary_clicked = true;
        } else {
            crate::motion::trigger_reject_shake(f_ui.ctx(), primary_id);
        }
    }

    if secondary_action_button(&mut f_ui, "Cancel", true, t).clicked() {
        cancel_clicked = true;
    }

    if desktop_wide {
        f_ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            if mode == NotebookModalMode::Settings && draw_add_page_button(ui, !read_only, t) {
                add_page_clicked = true;
            }
            if ui.available_width() >= 90.0 {
                if let Some(ref err) = app.view.template_import_error {
                    ui.add(
                        egui::Label::new(RichText::new(err).size(11.0).color(t.danger_fg))
                            .truncate(),
                    );
                } else {
                    let summary = build_summary_line(app, mode);
                    ui.add(
                        egui::Label::new(RichText::new(summary).size(11.0).color(t.text_muted))
                            .truncate(),
                    );
                }
            }
        });
    }

    (cancel_clicked, primary_clicked, add_page_clicked, inner)
}

fn build_summary_line(app: &PaperCraftApp, mode: NotebookModalMode) -> String {
    let (w, h) = paper_effective_dims(app, mode);
    let fmt = paper_format(app, mode);
    let preset_name = page_size_display_label(fmt.preset, fmt.orientation);
    let sel_cover = cover(app, mode);
    let cover_label = active_custom_cover_preview(app, mode)
        .map_or_else(|| sel_cover.display_label(), |c| c.name);
    let sel_color = paper_color(app, mode);
    let style = active_paper_style_label(app, mode);
    format!(
        "{cover_label} · {style} · {} · {preset_name} ({w} × {h} pt) ({})",
        sel_color.label(),
        fmt.orientation.label(),
    )
}

fn current_step(app: &PaperCraftApp, mode: NotebookModalMode) -> usize {
    match mode {
        NotebookModalMode::New => app.view.new_notebook_step,
        NotebookModalMode::Settings => app.view.notebook_settings_step,
    }
}

fn set_step(app: &mut PaperCraftApp, mode: NotebookModalMode, step: usize) {
    match mode {
        NotebookModalMode::New => app.view.new_notebook_step = step.min(1),
        NotebookModalMode::Settings => app.view.notebook_settings_step = step.min(1),
    }
}

fn title_mut(app: &mut PaperCraftApp, mode: NotebookModalMode) -> &mut String {
    match mode {
        NotebookModalMode::New => &mut app.view.new_notebook_title,
        NotebookModalMode::Settings => &mut app.view.notebook_title_draft,
    }
}

fn cover(app: &PaperCraftApp, mode: NotebookModalMode) -> NotebookCover {
    match mode {
        NotebookModalMode::New => app.view.new_notebook_cover,
        NotebookModalMode::Settings => app.view.notebook_cover_draft,
    }
}

fn cover_mut(app: &mut PaperCraftApp, mode: NotebookModalMode) -> &mut NotebookCover {
    match mode {
        NotebookModalMode::New => &mut app.view.new_notebook_cover,
        NotebookModalMode::Settings => &mut app.view.notebook_cover_draft,
    }
}

fn active_custom_cover_id(app: &PaperCraftApp, mode: NotebookModalMode) -> Option<&str> {
    match mode {
        NotebookModalMode::New => app.view.new_notebook_custom_cover_id.as_deref(),
        NotebookModalMode::Settings => (!app.view.notebook_settings_clear_custom_cover)
            .then_some(app.view.notebook_settings_custom_cover_id.as_deref())
            .flatten(),
    }
}

fn clear_custom_cover_selection(app: &mut PaperCraftApp, mode: NotebookModalMode) {
    match mode {
        NotebookModalMode::New => {
            app.view.new_notebook_custom_cover_id = None;
        }
        NotebookModalMode::Settings => {
            app.view.notebook_settings_custom_cover_id = None;
            app.view.notebook_settings_clear_custom_cover = true;
        }
    }
}

fn active_custom_cover_preview(
    app: &PaperCraftApp,
    mode: NotebookModalMode,
) -> Option<papercraft_doc::EmbeddedCoverImage> {
    if let Some(id) = active_custom_cover_id(app, mode)
        && let Some(cov) = app.session.prefs.custom_covers.iter().find(|c| c.id == id)
        && let Some(emb) = cov.to_embedded()
    {
        return Some(emb);
    }
    if mode == NotebookModalMode::Settings && !app.view.notebook_settings_clear_custom_cover {
        return app
            .session
            .doc
            .custom_cover
            .as_ref()
            .and_then(papercraft_doc::EmbeddedCoverImage::sanitized);
    }
    None
}

fn paper_format(app: &PaperCraftApp, mode: NotebookModalMode) -> &PageFormatDraft {
    match mode {
        NotebookModalMode::New => &app.view.new_notebook_format,
        NotebookModalMode::Settings => &app.view.page_setup_format,
    }
}

fn paper_format_mut(app: &mut PaperCraftApp, mode: NotebookModalMode) -> &mut PageFormatDraft {
    match mode {
        NotebookModalMode::New => &mut app.view.new_notebook_format,
        NotebookModalMode::Settings => &mut app.view.page_setup_format,
    }
}

fn paper_effective_dims(app: &PaperCraftApp, mode: NotebookModalMode) -> (u32, u32) {
    match mode {
        NotebookModalMode::New => app.view.new_notebook_format.effective_dimensions(),
        NotebookModalMode::Settings => page_setup_effective_dims(app),
    }
}

fn paper_color(app: &PaperCraftApp, mode: NotebookModalMode) -> PaperColor {
    match mode {
        NotebookModalMode::New => app.view.new_notebook_color,
        NotebookModalMode::Settings => app.view.page_setup_color,
    }
}

fn paper_color_mut(app: &mut PaperCraftApp, mode: NotebookModalMode) -> &mut PaperColor {
    match mode {
        NotebookModalMode::New => &mut app.view.new_notebook_color,
        NotebookModalMode::Settings => &mut app.view.page_setup_color,
    }
}

fn paper_template(app: &PaperCraftApp, mode: NotebookModalMode) -> PaperTemplate {
    match mode {
        NotebookModalMode::New => app.view.new_notebook_template,
        NotebookModalMode::Settings => app.view.page_setup_template,
    }
}

fn paper_template_mut(app: &mut PaperCraftApp, mode: NotebookModalMode) -> &mut PaperTemplate {
    match mode {
        NotebookModalMode::New => &mut app.view.new_notebook_template,
        NotebookModalMode::Settings => &mut app.view.page_setup_template,
    }
}

fn custom_template_id(app: &PaperCraftApp, mode: NotebookModalMode) -> Option<&str> {
    match mode {
        NotebookModalMode::New => app.view.new_notebook_custom_template_id.as_deref(),
        NotebookModalMode::Settings => app.view.page_setup_custom_template_id.as_deref(),
    }
}

fn custom_template_id_mut(app: &mut PaperCraftApp, mode: NotebookModalMode) -> &mut Option<String> {
    match mode {
        NotebookModalMode::New => &mut app.view.new_notebook_custom_template_id,
        NotebookModalMode::Settings => &mut app.view.page_setup_custom_template_id,
    }
}

fn folder_ref(app: &PaperCraftApp, mode: NotebookModalMode) -> &str {
    match mode {
        NotebookModalMode::New => &app.view.new_notebook_folder,
        NotebookModalMode::Settings => &app.view.notebook_folder_draft,
    }
}

fn folder_mut(app: &mut PaperCraftApp, mode: NotebookModalMode) -> &mut String {
    match mode {
        NotebookModalMode::New => &mut app.view.new_notebook_folder,
        NotebookModalMode::Settings => &mut app.view.notebook_folder_draft,
    }
}

fn favorite_ref(app: &PaperCraftApp, mode: NotebookModalMode) -> bool {
    match mode {
        NotebookModalMode::New => app.view.new_notebook_favorite,
        NotebookModalMode::Settings => app.view.notebook_favorite_draft,
    }
}

fn favorite_mut(app: &mut PaperCraftApp, mode: NotebookModalMode) -> &mut bool {
    match mode {
        NotebookModalMode::New => &mut app.view.new_notebook_favorite,
        NotebookModalMode::Settings => &mut app.view.notebook_favorite_draft,
    }
}

fn tags_ref(app: &PaperCraftApp, mode: NotebookModalMode) -> &[String] {
    match mode {
        NotebookModalMode::New => &app.view.new_notebook_tags,
        NotebookModalMode::Settings => &app.view.notebook_tags_draft,
    }
}

fn tags_mut(app: &mut PaperCraftApp, mode: NotebookModalMode) -> &mut Vec<String> {
    match mode {
        NotebookModalMode::New => &mut app.view.new_notebook_tags,
        NotebookModalMode::Settings => &mut app.view.notebook_tags_draft,
    }
}

fn tag_input_ref(app: &PaperCraftApp, mode: NotebookModalMode) -> &str {
    match mode {
        NotebookModalMode::New => &app.view.new_notebook_tag_input,
        NotebookModalMode::Settings => &app.view.notebook_tag_input_draft,
    }
}

fn tag_input_mut(app: &mut PaperCraftApp, mode: NotebookModalMode) -> &mut String {
    match mode {
        NotebookModalMode::New => &mut app.view.new_notebook_tag_input,
        NotebookModalMode::Settings => &mut app.view.notebook_tag_input_draft,
    }
}

fn active_paper_style_label(app: &PaperCraftApp, mode: NotebookModalMode) -> String {
    match mode {
        NotebookModalMode::New => {
            if let Some(ref tpl_id) = app.view.new_notebook_custom_template_id
                && let Some(tpl) = app
                    .session
                    .prefs
                    .custom_templates
                    .iter()
                    .find(|item| &item.id == tpl_id)
            {
                return tpl.name.clone();
            }
            app.view.new_notebook_template.label().to_string()
        }
        NotebookModalMode::Settings => {
            if app.view.page_setup_custom_template_id.is_none() && !app.view.page_setup_clear_custom
            {
                if app.session.doc.pdf_backdrop.is_some() {
                    return "PDF Backdrop".to_string();
                }
                if app.session.doc.custom_image_backdrop.is_some() {
                    return "Custom Backdrop".to_string();
                }
            }
            page_setup_style_label(app)
        }
    }
}

fn page_size_display_label(
    preset: PageResolutionPreset,
    orientation: PageOrientation,
) -> &'static str {
    if preset == PageResolutionPreset::Widescreen && orientation == PageOrientation::Portrait {
        "9:16 Tall"
    } else {
        preset.display_name()
    }
}

fn fit_proportional_rect(container: Rect, width: u32, height: u32) -> Rect {
    let w = width.max(1) as f32;
    let h = height.max(1) as f32;
    let cw = container.width().max(1.0);
    let ch = container.height().max(1.0);
    let scale = (cw / w).min(ch / h);
    let rw = (w * scale).max(16.0_f32.min(cw)).min(cw);
    let rh = (h * scale).max(16.0_f32.min(ch)).min(ch);
    Rect::from_center_size(container.center(), vec2(rw, rh))
}

fn draw_hline(painter: &egui::Painter, left: f32, right: f32, y: f32, t: &Tokens) {
    painter.hline(left..=right, y, Stroke::new(1.0, t.hairline()));
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::modal;
    use egui::Pos2;
    use serde_json::json;

    fn collect_texts(shapes: &[egui::epaint::ClippedShape], out: &mut Vec<String>) {
        fn visit(shape: &egui::Shape, out: &mut Vec<String>) {
            match shape {
                egui::Shape::Text(t) => out.push(t.galley.text().to_string()),
                egui::Shape::Vec(items) => {
                    for s in items {
                        visit(s, out);
                    }
                }
                _ => {}
            }
        }
        for c in shapes {
            visit(&c.shape, out);
        }
    }

    fn find_all_label_centers(shapes: &[egui::epaint::ClippedShape], needle: &str) -> Vec<Pos2> {
        fn visit(shape: &egui::Shape, needle: &str, out: &mut Vec<Pos2>) {
            match shape {
                egui::Shape::Text(t) if t.galley.text() == needle => {
                    out.push(t.pos + t.galley.rect.center().to_vec2());
                }
                egui::Shape::Vec(items) => {
                    for s in items {
                        visit(s, needle, out);
                    }
                }
                _ => {}
            }
        }
        let mut out = Vec::new();
        for c in shapes {
            visit(&c.shape, needle, &mut out);
        }
        out
    }

    fn click_last_label(ctx: &egui::Context, app: &mut PaperCraftApp, label: &str, base_time: f64) {
        let mut shapes = Vec::new();
        for i in 0..4 {
            shapes = run_frame(ctx, app, Vec::new(), base_time + f64::from(i) * 0.03);
        }
        let pos = find_all_label_centers(&shapes, label)
            .into_iter()
            .last()
            .unwrap_or_else(|| panic!("expected label {label:?} in modal"));
        let _ = run_frame(
            ctx,
            app,
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            base_time + 0.14,
        );
        let _ = run_frame(
            ctx,
            app,
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            base_time + 0.16,
        );
    }

    fn find_label_center(shapes: &[egui::epaint::ClippedShape], needle: &str) -> Option<Pos2> {
        fn visit(shape: &egui::Shape, needle: &str) -> Option<Pos2> {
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

    fn run_frame(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        events: Vec<egui::Event>,
        time: f64,
    ) -> Vec<egui::epaint::ClippedShape> {
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0))),
            time: Some(time),
            predicted_dt: 0.04,
            events,
            ..Default::default()
        };
        let out = ctx.run_ui(raw, |ui| {
            crate::theme::apply_light_visuals(ui.ctx());
            modal::show(app, ui);
        });
        let shapes = out.shapes.clone();
        out.drop_without_applying_deltas();
        shapes
    }

    fn click_label(ctx: &egui::Context, app: &mut PaperCraftApp, label: &str, base_time: f64) {
        let mut shapes = Vec::new();
        for i in 0..4 {
            shapes = run_frame(ctx, app, Vec::new(), base_time + f64::from(i) * 0.03);
        }
        let pos = find_label_center(&shapes, label)
            .unwrap_or_else(|| panic!("expected label {label:?} in modal"));
        let _ = run_frame(
            ctx,
            app,
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            base_time + 0.14,
        );
        let _ = run_frame(
            ctx,
            app,
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            base_time + 0.17,
        );
    }

    fn assert_no_cover_category_first(ctx: &egui::Context, app: &mut PaperCraftApp) {
        let mut initial_shapes = Vec::new();
        for i in 0..4 {
            initial_shapes = run_frame(ctx, app, Vec::new(), 0.12 + f64::from(i) * 0.02);
        }
        let no_cover_positions = find_all_label_centers(&initial_shapes, "No Cover");
        assert!(
            no_cover_positions.len() >= 2,
            "expected separate No Cover category header and card, got {no_cover_positions:?}"
        );
        let custom_covers_pos = find_label_center(&initial_shapes, "Custom Covers")
            .expect("expected Custom Covers heading");
        let classic_pos = find_label_center(&initial_shapes, "Classic Hardcovers")
            .expect("expected Classic Hardcovers heading");
        assert!(
            no_cover_positions[0].y < no_cover_positions[1].y
                && no_cover_positions[1].y < custom_covers_pos.y
                && custom_covers_pos.y < classic_pos.y,
            "expected No Cover (header+card) before Custom Covers before Classic Hardcovers: {no_cover_positions:?}, {custom_covers_pos:?}, {classic_pos:?}"
        );
    }

    fn scroll_until_label_visible(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        label: &str,
        delta_y: f32,
        base_time: f64,
    ) {
        let mut last_shapes = Vec::new();
        let mut t = base_time;
        for _ in 0..32 {
            let events = vec![
                egui::Event::PointerMoved(pos2(800.0, 420.0)),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: vec2(0.0, delta_y * 0.5),
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Wheel,
                    modifiers: egui::Modifiers::NONE,
                },
            ];
            t += 0.02;
            last_shapes = run_frame(ctx, app, events, t);
            if let Some(pos) = find_all_label_centers(&last_shapes, label)
                .into_iter()
                .last()
                && (120.0..=680.0).contains(&pos.y)
            {
                return;
            }
        }
        let mut seen = Vec::new();
        collect_texts(&last_shapes, &mut seen);
        panic!(
            "could not scroll {label:?} into view (delta_y={delta_y}); visible: {}",
            seen.join(" | ")
        );
    }

    fn assert_paper_gallery_categories_visible(ctx: &egui::Context, app: &mut PaperCraftApp) {
        let mut paper_texts = Vec::new();
        for i in 0..4 {
            let shapes = run_frame(ctx, app, Vec::new(), 5.05 + f64::from(i) * 0.03);
            paper_texts.clear();
            collect_texts(&shapes, &mut paper_texts);
        }
        let mut paper_joined = paper_texts.join(" | ");
        for step in 0..8 {
            let events = vec![
                egui::Event::PointerMoved(pos2(800.0, 420.0)),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: vec2(0.0, -320.0),
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Wheel,
                    modifiers: egui::Modifiers::NONE,
                },
            ];
            let shapes = run_frame(ctx, app, events, 5.20 + f64::from(step) * 0.02);
            let mut step_texts = Vec::new();
            collect_texts(&shapes, &mut step_texts);
            paper_joined.push_str(" | ");
            paper_joined.push_str(&step_texts.join(" | "));
        }
        for expected in ["Essentials", "Writing & Study", "Planners", "Specialty"] {
            assert!(
                paper_joined.contains(expected),
                "missing {expected:?} in: {paper_joined}"
            );
        }
    }

    #[test]
    fn split_pane_new_notebook_modal_switches_between_cover_and_paper_galleries_and_creates_notebook()
     {
        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();
        app.session
            .execute(
                "notebook.setMetadata",
                &json!({ "index": 0, "tags": ["exam"] }),
            )
            .unwrap();

        modal::open(&mut app, ActiveModal::NewNotebook);
        assert_eq!(app.view.new_notebook_step, 0);

        let mut texts = Vec::new();
        for i in 0..5 {
            let shapes = run_frame(&ctx, &mut app, Vec::new(), 0.02 + f64::from(i) * 0.04);
            texts.clear();
            collect_texts(&shapes, &mut texts);
        }
        fn scroll_and_collect(ctx: &egui::Context, app: &mut PaperCraftApp, initial: &str) {
            let mut scroll_gallery = |delta_y: f32, time: f64| {
                let mut events = vec![egui::Event::PointerMoved(pos2(800.0, 420.0))];
                if delta_y.abs() > 0.1 {
                    events.push(egui::Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: vec2(0.0, delta_y),
                        phase: egui::TouchPhase::Move,
                        source: egui::MouseWheelSource::Wheel,
                        modifiers: egui::Modifiers::NONE,
                    });
                }
                let shapes = run_frame(ctx, app, events, time);
                let mut out = Vec::new();
                collect_texts(&shapes, &mut out);
                out.join(" | ")
            };
            let mut seen = initial.to_string();
            for step in 0..8 {
                seen.push_str(" | ");
                seen.push_str(&scroll_gallery(-360.0, 0.18 + f64::from(step) * 0.02));
            }
            for expected_cat in [
                "No Cover",
                "Custom Color",
                "Specialty Bindings",
                "Artistic & Editorial",
                "Technical & Precision",
                "Textured & Pattern",
            ] {
                assert!(seen.contains(expected_cat), "missing {expected_cat:?}");
            }
            assert!(
                !seen.contains("Studio Palette"),
                "Studio Palette section must be removed from the cover gallery"
            );
            for step in 0..8 {
                let _ = scroll_gallery(360.0, 0.36 + f64::from(step) * 0.02);
            }
            let _ = scroll_gallery(0.0, 0.54);
        }

        assert_no_cover_category_first(&ctx, &mut app);

        let joined = texts.join(" | ");
        for expected in [
            "New Notebook",
            "No Cover",
            "Classic Hardcovers",
            "Create Notebook",
        ] {
            assert!(
                joined.contains(expected),
                "missing {expected:?} in: {joined}"
            );
        }
        scroll_and_collect(&ctx, &mut app, &joined);

        // Pick an illustrated cover from Artistic & Editorial and verify Square format adapts preview.
        app.view
            .new_notebook_format
            .select_preset(PageResolutionPreset::Square);
        let _ = run_frame(&ctx, &mut app, Vec::new(), 0.56);
        scroll_until_label_visible(&ctx, &mut app, "Risograph Arch", -240.0, 0.58);
        click_label(&ctx, &mut app, "Risograph Arch", 1.30);
        assert_eq!(app.view.new_notebook_cover, NotebookCover::RisographArch);

        // Pick a cover from Classic Hardcovers.
        scroll_until_label_visible(&ctx, &mut app, "Sage Green", 240.0, 1.55);
        click_label(&ctx, &mut app, "Sage Green", 2.30);
        assert_eq!(app.view.new_notebook_cover, NotebookCover::SageGreen);

        // Click the multicolor Custom Color card to open the inline color picker, then scroll back up to pick No Cover.
        click_label(&ctx, &mut app, "Custom Color", 2.55);
        assert!(app.view.cover_color_draft.open);
        assert!(app.view.new_notebook_cover.is_custom());
        scroll_until_label_visible(&ctx, &mut app, "No Cover", 240.0, 2.80);
        click_last_label(&ctx, &mut app, "No Cover", 3.55);
        assert_eq!(app.view.new_notebook_cover, NotebookCover::NoCover);
        assert!(!app.view.cover_color_draft.open);
        scroll_until_label_visible(&ctx, &mut app, "Sage Green", -240.0, 3.80);
        click_label(&ctx, &mut app, "Sage Green", 4.55);
        assert_eq!(app.view.new_notebook_cover, NotebookCover::SageGreen);

        // Switch to Paper gallery via the left Paper preview card.
        click_label(&ctx, &mut app, PaperTemplate::RuledNarrow.label(), 4.80);
        assert_eq!(app.view.new_notebook_step, 1);
        assert_paper_gallery_categories_visible(&ctx, &mut app);

        // Scroll back up to select Cornell paper template, add favorite/tags/custom title, and create in 1 click.
        scroll_until_label_visible(&ctx, &mut app, PaperTemplate::Cornell.label(), 240.0, 5.40);
        click_label(&ctx, &mut app, PaperTemplate::Cornell.label(), 6.10);
        assert_eq!(app.view.new_notebook_template, PaperTemplate::Cornell);

        app.view.new_notebook_title = "Linear Algebra".to_string();
        app.view.new_notebook_folder = "University/Fall".to_string();
        app.view.new_notebook_favorite = true;
        app.view.new_notebook_tag_input = "math, notes".to_string();
        click_label(&ctx, &mut app, "+#exam", 6.35);
        app.view
            .new_notebook_format
            .select_preset(PageResolutionPreset::A4);
        app.view
            .new_notebook_format
            .set_orientation(PageOrientation::Landscape);

        click_label(&ctx, &mut app, "Create Notebook", 6.65);
        assert_eq!(app.view.active_modal, None);
        assert_eq!(app.session.doc.title, "Linear Algebra");
        assert_eq!(app.session.doc.cover, NotebookCover::SageGreen);
        assert_eq!(app.session.doc.paper_template, PaperTemplate::Cornell);
        assert_eq!(app.session.doc.folder_path, "University/Fall");
        assert!(app.session.doc.favorite);
        assert_eq!(app.session.doc.tags, vec!["exam", "math", "notes"]);
        assert_eq!(app.session.doc.page_dimensions(0), Some((1684, 1190)));
    }

    #[test]
    fn split_pane_settings_modal_edits_cover_paper_size_tags_and_applies_to_pages() {
        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();
        let _ = app.session.execute("page.add", &json!({}));
        let _ = app.session.execute("page.select", &json!({ "index": 0 }));
        app.session
            .execute(
                "notebook.setMetadata",
                &json!({
                    "index": 0,
                    "folder_path": "School/Fall",
                    "favorite": false,
                    "tags": ["draft", "physics"],
                }),
            )
            .unwrap();

        modal::open(&mut app, ActiveModal::NotebookSettings);
        assert_eq!(app.view.notebook_settings_step, 0);

        let mut texts = Vec::new();
        for i in 0..5 {
            let shapes = run_frame(&ctx, &mut app, Vec::new(), 0.02 + f64::from(i) * 0.04);
            texts.clear();
            collect_texts(&shapes, &mut texts);
        }
        let joined = texts.join(" | ");
        assert!(joined.contains("Notebook Settings"), "got: {joined}");
        assert!(joined.contains("No Cover"), "got: {joined}");
        assert!(joined.contains("Custom Covers"), "got: {joined}");
        assert!(joined.contains("Classic Hardcovers"), "got: {joined}");
        assert!(!joined.contains("Move to Trash"), "got: {joined}");
        assert!(!joined.contains("Merge..."), "got: {joined}");
        assert!(!joined.contains("Rotate 90°"), "got: {joined}");
        assert!(joined.contains("+ Add Page with Style"), "got: {joined}");
        assert!(joined.contains("Save Changes"), "got: {joined}");
        assert!(joined.contains("Apply to:"), "got: {joined}");
        assert!(joined.contains("All 2 Pages"), "got: {joined}");

        // Rename tag inline & pick Sage Green cover.
        click_label(&ctx, &mut app, "#draft", 0.30);
        assert_eq!(app.view.tag_edit_index, Some(0));
        app.view.tag_edit_draft = "final".to_string();
        app.view.notebook_title_draft = "Honors Physics".to_string();
        app.view.notebook_favorite_draft = true;
        click_label(&ctx, &mut app, "Sage Green", 0.50);

        // Apply across all pages, switch to Paper gallery & pick Grid.
        assert_eq!(app.view.page_setup_quarter_turns, 0);
        click_label(&ctx, &mut app, "All 2 Pages", 0.72);
        assert!(app.view.page_setup_apply_all);

        click_label(&ctx, &mut app, PaperTemplate::RuledNarrow.label(), 0.96);
        assert_eq!(app.view.notebook_settings_step, 1);
        click_label(&ctx, &mut app, PaperTemplate::Grid.label(), 1.20);
        assert_eq!(app.view.page_setup_template, PaperTemplate::Grid);

        click_label(&ctx, &mut app, "Apply to All Pages", 1.45);
        assert_eq!(app.view.active_modal, None);
        assert_eq!(app.session.doc.title, "Honors Physics");
        assert_eq!(app.session.doc.cover, NotebookCover::SageGreen);
        assert!(app.session.doc.favorite);
        assert_eq!(app.session.doc.tags, vec!["final", "physics"]);
        assert_eq!(app.session.doc.paper_template, PaperTemplate::Grid);
    }

    #[test]
    fn custom_size_dimensions_bar_stays_pinned_above_scrollable_gallery() {
        let mut app = PaperCraftApp::default();
        crate::modal::open(&mut app, ActiveModal::NewNotebook);
        app.view
            .new_notebook_format
            .select_preset(PageResolutionPreset::Custom);
        app.view.new_notebook_step = 1;
        let ctx = egui::Context::default();

        let render_once =
            |app: &mut PaperCraftApp, t: f64, scroll_pos: Pos2, scroll_delta_y: f32| {
                let mut events = Vec::new();
                if scroll_delta_y.abs() > 0.1 {
                    events.push(egui::Event::PointerMoved(scroll_pos));
                    events.push(egui::Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: vec2(0.0, scroll_delta_y),
                        phase: egui::TouchPhase::Move,
                        source: egui::MouseWheelSource::Wheel,
                        modifiers: egui::Modifiers::NONE,
                    });
                }
                let mut body_rect = Rect::NOTHING;
                let out = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0))),
                        time: Some(t),
                        predicted_dt: 0.04,
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        crate::theme::apply_light_visuals(ui.ctx());
                        let metrics = super::show(app, ui, 1.0, 1.0, true);
                        body_rect = metrics.body_rect;
                    },
                );
                let shapes = out.shapes.clone();
                out.drop_without_applying_deltas();
                (body_rect, shapes)
            };

        let mut body_rect = Rect::NOTHING;
        let mut shapes = Vec::new();
        for i in 0..8 {
            let (r, s) = render_once(
                &mut app,
                0.02 + f64::from(i) * 0.08,
                pos2(720.0, 420.0),
                0.0,
            );
            body_rect = r;
            shapes = s;
        }
        let width_pos_before = find_label_center(&shapes, "Width").expect("Width label");
        let blank_pos_before = find_label_center(&shapes, "Blank").expect("Blank template label");
        assert!(
            width_pos_before.y < body_rect.top(),
            "Custom Size Width bar ({width_pos_before:?}) must be pinned strictly above gallery body ({body_rect:?})"
        );

        let (_, scrolled_shapes) = render_once(&mut app, 0.72, body_rect.center(), -240.0);
        let (_, settled_shapes) = render_once(&mut app, 0.80, body_rect.center(), 0.0);
        let width_pos_after = find_label_center(&settled_shapes, "Width")
            .or_else(|| find_label_center(&scrolled_shapes, "Width"))
            .expect("Width label after scroll");
        assert!(
            (width_pos_after.y - width_pos_before.y).abs() <= 0.5,
            "Custom Size bar must remain pinned while gallery scrolls (before={}, after={})",
            width_pos_before.y,
            width_pos_after.y
        );
        if let Some(blank_pos_after) = find_label_center(&settled_shapes, "Blank") {
            assert!(
                blank_pos_after.y <= blank_pos_before.y - 20.0,
                "gallery content should scroll upward beneath pinned bar (before={}, after={})",
                blank_pos_before.y,
                blank_pos_after.y
            );
        }
    }

    #[test]
    fn left_sidebar_docks_organization_block_to_bottom_and_adapts_layout() {
        let render_at = |ctx: &egui::Context,
                         app: &mut PaperCraftApp,
                         mode: NotebookModalMode,
                         size: Vec2,
                         t: f64|
         -> (Rect, Vec<egui::epaint::ClippedShape>) {
            let mut footer_rect = Rect::NOTHING;
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                    time: Some(t),
                    predicted_dt: 0.04,
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    let metrics = match mode {
                        NotebookModalMode::New => super::show(app, ui, 1.0, 1.0, true),
                        NotebookModalMode::Settings => {
                            super::show_settings_with_flow(app, ui, 1.0, 1.0, true, 1.0, 0.0)
                        }
                    };
                    footer_rect = metrics.footer_rect;
                },
            );
            let shapes = out.shapes.clone();
            out.drop_without_applying_deltas();
            (footer_rect, shapes)
        };

        for mode in [NotebookModalMode::New, NotebookModalMode::Settings] {
            let ctx = egui::Context::default();
            let mut app = PaperCraftApp::default();
            let mode_name = mode.title();
            modal::open(&mut app, mode.active_modal());

            let (mut footer_rect, mut shapes) = (Rect::NOTHING, Vec::new());
            for i in 0..4 {
                (footer_rect, shapes) = render_at(
                    &ctx,
                    &mut app,
                    mode,
                    vec2(1280.0, 800.0),
                    0.02 + f64::from(i) * 0.05,
                );
            }

            let mut texts = Vec::new();
            collect_texts(&shapes, &mut texts);
            let joined = texts.join(" | ");
            assert!(
                !joined.contains("Rotate 90°"),
                "mode={mode_name} got: {joined}"
            );
            assert!(
                !joined.contains("Move to Trash"),
                "mode={mode_name} got: {joined}"
            );
            assert!(
                !joined.contains("Merge..."),
                "mode={mode_name} got: {joined}"
            );

            let paper_pos = find_label_center(&shapes, "Paper").expect("Paper card label");
            let folder_before = find_label_center(&shapes, "Folder").expect("Folder label");
            let tags_input_before =
                find_label_center(&shapes, "Add tags...").expect("Tags input hint");
            let modal_bottom = footer_rect.bottom();

            assert!(
                folder_before.y > paper_pos.y + 40.0,
                "expected flexible gap docking Folder ({}) below Paper ({}) in {mode_name}",
                folder_before.y,
                paper_pos.y
            );
            assert!(
                modal_bottom - tags_input_before.y <= 48.0,
                "Tags input ({}) should be docked near modal bottom ({modal_bottom}) in {mode_name}",
                tags_input_before.y
            );

            // Adding wrapped tags grows the organization block upward while staying bottom-docked.
            *tags_mut(&mut app, mode) = vec![
                "exam".to_string(),
                "physics".to_string(),
                "calculus".to_string(),
                "laboratory".to_string(),
                "notes".to_string(),
                "final".to_string(),
            ];
            for i in 0..4 {
                (footer_rect, shapes) = render_at(
                    &ctx,
                    &mut app,
                    mode,
                    vec2(1280.0, 800.0),
                    0.30 + f64::from(i) * 0.05,
                );
            }
            let folder_after = find_label_center(&shapes, "Folder").expect("Folder after tags");
            let last_chip_after = find_label_center(&shapes, "#final").unwrap_or_else(|| {
                let mut all = Vec::new();
                collect_texts(&shapes, &mut all);
                panic!(
                    "expected #final tag chip; folder_before={folder_before:?}, folder_after={folder_after:?}, footer={footer_rect:?}, texts={}",
                    all.join(" | ")
                );
            });
            assert!(
                folder_after.y < folder_before.y - 10.0,
                "Folder should shift up as bottom block grows (before={}, after={})",
                folder_before.y,
                folder_after.y
            );
            assert!(
                footer_rect.bottom() - last_chip_after.y <= 48.0,
                "bottom tag row ({}) must remain docked near modal bottom ({})",
                last_chip_after.y,
                footer_rect.bottom()
            );

            // Opening inline New Folder keeps bottom block clean without overlapping top cards.
            app.view.folder_picker_new_open = true;
            for i in 0..4 {
                (_, shapes) = render_at(
                    &ctx,
                    &mut app,
                    mode,
                    vec2(1280.0, 560.0),
                    0.60 + f64::from(i) * 0.05,
                );
            }
            let paper_short = find_label_center(&shapes, "Paper").expect("Paper in short viewport");
            let folder_short =
                find_label_center(&shapes, "Folder").expect("Folder in short viewport");
            assert!(
                folder_short.y > paper_short.y + 10.0,
                "short viewport must not overlap Folder ({}) with Paper ({})",
                folder_short.y,
                paper_short.y
            );
        }
    }

    #[test]
    fn card_grid_enforces_uniform_horizontal_and_vertical_gaps_even_under_zero_parent_spacing() {
        let ctx = egui::Context::default();
        let t = Tokens::light();
        let mut rects = Vec::new();
        let mut thumb_rects = Vec::new();

        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0))),
                ..Default::default()
            },
            |ui| {
                ui.set_max_width(660.0);
                // Mirror right_ui in the split-pane modal, which zeroes item_spacing.
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                rects.clear();
                thumb_rects.clear();
                draw_card_grid(ui, NotebookCover::ALL, 5, |col_ui, &cand| {
                    let id = col_ui.make_persistent_id(("grid_gap_test", cand.label()));
                    let resp = draw_gallery_card(
                        col_ui,
                        id,
                        cand.label(),
                        cand.description(),
                        false,
                        &t,
                        |ui, thumb_rect, border_col| {
                            let book = fit_proportional_rect(thumb_rect, 3, 4);
                            thumb_rects.push(book);
                            crate::cover_art::paint_notebook_cover(
                                ui.painter(),
                                book,
                                cand,
                                border_col,
                            );
                        },
                    );
                    rects.push(resp.rect);
                });
            },
        );
        out.textures_delta.clear();

        assert_eq!(rects.len(), NotebookCover::ALL.len());
        assert!(rects.len() >= 6, "expected 2 rows at 5 cols");

        // Horizontal gaps between cards in row 1 match GALLERY_CARD_GAP.
        for i in 0..4 {
            let gap_x = rects[i + 1].left() - rects[i].right();
            assert!(
                (gap_x - GALLERY_CARD_GAP).abs() <= 1.0,
                "expected horizontal gap ~{GALLERY_CARD_GAP}, got {gap_x} between col {i} and {}",
                i + 1
            );
            assert!(
                (rects[i].height() - rects[i + 1].height()).abs() <= 0.5,
                "expected equal card heights in row 1"
            );
            assert!(
                (rects[i].width() - rects[i + 1].width()).abs() <= 1.0,
                "expected equal card widths in row 1"
            );
        }

        // Vertical gap between row 1 and row 2 matches GALLERY_CARD_GAP.
        let gap_y = rects[5].top() - rects[0].bottom();
        assert!(
            (gap_y - GALLERY_CARD_GAP).abs() <= 1.0,
            "expected vertical gap ~{GALLERY_CARD_GAP}, got {gap_y}"
        );

        // Book top margin inside card equals GALLERY_CARD_PAD_Y.
        let top_pad = thumb_rects[0].top() - rects[0].top();
        assert!(
            (top_pad - f32::from(GALLERY_CARD_PAD_Y)).abs() <= 0.5,
            "expected book top pad {GALLERY_CARD_PAD_Y}, got {top_pad}"
        );
    }

    #[test]
    fn card_grid_keeps_uniform_heights_across_short_multiline_and_truncated_labels_on_mobile() {
        let ctx = egui::Context::default();
        let t = Tokens::light();
        let labels = [
            "Spiral Wire",
            "Japanese Stab Bound",
            "Field Notes Kraft",
            "Leather Snap Binder",
            "Die-Cut Tabbed",
            "Extremely Long Custom Cover Name That Would Otherwise Stretch Its Card Row",
        ];
        let mut rects = Vec::new();
        let mut thumb_rects = Vec::new();
        let mut rendered_galley_rows = Vec::new();

        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(360.0, 640.0))),
                ..Default::default()
            },
            |ui| {
                ui.set_max_width(338.0);
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                rects.clear();
                thumb_rects.clear();
                draw_card_grid(ui, &labels, 3, |col_ui, &label| {
                    let id = col_ui.make_persistent_id(("grid_uniform_mobile_test", label));
                    let resp = draw_gallery_card(
                        col_ui,
                        id,
                        label,
                        label,
                        label == "Japanese Stab Bound",
                        &t,
                        |ui, thumb_rect, border_col| {
                            let book = fit_proportional_rect(thumb_rect, 3, 4);
                            thumb_rects.push(book);
                            crate::cover_art::paint_notebook_cover(
                                ui.painter(),
                                book,
                                NotebookCover::ClassicNavy,
                                border_col,
                            );
                        },
                    );
                    rects.push(resp.rect);
                });
            },
        );
        out.textures_delta.clear();

        fn visit_text_rows(shape: &egui::Shape, out: &mut Vec<(String, usize)>) {
            match shape {
                egui::Shape::Text(ts) => {
                    out.push((ts.galley.job.text.clone(), ts.galley.rows.len()));
                }
                egui::Shape::Vec(children) => {
                    for child in children {
                        visit_text_rows(child, out);
                    }
                }
                _ => {}
            }
        }
        for clipped in &out.shapes {
            visit_text_rows(&clipped.shape, &mut rendered_galley_rows);
        }

        assert_eq!(rects.len(), labels.len());
        let expected_h = rects[0].height();
        for (i, rect) in rects.iter().enumerate() {
            assert!(
                (rect.height() - expected_h).abs() <= 0.5,
                "card {i} ({}) height {} differed from expected {expected_h}",
                labels[i],
                rect.height()
            );
        }
        for row in 0..2 {
            let base = row * 3;
            for col in 1..3 {
                assert!(
                    (rects[base + col].bottom() - rects[base].bottom()).abs() <= 0.5,
                    "row {row} col {col} bottom misaligned"
                );
                assert!(
                    (thumb_rects[base + col].top() - thumb_rects[base].top()).abs() <= 0.5,
                    "row {row} col {col} thumbnail top misaligned"
                );
            }
        }
        assert!(
            rendered_galley_rows
                .iter()
                .all(|(_, rows)| *rows <= GALLERY_LABEL_MAX_ROWS),
            "every card label must clamp to at most {GALLERY_LABEL_MAX_ROWS} rows: {rendered_galley_rows:?}"
        );
        assert!(
            rendered_galley_rows
                .iter()
                .any(|(text, _)| text.starts_with("Extremely Long")),
            "expected truncated long label to still be rendered"
        );
    }

    fn encode_solid_cover_png(r: u8, g: u8, b: u8) -> Vec<u8> {
        let img = image::RgbaImage::from_pixel(4, 4, image::Rgba([r, g, b, 255]));
        let mut bytes = Vec::new();
        img.write_to(
            &mut std::io::Cursor::new(&mut bytes),
            image::ImageFormat::Png,
        )
        .expect("encode cover png");
        bytes
    }

    fn frame_texts(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        frames: usize,
        start_time: f64,
    ) -> String {
        let mut out = Vec::new();
        for i in 0..frames {
            let shapes = run_frame(ctx, app, Vec::new(), start_time + (i as f64) * 0.04);
            out.clear();
            collect_texts(&shapes, &mut out);
        }
        out.join(" | ")
    }

    #[test]
    fn custom_cover_upload_and_embedded_rename_preserve_cover_end_to_end() {
        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();
        let green_png = encode_solid_cover_png(24, 180, 96);
        let blue_png = encode_solid_cover_png(32, 96, 220);

        app.hooks.pick_image_file = Some(Box::new(move || {
            Some(crate::PickedOpenFile::Bytes {
                name: "ForestCover.png".to_string(),
                bytes: green_png.clone(),
            })
        }));
        modal::open(&mut app, ActiveModal::NewNotebook);
        let joined = frame_texts(&ctx, &mut app, 4, 0.04);
        assert!(
            joined.contains("Custom Covers"),
            "missing Custom Covers: {joined}"
        );

        click_label(&ctx, &mut app, "Upload Cover Image", 0.24);
        assert!(app.view.new_notebook_custom_cover_id.is_some());
        let uploaded_texts = frame_texts(&ctx, &mut app, 3, 0.44);
        assert!(uploaded_texts.contains("ForestCover"));

        click_label(&ctx, &mut app, "Create Notebook", 0.60);
        assert_eq!(app.view.active_modal, None);
        assert!(app.session.doc.has_cover_page());
        assert_eq!(app.session.doc.page_count(), 2);
        assert!(app.session.doc.pages[0].is_cover);
        assert!(!app.session.doc.pages[1].is_cover);
        assert_eq!(
            app.session
                .doc
                .custom_cover
                .as_ref()
                .map(|c| c.name.as_str()),
            Some("ForestCover")
        );

        let async_q = std::rc::Rc::new(std::cell::RefCell::new(vec![
            crate::AsyncFileEvent::Opened(crate::PickedOpenFile::Bytes {
                name: "OceanCover.png".to_string(),
                bytes: blue_png,
            }),
        ]));
        let poll_q = std::rc::Rc::clone(&async_q);
        app.hooks.pick_image_file = Some(Box::new(|| None));
        app.hooks.poll_file_events =
            Some(Box::new(move || std::mem::take(&mut *poll_q.borrow_mut())));

        modal::open(&mut app, ActiveModal::NotebookSettings);
        let _ = frame_texts(&ctx, &mut app, 3, 0.80);
        click_label(&ctx, &mut app, "Upload Cover Image", 0.96);
        assert_eq!(
            app.view.pending_cover_import,
            Some(crate::PendingCoverImport::NotebookSettings)
        );
        app.poll_async_file_events_and_drops(&ctx);
        assert_eq!(app.view.pending_cover_import, None);

        let _ = frame_texts(&ctx, &mut app, 3, 1.20);
        click_label(&ctx, &mut app, "Save Changes", 1.36);
        assert_eq!(
            app.session
                .doc
                .custom_cover
                .as_ref()
                .map(|c| c.name.as_str()),
            Some("OceanCover")
        );

        let saved_id = app.session.doc.custom_cover.as_ref().unwrap().id.clone();
        app.session
            .execute("cover.delete", &serde_json::json!({ "id": saved_id }))
            .unwrap();

        modal::open(&mut app, ActiveModal::NotebookSettings);
        let embedded_texts = frame_texts(&ctx, &mut app, 3, 1.56);
        assert!(
            embedded_texts.contains("OceanCover"),
            "missing embedded cover in settings: {embedded_texts}"
        );
        app.view.notebook_title_draft = "Renamed With Cover".to_string();
        click_label(&ctx, &mut app, "Save Changes", 1.76);
        assert_eq!(app.session.doc.title, "Renamed With Cover");
        assert_eq!(
            app.session
                .doc
                .custom_cover
                .as_ref()
                .map(|c| c.name.as_str()),
            Some("OceanCover")
        );
    }
}

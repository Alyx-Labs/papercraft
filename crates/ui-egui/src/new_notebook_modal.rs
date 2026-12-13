//! GoodNotes-inspired split-pane New Notebook dialog built with PaperCraft's native UI components.
//!
//! Structure on desktop/tablet (`width >= 660 px`):
//! - **Left sidebar** (`t.panel_bg`): dialog title, notebook title input, interactive **Cover** and
//!   **Paper** preview switcher cards, and bottom organization controls (Folder, Favorite, Tags).
//! - **Right main pane** (`t.field_bg`): top format bar (Page Size dropdown, Paper Color dropdown,
//!   Portrait/Landscape orientation toggle, close `×`), optional inline custom dimensions strip,
//!   scrollable categorized Cover or Paper gallery, and sticky footer with live summary, `Cancel`,
//!   and `Create Notebook`.
//!
//! Automatically adapts to a compact single-column vertical layout on phones and narrow viewports.

use egui::emath::GuiRounding as _;
use egui::{
    Align, Align2, Color32, CornerRadius, FontId, Id, Layout, Margin, Order, Rect, RichText,
    Sense, Stroke, StrokeKind, Vec2, pos2, vec2,
};
use papercraft_color::Color;
use papercraft_doc::{
    NotebookCover, PageOrientation, PageResolutionPreset, PaperColor, PaperTemplate,
};

use crate::PaperCraftApp;
use crate::customization_modals::{
    CUSTOM_COVER_QUICK_HEXES, TemplatePickerTarget, create_new_notebook_from_draft,
    draw_custom_templates_section, draw_inline_custom_cover_studio, paint_hardcover_book_cover,
    paint_paper_preview_colors, paint_tint_chip_swatch, tile_motion_colors,
    try_commit_tag_input_tokens,
};
use crate::icons::{
    Icon, SwitchLayout, SwitchOption, chip_close_button, compact_icon_button, icon_button,
    paint_icon, segmented_switch,
};
use crate::library_folders::{
    display_folder_path, draw_inline_new_folder, folder_depth, folder_leaf, folder_visual_colors,
    known_library_folders, library_tags_with_counts, picker_option_row,
};
use crate::modal::{ActiveModal, ModalMetrics, close, primary_action_button, secondary_action_button};
use crate::theme::{Tokens, studio_combo_box};

pub(crate) const NEW_NOTEBOOK_MODAL_WIDTH: f32 = 880.0;
const PREFERRED_HEIGHT: f32 = 640.0;
const EDGE_PAD: f32 = 13.0;
const TOP_BAR_H: f32 = 54.0;
const FOOTER_H: f32 = 56.0;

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
        ],
    ),
    (
        "Writing & Study",
        &[PaperTemplate::Cornell, PaperTemplate::Checklist],
    ),
    (
        "Planners",
        &[PaperTemplate::WeeklyPlanner, PaperTemplate::MonthlyPlanner],
    ),
    (
        "Specialty",
        &[PaperTemplate::Isometric, PaperTemplate::MusicStaff],
    ),
];

/// Renders the GoodNotes-style New Notebook modal dialog.
pub(crate) fn show(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    eased: f32,
    backdrop_eased: f32,
    interactive: bool,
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
    let max_dialog_h = (viewport.height() - outer_v_pad).max(220.0).floor_ui();
    let dialog_height = PREFERRED_HEIGHT.min(max_dialog_h).floor_ui();
    let inner_w = (dialog_width - 2.0).max(160.0).floor_ui();
    let inner_h = (dialog_height - 2.0).max(160.0).floor_ui();
    let split_layout = dialog_width >= 660.0 && dialog_height >= 420.0;

    let tag = ActiveModal::NewNotebook.id_tag();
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

    let mut should_close = false;
    let mut create_clicked = false;
    let mut close_btn_rect = Rect::NOTHING;
    let mut body_rect = Rect::NOTHING;
    let mut footer_rect = Rect::NOTHING;

    let shadow = ctx.style_of(ctx.theme()).visuals.window_shadow;
    let modal_frame = egui::Frame::NONE
        .fill(t.field_bg)
        .stroke(Stroke::new(1.0, t.border))
        .corner_radius(12.0)
        .inner_margin(Margin::ZERO)
        .shadow(shadow);

    let settle_offset = vec2(
        0.0,
        ((1.0 - eased) * crate::motion::MODAL_SETTLE_OFFSET_Y).round_ui(),
    );
    let safe_shift = viewport.center() - full_viewport.center();

    let modal_resp = egui::Area::new(modal_id)
        .order(Order::Foreground)
        .anchor(Align2::CENTER_CENTER, settle_offset + safe_shift)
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

                if split_layout {
                    let out = draw_split_layout(app, ui, inner_w, inner_h, &t);
                    should_close |= out.close_clicked;
                    create_clicked |= out.create_clicked;
                    close_btn_rect = out.close_btn_rect;
                    body_rect = out.body_rect;
                    footer_rect = out.footer_rect;
                } else {
                    let out = draw_compact_layout(app, ui, inner_w, inner_h, &t);
                    should_close |= out.close_clicked;
                    create_clicked |= out.create_clicked;
                    close_btn_rect = out.close_btn_rect;
                    body_rect = out.body_rect;
                    footer_rect = out.footer_rect;
                }
            });
        });

    let modal_rect = modal_resp.response.rect;
    #[cfg(test)]
    ctx.data_mut(|d| {
        d.insert_temp(
            Id::unique(("papercraft_test_modal_rect", tag)),
            modal_rect,
        );
    });

    if interactive && create_clicked {
        create_new_notebook_from_draft(app);
        close(app);
    } else {
        let pointer_in_modal = backdrop_resp
            .interact_pointer_pos()
            .is_some_and(|pos| modal_rect.contains(pos));
        if interactive && backdrop_resp.clicked() && !pointer_in_modal {
            should_close = true;
        }
        if interactive && should_close {
            close(app);
        }
    }

    ModalMetrics {
        modal_rect,
        close_btn_rect,
        body_rect,
        footer_rect,
        inner_margin: EDGE_PAD + 1.0,
    }
}

struct LayoutOutcome {
    close_clicked: bool,
    create_clicked: bool,
    close_btn_rect: Rect,
    body_rect: Rect,
    footer_rect: Rect,
}

fn draw_split_layout(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    inner_w: f32,
    inner_h: f32,
    t: &Tokens,
) -> LayoutOutcome {
    let left_w = (inner_w * 0.275).clamp(216.0, 246.0).floor_ui();
    let right_w = (inner_w - left_w - 1.0).max(320.0).floor_ui();

    let (full_rect, _) = ui.allocate_exact_size(vec2(inner_w, inner_h), Sense::hover());
    let left_rect = Rect::from_min_size(full_rect.min, vec2(left_w, inner_h));
    let sep_x = left_rect.right();
    let right_rect = Rect::from_min_size(pos2(sep_x + 1.0, full_rect.top()), vec2(right_w, inner_h));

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
    p.vline(sep_x + 0.5, full_rect.y_range(), Stroke::new(1.0, t.border));

    // Left sidebar: title, name field, Cover & Paper preview switcher cards, Folder/Favorite/Tags.
    let mut left_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(left_rect)
            .layout(Layout::top_down(Align::Min)),
    );
    left_ui.set_clip_rect(left_rect.intersect(ui.clip_rect()));
    draw_left_sidebar(app, &mut left_ui, left_w, inner_h, t);

    // Right main pane: top format bar, optional custom dims strip, scrollable gallery, footer.
    let mut right_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(right_rect)
            .layout(Layout::top_down(Align::Min)),
    );
    right_ui.set_clip_rect(right_rect.intersect(ui.clip_rect()));
    right_ui.spacing_mut().item_spacing = Vec2::ZERO;

    let top_rect = Rect::from_min_size(right_rect.min, vec2(right_w, TOP_BAR_H));
    let (close_clicked, close_btn_rect) = draw_right_top_bar(app, &mut right_ui, top_rect, t);
    draw_hline(right_ui.painter(), right_rect.left(), right_rect.right(), top_rect.bottom(), t);

    let footer_top = (right_rect.bottom() - FOOTER_H).max(top_rect.bottom() + 40.0);
    let gallery_outer = Rect::from_min_max(
        pos2(right_rect.left(), top_rect.bottom() + 1.0),
        pos2(right_rect.right(), footer_top - 1.0),
    );
    let body_rect = draw_right_gallery(app, &mut right_ui, gallery_outer, t);

    draw_hline(right_ui.painter(), right_rect.left(), right_rect.right(), footer_top - 0.5, t);
    let footer_box = Rect::from_min_max(pos2(right_rect.left(), footer_top), right_rect.max);
    let (cancel_clicked, create_clicked, footer_rect) =
        draw_footer_bar(app, &mut right_ui, footer_box, true, t);

    LayoutOutcome {
        close_clicked: close_clicked || cancel_clicked,
        create_clicked,
        close_btn_rect,
        body_rect,
        footer_rect,
    }
}

fn draw_compact_layout(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    inner_w: f32,
    inner_h: f32,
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
    let (badge_rect, _) = header_ui.allocate_exact_size(vec2(26.0, 26.0), Sense::hover());
    header_ui
        .painter()
        .rect_filled(badge_rect, 7.0, t.accent_soft);
    paint_icon(header_ui.painter(), badge_rect.shrink(5.0), Icon::Notebook, t.accent);
    header_ui.add_space(8.0);
    header_ui.label(
        RichText::new("New Notebook")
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

    egui::ScrollArea::vertical()
        .id_salt("new_nb_compact_scroll")
        .auto_shrink([false, false])
        .show(&mut scroll_ui, |ui| {
            egui::Frame::NONE
                .inner_margin(Margin::symmetric(12, 10))
                .show(ui, |ui| {
                    ui.set_width((scroll_outer.width() - 24.0).max(160.0));
                    ui.spacing_mut().item_spacing.y = 8.0;

                    draw_title_input_block(app, ui, t);

                    let section = BrowseSection::from_step(app.view.new_notebook_step);
                    let switch_opts = [
                        SwitchOption::new(Some(Icon::Notebook), Some("Cover"), "Browse notebook covers", true),
                        SwitchOption::new(Some(Icon::Paper), Some("Paper"), "Browse paper templates", true),
                    ];
                    let (picked, _) = segmented_switch(
                        ui,
                        "new_nb_compact_section",
                        &switch_opts,
                        Some(section.as_step()),
                        SwitchLayout::EqualWidth,
                        t,
                    );
                    if let Some(idx) = picked {
                        app.view.new_notebook_step = idx;
                    }

                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                        draw_page_size_combo(app, ui, 118.0, t);
                        draw_paper_color_combo(app, ui, 116.0, t);
                        draw_orientation_toggle(app, ui, t);
                    });

                    draw_custom_dimensions_collapse(app, ui, t);

                    match BrowseSection::from_step(app.view.new_notebook_step) {
                        BrowseSection::Cover => draw_cover_gallery(app, ui, t),
                        BrowseSection::Paper => draw_paper_gallery(app, ui, t),
                    }

                    ui.add_space(4.0);
                    draw_collapsible_category(
                        ui,
                        "compact_org",
                        "Folder, Favorite & Tags",
                        false,
                        t,
                        |ui| {
                            draw_organization_controls(app, ui, t);
                        },
                    );
                });
        });

    draw_hline(
        root_ui.painter(),
        full_rect.left(),
        full_rect.right(),
        footer_top - 0.5,
        t,
    );
    let footer_box = Rect::from_min_max(pos2(full_rect.left(), footer_top), full_rect.max);
    let (cancel_clicked, create_clicked, footer_rect) =
        draw_footer_bar(app, &mut root_ui, footer_box, false, t);

    LayoutOutcome {
        close_clicked: close_clicked || cancel_clicked,
        create_clicked,
        close_btn_rect,
        body_rect,
        footer_rect,
    }
}

fn draw_left_sidebar(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    left_w: f32,
    inner_h: f32,
    t: &Tokens,
) {
    let pad_x = 14.0;
    let content_w = (left_w - pad_x * 2.0).max(160.0);

    egui::ScrollArea::vertical()
        .id_salt("new_nb_left_sidebar_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.set_min_height(inner_h);
            egui::Frame::NONE
                .inner_margin(Margin::symmetric(pad_x as i8, 14))
                .show(ui, |ui| {
                    ui.set_width(content_w);
                    ui.spacing_mut().item_spacing.y = 0.0;

                    // Sidebar Header ("New Notebook")
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let (badge_rect, _) =
                            ui.allocate_exact_size(vec2(24.0, 24.0), Sense::hover());
                        ui.painter().rect_filled(badge_rect, 6.0, t.accent_soft);
                        paint_icon(ui.painter(), badge_rect.shrink(4.5), Icon::Notebook, t.accent);
                        ui.label(
                            RichText::new("New Notebook")
                                .size(15.0)
                                .strong()
                                .color(t.text),
                        );
                    });

                    ui.add_space(12.0);
                    draw_title_input_block(app, ui, t);

                    ui.add_space(12.0);
                    let section = BrowseSection::from_step(app.view.new_notebook_step);

                    // Cover Preview Switcher Card
                    ui.label(
                        RichText::new("Cover")
                            .size(11.5)
                            .strong()
                            .color(if section == BrowseSection::Cover {
                                t.accent
                            } else {
                                t.text_muted
                            }),
                    );
                    ui.add_space(5.0);
                    if draw_sidebar_cover_card(
                        app,
                        ui,
                        content_w,
                        section == BrowseSection::Cover,
                        t,
                    )
                    .clicked()
                    {
                        app.view.new_notebook_step = BrowseSection::Cover.as_step();
                    }

                    ui.add_space(12.0);

                    // Paper Preview Switcher Card
                    ui.label(
                        RichText::new("Paper")
                            .size(11.5)
                            .strong()
                            .color(if section == BrowseSection::Paper {
                                t.accent
                            } else {
                                t.text_muted
                            }),
                    );
                    ui.add_space(5.0);
                    if draw_sidebar_paper_card(
                        app,
                        ui,
                        content_w,
                        section == BrowseSection::Paper,
                        t,
                    )
                    .clicked()
                    {
                        app.view.new_notebook_step = BrowseSection::Paper.as_step();
                    }

                    ui.add_space(14.0);
                    let (sep_rect, _) =
                        ui.allocate_exact_size(vec2(content_w, 1.0), Sense::hover());
                    ui.painter().hline(
                        sep_rect.x_range(),
                        sep_rect.center().y,
                        Stroke::new(1.0, t.border),
                    );
                    ui.add_space(10.0);

                    draw_organization_controls(app, ui, t);
                });
        });
}

fn draw_title_input_block(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    ui.label(RichText::new("Title").size(11.5).strong().color(t.text_muted));
    ui.add_space(5.0);

    let edit_id = ui.make_persistent_id("new_notebook_title_input");
    let has_focus = ui.ctx().memory(|m| m.has_focus(edit_id));
    let avail_w = ui.available_width().max(120.0);
    let box_fill = if t.is_dark {
        Color32::from_rgb(0x10, 0x13, 0x1A)
    } else {
        Color32::WHITE
    };
    let stroke = if has_focus {
        Stroke::new(1.6, t.accent)
    } else {
        Stroke::new(1.0, t.border)
    };

    egui::Frame::NONE
        .fill(box_fill)
        .stroke(stroke)
        .corner_radius(8.0)
        .inner_margin(Margin::symmetric(9, 5))
        .show(ui, |ui| {
            ui.set_width((avail_w - 20.0).max(90.0));
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 7.0;
                let (icon_rect, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                paint_icon(
                    ui.painter(),
                    icon_rect,
                    Icon::Edit,
                    if has_focus { t.accent } else { t.text_muted },
                );
                let input_w = (ui.available_width() - 2.0).max(60.0);
                let resp = ui.add(
                    egui::TextEdit::singleline(&mut app.view.new_notebook_title)
                        .id(edit_id)
                        .desired_width(input_w)
                        .frame(egui::Frame::NONE)
                        .margin(Margin::ZERO)
                        .align(Align2::LEFT_CENTER)
                        .font(FontId::proportional(13.0))
                        .text_color(t.text)
                        .hint_text("Untitled Notebook"),
                );
                crate::record_text_edit_snapshot(
                    ui.ctx(),
                    &resp,
                    &app.view.new_notebook_title,
                    false,
                    false,
                );
            });
        });
}

fn draw_sidebar_cover_card(
    app: &PaperCraftApp,
    ui: &mut egui::Ui,
    width: f32,
    active: bool,
    t: &Tokens,
) -> egui::Response {
    let card_id = ui.make_persistent_id("new_nb_sidebar_cover_card");
    let style = sidebar_card_motion(ui, card_id, active, t);
    let label = app.view.new_notebook_cover.display_label();
    let title_on_cover = app.view.new_notebook_title.trim();
    let cover_title = (!title_on_cover.is_empty()).then_some(title_on_cover);

    let frame_resp = egui::Frame::NONE
        .fill(style.fill)
        .stroke(style.stroke)
        .corner_radius(10.0)
        .inner_margin(Margin::symmetric(10, 10))
        .show(ui, |ui| {
            ui.set_width((width - 22.0).max(120.0));
            ui.vertical_centered(|ui| {
                let (book_rect, _) = ui.allocate_exact_size(vec2(58.0, 78.0), Sense::hover());
                paint_hardcover_book_cover(
                    ui.painter(),
                    book_rect,
                    app.view.new_notebook_cover,
                    cover_title,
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
    ui: &mut egui::Ui,
    width: f32,
    active: bool,
    t: &Tokens,
) -> egui::Response {
    let card_id = ui.make_persistent_id("new_nb_sidebar_paper_card");
    let style = sidebar_card_motion(ui, card_id, active, t);
    let label = active_paper_style_label(app);
    let (eff_w, eff_h) = app.view.new_notebook_format.effective_dimensions();
    let colors = app.view.new_notebook_color.resolved_colors(
        app.session.prefs.theme,
        app.session.prefs.auto_contrast_with_theme,
    );
    let is_custom_tpl = app.view.new_notebook_custom_template_id.is_some();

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
                paint_paper_preview_colors(
                    ui.painter(),
                    sheet_rect,
                    if is_custom_tpl {
                        PaperTemplate::Blank
                    } else {
                        app.view.new_notebook_template
                    },
                    colors,
                    style.border_color,
                );
                if is_custom_tpl {
                    paint_icon(
                        ui.painter(),
                        Rect::from_center_size(sheet_rect.center(), vec2(18.0, 18.0)),
                        Icon::Image,
                        t.accent,
                    );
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

fn draw_organization_controls(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    let known_folders = known_library_folders(app);
    let library_tags = library_tags_with_counts(app);
    let avail_w = ui.available_width().max(150.0);

    // Row 1 labels: Folder + Favorite
    ui.horizontal(|ui| {
        ui.label(RichText::new("Folder").size(11.0).strong().color(t.text_muted));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(
                RichText::new("Favorite")
                    .size(11.0)
                    .strong()
                    .color(t.text_muted),
            );
        });
    });
    ui.add_space(4.0);

    // Row 1 controls: compact folder dropdown + Favorite star toggle button
    let fav_btn_w = 28.0;
    let combo_w = (avail_w - fav_btn_w - 6.0).max(100.0);
    let mut folder_options = known_folders.clone();
    if !app.view.new_notebook_folder.is_empty()
        && !folder_options
            .iter()
            .any(|f| f.eq_ignore_ascii_case(&app.view.new_notebook_folder))
    {
        folder_options.push(app.view.new_notebook_folder.clone());
        folder_options.sort_by_cached_key(|path| {
            path.split('/')
                .map(str::to_lowercase)
                .collect::<Vec<String>>()
        });
    }
    let folder_display = if app.view.new_notebook_folder.is_empty() {
        "Unfiled (no folder)".to_string()
    } else {
        display_folder_path(&app.view.new_notebook_folder)
    };

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        studio_combo_box(
            ui,
            "new_nb_sidebar_folder_combo",
            RichText::new(&folder_display).size(11.5).color(t.text),
            combo_w,
            |ui| {
                if picker_option_row(
                    ui,
                    Icon::Inbox,
                    None,
                    "Unfiled (no folder)",
                    0,
                    app.view.new_notebook_folder.is_empty(),
                    t,
                )
                .clicked()
                {
                    app.view.new_notebook_folder.clear();
                }
                for option in &folder_options {
                    let depth = folder_depth(option).saturating_sub(1);
                    let active = app.view.new_notebook_folder.eq_ignore_ascii_case(option);
                    let icon = if active {
                        Icon::FolderOpen
                    } else {
                        Icon::Folder
                    };
                    let icon_color = app
                        .session
                        .prefs
                        .folder_color(option)
                        .map(|c| folder_visual_colors(Some(c), t).icon);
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
                        app.view.new_notebook_folder = option.clone();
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

        let fav = app.view.new_notebook_favorite;
        let fav_tip = if fav {
            "Favorite — click to remove star"
        } else {
            "Mark Favorite — pin in Favorites on Home"
        };
        if icon_button(ui, Icon::Star, None, fav, true, t)
            .on_hover_text(fav_tip)
            .clicked()
        {
            app.view.new_notebook_favorite = !fav;
        }
    });

    // Inline new-folder creation box when triggered from the dropdown.
    let new_folder_id = ui.make_persistent_id("new_nb_sidebar_inline_new_folder");
    crate::motion::animated_collapse(ui, new_folder_id, app.view.folder_picker_new_open, 92.0, |ui| {
        draw_inline_new_folder(
            ui,
            &folder_options,
            &mut app.view.new_notebook_folder,
            &mut app.view.folder_picker_new_open,
            &mut app.view.folder_picker_new_name,
            t,
        );
    });

    ui.add_space(10.0);
    ui.label(RichText::new("Tags").size(11.0).strong().color(t.text_muted));
    ui.add_space(4.0);

    let tag_resp = ui.add_sized(
        [avail_w, 26.0],
        egui::TextEdit::singleline(&mut app.view.new_notebook_tag_input)
            .id(ui.make_persistent_id("new_nb_sidebar_tag_input"))
            .margin(Margin::symmetric(8, 3))
            .align(Align2::LEFT_CENTER)
            .font(FontId::proportional(11.5))
            .hint_text("Add tags (comma-separated)..."),
    );
    crate::record_text_edit_snapshot(
        ui.ctx(),
        &tag_resp,
        &app.view.new_notebook_tag_input,
        false,
        false,
    );
    let tag_enter = tag_resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
    if tag_enter && !app.view.new_notebook_tag_input.trim().is_empty()
        && try_commit_tag_input_tokens(
            &app.view.new_notebook_tag_input,
            &mut app.view.new_notebook_tags,
        )
    {
        app.view.new_notebook_tag_input.clear();
    }

    // Active tag chips
    if !app.view.new_notebook_tags.is_empty() {
        ui.add_space(5.0);
        let mut remove_idx = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
            for (idx, tag_ref) in app.view.new_notebook_tags.iter().enumerate() {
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
                            ui.label(
                                RichText::new(format!("#{tag_ref}"))
                                    .size(10.5)
                                    .strong()
                                    .color(vis.selected_text),
                            );
                            if chip_close_button(ui, "Remove tag", vis.selected_text, t).clicked() {
                                remove_idx = Some(idx);
                            }
                        });
                    });
            }
        });
        if let Some(rm_idx) = remove_idx {
            app.view.new_notebook_tags.remove(rm_idx);
        }
    }

    // Quick 1-click library tag suggestions
    let unused_suggestions: Vec<String> = library_tags
        .iter()
        .map(|(name, _)| name.as_str())
        .filter(|cand| !app.view.new_notebook_tags.iter().any(|existing| existing == cand))
        .take(3)
        .map(str::to_owned)
        .collect();
    if !unused_suggestions.is_empty() {
        ui.add_space(5.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
            for suggestion in &unused_suggestions {
                let sug_color = app.session.prefs.tag_color(suggestion);
                let sug_border = sug_color.map_or(t.border, |c| {
                    folder_visual_colors(Some(c), t).icon
                });
                let resp = ui
                    .add(
                        egui::Button::new(
                            RichText::new(format!("+#{suggestion}"))
                                .size(10.0)
                                .color(t.text_muted),
                        )
                        .fill(t.field_bg)
                        .stroke(Stroke::new(1.0, sug_border))
                        .corner_radius(CornerRadius::same(7))
                        .min_size(vec2(0.0, 20.0)),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text("Click to add existing library tag");
                if resp.clicked() {
                    app.view.new_notebook_tags.push(suggestion.clone());
                    app.view.new_notebook_tags =
                        papercraft_doc::sanitize_notebook_tags(&app.view.new_notebook_tags);
                }
            }
        });
    }
}

fn draw_right_top_bar(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    top_rect: Rect,
    t: &Tokens,
) -> (bool, Rect) {
    let inner = top_rect.shrink2(vec2(EDGE_PAD, EDGE_PAD));
    let mut bar_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(inner)
            .layout(Layout::left_to_right(Align::Center)),
    );
    bar_ui.spacing_mut().item_spacing.x = 8.0;

    draw_page_size_combo(app, &mut bar_ui, 134.0, t);
    draw_paper_color_combo(app, &mut bar_ui, 132.0, t);

    bar_ui
        .with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            let close_resp = icon_button(ui, Icon::Close, None, false, true, t)
                .on_hover_text("Close dialog (Esc)");
            draw_orientation_toggle(app, ui, t);
            (close_resp.clicked(), close_resp.rect)
        })
        .inner
}

fn draw_page_size_combo(app: &mut PaperCraftApp, ui: &mut egui::Ui, width: f32, t: &Tokens) {
    let orient = app.view.new_notebook_format.orientation;
    let current = app.view.new_notebook_format.preset;
    let selected_label = page_size_display_label(current, orient);

    studio_combo_box(
        ui,
        "new_nb_page_size_combo",
        RichText::new(selected_label).size(12.0).color(t.text),
        width,
        |ui| {
            for &preset in PageResolutionPreset::ALL {
                let active = preset == current;
                let title = page_size_display_label(preset, orient);
                let dims = if preset == PageResolutionPreset::Custom {
                    format!(
                        "{} × {} pt",
                        app.view.new_notebook_format.custom_width.clamp(64, 8192),
                        app.view.new_notebook_format.custom_height.clamp(64, 8192)
                    )
                } else {
                    let (w, h) = preset.dimensions_with_orientation(orient);
                    format!("{w} × {h} pt")
                };
                if draw_combo_option_with_meta(ui, title, &dims, active, t).clicked() {
                    app.view.new_notebook_format.select_preset(preset);
                }
            }
        },
    )
    .response
    .on_hover_text("Choose sheet size and aspect ratio");
}

fn draw_paper_color_combo(app: &mut PaperCraftApp, ui: &mut egui::Ui, width: f32, t: &Tokens) {
    let current = app.view.new_notebook_color;
    studio_combo_box(
        ui,
        "new_nb_paper_color_combo",
        RichText::new(current.label()).size(12.0).color(t.text),
        width,
        |ui| {
            for &color in PaperColor::ALL {
                let active = color == current;
                if draw_paper_color_combo_row(ui, color, active, t).clicked() {
                    app.view.new_notebook_color = color;
                }
            }
        },
    )
    .response
    .on_hover_text("Choose paper sheet tint");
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
        if selected {
            p.rect_filled(rect, CornerRadius::same(5), t.accent_soft);
        } else if resp.hovered() {
            p.rect_filled(rect, CornerRadius::same(5), t.border.gamma_multiply(0.45));
        }
        let fg = if selected { t.accent } else { t.text };
        let title_galley = p.layout_no_wrap(title.to_string(), FontId::proportional(12.0), fg);
        p.galley(
            pos2(rect.left() + 9.0, rect.center().y - title_galley.size().y * 0.5),
            title_galley,
            fg,
        );
        let meta_color = if selected {
            t.accent.gamma_multiply(0.85)
        } else {
            t.text_muted
        };
        let meta_galley = p.layout_no_wrap(meta.to_string(), FontId::monospace(10.5), meta_color);
        let meta_x = rect.right() - (if selected { 26.0 } else { 10.0 }) - meta_galley.size().x;
        p.galley(
            pos2(meta_x, rect.center().y - meta_galley.size().y * 0.5),
            meta_galley,
            meta_color,
        );
        if selected {
            let check = Rect::from_center_size(pos2(rect.right() - 13.0, rect.center().y), vec2(12.0, 12.0));
            paint_icon(p, check, Icon::Check, t.accent);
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
        if selected {
            p.rect_filled(rect, CornerRadius::same(5), t.accent_soft);
        } else if resp.hovered() {
            p.rect_filled(rect, CornerRadius::same(5), t.border.gamma_multiply(0.45));
        }
        let swatch_rect = Rect::from_center_size(pos2(rect.left() + 18.0, rect.center().y), vec2(18.0, 14.0));
        paint_tint_chip_swatch(p, swatch_rect, color, if selected { t.accent } else { t.border });
        let fg = if selected { t.accent } else { t.text };
        let galley = p.layout_no_wrap(color.label().to_string(), FontId::proportional(12.0), fg);
        p.galley(
            pos2(swatch_rect.right() + 8.0, rect.center().y - galley.size().y * 0.5),
            galley,
            fg,
        );
        if selected {
            let check = Rect::from_center_size(pos2(rect.right() - 13.0, rect.center().y), vec2(12.0, 12.0));
            paint_icon(p, check, Icon::Check, t.accent);
        }
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(color.description())
}

fn draw_orientation_toggle(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    let track_id = ui.make_persistent_id("new_nb_orientation_toggle");
    let seg_w = 28.0;
    let seg_h = 24.0;
    let pad = 2.0;
    let gap = 2.0;
    let track_w = pad * 2.0 + seg_w * 2.0 + gap;
    let track_h = seg_h + pad * 2.0;
    let (track_rect, _) = ui.allocate_exact_size(vec2(track_w, track_h), Sense::hover());

    let seg_rects = [
        Rect::from_min_size(pos2(track_rect.left() + pad, track_rect.top() + pad), vec2(seg_w, seg_h)),
        Rect::from_min_size(
            pos2(track_rect.left() + pad + seg_w + gap, track_rect.top() + pad),
            vec2(seg_w, seg_h),
        ),
    ];
    let orientations = [PageOrientation::Portrait, PageOrientation::Landscape];
    let active_idx = usize::from(app.view.new_notebook_format.orientation == PageOrientation::Landscape);

    let mut hovered = [false; 2];
    for idx in 0..2 {
        let seg_resp = ui
            .interact(seg_rects[idx], track_id.with(("seg", idx)), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(orientations[idx].short_hint());
        hovered[idx] = seg_resp.hovered();
        if seg_resp.clicked() {
            app.view.new_notebook_format.set_orientation(orientations[idx]);
        }
    }

    if ui.is_rect_visible(track_rect) {
        let p = ui.painter();
        p.rect(
            track_rect,
            CornerRadius::same(7),
            t.panel_bg,
            Stroke::new(1.0, t.border),
            StrokeKind::Inside,
        );

        let target_x = seg_rects[active_idx].left() - track_rect.left();
        let anim_x = track_rect.left()
            + ui.ctx().animate_value_with_time(
                track_id.with("pill_x"),
                target_x,
                crate::motion::MICRO_DURATION_S,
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
            if !is_active && hovered[idx] {
                p.rect_filled(seg_rects[idx], CornerRadius::same(5), t.border.gamma_multiply(0.35));
            }
            let glyph_size = if idx == 0 {
                vec2(9.0, 13.0)
            } else {
                vec2(13.0, 9.0)
            };
            let glyph_rect = Rect::from_center_size(seg_rects[idx].center(), glyph_size);
            let fg = if is_active { t.accent } else { t.text_muted };
            p.rect_stroke(
                glyph_rect,
                CornerRadius::same(2),
                Stroke::new(1.4, fg),
                StrokeKind::Inside,
            );
            // Tiny top line inside the mini page icon to clarify orientation.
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

fn draw_custom_dimensions_collapse(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    let custom_open = app.view.new_notebook_format.preset == PageResolutionPreset::Custom;
    let collapse_id = ui.make_persistent_id("new_nb_custom_dims_bar");
    crate::motion::animated_collapse(ui, collapse_id, custom_open, 42.0, |ui| {
        egui::Frame::NONE
            .fill(t.panel_bg)
            .stroke(Stroke::new(1.0, t.border))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::symmetric(10, 6))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                crate::theme::studio_wrapped_row(ui, vec2(8.0, 4.0), 26.0, |ui| {
                    let mut w_val = app.view.new_notebook_format.custom_width.clamp(64, 8192);
                    let mut h_val = app.view.new_notebook_format.custom_height.clamp(64, 8192);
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
                        app.view
                            .new_notebook_format
                            .set_custom_dimensions(w_val, h_val);
                    }
                    if compact_icon_button(ui, Icon::RotateCw, None, false, true, t)
                        .on_hover_text("Swap custom width and height")
                        .clicked()
                    {
                        app.view.new_notebook_format.swap_dimensions();
                    }
                });
            });
        ui.add_space(10.0);
    });
}

fn draw_right_gallery(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    gallery_outer: Rect,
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
    let scroll_id = match BrowseSection::from_step(app.view.new_notebook_step) {
        BrowseSection::Cover => "new_nb_cover_gallery_scroll",
        BrowseSection::Paper => "new_nb_paper_gallery_scroll",
    };

    egui::ScrollArea::vertical()
        .id_salt(scroll_id)
        .auto_shrink([false, false])
        .show(&mut gallery_ui, |ui| {
            egui::Frame::NONE
                .inner_margin(Margin::symmetric(pad_x as i8, pad_y as i8))
                .show(ui, |ui| {
                    ui.set_width(content_w);
                    ui.spacing_mut().item_spacing.y = 0.0;

                    draw_custom_dimensions_collapse(app, ui, t);

                    match BrowseSection::from_step(app.view.new_notebook_step) {
                        BrowseSection::Cover => draw_cover_gallery(app, ui, t),
                        BrowseSection::Paper => draw_paper_gallery(app, ui, t),
                    }
                });
        });

    gallery_outer.shrink2(vec2(pad_x, pad_y))
}

fn draw_cover_gallery(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    let cols = gallery_columns(ui.available_width());

    draw_collapsible_category(ui, "cover_classic", "Classic Hardcovers", true, t, |ui| {
        draw_card_grid(ui, NotebookCover::ALL, cols, |col_ui, &cover| {
            let selected = app.view.new_notebook_cover == cover;
            let tile_id = col_ui.make_persistent_id(("new_nb_cover_classic", cover.label()));
            if draw_gallery_card(
                col_ui,
                tile_id,
                cover.label(),
                cover.description(),
                selected,
                t,
                |ui, thumb_rect, border_col| {
                    let book = fit_proportional_rect(thumb_rect, 3, 4);
                    paint_hardcover_book_cover(ui.painter(), book, cover, None, border_col);
                },
            )
            .clicked()
            {
                app.view.new_notebook_cover = cover;
                app.view.cover_color_draft.set_color(cover.primary_color());
                app.view.cover_color_draft.open = false;
            }
        });
    });

    ui.add_space(16.0);

    draw_collapsible_category(ui, "cover_palette", "Studio Palette", true, t, |ui| {
        draw_card_grid(ui, CUSTOM_COVER_QUICK_HEXES, cols, |col_ui, &(name, hex)| {
            let Some(swatch_color) = Color::from_hex(hex) else {
                return;
            };
            let cover = NotebookCover::from_color(swatch_color);
            let selected = app.view.new_notebook_cover == cover;
            let tile_id = col_ui.make_persistent_id(("new_nb_cover_palette", hex));
            let tip = format!("{name} ({hex})");
            if draw_gallery_card(
                col_ui,
                tile_id,
                name,
                &tip,
                selected,
                t,
                |ui, thumb_rect, border_col| {
                    let book = fit_proportional_rect(thumb_rect, 3, 4);
                    paint_hardcover_book_cover(ui.painter(), book, cover, None, border_col);
                },
            )
            .clicked()
            {
                app.view.new_notebook_cover = cover;
                app.view.cover_color_draft.set_color(swatch_color);
            }
        });
    });

    ui.add_space(16.0);

    draw_collapsible_category(ui, "cover_custom", "Custom Color", true, t, |ui| {
        draw_inline_custom_cover_studio(
            ui,
            &mut app.view.new_notebook_cover,
            &mut app.view.cover_color_draft,
            t,
        );
    });
}

fn draw_paper_gallery(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    let cols = gallery_columns(ui.available_width());
    let (eff_w, eff_h) = app.view.new_notebook_format.effective_dimensions();
    let preview_colors = app.view.new_notebook_color.resolved_colors(
        app.session.prefs.theme,
        app.session.prefs.auto_contrast_with_theme,
    );

    for (cat_idx, &(cat_title, templates)) in PAPER_CATEGORIES.iter().enumerate() {
        if cat_idx > 0 {
            ui.add_space(16.0);
        }
        draw_collapsible_category(
            ui,
            cat_title,
            cat_title,
            true,
            t,
            |ui| {
                draw_card_grid(ui, templates, cols, |col_ui, &template| {
                    let selected = app.view.new_notebook_template == template
                        && app.view.new_notebook_custom_template_id.is_none();
                    let tile_id = col_ui.make_persistent_id(("new_nb_paper_tile", template.label()));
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
                            paint_paper_preview_colors(
                                ui.painter(),
                                sheet_rect,
                                template,
                                preview_colors,
                                border_col,
                            );
                        },
                    )
                    .clicked()
                    {
                        app.view.new_notebook_template = template;
                        app.view.new_notebook_custom_template_id = None;
                    }
                });
            },
        );
    }

    ui.add_space(16.0);

    draw_collapsible_category(ui, "paper_custom", "Custom Templates", true, t, |ui| {
        draw_custom_templates_section(app, ui, TemplatePickerTarget::NewNotebook, t);
    });
}

fn draw_collapsible_category(
    ui: &mut egui::Ui,
    id_key: &str,
    title: &str,
    default_open: bool,
    t: &Tokens,
    add_body: impl FnOnce(&mut egui::Ui),
) {
    let state_id = ui.make_persistent_id(("new_nb_cat_open", id_key));
    let mut is_open = ui
        .ctx()
        .data(|d| d.get_temp::<bool>(state_id))
        .unwrap_or(default_open);

    let header_w = ui.available_width().max(120.0);
    let (header_rect, resp) = ui.allocate_exact_size(vec2(header_w, 24.0), Sense::click());
    if resp.clicked() {
        is_open = !is_open;
        ui.ctx().data_mut(|d| d.insert_temp(state_id, is_open));
    }
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);

    if ui.is_rect_visible(header_rect) {
        let p = ui.painter();
        if resp.hovered() {
            p.rect_filled(
                header_rect.expand2(vec2(4.0, 1.0)),
                CornerRadius::same(6),
                t.border.gamma_multiply(0.28),
            );
        }
        // Crisp disclosure triangle (▾ open, ▸ collapsed)
        let cx = header_rect.left() + 6.0;
        let cy = header_rect.center().y;
        let tri = if is_open {
            vec![
                pos2(cx - 4.0, cy - 2.0),
                pos2(cx + 4.0, cy - 2.0),
                pos2(cx, cy + 3.0),
            ]
        } else {
            vec![
                pos2(cx - 2.0, cy - 4.0),
                pos2(cx + 3.0, cy),
                pos2(cx - 2.0, cy + 4.0),
            ]
        };
        p.add(egui::Shape::convex_polygon(tri, t.text_muted, Stroke::NONE));

        let galley = p.layout_no_wrap(title.to_string(), FontId::proportional(13.0), t.text);
        p.galley(
            pos2(header_rect.left() + 18.0, cy - galley.size().y * 0.5),
            galley,
            t.text,
        );
    }

    if is_open {
        ui.add_space(8.0);
        add_body(ui);
    }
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
    for (row_idx, row) in rows.into_iter().enumerate() {
        ui.columns(cols, |col_uis| {
            for (col_idx, item) in row.iter().enumerate() {
                draw_tile(&mut col_uis[col_idx], item);
            }
        });
        if row_idx + 1 < total_rows {
            ui.add_space(8.0);
        }
    }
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
    let card_fill = if selected {
        style.fill
    } else {
        crate::motion::lerp_color(t.field_bg, style.fill, 0.55)
    };
    let card_stroke = if selected {
        Stroke::new(1.8, t.accent)
    } else {
        style.stroke
    };

    let frame_resp = egui::Frame::NONE
        .fill(card_fill)
        .stroke(card_stroke)
        .corner_radius(10.0)
        .inner_margin(Margin::symmetric(6, 9))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.vertical_centered(|ui| {
                let thumb_w = ui.available_width().clamp(54.0, 82.0);
                let (thumb_rect, _) = ui.allocate_exact_size(vec2(thumb_w, 86.0), Sense::hover());
                paint_thumb(ui, thumb_rect, style.border_color);
                ui.add_space(7.0);
                ui.add(
                    egui::Label::new(
                        RichText::new(label)
                            .size(11.0)
                            .strong()
                            .color(style.fg_color),
                    )
                    .wrap(),
                );
            });
        })
        .response;

    let click_resp = ui
        .interact(frame_resp.rect, id, Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tooltip);
    ui.ctx()
        .data_mut(|d| d.insert_temp(id.with("hov_mem"), click_resp.hovered()));
    click_resp
}

fn draw_footer_bar(
    app: &PaperCraftApp,
    ui: &mut egui::Ui,
    footer_box: Rect,
    show_summary: bool,
    t: &Tokens,
) -> (bool, bool, Rect) {
    let inner = footer_box.shrink2(vec2(EDGE_PAD, EDGE_PAD));
    let mut cancel_clicked = false;
    let mut create_clicked = false;

    let mut f_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(inner)
            .layout(Layout::right_to_left(Align::Center)),
    );
    f_ui.spacing_mut().item_spacing.x = 8.0;

    if primary_action_button(&mut f_ui, "Create Notebook", true, t).clicked() {
        create_clicked = true;
    }
    if secondary_action_button(&mut f_ui, "Cancel", true, t).clicked() {
        cancel_clicked = true;
    }

    if show_summary {
        let summary = build_summary_line(app);
        f_ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            ui.add(
                egui::Label::new(
                    RichText::new(summary)
                        .size(11.0)
                        .color(t.text_muted),
                )
                .truncate(),
            );
        });
    }

    (cancel_clicked, create_clicked, inner)
}

fn build_summary_line(app: &PaperCraftApp) -> String {
    let (w, h) = app.view.new_notebook_format.effective_dimensions();
    let preset_name = page_size_display_label(
        app.view.new_notebook_format.preset,
        app.view.new_notebook_format.orientation,
    );
    format!(
        "{} · {} · {} · {} ({w} × {h} pt) ({})",
        app.view.new_notebook_cover.display_label(),
        active_paper_style_label(app),
        app.view.new_notebook_color.label(),
        preset_name,
        app.view.new_notebook_format.orientation.label(),
    )
}

fn active_paper_style_label(app: &PaperCraftApp) -> String {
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
    let scale = (container.width() / w).min(container.height() / h);
    let rw = (w * scale).clamp(16.0, container.width());
    let rh = (h * scale).clamp(16.0, container.height());
    Rect::from_center_size(container.center(), vec2(rw, rh))
}

fn draw_hline(painter: &egui::Painter, left: f32, right: f32, y: f32, t: &Tokens) {
    painter.hline(left..=right, y, Stroke::new(1.0, t.border));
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

    #[test]
    fn goodnotes_modal_switches_between_cover_and_paper_galleries_and_creates_notebook() {
        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();
        app.session
            .execute("notebook.setMetadata", &json!({ "index": 0, "tags": ["exam"] }))
            .unwrap();

        modal::open(&mut app, ActiveModal::NewNotebook);
        assert_eq!(app.view.new_notebook_step, 0);

        let mut texts = Vec::new();
        for i in 0..5 {
            let shapes = run_frame(&ctx, &mut app, Vec::new(), 0.02 + f64::from(i) * 0.04);
            texts.clear();
            collect_texts(&shapes, &mut texts);
        }
        let joined = texts.join(" | ");
        assert!(joined.contains("New Notebook"), "got: {joined}");
        assert!(joined.contains("Classic Hardcovers"), "got: {joined}");
        assert!(joined.contains("Studio Palette"), "got: {joined}");
        assert!(joined.contains("Custom Color"), "got: {joined}");
        assert!(joined.contains("Create Notebook"), "got: {joined}");

        // Pick a cover from the Cover gallery.
        click_label(&ctx, &mut app, "Sage Green", 0.30);
        assert_eq!(app.view.new_notebook_cover, NotebookCover::SageGreen);

        // Switch to Paper gallery via the left Paper preview card.
        click_label(&ctx, &mut app, PaperTemplate::RuledNarrow.label(), 0.55);
        assert_eq!(app.view.new_notebook_step, 1);

        let mut paper_texts = Vec::new();
        for i in 0..4 {
            let shapes = run_frame(&ctx, &mut app, Vec::new(), 0.80 + f64::from(i) * 0.03);
            paper_texts.clear();
            collect_texts(&shapes, &mut paper_texts);
        }
        let paper_joined = paper_texts.join(" | ");
        assert!(paper_joined.contains("Essentials"), "got: {paper_joined}");
        assert!(paper_joined.contains("Writing & Study"), "got: {paper_joined}");
        assert!(paper_joined.contains("Planners"), "got: {paper_joined}");
        assert!(paper_joined.contains("Specialty"), "got: {paper_joined}");

        // Select Cornell paper template, add favorite/tags/custom title, and create in 1 click.
        click_label(&ctx, &mut app, PaperTemplate::Cornell.label(), 1.00);
        assert_eq!(app.view.new_notebook_template, PaperTemplate::Cornell);

        app.view.new_notebook_title = "Linear Algebra".to_string();
        app.view.new_notebook_folder = "University/Fall".to_string();
        app.view.new_notebook_favorite = true;
        app.view.new_notebook_tag_input = "math, notes".to_string();
        click_label(&ctx, &mut app, "+#exam", 1.25);
        app.view
            .new_notebook_format
            .select_preset(PageResolutionPreset::A4);
        app.view
            .new_notebook_format
            .set_orientation(PageOrientation::Landscape);

        click_label(&ctx, &mut app, "Create Notebook", 1.50);
        assert_eq!(app.view.active_modal, None);
        assert_eq!(app.session.doc.title, "Linear Algebra");
        assert_eq!(app.session.doc.cover, NotebookCover::SageGreen);
        assert_eq!(app.session.doc.paper_template, PaperTemplate::Cornell);
        assert_eq!(app.session.doc.folder_path, "University/Fall");
        assert!(app.session.doc.favorite);
        assert_eq!(app.session.doc.tags, vec!["exam", "math", "notes"]);
        assert_eq!(app.session.doc.page_dimensions(0), Some((1684, 1190)));
    }
}

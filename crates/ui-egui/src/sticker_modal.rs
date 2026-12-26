//! Centered 2-step Save as Sticker dialog for adding canvas selections to collections.
//!
//! Step 1 ("Add 1 element to...") lets the user pick an existing collection or click
//! "New collection" to open Step 2 ("Create new collection"). Custom stickers are saved
//! without a name and all mutations dispatch through `papercraft-engine` commands
//! (`element.folderCreate`, `element.save`, and `element.folderDelete` on rollback).

use egui::emath::GuiRounding as _;
use egui::{CornerRadius, Margin, Rect, RichText, Stroke, Vec2};
use papercraft_doc::{
    MAX_ELEMENT_IMAGES, MAX_ELEMENT_SHAPES, MAX_ELEMENT_STROKES, MAX_ELEMENT_TEXTS, SavedElement,
    sanitize_folder_path,
};
use serde_json::json;

use crate::icons::Icon;
use crate::modal::{self, ActiveModal, secondary_action_button};
use crate::theme::Tokens;
use crate::{PaperCraftApp, SaveStickerStep, SelectedObject, StickerFolderFilter, StickersTab};

const MAX_COLLECTION_NAME_LEN: usize = 48;
const DEFAULT_COLLECTION_NAME: &str = "Untitled collection";

/// Snapshots the active selection and opens the centered Add to Collection dialog.
pub(crate) fn open_save_sticker(app: &mut PaperCraftApp) {
    if crate::active_selection_list(app).is_empty() {
        return;
    }
    modal::open(app, ActiveModal::SaveSticker);
}

/// Initializes draft fields for [`ActiveModal::SaveSticker`] from the active selection.
pub(crate) fn prepare_draft_from_selection(app: &mut PaperCraftApp) {
    let targets = crate::active_selection_list(app);
    let targets_json = crate::toolbar::selected_targets_json(&targets);
    let preview = app.session.preview_element_from_targets(&targets_json);

    app.view.save_sticker_step = SaveStickerStep::ChooseCollection;
    app.view.sticker_collection_name_draft.clear();
    app.view.save_sticker_focus_pending = false;
    app.view.save_sticker_targets = targets.clone();
    app.view.save_sticker_preview = preview;
    app.view.save_sticker_error =
        initial_validation_error(&targets, app.view.save_sticker_preview.is_some());
}

fn initial_validation_error(targets: &[SelectedObject], has_preview: bool) -> Option<String> {
    if targets.is_empty() {
        return Some("Select at least one stroke, shape, text box, or image first.".to_string());
    }
    let (strokes, shapes, texts, images) = count_selected_kinds(targets);
    if strokes > MAX_ELEMENT_STROKES
        || shapes > MAX_ELEMENT_SHAPES
        || texts > MAX_ELEMENT_TEXTS
        || images > MAX_ELEMENT_IMAGES
    {
        return Some(
            "This selection exceeds the maximum number of items allowed in a single sticker."
                .to_string(),
        );
    }
    if !has_preview {
        return Some("Could not prepare a sticker preview for the current selection.".to_string());
    }
    None
}

fn count_selected_kinds(targets: &[SelectedObject]) -> (usize, usize, usize, usize) {
    let mut strokes = 0usize;
    let mut shapes = 0usize;
    let mut texts = 0usize;
    let mut images = 0usize;
    for obj in targets {
        match obj {
            SelectedObject::Stroke(_) => strokes += 1,
            SelectedObject::Shape(_) => shapes += 1,
            SelectedObject::Text(_) => texts += 1,
            SelectedObject::Image(_) => images += 1,
        }
    }
    (strokes, shapes, texts, images)
}

fn format_selection_summary(targets: &[SelectedObject]) -> String {
    let (strokes, shapes, texts, images) = count_selected_kinds(targets);
    let mut parts = Vec::with_capacity(4);
    let push_part = |parts: &mut Vec<String>, count: usize, singular: &str, plural: &str| {
        if count > 0 {
            let noun = if count == 1 { singular } else { plural };
            parts.push(format!("{count} {noun}"));
        }
    };
    push_part(&mut parts, strokes, "stroke", "strokes");
    push_part(&mut parts, shapes, "shape", "shapes");
    push_part(&mut parts, texts, "text box", "text boxes");
    push_part(&mut parts, images, "image", "images");
    if parts.is_empty() {
        "No items selected".to_string()
    } else {
        parts.join(", ")
    }
}

fn can_commit_save_sticker(app: &PaperCraftApp) -> bool {
    !app.view.save_sticker_targets.is_empty() && app.view.save_sticker_preview.is_some()
}

fn folder_exists(app: &PaperCraftApp, candidate: &str) -> bool {
    app.session
        .prefs
        .sticker_folders
        .iter()
        .any(|existing| existing.eq_ignore_ascii_case(candidate))
}

fn resolve_new_collection_name(app: &PaperCraftApp, draft: &str) -> Result<String, String> {
    let trimmed = draft.trim();
    if trimmed.is_empty() {
        if !folder_exists(app, DEFAULT_COLLECTION_NAME) {
            return Ok(DEFAULT_COLLECTION_NAME.to_string());
        }
        for suffix in 2..=999usize {
            let candidate = format!("{DEFAULT_COLLECTION_NAME} {suffix}");
            if !folder_exists(app, &candidate) {
                return Ok(candidate);
            }
        }
        return Err("Too many untitled collections. Enter a custom collection name.".to_string());
    }
    let clean = sanitize_folder_path(trimmed);
    if clean.is_empty() {
        return Err("Enter a valid collection name using letters or numbers.".to_string());
    }
    if folder_exists(app, &clean) {
        return Err(format!(
            "A collection named \"{clean}\" already exists. Choose a different name."
        ));
    }
    Ok(clean)
}

fn commit_save_into_collection(app: &mut PaperCraftApp, folder_path: &str) -> bool {
    if !can_commit_save_sticker(app) {
        if app.view.save_sticker_error.is_none() {
            app.view.save_sticker_error = initial_validation_error(
                &app.view.save_sticker_targets,
                app.view.save_sticker_preview.is_some(),
            );
        }
        return false;
    }
    let targets_json = crate::toolbar::selected_targets_json(&app.view.save_sticker_targets);
    match app.session.execute(
        "element.save",
        &json!({
            "targets": targets_json,
            "folder_path": folder_path,
        }),
    ) {
        Ok(_) => {
            app.view.save_sticker_error = None;
            app.view.stickers_tab = StickersTab::Saved;
            app.view.sticker_folder_filter = StickerFolderFilter::Folder(folder_path.to_string());
            true
        }
        Err(err) => {
            app.view.save_sticker_error = Some(err.to_string());
            false
        }
    }
}

fn commit_create_collection_and_save(app: &mut PaperCraftApp) -> bool {
    if !can_commit_save_sticker(app) {
        if app.view.save_sticker_error.is_none() {
            app.view.save_sticker_error = initial_validation_error(
                &app.view.save_sticker_targets,
                app.view.save_sticker_preview.is_some(),
            );
        }
        return false;
    }
    let folder_name =
        match resolve_new_collection_name(app, &app.view.sticker_collection_name_draft) {
            Ok(name) => name,
            Err(msg) => {
                app.view.save_sticker_error = Some(msg);
                return false;
            }
        };
    if let Err(err) = app
        .session
        .execute("element.folderCreate", &json!({ "path": folder_name }))
    {
        app.view.save_sticker_error = Some(err.to_string());
        return false;
    }
    let targets_json = crate::toolbar::selected_targets_json(&app.view.save_sticker_targets);
    match app.session.execute(
        "element.save",
        &json!({
            "targets": targets_json,
            "folder_path": folder_name,
        }),
    ) {
        Ok(_) => {
            app.view.sticker_collection_name_draft.clear();
            app.view.save_sticker_error = None;
            app.view.save_sticker_step = SaveStickerStep::ChooseCollection;
            app.view.stickers_tab = StickersTab::Saved;
            app.view.sticker_folder_filter = StickerFolderFilter::Folder(folder_name);
            true
        }
        Err(err) => {
            let _ = app
                .session
                .execute("element.folderDelete", &json!({ "path": folder_name }));
            app.view.save_sticker_error = Some(err.to_string());
            false
        }
    }
}

fn create_collection_cta_id() -> egui::Id {
    egui::Id::NULL.with("papercraft_create_sticker_collection_cta")
}

/// Renders the active step body of the Save as Sticker modal. Returns `true` to close.
pub(crate) fn render_body(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) -> bool {
    match app.view.save_sticker_step {
        SaveStickerStep::ChooseCollection => render_choose_collection_body(app, ui, t),
        SaveStickerStep::CreateCollection => render_create_collection_body(app, ui, t),
    }
}

fn render_choose_collection_body(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) -> bool {
    let theme = app.session.prefs.theme;
    let (auto_contrast, paper_color) = crate::effective_doc_ink_context(app);
    let inner_w = ui.available_width().max(200.0).floor_ui();
    let short_vp = crate::safe_viewport_rect(app, ui.ctx()).height() < 480.0;
    let can_save = can_commit_save_sticker(app);

    // Centered element preview strip matching the collection picker flow.
    egui::Frame::new()
        .fill(t.panel_bg)
        .stroke(Stroke::new(1.0, t.border))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(12, if short_vp { 8 } else { 12 }))
        .show(ui, |ui| {
            let card_inner_w = (inner_w - 26.0).max(160.0).floor_ui();
            ui.set_width(card_inner_w);
            ui.vertical_centered(|ui| {
                let box_w = if short_vp { 80.0 } else { 104.0 };
                let box_h = if short_vp { 58.0 } else { 78.0 };
                let (preview_rect, _) =
                    ui.allocate_exact_size(Vec2::new(box_w, box_h), egui::Sense::hover());
                let preview_bg = t.preview_well_bg();
                ui.painter().rect(
                    preview_rect,
                    CornerRadius::same(8),
                    preview_bg,
                    Stroke::new(1.0, t.border),
                    egui::StrokeKind::Inside,
                );
                if let Some(el) = app.view.save_sticker_preview.as_ref() {
                    crate::toolbar::paint_element_preview(
                        ui,
                        preview_rect.shrink(6.0),
                        el,
                        t,
                        theme,
                        auto_contrast,
                        paper_color,
                    );
                } else {
                    ui.painter().text(
                        preview_rect.center(),
                        egui::Align2::CENTER_CENTER,
                        "No preview",
                        egui::FontId::proportional(11.0),
                        t.text_muted,
                    );
                }
                ui.add_space(6.0);
                ui.label(
                    RichText::new(format_selection_summary(&app.view.save_sticker_targets))
                        .size(11.0)
                        .color(t.text_muted),
                );
            });
        });

    ui.add_space(if short_vp { 8.0 } else { 12.0 });

    let folders = app.session.prefs.sticker_folders.clone();
    let saved_elements = app.session.prefs.saved_elements.clone();
    let cols: usize = if inner_w < 340.0 { 2 } else { 3 };
    let gap = 10.0_f32;
    let total_tiles = 1 + folders.len();
    let needs_scroll = total_tiles > cols * 2;
    let grid_w = if needs_scroll {
        (inner_w - 10.0).max(180.0).floor_ui()
    } else {
        inner_w
    };
    let tile_w = ((grid_w - gap * (cols.saturating_sub(1) as f32)) / (cols as f32))
        .max(88.0)
        .floor_ui();
    let tile_box_h = tile_w
        .clamp(78.0, if short_vp { 86.0 } else { 108.0 })
        .floor_ui();

    let mut open_create_step = false;
    let mut picked_folder: Option<String> = None;

    let mut draw_grid = |ui: &mut egui::Ui| {
        let mut tile_idx = 0usize;
        while tile_idx < total_tiles {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for col in 0..cols {
                    let idx = tile_idx + col;
                    if idx >= total_tiles {
                        break;
                    }
                    if idx == 0 {
                        if draw_new_collection_tile(ui, tile_w, tile_box_h, t) {
                            open_create_step = true;
                        }
                    } else if let Some(folder_name) = folders.get(idx - 1) {
                        let members: Vec<&SavedElement> = saved_elements
                            .iter()
                            .filter(|el| {
                                el.folder_path
                                    .as_deref()
                                    .is_some_and(|p| p.eq_ignore_ascii_case(folder_name))
                            })
                            .collect();
                        if draw_collection_tile(
                            ui,
                            folder_name,
                            &members,
                            tile_w,
                            tile_box_h,
                            can_save,
                            t,
                            theme,
                            auto_contrast,
                            paper_color,
                        ) {
                            picked_folder = Some(folder_name.clone());
                        }
                    }
                }
            });
            tile_idx += cols;
            if tile_idx < total_tiles {
                ui.add_space(10.0);
            }
        }
    };

    if needs_scroll {
        let scroll_id = ui.make_persistent_id("papercraft_save_sticker_collections_scroll");
        let pending_y = crate::scrollbar::take_pending_offset(ui.ctx(), scroll_id);
        let mut area = egui::ScrollArea::vertical()
            .id_salt("papercraft_save_sticker_collections_scroll")
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .max_height(if short_vp { 170.0 } else { 276.0 })
            .auto_shrink([false, true]);
        if let Some(y) = pending_y {
            area = area.vertical_scroll_offset(y).animated(false);
        }
        let scroll_out = area.show(ui, |ui| {
            draw_grid(ui);
        });
        if scroll_out.inner_rect.width() >= 24.0 {
            let rail_right = scroll_out.inner_rect.right() + 6.0;
            let rail_top = scroll_out.inner_rect.top() + 2.0;
            let rail_bottom = (scroll_out.inner_rect.bottom() - 2.0).max(rail_top);
            let rail_rect = egui::Rect::from_min_max(
                egui::pos2(rail_right - 12.0, rail_top),
                egui::pos2(rail_right, rail_bottom),
            );
            crate::scrollbar::attach_vertical_slim(ui, app, &scroll_out, rail_rect, 1.5, true, t);
        }
    } else {
        draw_grid(ui);
    }

    if folders.is_empty() {
        ui.add_space(6.0);
        ui.add(
            egui::Label::new(
                RichText::new("No collections yet. Click New collection to create your first one.")
                    .size(11.0)
                    .color(t.text_muted),
            )
            .wrap(),
        );
    }

    if let Some(err) = app.view.save_sticker_error.as_deref() {
        render_error_banner(ui, inner_w, err, t);
    }

    if open_create_step {
        app.view.save_sticker_step = SaveStickerStep::CreateCollection;
        app.view.sticker_collection_name_draft.clear();
        app.view.save_sticker_focus_pending = true;
        if can_commit_save_sticker(app) {
            app.view.save_sticker_error = None;
        }
        return false;
    }

    if let Some(folder) = picked_folder {
        return commit_save_into_collection(app, &folder);
    }

    false
}

fn draw_new_collection_tile(ui: &mut egui::Ui, tile_w: f32, box_h: f32, t: &Tokens) -> bool {
    let mut clicked = false;
    ui.allocate_ui_with_layout(
        Vec2::new(tile_w, box_h + 26.0),
        egui::Layout::top_down(egui::Align::Center),
        |ui| {
            let (card_rect, resp) =
                ui.allocate_exact_size(Vec2::new(tile_w, box_h), egui::Sense::click());
            let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
            let hov_t = crate::motion::hover_factor(ui.ctx(), resp.id.with("hov"), resp.hovered());
            let press_t = crate::motion::press_factor(
                ui.ctx(),
                resp.id.with("prs"),
                resp.is_pointer_button_down_on(),
            );
            let tint_t = (hov_t + press_t * 0.35).clamp(0.0, 1.0);
            let fill = crate::motion::lerp_color(
                t.accent_soft,
                crate::motion::lerp_color(t.accent_soft, t.accent, 0.14),
                tint_t,
            );
            let stroke_color = crate::motion::lerp_color(
                crate::motion::lerp_color(t.accent, t.border, 0.45),
                t.accent,
                tint_t,
            );
            ui.painter().rect(
                card_rect,
                CornerRadius::same(10),
                fill,
                Stroke::new(crate::motion::lerp_f32(1.25, 1.6, hov_t), stroke_color),
                egui::StrokeKind::Inside,
            );
            let circle_r = 18.0_f32;
            let circle_center = card_rect.center();
            ui.painter()
                .circle_stroke(circle_center, circle_r, Stroke::new(1.5, t.accent));
            let plus_rect = Rect::from_center_size(circle_center, Vec2::splat(16.0));
            crate::icons::paint_icon(ui.painter(), plus_rect, Icon::Plus, t.accent_icon_fg());

            ui.add_space(5.0);
            ui.add(
                egui::Label::new(
                    RichText::new("New collection")
                        .size(11.5)
                        .strong()
                        .color(t.text),
                )
                .truncate(),
            );
            if resp
                .on_hover_text("Create a new collection and save this sticker inside it")
                .clicked()
            {
                clicked = true;
            }
        },
    );
    clicked
}

#[allow(clippy::too_many_arguments)]
fn draw_collection_tile(
    ui: &mut egui::Ui,
    folder_name: &str,
    members: &[&SavedElement],
    tile_w: f32,
    box_h: f32,
    enabled: bool,
    t: &Tokens,
    theme: papercraft_doc::UiTheme,
    auto_contrast: bool,
    paper_color: papercraft_doc::PaperColor,
) -> bool {
    let mut clicked = false;
    ui.allocate_ui_with_layout(
        Vec2::new(tile_w, box_h + 40.0),
        egui::Layout::top_down(egui::Align::Center),
        |ui| {
            let (card_rect, resp) =
                ui.allocate_exact_size(Vec2::new(tile_w, box_h), egui::Sense::click());
            let resp = if enabled {
                resp.on_hover_cursor(egui::CursorIcon::PointingHand)
            } else {
                resp
            };
            let hov_t = crate::motion::hover_factor(
                ui.ctx(),
                resp.id.with("hov"),
                enabled && resp.hovered(),
            );
            let press_t = crate::motion::press_factor(
                ui.ctx(),
                resp.id.with("prs"),
                enabled && resp.is_pointer_button_down_on(),
            );
            let tint_t = (hov_t + press_t * 0.35).clamp(0.0, 1.0);
            let fill = crate::motion::lerp_color(
                t.panel_bg,
                crate::motion::lerp_color(t.panel_bg, t.accent_soft, 0.35),
                tint_t,
            );
            let border = crate::motion::lerp_color(t.border, t.accent, tint_t);
            ui.painter().rect(
                card_rect,
                CornerRadius::same(10),
                fill,
                Stroke::new(crate::motion::lerp_f32(1.0, 1.5, hov_t), border),
                egui::StrokeKind::Inside,
            );

            // 2x2 miniature preview grid of up to 4 stickers in this collection.
            let pad = 6.0_f32;
            let cell_gap = 4.0_f32;
            let grid_rect = card_rect.shrink(pad);
            let cell_w = ((grid_rect.width() - cell_gap) * 0.5).max(12.0).floor_ui();
            let cell_h = ((grid_rect.height() - cell_gap) * 0.5).max(12.0).floor_ui();
            let filled_cell_bg = t.preview_well_bg();
            let empty_cell_bg = crate::motion::lerp_color(t.panel_bg, t.field_bg, 0.45);
            for slot in 0..4usize {
                let col = (slot % 2) as f32;
                let row = (slot / 2) as f32;
                let min = egui::pos2(
                    (grid_rect.left() + col * (cell_w + cell_gap)).floor_ui(),
                    (grid_rect.top() + row * (cell_h + cell_gap)).floor_ui(),
                );
                let cell_rect = Rect::from_min_size(min, Vec2::new(cell_w, cell_h));
                if let Some(el) = members.get(slot) {
                    ui.painter()
                        .rect_filled(cell_rect, CornerRadius::same(5), filled_cell_bg);
                    crate::toolbar::paint_element_preview(
                        ui,
                        cell_rect.shrink(2.0),
                        el,
                        t,
                        theme,
                        auto_contrast,
                        paper_color,
                    );
                } else {
                    ui.painter()
                        .rect_filled(cell_rect, CornerRadius::same(5), empty_cell_bg);
                }
            }

            ui.add_space(5.0);
            ui.add(
                egui::Label::new(
                    RichText::new(folder_name)
                        .size(11.5)
                        .strong()
                        .color(if enabled { t.text } else { t.text_muted }),
                )
                .truncate(),
            );
            ui.label(
                RichText::new(members.len().to_string())
                    .size(10.5)
                    .color(t.text_muted),
            );

            let tip = if enabled {
                format!("Add sticker to \"{folder_name}\"")
            } else {
                "Delete an unused sticker before saving another".to_string()
            };
            if resp.on_hover_text(tip).clicked() {
                clicked = true;
            }
        },
    );
    clicked
}

fn render_create_collection_body(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) -> bool {
    let theme = app.session.prefs.theme;
    let (auto_contrast, paper_color) = crate::effective_doc_ink_context(app);
    let inner_w = ui.available_width().max(200.0).floor_ui();
    let short_vp = crate::safe_viewport_rect(app, ui.ctx()).height() < 480.0;

    ui.label(RichText::new("Name").size(13.0).strong().color(t.text));
    ui.add(
        egui::Label::new(
            RichText::new(
                "Name this collection to organize your stickers. Leave blank for \"Untitled collection\".",
            )
            .size(11.0)
            .color(t.text_muted),
        )
        .wrap(),
    );
    ui.add_space(6.0);

    // Keep focus while the modal step transition swaps between animated and settled child UIs.
    let edit_id = egui::Id::NULL.with("papercraft_create_sticker_collection_name");
    let edit_resp = ui.add_sized(
        [inner_w, 34.0],
        egui::TextEdit::singleline(&mut app.view.sticker_collection_name_draft)
            .id(edit_id)
            .hint_text(DEFAULT_COLLECTION_NAME)
            .char_limit(MAX_COLLECTION_NAME_LEN)
            .margin(Margin::symmetric(10, 2))
            .align(egui::Align2::LEFT_CENTER),
    );
    if app.view.save_sticker_focus_pending {
        edit_resp.request_focus();
        app.view.save_sticker_focus_pending = false;
    }
    if edit_resp.changed() && can_commit_save_sticker(app) {
        app.view.save_sticker_error = None;
    }
    crate::record_text_edit_snapshot(
        ui.ctx(),
        &edit_resp,
        &app.view.sticker_collection_name_draft,
        false,
        false,
    );
    let enter_submit = edit_resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));

    ui.add_space(if short_vp { 8.0 } else { 14.0 });

    // Element preview strip matching the Create New Collection screen.
    egui::Frame::new()
        .fill(t.panel_bg)
        .stroke(Stroke::new(1.0, t.border))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(12, if short_vp { 8 } else { 12 }))
        .show(ui, |ui| {
            let card_inner_w = (inner_w - 26.0).max(160.0).floor_ui();
            ui.set_width(card_inner_w);
            ui.horizontal(|ui| {
                let box_w = if short_vp { 68.0 } else { 84.0 };
                let box_h = if short_vp { 54.0 } else { 68.0 };
                let (preview_rect, _) =
                    ui.allocate_exact_size(Vec2::new(box_w, box_h), egui::Sense::hover());
                let preview_bg = t.preview_well_bg();
                ui.painter().rect(
                    preview_rect,
                    CornerRadius::same(8),
                    preview_bg,
                    Stroke::new(1.0, t.border),
                    egui::StrokeKind::Inside,
                );
                if let Some(el) = app.view.save_sticker_preview.as_ref() {
                    crate::toolbar::paint_element_preview(
                        ui,
                        preview_rect.shrink(6.0),
                        el,
                        t,
                        theme,
                        auto_contrast,
                        paper_color,
                    );
                }
                ui.add_space(10.0);
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new("Selected element")
                            .size(12.5)
                            .strong()
                            .color(t.text),
                    );
                    ui.add(
                        egui::Label::new(
                            RichText::new(format!(
                                "{} will be saved directly into this new collection.",
                                format_selection_summary(&app.view.save_sticker_targets)
                            ))
                            .size(11.0)
                            .color(t.text_muted),
                        )
                        .wrap(),
                    );
                });
            });
        });

    if let Some(err) = app.view.save_sticker_error.as_deref() {
        render_error_banner(ui, inner_w, err, t);
    }

    if enter_submit {
        if commit_create_collection_and_save(app) {
            crate::motion::clear_reject_shake(ui.ctx(), create_collection_cta_id());
            return true;
        }
        crate::motion::trigger_reject_shake(ui.ctx(), create_collection_cta_id());
    }

    false
}

fn render_error_banner(ui: &mut egui::Ui, inner_w: f32, err: &str, t: &Tokens) {
    ui.add_space(8.0);
    egui::Frame::new()
        .fill(t.danger_bg)
        .stroke(Stroke::new(1.0, t.danger_border))
        .corner_radius(CornerRadius::same(7))
        .inner_margin(Margin::symmetric(10, 7))
        .show(ui, |ui| {
            ui.set_width((inner_w - 22.0).max(160.0).floor_ui());
            ui.add(egui::Label::new(RichText::new(err).size(11.5).color(t.danger_fg)).wrap());
        });
}

/// Renders the active step footer of the Save as Sticker modal. Returns `true` to close.
pub(crate) fn render_footer(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) -> bool {
    let mut should_close = false;
    match app.view.save_sticker_step {
        SaveStickerStep::ChooseCollection => {
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if secondary_action_button(ui, "Cancel", true, t).clicked() {
                        crate::motion::clear_reject_shake(ui.ctx(), create_collection_cta_id());
                        should_close = true;
                    }
                });
            });
        }
        SaveStickerStep::CreateCollection => {
            let can_save = can_commit_save_sticker(app);
            ui.horizontal(|ui| {
                if crate::modal::step_action_button(
                    ui,
                    "Back",
                    Icon::PrevPage,
                    false,
                    false,
                    true,
                    t,
                )
                .clicked()
                {
                    crate::motion::clear_reject_shake(ui.ctx(), create_collection_cta_id());
                    app.view.save_sticker_step = SaveStickerStep::ChooseCollection;
                    app.view.sticker_collection_name_draft.clear();
                    app.view.save_sticker_error = initial_validation_error(
                        &app.view.save_sticker_targets,
                        app.view.save_sticker_preview.is_some(),
                    );
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if crate::modal::step_action_button_rejectable(
                        ui,
                        crate::modal::StepButtonSpec {
                            label: "Create collection",
                            icon: Icon::Check,
                            icon_after: false,
                            primary: true,
                            enabled: can_save,
                            allow_reject_click: true,
                            explicit_id: Some(create_collection_cta_id()),
                        },
                        t,
                    )
                    .clicked()
                    {
                        if commit_create_collection_and_save(app) {
                            crate::motion::clear_reject_shake(ui.ctx(), create_collection_cta_id());
                            should_close = true;
                        } else {
                            crate::motion::trigger_reject_shake(
                                ui.ctx(),
                                create_collection_cta_id(),
                            );
                        }
                    }
                    if secondary_action_button(ui, "Cancel", true, t).clicked() {
                        crate::motion::clear_reject_shake(ui.ctx(), create_collection_cta_id());
                        should_close = true;
                    }
                });
            });
        }
    }
    should_close
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn run_modal_frame(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        time: f64,
        events: Vec<egui::Event>,
    ) -> Vec<egui::epaint::ClippedShape> {
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 800.0),
            )),
            time: Some(time),
            predicted_dt: 0.05,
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

    fn run_modal_frames(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        time: &mut f64,
        count: usize,
    ) -> Vec<egui::epaint::ClippedShape> {
        let mut shapes = Vec::new();
        for _ in 0..count {
            *time += 0.05;
            shapes = run_modal_frame(ctx, app, *time, Vec::new());
        }
        shapes
    }

    fn collect_text(shapes: &[egui::epaint::ClippedShape]) -> String {
        let mut buf = String::new();
        fn visit(s: &egui::Shape, out: &mut String) {
            match s {
                egui::Shape::Text(t) => {
                    out.push_str(t.galley.text());
                    out.push('\n');
                }
                egui::Shape::Vec(v) => v.iter().for_each(|c| visit(c, out)),
                _ => {}
            }
        }
        for c in shapes {
            visit(&c.shape, &mut buf);
        }
        buf
    }

    fn find_text_center(shapes: &[egui::epaint::ClippedShape], label: &str) -> Option<egui::Pos2> {
        fn visit(s: &egui::Shape, label: &str) -> Option<egui::Pos2> {
            match s {
                egui::Shape::Text(t) if t.galley.text() == label => {
                    Some(t.pos + t.galley.size() * 0.5)
                }
                egui::Shape::Vec(v) => v.iter().find_map(|c| visit(c, label)),
                _ => None,
            }
        }
        shapes.iter().find_map(|c| visit(&c.shape, label))
    }

    fn click_point(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        time: &mut f64,
        pos: egui::Pos2,
    ) -> Vec<egui::epaint::ClippedShape> {
        let mut shapes = Vec::new();
        for pressed in [true, false] {
            *time += 0.05;
            shapes = run_modal_frame(
                ctx,
                app,
                *time,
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
        shapes
    }

    fn click_new_collection(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        time: &mut f64,
        shapes: &[egui::epaint::ClippedShape],
    ) {
        let label =
            find_text_center(shapes, "New collection").expect("New collection tile should render");
        click_point(ctx, app, time, egui::pos2(label.x, label.y - 36.0));
        assert_eq!(
            app.view.save_sticker_step,
            SaveStickerStep::CreateCollection
        );
    }

    #[test]
    fn two_step_collection_flow_creates_collection_and_saves_nameless_stickers() {
        let mut app = PaperCraftApp::default();
        app.session
            .execute(
                "shape.insert",
                &json!({ "kind": "Rectangle", "x1": 100.0, "y1": 120.0, "x2": 240.0, "y2": 220.0 }),
            )
            .unwrap();
        app.view.selected_object = Some(SelectedObject::Shape(0));
        app.view.selected_objects = vec![SelectedObject::Shape(0)];

        open_save_sticker(&mut app);
        assert_eq!(app.view.active_modal, Some(ActiveModal::SaveSticker));
        assert_eq!(
            app.view.save_sticker_step,
            SaveStickerStep::ChooseCollection
        );
        assert!(app.view.save_sticker_preview.is_some());
        assert_eq!(app.view.save_sticker_error, None);

        let ctx = egui::Context::default();
        let mut t = 0.0;
        let mut shapes = run_modal_frames(&ctx, &mut app, &mut t, 5);
        let text = collect_text(&shapes);
        assert!(text.contains("Add 1 element to..."), "got:\n{text}");
        assert!(text.contains("New collection"), "got:\n{text}");

        // Click "New collection" card (just above its label).
        click_new_collection(&ctx, &mut app, &mut t, &shapes);

        shapes = run_modal_frames(&ctx, &mut app, &mut t, 5);
        let step2_text = collect_text(&shapes);
        assert!(
            step2_text.contains("Create new collection"),
            "got:\n{step2_text}"
        );

        // Back button returns to Step 1.
        let back_pos = find_text_center(&shapes, "Back").expect("Back button should render");
        click_point(&ctx, &mut app, &mut t, back_pos);
        assert_eq!(
            app.view.save_sticker_step,
            SaveStickerStep::ChooseCollection
        );

        // Re-enter Step 2 and create a named collection.
        shapes = run_modal_frames(&ctx, &mut app, &mut t, 5);
        click_new_collection(&ctx, &mut app, &mut t, &shapes);
        shapes = run_modal_frames(&ctx, &mut app, &mut t, 5);

        app.view.sticker_collection_name_draft = "Study Icons".to_string();
        let create_pos = find_text_center(&shapes, "Create collection")
            .expect("Create collection CTA should render");
        click_point(&ctx, &mut app, &mut t, create_pos);

        assert_eq!(app.view.active_modal, None);
        assert_eq!(app.session.prefs.sticker_folders, vec!["Study Icons"]);
        assert_eq!(app.session.prefs.saved_elements.len(), 1);
        assert!(app.session.prefs.saved_elements[0].name.is_empty());
        assert_eq!(
            app.session.prefs.saved_elements[0].folder_path.as_deref(),
            Some("Study Icons")
        );
        assert_eq!(
            app.view.sticker_folder_filter,
            StickerFolderFilter::Folder("Study Icons".to_string())
        );

        // Re-open modal and click existing "Study Icons" tile directly -> saves nameless sticker.
        open_save_sticker(&mut app);
        shapes = run_modal_frames(&ctx, &mut app, &mut t, 5);
        let existing_label =
            find_text_center(&shapes, "Study Icons").expect("Study Icons tile should render");
        click_point(
            &ctx,
            &mut app,
            &mut t,
            egui::pos2(existing_label.x, existing_label.y - 36.0),
        );
        assert_eq!(app.view.active_modal, None);
        assert_eq!(app.session.prefs.saved_elements.len(), 2);
        assert!(app.session.prefs.saved_elements[1].name.is_empty());
        assert_eq!(
            app.session.prefs.saved_elements[1].folder_path.as_deref(),
            Some("Study Icons")
        );
    }

    #[test]
    fn blank_collection_name_keeps_focus_and_enter_creates_default_collection() {
        let mut app = PaperCraftApp::default();
        app.session
            .execute(
                "shape.insert",
                &json!({ "kind": "Rectangle", "x1": 100.0, "y1": 120.0, "x2": 240.0, "y2": 220.0 }),
            )
            .unwrap();
        app.view.selected_object = Some(SelectedObject::Shape(0));
        app.view.selected_objects = vec![SelectedObject::Shape(0)];

        open_save_sticker(&mut app);
        let ctx = egui::Context::default();
        let mut t = 0.0;
        let shapes = run_modal_frames(&ctx, &mut app, &mut t, 5);
        click_new_collection(&ctx, &mut app, &mut t, &shapes);
        let _ = run_modal_frames(&ctx, &mut app, &mut t, 6);
        assert!(app.view.sticker_collection_name_draft.is_empty());
        assert_eq!(
            app.view.save_sticker_step,
            SaveStickerStep::CreateCollection
        );
        assert!(ctx.memory(|m| m.focused().is_some()));

        t += 0.05;
        run_modal_frame(
            &ctx,
            &mut app,
            t,
            vec![egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert_eq!(app.view.active_modal, None);
        assert_eq!(app.session.prefs.saved_elements.len(), 1);
        assert!(app.session.prefs.saved_elements[0].name.is_empty());
        assert_eq!(
            app.session.prefs.saved_elements[0].folder_path.as_deref(),
            Some("Untitled collection")
        );
    }

    #[test]
    fn cancel_does_not_save_and_limit_error_blocks_create_collection() {
        let mut app = PaperCraftApp::default();
        app.session
            .execute(
                "shape.insert",
                &json!({ "kind": "Ellipse", "x1": 90.0, "y1": 90.0, "x2": 180.0, "y2": 180.0 }),
            )
            .unwrap();
        app.view.selected_object = Some(SelectedObject::Shape(0));
        app.view.selected_objects = vec![SelectedObject::Shape(0)];

        open_save_sticker(&mut app);
        let ctx = egui::Context::default();
        let mut t = 0.0;
        let shapes = run_modal_frames(&ctx, &mut app, &mut t, 5);
        let cancel_pos = find_text_center(&shapes, "Cancel").expect("Cancel button should render");
        click_point(&ctx, &mut app, &mut t, cancel_pos);
        assert_eq!(app.view.active_modal, None);
        assert!(app.session.prefs.saved_elements.is_empty());

        // Pre-populate more than the former 48-sticker limit and verify saving still succeeds.
        let points = vec![
            papercraft_doc::StrokeSample::from_xy_pressure(1.0, 2.0, 0.5),
            papercraft_doc::StrokeSample::from_xy_pressure(6.0, 10.0, 0.8),
        ];
        for idx in 0..60 {
            app.session.prefs.saved_elements.push(SavedElement {
                id: format!("el_{idx}"),
                width: 24.0,
                height: 24.0,
                strokes: vec![papercraft_doc::InkStroke::new(
                    papercraft_doc::StrokeId(1),
                    papercraft_doc::PenSettings::default(),
                    points.clone(),
                    points.clone(),
                )],
                ..SavedElement::default()
            });
        }
        open_save_sticker(&mut app);
        assert_eq!(app.view.active_modal, Some(ActiveModal::SaveSticker));
        assert!(app.view.save_sticker_error.is_none());
        assert!(can_commit_save_sticker(&app));
        let overflow_shapes = run_modal_frames(&ctx, &mut app, &mut t, 5);
        click_new_collection(&ctx, &mut app, &mut t, &overflow_shapes);
        let overflow_step2 = run_modal_frames(&ctx, &mut app, &mut t, 5);
        app.view.sticker_collection_name_draft = "Overflow OK".to_string();
        let overflow_create_pos = find_text_center(&overflow_step2, "Create collection")
            .expect("Create collection button above former cap");
        click_point(&ctx, &mut app, &mut t, overflow_create_pos);
        assert_eq!(app.view.active_modal, None);
        assert_eq!(app.session.prefs.saved_elements.len(), 61);
        assert_eq!(app.session.prefs.sticker_folders, vec!["Overflow OK"]);

        // Verify Step 2 CTA reject-shakes and blocks save on the per-sticker item limit.
        for idx in 0..MAX_ELEMENT_SHAPES {
            let offset = (idx as f32) * 2.0;
            app.session
                .execute(
                    "shape.insert",
                    &json!({ "kind": "Ellipse", "x1": offset, "y1": offset, "x2": offset + 10.0, "y2": offset + 10.0 }),
                )
                .unwrap();
        }
        let too_many: Vec<SelectedObject> = (0..=MAX_ELEMENT_SHAPES)
            .map(SelectedObject::Shape)
            .collect();
        app.view.selected_object = too_many.first().copied();
        app.view.selected_objects = too_many;

        open_save_sticker(&mut app);
        assert_eq!(app.view.active_modal, Some(ActiveModal::SaveSticker));
        assert!(app.view.save_sticker_error.is_some());
        assert!(!can_commit_save_sticker(&app));
        let mut err_shapes = run_modal_frames(&ctx, &mut app, &mut t, 5);
        let err_text = collect_text(&err_shapes);
        assert!(
            err_text.contains("maximum number of items allowed in a single sticker"),
            "got:\n{err_text}"
        );

        click_new_collection(&ctx, &mut app, &mut t, &err_shapes);
        err_shapes = run_modal_frames(&ctx, &mut app, &mut t, 5);
        let create_pos = find_text_center(&err_shapes, "Create collection")
            .expect("Create collection button on validation error");
        click_point(&ctx, &mut app, &mut t, create_pos);
        assert_eq!(app.view.active_modal, Some(ActiveModal::SaveSticker));
        assert_eq!(app.session.prefs.sticker_folders, vec!["Overflow OK"]);
        assert!(crate::motion::is_reject_shaking(
            &ctx,
            create_collection_cta_id()
        ));

        for _ in 0..16 {
            t += 0.04;
            let _ = run_modal_frame(&ctx, &mut app, t, Vec::new());
        }
        assert!(!crate::motion::is_reject_shaking(
            &ctx,
            create_collection_cta_id()
        ));
    }
}

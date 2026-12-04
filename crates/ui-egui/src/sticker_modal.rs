//! Centered Save as Sticker dialog for saving canvas selections into `My Stickers`.
//!
//! Uses the shared 3-part modal architecture in [`crate::modal`] and dispatches
//! mutations strictly through `papercraft-engine` (`element.save`).

use egui::emath::GuiRounding as _;
use egui::{CornerRadius, Margin, RichText, Stroke, Vec2};
use papercraft_doc::{
    MAX_ELEMENT_IMAGES, MAX_ELEMENT_NAME_LEN, MAX_ELEMENT_SHAPES, MAX_ELEMENT_STROKES,
    MAX_ELEMENT_TEXTS, MAX_SAVED_ELEMENTS,
};
use serde_json::json;

use crate::icons::Icon;
use crate::modal::{self, ActiveModal, secondary_action_button};
use crate::theme::Tokens;
use crate::{PaperCraftApp, SelectedObject};

/// Snapshots the active selection and opens the centered Save as Sticker dialog.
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

    app.view.element_name_draft.clear();
    app.view.save_sticker_focus_pending = true;
    app.view.save_sticker_targets = targets.clone();
    app.view.save_sticker_preview = preview;
    app.view.save_sticker_error =
        initial_validation_error(app, &targets, app.view.save_sticker_preview.is_some());
}

fn initial_validation_error(
    app: &PaperCraftApp,
    targets: &[SelectedObject],
    has_preview: bool,
) -> Option<String> {
    if app.session.prefs.saved_elements.len() >= MAX_SAVED_ELEMENTS {
        return Some(format!(
            "Your My Stickers library is full ({} of {} saved stickers). Delete an unused sticker before saving another.",
            app.session.prefs.saved_elements.len(),
            MAX_SAVED_ELEMENTS
        ));
    }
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
    !app.view.save_sticker_targets.is_empty()
        && app.view.save_sticker_preview.is_some()
        && app.session.prefs.saved_elements.len() < MAX_SAVED_ELEMENTS
}

fn commit_save_sticker(app: &mut PaperCraftApp) -> bool {
    if !can_commit_save_sticker(app) {
        if app.view.save_sticker_error.is_none() {
            app.view.save_sticker_error = initial_validation_error(
                app,
                &app.view.save_sticker_targets,
                app.view.save_sticker_preview.is_some(),
            );
        }
        return false;
    }
    let trimmed = app.view.element_name_draft.trim();
    let resolved_name = if trimmed.is_empty() {
        "Sticker".to_string()
    } else {
        trimmed.to_string()
    };
    let targets_json = crate::toolbar::selected_targets_json(&app.view.save_sticker_targets);
    let folder_path = crate::current_sticker_folder(app);
    match app.session.execute(
        "element.save",
        &json!({
            "name": resolved_name,
            "targets": targets_json,
            "folder_path": folder_path,
        }),
    ) {
        Ok(_) => {
            app.view.element_name_draft.clear();
            app.view.save_sticker_error = None;
            true
        }
        Err(err) => {
            app.view.save_sticker_error = Some(err.to_string());
            false
        }
    }
}

/// Renders the Save as Sticker modal body. Returns `true` when the modal should close.
pub(crate) fn render_body(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) -> bool {
    let theme = app.session.prefs.theme;
    let (auto_contrast, paper_color) = crate::effective_doc_ink_context(app);
    let inner_w = ui.available_width().max(200.0).floor_ui();

    egui::Frame::new()
        .fill(t.panel_bg)
        .stroke(Stroke::new(1.0, t.border))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(10))
        .show(ui, |ui| {
            let card_inner_w = (inner_w - 22.0).max(160.0).floor_ui();
            ui.set_width(card_inner_w);
            let preview_h = if crate::safe_viewport_rect(app, ui.ctx()).height() < 480.0 {
                60.0
            } else {
                112.0
            };
            let (preview_rect, _) =
                ui.allocate_exact_size(Vec2::new(card_inner_w, preview_h), egui::Sense::hover());
            let preview_bg = crate::motion::lerp_color(t.field_bg, t.canvas_bg, 0.35);
            ui.painter()
                .rect_filled(preview_rect, CornerRadius::same(7), preview_bg);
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
                    "No sticker preview available",
                    egui::FontId::proportional(11.5),
                    t.text_muted,
                );
            }
            ui.add_space(6.0);
            ui.add(
                egui::Label::new(
                    RichText::new(format!(
                        "Selection: {}",
                        format_selection_summary(&app.view.save_sticker_targets)
                    ))
                    .size(11.0)
                    .color(t.text_muted),
                )
                .wrap(),
            );
        });

    ui.add_space(10.0);
    ui.label(
        RichText::new("Sticker name")
            .size(13.0)
            .strong()
            .color(t.text),
    );
    ui.add(
        egui::Label::new(
            RichText::new("Used to find and identify this sticker in your My Stickers library.")
                .size(11.0)
                .color(t.text_muted),
        )
        .wrap(),
    );
    ui.add_space(4.0);

    let edit_id = ui.make_persistent_id("papercraft_save_sticker_name");
    let edit_resp = ui.add_sized(
        [inner_w, 32.0],
        egui::TextEdit::singleline(&mut app.view.element_name_draft)
            .id(edit_id)
            .hint_text("e.g. Arrow Callout, Diagram, Signature...")
            .char_limit(MAX_ELEMENT_NAME_LEN)
            .margin(Margin::symmetric(8, 2))
            .align(egui::Align2::LEFT_CENTER),
    );
    if app.view.save_sticker_focus_pending {
        edit_resp.request_focus();
        app.view.save_sticker_focus_pending = false;
    }
    crate::record_text_edit_snapshot(
        ui.ctx(),
        &edit_resp,
        &app.view.element_name_draft,
        false,
        false,
    );
    let enter_submit = edit_resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));

    if let Some(err) = app.view.save_sticker_error.as_deref() {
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

    if enter_submit {
        if commit_save_sticker(app) {
            crate::motion::clear_reject_shake(ui.ctx(), save_sticker_cta_id());
            return true;
        }
        crate::motion::trigger_reject_shake(ui.ctx(), save_sticker_cta_id());
    }
    false
}

fn save_sticker_cta_id() -> egui::Id {
    egui::Id::NULL.with("papercraft_save_sticker_cta")
}

/// Renders the Save as Sticker modal footer. Returns `true` when the modal should close.
pub(crate) fn render_footer(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) -> bool {
    let can_save = can_commit_save_sticker(app);
    let mut should_close = false;
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if crate::modal::step_action_button_rejectable(
                ui,
                crate::modal::StepButtonSpec {
                    label: "Save Sticker",
                    icon: Icon::Check,
                    icon_after: false,
                    primary: true,
                    enabled: can_save,
                    allow_reject_click: true,
                    explicit_id: Some(save_sticker_cta_id()),
                },
                t,
            )
            .clicked()
            {
                if commit_save_sticker(app) {
                    crate::motion::clear_reject_shake(ui.ctx(), save_sticker_cta_id());
                    should_close = true;
                } else {
                    crate::motion::trigger_reject_shake(ui.ctx(), save_sticker_cta_id());
                }
            }
            if secondary_action_button(ui, "Cancel", true, t).clicked() {
                crate::motion::clear_reject_shake(ui.ctx(), save_sticker_cta_id());
                should_close = true;
            }
        });
    });
    should_close
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use papercraft_doc::SavedElement;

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

    #[test]
    fn open_save_sticker_snapshots_selection_and_saves_custom_name_or_default() {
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
        assert!(app.view.save_sticker_preview.is_some());
        assert_eq!(app.view.save_sticker_targets.len(), 1);
        assert_eq!(app.view.save_sticker_error, None);

        let ctx = egui::Context::default();
        let mut t = 0.0;
        let mut shapes = Vec::new();
        for _ in 0..5 {
            t += 0.05;
            shapes = run_modal_frame(&ctx, &mut app, t, Vec::new());
        }
        let text = collect_text(&shapes);
        assert!(text.contains("Save as Sticker"), "got:\n{text}");
        assert!(text.contains("1 shape"), "got:\n{text}");

        app.view.element_name_draft = "My Box".to_string();
        let save_pos =
            find_text_center(&shapes, "Save Sticker").expect("Save Sticker button should render");
        for pressed in [true, false] {
            t += 0.05;
            run_modal_frame(
                &ctx,
                &mut app,
                t,
                vec![
                    egui::Event::PointerMoved(save_pos),
                    egui::Event::PointerButton {
                        pos: save_pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
        assert_eq!(app.view.active_modal, None);
        assert_eq!(app.session.prefs.saved_elements.len(), 1);
        assert_eq!(app.session.prefs.saved_elements[0].name, "My Box");

        // Blank name defaults cleanly to "Sticker" and Enter submits.
        open_save_sticker(&mut app);
        for _ in 0..6 {
            t += 0.05;
            run_modal_frame(&ctx, &mut app, t, Vec::new());
        }
        assert!(app.view.element_name_draft.is_empty());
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
        assert_eq!(app.session.prefs.saved_elements.len(), 2);
        assert_eq!(app.session.prefs.saved_elements[1].name, "Sticker");
    }

    #[test]
    fn cancel_does_not_save_and_limit_error_renders_cleanly() {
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
        let mut shapes = Vec::new();
        for _ in 0..5 {
            t += 0.05;
            shapes = run_modal_frame(&ctx, &mut app, t, Vec::new());
        }
        let cancel_pos = find_text_center(&shapes, "Cancel").expect("Cancel button should render");
        for pressed in [true, false] {
            t += 0.05;
            run_modal_frame(
                &ctx,
                &mut app,
                t,
                vec![
                    egui::Event::PointerMoved(cancel_pos),
                    egui::Event::PointerButton {
                        pos: cancel_pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
        assert_eq!(app.view.active_modal, None);
        assert!(app.session.prefs.saved_elements.is_empty());

        // Fill My Stickers to MAX_SAVED_ELEMENTS and open modal -> shows inline error & blocks save.
        for idx in 0..MAX_SAVED_ELEMENTS {
            app.session.prefs.saved_elements.push(SavedElement {
                id: format!("el_{idx}"),
                name: format!("Item {idx}"),
                ..SavedElement::default()
            });
        }
        open_save_sticker(&mut app);
        assert_eq!(app.view.active_modal, Some(ActiveModal::SaveSticker));
        assert!(app.view.save_sticker_error.is_some());
        assert!(!can_commit_save_sticker(&app));
        let mut err_shapes = Vec::new();
        for _ in 0..5 {
            t += 0.05;
            err_shapes = run_modal_frame(&ctx, &mut app, t, Vec::new());
        }
        let err_text = collect_text(&err_shapes);
        assert!(
            err_text.contains("My Stickers library is full"),
            "got:\n{err_text}"
        );

        let save_pos =
            find_text_center(&err_shapes, "Save Sticker").expect("Save Sticker button at limit");
        for pressed in [true, false] {
            t += 0.04;
            run_modal_frame(
                &ctx,
                &mut app,
                t,
                vec![
                    egui::Event::PointerMoved(save_pos),
                    egui::Event::PointerButton {
                        pos: save_pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
        assert_eq!(app.view.active_modal, Some(ActiveModal::SaveSticker));
        assert!(crate::motion::is_reject_shaking(
            &ctx,
            save_sticker_cta_id()
        ));

        for _ in 0..16 {
            t += 0.04;
            let _ = run_modal_frame(&ctx, &mut app, t, Vec::new());
        }
        assert!(!crate::motion::is_reject_shaking(
            &ctx,
            save_sticker_cta_id()
        ));
    }
}

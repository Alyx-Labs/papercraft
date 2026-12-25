//! Centered modal for customizing which editor tools and accessories stay visible on the
//! toolbar and which move into the overflow menu behind the right arrow button.

use egui::{Color32, Margin, RichText, Sense, Stroke, Vec2};
use papercraft_doc::{ToolbarTool, sanitize_hidden_toolbar_tools};
use serde_json::json;

use crate::icons::{
    Icon, SwitchLayout, SwitchOption, paint_icon, paint_icon_styled, segmented_switch,
};
use crate::modal::{primary_action_button, secondary_action_button};
use crate::squircle::SquircleFrame;
use crate::theme::Tokens;
use crate::{PaperCraftApp, ToolbarCustomizeTab};

const ROW_MIN_HEIGHT: f32 = 46.0;
const ACTION_DISC_RADIUS: f32 = 11.0;
const ACTION_HIT_SIZE: f32 = 28.0;
const TOOL_ICON_DIM: f32 = 20.0;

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
    }
}

/// Dispatches the normalized hidden tool list through the headless engine command registry.
pub(crate) fn set_hidden_tools(app: &mut PaperCraftApp, hidden: Vec<ToolbarTool>) {
    let clean = sanitize_hidden_toolbar_tools(&hidden);
    let _ = app
        .session
        .execute("theme.set", &json!({ "hidden_toolbar_tools": clean }));
}

/// Moves `tool` into the overflow menu if allowed by toolbar rules, or restores it to the bar.
pub(crate) fn toggle_tool_visibility(app: &mut PaperCraftApp, tool: ToolbarTool) {
    let mut hidden = app.session.prefs.hidden_toolbar_tools_clean();
    if let Some(idx) = hidden.iter().position(|&item| item == tool) {
        hidden.remove(idx);
        set_hidden_tools(app, hidden);
    } else if app.session.prefs.can_hide_toolbar_tool(tool) {
        hidden.push(tool);
        set_hidden_tools(app, hidden);
    }
}

/// Restores all tools and accessories to the main toolbar.
pub(crate) fn reset_hidden_tools(app: &mut PaperCraftApp) {
    set_hidden_tools(app, Vec::new());
}

fn tab_tools(tab: ToolbarCustomizeTab) -> &'static [ToolbarTool] {
    match tab {
        ToolbarCustomizeTab::Tools => ToolbarTool::PRIMARY_TOOLS,
        ToolbarCustomizeTab::Accessories => ToolbarTool::ACCESSORIES,
    }
}

#[derive(Clone, Copy)]
enum RowAction {
    Hide,
    Show,
    LockedSelect,
    LockedLastPen,
}

fn paint_row_action_button(
    ui: &mut egui::Ui,
    tool: ToolbarTool,
    action: RowAction,
    t: &Tokens,
) -> egui::Response {
    let sense = match action {
        RowAction::Hide | RowAction::Show => Sense::click(),
        RowAction::LockedSelect | RowAction::LockedLastPen => Sense::hover(),
    };
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(ACTION_HIT_SIZE), sense);
    let hovered = resp.hovered() && matches!(action, RowAction::Hide | RowAction::Show);
    let hover_t = crate::motion::hover_factor(
        ui.ctx(),
        ui.make_persistent_id((
            "toolbar_customize_action",
            tool,
            matches!(action, RowAction::Show),
        )),
        hovered,
    );
    let center = rect.center();
    let p = ui.painter();

    match action {
        RowAction::Hide => {
            let base = Color32::from_rgb(0xDC, 0x26, 0x26);
            let hover = Color32::from_rgb(0xB9, 0x1C, 0x1C);
            let fill = crate::motion::lerp_color(base, hover, hover_t);
            crate::toolbar::paint_aa_disc(p, center, ACTION_DISC_RADIUS, fill);
            let ir = egui::Rect::from_center_size(center, Vec2::splat(13.0));
            paint_icon(p, ir, Icon::Minus, Color32::WHITE);
            resp.on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(format!(
                    "Hide {} and move it to the overflow menu",
                    tool.label()
                ))
        }
        RowAction::Show => {
            let base = Color32::from_rgb(0x04, 0x78, 0x57);
            let hover = Color32::from_rgb(0x06, 0x5F, 0x46);
            let fill = crate::motion::lerp_color(base, hover, hover_t);
            crate::toolbar::paint_aa_disc(p, center, ACTION_DISC_RADIUS, fill);
            let ir = egui::Rect::from_center_size(center, Vec2::splat(13.0));
            paint_icon(p, ir, Icon::Plus, Color32::WHITE);
            resp.on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(format!("Show {} on the toolbar", tool.label()))
        }
        RowAction::LockedSelect | RowAction::LockedLastPen => {
            let fill = if t.is_dark { t.toolbar_bg } else { t.field_bg };
            crate::toolbar::paint_aa_disc(p, center, ACTION_DISC_RADIUS, fill);
            crate::toolbar::paint_aa_ring(p, center, ACTION_DISC_RADIUS, 1.0, t.border);
            let ir = egui::Rect::from_center_size(center, Vec2::splat(12.0));
            paint_icon(p, ir, Icon::Lock, t.icon_fg_muted);
            let tip = match action {
                RowAction::LockedSelect => "Select is always visible on the toolbar.",
                _ => "At least one pen type must stay visible in the toolbar.",
            };
            resp.on_hover_text(tip)
        }
    }
}

fn draw_section_label(ui: &mut egui::Ui, text: &str, t: &Tokens) {
    ui.label(RichText::new(text).size(11.0).strong().color(t.text_muted));
}

fn draw_tool_row(ui: &mut egui::Ui, tool: ToolbarTool, action: RowAction, t: &Tokens) -> bool {
    let mut toggled = false;

    ui.horizontal(|ui| {
        ui.set_min_height(ROW_MIN_HEIGHT);
        ui.spacing_mut().item_spacing.x = 10.0;
        let action_resp = paint_row_action_button(ui, tool, action, t);
        if action_resp.clicked() && matches!(action, RowAction::Hide | RowAction::Show) {
            toggled = true;
        }

        let (icon_rect, _) = ui.allocate_exact_size(Vec2::splat(TOOL_ICON_DIM), Sense::hover());
        paint_icon_styled(
            ui.painter(),
            icon_rect,
            tool_icon(tool),
            t.icon_fg,
            false,
            None,
        );

        ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
            ui.set_width(ui.available_width().max(40.0));
            ui.spacing_mut().item_spacing.y = 1.0;
            ui.add(
                egui::Label::new(
                    RichText::new(tool.label())
                        .size(13.0)
                        .strong()
                        .color(t.text),
                )
                .truncate(),
            );
            ui.add(
                egui::Label::new(
                    RichText::new(tool.description())
                        .size(11.0)
                        .color(t.text_muted),
                )
                .wrap(),
            );
        });
    });

    toggled
}

fn draw_tool_card(
    ui: &mut egui::Ui,
    tools: &[ToolbarTool],
    is_visible_section: bool,
    visible_pen_count: usize,
    t: &Tokens,
) -> Option<ToolbarTool> {
    let mut clicked = None;
    SquircleFrame::new()
        .fill(t.panel_bg)
        .stroke(Stroke::new(1.0, t.border))
        .corner_radius(14)
        .inner_margin(Margin::symmetric(12, 4))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 0.0;
            for (idx, &tool) in tools.iter().enumerate() {
                if idx > 0 {
                    let (sep_rect, _) = ui
                        .allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
                    ui.painter().hline(
                        sep_rect.x_range(),
                        sep_rect.center().y,
                        Stroke::new(1.0, t.border.gamma_multiply(0.6)),
                    );
                }
                let action = if !is_visible_section {
                    RowAction::Show
                } else if tool.is_locked() {
                    RowAction::LockedSelect
                } else if tool.is_pen() && visible_pen_count <= 1 {
                    RowAction::LockedLastPen
                } else {
                    RowAction::Hide
                };
                if draw_tool_row(ui, tool, action, t) {
                    clicked = Some(tool);
                }
            }
        });
    clicked
}

pub(crate) fn render_body(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) -> bool {
    let tab = app.view.toolbar_customize_tab;
    let active_idx = match tab {
        ToolbarCustomizeTab::Tools => 0,
        ToolbarCustomizeTab::Accessories => 1,
    };
    let hidden = app.session.prefs.hidden_toolbar_tools_clean();
    let hidden_tools_count = ToolbarTool::PRIMARY_TOOLS
        .iter()
        .filter(|tool| hidden.contains(tool))
        .count();
    let hidden_acc_count = ToolbarTool::ACCESSORIES
        .iter()
        .filter(|tool| hidden.contains(tool))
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
    let options = [
        SwitchOption::new(
            Some(Icon::Edit),
            Some(&tools_tab_label),
            "Show or hide the selector, pen types, eraser, laser pointer, text box, and shapes",
            true,
        ),
        SwitchOption::new(
            Some(Icon::Ruler),
            Some(&acc_tab_label),
            "Show or hide sticky notes, insert space, the ruler, image insertion, and stickers & elements",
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
        app.view.toolbar_customize_tab = if idx == 0 {
            ToolbarCustomizeTab::Tools
        } else {
            ToolbarCustomizeTab::Accessories
        };
    }

    ui.add_space(10.0);

    let items = tab_tools(app.view.toolbar_customize_tab);
    let visible: Vec<ToolbarTool> = items
        .iter()
        .copied()
        .filter(|tool| tool.is_locked() || !hidden.contains(tool))
        .collect();
    let hidden_in_tab: Vec<ToolbarTool> = items
        .iter()
        .copied()
        .filter(|tool| !tool.is_locked() && hidden.contains(tool))
        .collect();
    let visible_pen_count = ToolbarTool::PENS
        .iter()
        .filter(|pen| !hidden.contains(pen))
        .count();

    draw_section_label(ui, &format!("VISIBLE IN TOOLBAR ({})", visible.len()), t);
    ui.add_space(4.0);
    let mut toggle_target = draw_tool_card(ui, &visible, true, visible_pen_count, t);

    ui.add_space(12.0);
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
    } else if let Some(tool) = draw_tool_card(ui, &hidden_in_tab, false, visible_pen_count, t) {
        toggle_target = Some(tool);
    }

    if let Some(tool) = toggle_target {
        toggle_tool_visibility(app, tool);
    }

    ui.add_space(8.0);
    let note = match app.view.toolbar_customize_tab {
        ToolbarCustomizeTab::Tools => {
            "Select is always visible, and at least one pen type must stay visible in the toolbar. Hidden items move to the overflow menu behind the right arrow."
        }
        ToolbarCustomizeTab::Accessories => {
            "Hidden accessories move to the overflow menu behind the arrow on the right of the toolbar so you can still access them anytime."
        }
    };
    ui.add(egui::Label::new(RichText::new(note).size(11.0).color(t.text_muted)).wrap());

    false
}

pub(crate) fn render_footer(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) -> bool {
    let mut should_close = false;
    let has_hidden = !app.session.prefs.hidden_toolbar_tools_clean().is_empty();
    ui.horizontal(|ui| {
        if secondary_action_button(ui, "Reset to Default", has_hidden, t)
            .on_hover_text("Restore every tool and accessory to the main toolbar")
            .clicked()
        {
            reset_hidden_tools(app);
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
}

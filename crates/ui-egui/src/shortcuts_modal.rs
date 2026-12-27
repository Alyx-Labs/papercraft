//! Single-page Keyboard Shortcuts modal.

use egui::{CornerRadius, FontId, Rect, RichText, Sense, Stroke, StrokeKind, Vec2, pos2};
use papercraft_doc::{ToolbarTool, UserStudioConfig};
use papercraft_engine::ToolKind;

use crate::icons::{Icon, paint_icon};
use crate::modal::secondary_action_button;
use crate::theme::Tokens;
use crate::{AppScreen, PaperCraftApp};

const ROW_HEIGHT: f32 = 25.0;
const ROW_GAP: f32 = 3.0;
const KEYCAP_HEIGHT: f32 = 20.0;
const KEYCAP_MIN_WIDTH: f32 = 20.0;
const KEYCAP_PAD_X: f32 = 5.5;
const KEYCAP_GAP: f32 = 4.0;

#[cfg(target_os = "macos")]
const CMD_KEY: &str = "Cmd";
#[cfg(not(target_os = "macos"))]
const CMD_KEY: &str = "Ctrl";

#[derive(Clone, Copy)]
struct ShortcutEntry {
    icon: Icon,
    label: &'static str,
    keys: &'static [&'static str],
    tool: Option<ToolbarTool>,
}

fn tool_shortcuts(prefs: &UserStudioConfig) -> Vec<ShortcutEntry> {
    let number_tools = crate::toolbar::visible_primary_number_tools(prefs);
    let mut entries = Vec::with_capacity(number_tools.len() + 2);
    entries.push(ShortcutEntry {
        icon: Icon::Select,
        label: "Select",
        keys: &["V"],
        tool: Some(ToolbarTool::Select),
    });
    for (idx, tool) in number_tools.into_iter().enumerate() {
        if let Some((_, key_label)) = crate::toolbar::NUMBER_TOOL_KEYS.get(idx) {
            entries.push(ShortcutEntry {
                icon: crate::toolbar_customize_modal::tool_icon(tool),
                label: tool.label(),
                keys: std::slice::from_ref(key_label),
                tool: Some(tool),
            });
        }
    }
    entries.push(ShortcutEntry {
        icon: Icon::LineShape,
        label: "Nib Size",
        keys: &["[", "]"],
        tool: None,
    });
    entries
}

const EDITING_SHORTCUTS: &[ShortcutEntry] = &[
    ShortcutEntry {
        icon: Icon::Undo,
        label: "Undo",
        keys: &[CMD_KEY, "Z"],
        tool: None,
    },
    ShortcutEntry {
        icon: Icon::Redo,
        label: "Redo",
        keys: &[CMD_KEY, "Y"],
        tool: None,
    },
    ShortcutEntry {
        icon: Icon::Undo,
        label: "Touch Undo",
        keys: &["2-Finger Tap"],
        tool: None,
    },
    ShortcutEntry {
        icon: Icon::Redo,
        label: "Touch Redo",
        keys: &["3-Finger Tap"],
        tool: None,
    },
    ShortcutEntry {
        icon: Icon::Duplicate,
        label: "Copy",
        keys: &[CMD_KEY, "C"],
        tool: None,
    },
    ShortcutEntry {
        icon: Icon::StrokeEraser,
        label: "Cut",
        keys: &[CMD_KEY, "X"],
        tool: None,
    },
    ShortcutEntry {
        icon: Icon::Paste,
        label: "Paste",
        keys: &[CMD_KEY, "V"],
        tool: None,
    },
    ShortcutEntry {
        icon: Icon::Duplicate,
        label: "Duplicate",
        keys: &[CMD_KEY, "D"],
        tool: None,
    },
    ShortcutEntry {
        icon: Icon::Group,
        label: "Group Objects",
        keys: &[CMD_KEY, "G"],
        tool: None,
    },
    ShortcutEntry {
        icon: Icon::Ungroup,
        label: "Ungroup Objects",
        keys: &[CMD_KEY, "Shift+G"],
        tool: None,
    },
    ShortcutEntry {
        icon: Icon::Trash,
        label: "Delete Selection",
        keys: &["Del"],
        tool: None,
    },
    ShortcutEntry {
        icon: Icon::Bold,
        label: "Bold / Italic / Underline",
        keys: &[CMD_KEY, "B / I / U"],
        tool: None,
    },
    ShortcutEntry {
        icon: Icon::LineShape,
        label: "Straight Line",
        keys: &["Shift", "Drag"],
        tool: None,
    },
    ShortcutEntry {
        icon: Icon::ShapeTool,
        label: "Snap Shape",
        keys: &["Draw & Hold"],
        tool: None,
    },
    ShortcutEntry {
        icon: Icon::Eraser,
        label: "Scribble Erase",
        keys: &["Scribble"],
        tool: None,
    },
    ShortcutEntry {
        icon: Icon::GridView,
        label: "Bypass Snap",
        keys: &["Alt", "Drag"],
        tool: None,
    },
];

const NAVIGATION_SHORTCUTS: &[ShortcutEntry] = &[
    ShortcutEntry {
        icon: Icon::GripHorizontal,
        label: "Pan Canvas",
        keys: &["Space", "Drag"],
        tool: None,
    },
    ShortcutEntry {
        icon: Icon::ZoomIn,
        label: "Zoom Canvas",
        keys: &["Ctrl", "Wheel"],
        tool: None,
    },
    ShortcutEntry {
        icon: Icon::PrevPage,
        label: "Previous / Next Page",
        keys: &["PgUp", "PgDn"],
        tool: None,
    },
    ShortcutEntry {
        icon: Icon::Paper,
        label: "Pages Sidebar",
        keys: &["P"],
        tool: None,
    },
    ShortcutEntry {
        icon: Icon::Settings,
        label: "Settings Drawer",
        keys: &["S"],
        tool: None,
    },
    ShortcutEntry {
        icon: Icon::Home,
        label: "Notebooks Library",
        keys: &["H"],
        tool: None,
    },
    ShortcutEntry {
        icon: Icon::PrevPage,
        label: "Navigate Back",
        #[cfg(target_os = "macos")]
        keys: &["Cmd", "["],
        #[cfg(not(target_os = "macos"))]
        keys: &["Alt", "Left"],
        tool: None,
    },
    ShortcutEntry {
        icon: Icon::Plus,
        label: "New Notebook",
        keys: &[CMD_KEY, "N"],
        tool: None,
    },
    ShortcutEntry {
        icon: Icon::FolderOpen,
        label: "Open Notebook",
        keys: &[CMD_KEY, "O"],
        tool: None,
    },
    ShortcutEntry {
        icon: Icon::Print,
        label: "Print Notebook",
        keys: &[CMD_KEY, "P"],
        tool: None,
    },
    ShortcutEntry {
        icon: Icon::Close,
        label: "Close Tab",
        keys: &[CMD_KEY, "W"],
        tool: None,
    },
    ShortcutEntry {
        icon: Icon::FitPage,
        label: "Interface Scale",
        keys: &[CMD_KEY, "+ / - / 0"],
        tool: None,
    },
    ShortcutEntry {
        icon: Icon::Fullscreen,
        label: "Toggle Fullscreen",
        keys: &["F11"],
        tool: None,
    },
    ShortcutEntry {
        icon: Icon::Help,
        label: "Keyboard Shortcuts",
        keys: &["?"],
        tool: None,
    },
    ShortcutEntry {
        icon: Icon::Close,
        label: "Close / Exit Mode",
        keys: &["Esc"],
        tool: None,
    },
];

/// Renders the single-page Keyboard Shortcuts modal body. Returns `true` when the modal should close.
pub(crate) fn render_body(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) -> bool {
    let tool_entries = tool_shortcuts(&app.session.prefs);
    let active_tool = active_editor_tool(app);
    let avail_w = ui.available_width().max(160.0);

    if avail_w >= 680.0 {
        let gap = 22.0;
        let col_w = ((avail_w - gap * 2.0) / 3.0).max(160.0);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(gap, 0.0);
            draw_section_column(ui, "TOOLS", &tool_entries, col_w, active_tool, t);
            draw_section_column(ui, "EDITING", EDITING_SHORTCUTS, col_w, active_tool, t);
            draw_section_column(
                ui,
                "NAVIGATION",
                NAVIGATION_SHORTCUTS,
                col_w,
                active_tool,
                t,
            );
        });
    } else if avail_w >= 480.0 {
        let gap = 18.0;
        let col_w = ((avail_w - gap) * 0.5).max(160.0);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(gap, 0.0);
            draw_section_column(ui, "TOOLS", &tool_entries, col_w, active_tool, t);
            draw_section_column(ui, "EDITING", EDITING_SHORTCUTS, col_w, active_tool, t);
        });
        ui.add_space(12.0);
        draw_two_column_section(
            ui,
            "NAVIGATION",
            NAVIGATION_SHORTCUTS,
            col_w,
            gap,
            active_tool,
            t,
        );
    } else {
        draw_section_column(ui, "TOOLS", &tool_entries, avail_w, active_tool, t);
        ui.add_space(12.0);
        draw_section_column(ui, "EDITING", EDITING_SHORTCUTS, avail_w, active_tool, t);
        ui.add_space(12.0);
        draw_section_column(
            ui,
            "NAVIGATION",
            NAVIGATION_SHORTCUTS,
            avail_w,
            active_tool,
            t,
        );
    }

    false
}

/// Renders the Keyboard Shortcuts modal footer (`Close`). Returns `true` when closed.
pub(crate) fn render_footer(_app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) -> bool {
    let mut should_close = false;
    let avail_w = ui.available_width();
    ui.horizontal(|ui| {
        if avail_w >= 280.0 {
            ui.label(
                RichText::new("Press ? anytime to toggle shortcuts")
                    .size(11.0)
                    .color(t.text_muted),
            );
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if secondary_action_button(ui, "Close", true, t).clicked() {
                should_close = true;
            }
        });
    });
    should_close
}

fn active_editor_tool(app: &PaperCraftApp) -> Option<ToolbarTool> {
    if app.view.screen != AppScreen::Editor {
        return None;
    }
    if app.session.is_read_only() {
        return (app.session.active_tool == ToolKind::LaserPointer)
            .then_some(ToolbarTool::LaserPointer);
    }
    crate::toolbar::visible_primary_tools(&app.session.prefs)
        .into_iter()
        .find(|&tool| crate::toolbar::is_toolbar_tool_active(app, tool))
}

fn draw_section_column(
    ui: &mut egui::Ui,
    heading: &str,
    entries: &[ShortcutEntry],
    col_w: f32,
    active_tool: Option<ToolbarTool>,
    t: &Tokens,
) {
    ui.allocate_ui_with_layout(
        Vec2::new(col_w, 0.0),
        egui::Layout::top_down(egui::Align::Min),
        |ui| {
            ui.set_min_width(col_w);
            ui.set_max_width(col_w);
            ui.spacing_mut().item_spacing = Vec2::new(0.0, ROW_GAP);
            draw_section_heading(ui, heading, t);
            ui.add_space(3.0);
            for entry in entries {
                let highlighted = active_tool.is_some() && entry.tool == active_tool;
                draw_shortcut_row(ui, entry, col_w, highlighted, t);
            }
        },
    );
}

fn draw_two_column_section(
    ui: &mut egui::Ui,
    heading: &str,
    entries: &[ShortcutEntry],
    col_w: f32,
    gap: f32,
    active_tool: Option<ToolbarTool>,
    t: &Tokens,
) {
    draw_section_heading(ui, heading, t);
    ui.add_space(5.0);
    let split = entries.len().div_ceil(2);
    let (left, right) = entries.split_at(split);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(gap, 0.0);
        draw_entry_stack(ui, left, col_w, active_tool, t);
        draw_entry_stack(ui, right, col_w, active_tool, t);
    });
}

fn draw_entry_stack(
    ui: &mut egui::Ui,
    entries: &[ShortcutEntry],
    col_w: f32,
    active_tool: Option<ToolbarTool>,
    t: &Tokens,
) {
    ui.allocate_ui_with_layout(
        Vec2::new(col_w, 0.0),
        egui::Layout::top_down(egui::Align::Min),
        |ui| {
            ui.set_min_width(col_w);
            ui.set_max_width(col_w);
            ui.spacing_mut().item_spacing = Vec2::new(0.0, ROW_GAP);
            for entry in entries {
                let highlighted = active_tool.is_some() && entry.tool == active_tool;
                draw_shortcut_row(ui, entry, col_w, highlighted, t);
            }
        },
    );
}

fn draw_section_heading(ui: &mut egui::Ui, heading: &str, t: &Tokens) {
    ui.label(RichText::new(heading).size(11.5).color(t.text_muted));
}

fn draw_shortcut_row(
    ui: &mut egui::Ui,
    entry: &ShortcutEntry,
    col_w: f32,
    highlighted: bool,
    t: &Tokens,
) {
    let (row_rect, _) = ui.allocate_exact_size(Vec2::new(col_w, ROW_HEIGHT), Sense::hover());
    if !ui.is_rect_visible(row_rect) {
        return;
    }

    let font = FontId::proportional(11.0);
    let key_fg = if highlighted { t.on_accent } else { t.text };
    let key_galleys: Vec<(std::sync::Arc<egui::Galley>, f32)> = entry
        .keys
        .iter()
        .map(|k| {
            let galley = ui
                .painter()
                .layout_no_wrap((*k).to_string(), font.clone(), key_fg);
            let width = (galley.size().x + KEYCAP_PAD_X * 2.0).max(KEYCAP_MIN_WIDTH);
            (galley, width)
        })
        .collect();

    let keys_total_w = key_galleys.iter().map(|(_, w)| *w).sum::<f32>()
        + key_galleys.len().saturating_sub(1) as f32 * KEYCAP_GAP;

    let icon_dim = 14.5_f32;
    let icon_rect = Rect::from_center_size(
        pos2(row_rect.left() + icon_dim * 0.5, row_rect.center().y),
        Vec2::splat(icon_dim),
    );
    let icon_color = if highlighted {
        t.accent_icon_fg()
    } else {
        t.icon_fg_muted
    };
    paint_icon(ui.painter(), icon_rect, entry.icon, icon_color);

    let label_left = icon_rect.right() + 7.5;
    let label_right = (row_rect.right() - keys_total_w - 8.0).max(label_left + 16.0);
    let label_rect = Rect::from_min_max(
        pos2(label_left, row_rect.top()),
        pos2(label_right, row_rect.bottom()),
    );
    let label_color = if highlighted { t.accent } else { t.text };
    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(label_rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
        |ui| {
            ui.add(
                egui::Label::new(RichText::new(entry.label).size(12.0).color(label_color))
                    .truncate(),
            );
        },
    );

    let p = ui.painter();
    let cap_fill = if highlighted { t.accent } else { t.toolbar_bg };
    let cap_stroke = Stroke::new(1.0, if highlighted { t.accent } else { t.border });
    let mut cursor_right = row_rect.right();
    for (galley, cap_w) in key_galleys.into_iter().rev() {
        let cap_left = cursor_right - cap_w;
        let cap_rect = Rect::from_center_size(
            pos2((cap_left + cursor_right) * 0.5, row_rect.center().y),
            Vec2::new(cap_w, KEYCAP_HEIGHT),
        );
        p.rect_filled(cap_rect, CornerRadius::same(4), cap_fill);
        p.rect_stroke(
            cap_rect,
            CornerRadius::same(4),
            cap_stroke,
            StrokeKind::Inside,
        );
        let text_pos = pos2(
            cap_rect.center().x - galley.size().x * 0.5,
            cap_rect.center().y - galley.size().y * 0.5,
        );
        p.galley(text_pos, galley, key_fg);
        cursor_right = cap_left - KEYCAP_GAP;
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::modal::{self, ActiveModal};
    use crate::{AppScreen, motion};
    use egui::{Pos2, RawInput, Shape};

    fn collect_texts(shapes: &[egui::epaint::ClippedShape]) -> Vec<String> {
        fn visit(shape: &Shape, texts: &mut Vec<String>) {
            match shape {
                Shape::Text(text) => {
                    texts.push(text.galley.text().to_string());
                }
                Shape::Vec(items) => {
                    for item in items {
                        visit(item, texts);
                    }
                }
                _ => {}
            }
        }
        let mut texts = Vec::new();
        for clipped in shapes {
            visit(&clipped.shape, &mut texts);
        }
        texts
    }

    fn run_app_step(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        viewport: Vec2,
        time: f64,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
            time: Some(time),
            predicted_dt: 0.016,
            events,
            ..Default::default()
        };
        ctx.run_ui(raw, |ui| app.show_ui(ui))
    }

    fn trigger_button_center(workspace_rect: Rect) -> Pos2 {
        pos2(
            workspace_rect.right()
                - crate::bottom_hud::HUD_MARGIN_X
                - crate::bottom_hud::HELP_PILL_SIZE_DESKTOP * 0.5,
            workspace_rect.bottom()
                - crate::bottom_hud::HUD_MARGIN_BOTTOM
                - crate::bottom_hud::HELP_PILL_SIZE_DESKTOP * 0.5,
        )
    }

    #[test]
    fn bottom_right_button_only_visible_on_home_while_shortcut_works_everywhere() {
        // On Home, clicking the minimalist bottom-right '?' button opens the shortcuts modal.
        {
            let ctx = egui::Context::default();
            let mut app = PaperCraftApp::default();
            app.view.screen = AppScreen::Home;
            app.view.motion.screen = motion::ScreenTransition::new(AppScreen::Home);
            let viewport = egui::vec2(1280.0, 800.0);

            for frame in 0..2 {
                let out = run_app_step(
                    &ctx,
                    &mut app,
                    viewport,
                    0.02 + frame as f64 * 0.016,
                    Vec::new(),
                );
                out.drop_without_applying_deltas();
            }
            let ws_rect = app.view.last_home_rect.expect("home rect");
            let btn_pos = trigger_button_center(ws_rect);

            let out_down = run_app_step(
                &ctx,
                &mut app,
                viewport,
                0.06,
                vec![
                    egui::Event::PointerMoved(btn_pos),
                    egui::Event::PointerButton {
                        pos: btn_pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
            out_down.drop_without_applying_deltas();

            let out_up = run_app_step(
                &ctx,
                &mut app,
                viewport,
                0.08,
                vec![egui::Event::PointerButton {
                    pos: btn_pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
            out_up.drop_without_applying_deltas();

            assert_eq!(
                app.view.active_modal,
                Some(ActiveModal::KeyboardShortcuts),
                "expected clicking bottom-right button on Home to open shortcuts modal"
            );

            // Settle modal reveal and check single-page sections and keycaps without tabs.
            let mut last_texts = Vec::new();
            for step in 0..10 {
                let out = run_app_step(
                    &ctx,
                    &mut app,
                    viewport,
                    0.08 + step as f64 * 0.03,
                    Vec::new(),
                );
                last_texts = collect_texts(&out.shapes);
                out.drop_without_applying_deltas();
            }
            assert!(last_texts.iter().any(|t| t == "Keyboard Shortcuts"));
            assert!(last_texts.iter().any(|t| t == "TOOLS"));
            assert!(last_texts.iter().any(|t| t == "EDITING"));
            assert!(last_texts.iter().any(|t| t == "NAVIGATION"));
            for entry in tool_shortcuts(&app.session.prefs)
                .iter()
                .chain(EDITING_SHORTCUTS.iter())
                .chain(NAVIGATION_SHORTCUTS.iter())
            {
                assert!(
                    last_texts.iter().any(|t| t == entry.label),
                    "expected untruncated label '{}' in shortcuts modal: {last_texts:?}",
                    entry.label
                );
            }
            assert!(last_texts.iter().any(|t| t == "V"));
            assert!(last_texts.iter().any(|t| t == "Close"));
            assert!(!last_texts.iter().any(|t| t == "Essential"));
            assert!(!last_texts.iter().any(|t| t == "Details & Cover"));

            let out_esc = run_app_step(
                &ctx,
                &mut app,
                viewport,
                0.50,
                vec![egui::Event::Key {
                    key: egui::Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
            out_esc.drop_without_applying_deltas();
            assert_eq!(app.view.active_modal, None);
        }

        // On Editor, the '?' button is hidden, while pressing '?' still toggles the modal.
        {
            let ctx = egui::Context::default();
            let mut app = PaperCraftApp::default();
            app.view.screen = AppScreen::Editor;
            app.view.motion.screen = motion::ScreenTransition::new(AppScreen::Editor);
            let viewport = egui::vec2(1280.0, 800.0);

            for frame in 0..2 {
                let out = run_app_step(
                    &ctx,
                    &mut app,
                    viewport,
                    0.02 + frame as f64 * 0.016,
                    Vec::new(),
                );
                out.drop_without_applying_deltas();
            }
            let canvas = app.view.last_canvas_rect.expect("editor canvas rect");
            let hud = app.view.last_bottom_hud_rect.expect("editor bottom hud");
            let btn_pos = trigger_button_center(canvas);
            let out_down = run_app_step(
                &ctx,
                &mut app,
                viewport,
                0.06,
                vec![
                    egui::Event::PointerMoved(btn_pos),
                    egui::Event::PointerButton {
                        pos: btn_pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
            out_down.drop_without_applying_deltas();
            let out_up = run_app_step(
                &ctx,
                &mut app,
                viewport,
                0.08,
                vec![egui::Event::PointerButton {
                    pos: btn_pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
            out_up.drop_without_applying_deltas();
            assert_eq!(
                app.view.active_modal, None,
                "Editor bottom-right HUD ({hud:?}) must not include the '?' button"
            );

            // Pressing '?' still opens and closes the modal on Editor.
            let out_open = run_app_step(
                &ctx,
                &mut app,
                viewport,
                0.10,
                vec![egui::Event::Text("?".to_string())],
            );
            out_open.drop_without_applying_deltas();
            assert_eq!(app.view.active_modal, Some(ActiveModal::KeyboardShortcuts));

            let out_close = run_app_step(
                &ctx,
                &mut app,
                viewport,
                0.12,
                vec![egui::Event::Text("?".to_string())],
            );
            out_close.drop_without_applying_deltas();
            assert_eq!(app.view.active_modal, None);
        }
    }

    #[test]
    fn question_mark_shortcut_toggles_modal_and_trigger_respects_open_settings_drawer() {
        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();
        app.view.screen = AppScreen::Home;
        app.view.motion.screen = motion::ScreenTransition::new(AppScreen::Home);
        app.view.inspector_open = true;
        let viewport = egui::vec2(1280.0, 800.0);

        let out_init = run_app_step(&ctx, &mut app, viewport, 0.02, Vec::new());
        out_init.drop_without_applying_deltas();
        let home_rect = app.view.last_home_rect.expect("home rect");
        assert!(
            home_rect.right() < 1280.0 - 300.0,
            "workspace rect should shrink left of open Settings drawer: {home_rect:?}"
        );

        // Pressing '?' opens the Keyboard Shortcuts modal.
        let out_open = run_app_step(
            &ctx,
            &mut app,
            viewport,
            0.04,
            vec![egui::Event::Text("?".to_string())],
        );
        out_open.drop_without_applying_deltas();
        assert_eq!(app.view.active_modal, Some(ActiveModal::KeyboardShortcuts));

        // Pressing '?' again closes it.
        let out_close = run_app_step(
            &ctx,
            &mut app,
            viewport,
            0.06,
            vec![egui::Event::Text("?".to_string())],
        );
        out_close.drop_without_applying_deltas();
        assert_eq!(app.view.active_modal, None);

        // Compact viewport + Dark theme renders cleanly without panicking or clipping.
        let _ = app
            .session
            .execute("theme.set", &serde_json::json!({ "theme": "dark" }));
        modal::open(&mut app, ActiveModal::KeyboardShortcuts);
        for narrow_w in [540.0, 360.0] {
            let compact = egui::vec2(narrow_w, 420.0);
            for i in 0..4 {
                let out = run_app_step(&ctx, &mut app, compact, 0.1 + i as f64 * 0.03, Vec::new());
                let texts = collect_texts(&out.shapes);
                assert!(texts.iter().any(|t| t == "Keyboard Shortcuts"));
                out.drop_without_applying_deltas();
            }
        }
    }

    #[test]
    fn shortcuts_modal_updates_tool_rows_and_keycaps_for_custom_toolbar() {
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.screen = AppScreen::Editor;
        app.view.motion.screen = motion::ScreenTransition::new(AppScreen::Editor);
        app.session
            .execute(
                "theme.set",
                &serde_json::json!({
                    "hidden_toolbar_tools": ["FountainPen", "BrushPen", "Pencil", "Highlighter", "LaserPointer"],
                    "toolbar_tool_order": ["Select", "Eraser", "BallPen", "Text", "Shapes"],
                }),
            )
            .expect("customize toolbar");

        let entries = tool_shortcuts(&app.session.prefs);
        let summary: Vec<(&str, &[&str])> = entries.iter().map(|e| (e.label, e.keys)).collect();
        assert_eq!(
            summary,
            vec![
                ("Select", &["V"][..]),
                ("Eraser", &["1"][..]),
                ("Ball Pen", &["2"][..]),
                ("Text Box", &["3"][..]),
                ("Shapes", &["4"][..]),
                ("Nib Size", &["[", "]"][..]),
            ]
        );

        app.view.text_insert_mode = true;
        assert_eq!(active_editor_tool(&app), Some(ToolbarTool::Text));
        app.view.text_insert_mode = false;
        app.view.shape_insert_mode = true;
        assert_eq!(active_editor_tool(&app), Some(ToolbarTool::Shapes));

        let ctx = egui::Context::default();
        modal::open(&mut app, ActiveModal::KeyboardShortcuts);
        let mut texts = Vec::new();
        for i in 0..8 {
            let out = run_app_step(
                &ctx,
                &mut app,
                egui::vec2(1280.0, 800.0),
                0.02 + i as f64 * 0.03,
                Vec::new(),
            );
            texts = collect_texts(&out.shapes);
            out.drop_without_applying_deltas();
        }
        assert!(texts.iter().any(|t| t == "Eraser"));
        assert!(texts.iter().any(|t| t == "Ball Pen"));
        assert!(texts.iter().any(|t| t == "Text Box"));
        assert!(texts.iter().any(|t| t == "Shapes"));
        assert!(!texts.iter().any(|t| t == "Fountain Pen"));
        assert!(!texts.iter().any(|t| t == "Brush Pen"));
        assert!(!texts.iter().any(|t| t == "Laser Pointer"));
    }
}

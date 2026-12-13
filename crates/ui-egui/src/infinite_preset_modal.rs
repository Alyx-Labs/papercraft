//! Centered modal dialog for creating and editing custom Infinite theme presets.
//!
//! Keeps the Appearance sidebar uncluttered while giving users a focused, three-tab workspace
//! (`UI Color`, `Icon Color`, and `Canvas`) to configure a preset's name, Light/Dark base mode,
//! UI color, surface tint intensity, direct icon color, canvas backdrop color outside the page
//! sheet, and Auto-contrast toggle with instant live preview and clean cancel rollback.

use egui::{
    Color32, CornerRadius, FontId, Frame, Margin, Mesh, Rect, RichText, Sense, Stroke, StrokeKind,
    Vec2, pos2,
};
use papercraft_color::Color;
use papercraft_doc::{
    InfiniteThemeConfig, InfiniteThemePreset, MAX_INFINITE_PRESET_NAME_LEN, UiTheme,
};
use serde_json::json;

use crate::PaperCraftApp;
use crate::color_picker::{paint_hue_bar_picker, paint_sv_square_picker};
use crate::icons::{
    Icon, SwitchLayout, SwitchOption, paint_icon, paint_icon_with_active, segmented_switch,
};
use crate::modal::{primary_action_button, secondary_action_button};
use crate::theme::{Tokens, to_color32};

const UI_STARTER_COLORS: &[(&str, &str)] = &[
    ("Ocean Teal", "#245F7C"),
    ("Cobalt Blue", "#2563EB"),
    ("Indigo", "#6366F1"),
    ("Orchid Plum", "#9333EA"),
    ("Crimson Rose", "#E11D48"),
    ("Terracotta", "#D97706"),
    ("Emerald", "#059669"),
    ("Slate Graphite", "#475569"),
];

const ICON_STARTER_COLORS: &[(&str, &str)] = &[
    ("White", "#FFFFFF"),
    ("Dark Ink", "#1B2028"),
    ("Slate", "#64748B"),
    ("Sky", "#38BDF8"),
    ("Emerald", "#34D399"),
    ("Amber", "#F59E0B"),
    ("Rose", "#FB7185"),
    ("Violet", "#A78BFA"),
];

const CANVAS_STARTER_COLORS: &[(&str, &str)] = &[
    ("Light Desk", "#ECEFF3"),
    ("Warm Stone", "#E8E4DC"),
    ("Cool Mist", "#DCE4EE"),
    ("Charcoal", "#191B20"),
    ("Midnight", "#0F172A"),
    ("Deep Slate", "#1E293B"),
    ("Warm Espresso", "#231F1D"),
    ("Deep Forest", "#14221C"),
];

const WHITE_ICON_COLOR: Color = Color::WHITE;
const DARK_ICON_COLOR: Color = Color::new(27.0 / 255.0, 32.0 / 255.0, 40.0 / 255.0, 1.0);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum PresetEditorTab {
    #[default]
    Ui,
    Icon,
    Canvas,
}

#[derive(Clone, Debug)]
pub struct InfinitePresetEditorDraft {
    pub(crate) editing_id: Option<String>,
    pub(crate) active_tab: PresetEditorTab,
    pub(crate) name: String,
    pub(crate) focus_name_pending: bool,
    pub(crate) base_theme: UiTheme,
    pub(crate) hsv: [f32; 3],
    pub(crate) hex_draft: String,
    pub(crate) synced_rgb: [u8; 3],
    pub(crate) tint_intensity: f32,
    pub(crate) auto_contrast: bool,
    pub(crate) icon_color_touched: bool,
    pub(crate) icon_hsv: [f32; 3],
    pub(crate) icon_hex_draft: String,
    pub(crate) icon_synced_rgb: [u8; 3],
    pub(crate) canvas_color_custom: bool,
    pub(crate) canvas_hsv: [f32; 3],
    pub(crate) canvas_hex_draft: String,
    pub(crate) canvas_synced_rgb: [u8; 3],
    pub(crate) error_message: Option<String>,
    pub(crate) restore_snapshot: Option<(UiTheme, InfiniteThemeConfig)>,
}

impl Default for InfinitePresetEditorDraft {
    fn default() -> Self {
        let seed = Color::from_rgba8(0x7C, 0x3A, 0xED, 0xFF);
        let [r, g, b, _] = seed.to_rgba8();
        let icon_seed = WHITE_ICON_COLOR;
        let [ir, ig, ib, _] = icon_seed.to_rgba8();
        let canvas_seed = Color::from_rgba8(0x19, 0x1B, 0x20, 0xFF);
        let [cr, cg, cb, _] = canvas_seed.to_rgba8();
        Self {
            editing_id: None,
            active_tab: PresetEditorTab::Ui,
            name: String::new(),
            focus_name_pending: false,
            base_theme: UiTheme::Dark,
            hsv: seed.to_hsv(),
            hex_draft: seed.to_hex(),
            synced_rgb: [r, g, b],
            tint_intensity: InfiniteThemeConfig::DEFAULT_TINT_INTENSITY,
            auto_contrast: true,
            icon_color_touched: false,
            icon_hsv: icon_seed.to_hsv(),
            icon_hex_draft: icon_seed.to_hex(),
            icon_synced_rgb: [ir, ig, ib],
            canvas_color_custom: false,
            canvas_hsv: canvas_seed.to_hsv(),
            canvas_hex_draft: canvas_seed.to_hex(),
            canvas_synced_rgb: [cr, cg, cb],
            error_message: None,
            restore_snapshot: None,
        }
    }
}

impl InfinitePresetEditorDraft {
    pub(crate) fn is_editing(&self) -> bool {
        self.editing_id.is_some()
    }

    pub(crate) fn current_ui_color(&self) -> Color {
        Color::from_hsv(self.hsv[0], self.hsv[1], self.hsv[2], 1.0)
            .sanitized()
            .with_alpha(1.0)
    }

    pub(crate) fn current_icon_color(&self) -> Color {
        Color::from_hsv(self.icon_hsv[0], self.icon_hsv[1], self.icon_hsv[2], 1.0)
            .sanitized()
            .with_alpha(1.0)
    }

    pub(crate) fn current_canvas_color(&self) -> Color {
        Color::from_hsv(
            self.canvas_hsv[0],
            self.canvas_hsv[1],
            self.canvas_hsv[2],
            1.0,
        )
        .sanitized()
        .with_alpha(1.0)
    }

    pub(crate) fn to_infinite_config(&self) -> InfiniteThemeConfig {
        InfiniteThemeConfig {
            enabled: true,
            hue_degrees: InfiniteThemeConfig::DEFAULT_HUE_DEGREES,
            saturation_percent: InfiniteThemeConfig::DEFAULT_SATURATION_PERCENT,
            custom_color: Some(self.current_ui_color()),
            tint_intensity: InfiniteThemeConfig::sanitize_tint_intensity(self.tint_intensity),
            auto_contrast: self.auto_contrast,
            icon_color: Some(self.current_icon_color()),
            canvas_color: self
                .canvas_color_custom
                .then(|| self.current_canvas_color()),
        }
    }

    fn derived_canvas_color(&self) -> Color {
        let cfg = InfiniteThemeConfig {
            canvas_color: None,
            ..self.to_infinite_config()
        };
        let derived = Tokens::for_theme_with_infinite(self.base_theme, cfg).canvas_bg;
        Color::from_rgba8(derived.r(), derived.g(), derived.b(), 0xFF)
    }

    fn set_ui_color(&mut self, color: Color) {
        let clean = InfiniteThemeConfig::sanitize_custom_color(color);
        let [r, g, b, _] = clean.to_rgba8();
        self.hsv = clean.to_hsv();
        self.hex_draft = clean.to_hex();
        self.synced_rgb = [r, g, b];
    }

    fn sync_icon_picker(&mut self, color: Color) {
        let clean = InfiniteThemeConfig::sanitize_custom_color(color);
        let [r, g, b, _] = clean.to_rgba8();
        self.icon_hsv = clean.to_hsv();
        self.icon_hex_draft = clean.to_hex();
        self.icon_synced_rgb = [r, g, b];
    }

    fn sync_canvas_picker(&mut self, color: Color) {
        let clean = InfiniteThemeConfig::sanitize_custom_color(color);
        let [r, g, b, _] = clean.to_rgba8();
        self.canvas_hsv = clean.to_hsv();
        self.canvas_hex_draft = clean.to_hex();
        self.canvas_synced_rgb = [r, g, b];
    }

    fn sync_derived_canvas_if_auto(&mut self) {
        if !self.canvas_color_custom {
            let derived = self.derived_canvas_color();
            self.sync_canvas_picker(derived);
        }
    }
}

fn default_icon_for_base(base_theme: UiTheme) -> Color {
    match base_theme {
        UiTheme::Light => DARK_ICON_COLOR,
        UiTheme::Dark => WHITE_ICON_COLOR,
    }
}

fn same_rgb(a: Color, b: Color) -> bool {
    (a.r - b.r).abs() < 0.02 && (a.g - b.g).abs() < 0.02 && (a.b - b.b).abs() < 0.02
}

/// Ensures the editor draft has a valid rollback snapshot when opened directly (e.g. in tests).
pub(crate) fn ensure_initialized_from_session(app: &mut PaperCraftApp) {
    if app.view.infinite_preset_editor.restore_snapshot.is_some() {
        return;
    }
    seed_new_draft(app);
}

fn seed_new_draft(app: &mut PaperCraftApp) {
    let prev_theme = app.session.prefs.theme;
    let prev_inf = app.session.prefs.infinite_theme.sanitized();
    let seed_color = prev_inf
        .custom_color
        .unwrap_or_else(|| Color::from_rgba8(0x7C, 0x3A, 0xED, 0xFF));
    let seed_icon = prev_inf
        .icon_color
        .unwrap_or_else(|| default_icon_for_base(prev_theme));
    let mut draft = InfinitePresetEditorDraft {
        editing_id: None,
        active_tab: PresetEditorTab::Ui,
        name: String::new(),
        focus_name_pending: true,
        base_theme: prev_theme,
        tint_intensity: prev_inf.tint_intensity,
        auto_contrast: prev_inf.auto_contrast,
        icon_color_touched: prev_inf.icon_color.is_some(),
        canvas_color_custom: prev_inf.canvas_color.is_some(),
        restore_snapshot: Some((prev_theme, prev_inf)),
        ..InfinitePresetEditorDraft::default()
    };
    draft.set_ui_color(seed_color);
    draft.sync_icon_picker(seed_icon);
    let seed_canvas = prev_inf
        .canvas_color
        .unwrap_or_else(|| draft.derived_canvas_color());
    draft.sync_canvas_picker(seed_canvas);
    app.view.infinite_preset_editor = draft;
}

/// Opens the centered preset editor modal to create a new Infinite theme preset.
pub(crate) fn open_new(app: &mut PaperCraftApp) {
    restore_snapshot_if_pending(app);
    seed_new_draft(app);
    apply_live_preview(app);
    crate::modal::open(app, crate::modal::ActiveModal::InfinitePresetEditor);
}

/// Opens the centered preset editor modal to edit an existing saved user Infinite theme preset.
pub(crate) fn open_edit(app: &mut PaperCraftApp, preset: &InfiniteThemePreset) {
    if papercraft_doc::is_starter_infinite_preset_id(&preset.id) {
        return;
    }
    restore_snapshot_if_pending(app);
    let prev_theme = app.session.prefs.theme;
    let prev_inf = app.session.prefs.infinite_theme.sanitized();
    let clean = preset.sanitized();
    let seed_icon = clean
        .icon_color
        .unwrap_or_else(|| default_icon_for_base(clean.base_theme));
    let mut draft = InfinitePresetEditorDraft {
        editing_id: Some(clean.id),
        active_tab: PresetEditorTab::Ui,
        name: clean.name,
        focus_name_pending: true,
        base_theme: clean.base_theme,
        tint_intensity: clean.tint_intensity,
        auto_contrast: clean.auto_contrast,
        icon_color_touched: clean.icon_color.is_some(),
        canvas_color_custom: clean.canvas_color.is_some(),
        restore_snapshot: Some((prev_theme, prev_inf)),
        ..InfinitePresetEditorDraft::default()
    };
    draft.set_ui_color(clean.color);
    draft.sync_icon_picker(seed_icon);
    let seed_canvas = clean
        .canvas_color
        .unwrap_or_else(|| draft.derived_canvas_color());
    draft.sync_canvas_picker(seed_canvas);
    app.view.infinite_preset_editor = draft;
    apply_live_preview(app);
    crate::modal::open(app, crate::modal::ActiveModal::InfinitePresetEditor);
}

/// Restores the pre-modal theme snapshot if the user canceled or closed without saving.
pub(crate) fn restore_snapshot_if_pending(app: &mut PaperCraftApp) {
    let Some((prev_theme, prev_inf)) = app.view.infinite_preset_editor.restore_snapshot.take()
    else {
        return;
    };
    let mut payload = json!({
        "theme": prev_theme,
        "infinite_enabled": prev_inf.enabled,
        "infinite_hue": prev_inf.hue_degrees,
        "infinite_saturation": prev_inf.saturation_percent,
        "infinite_tint_intensity": prev_inf.tint_intensity,
        "infinite_auto_contrast": prev_inf.auto_contrast,
        "persist": false,
    });
    match prev_inf.custom_color {
        Some(c) => payload["infinite_color"] = json!(c),
        None => payload["clear_infinite_color"] = json!(true),
    }
    match prev_inf.icon_color {
        Some(c) => payload["infinite_icon_color"] = json!(c),
        None => payload["clear_infinite_icon_color"] = json!(true),
    }
    match prev_inf.canvas_color {
        Some(c) => payload["infinite_canvas_color"] = json!(c),
        None => payload["clear_infinite_canvas_color"] = json!(true),
    }
    let _ = app.session.execute("theme.set", &payload);
}

fn apply_live_preview(app: &mut PaperCraftApp) {
    let base_theme = app.view.infinite_preset_editor.base_theme;
    let ui_color = app.view.infinite_preset_editor.current_ui_color();
    let tint = InfiniteThemeConfig::sanitize_tint_intensity(
        app.view.infinite_preset_editor.tint_intensity,
    );
    let auto_contrast = app.view.infinite_preset_editor.auto_contrast;
    let icon_color = app.view.infinite_preset_editor.current_icon_color();

    let mut payload = json!({
        "theme": base_theme,
        "infinite_enabled": true,
        "infinite_color": ui_color,
        "infinite_tint_intensity": tint,
        "infinite_auto_contrast": auto_contrast,
        "infinite_icon_color": icon_color,
        "persist": false,
    });
    if app.view.infinite_preset_editor.canvas_color_custom {
        payload["infinite_canvas_color"] =
            json!(app.view.infinite_preset_editor.current_canvas_color());
    } else {
        payload["clear_infinite_canvas_color"] = json!(true);
    }
    let _ = app.session.execute("theme.set", &payload);
}

fn commit_preset(app: &mut PaperCraftApp) -> bool {
    let draft = app.view.infinite_preset_editor.clone();
    let ui_color = draft.current_ui_color();
    let icon_color = draft.current_icon_color();

    let mut payload = serde_json::Map::new();
    if let Some(ref edit_id) = draft.editing_id {
        payload.insert("id".to_string(), json!(edit_id));
    }
    payload.insert("name".to_string(), json!(draft.name.trim()));
    payload.insert("base_theme".to_string(), json!(draft.base_theme));
    payload.insert("color".to_string(), json!(ui_color));
    payload.insert(
        "tint_intensity".to_string(),
        json!(InfiniteThemeConfig::sanitize_tint_intensity(
            draft.tint_intensity
        )),
    );
    payload.insert("auto_contrast".to_string(), json!(draft.auto_contrast));
    payload.insert("icon_color".to_string(), json!(icon_color));
    if draft.canvas_color_custom {
        payload.insert(
            "canvas_color".to_string(),
            json!(draft.current_canvas_color()),
        );
    } else {
        payload.insert("clear_canvas_color".to_string(), json!(true));
    }
    payload.insert("apply".to_string(), json!(true));

    match app.session.execute(
        "theme.saveInfinitePreset",
        &serde_json::Value::Object(payload),
    ) {
        Ok(_) => {
            app.view.infinite_presets_tab = crate::InfinitePresetTab::Custom;
            app.view.infinite_preset_editor.restore_snapshot = None;
            app.view.infinite_preset_editor.error_message = None;
            true
        }
        Err(err) => {
            app.view.infinite_preset_editor.error_message = Some(err.to_string());
            false
        }
    }
}

pub(crate) fn render_body(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) -> bool {
    let mut should_submit = false;
    let mut draft_changed = false;

    let preview_tokens = Tokens::for_theme_with_infinite(
        app.view.infinite_preset_editor.base_theme,
        app.view.infinite_preset_editor.to_infinite_config(),
    );
    let preview_title = {
        let trimmed = app.view.infinite_preset_editor.name.trim();
        if trimmed.is_empty() {
            "Untitled Preset"
        } else {
            trimmed
        }
    };
    draw_mini_studio_preview(ui, preview_title, &preview_tokens);
    ui.add_space(10.0);

    // Preset name + Base mode row
    let name_input_id = ui.make_persistent_id("infinite_preset_modal_name_input");
    let wide = ui.available_width() >= 400.0;
    let mut base_mode_changed = false;
    if wide {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            let right_w = 166.0;
            let left_w = (ui.available_width() - right_w - 12.0).max(160.0);
            ui.vertical(|ui| {
                ui.set_width(left_w);
                ui.label(
                    RichText::new("Preset name")
                        .size(11.5)
                        .strong()
                        .color(t.text),
                );
                ui.add_space(4.0);
                if draw_name_input(
                    ui,
                    name_input_id,
                    left_w,
                    &mut app.view.infinite_preset_editor,
                ) {
                    should_submit = true;
                }
            });
            ui.vertical(|ui| {
                ui.set_width(right_w);
                ui.label(RichText::new("Base mode").size(11.5).strong().color(t.text));
                ui.add_space(4.0);
                if draw_base_mode_switch(ui, &mut app.view.infinite_preset_editor.base_theme, t) {
                    base_mode_changed = true;
                }
            });
        });
    } else {
        ui.label(
            RichText::new("Preset name")
                .size(11.5)
                .strong()
                .color(t.text),
        );
        ui.add_space(4.0);
        let w = ui.available_width().max(120.0);
        if draw_name_input(ui, name_input_id, w, &mut app.view.infinite_preset_editor) {
            should_submit = true;
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Base mode").size(11.5).strong().color(t.text));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if draw_base_mode_switch(ui, &mut app.view.infinite_preset_editor.base_theme, t) {
                    base_mode_changed = true;
                }
            });
        });
    }
    if base_mode_changed {
        if !app.view.infinite_preset_editor.icon_color_touched {
            let next_default_icon =
                default_icon_for_base(app.view.infinite_preset_editor.base_theme);
            app.view
                .infinite_preset_editor
                .sync_icon_picker(next_default_icon);
        }
        app.view
            .infinite_preset_editor
            .sync_derived_canvas_if_auto();
        draft_changed = true;
    }

    ui.add_space(12.0);

    // Clean 3-tab switch: UI Color | Icon Color | Canvas
    let tab_options = [
        SwitchOption::new(
            Some(Icon::Palette),
            Some("UI Color"),
            "Choose the main studio color and surface tint strength",
            true,
        ),
        SwitchOption::new(
            Some(Icon::Star),
            Some("Icon Color"),
            "Pick the color used for UI icons",
            true,
        ),
        SwitchOption::new(
            Some(Icon::FillBucket),
            Some("Canvas"),
            "Pick the background color of the workspace area outside the page",
            true,
        ),
    ];
    let active_tab_idx = Some(match app.view.infinite_preset_editor.active_tab {
        PresetEditorTab::Ui => 0,
        PresetEditorTab::Icon => 1,
        PresetEditorTab::Canvas => 2,
    });
    let (clicked_tab, _) = segmented_switch(
        ui,
        "infinite_preset_modal_section_tab",
        &tab_options,
        active_tab_idx,
        SwitchLayout::EqualWidth,
        t,
    );
    match clicked_tab {
        Some(0) => app.view.infinite_preset_editor.active_tab = PresetEditorTab::Ui,
        Some(1) => app.view.infinite_preset_editor.active_tab = PresetEditorTab::Icon,
        Some(2) => app.view.infinite_preset_editor.active_tab = PresetEditorTab::Canvas,
        _ => {}
    }

    ui.add_space(10.0);

    section_frame(t).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let tab_changed = match app.view.infinite_preset_editor.active_tab {
            PresetEditorTab::Ui => render_ui_color_tab(ui, &mut app.view.infinite_preset_editor, t),
            PresetEditorTab::Icon => {
                render_icon_color_tab(ui, &mut app.view.infinite_preset_editor, t)
            }
            PresetEditorTab::Canvas => {
                render_canvas_color_tab(ui, &mut app.view.infinite_preset_editor, t)
            }
        };
        if tab_changed {
            draft_changed = true;
        }
    });

    ui.add_space(10.0);
    if checkbox_row(
        ui,
        app.view.infinite_preset_editor.auto_contrast,
        "Auto-contrast",
        "Automatically keep icon, border, and accent contrast readable against the theme color.",
        t,
    )
    .clicked()
    {
        app.view.infinite_preset_editor.auto_contrast =
            !app.view.infinite_preset_editor.auto_contrast;
        app.view
            .infinite_preset_editor
            .sync_derived_canvas_if_auto();
        draft_changed = true;
    }

    if draft_changed {
        app.view.infinite_preset_editor.error_message = None;
        apply_live_preview(app);
    }
    if let Some(ref err) = app.view.infinite_preset_editor.error_message {
        ui.add_space(6.0);
        ui.label(RichText::new(err).size(11.5).color(t.danger_fg));
    }
    if should_submit {
        return commit_preset(app);
    }
    false
}

fn render_ui_color_tab(
    ui: &mut egui::Ui,
    draft: &mut InfinitePresetEditorDraft,
    t: &Tokens,
) -> bool {
    let mut changed = false;
    let ui_hex_id = ui.make_persistent_id("infinite_preset_modal_ui_hex");
    let active_ui_col = draft.current_ui_color();
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
        for &(label, hex) in UI_STARTER_COLORS {
            let Some(col) = Color::from_hex(hex) else {
                continue;
            };
            let selected = same_rgb(active_ui_col, col);
            let tip = format!("{label} ({hex})");
            if swatch_square(ui, Vec2::splat(26.0), col, selected, &tip, t).clicked() {
                draft.set_ui_color(col);
                changed = true;
            }
        }
    });

    ui.add_space(10.0);
    if draw_sv_hue_hex_picker(
        ui,
        ui_hex_id,
        92.0,
        &mut draft.hsv,
        &mut draft.hex_draft,
        &mut draft.synced_rgb,
        t,
    )
    .is_some()
    {
        changed = true;
    }

    ui.add_space(11.0);
    let ui_col_now = draft.current_ui_color();
    if let Some(next_tint) = draw_tint_slider(
        ui,
        "infinite_preset_modal_tint_slider",
        draft.base_theme,
        ui_col_now,
        draft.tint_intensity,
        t,
    ) {
        draft.tint_intensity = next_tint;
        changed = true;
    }

    if changed {
        draft.sync_derived_canvas_if_auto();
    }
    changed
}

fn render_icon_color_tab(
    ui: &mut egui::Ui,
    draft: &mut InfinitePresetEditorDraft,
    t: &Tokens,
) -> bool {
    let mut changed = false;
    let icon_hex_id = ui.make_persistent_id("infinite_preset_modal_icon_hex");
    let active_icon_col = draft.current_icon_color();
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
        for &(label, hex) in ICON_STARTER_COLORS {
            let Some(col) = Color::from_hex(hex) else {
                continue;
            };
            let selected = same_rgb(active_icon_col, col);
            let tip = format!("{label} ({hex})");
            if swatch_square(ui, Vec2::splat(26.0), col, selected, &tip, t).clicked() {
                draft.sync_icon_picker(col);
                draft.icon_color_touched = true;
                changed = true;
            }
        }
    });

    ui.add_space(10.0);
    if draw_sv_hue_hex_picker(
        ui,
        icon_hex_id,
        92.0,
        &mut draft.icon_hsv,
        &mut draft.icon_hex_draft,
        &mut draft.icon_synced_rgb,
        t,
    )
    .is_some()
    {
        draft.icon_color_touched = true;
        changed = true;
    }
    changed
}

fn render_canvas_color_tab(
    ui: &mut egui::Ui,
    draft: &mut InfinitePresetEditorDraft,
    t: &Tokens,
) -> bool {
    let mut changed = false;
    let canvas_hex_id = ui.make_persistent_id("infinite_preset_modal_canvas_hex");

    ui.add(
        egui::Label::new(
            RichText::new(
                "Sets the background area outside the page sheet (paper and ink stay unchanged).",
            )
            .size(11.0)
            .color(t.text_muted),
        )
        .wrap(),
    );
    ui.add_space(8.0);

    let active_canvas_col = draft.current_canvas_color();
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
        for &(label, hex) in CANVAS_STARTER_COLORS {
            let Some(col) = Color::from_hex(hex) else {
                continue;
            };
            let selected = draft.canvas_color_custom && same_rgb(active_canvas_col, col);
            let tip = format!("{label} ({hex})");
            if swatch_square(ui, Vec2::splat(26.0), col, selected, &tip, t).clicked() {
                draft.sync_canvas_picker(col);
                draft.canvas_color_custom = true;
                changed = true;
            }
        }
    });

    ui.add_space(10.0);
    if draw_sv_hue_hex_picker(
        ui,
        canvas_hex_id,
        92.0,
        &mut draft.canvas_hsv,
        &mut draft.canvas_hex_draft,
        &mut draft.canvas_synced_rgb,
        t,
    )
    .is_some()
    {
        draft.canvas_color_custom = true;
        changed = true;
    }

    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.set_min_height(24.0);
        let status_text = if draft.canvas_color_custom {
            "Custom backdrop color active"
        } else {
            "Matching UI theme automatically"
        };
        ui.label(RichText::new(status_text).size(11.0).color(t.text_muted));
        if draft.canvas_color_custom {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let reset_resp = draw_match_ui_button(ui, t);
                if reset_resp.clicked() {
                    draft.canvas_color_custom = false;
                    let derived = draft.derived_canvas_color();
                    draft.sync_canvas_picker(derived);
                    changed = true;
                }
            });
        }
    });

    changed
}

fn draw_match_ui_button(ui: &mut egui::Ui, t: &Tokens) -> egui::Response {
    let label = "Match UI";
    let font = FontId::proportional(11.0);
    let galley = ui.painter().layout_no_wrap(label.to_string(), font, t.text);
    let icon_sz = 12.0;
    let gap = 5.0;
    let pad_x = 8.0;
    let w = pad_x * 2.0 + icon_sz + gap + galley.size().x;
    let h = 24.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::click());
    let hover_t = crate::motion::hover_factor(ui.ctx(), resp.id.with("hov"), resp.hovered());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let fill = crate::motion::lerp_color(t.field_bg, t.toolbar_bg, hover_t);
        let border = crate::motion::lerp_color(t.border, t.accent, hover_t);
        let fg = crate::motion::lerp_color(t.text_muted, t.text, hover_t);
        p.rect(
            rect,
            CornerRadius::same(5),
            fill,
            Stroke::new(1.0, border),
            StrokeKind::Inside,
        );
        let icon_rect = Rect::from_center_size(
            pos2(rect.left() + pad_x + icon_sz * 0.5, rect.center().y),
            Vec2::splat(icon_sz),
        );
        paint_icon(p, icon_rect, Icon::Reset, fg);
        p.galley_with_override_text_color(
            pos2(
                icon_rect.right() + gap,
                rect.center().y - galley.size().y * 0.5,
            ),
            galley,
            fg,
        );
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("Reset the canvas area to follow the UI theme automatically")
}

pub(crate) fn render_footer(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) -> bool {
    let mut close = false;
    let cta_label = if app.view.infinite_preset_editor.is_editing() {
        "Update Preset"
    } else {
        "Save Preset"
    };
    let show_hint = ui.available_width() >= 340.0;
    ui.horizontal(|ui| {
        if show_hint {
            ui.label(
                RichText::new("UI only · documents unchanged")
                    .size(11.0)
                    .color(t.text_muted),
            );
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if primary_action_button(ui, cta_label, true, t).clicked() && commit_preset(app) {
                close = true;
            }
            if secondary_action_button(ui, "Cancel", true, t).clicked() {
                close = true;
            }
        });
    });
    close
}

fn draw_name_input(
    ui: &mut egui::Ui,
    id: egui::Id,
    width: f32,
    draft: &mut InfinitePresetEditorDraft,
) -> bool {
    let resp = ui.add_sized(
        [width, 30.0],
        egui::TextEdit::singleline(&mut draft.name)
            .id(id)
            .desired_width(width)
            .char_limit(MAX_INFINITE_PRESET_NAME_LEN)
            .hint_text("e.g. Indigo Dusk")
            .margin(Margin::symmetric(8, 5))
            .align(egui::Align2::LEFT_CENTER),
    );
    if draft.focus_name_pending {
        resp.request_focus();
        draft.focus_name_pending = false;
    }
    crate::record_text_edit_snapshot(ui.ctx(), &resp, &draft.name, false, false);
    if resp.changed() {
        draft.error_message = None;
    }
    resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
}

fn draw_base_mode_switch(ui: &mut egui::Ui, base_theme: &mut UiTheme, t: &Tokens) -> bool {
    let options = [
        SwitchOption::new(
            Some(Icon::Sun),
            Some("Light"),
            "Tint atop Light studio surfaces",
            true,
        ),
        SwitchOption::new(
            Some(Icon::Moon),
            Some("Dark"),
            "Tint atop Dark studio surfaces",
            true,
        ),
    ];
    let active = Some(match *base_theme {
        UiTheme::Light => 0,
        UiTheme::Dark => 1,
    });
    let (clicked, _) = segmented_switch(
        ui,
        "infinite_preset_modal_base_mode",
        &options,
        active,
        SwitchLayout::EqualWidth,
        t,
    );
    match clicked {
        Some(0) if *base_theme != UiTheme::Light => {
            *base_theme = UiTheme::Light;
            true
        }
        Some(1) if *base_theme != UiTheme::Dark => {
            *base_theme = UiTheme::Dark;
            true
        }
        _ => false,
    }
}

fn draw_mini_studio_preview(ui: &mut egui::Ui, preset_label: &str, preview: &Tokens) {
    let width = ui.available_width().max(180.0);
    let height = 70.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(8), preview.canvas_bg);

    // Mini top chrome header bar
    let header_h = 24.0;
    let header_rect = Rect::from_min_max(rect.min, pos2(rect.right(), rect.top() + header_h));
    p.rect_filled(
        header_rect,
        CornerRadius {
            nw: 8,
            ne: 8,
            sw: 0,
            se: 0,
        },
        preview.header_bg,
    );

    // Header icons tinted with preview.header_fg
    let mut hx = header_rect.left() + 10.0;
    for icon in [Icon::Home, Icon::Folder] {
        let ir = Rect::from_center_size(pos2(hx + 6.0, header_rect.center().y), Vec2::splat(12.0));
        paint_icon(p, ir, icon, preview.header_fg);
        hx += 18.0;
    }

    // Active tab pill inside header
    let tab_galley = p.layout_no_wrap(
        preset_label.to_string(),
        FontId::proportional(10.5),
        preview.text,
    );
    let tab_w = (tab_galley.size().x + 18.0).clamp(56.0, (width * 0.45).max(56.0));
    let tab_rect = Rect::from_min_size(
        pos2(hx + 6.0, header_rect.top() + 4.0),
        Vec2::new(tab_w, header_h - 4.0),
    );
    p.rect_filled(
        tab_rect,
        CornerRadius {
            nw: 5,
            ne: 5,
            sw: 0,
            se: 0,
        },
        preview.toolbar_bg,
    );
    p.with_clip_rect(tab_rect.shrink2(Vec2::new(6.0, 0.0)))
        .galley(
            pos2(
                tab_rect.left() + 9.0,
                tab_rect.center().y - tab_galley.size().y * 0.5,
            ),
            tab_galley,
            preview.text,
        );

    // Right header settings icon
    let gear_rect = Rect::from_center_size(
        pos2(header_rect.right() - 14.0, header_rect.center().y),
        Vec2::splat(12.0),
    );
    paint_icon(p, gear_rect, Icon::Settings, preview.header_fg);

    // Mini left panel strip
    let body_top = header_rect.bottom();
    let sidebar_w = (width * 0.30).clamp(84.0, 148.0);
    let side_rect = Rect::from_min_max(
        pos2(rect.left(), body_top),
        pos2(rect.left() + sidebar_w, rect.bottom()),
    );
    p.rect_filled(
        side_rect,
        CornerRadius {
            nw: 0,
            ne: 0,
            sw: 8,
            se: 0,
        },
        preview.panel_bg,
    );
    p.vline(
        side_rect.right(),
        body_top..=rect.bottom(),
        Stroke::new(1.0, preview.border),
    );

    // Mini tool icons + accent pill in panel
    let icon_y = side_rect.center().y;
    let pen_r = Rect::from_center_size(pos2(side_rect.left() + 18.0, icon_y), Vec2::splat(12.5));
    paint_icon_with_active(p, pen_r, Icon::FountainPen, preview.icon_fg, true);
    let pal_r = Rect::from_center_size(pos2(side_rect.left() + 38.0, icon_y), Vec2::splat(12.5));
    paint_icon(p, pal_r, Icon::Palette, preview.icon_fg_muted);

    let cta_rect = Rect::from_min_size(
        pos2(side_rect.left() + 56.0, icon_y - 9.0),
        Vec2::new((sidebar_w - 66.0).max(20.0), 18.0),
    );
    p.rect_filled(cta_rect, CornerRadius::same(4), preview.accent);
    let check_r = Rect::from_center_size(cta_rect.center(), Vec2::splat(10.0));
    paint_icon(p, check_r, Icon::Check, preview.on_accent);

    // Right mini untouched paper card
    let paper_area = Rect::from_min_max(
        pos2(side_rect.right() + 10.0, body_top + 8.0),
        pos2(rect.right() - 10.0, rect.bottom() - 8.0),
    );
    if paper_area.width() > 30.0 {
        p.rect_filled(paper_area, CornerRadius::same(4), Color32::WHITE);
        p.rect_stroke(
            paper_area,
            CornerRadius::same(4),
            Stroke::new(1.0, Color32::from_rgb(0xDC, 0xE2, 0xEC)),
            StrokeKind::Inside,
        );
        let note_g = p.layout_no_wrap(
            "Paper & ink unchanged".to_string(),
            FontId::proportional(10.0),
            Color32::from_rgb(0x64, 0x74, 0x8B),
        );
        if note_g.size().x + 12.0 <= paper_area.width() {
            p.galley(
                pos2(
                    paper_area.center().x - note_g.size().x * 0.5,
                    paper_area.center().y - note_g.size().y * 0.5,
                ),
                note_g,
                Color32::from_rgb(0x64, 0x74, 0x8B),
            );
        }
    }

    p.rect_stroke(
        rect,
        CornerRadius::same(8),
        Stroke::new(1.0, preview.border),
        StrokeKind::Inside,
    );
}

fn section_frame(t: &Tokens) -> Frame {
    Frame::new()
        .fill(t.panel_bg)
        .stroke(Stroke::new(1.0, t.border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(12, 11))
}

fn swatch_square(
    ui: &mut egui::Ui,
    size: Vec2,
    c: Color,
    selected: bool,
    tooltip: &str,
    t: &Tokens,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let hover_t =
        crate::motion::hover_factor(ui.ctx(), resp.id.with("hov"), resp.hovered() && !selected);
    let select_t = crate::motion::hover_factor(ui.ctx(), resp.id.with("sel"), selected);
    let active_t = hover_t.max(select_t);

    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let clean = c.sanitized().with_alpha(1.0);
        let tile_rect = rect.shrink(2.0);
        p.rect_filled(tile_rect, CornerRadius::same(6), to_color32(clean));
        let rim = if t.is_dark {
            Color32::from_white_alpha(44)
        } else {
            Color32::from_black_alpha(32)
        };
        p.rect_stroke(
            tile_rect,
            CornerRadius::same(6),
            Stroke::new(1.0, rim),
            StrokeKind::Inside,
        );
        if active_t > 0.01 {
            let hover_c = if t.is_dark { t.text } else { t.text_muted };
            let outer_c =
                crate::motion::lerp_color(hover_c, t.accent, select_t).gamma_multiply(active_t);
            let outer_w = crate::motion::lerp_f32(1.3, 2.0, select_t);
            p.rect_stroke(
                rect.shrink(0.5),
                CornerRadius::same(7),
                Stroke::new(outer_w, outer_c),
                StrokeKind::Inside,
            );
        }
        if select_t > 0.05 {
            let lum = 0.2126 * clean.r + 0.7152 * clean.g + 0.0722 * clean.b;
            let dot_col = if lum > 0.52 {
                Color32::from_rgba_unmultiplied(0x14, 0x19, 0x23, (220.0 * select_t) as u8)
            } else {
                Color32::from_rgba_unmultiplied(0xFF, 0xFF, 0xFF, (235.0 * select_t) as u8)
            };
            p.circle_filled(tile_rect.center(), 2.5, dot_col);
        }
    }

    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tooltip)
}

fn draw_sv_hue_hex_picker(
    ui: &mut egui::Ui,
    hex_input_id: egui::Id,
    picker_height: f32,
    hsv: &mut [f32; 3],
    hex_draft: &mut String,
    synced_rgb: &mut [u8; 3],
    t: &Tokens,
) -> Option<Color> {
    let mut sv_hue_changed = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let sv_w = (ui.available_width() - 26.0).max(88.0);
        sv_hue_changed |= paint_sv_square_picker(ui, Vec2::new(sv_w, picker_height), hsv, t);
        sv_hue_changed |=
            paint_hue_bar_picker(ui, Vec2::new(18.0, picker_height), true, &mut hsv[0], t);
    });

    let mut picked_out = None;
    if sv_hue_changed {
        let picked = Color::from_hsv(hsv[0], hsv[1], hsv[2], 1.0);
        let [r, g, b, _] = picked.to_rgba8();
        *hex_draft = picked.to_hex();
        *synced_rgb = [r, g, b];
        picked_out = Some(picked);
    }

    ui.add_space(7.0);
    ui.horizontal(|ui| {
        ui.set_height(26.0);
        ui.spacing_mut().item_spacing.x = 7.0;
        let swatch_now = Color::from_hsv(hsv[0], hsv[1], hsv[2], 1.0);
        let (swatch_rect, _) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::hover());
        ui.painter()
            .rect_filled(swatch_rect, CornerRadius::same(5), to_color32(swatch_now));
        ui.painter().rect_stroke(
            swatch_rect,
            CornerRadius::same(5),
            Stroke::new(1.0, t.border),
            StrokeKind::Inside,
        );

        crate::theme::studio_row_label(
            ui,
            RichText::new("Hex").size(11.5).color(t.text_muted),
            26.0,
        );
        let hex_resp = ui.add_sized(
            [86.0, 26.0],
            egui::TextEdit::singleline(hex_draft)
                .id(hex_input_id)
                .desired_width(82.0)
                .char_limit(7)
                .font(egui::TextStyle::Monospace)
                .margin(Margin::symmetric(7, 3))
                .align(egui::Align2::LEFT_CENTER),
        );
        crate::record_text_edit_snapshot(ui.ctx(), &hex_resp, hex_draft, false, false);
        if hex_resp.changed()
            && let Some(parsed) = Color::from_hex(hex_draft.trim())
        {
            let opaque = parsed.with_alpha(1.0);
            let [r, g, b, _] = opaque.to_rgba8();
            *hsv = opaque.to_hsv();
            *synced_rgb = [r, g, b];
            picked_out = Some(opaque);
        }
        if hex_resp.lost_focus() {
            *hex_draft = Color::from_hsv(hsv[0], hsv[1], hsv[2], 1.0).to_hex();
        }
    });

    picked_out
}

fn draw_tint_slider(
    ui: &mut egui::Ui,
    id_salt: &str,
    base_theme: UiTheme,
    target_color: Color,
    current: f32,
    t: &Tokens,
) -> Option<f32> {
    const TRACK_H: f32 = 10.0;
    const THUMB_R: f32 = 7.0;
    const THUMB_HOVER_R: f32 = 8.0;
    const GRADIENT_STEPS: usize = 24;

    let min = InfiniteThemeConfig::MIN_TINT_INTENSITY;
    let max = InfiniteThemeConfig::MAX_TINT_INTENSITY;
    let span = (max - min).max(1.0);
    let clean_cur = InfiniteThemeConfig::sanitize_tint_intensity(current);
    let is_default = (clean_cur - InfiniteThemeConfig::DEFAULT_TINT_INTENSITY).abs() < 0.5;
    let neutral = match base_theme {
        UiTheme::Light => Color32::from_rgb(0xE6, 0xE9, 0xEE),
        UiTheme::Dark => Color32::from_rgb(0x26, 0x29, 0x2E),
    };
    let sample_color = |val: f32| -> Color32 {
        let frac = ((val - min) / span).clamp(0.0, 1.0);
        crate::motion::lerp_color(neutral, to_color32(target_color), frac)
    };

    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            Frame::new()
                .fill(if is_default {
                    t.toolbar_bg
                } else {
                    t.accent_soft
                })
                .stroke(Stroke::new(
                    1.0,
                    if is_default { t.border } else { t.accent },
                ))
                .corner_radius(CornerRadius::same(5))
                .inner_margin(Margin::symmetric(7, 2))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(format!("{clean_cur:.0}%"))
                            .size(11.0)
                            .strong()
                            .monospace()
                            .color(if is_default { t.text_muted } else { t.accent }),
                    );
                });
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.label(RichText::new("Surface tint").size(12.0).color(t.text));
            });
        });
    });

    let slider_w = ui.available_width().max(80.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(slider_w, 24.0), Sense::click_and_drag());
    let track_rect = Rect::from_min_max(
        pos2(rect.left() + 4.0, rect.center().y - TRACK_H * 0.5),
        pos2(rect.right() - 4.0, rect.center().y + TRACK_H * 0.5),
    );
    let cap_pad = TRACK_H * 0.5;
    let travel_min_x = track_rect.left() + cap_pad;
    let travel_max_x = (track_rect.right() - cap_pad).max(travel_min_x + 1.0);
    let travel_w = (travel_max_x - travel_min_x).max(1.0);

    let pointer_pos = resp
        .interact_pointer_pos()
        .or_else(|| ui.input(|i| i.pointer.interact_pos()));
    let mut emitted = None;
    if (resp.dragged_by(egui::PointerButton::Primary)
        || resp.clicked_by(egui::PointerButton::Primary))
        && let Some(pos) = pointer_pos
    {
        let frac = ((pos.x - travel_min_x) / travel_w).clamp(0.0, 1.0);
        let next = (min + frac * span).round().clamp(min, max);
        if (next - clean_cur).abs() >= 0.5 {
            emitted = Some(next);
        }
    }

    let display_val = emitted.unwrap_or(clean_cur);
    let is_dragging = resp.dragged_by(egui::PointerButton::Primary);
    let id = ui.make_persistent_id(id_salt);
    let target_frac = ((display_val - min) / span).clamp(0.0, 1.0);
    let anim_frac = ui
        .ctx()
        .animate_value_with_time(
            id.with("frac"),
            target_frac,
            if is_dragging {
                0.0
            } else {
                crate::motion::MICRO_DURATION_S
            },
        )
        .clamp(0.0, 1.0);
    let hover_t =
        crate::motion::hover_factor(ui.ctx(), id.with("hov"), resp.hovered() && !is_dragging);
    let drag_t = crate::motion::hover_factor(ui.ctx(), id.with("act"), is_dragging);
    let active_t = hover_t.max(drag_t);

    let thumb_center = pos2(travel_min_x + anim_frac * travel_w, track_rect.center().y);
    if ui.is_rect_visible(track_rect) {
        let p = ui.painter();
        p.circle_filled(
            pos2(travel_min_x, track_rect.center().y),
            cap_pad,
            sample_color(min),
        );
        p.circle_filled(
            pos2(travel_max_x, track_rect.center().y),
            cap_pad,
            sample_color(max),
        );

        let mut mesh = Mesh::default();
        for idx in 0..=GRADIENT_STEPS {
            let frac = idx as f32 / GRADIENT_STEPS as f32;
            let x = travel_min_x + frac * travel_w;
            let col = sample_color(min + frac * span);
            mesh.vertices.push(egui::epaint::Vertex {
                pos: pos2(x, track_rect.top()),
                uv: egui::epaint::WHITE_UV,
                color: col,
            });
            mesh.vertices.push(egui::epaint::Vertex {
                pos: pos2(x, track_rect.bottom()),
                uv: egui::epaint::WHITE_UV,
                color: col,
            });
            if idx > 0 {
                let base = (idx as u32 - 1) * 2;
                mesh.add_triangle(base, base + 2, base + 3);
                mesh.add_triangle(base, base + 3, base + 1);
            }
        }
        p.add(egui::Shape::mesh(mesh));

        let track_border =
            crate::motion::lerp_color(t.border, t.accent.gamma_multiply(0.7), active_t);
        p.rect_stroke(
            track_rect,
            CornerRadius::same(5),
            Stroke::new(1.0, track_border),
            StrokeKind::Inside,
        );

        let thumb_r = crate::motion::lerp_f32(THUMB_R, THUMB_HOVER_R, active_t);
        if active_t > 0.01 {
            p.circle_filled(
                thumb_center,
                thumb_r + 2.5 * active_t,
                t.accent.gamma_multiply(0.20 * active_t),
            );
        }
        p.circle(
            thumb_center,
            thumb_r,
            t.field_bg,
            Stroke::new(2.2, t.accent),
        );
        p.circle_filled(thumb_center, 3.0, sample_color(display_val));
    }

    resp.on_hover_cursor(if is_dragging {
        egui::CursorIcon::Grabbing
    } else {
        egui::CursorIcon::PointingHand
    })
    .on_hover_text(format!(
        "Adjust how strongly studio chrome absorbs the preset color ({display_val:.0}%)"
    ));

    emitted
}

fn checkbox_row(
    ui: &mut egui::Ui,
    checked: bool,
    label: &str,
    subtitle: &str,
    t: &Tokens,
) -> egui::Response {
    let outer = ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 7.0;
        let (box_rect, box_resp) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::click());
        let hover_t =
            crate::motion::hover_factor(ui.ctx(), box_resp.id.with("hov"), box_resp.hovered());
        if ui.is_rect_visible(box_rect) {
            let p = ui.painter();
            let fill = if checked {
                crate::motion::lerp_color(t.accent, t.accent_hover, hover_t)
            } else {
                crate::motion::lerp_color(t.field_bg, t.toolbar_bg, hover_t)
            };
            let border = if checked {
                t.accent
            } else {
                crate::motion::lerp_color(t.border, t.accent.gamma_multiply(0.75), hover_t)
            };
            p.rect(
                box_rect,
                CornerRadius::same(4),
                fill,
                Stroke::new(1.0, border),
                StrokeKind::Inside,
            );
            if checked {
                let check_rect = Rect::from_center_size(box_rect.center(), Vec2::splat(11.5));
                paint_icon(p, check_rect, Icon::Check, t.on_accent);
            }
        }
        let lbl_resp = ui.add(
            egui::Label::new(RichText::new(label).size(12.0).color(t.text))
                .sense(Sense::click())
                .wrap(),
        );
        box_resp.union(lbl_resp)
    });
    let resp = outer
        .inner
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(subtitle);
    ui.add_space(2.0);
    ui.add(egui::Label::new(RichText::new(subtitle).size(10.5).color(t.text_muted)).wrap());
    resp
}

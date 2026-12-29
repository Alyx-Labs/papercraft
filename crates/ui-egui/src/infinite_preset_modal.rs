//! Centered modal dialog for creating and editing custom Infinite theme presets.
//!
//! Keeps the Appearance sidebar uncluttered while giving users a focused, six-tab workspace
//! (`UI Color`, `Toolbar`, `Background`, `Icon Color`, `Buttons`, and `Canvas`) to configure a
//! preset's name, Light/Dark base mode, UI color, toolbar/tab strip color (with automatic
//! contrast between them), UI background/frame surfaces, direct icon color, primary button
//! color, canvas backdrop color outside the page sheet, and Auto-contrast toggle with instant
//! live preview and clean cancel rollback.

use egui::{
    Color32, CornerRadius, FontId, Frame, Margin, Rect, RichText, Sense, Stroke, StrokeKind, Vec2,
    pos2,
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

const TOOLBAR_STARTER_COLORS: &[(&str, &str)] = &[
    ("Studio Light", "#F0F2F5"),
    ("Charcoal", "#272B32"),
    ("Midnight", "#0F172A"),
    ("Ocean Teal", "#245F7C"),
    ("Cobalt Blue", "#2563EB"),
    ("Crimson Rose", "#E11D48"),
    ("Emerald", "#059669"),
    ("Royal Plum", "#7C3AED"),
];

const BACKGROUND_STARTER_COLORS: &[(&str, &str)] = &[
    ("Studio Light", "#FAFBFC"),
    ("Warm Cream", "#FAF5EC"),
    ("Blush Mist", "#FCE7F3"),
    ("Sage Whisper", "#E6F4EE"),
    ("Sky Cloud", "#EAF3FC"),
    ("Soft Lavender", "#F1ECFC"),
    ("Charcoal", "#202329"),
    ("Midnight", "#111827"),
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

const BUTTON_STARTER_COLORS: &[(&str, &str)] = &[
    ("Ocean Teal", "#245F7C"),
    ("Cobalt Blue", "#2563EB"),
    ("Crimson Red", "#CD0909"),
    ("Indigo", "#6366F1"),
    ("Orchid Plum", "#9333EA"),
    ("Terracotta", "#D97706"),
    ("Emerald", "#059669"),
    ("Slate Graphite", "#475569"),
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
const PRESET_TAB_CONTENT_HEIGHT: f32 = 224.0;
const COLOR_PICKER_HEIGHT: f32 = 110.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum PresetEditorTab {
    #[default]
    Ui,
    Toolbar,
    Background,
    Icon,
    Buttons,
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
    pub(crate) toolbar_color_custom: bool,
    pub(crate) toolbar_color_edited: bool,
    pub(crate) toolbar_hsv: [f32; 3],
    pub(crate) toolbar_hex_draft: String,
    pub(crate) toolbar_synced_rgb: [u8; 3],
    pub(crate) background_color_custom: bool,
    pub(crate) background_hsv: [f32; 3],
    pub(crate) background_hex_draft: String,
    pub(crate) background_synced_rgb: [u8; 3],
    pub(crate) icon_color_touched: bool,
    pub(crate) icon_hsv: [f32; 3],
    pub(crate) icon_hex_draft: String,
    pub(crate) icon_synced_rgb: [u8; 3],
    pub(crate) button_color_custom: bool,
    pub(crate) button_hsv: [f32; 3],
    pub(crate) button_hex_draft: String,
    pub(crate) button_synced_rgb: [u8; 3],
    pub(crate) canvas_color_custom: bool,
    pub(crate) canvas_hsv: [f32; 3],
    pub(crate) canvas_hex_draft: String,
    pub(crate) canvas_synced_rgb: [u8; 3],
    pub(crate) error_message: Option<String>,
    pub(crate) restore_snapshot: Option<(UiTheme, InfiniteThemeConfig)>,
    pub(crate) return_to_theme_picker: bool,
}

impl Default for InfinitePresetEditorDraft {
    fn default() -> Self {
        let seed = Color::from_rgba8(0x7C, 0x3A, 0xED, 0xFF);
        let [r, g, b, _] = seed.to_rgba8();
        let tb_seed = Color::from_rgba8(0x27, 0x2B, 0x32, 0xFF);
        let [tbr, tbg, tbb, _] = tb_seed.to_rgba8();
        let bg_seed = Color::from_rgba8(0x20, 0x23, 0x29, 0xFF);
        let [bgr, bgg, bgb, _] = bg_seed.to_rgba8();
        let icon_seed = WHITE_ICON_COLOR;
        let [ir, ig, ib, _] = icon_seed.to_rgba8();
        let button_seed = seed;
        let [br, bg, bb, _] = button_seed.to_rgba8();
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
            toolbar_color_custom: false,
            toolbar_color_edited: false,
            toolbar_hsv: tb_seed.to_hsv(),
            toolbar_hex_draft: tb_seed.to_hex(),
            toolbar_synced_rgb: [tbr, tbg, tbb],
            background_color_custom: false,
            background_hsv: bg_seed.to_hsv(),
            background_hex_draft: bg_seed.to_hex(),
            background_synced_rgb: [bgr, bgg, bgb],
            icon_color_touched: false,
            icon_hsv: icon_seed.to_hsv(),
            icon_hex_draft: icon_seed.to_hex(),
            icon_synced_rgb: [ir, ig, ib],
            button_color_custom: false,
            button_hsv: button_seed.to_hsv(),
            button_hex_draft: button_seed.to_hex(),
            button_synced_rgb: [br, bg, bb],
            canvas_color_custom: false,
            canvas_hsv: canvas_seed.to_hsv(),
            canvas_hex_draft: canvas_seed.to_hex(),
            canvas_synced_rgb: [cr, cg, cb],
            error_message: None,
            restore_snapshot: None,
            return_to_theme_picker: false,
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

    pub(crate) fn current_toolbar_color(&self) -> Color {
        Color::from_hsv(
            self.toolbar_hsv[0],
            self.toolbar_hsv[1],
            self.toolbar_hsv[2],
            1.0,
        )
        .sanitized()
        .with_alpha(1.0)
    }

    pub(crate) fn current_background_color(&self) -> Color {
        Color::from_hsv(
            self.background_hsv[0],
            self.background_hsv[1],
            self.background_hsv[2],
            1.0,
        )
        .sanitized()
        .with_alpha(1.0)
    }

    pub(crate) fn current_icon_color(&self) -> Color {
        Color::from_hsv(self.icon_hsv[0], self.icon_hsv[1], self.icon_hsv[2], 1.0)
            .sanitized()
            .with_alpha(1.0)
    }

    pub(crate) fn current_button_color(&self) -> Color {
        Color::from_hsv(
            self.button_hsv[0],
            self.button_hsv[1],
            self.button_hsv[2],
            1.0,
        )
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
            toolbar_color: self
                .toolbar_color_custom
                .then(|| self.current_toolbar_color()),
            background_color: self
                .background_color_custom
                .then(|| self.current_background_color()),
            icon_color: Some(self.current_icon_color()),
            button_color: self
                .button_color_custom
                .then(|| self.current_button_color()),
            canvas_color: self
                .canvas_color_custom
                .then(|| self.current_canvas_color()),
        }
    }

    fn derived_toolbar_color(&self) -> Color {
        let cfg = InfiniteThemeConfig {
            toolbar_color: None,
            ..self.to_infinite_config()
        };
        let derived = Tokens::for_theme_with_infinite(self.base_theme, cfg).header_bg;
        Color::from_rgba8(derived.r(), derived.g(), derived.b(), 0xFF)
    }

    fn derived_background_color(&self) -> Color {
        let cfg = InfiniteThemeConfig {
            background_color: None,
            ..self.to_infinite_config()
        };
        let derived = Tokens::for_theme_with_infinite(self.base_theme, cfg).panel_bg;
        Color::from_rgba8(derived.r(), derived.g(), derived.b(), 0xFF)
    }

    fn derived_button_color(&self) -> Color {
        let cfg = InfiniteThemeConfig {
            button_color: None,
            ..self.to_infinite_config()
        };
        let derived = Tokens::for_theme_with_infinite(self.base_theme, cfg).primary_btn_bg;
        Color::from_rgba8(derived.r(), derived.g(), derived.b(), 0xFF)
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

    fn sync_toolbar_picker(&mut self, color: Color) {
        let clean = InfiniteThemeConfig::sanitize_custom_color(color);
        let [r, g, b, _] = clean.to_rgba8();
        self.toolbar_hsv = clean.to_hsv();
        self.toolbar_hex_draft = clean.to_hex();
        self.toolbar_synced_rgb = [r, g, b];
    }

    fn sync_background_picker(&mut self, color: Color) {
        let clean = InfiniteThemeConfig::sanitize_custom_color(color);
        let [r, g, b, _] = clean.to_rgba8();
        self.background_hsv = clean.to_hsv();
        self.background_hex_draft = clean.to_hex();
        self.background_synced_rgb = [r, g, b];
    }

    fn sync_icon_picker(&mut self, color: Color) {
        let clean = InfiniteThemeConfig::sanitize_custom_color(color);
        let [r, g, b, _] = clean.to_rgba8();
        self.icon_hsv = clean.to_hsv();
        self.icon_hex_draft = clean.to_hex();
        self.icon_synced_rgb = [r, g, b];
    }

    fn sync_button_picker(&mut self, color: Color) {
        let clean = InfiniteThemeConfig::sanitize_custom_color(color);
        let [r, g, b, _] = clean.to_rgba8();
        self.button_hsv = clean.to_hsv();
        self.button_hex_draft = clean.to_hex();
        self.button_synced_rgb = [r, g, b];
    }

    fn sync_canvas_picker(&mut self, color: Color) {
        let clean = InfiniteThemeConfig::sanitize_custom_color(color);
        let [r, g, b, _] = clean.to_rgba8();
        self.canvas_hsv = clean.to_hsv();
        self.canvas_hex_draft = clean.to_hex();
        self.canvas_synced_rgb = [r, g, b];
    }

    fn sync_derived_toolbar_if_auto(&mut self) {
        if !self.toolbar_color_custom {
            let derived = self.derived_toolbar_color();
            self.sync_toolbar_picker(derived);
        }
    }

    fn sync_derived_background_if_auto(&mut self) {
        if !self.background_color_custom {
            let derived = self.derived_background_color();
            self.sync_background_picker(derived);
        }
    }

    fn sync_derived_button_if_auto(&mut self) {
        if !self.button_color_custom {
            let derived = self.derived_button_color();
            self.sync_button_picker(derived);
        }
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
        // Always start new presets at full tint so changing UI Color updates the toolbar and
        // surfaces immediately even when launched from a neutral-chrome preset.
        tint_intensity: InfiniteThemeConfig::DEFAULT_TINT_INTENSITY,
        auto_contrast: prev_inf.auto_contrast,
        toolbar_color_custom: prev_inf.toolbar_color.is_some(),
        toolbar_color_edited: false,
        background_color_custom: prev_inf.background_color.is_some(),
        icon_color_touched: prev_inf.icon_color.is_some(),
        button_color_custom: prev_inf.button_color.is_some(),
        canvas_color_custom: prev_inf.canvas_color.is_some(),
        restore_snapshot: Some((prev_theme, prev_inf)),
        ..InfinitePresetEditorDraft::default()
    };
    draft.set_ui_color(seed_color);
    let seed_toolbar = prev_inf
        .toolbar_color
        .unwrap_or_else(|| draft.derived_toolbar_color());
    draft.sync_toolbar_picker(seed_toolbar);
    let seed_background = prev_inf
        .background_color
        .unwrap_or_else(|| draft.derived_background_color());
    draft.sync_background_picker(seed_background);
    draft.sync_icon_picker(seed_icon);
    let seed_button = prev_inf
        .button_color
        .unwrap_or_else(|| draft.derived_button_color());
    draft.sync_button_picker(seed_button);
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

/// Opens the new-preset editor from the Themes modal, returning to it on save or cancel.
pub(crate) fn open_new_from_picker(app: &mut PaperCraftApp) {
    open_new(app);
    app.view.infinite_preset_editor.return_to_theme_picker = true;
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
        toolbar_color_custom: clean.toolbar_color.is_some(),
        toolbar_color_edited: clean.toolbar_color.is_some(),
        background_color_custom: clean.background_color.is_some(),
        icon_color_touched: clean.icon_color.is_some(),
        button_color_custom: clean.button_color.is_some(),
        canvas_color_custom: clean.canvas_color.is_some(),
        restore_snapshot: Some((prev_theme, prev_inf)),
        ..InfinitePresetEditorDraft::default()
    };
    draft.set_ui_color(clean.color);
    let seed_toolbar = clean
        .toolbar_color
        .unwrap_or_else(|| draft.derived_toolbar_color());
    draft.sync_toolbar_picker(seed_toolbar);
    let seed_background = clean
        .background_color
        .unwrap_or_else(|| draft.derived_background_color());
    draft.sync_background_picker(seed_background);
    draft.sync_icon_picker(seed_icon);
    let seed_button = clean
        .button_color
        .unwrap_or_else(|| draft.derived_button_color());
    draft.sync_button_picker(seed_button);
    let seed_canvas = clean
        .canvas_color
        .unwrap_or_else(|| draft.derived_canvas_color());
    draft.sync_canvas_picker(seed_canvas);
    app.view.infinite_preset_editor = draft;
    apply_live_preview(app);
    crate::modal::open(app, crate::modal::ActiveModal::InfinitePresetEditor);
}

/// Opens the edit-preset editor from the Themes modal, returning to it on save or cancel.
pub(crate) fn open_edit_from_picker(app: &mut PaperCraftApp, preset: &InfiniteThemePreset) {
    if papercraft_doc::is_starter_infinite_preset_id(&preset.id) {
        return;
    }
    open_edit(app, preset);
    app.view.infinite_preset_editor.return_to_theme_picker = true;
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
    match prev_inf.toolbar_color {
        Some(c) => payload["infinite_toolbar_color"] = json!(c),
        None => payload["clear_infinite_toolbar_color"] = json!(true),
    }
    match prev_inf.background_color {
        Some(c) => payload["infinite_background_color"] = json!(c),
        None => payload["clear_infinite_background_color"] = json!(true),
    }
    match prev_inf.icon_color {
        Some(c) => payload["infinite_icon_color"] = json!(c),
        None => payload["clear_infinite_icon_color"] = json!(true),
    }
    match prev_inf.button_color {
        Some(c) => payload["infinite_button_color"] = json!(c),
        None => payload["clear_infinite_button_color"] = json!(true),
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
    if app.view.infinite_preset_editor.toolbar_color_custom {
        payload["infinite_toolbar_color"] =
            json!(app.view.infinite_preset_editor.current_toolbar_color());
    } else {
        payload["clear_infinite_toolbar_color"] = json!(true);
    }
    if app.view.infinite_preset_editor.background_color_custom {
        payload["infinite_background_color"] =
            json!(app.view.infinite_preset_editor.current_background_color());
    } else {
        payload["clear_infinite_background_color"] = json!(true);
    }
    if app.view.infinite_preset_editor.button_color_custom {
        payload["infinite_button_color"] =
            json!(app.view.infinite_preset_editor.current_button_color());
    } else {
        payload["clear_infinite_button_color"] = json!(true);
    }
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
    if draft.toolbar_color_custom {
        payload.insert(
            "toolbar_color".to_string(),
            json!(draft.current_toolbar_color()),
        );
    } else {
        payload.insert("clear_toolbar_color".to_string(), json!(true));
    }
    if draft.background_color_custom {
        payload.insert(
            "background_color".to_string(),
            json!(draft.current_background_color()),
        );
    } else {
        payload.insert("clear_background_color".to_string(), json!(true));
    }
    payload.insert("icon_color".to_string(), json!(icon_color));
    if draft.button_color_custom {
        payload.insert(
            "button_color".to_string(),
            json!(draft.current_button_color()),
        );
    } else {
        payload.insert("clear_button_color".to_string(), json!(true));
    }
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
                ui.label(RichText::new("Preset name").size(12.5).color(t.text));
                ui.add_space(4.0);
                if draw_name_input(
                    ui,
                    name_input_id,
                    left_w,
                    &mut app.view.infinite_preset_editor,
                    t,
                ) {
                    should_submit = true;
                }
            });
            ui.vertical(|ui| {
                ui.set_width(right_w);
                ui.label(RichText::new("Base mode").size(12.5).color(t.text));
                ui.add_space(4.0);
                if draw_base_mode_switch(ui, &mut app.view.infinite_preset_editor.base_theme, t) {
                    base_mode_changed = true;
                }
            });
        });
    } else {
        ui.label(RichText::new("Preset name").size(12.5).color(t.text));
        ui.add_space(4.0);
        let w = ui.available_width().max(120.0);
        if draw_name_input(
            ui,
            name_input_id,
            w,
            &mut app.view.infinite_preset_editor,
            t,
        ) {
            should_submit = true;
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Base mode").size(12.5).color(t.text));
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
            .sync_derived_toolbar_if_auto();
        app.view
            .infinite_preset_editor
            .sync_derived_background_if_auto();
        app.view
            .infinite_preset_editor
            .sync_derived_button_if_auto();
        app.view
            .infinite_preset_editor
            .sync_derived_canvas_if_auto();
        draft_changed = true;
    }

    ui.add_space(12.0);

    // Clean 6-tab switch: UI Color | Toolbar | Background | Icon Color | Buttons | Canvas
    let tab_options = [
        SwitchOption::new(
            Some(Icon::Palette),
            Some("UI Color"),
            "Choose the main studio color",
            true,
        ),
        SwitchOption::new(
            Some(Icon::PanelTop),
            Some("Toolbar"),
            "Pick the toolbar and tab strip color with automatic contrast between them",
            true,
        ),
        SwitchOption::new(
            Some(Icon::PanelLeft),
            Some("Background"),
            "Pick the background color for UI panels, sidebars, cards, and frames",
            true,
        ),
        SwitchOption::new(
            Some(Icon::Star),
            Some("Icon Color"),
            "Pick the color used for UI icons",
            true,
        ),
        SwitchOption::new(
            Some(Icon::CheckSquare),
            Some("Buttons"),
            "Pick the fill color for primary action buttons like New, Add Page, Save, and Sync",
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
        PresetEditorTab::Toolbar => 1,
        PresetEditorTab::Background => 2,
        PresetEditorTab::Icon => 3,
        PresetEditorTab::Buttons => 4,
        PresetEditorTab::Canvas => 5,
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
        Some(1) => app.view.infinite_preset_editor.active_tab = PresetEditorTab::Toolbar,
        Some(2) => app.view.infinite_preset_editor.active_tab = PresetEditorTab::Background,
        Some(3) => app.view.infinite_preset_editor.active_tab = PresetEditorTab::Icon,
        Some(4) => app.view.infinite_preset_editor.active_tab = PresetEditorTab::Buttons,
        Some(5) => app.view.infinite_preset_editor.active_tab = PresetEditorTab::Canvas,
        _ => {}
    }

    ui.add_space(10.0);

    section_frame(t).show(ui, |ui| {
        let tab_content_w = ui.available_width();
        ui.allocate_ui_with_layout(
            Vec2::new(tab_content_w, PRESET_TAB_CONTENT_HEIGHT),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                ui.set_width(tab_content_w);
                ui.set_min_height(PRESET_TAB_CONTENT_HEIGHT);
                let tab_key = app.view.infinite_preset_editor.active_tab as u8;
                let tab_order = tab_key as isize;
                let mut tab_changed = false;
                crate::modal::apply_subflow_motion(
                    app,
                    ui,
                    crate::modal::ActiveModal::InfinitePresetEditor,
                    tab_key,
                    tab_order,
                    |app, ui| {
                        tab_changed = match app.view.infinite_preset_editor.active_tab {
                            PresetEditorTab::Ui => {
                                render_ui_color_tab(ui, &mut app.view.infinite_preset_editor, t)
                            }
                            PresetEditorTab::Toolbar => render_toolbar_color_tab(
                                ui,
                                &mut app.view.infinite_preset_editor,
                                t,
                            ),
                            PresetEditorTab::Background => render_background_color_tab(
                                ui,
                                &mut app.view.infinite_preset_editor,
                                t,
                            ),
                            PresetEditorTab::Icon => {
                                render_icon_color_tab(ui, &mut app.view.infinite_preset_editor, t)
                            }
                            PresetEditorTab::Buttons => {
                                render_button_color_tab(ui, &mut app.view.infinite_preset_editor, t)
                            }
                            PresetEditorTab::Canvas => {
                                render_canvas_color_tab(ui, &mut app.view.infinite_preset_editor, t)
                            }
                        };
                    },
                );
                if tab_changed {
                    draft_changed = true;
                }
            },
        );
    });

    ui.add_space(10.0);
    let mut auto_contrast = app.view.infinite_preset_editor.auto_contrast;
    if crate::icons::toggle_switch_row_detailed(
        ui,
        "infinite_preset_auto_contrast_switch",
        crate::icons::ToggleSwitchRowSpec {
            label: "Auto-contrast",
            subtitle: Some(
                "Automatically keep icon, border, button, and accent contrast readable against the theme color.",
            ),
            tooltip: "Automatically keep icon, border, button, and accent contrast readable against the theme color.",
            enabled: true,
            min_height: 0.0,
        },
        &mut auto_contrast,
        t,
    )
    .changed()
    {
        app.view.infinite_preset_editor.auto_contrast = auto_contrast;
        app.view
            .infinite_preset_editor
            .sync_derived_toolbar_if_auto();
        app.view
            .infinite_preset_editor
            .sync_derived_background_if_auto();
        app.view
            .infinite_preset_editor
            .sync_derived_button_if_auto();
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

fn draw_tab_description(ui: &mut egui::Ui, text: &str, t: &Tokens) {
    ui.add(egui::Label::new(RichText::new(text).size(12.0).color(t.text_muted)).wrap());
    ui.add_space(8.0);
}

fn render_ui_color_tab(
    ui: &mut egui::Ui,
    draft: &mut InfinitePresetEditorDraft,
    t: &Tokens,
) -> bool {
    let mut changed = false;
    let ui_hex_id = ui.make_persistent_id("infinite_preset_modal_ui_hex");
    draw_tab_description(
        ui,
        "Sets the main studio color used for toolbars, tabs, sidebars, active highlights, and accents.",
        t,
    );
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
        COLOR_PICKER_HEIGHT,
        &mut draft.hsv,
        &mut draft.hex_draft,
        &mut draft.synced_rgb,
        t,
    )
    .is_some()
    {
        changed = true;
    }

    if changed {
        draft.tint_intensity = InfiniteThemeConfig::DEFAULT_TINT_INTENSITY;
        if !draft.toolbar_color_edited {
            draft.toolbar_color_custom = false;
        }
        draft.sync_derived_toolbar_if_auto();
        draft.sync_derived_background_if_auto();
        draft.sync_derived_button_if_auto();
        draft.sync_derived_canvas_if_auto();
    }
    changed
}

fn render_toolbar_color_tab(
    ui: &mut egui::Ui,
    draft: &mut InfinitePresetEditorDraft,
    t: &Tokens,
) -> bool {
    let mut changed = false;
    let tb_hex_id = ui.make_persistent_id("infinite_preset_modal_toolbar_hex");

    draw_tab_description(
        ui,
        "Sets the toolbar and tab strip color with automatic contrast so one stays lighter.",
        t,
    );

    let active_tb_col = draft.current_toolbar_color();
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
        for &(label, hex) in TOOLBAR_STARTER_COLORS {
            let Some(col) = Color::from_hex(hex) else {
                continue;
            };
            let selected = draft.toolbar_color_custom && same_rgb(active_tb_col, col);
            let tip = format!("{label} ({hex})");
            if swatch_square(ui, Vec2::splat(26.0), col, selected, &tip, t).clicked() {
                draft.sync_toolbar_picker(col);
                draft.toolbar_color_custom = true;
                draft.toolbar_color_edited = true;
                changed = true;
            }
        }
    });

    ui.add_space(10.0);
    let mut sv_hue_changed = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let sv_w = (ui.available_width() - 26.0).max(88.0);
        sv_hue_changed |= paint_sv_square_picker(
            ui,
            Vec2::new(sv_w, COLOR_PICKER_HEIGHT),
            &mut draft.toolbar_hsv,
            t,
        );
        sv_hue_changed |= paint_hue_bar_picker(
            ui,
            Vec2::new(18.0, COLOR_PICKER_HEIGHT),
            true,
            &mut draft.toolbar_hsv[0],
            t,
        );
    });
    if sv_hue_changed {
        let picked = Color::from_hsv(
            draft.toolbar_hsv[0],
            draft.toolbar_hsv[1],
            draft.toolbar_hsv[2],
            1.0,
        );
        let [r, g, b, _] = picked.to_rgba8();
        draft.toolbar_hex_draft = picked.to_hex();
        draft.toolbar_synced_rgb = [r, g, b];
        draft.toolbar_color_custom = true;
        draft.toolbar_color_edited = true;
        changed = true;
    }

    ui.add_space(7.0);
    ui.horizontal(|ui| {
        ui.set_height(26.0);
        ui.spacing_mut().item_spacing.x = 7.0;
        let swatch_now = Color::from_hsv(
            draft.toolbar_hsv[0],
            draft.toolbar_hsv[1],
            draft.toolbar_hsv[2],
            1.0,
        );
        let (swatch_rect, _) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::hover());
        ui.painter()
            .rect_filled(swatch_rect, CornerRadius::same(6), to_color32(swatch_now));
        ui.painter().rect_stroke(
            swatch_rect,
            CornerRadius::same(6),
            Stroke::new(1.0, t.border),
            StrokeKind::Inside,
        );

        crate::theme::studio_row_label(
            ui,
            RichText::new("Hex").size(12.0).color(t.text_muted),
            26.0,
        );
        let hex_out = crate::form_input::draw_text_input(
            ui,
            crate::form_input::FormInputSpec::compact(tb_hex_id, 94.0, "#000000")
                .height(crate::form_input::HEX_INPUT_HEIGHT)
                .monospace(true)
                .font_size(crate::form_input::MONO_INPUT_FONT_SIZE)
                .char_limit(7),
            &mut draft.toolbar_hex_draft,
            t,
        );
        if hex_out.changed
            && let Some(parsed) = Color::from_hex(draft.toolbar_hex_draft.trim())
        {
            let opaque = parsed.with_alpha(1.0);
            let [r, g, b, _] = opaque.to_rgba8();
            draft.toolbar_hsv = opaque.to_hsv();
            draft.toolbar_synced_rgb = [r, g, b];
            draft.toolbar_color_custom = true;
            draft.toolbar_color_edited = true;
            changed = true;
        }
        let hex_resp = hex_out.response;
        if hex_resp.lost_focus() {
            draft.toolbar_hex_draft = Color::from_hsv(
                draft.toolbar_hsv[0],
                draft.toolbar_hsv[1],
                draft.toolbar_hsv[2],
                1.0,
            )
            .to_hex();
        }
        if draft.toolbar_color_custom {
            let btn_label = "Use UI Color";
            let galley = ui.painter().layout_no_wrap(
                btn_label.to_string(),
                crate::theme::ui_button_font(11.5),
                t.text_muted,
            );
            let btn_size = Vec2::new((galley.size().x + 18.0).max(88.0), 24.0);
            let right_gap = (ui.available_width() - btn_size.x - 7.0).max(0.0);
            if right_gap > 0.0 {
                ui.add_space(right_gap);
            }
            let (btn_rect, reset_resp) = ui.allocate_exact_size(btn_size, Sense::click());
            let hov = crate::motion::hover_factor(
                ui.ctx(),
                reset_resp.id.with("hov"),
                reset_resp.hovered(),
            );
            let fill =
                crate::motion::lerp_color(t.secondary_btn_bg(), t.secondary_btn_hover_bg(), hov);
            let fg = crate::motion::lerp_color(t.text_muted, t.text, hov);
            ui.painter()
                .rect_filled(btn_rect, CornerRadius::same(7), fill);
            ui.painter().rect_stroke(
                btn_rect,
                CornerRadius::same(7),
                Stroke::new(1.0, t.control_border()),
                StrokeKind::Inside,
            );
            let text_pos = pos2(
                btn_rect.center().x - galley.size().x * 0.5,
                btn_rect.center().y - galley.size().y * 0.5,
            );
            ui.painter().galley(text_pos, galley, fg);
            if reset_resp
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text("Let the toolbar and tab strip follow the main UI Color again")
                .clicked()
            {
                draft.toolbar_color_custom = false;
                draft.toolbar_color_edited = false;
                draft.sync_derived_toolbar_if_auto();
                changed = true;
            }
        }
    });

    changed
}

fn render_background_color_tab(
    ui: &mut egui::Ui,
    draft: &mut InfinitePresetEditorDraft,
    t: &Tokens,
) -> bool {
    let mut changed = false;
    let bg_hex_id = ui.make_persistent_id("infinite_preset_modal_background_hex");

    draw_tab_description(
        ui,
        "Sets the background color of UI panels, sidebars, cards, and frames.",
        t,
    );

    let active_bg_col = draft.current_background_color();
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
        for &(label, hex) in BACKGROUND_STARTER_COLORS {
            let Some(col) = Color::from_hex(hex) else {
                continue;
            };
            let selected = draft.background_color_custom && same_rgb(active_bg_col, col);
            let tip = format!("{label} ({hex})");
            if swatch_square(ui, Vec2::splat(26.0), col, selected, &tip, t).clicked() {
                draft.sync_background_picker(col);
                draft.background_color_custom = true;
                changed = true;
            }
        }
    });

    ui.add_space(10.0);
    if draw_sv_hue_hex_picker(
        ui,
        bg_hex_id,
        COLOR_PICKER_HEIGHT,
        &mut draft.background_hsv,
        &mut draft.background_hex_draft,
        &mut draft.background_synced_rgb,
        t,
    )
    .is_some()
    {
        draft.background_color_custom = true;
        changed = true;
    }

    if changed {
        draft.sync_derived_button_if_auto();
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
    draw_tab_description(
        ui,
        "Sets the color used for toolbar, sidebar, and control icons across the studio.",
        t,
    );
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
        COLOR_PICKER_HEIGHT,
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

fn render_button_color_tab(
    ui: &mut egui::Ui,
    draft: &mut InfinitePresetEditorDraft,
    t: &Tokens,
) -> bool {
    let mut changed = false;
    let button_hex_id = ui.make_persistent_id("infinite_preset_modal_button_hex");

    draw_tab_description(
        ui,
        "Sets the fill color of primary buttons such as New, Add Page, Save, Sync, and Switch.",
        t,
    );

    let active_button_col = draft.current_button_color();
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
        for &(label, hex) in BUTTON_STARTER_COLORS {
            let Some(col) = Color::from_hex(hex) else {
                continue;
            };
            let selected = draft.button_color_custom && same_rgb(active_button_col, col);
            let tip = format!("{label} ({hex})");
            if swatch_square(ui, Vec2::splat(26.0), col, selected, &tip, t).clicked() {
                draft.sync_button_picker(col);
                draft.button_color_custom = true;
                changed = true;
            }
        }
    });

    ui.add_space(10.0);
    if draw_sv_hue_hex_picker(
        ui,
        button_hex_id,
        COLOR_PICKER_HEIGHT,
        &mut draft.button_hsv,
        &mut draft.button_hex_draft,
        &mut draft.button_synced_rgb,
        t,
    )
    .is_some()
    {
        draft.button_color_custom = true;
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

    draw_tab_description(
        ui,
        "Sets the background area outside the page sheet (paper and ink stay unchanged).",
        t,
    );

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
        COLOR_PICKER_HEIGHT,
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

    changed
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
    t: &Tokens,
) -> bool {
    let out = crate::form_input::draw_text_input(
        ui,
        crate::form_input::FormInputSpec::standard(id, width, "e.g. Indigo Dusk")
            .leading_icon(Some(Icon::Palette))
            .char_limit(MAX_INFINITE_PRESET_NAME_LEN),
        &mut draft.name,
        t,
    );
    if draft.focus_name_pending {
        out.response.request_focus();
        draft.focus_name_pending = false;
    }
    if out.changed {
        draft.error_message = None;
    }
    out.enter_pressed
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

    // Mini top tab strip bar (uses tab_strip_bg / tab_strip_fg; active tab merges into header_bg)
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
        preview.tab_strip_bg,
    );

    // Tab strip icons tinted with preview.tab_strip_fg
    let mut hx = header_rect.left() + 10.0;
    for icon in [Icon::Home, Icon::Folder] {
        let ir = Rect::from_center_size(pos2(hx + 6.0, header_rect.center().y), Vec2::splat(12.0));
        paint_icon(p, ir, icon, preview.tab_strip_fg);
        hx += 18.0;
    }

    // Active tab pill merges into the toolbar using preview.header_bg / preview.header_fg
    let tab_galley = p.layout_no_wrap(
        preset_label.to_string(),
        FontId::proportional(10.5),
        preview.header_fg,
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
        preview.header_bg,
    );
    p.with_clip_rect(tab_rect.shrink2(Vec2::new(6.0, 0.0)))
        .galley(
            pos2(
                tab_rect.left() + 9.0,
                tab_rect.center().y - tab_galley.size().y * 0.5,
            ),
            tab_galley,
            preview.header_fg,
        );

    // Right tab strip settings icon
    let gear_rect = Rect::from_center_size(
        pos2(header_rect.right() - 14.0, header_rect.center().y),
        Vec2::splat(12.0),
    );
    paint_icon(p, gear_rect, Icon::Settings, preview.tab_strip_fg);

    // Mini toolbar band bridging directly from the active tab
    let bar_h = 8.0;
    let bar_rect = Rect::from_min_max(
        pos2(rect.left(), header_rect.bottom()),
        pos2(rect.right(), header_rect.bottom() + bar_h),
    );
    p.rect_filled(bar_rect, CornerRadius::ZERO, preview.header_bg);

    // Mini left panel strip
    let body_top = bar_rect.bottom();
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
    p.rect_filled(cta_rect, CornerRadius::same(4), preview.primary_btn_bg);
    if cta_rect.width() >= 48.0 {
        let new_g = p.layout_no_wrap(
            "New".to_string(),
            FontId::proportional(9.5),
            preview.primary_btn_fg,
        );
        let icon_d = 9.0;
        let gap = 3.0;
        let start_x = cta_rect.center().x - (icon_d + gap + new_g.size().x) * 0.5;
        let plus_r = Rect::from_center_size(
            pos2(start_x + icon_d * 0.5, cta_rect.center().y),
            Vec2::splat(icon_d),
        );
        paint_icon(p, plus_r, Icon::Plus, preview.primary_btn_fg);
        p.galley(
            pos2(
                plus_r.right() + gap,
                cta_rect.center().y - new_g.size().y * 0.5,
            ),
            new_g,
            preview.primary_btn_fg,
        );
    } else {
        let check_r = Rect::from_center_size(cta_rect.center(), Vec2::splat(10.0));
        paint_icon(p, check_r, Icon::Check, preview.primary_btn_fg);
    }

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
        ui.set_height(crate::form_input::HEX_INPUT_HEIGHT);
        ui.spacing_mut().item_spacing.x = 7.0;
        let swatch_now = Color::from_hsv(hsv[0], hsv[1], hsv[2], 1.0);
        let (swatch_rect, _) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::hover());
        ui.painter()
            .rect_filled(swatch_rect, CornerRadius::same(6), to_color32(swatch_now));
        ui.painter().rect_stroke(
            swatch_rect,
            CornerRadius::same(6),
            Stroke::new(1.0, t.border),
            StrokeKind::Inside,
        );

        crate::theme::studio_row_label(
            ui,
            RichText::new("Hex").size(12.0).color(t.text_muted),
            26.0,
        );
        let hex_out = crate::form_input::draw_text_input(
            ui,
            crate::form_input::FormInputSpec::compact(hex_input_id, 94.0, "#000000")
                .height(crate::form_input::HEX_INPUT_HEIGHT)
                .monospace(true)
                .font_size(crate::form_input::MONO_INPUT_FONT_SIZE)
                .char_limit(7),
            hex_draft,
            t,
        );
        if hex_out.changed
            && let Some(parsed) = Color::from_hex(hex_draft.trim())
        {
            let opaque = parsed.with_alpha(1.0);
            let [r, g, b, _] = opaque.to_rgba8();
            *hsv = opaque.to_hsv();
            *synced_rgb = [r, g, b];
            picked_out = Some(opaque);
        }
        if hex_out.lost_focus {
            *hex_draft = Color::from_hsv(hsv[0], hsv[1], hsv[2], 1.0).to_hex();
        }
    });

    picked_out
}

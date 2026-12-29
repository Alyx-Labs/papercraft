//! Two-stage floating font picker supporting built-in fonts, persisted recent fonts,
//! and searchable alphabetical browsing of all installed OS system fonts.

use egui::{
    Color32, CornerRadius, FontFamily, FontId, Rect, Sense, Stroke, StrokeKind, Vec2, pos2,
};
use papercraft_doc::{TextFont, TextFontChoice, sanitize_font_family_name};
use serde_json::json;

use crate::icons::{Icon, paint_icon};
use crate::squircle::SquircleFrame;
use crate::theme::Tokens;
use crate::{FontPickerTarget, PaperCraftApp};

const QUICK_POPOVER_WIDTH: f32 = 232.0;
const QUICK_MAX_RECENT_SYSTEM_ROWS: usize = 4;
const BROWSER_WIDTH: f32 = 340.0;
const BROWSER_HEIGHT: f32 = 500.0;
const BROWSER_ROW_HEIGHT: f32 = 36.0;
const TRIGGER_MAX_WIDTH: f32 = 136.0;
const TRIGGER_MIN_WIDTH: f32 = 76.0;
const SEARCH_INPUT_ID: &str = "papercraft_font_browser_search_input";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GroupPos {
    Single,
    First,
    Middle,
    Last,
}

impl GroupPos {
    fn from_index(idx: usize, len: usize) -> Self {
        if len <= 1 {
            Self::Single
        } else if idx == 0 {
            Self::First
        } else if idx + 1 >= len {
            Self::Last
        } else {
            Self::Middle
        }
    }

    fn corner_radius(self, r: u8) -> CornerRadius {
        match self {
            Self::Single => CornerRadius::same(r),
            Self::First => CornerRadius {
                nw: r,
                ne: r,
                sw: 0,
                se: 0,
            },
            Self::Middle => CornerRadius::ZERO,
            Self::Last => CornerRadius {
                nw: 0,
                ne: 0,
                sw: r,
                se: r,
            },
        }
    }

    fn has_bottom_divider(self) -> bool {
        matches!(self, Self::First | Self::Middle)
    }
}

#[derive(Clone, Debug)]
enum FontBrowserRow {
    Header(&'static str),
    AlphaHeader(char),
    Item {
        choice: TextFontChoice,
        pos: GroupPos,
        installed: bool,
    },
    Notice(&'static str),
}

/// Resolves the user's persisted default text font into `(fallback_builtin, optional_system_family)`.
#[must_use]
pub(crate) fn resolved_default_text_font(
    prefs: &papercraft_doc::UserStudioConfig,
    catalog: &crate::system_fonts::SystemFontCatalog,
) -> (TextFont, Option<String>) {
    match prefs.default_text_font.sanitized() {
        TextFontChoice::BuiltIn(font) => (font, None),
        TextFontChoice::System(name) => {
            let fallback = if catalog.is_monospaced(&name) {
                TextFont::Monospace
            } else {
                TextFont::Sans
            };
            (fallback, Some(name))
        }
    }
}

/// Applies the user's persisted default text font to the inline text draft state.
pub(crate) fn apply_default_text_font_to_draft(app: &mut PaperCraftApp) {
    let (fallback, family) =
        resolved_default_text_font(&app.session.prefs, &app.system_fonts.catalog);
    app.view.text_font_draft = fallback;
    app.view.text_font_family_draft = family;
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct FontBrowserCacheKey {
    query_lower: String,
    catalog_ready_gen: u64,
    catalog_loading: bool,
    recents_snapshot_gen: u64,
}

/// Cached flat row model for the searchable font browser to avoid rebuilding every frame.
#[derive(Default)]
pub(crate) struct FontBrowserRowsCache {
    key: Option<FontBrowserCacheKey>,
    rows: Vec<FontBrowserRow>,
    #[cfg(test)]
    rebuild_count: usize,
}

fn ensure_browser_rows_cached(app: &mut PaperCraftApp, query_lower: &str) {
    let next_key = FontBrowserCacheKey {
        query_lower: query_lower.to_owned(),
        catalog_ready_gen: app.system_fonts.catalog.ready_gen(),
        catalog_loading: app.system_fonts.catalog.is_loading(),
        recents_snapshot_gen: app.view.font_browser_recents_gen,
    };
    if app.font_browser_rows.key.as_ref() == Some(&next_key) {
        return;
    }
    let rows = build_browser_rows(app, query_lower);
    app.font_browser_rows.key = Some(next_key);
    app.font_browser_rows.rows = rows;
    #[cfg(test)]
    {
        app.font_browser_rows.rebuild_count = app.font_browser_rows.rebuild_count.saturating_add(1);
    }
}

/// Applies a built-in or system font choice to either the active inline text draft
/// or the currently selected committed text box, remembering it as the default for new text
/// and recording system fonts in Recents.
pub(crate) fn apply_font_choice_to_target(
    app: &mut PaperCraftApp,
    target: FontPickerTarget,
    choice: TextFontChoice,
    ctx: &egui::Context,
) {
    let (fallback, family) = match &choice {
        TextFontChoice::BuiltIn(font) => {
            let _ = app
                .session
                .execute("text.setDefaultFont", &json!({ "font": font }));
            (*font, None)
        }
        TextFontChoice::System(raw) => {
            let Some(clean) = sanitize_font_family_name(raw) else {
                return;
            };
            let is_mono = app.system_fonts.catalog.is_monospaced(&clean);
            let fallback = if is_mono {
                TextFont::Monospace
            } else {
                TextFont::Sans
            };
            let _ = app.session.execute(
                "text.setDefaultFont",
                &json!({ "font_family": clean, "record_recent": true }),
            );
            app.request_system_fonts_async(ctx, std::slice::from_ref(&clean));
            ctx.request_repaint();
            (fallback, Some(clean))
        }
    };

    match target {
        FontPickerTarget::Draft => {
            let resolved_choice = match family {
                Some(ref name) => TextFontChoice::System(name.clone()),
                None => TextFontChoice::BuiltIn(fallback),
            };
            crate::toolbar::apply_draft_text_font_choice(app, fallback, resolved_choice);
            if app.view.text_editing {
                app.view.text_editor_needs_focus = true;
            }
        }
        FontPickerTarget::SelectedText(index) => {
            let mut params = json!({
                "index": index,
                "font": fallback,
                "clear_font_family": family.is_none(),
            });
            if let Some(ref name) = family {
                params["font_family"] = json!(name);
            }
            let _ = app.session.execute("text.update", &params);
        }
    }
}

fn active_font_for_target(app: &PaperCraftApp, target: FontPickerTarget) -> Option<TextFontChoice> {
    match target {
        FontPickerTarget::Draft => {
            let (_, start, end) = crate::toolbar::draft_text_range(app);
            let snapshot = crate::toolbar::draft_text_snapshot(app);
            snapshot.effective_font_choice_across(start, end)
        }
        FontPickerTarget::SelectedText(index) => app
            .session
            .doc
            .texts
            .get(index)
            .map(|item| item.as_ref().sanitized())
            .and_then(|item| item.effective_font_choice_across(0, item.text.len())),
    }
}

fn target_is_in_context(app: &PaperCraftApp, target: FontPickerTarget) -> bool {
    if app.session.is_read_only() {
        return false;
    }
    match target {
        FontPickerTarget::Draft => app.view.text_insert_mode || app.view.text_editing,
        FontPickerTarget::SelectedText(index) => {
            !app.view.text_insert_mode
                && !app.view.text_editing
                && app.view.selected_text == Some(index)
                && app.session.doc.texts.get(index).is_some()
        }
    }
}

/// Computes a compact pixel width for the font trigger button matching the label length.
#[must_use]
pub(crate) fn font_trigger_width(ui: &egui::Ui, label: &str) -> f32 {
    let galley =
        ui.painter()
            .layout_no_wrap(label.to_owned(), FontId::proportional(11.5), Color32::WHITE);
    (galley.size().x + 34.0).clamp(TRIGGER_MIN_WIDTH, TRIGGER_MAX_WIDTH)
}

/// Renders the compact font picker trigger pill used in both text-insert and selected-text trays.
pub(crate) fn show_font_picker_trigger(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    id_salt: egui::Id,
    label: &str,
    target: FontPickerTarget,
    t: &Tokens,
) {
    // Pre-warm the background OS font catalog so opening the picker is instant.
    app.system_fonts.catalog.ensure_catalog_started(ui.ctx());
    let width = font_trigger_width(ui, label);
    let active = (app.view.font_popover_open || app.view.font_browser_open)
        && app.view.font_picker_target == target;
    let (rect, resp) = ui.allocate_exact_size(
        Vec2::new(width, crate::toolbar::CONTEXT_TRAY_ROW_HEIGHT),
        Sense::click(),
    );
    let hovered = resp.hovered();
    let hover_t = crate::motion::hover_factor(ui.ctx(), id_salt.with("h"), hovered && !active);
    let select_t = crate::motion::select_factor(ui.ctx(), id_salt.with("s"), active);
    let field_hover =
        crate::motion::lerp_color(t.field_bg, t.text, if t.is_dark { 0.08 } else { 0.05 });
    let border_hover = crate::motion::lerp_color(t.border, t.text_muted, 0.35);
    let rest_bg = crate::motion::lerp_color(t.field_bg, field_hover, hover_t);
    let bg = crate::motion::lerp_color(rest_bg, t.accent_soft, select_t);
    let rest_border = crate::motion::lerp_color(t.border, border_hover, hover_t);
    let border = crate::motion::lerp_color(rest_border, t.accent, select_t);
    let fg = crate::motion::lerp_color(t.text, t.accent, select_t);
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(8), bg);
    p.rect_stroke(
        rect,
        CornerRadius::same(8),
        Stroke::new(1.0, border),
        StrokeKind::Inside,
    );

    let icon_rect = Rect::from_center_size(
        pos2(rect.right() - 12.0, rect.center().y),
        Vec2::splat(13.0),
    );
    paint_icon(p, icon_rect, Icon::ChevronDown, t.text_muted);

    let text_rect = Rect::from_min_max(
        pos2(rect.left() + 9.0, rect.top()),
        pos2(icon_rect.left() - 4.0, rect.bottom()),
    );
    let clipped_painter = p.with_clip_rect(text_rect);
    let truncated = truncate_label_for_width(&clipped_painter, label, text_rect.width());
    clipped_painter.text(
        pos2(text_rect.left(), rect.center().y),
        egui::Align2::LEFT_CENTER,
        truncated,
        FontId::proportional(11.5),
        fg,
    );

    let resp = resp.on_hover_text("Font — choose a built-in or system font for your text");
    if resp.clicked() {
        let same_target = app.view.font_picker_target == target;
        if (app.view.font_popover_open || app.view.font_browser_open) && same_target {
            app.view.font_popover_open = false;
            app.view.font_browser_open = false;
        } else {
            app.close_open_popovers();
            app.view.font_picker_target = target;
            app.view.font_popover_anchor = Some(resp.rect);
            app.view.font_popover_open = true;
            app.system_fonts.catalog.ensure_catalog_started(ui.ctx());
        }
        if app.view.text_editing {
            app.view.text_editor_needs_focus = true;
        }
    }
}

fn truncate_label_for_width(painter: &egui::Painter, label: &str, max_w: f32) -> String {
    let font = FontId::proportional(11.5);
    let full = painter.layout_no_wrap(label.to_owned(), font.clone(), Color32::WHITE);
    if full.size().x <= max_w {
        return label.to_owned();
    }
    let ellipsis = "…";
    let chars: Vec<char> = label.chars().collect();
    let mut lo = 0usize;
    let mut hi = chars.len();
    let mut best = 0usize;
    while lo <= hi {
        let mid = lo + (hi - lo) / 2;
        if mid == 0 {
            lo = 1;
            continue;
        }
        let mut candidate: String = chars.iter().take(mid).collect();
        candidate.push_str(ellipsis);
        let w = painter
            .layout_no_wrap(candidate, font.clone(), Color32::WHITE)
            .size()
            .x;
        if w <= max_w {
            best = mid;
            lo = mid.saturating_add(1);
        } else {
            let Some(next_hi) = mid.checked_sub(1) else {
                break;
            };
            hi = next_hi;
        }
    }
    if best == 0 {
        ellipsis.to_owned()
    } else {
        let mut out: String = chars.iter().take(best).collect();
        out.push_str(ellipsis);
        out
    }
}

fn collect_quick_recent_system_fonts(
    active: Option<&TextFontChoice>,
    recents: &[String],
) -> Vec<String> {
    let mut out = Vec::with_capacity(QUICK_MAX_RECENT_SYSTEM_ROWS);
    if let Some(TextFontChoice::System(name)) = active
        && let Some(clean) = sanitize_font_family_name(name)
    {
        out.push(clean);
    }
    for raw in recents {
        if out.len() >= QUICK_MAX_RECENT_SYSTEM_ROWS {
            break;
        }
        let Some(clean) = sanitize_font_family_name(raw) else {
            continue;
        };
        if out.iter().any(|prev| prev.eq_ignore_ascii_case(&clean)) {
            continue;
        }
        out.push(clean);
    }
    out
}

fn paint_font_row_background(
    ui: &egui::Ui,
    id: egui::Id,
    rect: Rect,
    pos: GroupPos,
    hovered: bool,
    selected: bool,
    t: &Tokens,
) {
    let hover_t = crate::motion::hover_factor(ui.ctx(), id, hovered);
    let base = if selected { t.accent_soft } else { t.field_bg };
    let field_hover =
        crate::motion::lerp_color(t.field_bg, t.text, if t.is_dark { 0.08 } else { 0.05 });
    let fill = crate::motion::lerp_color(
        base,
        field_hover,
        hover_t * if selected { 0.35 } else { 1.0 },
    );
    let radius = pos.corner_radius(11);
    let p = ui.painter();
    p.rect_filled(rect, radius, fill);
    if pos.has_bottom_divider() {
        p.line_segment(
            [
                pos2(rect.left() + 12.0, rect.bottom() - 0.5),
                pos2(rect.right() - 12.0, rect.bottom() - 0.5),
            ],
            Stroke::new(1.0, t.border.gamma_multiply(0.65)),
        );
    }
}

struct FontRowSpec<'a> {
    id: egui::Id,
    row_w: f32,
    choice: &'a TextFontChoice,
    selected: bool,
    installed: bool,
    pos: GroupPos,
}

fn paint_choice_row(
    ui: &mut egui::Ui,
    spec: FontRowSpec<'_>,
    previews: &mut crate::system_fonts::FontPreviewCache,
    t: &Tokens,
) -> egui::Response {
    let (rect, resp) =
        ui.allocate_exact_size(Vec2::new(spec.row_w, BROWSER_ROW_HEIGHT), Sense::click());
    paint_font_row_background(
        ui,
        spec.id,
        rect,
        spec.pos,
        resp.hovered(),
        spec.selected,
        t,
    );

    let right_pad = if spec.selected { 30.0 } else { 12.0 };
    let badge_w = if !spec.installed && matches!(spec.choice, TextFontChoice::System(_)) {
        74.0
    } else {
        0.0
    };
    let label_rect = Rect::from_min_max(
        pos2(rect.left() + 12.0, rect.top() + 3.0),
        pos2(
            (rect.right() - right_pad - badge_w).max(rect.left() + 24.0),
            rect.bottom() - 3.0,
        ),
    );
    let fg = if spec.selected { t.accent } else { t.text };

    match spec.choice {
        TextFontChoice::BuiltIn(TextFont::Sans) => {
            ui.painter().text(
                label_rect.left_center(),
                egui::Align2::LEFT_CENTER,
                "Sans",
                FontId::new(14.0, FontFamily::Name("RichSansRegular".into())),
                fg,
            );
        }
        TextFontChoice::BuiltIn(TextFont::Monospace) => {
            ui.painter().text(
                label_rect.left_center(),
                egui::Align2::LEFT_CENTER,
                "Monospace",
                FontId::new(13.0, FontFamily::Monospace),
                fg,
            );
        }
        TextFontChoice::System(name) => {
            previews.paint_font_preview_row_label(ui, name, label_rect, fg, 14.5);
        }
    }

    if badge_w > 0.0 {
        let badge_pos = pos2(rect.right() - right_pad - 2.0, rect.center().y);
        ui.painter().text(
            badge_pos,
            egui::Align2::RIGHT_CENTER,
            "Not installed",
            FontId::proportional(10.0),
            t.text_muted,
        );
    }

    if spec.selected {
        let chk_rect = Rect::from_center_size(
            pos2(rect.right() - 16.0, rect.center().y),
            Vec2::splat(15.0),
        );
        paint_icon(ui.painter(), chk_rect, Icon::Check, t.accent);
    }
    resp
}

fn paint_more_fonts_button(
    ui: &mut egui::Ui,
    id: egui::Id,
    row_w: f32,
    t: &Tokens,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(row_w, 34.0), Sense::click());
    paint_font_row_background(ui, id, rect, GroupPos::Single, resp.hovered(), false, t);
    ui.painter().text(
        pos2(rect.left() + 12.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        "More Fonts...",
        FontId::proportional(13.0),
        t.text,
    );
    let chev_rect = Rect::from_center_size(
        pos2(rect.right() - 15.0, rect.center().y),
        Vec2::splat(14.0),
    );
    paint_icon(ui.painter(), chev_rect, Icon::NextPage, t.text_muted);
    resp
}

/// Renders the compact quick font popover anchored beneath/above the Font trigger button.
pub(crate) fn show_font_popover(app: &mut PaperCraftApp, ui: &mut egui::Ui) {
    let ctx = ui.ctx().clone();
    let area_id = ui.make_persistent_id("papercraft_font_quick_popover");
    let target = app.view.font_picker_target;
    let mut open = app.view.font_popover_open;
    if open && !target_is_in_context(app, target) {
        app.view.font_popover_open = false;
        open = false;
    }
    if open && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        app.view.font_popover_open = false;
        if app.view.text_editing {
            app.view.text_editor_needs_focus = true;
        }
        open = false;
    }

    let pop_frame = crate::motion::step_popover_transition(&ctx, area_id, open);
    if !pop_frame.visible {
        return;
    }

    let t = Tokens::for_prefs(&app.session.prefs);
    let active_choice = active_font_for_target(app, target);
    let quick_recents =
        collect_quick_recent_system_fonts(active_choice.as_ref(), &app.session.prefs.recent_fonts);
    let viewport = crate::safe_viewport_rect(app, &ctx);
    let pop_w = QUICK_POPOVER_WIDTH.min((viewport.width() - 16.0).max(180.0));
    let inner_w = (pop_w - 20.0).max(160.0);
    let h_id = ui.make_persistent_id("papercraft_font_quick_popover_h");
    let est_h = ctx
        .data(|d| d.get_temp::<f32>(h_id))
        .filter(|h| h.is_finite() && *h > 40.0)
        .unwrap_or(180.0);
    let anchor = app.view.font_popover_anchor;
    let pop_pos = crate::toolbar::popover_anchor_pos(
        viewport,
        anchor,
        Vec2::new(pop_w, est_h),
        app.session.prefs.toolbar_position,
    );
    let settle_dir = match app.session.prefs.toolbar_position {
        papercraft_doc::ToolbarPosition::Bottom => -1.0,
        _ => 1.0,
    };
    let render_pos = pos2(pop_pos.x, pop_pos.y + pop_frame.settle_offset_y(settle_dir));

    let mut chosen: Option<TextFontChoice> = None;
    let mut open_browser = false;

    let area_resp = egui::Area::new(area_id)
        .order(egui::Order::Foreground)
        .fixed_pos(render_pos)
        .default_size(Vec2::new(pop_w, 160.0))
        .constrain_to(viewport.shrink(6.0))
        .interactable(pop_frame.interactive)
        .fade_in(false)
        .show(&ctx, |ui| {
            ui.multiply_opacity(pop_frame.opacity);
            if !pop_frame.interactive {
                ui.disable();
            }
            SquircleFrame::new()
                .fill(t.panel_bg)
                .stroke(Stroke::new(1.0, t.surface_rim()))
                .corner_radius(16)
                .shadow(t.popover_shadow())
                .inner_margin(egui::Margin::same(10))
                .show(ui, |ui| {
                    ui.set_width(inner_w);
                    ui.spacing_mut().item_spacing.y = 0.0;

                    if !quick_recents.is_empty() {
                        for (idx, fam) in quick_recents.iter().enumerate() {
                            let choice = TextFontChoice::System(fam.clone());
                            let selected = active_choice
                                .as_ref()
                                .is_some_and(|c| c.same_choice(&choice));
                            let installed = app.system_fonts.catalog.is_installed(fam);
                            let resp = paint_choice_row(
                                ui,
                                FontRowSpec {
                                    id: area_id.with(("recent", idx, fam)),
                                    row_w: inner_w,
                                    choice: &choice,
                                    selected,
                                    installed,
                                    pos: GroupPos::from_index(idx, quick_recents.len()),
                                },
                                &mut app.system_fonts.previews,
                                &t,
                            );
                            if resp.clicked() {
                                chosen = Some(choice);
                            }
                        }
                        ui.add_space(8.0);
                    }

                    for (idx, builtin) in TextFont::ALL.iter().enumerate() {
                        let choice = TextFontChoice::BuiltIn(*builtin);
                        let selected = active_choice
                            .as_ref()
                            .is_some_and(|c| c.same_choice(&choice));
                        let resp = paint_choice_row(
                            ui,
                            FontRowSpec {
                                id: area_id.with(("builtin", idx)),
                                row_w: inner_w,
                                choice: &choice,
                                selected,
                                installed: true,
                                pos: GroupPos::from_index(idx, TextFont::ALL.len()),
                            },
                            &mut app.system_fonts.previews,
                            &t,
                        );
                        if resp.clicked() {
                            chosen = Some(choice);
                        }
                    }

                    ui.add_space(8.0);
                    if paint_more_fonts_button(ui, area_id.with("more_fonts"), inner_w, &t)
                        .clicked()
                    {
                        open_browser = true;
                    }
                });
        });

    let measured_h = area_resp.response.rect.height();
    if measured_h.is_finite() && measured_h > 40.0 && (measured_h - est_h).abs() > 1.0 {
        ctx.data_mut(|d| d.insert_temp(h_id, measured_h));
        ctx.request_repaint();
    }

    if !pop_frame.interactive {
        return;
    }

    if let Some(choice) = chosen {
        apply_font_choice_to_target(app, target, choice, &ctx);
        app.view.font_popover_open = false;
        return;
    }

    if open_browser {
        app.view.font_popover_open = false;
        app.view.font_browser_open = true;
        app.view.font_browser_anchor = app.view.font_popover_anchor;
        app.view.font_browser_search.clear();
        app.view.font_browser_recents_snapshot = app.session.prefs.recent_fonts.clone();
        app.view.font_browser_recents_gen = app.view.font_browser_recents_gen.wrapping_add(1);
        app.view.font_browser_focus_search = !app.view.touch_ergonomics_active;
        app.system_fonts.catalog.ensure_catalog_started(&ctx);
        crate::mark_text_edit_programmatically_mutated(&ctx);
        ctx.request_repaint();
        return;
    }

    if crate::toolbar::pressed_outside_popover(&ctx, area_resp.response.rect, anchor) {
        app.view.font_popover_open = false;
    }
}

fn alpha_bucket(name: &str) -> char {
    match name.chars().next().map(|c| c.to_ascii_uppercase()) {
        Some(c) if c.is_ascii_alphabetic() => c,
        _ => '#',
    }
}

fn build_browser_rows(app: &PaperCraftApp, query_lower: &str) -> Vec<FontBrowserRow> {
    let mut rows = Vec::new();
    let matches_query =
        |name: &str| query_lower.is_empty() || name.to_ascii_lowercase().contains(query_lower);

    let builtins: Vec<TextFont> = TextFont::ALL
        .iter()
        .copied()
        .filter(|f| matches_query(f.label()))
        .collect();
    if !builtins.is_empty() {
        rows.push(FontBrowserRow::Header("Built-in"));
        for (idx, font) in builtins.iter().enumerate() {
            rows.push(FontBrowserRow::Item {
                choice: TextFontChoice::BuiltIn(*font),
                pos: GroupPos::from_index(idx, builtins.len()),
                installed: true,
            });
        }
    }

    let recents: Vec<String> = app
        .view
        .font_browser_recents_snapshot
        .iter()
        .filter(|name| matches_query(name))
        .cloned()
        .collect();
    if !recents.is_empty() {
        rows.push(FontBrowserRow::Header("Recents"));
        for (idx, name) in recents.iter().enumerate() {
            let installed = app.system_fonts.catalog.is_installed(name);
            rows.push(FontBrowserRow::Item {
                choice: TextFontChoice::System(name.clone()),
                pos: GroupPos::from_index(idx, recents.len()),
                installed,
            });
        }
    }

    if app.system_fonts.catalog.is_loading() {
        rows.push(FontBrowserRow::Header("System Fonts"));
        rows.push(FontBrowserRow::Notice("Scanning installed system fonts..."));
        return rows;
    }

    let families = app.system_fonts.catalog.families();
    let names_lower = app.system_fonts.catalog.names_lower();
    if families.is_empty() {
        rows.push(FontBrowserRow::Header("System Fonts"));
        let msg = if cfg!(target_arch = "wasm32") {
            "System fonts are available automatically in the Desktop and Android apps."
        } else {
            "No system fonts were detected on this device."
        };
        rows.push(FontBrowserRow::Notice(msg));
        return rows;
    }

    let filtered: Vec<&str> = families
        .iter()
        .enumerate()
        .filter(|(idx, f)| {
            query_lower.is_empty()
                || names_lower.get(*idx).map_or_else(
                    || f.name.to_ascii_lowercase().contains(query_lower),
                    |low| low.contains(query_lower),
                )
        })
        .map(|(_, f)| f.name.as_str())
        .collect();
    if filtered.is_empty() {
        if builtins.is_empty() && recents.is_empty() {
            rows.push(FontBrowserRow::Notice("No matching fonts found."));
        }
        return rows;
    }

    let mut idx = 0usize;
    while idx < filtered.len() {
        let bucket = alpha_bucket(filtered[idx]);
        let start = idx;
        while idx < filtered.len() && alpha_bucket(filtered[idx]) == bucket {
            idx += 1;
        }
        let group = &filtered[start..idx];
        rows.push(FontBrowserRow::AlphaHeader(bucket));
        for (offset, name) in group.iter().enumerate() {
            rows.push(FontBrowserRow::Item {
                choice: TextFontChoice::System((*name).to_string()),
                pos: GroupPos::from_index(offset, group.len()),
                installed: true,
            });
        }
    }
    rows
}

fn handle_browser_escape(app: &mut PaperCraftApp, ctx: &egui::Context) -> bool {
    if !ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        return false;
    }
    let search_id = egui::Id::unique(SEARCH_INPUT_ID);
    if !app.view.font_browser_search.is_empty() && ctx.memory(|m| m.has_focus(search_id)) {
        app.view.font_browser_search.clear();
        crate::mark_text_edit_programmatically_mutated(ctx);
        return false;
    }
    app.view.font_browser_open = false;
    if app.view.text_editing {
        app.view.text_editor_needs_focus = true;
    }
    true
}

fn render_browser_header(ui: &mut egui::Ui, t: &Tokens) -> bool {
    let mut close_clicked = false;
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            ui.label(
                egui::RichText::new("Choose Font")
                    .size(15.5)
                    .strong()
                    .color(t.text),
            );
            ui.label(
                egui::RichText::new("Pick any installed system font or revisit recent ones.")
                    .size(11.0)
                    .color(t.text_muted),
            );
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::TOP), |ui| {
            let (rect, resp) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::click());
            let fill = if resp.hovered() {
                crate::motion::lerp_color(t.field_bg, t.text, if t.is_dark { 0.08 } else { 0.05 })
            } else {
                t.field_bg
            };
            ui.painter().circle_filled(rect.center(), 14.0, fill);
            paint_icon(
                ui.painter(),
                Rect::from_center_size(rect.center(), Vec2::splat(14.0)),
                Icon::Close,
                t.text_muted,
            );
            if resp.on_hover_text("Close font picker").clicked() {
                close_clicked = true;
            }
        });
    });
    close_clicked
}

fn render_browser_search_bar(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    let search_id = egui::Id::unique(SEARCH_INPUT_ID);
    let has_focus = ui.ctx().memory(|m| m.has_focus(search_id));
    let focus_t = crate::motion::hover_factor(ui.ctx(), search_id.with("focus_t"), has_focus);
    let stroke = if focus_t > 0.01 {
        Stroke::new(1.5, t.accent.gamma_multiply(focus_t))
    } else {
        Stroke::NONE
    };
    SquircleFrame::new()
        .fill(t.segmented_track_bg())
        .stroke(stroke)
        .corner_radius(10)
        .inner_margin(egui::Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let (icon_rect, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
                paint_icon(ui.painter(), icon_rect, Icon::Search, t.text_muted);
                let has_text = !app.view.font_browser_search.is_empty();
                let edit_w = (ui.available_width() - if has_text { 22.0 } else { 2.0 }).max(40.0);
                let resp = ui.add_sized(
                    Vec2::new(edit_w, 20.0),
                    egui::TextEdit::singleline(&mut app.view.font_browser_search)
                        .id(search_id)
                        .frame(egui::Frame::NONE)
                        .hint_text("Search fonts..."),
                );
                if app.view.font_browser_focus_search {
                    resp.request_focus();
                    app.view.font_browser_focus_search = false;
                }
                crate::record_text_edit_snapshot(
                    ui.ctx(),
                    &resp,
                    &app.view.font_browser_search,
                    false,
                    false,
                );
                if has_text {
                    let (clr_rect, clr_resp) =
                        ui.allocate_exact_size(Vec2::splat(18.0), Sense::click());
                    paint_icon(
                        ui.painter(),
                        Rect::from_center_size(clr_rect.center(), Vec2::splat(12.0)),
                        Icon::Close,
                        t.text_muted,
                    );
                    if clr_resp.on_hover_text("Clear search").clicked() {
                        app.view.font_browser_search.clear();
                        crate::mark_text_edit_programmatically_mutated(ui.ctx());
                        resp.request_focus();
                    }
                }
            });
        });
}

/// Renders the searchable, virtualized `Choose Font` browser popover.
pub(crate) fn show_font_browser_popover(app: &mut PaperCraftApp, ui: &mut egui::Ui) {
    let ctx = ui.ctx().clone();
    let area_id = ui.make_persistent_id("papercraft_font_browser_popover");
    let target = app.view.font_picker_target;
    let mut open = app.view.font_browser_open;
    if open && !target_is_in_context(app, target) {
        app.view.font_browser_open = false;
        open = false;
    }
    if open && handle_browser_escape(app, &ctx) {
        open = false;
    }

    let pop_frame = crate::motion::step_popover_transition(&ctx, area_id, open);
    if !pop_frame.visible {
        return;
    }

    let t = Tokens::for_prefs(&app.session.prefs);
    let active_choice = active_font_for_target(app, target);
    let viewport = crate::safe_viewport_rect(app, &ctx);
    let pop_w = BROWSER_WIDTH.min((viewport.width() - 16.0).max(240.0));
    let pop_h = BROWSER_HEIGHT.min((viewport.height() - 24.0).max(220.0));
    let inner_w = (pop_w - 28.0).max(200.0);
    let anchor = app
        .view
        .font_browser_anchor
        .or(app.view.font_popover_anchor);
    let pop_pos = crate::toolbar::popover_anchor_pos(
        viewport,
        anchor,
        Vec2::new(pop_w, pop_h),
        app.session.prefs.toolbar_position,
    );
    let settle_dir = match app.session.prefs.toolbar_position {
        papercraft_doc::ToolbarPosition::Bottom => -1.0,
        _ => 1.0,
    };
    let render_pos = pos2(pop_pos.x, pop_pos.y + pop_frame.settle_offset_y(settle_dir));

    let mut close_clicked = false;
    let mut chosen: Option<TextFontChoice> = None;

    let area_resp = egui::Area::new(area_id)
        .order(egui::Order::Foreground)
        .fixed_pos(render_pos)
        .default_size(Vec2::new(pop_w, pop_h))
        .constrain_to(viewport.shrink(6.0))
        .interactable(pop_frame.interactive)
        .fade_in(false)
        .show(&ctx, |ui| {
            ui.multiply_opacity(pop_frame.opacity);
            if !pop_frame.interactive {
                ui.disable();
            }
            SquircleFrame::new()
                .fill(t.panel_bg)
                .stroke(Stroke::new(1.0, t.surface_rim()))
                .corner_radius(18)
                .shadow(t.modal_shadow())
                .inner_margin(egui::Margin::same(14))
                .show(ui, |ui| {
                    ui.set_width(inner_w);
                    ui.set_min_height((pop_h - 28.0).max(160.0));
                    ui.set_max_height((pop_h - 28.0).max(160.0));

                    if render_browser_header(ui, &t) {
                        close_clicked = true;
                    }
                    ui.add_space(10.0);
                    render_browser_search_bar(app, ui, &t);
                    ui.add_space(10.0);

                    let query_lower = app.view.font_browser_search.trim().to_ascii_lowercase();
                    ensure_browser_rows_cached(app, &query_lower);
                    let scroll_h = ui.available_height().max(80.0);
                    let rows = &app.font_browser_rows.rows;
                    let previews = &mut app.system_fonts.previews;
                    let font_scroll_id = ui.make_persistent_id("papercraft_font_browser_scroll");
                    let pending_y = crate::scrollbar::take_pending_offset(ui.ctx(), font_scroll_id);
                    let mut area = egui::ScrollArea::vertical()
                        .id_salt("papercraft_font_browser_scroll")
                        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                        .auto_shrink([false, false])
                        .max_height(scroll_h);
                    if let Some(y) = pending_y {
                        area = area.vertical_scroll_offset(y).animated(false);
                    }
                    let scroll_out =
                        area.show_rows(ui, BROWSER_ROW_HEIGHT, rows.len(), |ui, range| {
                            ui.spacing_mut().item_spacing.y = 0.0;
                            let row_w = ui.available_width().max(120.0);
                            for row_idx in range {
                                match &rows[row_idx] {
                                    FontBrowserRow::Header(title) => {
                                        let (r, _) = ui.allocate_exact_size(
                                            Vec2::new(row_w, BROWSER_ROW_HEIGHT),
                                            Sense::hover(),
                                        );
                                        ui.painter().text(
                                            pos2(r.left() + 4.0, r.bottom() - 8.0),
                                            egui::Align2::LEFT_BOTTOM,
                                            *title,
                                            FontId::proportional(11.5),
                                            t.text_muted,
                                        );
                                    }
                                    FontBrowserRow::AlphaHeader(ch) => {
                                        let (r, _) = ui.allocate_exact_size(
                                            Vec2::new(row_w, BROWSER_ROW_HEIGHT),
                                            Sense::hover(),
                                        );
                                        ui.painter().text(
                                            pos2(r.left() + 4.0, r.bottom() - 8.0),
                                            egui::Align2::LEFT_BOTTOM,
                                            ch.to_string(),
                                            FontId::proportional(12.0),
                                            t.text_muted,
                                        );
                                    }
                                    FontBrowserRow::Notice(msg) => {
                                        let (r, _) = ui.allocate_exact_size(
                                            Vec2::new(row_w, BROWSER_ROW_HEIGHT),
                                            Sense::hover(),
                                        );
                                        ui.painter().text(
                                            pos2(r.left() + 8.0, r.center().y),
                                            egui::Align2::LEFT_CENTER,
                                            *msg,
                                            FontId::proportional(11.5),
                                            t.text_muted,
                                        );
                                    }
                                    FontBrowserRow::Item {
                                        choice,
                                        pos,
                                        installed,
                                    } => {
                                        let selected = active_choice
                                            .as_ref()
                                            .is_some_and(|c| c.same_choice(choice));
                                        let resp = paint_choice_row(
                                            ui,
                                            FontRowSpec {
                                                id: area_id.with(("row", row_idx)),
                                                row_w,
                                                choice,
                                                selected,
                                                installed: *installed,
                                                pos: *pos,
                                            },
                                            previews,
                                            &t,
                                        );
                                        if resp.clicked() {
                                            chosen = Some(choice.clone());
                                        }
                                    }
                                }
                            }
                        });
                    if scroll_out.inner_rect.width() >= 24.0 {
                        let rail_right = scroll_out.inner_rect.right() + 9.0;
                        let rail_top = scroll_out.inner_rect.top() + 2.0;
                        let rail_bottom = (scroll_out.inner_rect.bottom() - 2.0).max(rail_top);
                        let rail_rect = Rect::from_min_max(
                            pos2(rail_right - 12.0, rail_top),
                            pos2(rail_right, rail_bottom),
                        );
                        crate::scrollbar::attach_vertical_slim(
                            ui,
                            app,
                            &scroll_out,
                            rail_rect,
                            1.5,
                            pop_frame.interactive,
                            &t,
                        );
                    }
                });
        });

    if !pop_frame.interactive {
        return;
    }

    if let Some(choice) = chosen {
        apply_font_choice_to_target(app, target, choice, &ctx);
        if app.is_compact_phone() {
            app.view.font_browser_open = false;
        }
        return;
    }

    if close_clicked
        || crate::toolbar::pressed_outside_popover(&ctx, area_resp.response.rect, anchor)
    {
        app.view.font_browser_open = false;
        if app.view.text_editing {
            app.view.text_editor_needs_focus = true;
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn find_label(shapes: &[egui::epaint::ClippedShape], needle: &str) -> Option<egui::Pos2> {
        for cs in shapes {
            if let egui::Shape::Text(ts) = &cs.shape
                && ts.galley.job.text.contains(needle)
            {
                return Some(ts.pos + ts.galley.size() * 0.5);
            }
        }
        None
    }

    fn run_frame(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        time: &mut f64,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        *time += 0.05;
        let mut raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                pos2(0.0, 0.0),
                Vec2::new(1280.0, 800.0),
            )),
            time: Some(*time),
            predicted_dt: 1.0 / 60.0,
            events,
            ..Default::default()
        };
        raw.viewports
            .entry(egui::ViewportId::ROOT)
            .or_default()
            .native_pixels_per_point = Some(1.0);
        ctx.run_ui(raw, |ui| {
            app.show_ui(ui);
        })
    }

    fn settle_frames(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        time: &mut f64,
        count: usize,
    ) -> egui::FullOutput {
        let mut last = run_frame(ctx, app, time, Vec::new());
        for _ in 1..count {
            last.drop_without_applying_deltas();
            last = run_frame(ctx, app, time, Vec::new());
        }
        last
    }

    fn click_pos(ctx: &egui::Context, app: &mut PaperCraftApp, time: &mut f64, pos: egui::Pos2) {
        run_frame(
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
        )
        .drop_without_applying_deltas();
        run_frame(
            ctx,
            app,
            time,
            vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        )
        .drop_without_applying_deltas();
    }

    #[test]
    fn quick_popover_opens_more_fonts_browser_and_records_recent_system_font() {
        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
        app.view.text_insert_mode = true;
        let mut time = 0.0;

        let out0 = settle_frames(&ctx, &mut app, &mut time, 4);
        let trigger = find_label(&out0.shapes, "Sans").expect("font trigger pill");
        out0.drop_without_applying_deltas();

        click_pos(&ctx, &mut app, &mut time, trigger);
        assert!(app.view.font_popover_open);
        let out_pop = settle_frames(&ctx, &mut app, &mut time, 6);
        let more_pos = find_label(&out_pop.shapes, "More Fonts...").expect("More Fonts... button");
        assert!(find_label(&out_pop.shapes, "Monospace").is_some());
        out_pop.drop_without_applying_deltas();

        click_pos(&ctx, &mut app, &mut time, more_pos);
        assert!(!app.view.font_popover_open);
        assert!(app.view.font_browser_open);
        let out_browser = settle_frames(&ctx, &mut app, &mut time, 6);
        assert!(find_label(&out_browser.shapes, "Choose Font").is_some());
        out_browser.drop_without_applying_deltas();

        // Pick a real installed system font on native hosts and verify recent tracking + fallback safety.
        let families = papercraft_engine::list_system_font_families();
        if let Some(first) = families.first() {
            apply_font_choice_to_target(
                &mut app,
                FontPickerTarget::Draft,
                TextFontChoice::System(first.name.clone()),
                &ctx,
            );
            assert_eq!(
                app.view.text_font_family_draft.as_deref(),
                Some(first.name.as_str())
            );
            assert_eq!(
                app.session.prefs.recent_fonts.first().map(String::as_str),
                Some(first.name.as_str())
            );
        }

        // Missing system font stays stored cleanly on the document and never panics when rendered.
        app.session
            .execute(
                "text.insert",
                &json!({
                    "text": "Missing font note",
                    "x": 80.0,
                    "y": 90.0,
                    "font": "Sans",
                    "font_family": "UninstalledSampleFontXYZ987",
                }),
            )
            .expect("insert text with missing font");
        let out_fb = settle_frames(&ctx, &mut app, &mut time, 3);
        out_fb.drop_without_applying_deltas();
        assert_eq!(
            app.session.doc.texts[0].font_family.as_deref(),
            Some("UninstalledSampleFontXYZ987")
        );
    }

    #[test]
    fn selected_font_is_remembered_across_new_text_insertions_and_edits() {
        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);

        // Select Monospace in draft mode -> remembered in prefs.
        apply_font_choice_to_target(
            &mut app,
            FontPickerTarget::Draft,
            TextFontChoice::BuiltIn(TextFont::Monospace),
            &ctx,
        );
        assert_eq!(
            app.session.prefs.default_text_font,
            TextFontChoice::BuiltIn(TextFont::Monospace)
        );
        assert_eq!(app.view.text_font_draft, TextFont::Monospace);
        assert_eq!(app.view.text_font_family_draft, None);

        // Editing an existing Sans text box temporarily shows Sans, and finishing restores Monospace.
        app.session
            .execute(
                "text.insert",
                &json!({ "text": "Old Sans note", "x": 40.0, "y": 40.0, "font": "Sans" }),
            )
            .expect("insert sans note");
        let existing = app.session.doc.texts[0].clone();
        crate::canvas::start_editing_text_item(&mut app, 0, &existing);
        assert_eq!(app.view.text_font_draft, TextFont::Sans);
        crate::canvas::clear_inline_text_editor_state(&mut app, true);
        assert_eq!(app.view.text_font_draft, TextFont::Monospace);

        // Toggling the Text tool uses the remembered default font instead of resetting to Sans.
        crate::toolbar::toggle_text_insert_tool(&mut app);
        assert!(app.view.text_insert_mode);
        assert_eq!(app.view.text_font_draft, TextFont::Monospace);
        assert_eq!(app.view.text_font_family_draft, None);

        // Selecting a font for a committed text box also remembers it for subsequent new text.
        apply_font_choice_to_target(
            &mut app,
            FontPickerTarget::SelectedText(0),
            TextFontChoice::System("Georgia".to_string()),
            &ctx,
        );
        assert_eq!(
            app.session.prefs.default_text_font,
            TextFontChoice::System("Georgia".to_string())
        );
        assert_eq!(
            app.session.doc.texts[0].font_family.as_deref(),
            Some("Georgia")
        );
        apply_default_text_font_to_draft(&mut app);
        assert_eq!(app.view.text_font_family_draft.as_deref(), Some("Georgia"));
    }

    #[test]
    fn browser_rows_cache_reuses_rows_until_query_or_recents_change() {
        let mut app = PaperCraftApp::default();
        ensure_browser_rows_cached(&mut app, "");
        assert_eq!(app.font_browser_rows.rebuild_count, 1);

        ensure_browser_rows_cached(&mut app, "");
        assert_eq!(app.font_browser_rows.rebuild_count, 1);

        ensure_browser_rows_cached(&mut app, "mono");
        assert_eq!(app.font_browser_rows.rebuild_count, 2);

        ensure_browser_rows_cached(&mut app, "mono");
        assert_eq!(app.font_browser_rows.rebuild_count, 2);

        app.view.font_browser_recents_gen = app.view.font_browser_recents_gen.wrapping_add(1);
        ensure_browser_rows_cached(&mut app, "mono");
        assert_eq!(app.font_browser_rows.rebuild_count, 3);
    }
}

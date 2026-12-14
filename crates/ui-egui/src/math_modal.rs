//! Centered LaTeX equation editor dialog with live vector preview and quick symbol shortcuts.
//!
//! Calls `papercraft_engine::render_math_equation` for live previewing and dispatches all
//! document mutations through `math.insert` and `math.update` engine commands.

use std::sync::Arc;

use egui::{Color32, CornerRadius, Margin, Rect, RichText, Sense, Stroke, StrokeKind, Vec2, pos2};
use papercraft_color::Color;
use papercraft_doc::{MAX_MATH_LATEX_CHARS, PaletteTarget, PaperColor, PenKind};
use papercraft_engine::{
    RenderedMathSvg, detect_pasted_latex_formula, render_math_equation_cached,
    render_svg_to_rgba_premultiplied, strip_math_delimiters,
};
use serde_json::json;

use crate::PaperCraftApp;
use crate::color_picker::same_rgba;
use crate::modal::{self, ActiveModal, primary_action_button, secondary_action_button};
use crate::theme::{Tokens, to_color32};

struct SymbolShortcut {
    label: &'static str,
    snippet: &'static str,
    cursor_char_offset: usize,
    tooltip: &'static str,
}

const SYMBOL_SHORTCUTS: &[SymbolShortcut] = &[
    SymbolShortcut {
        label: "a/b",
        snippet: r"\frac{}{}",
        cursor_char_offset: 6,
        tooltip: r"Fraction — \frac{numerator}{denominator}",
    },
    SymbolShortcut {
        label: "√",
        snippet: r"\sqrt{}",
        cursor_char_offset: 6,
        tooltip: r"Square root — \sqrt{x}",
    },
    SymbolShortcut {
        label: "x^n",
        snippet: "^{}",
        cursor_char_offset: 2,
        tooltip: "Superscript / exponent — ^{n}",
    },
    SymbolShortcut {
        label: "x_n",
        snippet: "_{}",
        cursor_char_offset: 2,
        tooltip: "Subscript — _{i}",
    },
    SymbolShortcut {
        label: "∑",
        snippet: r"\sum_{i=1}^{n} ",
        cursor_char_offset: 15,
        tooltip: r"Summation — \sum_{i=1}^{n}",
    },
    SymbolShortcut {
        label: "∫",
        snippet: r"\int_{a}^{b} ",
        cursor_char_offset: 13,
        tooltip: r"Definite integral — \int_{a}^{b}",
    },
    SymbolShortcut {
        label: "lim",
        snippet: r"\lim_{x \to \infty} ",
        cursor_char_offset: 20,
        tooltip: r"Limit — \lim_{x \to \infty}",
    },
    SymbolShortcut {
        label: "±",
        snippet: r"\pm ",
        cursor_char_offset: 4,
        tooltip: r"Plus-minus — \pm",
    },
    SymbolShortcut {
        label: "×",
        snippet: r"\times ",
        cursor_char_offset: 7,
        tooltip: r"Multiplication — \times",
    },
    SymbolShortcut {
        label: "÷",
        snippet: r"\div ",
        cursor_char_offset: 5,
        tooltip: r"Division — \div",
    },
    SymbolShortcut {
        label: "≤",
        snippet: r"\le ",
        cursor_char_offset: 4,
        tooltip: r"Less than or equal — \le",
    },
    SymbolShortcut {
        label: "≥",
        snippet: r"\ge ",
        cursor_char_offset: 4,
        tooltip: r"Greater than or equal — \ge",
    },
    SymbolShortcut {
        label: "≠",
        snippet: r"\neq ",
        cursor_char_offset: 5,
        tooltip: r"Not equal — \neq",
    },
    SymbolShortcut {
        label: "->",
        snippet: r"\to ",
        cursor_char_offset: 4,
        tooltip: r"Right arrow — \to",
    },
    SymbolShortcut {
        label: "∞",
        snippet: r"\infty ",
        cursor_char_offset: 7,
        tooltip: r"Infinity — \infty",
    },
    SymbolShortcut {
        label: "π",
        snippet: r"\pi ",
        cursor_char_offset: 4,
        tooltip: r"Pi — \pi",
    },
    SymbolShortcut {
        label: "α",
        snippet: r"\alpha ",
        cursor_char_offset: 7,
        tooltip: r"Alpha — \alpha",
    },
    SymbolShortcut {
        label: "θ",
        snippet: r"\theta ",
        cursor_char_offset: 7,
        tooltip: r"Theta — \theta",
    },
    SymbolShortcut {
        label: "Matrix",
        snippet: r"\begin{pmatrix} a & b \\ c & d \end{pmatrix}",
        cursor_char_offset: 16,
        tooltip: "2×2 matrix — pmatrix environment",
    },
];

/// Session draft state and cached preview texture for the LaTeX equation editor modal.
#[derive(Clone)]
pub struct MathEditorDraft {
    pub edit_index: Option<usize>,
    pub convert_text_index: Option<usize>,
    pub insert_position: Option<[f64; 2]>,
    pub latex: String,
    pub color: Color,
    pub display_mode: bool,
    pub focus_pending: bool,
    pub cursor_char_range: Option<(usize, usize)>,
    pub pending_cursor_char: Option<usize>,
    pub commit_error: Option<String>,
    cached_key: Option<(String, [u8; 4], bool)>,
    cached_render: Option<Result<Arc<RenderedMathSvg>, String>>,
    preview_tex_key: Option<(String, [u8; 4], bool, u32, u32)>,
    preview_texture: Option<egui::TextureHandle>,
}

impl Default for MathEditorDraft {
    fn default() -> Self {
        Self {
            edit_index: None,
            convert_text_index: None,
            insert_position: None,
            latex: String::new(),
            color: Color::BLACK,
            display_mode: true,
            focus_pending: false,
            cursor_char_range: None,
            pending_cursor_char: None,
            commit_error: None,
            cached_key: None,
            cached_render: None,
            preview_tex_key: None,
            preview_texture: None,
        }
    }
}

impl std::fmt::Debug for MathEditorDraft {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MathEditorDraft")
            .field("edit_index", &self.edit_index)
            .field("convert_text_index", &self.convert_text_index)
            .field("latex", &self.latex)
            .field("color", &self.color)
            .field("display_mode", &self.display_mode)
            .finish_non_exhaustive()
    }
}

impl MathEditorDraft {
    fn invalidate_cache(&mut self) {
        self.cached_key = None;
        self.cached_render = None;
        self.preview_tex_key = None;
        self.preview_texture = None;
    }

    fn ensure_preview_compiled_for_color(
        &mut self,
        render_color: Color,
    ) -> Option<&Result<Arc<RenderedMathSvg>, String>> {
        if self.latex.trim().is_empty() {
            self.cached_key = None;
            self.cached_render = None;
            return None;
        }
        let clean_color = render_color.sanitized();
        let key = (
            self.latex.clone(),
            clean_color.to_rgba8(),
            self.display_mode,
        );
        if self.cached_key.as_ref() != Some(&key) {
            let compiled = render_math_equation_cached(&self.latex, clean_color, self.display_mode)
                .map_err(|err| err.to_string());
            self.cached_key = Some(key);
            self.cached_render = Some(compiled);
            self.preview_tex_key = None;
        }
        self.cached_render.as_ref()
    }

    fn can_commit_with_color(&mut self, render_color: Color) -> bool {
        matches!(
            self.ensure_preview_compiled_for_color(render_color),
            Some(Ok(_))
        )
    }

    #[cfg(test)]
    fn can_commit(&mut self) -> bool {
        let color = self.color;
        self.can_commit_with_color(color)
    }
}

fn effective_preview_color(app: &PaperCraftApp) -> Color {
    let theme = app.session.prefs.theme;
    let (auto_contrast, paper) = crate::effective_doc_ink_context(app);
    paper
        .resolve_ink_color(theme, auto_contrast, app.view.math_editor.color, false)
        .sanitized()
}

fn default_equation_color(app: &PaperCraftApp) -> Color {
    let (_, paper) = crate::effective_doc_ink_context(app);
    let pen = app.session.active_pen();
    let color = pen.color.sanitized();
    if pen.kind != PenKind::Highlighter && color.a >= 0.5 {
        return color;
    }
    if paper == PaperColor::DarkSlate {
        Color::from_rgba8(241, 245, 249, 255)
    } else {
        Color::from_rgba8(15, 23, 42, 255)
    }
}

/// Opens the Equation Editor modal to insert a new standalone LaTeX equation.
pub(crate) fn open_insert(app: &mut PaperCraftApp) {
    if app.session.is_read_only() {
        return;
    }
    app.view.text_link_editor_open = false;
    app.view.math_editor = MathEditorDraft {
        edit_index: None,
        convert_text_index: None,
        insert_position: None,
        latex: String::new(),
        color: default_equation_color(app),
        display_mode: true,
        focus_pending: true,
        cursor_char_range: None,
        pending_cursor_char: None,
        commit_error: None,
        cached_key: None,
        cached_render: None,
        preview_tex_key: None,
        preview_texture: None,
    };
    modal::open(app, ActiveModal::EquationEditor);
}

/// Opens the Equation Editor modal pre-filled with the selected `TextItem` for conversion.
pub(crate) fn open_from_text_item(app: &mut PaperCraftApp, index: usize) {
    if app.session.is_read_only() {
        return;
    }
    let Some(item) = app.session.doc.texts.get(index).cloned() else {
        open_insert(app);
        return;
    };
    let clean = item.sanitized();
    let (latex, detected_display) = strip_math_delimiters(&clean.text);
    let color = clean
        .effective_color_across(0, clean.text.len())
        .unwrap_or(clean.color)
        .sanitized();
    let char_len = latex.chars().count();
    app.view.text_link_editor_open = false;
    app.view.math_editor = MathEditorDraft {
        edit_index: None,
        convert_text_index: Some(index),
        insert_position: None,
        latex,
        color,
        display_mode: detected_display.unwrap_or(true),
        focus_pending: true,
        cursor_char_range: Some((char_len, char_len)),
        pending_cursor_char: Some(char_len),
        commit_error: None,
        cached_key: None,
        cached_render: None,
        preview_tex_key: None,
        preview_texture: None,
    };
    modal::open(app, ActiveModal::EquationEditor);
}

fn open_prefilled_draft(
    app: &mut PaperCraftApp,
    raw_text: &str,
    color: Color,
    insert_position: [f64; 2],
) {
    let (latex, detected_display) = strip_math_delimiters(raw_text);
    let char_len = latex.chars().count();
    app.view.text_link_editor_open = false;
    app.view.math_editor = MathEditorDraft {
        edit_index: None,
        convert_text_index: None,
        insert_position: Some(insert_position),
        latex,
        color: color.sanitized(),
        display_mode: detected_display.unwrap_or(true),
        focus_pending: true,
        cursor_char_range: Some((char_len, char_len)),
        pending_cursor_char: Some(char_len),
        commit_error: None,
        cached_key: None,
        cached_render: None,
        preview_tex_key: None,
        preview_texture: None,
    };
    modal::open(app, ActiveModal::EquationEditor);
}

/// Opens the Equation Editor modal from the active inline text editor or insert dock.
pub(crate) fn open_from_text_editor(app: &mut PaperCraftApp) {
    if app.session.is_read_only() {
        return;
    }
    if !app.view.text_editing {
        open_insert(app);
        return;
    }

    if let Some([s0, s1]) = app.view.text_selection_bytes {
        let lo = s0.min(s1).min(app.view.text_draft.len());
        let hi = s0.max(s1).min(app.view.text_draft.len());
        if lo < hi
            && app.view.text_draft.is_char_boundary(lo)
            && app.view.text_draft.is_char_boundary(hi)
        {
            let sub = app.view.text_draft[lo..hi].trim().to_string();
            let full = app.view.text_draft.trim();
            if !sub.is_empty() && sub.len() < full.len() {
                let color = app.view.text_color_draft;
                let pos = app.view.text_insert_position;
                crate::canvas::commit_pending_text(app);
                open_prefilled_draft(app, &sub, color, pos);
                return;
            }
        }
    }

    if app.view.text_draft.trim().is_empty() {
        crate::canvas::commit_pending_text(app);
        open_insert(app);
        return;
    }

    if let Some(index) = app.view.text_edit_index {
        crate::canvas::commit_pending_text(app);
        if index < app.session.doc.texts.len() {
            open_from_text_item(app, index);
        } else {
            open_insert(app);
        }
        return;
    }

    let draft = app.view.text_draft.clone();
    let color = app.view.text_color_draft;
    let pos = app.view.text_insert_position;
    crate::canvas::clear_inline_text_editor_state(app, true);
    open_prefilled_draft(app, &draft, color, pos);
}

/// Opens the Equation Editor modal loaded with an existing equation at `index`.
pub(crate) fn open_edit(app: &mut PaperCraftApp, index: usize) {
    if app.session.is_read_only() {
        return;
    }
    let Some(math) = app
        .session
        .doc
        .images
        .get(index)
        .and_then(|im| im.math_equation())
        .cloned()
    else {
        return;
    };
    let char_len = math.latex.chars().count();
    app.view.text_link_editor_open = false;
    app.view.math_editor = MathEditorDraft {
        edit_index: Some(index),
        convert_text_index: None,
        insert_position: None,
        latex: math.latex,
        color: math.color.sanitized(),
        display_mode: math.display_mode,
        focus_pending: true,
        cursor_char_range: Some((char_len, char_len)),
        pending_cursor_char: Some(char_len),
        commit_error: None,
        cached_key: None,
        cached_render: None,
        preview_tex_key: None,
        preview_texture: None,
    };
    modal::open(app, ActiveModal::EquationEditor);
}

/// Automatically inserts a standalone math block when pasted clipboard text is valid LaTeX.
pub(crate) fn try_insert_pasted_latex(app: &mut PaperCraftApp, raw_text: &str) -> bool {
    if app.session.is_read_only() {
        return false;
    }
    let Some(detected) = detect_pasted_latex_formula(raw_text) else {
        return false;
    };
    let color = default_equation_color(app);
    let center = match app.view.last_canvas_page_pos {
        Some([x, y]) => [x, y],
        None => {
            let pt = app.camera_center_page_point();
            [pt.x, pt.y]
        }
    };
    let payload = json!({
        "latex": detected.latex,
        "color": color,
        "display_mode": detected.display_mode,
        "center_x": center[0],
        "center_y": center[1],
    });
    match app.session.execute("math.insert", &payload) {
        Ok(result) => {
            finalize_inserted_math_selection(app, &result);
            true
        }
        Err(_) => false,
    }
}

fn finalize_inserted_math_selection(app: &mut PaperCraftApp, result: &serde_json::Value) {
    crate::canvas::commit_pending_text(app);
    app.view.text_insert_mode = false;
    app.view.text_style_open = false;
    app.view.text_link_editor_open = false;
    app.view.shape_insert_mode = false;
    app.view.clear_shape_drag();
    app.view.ruler_active = false;
    app.view.math_editor.commit_error = None;
    app.view.math_editor.edit_index = None;
    app.view.math_editor.convert_text_index = None;
    app.view.math_editor.insert_position = None;
    app.view.clear_selection();
    let _ = app
        .session
        .execute("tool.select", &json!({ "tool": "Select" }));
    if let Some(index) = result["imageIndex"]
        .as_u64()
        .and_then(|idx| usize::try_from(idx).ok())
    {
        let obj = crate::SelectedObject::Image(index);
        app.view.selected_object = Some(obj);
        app.view.selected_objects = vec![obj];
    }
}

/// Returns `true` when `raw` mixes normal text with one or more LaTeX segments (`$...$`,
/// `$$...$$`, `\(...\)`, or `\[...\]`) rather than representing a single standalone formula.
pub(crate) fn is_mixed_prose_with_math(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() || !papercraft_engine::text_has_mixed_math_delimiters(trimmed) {
        return false;
    }
    if strip_math_delimiters(trimmed).1.is_some() {
        return false;
    }
    papercraft_engine::scan_mixed_math_segments(trimmed)
        .iter()
        .any(|seg| seg.kind != papercraft_engine::MixedMathSegmentKind::PlainText)
}

fn editable_text_source_for_math(math: &papercraft_doc::MathEquation) -> String {
    if is_mixed_prose_with_math(&math.latex) {
        return math.latex.clone();
    }
    let (inner, explicit_disp) = strip_math_delimiters(&math.latex);
    if explicit_disp.is_some() {
        return math.latex.trim().to_string();
    }
    if math.display_mode {
        format!("$${inner}$$")
    } else {
        format!("${inner}$")
    }
}

fn matched_text_size_for_math_image(
    image: &papercraft_doc::PageImage,
    math: &papercraft_doc::MathEquation,
    is_mixed: bool,
) -> f32 {
    let intrinsic_w =
        render_math_equation_cached(&math.latex, math.color.sanitized(), math.display_mode)
            .map(|r| r.intrinsic_width)
            .unwrap_or_else(|_| f64::from(image.pixel_width.max(1)));
    papercraft_engine::matching_text_size_for_math_scale(
        image.width,
        intrinsic_w,
        math.display_mode,
        is_mixed,
    )
}

/// Converts the math equation image at `index` into an editable normal `TextItem` and opens the
/// inline canvas text editor directly so double-clicking or clicking Edit edits normal text.
pub(crate) fn edit_math_image_as_text(app: &mut PaperCraftApp, index: usize) -> bool {
    if app.session.is_read_only() {
        return false;
    }
    let Some(image) = app
        .session
        .doc
        .images
        .get(index)
        .map(|im| im.as_ref().sanitized())
    else {
        return false;
    };
    let Some(math) = image.math_equation().cloned() else {
        return false;
    };
    let text = editable_text_source_for_math(&math);
    let is_mixed = is_mixed_prose_with_math(&text);
    let size = matched_text_size_for_math_image(&image, &math, is_mixed);
    let line_spacing = if is_mixed {
        1.35_f32
    } else {
        papercraft_doc::DEFAULT_TEXT_LINE_SPACING
    };
    let mut payload = json!({
        "text": text,
        "x": image.x,
        "y": image.y,
        "angle_degrees": image.angle_degrees,
        "color": math.color.sanitized(),
        "size": size,
        "line_spacing": line_spacing,
        "replace_image_index": index,
    });
    let remaining_page_w = f64::from(papercraft_doc::text_max_page_width(
        app.session.doc.width,
        image.x,
    ));
    if is_mixed || image.width > remaining_page_w {
        let max_w = (image.width as f32).clamp(
            papercraft_doc::MIN_TEXT_BOX_WIDTH,
            papercraft_doc::MAX_TEXT_BOX_WIDTH,
        );
        payload["max_width"] = json!(max_w);
    }
    match app.session.execute("text.insert", &payload) {
        Ok(result) => {
            app.view.active_modal = None;
            app.view.selection_drag = None;
            app.image_textures.clear();
            let Some(text_idx) = result["textIndex"]
                .as_u64()
                .and_then(|idx| usize::try_from(idx).ok())
            else {
                return false;
            };
            let Some(item) = app.session.doc.texts.get(text_idx).cloned() else {
                return false;
            };
            crate::canvas::start_editing_text_item(app, text_idx, &item);
            true
        }
        Err(_) => false,
    }
}

fn finalize_selected_text_from_math(app: &mut PaperCraftApp, text_idx: usize) {
    crate::canvas::commit_pending_text(app);
    app.view.text_insert_mode = false;
    app.view.text_style_open = false;
    app.view.text_link_editor_open = false;
    app.view.shape_insert_mode = false;
    app.view.clear_shape_drag();
    app.view.ruler_active = false;
    app.view.math_editor.commit_error = None;
    app.view.math_editor.edit_index = None;
    app.view.math_editor.convert_text_index = None;
    app.view.math_editor.insert_position = None;
    app.view.clear_selection();
    app.image_textures.clear();
    let _ = app
        .session
        .execute("tool.select", &json!({ "tool": "Select" }));
    if text_idx < app.session.doc.texts.len() {
        let obj = crate::SelectedObject::Text(text_idx);
        app.view.selected_object = Some(obj);
        app.view.selected_objects = vec![obj];
        app.view.selected_text = Some(text_idx);
    }
}

fn char_to_byte_index(text: &str, char_idx: usize) -> usize {
    text.char_indices()
        .nth(char_idx)
        .map_or(text.len(), |(idx, _)| idx)
}

fn insert_symbol_snippet(draft: &mut MathEditorDraft, shortcut: &SymbolShortcut) {
    let total_chars = draft.latex.chars().count();
    let (start_char, end_char) = draft
        .cursor_char_range
        .unwrap_or((total_chars, total_chars));
    let lo_char = start_char.min(end_char).min(total_chars);
    let hi_char = start_char.max(end_char).min(total_chars);
    let lo_byte = char_to_byte_index(&draft.latex, lo_char);
    let hi_byte = char_to_byte_index(&draft.latex, hi_char);

    let mut updated = String::with_capacity(draft.latex.len() + shortcut.snippet.len());
    updated.push_str(&draft.latex[..lo_byte]);
    updated.push_str(shortcut.snippet);
    updated.push_str(&draft.latex[hi_byte..]);

    if updated.chars().count() > MAX_MATH_LATEX_CHARS {
        return;
    }
    draft.latex = updated;
    let next_caret = lo_char.saturating_add(shortcut.cursor_char_offset);
    draft.cursor_char_range = Some((next_caret, next_caret));
    draft.pending_cursor_char = Some(next_caret);
    draft.focus_pending = true;
    draft.commit_error = None;
    draft.invalidate_cache();
}

fn preview_backdrop_color(app: &PaperCraftApp, t: &Tokens) -> Color32 {
    let (auto_contrast, paper) = crate::effective_doc_ink_context(app);
    let is_dark_paper = paper == PaperColor::DarkSlate
        || (auto_contrast && app.session.prefs.theme == papercraft_doc::UiTheme::Dark);
    if is_dark_paper == t.is_dark {
        t.preview_well_bg()
    } else if is_dark_paper {
        Color32::from_rgb(0x1E, 0x24, 0x30)
    } else {
        Color32::from_rgb(0xFB, 0xFC, 0xFE)
    }
}

fn ensure_preview_texture_with_color(
    draft: &mut MathEditorDraft,
    ctx: &egui::Context,
    inner_rect: Rect,
    render_color: Color,
) -> Option<(egui::TextureId, Vec2)> {
    let rendered = match draft.ensure_preview_compiled_for_color(render_color)? {
        Ok(ok) => Arc::clone(ok),
        Err(_) => return None,
    };
    if !inner_rect.is_positive()
        || rendered.intrinsic_width <= 0.0
        || rendered.intrinsic_height <= 0.0
    {
        return None;
    }
    let scale = (f64::from(inner_rect.width()) / rendered.intrinsic_width)
        .min(f64::from(inner_rect.height()) / rendered.intrinsic_height)
        .min(2.2);
    let disp_w = (rendered.intrinsic_width * scale)
        .max(1.0)
        .min(f64::from(inner_rect.width()));
    let disp_h = (rendered.intrinsic_height * scale)
        .max(1.0)
        .min(f64::from(inner_rect.height()));
    let ppp = f64::from(ctx.pixels_per_point().clamp(1.0, 4.0));
    let px_w = (disp_w * ppp).round().clamp(1.0, 2048.0) as u32;
    let px_h = (disp_h * ppp).round().clamp(1.0, 2048.0) as u32;

    let clean_render_rgba = render_color.sanitized().to_rgba8();
    let tex_key = (
        draft.latex.clone(),
        clean_render_rgba,
        draft.display_mode,
        px_w,
        px_h,
    );
    if draft.preview_tex_key.as_ref() != Some(&tex_key) || draft.preview_texture.is_none() {
        let rgba = render_svg_to_rgba_premultiplied(&rendered.svg_bytes, px_w, px_h, None)?;
        let color_img =
            egui::ColorImage::from_rgba_premultiplied([px_w as usize, px_h as usize], &rgba);
        let handle = ctx.load_texture(
            "papercraft_math_preview",
            color_img,
            egui::TextureOptions::LINEAR,
        );
        draft.preview_tex_key = Some(tex_key);
        draft.preview_texture = Some(handle);
    }
    let tex_id = draft.preview_texture.as_ref()?.id();
    let ppp_f32 = ppp as f32;
    Some((
        tex_id,
        Vec2::new(px_w as f32 / ppp_f32, px_h as f32 / ppp_f32),
    ))
}

#[cfg(test)]
fn ensure_preview_texture(
    draft: &mut MathEditorDraft,
    ctx: &egui::Context,
    inner_rect: Rect,
) -> Option<(egui::TextureId, Vec2)> {
    let color = draft.color;
    ensure_preview_texture_with_color(draft, ctx, inner_rect, color)
}

fn draw_live_preview_card(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    inner_w: f32,
    short_vp: bool,
    t: &Tokens,
) {
    let preview_h = if short_vp {
        74.0
    } else if app.view.math_editor.latex.contains('\n')
        && papercraft_engine::text_has_mixed_math_delimiters(&app.view.math_editor.latex)
    {
        148.0
    } else {
        112.0
    };
    let (card_rect, _) = ui.allocate_exact_size(Vec2::new(inner_w, preview_h), Sense::hover());
    let bg = preview_backdrop_color(app, t);
    ui.painter().rect(
        card_rect,
        CornerRadius::same(10),
        bg,
        Stroke::new(1.0, t.border),
        StrokeKind::Inside,
    );

    let inner_rect = card_rect.shrink2(Vec2::new(14.0, 10.0));
    let display_color = effective_preview_color(app);
    let status = app
        .view
        .math_editor
        .ensure_preview_compiled_for_color(display_color)
        .map(|res| res.as_ref().map(|_| ()).map_err(Clone::clone));

    match status {
        None => {
            let mut label_ui = ui.new_child(egui::UiBuilder::new().max_rect(inner_rect).layout(
                egui::Layout::centered_and_justified(egui::Direction::TopDown),
            ));
            label_ui.add(
                egui::Label::new(
                    RichText::new("Type or paste LaTeX below — live preview appears here")
                        .size(12.0)
                        .color(t.text_muted),
                )
                .wrap(),
            );
        }
        Some(Err(err_msg)) => {
            let mut label_ui = ui.new_child(egui::UiBuilder::new().max_rect(inner_rect).layout(
                egui::Layout::centered_and_justified(egui::Direction::TopDown),
            ));
            label_ui
                .add(egui::Label::new(RichText::new(err_msg).size(11.5).color(t.danger_fg)).wrap());
        }
        Some(Ok(())) => {
            if let Some((tex_id, size)) = ensure_preview_texture_with_color(
                &mut app.view.math_editor,
                ui.ctx(),
                inner_rect,
                display_color,
            ) {
                let ppp = ui.ctx().pixels_per_point().clamp(1.0, 4.0);
                let raw_rect = Rect::from_center_size(card_rect.center(), size);
                let snap = |v: f32| (v * ppp).round() / ppp;
                let paint_rect =
                    Rect::from_min_size(pos2(snap(raw_rect.min.x), snap(raw_rect.min.y)), size);
                ui.painter().image(
                    tex_id,
                    paint_rect,
                    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                    Color32::WHITE,
                );
            }
        }
    }
}

fn draw_symbol_shortcuts(app: &mut PaperCraftApp, ui: &mut egui::Ui, inner_w: f32, t: &Tokens) {
    ui.label(
        RichText::new("Quick symbols")
            .size(11.5)
            .strong()
            .color(t.text_muted),
    );
    ui.allocate_ui_with_layout(
        Vec2::new(inner_w, 0.0),
        egui::Layout::left_to_right(egui::Align::Min),
        |ui| {
            ui.set_min_width(inner_w);
            ui.set_max_width(inner_w);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
                for shortcut in SYMBOL_SHORTCUTS {
                    let btn =
                        egui::Button::new(RichText::new(shortcut.label).size(11.5).color(t.text))
                            .fill(t.panel_bg)
                            .stroke(Stroke::new(1.0, t.border))
                            .corner_radius(CornerRadius::same(6))
                            .min_size(Vec2::new(26.0, 24.0));
                    let resp = ui.add(btn).on_hover_text(shortcut.tooltip);
                    if resp.clicked() {
                        insert_symbol_snippet(&mut app.view.math_editor, shortcut);
                    }
                }
            });
        },
    );
}

fn draw_latex_input(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    inner_w: f32,
    short_vp: bool,
    t: &Tokens,
) -> bool {
    let submit_shortcut = ui.input_mut(|i| {
        let mod_enter = i.modifiers.command || i.modifiers.ctrl;
        if mod_enter && i.key_pressed(egui::Key::Enter) {
            let mods = i.modifiers;
            i.consume_key(mods, egui::Key::Enter);
            true
        } else {
            false
        }
    });

    let edit_id = egui::Id::NULL.with("papercraft_math_editor_input");
    let rows = if short_vp { 2 } else { 4 };
    if let Some(target_char) = app.view.math_editor.pending_cursor_char.take()
        && let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), edit_id)
    {
        let clamped = target_char.min(app.view.math_editor.latex.chars().count());
        let cursor = egui::text::CCursor::new(clamped);
        state
            .cursor
            .set_char_range(Some(egui::text::CCursorRange::one(cursor)));
        state.store(ui.ctx(), edit_id);
    }

    let frame = egui::Frame::new()
        .fill(t.panel_bg)
        .stroke(Stroke::new(1.0, t.border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(8, 6));
    let box_w = (inner_w - 18.0).max(140.0).floor();
    let mut output_opt = None;
    let font_id = egui::TextStyle::Monospace.resolve(ui.style());
    frame.show(ui, |ui| {
        ui.set_width(box_w);
        let mut layouter = |ui: &egui::Ui, buf: &dyn egui::TextBuffer, wrap_width: f32| {
            let job = crate::math_highlight::build_math_modal_layout_job(
                buf.as_str(),
                wrap_width,
                font_id.clone(),
                t,
            );
            ui.fonts_mut(|f| f.layout_job(job))
        };
        let edit = egui::TextEdit::multiline(&mut app.view.math_editor.latex)
            .id(edit_id)
            .font(egui::TextStyle::Monospace)
            .desired_width(box_w)
            .desired_rows(rows)
            .char_limit(MAX_MATH_LATEX_CHARS)
            .frame(egui::Frame::NONE)
            .layouter(&mut layouter);
        let output = edit.show(ui);
        output_opt = Some(output);
    });

    if let Some(output) = output_opt {
        if app.view.math_editor.focus_pending {
            output.response.request_focus();
            app.view.math_editor.focus_pending = false;
        }
        if output.response.changed() {
            app.view.math_editor.commit_error = None;
            app.view.math_editor.invalidate_cache();
        }
        if let Some(range) = output.cursor_range {
            let a = range.primary.index;
            let b = range.secondary.index;
            app.view.math_editor.cursor_char_range = Some((a.min(b).into(), a.max(b).into()));
        }
        crate::record_text_edit_snapshot(
            ui.ctx(),
            &output.response,
            &app.view.math_editor.latex,
            false,
            false,
        );
    }

    submit_shortcut
}

fn draw_color_swatch_strip(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    swatches: &[Color],
    t: &Tokens,
) {
    let theme = app.session.prefs.theme;
    let (auto_contrast, paper) = crate::effective_doc_ink_context(app);
    let current = app.view.math_editor.color.sanitized();
    ui.label(RichText::new("Color").size(11.5).color(t.text_muted));
    for sw in swatches.iter().take(6) {
        let sw_clean = sw.sanitized();
        let resolved = paper
            .resolve_ink_color(theme, auto_contrast, sw_clean, false)
            .sanitized();
        let active = same_rgba(current, sw_clean) || same_rgba(current, resolved);
        let (slot, resp) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
        let center = slot.center();
        let r = if active { 9.0 } else { 8.0 };
        ui.painter().circle_filled(center, r, to_color32(resolved));
        ui.painter().circle_stroke(
            center,
            r,
            Stroke::new(1.0, if active { t.accent } else { t.border }),
        );
        if active {
            ui.painter()
                .circle_stroke(center, r + 2.0, Stroke::new(1.5, t.accent));
        }
        if resp
            .on_hover_text(format!("Equation color {}", resolved.to_hex()))
            .clicked()
        {
            app.view.math_editor.color = sw_clean;
            app.view.math_editor.commit_error = None;
            app.view.math_editor.invalidate_cache();
        }
    }
}

fn draw_layout_mode_toggle(app: &mut PaperCraftApp, ui: &mut egui::Ui, rtl: bool, t: &Tokens) {
    let display_mode = app.view.math_editor.display_mode;
    let modes = if rtl {
        [(true, "Display"), (false, "Inline")]
    } else {
        [(false, "Inline"), (true, "Display")]
    };
    for (mode_val, label) in modes {
        let selected = display_mode == mode_val;
        let text_col = if selected { t.on_accent } else { t.text };
        let fill = if selected { t.accent } else { t.panel_bg };
        let btn = egui::Button::new(RichText::new(label).size(11.5).color(text_col))
            .fill(fill)
            .stroke(Stroke::new(1.0, if selected { t.accent } else { t.border }))
            .corner_radius(CornerRadius::same(6))
            .min_size(Vec2::new(54.0, 24.0));
        let resp = ui.add(btn).on_hover_text(
            "Display uses tall full-size fractions and limits; Inline uses compact spacing",
        );
        if resp.clicked() && display_mode != mode_val {
            app.view.math_editor.display_mode = mode_val;
            app.view.math_editor.commit_error = None;
            app.view.math_editor.invalidate_cache();
        }
    }
}

fn draw_style_and_color_row(app: &mut PaperCraftApp, ui: &mut egui::Ui, inner_w: f32, t: &Tokens) {
    let swatches = app.session.prefs.palette(PaletteTarget::Ink).to_vec();
    if inner_w < 390.0 {
        ui.allocate_ui_with_layout(
            Vec2::new(inner_w, 26.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.set_min_width(inner_w);
                ui.set_max_width(inner_w);
                ui.spacing_mut().item_spacing.x = 6.0;
                draw_color_swatch_strip(app, ui, &swatches, t);
            },
        );
        ui.add_space(4.0);
        ui.allocate_ui_with_layout(
            Vec2::new(inner_w, 26.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.set_min_width(inner_w);
                ui.set_max_width(inner_w);
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.label(RichText::new("Layout").size(11.5).color(t.text_muted));
                draw_layout_mode_toggle(app, ui, false, t);
            },
        );
        return;
    }

    ui.allocate_ui_with_layout(
        Vec2::new(inner_w, 28.0),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.set_min_width(inner_w);
            ui.set_max_width(inner_w);
            ui.spacing_mut().item_spacing.x = 6.0;
            draw_color_swatch_strip(app, ui, &swatches, t);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                draw_layout_mode_toggle(app, ui, true, t);
                ui.label(RichText::new("Layout").size(11.5).color(t.text_muted));
            });
        },
    );
}

fn commit_mixed_text_from_modal(app: &mut PaperCraftApp, latex: String, color: Color) -> bool {
    if let Some(text_idx) = app.view.math_editor.convert_text_index {
        let payload = json!({
            "index": text_idx,
            "text": latex,
            "color": color,
        });
        return match app.session.execute("text.update", &payload) {
            Ok(_) => {
                finalize_selected_text_from_math(app, text_idx);
                true
            }
            Err(err) => {
                app.view.math_editor.commit_error = Some(err.to_string());
                false
            }
        };
    }

    let payload = if let Some(img_idx) = app.view.math_editor.edit_index {
        let Some(img) = app
            .session
            .doc
            .images
            .get(img_idx)
            .map(|im| im.as_ref().sanitized())
        else {
            return false;
        };
        let max_w = (img.width as f32).clamp(
            papercraft_doc::MIN_TEXT_BOX_WIDTH,
            papercraft_doc::MAX_TEXT_BOX_WIDTH,
        );
        let size = img
            .math_equation()
            .map_or(app.view.text_size_draft.clamp(12.0, 28.0), |m| {
                matched_text_size_for_math_image(&img, m, true)
            });
        json!({
            "text": latex,
            "x": img.x,
            "y": img.y,
            "angle_degrees": img.angle_degrees,
            "color": color,
            "size": size,
            "line_spacing": 1.35,
            "max_width": max_w,
            "replace_image_index": img_idx,
        })
    } else {
        let [x, y] = app.view.math_editor.insert_position.unwrap_or_else(|| {
            let center = app.camera_center_page_point();
            [(center.x - 260.0).max(24.0), (center.y - 60.0).max(24.0)]
        });
        json!({
            "text": latex,
            "x": x,
            "y": y,
            "color": color,
            "size": app.view.text_size_draft.clamp(12.0, 28.0),
            "line_spacing": 1.35,
            "max_width": 540.0,
        })
    };

    match app.session.execute("text.insert", &payload) {
        Ok(result) => {
            if let Some(text_idx) = result["textIndex"]
                .as_u64()
                .and_then(|idx| usize::try_from(idx).ok())
            {
                finalize_selected_text_from_math(app, text_idx);
            }
            true
        }
        Err(err) => {
            app.view.math_editor.commit_error = Some(err.to_string());
            false
        }
    }
}

fn commit_equation(app: &mut PaperCraftApp) -> bool {
    let preview_color = effective_preview_color(app);
    if !app.view.math_editor.can_commit_with_color(preview_color) {
        return false;
    }
    let latex = app.view.math_editor.latex.clone();
    let color = app.view.math_editor.color.sanitized();
    if is_mixed_prose_with_math(&latex) {
        return commit_mixed_text_from_modal(app, latex, color);
    }
    let display_mode = app.view.math_editor.display_mode;

    if let Some(index) = app.view.math_editor.edit_index {
        let payload = json!({
            "index": index,
            "latex": latex,
            "color": color,
            "display_mode": display_mode,
        });
        match app.session.execute("math.update", &payload) {
            Ok(_) => {
                app.view.math_editor.commit_error = None;
                let obj = crate::SelectedObject::Image(index);
                app.view.clear_selection();
                app.view.selected_object = Some(obj);
                app.view.selected_objects = vec![obj];
                let _ = app
                    .session
                    .execute("tool.select", &json!({ "tool": "Select" }));
                true
            }
            Err(err) => {
                app.view.math_editor.commit_error = Some(err.to_string());
                false
            }
        }
    } else if let Some(text_idx) = app.view.math_editor.convert_text_index {
        let payload = json!({
            "latex": latex,
            "color": color,
            "display_mode": display_mode,
            "replace_text_index": text_idx,
        });
        match app.session.execute("math.insert", &payload) {
            Ok(result) => {
                finalize_inserted_math_selection(app, &result);
                true
            }
            Err(err) => {
                app.view.math_editor.commit_error = Some(err.to_string());
                false
            }
        }
    } else {
        let payload = if let Some([x, y]) = app.view.math_editor.insert_position {
            json!({
                "latex": latex,
                "color": color,
                "display_mode": display_mode,
                "x": x,
                "y": y,
            })
        } else {
            let center = app.camera_center_page_point();
            json!({
                "latex": latex,
                "color": color,
                "display_mode": display_mode,
                "center_x": center.x,
                "center_y": center.y,
            })
        };
        match app.session.execute("math.insert", &payload) {
            Ok(result) => {
                finalize_inserted_math_selection(app, &result);
                true
            }
            Err(err) => {
                app.view.math_editor.commit_error = Some(err.to_string());
                false
            }
        }
    }
}

/// Renders the Equation Editor modal body. Returns `true` to close the modal.
pub(crate) fn render_body(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) -> bool {
    let inner_w = ui.available_width().max(180.0).floor();
    let short_vp = crate::safe_viewport_rect(app, ui.ctx()).height() < 480.0;

    draw_live_preview_card(app, ui, inner_w, short_vp, t);
    ui.add_space(if short_vp { 4.0 } else { 8.0 });
    draw_symbol_shortcuts(app, ui, inner_w, t);
    ui.add_space(if short_vp { 4.0 } else { 8.0 });
    let submit_shortcut = draw_latex_input(app, ui, inner_w, short_vp, t);
    ui.add_space(if short_vp { 4.0 } else { 8.0 });
    draw_style_and_color_row(app, ui, inner_w, t);

    if let Some(err) = app.view.math_editor.commit_error.as_deref() {
        ui.add_space(6.0);
        egui::Frame::new()
            .fill(t.danger_bg)
            .stroke(Stroke::new(1.0, t.danger_border))
            .corner_radius(CornerRadius::same(7))
            .inner_margin(Margin::symmetric(10, 6))
            .show(ui, |ui| {
                ui.set_width((inner_w - 22.0).max(140.0).floor());
                ui.add(egui::Label::new(RichText::new(err).size(11.5).color(t.danger_fg)).wrap());
            });
    }

    submit_shortcut && commit_equation(app)
}

/// Renders the Equation Editor modal footer. Returns `true` to close the modal.
pub(crate) fn render_footer(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) -> bool {
    let mut should_close = false;
    let is_editing = app.view.math_editor.edit_index.is_some();
    let is_converting = app.view.math_editor.convert_text_index.is_some();
    let is_mixed_converting =
        is_converting && is_mixed_prose_with_math(&app.view.math_editor.latex);
    let display_color = effective_preview_color(app);
    let can_commit = app.view.math_editor.can_commit_with_color(display_color);
    let cta_label = if is_editing || is_mixed_converting {
        "Save Changes"
    } else if is_converting {
        "Convert to Math"
    } else {
        "Insert Equation"
    };
    let mod_key = if cfg!(target_os = "macos") {
        "Cmd"
    } else {
        "Ctrl"
    };
    let hint = if is_editing || is_mixed_converting {
        format!("{mod_key}+Enter to save")
    } else if is_converting {
        format!("{mod_key}+Enter to convert")
    } else {
        format!("{mod_key}+Enter to insert")
    };

    ui.horizontal(|ui| {
        if ui.available_width() > 300.0 {
            ui.label(RichText::new(hint).size(11.0).color(t.text_muted));
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if primary_action_button(ui, cta_label, can_commit, t).clicked() && commit_equation(app)
            {
                should_close = true;
            }
            if secondary_action_button(ui, "Cancel", true, t).clicked() {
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
    use papercraft_engine::ToolKind;

    fn setup_editor_app() -> (egui::Context, PaperCraftApp) {
        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
        app.view.pages_sidebar_open = false;
        app.view.inspector_open = false;
        (ctx, app)
    }

    #[test]
    fn open_insert_symbol_shortcut_live_preview_and_commit_adds_selected_math_block() {
        let (ctx, mut app) = setup_editor_app();
        open_insert(&mut app);
        assert_eq!(app.view.active_modal, Some(ActiveModal::EquationEditor));
        assert_eq!(app.view.math_editor.edit_index, None);
        assert!(!app.view.math_editor.can_commit());

        insert_symbol_snippet(&mut app.view.math_editor, &SYMBOL_SHORTCUTS[0]);
        assert_eq!(app.view.math_editor.latex, r"\frac{}{}");
        assert_eq!(app.view.math_editor.cursor_char_range, Some((6, 6)));
        assert_eq!(app.view.math_editor.pending_cursor_char, Some(6));

        app.view.math_editor.latex = r"\frac{-b \pm \sqrt{b^2 - 4ac}}{2a}".to_string();
        app.view.math_editor.invalidate_cache();
        assert!(app.view.math_editor.can_commit());

        let inner = Rect::from_min_size(pos2(0.0, 0.0), Vec2::new(360.0, 96.0));
        let (_tex_id, size) = ensure_preview_texture(&mut app.view.math_editor, &ctx, inner)
            .expect("live preview should compile and rasterize");
        assert!(size.x > 0.0 && size.y > 0.0);

        assert!(commit_equation(&mut app));
        assert_eq!(app.session.doc.images.len(), 1);
        let inserted = &app.session.doc.images[0];
        assert!(inserted.is_math());
        assert_eq!(
            inserted.math_equation().unwrap().latex,
            r"\frac{-b \pm \sqrt{b^2 - 4ac}}{2a}"
        );
        assert_eq!(
            app.view.selected_object,
            Some(crate::SelectedObject::Image(0))
        );
        assert_eq!(app.session.active_tool, ToolKind::Select);
    }

    #[test]
    fn open_edit_renders_modal_and_updates_existing_equation_in_place() {
        let (ctx, mut app) = setup_editor_app();
        let initial_color = Color::from_rgba8(30, 64, 175, 255);
        app.session
            .execute(
                "math.insert",
                &json!({
                    "latex": r"E = mc^2",
                    "color": initial_color,
                    "display_mode": true,
                    "center_x": 300.0,
                    "center_y": 240.0,
                }),
            )
            .expect("insert initial equation");

        open_edit(&mut app, 0);
        assert_eq!(app.view.active_modal, Some(ActiveModal::EquationEditor));
        assert_eq!(app.view.math_editor.edit_index, Some(0));
        assert_eq!(app.view.math_editor.latex, r"E = mc^2");
        assert_eq!(
            app.view.math_editor.color.to_rgba8(),
            initial_color.to_rgba8()
        );

        // Step the modal UI frame in both narrow and desktop widths without panicking.
        for width in [340.0_f32, 800.0] {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), Vec2::new(width, 640.0))),
                    time: Some(0.1),
                    predicted_dt: 0.016,
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    crate::modal::show(&mut app, ui);
                },
            );
            out.drop_without_applying_deltas();
        }

        app.view.math_editor.latex = r"\int_0^1 x^2\,dx".to_string();
        app.view.math_editor.display_mode = false;
        app.view.math_editor.invalidate_cache();
        assert!(commit_equation(&mut app));

        assert_eq!(app.session.doc.images.len(), 1);
        let updated = app.session.doc.images[0].math_equation().unwrap();
        assert_eq!(updated.latex, r"\int_0^1 x^2\,dx");
        assert!(!updated.display_mode);
        assert_eq!(
            app.view.selected_object,
            Some(crate::SelectedObject::Image(0))
        );
    }

    #[test]
    fn open_from_text_item_prefills_strips_delimiters_and_converts_atomically() {
        let (_ctx, mut app) = setup_editor_app();
        let blue = Color::from_rgba8(37, 99, 235, 255);
        app.session
            .execute(
                "text.insert",
                &json!({
                    "text": r"$$\int_{-\infty}^{\infty} e^{-x^2}\,dx = \sqrt{\pi}$$",
                    "x": 140.0,
                    "y": 190.0,
                    "color": blue,
                }),
            )
            .expect("insert text");

        open_from_text_item(&mut app, 0);
        assert_eq!(app.view.active_modal, Some(ActiveModal::EquationEditor));
        assert_eq!(app.view.math_editor.edit_index, None);
        assert_eq!(app.view.math_editor.convert_text_index, Some(0));
        assert_eq!(
            app.view.math_editor.latex,
            r"\int_{-\infty}^{\infty} e^{-x^2}\,dx = \sqrt{\pi}"
        );
        assert!(app.view.math_editor.display_mode);
        assert_eq!(app.view.math_editor.color.to_rgba8(), blue.to_rgba8());

        assert!(commit_equation(&mut app));
        assert!(app.session.doc.texts.is_empty());
        assert_eq!(app.session.doc.images.len(), 1);
        assert!(app.session.doc.images[0].is_math());
        assert_eq!(
            app.view.selected_object,
            Some(crate::SelectedObject::Image(0))
        );

        app.session.execute("edit.undo", &json!({})).unwrap();
        assert_eq!(app.session.doc.texts.len(), 1);
        assert!(app.session.doc.images.is_empty());
    }

    #[test]
    fn open_from_text_editor_handles_empty_substring_and_full_draft() {
        let (_ctx, mut app) = setup_editor_app();

        // 1. Opened without a selection or draft -> empty input, no placeholder conversion target.
        app.view.text_insert_mode = true;
        open_from_text_editor(&mut app);
        assert_eq!(app.view.active_modal, Some(ActiveModal::EquationEditor));
        assert!(app.view.math_editor.latex.is_empty());
        assert_eq!(app.view.math_editor.convert_text_index, None);
        assert_eq!(app.view.math_editor.edit_index, None);

        // 2. Uncommitted inline draft without edit_index -> transfers draft to modal & clears inline editor.
        crate::modal::close(&mut app);
        app.view.text_editing = true;
        app.view.text_edit_index = None;
        app.view.text_draft = r"\( E = mc^2 \)".to_string();
        app.view.text_insert_position = [220.0, 260.0];
        open_from_text_editor(&mut app);
        assert!(!app.view.text_editing);
        assert!(app.view.text_draft.is_empty());
        assert_eq!(app.view.math_editor.latex, "E = mc^2");
        assert!(!app.view.math_editor.display_mode);
        assert_eq!(app.view.math_editor.insert_position, Some([220.0, 260.0]));

        // 3. Inline editing with a selected strict substring -> commits text and prefills only selection.
        crate::modal::close(&mut app);
        app.view.text_editing = true;
        app.view.text_edit_index = None;
        let full = "Formula: \\frac{a}{b} end";
        let start = full.find(r"\frac").unwrap();
        let end = start + r"\frac{a}{b}".len();
        app.view.text_draft = full.to_string();
        app.view.text_selection_bytes = Some([start, end]);
        app.view.text_insert_position = [100.0, 120.0];
        open_from_text_editor(&mut app);
        assert_eq!(app.session.doc.texts.len(), 1);
        assert_eq!(app.session.doc.texts[0].text, full);
        assert_eq!(app.view.math_editor.latex, r"\frac{a}{b}");
        assert_eq!(app.view.math_editor.convert_text_index, None);
    }

    #[test]
    fn preview_backdrop_stays_stable_across_swatches_and_ignores_custom_canvas_color() {
        let (_ctx, mut app) = setup_editor_app();

        // Neutral light chrome Tokens baseline vs Asuka-style red canvas_color override.
        let neutral_tokens = Tokens::for_prefs(&app.session.prefs);
        let mut asuka_prefs = app.session.prefs.clone();
        asuka_prefs.infinite_theme = papercraft_doc::InfiniteThemeConfig {
            enabled: true,
            canvas_color: Some(Color::from_rgba8(0xCD, 0x09, 0x09, 0xFF)),
            icon_color: Some(Color::from_rgba8(0xCD, 0x09, 0x09, 0xFF)),
            custom_color: Some(Color::WHITE),
            tint_intensity: 0.0,
            auto_contrast: true,
            ..Default::default()
        };
        let asuka_tokens = Tokens::for_prefs(&asuka_prefs);

        let expected = preview_backdrop_color(&app, &neutral_tokens);
        assert_eq!(preview_backdrop_color(&app, &asuka_tokens), expected);

        // Changing equation ink swatches across all palettes never flips the preview backdrop.
        for swatch in papercraft_color::INK_PALETTE
            .iter()
            .chain(papercraft_color::PASTEL_INK_PALETTE.iter())
        {
            app.view.math_editor.color = swatch.color;
            assert_eq!(
                preview_backdrop_color(&app, &asuka_tokens),
                expected,
                "swatch {} should not alter preview backdrop",
                swatch.name
            );
        }
    }

    #[test]
    fn open_from_text_item_supports_mixed_prose_and_latex_and_modal_layouter_preserves_text() {
        let (ctx, mut app) = setup_editor_app();
        let mixed = "Curva $(x, y)$ com $p \\in [0, 1]$:\n\n$$B(t) = (1-t)^3 P_0 + t^3 P_3$$";
        app.session
            .execute(
                "text.insert",
                &json!({
                    "text": mixed,
                    "x": 120.0,
                    "y": 140.0,
                }),
            )
            .expect("insert mixed text");

        open_from_text_item(&mut app, 0);
        assert_eq!(app.view.math_editor.latex, mixed);
        assert!(
            app.view.math_editor.can_commit(),
            "mixed prose + LaTeX must compile in equation modal without failing on `$`"
        );
        let inner = Rect::from_min_size(pos2(0.0, 0.0), Vec2::new(420.0, 128.0));
        let (_tex_id, sz) = ensure_preview_texture(&mut app.view.math_editor, &ctx, inner)
            .expect("mixed modal preview should rasterize");
        assert!(sz.x > 20.0 && sz.y > 20.0);

        let tokens = Tokens::light();
        let font_id = egui::FontId::monospace(14.0);
        let mixed_job = crate::math_highlight::build_math_modal_layout_job(
            mixed,
            400.0,
            font_id.clone(),
            &tokens,
        );
        assert_eq!(mixed_job.text, mixed);
        assert!(mixed_job.sections.len() > 4);
        assert!(
            mixed_job
                .sections
                .iter()
                .any(|s| s.format.background != Color32::TRANSPARENT)
        );

        let raw_latex = r"\frac{a^2 + b_1}{2}";
        let raw_job =
            crate::math_highlight::build_math_modal_layout_job(raw_latex, 400.0, font_id, &tokens);
        assert_eq!(raw_job.text, raw_latex);
        assert!(raw_job.sections.len() >= 5);
    }

    #[test]
    fn saving_mixed_text_keeps_editable_text_item_and_edit_as_text_unlocks_inline_editing() {
        let (_ctx, mut app) = setup_editor_app();
        let mixed = "Curva $(x, y)$ com $p \\in [0, 1]$.";
        let edited_mixed = "Curva atualizada $(x, y)$ com $p \\in [0, 1]$.";
        app.session
            .execute(
                "text.insert",
                &json!({
                    "text": mixed,
                    "x": 110.0,
                    "y": 140.0,
                    "size": 18.0,
                    "max_width": 440.0,
                }),
            )
            .expect("insert mixed text");

        // 1. Editing mixed prose+LaTeX through Math modal and saving keeps it as a TextItem!
        open_from_text_item(&mut app, 0);
        app.view.math_editor.latex = edited_mixed.to_string();
        app.view.math_editor.invalidate_cache();
        assert!(commit_equation(&mut app));
        assert_eq!(app.session.doc.texts.len(), 1);
        assert!(
            app.session.doc.images.is_empty(),
            "mixed prose+LaTeX must stay an editable TextItem rather than converting into PageImage"
        );
        assert_eq!(app.session.doc.texts[0].text, edited_mixed);
        assert_eq!(
            app.view.selected_object,
            Some(crate::SelectedObject::Text(0))
        );

        // 2. Legacy mixed math PageImage saved from earlier edits unlocks back to TextItem cleanly.
        app.session
            .execute(
                "math.insert",
                &json!({
                    "latex": mixed,
                    "display_mode": true,
                    "x": 150.0,
                    "y": 260.0,
                }),
            )
            .expect("insert legacy mixed math image");
        assert_eq!(app.session.doc.images.len(), 1);
        open_edit(&mut app, 0);
        assert!(commit_equation(&mut app));
        assert!(app.session.doc.images.is_empty());
        assert_eq!(app.session.doc.texts.len(), 2);

        // 3. Converting a pure math block via edit_math_image_as_text opens normal text editing.
        app.session
            .execute(
                "math.insert",
                &json!({
                    "latex": r"E = mc^2",
                    "display_mode": true,
                    "x": 180.0,
                    "y": 360.0,
                }),
            )
            .expect("insert pure math image");
        assert_eq!(app.session.doc.images.len(), 1);
        assert!(edit_math_image_as_text(&mut app, 0));
        assert_eq!(app.view.active_modal, None);
        assert!(app.view.text_editing);
        assert_eq!(app.view.text_draft, "$$E = mc^2$$");
        assert!(app.session.doc.images.is_empty());
        assert_eq!(app.session.doc.texts.len(), 3);
    }

    #[test]
    fn edit_math_image_as_text_preserves_exact_visual_size_and_tight_bounds_after_closing() {
        let (_ctx, mut app) = setup_editor_app();
        let latex = r"\int_{-\infty}^{\infty} e^{-x^2}\,dx = \sqrt{\pi}";
        app.session
            .execute(
                "math.insert",
                &json!({
                    "latex": latex,
                    "display_mode": true,
                    "x": 160.0,
                    "y": 220.0,
                }),
            )
            .expect("insert pasted math image");
        let orig_w = app.session.doc.images[0].width;
        let orig_h = app.session.doc.images[0].height;

        // First test converting an unresized pasted math block (1.0x) and closing text edit.
        assert!(edit_math_image_as_text(&mut app, 0));
        crate::canvas::commit_pending_text(&mut app);
        assert!(!app.view.text_editing);
        assert_eq!(app.session.doc.texts.len(), 1);
        let pasted_layout = papercraft_engine::layout_mixed_text_item(
            app.session.doc.width,
            &app.session.doc.texts[0],
            |c| c,
        )
        .expect("converted pasted math lays out cleanly");
        let papercraft_engine::MixedLineItem::Math(mb0) = &pasted_layout.lines[0].items[0] else {
            panic!("expected math box");
        };
        assert!(mb0.x.abs() < 1e-4 && mb0.y.abs() < 1e-4);
        assert!(
            (pasted_layout.content_width - orig_w).abs() <= 1.5,
            "expected 1.0x width ~{orig_w}, got {}",
            pasted_layout.content_width
        );
        assert!(
            (pasted_layout.total_height - orig_h).abs() <= 1.5,
            "expected 1.0x height ~{orig_h}, got {}",
            pasted_layout.total_height
        );

        // Also test a resized math block (1.4x larger than original).
        app.session
            .execute(
                "math.insert",
                &json!({
                    "latex": latex,
                    "display_mode": true,
                    "x": 160.0,
                    "y": 340.0,
                }),
            )
            .expect("insert second math image");
        let target_w = orig_w * 1.4;
        let target_h = orig_h * 1.4;
        app.session
            .execute(
                "image.update",
                &json!({
                    "index": 0,
                    "width": target_w,
                    "height": target_h,
                }),
            )
            .expect("resize math image");

        assert!(edit_math_image_as_text(&mut app, 0));
        crate::canvas::commit_pending_text(&mut app);
        assert!(!app.view.text_editing);
        assert_eq!(app.session.doc.texts.len(), 2);
        let converted = &app.session.doc.texts[1];
        let mixed =
            papercraft_engine::layout_mixed_text_item(app.session.doc.width, converted, |c| c)
                .expect("converted math text lays out as mixed block");
        let papercraft_engine::MixedLineItem::Math(mb) = &mixed.lines[0].items[0] else {
            panic!("expected math box");
        };
        assert!(
            mb.x.abs() < 1e-4,
            "no left offset shrinkage shift, got {}",
            mb.x
        );
        assert!(
            (mixed.content_width - target_w).abs() <= 1.5,
            "expected preserved width ~{target_w}, got {}",
            mixed.content_width
        );
        assert!(
            (mixed.total_height - target_h).abs() <= 1.5,
            "expected preserved height ~{target_h}, got {}",
            mixed.total_height
        );
    }
}

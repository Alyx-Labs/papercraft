//! Unified, theme-adaptive form input components shared across PaperCraft modals, drawers,
//! popovers, and search bars.

use egui::{Color32, CornerRadius, Rect, Sense, Stroke, StrokeKind, Vec2};

use crate::icons::{Icon, paint_icon};
use crate::theme::Tokens;

/// Standard generous height for form fields in modals and account drawers.
pub(crate) const FORM_INPUT_HEIGHT: f32 = 40.0;
/// Compact height for inline sidebar, popover, and search inputs.
pub(crate) const COMPACT_INPUT_HEIGHT: f32 = 34.0;
/// Height for monospace hex color fields inside color pickers.
pub(crate) const HEX_INPUT_HEIGHT: f32 = 32.0;
const SHELL_PRESS_FOCUS_ID: &str = "papercraft_form_input_shell_press_focus";
/// Shared corner radius for all form input shells.
pub(crate) const FORM_INPUT_RADIUS: u8 = 9;
/// Readable body text size for standard form inputs.
pub(crate) const FORM_INPUT_FONT_SIZE: f32 = 13.5;
/// Readable body text size for compact inline/search inputs.
pub(crate) const COMPACT_INPUT_FONT_SIZE: f32 = 13.0;
/// Monospace text size for hex color and page range inputs.
pub(crate) const MONO_INPUT_FONT_SIZE: f32 = 12.5;

/// Optional trailing adornment rendered inside the right edge of a form input shell.
pub(crate) enum FormInputTrailing {
    None,
    /// Displays a clickable `X` clear icon whenever the input text is non-empty.
    Clear(&'static str),
    /// Displays a solid green status badge with a crisp white checkmark and hover tooltip.
    GreenCheck(String),
    /// Displays an animated spinner while verifying input asynchronously.
    Checking(&'static str),
    /// Displays a semantic Lucide icon with a hover tooltip.
    Icon(Icon, Color32, String),
}

/// Configuration for a single-line, password, or multiline unified form input.
pub(crate) struct FormInputSpec<'a> {
    pub(crate) id: egui::Id,
    pub(crate) width: f32,
    pub(crate) height: f32,
    pub(crate) hint: &'a str,
    pub(crate) leading_icon: Option<Icon>,
    pub(crate) border_override: Option<Color32>,
    pub(crate) trailing: FormInputTrailing,
    pub(crate) char_limit: Option<usize>,
    pub(crate) monospace: bool,
    pub(crate) font_size: f32,
    pub(crate) allow_clipboard: bool,
}

impl<'a> FormInputSpec<'a> {
    /// Creates a standard `40px` form input spec (`13.5px` font).
    pub(crate) fn standard(id: egui::Id, width: f32, hint: &'a str) -> Self {
        Self {
            id,
            width,
            height: FORM_INPUT_HEIGHT,
            hint,
            leading_icon: None,
            border_override: None,
            trailing: FormInputTrailing::None,
            char_limit: None,
            monospace: false,
            font_size: FORM_INPUT_FONT_SIZE,
            allow_clipboard: true,
        }
    }

    /// Creates a compact `34px` form input spec (`13.0px` font) for search bars and inline rows.
    pub(crate) fn compact(id: egui::Id, width: f32, hint: &'a str) -> Self {
        Self {
            id,
            width,
            height: COMPACT_INPUT_HEIGHT,
            hint,
            leading_icon: None,
            border_override: None,
            trailing: FormInputTrailing::None,
            char_limit: None,
            monospace: false,
            font_size: COMPACT_INPUT_FONT_SIZE,
            allow_clipboard: true,
        }
    }

    pub(crate) fn height(mut self, height: f32) -> Self {
        self.height = height;
        self
    }

    pub(crate) fn leading_icon(mut self, icon: Option<Icon>) -> Self {
        self.leading_icon = icon;
        self
    }

    pub(crate) fn border_override(mut self, color: Option<Color32>) -> Self {
        self.border_override = color;
        self
    }

    pub(crate) fn trailing(mut self, trailing: FormInputTrailing) -> Self {
        self.trailing = trailing;
        self
    }

    pub(crate) fn char_limit(mut self, limit: usize) -> Self {
        self.char_limit = Some(limit);
        self
    }

    pub(crate) fn monospace(mut self, monospace: bool) -> Self {
        self.monospace = monospace;
        if monospace && (self.font_size - FORM_INPUT_FONT_SIZE).abs() < 0.01 {
            self.font_size = MONO_INPUT_FONT_SIZE;
        }
        self
    }

    pub(crate) fn font_size(mut self, size: f32) -> Self {
        self.font_size = size;
        self
    }

    pub(crate) fn allow_clipboard(mut self, allow: bool) -> Self {
        self.allow_clipboard = allow;
        self
    }
}

/// Interaction outcome returned by [`draw_text_input`], [`draw_password_input`], and
/// [`draw_multiline_input`].
pub(crate) struct FormInputOutcome {
    pub(crate) response: egui::Response,
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) box_rect: Rect,
    pub(crate) changed: bool,
    pub(crate) enter_pressed: bool,
    pub(crate) lost_focus: bool,
    pub(crate) paste_blocked: bool,
}

fn sanitize_dim(v: f32, fallback: f32, min: f32) -> f32 {
    if v.is_finite() {
        v.max(min)
    } else {
        fallback.max(min)
    }
}

/// Paints the canonical PaperCraft outlined form input shell (`t.field_bg` + subtle
/// `t.control_border()`, smooth hover lift, crisp `1.5px t.accent` focus ring).
pub(crate) fn paint_input_shell(
    ui: &egui::Ui,
    box_rect: Rect,
    edit_id: egui::Id,
    border_override: Option<Color32>,
    t: &Tokens,
) {
    let enabled = ui.is_enabled();
    let has_focus = enabled && ui.ctx().memory(|m| m.has_focus(edit_id));
    let is_hovered = enabled && !has_focus && ui.rect_contains_pointer(box_rect);
    let focus_t = crate::motion::hover_factor(ui.ctx(), edit_id.with("focus_t"), has_focus);
    let hover_t = crate::motion::hover_factor(ui.ctx(), edit_id.with("hover_t"), is_hovered);

    let rest_fill = if enabled {
        t.field_bg
    } else {
        crate::motion::lerp_color(t.field_bg, t.panel_bg, 0.5)
    };
    let hover_fill = crate::motion::lerp_color(rest_fill, t.accent_soft, 0.24);
    let fill = crate::motion::lerp_color(rest_fill, hover_fill, hover_t);

    let stroke = if let Some(semantic) = border_override {
        Stroke::new(
            crate::motion::lerp_f32(1.2, 1.5, focus_t),
            crate::motion::lerp_color(semantic, t.accent, focus_t),
        )
    } else if focus_t > 0.01 {
        Stroke::new(
            crate::motion::lerp_f32(1.0, 1.5, focus_t),
            crate::motion::lerp_color(t.control_border(), t.accent, focus_t),
        )
    } else {
        let base_border = if enabled {
            t.control_border()
        } else {
            t.hairline()
        };
        let hover_border = crate::motion::lerp_color(base_border, t.text_muted, 0.30);
        Stroke::new(
            1.0,
            crate::motion::lerp_color(base_border, hover_border, hover_t),
        )
    };

    let p = ui.painter();
    p.rect_filled(box_rect, CornerRadius::same(FORM_INPUT_RADIUS), fill);
    if stroke.width > 0.01 && stroke.color != Color32::TRANSPARENT {
        p.rect_stroke(
            box_rect,
            CornerRadius::same(FORM_INPUT_RADIUS),
            stroke,
            StrokeKind::Inside,
        );
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ClipboardEventAction {
    Keep,
    Drop,
    BlockPaste,
}

pub(crate) fn classify_clipboard_event(
    event: &egui::Event,
    has_focus: bool,
    pointer_inside: bool,
    box_rect: Rect,
    target_accesskit_id: egui::accesskit::NodeId,
) -> ClipboardEventAction {
    match event {
        egui::Event::Paste(_) if has_focus || pointer_inside => ClipboardEventAction::BlockPaste,
        egui::Event::MiddleClickPaste { pos, .. } if has_focus || box_rect.contains(*pos) => {
            ClipboardEventAction::BlockPaste
        }
        egui::Event::Copy | egui::Event::Cut if has_focus => ClipboardEventAction::Drop,
        egui::Event::AccessKitActionRequest(req)
            if req.target_node == target_accesskit_id
                && matches!(
                    req.action,
                    egui::accesskit::Action::ReplaceSelectedText
                        | egui::accesskit::Action::SetValue
                ) =>
        {
            ClipboardEventAction::BlockPaste
        }
        egui::Event::Key {
            key,
            pressed: true,
            modifiers,
            ..
        } if has_focus => {
            let cmd = modifiers.command || modifiers.ctrl;
            if (cmd && *key == egui::Key::V) || (modifiers.shift && *key == egui::Key::Insert) {
                ClipboardEventAction::BlockPaste
            } else if cmd && matches!(*key, egui::Key::C | egui::Key::X | egui::Key::Insert) {
                ClipboardEventAction::Drop
            } else {
                ClipboardEventAction::Keep
            }
        }
        _ => ClipboardEventAction::Keep,
    }
}

fn suppress_clipboard_events(ui: &egui::Ui, edit_id: egui::Id, box_rect: Rect) -> bool {
    let has_focus = ui.ctx().memory(|m| m.has_focus(edit_id));
    let pointer_inside = ui.rect_contains_pointer(box_rect);
    if !has_focus && !pointer_inside {
        return false;
    }
    let target_accesskit_id = edit_id.accesskit_id();
    let mut paste_blocked = false;
    ui.ctx().input_mut(|i| {
        i.events.retain(|event| {
            match classify_clipboard_event(
                event,
                has_focus,
                pointer_inside,
                box_rect,
                target_accesskit_id,
            ) {
                ClipboardEventAction::Keep => true,
                ClipboardEventAction::Drop => false,
                ClipboardEventAction::BlockPaste => {
                    paste_blocked = true;
                    false
                }
            }
        });
    });
    paste_blocked
}

fn font_id_for_spec(spec: &FormInputSpec<'_>) -> egui::FontId {
    let size = sanitize_dim(spec.font_size, FORM_INPUT_FONT_SIZE, 10.0);
    if spec.monospace {
        egui::FontId::monospace(size)
    } else {
        egui::FontId::proportional(size)
    }
}

fn leading_icon_size(height: f32) -> f32 {
    if height >= 38.0 {
        16.0
    } else if height >= 32.0 {
        15.0
    } else {
        14.0
    }
}

fn paint_trailing(
    ui: &mut egui::Ui,
    trailing: FormInputTrailing,
    value: &mut String,
    edit_resp: &egui::Response,
    t: &Tokens,
) -> bool {
    match trailing {
        FormInputTrailing::None => false,
        FormInputTrailing::Clear(tip) => {
            if value.is_empty() {
                return false;
            }
            let (clr_rect, clr_resp) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::click());
            if ui.is_rect_visible(clr_rect) {
                let hov_t = crate::motion::hover_factor(
                    ui.ctx(),
                    clr_resp.id.with("hov"),
                    clr_resp.hovered(),
                );
                let bg = crate::motion::lerp_color(Color32::TRANSPARENT, t.toolbar_bg, hov_t);
                let fg = crate::motion::lerp_color(t.icon_fg_muted, t.icon_fg, hov_t);
                ui.painter()
                    .rect_filled(clr_rect, CornerRadius::same(5), bg);
                paint_icon(ui.painter(), clr_rect.shrink(3.5), Icon::Close, fg);
            }
            if clr_resp
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(tip)
                .clicked()
            {
                value.clear();
                crate::mark_text_edit_programmatically_mutated(ui.ctx());
                edit_resp.request_focus();
                true
            } else {
                false
            }
        }
        FormInputTrailing::GreenCheck(tip) => {
            let (ir, icon_resp) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
            crate::account_modal::paint_green_check_badge(ui.painter(), ir, t);
            let _ = icon_resp.on_hover_text(tip);
            false
        }
        FormInputTrailing::Checking(tip) => {
            let resp = ui.add(egui::Spinner::new().size(14.0).color(t.accent_icon_fg()));
            let _ = resp.on_hover_text(tip);
            false
        }
        FormInputTrailing::Icon(icon, color, tip) => {
            let (ir, icon_resp) = ui.allocate_exact_size(Vec2::splat(15.0), Sense::hover());
            paint_icon(ui.painter(), ir, icon, color);
            let _ = icon_resp.on_hover_text(tip);
            false
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct ShellPressState {
    edit_id: egui::Id,
    released_pass: Option<u64>,
}

fn suppress_shell_focus_surrender(
    ui: &egui::Ui,
    box_rect: Rect,
    excluded_rect: Rect,
    edit_id: egui::Id,
) -> Option<egui::SurrenderFocusOn> {
    if !ui.is_enabled() || !ui.ctx().memory(|m| m.has_focus(edit_id)) {
        return None;
    }
    let (any_click, is_decidedly_dragging) =
        ui.input(|i| (i.pointer.any_click(), i.pointer.is_decidedly_dragging()));
    if !any_click || is_decidedly_dragging {
        return None;
    }
    let key = egui::Id::unique(SHELL_PRESS_FOCUS_ID);
    let pass = ui.ctx().cumulative_pass_nr();
    let stored_matches = ui
        .ctx()
        .data(|d| d.get_temp::<ShellPressState>(key))
        .is_some_and(|st| st.edit_id == edit_id && st.released_pass.is_none_or(|rp| rp == pass));
    let pointer_in_shell = ui.rect_contains_pointer(box_rect)
        && (!excluded_rect.is_positive() || !ui.rect_contains_pointer(excluded_rect));
    if !stored_matches && !pointer_in_shell {
        return None;
    }
    let prev = ui.ctx().options_mut(|o| {
        std::mem::replace(
            &mut o.input_options.surrender_focus_on,
            egui::SurrenderFocusOn::Never,
        )
    });
    Some(prev)
}

fn restore_shell_focus_surrender(ui: &egui::Ui, prev: Option<egui::SurrenderFocusOn>) {
    if let Some(prev) = prev {
        ui.ctx().options_mut(|o| {
            o.input_options.surrender_focus_on = prev;
        });
    }
}

fn preserve_shell_focus(
    ui: &egui::Ui,
    box_rect: Rect,
    excluded_rect: Rect,
    edit_id: egui::Id,
    resp: &egui::Response,
    suppressed_action: bool,
) {
    let pointer_in_shell = ui.rect_contains_pointer(box_rect)
        && (!excluded_rect.is_positive() || !ui.rect_contains_pointer(excluded_rect));
    let (primary_pressed, primary_released, primary_clicked, any_down, is_decidedly_dragging) = ui
        .input(|i| {
            (
                i.pointer.primary_pressed(),
                i.pointer.primary_released(),
                i.pointer.primary_clicked(),
                i.pointer.any_down(),
                i.pointer.is_decidedly_dragging(),
            )
        });
    let key = egui::Id::unique(SHELL_PRESS_FOCUS_ID);
    let pass = ui.ctx().cumulative_pass_nr();
    let stored = ui.ctx().data(|d| d.get_temp::<ShellPressState>(key));
    let active_stored = stored.filter(|st| st.released_pass.is_none_or(|rp| rp == pass));
    if stored.is_some() && active_stored.is_none() {
        ui.ctx().data_mut(|d| d.remove::<ShellPressState>(key));
    }

    if ui.is_enabled() && !suppressed_action && pointer_in_shell && primary_pressed {
        if !resp.has_focus() {
            resp.request_focus();
        }
        ui.ctx().data_mut(|d| {
            d.insert_temp(
                key,
                ShellPressState {
                    edit_id,
                    released_pass: (primary_released || primary_clicked).then_some(pass),
                },
            );
        });
    } else if let Some(st) = active_stored
        && st.edit_id == edit_id
    {
        if st.released_pass.is_none() && (primary_released || primary_clicked) {
            ui.ctx().data_mut(|d| {
                d.insert_temp(
                    key,
                    ShellPressState {
                        edit_id,
                        released_pass: Some(pass),
                    },
                );
            });
            if ui.is_enabled()
                && !suppressed_action
                && !is_decidedly_dragging
                && !resp.has_focus()
                && ui.ctx().memory(|m| m.focused()).is_none()
            {
                resp.request_focus();
            }
        } else if st.released_pass.is_none() && !any_down {
            ui.ctx().data_mut(|d| d.remove::<ShellPressState>(key));
        }
    } else if active_stored.is_none()
        && ui.is_enabled()
        && !suppressed_action
        && pointer_in_shell
        && primary_clicked
        && !resp.has_focus()
        && ui.ctx().memory(|m| m.focused()).is_none()
    {
        resp.request_focus();
    }
}

/// Allocates and renders a unified single-line form input.
pub(crate) fn draw_text_input(
    ui: &mut egui::Ui,
    spec: FormInputSpec<'_>,
    value: &mut String,
    t: &Tokens,
) -> FormInputOutcome {
    let avail_w = sanitize_dim(ui.available_width(), spec.width, 0.0);
    let input_w = sanitize_dim(spec.width, avail_w, 0.0).min(avail_w);
    let input_h = sanitize_dim(spec.height, FORM_INPUT_HEIGHT, 24.0);
    let (box_rect, _) = ui.allocate_exact_size(Vec2::new(input_w, input_h), Sense::hover());
    draw_text_input_in_rect(ui, box_rect, spec, value, t)
}

/// Renders a unified single-line form input inside an explicit `box_rect` (e.g., when
/// translating a slot rect for reject-shake animations).
pub(crate) fn draw_text_input_in_rect(
    ui: &mut egui::Ui,
    box_rect: Rect,
    spec: FormInputSpec<'_>,
    value: &mut String,
    t: &Tokens,
) -> FormInputOutcome {
    let edit_id = spec.id;
    paint_input_shell(ui, box_rect, edit_id, spec.border_override, t);

    let paste_blocked = if spec.allow_clipboard {
        false
    } else {
        suppress_clipboard_events(ui, edit_id, box_rect)
    };

    let pad_x = if box_rect.width() <= 110.0 { 8.0 } else { 11.0 };
    let inner_rect = box_rect.shrink2(Vec2::new(pad_x, 2.0));
    let icon_dim = leading_icon_size(box_rect.height());
    let spacing_x = 7.0_f32;
    let leading_w = if spec.leading_icon.is_some() {
        icon_dim + spacing_x
    } else {
        0.0
    };
    let has_trailing = match &spec.trailing {
        FormInputTrailing::None => false,
        FormInputTrailing::Clear(_) => !value.is_empty(),
        FormInputTrailing::GreenCheck(_)
        | FormInputTrailing::Checking(_)
        | FormInputTrailing::Icon(..) => true,
    };
    let trailing_w = if has_trailing { 22.0 + spacing_x } else { 0.0 };
    let text_w = (inner_rect.width() - leading_w - trailing_w).max(28.0);

    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(inner_rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    child.spacing_mut().item_spacing.x = spacing_x;
    child.spacing_mut().interact_size.y = inner_rect.height().max(0.0);
    child.set_width(inner_rect.width());

    if let Some(icon) = spec.leading_icon {
        let has_focus = child.is_enabled() && child.ctx().memory(|m| m.has_focus(edit_id));
        let icon_color = if has_focus {
            t.accent_icon_fg()
        } else {
            t.icon_fg_muted
        };
        let (ir, _) = child.allocate_exact_size(Vec2::splat(icon_dim), Sense::hover());
        paint_icon(child.painter(), ir, icon, icon_color);
    }

    let mut edit = egui::TextEdit::singleline(value)
        .id(edit_id)
        .desired_width(text_w)
        .min_size(Vec2::new(text_w, inner_rect.height().max(0.0)))
        .font(font_id_for_spec(&spec))
        .margin(egui::Margin::ZERO)
        .align(egui::Align2::LEFT_CENTER)
        .frame(egui::Frame::NONE)
        .hint_text(spec.hint);
    if let Some(limit) = spec.char_limit {
        edit = edit.char_limit(limit);
    }

    let trailing_right_zone = if has_trailing {
        Rect::from_min_max(
            egui::pos2(box_rect.right() - pad_x - 24.0, box_rect.top()),
            box_rect.max,
        )
    } else {
        Rect::NOTHING
    };
    let prev_surrender = suppress_shell_focus_surrender(ui, box_rect, trailing_right_zone, edit_id);
    let resp = child.add(edit);
    restore_shell_focus_surrender(ui, prev_surrender);
    let cleared = paint_trailing(&mut child, spec.trailing, value, &resp, t);
    preserve_shell_focus(ui, box_rect, trailing_right_zone, edit_id, &resp, cleared);
    let lost_focus = resp.lost_focus();
    let enter_pressed = lost_focus && child.input(|i| i.key_pressed(egui::Key::Enter));
    crate::record_text_edit_snapshot_with_hit_rect(
        child.ctx(),
        &resp,
        box_rect,
        value,
        false,
        false,
    );
    let changed = resp.changed() || cleared;

    FormInputOutcome {
        response: resp,
        box_rect,
        changed,
        enter_pressed,
        lost_focus,
        paste_blocked,
    }
}

/// Allocates and renders a unified single-line password input with an integrated eye toggle inside
/// the right edge of the shell.
pub(crate) fn draw_password_input(
    ui: &mut egui::Ui,
    spec: FormInputSpec<'_>,
    password: &mut String,
    show_password: &mut bool,
    t: &Tokens,
) -> FormInputOutcome {
    let avail_w = sanitize_dim(ui.available_width(), spec.width, 0.0);
    let input_w = sanitize_dim(spec.width, avail_w, 0.0).min(avail_w);
    let input_h = sanitize_dim(spec.height, FORM_INPUT_HEIGHT, 24.0);
    let (box_rect, _) = ui.allocate_exact_size(Vec2::new(input_w, input_h), Sense::hover());

    let edit_id = spec.id;
    paint_input_shell(ui, box_rect, edit_id, spec.border_override, t);

    let inner_rect = box_rect.shrink2(Vec2::new(11.0, 2.0));
    let icon_dim = leading_icon_size(box_rect.height());
    let spacing_x = 7.0_f32;
    let leading_w = if spec.leading_icon.is_some() {
        icon_dim + spacing_x
    } else {
        0.0
    };
    let toggle_w = 24.0_f32;
    let text_w = (inner_rect.width() - leading_w - toggle_w - spacing_x).max(32.0);

    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(inner_rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    child.spacing_mut().item_spacing.x = spacing_x;
    child.spacing_mut().interact_size.y = inner_rect.height().max(0.0);
    child.set_width(inner_rect.width());

    if let Some(icon) = spec.leading_icon {
        let has_focus = child.is_enabled() && child.ctx().memory(|m| m.has_focus(edit_id));
        let icon_color = if has_focus {
            t.accent_icon_fg()
        } else {
            t.icon_fg_muted
        };
        let (ir, _) = child.allocate_exact_size(Vec2::splat(icon_dim), Sense::hover());
        paint_icon(child.painter(), ir, icon, icon_color);
    }

    let mut edit = egui::TextEdit::singleline(password)
        .id(edit_id)
        .password(!*show_password)
        .desired_width(text_w)
        .min_size(Vec2::new(text_w, inner_rect.height().max(0.0)))
        .font(font_id_for_spec(&spec))
        .margin(egui::Margin::ZERO)
        .align(egui::Align2::LEFT_CENTER)
        .frame(egui::Frame::NONE)
        .hint_text(spec.hint);
    if let Some(limit) = spec.char_limit {
        edit = edit.char_limit(limit);
    }

    let eye_zone = Rect::from_min_max(
        egui::pos2(box_rect.right() - 11.0 - toggle_w, box_rect.top()),
        box_rect.max,
    );
    let prev_surrender = suppress_shell_focus_surrender(ui, box_rect, eye_zone, edit_id);
    let resp = child.add(edit);
    restore_shell_focus_surrender(ui, prev_surrender);

    let (btn_rect, btn_resp) = child.allocate_exact_size(Vec2::splat(24.0), Sense::click());
    if child.is_rect_visible(btn_rect) {
        let hover_t =
            crate::motion::hover_factor(child.ctx(), btn_resp.id.with("hov"), btn_resp.hovered());
        let bg = crate::motion::lerp_color(Color32::TRANSPARENT, t.toolbar_bg, hover_t);
        let fg = crate::motion::lerp_color(t.icon_fg_muted, t.icon_fg, hover_t);
        child
            .painter()
            .rect_filled(btn_rect, CornerRadius::same(6), bg);
        let icon = if *show_password {
            Icon::EyeOff
        } else {
            Icon::Eye
        };
        paint_icon(child.painter(), btn_rect.shrink(4.0), icon, fg);
    }
    let tip = if *show_password {
        "Hide password"
    } else {
        "Show password"
    };
    let toggle_clicked = btn_resp
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tip)
        .clicked();
    if toggle_clicked {
        *show_password = !*show_password;
    }
    preserve_shell_focus(ui, box_rect, btn_rect, edit_id, &resp, toggle_clicked);
    let lost_focus = resp.lost_focus();
    let enter_pressed = lost_focus && child.input(|i| i.key_pressed(egui::Key::Enter));
    crate::record_text_edit_snapshot_with_hit_rect(
        child.ctx(),
        &resp,
        box_rect,
        password,
        false,
        true,
    );

    let changed = resp.changed();
    FormInputOutcome {
        response: resp,
        box_rect,
        changed,
        enter_pressed,
        lost_focus,
        paste_blocked: false,
    }
}

/// Allocates and renders a unified multiline form input (e.g., recovery keys).
pub(crate) fn draw_multiline_input(
    ui: &mut egui::Ui,
    spec: FormInputSpec<'_>,
    value: &mut String,
    desired_rows: usize,
    t: &Tokens,
) -> FormInputOutcome {
    let avail_w = sanitize_dim(ui.available_width(), spec.width, 0.0);
    let input_w = sanitize_dim(spec.width, avail_w, 0.0).min(avail_w);
    let input_h = sanitize_dim(spec.height, 64.0, 44.0);
    let (box_rect, _) = ui.allocate_exact_size(Vec2::new(input_w, input_h), Sense::hover());

    let edit_id = spec.id;
    paint_input_shell(ui, box_rect, edit_id, spec.border_override, t);

    let inner_rect = box_rect.shrink2(Vec2::new(11.0, 8.0));
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(inner_rect)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    child.set_width(inner_rect.width());

    let mut edit = egui::TextEdit::multiline(value)
        .id(edit_id)
        .desired_rows(desired_rows.max(1))
        .desired_width(inner_rect.width())
        .font(font_id_for_spec(&spec))
        .margin(egui::Margin::ZERO)
        .frame(egui::Frame::NONE)
        .hint_text(spec.hint);
    if let Some(limit) = spec.char_limit {
        edit = edit.char_limit(limit);
    }

    let prev_surrender = suppress_shell_focus_surrender(ui, box_rect, Rect::NOTHING, edit_id);
    let resp = child.add_sized(inner_rect.size(), edit);
    restore_shell_focus_surrender(ui, prev_surrender);
    preserve_shell_focus(ui, box_rect, Rect::NOTHING, edit_id, &resp, false);
    crate::record_text_edit_snapshot_with_hit_rect(
        child.ctx(),
        &resp,
        box_rect,
        value,
        true,
        false,
    );
    let lost_focus = resp.lost_focus();
    let changed = resp.changed();

    FormInputOutcome {
        response: resp,
        box_rect,
        changed,
        enter_pressed: false,
        lost_focus,
        paste_blocked: false,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use egui::{Shape, epaint::ClippedShape};
    use papercraft_doc::{InfiniteThemeConfig, UiTheme};

    fn collect_rect_fills(shapes: &[ClippedShape]) -> Vec<(Rect, Color32, Stroke)> {
        fn visit(shape: &Shape, out: &mut Vec<(Rect, Color32, Stroke)>) {
            match shape {
                Shape::Rect(r) => out.push((r.rect, r.fill, r.stroke)),
                Shape::Vec(items) => {
                    for item in items {
                        visit(item, out);
                    }
                }
                _ => {}
            }
        }
        let mut out = Vec::new();
        for cs in shapes {
            visit(&cs.shape, &mut out);
        }
        out
    }

    #[test]
    fn form_inputs_adapt_to_light_dark_and_infinite_themes_with_consistent_height_and_outline() {
        let themes = [
            Tokens::for_theme(UiTheme::Light),
            Tokens::for_theme(UiTheme::Dark),
            Tokens::for_theme_with_infinite(
                UiTheme::Dark,
                InfiniteThemeConfig {
                    enabled: true,
                    hue_degrees: 165.0,
                    saturation_percent: 120.0,
                    ..InfiniteThemeConfig::default()
                },
            ),
        ];

        for t in themes {
            let ctx = egui::Context::default();
            let mut text = String::new();
            let mut password = String::new();
            let mut show_pw = false;
            let mut std_rect = Rect::NOTHING;
            let mut compact_rect = Rect::NOTHING;
            let mut pw_rect = Rect::NOTHING;

            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(520.0, 320.0),
                    )),
                    ..Default::default()
                },
                |ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        let r1 = draw_text_input(
                            ui,
                            FormInputSpec::standard(
                                egui::Id::unique("test_std_input"),
                                260.0,
                                "you@example.com",
                            )
                            .leading_icon(Some(Icon::Inbox)),
                            &mut text,
                            &t,
                        );
                        std_rect = r1.box_rect;

                        let r2 = draw_text_input(
                            ui,
                            FormInputSpec::compact(
                                egui::Id::unique("test_compact_input"),
                                220.0,
                                "Search...",
                            )
                            .leading_icon(Some(Icon::Search))
                            .trailing(FormInputTrailing::Clear("Clear")),
                            &mut text,
                            &t,
                        );
                        compact_rect = r2.box_rect;

                        let r3 = draw_password_input(
                            ui,
                            FormInputSpec::standard(
                                egui::Id::unique("test_pw_input"),
                                260.0,
                                "Password",
                            )
                            .leading_icon(Some(Icon::Lock)),
                            &mut password,
                            &mut show_pw,
                            &t,
                        );
                        pw_rect = r3.box_rect;
                    });
                },
            );

            assert!((std_rect.height() - FORM_INPUT_HEIGHT).abs() < 0.5);
            assert!((compact_rect.height() - COMPACT_INPUT_HEIGHT).abs() < 0.5);
            assert!((pw_rect.height() - FORM_INPUT_HEIGHT).abs() < 0.5);

            let rects = collect_rect_fills(&out.shapes);
            assert!(
                rects
                    .iter()
                    .any(|(r, fill, _)| (*r == std_rect) && *fill == t.field_bg),
                "standard input should fill with theme field_bg {:?}",
                t.field_bg
            );
            assert!(
                rects
                    .iter()
                    .any(|(r, _, stroke)| (*r == std_rect) && stroke.color == t.control_border()),
                "standard input should outline with theme control_border {:?}",
                t.control_border()
            );
            assert!(
                rects
                    .iter()
                    .any(|(r, fill, _)| (*r == pw_rect) && *fill == t.field_bg),
                "password input should fill with theme field_bg {:?}",
                t.field_bg
            );
            out.drop_without_applying_deltas();
        }
    }

    #[test]
    fn form_input_sanitizes_non_finite_dimensions() {
        let ctx = egui::Context::default();
        let t = Tokens::for_theme(UiTheme::Light);
        let mut buf = String::new();
        let mut box_rect = Rect::NOTHING;
        let out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(400.0, 200.0),
                )),
                ..Default::default()
            },
            |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let res = draw_text_input(
                        ui,
                        FormInputSpec::standard(
                            egui::Id::unique("test_nan_input"),
                            f32::NAN,
                            "Hint",
                        )
                        .height(f32::INFINITY)
                        .font_size(f32::NAN),
                        &mut buf,
                        &t,
                    );
                    box_rect = res.box_rect;
                });
            },
        );
        assert!(box_rect.width().is_finite() && box_rect.height().is_finite());
        assert!((box_rect.height() - FORM_INPUT_HEIGHT).abs() < 0.5);
        out.drop_without_applying_deltas();
    }
}

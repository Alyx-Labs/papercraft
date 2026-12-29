//! Account encryption modals: Encryption Mode Selection (Standard vs Maximum Privacy E2EE),
//! Recovery Key confirmation + `.txt` download, Account Unlock / Recovery, and persistent
//! non-recoverable E2EE visual indicator helpers.

use std::sync::Arc;

use egui::{Margin, RichText, Sense, Stroke, Vec2};
use papercraft_sync::{
    AccountDek, AccountKeyContext, RecoveryKey, create_key_bundle, unwrap_dek_with_password,
    unwrap_dek_with_recovery_key,
};
use papercraft_sync_protocol::{
    AccountEncryptionMode, E2eeKdfParams, E2eeKeyBundle, validate_password,
};
use zeroize::Zeroizing;

use crate::icons::{
    Icon, RadioVisualState, SquareButtonSpec, SwitchOption, animated_checkbox_row,
    compact_icon_button, paint_animated_radio, paint_icon, segmented_switch,
    sized_tinted_icon_button,
};
use crate::inspector::{card_frame, recessed_well_frame};
use crate::modal::{
    ActiveModal, danger_action_button, primary_action_button, secondary_action_button,
};
use crate::sync_worker::{EncryptionSetupMode, SyncWorkerCommand};
use crate::theme::Tokens;
use crate::{FileDialogKind, PaperCraftApp};

/// Consistent plain-English tooltip shown on every persistent non-recoverable E2EE icon.
pub const E2EE_NON_RECOVERABLE_TOOLTIP: &str = "Maximum Privacy (End-to-End Encrypted): Only you hold the encryption keys. If you lose both your password and your Recovery Key, Paper Craft Sync cannot recover your notebooks.";

/// Paints the subtle persistent non-recoverable E2EE icon (`Icon::ShieldKey`) with hover,
/// focus, and tap tooltip support across compact account switcher rows.
pub(crate) fn draw_e2ee_non_recoverable_indicator(
    ui: &mut egui::Ui,
    size: f32,
    t: &Tokens,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    paint_icon(ui.painter(), rect, Icon::ShieldKey, t.warning_fg);
    resp.on_hover_text(E2EE_NON_RECOVERABLE_TOOLTIP)
}

/// Renders a standard tactile UI icon button (`30×30` surface button) displaying the active
/// account's encryption icon. Clicking opens [`ActiveModal::EncryptionInfo`].
pub(crate) fn draw_encryption_info_button(
    ui: &mut egui::Ui,
    mode: AccountEncryptionMode,
    t: &Tokens,
) -> egui::Response {
    let (icon, tint, tip) = match mode {
        AccountEncryptionMode::EndToEnd => (
            Icon::ShieldKey,
            t.warning_fg,
            format!(
                "{E2EE_NON_RECOVERABLE_TOOLTIP}\n\nClick to view encryption and recovery details."
            ),
        ),
        AccountEncryptionMode::ServerManaged => (
            Icon::Lock,
            t.accent,
            "Standard Encryption (Server-Managed Recovery) — Click to view encryption and recovery details.".to_string(),
        ),
        AccountEncryptionMode::Unencrypted => (
            Icon::LockOpen,
            t.warning_fg,
            "Unencrypted synced account — Click to view encryption details and options.".to_string(),
        ),
    };
    let resp = sized_tinted_icon_button(
        ui,
        icon,
        SquareButtonSpec {
            size: 30.0,
            icon_dim: 17.0,
            corner_radius: 9,
        },
        tint,
        true,
        t,
    );
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::Role::Button,
            true,
            match mode {
                AccountEncryptionMode::EndToEnd => "End-to-End Encryption details",
                AccountEncryptionMode::ServerManaged => "Standard Encryption details",
                AccountEncryptionMode::Unencrypted => "Account encryption details",
            },
        )
    });
    resp.on_hover_text(tip)
}

/// Pending synced-account flow waiting on [`ActiveModal::EncryptionModeChoice`].
#[derive(Clone, Debug)]
pub enum PendingEncryptionChoiceAction {
    Register {
        server_url: String,
        email: String,
        username: Option<String>,
        password: Zeroizing<String>,
        display_name: Option<String>,
        device_name: String,
    },
    ConvertLocalAccount {
        server_url: String,
        source_profile_id: String,
        source_nickname: String,
        email: String,
        password: Zeroizing<String>,
        device_name: String,
        upload_batch: Box<papercraft_sync::SyncBatch>,
    },
    UpgradeExistingAccount {
        server_url: String,
    },
}

/// UI state for [`ActiveModal::EncryptionModeChoice`].
#[derive(Clone)]
pub struct EncryptionModeChoiceState {
    pub action: Option<PendingEncryptionChoiceAction>,
    pub selected_mode: AccountEncryptionMode,
    pub confirmed: bool,
    pub busy: bool,
    pub error: Option<String>,
}

impl Default for EncryptionModeChoiceState {
    fn default() -> Self {
        Self {
            action: None,
            selected_mode: AccountEncryptionMode::ServerManaged,
            confirmed: false,
            busy: false,
            error: None,
        }
    }
}

impl std::fmt::Debug for EncryptionModeChoiceState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EncryptionModeChoiceState")
            .field("has_action", &self.action.is_some())
            .field("selected_mode", &self.selected_mode)
            .field("confirmed", &self.confirmed)
            .field("busy", &self.busy)
            .field("error", &self.error)
            .finish()
    }
}

impl EncryptionModeChoiceState {
    /// Clears sensitive drafts and resets selection back to the default recommended mode.
    pub fn clear(&mut self) {
        self.action = None;
        self.selected_mode = AccountEncryptionMode::ServerManaged;
        self.confirmed = false;
        self.busy = false;
        self.error = None;
    }
}

/// Action awaiting confirmation in [`ActiveModal::E2eeRecoveryKey`].
#[derive(Clone, Debug)]
pub enum PendingE2eeAction {
    Register {
        server_url: String,
        email: String,
        username: Option<String>,
        password: Zeroizing<String>,
        display_name: Option<String>,
        device_name: String,
    },
    ConvertLocalAccount {
        server_url: String,
        source_profile_id: String,
        source_nickname: String,
        email: String,
        password: Zeroizing<String>,
        device_name: String,
        upload_batch: Box<papercraft_sync::SyncBatch>,
    },
    UpgradeExistingAccount {
        server_url: String,
    },
    UpgradeStandardToE2ee {
        server_url: String,
    },
    RotateRecoveryKey {
        server_url: String,
    },
}

/// UI draft state for [`ActiveModal::E2eeRecoveryKey`].
#[derive(Clone, Default)]
pub struct E2eeRecoveryModalState {
    pub action: Option<PendingE2eeAction>,
    pub dek: Option<Arc<AccountDek>>,
    pub recovery_key: Option<Arc<RecoveryKey>>,
    pub confirmed_saved: bool,
    pub confirmed_no_server_recovery: bool,
    pub copied_feedback: bool,
    pub saved_txt_feedback: bool,
    pub password_confirm: Zeroizing<String>,
    pub show_password: bool,
    pub busy: bool,
    pub error: Option<String>,
}

impl std::fmt::Debug for E2eeRecoveryModalState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("E2eeRecoveryModalState")
            .field("has_action", &self.action.is_some())
            .field("confirmed_saved", &self.confirmed_saved)
            .field(
                "confirmed_no_server_recovery",
                &self.confirmed_no_server_recovery,
            )
            .field("busy", &self.busy)
            .field("error", &self.error)
            .finish()
    }
}

impl E2eeRecoveryModalState {
    /// Clears all sensitive buffers (zeroizing passwords and dropping DEK/RecoveryKey refs).
    pub fn clear(&mut self) {
        self.action = None;
        self.dek = None;
        self.recovery_key = None;
        self.confirmed_saved = false;
        self.confirmed_no_server_recovery = false;
        self.copied_feedback = false;
        self.saved_txt_feedback = false;
        self.password_confirm = Zeroizing::new(String::new());
        self.show_password = false;
        self.busy = false;
        self.error = None;
    }

    pub(crate) fn subtitle(&self) -> &'static str {
        match self.action.as_ref() {
            Some(PendingE2eeAction::RotateRecoveryKey { .. }) => {
                "Your previous recovery key will stop working once saved."
            }
            Some(PendingE2eeAction::UpgradeStandardToE2ee { .. }) => {
                "Switches your account to End-to-End Encryption without re-encrypting notebooks. Server-managed recovery will be permanently removed."
            }
            _ => {
                "Encrypts notebooks locally and on the server. Paper Craft Sync cannot reset this key."
            }
        }
    }
}

/// Active unlock mode tab inside [`ActiveModal::E2eeUnlock`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum E2eeUnlockMode {
    #[default]
    Password,
    RecoveryKey,
}

/// UI draft state for [`ActiveModal::E2eeUnlock`].
#[derive(Clone, Default)]
pub struct E2eeUnlockModalState {
    pub mode: E2eeUnlockMode,
    pub password: Zeroizing<String>,
    pub show_password: bool,
    pub recovery_key_input: Zeroizing<String>,
    pub rewrap_new_password: Zeroizing<String>,
    pub rewrap_confirm_password: Zeroizing<String>,
    pub show_rewrap_prompt: bool,
    pub post_password_reset_hint: bool,
    pub remember_on_device: bool,
    pub busy: bool,
    pub error: Option<String>,
    pub unlocked_dek_for_rewrap: Option<Arc<AccountDek>>,
}

impl std::fmt::Debug for E2eeUnlockModalState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("E2eeUnlockModalState")
            .field("mode", &self.mode)
            .field("show_rewrap_prompt", &self.show_rewrap_prompt)
            .field("post_password_reset_hint", &self.post_password_reset_hint)
            .field("remember_on_device", &self.remember_on_device)
            .field("busy", &self.busy)
            .field("error", &self.error)
            .finish()
    }
}

impl E2eeUnlockModalState {
    /// Clears sensitive inputs while defaulting `remember_on_device` to `true`.
    pub fn reset(&mut self) {
        self.mode = E2eeUnlockMode::Password;
        self.password = Zeroizing::new(String::new());
        self.show_password = false;
        self.recovery_key_input = Zeroizing::new(String::new());
        self.rewrap_new_password = Zeroizing::new(String::new());
        self.rewrap_confirm_password = Zeroizing::new(String::new());
        self.show_rewrap_prompt = false;
        self.post_password_reset_hint = false;
        self.remember_on_device = true;
        self.busy = false;
        self.error = None;
        self.unlocked_dek_for_rewrap = None;
    }
}

/// Opens [`ActiveModal::EncryptionModeChoice`] with Standard Encryption pre-selected by default.
pub fn open_encryption_mode_choice_modal(
    app: &mut PaperCraftApp,
    action: PendingEncryptionChoiceAction,
) {
    app.view.encryption_mode_choice.clear();
    app.view.encryption_mode_choice.action = Some(action);
    app.view.encryption_mode_choice.selected_mode = AccountEncryptionMode::ServerManaged;
    crate::modal::open(app, ActiveModal::EncryptionModeChoice);
}

/// Generates a fresh DEK (or reuses the active DEK on Standard->E2EE / rotation) and opens
/// [`ActiveModal::E2eeRecoveryKey`].
pub fn open_recovery_key_modal(
    app: &mut PaperCraftApp,
    action: PendingE2eeAction,
) -> Result<(), String> {
    let dek = match &action {
        PendingE2eeAction::RotateRecoveryKey { .. }
        | PendingE2eeAction::UpgradeStandardToE2ee { .. } => app
            .session
            .active_account_key_context()
            .map(|ctx| Arc::clone(ctx.dek()))
            .ok_or_else(|| {
                "Unlock this synced account before changing its encryption keys.".to_string()
            })?,
        _ => Arc::new(AccountDek::generate().map_err(|e| e.to_string())?),
    };
    let recovery_key = Arc::new(RecoveryKey::generate().map_err(|e| e.to_string())?);
    app.view.e2ee_recovery.clear();
    app.view.e2ee_recovery.action = Some(action);
    app.view.e2ee_recovery.dek = Some(dek);
    app.view.e2ee_recovery.recovery_key = Some(recovery_key);
    crate::modal::open(app, ActiveModal::E2eeRecoveryKey);
    Ok(())
}

/// Opens [`ActiveModal::E2eeUnlock`] when the active synced account is locked.
pub fn open_unlock_modal(app: &mut PaperCraftApp) {
    app.view.e2ee_unlock.reset();
    crate::modal::open(app, ActiveModal::E2eeUnlock);
}

/// Opens [`ActiveModal::E2eeUnlock`] directly on the Recovery Key tab after a login password reset
/// on an End-to-End Encrypted account.
pub fn open_unlock_modal_for_e2ee_password_reset(app: &mut PaperCraftApp) {
    app.view.e2ee_unlock.reset();
    app.view.e2ee_unlock.mode = E2eeUnlockMode::RecoveryKey;
    app.view.e2ee_unlock.post_password_reset_hint = true;
    crate::modal::open(app, ActiveModal::E2eeUnlock);
}

fn format_recovery_key_two_rows(formatted: &str) -> (String, String) {
    let parts: Vec<&str> = formatted.split('-').collect();
    let mid = parts.len().div_ceil(2);
    let top = parts[..mid].join("-");
    let bottom = parts[mid..].join("-");
    (top, bottom)
}

fn recovery_account_label_and_server(app: &PaperCraftApp) -> (String, String) {
    match app.view.e2ee_recovery.action.as_ref() {
        Some(PendingE2eeAction::Register {
            email, server_url, ..
        })
        | Some(PendingE2eeAction::ConvertLocalAccount {
            email, server_url, ..
        }) => (email.clone(), server_url.clone()),
        Some(
            PendingE2eeAction::UpgradeExistingAccount { server_url }
            | PendingE2eeAction::UpgradeStandardToE2ee { server_url }
            | PendingE2eeAction::RotateRecoveryKey { server_url },
        ) => {
            let label = app
                .session
                .active_account_session()
                .map(|s| s.user.primary_label())
                .unwrap_or_else(|| "PaperCraft Account".to_string());
            (label, server_url.clone())
        }
        None => ("PaperCraft Account".to_string(), String::new()),
    }
}

fn sanitize_recovery_filename_slug(raw: &str) -> String {
    let slug: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let trimmed = slug.trim_matches('-');
    if trimmed.is_empty() {
        "account".to_string()
    } else {
        trimmed.chars().take(32).collect()
    }
}

/// Formats the plain-text recovery key backup file exported via the **Download `.txt`** button.
pub(crate) fn format_recovery_key_txt(
    account: &str,
    server_url: &str,
    formatted_key: &str,
) -> String {
    let mut out = String::new();
    out.push_str("PaperCraft Recovery Key (Maximum Privacy / End-to-End Encrypted)\n");
    out.push_str("===============================================================\n\n");
    out.push_str(&format!("Account : {account}\n"));
    if !server_url.trim().is_empty() {
        out.push_str(&format!("Server  : {server_url}\n"));
    }
    out.push_str(&format!("\nRecovery Key:\n{formatted_key}\n\n"));
    out.push_str(
        "Keep this file in a safe offline location and do not share it.\n\
         If you forget your password and lose this Recovery Key, Paper Craft Sync\n\
         cannot recover your encrypted notebooks.\n",
    );
    out
}

fn trigger_download_recovery_key_txt(app: &mut PaperCraftApp, formatted_key: &str) {
    let (account, server_url) = recovery_account_label_and_server(app);
    let slug = sanitize_recovery_filename_slug(&account);
    let default_name = format!("papercraft-recovery-key-{slug}.txt");
    let content = Zeroizing::new(format_recovery_key_txt(
        &account,
        &server_url,
        formatted_key,
    ));

    if let Some(pick_save) = app.hooks.pick_save_path.as_mut() {
        if let Some(path) = pick_save(FileDialogKind::Text, &default_name) {
            match papercraft_sync::write_bytes_atomic_private(&path, content.as_bytes()) {
                Ok(()) => {
                    app.view.e2ee_recovery.saved_txt_feedback = true;
                    app.view.e2ee_recovery.error = None;
                }
                Err(err) => {
                    app.view.e2ee_recovery.error =
                        Some(format!("Could not save recovery key file: {err}"));
                }
            }
        }
        return;
    }

    if let Some(save_bytes) = app.hooks.save_bytes_dialog.as_mut() {
        save_bytes(
            FileDialogKind::Text,
            &default_name,
            content.as_bytes().to_vec(),
        );
        app.view.e2ee_recovery.saved_txt_feedback = true;
        app.view.e2ee_recovery.error = None;
        return;
    }

    app.view.e2ee_recovery.error = Some(
        "File saving is unavailable in this environment. Use Copy to save your recovery key."
            .to_string(),
    );
}

fn draw_callout_banner(
    ui: &mut egui::Ui,
    accent_color: egui::Color32,
    icon: Icon,
    message: &str,
    opacity: f32,
    t: &Tokens,
) -> egui::Response {
    let inner_opacity = crate::motion::clamp01(opacity);
    let resp = crate::squircle::SquircleFrame::new()
        .fill(accent_color.gamma_multiply(0.10))
        .stroke(Stroke::new(1.0, accent_color.gamma_multiply(0.35)))
        .corner_radius(10)
        .inner_margin(Margin::symmetric(12, 10))
        .show(ui, |ui| {
            let full_w = ui.available_width().max(40.0);
            ui.set_width(full_w);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let icon_sz = 16.0_f32;
                let (icon_slot, _) = ui.allocate_exact_size(Vec2::splat(icon_sz), Sense::hover());
                paint_icon(
                    ui.painter(),
                    icon_slot,
                    icon,
                    accent_color.gamma_multiply(inner_opacity),
                );
                let text_w = (full_w - icon_sz - 8.0).max(40.0);
                let mut job = egui::text::LayoutJob::single_section(
                    message.to_string(),
                    egui::TextFormat {
                        font_id: egui::FontId::proportional(11.8),
                        color: t.text.gamma_multiply(inner_opacity),
                        ..Default::default()
                    },
                );
                job.wrap.max_width = text_w;
                let galley = ui.painter().layout_job(job);
                let text_h = galley.size().y.max(icon_sz);
                let (text_rect, _) =
                    ui.allocate_exact_size(Vec2::new(text_w, text_h), Sense::hover());
                let text_y = if text_h > icon_sz + 1.0 {
                    text_rect.top()
                } else {
                    text_rect.center().y - galley.size().y * 0.5
                };
                ui.painter().galley_with_override_text_color(
                    egui::pos2(text_rect.left(), text_y),
                    galley,
                    t.text.gamma_multiply(inner_opacity),
                );
            });
        });
    #[cfg(test)]
    ui.ctx().data_mut(|d| {
        d.insert_temp(
            egui::Id::unique("papercraft_test_e2ee_callout_rect"),
            resp.response.rect,
        );
    });
    resp.response
}

#[allow(clippy::too_many_arguments)]
fn draw_encryption_mode_card(
    ui: &mut egui::Ui,
    id_salt: &str,
    selected: bool,
    enabled: bool,
    icon: Icon,
    icon_color: egui::Color32,
    title: &str,
    badge: Option<(&str, egui::Color32)>,
    description: &str,
    t: &Tokens,
) -> bool {
    let card_id = ui.make_persistent_id(id_salt);
    let prev_hovered = ui.ctx().data(|d| {
        d.get_temp::<bool>(card_id.with("prev_hov"))
            .unwrap_or(false)
    });
    let prev_pressed = ui.ctx().data(|d| {
        d.get_temp::<bool>(card_id.with("prev_prs"))
            .unwrap_or(false)
    });

    let sel_t = crate::motion::select_factor(ui.ctx(), card_id.with("sel"), selected);
    let hov_t = crate::motion::hover_factor(ui.ctx(), card_id.with("hov"), enabled && prev_hovered);
    let press_t =
        crate::motion::press_factor(ui.ctx(), card_id.with("prs"), enabled && prev_pressed);
    let enabled_t = crate::motion::enabled_factor(ui.ctx(), card_id.with("en"), enabled);

    let rest_fill = crate::motion::lerp_color(t.field_bg, t.toolbar_bg, hov_t * 0.55);
    let active_fill = crate::motion::lerp_color(
        t.accent.gamma_multiply(0.08),
        t.accent.gamma_multiply(0.11),
        hov_t * 0.5,
    );
    let mut fill = crate::motion::lerp_color(rest_fill, active_fill, sel_t);
    if press_t > 0.001 {
        fill = crate::motion::lerp_color(fill, t.text.gamma_multiply(0.07), press_t * 0.35);
    }
    let rest_stroke_col =
        crate::motion::lerp_color(t.surface_rim(), t.accent.gamma_multiply(0.45), hov_t);
    let stroke_col = crate::motion::lerp_color(rest_stroke_col, t.accent, sel_t);
    let stroke_w = crate::motion::lerp_f32(1.0, 1.5, sel_t);
    let eff_icon_color = crate::motion::lerp_color(
        icon_color.gamma_multiply(0.80),
        icon_color,
        sel_t.max(hov_t),
    );

    let frame_resp = crate::squircle::SquircleFrame::new()
        .fill(fill)
        .stroke(Stroke::new(stroke_w, stroke_col))
        .corner_radius(10)
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            let inner_w = ui.available_width().max(60.0);
            ui.set_width(inner_w);
            ui.spacing_mut().item_spacing.y = 5.0;
            let show_inline_badge = inner_w >= 340.0;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 7.0;
                let (radio_slot, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
                paint_animated_radio(
                    ui,
                    radio_slot.center(),
                    card_id,
                    RadioVisualState {
                        selected,
                        hovered: prev_hovered,
                        pressed: prev_pressed,
                        enabled,
                    },
                    t,
                );
                let (ir, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                paint_icon(
                    ui.painter(),
                    ir,
                    icon,
                    eff_icon_color.gamma_multiply(crate::motion::lerp_f32(0.55, 1.0, enabled_t)),
                );
                ui.add(egui::Label::new(crate::theme::ui_label_strong(title, 13.0, t.text)).wrap());
                if show_inline_badge && let Some((badge_text, badge_color)) = badge {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let badge_alpha = crate::motion::lerp_f32(0.75, 1.0, sel_t.max(hov_t));
                        crate::squircle::SquircleFrame::new()
                            .fill(badge_color.gamma_multiply(0.14 * badge_alpha))
                            .stroke(Stroke::new(
                                1.0,
                                badge_color.gamma_multiply(0.45 * badge_alpha),
                            ))
                            .corner_radius(8)
                            .inner_margin(Margin::symmetric(8, 2))
                            .show(ui, |ui| {
                                ui.label(crate::theme::ui_label_strong(
                                    badge_text,
                                    11.0,
                                    badge_color,
                                ));
                            });
                    });
                }
            });
            if !show_inline_badge && let Some((badge_text, badge_color)) = badge {
                crate::squircle::SquircleFrame::new()
                    .fill(badge_color.gamma_multiply(0.14))
                    .stroke(Stroke::new(1.0, badge_color.gamma_multiply(0.45)))
                    .corner_radius(8)
                    .inner_margin(Margin::symmetric(8, 2))
                    .show(ui, |ui| {
                        ui.label(crate::theme::ui_label_strong(badge_text, 11.0, badge_color));
                    });
            }
            ui.add(
                egui::Label::new(RichText::new(description).size(11.8).color(t.text_muted)).wrap(),
            );
        });
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let card_resp = ui.interact(frame_resp.response.rect, card_id, sense);
    let now_hovered = enabled && card_resp.hovered();
    let now_pressed = enabled && card_resp.is_pointer_button_down_on();
    if now_hovered != prev_hovered {
        ui.ctx()
            .data_mut(|d| d.insert_temp(card_id.with("prev_hov"), now_hovered));
        ui.ctx().request_repaint();
    }
    if now_pressed != prev_pressed {
        ui.ctx()
            .data_mut(|d| d.insert_temp(card_id.with("prev_prs"), now_pressed));
        ui.ctx().request_repaint();
    }
    if enabled {
        card_resp
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked()
    } else {
        false
    }
}

/// Renders the Encryption Mode Choice modal body (Standard Encryption vs Maximum Privacy E2EE).
pub(crate) fn render_mode_choice_body(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    t: &Tokens,
) -> bool {
    let selected = app.view.encryption_mode_choice.selected_mode;
    let is_standard = selected != AccountEncryptionMode::EndToEnd;
    let busy = app.view.encryption_mode_choice.busy;

    ui.spacing_mut().item_spacing.y = 10.0;
    ui.add(
        egui::Label::new(
            RichText::new(
                "Both modes encrypt your notebooks on your device and on Paper Craft Sync. Choose how account recovery should work:",
            )
            .size(12.2)
            .color(t.text_muted),
        )
        .wrap(),
    );

    if draw_encryption_mode_card(
        ui,
        "enc_choice_standard_card",
        is_standard,
        !busy,
        Icon::Lock,
        t.accent,
        "Standard Encryption",
        Some(("Recommended", t.accent)),
        "Encrypted on your device and on the server. If you forget your password, the server can help you reset it and recover your notebooks.",
        t,
    ) && !busy
        && !is_standard
    {
        app.view.encryption_mode_choice.selected_mode = AccountEncryptionMode::ServerManaged;
        app.view.encryption_mode_choice.confirmed = false;
        app.view.encryption_mode_choice.error = None;
    }

    if draw_encryption_mode_card(
        ui,
        "enc_choice_e2ee_card",
        !is_standard,
        !busy,
        Icon::ShieldKey,
        t.warning_fg,
        "Maximum Privacy (End-to-End Encrypted)",
        Some(("Zero-Knowledge", t.warning_fg)),
        "Only you hold the encryption keys. If you lose both your password and your Recovery Key, nobody (including the server) can recover your notebooks.",
        t,
    ) && !busy
        && is_standard
    {
        app.view.encryption_mode_choice.selected_mode = AccountEncryptionMode::EndToEnd;
        app.view.encryption_mode_choice.confirmed = false;
        app.view.encryption_mode_choice.error = None;
    }

    let mode_t = crate::motion::select_factor(
        ui.ctx(),
        ui.make_persistent_id("enc_choice_mode_blend"),
        is_standard,
    );
    let callout_color = crate::motion::lerp_color(t.warning_fg, t.accent, mode_t);
    let callout_reveal = crate::motion::step_reveal_key(
        ui.ctx(),
        ui.make_persistent_id("enc_choice_callout_reveal"),
        is_standard,
        crate::motion::SWITCH_DURATION_S,
    );
    let (callout_icon, callout_msg, checkbox_label) = if is_standard {
        (
            Icon::Info,
            "Standard Encryption protects notebooks locally and on the server while keeping password recovery available through Paper Craft Sync. You can upgrade to Maximum Privacy (E2EE) at any time in System settings.",
            "I understand my notebooks will be encrypted locally and on the server, with server-managed account recovery enabled",
        )
    } else {
        (
            Icon::AlertCircle,
            "In Maximum Privacy mode, Paper Craft Sync never receives your encryption key. You must save your Recovery Key on the next screen.",
            "I understand that losing both my password and my Recovery Key will permanently lock my encrypted notebooks with no server recovery",
        )
    };

    draw_callout_banner(
        ui,
        callout_color,
        callout_icon,
        callout_msg,
        callout_reveal,
        t,
    );

    animated_checkbox_row(
        ui,
        "enc_choice_confirm_cb",
        &mut app.view.encryption_mode_choice.confirmed,
        checkbox_label,
        12.1,
        !busy,
        t,
    );

    if let Some(ref err) = app.view.encryption_mode_choice.error {
        ui.add(egui::Label::new(RichText::new(err).size(12.0).color(t.danger_fg)).wrap());
    }
    false
}

/// Renders the Encryption Mode Choice modal footer buttons.
pub(crate) fn render_mode_choice_footer(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    t: &Tokens,
) -> bool {
    let busy = app.view.encryption_mode_choice.busy;
    let is_standard =
        app.view.encryption_mode_choice.selected_mode != AccountEncryptionMode::EndToEnd;
    let can_confirm = app.view.encryption_mode_choice.confirmed && !busy;
    let primary_label = if is_standard {
        "Continue with Standard Encryption"
    } else {
        "Continue to Recovery Key"
    };

    let mut close_now = false;
    ui.horizontal(|ui| {
        if secondary_action_button(ui, "Cancel", !busy, t).clicked() && !busy {
            app.view.encryption_mode_choice.clear();
            close_now = true;
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if primary_action_button(ui, primary_label, can_confirm, t).clicked() && can_confirm {
                submit_mode_choice(app, ui.ctx());
            }
        });
    });
    close_now
}

fn submit_mode_choice(app: &mut PaperCraftApp, ctx: &egui::Context) {
    let Some(action) = app.view.encryption_mode_choice.action.clone() else {
        return;
    };
    let mode = app.view.encryption_mode_choice.selected_mode;
    app.view.encryption_mode_choice.error = None;

    if mode == AccountEncryptionMode::EndToEnd {
        let next_action = match action {
            PendingEncryptionChoiceAction::Register {
                server_url,
                email,
                username,
                password,
                display_name,
                device_name,
            } => PendingE2eeAction::Register {
                server_url,
                email,
                username,
                password,
                display_name,
                device_name,
            },
            PendingEncryptionChoiceAction::ConvertLocalAccount {
                server_url,
                source_profile_id,
                source_nickname,
                email,
                password,
                device_name,
                upload_batch,
            } => PendingE2eeAction::ConvertLocalAccount {
                server_url,
                source_profile_id,
                source_nickname,
                email,
                password,
                device_name,
                upload_batch,
            },
            PendingEncryptionChoiceAction::UpgradeExistingAccount { server_url } => {
                PendingE2eeAction::UpgradeExistingAccount { server_url }
            }
        };
        app.view.encryption_mode_choice.clear();
        if let Err(err) = open_recovery_key_modal(app, next_action) {
            app.view.storage_status_feedback = Some((true, err));
        }
        return;
    }

    // Standard Encryption (ServerManaged) — no Recovery Key screen needed.
    match action {
        PendingEncryptionChoiceAction::Register {
            server_url,
            email,
            username,
            password,
            display_name,
            device_name,
        } => {
            app.view.encryption_mode_choice.busy = true;
            app.view.account.auth_busy = true;
            app.view.account.server_url = server_url.clone();
            let _ = app.session.set_server_url_preference(&server_url);
            let cmd = SyncWorkerCommand::Register {
                session_generation: app.sync_worker.current_session_generation(),
                server_url,
                email,
                username,
                password: password.to_string(),
                display_name,
                device_name,
                encryption: EncryptionSetupMode::ServerManaged,
            };
            if !crate::sync_worker::dispatch_command(app, Some(ctx), cmd) {
                app.view.encryption_mode_choice.busy = false;
                app.view.account.auth_busy = false;
                app.view.encryption_mode_choice.error =
                    Some("Background network worker is unavailable.".to_string());
            } else {
                app.view.encryption_mode_choice.clear();
                crate::modal::close(app);
            }
        }
        PendingEncryptionChoiceAction::ConvertLocalAccount {
            server_url,
            source_profile_id,
            source_nickname,
            email,
            password,
            device_name,
            upload_batch,
        } => {
            app.view.encryption_mode_choice.busy = true;
            app.view.account.convert_busy = true;
            app.view.account.convert_progress_stage =
                "Creating encrypted server account…".to_string();
            app.view.account.convert_progress_completed = 0;
            app.view.account.convert_progress_total = upload_batch.local_docs.len().max(1) + 2;
            app.view.account.convert_error = None;
            app.view.account.server_url = server_url.clone();
            let _ = app.session.set_server_url_preference(&server_url);
            let cmd = SyncWorkerCommand::ConvertLocalAccount {
                session_generation: app.sync_worker.current_session_generation(),
                server_url,
                source_profile_id,
                source_nickname,
                email,
                password: password.to_string(),
                device_name,
                upload_batch,
                encryption: EncryptionSetupMode::ServerManaged,
            };
            if !crate::sync_worker::dispatch_command(app, Some(ctx), cmd) {
                app.view.encryption_mode_choice.busy = false;
                app.view.account.convert_busy = false;
                app.view.encryption_mode_choice.error =
                    Some("Background network worker is unavailable.".to_string());
            } else {
                app.view.encryption_mode_choice.clear();
                crate::modal::open(app, ActiveModal::ConvertLocalAccount);
            }
        }
        PendingEncryptionChoiceAction::UpgradeExistingAccount { .. } => {
            let Some(session) = app.session.active_account_session().cloned() else {
                app.view.encryption_mode_choice.error =
                    Some("Sign in to a synced account first.".to_string());
                return;
            };
            app.view.encryption_mode_choice.busy = true;
            let cmd = SyncWorkerCommand::EnableManagedEncryption {
                session_generation: app.sync_worker.current_session_generation(),
                session,
            };
            if !crate::sync_worker::dispatch_command(app, Some(ctx), cmd) {
                app.view.encryption_mode_choice.busy = false;
                app.view.encryption_mode_choice.error =
                    Some("Background network worker is unavailable.".to_string());
            }
        }
    }
}

/// Renders the Recovery Key confirmation modal body (Copy + Download `.txt` + password confirm).
pub(crate) fn render_recovery_body(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) -> bool {
    let Some(ref rk) = app.view.e2ee_recovery.recovery_key else {
        return true;
    };
    let formatted = rk.to_formatted_string();
    let (row_a, row_b) = format_recovery_key_two_rows(&formatted);
    let needs_password = matches!(
        app.view.e2ee_recovery.action.as_ref(),
        Some(
            PendingE2eeAction::UpgradeExistingAccount { .. }
                | PendingE2eeAction::UpgradeStandardToE2ee { .. }
                | PendingE2eeAction::RotateRecoveryKey { .. }
        )
    );
    let is_standard_upgrade = matches!(
        app.view.e2ee_recovery.action.as_ref(),
        Some(PendingE2eeAction::UpgradeStandardToE2ee { .. })
    );
    let is_legacy_upgrade = matches!(
        app.view.e2ee_recovery.action.as_ref(),
        Some(PendingE2eeAction::UpgradeExistingAccount { .. })
    );
    let subtitle = app.view.e2ee_recovery.subtitle();

    ui.spacing_mut().item_spacing.y = 10.0;
    ui.add(egui::Label::new(RichText::new(subtitle).size(12.2).color(t.text_muted)).wrap());

    let mut trigger_download = false;
    card_frame(t).show(ui, |ui| {
        let card_w = ui.available_width().max(80.0);
        ui.set_width(card_w);
        let draw_actions =
            |ui: &mut egui::Ui, app: &mut PaperCraftApp, trigger_download: &mut bool| {
                let dl_label = if app.view.e2ee_recovery.saved_txt_feedback {
                    "Saved"
                } else {
                    "Download .txt"
                };
                if compact_icon_button(
                    ui,
                    if app.view.e2ee_recovery.saved_txt_feedback {
                        Icon::Check
                    } else {
                        Icon::Download
                    },
                    Some(dl_label),
                    app.view.e2ee_recovery.saved_txt_feedback,
                    !app.view.e2ee_recovery.busy,
                    t,
                )
                .on_hover_text("Save your recovery key to a plain-text (.txt) file")
                .clicked()
                {
                    *trigger_download = true;
                }

                let copy_label = if app.view.e2ee_recovery.copied_feedback {
                    "Copied"
                } else {
                    "Copy"
                };
                if compact_icon_button(
                    ui,
                    if app.view.e2ee_recovery.copied_feedback {
                        Icon::Check
                    } else {
                        Icon::Duplicate
                    },
                    Some(copy_label),
                    app.view.e2ee_recovery.copied_feedback,
                    !app.view.e2ee_recovery.busy,
                    t,
                )
                .clicked()
                {
                    ui.ctx().copy_text(formatted.clone());
                    app.view.e2ee_recovery.copied_feedback = true;
                }
            };
        if card_w >= 340.0 {
            ui.horizontal(|ui| {
                let (icon_rect, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                paint_icon(ui.painter(), icon_rect, Icon::ShieldKey, t.warning_fg);
                ui.label(crate::theme::ui_label_strong("Recovery Key", 12.5, t.text));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    draw_actions(ui, app, &mut trigger_download);
                });
            });
        } else {
            ui.horizontal(|ui| {
                let (icon_rect, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                paint_icon(ui.painter(), icon_rect, Icon::ShieldKey, t.warning_fg);
                ui.label(crate::theme::ui_label_strong("Recovery Key", 12.5, t.text));
            });
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);
                draw_actions(ui, app, &mut trigger_download);
            });
        }
        ui.add_space(6.0);
        recessed_well_frame(t).show(ui, |ui| {
            let well_w = ui.available_width().max(60.0);
            ui.set_width(well_w);
            let key_font_sz = if well_w < 290.0 { 11.8 } else { 14.0 };
            ui.vertical_centered(|ui| {
                ui.add(
                    egui::Label::new(
                        RichText::new(row_a)
                            .monospace()
                            .size(key_font_sz)
                            .strong()
                            .color(t.text),
                    )
                    .wrap()
                    .selectable(true),
                );
                if !row_b.is_empty() {
                    ui.add(
                        egui::Label::new(
                            RichText::new(row_b)
                                .monospace()
                                .size(key_font_sz)
                                .strong()
                                .color(t.text),
                        )
                        .wrap()
                        .selectable(true),
                    );
                }
            });
        });
    });

    if trigger_download {
        trigger_download_recovery_key_txt(app, &formatted);
    }

    if needs_password {
        render_recovery_password_card(app, ui, is_legacy_upgrade, is_standard_upgrade, t);
    }

    draw_callout_banner(
        ui,
        t.warning_fg,
        Icon::AlertCircle,
        "Store this key offline. If you forget your password and lose this key, encrypted notebooks cannot be recovered by the server.",
        1.0,
        t,
    );

    if is_standard_upgrade {
        animated_checkbox_row(
            ui,
            "e2ee_recovery_no_server_cb",
            &mut app.view.e2ee_recovery.confirmed_no_server_recovery,
            "I understand server-managed recovery will be permanently removed and cannot be undone",
            12.0,
            !app.view.e2ee_recovery.busy,
            t,
        );
    }

    animated_checkbox_row(
        ui,
        "e2ee_recovery_saved_cb",
        &mut app.view.e2ee_recovery.confirmed_saved,
        "I saved my recovery key somewhere safe",
        12.3,
        !app.view.e2ee_recovery.busy,
        t,
    );

    if let Some(ref err) = app.view.e2ee_recovery.error {
        ui.add(egui::Label::new(RichText::new(err).size(12.0).color(t.danger_fg)).wrap());
    }
    false
}

fn render_recovery_password_card(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    is_legacy_upgrade: bool,
    is_standard_upgrade: bool,
    t: &Tokens,
) {
    card_frame(t).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let (label, help) = if is_standard_upgrade {
            (
                "Current account password",
                "Verifies your identity on the server and wraps your existing encryption key with Argon2id.",
            )
        } else if is_legacy_upgrade {
            (
                "Account password",
                "Protects your encrypted key bundle with Argon2id.",
            )
        } else {
            (
                "Current account password",
                "Protects your updated encrypted key bundle with Argon2id.",
            )
        };
        ui.label(crate::theme::ui_label_strong(label, 12.2, t.text));
        ui.add(egui::Label::new(RichText::new(help).size(11.3).color(t.text_muted)).wrap());
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let mut draft = app.view.e2ee_recovery.password_confirm.as_str().to_string();
            let resp = ui.add_sized(
                [ui.available_width() - 34.0, 32.0],
                egui::TextEdit::singleline(&mut draft)
                    .password(!app.view.e2ee_recovery.show_password)
                    .hint_text("Enter current account password"),
            );
            if resp.changed() {
                app.view.e2ee_recovery.password_confirm = Zeroizing::new(draft);
                app.view.e2ee_recovery.error = None;
            }
            if compact_icon_button(
                ui,
                if app.view.e2ee_recovery.show_password {
                    Icon::EyeOff
                } else {
                    Icon::Eye
                },
                None,
                false,
                true,
                t,
            )
            .clicked()
            {
                app.view.e2ee_recovery.show_password = !app.view.e2ee_recovery.show_password;
            }
        });
    });
}

/// Renders the Recovery Key modal footer buttons.
pub(crate) fn render_recovery_footer(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    t: &Tokens,
) -> bool {
    let busy = app.view.e2ee_recovery.busy;
    let is_standard_upgrade = matches!(
        app.view.e2ee_recovery.action.as_ref(),
        Some(PendingE2eeAction::UpgradeStandardToE2ee { .. })
    );
    let can_confirm = app.view.e2ee_recovery.confirmed_saved
        && (!is_standard_upgrade || app.view.e2ee_recovery.confirmed_no_server_recovery)
        && !busy;
    let primary_label = match app.view.e2ee_recovery.action.as_ref() {
        Some(PendingE2eeAction::Register { .. }) => "Create Encrypted Account",
        Some(PendingE2eeAction::ConvertLocalAccount { .. }) => "Encrypt & Convert",
        Some(PendingE2eeAction::UpgradeExistingAccount { .. }) => "Enable Encryption",
        Some(PendingE2eeAction::UpgradeStandardToE2ee { .. }) => "Upgrade to Maximum Privacy",
        Some(PendingE2eeAction::RotateRecoveryKey { .. }) => "Save New Recovery Key",
        None => "Continue",
    };

    let mut close_now = false;
    ui.horizontal(|ui| {
        if secondary_action_button(ui, "Cancel", !busy, t).clicked() && !busy {
            app.view.e2ee_recovery.clear();
            close_now = true;
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if primary_action_button(ui, primary_label, can_confirm, t).clicked() && can_confirm {
                submit_recovery_confirmation(app, ui.ctx());
            }
        });
    });
    close_now
}

fn submit_recovery_confirmation(app: &mut PaperCraftApp, ctx: &egui::Context) {
    let Some(action) = app.view.e2ee_recovery.action.clone() else {
        return;
    };
    let Some(dek) = app.view.e2ee_recovery.dek.clone() else {
        app.view.e2ee_recovery.error =
            Some("Encryption key state expired. Please retry.".to_string());
        return;
    };
    let Some(rk) = app.view.e2ee_recovery.recovery_key.clone() else {
        app.view.e2ee_recovery.error =
            Some("Recovery key state expired. Please retry.".to_string());
        return;
    };
    app.view.e2ee_recovery.error = None;

    match action {
        PendingE2eeAction::Register {
            server_url,
            email,
            username,
            password,
            display_name,
            device_name,
        } => {
            app.view.e2ee_recovery.busy = true;
            app.view.account.auth_busy = true;
            app.view.account.server_url = server_url.clone();
            let _ = app.session.set_server_url_preference(&server_url);
            let cmd = SyncWorkerCommand::Register {
                session_generation: app.sync_worker.current_session_generation(),
                server_url,
                email,
                username,
                password: password.to_string(),
                display_name,
                device_name,
                encryption: EncryptionSetupMode::EndToEnd {
                    dek,
                    recovery_key: rk,
                },
            };
            if !crate::sync_worker::dispatch_command(app, Some(ctx), cmd) {
                app.view.e2ee_recovery.busy = false;
                app.view.account.auth_busy = false;
                app.view.e2ee_recovery.error =
                    Some("Background network worker is unavailable.".to_string());
            } else {
                app.view.e2ee_recovery.clear();
                crate::modal::close(app);
            }
        }
        PendingE2eeAction::ConvertLocalAccount {
            server_url,
            source_profile_id,
            source_nickname,
            email,
            password,
            device_name,
            upload_batch,
        } => {
            app.view.e2ee_recovery.busy = true;
            app.view.account.convert_busy = true;
            app.view.account.convert_progress_stage =
                "Creating encrypted server account…".to_string();
            app.view.account.convert_progress_completed = 0;
            app.view.account.convert_progress_total = upload_batch.local_docs.len().max(1) + 2;
            app.view.account.convert_error = None;
            app.view.account.server_url = server_url.clone();
            let _ = app.session.set_server_url_preference(&server_url);
            let cmd = SyncWorkerCommand::ConvertLocalAccount {
                session_generation: app.sync_worker.current_session_generation(),
                server_url,
                source_profile_id,
                source_nickname,
                email,
                password: password.to_string(),
                device_name,
                upload_batch,
                encryption: EncryptionSetupMode::EndToEnd {
                    dek,
                    recovery_key: rk,
                },
            };
            if !crate::sync_worker::dispatch_command(app, Some(ctx), cmd) {
                app.view.e2ee_recovery.busy = false;
                app.view.account.convert_busy = false;
                app.view.e2ee_recovery.error =
                    Some("Background network worker is unavailable.".to_string());
            } else {
                app.view.e2ee_recovery.clear();
                crate::modal::open(app, ActiveModal::ConvertLocalAccount);
            }
        }
        PendingE2eeAction::UpgradeExistingAccount { .. } => {
            submit_recovery_bundle_upsert(app, ctx, dek, rk, true);
        }
        PendingE2eeAction::UpgradeStandardToE2ee { .. } => {
            submit_upgrade_standard_to_e2ee(app, ctx, dek, rk);
        }
        PendingE2eeAction::RotateRecoveryKey { .. } => {
            submit_recovery_bundle_upsert(app, ctx, dek, rk, false);
        }
    }
}

fn submit_recovery_bundle_upsert(
    app: &mut PaperCraftApp,
    ctx: &egui::Context,
    dek: Arc<AccountDek>,
    rk: Arc<RecoveryKey>,
    is_upgrade: bool,
) {
    let pw = app.view.e2ee_recovery.password_confirm.clone();
    if pw.is_empty() {
        app.view.e2ee_recovery.error = Some("Enter your account password to continue.".to_string());
        return;
    }
    let Some(session) = app.session.active_account_session().cloned() else {
        app.view.e2ee_recovery.error = Some("Sign in to a synced account first.".to_string());
        return;
    };
    let epoch = if is_upgrade {
        1
    } else {
        app.session
            .active_e2ee_key_bundle()
            .map_or(1, |b| b.key_epoch)
    };
    let bundle = match create_key_bundle(
        &session.user.user_id,
        epoch,
        &dek,
        &pw,
        &rk,
        E2eeKdfParams::default(),
    ) {
        Ok(b) => b,
        Err(e) => {
            app.view.e2ee_recovery.error = Some(e.to_string());
            return;
        }
    };
    app.view.e2ee_recovery.busy = true;
    let cmd = SyncWorkerCommand::UpsertE2eeBundle {
        session_generation: app.sync_worker.current_session_generation(),
        session,
        bundle,
        dek: is_upgrade.then_some(dek),
        is_upgrade,
    };
    if !crate::sync_worker::dispatch_command(app, Some(ctx), cmd) {
        app.view.e2ee_recovery.busy = false;
        app.view.e2ee_recovery.error =
            Some("Background network worker is unavailable.".to_string());
    }
}

fn submit_upgrade_standard_to_e2ee(
    app: &mut PaperCraftApp,
    ctx: &egui::Context,
    dek: Arc<AccountDek>,
    rk: Arc<RecoveryKey>,
) {
    let pw = app.view.e2ee_recovery.password_confirm.clone();
    if pw.is_empty() {
        app.view.e2ee_recovery.error =
            Some("Enter your current account password to confirm the upgrade.".to_string());
        return;
    }
    let Some(session) = app.session.active_account_session().cloned() else {
        app.view.e2ee_recovery.error = Some("Sign in to a synced account first.".to_string());
        return;
    };
    let epoch = app
        .session
        .active_account_key_context()
        .map_or(1, |k| k.key_epoch);
    let bundle = match create_key_bundle(
        &session.user.user_id,
        epoch,
        &dek,
        &pw,
        &rk,
        E2eeKdfParams::default(),
    ) {
        Ok(b) => b,
        Err(e) => {
            app.view.e2ee_recovery.error = Some(e.to_string());
            return;
        }
    };
    app.view.e2ee_recovery.busy = true;
    let cmd = SyncWorkerCommand::UpgradeStandardToE2ee {
        session_generation: app.sync_worker.current_session_generation(),
        session,
        current_password: pw.to_string(),
        bundle,
    };
    if !crate::sync_worker::dispatch_command(app, Some(ctx), cmd) {
        app.view.e2ee_recovery.busy = false;
        app.view.e2ee_recovery.error =
            Some("Background network worker is unavailable.".to_string());
    }
}

/// Renders the Account Unlock / Recovery modal body.
pub(crate) fn render_unlock_body(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) -> bool {
    let acct_label = app
        .session
        .active_account_session()
        .map(|s| s.user.primary_label())
        .unwrap_or_else(|| "Synced Account".to_string());
    let is_managed = app.session.active_encryption_mode().is_server_managed();
    let has_bundle = app.session.active_e2ee_key_bundle().is_some();

    ui.spacing_mut().item_spacing.y = 10.0;

    if is_managed {
        ui.add(
            egui::Label::new(
                RichText::new(format!(
                    "{acct_label} uses Standard Encryption (Server-Managed Recovery). Connect to Paper Craft Sync to unlock your encrypted notebooks on this device."
                ))
                .size(12.2)
                .color(t.text_muted),
            )
            .wrap(),
        );
        if app.view.e2ee_unlock.busy {
            ui.add(
                egui::Label::new(
                    RichText::new("Retrieving encryption key from Paper Craft Sync…")
                        .size(12.0)
                        .color(t.accent),
                )
                .wrap(),
            );
        }
        if let Some(ref err) = app.view.e2ee_unlock.error {
            ui.add(egui::Label::new(RichText::new(err).size(12.0).color(t.danger_fg)).wrap());
        }
        return false;
    }

    ui.add(
        egui::Label::new(
            RichText::new(format!(
                "Enter your password or recovery key to decrypt {acct_label}'s notebooks on this device."
            ))
            .size(12.2)
            .color(t.text_muted),
        )
        .wrap(),
    );

    if app.view.e2ee_unlock.post_password_reset_hint && !app.view.e2ee_unlock.show_rewrap_prompt {
        draw_callout_banner(
            ui,
            t.warning_fg,
            Icon::AlertCircle,
            "Your login password was reset on an End-to-End Encrypted account. Enter your saved Recovery Key to unlock your notebooks and re-wrap your key with your new password.",
            1.0,
            t,
        );
    }

    if app.view.e2ee_unlock.show_rewrap_prompt {
        render_unlock_rewrap_card(app, ui, t);
    } else {
        render_unlock_credentials_section(app, ui, has_bundle, t);
    }

    if app.view.e2ee_unlock.busy {
        let status_msg = if has_bundle {
            "Unlocking account…"
        } else {
            "Fetching encryption key bundle from Paper Craft Sync…"
        };
        ui.add(egui::Label::new(RichText::new(status_msg).size(12.0).color(t.accent)).wrap());
    }

    if let Some(ref err) = app.view.e2ee_unlock.error {
        ui.add(egui::Label::new(RichText::new(err).size(12.0).color(t.danger_fg)).wrap());
    }
    false
}

fn render_unlock_rewrap_card(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    card_frame(t).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(crate::theme::ui_label_strong(
            "Set new encryption password",
            12.5,
            t.text,
        ));
        ui.add(
            egui::Label::new(
                RichText::new("Re-wrap your account key with your new password.")
                    .size(11.5)
                    .color(t.text_muted),
            )
            .wrap(),
        );
        ui.add_space(6.0);
        let mut np = app
            .view
            .e2ee_unlock
            .rewrap_new_password
            .as_str()
            .to_string();
        if ui
            .add_sized(
                [ui.available_width(), 32.0],
                egui::TextEdit::singleline(&mut np)
                    .password(true)
                    .hint_text("New password"),
            )
            .changed()
        {
            app.view.e2ee_unlock.rewrap_new_password = Zeroizing::new(np);
        }
        ui.add_space(4.0);
        let mut cp = app
            .view
            .e2ee_unlock
            .rewrap_confirm_password
            .as_str()
            .to_string();
        if ui
            .add_sized(
                [ui.available_width(), 32.0],
                egui::TextEdit::singleline(&mut cp)
                    .password(true)
                    .hint_text("Confirm new password"),
            )
            .changed()
        {
            app.view.e2ee_unlock.rewrap_confirm_password = Zeroizing::new(cp);
        }
    });
}

fn render_unlock_credentials_section(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    has_bundle: bool,
    t: &Tokens,
) {
    let opts = [
        SwitchOption::new(
            Some(Icon::Lock),
            Some("Password"),
            "Unlock using your account password",
            true,
        ),
        SwitchOption::new(
            Some(Icon::ShieldKey),
            Some("Recovery Key"),
            "Unlock using your saved recovery key",
            true,
        ),
    ];
    let active_idx = match app.view.e2ee_unlock.mode {
        E2eeUnlockMode::Password => 0,
        E2eeUnlockMode::RecoveryKey => 1,
    };
    let (clicked_idx, _) = segmented_switch(
        ui,
        "e2ee_unlock_mode_switch",
        &opts,
        Some(active_idx),
        crate::icons::SwitchLayout::EqualWidth,
        t,
    );
    if let Some(idx) = clicked_idx {
        app.view.e2ee_unlock.mode = if idx == 0 {
            E2eeUnlockMode::Password
        } else {
            E2eeUnlockMode::RecoveryKey
        };
        app.view.e2ee_unlock.error = None;
    }

    let mode_subflow = match app.view.e2ee_unlock.mode {
        E2eeUnlockMode::Password => 0,
        E2eeUnlockMode::RecoveryKey => 1,
    };
    let mut trigger_submit = false;
    crate::modal::apply_subflow_motion(
        app,
        ui,
        ActiveModal::E2eeUnlock,
        mode_subflow,
        isize::from(mode_subflow),
        |app, ui| {
            card_frame(t).show(ui, |ui| {
                ui.set_width(ui.available_width());
                match app.view.e2ee_unlock.mode {
                    E2eeUnlockMode::Password => {
                        ui.label(crate::theme::ui_label_strong(
                            "Account password",
                            12.2,
                            t.text,
                        ));
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            let mut pw = app.view.e2ee_unlock.password.as_str().to_string();
                            let resp = ui.add_sized(
                                [ui.available_width() - 34.0, 32.0],
                                egui::TextEdit::singleline(&mut pw)
                                    .password(!app.view.e2ee_unlock.show_password)
                                    .hint_text("Enter account password"),
                            );
                            if resp.changed() {
                                app.view.e2ee_unlock.password = Zeroizing::new(pw);
                                app.view.e2ee_unlock.error = None;
                            }
                            if !app.view.e2ee_unlock.busy
                                && resp.lost_focus()
                                && ui.input(|i| i.key_pressed(egui::Key::Enter))
                            {
                                trigger_submit = true;
                            }
                            if compact_icon_button(
                                ui,
                                if app.view.e2ee_unlock.show_password {
                                    Icon::EyeOff
                                } else {
                                    Icon::Eye
                                },
                                None,
                                false,
                                true,
                                t,
                            )
                            .clicked()
                            {
                                app.view.e2ee_unlock.show_password =
                                    !app.view.e2ee_unlock.show_password;
                            }
                        });
                    }
                    E2eeUnlockMode::RecoveryKey => {
                        ui.label(crate::theme::ui_label_strong("Recovery key", 12.2, t.text));
                        ui.add_space(4.0);
                        let mut rk = app.view.e2ee_unlock.recovery_key_input.as_str().to_string();
                        let resp = ui.add_sized(
                            [ui.available_width(), 44.0],
                            egui::TextEdit::multiline(&mut rk)
                                .desired_rows(2)
                                .font(egui::TextStyle::Monospace)
                                .hint_text("XXXXXXX-XXXXXXX-…"),
                        );
                        if resp.changed() {
                            app.view.e2ee_unlock.recovery_key_input = Zeroizing::new(rk);
                            app.view.e2ee_unlock.error = None;
                        }
                    }
                }
                if !has_bundle {
                    ui.add_space(6.0);
                    ui.add(
                        egui::Label::new(
                            RichText::new(
                                "Encrypted key bundle will be fetched from Paper Craft Sync.",
                            )
                            .size(11.3)
                            .color(t.text_muted),
                        )
                        .wrap(),
                    );
                }
            });
        },
    );

    let remember_label = format!(
        "Remember key on this device ({})",
        app.session.key_store_backend_name()
    );
    animated_checkbox_row(
        ui,
        "e2ee_unlock_remember_cb",
        &mut app.view.e2ee_unlock.remember_on_device,
        &remember_label,
        12.0,
        !app.view.e2ee_unlock.busy,
        t,
    );

    if trigger_submit {
        submit_unlock_attempt(app, ui.ctx());
    }
}

/// Renders the Account Unlock modal footer buttons.
pub(crate) fn render_unlock_footer(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) -> bool {
    let busy = app.view.e2ee_unlock.busy;
    let is_managed = app.session.active_encryption_mode().is_server_managed();
    let mut close_now = false;
    ui.horizontal(|ui| {
        if danger_action_button(ui, "Sign Out", true, t).clicked() {
            crate::sync_worker::complete_sign_out(app, ui.ctx());
            app.view.e2ee_unlock.reset();
            close_now = true;
        }
        if secondary_action_button(ui, "Switch Account", true, t).clicked() {
            app.view.e2ee_unlock.reset();
            crate::modal::open(app, ActiveModal::SelectLocalAccount);
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let label = if busy {
                "Unlocking…"
            } else if is_managed {
                "Retry Unlock"
            } else if app.view.e2ee_unlock.show_rewrap_prompt {
                "Save & Unlock"
            } else {
                "Unlock"
            };
            if primary_action_button(ui, label, !busy, t).clicked() && !busy {
                if is_managed {
                    request_managed_key_unlock(app, ui.ctx());
                } else if app.view.e2ee_unlock.show_rewrap_prompt {
                    submit_rewrap_after_recovery(app, ui.ctx());
                } else {
                    submit_unlock_attempt(app, ui.ctx());
                }
            }
        });
    });
    close_now
}

fn request_managed_key_unlock(app: &mut PaperCraftApp, ctx: &egui::Context) {
    let Some(session) = app.session.active_account_session().cloned() else {
        app.view.e2ee_unlock.error = Some("No active synced account.".to_string());
        return;
    };
    app.view.e2ee_unlock.busy = true;
    app.view.e2ee_unlock.error = None;
    let cmd = SyncWorkerCommand::FetchE2eeBundle {
        session_generation: app.sync_worker.current_session_generation(),
        session,
    };
    if !crate::sync_worker::dispatch_command(app, Some(ctx), cmd) {
        app.view.e2ee_unlock.busy = false;
        app.view.e2ee_unlock.error = Some("Background network worker is unavailable.".to_string());
    }
}

fn submit_unlock_attempt(app: &mut PaperCraftApp, ctx: &egui::Context) {
    let Some(session) = app.session.active_account_session().cloned() else {
        app.view.e2ee_unlock.busy = false;
        app.view.e2ee_unlock.error = Some("No active synced account.".to_string());
        return;
    };
    match app.view.e2ee_unlock.mode {
        E2eeUnlockMode::Password => {
            if app.view.e2ee_unlock.password.as_str().is_empty() {
                app.view.e2ee_unlock.busy = false;
                app.view.e2ee_unlock.error = Some("Enter your account password.".to_string());
                return;
            }
        }
        E2eeUnlockMode::RecoveryKey => {
            let raw = app.view.e2ee_unlock.recovery_key_input.as_str().trim();
            if raw.is_empty() {
                app.view.e2ee_unlock.busy = false;
                app.view.e2ee_unlock.error = Some("Enter your saved recovery key.".to_string());
                return;
            }
            if let Err(err) = RecoveryKey::parse(raw) {
                app.view.e2ee_unlock.busy = false;
                app.view.e2ee_unlock.error = Some(err.to_string());
                return;
            }
        }
    }
    let Some(bundle) = app.session.active_e2ee_key_bundle().cloned() else {
        app.view.e2ee_unlock.busy = true;
        app.view.e2ee_unlock.error = None;
        let cmd = SyncWorkerCommand::FetchE2eeBundle {
            session_generation: app.sync_worker.current_session_generation(),
            session,
        };
        if !crate::sync_worker::dispatch_command(app, Some(ctx), cmd) {
            app.view.e2ee_unlock.busy = false;
            app.view.e2ee_unlock.error = Some(
                "Connect to Paper Craft Sync once to download this account's encryption key bundle."
                    .to_string(),
            );
        }
        return;
    };
    try_unlock_with_bundle(app, ctx, &session.user.user_id, &bundle);
}

pub(crate) fn try_unlock_with_bundle(
    app: &mut PaperCraftApp,
    ctx: &egui::Context,
    user_id: &str,
    bundle: &E2eeKeyBundle,
) {
    app.view.e2ee_unlock.busy = false;
    app.view.e2ee_unlock.error = None;
    let dek_res = match app.view.e2ee_unlock.mode {
        E2eeUnlockMode::Password => {
            let pw = app.view.e2ee_unlock.password.as_str();
            if pw.is_empty() {
                app.view.e2ee_unlock.error = Some("Enter your account password.".to_string());
                return;
            }
            unwrap_dek_with_password(user_id, bundle, pw)
        }
        E2eeUnlockMode::RecoveryKey => {
            let raw = app.view.e2ee_unlock.recovery_key_input.as_str();
            match RecoveryKey::parse(raw) {
                Ok(rk) => unwrap_dek_with_recovery_key(user_id, bundle, &rk),
                Err(e) => Err(e),
            }
        }
    };
    let dek = match dek_res {
        Ok(d) => Arc::new(d),
        Err(papercraft_sync::CryptoError::DecryptFailed) => {
            app.view.e2ee_unlock.error = Some(match app.view.e2ee_unlock.mode {
                E2eeUnlockMode::Password => {
                    "Incorrect account password. Try again or switch to the Recovery Key tab."
                        .to_string()
                }
                E2eeUnlockMode::RecoveryKey => {
                    "That recovery key does not match this account. Check each character and try again."
                        .to_string()
                }
            });
            return;
        }
        Err(err) => {
            app.view.e2ee_unlock.error = Some(err.to_string());
            return;
        }
    };
    if app.view.e2ee_unlock.post_password_reset_hint
        && app.view.e2ee_unlock.mode == E2eeUnlockMode::RecoveryKey
    {
        app.view.e2ee_unlock.unlocked_dek_for_rewrap = Some(dek);
        app.view.e2ee_unlock.show_rewrap_prompt = true;
        return;
    }
    let ctx_key = AccountKeyContext::new(user_id, bundle.key_epoch, dek);
    let remember = app.view.e2ee_unlock.remember_on_device;
    match app.session.unlock_active_cloud_account(ctx_key, remember) {
        Ok(()) => {
            app.view.e2ee_unlock.reset();
            app.sync_worker.startup_sync_queued = true;
            crate::sync_worker::finish_workspace_switch(app, ctx);
            crate::modal::close(app);
        }
        Err(err) => {
            app.view.e2ee_unlock.error = Some(err);
        }
    }
}

/// Renders the Encryption & Privacy details modal opened from the Profile encryption button
/// or from System -> Encryption & Privacy.
pub(crate) fn render_encryption_info_body(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    t: &Tokens,
) -> bool {
    let status = app.session.e2ee_status();
    let mode = app.session.active_encryption_mode();
    let is_e2ee = mode.is_end_to_end();
    let is_standard = mode.is_server_managed();
    let is_synced = status != papercraft_engine::AccountE2eeStatus::NotApplicableLocal;
    let backend = app.session.key_store_backend_name();
    let persistent = app.session.is_key_store_persistent();
    let acct_label = app
        .session
        .active_account_session()
        .map(|s| s.user.primary_label())
        .or_else(|| {
            app.session
                .active_local_profile()
                .map(|p| p.nickname.clone())
        })
        .unwrap_or_else(|| "Account".to_string());

    ui.spacing_mut().item_spacing.y = 10.0;

    if is_synced && is_e2ee {
        draw_callout_banner(
            ui,
            t.warning_fg,
            Icon::ShieldKey,
            E2EE_NON_RECOVERABLE_TOOLTIP,
            1.0,
            t,
        );
    } else if is_synced && is_standard {
        draw_callout_banner(
            ui,
            t.accent,
            Icon::Lock,
            "Standard Encryption (Server-Managed Recovery): Notebooks, trash, preferences, and synced server blobs are encrypted with XChaCha20-Poly1305. If you forget your password, Paper Craft Sync can help you reset it and recover your notebooks.",
            1.0,
            t,
        );
    } else if status == papercraft_engine::AccountE2eeStatus::UpgradeRequired {
        draw_callout_banner(
            ui,
            t.warning_fg,
            Icon::LockOpen,
            "This synced account is not yet encrypted. Enable Standard Encryption or Maximum Privacy (E2EE) to protect notebooks on this device and on Paper Craft Sync.",
            1.0,
            t,
        );
    } else {
        draw_callout_banner(
            ui,
            t.accent,
            Icon::LockOpen,
            "Local profiles store unencrypted .pcraft files for simple offline use and manual transfer. Convert to a synced account to enable encrypted storage and sync.",
            1.0,
            t,
        );
    }

    let (mode_label, mode_color) = match status {
        papercraft_engine::AccountE2eeStatus::NotApplicableLocal => {
            ("Local Only (Unencrypted)", t.text_muted)
        }
        papercraft_engine::AccountE2eeStatus::UpgradeRequired => ("Unencrypted", t.warning_fg),
        _ if is_e2ee => ("End-to-End Encrypted (Zero-Knowledge)", t.warning_fg),
        _ if is_standard => (
            "Encrypted Storage & Sync (Server-Managed Recovery)",
            t.accent,
        ),
        _ => ("Encrypted", t.accent),
    };
    let (state_label, state_color) = match status {
        papercraft_engine::AccountE2eeStatus::Unlocked => ("Unlocked", t.success_fg),
        papercraft_engine::AccountE2eeStatus::Locked => ("Locked", t.warning_fg),
        papercraft_engine::AccountE2eeStatus::UpgradeRequired => {
            ("Upgrade Available", t.warning_fg)
        }
        papercraft_engine::AccountE2eeStatus::NotApplicableLocal => ("Local Profile", t.text_muted),
    };
    let (recovery_label, recovery_color) = if !is_synced {
        ("Not applicable", t.text_muted)
    } else if is_e2ee {
        ("Client-only (Recovery Key required)", t.warning_fg)
    } else if is_standard {
        ("Server-managed password reset", t.success_fg)
    } else {
        ("Standard account login", t.text_muted)
    };

    recessed_well_frame(t).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 6.0;
        crate::inspector::draw_info_row(ui, "Account", &acct_label, t.text, None, t);
        crate::inspector::draw_info_row(ui, "Encryption", mode_label, mode_color, None, t);
        crate::inspector::draw_info_row(ui, "Status", state_label, state_color, None, t);
        crate::inspector::draw_info_row(ui, "Recovery", recovery_label, recovery_color, None, t);
        if is_synced {
            let ks_value = if persistent {
                format!("{backend} (saved on device)")
            } else {
                format!("{backend} (session only)")
            };
            crate::inspector::draw_info_row(
                ui,
                "Device key store",
                &ks_value,
                t.text,
                Some("Device keys are never stored inside your notebook folder."),
                t,
            );
            if is_e2ee || is_standard {
                crate::inspector::draw_info_row(
                    ui,
                    "Local files",
                    "Encrypted (*.pcraft.enc, *.json.enc)",
                    t.text,
                    None,
                    t,
                );
            }
        }
    });

    if is_synced && (is_e2ee || is_standard) {
        card_frame(t).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(crate::theme::ui_label_strong(
                "Encrypted storage & exports",
                12.2,
                t.text,
            ));
            ui.add_space(4.0);
            ui.add(
                egui::Label::new(
                    RichText::new(
                        "Files in this account's local folder (*.pcraft.enc and *.json.enc) are encrypted with XChaCha20-Poly1305 and cannot be opened directly outside this account. To back up, share, or move notebooks to another account or device, use Export (.pcraft, PDF, images, or a full .pcraftpkg backup).",
                    )
                    .size(11.6)
                    .color(t.text_muted),
                )
                .wrap(),
            );
        });
    }
    false
}

/// Renders the Encryption & Privacy details modal footer buttons.
pub(crate) fn render_encryption_info_footer(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    t: &Tokens,
) -> bool {
    let status = app.session.e2ee_status();
    let mode = app.session.active_encryption_mode();
    let busy = app.is_blocking_transfer_active();
    let server_url = app
        .session
        .active_account_session()
        .map(|s| s.server_url.clone())
        .unwrap_or_default();
    let mut close_now = false;
    let mut next_action: Option<u8> = None;

    ui.horizontal(|ui| {
        let secondary_action = match status {
            papercraft_engine::AccountE2eeStatus::Locked => Some(("Unlock…", 1u8)),
            papercraft_engine::AccountE2eeStatus::UpgradeRequired => {
                Some(("Enable Encryption…", 2u8))
            }
            papercraft_engine::AccountE2eeStatus::Unlocked if mode.is_server_managed() => {
                Some(("Upgrade to Maximum Privacy…", 3u8))
            }
            papercraft_engine::AccountE2eeStatus::Unlocked if mode.is_end_to_end() => {
                Some(("Rotate Recovery Key…", 4u8))
            }
            _ => None,
        };
        if let Some((label, action_id)) = secondary_action
            && secondary_action_button(ui, label, !busy, t).clicked()
            && !busy
        {
            next_action = Some(action_id);
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if primary_action_button(ui, "Done", true, t).clicked() {
                close_now = true;
            }
        });
    });

    match next_action {
        Some(1) => {
            open_unlock_modal(app);
            return false;
        }
        Some(2) => {
            open_encryption_mode_choice_modal(
                app,
                PendingEncryptionChoiceAction::UpgradeExistingAccount { server_url },
            );
            return false;
        }
        Some(3) => {
            if let Err(err) = open_recovery_key_modal(
                app,
                PendingE2eeAction::UpgradeStandardToE2ee { server_url },
            ) {
                app.view.storage_status_feedback = Some((true, err));
            }
            return false;
        }
        Some(4) => {
            if let Err(err) =
                open_recovery_key_modal(app, PendingE2eeAction::RotateRecoveryKey { server_url })
            {
                app.view.storage_status_feedback = Some((true, err));
            }
            return false;
        }
        _ => {}
    }

    close_now
}

fn submit_rewrap_after_recovery(app: &mut PaperCraftApp, ctx: &egui::Context) {
    let Some(dek) = app.view.e2ee_unlock.unlocked_dek_for_rewrap.clone() else {
        app.view.e2ee_unlock.show_rewrap_prompt = false;
        return;
    };
    let Some(bundle) = app.session.active_e2ee_key_bundle().cloned() else {
        app.view.e2ee_unlock.error = Some("Key bundle is not loaded.".to_string());
        return;
    };
    let Some(session) = app.session.active_account_session().cloned() else {
        return;
    };
    let np = app.view.e2ee_unlock.rewrap_new_password.as_str();
    if let Err(e) = validate_password(np) {
        app.view.e2ee_unlock.error = Some(e.to_string());
        return;
    }
    if np != app.view.e2ee_unlock.rewrap_confirm_password.as_str() {
        app.view.e2ee_unlock.error = Some("Passwords do not match.".to_string());
        return;
    }
    let updated = match papercraft_sync::rewrap_bundle_with_new_password(
        &session.user.user_id,
        &bundle,
        &dek,
        np,
    ) {
        Ok(b) => b,
        Err(e) => {
            app.view.e2ee_unlock.error = Some(e.to_string());
            return;
        }
    };
    app.view.e2ee_unlock.busy = true;
    let cmd = SyncWorkerCommand::UpsertE2eeBundle {
        session_generation: app.sync_worker.current_session_generation(),
        session,
        bundle: updated,
        dek: Some(dek),
        is_upgrade: false,
    };
    if !crate::sync_worker::dispatch_command(app, Some(ctx), cmd) {
        app.view.e2ee_unlock.busy = false;
        app.view.e2ee_unlock.error = Some("Background network worker is unavailable.".to_string());
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;
    use crate::PlatformHooks;
    use papercraft_sync::ActiveAccountSession;
    use papercraft_sync_protocol::{
        DEFAULT_SERVER_URL, E2eeAccountState, SyncPullResponse, UserProfile,
    };

    fn collect_text(shapes: &[egui::epaint::ClippedShape]) -> String {
        let mut out = String::new();
        fn visit(shape: &egui::Shape, buf: &mut String) {
            match shape {
                egui::Shape::Text(text) => {
                    buf.push_str(text.galley.text());
                    buf.push('\n');
                }
                egui::Shape::Vec(items) => {
                    for item in items {
                        visit(item, buf);
                    }
                }
                _ => {}
            }
        }
        for clipped in shapes {
            visit(&clipped.shape, &mut out);
        }
        out
    }

    fn find_text_rect(shapes: &[egui::epaint::ClippedShape], needle: &str) -> Option<egui::Rect> {
        fn visit(shape: &egui::Shape, needle: &str) -> Option<egui::Rect> {
            match shape {
                egui::Shape::Text(text) if text.galley.text().contains(needle) => {
                    Some(text.visual_bounding_rect())
                }
                egui::Shape::Vec(items) => items.iter().find_map(|s| visit(s, needle)),
                _ => None,
            }
        }
        shapes.iter().find_map(|c| visit(&c.shape, needle))
    }

    fn run_modal_frame(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        click: Option<egui::Pos2>,
        time_s: f64,
    ) -> Vec<egui::epaint::ClippedShape> {
        let mut events = Vec::new();
        if let Some(pos) = click {
            events.push(egui::Event::PointerMoved(pos));
            events.push(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            });
            events.push(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            });
        }
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                Vec2::new(1280.0, 900.0),
            )),
            time: Some(time_s),
            events,
            ..Default::default()
        };
        let out = ctx.run_ui(raw, |ui| {
            crate::theme::apply_light_visuals(ui.ctx());
            crate::modal::show(app, ui);
        });
        let shapes = out.shapes.clone();
        out.drop_without_applying_deltas();
        shapes
    }

    fn sample_register_choice() -> PendingEncryptionChoiceAction {
        PendingEncryptionChoiceAction::Register {
            server_url: DEFAULT_SERVER_URL.to_string(),
            email: "choice@example.com".to_string(),
            username: Some("choice_user".to_string()),
            password: Zeroizing::new("strong-password-123".to_string()),
            display_name: Some("Choice Tester".to_string()),
            device_name: "TestPC".to_string(),
        }
    }

    fn sample_cloud_session(
        user_id: &str,
        mode: AccountEncryptionMode,
    ) -> (ActiveAccountSession, SyncPullResponse) {
        let user = UserProfile {
            user_id: user_id.to_string(),
            email: Some(format!("{user_id}@example.com")),
            username: user_id.to_string(),
            display_name: "Mode Tester".to_string(),
            created_at_ms: 1_000,
            must_change_password: false,
            e2ee_state: E2eeAccountState::Active,
            encryption_mode: mode,
        };
        let acct = ActiveAccountSession {
            server_url: DEFAULT_SERVER_URL.to_string(),
            user: user.clone(),
            access_token: "acc".to_string(),
            refresh_token: "ref".to_string(),
            access_expires_at_ms: 99_999,
            refresh_expires_at_ms: 99_999,
            device_name: "TestPC".to_string(),
            last_auth_ms: 1_000,
            server_id: Some("srv-ui-1".to_string()),
        };
        let pull = SyncPullResponse {
            server_cursor: 0,
            user,
            notebooks: Vec::new(),
            folders: Vec::new(),
            studio_prefs: None,
            e2ee_state: E2eeAccountState::Active,
            encryption_mode: mode,
            e2ee_key_bundle: None,
        };
        (acct, pull)
    }

    #[test]
    fn encryption_mode_choice_defaults_to_standard_enforces_confirmation_and_routes_both_modes() {
        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();

        open_encryption_mode_choice_modal(&mut app, sample_register_choice());
        assert_eq!(
            app.view.active_modal,
            Some(ActiveModal::EncryptionModeChoice)
        );
        assert_eq!(
            app.view.encryption_mode_choice.selected_mode,
            AccountEncryptionMode::ServerManaged
        );
        assert!(!app.view.encryption_mode_choice.confirmed);

        let _ = run_modal_frame(&ctx, &mut app, None, 0.02);
        let shapes = run_modal_frame(&ctx, &mut app, None, 0.25);
        let text = collect_text(&shapes);
        assert!(text.contains("Standard Encryption"), "{text}");
        assert!(text.contains("Recommended"), "{text}");
        assert!(
            text.contains("Maximum Privacy (End-to-End Encrypted)"),
            "{text}"
        );
        assert!(text.contains("Continue with Standard Encryption"), "{text}");

        // Clicking primary CTA before checking confirmation must NOT advance.
        let cta_pos = find_text_rect(&shapes, "Continue with Standard Encryption")
            .expect("standard CTA")
            .center();
        let _ = run_modal_frame(&ctx, &mut app, Some(cta_pos), 0.30);
        assert_eq!(
            app.view.active_modal,
            Some(ActiveModal::EncryptionModeChoice)
        );

        // Confirm Standard, then switch to Maximum Privacy -> confirmation must reset!
        app.view.encryption_mode_choice.confirmed = true;
        let e2ee_card_pos = find_text_rect(&shapes, "Maximum Privacy (End-to-End Encrypted)")
            .expect("e2ee card")
            .center();
        let _ = run_modal_frame(&ctx, &mut app, Some(e2ee_card_pos), 0.35);
        assert_eq!(
            app.view.encryption_mode_choice.selected_mode,
            AccountEncryptionMode::EndToEnd
        );
        assert!(
            !app.view.encryption_mode_choice.confirmed,
            "switching encryption mode must reset explicit confirmation checkbox"
        );

        // Confirm Maximum Privacy -> transitions to Recovery Key modal.
        app.view.encryption_mode_choice.confirmed = true;
        let shapes_e2ee = run_modal_frame(&ctx, &mut app, None, 0.40);
        let e2ee_cta = find_text_rect(&shapes_e2ee, "Continue to Recovery Key")
            .expect("e2ee CTA")
            .center();
        let _ = run_modal_frame(&ctx, &mut app, Some(e2ee_cta), 0.45);
        assert_eq!(app.view.active_modal, Some(ActiveModal::E2eeRecoveryKey));
        assert!(app.view.e2ee_recovery.recovery_key.is_some());

        // Re-open mode choice, confirm Standard -> dispatches Register(ServerManaged) directly with NO Recovery Key screen!
        let dispatched_standard = Rc::new(RefCell::new(false));
        let flag = Rc::clone(&dispatched_standard);
        app.hooks.web_sync_dispatch = Some(Box::new(move |cmd, _, _| {
            if matches!(
                cmd,
                SyncWorkerCommand::Register {
                    encryption: EncryptionSetupMode::ServerManaged,
                    ..
                }
            ) {
                *flag.borrow_mut() = true;
            }
        }));
        open_encryption_mode_choice_modal(&mut app, sample_register_choice());
        app.view.encryption_mode_choice.confirmed = true;
        let shapes_std = run_modal_frame(&ctx, &mut app, None, 0.55);
        let std_cta = find_text_rect(&shapes_std, "Continue with Standard Encryption")
            .expect("standard CTA")
            .center();
        let _ = run_modal_frame(&ctx, &mut app, Some(std_cta), 0.60);
        assert!(
            *dispatched_standard.borrow(),
            "Standard Encryption must dispatch Register(ServerManaged) directly"
        );
        assert_ne!(
            app.view.active_modal,
            Some(ActiveModal::E2eeRecoveryKey),
            "Standard Encryption must never open Recovery Key modal"
        );
    }

    #[test]
    fn recovery_key_modal_downloads_txt_and_requires_password_and_confirm_on_standard_upgrade() {
        type CapturedSave = (FileDialogKind, String, Vec<u8>);
        let ctx = egui::Context::default();
        let captured: Rc<RefCell<Vec<CapturedSave>>> = Rc::new(RefCell::new(Vec::new()));
        let cap_clone = Rc::clone(&captured);
        let hooks = PlatformHooks {
            save_bytes_dialog: Some(Box::new(move |kind, name, bytes| {
                cap_clone.borrow_mut().push((kind, name.to_string(), bytes));
            })),
            ..PlatformHooks::default()
        };
        let mut app = PaperCraftApp::new(papercraft_engine::Session::default(), hooks);
        let (acct, pull) = sample_cloud_session("u-std-up", AccountEncryptionMode::ServerManaged);
        let dek = Arc::new(AccountDek::generate().unwrap());
        let kctx = AccountKeyContext::new(&acct.user.user_id, 1, dek);
        app.session.enter_online_server_session(acct, pull);
        app.session
            .unlock_active_cloud_account(kctx, false)
            .unwrap();

        open_recovery_key_modal(
            &mut app,
            PendingE2eeAction::UpgradeStandardToE2ee {
                server_url: DEFAULT_SERVER_URL.to_string(),
            },
        )
        .expect("open standard->e2ee upgrade modal");
        let expected_key = app
            .view
            .e2ee_recovery
            .recovery_key
            .as_ref()
            .unwrap()
            .to_formatted_string();

        let _ = run_modal_frame(&ctx, &mut app, None, 0.02);
        let shapes = run_modal_frame(&ctx, &mut app, None, 0.25);
        let text = collect_text(&shapes);
        assert!(text.contains("Download .txt"), "{text}");
        assert!(text.contains("Copy"), "{text}");
        assert!(text.contains("Current account password"), "{text}");
        assert!(
            text.contains("server-managed recovery will be permanently removed"),
            "{text}"
        );

        let dl_pos = find_text_rect(&shapes, "Download .txt")
            .expect("Download .txt button")
            .center();
        let _ = run_modal_frame(&ctx, &mut app, Some(dl_pos), 0.30);
        assert!(app.view.e2ee_recovery.saved_txt_feedback);
        let saved = captured.borrow();
        assert_eq!(saved.len(), 1);
        assert_eq!(saved[0].0, FileDialogKind::Text);
        assert!(saved[0].1.starts_with("papercraft-recovery-key-"));
        assert!(saved[0].1.ends_with(".txt"));
        let txt_body = String::from_utf8(saved[0].2.clone()).unwrap();
        assert!(txt_body.contains(&expected_key), "{txt_body}");
    }

    #[test]
    fn system_card_and_account_surfaces_show_honest_labels_and_persistent_e2ee_indicator() {
        let ctx = egui::Context::default();

        // 1. Standard Encryption: honest wording, NEVER claims Zero-Knowledge / End-to-End Encrypted.
        let mut app_std = PaperCraftApp::default();
        let (std_acct, std_pull) =
            sample_cloud_session("u-std-ui", AccountEncryptionMode::ServerManaged);
        let std_dek = Arc::new(AccountDek::generate().unwrap());
        let std_ctx = AccountKeyContext::new(&std_acct.user.user_id, 1, std_dek);
        app_std
            .session
            .enter_online_server_session(std_acct, std_pull);
        app_std
            .session
            .unlock_active_cloud_account(std_ctx, false)
            .unwrap();

        let render_tall_system = |app: &mut PaperCraftApp| -> String {
            app.view.screen = crate::AppScreen::Editor;
            app.view.inspector_open = true;
            app.view.settings_tab = crate::SettingsTab::System;
            let mut text = String::new();
            for step in 0..2 {
                let raw = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        Vec2::new(1280.0, 1400.0),
                    )),
                    time: Some(step as f64 * 0.1),
                    ..Default::default()
                };
                let out = ctx.run_ui(raw, |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    let _ = crate::inspector::show_inner(app, ui);
                });
                text = collect_text(&out.shapes);
                out.drop_without_applying_deltas();
            }
            text
        };

        let std_text = render_tall_system(&mut app_std);
        assert!(std_text.contains("Standard Encryption"), "{std_text}");
        assert!(
            std_text.contains("Encrypted Storage & Sync (Server-Managed Recovery)"),
            "{std_text}"
        );
        assert!(
            std_text.contains("Upgrade to Maximum Privacy (E2EE)"),
            "{std_text}"
        );
        assert!(
            !std_text.contains("End-to-End Encrypted (Zero-Knowledge)"),
            "Standard Encryption must never claim Zero-Knowledge: {std_text}"
        );

        // 2. Maximum Privacy (E2EE): shows honest Zero-Knowledge label, Rotate Recovery Key,
        //    and persistent non-recoverable indicator on Profile Drawer + System card.
        let mut app_e2ee = PaperCraftApp::default();
        let (e2ee_acct, e2ee_pull) =
            sample_cloud_session("u-e2ee-ui", AccountEncryptionMode::EndToEnd);
        let e2ee_dek = Arc::new(AccountDek::generate().unwrap());
        let e2ee_ctx = AccountKeyContext::new(&e2ee_acct.user.user_id, 1, e2ee_dek);
        app_e2ee
            .session
            .enter_online_server_session(e2ee_acct, e2ee_pull);
        app_e2ee
            .session
            .unlock_active_cloud_account(e2ee_ctx, false)
            .unwrap();

        let e2ee_text = render_tall_system(&mut app_e2ee);
        assert!(e2ee_text.contains("Maximum Privacy (E2EE)"), "{e2ee_text}");
        assert!(
            e2ee_text.contains("End-to-End Encrypted (Zero-Knowledge)"),
            "{e2ee_text}"
        );
        assert!(e2ee_text.contains("Rotate Recovery Key"), "{e2ee_text}");

        // Verify Profile Drawer shows Privacy: End-to-End (E2EE) alongside active account,
        // and Standard Encryption shows Standard (Server Recovery) without claiming E2EE.
        let render_profile_drawer = |app: &mut PaperCraftApp| -> String {
            crate::open_profile_drawer(app);
            let mut text = String::new();
            let tokens = crate::theme::Tokens::light();
            for step in 0..2 {
                let raw = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        Vec2::new(420.0, 960.0),
                    )),
                    time: Some(0.5 + step as f64 * 0.1),
                    ..Default::default()
                };
                let out = ctx.run_ui(raw, |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    egui::CentralPanel::default().show(ui, |ui| {
                        crate::profile_drawer::show_drawer_contents(app, ui, &tokens);
                    });
                });
                text = collect_text(&out.shapes);
                out.drop_without_applying_deltas();
            }
            text
        };

        let e2ee_drawer = render_profile_drawer(&mut app_e2ee);
        assert!(e2ee_drawer.contains("End-to-End (E2EE)"), "{e2ee_drawer}");

        let std_drawer = render_profile_drawer(&mut app_std);
        assert!(std_drawer.contains("Standard Encryption"), "{std_drawer}");
        assert!(
            !std_drawer.contains("End-to-End (E2EE)"),
            "Standard account drawer must not claim E2EE: {std_drawer}"
        );
    }

    fn run_modal_frame_at(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        viewport: Vec2,
        events: Vec<egui::Event>,
        time_s: f64,
    ) -> Vec<egui::epaint::ClippedShape> {
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, viewport)),
            time: Some(time_s),
            predicted_dt: 0.04,
            events,
            ..Default::default()
        };
        let out = ctx.run_ui(raw, |ui| {
            crate::theme::apply_light_visuals(ui.ctx());
            crate::modal::show(app, ui);
        });
        let shapes = out.shapes.clone();
        out.drop_without_applying_deltas();
        shapes
    }

    fn click_events(pos: egui::Pos2) -> Vec<egui::Event> {
        vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ]
    }

    #[test]
    fn recovery_key_warning_fills_modal_width_without_clipping_and_blocks_outside_click() {
        let warning_full = "Store this key offline. If you forget your password and lose this key, encrypted notebooks cannot be recovered by the server.";
        for (vp, inner_pad) in [
            (Vec2::new(1280.0, 900.0), 19.0_f32),
            (Vec2::new(380.0, 760.0), 13.0_f32),
        ] {
            let ctx = egui::Context::default();
            let mut app = PaperCraftApp::default();
            open_recovery_key_modal(
                &mut app,
                PendingE2eeAction::ConvertLocalAccount {
                    server_url: DEFAULT_SERVER_URL.to_string(),
                    source_profile_id: "local-1".to_string(),
                    source_nickname: "Local".to_string(),
                    email: "warn@example.com".to_string(),
                    password: Zeroizing::new("strong-password-123".to_string()),
                    device_name: "TestPC".to_string(),
                    upload_batch: Box::new(papercraft_sync::SyncBatch {
                        client_cursor: 0,
                        device_name: "TestPC".to_string(),
                        local_docs: Vec::new(),
                        tombstones: Vec::new(),
                        folder_changes: Vec::new(),
                        prefs_push: None,
                        force_overwrite: false,
                    }),
                },
            )
            .unwrap();

            let mut t = 0.0_f64;
            let mut shapes = Vec::new();
            for _ in 0..8 {
                t += 0.04;
                shapes = run_modal_frame_at(&ctx, &mut app, vp, Vec::new(), t);
            }

            let modal_rect = ctx
                .data(|d| {
                    d.get_temp::<egui::Rect>(egui::Id::unique((
                        "papercraft_test_modal_rect",
                        ActiveModal::E2eeRecoveryKey.id_tag(),
                    )))
                })
                .expect("modal rect");
            let callout_rect = ctx
                .data(|d| {
                    d.get_temp::<egui::Rect>(egui::Id::unique("papercraft_test_e2ee_callout_rect"))
                })
                .expect("callout rect");

            let expected_left = modal_rect.left() + inner_pad;
            let expected_right = modal_rect.right() - inner_pad;
            assert!(
                (callout_rect.left() - expected_left).abs() <= 2.5
                    && (callout_rect.right() - expected_right).abs() <= 2.5,
                "vp={vp:?}: callout {callout_rect:?} must span modal inner [{expected_left}, {expected_right}]"
            );

            let text_rect =
                find_text_rect(&shapes, "Store this key offline").expect("warning text");
            assert!(
                text_rect.left() >= callout_rect.left() - 1.0
                    && text_rect.right() <= callout_rect.right() + 1.0
                    && text_rect.top() >= callout_rect.top() - 1.0
                    && text_rect.bottom() <= callout_rect.bottom() + 1.0,
                "vp={vp:?}: warning text {text_rect:?} clipped outside callout {callout_rect:?}"
            );
            let rendered = collect_text(&shapes);
            assert!(
                rendered.contains(warning_full),
                "vp={vp:?}: missing warning text in {rendered}"
            );

            // Clicking outside on the dimmed backdrop must NOT dismiss Recovery Key modal.
            let outside = egui::pos2(8.0, 8.0);
            assert!(!modal_rect.contains(outside));
            let _ = run_modal_frame_at(&ctx, &mut app, vp, click_events(outside), t + 0.05);
            assert_eq!(app.view.active_modal, Some(ActiveModal::E2eeRecoveryKey));

            // Escape must NOT dismiss Recovery Key modal either.
            assert!(!app.try_handle_modal_escape());
            assert_eq!(app.view.active_modal, Some(ActiveModal::E2eeRecoveryKey));

            // Explicit Cancel button closes cleanly and clears recovery key secret.
            let cancel_pos = find_text_rect(&shapes, "Cancel").expect("Cancel").center();
            let _ = run_modal_frame_at(&ctx, &mut app, vp, click_events(cancel_pos), t + 0.10);
            assert_eq!(app.view.active_modal, None);
            assert!(app.view.e2ee_recovery.recovery_key.is_none());
        }
    }

    #[test]
    fn encryption_mode_choice_and_unlock_block_outside_clicks_and_fill_callouts() {
        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();
        let vp = Vec2::new(1280.0, 900.0);

        open_encryption_mode_choice_modal(&mut app, sample_register_choice());
        let mut t = 0.0_f64;
        for _ in 0..8 {
            t += 0.04;
            let _ = run_modal_frame_at(&ctx, &mut app, vp, Vec::new(), t);
        }
        let modal_rect = ctx
            .data(|d| {
                d.get_temp::<egui::Rect>(egui::Id::unique((
                    "papercraft_test_modal_rect",
                    ActiveModal::EncryptionModeChoice.id_tag(),
                )))
            })
            .expect("mode choice rect");
        let callout_rect = ctx
            .data(|d| {
                d.get_temp::<egui::Rect>(egui::Id::unique("papercraft_test_e2ee_callout_rect"))
            })
            .expect("mode choice callout rect");
        assert!(
            (callout_rect.left() - (modal_rect.left() + 19.0)).abs() <= 2.5
                && (callout_rect.right() - (modal_rect.right() - 19.0)).abs() <= 2.5,
            "mode choice callout {callout_rect:?} must fill modal width {modal_rect:?}"
        );
        t += 0.05;
        let _ = run_modal_frame_at(&ctx, &mut app, vp, click_events(egui::pos2(8.0, 8.0)), t);
        assert_eq!(
            app.view.active_modal,
            Some(ActiveModal::EncryptionModeChoice)
        );

        // Unlock modal with post-password-reset hint must fill warning width and ignore outside click + Escape.
        open_unlock_modal_for_e2ee_password_reset(&mut app);
        for _ in 0..12 {
            t += 0.04;
            let _ = run_modal_frame_at(&ctx, &mut app, vp, Vec::new(), t);
        }
        let unlock_rect = ctx
            .data(|d| {
                d.get_temp::<egui::Rect>(egui::Id::unique((
                    "papercraft_test_modal_rect",
                    ActiveModal::E2eeUnlock.id_tag(),
                )))
            })
            .expect("unlock rect");
        assert!(
            unlock_rect.height() <= 540.0,
            "E2eeUnlock with post-reset hint must stay compact without vertical blank void: {unlock_rect:?}"
        );
        let unlock_callout = ctx
            .data(|d| {
                d.get_temp::<egui::Rect>(egui::Id::unique("papercraft_test_e2ee_callout_rect"))
            })
            .expect("unlock callout rect");
        assert!(
            (unlock_callout.left() - (unlock_rect.left() + 19.0)).abs() <= 2.5
                && (unlock_callout.right() - (unlock_rect.right() - 19.0)).abs() <= 2.5,
            "unlock callout {unlock_callout:?} must fill modal width {unlock_rect:?}"
        );
        t += 0.05;
        let _ = run_modal_frame_at(&ctx, &mut app, vp, click_events(egui::pos2(8.0, 8.0)), t);
        assert_eq!(app.view.active_modal, Some(ActiveModal::E2eeUnlock));
        assert!(!app.try_handle_modal_escape());
        assert_eq!(app.view.active_modal, Some(ActiveModal::E2eeUnlock));
    }

    #[test]
    fn unlock_modal_stays_compact_never_sticks_busy_and_unlocks_with_password() {
        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();
        let (acct, pull) = sample_cloud_session("u-unlock-reg", AccountEncryptionMode::EndToEnd);
        let dek = Arc::new(AccountDek::generate().unwrap());
        let rk = RecoveryKey::generate().unwrap();
        let bundle = create_key_bundle(
            &acct.user.user_id,
            1,
            &dek,
            "correct-pass-99",
            &rk,
            E2eeKdfParams::default(),
        )
        .unwrap();
        app.session.enter_online_server_session(acct.clone(), pull);
        assert!(app.session.is_cloud_e2ee_locked());

        let vp = Vec2::new(1280.0, 960.0);
        let mut t = 0.0_f64;

        // Auto-open via show_ui when bundle is missing must NOT lock UI busy=true.
        for _ in 0..6 {
            t += 0.04;
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vp)),
                time: Some(t),
                predicted_dt: 0.04,
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| app.show_ui(ui));
            out.drop_without_applying_deltas();
        }
        assert_eq!(app.view.active_modal, Some(ActiveModal::E2eeUnlock));
        assert!(
            !app.view.e2ee_unlock.busy,
            "auto-opening unlock modal must never trap controls disabled"
        );
        let compact_rect = ctx
            .data(|d| {
                d.get_temp::<egui::Rect>(egui::Id::unique((
                    "papercraft_test_modal_rect",
                    ActiveModal::E2eeUnlock.id_tag(),
                )))
            })
            .expect("unlock modal rect");
        assert!(
            compact_rect.height() <= 460.0,
            "E2eeUnlock must stay compact without vertical blank void: {compact_rect:?}"
        );

        // Even if a background FetchE2eeBundle arrives while busy=true and password is empty,
        // busy must clear back to false cleanly.
        app.view.e2ee_unlock.busy = true;
        crate::sync_worker::apply_e2ee_bundle_fetched(
            &mut app,
            &ctx,
            acct.user.user_id.clone(),
            E2eeAccountState::Active,
            AccountEncryptionMode::EndToEnd,
            Some(bundle.clone()),
            None,
        );
        assert!(
            !app.view.e2ee_unlock.busy,
            "background bundle fetch with empty credentials must clear busy"
        );
        assert!(app.view.e2ee_unlock.error.is_none());

        // Submitting empty password must show error and keep busy=false.
        submit_unlock_attempt(&mut app, &ctx);
        assert!(!app.view.e2ee_unlock.busy);
        assert!(
            app.view
                .e2ee_unlock
                .error
                .as_deref()
                .is_some_and(|e| e.contains("Enter your account password"))
        );

        // Wrong password shows clear wrong-password feedback and keeps busy=false.
        app.view.e2ee_unlock.password = Zeroizing::new("wrong-pass-00".to_string());
        submit_unlock_attempt(&mut app, &ctx);
        assert!(!app.view.e2ee_unlock.busy);
        assert!(
            app.view
                .e2ee_unlock
                .error
                .as_deref()
                .is_some_and(|e| e.contains("Incorrect account password")),
            "unexpected error: {:?}",
            app.view.e2ee_unlock.error
        );

        // Switch Account remains clickable even when busy=true.
        app.view.e2ee_unlock.busy = true;
        t += 0.04;
        let busy_shapes = run_modal_frame_at(&ctx, &mut app, vp, Vec::new(), t);
        let switch_pos = find_text_rect(&busy_shapes, "Switch Account")
            .expect("Switch Account button")
            .center();
        t += 0.04;
        let _ = run_modal_frame_at(&ctx, &mut app, vp, click_events(switch_pos), t);
        assert_eq!(
            app.view.active_modal,
            Some(ActiveModal::SelectLocalAccount),
            "Switch Account must remain clickable even when busy"
        );

        // Reopen unlock modal and unlock cleanly with the correct password.
        open_unlock_modal(&mut app);
        app.view.e2ee_unlock.password = Zeroizing::new("correct-pass-99".to_string());
        app.view.e2ee_unlock.remember_on_device = false;
        submit_unlock_attempt(&mut app, &ctx);
        assert!(
            !app.session.is_cloud_e2ee_locked(),
            "correct password must unlock the synced account"
        );
        assert_eq!(app.view.active_modal, None);
    }

    #[test]
    fn profile_encryption_button_opens_honest_encryption_info_modal_for_e2ee_and_standard() {
        let tokens = crate::theme::Tokens::light();

        for (mode, expected_snippets, forbidden_snippets) in [
            (
                AccountEncryptionMode::EndToEnd,
                vec![
                    "End-to-End Encrypted (Zero-Knowledge)",
                    "cannot recover your notebooks",
                    "*.pcraft.enc",
                    "Rotate Recovery Key",
                ],
                vec!["Server-managed password reset"],
            ),
            (
                AccountEncryptionMode::ServerManaged,
                vec![
                    "Encrypted Storage & Sync (Server-Managed Recovery)",
                    "Server-managed password reset",
                    "*.pcraft.enc",
                    "Upgrade to Maximum Privacy",
                ],
                vec!["End-to-End Encrypted (Zero-Knowledge)"],
            ),
        ] {
            let ctx = egui::Context::default();
            let mut app = PaperCraftApp::default();
            let (acct, pull) = sample_cloud_session("u-info-btn", mode);
            let dek = Arc::new(AccountDek::generate().unwrap());
            let kctx = AccountKeyContext::new(&acct.user.user_id, 1, dek);
            app.session.enter_online_server_session(acct, pull);
            app.session
                .unlock_active_cloud_account(kctx, false)
                .unwrap();

            crate::open_profile_drawer(&mut app);
            // Render Profile Drawer and locate the encryption info button immediately left of Active pill.
            let mut active_rect = None;
            for step in 0..2 {
                let raw = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        Vec2::new(420.0, 900.0),
                    )),
                    time: Some(0.1 + step as f64 * 0.05),
                    ..Default::default()
                };
                let out = ctx.run_ui(raw, |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    egui::CentralPanel::default().show(ui, |ui| {
                        crate::profile_drawer::show_drawer_contents(&mut app, ui, &tokens);
                    });
                });
                active_rect = find_text_rect(&out.shapes, "Active");
                out.drop_without_applying_deltas();
            }
            let active_r = active_rect.expect("Active pill rect");
            // Standard 30x30 encryption info button sits directly left of the Active pill.
            let btn_click = egui::pos2(active_r.left() - 28.0, active_r.center().y);
            let click_raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(420.0, 900.0),
                )),
                time: Some(0.30),
                events: click_events(btn_click),
                ..Default::default()
            };
            let out = ctx.run_ui(click_raw, |ui| {
                crate::theme::apply_light_visuals(ui.ctx());
                egui::CentralPanel::default().show(ui, |ui| {
                    crate::profile_drawer::show_drawer_contents(&mut app, ui, &tokens);
                });
            });
            out.drop_without_applying_deltas();
            assert_eq!(
                app.view.active_modal,
                Some(ActiveModal::EncryptionInfo),
                "clicking Profile encryption button must open EncryptionInfo modal for {mode:?}"
            );

            // Render EncryptionInfo modal and verify accurate labels & compact height.
            let vp = Vec2::new(1280.0, 900.0);
            let mut shapes = Vec::new();
            for step in 0..6 {
                shapes =
                    run_modal_frame_at(&ctx, &mut app, vp, Vec::new(), 0.4 + step as f64 * 0.04);
            }
            let text = collect_text(&shapes);
            for expected in expected_snippets {
                assert!(
                    text.contains(expected),
                    "mode={mode:?}: expected `{expected}` in EncryptionInfo modal:\n{text}"
                );
            }
            for forbidden in forbidden_snippets {
                assert!(
                    !text.contains(forbidden),
                    "mode={mode:?}: forbidden `{forbidden}` appeared in EncryptionInfo modal:\n{text}"
                );
            }
        }
    }

    #[test]
    fn opening_encrypted_sync_file_displays_friendly_export_guidance() {
        let mut app = PaperCraftApp::default();
        let dek = Arc::new(AccountDek::generate().unwrap());
        let kctx = AccountKeyContext::new("u-import-err", 1, dek);
        let sealed = kctx
            .seal(
                papercraft_sync::ArtifactKind::LocalNotebook,
                "",
                b"dummy-pcraft",
            )
            .unwrap();
        let tmp = std::env::temp_dir().join(format!(
            "papercraft_enc_open_test_{}.pcraft.enc",
            std::process::id()
        ));
        std::fs::write(&tmp, &sealed).unwrap();
        let loaded = app.load_picked_open_file(crate::PickedOpenFile::Path(tmp.clone()));
        let _ = std::fs::remove_file(&tmp);
        assert!(!loaded, "opening encrypted file directly must fail cleanly");
        let msg = app
            .session
            .last_export_status
            .as_deref()
            .expect("friendly status message on opening encrypted file");
        assert!(
            msg.contains("encrypted for a synced PaperCraft account") && msg.contains("Export"),
            "unexpected status message: {msg}"
        );
        assert!(
            !msg.contains("unrecognized binary"),
            "must never leak cryptic binary header error: {msg}"
        );
    }
}

//! End-to-End Encryption (E2EE) modals: Recovery Key confirmation (account creation,
//! local-to-sync conversion, legacy upgrade, and key rotation) and account Unlock / Recovery.

use std::sync::Arc;

use egui::{CornerRadius, Margin, RichText, Stroke, Vec2};
use papercraft_sync::{
    AccountDek, AccountKeyContext, RecoveryKey, create_key_bundle, unwrap_dek_with_password,
    unwrap_dek_with_recovery_key,
};
use papercraft_sync_protocol::{E2eeKdfParams, E2eeKeyBundle, validate_password};
use zeroize::Zeroizing;

use crate::PaperCraftApp;
use crate::icons::{Icon, SwitchOption, compact_icon_button, paint_icon, segmented_switch};
use crate::inspector::{card_frame, recessed_well_frame};
use crate::modal::{
    ActiveModal, danger_action_button, primary_action_button, secondary_action_button,
};
use crate::sync_worker::SyncWorkerCommand;
use crate::theme::Tokens;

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
    pub copied_feedback: bool,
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
        self.copied_feedback = false;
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
        self.remember_on_device = true;
        self.busy = false;
        self.error = None;
        self.unlocked_dek_for_rewrap = None;
    }
}

/// Generates a fresh DEK and Recovery Key and opens [`ActiveModal::E2eeRecoveryKey`].
pub fn open_recovery_key_modal(
    app: &mut PaperCraftApp,
    action: PendingE2eeAction,
) -> Result<(), String> {
    let dek = match &action {
        PendingE2eeAction::RotateRecoveryKey { .. } => app
            .session
            .active_account_key_context()
            .map(|ctx| Arc::clone(ctx.dek()))
            .ok_or_else(|| {
                "Unlock this synced account before rotating its recovery key.".to_string()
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

fn format_recovery_key_two_rows(formatted: &str) -> (String, String) {
    let parts: Vec<&str> = formatted.split('-').collect();
    let mid = parts.len().div_ceil(2);
    let top = parts[..mid].join("-");
    let bottom = parts[mid..].join("-");
    (top, bottom)
}

/// Renders the Recovery Key confirmation modal body.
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
                | PendingE2eeAction::RotateRecoveryKey { .. }
        )
    );
    let is_upgrade = matches!(
        app.view.e2ee_recovery.action.as_ref(),
        Some(PendingE2eeAction::UpgradeExistingAccount { .. })
    );
    let subtitle = app.view.e2ee_recovery.subtitle();

    ui.spacing_mut().item_spacing.y = 10.0;
    ui.add(egui::Label::new(RichText::new(subtitle).size(12.2).color(t.text_muted)).wrap());

    card_frame(t).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            let icon_rect = egui::Rect::from_center_size(
                ui.cursor().min + egui::vec2(8.0, 9.0),
                Vec2::splat(15.0),
            );
            paint_icon(ui.painter(), icon_rect, Icon::Lock, t.accent);
            ui.add_space(20.0);
            ui.label(crate::theme::ui_label_strong("Recovery Key", 12.5, t.text));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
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
            });
        });
        ui.add_space(6.0);
        recessed_well_frame(t).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.vertical_centered(|ui| {
                ui.add(
                    egui::Label::new(
                        RichText::new(row_a)
                            .monospace()
                            .size(14.0)
                            .strong()
                            .color(t.text),
                    )
                    .selectable(true),
                );
                if !row_b.is_empty() {
                    ui.add(
                        egui::Label::new(
                            RichText::new(row_b)
                                .monospace()
                                .size(14.0)
                                .strong()
                                .color(t.text),
                        )
                        .selectable(true),
                    );
                }
            });
        });
    });

    if needs_password {
        card_frame(t).show(ui, |ui| {
            ui.set_width(ui.available_width());
            let label = if is_upgrade {
                "Account password"
            } else {
                "Current account password"
            };
            ui.label(crate::theme::ui_label_strong(label, 12.2, t.text));
            ui.add(
                egui::Label::new(
                    RichText::new("Protects your encrypted key bundle with Argon2id.")
                        .size(11.3)
                        .color(t.text_muted),
                )
                .wrap(),
            );
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let mut draft = app.view.e2ee_recovery.password_confirm.as_str().to_string();
                let resp = ui.add_sized(
                    [ui.available_width() - 34.0, 32.0],
                    egui::TextEdit::singleline(&mut draft)
                        .password(!app.view.e2ee_recovery.show_password)
                        .hint_text("Enter account password"),
                );
                if resp.changed() {
                    app.view.e2ee_recovery.password_confirm = Zeroizing::new(draft);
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

    egui::Frame::NONE
        .fill(t.warning_fg.gamma_multiply(0.10))
        .stroke(Stroke::new(1.0, t.warning_fg.gamma_multiply(0.35)))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.add(
                egui::Label::new(
                    RichText::new(
                        "Store this key offline. If you forget your password and lose this key, encrypted notebooks cannot be recovered.",
                    )
                    .size(11.6)
                    .color(t.text),
                )
                .wrap(),
            );
        });

    ui.checkbox(
        &mut app.view.e2ee_recovery.confirmed_saved,
        RichText::new("I saved my recovery key somewhere safe").size(12.3),
    );

    if let Some(ref err) = app.view.e2ee_recovery.error {
        ui.add(egui::Label::new(RichText::new(err).size(12.0).color(t.danger_fg)).wrap());
    }
    false
}

/// Renders the Recovery Key modal footer buttons.
pub(crate) fn render_recovery_footer(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    t: &Tokens,
) -> bool {
    let busy = app.view.e2ee_recovery.busy;
    let can_confirm = app.view.e2ee_recovery.confirmed_saved && !busy;
    let primary_label = match app.view.e2ee_recovery.action.as_ref() {
        Some(PendingE2eeAction::Register { .. }) => "Create Encrypted Account",
        Some(PendingE2eeAction::ConvertLocalAccount { .. }) => "Encrypt & Convert",
        Some(PendingE2eeAction::UpgradeExistingAccount { .. }) => "Enable Encryption",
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
                dek,
                recovery_key: rk,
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
                dek,
                recovery_key: rk,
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
            let pw = app.view.e2ee_recovery.password_confirm.clone();
            if pw.is_empty() {
                app.view.e2ee_recovery.error =
                    Some("Enter your account password to continue.".to_string());
                return;
            }
            let Some(session) = app.session.active_account_session().cloned() else {
                app.view.e2ee_recovery.error =
                    Some("Sign in to a synced account first.".to_string());
                return;
            };
            let bundle = match create_key_bundle(
                &session.user.user_id,
                1,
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
                dek: Some(dek),
                is_upgrade: true,
            };
            if !crate::sync_worker::dispatch_command(app, Some(ctx), cmd) {
                app.view.e2ee_recovery.busy = false;
                app.view.e2ee_recovery.error =
                    Some("Background network worker is unavailable.".to_string());
            }
        }
        PendingE2eeAction::RotateRecoveryKey { .. } => {
            let pw = app.view.e2ee_recovery.password_confirm.clone();
            if pw.is_empty() {
                app.view.e2ee_recovery.error =
                    Some("Enter your current password to confirm.".to_string());
                return;
            }
            let Some(session) = app.session.active_account_session().cloned() else {
                app.view.e2ee_recovery.error =
                    Some("Sign in to a synced account first.".to_string());
                return;
            };
            let epoch = app
                .session
                .active_e2ee_key_bundle()
                .map_or(1, |b| b.key_epoch);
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
                dek: None,
                is_upgrade: false,
            };
            if !crate::sync_worker::dispatch_command(app, Some(ctx), cmd) {
                app.view.e2ee_recovery.busy = false;
                app.view.e2ee_recovery.error =
                    Some("Background network worker is unavailable.".to_string());
            }
        }
    }
}

/// Renders the Account Unlock / Recovery modal body.
pub(crate) fn render_unlock_body(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) -> bool {
    let acct_label = app
        .session
        .active_account_session()
        .map(|s| s.user.primary_label())
        .unwrap_or_else(|| "Synced Account".to_string());
    let has_bundle = app.session.active_e2ee_key_bundle().is_some();

    ui.spacing_mut().item_spacing.y = 10.0;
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

    if app.view.e2ee_unlock.show_rewrap_prompt {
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
    } else {
        let opts = [
            SwitchOption::new(
                Some(Icon::Lock),
                Some("Password"),
                "Unlock using your account password",
                true,
            ),
            SwitchOption::new(
                Some(Icon::Duplicate),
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
                            .hint_text("XXXX-XXXX-XXXX-…"),
                    );
                    if resp.changed() {
                        app.view.e2ee_unlock.recovery_key_input = Zeroizing::new(rk);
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

        ui.checkbox(
            &mut app.view.e2ee_unlock.remember_on_device,
            RichText::new(format!(
                "Remember key on this device ({})",
                app.session.key_store_backend_name()
            ))
            .size(12.0),
        );
    }

    if let Some(ref err) = app.view.e2ee_unlock.error {
        ui.add(egui::Label::new(RichText::new(err).size(12.0).color(t.danger_fg)).wrap());
    }
    false
}

/// Renders the Account Unlock modal footer buttons.
pub(crate) fn render_unlock_footer(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) -> bool {
    let busy = app.view.e2ee_unlock.busy;
    let mut close_now = false;
    ui.horizontal(|ui| {
        if danger_action_button(ui, "Sign Out", !busy, t).clicked() && !busy {
            crate::sync_worker::complete_sign_out(app, ui.ctx());
            app.view.e2ee_unlock.reset();
            close_now = true;
        }
        if secondary_action_button(ui, "Switch Account", !busy, t).clicked() && !busy {
            app.view.e2ee_unlock.reset();
            crate::modal::open(app, ActiveModal::SelectLocalAccount);
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let label = if app.view.e2ee_unlock.show_rewrap_prompt {
                "Save & Unlock"
            } else {
                "Unlock"
            };
            if primary_action_button(ui, label, !busy, t).clicked() && !busy {
                if app.view.e2ee_unlock.show_rewrap_prompt {
                    submit_rewrap_after_recovery(app, ui.ctx());
                } else {
                    submit_unlock_attempt(app, ui.ctx());
                }
            }
        });
    });
    close_now
}

fn submit_unlock_attempt(app: &mut PaperCraftApp, ctx: &egui::Context) {
    let Some(session) = app.session.active_account_session().cloned() else {
        app.view.e2ee_unlock.error = Some("No active synced account.".to_string());
        return;
    };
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
        Err(err) => {
            app.view.e2ee_unlock.busy = false;
            app.view.e2ee_unlock.error = Some(err.to_string());
            return;
        }
    };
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
            app.view.e2ee_unlock.busy = false;
            app.view.e2ee_unlock.error = Some(err);
        }
    }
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

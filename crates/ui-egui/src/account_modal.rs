//! Account sign-in, Offline-First server caching, local profiles, and local-to-cloud conversion.

use std::collections::{BTreeSet, HashMap};

use egui::{Color32, CornerRadius, Margin, Rect, Sense, Stroke, StrokeKind, Vec2};
use papercraft_sync::{
    ActiveAccountSession, EntitySyncStatus, RememberedServerAccount, SyncConnectionState,
    SyncStatusSummary,
};
use papercraft_sync_protocol::{
    DEFAULT_SERVER_URL, MIN_PASSWORD_LEN, PROTOCOL_VERSION, ServerCompatibilityStatus,
    ServerInfoResponse, normalize_email, normalize_server_url, normalize_username, now_unix_ms,
    sanitize_display_name, sanitize_server_id, validate_password,
};
use serde_json::json;

use crate::PaperCraftApp;
use crate::icons::{Icon, SwitchLayout, SwitchOption, paint_icon, segmented_switch};
use crate::modal::{danger_action_button, primary_action_button, secondary_action_button};
use crate::sync_worker::{
    SyncWorkerCommand, complete_forget_server_account, complete_sign_out,
    create_local_account_and_switch, finish_workspace_switch, prepare_workspace_switch,
    switch_to_local_account_clean, trigger_manual_sync,
};
use crate::theme::Tokens;

const CARD_RADIUS: f32 = 10.0;
const SERVER_URL_PROBE_DEBOUNCE_S: f64 = 0.45;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AccountModalMode {
    #[default]
    Add,
    Edit,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EditServerSection {
    #[default]
    Profile,
    Security,
    SyncServer,
}

impl EditServerSection {
    pub(crate) const fn flow_order(self) -> isize {
        match self {
            Self::Profile => 0,
            Self::Security => 1,
            Self::SyncServer => 2,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EditLocalSection {
    #[default]
    LocalProfile,
    SyncToServer,
}

impl EditLocalSection {
    pub(crate) const fn flow_order(self) -> isize {
        match self {
            Self::LocalProfile => 0,
            Self::SyncToServer => 1,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AuthTab {
    #[default]
    SignIn,
    CreateAccount,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AddAccountMode {
    #[default]
    Server,
    Local,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ProfileSection {
    #[default]
    Accounts,
    Appearance,
    System,
}

impl ProfileSection {
    pub(crate) const fn flow_order(self) -> isize {
        match self {
            Self::Accounts => 0,
            Self::Appearance => 1,
            Self::System => 2,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PendingUnsyncedSwitchTarget {
    AuthForm,
    QuickLogin { server_url: String, user_id: String },
    PasswordReset,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingUnsyncedSwitch {
    pub outgoing_label: String,
    pub pending_count: usize,
    pub target_label: String,
    pub target: PendingUnsyncedSwitchTarget,
}

#[derive(Clone, Debug)]
pub struct PasswordResetFlowState {
    pub active: bool,
    pub identifier: String,
    pub recovery_code: String,
    pub show_recovery_code: bool,
    pub new_password: String,
    pub confirm_password: String,
    pub show_new_password: bool,
    pub busy: bool,
    pub banner_message: Option<String>,
    pub code_preverified: bool,
}

impl Default for PasswordResetFlowState {
    fn default() -> Self {
        Self {
            active: false,
            identifier: String::new(),
            recovery_code: String::new(),
            show_recovery_code: true,
            new_password: String::new(),
            confirm_password: String::new(),
            show_new_password: false,
            busy: false,
            banner_message: None,
            code_preverified: false,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ServerProbeState {
    #[default]
    Untested,
    Checking {
        server_url: String,
    },
    Connected {
        server_url: String,
        version: String,
        protocol_version: u32,
        registration_open: bool,
        storage_engine: String,
        max_notebook_bytes: usize,
        compatibility: ServerCompatibilityStatus,
        server_id: Option<String>,
    },
    Failed {
        server_url: String,
        message: String,
    },
}

impl ServerProbeState {
    pub fn is_connected(&self) -> bool {
        matches!(self, Self::Connected { .. })
    }

    /// Returns the evaluated server compatibility status when `/api/v1/health` succeeded.
    pub fn compatibility(&self) -> Option<&ServerCompatibilityStatus> {
        match self {
            Self::Connected { compatibility, .. } => Some(compatibility),
            _ => None,
        }
    }

    /// Returns `true` when the server responded with an incompatible version or protocol.
    pub fn is_incompatible(&self) -> bool {
        self.compatibility()
            .is_some_and(ServerCompatibilityStatus::is_blocked)
    }

    /// Returns the observed persistent `server_id` when `/api/v1/health` reported one.
    pub fn server_id(&self) -> Option<&str> {
        match self {
            Self::Connected { server_id, .. } => server_id.as_deref(),
            _ => None,
        }
    }

    fn target_url(&self) -> Option<&str> {
        match self {
            Self::Untested => None,
            Self::Checking { server_url }
            | Self::Connected { server_url, .. }
            | Self::Failed { server_url, .. } => Some(server_url.as_str()),
        }
    }
}

#[derive(Clone, Debug)]
pub struct AccountDraftState {
    pub modal_mode: AccountModalMode,
    pub edit_server_section: EditServerSection,
    pub edit_local_section: EditLocalSection,
    pub tab: AuthTab,
    pub add_account_mode: AddAccountMode,
    pub profile_section: ProfileSection,
    pub profile_probe_pending: bool,
    pub server_url: String,
    pub url_probe_debounce_url: Option<String>,
    pub url_probe_debounce_deadline_s: Option<f64>,
    pub url_probe_last_auto_url: Option<String>,
    pub email_or_username: String,
    pub signup_username: String,
    pub display_name: String,
    pub password: String,
    pub show_password: bool,
    pub confirm_password: String,
    pub show_confirm_password: bool,
    pub auth_busy: bool,
    pub password_reset: PasswordResetFlowState,
    pub probe: ServerProbeState,
    pub server_probes: HashMap<String, ServerProbeState>,
    pub quick_login_key: Option<(String, String)>,
    pub quick_login_password: String,
    pub quick_login_show_password: bool,
    pub quick_login_error: Option<String>,
    pub quick_login_focus_pending: bool,
    pub reauth_password: String,
    pub reauth_show_password: bool,
    pub reauth_error: Option<String>,
    pub reauth_pending: bool,
    pub disconnect_notice: Option<String>,
    pub select_local_new_name: String,
    pub select_local_error: Option<String>,
    pub select_local_focus_pending: bool,
    pub selector_other_server_open: bool,
    pub server_switch_form_open: bool,
    pub pending_unsynced_switch: Option<PendingUnsyncedSwitch>,
    pub local_profile_rename_draft: String,
    pub convert_source_profile_id: String,
    pub convert_source_nickname: String,
    pub convert_source_notebook_count: usize,
    pub convert_email: String,
    pub convert_password: String,
    pub convert_confirm_password: String,
    pub convert_show_password: bool,
    pub convert_busy: bool,
    pub convert_progress_stage: String,
    pub convert_progress_completed: usize,
    pub convert_progress_total: usize,
    pub convert_error: Option<String>,
    pub convert_focus_pending: bool,
    pub profiles_panel_open: bool,
    pub new_profile_name: String,
    pub renaming_profile_id: Option<String>,
    pub rename_profile_draft: String,
    pub pending_delete_profile_id: Option<String>,
    pub delete_profile_confirm_input: String,
    pub pending_delete_profile_scroll_pending: bool,
    pub delete_profile_paste_blocked: bool,
    pub pending_forget_server_key: Option<(String, String)>,
    pub edit_display_name: String,
    pub edit_username: String,
    pub profile_save_busy: bool,
    pub change_email_open: bool,
    pub new_email_draft: String,
    pub change_email_password: String,
    pub show_change_email_password: bool,
    pub change_email_busy: bool,
    pub current_password_draft: String,
    pub new_password_draft: String,
    pub confirm_new_password_draft: String,
    pub show_change_pw_current: bool,
    pub show_change_pw_new: bool,
    pub change_password_busy: bool,
    pub status_message: Option<String>,
    pub error_message: Option<String>,
}

impl Default for AccountDraftState {
    fn default() -> Self {
        Self {
            modal_mode: AccountModalMode::Add,
            edit_server_section: EditServerSection::Profile,
            edit_local_section: EditLocalSection::LocalProfile,
            tab: AuthTab::SignIn,
            add_account_mode: AddAccountMode::Server,
            profile_section: ProfileSection::Accounts,
            profile_probe_pending: false,
            server_url: DEFAULT_SERVER_URL.to_string(),
            url_probe_debounce_url: None,
            url_probe_debounce_deadline_s: None,
            url_probe_last_auto_url: None,
            email_or_username: String::new(),
            signup_username: String::new(),
            display_name: String::new(),
            password: String::new(),
            show_password: false,
            confirm_password: String::new(),
            show_confirm_password: false,
            auth_busy: false,
            password_reset: PasswordResetFlowState::default(),
            probe: ServerProbeState::Untested,
            server_probes: HashMap::new(),
            quick_login_key: None,
            quick_login_password: String::new(),
            quick_login_show_password: false,
            quick_login_error: None,
            quick_login_focus_pending: false,
            reauth_password: String::new(),
            reauth_show_password: false,
            reauth_error: None,
            reauth_pending: false,
            disconnect_notice: None,
            select_local_new_name: String::new(),
            select_local_error: None,
            select_local_focus_pending: false,
            selector_other_server_open: false,
            server_switch_form_open: false,
            pending_unsynced_switch: None,
            local_profile_rename_draft: String::new(),
            convert_source_profile_id: String::new(),
            convert_source_nickname: String::new(),
            convert_source_notebook_count: 0,
            convert_email: String::new(),
            convert_password: String::new(),
            convert_confirm_password: String::new(),
            convert_show_password: false,
            convert_busy: false,
            convert_progress_stage: String::new(),
            convert_progress_completed: 0,
            convert_progress_total: 0,
            convert_error: None,
            convert_focus_pending: false,
            profiles_panel_open: false,
            new_profile_name: String::new(),
            renaming_profile_id: None,
            rename_profile_draft: String::new(),
            pending_delete_profile_id: None,
            delete_profile_confirm_input: String::new(),
            pending_delete_profile_scroll_pending: false,
            delete_profile_paste_blocked: false,
            pending_forget_server_key: None,
            edit_display_name: String::new(),
            edit_username: String::new(),
            profile_save_busy: false,
            change_email_open: false,
            new_email_draft: String::new(),
            change_email_password: String::new(),
            show_change_email_password: false,
            change_email_busy: false,
            current_password_draft: String::new(),
            new_password_draft: String::new(),
            confirm_new_password_draft: String::new(),
            show_change_pw_current: false,
            show_change_pw_new: false,
            change_password_busy: false,
            status_message: None,
            error_message: None,
        }
    }
}

pub(crate) fn norm_probe_url_key(server_url: &str) -> String {
    normalize_server_url(server_url)
        .unwrap_or_else(|_| server_url.trim().trim_end_matches('/').to_string())
}

impl AccountDraftState {
    /// Returns true while the active server URL probe is actively running.
    pub fn is_testing(&self) -> bool {
        matches!(self.probe, ServerProbeState::Checking { .. })
    }

    /// Returns the most recently observed server status for `server_url`.
    pub fn probe_for(&self, server_url: &str) -> ServerProbeState {
        let key = norm_probe_url_key(server_url);
        if let Some(found) = self.server_probes.get(&key) {
            return found.clone();
        }
        if urls_match(&self.server_url, server_url) {
            return self.probe.clone();
        }
        ServerProbeState::Untested
    }

    /// Refreshes `self.probe` when the draft URL changes to a different target server.
    pub fn invalidate_probe_if_url_changed(&mut self) {
        if let Some(probed) = self.probe.target_url()
            && !urls_match(&self.server_url, probed)
        {
            let key = norm_probe_url_key(&self.server_url);
            self.probe = self
                .server_probes
                .get(&key)
                .cloned()
                .unwrap_or(ServerProbeState::Untested);
        }
    }

    /// Returns true when the active server URL was verified and explicitly closed registration.
    pub fn is_registration_closed(&self) -> bool {
        matches!(
            &self.probe,
            ServerProbeState::Connected {
                server_url,
                registration_open: false,
                ..
            } if urls_match(&self.server_url, server_url)
        )
    }

    /// Returns the evaluated compatibility status for `server_url` when known.
    pub fn compatibility_for(&self, server_url: &str) -> Option<ServerCompatibilityStatus> {
        self.probe_for(server_url).compatibility().cloned()
    }

    /// Returns `true` when `server_url` responded with a blocking compatibility mismatch.
    pub fn is_server_incompatible(&self, server_url: &str) -> bool {
        self.compatibility_for(server_url)
            .is_some_and(|compat| compat.is_blocked())
    }

    /// Returns the compatibility status for the active probe target, if connected.
    pub fn active_server_compatibility(&self) -> Option<&ServerCompatibilityStatus> {
        self.probe.compatibility()
    }

    /// Records a successful server health check for any probed server URL.
    pub fn apply_health_ok(&mut self, server_url: String, info: ServerInfoResponse) {
        self.apply_health_ok_for_client_version(server_url, info, env!("CARGO_PKG_VERSION"));
    }

    /// Records a successful server health check evaluated against an explicit `client_version`.
    pub fn apply_health_ok_for_client_version(
        &mut self,
        server_url: String,
        info: ServerInfoResponse,
        client_version: &str,
    ) {
        let norm = norm_probe_url_key(&server_url);
        let server_id = info.server_id.as_deref().and_then(sanitize_server_id);
        let compatibility = ServerCompatibilityStatus::evaluate(&info, client_version);
        let state = ServerProbeState::Connected {
            server_url: norm.clone(),
            version: info.version,
            protocol_version: info.protocol_version,
            registration_open: info.registration_open,
            storage_engine: info.storage_engine,
            max_notebook_bytes: info.max_notebook_bytes,
            compatibility,
            server_id,
        };
        self.server_probes.insert(norm.clone(), state.clone());
        if urls_match(&self.server_url, &norm) {
            self.probe = state;
            self.profile_probe_pending = false;
            self.error_message = None;
        }
    }

    /// Records `/api/v1/health` metadata observed during auth/sync without clearing unrelated UI errors.
    pub fn record_observed_server_info(&mut self, server_url: String, info: ServerInfoResponse) {
        self.record_observed_server_info_for_client_version(
            server_url,
            info,
            env!("CARGO_PKG_VERSION"),
        );
    }

    /// Records `/api/v1/health` metadata evaluated against an explicit `client_version`.
    pub fn record_observed_server_info_for_client_version(
        &mut self,
        server_url: String,
        info: ServerInfoResponse,
        client_version: &str,
    ) {
        let norm = norm_probe_url_key(&server_url);
        let server_id = info.server_id.as_deref().and_then(sanitize_server_id);
        let compatibility = ServerCompatibilityStatus::evaluate(&info, client_version);
        let state = ServerProbeState::Connected {
            server_url: norm.clone(),
            version: info.version,
            protocol_version: info.protocol_version,
            registration_open: info.registration_open,
            storage_engine: info.storage_engine,
            max_notebook_bytes: info.max_notebook_bytes,
            compatibility,
            server_id,
        };
        self.server_probes.insert(norm.clone(), state.clone());
        if urls_match(&self.server_url, &norm) {
            self.probe = state;
        }
    }

    /// Records a failed server health check for any probed server URL.
    pub fn apply_health_err(&mut self, server_url: String, message: String) {
        let norm = norm_probe_url_key(&server_url);
        let state = ServerProbeState::Failed {
            server_url: norm.clone(),
            message,
        };
        self.server_probes.insert(norm.clone(), state.clone());
        if urls_match(&self.server_url, &norm) {
            self.probe = state;
            self.profile_probe_pending = false;
        }
    }

    /// Marks `server_url` offline immediately after a dropped server connection.
    pub(crate) fn mark_server_offline(&mut self, server_url: &str, message: &str) {
        let norm = norm_probe_url_key(server_url);
        let state = ServerProbeState::Failed {
            server_url: norm.clone(),
            message: message.to_string(),
        };
        self.server_probes.insert(norm.clone(), state.clone());
        if urls_match(&self.server_url, &norm) {
            self.probe = state;
            self.profile_probe_pending = false;
        }
    }

    /// Clears a stale offline probe failure once a real sync cycle succeeds.
    pub(crate) fn clear_offline_after_sync(&mut self, server_url: &str) {
        let norm = norm_probe_url_key(server_url);
        if matches!(
            self.server_probes.get(&norm),
            Some(ServerProbeState::Failed { .. })
        ) {
            self.server_probes.remove(&norm);
        }
        if urls_match(&self.server_url, &norm)
            && matches!(self.probe, ServerProbeState::Failed { .. })
        {
            self.probe = ServerProbeState::Untested;
        }
    }

    /// Clears any pending Forget Account confirmation prompt.
    pub(crate) fn clear_pending_forget_server(&mut self) {
        self.pending_forget_server_key = None;
    }

    /// Clears any pending local profile deletion confirmation draft and focus/clipboard flags.
    pub fn clear_pending_delete_profile(&mut self) {
        self.pending_delete_profile_id = None;
        self.delete_profile_confirm_input.clear();
        self.pending_delete_profile_scroll_pending = false;
        self.delete_profile_paste_blocked = false;
    }

    pub(crate) fn clear_quick_login_draft(&mut self) {
        self.quick_login_key = None;
        self.quick_login_password.clear();
        self.quick_login_show_password = false;
        self.quick_login_error = None;
        self.quick_login_focus_pending = false;
    }

    pub fn clear_reauth_draft(&mut self) {
        self.reauth_password.clear();
        self.reauth_show_password = false;
        self.reauth_error = None;
        self.reauth_pending = false;
    }

    pub(crate) fn clear_url_probe_debounce(&mut self) {
        self.url_probe_debounce_url = None;
        self.url_probe_debounce_deadline_s = None;
        self.url_probe_last_auto_url = None;
    }

    fn clear_convert_draft(&mut self) {
        self.convert_source_profile_id.clear();
        self.convert_source_nickname.clear();
        self.convert_source_notebook_count = 0;
        self.convert_email.clear();
        self.convert_password.clear();
        self.convert_confirm_password.clear();
        self.convert_show_password = false;
        self.convert_busy = false;
        self.convert_progress_stage.clear();
        self.convert_progress_completed = 0;
        self.convert_progress_total = 0;
        self.convert_error = None;
        self.convert_focus_pending = false;
    }

    pub fn clear_pending_unsynced_switch(&mut self) {
        self.pending_unsynced_switch = None;
    }

    pub fn clear_auth_form_credentials(&mut self) {
        self.email_or_username.clear();
        self.signup_username.clear();
        self.display_name.clear();
        self.password.clear();
        self.show_password = false;
        self.confirm_password.clear();
        self.show_confirm_password = false;
        self.error_message = None;
        self.status_message = None;
        self.clear_pending_unsynced_switch();
        self.exit_password_reset_flow();
    }

    /// Applies successful login/registration feedback to the draft state.
    pub fn apply_auth_ok(&mut self, server_url: &str, label: &str) {
        let norm = norm_probe_url_key(server_url);
        if !self.probe_for(&norm).is_connected() {
            let connected = ServerProbeState::Connected {
                server_url: norm.clone(),
                version: String::new(),
                protocol_version: PROTOCOL_VERSION,
                registration_open: true,
                storage_engine: String::new(),
                max_notebook_bytes: 0,
                compatibility: ServerCompatibilityStatus::Compatible {
                    server_version: String::new(),
                    server_protocol: PROTOCOL_VERSION,
                },
                server_id: None,
            };
            self.server_probes.insert(norm.clone(), connected.clone());
            if urls_match(&self.server_url, &norm) {
                self.probe = connected;
            }
        }
        self.auth_busy = false;
        self.email_or_username.clear();
        self.display_name.clear();
        self.password.clear();
        self.show_password = false;
        self.confirm_password.clear();
        self.show_confirm_password = false;
        self.signup_username.clear();
        self.clear_url_probe_debounce();
        self.password_reset = PasswordResetFlowState::default();
        self.clear_quick_login_draft();
        self.clear_reauth_draft();
        self.clear_convert_draft();
        self.clear_pending_delete_profile();
        self.clear_pending_forget_server();
        self.clear_pending_unsynced_switch();
        self.selector_other_server_open = false;
        self.server_switch_form_open = false;
        self.profile_save_busy = false;
        self.change_password_busy = false;
        self.current_password_draft.clear();
        self.new_password_draft.clear();
        self.confirm_new_password_draft.clear();
        self.error_message = None;
        self.server_url = norm;
        self.profile_section = ProfileSection::Accounts;
        self.status_message = Some(format!(
            "Signed in as {label}. Offline-First server sync active."
        ));
    }

    /// Applies successful local-to-server conversion feedback.
    pub fn apply_convert_local_ok(&mut self, server_url: &str, label: &str) {
        self.apply_auth_ok(server_url, label);
        self.status_message = Some(format!(
            "Local account synced to {label}! Offline-First copy retained on this device."
        ));
    }

    /// Updates real upload progress while converting a local account to a cloud account.
    pub fn apply_convert_local_progress(&mut self, stage: String, completed: usize, total: usize) {
        self.convert_progress_stage = stage;
        self.convert_progress_completed = completed;
        self.convert_progress_total = total;
    }

    /// Applies a conversion error without dismissing the conversion modal.
    pub fn apply_convert_local_err(&mut self, message: String) {
        self.convert_busy = false;
        self.convert_progress_stage.clear();
        self.convert_progress_completed = 0;
        self.convert_progress_total = 0;
        self.convert_error = Some(message);
    }

    /// Applies an authentication error message to the draft state.
    pub fn apply_auth_err(&mut self, message: String) {
        self.auth_busy = false;
        self.password_reset.busy = false;
        self.status_message = None;
        if self.reauth_pending {
            self.reauth_pending = false;
            self.reauth_error = Some(message.clone());
        }
        if self.quick_login_key.is_some() {
            self.quick_login_error = Some(message.clone());
        }
        self.error_message = Some(message);
    }

    /// Transitions into the forced recovery-code password reset flow.
    pub fn enter_password_reset_flow(
        &mut self,
        identifier: String,
        prefill_code: Option<String>,
        message: String,
    ) {
        self.auth_busy = false;
        self.password.clear();
        self.clear_quick_login_draft();
        self.clear_reauth_draft();
        self.error_message = None;
        self.status_message = None;
        self.add_account_mode = AddAccountMode::Server;
        self.server_switch_form_open = true;
        self.clear_pending_unsynced_switch();
        self.password_reset.active = true;
        self.password_reset.identifier = identifier;
        self.password_reset.code_preverified = prefill_code.is_some();
        self.password_reset.recovery_code = prefill_code.unwrap_or_default();
        self.password_reset.show_recovery_code = true;
        self.password_reset.new_password.clear();
        self.password_reset.confirm_password.clear();
        self.password_reset.busy = false;
        self.password_reset.banner_message = Some(message);
    }

    /// Exits the recovery-code password reset flow back to normal sign-in.
    pub fn exit_password_reset_flow(&mut self) {
        self.password_reset = PasswordResetFlowState::default();
        self.error_message = None;
    }

    /// Syncs editable identity fields from an active cloud session.
    pub fn sync_identity_from_session(
        &mut self,
        session: Option<&papercraft_sync::ActiveAccountSession>,
    ) {
        if let Some(sess) = session {
            self.edit_display_name = sess.user.display_name.clone();
            self.edit_username = sess.user.username.clone();
        } else {
            self.edit_display_name.clear();
            self.edit_username.clear();
        }
    }

    /// Applies successful profile update confirmation.
    pub fn apply_profile_updated(&mut self, username: &str, display_name: &str) {
        self.profile_save_busy = false;
        self.edit_username = username.to_string();
        self.edit_display_name = display_name.to_string();
        self.error_message = None;
        self.status_message = Some(format!("Profile updated (@{username})."));
    }

    /// Applies a profile update error message.
    pub fn apply_profile_update_err(&mut self, message: String) {
        self.profile_save_busy = false;
        self.status_message = None;
        self.error_message = Some(message);
    }

    /// Applies successful voluntary password change confirmation.
    pub fn apply_password_changed(&mut self) {
        self.change_password_busy = false;
        self.current_password_draft.clear();
        self.new_password_draft.clear();
        self.confirm_new_password_draft.clear();
        self.error_message = None;
        self.status_message = Some("Account password updated.".to_string());
    }

    /// Applies a password change error message.
    pub fn apply_password_change_err(&mut self, message: String) {
        self.change_password_busy = false;
        self.status_message = None;
        self.error_message = Some(message);
    }

    /// Applies a successful email change confirmation.
    pub fn apply_email_changed(&mut self, new_email: Option<&str>) {
        self.change_email_busy = false;
        self.change_email_open = false;
        self.new_email_draft.clear();
        self.change_email_password.clear();
        self.error_message = None;
        let label = new_email.unwrap_or("updated email");
        self.status_message = Some(format!("Account email updated to {label}."));
    }

    /// Applies an email change error message.
    pub fn apply_email_change_err(&mut self, message: String) {
        self.change_email_busy = false;
        self.status_message = None;
        self.error_message = Some(message);
    }

    /// Clears transient post-login sync banners once the initial sync settles.
    pub fn clear_transient_auth_status(&mut self) {
        if self.status_message.as_deref().is_some_and(|msg| {
            msg.starts_with("Signed in as ") || msg.starts_with("Local account synced to ")
        }) {
            self.status_message = None;
        }
    }

    /// Resets transient authentication/confirmation flags after exiting a server session.
    pub fn reset_after_sign_out(&mut self, server_url: &str) {
        let norm = norm_probe_url_key(server_url);
        self.server_url = norm.clone();
        self.probe = self.probe_for(&norm);
        self.auth_busy = false;
        self.clear_quick_login_draft();
        self.clear_reauth_draft();
        self.clear_convert_draft();
        self.clear_pending_delete_profile();
        self.clear_pending_forget_server();
        self.clear_pending_unsynced_switch();
        self.selector_other_server_open = false;
        self.server_switch_form_open = false;
        self.password_reset = PasswordResetFlowState::default();
        self.email_or_username.clear();
        self.display_name.clear();
        self.password.clear();
        self.show_password = false;
        self.confirm_password.clear();
        self.show_confirm_password = false;
        self.signup_username.clear();
        self.clear_url_probe_debounce();
        self.edit_display_name.clear();
        self.edit_username.clear();
        self.profile_save_busy = false;
        self.change_email_open = false;
        self.change_email_password.clear();
        self.new_email_draft.clear();
        self.change_password_busy = false;
        self.current_password_draft.clear();
        self.new_password_draft.clear();
        self.confirm_new_password_draft.clear();
        self.error_message = None;
        self.status_message = Some("Signed out. Choose an account to continue.".to_string());
    }
}

pub(crate) fn sync_draft_from_session(app: &mut PaperCraftApp) {
    app.view.account.server_url = if app.session.is_server_configured() {
        app.session.preferred_server_url().to_string()
    } else {
        String::new()
    };
    app.view.account.clear_url_probe_debounce();
    app.view
        .account
        .sync_identity_from_session(app.session.active_account_session());
    app.view.account.local_profile_rename_draft = app
        .session
        .active_local_profile()
        .map(|p| p.nickname.clone())
        .unwrap_or_default();
    app.view.account.error_message = None;
    app.view.account.status_message = None;
    app.view.account.select_local_error = None;
    app.view.account.selector_other_server_open = false;
    app.view.account.server_switch_form_open = false;
    app.view.account.clear_pending_unsynced_switch();
    app.view.account.clear_quick_login_draft();
    app.view.account.clear_reauth_draft();
    app.view.account.clear_pending_delete_profile();
    app.view.account.clear_pending_forget_server();
    app.view.account.profile_save_busy = false;
    app.view.account.change_email_open = false;
    app.view.account.change_email_password.clear();
    app.view.account.change_password_busy = false;
    app.view.account.current_password_draft.clear();
    app.view.account.new_password_draft.clear();
    app.view.account.confirm_new_password_draft.clear();
    app.view.account.invalidate_probe_if_url_changed();
}

/// Probes configured or previously remembered server URLs in the background.
pub(crate) fn probe_all_known_servers(app: &mut PaperCraftApp, ctx: &egui::Context) {
    let mut targets = BTreeSet::new();
    if app.session.is_server_configured() {
        let active_url = app.session.server_url();
        if !active_url.trim().is_empty() {
            targets.insert(norm_probe_url_key(active_url));
        }
        let pref_url = app.session.preferred_server_url();
        if !pref_url.trim().is_empty() {
            targets.insert(norm_probe_url_key(pref_url));
        }
        if !app.view.account.server_url.trim().is_empty() {
            targets.insert(norm_probe_url_key(&app.view.account.server_url));
        }
    }
    for entry in app.session.remembered_server_accounts() {
        targets.insert(norm_probe_url_key(&entry.server_url));
    }
    for raw_url in targets {
        match normalize_server_url(&raw_url) {
            Ok(norm) => {
                let checking = ServerProbeState::Checking {
                    server_url: norm.clone(),
                };
                app.view
                    .account
                    .server_probes
                    .insert(norm.clone(), checking.clone());
                if urls_match(&app.view.account.server_url, &norm) {
                    app.view.account.probe = checking;
                }
                if !crate::sync_worker::dispatch_command(
                    app,
                    Some(ctx),
                    SyncWorkerCommand::TestConnection {
                        server_url: norm.clone(),
                    },
                ) {
                    app.view
                        .account
                        .mark_server_offline(&norm, "Background network worker is unavailable.");
                }
            }
            Err(err) => {
                app.view
                    .account
                    .mark_server_offline(&raw_url, &err.to_string());
            }
        }
    }
}

fn submit_add_local_account(app: &mut PaperCraftApp, ctx: &egui::Context) -> bool {
    let nick = app.view.account.new_profile_name.trim().to_string();
    if nick.is_empty() {
        app.view.account.select_local_error =
            Some("Please enter a nickname for the local account.".to_string());
        return false;
    }
    let res = if !app.session.is_signed_in() {
        create_local_account_and_switch(app, ctx, &nick)
            .map(|()| format!("Switched to local account '{nick}'."))
    } else {
        crate::canvas::commit_pending_text(app);
        app.session
            .execute(
                "profile.create",
                &json!({ "nickname": nick, "switch_now": false }),
            )
            .map(|_| {
                app.flush_web_storage(true);
                format!("Created local account '{nick}'.")
            })
            .map_err(|e| e.to_string())
    };
    match res {
        Ok(status) => {
            app.view.account.new_profile_name.clear();
            app.view.account.select_local_error = None;
            app.view.account.error_message = None;
            app.view.account.status_message = Some(status);
            true
        }
        Err(err) => {
            app.view.account.select_local_error = Some(err);
            false
        }
    }
}

pub(crate) fn render_first_access_body(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    t: &Tokens,
) -> bool {
    let mut submitted = false;
    ui.spacing_mut().item_spacing.y = 0.0;

    if let Some(ref notice) = app.view.account.disconnect_notice {
        draw_status_banner(ui, BannerTone::Error, notice, t);
        ui.add_space(10.0);
    }

    draw_section_card(ui, t, |ui| {
        draw_field_label_row(
            ui,
            "Nickname",
            FieldHint::Muted("Used only to identify this local workspace"),
            t,
        );
        ui.add_space(6.0);
        let resp = draw_text_input(
            ui,
            InputFieldSpec {
                id_salt: "first_access_nickname_input",
                width: ui.available_width(),
                hint: "Enter nickname...",
                border_color: None,
                trailing: InputTrailing::None,
            },
            &mut app.view.account.select_local_new_name,
            t,
        );
        if std::mem::take(&mut app.view.account.select_local_focus_pending) {
            let focus_id = account_input_id(ui, "first_access_nickname_input");
            ui.memory_mut(|m| m.request_focus(focus_id));
        }
        if resp.changed {
            app.view.account.select_local_error = None;
        }
        if resp.enter_pressed {
            submitted = true;
        }
    });

    if let Some(ref err) = app.view.account.select_local_error {
        ui.add_space(8.0);
        draw_status_banner(ui, BannerTone::Error, err, t);
    }

    if submitted {
        return submit_first_access_nickname(app, ui.ctx());
    }
    false
}

pub(crate) fn render_first_access_footer(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    t: &Tokens,
) -> bool {
    let mut should_close = false;
    let valid = !app.view.account.select_local_new_name.trim().is_empty();
    if ui.available_width() < 310.0 {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if primary_action_button(ui, "Start Session", valid, t).clicked() {
                should_close = submit_first_access_nickname(app, ui.ctx());
            }
        });
    } else {
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new("Required to begin a local session")
                    .size(11.0)
                    .color(t.text_muted),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if primary_action_button(ui, "Start Session", valid, t).clicked() {
                    should_close = submit_first_access_nickname(app, ui.ctx());
                }
            });
        });
    }
    should_close
}

fn submit_first_access_nickname(app: &mut PaperCraftApp, ctx: &egui::Context) -> bool {
    let nick = app.view.account.select_local_new_name.trim().to_string();
    match create_local_account_and_switch(app, ctx, &nick) {
        Ok(()) => {
            app.view.account.select_local_new_name.clear();
            app.view.account.select_local_error = None;
            true
        }
        Err(err) => {
            app.view.account.select_local_error = Some(err);
            false
        }
    }
}

pub(crate) fn render_startup_picker_switch(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    t: &Tokens,
    show_settings_hint: bool,
) {
    if !app.session.is_sync_persistence_enabled() {
        return;
    }
    let mut skip = app.session.skip_account_picker_on_startup();
    let changed = crate::icons::toggle_switch_row(
        ui,
        ("startup_picker_switch", show_settings_hint),
        "Skip account picker on startup",
        "Automatically open your most recent account when PaperCraft launches.",
        &mut skip,
        t,
    )
    .changed();
    if changed {
        let _ = app
            .session
            .execute("profile.setStartupPicker", &json!({ "skip": skip }));
        app.flush_web_storage(true);
    }
    if !show_settings_hint {
        ui.add_space(4.0);
        ui.add(
            egui::Label::new(crate::theme::ui_caption(
                "Change anytime in Profile.",
                t.text_muted,
            ))
            .wrap(),
        );
    }
}

/// Returns `(icon, fg, soft_bg, border)` for local vs online/offline server infrastructure.
pub(crate) fn account_icon_and_colors(
    is_server: bool,
    server_online: bool,
    t: &Tokens,
) -> (Icon, Color32, Color32, Color32) {
    if !is_server {
        (
            Icon::Account,
            t.accent,
            t.accent_soft,
            t.accent.gamma_multiply(0.45),
        )
    } else if server_online {
        let (fg, fill, border) = sync_status_colors(SyncConnectionState::Synced, t.is_dark);
        (Icon::Server, fg, fill, border)
    } else {
        let (synced_fg, _, _) = sync_status_colors(SyncConnectionState::Synced, t.is_dark);
        let (muted_fg, fill, border) =
            sync_status_colors(SyncConnectionState::SignedOut, t.is_dark);
        let disabled_green =
            crate::motion::lerp_color(muted_fg, synced_fg, 0.22).gamma_multiply(0.68);
        (Icon::Server, disabled_green, fill, border)
    }
}

/// Returns `(Icon::Account, fg, soft_bg, border)` for account avatars and account rows.
pub(crate) fn account_avatar_icon_and_colors(
    is_server: bool,
    server_online: bool,
    t: &Tokens,
) -> (Icon, Color32, Color32, Color32) {
    let (_, fg, fill, border) = account_icon_and_colors(is_server, server_online, t);
    (Icon::Account, fg, fill, border)
}

pub(crate) fn is_server_url_online(app: &PaperCraftApp, server_url: &str) -> bool {
    !matches!(
        app.view.account.probe_for(server_url),
        ServerProbeState::Failed { .. }
    )
}

pub(crate) fn draw_account_type_badge(
    ui: &mut egui::Ui,
    connected_to_server: bool,
    server_online: bool,
    t: &Tokens,
) {
    let (icon, fg, fill, border) = account_icon_and_colors(connected_to_server, server_online, t);
    let label = if connected_to_server {
        "Server"
    } else {
        "Local"
    };
    draw_pill_badge(
        ui,
        PillStyle {
            fill,
            border,
            fg,
            icon: PillIcon::Vector(icon),
        },
        label,
    );
}

pub(crate) fn render_select_local_account_body(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    t: &Tokens,
) -> bool {
    if std::mem::take(&mut app.view.account.profile_probe_pending) {
        probe_all_known_servers(app, ui.ctx());
    }

    let mut should_close = false;
    ui.spacing_mut().item_spacing.y = 0.0;
    let subflow_id: u8 = u8::from(app.view.account.selector_other_server_open);

    crate::modal::apply_subflow_motion(
        app,
        ui,
        crate::modal::ActiveModal::SelectLocalAccount,
        subflow_id,
        isize::from(subflow_id),
        |app, ui| {
            if app.view.account.selector_other_server_open {
                let mut submit_on_enter = false;
                draw_section_card(ui, t, |ui| {
                    submit_on_enter = render_auth_card_contents(app, ui, t, true);
                });
                render_unsynced_switch_confirmation(app, ui, t);
                render_auth_banners(app, ui, t);
                if submit_on_enter {
                    handle_auth_submit_on_enter(app, ui.ctx());
                }
                return;
            }

            if let Some(ref notice) = app.view.account.disconnect_notice {
                draw_status_banner(ui, BannerTone::Error, notice, t);
                ui.add_space(10.0);
            }

            let profiles = app.session.saved_local_profiles().to_vec();
            let remembered = app.session.remembered_server_accounts().to_vec();
            let any_checking = app
                .view
                .account
                .server_probes
                .values()
                .any(|p| matches!(p, ServerProbeState::Checking { .. }));
            let viewing_cloud = app.session.is_viewing_cloud();
            let active_local_id = app
                .session
                .active_local_profile()
                .map(|p| p.local_profile_id.clone());
            let active_cloud_key = app
                .session
                .active_account_session()
                .map(|s| (norm_probe_url_key(&s.server_url), s.user.user_id.clone()));

            let mut split_state = (app, &mut should_close);
            draw_local_vs_server_split(
                ui,
                &mut split_state,
                640.0,
                20.0,
                t,
                |(app, should_close), ui| {
                    render_selector_local_column(
                        app,
                        ui,
                        &profiles,
                        remembered.is_empty(),
                        viewing_cloud,
                        active_local_id.as_deref(),
                        should_close,
                        t,
                    );
                },
                |(app, should_close), ui| {
                    render_selector_server_column(
                        app,
                        ui,
                        &remembered,
                        any_checking,
                        viewing_cloud,
                        active_cloud_key.as_ref(),
                        should_close,
                        t,
                    );
                },
            );
            let app = split_state.0;

            render_unsynced_switch_confirmation(app, ui, t);

            if app.session.is_sync_persistence_enabled() {
                ui.add_space(10.0);
                draw_section_card(ui, t, |ui| {
                    render_startup_picker_switch(app, ui, t, false);
                });
            }

            if let Some(ref err) = app.view.account.select_local_error {
                ui.add_space(8.0);
                draw_status_banner(ui, BannerTone::Error, err, t);
            } else if app.view.account.quick_login_error.is_none() {
                render_auth_banners(app, ui, t);
            }
        },
    );

    should_close
}

#[allow(clippy::too_many_arguments)]
fn render_selector_local_column(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    profiles: &[papercraft_sync::LocalProfile],
    no_server_accounts: bool,
    viewing_cloud: bool,
    active_local_id: Option<&str>,
    should_close: &mut bool,
    t: &Tokens,
) {
    draw_account_column_card(ui, AccountColumnTone::Local, t, |ui| {
        ui.horizontal(|ui| {
            draw_column_header_badge(ui, AccountColumnTone::Local, Icon::Account, t);
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new(format!("Local Accounts ({})", profiles.len()))
                    .size(13.0)
                    .strong()
                    .color(t.text),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                draw_account_type_badge(ui, false, false, t);
            });
        });
        ui.add_space(4.0);
        ui.add(
            egui::Label::new(
                egui::RichText::new("Stored on this device.")
                    .size(11.0)
                    .color(t.text_muted),
            )
            .wrap(),
        );
        ui.add_space(8.0);
        draw_hairline(ui, t);
        ui.add_space(8.0);

        if profiles.is_empty() {
            ui.add(
                egui::Label::new(
                    egui::RichText::new("No local accounts on this device yet.")
                        .size(11.5)
                        .color(t.text_muted),
                )
                .wrap(),
            );
            ui.add_space(8.0);
        } else {
            let mut open_id: Option<String> = None;
            for prof in profiles {
                let is_active =
                    !viewing_cloud && active_local_id == Some(prof.local_profile_id.as_str());
                if render_selector_local_account_row(app, ui, prof, is_active, t) {
                    if is_active {
                        *should_close = true;
                    } else {
                        open_id = Some(prof.local_profile_id.clone());
                    }
                }
                ui.add_space(6.0);
            }
            if let Some(pid) = open_id {
                if let Err(err) = switch_to_local_account_clean(app, ui.ctx(), &pid) {
                    app.view.account.select_local_error = Some(err);
                } else {
                    *should_close = true;
                }
            }
        }

        draw_hairline(ui, t);
        ui.add_space(8.0);
        if render_selector_create_local_inline(
            app,
            ui,
            profiles.is_empty() && no_server_accounts,
            t,
        ) {
            *should_close = true;
        }
    });
}

fn render_selector_local_account_row(
    app: &PaperCraftApp,
    ui: &mut egui::Ui,
    prof: &papercraft_sync::LocalProfile,
    is_active: bool,
    t: &Tokens,
) -> bool {
    let mut clicked = false;
    let nb_count = app
        .session
        .local_profile_notebook_count(&prof.local_profile_id);
    let count_label = format_notebook_count(nb_count);
    draw_account_block_frame(
        ui,
        ("select_local_prof", &prof.local_profile_id),
        is_active,
        false,
        t,
        |ui| {
            let (acct_icon, icon_fg, _, _) = account_icon_and_colors(false, false, t);
            ui.horizontal(|ui| {
                let (ir, _) = ui.allocate_exact_size(Vec2::splat(15.0), Sense::hover());
                paint_icon(ui.painter(), ir, acct_icon, icon_fg);
                draw_truncated_block_title(
                    ui,
                    &prof.nickname,
                    (ui.available_width() - 108.0).max(52.0),
                    t,
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let cta = if is_active { "Continue" } else { "Open" };
                    if primary_action_button(ui, cta, true, t).clicked() {
                        clicked = true;
                    }
                });
            });
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);
                if is_active {
                    draw_active_pill(ui, t);
                }
                draw_account_type_badge(ui, false, false, t);
                ui.label(
                    egui::RichText::new(count_label)
                        .size(11.0)
                        .color(t.text_muted),
                )
                .on_hover_text("Offline on this device");
            });
        },
    );
    clicked
}

fn render_selector_create_local_inline(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    is_first_launch: bool,
    t: &Tokens,
) -> bool {
    let mut should_close = false;
    let heading = if is_first_launch {
        "Start a Local Account"
    } else {
        "New Local Account"
    };
    let cta_label = if is_first_launch {
        "Start Local Session"
    } else {
        "Create & Open"
    };
    draw_field_label_row(ui, heading, FieldHint::Muted("Offline only"), t);
    ui.add_space(6.0);
    let btn_w = if is_first_launch {
        136.0_f32
    } else {
        112.0_f32
    };
    let avail_w = ui.available_width();
    let stack_create = avail_w < 300.0;
    let gap = 8.0_f32;
    let input_w = if stack_create {
        avail_w.max(110.0)
    } else {
        (avail_w - btn_w - gap).max(110.0)
    };
    let mut create_submitted = false;
    let mut trigger_create = false;
    if stack_create {
        let resp = draw_text_input(
            ui,
            InputFieldSpec {
                id_salt: "select_local_new_nickname_input",
                width: input_w,
                hint: "Local nickname...",
                border_color: None,
                trailing: InputTrailing::None,
            },
            &mut app.view.account.select_local_new_name,
            t,
        );
        if std::mem::take(&mut app.view.account.select_local_focus_pending) {
            let focus_id = account_input_id(ui, "select_local_new_nickname_input");
            ui.memory_mut(|m| m.request_focus(focus_id));
        }
        if resp.changed {
            app.view.account.select_local_error = None;
        }
        if resp.enter_pressed {
            create_submitted = true;
        }
        ui.add_space(6.0);
        let has_name = !app.view.account.select_local_new_name.trim().is_empty();
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if primary_action_button(ui, cta_label, has_name, t).clicked()
                || (create_submitted && has_name)
            {
                trigger_create = true;
            }
        });
    } else {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            let resp = draw_text_input(
                ui,
                InputFieldSpec {
                    id_salt: "select_local_new_nickname_input",
                    width: input_w,
                    hint: "Local nickname...",
                    border_color: None,
                    trailing: InputTrailing::None,
                },
                &mut app.view.account.select_local_new_name,
                t,
            );
            if std::mem::take(&mut app.view.account.select_local_focus_pending) {
                let focus_id = account_input_id(ui, "select_local_new_nickname_input");
                ui.memory_mut(|m| m.request_focus(focus_id));
            }
            if resp.changed {
                app.view.account.select_local_error = None;
            }
            if resp.enter_pressed {
                create_submitted = true;
            }
            let has_name = !app.view.account.select_local_new_name.trim().is_empty();
            if primary_action_button(ui, cta_label, has_name, t).clicked()
                || (create_submitted && has_name)
            {
                trigger_create = true;
            }
        });
    }
    if trigger_create {
        let nick = app.view.account.select_local_new_name.trim().to_string();
        match create_local_account_and_switch(app, ui.ctx(), &nick) {
            Ok(()) => {
                app.view.account.select_local_new_name.clear();
                app.view.account.select_local_error = None;
                should_close = true;
            }
            Err(err) => {
                app.view.account.select_local_error = Some(err);
            }
        }
    }
    should_close
}

#[allow(clippy::too_many_arguments)]
fn render_selector_server_column(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    remembered: &[RememberedServerAccount],
    any_checking: bool,
    viewing_cloud: bool,
    active_cloud_key: Option<&(String, String)>,
    should_close: &mut bool,
    t: &Tokens,
) {
    let default_url = app.session.preferred_server_url().to_string();
    let default_online = is_server_url_online(app, &default_url);
    let col_tone = if default_online {
        AccountColumnTone::Server
    } else {
        AccountColumnTone::ServerOffline
    };
    draw_account_column_card(ui, col_tone, t, |ui| {
        ui.horizontal(|ui| {
            draw_column_header_badge(ui, col_tone, Icon::Server, t);
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new(format!("Server Accounts ({})", remembered.len()))
                    .size(13.0)
                    .strong()
                    .color(t.text),
            );
            if !remembered.is_empty() || app.session.is_server_configured() {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let check_lbl = if any_checking { "..." } else { "Check" };
                    if fixed_secondary_button(ui, check_lbl, 56.0, !any_checking, t)
                        .on_hover_text("Check whether your configured sync servers are reachable")
                        .clicked()
                    {
                        probe_all_known_servers(app, ui.ctx());
                    }
                });
            }
        });
        ui.add_space(4.0);
        ui.add(
            egui::Label::new(
                egui::RichText::new("Synced via Paper Craft Sync.")
                    .size(11.0)
                    .color(t.text_muted),
            )
            .wrap(),
        );
        ui.add_space(8.0);
        draw_hairline(ui, t);
        ui.add_space(8.0);

        if remembered.is_empty() {
            ui.add(
                egui::Label::new(
                    egui::RichText::new("No server accounts saved on this device yet.")
                        .size(11.5)
                        .color(t.text_muted),
                )
                .wrap(),
            );
            ui.add_space(8.0);
        } else {
            for entry in remembered {
                let is_active = viewing_cloud
                    && active_cloud_key.is_some_and(|(au, aid)| {
                        aid == &entry.user_id && urls_match(&entry.server_url, au)
                    });
                if render_selector_server_account_block(app, ui, entry, is_active, t) {
                    *should_close = true;
                }
                ui.add_space(6.0);
            }
        }

        draw_hairline(ui, t);
        ui.add_space(8.0);
        let btn_w = ui.available_width();
        if fixed_secondary_button(ui, "Sign In / Register", btn_w, true, t)
            .on_hover_text("Sign in or create an account on your configured sync server")
            .clicked()
        {
            app.view.account.server_url = default_url.clone();
            app.view.account.invalidate_probe_if_url_changed();
            app.view.account.selector_other_server_open = true;
            app.view.account.tab = AuthTab::SignIn;
            app.view.account.clear_auth_form_credentials();
            app.view.account.clear_quick_login_draft();
            app.view.account.profile_probe_pending = true;
        }
    });
}

fn render_selector_server_account_block(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    entry: &RememberedServerAccount,
    is_active: bool,
    t: &Tokens,
) -> bool {
    let mut should_close = false;
    let norm_url = norm_probe_url_key(&entry.server_url);
    let probe = app.view.account.probe_for(&entry.server_url);
    let server_offline = matches!(probe, ServerProbeState::Failed { .. });
    let cached_notebooks = app
        .session
        .server_account_notebook_count(&entry.server_url, &entry.user_id);
    let is_cached = cached_notebooks > 0
        || app
            .session
            .has_cached_server_account(&entry.server_url, &entry.user_id);
    let pending = if is_active {
        app.session.cloud_pending_changes_count()
    } else {
        app.session
            .server_account_pending_changes_count(&entry.server_url, &entry.user_id)
    };
    let entry_key = (norm_url, entry.user_id.clone());
    let quick_open = !is_active && app.view.account.quick_login_key.as_ref() == Some(&entry_key);
    let primary = entry.primary_label();
    let subtitle_id = entry
        .login_email()
        .map(str::to_string)
        .unwrap_or_else(|| format!("@{}", entry.username));

    draw_account_block_frame(
        ui,
        ("selector_srv_block", &entry.server_url, &entry.user_id),
        is_active || quick_open,
        false,
        t,
        |ui| {
            let (acct_icon, icon_fg, _, _) =
                account_avatar_icon_and_colors(true, !server_offline, t);
            ui.horizontal(|ui| {
                let (ir, _) = ui.allocate_exact_size(Vec2::splat(15.0), Sense::hover());
                paint_icon(ui.painter(), ir, acct_icon, icon_fg);
                let e2ee_reserve = if entry.encryption_mode.is_end_to_end() {
                    20.0
                } else {
                    0.0
                };
                draw_truncated_block_title(
                    ui,
                    &primary,
                    (ui.available_width() - 108.0 - e2ee_reserve).max(48.0),
                    t,
                );
                if entry.encryption_mode.is_end_to_end() {
                    crate::e2ee_modal::draw_e2ee_non_recoverable_indicator(ui, 14.0, t);
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if is_active {
                        if primary_action_button(ui, "Continue", true, t).clicked() {
                            should_close = true;
                        }
                    } else {
                        let can_open_login = !app.view.account.auth_busy;
                        let tip = if server_offline {
                            "Last check failed — click Sign In to retry authenticating"
                        } else {
                            "Enter your password to verify your identity and switch"
                        };
                        if primary_action_button(ui, "Sign In", can_open_login, t)
                            .on_hover_text(tip)
                            .clicked()
                        {
                            if quick_open {
                                app.view.account.clear_quick_login_draft();
                            } else {
                                app.view.account.quick_login_key = Some(entry_key.clone());
                                app.view.account.quick_login_password.clear();
                                app.view.account.quick_login_error = None;
                                app.view.account.quick_login_focus_pending = true;
                                app.view.account.server_url = entry.server_url.clone();
                                app.view.account.clear_pending_unsynced_switch();
                            }
                        }
                    }
                });
            });

            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);
                draw_account_type_badge(ui, true, !server_offline, t);
                if is_active {
                    draw_active_pill(ui, t);
                } else {
                    draw_probe_status_pill(ui, &probe, t);
                }
            });

            let cache_note = if is_cached {
                format!(" · {}", format_notebook_count(cached_notebooks))
            } else {
                String::new()
            };
            let pending_note = if pending > 0 {
                format!(" · {pending} unsynced")
            } else {
                String::new()
            };
            ui.add(
                egui::Label::new(
                    egui::RichText::new(format!(
                        "{subtitle_id} · {}{cache_note}{pending_note}",
                        entry.server_url
                    ))
                    .size(11.0)
                    .color(t.text_muted),
                )
                .wrap(),
            );
            if !is_active && server_offline {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(
                            "Last check could not reach server — click Sign In to retry or Check above.",
                        )
                        .size(10.5)
                        .color(t.warning_fg),
                    )
                    .wrap(),
                );
            }

            let drawer_id = ui.make_persistent_id((
                "selector_quick_login_collapse",
                &entry.server_url,
                &entry.user_id,
            ));
            crate::motion::animated_collapse_with_duration(
                ui,
                drawer_id,
                quick_open,
                108.0,
                crate::motion::MICRO_DURATION_S,
                |ui| {
                    render_quick_login_drawer(app, ui, entry, is_cached, "selector_quick_pw", t);
                },
            );
        },
    );
    should_close
}

fn render_quick_login_drawer(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    entry: &RememberedServerAccount,
    is_cached: bool,
    pw_prefix: &str,
    t: &Tokens,
) {
    let entry_key = (norm_probe_url_key(&entry.server_url), entry.user_id.clone());
    let quick_open = app.view.account.quick_login_key.as_ref() == Some(&entry_key);

    ui.add_space(6.0);
    let hint_text = if is_cached {
        "Enter your password to verify and switch accounts."
    } else {
        "Enter your password to sign in."
    };
    ui.add(
        egui::Label::new(
            egui::RichText::new(hint_text)
                .size(11.0)
                .color(t.text_muted),
        )
        .wrap(),
    );
    ui.add_space(4.0);

    let busy = app.view.account.auth_busy;
    let mut submit_quick = false;
    let pw_id_salt = format!("{pw_prefix}_{}", entry.user_id);
    let pw_edit_id = account_input_id(ui, &pw_id_salt);
    if ui.is_enabled()
        && quick_open
        && std::mem::take(&mut app.view.account.quick_login_focus_pending)
    {
        ui.memory_mut(|m| m.request_focus(pw_edit_id));
    }

    let can_connect = !busy && !app.view.account.quick_login_password.is_empty();
    let cta = if busy {
        "Signing In..."
    } else if is_cached {
        "Verify"
    } else {
        "Sign In"
    };
    let avail_w = ui.available_width();
    let cancel_w = crate::modal::action_button_width(ui, "Cancel");
    if avail_w < 310.0 {
        let pw_resp = draw_password_input(
            ui,
            &pw_id_salt,
            avail_w,
            &mut app.view.account.quick_login_password,
            &mut app.view.account.quick_login_show_password,
            t,
        );
        if pw_resp.changed {
            app.view.account.quick_login_error = None;
        }
        if ui.is_enabled() && pw_resp.enter_pressed && !busy {
            submit_quick = true;
        }
        ui.add_space(5.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if primary_action_button(ui, cta, can_connect, t).clicked() && ui.is_enabled() {
                submit_quick = true;
            }
            if fixed_secondary_button(ui, "Cancel", cancel_w, !busy, t).clicked() && ui.is_enabled()
            {
                app.view.account.clear_quick_login_draft();
                app.view.account.clear_pending_unsynced_switch();
            }
        });
    } else {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let btn_w = crate::modal::action_button_width(ui, cta);
            let input_w = (avail_w - btn_w - cancel_w - 12.0).max(110.0);
            let pw_resp = draw_password_input(
                ui,
                &pw_id_salt,
                input_w,
                &mut app.view.account.quick_login_password,
                &mut app.view.account.quick_login_show_password,
                t,
            );
            if pw_resp.changed {
                app.view.account.quick_login_error = None;
            }
            if ui.is_enabled() && pw_resp.enter_pressed && !busy {
                submit_quick = true;
            }
            if primary_action_button(ui, cta, can_connect, t).clicked() && ui.is_enabled() {
                submit_quick = true;
            }
            if fixed_secondary_button(ui, "Cancel", cancel_w, !busy, t).clicked() && ui.is_enabled()
            {
                app.view.account.clear_quick_login_draft();
                app.view.account.clear_pending_unsynced_switch();
            }
        });
    }
    if let Some(ref err) = app.view.account.quick_login_error {
        ui.add_space(4.0);
        ui.label(egui::RichText::new(err).size(11.0).color(t.danger_fg));
    }
    if ui.is_enabled() && submit_quick && !busy {
        submit_quick_server_login(app, ui.ctx(), entry);
    }
}

pub(crate) fn render_select_local_account_footer(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    t: &Tokens,
) -> bool {
    let mut should_close = false;
    let dismissible = crate::modal::is_account_picker_dismissible(app);
    ui.horizontal(|ui| {
        if app.view.account.selector_other_server_open {
            let busy = app.view.account.auth_busy || app.view.account.password_reset.busy;
            if secondary_action_button(ui, "Back to Accounts", !busy, t).clicked() {
                app.view.account.selector_other_server_open = false;
                app.view.account.exit_password_reset_flow();
                app.view.account.clear_pending_unsynced_switch();
                app.view.account.error_message = None;
                app.view.account.status_message = None;
            }
            if dismissible {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if secondary_action_button(ui, "Cancel", !busy, t).clicked() {
                        should_close = true;
                    }
                });
            }
        } else {
            let hint = if dismissible {
                "Pick an account above, or cancel to stay on your current workspace."
            } else {
                "Pick a saved account, create a local one, or sign in to a server."
            };
            if ui.available_width() < 440.0 {
                ui.vertical(|ui| {
                    ui.add(
                        egui::Label::new(egui::RichText::new(hint).size(11.0).color(t.text_muted))
                            .wrap(),
                    );
                    if dismissible {
                        ui.add_space(6.0);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if secondary_action_button(ui, "Cancel", true, t).clicked() {
                                should_close = true;
                            }
                        });
                    }
                });
            } else {
                ui.label(egui::RichText::new(hint).size(11.0).color(t.text_muted));
                if dismissible {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if secondary_action_button(ui, "Cancel", true, t).clicked() {
                            should_close = true;
                        }
                    });
                }
            }
        }
    });
    should_close
}

fn banner_tone_for_error(message: &str) -> BannerTone {
    match crate::sync_worker::classify_browser_permission_error(message) {
        crate::sync_worker::BrowserPermissionStatus::None => BannerTone::Error,
        crate::sync_worker::BrowserPermissionStatus::Needed
        | crate::sync_worker::BrowserPermissionStatus::Blocked => BannerTone::Warning,
    }
}

fn failed_probe_input_style(message: &str, t: &Tokens) -> (Option<Color32>, InputTrailing) {
    match crate::sync_worker::classify_browser_permission_error(message) {
        crate::sync_worker::BrowserPermissionStatus::Blocked => (
            Some(t.warning_fg),
            InputTrailing::Icon(
                Icon::AlertCircle,
                t.warning_fg,
                "Browser permission blocked",
            ),
        ),
        crate::sync_worker::BrowserPermissionStatus::Needed => (
            Some(t.warning_fg),
            InputTrailing::Icon(
                Icon::AlertCircle,
                t.warning_fg,
                "Allow browser permission when prompted",
            ),
        ),
        crate::sync_worker::BrowserPermissionStatus::None => (
            Some(t.danger_border),
            InputTrailing::Icon(Icon::AlertCircle, t.danger_fg, "Server connection failed"),
        ),
    }
}

fn render_convert_progress_card(app: &PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    let stage = if app.view.account.convert_progress_stage.trim().is_empty() {
        "Creating server account and uploading local notebooks...".to_string()
    } else {
        app.view.account.convert_progress_stage.clone()
    };
    let total = app.view.account.convert_progress_total;
    let completed = app.view.account.convert_progress_completed.min(total);
    let fraction = if total > 0 {
        (completed as f32 / total as f32).clamp(0.05, 1.0)
    } else {
        0.15
    };
    egui::Frame::new()
        .fill(t.accent_soft)
        .stroke(Stroke::new(1.0, t.accent))
        .corner_radius(CornerRadius::same(7))
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(
                    egui::RichText::new(stage)
                        .size(11.5)
                        .strong()
                        .color(t.accent),
                );
            });
            ui.add_space(5.0);
            ui.add(
                egui::ProgressBar::new(fraction)
                    .desired_width(ui.available_width())
                    .desired_height(6.0)
                    .fill(t.accent)
                    .animate(true),
            );
        });
}

fn submit_convert_local_account(app: &mut PaperCraftApp, _ctx: &egui::Context) {
    let url = match ensure_server_configured_url(app) {
        Ok(norm) => norm,
        Err(err) => {
            app.view.account.convert_error = Some(err);
            return;
        }
    };
    if app.view.account.is_registration_closed() {
        app.view.account.convert_error = Some("Registration is closed on this server.".to_string());
        return;
    }
    let (email, _) = match normalize_email(&app.view.account.convert_email) {
        Ok(pair) => pair,
        Err(err) => {
            app.view.account.convert_error = Some(err.to_string());
            return;
        }
    };
    if let Err(err) = validate_password(&app.view.account.convert_password) {
        app.view.account.convert_error = Some(err.to_string());
        return;
    }
    if app.view.account.convert_confirm_password != app.view.account.convert_password {
        app.view.account.convert_error = Some("Passwords do not match.".to_string());
        return;
    }

    let source_profile_id = if app.view.account.convert_source_profile_id.trim().is_empty() {
        app.session
            .active_local_profile()
            .map(|p| p.local_profile_id.clone())
            .unwrap_or_default()
    } else {
        app.view.account.convert_source_profile_id.clone()
    };
    let (source_nickname, batch) = match app
        .session
        .prepare_local_account_conversion_batch(&source_profile_id)
    {
        Ok(res) => res,
        Err(err) => {
            app.view.account.convert_error = Some(err);
            return;
        }
    };

    let device_name = app.session.device_name().to_string();
    let password = zeroize::Zeroizing::new(app.view.account.convert_password.clone());
    app.view.account.server_url = url.clone();
    let _ = app.session.set_server_url_preference(&url);
    app.flush_web_storage(true);
    app.view.account.convert_error = None;
    let action = crate::e2ee_modal::PendingEncryptionChoiceAction::ConvertLocalAccount {
        server_url: url,
        source_profile_id,
        source_nickname,
        email,
        password,
        device_name,
        upload_batch: Box::new(batch),
    };
    crate::e2ee_modal::open_encryption_mode_choice_modal(app, action);
}

fn is_active_server_known_offline(app: &PaperCraftApp) -> bool {
    matches!(
        app.view.account.probe_for(&app.view.account.server_url),
        ServerProbeState::Failed { .. }
    )
}

pub(crate) fn handle_auth_submit_on_enter(app: &mut PaperCraftApp, ctx: &egui::Context) {
    if app.view.account.password_reset.active {
        if !app.view.account.password_reset.busy {
            submit_complete_password_reset(app, ctx);
        }
    } else if !app.view.account.auth_busy
        && !(app.view.account.tab == AuthTab::CreateAccount
            && app.view.account.is_registration_closed())
    {
        submit_auth_request(app, ctx);
    }
}

pub(crate) fn render_auth_card_contents(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    t: &Tokens,
    show_inline_submit: bool,
) -> bool {
    let auth_flow_key: u8 = if app.view.account.password_reset.active {
        2
    } else if app.view.account.tab == AuthTab::CreateAccount {
        1
    } else {
        0
    };
    let dt = ui.ctx().input(|i| i.stable_dt);
    if app
        .view
        .motion
        .auth_flow
        .advance(auth_flow_key, isize::from(auth_flow_key), dt)
    {
        ui.ctx().request_repaint();
    }
    let flow_opacity = app.view.motion.auth_flow.opacity();
    let flow_offset_x = app.view.motion.auth_flow.offset_x();

    if app.view.account.password_reset.active {
        return crate::motion::show_flow_content(ui, flow_opacity, flow_offset_x, |ui| {
            render_password_reset_flow_card(app, ui, t, show_inline_submit)
        });
    }

    let mut submit_on_enter = false;
    draw_auth_mode_tabs(app, ui, t);
    ui.add_space(9.0);

    let tab = app.view.account.tab;
    crate::motion::show_flow_content(ui, flow_opacity, flow_offset_x, |ui| {
        render_auth_tab_explanation(app, ui, t);
        ui.add_space(8.0);

        if !app.view.account.server_url.trim().is_empty() && is_active_server_known_offline(app) {
            draw_status_banner(
                ui,
                BannerTone::Warning,
                "Could not reach this sync server — check the URL or retry signing in.",
                t,
            );
            ui.add_space(8.0);
        } else if matches!(tab, AuthTab::CreateAccount) && app.view.account.is_registration_closed()
        {
            draw_status_banner(
                ui,
                BannerTone::Warning,
                "Registration is closed on this server. Switch to Sign In to use an existing account.",
                t,
            );
            ui.add_space(8.0);
        }

        if render_account_credentials_fields(app, ui, t) {
            submit_on_enter = true;
        }
    });

    if tab == AuthTab::SignIn {
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let label = "Have a recovery code from the server?";
            let galley = crate::theme::layout_button_label(ui.painter(), label, 12.0, t.accent);
            let (rect, link) =
                ui.allocate_exact_size(galley.size() + Vec2::new(2.0, 4.0), Sense::click());
            if ui.is_rect_visible(rect) {
                let hov_t =
                    crate::motion::hover_factor(ui.ctx(), link.id.with("hov"), link.hovered());
                let fg = crate::motion::lerp_color(t.accent, t.accent_hover, hov_t);
                let text_pos = egui::emath::GuiRounding::round_ui(egui::pos2(
                    rect.left() + 1.0,
                    rect.center().y - galley.size().y * 0.5,
                ));
                ui.painter()
                    .galley_with_override_text_color(text_pos, galley.clone(), fg);
                if hov_t > 0.02 {
                    ui.painter().hline(
                        text_pos.x..=(text_pos.x + galley.size().x),
                        text_pos.y + galley.size().y - 1.0,
                        Stroke::new(1.0, fg.gamma_multiply(hov_t)),
                    );
                }
            }
            let link = link.on_hover_cursor(egui::CursorIcon::PointingHand);
            if link.clicked() {
                let id = app.view.account.email_or_username.trim().to_string();
                app.view.account.enter_password_reset_flow(
                    id,
                    None,
                    "Enter the recovery code generated on the server and choose a new password."
                        .to_string(),
                );
            }
        });
    }

    draw_server_download_link_row(app, ui, t);

    if show_inline_submit {
        ui.add_space(10.0);
        let busy = app.view.account.auth_busy;
        let blocked_closed =
            tab == AuthTab::CreateAccount && app.view.account.is_registration_closed();
        let cta = match (tab, busy) {
            (AuthTab::SignIn, false) => "Sign In",
            (AuthTab::SignIn, true) => "Signing In...",
            (AuthTab::CreateAccount, false) => "Create Account",
            (AuthTab::CreateAccount, true) => "Creating...",
        };
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if primary_action_button(ui, cta, !busy && !blocked_closed, t).clicked() {
                    submit_auth_request(app, ui.ctx());
                }
            });
        });
    }

    submit_on_enter
}

fn render_password_reset_flow_card(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    t: &Tokens,
    show_inline_submit: bool,
) -> bool {
    let mut submit_on_enter = false;
    ui.horizontal(|ui| {
        let (ir, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
        paint_icon(ui.painter(), ir, Icon::Reset, t.accent_icon_fg());
        ui.label(
            egui::RichText::new("Complete Password Reset")
                .size(13.5)
                .strong()
                .color(t.text),
        );
    });
    ui.add_space(4.0);
    let banner = app
        .view
        .account
        .password_reset
        .banner_message
        .clone()
        .unwrap_or_else(|| {
            "Enter the temporary recovery code generated on your server and choose a new password."
                .to_string()
        });
    draw_status_banner(
        ui,
        if app.view.account.password_reset.code_preverified {
            BannerTone::Info
        } else {
            BannerTone::Warning
        },
        &banner,
        t,
    );

    ui.add_space(8.0);
    draw_field_label_row(ui, "Email", FieldHint::Muted("Account being recovered"), t);
    ui.add_space(4.0);
    if draw_modal_text_input(
        ui,
        "acct_reset_identifier",
        ui.available_width(),
        "you@example.com",
        Some(Icon::Inbox),
        None,
        InputTrailing::None,
        &mut app.view.account.password_reset.identifier,
        t,
    )
    .enter_pressed
    {
        submit_on_enter = true;
    }

    ui.add_space(9.0);
    let code_hint = if app.view.account.password_reset.code_preverified {
        FieldHint::Success("Recovery code verified")
    } else {
        FieldHint::Muted("Code generated on server")
    };
    draw_field_label_row(ui, "Temporary Recovery Code", code_hint, t);
    ui.add_space(4.0);
    if draw_modal_password_input(
        ui,
        "acct_reset_code",
        ui.available_width(),
        "Enter temporary recovery code",
        Some(Icon::ShieldKey),
        &mut app.view.account.password_reset.recovery_code,
        &mut app.view.account.password_reset.show_recovery_code,
        t,
    )
    .enter_pressed
    {
        submit_on_enter = true;
    }

    ui.add_space(9.0);
    let pw_chars = app.view.account.password_reset.new_password.chars().count();
    let pw_hint = if pw_chars == 0 {
        FieldHint::Muted("Minimum 8 characters")
    } else if pw_chars >= MIN_PASSWORD_LEN {
        FieldHint::Success("Ready (8+ characters)")
    } else {
        FieldHint::Warning(format!("{pw_chars}/{MIN_PASSWORD_LEN} characters"))
    };
    draw_field_label_row(ui, "New Password", pw_hint, t);
    ui.add_space(4.0);
    if draw_modal_password_input(
        ui,
        "acct_reset_new_pw",
        ui.available_width(),
        "Minimum 8 characters",
        Some(Icon::Lock),
        &mut app.view.account.password_reset.new_password,
        &mut app.view.account.password_reset.show_new_password,
        t,
    )
    .enter_pressed
    {
        submit_on_enter = true;
    }

    ui.add_space(9.0);
    let confirm_hint = if app.view.account.password_reset.confirm_password.is_empty() {
        FieldHint::Muted("Re-enter new password")
    } else if app.view.account.password_reset.new_password
        == app.view.account.password_reset.confirm_password
    {
        FieldHint::Success("Passwords match")
    } else {
        FieldHint::Warning("Passwords do not match".to_string())
    };
    draw_field_label_row(ui, "Confirm New Password", confirm_hint, t);
    ui.add_space(4.0);
    if draw_modal_password_input(
        ui,
        "acct_reset_confirm_pw",
        ui.available_width(),
        "Re-enter new password",
        Some(Icon::ShieldKey),
        &mut app.view.account.password_reset.confirm_password,
        &mut app.view.account.password_reset.show_new_password,
        t,
    )
    .enter_pressed
    {
        submit_on_enter = true;
    }

    if !app.view.account.server_url.trim().is_empty() && is_active_server_known_offline(app) {
        ui.add_space(6.0);
        draw_status_banner(
            ui,
            BannerTone::Warning,
            "Could not reach this sync server — check the URL or retry resetting your password.",
            t,
        );
    }

    if show_inline_submit {
        ui.add_space(10.0);
        let busy = app.view.account.password_reset.busy;
        let narrow = ui.available_width() < 310.0;
        let cta = if busy {
            "Updating..."
        } else if narrow {
            "Reset & Sign In"
        } else {
            "Set New Password & Sign In"
        };
        if narrow {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::splat(8.0);
                if secondary_action_button(ui, "Back to Sign In", !busy, t).clicked() {
                    app.view.account.exit_password_reset_flow();
                }
                if primary_action_button(ui, cta, !busy, t).clicked() {
                    submit_complete_password_reset(app, ui.ctx());
                }
            });
        } else {
            ui.horizontal(|ui| {
                if secondary_action_button(ui, "Back to Sign In", !busy, t).clicked() {
                    app.view.account.exit_password_reset_flow();
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if primary_action_button(ui, cta, !busy, t).clicked() {
                        submit_complete_password_reset(app, ui.ctx());
                    }
                });
            });
        }
    }

    submit_on_enter
}

fn render_auth_tab_explanation(app: &PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    let msg = match app.view.account.tab {
        AuthTab::SignIn => "Sign in with your account email and password.",
        AuthTab::CreateAccount => "Create an account on this server with a unique email.",
    };
    ui.add(egui::Label::new(egui::RichText::new(msg).size(11.0).color(t.text_muted)).wrap());
}

fn render_signup_username_column(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) -> bool {
    let uname_trimmed = app.view.account.signup_username.trim();
    let uname_hint = if uname_trimmed.is_empty() {
        FieldHint::Muted("Optional")
    } else {
        match normalize_username(uname_trimmed) {
            Ok(_) => FieldHint::Success("Valid @username"),
            Err(err) => FieldHint::Warning(err.to_string()),
        }
    };
    draw_field_label_row(ui, "Username", uname_hint, t);
    ui.add_space(4.0);
    draw_modal_text_input(
        ui,
        "acct_signup_username",
        ui.available_width(),
        "Username (auto if empty)",
        Some(Icon::Account),
        None,
        InputTrailing::None,
        &mut app.view.account.signup_username,
        t,
    )
    .enter_pressed
}

fn render_signup_display_name_column(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    t: &Tokens,
) -> bool {
    draw_field_label_row(ui, "Display Name", FieldHint::Muted("Optional"), t);
    ui.add_space(4.0);
    draw_modal_text_input(
        ui,
        "acct_display_name",
        ui.available_width(),
        "Shown across devices",
        None,
        None,
        InputTrailing::None,
        &mut app.view.account.display_name,
        t,
    )
    .enter_pressed
}

fn render_account_credentials_fields(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    t: &Tokens,
) -> bool {
    let mut submit_on_enter = false;
    let tab = app.view.account.tab;
    let is_create = matches!(tab, AuthTab::CreateAccount);

    draw_field_label_row(
        ui,
        "Server URL",
        FieldHint::Muted("Checked automatically"),
        t,
    );
    ui.add_space(4.0);
    if render_auto_verified_server_url_field(
        app,
        ui,
        "acct_auth_server_url",
        ui.available_width(),
        is_create,
        t,
    )
    .enter_pressed
    {
        submit_on_enter = true;
    }

    ui.add_space(9.0);
    let id_hint = if app.view.account.email_or_username.trim().is_empty() {
        if is_create {
            FieldHint::Muted("Unique account email")
        } else {
            FieldHint::Muted("Account email address")
        }
    } else if normalize_email(&app.view.account.email_or_username).is_ok() {
        FieldHint::Success("Valid email")
    } else {
        FieldHint::Warning("Enter a valid email address".to_string())
    };

    draw_field_label_row(ui, "Email address", id_hint, t);
    ui.add_space(4.0);

    let user_trailing = if normalize_email(&app.view.account.email_or_username).is_ok() {
        InputTrailing::GreenCheck("Valid email format")
    } else {
        InputTrailing::None
    };
    let resp = draw_modal_text_input(
        ui,
        "acct_email_or_username",
        ui.available_width(),
        "you@example.com",
        Some(Icon::Inbox),
        None,
        user_trailing,
        &mut app.view.account.email_or_username,
        t,
    );
    if resp.enter_pressed {
        submit_on_enter = true;
    }

    if is_create {
        ui.add_space(9.0);
        let avail_w = ui.available_width();
        if avail_w >= 360.0 {
            let col_gap = 10.0_f32;
            let col_w = ((avail_w - col_gap) * 0.5).max(120.0);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = col_gap;
                ui.allocate_ui_with_layout(
                    Vec2::new(col_w, 0.0),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.set_width(col_w);
                        if render_signup_username_column(app, ui, t) {
                            submit_on_enter = true;
                        }
                    },
                );
                ui.allocate_ui_with_layout(
                    Vec2::new(col_w, 0.0),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.set_width(col_w);
                        if render_signup_display_name_column(app, ui, t) {
                            submit_on_enter = true;
                        }
                    },
                );
            });
        } else {
            if render_signup_username_column(app, ui, t) {
                submit_on_enter = true;
            }
            ui.add_space(9.0);
            if render_signup_display_name_column(app, ui, t) {
                submit_on_enter = true;
            }
        }
    }

    ui.add_space(9.0);
    let pw_chars = app.view.account.password.chars().count();
    let pw_hint = if is_create && pw_chars > 0 {
        if pw_chars >= MIN_PASSWORD_LEN {
            FieldHint::Success("Ready (8+ characters)")
        } else {
            FieldHint::Warning(format!("{pw_chars}/{MIN_PASSWORD_LEN} characters"))
        }
    } else {
        FieldHint::Muted("Minimum 8 characters")
    };
    draw_field_label_row(ui, "Password", pw_hint, t);
    ui.add_space(4.0);
    let pw_resp = draw_modal_password_input(
        ui,
        "acct_password",
        ui.available_width(),
        "Enter your server password",
        Some(Icon::Lock),
        &mut app.view.account.password,
        &mut app.view.account.show_password,
        t,
    );
    if pw_resp.enter_pressed {
        submit_on_enter = true;
    }

    if is_create {
        ui.add_space(9.0);
        let confirm_hint = if app.view.account.confirm_password.is_empty() {
            FieldHint::Muted("Re-enter password")
        } else if app.view.account.confirm_password == app.view.account.password {
            FieldHint::Success("Passwords match")
        } else {
            FieldHint::Warning("Passwords do not match".to_string())
        };
        draw_field_label_row(ui, "Confirm Password", confirm_hint, t);
        ui.add_space(4.0);
        let confirm_resp = draw_modal_password_input(
            ui,
            "acct_confirm_password",
            ui.available_width(),
            "Re-enter your server password",
            Some(Icon::ShieldKey),
            &mut app.view.account.confirm_password,
            &mut app.view.account.show_confirm_password,
            t,
        );
        if confirm_resp.enter_pressed {
            submit_on_enter = true;
        }
    }

    submit_on_enter
}

pub(crate) fn probe_conflicts_with_account_server_id(
    acct: &ActiveAccountSession,
    probe: &ServerProbeState,
) -> bool {
    let Some(acct_sid) = acct.server_id.as_deref().and_then(sanitize_server_id) else {
        return false;
    };
    let Some(probe_sid) = probe.server_id().and_then(sanitize_server_id) else {
        return false;
    };
    acct_sid != probe_sid
}

fn apply_signed_in_server_url(app: &mut PaperCraftApp, ctx: &egui::Context) {
    if app.is_blocking_transfer_active() {
        app.view.account.status_message = None;
        app.view.account.error_message =
            Some("Wait until the current file transfer finishes.".to_string());
        return;
    }
    let raw_url = app.view.account.server_url.trim().to_string();
    let probe = app.view.account.probe_for(&raw_url);
    if let Some(acct) = app.session.active_account_session()
        && probe_conflicts_with_account_server_id(acct, &probe)
    {
        app.view.account.status_message = None;
        app.view.account.error_message = Some(
            "This URL belongs to a different Paper Craft Sync server. Sign out or add another account to switch servers."
                .to_string(),
        );
        return;
    }
    let observed_server_id = probe.server_id().map(str::to_string);
    let params = match observed_server_id {
        Some(sid) => json!({ "url": raw_url, "observed_server_id": sid }),
        None => json!({ "url": raw_url }),
    };
    match app.session.execute("sync.setServerUrl", &params) {
        Ok(val) => {
            let norm = val
                .get("serverUrl")
                .and_then(serde_json::Value::as_str)
                .map(str::to_string)
                .unwrap_or(raw_url);
            let rebound = val
                .get("reboundActiveAccount")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false);
            app.view.account.server_url = norm.clone();
            app.view
                .account
                .sync_identity_from_session(app.session.active_account_session());
            app.view.account.invalidate_probe_if_url_changed();
            app.view.account.error_message = None;
            app.view.account.disconnect_notice = None;
            app.view.account.clear_pending_forget_server();
            if rebound {
                crate::sync_worker::finish_active_server_url_rebind(app, ctx, &norm);
                app.view.account.status_message =
                    Some(format!("Account server updated to {norm}."));
            } else {
                app.view.account.status_message = Some(format!("Sync server saved ({norm})."));
                app.flush_web_storage(true);
            }
        }
        Err(err) => {
            app.view.account.status_message = None;
            app.view.account.error_message = Some(err.to_string());
        }
    }
}

fn draw_inline_text_link(ui: &mut egui::Ui, label: &str, tooltip: &str, t: &Tokens) -> bool {
    let link_resp = ui
        .add(egui::Label::new(crate::theme::ui_label(label, 11.5, t.accent)).sense(Sense::click()))
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tooltip);
    let link_hov =
        crate::motion::hover_factor(ui.ctx(), link_resp.id.with("hov"), link_resp.hovered());
    if link_hov > 0.01 {
        ui.painter().hline(
            link_resp.rect.x_range(),
            link_resp.rect.bottom() - 1.0,
            Stroke::new(1.0, t.accent.gamma_multiply(link_hov)),
        );
    }
    link_resp.clicked()
}

fn draw_server_download_link_row(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    let mut open_site = false;
    let mut open_github = false;
    ui.add_space(8.0);
    let w = ui.available_width();
    let (sep_rect, _) = ui.allocate_exact_size(Vec2::new(w, 1.0), Sense::hover());
    ui.painter().hline(
        sep_rect.x_range(),
        sep_rect.center().y,
        Stroke::new(1.0, t.hairline()),
    );
    ui.add_space(7.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(5.0, 3.0);
        let (ir, _) = ui.allocate_exact_size(Vec2::splat(13.0), Sense::hover());
        paint_icon(ui.painter(), ir, Icon::Link, t.icon_fg_muted);
        ui.label(crate::theme::ui_label(
            "Need the server?",
            11.5,
            t.text_muted,
        ));
        if draw_inline_text_link(
            ui,
            "papercraft.ink",
            "Open papercraft.ink to download Paper Craft Sync for Windows, macOS, or Linux",
            t,
        ) {
            open_site = true;
        }
        ui.label(crate::theme::ui_label("·", 11.5, t.text_muted));
        if draw_inline_text_link(
            ui,
            "GitHub",
            "Open GitHub to view source or download Paper Craft Sync",
            t,
        ) {
            open_github = true;
        }
    });
    if open_site {
        let _ = crate::open_external_url(app, ui.ctx(), crate::WEBSITE_URL);
    }
    if open_github {
        let _ = crate::open_external_url(app, ui.ctx(), crate::GITHUB_REPO_URL);
    }
}

fn draw_probe_status_pill(ui: &mut egui::Ui, probe: &ServerProbeState, t: &Tokens) {
    draw_probe_status_pill_with_config(ui, probe, true, t);
}

fn draw_probe_status_pill_with_config(
    ui: &mut egui::Ui,
    probe: &ServerProbeState,
    configured: bool,
    t: &Tokens,
) {
    match probe {
        ServerProbeState::Untested => {
            draw_pill_badge(
                ui,
                PillStyle {
                    fill: t.toolbar_bg,
                    border: t.surface_rim(),
                    fg: t.text_muted,
                    icon: PillIcon::None,
                },
                if configured {
                    "Not tested"
                } else {
                    "Not configured"
                },
            );
        }
        ServerProbeState::Checking { .. } => {
            draw_pill_badge(
                ui,
                PillStyle {
                    fill: t.accent_soft,
                    border: t.accent,
                    fg: t.accent,
                    icon: PillIcon::Vector(Icon::Sync),
                },
                "Checking...",
            );
        }
        ServerProbeState::Connected { compatibility, .. } => {
            if compatibility.is_blocked() {
                draw_pill_badge(
                    ui,
                    PillStyle {
                        fill: t.danger_bg,
                        border: t.danger_border,
                        fg: t.danger_fg,
                        icon: PillIcon::Vector(Icon::AlertCircle),
                    },
                    "Incompatible",
                );
            } else if compatibility.is_warning() {
                draw_pill_badge(
                    ui,
                    PillStyle {
                        fill: t.toolbar_bg,
                        border: t.surface_rim(),
                        fg: t.warning_fg,
                        icon: PillIcon::Vector(Icon::AlertCircle),
                    },
                    "Update Server",
                );
            } else {
                draw_pill_badge(
                    ui,
                    PillStyle {
                        fill: t.success_bg,
                        border: t.success_border,
                        fg: t.success_fg,
                        icon: PillIcon::GreenCheck(t),
                    },
                    "Connected",
                );
            }
        }
        ServerProbeState::Failed { message, .. } => {
            let (label, fill, border, fg) =
                match crate::sync_worker::classify_browser_permission_error(message) {
                    crate::sync_worker::BrowserPermissionStatus::Blocked => {
                        ("Blocked", t.toolbar_bg, t.surface_rim(), t.warning_fg)
                    }
                    crate::sync_worker::BrowserPermissionStatus::Needed => {
                        ("Allow Access", t.toolbar_bg, t.surface_rim(), t.warning_fg)
                    }
                    crate::sync_worker::BrowserPermissionStatus::None => {
                        ("Unreachable", t.danger_bg, t.danger_border, t.danger_fg)
                    }
                };
            draw_pill_badge(
                ui,
                PillStyle {
                    fill,
                    border,
                    fg,
                    icon: PillIcon::Vector(Icon::AlertCircle),
                },
                label,
            );
        }
    }
}

fn render_account_email_row(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    summary: &SyncStatusSummary,
    t: &Tokens,
) {
    let email_text = match summary.email.as_deref() {
        Some(email) if !email.trim().is_empty() => format!("Email: {email}"),
        _ => "No email set".to_string(),
    };
    let toggle_lbl = if app.view.account.change_email_open {
        "Close"
    } else if summary.email.is_some() {
        "Change Email"
    } else {
        "Add Email"
    };
    if ui.available_width() < 340.0 {
        ui.add(
            egui::Label::new(
                egui::RichText::new(email_text)
                    .size(11.0)
                    .color(t.text_muted),
            )
            .wrap(),
        );
        ui.add_space(6.0);
        if fixed_secondary_button(ui, toggle_lbl, 96.0, true, t).clicked() {
            app.view.account.change_email_open = !app.view.account.change_email_open;
            app.view.account.error_message = None;
        }
    } else {
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(email_text)
                    .size(11.0)
                    .color(t.text_muted),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if fixed_secondary_button(ui, toggle_lbl, 96.0, true, t).clicked() {
                    app.view.account.change_email_open = !app.view.account.change_email_open;
                    app.view.account.error_message = None;
                }
            });
        });
    }

    crate::motion::animated_collapse_with_duration(
        ui,
        ui.make_persistent_id("acct_change_email_drawer"),
        app.view.account.change_email_open,
        184.0,
        crate::motion::MICRO_DURATION_S,
        |ui| {
            ui.add_space(8.0);
            draw_field_label_row(ui, "New Email", FieldHint::Muted("Must be unique"), t);
            ui.add_space(4.0);
            let mut submit_email = false;
            let email_resp = draw_modal_text_input(
                ui,
                "acct_change_email_new",
                ui.available_width(),
                "you@example.com",
                Some(Icon::Inbox),
                None,
                InputTrailing::None,
                &mut app.view.account.new_email_draft,
                t,
            );
            if email_resp.enter_pressed {
                submit_email = true;
            }

            ui.add_space(8.0);
            draw_field_label_row(
                ui,
                "Current Password",
                FieldHint::Muted("Verify identity"),
                t,
            );
            ui.add_space(4.0);
            let pw_resp = draw_password_input(
                ui,
                "acct_change_email_pw",
                ui.available_width(),
                &mut app.view.account.change_email_password,
                &mut app.view.account.show_change_email_password,
                t,
            );
            if pw_resp.enter_pressed {
                submit_email = true;
            }

            ui.add_space(7.0);
            let busy = app.view.account.change_email_busy;
            ui.horizontal(|ui| {
                let save_lbl = if busy { "Saving..." } else { "Save Email" };
                let save_email_id = ui.make_persistent_id("acct_save_email_btn");
                let clicked = fixed_secondary_button_rejectable(
                    ui,
                    save_lbl,
                    96.0,
                    !busy,
                    true,
                    Some(save_email_id),
                    t,
                )
                .clicked();
                if clicked || (ui.is_enabled() && submit_email) {
                    if busy {
                        crate::motion::trigger_reject_shake(ui.ctx(), save_email_id);
                    } else {
                        submit_change_email(app, ui.ctx());
                        if app.view.account.change_email_busy {
                            crate::motion::clear_reject_shake(ui.ctx(), save_email_id);
                        } else {
                            crate::motion::trigger_reject_shake(ui.ctx(), save_email_id);
                        }
                    }
                }
            });
        },
    );
}

pub(crate) fn format_notebook_count(count: usize) -> String {
    if count == 1 {
        "1 notebook".to_string()
    } else {
        format!("{count} notebooks")
    }
}

pub(crate) fn draw_active_pill(ui: &mut egui::Ui, t: &Tokens) {
    draw_pill_badge(
        ui,
        PillStyle {
            fill: t.success_bg,
            border: t.success_border,
            fg: t.success_fg,
            icon: PillIcon::GreenCheck(t),
        },
        "Active",
    );
}

fn draw_truncated_block_title(
    ui: &mut egui::Ui,
    title: &str,
    max_w: f32,
    t: &Tokens,
) -> egui::Response {
    ui.scope(|ui| {
        ui.set_max_width(max_w.max(48.0));
        ui.add(
            egui::Label::new(egui::RichText::new(title).size(13.0).strong().color(t.text))
                .truncate()
                .sense(Sense::hover()),
        )
    })
    .inner
}

fn ensure_light_card_contrast(candidate: Color32, fallback: Color32, t: &Tokens) -> Color32 {
    let has_contrast = |bg: Color32| {
        crate::theme::wcag_contrast(t.text, bg) >= 7.0
            && crate::theme::wcag_contrast(t.text_muted, bg) >= 4.5
            && crate::theme::wcag_contrast(t.accent, bg) >= 4.5
    };
    if has_contrast(candidate) {
        return candidate;
    }
    for pct in [0.66, 0.33] {
        let step = crate::motion::lerp_color(fallback, candidate, pct);
        if has_contrast(step) {
            return step;
        }
    }
    fallback
}

/// Returns `(fill, border)` for account cards using a subtle, slightly darker
/// translucent-looking tint of the active theme's primary color.
pub(crate) fn account_card_surface(active: bool, t: &Tokens) -> (Color32, Color32) {
    let fill = if t.is_dark {
        if active {
            crate::motion::lerp_color(t.panel_bg, t.accent_soft, 0.85)
        } else {
            crate::motion::lerp_color(t.panel_bg, t.accent_soft, 0.42)
        }
    } else if active {
        let candidate = crate::motion::lerp_color(t.accent_soft, t.accent, 0.06);
        ensure_light_card_contrast(candidate, t.accent_soft, t)
    } else {
        let active_candidate = crate::motion::lerp_color(t.accent_soft, t.accent, 0.06);
        let active_fill = ensure_light_card_contrast(active_candidate, t.accent_soft, t);
        let soft_base = crate::motion::lerp_color(t.panel_bg, t.accent_soft, 0.88);
        let candidate = crate::motion::lerp_color(soft_base, t.accent, 0.03);
        let resolved = ensure_light_card_contrast(candidate, soft_base, t);
        if resolved == active_fill {
            soft_base
        } else {
            resolved
        }
    };
    let border = if active {
        t.accent.gamma_multiply(if t.is_dark { 0.55 } else { 0.65 })
    } else {
        t.accent.gamma_multiply(if t.is_dark { 0.28 } else { 0.32 })
    };
    (fill, border)
}

fn draw_account_block_frame(
    ui: &mut egui::Ui,
    id_salt: impl egui::AsIdSalt,
    active: bool,
    danger: bool,
    t: &Tokens,
    body: impl FnOnce(&mut egui::Ui),
) {
    let block_id = ui.make_persistent_id(id_salt);
    let (active_fill, _) = account_card_surface(true, t);
    let (inactive_fill, inactive_border) = account_card_surface(false, t);
    let base_fill = if danger {
        t.danger_bg
    } else if active {
        active_fill
    } else {
        inactive_fill
    };
    let hover_fill = if danger { t.danger_bg } else { active_fill };
    let base_stroke = if danger {
        t.danger_border
    } else if active {
        t.accent
    } else {
        inactive_border
    };
    let hover_stroke = if danger { t.danger_border } else { t.accent };

    let prev_hovered = ui.ctx().data(|d| {
        d.get_temp::<bool>(block_id.with("hovered"))
            .unwrap_or(false)
    });
    let hover_t = crate::motion::hover_factor(ui.ctx(), block_id.with("hov"), prev_hovered);
    let fill = crate::motion::lerp_color(base_fill, hover_fill, hover_t * 0.65);
    let stroke_color = crate::motion::lerp_color(base_stroke, hover_stroke, hover_t * 0.45);

    let resp = egui::Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0, stroke_color))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 4.0;
            body(ui);
        });
    let now_hovered = ui.rect_contains_pointer(resp.response.rect);
    if now_hovered != prev_hovered {
        ui.ctx()
            .data_mut(|d| d.insert_temp(block_id.with("hovered"), now_hovered));
        ui.ctx().request_repaint();
    }
}

fn draw_recessed_account_row_frame(
    ui: &mut egui::Ui,
    id_salt: impl egui::AsIdSalt,
    active: bool,
    danger: bool,
    t: &Tokens,
    body: impl FnOnce(&mut egui::Ui),
) {
    let block_id = ui.make_persistent_id(id_salt);
    let base_fill = if danger {
        t.danger_bg
    } else if active {
        t.accent_soft
    } else {
        t.panel_bg
    };
    let hover_fill = if danger { t.danger_bg } else { t.accent_soft };
    let base_stroke = if danger {
        t.danger_border
    } else if active {
        t.accent
    } else {
        t.hairline()
    };
    let hover_stroke = if danger { t.danger_border } else { t.accent };

    let prev_hovered = ui.ctx().data(|d| {
        d.get_temp::<bool>(block_id.with("hovered"))
            .unwrap_or(false)
    });
    let hover_t = crate::motion::hover_factor(ui.ctx(), block_id.with("hov"), prev_hovered);
    let fill = crate::motion::lerp_color(base_fill, hover_fill, hover_t * 0.45);
    let stroke_color = crate::motion::lerp_color(base_stroke, hover_stroke, hover_t * 0.45);

    let resp = crate::squircle::SquircleFrame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0, stroke_color))
        .corner_radius(10)
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 4.0;
            body(ui);
        });
    let now_hovered = ui.rect_contains_pointer(resp.response.rect);
    if now_hovered != prev_hovered {
        ui.ctx()
            .data_mut(|d| d.insert_temp(block_id.with("hovered"), now_hovered));
        ui.ctx().request_repaint();
    }
}

/// Builds the exact manual confirmation phrase (`I agree <local_profile>`) for local deletion.
pub(crate) fn local_profile_delete_confirmation_phrase(local_nickname: &str) -> String {
    format!("I agree {}", local_nickname.trim())
}

fn normalize_confirmation_words(raw: &str) -> String {
    raw.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn confirmation_phrase_matches(input: &str, expected: &str) -> bool {
    normalize_confirmation_words(input).to_lowercase()
        == normalize_confirmation_words(expected).to_lowercase()
}

struct ManualAgreeInputOutcome {
    edit_id: egui::Id,
    matched: bool,
    enter_pressed: bool,
}

fn draw_manual_agree_confirmation_input(
    ui: &mut egui::Ui,
    id_salt: &str,
    expected: &str,
    input: &mut String,
    paste_blocked: &mut bool,
    t: &Tokens,
) -> ManualAgreeInputOutcome {
    ui.label(
        egui::RichText::new("Type this confirmation manually:")
            .size(10.5)
            .color(t.text_muted),
    );
    ui.add_space(3.0);
    egui::Frame::new()
        .fill(t.toolbar_bg)
        .corner_radius(CornerRadius::same(5))
        .inner_margin(Margin::symmetric(8, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add(
                egui::Label::new(
                    egui::RichText::new(expected)
                        .size(11.5)
                        .strong()
                        .monospace()
                        .color(t.text),
                )
                .selectable(false)
                .wrap(),
            );
        });
    ui.add_space(6.0);
    let matched = confirmation_phrase_matches(input, expected);
    let hint = if *paste_blocked && !matched {
        FieldHint::Warning("Copy/paste is disabled — type it manually".to_string())
    } else if input.trim().is_empty() {
        FieldHint::Muted("Type manually (no copy/paste)")
    } else if matched {
        FieldHint::Success("Confirmation matched")
    } else {
        FieldHint::Warning(format!("Must match: {expected}"))
    };
    draw_field_label_row(ui, "Manual Confirmation", hint, t);
    ui.add_space(3.0);
    let input_resp = draw_manual_confirm_input(
        ui,
        InputFieldSpec {
            id_salt,
            width: ui.available_width(),
            hint: "Type confirmation phrase...",
            border_color: Some(if matched {
                t.success_border
            } else {
                t.danger_border
            }),
            trailing: if matched {
                InputTrailing::GreenCheck("Confirmation matches")
            } else {
                InputTrailing::None
            },
        },
        input,
        t,
    );
    if input_resp.paste_blocked {
        *paste_blocked = true;
        ui.ctx().request_repaint();
    } else if input_resp.outcome.changed {
        *paste_blocked = false;
    }
    ManualAgreeInputOutcome {
        edit_id: input_resp.edit_id,
        matched,
        enter_pressed: input_resp.outcome.enter_pressed,
    }
}

pub(crate) fn render_accounts_switcher_section(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    summary: &SyncStatusSummary,
    t: &Tokens,
) {
    let all_locals = app.session.saved_local_profiles().to_vec();
    let viewing_cloud = app.session.is_viewing_cloud();
    let active_local_id = app
        .session
        .active_local_profile()
        .map(|p| p.local_profile_id.clone())
        .unwrap_or_default();
    let can_delete_local = viewing_cloud || all_locals.len() > 1;
    let visible_locals: Vec<_> = all_locals
        .iter()
        .filter(|p| viewing_cloud || p.local_profile_id != active_local_id)
        .cloned()
        .collect();
    if let Some(ref pending_del) = app.view.account.pending_delete_profile_id
        && (!can_delete_local
            || !visible_locals
                .iter()
                .any(|p| p.local_profile_id == *pending_del))
    {
        app.view.account.clear_pending_delete_profile();
    }

    let active_sess = app.session.active_account_session();
    let shortcuts: Vec<RememberedServerAccount> = app
        .session
        .remembered_server_accounts()
        .iter()
        .filter(|entry| {
            active_sess.is_none_or(|s| {
                !(s.user.user_id == entry.user_id && urls_match(&entry.server_url, &s.server_url))
            })
        })
        .cloned()
        .collect();
    let any_server_online = shortcuts
        .iter()
        .any(|entry| is_server_url_online(app, &entry.server_url));
    let (_, server_icon_fg, _, _) = account_icon_and_colors(true, any_server_online, t);

    crate::inspector::card_frame(t).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 0.0;

        ui.horizontal(|ui| {
            let (ir, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
            paint_icon(ui.painter(), ir, Icon::Account, t.accent_icon_fg());
            ui.add(
                egui::Label::new(crate::theme::ui_heading("Other Accounts", 15.5, t.text))
                    .truncate(),
            );
        });
        ui.add(
            egui::Label::new(crate::theme::ui_subtitle(
                "Switch between saved accounts on this device.",
                t.text_muted,
            ))
            .wrap(),
        );
        ui.add_space(8.0);

        if visible_locals.is_empty() && shortcuts.is_empty() {
            ui.add(
                egui::Label::new(crate::theme::ui_caption(
                    "No other accounts saved on this device.",
                    t.text_muted,
                ))
                .wrap(),
            );
        } else {
            if !visible_locals.is_empty() {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 5.0;
                    let (ir, _) = ui.allocate_exact_size(Vec2::splat(13.0), Sense::hover());
                    paint_icon(ui.painter(), ir, Icon::Account, t.accent);
                    ui.label(crate::theme::ui_label(
                        format!("Local ({})", visible_locals.len()),
                        12.0,
                        t.text_muted,
                    ));
                });
                ui.add_space(5.0);
                for (idx, profile) in visible_locals.iter().enumerate() {
                    if idx > 0 {
                        ui.add_space(6.0);
                    }
                    render_local_profile_block_styled(
                        app,
                        ui,
                        profile,
                        false,
                        can_delete_local,
                        true,
                        t,
                    );
                }
            }

            if !shortcuts.is_empty() {
                if !visible_locals.is_empty() {
                    ui.add_space(10.0);
                }
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 5.0;
                    let (ir, _) = ui.allocate_exact_size(Vec2::splat(13.0), Sense::hover());
                    paint_icon(ui.painter(), ir, Icon::Server, server_icon_fg);
                    ui.label(crate::theme::ui_label(
                        format!("Server ({})", shortcuts.len()),
                        12.0,
                        t.text_muted,
                    ));
                });
                ui.add_space(5.0);
                for (idx, entry) in shortcuts.iter().enumerate() {
                    if idx > 0 {
                        ui.add_space(6.0);
                    }
                    render_remembered_server_account_block(app, ui, entry, t);
                }
            }
        }
    });

    let _ = summary;
    render_unsynced_switch_confirmation(app, ui, t);
}

pub(crate) fn render_expired_session_reauth_box(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    acct: &papercraft_sync::ActiveAccountSession,
    cloud_pending: usize,
    pw_id_salt: &str,
    t: &Tokens,
) {
    let queue_note = match cloud_pending {
        0 => "Your session expired. Enter your password to resume server sync.".to_string(),
        1 => "Your session expired. 1 offline change is queued locally and will sync as soon as you sign in.".to_string(),
        n => format!("Your session expired. {n} offline changes are queued locally and will sync as soon as you sign in."),
    };
    let server_offline = matches!(
        app.view.account.probe_for(&acct.server_url),
        ServerProbeState::Failed { .. }
    );
    let busy = app.view.account.auth_busy;

    egui::Frame::new()
        .fill(t.field_bg)
        .stroke(Stroke::new(1.0, t.danger_border))
        .corner_radius(CornerRadius::same(7))
        .inner_margin(Margin::symmetric(10, 9))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (ir, _) = ui.allocate_exact_size(Vec2::splat(15.0), Sense::hover());
                paint_icon(ui.painter(), ir, Icon::AlertCircle, t.danger_fg);
                ui.add(
                    egui::Label::new(
                        egui::RichText::new("Session Expired — Sign In Again")
                            .size(12.0)
                            .strong()
                            .color(t.danger_fg),
                    )
                    .wrap(),
                );
            });
            ui.add_space(3.0);
            ui.add(
                egui::Label::new(
                    egui::RichText::new(queue_note)
                        .size(11.0)
                        .color(t.text_muted),
                )
                .wrap(),
            );
            if server_offline {
                ui.add_space(4.0);
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(
                            "Last check could not reach server — click Sign In & Sync to retry. Your edits stay safely saved locally.",
                        )
                        .size(10.5)
                        .color(t.warning_fg),
                    )
                    .wrap(),
                );
            }
            ui.add_space(6.0);
            let mut submit_now = false;
            let avail_w = ui.available_width();
            let can_submit = !busy && !app.view.account.reauth_password.is_empty();
            let cta = if busy { "Signing In..." } else { "Sign In & Sync" };
            if avail_w < 275.0 {
                let pw_resp = draw_password_input(
                    ui,
                    pw_id_salt,
                    avail_w,
                    &mut app.view.account.reauth_password,
                    &mut app.view.account.reauth_show_password,
                    t,
                );
                if pw_resp.changed {
                    app.view.account.reauth_error = None;
                }
                if ui.is_enabled() && pw_resp.enter_pressed && !busy {
                    submit_now = true;
                }
                ui.add_space(5.0);
                if primary_action_button(ui, cta, can_submit, t).clicked() && ui.is_enabled() {
                    submit_now = true;
                }
            } else {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let btn_w = 108.0_f32;
                    let input_w = (avail_w - btn_w - 6.0).max(110.0);
                    let pw_resp = draw_password_input(
                        ui,
                        pw_id_salt,
                        input_w,
                        &mut app.view.account.reauth_password,
                        &mut app.view.account.reauth_show_password,
                        t,
                    );
                    if pw_resp.changed {
                        app.view.account.reauth_error = None;
                    }
                    if ui.is_enabled() && pw_resp.enter_pressed && !busy {
                        submit_now = true;
                    }
                    if primary_action_button(ui, cta, can_submit, t).clicked() && ui.is_enabled() {
                        submit_now = true;
                    }
                });
            }
            if let Some(ref err) = app.view.account.reauth_error {
                ui.add_space(4.0);
                ui.label(egui::RichText::new(err).size(11.0).color(t.danger_fg));
            }
            if ui.is_enabled() && submit_now && !busy {
                submit_active_session_reauth(app, ui.ctx(), acct);
            }
        });
}

fn submit_active_session_reauth(
    app: &mut PaperCraftApp,
    ctx: &egui::Context,
    acct: &papercraft_sync::ActiveAccountSession,
) {
    let password = app.view.account.reauth_password.clone();
    if password.is_empty() {
        app.view.account.reauth_error = Some("Enter your password to resume sync.".to_string());
        return;
    }
    let Some(identifier) = acct
        .user
        .email
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
    else {
        app.view.account.reauth_error =
            Some("Account session is missing a sign-in email address.".to_string());
        return;
    };
    let norm_url = norm_probe_url_key(&acct.server_url);
    app.view.account.server_url = norm_url.clone();
    let _ = app.session.set_server_url_preference(&norm_url);
    app.view.account.auth_busy = true;
    app.view.account.reauth_pending = true;
    app.view.account.reauth_error = None;
    app.view.account.error_message = None;
    app.view.account.status_message = Some(format!(
        "Renewing session for {}...",
        acct.user.primary_label()
    ));

    let cmd = SyncWorkerCommand::Login {
        session_generation: app.sync_worker.current_session_generation(),
        server_url: norm_url,
        identifier,
        password,
        device_name: app.session.device_name().to_string(),
    };
    if !crate::sync_worker::dispatch_command(app, Some(ctx), cmd) {
        app.view.account.auth_busy = false;
        app.view.account.reauth_pending = false;
        app.view.account.status_message = None;
        app.view.account.reauth_error =
            Some("Background network worker is unavailable.".to_string());
    }
}

pub(crate) fn render_forget_server_account_confirmation(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    server_url: &str,
    user_id: &str,
    label: &str,
    pending_count: usize,
    t: &Tokens,
) {
    egui::Frame::new()
        .fill(t.field_bg)
        .stroke(Stroke::new(
            1.0,
            if pending_count > 0 {
                t.danger_border
            } else {
                t.warning_fg
            },
        ))
        .corner_radius(CornerRadius::same(7))
        .inner_margin(Margin::symmetric(10, 9))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (ir, _) = ui.allocate_exact_size(Vec2::splat(15.0), Sense::hover());
                paint_icon(
                    ui.painter(),
                    ir,
                    Icon::AlertCircle,
                    if pending_count > 0 {
                        t.danger_fg
                    } else {
                        t.warning_fg
                    },
                );
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(format!("Forget '{label}' on This Device?"))
                            .size(12.0)
                            .strong()
                            .color(if pending_count > 0 {
                                t.danger_fg
                            } else {
                                t.text
                            }),
                    )
                    .wrap(),
                );
            });
            ui.add_space(4.0);
            if pending_count > 0 {
                let change_word = if pending_count == 1 {
                    "1 pending local change has"
                } else {
                    "Pending local changes have"
                };
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(format!(
                            "Warning: {change_word} not synced to the server yet ({pending_count} pending). Forgetting this account removes the shortcut and permanently deletes its local offline cache on this device for privacy. Data already synced to the server stays safe."
                        ))
                        .size(11.0)
                        .color(t.danger_fg),
                    )
                    .wrap(),
                );
            } else {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(
                            "Removes this shortcut and deletes ONLY the local offline cache stored for this account on this device. All data already saved on the server remains intact.",
                        )
                        .size(11.0)
                        .color(t.text_muted),
                    )
                    .wrap(),
                );
            }
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::splat(8.0);
                if secondary_action_button(ui, "Cancel", true, t).clicked() {
                    app.view.account.clear_pending_forget_server();
                }
                if danger_action_button(ui, "Confirm Forget", true, t).clicked()
                    && let Err(err) = complete_forget_server_account(
                        app,
                        ui.ctx(),
                        server_url,
                        user_id,
                        label,
                    )
                {
                    app.view.account.error_message = Some(err);
                }
            });
        });
}

struct InactiveAccountRowSpec<'a> {
    icon: Icon,
    icon_color: Color32,
    name: &'a str,
    subtitle: Option<&'a str>,
    hover_tip: Option<&'a str>,
    is_e2ee_non_recoverable: bool,
    primary_label: &'a str,
    primary_enabled: bool,
    primary_tip: &'a str,
    remove_label: Option<&'a str>,
    remove_enabled: bool,
    remove_tip: &'a str,
    show_actions: bool,
}

#[derive(Default)]
struct InactiveAccountRowOutcome {
    primary_clicked: bool,
    remove_clicked: bool,
}

fn estimate_action_button_width(ui: &egui::Ui, label: &str) -> f32 {
    crate::modal::action_button_width(ui, label)
}

fn draw_inactive_account_actions(
    ui: &mut egui::Ui,
    spec: &InactiveAccountRowSpec<'_>,
    outcome: &mut InactiveAccountRowOutcome,
    t: &Tokens,
) {
    if primary_action_button(ui, spec.primary_label, spec.primary_enabled, t)
        .on_hover_text(spec.primary_tip)
        .clicked()
    {
        outcome.primary_clicked = true;
    }
    if let Some(rm_lbl) = spec.remove_label
        && secondary_action_button(ui, rm_lbl, spec.remove_enabled, t)
            .on_hover_text(spec.remove_tip)
            .clicked()
    {
        outcome.remove_clicked = true;
    }
}

fn draw_inactive_account_row(
    ui: &mut egui::Ui,
    spec: InactiveAccountRowSpec<'_>,
    t: &Tokens,
) -> InactiveAccountRowOutcome {
    let mut outcome = InactiveAccountRowOutcome::default();
    let avail_w = ui.available_width();
    let primary_w = estimate_action_button_width(ui, spec.primary_label);
    let remove_w = spec
        .remove_label
        .map_or(0.0, |lbl| estimate_action_button_width(ui, lbl) + 6.0);
    let buttons_w = if spec.show_actions {
        primary_w + remove_w + 8.0
    } else {
        0.0
    };
    let stacked = spec.show_actions && avail_w < 220.0;
    let name_max_w = if stacked || !spec.show_actions {
        (avail_w - 24.0).max(48.0)
    } else {
        (avail_w - buttons_w - 24.0).max(48.0)
    };

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 7.0;
        let (ir, icon_resp) = ui.allocate_exact_size(Vec2::splat(15.0), Sense::hover());
        paint_icon(ui.painter(), ir, spec.icon, spec.icon_color);
        if let Some(tip) = spec.hover_tip {
            let _ = icon_resp.on_hover_text(tip);
        }
        ui.vertical(|ui| {
            ui.set_max_width(name_max_w);
            ui.spacing_mut().item_spacing.y = 1.0;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let title_resp = ui.add(
                    egui::Label::new(crate::theme::ui_label(spec.name, 13.0, t.text))
                        .truncate()
                        .sense(Sense::hover()),
                );
                if let Some(tip) = spec.hover_tip {
                    let _ = title_resp.on_hover_text(tip);
                }
                if spec.is_e2ee_non_recoverable {
                    crate::e2ee_modal::draw_e2ee_non_recoverable_indicator(ui, 13.0, t);
                }
            });
            if let Some(sub) = spec.subtitle {
                let sub_resp = ui.add(
                    egui::Label::new(crate::theme::ui_label(sub, 11.5, t.text_muted))
                        .truncate()
                        .sense(Sense::hover()),
                );
                if let Some(tip) = spec.hover_tip {
                    let _ = sub_resp.on_hover_text(tip);
                }
            }
        });

        if spec.show_actions && !stacked {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                draw_inactive_account_actions(ui, &spec, &mut outcome, t);
            });
        }
    });

    if stacked {
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            draw_inactive_account_actions(ui, &spec, &mut outcome, t);
        });
    }

    outcome
}

fn render_remembered_server_account_block(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    entry: &RememberedServerAccount,
    t: &Tokens,
) {
    let norm_url = norm_probe_url_key(&entry.server_url);
    let probe = app.view.account.probe_for(&entry.server_url);
    let server_offline = matches!(probe, ServerProbeState::Failed { .. });
    let cached_notebooks = app
        .session
        .server_account_notebook_count(&entry.server_url, &entry.user_id);
    let is_cached = cached_notebooks > 0
        || app
            .session
            .has_cached_server_account(&entry.server_url, &entry.user_id);
    let pending = app
        .session
        .server_account_pending_changes_count(&entry.server_url, &entry.user_id);
    let entry_key = (norm_url, entry.user_id.clone());
    let quick_open = app.view.account.quick_login_key.as_ref() == Some(&entry_key);
    let confirming_forget = app.view.account.pending_forget_server_key.as_ref() == Some(&entry_key);
    let primary = entry.primary_label();
    let subtitle_id = entry
        .login_email()
        .map(|e| {
            if entry.username.is_empty() {
                e.to_string()
            } else {
                format!("{e} (@{})", entry.username)
            }
        })
        .unwrap_or_else(|| format!("@{}", entry.username));
    let hover_tip = format!("{subtitle_id} · {}", entry.server_url);

    let meta_line = if pending > 0 {
        format!("{} · {pending} unsynced", entry.server_url)
    } else {
        entry.server_url.clone()
    };

    draw_recessed_account_row_frame(
        ui,
        ("rem_srv_block", &entry.server_url, &entry.user_id),
        quick_open,
        confirming_forget,
        t,
        |ui| {
            let (acct_icon, icon_fg, _, _) =
                account_avatar_icon_and_colors(true, !server_offline, t);
            let switch_tip = if server_offline {
                "Server unreachable — click to enter password and retry"
            } else if is_cached {
                "Enter your password to switch to this account"
            } else {
                "Sign in and switch to this server account"
            };
            let outcome = draw_inactive_account_row(
                ui,
                InactiveAccountRowSpec {
                    icon: acct_icon,
                    icon_color: icon_fg,
                    name: &primary,
                    subtitle: (!confirming_forget).then_some(meta_line.as_str()),
                    hover_tip: Some(&hover_tip),
                    is_e2ee_non_recoverable: entry.encryption_mode.is_end_to_end(),
                    primary_label: "Switch",
                    primary_enabled: !confirming_forget && !app.view.account.auth_busy,
                    primary_tip: switch_tip,
                    remove_label: Some("Forget"),
                    remove_enabled: true,
                    remove_tip: "Remove this shortcut and delete ONLY its local cache on this device",
                    show_actions: !confirming_forget,
                },
                t,
            );
            if outcome.primary_clicked {
                app.view.account.clear_pending_forget_server();
                app.view.account.clear_pending_unsynced_switch();
                if quick_open {
                    app.view.account.clear_quick_login_draft();
                } else {
                    app.view.account.quick_login_key = Some(entry_key.clone());
                    app.view.account.quick_login_password.clear();
                    app.view.account.quick_login_error = None;
                    app.view.account.quick_login_focus_pending = true;
                    app.view.account.server_url = entry.server_url.clone();
                }
            }
            if outcome.remove_clicked {
                app.view.account.pending_forget_server_key = Some(entry_key.clone());
                app.view.account.clear_quick_login_draft();
                app.view.account.clear_pending_delete_profile();
            }

            crate::motion::animated_collapse_with_duration(
                ui,
                ui.make_persistent_id(("rem_forget_confirm", &entry.server_url, &entry.user_id)),
                confirming_forget,
                152.0,
                crate::motion::MICRO_DURATION_S,
                |ui| {
                    ui.add_space(4.0);
                    render_forget_server_account_confirmation(
                        app,
                        ui,
                        &entry.server_url,
                        &entry.user_id,
                        &primary,
                        pending,
                        t,
                    );
                },
            );
            crate::motion::animated_collapse_with_duration(
                ui,
                ui.make_persistent_id(("rem_quick_login", &entry.server_url, &entry.user_id)),
                quick_open && !confirming_forget,
                if server_offline { 132.0 } else { 108.0 },
                crate::motion::MICRO_DURATION_S,
                |ui| {
                    if server_offline {
                        ui.add_space(4.0);
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(
                                    "Last check could not reach server — enter your password to retry.",
                                )
                                .size(10.5)
                                .color(t.warning_fg),
                            )
                            .wrap(),
                        );
                    }
                    render_quick_login_drawer(app, ui, entry, is_cached, "quick_login_pw", t);
                },
            );
        },
    );
}

fn submit_quick_server_login(
    app: &mut PaperCraftApp,
    ctx: &egui::Context,
    entry: &RememberedServerAccount,
) {
    if app.view.account.quick_login_password.is_empty() {
        app.view.account.quick_login_error = Some("Enter your password.".to_string());
        return;
    }
    if entry.login_email().is_none() {
        app.view.account.quick_login_error = Some(
            "Account shortcut is missing a sign-in email address. Use Sign In with Another Account instead."
                .to_string(),
        );
        return;
    }
    if let Some((outgoing_label, pending_count)) = should_warn_unsynced_cloud_switch(
        app,
        &entry.server_url,
        Some(&entry.user_id),
        entry.login_email(),
    ) {
        app.view.account.pending_unsynced_switch = Some(PendingUnsyncedSwitch {
            outgoing_label,
            pending_count,
            target_label: entry.primary_label(),
            target: PendingUnsyncedSwitchTarget::QuickLogin {
                server_url: entry.server_url.clone(),
                user_id: entry.user_id.clone(),
            },
        });
        return;
    }
    dispatch_quick_login_now(app, ctx, &entry.server_url, &entry.user_id);
}

fn dispatch_quick_login_now(
    app: &mut PaperCraftApp,
    ctx: &egui::Context,
    server_url: &str,
    user_id: &str,
) {
    let Some(entry) = app
        .session
        .remembered_server_accounts()
        .iter()
        .find(|e| e.user_id == user_id && urls_match(&e.server_url, server_url))
        .cloned()
    else {
        app.view.account.quick_login_error =
            Some("Saved server account shortcut was not found.".to_string());
        return;
    };
    let password = app.view.account.quick_login_password.clone();
    if password.is_empty() {
        app.view.account.quick_login_error = Some("Enter your password.".to_string());
        return;
    }
    let Some(identifier) = entry.login_email().map(str::to_string) else {
        app.view.account.quick_login_error = Some(
            "Account shortcut is missing a sign-in email address. Use Sign In with Another Account instead."
                .to_string(),
        );
        return;
    };
    let norm_url = norm_probe_url_key(&entry.server_url);
    app.view.account.server_url = norm_url.clone();
    let _ = app.session.set_server_url_preference(&norm_url);
    app.view.account.auth_busy = true;
    app.view.account.clear_pending_unsynced_switch();
    app.view.account.quick_login_error = None;
    app.view.account.error_message = None;
    app.view.account.status_message = Some(format!("Signing in as {}...", entry.primary_label()));

    let cmd = SyncWorkerCommand::Login {
        session_generation: app.sync_worker.current_session_generation(),
        server_url: norm_url,
        identifier,
        password,
        device_name: app.session.device_name().to_string(),
    };
    if !crate::sync_worker::dispatch_command(app, Some(ctx), cmd) {
        app.view.account.auth_busy = false;
        app.view.account.status_message = None;
        app.view.account.quick_login_error =
            Some("Background network worker is unavailable.".to_string());
    }
}

fn execute_local_profile_delete(
    app: &mut PaperCraftApp,
    ui: &egui::Ui,
    profile: &papercraft_sync::LocalProfile,
) {
    crate::canvas::commit_pending_text(app);
    let was_active = !app.session.is_viewing_cloud()
        && app
            .session
            .active_local_profile()
            .is_some_and(|p| p.local_profile_id == profile.local_profile_id);
    if was_active {
        prepare_workspace_switch(app);
    }
    let deleted_name = profile.nickname.clone();
    match app.session.execute(
        "profile.delete",
        &json!({ "profile_id": profile.local_profile_id }),
    ) {
        Ok(_) => {
            app.view.account.clear_pending_delete_profile();
            app.view.account.error_message = None;
            app.view.account.status_message =
                Some(format!("Deleted local profile '{deleted_name}'."));
            if was_active {
                finish_workspace_switch(app, ui.ctx());
            } else {
                app.flush_web_storage(true);
            }
            crate::sync_worker::maybe_report_local_discovery(
                app,
                ui.ctx(),
                ui.ctx().input(|i| i.time * 1000.0),
            );
        }
        Err(err) => {
            app.view.account.status_message = None;
            app.view.account.error_message = Some(err.to_string());
        }
    }
}

fn render_local_profile_delete_confirmation(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    profile: &papercraft_sync::LocalProfile,
    is_active: bool,
    nb_count: usize,
    t: &Tokens,
) {
    let expected = local_profile_delete_confirmation_phrase(&profile.nickname);
    let count_label = format_notebook_count(nb_count);
    let mut confirm_delete = false;
    let mut cancel_delete = false;
    let active_note = if is_active {
        " PaperCraft will switch to another local profile."
    } else {
        ""
    };

    let mut matched = false;
    let confirm_resp = egui::Frame::new()
        .fill(t.field_bg)
        .stroke(Stroke::new(1.0, t.danger_border))
        .corner_radius(CornerRadius::same(7))
        .inner_margin(Margin::symmetric(10, 9))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (ir, _) = ui.allocate_exact_size(Vec2::splat(15.0), Sense::hover());
                paint_icon(ui.painter(), ir, Icon::AlertCircle, t.danger_fg);
                ui.label(
                    egui::RichText::new("Delete Local Profile?")
                        .size(12.0)
                        .strong()
                        .color(t.danger_fg),
                );
            });
            ui.add_space(4.0);
            ui.add(
                egui::Label::new(
                    egui::RichText::new(format!(
                        "Irreversible action: permanently deletes local profile '{}' ({count_label}) and all offline data on this device.{active_note} Copy and paste is disabled.",
                        profile.nickname
                    ))
                    .size(11.0)
                    .color(t.text_muted),
                )
                .wrap(),
            );
            ui.add_space(6.0);
            let confirm_id_salt =
                format!("acct_delete_profile_confirm_input_{}", profile.local_profile_id);
            let manual = draw_manual_agree_confirmation_input(
                ui,
                &confirm_id_salt,
                &expected,
                &mut app.view.account.delete_profile_confirm_input,
                &mut app.view.account.delete_profile_paste_blocked,
                t,
            );
            matched = manual.matched;
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::splat(8.0);
                if secondary_action_button(ui, "Cancel", true, t).clicked() {
                    cancel_delete = true;
                }
                if danger_action_button(ui, "Delete Profile", matched, t).clicked()
                    || (manual.enter_pressed && matched)
                {
                    confirm_delete = true;
                }
            });
            manual.edit_id
        });

    if ui.is_enabled()
        && std::mem::take(&mut app.view.account.pending_delete_profile_scroll_pending)
    {
        ui.scroll_to_rect(confirm_resp.response.rect, Some(egui::Align::Center));
        ui.memory_mut(|m| m.request_focus(confirm_resp.inner));
    }

    if ui.is_enabled() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        cancel_delete = true;
    }

    if ui.is_enabled() && confirm_delete && matched {
        execute_local_profile_delete(app, ui, profile);
    } else if ui.is_enabled() && cancel_delete {
        app.view.account.clear_pending_delete_profile();
    }
}

fn render_local_profile_rename_row(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    profile_id: &str,
    t: &Tokens,
) {
    let save_w = 56.0_f32;
    let gap = 6.0_f32;
    let avail_w = ui.available_width();
    let commit_rename = |app: &mut PaperCraftApp| {
        let name = app.view.account.rename_profile_draft.trim().to_string();
        if let Err(err) = app.session.execute(
            "profile.rename",
            &json!({ "profile_id": profile_id, "nickname": name }),
        ) {
            app.view.account.error_message = Some(err.to_string());
        } else {
            app.view.account.renaming_profile_id = None;
            app.view.account.error_message = None;
            app.flush_web_storage(true);
        }
    };
    let rename_id_salt = format!("acct_rename_profile_input_{profile_id}");
    if avail_w < 245.0 {
        let resp = draw_text_input(
            ui,
            InputFieldSpec {
                id_salt: &rename_id_salt,
                width: avail_w,
                hint: "Profile nickname",
                border_color: None,
                trailing: InputTrailing::None,
            },
            &mut app.view.account.rename_profile_draft,
            t,
        );
        ui.add_space(5.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            if fixed_secondary_button(ui, "Save", save_w, true, t).clicked() || resp.enter_pressed {
                commit_rename(app);
            }
            if fixed_secondary_button(ui, "Cancel", save_w, true, t).clicked() {
                app.view.account.renaming_profile_id = None;
            }
        });
    } else {
        ui.horizontal(|ui| {
            let input_w = (avail_w - save_w * 2.0 - gap * 2.0).max(90.0);
            let resp = draw_text_input(
                ui,
                InputFieldSpec {
                    id_salt: &rename_id_salt,
                    width: input_w,
                    hint: "Profile nickname",
                    border_color: None,
                    trailing: InputTrailing::None,
                },
                &mut app.view.account.rename_profile_draft,
                t,
            );
            if fixed_secondary_button(ui, "Save", save_w, true, t).clicked() || resp.enter_pressed {
                commit_rename(app);
            }
            if fixed_secondary_button(ui, "Cancel", save_w, true, t).clicked() {
                app.view.account.renaming_profile_id = None;
            }
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn render_active_local_profile_contents(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    profile: &papercraft_sync::LocalProfile,
    nb_count: usize,
    count_label: &str,
    server_online: bool,
    is_confirming_delete: bool,
    can_delete: bool,
    t: &Tokens,
) {
    let (acct_icon, icon_fg, _, _) = account_icon_and_colors(false, false, t);
    ui.horizontal(|ui| {
        let name_max_w = (ui.available_width() - 108.0).max(48.0);
        let (ir, _) = ui.allocate_exact_size(Vec2::splat(15.0), Sense::hover());
        paint_icon(ui.painter(), ir, acct_icon, icon_fg);
        draw_truncated_block_title(ui, &profile.nickname, name_max_w, t);

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            draw_active_pill(ui, t);
        });
    });
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);
        draw_account_type_badge(ui, false, false, t);
        let count_tip = if server_online {
            "Offline on this device · Ready to Sync"
        } else {
            "Offline on this device"
        };
        ui.label(
            egui::RichText::new(count_label)
                .size(11.0)
                .color(t.text_muted),
        )
        .on_hover_text(count_tip);
    });

    if !is_confirming_delete {
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);
            let sync_tip = if server_online {
                "Upload this local account to the server while keeping an Offline-First local copy"
            } else {
                "Upload this local account to a self-hosted server"
            };
            if fixed_secondary_button(ui, "Sync", 52.0, true, t)
                .on_hover_text(sync_tip)
                .clicked()
            {
                app.view.account.convert_source_profile_id = profile.local_profile_id.clone();
                app.view.account.convert_source_nickname = profile.nickname.clone();
                app.view.account.convert_source_notebook_count = nb_count;
                app.view.account.convert_email.clear();
                app.view.account.convert_password.clear();
                app.view.account.convert_show_password = false;
                crate::modal::open(app, crate::modal::ActiveModal::ConvertLocalAccount);
            }
            if fixed_secondary_button(ui, "Rename", 60.0, true, t).clicked() {
                app.view.account.renaming_profile_id = Some(profile.local_profile_id.clone());
                app.view.account.rename_profile_draft = profile.nickname.clone();
                app.view.account.clear_pending_delete_profile();
            }
            if can_delete && fixed_secondary_button(ui, "Delete", 56.0, true, t).clicked() {
                app.view.account.pending_delete_profile_id = Some(profile.local_profile_id.clone());
                app.view.account.delete_profile_confirm_input.clear();
                app.view.account.pending_delete_profile_scroll_pending = true;
                app.view.account.delete_profile_paste_blocked = false;
                app.view.account.renaming_profile_id = None;
                app.view.account.error_message = None;
            }
        });
    }
}

fn render_local_profile_block_styled(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    profile: &papercraft_sync::LocalProfile,
    is_active: bool,
    can_delete: bool,
    recessed_row: bool,
    t: &Tokens,
) {
    let is_renaming =
        app.view.account.renaming_profile_id.as_deref() == Some(&profile.local_profile_id);
    let is_confirming_delete = !is_renaming
        && can_delete
        && app.view.account.pending_delete_profile_id.as_deref() == Some(&profile.local_profile_id);
    let nb_count = app
        .session
        .local_profile_notebook_count(&profile.local_profile_id);
    let count_label = format_notebook_count(nb_count);
    let server_url = app.session.preferred_server_url().to_string();
    let server_online = app.view.account.probe_for(&server_url).is_connected();

    let body = |ui: &mut egui::Ui| {
        if is_renaming {
            render_local_profile_rename_row(app, ui, &profile.local_profile_id, t);
            return;
        }

        if !is_active {
            let (acct_icon, icon_fg, _, _) = account_icon_and_colors(false, false, t);
            let switch_tip = format!("Switch to '{}'", profile.nickname);
            let outcome = draw_inactive_account_row(
                ui,
                InactiveAccountRowSpec {
                    icon: acct_icon,
                    icon_color: icon_fg,
                    name: &profile.nickname,
                    subtitle: (recessed_row && !is_confirming_delete)
                        .then_some(count_label.as_str()),
                    hover_tip: None,
                    is_e2ee_non_recoverable: false,
                    primary_label: "Switch",
                    primary_enabled: true,
                    primary_tip: &switch_tip,
                    remove_label: can_delete.then_some("Delete"),
                    remove_enabled: true,
                    remove_tip: "Delete this local account from this device",
                    show_actions: !is_confirming_delete,
                },
                t,
            );
            if outcome.primary_clicked {
                app.view.account.clear_pending_delete_profile();
                crate::canvas::commit_pending_text(app);
                if let Err(err) =
                    switch_to_local_account_clean(app, ui.ctx(), &profile.local_profile_id)
                {
                    app.view.account.error_message = Some(err);
                } else {
                    app.view.account.error_message = None;
                }
            }
            if outcome.remove_clicked {
                app.view.account.pending_delete_profile_id = Some(profile.local_profile_id.clone());
                app.view.account.delete_profile_confirm_input.clear();
                app.view.account.pending_delete_profile_scroll_pending = true;
                app.view.account.delete_profile_paste_blocked = false;
                app.view.account.renaming_profile_id = None;
                app.view.account.error_message = None;
            }
        } else {
            render_active_local_profile_contents(
                app,
                ui,
                profile,
                nb_count,
                &count_label,
                server_online,
                is_confirming_delete,
                can_delete,
                t,
            );
        }
        crate::motion::animated_collapse_with_duration(
            ui,
            ui.make_persistent_id(("acct_local_delete_confirm", &profile.local_profile_id)),
            is_confirming_delete,
            244.0,
            crate::motion::MICRO_DURATION_S,
            |ui| {
                ui.add_space(4.0);
                render_local_profile_delete_confirmation(app, ui, profile, is_active, nb_count, t);
            },
        );
    };

    if recessed_row {
        draw_recessed_account_row_frame(
            ui,
            ("local_prof_block", &profile.local_profile_id),
            is_active,
            is_confirming_delete,
            t,
            body,
        );
    } else {
        draw_account_block_frame(
            ui,
            ("local_prof_block", &profile.local_profile_id),
            is_active,
            is_confirming_delete,
            t,
            body,
        );
    }
}

fn draw_auth_mode_tabs(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    let options = [
        SwitchOption::new(
            None,
            Some("Sign In"),
            "Sign in to an existing synced account",
            true,
        ),
        SwitchOption::new(
            None,
            Some("Create Account"),
            "Register a new synced account with a unique email",
            true,
        ),
    ];
    let active = match app.view.account.tab {
        AuthTab::SignIn => 0,
        AuthTab::CreateAccount => 1,
    };
    let (clicked, _) = segmented_switch(
        ui,
        "account_auth_mode_switch",
        &options,
        Some(active),
        SwitchLayout::EqualWidth,
        t,
    );
    if let Some(idx) = clicked {
        let tab = if idx == 0 {
            AuthTab::SignIn
        } else {
            AuthTab::CreateAccount
        };
        if app.view.account.tab != tab {
            app.view.account.tab = tab;
            app.view.account.error_message = None;
            app.view.account.status_message = None;
        }
    }
}

fn should_warn_unsynced_cloud_switch(
    app: &PaperCraftApp,
    target_server_url: &str,
    target_user_id: Option<&str>,
    target_email: Option<&str>,
) -> Option<(String, usize)> {
    let active = app.session.active_account_session()?;
    if !app.session.is_viewing_cloud() {
        return None;
    }
    let pending = app.session.cloud_pending_changes_count();
    if pending == 0 {
        return None;
    }
    let same_server = urls_match(&active.server_url, target_server_url);
    let same_user = target_user_id.is_some_and(|uid| uid == active.user.user_id)
        || target_email.is_some_and(|email| {
            active
                .user
                .email
                .as_deref()
                .is_some_and(|ae| ae.eq_ignore_ascii_case(email.trim()))
        });
    if same_server && same_user {
        return None;
    }
    Some((active.user.primary_label(), pending))
}

pub(crate) fn render_unsynced_switch_confirmation(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    t: &Tokens,
) {
    let Some(pending) = app.view.account.pending_unsynced_switch.clone() else {
        return;
    };
    let busy = app.view.account.auth_busy || app.view.account.password_reset.busy;
    ui.add_space(8.0);
    egui::Frame::new()
        .fill(t.field_bg)
        .stroke(Stroke::new(1.0, t.danger_border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (ir, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                paint_icon(ui.painter(), ir, Icon::AlertCircle, t.warning_fg);
                ui.add(
                    egui::Label::new(
                        egui::RichText::new("Unsynced Changes on Current Account")
                            .size(12.5)
                            .strong()
                            .color(t.text),
                    )
                    .wrap(),
                );
            });
            ui.add_space(4.0);
            let change_word = if pending.pending_count == 1 {
                "1 unsynced change"
            } else {
                "unsynced changes"
            };
            ui.add(
                egui::Label::new(
                    egui::RichText::new(format!(
                        "'{}' has {} ({change_word}) not uploaded yet. Switching to '{}' keeps a local cache so you can sync later.",
                        pending.outgoing_label,
                        pending.pending_count,
                        pending.target_label,
                    ))
                    .size(11.0)
                    .color(t.text_muted),
                )
                .wrap(),
            );
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                if secondary_action_button(ui, "Cancel", !busy, t).clicked() {
                    app.view.account.clear_pending_unsynced_switch();
                }
                let sync_busy = app.session.is_sync_in_flight();
                if fixed_secondary_button(
                    ui,
                    if sync_busy { "Syncing..." } else { "Sync Now First" },
                    116.0,
                    !busy && !sync_busy,
                    t,
                )
                .clicked()
                {
                    app.view.account.clear_pending_unsynced_switch();
                    trigger_manual_sync(app, ui.ctx());
                }
                if primary_action_button(ui, "Switch Anyway", !busy, t)
                    .on_hover_text("Switch now and keep the unsynced offline cache on this device")
                    .clicked()
                {
                    let target = pending.target.clone();
                    app.view.account.clear_pending_unsynced_switch();
                    match target {
                        PendingUnsyncedSwitchTarget::AuthForm => {
                            dispatch_auth_form_now(app, ui.ctx());
                        }
                        PendingUnsyncedSwitchTarget::QuickLogin {
                            server_url,
                            user_id,
                        } => {
                            dispatch_quick_login_now(app, ui.ctx(), &server_url, &user_id);
                        }
                        PendingUnsyncedSwitchTarget::PasswordReset => {
                            dispatch_password_reset_now(app, ui.ctx());
                        }
                    }
                }
            });
        });
}

fn ensure_server_configured_url(app: &PaperCraftApp) -> Result<String, String> {
    let raw = app.view.account.server_url.trim();
    if raw.is_empty() {
        return Err("Enter your sync server URL.".to_string());
    }
    normalize_server_url(raw).map_err(|e| e.to_string())
}

fn validate_and_build_auth_form_command(
    app: &PaperCraftApp,
) -> Result<(String, String, SyncWorkerCommand), String> {
    let url = ensure_server_configured_url(app)?;
    let device_name = app.session.device_name().to_string();
    let password = app.view.account.password.clone();
    let disp_raw = app.view.account.display_name.trim().to_string();
    let display_name = (!disp_raw.is_empty()).then_some(disp_raw);
    let session_gen = app.sync_worker.current_session_generation();

    match app.view.account.tab {
        AuthTab::SignIn => {
            if password.is_empty() {
                return Err("Enter your password or recovery code.".to_string());
            }
            let cmd = build_sign_in_command(
                session_gen,
                &url,
                &app.view.account.email_or_username,
                password,
                device_name,
            )?;
            let target_email = normalize_email(&app.view.account.email_or_username)
                .map(|(_, e)| e)
                .unwrap_or_else(|_| app.view.account.email_or_username.trim().to_string());
            Ok((url, target_email, cmd))
        }
        AuthTab::CreateAccount => {
            if app.view.account.is_registration_closed() {
                return Err("Registration is closed on this server.".to_string());
            }
            validate_password(&app.view.account.password).map_err(|e| e.to_string())?;
            if app.view.account.confirm_password != app.view.account.password {
                return Err("Passwords do not match.".to_string());
            }
            let (email, _) =
                normalize_email(&app.view.account.email_or_username).map_err(|e| e.to_string())?;
            let username = if app.view.account.signup_username.trim().is_empty() {
                None
            } else {
                let (clean, _) = normalize_username(&app.view.account.signup_username)
                    .map_err(|e| e.to_string())?;
                Some(clean)
            };
            let cmd = SyncWorkerCommand::Register {
                session_generation: session_gen,
                server_url: url.clone(),
                email: email.clone(),
                username,
                password,
                display_name,
                device_name,
                encryption: crate::sync_worker::EncryptionSetupMode::ServerManaged,
            };
            Ok((url, email, cmd))
        }
    }
}

fn submit_auth_request(app: &mut PaperCraftApp, ctx: &egui::Context) {
    let (url, target_email, _) = match validate_and_build_auth_form_command(app) {
        Ok(parts) => parts,
        Err(msg) => {
            app.view.account.status_message = None;
            app.view.account.error_message = Some(msg);
            return;
        }
    };
    let compare_email = (app.view.account.tab == AuthTab::SignIn).then_some(target_email.as_str());
    if let Some((outgoing_label, pending_count)) =
        should_warn_unsynced_cloud_switch(app, &url, None, compare_email)
    {
        app.view.account.error_message = None;
        app.view.account.pending_unsynced_switch = Some(PendingUnsyncedSwitch {
            outgoing_label,
            pending_count,
            target_label: target_email,
            target: PendingUnsyncedSwitchTarget::AuthForm,
        });
        return;
    }
    dispatch_auth_form_now(app, ctx);
}

fn dispatch_auth_form_now(app: &mut PaperCraftApp, ctx: &egui::Context) {
    if app.view.account.tab == AuthTab::CreateAccount {
        let url = match ensure_server_configured_url(app) {
            Ok(u) => u,
            Err(msg) => {
                app.view.account.status_message = None;
                app.view.account.error_message = Some(msg);
                return;
            }
        };
        if app.view.account.is_registration_closed() {
            app.view.account.error_message =
                Some("Registration is closed on this server.".to_string());
            return;
        }
        if let Err(msg) = validate_password(&app.view.account.password) {
            app.view.account.error_message = Some(msg.to_string());
            return;
        }
        if app.view.account.confirm_password != app.view.account.password {
            app.view.account.error_message = Some("Passwords do not match.".to_string());
            return;
        }
        let (email, _) = match normalize_email(&app.view.account.email_or_username) {
            Ok(p) => p,
            Err(msg) => {
                app.view.account.error_message = Some(msg.to_string());
                return;
            }
        };
        let username = if app.view.account.signup_username.trim().is_empty() {
            None
        } else {
            match normalize_username(&app.view.account.signup_username) {
                Ok((clean, _)) => Some(clean),
                Err(msg) => {
                    app.view.account.error_message = Some(msg.to_string());
                    return;
                }
            }
        };
        let disp_raw = app.view.account.display_name.trim().to_string();
        let display_name = (!disp_raw.is_empty()).then_some(disp_raw);
        app.view.account.server_url = url.clone();
        let _ = app.session.set_server_url_preference(&url);
        app.flush_web_storage(true);
        let action = crate::e2ee_modal::PendingEncryptionChoiceAction::Register {
            server_url: url,
            email,
            username,
            password: zeroize::Zeroizing::new(app.view.account.password.clone()),
            display_name,
            device_name: app.session.device_name().to_string(),
        };
        app.view.account.clear_pending_unsynced_switch();
        app.view.account.error_message = None;
        crate::e2ee_modal::open_encryption_mode_choice_modal(app, action);
        return;
    }
    let (url, _, cmd) = match validate_and_build_auth_form_command(app) {
        Ok(parts) => parts,
        Err(msg) => {
            app.view.account.status_message = None;
            app.view.account.error_message = Some(msg);
            return;
        }
    };
    app.view.account.server_url = url.clone();
    let _ = app.session.set_server_url_preference(&url);
    app.view.account.clear_pending_unsynced_switch();
    app.view.account.auth_busy = true;
    app.view.account.error_message = None;
    app.view.account.status_message = Some("Contacting Paper Craft Sync...".to_string());

    if !crate::sync_worker::dispatch_command(app, Some(ctx), cmd) {
        app.view.account.auth_busy = false;
        app.view.account.status_message = None;
        app.view.account.error_message =
            Some("Background network worker is unavailable.".to_string());
    }
}

fn validate_and_build_password_reset(
    app: &PaperCraftApp,
) -> Result<(String, String, SyncWorkerCommand), String> {
    let url = ensure_server_configured_url(app)?;
    let identifier = app
        .view
        .account
        .password_reset
        .identifier
        .trim()
        .to_string();
    let (clean_id, _) = normalize_email(&identifier)
        .map_err(|_| "Enter a valid email address to recover your account.".to_string())?;
    let code = app
        .view
        .account
        .password_reset
        .recovery_code
        .trim()
        .to_string();
    if code.is_empty() {
        return Err("Enter the temporary recovery code generated on the server.".to_string());
    }
    validate_password(&app.view.account.password_reset.new_password).map_err(|e| e.to_string())?;
    if app.view.account.password_reset.new_password
        != app.view.account.password_reset.confirm_password
    {
        return Err("New password and confirmation do not match.".to_string());
    }
    if app.view.account.password_reset.new_password == code {
        return Err("New password must be different from the temporary recovery code.".to_string());
    }
    let cmd = SyncWorkerCommand::CompletePasswordReset {
        session_generation: app.sync_worker.current_session_generation(),
        server_url: url.clone(),
        identifier: clean_id.clone(),
        recovery_code: code,
        new_password: app.view.account.password_reset.new_password.clone(),
        device_name: app.session.device_name().to_string(),
    };
    Ok((url, clean_id, cmd))
}

fn submit_complete_password_reset(app: &mut PaperCraftApp, ctx: &egui::Context) {
    let (url, clean_id, _) = match validate_and_build_password_reset(app) {
        Ok(parts) => parts,
        Err(msg) => {
            app.view.account.status_message = None;
            app.view.account.error_message = Some(msg);
            return;
        }
    };
    if let Some((outgoing_label, pending_count)) =
        should_warn_unsynced_cloud_switch(app, &url, None, Some(&clean_id))
    {
        app.view.account.error_message = None;
        app.view.account.pending_unsynced_switch = Some(PendingUnsyncedSwitch {
            outgoing_label,
            pending_count,
            target_label: clean_id,
            target: PendingUnsyncedSwitchTarget::PasswordReset,
        });
        return;
    }
    dispatch_password_reset_now(app, ctx);
}

fn dispatch_password_reset_now(app: &mut PaperCraftApp, ctx: &egui::Context) {
    let (url, _, cmd) = match validate_and_build_password_reset(app) {
        Ok(parts) => parts,
        Err(msg) => {
            app.view.account.status_message = None;
            app.view.account.error_message = Some(msg);
            return;
        }
    };
    app.view.account.server_url = url.clone();
    let _ = app.session.set_server_url_preference(&url);
    app.view.account.clear_pending_unsynced_switch();
    app.view.account.password_reset.busy = true;
    app.view.account.error_message = None;
    app.view.account.status_message =
        Some("Verifying recovery code and saving your new password...".to_string());

    if !crate::sync_worker::dispatch_command(app, Some(ctx), cmd) {
        app.view.account.password_reset.busy = false;
        app.view.account.status_message = None;
        app.view.account.error_message =
            Some("Background network worker is unavailable.".to_string());
    }
}

fn submit_update_profile(app: &mut PaperCraftApp, ctx: &egui::Context) {
    let Some(session) = app.session.active_account_session().cloned() else {
        app.view.account.error_message = Some("Sign in to a server account first.".to_string());
        return;
    };
    let (clean_username, _) = match normalize_username(&app.view.account.edit_username) {
        Ok(pair) => pair,
        Err(err) => {
            app.view.account.status_message = None;
            app.view.account.error_message = Some(err.to_string());
            return;
        }
    };
    let clean_display = sanitize_display_name(&app.view.account.edit_display_name, &clean_username);
    let username = (clean_username != session.user.username).then_some(clean_username);
    let display_name = (clean_display != session.user.display_name).then_some(clean_display);
    if username.is_none() && display_name.is_none() {
        app.view.account.status_message = Some("No profile changes to save.".to_string());
        return;
    }

    app.view.account.profile_save_busy = true;
    app.view.account.error_message = None;
    let cmd = SyncWorkerCommand::UpdateProfile {
        session_generation: app.sync_worker.current_session_generation(),
        session,
        username,
        display_name,
    };
    if !crate::sync_worker::dispatch_command(app, Some(ctx), cmd) {
        app.view.account.profile_save_busy = false;
        app.view.account.error_message =
            Some("Background network worker is unavailable.".to_string());
    }
}

fn submit_change_password(app: &mut PaperCraftApp, ctx: &egui::Context) {
    let Some(session) = app.session.active_account_session().cloned() else {
        app.view.account.error_message = Some("Sign in to a server account first.".to_string());
        return;
    };
    if app.view.account.current_password_draft.is_empty() {
        app.view.account.status_message = None;
        app.view.account.error_message =
            Some("Enter your current password to confirm.".to_string());
        return;
    }
    if let Err(err) = validate_password(&app.view.account.new_password_draft) {
        app.view.account.status_message = None;
        app.view.account.error_message = Some(err.to_string());
        return;
    }
    if app.view.account.new_password_draft != app.view.account.confirm_new_password_draft {
        app.view.account.status_message = None;
        app.view.account.error_message =
            Some("New password and confirmation do not match.".to_string());
        return;
    }
    if app.view.account.new_password_draft == app.view.account.current_password_draft {
        app.view.account.status_message = None;
        app.view.account.error_message =
            Some("New password must be different from your current password.".to_string());
        return;
    }

    app.view.account.change_password_busy = true;
    app.view.account.error_message = None;
    let is_e2ee = app.session.active_encryption_mode().is_end_to_end();
    let key_ctx = is_e2ee
        .then(|| app.session.active_account_key_context())
        .flatten();
    let existing_bundle = is_e2ee
        .then(|| app.session.active_e2ee_key_bundle().cloned())
        .flatten();
    let cmd = SyncWorkerCommand::ChangePassword {
        session_generation: app.sync_worker.current_session_generation(),
        session,
        current_password: app.view.account.current_password_draft.clone(),
        new_password: app.view.account.new_password_draft.clone(),
        key_ctx,
        existing_bundle,
    };
    if !crate::sync_worker::dispatch_command(app, Some(ctx), cmd) {
        app.view.account.change_password_busy = false;
        app.view.account.error_message =
            Some("Background network worker is unavailable.".to_string());
    }
}

fn build_sign_in_command(
    session_generation: u64,
    server_url: &str,
    identifier_raw: &str,
    password: String,
    device_name: String,
) -> Result<SyncWorkerCommand, String> {
    let trimmed = identifier_raw.trim();
    if !trimmed.contains('@') {
        return Err("Sign in with your email address (usernames are not accepted).".to_string());
    }
    let (_, email) = normalize_email(trimmed).map_err(|e| e.to_string())?;
    Ok(SyncWorkerCommand::Login {
        session_generation,
        server_url: server_url.to_string(),
        identifier: email,
        password,
        device_name,
    })
}

fn submit_change_email(app: &mut PaperCraftApp, ctx: &egui::Context) {
    let Some(session) = app.session.active_account_session().cloned() else {
        app.view.account.error_message = Some("Sign in to a server account first.".to_string());
        return;
    };
    let (new_email, _) = match normalize_email(&app.view.account.new_email_draft) {
        Ok(pair) => pair,
        Err(err) => {
            app.view.account.error_message = Some(err.to_string());
            return;
        }
    };
    if app.view.account.change_email_password.is_empty() {
        app.view.account.error_message =
            Some("Enter your current password to confirm.".to_string());
        return;
    }

    app.view.account.change_email_busy = true;
    app.view.account.error_message = None;
    let cmd = SyncWorkerCommand::ChangeEmail {
        session_generation: app.sync_worker.current_session_generation(),
        session,
        new_email,
        current_password: app.view.account.change_email_password.clone(),
    };
    if !crate::sync_worker::dispatch_command(app, Some(ctx), cmd) {
        app.view.account.change_email_busy = false;
        app.view.account.error_message =
            Some("Background network worker is unavailable.".to_string());
    }
}

enum FieldHint {
    Muted(&'static str),
    Success(&'static str),
    Warning(String),
}

fn draw_field_label_row(ui: &mut egui::Ui, label: &str, hint: FieldHint, t: &Tokens) {
    let (hint_text, hint_color) = match hint {
        FieldHint::Muted(s) => (s.to_string(), t.text_muted),
        FieldHint::Success(s) => (s.to_string(), t.success_fg),
        FieldHint::Warning(s) => (s, t.warning_fg),
    };
    let label_w = ui
        .painter()
        .layout_no_wrap(label.to_string(), egui::FontId::proportional(11.5), t.text)
        .size()
        .x;
    let hint_w = ui
        .painter()
        .layout_no_wrap(
            hint_text.clone(),
            egui::FontId::proportional(10.5),
            hint_color,
        )
        .size()
        .x;
    if label_w + hint_w + 12.0 > ui.available_width() {
        ui.add(egui::Label::new(egui::RichText::new(label).size(12.5).color(t.text)).wrap());
        ui.add(
            egui::Label::new(egui::RichText::new(hint_text).size(11.5).color(hint_color)).wrap(),
        );
    } else {
        ui.horizontal_top(|ui| {
            ui.label(egui::RichText::new(label).size(12.5).color(t.text));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                ui.label(egui::RichText::new(hint_text).size(11.5).color(hint_color));
            });
        });
    }
}

enum InputTrailing {
    None,
    GreenCheck(&'static str),
    Icon(Icon, Color32, &'static str),
}

enum OwnedInputTrailing {
    None,
    GreenCheck(String),
    Checking(&'static str),
    Icon(Icon, Color32, String),
}

impl From<InputTrailing> for OwnedInputTrailing {
    fn from(value: InputTrailing) -> Self {
        match value {
            InputTrailing::None => Self::None,
            InputTrailing::GreenCheck(tip) => Self::GreenCheck(tip.to_string()),
            InputTrailing::Icon(icon, color, tip) => Self::Icon(icon, color, tip.to_string()),
        }
    }
}

impl From<OwnedInputTrailing> for crate::form_input::FormInputTrailing {
    fn from(value: OwnedInputTrailing) -> Self {
        match value {
            OwnedInputTrailing::None => Self::None,
            OwnedInputTrailing::GreenCheck(tip) => Self::GreenCheck(tip),
            OwnedInputTrailing::Checking(tip) => Self::Checking(tip),
            OwnedInputTrailing::Icon(icon, color, tip) => Self::Icon(icon, color, tip),
        }
    }
}

struct InputFieldSpec<'a> {
    id_salt: &'a str,
    width: f32,
    hint: &'a str,
    border_color: Option<Color32>,
    trailing: InputTrailing,
}

struct InputBoxOutcome {
    changed: bool,
    enter_pressed: bool,
    lost_focus: bool,
}

fn account_input_id(ui: &egui::Ui, id_salt: &str) -> egui::Id {
    egui::Id::unique(("papercraft_account_input", ui.layer_id().id, id_salt))
}

struct ManualInputOutcome {
    edit_id: egui::Id,
    outcome: InputBoxOutcome,
    paste_blocked: bool,
}

#[allow(clippy::too_many_arguments)]
fn draw_text_input_owned(
    ui: &mut egui::Ui,
    id_salt: &str,
    width: f32,
    hint: &str,
    leading_icon: Option<Icon>,
    border_override: Option<Color32>,
    trailing: OwnedInputTrailing,
    value: &mut String,
    allow_clipboard: bool,
    t: &Tokens,
) -> ManualInputOutcome {
    let edit_id = account_input_id(ui, id_salt);
    let out = crate::form_input::draw_text_input(
        ui,
        crate::form_input::FormInputSpec::standard(edit_id, width, hint)
            .leading_icon(leading_icon)
            .border_override(border_override)
            .trailing(trailing.into())
            .allow_clipboard(allow_clipboard),
        value,
        t,
    );
    ManualInputOutcome {
        edit_id,
        outcome: InputBoxOutcome {
            changed: out.changed,
            enter_pressed: out.enter_pressed,
            lost_focus: out.lost_focus,
        },
        paste_blocked: out.paste_blocked,
    }
}

fn draw_text_input_inner(
    ui: &mut egui::Ui,
    spec: InputFieldSpec<'_>,
    value: &mut String,
    allow_clipboard: bool,
    t: &Tokens,
) -> ManualInputOutcome {
    draw_text_input_owned(
        ui,
        spec.id_salt,
        spec.width,
        spec.hint,
        None,
        spec.border_color,
        spec.trailing.into(),
        value,
        allow_clipboard,
        t,
    )
}

#[allow(clippy::too_many_arguments)]
fn draw_modal_text_input(
    ui: &mut egui::Ui,
    id_salt: &str,
    width: f32,
    hint: &str,
    leading_icon: Option<Icon>,
    border_override: Option<Color32>,
    trailing: InputTrailing,
    value: &mut String,
    t: &Tokens,
) -> InputBoxOutcome {
    draw_text_input_owned(
        ui,
        id_salt,
        width,
        hint,
        leading_icon,
        border_override,
        trailing.into(),
        value,
        true,
        t,
    )
    .outcome
}

fn draw_text_input(
    ui: &mut egui::Ui,
    spec: InputFieldSpec<'_>,
    value: &mut String,
    t: &Tokens,
) -> InputBoxOutcome {
    draw_text_input_inner(ui, spec, value, true, t).outcome
}

fn draw_manual_confirm_input(
    ui: &mut egui::Ui,
    spec: InputFieldSpec<'_>,
    value: &mut String,
    t: &Tokens,
) -> ManualInputOutcome {
    draw_text_input_inner(ui, spec, value, false, t)
}

#[allow(clippy::too_many_arguments)]
fn draw_modal_password_input(
    ui: &mut egui::Ui,
    id_salt: &str,
    width: f32,
    hint: &str,
    leading_icon: Option<Icon>,
    password: &mut String,
    show_password: &mut bool,
    t: &Tokens,
) -> InputBoxOutcome {
    let edit_id = account_input_id(ui, id_salt);
    let out = crate::form_input::draw_password_input(
        ui,
        crate::form_input::FormInputSpec::standard(edit_id, width, hint).leading_icon(leading_icon),
        password,
        show_password,
        t,
    );
    InputBoxOutcome {
        changed: out.changed,
        enter_pressed: out.enter_pressed,
        lost_focus: out.lost_focus,
    }
}

fn draw_password_input(
    ui: &mut egui::Ui,
    id_salt: &str,
    width: f32,
    password: &mut String,
    show_password: &mut bool,
    t: &Tokens,
) -> InputBoxOutcome {
    draw_modal_password_input(
        ui,
        id_salt,
        width,
        "Minimum 8 characters",
        Some(Icon::Lock),
        password,
        show_password,
        t,
    )
}

fn step_auto_server_url_probe(
    app: &mut PaperCraftApp,
    ctx: &egui::Context,
    changed: bool,
    lost_focus: bool,
) {
    let now_s = ctx.input(|i| i.time);
    let trimmed = app.view.account.server_url.trim().to_string();

    if changed {
        app.view.account.invalidate_probe_if_url_changed();
        app.view.account.error_message = None;
        if trimmed.is_empty() {
            app.view.account.clear_url_probe_debounce();
            app.view.account.probe = ServerProbeState::Untested;
            return;
        }
        let deadline_s = if now_s.is_finite() {
            now_s + SERVER_URL_PROBE_DEBOUNCE_S
        } else {
            0.0
        };
        app.view.account.url_probe_debounce_url = Some(trimmed);
        app.view.account.url_probe_debounce_deadline_s = Some(deadline_s);
        ctx.request_repaint_after(std::time::Duration::from_millis(470));
        return;
    }

    if lost_focus && app.view.account.url_probe_debounce_url.is_some() {
        app.view.account.url_probe_debounce_deadline_s = Some(now_s);
    }

    let (Some(pending_url), Some(deadline_s)) = (
        app.view.account.url_probe_debounce_url.clone(),
        app.view.account.url_probe_debounce_deadline_s,
    ) else {
        return;
    };

    if now_s.is_finite() && deadline_s.is_finite() && now_s < deadline_s {
        let remaining_ms = ((deadline_s - now_s) * 1000.0).ceil().clamp(16.0, 500.0) as u64;
        ctx.request_repaint_after(std::time::Duration::from_millis(remaining_ms));
        return;
    }

    app.view.account.url_probe_debounce_url = None;
    app.view.account.url_probe_debounce_deadline_s = None;
    if pending_url != trimmed || trimmed.is_empty() {
        return;
    }

    match normalize_server_url(&trimmed) {
        Ok(norm) => {
            let already_active = matches!(
                app.view.account.probe_for(&norm),
                ServerProbeState::Connected { .. } | ServerProbeState::Checking { .. }
            );
            if app.view.account.url_probe_last_auto_url.as_deref() == Some(norm.as_str())
                && already_active
            {
                return;
            }
            app.view.account.url_probe_last_auto_url = Some(norm.clone());
            let checking = ServerProbeState::Checking {
                server_url: norm.clone(),
            };
            app.view
                .account
                .server_probes
                .insert(norm.clone(), checking.clone());
            if urls_match(&app.view.account.server_url, &norm) {
                app.view.account.probe = checking;
            }
            if !crate::sync_worker::dispatch_command(
                app,
                Some(ctx),
                SyncWorkerCommand::TestConnection {
                    server_url: norm.clone(),
                },
            ) {
                app.view
                    .account
                    .mark_server_offline(&norm, "Background network worker is unavailable.");
            }
        }
        Err(err) => {
            app.view.account.url_probe_last_auto_url = None;
            app.view.account.probe = ServerProbeState::Failed {
                server_url: trimmed,
                message: err.to_string(),
            };
        }
    }
}

fn auto_probe_visual_state(
    app: &PaperCraftApp,
    allow_closed_reg_warning: bool,
    t: &Tokens,
) -> (Option<Color32>, OwnedInputTrailing) {
    let trimmed = app.view.account.server_url.trim();
    if trimmed.is_empty() {
        return (None, OwnedInputTrailing::None);
    }
    if app.view.account.url_probe_debounce_url.is_some() {
        return (
            None,
            OwnedInputTrailing::Checking("Verifying sync server..."),
        );
    }
    let probe = app.view.account.probe_for(trimmed);
    match &probe {
        ServerProbeState::Checking { .. } => (
            None,
            OwnedInputTrailing::Checking("Verifying sync server..."),
        ),
        ServerProbeState::Connected {
            version,
            registration_open,
            compatibility,
            ..
        } => {
            if compatibility.is_blocked() {
                let tip = compatibility
                    .user_message()
                    .unwrap_or_else(|| "Server version or protocol is incompatible.".to_string());
                (
                    Some(t.danger_border),
                    OwnedInputTrailing::Icon(Icon::AlertCircle, t.danger_fg, tip),
                )
            } else if compatibility.is_warning() {
                let tip = compatibility
                    .user_message()
                    .unwrap_or_else(|| "Server update recommended.".to_string());
                (
                    Some(t.warning_fg),
                    OwnedInputTrailing::Icon(Icon::AlertCircle, t.warning_fg, tip),
                )
            } else if allow_closed_reg_warning && !registration_open {
                (
                    Some(t.warning_fg),
                    OwnedInputTrailing::Icon(
                        Icon::AlertCircle,
                        t.warning_fg,
                        "Connected, but registration is closed on this server.".to_string(),
                    ),
                )
            } else {
                let ver_label = if version.trim().is_empty() {
                    "Connected".to_string()
                } else {
                    format!("Connected · Paper Craft Sync v{version}")
                };
                let reg_note = if *registration_open {
                    "Registration open"
                } else {
                    "Registration closed"
                };
                (
                    None,
                    OwnedInputTrailing::GreenCheck(format!("{ver_label} ({reg_note})")),
                )
            }
        }
        ServerProbeState::Failed { message, .. } => {
            let (border, trailing) = failed_probe_input_style(message, t);
            let owned = match trailing {
                InputTrailing::Icon(icon, color, _) => {
                    OwnedInputTrailing::Icon(icon, color, message.clone())
                }
                other => other.into(),
            };
            (border, owned)
        }
        ServerProbeState::Untested => (None, OwnedInputTrailing::None),
    }
}

fn render_auto_verified_server_url_field(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    id_salt: &str,
    width: f32,
    allow_closed_reg_warning: bool,
    t: &Tokens,
) -> InputBoxOutcome {
    let (border_override, trailing) = auto_probe_visual_state(app, allow_closed_reg_warning, t);
    let outcome = draw_text_input_owned(
        ui,
        id_salt,
        width,
        "https://sync.yourdomain.com",
        Some(Icon::Globe),
        border_override,
        trailing,
        &mut app.view.account.server_url,
        true,
        t,
    )
    .outcome;
    step_auto_server_url_probe(app, ui.ctx(), outcome.changed, outcome.lost_focus);
    outcome
}

pub(crate) fn fixed_secondary_button(
    ui: &mut egui::Ui,
    label: &str,
    width: f32,
    enabled: bool,
    t: &Tokens,
) -> egui::Response {
    fixed_secondary_button_rejectable(ui, label, width, enabled, false, None, t)
}

pub(crate) fn fixed_secondary_button_rejectable(
    ui: &mut egui::Ui,
    label: &str,
    width: f32,
    enabled: bool,
    allow_reject_click: bool,
    explicit_id: Option<egui::Id>,
    t: &Tokens,
) -> egui::Response {
    crate::modal::secondary_action_button_with_min_width(
        ui,
        label,
        width,
        enabled,
        allow_reject_click,
        explicit_id,
        t,
    )
}

pub(crate) fn draw_section_card(ui: &mut egui::Ui, t: &Tokens, body: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(t.panel_bg)
        .stroke(Stroke::new(1.0, t.surface_rim()))
        .corner_radius(CARD_RADIUS)
        .inner_margin(Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 0.0;
            body(ui);
        });
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AccountColumnTone {
    Local,
    Server,
    ServerOffline,
}

pub(crate) fn draw_account_column_card(
    ui: &mut egui::Ui,
    tone: AccountColumnTone,
    t: &Tokens,
    body: impl FnOnce(&mut egui::Ui),
) {
    let border = match tone {
        AccountColumnTone::Local => t.accent.gamma_multiply(0.35),
        AccountColumnTone::Server => t.success_border,
        AccountColumnTone::ServerOffline => t.surface_rim(),
    };
    egui::Frame::new()
        .fill(t.panel_bg)
        .stroke(Stroke::new(1.0, border))
        .corner_radius(CARD_RADIUS)
        .inner_margin(Margin::symmetric(14, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 0.0;
            body(ui);
        });
}

pub(crate) fn draw_column_header_badge(
    ui: &mut egui::Ui,
    tone: AccountColumnTone,
    _icon: Icon,
    t: &Tokens,
) {
    let (resolved_icon, fg, fill, stroke) = match tone {
        AccountColumnTone::Local => account_icon_and_colors(false, false, t),
        AccountColumnTone::Server => account_icon_and_colors(true, true, t),
        AccountColumnTone::ServerOffline => account_icon_and_colors(true, false, t),
    };
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(7), fill);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(7),
        Stroke::new(1.0, stroke),
        StrokeKind::Inside,
    );
    paint_icon(ui.painter(), rect.shrink(5.5), resolved_icon, fg);
}

pub(crate) fn draw_local_vs_server_split<S>(
    ui: &mut egui::Ui,
    state: &mut S,
    min_split_width: f32,
    gutter: f32,
    t: &Tokens,
    render_local: impl FnOnce(&mut S, &mut egui::Ui),
    render_server: impl FnOnce(&mut S, &mut egui::Ui),
) {
    let avail_w = ui.available_width();
    if avail_w >= min_split_width {
        let col_w = ((avail_w - gutter) * 0.5).floor().max(220.0);
        let row_resp = ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let left_resp = ui.allocate_ui_with_layout(
                Vec2::new(col_w, 0.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_width(col_w);
                    ui.set_max_width(col_w);
                    render_local(state, ui);
                },
            );
            let (div_rect, _) = ui.allocate_exact_size(Vec2::new(gutter, 1.0), Sense::hover());
            let right_resp = ui.allocate_ui_with_layout(
                Vec2::new(col_w, 0.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_width(col_w);
                    ui.set_max_width(col_w);
                    render_server(state, ui);
                },
            );
            (left_resp.response.rect, div_rect, right_resp.response.rect)
        });
        let (left_rect, div_rect, right_rect) = row_resp.inner;
        let top_y = left_rect.top().min(right_rect.top()) + 8.0;
        let bottom_y = left_rect.bottom().max(right_rect.bottom()) - 8.0;
        if bottom_y > top_y + 8.0 {
            ui.painter().vline(
                div_rect.center().x,
                top_y..=bottom_y,
                Stroke::new(1.0, t.hairline()),
            );
        }
    } else {
        render_local(state, ui);
        ui.add_space(10.0);
        render_server(state, ui);
    }
}

pub(crate) fn draw_hairline(ui: &mut egui::Ui, t: &Tokens) {
    let w = ui.available_width();
    let (sep_rect, _) = ui.allocate_exact_size(Vec2::new(w, 1.0), Sense::hover());
    ui.painter().hline(
        sep_rect.x_range(),
        sep_rect.center().y,
        Stroke::new(1.0, t.hairline()),
    );
}

pub(crate) fn render_auth_banners(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    let active_key = if let Some(ref err) = app.view.account.error_message {
        format!("err:{err}")
    } else if let Some(ref msg) = app.view.account.status_message {
        format!("msg:{msg}")
    } else {
        String::new()
    };
    let dt = crate::motion::sanitize_dt(ui.input(|i| i.stable_dt));
    if app.view.motion.account_banner.advance(active_key, dt) {
        ui.ctx().request_repaint();
    }
    let banner_opacity = app.view.motion.account_banner.opacity();

    if let Some(ref err) = app.view.account.error_message {
        ui.add_space(8.0);
        ui.scope(|ui| {
            ui.multiply_opacity(banner_opacity);
            draw_status_banner(ui, banner_tone_for_error(err), err, t);
        });
    } else if let Some(ref msg) = app.view.account.status_message {
        ui.add_space(8.0);
        let tone = if msg.starts_with("Server URL updated")
            || msg.starts_with("Account email updated")
            || msg.starts_with("Profile updated")
            || msg.starts_with("Local account renamed")
            || msg.starts_with("Account password updated")
            || msg.starts_with("Moved ")
            || msg.starts_with("Deleted local profile ")
            || msg.starts_with("Copied ")
        {
            BannerTone::Success
        } else {
            BannerTone::Info
        };
        ui.scope(|ui| {
            ui.multiply_opacity(banner_opacity);
            draw_status_banner(ui, tone, msg, t);
        });
    }
}

#[derive(Clone, Copy)]
pub(crate) enum BannerTone {
    Info,
    Success,
    Warning,
    Error,
}

pub(crate) fn draw_status_banner(ui: &mut egui::Ui, tone: BannerTone, text: &str, t: &Tokens) {
    let (bg, border, fg) = match tone {
        BannerTone::Info => (t.accent_soft, t.accent, t.text),
        BannerTone::Success => (t.success_bg, t.success_border, t.success_fg),
        BannerTone::Warning => (t.toolbar_bg, t.surface_rim(), t.warning_fg),
        BannerTone::Error => (t.danger_bg, t.danger_border, t.danger_fg),
    };
    egui::Frame::new()
        .fill(bg)
        .stroke(Stroke::new(1.0, border))
        .corner_radius(CornerRadius::same(7))
        .inner_margin(Margin::symmetric(10, 7))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 7.0;
                let (icon_rect, _) = ui.allocate_exact_size(Vec2::splat(15.0), Sense::hover());
                match tone {
                    BannerTone::Success => paint_green_check_badge(ui.painter(), icon_rect, t),
                    BannerTone::Info => {
                        paint_icon(ui.painter(), icon_rect, Icon::Info, t.accent_icon_fg())
                    }
                    BannerTone::Warning => {
                        paint_icon(ui.painter(), icon_rect, Icon::AlertCircle, t.warning_fg);
                    }
                    BannerTone::Error => {
                        paint_icon(ui.painter(), icon_rect, Icon::AlertCircle, t.danger_fg);
                    }
                }
                ui.add(egui::Label::new(egui::RichText::new(text).size(11.5).color(fg)).wrap());
            });
        });
}

pub(crate) enum PillIcon<'a> {
    None,
    Vector(Icon),
    GreenCheck(&'a Tokens),
}

pub(crate) struct PillStyle<'a> {
    pub(crate) fill: Color32,
    pub(crate) border: Color32,
    pub(crate) fg: Color32,
    pub(crate) icon: PillIcon<'a>,
}

pub(crate) fn draw_pill_badge(ui: &mut egui::Ui, style: PillStyle<'_>, label: &str) {
    egui::Frame::new()
        .fill(style.fill)
        .stroke(Stroke::new(1.0, style.border))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::symmetric(8, 3))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                match style.icon {
                    PillIcon::None => {}
                    PillIcon::Vector(icon) => {
                        let (ir, _) = ui.allocate_exact_size(Vec2::splat(13.0), Sense::hover());
                        paint_icon(ui.painter(), ir, icon, style.fg);
                    }
                    PillIcon::GreenCheck(t) => {
                        let (ir, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
                        paint_green_check_badge(ui.painter(), ir, t);
                    }
                }
                ui.label(crate::theme::ui_label_strong(label, 11.5, style.fg));
            });
        });
}

/// Fixed, theme-invariant `(fg, fill, border)` palette for sync status indicators so changing
/// studio themes or Infinite colors never washes out or recolors sync state.
pub(crate) const fn sync_status_colors(
    state: SyncConnectionState,
    dark_surface: bool,
) -> (Color32, Color32, Color32) {
    if dark_surface {
        match state {
            SyncConnectionState::SignedOut => (
                Color32::from_rgb(0xA3, 0xAC, 0xB9),
                Color32::from_rgb(0x27, 0x2B, 0x32),
                Color32::from_rgb(0x52, 0x5B, 0x6B),
            ),
            SyncConnectionState::Offline => (
                Color32::from_rgb(0xF5, 0x9E, 0x0B),
                Color32::from_rgb(0x2D, 0x22, 0x10),
                Color32::from_rgb(0x92, 0x63, 0x20),
            ),
            SyncConnectionState::Syncing => (
                Color32::from_rgb(0x38, 0xBD, 0xF8),
                Color32::from_rgb(0x13, 0x2B, 0x3A),
                Color32::from_rgb(0x2A, 0x6E, 0x94),
            ),
            SyncConnectionState::Synced => (
                Color32::from_rgb(0x3E, 0xD0, 0x76),
                Color32::from_rgb(0x14, 0x2B, 0x1E),
                Color32::from_rgb(0x31, 0x82, 0x53),
            ),
            SyncConnectionState::Error => (
                Color32::from_rgb(0xF0, 0x7A, 0x7A),
                Color32::from_rgb(0x2D, 0x1C, 0x20),
                Color32::from_rgb(0x96, 0x45, 0x4C),
            ),
        }
    } else {
        match state {
            SyncConnectionState::SignedOut => (
                Color32::from_rgb(0x5B, 0x62, 0x6E),
                Color32::from_rgb(0xF1, 0xF5, 0xF9),
                Color32::from_rgb(0xCB, 0xD5, 0xE1),
            ),
            SyncConnectionState::Offline => (
                Color32::from_rgb(0xB4, 0x53, 0x09),
                Color32::from_rgb(0xFE, 0xF3, 0xC7),
                Color32::from_rgb(0xF3, 0xC3, 0x63),
            ),
            SyncConnectionState::Syncing => (
                Color32::from_rgb(0x02, 0x84, 0xC7),
                Color32::from_rgb(0xE0, 0xF2, 0xFE),
                Color32::from_rgb(0x7D, 0xD3, 0xFC),
            ),
            SyncConnectionState::Synced => (
                Color32::from_rgb(0x15, 0x80, 0x3D),
                Color32::from_rgb(0xEC, 0xFD, 0xF3),
                Color32::from_rgb(0x86, 0xEF, 0xAC),
            ),
            SyncConnectionState::Error => (
                Color32::from_rgb(0xB4, 0x28, 0x28),
                Color32::from_rgb(0xFD, 0xF2, 0xF2),
                Color32::from_rgb(0xF3, 0xB2, 0xB2),
            ),
        }
    }
}

/// Paints a solid green circular status badge containing a crisp white checkmark.
pub(crate) fn paint_green_check_badge(painter: &egui::Painter, rect: Rect, t: &Tokens) {
    let radius = rect.width().min(rect.height()) * 0.5;
    let (green, _, _) = sync_status_colors(SyncConnectionState::Synced, t.is_dark);
    painter.circle_filled(rect.center(), radius, green);
    paint_icon(
        painter,
        rect.shrink(radius * 0.28),
        Icon::Check,
        Color32::WHITE,
    );
}

pub(crate) fn status_badge_style(
    state: SyncConnectionState,
    t: &Tokens,
) -> (&'static str, Color32) {
    let label = match state {
        SyncConnectionState::SignedOut => "Local Only",
        SyncConnectionState::Offline => "Offline",
        SyncConnectionState::Syncing => "Syncing",
        SyncConnectionState::Synced => "Synced",
        SyncConnectionState::Error => "Sync Issue",
    };
    let (fg, _, _) = sync_status_colors(state, t.is_dark);
    (label, fg)
}

/// Semantic `(fg, fill, border)` colors for top-bar sync icon buttons that keep server status
/// hues intact while guaranteeing clear button-background and border contrast on any header.
#[cfg(test)]
pub(crate) fn header_sync_button_colors(
    state: SyncConnectionState,
    t: &Tokens,
) -> (Color32, Color32, Color32) {
    if !t.is_dark {
        let (fg, fill, mut border) = sync_status_colors(state, false);
        if crate::theme::wcag_contrast(border, t.header_bg) < 1.8 {
            border = crate::motion::lerp_color(border, fg, 0.55);
        }
        return (fg, fill, border);
    }

    let (fg, base_fill, mut border) = sync_status_colors(state, true);
    let mut fill = base_fill;
    for lift in [0.22_f32, 0.18, 0.14, 0.10] {
        let candidate = crate::motion::lerp_color(base_fill, fg, lift);
        if crate::theme::wcag_contrast(fg, candidate) >= 4.5 {
            fill = candidate;
            break;
        }
    }
    if crate::theme::wcag_contrast(border, t.header_bg) < 2.2 {
        border = crate::motion::lerp_color(border, fg, 0.30);
    }
    (fg, fill, border)
}

/// High-contrast sync status dot color intended for top application headers.
pub(crate) fn header_status_dot_color(state: SyncConnectionState, t: &Tokens) -> Color32 {
    if t.is_dark {
        status_badge_style(state, t).1
    } else if crate::theme::wcag_contrast(Color32::WHITE, t.header_bg) >= 4.6 {
        match state {
            SyncConnectionState::SignedOut => t.header_fg_muted,
            SyncConnectionState::Offline => Color32::from_rgb(0xFB, 0xBF, 0x24),
            SyncConnectionState::Syncing => Color32::from_rgb(0x82, 0xCA, 0xF2),
            SyncConnectionState::Synced => Color32::from_rgb(0x4A, 0xDE, 0x80),
            SyncConnectionState::Error => Color32::from_rgb(0xF8, 0x71, 0x71),
        }
    } else {
        sync_status_colors(state, false).0
    }
}

/// Returns badge tooltip label and fixed semantic color tokens `(label, fg, fill, border)` for
/// per-notebook and per-folder sync indicators (independent of theme accent or Infinite tints).
pub(crate) fn notebook_status_badge_style(
    status: EntitySyncStatus,
    t: &Tokens,
) -> (&'static str, Color32, Color32, Color32) {
    let (label, state) = match status {
        EntitySyncStatus::LocalOnly => ("On device", SyncConnectionState::SignedOut),
        EntitySyncStatus::PendingPush => ("Pending sync", SyncConnectionState::Offline),
        EntitySyncStatus::Synced => ("Synced to server", SyncConnectionState::Synced),
        EntitySyncStatus::SyncError => ("Sync issue", SyncConnectionState::Error),
    };
    let (fg, fill, border) = sync_status_colors(state, t.is_dark);
    (label, fg, fill, border)
}

/// Returns the sync icon representing a notebook's sync state (slashed when sync is disabled).
#[cfg(test)]
pub(crate) const fn notebook_status_sync_icon(status: EntitySyncStatus) -> Icon {
    match status {
        EntitySyncStatus::LocalOnly => Icon::SyncOff,
        EntitySyncStatus::PendingPush | EntitySyncStatus::Synced | EntitySyncStatus::SyncError => {
            Icon::Sync
        }
    }
}

pub(crate) fn urls_match(a: &str, b: &str) -> bool {
    papercraft_sync::server_urls_equivalent(a, b)
}

pub(crate) const UNIFIED_ACCOUNT_MODAL_WIDTH: f32 = 780.0;
pub(crate) const UNIFIED_ACCOUNT_MODAL_HEIGHT: f32 = 612.0;
const UNIFIED_LEFT_RAIL_W: f32 = 248.0;
const UNIFIED_LEFT_RAIL_BRAND_BADGE_SIZE: f32 = 42.0;
const UNIFIED_LEFT_RAIL_BRAND_GAP: f32 = 10.0;
const UNIFIED_LEFT_RAIL_BRAND_FONT_SIZE: f32 = 22.0;
const UNIFIED_HEADER_H: f32 = 72.0;
const UNIFIED_FOOTER_H: f32 = 60.0;
const UNIFIED_CONTENT_PAD_X: f32 = 20.0;
const UNIFIED_CONTENT_PAD_Y: f32 = 14.0;

#[derive(Clone, Copy, Debug)]
struct UnifiedRailOption<'a> {
    icon: Icon,
    title: &'a str,
    subtitle: &'a str,
    selected: bool,
}

struct UnifiedModalOutcome {
    close_clicked: bool,
    close_btn_rect: Rect,
    body_rect: Rect,
    footer_rect: Rect,
}

impl Default for UnifiedModalOutcome {
    fn default() -> Self {
        Self {
            close_clicked: false,
            close_btn_rect: Rect::NOTHING,
            body_rect: Rect::NOTHING,
            footer_rect: Rect::NOTHING,
        }
    }
}

/// Renders the unified fixed-dimension split-pane modal for Add Account (Sign In / Create / Local)
/// and Edit Account (Profile / Security / Sync Server / Local Account / Sync to Server).
#[allow(clippy::too_many_arguments)]
pub(crate) fn show_unified_modal(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    active: crate::modal::ActiveModal,
    eased: f32,
    backdrop_eased: f32,
    interactive: bool,
    flow_opacity: f32,
    flow_offset_x: f32,
) -> crate::modal::ModalMetrics {
    use egui::emath::GuiRounding as _;

    app.install_rich_fonts_if_needed(ui.ctx());
    if std::mem::take(&mut app.view.account.profile_probe_pending) {
        if app.session.is_server_configured() {
            probe_all_known_servers(app, ui.ctx());
        } else if !app.view.account.server_url.trim().is_empty() {
            app.view.account.url_probe_debounce_url =
                Some(app.view.account.server_url.trim().to_string());
            app.view.account.url_probe_debounce_deadline_s = Some(ui.ctx().input(|i| i.time));
        }
    }

    let ctx = ui.ctx().clone();
    let t = Tokens::for_prefs(&app.session.prefs);
    let full_viewport = ctx.content_rect();
    let viewport = crate::safe_viewport_rect(app, &ctx);

    let narrow_vp = viewport.width() < 480.0;
    let short_vp = viewport.height() < 460.0;
    let h_gutter = if narrow_vp && viewport.width() < 440.0 {
        16.0
    } else {
        32.0
    };
    let max_dialog_w = if viewport.width() >= 300.0 {
        (viewport.width() - h_gutter).max(240.0)
    } else {
        viewport.width().max(120.0)
    };
    let dialog_width = UNIFIED_ACCOUNT_MODAL_WIDTH.min(max_dialog_w).floor_ui();

    let outer_v_pad = if short_vp {
        16.0
    } else if viewport.height() < 640.0 {
        28.0
    } else {
        60.0
    };
    let safe_vp_h = if viewport.height().is_finite() {
        viewport.height().max(120.0)
    } else {
        480.0
    };
    let max_dialog_h = (safe_vp_h - outer_v_pad)
        .max(120.0)
        .min(safe_vp_h)
        .floor_ui();
    let dialog_height = UNIFIED_ACCOUNT_MODAL_HEIGHT.min(max_dialog_h).floor_ui();
    let inner_w = (dialog_width - 2.0).max(160.0).floor_ui();
    let inner_h = (dialog_height - 2.0).max(160.0).floor_ui();
    let non_ime_vp_h = (full_viewport.height() - app.view.safe_insets.top).max(viewport.height());
    let split_min_h = if app.view.safe_insets.ime_bottom > 0.5 && non_ime_vp_h >= 480.0 {
        260.0
    } else {
        420.0
    };
    let split_layout = dialog_width >= 640.0 && dialog_height >= split_min_h;

    let tag = active.id_tag();
    let backdrop_id = ui.make_persistent_id("papercraft_modal_backdrop");
    let modal_id = ui.make_persistent_id(("papercraft_modal_surface", tag));

    let backdrop_resp = egui::Area::new(backdrop_id)
        .order(egui::Order::Middle)
        .fixed_pos(full_viewport.min)
        .fade_in(false)
        .interactable(interactive)
        .show(&ctx, |ui| {
            let (_rect, resp) = ui.allocate_exact_size(full_viewport.size(), Sense::click());
            let backdrop_alpha = crate::motion::backdrop_max_alpha(t.is_dark);
            ui.painter().rect_filled(
                full_viewport,
                0.0,
                Color32::from_black_alpha(backdrop_alpha).gamma_multiply(backdrop_eased),
            );
            resp
        })
        .inner;

    let modal_frame = crate::squircle::SquircleFrame::new()
        .fill(t.field_bg)
        .stroke(Stroke::new(1.0, t.surface_rim()))
        .corner_radius(18)
        .inner_margin(Margin::ZERO)
        .shadow(t.modal_shadow());

    let settle_offset = egui::vec2(
        0.0,
        ((1.0 - eased) * crate::motion::MODAL_SETTLE_OFFSET_Y).round_ui(),
    );
    let allow_close = crate::modal::is_modal_closable(app, active);

    let mut outcome = UnifiedModalOutcome::default();
    let modal_resp = egui::Area::new(modal_id)
        .order(egui::Order::Foreground)
        .anchor(egui::Align2::CENTER_CENTER, settle_offset)
        .default_size(Vec2::new(dialog_width, dialog_height))
        .constrain_to(viewport)
        .fade_in(false)
        .interactable(interactive)
        .show(&ctx, |ui| {
            ui.multiply_opacity(eased);
            modal_frame.show(ui, |ui| {
                ui.set_min_size(Vec2::new(inner_w, inner_h));
                ui.set_max_size(Vec2::new(inner_w, inner_h));
                ui.spacing_mut().item_spacing = Vec2::ZERO;

                outcome = if split_layout {
                    draw_unified_split_layout(
                        app,
                        ui,
                        active,
                        inner_w,
                        inner_h,
                        allow_close,
                        flow_opacity,
                        flow_offset_x,
                        &t,
                    )
                } else {
                    draw_unified_compact_layout(
                        app,
                        ui,
                        active,
                        inner_w,
                        inner_h,
                        allow_close,
                        flow_opacity,
                        flow_offset_x,
                        &t,
                    )
                };
            });
        });

    let modal_rect = modal_resp.response.rect;
    #[cfg(test)]
    ctx.data_mut(|d| {
        d.insert_temp(
            egui::Id::unique(("papercraft_test_modal_rect", tag)),
            modal_rect,
        );
    });

    if interactive {
        let pointer_in_modal = backdrop_resp
            .interact_pointer_pos()
            .is_some_and(|pos| modal_rect.contains(pos));
        if crate::modal::allow_backdrop_dismiss(app, active)
            && backdrop_resp.clicked()
            && !pointer_in_modal
        {
            outcome.close_clicked = true;
        }
        if outcome.close_clicked {
            crate::modal::close(app);
        }
    }

    crate::modal::ModalMetrics {
        modal_rect,
        close_btn_rect: outcome.close_btn_rect,
        body_rect: outcome.body_rect,
        footer_rect: outcome.footer_rect,
        inner_margin: if split_layout {
            UNIFIED_CONTENT_PAD_X + 1.0
        } else {
            15.0
        },
    }
}

fn unified_rail_context(app: &PaperCraftApp) -> (String, String) {
    match app.view.account.modal_mode {
        AccountModalMode::Add => (
            "Add Account".to_string(),
            "Choose where your notebooks are stored and synced.".to_string(),
        ),
        AccountModalMode::Edit => {
            if app.session.is_signed_in() {
                let summary = app.session.sync_status_summary();
                let name = summary
                    .display_name
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                    .or(summary.username.as_deref())
                    .unwrap_or("Server Account")
                    .to_string();
                let sub = summary
                    .username
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                    .map(|u| format!("@{u}"))
                    .or(summary.email)
                    .unwrap_or_else(|| "Synced account".to_string());
                (format!("Manage {name}"), sub)
            } else {
                let nick = app
                    .session
                    .active_local_profile()
                    .map(|p| p.nickname.clone())
                    .unwrap_or_else(|| "Local Account".to_string());
                (
                    format!("Manage {nick}"),
                    "Offline account on this device.".to_string(),
                )
            }
        }
    }
}

fn unified_right_header(app: &PaperCraftApp) -> (&'static str, &'static str) {
    match app.view.account.modal_mode {
        AccountModalMode::Add => match app.view.account.add_account_mode {
            AddAccountMode::Server => {
                if app.view.account.password_reset.active {
                    (
                        "Reset Password",
                        "Enter the recovery code from your server and set a new password.",
                    )
                } else {
                    ("Sync Server", "Connect to your self-hosted sync server.")
                }
            }
            AddAccountMode::Local => (
                "Local Account",
                "Offline workspace stored only on this device.",
            ),
        },
        AccountModalMode::Edit => {
            if app.session.is_signed_in() {
                match app.view.account.edit_server_section {
                    EditServerSection::Profile => (
                        "Profile Details",
                        "Update your name, @username, and sign-in email.",
                    ),
                    EditServerSection::Security => (
                        "Security & Privacy",
                        "Change your password and review account encryption.",
                    ),
                    EditServerSection::SyncServer => (
                        "Sync Server",
                        "Monitor connection status, server address, and session.",
                    ),
                }
            } else {
                match app.view.account.edit_local_section {
                    EditLocalSection::LocalProfile => (
                        "Local Account",
                        "Rename this offline account or inspect its workspace.",
                    ),
                    EditLocalSection::SyncToServer => (
                        "Sync to Server",
                        "Upload local notebooks to a new server account.",
                    ),
                }
            }
        }
    }
}

fn paint_selected_check_circle(painter: &egui::Painter, rect: Rect, t: &Tokens) {
    let radius = rect.width().min(rect.height()) * 0.5;
    painter.circle_filled(rect.center(), radius, t.accent);
    paint_icon(
        painter,
        rect.shrink(radius * 0.34),
        Icon::Check,
        t.on_accent,
    );
}

fn draw_rail_option_card(
    ui: &mut egui::Ui,
    id_salt: impl egui::AsIdSalt,
    width: f32,
    opt: UnifiedRailOption<'_>,
    t: &Tokens,
) -> egui::Response {
    let id = ui.make_persistent_id(id_salt);
    let card_h = 62.0_f32;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width.max(120.0), card_h), Sense::click());
    if ui.is_rect_visible(rect) {
        let sel_t = crate::motion::hover_factor(ui.ctx(), id.with("sel"), opt.selected);
        let hov_t =
            crate::motion::hover_factor(ui.ctx(), id.with("hov"), resp.hovered() && !opt.selected);
        let prs_t =
            crate::motion::press_factor(ui.ctx(), id.with("prs"), resp.is_pointer_button_down_on());
        let idle_fill = crate::motion::lerp_color(t.field_bg, t.toolbar_bg, hov_t * 0.55);
        let sel_fill = if t.is_dark {
            crate::motion::lerp_color(t.panel_bg, t.accent_soft, 0.85)
        } else {
            crate::motion::lerp_color(t.field_bg, t.accent_soft, 0.55)
        };
        let fill = crate::motion::lerp_color(idle_fill, sel_fill, sel_t);
        let idle_border =
            crate::motion::lerp_color(t.surface_rim(), t.control_border(), hov_t * 0.85);
        let border = crate::motion::lerp_color(idle_border, t.accent, sel_t);
        let stroke_w = crate::motion::lerp_f32(1.0, 1.35, sel_t);
        let paint_rect = rect.shrink(0.5 * prs_t);

        crate::squircle::paint_squircle_surface(
            ui.painter(),
            paint_rect,
            crate::squircle::SquircleSurface {
                fill,
                stroke: Stroke::new(stroke_w, border),
                corner_radius: 12,
                shadow: (sel_t > 0.05).then(|| t.button_shadow(sel_t * 0.6)),
            },
        );
        if resp.has_focus() {
            crate::squircle::paint_squircle_stroke(
                ui.painter(),
                paint_rect.expand(1.5),
                13.0,
                Stroke::new(2.0, t.focus_ring_color()),
            );
        }

        let icon_tile_sz = 34.0_f32;
        let icon_tile = Rect::from_min_size(
            egui::pos2(
                paint_rect.left() + 12.0,
                paint_rect.center().y - icon_tile_sz * 0.5,
            ),
            Vec2::splat(icon_tile_sz),
        );
        let tile_bg = crate::motion::lerp_color(t.segmented_track_bg(), t.accent_soft, sel_t);
        let tile_fg = crate::motion::lerp_color(t.icon_fg_muted, t.accent_icon_fg(), sel_t);
        crate::squircle::paint_squircle_surface(
            ui.painter(),
            icon_tile,
            crate::squircle::SquircleSurface {
                fill: tile_bg,
                stroke: Stroke::NONE,
                corner_radius: 9,
                shadow: None,
            },
        );
        paint_icon(ui.painter(), icon_tile.shrink(8.0), opt.icon, tile_fg);

        let check_reserve = if opt.selected { 28.0 } else { 10.0 };
        let text_left = icon_tile.right() + 10.0;
        let text_max_w = (paint_rect.right() - text_left - check_reserve).max(40.0);
        let title_galley = ui.painter().layout(
            opt.title.to_string(),
            crate::theme::ui_bold_font(13.0),
            t.text,
            text_max_w,
        );
        let sub_galley = ui.painter().layout(
            opt.subtitle.to_string(),
            crate::theme::ui_regular_font(11.0),
            t.text_muted,
            text_max_w,
        );
        let title_h = title_galley.size().y;
        let total_text_h = title_h + 2.0 + sub_galley.size().y;
        let text_top =
            egui::emath::GuiRounding::round_ui(paint_rect.center().y - total_text_h * 0.5);
        ui.painter()
            .galley(egui::pos2(text_left, text_top), title_galley, t.text);
        let sub_y = egui::emath::GuiRounding::round_ui(text_top + title_h + 2.0);
        ui.painter()
            .galley(egui::pos2(text_left, sub_y), sub_galley, t.text_muted);

        if opt.selected {
            let check_rect = Rect::from_center_size(
                egui::pos2(paint_rect.right() - 18.0, paint_rect.center().y),
                Vec2::splat(19.0),
            );
            paint_selected_check_circle(ui.painter(), check_rect, t);
        }
    }
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::RadioButton, true, opt.title));
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn draw_unified_left_rail(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    rail_w: f32,
    rail_h: f32,
    t: &Tokens,
) {
    let pad_x = 18.0_f32;
    let pad_y = 20.0_f32;
    let content_w = (rail_w - pad_x * 2.0).max(120.0);
    let inner_rect = Rect::from_min_size(
        ui.max_rect().min + Vec2::new(pad_x, pad_y),
        Vec2::new(content_w, (rail_h - pad_y * 2.0).max(100.0)),
    );
    let mut rail_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(inner_rect)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    rail_ui.set_width(content_w);
    rail_ui.spacing_mut().item_spacing = Vec2::ZERO;

    // Brand Identity (PaperCraft logo badge + contrast-safe wordmark)
    rail_ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = UNIFIED_LEFT_RAIL_BRAND_GAP;
        let (badge_rect, _) = ui.allocate_exact_size(
            Vec2::splat(UNIFIED_LEFT_RAIL_BRAND_BADGE_SIZE),
            Sense::hover(),
        );
        crate::home::paint_brand_logo_badge(ui.painter(), ui.ctx(), badge_rect, t);
        ui.add(
            egui::Label::new(crate::theme::brand_wordmark_on_surface_job(
                UNIFIED_LEFT_RAIL_BRAND_FONT_SIZE,
                t.panel_bg,
                t,
            ))
            .wrap_mode(egui::TextWrapMode::Extend)
            .selectable(false),
        );
    });

    // Align the rail context heading with the top of the right-pane body area.
    rail_ui.add_space(24.0);
    let (ctx_title, ctx_sub) = unified_rail_context(app);
    rail_ui.add(
        egui::Label::new(crate::theme::ui_heading(&ctx_title, 15.5, t.text))
            .truncate()
            .selectable(false),
    );
    rail_ui.add_space(3.0);
    rail_ui.add(
        egui::Label::new(crate::theme::ui_label(&ctx_sub, 12.0, t.text_muted))
            .wrap()
            .selectable(false),
    );

    rail_ui.add_space(18.0);
    let busy = app.view.account.auth_busy
        || app.view.account.password_reset.busy
        || app.view.account.convert_busy;
    let mut draw_rail_cards = |ui: &mut egui::Ui| {
        ui.add_enabled_ui(!busy, |ui| match app.view.account.modal_mode {
            AccountModalMode::Add => {
                if draw_rail_option_card(
                    ui,
                    "unified_rail_add_server",
                    content_w,
                    UnifiedRailOption {
                        icon: Icon::Server,
                        title: "Sync Server",
                        subtitle: "Self-hosted sync server",
                        selected: app.view.account.add_account_mode == AddAccountMode::Server,
                    },
                    t,
                )
                .clicked()
                    && app.view.account.add_account_mode != AddAccountMode::Server
                {
                    app.view.account.add_account_mode = AddAccountMode::Server;
                    app.view.account.error_message = None;
                    app.view.account.status_message = None;
                    app.view.account.select_local_error = None;
                }
                ui.add_space(10.0);
                if draw_rail_option_card(
                    ui,
                    "unified_rail_add_local",
                    content_w,
                    UnifiedRailOption {
                        icon: Icon::FolderLaptop,
                        title: "Local Account",
                        subtitle: "Offline only on this device",
                        selected: app.view.account.add_account_mode == AddAccountMode::Local,
                    },
                    t,
                )
                .clicked()
                    && app.view.account.add_account_mode != AddAccountMode::Local
                {
                    app.view.account.add_account_mode = AddAccountMode::Local;
                    app.view.account.error_message = None;
                    app.view.account.status_message = None;
                    app.view.account.select_local_error = None;
                    app.view.account.select_local_focus_pending = true;
                }
            }
            AccountModalMode::Edit => {
                if app.session.is_signed_in() {
                    let items = [
                        (
                            EditServerSection::Profile,
                            "unified_rail_edit_profile",
                            Icon::Account,
                            "Profile",
                            "Name, @username & email",
                        ),
                        (
                            EditServerSection::Security,
                            "unified_rail_edit_security",
                            Icon::Lock,
                            "Security",
                            "Password & encryption",
                        ),
                        (
                            EditServerSection::SyncServer,
                            "unified_rail_edit_sync",
                            Icon::Server,
                            "Sync Server",
                            "URL, status & session",
                        ),
                    ];
                    for (idx, (section, salt, icon, title, sub)) in items.into_iter().enumerate() {
                        if idx > 0 {
                            ui.add_space(10.0);
                        }
                        if draw_rail_option_card(
                            ui,
                            salt,
                            content_w,
                            UnifiedRailOption {
                                icon,
                                title,
                                subtitle: sub,
                                selected: app.view.account.edit_server_section == section,
                            },
                            t,
                        )
                        .clicked()
                            && app.view.account.edit_server_section != section
                        {
                            app.view.account.edit_server_section = section;
                            app.view.account.error_message = None;
                            app.view.account.status_message = None;
                            app.view.account.clear_pending_forget_server();
                        }
                    }
                } else {
                    let items = [
                        (
                            EditLocalSection::LocalProfile,
                            "unified_rail_local_profile",
                            Icon::FolderLaptop,
                            "Local Account",
                            "Nickname & workspace",
                        ),
                        (
                            EditLocalSection::SyncToServer,
                            "unified_rail_local_sync",
                            Icon::Sync,
                            "Sync to Server",
                            "Upload to a sync server",
                        ),
                    ];
                    for (idx, (section, salt, icon, title, sub)) in items.into_iter().enumerate() {
                        if idx > 0 {
                            ui.add_space(10.0);
                        }
                        if draw_rail_option_card(
                            ui,
                            salt,
                            content_w,
                            UnifiedRailOption {
                                icon,
                                title,
                                subtitle: sub,
                                selected: app.view.account.edit_local_section == section,
                            },
                            t,
                        )
                        .clicked()
                            && app.view.account.edit_local_section != section
                        {
                            app.view.account.edit_local_section = section;
                            app.view.account.error_message = None;
                            app.view.account.status_message = None;
                            app.view.account.convert_error = None;
                            if section == EditLocalSection::SyncToServer {
                                app.view.account.convert_focus_pending = true;
                            }
                        }
                    }
                }
            }
        });
    };
    if rail_h < 420.0 {
        let cards_max_h = (inner_rect.bottom() - rail_ui.cursor().top()).max(62.0);
        egui::ScrollArea::vertical()
            .id_salt("papercraft_unified_left_rail_scroll")
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .max_height(cards_max_h)
            .auto_shrink([false, true])
            .show(&mut rail_ui, draw_rail_cards);
    } else {
        draw_rail_cards(&mut rail_ui);
    }

    // Bottom privacy note pinned to the bottom of the left rail when vertical room permits.
    if rail_ui.cursor().top() + 46.0 <= inner_rect.bottom() {
        let note_rect = Rect::from_min_max(
            egui::pos2(
                inner_rect.left(),
                (inner_rect.bottom() - 40.0).max(inner_rect.top()),
            ),
            inner_rect.max,
        );
        let mut note_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(note_rect)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        note_ui.spacing_mut().item_spacing.x = 7.0;
        let (ir, _) = note_ui.allocate_exact_size(Vec2::splat(15.0), Sense::hover());
        paint_icon(note_ui.painter(), ir, Icon::ShieldKey, t.success_fg);
        note_ui.add(
            egui::Label::new(
                egui::RichText::new("Document paper, ink, and exports stay private in every mode.")
                    .size(11.0)
                    .color(t.text_muted),
            )
            .wrap()
            .selectable(false),
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_unified_split_layout(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    active: crate::modal::ActiveModal,
    inner_w: f32,
    inner_h: f32,
    allow_close: bool,
    flow_opacity: f32,
    flow_offset_x: f32,
    t: &Tokens,
) -> UnifiedModalOutcome {
    use egui::emath::GuiRounding as _;

    let left_w = UNIFIED_LEFT_RAIL_W.min(inner_w * 0.36).floor_ui();
    let right_w = (inner_w - left_w - 1.0).max(320.0).floor_ui();
    let (full_rect, _) = ui.allocate_exact_size(Vec2::new(inner_w, inner_h), Sense::hover());
    let left_rect = Rect::from_min_size(full_rect.min, Vec2::new(left_w, inner_h));
    let sep_x = left_rect.right();
    let right_rect = Rect::from_min_size(
        egui::pos2(sep_x + 1.0, full_rect.top()),
        Vec2::new(right_w, inner_h),
    );

    let p = ui.painter();
    p.rect_filled(
        left_rect,
        CornerRadius {
            nw: 17,
            sw: 17,
            ne: 0,
            se: 0,
        },
        t.panel_bg,
    );
    p.vline(
        sep_x + 0.5,
        full_rect.y_range(),
        Stroke::new(1.0, t.hairline()),
    );

    let mut left_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(left_rect)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    left_ui.set_clip_rect(left_rect.intersect(ui.clip_rect()));
    draw_unified_left_rail(app, &mut left_ui, left_w, inner_h, t);

    draw_unified_right_pane(
        app,
        ui,
        active,
        right_rect,
        allow_close,
        flow_opacity,
        flow_offset_x,
        t,
    )
}

#[allow(clippy::too_many_arguments)]
fn draw_unified_compact_layout(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    active: crate::modal::ActiveModal,
    inner_w: f32,
    inner_h: f32,
    allow_close: bool,
    flow_opacity: f32,
    flow_offset_x: f32,
    t: &Tokens,
) -> UnifiedModalOutcome {
    let (full_rect, _) = ui.allocate_exact_size(Vec2::new(inner_w, inner_h), Sense::hover());
    let top_h = 94.0_f32.min(inner_h * 0.36).max(88.0);
    let top_rect = Rect::from_min_size(full_rect.min, Vec2::new(inner_w, top_h));
    let mut top_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(top_rect.shrink2(Vec2::new(14.0, 10.0)))
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    top_ui.set_clip_rect(top_rect.intersect(ui.clip_rect()));
    top_ui.spacing_mut().item_spacing.y = 6.0;

    let mut close_clicked = false;
    let mut close_btn_rect = Rect::NOTHING;
    top_ui.horizontal(|ui| {
        let (badge_rect, _) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::hover());
        crate::home::paint_brand_logo_badge(ui.painter(), ui.ctx(), badge_rect, t);
        ui.add(
            egui::Label::new(crate::theme::brand_wordmark_on_surface_job(
                14.5, t.field_bg, t,
            ))
            .selectable(false),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
            if allow_close {
                let resp = crate::icons::icon_button(ui, Icon::Close, None, false, true, t)
                    .on_hover_text("Close dialog (Esc)");
                close_btn_rect = resp.rect;
                if resp.clicked() {
                    close_clicked = true;
                }
            }
        });
    });

    let busy = app.view.account.auth_busy
        || app.view.account.password_reset.busy
        || app.view.account.convert_busy;
    top_ui.add_enabled_ui(!busy, |top_ui| match app.view.account.modal_mode {
        AccountModalMode::Add => {
            let opts = [
                SwitchOption::new(
                    Some(Icon::Server),
                    Some("Sync Server"),
                    "Self-hosted server",
                    true,
                ),
                SwitchOption::new(
                    Some(Icon::FolderLaptop),
                    Some("Local Account"),
                    "Offline on this device",
                    true,
                ),
            ];
            let active_idx =
                usize::from(app.view.account.add_account_mode == AddAccountMode::Local);
            let (clicked, _) = segmented_switch(
                top_ui,
                "unified_compact_add_switch",
                &opts,
                Some(active_idx),
                SwitchLayout::EqualWidth,
                t,
            );
            if let Some(idx) = clicked {
                let next = if idx == 0 {
                    AddAccountMode::Server
                } else {
                    AddAccountMode::Local
                };
                if app.view.account.add_account_mode != next {
                    app.view.account.add_account_mode = next;
                    app.view.account.error_message = None;
                    app.view.account.status_message = None;
                    app.view.account.select_local_error = None;
                    if next == AddAccountMode::Local {
                        app.view.account.select_local_focus_pending = true;
                    }
                }
            }
        }
        AccountModalMode::Edit if app.session.is_signed_in() => {
            let opts = [
                SwitchOption::new(
                    Some(Icon::Account),
                    Some("Profile"),
                    "Identity & email",
                    true,
                ),
                SwitchOption::new(
                    Some(Icon::Lock),
                    Some("Security"),
                    "Password & privacy",
                    true,
                ),
                SwitchOption::new(
                    Some(Icon::Server),
                    Some("Sync"),
                    "Server URL & status",
                    true,
                ),
            ];
            let active_idx = app.view.account.edit_server_section.flow_order().max(0) as usize;
            let (clicked, _) = segmented_switch(
                top_ui,
                "unified_compact_edit_srv_switch",
                &opts,
                Some(active_idx),
                SwitchLayout::EqualWidth,
                t,
            );
            if let Some(idx) = clicked {
                app.view.account.edit_server_section = match idx {
                    0 => EditServerSection::Profile,
                    1 => EditServerSection::Security,
                    _ => EditServerSection::SyncServer,
                };
                app.view.account.error_message = None;
                app.view.account.status_message = None;
            }
        }
        AccountModalMode::Edit => {
            let opts = [
                SwitchOption::new(
                    Some(Icon::FolderLaptop),
                    Some("Local"),
                    "Nickname & workspace",
                    true,
                ),
                SwitchOption::new(
                    Some(Icon::Sync),
                    Some("Sync"),
                    "Upload to a sync server",
                    true,
                ),
            ];
            let active_idx = app.view.account.edit_local_section.flow_order().max(0) as usize;
            let (clicked, _) = segmented_switch(
                top_ui,
                "unified_compact_edit_local_switch",
                &opts,
                Some(active_idx),
                SwitchLayout::EqualWidth,
                t,
            );
            if let Some(idx) = clicked {
                let next = if idx == 0 {
                    EditLocalSection::LocalProfile
                } else {
                    EditLocalSection::SyncToServer
                };
                if app.view.account.edit_local_section != next {
                    app.view.account.edit_local_section = next;
                    app.view.account.error_message = None;
                    app.view.account.status_message = None;
                    app.view.account.convert_error = None;
                    if next == EditLocalSection::SyncToServer {
                        app.view.account.convert_focus_pending = true;
                    }
                }
            }
        }
    });

    ui.painter().hline(
        full_rect.x_range(),
        top_rect.bottom(),
        Stroke::new(1.0, t.hairline()),
    );

    let footer_h = UNIFIED_FOOTER_H.min(inner_h * 0.22).max(50.0);
    let footer_top = (full_rect.bottom() - footer_h).max(top_rect.bottom() + 40.0);
    let body_outer = Rect::from_min_max(
        egui::pos2(full_rect.left(), top_rect.bottom() + 1.0),
        egui::pos2(full_rect.right(), footer_top - 1.0),
    );
    let mut out = draw_unified_body_and_footer(
        app,
        ui,
        active,
        body_outer,
        Rect::from_min_max(egui::pos2(full_rect.left(), footer_top), full_rect.max),
        14.0,
        flow_opacity,
        flow_offset_x,
        t,
    );
    out.close_clicked |= close_clicked;
    out.close_btn_rect = close_btn_rect;
    out
}

#[allow(clippy::too_many_arguments)]
fn draw_unified_right_pane(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    active: crate::modal::ActiveModal,
    right_rect: Rect,
    allow_close: bool,
    flow_opacity: f32,
    flow_offset_x: f32,
    t: &Tokens,
) -> UnifiedModalOutcome {
    let header_rect = Rect::from_min_size(
        right_rect.min,
        Vec2::new(right_rect.width(), UNIFIED_HEADER_H),
    );
    let (title, subtitle) = unified_right_header(app);
    let mut close_clicked = false;
    let mut close_btn_rect = Rect::NOTHING;

    let hdr_inner = Rect::from_min_max(
        egui::pos2(
            header_rect.left() + UNIFIED_CONTENT_PAD_X,
            header_rect.top() + UNIFIED_CONTENT_PAD_X,
        ),
        egui::pos2(
            header_rect.right() - UNIFIED_CONTENT_PAD_X,
            (header_rect.bottom() - 10.0).max(header_rect.top() + UNIFIED_CONTENT_PAD_X + 20.0),
        ),
    );
    let mut hdr_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(hdr_inner)
            .layout(egui::Layout::left_to_right(egui::Align::Min)),
    );
    let close_reserve = if allow_close { 38.0 } else { 0.0 };
    let text_w = (hdr_inner.width() - close_reserve).max(80.0);
    hdr_ui.allocate_ui_with_layout(
        Vec2::new(text_w, 0.0),
        egui::Layout::top_down(egui::Align::Min),
        |ui| {
            ui.set_max_width(text_w);
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.label(crate::theme::ui_heading(title, 18.0, t.text));
            ui.add(egui::Label::new(crate::theme::ui_subtitle(subtitle, t.text_muted)).truncate());
        },
    );
    if allow_close {
        hdr_ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
            let resp = crate::icons::icon_button(ui, Icon::Close, None, false, true, t)
                .on_hover_text("Close dialog (Esc)");
            close_btn_rect = resp.rect;
            if resp.clicked() {
                close_clicked = true;
            }
        });
    }

    ui.painter().hline(
        right_rect.x_range(),
        header_rect.bottom(),
        Stroke::new(1.0, t.hairline()),
    );

    let footer_top = (right_rect.bottom() - UNIFIED_FOOTER_H).max(header_rect.bottom() + 40.0);
    let body_outer = Rect::from_min_max(
        egui::pos2(right_rect.left(), header_rect.bottom() + 1.0),
        egui::pos2(right_rect.right(), footer_top - 1.0),
    );
    let footer_rect = Rect::from_min_max(egui::pos2(right_rect.left(), footer_top), right_rect.max);

    let mut out = draw_unified_body_and_footer(
        app,
        ui,
        active,
        body_outer,
        footer_rect,
        UNIFIED_CONTENT_PAD_X,
        flow_opacity,
        flow_offset_x,
        t,
    );
    out.close_clicked |= close_clicked;
    out.close_btn_rect = close_btn_rect;
    out
}

#[allow(clippy::too_many_arguments)]
fn draw_unified_body_and_footer(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    active: crate::modal::ActiveModal,
    body_outer: Rect,
    footer_rect: Rect,
    pad_x: f32,
    flow_opacity: f32,
    flow_offset_x: f32,
    t: &Tokens,
) -> UnifiedModalOutcome {
    let mut should_close = false;
    let body_w = (body_outer.width() - pad_x * 2.0).max(140.0);
    let scroll_salt = ("papercraft_unified_account_scroll", active.id_tag());
    let mut body_ui = ui.new_child(
        egui::UiBuilder::new()
            .scope_id(egui::Id::unique((
                "papercraft_unified_account_body_scope",
                active.id_tag(),
            )))
            .max_rect(body_outer)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    body_ui.set_clip_rect(body_outer.intersect(ui.clip_rect()));

    let scroll_id = body_ui.make_persistent_id(scroll_salt);
    let pending_y = crate::scrollbar::take_pending_offset(body_ui.ctx(), scroll_id);
    let mut area = egui::ScrollArea::vertical()
        .id_salt(scroll_salt)
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .auto_shrink([false, false]);
    if let Some(y) = pending_y {
        area = area.vertical_scroll_offset(y).animated(false);
    }
    let scroll_out = area.show(&mut body_ui, |ui| {
        egui::Frame::NONE
            .inner_margin(Margin::symmetric(
                pad_x.round() as i8,
                UNIFIED_CONTENT_PAD_Y as i8,
            ))
            .show(ui, |ui| {
                ui.set_min_width(body_w);
                ui.set_max_width(body_w);
                ui.spacing_mut().item_spacing.y = 0.0;
                crate::motion::show_flow_content(ui, flow_opacity, flow_offset_x, |ui| {
                    if render_unified_modal_body(app, ui, t) {
                        should_close = true;
                    }
                });
            });
    });

    if scroll_out.inner_rect.width() >= 24.0 {
        let rail_right = body_outer.right() - 4.0;
        let rail_top = body_outer.top() + 4.0;
        let rail_bottom = (body_outer.bottom() - 4.0).max(rail_top);
        let rail_rect = Rect::from_min_max(
            egui::pos2(rail_right - 12.0, rail_top),
            egui::pos2(rail_right, rail_bottom),
        );
        crate::scrollbar::attach_vertical_in_gutter(
            &mut body_ui,
            app,
            &scroll_out,
            rail_rect,
            2.0,
            12.0,
            true,
            t,
        );
    }

    ui.painter().hline(
        footer_rect.x_range(),
        footer_rect.top(),
        Stroke::new(1.0, t.hairline()),
    );

    let ftr_inner = footer_rect.shrink2(Vec2::new(pad_x, 12.0));
    let mut ftr_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(ftr_inner)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    ftr_ui.set_width(ftr_inner.width());
    ftr_ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
    if render_unified_modal_footer(app, &mut ftr_ui, t) {
        should_close = true;
    }

    UnifiedModalOutcome {
        close_clicked: should_close,
        close_btn_rect: Rect::NOTHING,
        body_rect: body_outer.shrink2(Vec2::new(pad_x, UNIFIED_CONTENT_PAD_Y)),
        footer_rect: ftr_inner,
    }
}

fn render_unified_modal_body(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) -> bool {
    match app.view.account.modal_mode {
        AccountModalMode::Add => match app.view.account.add_account_mode {
            AddAccountMode::Server => {
                let submit_on_enter = render_auth_card_contents(app, ui, t, false);
                render_unsynced_switch_confirmation(app, ui, t);
                render_auth_banners(app, ui, t);
                if submit_on_enter {
                    handle_auth_submit_on_enter(app, ui.ctx());
                }
                false
            }
            AddAccountMode::Local => {
                let mut submitted = false;
                draw_field_label_row(
                    ui,
                    "Nickname",
                    FieldHint::Muted("Used to identify this offline account"),
                    t,
                );
                ui.add_space(4.0);
                let resp = draw_modal_text_input(
                    ui,
                    "add_account_local_nickname_input",
                    ui.available_width(),
                    "Enter nickname...",
                    Some(Icon::Account),
                    None,
                    InputTrailing::None,
                    &mut app.view.account.new_profile_name,
                    t,
                );
                if std::mem::take(&mut app.view.account.select_local_focus_pending) {
                    let focus_id = account_input_id(ui, "add_account_local_nickname_input");
                    ui.memory_mut(|m| m.request_focus(focus_id));
                }
                if resp.changed {
                    app.view.account.select_local_error = None;
                    app.view.account.error_message = None;
                }
                if resp.enter_pressed {
                    submitted = true;
                }
                ui.add_space(12.0);
                crate::inspector::recessed_well_frame(t).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(
                                "Stored strictly on this device with zero network activity. Switch or upgrade to a synced server account anytime.",
                            )
                            .size(12.0)
                            .color(t.text_muted),
                        )
                        .wrap(),
                    );
                });
                if let Some(ref err) = app.view.account.select_local_error {
                    ui.add_space(10.0);
                    draw_status_banner(ui, BannerTone::Error, err, t);
                } else {
                    render_auth_banners(app, ui, t);
                }
                submitted && submit_add_local_account(app, ui.ctx())
            }
        },
        AccountModalMode::Edit => {
            if app.session.is_signed_in() {
                match app.view.account.edit_server_section {
                    EditServerSection::Profile => {
                        render_unified_edit_server_profile(app, ui, t);
                    }
                    EditServerSection::Security => {
                        render_unified_edit_server_security(app, ui, t);
                    }
                    EditServerSection::SyncServer => {
                        render_unified_edit_server_sync(app, ui, t);
                    }
                }
                false
            } else {
                match app.view.account.edit_local_section {
                    EditLocalSection::LocalProfile => {
                        render_unified_edit_local_profile(app, ui, t);
                        false
                    }
                    EditLocalSection::SyncToServer => {
                        render_unified_edit_local_sync(app, ui, t);
                        false
                    }
                }
            }
        }
    }
}

fn render_unified_edit_server_profile(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    let Some(sess) = app.session.active_account_session().cloned() else {
        return;
    };
    let summary = app.session.sync_status_summary();
    let mut submit_on_enter = false;

    draw_field_label_row(
        ui,
        "Display Name",
        FieldHint::Muted("Shown on synced devices"),
        t,
    );
    ui.add_space(4.0);
    if draw_modal_text_input(
        ui,
        "profile_edit_display_name",
        ui.available_width(),
        "Your name",
        Some(Icon::Account),
        None,
        InputTrailing::None,
        &mut app.view.account.edit_display_name,
        t,
    )
    .enter_pressed
    {
        submit_on_enter = true;
    }

    ui.add_space(10.0);
    let username_validation = normalize_username(&app.view.account.edit_username);
    let username_hint = match &username_validation {
        Ok((clean, _)) if *clean == sess.user.username => FieldHint::Muted("Current @username"),
        Ok(_) => FieldHint::Success("Valid @username"),
        Err(err) => FieldHint::Warning(err.to_string()),
    };
    draw_field_label_row(ui, "Username", username_hint, t);
    ui.add_space(4.0);
    let trailing = match &username_validation {
        Ok((clean, _)) if *clean != sess.user.username => {
            InputTrailing::GreenCheck("Valid username format")
        }
        _ => InputTrailing::None,
    };
    if draw_modal_text_input(
        ui,
        "profile_edit_username",
        ui.available_width(),
        "username",
        None,
        None,
        trailing,
        &mut app.view.account.edit_username,
        t,
    )
    .enter_pressed
    {
        submit_on_enter = true;
    }

    let clean_display = sanitize_display_name(
        &app.view.account.edit_display_name,
        username_validation
            .as_ref()
            .map_or(sess.user.username.as_str(), |(u, _)| u.as_str()),
    );
    let dirty = username_validation
        .as_ref()
        .is_ok_and(|(u, _)| *u != sess.user.username)
        || clean_display != sess.user.display_name;
    if submit_on_enter
        && dirty
        && username_validation.is_ok()
        && !app.view.account.profile_save_busy
    {
        submit_update_profile(app, ui.ctx());
    }

    ui.add_space(16.0);
    draw_hairline(ui, t);
    ui.add_space(12.0);
    draw_field_label_row(
        ui,
        "Email address",
        FieldHint::Muted("Used to sign in across devices"),
        t,
    );
    ui.add_space(4.0);
    render_account_email_row(app, ui, &summary, t);
    render_auth_banners(app, ui, t);
}

fn render_unified_edit_server_security(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    let summary = app.session.sync_status_summary();
    let mut submit_on_enter = false;

    draw_field_label_row(
        ui,
        "Current Password",
        FieldHint::Muted("Verify your identity"),
        t,
    );
    ui.add_space(4.0);
    if draw_modal_password_input(
        ui,
        "profile_change_pw_current",
        ui.available_width(),
        "Enter current password",
        Some(Icon::Lock),
        &mut app.view.account.current_password_draft,
        &mut app.view.account.show_change_pw_current,
        t,
    )
    .enter_pressed
    {
        submit_on_enter = true;
    }

    ui.add_space(10.0);
    let new_chars = app.view.account.new_password_draft.chars().count();
    let new_hint = if new_chars == 0 {
        FieldHint::Muted("Minimum 8 characters")
    } else if new_chars >= MIN_PASSWORD_LEN {
        FieldHint::Success("Ready (8+ characters)")
    } else {
        FieldHint::Warning(format!("{new_chars}/{MIN_PASSWORD_LEN} characters"))
    };
    draw_field_label_row(ui, "New Password", new_hint, t);
    ui.add_space(4.0);
    if draw_modal_password_input(
        ui,
        "profile_change_pw_new",
        ui.available_width(),
        "Enter new password",
        Some(Icon::Lock),
        &mut app.view.account.new_password_draft,
        &mut app.view.account.show_change_pw_new,
        t,
    )
    .enter_pressed
    {
        submit_on_enter = true;
    }

    ui.add_space(10.0);
    let confirm_hint = if app.view.account.confirm_new_password_draft.is_empty() {
        FieldHint::Muted("Re-enter new password")
    } else if app.view.account.new_password_draft == app.view.account.confirm_new_password_draft {
        FieldHint::Success("Passwords match")
    } else {
        FieldHint::Warning("Passwords do not match".to_string())
    };
    draw_field_label_row(ui, "Confirm New Password", confirm_hint, t);
    ui.add_space(4.0);
    if draw_modal_password_input(
        ui,
        "profile_change_pw_confirm",
        ui.available_width(),
        "Re-enter new password",
        Some(Icon::ShieldKey),
        &mut app.view.account.confirm_new_password_draft,
        &mut app.view.account.show_change_pw_new,
        t,
    )
    .enter_pressed
    {
        submit_on_enter = true;
    }

    let ready = !app.view.account.current_password_draft.is_empty()
        && validate_password(&app.view.account.new_password_draft).is_ok()
        && app.view.account.new_password_draft == app.view.account.confirm_new_password_draft;
    if submit_on_enter && ready && !app.view.account.change_password_busy {
        submit_change_password(app, ui.ctx());
    }

    ui.add_space(16.0);
    draw_hairline(ui, t);
    ui.add_space(12.0);
    let mut open_info = false;
    crate::inspector::recessed_well_frame(t).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            let (mode_label, mode_fg) = if summary.encryption_mode.is_end_to_end() {
                ("End-to-End Encrypted (E2EE)", t.warning_fg)
            } else if summary.encryption_mode.is_server_managed() {
                ("Standard Encryption", t.accent)
            } else {
                ("Unencrypted", t.warning_fg)
            };
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(crate::theme::ui_label_strong(
                    "Encryption & Privacy",
                    12.5,
                    t.text,
                ));
                ui.label(crate::theme::ui_caption(mode_label, mode_fg));
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if crate::e2ee_modal::draw_encryption_info_button(ui, summary.encryption_mode, t)
                    .clicked()
                {
                    open_info = true;
                }
            });
        });
    });
    if open_info {
        crate::modal::open(app, crate::modal::ActiveModal::EncryptionInfo);
    }
    render_auth_banners(app, ui, t);
}

fn render_unified_edit_server_sync(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    draw_field_label_row(
        ui,
        "Server URL",
        FieldHint::Muted("Verified automatically as you type"),
        t,
    );
    ui.add_space(4.0);
    let url_resp = render_auto_verified_server_url_field(
        app,
        ui,
        "acct_server_url_signed_in",
        ui.available_width(),
        false,
        t,
    );
    if url_resp.enter_pressed
        && !app.view.account.server_url.trim().is_empty()
        && normalize_server_url(&app.view.account.server_url).is_ok()
    {
        apply_signed_in_server_url(app, ui.ctx());
    }

    let summary = app.session.sync_status_summary();
    let cloud_pending = app.session.cloud_pending_changes_count();
    let probe = app.view.account.probe_for(&app.view.account.server_url);
    let server_id_conflict = app
        .session
        .active_account_session()
        .is_some_and(|acct| probe_conflicts_with_account_server_id(acct, &probe));

    if !urls_match(&app.view.account.server_url, &summary.server_url) {
        let caption = if !server_id_conflict
            && !app.view.account.server_url.trim().is_empty()
            && normalize_server_url(&app.view.account.server_url).is_ok()
        {
            format!(
                "Active account server: {} · Update to sync this account at the new address.",
                summary.server_url
            )
        } else {
            format!("Active account server: {}", summary.server_url)
        };
        ui.add_space(4.0);
        ui.label(crate::theme::ui_caption(caption, t.text_muted));
    }

    ui.add_space(12.0);
    crate::inspector::recessed_well_frame(t).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 5.0;
        ui.horizontal(|ui| {
            ui.label(crate::theme::ui_label_strong(
                "Connection Details",
                12.5,
                t.text,
            ));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                draw_probe_status_pill_with_config(
                    ui,
                    &probe,
                    app.session.is_server_configured(),
                    t,
                );
            });
        });
        let (state_lbl, state_fg) = status_badge_style(summary.connection, t);
        crate::inspector::draw_info_row(ui, "Status", state_lbl, state_fg, None, t);
        if let ServerProbeState::Connected {
            version,
            registration_open,
            protocol_version,
            storage_engine,
            max_notebook_bytes,
            compatibility,
            ..
        } = &probe
            && !compatibility.is_blocked()
        {
            let ver = if version.trim().is_empty() {
                "Paper Craft Sync".to_string()
            } else {
                format!("v{version}")
            };
            let mut tip_parts = vec![format!("Protocol v{protocol_version}")];
            if !storage_engine.trim().is_empty() {
                tip_parts.push(format!("Storage: {storage_engine}"));
            }
            let tip = tip_parts.join(" · ");
            crate::inspector::draw_info_row(ui, "Version", &ver, t.text, Some(&tip), t);
            let (reg_lbl, reg_fg) = if *registration_open {
                ("Open", t.success_fg)
            } else {
                ("Closed", t.warning_fg)
            };
            crate::inspector::draw_info_row(ui, "Registration", reg_lbl, reg_fg, None, t);
            if *max_notebook_bytes > 0 {
                let max_str = crate::inspector::format_storage_bytes(*max_notebook_bytes as u64);
                crate::inspector::draw_info_row(ui, "Max notebook", &max_str, t.text, None, t);
            }
        }
        let queue_str = match cloud_pending {
            0 => "Up to date".to_string(),
            1 => "1 pending".to_string(),
            n => format!("{n} pending"),
        };
        crate::inspector::draw_info_row(
            ui,
            "Pending sync",
            &queue_str,
            if cloud_pending > 0 {
                t.warning_fg
            } else {
                t.text
            },
            None,
            t,
        );
        let last_sync = format_last_sync(summary.last_sync_at_ms);
        crate::inspector::draw_info_row(ui, "Last sync", &last_sync, t.text, None, t);
    });

    if server_id_conflict {
        ui.add_space(8.0);
        draw_status_banner(
            ui,
            BannerTone::Error,
            "This URL belongs to a different Paper Craft Sync server. Sign out or add another account to switch servers.",
            t,
        );
    } else if let ServerProbeState::Connected { compatibility, .. } = &probe
        && let Some(msg) = compatibility.user_message()
    {
        ui.add_space(8.0);
        let tone = if compatibility.is_blocked() {
            BannerTone::Error
        } else {
            BannerTone::Warning
        };
        draw_status_banner(ui, tone, &msg, t);
    } else if let ServerProbeState::Failed { message, .. } = &probe {
        ui.add_space(8.0);
        draw_status_banner(ui, banner_tone_for_error(message), message, t);
    }

    if app.session.is_session_expired()
        && let Some(acct) = app.session.active_account_session().cloned()
    {
        ui.add_space(8.0);
        render_expired_session_reauth_box(app, ui, &acct, cloud_pending, "modal_reauth_pw", t);
    }

    if let Some(acct) = app.session.active_account_session().cloned() {
        let key = (
            norm_probe_url_key(&acct.server_url),
            acct.user.user_id.clone(),
        );
        let confirming = app.view.account.pending_forget_server_key.as_ref() == Some(&key);
        let label = acct.user.primary_label();
        crate::motion::animated_collapse_with_duration(
            ui,
            ui.make_persistent_id((
                "unified_forget_confirm",
                &acct.server_url,
                &acct.user.user_id,
            )),
            confirming,
            152.0,
            crate::motion::MICRO_DURATION_S,
            |ui| {
                ui.add_space(8.0);
                render_forget_server_account_confirmation(
                    app,
                    ui,
                    &acct.server_url,
                    &acct.user.user_id,
                    &label,
                    cloud_pending,
                    t,
                );
            },
        );
    }

    draw_server_download_link_row(app, ui, t);

    if let Some(ref err) = summary.last_error
        && app.view.account.error_message.is_none()
    {
        ui.add_space(8.0);
        draw_status_banner(ui, banner_tone_for_error(err), err, t);
    } else {
        render_auth_banners(app, ui, t);
    }
}

fn render_unified_edit_local_profile(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    let nb_count = app.session.notebooks.len();
    let count_label = format_notebook_count(nb_count);
    let Some(active) = app.session.active_local_profile().cloned() else {
        ui.label(crate::theme::ui_subtitle(
            format!("{count_label} in temporary local workspace."),
            t.text_muted,
        ));
        return;
    };

    draw_field_label_row(
        ui,
        "Local Nickname",
        FieldHint::Muted("Displayed in Profile"),
        t,
    );
    ui.add_space(4.0);
    let resp = draw_modal_text_input(
        ui,
        "profile_local_nickname_edit",
        ui.available_width(),
        "Enter nickname...",
        Some(Icon::Account),
        None,
        InputTrailing::None,
        &mut app.view.account.local_profile_rename_draft,
        t,
    );
    let clean_draft = app
        .view
        .account
        .local_profile_rename_draft
        .trim()
        .to_string();
    let dirty = !clean_draft.is_empty() && clean_draft != active.nickname;
    if resp.enter_pressed && dirty {
        commit_local_profile_rename(app, &active.local_profile_id, &clean_draft);
    }

    ui.add_space(12.0);
    crate::inspector::recessed_well_frame(t).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 5.0;
        crate::inspector::draw_info_row(ui, "Storage", "Local device only", t.accent, None, t);
        crate::inspector::draw_info_row(ui, "Notebooks", &count_label, t.text, None, t);
    });
    render_auth_banners(app, ui, t);
}

fn commit_local_profile_rename(app: &mut PaperCraftApp, profile_id: &str, clean_draft: &str) {
    match app.session.execute(
        "profile.rename",
        &json!({
            "profile_id": profile_id,
            "nickname": clean_draft,
        }),
    ) {
        Ok(_) => {
            app.view.account.error_message = None;
            app.view.account.status_message =
                Some(format!("Local account renamed to '{clean_draft}'."));
            app.flush_web_storage(true);
        }
        Err(err) => {
            app.view.account.status_message = None;
            app.view.account.error_message = Some(err.to_string());
        }
    }
}

fn render_unified_edit_local_sync(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    let mut submit_now = false;
    let busy = app.view.account.convert_busy;
    let nick = if app.view.account.convert_source_nickname.trim().is_empty() {
        app.session
            .active_local_profile()
            .map(|p| p.nickname.clone())
            .unwrap_or_else(|| "Local Account".to_string())
    } else {
        app.view.account.convert_source_nickname.clone()
    };
    let count_label =
        format_notebook_count(if app.view.account.convert_source_notebook_count > 0 {
            app.view.account.convert_source_notebook_count
        } else {
            app.session.notebooks.len()
        });

    ui.add(
        egui::Label::new(
            egui::RichText::new(format!(
                "Upload '{nick}' ({count_label}) to a new server account. Your offline copy stays on this device."
            ))
            .size(12.0)
            .color(t.text_muted),
        )
        .wrap(),
    );
    ui.add_space(10.0);

    if app.view.account.is_registration_closed() {
        draw_status_banner(
            ui,
            BannerTone::Warning,
            "Registration is closed on this server. Only an open server can accept new registrations.",
            t,
        );
        ui.add_space(8.0);
    }

    ui.add_enabled_ui(!busy, |ui| {
        draw_field_label_row(
            ui,
            "Server URL",
            FieldHint::Muted("Checked automatically"),
            t,
        );
        ui.add_space(4.0);
        let url_resp = render_auto_verified_server_url_field(
            app,
            ui,
            "convert_local_server_url_input",
            ui.available_width(),
            true,
            t,
        );
        if url_resp.changed {
            app.view.account.convert_error = None;
        }
        if url_resp.enter_pressed {
            submit_now = true;
        }

        ui.add_space(9.0);
        draw_field_label_row(
            ui,
            "Email address",
            FieldHint::Muted("Used to sign in across devices"),
            t,
        );
        ui.add_space(4.0);
        let email_resp = draw_modal_text_input(
            ui,
            "convert_local_email_input",
            ui.available_width(),
            "you@example.com",
            Some(Icon::Inbox),
            None,
            InputTrailing::None,
            &mut app.view.account.convert_email,
            t,
        );
        if app.view.account.convert_focus_pending {
            let focus_salt = if app.view.account.server_url.trim().is_empty() {
                "convert_local_server_url_input"
            } else {
                "convert_local_email_input"
            };
            let focus_id = account_input_id(ui, focus_salt);
            ui.memory_mut(|m| m.request_focus(focus_id));
            app.view.account.convert_focus_pending = false;
        }
        if email_resp.changed {
            app.view.account.convert_error = None;
        }
        if email_resp.enter_pressed {
            submit_now = true;
        }

        ui.add_space(9.0);
        let pw_chars = app.view.account.convert_password.chars().count();
        let pw_hint = if pw_chars == 0 {
            FieldHint::Muted("Minimum 8 characters")
        } else if pw_chars >= MIN_PASSWORD_LEN {
            FieldHint::Success("Ready (8+ characters)")
        } else {
            FieldHint::Warning(format!("{pw_chars}/{MIN_PASSWORD_LEN} characters"))
        };
        draw_field_label_row(ui, "Password", pw_hint, t);
        ui.add_space(4.0);
        let pw_resp = draw_modal_password_input(
            ui,
            "convert_local_password_input",
            ui.available_width(),
            "Enter your server password",
            Some(Icon::Lock),
            &mut app.view.account.convert_password,
            &mut app.view.account.convert_show_password,
            t,
        );
        if pw_resp.changed {
            app.view.account.convert_error = None;
        }
        if pw_resp.enter_pressed {
            submit_now = true;
        }

        ui.add_space(9.0);
        let confirm_hint = if app.view.account.convert_confirm_password.is_empty() {
            FieldHint::Muted("Re-enter password")
        } else if app.view.account.convert_confirm_password == app.view.account.convert_password {
            FieldHint::Success("Passwords match")
        } else {
            FieldHint::Warning("Passwords do not match".to_string())
        };
        draw_field_label_row(ui, "Confirm Password", confirm_hint, t);
        ui.add_space(4.0);
        let confirm_resp = draw_modal_password_input(
            ui,
            "convert_local_confirm_password_input",
            ui.available_width(),
            "Re-enter your server password",
            Some(Icon::ShieldKey),
            &mut app.view.account.convert_confirm_password,
            &mut app.view.account.convert_show_password,
            t,
        );
        if confirm_resp.changed {
            app.view.account.convert_error = None;
        }
        if confirm_resp.enter_pressed {
            submit_now = true;
        }
    });

    draw_server_download_link_row(app, ui, t);

    if let Some(ref err) = app.view.account.convert_error {
        ui.add_space(8.0);
        draw_status_banner(ui, banner_tone_for_error(err), err, t);
    }
    if busy {
        ui.add_space(8.0);
        render_convert_progress_card(app, ui, t);
    }
    if submit_now && !busy && !app.view.account.is_registration_closed() {
        submit_convert_local_account(app, ui.ctx());
    }
}

fn render_unified_modal_footer(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) -> bool {
    match app.view.account.modal_mode {
        AccountModalMode::Add => match app.view.account.add_account_mode {
            AddAccountMode::Server => render_unified_server_auth_footer(app, ui, t),
            AddAccountMode::Local => {
                let mut should_close = false;
                if secondary_action_button(ui, "Cancel", true, t).clicked() {
                    app.view.account.select_local_error = None;
                    should_close = true;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let valid = !app.view.account.new_profile_name.trim().is_empty();
                    if primary_action_button(ui, "Create Local Account", valid, t).clicked()
                        && submit_add_local_account(app, ui.ctx())
                    {
                        should_close = true;
                    }
                });
                should_close
            }
        },
        AccountModalMode::Edit => {
            if app.session.is_signed_in() {
                match app.view.account.edit_server_section {
                    EditServerSection::Profile => render_unified_edit_profile_footer(app, ui, t),
                    EditServerSection::Security => render_unified_edit_security_footer(app, ui, t),
                    EditServerSection::SyncServer => render_unified_edit_sync_footer(app, ui, t),
                }
            } else {
                match app.view.account.edit_local_section {
                    EditLocalSection::LocalProfile => {
                        render_unified_edit_local_profile_footer(app, ui, t)
                    }
                    EditLocalSection::SyncToServer => {
                        let mut should_close = false;
                        let busy = app.view.account.convert_busy;
                        let blocked_closed = app.view.account.is_registration_closed();
                        if secondary_action_button(ui, "Cancel", !busy, t).clicked() {
                            app.view.account.convert_error = None;
                            should_close = true;
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let cta = if busy {
                                "Syncing to Server..."
                            } else {
                                "Create & Sync"
                            };
                            if primary_action_button(ui, cta, !busy && !blocked_closed, t).clicked()
                            {
                                submit_convert_local_account(app, ui.ctx());
                            }
                        });
                        should_close
                    }
                }
            }
        }
    }
}

fn render_unified_server_auth_footer(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    t: &Tokens,
) -> bool {
    let mut should_close = false;
    if app.view.account.password_reset.active {
        let busy = app.view.account.password_reset.busy;
        if secondary_action_button(ui, "Back to Sign In", !busy, t).clicked() {
            app.view.account.exit_password_reset_flow();
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let cta = if busy {
                "Updating..."
            } else {
                "Reset & Sign In"
            };
            if primary_action_button(ui, cta, !busy, t).clicked() {
                submit_complete_password_reset(app, ui.ctx());
            }
        });
        return false;
    }

    if secondary_action_button(ui, "Cancel", true, t).clicked() {
        should_close = true;
    }
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        let busy = app.view.account.auth_busy;
        let blocked_closed = app.view.account.tab == AuthTab::CreateAccount
            && app.view.account.is_registration_closed();
        let cta = match (app.view.account.tab, busy) {
            (AuthTab::SignIn, false) => "Sign In",
            (AuthTab::SignIn, true) => "Signing In...",
            (AuthTab::CreateAccount, false) => "Create & Connect",
            (AuthTab::CreateAccount, true) => "Creating...",
        };
        if primary_action_button(ui, cta, !busy && !blocked_closed, t).clicked() {
            submit_auth_request(app, ui.ctx());
        }
    });
    should_close
}

fn render_unified_edit_profile_footer(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    t: &Tokens,
) -> bool {
    let mut should_close = false;
    let Some(sess) = app.session.active_account_session().cloned() else {
        if secondary_action_button(ui, "Close", true, t).clicked() {
            return true;
        }
        return false;
    };
    let username_validation = normalize_username(&app.view.account.edit_username);
    let clean_display = sanitize_display_name(
        &app.view.account.edit_display_name,
        username_validation
            .as_ref()
            .map_or(sess.user.username.as_str(), |(u, _)| u.as_str()),
    );
    let dirty = username_validation
        .as_ref()
        .is_ok_and(|(u, _)| *u != sess.user.username)
        || clean_display != sess.user.display_name;
    let valid = username_validation.is_ok();
    let busy = app.view.account.profile_save_busy;

    if dirty && secondary_action_button(ui, "Reset", !busy, t).clicked() {
        app.view.account.sync_identity_from_session(Some(&sess));
        app.view.account.error_message = None;
        crate::mark_text_edit_programmatically_mutated(ui.ctx());
    }
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let save_lbl = if busy { "Saving..." } else { "Save Profile" };
        if primary_action_button(ui, save_lbl, dirty && valid && !busy, t).clicked() {
            submit_update_profile(app, ui.ctx());
        }
        if secondary_action_button(ui, "Close", !busy, t).clicked() {
            should_close = true;
        }
    });
    should_close
}

fn render_unified_edit_security_footer(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    t: &Tokens,
) -> bool {
    let mut should_close = false;
    let busy = app.view.account.change_password_busy;
    let ready = !app.view.account.current_password_draft.is_empty()
        && validate_password(&app.view.account.new_password_draft).is_ok()
        && app.view.account.new_password_draft == app.view.account.confirm_new_password_draft;

    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let lbl = if busy {
            "Updating..."
        } else {
            "Update Password"
        };
        if primary_action_button(ui, lbl, ready && !busy, t).clicked() {
            submit_change_password(app, ui.ctx());
        }
        if secondary_action_button(ui, "Close", !busy, t).clicked() {
            should_close = true;
        }
    });
    should_close
}

fn render_unified_edit_sync_footer(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) -> bool {
    let mut should_close = false;
    let footer_w = ui.available_width();
    let show_close = footer_w >= 370.0;
    let compact_save_lbl = footer_w < 330.0;
    let active_acct = app.session.active_account_session().cloned();
    if danger_action_button(ui, "Sign Out", true, t).clicked() {
        complete_sign_out(app, ui.ctx());
        return false;
    }
    if let Some(ref acct) = active_acct {
        let key = (
            norm_probe_url_key(&acct.server_url),
            acct.user.user_id.clone(),
        );
        if app.view.account.pending_forget_server_key.as_ref() != Some(&key)
            && secondary_action_button(ui, "Forget", true, t)
                .on_hover_text(
                    "Remove this account shortcut and delete ONLY its local cache on this device",
                )
                .clicked()
        {
            app.view.account.pending_forget_server_key = Some(key);
            app.view.account.clear_quick_login_draft();
            app.view.account.clear_pending_delete_profile();
        }
    }

    let preferred_url = app.session.preferred_server_url().to_string();
    let trimmed = app.view.account.server_url.trim().to_string();
    let active_url_differs = active_acct
        .as_ref()
        .is_some_and(|acct| !trimmed.is_empty() && !urls_match(&trimmed, &acct.server_url));
    let pref_url_differs = !trimmed.is_empty() && !urls_match(&trimmed, &preferred_url);
    let url_differs = active_url_differs || pref_url_differs;
    let url_valid = normalize_server_url(&trimmed).is_ok();
    let probe = app.view.account.probe_for(&trimmed);
    let server_id_conflict = active_acct
        .as_ref()
        .is_some_and(|acct| probe_conflicts_with_account_server_id(acct, &probe));
    let in_flight = app.session.is_sync_in_flight();

    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        if url_differs && url_valid {
            let save_lbl = match (active_url_differs, compact_save_lbl) {
                (true, true) => "Update URL",
                (true, false) => "Update Server URL",
                (false, true) => "Save URL",
                (false, false) => "Save Server URL",
            };
            let can_apply = !server_id_conflict && !app.is_blocking_transfer_active();
            if primary_action_button(ui, save_lbl, can_apply, t).clicked() {
                apply_signed_in_server_url(app, ui.ctx());
            }
        } else {
            let sync_lbl = if in_flight { "Syncing..." } else { "Sync Now" };
            let can_sync = !in_flight && app.session.is_viewing_cloud();
            if primary_action_button(ui, sync_lbl, can_sync, t).clicked() {
                app.view.account.error_message = None;
                app.view.account.status_message = None;
                trigger_manual_sync(app, ui.ctx());
            }
        }
        if show_close && secondary_action_button(ui, "Close", true, t).clicked() {
            should_close = true;
        }
    });
    should_close
}

fn render_unified_edit_local_profile_footer(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    t: &Tokens,
) -> bool {
    let mut should_close = false;
    let active = app.session.active_local_profile().cloned();
    let clean_draft = app
        .view
        .account
        .local_profile_rename_draft
        .trim()
        .to_string();
    let dirty = active
        .as_ref()
        .is_some_and(|a| !clean_draft.is_empty() && clean_draft != a.nickname);

    if let Some(ref a) = active
        && dirty
        && secondary_action_button(ui, "Reset", true, t).clicked()
    {
        app.view.account.local_profile_rename_draft = a.nickname.clone();
        app.view.account.error_message = None;
        crate::mark_text_edit_programmatically_mutated(ui.ctx());
    }
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        if primary_action_button(ui, "Save Nickname", dirty, t).clicked()
            && let Some(ref a) = active
        {
            commit_local_profile_rename(app, &a.local_profile_id, &clean_draft);
        }
        if secondary_action_button(ui, "Close", true, t).clicked() {
            should_close = true;
        }
    });
    should_close
}

fn format_last_sync(last_ms: Option<i64>) -> String {
    let Some(ts) = last_ms else {
        return "Not synced yet".to_string();
    };
    let elapsed_s = (now_unix_ms() - ts).max(0) / 1000;
    if elapsed_s < 10 {
        "Just now".to_string()
    } else if elapsed_s < 60 {
        format!("{elapsed_s}s ago")
    } else if elapsed_s < 3600 {
        format!("{}m ago", elapsed_s / 60)
    } else {
        format!("{}h ago", elapsed_s / 3600)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::{
        AuthTab, ProfileSection, ServerProbeState, local_profile_delete_confirmation_phrase,
    };
    use crate::PaperCraftApp;
    use crate::modal;
    use egui::{Shape, epaint::ClippedShape};
    use papercraft_sync::ActiveAccountSession;
    use papercraft_sync_protocol::{
        DEFAULT_SERVER_URL, LocalDiscoverySummary, PROTOCOL_VERSION, ServerInfoResponse,
        SyncPullResponse, UserProfile,
    };

    fn collect_text(shapes: &[ClippedShape]) -> String {
        let mut out = String::new();
        fn visit(shape: &Shape, buf: &mut String) {
            match shape {
                Shape::Text(text) => {
                    buf.push_str(text.galley.text());
                    buf.push('\n');
                }
                Shape::Vec(items) => {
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

    fn count_filled_circles_with_color(shapes: &[ClippedShape], target: egui::Color32) -> usize {
        let mut count = 0usize;
        fn visit(shape: &Shape, target: egui::Color32, count: &mut usize) {
            match shape {
                Shape::Circle(c) if c.fill == target => {
                    *count += 1;
                }
                Shape::Vec(items) => {
                    for item in items {
                        visit(item, target, count);
                    }
                }
                _ => {}
            }
        }
        for clipped in shapes {
            visit(&clipped.shape, target, &mut count);
        }
        count
    }

    fn test_account(user_id: &str, email: &str) -> ActiveAccountSession {
        ActiveAccountSession {
            server_url: DEFAULT_SERVER_URL.to_string(),
            user: UserProfile {
                user_id: user_id.to_string(),
                email: Some(email.to_string()),
                username: "alex".to_string(),
                display_name: "Alex".to_string(),
                created_at_ms: 1000,
                must_change_password: false,
                e2ee_state: Default::default(),
                encryption_mode: Default::default(),
            },
            access_token: "a".to_string(),
            refresh_token: "r".to_string(),
            access_expires_at_ms: 99_999,
            refresh_expires_at_ms: 99_999,
            device_name: "WinPC".to_string(),
            last_auth_ms: 1000,
            server_id: None,
        }
    }

    fn render_modal_settled(ctx: &egui::Context, app: &mut PaperCraftApp) -> String {
        let mut text = String::new();
        for step in 0..6 {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 800.0),
                )),
                time: Some(f64::from(step) * 0.08),
                predicted_dt: 0.08,
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                crate::theme::apply_light_visuals(ui.ctx());
                modal::show(app, ui);
            });
            text = collect_text(&out.shapes);
            out.drop_without_applying_deltas();
        }
        text
    }

    #[test]
    fn account_sync_modal_renders_both_signed_out_and_signed_in_states() {
        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();
        app.session.prefs.theme = papercraft_doc::UiTheme::Light;
        modal::open(&mut app, modal::ActiveModal::AccountSync);

        let signed_out_text = render_modal_settled(&ctx, &mut app);
        assert_eq!(app.view.active_modal, Some(modal::ActiveModal::AccountSync));
        assert!(
            signed_out_text.contains("Local Account"),
            "signed-out text:\n{signed_out_text}"
        );
        assert!(
            signed_out_text.contains("Sync to Server"),
            "signed-out text:\n{signed_out_text}"
        );
        assert!(
            signed_out_text.contains("Paper Craft"),
            "signed-out text should include PaperCraft wordmark:\n{signed_out_text}"
        );
        assert!(!signed_out_text.contains("Link Profile"));
        assert!(!signed_out_text.contains("Do you want to sync it"));

        let _ = app.session.execute(
            "profile.create",
            &serde_json::json!({ "nickname": "Bruno" }),
        );
        let acct = test_account("u-1", "alex@example.com");
        let pull = SyncPullResponse {
            server_cursor: 0,
            user: acct.user.clone(),
            notebooks: Vec::new(),
            folders: Vec::new(),
            studio_prefs: None,
            session_state: None,
            e2ee_state: Default::default(),
            encryption_mode: Default::default(),
            e2ee_key_bundle: None,
        };
        app.session.enter_online_server_session(acct, pull);
        modal::open(&mut app, modal::ActiveModal::AccountSync);
        let signed_in_profile = render_modal_settled(&ctx, &mut app);
        assert!(app.session.is_signed_in());
        assert!(
            signed_in_profile.contains("Profile Details"),
            "signed-in profile text:\n{signed_in_profile}"
        );
        assert!(
            signed_in_profile.contains("alex@example.com"),
            "signed-in profile text:\n{signed_in_profile}"
        );
        app.view.account.edit_server_section = super::EditServerSection::SyncServer;
        let signed_in_sync = render_modal_settled(&ctx, &mut app);
        assert!(signed_in_sync.contains("Sync Server"));
        assert!(signed_in_sync.contains("Pending sync"));
        assert!(signed_in_sync.contains("Last sync"));
        assert!(!signed_in_sync.contains("Test"));
        assert!(!signed_in_sync.contains("Save Default"));
    }

    #[test]
    fn first_access_select_local_and_convert_modals_render_cleanly() {
        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();

        app.view.account.disconnect_notice =
            Some("Connection lost — automatically signed out.".to_string());
        modal::open(&mut app, modal::ActiveModal::FirstAccessNickname);
        let first_text = render_modal_settled(&ctx, &mut app);
        assert!(first_text.contains("Connection lost — automatically signed out."));
        assert!(first_text.contains("Nickname"));
        assert!(first_text.contains("Start Session"));
        assert!(!first_text.contains("Sign In / Register"));
        assert!(!first_text.contains("Skip account picker on startup"));

        app.session
            .execute(
                "profile.completeFirstAccess",
                &serde_json::json!({ "nickname": "Bruno" }),
            )
            .unwrap();
        let bruno_id = app
            .session
            .active_local_profile()
            .unwrap()
            .local_profile_id
            .clone();
        modal::open(&mut app, modal::ActiveModal::SelectLocalAccount);
        let select_text = render_modal_settled(&ctx, &mut app);
        assert!(select_text.contains("Local Accounts (1)"));
        assert!(select_text.contains("Server Accounts (0)"));
        assert!(select_text.contains("Bruno"));
        assert!(select_text.contains("Local"));
        assert!(select_text.contains("Open"));
        assert!(select_text.contains("Create & Open"));

        app.view.account.convert_source_profile_id = bruno_id;
        app.view.account.convert_source_nickname = "Bruno".to_string();
        app.view.account.convert_source_notebook_count = 2;
        modal::open(&mut app, modal::ActiveModal::ConvertLocalAccount);
        let convert_text = render_modal_settled(&ctx, &mut app);
        assert!(convert_text.contains("Sync to Server"));
        assert!(convert_text.contains("Bruno"));
        assert!(!convert_text.contains("Sync Server Not Configured"));
        assert!(!convert_text.contains("Open Sync Settings"));
        assert!(convert_text.contains("Server URL"));
        assert!(convert_text.contains("Email address"));
        assert!(convert_text.contains("Password"));
        assert!(convert_text.contains("Confirm Password"));
        assert!(convert_text.contains("Create & Sync"));
    }

    fn render_profile_frames(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        start_time: f64,
        frames: u32,
    ) -> (String, Vec<ClippedShape>) {
        let mut text = String::new();
        let mut shapes = Vec::new();
        let total = frames.max(8);
        for step in 0..total {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280.0, 800.0),
                    )),
                    time: Some(start_time + f64::from(step) * 0.025),
                    predicted_dt: 0.04,
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    crate::inspector::show(app, ui);
                },
            );
            text = collect_text(&out.shapes);
            shapes = out.shapes.clone();
            out.drop_without_applying_deltas();
        }
        (text, shapes)
    }

    fn find_profile_button_center(shapes: &[ClippedShape], label: &str) -> egui::Pos2 {
        fn visit(shape: &Shape, label: &str) -> Option<egui::Pos2> {
            match shape {
                Shape::Text(t) if t.galley.text() == label => {
                    Some(t.visual_bounding_rect().center())
                }
                Shape::Vec(items) => items.iter().find_map(|i| visit(i, label)),
                _ => None,
            }
        }
        shapes
            .iter()
            .find_map(|c| visit(&c.shape, label))
            .expect("expected button label")
    }

    fn click_profile_button(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        shapes: &[ClippedShape],
        label: &str,
        press_time: f64,
    ) {
        let pos = find_profile_button_center(shapes, label);
        for (pressed, offset) in [(true, 0.0), (false, 0.02)] {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280.0, 800.0),
                    )),
                    time: Some(press_time + offset),
                    events: vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    crate::inspector::show(app, ui);
                },
            );
            out.drop_without_applying_deltas();
        }
    }

    #[test]
    fn accounts_switcher_handles_offline_blocking_forget_and_local_sync() {
        let ctx = egui::Context::default();
        let session = papercraft_engine::Session::open_web_cache(None);
        let mut app = PaperCraftApp::new(session, crate::PlatformHooks::default());
        app.view.active_modal = None;
        app.session
            .execute(
                "profile.completeFirstAccess",
                &serde_json::json!({ "nickname": "Personal" }),
            )
            .unwrap();
        let acct = test_account("u-shortcut", "cloud@example.com");
        let pull = SyncPullResponse {
            server_cursor: 0,
            user: acct.user.clone(),
            notebooks: Vec::new(),
            folders: Vec::new(),
            studio_prefs: None,
            session_state: None,
            e2ee_state: Default::default(),
            encryption_mode: Default::default(),
            e2ee_key_bundle: None,
        };
        app.session.enter_online_server_session(acct, pull);
        assert!(app.session.sign_out_from_server_session());
        assert_eq!(app.session.remembered_server_accounts().len(), 1);

        // When server probe failed and shortcut has no cached session, keep the inactive card minimal (name + Switch + Forget) and confirm Forget.
        crate::open_profile_drawer(&mut app);
        app.view
            .account
            .mark_server_offline(DEFAULT_SERVER_URL, "timeout");
        assert_eq!(app.view.account.profile_section, ProfileSection::Accounts);

        let (text, shapes) = render_profile_frames(&ctx, &mut app, 0.0, 4);
        assert!(
            text.contains("Alex"),
            "missing server account primary label:\n{text}"
        );
        assert!(
            !text.contains("cloud@example.com"),
            "collapsed inactive server card should omit secondary email/URL clutter:\n{text}"
        );
        assert!(text.contains("Switch"));
        assert!(text.contains("Forget"));
        assert!(
            !text.contains("Last check could not reach server"),
            "collapsed inactive server card should stay minimal:\n{text}"
        );
        assert!(text.contains("Sync"));
        assert!(text.contains("Add Account"));

        click_profile_button(&ctx, &mut app, &shapes, "Forget", 0.30);
        // First click opens inline confirmation rather than deleting immediately.
        assert_eq!(app.session.remembered_server_accounts().len(), 1);
        let (_, confirm_shapes) = render_profile_frames(&ctx, &mut app, 0.36, 10);
        click_profile_button(&ctx, &mut app, &confirm_shapes, "Confirm Forget", 1.20);
        assert!(app.session.remembered_server_accounts().is_empty());

        verify_cached_server_account_switch_and_forget(&ctx, &mut app);
    }

    fn verify_cached_server_account_switch_and_forget(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
    ) {
        // Cached server accounts always require password verification instead of passwordless access.
        let cached_acct = test_account("u-cached", "cached@example.com");
        let cached_pull = SyncPullResponse {
            server_cursor: 1,
            user: cached_acct.user.clone(),
            notebooks: Vec::new(),
            folders: Vec::new(),
            studio_prefs: None,
            session_state: None,
            e2ee_state: Default::default(),
            encryption_mode: Default::default(),
            e2ee_key_bundle: None,
        };
        app.session
            .enter_online_server_session(cached_acct, cached_pull);
        app.session
            .execute(
                "notebook.create",
                &serde_json::json!({ "title": "Pending Cloud Note" }),
            )
            .unwrap();
        let pid = app
            .session
            .saved_local_profiles()
            .first()
            .unwrap()
            .local_profile_id
            .clone();
        app.session.switch_to_local_profile(&pid).unwrap();
        app.view
            .account
            .mark_server_offline(DEFAULT_SERVER_URL, "offline");
        let (cached_text, cached_shapes) = render_profile_frames(ctx, app, 1.30, 10);
        assert!(
            !cached_text.contains("pending sync"),
            "inactive server card should omit extra sync metadata:\n{cached_text}"
        );
        assert!(
            !cached_text.contains("Last check could not reach server"),
            "collapsed inactive server card should stay minimal:\n{cached_text}"
        );
        assert!(
            !cached_text.contains("Open Offline"),
            "must not allow passwordless Open Offline bypass:\n{cached_text}"
        );
        // Clicking Switch when prior probe failed still opens the password verification drawer so user can retry!
        click_profile_button(ctx, app, &cached_shapes, "Switch", 2.15);
        assert!(!app.session.is_viewing_cloud());
        assert!(
            app.view.account.quick_login_key.is_some(),
            "stale offline probe must never hard-disable retrying sign-in"
        );
        let (offline_pw_text, _) = render_profile_frames(ctx, app, 2.20, 10);
        assert!(
            offline_pw_text.contains("Last check could not reach server"),
            "expanded quick-login drawer should show offline retry hint:\n{offline_pw_text}"
        );
        app.view.account.clear_quick_login_draft();

        // Clicking Forget on the cached account shows the pending local change warning.
        click_profile_button(ctx, app, &cached_shapes, "Forget", 2.85);
        let (warn_text, _) = render_profile_frames(ctx, app, 2.95, 10);
        assert!(
            warn_text.contains("not synced to the server yet"),
            "missing pending changes warning on Forget:\n{warn_text}"
        );
        app.view.account.clear_pending_forget_server();

        // When server comes back online, clicking Switch on the cached server account opens the password verification drawer instead of switching without password.
        app.view.account.apply_health_ok(
            DEFAULT_SERVER_URL.to_string(),
            ServerInfoResponse {
                status: "ok".to_string(),
                service: "papercraft-server".to_string(),
                version: env!("CARGO_PKG_VERSION").to_string(),
                protocol_version: PROTOCOL_VERSION,
                registration_open: true,
                storage_engine: "redb".to_string(),
                max_notebook_bytes: 1_048_576,
                local_discovery: LocalDiscoverySummary::default(),
                server_id: None,
            },
        );
        let (_, online_shapes) = render_profile_frames(ctx, app, 3.25, 10);
        click_profile_button(ctx, app, &online_shapes, "Switch", 4.10);
        assert!(
            !app.session.is_viewing_cloud(),
            "switching to a server-linked account must require password verification"
        );
        assert!(
            app.view.account.quick_login_key.is_some(),
            "clicking Switch on a server-linked account must open password prompt"
        );
        let (pw_text, _) = render_profile_frames(ctx, app, 4.20, 10);
        assert!(
            pw_text.contains("Verify"),
            "missing Verify button in quick-login drawer:\n{pw_text}"
        );
        assert!(
            pw_text.contains("Enter your password to verify"),
            "missing password verification hint:\n{pw_text}"
        );
        app.view.account.clear_quick_login_draft();

        // Active Personal local card omits Upload to Server (moved to top-bar Sync button) and Add Account sits in the drawer header.
        let (clean_text, clean_shapes) = render_profile_frames(ctx, app, 5.10, 10);
        assert!(
            !clean_text.contains("Upload to Server"),
            "active local card should no longer show Upload to Server:\n{clean_text}"
        );
        let header_y = find_profile_button_center(&clean_shapes, "Profile & Settings").y;
        let personal_y = find_profile_button_center(&clean_shapes, "Personal").y;
        let other_y = find_profile_button_center(&clean_shapes, "Other Accounts").y;
        let add_acct_y = find_profile_button_center(&clean_shapes, "Add Account").y;
        assert!(
            add_acct_y < personal_y && personal_y < other_y && (add_acct_y - header_y).abs() < 12.0,
            "expected Add Account in Profile & Settings header above active Personal card: header={header_y}, personal={personal_y}, other={other_y}, add={add_acct_y}"
        );
    }

    #[test]
    fn select_local_account_modal_shows_server_accounts_password_drawer_and_other_email_subflow() {
        fn run_modal_frames(
            ctx: &egui::Context,
            app: &mut PaperCraftApp,
            start_time: f64,
            frames: usize,
        ) -> (String, Vec<ClippedShape>) {
            let mut text = String::new();
            let mut shapes = Vec::new();
            for step in 0..frames {
                let raw = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280.0, 800.0),
                    )),
                    time: Some(start_time + f64::from(step as u32) * 0.05),
                    predicted_dt: 0.05,
                    ..Default::default()
                };
                let out = ctx.run_ui(raw, |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    modal::show(app, ui);
                });
                text = collect_text(&out.shapes);
                shapes = out.shapes.clone();
                out.drop_without_applying_deltas();
            }
            (text, shapes)
        }

        let ctx = egui::Context::default();
        let session = papercraft_engine::Session::open_web_cache(None);
        let mut app = PaperCraftApp::new(session, crate::PlatformHooks::default());
        app.view.active_modal = None;
        app.session
            .execute(
                "profile.completeFirstAccess",
                &serde_json::json!({ "nickname": "Work" }),
            )
            .unwrap();
        let acct = test_account("u-selector", "selector@example.com");
        let pull = SyncPullResponse {
            server_cursor: 0,
            user: acct.user.clone(),
            notebooks: Vec::new(),
            folders: Vec::new(),
            studio_prefs: None,
            session_state: None,
            e2ee_state: Default::default(),
            encryption_mode: Default::default(),
            e2ee_key_bundle: None,
        };
        app.session.enter_online_server_session(acct, pull);
        crate::sync_worker::complete_sign_out(&mut app, &ctx);
        assert_eq!(
            app.view.active_modal,
            Some(modal::ActiveModal::SelectLocalAccount)
        );
        app.view.account.apply_health_ok(
            DEFAULT_SERVER_URL.to_string(),
            ServerInfoResponse {
                status: "ok".to_string(),
                service: "papercraft-server".to_string(),
                version: env!("CARGO_PKG_VERSION").to_string(),
                protocol_version: PROTOCOL_VERSION,
                registration_open: true,
                storage_engine: "redb".to_string(),
                max_notebook_bytes: 1_048_576,
                local_discovery: LocalDiscoverySummary::default(),
                server_id: None,
            },
        );

        let (text, shapes) = run_modal_frames(&ctx, &mut app, 0.0, 8);
        assert!(text.contains("Choose an Account"), "\n{text}");
        assert!(text.contains("Local Accounts (1)"), "\n{text}");
        assert!(text.contains("Server Accounts (1)"), "\n{text}");
        assert!(text.contains("selector@example.com"), "\n{text}");
        assert!(text.contains("Server"), "\n{text}");
        assert!(text.contains("Work"), "\n{text}");
        assert!(text.contains("Local"), "\n{text}");
        assert!(text.contains("Sign In / Register"), "\n{text}");

        // Clicking Sign In on the server card opens the password drawer instead of bypassing auth.
        let sign_in_pos = find_profile_button_center(&shapes, "Sign In");
        for (pressed, t) in [(true, 0.45), (false, 0.47)] {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280.0, 800.0),
                    )),
                    time: Some(t),
                    events: vec![
                        egui::Event::PointerMoved(sign_in_pos),
                        egui::Event::PointerButton {
                            pos: sign_in_pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    modal::show(&mut app, ui);
                },
            );
            out.drop_without_applying_deltas();
        }
        assert!(app.view.account.quick_login_key.is_some());
        assert!(!app.session.is_viewing_cloud());
        let (pw_text, pw_shapes) = run_modal_frames(&ctx, &mut app, 0.55, 8);
        assert!(
            pw_text.contains("Enter your password"),
            "missing inline password prompt:\n{pw_text}"
        );
        assert!(
            pw_text.contains("Cancel"),
            "missing drawer Cancel button:\n{pw_text}"
        );

        // Clicking Sign In / Register transitions into the server URL & email login form.
        let other_pos = find_profile_button_center(&pw_shapes, "Sign In / Register");
        for (pressed, t) in [(true, 1.00), (false, 1.02)] {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280.0, 800.0),
                    )),
                    time: Some(t),
                    events: vec![
                        egui::Event::PointerMoved(other_pos),
                        egui::Event::PointerButton {
                            pos: other_pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    modal::show(&mut app, ui);
                },
            );
            out.drop_without_applying_deltas();
        }
        assert!(app.view.account.selector_other_server_open);
        let (other_text, _) = run_modal_frames(&ctx, &mut app, 1.10, 8);
        assert!(other_text.contains("Back to Accounts"), "\n{other_text}");
        assert!(other_text.contains("Email"), "\n{other_text}");
        assert!(
            !other_text.contains("Username or Email"),
            "must only allow email login:\n{other_text}"
        );
    }

    #[test]
    fn sign_in_rejects_username_only_and_accepts_email_only() {
        use crate::sync_worker::SyncWorkerCommand;

        let Err(err) = super::build_sign_in_command(
            0,
            "http://127.0.0.1:8787",
            "alex_nick",
            "SecretPass1!".to_string(),
            "Laptop".to_string(),
        ) else {
            panic!("username-only login must be rejected");
        };
        assert!(
            err.to_ascii_lowercase().contains("email"),
            "expected email-only validation error, got: {err}"
        );

        let Ok(cmd) = super::build_sign_in_command(
            0,
            "http://127.0.0.1:8787",
            "  Alex@Example.COM ",
            "SecretPass1!".to_string(),
            "Laptop".to_string(),
        ) else {
            panic!("valid email must produce login command");
        };
        match cmd {
            SyncWorkerCommand::Login { identifier, .. } => {
                assert_eq!(identifier, "alex@example.com");
            }
            _ => panic!("unexpected command variant"),
        }
    }

    #[test]
    fn successful_server_probe_shows_green_icon_and_resets_when_url_changes() {
        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();
        app.session.prefs.theme = papercraft_doc::UiTheme::Light;
        let acct = test_account("u-probe", "alex@example.com");
        let pull = SyncPullResponse {
            server_cursor: 0,
            user: acct.user.clone(),
            notebooks: Vec::new(),
            folders: Vec::new(),
            studio_prefs: None,
            session_state: None,
            e2ee_state: Default::default(),
            encryption_mode: Default::default(),
            e2ee_key_bundle: None,
        };
        app.session.enter_online_server_session(acct, pull);
        modal::open(&mut app, modal::ActiveModal::AccountSync);
        app.view.account.edit_server_section = super::EditServerSection::SyncServer;

        app.view.account.apply_health_ok(
            DEFAULT_SERVER_URL.to_string(),
            ServerInfoResponse {
                status: "ok".to_string(),
                service: "papercraft-server".to_string(),
                version: env!("CARGO_PKG_VERSION").to_string(),
                protocol_version: PROTOCOL_VERSION,
                registration_open: true,
                storage_engine: "redb".to_string(),
                max_notebook_bytes: 1_048_576,
                local_discovery: LocalDiscoverySummary::default(),
                server_id: None,
            },
        );
        assert!(matches!(
            app.view.account.probe,
            ServerProbeState::Connected { .. }
        ));

        let mut text_out = String::new();
        let mut green_badges = 0usize;
        for step in 0..8 {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 800.0),
                )),
                time: Some(f64::from(step) * 0.08),
                predicted_dt: 0.08,
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                crate::theme::apply_light_visuals(ui.ctx());
                modal::show(&mut app, ui);
            });
            text_out = collect_text(&out.shapes);
            let light = crate::theme::Tokens::light();
            green_badges = count_filled_circles_with_color(&out.shapes, light.success_fg);
            out.drop_without_applying_deltas();
        }
        assert!(
            text_out.contains(&format!("v{}", env!("CARGO_PKG_VERSION"))),
            "{text_out}"
        );
        assert!(text_out.contains("Registration"), "{text_out}");
        assert!(text_out.contains("Open"), "{text_out}");
        assert!(
            green_badges >= 1,
            "expected green connection badge inside Server URL input, got {green_badges}"
        );

        app.view.account.server_url = "http://100.64.0.10:8787".to_string();
        app.view.account.invalidate_probe_if_url_changed();
        assert_eq!(app.view.account.probe, ServerProbeState::Untested);
    }

    #[test]
    fn closed_registration_probe_flags_create_account_tab() {
        let mut app = PaperCraftApp::default();
        app.view.account.tab = AuthTab::CreateAccount;
        app.view.account.apply_health_ok(
            DEFAULT_SERVER_URL.to_string(),
            ServerInfoResponse {
                status: "ok".to_string(),
                service: "papercraft-server".to_string(),
                version: env!("CARGO_PKG_VERSION").to_string(),
                protocol_version: PROTOCOL_VERSION,
                registration_open: false,
                storage_engine: "redb".to_string(),
                max_notebook_bytes: 1_048_576,
                local_discovery: LocalDiscoverySummary::default(),
                server_id: None,
            },
        );
        assert!(app.view.account.is_registration_closed());

        app.view.account.server_url = "http://100.64.0.22:8787".to_string();
        app.view.account.invalidate_probe_if_url_changed();
        app.view
            .account
            .apply_health_err(DEFAULT_SERVER_URL.to_string(), "timeout".to_string());
        assert_eq!(app.view.account.probe, ServerProbeState::Untested);
    }

    #[test]
    fn dark_theme_and_create_account_with_banners_fit_without_clipping() {
        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();
        let _ = app
            .session
            .execute("theme.set", &serde_json::json!({ "theme": "Dark" }));
        app.session
            .set_server_url_preference(DEFAULT_SERVER_URL)
            .unwrap();
        modal::open(&mut app, modal::ActiveModal::AddAccount);
        app.view.account.add_account_mode = super::AddAccountMode::Server;
        app.view.account.tab = AuthTab::CreateAccount;
        app.view.account.apply_health_ok(
            DEFAULT_SERVER_URL.to_string(),
            ServerInfoResponse {
                status: "ok".to_string(),
                service: "papercraft-server".to_string(),
                version: env!("CARGO_PKG_VERSION").to_string(),
                protocol_version: PROTOCOL_VERSION,
                registration_open: true,
                storage_engine: "redb".to_string(),
                max_notebook_bytes: 1_048_576,
                local_discovery: LocalDiscoverySummary::default(),
                server_id: None,
            },
        );
        app.view.account.error_message = Some("Email already taken".to_string());

        let mut text_out = String::new();
        for step in 0..6 {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 800.0),
                )),
                time: Some(f64::from(step) * 0.08),
                predicted_dt: 0.08,
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                crate::theme::apply_visuals(ui.ctx(), papercraft_doc::UiTheme::Dark);
                modal::show(&mut app, ui);
            });
            text_out = collect_text(&out.shapes);
            out.drop_without_applying_deltas();
        }
        assert!(
            text_out.contains("Display Name"),
            "missing Display Name in:\n{text_out}"
        );
        assert!(
            text_out.contains("Confirm Password"),
            "missing Confirm Password in:\n{text_out}"
        );
        assert!(
            text_out.contains("Email already taken"),
            "missing error banner in:\n{text_out}"
        );
        assert!(
            text_out.contains("Create & Connect"),
            "missing Create & Connect in:\n{text_out}"
        );

        let acct = test_account("u-dark", "alex@example.com");
        let pull = SyncPullResponse {
            server_cursor: 0,
            user: acct.user.clone(),
            notebooks: Vec::new(),
            folders: Vec::new(),
            studio_prefs: None,
            session_state: None,
            e2ee_state: Default::default(),
            encryption_mode: Default::default(),
            e2ee_key_bundle: None,
        };
        app.session.enter_online_server_session(acct, pull);
        let _ = app
            .session
            .execute("theme.set", &serde_json::json!({ "theme": "Dark" }));
        modal::open(&mut app, modal::ActiveModal::AccountSync);
        app.view.account.edit_server_section = super::EditServerSection::SyncServer;
        app.view.account.apply_health_ok(
            DEFAULT_SERVER_URL.to_string(),
            ServerInfoResponse {
                status: "ok".to_string(),
                service: "papercraft-server".to_string(),
                version: env!("CARGO_PKG_VERSION").to_string(),
                protocol_version: PROTOCOL_VERSION,
                registration_open: true,
                storage_engine: "redb".to_string(),
                max_notebook_bytes: 1_048_576,
                local_discovery: LocalDiscoverySummary::default(),
                server_id: None,
            },
        );
        let mut sync_text = String::new();
        let mut green_badges = 0usize;
        for step in 0..8 {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 800.0),
                )),
                time: Some(1.0 + f64::from(step) * 0.08),
                predicted_dt: 0.08,
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                crate::theme::apply_visuals(ui.ctx(), papercraft_doc::UiTheme::Dark);
                modal::show(&mut app, ui);
            });
            sync_text = collect_text(&out.shapes);
            let dark = crate::theme::Tokens::dark();
            green_badges = count_filled_circles_with_color(&out.shapes, dark.success_fg);
            out.drop_without_applying_deltas();
        }
        assert!(
            sync_text.contains(&format!("v{}", env!("CARGO_PKG_VERSION"))),
            "missing server version in Edit -> Sync Server:\n{sync_text}"
        );
        assert!(sync_text.contains("Registration"), "{sync_text}");
        assert!(sync_text.contains("Open"), "{sync_text}");
        assert!(
            green_badges >= 1,
            "expected dark-theme green connection badge, got {green_badges}"
        );
    }

    #[test]
    fn account_modal_local_profile_create_switch_rename_and_delete_succeed() {
        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();
        app.session
            .execute(
                "profile.completeFirstAccess",
                &serde_json::json!({ "nickname": "Primary" }),
            )
            .unwrap();
        let primary_id = app
            .session
            .active_local_profile()
            .unwrap()
            .local_profile_id
            .clone();

        let created = app
            .session
            .execute(
                "profile.create",
                &serde_json::json!({ "nickname": "test", "switch_now": true }),
            )
            .unwrap();
        let test_id = created["localProfileId"].as_str().unwrap().to_string();
        assert_eq!(app.session.active_local_profile().unwrap().nickname, "test");

        app.session
            .execute(
                "profile.switch",
                &serde_json::json!({ "target": "local", "profile_id": primary_id }),
            )
            .unwrap();
        assert_eq!(
            app.session.active_local_profile().unwrap().nickname,
            "Primary"
        );

        app.session
            .execute(
                "profile.rename",
                &serde_json::json!({ "profile_id": test_id, "nickname": "test2" }),
            )
            .unwrap();

        modal::open(&mut app, modal::ActiveModal::AccountSync);
        let text = render_modal_settled(&ctx, &mut app);
        assert!(text.contains("Manage Primary"), "text:\n{text}");
        assert!(text.contains("Local Account"), "text:\n{text}");
        assert!(text.contains("Save Nickname"), "text:\n{text}");

        app.session
            .execute(
                "profile.delete",
                &serde_json::json!({ "profile_id": test_id }),
            )
            .unwrap();
        assert_eq!(app.session.local_profiles().len(), 1);
    }

    #[test]
    fn account_blocks_truncate_long_names_without_clipping_buttons() {
        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();
        app.session
            .execute(
                "profile.completeFirstAccess",
                &serde_json::json!({ "nickname": "Primary" }),
            )
            .unwrap();
        let long_name = "VeryLongOfflineProfileNameThatExceedsStandardBlockWidth";
        let _ = app
            .session
            .execute(
                "profile.create",
                &serde_json::json!({ "nickname": long_name, "switch_now": false }),
            )
            .unwrap();
        let acct = test_account(
            "u-long",
            "very.long.email.address.for.testing.truncation@example.com",
        );
        let pull = SyncPullResponse {
            server_cursor: 0,
            user: acct.user.clone(),
            notebooks: Vec::new(),
            folders: Vec::new(),
            studio_prefs: None,
            session_state: None,
            e2ee_state: Default::default(),
            encryption_mode: Default::default(),
            e2ee_key_bundle: None,
        };
        app.session.enter_online_server_session(acct, pull);
        crate::open_profile_drawer(&mut app);

        let mut text = String::new();
        for step in 0..8 {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280.0, 800.0),
                    )),
                    time: Some(f64::from(step) * 0.05),
                    predicted_dt: 0.05,
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    crate::inspector::show(&mut app, ui);
                },
            );
            text = collect_text(&out.shapes);
            out.drop_without_applying_deltas();
        }
        assert!(text.contains("Edit"), "missing Edit button:\n{text}");
        assert!(
            text.contains("Sign Out"),
            "missing Sign Out button:\n{text}"
        );
        assert!(text.contains("Switch"), "missing Switch button:\n{text}");
        assert!(text.contains("Delete"), "missing Delete button:\n{text}");
        assert!(
            !text.contains("Rename"),
            "inactive local card must omit Rename button:\n{text}"
        );
        assert!(
            text.contains("Add Account"),
            "missing Add Account button:\n{text}"
        );
    }

    #[test]
    fn inactive_local_account_card_shows_only_basic_info_and_actions() {
        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();
        app.session
            .execute(
                "profile.completeFirstAccess",
                &serde_json::json!({ "nickname": "Primary" }),
            )
            .unwrap();
        let _ = app
            .session
            .execute(
                "profile.create",
                &serde_json::json!({ "nickname": "Secondary", "switch_now": false }),
            )
            .unwrap();
        crate::open_profile_drawer(&mut app);

        let (text, shapes) = render_profile_frames(&ctx, &mut app, 0.0, 8);
        assert!(text.contains("Other Accounts"), "\n{text}");
        assert!(text.contains("Local (1)"), "\n{text}");
        assert!(text.contains("Secondary"), "\n{text}");
        assert!(text.contains("0 notebooks"), "\n{text}");
        assert!(text.contains("Switch"), "\n{text}");
        assert!(text.contains("Delete"), "\n{text}");
        assert!(
            !text.contains("Rename"),
            "inactive local card must not show Rename:\n{text}"
        );

        click_profile_button(&ctx, &mut app, &shapes, "Switch", 0.50);
        assert_eq!(
            app.session
                .active_local_profile()
                .map(|p| p.nickname.as_str()),
            Some("Secondary")
        );
    }

    #[test]
    fn local_profile_delete_requires_explicit_confirmation_before_removing_profile() {
        fn find_all_text_centers(shapes: &[ClippedShape], target: &str) -> Vec<egui::Pos2> {
            fn visit(shape: &Shape, target: &str, out: &mut Vec<egui::Pos2>) {
                match shape {
                    Shape::Text(text) if text.galley.text() == target => {
                        out.push(text.visual_bounding_rect().center());
                    }
                    Shape::Vec(items) => {
                        for item in items {
                            visit(item, target, out);
                        }
                    }
                    _ => {}
                }
            }
            let mut out = Vec::new();
            for clipped in shapes {
                let mut found = Vec::new();
                visit(&clipped.shape, target, &mut found);
                for pos in found {
                    if clipped.clip_rect.contains(pos) {
                        out.push(pos);
                    }
                }
            }
            out
        }

        fn run_profile_screen(
            ctx: &egui::Context,
            app: &mut PaperCraftApp,
            events: Vec<egui::Event>,
            t0: &mut f64,
        ) -> (String, Vec<ClippedShape>) {
            *t0 += 0.05;
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 800.0),
                )),
                time: Some(*t0),
                predicted_dt: 0.05,
                events,
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                crate::theme::apply_visuals(ui.ctx(), app.session.prefs.theme);
                crate::inspector::show(app, ui);
            });
            let text = collect_text(&out.shapes);
            let shapes = out.shapes.clone();
            out.drop_without_applying_deltas();
            (text, shapes)
        }

        fn click_pos(ctx: &egui::Context, app: &mut PaperCraftApp, pos: egui::Pos2, t0: &mut f64) {
            for pressed in [true, false] {
                let _ = run_profile_screen(
                    ctx,
                    app,
                    vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    t0,
                );
            }
        }

        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();
        app.session
            .execute(
                "profile.completeFirstAccess",
                &serde_json::json!({ "nickname": "Primary" }),
            )
            .unwrap();
        let created = app
            .session
            .execute(
                "profile.create",
                &serde_json::json!({ "nickname": "SideNotes", "switch_now": false }),
            )
            .unwrap();
        let side_id = created["localProfileId"].as_str().unwrap().to_string();
        assert_eq!(app.session.accessible_local_profiles().len(), 2);

        crate::open_profile_drawer(&mut app);
        app.view.account.profile_section = super::ProfileSection::Accounts;

        fn find_delete_btn_near(shapes: &[ClippedShape], label: &str) -> egui::Pos2 {
            let target_y = find_all_text_centers(shapes, label)
                .into_iter()
                .next()
                .expect("target profile label")
                .y;
            find_all_text_centers(shapes, "Delete")
                .into_iter()
                .filter(|p| p.y >= target_y)
                .min_by(|a, b| {
                    (a.y - target_y)
                        .partial_cmp(&(b.y - target_y))
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
                .expect("Delete button for target profile")
        }

        let mut t = 0.0_f64;
        let mut shapes = Vec::new();
        for _ in 0..8 {
            shapes = run_profile_screen(&ctx, &mut app, Vec::new(), &mut t).1;
        }

        // 1. Clicking Delete opens typed `I agree <name>` confirmation and keeps both profiles intact.
        click_pos(
            &ctx,
            &mut app,
            find_delete_btn_near(&shapes, "SideNotes"),
            &mut t,
        );
        assert_eq!(
            app.view.account.pending_delete_profile_id.as_deref(),
            Some(side_id.as_str())
        );
        assert_eq!(app.session.accessible_local_profiles().len(), 2);

        let _ = run_profile_screen(&ctx, &mut app, Vec::new(), &mut t);
        let (confirm_text, _) = run_profile_screen(&ctx, &mut app, Vec::new(), &mut t);
        assert!(
            confirm_text.contains("Delete Local Profile?"),
            "\n{confirm_text}"
        );
        assert!(
            confirm_text.contains("I agree SideNotes"),
            "\n{confirm_text}"
        );
        assert!(confirm_text.contains("Delete Profile"), "\n{confirm_text}");

        // 2. Paste attempts (Event::Paste and Ctrl+V) must be blocked with a clear hint.
        let _ = run_profile_screen(
            &ctx,
            &mut app,
            vec![
                egui::Event::Paste("I agree SideNotes".to_string()),
                egui::Event::Key {
                    key: egui::Key::V,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::CTRL,
                },
            ],
            &mut t,
        );
        let (paste_text, _) = run_profile_screen(&ctx, &mut app, Vec::new(), &mut t);
        assert!(app.view.account.delete_profile_confirm_input.is_empty());
        assert!(app.view.account.delete_profile_paste_blocked);
        assert!(
            paste_text.contains("Copy/paste is disabled — type it manually"),
            "missing paste-blocked warning:\n{paste_text}"
        );

        // 3. Wrong manual phrase keeps Delete Profile disabled and preserves SideNotes.
        let _ = run_profile_screen(
            &ctx,
            &mut app,
            vec![egui::Event::Text("yes delete SideNotes".to_string())],
            &mut t,
        );
        let (_, wrong_shapes) = run_profile_screen(&ctx, &mut app, Vec::new(), &mut t);
        let disabled_btn = find_all_text_centers(&wrong_shapes, "Delete Profile")
            .into_iter()
            .next()
            .expect("Delete Profile button");
        click_pos(&ctx, &mut app, disabled_btn, &mut t);
        assert_eq!(app.session.accessible_local_profiles().len(), 2);
        assert_eq!(
            app.view.account.pending_delete_profile_id.as_deref(),
            Some(side_id.as_str())
        );

        // 4. Clicking Cancel clears confirmation input/flags and preserves SideNotes.
        let (_, cancel_shapes) = run_profile_screen(&ctx, &mut app, Vec::new(), &mut t);
        let cancel_btn = find_all_text_centers(&cancel_shapes, "Cancel")
            .into_iter()
            .next()
            .expect("Cancel button");
        click_pos(&ctx, &mut app, cancel_btn, &mut t);
        assert!(app.view.account.pending_delete_profile_id.is_none());
        assert!(app.view.account.delete_profile_confirm_input.is_empty());
        assert!(!app.view.account.delete_profile_paste_blocked);
        assert_eq!(app.session.accessible_local_profiles().len(), 2);

        // 5. Re-opening confirmation, typing exact `I agree SideNotes`, and confirming deletes SideNotes.
        let (_, shapes_reopen) = run_profile_screen(&ctx, &mut app, Vec::new(), &mut t);
        click_pos(
            &ctx,
            &mut app,
            find_delete_btn_near(&shapes_reopen, "SideNotes"),
            &mut t,
        );
        let _ = run_profile_screen(&ctx, &mut app, Vec::new(), &mut t);
        let _ = run_profile_screen(&ctx, &mut app, Vec::new(), &mut t);
        let _ = run_profile_screen(
            &ctx,
            &mut app,
            vec![egui::Event::Text(local_profile_delete_confirmation_phrase(
                "SideNotes",
            ))],
            &mut t,
        );
        let _ = run_profile_screen(&ctx, &mut app, Vec::new(), &mut t);
        let (_, shapes_confirm2) = run_profile_screen(&ctx, &mut app, Vec::new(), &mut t);
        assert_eq!(
            app.view.account.delete_profile_confirm_input,
            local_profile_delete_confirmation_phrase("SideNotes")
        );
        assert!(!app.view.account.delete_profile_paste_blocked);
        let confirm_btn = find_all_text_centers(&shapes_confirm2, "Delete Profile")
            .into_iter()
            .next()
            .expect("enabled Delete Profile button");
        click_pos(&ctx, &mut app, confirm_btn, &mut t);

        assert!(app.view.account.pending_delete_profile_id.is_none());
        assert!(app.view.account.delete_profile_confirm_input.is_empty());
        assert_eq!(app.session.accessible_local_profiles().len(), 1);
        assert_eq!(
            app.view.account.status_message.as_deref(),
            Some("Deleted local profile 'SideNotes'.")
        );
    }

    #[test]
    fn expired_session_renders_inline_reauth_form_in_profile() {
        let ctx = egui::Context::default();
        let session = papercraft_engine::Session::open_web_cache(None);
        let mut app = PaperCraftApp::new(session, crate::PlatformHooks::default());
        app.view.active_modal = None;
        let acct = test_account("u-reauth-ui", "reauth@example.com");
        let pull = SyncPullResponse {
            server_cursor: 1,
            user: acct.user.clone(),
            notebooks: Vec::new(),
            folders: Vec::new(),
            studio_prefs: None,
            session_state: None,
            e2ee_state: Default::default(),
            encryption_mode: Default::default(),
            e2ee_key_bundle: None,
        };
        app.session.enter_online_server_session(acct, pull);
        app.session
            .execute(
                "notebook.create",
                &serde_json::json!({ "title": "Offline Before Expire" }),
            )
            .unwrap();
        app.session
            .record_session_expired("Session expired".to_string());
        crate::open_profile_drawer(&mut app);

        let (text, _) = render_profile_frames(&ctx, &mut app, 0.0, 8);
        assert!(
            text.contains("Session Expired — Sign In Again"),
            "missing inline expired-session header:\n{text}"
        );
        assert!(
            text.contains("1 offline change is queued locally"),
            "missing pending offline count in re-auth box:\n{text}"
        );
        assert!(
            text.contains("Sign In & Sync"),
            "missing Sign In & Sync button:\n{text}"
        );
    }

    #[test]
    fn startup_account_picker_respects_option_a_dismissibility_and_toggle() {
        let ctx = egui::Context::default();
        let mut session = papercraft_engine::Session::open_web_cache(None);
        session.dismiss_welcome_banner();
        let mut app = PaperCraftApp::new(session, crate::PlatformHooks::default());

        assert_eq!(app.view.active_modal, None);
        assert!(app.session.needs_initial_nickname());
        assert!(!app.session.has_any_saved_accounts());
        assert!(!app.session.should_show_startup_account_picker());
        modal::open(&mut app, modal::ActiveModal::FirstAccessNickname);

        let initial_text = render_modal_settled(&ctx, &mut app);
        assert!(
            initial_text.contains("Welcome to PaperCraft"),
            "{initial_text}"
        );
        assert!(initial_text.contains("Start Session"), "{initial_text}");
        assert!(
            initial_text.contains("Enter nickname..."),
            "missing generic nickname placeholder:\n{initial_text}"
        );
        assert!(
            !initial_text.contains("Alyx") && !initial_text.contains("Jordan"),
            "nickname prompt must not suggest specific names:\n{initial_text}"
        );

        // Create the first local account -> remember-last-account is enabled by default so subsequent launches skip the picker.
        crate::sync_worker::create_local_account_and_switch(&mut app, &ctx, "LocalOne").unwrap();
        assert!(!app.session.needs_initial_nickname());
        assert!(app.session.has_any_saved_accounts());
        assert!(app.session.has_loaded_workspace());
        assert!(app.session.skip_account_picker_on_startup());
        assert!(!app.session.should_show_startup_account_picker());

        // Re-open picker as Switch Account -> now dismissible, shows Local badge, Active pill, and Option A switch.
        modal::open(&mut app, modal::ActiveModal::SelectLocalAccount);
        assert!(modal::is_account_picker_dismissible(&app));
        let switch_text = render_modal_settled(&ctx, &mut app);
        assert!(switch_text.contains("Switch Account"), "{switch_text}");
        assert!(switch_text.contains("LocalOne"), "{switch_text}");
        assert!(switch_text.contains("Active"), "{switch_text}");
        assert!(switch_text.contains("Continue"), "{switch_text}");
        assert!(switch_text.contains("Cancel"), "{switch_text}");
        assert!(
            switch_text.contains("Skip account picker on startup"),
            "{switch_text}"
        );

        // Toggling startup preference off updates the engine session immediately.
        let mut shapes = Vec::new();
        for step in 0..4 {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280.0, 800.0),
                    )),
                    time: Some(0.5 + f64::from(step) * 0.04),
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    modal::show(&mut app, ui);
                },
            );
            shapes = out.shapes.clone();
            out.drop_without_applying_deltas();
        }
        let check_pos = find_profile_button_center(&shapes, "Skip account picker on startup");
        for (pressed, t) in [(true, 0.7), (false, 0.74)] {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280.0, 800.0),
                    )),
                    time: Some(t),
                    events: vec![
                        egui::Event::PointerMoved(check_pos),
                        egui::Event::PointerButton {
                            pos: check_pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    modal::show(&mut app, ui);
                },
            );
            out.drop_without_applying_deltas();
        }
        assert!(!app.session.skip_account_picker_on_startup());
        assert!(app.session.should_show_startup_account_picker());
    }

    #[test]
    fn direct_cloud_switch_with_pending_edits_warns_and_preserves_cache() {
        use std::sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        };

        let ctx = egui::Context::default();
        let login_dispatches = Arc::new(AtomicUsize::new(0));
        let login_clone = Arc::clone(&login_dispatches);
        let hooks = crate::PlatformHooks {
            web_sync_dispatch: Some(Box::new(move |cmd, _tx, _ctx| {
                if matches!(cmd, crate::sync_worker::SyncWorkerCommand::Login { .. }) {
                    login_clone.fetch_add(1, Ordering::Relaxed);
                }
            })),
            ..crate::PlatformHooks::default()
        };
        let session = papercraft_engine::Session::open_web_cache(None);
        let mut app = PaperCraftApp::new(session, hooks);
        app.view.active_modal = None;

        let acct_a = test_account("u-cloud-a", "alice@example.com");
        let pull_a = SyncPullResponse {
            server_cursor: 1,
            user: acct_a.user.clone(),
            notebooks: Vec::new(),
            folders: Vec::new(),
            studio_prefs: None,
            session_state: None,
            e2ee_state: Default::default(),
            encryption_mode: Default::default(),
            e2ee_key_bundle: None,
        };
        app.session.enter_online_server_session(acct_a, pull_a);
        app.session
            .execute(
                "notebook.create",
                &serde_json::json!({ "title": "Unsynced Sketch" }),
            )
            .unwrap();
        assert_eq!(app.session.cloud_pending_changes_count(), 1);

        modal::open(&mut app, modal::ActiveModal::AddAccount);
        app.view.account.add_account_mode = super::AddAccountMode::Server;
        app.view.account.email_or_username = "bob@example.com".to_string();
        app.view.account.password = "SecretPass1!".to_string();

        // Trying to switch to Bob sets pending_unsynced_switch instead of dispatching Login immediately.
        super::submit_auth_request(&mut app, &ctx);
        assert_eq!(login_dispatches.load(Ordering::Relaxed), 0);
        assert!(app.view.account.pending_unsynced_switch.is_some());

        let mut warn_text = String::new();
        let mut warn_shapes = Vec::new();
        for step in 0..8 {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280.0, 800.0),
                    )),
                    time: Some(f64::from(step) * 0.04),
                    predicted_dt: 0.04,
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    modal::show(&mut app, ui);
                },
            );
            warn_text = collect_text(&out.shapes);
            warn_shapes = out.shapes.clone();
            out.drop_without_applying_deltas();
        }
        assert!(
            warn_text.contains("Unsynced Changes on Current Account"),
            "{warn_text}"
        );
        assert!(warn_text.contains("Sync Now First"), "{warn_text}");
        assert!(warn_text.contains("Switch Anyway"), "{warn_text}");

        let btn_pos = find_profile_button_center(&warn_shapes, "Switch Anyway");
        for (pressed, offset) in [(true, 0.40), (false, 0.42)] {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280.0, 800.0),
                    )),
                    time: Some(offset),
                    events: vec![
                        egui::Event::PointerMoved(btn_pos),
                        egui::Event::PointerButton {
                            pos: btn_pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    modal::show(&mut app, ui);
                },
            );
            out.drop_without_applying_deltas();
        }
        assert!(app.view.account.pending_unsynced_switch.is_none());
        assert_eq!(login_dispatches.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn self_hosted_server_card_renders_website_download_link_and_opens_papercraft_ink() {
        use std::sync::{Arc, Mutex};

        let opened: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let opened_hook = Arc::clone(&opened);
        let hooks = crate::PlatformHooks {
            open_url: Some(Box::new(move |url| {
                opened_hook.lock().unwrap().push(url.to_string());
            })),
            ..crate::PlatformHooks::default()
        };
        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::new(papercraft_engine::Session::default(), hooks);
        let acct = test_account("u-links", "alex@example.com");
        let pull = SyncPullResponse {
            server_cursor: 0,
            user: acct.user.clone(),
            notebooks: Vec::new(),
            folders: Vec::new(),
            studio_prefs: None,
            session_state: None,
            e2ee_state: Default::default(),
            encryption_mode: Default::default(),
            e2ee_key_bundle: None,
        };
        app.session.enter_online_server_session(acct, pull);
        modal::open(&mut app, modal::ActiveModal::AccountSync);
        app.view.account.edit_server_section = super::EditServerSection::SyncServer;

        let mut text = String::new();
        let mut shapes = Vec::new();
        for step in 0..8 {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280.0, 800.0),
                    )),
                    time: Some(f64::from(step) * 0.04),
                    predicted_dt: 0.04,
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    modal::show(&mut app, ui);
                },
            );
            text = collect_text(&out.shapes);
            shapes = out.shapes.clone();
            out.drop_without_applying_deltas();
        }
        assert!(text.contains("papercraft.ink"), "{text}");
        assert!(text.contains("GitHub"), "{text}");

        let pos = find_profile_button_center(&shapes, "papercraft.ink");
        for (pressed, offset) in [(true, 0.35), (false, 0.38)] {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280.0, 800.0),
                    )),
                    time: Some(offset),
                    events: vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    modal::show(&mut app, ui);
                },
            );
            out.drop_without_applying_deltas();
        }
        assert_eq!(
            *opened.lock().unwrap(),
            vec![crate::WEBSITE_URL.to_string()]
        );
    }

    #[test]
    fn add_account_server_and_local_sync_render_website_download_link() {
        use std::sync::{Arc, Mutex};

        let opened: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let opened_hook = Arc::clone(&opened);
        let hooks = crate::PlatformHooks {
            open_url: Some(Box::new(move |url| {
                opened_hook.lock().unwrap().push(url.to_string());
            })),
            ..crate::PlatformHooks::default()
        };
        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::new(papercraft_engine::Session::default(), hooks);
        let _ = app.session.execute(
            "profile.completeFirstAccess",
            &serde_json::json!({ "nickname": "Ana" }),
        );

        let mut now = 0.0_f64;
        let run_modal = |app: &mut PaperCraftApp, now: &mut f64| -> (String, Vec<ClippedShape>) {
            let mut text = String::new();
            let mut shapes = Vec::new();
            for _ in 0..8 {
                *now += 0.04;
                let out = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(1280.0, 800.0),
                        )),
                        time: Some(*now),
                        predicted_dt: 0.04,
                        ..Default::default()
                    },
                    |ui| {
                        crate::theme::apply_light_visuals(ui.ctx());
                        modal::show(app, ui);
                    },
                );
                text = collect_text(&out.shapes);
                shapes = out.shapes.clone();
                out.drop_without_applying_deltas();
            }
            (text, shapes)
        };

        // Add Account -> Sync Server -> Sign In
        modal::open(&mut app, modal::ActiveModal::AddAccount);
        app.view.account.add_account_mode = super::AddAccountMode::Server;
        app.view.account.tab = AuthTab::SignIn;
        let (sign_in_text, sign_in_shapes) = run_modal(&mut app, &mut now);
        assert!(sign_in_text.contains("Need the server?"), "{sign_in_text}");
        assert!(sign_in_text.contains("papercraft.ink"), "{sign_in_text}");
        assert!(sign_in_text.contains("GitHub"), "{sign_in_text}");

        // Positioned below the recovery-code link in Sign In.
        let recovery_pos =
            find_profile_button_center(&sign_in_shapes, "Have a recovery code from the server?");
        let site_pos = find_profile_button_center(&sign_in_shapes, "papercraft.ink");
        assert!(
            site_pos.y > recovery_pos.y,
            "expected papercraft.ink below recovery link: site={site_pos:?}, recovery={recovery_pos:?}"
        );

        // Clicking papercraft.ink opens WEBSITE_URL.
        for pressed in [true, false] {
            now += 0.04;
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280.0, 800.0),
                    )),
                    time: Some(now),
                    events: vec![
                        egui::Event::PointerMoved(site_pos),
                        egui::Event::PointerButton {
                            pos: site_pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    modal::show(&mut app, ui);
                },
            );
            out.drop_without_applying_deltas();
        }
        assert_eq!(
            *opened.lock().unwrap(),
            vec![crate::WEBSITE_URL.to_string()]
        );

        // Add Account -> Sync Server -> Create Account
        app.view.account.tab = AuthTab::CreateAccount;
        let (create_text, _) = run_modal(&mut app, &mut now);
        assert!(create_text.contains("papercraft.ink"), "{create_text}");

        // Edit Local Account -> Sync to Server
        modal::open(&mut app, modal::ActiveModal::AccountSync);
        app.view.account.edit_local_section = super::EditLocalSection::SyncToServer;
        let (convert_text, _) = run_modal(&mut app, &mut now);
        assert!(convert_text.contains("papercraft.ink"), "{convert_text}");
    }

    #[test]
    fn accounts_tab_stacks_cleanly_in_drawer_and_picker_splits_responsively() {
        let ctx = egui::Context::default();
        let session = papercraft_engine::Session::open_web_cache(None);
        let mut app = PaperCraftApp::new(session, crate::PlatformHooks::default());
        app.view.active_modal = None;
        app.session
            .execute(
                "profile.completeFirstAccess",
                &serde_json::json!({ "nickname": "LocalOne" }),
            )
            .unwrap();
        let acct = test_account("u-split-srv", "cloud.one@example.com");
        let pull = SyncPullResponse {
            server_cursor: 0,
            user: acct.user.clone(),
            notebooks: Vec::new(),
            folders: Vec::new(),
            studio_prefs: None,
            session_state: None,
            e2ee_state: Default::default(),
            encryption_mode: Default::default(),
            e2ee_key_bundle: None,
        };
        app.session.enter_online_server_session(acct, pull);
        app.session.sign_out_from_server_session();
        crate::open_profile_drawer(&mut app);

        for (idx, (theme, w)) in [
            (papercraft_doc::UiTheme::Light, 1280.0_f32),
            (papercraft_doc::UiTheme::Dark, 1280.0_f32),
            (papercraft_doc::UiTheme::Light, 360.0_f32),
        ]
        .into_iter()
        .enumerate()
        {
            let _ = app.session.execute(
                "theme.set",
                &serde_json::json!({ "theme": if theme == papercraft_doc::UiTheme::Light { "Light" } else { "Dark" } }),
            );
            let mut shapes = Vec::new();
            let mut text = String::new();
            for step in 0..8 {
                let out = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(w, 800.0),
                        )),
                        time: Some(idx as f64 + f64::from(step) * 0.05),
                        predicted_dt: 0.05,
                        ..Default::default()
                    },
                    |ui| {
                        crate::theme::apply_visuals(ui.ctx(), app.session.prefs.theme);
                        crate::inspector::show(&mut app, ui);
                    },
                );
                shapes = out.shapes.clone();
                text = collect_text(&shapes);
                out.drop_without_applying_deltas();
            }
            let expected_add_lbl = if w >= 540.0 { "Add Account" } else { "Add" };
            assert!(text.contains(expected_add_lbl), "{text}");
            assert!(
                !text.contains("Local (0)") && !text.contains("Local Accounts (0)"),
                "empty Local group must not render: {text}"
            );
            let header_title = find_profile_button_center(&shapes, "Profile & Settings");
            let local_one = find_profile_button_center(&shapes, "LocalOne");
            let other_accts = find_profile_button_center(&shapes, "Other Accounts");
            let add_btn = find_profile_button_center(&shapes, expected_add_lbl);
            let server = find_profile_button_center(&shapes, "Server (1)");
            assert!(
                add_btn.y < local_one.y && local_one.y < other_accts.y && other_accts.y < server.y,
                "expected Add Account above active card above Other Accounts above Server ({theme:?}, w={w}): add={add_btn:?}, active={local_one:?}, other={other_accts:?}, server={server:?}\n{text}"
            );
            assert!(
                (add_btn.y - header_title.y).abs() < 12.0 && add_btn.x > header_title.x,
                "expected Add Account aligned on right of Profile & Settings header ({theme:?}, w={w}): add={add_btn:?}, header={header_title:?}\n{text}"
            );
            assert!(add_btn.x <= w, "Add Account overflowed {w}: {add_btn:?}");
        }

        // Choose/Switch Account modal also splits Local (left) and Server (right) at 1280x800.
        modal::open(&mut app, modal::ActiveModal::SelectLocalAccount);
        let mut modal_shapes = Vec::new();
        for step in 0..8 {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280.0, 800.0),
                    )),
                    time: Some(4.0 + f64::from(step) * 0.05),
                    predicted_dt: 0.05,
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_visuals(ui.ctx(), app.session.prefs.theme);
                    modal::show(&mut app, ui);
                },
            );
            modal_shapes = out.shapes.clone();
            out.drop_without_applying_deltas();
        }
        let local_m = find_profile_button_center(&modal_shapes, "Local Accounts (1)");
        let server_m = find_profile_button_center(&modal_shapes, "Server Accounts (1)");
        assert!(
            local_m.x + 120.0 < server_m.x,
            "expected modal Local column left of Server column: local={local_m:?}, server={server_m:?}"
        );
        assert!(
            (local_m.y - server_m.y).abs() < 24.0,
            "expected modal split column headers aligned horizontally: local={local_m:?}, server={server_m:?}"
        );
    }

    #[test]
    fn add_account_modal_switches_cleanly_and_creates_local_account() {
        let ctx = egui::Context::default();
        let session = papercraft_engine::Session::open_web_cache(None);
        let mut app = PaperCraftApp::new(session, crate::PlatformHooks::default());
        app.session
            .execute(
                "profile.completeFirstAccess",
                &serde_json::json!({ "nickname": "Personal" }),
            )
            .unwrap();
        crate::open_profile_drawer(&mut app);

        let (_, drawer_shapes) = render_profile_frames(&ctx, &mut app, 0.0, 8);
        click_profile_button(&ctx, &mut app, &drawer_shapes, "Add Account", 0.35);
        assert_eq!(app.view.active_modal, Some(modal::ActiveModal::AddAccount));
        assert_eq!(
            app.view.account.add_account_mode,
            super::AddAccountMode::Server
        );

        fn render_modal_at(ctx: &egui::Context, app: &mut PaperCraftApp, start_t: f64) -> String {
            let mut text = String::new();
            for step in 0..6 {
                let out = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(1280.0, 800.0),
                        )),
                        time: Some(start_t + f64::from(step) * 0.05),
                        predicted_dt: 0.05,
                        ..Default::default()
                    },
                    |ui| {
                        crate::theme::apply_light_visuals(ui.ctx());
                        modal::show(app, ui);
                    },
                );
                text = collect_text(&out.shapes);
                out.drop_without_applying_deltas();
            }
            text
        }

        let server_text = render_modal_at(&ctx, &mut app, 0.50);
        assert!(server_text.contains("Sync Server"), "{server_text}");
        assert!(server_text.contains("Local Account"), "{server_text}");
        assert!(server_text.contains("Server URL"), "{server_text}");
        assert!(
            !server_text.contains("Sync Server Not Configured"),
            "{server_text}"
        );
        assert!(!server_text.contains("Open Sync Settings"), "{server_text}");

        app.view.account.add_account_mode = super::AddAccountMode::Local;
        let local_text = render_modal_at(&ctx, &mut app, 1.00);
        assert!(local_text.contains("Local Account"), "{local_text}");
        assert!(local_text.contains("Create Local Account"), "{local_text}");

        app.view.account.new_profile_name = "StudioWork".to_string();
        assert!(super::submit_add_local_account(&mut app, &ctx));
        assert_eq!(
            app.session
                .active_local_profile()
                .map(|p| p.nickname.as_str()),
            Some("StudioWork")
        );
    }

    #[test]
    fn account_icon_and_colors_distinguish_local_online_and_offline_server() {
        for t in [crate::theme::Tokens::light(), crate::theme::Tokens::dark()] {
            let (local_icon, local_fg, _, _) = super::account_icon_and_colors(false, false, &t);
            assert_eq!(local_icon, crate::icons::Icon::Account);
            assert_eq!(local_fg, t.accent);

            let (srv_on_icon, srv_on_fg, _, _) = super::account_icon_and_colors(true, true, &t);
            assert_eq!(srv_on_icon, crate::icons::Icon::Server);
            assert_eq!(srv_on_fg, t.success_fg);

            let (srv_off_icon, srv_off_fg, _, _) = super::account_icon_and_colors(true, false, &t);
            assert_eq!(srv_off_icon, crate::icons::Icon::Server);
            assert_ne!(srv_off_fg, srv_on_fg);
            assert!(srv_off_fg.a() < 255);

            let (avatar_on_icon, avatar_on_fg, _, _) =
                super::account_avatar_icon_and_colors(true, true, &t);
            assert_eq!(avatar_on_icon, crate::icons::Icon::Account);
            assert_eq!(avatar_on_fg, t.success_fg);

            let (avatar_off_icon, avatar_off_fg, _, _) =
                super::account_avatar_icon_and_colors(true, false, &t);
            assert_eq!(avatar_off_icon, crate::icons::Icon::Account);
            assert_eq!(avatar_off_fg, srv_off_fg);
        }
    }

    #[test]
    fn unconfigured_server_starts_empty_and_saves_url_on_submit() {
        use std::sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        };

        let ctx = egui::Context::default();
        let login_dispatches = Arc::new(AtomicUsize::new(0));
        let probe_dispatches = Arc::new(AtomicUsize::new(0));
        let login_clone = Arc::clone(&login_dispatches);
        let probe_clone = Arc::clone(&probe_dispatches);
        let hooks = crate::PlatformHooks {
            web_sync_dispatch: Some(Box::new(move |cmd, _tx, _ctx| match cmd {
                crate::sync_worker::SyncWorkerCommand::Login { .. } => {
                    login_clone.fetch_add(1, Ordering::Relaxed);
                }
                crate::sync_worker::SyncWorkerCommand::TestConnection { .. } => {
                    probe_clone.fetch_add(1, Ordering::Relaxed);
                }
                _ => {}
            })),
            ..crate::PlatformHooks::default()
        };
        let mut session = papercraft_engine::Session::open_web_cache(None);
        session
            .execute(
                "profile.completeFirstAccess",
                &serde_json::json!({ "nickname": "Solo" }),
            )
            .unwrap();
        let prof_id = session
            .active_local_profile()
            .unwrap()
            .local_profile_id
            .clone();
        let mut app = PaperCraftApp::new(session, hooks);
        assert!(!app.session.is_server_configured());

        // Zero-telemetry invariant: opening AddAccount with no configured server starts blank
        // and never dispatches unsolicited TestConnection probes.
        modal::open(&mut app, modal::ActiveModal::AddAccount);
        app.view.account.add_account_mode = super::AddAccountMode::Server;
        assert!(app.view.account.server_url.is_empty());
        let _ = render_modal_settled(&ctx, &mut app);
        assert_eq!(probe_dispatches.load(Ordering::Relaxed), 0);

        // Attempting Sign In with empty URL prompts for Server URL cleanly.
        app.view.account.email_or_username = "alice@example.com".to_string();
        app.view.account.password = "SecretPass1!".to_string();
        super::submit_auth_request(&mut app, &ctx);
        assert_eq!(login_dispatches.load(Ordering::Relaxed), 0);
        let err_msg = app.view.account.error_message.clone().unwrap_or_default();
        assert!(err_msg.contains("server URL"), "{err_msg}");

        // ConvertLocalAccount with empty URL also fails with a Server URL message.
        app.view.account.convert_source_profile_id = prof_id;
        app.view.account.convert_source_nickname = "Solo".to_string();
        app.view.account.convert_email = "alice@example.com".to_string();
        app.view.account.convert_password = "SecretPass1!".to_string();
        app.view.account.convert_confirm_password = "SecretPass1!".to_string();
        super::submit_convert_local_account(&mut app, &ctx);
        let conv_err = app.view.account.convert_error.clone().unwrap_or_default();
        assert!(conv_err.contains("server URL"), "{conv_err}");

        // Typing a server URL allows immediate submit and persists the preference automatically.
        app.view.account.server_url = DEFAULT_SERVER_URL.to_string();
        app.view.account.error_message = None;
        super::submit_auth_request(&mut app, &ctx);
        assert_eq!(login_dispatches.load(Ordering::Relaxed), 1);
        assert!(app.session.is_server_configured());
    }

    #[test]
    fn unified_account_modal_keeps_fixed_dimensions_across_all_states_light_and_dark() {
        let vp = egui::vec2(1280.0, 800.0);
        for theme in [
            papercraft_doc::UiTheme::Light,
            papercraft_doc::UiTheme::Dark,
        ] {
            let ctx = egui::Context::default();
            let mut app = PaperCraftApp::default();
            app.session.prefs.theme = theme;
            let _ = app.session.execute(
                "profile.completeFirstAccess",
                &serde_json::json!({ "nickname": "Ana" }),
            );

            let has_brand_logo_mesh = |shapes: &[ClippedShape]| -> bool {
                fn visit(shape: &Shape) -> bool {
                    match shape {
                        Shape::Mesh(m) => m.texture_id != egui::TextureId::Managed(0),
                        Shape::Vec(items) => items.iter().any(visit),
                        _ => false,
                    }
                }
                shapes.iter().any(|c| visit(&c.shape))
            };
            let run_frame_shapes = |app: &mut PaperCraftApp,
                                    active: modal::ActiveModal,
                                    screen_size: egui::Vec2|
             -> (egui::Rect, String, bool, Vec<ClippedShape>) {
                let mut rect = egui::Rect::NOTHING;
                let mut text = String::new();
                let mut has_logo = false;
                let mut last_shapes = Vec::new();
                for step in 0..8 {
                    let out = ctx.run_ui(
                        egui::RawInput {
                            screen_rect: Some(egui::Rect::from_min_size(
                                egui::Pos2::ZERO,
                                screen_size,
                            )),
                            time: Some(f64::from(step) * 0.06),
                            predicted_dt: 0.06,
                            ..Default::default()
                        },
                        |ui| {
                            crate::theme::apply_visuals(ui.ctx(), theme);
                            modal::show(app, ui);
                        },
                    );
                    text = collect_text(&out.shapes);
                    has_logo = has_brand_logo_mesh(&out.shapes);
                    last_shapes = out.shapes.clone();
                    out.drop_without_applying_deltas();
                    rect = ctx
                        .data(|d| {
                            d.get_temp::<egui::Rect>(egui::Id::unique((
                                "papercraft_test_modal_rect",
                                active.id_tag(),
                            )))
                        })
                        .unwrap_or(egui::Rect::NOTHING);
                }
                (rect, text, has_logo, last_shapes)
            };
            let run_frame = |app: &mut PaperCraftApp,
                             active: modal::ActiveModal|
             -> (egui::Vec2, String, bool) {
                let (rect, text, has_logo, _) = run_frame_shapes(app, active, vp);
                (rect.size(), text, has_logo)
            };

            let assert_rail_brand_layout =
                |shapes: &[ClippedShape], modal_rect: egui::Rect, label: &str| {
                    fn find_text(
                        shapes: &[ClippedShape],
                        needle: &str,
                    ) -> Option<(egui::Rect, usize)> {
                        fn visit(shape: &Shape, needle: &str) -> Option<(egui::Rect, usize)> {
                            match shape {
                                Shape::Text(ts) if ts.galley.text() == needle => {
                                    Some((ts.visual_bounding_rect(), ts.galley.rows.len()))
                                }
                                Shape::Vec(items) => items.iter().find_map(|s| visit(s, needle)),
                                _ => None,
                            }
                        }
                        shapes.iter().find_map(|c| visit(&c.shape, needle))
                    }
                    fn find_logo_rect(shapes: &[ClippedShape]) -> Option<egui::Rect> {
                        fn visit(shape: &Shape) -> Option<egui::Rect> {
                            match shape {
                                Shape::Mesh(m) if m.texture_id != egui::TextureId::Managed(0) => {
                                    let b = m.calc_bounds();
                                    ((b.width() - super::UNIFIED_LEFT_RAIL_BRAND_BADGE_SIZE).abs()
                                        <= 1.5
                                        && (b.height() - super::UNIFIED_LEFT_RAIL_BRAND_BADGE_SIZE)
                                            .abs()
                                            <= 1.5)
                                        .then_some(b)
                                }
                                Shape::Vec(items) => items.iter().find_map(visit),
                                _ => None,
                            }
                        }
                        shapes.iter().find_map(|c| visit(&c.shape))
                    }
                    let inner_w = (modal_rect.width() - 2.0).max(160.0).floor();
                    let left_w = super::UNIFIED_LEFT_RAIL_W.min(inner_w * 0.36).floor();
                    let rail_right = modal_rect.left() + 1.0 + left_w;
                    let rail_content_right = rail_right - 18.0;

                    let logo_rect = find_logo_rect(shapes).unwrap_or_else(|| {
                        panic!("{label}: expected enlarged brand logo badge in {theme:?}")
                    });
                    let (wordmark_rect, wordmark_rows) = find_text(shapes, "Paper Craft")
                        .unwrap_or_else(|| {
                            panic!("{label}: expected Paper Craft wordmark in {theme:?}")
                        });
                    let (add_rect, _) = find_text(shapes, "Add Account").unwrap_or_else(|| {
                        panic!("{label}: expected Add Account heading in {theme:?}")
                    });
                    let (right_title_rect, _) =
                        find_text(shapes, "Sync Server").unwrap_or_else(|| {
                            panic!("{label}: expected Sync Server heading in {theme:?}")
                        });

                    assert_eq!(
                        wordmark_rows, 1,
                        "{label}: Paper Craft wrapped in {theme:?}"
                    );
                    assert!(
                        wordmark_rect.right() <= rail_content_right + 1.0,
                        "{label}: Paper Craft overflows left rail in {theme:?}: wordmark={wordmark_rect:?}, rail_content_right={rail_content_right}, modal={modal_rect:?}"
                    );
                    assert!(
                        (logo_rect.center().y - wordmark_rect.center().y).abs() <= 4.0,
                        "{label}: brand logo and wordmark vertically misaligned in {theme:?}: logo={logo_rect:?}, wordmark={wordmark_rect:?}"
                    );
                    assert!(
                        wordmark_rect.height() > add_rect.height()
                            && wordmark_rect.height() > right_title_rect.height(),
                        "{label}: expected Paper Craft wordmark to be more prominent than headings in {theme:?}: wordmark={wordmark_rect:?}, add={add_rect:?}, right={right_title_rect:?}"
                    );
                    assert!(
                        add_rect.top() > logo_rect.bottom(),
                        "{label}: Add Account overlaps brand logo in {theme:?}: add={add_rect:?}, logo={logo_rect:?}"
                    );
                };

            modal::open(&mut app, modal::ActiveModal::AddAccount);
            app.view.account.add_account_mode = super::AddAccountMode::Server;
            app.view.account.tab = AuthTab::SignIn;
            let (modal_rect, add_text, add_has_logo, add_shapes) =
                run_frame_shapes(&mut app, modal::ActiveModal::AddAccount, vp);
            let expected = modal_rect.size();
            assert!(
                add_text.contains("Paper") && add_text.contains("Craft"),
                "AddAccount modal must display PaperCraft wordmark in {theme:?}: {add_text}"
            );
            assert!(
                add_has_logo,
                "AddAccount modal must render PaperCraft brand logo texture in {theme:?}"
            );
            assert_rail_brand_layout(&add_shapes, modal_rect, "desktop_780");
            assert!(
                (expected.x - super::UNIFIED_ACCOUNT_MODAL_WIDTH).abs() <= 2.0
                    && (expected.y - super::UNIFIED_ACCOUNT_MODAL_HEIGHT).abs() <= 2.0,
                "unexpected unified modal size in {theme:?}: {expected:?}"
            );

            // Minimum split-layout modal width (640px inside 672px viewport).
            let (min_modal_rect, _, _, min_shapes) = run_frame_shapes(
                &mut app,
                modal::ActiveModal::AddAccount,
                egui::vec2(672.0, 600.0),
            );
            assert_rail_brand_layout(&min_shapes, min_modal_rect, "min_split_640");

            app.view.account.tab = AuthTab::CreateAccount;
            app.view.account.error_message =
                Some("Validation error message that must never resize the modal.".to_string());
            let (create_sz, _, _) = run_frame(&mut app, modal::ActiveModal::AddAccount);
            assert_eq!(create_sz, expected);

            app.view.account.password_reset.active = true;
            let (reset_sz, _, _) = run_frame(&mut app, modal::ActiveModal::AddAccount);
            assert_eq!(reset_sz, expected);

            app.view.account.password_reset.active = false;
            app.view.account.add_account_mode = super::AddAccountMode::Local;
            let (local_sz, _, _) = run_frame(&mut app, modal::ActiveModal::AddAccount);
            assert_eq!(local_sz, expected);

            modal::open(&mut app, modal::ActiveModal::AccountSync);
            app.view.account.edit_local_section = super::EditLocalSection::LocalProfile;
            let (edit_local_sz, edit_local_text, edit_local_has_logo) =
                run_frame(&mut app, modal::ActiveModal::AccountSync);
            assert_eq!(edit_local_sz, expected);
            assert!(
                edit_local_text.contains("Paper") && edit_local_text.contains("Craft"),
                "AccountSync Edit modal must display PaperCraft wordmark in {theme:?}: {edit_local_text}"
            );
            assert!(
                edit_local_has_logo,
                "AccountSync Edit modal must render PaperCraft brand logo texture in {theme:?}"
            );

            app.view.account.edit_local_section = super::EditLocalSection::SyncToServer;
            let (edit_convert_sz, _, _) = run_frame(&mut app, modal::ActiveModal::AccountSync);
            assert_eq!(edit_convert_sz, expected);

            let acct = test_account("u-fixed", "alex@example.com");
            let pull = SyncPullResponse {
                server_cursor: 0,
                user: acct.user.clone(),
                notebooks: Vec::new(),
                folders: Vec::new(),
                studio_prefs: None,
                session_state: None,
                e2ee_state: Default::default(),
                encryption_mode: Default::default(),
                e2ee_key_bundle: None,
            };
            app.session.enter_online_server_session(acct, pull);
            modal::open(&mut app, modal::ActiveModal::AccountSync);
            for section in [
                super::EditServerSection::Profile,
                super::EditServerSection::Security,
                super::EditServerSection::SyncServer,
            ] {
                app.view.account.edit_server_section = section;
                let (sz, edit_srv_text, edit_srv_has_logo) =
                    run_frame(&mut app, modal::ActiveModal::AccountSync);
                assert_eq!(sz, expected, "size drifted on {section:?} in {theme:?}");
                if section == super::EditServerSection::Profile {
                    assert!(
                        edit_srv_text.contains("Paper") && edit_srv_text.contains("Craft"),
                        "AccountSync server Edit modal must display PaperCraft wordmark in {theme:?}"
                    );
                    assert!(
                        edit_srv_has_logo,
                        "AccountSync server Edit modal must render PaperCraft brand logo texture in {theme:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn auto_server_url_probe_debounces_skips_empty_and_preserves_typing() {
        use std::sync::{Arc, Mutex};

        let probed = Arc::new(Mutex::new(Vec::<String>::new()));
        let probed_hook = Arc::clone(&probed);
        let hooks = crate::PlatformHooks {
            web_sync_dispatch: Some(Box::new(move |cmd, _tx, _ctx| {
                if let crate::sync_worker::SyncWorkerCommand::TestConnection { server_url } = cmd {
                    probed_hook.lock().unwrap().push(server_url);
                }
            })),
            ..crate::PlatformHooks::default()
        };
        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::new(papercraft_engine::Session::default(), hooks);
        modal::open(&mut app, modal::ActiveModal::AddAccount);
        app.view.account.add_account_mode = super::AddAccountMode::Server;

        // No manual Test/Verify/Save buttons in unified modal.
        let modal_text = render_modal_settled(&ctx, &mut app);
        assert!(!modal_text.lines().any(|l| l == "Test"), "{modal_text}");
        assert!(!modal_text.lines().any(|l| l == "Verify"), "{modal_text}");
        assert!(
            !modal_text.lines().any(|l| l == "Save Default"),
            "{modal_text}"
        );
        assert!(probed.lock().unwrap().is_empty());

        // Simulate typing a URL at t = 1.0: debounced, must NOT probe yet at t = 1.2.
        let raw_input_url = "http://127.0.0.1:8787/";
        app.view.account.server_url = raw_input_url.to_string();
        let run_step = |app: &mut PaperCraftApp, t: f64, changed: bool| {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280.0, 800.0),
                    )),
                    time: Some(t),
                    ..Default::default()
                },
                |ui| {
                    super::step_auto_server_url_probe(app, ui.ctx(), changed, false);
                },
            );
            out.drop_without_applying_deltas();
        };
        run_step(&mut app, 1.0, true);
        run_step(&mut app, 1.2, false);
        assert!(probed.lock().unwrap().is_empty());

        // After debounce (t = 1.6), exactly one normalized probe fires.
        run_step(&mut app, 1.6, false);
        assert_eq!(
            *probed.lock().unwrap(),
            vec![DEFAULT_SERVER_URL.to_string()]
        );

        // HealthOk must not rewrite the in-progress server_url string (no cursor jumps).
        app.view.account.apply_health_ok(
            DEFAULT_SERVER_URL.to_string(),
            ServerInfoResponse {
                status: "ok".to_string(),
                service: "papercraft-server".to_string(),
                version: env!("CARGO_PKG_VERSION").to_string(),
                protocol_version: PROTOCOL_VERSION,
                registration_open: true,
                storage_engine: "redb".to_string(),
                max_notebook_bytes: 1_048_576,
                local_discovery: LocalDiscoverySummary::default(),
                server_id: None,
            },
        );
        assert_eq!(app.view.account.server_url, raw_input_url);
        assert!(matches!(
            app.view.account.probe,
            ServerProbeState::Connected { .. }
        ));

        // Stale probe error for another URL must not overwrite active probe state.
        app.view
            .account
            .apply_health_err("http://10.0.0.9:8787".to_string(), "timeout".to_string());
        assert!(matches!(
            app.view.account.probe,
            ServerProbeState::Connected { .. }
        ));
    }

    #[test]
    fn server_probe_distinguishes_browser_permission_blocked_from_unreachable() {
        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();
        app.view.account.server_url = DEFAULT_SERVER_URL.to_string();
        let t = crate::theme::Tokens::for_theme(app.session.prefs.theme);

        let render_probe_text = |app: &mut PaperCraftApp| -> String {
            let mut text = String::new();
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(520.0, 260.0),
                )),
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                crate::theme::apply_visuals(ui.ctx(), app.session.prefs.theme);
                super::render_unified_edit_server_sync(app, ui, &t);
            });
            fn collect_text(shape: &egui::Shape, buf: &mut String) {
                match shape {
                    egui::Shape::Text(txt) => {
                        buf.push_str(txt.galley.text());
                        buf.push('\n');
                    }
                    egui::Shape::Vec(items) => {
                        for item in items {
                            collect_text(item, buf);
                        }
                    }
                    _ => {}
                }
            }
            for clipped in &out.shapes {
                collect_text(&clipped.shape, &mut text);
            }
            out.drop_without_applying_deltas();
            text
        };

        let blocked_msg = crate::sync_worker::browser_permission_error_message(
            "denied",
            crate::sync_worker::LocalNetworkPermissionKind::Loopback,
        )
        .unwrap();
        app.view
            .account
            .apply_health_err(DEFAULT_SERVER_URL.to_string(), blocked_msg);
        let blocked_text = render_probe_text(&mut app);
        assert!(blocked_text.contains("Blocked"), "{blocked_text}");
        assert!(!blocked_text.contains("Unreachable"), "{blocked_text}");
        assert!(
            blocked_text.contains("will not show the permission prompt again"),
            "{blocked_text}"
        );

        app.view.account.apply_health_err(
            DEFAULT_SERVER_URL.to_string(),
            "Server is currently unreachable. Verify it is running, reachable, and allows browser requests."
                .to_string(),
        );
        let unreachable_text = render_probe_text(&mut app);
        assert!(
            unreachable_text.contains("Unreachable"),
            "{unreachable_text}"
        );
    }

    #[test]
    fn account_card_surface_uses_subtle_theme_primary_tint_with_contrast_in_light_dark_and_infinite()
     {
        use papercraft_doc::{InfiniteThemeConfig, UiTheme};

        for theme in [UiTheme::Light, UiTheme::Dark] {
            let t = crate::theme::Tokens::for_theme(theme);
            let (active_fill, active_border) = super::account_card_surface(true, &t);
            let (inactive_fill, inactive_border) = super::account_card_surface(false, &t);

            assert_ne!(active_fill, t.panel_bg);
            assert_ne!(inactive_fill, t.panel_bg);
            assert_ne!(inactive_fill, t.toolbar_bg);
            assert_ne!(active_fill, inactive_fill);
            assert!(
                inactive_fill.b() > inactive_fill.r() && active_fill.b() > active_fill.r(),
                "{theme:?} account cards must inherit primary blue hue instead of neutral gray/black/white: inactive={inactive_fill:?}, active={active_fill:?}"
            );
            assert!(
                inactive_border.a() < 255 && active_border.a() < 255,
                "account card borders should remain softly translucent"
            );
            if !t.is_dark {
                assert!(
                    u16::from(inactive_fill.r())
                        + u16::from(inactive_fill.g())
                        + u16::from(inactive_fill.b())
                        < u16::from(t.toolbar_bg.r())
                            + u16::from(t.toolbar_bg.g())
                            + u16::from(t.toolbar_bg.b()),
                    "light inactive account card should be slightly darker than neutral toolbar_bg"
                );
                assert!(
                    u16::from(active_fill.r())
                        + u16::from(active_fill.g())
                        + u16::from(active_fill.b())
                        < u16::from(inactive_fill.r())
                            + u16::from(inactive_fill.g())
                            + u16::from(inactive_fill.b()),
                    "light active account card should sit one subtle step deeper than inactive card"
                );
            }

            for hue_step in 0..=24 {
                let hue = hue_step as f32 * 15.0;
                for sat in [0.0_f32, 50.0, 100.0, 150.0, 200.0, 250.0] {
                    let cfg = InfiniteThemeConfig {
                        enabled: true,
                        hue_degrees: hue,
                        saturation_percent: sat,
                        ..InfiniteThemeConfig::default()
                    };
                    let it = crate::theme::Tokens::for_theme_with_infinite(theme, cfg);
                    for active in [false, true] {
                        let (fill, _) = super::account_card_surface(active, &it);
                        assert!(
                            crate::theme::wcag_contrast(it.text, fill) >= 7.0,
                            "{theme:?} hue={hue} sat={sat} active={active}: text contrast too low"
                        );
                        assert!(
                            crate::theme::wcag_contrast(it.text_muted, fill) >= 4.45,
                            "{theme:?} hue={hue} sat={sat} active={active}: muted text contrast too low"
                        );
                        assert!(
                            crate::theme::wcag_contrast(it.accent, fill) >= 4.45,
                            "{theme:?} hue={hue} sat={sat} active={active}: accent contrast too low"
                        );
                    }
                }
            }

            // Custom canvas_color overrides (e.g., Asuka red #CD0909) never bleed into account cards.
            let base_t = crate::theme::Tokens::for_theme(theme);
            for hex in ["#CD0909", "#FFFFFF", "#121212"] {
                let canvas_cfg = InfiniteThemeConfig {
                    enabled: true,
                    canvas_color: papercraft_color::Color::from_hex(hex),
                    ..InfiniteThemeConfig::default()
                };
                let override_t = crate::theme::Tokens::for_theme_with_infinite(theme, canvas_cfg);
                assert_eq!(
                    super::account_card_surface(true, &override_t),
                    super::account_card_surface(true, &base_t)
                );
                assert_eq!(
                    super::account_card_surface(false, &override_t),
                    super::account_card_surface(false, &base_t)
                );
            }
        }
    }

    #[test]
    fn profile_drawer_renders_tinted_active_and_inactive_account_cards_in_light_and_dark() {
        fn has_surface_fill(shapes: &[ClippedShape], target: egui::Color32) -> bool {
            fn visit(shape: &Shape, target: egui::Color32) -> bool {
                match shape {
                    Shape::Rect(r) => r.fill == target,
                    Shape::Path(p) => p.fill == target,
                    Shape::Mesh(m) => m.vertices.iter().any(|v| v.color == target),
                    Shape::Vec(items) => items.iter().any(|item| visit(item, target)),
                    _ => false,
                }
            }
            shapes.iter().any(|c| visit(&c.shape, target))
        }

        let ctx = egui::Context::default();
        let mut session = papercraft_engine::Session::open_web_cache(None);
        session
            .execute(
                "profile.completeFirstAccess",
                &serde_json::json!({ "nickname": "test" }),
            )
            .unwrap();
        let _ = session
            .execute(
                "profile.create",
                &serde_json::json!({ "nickname": "alyx", "switch_now": false }),
            )
            .unwrap();
        let mut app = PaperCraftApp::new(session, crate::PlatformHooks::default());
        app.view.active_modal = None;
        crate::open_profile_drawer(&mut app);

        for (step_offset, theme_name) in [(0.0, "Dark"), (1.0, "Light")] {
            let _ = app
                .session
                .execute("theme.set", &serde_json::json!({ "theme": theme_name }));
            let t = crate::theme::Tokens::for_theme(app.session.prefs.theme);
            let (_, shapes) = render_profile_frames(&ctx, &mut app, step_offset, 10);
            assert!(
                has_surface_fill(&shapes, t.field_bg),
                "{theme_name} drawer should paint card surface fill {:?}",
                t.field_bg
            );
            assert!(
                has_surface_fill(&shapes, t.panel_bg),
                "{theme_name} drawer should paint recessed well fill {:?}",
                t.panel_bg
            );
        }
    }

    #[test]
    fn sync_status_colors_never_follow_theme_accent_or_infinite_tints() {
        use papercraft_color::Color;
        use papercraft_doc::{InfiniteThemeConfig, UiTheme};
        use papercraft_sync::{EntitySyncStatus, SyncConnectionState};

        let states = [
            SyncConnectionState::SignedOut,
            SyncConnectionState::Offline,
            SyncConnectionState::Syncing,
            SyncConnectionState::Synced,
            SyncConnectionState::Error,
        ];
        let entity_statuses = [
            EntitySyncStatus::LocalOnly,
            EntitySyncStatus::PendingPush,
            EntitySyncStatus::Synced,
            EntitySyncStatus::SyncError,
        ];
        let infinite_variants = [
            InfiniteThemeConfig {
                enabled: true,
                custom_color: Some(Color::from_hex("#E11D48").unwrap()),
                tint_intensity: 100.0,
                ..InfiniteThemeConfig::default()
            },
            InfiniteThemeConfig {
                enabled: true,
                custom_color: Some(Color::from_hex("#10B981").unwrap()),
                tint_intensity: 100.0,
                ..InfiniteThemeConfig::default()
            },
            InfiniteThemeConfig {
                enabled: true,
                custom_color: Some(Color::from_hex("#FFF257").unwrap()),
                tint_intensity: 100.0,
                ..InfiniteThemeConfig::default()
            },
            InfiniteThemeConfig {
                enabled: true,
                hue_degrees: 150.0,
                saturation_percent: 0.0,
                ..InfiniteThemeConfig::default()
            },
        ];

        for theme in [UiTheme::Light, UiTheme::Dark] {
            let base = crate::theme::Tokens::for_theme(theme);
            for cfg in &infinite_variants {
                let shifted = crate::theme::Tokens::for_theme_with_infinite(theme, *cfg);
                for state in states {
                    assert_eq!(
                        super::status_badge_style(state, &shifted),
                        super::status_badge_style(state, &base),
                        "{theme:?} {cfg:?} altered status_badge_style for {state:?}"
                    );
                }
                for status in entity_statuses {
                    assert_eq!(
                        super::notebook_status_badge_style(status, &shifted),
                        super::notebook_status_badge_style(status, &base),
                        "{theme:?} {cfg:?} altered notebook_status_badge_style for {status:?}"
                    );
                }
                let (_, syncing_fg) =
                    super::status_badge_style(SyncConnectionState::Syncing, &shifted);
                assert_ne!(
                    syncing_fg, shifted.accent,
                    "Syncing color must stay fixed sync blue rather than adopting theme accent"
                );
                let dot_pink =
                    super::header_status_dot_color(SyncConnectionState::Synced, &shifted);
                assert!(
                    dot_pink.g() > dot_pink.r(),
                    "Synced header status dot must remain distinctly green under {cfg:?}: {dot_pink:?}"
                );
            }
        }
    }

    #[test]
    fn header_sync_button_matches_light_badge_on_dark_headers_and_contrasts_in_dark_mode() {
        use papercraft_color::Color;
        use papercraft_doc::{InfiniteThemeConfig, UiTheme};
        use papercraft_sync::{EntitySyncStatus, SyncConnectionState};

        let active_states = [
            SyncConnectionState::Offline,
            SyncConnectionState::Syncing,
            SyncConnectionState::Synced,
            SyncConnectionState::Error,
        ];

        let black_header_light = crate::theme::Tokens::for_theme_with_infinite(
            UiTheme::Light,
            InfiniteThemeConfig {
                enabled: true,
                custom_color: Some(Color::from_hex("#000000").unwrap()),
                icon_color: Some(Color::from_hex("#F472B6").unwrap()),
                tint_intensity: 100.0,
                ..InfiniteThemeConfig::default()
            },
        );
        let dark_header_light = crate::theme::Tokens::for_theme_with_infinite(
            UiTheme::Light,
            InfiniteThemeConfig {
                enabled: true,
                custom_color: Some(Color::from_hex("#245F7C").unwrap()),
                tint_intensity: 100.0,
                ..InfiniteThemeConfig::default()
            },
        );
        let default_light = crate::theme::Tokens::for_theme(UiTheme::Light);

        for t in [&black_header_light, &dark_header_light] {
            let (_, nb_fg, nb_fill, _) =
                super::notebook_status_badge_style(EntitySyncStatus::PendingPush, t);
            let (btn_fg, btn_fill, _) =
                super::header_sync_button_colors(SyncConnectionState::Offline, t);
            assert_eq!(btn_fg, nb_fg);
            assert_eq!(btn_fill, nb_fill);
            for state in active_states {
                let (fg, fill, _) = super::header_sync_button_colors(state, t);
                assert!(
                    crate::theme::wcag_contrast(fill, t.header_bg) >= 5.0,
                    "light-mode header sync button fill {fill:?} must contrast strongly against {:?} for {state:?}",
                    t.header_bg
                );
                assert!(
                    crate::theme::wcag_contrast(fg, fill) >= 3.5,
                    "icon {fg:?} must remain legible on fill {fill:?} for {state:?}"
                );
            }
        }
        // On the neutral light header, status dots stay legible directly against header_bg.
        for state in active_states {
            let dot = super::header_status_dot_color(state, &default_light);
            assert!(
                crate::theme::wcag_contrast(dot, default_light.header_bg) >= 2.5,
                "light-header sync dot {dot:?} must remain visible on {:?} for {state:?}",
                default_light.header_bg
            );
        }

        let yellow_header_light = crate::theme::Tokens::for_theme_with_infinite(
            UiTheme::Light,
            InfiniteThemeConfig {
                enabled: true,
                custom_color: Some(Color::from_hex("#FFF257").unwrap()),
                tint_intensity: 100.0,
                ..InfiniteThemeConfig::default()
            },
        );
        let (_, _, yellow_border) =
            super::header_sync_button_colors(SyncConnectionState::Offline, &yellow_header_light);
        assert!(
            crate::theme::wcag_contrast(yellow_border, yellow_header_light.header_bg) >= 1.8,
            "border {yellow_border:?} must stay visible on bright yellow header"
        );

        let dark_tokens = [
            crate::theme::Tokens::for_theme(UiTheme::Dark),
            crate::theme::Tokens::for_theme_with_infinite(
                UiTheme::Dark,
                InfiniteThemeConfig {
                    enabled: true,
                    custom_color: Some(Color::from_hex("#000000").unwrap()),
                    tint_intensity: 100.0,
                    ..InfiniteThemeConfig::default()
                },
            ),
        ];
        for t in &dark_tokens {
            for state in active_states {
                let (_, raw_dark_fill, _) = super::sync_status_colors(state, true);
                let (fg, fill, border) = super::header_sync_button_colors(state, t);
                assert_ne!(
                    fill, raw_dark_fill,
                    "dark-mode header sync button fill should be lifted above near-black {raw_dark_fill:?} for {state:?}"
                );
                assert!(
                    crate::theme::wcag_contrast(fg, fill) >= 4.5,
                    "dark-mode icon {fg:?} must keep >= 4.5:1 contrast on lifted fill {fill:?} for {state:?}"
                );
                assert!(
                    crate::theme::wcag_contrast(border, t.header_bg) >= 2.0,
                    "dark-mode border {border:?} must contrast cleanly against header {:?} for {state:?}",
                    t.header_bg
                );
            }
        }
    }

    #[test]
    fn server_probe_renders_blocking_error_and_non_blocking_warning_states() {
        use papercraft_sync_protocol::{PROTOCOL_VERSION, ServerCompatibilityStatus};

        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();
        app.view.account.server_url = DEFAULT_SERVER_URL.to_string();
        let t = crate::theme::Tokens::for_theme(app.session.prefs.theme);

        let render_probe_text = |app: &mut PaperCraftApp| -> String {
            let mut text = String::new();
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(520.0, 320.0),
                )),
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                crate::theme::apply_visuals(ui.ctx(), app.session.prefs.theme);
                super::render_unified_edit_server_sync(app, ui, &t);
            });
            fn collect_text(shape: &egui::Shape, buf: &mut String) {
                match shape {
                    egui::Shape::Text(txt) => {
                        buf.push_str(txt.galley.text());
                        buf.push('\n');
                    }
                    egui::Shape::Vec(items) => {
                        for item in items {
                            collect_text(item, buf);
                        }
                    }
                    _ => {}
                }
            }
            for clipped in &out.shapes {
                collect_text(&clipped.shape, &mut text);
            }
            out.drop_without_applying_deltas();
            text
        };

        let mk_info = |version: &str, protocol_version: u32| ServerInfoResponse {
            status: "ok".to_string(),
            service: "papercraft-server".to_string(),
            version: version.to_string(),
            protocol_version,
            registration_open: true,
            storage_engine: "redb".to_string(),
            max_notebook_bytes: 1_048_576,
            local_discovery: LocalDiscoverySummary::default(),
            server_id: None,
        };

        let assert_contains_all = |haystack: &str, needles: &[&str]| {
            for needle in needles {
                assert!(
                    haystack.contains(needle),
                    "missing {needle:?} in {haystack}"
                );
            }
        };

        // 1. Server below MIN_COMPATIBLE_SERVER_VERSION -> blocked error banner + Incompatible pill.
        app.view.account.apply_health_ok_for_client_version(
            DEFAULT_SERVER_URL.to_string(),
            mk_info("0.10.9", PROTOCOL_VERSION),
            "0.11.1",
        );
        assert!(app.view.account.is_server_incompatible(DEFAULT_SERVER_URL));
        assert!(app.view.account.probe.is_incompatible());
        let old_ver_text = render_probe_text(&mut app);
        assert_contains_all(
            &old_ver_text,
            &["Incompatible", "papercraft-server", ".pcraftpkg"],
        );
        assert!(
            !old_ver_text.contains("Registration") && !old_ver_text.contains("Max notebook"),
            "{old_ver_text}"
        );

        // 2. Server protocol ahead of client -> blocked error instructing app update.
        app.view.account.apply_health_ok_for_client_version(
            DEFAULT_SERVER_URL.to_string(),
            mk_info("0.12.0", PROTOCOL_VERSION + 1),
            "0.11.1",
        );
        assert!(app.view.account.is_server_incompatible(DEFAULT_SERVER_URL));
        let client_outdated_text = render_probe_text(&mut app);
        assert_contains_all(
            &client_outdated_text,
            &["Incompatible", "update the PaperCraft app", ".pcraftpkg"],
        );

        // 3. Server >= min and < client -> allowed with warning banner & Update Server pill.
        let min_ver = papercraft_sync_protocol::MIN_COMPATIBLE_SERVER_VERSION;
        let min_ver_tag = format!("v{min_ver}");
        app.view.account.apply_health_ok_for_client_version(
            DEFAULT_SERVER_URL.to_string(),
            mk_info(min_ver, PROTOCOL_VERSION),
            "0.99.0",
        );
        assert!(!app.view.account.is_server_incompatible(DEFAULT_SERVER_URL));
        assert!(matches!(
            app.view.account.compatibility_for(DEFAULT_SERVER_URL),
            Some(ServerCompatibilityStatus::ServerUpdateRecommended { .. })
        ));
        let warn_text = render_probe_text(&mut app);
        assert_contains_all(
            &warn_text,
            &[
                "Update Server",
                min_ver_tag.as_str(),
                "Registration",
                "Open",
                "updating papercraft-server is recommended",
            ],
        );

        // 4. Matching or newer server -> clean Connected pill with no warning banner.
        app.view.account.apply_health_ok_for_client_version(
            DEFAULT_SERVER_URL.to_string(),
            mk_info(min_ver, PROTOCOL_VERSION),
            min_ver,
        );
        assert!(!app.view.account.is_server_incompatible(DEFAULT_SERVER_URL));
        assert!(matches!(
            app.view.account.active_server_compatibility(),
            Some(ServerCompatibilityStatus::Compatible { .. })
        ));
        let ok_text = render_probe_text(&mut app);
        assert_contains_all(
            &ok_text,
            &[
                "Connected",
                min_ver_tag.as_str(),
                "Registration",
                "Open",
                "1.0 MB",
            ],
        );
        assert!(!ok_text.contains("Sync blocked"), "{ok_text}");
    }

    #[test]
    fn signed_in_sync_tab_rebinds_active_account_url_even_when_old_ip_sync_is_in_flight() {
        use std::sync::{Arc, Mutex};

        let old_url = "http://10.176.235.10:8787";
        let new_url = "http://10.227.126.20:8787";
        let dispatched_sync_urls: Arc<Mutex<Vec<(u64, String)>>> = Arc::new(Mutex::new(Vec::new()));
        let urls_clone = Arc::clone(&dispatched_sync_urls);

        let hooks = crate::PlatformHooks {
            web_sync_dispatch: Some(Box::new(move |cmd, _tx, _ctx| {
                if let crate::sync_worker::SyncWorkerCommand::SyncNow {
                    session_generation,
                    session,
                    ..
                } = cmd
                {
                    urls_clone
                        .lock()
                        .unwrap()
                        .push((session_generation, session.server_url));
                }
            })),
            ..crate::PlatformHooks::default()
        };

        let mut app = PaperCraftApp::new(papercraft_engine::Session::open_web_cache(None), hooks);
        let auth = papercraft_sync::ActiveAccountSession {
            server_url: old_url.to_string(),
            user: papercraft_sync_protocol::UserProfile {
                user_id: "u-hotspot".to_string(),
                email: Some("hotspot@example.com".to_string()),
                username: "hotspot".to_string(),
                display_name: "Hotspot".to_string(),
                created_at_ms: 1_000,
                must_change_password: false,
                e2ee_state: Default::default(),
                encryption_mode: Default::default(),
            },
            access_token: "acc-token".to_string(),
            refresh_token: "ref-token".to_string(),
            access_expires_at_ms: 9_999_999,
            refresh_expires_at_ms: 9_999_999,
            device_name: "Phone".to_string(),
            last_auth_ms: 1_000,
            server_id: Some("srv-hotspot".to_string()),
        };
        let pull = papercraft_sync_protocol::SyncPullResponse {
            server_cursor: 1,
            user: auth.user.clone(),
            notebooks: Vec::new(),
            folders: Vec::new(),
            studio_prefs: None,
            session_state: None,
            e2ee_state: Default::default(),
            encryption_mode: Default::default(),
            e2ee_key_bundle: None,
        };
        app.session.enter_online_server_session(auth, pull);
        app.session
            .execute(
                "notebook.create",
                &serde_json::json!({ "title": "Offline Edit" }),
            )
            .unwrap();

        // Reproduce the exact mismatch state: preferred_server_url was already updated to new_url,
        // old IP sync is hanging in_flight with an unreachable error, and new_url passed health probe.
        app.session.set_server_url_preference(new_url).unwrap();
        app.session.record_sync_failure(
            true,
            "Server is currently unreachable. Verify it is running and reachable over your LAN or VPN."
                .to_string(),
        );
        app.session.set_sync_in_flight(true);
        let stale_gen = app.sync_worker.current_session_generation();

        app.view.account.apply_health_ok(
            new_url.to_string(),
            ServerInfoResponse {
                status: "ok".to_string(),
                service: "papercraft-server".to_string(),
                version: env!("CARGO_PKG_VERSION").to_string(),
                protocol_version: PROTOCOL_VERSION,
                registration_open: true,
                storage_engine: "redb".to_string(),
                max_notebook_bytes: 128 * 1024 * 1024,
                local_discovery: papercraft_sync_protocol::LocalDiscoverySummary::default(),
                server_id: Some("srv-hotspot".to_string()),
            },
        );

        crate::modal::open(&mut app, crate::modal::ActiveModal::AccountSync);
        app.view.account.edit_server_section = super::EditServerSection::SyncServer;
        app.view.account.server_url = new_url.to_string();

        let ctx = egui::Context::default();
        let collect_modal_text = |app: &mut PaperCraftApp| -> String {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(640.0, 800.0),
                )),
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                let t = crate::theme::Tokens::light();
                super::render_unified_edit_server_sync(app, ui, &t);
                let _ = super::render_unified_edit_sync_footer(app, ui, &t);
            });
            fn collect_text(shape: &egui::Shape, buf: &mut String) {
                match shape {
                    egui::Shape::Text(ts) => {
                        buf.push_str(ts.galley.text());
                        buf.push('\n');
                    }
                    egui::Shape::Vec(items) => {
                        for item in items {
                            collect_text(item, buf);
                        }
                    }
                    _ => {}
                }
            }
            let mut text = String::new();
            for clipped in &out.shapes {
                collect_text(&clipped.shape, &mut text);
            }
            out.drop_without_applying_deltas();
            text
        };

        let before_text = collect_modal_text(&mut app);
        assert!(
            before_text.contains("Update Server URL"),
            "footer must offer Update Server URL when active account server differs from verified URL, got:\n{before_text}"
        );
        assert!(
            before_text.contains(&format!("Active account server: {old_url}")),
            "sync tab must explain active account server mismatch, got:\n{before_text}"
        );

        // Apply the update (equivalent to clicking Update Server URL or pressing Enter).
        super::apply_signed_in_server_url(&mut app, &ctx);

        assert_eq!(
            app.session.active_account_session().unwrap().server_url,
            new_url
        );
        assert!(app.session.sync_status_summary().last_error.is_none());
        let dispatched = dispatched_sync_urls.lock().unwrap().clone();
        assert_eq!(dispatched.len(), 1, "must immediately sync against new URL");
        assert_eq!(dispatched[0].1, new_url);
        assert_ne!(
            dispatched[0].0, stale_gen,
            "session generation must bump so stale old-IP events are ignored"
        );

        // Late error from the dead old IP (stale generation) must be completely ignored.
        crate::sync_worker::apply_worker_event(
            &mut app,
            &ctx,
            crate::sync_worker::SyncWorkerEvent::SyncErr {
                session_generation: stale_gen,
                offline: true,
                unauthorized: false,
                message: "old dead IP timeout".to_string(),
                attempted_push_bases: Default::default(),
            },
        );
        assert!(
            app.session.sync_status_summary().last_error.is_none(),
            "late error from stale old-IP generation must not reappear"
        );
        assert_eq!(
            app.session.active_account_session().unwrap().server_url,
            new_url
        );
    }

    #[test]
    fn signed_in_sync_tab_blocks_rebind_when_probed_server_id_differs() {
        let old_url = "http://10.176.235.10:8787";
        let other_url = "http://10.227.126.99:8787";

        let mut app = PaperCraftApp::new(
            papercraft_engine::Session::open_web_cache(None),
            crate::PlatformHooks::default(),
        );
        let auth = papercraft_sync::ActiveAccountSession {
            server_url: old_url.to_string(),
            user: papercraft_sync_protocol::UserProfile {
                user_id: "u-conflict".to_string(),
                email: Some("conflict@example.com".to_string()),
                username: "conflict".to_string(),
                display_name: "Conflict".to_string(),
                created_at_ms: 1_000,
                must_change_password: false,
                e2ee_state: Default::default(),
                encryption_mode: Default::default(),
            },
            access_token: "acc-token".to_string(),
            refresh_token: "ref-token".to_string(),
            access_expires_at_ms: 9_999_999,
            refresh_expires_at_ms: 9_999_999,
            device_name: "Phone".to_string(),
            last_auth_ms: 1_000,
            server_id: Some("srv-mine".to_string()),
        };
        let pull = papercraft_sync_protocol::SyncPullResponse {
            server_cursor: 1,
            user: auth.user.clone(),
            notebooks: Vec::new(),
            folders: Vec::new(),
            studio_prefs: None,
            session_state: None,
            e2ee_state: Default::default(),
            encryption_mode: Default::default(),
            e2ee_key_bundle: None,
        };
        app.session.enter_online_server_session(auth, pull);
        app.view.account.apply_health_ok(
            other_url.to_string(),
            ServerInfoResponse {
                status: "ok".to_string(),
                service: "papercraft-server".to_string(),
                version: env!("CARGO_PKG_VERSION").to_string(),
                protocol_version: PROTOCOL_VERSION,
                registration_open: true,
                storage_engine: "redb".to_string(),
                max_notebook_bytes: 128 * 1024 * 1024,
                local_discovery: papercraft_sync_protocol::LocalDiscoverySummary::default(),
                server_id: Some("srv-someone-else".to_string()),
            },
        );
        app.view.account.server_url = other_url.to_string();

        let ctx = egui::Context::default();
        super::apply_signed_in_server_url(&mut app, &ctx);

        assert_eq!(
            app.session.active_account_session().unwrap().server_url,
            old_url
        );
        assert!(
            app.view
                .account
                .error_message
                .as_deref()
                .is_some_and(|m| m.contains("different Paper Craft Sync server")),
            "expected clear conflict error, got {:?}",
            app.view.account.error_message
        );
    }
}

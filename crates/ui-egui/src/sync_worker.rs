use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::JoinHandle;
use std::time::Duration;

use papercraft_sync::{
    AccountDek, AccountKeyContext, ActiveAccountSession, DocumentMergeBase, RecoveryKey, SyncBatch,
    SyncCycleOutcome,
};
#[cfg(not(target_arch = "wasm32"))]
use papercraft_sync::{
    AuthSessionOutcome, SyncCycleDriver, SyncError, SyncHttpClient, create_key_bundle,
    decode_dek_b64, decrypt_pull_response, decrypt_push_response, encrypt_push_request,
    rewrap_bundle_with_new_password, run_e2ee_sync_cycle_with_recovery_and_info,
    unwrap_dek_with_password,
};
use papercraft_sync_protocol::{
    AccountEncryptionMode, ChangeEmailRequest, ChangePasswordRequest, CompletePasswordResetRequest,
    E2eeAccountState, E2eeKeyBundle, LocalDiscoveryReport, LoginRequest, RegisterRequest,
    ServerInfoResponse, SyncPullResponse, UpdateProfileRequest, normalize_email,
    normalize_username, now_unix_ms, sanitize_display_name, validate_password,
};
#[cfg(not(target_arch = "wasm32"))]
use papercraft_sync_protocol::{E2eeKdfParams, UpgradeToEndToEndRequest};
#[cfg(not(target_arch = "wasm32"))]
use papercraft_sync_protocol::{
    ERR_CODE_PASSWORD_CHANGE_REQUIRED, ERR_CODE_PASSWORD_RESET_REQUIRED, ServerCompatibilityStatus,
};

use crate::PaperCraftApp;

const AUTO_SYNC_DEBOUNCE_NORMAL_MS: f64 = 450.0;
#[cfg(not(target_arch = "wasm32"))]
const AUTO_SYNC_DEBOUNCE_MEDIUM_MS: f64 = 1_200.0;
#[cfg(target_arch = "wasm32")]
const AUTO_SYNC_DEBOUNCE_MEDIUM_MS: f64 = 2_000.0;
#[cfg(not(target_arch = "wasm32"))]
const AUTO_SYNC_DEBOUNCE_HEAVY_MS: f64 = 2_500.0;
#[cfg(target_arch = "wasm32")]
const AUTO_SYNC_DEBOUNCE_HEAVY_MS: f64 = 4_000.0;
const AUTO_SYNC_MAX_WAIT_NORMAL_MS: f64 = 2_000.0;
const AUTO_SYNC_MAX_WAIT_HEAVY_MS: f64 = 5_000.0;
const SYNC_MEDIUM_PAYLOAD_THRESHOLD_BYTES: usize = 4 * 1024 * 1024;
const SYNC_HEAVY_PAYLOAD_THRESHOLD_BYTES: usize = 32 * 1024 * 1024;
const AUTO_SYNC_IDLE_PULL_MS: f64 = 30_000.0;
const AUTO_SYNC_WATCH_FALLBACK_PULL_MS: f64 = 3_000.0;
const AUTO_SYNC_FOCUS_PULL_MIN_MS: f64 = 500.0;
const AUTO_SYNC_INITIAL_RETRY_MS: f64 = 2_000.0;
const WATCH_LONG_POLL_TIMEOUT_MS: u64 = 20_000;
const TEXT_DRAFT_CHECKPOINT_IDLE_MS: f64 = 450.0;
const TEXT_DRAFT_CHECKPOINT_MAX_WAIT_MS: f64 = 2_000.0;
const DISCOVERY_REPORT_INTERVAL_MS: f64 = 45_000.0;

pub(crate) fn adaptive_sync_debounce_ms(estimated_dirty_bytes: usize) -> f64 {
    if estimated_dirty_bytes >= SYNC_HEAVY_PAYLOAD_THRESHOLD_BYTES {
        AUTO_SYNC_DEBOUNCE_HEAVY_MS
    } else if estimated_dirty_bytes >= SYNC_MEDIUM_PAYLOAD_THRESHOLD_BYTES {
        AUTO_SYNC_DEBOUNCE_MEDIUM_MS
    } else {
        AUTO_SYNC_DEBOUNCE_NORMAL_MS
    }
}

pub(crate) fn adaptive_sync_max_wait_ms(estimated_dirty_bytes: usize) -> f64 {
    if estimated_dirty_bytes >= SYNC_HEAVY_PAYLOAD_THRESHOLD_BYTES {
        AUTO_SYNC_MAX_WAIT_HEAVY_MS
    } else {
        AUTO_SYNC_MAX_WAIT_NORMAL_MS
    }
}

pub const BROWSER_PERMISSION_BLOCKED_PREFIX: &str = "Browser permission blocked:";
pub const BROWSER_PERMISSION_NEEDED_PREFIX: &str = "Browser permission needed:";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BrowserPermissionStatus {
    None,
    Needed,
    Blocked,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LocalNetworkTarget {
    Loopback,
    PrivateNetwork,
    Public,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LocalNetworkPermissionKind {
    Loopback,
    LocalNetwork,
    LocalNetworkAccess,
}

/// Classifies an error string returned by the web sync worker for browser permission issues.
pub fn classify_browser_permission_error(message: &str) -> BrowserPermissionStatus {
    if message.starts_with(BROWSER_PERMISSION_BLOCKED_PREFIX) {
        BrowserPermissionStatus::Blocked
    } else if message.starts_with(BROWSER_PERMISSION_NEEDED_PREFIX) {
        BrowserPermissionStatus::Needed
    } else {
        BrowserPermissionStatus::None
    }
}

fn extract_url_host_and_http(server_url: &str) -> (bool, String) {
    let trimmed = server_url.trim();
    let lower = trimmed.to_ascii_lowercase();
    let (is_plain_http, after_scheme) = if let Some(rest) = lower.strip_prefix("http://") {
        (true, rest)
    } else if let Some(rest) = lower.strip_prefix("https://") {
        (false, rest)
    } else {
        (false, lower.as_str())
    };
    let authority = after_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default();
    let host_port = authority.rsplit('@').next().unwrap_or_default();
    let host = if let Some(inner) = host_port.strip_prefix('[') {
        inner.split(']').next().unwrap_or_default()
    } else {
        host_port.split(':').next().unwrap_or_default()
    };
    (is_plain_http, host.trim_end_matches('.').to_string())
}

fn is_private_or_loopback_v4(v4: std::net::Ipv4Addr) -> LocalNetworkTarget {
    let o = v4.octets();
    if v4.is_loopback() || v4.is_unspecified() {
        LocalNetworkTarget::Loopback
    } else if v4.is_private() || v4.is_link_local() || (o[0] == 100 && (o[1] & 0b1100_0000) == 64) {
        LocalNetworkTarget::PrivateNetwork
    } else {
        LocalNetworkTarget::Public
    }
}

/// Classifies whether `server_url` targets loopback (`127.0.0.1`/`localhost`), a local/VPN network,
/// or a public host so web permission queries inspect the matching Chromium LNA permission.
pub fn classify_local_network_target(server_url: &str) -> LocalNetworkTarget {
    let (is_plain_http, host) = extract_url_host_and_http(server_url);
    if host.is_empty() {
        return LocalNetworkTarget::Public;
    }
    if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        return match ip {
            std::net::IpAddr::V4(v4) => is_private_or_loopback_v4(v4),
            std::net::IpAddr::V6(v6) => {
                if v6.is_loopback() || v6.is_unspecified() {
                    LocalNetworkTarget::Loopback
                } else if let Some(v4) = v6.to_ipv4_mapped() {
                    is_private_or_loopback_v4(v4)
                } else {
                    let seg0 = v6.segments()[0];
                    if (seg0 & 0xfe00) == 0xfc00 || (seg0 & 0xffc0) == 0xfe80 {
                        LocalNetworkTarget::PrivateNetwork
                    } else {
                        LocalNetworkTarget::Public
                    }
                }
            }
        };
    }
    if host == "localhost" || host.ends_with(".localhost") {
        LocalNetworkTarget::Loopback
    } else if is_plain_http
        || !host.contains('.')
        || [
            ".local",
            ".lan",
            ".home",
            ".internal",
            ".arpa",
            ".localdomain",
            ".ts.net",
        ]
        .iter()
        .any(|suffix| host.ends_with(suffix))
    {
        LocalNetworkTarget::PrivateNetwork
    } else {
        LocalNetworkTarget::Public
    }
}

/// Formats actionable guidance when browser Local Network Access permission is `denied` or `prompt`.
pub fn browser_permission_error_message(
    state: &str,
    kind: LocalNetworkPermissionKind,
) -> Option<String> {
    match state {
        "denied" => {
            let (access_desc, setting_name) = match kind {
                LocalNetworkPermissionKind::Loopback => (
                    "access to apps on this device",
                    "Apps on device (or Local network access)",
                ),
                LocalNetworkPermissionKind::LocalNetwork => (
                    "local network access",
                    "Local network (or Local network access)",
                ),
                LocalNetworkPermissionKind::LocalNetworkAccess => {
                    ("local network access", "Local network access")
                }
            };
            Some(format!(
                "{BROWSER_PERMISSION_BLOCKED_PREFIX} you blocked {access_desc}, so the browser will not show the permission prompt again automatically. Click the settings icon in the address bar, change {setting_name} to Allow, and test again."
            ))
        }
        "prompt" => Some(format!(
            "{BROWSER_PERMISSION_NEEDED_PREFIX} click Test and choose Allow when your browser asks permission to connect to this server."
        )),
        _ => None,
    }
}

/// Encryption setup mode selected during synced account registration or local conversion.
pub enum EncryptionSetupMode {
    /// Standard Encryption: server generates and wraps the account DEK under its master key.
    ServerManaged,
    /// Maximum Privacy (E2EE): client generates DEK and Recovery Key; server stores only wrapped bundle.
    EndToEnd {
        dek: Arc<AccountDek>,
        recovery_key: Arc<RecoveryKey>,
    },
}

pub enum SyncWorkerCommand {
    TestConnection {
        server_url: String,
    },
    ReportLocalDiscovery {
        server_url: String,
        report: LocalDiscoveryReport,
    },
    Register {
        session_generation: u64,
        server_url: String,
        email: String,
        username: Option<String>,
        password: String,
        display_name: Option<String>,
        device_name: String,
        encryption: EncryptionSetupMode,
    },
    Login {
        session_generation: u64,
        server_url: String,
        identifier: String,
        password: String,
        device_name: String,
    },
    CompletePasswordReset {
        session_generation: u64,
        server_url: String,
        identifier: String,
        recovery_code: String,
        new_password: String,
        device_name: String,
    },
    ConvertLocalAccount {
        session_generation: u64,
        server_url: String,
        source_profile_id: String,
        source_nickname: String,
        email: String,
        password: String,
        device_name: String,
        upload_batch: Box<SyncBatch>,
        encryption: EncryptionSetupMode,
    },
    UpdateProfile {
        session_generation: u64,
        session: ActiveAccountSession,
        username: Option<String>,
        display_name: Option<String>,
    },
    ChangePassword {
        session_generation: u64,
        session: ActiveAccountSession,
        current_password: String,
        new_password: String,
        key_ctx: Option<AccountKeyContext>,
        existing_bundle: Option<E2eeKeyBundle>,
    },
    ChangeEmail {
        session_generation: u64,
        session: ActiveAccountSession,
        new_email: String,
        current_password: String,
    },
    SyncNow {
        session_generation: u64,
        session: ActiveAccountSession,
        batch: Box<SyncBatch>,
        key_ctx: Option<AccountKeyContext>,
    },
    FetchE2eeBundle {
        session_generation: u64,
        session: ActiveAccountSession,
    },
    UpsertE2eeBundle {
        session_generation: u64,
        session: ActiveAccountSession,
        bundle: E2eeKeyBundle,
        dek: Option<Arc<AccountDek>>,
        is_upgrade: bool,
    },
    EnableManagedEncryption {
        session_generation: u64,
        session: ActiveAccountSession,
    },
    UpgradeStandardToE2ee {
        session_generation: u64,
        session: ActiveAccountSession,
        current_password: String,
        bundle: E2eeKeyBundle,
    },
    FinalizeE2eeUpgrade {
        session_generation: u64,
        session: ActiveAccountSession,
        key_epoch: u32,
    },
    WatchChanges {
        session_generation: u64,
        session: ActiveAccountSession,
        since_cursor: u64,
        prefs_version: u64,
        session_state_version: u64,
        watch_session_state: bool,
        timeout_ms: u64,
    },
    Logout {
        session: ActiveAccountSession,
    },
}

pub enum SyncWorkerEvent {
    HealthOk {
        server_url: String,
        info: ServerInfoResponse,
    },
    HealthErr {
        server_url: String,
        message: String,
    },
    ServerInfoObserved {
        server_url: String,
        info: ServerInfoResponse,
    },
    AuthOk {
        session_generation: u64,
        auth: ActiveAccountSession,
        initial_pull: Box<SyncPullResponse>,
        unlocked_key_ctx: Option<AccountKeyContext>,
        key_bundle: Option<E2eeKeyBundle>,
        post_password_reset: bool,
    },
    AuthErr {
        session_generation: u64,
        offline: bool,
        message: String,
    },
    ConvertLocalProgress {
        session_generation: u64,
        source_profile_id: String,
        stage: String,
        completed: usize,
        total: usize,
    },
    ConvertLocalOk {
        session_generation: u64,
        source_profile_id: String,
        auth: ActiveAccountSession,
        initial_pull: Box<SyncPullResponse>,
        unlocked_key_ctx: Option<AccountKeyContext>,
        key_bundle: Option<E2eeKeyBundle>,
    },
    ConvertLocalErr {
        session_generation: u64,
        source_profile_id: String,
        offline: bool,
        message: String,
    },
    PasswordResetRequired {
        session_generation: u64,
        identifier: String,
        prefill_code: Option<String>,
        message: String,
    },
    ProfileUpdated {
        session_generation: u64,
        updated_session: ActiveAccountSession,
    },
    ProfileUpdateErr {
        session_generation: u64,
        offline: bool,
        unauthorized: bool,
        message: String,
    },
    PasswordChanged {
        session_generation: u64,
        updated_session: ActiveAccountSession,
        updated_bundle: Option<E2eeKeyBundle>,
    },
    E2eeBundleFetched {
        session_generation: u64,
        user_id: String,
        e2ee_state: E2eeAccountState,
        encryption_mode: AccountEncryptionMode,
        bundle: Option<E2eeKeyBundle>,
        managed_dek: Option<Arc<AccountDek>>,
    },
    E2eeBundleUpserted {
        session_generation: u64,
        bundle: E2eeKeyBundle,
        dek: Option<Arc<AccountDek>>,
        is_upgrade: bool,
    },
    ManagedEncryptionEnabled {
        session_generation: u64,
        e2ee_state: E2eeAccountState,
        dek: Arc<AccountDek>,
    },
    StandardUpgradedToE2ee {
        session_generation: u64,
        bundle: E2eeKeyBundle,
        e2ee_state: E2eeAccountState,
    },
    E2eeBundleErr {
        session_generation: u64,
        is_upgrade: bool,
        message: String,
    },
    E2eeUpgradeFinalized {
        session_generation: u64,
    },
    PasswordChangeErr {
        session_generation: u64,
        offline: bool,
        unauthorized: bool,
        message: String,
    },
    EmailChanged {
        session_generation: u64,
        updated_session: ActiveAccountSession,
    },
    EmailChangeErr {
        session_generation: u64,
        offline: bool,
        unauthorized: bool,
        message: String,
    },
    SyncOk {
        session_generation: u64,
        outcome: Box<SyncCycleOutcome>,
    },
    SyncDeferredByPeer {
        session_generation: u64,
    },
    SyncErr {
        session_generation: u64,
        offline: bool,
        unauthorized: bool,
        message: String,
        attempted_push_bases: HashMap<String, DocumentMergeBase>,
    },
    RemoteChangesAvailable {
        session_generation: u64,
        server_cursor: u64,
        prefs_version: u64,
        session_state_version: u64,
    },
    WatchIdle {
        session_generation: u64,
    },
    WatchUnsupported {
        session_generation: u64,
    },
    WatchErr {
        session_generation: u64,
        offline: bool,
        unauthorized: bool,
    },
}

impl SyncWorkerEvent {
    fn session_generation(&self) -> Option<u64> {
        match self {
            Self::HealthOk { .. } | Self::HealthErr { .. } | Self::ServerInfoObserved { .. } => {
                None
            }
            Self::AuthOk {
                session_generation, ..
            }
            | Self::AuthErr {
                session_generation, ..
            }
            | Self::ConvertLocalProgress {
                session_generation, ..
            }
            | Self::ConvertLocalOk {
                session_generation, ..
            }
            | Self::ConvertLocalErr {
                session_generation, ..
            }
            | Self::PasswordResetRequired {
                session_generation, ..
            }
            | Self::ProfileUpdated {
                session_generation, ..
            }
            | Self::ProfileUpdateErr {
                session_generation, ..
            }
            | Self::PasswordChanged {
                session_generation, ..
            }
            | Self::PasswordChangeErr {
                session_generation, ..
            }
            | Self::EmailChanged {
                session_generation, ..
            }
            | Self::EmailChangeErr {
                session_generation, ..
            }
            | Self::SyncOk {
                session_generation, ..
            }
            | Self::SyncDeferredByPeer { session_generation }
            | Self::SyncErr {
                session_generation, ..
            }
            | Self::RemoteChangesAvailable {
                session_generation, ..
            }
            | Self::WatchIdle { session_generation }
            | Self::WatchUnsupported { session_generation }
            | Self::E2eeBundleFetched {
                session_generation, ..
            }
            | Self::E2eeBundleUpserted {
                session_generation, ..
            }
            | Self::ManagedEncryptionEnabled {
                session_generation, ..
            }
            | Self::StandardUpgradedToE2ee {
                session_generation, ..
            }
            | Self::E2eeBundleErr {
                session_generation, ..
            }
            | Self::E2eeUpgradeFinalized { session_generation }
            | Self::WatchErr {
                session_generation, ..
            } => Some(*session_generation),
        }
    }
}

/// Builds a normalized registration payload from an email address, optional username, and password.
pub fn build_register_request(
    email_raw: &str,
    username_raw: Option<&str>,
    password: String,
    display_name: Option<String>,
    device_name: &str,
) -> Result<RegisterRequest, String> {
    let (email, _) = normalize_email(email_raw).map_err(|e| e.to_string())?;
    let username = match username_raw.map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw) => normalize_username(raw).map_err(|e| e.to_string())?.0,
        None => String::new(),
    };
    Ok(RegisterRequest {
        email: Some(email),
        username,
        password,
        display_name,
        device_name: Some(device_name.to_string()),
        e2ee_key_bundle: None,
        encryption_mode: None,
    })
}

/// Builds an email-only login payload from an email address and password.
pub fn build_login_request(
    email_raw: &str,
    password: String,
    device_name: &str,
) -> Result<LoginRequest, String> {
    let (_, email) = normalize_email(email_raw)
        .map_err(|_| "Enter a valid email address to sign in.".to_string())?;
    Ok(LoginRequest {
        email: Some(email),
        username: String::new(),
        password,
        device_name: Some(device_name.to_string()),
    })
}

/// Builds a validated `CompletePasswordResetRequest` payload (email-only).
pub fn build_complete_password_reset_request(
    identifier: &str,
    recovery_code: &str,
    new_password: String,
    device_name: &str,
) -> Result<CompletePasswordResetRequest, String> {
    let code = recovery_code.trim();
    if code.is_empty() {
        return Err("Enter the temporary recovery code generated on the server.".to_string());
    }
    validate_password(&new_password).map_err(|e| e.to_string())?;
    if new_password == code {
        return Err("New password must be different from the temporary recovery code.".to_string());
    }
    let (_, email) = normalize_email(identifier)
        .map_err(|_| "Enter a valid email address to recover your account.".to_string())?;
    Ok(CompletePasswordResetRequest {
        email: Some(email),
        username: String::new(),
        recovery_code: code.to_string(),
        new_password,
        device_name: Some(device_name.to_string()),
    })
}

/// Builds a validated `UpdateProfileRequest` payload.
pub fn build_update_profile_request(
    username_raw: Option<&str>,
    display_name_raw: Option<&str>,
) -> Result<UpdateProfileRequest, String> {
    let username = match username_raw {
        Some(raw) => Some(normalize_username(raw).map_err(|e| e.to_string())?.0),
        None => None,
    };
    let display_name = display_name_raw.map(|raw| sanitize_display_name(raw, ""));
    if username.is_none() && display_name.is_none() {
        return Err("No profile changes to save.".to_string());
    }
    Ok(UpdateProfileRequest {
        username,
        display_name,
    })
}

/// Builds a validated `ChangePasswordRequest` payload.
pub fn build_change_password_request(
    current_password: String,
    new_password: String,
) -> Result<ChangePasswordRequest, String> {
    if current_password.is_empty() {
        return Err("Enter your current password to confirm.".to_string());
    }
    validate_password(&new_password).map_err(|e| e.to_string())?;
    if new_password == current_password {
        return Err("New password must be different from your current password.".to_string());
    }
    Ok(ChangePasswordRequest {
        current_password,
        new_password,
        updated_key_bundle: None,
    })
}

/// Builds a validated `ChangeEmailRequest` payload.
pub fn build_change_email_request(
    new_email_raw: &str,
    current_password: String,
) -> Result<ChangeEmailRequest, String> {
    let (new_email, _) = normalize_email(new_email_raw).map_err(|e| e.to_string())?;
    Ok(ChangeEmailRequest {
        current_password,
        new_email,
    })
}

pub type WebSyncDispatchFn =
    Box<dyn FnMut(SyncWorkerCommand, mpsc::Sender<SyncWorkerEvent>, Option<egui::Context>)>;

pub(crate) struct BackgroundSyncWorker {
    cmd_tx: Option<mpsc::Sender<SyncWorkerCommand>>,
    watch_cmd_tx: Option<mpsc::Sender<SyncWorkerCommand>>,
    pub(crate) evt_tx: mpsc::Sender<SyncWorkerEvent>,
    evt_rx: mpsc::Receiver<SyncWorkerEvent>,
    repaint_ctx: Arc<Mutex<Option<egui::Context>>>,
    busy: Arc<AtomicBool>,
    watch_busy: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
    watch_handle: Option<JoinHandle<()>>,
    session_generation: u64,
    pub(crate) pending_outcome: Option<SyncCycleOutcome>,
    pub(crate) startup_sync_queued: bool,
    pending_focus_sync: bool,
    pending_remote_change_pull: bool,
    pending_remote_watermark: Option<(u64, u64, u64)>,
    watch_in_flight: bool,
    watch_unsupported: bool,
    watch_backoff_until_ui_ms: f64,
    last_attempt_ui_ms: f64,
    next_retry_delay_ms: f64,
    last_discovery_sent: Option<(f64, LocalDiscoveryReport)>,
    last_discovery_check_ui_ms: Option<f64>,
    last_discovery_state_key: Option<(u64, bool, usize)>,
    pub(crate) paused_for_migration: bool,
}

impl BackgroundSyncWorker {
    pub(crate) fn new() -> Self {
        let (cmd_tx, cmd_rx) = mpsc::channel::<SyncWorkerCommand>();
        let (watch_cmd_tx, watch_cmd_rx) = mpsc::channel::<SyncWorkerCommand>();
        let (evt_tx, evt_rx) = mpsc::channel::<SyncWorkerEvent>();
        let repaint_ctx: Arc<Mutex<Option<egui::Context>>> = Arc::new(Mutex::new(None));
        let busy = Arc::new(AtomicBool::new(false));
        let watch_busy = Arc::new(AtomicBool::new(false));

        let ctx_slot = Arc::clone(&repaint_ctx);
        let busy_flag = Arc::clone(&busy);
        let thread_evt_tx = evt_tx.clone();
        #[cfg(not(target_arch = "wasm32"))]
        let handle = std::thread::Builder::new()
            .name("papercraft-sync".to_string())
            .spawn(move || worker_loop(cmd_rx, thread_evt_tx, ctx_slot, busy_flag))
            .ok();
        #[cfg(target_arch = "wasm32")]
        let handle = {
            let _ = (cmd_rx, thread_evt_tx, ctx_slot, busy_flag);
            None
        };

        let watch_ctx_slot = Arc::clone(&repaint_ctx);
        let watch_busy_flag = Arc::clone(&watch_busy);
        let watch_evt_tx = evt_tx.clone();
        #[cfg(not(target_arch = "wasm32"))]
        let watch_handle = std::thread::Builder::new()
            .name("papercraft-sync-watch".to_string())
            .spawn(move || {
                watch_worker_loop(watch_cmd_rx, watch_evt_tx, watch_ctx_slot, watch_busy_flag)
            })
            .ok();
        #[cfg(target_arch = "wasm32")]
        let watch_handle = {
            let _ = (watch_cmd_rx, watch_evt_tx, watch_ctx_slot, watch_busy_flag);
            None
        };

        Self {
            cmd_tx: Some(cmd_tx),
            watch_cmd_tx: Some(watch_cmd_tx),
            evt_tx,
            evt_rx,
            repaint_ctx,
            busy,
            watch_busy,
            handle,
            watch_handle,
            session_generation: 0,
            pending_outcome: None,
            startup_sync_queued: false,
            pending_focus_sync: false,
            pending_remote_change_pull: false,
            pending_remote_watermark: None,
            watch_in_flight: false,
            watch_unsupported: false,
            watch_backoff_until_ui_ms: 0.0,
            last_attempt_ui_ms: -100_000.0,
            next_retry_delay_ms: AUTO_SYNC_INITIAL_RETRY_MS,
            last_discovery_sent: None,
            last_discovery_check_ui_ms: None,
            last_discovery_state_key: None,
            paused_for_migration: false,
        }
    }

    pub(crate) fn send(&self, ctx: Option<&egui::Context>, cmd: SyncWorkerCommand) -> bool {
        if let Some(ctx) = ctx
            && let Ok(mut guard) = self.repaint_ctx.lock()
        {
            *guard = Some(ctx.clone());
        }
        self.cmd_tx.as_ref().is_some_and(|tx| tx.send(cmd).is_ok())
    }

    pub(crate) fn send_watch(&self, ctx: Option<&egui::Context>, cmd: SyncWorkerCommand) -> bool {
        if let Some(ctx) = ctx
            && let Ok(mut guard) = self.repaint_ctx.lock()
        {
            *guard = Some(ctx.clone());
        }
        self.watch_cmd_tx
            .as_ref()
            .is_some_and(|tx| tx.send(cmd).is_ok())
    }

    pub(crate) fn current_session_generation(&self) -> u64 {
        self.session_generation
    }

    pub(crate) fn bump_session_generation(&mut self) -> u64 {
        self.session_generation = self.session_generation.wrapping_add(1);
        self.pending_focus_sync = false;
        self.pending_remote_change_pull = false;
        self.pending_remote_watermark = None;
        self.watch_in_flight = false;
        self.watch_unsupported = false;
        self.watch_backoff_until_ui_ms = 0.0;
        self.session_generation
    }

    pub(crate) fn shutdown(&mut self) {
        self.cmd_tx = None;
        self.watch_cmd_tx = None;
        if !self.busy.load(Ordering::Relaxed)
            && let Some(handle) = self.handle.take()
        {
            let _ = handle.join();
        }
        if !self.watch_busy.load(Ordering::Relaxed)
            && let Some(handle) = self.watch_handle.take()
        {
            let _ = handle.join();
        }
    }
}

pub(crate) fn dispatch_command(
    app: &mut PaperCraftApp,
    ctx: Option<&egui::Context>,
    cmd: SyncWorkerCommand,
) -> bool {
    if let Some(web_dispatch) = app.hooks.web_sync_dispatch.as_mut() {
        web_dispatch(cmd, app.sync_worker.evt_tx.clone(), ctx.cloned());
        return true;
    }
    app.sync_worker.send(ctx, cmd)
}

fn dispatch_watch_command(
    app: &mut PaperCraftApp,
    ctx: Option<&egui::Context>,
    cmd: SyncWorkerCommand,
) -> bool {
    if let Some(web_dispatch) = app.hooks.web_sync_dispatch.as_mut() {
        web_dispatch(cmd, app.sync_worker.evt_tx.clone(), ctx.cloned());
        return true;
    }
    app.sync_worker.send_watch(ctx, cmd)
}

pub(crate) fn maybe_report_local_discovery(
    app: &mut PaperCraftApp,
    ctx: &egui::Context,
    now_ui_ms: f64,
) {
    if !now_ui_ms.is_finite()
        || !app.session.is_sync_persistence_enabled()
        || app.session.needs_initial_nickname()
        || app.sync_worker.paused_for_migration
        || app.session.is_cloud_e2ee_locked()
        || app.is_blocking_transfer_active()
    {
        return;
    }
    let state_key = (
        app.session.revision,
        app.session.is_viewing_cloud(),
        app.session.accessible_local_profiles().len(),
    );
    let periodic_due = app
        .sync_worker
        .last_discovery_sent
        .as_ref()
        .is_none_or(|(prev_ms, _)| now_ui_ms - *prev_ms >= DISCOVERY_REPORT_INTERVAL_MS);
    let change_due = app.sync_worker.last_discovery_state_key != Some(state_key)
        && app
            .sync_worker
            .last_discovery_check_ui_ms
            .is_none_or(|prev_check| now_ui_ms - prev_check >= 2_000.0);
    if !periodic_due && !change_due {
        return;
    }

    app.sync_worker.last_discovery_check_ui_ms = Some(now_ui_ms);
    app.sync_worker.last_discovery_state_key = Some(state_key);

    let report = app.session.local_discovery_report();
    if report.client_id.trim().is_empty() {
        return;
    }
    let should_send = match &app.sync_worker.last_discovery_sent {
        None => true,
        Some((prev_ms, prev_rep)) => {
            prev_rep != &report || (now_ui_ms - *prev_ms) >= DISCOVERY_REPORT_INTERVAL_MS
        }
    };
    if !should_send {
        return;
    }
    let server_url = app.session.server_url().to_string();
    app.sync_worker.last_discovery_sent = Some((now_ui_ms, report.clone()));
    let _ = dispatch_command(
        app,
        Some(ctx),
        SyncWorkerCommand::ReportLocalDiscovery { server_url, report },
    );
}

/// Flushes all pending edits for the outgoing workspace and bumps `session_generation` so stale
/// background sync/auth responses from the previous account cannot mutate the incoming workspace.
pub(crate) fn prepare_workspace_switch(app: &mut PaperCraftApp) {
    crate::canvas::commit_pending_text(app);
    app.session.cancel_live_stroke();
    app.session.cancel_live_eraser();
    app.view.text_insert_mode = false;
    app.view.text_editing = false;
    app.view.text_edit_index = None;
    app.view.text_edit_history_recorded = false;
    app.view.text_edit_created_by_checkpoint = false;
    app.view.text_draft_last_edit_ms = 0.0;
    app.view.text_draft_dirty_since_ms = 0.0;
    app.view.shape_insert_mode = false;
    app.view.shape_quick_tap_insert = false;
    app.view.shape_drag_start = None;
    app.view.shape_drag_end = None;
    app.view.shape_drag_touch_id = None;
    app.view.ruler_active = false;
    app.view.ruler_drag_mode = None;
    app.view.ruler_drag_touch_id = None;
    app.view.ruler_drag_anchor = None;
    app.view.clear_selection();
    app.view.color_picker.close();
    app.sync_local_logical_session_state(true);
    app.flush_pending_autosaves();
    app.flush_web_storage(true);
    app.sync_worker.bump_session_generation();
    app.sync_worker.pending_outcome = None;
    app.sync_worker.startup_sync_queued = false;
}

/// Resets view caches for the newly loaded workspace and enqueues an urgent persistence barrier.
pub(crate) fn finish_workspace_switch(app: &mut PaperCraftApp, ctx: &egui::Context) {
    app.view.open_tabs.clear();
    app.view.inspector_open = false;
    app.view.library_search.clear();
    app.view.library_show_trash = false;
    app.view.library_folder_filter = None;
    app.view.library_favorites_only = false;
    app.view.library_tag_filter = None;
    crate::navigation::clear_navigation_history(app);
    app.mesh_cache.clear();
    app.image_textures.clear();
    app.view.notebook_cameras.clear();
    app.view.active_camera_notebook_id = None;
    app.last_persisted_logical_session = None;
    app.local_session_dirty_since_s = None;
    app.pending_e2ee_startup_session_restore = false;
    crate::theme::apply_prefs_visuals(ctx, &app.session.prefs);
    crate::sync_view_to_active_notebook(app);
    app.flush_web_storage(true);
}

pub(crate) fn trigger_manual_sync(app: &mut PaperCraftApp, ctx: &egui::Context) {
    let Some(acct) = app.session.active_account_session().cloned() else {
        return;
    };
    if app.session.is_sync_in_flight() || app.session.is_cloud_e2ee_locked() {
        return;
    }
    let Some(batch) = app.session.prepare_sync_batch() else {
        return;
    };
    let key_ctx = app.session.active_account_key_context();
    let session_gen = app.sync_worker.current_session_generation();
    app.session.set_sync_in_flight(true);
    app.sync_worker.pending_focus_sync = false;
    app.sync_worker.pending_remote_change_pull = false;
    app.sync_worker.pending_remote_watermark = None;
    app.sync_worker.last_attempt_ui_ms = ctx.input(|i| i.time * 1000.0);
    if !dispatch_command(
        app,
        Some(ctx),
        SyncWorkerCommand::SyncNow {
            session_generation: session_gen,
            session: acct,
            batch: Box::new(batch),
            key_ctx,
        },
    ) {
        app.view.account.clear_transient_auth_status();
        app.session
            .record_sync_failure(false, "Background sync worker unavailable.".to_string());
    }
}

pub(crate) fn trigger_suspend_sync_if_dirty(app: &mut PaperCraftApp) {
    if !app.session.is_signed_in()
        || !app.session.is_viewing_cloud()
        || app.session.is_session_expired()
        || !app.session.is_sync_persistence_enabled()
        || app.session.is_sync_in_flight()
        || app.session.is_cloud_e2ee_locked()
        || app.session.cloud_pending_changes_count() == 0
    {
        return;
    }
    let Some(acct) = app.session.active_account_session().cloned() else {
        return;
    };
    let Some(batch) = app.session.prepare_sync_batch() else {
        return;
    };
    let key_ctx = app.session.active_account_key_context();
    let session_gen = app.sync_worker.current_session_generation();
    app.session.set_sync_in_flight(true);
    app.sync_worker.pending_remote_change_pull = false;
    app.sync_worker.pending_remote_watermark = None;
    if !dispatch_command(
        app,
        None,
        SyncWorkerCommand::SyncNow {
            session_generation: session_gen,
            session: acct,
            batch: Box::new(batch),
            key_ctx,
        },
    ) {
        app.session
            .record_sync_failure(false, "Background sync worker unavailable.".to_string());
    }
}

pub(crate) fn handle_web_sync_trigger(
    app: &mut PaperCraftApp,
    ctx: &egui::Context,
    reason: crate::WebSyncTriggerReason,
) {
    match reason {
        crate::WebSyncTriggerReason::TabHidden => {
            app.web_tab_visible = false;
            if app.view.text_editing {
                let _ = crate::canvas::checkpoint_inline_text_draft(app);
            }
            if crate::can_apply_live_document_updates(app) || app.view.text_editing {
                app.flush_web_storage(true);
            }
            if app.session.is_signed_in()
                && app.session.is_viewing_cloud()
                && !app.session.is_session_expired()
                && app.session.is_sync_persistence_enabled()
                && !app.session.is_sync_in_flight()
                && app.session.cloud_pending_changes_count() > 0
            {
                trigger_manual_sync(app, ctx);
            }
        }
        crate::WebSyncTriggerReason::TabVisible | crate::WebSyncTriggerReason::WindowFocused => {
            app.web_tab_visible = true;
            app.sync_worker.pending_focus_sync = true;
            app.sync_worker.watch_backoff_until_ui_ms = 0.0;
            ctx.request_repaint();
        }
        crate::WebSyncTriggerReason::NetworkOffline => {
            app.session.set_network_offline_state(true);
        }
        crate::WebSyncTriggerReason::NetworkOnline => {
            app.session.set_network_offline_state(false);
            app.sync_worker.next_retry_delay_ms = AUTO_SYNC_INITIAL_RETRY_MS;
            app.sync_worker.watch_backoff_until_ui_ms = 0.0;
            app.sync_worker.pending_focus_sync = true;
            ctx.request_repaint();
        }
        crate::WebSyncTriggerReason::PeerSyncFinished => {
            if app.session.cloud_pending_changes_count() > 0 {
                app.sync_worker.pending_focus_sync = true;
                app.sync_worker.next_retry_delay_ms = AUTO_SYNC_INITIAL_RETRY_MS;
                ctx.request_repaint();
            }
        }
    }
}

/// Creates a new isolated local account and switches into it after flushing any active workspace.
pub(crate) fn create_local_account_and_switch(
    app: &mut PaperCraftApp,
    ctx: &egui::Context,
    nickname_raw: &str,
) -> Result<(), String> {
    if app.is_blocking_transfer_active() {
        return Err("Wait until the current file transfer finishes.".to_string());
    }
    let nick = nickname_raw.trim().to_string();
    if nick.is_empty() {
        return Err("Please enter a nickname for the local account.".to_string());
    }
    let server_url = app.session.preferred_server_url().to_string();
    prepare_workspace_switch(app);
    let res = if app.session.needs_initial_nickname() {
        app.session.execute(
            "profile.completeFirstAccess",
            &serde_json::json!({ "nickname": nick }),
        )
    } else {
        app.session.execute(
            "profile.create",
            &serde_json::json!({ "nickname": nick, "switch_now": true }),
        )
    };
    if let Err(err) = res {
        return Err(err.to_string());
    }
    app.view.account.select_local_new_name.clear();
    app.view.account.select_local_error = None;
    app.view.account.new_profile_name.clear();
    app.view.account.disconnect_notice = None;
    app.view.account.reset_after_sign_out(&server_url);
    app.view.account.status_message = None;
    app.view.screen = crate::AppScreen::Home;
    finish_workspace_switch(app, ctx);
    maybe_report_local_discovery(app, ctx, ctx.input(|i| i.time * 1000.0));
    Ok(())
}

/// Switches into a saved local account on this device without password or network access,
/// persisting any active Offline-First cloud workspace cache while keeping cloud sessions cached.
pub(crate) fn switch_to_local_account_clean(
    app: &mut PaperCraftApp,
    ctx: &egui::Context,
    profile_id: &str,
) -> Result<(), String> {
    if app.is_blocking_transfer_active() {
        return Err("Wait until the current file transfer finishes.".to_string());
    }
    let server_url = app.session.preferred_server_url().to_string();
    prepare_workspace_switch(app);
    app.session
        .execute(
            "profile.switch",
            &serde_json::json!({ "target": "local", "profile_id": profile_id }),
        )
        .map_err(|err| err.to_string())?;
    app.view.account.disconnect_notice = None;
    app.view.account.reset_after_sign_out(&server_url);
    app.view.account.status_message = Some("Switched to local account.".to_string());
    finish_workspace_switch(app, ctx);
    Ok(())
}

/// Forgets a remembered server account from this device, deleting only its local cache
/// while keeping server data intact, and returning gracefully to local state if it was active.
pub(crate) fn complete_forget_server_account(
    app: &mut PaperCraftApp,
    ctx: &egui::Context,
    server_url: &str,
    user_id: &str,
    label: &str,
) -> Result<(), String> {
    if app.is_blocking_transfer_active() {
        return Err("Wait until the current file transfer finishes.".to_string());
    }
    let cached_sess = app.session.cached_server_session_for(server_url, user_id);
    let was_active = app.session.active_account_session().is_some_and(|s| {
        s.user.user_id == user_id
            && (s.server_url.eq_ignore_ascii_case(server_url)
                || papercraft_sync_protocol::normalize_server_url(server_url)
                    .is_ok_and(|u| u.eq_ignore_ascii_case(&s.server_url)))
    });
    if was_active {
        prepare_workspace_switch(app);
    }
    app.session
        .execute(
            "profile.forgetServerAccount",
            &serde_json::json!({ "serverUrl": server_url, "userId": user_id }),
        )
        .map_err(|err| err.to_string())?;
    if let Some(sess) = cached_sess {
        let _ = dispatch_command(app, Some(ctx), SyncWorkerCommand::Logout { session: sess });
    }
    app.view.account.clear_pending_forget_server();
    if was_active {
        app.view.account.disconnect_notice = None;
        app.view.account.reset_after_sign_out(server_url);
        app.view.screen = crate::AppScreen::Home;
        finish_workspace_switch(app, ctx);
        let next_modal = if app.session.has_any_saved_accounts() {
            crate::modal::ActiveModal::SelectLocalAccount
        } else {
            crate::modal::ActiveModal::FirstAccessNickname
        };
        crate::modal::open(app, next_modal);
    } else {
        app.flush_web_storage(true);
        if app.session.needs_initial_nickname() && !app.session.has_any_saved_accounts() {
            crate::modal::open(app, crate::modal::ActiveModal::FirstAccessNickname);
        }
    }
    app.view.account.error_message = None;
    app.view.account.status_message = Some(format!(
        "Forgot {label} and cleared its local cache on this device. Your server data remains intact."
    ));
    Ok(())
}

fn maybe_checkpoint_inline_text_draft(
    app: &mut PaperCraftApp,
    ctx: &egui::Context,
    now_wall_ms: i64,
) {
    if !app.view.text_editing || app.view.text_draft_dirty_since_ms <= 0.0 {
        return;
    }
    let now_f64 = now_wall_ms as f64;
    let since_last_edit = now_f64 - app.view.text_draft_last_edit_ms;
    let since_first_dirty = now_f64 - app.view.text_draft_dirty_since_ms;
    if since_last_edit >= TEXT_DRAFT_CHECKPOINT_IDLE_MS
        || since_first_dirty >= TEXT_DRAFT_CHECKPOINT_MAX_WAIT_MS
    {
        let _ = crate::canvas::checkpoint_inline_text_draft(app);
    } else {
        ctx.request_repaint_after(Duration::from_millis(250));
    }
}

fn maybe_apply_pending_sync_outcome(
    app: &mut PaperCraftApp,
    ctx: &egui::Context,
    can_sync_docs: bool,
) {
    if app.sync_worker.paused_for_migration
        || app.session.is_cloud_e2ee_locked()
        || app.is_blocking_transfer_active()
    {
        return;
    }
    if !can_sync_docs {
        if app.sync_worker.pending_outcome.is_some() {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
        return;
    }
    let Some(outcome) = app.sync_worker.pending_outcome.take() else {
        return;
    };
    let text_restore = if app.view.text_editing {
        let _ = crate::canvas::checkpoint_inline_text_draft(app);
        Some((
            app.session.doc.id.clone(),
            app.session.doc.current_page,
            app.view.text_insert_position,
            app.view.text_draft.clone(),
        ))
    } else {
        None
    };

    let prev_theme = app.session.prefs.theme;
    let prev_infinite = app.session.prefs.infinite_theme;
    let prev_toolbar_pos = app.session.prefs.toolbar_position;
    let prev_active_title = app.session.doc.title.clone();
    let prev_active_cover = app.session.doc.cover;
    let prev_rev = app.session.revision;
    app.drain_background_autosave();
    if let Err(err) = app.session.apply_sync_outcome(outcome) {
        app.sync_worker.pending_remote_watermark = None;
        app.sync_worker.pending_remote_change_pull = false;
        app.session.record_sync_failure(false, err);
        app.view.account.clear_transient_auth_status();
        return;
    }

    if let Some((prev_nb_id, prev_page, anchor, prev_draft)) = text_restore {
        crate::canvas::reconcile_live_text_editor_after_sync(
            app,
            ctx,
            &prev_nb_id,
            prev_page,
            anchor,
            &prev_draft,
        );
    }
    app.sync_worker.next_retry_delay_ms = AUTO_SYNC_INITIAL_RETRY_MS;
    let sync_session_enabled = app.session.is_sync_session_state_enabled();
    let still_behind =
        app.sync_worker
            .pending_remote_watermark
            .take()
            .is_some_and(|(rc, rp, rss)| {
                (rc == 0 && rp == 0 && rss == 0)
                    || rc > app.session.last_server_cursor()
                    || rp > app.session.synced_prefs_version()
                    || (sync_session_enabled && rss > app.session.synced_session_state_version())
            });
    app.sync_worker.pending_remote_change_pull = still_behind;
    app.view.account.clear_transient_auth_status();
    let active_url = app.session.server_url().to_string();
    app.view.account.clear_offline_after_sync(&active_url);
    if let Some(msg) = app.session.take_last_conflict_notice() {
        app.view.account.status_message = Some(msg);
    }
    if app.session.e2ee_status() == papercraft_engine::AccountE2eeStatus::Unlocked
        && app
            .session
            .active_account_session()
            .is_some_and(|s| s.user.e2ee_state == E2eeAccountState::Upgrading)
        && app.session.cloud_pending_changes_count() == 0
        && let Some(acct) = app.session.active_account_session().cloned()
    {
        let key_epoch = app
            .session
            .active_account_key_context()
            .map_or(1, |k| k.key_epoch);
        let _ = dispatch_command(
            app,
            Some(ctx),
            SyncWorkerCommand::FinalizeE2eeUpgrade {
                session_generation: app.sync_worker.current_session_generation(),
                session: acct,
                key_epoch,
            },
        );
    }
    if app.session.revision != prev_rev {
        app.mesh_cache.clear();
    }
    if app.session.revision != prev_rev || app.session.has_queued_web_delta() {
        app.flush_web_storage(true);
    }
    crate::tab_strip::sync_open_tabs(app);
    crate::apply_remote_logical_session_restore(app);
    if app.session.prefs.theme != prev_theme || app.session.prefs.infinite_theme != prev_infinite {
        crate::theme::apply_prefs_visuals(ctx, &app.session.prefs);
    }
    if app.session.prefs.toolbar_position != prev_toolbar_pos
        && app.session.prefs.toolbar_position.is_vertical()
        && app.view.pages_sidebar_open
        && app.view.inspector_open
    {
        app.view.pages_sidebar_open = false;
        app.view.last_side_drawer = crate::SideDrawerKind::Settings;
    }
    if app.session.doc.title != prev_active_title || app.session.doc.cover != prev_active_cover {
        app.view.notebook_title_draft = app.session.doc.title.clone();
        app.view.notebook_cover_draft = app.session.doc.cover;
    }
}

fn maybe_schedule_auto_sync(
    app: &mut PaperCraftApp,
    ctx: &egui::Context,
    now_ui_ms: f64,
    can_sync_docs: bool,
) {
    if !app.session.is_signed_in()
        || !app.session.is_viewing_cloud()
        || app.session.is_session_expired()
        || app.session.is_sync_in_flight()
        || app.sync_worker.paused_for_migration
        || app.session.is_cloud_e2ee_locked()
        || app.is_blocking_transfer_active()
        || app.sync_worker.pending_outcome.is_some()
        || !can_sync_docs
        || !app.session.is_sync_persistence_enabled()
    {
        return;
    }

    let estimated_dirty_bytes = app.session.dirty_sync_estimated_payload_bytes();
    let debounce_ms = adaptive_sync_debounce_ms(estimated_dirty_bytes);
    let max_wait_ms = adaptive_sync_max_wait_ms(estimated_dirty_bytes);
    let elapsed_since_last = now_ui_ms - app.sync_worker.last_attempt_ui_ms;
    let is_disconnected = matches!(
        app.session.sync_status_summary().connection,
        papercraft_sync::SyncConnectionState::Offline | papercraft_sync::SyncConnectionState::Error
    );
    let dirty_gate_ms = if is_disconnected {
        app.sync_worker.next_retry_delay_ms
    } else {
        debounce_ms
    };
    let should_startup_sync = !app.sync_worker.startup_sync_queued;
    let now_wall_ms = now_unix_ms();
    let last_dirty_ready = app.session.last_dirty_at_ms().is_some_and(|dirty_wall_ms| {
        now_wall_ms.saturating_sub(dirty_wall_ms) >= debounce_ms as i64
    });
    let first_dirty_ready = app
        .session
        .first_dirty_at_ms()
        .is_some_and(|first_wall_ms| {
            now_wall_ms.saturating_sub(first_wall_ms) >= max_wait_ms as i64
        });
    let has_dirty_ready =
        (last_dirty_ready || first_dirty_ready) && elapsed_since_last >= dirty_gate_ms;
    let has_recent_local_edit = app.session.last_dirty_at_ms().is_some_and(|dirty_wall_ms| {
        let delta = now_wall_ms - dirty_wall_ms;
        delta >= 0 && delta < debounce_ms as i64
    });
    let remote_signal_pull = app.sync_worker.pending_remote_change_pull;
    let idle_pull_interval = if app.sync_worker.watch_unsupported {
        AUTO_SYNC_WATCH_FALLBACK_PULL_MS
    } else {
        AUTO_SYNC_IDLE_PULL_MS
    };
    let periodic_pull = !has_recent_local_edit
        && app.web_tab_visible
        && elapsed_since_last >= idle_pull_interval.max(app.sync_worker.next_retry_delay_ms);
    let focus_pull = !has_recent_local_edit
        && app.sync_worker.pending_focus_sync
        && elapsed_since_last >= AUTO_SYNC_FOCUS_PULL_MIN_MS;

    if should_startup_sync || has_dirty_ready || remote_signal_pull || periodic_pull || focus_pull {
        app.sync_worker.startup_sync_queued = true;
        app.sync_worker.pending_focus_sync = false;
        trigger_manual_sync(app, ctx);
    } else if app.session.last_dirty_at_ms().is_some() || app.sync_worker.pending_remote_change_pull
    {
        ctx.request_repaint_after(Duration::from_millis(250));
    } else if app.web_tab_visible {
        let wait_ms = if app.sync_worker.watch_unsupported {
            1_500
        } else {
            5_000
        };
        ctx.request_repaint_after(Duration::from_millis(wait_ms));
    }
}

fn maybe_arm_remote_watch(app: &mut PaperCraftApp, ctx: &egui::Context, now_ui_ms: f64) {
    let is_disconnected = matches!(
        app.session.sync_status_summary().connection,
        papercraft_sync::SyncConnectionState::Offline | papercraft_sync::SyncConnectionState::Error
    );
    if !app.session.is_signed_in()
        || !app.session.is_viewing_cloud()
        || app.session.is_session_expired()
        || !app.session.is_sync_persistence_enabled()
        || !app.web_tab_visible
        || !app.sync_worker.startup_sync_queued
        || app.session.is_sync_in_flight()
        || app.sync_worker.paused_for_migration
        || app.session.is_cloud_e2ee_locked()
        || app.is_blocking_transfer_active()
        || app.sync_worker.pending_outcome.is_some()
        || app.sync_worker.watch_in_flight
        || app.sync_worker.watch_unsupported
        || app.sync_worker.pending_remote_change_pull
        || is_disconnected
        || app
            .view
            .account
            .is_server_incompatible(app.session.server_url())
        || now_ui_ms < app.sync_worker.watch_backoff_until_ui_ms
    {
        return;
    }
    let Some(session) = app.session.active_account_session().cloned() else {
        return;
    };
    let cmd = SyncWorkerCommand::WatchChanges {
        session_generation: app.sync_worker.current_session_generation(),
        session,
        since_cursor: app.session.last_server_cursor(),
        prefs_version: app.session.synced_prefs_version(),
        session_state_version: app.session.synced_session_state_version(),
        watch_session_state: app.session.is_sync_session_state_enabled(),
        timeout_ms: WATCH_LONG_POLL_TIMEOUT_MS,
    };
    if dispatch_watch_command(app, Some(ctx), cmd) {
        app.sync_worker.watch_in_flight = true;
    }
}

pub(crate) fn poll_and_tick(app: &mut PaperCraftApp, ctx: &egui::Context, now_ui_ms: f64) {
    if app.session.is_lock_released_for_handoff() {
        return;
    }
    drain_worker_events(app, ctx);
    let focused = ctx.input(|i| i.viewport().focused.unwrap_or(true));
    if focused && !app.last_viewport_focused {
        app.sync_worker.pending_focus_sync = true;
        app.maybe_rescan_on_focus(ctx, now_ui_ms);
    }
    app.last_viewport_focused = focused;

    maybe_checkpoint_inline_text_draft(app, ctx, now_unix_ms());
    let can_mutate_docs = crate::can_apply_live_document_updates_now(app);
    if can_mutate_docs {
        maybe_report_local_discovery(app, ctx, now_ui_ms);
    }
    let can_sync_docs =
        can_mutate_docs || crate::can_checkpoint_and_sync_during_idle_text_edit(app);
    maybe_apply_pending_sync_outcome(app, ctx, can_sync_docs);
    maybe_schedule_auto_sync(app, ctx, now_ui_ms, can_sync_docs);
    maybe_arm_remote_watch(app, ctx, now_ui_ms);
}

fn drain_worker_events(app: &mut PaperCraftApp, ctx: &egui::Context) {
    while let Ok(evt) = app.sync_worker.evt_rx.try_recv() {
        apply_worker_event(app, ctx, evt);
    }
}

fn backfill_auth_server_id_from_probe(app: &PaperCraftApp, auth: &mut ActiveAccountSession) {
    if auth.server_id.is_none()
        && let Some(sid) = app
            .view
            .account
            .probe_for(&auth.server_url)
            .server_id()
            .and_then(papercraft_sync_protocol::sanitize_server_id)
    {
        auth.server_id = Some(sid);
    }
}

fn record_observed_server_id_from_info(
    app: &mut PaperCraftApp,
    server_url: &str,
    observed_server_id: Option<&str>,
) {
    if let Some(sid) = observed_server_id
        && app.session.record_observed_server_id(server_url, sid)
    {
        app.flush_web_storage(false);
    }
}

/// Applies an authenticated cloud session hydrated into the Offline-First cache from `initial_pull`.
#[cfg(test)]
pub(crate) fn complete_authenticated_switch(
    app: &mut PaperCraftApp,
    ctx: &egui::Context,
    auth: ActiveAccountSession,
    initial_pull: SyncPullResponse,
) {
    complete_authenticated_switch_with_key(app, ctx, auth, initial_pull, None);
}

/// Applies an authenticated cloud session together with an optional already-unlocked
/// [`AccountKeyContext`] so encrypted accounts immediately apply `initial_pull`.
pub(crate) fn complete_authenticated_switch_with_key(
    app: &mut PaperCraftApp,
    ctx: &egui::Context,
    mut auth: ActiveAccountSession,
    initial_pull: SyncPullResponse,
    unlocked_key_ctx: Option<AccountKeyContext>,
) {
    let label = auth.user.primary_label();
    let server_url = auth.server_url.clone();
    backfill_auth_server_id_from_probe(app, &mut auth);
    prepare_workspace_switch(app);
    app.view.account.apply_auth_ok(&server_url, &label);
    app.view.account.sync_identity_from_session(Some(&auth));
    app.view.account.disconnect_notice = None;
    app.session
        .enter_online_server_session_with_key(auth, initial_pull, unlocked_key_ctx, true);
    if let Some(msg) = app.session.take_last_conflict_notice() {
        app.view.account.status_message = Some(msg);
    }
    app.sync_worker.next_retry_delay_ms = AUTO_SYNC_INITIAL_RETRY_MS;
    app.sync_worker.startup_sync_queued = true;
    app.sync_worker.last_attempt_ui_ms = ctx.input(|i| i.time * 1000.0);
    finish_workspace_switch(app, ctx);
    if app.session.is_cloud_e2ee_locked() {
        if app.view.active_modal != Some(crate::modal::ActiveModal::E2eeUnlock) {
            crate::e2ee_modal::open_unlock_modal(app);
        }
    } else {
        if matches!(
            app.view.active_modal,
            Some(
                crate::modal::ActiveModal::SelectLocalAccount
                    | crate::modal::ActiveModal::ConvertLocalAccount
                    | crate::modal::ActiveModal::AccountSync
                    | crate::modal::ActiveModal::AddAccount
            )
        ) {
            crate::modal::close(app);
        }
        crate::apply_remote_logical_session_restore(app);
    }
    if app.session.cloud_pending_changes_count() > 0 && !app.session.is_sync_in_flight() {
        trigger_manual_sync(app, ctx);
    }
}

/// Signs out cleanly from a server session after flushing local changes, keeping Offline-First
/// server caches or local accounts accessible according to the session settings.
pub(crate) fn complete_sign_out(app: &mut PaperCraftApp, ctx: &egui::Context) {
    let prev_url = app
        .session
        .active_account_session()
        .map(|s| s.server_url.clone())
        .unwrap_or_else(|| app.session.preferred_server_url().to_string());
    let outgoing_sess = app.session.active_account_session().cloned();
    prepare_workspace_switch(app);
    if let Some(sess) = outgoing_sess {
        let _ = dispatch_command(app, Some(ctx), SyncWorkerCommand::Logout { session: sess });
    }
    let _ = app.session.sign_out_from_server_session();
    app.view.screen = crate::AppScreen::Home;
    app.view.account.disconnect_notice = None;
    app.view.account.reset_after_sign_out(&prev_url);
    finish_workspace_switch(app, ctx);
    let next_modal = if app.session.has_any_saved_accounts() {
        crate::modal::ActiveModal::SelectLocalAccount
    } else {
        crate::modal::ActiveModal::FirstAccessNickname
    };
    crate::modal::open(app, next_modal);
}

/// Resets in-flight sync/watch workers targeting a previous server URL after an active cloud
/// account is rebound to `new_url`, persists Web storage, and triggers an immediate sync.
pub(crate) fn finish_active_server_url_rebind(
    app: &mut PaperCraftApp,
    ctx: &egui::Context,
    new_url: &str,
) {
    app.sync_worker.bump_session_generation();
    app.sync_worker.pending_outcome = None;
    app.sync_worker.startup_sync_queued = false;
    app.sync_worker.next_retry_delay_ms = AUTO_SYNC_INITIAL_RETRY_MS;
    app.view.account.disconnect_notice = None;
    app.flush_web_storage(true);

    let probe = app.view.account.probe_for(new_url);
    if !probe.is_connected()
        && let Ok(norm) = papercraft_sync_protocol::normalize_server_url(new_url)
    {
        let checking = crate::account_modal::ServerProbeState::Checking {
            server_url: norm.clone(),
        };
        app.view
            .account
            .server_probes
            .insert(norm.clone(), checking.clone());
        if crate::account_modal::urls_match(&app.view.account.server_url, &norm) {
            app.view.account.probe = checking;
        }
        let _ = dispatch_command(
            app,
            Some(ctx),
            SyncWorkerCommand::TestConnection { server_url: norm },
        );
    }

    if let Some(compat) = app.view.account.compatibility_for(new_url)
        && compat.is_blocked()
    {
        app.session.record_sync_failure(false, compat.to_string());
        app.sync_worker.next_retry_delay_ms = 60_000.0;
        return;
    }
    if app.session.is_viewing_cloud()
        && !app.session.is_session_expired()
        && !app.session.is_cloud_e2ee_locked()
    {
        trigger_manual_sync(app, ctx);
    }
}

fn maybe_auto_rebind_matching_server_on_health_ok(
    app: &mut PaperCraftApp,
    ctx: &egui::Context,
    server_url: &str,
    observed_server_id: Option<&str>,
) -> bool {
    if !app.session.is_viewing_cloud()
        || app.is_blocking_transfer_active()
        || app.session.is_local_storage_locked()
        || matches!(
            app.view.active_modal,
            Some(
                crate::modal::ActiveModal::AddAccount
                    | crate::modal::ActiveModal::SelectLocalAccount
                    | crate::modal::ActiveModal::ConvertLocalAccount
            )
        )
    {
        return false;
    }
    let Some(obs_sid) = observed_server_id.and_then(papercraft_sync_protocol::sanitize_server_id)
    else {
        return false;
    };
    let Some(active) = app.session.active_account_session().cloned() else {
        return false;
    };
    if crate::account_modal::urls_match(&active.server_url, server_url) {
        return false;
    }
    if !crate::account_modal::urls_match(app.session.preferred_server_url(), server_url) {
        return false;
    }
    let Some(active_sid) = active
        .server_id
        .as_deref()
        .and_then(papercraft_sync_protocol::sanitize_server_id)
    else {
        return false;
    };
    if active_sid != obs_sid {
        return false;
    }
    if let Some(compat) = app.view.account.compatibility_for(server_url)
        && compat.is_blocked()
    {
        return false;
    }
    let params = serde_json::json!({
        "url": server_url,
        "observed_server_id": obs_sid,
    });
    let Ok(val) = app.session.execute("sync.setServerUrl", &params) else {
        return false;
    };
    let rebound = val
        .get("reboundActiveAccount")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false);
    if !rebound {
        return false;
    }
    let norm = val
        .get("serverUrl")
        .and_then(serde_json::Value::as_str)
        .unwrap_or(server_url)
        .to_string();
    app.view.account.server_url = norm.clone();
    app.view
        .account
        .sync_identity_from_session(app.session.active_account_session());
    app.view.account.error_message = None;
    app.view.account.clear_pending_forget_server();
    app.view.account.status_message = Some(format!("Reconnected to Paper Craft Sync at {norm}."));
    finish_active_server_url_rebind(app, ctx, &norm);
    true
}

fn handle_health_ok_event(
    app: &mut PaperCraftApp,
    ctx: &egui::Context,
    server_url: String,
    info: ServerInfoResponse,
) {
    let observed_server_id = info.server_id.clone();
    app.session.set_network_offline_state(false);
    app.view.account.apply_health_ok(server_url.clone(), info);
    record_observed_server_id_from_info(app, &server_url, observed_server_id.as_deref());
    if !maybe_auto_rebind_matching_server_on_health_ok(
        app,
        ctx,
        &server_url,
        observed_server_id.as_deref(),
    ) {
        handle_health_ok_reconnect(app, ctx, &server_url);
    }
}

fn handle_health_ok_reconnect(app: &mut PaperCraftApp, ctx: &egui::Context, server_url: &str) {
    let matches_active = app
        .session
        .active_account_session()
        .is_some_and(|s| crate::account_modal::urls_match(&s.server_url, server_url));
    if !app.session.is_viewing_cloud() || !matches_active || app.session.is_session_expired() {
        return;
    }
    if let Some(compat) = app.view.account.compatibility_for(server_url)
        && compat.is_blocked()
    {
        app.session.record_sync_failure(false, compat.to_string());
        app.sync_worker.next_retry_delay_ms = 60_000.0;
        return;
    }
    app.sync_worker.next_retry_delay_ms = AUTO_SYNC_INITIAL_RETRY_MS;
    let was_disconnected = matches!(
        app.session.sync_status_summary().connection,
        papercraft_sync::SyncConnectionState::Offline | papercraft_sync::SyncConnectionState::Error
    );
    if (was_disconnected || app.session.cloud_pending_changes_count() > 0)
        && !app.session.is_sync_in_flight()
    {
        trigger_manual_sync(app, ctx);
    }
}

pub(crate) fn request_remote_session_state_pull(app: &mut PaperCraftApp, ctx: &egui::Context) {
    if !app.session.is_viewing_cloud() || !app.session.is_sync_session_state_enabled() {
        return;
    }
    app.sync_worker.pending_remote_change_pull = true;
    ctx.request_repaint();
}

fn handle_remote_changes_available(
    app: &mut PaperCraftApp,
    ctx: &egui::Context,
    server_cursor: u64,
    prefs_version: u64,
    session_state_version: u64,
) {
    app.sync_worker.watch_in_flight = false;
    let sync_session_enabled = app.session.is_sync_session_state_enabled();
    let watermark_known = server_cursor > 0 || prefs_version > 0 || session_state_version > 0;
    let ahead = !watermark_known
        || server_cursor > app.session.last_server_cursor()
        || prefs_version > app.session.synced_prefs_version()
        || (sync_session_enabled
            && session_state_version > app.session.synced_session_state_version());
    if !ahead {
        return;
    }
    let effective_ss = if sync_session_enabled {
        session_state_version
    } else {
        0
    };
    let next = match app.sync_worker.pending_remote_watermark {
        Some((prev_c, prev_p, prev_ss)) => (
            prev_c.max(server_cursor),
            prev_p.max(prefs_version),
            prev_ss.max(effective_ss),
        ),
        None => (server_cursor, prefs_version, effective_ss),
    };
    app.sync_worker.pending_remote_watermark = Some(next);
    app.sync_worker.pending_remote_change_pull = true;
    ctx.request_repaint();
}

pub(crate) fn apply_e2ee_bundle_fetched(
    app: &mut PaperCraftApp,
    ctx: &egui::Context,
    user_id: String,
    e2ee_state: E2eeAccountState,
    encryption_mode: AccountEncryptionMode,
    bundle: Option<E2eeKeyBundle>,
    managed_dek: Option<Arc<AccountDek>>,
) {
    if encryption_mode.is_encrypted() {
        app.session
            .set_active_cloud_encryption_mode(encryption_mode, e2ee_state);
    }
    if let Some(ref b) = bundle {
        app.session.set_active_e2ee_key_bundle(Some(b.clone()));
    }
    if encryption_mode.is_server_managed()
        && let Some(dek) = managed_dek
    {
        let kctx = AccountKeyContext::new(&user_id, 1, dek);
        match app.session.unlock_active_cloud_account(kctx, true) {
            Ok(()) => {
                app.view.e2ee_unlock.reset();
                app.sync_worker.startup_sync_queued = true;
                finish_workspace_switch(app, ctx);
                if app.view.active_modal == Some(crate::modal::ActiveModal::E2eeUnlock) {
                    crate::modal::close(app);
                }
            }
            Err(err) => {
                app.view.e2ee_unlock.busy = false;
                app.view.e2ee_unlock.error = Some(err);
            }
        }
        return;
    }
    if !app.view.e2ee_unlock.busy {
        return;
    }
    let has_user_credentials = match app.view.e2ee_unlock.mode {
        crate::e2ee_modal::E2eeUnlockMode::Password => !app.view.e2ee_unlock.password.is_empty(),
        crate::e2ee_modal::E2eeUnlockMode::RecoveryKey => {
            !app.view.e2ee_unlock.recovery_key_input.trim().is_empty()
        }
    };
    if let Some(b) = bundle {
        if has_user_credentials {
            crate::e2ee_modal::try_unlock_with_bundle(app, ctx, &user_id, &b);
        } else {
            // Bundle arrived from an automatic fetch before the user entered credentials:
            // re-enable the form cleanly without displaying a premature error.
            app.view.e2ee_unlock.busy = false;
            app.view.e2ee_unlock.error = None;
        }
    } else {
        app.view.e2ee_unlock.busy = false;
        app.view.e2ee_unlock.error = Some(match e2ee_state {
            E2eeAccountState::LegacyPlaintext => {
                "No encryption key bundle is stored on the server for this account.".to_string()
            }
            _ => "Encryption key could not be retrieved from the server.".to_string(),
        });
    }
}

fn apply_managed_encryption_enabled(
    app: &mut PaperCraftApp,
    ctx: &egui::Context,
    e2ee_state: E2eeAccountState,
    dek: Arc<AccountDek>,
) {
    app.view.encryption_mode_choice.clear();
    app.session
        .set_active_cloud_encryption_mode(AccountEncryptionMode::ServerManaged, e2ee_state);
    crate::modal::close(app);
    let Some(acct) = app.session.active_account_session().cloned() else {
        return;
    };
    let kctx = AccountKeyContext::new(acct.user.user_id, 1, dek);
    #[cfg(not(target_arch = "wasm32"))]
    if app.session.desktop_root_dir().is_some() {
        crate::transfer_overlay::start_e2ee_upgrade_overlay(app, kctx, false, ctx);
    } else {
        let _ = app.session.unlock_active_cloud_account(kctx, true);
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = app.session.unlock_active_cloud_account(kctx, true);
        let _ = ctx;
    }
}

fn apply_standard_upgraded_to_e2ee(
    app: &mut PaperCraftApp,
    bundle: E2eeKeyBundle,
    e2ee_state: E2eeAccountState,
) {
    app.view.e2ee_recovery.clear();
    app.session.set_active_e2ee_key_bundle(Some(bundle));
    app.session
        .set_active_cloud_encryption_mode(AccountEncryptionMode::EndToEnd, e2ee_state);
    app.view.storage_status_feedback = Some((
        false,
        "Upgraded to Maximum Privacy (End-to-End Encrypted). Server-managed recovery has been removed.".to_string(),
    ));
    crate::modal::close(app);
}

fn apply_e2ee_bundle_upserted(
    app: &mut PaperCraftApp,
    ctx: &egui::Context,
    bundle: E2eeKeyBundle,
    dek: Option<Arc<AccountDek>>,
    is_upgrade: bool,
) {
    app.session.set_active_e2ee_key_bundle(Some(bundle.clone()));
    app.view.e2ee_recovery.busy = false;
    app.view.e2ee_unlock.busy = false;
    if is_upgrade {
        app.session.set_active_cloud_encryption_mode(
            AccountEncryptionMode::EndToEnd,
            E2eeAccountState::Upgrading,
        );
        if let Some(dek) = dek
            && let Some(acct) = app.session.active_account_session().cloned()
        {
            let kctx = AccountKeyContext::new(acct.user.user_id, bundle.key_epoch, dek);
            app.view.e2ee_recovery.clear();
            crate::modal::close(app);
            #[cfg(not(target_arch = "wasm32"))]
            if app.session.desktop_root_dir().is_some() {
                crate::transfer_overlay::start_e2ee_upgrade_overlay(app, kctx, false, ctx);
            } else {
                let _ = app.session.unlock_active_cloud_account(kctx, true);
            }
            #[cfg(target_arch = "wasm32")]
            {
                let _ = app.session.unlock_active_cloud_account(kctx, true);
                let _ = ctx;
            }
        }
    } else if let Some(dek) = dek
        && let Some(acct) = app.session.active_account_session().cloned()
    {
        let kctx = AccountKeyContext::new(acct.user.user_id, bundle.key_epoch, dek);
        let remember = app.view.e2ee_unlock.remember_on_device;
        let _ = app.session.unlock_active_cloud_account(kctx, remember);
        app.view.e2ee_unlock.reset();
        crate::modal::close(app);
    } else {
        app.view.e2ee_recovery.clear();
        app.view.storage_status_feedback = Some((false, "Recovery key updated.".to_string()));
        crate::modal::close(app);
    }
}

fn apply_auth_ok_event(
    app: &mut PaperCraftApp,
    ctx: &egui::Context,
    auth: ActiveAccountSession,
    initial_pull: SyncPullResponse,
    unlocked_key_ctx: Option<AccountKeyContext>,
    key_bundle: Option<E2eeKeyBundle>,
    post_password_reset: bool,
) {
    app.session.set_network_offline_state(false);
    let is_e2ee = auth.user.effective_encryption_mode().is_end_to_end();
    if let Some(bundle) = key_bundle {
        app.session.set_active_e2ee_key_bundle(Some(bundle));
    }
    let has_key = unlocked_key_ctx.is_some();
    complete_authenticated_switch_with_key(app, ctx, auth, initial_pull, unlocked_key_ctx);
    if post_password_reset && is_e2ee && !has_key {
        crate::e2ee_modal::open_unlock_modal_for_e2ee_password_reset(app);
    }
}

fn apply_convert_local_ok_event(
    app: &mut PaperCraftApp,
    ctx: &egui::Context,
    source_profile_id: String,
    mut auth: ActiveAccountSession,
    initial_pull: SyncPullResponse,
    unlocked_key_ctx: Option<AccountKeyContext>,
    key_bundle: Option<E2eeKeyBundle>,
) {
    app.session.set_network_offline_state(false);
    let label = auth.user.primary_label();
    let server_url = auth.server_url.clone();
    backfill_auth_server_id_from_probe(app, &mut auth);
    if let Some(bundle) = key_bundle {
        app.session.set_active_e2ee_key_bundle(Some(bundle));
    }
    #[cfg(not(target_arch = "wasm32"))]
    let defer_local_encryption =
        unlocked_key_ctx.is_some() && app.session.desktop_root_dir().is_some();
    #[cfg(target_arch = "wasm32")]
    let defer_local_encryption = false;

    prepare_workspace_switch(app);
    app.view.account.apply_convert_local_ok(&server_url, &label);
    app.view.account.sync_identity_from_session(Some(&auth));
    app.view.account.disconnect_notice = None;
    app.session.complete_local_account_conversion_with_key(
        &source_profile_id,
        auth,
        initial_pull,
        if defer_local_encryption {
            None
        } else {
            unlocked_key_ctx.clone()
        },
        defer_local_encryption,
    );
    app.sync_worker.next_retry_delay_ms = 8_000.0;
    app.sync_worker.startup_sync_queued = true;
    app.sync_worker.last_attempt_ui_ms = ctx.input(|i| i.time * 1000.0);
    finish_workspace_switch(app, ctx);
    if matches!(
        app.view.active_modal,
        Some(
            crate::modal::ActiveModal::ConvertLocalAccount | crate::modal::ActiveModal::AccountSync
        )
    ) {
        crate::modal::close(app);
    }
    if let Some(kctx) = unlocked_key_ctx {
        #[cfg(not(target_arch = "wasm32"))]
        if defer_local_encryption {
            crate::transfer_overlay::start_e2ee_upgrade_overlay(app, kctx, true, ctx);
        }
        #[cfg(target_arch = "wasm32")]
        let _ = kctx;
    }
}

fn apply_e2ee_bundle_err(app: &mut PaperCraftApp, is_upgrade: bool, message: String) {
    app.view.encryption_mode_choice.busy = false;
    app.view.e2ee_recovery.busy = false;
    app.view.e2ee_unlock.busy = false;
    if app.view.active_modal == Some(crate::modal::ActiveModal::EncryptionModeChoice) {
        app.view.encryption_mode_choice.error = Some(message);
    } else if is_upgrade || app.view.active_modal != Some(crate::modal::ActiveModal::E2eeUnlock) {
        app.view.e2ee_recovery.error = Some(message);
    } else {
        app.view.e2ee_unlock.error = Some(message);
    }
}

fn apply_encryption_worker_event(
    app: &mut PaperCraftApp,
    ctx: &egui::Context,
    evt: SyncWorkerEvent,
) {
    match evt {
        SyncWorkerEvent::E2eeBundleFetched {
            user_id,
            e2ee_state,
            encryption_mode,
            bundle,
            managed_dek,
            ..
        } => apply_e2ee_bundle_fetched(
            app,
            ctx,
            user_id,
            e2ee_state,
            encryption_mode,
            bundle,
            managed_dek,
        ),
        SyncWorkerEvent::E2eeBundleUpserted {
            bundle,
            dek,
            is_upgrade,
            ..
        } => apply_e2ee_bundle_upserted(app, ctx, bundle, dek, is_upgrade),
        SyncWorkerEvent::ManagedEncryptionEnabled {
            e2ee_state, dek, ..
        } => apply_managed_encryption_enabled(app, ctx, e2ee_state, dek),
        SyncWorkerEvent::StandardUpgradedToE2ee {
            bundle, e2ee_state, ..
        } => apply_standard_upgraded_to_e2ee(app, bundle, e2ee_state),
        SyncWorkerEvent::E2eeBundleErr {
            is_upgrade,
            message,
            ..
        } => apply_e2ee_bundle_err(app, is_upgrade, message),
        SyncWorkerEvent::E2eeUpgradeFinalized { .. } => {
            app.session.mark_active_cloud_e2ee_active();
            let msg = if app.session.active_encryption_mode().is_server_managed() {
                "Standard Encryption is active on this device and server."
            } else {
                "End-to-end encryption is active on this device and server."
            };
            app.view.storage_status_feedback = Some((false, msg.to_string()));
        }
        _ => {}
    }
}

pub(crate) fn apply_worker_event(
    app: &mut PaperCraftApp,
    ctx: &egui::Context,
    evt: SyncWorkerEvent,
) {
    if let Some(session_gen) = evt.session_generation()
        && session_gen != app.sync_worker.current_session_generation()
    {
        return;
    }
    match evt {
        SyncWorkerEvent::HealthOk { server_url, info } => {
            handle_health_ok_event(app, ctx, server_url, info);
        }
        SyncWorkerEvent::HealthErr {
            server_url,
            message,
        } => {
            app.view.account.apply_health_err(server_url, message);
        }
        SyncWorkerEvent::ServerInfoObserved { server_url, info } => {
            let observed_server_id = info.server_id.clone();
            app.view
                .account
                .record_observed_server_info(server_url.clone(), info);
            record_observed_server_id_from_info(app, &server_url, observed_server_id.as_deref());
        }
        SyncWorkerEvent::AuthOk {
            auth,
            initial_pull,
            unlocked_key_ctx,
            key_bundle,
            post_password_reset,
            ..
        } => apply_auth_ok_event(
            app,
            ctx,
            auth,
            *initial_pull,
            unlocked_key_ctx,
            key_bundle,
            post_password_reset,
        ),
        SyncWorkerEvent::AuthErr {
            offline, message, ..
        } => {
            if offline {
                let target_url = app.view.account.server_url.clone();
                app.view.account.mark_server_offline(&target_url, &message);
            }
            app.view.account.apply_auth_err(message);
        }
        SyncWorkerEvent::ConvertLocalProgress {
            source_profile_id,
            stage,
            completed,
            total,
            ..
        } => {
            if app.view.account.convert_source_profile_id == source_profile_id {
                app.view
                    .account
                    .apply_convert_local_progress(stage, completed, total);
            }
        }
        SyncWorkerEvent::ConvertLocalOk {
            source_profile_id,
            auth,
            initial_pull,
            unlocked_key_ctx,
            key_bundle,
            ..
        } => apply_convert_local_ok_event(
            app,
            ctx,
            source_profile_id,
            auth,
            *initial_pull,
            unlocked_key_ctx,
            key_bundle,
        ),
        SyncWorkerEvent::ConvertLocalErr {
            offline, message, ..
        } => {
            if offline {
                let target_url = app.view.account.server_url.clone();
                app.view.account.mark_server_offline(&target_url, &message);
            }
            app.view.account.apply_convert_local_err(message);
        }
        SyncWorkerEvent::PasswordResetRequired {
            identifier,
            prefill_code,
            message,
            ..
        } => {
            app.view
                .account
                .enter_password_reset_flow(identifier, prefill_code, message);
            if app.view.active_modal == Some(crate::modal::ActiveModal::SelectLocalAccount) {
                app.view.account.selector_other_server_open = true;
            } else {
                app.view.account.modal_mode = crate::account_modal::AccountModalMode::Add;
                app.view.account.add_account_mode = crate::account_modal::AddAccountMode::Server;
                if app.view.active_modal != Some(crate::modal::ActiveModal::AddAccount)
                    && app.view.active_modal != Some(crate::modal::ActiveModal::AccountSync)
                {
                    crate::modal::open(app, crate::modal::ActiveModal::AddAccount);
                }
            }
        }
        SyncWorkerEvent::ProfileUpdated {
            updated_session, ..
        } => {
            let next_username = updated_session.user.username.clone();
            let next_display = updated_session.user.display_name.clone();
            app.session.update_active_session_tokens(updated_session);
            app.view
                .account
                .apply_profile_updated(&next_username, &next_display);
        }
        SyncWorkerEvent::ProfileUpdateErr {
            offline,
            unauthorized,
            message,
            ..
        } => {
            if offline {
                if let Some(url) = app
                    .session
                    .active_account_session()
                    .map(|s| s.server_url.clone())
                {
                    app.view.account.mark_server_offline(&url, &message);
                }
                app.view.account.apply_profile_update_err(
                    "Server is offline — updating your profile requires an online connection."
                        .to_string(),
                );
            } else if unauthorized {
                app.session.record_session_expired(
                    "Session expired — enter your password to resume syncing. Changes remain saved locally."
                        .to_string(),
                );
                app.view.account.apply_profile_update_err(
                    "Session expired — enter your password in the banner above to update your profile."
                        .to_string(),
                );
            } else {
                app.view.account.apply_profile_update_err(message);
            }
        }
        SyncWorkerEvent::PasswordChanged {
            updated_session,
            updated_bundle,
            ..
        } => {
            app.session.update_active_session_tokens(updated_session);
            if let Some(bundle) = updated_bundle {
                app.session.set_active_e2ee_key_bundle(Some(bundle));
            }
            app.view.account.apply_password_changed();
        }
        evt @ (SyncWorkerEvent::E2eeBundleFetched { .. }
        | SyncWorkerEvent::E2eeBundleUpserted { .. }
        | SyncWorkerEvent::ManagedEncryptionEnabled { .. }
        | SyncWorkerEvent::StandardUpgradedToE2ee { .. }
        | SyncWorkerEvent::E2eeBundleErr { .. }
        | SyncWorkerEvent::E2eeUpgradeFinalized { .. }) => {
            apply_encryption_worker_event(app, ctx, evt);
        }
        SyncWorkerEvent::PasswordChangeErr {
            offline,
            unauthorized,
            message,
            ..
        } => {
            if offline {
                if let Some(url) = app
                    .session
                    .active_account_session()
                    .map(|s| s.server_url.clone())
                {
                    app.view.account.mark_server_offline(&url, &message);
                }
                app.view.account.apply_password_change_err(
                    "Server is offline — changing your password requires an online connection."
                        .to_string(),
                );
            } else if unauthorized {
                app.session.record_session_expired(
                    "Session expired — enter your password to resume syncing. Changes remain saved locally."
                        .to_string(),
                );
                app.view.account.apply_password_change_err(
                    "Session expired — enter your password in the banner above to change your password."
                        .to_string(),
                );
            } else {
                app.view.account.apply_password_change_err(message);
            }
        }
        SyncWorkerEvent::EmailChanged {
            updated_session, ..
        } => {
            let next_email = updated_session.user.email.clone();
            app.session.update_active_session_tokens(updated_session);
            app.view.account.apply_email_changed(next_email.as_deref());
        }
        SyncWorkerEvent::EmailChangeErr {
            offline,
            unauthorized,
            message,
            ..
        } => {
            if offline {
                if let Some(url) = app
                    .session
                    .active_account_session()
                    .map(|s| s.server_url.clone())
                {
                    app.view.account.mark_server_offline(&url, &message);
                }
                app.view.account.apply_email_change_err(
                    "Server is offline — updating your email requires an online connection."
                        .to_string(),
                );
            } else if unauthorized {
                app.session.record_session_expired(
                    "Session expired — enter your password to resume syncing. Changes remain saved locally."
                        .to_string(),
                );
                app.view.account.apply_email_change_err(
                    "Session expired — enter your password in the banner above to update your email."
                        .to_string(),
                );
            } else {
                app.view.account.apply_email_change_err(message);
            }
        }
        SyncWorkerEvent::SyncOk { outcome, .. } => {
            app.sync_worker.pending_remote_change_pull = false;
            let matches_active = app
                .session
                .active_account_session()
                .is_some_and(|s| s.user.user_id == outcome.server_user.user_id);
            if matches_active {
                app.sync_worker.pending_outcome = Some(*outcome);
            }
        }
        SyncWorkerEvent::SyncDeferredByPeer { .. } => {
            app.session.clear_sync_in_flight_for_peer();
            app.sync_worker.last_attempt_ui_ms = ctx.input(|i| i.time * 1000.0);
            app.sync_worker.next_retry_delay_ms = 4_000.0;
        }
        SyncWorkerEvent::SyncErr {
            offline,
            unauthorized,
            message,
            attempted_push_bases,
            ..
        } => {
            if !attempted_push_bases.is_empty() {
                app.session.record_pending_push_bases(attempted_push_bases);
            }
            app.sync_worker.pending_remote_change_pull = false;
            app.sync_worker.pending_remote_watermark = None;
            app.view.account.clear_transient_auth_status();
            let active_url = app
                .session
                .active_account_session()
                .map(|s| s.server_url.clone())
                .unwrap_or_else(|| app.session.server_url().to_string());
            if offline {
                app.view.account.mark_server_offline(&active_url, &message);
                app.session.record_sync_failure(true, message);
                app.sync_worker.next_retry_delay_ms =
                    (app.sync_worker.next_retry_delay_ms * 1.5).clamp(2_000.0, 15_000.0);
            } else if unauthorized {
                app.session.record_session_expired(
                    "Session expired — enter your password to resume syncing. Changes remain saved locally."
                        .to_string(),
                );
                app.sync_worker.next_retry_delay_ms = 60_000.0;
            } else {
                app.session.record_sync_failure(false, message);
                app.sync_worker.next_retry_delay_ms =
                    if app.view.account.is_server_incompatible(&active_url) {
                        60_000.0
                    } else {
                        (app.sync_worker.next_retry_delay_ms * 2.0).clamp(5_000.0, 60_000.0)
                    };
            }
        }
        SyncWorkerEvent::RemoteChangesAvailable {
            server_cursor,
            prefs_version,
            session_state_version,
            ..
        } => handle_remote_changes_available(
            app,
            ctx,
            server_cursor,
            prefs_version,
            session_state_version,
        ),
        SyncWorkerEvent::WatchIdle { .. } => {
            app.sync_worker.watch_in_flight = false;
            ctx.request_repaint();
        }
        SyncWorkerEvent::WatchUnsupported { .. } => {
            app.sync_worker.watch_in_flight = false;
            app.sync_worker.watch_unsupported = true;
        }
        SyncWorkerEvent::WatchErr {
            offline,
            unauthorized,
            ..
        } => {
            app.sync_worker.watch_in_flight = false;
            let now_ui_ms = ctx.input(|i| i.time * 1000.0);
            if unauthorized {
                app.sync_worker.pending_remote_change_pull = true;
                app.sync_worker.watch_backoff_until_ui_ms = now_ui_ms + 2_000.0;
                ctx.request_repaint();
            } else {
                app.sync_worker.watch_backoff_until_ui_ms =
                    now_ui_ms + if offline { 5_000.0 } else { 3_000.0 };
            }
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
const CONVERT_OFFLINE_ERR_MSG: &str = "Connection lost while syncing. Your local account and notebooks remain safely saved on this device — retry when the server is back online.";

#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Copy)]
struct WorkerSink<'a> {
    evt_tx: &'a mpsc::Sender<SyncWorkerEvent>,
    repaint_ctx: &'a Arc<Mutex<Option<egui::Context>>>,
}

#[cfg(not(target_arch = "wasm32"))]
fn emit_worker_event(sink: WorkerSink<'_>, evt: SyncWorkerEvent) {
    let _ = sink.evt_tx.send(evt);
    if let Ok(guard) = sink.repaint_ctx.lock()
        && let Some(ref ctx) = *guard
    {
        ctx.request_repaint();
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn check_worker_server_compatibility(
    client: &SyncHttpClient,
    server_url: &str,
    sink: WorkerSink<'_>,
) -> Result<ServerInfoResponse, SyncError> {
    let norm = papercraft_sync_protocol::normalize_server_url(server_url)?;
    let info = client.health(&norm)?;
    emit_worker_event(
        sink,
        SyncWorkerEvent::ServerInfoObserved {
            server_url: norm,
            info: info.clone(),
        },
    );
    let compat = ServerCompatibilityStatus::evaluate(&info, env!("CARGO_PKG_VERSION"));
    if compat.is_blocked() {
        return Err(SyncError::IncompatibleServer(compat));
    }
    Ok(info)
}

#[cfg(not(target_arch = "wasm32"))]
fn convert_err_event(
    session_generation: u64,
    source_profile_id: String,
    err: &SyncError,
    is_auth: bool,
) -> SyncWorkerEvent {
    let offline = matches!(err, SyncError::Network(_));
    let message = if offline {
        CONVERT_OFFLINE_ERR_MSG.to_string()
    } else if is_auth {
        friendly_auth_error(err)
    } else {
        friendly_error(err)
    };
    SyncWorkerEvent::ConvertLocalErr {
        session_generation,
        source_profile_id,
        offline,
        message,
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn watch_worker_loop(
    cmd_rx: mpsc::Receiver<SyncWorkerCommand>,
    evt_tx: mpsc::Sender<SyncWorkerEvent>,
    repaint_ctx: Arc<Mutex<Option<egui::Context>>>,
    busy: Arc<AtomicBool>,
) {
    let client = SyncHttpClient::new_for_watch();
    while let Ok(mut cmd) = cmd_rx.recv() {
        while let Ok(newer) = cmd_rx.try_recv() {
            cmd = newer;
        }
        busy.store(true, Ordering::Relaxed);
        let maybe_event = execute_watch_command(&client, cmd);
        busy.store(false, Ordering::Relaxed);

        if let Some(evt) = maybe_event {
            if evt_tx.send(evt).is_err() {
                break;
            }
            if let Ok(guard) = repaint_ctx.lock()
                && let Some(ref ctx) = *guard
            {
                ctx.request_repaint();
            }
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn execute_watch_command(
    client: &SyncHttpClient,
    cmd: SyncWorkerCommand,
) -> Option<SyncWorkerEvent> {
    let SyncWorkerCommand::WatchChanges {
        session_generation,
        session,
        since_cursor,
        prefs_version,
        session_state_version,
        watch_session_state,
        timeout_ms,
    } = cmd
    else {
        return None;
    };
    match client.wait_changes(
        &session,
        since_cursor,
        prefs_version,
        session_state_version,
        watch_session_state,
        timeout_ms,
    ) {
        Ok(resp) => Some(if resp.changed {
            SyncWorkerEvent::RemoteChangesAvailable {
                session_generation,
                server_cursor: resp.server_cursor,
                prefs_version: resp.prefs_version,
                session_state_version: resp.session_state_version,
            }
        } else {
            SyncWorkerEvent::WatchIdle { session_generation }
        }),
        Err(SyncError::Server {
            status: 404 | 405, ..
        }) => Some(SyncWorkerEvent::WatchUnsupported { session_generation }),
        Err(SyncError::Unauthorized(_)) => Some(SyncWorkerEvent::WatchErr {
            session_generation,
            offline: false,
            unauthorized: true,
        }),
        Err(err) => Some(SyncWorkerEvent::WatchErr {
            session_generation,
            offline: matches!(err, SyncError::Network(_)),
            unauthorized: false,
        }),
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn worker_loop(
    cmd_rx: mpsc::Receiver<SyncWorkerCommand>,
    evt_tx: mpsc::Sender<SyncWorkerEvent>,
    repaint_ctx: Arc<Mutex<Option<egui::Context>>>,
    busy: Arc<AtomicBool>,
) {
    let client = SyncHttpClient::new();
    while let Ok(cmd) = cmd_rx.recv() {
        busy.store(true, Ordering::Relaxed);
        let maybe_event = execute_worker_command(&client, cmd, &evt_tx, &repaint_ctx);
        busy.store(false, Ordering::Relaxed);

        if let Some(evt) = maybe_event {
            if evt_tx.send(evt).is_err() {
                break;
            }
            if let Ok(guard) = repaint_ctx.lock()
                && let Some(ref ctx) = *guard
            {
                ctx.request_repaint();
            }
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn register_with_encryption_setup(
    client: &SyncHttpClient,
    server_url: &str,
    mut req: RegisterRequest,
    device_name: &str,
    encryption: EncryptionSetupMode,
) -> Result<
    (
        ActiveAccountSession,
        AccountKeyContext,
        Option<E2eeKeyBundle>,
    ),
    (SyncError, bool),
> {
    let pw_for_bundle = req.password.clone();
    match encryption {
        EncryptionSetupMode::ServerManaged => {
            req.encryption_mode = Some(AccountEncryptionMode::ServerManaged);
            let outcome = client
                .register_with_keys(server_url, &req, device_name)
                .map_err(|e| (e, true))?;
            let Some(dek) = outcome.managed_dek else {
                return Err((
                    SyncError::InvalidResponse(
                        "Server did not return a managed encryption key for Standard Encryption."
                            .to_string(),
                    ),
                    false,
                ));
            };
            let key_ctx = AccountKeyContext::new(&outcome.session.user.user_id, 1, Arc::new(dek));
            Ok((outcome.session, key_ctx, None))
        }
        EncryptionSetupMode::EndToEnd { dek, recovery_key } => {
            req.encryption_mode = Some(AccountEncryptionMode::EndToEnd);
            let mut auth = client
                .register(server_url, &req, device_name)
                .map_err(|e| (e, true))?;
            let bundle = create_key_bundle(
                &auth.user.user_id,
                1,
                &dek,
                &pw_for_bundle,
                &recovery_key,
                E2eeKdfParams::default(),
            )
            .map_err(|e| (SyncError::Crypto(e.to_string()), false))?;
            let upsert_req = papercraft_sync_protocol::UpsertE2eeBundleRequest {
                bundle: bundle.clone(),
            };
            let (bundle_resp, _) = client
                .upsert_e2ee_bundle_with_refresh(&mut auth, &upsert_req)
                .map_err(|e| (e, false))?;
            auth.user.e2ee_state = bundle_resp.e2ee_state;
            auth.user.encryption_mode = AccountEncryptionMode::EndToEnd;
            let key_ctx = AccountKeyContext::new(&auth.user.user_id, bundle.key_epoch, dek);
            Ok((auth, key_ctx, Some(bundle)))
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn exec_convert_local_account(
    client: &SyncHttpClient,
    sink: WorkerSink<'_>,
    cmd: SyncWorkerCommand,
) -> SyncWorkerEvent {
    let SyncWorkerCommand::ConvertLocalAccount {
        session_generation,
        server_url,
        source_profile_id,
        source_nickname,
        email,
        password,
        device_name,
        upload_batch,
        encryption,
    } = cmd
    else {
        return SyncWorkerEvent::ConvertLocalErr {
            session_generation: 0,
            source_profile_id: String::new(),
            offline: false,
            message: "Invalid conversion command.".to_string(),
        };
    };

    let req =
        match build_register_request(&email, None, password, Some(source_nickname), &device_name) {
            Ok(req) => req,
            Err(message) => {
                return SyncWorkerEvent::ConvertLocalErr {
                    session_generation,
                    source_profile_id,
                    offline: false,
                    message,
                };
            }
        };

    if let Err(err) = check_worker_server_compatibility(client, &server_url, sink) {
        return convert_err_event(session_generation, source_profile_id, &err, true);
    }

    let total_docs = upload_batch.local_docs.len();
    let total_steps = total_docs.max(1) + 2;
    emit_worker_event(
        sink,
        SyncWorkerEvent::ConvertLocalProgress {
            session_generation,
            source_profile_id: source_profile_id.clone(),
            stage: "Creating server account...".to_string(),
            completed: 0,
            total: total_steps,
        },
    );

    let (mut auth, key_ctx, bundle) =
        match register_with_encryption_setup(client, &server_url, req, &device_name, encryption) {
            Ok(parts) => parts,
            Err((err, is_auth)) => {
                return convert_err_event(session_generation, source_profile_id, &err, is_auth);
            }
        };

    emit_worker_event(
        sink,
        SyncWorkerEvent::ConvertLocalProgress {
            session_generation,
            source_profile_id: source_profile_id.clone(),
            stage: format!("Encrypting & uploading notebooks (0/{total_docs})..."),
            completed: 1,
            total: total_steps,
        },
    );

    let mut driver = SyncCycleDriver::new(&upload_batch);
    let mut uploaded_docs = 0usize;
    while let Some(push_req) = driver.next_push_request(&upload_batch) {
        let chunk_docs = push_req.changes.len();
        let (enc_req, enc_meta) = match encrypt_push_request(&key_ctx, push_req) {
            Ok(pair) => pair,
            Err(err) => {
                return SyncWorkerEvent::ConvertLocalErr {
                    session_generation,
                    source_profile_id,
                    offline: false,
                    message: format!("Could not encrypt notebook upload: {err}"),
                };
            }
        };
        let (resp, _) = match client.push_with_refresh(&mut auth, &enc_req) {
            Ok(res) => res,
            Err(err) => {
                return convert_err_event(session_generation, source_profile_id, &err, false);
            }
        };
        let dec_resp = match decrypt_push_response(&key_ctx, resp, &enc_meta) {
            Ok(d) => d,
            Err(err) => {
                return SyncWorkerEvent::ConvertLocalErr {
                    session_generation,
                    source_profile_id,
                    offline: false,
                    message: format!("Could not decrypt server acknowledgement: {err}"),
                };
            }
        };
        driver.record_push_chunk_response(dec_resp, &upload_batch);
        uploaded_docs = uploaded_docs.saturating_add(chunk_docs).min(total_docs);
        let done_step = if total_docs == 0 {
            2
        } else {
            1 + uploaded_docs
        };
        emit_worker_event(
            sink,
            SyncWorkerEvent::ConvertLocalProgress {
                session_generation,
                source_profile_id: source_profile_id.clone(),
                stage: format!(
                    "Encrypting & uploading notebooks ({uploaded_docs}/{total_docs})..."
                ),
                completed: done_step,
                total: total_steps,
            },
        );
    }

    emit_worker_event(
        sink,
        SyncWorkerEvent::ConvertLocalProgress {
            session_generation,
            source_profile_id: source_profile_id.clone(),
            stage: "Finalizing Offline-First cache...".to_string(),
            completed: total_steps.saturating_sub(1),
            total: total_steps,
        },
    );
    match client.pull_with_refresh(&mut auth, 0) {
        Ok((pull_resp, _)) => match decrypt_pull_response(&key_ctx, pull_resp) {
            Ok(dec_pull) => SyncWorkerEvent::ConvertLocalOk {
                session_generation,
                source_profile_id,
                auth,
                initial_pull: Box::new(dec_pull),
                unlocked_key_ctx: Some(key_ctx),
                key_bundle: bundle,
            },
            Err(err) => SyncWorkerEvent::ConvertLocalErr {
                session_generation,
                source_profile_id,
                offline: false,
                message: format!("Could not decrypt initial sync pull: {err}"),
            },
        },
        Err(err) => convert_err_event(session_generation, source_profile_id, &err, false),
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn pull_initial_auth_outcome(
    client: &SyncHttpClient,
    session_generation: u64,
    outcome: AuthSessionOutcome,
    submitted_password: Option<&str>,
    post_password_reset: bool,
) -> SyncWorkerEvent {
    let mut auth = outcome.session;
    let key_bundle = outcome.e2ee_key_bundle;
    let unlocked_key_ctx = if let Some(dek) = outcome.managed_dek {
        Some(AccountKeyContext::new(&auth.user.user_id, 1, Arc::new(dek)))
    } else if let (Some(bundle), Some(pw)) = (key_bundle.as_ref(), submitted_password) {
        unwrap_dek_with_password(&auth.user.user_id, bundle, pw)
            .ok()
            .map(|dek| AccountKeyContext::new(&auth.user.user_id, bundle.key_epoch, Arc::new(dek)))
    } else {
        None
    };

    match client.pull_with_refresh(&mut auth, 0) {
        Ok((pull_resp, _)) => {
            let final_pull = if let Some(ref kctx) = unlocked_key_ctx {
                match decrypt_pull_response(kctx, pull_resp) {
                    Ok(dec) => dec,
                    Err(err) => {
                        return SyncWorkerEvent::AuthErr {
                            session_generation,
                            offline: false,
                            message: format!("Could not decrypt account notebooks: {err}"),
                        };
                    }
                }
            } else {
                pull_resp
            };
            SyncWorkerEvent::AuthOk {
                session_generation,
                auth,
                initial_pull: Box::new(final_pull),
                unlocked_key_ctx,
                key_bundle,
                post_password_reset,
            }
        }
        Err(err) => SyncWorkerEvent::AuthErr {
            session_generation,
            offline: matches!(err, SyncError::Network(_)),
            message: friendly_error(&err),
        },
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn exec_worker_register(
    client: &SyncHttpClient,
    sink: WorkerSink<'_>,
    cmd: SyncWorkerCommand,
) -> SyncWorkerEvent {
    let SyncWorkerCommand::Register {
        session_generation,
        server_url,
        email,
        username,
        password,
        display_name,
        device_name,
        encryption,
    } = cmd
    else {
        return SyncWorkerEvent::AuthErr {
            session_generation: 0,
            offline: false,
            message: "Invalid registration command.".to_string(),
        };
    };
    let req = match build_register_request(
        &email,
        username.as_deref(),
        password,
        display_name,
        &device_name,
    ) {
        Ok(req) => req,
        Err(message) => {
            return SyncWorkerEvent::AuthErr {
                session_generation,
                offline: false,
                message,
            };
        }
    };
    if let Err(err) = check_worker_server_compatibility(client, &server_url, sink) {
        return SyncWorkerEvent::AuthErr {
            session_generation,
            offline: matches!(err, SyncError::Network(_)),
            message: friendly_auth_error(&err),
        };
    }
    match register_with_encryption_setup(client, &server_url, req, &device_name, encryption) {
        Ok((mut auth, key_ctx, bundle)) => match client.pull_with_refresh(&mut auth, 0) {
            Ok((pull_resp, _)) => match decrypt_pull_response(&key_ctx, pull_resp) {
                Ok(dec_pull) => SyncWorkerEvent::AuthOk {
                    session_generation,
                    auth,
                    initial_pull: Box::new(dec_pull),
                    unlocked_key_ctx: Some(key_ctx),
                    key_bundle: bundle,
                    post_password_reset: false,
                },
                Err(err) => SyncWorkerEvent::AuthErr {
                    session_generation,
                    offline: false,
                    message: format!("Could not decrypt initial account state: {err}"),
                },
            },
            Err(err) => SyncWorkerEvent::AuthErr {
                session_generation,
                offline: matches!(err, SyncError::Network(_)),
                message: friendly_error(&err),
            },
        },
        Err((err, is_auth)) => SyncWorkerEvent::AuthErr {
            session_generation,
            offline: matches!(err, SyncError::Network(_)),
            message: if is_auth {
                friendly_auth_error(&err)
            } else {
                friendly_error(&err)
            },
        },
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn exec_worker_login(
    client: &SyncHttpClient,
    sink: WorkerSink<'_>,
    cmd: SyncWorkerCommand,
) -> SyncWorkerEvent {
    let SyncWorkerCommand::Login {
        session_generation,
        server_url,
        identifier,
        password,
        device_name,
    } = cmd
    else {
        return SyncWorkerEvent::AuthErr {
            session_generation: 0,
            offline: false,
            message: "Invalid login command.".to_string(),
        };
    };
    let submitted_password = password.clone();
    let req = match build_login_request(&identifier, password, &device_name) {
        Ok(req) => req,
        Err(message) => {
            return SyncWorkerEvent::AuthErr {
                session_generation,
                offline: false,
                message,
            };
        }
    };
    if let Err(err) = check_worker_server_compatibility(client, &server_url, sink) {
        return SyncWorkerEvent::AuthErr {
            session_generation,
            offline: matches!(err, SyncError::Network(_)),
            message: friendly_auth_error(&err),
        };
    }
    match client.login_with_keys(&server_url, &req, &device_name) {
        Ok(outcome) => pull_initial_auth_outcome(
            client,
            session_generation,
            outcome,
            Some(&submitted_password),
            false,
        ),
        Err(SyncError::Server { code, message, .. })
            if code == ERR_CODE_PASSWORD_CHANGE_REQUIRED =>
        {
            SyncWorkerEvent::PasswordResetRequired {
                session_generation,
                identifier,
                prefill_code: Some(submitted_password.trim().to_string()),
                message,
            }
        }
        Err(SyncError::Server { code, message, .. })
            if code == ERR_CODE_PASSWORD_RESET_REQUIRED =>
        {
            SyncWorkerEvent::PasswordResetRequired {
                session_generation,
                identifier,
                prefill_code: None,
                message,
            }
        }
        Err(err) => SyncWorkerEvent::AuthErr {
            session_generation,
            offline: matches!(err, SyncError::Network(_)),
            message: friendly_auth_error(&err),
        },
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn exec_worker_complete_password_reset(
    client: &SyncHttpClient,
    sink: WorkerSink<'_>,
    cmd: SyncWorkerCommand,
) -> SyncWorkerEvent {
    let SyncWorkerCommand::CompletePasswordReset {
        session_generation,
        server_url,
        identifier,
        recovery_code,
        new_password,
        device_name,
    } = cmd
    else {
        return SyncWorkerEvent::AuthErr {
            session_generation: 0,
            offline: false,
            message: "Invalid password reset command.".to_string(),
        };
    };
    let req = match build_complete_password_reset_request(
        &identifier,
        &recovery_code,
        new_password,
        &device_name,
    ) {
        Ok(req) => req,
        Err(message) => {
            return SyncWorkerEvent::AuthErr {
                session_generation,
                offline: false,
                message,
            };
        }
    };
    if let Err(err) = check_worker_server_compatibility(client, &server_url, sink) {
        return SyncWorkerEvent::AuthErr {
            session_generation,
            offline: matches!(err, SyncError::Network(_)),
            message: friendly_auth_error(&err),
        };
    }
    match client.complete_password_reset_with_keys(&server_url, &req, &device_name) {
        Ok(outcome) => pull_initial_auth_outcome(client, session_generation, outcome, None, true),
        Err(err) => SyncWorkerEvent::AuthErr {
            session_generation,
            offline: matches!(err, SyncError::Network(_)),
            message: friendly_auth_error(&err),
        },
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn execute_worker_command(
    client: &SyncHttpClient,
    cmd: SyncWorkerCommand,
    evt_tx: &mpsc::Sender<SyncWorkerEvent>,
    repaint_ctx: &Arc<Mutex<Option<egui::Context>>>,
) -> Option<SyncWorkerEvent> {
    let sink = WorkerSink {
        evt_tx,
        repaint_ctx,
    };
    match cmd {
        SyncWorkerCommand::TestConnection { server_url } => {
            let norm = papercraft_sync_protocol::normalize_server_url(&server_url)
                .unwrap_or_else(|_| server_url.clone());
            match client.health(&norm) {
                Ok(info) => Some(SyncWorkerEvent::HealthOk {
                    server_url: norm,
                    info,
                }),
                Err(err) => Some(SyncWorkerEvent::HealthErr {
                    server_url: norm,
                    message: friendly_error(&err),
                }),
            }
        }
        SyncWorkerCommand::ReportLocalDiscovery { server_url, report } => {
            let norm =
                papercraft_sync_protocol::normalize_server_url(&server_url).unwrap_or(server_url);
            let _ = client.report_local_discovery(&norm, &report);
            None
        }
        cmd @ SyncWorkerCommand::Register { .. } => Some(exec_worker_register(client, sink, cmd)),
        cmd @ SyncWorkerCommand::Login { .. } => Some(exec_worker_login(client, sink, cmd)),
        cmd @ SyncWorkerCommand::CompletePasswordReset { .. } => {
            Some(exec_worker_complete_password_reset(client, sink, cmd))
        }
        cmd @ SyncWorkerCommand::ConvertLocalAccount { .. } => {
            Some(exec_convert_local_account(client, sink, cmd))
        }
        SyncWorkerCommand::UpdateProfile {
            session_generation,
            mut session,
            username,
            display_name,
        } => {
            let req =
                match build_update_profile_request(username.as_deref(), display_name.as_deref()) {
                    Ok(req) => req,
                    Err(message) => {
                        return Some(SyncWorkerEvent::ProfileUpdateErr {
                            session_generation,
                            offline: false,
                            unauthorized: false,
                            message,
                        });
                    }
                };
            match client.update_profile_with_refresh(&mut session, &req) {
                Ok((profile, _)) => {
                    session.user = profile;
                    Some(SyncWorkerEvent::ProfileUpdated {
                        session_generation,
                        updated_session: session,
                    })
                }
                Err(err) => Some(SyncWorkerEvent::ProfileUpdateErr {
                    session_generation,
                    offline: matches!(err, SyncError::Network(_)),
                    unauthorized: matches!(err, SyncError::Unauthorized(_)),
                    message: friendly_error(&err),
                }),
            }
        }
        SyncWorkerCommand::ChangePassword {
            session_generation,
            mut session,
            current_password,
            new_password,
            key_ctx,
            existing_bundle,
        } => {
            let new_pw_for_wrap = new_password.clone();
            let mut req = match build_change_password_request(current_password, new_password) {
                Ok(req) => req,
                Err(message) => {
                    return Some(SyncWorkerEvent::PasswordChangeErr {
                        session_generation,
                        offline: false,
                        unauthorized: false,
                        message,
                    });
                }
            };
            let rewrapped_bundle = if let (Some(kctx), Some(bundle)) = (key_ctx, existing_bundle) {
                match rewrap_bundle_with_new_password(
                    &session.user.user_id,
                    &bundle,
                    kctx.dek(),
                    &new_pw_for_wrap,
                ) {
                    Ok(b) => {
                        req.updated_key_bundle = Some(b.clone());
                        Some(b)
                    }
                    Err(err) => {
                        return Some(SyncWorkerEvent::PasswordChangeErr {
                            session_generation,
                            offline: false,
                            unauthorized: false,
                            message: format!("Could not re-wrap encryption key: {err}"),
                        });
                    }
                }
            } else {
                None
            };
            match client.change_password_with_refresh(&mut session, &req) {
                Ok((profile, _)) => {
                    session.user = profile;
                    Some(SyncWorkerEvent::PasswordChanged {
                        session_generation,
                        updated_session: session,
                        updated_bundle: rewrapped_bundle,
                    })
                }
                Err(err) => Some(SyncWorkerEvent::PasswordChangeErr {
                    session_generation,
                    offline: matches!(err, SyncError::Network(_)),
                    unauthorized: matches!(err, SyncError::Unauthorized(_)),
                    message: friendly_error(&err),
                }),
            }
        }
        SyncWorkerCommand::ChangeEmail {
            session_generation,
            mut session,
            new_email,
            current_password,
        } => {
            let req = match build_change_email_request(&new_email, current_password) {
                Ok(req) => req,
                Err(message) => {
                    return Some(SyncWorkerEvent::EmailChangeErr {
                        session_generation,
                        offline: false,
                        unauthorized: false,
                        message,
                    });
                }
            };
            match client.change_email_with_refresh(&mut session, &req) {
                Ok((profile, _)) => {
                    session.user = profile;
                    Some(SyncWorkerEvent::EmailChanged {
                        session_generation,
                        updated_session: session,
                    })
                }
                Err(err) => Some(SyncWorkerEvent::EmailChangeErr {
                    session_generation,
                    offline: matches!(err, SyncError::Network(_)),
                    unauthorized: matches!(err, SyncError::Unauthorized(_)),
                    message: friendly_error(&err),
                }),
            }
        }
        SyncWorkerCommand::SyncNow {
            session_generation,
            mut session,
            batch,
            key_ctx,
        } => {
            let info = match check_worker_server_compatibility(client, &session.server_url, sink) {
                Ok(info) => info,
                Err(err) => {
                    return Some(sync_err_event(session_generation, &err, HashMap::new()));
                }
            };
            match run_e2ee_sync_cycle_with_recovery_and_info(
                client,
                &mut session,
                &batch,
                &info,
                env!("CARGO_PKG_VERSION"),
                key_ctx.as_ref(),
            ) {
                Ok(outcome) => Some(SyncWorkerEvent::SyncOk {
                    session_generation,
                    outcome: Box::new(outcome),
                }),
                Err((err, attempted_push_bases)) => Some(sync_err_event(
                    session_generation,
                    &err,
                    attempted_push_bases,
                )),
            }
        }
        SyncWorkerCommand::FetchE2eeBundle {
            session_generation,
            mut session,
        } => match client.get_e2ee_bundle_with_refresh(&mut session) {
            Ok((mut resp, _)) => {
                let managed_dek = match resp.managed_dek_b64.take().map(zeroize::Zeroizing::new) {
                    Some(b64) => match decode_dek_b64(b64.as_str()) {
                        Ok(d) => Some(Arc::new(d)),
                        Err(err) => {
                            return Some(SyncWorkerEvent::E2eeBundleErr {
                                session_generation,
                                is_upgrade: false,
                                message: format!("Invalid server encryption key: {err}"),
                            });
                        }
                    },
                    None => None,
                };
                Some(SyncWorkerEvent::E2eeBundleFetched {
                    session_generation,
                    user_id: session.user.user_id,
                    e2ee_state: resp.e2ee_state,
                    encryption_mode: resp.encryption_mode,
                    bundle: resp.bundle,
                    managed_dek,
                })
            }
            Err(err) => Some(SyncWorkerEvent::E2eeBundleErr {
                session_generation,
                is_upgrade: false,
                message: friendly_error(&err),
            }),
        },
        SyncWorkerCommand::UpsertE2eeBundle {
            session_generation,
            mut session,
            bundle,
            dek,
            is_upgrade,
        } => {
            let req = papercraft_sync_protocol::UpsertE2eeBundleRequest {
                bundle: bundle.clone(),
            };
            match client.upsert_e2ee_bundle_with_refresh(&mut session, &req) {
                Ok((_, _)) => Some(SyncWorkerEvent::E2eeBundleUpserted {
                    session_generation,
                    bundle,
                    dek,
                    is_upgrade,
                }),
                Err(err) => Some(SyncWorkerEvent::E2eeBundleErr {
                    session_generation,
                    is_upgrade,
                    message: friendly_error(&err),
                }),
            }
        }
        SyncWorkerCommand::EnableManagedEncryption {
            session_generation,
            mut session,
        } => match client.enable_managed_encryption_with_refresh(&mut session) {
            Ok((mut resp, _)) => match resp.managed_dek_b64.take().map(zeroize::Zeroizing::new) {
                Some(b64) => match decode_dek_b64(b64.as_str()) {
                    Ok(dek) => Some(SyncWorkerEvent::ManagedEncryptionEnabled {
                        session_generation,
                        e2ee_state: resp.e2ee_state,
                        dek: Arc::new(dek),
                    }),
                    Err(err) => Some(SyncWorkerEvent::E2eeBundleErr {
                        session_generation,
                        is_upgrade: true,
                        message: format!("Invalid server encryption key: {err}"),
                    }),
                },
                None => Some(SyncWorkerEvent::E2eeBundleErr {
                    session_generation,
                    is_upgrade: true,
                    message: "Server did not return a managed encryption key.".to_string(),
                }),
            },
            Err(err) => Some(SyncWorkerEvent::E2eeBundleErr {
                session_generation,
                is_upgrade: true,
                message: friendly_error(&err),
            }),
        },
        SyncWorkerCommand::UpgradeStandardToE2ee {
            session_generation,
            mut session,
            current_password,
            bundle,
        } => {
            let req = UpgradeToEndToEndRequest {
                current_password,
                bundle: bundle.clone(),
            };
            match client.upgrade_to_e2ee_with_refresh(&mut session, &req) {
                Ok((resp, _)) => Some(SyncWorkerEvent::StandardUpgradedToE2ee {
                    session_generation,
                    bundle,
                    e2ee_state: resp.e2ee_state,
                }),
                Err(err) => Some(SyncWorkerEvent::E2eeBundleErr {
                    session_generation,
                    is_upgrade: true,
                    message: friendly_error(&err),
                }),
            }
        }
        SyncWorkerCommand::FinalizeE2eeUpgrade {
            session_generation,
            mut session,
            key_epoch,
        } => {
            let req = papercraft_sync_protocol::FinalizeE2eeUpgradeRequest { key_epoch };
            match client.finalize_e2ee_upgrade_with_refresh(&mut session, &req) {
                Ok((_, _)) => Some(SyncWorkerEvent::E2eeUpgradeFinalized { session_generation }),
                Err(err) => Some(SyncWorkerEvent::E2eeBundleErr {
                    session_generation,
                    is_upgrade: false,
                    message: friendly_error(&err),
                }),
            }
        }
        SyncWorkerCommand::WatchChanges { .. } => None,
        SyncWorkerCommand::Logout { session } => {
            let _ = client.logout(&session);
            None
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn sync_err_event(
    session_generation: u64,
    err: &SyncError,
    attempted_push_bases: HashMap<String, DocumentMergeBase>,
) -> SyncWorkerEvent {
    SyncWorkerEvent::SyncErr {
        session_generation,
        offline: matches!(err, SyncError::Network(_)),
        unauthorized: matches!(err, SyncError::Unauthorized(_)),
        message: friendly_error(err),
        attempted_push_bases,
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn friendly_auth_error(err: &SyncError) -> String {
    match err {
        SyncError::Unauthorized(msg) if !msg.trim().is_empty() => msg.clone(),
        _ => friendly_error(err),
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn friendly_error(err: &SyncError) -> String {
    match err {
        SyncError::Network(_) => {
            "Server is currently unreachable. Verify it is running and reachable over your LAN or VPN."
                .to_string()
        }
        SyncError::Unauthorized(_) => {
            "Session expired or unauthorized. Please sign in again.".to_string()
        }
        SyncError::Server { message, .. } => message.clone(),
        SyncError::Protocol(p) => p.to_string(),
        SyncError::IncompatibleServer(status) => status.to_string(),
        SyncError::Io(msg) | SyncError::InvalidResponse(msg) => msg.clone(),
        SyncError::Crypto(msg) => format!("Encryption error: {msg}"),
        SyncError::EncryptionLocked => {
            "Unlock this synced account with your password or recovery key to resume syncing."
                .to_string()
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn sync_error_clears_stale_syncing_status_banner() {
        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();
        app.view.account.status_message =
            Some("Signed in as @alyx. Syncing notebooks...".to_string());

        let session_gen = app.sync_worker.current_session_generation();
        apply_worker_event(
            &mut app,
            &ctx,
            SyncWorkerEvent::SyncErr {
                session_generation: session_gen,
                offline: false,
                unauthorized: false,
                message: "Server error".to_string(),
                attempted_push_bases: HashMap::new(),
            },
        );

        assert!(app.view.account.status_message.is_none());
        assert_eq!(
            app.session.sync_status_summary().last_error.as_deref(),
            Some("Server error")
        );
    }

    #[test]
    fn offline_sync_error_keeps_cloud_account_accessible_and_queues_changes() {
        let ctx = egui::Context::default();
        let auth = ActiveAccountSession {
            server_url: "http://127.0.0.1:8787".to_string(),
            user: papercraft_sync_protocol::UserProfile {
                user_id: "u-existing".to_string(),
                email: Some("alyx@example.com".to_string()),
                username: "alyx".to_string(),
                display_name: "Alyx".to_string(),
                created_at_ms: 1000,
                must_change_password: false,
                e2ee_state: Default::default(),
                encryption_mode: Default::default(),
            },
            access_token: "acc".to_string(),
            refresh_token: "ref".to_string(),
            access_expires_at_ms: 99_999,
            refresh_expires_at_ms: 99_999,
            device_name: "TestPC".to_string(),
            last_auth_ms: 1000,
            server_id: None,
        };

        let mut session = papercraft_engine::Session::open_web_cache(None);
        session
            .execute("profile.completeFirstAccess", &json_nick("Personal"))
            .unwrap();
        let mut app = PaperCraftApp::new(session, crate::PlatformHooks::default());
        app.view.active_modal = None;
        let empty_pull = SyncPullResponse {
            server_cursor: 0,
            user: auth.user.clone(),
            notebooks: Vec::new(),
            folders: Vec::new(),
            studio_prefs: None,
            session_state: None,
            e2ee_state: Default::default(),
            encryption_mode: Default::default(),
            e2ee_key_bundle: None,
        };
        app.session.enter_online_server_session(auth, empty_pull);

        // Going offline must NEVER log out or block the user's cached cloud notebooks.
        let session_gen = app.sync_worker.current_session_generation();
        apply_worker_event(
            &mut app,
            &ctx,
            SyncWorkerEvent::SyncErr {
                session_generation: session_gen,
                offline: true,
                unauthorized: false,
                message: "Connection refused".to_string(),
                attempted_push_bases: HashMap::new(),
            },
        );
        assert!(app.session.is_signed_in());
        assert!(app.session.is_viewing_cloud());
        assert_eq!(
            app.session.sync_status_summary().connection,
            papercraft_sync::SyncConnectionState::Offline
        );
        assert_eq!(app.view.active_modal, None);

        // Editing offline queues changes locally to push automatically upon reconnect.
        app.session
            .execute(
                "notebook.create",
                &serde_json::json!({ "title": "Plane Notes" }),
            )
            .unwrap();
        assert!(app.session.cloud_pending_changes_count() >= 1);
    }

    #[test]
    fn convert_local_ok_preserves_local_cache_and_enters_cloud_session() {
        let ctx = egui::Context::default();
        let mut session = papercraft_engine::Session::open_web_cache(None);
        session
            .execute("profile.completeFirstAccess", &json_nick("LocalUser"))
            .unwrap();
        session
            .execute(
                "notebook.create",
                &serde_json::json!({ "title": "Physics Notes" }),
            )
            .unwrap();
        let local_id = session
            .active_local_profile()
            .unwrap()
            .local_profile_id
            .clone();
        let mut app = PaperCraftApp::new(session, crate::PlatformHooks::default());
        app.view.active_modal = Some(crate::modal::ActiveModal::ConvertLocalAccount);
        let auth = ActiveAccountSession {
            server_url: "http://127.0.0.1:8787".to_string(),
            user: papercraft_sync_protocol::UserProfile {
                user_id: "u-conv".to_string(),
                email: Some("conv@example.com".to_string()),
                username: "localuser".to_string(),
                display_name: "LocalUser".to_string(),
                created_at_ms: 1000,
                must_change_password: false,
                e2ee_state: Default::default(),
                encryption_mode: Default::default(),
            },
            access_token: "acc".to_string(),
            refresh_token: "ref".to_string(),
            access_expires_at_ms: 99_999,
            refresh_expires_at_ms: 99_999,
            device_name: "TestPC".to_string(),
            last_auth_ms: 1000,
            server_id: None,
        };
        let pull = SyncPullResponse {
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

        let session_gen = app.sync_worker.current_session_generation();
        apply_worker_event(
            &mut app,
            &ctx,
            SyncWorkerEvent::ConvertLocalOk {
                session_generation: session_gen,
                source_profile_id: local_id,
                auth,
                initial_pull: Box::new(pull),
                unlocked_key_ctx: None,
                key_bundle: None,
            },
        );

        assert!(app.session.is_signed_in());
        assert!(app.session.is_viewing_cloud());
        assert!(!app.session.has_saved_local_accounts());
        assert!(
            app.session
                .notebooks
                .iter()
                .any(|d| d.title == "Physics Notes"),
            "converted local notebooks must stay cached locally for Offline-First access"
        );
        assert_eq!(app.view.active_modal, None);
    }

    #[test]
    fn local_discovery_skips_active_stroke_and_throttles_per_frame_polling() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let ctx = egui::Context::default();
        let dispatch_count = Arc::new(AtomicUsize::new(0));
        let dispatch_clone = Arc::clone(&dispatch_count);

        let mut session = papercraft_engine::Session::open_web_cache(None);
        session
            .execute("profile.completeFirstAccess", &json_nick("Tester"))
            .unwrap();
        let hooks = crate::PlatformHooks {
            web_sync_dispatch: Some(Box::new(move |cmd, _tx, _ctx| {
                if matches!(cmd, SyncWorkerCommand::ReportLocalDiscovery { .. }) {
                    dispatch_clone.fetch_add(1, Ordering::Relaxed);
                }
            })),
            ..crate::PlatformHooks::default()
        };
        let mut app = PaperCraftApp::new(session, hooks);

        // Active drawing must completely defer discovery checks.
        app.session
            .begin_live_stroke(papercraft_doc::StrokeSample::from_xy_pressure(
                10.0, 20.0, 0.5,
            ));
        poll_and_tick(&mut app, &ctx, 100.0);
        assert_eq!(dispatch_count.load(Ordering::Relaxed), 0);
        assert_eq!(app.sync_worker.last_discovery_check_ui_ms, None);

        // First idle frame sends initial report.
        app.session.cancel_live_stroke();
        poll_and_tick(&mut app, &ctx, 100.0);
        assert_eq!(dispatch_count.load(Ordering::Relaxed), 1);
        assert_eq!(app.sync_worker.last_discovery_check_ui_ms, Some(100.0));

        // High-frequency idle frames within 2s must not re-poll discovery even on revision bump.
        app.session
            .execute("notebook.create", &serde_json::json!({ "title": "Second" }))
            .unwrap();
        for t in [116.0, 250.0, 1000.0, 1900.0] {
            poll_and_tick(&mut app, &ctx, t);
        }
        assert_eq!(app.sync_worker.last_discovery_check_ui_ms, Some(100.0));
        assert_eq!(dispatch_count.load(Ordering::Relaxed), 1);

        // After 2s debounce with changed state, discovery refreshes cleanly and dispatches updated count.
        poll_and_tick(&mut app, &ctx, 2200.0);
        assert_eq!(app.sync_worker.last_discovery_check_ui_ms, Some(2200.0));
        assert_eq!(dispatch_count.load(Ordering::Relaxed), 2);
    }

    #[test]
    fn adaptive_sync_debounce_scales_with_dirty_payload_size() {
        assert_eq!(adaptive_sync_debounce_ms(0), 450.0);
        assert_eq!(adaptive_sync_debounce_ms(1024), 450.0);
        #[cfg(not(target_arch = "wasm32"))]
        {
            assert_eq!(adaptive_sync_debounce_ms(4 * 1024 * 1024), 1_200.0);
            assert_eq!(adaptive_sync_debounce_ms(12 * 1024 * 1024), 1_200.0);
            assert_eq!(adaptive_sync_debounce_ms(32 * 1024 * 1024), 2_500.0);
            assert_eq!(adaptive_sync_debounce_ms(128 * 1024 * 1024), 2_500.0);
        }
        #[cfg(target_arch = "wasm32")]
        {
            assert_eq!(adaptive_sync_debounce_ms(4 * 1024 * 1024), 2_000.0);
            assert_eq!(adaptive_sync_debounce_ms(12 * 1024 * 1024), 2_000.0);
            assert_eq!(adaptive_sync_debounce_ms(32 * 1024 * 1024), 4_000.0);
            assert_eq!(adaptive_sync_debounce_ms(128 * 1024 * 1024), 4_000.0);
        }
        assert_eq!(adaptive_sync_max_wait_ms(1024), 2_000.0);
        assert_eq!(adaptive_sync_max_wait_ms(64 * 1024 * 1024), 5_000.0);
    }

    #[test]
    fn convert_progress_offline_interrupt_preserves_local_and_health_ok_triggers_reconnect_sync() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let ctx = egui::Context::default();
        let mut session = papercraft_engine::Session::open_web_cache(None);
        session
            .execute("profile.completeFirstAccess", &json_nick("LocalSafe"))
            .unwrap();
        session
            .execute(
                "notebook.create",
                &serde_json::json!({ "title": "Important Sketch" }),
            )
            .unwrap();
        let local_id = session
            .active_local_profile()
            .unwrap()
            .local_profile_id
            .clone();

        let sync_dispatches = Arc::new(AtomicUsize::new(0));
        let sync_clone = Arc::clone(&sync_dispatches);
        let hooks = crate::PlatformHooks {
            web_sync_dispatch: Some(Box::new(move |cmd, _tx, _ctx| {
                if matches!(cmd, SyncWorkerCommand::SyncNow { .. }) {
                    sync_clone.fetch_add(1, Ordering::Relaxed);
                }
            })),
            ..crate::PlatformHooks::default()
        };
        let mut app = PaperCraftApp::new(session, hooks);
        app.view.active_modal = Some(crate::modal::ActiveModal::ConvertLocalAccount);
        app.view.account.convert_source_profile_id = local_id.clone();
        app.view.account.convert_busy = true;

        // Progress updates reflect stage and counts accurately.
        let session_gen = app.sync_worker.current_session_generation();
        apply_worker_event(
            &mut app,
            &ctx,
            SyncWorkerEvent::ConvertLocalProgress {
                session_generation: session_gen,
                source_profile_id: local_id.clone(),
                stage: "Uploading notebooks (1/2)...".to_string(),
                completed: 2,
                total: 4,
            },
        );
        assert_eq!(
            app.view.account.convert_progress_stage,
            "Uploading notebooks (1/2)..."
        );
        assert_eq!(app.view.account.convert_progress_completed, 2);
        assert_eq!(app.view.account.convert_progress_total, 4);

        // Mid-sync network drop keeps the modal open, marks server offline, and keeps all local notebooks intact.
        apply_worker_event(
            &mut app,
            &ctx,
            SyncWorkerEvent::ConvertLocalErr {
                session_generation: session_gen,
                source_profile_id: local_id,
                offline: true,
                message: "Connection lost while syncing. Your local account and notebooks remain safely saved on this device — retry when the server is back online.".to_string(),
            },
        );
        assert!(!app.view.account.convert_busy);
        assert!(!app.session.is_viewing_cloud());
        assert!(
            app.session
                .notebooks
                .iter()
                .any(|d| d.title == "Important Sketch")
        );
        assert!(matches!(
            app.view.account.probe_for("http://127.0.0.1:8787"),
            crate::account_modal::ServerProbeState::Failed { .. }
        ));

        // Now simulate viewing an offline cloud session whose connection probe recovers via HealthOk.
        let auth = ActiveAccountSession {
            server_url: "http://127.0.0.1:8787".to_string(),
            user: papercraft_sync_protocol::UserProfile {
                user_id: "u-rec".to_string(),
                email: Some("rec@example.com".to_string()),
                username: "rec".to_string(),
                display_name: "Rec".to_string(),
                created_at_ms: 1000,
                must_change_password: false,
                e2ee_state: Default::default(),
                encryption_mode: Default::default(),
            },
            access_token: "acc".to_string(),
            refresh_token: "ref".to_string(),
            access_expires_at_ms: 99_999,
            refresh_expires_at_ms: 99_999,
            device_name: "PC".to_string(),
            last_auth_ms: 1000,
            server_id: None,
        };
        let pull = SyncPullResponse {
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
            .record_sync_failure(true, "Connection refused".to_string());
        app.sync_worker.next_retry_delay_ms = 20_000.0;
        let before = sync_dispatches.load(Ordering::Relaxed);

        apply_worker_event(
            &mut app,
            &ctx,
            SyncWorkerEvent::HealthOk {
                server_url: "http://127.0.0.1:8787".to_string(),
                info: papercraft_sync_protocol::ServerInfoResponse {
                    status: "ok".to_string(),
                    service: "papercraft-server".to_string(),
                    version: env!("CARGO_PKG_VERSION").to_string(),
                    protocol_version: papercraft_sync_protocol::PROTOCOL_VERSION,
                    registration_open: true,
                    storage_engine: "redb".to_string(),
                    max_notebook_bytes: 1_048_576,
                    local_discovery: papercraft_sync_protocol::LocalDiscoverySummary::default(),
                    server_id: None,
                },
            },
        );
        assert_eq!(sync_dispatches.load(Ordering::Relaxed), before + 1);
        assert_eq!(
            app.sync_worker.next_retry_delay_ms,
            AUTO_SYNC_INITIAL_RETRY_MS
        );
    }

    #[test]
    fn expired_session_pauses_polling_and_reauth_immediately_uploads_queued_edits() {
        use papercraft_sync_protocol::{
            RemoteNotebookRecord, canonical_document_body_hash, canonical_document_hash,
            canonical_document_meta_hash,
        };
        use std::sync::atomic::{AtomicUsize, Ordering};

        let ctx = egui::Context::default();
        let mut session = papercraft_engine::Session::open_web_cache(None);
        session
            .execute("profile.completeFirstAccess", &json_nick("ReauthUser"))
            .unwrap();

        let sync_dispatches = Arc::new(AtomicUsize::new(0));
        let sync_clone = Arc::clone(&sync_dispatches);
        let hooks = crate::PlatformHooks {
            web_sync_dispatch: Some(Box::new(move |cmd, _tx, _ctx| {
                if matches!(cmd, SyncWorkerCommand::SyncNow { .. }) {
                    sync_clone.fetch_add(1, Ordering::Relaxed);
                }
            })),
            ..crate::PlatformHooks::default()
        };
        let mut app = PaperCraftApp::new(session, hooks);
        let auth = ActiveAccountSession {
            server_url: "http://127.0.0.1:8787".to_string(),
            user: papercraft_sync_protocol::UserProfile {
                user_id: "u-exp-ui".to_string(),
                email: Some("reauth@example.com".to_string()),
                username: "reauthuser".to_string(),
                display_name: "Reauth".to_string(),
                created_at_ms: 1000,
                must_change_password: false,
                e2ee_state: Default::default(),
                encryption_mode: Default::default(),
            },
            access_token: "old_tok".to_string(),
            refresh_token: "old_ref".to_string(),
            access_expires_at_ms: 99_999,
            refresh_expires_at_ms: 99_999,
            device_name: "PC".to_string(),
            last_auth_ms: 1000,
            server_id: None,
        };
        let synced_doc = papercraft_doc::Document {
            id: "nb-reauth".to_string(),
            title: "Original Title".to_string(),
            ..Default::default()
        };
        let record = RemoteNotebookRecord {
            notebook_id: "nb-reauth".to_string(),
            version: 1,
            cursor: 1,
            deleted: false,
            updated_at_ms: 1000,
            deleted_at_ms: None,
            title: "Original Title".to_string(),
            content_hash: canonical_document_hash(&synced_doc),
            body_hash: canonical_document_body_hash(&synced_doc),
            meta_hash: canonical_document_meta_hash(&synced_doc),
            meta_updated_at_ms: 1000,
            document: Some(synced_doc),
            encrypted_blob_b64: None,
            ciphertext_sha256: None,
        };
        let pull = SyncPullResponse {
            server_cursor: 1,
            user: auth.user.clone(),
            notebooks: vec![record.clone()],
            folders: Vec::new(),
            studio_prefs: None,
            session_state: None,
            e2ee_state: Default::default(),
            encryption_mode: Default::default(),
            e2ee_key_bundle: None,
        };
        app.session.enter_online_server_session(auth.clone(), pull);

        // Token expires online: keep viewing cloud, do NOT log out, mark expired, pause polling.
        let session_gen = app.sync_worker.current_session_generation();
        apply_worker_event(
            &mut app,
            &ctx,
            SyncWorkerEvent::SyncErr {
                session_generation: session_gen,
                offline: false,
                unauthorized: true,
                message: "expired".to_string(),
                attempted_push_bases: HashMap::new(),
            },
        );
        assert!(app.session.is_signed_in());
        assert!(app.session.is_viewing_cloud());
        assert!(app.session.is_session_expired());

        app.session
            .execute(
                "notebook.rename",
                &serde_json::json!({ "title": "Queued While Expired" }),
            )
            .unwrap();
        assert_eq!(app.session.cloud_pending_changes_count(), 1);

        let before = sync_dispatches.load(Ordering::Relaxed);
        poll_and_tick(&mut app, &ctx, 200_000.0);
        assert_eq!(
            sync_dispatches.load(Ordering::Relaxed),
            before,
            "background polling must pause while waiting for password re-entry"
        );

        // Re-authentication succeeds: clears expired flag and immediately dispatches SyncNow for queued edits!
        let mut renewed_auth = auth;
        renewed_auth.access_token = "new_tok".to_string();
        let renewed_pull = SyncPullResponse {
            server_cursor: 1,
            user: renewed_auth.user.clone(),
            notebooks: vec![record],
            folders: Vec::new(),
            studio_prefs: None,
            session_state: None,
            e2ee_state: Default::default(),
            encryption_mode: Default::default(),
            e2ee_key_bundle: None,
        };
        apply_worker_event(
            &mut app,
            &ctx,
            SyncWorkerEvent::AuthOk {
                session_generation: session_gen,
                auth: renewed_auth,
                initial_pull: Box::new(renewed_pull),
                unlocked_key_ctx: None,
                key_bundle: None,
                post_password_reset: false,
            },
        );
        assert!(!app.session.is_session_expired());
        assert_eq!(app.session.notebooks.len(), 1);
        assert_eq!(app.session.notebooks[0].title, "Queued While Expired");
        assert_eq!(
            sync_dispatches.load(Ordering::Relaxed),
            before + 1,
            "re-authenticating with queued offline changes must immediately trigger sync"
        );
    }

    fn json_nick(nick: &str) -> serde_json::Value {
        serde_json::json!({ "nickname": nick })
    }

    #[test]
    fn build_login_request_requires_email_and_rejects_username_only() {
        let err =
            build_login_request("alex_nick", "SecretPass1!".to_string(), "TestPC").unwrap_err();
        assert!(err.to_ascii_lowercase().contains("email"), "{err}");

        let req = build_login_request("  Alex@Example.COM ", "SecretPass1!".to_string(), "TestPC")
            .expect("normalized email login request");
        assert_eq!(req.email.as_deref(), Some("alex@example.com"));
        assert!(req.username.is_empty());
    }

    #[test]
    fn build_complete_password_reset_request_requires_email() {
        let err = build_complete_password_reset_request(
            "alex_nick",
            "REC-123",
            "NewSecretPass1!".to_string(),
            "TestPC",
        )
        .unwrap_err();
        assert!(err.to_ascii_lowercase().contains("email"), "{err}");

        let req = build_complete_password_reset_request(
            "Alyx@Example.COM",
            "REC-123",
            "NewSecretPass1!".to_string(),
            "TestPC",
        )
        .expect("valid email reset request");
        assert_eq!(req.email.as_deref(), Some("alyx@example.com"));
        assert!(req.username.is_empty());
    }

    #[test]
    fn sign_out_opens_account_selector_when_remembered_server_account_exists_and_first_access_when_none()
     {
        let ctx = egui::Context::default();
        let session = papercraft_engine::Session::open_web_cache(None);
        let mut app = PaperCraftApp::new(session, crate::PlatformHooks::default());
        assert!(app.session.needs_initial_nickname());
        assert!(!app.session.has_any_saved_accounts());

        let auth = ActiveAccountSession {
            server_url: "http://127.0.0.1:8787".to_string(),
            user: papercraft_sync_protocol::UserProfile {
                user_id: "u-only-srv".to_string(),
                email: Some("only@example.com".to_string()),
                username: "onlyuser".to_string(),
                display_name: "Only User".to_string(),
                created_at_ms: 1000,
                must_change_password: false,
                e2ee_state: Default::default(),
                encryption_mode: Default::default(),
            },
            access_token: "acc".to_string(),
            refresh_token: "ref".to_string(),
            access_expires_at_ms: 99_999,
            refresh_expires_at_ms: 99_999,
            device_name: "TestPC".to_string(),
            last_auth_ms: 1000,
            server_id: None,
        };
        let empty_pull = SyncPullResponse {
            server_cursor: 0,
            user: auth.user.clone(),
            notebooks: Vec::new(),
            folders: Vec::new(),
            studio_prefs: None,
            session_state: None,
            e2ee_state: Default::default(),
            encryption_mode: Default::default(),
            e2ee_key_bundle: None,
        };
        app.session.enter_online_server_session(auth, empty_pull);

        // Zero local profiles, 1 remembered server account -> Sign Out opens Choose an Account selector.
        complete_sign_out(&mut app, &ctx);
        assert!(app.session.needs_initial_nickname());
        assert!(app.session.has_any_saved_accounts());
        assert_eq!(
            app.view.active_modal,
            Some(crate::modal::ActiveModal::SelectLocalAccount)
        );

        // Forgetting that last server account drops saved accounts to 0 -> opens FirstAccessNickname.
        complete_forget_server_account(
            &mut app,
            &ctx,
            "http://127.0.0.1:8787",
            "u-only-srv",
            "Only User",
        )
        .expect("forget remembered server account");
        assert!(!app.session.has_any_saved_accounts());
        assert_eq!(
            app.view.active_modal,
            Some(crate::modal::ActiveModal::FirstAccessNickname)
        );
    }

    fn make_test_auth(
        user_id: &str,
        email: &str,
        username: &str,
        display_name: &str,
    ) -> ActiveAccountSession {
        ActiveAccountSession {
            server_url: "http://127.0.0.1:8787".to_string(),
            user: papercraft_sync_protocol::UserProfile {
                user_id: user_id.to_string(),
                email: Some(email.to_string()),
                username: username.to_string(),
                display_name: display_name.to_string(),
                created_at_ms: 1000,
                must_change_password: false,
                e2ee_state: Default::default(),
                encryption_mode: Default::default(),
            },
            access_token: format!("acc-{user_id}"),
            refresh_token: format!("ref-{user_id}"),
            access_expires_at_ms: 99_999,
            refresh_expires_at_ms: 99_999,
            device_name: "TestPC".to_string(),
            last_auth_ms: 1000,
            server_id: None,
        }
    }

    fn make_remote_notebook(
        notebook_id: &str,
        title: &str,
    ) -> papercraft_sync_protocol::RemoteNotebookRecord {
        let doc = papercraft_doc::Document {
            id: notebook_id.to_string(),
            title: title.to_string(),
            ..Default::default()
        };
        papercraft_sync_protocol::RemoteNotebookRecord {
            notebook_id: notebook_id.to_string(),
            version: 1,
            cursor: 1,
            deleted: false,
            updated_at_ms: 1000,
            deleted_at_ms: None,
            title: title.to_string(),
            content_hash: papercraft_sync_protocol::canonical_document_hash(&doc),
            body_hash: papercraft_sync_protocol::canonical_document_body_hash(&doc),
            meta_hash: papercraft_sync_protocol::canonical_document_meta_hash(&doc),
            meta_updated_at_ms: 1000,
            document: Some(doc),
            encrypted_blob_b64: None,
            ciphertext_sha256: None,
        }
    }

    #[test]
    fn logout_then_second_server_account_login_isolates_notebooks_and_preserves_first_cache() {
        let ctx = egui::Context::default();
        let session = papercraft_engine::Session::open_web_cache(None);
        let mut app = PaperCraftApp::new(session, crate::PlatformHooks::default());

        let auth_a = make_test_auth("u-a", "alice@example.com", "alice", "Alice");
        let pull_a = SyncPullResponse {
            server_cursor: 1,
            user: auth_a.user.clone(),
            notebooks: vec![make_remote_notebook("nb-alice", "Alice Notebook")],
            folders: Vec::new(),
            studio_prefs: None,
            session_state: None,
            e2ee_state: Default::default(),
            encryption_mode: Default::default(),
            e2ee_key_bundle: None,
        };
        complete_authenticated_switch(&mut app, &ctx, auth_a, pull_a);
        assert!(app.session.notebooks.iter().any(|d| d.id == "nb-alice"));

        complete_sign_out(&mut app, &ctx);
        assert!(!app.session.is_signed_in());
        assert_eq!(
            app.view.active_modal,
            Some(crate::modal::ActiveModal::SelectLocalAccount)
        );
        assert!(
            !app.session.notebooks.iter().any(|d| d.id == "nb-alice"),
            "signing out must clear Account A's active notebook list from memory"
        );
        assert!(
            app.session
                .remembered_server_accounts()
                .iter()
                .any(|a| a.user_id == "u-a"),
            "Account A must stay remembered for quick offline/online re-entry"
        );

        let session_gen = app.sync_worker.current_session_generation();
        let auth_b = make_test_auth("u-b", "bob@example.com", "bob", "Bob");
        let pull_b = SyncPullResponse {
            server_cursor: 2,
            user: auth_b.user.clone(),
            notebooks: vec![make_remote_notebook("nb-bob", "Bob Notebook")],
            folders: Vec::new(),
            studio_prefs: None,
            session_state: None,
            e2ee_state: Default::default(),
            encryption_mode: Default::default(),
            e2ee_key_bundle: None,
        };
        apply_worker_event(
            &mut app,
            &ctx,
            SyncWorkerEvent::AuthOk {
                session_generation: session_gen,
                auth: auth_b,
                initial_pull: Box::new(pull_b),
                unlocked_key_ctx: None,
                key_bundle: None,
                post_password_reset: false,
            },
        );

        assert!(app.session.is_signed_in());
        assert_eq!(
            app.session
                .active_account_session()
                .map(|s| s.user.user_id.as_str()),
            Some("u-b")
        );
        assert_eq!(app.session.notebooks.len(), 1);
        assert_eq!(app.session.notebooks[0].id, "nb-bob");
        assert_eq!(
            app.session
                .server_account_notebook_count("http://127.0.0.1:8787", "u-a"),
            1,
            "Account A's offline notebook cache must remain preserved"
        );
    }

    #[test]
    fn stale_session_generation_events_are_dropped_after_account_switch() {
        let ctx = egui::Context::default();
        let session = papercraft_engine::Session::open_web_cache(None);
        let mut app = PaperCraftApp::new(session, crate::PlatformHooks::default());

        let auth_a = make_test_auth("u-a", "alice@example.com", "alice", "Alice");
        let pull_a = SyncPullResponse {
            server_cursor: 1,
            user: auth_a.user.clone(),
            notebooks: vec![make_remote_notebook("nb-alice", "Alice Notebook")],
            folders: Vec::new(),
            studio_prefs: None,
            session_state: None,
            e2ee_state: Default::default(),
            encryption_mode: Default::default(),
            e2ee_key_bundle: None,
        };
        complete_authenticated_switch(&mut app, &ctx, auth_a, pull_a);
        let stale_gen = app.sync_worker.current_session_generation();

        // Switch directly into a fresh local account -> generation bumps.
        create_local_account_and_switch(&mut app, &ctx, "OfflineUser").unwrap();
        assert!(!app.session.is_signed_in());
        assert!(app.sync_worker.current_session_generation() > stale_gen);

        // Delayed error or SyncOk from Account A must be silently ignored.
        apply_worker_event(
            &mut app,
            &ctx,
            SyncWorkerEvent::SyncErr {
                session_generation: stale_gen,
                offline: false,
                unauthorized: true,
                message: "stale expired".to_string(),
                attempted_push_bases: HashMap::new(),
            },
        );
        assert!(!app.session.is_session_expired());
        assert!(app.session.sync_status_summary().last_error.is_none());

        let auth_b = make_test_auth("u-b", "bob@example.com", "bob", "Bob");
        let pull_b = SyncPullResponse {
            server_cursor: 2,
            user: auth_b.user.clone(),
            notebooks: vec![make_remote_notebook("nb-bob", "Bob Notebook")],
            folders: Vec::new(),
            studio_prefs: None,
            session_state: None,
            e2ee_state: Default::default(),
            encryption_mode: Default::default(),
            e2ee_key_bundle: None,
        };
        apply_worker_event(
            &mut app,
            &ctx,
            SyncWorkerEvent::AuthOk {
                session_generation: stale_gen,
                auth: auth_b,
                initial_pull: Box::new(pull_b),
                unlocked_key_ctx: None,
                key_bundle: None,
                post_password_reset: false,
            },
        );
        assert!(
            !app.session.is_signed_in(),
            "stale AuthOk from previous generation must not hijack the new workspace"
        );
    }

    #[test]
    fn direct_cloud_to_cloud_switch_preserves_first_account_shortcut_and_pending_edits() {
        let ctx = egui::Context::default();
        let session = papercraft_engine::Session::open_web_cache(None);
        let mut app = PaperCraftApp::new(session, crate::PlatformHooks::default());

        let auth_a = make_test_auth("u-a", "alice@example.com", "alice", "Alice");
        let pull_a = SyncPullResponse {
            server_cursor: 1,
            user: auth_a.user.clone(),
            notebooks: vec![make_remote_notebook("nb-alice", "Alice Notebook")],
            folders: Vec::new(),
            studio_prefs: None,
            session_state: None,
            e2ee_state: Default::default(),
            encryption_mode: Default::default(),
            e2ee_key_bundle: None,
        };
        complete_authenticated_switch(&mut app, &ctx, auth_a.clone(), pull_a.clone());

        // Make an unsynced local edit while signed in as Account A.
        app.session
            .execute(
                "notebook.create",
                &serde_json::json!({ "title": "Alice Offline Draft" }),
            )
            .unwrap();
        assert!(app.session.cloud_pending_changes_count() >= 1);

        // Directly switch to Account B without signing out first.
        let auth_b = make_test_auth("u-b", "bob@example.com", "bob", "Bob");
        let pull_b = SyncPullResponse {
            server_cursor: 3,
            user: auth_b.user.clone(),
            notebooks: vec![make_remote_notebook("nb-bob", "Bob Notebook")],
            folders: Vec::new(),
            studio_prefs: None,
            session_state: None,
            e2ee_state: Default::default(),
            encryption_mode: Default::default(),
            e2ee_key_bundle: None,
        };
        complete_authenticated_switch(&mut app, &ctx, auth_b, pull_b);

        assert_eq!(
            app.session
                .active_account_session()
                .map(|s| s.user.user_id.as_str()),
            Some("u-b")
        );
        assert!(
            app.session
                .notebooks
                .iter()
                .all(|d| d.title == "Bob Notebook")
        );
        assert_eq!(
            app.session
                .server_account_notebook_count("http://127.0.0.1:8787", "u-a"),
            2,
            "Account A's unsynced draft and synced notebook must both stay isolated in Account A's cache"
        );
        assert_eq!(
            app.session
                .server_account_pending_changes_count("http://127.0.0.1:8787", "u-a"),
            1,
            "Account A's cached pending-change count must remain 1"
        );
    }

    #[test]
    fn sync_deferred_by_peer_and_lifecycle_triggers_behave_cleanly() {
        let ctx = egui::Context::default();
        let session = papercraft_engine::Session::open_web_cache(None);
        let mut app = PaperCraftApp::new(session, crate::PlatformHooks::default());

        let auth = make_test_auth("u-a", "alice@example.com", "alice", "Alice");
        let pull = SyncPullResponse {
            server_cursor: 1,
            user: auth.user.clone(),
            notebooks: vec![make_remote_notebook("nb-alice", "Alice Notebook")],
            folders: Vec::new(),
            studio_prefs: None,
            session_state: None,
            e2ee_state: Default::default(),
            encryption_mode: Default::default(),
            e2ee_key_bundle: None,
        };
        complete_authenticated_switch(&mut app, &ctx, auth, pull);

        app.session.set_sync_in_flight(true);
        let session_gen = app.sync_worker.current_session_generation();
        apply_worker_event(
            &mut app,
            &ctx,
            SyncWorkerEvent::SyncDeferredByPeer {
                session_generation: session_gen,
            },
        );
        assert!(!app.session.is_sync_in_flight());
        assert!(app.session.sync_status_summary().last_error.is_none());
        assert_eq!(
            app.session.sync_status_summary().connection,
            papercraft_sync::SyncConnectionState::Synced
        );

        handle_web_sync_trigger(&mut app, &ctx, crate::WebSyncTriggerReason::NetworkOffline);
        assert_eq!(
            app.session.sync_status_summary().connection,
            papercraft_sync::SyncConnectionState::Offline
        );

        app.sync_worker.pending_focus_sync = false;
        app.sync_worker.next_retry_delay_ms = 20_000.0;
        handle_web_sync_trigger(&mut app, &ctx, crate::WebSyncTriggerReason::NetworkOnline);
        assert!(app.sync_worker.pending_focus_sync);
        assert_eq!(app.sync_worker.next_retry_delay_ms, 2_000.0);

        handle_web_sync_trigger(&mut app, &ctx, crate::WebSyncTriggerReason::TabHidden);
        assert!(!app.web_tab_visible);

        app.sync_worker.pending_focus_sync = false;
        handle_web_sync_trigger(&mut app, &ctx, crate::WebSyncTriggerReason::TabVisible);
        assert!(app.web_tab_visible);
        assert!(app.sync_worker.pending_focus_sync);

        app.sync_worker.pending_focus_sync = false;
        handle_web_sync_trigger(&mut app, &ctx, crate::WebSyncTriggerReason::WindowFocused);
        assert!(app.web_tab_visible);
        assert!(app.sync_worker.pending_focus_sync);
    }

    #[test]
    fn browser_local_network_target_and_permission_messages_classify_cleanly() {
        assert_eq!(
            super::classify_local_network_target("http://127.0.0.1:8787"),
            super::LocalNetworkTarget::Loopback
        );
        assert_eq!(
            super::classify_local_network_target("http://localhost:8787/api/v1/health"),
            super::LocalNetworkTarget::Loopback
        );
        assert_eq!(
            super::classify_local_network_target("http://[::1]:8787"),
            super::LocalNetworkTarget::Loopback
        );
        assert_eq!(
            super::classify_local_network_target("http://192.168.1.50:8787"),
            super::LocalNetworkTarget::PrivateNetwork
        );
        assert_eq!(
            super::classify_local_network_target("http://100.64.12.9:8787"),
            super::LocalNetworkTarget::PrivateNetwork
        );
        assert_eq!(
            super::classify_local_network_target("https://nas.local:8787"),
            super::LocalNetworkTarget::PrivateNetwork
        );
        assert_eq!(
            super::classify_local_network_target("https://sync.example.com"),
            super::LocalNetworkTarget::Public
        );

        let blocked_loopback = super::browser_permission_error_message(
            "denied",
            super::LocalNetworkPermissionKind::Loopback,
        )
        .unwrap();
        assert_eq!(
            super::classify_browser_permission_error(&blocked_loopback),
            super::BrowserPermissionStatus::Blocked
        );
        assert!(blocked_loopback.contains("Apps on device"));
        assert!(blocked_loopback.contains("Allow"));

        let prompt_msg = super::browser_permission_error_message(
            "prompt",
            super::LocalNetworkPermissionKind::LocalNetwork,
        )
        .unwrap();
        assert_eq!(
            super::classify_browser_permission_error(&prompt_msg),
            super::BrowserPermissionStatus::Needed
        );
        assert!(prompt_msg.contains("Test"));

        assert!(
            super::browser_permission_error_message(
                "granted",
                super::LocalNetworkPermissionKind::Loopback,
            )
            .is_none()
        );
        assert_eq!(
            super::classify_browser_permission_error("Server is currently unreachable."),
            super::BrowserPermissionStatus::None
        );
    }

    #[test]
    fn sync_err_records_attempted_push_bases_and_watch_event_triggers_immediate_pull() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let ctx = egui::Context::default();
        let session = papercraft_engine::Session::open_web_cache(None);
        let sync_dispatches = Arc::new(AtomicUsize::new(0));
        let sync_clone = Arc::clone(&sync_dispatches);
        let hooks = crate::PlatformHooks {
            web_sync_dispatch: Some(Box::new(move |cmd, _tx, _ctx| {
                if matches!(cmd, SyncWorkerCommand::SyncNow { .. }) {
                    sync_clone.fetch_add(1, Ordering::Relaxed);
                }
            })),
            ..crate::PlatformHooks::default()
        };
        let mut app = PaperCraftApp::new(session, hooks);
        let auth = make_test_auth("u-watch", "watch@example.com", "watch", "Watch");
        let nb = make_remote_notebook("nb-watch", "Watch Notebook");
        let pull = SyncPullResponse {
            server_cursor: 1,
            user: auth.user.clone(),
            notebooks: vec![nb],
            folders: Vec::new(),
            studio_prefs: None,
            session_state: None,
            e2ee_state: Default::default(),
            encryption_mode: Default::default(),
            e2ee_key_bundle: None,
        };
        complete_authenticated_switch(&mut app, &ctx, auth, pull);
        app.sync_worker.startup_sync_queued = true;
        app.sync_worker.last_attempt_ui_ms = 99_900.0;
        app.session
            .execute(
                "notebook.rename",
                &serde_json::json!({ "title": "Watch Edited" }),
            )
            .unwrap();

        let mut recovered_bases = HashMap::new();
        recovered_bases.insert(
            "nb-watch".to_string(),
            DocumentMergeBase {
                pending_push_hash: Some("push-hash-1".to_string()),
                ..Default::default()
            },
        );
        let session_gen = app.sync_worker.current_session_generation();
        app.session.set_sync_in_flight(true);
        apply_worker_event(
            &mut app,
            &ctx,
            SyncWorkerEvent::SyncErr {
                session_generation: session_gen,
                offline: true,
                unauthorized: false,
                message: "dropped ack".to_string(),
                attempted_push_bases: recovered_bases,
            },
        );
        let next_batch = app.session.prepare_sync_batch().unwrap();
        assert_eq!(
            next_batch
                .local_docs
                .iter()
                .find(|d| d.notebook_id == "nb-watch")
                .and_then(|d| d.merge_base.pending_push_hash.as_deref()),
            Some("push-hash-1"),
            "failed sync with attempted push bases must persist recovery hash on session"
        );

        handle_web_sync_trigger(&mut app, &ctx, crate::WebSyncTriggerReason::NetworkOnline);
        app.view
            .account
            .clear_offline_after_sync("http://127.0.0.1:8787");
        app.sync_worker.watch_in_flight = true;
        apply_worker_event(
            &mut app,
            &ctx,
            SyncWorkerEvent::RemoteChangesAvailable {
                session_generation: session_gen,
                server_cursor: 2,
                prefs_version: 0,
                session_state_version: 0,
            },
        );
        assert!(!app.sync_worker.watch_in_flight);
        assert!(app.sync_worker.pending_remote_change_pull);

        let before = sync_dispatches.load(Ordering::Relaxed);
        poll_and_tick(&mut app, &ctx, 100_000.0);
        assert_eq!(sync_dispatches.load(Ordering::Relaxed), before + 1);
        assert!(!app.sync_worker.pending_remote_change_pull);
    }

    #[test]
    fn live_inline_text_editor_checkpoints_and_reconciles_remote_edits_preserving_both() {
        use papercraft_doc::TextItem;
        use papercraft_sync::{RemoteNotebookUpdate, SyncCycleOutcome};
        use papercraft_sync_protocol::{
            canonical_document_body_hash, canonical_document_hash, canonical_document_meta_hash,
        };
        use std::sync::Arc;

        let ctx = egui::Context::default();
        let session = papercraft_engine::Session::open_web_cache(None);
        let mut app = PaperCraftApp::new(session, crate::PlatformHooks::default());
        let auth = make_test_auth("u-text", "text@example.com", "text", "Text");
        let mut base_doc = papercraft_doc::Document {
            id: "nb-live-text".to_string(),
            title: "Shared Notes".to_string(),
            texts: vec![Arc::new(TextItem {
                text: "Header\nBase Line".to_string(),
                x: 100.0,
                y: 120.0,
                ..Default::default()
            })],
            ..Default::default()
        };
        base_doc.sync_active_to_pages();
        let initial_record = papercraft_sync_protocol::RemoteNotebookRecord {
            notebook_id: base_doc.id.clone(),
            version: 1,
            cursor: 1,
            deleted: false,
            updated_at_ms: 1000,
            deleted_at_ms: None,
            title: base_doc.title.clone(),
            content_hash: canonical_document_hash(&base_doc),
            body_hash: canonical_document_body_hash(&base_doc),
            meta_hash: canonical_document_meta_hash(&base_doc),
            meta_updated_at_ms: 1000,
            document: Some(base_doc.clone()),
            encrypted_blob_b64: None,
            ciphertext_sha256: None,
        };
        let pull = SyncPullResponse {
            server_cursor: 1,
            user: auth.user.clone(),
            notebooks: vec![initial_record],
            folders: Vec::new(),
            studio_prefs: None,
            session_state: None,
            e2ee_state: Default::default(),
            encryption_mode: Default::default(),
            e2ee_key_bundle: None,
        };
        complete_authenticated_switch(&mut app, &ctx, auth.clone(), pull);
        app.sync_worker.startup_sync_queued = true;

        // Open existing text item in inline editor and type a local append line, then wait >= 600ms.
        let initial_item = (*app.session.doc.texts[0]).clone();
        crate::canvas::start_editing_text_item(&mut app, 0, &initial_item);
        app.view.text_draft = "Header\nBase Line\nPhone Line".to_string();
        app.view.text_prev_draft = app.view.text_draft.clone();
        let stale_ts = (now_unix_ms() as f64) - 2_500.0;
        app.view.text_draft_last_edit_ms = stale_ts;
        app.view.text_draft_dirty_since_ms = stale_ts;

        // Meanwhile another device added its own line on top of v1 -> v2 arrives as SyncOk.
        let mut remote_doc = base_doc;
        Arc::make_mut(&mut remote_doc.texts[0]).text =
            "Header\nBase Line\nDesktop Line".to_string();
        remote_doc.sync_active_to_pages();
        remote_doc.meta_updated_at_ms = 2000;
        let session_gen = app.sync_worker.current_session_generation();
        apply_worker_event(
            &mut app,
            &ctx,
            SyncWorkerEvent::SyncOk {
                session_generation: session_gen,
                outcome: Box::new(SyncCycleOutcome {
                    new_cursor: 2,
                    refreshed_session: None,
                    server_user: auth.user,
                    accepted_uploads: Vec::new(),
                    accepted_page_hashes: HashMap::new(),
                    accepted_page_elements: HashMap::new(),
                    rebased_docs: HashMap::new(),
                    rebased_ancestors: HashMap::new(),
                    accepted_folders: Vec::new(),
                    cleared_tombstones: Vec::new(),
                    downloaded_updates: vec![RemoteNotebookUpdate {
                        notebook_id: remote_doc.id.clone(),
                        version: 2,
                        cursor: 2,
                        deleted: false,
                        updated_at_ms: 2000,
                        deleted_at_ms: None,
                        content_hash: canonical_document_hash(&remote_doc),
                        body_hash: canonical_document_body_hash(&remote_doc),
                        meta_hash: canonical_document_meta_hash(&remote_doc),
                        meta_updated_at_ms: 2000,
                        document: Some(remote_doc),
                        page_hashes: Vec::new(),
                    }],
                    conflict_updates: Vec::new(),
                    downloaded_folders: Vec::new(),
                    updated_prefs: None,
                    ack_prefs: None,
                    updated_session_state: None,
                    ack_session_state: None,
                    pushed_count: 0,
                    pulled_count: 1,
                    synced_at_ms: 2000,
                }),
            },
        );

        poll_and_tick(&mut app, &ctx, 1_000.0);
        assert!(app.view.text_editing);
        assert_eq!(app.session.doc.texts.len(), 1);
        let merged_text = &app.session.doc.texts[0].text;
        assert!(merged_text.contains("Header"), "{merged_text}");
        assert!(merged_text.contains("Phone Line"), "{merged_text}");
        assert!(merged_text.contains("Desktop Line"), "{merged_text}");
        assert_eq!(&app.view.text_draft, merged_text);
        assert!(
            !app.session
                .notebooks
                .iter()
                .any(|n| n.title.contains("Conflict Copy"))
        );
    }

    #[test]
    fn health_ok_with_incompatible_server_blocks_reconnect_and_records_error() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let ctx = egui::Context::default();
        let sync_dispatches = Arc::new(AtomicUsize::new(0));
        let sync_clone = Arc::clone(&sync_dispatches);
        let hooks = crate::PlatformHooks {
            web_sync_dispatch: Some(Box::new(move |cmd, _tx, _ctx| {
                if matches!(cmd, SyncWorkerCommand::SyncNow { .. }) {
                    sync_clone.fetch_add(1, Ordering::Relaxed);
                }
            })),
            ..crate::PlatformHooks::default()
        };
        let session = papercraft_engine::Session::open_web_cache(None);
        let mut app = PaperCraftApp::new(session, hooks);
        let auth = make_test_auth("u-compat", "compat@example.com", "compat", "Compat");
        let pull = SyncPullResponse {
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
        complete_authenticated_switch(&mut app, &ctx, auth, pull);
        app.session
            .record_sync_failure(true, "Connection refused".to_string());
        let before = sync_dispatches.load(Ordering::Relaxed);

        apply_worker_event(
            &mut app,
            &ctx,
            SyncWorkerEvent::HealthOk {
                server_url: "http://127.0.0.1:8787".to_string(),
                info: ServerInfoResponse {
                    status: "ok".to_string(),
                    service: "papercraft-server".to_string(),
                    version: "0.10.5".to_string(),
                    protocol_version: papercraft_sync_protocol::PROTOCOL_VERSION,
                    registration_open: true,
                    storage_engine: "redb".to_string(),
                    max_notebook_bytes: 1_048_576,
                    local_discovery: papercraft_sync_protocol::LocalDiscoverySummary::default(),
                    server_id: None,
                },
            },
        );
        assert_eq!(sync_dispatches.load(Ordering::Relaxed), before);
        assert_eq!(
            app.session.sync_status_summary().connection,
            papercraft_sync::SyncConnectionState::Error
        );
        let err = app.session.sync_status_summary().last_error.unwrap();
        assert!(err.contains("papercraft-server"), "{err}");
        assert!(err.contains(".pcraftpkg"), "{err}");
        assert_eq!(app.sync_worker.next_retry_delay_ms, 60_000.0);

        // Once the server is upgraded and HealthOk arrives compatible, reconnect sync recovers
        // immediately from the prior SyncConnectionState::Error even with 0 pending changes.
        apply_worker_event(
            &mut app,
            &ctx,
            SyncWorkerEvent::HealthOk {
                server_url: "http://127.0.0.1:8787".to_string(),
                info: ServerInfoResponse {
                    status: "ok".to_string(),
                    service: "papercraft-server".to_string(),
                    version: env!("CARGO_PKG_VERSION").to_string(),
                    protocol_version: papercraft_sync_protocol::PROTOCOL_VERSION,
                    registration_open: true,
                    storage_engine: "redb".to_string(),
                    max_notebook_bytes: 1_048_576,
                    local_discovery: papercraft_sync_protocol::LocalDiscoverySummary::default(),
                    server_id: None,
                },
            },
        );
        assert_eq!(sync_dispatches.load(Ordering::Relaxed), before + 1);
        assert_eq!(
            app.sync_worker.next_retry_delay_ms,
            AUTO_SYNC_INITIAL_RETRY_MS
        );
    }

    #[test]
    fn server_info_observed_updates_compatibility_without_clearing_modal_error() {
        use papercraft_sync_protocol::{PROTOCOL_VERSION, ServerCompatibilityStatus};

        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();
        app.view.account.error_message = Some("Existing modal error".to_string());

        apply_worker_event(
            &mut app,
            &ctx,
            SyncWorkerEvent::ServerInfoObserved {
                server_url: "http://127.0.0.1:8787".to_string(),
                info: ServerInfoResponse {
                    status: "ok".to_string(),
                    service: "papercraft-server".to_string(),
                    version: "0.10.0".to_string(),
                    protocol_version: PROTOCOL_VERSION,
                    registration_open: true,
                    storage_engine: "redb".to_string(),
                    max_notebook_bytes: 1_048_576,
                    local_discovery: papercraft_sync_protocol::LocalDiscoverySummary::default(),
                    server_id: None,
                },
            },
        );
        assert_eq!(
            app.view.account.error_message.as_deref(),
            Some("Existing modal error")
        );
        assert!(matches!(
            app.view.account.compatibility_for("http://127.0.0.1:8787"),
            Some(ServerCompatibilityStatus::ServerVersionUnsupported { .. })
        ));
    }

    #[test]
    fn health_ok_with_recommended_server_update_allows_reconnect_sync() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        use papercraft_sync_protocol::{
            MIN_COMPATIBLE_SERVER_VERSION, PROTOCOL_VERSION, ServerCompatibilityStatus,
        };

        let ctx = egui::Context::default();
        let sync_dispatches = Arc::new(AtomicUsize::new(0));
        let sync_clone = Arc::clone(&sync_dispatches);
        let hooks = crate::PlatformHooks {
            web_sync_dispatch: Some(Box::new(move |cmd, _tx, _ctx| {
                if matches!(cmd, SyncWorkerCommand::SyncNow { .. }) {
                    sync_clone.fetch_add(1, Ordering::Relaxed);
                }
            })),
            ..crate::PlatformHooks::default()
        };
        let session = papercraft_engine::Session::open_web_cache(None);
        let mut app = PaperCraftApp::new(session, hooks);
        let auth = make_test_auth("u-warn", "warn@example.com", "warn", "Warn");
        let pull = SyncPullResponse {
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
        complete_authenticated_switch(&mut app, &ctx, auth, pull);
        app.session
            .record_sync_failure(true, "Connection refused".to_string());
        let before = sync_dispatches.load(Ordering::Relaxed);

        let info = ServerInfoResponse {
            status: "ok".to_string(),
            service: "papercraft-server".to_string(),
            version: MIN_COMPATIBLE_SERVER_VERSION.to_string(),
            protocol_version: PROTOCOL_VERSION,
            registration_open: true,
            storage_engine: "redb".to_string(),
            max_notebook_bytes: 1_048_576,
            local_discovery: papercraft_sync_protocol::LocalDiscoverySummary::default(),
            server_id: None,
        };
        app.session.set_network_offline_state(false);
        app.view.account.apply_health_ok_for_client_version(
            "http://127.0.0.1:8787".to_string(),
            info,
            "0.99.0",
        );
        handle_health_ok_reconnect(&mut app, &ctx, "http://127.0.0.1:8787");

        assert!(matches!(
            app.view.account.compatibility_for("http://127.0.0.1:8787"),
            Some(ServerCompatibilityStatus::ServerUpdateRecommended { .. })
        ));
        assert!(
            !app.view
                .account
                .is_server_incompatible("http://127.0.0.1:8787")
        );
        assert_eq!(sync_dispatches.load(Ordering::Relaxed), before + 1);
    }

    #[test]
    fn watch_self_echo_watermark_is_ignored_while_newer_remote_watermark_triggers_pull() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let ctx = egui::Context::default();
        let sync_dispatches = Arc::new(AtomicUsize::new(0));
        let watch_watermarks = Arc::new(Mutex::new(Vec::<(u64, u64)>::new()));
        let sync_clone = Arc::clone(&sync_dispatches);
        let watch_clone = Arc::clone(&watch_watermarks);
        let hooks = crate::PlatformHooks {
            web_sync_dispatch: Some(Box::new(move |cmd, _tx, _ctx| match cmd {
                SyncWorkerCommand::SyncNow { .. } => {
                    sync_clone.fetch_add(1, Ordering::Relaxed);
                }
                SyncWorkerCommand::WatchChanges {
                    since_cursor,
                    prefs_version,
                    ..
                } => {
                    watch_clone
                        .lock()
                        .unwrap()
                        .push((since_cursor, prefs_version));
                }
                _ => {}
            })),
            ..crate::PlatformHooks::default()
        };
        let session = papercraft_engine::Session::open_web_cache(None);
        let mut app = PaperCraftApp::new(session, hooks);
        let auth = make_test_auth("u-echo", "echo@example.com", "echo", "Echo");
        let v5_prefs = papercraft_doc::UserStudioConfig::default();
        let v5_hash = papercraft_sync_protocol::canonical_prefs_hash(&v5_prefs);
        let pull = SyncPullResponse {
            server_cursor: 5,
            user: auth.user.clone(),
            notebooks: Vec::new(),
            folders: Vec::new(),
            studio_prefs: Some(papercraft_sync_protocol::RemotePrefsRecord {
                version: 5,
                updated_at_ms: 1_000,
                content_hash: v5_hash,
                prefs: Some(v5_prefs),
                encrypted_prefs_b64: None,
                ciphertext_sha256: None,
            }),
            session_state: None,
            e2ee_state: Default::default(),
            encryption_mode: Default::default(),
            e2ee_key_bundle: None,
        };
        complete_authenticated_switch(&mut app, &ctx, auth.clone(), pull);
        app.sync_worker.startup_sync_queued = true;
        app.sync_worker.last_attempt_ui_ms = 100_000.0;
        let session_gen = app.sync_worker.current_session_generation();

        // 1. Self-echo arriving after SyncOk already bumped watermark to (6, 6) is ignored.
        let v6_prefs = papercraft_doc::UserStudioConfig {
            toolbar_auto_hide: true,
            ..Default::default()
        };
        let v6_hash = papercraft_sync_protocol::canonical_prefs_hash(&v6_prefs);
        app.session.set_sync_in_flight(true);
        let outcome_v6 = SyncCycleOutcome {
            new_cursor: 6,
            refreshed_session: None,
            server_user: auth.user.clone(),
            accepted_uploads: Vec::new(),
            accepted_page_hashes: HashMap::new(),
            accepted_page_elements: HashMap::new(),
            rebased_docs: HashMap::new(),
            rebased_ancestors: HashMap::new(),
            accepted_folders: Vec::new(),
            cleared_tombstones: Vec::new(),
            pulled_count: 0,
            downloaded_updates: Vec::new(),
            conflict_updates: Vec::new(),
            downloaded_folders: Vec::new(),
            updated_prefs: None,
            ack_prefs: Some((6, v6_hash)),
            updated_session_state: None,
            ack_session_state: None,
            pushed_count: 0,
            synced_at_ms: 2_000,
        };
        // Watch must NOT re-arm while sync is in flight.
        watch_watermarks.lock().unwrap().clear();
        maybe_arm_remote_watch(&mut app, &ctx, 100_100.0);
        assert!(watch_watermarks.lock().unwrap().is_empty());

        // Self-echo (6, 6) arrives while outcome_v6 is still pending application.
        apply_worker_event(
            &mut app,
            &ctx,
            SyncWorkerEvent::SyncOk {
                session_generation: session_gen,
                outcome: Box::new(outcome_v6.clone()),
            },
        );
        // Watch must NOT re-arm while pending_outcome is waiting to be applied.
        maybe_arm_remote_watch(&mut app, &ctx, 100_100.0);
        assert!(watch_watermarks.lock().unwrap().is_empty());

        apply_worker_event(
            &mut app,
            &ctx,
            SyncWorkerEvent::RemoteChangesAvailable {
                session_generation: session_gen,
                server_cursor: 6,
                prefs_version: 6,
                session_state_version: 0,
            },
        );
        let syncs_before = sync_dispatches.load(Ordering::Relaxed);
        poll_and_tick(&mut app, &ctx, 100_200.0);
        assert_eq!(app.session.last_server_cursor(), 6);
        assert_eq!(app.session.synced_prefs_version(), 6);
        assert!(!app.sync_worker.pending_remote_change_pull);
        assert_eq!(
            sync_dispatches.load(Ordering::Relaxed),
            syncs_before,
            "self-echo arriving during in-flight sync must not trigger redundant pull"
        );
        assert_eq!(
            watch_watermarks.lock().unwrap().as_slice(),
            &[(6, 6)],
            "watch must arm cleanly with updated (6, 6) watermark after outcome applies"
        );

        // Self-echo arriving AFTER SyncOk applied is also ignored.
        apply_worker_event(
            &mut app,
            &ctx,
            SyncWorkerEvent::RemoteChangesAvailable {
                session_generation: session_gen,
                server_cursor: 6,
                prefs_version: 6,
                session_state_version: 0,
            },
        );
        assert!(!app.sync_worker.pending_remote_change_pull);
        assert!(app.sync_worker.pending_remote_watermark.is_none());

        // 2. Newer remote watermark (6, 7) arriving during an in-flight sync triggers follow-up pull.
        app.session.set_sync_in_flight(true);
        apply_worker_event(
            &mut app,
            &ctx,
            SyncWorkerEvent::RemoteChangesAvailable {
                session_generation: session_gen,
                server_cursor: 6,
                prefs_version: 7,
                session_state_version: 0,
            },
        );
        apply_worker_event(
            &mut app,
            &ctx,
            SyncWorkerEvent::SyncOk {
                session_generation: session_gen,
                outcome: Box::new(outcome_v6),
            },
        );
        poll_and_tick(&mut app, &ctx, 100_500.0);
        assert_eq!(
            sync_dispatches.load(Ordering::Relaxed),
            syncs_before + 1,
            "newer remote watermark observed while sync was in flight must trigger immediate pull"
        );
    }

    #[test]
    fn auto_hide_and_switch_prefs_push_do_not_reopen_hidden_toolbar_or_ping_pong() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let ctx = egui::Context::default();
        let sync_dispatches = Arc::new(AtomicUsize::new(0));
        let sync_clone = Arc::clone(&sync_dispatches);
        let hooks = crate::PlatformHooks {
            web_sync_dispatch: Some(Box::new(move |cmd, _tx, _ctx| {
                if matches!(cmd, SyncWorkerCommand::SyncNow { .. }) {
                    sync_clone.fetch_add(1, Ordering::Relaxed);
                }
            })),
            ..crate::PlatformHooks::default()
        };
        let session = papercraft_engine::Session::open_web_cache(None);
        let mut app = PaperCraftApp::new(session, hooks);
        app.session.dismiss_welcome_banner();
        app.view.active_modal = None;
        let auth = make_test_auth("u-ah-sync", "ahsync@example.com", "ahsync", "AutoHide");
        let v5_prefs = papercraft_doc::UserStudioConfig {
            library_view_mode: papercraft_doc::LibraryViewMode::Grid,
            toolbar_auto_hide: false,
            ..Default::default()
        };
        let v5_hash = papercraft_sync_protocol::canonical_prefs_hash(&v5_prefs);
        let pull = SyncPullResponse {
            server_cursor: 5,
            user: auth.user.clone(),
            notebooks: Vec::new(),
            folders: Vec::new(),
            studio_prefs: Some(papercraft_sync_protocol::RemotePrefsRecord {
                version: 5,
                updated_at_ms: 1_000,
                content_hash: v5_hash.clone(),
                prefs: Some(v5_prefs.clone()),
                encrypted_prefs_b64: None,
                ciphertext_sha256: None,
            }),
            session_state: None,
            e2ee_state: Default::default(),
            encryption_mode: Default::default(),
            e2ee_key_bundle: None,
        };
        complete_authenticated_switch(&mut app, &ctx, auth.clone(), pull);
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
        app.sync_worker.startup_sync_queued = true;
        app.sync_worker.last_attempt_ui_ms = 0.0;

        let viewport = egui::Vec2::new(1280.0, 800.0);
        let mut time = 0.1_f64;
        let step = |ctx: &egui::Context,
                    app: &mut PaperCraftApp,
                    time: &mut f64,
                    events: Vec<egui::Event>| {
            *time += 0.08;
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, viewport)),
                time: Some(*time),
                predicted_dt: 0.08,
                events,
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| app.show_ui(ui));
            out.drop_without_applying_deltas();
        };

        step(&ctx, &mut app, &mut time, Vec::new());
        app.session
            .execute(
                "theme.set",
                &serde_json::json!({ "toolbar_auto_hide": true }),
            )
            .unwrap();
        app.session
            .execute(
                "library.setViewPrefs",
                &serde_json::json!({ "view_mode": "list" }),
            )
            .unwrap();
        app.session
            .execute(
                "pen.setSettings",
                &serde_json::json!({ "kind": "BrushPen", "size": 8.0, "persist_size": true }),
            )
            .unwrap();

        let batch = app.session.prepare_sync_batch().unwrap();
        assert!(batch.prefs_push.is_some());
        app.session.set_sync_in_flight(true);
        let session_gen = app.sync_worker.current_session_generation();

        // Hide toolbar by pulling pointer into canvas before sync response returns.
        for _ in 0..10 {
            step(
                &ctx,
                &mut app,
                &mut time,
                vec![egui::Event::PointerMoved(egui::pos2(640.0, 420.0))],
            );
        }
        assert!(app.view.motion.toolbar_auto_hide.reveal <= 0.001);

        // Simulate stale pre-pull (v5) followed by fast-path push ack (v6) and self-echo watch event.
        let mut driver = SyncCycleDriver::new(&batch);
        driver.apply_pre_pull(
            SyncPullResponse {
                server_cursor: 5,
                user: auth.user.clone(),
                notebooks: Vec::new(),
                folders: Vec::new(),
                studio_prefs: Some(papercraft_sync_protocol::RemotePrefsRecord {
                    version: 5,
                    updated_at_ms: 1_000,
                    content_hash: v5_hash,
                    prefs: Some(v5_prefs),
                    encrypted_prefs_b64: None,
                    ciphertext_sha256: None,
                }),
                session_state: None,
                e2ee_state: Default::default(),
                encryption_mode: Default::default(),
                e2ee_key_bundle: None,
            },
            &batch,
        );
        driver.record_push_chunk_response(
            papercraft_sync_protocol::SyncPushResponse {
                server_cursor: 6,
                cursor_before_push: Some(5),
                accepted: Vec::new(),
                conflicts: Vec::new(),
                accepted_folders: Vec::new(),
                folder_conflicts: Vec::new(),
                prefs_version: 6,
                prefs_conflict: None,
                session_state_version: 0,
                session_state_conflict: None,
            },
            &batch,
        );
        let outcome = driver.finish_from_pre_pull(None);
        apply_worker_event(
            &mut app,
            &ctx,
            SyncWorkerEvent::SyncOk {
                session_generation: session_gen,
                outcome: Box::new(outcome),
            },
        );
        apply_worker_event(
            &mut app,
            &ctx,
            SyncWorkerEvent::RemoteChangesAvailable {
                session_generation: session_gen,
                server_cursor: 6,
                prefs_version: 6,
                session_state_version: 0,
            },
        );
        let syncs_after_push = sync_dispatches.load(Ordering::Relaxed);

        for _ in 0..8 {
            step(
                &ctx,
                &mut app,
                &mut time,
                vec![egui::Event::PointerMoved(egui::pos2(640.0, 420.0))],
            );
            assert!(app.session.prefs.toolbar_auto_hide);
            assert!(
                app.view.motion.toolbar_auto_hide.reveal <= 0.001,
                "hidden toolbar must not reopen after prefs push/self-echo"
            );
            assert_eq!(
                app.session.prefs.library_view_mode,
                papercraft_doc::LibraryViewMode::List
            );
            assert!(
                (app.session.prefs.pen_sizes[papercraft_doc::PenKind::BrushPen.index()] - 8.0)
                    .abs()
                    < 1e-4
            );
            assert!((app.session.pen(papercraft_doc::PenKind::BrushPen).size - 8.0).abs() < 1e-4);
        }
        assert_eq!(sync_dispatches.load(Ordering::Relaxed), syncs_after_push);
    }

    #[test]
    fn health_ok_for_preferred_url_with_matching_server_id_auto_rebinds_and_syncs() {
        let old_url = "http://10.176.235.10:8787";
        let new_url = "http://10.227.126.20:8787";
        let dispatched: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let dispatched_clone = Arc::clone(&dispatched);

        let hooks = crate::PlatformHooks {
            web_sync_dispatch: Some(Box::new(move |cmd, _tx, _ctx| {
                if let SyncWorkerCommand::SyncNow { session, .. } = cmd {
                    dispatched_clone.lock().unwrap().push(session.server_url);
                }
            })),
            ..crate::PlatformHooks::default()
        };

        let mut app = PaperCraftApp::new(papercraft_engine::Session::open_web_cache(None), hooks);
        let mut auth = make_test_auth("u-autorebind", "auto@example.com", "auto", "Auto");
        auth.server_url = old_url.to_string();
        auth.server_id = Some("srv-laptop".to_string());
        let pull = SyncPullResponse {
            server_cursor: 2,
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
                &serde_json::json!({ "title": "Queued Note" }),
            )
            .unwrap();
        app.session.set_server_url_preference(new_url).unwrap();
        app.session.record_sync_failure(
            true,
            "Server is currently unreachable. Verify it is running and reachable over your LAN or VPN."
                .to_string(),
        );
        app.session.set_sync_in_flight(true);

        let ctx = egui::Context::default();
        let make_info = |sid: &str| ServerInfoResponse {
            status: "ok".to_string(),
            service: "papercraft-server".to_string(),
            version: env!("CARGO_PKG_VERSION").to_string(),
            protocol_version: papercraft_sync_protocol::PROTOCOL_VERSION,
            registration_open: true,
            storage_engine: "redb".to_string(),
            max_notebook_bytes: 128 * 1024 * 1024,
            local_discovery: papercraft_sync_protocol::LocalDiscoverySummary::default(),
            server_id: Some(sid.to_string()),
        };

        // 1. Different server_id must NEVER auto-rebind.
        apply_worker_event(
            &mut app,
            &ctx,
            SyncWorkerEvent::HealthOk {
                server_url: new_url.to_string(),
                info: make_info("srv-other-host"),
            },
        );
        assert_eq!(
            app.session.active_account_session().unwrap().server_url,
            old_url
        );
        assert!(dispatched.lock().unwrap().is_empty());

        // 2. Matching server_id for preferred_server_url auto-rebinds and immediately syncs.
        apply_worker_event(
            &mut app,
            &ctx,
            SyncWorkerEvent::HealthOk {
                server_url: new_url.to_string(),
                info: make_info("srv-laptop"),
            },
        );
        assert_eq!(
            app.session.active_account_session().unwrap().server_url,
            new_url
        );
        assert!(app.session.sync_status_summary().last_error.is_none());
        assert_eq!(
            dispatched.lock().unwrap().as_slice(),
            &[new_url.to_string()]
        );
    }

    #[test]
    fn sync_session_state_toggle_controls_watch_and_live_remote_session_restore() {
        type WatchCall = (u64, u64, u64, bool);
        let ctx = egui::Context::default();
        let watches: Arc<Mutex<Vec<WatchCall>>> = Arc::new(Mutex::new(Vec::new()));
        let watches_clone = Arc::clone(&watches);
        let hooks = crate::PlatformHooks {
            web_sync_dispatch: Some(Box::new(move |cmd, _tx, _ctx| {
                if let SyncWorkerCommand::WatchChanges {
                    since_cursor,
                    prefs_version,
                    session_state_version,
                    watch_session_state,
                    ..
                } = cmd
                {
                    watches_clone.lock().unwrap().push((
                        since_cursor,
                        prefs_version,
                        session_state_version,
                        watch_session_state,
                    ));
                }
            })),
            ..crate::PlatformHooks::default()
        };

        let mut app = PaperCraftApp::new(papercraft_engine::Session::open_web_cache(None), hooks);
        app.view.active_modal = None;
        let auth = make_test_auth("u-ss-ui", "ssui@example.com", "ssui", "SSUI");

        let mut nb1 = papercraft_doc::Document::new(1000, 1400);
        nb1.id = "nb-ui-1".to_string();
        nb1.title = "First".to_string();
        nb1.add_page(None, None);
        let _ = nb1.select_page(0);
        nb1.sync_active_to_pages();

        let mut nb2 = papercraft_doc::Document::new(1000, 1400);
        nb2.id = "nb-ui-2".to_string();
        nb2.title = "Second".to_string();
        nb2.add_page(None, None);
        nb2.add_page(None, None);
        let _ = nb2.select_page(0);
        nb2.sync_active_to_pages();

        let pull = SyncPullResponse {
            server_cursor: 5,
            user: auth.user.clone(),
            notebooks: vec![
                papercraft_sync_protocol::RemoteNotebookRecord {
                    notebook_id: nb1.id.clone(),
                    version: 1,
                    cursor: 4,
                    deleted: false,
                    updated_at_ms: 1_000,
                    deleted_at_ms: None,
                    title: nb1.title.clone(),
                    content_hash: papercraft_sync_protocol::canonical_document_hash(&nb1),
                    body_hash: papercraft_sync_protocol::canonical_document_body_hash(&nb1),
                    meta_hash: papercraft_sync_protocol::canonical_document_meta_hash(&nb1),
                    meta_updated_at_ms: 1_000,
                    document: Some(nb1),
                    encrypted_blob_b64: None,
                    ciphertext_sha256: None,
                },
                papercraft_sync_protocol::RemoteNotebookRecord {
                    notebook_id: nb2.id.clone(),
                    version: 1,
                    cursor: 5,
                    deleted: false,
                    updated_at_ms: 1_000,
                    deleted_at_ms: None,
                    title: nb2.title.clone(),
                    content_hash: papercraft_sync_protocol::canonical_document_hash(&nb2),
                    body_hash: papercraft_sync_protocol::canonical_document_body_hash(&nb2),
                    meta_hash: papercraft_sync_protocol::canonical_document_meta_hash(&nb2),
                    meta_updated_at_ms: 1_000,
                    document: Some(nb2),
                    encrypted_blob_b64: None,
                    ciphertext_sha256: None,
                },
            ],
            folders: Vec::new(),
            studio_prefs: None,
            session_state: None,
            e2ee_state: Default::default(),
            encryption_mode: Default::default(),
            e2ee_key_bundle: None,
        };
        complete_authenticated_switch(&mut app, &ctx, auth.clone(), pull);
        crate::open_notebook_in_editor(&mut app, 0);
        // Dismiss any first-run release notice modal opened by the fresh test session.
        app.view.active_modal = None;
        app.sync_worker.startup_sync_queued = true;
        app.sync_worker.last_attempt_ui_ms = 100_000.0;
        let session_gen = app.sync_worker.current_session_generation();

        // 1. Toggle OFF (default): watch sends watch_session_state=false and ignores session_state_version.
        assert!(!app.session.is_sync_session_state_enabled());
        maybe_arm_remote_watch(&mut app, &ctx, 100_100.0);
        assert_eq!(watches.lock().unwrap().as_slice(), &[(5, 0, 0, false)]);

        apply_worker_event(
            &mut app,
            &ctx,
            SyncWorkerEvent::RemoteChangesAvailable {
                session_generation: session_gen,
                server_cursor: 5,
                prefs_version: 0,
                session_state_version: 1,
            },
        );
        assert!(
            !app.sync_worker.pending_remote_change_pull,
            "toggle Off must ignore watch wakeups that only advance session_state_version"
        );

        let remote_ts = papercraft_sync_protocol::now_unix_ms().saturating_add(60_000);
        let remote_state = papercraft_doc::LogicalSessionState::with_notebook(
            "nb-ui-2".to_string(),
            papercraft_doc::NotebookViewPosition::new(2, Some(1.65), Some([30.0, -55.0])),
            remote_ts,
        );
        let remote_rec = papercraft_sync_protocol::RemoteSessionStateRecord {
            version: 1,
            updated_at_ms: remote_ts,
            content_hash: papercraft_sync_protocol::canonical_logical_session_hash(&remote_state),
            state: Some(remote_state),
            encrypted_state_b64: None,
            ciphertext_sha256: None,
        };
        let make_ss_outcome = || SyncCycleOutcome {
            new_cursor: 5,
            refreshed_session: None,
            server_user: auth.user.clone(),
            accepted_uploads: Vec::new(),
            accepted_page_hashes: HashMap::new(),
            accepted_page_elements: HashMap::new(),
            rebased_docs: HashMap::new(),
            rebased_ancestors: HashMap::new(),
            accepted_folders: Vec::new(),
            cleared_tombstones: Vec::new(),
            pulled_count: 0,
            downloaded_updates: Vec::new(),
            conflict_updates: Vec::new(),
            downloaded_folders: Vec::new(),
            updated_prefs: None,
            ack_prefs: None,
            updated_session_state: Some(remote_rec.clone()),
            ack_session_state: None,
            pushed_count: 0,
            synced_at_ms: 2_100,
        };

        // SyncOk with remote session state while toggle is OFF does NOT navigate away.
        apply_worker_event(
            &mut app,
            &ctx,
            SyncWorkerEvent::SyncOk {
                session_generation: session_gen,
                outcome: Box::new(make_ss_outcome()),
            },
        );
        maybe_apply_pending_sync_outcome(&mut app, &ctx, true);
        assert_eq!(app.session.doc.id, "nb-ui-1");
        assert_eq!(app.session.doc.active_page_index(), 0);

        // 2. Toggle ON: watch arms with watch_session_state=true, remote watermark triggers pull,
        //    and SyncOk restores notebook + page + camera live without re-dirtying sync.
        app.session.set_sync_session_state_enabled(true);
        app.sync_worker.watch_in_flight = false;
        watches.lock().unwrap().clear();
        maybe_arm_remote_watch(&mut app, &ctx, 100_200.0);
        assert_eq!(watches.lock().unwrap().as_slice(), &[(5, 0, 0, true)]);

        apply_worker_event(
            &mut app,
            &ctx,
            SyncWorkerEvent::RemoteChangesAvailable {
                session_generation: session_gen,
                server_cursor: 5,
                prefs_version: 0,
                session_state_version: 1,
            },
        );
        assert!(app.sync_worker.pending_remote_change_pull);

        apply_worker_event(
            &mut app,
            &ctx,
            SyncWorkerEvent::SyncOk {
                session_generation: session_gen,
                outcome: Box::new(make_ss_outcome()),
            },
        );
        maybe_apply_pending_sync_outcome(&mut app, &ctx, true);
        assert_eq!(app.view.screen, crate::AppScreen::Editor);
        assert_eq!(app.session.doc.id, "nb-ui-2");
        assert_eq!(app.session.doc.active_page_index(), 2);
        assert!((app.view.zoom - 1.65).abs() < 1e-4);
        assert!((app.view.pan[0] - 30.0).abs() < 1e-4);
        assert!((app.view.pan[1] - (-55.0)).abs() < 1e-4);
        assert!(
            app.session
                .prepare_sync_batch()
                .unwrap()
                .session_state_push
                .is_none(),
            "adopting remote session state must not echo back as dirty"
        );
    }
}

use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;

use argon2::{
    Argon2,
    password_hash::{PasswordHasher, PasswordVerifier, phc::PasswordHash},
};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64_STD;
use papercraft_doc::{
    Document, LogicalSessionState, UserStudioConfig, sanitize_folder_path, sanitize_notebook_title,
};
use papercraft_format::{load_document, load_document_bytes, save_document_bytes};
use papercraft_sync::{
    AccountDek, PCE1_MAGIC, compute_account_tag, encode_dek_b64, open_server_managed_dek,
    seal_server_managed_dek,
};
use papercraft_sync_protocol::{
    AcceptedFolderSync, AcceptedNotebookSync, AccountEncryptionMode, AuthResponse,
    CheckEmailResponse, ConflictNotebookSync, E2eeAccountState, E2eeBundleResponse, E2eeKeyBundle,
    FinalizeE2eeUpgradeResponse, LocalFolderChange, LocalNotebookChange, LocalPrefsPush,
    LocalSessionStatePush, MAX_PUSH_BATCH_SIZE, ProtocolError, PruneToLocalRequest,
    PruneToLocalResponse, RemoteFolderRecord, RemoteNotebookRecord, RemotePrefsRecord,
    RemoteSessionStateRecord, SyncPullResponse, SyncPushRequest, SyncPushResponse, UserProfile,
    bytes_to_hex, canonical_document_body_hash, canonical_document_hash,
    canonical_document_meta_hash, canonical_logical_session_hash, canonical_prefs_hash,
    derive_username_from_email, normalize_email, normalize_username, now_unix_ms,
    sanitize_device_name, sanitize_display_name, sanitize_server_id, sha256_hex,
    validate_folder_id, validate_notebook_id, validate_password,
};
use redb::{Database, ReadableDatabase, ReadableTable, TableDefinition};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use uuid::Uuid;

use crate::master_key::ServerMasterKey;

const SERVER_META_TABLE: TableDefinition<&str, &str> = TableDefinition::new("server_meta");
const SERVER_ID_META_KEY: &str = "server_id";
const MASTER_KEY_FP_META_KEY: &str = "master_key_fingerprint";
const USERS_TABLE: TableDefinition<&str, &str> = TableDefinition::new("users");
const USERS_BY_NAME_TABLE: TableDefinition<&str, &str> = TableDefinition::new("users_by_name");
const USERS_BY_EMAIL_TABLE: TableDefinition<&str, &str> = TableDefinition::new("users_by_email");
const TRASHED_USERS_TABLE: TableDefinition<&str, &str> = TableDefinition::new("trashed_users");
const ACCESS_TOKENS_TABLE: TableDefinition<&str, &str> = TableDefinition::new("access_tokens");
const REFRESH_TOKENS_TABLE: TableDefinition<&str, &str> = TableDefinition::new("refresh_tokens");
const NOTEBOOKS_TABLE: TableDefinition<&str, &str> = TableDefinition::new("notebooks");
/// Compressed binary `.pcraft` v2 payloads keyed identically to `NOTEBOOKS_TABLE` rows.
const NOTEBOOK_BLOBS_TABLE: TableDefinition<&str, &[u8]> = TableDefinition::new("notebook_blobs");
const FOLDERS_TABLE: TableDefinition<&str, &str> = TableDefinition::new("folders");
const USER_PREFS_TABLE: TableDefinition<&str, &str> = TableDefinition::new("user_prefs");
const USER_SESSION_STATE_TABLE: TableDefinition<&str, &str> =
    TableDefinition::new("user_session_state");
const USER_CURSORS_TABLE: TableDefinition<&str, u64> = TableDefinition::new("user_cursors");
const USER_E2EE_KEYS_TABLE: TableDefinition<&str, &str> = TableDefinition::new("user_e2ee_keys");
const USER_MANAGED_KEYS_TABLE: TableDefinition<&str, &str> =
    TableDefinition::new("user_managed_keys");
const PCE1_MIN_BYTES: usize = 60;

pub const ACCOUNT_TRASH_RETENTION_DAYS: i64 = 30;
pub const ACCOUNT_TRASH_RETENTION_MS: i64 = ACCOUNT_TRASH_RETENTION_DAYS * 24 * 60 * 60 * 1000;
const MAX_TOKENS_PER_USER_PRUNE: usize = 64;

#[derive(Debug, Error)]
pub enum DbError {
    #[error("{0}")]
    Validation(String),
    #[error("registration is disabled on this server")]
    RegistrationClosed,
    #[error("username `{0}` is already registered")]
    UsernameTaken(String),
    #[error("email `{0}` is already registered")]
    EmailTaken(String),
    #[error("account is in server trash and scheduled for permanent deletion")]
    AccountInTrash,
    #[error("email `{0}` belongs to an account in server trash")]
    EmailInTrash(String),
    #[error("username `{0}` belongs to an account in server trash")]
    UsernameInTrash(String),
    #[error("trashed account `{0}` has expired and was permanently deleted")]
    TrashedUserExpired(String),
    #[error("invalid email or password")]
    InvalidCredentials,
    #[error("current password is incorrect")]
    IncorrectCurrentPassword,
    #[error("password reset required on next login")]
    PasswordResetRequired,
    #[error("temporary password verified; choose a new password")]
    PasswordChangeRequired,
    #[error("session token is missing, expired, or revoked")]
    Unauthorized,
    #[error("user `{0}` was not found")]
    UserNotFound(String),
    #[error(
        "notebook `{title}` payload ({actual_bytes} bytes) exceeds server limit ({limit_bytes} bytes)"
    )]
    PayloadTooLarge {
        title: String,
        actual_bytes: usize,
        limit_bytes: usize,
    },
    #[error("encryption is active for this account; encrypted payload required")]
    E2eeRequired,
    #[error("end-to-end encrypted account does not support server-managed recovery")]
    ManagedRecoveryUnavailable,
    #[error("server master key mismatch: {0}")]
    MasterKeyMismatch(String),
    #[error("database failure: {0}")]
    Storage(String),
}

impl From<ProtocolError> for DbError {
    fn from(err: ProtocolError) -> Self {
        Self::Validation(err.to_string())
    }
}

#[derive(Clone, Copy, Debug)]
pub struct TokenTtls {
    pub access_ttl_ms: i64,
    pub refresh_ttl_ms: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct UserRow {
    user_id: String,
    #[serde(default)]
    email: Option<String>,
    #[serde(default)]
    email_lower: Option<String>,
    username: String,
    username_lower: String,
    display_name: String,
    password_hash: String,
    created_at_ms: i64,
    updated_at_ms: i64,
    #[serde(default)]
    must_change_password: bool,
    #[serde(default)]
    e2ee_state: E2eeAccountState,
    #[serde(default)]
    encryption_mode: AccountEncryptionMode,
}

impl UserRow {
    fn effective_encryption_mode(&self) -> AccountEncryptionMode {
        match self.encryption_mode {
            AccountEncryptionMode::Unencrypted
                if !matches!(self.e2ee_state, E2eeAccountState::LegacyPlaintext) =>
            {
                AccountEncryptionMode::EndToEnd
            }
            mode => mode,
        }
    }

    fn to_profile(&self) -> UserProfile {
        UserProfile {
            user_id: self.user_id.clone(),
            email: self.email.clone(),
            username: self.username.clone(),
            display_name: self.display_name.clone(),
            created_at_ms: self.created_at_ms,
            must_change_password: self.must_change_password,
            e2ee_state: self.e2ee_state,
            encryption_mode: self.effective_encryption_mode(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct StoredManagedKeyRow {
    key_epoch: u32,
    account_tag_hex: String,
    wrapped_dek_b64: String,
    master_key_fp_hex: String,
    #[serde(default)]
    updated_at_ms: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct AccessTokenRow {
    token_hash: String,
    user_id: String,
    created_at_ms: i64,
    expires_at_ms: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct RefreshTokenRow {
    token_hash: String,
    user_id: String,
    device_name: String,
    created_at_ms: i64,
    expires_at_ms: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct StoredNotebookRow {
    notebook_id: String,
    user_id: String,
    version: u64,
    cursor: u64,
    deleted: bool,
    updated_at_ms: i64,
    #[serde(default)]
    deleted_at_ms: Option<i64>,
    title: String,
    content_hash: String,
    #[serde(default)]
    body_hash: String,
    #[serde(default)]
    meta_hash: String,
    #[serde(default)]
    meta_updated_at_ms: i64,
    #[serde(default)]
    encrypted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ciphertext_sha256: Option<String>,
    /// Legacy inline JSON payload (pre-binary storage); new rows keep payloads in `NOTEBOOK_BLOBS_TABLE`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ncraft_json: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct StoredFolderRow {
    folder_id: String,
    user_id: String,
    #[serde(default)]
    path: String,
    #[serde(default)]
    color_hex: Option<String>,
    version: u64,
    cursor: u64,
    deleted: bool,
    updated_at_ms: i64,
    #[serde(default)]
    deleted_at_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    encrypted_payload_b64: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ciphertext_sha256: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct StoredPrefsRow {
    version: u64,
    updated_at_ms: i64,
    content_hash: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    prefs: Option<UserStudioConfig>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    encrypted_prefs_b64: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ciphertext_sha256: Option<String>,
}

/// Optional per-user logical session state synced exclusively between devices that opted into
/// `Sync session state`. Stores only logical notebook/view data (never desktop window metadata).
#[derive(Clone, Debug, Serialize, Deserialize)]
struct StoredSessionStateRow {
    version: u64,
    updated_at_ms: i64,
    content_hash: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    state: Option<LogicalSessionState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    encrypted_state_b64: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ciphertext_sha256: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct TrashedUserRow {
    user: UserRow,
    deleted_at_ms: i64,
    expires_at_ms: i64,
}

fn is_trashed_user_expired(row: &TrashedUserRow, now_ms: i64) -> bool {
    now_ms >= row.expires_at_ms
        || now_ms.saturating_sub(row.deleted_at_ms) >= ACCOUNT_TRASH_RETENTION_MS
}

fn format_account_label(email: Option<&str>, username: &str) -> String {
    match email {
        Some(email) if !email.trim().is_empty() => email.to_string(),
        _ => format!("@{username}"),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DbStats {
    pub user_count: usize,
    pub trashed_user_count: usize,
    pub active_notebook_count: usize,
    pub deleted_tombstone_count: usize,
    pub active_session_count: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserSummary {
    pub user_id: String,
    pub email: Option<String>,
    pub username: String,
    pub display_name: String,
    pub notebook_count: usize,
    pub created_at_ms: i64,
    pub must_change_password: bool,
    pub encryption_mode: AccountEncryptionMode,
}

/// Summary of a user account currently held in the 30-day server Trash.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrashedUserSummary {
    pub user_id: String,
    pub email: Option<String>,
    pub username: String,
    pub display_name: String,
    pub notebook_count: usize,
    pub created_at_ms: i64,
    pub deleted_at_ms: i64,
    pub expires_at_ms: i64,
}

impl TrashedUserSummary {
    pub fn account_label(&self) -> String {
        format_account_label(self.email.as_deref(), &self.username)
    }
}

/// Summary returned after moving an account into the 30-day server Trash.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrashedUserActionSummary {
    pub user_id: String,
    pub username: String,
    pub email: Option<String>,
    pub display_name: String,
    pub notebook_count: usize,
    pub deleted_at_ms: i64,
    pub expires_at_ms: i64,
}

impl TrashedUserActionSummary {
    pub fn account_label(&self) -> String {
        format_account_label(self.email.as_deref(), &self.username)
    }
}

/// Summary returned after restoring a trashed user account back to active status.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RestoredUserSummary {
    pub user_id: String,
    pub username: String,
    pub email: Option<String>,
    pub display_name: String,
    pub restored_notebooks: usize,
}

impl RestoredUserSummary {
    pub fn account_label(&self) -> String {
        format_account_label(self.email.as_deref(), &self.username)
    }
}

/// Outcome returned when generating a one-time random temporary password for an account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PasswordResetOutcome {
    pub user_id: String,
    pub username: String,
    pub email: Option<String>,
    pub display_name: String,
    pub temporary_password: String,
    pub encryption_mode: AccountEncryptionMode,
}

impl PasswordResetOutcome {
    pub fn account_label(&self) -> String {
        format_account_label(self.email.as_deref(), &self.username)
    }
}

/// Summary returned after permanently deleting a user account and all of its synced data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeletedUserSummary {
    pub user_id: String,
    pub username: String,
    pub email: Option<String>,
    pub display_name: String,
    pub deleted_notebooks: usize,
}

impl DeletedUserSummary {
    pub fn account_label(&self) -> String {
        format_account_label(self.email.as_deref(), &self.username)
    }
}

#[derive(Clone)]
pub struct ServerDb {
    db: Arc<Database>,
    server_id: Arc<String>,
    master_key: Arc<ServerMasterKey>,
}

impl ServerDb {
    pub fn open(db_path: &Path) -> Result<Self, DbError> {
        let key_dir = db_path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let master_key = ServerMasterKey::load_or_init_in_dir(key_dir).map_err(DbError::Storage)?;
        Self::open_with_master_key(db_path, master_key)
    }

    pub fn open_with_master_key(
        db_path: &Path,
        master_key: ServerMasterKey,
    ) -> Result<Self, DbError> {
        let db = Database::create(db_path).map_err(|e| {
            DbError::Storage(format!("failed to open `{}`: {e}", db_path.display()))
        })?;
        let tx = db
            .begin_write()
            .map_err(|e| DbError::Storage(format!("failed to begin init transaction: {e}")))?;
        let server_id = {
            let mut meta = tx.open_table(SERVER_META_TABLE).map_err(map_table_err)?;
            let _ = tx.open_table(USERS_TABLE).map_err(map_table_err)?;
            let _ = tx.open_table(USERS_BY_NAME_TABLE).map_err(map_table_err)?;
            let _ = tx.open_table(USERS_BY_EMAIL_TABLE).map_err(map_table_err)?;
            let _ = tx.open_table(TRASHED_USERS_TABLE).map_err(map_table_err)?;
            let _ = tx.open_table(ACCESS_TOKENS_TABLE).map_err(map_table_err)?;
            let _ = tx.open_table(REFRESH_TOKENS_TABLE).map_err(map_table_err)?;
            let _ = tx.open_table(NOTEBOOKS_TABLE).map_err(map_table_err)?;
            let _ = tx.open_table(NOTEBOOK_BLOBS_TABLE).map_err(map_table_err)?;
            let _ = tx.open_table(FOLDERS_TABLE).map_err(map_table_err)?;
            let _ = tx.open_table(USER_PREFS_TABLE).map_err(map_table_err)?;
            let _ = tx
                .open_table(USER_SESSION_STATE_TABLE)
                .map_err(map_table_err)?;
            let _ = tx.open_table(USER_CURSORS_TABLE).map_err(map_table_err)?;
            let _ = tx.open_table(USER_E2EE_KEYS_TABLE).map_err(map_table_err)?;
            let managed_keys = tx
                .open_table(USER_MANAGED_KEYS_TABLE)
                .map_err(map_table_err)?;
            let has_managed_keys = managed_keys
                .iter()
                .map_err(map_storage_err)?
                .next()
                .is_some();
            drop(managed_keys);
            let recorded_fp = meta
                .get(MASTER_KEY_FP_META_KEY)
                .map_err(map_storage_err)?
                .map(|g| g.value().to_string());
            if let Some(recorded_fp) = recorded_fp {
                if has_managed_keys && recorded_fp != master_key.fingerprint_hex() {
                    return Err(DbError::MasterKeyMismatch(format!(
                        "configured master key fingerprint `{}` does not match existing database fingerprint `{recorded_fp}`; restore the original server_master.key or PAPERCRAFT_MASTER_KEY",
                        master_key.fingerprint_hex()
                    )));
                }
                if !has_managed_keys && recorded_fp != master_key.fingerprint_hex() {
                    meta.insert(MASTER_KEY_FP_META_KEY, master_key.fingerprint_hex())
                        .map_err(map_storage_err)?;
                }
            } else {
                meta.insert(MASTER_KEY_FP_META_KEY, master_key.fingerprint_hex())
                    .map_err(map_storage_err)?;
            }
            let existing = meta
                .get(SERVER_ID_META_KEY)
                .map_err(map_storage_err)?
                .and_then(|g| sanitize_server_id(g.value()));
            match existing {
                Some(id) => id,
                None => {
                    let generated = Uuid::new_v4().to_string();
                    meta.insert(SERVER_ID_META_KEY, generated.as_str())
                        .map_err(map_storage_err)?;
                    generated
                }
            }
        };
        tx.commit().map_err(map_commit_err)?;
        let server_db = Self {
            db: Arc::new(db),
            server_id: Arc::new(server_id),
            master_key: Arc::new(master_key),
        };
        let _ = server_db.cleanup_expired_trashed_users_at(now_unix_ms());
        Ok(server_db)
    }

    pub fn server_id(&self) -> &str {
        self.server_id.as_str()
    }

    pub fn master_key_fingerprint_hex(&self) -> &str {
        self.master_key.fingerprint_hex()
    }

    fn with_server_id(&self, mut auth: AuthResponse) -> AuthResponse {
        auth.server_id = Some(self.server_id.as_ref().clone());
        auth
    }

    pub fn register_user(
        &self,
        username_raw: &str,
        password: &str,
        display_name_raw: Option<&str>,
        device_name_raw: Option<&str>,
        registration_open: bool,
        ttls: TokenTtls,
    ) -> Result<AuthResponse, DbError> {
        self.register_user_with_email(
            None,
            username_raw,
            password,
            display_name_raw,
            device_name_raw,
            registration_open,
            ttls,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn register_user_with_email(
        &self,
        email_raw: Option<&str>,
        username_raw: &str,
        password: &str,
        display_name_raw: Option<&str>,
        device_name_raw: Option<&str>,
        registration_open: bool,
        ttls: TokenTtls,
    ) -> Result<AuthResponse, DbError> {
        self.register_user_with_email_and_mode(
            email_raw,
            username_raw,
            password,
            display_name_raw,
            device_name_raw,
            registration_open,
            ttls,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn register_user_with_email_and_mode(
        &self,
        email_raw: Option<&str>,
        username_raw: &str,
        password: &str,
        display_name_raw: Option<&str>,
        device_name_raw: Option<&str>,
        registration_open: bool,
        ttls: TokenTtls,
        requested_encryption_mode: Option<AccountEncryptionMode>,
    ) -> Result<AuthResponse, DbError> {
        if !registration_open {
            return Err(DbError::RegistrationClosed);
        }
        let email_pair = match email_raw.map(str::trim).filter(|s| !s.is_empty()) {
            Some(raw) => Some(normalize_email(raw)?),
            None if username_raw.contains('@') => Some(normalize_email(username_raw)?),
            None => None,
        };
        let explicit_username = username_raw.trim();
        let (base_username, require_unique_username) = match (&email_pair, explicit_username) {
            (Some((email_disp, _)), "") => (derive_username_from_email(email_disp), false),
            (Some((email_disp, _)), raw) if raw.contains('@') => {
                (derive_username_from_email(email_disp), false)
            }
            (_, raw) => {
                let (u, _) = normalize_username(raw)?;
                (u, true)
            }
        };
        validate_password(password)?;
        let fallback_display = email_pair
            .as_ref()
            .map_or(base_username.as_str(), |(e, _)| e.as_str());
        let display_name = sanitize_display_name(display_name_raw.unwrap_or(""), fallback_display);
        let device_name = sanitize_device_name(device_name_raw.unwrap_or(""));
        let password_hash = hash_password(password)?;

        let now = now_unix_ms();
        self.cleanup_expired_trashed_users_at(now)?;
        let user_id = Uuid::new_v4().to_string();

        let tx = self.db.begin_write().map_err(map_tx_err)?;
        let auth = {
            let mut by_email = tx.open_table(USERS_BY_EMAIL_TABLE).map_err(map_table_err)?;
            if let Some((ref email_disp, ref email_lower)) = email_pair
                && by_email
                    .get(email_lower.as_str())
                    .map_err(map_storage_err)?
                    .is_some()
            {
                return Err(DbError::EmailTaken(email_disp.clone()));
            }
            let trashed_table = tx.open_table(TRASHED_USERS_TABLE).map_err(map_table_err)?;
            let mut trashed_usernames = HashSet::new();
            for item in trashed_table.iter().map_err(map_storage_err)? {
                let (_, v) = item.map_err(map_storage_err)?;
                let trashed: TrashedUserRow = from_json(v.value())?;
                if is_trashed_user_expired(&trashed, now) {
                    continue;
                }
                if let Some((ref email_disp, ref email_lower)) = email_pair
                    && trashed.user.email_lower.as_deref() == Some(email_lower.as_str())
                {
                    return Err(DbError::EmailInTrash(email_disp.clone()));
                }
                trashed_usernames.insert(trashed.user.username_lower);
            }
            drop(trashed_table);

            let mut by_name = tx.open_table(USERS_BY_NAME_TABLE).map_err(map_table_err)?;
            let (username, username_lower) = allocate_unique_username(
                &by_name,
                &trashed_usernames,
                &base_username,
                &user_id,
                require_unique_username,
            )?;
            let init_server_managed =
                requested_encryption_mode == Some(AccountEncryptionMode::ServerManaged);
            let (e2ee_state, encryption_mode, initial_managed_pair) = if init_server_managed {
                let dek = AccountDek::generate()
                    .map_err(|err| DbError::Storage(format!("DEK generation failed: {err}")))?;
                let wrapped = seal_server_managed_dek(
                    self.master_key.as_bytes(),
                    self.server_id(),
                    &user_id,
                    1,
                    &dek,
                )
                .map_err(|err| DbError::Storage(format!("DEK wrap failed: {err}")))?;
                let managed_row = StoredManagedKeyRow {
                    key_epoch: 1,
                    account_tag_hex: bytes_to_hex(&compute_account_tag(&user_id)),
                    wrapped_dek_b64: BASE64_STD.encode(wrapped),
                    master_key_fp_hex: self.master_key.fingerprint_hex().to_string(),
                    updated_at_ms: now,
                };
                let b64 = encode_dek_b64(&dek).to_string();
                (
                    E2eeAccountState::Active,
                    AccountEncryptionMode::ServerManaged,
                    Some((managed_row, b64)),
                )
            } else {
                (
                    E2eeAccountState::LegacyPlaintext,
                    AccountEncryptionMode::Unencrypted,
                    None,
                )
            };

            let user_row = UserRow {
                user_id: user_id.clone(),
                email: email_pair.as_ref().map(|(e, _)| e.clone()),
                email_lower: email_pair.as_ref().map(|(_, l)| l.clone()),
                username,
                username_lower: username_lower.clone(),
                display_name,
                password_hash,
                created_at_ms: now,
                updated_at_ms: now,
                must_change_password: false,
                e2ee_state,
                encryption_mode,
            };

            let mut users = tx.open_table(USERS_TABLE).map_err(map_table_err)?;
            let mut cursors = tx.open_table(USER_CURSORS_TABLE).map_err(map_table_err)?;
            let mut access = tx.open_table(ACCESS_TOKENS_TABLE).map_err(map_table_err)?;
            let mut refresh = tx.open_table(REFRESH_TOKENS_TABLE).map_err(map_table_err)?;
            let mut managed_keys = tx
                .open_table(USER_MANAGED_KEYS_TABLE)
                .map_err(map_table_err)?;

            let encoded_user = to_json(&user_row)?;
            users
                .insert(user_id.as_str(), encoded_user.as_str())
                .map_err(map_storage_err)?;
            by_name
                .insert(username_lower.as_str(), user_id.as_str())
                .map_err(map_storage_err)?;
            if let Some(ref email_lower) = user_row.email_lower {
                by_email
                    .insert(email_lower.as_str(), user_id.as_str())
                    .map_err(map_storage_err)?;
            }
            cursors
                .insert(user_id.as_str(), 0u64)
                .map_err(map_storage_err)?;

            let managed_dek_b64 = if let Some((managed_row, b64)) = initial_managed_pair {
                let encoded_managed = to_json(&managed_row)?;
                managed_keys
                    .insert(user_id.as_str(), encoded_managed.as_str())
                    .map_err(map_storage_err)?;
                Some(b64)
            } else {
                None
            };

            let mut issued = issue_tokens(
                &user_row,
                &device_name,
                now,
                ttls,
                &mut access,
                &mut refresh,
            )?;
            issued.managed_dek_b64 = managed_dek_b64;
            issued
        };
        tx.commit().map_err(map_commit_err)?;
        Ok(self.with_server_id(auth))
    }

    pub fn check_email_exists(
        &self,
        email_raw: &str,
        registration_open: bool,
    ) -> Result<CheckEmailResponse, DbError> {
        let (_, email_lower) = normalize_email(email_raw)?;
        let now = now_unix_ms();
        let rx = self.db.begin_read().map_err(map_tx_err)?;
        let by_email = rx.open_table(USERS_BY_EMAIL_TABLE).map_err(map_table_err)?;
        let mut exists = by_email
            .get(email_lower.as_str())
            .map_err(map_storage_err)?
            .is_some();
        if !exists {
            let trashed = rx.open_table(TRASHED_USERS_TABLE).map_err(map_table_err)?;
            for item in trashed.iter().map_err(map_storage_err)? {
                let (_, v) = item.map_err(map_storage_err)?;
                let row: TrashedUserRow = from_json(v.value())?;
                if !is_trashed_user_expired(&row, now)
                    && row.user.email_lower.as_deref() == Some(email_lower.as_str())
                {
                    exists = true;
                    break;
                }
            }
        }
        Ok(CheckEmailResponse {
            exists,
            registration_open,
        })
    }

    pub fn change_email(
        &self,
        user_id: &str,
        current_password: &str,
        new_email_raw: &str,
    ) -> Result<UserProfile, DbError> {
        let (new_email, new_lower) = normalize_email(new_email_raw)?;
        let now = now_unix_ms();
        self.cleanup_expired_trashed_users_at(now)?;
        let tx = self.db.begin_write().map_err(map_tx_err)?;
        let profile = {
            let mut users = tx.open_table(USERS_TABLE).map_err(map_table_err)?;
            let mut by_email = tx.open_table(USERS_BY_EMAIL_TABLE).map_err(map_table_err)?;
            let trashed_table = tx.open_table(TRASHED_USERS_TABLE).map_err(map_table_err)?;
            let Some(user_guard) = users.get(user_id).map_err(map_storage_err)? else {
                return Err(DbError::Unauthorized);
            };
            let mut row: UserRow = from_json(user_guard.value())?;
            drop(user_guard);

            verify_password(current_password, &row.password_hash)
                .map_err(|_| DbError::IncorrectCurrentPassword)?;
            if row.email_lower.as_deref() == Some(new_lower.as_str()) {
                return Ok(row.to_profile());
            }
            if by_email
                .get(new_lower.as_str())
                .map_err(map_storage_err)?
                .is_some()
            {
                return Err(DbError::EmailTaken(new_email));
            }
            for item in trashed_table.iter().map_err(map_storage_err)? {
                let (_, v) = item.map_err(map_storage_err)?;
                let trashed: TrashedUserRow = from_json(v.value())?;
                if !is_trashed_user_expired(&trashed, now)
                    && trashed.user.email_lower.as_deref() == Some(new_lower.as_str())
                {
                    return Err(DbError::EmailInTrash(new_email));
                }
            }
            drop(trashed_table);
            if let Some(old_lower) = row.email_lower.take() {
                let _ = by_email
                    .remove(old_lower.as_str())
                    .map_err(map_storage_err)?;
            }
            by_email
                .insert(new_lower.as_str(), user_id)
                .map_err(map_storage_err)?;
            row.email = Some(new_email);
            row.email_lower = Some(new_lower);
            row.updated_at_ms = now;
            let encoded = to_json(&row)?;
            users
                .insert(user_id, encoded.as_str())
                .map_err(map_storage_err)?;
            row.to_profile()
        };
        tx.commit().map_err(map_commit_err)?;
        Ok(profile)
    }

    pub fn login_user(
        &self,
        identifier_raw: &str,
        password: &str,
        device_name_raw: Option<&str>,
        ttls: TokenTtls,
    ) -> Result<AuthResponse, DbError> {
        let (_, email_lower) = normalize_email(identifier_raw).map_err(|_| {
            DbError::Validation("Please enter a valid email address to sign in.".to_string())
        })?;
        if password.is_empty() || password.len() > papercraft_sync_protocol::MAX_PASSWORD_LEN {
            return Err(DbError::InvalidCredentials);
        }
        let device_name = sanitize_device_name(device_name_raw.unwrap_or(""));
        let now = now_unix_ms();

        let (active_user, trashed_match) = {
            let rx = self.db.begin_read().map_err(map_tx_err)?;
            let users = rx.open_table(USERS_TABLE).map_err(map_table_err)?;
            if let Some(user_id) = lookup_user_id_by_email(&rx, &email_lower)? {
                let row = users
                    .get(user_id.as_str())
                    .map_err(map_storage_err)?
                    .map(|g| from_json::<UserRow>(g.value()))
                    .transpose()?;
                (row, None)
            } else {
                let trashed = lookup_trashed_user_by_email(&rx, &email_lower)?;
                (None, trashed)
            }
        };

        let user_row = match active_user {
            Some(row) => row,
            None => {
                if let Some(trashed) = trashed_match {
                    if is_trashed_user_expired(&trashed, now) {
                        let _ = self.cleanup_expired_trashed_users_at(now);
                    } else if password_matches_user(&trashed.user, password) {
                        return Err(DbError::AccountInTrash);
                    }
                }
                return Err(DbError::InvalidCredentials);
            }
        };

        if user_row.must_change_password {
            let trimmed_pw = password.trim();
            let verified = verify_password(password, &user_row.password_hash).is_ok()
                || (!trimmed_pw.is_empty()
                    && trimmed_pw != password
                    && verify_password(trimmed_pw, &user_row.password_hash).is_ok());
            return if verified {
                Err(DbError::PasswordChangeRequired)
            } else {
                Err(DbError::PasswordResetRequired)
            };
        }

        verify_password(password, &user_row.password_hash)?;

        let tx = self.db.begin_write().map_err(map_tx_err)?;
        let auth = {
            let mut access = tx.open_table(ACCESS_TOKENS_TABLE).map_err(map_table_err)?;
            let mut refresh = tx.open_table(REFRESH_TOKENS_TABLE).map_err(map_table_err)?;
            let e2ee_keys = tx.open_table(USER_E2EE_KEYS_TABLE).map_err(map_table_err)?;
            let managed_keys = tx
                .open_table(USER_MANAGED_KEYS_TABLE)
                .map_err(map_table_err)?;
            prune_expired_tokens(&mut access, &mut refresh, &user_row.user_id, now)?;
            let mut issued = issue_tokens(
                &user_row,
                &device_name,
                now,
                ttls,
                &mut access,
                &mut refresh,
            )?;
            self.attach_auth_key_material(&user_row, &e2ee_keys, &managed_keys, &mut issued)?;
            issued
        };
        tx.commit().map_err(map_commit_err)?;
        Ok(self.with_server_id(auth))
    }

    pub fn complete_password_reset(
        &self,
        identifier_raw: &str,
        recovery_code: &str,
        new_password: &str,
        device_name_raw: Option<&str>,
        ttls: TokenTtls,
    ) -> Result<AuthResponse, DbError> {
        let (_, email_lower) = normalize_email(identifier_raw).map_err(|_| {
            DbError::Validation(
                "Please enter a valid email address to recover your account.".to_string(),
            )
        })?;
        validate_password(new_password)?;
        let code = recovery_code.trim();
        if code.is_empty() || code.len() > papercraft_sync_protocol::MAX_PASSWORD_LEN {
            return Err(DbError::Validation(
                "Please enter the temporary recovery code generated on the server.".to_string(),
            ));
        }
        let device_name = sanitize_device_name(device_name_raw.unwrap_or(""));
        let now = now_unix_ms();

        let (active_user, trashed_match) = {
            let rx = self.db.begin_read().map_err(map_tx_err)?;
            let users = rx.open_table(USERS_TABLE).map_err(map_table_err)?;
            if let Some(user_id) = lookup_user_id_by_email(&rx, &email_lower)? {
                let row = users
                    .get(user_id.as_str())
                    .map_err(map_storage_err)?
                    .map(|g| from_json::<UserRow>(g.value()))
                    .transpose()?;
                (row, None)
            } else {
                let trashed = lookup_trashed_user_by_email(&rx, &email_lower)?;
                (None, trashed)
            }
        };

        let user_row = match active_user {
            Some(row) => row,
            None => {
                if let Some(trashed) = trashed_match {
                    if is_trashed_user_expired(&trashed, now) {
                        let _ = self.cleanup_expired_trashed_users_at(now);
                    } else if trashed.user.must_change_password
                        && verify_password(code, &trashed.user.password_hash).is_ok()
                    {
                        return Err(DbError::AccountInTrash);
                    }
                }
                return Err(DbError::InvalidCredentials);
            }
        };

        if !user_row.must_change_password {
            return Err(DbError::Validation(
                "This account does not have a pending password reset. Sign in with your regular password instead."
                    .to_string(),
            ));
        }

        verify_password(code, &user_row.password_hash).map_err(|_| {
            DbError::Validation(
                "Invalid recovery code. Check the code generated on the server and try again."
                    .to_string(),
            )
        })?;

        if new_password == code {
            return Err(DbError::Validation(
                "New password must be different from the temporary recovery code.".to_string(),
            ));
        }

        let new_hash = hash_password(new_password)?;
        let now = now_unix_ms();

        let tx = self.db.begin_write().map_err(map_tx_err)?;
        let auth = {
            let mut users = tx.open_table(USERS_TABLE).map_err(map_table_err)?;
            let mut access = tx.open_table(ACCESS_TOKENS_TABLE).map_err(map_table_err)?;
            let mut refresh = tx.open_table(REFRESH_TOKENS_TABLE).map_err(map_table_err)?;

            let Some(row_guard) = users
                .get(user_row.user_id.as_str())
                .map_err(map_storage_err)?
            else {
                return Err(DbError::InvalidCredentials);
            };
            let mut row: UserRow = from_json(row_guard.value())?;
            drop(row_guard);
            if !row.must_change_password {
                return Err(DbError::Validation(
                    "This account no longer has a pending password reset.".to_string(),
                ));
            }
            row.password_hash = new_hash;
            row.must_change_password = false;
            row.updated_at_ms = now;
            let encoded = to_json(&row)?;
            users
                .insert(row.user_id.as_str(), encoded.as_str())
                .map_err(map_storage_err)?;

            let e2ee_keys = tx.open_table(USER_E2EE_KEYS_TABLE).map_err(map_table_err)?;
            let managed_keys = tx
                .open_table(USER_MANAGED_KEYS_TABLE)
                .map_err(map_table_err)?;
            revoke_all_user_tokens(&mut access, &mut refresh, &row.user_id)?;
            let mut issued =
                issue_tokens(&row, &device_name, now, ttls, &mut access, &mut refresh)?;
            self.attach_auth_key_material(&row, &e2ee_keys, &managed_keys, &mut issued)?;
            issued
        };
        tx.commit().map_err(map_commit_err)?;
        Ok(self.with_server_id(auth))
    }

    pub fn update_profile(
        &self,
        user_id: &str,
        new_username_raw: Option<&str>,
        new_display_name_raw: Option<&str>,
    ) -> Result<UserProfile, DbError> {
        if new_username_raw.is_none() && new_display_name_raw.is_none() {
            return Err(DbError::Validation(
                "No profile changes were provided.".to_string(),
            ));
        }
        let parsed_username = match new_username_raw {
            Some(raw) => Some(normalize_username(raw)?),
            None => None,
        };
        let now = now_unix_ms();
        self.cleanup_expired_trashed_users_at(now)?;

        let tx = self.db.begin_write().map_err(map_tx_err)?;
        let profile = {
            let mut users = tx.open_table(USERS_TABLE).map_err(map_table_err)?;
            let mut by_name = tx.open_table(USERS_BY_NAME_TABLE).map_err(map_table_err)?;
            let trashed_table = tx.open_table(TRASHED_USERS_TABLE).map_err(map_table_err)?;
            let Some(user_guard) = users.get(user_id).map_err(map_storage_err)? else {
                return Err(DbError::Unauthorized);
            };
            let mut row: UserRow = from_json(user_guard.value())?;
            drop(user_guard);

            if let Some((clean_u, new_lower)) = parsed_username {
                if new_lower != row.username_lower {
                    if by_name
                        .get(new_lower.as_str())
                        .map_err(map_storage_err)?
                        .is_some()
                    {
                        return Err(DbError::UsernameTaken(clean_u));
                    }
                    for item in trashed_table.iter().map_err(map_storage_err)? {
                        let (_, v) = item.map_err(map_storage_err)?;
                        let trashed: TrashedUserRow = from_json(v.value())?;
                        if !is_trashed_user_expired(&trashed, now)
                            && trashed.user.username_lower == new_lower
                        {
                            return Err(DbError::UsernameInTrash(clean_u));
                        }
                    }
                    let _ = by_name
                        .remove(row.username_lower.as_str())
                        .map_err(map_storage_err)?;
                    by_name
                        .insert(new_lower.as_str(), user_id)
                        .map_err(map_storage_err)?;
                }
                row.username = clean_u;
                row.username_lower = new_lower;
            }
            drop(trashed_table);

            if let Some(raw_display) = new_display_name_raw {
                row.display_name = sanitize_display_name(raw_display, &row.username);
            }

            row.updated_at_ms = now;
            let encoded = to_json(&row)?;
            users
                .insert(user_id, encoded.as_str())
                .map_err(map_storage_err)?;
            row.to_profile()
        };
        tx.commit().map_err(map_commit_err)?;
        Ok(profile)
    }

    pub fn change_password(
        &self,
        user_id: &str,
        current_password: &str,
        new_password: &str,
    ) -> Result<UserProfile, DbError> {
        self.change_password_with_bundle(user_id, current_password, new_password, None)
    }

    pub fn change_password_with_bundle(
        &self,
        user_id: &str,
        current_password: &str,
        new_password: &str,
        updated_key_bundle: Option<E2eeKeyBundle>,
    ) -> Result<UserProfile, DbError> {
        validate_password(new_password)?;
        if current_password.is_empty()
            || current_password.len() > papercraft_sync_protocol::MAX_PASSWORD_LEN
        {
            return Err(DbError::IncorrectCurrentPassword);
        }

        let current_hash = {
            let rx = self.db.begin_read().map_err(map_tx_err)?;
            let users = rx.open_table(USERS_TABLE).map_err(map_table_err)?;
            let Some(user_guard) = users.get(user_id).map_err(map_storage_err)? else {
                return Err(DbError::Unauthorized);
            };
            let row: UserRow = from_json(user_guard.value())?;
            row.password_hash
        };

        verify_password(current_password, &current_hash)
            .map_err(|_| DbError::IncorrectCurrentPassword)?;
        if new_password == current_password {
            return Err(DbError::Validation(
                "New password must be different from your current password.".to_string(),
            ));
        }

        if let Some(ref bundle) = updated_key_bundle {
            bundle.validate()?;
        }

        let new_hash = hash_password(new_password)?;
        let now = now_unix_ms();

        let tx = self.db.begin_write().map_err(map_tx_err)?;
        let profile = {
            let mut users = tx.open_table(USERS_TABLE).map_err(map_table_err)?;
            let mut e2ee_keys = tx.open_table(USER_E2EE_KEYS_TABLE).map_err(map_table_err)?;
            let Some(user_guard) = users.get(user_id).map_err(map_storage_err)? else {
                return Err(DbError::Unauthorized);
            };
            let mut row: UserRow = from_json(user_guard.value())?;
            drop(user_guard);

            let effective_mode = row.effective_encryption_mode();
            if effective_mode == AccountEncryptionMode::EndToEnd {
                let existing = load_user_e2ee_bundle_from_table(&e2ee_keys, user_id)?;
                let Some(next_bundle) = updated_key_bundle else {
                    return Err(DbError::E2eeRequired);
                };
                if let Some(cur) = existing
                    && (cur.account_tag_hex != next_bundle.account_tag_hex
                        || cur.key_epoch != next_bundle.key_epoch)
                {
                    return Err(DbError::Validation(
                        "Re-wrapped key bundle does not match this account's encryption key."
                            .to_string(),
                    ));
                }
                let encoded_bundle = to_json(&next_bundle)?;
                e2ee_keys
                    .insert(user_id, encoded_bundle.as_str())
                    .map_err(map_storage_err)?;
            } else if effective_mode == AccountEncryptionMode::Unencrypted
                && let Some(next_bundle) = updated_key_bundle
            {
                let encoded_bundle = to_json(&next_bundle)?;
                e2ee_keys
                    .insert(user_id, encoded_bundle.as_str())
                    .map_err(map_storage_err)?;
            }

            row.password_hash = new_hash;
            row.must_change_password = false;
            row.updated_at_ms = now;
            let encoded = to_json(&row)?;
            users
                .insert(user_id, encoded.as_str())
                .map_err(map_storage_err)?;
            row.to_profile()
        };
        tx.commit().map_err(map_commit_err)?;
        Ok(profile)
    }

    pub fn get_e2ee_bundle(&self, user_id: &str) -> Result<E2eeBundleResponse, DbError> {
        let rx = self.db.begin_read().map_err(map_tx_err)?;
        let users = rx.open_table(USERS_TABLE).map_err(map_table_err)?;
        let Some(user_guard) = users.get(user_id).map_err(map_storage_err)? else {
            return Err(DbError::Unauthorized);
        };
        let row: UserRow = from_json(user_guard.value())?;
        let e2ee_keys = rx.open_table(USER_E2EE_KEYS_TABLE).map_err(map_table_err)?;
        let managed_keys = rx
            .open_table(USER_MANAGED_KEYS_TABLE)
            .map_err(map_table_err)?;
        let effective_mode = row.effective_encryption_mode();
        let bundle = if effective_mode == AccountEncryptionMode::EndToEnd {
            load_user_e2ee_bundle_from_table(&e2ee_keys, user_id)?
        } else {
            None
        };
        let managed_dek_b64 = if effective_mode == AccountEncryptionMode::ServerManaged {
            self.load_and_unwrap_managed_dek_b64(&managed_keys, user_id)?
        } else {
            None
        };
        Ok(E2eeBundleResponse {
            e2ee_state: row.e2ee_state,
            encryption_mode: effective_mode,
            bundle,
            managed_dek_b64,
        })
    }

    /// Enables or idempotently resumes `ServerManaged` (Standard Encryption) for a synced account.
    /// Strictly rejects `EndToEnd` accounts so server-side key recovery can never be enabled on them.
    pub fn enable_managed_encryption(&self, user_id: &str) -> Result<E2eeBundleResponse, DbError> {
        let now = now_unix_ms();
        let tx = self.db.begin_write().map_err(map_tx_err)?;
        let resp = {
            let mut meta = tx.open_table(SERVER_META_TABLE).map_err(map_table_err)?;
            let mut users = tx.open_table(USERS_TABLE).map_err(map_table_err)?;
            let mut managed_keys = tx
                .open_table(USER_MANAGED_KEYS_TABLE)
                .map_err(map_table_err)?;
            let notebooks = tx.open_table(NOTEBOOKS_TABLE).map_err(map_table_err)?;
            let folders = tx.open_table(FOLDERS_TABLE).map_err(map_table_err)?;
            let prefs = tx.open_table(USER_PREFS_TABLE).map_err(map_table_err)?;

            let Some(user_guard) = users.get(user_id).map_err(map_storage_err)? else {
                return Err(DbError::Unauthorized);
            };
            let mut user_row: UserRow = from_json(user_guard.value())?;
            drop(user_guard);

            let effective_mode = user_row.effective_encryption_mode();
            if effective_mode == AccountEncryptionMode::EndToEnd {
                return Err(DbError::ManagedRecoveryUnavailable);
            }
            if effective_mode == AccountEncryptionMode::ServerManaged
                && let Some(existing_b64) =
                    self.load_and_unwrap_managed_dek_b64(&managed_keys, user_id)?
            {
                return Ok(E2eeBundleResponse {
                    e2ee_state: user_row.e2ee_state,
                    encryption_mode: AccountEncryptionMode::ServerManaged,
                    bundle: None,
                    managed_dek_b64: Some(existing_b64),
                });
            }

            let dek = AccountDek::generate()
                .map_err(|err| DbError::Storage(format!("DEK generation failed: {err}")))?;
            let wrapped = seal_server_managed_dek(
                self.master_key.as_bytes(),
                self.server_id(),
                user_id,
                1,
                &dek,
            )
            .map_err(|err| DbError::Storage(format!("DEK wrap failed: {err}")))?;
            let managed_row = StoredManagedKeyRow {
                key_epoch: 1,
                account_tag_hex: bytes_to_hex(&compute_account_tag(user_id)),
                wrapped_dek_b64: BASE64_STD.encode(wrapped),
                master_key_fp_hex: self.master_key.fingerprint_hex().to_string(),
                updated_at_ms: now,
            };
            let encoded_managed = to_json(&managed_row)?;
            managed_keys
                .insert(user_id, encoded_managed.as_str())
                .map_err(map_storage_err)?;
            meta.insert(MASTER_KEY_FP_META_KEY, self.master_key.fingerprint_hex())
                .map_err(map_storage_err)?;

            let has_plaintext = user_has_plaintext_records(user_id, &notebooks, &folders, &prefs)?;
            user_row.encryption_mode = AccountEncryptionMode::ServerManaged;
            user_row.e2ee_state = if has_plaintext {
                E2eeAccountState::Upgrading
            } else {
                E2eeAccountState::Active
            };
            user_row.updated_at_ms = now;
            let encoded_user = to_json(&user_row)?;
            users
                .insert(user_id, encoded_user.as_str())
                .map_err(map_storage_err)?;

            E2eeBundleResponse {
                e2ee_state: user_row.e2ee_state,
                encryption_mode: AccountEncryptionMode::ServerManaged,
                bundle: None,
                managed_dek_b64: Some(encode_dek_b64(&dek).to_string()),
            }
        };
        tx.commit().map_err(map_commit_err)?;
        Ok(resp)
    }

    /// Atomically upgrades a `ServerManaged` account to `EndToEnd` (Zero-Knowledge) after
    /// verifying `current_password`, saving the client-wrapped `bundle`, and deleting the
    /// server-wrapped DEK from `USER_MANAGED_KEYS_TABLE` without re-encrypting notebooks.
    pub fn upgrade_managed_to_e2ee(
        &self,
        user_id: &str,
        current_password: &str,
        mut bundle: E2eeKeyBundle,
    ) -> Result<E2eeBundleResponse, DbError> {
        bundle.validate()?;
        let expected_tag = compute_account_tag(user_id);
        if bundle.account_tag_hex != bytes_to_hex(&expected_tag) {
            return Err(DbError::Validation(
                "E2EE key bundle account tag does not match authenticated user.".to_string(),
            ));
        }
        if current_password.is_empty()
            || current_password.len() > papercraft_sync_protocol::MAX_PASSWORD_LEN
        {
            return Err(DbError::IncorrectCurrentPassword);
        }

        let current_hash = {
            let rx = self.db.begin_read().map_err(map_tx_err)?;
            let users = rx.open_table(USERS_TABLE).map_err(map_table_err)?;
            let Some(user_guard) = users.get(user_id).map_err(map_storage_err)? else {
                return Err(DbError::Unauthorized);
            };
            let row: UserRow = from_json(user_guard.value())?;
            row.password_hash
        };
        verify_password(current_password, &current_hash)
            .map_err(|_| DbError::IncorrectCurrentPassword)?;

        let now = now_unix_ms();
        bundle.updated_at_ms = now;

        let tx = self.db.begin_write().map_err(map_tx_err)?;
        let resp = {
            let mut users = tx.open_table(USERS_TABLE).map_err(map_table_err)?;
            let mut e2ee_keys = tx.open_table(USER_E2EE_KEYS_TABLE).map_err(map_table_err)?;
            let mut managed_keys = tx
                .open_table(USER_MANAGED_KEYS_TABLE)
                .map_err(map_table_err)?;

            let Some(user_guard) = users.get(user_id).map_err(map_storage_err)? else {
                return Err(DbError::Unauthorized);
            };
            let mut user_row: UserRow = from_json(user_guard.value())?;
            drop(user_guard);

            if user_row.effective_encryption_mode() != AccountEncryptionMode::ServerManaged {
                return Err(DbError::Validation(
                    "Only accounts using Standard Encryption can upgrade to Maximum Privacy (E2EE)."
                        .to_string(),
                ));
            }
            let Some(managed_row) = load_managed_key_row(&managed_keys, user_id)? else {
                return Err(DbError::Storage(
                    "Missing server-managed key metadata during upgrade.".to_string(),
                ));
            };
            if managed_row.key_epoch != bundle.key_epoch
                || managed_row.account_tag_hex != bundle.account_tag_hex
            {
                return Err(DbError::Validation(
                    "E2EE key bundle epoch or account tag does not match the account's active DEK."
                        .to_string(),
                ));
            }

            let encoded_bundle = to_json(&bundle)?;
            e2ee_keys
                .insert(user_id, encoded_bundle.as_str())
                .map_err(map_storage_err)?;
            let _ = managed_keys.remove(user_id).map_err(map_storage_err)?;

            user_row.encryption_mode = AccountEncryptionMode::EndToEnd;
            user_row.updated_at_ms = now;
            let encoded_user = to_json(&user_row)?;
            users
                .insert(user_id, encoded_user.as_str())
                .map_err(map_storage_err)?;

            E2eeBundleResponse {
                e2ee_state: user_row.e2ee_state,
                encryption_mode: AccountEncryptionMode::EndToEnd,
                bundle: Some(bundle),
                managed_dek_b64: None,
            }
        };
        tx.commit().map_err(map_commit_err)?;
        Ok(resp)
    }

    pub fn upsert_e2ee_bundle(
        &self,
        user_id: &str,
        mut bundle: E2eeKeyBundle,
    ) -> Result<E2eeBundleResponse, DbError> {
        bundle.validate()?;
        let expected_tag = compute_account_tag(user_id);
        if bundle.account_tag_hex != bytes_to_hex(&expected_tag) {
            return Err(DbError::Validation(
                "E2EE key bundle account tag does not match authenticated user.".to_string(),
            ));
        }
        bundle.updated_at_ms = now_unix_ms();

        let tx = self.db.begin_write().map_err(map_tx_err)?;
        let resp = {
            let mut users = tx.open_table(USERS_TABLE).map_err(map_table_err)?;
            let mut e2ee_keys = tx.open_table(USER_E2EE_KEYS_TABLE).map_err(map_table_err)?;
            let notebooks = tx.open_table(NOTEBOOKS_TABLE).map_err(map_table_err)?;
            let folders = tx.open_table(FOLDERS_TABLE).map_err(map_table_err)?;
            let prefs = tx.open_table(USER_PREFS_TABLE).map_err(map_table_err)?;

            let Some(user_guard) = users.get(user_id).map_err(map_storage_err)? else {
                return Err(DbError::Unauthorized);
            };
            let mut user_row: UserRow = from_json(user_guard.value())?;
            drop(user_guard);

            if user_row.effective_encryption_mode() == AccountEncryptionMode::ServerManaged {
                return Err(DbError::Validation(
                    "Confirm your current password via the upgrade flow to switch from Standard Encryption to Maximum Privacy (E2EE)."
                        .to_string(),
                ));
            }

            if let Some(existing) = load_user_e2ee_bundle_from_table(&e2ee_keys, user_id)?
                && (existing.account_tag_hex != bundle.account_tag_hex
                    || existing.key_epoch != bundle.key_epoch)
            {
                return Err(DbError::Validation(
                    "Cannot replace an existing E2EE key bundle with a different key epoch or tag."
                        .to_string(),
                ));
            }

            let encoded_bundle = to_json(&bundle)?;
            e2ee_keys
                .insert(user_id, encoded_bundle.as_str())
                .map_err(map_storage_err)?;

            if user_row.e2ee_state == E2eeAccountState::LegacyPlaintext {
                let has_plaintext =
                    user_has_plaintext_records(user_id, &notebooks, &folders, &prefs)?;
                user_row.encryption_mode = AccountEncryptionMode::EndToEnd;
                user_row.e2ee_state = if has_plaintext {
                    E2eeAccountState::Upgrading
                } else {
                    E2eeAccountState::Active
                };
                user_row.updated_at_ms = now_unix_ms();
                let encoded_user = to_json(&user_row)?;
                users
                    .insert(user_id, encoded_user.as_str())
                    .map_err(map_storage_err)?;
            }

            E2eeBundleResponse {
                e2ee_state: user_row.e2ee_state,
                encryption_mode: user_row.effective_encryption_mode(),
                bundle: Some(bundle),
                managed_dek_b64: None,
            }
        };
        tx.commit().map_err(map_commit_err)?;
        Ok(resp)
    }

    pub fn finalize_e2ee_upgrade(
        &self,
        user_id: &str,
        key_epoch: u32,
    ) -> Result<FinalizeE2eeUpgradeResponse, DbError> {
        let tx = self.db.begin_write().map_err(map_tx_err)?;
        let resp = {
            let mut users = tx.open_table(USERS_TABLE).map_err(map_table_err)?;
            let e2ee_keys = tx.open_table(USER_E2EE_KEYS_TABLE).map_err(map_table_err)?;
            let managed_keys = tx
                .open_table(USER_MANAGED_KEYS_TABLE)
                .map_err(map_table_err)?;
            let mut notebooks = tx.open_table(NOTEBOOKS_TABLE).map_err(map_table_err)?;
            let mut folders = tx.open_table(FOLDERS_TABLE).map_err(map_table_err)?;
            let prefs = tx.open_table(USER_PREFS_TABLE).map_err(map_table_err)?;
            let mut session_states = tx
                .open_table(USER_SESSION_STATE_TABLE)
                .map_err(map_table_err)?;
            let cursors = tx.open_table(USER_CURSORS_TABLE).map_err(map_table_err)?;

            let Some(user_guard) = users.get(user_id).map_err(map_storage_err)? else {
                return Err(DbError::Unauthorized);
            };
            let mut user_row: UserRow = from_json(user_guard.value())?;
            drop(user_guard);

            let stored_epoch = match user_row.effective_encryption_mode() {
                AccountEncryptionMode::EndToEnd => {
                    let Some(bundle) = load_user_e2ee_bundle_from_table(&e2ee_keys, user_id)?
                    else {
                        return Err(DbError::Validation(
                            "Register an E2EE key bundle before finalizing encryption upgrade."
                                .to_string(),
                        ));
                    };
                    bundle.key_epoch
                }
                AccountEncryptionMode::ServerManaged => {
                    let Some(managed) = load_managed_key_row(&managed_keys, user_id)? else {
                        return Err(DbError::Validation(
                            "Initialize server-managed encryption before finalizing upgrade."
                                .to_string(),
                        ));
                    };
                    managed.key_epoch
                }
                AccountEncryptionMode::Unencrypted => {
                    return Err(DbError::Validation(
                        "Enable encryption before finalizing upgrade.".to_string(),
                    ));
                }
            };
            if stored_epoch != key_epoch {
                return Err(DbError::Validation(
                    "Encryption key_epoch mismatch during upgrade finalization.".to_string(),
                ));
            }
            if user_has_plaintext_records(user_id, &notebooks, &folders, &prefs)? {
                return Err(DbError::Validation(
                    "Cannot finalize encryption upgrade while unencrypted server records remain."
                        .to_string(),
                ));
            }

            scrub_deleted_metadata_for_e2ee(user_id, &mut notebooks, &mut folders)?;
            scrub_plaintext_session_state_for_e2ee(user_id, &mut session_states)?;

            user_row.e2ee_state = E2eeAccountState::Active;
            user_row.updated_at_ms = now_unix_ms();
            let encoded_user = to_json(&user_row)?;
            users
                .insert(user_id, encoded_user.as_str())
                .map_err(map_storage_err)?;

            let server_cursor = cursors
                .get(user_id)
                .map_err(map_storage_err)?
                .map_or(0, |g| g.value());
            FinalizeE2eeUpgradeResponse {
                e2ee_state: E2eeAccountState::Active,
                server_cursor,
            }
        };
        tx.commit().map_err(map_commit_err)?;
        Ok(resp)
    }

    fn attach_auth_key_material(
        &self,
        user_row: &UserRow,
        e2ee_keys: &impl ReadableTable<&'static str, &'static str>,
        managed_keys: &impl ReadableTable<&'static str, &'static str>,
        issued: &mut AuthResponse,
    ) -> Result<(), DbError> {
        match user_row.effective_encryption_mode() {
            AccountEncryptionMode::EndToEnd => {
                issued.e2ee_key_bundle =
                    load_user_e2ee_bundle_from_table(e2ee_keys, &user_row.user_id)?;
                issued.managed_dek_b64 = None;
            }
            AccountEncryptionMode::ServerManaged => {
                issued.e2ee_key_bundle = None;
                issued.managed_dek_b64 =
                    self.load_and_unwrap_managed_dek_b64(managed_keys, &user_row.user_id)?;
            }
            AccountEncryptionMode::Unencrypted => {
                issued.e2ee_key_bundle = None;
                issued.managed_dek_b64 = None;
            }
        }
        Ok(())
    }

    fn load_and_unwrap_managed_dek_b64(
        &self,
        managed_keys: &impl ReadableTable<&'static str, &'static str>,
        user_id: &str,
    ) -> Result<Option<String>, DbError> {
        let Some(row) = load_managed_key_row(managed_keys, user_id)? else {
            return Ok(None);
        };
        if row.master_key_fp_hex != self.master_key.fingerprint_hex() {
            return Err(DbError::MasterKeyMismatch(format!(
                "managed key for user `{user_id}` was wrapped with master key fingerprint `{}` but server is using `{}`",
                row.master_key_fp_hex,
                self.master_key.fingerprint_hex()
            )));
        }
        let wrapped = BASE64_STD
            .decode(row.wrapped_dek_b64.as_bytes())
            .map_err(|_| {
                DbError::Storage("corrupted managed DEK base64 payload in database".to_string())
            })?;
        let dek = open_server_managed_dek(
            self.master_key.as_bytes(),
            self.server_id(),
            user_id,
            row.key_epoch,
            &wrapped,
        )
        .map_err(|err| DbError::Storage(format!("failed to unwrap server-managed DEK: {err}")))?;
        Ok(Some(encode_dek_b64(&dek).to_string()))
    }

    pub fn refresh_session(
        &self,
        refresh_token_raw: &str,
        ttls: TokenTtls,
    ) -> Result<AuthResponse, DbError> {
        let trimmed = refresh_token_raw.trim();
        if trimmed.is_empty() || trimmed.len() > 256 {
            return Err(DbError::Unauthorized);
        }
        let token_hash = sha256_hex(trimmed.as_bytes());
        let now = now_unix_ms();

        let tx = self.db.begin_write().map_err(map_tx_err)?;
        let auth = {
            let users = tx.open_table(USERS_TABLE).map_err(map_table_err)?;
            let mut access = tx.open_table(ACCESS_TOKENS_TABLE).map_err(map_table_err)?;
            let mut refresh = tx.open_table(REFRESH_TOKENS_TABLE).map_err(map_table_err)?;

            let old_row: RefreshTokenRow = {
                let removed = refresh
                    .remove(token_hash.as_str())
                    .map_err(map_storage_err)?;
                let Some(old_guard) = removed else {
                    return Err(DbError::Unauthorized);
                };
                from_json(old_guard.value())?
            };
            if old_row.expires_at_ms <= now {
                return Err(DbError::Unauthorized);
            }
            let Some(user_guard) = users
                .get(old_row.user_id.as_str())
                .map_err(map_storage_err)?
            else {
                return Err(DbError::Unauthorized);
            };
            let user_row: UserRow = from_json(user_guard.value())?;
            if user_row.must_change_password {
                return Err(DbError::Unauthorized);
            }
            let e2ee_keys = tx.open_table(USER_E2EE_KEYS_TABLE).map_err(map_table_err)?;
            let managed_keys = tx
                .open_table(USER_MANAGED_KEYS_TABLE)
                .map_err(map_table_err)?;
            prune_expired_tokens(&mut access, &mut refresh, &user_row.user_id, now)?;
            let mut issued = issue_tokens(
                &user_row,
                &old_row.device_name,
                now,
                ttls,
                &mut access,
                &mut refresh,
            )?;
            self.attach_auth_key_material(&user_row, &e2ee_keys, &managed_keys, &mut issued)?;
            issued
        };
        tx.commit().map_err(map_commit_err)?;
        Ok(self.with_server_id(auth))
    }

    pub fn logout(
        &self,
        access_token_raw: Option<&str>,
        refresh_token_raw: Option<&str>,
    ) -> Result<(), DbError> {
        let tx = self.db.begin_write().map_err(map_tx_err)?;
        {
            if let Some(tok) = access_token_raw.map(str::trim).filter(|s| !s.is_empty()) {
                let hash = sha256_hex(tok.as_bytes());
                let mut access = tx.open_table(ACCESS_TOKENS_TABLE).map_err(map_table_err)?;
                let _ = access.remove(hash.as_str()).map_err(map_storage_err)?;
            }
            if let Some(tok) = refresh_token_raw.map(str::trim).filter(|s| !s.is_empty()) {
                let hash = sha256_hex(tok.as_bytes());
                let mut refresh = tx.open_table(REFRESH_TOKENS_TABLE).map_err(map_table_err)?;
                let _ = refresh.remove(hash.as_str()).map_err(map_storage_err)?;
            }
        }
        tx.commit().map_err(map_commit_err)?;
        Ok(())
    }

    pub fn authenticate_access_token(&self, bearer_raw: &str) -> Result<UserProfile, DbError> {
        let trimmed = bearer_raw.trim();
        if trimmed.is_empty() || trimmed.len() > 256 {
            return Err(DbError::Unauthorized);
        }
        let token_hash = sha256_hex(trimmed.as_bytes());
        let now = now_unix_ms();

        let rx = self.db.begin_read().map_err(map_tx_err)?;
        let access = rx.open_table(ACCESS_TOKENS_TABLE).map_err(map_table_err)?;
        let Some(tok_guard) = access.get(token_hash.as_str()).map_err(map_storage_err)? else {
            return Err(DbError::Unauthorized);
        };
        let tok_row: AccessTokenRow = from_json(tok_guard.value())?;
        if tok_row.expires_at_ms <= now {
            return Err(DbError::Unauthorized);
        }
        let users = rx.open_table(USERS_TABLE).map_err(map_table_err)?;
        let Some(user_guard) = users
            .get(tok_row.user_id.as_str())
            .map_err(map_storage_err)?
        else {
            return Err(DbError::Unauthorized);
        };
        let user_row: UserRow = from_json(user_guard.value())?;
        if user_row.must_change_password {
            return Err(DbError::Unauthorized);
        }
        Ok(user_row.to_profile())
    }

    pub fn sync_watermark(&self, user_id: &str) -> Result<(u64, u64, u64), DbError> {
        let rx = self.db.begin_read().map_err(map_tx_err)?;
        let users = rx.open_table(USERS_TABLE).map_err(map_table_err)?;
        if users.get(user_id).map_err(map_storage_err)?.is_none() {
            return Err(DbError::Unauthorized);
        }
        let cursors = rx.open_table(USER_CURSORS_TABLE).map_err(map_table_err)?;
        let server_cursor = cursors
            .get(user_id)
            .map_err(map_storage_err)?
            .map_or(0, |g| g.value());
        let prefs_table = rx.open_table(USER_PREFS_TABLE).map_err(map_table_err)?;
        let prefs_version = match prefs_table.get(user_id).map_err(map_storage_err)? {
            Some(guard) => from_json::<StoredPrefsRow>(guard.value())?.version,
            None => 0,
        };
        let session_state_table = rx
            .open_table(USER_SESSION_STATE_TABLE)
            .map_err(map_table_err)?;
        let session_state_version =
            match session_state_table.get(user_id).map_err(map_storage_err)? {
                Some(guard) => from_json::<StoredSessionStateRow>(guard.value())?.version,
                None => 0,
            };
        Ok((server_cursor, prefs_version, session_state_version))
    }

    pub fn pull_changes(
        &self,
        user_id: &str,
        since_cursor: u64,
    ) -> Result<SyncPullResponse, DbError> {
        let rx = self.db.begin_read().map_err(map_tx_err)?;
        let users = rx.open_table(USERS_TABLE).map_err(map_table_err)?;
        let Some(user_guard) = users.get(user_id).map_err(map_storage_err)? else {
            return Err(DbError::Unauthorized);
        };
        let user_row: UserRow = from_json(user_guard.value())?;

        let cursors = rx.open_table(USER_CURSORS_TABLE).map_err(map_table_err)?;
        let server_cursor = cursors
            .get(user_id)
            .map_err(map_storage_err)?
            .map_or(0, |g| g.value());

        let notebooks_table = rx.open_table(NOTEBOOKS_TABLE).map_err(map_table_err)?;
        let blobs_table = rx.open_table(NOTEBOOK_BLOBS_TABLE).map_err(map_table_err)?;
        let prefix = user_notebook_prefix(user_id);
        let mut notebooks = Vec::new();
        for item in notebooks_table.iter().map_err(map_storage_err)? {
            let (k, v) = item.map_err(map_storage_err)?;
            if !k.value().starts_with(&prefix) {
                continue;
            }
            let row: StoredNotebookRow = from_json(v.value())?;
            if row.cursor <= since_cursor {
                continue;
            }
            // Initial full sync (`since_cursor == 0`) skips historical tombstones.
            if since_cursor == 0 && row.deleted {
                continue;
            }
            let blob = if row.deleted {
                None
            } else {
                blobs_table
                    .get(k.value())
                    .map_err(map_storage_err)?
                    .map(|g| g.value().to_vec())
            };
            notebooks.push(stored_row_to_remote(&row, blob.as_deref())?);
        }
        notebooks.sort_by_key(|r| r.cursor);

        let folders = load_pulled_folders(&rx, user_id, since_cursor)?;

        let prefs_table = rx.open_table(USER_PREFS_TABLE).map_err(map_table_err)?;
        let studio_prefs = match prefs_table.get(user_id).map_err(map_storage_err)? {
            Some(guard) => {
                let row: StoredPrefsRow = from_json(guard.value())?;
                Some(RemotePrefsRecord {
                    version: row.version,
                    updated_at_ms: row.updated_at_ms,
                    content_hash: row.content_hash,
                    prefs: row.prefs,
                    encrypted_prefs_b64: row.encrypted_prefs_b64,
                    ciphertext_sha256: row.ciphertext_sha256,
                })
            }
            None => None,
        };
        let session_state_table = rx
            .open_table(USER_SESSION_STATE_TABLE)
            .map_err(map_table_err)?;
        let session_state = match session_state_table.get(user_id).map_err(map_storage_err)? {
            Some(guard) => {
                let row: StoredSessionStateRow = from_json(guard.value())?;
                Some(RemoteSessionStateRecord {
                    version: row.version,
                    updated_at_ms: row.updated_at_ms,
                    content_hash: row.content_hash,
                    state: row.state,
                    encrypted_state_b64: row.encrypted_state_b64,
                    ciphertext_sha256: row.ciphertext_sha256,
                })
            }
            None => None,
        };
        let e2ee_keys = rx.open_table(USER_E2EE_KEYS_TABLE).map_err(map_table_err)?;
        let e2ee_key_bundle = load_user_e2ee_bundle_from_table(&e2ee_keys, user_id)?;

        Ok(SyncPullResponse {
            server_cursor,
            e2ee_state: user_row.e2ee_state,
            encryption_mode: user_row.effective_encryption_mode(),
            e2ee_key_bundle,
            user: user_row.to_profile(),
            notebooks,
            folders,
            studio_prefs,
            session_state,
        })
    }

    pub fn push_changes(
        &self,
        user_id: &str,
        req: SyncPushRequest,
        max_notebook_bytes: usize,
    ) -> Result<SyncPushResponse, DbError> {
        if req.changes.len() > MAX_PUSH_BATCH_SIZE {
            return Err(DbError::Validation(format!(
                "push batch exceeds maximum of {MAX_PUSH_BATCH_SIZE} notebooks"
            )));
        }
        if req.folders.len() > papercraft_doc::MAX_LIBRARY_FOLDERS {
            return Err(DbError::Validation(
                "folder push batch exceeds maximum library folder count".to_string(),
            ));
        }
        let e2ee_state = {
            let rx = self.db.begin_read().map_err(map_tx_err)?;
            let users = rx.open_table(USERS_TABLE).map_err(map_table_err)?;
            let Some(user_guard) = users.get(user_id).map_err(map_storage_err)? else {
                return Err(DbError::Unauthorized);
            };
            let row: UserRow = from_json(user_guard.value())?;
            row.e2ee_state
        };

        let mut seen_ids = HashSet::with_capacity(req.changes.len());
        let mut validated_changes = Vec::with_capacity(req.changes.len());
        for change in req.changes {
            let clean_id = validate_notebook_id(&change.notebook_id)?;
            if !seen_ids.insert(clean_id.clone()) {
                return Err(DbError::Validation(format!(
                    "duplicate notebook ID `{clean_id}` in push batch"
                )));
            }
            validated_changes.push(prepare_push_change(
                clean_id,
                change,
                max_notebook_bytes,
                e2ee_state,
            )?);
        }
        let mut seen_folders = HashSet::with_capacity(req.folders.len());
        let mut validated_folders = Vec::with_capacity(req.folders.len());
        for folder in req.folders {
            let clean_id = validate_folder_id(&folder.folder_id)?;
            if !seen_folders.insert(clean_id.clone()) {
                return Err(DbError::Validation(format!(
                    "duplicate folder ID `{clean_id}` in push batch"
                )));
            }
            validated_folders.push((clean_id, folder));
        }

        let now = now_unix_ms();
        let tx = self.db.begin_write().map_err(map_tx_err)?;
        let response = {
            let users = tx.open_table(USERS_TABLE).map_err(map_table_err)?;
            if users.get(user_id).map_err(map_storage_err)?.is_none() {
                return Err(DbError::Unauthorized);
            }
            let mut cursors = tx.open_table(USER_CURSORS_TABLE).map_err(map_table_err)?;
            let mut notebooks = tx.open_table(NOTEBOOKS_TABLE).map_err(map_table_err)?;
            let mut blobs = tx.open_table(NOTEBOOK_BLOBS_TABLE).map_err(map_table_err)?;
            let mut folders_table = tx.open_table(FOLDERS_TABLE).map_err(map_table_err)?;
            let mut prefs_table = tx.open_table(USER_PREFS_TABLE).map_err(map_table_err)?;
            let mut session_state_table = tx
                .open_table(USER_SESSION_STATE_TABLE)
                .map_err(map_table_err)?;

            let mut current_cursor = cursors
                .get(user_id)
                .map_err(map_storage_err)?
                .map_or(0, |g| g.value());
            let cursor_before_push = current_cursor;

            let mut accepted = Vec::new();
            let mut conflicts = Vec::new();

            for prepared in validated_changes {
                let key = notebook_key(user_id, &prepared.notebook_id);
                let existing = notebooks
                    .get(key.as_str())
                    .map_err(map_storage_err)?
                    .map(|g| from_json::<StoredNotebookRow>(g.value()))
                    .transpose()?;

                let mut ctx = PushWriteCtx {
                    user_id,
                    key: &key,
                    now,
                    max_notebook_bytes,
                    force_overwrite: req.force_overwrite,
                    current_cursor: &mut current_cursor,
                    notebooks: &mut notebooks,
                    blobs: &mut blobs,
                    accepted: &mut accepted,
                    conflicts: &mut conflicts,
                };
                apply_single_notebook_push(prepared, existing, &mut ctx)?;
            }

            let mut accepted_folders = Vec::new();
            let mut folder_conflicts = Vec::new();
            for (clean_id, folder) in validated_folders {
                apply_single_folder_push(
                    user_id,
                    &clean_id,
                    folder,
                    req.force_overwrite,
                    e2ee_state,
                    now,
                    &mut current_cursor,
                    &mut folders_table,
                    &mut accepted_folders,
                    &mut folder_conflicts,
                )?;
            }

            let (prefs_version, prefs_conflict) = apply_prefs_push(
                user_id,
                req.studio_prefs,
                req.force_overwrite,
                e2ee_state,
                now,
                &mut prefs_table,
            )?;

            let (session_state_version, session_state_conflict) = apply_session_state_push(
                user_id,
                req.session_state,
                req.force_overwrite,
                e2ee_state,
                now,
                &mut session_state_table,
            )?;

            cursors
                .insert(user_id, current_cursor)
                .map_err(map_storage_err)?;

            SyncPushResponse {
                server_cursor: current_cursor,
                cursor_before_push: Some(cursor_before_push),
                accepted,
                conflicts,
                accepted_folders,
                folder_conflicts,
                prefs_version,
                prefs_conflict,
                session_state_version,
                session_state_conflict,
            }
        };
        tx.commit().map_err(map_commit_err)?;
        Ok(response)
    }

    pub fn prune_to_local(
        &self,
        user_id: &str,
        req: PruneToLocalRequest,
    ) -> Result<PruneToLocalResponse, DbError> {
        let mut keep_nb = HashSet::with_capacity(req.keep_notebook_ids.len());
        for raw_id in req.keep_notebook_ids {
            keep_nb.insert(validate_notebook_id(&raw_id)?);
        }
        let mut keep_fld = HashSet::with_capacity(req.keep_folder_ids.len());
        for raw_id in req.keep_folder_ids {
            keep_fld.insert(validate_folder_id(&raw_id)?);
        }

        let now = now_unix_ms();
        let prefix = user_notebook_prefix(user_id);
        let tx = self.db.begin_write().map_err(map_tx_err)?;
        let resp = {
            let users = tx.open_table(USERS_TABLE).map_err(map_table_err)?;
            if users.get(user_id).map_err(map_storage_err)?.is_none() {
                return Err(DbError::Unauthorized);
            }
            let mut cursors = tx.open_table(USER_CURSORS_TABLE).map_err(map_table_err)?;
            let mut notebooks = tx.open_table(NOTEBOOKS_TABLE).map_err(map_table_err)?;
            let mut blobs = tx.open_table(NOTEBOOK_BLOBS_TABLE).map_err(map_table_err)?;
            let mut folders = tx.open_table(FOLDERS_TABLE).map_err(map_table_err)?;

            let mut current_cursor = cursors
                .get(user_id)
                .map_err(map_storage_err)?
                .map_or(0, |g| g.value());

            let mut stale_notebooks: Vec<(String, StoredNotebookRow)> = Vec::new();
            for item in notebooks.iter().map_err(map_storage_err)? {
                let (k, v) = item.map_err(map_storage_err)?;
                if !k.value().starts_with(&prefix) {
                    continue;
                }
                let row: StoredNotebookRow = from_json(v.value())?;
                if !row.deleted && !keep_nb.contains(&row.notebook_id) {
                    stale_notebooks.push((k.value().to_string(), row));
                }
            }

            let mut pruned_notebooks = 0usize;
            for (key, mut row) in stale_notebooks {
                current_cursor = current_cursor.saturating_add(1);
                row.version = row.version.saturating_add(1);
                row.cursor = current_cursor;
                row.deleted = true;
                row.updated_at_ms = now;
                row.deleted_at_ms = Some(now);
                row.title.clear();
                row.content_hash = "deleted".to_string();
                row.body_hash.clear();
                row.meta_hash.clear();
                row.ciphertext_sha256 = None;
                row.ncraft_json = None;
                let encoded = to_json(&row)?;
                notebooks
                    .insert(key.as_str(), encoded.as_str())
                    .map_err(map_storage_err)?;
                blobs.remove(key.as_str()).map_err(map_storage_err)?;
                pruned_notebooks = pruned_notebooks.saturating_add(1);
            }

            let mut stale_folders: Vec<(String, StoredFolderRow)> = Vec::new();
            for item in folders.iter().map_err(map_storage_err)? {
                let (k, v) = item.map_err(map_storage_err)?;
                if !k.value().starts_with(&prefix) {
                    continue;
                }
                let row: StoredFolderRow = from_json(v.value())?;
                if !row.deleted && !keep_fld.contains(&row.folder_id) {
                    stale_folders.push((k.value().to_string(), row));
                }
            }

            let mut pruned_folders = 0usize;
            for (key, mut row) in stale_folders {
                current_cursor = current_cursor.saturating_add(1);
                row.version = row.version.saturating_add(1);
                row.cursor = current_cursor;
                row.deleted = true;
                row.updated_at_ms = now;
                row.deleted_at_ms = Some(now);
                let encoded = to_json(&row)?;
                folders
                    .insert(key.as_str(), encoded.as_str())
                    .map_err(map_storage_err)?;
                pruned_folders = pruned_folders.saturating_add(1);
            }

            cursors
                .insert(user_id, current_cursor)
                .map_err(map_storage_err)?;

            PruneToLocalResponse {
                server_cursor: current_cursor,
                pruned_notebooks,
                pruned_folders,
            }
        };
        tx.commit().map_err(map_commit_err)?;
        Ok(resp)
    }

    pub fn stats(&self) -> Result<DbStats, DbError> {
        let now = now_unix_ms();
        let _ = self.cleanup_expired_trashed_users_at(now);
        let rx = self.db.begin_read().map_err(map_tx_err)?;
        let users = rx.open_table(USERS_TABLE).map_err(map_table_err)?;
        let trashed = rx.open_table(TRASHED_USERS_TABLE).map_err(map_table_err)?;
        let notebooks = rx.open_table(NOTEBOOKS_TABLE).map_err(map_table_err)?;
        let refresh = rx.open_table(REFRESH_TOKENS_TABLE).map_err(map_table_err)?;

        let user_count = users.iter().map_err(map_storage_err)?.count();
        let mut trashed_ids = HashSet::new();
        for entry in trashed.iter().map_err(map_storage_err)? {
            let (k, _) = entry.map_err(map_storage_err)?;
            trashed_ids.insert(k.value().to_string());
        }
        let trashed_user_count = trashed_ids.len();

        let mut active_notebook_count = 0usize;
        let mut deleted_tombstone_count = 0usize;
        for entry in notebooks.iter().map_err(map_storage_err)? {
            let (_, v) = entry.map_err(map_storage_err)?;
            let row: StoredNotebookRow = from_json(v.value())?;
            if trashed_ids.contains(&row.user_id) {
                continue;
            }
            if row.deleted {
                deleted_tombstone_count = deleted_tombstone_count.saturating_add(1);
            } else {
                active_notebook_count = active_notebook_count.saturating_add(1);
            }
        }
        let mut active_session_count = 0usize;
        for entry in refresh.iter().map_err(map_storage_err)? {
            let (_, v) = entry.map_err(map_storage_err)?;
            let row: RefreshTokenRow = from_json(v.value())?;
            if row.expires_at_ms > now {
                active_session_count = active_session_count.saturating_add(1);
            }
        }

        Ok(DbStats {
            user_count,
            trashed_user_count,
            active_notebook_count,
            deleted_tombstone_count,
            active_session_count,
        })
    }

    pub fn list_users(&self) -> Result<Vec<UserSummary>, DbError> {
        let rx = self.db.begin_read().map_err(map_tx_err)?;
        let users = rx.open_table(USERS_TABLE).map_err(map_table_err)?;
        let notebooks = rx.open_table(NOTEBOOKS_TABLE).map_err(map_table_err)?;
        let counts = count_active_notebooks_by_user(&notebooks)?;

        let mut out = Vec::new();
        for entry in users.iter().map_err(map_storage_err)? {
            let (_, v) = entry.map_err(map_storage_err)?;
            let row: UserRow = from_json(v.value())?;
            let notebook_count = counts.get(&row.user_id).copied().unwrap_or(0);
            let encryption_mode = row.effective_encryption_mode();
            out.push(UserSummary {
                user_id: row.user_id,
                email: row.email,
                username: row.username,
                display_name: row.display_name,
                notebook_count,
                created_at_ms: row.created_at_ms,
                must_change_password: row.must_change_password,
                encryption_mode,
            });
        }
        out.sort_by_key(|a| a.created_at_ms);
        Ok(out)
    }

    /// Lists accounts currently held in the 30-day server Trash after purging any expired ones.
    pub fn list_trashed_users(&self) -> Result<Vec<TrashedUserSummary>, DbError> {
        let now = now_unix_ms();
        self.cleanup_expired_trashed_users_at(now)?;
        let rx = self.db.begin_read().map_err(map_tx_err)?;
        let trashed = rx.open_table(TRASHED_USERS_TABLE).map_err(map_table_err)?;
        let notebooks = rx.open_table(NOTEBOOKS_TABLE).map_err(map_table_err)?;
        let counts = count_active_notebooks_by_user(&notebooks)?;

        let mut out = Vec::new();
        for entry in trashed.iter().map_err(map_storage_err)? {
            let (_, v) = entry.map_err(map_storage_err)?;
            let row: TrashedUserRow = from_json(v.value())?;
            let notebook_count = counts.get(&row.user.user_id).copied().unwrap_or(0);
            out.push(TrashedUserSummary {
                user_id: row.user.user_id,
                email: row.user.email,
                username: row.user.username,
                display_name: row.user.display_name,
                notebook_count,
                created_at_ms: row.user.created_at_ms,
                deleted_at_ms: row.deleted_at_ms,
                expires_at_ms: row.expires_at_ms,
            });
        }
        out.sort_by(|a, b| {
            b.deleted_at_ms
                .cmp(&a.deleted_at_ms)
                .then_with(|| a.user_id.cmp(&b.user_id))
        });
        Ok(out)
    }

    pub fn set_user_password(
        &self,
        identifier_raw: &str,
        new_password: &str,
    ) -> Result<(), DbError> {
        self.set_user_password_with_flag(identifier_raw, new_password, false)
    }

    pub fn set_user_password_with_flag(
        &self,
        identifier_raw: &str,
        new_password: &str,
        must_change_password: bool,
    ) -> Result<(), DbError> {
        validate_password(new_password)?;
        let new_hash = hash_password(new_password)?;
        let now = now_unix_ms();

        let user_id = {
            let rx = self.db.begin_read().map_err(map_tx_err)?;
            lookup_user_id_by_id_or_identifier(&rx, identifier_raw)?
                .ok_or_else(|| DbError::UserNotFound(identifier_raw.trim().to_string()))?
        };

        let tx = self.db.begin_write().map_err(map_tx_err)?;
        {
            let mut users = tx.open_table(USERS_TABLE).map_err(map_table_err)?;
            let mut access = tx.open_table(ACCESS_TOKENS_TABLE).map_err(map_table_err)?;
            let mut refresh = tx.open_table(REFRESH_TOKENS_TABLE).map_err(map_table_err)?;
            let mut user_row: UserRow = {
                let Some(row_guard) = users.get(user_id.as_str()).map_err(map_storage_err)? else {
                    return Err(DbError::UserNotFound(identifier_raw.trim().to_string()));
                };
                from_json(row_guard.value())?
            };
            user_row.password_hash = new_hash;
            user_row.must_change_password = must_change_password;
            user_row.updated_at_ms = now;
            let encoded = to_json(&user_row)?;
            users
                .insert(user_id.as_str(), encoded.as_str())
                .map_err(map_storage_err)?;
            revoke_all_user_tokens(&mut access, &mut refresh, &user_id)?;
        }
        tx.commit().map_err(map_commit_err)?;
        Ok(())
    }

    /// Generates a random one-time temporary password/recovery code, revokes active sessions,
    /// and forces the user to enter that code and choose a new password on their next login.
    pub fn reset_user_password_temporary(
        &self,
        user_id_or_identifier: &str,
    ) -> Result<PasswordResetOutcome, DbError> {
        let user_id = {
            let rx = self.db.begin_read().map_err(map_tx_err)?;
            lookup_user_id_by_id_or_identifier(&rx, user_id_or_identifier)?
                .ok_or_else(|| DbError::UserNotFound(user_id_or_identifier.trim().to_string()))?
        };
        let temporary_password = generate_temporary_password()?;
        let new_hash = hash_password(&temporary_password)?;
        let now = now_unix_ms();

        let tx = self.db.begin_write().map_err(map_tx_err)?;
        let outcome = {
            let mut users = tx.open_table(USERS_TABLE).map_err(map_table_err)?;
            let mut access = tx.open_table(ACCESS_TOKENS_TABLE).map_err(map_table_err)?;
            let mut refresh = tx.open_table(REFRESH_TOKENS_TABLE).map_err(map_table_err)?;

            let mut user_row: UserRow = {
                let Some(row_guard) = users.get(user_id.as_str()).map_err(map_storage_err)? else {
                    return Err(DbError::UserNotFound(
                        user_id_or_identifier.trim().to_string(),
                    ));
                };
                from_json(row_guard.value())?
            };
            user_row.password_hash = new_hash;
            user_row.must_change_password = true;
            user_row.updated_at_ms = now;
            let encoded = to_json(&user_row)?;
            users
                .insert(user_id.as_str(), encoded.as_str())
                .map_err(map_storage_err)?;
            revoke_all_user_tokens(&mut access, &mut refresh, &user_id)?;

            let encryption_mode = user_row.effective_encryption_mode();
            PasswordResetOutcome {
                user_id: user_row.user_id,
                username: user_row.username,
                email: user_row.email,
                display_name: user_row.display_name,
                temporary_password,
                encryption_mode,
            }
        };
        tx.commit().map_err(map_commit_err)?;
        Ok(outcome)
    }

    /// Permanently purges any trashed user accounts whose 30-day retention period has expired.
    pub fn cleanup_expired_trashed_users(&self) -> Result<usize, DbError> {
        self.cleanup_expired_trashed_users_at(now_unix_ms())
    }

    /// Permanently purges trashed user accounts expired as of `now_ms`.
    pub fn cleanup_expired_trashed_users_at(&self, now_ms: i64) -> Result<usize, DbError> {
        let has_expired = {
            let rx = self.db.begin_read().map_err(map_tx_err)?;
            let trashed = rx.open_table(TRASHED_USERS_TABLE).map_err(map_table_err)?;
            let mut found = false;
            for item in trashed.iter().map_err(map_storage_err)? {
                let (_, v) = item.map_err(map_storage_err)?;
                let row: TrashedUserRow = from_json(v.value())?;
                if is_trashed_user_expired(&row, now_ms) {
                    found = true;
                    break;
                }
            }
            found
        };
        if !has_expired {
            return Ok(0);
        }

        let tx = self.db.begin_write().map_err(map_tx_err)?;
        let purged_count = {
            let mut trashed = tx.open_table(TRASHED_USERS_TABLE).map_err(map_table_err)?;
            let mut access = tx.open_table(ACCESS_TOKENS_TABLE).map_err(map_table_err)?;
            let mut refresh = tx.open_table(REFRESH_TOKENS_TABLE).map_err(map_table_err)?;
            let mut notebooks = tx.open_table(NOTEBOOKS_TABLE).map_err(map_table_err)?;
            let mut blobs = tx.open_table(NOTEBOOK_BLOBS_TABLE).map_err(map_table_err)?;
            let mut folders = tx.open_table(FOLDERS_TABLE).map_err(map_table_err)?;
            let mut prefs = tx.open_table(USER_PREFS_TABLE).map_err(map_table_err)?;
            let mut session_states = tx
                .open_table(USER_SESSION_STATE_TABLE)
                .map_err(map_table_err)?;
            let mut cursors = tx.open_table(USER_CURSORS_TABLE).map_err(map_table_err)?;
            let mut e2ee_keys = tx.open_table(USER_E2EE_KEYS_TABLE).map_err(map_table_err)?;
            let mut managed_keys = tx
                .open_table(USER_MANAGED_KEYS_TABLE)
                .map_err(map_table_err)?;

            let mut expired_ids = Vec::new();
            for item in trashed.iter().map_err(map_storage_err)? {
                let (k, v) = item.map_err(map_storage_err)?;
                let row: TrashedUserRow = from_json(v.value())?;
                if is_trashed_user_expired(&row, now_ms) {
                    expired_ids.push(k.value().to_string());
                }
            }
            let count = expired_ids.len();
            for uid in expired_ids {
                let _ = trashed.remove(uid.as_str()).map_err(map_storage_err)?;
                let _ = purge_user_data_in_tx(
                    &uid,
                    &mut access,
                    &mut refresh,
                    &mut notebooks,
                    &mut blobs,
                    &mut folders,
                    &mut prefs,
                    &mut session_states,
                    &mut cursors,
                    &mut e2ee_keys,
                    &mut managed_keys,
                )?;
            }
            count
        };
        tx.commit().map_err(map_commit_err)?;
        Ok(purged_count)
    }

    /// Moves an active user account into the 30-day server Trash, revoking sessions while keeping synced data recoverable.
    pub fn trash_user(
        &self,
        user_id_or_identifier: &str,
    ) -> Result<TrashedUserActionSummary, DbError> {
        let now = now_unix_ms();
        self.cleanup_expired_trashed_users_at(now)?;
        let user_id = {
            let rx = self.db.begin_read().map_err(map_tx_err)?;
            lookup_user_id_by_id_or_identifier(&rx, user_id_or_identifier)?
                .ok_or_else(|| DbError::UserNotFound(user_id_or_identifier.trim().to_string()))?
        };
        let expires_at_ms = now.saturating_add(ACCOUNT_TRASH_RETENTION_MS);

        let tx = self.db.begin_write().map_err(map_tx_err)?;
        let summary = {
            let mut users = tx.open_table(USERS_TABLE).map_err(map_table_err)?;
            let mut by_name = tx.open_table(USERS_BY_NAME_TABLE).map_err(map_table_err)?;
            let mut by_email = tx.open_table(USERS_BY_EMAIL_TABLE).map_err(map_table_err)?;
            let mut trashed = tx.open_table(TRASHED_USERS_TABLE).map_err(map_table_err)?;
            let mut access = tx.open_table(ACCESS_TOKENS_TABLE).map_err(map_table_err)?;
            let mut refresh = tx.open_table(REFRESH_TOKENS_TABLE).map_err(map_table_err)?;
            let notebooks = tx.open_table(NOTEBOOKS_TABLE).map_err(map_table_err)?;

            let removed_user = users.remove(user_id.as_str()).map_err(map_storage_err)?;
            let Some(user_guard) = removed_user else {
                return Err(DbError::UserNotFound(
                    user_id_or_identifier.trim().to_string(),
                ));
            };
            let user_row: UserRow = from_json(user_guard.value())?;
            drop(user_guard);

            let _ = by_name
                .remove(user_row.username_lower.as_str())
                .map_err(map_storage_err)?;
            if let Some(ref email_lower) = user_row.email_lower {
                let _ = by_email
                    .remove(email_lower.as_str())
                    .map_err(map_storage_err)?;
            }

            revoke_all_user_tokens(&mut access, &mut refresh, &user_id)?;
            let notebook_count = count_user_active_notebooks(&notebooks, &user_id)?;

            let trashed_row = TrashedUserRow {
                user: user_row.clone(),
                deleted_at_ms: now,
                expires_at_ms,
            };
            let encoded = to_json(&trashed_row)?;
            trashed
                .insert(user_id.as_str(), encoded.as_str())
                .map_err(map_storage_err)?;

            TrashedUserActionSummary {
                user_id: user_row.user_id,
                username: user_row.username,
                email: user_row.email,
                display_name: user_row.display_name,
                notebook_count,
                deleted_at_ms: now,
                expires_at_ms,
            }
        };
        tx.commit().map_err(map_commit_err)?;
        Ok(summary)
    }

    /// Restores a non-expired user account from the 30-day server Trash back to active status.
    pub fn restore_trashed_user(
        &self,
        user_id_or_identifier: &str,
    ) -> Result<RestoredUserSummary, DbError> {
        let now = now_unix_ms();
        let matched_expired = {
            let rx = self.db.begin_read().map_err(map_tx_err)?;
            lookup_trashed_user_by_id_or_identifier(&rx, user_id_or_identifier)?
                .is_some_and(|row| is_trashed_user_expired(&row, now))
        };
        self.cleanup_expired_trashed_users_at(now)?;
        if matched_expired {
            return Err(DbError::TrashedUserExpired(
                user_id_or_identifier.trim().to_string(),
            ));
        }

        let tx = self.db.begin_write().map_err(map_tx_err)?;
        let summary = {
            let mut trashed = tx.open_table(TRASHED_USERS_TABLE).map_err(map_table_err)?;
            let mut users = tx.open_table(USERS_TABLE).map_err(map_table_err)?;
            let mut by_name = tx.open_table(USERS_BY_NAME_TABLE).map_err(map_table_err)?;
            let mut by_email = tx.open_table(USERS_BY_EMAIL_TABLE).map_err(map_table_err)?;
            let notebooks = tx.open_table(NOTEBOOKS_TABLE).map_err(map_table_err)?;

            let mut target_key: Option<String> = None;
            for item in trashed.iter().map_err(map_storage_err)? {
                let (k, v) = item.map_err(map_storage_err)?;
                let row: TrashedUserRow = from_json(v.value())?;
                if trashed_row_matches_id_or_identifier(&row, user_id_or_identifier) {
                    target_key = Some(k.value().to_string());
                    break;
                }
            }
            let Some(key) = target_key else {
                return Err(DbError::UserNotFound(
                    user_id_or_identifier.trim().to_string(),
                ));
            };
            let Some(trashed_guard) = trashed.get(key.as_str()).map_err(map_storage_err)? else {
                return Err(DbError::UserNotFound(
                    user_id_or_identifier.trim().to_string(),
                ));
            };
            let mut trashed_row: TrashedUserRow = from_json(trashed_guard.value())?;
            drop(trashed_guard);

            if by_name
                .get(trashed_row.user.username_lower.as_str())
                .map_err(map_storage_err)?
                .is_some()
            {
                return Err(DbError::UsernameTaken(trashed_row.user.username));
            }
            if let Some(ref email_lower) = trashed_row.user.email_lower
                && by_email
                    .get(email_lower.as_str())
                    .map_err(map_storage_err)?
                    .is_some()
            {
                return Err(DbError::EmailTaken(
                    trashed_row.user.email.clone().unwrap_or_default(),
                ));
            }

            let _ = trashed.remove(key.as_str()).map_err(map_storage_err)?;
            trashed_row.user.updated_at_ms = now;
            let user_row = trashed_row.user;
            let encoded = to_json(&user_row)?;
            users
                .insert(user_row.user_id.as_str(), encoded.as_str())
                .map_err(map_storage_err)?;
            by_name
                .insert(user_row.username_lower.as_str(), user_row.user_id.as_str())
                .map_err(map_storage_err)?;
            if let Some(ref email_lower) = user_row.email_lower {
                by_email
                    .insert(email_lower.as_str(), user_row.user_id.as_str())
                    .map_err(map_storage_err)?;
            }

            let restored_notebooks = count_user_active_notebooks(&notebooks, &user_row.user_id)?;
            RestoredUserSummary {
                user_id: user_row.user_id,
                username: user_row.username,
                email: user_row.email,
                display_name: user_row.display_name,
                restored_notebooks,
            }
        };
        tx.commit().map_err(map_commit_err)?;
        Ok(summary)
    }

    /// Permanently deletes a user account (active or trashed) and all of its notebooks, folders, preferences, and tokens.
    pub fn delete_user_permanently(
        &self,
        user_id_or_identifier: &str,
    ) -> Result<DeletedUserSummary, DbError> {
        let now = now_unix_ms();
        let _ = self.cleanup_expired_trashed_users_at(now);
        let user_id = {
            let rx = self.db.begin_read().map_err(map_tx_err)?;
            if let Some(id) = lookup_user_id_by_id_or_identifier(&rx, user_id_or_identifier)? {
                id
            } else if let Some(trashed) =
                lookup_trashed_user_by_id_or_identifier(&rx, user_id_or_identifier)?
            {
                trashed.user.user_id
            } else {
                return Err(DbError::UserNotFound(
                    user_id_or_identifier.trim().to_string(),
                ));
            }
        };

        let tx = self.db.begin_write().map_err(map_tx_err)?;
        let summary = {
            let mut users = tx.open_table(USERS_TABLE).map_err(map_table_err)?;
            let mut by_name = tx.open_table(USERS_BY_NAME_TABLE).map_err(map_table_err)?;
            let mut by_email = tx.open_table(USERS_BY_EMAIL_TABLE).map_err(map_table_err)?;
            let mut trashed = tx.open_table(TRASHED_USERS_TABLE).map_err(map_table_err)?;
            let mut access = tx.open_table(ACCESS_TOKENS_TABLE).map_err(map_table_err)?;
            let mut refresh = tx.open_table(REFRESH_TOKENS_TABLE).map_err(map_table_err)?;
            let mut notebooks = tx.open_table(NOTEBOOKS_TABLE).map_err(map_table_err)?;
            let mut blobs = tx.open_table(NOTEBOOK_BLOBS_TABLE).map_err(map_table_err)?;
            let mut folders = tx.open_table(FOLDERS_TABLE).map_err(map_table_err)?;
            let mut prefs = tx.open_table(USER_PREFS_TABLE).map_err(map_table_err)?;
            let mut session_states = tx
                .open_table(USER_SESSION_STATE_TABLE)
                .map_err(map_table_err)?;
            let mut cursors = tx.open_table(USER_CURSORS_TABLE).map_err(map_table_err)?;
            let mut e2ee_keys = tx.open_table(USER_E2EE_KEYS_TABLE).map_err(map_table_err)?;
            let mut managed_keys = tx
                .open_table(USER_MANAGED_KEYS_TABLE)
                .map_err(map_table_err)?;

            let user_row: UserRow = if let Some(user_guard) =
                users.remove(user_id.as_str()).map_err(map_storage_err)?
            {
                let row: UserRow = from_json(user_guard.value())?;
                drop(user_guard);
                let _ = by_name
                    .remove(row.username_lower.as_str())
                    .map_err(map_storage_err)?;
                if let Some(ref email_lower) = row.email_lower {
                    let _ = by_email
                        .remove(email_lower.as_str())
                        .map_err(map_storage_err)?;
                }
                row
            } else if let Some(trashed_guard) =
                trashed.remove(user_id.as_str()).map_err(map_storage_err)?
            {
                let row: TrashedUserRow = from_json(trashed_guard.value())?;
                drop(trashed_guard);
                row.user
            } else {
                return Err(DbError::UserNotFound(
                    user_id_or_identifier.trim().to_string(),
                ));
            };

            let deleted_notebooks = purge_user_data_in_tx(
                &user_id,
                &mut access,
                &mut refresh,
                &mut notebooks,
                &mut blobs,
                &mut folders,
                &mut prefs,
                &mut session_states,
                &mut cursors,
                &mut e2ee_keys,
                &mut managed_keys,
            )?;

            DeletedUserSummary {
                user_id: user_row.user_id,
                username: user_row.username,
                email: user_row.email,
                display_name: user_row.display_name,
                deleted_notebooks,
            }
        };
        tx.commit().map_err(map_commit_err)?;
        Ok(summary)
    }
}

struct PreparedPushChange {
    notebook_id: String,
    base_version: u64,
    deleted: bool,
    deleted_at_ms: Option<i64>,
    title: String,
    content_hash: String,
    body_hash: String,
    meta_hash: String,
    meta_updated_at_ms: i64,
    encrypted: bool,
    ciphertext_sha256: Option<String>,
    doc: Option<Document>,
    ncraft_bytes: Option<Vec<u8>>,
}

struct PushWriteCtx<'a, 'b> {
    user_id: &'a str,
    key: &'a str,
    now: i64,
    max_notebook_bytes: usize,
    force_overwrite: bool,
    current_cursor: &'a mut u64,
    notebooks: &'a mut redb::Table<'b, &'static str, &'static str>,
    blobs: &'a mut redb::Table<'b, &'static str, &'static [u8]>,
    accepted: &'a mut Vec<AcceptedNotebookSync>,
    conflicts: &'a mut Vec<ConflictNotebookSync>,
}

fn prepare_push_change(
    notebook_id: String,
    change: LocalNotebookChange,
    max_notebook_bytes: usize,
    e2ee_state: E2eeAccountState,
) -> Result<PreparedPushChange, DbError> {
    if change.deleted {
        return Ok(PreparedPushChange {
            notebook_id,
            base_version: change.base_version,
            deleted: true,
            deleted_at_ms: Some(change.deleted_at_ms.unwrap_or(change.updated_at_ms)),
            title: String::new(),
            content_hash: "deleted".to_string(),
            body_hash: String::new(),
            meta_hash: String::new(),
            meta_updated_at_ms: change.meta_updated_at_ms,
            encrypted: false,
            ciphertext_sha256: None,
            doc: None,
            ncraft_bytes: None,
        });
    }
    if let Some(ref b64) = change.encrypted_blob_b64 {
        let sealed = decode_and_verify_pce1_b64(
            b64,
            change.ciphertext_sha256.as_deref(),
            max_notebook_bytes,
            &notebook_id,
        )?;
        let ct_sha = sha256_hex(&sealed);
        return Ok(PreparedPushChange {
            notebook_id,
            base_version: change.base_version,
            deleted: false,
            deleted_at_ms: None,
            title: String::new(),
            content_hash: ct_sha.clone(),
            body_hash: String::new(),
            meta_hash: String::new(),
            meta_updated_at_ms: 0,
            encrypted: true,
            ciphertext_sha256: Some(ct_sha),
            doc: None,
            ncraft_bytes: Some(sealed),
        });
    }
    if e2ee_state == E2eeAccountState::Active {
        return Err(DbError::E2eeRequired);
    }
    let Some(mut doc) = change.document else {
        return Err(DbError::Validation(format!(
            "notebook `{notebook_id}` update must include document payload"
        )));
    };
    if doc.id.is_empty() {
        doc.id = notebook_id.clone();
    }
    doc.title = sanitize_notebook_title(&doc.title);
    doc.sync_active_to_pages();
    doc.load_active_from_pages();
    let content_hash = canonical_document_hash(&doc);
    let body_hash = canonical_document_body_hash(&doc);
    let meta_hash = canonical_document_meta_hash(&doc);
    let meta_updated_at_ms = doc
        .meta_updated_at_ms
        .max(change.meta_updated_at_ms)
        .max(doc.updated_at_ms);
    let ncraft_bytes = save_document_bytes(&doc)
        .map_err(|e| DbError::Validation(format!("invalid notebook `{notebook_id}`: {e}")))?;
    if ncraft_bytes.len() > max_notebook_bytes {
        return Err(DbError::PayloadTooLarge {
            title: doc.title,
            actual_bytes: ncraft_bytes.len(),
            limit_bytes: max_notebook_bytes,
        });
    }
    Ok(PreparedPushChange {
        notebook_id,
        base_version: change.base_version,
        deleted: false,
        deleted_at_ms: None,
        title: doc.title.clone(),
        content_hash,
        body_hash,
        meta_hash,
        meta_updated_at_ms,
        encrypted: false,
        ciphertext_sha256: None,
        doc: Some(doc),
        ncraft_bytes: Some(ncraft_bytes),
    })
}

fn accept_existing_unchanged_row(
    notebook_id: String,
    row: &StoredNotebookRow,
    ctx: &mut PushWriteCtx<'_, '_>,
) {
    ctx.accepted.push(AcceptedNotebookSync {
        notebook_id,
        new_version: row.version,
        cursor: row.cursor,
        deleted: row.deleted,
        content_hash: row.content_hash.clone(),
        body_hash: row.body_hash.clone(),
        meta_hash: row.meta_hash.clone(),
    });
}

fn apply_single_notebook_push(
    mut prepared: PreparedPushChange,
    existing: Option<StoredNotebookRow>,
    ctx: &mut PushWriteCtx<'_, '_>,
) -> Result<(), DbError> {
    let existing_version = existing.as_ref().map_or(0, |r| r.version);
    let mut skip_version_check = false;

    if let Some(ref row) = existing {
        // Idempotent retry or identical state across devices; still propagate strictly
        // newer document timestamps since timestamps are excluded from `content_hash`.
        if row.deleted == prepared.deleted
            && row.encrypted == prepared.encrypted
            && (row.deleted || row.content_hash == prepared.content_hash)
        {
            let mut timestamp_updated = false;
            if !row.deleted
                && !prepared.encrypted
                && let Some(ref client_doc) = prepared.doc
            {
                let blob = ctx
                    .blobs
                    .get(ctx.key)
                    .map_err(map_storage_err)?
                    .map(|g| g.value().to_vec());
                let mut server_doc = stored_row_to_remote(row, blob.as_deref())?
                    .document
                    .unwrap_or_default();
                if client_doc.updated_at_ms > server_doc.updated_at_ms {
                    server_doc.updated_at_ms = client_doc.updated_at_ms;
                    timestamp_updated = true;
                }
                if client_doc.meta_updated_at_ms > server_doc.meta_updated_at_ms {
                    server_doc.meta_updated_at_ms = client_doc.meta_updated_at_ms;
                    timestamp_updated = true;
                }
                if server_doc.created_at_ms == 0 && client_doc.created_at_ms > 0 {
                    server_doc.created_at_ms = client_doc.created_at_ms;
                    timestamp_updated = true;
                }
                if timestamp_updated {
                    server_doc.sync_active_to_pages();
                    server_doc.load_active_from_pages();
                    let ncraft_bytes = save_document_bytes(&server_doc).map_err(|e| {
                        DbError::Validation(format!("invalid notebook `{}`: {e}", row.notebook_id))
                    })?;
                    if ncraft_bytes.len() > ctx.max_notebook_bytes {
                        return Err(DbError::PayloadTooLarge {
                            title: server_doc.title,
                            actual_bytes: ncraft_bytes.len(),
                            limit_bytes: ctx.max_notebook_bytes,
                        });
                    }
                    prepared.title = server_doc.title.clone();
                    prepared.meta_updated_at_ms = prepared
                        .meta_updated_at_ms
                        .max(server_doc.meta_updated_at_ms);
                    prepared.doc = Some(server_doc);
                    prepared.ncraft_bytes = Some(ncraft_bytes);
                    skip_version_check = true;
                }
            }
            if !timestamp_updated {
                accept_existing_unchanged_row(prepared.notebook_id, row, ctx);
                return Ok(());
            }
        }
        if !skip_version_check && !ctx.force_overwrite && prepared.base_version != row.version {
            let same_body = !row.deleted
                && !prepared.deleted
                && !row.encrypted
                && !prepared.encrypted
                && !row.body_hash.is_empty()
                && row.body_hash == prepared.body_hash;
            if same_body && prepared.meta_updated_at_ms > row.meta_updated_at_ms {
                prepared = merge_client_metadata_onto_server(row, prepared, ctx)?;
            } else {
                let blob = ctx
                    .blobs
                    .get(ctx.key)
                    .map_err(map_storage_err)?
                    .map(|g| g.value().to_vec());
                ctx.conflicts.push(ConflictNotebookSync {
                    notebook_id: prepared.notebook_id,
                    server_record: stored_row_to_remote(row, blob.as_deref())?,
                });
                return Ok(());
            }
        }
    } else if prepared.deleted {
        // Deleting a notebook the server has never seen succeeds cleanly as a no-op.
        ctx.accepted.push(AcceptedNotebookSync {
            notebook_id: prepared.notebook_id,
            new_version: 0,
            cursor: *ctx.current_cursor,
            deleted: true,
            content_hash: "deleted".to_string(),
            body_hash: String::new(),
            meta_hash: String::new(),
        });
        return Ok(());
    }

    *ctx.current_cursor = ctx.current_cursor.saturating_add(1);
    let new_version = existing_version.saturating_add(1);
    let next_row = StoredNotebookRow {
        notebook_id: prepared.notebook_id.clone(),
        user_id: ctx.user_id.to_string(),
        version: new_version,
        cursor: *ctx.current_cursor,
        deleted: prepared.deleted,
        updated_at_ms: ctx.now,
        deleted_at_ms: prepared.deleted_at_ms,
        title: if prepared.encrypted || prepared.deleted {
            String::new()
        } else {
            prepared.title
        },
        content_hash: prepared.content_hash.clone(),
        body_hash: if prepared.encrypted {
            String::new()
        } else {
            prepared.body_hash.clone()
        },
        meta_hash: if prepared.encrypted {
            String::new()
        } else {
            prepared.meta_hash.clone()
        },
        meta_updated_at_ms: if prepared.encrypted {
            0
        } else {
            prepared.meta_updated_at_ms
        },
        encrypted: prepared.encrypted && !prepared.deleted,
        ciphertext_sha256: if prepared.encrypted && !prepared.deleted {
            prepared.ciphertext_sha256
        } else {
            None
        },
        ncraft_json: None,
    };
    let encoded = to_json(&next_row)?;
    ctx.notebooks
        .insert(ctx.key, encoded.as_str())
        .map_err(map_storage_err)?;
    match prepared.ncraft_bytes {
        Some(ref bytes) if !prepared.deleted => {
            ctx.blobs
                .insert(ctx.key, bytes.as_slice())
                .map_err(map_storage_err)?;
        }
        _ => {
            ctx.blobs.remove(ctx.key).map_err(map_storage_err)?;
        }
    }
    ctx.accepted.push(AcceptedNotebookSync {
        notebook_id: prepared.notebook_id,
        new_version,
        cursor: *ctx.current_cursor,
        deleted: prepared.deleted,
        content_hash: prepared.content_hash,
        body_hash: prepared.body_hash,
        meta_hash: prepared.meta_hash,
    });
    Ok(())
}

fn merge_client_metadata_onto_server(
    row: &StoredNotebookRow,
    mut prepared: PreparedPushChange,
    ctx: &PushWriteCtx<'_, '_>,
) -> Result<PreparedPushChange, DbError> {
    let blob = ctx
        .blobs
        .get(ctx.key)
        .map_err(map_storage_err)?
        .map(|g| g.value().to_vec());
    let mut server_doc = stored_row_to_remote(row, blob.as_deref())?
        .document
        .unwrap_or_default();
    if let Some(ref client_doc) = prepared.doc {
        server_doc.title = client_doc.title.clone();
        server_doc.cover = client_doc.cover;
        server_doc.custom_cover = client_doc.custom_cover.clone();
        server_doc.folder_path = client_doc.folder_path.clone();
        server_doc.favorite = client_doc.favorite;
        server_doc.tags = client_doc.tags.clone();
        server_doc.meta_updated_at_ms = prepared.meta_updated_at_ms;
        if server_doc.created_at_ms == 0 && client_doc.created_at_ms > 0 {
            server_doc.created_at_ms = client_doc.created_at_ms;
        }
        server_doc.updated_at_ms = server_doc.updated_at_ms.max(client_doc.updated_at_ms);
    }
    server_doc.sync_active_to_pages();
    server_doc.load_active_from_pages();
    let content_hash = canonical_document_hash(&server_doc);
    let body_hash = canonical_document_body_hash(&server_doc);
    let meta_hash = canonical_document_meta_hash(&server_doc);
    let ncraft_bytes = save_document_bytes(&server_doc)
        .map_err(|e| DbError::Validation(format!("invalid notebook `{}`: {e}", row.notebook_id)))?;
    if ncraft_bytes.len() > ctx.max_notebook_bytes {
        return Err(DbError::PayloadTooLarge {
            title: server_doc.title,
            actual_bytes: ncraft_bytes.len(),
            limit_bytes: ctx.max_notebook_bytes,
        });
    }
    prepared.title = server_doc.title.clone();
    prepared.content_hash = content_hash;
    prepared.body_hash = body_hash;
    prepared.meta_hash = meta_hash;
    prepared.doc = Some(server_doc);
    prepared.ncraft_bytes = Some(ncraft_bytes);
    Ok(prepared)
}

fn apply_prefs_push(
    user_id: &str,
    push: Option<LocalPrefsPush>,
    force_overwrite: bool,
    e2ee_state: E2eeAccountState,
    now: i64,
    prefs_table: &mut redb::Table<&str, &str>,
) -> Result<(u64, Option<RemotePrefsRecord>), DbError> {
    let existing = prefs_table
        .get(user_id)
        .map_err(map_storage_err)?
        .map(|g| from_json::<StoredPrefsRow>(g.value()))
        .transpose()?;
    let existing_ver = existing.as_ref().map_or(0, |r| r.version);

    let Some(req_prefs) = push else {
        return Ok((existing_ver, None));
    };

    if let Some(ref b64) = req_prefs.encrypted_prefs_b64 {
        let sealed = decode_and_verify_pce1_b64(
            b64,
            req_prefs.ciphertext_sha256.as_deref(),
            16 * 1024 * 1024,
            "studio_prefs",
        )?;
        let ct_sha = sha256_hex(&sealed);
        if let Some(ref row) = existing {
            if row.encrypted_prefs_b64.is_some() && row.content_hash == ct_sha {
                return Ok((row.version, None));
            }
            if !force_overwrite && req_prefs.base_version != row.version {
                return Ok((
                    row.version,
                    Some(RemotePrefsRecord {
                        version: row.version,
                        updated_at_ms: row.updated_at_ms,
                        content_hash: row.content_hash.clone(),
                        prefs: row.prefs.clone(),
                        encrypted_prefs_b64: row.encrypted_prefs_b64.clone(),
                        ciphertext_sha256: row.ciphertext_sha256.clone(),
                    }),
                ));
            }
        }
        let next_ver = existing_ver.saturating_add(1);
        let next_row = StoredPrefsRow {
            version: next_ver,
            updated_at_ms: now,
            content_hash: ct_sha.clone(),
            prefs: None,
            encrypted_prefs_b64: Some(b64.clone()),
            ciphertext_sha256: Some(ct_sha),
        };
        let encoded = to_json(&next_row)?;
        prefs_table
            .insert(user_id, encoded.as_str())
            .map_err(map_storage_err)?;
        return Ok((next_ver, None));
    }

    if e2ee_state == E2eeAccountState::Active {
        return Err(DbError::E2eeRequired);
    }
    let Some(raw_prefs) = req_prefs.prefs else {
        return Err(DbError::Validation(
            "studio_prefs push must include prefs or encrypted_prefs_b64".to_string(),
        ));
    };
    let clean_prefs = raw_prefs.sanitized();
    let hash = canonical_prefs_hash(&clean_prefs);
    if let Some(ref row) = existing {
        if row.encrypted_prefs_b64.is_none() && row.content_hash == hash {
            return Ok((row.version, None));
        }
        if !force_overwrite && req_prefs.base_version != row.version {
            return Ok((
                row.version,
                Some(RemotePrefsRecord {
                    version: row.version,
                    updated_at_ms: row.updated_at_ms,
                    content_hash: row.content_hash.clone(),
                    prefs: row.prefs.clone(),
                    encrypted_prefs_b64: row.encrypted_prefs_b64.clone(),
                    ciphertext_sha256: row.ciphertext_sha256.clone(),
                }),
            ));
        }
    }

    let next_ver = existing_ver.saturating_add(1);
    let next_row = StoredPrefsRow {
        version: next_ver,
        updated_at_ms: now,
        content_hash: hash,
        prefs: Some(clean_prefs),
        encrypted_prefs_b64: None,
        ciphertext_sha256: None,
    };
    let encoded = to_json(&next_row)?;
    prefs_table
        .insert(user_id, encoded.as_str())
        .map_err(map_storage_err)?;
    Ok((next_ver, None))
}

fn apply_session_state_push(
    user_id: &str,
    push: Option<LocalSessionStatePush>,
    force_overwrite: bool,
    e2ee_state: E2eeAccountState,
    now: i64,
    session_state_table: &mut redb::Table<&str, &str>,
) -> Result<(u64, Option<RemoteSessionStateRecord>), DbError> {
    let existing = session_state_table
        .get(user_id)
        .map_err(map_storage_err)?
        .map(|g| from_json::<StoredSessionStateRow>(g.value()))
        .transpose()?;
    let existing_ver = existing.as_ref().map_or(0, |r| r.version);

    let Some(req_session) = push else {
        return Ok((existing_ver, None));
    };

    if let Some(ref b64) = req_session.encrypted_state_b64 {
        let sealed = decode_and_verify_pce1_b64(
            b64,
            req_session.ciphertext_sha256.as_deref(),
            64 * 1024,
            "session_state",
        )?;
        let ct_sha = sha256_hex(&sealed);
        if let Some(ref row) = existing {
            if row.encrypted_state_b64.is_some() && row.content_hash == ct_sha {
                return Ok((row.version, None));
            }
            if !force_overwrite && req_session.base_version != row.version {
                return Ok((
                    row.version,
                    Some(RemoteSessionStateRecord {
                        version: row.version,
                        updated_at_ms: row.updated_at_ms,
                        content_hash: row.content_hash.clone(),
                        state: row.state.clone(),
                        encrypted_state_b64: row.encrypted_state_b64.clone(),
                        ciphertext_sha256: row.ciphertext_sha256.clone(),
                    }),
                ));
            }
        }
        let next_ver = existing_ver.saturating_add(1);
        let next_row = StoredSessionStateRow {
            version: next_ver,
            updated_at_ms: now,
            content_hash: ct_sha.clone(),
            state: None,
            encrypted_state_b64: Some(b64.clone()),
            ciphertext_sha256: Some(ct_sha),
        };
        let encoded = to_json(&next_row)?;
        session_state_table
            .insert(user_id, encoded.as_str())
            .map_err(map_storage_err)?;
        return Ok((next_ver, None));
    }

    if e2ee_state == E2eeAccountState::Active {
        return Err(DbError::E2eeRequired);
    }
    let Some(raw_state) = req_session.state else {
        return Err(DbError::Validation(
            "session_state push must include state or encrypted_state_b64".to_string(),
        ));
    };
    let clean_state = raw_state.sanitized();
    let hash = canonical_logical_session_hash(&clean_state);
    if let Some(ref row) = existing {
        if row.encrypted_state_b64.is_none() && row.content_hash == hash {
            return Ok((row.version, None));
        }
        if !force_overwrite && req_session.base_version != row.version {
            return Ok((
                row.version,
                Some(RemoteSessionStateRecord {
                    version: row.version,
                    updated_at_ms: row.updated_at_ms,
                    content_hash: row.content_hash.clone(),
                    state: row.state.clone(),
                    encrypted_state_b64: row.encrypted_state_b64.clone(),
                    ciphertext_sha256: row.ciphertext_sha256.clone(),
                }),
            ));
        }
    }

    let next_ver = existing_ver.saturating_add(1);
    let next_row = StoredSessionStateRow {
        version: next_ver,
        updated_at_ms: now,
        content_hash: hash,
        state: Some(clean_state),
        encrypted_state_b64: None,
        ciphertext_sha256: None,
    };
    let encoded = to_json(&next_row)?;
    session_state_table
        .insert(user_id, encoded.as_str())
        .map_err(map_storage_err)?;
    Ok((next_ver, None))
}

fn stored_row_to_remote(
    row: &StoredNotebookRow,
    blob: Option<&[u8]>,
) -> Result<RemoteNotebookRecord, DbError> {
    if !row.deleted && row.encrypted {
        let Some(bytes) = blob else {
            return Err(DbError::Storage(format!(
                "missing encrypted blob for notebook `{}`",
                row.notebook_id
            )));
        };
        return Ok(RemoteNotebookRecord {
            notebook_id: row.notebook_id.clone(),
            version: row.version,
            cursor: row.cursor,
            deleted: false,
            updated_at_ms: row.updated_at_ms,
            deleted_at_ms: None,
            title: String::new(),
            content_hash: row.content_hash.clone(),
            body_hash: String::new(),
            meta_hash: String::new(),
            meta_updated_at_ms: 0,
            document: None,
            encrypted_blob_b64: Some(BASE64_STD.encode(bytes)),
            ciphertext_sha256: row.ciphertext_sha256.clone(),
        });
    }
    let corrupted = |e: papercraft_format::FormatError| {
        DbError::Storage(format!(
            "corrupted stored notebook `{}`: {e}",
            row.notebook_id
        ))
    };
    let loaded = if row.deleted {
        None
    } else if let Some(bytes) = blob {
        Some(load_document_bytes(bytes).map_err(corrupted)?)
    } else if let Some(ref json_str) = row.ncraft_json {
        Some(load_document(json_str).map_err(corrupted)?)
    } else {
        None
    };
    let document: Option<Document> = loaded.map(|mut doc| {
        doc.sync_active_to_pages();
        doc.load_active_from_pages();
        doc
    });
    Ok(RemoteNotebookRecord {
        notebook_id: row.notebook_id.clone(),
        version: row.version,
        cursor: row.cursor,
        deleted: row.deleted,
        updated_at_ms: row.updated_at_ms,
        deleted_at_ms: row.deleted_at_ms,
        title: row.title.clone(),
        content_hash: row.content_hash.clone(),
        body_hash: row.body_hash.clone(),
        meta_hash: row.meta_hash.clone(),
        meta_updated_at_ms: row.meta_updated_at_ms,
        document,
        encrypted_blob_b64: None,
        ciphertext_sha256: None,
    })
}

fn allocate_unique_username(
    by_name: &redb::Table<&str, &str>,
    trashed_usernames: &HashSet<String>,
    base_username: &str,
    user_id: &str,
    strict_unique: bool,
) -> Result<(String, String), DbError> {
    let base_lower = base_username.to_ascii_lowercase();
    let active_taken = by_name
        .get(base_lower.as_str())
        .map_err(map_storage_err)?
        .is_some();
    let trashed_taken = trashed_usernames.contains(base_lower.as_str());
    if !active_taken && !trashed_taken {
        return Ok((base_username.to_string(), base_lower));
    }
    if strict_unique {
        if trashed_taken && !active_taken {
            return Err(DbError::UsernameInTrash(base_username.to_string()));
        }
        return Err(DbError::UsernameTaken(base_username.to_string()));
    }
    let short: String = user_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .take(6)
        .collect();
    for suffix in 2..=99 {
        let stem: String = base_username.chars().take(26).collect();
        let cand = format!("{stem}_{suffix}");
        let cand_lower = cand.to_ascii_lowercase();
        if by_name
            .get(cand_lower.as_str())
            .map_err(map_storage_err)?
            .is_none()
            && !trashed_usernames.contains(cand_lower.as_str())
        {
            return Ok((cand, cand_lower));
        }
    }
    let stem: String = base_username.chars().take(24).collect();
    let cand = format!("{stem}_{short}");
    let cand_lower = cand.to_ascii_lowercase();
    Ok((cand, cand_lower))
}

fn password_matches_user(user: &UserRow, password: &str) -> bool {
    if verify_password(password, &user.password_hash).is_ok() {
        return true;
    }
    if user.must_change_password {
        let trimmed = password.trim();
        return !trimmed.is_empty()
            && trimmed != password
            && verify_password(trimmed, &user.password_hash).is_ok();
    }
    false
}

fn count_active_notebooks_by_user(
    notebooks: &impl ReadableTable<&'static str, &'static str>,
) -> Result<std::collections::HashMap<String, usize>, DbError> {
    let mut counts = std::collections::HashMap::<String, usize>::new();
    for entry in notebooks.iter().map_err(map_storage_err)? {
        let (_, v) = entry.map_err(map_storage_err)?;
        let row: StoredNotebookRow = from_json(v.value())?;
        if !row.deleted {
            *counts.entry(row.user_id).or_insert(0) += 1;
        }
    }
    Ok(counts)
}

fn count_user_active_notebooks(
    notebooks: &impl ReadableTable<&'static str, &'static str>,
    user_id: &str,
) -> Result<usize, DbError> {
    let prefix = user_notebook_prefix(user_id);
    let mut count = 0usize;
    for entry in notebooks.iter().map_err(map_storage_err)? {
        let (k, v) = entry.map_err(map_storage_err)?;
        if !k.value().starts_with(&prefix) {
            continue;
        }
        let row: StoredNotebookRow = from_json(v.value())?;
        if !row.deleted {
            count = count.saturating_add(1);
        }
    }
    Ok(count)
}

#[allow(clippy::too_many_arguments)]
fn purge_user_data_in_tx(
    user_id: &str,
    access: &mut redb::Table<&str, &str>,
    refresh: &mut redb::Table<&str, &str>,
    notebooks: &mut redb::Table<&str, &str>,
    blobs: &mut redb::Table<&str, &[u8]>,
    folders: &mut redb::Table<&str, &str>,
    prefs: &mut redb::Table<&str, &str>,
    session_states: &mut redb::Table<&str, &str>,
    cursors: &mut redb::Table<&str, u64>,
    e2ee_keys: &mut redb::Table<&str, &str>,
    managed_keys: &mut redb::Table<&str, &str>,
) -> Result<usize, DbError> {
    let prefix = user_notebook_prefix(user_id);
    revoke_all_user_tokens(access, refresh, user_id)?;

    let mut notebook_keys = Vec::new();
    let mut deleted_notebooks = 0usize;
    for item in notebooks.iter().map_err(map_storage_err)? {
        let (k, v) = item.map_err(map_storage_err)?;
        if k.value().starts_with(&prefix) {
            notebook_keys.push(k.value().to_string());
            if from_json::<StoredNotebookRow>(v.value())
                .ok()
                .is_some_and(|row| !row.deleted)
            {
                deleted_notebooks = deleted_notebooks.saturating_add(1);
            }
        }
    }
    for k in notebook_keys {
        let _ = notebooks.remove(k.as_str()).map_err(map_storage_err)?;
    }

    let mut blob_keys = Vec::new();
    for item in blobs.iter().map_err(map_storage_err)? {
        let (k, _) = item.map_err(map_storage_err)?;
        if k.value().starts_with(&prefix) {
            blob_keys.push(k.value().to_string());
        }
    }
    for k in blob_keys {
        let _ = blobs.remove(k.as_str()).map_err(map_storage_err)?;
    }

    let mut folder_keys = Vec::new();
    for item in folders.iter().map_err(map_storage_err)? {
        let (k, _) = item.map_err(map_storage_err)?;
        if k.value().starts_with(&prefix) {
            folder_keys.push(k.value().to_string());
        }
    }
    for k in folder_keys {
        let _ = folders.remove(k.as_str()).map_err(map_storage_err)?;
    }

    let _ = prefs.remove(user_id).map_err(map_storage_err)?;
    let _ = session_states.remove(user_id).map_err(map_storage_err)?;
    let _ = cursors.remove(user_id).map_err(map_storage_err)?;
    let _ = e2ee_keys.remove(user_id).map_err(map_storage_err)?;
    let _ = managed_keys.remove(user_id).map_err(map_storage_err)?;
    Ok(deleted_notebooks)
}

fn trashed_row_matches_identifier(row: &TrashedUserRow, identifier_raw: &str) -> bool {
    let trimmed = identifier_raw.trim();
    if trimmed.is_empty() {
        return false;
    }
    if trimmed.contains('@') {
        let Ok((_, email_lower)) = normalize_email(trimmed) else {
            return false;
        };
        return row.user.email_lower.as_deref() == Some(email_lower.as_str());
    }
    let Ok((_, username_lower)) = normalize_username(trimmed) else {
        return false;
    };
    row.user.username_lower == username_lower
}

fn trashed_row_matches_id_or_identifier(row: &TrashedUserRow, raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return false;
    }
    row.user.user_id == trimmed || trashed_row_matches_identifier(row, trimmed)
}

fn lookup_trashed_user_by_email(
    rx: &redb::ReadTransaction,
    email_lower: &str,
) -> Result<Option<TrashedUserRow>, DbError> {
    let trashed = rx.open_table(TRASHED_USERS_TABLE).map_err(map_table_err)?;
    for item in trashed.iter().map_err(map_storage_err)? {
        let (_, v) = item.map_err(map_storage_err)?;
        let row: TrashedUserRow = from_json(v.value())?;
        if row.user.email_lower.as_deref() == Some(email_lower) {
            return Ok(Some(row));
        }
    }
    Ok(None)
}

fn lookup_user_id_by_email(
    rx: &redb::ReadTransaction,
    email_lower: &str,
) -> Result<Option<String>, DbError> {
    let by_email = rx.open_table(USERS_BY_EMAIL_TABLE).map_err(map_table_err)?;
    Ok(by_email
        .get(email_lower)
        .map_err(map_storage_err)?
        .map(|g| g.value().to_string()))
}

fn lookup_trashed_user_by_id_or_identifier(
    rx: &redb::ReadTransaction,
    raw: &str,
) -> Result<Option<TrashedUserRow>, DbError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let trashed = rx.open_table(TRASHED_USERS_TABLE).map_err(map_table_err)?;
    if let Some(guard) = trashed.get(trimmed).map_err(map_storage_err)? {
        return Ok(Some(from_json(guard.value())?));
    }
    for item in trashed.iter().map_err(map_storage_err)? {
        let (_, v) = item.map_err(map_storage_err)?;
        let row: TrashedUserRow = from_json(v.value())?;
        if trashed_row_matches_id_or_identifier(&row, trimmed) {
            return Ok(Some(row));
        }
    }
    Ok(None)
}

fn lookup_user_id_by_id_or_identifier(
    rx: &redb::ReadTransaction,
    raw: &str,
) -> Result<Option<String>, DbError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let users = rx.open_table(USERS_TABLE).map_err(map_table_err)?;
    if users.get(trimmed).map_err(map_storage_err)?.is_some() {
        return Ok(Some(trimmed.to_string()));
    }
    lookup_user_id_by_identifier(rx, trimmed)
}

fn lookup_user_id_by_identifier(
    rx: &redb::ReadTransaction,
    identifier_raw: &str,
) -> Result<Option<String>, DbError> {
    let trimmed = identifier_raw.trim();
    if trimmed.contains('@') {
        let Ok((_, email_lower)) = normalize_email(trimmed) else {
            return Ok(None);
        };
        let by_email = rx.open_table(USERS_BY_EMAIL_TABLE).map_err(map_table_err)?;
        return Ok(by_email
            .get(email_lower.as_str())
            .map_err(map_storage_err)?
            .map(|g| g.value().to_string()));
    }
    let Ok((_, username_lower)) = normalize_username(trimmed) else {
        return Ok(None);
    };
    let by_name = rx.open_table(USERS_BY_NAME_TABLE).map_err(map_table_err)?;
    Ok(by_name
        .get(username_lower.as_str())
        .map_err(map_storage_err)?
        .map(|g| g.value().to_string()))
}

fn load_pulled_folders(
    rx: &redb::ReadTransaction,
    user_id: &str,
    since_cursor: u64,
) -> Result<Vec<RemoteFolderRecord>, DbError> {
    let table = rx.open_table(FOLDERS_TABLE).map_err(map_table_err)?;
    let prefix = user_notebook_prefix(user_id);
    let mut out = Vec::new();
    for item in table.iter().map_err(map_storage_err)? {
        let (k, v) = item.map_err(map_storage_err)?;
        if !k.value().starts_with(&prefix) {
            continue;
        }
        let row: StoredFolderRow = from_json(v.value())?;
        if row.cursor <= since_cursor {
            continue;
        }
        if since_cursor == 0 && row.deleted {
            continue;
        }
        out.push(RemoteFolderRecord {
            folder_id: row.folder_id,
            version: row.version,
            cursor: row.cursor,
            path: row.path,
            color_hex: row.color_hex,
            deleted: row.deleted,
            updated_at_ms: row.updated_at_ms,
            deleted_at_ms: row.deleted_at_ms,
            encrypted_payload_b64: row.encrypted_payload_b64,
            ciphertext_sha256: row.ciphertext_sha256,
        });
    }
    out.sort_by_key(|r| r.cursor);
    Ok(out)
}

#[allow(clippy::too_many_arguments)]
fn apply_single_folder_push(
    user_id: &str,
    folder_id: &str,
    change: LocalFolderChange,
    force_overwrite: bool,
    e2ee_state: E2eeAccountState,
    now: i64,
    current_cursor: &mut u64,
    folders: &mut redb::Table<&str, &str>,
    accepted: &mut Vec<AcceptedFolderSync>,
    conflicts: &mut Vec<RemoteFolderRecord>,
) -> Result<(), DbError> {
    let key = notebook_key(user_id, folder_id);
    let (clean_path, clean_color, enc_b64, enc_sha) = if change.deleted {
        (String::new(), None, None, None)
    } else if let Some(ref b64) = change.encrypted_payload_b64 {
        let sealed = decode_and_verify_pce1_b64(
            b64,
            change.ciphertext_sha256.as_deref(),
            64 * 1024,
            folder_id,
        )?;
        let sha = sha256_hex(&sealed);
        (String::new(), None, Some(b64.clone()), Some(sha))
    } else if e2ee_state == E2eeAccountState::Active {
        return Err(DbError::E2eeRequired);
    } else {
        (
            sanitize_folder_path(&change.path),
            change.color_hex,
            None,
            None,
        )
    };
    let existing = folders
        .get(key.as_str())
        .map_err(map_storage_err)?
        .map(|g| from_json::<StoredFolderRow>(g.value()))
        .transpose()?;
    let existing_ver = existing.as_ref().map_or(0, |r| r.version);

    if let Some(ref row) = existing {
        let same_state = row.deleted == change.deleted
            && (row.deleted
                || (enc_b64.is_some()
                    && row.encrypted_payload_b64.is_some()
                    && row.ciphertext_sha256 == enc_sha)
                || (enc_b64.is_none()
                    && row.encrypted_payload_b64.is_none()
                    && row.path == clean_path
                    && row.color_hex == clean_color));
        if same_state {
            accepted.push(AcceptedFolderSync {
                folder_id: folder_id.to_string(),
                new_version: row.version,
                cursor: row.cursor,
                deleted: row.deleted,
            });
            return Ok(());
        }
        if !force_overwrite
            && change.base_version != row.version
            && change.updated_at_ms <= row.updated_at_ms
        {
            conflicts.push(RemoteFolderRecord {
                folder_id: row.folder_id.clone(),
                version: row.version,
                cursor: row.cursor,
                path: row.path.clone(),
                color_hex: row.color_hex.clone(),
                deleted: row.deleted,
                updated_at_ms: row.updated_at_ms,
                deleted_at_ms: row.deleted_at_ms,
                encrypted_payload_b64: row.encrypted_payload_b64.clone(),
                ciphertext_sha256: row.ciphertext_sha256.clone(),
            });
            return Ok(());
        }
    } else if change.deleted {
        accepted.push(AcceptedFolderSync {
            folder_id: folder_id.to_string(),
            new_version: 0,
            cursor: *current_cursor,
            deleted: true,
        });
        return Ok(());
    }

    *current_cursor = current_cursor.saturating_add(1);
    let new_ver = existing_ver.saturating_add(1);
    let next = StoredFolderRow {
        folder_id: folder_id.to_string(),
        user_id: user_id.to_string(),
        path: clean_path,
        color_hex: clean_color,
        version: new_ver,
        cursor: *current_cursor,
        deleted: change.deleted,
        updated_at_ms: change.updated_at_ms.max(now),
        deleted_at_ms: if change.deleted {
            Some(change.deleted_at_ms.unwrap_or(now))
        } else {
            None
        },
        encrypted_payload_b64: enc_b64,
        ciphertext_sha256: enc_sha,
    };
    let encoded = to_json(&next)?;
    folders
        .insert(key.as_str(), encoded.as_str())
        .map_err(map_storage_err)?;
    accepted.push(AcceptedFolderSync {
        folder_id: folder_id.to_string(),
        new_version: new_ver,
        cursor: *current_cursor,
        deleted: change.deleted,
    });
    Ok(())
}

fn issue_tokens(
    user: &UserRow,
    device_name: &str,
    now: i64,
    ttls: TokenTtls,
    access: &mut redb::Table<&str, &str>,
    refresh: &mut redb::Table<&str, &str>,
) -> Result<AuthResponse, DbError> {
    let access_token = generate_secret_token("nca")?;
    let refresh_token = generate_secret_token("ncr")?;
    let access_hash = sha256_hex(access_token.as_bytes());
    let refresh_hash = sha256_hex(refresh_token.as_bytes());

    let expires_at_ms = now.saturating_add(ttls.access_ttl_ms);
    let refresh_expires_at_ms = now.saturating_add(ttls.refresh_ttl_ms);

    let access_row = AccessTokenRow {
        token_hash: access_hash.clone(),
        user_id: user.user_id.clone(),
        created_at_ms: now,
        expires_at_ms,
    };
    let refresh_row = RefreshTokenRow {
        token_hash: refresh_hash.clone(),
        user_id: user.user_id.clone(),
        device_name: device_name.to_string(),
        created_at_ms: now,
        expires_at_ms: refresh_expires_at_ms,
    };

    let access_json = to_json(&access_row)?;
    let refresh_json = to_json(&refresh_row)?;
    access
        .insert(access_hash.as_str(), access_json.as_str())
        .map_err(map_storage_err)?;
    refresh
        .insert(refresh_hash.as_str(), refresh_json.as_str())
        .map_err(map_storage_err)?;

    Ok(AuthResponse {
        access_token,
        refresh_token,
        expires_at_ms,
        refresh_expires_at_ms,
        user: user.to_profile(),
        server_id: None,
        e2ee_key_bundle: None,
        managed_dek_b64: None,
    })
}

fn load_user_e2ee_bundle_from_table(
    table: &impl ReadableTable<&'static str, &'static str>,
    user_id: &str,
) -> Result<Option<E2eeKeyBundle>, DbError> {
    table
        .get(user_id)
        .map_err(map_storage_err)?
        .map(|g| from_json::<E2eeKeyBundle>(g.value()))
        .transpose()
}

fn load_managed_key_row(
    table: &impl ReadableTable<&'static str, &'static str>,
    user_id: &str,
) -> Result<Option<StoredManagedKeyRow>, DbError> {
    table
        .get(user_id)
        .map_err(map_storage_err)?
        .map(|g| from_json::<StoredManagedKeyRow>(g.value()))
        .transpose()
}

fn decode_and_verify_pce1_b64(
    b64: &str,
    expected_sha256: Option<&str>,
    max_bytes: usize,
    entity_label: &str,
) -> Result<Vec<u8>, DbError> {
    let raw = BASE64_STD.decode(b64.as_bytes()).map_err(|_| {
        DbError::Validation(format!(
            "invalid encrypted base64 payload for `{entity_label}`"
        ))
    })?;
    if raw.len() < PCE1_MIN_BYTES || !raw.starts_with(PCE1_MAGIC) {
        return Err(DbError::Validation(format!(
            "invalid encrypted envelope header for `{entity_label}`"
        )));
    }
    if raw.len() > max_bytes {
        return Err(DbError::PayloadTooLarge {
            title: entity_label.to_string(),
            actual_bytes: raw.len(),
            limit_bytes: max_bytes,
        });
    }
    if let Some(expected) = expected_sha256 {
        let actual = sha256_hex(&raw);
        if !actual.eq_ignore_ascii_case(expected.trim()) {
            return Err(DbError::Validation(format!(
                "ciphertext checksum mismatch for `{entity_label}`"
            )));
        }
    }
    Ok(raw)
}

fn user_has_plaintext_records(
    user_id: &str,
    notebooks: &impl ReadableTable<&'static str, &'static str>,
    folders: &impl ReadableTable<&'static str, &'static str>,
    prefs: &impl ReadableTable<&'static str, &'static str>,
) -> Result<bool, DbError> {
    let prefix = user_notebook_prefix(user_id);
    for item in notebooks.iter().map_err(map_storage_err)? {
        let (k, v) = item.map_err(map_storage_err)?;
        if !k.value().starts_with(&prefix) {
            continue;
        }
        let row: StoredNotebookRow = from_json(v.value())?;
        if !row.deleted && !row.encrypted {
            return Ok(true);
        }
    }
    for item in folders.iter().map_err(map_storage_err)? {
        let (k, v) = item.map_err(map_storage_err)?;
        if !k.value().starts_with(&prefix) {
            continue;
        }
        let row: StoredFolderRow = from_json(v.value())?;
        if !row.deleted && row.encrypted_payload_b64.is_none() {
            return Ok(true);
        }
    }
    if let Some(guard) = prefs.get(user_id).map_err(map_storage_err)? {
        let row: StoredPrefsRow = from_json(guard.value())?;
        if row.encrypted_prefs_b64.is_none() {
            return Ok(true);
        }
    }
    Ok(false)
}

fn scrub_deleted_metadata_for_e2ee(
    user_id: &str,
    notebooks: &mut redb::Table<&str, &str>,
    folders: &mut redb::Table<&str, &str>,
) -> Result<(), DbError> {
    let prefix = user_notebook_prefix(user_id);
    let mut nb_updates: Vec<(String, String)> = Vec::new();
    for item in notebooks.iter().map_err(map_storage_err)? {
        let (k, v) = item.map_err(map_storage_err)?;
        if !k.value().starts_with(&prefix) {
            continue;
        }
        let mut row: StoredNotebookRow = from_json(v.value())?;
        if row.deleted
            && (!row.title.is_empty()
                || !row.body_hash.is_empty()
                || !row.meta_hash.is_empty()
                || row.ncraft_json.is_some())
        {
            row.title.clear();
            row.body_hash.clear();
            row.meta_hash.clear();
            row.ncraft_json = None;
            row.meta_updated_at_ms = 0;
            nb_updates.push((k.value().to_string(), to_json(&row)?));
        }
    }
    for (k, encoded) in nb_updates {
        notebooks
            .insert(k.as_str(), encoded.as_str())
            .map_err(map_storage_err)?;
    }

    let mut folder_updates: Vec<(String, String)> = Vec::new();
    for item in folders.iter().map_err(map_storage_err)? {
        let (k, v) = item.map_err(map_storage_err)?;
        if !k.value().starts_with(&prefix) {
            continue;
        }
        let mut row: StoredFolderRow = from_json(v.value())?;
        if row.deleted && (!row.path.is_empty() || row.color_hex.is_some()) {
            row.path.clear();
            row.color_hex = None;
            folder_updates.push((k.value().to_string(), to_json(&row)?));
        }
    }
    for (k, encoded) in folder_updates {
        folders
            .insert(k.as_str(), encoded.as_str())
            .map_err(map_storage_err)?;
    }
    Ok(())
}

/// Removes any legacy plaintext logical session state row once encryption is finalized so
/// zero unencrypted session state remains on disk (opted-in devices re-push encrypted).
fn scrub_plaintext_session_state_for_e2ee(
    user_id: &str,
    session_states: &mut redb::Table<&str, &str>,
) -> Result<(), DbError> {
    let has_plaintext = session_states
        .get(user_id)
        .map_err(map_storage_err)?
        .map(|g| from_json::<StoredSessionStateRow>(g.value()))
        .transpose()?
        .is_some_and(|row| row.encrypted_state_b64.is_none());
    if has_plaintext {
        let _ = session_states.remove(user_id).map_err(map_storage_err)?;
    }
    Ok(())
}

fn prune_expired_tokens(
    access: &mut redb::Table<&str, &str>,
    refresh: &mut redb::Table<&str, &str>,
    user_id: &str,
    now: i64,
) -> Result<(), DbError> {
    let mut expired_access = Vec::new();
    for item in access.iter().map_err(map_storage_err)? {
        let (k, v) = item.map_err(map_storage_err)?;
        let row: AccessTokenRow = from_json(v.value())?;
        if row.expires_at_ms <= now {
            expired_access.push(k.value().to_string());
            if expired_access.len() >= MAX_TOKENS_PER_USER_PRUNE {
                break;
            }
        }
    }
    for k in expired_access {
        let _ = access.remove(k.as_str()).map_err(map_storage_err)?;
    }

    let mut expired_refresh = Vec::new();
    let mut user_refresh_tokens: Vec<(i64, String)> = Vec::new();
    for item in refresh.iter().map_err(map_storage_err)? {
        let (k, v) = item.map_err(map_storage_err)?;
        let row: RefreshTokenRow = from_json(v.value())?;
        if row.expires_at_ms <= now {
            expired_refresh.push(k.value().to_string());
        } else if row.user_id == user_id {
            user_refresh_tokens.push((row.created_at_ms, k.value().to_string()));
        }
    }
    for k in expired_refresh {
        let _ = refresh.remove(k.as_str()).map_err(map_storage_err)?;
    }
    if user_refresh_tokens.len() > 24 {
        user_refresh_tokens.sort_by_key(|(ts, _)| *ts);
        let remove_count = user_refresh_tokens.len().saturating_sub(24);
        for (_, k) in user_refresh_tokens.into_iter().take(remove_count) {
            let _ = refresh.remove(k.as_str()).map_err(map_storage_err)?;
        }
    }
    Ok(())
}

fn revoke_all_user_tokens(
    access: &mut redb::Table<&str, &str>,
    refresh: &mut redb::Table<&str, &str>,
    user_id: &str,
) -> Result<(), DbError> {
    let mut access_keys = Vec::new();
    for item in access.iter().map_err(map_storage_err)? {
        let (k, v) = item.map_err(map_storage_err)?;
        let row: AccessTokenRow = from_json(v.value())?;
        if row.user_id == user_id {
            access_keys.push(k.value().to_string());
        }
    }
    for k in access_keys {
        let _ = access.remove(k.as_str()).map_err(map_storage_err)?;
    }

    let mut refresh_keys = Vec::new();
    for item in refresh.iter().map_err(map_storage_err)? {
        let (k, v) = item.map_err(map_storage_err)?;
        let row: RefreshTokenRow = from_json(v.value())?;
        if row.user_id == user_id {
            refresh_keys.push(k.value().to_string());
        }
    }
    for k in refresh_keys {
        let _ = refresh.remove(k.as_str()).map_err(map_storage_err)?;
    }
    Ok(())
}

fn generate_temporary_password() -> Result<String, DbError> {
    const ALPHABET: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let mut bytes = [0u8; 12];
    getrandom::fill(&mut bytes).map_err(|e| {
        DbError::Storage(format!("CSPRNG failure generating temporary password: {e}"))
    })?;
    let mut out = String::with_capacity(14);
    for (idx, byte) in bytes.into_iter().enumerate() {
        if idx == 4 || idx == 8 {
            out.push('-');
        }
        let ch = ALPHABET[usize::from(byte & 31)];
        out.push(char::from(ch));
    }
    Ok(out)
}

fn generate_secret_token(prefix: &str) -> Result<String, DbError> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes)
        .map_err(|e| DbError::Storage(format!("CSPRNG failure generating token: {e}")))?;
    Ok(format!("{prefix}_{}", bytes_to_hex(&bytes)))
}

fn hash_password(password: &str) -> Result<String, DbError> {
    Argon2::default()
        .hash_password(password.as_bytes())
        .map(|h| h.to_string())
        .map_err(|e| DbError::Storage(format!("password hashing failed: {e}")))
}

fn verify_password(password: &str, phc_hash: &str) -> Result<(), DbError> {
    let parsed = PasswordHash::new(phc_hash).map_err(|_| DbError::InvalidCredentials)?;
    Argon2::default()
        .verify_password(password.as_bytes(), &parsed)
        .map_err(|_| DbError::InvalidCredentials)
}

fn user_notebook_prefix(user_id: &str) -> String {
    format!("{user_id}\0")
}

fn notebook_key(user_id: &str, notebook_id: &str) -> String {
    format!("{user_id}\0{notebook_id}")
}

fn to_json<T: Serialize>(value: &T) -> Result<String, DbError> {
    serde_json::to_string(value).map_err(|e| DbError::Storage(format!("serialization error: {e}")))
}

fn from_json<T: for<'de> Deserialize<'de>>(raw: &str) -> Result<T, DbError> {
    serde_json::from_str(raw).map_err(|e| DbError::Storage(format!("corrupt database row: {e}")))
}

fn map_tx_err(e: redb::TransactionError) -> DbError {
    DbError::Storage(e.to_string())
}

fn map_table_err(e: redb::TableError) -> DbError {
    DbError::Storage(e.to_string())
}

fn map_storage_err(e: redb::StorageError) -> DbError {
    DbError::Storage(e.to_string())
}

fn map_commit_err(e: redb::CommitError) -> DbError {
    DbError::Storage(e.to_string())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use papercraft_doc::PenPointerStyle;

    struct TempDbDir(std::path::PathBuf);

    impl TempDbDir {
        fn new(label: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "papercraft_server_db_{label}_{}_{}",
                std::process::id(),
                Uuid::new_v4()
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("create temp db dir");
            Self(dir)
        }
    }

    impl Drop for TempDbDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn studio_prefs_pointer_style_roundtrips_and_legacy_row_defaults() {
        let legacy_row_json = serde_json::json!({
            "version": 1,
            "updated_at_ms": 1_700_000_000_000_i64,
            "content_hash": "abc",
            "prefs": {}
        })
        .to_string();
        let legacy_row: StoredPrefsRow =
            from_json(&legacy_row_json).expect("legacy StoredPrefsRow should deserialize");
        let legacy_prefs = legacy_row.prefs.as_ref().expect("legacy prefs present");
        assert_eq!(legacy_prefs.pen_pointer_style, PenPointerStyle::NibRing);
        assert!((legacy_prefs.pen_pointer_scale - 1.0).abs() < 1e-6);
        assert!(!legacy_prefs.hide_pointer_while_writing);

        let temp = TempDbDir::new("pointer_style_prefs");
        let db = ServerDb::open(&temp.0.join("sync.redb")).expect("open temp db");
        let auth = db
            .register_user(
                "pointeruser",
                "strong-password-1",
                Some("Pointer User"),
                Some("TestDesktop"),
                true,
                TokenTtls {
                    access_ttl_ms: 60_000,
                    refresh_ttl_ms: 600_000,
                },
            )
            .expect("register user");

        let custom_prefs = UserStudioConfig {
            pen_pointer_style: PenPointerStyle::Crosshair,
            pen_pointer_scale: 1.8,
            hide_pointer_while_writing: true,
            ..UserStudioConfig::default()
        };
        let push_resp = db
            .push_changes(
                &auth.user.user_id,
                SyncPushRequest {
                    client_cursor: 0,
                    device_name: "TestDesktop".to_string(),
                    changes: Vec::new(),
                    folders: Vec::new(),
                    studio_prefs: Some(LocalPrefsPush {
                        base_version: 0,
                        content_hash: canonical_prefs_hash(&custom_prefs),
                        prefs: Some(custom_prefs),
                        encrypted_prefs_b64: None,
                        ciphertext_sha256: None,
                    }),
                    session_state: None,
                    force_overwrite: false,
                },
                8 * 1024 * 1024,
            )
            .expect("push studio prefs");
        assert_eq!(push_resp.prefs_version, 1);
        assert!(push_resp.prefs_conflict.is_none());

        let pulled = db
            .pull_changes(&auth.user.user_id, 0)
            .expect("pull studio prefs");
        let remote_prefs = pulled.studio_prefs.expect("remote studio prefs present");
        let inner_prefs = remote_prefs.prefs.expect("plaintext prefs present");
        assert_eq!(remote_prefs.version, 1);
        assert_eq!(inner_prefs.pen_pointer_style, PenPointerStyle::Crosshair);
        assert!((inner_prefs.pen_pointer_scale - 1.8).abs() < 1e-6);
        assert!(inner_prefs.hide_pointer_while_writing);
    }

    #[test]
    fn studio_prefs_infinite_background_color_roundtrips_and_legacy_row_defaults() {
        use papercraft_doc::{InfiniteThemeConfig, InfiniteThemePreset, UiTheme};

        let legacy_row_json = serde_json::json!({
            "version": 1,
            "updated_at_ms": 1_700_000_000_000_i64,
            "content_hash": "abc",
            "prefs": {}
        })
        .to_string();
        let legacy_row: StoredPrefsRow =
            from_json(&legacy_row_json).expect("legacy StoredPrefsRow should deserialize");
        let legacy_prefs = legacy_row.prefs.expect("legacy prefs present");
        assert!(legacy_prefs.infinite_theme.toolbar_color.is_none());
        assert!(legacy_prefs.infinite_theme.background_color.is_none());

        let temp = TempDbDir::new("infinite_background_prefs");
        let db = ServerDb::open(&temp.0.join("sync.redb")).expect("open temp db");
        let auth = db
            .register_user(
                "bgthemeuser",
                "strong-password-1",
                Some("Bg Theme User"),
                Some("TestDesktop"),
                true,
                TokenTtls {
                    access_ttl_ms: 60_000,
                    refresh_ttl_ms: 600_000,
                },
            )
            .expect("register user");

        let navy = serde_json::from_value(serde_json::json!({
            "r": 0x1E as f32 / 255.0,
            "g": 0x3A as f32 / 255.0,
            "b": 0x8A as f32 / 255.0,
            "a": 1.0
        }))
        .expect("navy color");
        let blush = serde_json::from_value(serde_json::json!({
            "r": 0xFC as f32 / 255.0,
            "g": 0xE7 as f32 / 255.0,
            "b": 0xF3 as f32 / 255.0,
            "a": 1.0
        }))
        .expect("blush color");
        let cream = serde_json::from_value(serde_json::json!({
            "r": 0xFA as f32 / 255.0,
            "g": 0xF5 as f32 / 255.0,
            "b": 0xEC as f32 / 255.0,
            "a": 1.0
        }))
        .expect("cream color");
        let violet = serde_json::from_value(serde_json::json!({
            "r": 0x7C as f32 / 255.0,
            "g": 0x3A as f32 / 255.0,
            "b": 0xED as f32 / 255.0,
            "a": 1.0
        }))
        .expect("violet color");
        let teal = serde_json::from_value(serde_json::json!({
            "r": 0x24 as f32 / 255.0,
            "g": 0x5F as f32 / 255.0,
            "b": 0x7C as f32 / 255.0,
            "a": 1.0
        }))
        .expect("teal color");
        let custom_prefs = UserStudioConfig {
            theme: UiTheme::Light,
            infinite_theme: InfiniteThemeConfig {
                enabled: true,
                custom_color: Some(violet),
                toolbar_color: Some(navy),
                background_color: Some(blush),
                ..InfiniteThemeConfig::default()
            },
            infinite_theme_presets: vec![InfiniteThemePreset {
                id: "bg_preset_1".to_string(),
                name: "Cream Studio".to_string(),
                base_theme: UiTheme::Light,
                color: teal,
                toolbar_color: Some(teal),
                background_color: Some(cream),
                ..InfiniteThemePreset::default()
            }],
            ..UserStudioConfig::default()
        };
        let push_resp = db
            .push_changes(
                &auth.user.user_id,
                SyncPushRequest {
                    client_cursor: 0,
                    device_name: "TestDesktop".to_string(),
                    changes: Vec::new(),
                    folders: Vec::new(),
                    studio_prefs: Some(LocalPrefsPush {
                        base_version: 0,
                        content_hash: canonical_prefs_hash(&custom_prefs),
                        prefs: Some(custom_prefs),
                        encrypted_prefs_b64: None,
                        ciphertext_sha256: None,
                    }),
                    session_state: None,
                    force_overwrite: false,
                },
                8 * 1024 * 1024,
            )
            .expect("push studio prefs");
        assert_eq!(push_resp.prefs_version, 1);
        assert!(push_resp.prefs_conflict.is_none());

        let pulled = db
            .pull_changes(&auth.user.user_id, 0)
            .expect("pull studio prefs");
        let remote_prefs = pulled.studio_prefs.expect("remote studio prefs present");
        let inner_prefs = remote_prefs.prefs.expect("plaintext prefs present");
        assert_eq!(inner_prefs.infinite_theme.toolbar_color, Some(navy));
        assert_eq!(inner_prefs.infinite_theme.background_color, Some(blush));
        assert_eq!(inner_prefs.infinite_theme_presets.len(), 1);
        assert_eq!(
            inner_prefs.infinite_theme_presets[0].toolbar_color,
            Some(teal)
        );
        assert_eq!(
            inner_prefs.infinite_theme_presets[0].background_color,
            Some(cream)
        );
    }

    #[test]
    fn studio_prefs_unlimited_stickers_and_collections_roundtrip() {
        use papercraft_doc::{InkStroke, PenSettings, SavedElement, StrokeId, StrokeSample};

        let temp = TempDbDir::new("unlimited_stickers_prefs");
        let db = ServerDb::open(&temp.0.join("sync.redb")).expect("open temp db");
        let auth = db
            .register_user(
                "stickeruser",
                "strong-password-1",
                Some("Sticker User"),
                Some("TestDesktop"),
                true,
                TokenTtls {
                    access_ttl_ms: 60_000,
                    refresh_ttl_ms: 600_000,
                },
            )
            .expect("register user");

        let points = vec![
            StrokeSample::from_xy_pressure(1.0, 2.0, 0.5),
            StrokeSample::from_xy_pressure(6.0, 10.0, 0.8),
        ];
        let saved_elements: Vec<SavedElement> = (0..65)
            .map(|i| SavedElement {
                id: format!("el_{i}"),
                name: format!("Sticker {i}"),
                width: 32.0,
                height: 24.0,
                folder_path: Some(format!("Collection {i}")),
                strokes: vec![InkStroke::new(
                    StrokeId(1),
                    PenSettings::default(),
                    points.clone(),
                    points.clone(),
                )],
                ..SavedElement::default()
            })
            .collect();
        let sticker_folders: Vec<String> = (0..140).map(|i| format!("Collection {i}")).collect();
        let custom_prefs = UserStudioConfig {
            saved_elements,
            sticker_folders,
            ..UserStudioConfig::default()
        };
        let push_resp = db
            .push_changes(
                &auth.user.user_id,
                SyncPushRequest {
                    client_cursor: 0,
                    device_name: "TestDesktop".to_string(),
                    changes: Vec::new(),
                    folders: Vec::new(),
                    studio_prefs: Some(LocalPrefsPush {
                        base_version: 0,
                        content_hash: canonical_prefs_hash(&custom_prefs),
                        prefs: Some(custom_prefs),
                        encrypted_prefs_b64: None,
                        ciphertext_sha256: None,
                    }),
                    session_state: None,
                    force_overwrite: false,
                },
                8 * 1024 * 1024,
            )
            .expect("push studio prefs with 65 stickers and 140 collections");
        assert_eq!(push_resp.prefs_version, 1);
        assert!(push_resp.prefs_conflict.is_none());

        let pulled = db
            .pull_changes(&auth.user.user_id, 0)
            .expect("pull studio prefs");
        let remote_prefs = pulled.studio_prefs.expect("remote studio prefs present");
        let inner_prefs = remote_prefs.prefs.expect("plaintext prefs present");
        assert_eq!(inner_prefs.saved_elements.len(), 65);
        assert_eq!(inner_prefs.sticker_folders.len(), 140);
        assert_eq!(
            inner_prefs.saved_elements[64].folder_path.as_deref(),
            Some("Collection 64")
        );
    }

    #[test]
    fn session_state_push_pull_conflict_e2ee_watermark_and_purge() {
        use papercraft_doc::{LogicalSessionState, NotebookViewPosition};
        use papercraft_sync::{AccountDek, AccountKeyContext, ArtifactKind};

        let dir = TempDbDir::new("session_state_db");
        let db = ServerDb::open(&dir.0.join("server.redb")).expect("open db");
        let ttls = TokenTtls {
            access_ttl_ms: 60_000,
            refresh_ttl_ms: 120_000,
        };
        let auth = db
            .register_user_with_email(
                Some("ss@example.com"),
                "ss_user",
                "strong-password-1",
                Some("Session User"),
                Some("DevA"),
                true,
                ttls,
            )
            .expect("register plaintext user");
        let uid = auth.user.user_id.clone();

        assert_eq!(
            db.sync_watermark(&uid).expect("initial watermark"),
            (0, 0, 0)
        );

        let st_v1 = LogicalSessionState::with_notebook(
            "nb-notes-1".to_string(),
            NotebookViewPosition::new(3, Some(1.5), Some([12.0, -34.0])),
            1_700_000_100,
        );
        let push_v1 = db
            .push_changes(
                &uid,
                SyncPushRequest {
                    client_cursor: 0,
                    device_name: "DevA".to_string(),
                    changes: Vec::new(),
                    folders: Vec::new(),
                    studio_prefs: None,
                    session_state: Some(LocalSessionStatePush {
                        base_version: 0,
                        content_hash: canonical_logical_session_hash(&st_v1),
                        state: Some(st_v1.clone()),
                        encrypted_state_b64: None,
                        ciphertext_sha256: None,
                    }),
                    force_overwrite: false,
                },
                8 * 1024 * 1024,
            )
            .expect("push v1 session state");
        assert_eq!(push_v1.session_state_version, 1);
        assert!(push_v1.session_state_conflict.is_none());
        assert_eq!(
            db.sync_watermark(&uid).expect("watermark after v1"),
            (0, 0, 1)
        );

        let pulled = db.pull_changes(&uid, 0).expect("pull v1");
        let pulled_json = serde_json::to_string(&pulled).expect("serialize pull");
        for forbidden in [
            "normal_geometry",
            "last_monitor",
            "outer_x",
            "outer_y",
            "frame_chrome_size",
            "maximized",
            "coordinate_space",
        ] {
            assert!(
                !pulled_json.contains(forbidden),
                "SyncPullResponse must never contain desktop window field `{forbidden}`"
            );
        }
        let remote_ss = pulled.session_state.expect("session state present");
        assert_eq!(remote_ss.version, 1);
        assert_eq!(remote_ss.state, Some(st_v1.clone()));

        // Stale base_version returns conflict without overwriting server state.
        let st_stale = LogicalSessionState::with_notebook(
            "nb-notes-2".to_string(),
            NotebookViewPosition::new(0, Some(1.0), Some([0.0, 0.0])),
            1_700_000_200,
        );
        let push_conflict = db
            .push_changes(
                &uid,
                SyncPushRequest {
                    client_cursor: 0,
                    device_name: "DevB".to_string(),
                    changes: Vec::new(),
                    folders: Vec::new(),
                    studio_prefs: None,
                    session_state: Some(LocalSessionStatePush {
                        base_version: 0,
                        content_hash: canonical_logical_session_hash(&st_stale),
                        state: Some(st_stale),
                        encrypted_state_b64: None,
                        ciphertext_sha256: None,
                    }),
                    force_overwrite: false,
                },
                8 * 1024 * 1024,
            )
            .expect("stale push yields conflict record");
        assert_eq!(push_conflict.session_state_version, 1);
        let conflict = push_conflict
            .session_state_conflict
            .expect("conflict record present");
        assert_eq!(conflict.state, Some(st_v1));

        // Permanent user deletion removes session state row cleanly.
        let _ = db
            .delete_user_permanently(&uid)
            .expect("delete user permanently");
        assert!(matches!(
            db.sync_watermark(&uid),
            Err(DbError::Unauthorized)
        ));

        // Encrypted account rejects plaintext session_state and accepts valid PCE1 blob.
        let enc_auth = db
            .register_user_with_email_and_mode(
                Some("enc_ss@example.com"),
                "enc_ss",
                "strong-password-1",
                Some("Enc Session"),
                Some("DevA"),
                true,
                ttls,
                Some(AccountEncryptionMode::ServerManaged),
            )
            .expect("register encrypted user");
        let enc_uid = enc_auth.user.user_id.clone();
        let st_plain = LogicalSessionState::with_notebook(
            "nb-enc-1".to_string(),
            NotebookViewPosition::new(2, Some(1.25), Some([5.0, 10.0])),
            1_700_000_300,
        );
        let err = db
            .push_changes(
                &enc_uid,
                SyncPushRequest {
                    client_cursor: 0,
                    device_name: "DevA".to_string(),
                    changes: Vec::new(),
                    folders: Vec::new(),
                    studio_prefs: None,
                    session_state: Some(LocalSessionStatePush {
                        base_version: 0,
                        content_hash: canonical_logical_session_hash(&st_plain),
                        state: Some(st_plain.clone()),
                        encrypted_state_b64: None,
                        ciphertext_sha256: None,
                    }),
                    force_overwrite: false,
                },
                8 * 1024 * 1024,
            )
            .expect_err("encrypted account must reject plaintext session_state");
        assert!(matches!(err, DbError::E2eeRequired));

        let dek = AccountDek::generate().expect("gen dek");
        let kctx = AccountKeyContext::new(&enc_uid, 1, Arc::new(dek));
        let sealed = kctx
            .seal(
                ArtifactKind::ServerSessionStateBlob,
                "session_state",
                &serde_json::to_vec(&st_plain).expect("encode json"),
            )
            .expect("seal session state");
        let ct_sha = sha256_hex(&sealed);
        let b64 = BASE64_STD.encode(&sealed);
        let enc_push = db
            .push_changes(
                &enc_uid,
                SyncPushRequest {
                    client_cursor: 0,
                    device_name: "DevA".to_string(),
                    changes: Vec::new(),
                    folders: Vec::new(),
                    studio_prefs: None,
                    session_state: Some(LocalSessionStatePush {
                        base_version: 0,
                        content_hash: ct_sha.clone(),
                        state: None,
                        encrypted_state_b64: Some(b64.clone()),
                        ciphertext_sha256: Some(ct_sha.clone()),
                    }),
                    force_overwrite: false,
                },
                8 * 1024 * 1024,
            )
            .expect("push encrypted session state");
        assert_eq!(enc_push.session_state_version, 1);
        let enc_pull = db.pull_changes(&enc_uid, 0).expect("pull encrypted");
        let enc_rec = enc_pull.session_state.expect("encrypted record present");
        assert!(enc_rec.state.is_none());
        assert_eq!(enc_rec.encrypted_state_b64.as_deref(), Some(b64.as_str()));
        assert_eq!(enc_rec.ciphertext_sha256.as_deref(), Some(ct_sha.as_str()));
    }
}

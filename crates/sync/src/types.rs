use crate::merge::{DocumentMergeBase, PageElementFingerprints};
use papercraft_doc::{
    Document, INFINITE_PRESETS_MIGRATION_REV, InfiniteThemeConfig, InfiniteThemePreset,
    ToolbarPosition, UiTheme, UserStudioConfig, default_legacy_infinite_presets_rev,
    migrate_infinite_appearance_presets,
};
use papercraft_sync_protocol::{
    AcceptedFolderSync, AcceptedNotebookSync, AccountEncryptionMode, DEFAULT_SERVER_URL,
    LocalFolderChange, LocalPrefsPush, LocalSessionStatePush, ProtocolError, RemoteFolderRecord,
    RemotePrefsRecord, RemoteSessionStateRecord, ServerCompatibilityStatus, UserProfile,
    normalize_server_url, now_unix_ms, sanitize_server_id,
};
use serde::{Deserialize, Serialize};
use thiserror::Error;

pub const GLOBAL_SYNC_FILE: &str = "active_session.json";
pub const SYNC_MANIFEST_FILE: &str = "sync_manifest.json";
pub const ACCOUNTS_DIR: &str = "accounts";
pub const PROFILES_DIR: &str = "profiles";
pub const MAX_PROFILE_NICKNAME_LEN: usize = 48;
pub const MAX_REMEMBERED_SERVER_ACCOUNTS: usize = 32;
pub const SYNC_MANIFEST_SCHEMA_VERSION: u32 = 3;

/// Explicit presentation revision for the initial Welcome Banner modal.
/// Keep unchanged across normal app updates so each user sees the modal once;
/// increment only when explicitly reactivating it for everyone in a future release.
pub const WELCOME_BANNER_NOTICE_REVISION: u32 = 1;
/// Explicit presentation revision for the initial Data & Privacy notice modal.
/// Keep unchanged across normal app updates so each user sees the modal once;
/// increment only when explicitly reactivating it for everyone in a future release.
pub const FIRST_NOTEBOOK_DATA_NOTICE_REVISION: u32 = 1;
/// Explicit presentation revision for the Infinite theme presentation modal.
/// Revision `2` reactivates the modal once for this release; keep unchanged in future
/// releases so each user sees the modal once.
pub const INFINITE_THEME_NOTICE_REVISION: u32 = 2;

/// Strict ownership boundary for local profiles and Offline-First server accounts.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", content = "id")]
pub enum OwnerId {
    LocalProfile(String),
    CloudUser(String),
}

impl OwnerId {
    pub fn as_key(&self) -> String {
        match self {
            Self::LocalProfile(id) => format!("local:{id}"),
            Self::CloudUser(id) => format!("cloud:{id}"),
        }
    }

    pub fn is_cloud(&self) -> bool {
        matches!(self, Self::CloudUser(_))
    }
}

/// Client-side local workspace profile stored exclusively on this device.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalProfile {
    pub local_profile_id: String,
    pub nickname: String,
    pub created_at_ms: i64,
    #[serde(default)]
    pub last_used_at_ms: i64,
}

/// Device-local metadata shortcut for a server account stored alongside Offline-First caches.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RememberedServerAccount {
    pub user_id: String,
    pub server_url: String,
    pub username: String,
    #[serde(default)]
    pub email: Option<String>,
    pub display_name: String,
    #[serde(default)]
    pub last_used_at_ms: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server_id: Option<String>,
    #[serde(default)]
    pub encryption_mode: AccountEncryptionMode,
}

impl RememberedServerAccount {
    pub fn from_session(auth: &ActiveAccountSession) -> Self {
        let server_url = normalize_server_url(&auth.server_url)
            .unwrap_or_else(|_| auth.server_url.trim().to_string());
        let email = auth
            .user
            .email
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        Self {
            user_id: auth.user.user_id.trim().to_string(),
            server_url,
            username: auth.user.username.trim().to_string(),
            email,
            display_name: auth.user.display_name.trim().to_string(),
            last_used_at_ms: auth.last_auth_ms,
            server_id: auth.server_id.as_deref().and_then(sanitize_server_id),
            encryption_mode: auth.user.effective_encryption_mode(),
        }
    }

    pub fn primary_label(&self) -> String {
        let disp = self.display_name.trim();
        if !disp.is_empty() {
            return disp.to_string();
        }
        if let Some(ref email) = self.email
            && !email.trim().is_empty()
        {
            return email.trim().to_string();
        }
        format!("@{}", self.username)
    }

    pub fn login_identifier(&self) -> &str {
        if let Some(ref email) = self.email
            && !email.trim().is_empty()
        {
            return email.trim();
        }
        &self.username
    }

    /// Returns the account's normalized non-empty email for email-only authentication.
    pub fn login_email(&self) -> Option<&str> {
        self.email
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    }
}

/// Explicit per-entity live status surfaced in UI badges.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum EntitySyncStatus {
    #[default]
    LocalOnly,
    PendingPush,
    Synced,
    SyncError,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActiveAccountSession {
    pub server_url: String,
    pub user: UserProfile,
    pub access_token: String,
    pub refresh_token: String,
    pub access_expires_at_ms: i64,
    pub refresh_expires_at_ms: i64,
    pub device_name: String,
    pub last_auth_ms: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server_id: Option<String>,
}

/// Returns `true` when two server URLs normalize to the same canonical base URL.
pub fn server_urls_equivalent(a: &str, b: &str) -> bool {
    let na = normalize_server_url(a).unwrap_or_else(|_| a.trim().trim_end_matches('/').to_string());
    let nb = normalize_server_url(b).unwrap_or_else(|_| b.trim().trim_end_matches('/').to_string());
    na.eq_ignore_ascii_case(&nb)
}

fn parse_normalized_server_parts(raw: &str) -> Option<(String, String, u16, String)> {
    let norm = normalize_server_url(raw).ok()?;
    let (scheme, rest) = norm.split_once("://")?;
    let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
    let default_port = if scheme == "https" { 443 } else { 80 };
    let (host, port) = if let Some(inner) = authority.strip_prefix('[') {
        let (addr, after) = inner.split_once(']')?;
        let port = after
            .strip_prefix(':')
            .and_then(|p| p.parse::<u16>().ok())
            .unwrap_or(default_port);
        (format!("[{}]", addr.to_ascii_lowercase()), port)
    } else if let Some((h, port_str)) = authority.rsplit_once(':') {
        let port = port_str.parse::<u16>().unwrap_or(default_port);
        (h.to_ascii_lowercase(), port)
    } else {
        (authority.to_ascii_lowercase(), default_port)
    };
    Some((scheme.to_string(), host, port, path.to_string()))
}

fn is_loopback_host(host: &str) -> bool {
    matches!(host, "localhost" | "127.0.0.1" | "[::1]")
}

/// Returns `true` when both URLs target loopback hosts (`localhost`, `127.0.0.1`, `[::1]`)
/// with identical scheme, effective port, and path.
pub fn server_urls_same_loopback_port(a: &str, b: &str) -> bool {
    let Some((sa, ha, pa, path_a)) = parse_normalized_server_parts(a) else {
        return false;
    };
    let Some((sb, hb, pb, path_b)) = parse_normalized_server_parts(b) else {
        return false;
    };
    sa == sb && pa == pb && path_a == path_b && is_loopback_host(&ha) && is_loopback_host(&hb)
}

fn clean_opt_str(raw: Option<&str>) -> Option<&str> {
    raw.map(str::trim).filter(|s| !s.is_empty())
}

/// Compares account login identities using case-insensitive email when both have emails,
/// or case-insensitive username when neither has an email.
pub fn same_account_login_identity(
    email_a: Option<&str>,
    username_a: &str,
    email_b: Option<&str>,
    username_b: &str,
) -> bool {
    match (clean_opt_str(email_a), clean_opt_str(email_b)) {
        (Some(ea), Some(eb)) => ea.eq_ignore_ascii_case(eb),
        (None, None) => {
            let ua = username_a.trim();
            let ub = username_b.trim();
            !ua.is_empty() && ua.eq_ignore_ascii_case(ub)
        }
        _ => false,
    }
}

fn is_uuid_v4(raw: &str) -> bool {
    uuid::Uuid::parse_str(raw.trim()).is_ok_and(|u| u.get_version_num() == 4)
}

/// Returns `true` when `candidate` represents the same physical user account as `canonical`
/// (exact match, same URL with stale `user_id`, or alias URL pointing to the same server).
pub fn is_duplicate_remembered_account(
    canonical: &RememberedServerAccount,
    candidate: &RememberedServerAccount,
) -> bool {
    let same_url = server_urls_equivalent(&canonical.server_url, &candidate.server_url);
    let same_uid = canonical.user_id == candidate.user_id;
    if same_url && same_uid {
        return true;
    }
    let same_identity = same_account_login_identity(
        canonical.email.as_deref(),
        &canonical.username,
        candidate.email.as_deref(),
        &candidate.username,
    );
    if same_url && !same_uid {
        return same_identity;
    }
    if !same_url && same_uid {
        let sid_a = canonical.server_id.as_deref().and_then(sanitize_server_id);
        let sid_b = candidate.server_id.as_deref().and_then(sanitize_server_id);
        if let (Some(s1), Some(s2)) = (sid_a, sid_b) {
            return s1 == s2;
        }
        return same_identity
            && (server_urls_same_loopback_port(&canonical.server_url, &candidate.server_url)
                || is_uuid_v4(&canonical.user_id));
    }
    false
}

/// Identifies which Offline-First workspace is currently active on this device.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ActiveWorkspaceTarget {
    #[default]
    Local,
    Cloud {
        server_url: String,
        user_id: String,
    },
}

/// Per-account local notebook storage location mode.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum StorageLocation {
    /// Automatic isolated subfolder inside the application data directory.
    #[default]
    Default,
    /// User-chosen filesystem folder used directly for `.pcraft` files and account metadata.
    CustomPath { path: std::path::PathBuf },
    /// Android Storage Access Framework persistable tree URI.
    CustomUri {
        uri: String,
        #[serde(default)]
        display_label: String,
    },
    /// iOS/iPadOS security-scoped folder bookmark identifier stored outside the target folder.
    SecurityScopedBookmark {
        bookmark_id: String,
        #[serde(default)]
        display_label: String,
    },
}

impl StorageLocation {
    #[must_use]
    pub const fn is_default(&self) -> bool {
        matches!(self, Self::Default)
    }

    #[must_use]
    pub const fn is_custom(&self) -> bool {
        !self.is_default()
    }
}

/// Device-local association between an [`OwnerId`] and its custom local storage location.
/// Persisted strictly in app-private storage (`active_session.json`), never inside account folders.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountStorageBinding {
    pub owner_id: OwnerId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server_url: Option<String>,
    pub location: StorageLocation,
    #[serde(default)]
    pub updated_at_ms: i64,
}

impl AccountStorageBinding {
    #[must_use]
    pub fn matches_owner(&self, owner: &OwnerId, server_url: Option<&str>) -> bool {
        if &self.owner_id != owner {
            return false;
        }
        match owner {
            OwnerId::LocalProfile(_) => true,
            OwnerId::CloudUser(_) => match (self.server_url.as_deref(), server_url) {
                (Some(a), Some(b)) => server_urls_equivalent(a, b),
                (None, _) | (_, None) => true,
            },
        }
    }
}

fn default_skip_account_picker_on_startup() -> bool {
    true
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GlobalSyncState {
    pub server_url: String,
    #[serde(default)]
    pub server_configured: bool,
    pub device_name: String,
    /// Legacy persisted session field retained deserialize-only so upgrades migrate it into
    /// `cached_server_sessions` and `remembered_server_accounts`.
    #[serde(default, skip_serializing, rename = "session")]
    pub legacy_session: Option<ActiveAccountSession>,
    #[serde(default)]
    pub cached_server_sessions: Vec<ActiveAccountSession>,
    #[serde(default)]
    pub active_workspace: ActiveWorkspaceTarget,
    #[serde(default)]
    pub remembered_server_accounts: Vec<RememberedServerAccount>,
    #[serde(default)]
    pub local_profiles: Vec<LocalProfile>,
    #[serde(default)]
    pub active_local_profile_id: String,
    #[serde(default)]
    pub needs_initial_nickname: bool,
    #[serde(default)]
    pub welcome_banner_seen: bool,
    #[serde(default)]
    pub welcome_banner_seen_version: Option<String>,
    #[serde(default)]
    pub welcome_banner_seen_revision: u32,
    #[serde(default)]
    pub first_notebook_data_notice_seen: bool,
    #[serde(default)]
    pub first_notebook_data_notice_seen_version: Option<String>,
    #[serde(default)]
    pub first_notebook_data_notice_seen_revision: u32,
    #[serde(default)]
    pub infinite_theme_notice_seen: bool,
    #[serde(default)]
    pub infinite_theme_notice_seen_version: Option<String>,
    #[serde(default)]
    pub infinite_theme_notice_seen_revision: u32,
    #[serde(default = "default_skip_account_picker_on_startup")]
    pub skip_account_picker_on_startup: bool,
    #[serde(default)]
    pub sync_theme: bool,
    #[serde(default)]
    pub sync_theme_updated_at_ms: i64,
    #[serde(default)]
    pub sync_toolbar_position: bool,
    #[serde(default)]
    pub sync_toolbar_position_updated_at_ms: i64,
    #[serde(default)]
    pub sync_ui_scale: bool,
    #[serde(default)]
    pub sync_ui_scale_updated_at_ms: i64,
    #[serde(default)]
    pub sync_session_state: bool,
    #[serde(default)]
    pub sync_session_state_updated_at_ms: i64,
    #[serde(default)]
    pub client_id: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub account_storage_bindings: Vec<AccountStorageBinding>,
}

impl GlobalSyncState {
    pub fn with_defaults(device_name: String) -> Self {
        Self {
            server_url: DEFAULT_SERVER_URL.to_string(),
            server_configured: false,
            device_name,
            legacy_session: None,
            cached_server_sessions: Vec::new(),
            active_workspace: ActiveWorkspaceTarget::Local,
            remembered_server_accounts: Vec::new(),
            local_profiles: Vec::new(),
            active_local_profile_id: String::new(),
            needs_initial_nickname: false,
            welcome_banner_seen: false,
            welcome_banner_seen_version: None,
            welcome_banner_seen_revision: 0,
            first_notebook_data_notice_seen: false,
            first_notebook_data_notice_seen_version: None,
            first_notebook_data_notice_seen_revision: 0,
            infinite_theme_notice_seen: false,
            infinite_theme_notice_seen_version: None,
            infinite_theme_notice_seen_revision: 0,
            skip_account_picker_on_startup: default_skip_account_picker_on_startup(),
            sync_theme: false,
            sync_theme_updated_at_ms: 0,
            sync_toolbar_position: false,
            sync_toolbar_position_updated_at_ms: 0,
            sync_ui_scale: false,
            sync_ui_scale_updated_at_ms: 0,
            sync_session_state: false,
            sync_session_state_updated_at_ms: 0,
            client_id: uuid::Uuid::new_v4().to_string(),
            account_storage_bindings: Vec::new(),
        }
    }

    /// Migrates any legacy single-session field into Offline-First cached sessions and shortcuts.
    pub fn migrate_legacy_session(&mut self) -> bool {
        let Some(old) = self.legacy_session.take() else {
            return false;
        };
        if !old.user.user_id.trim().is_empty() && !old.user.username.trim().is_empty() {
            self.remember_server_account(&old);
            self.upsert_cached_server_session(old);
        }
        true
    }

    /// Saves or refreshes an authenticated server session on this device for Offline-First access.
    pub fn upsert_cached_server_session(&mut self, mut auth: ActiveAccountSession) {
        let norm_url =
            normalize_server_url(&auth.server_url).unwrap_or_else(|_| auth.server_url.clone());
        let user_id = auth.user.user_id.trim().to_string();
        let username = auth.user.username.trim().to_string();
        if user_id.is_empty() || username.is_empty() {
            return;
        }
        let existing_sid = self
            .cached_server_sessions
            .iter()
            .find(|entry| {
                entry.user.user_id == user_id
                    && server_urls_equivalent(&entry.server_url, &norm_url)
            })
            .and_then(|entry| entry.server_id.as_deref().and_then(sanitize_server_id))
            .or_else(|| {
                self.remembered_server_accounts
                    .iter()
                    .find(|entry| {
                        entry.user_id == user_id
                            && server_urls_equivalent(&entry.server_url, &norm_url)
                    })
                    .and_then(|entry| entry.server_id.as_deref().and_then(sanitize_server_id))
            });
        auth.server_url = norm_url.clone();
        auth.user.user_id = user_id.clone();
        auth.user.username = username;
        auth.server_id = auth
            .server_id
            .as_deref()
            .and_then(sanitize_server_id)
            .or(existing_sid);
        self.cached_server_sessions.retain(|entry| {
            !(entry.user.user_id == user_id && server_urls_equivalent(&entry.server_url, &norm_url))
        });
        self.cached_server_sessions.insert(0, auth);
        self.cached_server_sessions
            .truncate(MAX_REMEMBERED_SERVER_ACCOUNTS);
    }

    /// Looks up a previously signed-in server session cached on this device.
    pub fn cached_server_session(
        &self,
        server_url: &str,
        user_id: &str,
    ) -> Option<&ActiveAccountSession> {
        let norm_url =
            normalize_server_url(server_url).unwrap_or_else(|_| server_url.trim().to_string());
        let clean_uid = user_id.trim();
        self.cached_server_sessions.iter().find(|entry| {
            entry.user.user_id == clean_uid && server_urls_equivalent(&entry.server_url, &norm_url)
        })
    }

    /// Returns `true` when `(server_url, user_id)` has a cached local workspace session on this device.
    pub fn has_cached_server_session(&self, server_url: &str, user_id: &str) -> bool {
        self.cached_server_session(server_url, user_id).is_some()
    }

    /// Removes the cached session tokens for `(server_url, user_id)` when signing out explicitly or forgetting.
    pub fn remove_cached_server_session(
        &mut self,
        server_url: &str,
        user_id: &str,
    ) -> Option<ActiveAccountSession> {
        let norm_url =
            normalize_server_url(server_url).unwrap_or_else(|_| server_url.trim().to_string());
        let clean_uid = user_id.trim();
        let pos = self.cached_server_sessions.iter().position(|entry| {
            entry.user.user_id == clean_uid && server_urls_equivalent(&entry.server_url, &norm_url)
        })?;
        Some(self.cached_server_sessions.remove(pos))
    }

    /// Records or refreshes a server account shortcut alongside its Offline-First workspace cache.
    pub fn remember_server_account(&mut self, auth: &ActiveAccountSession) {
        let norm_url =
            normalize_server_url(&auth.server_url).unwrap_or_else(|_| auth.server_url.clone());
        let user_id = auth.user.user_id.trim().to_string();
        let username = auth.user.username.trim().to_string();
        if user_id.is_empty() || username.is_empty() {
            return;
        }
        let email = auth
            .user
            .email
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let display_name = auth.user.display_name.trim().to_string();
        let existing_sid = self
            .remembered_server_accounts
            .iter()
            .find(|entry| {
                entry.user_id == user_id && server_urls_equivalent(&entry.server_url, &norm_url)
            })
            .and_then(|entry| entry.server_id.as_deref().and_then(sanitize_server_id))
            .or_else(|| {
                self.cached_server_sessions
                    .iter()
                    .find(|entry| {
                        entry.user.user_id == user_id
                            && server_urls_equivalent(&entry.server_url, &norm_url)
                    })
                    .and_then(|entry| entry.server_id.as_deref().and_then(sanitize_server_id))
            });
        let server_id = auth
            .server_id
            .as_deref()
            .and_then(sanitize_server_id)
            .or(existing_sid);
        self.remembered_server_accounts.retain(|entry| {
            !(entry.user_id == user_id && server_urls_equivalent(&entry.server_url, &norm_url))
        });
        self.remembered_server_accounts.insert(
            0,
            RememberedServerAccount {
                user_id,
                server_url: norm_url,
                username,
                email,
                display_name,
                last_used_at_ms: now_unix_ms(),
                server_id,
                encryption_mode: auth.user.effective_encryption_mode(),
            },
        );
        self.remembered_server_accounts
            .truncate(MAX_REMEMBERED_SERVER_ACCOUNTS);
    }

    /// Removes the local shortcut and cached session for `(server_url, user_id)` without altering server data.
    pub fn forget_server_account(&mut self, server_url: &str, user_id: &str) -> bool {
        let norm_url =
            normalize_server_url(server_url).unwrap_or_else(|_| server_url.trim().to_string());
        let clean_uid = user_id.trim();
        let before = self.remembered_server_accounts.len();
        self.remembered_server_accounts.retain(|entry| {
            !(entry.user_id == clean_uid && server_urls_equivalent(&entry.server_url, &norm_url))
        });
        let removed_cached = self
            .remove_cached_server_session(&norm_url, clean_uid)
            .is_some();
        if let ActiveWorkspaceTarget::Cloud {
            server_url: ref cur_url,
            user_id: ref cur_uid,
        } = self.active_workspace
            && cur_uid == clean_uid
            && server_urls_equivalent(cur_url, &norm_url)
        {
            self.active_workspace = ActiveWorkspaceTarget::Local;
        }
        self.remembered_server_accounts.len() != before || removed_cached
    }

    pub fn has_saved_local_accounts(&self) -> bool {
        !self.needs_initial_nickname && !self.local_profiles.is_empty()
    }

    pub fn saved_local_profiles(&self) -> &[LocalProfile] {
        if self.needs_initial_nickname {
            &[]
        } else {
            &self.local_profiles
        }
    }

    pub fn accessible_local_profiles(&self) -> Vec<&LocalProfile> {
        self.saved_local_profiles().iter().collect()
    }

    pub fn active_local_profile(&self) -> Option<&LocalProfile> {
        self.local_profiles
            .iter()
            .find(|p| p.local_profile_id == self.active_local_profile_id)
            .or_else(|| self.local_profiles.first())
    }

    /// Sanitizes onboarding notice dismissal markers and migrates legacy seen state to revision `1`.
    pub fn sanitize_release_notices(&mut self) {
        sanitize_notice_entry(
            &mut self.welcome_banner_seen,
            &mut self.welcome_banner_seen_version,
            &mut self.welcome_banner_seen_revision,
        );
        sanitize_notice_entry(
            &mut self.first_notebook_data_notice_seen,
            &mut self.first_notebook_data_notice_seen_version,
            &mut self.first_notebook_data_notice_seen_revision,
        );
        sanitize_notice_entry(
            &mut self.infinite_theme_notice_seen,
            &mut self.infinite_theme_notice_seen_version,
            &mut self.infinite_theme_notice_seen_revision,
        );
    }

    /// Merges onboarding modal dismissal markers from `other` without regressing revisions or versions.
    pub fn merge_release_notices_from(&mut self, other: &Self) {
        merge_notice_entry(
            &mut self.welcome_banner_seen,
            &mut self.welcome_banner_seen_version,
            &mut self.welcome_banner_seen_revision,
            other.welcome_banner_seen,
            other.welcome_banner_seen_version.as_deref(),
            other.welcome_banner_seen_revision,
        );
        merge_notice_entry(
            &mut self.first_notebook_data_notice_seen,
            &mut self.first_notebook_data_notice_seen_version,
            &mut self.first_notebook_data_notice_seen_revision,
            other.first_notebook_data_notice_seen,
            other.first_notebook_data_notice_seen_version.as_deref(),
            other.first_notebook_data_notice_seen_revision,
        );
        merge_notice_entry(
            &mut self.infinite_theme_notice_seen,
            &mut self.infinite_theme_notice_seen_version,
            &mut self.infinite_theme_notice_seen_revision,
            other.infinite_theme_notice_seen,
            other.infinite_theme_notice_seen_version.as_deref(),
            other.infinite_theme_notice_seen_revision,
        );
    }

    /// Clamps device-local preference sync timestamps to valid non-negative bounds.
    pub fn sanitize_preference_sync_flags(&mut self) {
        self.sync_theme_updated_at_ms = self.sync_theme_updated_at_ms.max(0);
        self.sync_toolbar_position_updated_at_ms = self.sync_toolbar_position_updated_at_ms.max(0);
        self.sync_ui_scale_updated_at_ms = self.sync_ui_scale_updated_at_ms.max(0);
        self.sync_session_state_updated_at_ms = self.sync_session_state_updated_at_ms.max(0);
    }

    /// Merges per-device preference sync switches from `other` (e.g. another browser tab on the
    /// same device), preferring whichever toggle carries the newer monotonic timestamp.
    pub fn merge_preference_sync_flags_from(&mut self, other: &Self) {
        if other.sync_theme_updated_at_ms > self.sync_theme_updated_at_ms {
            self.sync_theme = other.sync_theme;
            self.sync_theme_updated_at_ms = other.sync_theme_updated_at_ms;
        }
        if other.sync_toolbar_position_updated_at_ms > self.sync_toolbar_position_updated_at_ms {
            self.sync_toolbar_position = other.sync_toolbar_position;
            self.sync_toolbar_position_updated_at_ms = other.sync_toolbar_position_updated_at_ms;
        }
        if other.sync_ui_scale_updated_at_ms > self.sync_ui_scale_updated_at_ms {
            self.sync_ui_scale = other.sync_ui_scale;
            self.sync_ui_scale_updated_at_ms = other.sync_ui_scale_updated_at_ms;
        }
        if other.sync_session_state_updated_at_ms > self.sync_session_state_updated_at_ms {
            self.sync_session_state = other.sync_session_state;
            self.sync_session_state_updated_at_ms = other.sync_session_state_updated_at_ms;
        }
    }

    /// Looks up any custom local storage binding for `(owner, server_url)`.
    #[must_use]
    pub fn storage_binding_for(
        &self,
        owner: &OwnerId,
        server_url: Option<&str>,
    ) -> Option<&AccountStorageBinding> {
        // Prefer an exact server-scoped match for cloud users before falling back to unscoped entries.
        if let (OwnerId::CloudUser(_), Some(url)) = (owner, server_url)
            && let Some(exact) = self.account_storage_bindings.iter().find(|b| {
                &b.owner_id == owner
                    && b.server_url
                        .as_deref()
                        .is_some_and(|bu| server_urls_equivalent(bu, url))
            })
        {
            return Some(exact);
        }
        self.account_storage_bindings
            .iter()
            .find(|b| b.matches_owner(owner, server_url))
    }

    /// Sets or clears (`StorageLocation::Default`) the custom storage binding for `(owner, server_url)`.
    pub fn set_storage_binding(
        &mut self,
        owner: OwnerId,
        server_url: Option<String>,
        location: StorageLocation,
    ) {
        let norm_url = server_url.and_then(|u| {
            let trimmed = u.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(normalize_server_url(trimmed).unwrap_or_else(|_| trimmed.to_string()))
            }
        });
        self.account_storage_bindings
            .retain(|b| !b.matches_owner(&owner, norm_url.as_deref()));
        if !location.is_default() {
            self.account_storage_bindings.push(AccountStorageBinding {
                owner_id: owner,
                server_url: norm_url,
                location,
                updated_at_ms: now_unix_ms(),
            });
        }
    }

    /// Removes and returns any custom storage binding associated with `(owner, server_url)`.
    pub fn remove_storage_binding(
        &mut self,
        owner: &OwnerId,
        server_url: Option<&str>,
    ) -> Option<AccountStorageBinding> {
        let pos = self
            .account_storage_bindings
            .iter()
            .position(|b| b.matches_owner(owner, server_url))?;
        Some(self.account_storage_bindings.remove(pos))
    }

    /// Transfers an existing custom storage binding from one owner to another (e.g., local profile
    /// converted to a synced server account). Returns `true` if a custom binding was transferred.
    pub fn transfer_storage_binding(
        &mut self,
        from_owner: &OwnerId,
        from_server: Option<&str>,
        to_owner: OwnerId,
        to_server: Option<String>,
    ) -> bool {
        let Some(existing) = self.remove_storage_binding(from_owner, from_server) else {
            return false;
        };
        if existing.location.is_default() {
            return false;
        }
        self.set_storage_binding(to_owner, to_server, existing.location);
        true
    }

    /// Normalizes persisted storage bindings, dropping empty or malformed custom entries.
    pub fn sanitize_storage_bindings(&mut self) {
        let mut clean = Vec::with_capacity(self.account_storage_bindings.len());
        for mut b in std::mem::take(&mut self.account_storage_bindings) {
            b.updated_at_ms = b.updated_at_ms.max(0);
            b.server_url = match &b.owner_id {
                OwnerId::LocalProfile(_) => None,
                OwnerId::CloudUser(_) => b.server_url.take().and_then(|u| {
                    let trimmed = u.trim();
                    if trimmed.is_empty() {
                        None
                    } else {
                        Some(normalize_server_url(trimmed).unwrap_or_else(|_| trimmed.to_string()))
                    }
                }),
            };
            let valid = match &mut b.location {
                StorageLocation::Default => false,
                StorageLocation::CustomPath { path } => !path.as_os_str().is_empty(),
                StorageLocation::CustomUri { uri, display_label } => {
                    *uri = uri.trim().to_string();
                    *display_label = display_label.trim().to_string();
                    !uri.is_empty()
                }
                StorageLocation::SecurityScopedBookmark {
                    bookmark_id,
                    display_label,
                } => {
                    *bookmark_id = bookmark_id.trim().to_string();
                    *display_label = display_label.trim().to_string();
                    !bookmark_id.is_empty()
                }
            };
            if !valid {
                continue;
            }
            if let Some(existing) = clean.iter_mut().find(|e: &&mut AccountStorageBinding| {
                e.matches_owner(&b.owner_id, b.server_url.as_deref())
            }) {
                if b.updated_at_ms >= existing.updated_at_ms {
                    *existing = b;
                }
            } else {
                clean.push(b);
            }
        }
        self.account_storage_bindings = clean;
    }

    /// Merges storage bindings from another `GlobalSyncState`, keeping newer timestamps per owner.
    pub fn merge_storage_bindings_from(&mut self, other: &Self) {
        for incoming in &other.account_storage_bindings {
            if let Some(existing) = self
                .account_storage_bindings
                .iter_mut()
                .find(|e| e.matches_owner(&incoming.owner_id, incoming.server_url.as_deref()))
            {
                if incoming.updated_at_ms > existing.updated_at_ms {
                    *existing = incoming.clone();
                }
            } else if incoming.location.is_custom() {
                self.account_storage_bindings.push(incoming.clone());
            }
        }
        self.sanitize_storage_bindings();
    }
}

/// Resolves the effective notice presentation revision, migrating legacy one-time or
/// per-release dismissal flags to baseline revision `1`.
#[must_use]
pub fn effective_notice_revision(
    seen: bool,
    seen_version: Option<&str>,
    seen_revision: u32,
) -> u32 {
    if seen_revision > 0 {
        seen_revision
    } else if seen || seen_version.and_then(sanitize_release_version).is_some() {
        1
    } else {
        0
    }
}

fn sanitize_notice_entry(
    seen: &mut bool,
    seen_version: &mut Option<String>,
    seen_revision: &mut u32,
) {
    *seen_version = seen_version.as_deref().and_then(sanitize_release_version);
    *seen_revision = effective_notice_revision(*seen, seen_version.as_deref(), *seen_revision);
    if *seen_revision > 0 {
        *seen = true;
    }
}

fn merge_notice_entry(
    seen: &mut bool,
    seen_version: &mut Option<String>,
    seen_revision: &mut u32,
    other_seen: bool,
    other_version: Option<&str>,
    other_revision: u32,
) {
    let left_rev = effective_notice_revision(*seen, seen_version.as_deref(), *seen_revision);
    let right_rev = effective_notice_revision(other_seen, other_version, other_revision);
    let merged_rev = left_rev.max(right_rev);
    *seen |= other_seen || merged_rev > 0;
    *seen_version = merge_release_version(seen_version.as_deref(), other_version);
    *seen_revision = merged_rev;
}

/// Sanitizes a release version tag used to track per-release modal dismissals.
#[must_use]
pub fn sanitize_release_version(raw: &str) -> Option<String> {
    let cleaned: String = raw
        .trim()
        .chars()
        .filter(|c| !c.is_control() && !c.is_whitespace())
        .take(32)
        .collect();
    (!cleaned.is_empty()).then_some(cleaned)
}

/// Picks the newer release version between `current` and `incoming` for cross-tab merges.
#[must_use]
pub fn merge_release_version(current: Option<&str>, incoming: Option<&str>) -> Option<String> {
    match (
        current.and_then(sanitize_release_version),
        incoming.and_then(sanitize_release_version),
    ) {
        (None, None) => None,
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (Some(a), Some(b)) => {
            if compare_release_versions(&b, &a) == std::cmp::Ordering::Greater {
                Some(b)
            } else {
                Some(a)
            }
        }
    }
}

fn parse_semver_tuple(raw: &str) -> Option<(u64, u64, u64, Option<&str>)> {
    let trimmed = raw
        .trim()
        .strip_prefix(['v', 'V'])
        .unwrap_or_else(|| raw.trim());
    let before_build = trimmed.split_once('+').map_or(trimmed, |(left, _)| left);
    let (core, pre) = match before_build.split_once('-') {
        Some((c, p)) if !p.is_empty() => (c, Some(p)),
        Some(_) => return None,
        None => (before_build, None),
    };
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next()?.parse::<u64>().ok()?;
    let patch = parts.next()?.parse::<u64>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch, pre))
}

fn compare_prerelease_segment(a: &str, b: &str) -> std::cmp::Ordering {
    let a_num = !a.is_empty() && a.bytes().all(|ch| ch.is_ascii_digit());
    let b_num = !b.is_empty() && b.bytes().all(|ch| ch.is_ascii_digit());
    match (a_num, b_num) {
        (true, true) => {
            let a_trim = a.trim_start_matches('0');
            let b_trim = b.trim_start_matches('0');
            a_trim
                .len()
                .cmp(&b_trim.len())
                .then_with(|| a_trim.cmp(b_trim))
        }
        (true, false) => std::cmp::Ordering::Less,
        (false, true) => std::cmp::Ordering::Greater,
        (false, false) => a.cmp(b),
    }
}

fn compare_prereleases(a: &str, b: &str) -> std::cmp::Ordering {
    let mut a_segs = a.split('.');
    let mut b_segs = b.split('.');
    loop {
        match (a_segs.next(), b_segs.next()) {
            (None, None) => return std::cmp::Ordering::Equal,
            (None, Some(_)) => return std::cmp::Ordering::Less,
            (Some(_), None) => return std::cmp::Ordering::Greater,
            (Some(sa), Some(sb)) => {
                let ord = compare_prerelease_segment(sa, sb);
                if ord != std::cmp::Ordering::Equal {
                    return ord;
                }
            }
        }
    }
}

fn compare_release_versions(a: &str, b: &str) -> std::cmp::Ordering {
    match (parse_semver_tuple(a), parse_semver_tuple(b)) {
        (Some((am, an, ap, apre)), Some((bm, bn, bp, bpre))) => am
            .cmp(&bm)
            .then_with(|| an.cmp(&bn))
            .then_with(|| ap.cmp(&bp))
            .then_with(|| match (apre, bpre) {
                (None, None) => std::cmp::Ordering::Equal,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (Some(_), None) => std::cmp::Ordering::Less,
                (Some(pa), Some(pb)) => compare_prereleases(pa, pb),
            }),
        (Some(_), None) => std::cmp::Ordering::Greater,
        (None, Some(_)) => std::cmp::Ordering::Less,
        (None, None) => std::cmp::Ordering::Equal,
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotebookSyncMeta {
    pub notebook_id: String,
    #[serde(default)]
    pub owner_id: Option<OwnerId>,
    #[serde(default)]
    pub status: EntitySyncStatus,
    #[serde(default)]
    pub local_file: Option<String>,
    pub server_version: u64,
    pub last_synced_hash: String,
    #[serde(default)]
    pub last_synced_body_hash: String,
    #[serde(default)]
    pub last_synced_meta_hash: String,
    #[serde(default)]
    pub last_synced_page_hashes: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub last_synced_page_element_hashes: Vec<PageElementFingerprints>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_push_hash: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pending_push_page_hashes: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pending_push_page_elements: Vec<PageElementFingerprints>,
    pub cloud_dirty: bool,
    pub last_synced_at_ms: i64,
    #[serde(default)]
    pub updated_at_ms: i64,
    #[serde(default)]
    pub deleted_at_ms: Option<i64>,
    #[serde(default)]
    pub last_error: Option<String>,
}

impl NotebookSyncMeta {
    pub fn effective_status(&self, is_cloud: bool) -> EntitySyncStatus {
        if !is_cloud {
            return EntitySyncStatus::LocalOnly;
        }
        if self.status == EntitySyncStatus::SyncError && self.last_error.is_some() {
            return EntitySyncStatus::SyncError;
        }
        if self.cloud_dirty
            || self.server_version == 0
            || self.status == EntitySyncStatus::PendingPush
        {
            return EntitySyncStatus::PendingPush;
        }
        EntitySyncStatus::Synced
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderSyncMeta {
    pub folder_id: String,
    #[serde(default)]
    pub owner_id: Option<OwnerId>,
    pub path: String,
    #[serde(default)]
    pub color_hex: Option<String>,
    #[serde(default)]
    pub status: EntitySyncStatus,
    pub server_version: u64,
    pub cloud_dirty: bool,
    pub updated_at_ms: i64,
    #[serde(default)]
    pub deleted_at_ms: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotebookTombstone {
    pub notebook_id: String,
    pub base_version: u64,
    pub deleted_at_ms: i64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SyncedAppearancePrefs {
    pub theme: UiTheme,
    #[serde(default)]
    pub infinite_theme: InfiniteThemeConfig,
    #[serde(default = "papercraft_doc::default_infinite_theme_presets")]
    pub infinite_theme_presets: Vec<InfiniteThemePreset>,
    #[serde(default = "default_legacy_infinite_presets_rev")]
    pub infinite_starter_presets_rev: u32,
    #[serde(default)]
    pub auto_contrast_with_theme: bool,
}

impl SyncedAppearancePrefs {
    #[must_use]
    pub fn from_prefs(prefs: &UserStudioConfig) -> Self {
        let mut rev = prefs.infinite_starter_presets_rev;
        let mut theme = prefs.theme;
        let mut infinite_theme = prefs.infinite_theme.sanitized();
        let mut presets = prefs.infinite_theme_presets.clone();
        migrate_infinite_appearance_presets(
            &mut rev,
            &mut presets,
            &mut theme,
            &mut infinite_theme,
        );
        Self {
            theme,
            infinite_theme,
            infinite_theme_presets: presets,
            infinite_starter_presets_rev: rev.max(INFINITE_PRESETS_MIGRATION_REV),
            auto_contrast_with_theme: prefs.auto_contrast_with_theme,
        }
    }

    pub fn apply_to(&self, prefs: &mut UserStudioConfig) {
        let mut rev = self.infinite_starter_presets_rev;
        let mut theme = self.theme;
        let mut infinite_theme = self.infinite_theme.sanitized();
        let mut presets = self.infinite_theme_presets.clone();
        migrate_infinite_appearance_presets(
            &mut rev,
            &mut presets,
            &mut theme,
            &mut infinite_theme,
        );
        prefs.theme = theme;
        prefs.infinite_theme = infinite_theme;
        prefs.infinite_theme_presets = presets;
        prefs.infinite_starter_presets_rev = rev;
        prefs.auto_contrast_with_theme = self.auto_contrast_with_theme;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncedToolbarPrefs {
    pub toolbar_position: ToolbarPosition,
    #[serde(default)]
    pub toolbar_position_customized: bool,
}

impl SyncedToolbarPrefs {
    #[must_use]
    pub fn from_prefs(prefs: &UserStudioConfig) -> Self {
        Self {
            toolbar_position: prefs.toolbar_position,
            toolbar_position_customized: prefs.toolbar_position_customized,
        }
    }

    pub fn apply_to(&self, prefs: &mut UserStudioConfig) {
        prefs.toolbar_position = self.toolbar_position;
        prefs.toolbar_position_customized = self.toolbar_position_customized;
    }
}

fn is_zero_u64(v: &u64) -> bool {
    *v == 0
}

fn is_false_bool(v: &bool) -> bool {
    !*v
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SyncManifest {
    pub schema_version: u32,
    #[serde(default)]
    pub owner_id: Option<OwnerId>,
    pub last_server_cursor: u64,
    pub prefs_version: u64,
    #[serde(default)]
    pub prefs_hash: String,
    #[serde(default)]
    pub prefs_dirty: bool,
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub session_state_version: u64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub session_state_hash: String,
    #[serde(default, skip_serializing_if = "is_false_bool")]
    pub session_state_dirty: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub synced_appearance: Option<SyncedAppearancePrefs>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub synced_toolbar: Option<SyncedToolbarPrefs>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub synced_ui_scale: Option<f32>,
    #[serde(default)]
    pub notebooks: Vec<NotebookSyncMeta>,
    #[serde(default)]
    pub folders: Vec<FolderSyncMeta>,
    #[serde(default)]
    pub tombstones: Vec<NotebookTombstone>,
    #[serde(default)]
    pub last_sync_at_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server_url: Option<String>,
    #[serde(default)]
    pub last_trash_wall_ms: i64,
    /// Legacy active notebook identifier retained for backward-compatible manifest reads and
    /// browser workspace caches. Native startup session restoration (last opened notebook ID
    /// and view/position) is persisted separately in device-local `local_session_state.json`,
    /// strictly outside synced notebook folders.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub active_notebook_id: String,
}

impl Default for SyncManifest {
    fn default() -> Self {
        Self {
            schema_version: SYNC_MANIFEST_SCHEMA_VERSION,
            owner_id: None,
            last_server_cursor: 0,
            prefs_version: 0,
            prefs_hash: String::new(),
            prefs_dirty: false,
            session_state_version: 0,
            session_state_hash: String::new(),
            session_state_dirty: false,
            synced_appearance: None,
            synced_toolbar: None,
            synced_ui_scale: None,
            notebooks: Vec::new(),
            folders: Vec::new(),
            tombstones: Vec::new(),
            last_sync_at_ms: None,
            server_url: None,
            last_trash_wall_ms: 0,
            active_notebook_id: String::new(),
        }
    }
}

impl SyncManifest {
    /// Records the latest server-side appearance, toolbar position, and app scale baseline so a
    /// device that opted out of syncing those settings can still push other preferences without
    /// clobbering the server's values.
    pub fn record_remote_prefs(&mut self, prefs: &UserStudioConfig) {
        self.synced_appearance = Some(SyncedAppearancePrefs::from_prefs(prefs));
        self.synced_toolbar = Some(SyncedToolbarPrefs::from_prefs(prefs));
        self.synced_ui_scale = Some(UserStudioConfig::sanitize_ui_scale(prefs.ui_scale));
    }

    /// Upgrades older persisted manifests so cloud accounts trigger one full-pull
    /// reconciliation pass to backfill timestamps across devices.
    pub fn migrate_if_needed(&mut self) -> bool {
        if let Some(ref mut app) = self.synced_appearance {
            migrate_infinite_appearance_presets(
                &mut app.infinite_starter_presets_rev,
                &mut app.infinite_theme_presets,
                &mut app.theme,
                &mut app.infinite_theme,
            );
        }
        if let Some(ref mut scale) = self.synced_ui_scale {
            *scale = UserStudioConfig::sanitize_ui_scale(*scale);
        }
        if self.schema_version >= SYNC_MANIFEST_SCHEMA_VERSION {
            return false;
        }
        if self.owner_id.as_ref().is_some_and(OwnerId::is_cloud) {
            self.last_server_cursor = 0;
        }
        self.schema_version = SYNC_MANIFEST_SCHEMA_VERSION;
        true
    }
    pub fn meta(&self, notebook_id: &str) -> Option<&NotebookSyncMeta> {
        self.notebooks
            .iter()
            .find(|item| item.notebook_id == notebook_id)
    }

    pub fn id_for_local_file(&self, file_name: &str) -> Option<&str> {
        self.notebooks
            .iter()
            .find(|item| item.local_file.as_deref() == Some(file_name))
            .map(|item| item.notebook_id.as_str())
    }

    pub fn bind_local_file(&mut self, notebook_id: &str, file_name: &str) {
        if let Some(existing) = self
            .notebooks
            .iter_mut()
            .find(|item| item.notebook_id == notebook_id)
        {
            existing.local_file = Some(file_name.to_string());
        }
    }

    pub fn ensure_notebook(&mut self, notebook_id: &str, current_hash: &str) {
        self.mark_notebook_dirty(notebook_id, current_hash);
    }

    pub fn mark_notebook_dirty(&mut self, notebook_id: &str, current_hash: &str) {
        let is_cloud = self.owner_id.as_ref().is_some_and(OwnerId::is_cloud);
        let now = now_unix_ms();
        if let Some(existing) = self
            .notebooks
            .iter_mut()
            .find(|item| item.notebook_id == notebook_id)
        {
            let dirty = existing.server_version == 0
                || current_hash.is_empty()
                || existing.last_synced_hash != current_hash;
            existing.cloud_dirty = dirty;
            existing.updated_at_ms = existing.updated_at_ms.max(now);
            existing.last_error = None;
            existing.status = if !is_cloud {
                EntitySyncStatus::LocalOnly
            } else if dirty {
                EntitySyncStatus::PendingPush
            } else {
                EntitySyncStatus::Synced
            };
        } else {
            self.notebooks.push(NotebookSyncMeta {
                notebook_id: notebook_id.to_string(),
                owner_id: self.owner_id.clone(),
                status: if is_cloud {
                    EntitySyncStatus::PendingPush
                } else {
                    EntitySyncStatus::LocalOnly
                },
                local_file: None,
                server_version: 0,
                last_synced_hash: String::new(),
                last_synced_body_hash: String::new(),
                last_synced_meta_hash: String::new(),
                last_synced_page_hashes: Vec::new(),
                last_synced_page_element_hashes: Vec::new(),
                pending_push_hash: None,
                pending_push_page_hashes: Vec::new(),
                pending_push_page_elements: Vec::new(),
                cloud_dirty: true,
                last_synced_at_ms: 0,
                updated_at_ms: now,
                deleted_at_ms: None,
                last_error: None,
            });
        }
    }

    pub fn record_local_delete(&mut self, notebook_id: &str, deleted_at_ms: i64) {
        let existing_version = self
            .notebooks
            .iter()
            .find(|item| item.notebook_id == notebook_id)
            .map_or(0, |item| item.server_version);
        self.notebooks
            .retain(|item| item.notebook_id != notebook_id);

        if existing_version == 0 {
            return;
        }
        if let Some(tombstone) = self
            .tombstones
            .iter_mut()
            .find(|item| item.notebook_id == notebook_id)
        {
            tombstone.base_version = tombstone.base_version.max(existing_version);
            tombstone.deleted_at_ms = deleted_at_ms;
        } else {
            self.tombstones.push(NotebookTombstone {
                notebook_id: notebook_id.to_string(),
                base_version: existing_version,
                deleted_at_ms,
            });
        }
    }

    pub fn mark_prefs_dirty(&mut self, current_hash: &str) {
        self.prefs_dirty = self.prefs_version == 0 || self.prefs_hash != current_hash;
    }

    pub fn mark_session_state_dirty(&mut self, current_hash: &str) {
        self.session_state_dirty =
            self.session_state_version == 0 || self.session_state_hash != current_hash;
    }

    pub fn mark_notebook_synced(
        &mut self,
        notebook_id: &str,
        new_version: u64,
        synced_hash: String,
        current_hash: &str,
        synced_at_ms: i64,
    ) {
        let still_dirty = current_hash != synced_hash;
        self.mark_notebook_synced_with_dirty(
            notebook_id,
            new_version,
            synced_hash,
            still_dirty,
            synced_at_ms,
        );
    }

    pub fn mark_notebook_synced_with_dirty(
        &mut self,
        notebook_id: &str,
        new_version: u64,
        synced_hash: String,
        still_dirty: bool,
        synced_at_ms: i64,
    ) {
        let is_cloud = self.owner_id.as_ref().is_some_and(OwnerId::is_cloud);
        let next_status = if !is_cloud {
            EntitySyncStatus::LocalOnly
        } else if still_dirty {
            EntitySyncStatus::PendingPush
        } else {
            EntitySyncStatus::Synced
        };
        if let Some(meta) = self
            .notebooks
            .iter_mut()
            .find(|item| item.notebook_id == notebook_id)
        {
            meta.owner_id = self.owner_id.clone();
            meta.server_version = new_version;
            meta.last_synced_hash = synced_hash;
            meta.cloud_dirty = still_dirty;
            meta.last_synced_at_ms = synced_at_ms;
            meta.deleted_at_ms = None;
            meta.last_error = None;
            meta.status = next_status;
        } else {
            self.notebooks.push(NotebookSyncMeta {
                notebook_id: notebook_id.to_string(),
                owner_id: self.owner_id.clone(),
                status: next_status,
                local_file: None,
                server_version: new_version,
                last_synced_hash: synced_hash,
                last_synced_body_hash: String::new(),
                last_synced_meta_hash: String::new(),
                last_synced_page_hashes: Vec::new(),
                last_synced_page_element_hashes: Vec::new(),
                pending_push_hash: None,
                pending_push_page_hashes: Vec::new(),
                pending_push_page_elements: Vec::new(),
                cloud_dirty: still_dirty,
                last_synced_at_ms: synced_at_ms,
                updated_at_ms: synced_at_ms,
                deleted_at_ms: None,
                last_error: None,
            });
        }
    }

    /// Updates the stored per-page base hashes used for 3-way conflict resolution.
    pub fn set_notebook_synced_page_hashes(&mut self, notebook_id: &str, page_hashes: Vec<String>) {
        if let Some(meta) = self
            .notebooks
            .iter_mut()
            .find(|item| item.notebook_id == notebook_id)
        {
            meta.last_synced_page_hashes = page_hashes;
        }
    }

    /// Updates the stored per-page element fingerprints used for element-level 3-way merges.
    pub fn set_notebook_synced_page_elements(
        &mut self,
        notebook_id: &str,
        page_elements: Vec<PageElementFingerprints>,
    ) {
        if let Some(meta) = self
            .notebooks
            .iter_mut()
            .find(|item| item.notebook_id == notebook_id)
        {
            meta.last_synced_page_element_hashes = page_elements;
        }
    }

    /// Records the exact snapshot fingerprints being uploaded so an interrupted HTTP ACK can
    /// recognize and rebase cleanly onto our own prior push on retry.
    pub fn record_pending_push_base(
        &mut self,
        notebook_id: &str,
        content_hash: String,
        page_hashes: Vec<String>,
        page_elements: Vec<PageElementFingerprints>,
    ) {
        if let Some(meta) = self
            .notebooks
            .iter_mut()
            .find(|item| item.notebook_id == notebook_id)
        {
            meta.pending_push_hash = Some(content_hash);
            meta.pending_push_page_hashes = page_hashes;
            meta.pending_push_page_elements = page_elements;
        }
    }

    /// Clears recorded pending-push fingerprints once the upload is acknowledged or superseded.
    pub fn clear_pending_push_base(&mut self, notebook_id: &str) {
        if let Some(meta) = self
            .notebooks
            .iter_mut()
            .find(|item| item.notebook_id == notebook_id)
        {
            meta.pending_push_hash = None;
            meta.pending_push_page_hashes.clear();
            meta.pending_push_page_elements.clear();
        }
    }

    pub fn reassign_owner(&mut self, next_owner: OwnerId, mark_pending: bool) {
        let is_cloud = next_owner.is_cloud();
        self.owner_id = Some(next_owner.clone());
        for nb in &mut self.notebooks {
            nb.owner_id = Some(next_owner.clone());
            if mark_pending && is_cloud {
                nb.server_version = 0;
                nb.last_synced_hash.clear();
                nb.last_synced_body_hash.clear();
                nb.last_synced_meta_hash.clear();
                nb.last_synced_page_hashes.clear();
                nb.last_synced_page_element_hashes.clear();
                nb.pending_push_hash = None;
                nb.pending_push_page_hashes.clear();
                nb.pending_push_page_elements.clear();
                nb.cloud_dirty = true;
                nb.last_synced_at_ms = 0;
                nb.status = EntitySyncStatus::PendingPush;
                nb.last_error = None;
            } else if !is_cloud {
                nb.status = EntitySyncStatus::LocalOnly;
            }
        }
        for folder in &mut self.folders {
            folder.owner_id = Some(next_owner.clone());
            if mark_pending && is_cloud {
                folder.server_version = 0;
                folder.cloud_dirty = true;
                folder.status = EntitySyncStatus::PendingPush;
            } else if !is_cloud {
                folder.status = EntitySyncStatus::LocalOnly;
            }
        }
        if mark_pending && is_cloud {
            self.last_server_cursor = 0;
            self.prefs_version = 0;
            self.prefs_hash.clear();
            self.prefs_dirty = true;
            self.session_state_version = 0;
            self.session_state_hash.clear();
            self.session_state_dirty = false;
        }
    }

    pub fn clear_tombstone(&mut self, notebook_id: &str) {
        self.tombstones
            .retain(|item| item.notebook_id != notebook_id);
    }

    pub fn pending_changes_count(&self) -> usize {
        let nb_dirty = self
            .notebooks
            .iter()
            .filter(|m| m.cloud_dirty || m.server_version == 0)
            .count();
        let folder_dirty = self
            .folders
            .iter()
            .filter(|f| f.cloud_dirty || f.server_version == 0 || f.deleted_at_ms.is_some())
            .count();
        nb_dirty + folder_dirty + self.tombstones.len() + usize::from(self.prefs_dirty)
    }

    pub fn reset_for_fresh_sync(&mut self) {
        self.last_server_cursor = 0;
        self.last_sync_at_ms = Some(now_unix_ms());
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SyncConnectionState {
    #[default]
    SignedOut,
    Offline,
    Syncing,
    Synced,
    Error,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncStatusSummary {
    pub signed_in: bool,
    pub viewing_cloud: bool,
    pub server_url: String,
    pub device_name: String,
    pub username: Option<String>,
    pub email: Option<String>,
    pub display_name: Option<String>,
    pub active_local_profile_id: Option<String>,
    pub active_local_profile_name: Option<String>,
    pub connection: SyncConnectionState,
    pub pending_changes: usize,
    pub last_sync_at_ms: Option<i64>,
    pub last_error: Option<String>,
    pub encryption_mode: AccountEncryptionMode,
}

impl SyncStatusSummary {
    pub fn workspace_badge_text(&self) -> String {
        if self.viewing_cloud {
            self.email
                .clone()
                .or_else(|| self.username.as_ref().map(|u| format!("@{u}")))
                .unwrap_or_else(|| "Server".to_string())
        } else {
            self.active_local_profile_name
                .clone()
                .unwrap_or_else(|| "Personal".to_string())
        }
    }
}

#[derive(Clone, Debug)]
pub struct LocalNotebookSnapshot {
    pub notebook_id: String,
    pub base_version: u64,
    pub cloud_dirty: bool,
    pub content_hash: String,
    pub doc: Document,
    pub merge_base: DocumentMergeBase,
}

#[derive(Clone, Debug)]
pub struct SyncBatch {
    pub client_cursor: u64,
    pub device_name: String,
    pub local_docs: Vec<LocalNotebookSnapshot>,
    pub tombstones: Vec<NotebookTombstone>,
    pub folder_changes: Vec<LocalFolderChange>,
    pub prefs_push: Option<LocalPrefsPush>,
    pub session_state_push: Option<LocalSessionStatePush>,
    pub force_overwrite: bool,
}

#[derive(Clone, Debug)]
pub struct RemoteNotebookUpdate {
    pub notebook_id: String,
    pub version: u64,
    pub cursor: u64,
    pub deleted: bool,
    pub updated_at_ms: i64,
    pub deleted_at_ms: Option<i64>,
    pub content_hash: String,
    pub body_hash: String,
    pub meta_hash: String,
    pub meta_updated_at_ms: i64,
    pub document: Option<Document>,
    pub page_hashes: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct SyncCycleOutcome {
    pub new_cursor: u64,
    pub refreshed_session: Option<ActiveAccountSession>,
    pub server_user: UserProfile,
    pub accepted_uploads: Vec<AcceptedNotebookSync>,
    pub accepted_page_hashes: std::collections::HashMap<String, Vec<String>>,
    pub accepted_page_elements: std::collections::HashMap<String, Vec<PageElementFingerprints>>,
    pub rebased_docs: std::collections::HashMap<String, Document>,
    pub rebased_ancestors: std::collections::HashMap<String, DocumentMergeBase>,
    pub accepted_folders: Vec<AcceptedFolderSync>,
    pub cleared_tombstones: Vec<String>,
    pub downloaded_updates: Vec<RemoteNotebookUpdate>,
    pub conflict_updates: Vec<RemoteNotebookUpdate>,
    pub downloaded_folders: Vec<RemoteFolderRecord>,
    pub updated_prefs: Option<RemotePrefsRecord>,
    pub ack_prefs: Option<(u64, String)>,
    pub updated_session_state: Option<RemoteSessionStateRecord>,
    pub ack_session_state: Option<(u64, String)>,
    pub pushed_count: usize,
    pub pulled_count: usize,
    pub synced_at_ms: i64,
}

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum SyncError {
    #[error("offline or unreachable server: {0}")]
    Network(String),
    #[error("session expired or unauthorized: {0}")]
    Unauthorized(String),
    #[error("server error ({status} {code}): {message}")]
    Server {
        status: u16,
        code: String,
        message: String,
    },
    #[error("{0}")]
    Protocol(#[from] ProtocolError),
    #[error("{0}")]
    IncompatibleServer(ServerCompatibilityStatus),
    #[error("local storage error: {0}")]
    Io(String),
    #[error("invalid server response: {0}")]
    InvalidResponse(String),
    #[error("encryption error: {0}")]
    Crypto(String),
    #[error("account encryption key is locked")]
    EncryptionLocked,
}

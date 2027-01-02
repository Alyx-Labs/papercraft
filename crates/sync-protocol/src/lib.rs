//! L2 shared wire protocol, DTOs, and input validation for PaperCraft account and sync.

#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

use papercraft_doc::{
    Document, InkStroke, LogicalSessionState, NotebookPage, PenSettings, QuantizedSample,
    UserStudioConfig,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;

pub mod compatibility;

pub use compatibility::ServerCompatibilityStatus;

/// Sync wire protocol version.
///
/// v2 adds `PageImage::math` (JSON `math` field and binary v2 `EXT_TAG_IMAGE_MATH`) so older v1
/// servers cannot silently strip LaTeX equation metadata during document re-serialization.
/// v3 adds expanded `PaperColor` presets (binary v2 color tags `3..=11` and JSON variant names)
/// which older v2 servers would reject on decode.
/// v4 adds `UserStudioConfig::library_folder_icons`, expanded `NotebookCover` presets
/// (binary v2 cover tags `7..=24` and JSON variant names), `NotebookPage::is_cover`,
/// `Document::custom_cover`, `UserStudioConfig::custom_covers`, and binary v2
/// `EXT_TAG_COVER_PAGE_AND_CUSTOM_COVER` (tag `13`) so older v3 servers cannot silently
/// drop folder emoji icons, cover pages, or uploaded covers, or reject new covers on push.
/// v5 adds `NotebookCover::NoCover` (binary v2 cover tag `25` and JSON variant `"NoCover"`)
/// which older v4 servers would reject on decode.
/// v6 raises `MAX_FOLDER_ICON_CHARS` (`16 -> 32`) and `MAX_FOLDER_ICON_BYTES` (`64 -> 96`)
/// for `lucide:<name>` folder icon tokens (up to 21 chars), which older v5 servers would
/// silently drop when sanitizing `UserStudioConfig` on push.
/// v7 adds `UserStudioConfig::canvas_page_mode` (`InfiniteFlow` / `Blueprint`) so older v6
/// servers cannot silently drop the user's canvas mode preference when re-serializing `studio_prefs`.
/// v8 adds `NotebookCover::Sunblast` (binary v2 cover tag `26` and JSON variant `"Sunblast"`)
/// which older v7 servers would reject on decode.
/// v9 adds the Studio, Specialty Bindings, Editorial, and Textured cover presets (binary v2
/// cover tags `27..=48` and JSON variant names), which older v8 servers would reject on decode.
/// v10 adds `UserStudioConfig::hidden_toolbar_tools` (including `ToolbarTool::StickyNote` and
/// `ToolbarTool::InsertSpace`), `TextItem::sticky_note` (binary v2 `EXT_TAG_TEXT_STICKY_NOTES`,
/// tag `14`), and `NotebookPage::page_spaces` (binary v2 `EXT_TAG_PAGE_SPACES`, tag `15`) so older
/// v9 servers cannot silently drop toolbar customization, sticky notes, or inserted spaces.
/// v11 adds `TextItem::font_family`, `TextSpan::font_family` (binary v2
/// `EXT_TAG_TEXT_FONT_FAMILIES`, tag `16`), `UserStudioConfig::recent_fonts`, and
/// `UserStudioConfig::toolbar_tool_order` so older v10 servers cannot silently drop system font
/// selections, recent font history, or custom toolbar tool ordering.
/// v12 adds `UserStudioConfig::pen_pointer_style`,
/// `UserStudioConfig::pen_pointer_scale`, and
/// `UserStudioConfig::hide_pointer_while_writing` so older v11 servers cannot silently drop canvas
/// pointer preferences when re-serializing `studio_prefs`.
/// v13 adds `ToolbarTool::QUICK_SHAPES` (`ShapeLine`..`ShapePolygon`) and
/// `UserStudioConfig::enabled_optional_toolbar_tools` so older v12 servers cannot silently drop
/// opt-in quick-insert toolbar shapes when re-serializing `studio_prefs`.
/// v14 adds `UserStudioConfig::default_text_font` so older v13 servers cannot silently drop the
/// user's remembered default text font when re-serializing `studio_prefs`.
/// v15 removes the 48-sticker cap on `UserStudioConfig::saved_elements` and the 128-folder cap
/// on `UserStudioConfig::sticker_folders` so older v14 servers cannot silently truncate stickers
/// or sticker collections when sanitizing `studio_prefs` on push.
/// v16 adds `InfiniteThemeConfig::background_color` and `InfiniteThemePreset::background_color`
/// so older v15 servers cannot silently drop custom UI background frame colors when re-serializing
/// `studio_prefs`.
/// v17 adds `InfiniteThemeConfig::toolbar_color` and `InfiniteThemePreset::toolbar_color` so
/// older v16 servers cannot silently drop custom toolbar/tab strip colors when re-serializing
/// `studio_prefs`.
/// v18 adds End-to-End Encryption (E2EE) key bundles, account encryption states, and opaque
/// ciphertext payload fields for notebooks, folders, and studio preferences.
/// v19 adds 16 built-in `PaperTemplate` presets (binary v2 template tags `11..=26` and JSON
/// variant names), which older v18 servers would reject on decode.
/// v20 adds optional per-device logical session state sync (last opened notebook ID and view
/// position) via additive `session_state` push/pull payloads and E2EE ciphertext envelopes,
/// which older v19 servers would silently ignore on push.
/// v21 adds `UserStudioConfig::pressure_sensitivity_enabled` so older v20 servers cannot silently
/// drop the pressure sensitivity preference when re-serializing `studio_prefs`.
pub const PROTOCOL_VERSION: u32 = 21;
/// Minimum `papercraft-server` SemVer compatible with this client.
/// Bump whenever a change to `Document`, `UserStudioConfig`, `.pcraft` binary encoding,
/// or sync payloads could cause silent field loss or payload rejection on an older server.
pub const MIN_COMPATIBLE_SERVER_VERSION: &str = "0.18.0";
pub const DEFAULT_SERVER_PORT: u16 = 8787;
pub const DEFAULT_SERVER_URL: &str = "http://127.0.0.1:8787";

pub const MIN_USERNAME_LEN: usize = 3;
pub const MAX_USERNAME_LEN: usize = 32;
pub const MAX_EMAIL_LEN: usize = 254;
pub const MIN_PASSWORD_LEN: usize = 8;
pub const MAX_PASSWORD_LEN: usize = 128;
pub const MAX_DISPLAY_NAME_LEN: usize = 64;
pub const MAX_DEVICE_NAME_LEN: usize = 64;
pub const MAX_SERVER_URL_LEN: usize = 512;
pub const MAX_NOTEBOOK_ID_LEN: usize = 64;
pub const MAX_FOLDER_ID_LEN: usize = 64;
pub const MAX_PUSH_BATCH_SIZE: usize = 64;

pub const ERR_CODE_PASSWORD_RESET_REQUIRED: &str = "password_reset_required";
pub const ERR_CODE_PASSWORD_CHANGE_REQUIRED: &str = "password_change_required";
pub const ERR_CODE_ACCOUNT_IN_TRASH: &str = "account_in_trash";
pub const ERR_CODE_EMAIL_IN_TRASH: &str = "email_in_trash";
pub const ERR_CODE_USERNAME_IN_TRASH: &str = "username_in_trash";
pub const ERR_CODE_E2EE_REQUIRED: &str = "e2ee_required";
pub const ERR_CODE_MANAGED_RECOVERY_UNAVAILABLE: &str = "e2ee_managed_recovery_unavailable";

pub const E2EE_BUNDLE_VERSION: u32 = 1;
pub const E2EE_ARGON2_ALGORITHM: &str = "argon2id";
pub const E2EE_ARGON2_VERSION: u32 = 0x13;
pub const E2EE_ARGON2_DEFAULT_M_COST_KIB: u32 = 32_768;
pub const E2EE_ARGON2_MIN_M_COST_KIB: u32 = 8_192;
pub const E2EE_ARGON2_MAX_M_COST_KIB: u32 = 131_072;
pub const E2EE_ARGON2_DEFAULT_T_COST: u32 = 3;
pub const E2EE_ARGON2_MIN_T_COST: u32 = 1;
pub const E2EE_ARGON2_MAX_T_COST: u32 = 10;
pub const E2EE_ARGON2_DEFAULT_P_COST: u32 = 1;
pub const E2EE_ARGON2_MIN_P_COST: u32 = 1;
pub const E2EE_ARGON2_MAX_P_COST: u32 = 4;
pub const MAX_E2EE_BUNDLE_FIELD_LEN: usize = 512;

/// Account-level encryption lifecycle state stored on the server.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum E2eeAccountState {
    #[default]
    LegacyPlaintext,
    Upgrading,
    Active,
}

/// Account-level key management mode for synced accounts (`CloudUser`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccountEncryptionMode {
    /// Legacy unencrypted synced account (only while `e2ee_state == LegacyPlaintext`).
    #[default]
    Unencrypted,
    /// Standard Encryption: notebooks, trash, prefs, and manifest are encrypted (`PCE1`),
    /// and the account DEK is wrapped by the server's master key for password recovery.
    ServerManaged,
    /// Maximum Privacy (End-to-End Encrypted / Zero-Knowledge): DEK is wrapped exclusively
    /// client-side with Argon2id + Recovery Key; server never possesses a plaintext or wrapped DEK.
    EndToEnd,
}

impl AccountEncryptionMode {
    #[must_use]
    pub const fn is_encrypted(self) -> bool {
        !matches!(self, Self::Unencrypted)
    }

    #[must_use]
    pub const fn is_server_managed(self) -> bool {
        matches!(self, Self::ServerManaged)
    }

    #[must_use]
    pub const fn is_end_to_end(self) -> bool {
        matches!(self, Self::EndToEnd)
    }
}

/// Bounded Argon2id KDF parameters persisted inside an [`E2eeKeyBundle`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct E2eeKdfParams {
    pub algorithm: String,
    pub version: u32,
    pub m_cost_kib: u32,
    pub t_cost: u32,
    pub p_cost: u32,
}

impl Default for E2eeKdfParams {
    fn default() -> Self {
        Self {
            algorithm: E2EE_ARGON2_ALGORITHM.to_string(),
            version: E2EE_ARGON2_VERSION,
            m_cost_kib: E2EE_ARGON2_DEFAULT_M_COST_KIB,
            t_cost: E2EE_ARGON2_DEFAULT_T_COST,
            p_cost: E2EE_ARGON2_DEFAULT_P_COST,
        }
    }
}

impl E2eeKdfParams {
    /// Rejects unsupported algorithms or extreme costs that could exhaust memory or CPU.
    pub fn validate(&self) -> Result<(), ProtocolError> {
        if self.algorithm != E2EE_ARGON2_ALGORITHM {
            return Err(ProtocolError::InvalidPayload(format!(
                "unsupported KDF algorithm `{}`",
                self.algorithm
            )));
        }
        if self.version != E2EE_ARGON2_VERSION {
            return Err(ProtocolError::InvalidPayload(format!(
                "unsupported Argon2id version {}",
                self.version
            )));
        }
        if !(E2EE_ARGON2_MIN_M_COST_KIB..=E2EE_ARGON2_MAX_M_COST_KIB).contains(&self.m_cost_kib) {
            return Err(ProtocolError::InvalidPayload(
                "Argon2id memory cost is outside supported bounds".to_string(),
            ));
        }
        if !(E2EE_ARGON2_MIN_T_COST..=E2EE_ARGON2_MAX_T_COST).contains(&self.t_cost) {
            return Err(ProtocolError::InvalidPayload(
                "Argon2id iteration count is outside supported bounds".to_string(),
            ));
        }
        if !(E2EE_ARGON2_MIN_P_COST..=E2EE_ARGON2_MAX_P_COST).contains(&self.p_cost) {
            return Err(ProtocolError::InvalidPayload(
                "Argon2id parallelism is outside supported bounds".to_string(),
            ));
        }
        Ok(())
    }
}

/// Encrypted key bundle storing only salts, KDF params, and independently wrapped copies of the DEK.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct E2eeKeyBundle {
    pub bundle_version: u32,
    pub key_epoch: u32,
    pub account_tag_hex: String,
    pub kdf: E2eeKdfParams,
    pub password_salt_b64: String,
    pub password_wrapped_dek_b64: String,
    pub recovery_salt_b64: String,
    pub recovery_wrapped_dek_b64: String,
    #[serde(default)]
    pub updated_at_ms: i64,
}

impl E2eeKeyBundle {
    /// Performs structural and bound validation without needing any secret key material.
    pub fn validate(&self) -> Result<(), ProtocolError> {
        if self.bundle_version != E2EE_BUNDLE_VERSION {
            return Err(ProtocolError::InvalidPayload(format!(
                "unsupported E2EE key bundle version {}",
                self.bundle_version
            )));
        }
        if self.key_epoch == 0 {
            return Err(ProtocolError::InvalidPayload(
                "E2EE key_epoch must be greater than zero".to_string(),
            ));
        }
        if self.account_tag_hex.len() != 16
            || !self
                .account_tag_hex
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        {
            return Err(ProtocolError::InvalidPayload(
                "invalid E2EE account tag".to_string(),
            ));
        }
        self.kdf.validate()?;
        for (label, value) in [
            ("password_salt_b64", self.password_salt_b64.as_str()),
            (
                "password_wrapped_dek_b64",
                self.password_wrapped_dek_b64.as_str(),
            ),
            ("recovery_salt_b64", self.recovery_salt_b64.as_str()),
            (
                "recovery_wrapped_dek_b64",
                self.recovery_wrapped_dek_b64.as_str(),
            ),
        ] {
            if value.is_empty() || value.len() > MAX_E2EE_BUNDLE_FIELD_LEN {
                return Err(ProtocolError::InvalidPayload(format!(
                    "E2EE field `{label}` is empty or exceeds maximum length"
                )));
            }
        }
        Ok(())
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct E2eeBundleResponse {
    pub e2ee_state: E2eeAccountState,
    #[serde(default)]
    pub encryption_mode: AccountEncryptionMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bundle: Option<E2eeKeyBundle>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub managed_dek_b64: Option<String>,
}

impl std::fmt::Debug for E2eeBundleResponse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("E2eeBundleResponse")
            .field("e2ee_state", &self.e2ee_state)
            .field("encryption_mode", &self.encryption_mode)
            .field("has_bundle", &self.bundle.is_some())
            .field(
                "managed_dek_b64",
                &self.managed_dek_b64.as_ref().map(|_| "[REDACTED]"),
            )
            .finish()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpsertE2eeBundleRequest {
    pub bundle: E2eeKeyBundle,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpgradeToEndToEndRequest {
    pub current_password: String,
    pub bundle: E2eeKeyBundle,
}

impl std::fmt::Debug for UpgradeToEndToEndRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UpgradeToEndToEndRequest")
            .field("current_password", &"[REDACTED]")
            .field("bundle", &self.bundle)
            .finish()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FinalizeE2eeUpgradeRequest {
    pub key_epoch: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FinalizeE2eeUpgradeResponse {
    pub e2ee_state: E2eeAccountState,
    pub server_cursor: u64,
}

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum ProtocolError {
    #[error("invalid server URL: {0}")]
    InvalidServerUrl(String),
    #[error("invalid username: {0}")]
    InvalidUsername(String),
    #[error("invalid email address: {0}")]
    InvalidEmail(String),
    #[error("invalid password: {0}")]
    InvalidPassword(String),
    #[error("invalid notebook ID: {0}")]
    InvalidNotebookId(String),
    #[error("invalid folder ID: {0}")]
    InvalidFolderId(String),
    #[error("invalid sync payload: {0}")]
    InvalidPayload(String),
}

/// Validates and normalizes a PaperCraft server URL (e.g. `100.64.0.12:8787` or `https://notes.example.ts.net`).
pub fn normalize_server_url(raw: &str) -> Result<String, ProtocolError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(ProtocolError::InvalidServerUrl(
            "server URL cannot be empty".to_string(),
        ));
    }
    if trimmed.len() > MAX_SERVER_URL_LEN {
        return Err(ProtocolError::InvalidServerUrl(
            "server URL exceeds 512 characters".to_string(),
        ));
    }
    if trimmed
        .chars()
        .any(|c| c.is_control() || c.is_whitespace() || matches!(c, '?' | '#'))
    {
        return Err(ProtocolError::InvalidServerUrl(
            "server URL must not contain spaces, control characters, queries, or fragments"
                .to_string(),
        ));
    }

    let (scheme, after_scheme) = if let Some(idx) = trimmed.find("://") {
        let scheme = trimmed[..idx].to_ascii_lowercase();
        if scheme != "http" && scheme != "https" {
            return Err(ProtocolError::InvalidServerUrl(
                "only http:// and https:// server URLs are supported".to_string(),
            ));
        }
        (scheme, &trimmed[idx + 3..])
    } else {
        ("http".to_string(), trimmed)
    };

    let after_scheme_trimmed = after_scheme.trim_end_matches('/');
    let (authority, rest_path) = match after_scheme_trimmed.split_once('/') {
        Some((auth, rest)) => (auth, rest),
        None => (after_scheme_trimmed, ""),
    };
    if authority.is_empty() || authority.contains('@') {
        return Err(ProtocolError::InvalidServerUrl(
            "server URL must include a valid host without embedded credentials".to_string(),
        ));
    }

    let authority_lower = authority.to_ascii_lowercase();
    validate_authority(&authority_lower)?;
    let normalized = if rest_path.is_empty() {
        format!("{scheme}://{authority_lower}")
    } else {
        format!("{scheme}://{authority_lower}/{rest_path}")
    };
    Ok(normalized)
}

fn validate_authority(authority: &str) -> Result<(), ProtocolError> {
    if let Some(rest) = authority.strip_prefix('[') {
        let Some((addr, after)) = rest.split_once(']') else {
            return Err(ProtocolError::InvalidServerUrl(
                "unclosed IPv6 bracket in server host".to_string(),
            ));
        };
        if addr.is_empty()
            || !addr
                .chars()
                .all(|c| c.is_ascii_hexdigit() || c == ':' || c == '.')
        {
            return Err(ProtocolError::InvalidServerUrl(
                "invalid IPv6 host in server URL".to_string(),
            ));
        }
        if !after.is_empty() {
            let Some(port_str) = after.strip_prefix(':') else {
                return Err(ProtocolError::InvalidServerUrl(
                    "invalid port separator after IPv6 host".to_string(),
                ));
            };
            parse_valid_port(port_str)?;
        }
        return Ok(());
    }

    if let Some((host, port_str)) = authority.rsplit_once(':') {
        if host.is_empty() || host.contains(':') {
            return Err(ProtocolError::InvalidServerUrl(
                "invalid host or unbracketed IPv6 address".to_string(),
            ));
        }
        validate_host_chars(host)?;
        parse_valid_port(port_str)?;
    } else {
        validate_host_chars(authority)?;
    }
    Ok(())
}

fn validate_host_chars(host: &str) -> Result<(), ProtocolError> {
    if host.is_empty()
        || host.starts_with('.')
        || host.ends_with('.')
        || !host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'))
    {
        return Err(ProtocolError::InvalidServerUrl(
            "server host contains unsupported characters".to_string(),
        ));
    }
    Ok(())
}

fn parse_valid_port(port_str: &str) -> Result<u16, ProtocolError> {
    let port: u16 = port_str.parse().map_err(|_| {
        ProtocolError::InvalidServerUrl(
            "server port must be a number between 1 and 65535".to_string(),
        )
    })?;
    if port == 0 {
        return Err(ProtocolError::InvalidServerUrl(
            "server port must be between 1 and 65535".to_string(),
        ));
    }
    Ok(port)
}

/// Validates and normalizes a username, returning `(trimmed_display, lowercase_key)`.
pub fn normalize_username(raw: &str) -> Result<(String, String), ProtocolError> {
    let trimmed = raw.trim();
    if trimmed.len() < MIN_USERNAME_LEN || trimmed.len() > MAX_USERNAME_LEN {
        return Err(ProtocolError::InvalidUsername(format!(
            "username must be between {MIN_USERNAME_LEN} and {MAX_USERNAME_LEN} characters"
        )));
    }
    let mut chars = trimmed.chars();
    let Some(first) = chars.next() else {
        return Err(ProtocolError::InvalidUsername(
            "username cannot be empty".to_string(),
        ));
    };
    if !first.is_ascii_alphanumeric() {
        return Err(ProtocolError::InvalidUsername(
            "username must start with an ASCII letter or digit".to_string(),
        ));
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
    {
        return Err(ProtocolError::InvalidUsername(
            "username may only contain ASCII letters, numbers, '.', '_', or '-'".to_string(),
        ));
    }
    Ok((trimmed.to_string(), trimmed.to_ascii_lowercase()))
}

/// Sanitizes an optional user display name, falling back to `fallback_username`.
pub fn sanitize_display_name(raw: &str, fallback_username: &str) -> String {
    let cleaned: String = raw
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_DISPLAY_NAME_LEN)
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        fallback_username.to_string()
    } else {
        trimmed.to_string()
    }
}

/// Validates and normalizes an opaque persistent server instance identifier (`1..=64` ASCII `[A-Za-z0-9_-]`).
pub fn sanitize_server_id(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > 64
        || !trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
    {
        return None;
    }
    Some(trimmed.to_string())
}

/// Validates a plaintext password against basic length and control-character rules.
pub fn validate_password(raw: &str) -> Result<(), ProtocolError> {
    if raw.chars().any(|c| c.is_control()) {
        return Err(ProtocolError::InvalidPassword(
            "password must not contain control characters".to_string(),
        ));
    }
    let char_count = raw.chars().count();
    if char_count < MIN_PASSWORD_LEN || raw.len() > MAX_PASSWORD_LEN {
        return Err(ProtocolError::InvalidPassword(format!(
            "password must be between {MIN_PASSWORD_LEN} and {MAX_PASSWORD_LEN} characters"
        )));
    }
    Ok(())
}

/// Sanitizes a client device label (e.g. `"DESKTOP-ALEX"`).
pub fn sanitize_device_name(raw: &str) -> String {
    let cleaned: String = raw
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_DEVICE_NAME_LEN)
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        "Windows Desktop".to_string()
    } else {
        trimmed.to_string()
    }
}

/// Validates and normalizes an email address, returning `(trimmed_display, lowercase_key)`.
pub fn normalize_email(raw: &str) -> Result<(String, String), ProtocolError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_EMAIL_LEN {
        return Err(ProtocolError::InvalidEmail(
            "email address must be between 3 and 254 characters".to_string(),
        ));
    }
    if trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(ProtocolError::InvalidEmail(
            "email address must not contain spaces or control characters".to_string(),
        ));
    }
    let Some((local, domain)) = trimmed.split_once('@') else {
        return Err(ProtocolError::InvalidEmail(
            "email address must include `@` and a domain".to_string(),
        ));
    };
    if local.is_empty()
        || local.len() > 64
        || local.starts_with('.')
        || local.ends_with('.')
        || local.contains("..")
        || domain.contains('@')
    {
        return Err(ProtocolError::InvalidEmail(
            "invalid email local part".to_string(),
        ));
    }
    if domain.is_empty()
        || !domain.contains('.')
        || domain.starts_with('.')
        || domain.ends_with('.')
        || domain.contains("..")
        || !domain
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'))
    {
        return Err(ProtocolError::InvalidEmail(
            "invalid email domain".to_string(),
        ));
    }
    Ok((trimmed.to_string(), trimmed.to_ascii_lowercase()))
}

/// Derives a sanitized handle from an email address for display/legacy compatibility.
pub fn derive_username_from_email(email: &str) -> String {
    let local = email.trim().split('@').next().unwrap_or("user");
    let mut cleaned: String = local
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-') {
                c
            } else {
                '_'
            }
        })
        .take(MAX_USERNAME_LEN)
        .collect();
    if !cleaned
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphanumeric())
    {
        cleaned.insert(0, 'u');
    }
    while cleaned.len() < MIN_USERNAME_LEN {
        cleaned.push('0');
    }
    cleaned.truncate(MAX_USERNAME_LEN);
    cleaned
}

/// Validates a stable notebook identifier (`UUID` or slug).
pub fn validate_notebook_id(raw: &str) -> Result<String, ProtocolError> {
    validate_ascii_entity_id(raw, MAX_NOTEBOOK_ID_LEN).map_err(ProtocolError::InvalidNotebookId)
}

/// Validates a stable folder identifier (`UUID` or slug).
pub fn validate_folder_id(raw: &str) -> Result<String, ProtocolError> {
    validate_ascii_entity_id(raw, MAX_FOLDER_ID_LEN).map_err(ProtocolError::InvalidFolderId)
}

fn validate_ascii_entity_id(raw: &str, max_len: usize) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > max_len {
        return Err(format!("ID must be between 1 and {max_len} characters"));
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
    {
        return Err("ID must contain only ASCII letters, digits, '_' or '-'".to_string());
    }
    Ok(trimmed.to_string())
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApiErrorBody {
    pub code: String,
    pub message: String,
}

/// Privacy-preserving summary of unsynced local accounts detected by or reported to the server.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalDiscoverySummary {
    pub unsynced_local_accounts: usize,
    pub total_local_notebooks: usize,
}

/// Client report carrying only aggregate local account and notebook counts.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalDiscoveryReport {
    pub client_id: String,
    pub unsynced_local_accounts: usize,
    pub total_local_notebooks: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerInfoResponse {
    pub status: String,
    pub service: String,
    pub version: String,
    pub protocol_version: u32,
    pub registration_open: bool,
    pub storage_engine: String,
    pub max_notebook_bytes: usize,
    #[serde(default)]
    pub local_discovery: LocalDiscoverySummary,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserProfile {
    pub user_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    pub username: String,
    pub display_name: String,
    pub created_at_ms: i64,
    #[serde(default)]
    pub must_change_password: bool,
    #[serde(default)]
    pub e2ee_state: E2eeAccountState,
    #[serde(default)]
    pub encryption_mode: AccountEncryptionMode,
}

impl UserProfile {
    /// Returns the primary human-facing identifier (`email` if set, otherwise `@username`).
    pub fn primary_label(&self) -> String {
        match self.email.as_deref() {
            Some(email) if !email.trim().is_empty() => email.to_string(),
            _ => format!("@{}", self.username),
        }
    }

    /// Resolves the effective encryption mode, preserving backward compatibility for
    /// encrypted accounts created before `encryption_mode` was persisted explicitly.
    #[must_use]
    pub const fn effective_encryption_mode(&self) -> AccountEncryptionMode {
        match self.encryption_mode {
            AccountEncryptionMode::Unencrypted
                if !matches!(self.e2ee_state, E2eeAccountState::LegacyPlaintext) =>
            {
                AccountEncryptionMode::EndToEnd
            }
            mode => mode,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegisterRequest {
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub username: String,
    pub password: String,
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub device_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub e2ee_key_bundle: Option<E2eeKeyBundle>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub encryption_mode: Option<AccountEncryptionMode>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoginRequest {
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub username: String,
    pub password: String,
    #[serde(default)]
    pub device_name: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckEmailRequest {
    pub email: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckEmailResponse {
    pub exists: bool,
    #[serde(default)]
    pub registration_open: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangeEmailRequest {
    pub current_password: String,
    pub new_email: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateProfileRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangePasswordRequest {
    pub current_password: String,
    pub new_password: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_key_bundle: Option<E2eeKeyBundle>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompletePasswordResetRequest {
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub username: String,
    pub recovery_code: String,
    pub new_password: String,
    #[serde(default)]
    pub device_name: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RefreshRequest {
    pub refresh_token: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogoutRequest {
    #[serde(default)]
    pub refresh_token: Option<String>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthResponse {
    pub access_token: String,
    pub refresh_token: String,
    pub expires_at_ms: i64,
    pub refresh_expires_at_ms: i64,
    pub user: UserProfile,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub e2ee_key_bundle: Option<E2eeKeyBundle>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub managed_dek_b64: Option<String>,
}

impl std::fmt::Debug for AuthResponse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AuthResponse")
            .field("access_token", &"[REDACTED]")
            .field("refresh_token", &"[REDACTED]")
            .field("expires_at_ms", &self.expires_at_ms)
            .field("refresh_expires_at_ms", &self.refresh_expires_at_ms)
            .field("user", &self.user)
            .field("server_id", &self.server_id)
            .field("has_e2ee_key_bundle", &self.e2ee_key_bundle.is_some())
            .field(
                "managed_dek_b64",
                &self.managed_dek_b64.as_ref().map(|_| "[REDACTED]"),
            )
            .finish()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RemoteNotebookRecord {
    pub notebook_id: String,
    pub version: u64,
    pub cursor: u64,
    pub deleted: bool,
    pub updated_at_ms: i64,
    #[serde(default)]
    pub deleted_at_ms: Option<i64>,
    #[serde(default)]
    pub title: String,
    pub content_hash: String,
    #[serde(default)]
    pub body_hash: String,
    #[serde(default)]
    pub meta_hash: String,
    #[serde(default)]
    pub meta_updated_at_ms: i64,
    #[serde(default)]
    pub document: Option<Document>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub encrypted_blob_b64: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ciphertext_sha256: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteFolderRecord {
    pub folder_id: String,
    pub version: u64,
    pub cursor: u64,
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub color_hex: Option<String>,
    pub deleted: bool,
    pub updated_at_ms: i64,
    #[serde(default)]
    pub deleted_at_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub encrypted_payload_b64: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ciphertext_sha256: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RemotePrefsRecord {
    pub version: u64,
    pub updated_at_ms: i64,
    pub content_hash: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prefs: Option<UserStudioConfig>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub encrypted_prefs_b64: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ciphertext_sha256: Option<String>,
}

/// Server-stored logical session state record containing ONLY logical resume data
/// (last opened notebook ID and active view/position) or its opaque `PCE1` ciphertext.
/// Strictly free of desktop window geometry, maximize state, and monitor metadata.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RemoteSessionStateRecord {
    pub version: u64,
    pub updated_at_ms: i64,
    pub content_hash: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<LogicalSessionState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub encrypted_state_b64: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ciphertext_sha256: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncWaitResponse {
    pub changed: bool,
    pub server_cursor: u64,
    #[serde(default)]
    pub prefs_version: u64,
    #[serde(default)]
    pub session_state_version: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SyncPullResponse {
    pub server_cursor: u64,
    pub user: UserProfile,
    pub notebooks: Vec<RemoteNotebookRecord>,
    #[serde(default)]
    pub folders: Vec<RemoteFolderRecord>,
    #[serde(default)]
    pub studio_prefs: Option<RemotePrefsRecord>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_state: Option<RemoteSessionStateRecord>,
    #[serde(default)]
    pub e2ee_state: E2eeAccountState,
    #[serde(default)]
    pub encryption_mode: AccountEncryptionMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub e2ee_key_bundle: Option<E2eeKeyBundle>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LocalNotebookChange {
    pub notebook_id: String,
    pub base_version: u64,
    pub deleted: bool,
    pub updated_at_ms: i64,
    #[serde(default)]
    pub deleted_at_ms: Option<i64>,
    pub content_hash: String,
    #[serde(default)]
    pub body_hash: String,
    #[serde(default)]
    pub meta_hash: String,
    #[serde(default)]
    pub meta_updated_at_ms: i64,
    #[serde(default)]
    pub document: Option<Document>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub encrypted_blob_b64: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ciphertext_sha256: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalFolderChange {
    pub folder_id: String,
    pub base_version: u64,
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub color_hex: Option<String>,
    pub deleted: bool,
    pub updated_at_ms: i64,
    #[serde(default)]
    pub deleted_at_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub encrypted_payload_b64: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ciphertext_sha256: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LocalPrefsPush {
    pub base_version: u64,
    pub content_hash: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prefs: Option<UserStudioConfig>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub encrypted_prefs_b64: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ciphertext_sha256: Option<String>,
}

/// Client upload payload for opted-in per-device logical session state sync.
/// Carries strictly logical fields (last opened notebook and view/position) or their `PCE1`
/// ciphertext — never desktop window geometry, maximize state, or monitor selection.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LocalSessionStatePush {
    pub base_version: u64,
    pub content_hash: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<LogicalSessionState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub encrypted_state_b64: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ciphertext_sha256: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SyncPushRequest {
    pub client_cursor: u64,
    pub device_name: String,
    pub changes: Vec<LocalNotebookChange>,
    #[serde(default)]
    pub folders: Vec<LocalFolderChange>,
    #[serde(default)]
    pub studio_prefs: Option<LocalPrefsPush>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_state: Option<LocalSessionStatePush>,
    #[serde(default)]
    pub force_overwrite: bool,
}

/// Authoritative prune request issued after keeping the local version in conflict resolution.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PruneToLocalRequest {
    #[serde(default)]
    pub keep_notebook_ids: Vec<String>,
    #[serde(default)]
    pub keep_folder_ids: Vec<String>,
    #[serde(default)]
    pub device_name: String,
}

/// Response returned after pruning unchosen server notebooks and folders.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PruneToLocalResponse {
    pub server_cursor: u64,
    pub pruned_notebooks: usize,
    pub pruned_folders: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AcceptedNotebookSync {
    pub notebook_id: String,
    pub new_version: u64,
    pub cursor: u64,
    pub deleted: bool,
    pub content_hash: String,
    #[serde(default)]
    pub body_hash: String,
    #[serde(default)]
    pub meta_hash: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AcceptedFolderSync {
    pub folder_id: String,
    pub new_version: u64,
    pub cursor: u64,
    pub deleted: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ConflictNotebookSync {
    pub notebook_id: String,
    pub server_record: RemoteNotebookRecord,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SyncPushResponse {
    pub server_cursor: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor_before_push: Option<u64>,
    pub accepted: Vec<AcceptedNotebookSync>,
    pub conflicts: Vec<ConflictNotebookSync>,
    #[serde(default)]
    pub accepted_folders: Vec<AcceptedFolderSync>,
    #[serde(default)]
    pub folder_conflicts: Vec<RemoteFolderRecord>,
    pub prefs_version: u64,
    #[serde(default)]
    pub prefs_conflict: Option<RemotePrefsRecord>,
    #[serde(default)]
    pub session_state_version: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_state_conflict: Option<RemoteSessionStateRecord>,
}

/// Encodes arbitrary bytes as lowercase hexadecimal.
pub fn bytes_to_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(char::from(HEX[usize::from(b >> 4)]));
        out.push(char::from(HEX[usize::from(b & 0x0f)]));
    }
    out
}

/// Computes the lowercase hex SHA-256 digest of `bytes`.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    bytes_to_hex(&digest)
}

trait HashSink {
    fn update(&mut self, bytes: &[u8]);
}

impl HashSink for Sha256 {
    fn update(&mut self, bytes: &[u8]) {
        Digest::update(self, bytes);
    }
}

struct MultiHasher<'a, const N: usize>([&'a mut Sha256; N]);

impl<const N: usize> HashSink for MultiHasher<'_, N> {
    fn update(&mut self, bytes: &[u8]) {
        for h in &mut self.0 {
            Digest::update(*h, bytes);
        }
    }
}

#[derive(Default)]
struct PenHashCache {
    last_raw: Option<PenSettings>,
    last_bytes: Vec<u8>,
}

impl PenHashCache {
    fn encoded_pen(&mut self, pen: &PenSettings) -> Option<&[u8]> {
        let hit = self.last_raw.as_ref() == Some(pen);
        if !hit {
            let bytes = serde_json::to_vec(&pen.sanitized()).ok()?;
            self.last_raw = Some(pen.clone());
            self.last_bytes = bytes;
        }
        Some(&self.last_bytes)
    }
}

fn hash_len_bytes<H: HashSink + ?Sized>(hasher: &mut H, bytes: &[u8]) {
    hasher.update(&(bytes.len() as u64).to_le_bytes());
    hasher.update(bytes);
}

fn hash_quantized_sample<H: HashSink + ?Sized>(hasher: &mut H, q: QuantizedSample) {
    hasher.update(&q.x_centipx.to_le_bytes());
    hasher.update(&q.y_centipx.to_le_bytes());
    hasher.update(&q.pressure_q16.to_le_bytes());
    hasher.update(&q.tilt_x_cdeg.to_le_bytes());
    hasher.update(&q.tilt_y_cdeg.to_le_bytes());
    hasher.update(&q.rot_cdeg.to_le_bytes());
    hasher.update(&q.time_ms.to_le_bytes());
}

fn hash_stroke_into<H: HashSink + ?Sized>(
    hasher: &mut H,
    stroke: &InkStroke,
    pen_cache: &mut PenHashCache,
) {
    hasher.update(&stroke.id.0.to_le_bytes());
    if let Some(pen_bytes) = pen_cache.encoded_pen(&stroke.pen) {
        hash_len_bytes(hasher, pen_bytes);
    }
    hasher.update(&(stroke.smoothed_points.len() as u64).to_le_bytes());
    for &sample in stroke.smoothed_points.iter() {
        hash_quantized_sample(hasher, sample.quantize());
    }
}

fn hash_page_groups_into<H: HashSink + ?Sized>(hasher: &mut H, page: &NotebookPage) {
    let has_groups = page.strokes.iter().any(|item| item.group_id > 0)
        || page.texts.iter().any(|item| item.group_id > 0)
        || page.shapes.iter().any(|item| item.group_id > 0)
        || page.images.iter().any(|item| item.group_id > 0);
    if !has_groups {
        return;
    }
    hasher.update(&[0xD8]);
    hasher.update(&(page.strokes.len() as u64).to_le_bytes());
    for item in &page.strokes {
        hasher.update(&item.group_id.to_le_bytes());
    }
    hasher.update(&(page.texts.len() as u64).to_le_bytes());
    for item in &page.texts {
        hasher.update(&item.group_id.to_le_bytes());
    }
    hasher.update(&(page.shapes.len() as u64).to_le_bytes());
    for item in &page.shapes {
        hasher.update(&item.group_id.to_le_bytes());
    }
    hasher.update(&(page.images.len() as u64).to_le_bytes());
    for item in &page.images {
        hasher.update(&item.group_id.to_le_bytes());
    }
}

fn hash_page_into<H: HashSink + ?Sized>(
    hasher: &mut H,
    page: &NotebookPage,
    pen_cache: &mut PenHashCache,
) {
    hasher.update(&page.width.clamp(64, 8192).to_le_bytes());
    hasher.update(&page.height.clamp(64, 8192).to_le_bytes());
    if let Ok(tpl) = serde_json::to_vec(&page.paper_template) {
        hash_len_bytes(hasher, &tpl);
    }
    if let Ok(col) = serde_json::to_vec(&page.paper_color) {
        hash_len_bytes(hasher, &col);
    }
    hasher.update(&(page.strokes.len() as u64).to_le_bytes());
    for stroke in &page.strokes {
        hash_stroke_into(hasher, stroke, pen_cache);
    }
    if let Some(backdrop) = page.pdf_backdrop {
        hasher.update(&[0xD0]);
        hasher.update(&(backdrop.pdf_index as u64).to_le_bytes());
        hasher.update(&(backdrop.page_index as u64).to_le_bytes());
    }
    let rot = page.backdrop_rotation % 4;
    if page.bookmarked
        || rot != 0
        || page.custom_image_backdrop.is_some()
        || page.custom_template_id.is_some()
    {
        hasher.update(&[0xD2]);
        hasher.update(&[u8::from(page.bookmarked), rot]);
        if let Some(img_idx) = page.custom_image_backdrop {
            hasher.update(&[1]);
            hasher.update(&(img_idx as u64).to_le_bytes());
        } else {
            hasher.update(&[0]);
        }
        if let Some(id) = &page.custom_template_id {
            hash_len_bytes(hasher, id.as_bytes());
        } else {
            hash_len_bytes(hasher, &[]);
        }
    }
    if !page.shapes.is_empty() || !page.texts.is_empty() {
        hasher.update(&[0xD5]);
        hasher.update(&(page.shapes.len() as u64).to_le_bytes());
        for shape in &page.shapes {
            if let Ok(shape_bytes) = serde_json::to_vec(&shape.sanitized()) {
                hash_len_bytes(hasher, &shape_bytes);
            }
        }
        hasher.update(&(page.texts.len() as u64).to_le_bytes());
        for text in &page.texts {
            if let Ok(text_bytes) = serde_json::to_vec(&text.sanitized()) {
                hash_len_bytes(hasher, &text_bytes);
            }
        }
    }
    let has_layer_z = page.strokes.iter().any(|s| s.z_order > 0)
        || page.texts.iter().any(|t| t.z_order > 0)
        || page.shapes.iter().any(|s| s.z_order > 0)
        || page.images.iter().any(|im| im.z_order > 0);
    if has_layer_z {
        hasher.update(&[0xD6]);
        hasher.update(&(page.strokes.len() as u64).to_le_bytes());
        for stroke in &page.strokes {
            hasher.update(&stroke.z_order.to_le_bytes());
        }
        hasher.update(&(page.texts.len() as u64).to_le_bytes());
        for text in &page.texts {
            hasher.update(&text.z_order.to_le_bytes());
        }
        hasher.update(&(page.shapes.len() as u64).to_le_bytes());
        for shape in &page.shapes {
            hasher.update(&shape.z_order.to_le_bytes());
        }
        hasher.update(&(page.images.len() as u64).to_le_bytes());
        for img in &page.images {
            hasher.update(&img.z_order.to_le_bytes());
        }
    }
    hash_page_groups_into(hasher, page);
    hash_page_images_into(hasher, page);
    if page.is_cover {
        hasher.update(&[0xD9, 1]);
    }
    if !page.page_spaces.is_empty() {
        hasher.update(&[0xDB]);
        let clean = papercraft_doc::normalize_page_spaces(&page.page_spaces, page.height);
        hasher.update(&(clean.len() as u64).to_le_bytes());
        for band in clean {
            if let Ok(bytes) = serde_json::to_vec(&band) {
                hash_len_bytes(hasher, &bytes);
            }
        }
    }
}

fn hash_custom_cover_into<H: HashSink + ?Sized>(hasher: &mut H, doc: &Document) {
    if let Some(cov) = doc
        .custom_cover
        .as_ref()
        .and_then(papercraft_doc::EmbeddedCoverImage::sanitized)
    {
        hasher.update(&[0xDA]);
        hash_len_bytes(hasher, cov.id.as_bytes());
        hash_len_bytes(hasher, cov.name.as_bytes());
        hash_len_bytes(hasher, cov.png_bytes.as_slice());
    }
}

fn hash_pdf_documents_into<H: HashSink + ?Sized>(hasher: &mut H, doc: &Document) {
    if !doc.pdf_documents.is_empty() {
        hasher.update(&[0xD1]);
        hasher.update(&(doc.pdf_documents.len() as u64).to_le_bytes());
        for pdf in &doc.pdf_documents {
            hash_len_bytes(hasher, pdf.name.as_bytes());
            hash_len_bytes(hasher, pdf.bytes.as_slice());
        }
    }
}

fn hash_image_templates_into<H: HashSink + ?Sized>(hasher: &mut H, doc: &Document) {
    if !doc.image_templates.is_empty() {
        hasher.update(&[0xD4]);
        hasher.update(&(doc.image_templates.len() as u64).to_le_bytes());
        for tpl in &doc.image_templates {
            hash_len_bytes(hasher, tpl.name.as_bytes());
            hash_len_bytes(hasher, tpl.png_bytes.as_slice());
        }
    }
}

fn hash_doc_folder_tags_into<H: HashSink + ?Sized>(hasher: &mut H, doc: &Document) {
    let folder = papercraft_doc::sanitize_folder_path(&doc.folder_path);
    let tags = papercraft_doc::sanitize_notebook_tags(&doc.tags);
    if !folder.is_empty() || doc.favorite || !tags.is_empty() {
        hasher.update(&[0xD3]);
        hash_len_bytes(hasher, folder.as_bytes());
        hasher.update(&[u8::from(doc.favorite)]);
        hasher.update(&(tags.len() as u64).to_le_bytes());
        for tag in &tags {
            hash_len_bytes(hasher, tag.as_bytes());
        }
    }
}

fn hash_page_images_into<H: HashSink + ?Sized>(hasher: &mut H, page: &NotebookPage) {
    if !page.images.is_empty() {
        hasher.update(&[0xD7]);
        hasher.update(&(page.images.len() as u64).to_le_bytes());
        for img in &page.images {
            let clean = img.sanitized();
            hasher.update(&clean.x.to_bits().to_le_bytes());
            hasher.update(&clean.y.to_bits().to_le_bytes());
            hasher.update(&clean.width.to_bits().to_le_bytes());
            hasher.update(&clean.height.to_bits().to_le_bytes());
            hasher.update(&clean.angle_degrees.to_bits().to_le_bytes());
            hasher.update(&clean.pixel_width.to_le_bytes());
            hasher.update(&clean.pixel_height.to_le_bytes());
            hasher.update(&clean.z_order.to_le_bytes());
            hash_len_bytes(hasher, &clean.png_bytes);
            if !clean.svg_bytes.is_empty() {
                hasher.update(&[0x53]);
                hash_len_bytes(hasher, &clean.svg_bytes);
            }
            if let Some(math) = &clean.math {
                let c = math.color.sanitized();
                let norm_f32 = |v: f32| if v == 0.0 { 0.0_f32 } else { v };
                hasher.update(&[0x4D]);
                hash_len_bytes(hasher, math.latex.as_bytes());
                hasher.update(&norm_f32(c.r).to_bits().to_le_bytes());
                hasher.update(&norm_f32(c.g).to_bits().to_le_bytes());
                hasher.update(&norm_f32(c.b).to_bits().to_le_bytes());
                hasher.update(&norm_f32(c.a).to_bits().to_le_bytes());
                hasher.update(&[u8::from(math.display_mode)]);
            }
        }
    }
}

fn hash_document_body_into(hasher: &mut Sha256, doc: &Document) {
    Digest::update(hasher, doc.next_stroke_id.to_le_bytes());

    let page_count = doc.page_count();
    Digest::update(hasher, (page_count as u64).to_le_bytes());
    let mut pen_cache = PenHashCache::default();
    for idx in 0..page_count {
        doc.with_resolved_page(idx, |page| {
            hash_page_into(hasher, page, &mut pen_cache);
        });
    }
    hash_pdf_documents_into(hasher, doc);
    hash_image_templates_into(hasher, doc);
}

fn hash_document_meta_into(hasher: &mut Sha256, doc: &Document) {
    let clean_title = papercraft_doc::sanitize_notebook_title(&doc.title);
    hash_len_bytes(hasher, clean_title.as_bytes());
    if let Ok(cover_bytes) = serde_json::to_vec(&doc.cover) {
        hash_len_bytes(hasher, &cover_bytes);
    }
    hash_custom_cover_into(hasher, doc);
    let folder = papercraft_doc::sanitize_folder_path(&doc.folder_path);
    let tags = papercraft_doc::sanitize_notebook_tags(&doc.tags);
    hash_len_bytes(hasher, folder.as_bytes());
    Digest::update(hasher, [u8::from(doc.favorite)]);
    Digest::update(hasher, (tags.len() as u64).to_le_bytes());
    for tag in &tags {
        hash_len_bytes(hasher, tag.as_bytes());
    }
}

/// Combined canonical hashes for a [`Document`] computed in a single pass over all pages
/// and embedded binary assets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocumentCanonicalHashes {
    pub content_hash: String,
    pub body_hash: String,
    pub meta_hash: String,
    pub page_hashes: Vec<String>,
}

/// Computes `canonical_document_hash`, `canonical_document_body_hash`, `canonical_document_meta_hash`,
/// and `canonical_document_page_hashes` in a single pass over `doc`.
pub fn canonical_document_all_hashes(doc: &Document) -> DocumentCanonicalHashes {
    let mut doc_hasher = Sha256::new();
    Digest::update(&mut doc_hasher, b"papercraft-doc-canonical-v2");
    let mut body_hasher = Sha256::new();
    Digest::update(&mut body_hasher, b"papercraft-doc-body-v1");
    let mut meta_hasher = Sha256::new();
    Digest::update(&mut meta_hasher, b"papercraft-doc-meta-v1");

    let clean_title = papercraft_doc::sanitize_notebook_title(&doc.title);
    {
        let mut title_pair = MultiHasher([&mut doc_hasher, &mut meta_hasher]);
        hash_len_bytes(&mut title_pair, clean_title.as_bytes());
        if let Ok(cover_bytes) = serde_json::to_vec(&doc.cover) {
            hash_len_bytes(&mut title_pair, &cover_bytes);
        }
        hash_custom_cover_into(&mut title_pair, doc);
    }

    hash_document_meta_after_title_cover(&mut meta_hasher, doc);

    let next_stroke_id = doc.next_stroke_id.to_le_bytes();
    Digest::update(&mut doc_hasher, next_stroke_id);
    Digest::update(&mut body_hasher, next_stroke_id);

    let page_count = doc.page_count();
    let page_count_bytes = (page_count as u64).to_le_bytes();
    Digest::update(&mut doc_hasher, page_count_bytes);
    Digest::update(&mut body_hasher, page_count_bytes);

    let mut page_hashes = Vec::with_capacity(page_count);
    let mut pen_cache = PenHashCache::default();
    for idx in 0..page_count {
        doc.with_resolved_page(idx, |page| {
            let mut page_hasher = Sha256::new();
            Digest::update(&mut page_hasher, b"papercraft-page-canonical-v1");
            {
                let mut multi = MultiHasher([&mut body_hasher, &mut doc_hasher, &mut page_hasher]);
                hash_page_into(&mut multi, page, &mut pen_cache);
            }
            page_hashes.push(bytes_to_hex(&page_hasher.finalize()));
        });
    }

    {
        let mut pdf_pair = MultiHasher([&mut body_hasher, &mut doc_hasher]);
        hash_pdf_documents_into(&mut pdf_pair, doc);
    }
    hash_doc_folder_tags_into(&mut doc_hasher, doc);
    {
        let mut tpl_pair = MultiHasher([&mut body_hasher, &mut doc_hasher]);
        hash_image_templates_into(&mut tpl_pair, doc);
    }

    DocumentCanonicalHashes {
        content_hash: bytes_to_hex(&doc_hasher.finalize()),
        body_hash: bytes_to_hex(&body_hasher.finalize()),
        meta_hash: bytes_to_hex(&meta_hasher.finalize()),
        page_hashes,
    }
}

fn hash_document_meta_after_title_cover(hasher: &mut Sha256, doc: &Document) {
    let folder = papercraft_doc::sanitize_folder_path(&doc.folder_path);
    let tags = papercraft_doc::sanitize_notebook_tags(&doc.tags);
    hash_len_bytes(hasher, folder.as_bytes());
    Digest::update(hasher, [u8::from(doc.favorite)]);
    Digest::update(hasher, (tags.len() as u64).to_le_bytes());
    for tag in &tags {
        hash_len_bytes(hasher, tag.as_bytes());
    }
}

/// Computes a deterministic SHA-256 hash covering only page, ink, text, shape, image, and backdrop
/// content (excluding notebook metadata like title, cover, folder, favorite, or tags).
pub fn canonical_document_body_hash(doc: &Document) -> String {
    let mut hasher = Sha256::new();
    Digest::update(&mut hasher, b"papercraft-doc-body-v1");
    hash_document_body_into(&mut hasher, doc);
    bytes_to_hex(&hasher.finalize())
}

/// Computes a deterministic SHA-256 hash covering only notebook metadata (`title`, `cover`,
/// `folder_path`, `favorite`, and `tags`) for Last-Write-Wins metadata conflict resolution.
pub fn canonical_document_meta_hash(doc: &Document) -> String {
    let mut hasher = Sha256::new();
    Digest::update(&mut hasher, b"papercraft-doc-meta-v1");
    hash_document_meta_into(&mut hasher, doc);
    bytes_to_hex(&hasher.finalize())
}

/// Computes a deterministic SHA-256 content hash for a [`Document`] snapshot,
/// invariant across `.ncraft` v2 binary save/load and active-page serialization deduplication.
pub fn canonical_document_hash(doc: &Document) -> String {
    let mut hasher = Sha256::new();
    Digest::update(&mut hasher, b"papercraft-doc-canonical-v2");
    let clean_title = papercraft_doc::sanitize_notebook_title(&doc.title);
    hash_len_bytes(&mut hasher, clean_title.as_bytes());
    if let Ok(cover_bytes) = serde_json::to_vec(&doc.cover) {
        hash_len_bytes(&mut hasher, &cover_bytes);
    }
    hash_custom_cover_into(&mut hasher, doc);
    Digest::update(&mut hasher, doc.next_stroke_id.to_le_bytes());

    let page_count = doc.page_count();
    Digest::update(&mut hasher, (page_count as u64).to_le_bytes());
    let mut pen_cache = PenHashCache::default();
    for idx in 0..page_count {
        doc.with_resolved_page(idx, |page| {
            hash_page_into(&mut hasher, page, &mut pen_cache);
        });
    }
    hash_pdf_documents_into(&mut hasher, doc);
    hash_doc_folder_tags_into(&mut hasher, doc);
    hash_image_templates_into(&mut hasher, doc);
    bytes_to_hex(&hasher.finalize())
}

/// Computes a deterministic SHA-256 hash covering a single [`NotebookPage`] including ink strokes,
/// text items, vector shapes, raster images, paper style, templates, and backdrops.
pub fn canonical_page_hash(page: &NotebookPage) -> String {
    let mut hasher = Sha256::new();
    Digest::update(&mut hasher, b"papercraft-page-canonical-v1");
    let mut pen_cache = PenHashCache::default();
    hash_page_into(&mut hasher, page, &mut pen_cache);
    bytes_to_hex(&hasher.finalize())
}

/// Computes deterministic per-page hashes across `doc` pages for 3-way page conflict
/// merging in Offline-First sync sessions without cloning the full page vector.
pub fn canonical_document_page_hashes(doc: &Document) -> Vec<String> {
    let page_count = doc.page_count();
    let mut out = Vec::with_capacity(page_count);
    let mut pen_cache = PenHashCache::default();
    for idx in 0..page_count {
        doc.with_resolved_page(idx, |page| {
            let mut hasher = Sha256::new();
            Digest::update(&mut hasher, b"papercraft-page-canonical-v1");
            hash_page_into(&mut hasher, page, &mut pen_cache);
            out.push(bytes_to_hex(&hasher.finalize()));
        });
    }
    out
}

/// Computes a deterministic SHA-256 content hash for [`UserStudioConfig`].
pub fn canonical_prefs_hash(prefs: &UserStudioConfig) -> String {
    let clean = prefs.sanitized();
    match serde_json::to_vec(&clean) {
        Ok(bytes) => sha256_hex(&bytes),
        Err(_) => String::new(),
    }
}

/// Computes a deterministic SHA-256 content hash for [`LogicalSessionState`], ignoring
/// `updated_at_ms` so identical notebook/view positions hash identically across devices.
#[must_use]
pub fn canonical_logical_session_hash(state: &LogicalSessionState) -> String {
    let mut normalized = state.sanitized();
    normalized.updated_at_ms = 0;
    if let Some(ref mut view) = normalized.last_view {
        if let Some(ref mut z) = view.zoom {
            *z = (*z * 1000.0).round() / 1000.0;
        }
        if let Some(ref mut pan) = view.pan {
            pan[0] = (pan[0] * 10.0).round() / 10.0;
            pan[1] = (pan[1] * 10.0).round() / 10.0;
        }
    }
    match serde_json::to_vec(&normalized) {
        Ok(bytes) => sha256_hex(&bytes),
        Err(_) => String::new(),
    }
}

/// Returns current UNIX epoch time in milliseconds, clamped cleanly to `i64`.
#[cfg(not(target_arch = "wasm32"))]
pub fn now_unix_ms() -> i64 {
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    i64::try_from(ms).unwrap_or(i64::MAX)
}

/// Returns current UNIX epoch time in milliseconds using JS `Date.now()` on WebAssembly.
#[cfg(target_arch = "wasm32")]
pub fn now_unix_ms() -> i64 {
    let ms = js_sys::Date::now();
    if ms.is_finite() && ms >= 0.0 {
        ms.min(i64::MAX as f64) as i64
    } else {
        0
    }
}

/// Converts a UNIX timestamp in milliseconds to local civil `(year, month, day, hour, minute)` on WebAssembly.
#[cfg(target_arch = "wasm32")]
#[must_use]
pub fn local_civil_datetime_wasm(unix_ms: i64) -> Option<(i32, u8, u8, u8, u8)> {
    let d = js_sys::Date::new_0();
    let t = d.set_time(unix_ms as f64);
    if !t.is_finite() {
        return None;
    }
    let year = i32::try_from(d.get_full_year()).ok()?;
    let month = u8::try_from(d.get_month().saturating_add(1))
        .ok()?
        .clamp(1, 12);
    let day = u8::try_from(d.get_date()).ok()?.clamp(1, 31);
    let hour = u8::try_from(d.get_hours()).ok()?.min(23);
    let minute = u8::try_from(d.get_minutes()).ok()?.min(59);
    Some((year, month, day, hour, minute))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn normalize_server_url_supports_local_vpn_ipv6_and_rejects_hostile_urls() {
        assert_eq!(
            normalize_server_url("127.0.0.1:8787").unwrap(),
            "http://127.0.0.1:8787"
        );
        assert_eq!(
            normalize_server_url("  https://my-pc.tailnet.ts.net/  ").unwrap(),
            "https://my-pc.tailnet.ts.net"
        );
        assert_eq!(
            normalize_server_url("http://100.64.0.12:8787/").unwrap(),
            "http://100.64.0.12:8787"
        );
        assert_eq!(
            normalize_server_url("http://[::1]:8787").unwrap(),
            "http://[::1]:8787"
        );

        assert!(normalize_server_url("").is_err());
        assert!(normalize_server_url("ftp://127.0.0.1:8787").is_err());
        assert!(normalize_server_url("http://user:pass@127.0.0.1:8787").is_err());
        assert!(normalize_server_url("http://127.0.0.1:0").is_err());
        assert!(normalize_server_url("http://bad host:8787").is_err());
        assert!(normalize_server_url("http://127.0.0.1:8787?x=1").is_err());

        assert_eq!(
            normalize_server_url("https://Notes.Example.TS.NET/MyPath/").unwrap(),
            "https://notes.example.ts.net/MyPath"
        );
        assert_eq!(
            normalize_server_url("http://[FD00::AB]:8787/").unwrap(),
            "http://[fd00::ab]:8787"
        );
    }

    #[test]
    fn sanitize_server_id_and_legacy_deserialization_without_server_id() {
        assert_eq!(
            sanitize_server_id("  srv_550e8400-e29b-41d4-a716-446655440000 "),
            Some("srv_550e8400-e29b-41d4-a716-446655440000".to_string())
        );
        assert_eq!(sanitize_server_id(""), None);
        assert_eq!(sanitize_server_id("   "), None);
        assert_eq!(sanitize_server_id(&"a".repeat(65)), None);
        assert_eq!(sanitize_server_id("bad id"), None);
        assert_eq!(sanitize_server_id("bad/id"), None);

        let legacy_info: ServerInfoResponse = serde_json::from_str(
            r#"{
                "status":"ok",
                "service":"papercraft-server",
                "version":"0.11.0",
                "protocol_version":1,
                "registration_open":true,
                "storage_engine":"redb",
                "max_notebook_bytes":1048576
            }"#,
        )
        .unwrap();
        assert_eq!(legacy_info.server_id, None);

        let legacy_auth: AuthResponse = serde_json::from_str(
            r#"{
                "access_token":"nca_1",
                "refresh_token":"ncr_1",
                "expires_at_ms":100,
                "refresh_expires_at_ms":200,
                "user":{
                    "user_id":"u-1",
                    "username":"alex",
                    "display_name":"Alex",
                    "created_at_ms":10
                }
            }"#,
        )
        .unwrap();
        assert_eq!(legacy_auth.server_id, None);
    }

    #[test]
    fn username_password_and_notebook_id_validation_handle_edge_cases() {
        assert_eq!(
            normalize_username("  Alex_01 ").unwrap(),
            ("Alex_01".to_string(), "alex_01".to_string())
        );
        assert!(normalize_username("ab").is_err());
        assert!(normalize_username("_alex").is_err());
        assert!(normalize_username("alex@home").is_err());

        assert!(validate_password("correct-horse-123").is_ok());
        assert!(validate_password("short").is_err());
        assert!(validate_password("bad\npassword").is_err());

        assert_eq!(
            validate_notebook_id("nb-550e8400_1").unwrap(),
            "nb-550e8400_1"
        );
        assert!(validate_notebook_id("../etc").is_err());
        assert!(validate_notebook_id("").is_err());
    }

    #[test]
    fn canonical_hashes_are_deterministic_and_sensitive_to_edits() {
        let mut doc = Document::default();
        let h1 = canonical_document_hash(&doc);
        let h2 = canonical_document_hash(&doc);
        assert_eq!(h1.len(), 64);
        assert_eq!(h1, h2);

        doc.title = "Updated Title".to_string();
        let h3 = canonical_document_hash(&doc);
        assert_ne!(h1, h3);

        let mut prefs = UserStudioConfig::default();
        let p1 = canonical_prefs_hash(&prefs);
        prefs.theme = papercraft_doc::UiTheme::Dark;
        let p2 = canonical_prefs_hash(&prefs);
        assert_ne!(p1, p2);
        prefs.set_folder_color(
            "School",
            Some(papercraft_doc::NotebookCover::custom_rgb(0x25, 0x63, 0xEB).primary_color()),
        );
        let p3 = canonical_prefs_hash(&prefs);
        assert_ne!(p2, p3);
        prefs.set_tag_color(
            "exam",
            Some(papercraft_doc::NotebookCover::custom_rgb(0x0D, 0x94, 0x88).primary_color()),
        );
        let p4 = canonical_prefs_hash(&prefs);
        assert_ne!(p3, p4);

        let mut org = Document::default();
        let base_hash = canonical_document_hash(&org);
        org.folder_path = "School/Math".to_string();
        let folder_hash = canonical_document_hash(&org);
        assert_ne!(base_hash, folder_hash);
        org.favorite = true;
        org.tags = vec!["exam".to_string()];
        let fav_tag_hash = canonical_document_hash(&org);
        assert_ne!(folder_hash, fav_tag_hash);
        org.bookmarked = true;
        org.sync_active_to_pages();
        assert_ne!(fav_tag_hash, canonical_document_hash(&org));

        // Body hash stays invariant across metadata edits; meta hash tracks metadata only.
        let mut a = Document::default();
        let b = Document {
            title: "Renamed".to_string(),
            folder_path: "Work/Meetings".to_string(),
            favorite: true,
            tags: vec!["urgent".to_string()],
            ..Default::default()
        };
        assert_eq!(
            canonical_document_body_hash(&a),
            canonical_document_body_hash(&b)
        );
        assert_ne!(
            canonical_document_meta_hash(&a),
            canonical_document_meta_hash(&b)
        );
        a.paper_template = papercraft_doc::PaperTemplate::Grid;
        a.sync_active_to_pages();
        assert_ne!(
            canonical_document_body_hash(&a),
            canonical_document_body_hash(&b)
        );

        // System font family metadata on text items, spans, and recent_fonts affects canonical hashes.
        let mut font_doc = Document::default();
        let base_font_hash = canonical_document_hash(&font_doc);
        font_doc
            .texts
            .push(std::sync::Arc::new(papercraft_doc::TextItem {
                text: "Hello".to_string(),
                font: papercraft_doc::TextFont::Sans,
                ..papercraft_doc::TextItem::default()
            }));
        font_doc.sync_active_to_pages();
        let builtin_text_hash = canonical_document_hash(&font_doc);
        assert_ne!(base_font_hash, builtin_text_hash);

        std::sync::Arc::make_mut(&mut font_doc.texts[0]).font_family = Some("Georgia".to_string());
        font_doc.sync_active_to_pages();
        let sys_text_hash = canonical_document_hash(&font_doc);
        assert_ne!(builtin_text_hash, sys_text_hash);

        std::sync::Arc::make_mut(&mut font_doc.texts[0]).set_span_font_choice(
            0,
            2,
            Some(papercraft_doc::TextFontChoice::System(
                "Consolas".to_string(),
            )),
        );
        font_doc.sync_active_to_pages();
        assert_ne!(sys_text_hash, canonical_document_hash(&font_doc));

        let base_prefs = UserStudioConfig::default();
        let base_prefs_hash = canonical_prefs_hash(&base_prefs);
        let mut recent_prefs = base_prefs.clone();
        assert!(recent_prefs.record_recent_font("Georgia"));
        assert_ne!(base_prefs_hash, canonical_prefs_hash(&recent_prefs));

        let mut ordered_prefs = base_prefs.clone();
        ordered_prefs.toolbar_tool_order = papercraft_doc::sanitize_toolbar_tool_order(&[
            papercraft_doc::ToolbarTool::Select,
            papercraft_doc::ToolbarTool::BrushPen,
            papercraft_doc::ToolbarTool::FountainPen,
        ]);
        assert_ne!(base_prefs_hash, canonical_prefs_hash(&ordered_prefs));

        let mut pointer_style_prefs = base_prefs.clone();
        pointer_style_prefs.pen_pointer_style = papercraft_doc::PenPointerStyle::Dot;
        assert_ne!(base_prefs_hash, canonical_prefs_hash(&pointer_style_prefs));

        let mut pointer_scale_prefs = base_prefs.clone();
        pointer_scale_prefs.pen_pointer_scale = 1.65;
        assert_ne!(base_prefs_hash, canonical_prefs_hash(&pointer_scale_prefs));

        let mut hide_pointer_prefs = base_prefs.clone();
        hide_pointer_prefs.hide_pointer_while_writing = true;
        assert_ne!(base_prefs_hash, canonical_prefs_hash(&hide_pointer_prefs));

        let mut quick_shapes_prefs = base_prefs;
        quick_shapes_prefs.enabled_optional_toolbar_tools = vec![
            papercraft_doc::ToolbarTool::ShapeRectangle,
            papercraft_doc::ToolbarTool::ShapeTriangle,
        ];
        assert_ne!(base_prefs_hash, canonical_prefs_hash(&quick_shapes_prefs));
    }

    #[test]
    fn canonical_prefs_hash_tracks_default_text_font() {
        let base_prefs = UserStudioConfig::default();
        let base_prefs_hash = canonical_prefs_hash(&base_prefs);

        let mut mono_default_prefs = base_prefs.clone();
        mono_default_prefs.default_text_font =
            papercraft_doc::TextFontChoice::BuiltIn(papercraft_doc::TextFont::Monospace);
        let mono_default_hash = canonical_prefs_hash(&mono_default_prefs);
        assert_ne!(base_prefs_hash, mono_default_hash);

        let mut sys_default_prefs = base_prefs;
        sys_default_prefs.default_text_font =
            papercraft_doc::TextFontChoice::System("Georgia".to_string());
        let sys_default_hash = canonical_prefs_hash(&sys_default_prefs);
        assert_ne!(base_prefs_hash, sys_default_hash);
        assert_ne!(mono_default_hash, sys_default_hash);
    }

    #[test]
    fn canonical_prefs_hash_tracks_pressure_sensitivity() {
        let base_prefs = UserStudioConfig::default();
        assert!(base_prefs.pressure_sensitivity_enabled);
        let base_hash = canonical_prefs_hash(&base_prefs);

        let mut uniform_prefs = base_prefs;
        uniform_prefs.pressure_sensitivity_enabled = false;
        let uniform_hash = canonical_prefs_hash(&uniform_prefs);
        assert_ne!(base_hash, uniform_hash);
    }

    #[test]
    fn email_normalization_and_validation() {
        assert_eq!(
            normalize_email("  Alex.Notes@Example.COM ").unwrap(),
            (
                "Alex.Notes@Example.COM".to_string(),
                "alex.notes@example.com".to_string()
            )
        );
        assert!(normalize_email("not-an-email").is_err());
        assert!(normalize_email("@example.com").is_err());
        assert!(normalize_email("user@localhost").is_err());
        assert!(normalize_email("user@.example.com").is_err());
        assert!(normalize_email("user@example..com").is_err());
        assert!(normalize_email("a b@example.com").is_err());
        assert_eq!(
            derive_username_from_email("alex.notes+1@example.com"),
            "alex.notes_1"
        );
    }

    #[test]
    fn discovery_and_force_overwrite_protocol_defaults() {
        let legacy_info = serde_json::json!({
            "status": "ok",
            "service": "papercraft-server",
            "version": "0.1.0",
            "protocol_version": 1,
            "registration_open": true,
            "storage_engine": "redb",
            "max_notebook_bytes": 1024
        });
        let decoded: ServerInfoResponse = serde_json::from_value(legacy_info).unwrap();
        assert_eq!(decoded.local_discovery, LocalDiscoverySummary::default());

        let push = SyncPushRequest {
            client_cursor: 3,
            device_name: "laptop".to_string(),
            changes: Vec::new(),
            folders: Vec::new(),
            studio_prefs: None,
            session_state: None,
            force_overwrite: true,
        };
        let encoded = serde_json::to_string(&push).unwrap();
        let round: SyncPushRequest = serde_json::from_str(&encoded).unwrap();
        assert!(round.force_overwrite);

        let prune = PruneToLocalRequest {
            keep_notebook_ids: vec!["nb-1".to_string()],
            keep_folder_ids: vec!["fld-1".to_string()],
            device_name: "laptop".to_string(),
        };
        let prune_json = serde_json::to_string(&prune).unwrap();
        let prune_round: PruneToLocalRequest = serde_json::from_str(&prune_json).unwrap();
        assert_eq!(prune_round, prune);
    }

    #[test]
    fn canonical_document_page_hashes_track_single_page_changes() {
        let page1 = NotebookPage::new(
            1404,
            1872,
            papercraft_doc::PaperTemplate::RuledNarrow,
            papercraft_doc::PaperColor::PureWhite,
        );
        let page2 = NotebookPage::new(
            1404,
            1872,
            papercraft_doc::PaperTemplate::Grid,
            papercraft_doc::PaperColor::PureWhite,
        );
        let doc = Document {
            pages: vec![page1, page2],
            current_page: 0,
            ..Default::default()
        };
        let base_hashes = canonical_document_page_hashes(&doc);
        assert_eq!(base_hashes.len(), 2);
        assert_ne!(base_hashes[0], base_hashes[1]);

        let mut modified = doc.clone();
        modified.pages[1]
            .images
            .push(std::sync::Arc::new(papercraft_doc::PageImage {
                x: 20.0,
                y: 30.0,
                width: 120.0,
                height: 80.0,
                angle_degrees: 0.0,
                pixel_width: 4,
                pixel_height: 4,
                png_bytes: std::sync::Arc::new(vec![137, 80, 78, 71]),
                svg_bytes: std::sync::Arc::new(Vec::new()),
                math: None,
                z_order: 1,
                group_id: 0,
            }));
        let next_hashes = canonical_document_page_hashes(&modified);
        assert_eq!(next_hashes.len(), 2);
        assert_eq!(next_hashes[0], base_hashes[0]);
        assert_ne!(next_hashes[1], base_hashes[1]);
    }

    #[test]
    fn canonical_document_all_hashes_matches_standalone_functions_bit_for_bit() {
        use papercraft_doc::{
            EmbeddedImageTemplate, EmbeddedPdf, GeometricShape, NotebookCover, PageImage,
            PaperColor, PaperTemplate, PdfPageBackdrop, StrokeSample, TextItem,
        };
        use std::sync::Arc;

        let mut doc = Document::new(1200, 1600);
        doc.title = "Hash Parity Notebook".to_string();
        doc.cover = NotebookCover::default();
        doc.folder_path = "Math/LinearAlgebra".to_string();
        doc.favorite = true;
        doc.tags = vec!["exam".to_string(), "notes".to_string()];
        doc.pdf_documents.push(EmbeddedPdf {
            name: "slides.pdf".to_string(),
            bytes: Arc::new(b"%PDF-1.4\n%%EOF\n".to_vec()),
        });
        doc.image_templates.push(EmbeddedImageTemplate {
            name: "grid.png".to_string(),
            png_bytes: Arc::new(vec![137, 80, 78, 71, 1, 2, 3]),
        });
        doc.pdf_backdrop = Some(PdfPageBackdrop {
            pdf_index: 0,
            page_index: 0,
        });
        doc.bookmarked = true;
        doc.backdrop_rotation = 3;
        doc.custom_image_backdrop = Some(0);
        doc.custom_template_id = Some("tpl_1".to_string());

        let pts = vec![
            StrokeSample::from_xy_pressure(10.0, 20.0, 0.5),
            StrokeSample::from_xy_pressure(50.0, 70.0, 0.9),
        ];
        for _ in 0..3 {
            let id = doc.alloc_stroke_id();
            doc.strokes.push(Arc::new(
                InkStroke::new(id, PenSettings::fountain_pen(), pts.clone(), pts.clone())
                    .with_z_order(1),
            ));
        }
        doc.texts.push(Arc::new(TextItem {
            text: "Eigenvalues".to_string(),
            z_order: 2,
            ..TextItem::default()
        }));
        doc.shapes.push(Arc::new(GeometricShape {
            x2: 120.0,
            y2: 80.0,
            z_order: 3,
            ..GeometricShape::default()
        }));
        doc.images.push(Arc::new(PageImage {
            png_bytes: Arc::new(vec![137, 80, 78, 71, 9, 8]),
            z_order: 4,
            ..PageImage::default()
        }));

        doc.add_page(Some(PaperTemplate::Grid), Some(PaperColor::WarmCream));
        let id2 = doc.alloc_stroke_id();
        doc.strokes.push(Arc::new(InkStroke::new(
            id2,
            PenSettings::ball_pen(),
            pts.clone(),
            pts,
        )));

        let all = canonical_document_all_hashes(&doc);
        assert_eq!(all.content_hash, canonical_document_hash(&doc));
        assert_eq!(all.body_hash, canonical_document_body_hash(&doc));
        assert_eq!(all.meta_hash, canonical_document_meta_hash(&doc));
        assert_eq!(all.page_hashes, canonical_document_page_hashes(&doc));
    }

    #[test]
    fn canonical_document_hash_ignores_active_page_navigation() {
        use papercraft_doc::{PaperColor, PaperTemplate};

        let mut doc = Document::new(1200, 1600);
        doc.add_page(Some(PaperTemplate::Grid), Some(PaperColor::WarmCream));
        assert!(doc.select_page(0));
        let h_page0 = canonical_document_hash(&doc);
        let all_page0 = canonical_document_all_hashes(&doc);

        assert!(doc.select_page(1));
        let h_page1 = canonical_document_hash(&doc);
        let all_page1 = canonical_document_all_hashes(&doc);

        assert_eq!(h_page0, h_page1);
        assert_eq!(all_page0.content_hash, h_page0);
        assert_eq!(all_page1.content_hash, h_page1);
    }

    #[test]
    fn canonical_document_and_body_hashes_detect_all_page_image_mutations() {
        use papercraft_doc::PageImage;
        use std::sync::Arc;

        let mut doc = Document::new(1200, 1600);
        let base_doc_hash = canonical_document_hash(&doc);
        let base_body_hash = canonical_document_body_hash(&doc);
        let base_page_hash = canonical_page_hash(&doc.pages[0]);

        // Add image with default z_order = 0 and group_id = 0.
        let mut with_image = doc.clone();
        with_image.images.push(Arc::new(PageImage {
            x: 10.0,
            y: 20.0,
            width: 100.0,
            height: 80.0,
            angle_degrees: 0.0,
            pixel_width: 4,
            pixel_height: 4,
            png_bytes: Arc::new(vec![137, 80, 78, 71, 1]),
            svg_bytes: Arc::new(Vec::new()),
            math: None,
            z_order: 0,
            group_id: 0,
        }));
        with_image.sync_active_to_pages();
        let added_doc_hash = canonical_document_hash(&with_image);
        let added_body_hash = canonical_document_body_hash(&with_image);
        let added_page_hash = canonical_page_hash(&with_image.pages[0]);
        let added_all = canonical_document_all_hashes(&with_image);
        assert_ne!(added_doc_hash, base_doc_hash);
        assert_ne!(added_body_hash, base_body_hash);
        assert_ne!(added_page_hash, base_page_hash);
        assert_eq!(added_all.content_hash, added_doc_hash);
        assert_eq!(added_all.body_hash, added_body_hash);
        assert_eq!(added_all.page_hashes, vec![added_page_hash.clone()]);

        // Move image.
        let mut moved = with_image.clone();
        moved.images[0] = Arc::new(PageImage {
            x: 42.0,
            ..(*moved.images[0]).clone()
        });
        moved.sync_active_to_pages();
        assert_ne!(canonical_document_hash(&moved), added_doc_hash);
        assert_ne!(canonical_document_body_hash(&moved), added_body_hash);

        // Resize image.
        let mut resized = with_image.clone();
        resized.images[0] = Arc::new(PageImage {
            width: 240.0,
            height: 160.0,
            ..(*resized.images[0]).clone()
        });
        resized.sync_active_to_pages();
        assert_ne!(canonical_document_hash(&resized), added_doc_hash);
        assert_ne!(canonical_document_body_hash(&resized), added_body_hash);

        // Rotate image.
        let mut rotated = with_image.clone();
        rotated.images[0] = Arc::new(PageImage {
            angle_degrees: 35.0,
            ..(*rotated.images[0]).clone()
        });
        rotated.sync_active_to_pages();
        assert_ne!(canonical_document_hash(&rotated), added_doc_hash);
        assert_ne!(canonical_document_body_hash(&rotated), added_body_hash);

        // Replace image payload bytes.
        let mut replaced = with_image.clone();
        replaced.images[0] = Arc::new(PageImage {
            png_bytes: Arc::new(vec![137, 80, 78, 71, 9]),
            ..(*replaced.images[0]).clone()
        });
        replaced.sync_active_to_pages();
        assert_ne!(canonical_document_hash(&replaced), added_doc_hash);
        assert_ne!(canonical_document_body_hash(&replaced), added_body_hash);

        // Delete image returns hashes back to baseline.
        let mut deleted = with_image;
        deleted.images.clear();
        deleted.sync_active_to_pages();
        assert_eq!(canonical_document_hash(&deleted), base_doc_hash);
        assert_eq!(canonical_document_body_hash(&deleted), base_body_hash);
        assert_eq!(canonical_page_hash(&deleted.pages[0]), base_page_hash);

        doc.sync_active_to_pages();
        assert_eq!(canonical_document_hash(&doc), base_doc_hash);
    }

    #[test]
    fn canonical_hashes_detect_svg_bytes_mutations_distinct_from_png() {
        use std::sync::Arc;

        use papercraft_doc::PageImage;

        let svg_a = br"<svg viewBox='0 0 10 10'><rect width='10' height='10'/></svg>".to_vec();
        let svg_b = br"<svg viewBox='0 0 10 10'><circle cx='5' cy='5' r='4'/></svg>".to_vec();

        let mut doc_a = Document::new(800, 1000);
        doc_a.images.push(Arc::new(PageImage {
            x: 10.0,
            y: 20.0,
            width: 100.0,
            height: 100.0,
            svg_bytes: Arc::new(svg_a.clone()),
            ..PageImage::default()
        }));
        doc_a.sync_active_to_pages();

        let mut doc_b = doc_a.clone();
        doc_b.images[0] = Arc::new(PageImage {
            svg_bytes: Arc::new(svg_b),
            ..(*doc_b.images[0]).clone()
        });
        doc_b.sync_active_to_pages();

        let mut doc_png = doc_a.clone();
        doc_png.images[0] = Arc::new(PageImage {
            png_bytes: Arc::new(svg_a),
            svg_bytes: Arc::new(Vec::new()),
            ..(*doc_png.images[0]).clone()
        });
        doc_png.sync_active_to_pages();

        assert_ne!(
            canonical_document_hash(&doc_a),
            canonical_document_hash(&doc_b)
        );
        assert_ne!(
            canonical_document_body_hash(&doc_a),
            canonical_document_body_hash(&doc_b)
        );
        assert_ne!(
            canonical_document_hash(&doc_a),
            canonical_document_hash(&doc_png)
        );
    }

    #[test]
    fn canonical_hashes_detect_math_equation_mutations() {
        use std::sync::Arc;

        use papercraft_doc::{MathEquation, PageImage};

        let svg = br"<svg viewBox='0 0 10 10'><rect width='10' height='10'/></svg>".to_vec();
        let mut base = Document::new(800, 1000);
        base.images.push(Arc::new(PageImage {
            x: 10.0,
            y: 20.0,
            width: 100.0,
            height: 40.0,
            svg_bytes: Arc::new(svg),
            ..PageImage::default()
        }));
        base.sync_active_to_pages();
        let base_doc = canonical_document_hash(&base);
        let base_body = canonical_document_body_hash(&base);
        let base_page = canonical_document_page_hashes(&base);

        let mut with_math = base.clone();
        with_math.images[0] = Arc::new(PageImage {
            math: Some(MathEquation {
                latex: "x^2".to_string(),
                display_mode: true,
                ..MathEquation::default()
            }),
            ..(*with_math.images[0]).clone()
        });
        with_math.sync_active_to_pages();
        let math_doc = canonical_document_hash(&with_math);
        let math_body = canonical_document_body_hash(&with_math);
        let math_page = canonical_document_page_hashes(&with_math);
        assert_ne!(math_doc, base_doc);
        assert_ne!(math_body, base_body);
        assert_ne!(math_page, base_page);

        let mut changed_latex = with_math.clone();
        changed_latex.images[0] = Arc::new(PageImage {
            math: Some(MathEquation {
                latex: "y^2".to_string(),
                display_mode: true,
                ..MathEquation::default()
            }),
            ..(*changed_latex.images[0]).clone()
        });
        changed_latex.sync_active_to_pages();
        assert_ne!(canonical_document_hash(&changed_latex), math_doc);
        assert_ne!(canonical_document_body_hash(&changed_latex), math_body);
        assert_ne!(canonical_document_page_hashes(&changed_latex), math_page);

        let mut changed_color = with_math.clone();
        let mut red = MathEquation::default().color;
        red.r = 0.86;
        red.g = 0.15;
        red.b = 0.15;
        changed_color.images[0] = Arc::new(PageImage {
            math: Some(MathEquation {
                latex: "x^2".to_string(),
                color: red,
                display_mode: true,
            }),
            ..(*changed_color.images[0]).clone()
        });
        changed_color.sync_active_to_pages();
        assert_ne!(canonical_document_hash(&changed_color), math_doc);

        let mut changed_mode = with_math.clone();
        changed_mode.images[0] = Arc::new(PageImage {
            math: Some(MathEquation {
                latex: "x^2".to_string(),
                display_mode: false,
                ..MathEquation::default()
            }),
            ..(*changed_mode.images[0]).clone()
        });
        changed_mode.sync_active_to_pages();
        assert_ne!(canonical_document_hash(&changed_mode), math_doc);
    }
}

//! Release manifest schema, URL allowlists, and SHA-256 validation.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::UpdateError;

pub const PUBLISHER_NAME: &str = "Alyx Labs";

pub const DEFAULT_MANIFEST_URL: &str =
    "https://github.com/Alyx-Labs/papercraft/releases/latest/download/latest.json";
pub const DEFAULT_RELEASES_PAGE_URL: &str =
    "https://github.com/Alyx-Labs/papercraft/releases/latest";
pub const OFFICIAL_RELEASES_PREFIX: &str = "https://github.com/Alyx-Labs/papercraft/releases/";
pub const OFFICIAL_DOWNLOAD_PREFIX: &str =
    "https://github.com/Alyx-Labs/papercraft/releases/download/";

pub const ENV_MANIFEST_URL: &str = "PAPERCRAFT_UPDATE_MANIFEST_URL";
pub const ENV_CURRENT_VERSION: &str = "PAPERCRAFT_UPDATE_CURRENT_VERSION";
pub const ENV_INSTALL_CHANNEL: &str = "PAPERCRAFT_UPDATE_CHANNEL";
pub const MSI_INSTALL_MARKER_FILE: &str = ".papercraft-installed";
pub const PORTABLE_MARKER_FILE: &str = "portable.txt";

/// Distribution channel of the currently running PaperCraft installation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum InstallChannel {
    #[default]
    Portable,
    WindowsMsi,
}

impl InstallChannel {
    #[must_use]
    pub const fn is_windows_msi(self) -> bool {
        matches!(self, Self::WindowsMsi)
    }

    #[must_use]
    pub const fn short_label(self) -> &'static str {
        match self {
            Self::Portable => "Portable",
            Self::WindowsMsi => "Installed",
        }
    }

    #[must_use]
    pub fn parse_override(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "portable" | "exe" => Some(Self::Portable),
            "msi" | "installed" => Some(Self::WindowsMsi),
            _ => None,
        }
    }
}

pub const MAX_MANIFEST_BYTES: u64 = 256 * 1024;
pub const MAX_ASSET_BYTES: u64 = 256 * 1024 * 1024;
const MAX_URL_CHARS: usize = 2048;

/// Identifies which PaperCraft desktop binary is requesting an update.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AppId {
    PaperCraft,
    /// The self-hosted sync server control app, branded "Paper Craft Sync".
    /// Its crate, binary, registry, and data identifiers remain `PaperCraft Server`
    /// so existing installations and user data keep upgrading cleanly.
    PaperCraftServer,
}

impl AppId {
    #[must_use]
    pub const fn manifest_key(self) -> &'static str {
        match self {
            Self::PaperCraft => "papercraft",
            Self::PaperCraftServer => "papercraft-server",
        }
    }

    #[must_use]
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::PaperCraft => "PaperCraft",
            Self::PaperCraftServer => "Paper Craft Sync",
        }
    }

    /// Legacy display names previously used for Windows Run startup values or shortcuts.
    #[must_use]
    pub const fn legacy_display_names(self) -> &'static [&'static str] {
        match self {
            Self::PaperCraft => &[],
            Self::PaperCraftServer => &["PaperCraft Server"],
        }
    }

    #[must_use]
    pub const fn executable_name(self) -> &'static str {
        match (self, cfg!(target_os = "windows")) {
            (Self::PaperCraft, true) => "papercraft.exe",
            (Self::PaperCraft, false) => "papercraft",
            (Self::PaperCraftServer, true) => "papercraft-server.exe",
            (Self::PaperCraftServer, false) => "papercraft-server",
        }
    }

    #[must_use]
    pub const fn macos_app_bundle_name(self) -> &'static str {
        match self {
            Self::PaperCraft => "PaperCraft.app",
            Self::PaperCraftServer => "Paper Craft Sync.app",
        }
    }

    /// Legacy macOS `.app` bundle directory names still accepted when extracting update archives.
    #[must_use]
    pub const fn legacy_macos_app_bundle_names(self) -> &'static [&'static str] {
        match self {
            Self::PaperCraft => &[],
            Self::PaperCraftServer => &["PaperCraft Server.app"],
        }
    }

    /// Reverse-DNS bundle / tray / launch-agent identifier under Alyx Labs.
    #[must_use]
    pub const fn bundle_identifier(self) -> &'static str {
        // TODO(org): Adjust reverse-DNS domain if Alyx Labs adopts a custom domain other than com.alyxlabs.
        match self {
            Self::PaperCraft => "com.alyxlabs.papercraft",
            Self::PaperCraftServer => "com.alyxlabs.papercraft.server",
        }
    }

    /// Plain-English application summary used in OS desktop entries and metadata.
    #[must_use]
    pub const fn summary(self) -> &'static str {
        match self {
            Self::PaperCraft => "PaperCraft notebook and handwriting studio",
            Self::PaperCraftServer => "Paper Craft Sync self-hosted sync server control",
        }
    }

    /// Short generic category title used in Freedesktop `.desktop` entries (`GenericName`).
    #[must_use]
    pub const fn generic_name(self) -> &'static str {
        match self {
            Self::PaperCraft => "Handwriting & Notes Studio",
            Self::PaperCraftServer => "Self-Hosted Sync Server",
        }
    }

    /// Explicit Windows AppUserModelID for taskbar grouping and shortcut matching.
    #[must_use]
    pub const fn windows_app_user_model_id(self) -> &'static str {
        self.windows_app_user_model_id_for_build(false)
    }

    /// Explicit Windows AppUserModelID distinguishing development builds from installed releases.
    #[must_use]
    pub const fn windows_app_user_model_id_for_build(self, is_dev: bool) -> &'static str {
        match (self, is_dev) {
            (Self::PaperCraft, false) => "AlyxLabs.PaperCraft",
            (Self::PaperCraft, true) => "AlyxLabs.PaperCraft.Dev",
            (Self::PaperCraftServer, false) => "AlyxLabs.PaperCraftServer",
            (Self::PaperCraftServer, true) => "AlyxLabs.PaperCraftServer.Dev",
        }
    }

    /// Window title distinguishing development builds from installed releases.
    #[must_use]
    pub const fn window_title_for_build(self, is_dev: bool) -> &'static str {
        match (self, is_dev) {
            (Self::PaperCraft, false) => "PaperCraft",
            (Self::PaperCraft, true) => "PaperCraft (Dev)",
            (Self::PaperCraftServer, false) => "Paper Craft Sync",
            (Self::PaperCraftServer, true) => "Paper Craft Sync (Dev)",
        }
    }

    /// Desktop shell application ID distinguishing development builds from installed releases.
    #[must_use]
    pub const fn desktop_app_id_for_build(self, is_dev: bool) -> &'static str {
        match (self, is_dev) {
            (Self::PaperCraft, false) => "papercraft",
            (Self::PaperCraft, true) => "papercraft-dev",
            (Self::PaperCraftServer, false) => "papercraft-server",
            (Self::PaperCraftServer, true) => "papercraft-server-dev",
        }
    }

    /// Reverse-DNS bundle / tray identifier distinguishing development builds from installed releases.
    #[must_use]
    pub const fn bundle_identifier_for_build(self, is_dev: bool) -> &'static str {
        match (self, is_dev) {
            (Self::PaperCraft, false) => "com.alyxlabs.papercraft",
            (Self::PaperCraft, true) => "com.alyxlabs.papercraft.dev",
            (Self::PaperCraftServer, false) => "com.alyxlabs.papercraft.server",
            (Self::PaperCraftServer, true) => "com.alyxlabs.papercraft.server.dev",
        }
    }

    /// Per-user/per-machine Windows registry key written by the MSI installer.
    /// Kept at the legacy `PaperCraft Server` path so existing installations upgrade in place.
    #[must_use]
    pub const fn windows_registry_key(self) -> &'static str {
        match self {
            Self::PaperCraft => r"Software\Alyx Labs\PaperCraft",
            Self::PaperCraftServer => r"Software\Alyx Labs\PaperCraft Server",
        }
    }
}

/// Packaging format of a downloadable release artifact.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AssetFormat {
    #[serde(rename = "exe")]
    Exe,
    #[serde(rename = "appimage")]
    AppImage,
    #[serde(rename = "binary")]
    Binary,
    #[serde(rename = "macos-app-tar-gz")]
    MacOsAppTarGz,
    #[serde(rename = "msi")]
    Msi,
    #[serde(other)]
    Unknown,
}

/// Per-platform downloadable binary entry inside [`ReleaseManifest`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlatformAsset {
    pub file_name: String,
    pub url: String,
    pub sha256: String,
    #[serde(default)]
    pub size_bytes: u64,
    pub format: AssetFormat,
}

/// JSON manifest published alongside GitHub Release artifacts (`latest.json`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseManifest {
    pub schema_version: u32,
    pub version: String,
    #[serde(default)]
    pub tag: String,
    #[serde(default)]
    pub release_url: String,
    #[serde(default)]
    pub published_at: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub assets: BTreeMap<String, BTreeMap<String, PlatformAsset>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub installer_assets: BTreeMap<String, BTreeMap<String, PlatformAsset>>,
}

/// Returns the platform key used inside `ReleaseManifest.assets.<app>.<platform>`.
#[must_use]
pub fn current_platform_key() -> String {
    platform_key_for(std::env::consts::OS, std::env::consts::ARCH)
}

#[must_use]
fn platform_key_for(os: &str, arch: &str) -> String {
    match (os, arch) {
        ("windows", "x86_64") => "windows-x86_64".to_string(),
        ("linux", "x86_64") => "linux-x86_64".to_string(),
        ("macos", "aarch64") => "macos-aarch64".to_string(),
        ("macos", "x86_64") => "macos-x86_64".to_string(),
        (other_os, other_arch) => format!("{other_os}-{other_arch}"),
    }
}

/// Returns a human-readable label describing the host OS and CPU architecture.
#[must_use]
pub fn current_platform_label() -> String {
    platform_label_for(std::env::consts::OS, std::env::consts::ARCH)
}

#[must_use]
fn platform_label_for(os: &str, arch: &str) -> String {
    match (os, arch) {
        ("windows", "x86_64") => "Windows (x86_64)".to_string(),
        ("linux", "x86_64") => "Linux AppImage (x86_64)".to_string(),
        ("macos", "aarch64") => "macOS (Apple Silicon)".to_string(),
        ("macos", "x86_64") => "macOS (Intel)".to_string(),
        (other_os, other_arch) => format!("{other_os} ({other_arch})"),
    }
}

/// Returns a human-readable label describing the host OS, CPU architecture, and install channel.
#[must_use]
pub fn platform_label_with_channel(channel: InstallChannel) -> String {
    platform_label_with_channel_for(std::env::consts::OS, std::env::consts::ARCH, channel)
}

#[must_use]
fn platform_label_with_channel_for(os: &str, arch: &str, channel: InstallChannel) -> String {
    match (os, arch, channel) {
        ("windows", "x86_64", InstallChannel::WindowsMsi) => {
            "Windows (x86_64 · Installed)".to_string()
        }
        ("windows", "x86_64", InstallChannel::Portable) => {
            "Windows (x86_64 · Portable)".to_string()
        }
        _ => platform_label_for(os, arch),
    }
}

/// Formats a byte count into a human-friendly size string (`B`, `KB`, `MB`, `GB`).
#[must_use]
pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;

    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

/// Validates and normalizes a 64-character hexadecimal SHA-256 digest string.
pub fn validate_sha256_hex(raw: &str) -> Result<String, UpdateError> {
    let trimmed = raw.trim();
    if trimmed.len() != 64 || !trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(UpdateError::InvalidManifest(
            "asset `sha256` must be a 64-character hexadecimal digest".to_string(),
        ));
    }
    Ok(trimmed.to_ascii_lowercase())
}

/// Returns `true` when `url` is a local loopback `http://` URL (permitted only for local dev testing).
#[must_use]
pub fn is_loopback_http_url(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    lower.starts_with("http://127.0.0.1:")
        || lower.starts_with("http://127.0.0.1/")
        || lower.starts_with("http://localhost:")
        || lower.starts_with("http://localhost/")
        || lower.starts_with("http://[::1]:")
        || lower.starts_with("http://[::1]/")
}

/// Extracts `scheme://host[:port]` from an HTTP/HTTPS URL.
#[must_use]
pub fn url_origin(url: &str) -> Option<&str> {
    let trimmed = url.trim();
    let scheme_end = trimmed.find("://")?;
    let auth_start = scheme_end + 3;
    let rest = &trimmed[auth_start..];
    if rest.is_empty() {
        return None;
    }
    let auth_len = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    if auth_len == 0 {
        return None;
    }
    Some(&trimmed[..auth_start + auth_len])
}

fn check_basic_url_shape(url: &str) -> Result<&str, UpdateError> {
    let trimmed = url.trim();
    if trimmed.is_empty()
        || trimmed.len() > MAX_URL_CHARS
        || trimmed.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return Err(UpdateError::InvalidUrl(
            "URL is empty, too long, or contains whitespace/control characters".to_string(),
        ));
    }
    Ok(trimmed)
}

/// Validates a manifest URL before performing an HTTP request.
pub fn validate_manifest_url(url: &str, is_override: bool) -> Result<(), UpdateError> {
    let clean = check_basic_url_shape(url)?;
    if !is_override {
        if clean.starts_with(OFFICIAL_RELEASES_PREFIX) {
            return Ok(());
        }
        return Err(UpdateError::InvalidUrl(
            "official manifest URL must point to GitHub Releases".to_string(),
        ));
    }
    if clean.starts_with("https://") || is_loopback_http_url(clean) {
        return Ok(());
    }
    Err(UpdateError::InvalidUrl(
        "override manifest URL must use HTTPS or loopback HTTP".to_string(),
    ))
}

/// Validates a downloadable asset URL against the manifest origin / official GitHub release rules.
pub fn validate_asset_url(
    asset_url: &str,
    manifest_url: &str,
    is_override: bool,
) -> Result<(), UpdateError> {
    let clean_asset = check_basic_url_shape(asset_url)?;
    if clean_asset.starts_with(OFFICIAL_DOWNLOAD_PREFIX) {
        return Ok(());
    }
    if !is_override {
        return Err(UpdateError::InvalidUrl(format!(
            "asset URL `{clean_asset}` is outside official GitHub release downloads"
        )));
    }
    let allowed_scheme = clean_asset.starts_with("https://") || is_loopback_http_url(clean_asset);
    if !allowed_scheme {
        return Err(UpdateError::InvalidUrl(format!(
            "asset URL `{clean_asset}` must use HTTPS or loopback HTTP"
        )));
    }
    let asset_origin = url_origin(clean_asset);
    let manifest_origin = url_origin(manifest_url);
    if asset_origin.is_some() && asset_origin == manifest_origin {
        return Ok(());
    }
    Err(UpdateError::InvalidUrl(format!(
        "override asset URL `{clean_asset}` does not match manifest origin"
    )))
}

/// Validates a human-facing release page URL and falls back to the official releases page on bad input.
#[must_use]
pub fn safe_release_page_url(raw: &str) -> String {
    let trimmed = raw.trim();
    if !trimmed.is_empty()
        && trimmed.len() <= MAX_URL_CHARS
        && !trimmed.chars().any(|c| c.is_control() || c.is_whitespace())
        && (trimmed.starts_with("https://") || is_loopback_http_url(trimmed))
    {
        trimmed.to_string()
    } else {
        DEFAULT_RELEASES_PAGE_URL.to_string()
    }
}

/// Sanitizes an asset `file_name` to a single flat filename (no path separators or traversal).
pub fn sanitize_asset_file_name(raw: &str) -> Result<String, UpdateError> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed == "."
        || trimmed == ".."
        || trimmed.len() > 200
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.chars().any(char::is_control)
    {
        return Err(UpdateError::InvalidManifest(format!(
            "unsafe asset file name `{raw}`"
        )));
    }
    Ok(trimmed.to_string())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn validates_manifest_and_asset_url_allowlists() {
        assert!(validate_manifest_url(DEFAULT_MANIFEST_URL, false).is_ok());
        assert!(validate_manifest_url("https://evil.example.com/latest.json", false).is_err());
        assert!(validate_manifest_url("http://127.0.0.1:8799/latest.json", false).is_err());
        assert!(validate_manifest_url("http://127.0.0.1:8799/latest.json", true).is_ok());
        assert!(validate_manifest_url("http://192.168.1.10:8799/latest.json", true).is_err());

        let official_dl = "https://github.com/Alyx-Labs/papercraft/releases/download/v0.1.2/papercraft-windows-x86_64.exe";
        assert!(validate_asset_url(official_dl, DEFAULT_MANIFEST_URL, false).is_ok());
        let portable_dl = "https://github.com/Alyx-Labs/papercraft/releases/download/v0.6.1/papercraft-windows-x86_64-portable.exe";
        assert!(validate_asset_url(portable_dl, DEFAULT_MANIFEST_URL, false).is_ok());
        assert!(
            validate_asset_url(
                "https://github.com/other/repo/releases/download/v1.0.0/evil.exe",
                DEFAULT_MANIFEST_URL,
                false
            )
            .is_err()
        );
        assert!(
            validate_asset_url(
                "http://127.0.0.1:8799/assets/papercraft.exe",
                "http://127.0.0.1:8799/latest.json",
                true
            )
            .is_ok()
        );
        assert!(
            validate_asset_url(
                "http://127.0.0.1:9999/assets/papercraft.exe",
                "http://127.0.0.1:8799/latest.json",
                true
            )
            .is_err()
        );
    }

    #[test]
    fn validates_sha256_and_file_names() {
        let valid = "A".repeat(64);
        assert_eq!(validate_sha256_hex(&valid).unwrap(), "a".repeat(64));
        assert!(validate_sha256_hex("abc").is_err());
        assert!(validate_sha256_hex(&"z".repeat(64)).is_err());

        assert_eq!(
            sanitize_asset_file_name("papercraft-windows-x86_64.exe").unwrap(),
            "papercraft-windows-x86_64.exe"
        );
        assert_eq!(
            sanitize_asset_file_name("papercraft-windows-x86_64-portable.exe").unwrap(),
            "papercraft-windows-x86_64-portable.exe"
        );
        assert_eq!(
            sanitize_asset_file_name("papercraft-server-windows-x86_64-portable.exe").unwrap(),
            "papercraft-server-windows-x86_64-portable.exe"
        );
        assert_eq!(
            sanitize_asset_file_name("papercraft-macos-x86_64.tar.gz").unwrap(),
            "papercraft-macos-x86_64.tar.gz"
        );
        assert_eq!(
            sanitize_asset_file_name("papercraft-server-macos-x86_64.tar.gz").unwrap(),
            "papercraft-server-macos-x86_64.tar.gz"
        );
        assert!(sanitize_asset_file_name("../evil.exe").is_err());
        assert!(sanitize_asset_file_name("sub/evil.exe").is_err());
        assert!(sanitize_asset_file_name("sub\\evil.exe").is_err());
        assert!(sanitize_asset_file_name("").is_err());
    }

    #[test]
    fn resolves_platform_keys_and_labels_for_desktop_and_intel_macos() {
        assert_eq!(platform_key_for("windows", "x86_64"), "windows-x86_64");
        assert_eq!(platform_key_for("linux", "x86_64"), "linux-x86_64");
        assert_eq!(platform_key_for("macos", "aarch64"), "macos-aarch64");
        assert_eq!(platform_key_for("macos", "x86_64"), "macos-x86_64");

        assert_eq!(platform_label_for("windows", "x86_64"), "Windows (x86_64)");
        assert_eq!(
            platform_label_for("linux", "x86_64"),
            "Linux AppImage (x86_64)"
        );
        assert_eq!(
            platform_label_for("macos", "aarch64"),
            "macOS (Apple Silicon)"
        );
        assert_eq!(platform_label_for("macos", "x86_64"), "macOS (Intel)");
    }

    #[test]
    fn release_manifest_json_roundtrip() {
        let json_str = r#"{
            "schema_version": 1,
            "version": "0.1.2",
            "tag": "v0.1.2",
            "release_url": "https://github.com/Alyx-Labs/papercraft/releases/tag/v0.1.2",
            "published_at": "2026-11-24T12:00:00Z",
            "notes": "- Added auto-updater",
            "assets": {
                "papercraft": {
                    "windows-x86_64": {
                        "file_name": "papercraft-windows-x86_64.exe",
                        "url": "https://github.com/Alyx-Labs/papercraft/releases/download/v0.1.2/papercraft-windows-x86_64.exe",
                        "sha256": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
                        "size_bytes": 123456,
                        "format": "exe"
                    },
                    "macos-x86_64": {
                        "file_name": "papercraft-macos-x86_64.tar.gz",
                        "url": "https://github.com/Alyx-Labs/papercraft/releases/download/v0.1.2/papercraft-macos-x86_64.tar.gz",
                        "sha256": "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210",
                        "size_bytes": 654321,
                        "format": "macos-app-tar-gz"
                    }
                }
            }
        }"#;
        let parsed: ReleaseManifest = serde_json::from_str(json_str).unwrap();
        assert_eq!(parsed.schema_version, 1);
        assert_eq!(parsed.version, "0.1.2");
        let asset = &parsed.assets["papercraft"]["windows-x86_64"];
        assert_eq!(asset.format, AssetFormat::Exe);
        assert_eq!(asset.size_bytes, 123_456);
        let mac_intel = &parsed.assets["papercraft"]["macos-x86_64"];
        assert_eq!(mac_intel.file_name, "papercraft-macos-x86_64.tar.gz");
        assert_eq!(mac_intel.format, AssetFormat::MacOsAppTarGz);
        assert_eq!(mac_intel.size_bytes, 654_321);
    }

    #[test]
    fn release_manifest_with_installer_assets_is_backwards_compatible_with_v016_clients() {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
        enum LegacyV016AssetFormat {
            #[serde(rename = "exe")]
            Exe,
            #[serde(rename = "appimage")]
            AppImage,
            #[serde(rename = "binary")]
            Binary,
            #[serde(rename = "macos-app-tar-gz")]
            MacOsAppTarGz,
        }

        #[derive(Debug, Deserialize)]
        struct LegacyV016PlatformAsset {
            #[allow(dead_code)]
            file_name: String,
            #[allow(dead_code)]
            url: String,
            #[allow(dead_code)]
            sha256: String,
            #[serde(default)]
            #[allow(dead_code)]
            size_bytes: u64,
            format: LegacyV016AssetFormat,
        }

        #[derive(Debug, Deserialize)]
        struct LegacyV016ReleaseManifest {
            schema_version: u32,
            version: String,
            #[serde(default)]
            assets: BTreeMap<String, BTreeMap<String, LegacyV016PlatformAsset>>,
        }

        let json_str = r#"{
            "schema_version": 1,
            "version": "0.17.0",
            "tag": "v0.17.0",
            "assets": {
                "papercraft": {
                    "windows-x86_64": {
                        "file_name": "papercraft-windows-x86_64-portable.exe",
                        "url": "https://github.com/Alyx-Labs/papercraft/releases/download/v0.17.0/papercraft-windows-x86_64-portable.exe",
                        "sha256": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
                        "size_bytes": 123456,
                        "format": "exe"
                    }
                }
            },
            "installer_assets": {
                "papercraft": {
                    "windows-x86_64": {
                        "file_name": "papercraft-windows-x86_64.msi",
                        "url": "https://github.com/Alyx-Labs/papercraft/releases/download/v0.17.0/papercraft-windows-x86_64.msi",
                        "sha256": "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210",
                        "size_bytes": 234567,
                        "format": "msi"
                    }
                }
            }
        }"#;

        let legacy: LegacyV016ReleaseManifest = serde_json::from_str(json_str).unwrap();
        assert_eq!(legacy.schema_version, 1);
        assert_eq!(legacy.version, "0.17.0");
        assert_eq!(
            legacy.assets["papercraft"]["windows-x86_64"].format,
            LegacyV016AssetFormat::Exe
        );

        let modern: ReleaseManifest = serde_json::from_str(json_str).unwrap();
        assert_eq!(
            modern.assets["papercraft"]["windows-x86_64"].format,
            AssetFormat::Exe
        );
        assert_eq!(
            modern.installer_assets["papercraft"]["windows-x86_64"].format,
            AssetFormat::Msi
        );
        assert_eq!(
            modern.installer_assets["papercraft"]["windows-x86_64"].file_name,
            "papercraft-windows-x86_64.msi"
        );

        let unknown_fmt: AssetFormat = serde_json::from_str("\"future-pkg\"").unwrap();
        assert_eq!(unknown_fmt, AssetFormat::Unknown);

        assert_eq!(
            platform_label_with_channel_for("windows", "x86_64", InstallChannel::WindowsMsi),
            "Windows (x86_64 · Installed)"
        );
        assert_eq!(
            platform_label_with_channel_for("windows", "x86_64", InstallChannel::Portable),
            "Windows (x86_64 · Portable)"
        );
        assert_eq!(
            platform_label_with_channel_for("linux", "x86_64", InstallChannel::Portable),
            "Linux AppImage (x86_64)"
        );
        assert_eq!(
            InstallChannel::parse_override("msi"),
            Some(InstallChannel::WindowsMsi)
        );
        assert_eq!(
            InstallChannel::parse_override("installed"),
            Some(InstallChannel::WindowsMsi)
        );
        assert_eq!(
            InstallChannel::parse_override("portable"),
            Some(InstallChannel::Portable)
        );
        assert_eq!(InstallChannel::parse_override("invalid"), None);
    }

    #[test]
    fn build_identity_helpers_isolate_dev_from_production() {
        for app in [AppId::PaperCraft, AppId::PaperCraftServer] {
            let prod_aumid = app.windows_app_user_model_id_for_build(false);
            let dev_aumid = app.windows_app_user_model_id_for_build(true);
            assert_eq!(prod_aumid, app.windows_app_user_model_id());
            assert!(!dev_aumid.is_empty());
            assert_ne!(prod_aumid, dev_aumid);
            assert!(
                !dev_aumid
                    .chars()
                    .any(|c| c.is_whitespace() || c.is_control())
            );

            let prod_title = app.window_title_for_build(false);
            let dev_title = app.window_title_for_build(true);
            assert_eq!(prod_title, app.display_name());
            assert!(!dev_title.is_empty());
            assert_ne!(prod_title, dev_title);

            let prod_desktop_id = app.desktop_app_id_for_build(false);
            let dev_desktop_id = app.desktop_app_id_for_build(true);
            assert_eq!(prod_desktop_id, app.manifest_key());
            assert!(!dev_desktop_id.is_empty());
            assert_ne!(prod_desktop_id, dev_desktop_id);

            let prod_bundle = app.bundle_identifier_for_build(false);
            let dev_bundle = app.bundle_identifier_for_build(true);
            assert_eq!(prod_bundle, app.bundle_identifier());
            assert!(!dev_bundle.is_empty());
            assert_ne!(prod_bundle, dev_bundle);
        }

        assert!(AppId::PaperCraft.legacy_display_names().is_empty());
        assert!(AppId::PaperCraft.legacy_macos_app_bundle_names().is_empty());
        assert_eq!(
            AppId::PaperCraftServer.legacy_display_names(),
            &["PaperCraft Server"]
        );
        assert_eq!(
            AppId::PaperCraftServer.legacy_macos_app_bundle_names(),
            &["PaperCraft Server.app"]
        );
    }
}

//! Device-local logical session state persistence strictly outside synced notebook folders.
//!
//! Persists per-workspace [`LogicalSessionState`] (last opened notebook ID and last active
//! view/position) into `<desktop_root>/local_session_state.json` using atomic writes.
//!
//! This file lives exclusively in app-private local device storage (alongside
//! `active_session.json` and `.papercraft.lock`) — NEVER inside `profiles/<id>/`,
//! `accounts/<id>/`, `studio_prefs.json`, `sync_manifest.json`, or any user-selected
//! custom/synced notebook folder.
//!
//! Desktop window metadata (window bounds, monitor placement, maximized/fullscreen state)
//! is intentionally excluded from [`LogicalSessionState`] so a future optional sync toggle
//! can read and write only the logical fields.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use papercraft_doc::LogicalSessionState;
use papercraft_sync_protocol::normalize_server_url;
use serde::{Deserialize, Serialize};

use crate::store::{StoreLoadOutcome, sanitize_account_dir_segment, write_bytes_atomic};
use crate::types::{OwnerId, SyncError};

/// Filename of the device-local logical session state store inside `desktop_root`.
pub const LOCAL_SESSION_STATE_FILE: &str = "local_session_state.json";
/// Current schema version for [`LocalSessionStateStore`].
pub const LOCAL_SESSION_STATE_SCHEMA_VERSION: u32 = 1;
/// Upper bound on workspace entries kept in [`LocalSessionStateStore`].
pub const MAX_LOCAL_SESSION_WORKSPACES: usize = 64;
/// Upper bound in bytes when reading [`LOCAL_SESSION_STATE_FILE`] to guard hostile inputs.
pub const MAX_LOCAL_SESSION_FILE_BYTES: u64 = 2 * 1024 * 1024;
const MAX_WORKSPACE_KEY_LEN: usize = 320;

fn default_schema_version() -> u32 {
    LOCAL_SESSION_STATE_SCHEMA_VERSION
}

/// Computes the canonical device-local workspace key for `(owner, server_url)`.
#[must_use]
pub fn workspace_session_key(owner: &OwnerId, server_url: Option<&str>) -> String {
    match owner {
        OwnerId::LocalProfile(pid) => {
            format!("local:{}", sanitize_account_dir_segment(pid))
        }
        OwnerId::CloudUser(uid) => {
            let clean_uid = sanitize_account_dir_segment(uid);
            let clean_url = server_url
                .map(str::trim)
                .filter(|u| !u.is_empty())
                .map(|u| {
                    normalize_server_url(u)
                        .unwrap_or_else(|_| u.trim_end_matches('/').to_string())
                        .to_ascii_lowercase()
                })
                .unwrap_or_default();
            if clean_url.is_empty() {
                format!("cloud:{clean_uid}")
            } else {
                format!("cloud:{clean_url}::{clean_uid}")
            }
        }
    }
}

fn sanitize_workspace_key(raw: &str) -> Option<String> {
    let cleaned: String = raw
        .trim()
        .chars()
        .filter(|ch| !ch.is_control())
        .take(MAX_WORKSPACE_KEY_LEN)
        .collect();
    let trimmed = cleaned.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

/// Versioned device-local logical session store persisted at
/// `<desktop_root>/local_session_state.json`.
///
/// Only logical startup/restoration fields ([`LogicalSessionState`]) live under `workspaces`;
/// desktop window metadata is kept strictly separate so future sync features can read/write
/// only the logical fields.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LocalSessionStateStore {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    /// Per-workspace logical session state keyed by [`workspace_session_key`].
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub workspaces: BTreeMap<String, LogicalSessionState>,
}

impl Default for LocalSessionStateStore {
    fn default() -> Self {
        Self {
            schema_version: LOCAL_SESSION_STATE_SCHEMA_VERSION,
            workspaces: BTreeMap::new(),
        }
    }
}

impl LocalSessionStateStore {
    /// Looks up the saved logical session state for `workspace_key`.
    #[must_use]
    pub fn get(&self, workspace_key: &str) -> Option<&LogicalSessionState> {
        let key = sanitize_workspace_key(workspace_key)?;
        self.workspaces.get(&key)
    }

    /// Inserts or updates `state` for `workspace_key`, removing the entry when `state` is empty
    /// and enforcing [`MAX_LOCAL_SESSION_WORKSPACES`].
    pub fn set(&mut self, workspace_key: &str, state: LogicalSessionState) -> bool {
        let Some(key) = sanitize_workspace_key(workspace_key) else {
            return false;
        };
        let clean = state.sanitized();
        if clean.is_empty() {
            return self.workspaces.remove(&key).is_some();
        }
        if self.workspaces.get(&key) == Some(&clean) {
            return false;
        }
        self.workspaces.insert(key, clean);
        self.evict_excess();
        true
    }

    /// Removes any saved logical session state for `workspace_key`.
    pub fn remove(&mut self, workspace_key: &str) -> bool {
        let Some(key) = sanitize_workspace_key(workspace_key) else {
            return false;
        };
        self.workspaces.remove(&key).is_some()
    }

    /// Transfers saved logical session state from `from_key` to `to_key` (for example when
    /// converting a local profile into a synced account).
    pub fn transfer(&mut self, from_key: &str, to_key: &str) -> bool {
        let (Some(src), Some(dst)) = (
            sanitize_workspace_key(from_key),
            sanitize_workspace_key(to_key),
        ) else {
            return false;
        };
        if src == dst {
            return false;
        }
        let Some(existing) = self.workspaces.remove(&src) else {
            return false;
        };
        let clean = existing.sanitized();
        if clean.is_empty() {
            return true;
        }
        self.workspaces.insert(dst, clean);
        self.evict_excess();
        true
    }

    /// Returns a sanitized copy with invalid keys, empty entries, and hostile values cleaned.
    #[must_use]
    pub fn sanitized(&self) -> Self {
        let mut out = Self {
            schema_version: self.schema_version.max(1),
            workspaces: BTreeMap::new(),
        };
        for (raw_key, state) in &self.workspaces {
            let Some(key) = sanitize_workspace_key(raw_key) else {
                continue;
            };
            let clean = state.sanitized();
            if clean.is_empty() {
                continue;
            }
            out.workspaces.insert(key, clean);
        }
        out.evict_excess();
        out
    }

    fn evict_excess(&mut self) {
        while self.workspaces.len() > MAX_LOCAL_SESSION_WORKSPACES {
            let oldest_key = self
                .workspaces
                .iter()
                .min_by_key(|(k, v)| (v.updated_at_ms, k.as_str()))
                .map(|(k, _)| k.clone());
            let Some(key) = oldest_key else {
                break;
            };
            self.workspaces.remove(&key);
        }
    }
}

/// Returns the device-local path `<desktop_root>/local_session_state.json`.
#[must_use]
pub fn local_session_state_path(desktop_root: &Path) -> PathBuf {
    desktop_root.join(LOCAL_SESSION_STATE_FILE)
}

/// Loads [`LocalSessionStateStore`] from `<desktop_root>/local_session_state.json`, preserving
/// original disk bytes untouched on parse errors or newer schema versions.
#[must_use]
pub fn load_local_session_state_checked(
    desktop_root: &Path,
) -> StoreLoadOutcome<LocalSessionStateStore> {
    let path = local_session_state_path(desktop_root);
    match fs::metadata(&path) {
        Ok(meta) => {
            if meta.len() > MAX_LOCAL_SESSION_FILE_BYTES {
                return StoreLoadOutcome::Corrupt(format!(
                    "`{LOCAL_SESSION_STATE_FILE}` exceeds the {} byte limit",
                    MAX_LOCAL_SESSION_FILE_BYTES
                ));
            }
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return StoreLoadOutcome::Missing;
        }
        Err(err) => {
            return StoreLoadOutcome::Corrupt(format!(
                "failed to stat `{LOCAL_SESSION_STATE_FILE}`: {err}"
            ));
        }
    }
    let raw = match fs::read_to_string(&path) {
        Ok(raw) => raw,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return StoreLoadOutcome::Missing;
        }
        Err(err) => {
            return StoreLoadOutcome::Corrupt(format!(
                "failed to read `{LOCAL_SESSION_STATE_FILE}`: {err}"
            ));
        }
    };
    let parsed = match serde_json::from_str::<LocalSessionStateStore>(&raw) {
        Ok(parsed) => parsed,
        Err(err) => {
            log::warn!(
                "Preserving malformed local session state `{}`: {err}",
                path.display()
            );
            return StoreLoadOutcome::Corrupt(format!(
                "malformed `{LOCAL_SESSION_STATE_FILE}`: {err}"
            ));
        }
    };
    if parsed.schema_version > LOCAL_SESSION_STATE_SCHEMA_VERSION {
        return StoreLoadOutcome::NewerSchema {
            found: parsed.schema_version,
            supported: LOCAL_SESSION_STATE_SCHEMA_VERSION,
        };
    }
    StoreLoadOutcome::Loaded(parsed.sanitized())
}

/// Atomically persists [`LocalSessionStateStore`] to `<desktop_root>/local_session_state.json`.
pub fn save_local_session_state(
    desktop_root: &Path,
    store: &LocalSessionStateStore,
) -> Result<(), SyncError> {
    let mut clean = store.sanitized();
    clean.schema_version = LOCAL_SESSION_STATE_SCHEMA_VERSION;
    let bytes = serde_json::to_vec_pretty(&clean)
        .map_err(|e| SyncError::Io(format!("failed to serialize local session state: {e}")))?;
    write_bytes_atomic(&local_session_state_path(desktop_root), &bytes)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use std::time::{SystemTime, UNIX_EPOCH};

    use papercraft_doc::NotebookViewPosition;

    use super::*;

    struct TempDirGuard(PathBuf);
    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn temp_dir(label: &str) -> TempDirGuard {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!(
            "papercraft_local_session_{label}_{}_{nanos}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        TempDirGuard(dir)
    }

    #[test]
    fn local_session_store_atomic_roundtrip_and_workspace_isolation() {
        let root = temp_dir("roundtrip");
        assert_eq!(
            load_local_session_state_checked(&root.0),
            StoreLoadOutcome::Missing
        );

        let local_key = workspace_session_key(&OwnerId::LocalProfile("prof-1".to_string()), None);
        let cloud_key = workspace_session_key(
            &OwnerId::CloudUser("usr-9".to_string()),
            Some("https://Sync.Example.com/"),
        );
        assert_ne!(local_key, cloud_key);

        let mut store = LocalSessionStateStore::default();
        assert!(store.set(
            &local_key,
            LogicalSessionState::with_notebook(
                "nb-alpha".to_string(),
                NotebookViewPosition::new(3, Some(1.65), Some([128.0, -420.5])),
                1_000,
            ),
        ));
        assert!(store.set(
            &cloud_key,
            LogicalSessionState::with_notebook(
                "nb-cloud".to_string(),
                NotebookViewPosition::new(0, None, None),
                2_000,
            ),
        ));
        save_local_session_state(&root.0, &store).unwrap();

        let raw = fs::read_to_string(local_session_state_path(&root.0)).unwrap();
        assert!(!raw.contains("window_width"));
        assert!(!raw.contains("window_height"));
        assert!(!raw.contains("maximized"));

        let loaded = match load_local_session_state_checked(&root.0) {
            StoreLoadOutcome::Loaded(s) => s,
            other => panic!("expected Loaded, got {other:?}"),
        };
        assert_eq!(loaded, store);
        assert_eq!(
            loaded
                .get(&local_key)
                .and_then(|s| s.last_notebook_id.as_deref()),
            Some("nb-alpha")
        );
        assert_eq!(
            loaded
                .get(&local_key)
                .and_then(|s| s.last_view.as_ref())
                .map(|v| (v.page_index, v.zoom, v.pan)),
            Some((3, Some(1.65), Some([128.0, -420.5])))
        );
    }

    #[test]
    fn corrupt_and_newer_schema_files_are_detected_and_preserved() {
        let root = temp_dir("corrupt_newer");
        let path = local_session_state_path(&root.0);

        fs::write(&path, b"{broken json").unwrap();
        assert!(matches!(
            load_local_session_state_checked(&root.0),
            StoreLoadOutcome::Corrupt(_)
        ));
        assert_eq!(fs::read(&path).unwrap(), b"{broken json");

        let newer = format!(
            r#"{{"schema_version":{},"workspaces":{{}}}}"#,
            LOCAL_SESSION_STATE_SCHEMA_VERSION + 5
        );
        fs::write(&path, &newer).unwrap();
        assert_eq!(
            load_local_session_state_checked(&root.0),
            StoreLoadOutcome::NewerSchema {
                found: LOCAL_SESSION_STATE_SCHEMA_VERSION + 5,
                supported: LOCAL_SESSION_STATE_SCHEMA_VERSION,
            }
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), newer);
    }

    #[test]
    fn store_ignores_future_sibling_desktop_window_fields_and_bounds_workspaces() {
        let root = temp_dir("sibling_window_and_cap");
        let path = local_session_state_path(&root.0);
        // Simulate a future Step 2 file that stores desktop window metadata as a sibling section.
        let future_payload = r#"{
            "schema_version": 1,
            "workspaces": {
                "local:personal": {
                    "last_notebook_id": "nb-42",
                    "last_view": { "page_index": 7, "zoom": 1.25, "pan": [12.0, -88.0] },
                    "updated_at_ms": 5000
                }
            },
            "desktop_window": { "width": 1600, "height": 960, "maximized": true }
        }"#;
        fs::write(&path, future_payload).unwrap();

        let loaded = match load_local_session_state_checked(&root.0) {
            StoreLoadOutcome::Loaded(s) => s,
            other => panic!("expected Loaded, got {other:?}"),
        };
        let state = loaded.get("local:personal").expect("logical state loaded");
        assert_eq!(state.last_notebook_id.as_deref(), Some("nb-42"));
        assert_eq!(state.last_view.as_ref().unwrap().page_index, 7);

        // Enforces workspace capacity cap by evicting the oldest entries.
        let mut big = LocalSessionStateStore::default();
        for idx in 0..(MAX_LOCAL_SESSION_WORKSPACES + 10) {
            big.set(
                &format!("local:p{idx}"),
                LogicalSessionState::with_notebook(
                    format!("nb-{idx}"),
                    NotebookViewPosition::default(),
                    idx as i64 + 1,
                ),
            );
        }
        assert_eq!(big.workspaces.len(), MAX_LOCAL_SESSION_WORKSPACES);
        assert!(big.get("local:p0").is_none());
        assert!(
            big.get(&format!("local:p{}", MAX_LOCAL_SESSION_WORKSPACES + 9))
                .is_some()
        );
    }

    #[test]
    fn local_session_file_is_excluded_from_synced_workspace_files() {
        assert!(crate::repository::is_secret_or_lock_filename(
            LOCAL_SESSION_STATE_FILE
        ));
        assert!(!crate::repository::is_workspace_owned_file(
            crate::repository::RepositoryArea::Root,
            LOCAL_SESSION_STATE_FILE
        ));
    }
}

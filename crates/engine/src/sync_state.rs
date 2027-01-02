use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use papercraft_color::Color;
use papercraft_doc::{
    Document, LogicalSessionState, NotebookViewPosition, UserStudioConfig, sanitize_folder_path,
    sanitize_library_folders, sanitize_notebook_id, sanitize_notebook_title,
};
use papercraft_sync::{
    AccountDirectoryManager, ActiveAccountSession, ActiveWorkspaceTarget, DiskSpaceProbeFn,
    DocumentMergeBase, EntitySyncStatus, FIRST_NOTEBOOK_DATA_NOTICE_REVISION, FolderSyncMeta,
    FsNotebookRepository, GLOBAL_SYNC_FILE, GlobalSyncState, INFINITE_THEME_NOTICE_REVISION,
    LocalNotebookRepository, LocalNotebookSnapshot, LocalProfile, LocalSessionStateStore,
    MergeDecision, MergeKind, OwnerId, PageElementFingerprints, RememberedServerAccount,
    RemoteNotebookUpdate, SYNC_MANIFEST_FILE, StorageError, StorageLocation, StoreLoadOutcome,
    SyncBatch, SyncConnectionState, SyncCycleOutcome, SyncManifest, SyncStatusSummary,
    SyncedAppearancePrefs, SyncedToolbarPrefs, WELCOME_BANNER_NOTICE_REVISION,
    WorkspaceLockOutcome, account_library_dir_for_server, can_safely_delete_account_dir,
    can_safely_delete_managed_dir, compute_document_page_elements, default_device_name,
    effective_notice_revision, is_duplicate_remembered_account, load_global_state_checked,
    load_local_session_state_checked, load_manifest_checked_from_repo, local_session_state_path,
    merge_documents_three_way, outcome_from_full_pull, profile_library_dir, rename_with_retry,
    resolve_account_library_dir, sanitize_account_dir_segment, sanitize_cached_sessions,
    sanitize_client_id, sanitize_profile_nickname, sanitize_release_version,
    sanitize_remembered_accounts, save_global_state, save_local_session_state, save_manifest,
    save_manifest_to_repo, server_urls_equivalent, strip_conflict_copy_suffix,
    try_acquire_workspace_lock, try_acquire_workspace_lock_with_wait, unlock_workspace_lock_file,
    workspace_session_key,
};
use papercraft_sync_protocol::{
    DEFAULT_SERVER_URL, LocalDiscoveryReport, LocalFolderChange, LocalPrefsPush,
    LocalSessionStatePush, RemoteFolderRecord, RemoteSessionStateRecord, SyncPullResponse,
    canonical_document_body_hash, canonical_document_hash, canonical_document_page_hashes,
    canonical_logical_session_hash, canonical_prefs_hash, normalize_server_url, now_unix_ms,
    sanitize_device_name, sanitize_server_id,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::e2ee::keystore_id_for_session;
use crate::library::{
    LIBRARY_MARKER_FILE, LibraryInitMode, LibraryState, LocalStorageStatus, STUDIO_PREFS_FILE,
    TrashedNotebook, count_ncraft_files_in_dir, seed_starter_library_prefs, starter_documents,
    sweep_stale_temp_files,
};
use crate::storage_migration::RepositoryFactory;
use crate::web_storage::{
    WebPersistTracker, WebStorageDelta, WebStorageLoadedState, build_tracker_from_loaded_state,
    cloud_workspace_key, local_workspace_key, trashed_to_cached_entry,
    workspace_bundle_to_loaded_meta,
};
use crate::{MAX_NOTEBOOKS, Session};

const WEB_CACHE_VERSION: u32 = 4;
const LEGACY_WEB_CACHE_VERSION_1: u32 = 1;
const LEGACY_WEB_CACHE_VERSION_2: u32 = 2;
const LEGACY_WEB_CACHE_VERSION_3: u32 = 3;
const TRASH_SUBDIR: &str = "trash";
const WORKSPACE_BUSY_LOCK_REASON: &str = "Another PaperCraft window is currently using this library folder. Opened in read-only mode to protect existing data.";

/// Outcome of resolving device-local logical session state on app launch or account unlock.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum StartupRestoreOutcome {
    /// No saved open notebook exists for the active workspace; open the default Home view.
    #[default]
    None,
    /// Saved notebook exists and has been selected with its restored page; open in Editor with `view`.
    ReopenNotebook {
        notebook_index: usize,
        notebook_id: String,
        view: NotebookViewPosition,
    },
    /// Saved notebook ID was no longer present in the library (deleted, moved, or unreadable);
    /// fall back gracefully to the default Home view without crashing.
    MissingNotebookFallback { missing_notebook_id: String },
}

/// Tracks desktop workspace lock ownership released just before handing off to a relaunched process.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorkspaceLockHandoff {
    had_lock: bool,
}

/// Result of updating the configured server URL (and rebinding any active cloud session).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RebindServerUrlOutcome {
    pub server_url: String,
    pub previous_server_url: Option<String>,
    pub rebound_active_account: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct CachedTrashEntry {
    #[serde(default)]
    pub(crate) trash_id: String,
    pub(crate) doc: Document,
    pub(crate) deleted_at_ms: i64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct CachedLibraryBundle {
    pub(crate) notebooks: Vec<Document>,
    #[serde(default)]
    pub(crate) active_notebook: usize,
    #[serde(default)]
    pub(crate) trash: Vec<CachedTrashEntry>,
    #[serde(default)]
    pub(crate) prefs: UserStudioConfig,
    #[serde(default)]
    pub(crate) manifest: SyncManifest,
    #[serde(default)]
    pub(crate) slot_ids: Vec<String>,
    #[serde(default)]
    pub(crate) slot_dirty_hash: Vec<bool>,
    #[serde(default)]
    pub(crate) slot_placeholder_blank: Vec<bool>,
    #[serde(default)]
    pub(crate) prefs_dirty_pending: bool,
    #[serde(default)]
    pub(crate) last_dirty_at_ms: Option<i64>,
}

/// Persisted browser `localStorage` payload storing offline local profiles, cached cloud
/// account workspaces, pending sync manifests, and server shortcuts.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct WebWorkspaceCache {
    pub(crate) version: u32,
    pub(crate) global: GlobalSyncState,
    #[serde(default)]
    pub(crate) guest: Option<CachedLibraryBundle>,
    #[serde(default)]
    pub(crate) local_profiles: HashMap<String, CachedLibraryBundle>,
    #[serde(default)]
    pub(crate) cloud_accounts: HashMap<String, CachedLibraryBundle>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ReleaseNoticeKind {
    WelcomeBanner,
    FirstNotebookDataNotice,
    InfiniteThemeNotice,
}

impl ReleaseNoticeKind {
    const fn active_revision(self) -> u32 {
        match self {
            Self::WelcomeBanner => WELCOME_BANNER_NOTICE_REVISION,
            Self::FirstNotebookDataNotice => FIRST_NOTEBOOK_DATA_NOTICE_REVISION,
            Self::InfiniteThemeNotice => INFINITE_THEME_NOTICE_REVISION,
        }
    }
}

#[derive(Clone)]
pub(crate) struct SessionSyncState {
    pub(crate) desktop_root: Option<PathBuf>,
    pub(crate) desktop_lock: Option<Arc<fs::File>>,
    pub(crate) lock_released_for_handoff: bool,
    pub(crate) root_storage_locked: bool,
    pub(crate) root_lock_reason: Option<String>,
    pub(crate) local_session_store: LocalSessionStateStore,
    pub(crate) local_session_file_locked: bool,
    pub(crate) local_session_dirty: bool,
    pub(crate) pending_startup_restore: StartupRestoreOutcome,
    pub(crate) pending_remote_session_restore: Option<StartupRestoreOutcome>,
    pub(crate) disk_space_probe: Option<DiskSpaceProbeFn>,
    pub(crate) repository_factory: Option<RepositoryFactory>,
    pub(crate) key_store: Option<Arc<dyn papercraft_sync::SecureKeyStore>>,
    pub(crate) active_key_ctx: Option<papercraft_sync::AccountKeyContext>,
    pub(crate) cloud_e2ee_locked: bool,
    pub(crate) cloud_e2ee_key_bundle: Option<papercraft_sync_protocol::E2eeKeyBundle>,
    pub(crate) track_manifest: bool,
    pub(crate) web_cache_enabled: bool,
    pub(crate) web_local_bundles: HashMap<String, CachedLibraryBundle>,
    pub(crate) web_cloud_bundles: HashMap<String, CachedLibraryBundle>,
    pub(crate) web_tracker: WebPersistTracker,
    pub(crate) pending_web_delta: WebStorageDelta,
    pub(crate) global: GlobalSyncState,
    /// Active authenticated server session (persisted inside `global.cached_server_sessions` for Offline-First access).
    pub(crate) active_server_session: Option<ActiveAccountSession>,
    pub(crate) manifest: SyncManifest,
    pub(crate) slot_ids: Vec<String>,
    pub(crate) slot_dirty_hash: Vec<bool>,
    pub(crate) slot_edit_gen: Vec<u64>,
    pub(crate) in_flight_slot_gens: HashMap<String, u64>,
    pub(crate) slot_placeholder_blank: Vec<bool>,
    pub(crate) prefs_dirty_pending: bool,
    pub(crate) in_flight_pushed_prefs:
        Option<(String, SyncedAppearancePrefs, SyncedToolbarPrefs, f32)>,
    pub(crate) in_flight_pushed_session_state_hash: Option<String>,
    pub(crate) connection: SyncConnectionState,
    pub(crate) last_error: Option<String>,
    pub(crate) last_conflict_notice: Option<String>,
    pub(crate) first_dirty_at_ms: Option<i64>,
    pub(crate) last_dirty_at_ms: Option<i64>,
    pub(crate) sync_in_flight: bool,
    pub(crate) network_probed_offline: bool,
    pub(crate) session_expired: bool,
}

impl std::fmt::Debug for SessionSyncState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SessionSyncState")
            .field("desktop_root", &self.desktop_root)
            .field("root_storage_locked", &self.root_storage_locked)
            .field("track_manifest", &self.track_manifest)
            .field("web_cache_enabled", &self.web_cache_enabled)
            .field("connection", &self.connection)
            .field("sync_in_flight", &self.sync_in_flight)
            .finish_non_exhaustive()
    }
}

impl Default for SessionSyncState {
    fn default() -> Self {
        Self {
            desktop_root: None,
            desktop_lock: None,
            lock_released_for_handoff: false,
            root_storage_locked: false,
            root_lock_reason: None,
            local_session_store: LocalSessionStateStore::default(),
            local_session_file_locked: false,
            local_session_dirty: false,
            pending_startup_restore: StartupRestoreOutcome::None,
            pending_remote_session_restore: None,
            disk_space_probe: None,
            repository_factory: None,
            key_store: None,
            active_key_ctx: None,
            cloud_e2ee_locked: false,
            cloud_e2ee_key_bundle: None,
            track_manifest: false,
            web_cache_enabled: false,
            web_local_bundles: HashMap::new(),
            web_cloud_bundles: HashMap::new(),
            web_tracker: WebPersistTracker::default(),
            pending_web_delta: WebStorageDelta::default(),
            global: GlobalSyncState::with_defaults(default_device_name()),
            active_server_session: None,
            manifest: SyncManifest::default(),
            slot_ids: vec![String::new()],
            slot_dirty_hash: vec![false],
            slot_edit_gen: vec![0],
            in_flight_slot_gens: HashMap::new(),
            slot_placeholder_blank: vec![false],
            prefs_dirty_pending: false,
            in_flight_pushed_prefs: None,
            in_flight_pushed_session_state_hash: None,
            connection: SyncConnectionState::SignedOut,
            last_error: None,
            last_conflict_notice: None,
            first_dirty_at_ms: None,
            last_dirty_at_ms: None,
            sync_in_flight: false,
            network_probed_offline: false,
            session_expired: false,
        }
    }
}

impl Session {
    /// Returns `true` when local persistence (desktop directory or browser local storage) is enabled.
    pub fn is_sync_persistence_enabled(&self) -> bool {
        self.sync.desktop_root.is_some() || self.sync.web_cache_enabled
    }

    /// Opens (or initializes) a browser workspace from hydrated IndexedDB state, restoring
    /// either the last active Offline-First server account cache or the active local profile.
    pub fn open_web_storage(loaded: Option<WebStorageLoadedState>) -> Self {
        let Some(mut state) = loaded else {
            return Self::open_web_cache(None);
        };
        sanitize_global_state(&mut state.global);
        let mut tracker = build_tracker_from_loaded_state(&state);
        let mut local_profiles = HashMap::new();
        let mut cloud_accounts = HashMap::new();
        for ws in &state.workspaces {
            let bundle = workspace_bundle_to_loaded_meta(ws);
            if let Some(pid) = ws.workspace_key.strip_prefix("local:") {
                local_profiles.insert(pid.to_string(), bundle);
            } else if let Some(acct_key) = ws.workspace_key.strip_prefix("cloud:") {
                let norm_key = normalize_cloud_account_bundle_key(acct_key);
                if norm_key == acct_key || !cloud_accounts.contains_key(&norm_key) {
                    cloud_accounts.insert(norm_key, bundle);
                }
            }
        }
        let mut session = Self::open_web_cache_struct(WebWorkspaceCache {
            version: WEB_CACHE_VERSION,
            global: state.global,
            guest: None,
            local_profiles,
            cloud_accounts,
        });
        if let Some(ws_key) = session.active_web_workspace_key()
            && let Some(tracked_ws) = tracker.workspaces.get_mut(&ws_key)
        {
            for (idx, doc) in session.notebooks.iter().enumerate() {
                let nb_id = sanitize_notebook_id(&doc.id);
                let is_dirty = session
                    .library
                    .slot_dirty
                    .get(idx)
                    .copied()
                    .unwrap_or(false);
                if !is_dirty
                    && tracked_ws.notebooks.contains_key(&nb_id)
                    && let Some(&edit_gen) = session.sync.slot_edit_gen.get(idx)
                {
                    tracked_ws.notebooks.insert(nb_id.clone(), edit_gen);
                    tracked_ws.committed_notebooks.insert(nb_id, edit_gen);
                }
            }
        }
        session.sync.web_tracker = tracker;
        if session.deduplicate_server_accounts() {
            session.capture_active_web_delta_into_pending(true);
        }
        session
    }

    /// Opens (or initializes) a browser workspace, restoring either the last active
    /// Offline-First server account cache or the active local profile.
    pub fn open_web_cache(raw_json: Option<&str>) -> Self {
        if let Some(cache) = raw_json
            .and_then(|raw| serde_json::from_str::<WebWorkspaceCache>(raw).ok())
            .filter(|c| {
                matches!(
                    c.version,
                    LEGACY_WEB_CACHE_VERSION_1
                        | LEGACY_WEB_CACHE_VERSION_2
                        | LEGACY_WEB_CACHE_VERSION_3
                        | WEB_CACHE_VERSION
                )
            })
        {
            let mut session = Self::open_web_cache_struct(cache);
            let _ = session.deduplicate_server_accounts();
            return session;
        }

        let mut session = Self::default();
        session.replace_notebooks_for_library(starter_documents(), None);
        seed_starter_library_prefs(&mut session.prefs);
        session.sync.global = GlobalSyncState::with_defaults("Web Browser".to_string());
        session.sync.global.needs_initial_nickname = true;
        let pid = ensure_default_profile_in_global(&mut session.sync.global);
        session.sync.active_server_session = None;
        session.sync.web_cache_enabled = true;
        session.sync.track_manifest = true;
        session.sync.connection = SyncConnectionState::SignedOut;
        session.sync.manifest.owner_id = Some(OwnerId::LocalProfile(pid));
        session.sync_reconcile_slots();
        session
    }

    fn open_web_cache_struct(mut cache: WebWorkspaceCache) -> Self {
        sanitize_global_state(&mut cache.global);
        migrate_web_cache_if_needed(&mut cache);
        if !cache.cloud_accounts.is_empty() {
            let mut normalized_cloud = HashMap::with_capacity(cache.cloud_accounts.len());
            for (raw_key, bundle) in std::mem::take(&mut cache.cloud_accounts) {
                let norm_key = normalize_cloud_account_bundle_key(&raw_key);
                if norm_key == raw_key || !normalized_cloud.contains_key(&norm_key) {
                    normalized_cloud.insert(norm_key, bundle);
                }
            }
            cache.cloud_accounts = normalized_cloud;
        }

        if let ActiveWorkspaceTarget::Cloud {
            ref server_url,
            ref user_id,
        } = cache.global.active_workspace
            && let Some(cached_acct) = cache
                .global
                .cached_server_session(server_url, user_id)
                .cloned()
        {
            let key = cloud_account_cache_key(&cached_acct.server_url, &cached_acct.user.user_id);
            let bundle = cache.cloud_accounts.get(&key).cloned().unwrap_or_default();
            let mut session = restore_web_bundle(&bundle);
            session.sync.global = cache.global;
            session.sync.web_cache_enabled = true;
            session.sync.track_manifest = true;
            session.sync.web_local_bundles = cache.local_profiles;
            session.sync.web_cloud_bundles = cache.cloud_accounts;
            session.sync.manifest.owner_id =
                Some(OwnerId::CloudUser(cached_acct.user.user_id.clone()));
            session.sync.active_server_session = Some(cached_acct);
            session.sync.connection = SyncConnectionState::Offline;
            session.backfill_legacy_synced_prefs_if_needed();
            session.sync_reconcile_slots();
            session.restore_active_notebook_from_manifest(false);
            return session;
        }

        let has_saved =
            !cache.global.needs_initial_nickname && !cache.global.local_profiles.is_empty();
        let profile_id = ensure_default_profile_in_global(&mut cache.global);
        if has_saved || cache.local_profiles.contains_key(&profile_id) {
            let bundle = cache
                .local_profiles
                .get(&profile_id)
                .cloned()
                .unwrap_or_else(starter_web_bundle);
            let mut session = restore_web_bundle(&bundle);
            session.sync.global = cache.global;
            session.sync.active_server_session = None;
            session.sync.web_cache_enabled = true;
            session.sync.track_manifest = true;
            session.sync.web_local_bundles = cache.local_profiles;
            session.sync.web_cloud_bundles = cache.cloud_accounts;
            session.sync.connection = SyncConnectionState::SignedOut;
            session.sync.manifest.owner_id = Some(OwnerId::LocalProfile(profile_id));
            session.sync_reconcile_slots();
            session.restore_active_notebook_from_manifest(false);
            return session;
        }

        let mut session = Self::default();
        session.replace_notebooks_for_library(starter_documents(), None);
        seed_starter_library_prefs(&mut session.prefs);
        cache.global.needs_initial_nickname = true;
        session.sync.global = cache.global;
        session.sync.active_server_session = None;
        session.sync.web_cache_enabled = true;
        session.sync.track_manifest = true;
        session.sync.web_local_bundles = cache.local_profiles;
        session.sync.web_cloud_bundles = cache.cloud_accounts;
        session.sync.connection = SyncConnectionState::SignedOut;
        let pid = ensure_default_profile_in_global(&mut session.sync.global);
        session.sync.manifest.owner_id = Some(OwnerId::LocalProfile(pid));
        session.sync_reconcile_slots();
        session
    }

    /// Snapshots local profiles, cached Offline-First server workspaces, and server shortcuts.
    pub fn export_web_cache_json(&mut self) -> Result<String, String> {
        self.sync_flush_dirty_flags_to_manifest();
        self.sync_reconcile_folders();
        self.save_current_web_bundle();
        let cache = WebWorkspaceCache {
            version: WEB_CACHE_VERSION,
            global: self.sync.global.clone(),
            guest: None,
            local_profiles: self.sync.web_local_bundles.clone(),
            cloud_accounts: self.sync.web_cloud_bundles.clone(),
        };
        serde_json::to_string(&cache)
            .map_err(|err| format!("failed to serialize web workspace cache: {err}"))
    }

    pub(crate) fn save_current_web_bundle(&mut self) {
        if !self.sync.web_cache_enabled {
            return;
        }
        if let Some(ref acct) = self.sync.active_server_session {
            let current = self.capture_web_bundle();
            let key = cloud_account_cache_key(&acct.server_url, &acct.user.user_id);
            self.sync.web_cloud_bundles.insert(key, current);
            return;
        }
        let Some(OwnerId::LocalProfile(pid)) = self.sync.manifest.owner_id.clone() else {
            return;
        };
        if pid.is_empty()
            || !self
                .sync
                .global
                .local_profiles
                .iter()
                .any(|p| p.local_profile_id == pid)
        {
            return;
        }
        let current = self.capture_web_bundle();
        self.sync.web_local_bundles.insert(pid, current);
    }

    fn capture_web_bundle(&self) -> CachedLibraryBundle {
        let notebooks = self
            .notebooks
            .iter()
            .map(|doc| {
                let mut d = (**doc).clone();
                d.sync_active_to_pages();
                d
            })
            .collect();
        let trash = self
            .trashed_notebooks
            .iter()
            .map(trashed_to_cached_entry)
            .collect();
        CachedLibraryBundle {
            notebooks,
            active_notebook: self.active_notebook,
            trash,
            prefs: self.prefs.clone(),
            manifest: self.sync.manifest.clone(),
            slot_ids: self.sync.slot_ids.clone(),
            slot_dirty_hash: self.sync.slot_dirty_hash.clone(),
            slot_placeholder_blank: self.sync.slot_placeholder_blank.clone(),
            prefs_dirty_pending: self.sync.prefs_dirty_pending,
            last_dirty_at_ms: self.sync.last_dirty_at_ms,
        }
    }

    /// Opens a local library root, restoring either an Offline-First cached server account
    /// (if previously active) or the active local profile.
    pub fn open_local_library(root_dir: PathBuf) -> Self {
        Self::open_desktop_library(root_dir)
    }

    pub(crate) fn open_desktop_workspace_repo(
        repo: Arc<dyn LocalNotebookRepository>,
        root_locked: bool,
        root_reason: Option<String>,
    ) -> (Self, bool, StoreLoadOutcome<SyncManifest>) {
        // Ask remote/virtual document providers (e.g. Android SAF cloud trees) to refresh
        // cached directory metadata before reading manifest, preferences, and notebooks on launch.
        repo.refresh_before_open();
        let manifest_outcome = load_manifest_checked_from_repo(repo.as_ref());
        let preferred_manifest = match &manifest_outcome {
            StoreLoadOutcome::Loaded(m) => Some(m),
            _ => None,
        };
        let (locked, reason, last_trash_wall_ms) = match &manifest_outcome {
            StoreLoadOutcome::Loaded(m) => (root_locked, root_reason, m.last_trash_wall_ms),
            StoreLoadOutcome::Missing => (root_locked, root_reason, 0),
            StoreLoadOutcome::Encrypted { .. } => (
                true,
                root_reason.or_else(|| {
                    Some("Unlock this synced account with your password or Recovery Key.".to_string())
                }),
                0,
            ),
            StoreLoadOutcome::Corrupt(err) => (
                true,
                root_reason.or_else(|| {
                    Some(format!(
                        "Could not read `{SYNC_MANIFEST_FILE}` ({err}); original file preserved untouched."
                    ))
                }),
                0,
            ),
            StoreLoadOutcome::NewerSchema { found, supported } => (
                true,
                root_reason.or_else(|| {
                    Some(format!(
                        "`{SYNC_MANIFEST_FILE}` uses newer schema v{found} (this build supports v{supported})."
                    ))
                }),
                0,
            ),
        };
        let fs_dir = repo.fs_path().map(Path::to_path_buf);
        let (session, is_placeholder) = Self::open_library_repo_with_lock(
            repo,
            LibraryInitMode::EmptyClean,
            locked,
            reason,
            last_trash_wall_ms,
            preferred_manifest,
        );
        if !session.is_local_storage_locked()
            && !locked
            && let Some(ref dir) = fs_dir
        {
            sweep_stale_temp_files(dir);
            sweep_stale_temp_files(&dir.join(TRASH_SUBDIR));
        }
        (session, is_placeholder, manifest_outcome)
    }

    pub(crate) fn resolve_owner_repository_with_adapters(
        desktop_root: &Path,
        global: &GlobalSyncState,
        owner: &OwnerId,
        server_url: Option<&str>,
        disk_space_probe: &Option<DiskSpaceProbeFn>,
        repository_factory: &Option<RepositoryFactory>,
    ) -> Result<Arc<dyn LocalNotebookRepository>, StorageError> {
        let configured = AccountDirectoryManager::configured_location(global, owner, server_url);
        match configured {
            StorageLocation::Default => {
                let dir = AccountDirectoryManager::default_fs_dir(desktop_root, owner, server_url);
                Ok(Arc::new(
                    FsNotebookRepository::new(dir, StorageLocation::Default)
                        .with_disk_space_probe(disk_space_probe.clone()),
                ))
            }
            StorageLocation::CustomPath { ref path } => Ok(Arc::new(
                FsNotebookRepository::new(path.clone(), configured)
                    .with_disk_space_probe(disk_space_probe.clone()),
            )),
            StorageLocation::CustomUri { .. } | StorageLocation::SecurityScopedBookmark { .. } => {
                let Some(factory) = repository_factory else {
                    return Err(StorageError::InvalidLocation(
                        "Configured folder requires a platform folder adapter.".to_string(),
                    ));
                };
                factory(&configured)
            }
        }
    }

    fn resolve_owner_repo_for_read(
        &self,
        owner: &OwnerId,
        server_url: Option<&str>,
        skip_missing_default_dir: bool,
    ) -> Option<Arc<dyn LocalNotebookRepository>> {
        let root = self.sync.desktop_root.as_deref()?;
        let configured =
            AccountDirectoryManager::configured_location(&self.sync.global, owner, server_url);
        if skip_missing_default_dir && configured.is_default() {
            let dir = AccountDirectoryManager::default_fs_dir(root, owner, server_url);
            if !dir.exists() {
                return None;
            }
        }
        Self::resolve_owner_repository_with_adapters(
            root,
            &self.sync.global,
            owner,
            server_url,
            &self.sync.disk_space_probe,
            &self.sync.repository_factory,
        )
        .ok()
    }

    #[allow(clippy::too_many_arguments)]
    fn open_desktop_workspace_for_owner(
        desktop_root: &Path,
        global: &GlobalSyncState,
        owner: &OwnerId,
        server_url: Option<&str>,
        disk_space_probe: &Option<DiskSpaceProbeFn>,
        repository_factory: &Option<RepositoryFactory>,
        root_locked: bool,
        root_reason: Option<String>,
    ) -> (Self, bool, StoreLoadOutcome<SyncManifest>) {
        match Self::resolve_owner_repository_with_adapters(
            desktop_root,
            global,
            owner,
            server_url,
            disk_space_probe,
            repository_factory,
        ) {
            Ok(repo) => Self::open_desktop_workspace_repo(repo, root_locked, root_reason),
            Err(err) => {
                let reason = root_reason.unwrap_or_else(|| {
                    format!(
                        "Configured storage folder is unavailable ({err}). Reconnect the folder or restore the default location in System settings."
                    )
                });
                let status = LocalStorageStatus {
                    active: true,
                    storage_locked: true,
                    lock_reason: Some(reason),
                    ..Default::default()
                };
                let mut session = Self::default();
                session.notebooks.clear();
                let mut blank = Document::default();
                blank.sync_active_to_pages();
                session.doc = Arc::new(blank);
                session.library = LibraryState {
                    dir: None,
                    repo: None,
                    slot_files: Vec::new(),
                    slot_dirty: Vec::new(),
                    slot_view_dirty: Vec::new(),
                    next_seq: 0,
                    io_coordinator: Arc::new(crate::PathIoCoordinator::default()),
                    storage_status: status,
                    trash_last_wall_ms: 0,
                    known_file_stamps: HashMap::new(),
                    known_prefs_stamp: None,
                    write_frozen: false,
                };
                (session, false, StoreLoadOutcome::Missing)
            }
        }
    }

    /// Opens the desktop library root, restoring either an Offline-First cached server account
    /// (if previously active) or the active local profile.
    pub fn open_desktop_library(root_dir: PathBuf) -> Self {
        Self::open_desktop_library_with_lock_wait(root_dir, Duration::ZERO)
    }

    /// Opens the desktop library root, polling up to `lock_wait` when another exiting process
    /// still holds the workspace lock (such as during an in-app update restart).
    pub fn open_desktop_library_with_lock_wait(root_dir: PathBuf, lock_wait: Duration) -> Self {
        Self::open_desktop_library_with_adapters(root_dir, lock_wait, None, None)
    }

    /// Opens the desktop/mobile library root with optional platform disk-space and custom
    /// repository adapters (used by Desktop, Android SAF, and iOS bookmark hosts).
    pub fn open_desktop_library_with_adapters(
        root_dir: PathBuf,
        lock_wait: Duration,
        disk_space_probe: Option<DiskSpaceProbeFn>,
        repository_factory: Option<RepositoryFactory>,
    ) -> Self {
        let (desktop_lock, mut root_locked, mut root_reason) =
            match try_acquire_workspace_lock_with_wait(&root_dir, lock_wait) {
                WorkspaceLockOutcome::Acquired(file) => (Some(Arc::new(file)), false, None),
                WorkspaceLockOutcome::Busy => {
                    (None, true, Some(WORKSPACE_BUSY_LOCK_REASON.to_string()))
                }
                WorkspaceLockOutcome::Unavailable(err) => (
                    None,
                    true,
                    Some(format!(
                        "Library folder `{}` is not writable ({err}).",
                        root_dir.display()
                    )),
                ),
            };

        let global_path = root_dir.join(GLOBAL_SYNC_FILE);
        let global_outcome = load_global_state_checked(&root_dir);
        let global_corrupt_or_newer = matches!(
            global_outcome,
            StoreLoadOutcome::Corrupt(_) | StoreLoadOutcome::NewerSchema { .. }
        );
        let first_access = !global_corrupt_or_newer
            && !global_path.exists()
            && !has_legacy_root_library(&root_dir);
        let legacy_file_cleanup = matches!(global_outcome, StoreLoadOutcome::Loaded(_))
            && global_path.is_file()
            && fs::read_to_string(&global_path)
                .ok()
                .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
                .is_some_and(|v| v.get("session").is_some_and(|s| !s.is_null()));

        let mut global = match global_outcome {
            StoreLoadOutcome::Loaded(parsed) => parsed,
            StoreLoadOutcome::Missing => GlobalSyncState::with_defaults(default_device_name()),
            StoreLoadOutcome::Encrypted { .. } => {
                root_locked = true;
                root_reason.get_or_insert_with(|| {
                    format!(
                        "`{GLOBAL_SYNC_FILE}` is unexpectedly encrypted; original file preserved untouched."
                    )
                });
                GlobalSyncState::with_defaults(default_device_name())
            }
            StoreLoadOutcome::Corrupt(err) => {
                root_locked = true;
                root_reason.get_or_insert_with(|| {
                    format!(
                        "Could not read `{GLOBAL_SYNC_FILE}` ({err}); original file preserved untouched."
                    )
                });
                GlobalSyncState::with_defaults(default_device_name())
            }
            StoreLoadOutcome::NewerSchema { found, supported } => {
                root_locked = true;
                root_reason.get_or_insert_with(|| {
                    format!(
                        "`{GLOBAL_SYNC_FILE}` uses newer schema v{found} (this build supports v{supported})."
                    )
                });
                GlobalSyncState::with_defaults(default_device_name())
            }
        };

        let mut save_global = first_access || legacy_file_cleanup;
        if first_access {
            global.needs_initial_nickname = true;
        }
        if global.client_id.is_empty() {
            global.client_id = Uuid::new_v4().to_string();
            save_global = true;
        }
        if ensure_desktop_default_profile(&root_dir, &mut global, !root_locked) {
            save_global = true;
        }
        let mut initial_global_write_err = None;
        if save_global
            && !root_locked
            && let Err(err) = save_global_state(&root_dir, &global)
        {
            log::warn!("Failed saving global sync state: {err}");
            initial_global_write_err = Some(err.to_string());
        }
        if !root_locked && desktop_lock.is_some() {
            sweep_stale_temp_files(&root_dir);
        }

        let (local_session_store, local_session_file_locked) =
            match load_local_session_state_checked(&root_dir) {
                StoreLoadOutcome::Loaded(store) => (store, false),
                StoreLoadOutcome::Missing => (LocalSessionStateStore::default(), false),
                StoreLoadOutcome::Corrupt(err) => {
                    log::warn!(
                        "Ignoring corrupt local session state (preserving file untouched): {err}"
                    );
                    (LocalSessionStateStore::default(), true)
                }
                StoreLoadOutcome::NewerSchema { found, supported } => {
                    log::warn!(
                        "Preserving newer local session state schema v{found} (supported v{supported})."
                    );
                    (LocalSessionStateStore::default(), true)
                }
                StoreLoadOutcome::Encrypted { .. } => {
                    log::warn!("Preserving unexpectedly encrypted local session state untouched.");
                    (LocalSessionStateStore::default(), true)
                }
            };

        if let ActiveWorkspaceTarget::Cloud {
            ref server_url,
            ref user_id,
        } = global.active_workspace
            && let Some(cached_acct) = global.cached_server_session(server_url, user_id).cloned()
        {
            let uid = cached_acct.user.user_id.clone();
            let owner = OwnerId::CloudUser(uid);
            let raw_repo_res = Self::resolve_owner_repository_with_adapters(
                &root_dir,
                &global,
                &owner,
                Some(&cached_acct.server_url),
                &disk_space_probe,
                &repository_factory,
            );
            let needs_unlock = cached_acct.user.e2ee_state
                == papercraft_sync_protocol::E2eeAccountState::Active
                || raw_repo_res
                    .as_ref()
                    .is_ok_and(|r| crate::e2ee::repo_has_encrypted_data(r.as_ref()));
            if needs_unlock {
                let mut session = Self::default();
                session.notebooks.clear();
                let mut blank = Document::default();
                blank.sync_active_to_pages();
                session.doc = Arc::new(blank);
                session.library.write_frozen = true;
                session.sync.desktop_root = Some(root_dir);
                session.sync.desktop_lock = desktop_lock;
                session.sync.root_storage_locked = root_locked;
                session.sync.root_lock_reason = root_reason;
                session.sync.local_session_store = local_session_store;
                session.sync.local_session_file_locked = local_session_file_locked;
                session.sync.disk_space_probe = disk_space_probe;
                session.sync.repository_factory = repository_factory;
                session.sync.track_manifest = true;
                session.sync.global = global;
                session.sync.active_server_session = Some(cached_acct);
                session.sync.connection = SyncConnectionState::Offline;
                session.sync.cloud_e2ee_locked = true;
                if let Some(err) = initial_global_write_err {
                    session.record_local_write_error(err);
                }
                if session.deduplicate_server_accounts() {
                    session.sync_persist_global_state();
                }
                return session;
            }
            let (mut session, is_placeholder, manifest_outcome) =
                Self::open_desktop_workspace_for_owner(
                    &root_dir,
                    &global,
                    &owner,
                    Some(&cached_acct.server_url),
                    &disk_space_probe,
                    &repository_factory,
                    root_locked,
                    root_reason.clone(),
                );
            session.sync.desktop_root = Some(root_dir);
            session.sync.desktop_lock = desktop_lock;
            session.sync.root_storage_locked = root_locked;
            session.sync.root_lock_reason = root_reason;
            session.sync.local_session_store = local_session_store;
            session.sync.local_session_file_locked = local_session_file_locked;
            session.sync.disk_space_probe = disk_space_probe;
            session.sync.repository_factory = repository_factory;
            session.sync.track_manifest = true;
            session.sync.global = global;
            session.sync.active_server_session = Some(cached_acct);
            session.sync.connection = SyncConnectionState::Offline;
            if let Some(err) = initial_global_write_err {
                session.record_local_write_error(err);
            }
            session.sync_init_from_loaded_manifest(is_placeholder, owner, manifest_outcome);
            session.resolve_local_session_startup_restore();
            if session.deduplicate_server_accounts() {
                session.sync_persist_global_state();
            }
            return session;
        }

        let pid = ensure_default_profile_in_global(&mut global);
        let owner = OwnerId::LocalProfile(pid);
        let (mut session, is_placeholder, manifest_outcome) =
            Self::open_desktop_workspace_for_owner(
                &root_dir,
                &global,
                &owner,
                None,
                &disk_space_probe,
                &repository_factory,
                root_locked,
                root_reason.clone(),
            );

        session.sync.desktop_root = Some(root_dir);
        session.sync.desktop_lock = desktop_lock;
        session.sync.root_storage_locked = root_locked;
        session.sync.root_lock_reason = root_reason;
        session.sync.local_session_store = local_session_store;
        session.sync.local_session_file_locked = local_session_file_locked;
        session.sync.disk_space_probe = disk_space_probe;
        session.sync.repository_factory = repository_factory;
        session.sync.track_manifest = true;
        session.sync.global = global;
        session.sync.active_server_session = None;
        session.sync.connection = SyncConnectionState::SignedOut;
        if let Some(err) = initial_global_write_err {
            session.record_local_write_error(err);
        }
        session.sync_init_from_loaded_manifest(is_placeholder, owner, manifest_outcome);
        session.resolve_local_session_startup_restore();
        if session.deduplicate_server_accounts() {
            session.sync_persist_global_state();
        }
        session
    }

    /// Returns `true` after this session released its workspace lock to hand off to a relaunched process.
    #[must_use]
    pub fn is_lock_released_for_handoff(&self) -> bool {
        self.sync.lock_released_for_handoff
    }

    /// Releases the desktop workspace lock before spawning an updated binary and freezes writes
    /// without marking `local_storage_status().storage_locked` so the closing UI avoids a false banner.
    pub fn release_workspace_lock_for_handoff(&mut self) -> WorkspaceLockHandoff {
        let lock = self.sync.desktop_lock.take();
        let had_lock = lock.is_some();
        if let Some(file) = lock {
            unlock_workspace_lock_file(&file);
            drop(file);
        }
        self.sync.lock_released_for_handoff = true;
        WorkspaceLockHandoff { had_lock }
    }

    /// Re-acquires the desktop workspace lock if a relaunch fails after handoff, degrading to
    /// read-only recovery mode if another process acquired the folder in the meantime.
    pub fn restore_workspace_lock_after_handoff(&mut self, handoff: WorkspaceLockHandoff) -> bool {
        self.sync.lock_released_for_handoff = false;
        if !handoff.had_lock || self.sync.desktop_lock.is_some() {
            return true;
        }
        let Some(ref root_dir) = self.sync.desktop_root else {
            return true;
        };
        match try_acquire_workspace_lock(root_dir) {
            WorkspaceLockOutcome::Acquired(file) => {
                self.sync.desktop_lock = Some(Arc::new(file));
                true
            }
            WorkspaceLockOutcome::Busy => {
                self.sync.root_storage_locked = true;
                self.sync
                    .root_lock_reason
                    .get_or_insert_with(|| WORKSPACE_BUSY_LOCK_REASON.to_string());
                self.library.storage_status.storage_locked = true;
                self.library
                    .storage_status
                    .lock_reason
                    .get_or_insert_with(|| WORKSPACE_BUSY_LOCK_REASON.to_string());
                false
            }
            WorkspaceLockOutcome::Unavailable(err) => {
                let reason = format!(
                    "Library folder `{}` is not writable ({err}).",
                    root_dir.display()
                );
                self.sync.root_storage_locked = true;
                self.sync
                    .root_lock_reason
                    .get_or_insert_with(|| reason.clone());
                self.library.storage_status.storage_locked = true;
                self.library
                    .storage_status
                    .lock_reason
                    .get_or_insert(reason);
                false
            }
        }
    }

    pub fn is_signed_in(&self) -> bool {
        self.sync.active_server_session.is_some()
    }

    pub fn is_viewing_cloud(&self) -> bool {
        self.sync.active_server_session.is_some()
    }

    /// Returns `true` when this device shares Light/Dark theme, Infinite tint, and auto-adapt
    /// canvas colors across signed-in devices.
    #[must_use]
    pub fn is_sync_theme_enabled(&self) -> bool {
        self.sync.global.sync_theme
    }

    /// Returns `true` when this device shares toolbar docking position across signed-in devices.
    #[must_use]
    pub fn is_sync_toolbar_position_enabled(&self) -> bool {
        self.sync.global.sync_toolbar_position
    }

    /// Returns `true` when this device shares interface zoom (App Scale) across signed-in devices.
    #[must_use]
    pub fn is_sync_ui_scale_enabled(&self) -> bool {
        self.sync.global.sync_ui_scale
    }

    /// Returns `true` when this device opts into syncing logical session state
    /// (last opened notebook and view position) across signed-in devices.
    #[must_use]
    pub fn is_sync_session_state_enabled(&self) -> bool {
        self.sync.global.sync_session_state
    }

    /// Updates the per-device opt-in toggle for syncing logical session state.
    /// Persisted strictly locally on this device (`active_session.json` / Web IndexedDB)
    /// so enabling it on one device never enables it on another.
    pub fn set_sync_session_state_enabled(&mut self, enabled: bool) {
        if self.sync.global.sync_session_state == enabled {
            return;
        }
        let now = now_unix_ms();
        self.sync.global.sync_session_state = enabled;
        self.sync.global.sync_session_state_updated_at_ms = now.max(
            self.sync
                .global
                .sync_session_state_updated_at_ms
                .saturating_add(1),
        );
        self.sync_persist_global_state();
        if enabled {
            if self.is_viewing_cloud()
                && let Some(local) = self.local_session_state().cloned()
                && !local.is_empty()
            {
                let hash = canonical_logical_session_hash(&local);
                self.sync.manifest.mark_session_state_dirty(&hash);
                if self.sync.manifest.session_state_dirty {
                    self.note_dirty_clock_at(now);
                    self.sync_persist_manifest();
                }
            }
        } else {
            self.sync.manifest.session_state_dirty = false;
            self.sync.in_flight_pushed_session_state_hash = None;
            self.sync.pending_remote_session_restore = None;
            if self.compute_pending_changes_fast() == 0 {
                self.clear_dirty_clocks();
            }
            self.sync_persist_manifest();
        }
        self.save_current_web_bundle();
        self.capture_active_web_delta_into_pending(true);
        self.bump_revision();
    }

    /// Updates per-device sync switches for Appearance theme, Toolbar Position, and App Scale.
    /// Enabling a switch immediately marks preferences dirty so this device's current preference
    /// pushes to other synced devices.
    pub fn set_preference_sync_options(
        &mut self,
        sync_theme: Option<bool>,
        sync_toolbar_position: Option<bool>,
        sync_ui_scale: Option<bool>,
    ) {
        let now = now_unix_ms();
        let mut changed = false;
        let mut enabled_theme = false;
        let mut enabled_toolbar = false;
        let mut enabled_ui_scale = false;

        if let Some(val) = sync_theme
            && self.sync.global.sync_theme != val
        {
            self.sync.global.sync_theme = val;
            self.sync.global.sync_theme_updated_at_ms =
                now.max(self.sync.global.sync_theme_updated_at_ms.saturating_add(1));
            changed = true;
            if val {
                enabled_theme = true;
            }
        }
        if let Some(val) = sync_toolbar_position
            && self.sync.global.sync_toolbar_position != val
        {
            self.sync.global.sync_toolbar_position = val;
            self.sync.global.sync_toolbar_position_updated_at_ms = now.max(
                self.sync
                    .global
                    .sync_toolbar_position_updated_at_ms
                    .saturating_add(1),
            );
            changed = true;
            if val {
                enabled_toolbar = true;
            }
        }
        if let Some(val) = sync_ui_scale
            && self.sync.global.sync_ui_scale != val
        {
            self.sync.global.sync_ui_scale = val;
            self.sync.global.sync_ui_scale_updated_at_ms = now.max(
                self.sync
                    .global
                    .sync_ui_scale_updated_at_ms
                    .saturating_add(1),
            );
            changed = true;
            if val {
                enabled_ui_scale = true;
            }
        }
        if !changed {
            return;
        }

        if enabled_toolbar && !self.prefs.toolbar_position_customized {
            self.prefs.toolbar_position_customized = true;
            let _ = self.save_prefs();
        }

        self.sync_persist_global_state();
        if enabled_theme || enabled_toolbar || enabled_ui_scale {
            self.sync_mark_prefs_dirty();
        }
        self.save_current_web_bundle();
        self.capture_active_web_delta_into_pending(true);
        self.bump_revision();
    }

    pub fn local_profiles(&self) -> &[LocalProfile] {
        &self.sync.global.local_profiles
    }

    /// Returns only finalized local accounts saved on this device (empty before initial nickname setup).
    pub fn saved_local_profiles(&self) -> &[LocalProfile] {
        self.sync.global.saved_local_profiles()
    }

    /// Returns all saved local accounts on this device.
    pub fn accessible_local_profiles(&self) -> Vec<LocalProfile> {
        self.sync
            .global
            .accessible_local_profiles()
            .into_iter()
            .cloned()
            .collect()
    }

    pub fn remembered_server_accounts(&self) -> &[RememberedServerAccount] {
        &self.sync.global.remembered_server_accounts
    }

    /// Returns `true` when `(server_url, user_id)` has a persisted Offline-First workspace cache
    /// and saved session on this device.
    pub fn has_cached_server_account(&self, server_url: &str, user_id: &str) -> bool {
        self.sync
            .global
            .has_cached_server_session(server_url, user_id)
    }

    /// Returns the persisted cached session for `(server_url, user_id)`, if present on this device.
    pub fn cached_server_session_for(
        &self,
        server_url: &str,
        user_id: &str,
    ) -> Option<ActiveAccountSession> {
        self.sync
            .global
            .cached_server_session(server_url, user_id)
            .cloned()
    }

    /// Counts pending unpushed local changes stored in `(server_url, user_id)`'s local cache.
    pub fn server_account_pending_changes_count(&self, server_url: &str, user_id: &str) -> usize {
        if self.sync.active_server_session.as_ref().is_some_and(|s| {
            s.user.user_id == user_id
                && (s.server_url.eq_ignore_ascii_case(server_url)
                    || normalize_server_url(server_url)
                        .is_ok_and(|u| u.eq_ignore_ascii_case(&s.server_url)))
        }) {
            return self.cloud_pending_changes_count();
        }
        if self.sync.desktop_root.is_some() {
            let owner = OwnerId::CloudUser(user_id.to_string());
            if let Some(repo) = self.resolve_owner_repo_for_read(&owner, Some(server_url), true) {
                return match load_manifest_checked_from_repo(repo.as_ref()) {
                    StoreLoadOutcome::Loaded(m) => m.pending_changes_count(),
                    _ => 0,
                };
            }
            return 0;
        }
        if self.sync.web_cache_enabled {
            let key = cloud_account_cache_key(server_url, user_id);
            if let Some(bundle) = self.sync.web_cloud_bundles.get(&key) {
                let mut count = bundle.manifest.pending_changes_count();
                for (idx, dirty) in bundle.slot_dirty_hash.iter().enumerate() {
                    if !*dirty
                        || bundle
                            .slot_placeholder_blank
                            .get(idx)
                            .copied()
                            .unwrap_or(false)
                    {
                        continue;
                    }
                    let already_counted = bundle
                        .slot_ids
                        .get(idx)
                        .and_then(|id| bundle.manifest.meta(id))
                        .is_some_and(|m| m.cloud_dirty || m.server_version == 0);
                    if !already_counted {
                        count += 1;
                    }
                }
                if bundle.prefs_dirty_pending && !bundle.manifest.prefs_dirty {
                    count += 1;
                }
                return count;
            }
        }
        0
    }

    /// Takes the most recent conflict resolution summary banner produced by the sync engine.
    pub fn take_last_conflict_notice(&mut self) -> Option<String> {
        self.sync.last_conflict_notice.take()
    }

    pub fn has_saved_local_accounts(&self) -> bool {
        self.sync.global.has_saved_local_accounts()
    }

    /// Returns `true` when at least one saved local profile or remembered server account exists.
    pub fn has_any_saved_accounts(&self) -> bool {
        self.has_saved_local_accounts() || !self.remembered_server_accounts().is_empty()
    }

    pub fn active_local_profile(&self) -> Option<&LocalProfile> {
        self.sync.global.active_local_profile()
    }

    pub fn desktop_root_dir(&self) -> Option<&Path> {
        self.sync.desktop_root.as_deref()
    }

    /// Returns the device-local path (`<desktop_root>/local_session_state.json`), strictly
    /// outside every account's synced/custom notebook folder.
    #[must_use]
    pub fn local_session_state_file_path(&self) -> Option<PathBuf> {
        self.sync
            .desktop_root
            .as_deref()
            .map(local_session_state_path)
    }

    /// Returns the workspace key indexing the active account inside `local_session_state.json`.
    #[must_use]
    pub fn active_local_session_workspace_key(&self) -> Option<String> {
        let (owner, server_url) = self.active_storage_owner()?;
        Some(workspace_session_key(&owner, server_url.as_deref()))
    }

    /// Returns `true` when the active account uses a user-selected custom storage location.
    #[must_use]
    pub(crate) fn is_active_storage_custom(&self) -> bool {
        let Some((owner, server_url)) = self.active_storage_owner() else {
            return false;
        };
        AccountDirectoryManager::configured_location(
            &self.sync.global,
            &owner,
            server_url.as_deref(),
        )
        .is_custom()
    }

    /// Returns `true` when `local_session_state.json` was preserved untouched due to parse error
    /// or a newer schema version.
    #[must_use]
    pub fn is_local_session_file_locked(&self) -> bool {
        self.sync.local_session_file_locked
    }

    /// Returns the active workspace's device-local logical session state, if any.
    #[must_use]
    pub fn local_session_state(&self) -> Option<&LogicalSessionState> {
        let key = self.active_local_session_workspace_key()?;
        self.sync.local_session_store.get(&key)
    }

    /// Inspects the startup restoration outcome resolved when opening or unlocking this workspace.
    #[must_use]
    pub fn pending_startup_restore(&self) -> &StartupRestoreOutcome {
        &self.sync.pending_startup_restore
    }

    /// Consumes the pending startup restoration outcome for the UI layer.
    pub fn take_pending_startup_restore(&mut self) -> StartupRestoreOutcome {
        std::mem::take(&mut self.sync.pending_startup_restore)
    }

    /// Consumes a pending remote logical session restore produced by an opted-in sync cycle.
    pub fn take_pending_remote_session_restore(&mut self) -> Option<StartupRestoreOutcome> {
        self.sync.pending_remote_session_restore.take()
    }

    /// Records logical session state for the active workspace in device-local storage,
    /// without touching `studio_prefs.json` or any notebook file. When signed into a sync
    /// server account AND this device opted into `Sync session state`, marks logical session
    /// state dirty for the next sync cycle; otherwise keeps it strictly device-local.
    pub fn set_local_logical_session_state(
        &mut self,
        state: LogicalSessionState,
        persist_now: bool,
    ) -> Result<bool, String> {
        let Some(ws_key) = self.active_local_session_workspace_key() else {
            return Ok(false);
        };
        let clean = state.sanitized();
        let changed = self.sync.local_session_store.set(&ws_key, clean.clone());
        if changed {
            self.sync.local_session_dirty = true;
            if self.is_viewing_cloud() && self.is_sync_session_state_enabled() {
                let hash = canonical_logical_session_hash(&clean);
                self.sync.manifest.mark_session_state_dirty(&hash);
                if self.sync.manifest.session_state_dirty {
                    self.note_dirty_clock_at(now_unix_ms());
                }
            }
        }
        if persist_now {
            let _ = self.persist_local_session_state()?;
        }
        Ok(changed)
    }

    /// Clears the active workspace's saved open notebook from device-local logical session state.
    pub fn clear_local_logical_session_state(&mut self, persist_now: bool) -> Result<bool, String> {
        self.set_local_logical_session_state(LogicalSessionState::default(), persist_now)
    }

    /// Clears the saved logical session target if it points to `notebook_id` (e.g. after trashing).
    pub(crate) fn clear_local_session_if_matching_notebook(&mut self, notebook_id: &str) {
        let clean_id = sanitize_notebook_id(notebook_id);
        if clean_id.is_empty() {
            return;
        }
        let matches = self
            .local_session_state()
            .and_then(|s| s.last_notebook_id.as_deref())
            == Some(clean_id.as_str());
        if matches {
            let _ = self.clear_local_logical_session_state(true);
        }
    }

    /// Atomically flushes dirty device-local logical session state to `<desktop_root>/local_session_state.json`.
    pub fn persist_local_session_state(&mut self) -> Result<bool, String> {
        if !self.sync.local_session_dirty {
            return Ok(false);
        }
        if self.sync.root_storage_locked
            || self.sync.lock_released_for_handoff
            || self.sync.local_session_file_locked
        {
            return Ok(false);
        }
        let Some(ref root) = self.sync.desktop_root else {
            self.sync.local_session_dirty = false;
            return Ok(false);
        };
        save_local_session_state(root, &self.sync.local_session_store)
            .map_err(|err| err.to_string())?;
        self.sync.local_session_dirty = false;
        Ok(true)
    }

    /// Resolves the active workspace's device-local logical session state on launch or unlock,
    /// selecting the saved notebook and restoring its page index in memory (without dirtying
    /// synced notebook files) or falling back gracefully if the saved notebook is missing.
    pub(crate) fn resolve_local_session_startup_restore(&mut self) {
        self.sync.pending_startup_restore = StartupRestoreOutcome::None;
        if self.sync.cloud_e2ee_locked
            || self.needs_initial_nickname()
            || !self.has_loaded_workspace()
        {
            return;
        }
        let Some(ws_key) = self.active_local_session_workspace_key() else {
            return;
        };
        let Some(saved) = self.sync.local_session_store.get(&ws_key).cloned() else {
            return;
        };
        let Some(saved_id) = saved.last_notebook_id.filter(|id| !id.is_empty()) else {
            return;
        };

        let target_idx = self.notebooks.iter().position(|d| d.id == saved_id);
        match target_idx {
            Some(idx) => {
                if self.active_notebook != idx || self.doc.id != self.notebooks[idx].id {
                    self.active_notebook = idx;
                    self.doc = Arc::clone(&self.notebooks[idx]);
                    self.history.clear();
                }
                let raw_view = saved.last_view.unwrap_or_default().sanitized();
                let max_page = self.doc.page_count().saturating_sub(1);
                let clamped_page = raw_view.page_index.min(max_page);
                if self.doc.active_page_index() != clamped_page {
                    let doc_mut = Arc::make_mut(&mut self.doc);
                    let _ = doc_mut.select_page(clamped_page);
                    self.notebooks[idx] = Arc::clone(&self.doc);
                }
                let restored_view =
                    NotebookViewPosition::new(clamped_page, raw_view.zoom, raw_view.pan);
                if clamped_page != raw_view.page_index {
                    let updated = LogicalSessionState::with_notebook(
                        saved_id.clone(),
                        restored_view.clone(),
                        saved.updated_at_ms,
                    );
                    if self.sync.local_session_store.set(&ws_key, updated) {
                        self.sync.local_session_dirty = true;
                    }
                }
                self.sync.pending_startup_restore = StartupRestoreOutcome::ReopenNotebook {
                    notebook_index: idx,
                    notebook_id: saved_id,
                    view: restored_view,
                };
            }
            None => {
                if self.sync.local_session_store.remove(&ws_key) {
                    self.sync.local_session_dirty = true;
                    let _ = self.persist_local_session_state();
                }
                if !self.notebooks.is_empty() && self.active_notebook >= self.notebooks.len() {
                    self.active_notebook = 0;
                    self.doc = Arc::clone(&self.notebooks[0]);
                }
                self.sync.pending_startup_restore =
                    StartupRestoreOutcome::MissingNotebookFallback {
                        missing_notebook_id: saved_id,
                    };
            }
        }
    }

    pub fn active_account_session(&self) -> Option<&ActiveAccountSession> {
        self.sync.active_server_session.as_ref()
    }

    pub fn server_url(&self) -> &str {
        self.sync
            .active_server_session
            .as_ref()
            .map_or(self.sync.global.server_url.as_str(), |s| {
                s.server_url.as_str()
            })
    }

    /// Returns `true` when a self-hosted sync server has been configured or previously linked on this device.
    pub fn is_server_configured(&self) -> bool {
        self.sync.global.server_configured
            || self.is_signed_in()
            || !self.sync.global.remembered_server_accounts.is_empty()
    }

    /// Returns the user's configured default/preferred server URL independent of any active session.
    pub fn preferred_server_url(&self) -> &str {
        &self.sync.global.server_url
    }

    /// Returns `true` when the user opted to skip the startup account picker modal.
    pub fn skip_account_picker_on_startup(&self) -> bool {
        self.sync.global.skip_account_picker_on_startup
    }

    /// Updates whether the startup account picker modal should be skipped on next launch.
    pub fn set_skip_account_picker_on_startup(&mut self, skip: bool) {
        if self.sync.global.skip_account_picker_on_startup == skip {
            return;
        }
        self.sync.global.skip_account_picker_on_startup = skip;
        self.sync_persist_global_state();
        self.capture_active_web_delta_into_pending(true);
        self.bump_revision();
    }

    /// Returns `true` when either a cloud account or a confirmed local profile workspace is loaded.
    pub fn has_loaded_workspace(&self) -> bool {
        if !self.is_sync_persistence_enabled() {
            return true;
        }
        self.is_viewing_cloud()
            || (!self.sync.global.needs_initial_nickname
                && matches!(
                    self.sync.manifest.owner_id,
                    Some(OwnerId::LocalProfile(ref id)) if !id.is_empty()
                ))
    }

    /// Returns `true` when the startup account picker modal should appear on startup
    /// (requires persistence enabled, at least one saved local/server account, and skip unchecked).
    pub fn should_show_startup_account_picker(&self) -> bool {
        if !self.is_sync_persistence_enabled() || !self.has_any_saved_accounts() {
            return false;
        }
        self.needs_initial_nickname() || !self.sync.global.skip_account_picker_on_startup
    }

    /// Returns the number of cached/offline notebooks belonging to `(server_url, user_id)`.
    pub fn server_account_notebook_count(&self, server_url: &str, user_id: &str) -> usize {
        if self.sync.active_server_session.as_ref().is_some_and(|s| {
            s.user.user_id == user_id
                && (s.server_url.eq_ignore_ascii_case(server_url)
                    || normalize_server_url(server_url)
                        .is_ok_and(|u| u.eq_ignore_ascii_case(&s.server_url)))
        }) {
            return count_non_placeholder_slots(
                self.notebooks.len(),
                &self.sync.slot_placeholder_blank,
            );
        }
        if self.sync.desktop_root.is_some() {
            let owner = OwnerId::CloudUser(user_id.to_string());
            if let Some(repo) = self.resolve_owner_repo_for_read(&owner, Some(server_url), true) {
                return Self::count_notebook_files_in_repo(repo.as_ref());
            }
            return 0;
        }
        if self.sync.web_cache_enabled {
            let key = cloud_account_cache_key(server_url, user_id);
            if let Some(bundle) = self.sync.web_cloud_bundles.get(&key) {
                return count_non_placeholder_slots(
                    bundle.notebooks.len(),
                    &bundle.slot_placeholder_blank,
                );
            }
        }
        0
    }

    pub fn device_name(&self) -> &str {
        &self.sync.global.device_name
    }

    pub fn client_id(&self) -> &str {
        &self.sync.global.client_id
    }

    pub fn needs_initial_nickname(&self) -> bool {
        !self.is_viewing_cloud() && self.sync.global.needs_initial_nickname
    }

    fn release_notice_seen_version(&self, kind: ReleaseNoticeKind) -> Option<&str> {
        match kind {
            ReleaseNoticeKind::WelcomeBanner => {
                self.sync.global.welcome_banner_seen_version.as_deref()
            }
            ReleaseNoticeKind::FirstNotebookDataNotice => self
                .sync
                .global
                .first_notebook_data_notice_seen_version
                .as_deref(),
            ReleaseNoticeKind::InfiniteThemeNotice => self
                .sync
                .global
                .infinite_theme_notice_seen_version
                .as_deref(),
        }
    }

    fn release_notice_seen_revision(&self, kind: ReleaseNoticeKind) -> u32 {
        match kind {
            ReleaseNoticeKind::WelcomeBanner => effective_notice_revision(
                self.sync.global.welcome_banner_seen,
                self.sync.global.welcome_banner_seen_version.as_deref(),
                self.sync.global.welcome_banner_seen_revision,
            ),
            ReleaseNoticeKind::FirstNotebookDataNotice => effective_notice_revision(
                self.sync.global.first_notebook_data_notice_seen,
                self.sync
                    .global
                    .first_notebook_data_notice_seen_version
                    .as_deref(),
                self.sync.global.first_notebook_data_notice_seen_revision,
            ),
            ReleaseNoticeKind::InfiniteThemeNotice => effective_notice_revision(
                self.sync.global.infinite_theme_notice_seen,
                self.sync
                    .global
                    .infinite_theme_notice_seen_version
                    .as_deref(),
                self.sync.global.infinite_theme_notice_seen_revision,
            ),
        }
    }

    fn should_show_release_notice_for_revision(
        &self,
        kind: ReleaseNoticeKind,
        required_revision: u32,
    ) -> bool {
        if !self.is_sync_persistence_enabled() || required_revision == 0 {
            return false;
        }
        self.release_notice_seen_revision(kind) < required_revision
    }

    fn dismiss_release_notice_for_revision(
        &mut self,
        kind: ReleaseNoticeKind,
        target_revision: u32,
        current_version: &str,
    ) {
        let target_version = sanitize_release_version(current_version);
        let (seen, seen_version, seen_revision) = match kind {
            ReleaseNoticeKind::WelcomeBanner => (
                &mut self.sync.global.welcome_banner_seen,
                &mut self.sync.global.welcome_banner_seen_version,
                &mut self.sync.global.welcome_banner_seen_revision,
            ),
            ReleaseNoticeKind::FirstNotebookDataNotice => (
                &mut self.sync.global.first_notebook_data_notice_seen,
                &mut self.sync.global.first_notebook_data_notice_seen_version,
                &mut self.sync.global.first_notebook_data_notice_seen_revision,
            ),
            ReleaseNoticeKind::InfiniteThemeNotice => (
                &mut self.sync.global.infinite_theme_notice_seen,
                &mut self.sync.global.infinite_theme_notice_seen_version,
                &mut self.sync.global.infinite_theme_notice_seen_revision,
            ),
        };
        let prev_rev = effective_notice_revision(*seen, seen_version.as_deref(), *seen_revision);
        let next_rev = prev_rev.max(target_revision.max(1));
        let next_version = target_version.or_else(|| seen_version.clone());
        if *seen && *seen_revision == next_rev && *seen_version == next_version {
            return;
        }
        *seen = true;
        *seen_revision = next_rev;
        *seen_version = next_version;
        self.sync_persist_global_state();
        self.save_current_web_bundle();
        self.capture_active_web_delta_into_pending(true);
        self.bump_revision();
    }

    /// Returns `true` when the welcome banner has not yet been dismissed for `required_revision`
    /// on a persisted Desktop or Web workspace.
    pub fn should_show_welcome_banner_for_revision(&self, required_revision: u32) -> bool {
        self.should_show_release_notice_for_revision(
            ReleaseNoticeKind::WelcomeBanner,
            required_revision,
        )
    }

    /// Returns `true` when the welcome banner has not yet been dismissed for its active presentation revision
    /// on a persisted Desktop or Web workspace.
    pub fn should_show_welcome_banner(&self) -> bool {
        self.should_show_welcome_banner_for_revision(
            ReleaseNoticeKind::WelcomeBanner.active_revision(),
        )
    }

    /// Returns the build version on which the welcome banner was last dismissed.
    pub fn welcome_banner_seen_version(&self) -> Option<&str> {
        self.release_notice_seen_version(ReleaseNoticeKind::WelcomeBanner)
    }

    /// Returns the highest welcome banner presentation revision dismissed by this user.
    pub fn welcome_banner_seen_revision(&self) -> u32 {
        self.release_notice_seen_revision(ReleaseNoticeKind::WelcomeBanner)
    }

    /// Marks the welcome banner as seen for `revision` and persists global state.
    pub fn dismiss_welcome_banner_for_revision(&mut self, revision: u32) {
        self.dismiss_release_notice_for_revision(
            ReleaseNoticeKind::WelcomeBanner,
            revision,
            env!("CARGO_PKG_VERSION"),
        );
    }

    /// Marks the welcome banner as seen for its active presentation revision.
    pub fn dismiss_welcome_banner(&mut self) {
        self.dismiss_welcome_banner_for_revision(
            ReleaseNoticeKind::WelcomeBanner.active_revision(),
        );
    }

    /// Returns `true` when the first-notebook data & privacy notice has not yet been dismissed
    /// for `required_revision` on a persisted Desktop or Web workspace.
    pub fn should_show_first_notebook_data_notice_for_revision(
        &self,
        required_revision: u32,
    ) -> bool {
        self.should_show_release_notice_for_revision(
            ReleaseNoticeKind::FirstNotebookDataNotice,
            required_revision,
        )
    }

    /// Returns `true` when the first-notebook data & privacy notice has not yet been dismissed
    /// for its active presentation revision on a persisted Desktop or Web workspace.
    pub fn should_show_first_notebook_data_notice(&self) -> bool {
        self.should_show_first_notebook_data_notice_for_revision(
            ReleaseNoticeKind::FirstNotebookDataNotice.active_revision(),
        )
    }

    /// Returns the build version on which the first-notebook data & privacy notice was last dismissed.
    pub fn first_notebook_data_notice_seen_version(&self) -> Option<&str> {
        self.release_notice_seen_version(ReleaseNoticeKind::FirstNotebookDataNotice)
    }

    /// Returns the highest first-notebook data & privacy notice presentation revision dismissed by this user.
    pub fn first_notebook_data_notice_seen_revision(&self) -> u32 {
        self.release_notice_seen_revision(ReleaseNoticeKind::FirstNotebookDataNotice)
    }

    /// Marks the first-notebook data & privacy notice as seen for `revision` and persists global state.
    pub fn dismiss_first_notebook_data_notice_for_revision(&mut self, revision: u32) {
        self.dismiss_release_notice_for_revision(
            ReleaseNoticeKind::FirstNotebookDataNotice,
            revision,
            env!("CARGO_PKG_VERSION"),
        );
    }

    /// Marks the first-notebook data & privacy notice as seen for its active presentation revision.
    pub fn dismiss_first_notebook_data_notice(&mut self) {
        self.dismiss_first_notebook_data_notice_for_revision(
            ReleaseNoticeKind::FirstNotebookDataNotice.active_revision(),
        );
    }

    /// Returns `true` when the Infinite theme notice has not yet been dismissed
    /// for `required_revision` on a persisted Desktop or Web workspace.
    pub fn should_show_infinite_theme_notice_for_revision(&self, required_revision: u32) -> bool {
        self.should_show_release_notice_for_revision(
            ReleaseNoticeKind::InfiniteThemeNotice,
            required_revision,
        )
    }

    /// Returns `true` when the Infinite theme notice has not yet been dismissed
    /// for its active presentation revision on a persisted Desktop or Web workspace.
    pub fn should_show_infinite_theme_notice(&self) -> bool {
        self.should_show_infinite_theme_notice_for_revision(
            ReleaseNoticeKind::InfiniteThemeNotice.active_revision(),
        )
    }

    /// Returns the build version on which the Infinite theme notice was last dismissed.
    pub fn infinite_theme_notice_seen_version(&self) -> Option<&str> {
        self.release_notice_seen_version(ReleaseNoticeKind::InfiniteThemeNotice)
    }

    /// Returns the highest Infinite theme notice presentation revision dismissed by this user.
    pub fn infinite_theme_notice_seen_revision(&self) -> u32 {
        self.release_notice_seen_revision(ReleaseNoticeKind::InfiniteThemeNotice)
    }

    /// Marks the Infinite theme notice as seen for `revision` and persists global state.
    pub fn dismiss_infinite_theme_notice_for_revision(&mut self, revision: u32) {
        self.dismiss_release_notice_for_revision(
            ReleaseNoticeKind::InfiniteThemeNotice,
            revision,
            env!("CARGO_PKG_VERSION"),
        );
    }

    /// Marks the Infinite theme notice as seen for its active presentation revision.
    pub fn dismiss_infinite_theme_notice(&mut self) {
        self.dismiss_infinite_theme_notice_for_revision(
            ReleaseNoticeKind::InfiniteThemeNotice.active_revision(),
        );
    }

    pub fn set_network_offline_state(&mut self, offline: bool) {
        self.sync.network_probed_offline = offline;
        if offline && self.is_viewing_cloud() && !self.sync.sync_in_flight {
            self.sync.connection = SyncConnectionState::Offline;
        }
    }

    pub(crate) fn touch_cloud_dirty_clock_if_needed(&mut self) {
        if self.is_viewing_cloud() {
            let now = now_unix_ms();
            self.sync.first_dirty_at_ms.get_or_insert(now);
            self.sync.last_dirty_at_ms.get_or_insert(now);
        }
    }

    pub(crate) fn note_dirty_clock_at(&mut self, now_ms: i64) {
        self.sync.first_dirty_at_ms.get_or_insert(now_ms);
        self.sync.last_dirty_at_ms = Some(now_ms);
    }

    pub(crate) fn clear_dirty_clocks(&mut self) {
        self.sync.first_dirty_at_ms = None;
        self.sync.last_dirty_at_ms = None;
    }

    /// Returns ONLY aggregate counts of saved local accounts and their notebooks (no PII).
    pub fn local_discovery_report(&self) -> LocalDiscoveryReport {
        if self.sync.global.needs_initial_nickname {
            return LocalDiscoveryReport {
                client_id: self.sync.global.client_id.clone(),
                unsynced_local_accounts: 0,
                total_local_notebooks: 0,
            };
        }
        let saved = self.sync.global.saved_local_profiles();
        let unsynced_local_accounts = saved.len();
        let total_local_notebooks = saved
            .iter()
            .map(|p| self.count_local_profile_notebooks(&p.local_profile_id))
            .sum();
        LocalDiscoveryReport {
            client_id: self.sync.global.client_id.clone(),
            unsynced_local_accounts,
            total_local_notebooks,
        }
    }

    /// Completes the local nickname prompt and starts a local session on this device.
    pub fn complete_first_access_nickname(
        &mut self,
        nickname_raw: &str,
    ) -> Result<LocalProfile, String> {
        if nickname_raw.trim().is_empty() {
            return Err("Please enter a nickname to start your session.".to_string());
        }
        let clean_nick = sanitize_profile_nickname(nickname_raw);
        let target_id = ensure_default_profile_in_global(&mut self.sync.global);
        let now = now_unix_ms();
        let mut updated_profile = None;
        for prof in &mut self.sync.global.local_profiles {
            if prof.local_profile_id == target_id {
                prof.nickname = clean_nick.clone();
                prof.last_used_at_ms = now;
                updated_profile = Some(prof.clone());
                break;
            }
        }
        self.sync.global.needs_initial_nickname = false;
        self.sync_persist_global_state();
        if self.sync.desktop_root.is_some() {
            if !self.library.is_active() {
                self.load_local_profile_workspace(&target_id);
            } else {
                self.bump_revision();
            }
        } else if self.sync.web_cache_enabled {
            if self.notebooks.is_empty() {
                self.load_local_profile_workspace(&target_id);
            }
            self.save_current_web_bundle();
            self.bump_revision();
        } else {
            if self.notebooks.is_empty() {
                self.replace_notebooks_for_library(starter_documents(), None);
                seed_starter_library_prefs(&mut self.prefs);
                self.sync.manifest.owner_id = Some(OwnerId::LocalProfile(target_id));
                self.sync_reconcile_slots();
            }
            self.bump_revision();
        }
        updated_profile.ok_or_else(|| "failed to initialize local profile".to_string())
    }

    /// Returns the explicit status badge for notebook slot `index`.
    pub fn notebook_sync_status(&self, index: usize) -> EntitySyncStatus {
        if !self.is_viewing_cloud() {
            return EntitySyncStatus::LocalOnly;
        }
        if self
            .sync
            .slot_placeholder_blank
            .get(index)
            .copied()
            .unwrap_or(false)
        {
            return EntitySyncStatus::LocalOnly;
        }
        if self
            .sync
            .slot_dirty_hash
            .get(index)
            .copied()
            .unwrap_or(false)
        {
            return EntitySyncStatus::PendingPush;
        }
        let Some(id) = self.sync.slot_ids.get(index) else {
            return EntitySyncStatus::PendingPush;
        };
        match self.sync.manifest.meta(id) {
            Some(meta) => meta.effective_status(true),
            None => EntitySyncStatus::PendingPush,
        }
    }

    /// Returns the aggregated sync status for folder `folder_path` and its contents.
    pub fn folder_sync_status(&self, folder_path: &str) -> EntitySyncStatus {
        if !self.is_viewing_cloud() {
            return EntitySyncStatus::LocalOnly;
        }
        let target = folder_path.trim();
        let within = |candidate: &str| {
            candidate.eq_ignore_ascii_case(target)
                || candidate
                    .to_ascii_lowercase()
                    .starts_with(&format!("{}/", target.to_ascii_lowercase()))
        };

        let mut saw_pending = false;
        let mut saw_synced = false;
        for meta in &self.sync.manifest.folders {
            if !within(&meta.path) {
                continue;
            }
            if meta.status == EntitySyncStatus::SyncError {
                return EntitySyncStatus::SyncError;
            }
            if meta.deleted_at_ms.is_some() {
                if meta.cloud_dirty || meta.status == EntitySyncStatus::PendingPush {
                    saw_pending = true;
                }
                continue;
            }
            if meta.cloud_dirty
                || meta.server_version == 0
                || meta.status == EntitySyncStatus::PendingPush
            {
                saw_pending = true;
            } else {
                saw_synced = true;
            }
        }

        for (idx, doc) in self.notebooks.iter().enumerate() {
            if !within(&doc.folder_path) {
                continue;
            }
            match self.notebook_sync_status(idx) {
                EntitySyncStatus::SyncError => return EntitySyncStatus::SyncError,
                EntitySyncStatus::PendingPush => saw_pending = true,
                EntitySyncStatus::Synced => saw_synced = true,
                EntitySyncStatus::LocalOnly => {}
            }
        }

        if saw_pending {
            EntitySyncStatus::PendingPush
        } else if saw_synced {
            EntitySyncStatus::Synced
        } else {
            EntitySyncStatus::PendingPush
        }
    }

    /// Counts pending real-time server writes for the active server session (`0` when offline/local).
    pub fn cloud_pending_changes_count(&self) -> usize {
        if !self.is_viewing_cloud() {
            return 0;
        }
        self.compute_pending_changes_fast()
    }

    pub fn sync_status_summary(&self) -> SyncStatusSummary {
        let viewing_cloud = self.is_viewing_cloud();
        let pending_changes = self.cloud_pending_changes_count();
        let (username, email, display_name) = match self.sync.active_server_session.as_ref() {
            Some(acct) => (
                Some(acct.user.username.clone()),
                acct.user.email.clone(),
                Some(acct.user.display_name.clone()),
            ),
            None => (None, None, None),
        };
        let active_prof = if viewing_cloud || self.sync.global.needs_initial_nickname {
            None
        } else {
            self.sync.global.active_local_profile()
        };
        SyncStatusSummary {
            signed_in: viewing_cloud,
            viewing_cloud,
            server_url: self.server_url().to_string(),
            device_name: self.sync.global.device_name.clone(),
            username,
            email,
            display_name,
            active_local_profile_id: active_prof.map(|p| p.local_profile_id.clone()),
            active_local_profile_name: active_prof.map(|p| p.nickname.clone()),
            connection: self.sync.connection,
            pending_changes,
            last_sync_at_ms: self.sync.manifest.last_sync_at_ms,
            last_error: self.sync.last_error.clone(),
            encryption_mode: self.active_encryption_mode(),
        }
    }

    pub fn set_sync_in_flight(&mut self, in_flight: bool) {
        self.sync.sync_in_flight = in_flight;
        if !self.is_viewing_cloud() {
            self.sync.connection = SyncConnectionState::SignedOut;
        } else if in_flight {
            self.sync.connection = SyncConnectionState::Syncing;
        }
    }

    pub fn is_sync_in_flight(&self) -> bool {
        self.sync.sync_in_flight
    }

    pub fn last_dirty_at_ms(&self) -> Option<i64> {
        self.sync.last_dirty_at_ms
    }

    #[must_use]
    pub fn first_dirty_at_ms(&self) -> Option<i64> {
        self.sync.first_dirty_at_ms
    }

    #[must_use]
    pub fn last_server_cursor(&self) -> u64 {
        self.sync.manifest.last_server_cursor
    }

    #[must_use]
    pub fn synced_prefs_version(&self) -> u64 {
        self.sync.manifest.prefs_version
    }

    #[must_use]
    pub fn synced_session_state_version(&self) -> u64 {
        self.sync.manifest.session_state_version
    }

    /// Estimates pending binary payload bytes (embedded PDFs, image templates, and pasted images)
    /// across dirty cloud notebooks using shared `Arc` lengths with zero heap allocations.
    #[must_use]
    pub fn dirty_sync_estimated_payload_bytes(&self) -> usize {
        if !self.is_viewing_cloud() {
            return 0;
        }
        let mut total = 0usize;
        for (idx, doc) in self.notebooks.iter().enumerate() {
            if self
                .sync
                .slot_placeholder_blank
                .get(idx)
                .copied()
                .unwrap_or(false)
            {
                continue;
            }
            let slot_dirty = self.sync.slot_dirty_hash.get(idx).copied().unwrap_or(false);
            let meta_dirty = self
                .sync
                .slot_ids
                .get(idx)
                .and_then(|id| self.sync.manifest.meta(id))
                .is_none_or(|m| m.cloud_dirty || m.server_version == 0);
            if slot_dirty || meta_dirty {
                total = total.saturating_add(estimate_doc_attachment_bytes(doc));
            }
        }
        total
    }

    /// Returns `true` when the active cloud session's token expired and needs password re-entry.
    pub fn is_session_expired(&self) -> bool {
        self.is_viewing_cloud() && self.sync.session_expired
    }

    /// Marks the active cloud session expired (`unauthorized`) while keeping all local work safe.
    pub fn record_session_expired(&mut self, message: String) {
        self.sync.session_expired = true;
        self.record_sync_failure(false, message);
    }

    pub fn record_sync_failure(&mut self, offline: bool, message: String) {
        self.sync.sync_in_flight = false;
        self.sync.in_flight_slot_gens.clear();
        self.sync.in_flight_pushed_prefs = None;
        self.sync.network_probed_offline = offline;
        self.sync.connection = if !self.is_viewing_cloud() {
            SyncConnectionState::SignedOut
        } else if offline {
            SyncConnectionState::Offline
        } else {
            SyncConnectionState::Error
        };
        self.sync.last_error = Some(message);
    }

    /// Clears the active in-flight flag without marking an error when a peer tab holds the
    /// cross-tab cloud sync leader lock.
    pub fn clear_sync_in_flight_for_peer(&mut self) {
        self.sync.sync_in_flight = false;
        self.sync.in_flight_slot_gens.clear();
        self.sync.in_flight_pushed_prefs = None;
        if self.sync.connection == SyncConnectionState::Syncing {
            self.sync.connection = if !self.is_viewing_cloud() {
                SyncConnectionState::SignedOut
            } else if self.sync.network_probed_offline {
                SyncConnectionState::Offline
            } else {
                SyncConnectionState::Synced
            };
        }
    }

    /// Persists unacknowledged push snapshot fingerprints so a subsequent retry after a dropped
    /// HTTP ACK recognizes the server record as its own prior push.
    pub fn record_pending_push_bases(&mut self, bases: HashMap<String, DocumentMergeBase>) {
        if bases.is_empty() {
            return;
        }
        for (nb_id, base) in bases {
            if let Some(hash) = base.pending_push_hash {
                self.sync.manifest.record_pending_push_base(
                    &nb_id,
                    hash,
                    base.pending_push_page_hashes,
                    base.pending_push_page_elements,
                );
            }
        }
        self.sync_persist_manifest();
    }

    pub fn update_active_session_tokens(&mut self, updated: ActiveAccountSession) {
        if self
            .sync
            .active_server_session
            .as_ref()
            .is_some_and(|cur| cur == &updated)
        {
            return;
        }
        self.sync.session_expired = false;
        self.sync.global.server_url = updated.server_url.clone();
        self.sync.global.server_configured = true;
        self.sync.global.remember_server_account(&updated);
        self.sync
            .global
            .upsert_cached_server_session(updated.clone());
        self.sync.active_server_session = Some(updated);
        let deduped = self.deduplicate_server_accounts();
        self.sync_persist_global_state();
        self.save_current_web_bundle();
        if deduped {
            self.capture_active_web_delta_into_pending(true);
        }
        self.bump_revision();
    }

    /// Records an observed `server_id` from `/api/v1/health` for `server_url` and runs safe
    /// duplicate account cleanup when alias URLs resolve to the same physical server.
    pub fn record_observed_server_id(&mut self, server_url: &str, server_id: &str) -> bool {
        let Some(clean_sid) = sanitize_server_id(server_id) else {
            return false;
        };
        let norm_url =
            normalize_server_url(server_url).unwrap_or_else(|_| server_url.trim().to_string());
        let mut changed = false;
        if let Some(ref mut active) = self.sync.active_server_session
            && server_urls_equivalent(&active.server_url, &norm_url)
            && active.server_id.as_deref() != Some(clean_sid.as_str())
        {
            active.server_id = Some(clean_sid.clone());
            changed = true;
        }
        for sess in &mut self.sync.global.cached_server_sessions {
            if server_urls_equivalent(&sess.server_url, &norm_url)
                && sess.server_id.as_deref() != Some(clean_sid.as_str())
            {
                sess.server_id = Some(clean_sid.clone());
                changed = true;
            }
        }
        for acct in &mut self.sync.global.remembered_server_accounts {
            if server_urls_equivalent(&acct.server_url, &norm_url)
                && acct.server_id.as_deref() != Some(clean_sid.as_str())
            {
                acct.server_id = Some(clean_sid.clone());
                changed = true;
            }
        }
        let deduped = self.deduplicate_server_accounts();
        if changed || deduped {
            if !self.is_local_storage_locked() {
                self.sync_persist_global_state();
            }
            self.capture_active_web_delta_into_pending(deduped);
            self.bump_revision();
            true
        } else {
            false
        }
    }

    fn build_dedup_priority_list(&self) -> (Vec<RememberedServerAccount>, bool) {
        let mut rest = self.sync.global.remembered_server_accounts.clone();
        let mut priority = Vec::with_capacity(rest.len() + 1);
        let mut active_added = false;
        if let Some(ref active) = self.sync.active_server_session {
            let mut active_rem = RememberedServerAccount::from_session(active);
            if let Some(pos) = rest.iter().position(|r| {
                r.user_id == active_rem.user_id
                    && server_urls_equivalent(&r.server_url, &active_rem.server_url)
            }) {
                let existing = rest.remove(pos);
                active_rem.last_used_at_ms =
                    active_rem.last_used_at_ms.max(existing.last_used_at_ms);
                if active_rem.server_id.is_none() {
                    active_rem.server_id = existing.server_id;
                }
            } else {
                active_added = true;
            }
            priority.push(active_rem);
        }
        rest.sort_by_key(|a| std::cmp::Reverse(a.last_used_at_ms));
        priority.extend(rest);
        (priority, active_added)
    }

    fn is_active_cloud_account(&self, server_url: &str, user_id: &str) -> bool {
        self.sync.active_server_session.as_ref().is_some_and(|s| {
            s.user.user_id == user_id && server_urls_equivalent(&s.server_url, server_url)
        })
    }

    fn can_safely_retire_duplicate_account(&self, cand: &RememberedServerAccount) -> bool {
        if self.is_active_cloud_account(&cand.server_url, &cand.user_id) {
            return false;
        }
        if self.server_account_pending_changes_count(&cand.server_url, &cand.user_id) > 0 {
            return false;
        }
        if self.sync.desktop_root.is_some() {
            let cand_owner = OwnerId::CloudUser(cand.user_id.clone());
            if let Some(repo) =
                self.resolve_owner_repo_for_read(&cand_owner, Some(&cand.server_url), true)
            {
                match load_manifest_checked_from_repo(repo.as_ref()) {
                    StoreLoadOutcome::Missing => {}
                    StoreLoadOutcome::Loaded(m) if m.pending_changes_count() == 0 => {}
                    _ => return false,
                }
            }
        }
        true
    }

    fn propagate_server_id_to_sessions(
        &mut self,
        server_url: &str,
        user_id: &str,
        server_id: Option<&str>,
    ) -> bool {
        let Some(clean_sid) = server_id.and_then(sanitize_server_id) else {
            return false;
        };
        let mut changed = false;
        if let Some(ref mut active) = self.sync.active_server_session
            && active.user.user_id == user_id
            && server_urls_equivalent(&active.server_url, server_url)
            && active.server_id.is_none()
        {
            active.server_id = Some(clean_sid.clone());
            changed = true;
        }
        for sess in &mut self.sync.global.cached_server_sessions {
            if sess.user.user_id == user_id
                && server_urls_equivalent(&sess.server_url, server_url)
                && sess.server_id.is_none()
            {
                sess.server_id = Some(clean_sid.clone());
                changed = true;
            }
        }
        changed
    }

    fn retire_duplicate_server_cache(
        &mut self,
        canon_url: &str,
        canon_uid: &str,
        cand_url: &str,
        cand_uid: &str,
    ) {
        self.sync.global.cached_server_sessions.retain(|s| {
            !(s.user.user_id == cand_uid && server_urls_equivalent(&s.server_url, cand_url))
        });
        if let ActiveWorkspaceTarget::Cloud {
            ref server_url,
            ref user_id,
        } = self.sync.global.active_workspace
            && user_id == cand_uid
            && server_urls_equivalent(server_url, cand_url)
        {
            self.sync.global.active_workspace = if self
                .sync
                .global
                .has_cached_server_session(canon_url, canon_uid)
            {
                ActiveWorkspaceTarget::Cloud {
                    server_url: canon_url.to_string(),
                    user_id: canon_uid.to_string(),
                }
            } else {
                ActiveWorkspaceTarget::Local
            };
        }
        if self.sync.web_cache_enabled {
            let cand_key = cloud_account_cache_key(cand_url, cand_uid);
            let canon_key = cloud_account_cache_key(canon_url, canon_uid);
            if cand_key != canon_key {
                self.sync.web_cloud_bundles.remove(&cand_key);
                let cand_ws = cloud_workspace_key(cand_url, cand_uid);
                self.sync.web_tracker.workspaces.remove(&cand_ws);
                self.sync
                    .web_tracker
                    .applied_revisions
                    .workspaces
                    .remove(&cand_ws);
                let mut del = WebStorageDelta {
                    urgent: true,
                    ..Default::default()
                };
                del.delete_workspaces.insert(cand_ws);
                self.sync.pending_web_delta.merge(del);
            }
        }
        let cand_owner = OwnerId::CloudUser(cand_uid.to_string());
        let cand_loc = AccountDirectoryManager::configured_location(
            &self.sync.global,
            &cand_owner,
            Some(cand_url),
        );
        self.sync
            .global
            .remove_storage_binding(&cand_owner, Some(cand_url));
        if cand_loc.is_default()
            && let Some(ref root) = self.sync.desktop_root
        {
            let cand_dir = resolve_account_library_dir(root, cand_url, cand_uid);
            let canon_dir = resolve_account_library_dir(root, canon_url, canon_uid);
            if cand_dir != canon_dir
                && cand_dir.exists()
                && can_safely_delete_account_dir(root, cand_url, cand_uid, &cand_dir)
                && can_safely_delete_managed_dir(root, &cand_dir)
            {
                let _ = fs::remove_dir_all(&cand_dir);
            }
        }
    }

    fn prune_duplicate_cached_sessions(&mut self, kept: &[RememberedServerAccount]) -> bool {
        let mut changed = false;
        let cached_snapshot = self.sync.global.cached_server_sessions.clone();
        for sess in cached_snapshot {
            let cand = RememberedServerAccount::from_session(&sess);
            let Some(canon) = kept.iter().find(|canon| {
                is_duplicate_remembered_account(canon, &cand)
                    && !(canon.user_id == cand.user_id
                        && server_urls_equivalent(&canon.server_url, &cand.server_url))
            }) else {
                continue;
            };
            if self.can_safely_retire_duplicate_account(&cand) {
                self.retire_duplicate_server_cache(
                    &canon.server_url,
                    &canon.user_id,
                    &cand.server_url,
                    &cand.user_id,
                );
                changed = true;
            }
        }
        changed
    }

    fn merge_exact_duplicate_account(
        &mut self,
        canon: &mut RememberedServerAccount,
        cand: RememberedServerAccount,
    ) -> bool {
        let mut session_sid_updated = false;
        if canon.server_id.is_none() && cand.server_id.is_some() {
            canon.server_id = cand.server_id;
            session_sid_updated = self.propagate_server_id_to_sessions(
                &canon.server_url,
                &canon.user_id,
                canon.server_id.as_deref(),
            );
        }
        canon.last_used_at_ms = canon.last_used_at_ms.max(cand.last_used_at_ms);
        session_sid_updated
    }

    fn try_retire_duplicate_account(
        &mut self,
        canon: &mut RememberedServerAccount,
        cand: &RememberedServerAccount,
    ) -> (bool, bool) {
        if !self.can_safely_retire_duplicate_account(cand) {
            return (false, false);
        }
        let mut session_sid_updated = false;
        if canon.server_id.is_none() && cand.server_id.is_some() && canon.user_id == cand.user_id {
            canon.server_id = cand.server_id.clone();
            session_sid_updated = self.propagate_server_id_to_sessions(
                &canon.server_url,
                &canon.user_id,
                cand.server_id.as_deref(),
            );
        }
        self.retire_duplicate_server_cache(
            &canon.server_url,
            &canon.user_id,
            &cand.server_url,
            &cand.user_id,
        );
        (true, session_sid_updated)
    }

    fn deduplicate_server_accounts(&mut self) -> bool {
        if self.is_local_storage_locked() {
            return false;
        }
        let (priority, active_added) = self.build_dedup_priority_list();
        let mut kept: Vec<RememberedServerAccount> = Vec::with_capacity(priority.len());
        let mut structure_changed = active_added;
        let mut session_sid_updated = false;

        for cand in priority {
            let Some(canon_idx) = kept
                .iter()
                .position(|canon| is_duplicate_remembered_account(canon, &cand))
            else {
                kept.push(cand);
                continue;
            };
            let exact_same = kept[canon_idx].user_id == cand.user_id
                && server_urls_equivalent(&kept[canon_idx].server_url, &cand.server_url);
            if exact_same {
                session_sid_updated |=
                    self.merge_exact_duplicate_account(&mut kept[canon_idx], cand);
                structure_changed = true;
                continue;
            }
            let (retired, sid_updated) =
                self.try_retire_duplicate_account(&mut kept[canon_idx], &cand);
            session_sid_updated |= sid_updated;
            if retired {
                structure_changed = true;
            } else {
                kept.push(cand);
            }
        }

        if structure_changed {
            self.sync.global.remembered_server_accounts = kept;
        }
        let pruned_sessions = self
            .prune_duplicate_cached_sessions(&self.sync.global.remembered_server_accounts.clone());
        structure_changed || session_sid_updated || pruned_sessions
    }

    pub fn set_server_url_preference(&mut self, raw_url: &str) -> Result<String, String> {
        let normalized = normalize_server_url(raw_url).map_err(|e| e.to_string())?;
        self.sync.global.server_url = normalized.clone();
        self.sync.global.server_configured = true;
        self.sync_persist_global_state();
        self.capture_active_web_delta_into_pending(true);
        Ok(normalized)
    }

    /// Updates the configured server URL and, when signed into a synced cloud account, cleanly
    /// rebinds the active account to the new address (for example when a self-hosted LAN/hotspot
    /// server changes IP) while preserving local notebooks, pending sync changes, custom storage
    /// locations, E2EE keystore entries, and Web IndexedDB state.
    pub fn rebind_active_account_server_url(
        &mut self,
        raw_url: &str,
        observed_server_id: Option<&str>,
    ) -> Result<RebindServerUrlOutcome, String> {
        let new_url = normalize_server_url(raw_url).map_err(|e| e.to_string())?;
        let clean_observed_sid = observed_server_id.and_then(sanitize_server_id);

        let Some(active) = self.sync.active_server_session.clone() else {
            let normalized = self.set_server_url_preference(&new_url)?;
            return Ok(RebindServerUrlOutcome {
                server_url: normalized,
                previous_server_url: None,
                rebound_active_account: false,
            });
        };

        let old_url = active.server_url.clone();
        let user_id = active.user.user_id.clone();
        let old_sid = self.known_server_id_for_account(&old_url, &user_id);

        if let (Some(cur_sid), Some(obs_sid)) = (old_sid.as_deref(), clean_observed_sid.as_deref())
            && cur_sid != obs_sid
        {
            return Err(
                "This URL belongs to a different Paper Craft Sync server. Sign out or add another account to switch servers."
                    .to_string(),
            );
        }

        let effective_sid = old_sid.clone().or_else(|| clean_observed_sid.clone());

        if server_urls_equivalent(&old_url, &new_url) {
            self.sync.global.server_url = new_url.clone();
            self.sync.global.server_configured = true;
            if let Some(ref sid) = effective_sid {
                self.propagate_server_id_to_sessions(&old_url, &user_id, Some(sid));
                for acct in &mut self.sync.global.remembered_server_accounts {
                    if acct.user_id == user_id
                        && server_urls_equivalent(&acct.server_url, &old_url)
                        && acct.server_id.is_none()
                    {
                        acct.server_id = Some(sid.clone());
                    }
                }
            }
            self.sync_persist_global_state();
            self.capture_active_web_delta_into_pending(true);
            return Ok(RebindServerUrlOutcome {
                server_url: new_url,
                previous_server_url: Some(old_url),
                rebound_active_account: false,
            });
        }

        if let (Some(eff_sid), Some(dst_sid)) = (
            effective_sid.as_deref(),
            self.known_server_id_for_account(&new_url, &user_id)
                .as_deref(),
        ) && eff_sid != dst_sid
        {
            return Err(
                "This URL belongs to a different Paper Craft Sync server. Sign out or add another account to switch servers."
                    .to_string(),
            );
        }

        if self.is_local_storage_locked() {
            return Err("Local storage is in read-only recovery mode.".to_string());
        }
        if self.library.write_frozen && !self.sync.cloud_e2ee_locked {
            return Err(
                "Wait until the current storage operation finishes before changing the server URL."
                    .to_string(),
            );
        }

        let owner = OwnerId::CloudUser(user_id.clone());
        let configured_loc =
            AccountDirectoryManager::configured_location(&self.sync.global, &owner, Some(&old_url));
        let target_dir_plan =
            self.plan_default_dir_rebind(&owner, &old_url, &new_url, &configured_loc)?;
        self.verify_rebind_destination_has_no_unsynced_changes(
            &owner,
            &new_url,
            &configured_loc,
            target_dir_plan.as_ref(),
        )?;

        if !self.sync.cloud_e2ee_locked {
            self.flush_active_workspace_checked_for_rebind()?;
        }

        if let Some((ref old_dir, ref new_dir)) = target_dir_plan {
            move_default_account_dir_for_rebind(old_dir, new_dir)?;
        }

        self.migrate_keystore_dek_for_rebind(
            old_sid.as_deref(),
            effective_sid.as_deref(),
            &old_url,
            &new_url,
            &user_id,
        );

        let mut updated_session = active;
        updated_session.server_url = new_url.clone();
        updated_session.server_id = effective_sid;

        if configured_loc.is_custom() {
            self.sync.global.transfer_storage_binding(
                &owner,
                Some(&old_url),
                owner.clone(),
                Some(new_url.clone()),
            );
        } else {
            self.sync
                .global
                .remove_storage_binding(&owner, Some(&new_url));
        }
        let old_ws_key = workspace_session_key(&owner, Some(&old_url));
        let new_ws_key = workspace_session_key(&owner, Some(&new_url));
        if self
            .sync
            .local_session_store
            .transfer(&old_ws_key, &new_ws_key)
        {
            self.sync.local_session_dirty = true;
            let _ = self.persist_local_session_state();
        }

        self.sync.active_server_session = Some(updated_session.clone());
        self.sync.global.server_url = new_url.clone();
        self.sync.global.server_configured = true;
        if let ActiveWorkspaceTarget::Cloud {
            ref server_url,
            user_id: ref active_uid,
        } = self.sync.global.active_workspace
            && active_uid == &user_id
            && server_urls_equivalent(server_url, &old_url)
        {
            self.sync.global.active_workspace = ActiveWorkspaceTarget::Cloud {
                server_url: new_url.clone(),
                user_id: user_id.clone(),
            };
        }

        self.sync
            .global
            .remove_cached_server_session(&old_url, &user_id);
        self.sync
            .global
            .upsert_cached_server_session(updated_session.clone());

        let prev_last_used = self
            .sync
            .global
            .remembered_server_accounts
            .iter()
            .filter(|a| {
                a.user_id == user_id
                    && (server_urls_equivalent(&a.server_url, &old_url)
                        || server_urls_equivalent(&a.server_url, &new_url))
            })
            .map(|a| a.last_used_at_ms)
            .max()
            .unwrap_or(0);
        self.sync
            .global
            .remembered_server_accounts
            .retain(|a| !(a.user_id == user_id && server_urls_equivalent(&a.server_url, &old_url)));
        self.sync.global.remember_server_account(&updated_session);
        if let Some(entry) = self
            .sync
            .global
            .remembered_server_accounts
            .iter_mut()
            .find(|a| a.user_id == user_id && server_urls_equivalent(&a.server_url, &new_url))
        {
            entry.last_used_at_ms = entry.last_used_at_ms.max(prev_last_used);
        }

        self.sync.manifest.server_url = Some(new_url.clone());
        self.sync.sync_in_flight = false;
        self.sync.in_flight_slot_gens.clear();
        self.sync.in_flight_pushed_prefs = None;
        self.sync.network_probed_offline = false;
        self.sync.last_error = None;
        self.sync.connection = if self.sync.session_expired {
            SyncConnectionState::Error
        } else {
            SyncConnectionState::Synced
        };

        if !self.sync.cloud_e2ee_locked {
            if let Some((_, new_dir)) = target_dir_plan {
                let raw_repo: Arc<dyn LocalNotebookRepository> = Arc::new(
                    FsNotebookRepository::new(new_dir, StorageLocation::Default)
                        .with_disk_space_probe(self.sync.disk_space_probe.clone()),
                );
                let new_repo = self.wrap_repo_if_unlocked(raw_repo, &owner);
                self.rebind_active_repository_in_place(new_repo, &HashMap::new());
            } else {
                self.sync_persist_manifest();
            }
        }

        self.deduplicate_server_accounts();
        self.sync_persist_global_state();

        if self.sync.web_cache_enabled {
            self.rekey_web_cache_for_rebind(&old_url, &new_url, &user_id);
        }

        self.bump_revision();
        Ok(RebindServerUrlOutcome {
            server_url: new_url,
            previous_server_url: Some(old_url),
            rebound_active_account: true,
        })
    }

    fn known_server_id_for_account(&self, server_url: &str, user_id: &str) -> Option<String> {
        self.sync
            .active_server_session
            .as_ref()
            .filter(|s| {
                s.user.user_id == user_id && server_urls_equivalent(&s.server_url, server_url)
            })
            .and_then(|s| s.server_id.as_deref().and_then(sanitize_server_id))
            .or_else(|| {
                self.sync
                    .global
                    .cached_server_session(server_url, user_id)
                    .and_then(|s| s.server_id.as_deref().and_then(sanitize_server_id))
            })
            .or_else(|| {
                self.sync
                    .global
                    .remembered_server_accounts
                    .iter()
                    .find(|a| {
                        a.user_id == user_id && server_urls_equivalent(&a.server_url, server_url)
                    })
                    .and_then(|a| a.server_id.as_deref().and_then(sanitize_server_id))
            })
    }

    fn plan_default_dir_rebind(
        &self,
        owner: &OwnerId,
        old_url: &str,
        new_url: &str,
        configured_loc: &StorageLocation,
    ) -> Result<Option<(PathBuf, PathBuf)>, String> {
        if !configured_loc.is_default() {
            return Ok(None);
        }
        let Some(ref root) = self.sync.desktop_root else {
            return Ok(None);
        };
        let OwnerId::CloudUser(ref user_id) = *owner else {
            return Ok(None);
        };
        let old_dir = self
            .library
            .dir
            .as_ref()
            .filter(|dir| dir.starts_with(root) && dir.exists())
            .cloned()
            .unwrap_or_else(|| resolve_account_library_dir(root, old_url, user_id));
        let new_dir = account_library_dir_for_server(root, new_url, user_id);
        if old_dir == new_dir {
            return Ok(None);
        }
        if new_dir.exists() && !can_safely_delete_managed_dir(root, &new_dir) {
            return Err(format!(
                "Cannot switch this account to {new_url} because the destination cache folder is not managed by PaperCraft."
            ));
        }
        Ok(Some((old_dir, new_dir)))
    }

    fn verify_rebind_destination_has_no_unsynced_changes(
        &self,
        owner: &OwnerId,
        new_url: &str,
        configured_loc: &StorageLocation,
        target_dir_plan: Option<&(PathBuf, PathBuf)>,
    ) -> Result<(), String> {
        let OwnerId::CloudUser(ref user_id) = *owner else {
            return Ok(());
        };
        if self.sync.web_cache_enabled
            && self.server_account_pending_changes_count(new_url, user_id) > 0
        {
            return Err(format!(
                "Cannot switch this account to {new_url} because an existing local cache for that address still has unsynced changes."
            ));
        }

        if let Some((_, new_dir)) = target_dir_plan
            && new_dir.exists()
        {
            let outcome = if self.sync.cloud_e2ee_locked {
                papercraft_sync::load_manifest_checked(new_dir)
            } else {
                let raw_repo: Arc<dyn LocalNotebookRepository> = Arc::new(
                    FsNotebookRepository::new(new_dir.clone(), StorageLocation::Default)
                        .with_disk_space_probe(self.sync.disk_space_probe.clone()),
                );
                let repo = self.wrap_repo_if_unlocked(raw_repo, owner);
                load_manifest_checked_from_repo(repo.as_ref())
            };
            match outcome {
                StoreLoadOutcome::Missing => {}
                StoreLoadOutcome::Loaded(m) if m.pending_changes_count() == 0 => {}
                _ => {
                    return Err(format!(
                        "Cannot switch this account to {new_url} because an existing local cache for that address still has unsynced or unreadable data."
                    ));
                }
            }
        }

        if let Some(existing_dst_binding) =
            self.sync.global.storage_binding_for(owner, Some(new_url))
            && existing_dst_binding.location != *configured_loc
            && let Some(repo) = self.resolve_owner_repo_for_read(owner, Some(new_url), true)
        {
            let repo = self.wrap_repo_if_unlocked(repo, owner);
            match load_manifest_checked_from_repo(repo.as_ref()) {
                StoreLoadOutcome::Missing => {}
                StoreLoadOutcome::Loaded(m) if m.pending_changes_count() == 0 => {}
                _ => {
                    return Err(format!(
                        "Cannot switch this account to {new_url} because an existing storage folder for that address still has unsynced changes."
                    ));
                }
            }
        }

        Ok(())
    }

    fn flush_active_workspace_checked_for_rebind(&mut self) -> Result<(), String> {
        if !self.has_loaded_workspace() {
            return Ok(());
        }
        self.sync_active_notebook_slot();
        self.library.promote_view_dirty_to_dirty();
        self.sync_flush_dirty_flags_to_manifest();
        self.sync_reconcile_folders();
        if let Err(err) = self.save_library() {
            self.record_local_write_error(err.clone());
            return Err(format!(
                "Could not save local notebooks before updating server URL: {err}"
            ));
        }
        if !self.library.storage_status.prefs_locked
            && let Err(err) = self.save_prefs()
        {
            self.record_local_write_error(err.clone());
            return Err(format!(
                "Could not save studio preferences before updating server URL: {err}"
            ));
        }
        if let Err(err) = self.persist_manifest_checked() {
            return Err(format!(
                "Could not save sync metadata before updating server URL: {err}"
            ));
        }
        self.clear_local_write_error();
        Ok(())
    }

    fn migrate_keystore_dek_for_rebind(
        &self,
        old_sid: Option<&str>,
        new_sid: Option<&str>,
        old_url: &str,
        new_url: &str,
        user_id: &str,
    ) {
        let old_ks_id = keystore_id_for_session(old_sid, old_url, user_id);
        let new_ks_id = keystore_id_for_session(new_sid, new_url, user_id);
        if old_ks_id == new_ks_id {
            return;
        }
        let Some(ref store) = self.sync.key_store else {
            return;
        };
        let active_dek = self
            .sync
            .active_key_ctx
            .as_ref()
            .filter(|ctx| ctx.account_id == user_id)
            .map(|ctx| ctx.dek().as_ref());
        let loaded_dek = if active_dek.is_none() {
            self.try_load_dek_for_account(old_sid, old_url, user_id)
        } else {
            None
        };
        if let Some(dek) = active_dek.or(loaded_dek.as_ref()) {
            match store.store_dek(&new_ks_id, dek) {
                Ok(()) => {
                    if let Err(err) = store.delete_dek(&old_ks_id) {
                        log::warn!(
                            "Could not remove previous keystore entry after server URL update: {err}"
                        );
                    }
                }
                Err(err) => {
                    log::warn!("Could not migrate OS keystore entry for updated server URL: {err}");
                }
            }
        }
    }

    fn rekey_web_cache_for_rebind(&mut self, old_url: &str, new_url: &str, user_id: &str) {
        let old_cache_key = cloud_account_cache_key(old_url, user_id);
        self.sync.web_cloud_bundles.remove(&old_cache_key);
        self.save_current_web_bundle();

        let old_ws_key = cloud_workspace_key(old_url, user_id);
        let new_ws_key = cloud_workspace_key(new_url, user_id);
        self.sync.web_tracker.workspaces.remove(&old_ws_key);
        self.sync
            .web_tracker
            .applied_revisions
            .workspaces
            .remove(&old_ws_key);
        self.sync.web_tracker.workspaces.remove(&new_ws_key);
        if old_ws_key != new_ws_key {
            let mut del = WebStorageDelta {
                urgent: true,
                ..Default::default()
            };
            del.delete_workspaces.insert(old_ws_key);
            self.sync.pending_web_delta.merge(del);
        }
        self.capture_active_web_delta_into_pending(true);
    }

    /// Removes the local shortcut, saved session, and ONLY the local cache on this device
    /// for `(server_url, user_id)` for privacy, keeping all server data intact.
    pub fn forget_server_account(
        &mut self,
        server_url: &str,
        user_id: &str,
    ) -> Result<bool, String> {
        if user_id.trim().is_empty() {
            return Err("server user_id must not be empty".to_string());
        }
        if self.is_local_storage_locked() {
            return Err("Local storage is in read-only recovery mode.".to_string());
        }
        let norm_url = normalize_server_url(server_url).map_err(|e| e.to_string())?;
        let clean_uid = user_id.trim().to_string();
        let was_active = self.sync.active_server_session.as_ref().is_some_and(|s| {
            s.user.user_id == clean_uid && server_urls_equivalent(&s.server_url, &norm_url)
        });
        let acct_owner = OwnerId::CloudUser(clean_uid.clone());
        let acct_loc = AccountDirectoryManager::configured_location(
            &self.sync.global,
            &acct_owner,
            Some(&norm_url),
        );
        let had_disk_cache = acct_loc.is_custom()
            || self.sync.desktop_root.as_ref().is_some_and(|root| {
                resolve_account_library_dir(root, &norm_url, &clean_uid).exists()
            });
        let web_key = cloud_account_cache_key(&norm_url, &clean_uid);
        let had_web_cache = self.sync.web_cloud_bundles.remove(&web_key).is_some();
        if self.sync.web_cache_enabled {
            let ws_key = cloud_workspace_key(&norm_url, &clean_uid);
            self.sync.web_tracker.workspaces.remove(&ws_key);
            self.sync
                .web_tracker
                .applied_revisions
                .workspaces
                .remove(&ws_key);
            let mut del = WebStorageDelta {
                urgent: true,
                ..Default::default()
            };
            del.delete_workspaces.insert(ws_key);
            self.sync.pending_web_delta.merge(del);
        }

        let removed_server_id = self
            .sync
            .global
            .cached_server_session(&norm_url, &clean_uid)
            .and_then(|s| s.server_id.clone())
            .or_else(|| {
                self.sync
                    .active_server_session
                    .as_ref()
                    .filter(|s| {
                        s.user.user_id == clean_uid
                            && server_urls_equivalent(&s.server_url, &norm_url)
                    })
                    .and_then(|s| s.server_id.clone())
            });
        let removed_shortcut = self
            .sync
            .global
            .forget_server_account(&norm_url, &clean_uid);
        let removed_binding = self
            .sync
            .global
            .remove_storage_binding(&acct_owner, Some(&norm_url));
        let acct_ws_key = workspace_session_key(&acct_owner, Some(&norm_url));
        if self.sync.local_session_store.remove(&acct_ws_key) {
            self.sync.local_session_dirty = true;
            let _ = self.persist_local_session_state();
        }
        if acct_loc.is_default()
            && let Some(ref root) = self.sync.desktop_root
        {
            let acct_dir = resolve_account_library_dir(root, &norm_url, &clean_uid);
            if acct_dir.exists()
                && can_safely_delete_account_dir(root, &norm_url, &clean_uid, &acct_dir)
                && can_safely_delete_managed_dir(root, &acct_dir)
            {
                let _ = fs::remove_dir_all(acct_dir);
            }
        }
        let any_removed =
            removed_shortcut || removed_binding.is_some() || had_disk_cache || had_web_cache;
        self.delete_dek_for_account(removed_server_id.as_deref(), &norm_url, &clean_uid);

        if was_active {
            self.clear_active_account_key_context(false);
            self.exit_active_cloud_workspace_to_local();
        } else {
            self.sync_persist_global_state();
            if any_removed {
                self.bump_revision();
            }
        }
        Ok(any_removed)
    }

    /// Creates a new isolated local profile stored exclusively on this device.
    pub fn create_local_profile(
        &mut self,
        nickname_raw: &str,
        switch_now: bool,
    ) -> Result<LocalProfile, String> {
        if nickname_raw.trim().is_empty() {
            return Err("Please enter a nickname for the local account.".to_string());
        }
        let nickname = sanitize_profile_nickname(nickname_raw);
        let now = now_unix_ms();
        let was_uninitialized = self.sync.global.needs_initial_nickname;
        if was_uninitialized {
            self.remove_unconfirmed_local_placeholders();
        }
        let profile = LocalProfile {
            local_profile_id: Uuid::new_v4().to_string(),
            nickname,
            created_at_ms: now,
            last_used_at_ms: now,
        };
        self.sync.global.local_profiles.push(profile.clone());
        self.sync.global.needs_initial_nickname = false;
        self.sync_persist_global_state();
        if switch_now {
            self.switch_to_local_profile(&profile.local_profile_id)?;
        } else {
            self.bump_revision();
        }
        Ok(profile)
    }

    /// Renames an existing saved local profile without modifying its notebooks or ID.
    pub fn rename_local_profile(
        &mut self,
        profile_id: &str,
        nickname_raw: &str,
    ) -> Result<(), String> {
        if nickname_raw.trim().is_empty() {
            return Err("Nickname must not be empty.".to_string());
        }
        if self.sync.global.needs_initial_nickname {
            return Err("local profile not found".to_string());
        }
        let Some(prof) = self
            .sync
            .global
            .local_profiles
            .iter_mut()
            .find(|p| p.local_profile_id == profile_id)
        else {
            return Err("local profile not found".to_string());
        };
        prof.nickname = sanitize_profile_nickname(nickname_raw);
        self.sync_persist_global_state();
        self.bump_revision();
        Ok(())
    }

    /// Deletes a local profile from this device (allowed anytime while in a cloud session, or while
    /// at least one other local profile remains when viewing locally).
    pub fn delete_local_profile(&mut self, profile_id: &str) -> Result<(), String> {
        if self.is_local_storage_locked() {
            return Err("Local storage is in read-only recovery mode.".to_string());
        }
        if self.sync.global.needs_initial_nickname {
            return Err("local profile not found".to_string());
        }
        if !self.is_viewing_cloud() && self.sync.global.local_profiles.len() <= 1 {
            return Err("at least one local profile must stay on this device".to_string());
        }
        let Some(pos) = self
            .sync
            .global
            .local_profiles
            .iter()
            .position(|p| p.local_profile_id == profile_id)
        else {
            return Err("local profile not found".to_string());
        };
        let was_active_local =
            !self.is_viewing_cloud() && self.sync.global.active_local_profile_id == profile_id;
        self.sync.global.local_profiles.remove(pos);
        self.remove_local_profile_disk_and_web_data(profile_id);
        if self.sync.global.local_profiles.is_empty() {
            self.sync.global.active_local_profile_id.clear();
            self.sync.global.needs_initial_nickname = true;
        } else if self.sync.global.active_local_profile_id == profile_id {
            self.sync.global.active_local_profile_id = self
                .sync
                .global
                .local_profiles
                .first()
                .map(|p| p.local_profile_id.clone())
                .unwrap_or_default();
        }
        self.sync_persist_global_state();
        if was_active_local && !self.sync.global.local_profiles.is_empty() {
            let fallback_id = self.sync.global.active_local_profile_id.clone();
            self.load_local_profile_workspace(&fallback_id);
        } else {
            self.bump_revision();
        }
        Ok(())
    }

    /// Switches into a saved local profile on this device, flushing active local or Offline-First
    /// cloud changes to disk without deleting any cached cloud account workspace.
    pub fn switch_to_local_profile(&mut self, profile_id: &str) -> Result<(), String> {
        if self.sync.global.needs_initial_nickname {
            return Err("local profile not found".to_string());
        }
        if !self
            .sync
            .global
            .local_profiles
            .iter()
            .any(|p| p.local_profile_id == profile_id)
        {
            return Err("local profile not found".to_string());
        }
        self.flush_active_workspace_to_storage();
        self.sync.active_server_session = None;
        self.sync.active_key_ctx = None;
        self.sync.cloud_e2ee_locked = false;
        self.sync.cloud_e2ee_key_bundle = None;
        self.sync.last_error = None;
        self.sync.last_conflict_notice = None;
        self.sync.sync_in_flight = false;
        self.sync.network_probed_offline = false;
        self.sync.session_expired = false;
        self.sync.in_flight_slot_gens.clear();
        self.clear_dirty_clocks();
        self.sync.global.active_workspace = ActiveWorkspaceTarget::Local;

        if let Some(prof) = self
            .sync
            .global
            .local_profiles
            .iter_mut()
            .find(|p| p.local_profile_id == profile_id)
        {
            prof.last_used_at_ms = now_unix_ms();
        }
        self.sync.global.active_local_profile_id = profile_id.to_string();
        self.sync_persist_global_state();
        self.load_local_profile_workspace(profile_id);
        Ok(())
    }

    /// Switches into an already cached Offline-First server account without requiring internet
    /// or re-entering a password. Fails if that account has no cached session on this device.
    pub fn switch_to_cached_server_account(
        &mut self,
        server_url: &str,
        user_id: &str,
    ) -> Result<(), String> {
        let norm_url = normalize_server_url(server_url).map_err(|e| e.to_string())?;
        let clean_uid = user_id.trim();
        let Some(cached) = self
            .sync
            .global
            .cached_server_session(&norm_url, clean_uid)
            .cloned()
        else {
            return Err(
                "This server account is not cached on this device. Sign in while online first."
                    .to_string(),
            );
        };

        if !self.is_viewing_cloud() && self.sync.global.needs_initial_nickname {
            self.remove_unconfirmed_local_placeholders();
        } else {
            self.flush_active_workspace_to_storage();
        }

        self.sync.global.server_url = cached.server_url.clone();
        self.sync.global.server_configured = true;
        self.sync.global.remember_server_account(&cached);
        self.sync.global.active_workspace = ActiveWorkspaceTarget::Cloud {
            server_url: cached.server_url.clone(),
            user_id: cached.user.user_id.clone(),
        };
        self.sync_persist_global_state();

        let is_e2ee_active =
            cached.user.e2ee_state == papercraft_sync_protocol::E2eeAccountState::Active;
        let encrypted_on_disk = self.sync.desktop_root.as_ref().is_some_and(|root| {
            let owner = OwnerId::CloudUser(cached.user.user_id.clone());
            Self::resolve_owner_repository_with_adapters(
                root,
                &self.sync.global,
                &owner,
                Some(&cached.server_url),
                &self.sync.disk_space_probe,
                &self.sync.repository_factory,
            )
            .is_ok_and(|r| crate::e2ee::repo_has_encrypted_data(r.as_ref()))
        });
        if is_e2ee_active || encrypted_on_disk {
            let mut next = Self::default();
            next.notebooks.clear();
            let mut blank = Document::default();
            blank.sync_active_to_pages();
            next.doc = Arc::new(blank);
            next.library.write_frozen = true;
            next.sync.desktop_root = self.sync.desktop_root.clone();
            next.sync.desktop_lock = self.sync.desktop_lock.clone();
            next.sync.lock_released_for_handoff = self.sync.lock_released_for_handoff;
            next.sync.root_storage_locked = self.sync.root_storage_locked;
            next.sync.root_lock_reason = self.sync.root_lock_reason.clone();
            next.sync.local_session_store = self.sync.local_session_store.clone();
            next.sync.local_session_file_locked = self.sync.local_session_file_locked;
            next.sync.local_session_dirty = self.sync.local_session_dirty;
            next.sync.disk_space_probe = self.sync.disk_space_probe.clone();
            next.sync.repository_factory = self.sync.repository_factory.clone();
            next.sync.key_store = self.sync.key_store.clone();
            next.sync.web_cache_enabled = self.sync.web_cache_enabled;
            next.sync.web_local_bundles = self.sync.web_local_bundles.clone();
            next.sync.web_cloud_bundles = self.sync.web_cloud_bundles.clone();
            next.sync.web_tracker = self.sync.web_tracker.clone();
            next.sync.pending_web_delta = self.sync.pending_web_delta.clone();
            next.sync.global = self.sync.global.clone();
            next.sync.track_manifest = true;
            next.sync.active_server_session = Some(cached);
            next.sync.connection = SyncConnectionState::Offline;
            next.sync.network_probed_offline = self.sync.network_probed_offline;
            next.sync.cloud_e2ee_locked = true;
            *self = next;
            let _ = self.try_auto_unlock_active_cloud_account();
            self.bump_revision();
            return Ok(());
        }

        let mut next = self.init_cloud_session_from_storage(&cached);
        next.sync.active_server_session = Some(cached);
        next.sync.connection = SyncConnectionState::Offline;
        next.sync.network_probed_offline = self.sync.network_probed_offline;
        next.sync.sync_in_flight = false;
        next.sync.session_expired = false;
        next.sync.last_error = None;
        next.sync.last_conflict_notice = None;
        *self = next;
        self.save_current_web_bundle();
        self.bump_revision();
        Ok(())
    }

    /// Enters an authenticated server account workspace in Offline-First mode, persisting its
    /// notebooks, folders, preferences, and pending queue in dedicated per-account local storage.
    pub fn enter_online_server_session(
        &mut self,
        auth: ActiveAccountSession,
        initial_pull: SyncPullResponse,
    ) {
        self.enter_online_server_session_inner(auth, initial_pull, None, false);
    }

    /// Enters an authenticated server account workspace with an optional already-unlocked
    /// [`papercraft_sync::AccountKeyContext`], mounting the encrypted repository immediately so
    /// `initial_pull` is applied cleanly on first sign-in or password recovery without locking.
    pub fn enter_online_server_session_with_key(
        &mut self,
        auth: ActiveAccountSession,
        initial_pull: SyncPullResponse,
        key_ctx: Option<papercraft_sync::AccountKeyContext>,
        persist_to_keystore: bool,
    ) {
        self.enter_online_server_session_inner(auth, initial_pull, key_ctx, persist_to_keystore);
    }

    fn enter_online_server_session_inner(
        &mut self,
        mut auth: ActiveAccountSession,
        initial_pull: SyncPullResponse,
        provided_key_ctx: Option<papercraft_sync::AccountKeyContext>,
        persist_to_keystore: bool,
    ) {
        auth.server_url =
            normalize_server_url(&auth.server_url).unwrap_or_else(|_| auth.server_url.clone());
        if !self.is_viewing_cloud() {
            if self.sync.global.needs_initial_nickname {
                self.remove_unconfirmed_local_placeholders();
            } else if let Some(OwnerId::LocalProfile(ref cur_pid)) = self.sync.manifest.owner_id
                && self
                    .sync
                    .global
                    .local_profiles
                    .iter()
                    .any(|p| p.local_profile_id == *cur_pid)
            {
                self.flush_active_workspace_to_storage();
            }
        } else {
            self.flush_active_workspace_to_storage();
        }

        if initial_pull.e2ee_state == papercraft_sync_protocol::E2eeAccountState::Active {
            auth.user.e2ee_state = papercraft_sync_protocol::E2eeAccountState::Active;
        }
        if initial_pull.encryption_mode.is_encrypted() {
            auth.user.encryption_mode = initial_pull.encryption_mode;
        }
        self.sync.global.server_url = auth.server_url.clone();
        self.sync.global.server_configured = true;
        self.sync.global.device_name = auth.device_name.clone();
        self.sync.global.remember_server_account(&auth);
        self.sync.global.upsert_cached_server_session(auth.clone());
        self.sync.global.active_workspace = ActiveWorkspaceTarget::Cloud {
            server_url: auth.server_url.clone(),
            user_id: auth.user.user_id.clone(),
        };
        self.sync_persist_global_state();

        if let Some(ctx) = provided_key_ctx
            && ctx.account_id == auth.user.user_id
        {
            if persist_to_keystore {
                self.store_dek_for_account(
                    auth.server_id.as_deref(),
                    &auth.server_url,
                    &auth.user.user_id,
                    ctx.dek(),
                );
            }
            self.sync.active_key_ctx = Some(ctx);
            self.sync.cloud_e2ee_locked = false;
        } else if self
            .sync
            .active_key_ctx
            .as_ref()
            .is_none_or(|ctx| ctx.account_id != auth.user.user_id)
            && let Some(dek) = self.try_load_dek_for_account(
                auth.server_id.as_deref(),
                &auth.server_url,
                &auth.user.user_id,
            )
        {
            let epoch = initial_pull
                .e2ee_key_bundle
                .as_ref()
                .or(self.sync.cloud_e2ee_key_bundle.as_ref())
                .map_or(1, |b| b.key_epoch);
            self.sync.active_key_ctx = Some(papercraft_sync::AccountKeyContext::new(
                auth.user.user_id.clone(),
                epoch,
                Arc::new(dek),
            ));
            self.sync.cloud_e2ee_locked = false;
        }

        let has_matching_key = self
            .sync
            .active_key_ctx
            .as_ref()
            .is_some_and(|ctx| ctx.account_id == auth.user.user_id);
        let encrypted_on_disk = self.sync.desktop_root.as_ref().is_some_and(|root| {
            let owner = OwnerId::CloudUser(auth.user.user_id.clone());
            Self::resolve_owner_repository_with_adapters(
                root,
                &self.sync.global,
                &owner,
                Some(&auth.server_url),
                &self.sync.disk_space_probe,
                &self.sync.repository_factory,
            )
            .is_ok_and(|r| crate::e2ee::repo_has_encrypted_data(r.as_ref()))
        });
        let must_lock = !has_matching_key
            && (auth.user.e2ee_state == papercraft_sync_protocol::E2eeAccountState::Active
                || initial_pull.e2ee_state == papercraft_sync_protocol::E2eeAccountState::Active
                || encrypted_on_disk);
        if must_lock {
            let bundle = initial_pull
                .e2ee_key_bundle
                .clone()
                .or_else(|| self.sync.cloud_e2ee_key_bundle.clone());
            let mut next = Self::default();
            next.notebooks.clear();
            let mut blank = Document::default();
            blank.sync_active_to_pages();
            next.doc = Arc::new(blank);
            next.library.write_frozen = true;
            next.sync.desktop_root = self.sync.desktop_root.clone();
            next.sync.desktop_lock = self.sync.desktop_lock.clone();
            next.sync.lock_released_for_handoff = self.sync.lock_released_for_handoff;
            next.sync.root_storage_locked = self.sync.root_storage_locked;
            next.sync.root_lock_reason = self.sync.root_lock_reason.clone();
            next.sync.local_session_store = self.sync.local_session_store.clone();
            next.sync.local_session_file_locked = self.sync.local_session_file_locked;
            next.sync.local_session_dirty = self.sync.local_session_dirty;
            next.sync.disk_space_probe = self.sync.disk_space_probe.clone();
            next.sync.repository_factory = self.sync.repository_factory.clone();
            next.sync.key_store = self.sync.key_store.clone();
            next.sync.web_cache_enabled = self.sync.web_cache_enabled;
            next.sync.web_local_bundles = self.sync.web_local_bundles.clone();
            next.sync.web_cloud_bundles = self.sync.web_cloud_bundles.clone();
            next.sync.web_tracker = self.sync.web_tracker.clone();
            next.sync.pending_web_delta = self.sync.pending_web_delta.clone();
            next.sync.global = self.sync.global.clone();
            next.sync.track_manifest = true;
            next.sync.active_server_session = Some(auth);
            next.sync.connection = SyncConnectionState::Offline;
            next.sync.cloud_e2ee_locked = true;
            next.sync.cloud_e2ee_key_bundle = bundle;
            *self = next;
            let _ = self.try_auto_unlock_active_cloud_account();
            self.bump_revision();
            return;
        }

        let mut next = self.init_cloud_session_from_storage(&auth);
        if let Some(bundle) = initial_pull.e2ee_key_bundle.clone() {
            next.sync.cloud_e2ee_key_bundle = Some(bundle);
        }
        let was_empty = next.notebooks.is_empty() && next.sync.manifest.last_server_cursor == 0;
        let had_saved_active =
            !sanitize_notebook_id(&next.sync.manifest.active_notebook_id).is_empty();
        let outcome = outcome_from_full_pull(initial_pull, None);
        if next.sync.manifest.notebooks.is_empty()
            && next.sync.manifest.last_server_cursor == 0
            && next.notebooks.is_empty()
        {
            if let Some(ref rp) = outcome.updated_prefs
                && let Some(ref raw_p) = rp.prefs
            {
                let clean_rp = raw_p.sanitized();
                next.sync.manifest.record_remote_prefs(&clean_rp);
                next.apply_remote_prefs_preserving_folders_with_policy(&clean_rp, true);
                next.sync.manifest.prefs_version = rp.version;
                next.sync.manifest.prefs_hash = rp.content_hash.clone();
            } else {
                next.prefs = UserStudioConfig::default();
                next.apply_pen_size_preferences();
            }
        }

        next.sync.active_server_session = Some(auth);
        next.sync.connection = SyncConnectionState::Synced;
        next.sync.network_probed_offline = false;
        next.sync.sync_in_flight = false;
        next.sync.session_expired = false;
        next.sync.last_error = None;
        next.sync.last_conflict_notice = None;

        let _ = next.apply_sync_outcome(outcome);
        if !next.notebooks.is_empty() {
            next.restore_active_notebook_from_manifest(was_empty && !had_saved_active);
        }
        next.history.clear();
        next.flush_active_workspace_to_storage();
        if next.deduplicate_server_accounts() {
            next.sync_persist_global_state();
            next.capture_active_web_delta_into_pending(true);
        }

        *self = next;
        self.bump_revision();
    }

    fn init_cloud_session_from_storage(&self, auth: &ActiveAccountSession) -> Self {
        let keep_root = self.sync.desktop_root.clone();
        let keep_lock = self.sync.desktop_lock.clone();
        let keep_handoff = self.sync.lock_released_for_handoff;
        let keep_root_locked = self.sync.root_storage_locked;
        let keep_root_reason = self.sync.root_lock_reason.clone();
        let keep_local_session = self.sync.local_session_store.clone();
        let keep_local_session_locked = self.sync.local_session_file_locked;
        let keep_local_session_dirty = self.sync.local_session_dirty;
        let keep_disk_probe = self.sync.disk_space_probe.clone();
        let keep_repo_factory = self.sync.repository_factory.clone();
        let keep_key_store = self.sync.key_store.clone();
        let keep_key_ctx = self
            .sync
            .active_key_ctx
            .clone()
            .filter(|ctx| ctx.account_id == auth.user.user_id);
        let keep_key_bundle = if keep_key_ctx.is_some() {
            self.sync.cloud_e2ee_key_bundle.clone()
        } else {
            None
        };
        let keep_web_enabled = self.sync.web_cache_enabled;
        let keep_web_locals = self.sync.web_local_bundles.clone();
        let keep_web_clouds = self.sync.web_cloud_bundles.clone();
        let keep_web_tracker = self.sync.web_tracker.clone();
        let keep_web_delta = self.sync.pending_web_delta.clone();
        let keep_global = self.sync.global.clone();
        let uid = auth.user.user_id.clone();
        let owner = OwnerId::CloudUser(uid.clone());

        if let Some(ref root) = keep_root {
            let (mut next, is_placeholder, manifest_outcome) = if let Some(ref ctx) = keep_key_ctx
                && let Ok(raw_repo) = Self::resolve_owner_repository_with_adapters(
                    root,
                    &keep_global,
                    &owner,
                    Some(&auth.server_url),
                    &keep_disk_probe,
                    &keep_repo_factory,
                ) {
                let repo: Arc<dyn LocalNotebookRepository> = if crate::e2ee::repo_has_encrypted_data(
                    raw_repo.as_ref(),
                ) || auth.user.e2ee_state
                    == papercraft_sync_protocol::E2eeAccountState::Active
                {
                    if !keep_root_locked
                        && let Err(err) = papercraft_sync::encrypt_unencrypted_legacy_files_in_place(
                            raw_repo.as_ref(),
                            ctx,
                        )
                    {
                        log::warn!(
                            "Could not encrypt leftover unencrypted account files on load: {err}"
                        );
                    }
                    Arc::new(papercraft_sync::EncryptedNotebookRepository::new(
                        raw_repo,
                        ctx.clone(),
                    ))
                } else {
                    raw_repo
                };
                Self::open_desktop_workspace_repo(repo, keep_root_locked, keep_root_reason.clone())
            } else {
                Self::open_desktop_workspace_for_owner(
                    root,
                    &keep_global,
                    &owner,
                    Some(&auth.server_url),
                    &keep_disk_probe,
                    &keep_repo_factory,
                    keep_root_locked,
                    keep_root_reason.clone(),
                )
            };
            next.sync.desktop_root = Some(root.clone());
            next.sync.desktop_lock = keep_lock;
            next.sync.lock_released_for_handoff = keep_handoff;
            next.sync.root_storage_locked = keep_root_locked;
            next.sync.root_lock_reason = keep_root_reason;
            next.sync.local_session_store = keep_local_session;
            next.sync.local_session_file_locked = keep_local_session_locked;
            next.sync.local_session_dirty = keep_local_session_dirty;
            next.sync.disk_space_probe = keep_disk_probe;
            next.sync.repository_factory = keep_repo_factory;
            next.sync.key_store = keep_key_store;
            next.sync.active_key_ctx = keep_key_ctx;
            next.sync.cloud_e2ee_key_bundle = keep_key_bundle;
            next.sync.web_cache_enabled = keep_web_enabled;
            next.sync.web_local_bundles = keep_web_locals;
            next.sync.web_cloud_bundles = keep_web_clouds;
            next.sync.web_tracker = keep_web_tracker;
            next.sync.pending_web_delta = keep_web_delta;
            next.sync.global = keep_global;
            next.sync.track_manifest = true;
            next.sync.active_server_session = Some(auth.clone());
            next.sync_init_from_loaded_manifest(is_placeholder, owner, manifest_outcome);
            return next;
        }

        if keep_web_enabled {
            let key = cloud_account_cache_key(&auth.server_url, &uid);
            let mut next = if let Some(bundle) = keep_web_clouds.get(&key) {
                restore_web_bundle(bundle)
            } else {
                let mut empty = Self {
                    notebooks: Vec::new(),
                    active_notebook: 0,
                    trashed_notebooks: Vec::new(),
                    library: LibraryState::default(),
                    ..Default::default()
                };
                let mut blank = Document::default();
                blank.sync_active_to_pages();
                empty.doc = Arc::new(blank);
                empty.sync.slot_ids.clear();
                empty.sync.slot_dirty_hash.clear();
                empty.sync.slot_edit_gen.clear();
                empty.sync.slot_placeholder_blank.clear();
                empty
            };
            next.sync.desktop_root = None;
            next.sync.key_store = keep_key_store;
            next.sync.active_key_ctx = keep_key_ctx;
            next.sync.cloud_e2ee_key_bundle = keep_key_bundle;
            next.sync.web_cache_enabled = true;
            next.sync.web_local_bundles = keep_web_locals;
            next.sync.web_cloud_bundles = keep_web_clouds;
            next.sync.web_tracker = keep_web_tracker;
            next.sync.pending_web_delta = keep_web_delta;
            next.sync.global = keep_global;
            next.sync.track_manifest = true;
            next.sync.manifest.owner_id = Some(owner);
            next.backfill_legacy_synced_prefs_if_needed();
            next.sync_reconcile_slots();
            return next;
        }

        let mut next = Self {
            notebooks: Vec::new(),
            active_notebook: 0,
            trashed_notebooks: Vec::new(),
            library: LibraryState::default(),
            ..Default::default()
        };
        let mut blank = Document::default();
        blank.sync_active_to_pages();
        next.doc = Arc::new(blank);
        next.sync.global = keep_global;
        next.sync.key_store = keep_key_store;
        next.sync.active_key_ctx = keep_key_ctx;
        next.sync.cloud_e2ee_key_bundle = keep_key_bundle;
        next.sync.track_manifest = true;
        next.sync.manifest.owner_id = Some(owner);
        next.sync.slot_ids.clear();
        next.sync.slot_dirty_hash.clear();
        next.sync.slot_edit_gen.clear();
        next.sync.slot_placeholder_blank.clear();
        next
    }

    /// Signs out from the active server session after flushing local cache changes to disk,
    /// clearing the cached auth token while keeping local accounts selectable.
    /// Returns `true` if one or more saved local accounts exist on this device.
    pub fn sign_out_from_server_session(&mut self) -> bool {
        if let Some(acct) = self.sync.active_server_session.clone() {
            self.flush_active_workspace_to_storage();
            self.delete_dek_for_account(
                acct.server_id.as_deref(),
                &acct.server_url,
                &acct.user.user_id,
            );
            self.sync
                .global
                .remove_cached_server_session(&acct.server_url, &acct.user.user_id);
        }
        self.exit_active_cloud_workspace_to_local()
    }

    fn exit_active_cloud_workspace_to_local(&mut self) -> bool {
        self.sync.active_server_session = None;
        self.sync.sync_in_flight = false;
        self.sync.session_expired = false;
        self.sync.in_flight_slot_gens.clear();
        self.sync.last_error = None;
        self.sync.last_conflict_notice = None;
        self.clear_dirty_clocks();
        self.sync.prefs_dirty_pending = false;
        self.sync.in_flight_pushed_prefs = None;
        self.sync.connection = SyncConnectionState::SignedOut;
        self.sync.global.active_workspace = ActiveWorkspaceTarget::Local;

        let keep_root = self.sync.desktop_root.clone();
        let keep_lock = self.sync.desktop_lock.clone();
        let keep_handoff = self.sync.lock_released_for_handoff;
        let keep_root_locked = self.sync.root_storage_locked;
        let keep_root_reason = self.sync.root_lock_reason.clone();
        let keep_local_session = self.sync.local_session_store.clone();
        let keep_local_session_locked = self.sync.local_session_file_locked;
        let keep_local_session_dirty = self.sync.local_session_dirty;
        let keep_disk_probe = self.sync.disk_space_probe.clone();
        let keep_repo_factory = self.sync.repository_factory.clone();
        let keep_key_store = self.sync.key_store.clone();
        let keep_web_enabled = self.sync.web_cache_enabled;
        let keep_web_bundles = self.sync.web_local_bundles.clone();
        let keep_web_clouds = self.sync.web_cloud_bundles.clone();
        let keep_web_tracker = std::mem::take(&mut self.sync.web_tracker);
        let keep_web_delta = std::mem::take(&mut self.sync.pending_web_delta);
        let mut keep_global = self.sync.global.clone();
        if keep_global.local_profiles.is_empty() {
            keep_global.needs_initial_nickname = true;
        }
        let has_locals = keep_global.has_saved_local_accounts();

        let mut next = Self::default();
        next.notebooks.clear();
        next.library = LibraryState::default();
        if keep_root_locked {
            next.library.storage_status.active = true;
            next.library.storage_status.storage_locked = true;
            next.library.storage_status.lock_reason = keep_root_reason.clone();
        }
        let mut blank = Document::default();
        blank.sync_active_to_pages();
        next.doc = Arc::new(blank);
        next.sync.desktop_root = keep_root;
        next.sync.desktop_lock = keep_lock;
        next.sync.lock_released_for_handoff = keep_handoff;
        next.sync.root_storage_locked = keep_root_locked;
        next.sync.root_lock_reason = keep_root_reason;
        next.sync.local_session_store = keep_local_session;
        next.sync.local_session_file_locked = keep_local_session_locked;
        next.sync.local_session_dirty = keep_local_session_dirty;
        next.sync.disk_space_probe = keep_disk_probe;
        next.sync.repository_factory = keep_repo_factory;
        next.sync.key_store = keep_key_store;
        next.sync.active_key_ctx = None;
        next.sync.cloud_e2ee_locked = false;
        next.sync.cloud_e2ee_key_bundle = None;
        next.sync.web_cache_enabled = keep_web_enabled;
        next.sync.web_local_bundles = keep_web_bundles;
        next.sync.web_cloud_bundles = keep_web_clouds;
        next.sync.web_tracker = keep_web_tracker;
        next.sync.pending_web_delta = keep_web_delta;
        next.sync.global = keep_global;
        next.sync.track_manifest = true;
        next.sync.slot_ids.clear();
        next.sync.slot_dirty_hash.clear();
        next.sync.slot_edit_gen.clear();
        next.sync.in_flight_slot_gens.clear();
        next.sync.slot_placeholder_blank.clear();
        next.sync.connection = SyncConnectionState::SignedOut;

        *self = next;
        self.sync_persist_global_state();
        self.capture_active_web_delta_into_pending(true);
        self.bump_revision();
        has_locals
    }

    /// Captures all notebooks, folders, and studio preferences from `source_profile_id` for
    /// atomic upload when converting a local account to a cloud account (does NOT delete local data).
    pub fn prepare_local_account_conversion_batch(
        &mut self,
        source_profile_id: &str,
    ) -> Result<(String, SyncBatch), String> {
        if self.sync.global.needs_initial_nickname {
            return Err("Local account not found on this device.".to_string());
        }
        let Some(profile) = self
            .sync
            .global
            .local_profiles
            .iter()
            .find(|p| p.local_profile_id == source_profile_id)
            .cloned()
        else {
            return Err("Local account not found on this device.".to_string());
        };

        if !self.is_viewing_cloud()
            && self
                .active_local_profile()
                .is_some_and(|p| p.local_profile_id == source_profile_id)
        {
            self.flush_active_workspace_to_storage();
        }

        let captured = self.read_local_profile_payload(source_profile_id);
        let now = now_unix_ms();
        let mut local_docs = Vec::with_capacity(captured.docs.len());
        for mut doc in captured.docs {
            doc.id = sanitize_notebook_id(&doc.id);
            if doc.id.is_empty() {
                doc.id = Uuid::new_v4().to_string();
            }
            if doc.created_at_ms == 0 {
                doc.created_at_ms = now;
            }
            if doc.updated_at_ms == 0 {
                doc.updated_at_ms = doc.created_at_ms.max(now);
            }
            if doc.meta_updated_at_ms == 0 {
                doc.meta_updated_at_ms = doc.updated_at_ms;
            }
            doc.sync_active_to_pages();
            let id = doc.id.clone();
            local_docs.push(LocalNotebookSnapshot {
                notebook_id: id,
                base_version: 0,
                cloud_dirty: true,
                // Computed asynchronously on the sync worker thread to keep UI responsiveness intact.
                content_hash: String::new(),
                doc,
                merge_base: DocumentMergeBase::default(),
            });
        }

        let clean_prefs = self.build_syncable_prefs_for(&captured.prefs, &SyncManifest::default());
        let clean_local_folders = captured.prefs.sanitized();
        let folder_paths = sanitize_library_folders(&clean_local_folders.library_folders);
        let folder_changes: Vec<LocalFolderChange> = folder_paths
            .into_iter()
            .map(|path| LocalFolderChange {
                folder_id: Uuid::new_v4().to_string(),
                base_version: 0,
                color_hex: clean_local_folders.folder_color(&path).map(Color::to_hex),
                path,
                deleted: false,
                updated_at_ms: now,
                deleted_at_ms: None,
                encrypted_payload_b64: None,
                ciphertext_sha256: None,
            })
            .collect();

        let prefs_push = Some(LocalPrefsPush {
            base_version: 0,
            content_hash: canonical_prefs_hash(&clean_prefs),
            prefs: Some(clean_prefs),
            encrypted_prefs_b64: None,
            ciphertext_sha256: None,
        });

        Ok((
            profile.nickname,
            SyncBatch {
                client_cursor: 0,
                device_name: self.sync.global.device_name.clone(),
                local_docs,
                tombstones: Vec::new(),
                folder_changes,
                prefs_push,
                session_state_push: None,
                force_overwrite: true,
            },
        ))
    }

    /// Finalizes local-to-cloud conversion after the initial server upload succeeds: migrates the
    /// local notebooks, folders, trash, and preferences into the new cloud account's persistent
    /// Offline-First local cache (keeping all data on this device for offline access) and enters
    /// the converted server account session.
    pub fn complete_local_account_conversion(
        &mut self,
        source_profile_id: &str,
        auth: ActiveAccountSession,
        initial_pull: SyncPullResponse,
    ) {
        let defer_local_encryption = self.sync.desktop_root.is_some()
            && (auth.user.e2ee_state == papercraft_sync_protocol::E2eeAccountState::Active
                || initial_pull.e2ee_state == papercraft_sync_protocol::E2eeAccountState::Active);
        self.complete_local_account_conversion_with_key(
            source_profile_id,
            auth,
            initial_pull,
            None,
            defer_local_encryption,
        );
    }

    /// Finalizes local-to-cloud conversion with explicit encryption handoff control.
    ///
    /// When `defer_local_encryption` is `true` (Desktop/Android), the newly moved/bound folder
    /// still holds unencrypted local files until the blocking encryption overlay runs in place,
    /// so the session opens the raw folder cleanly in `Upgrading` state first without mounting
    /// `EncryptedNotebookRepository` over plaintext files.
    pub fn complete_local_account_conversion_with_key(
        &mut self,
        source_profile_id: &str,
        mut auth: ActiveAccountSession,
        mut initial_pull: SyncPullResponse,
        key_ctx: Option<papercraft_sync::AccountKeyContext>,
        defer_local_encryption: bool,
    ) {
        auth.server_url =
            normalize_server_url(&auth.server_url).unwrap_or_else(|_| auth.server_url.clone());
        let is_active_local = !self.is_viewing_cloud()
            && self
                .active_local_profile()
                .is_some_and(|p| p.local_profile_id == source_profile_id);
        if is_active_local {
            self.flush_active_workspace_to_storage();
        }

        let src_owner = OwnerId::LocalProfile(source_profile_id.to_string());
        let dst_owner = OwnerId::CloudUser(auth.user.user_id.clone());
        let src_loc =
            AccountDirectoryManager::configured_location(&self.sync.global, &src_owner, None);
        let dst_existing_loc = AccountDirectoryManager::configured_location(
            &self.sync.global,
            &dst_owner,
            Some(&auth.server_url),
        );

        if src_loc.is_custom() {
            // Preserve the configured custom folder binding in-place without moving or
            // duplicating `.pcraft` files on disk.
            if !dst_existing_loc.is_custom() || dst_existing_loc == src_loc {
                self.sync.global.transfer_storage_binding(
                    &src_owner,
                    None,
                    dst_owner.clone(),
                    Some(auth.server_url.clone()),
                );
                if !self.is_local_storage_locked()
                    && let Some(repo) =
                        self.resolve_owner_repo_for_read(&dst_owner, Some(&auth.server_url), false)
                {
                    let mut manifest = match load_manifest_checked_from_repo(repo.as_ref()) {
                        StoreLoadOutcome::Loaded(m) => m,
                        _ => SyncManifest::default(),
                    };
                    manifest.reassign_owner(dst_owner.clone(), false);
                    manifest.server_url = Some(auth.server_url.clone());
                    manifest.last_server_cursor = 0;
                    manifest.tombstones.clear();
                    let _ = save_manifest_to_repo(repo.as_ref(), &manifest);
                }
            } else {
                self.sync.global.remove_storage_binding(&src_owner, None);
            }
        } else {
            self.sync.global.remove_storage_binding(&src_owner, None);
            if !self.is_local_storage_locked()
                && let Some(ref root) = self.sync.desktop_root
            {
                let src_dir = profile_library_dir(root, source_profile_id);
                let dst_dir = AccountDirectoryManager::default_cloud_dir_for_conversion(
                    root,
                    &auth.server_url,
                    &auth.user.user_id,
                );
                if src_dir.exists()
                    && let Err(err) = migrate_local_profile_dir_to_cloud_account(&src_dir, &dst_dir)
                {
                    log::warn!("Profile migration left source directory intact: {err}");
                }
            }
        }
        let src_ws_key = workspace_session_key(&src_owner, None);
        let dst_ws_key = workspace_session_key(&dst_owner, Some(&auth.server_url));
        if self
            .sync
            .local_session_store
            .transfer(&src_ws_key, &dst_ws_key)
        {
            self.sync.local_session_dirty = true;
            let _ = self.persist_local_session_state();
        }
        if self.sync.web_cache_enabled
            && let Some(mut bundle) = self.sync.web_local_bundles.remove(source_profile_id)
        {
            bundle
                .manifest
                .reassign_owner(OwnerId::CloudUser(auth.user.user_id.clone()), false);
            let key = cloud_account_cache_key(&auth.server_url, &auth.user.user_id);
            self.sync.web_cloud_bundles.insert(key, bundle);
        }
        if self.sync.web_cache_enabled {
            let old_ws_key = local_workspace_key(source_profile_id);
            self.sync.web_tracker.workspaces.remove(&old_ws_key);
            self.sync
                .web_tracker
                .applied_revisions
                .workspaces
                .remove(&old_ws_key);
            let mut del = WebStorageDelta {
                urgent: true,
                ..Default::default()
            };
            del.delete_workspaces.insert(old_ws_key);
            self.sync.pending_web_delta.merge(del);
        }

        if let Some(pos) = self
            .sync
            .global
            .local_profiles
            .iter()
            .position(|p| p.local_profile_id == source_profile_id)
        {
            self.sync.global.local_profiles.remove(pos);
        }
        if self.sync.global.active_local_profile_id == source_profile_id {
            self.sync.global.active_local_profile_id = self
                .sync
                .global
                .local_profiles
                .first()
                .map(|p| p.local_profile_id.clone())
                .unwrap_or_default();
        }
        if self.sync.global.local_profiles.is_empty() {
            self.sync.global.active_local_profile_id.clear();
            self.sync.global.needs_initial_nickname = true;
        }
        if is_active_local {
            self.sync.manifest.owner_id = None;
        }
        if defer_local_encryption {
            if auth.user.e2ee_state == papercraft_sync_protocol::E2eeAccountState::Active {
                auth.user.e2ee_state = papercraft_sync_protocol::E2eeAccountState::Upgrading;
            }
            if initial_pull.e2ee_state == papercraft_sync_protocol::E2eeAccountState::Active {
                initial_pull.e2ee_state = papercraft_sync_protocol::E2eeAccountState::Upgrading;
            }
            self.enter_online_server_session_inner(auth, initial_pull, None, false);
        } else {
            self.enter_online_server_session_with_key(auth, initial_pull, key_ctx, true);
        }
    }

    /// Returns the number of notebooks stored in a saved local profile on this device.
    pub fn local_profile_notebook_count(&self, profile_id: &str) -> usize {
        if self.sync.global.needs_initial_nickname
            || !self
                .sync
                .global
                .local_profiles
                .iter()
                .any(|p| p.local_profile_id == profile_id)
        {
            return 0;
        }
        self.count_local_profile_notebooks(profile_id)
    }

    fn count_local_profile_notebooks(&self, profile_id: &str) -> usize {
        if !self.is_viewing_cloud()
            && self
                .active_local_profile()
                .is_some_and(|p| p.local_profile_id == profile_id)
        {
            return count_non_placeholder_slots(
                self.notebooks.len(),
                &self.sync.slot_placeholder_blank,
            );
        }
        if self.sync.desktop_root.is_some() {
            let owner = OwnerId::LocalProfile(profile_id.to_string());
            if let Some(repo) = self.resolve_owner_repo_for_read(&owner, None, true) {
                return Self::count_notebook_files_in_repo(repo.as_ref());
            }
            return 0;
        }
        if self.sync.web_cache_enabled
            && let Some(bundle) = self.sync.web_local_bundles.get(profile_id)
        {
            return count_non_placeholder_slots(
                bundle.notebooks.len(),
                &bundle.slot_placeholder_blank,
            );
        }
        0
    }

    /// Flushes active workspace documents, preferences, and sync manifests for clean app shutdown.
    pub fn flush_for_exit(&mut self) {
        self.flush_active_workspace_to_storage();
    }

    pub(crate) fn sync_flush_dirty_flags_to_manifest(&mut self) {
        self.sync_active_notebook_slot();
        if !self.sync.track_manifest {
            return;
        }
        self.sync_reconcile_slots();
        let count = self.notebooks.len();
        self.ensure_sync_vec_lens(count);
        for idx in 0..count {
            if self.sync.slot_placeholder_blank[idx] {
                continue;
            }
            if self.sync.slot_dirty_hash[idx]
                && let Some(id) = self
                    .sync
                    .slot_ids
                    .get(idx)
                    .filter(|id| !id.is_empty())
                    .cloned()
            {
                self.sync.manifest.mark_notebook_dirty(&id, "");
            }
        }
        if self.sync.prefs_dirty_pending {
            let syncable = self.build_syncable_prefs();
            let hash = canonical_prefs_hash(&syncable);
            self.sync.manifest.mark_prefs_dirty(&hash);
            if self.sync.in_flight_pushed_prefs.is_none() {
                self.sync.prefs_dirty_pending = false;
            }
        }
    }

    fn flush_active_workspace_to_storage(&mut self) {
        if self.has_loaded_workspace() {
            self.library.promote_view_dirty_to_dirty();
            self.sync_flush_dirty_flags_to_manifest();
            self.sync_reconcile_folders();
            if !self.is_local_storage_locked() {
                let mut err_msg: Option<String> = None;
                if let Err(err) = self.save_library() {
                    err_msg = Some(err);
                }
                if !self.library.storage_status.prefs_locked
                    && let Err(err) = self.save_prefs()
                {
                    err_msg.get_or_insert(err);
                }
                if let Err(err) = self.persist_manifest_checked() {
                    err_msg.get_or_insert(err);
                }
                if let Some(err) = err_msg {
                    self.record_local_write_error(err);
                } else {
                    self.clear_local_write_error();
                }
            }
            self.save_current_web_bundle();
        }
        let _ = self.persist_local_session_state();
        self.capture_active_web_delta_into_pending(true);
    }

    fn load_local_profile_workspace(&mut self, profile_id: &str) {
        let owner = OwnerId::LocalProfile(profile_id.to_string());
        if let Some(root) = self.sync.desktop_root.clone() {
            let keep_lock = self.sync.desktop_lock.clone();
            let keep_handoff = self.sync.lock_released_for_handoff;
            let keep_root_locked = self.sync.root_storage_locked;
            let keep_root_reason = self.sync.root_lock_reason.clone();
            let keep_local_session = self.sync.local_session_store.clone();
            let keep_local_session_locked = self.sync.local_session_file_locked;
            let keep_local_session_dirty = self.sync.local_session_dirty;
            let keep_disk_probe = self.sync.disk_space_probe.clone();
            let keep_repo_factory = self.sync.repository_factory.clone();
            let keep_key_store = self.sync.key_store.clone();
            let keep_global = self.sync.global.clone();
            let keep_web_enabled = self.sync.web_cache_enabled;
            let keep_web_locals = self.sync.web_local_bundles.clone();
            let keep_web_clouds = self.sync.web_cloud_bundles.clone();
            let keep_web_tracker = std::mem::take(&mut self.sync.web_tracker);
            let keep_web_delta = std::mem::take(&mut self.sync.pending_web_delta);
            let (next_session, is_placeholder, manifest_outcome) =
                Self::open_desktop_workspace_for_owner(
                    &root,
                    &keep_global,
                    &owner,
                    None,
                    &keep_disk_probe,
                    &keep_repo_factory,
                    keep_root_locked,
                    keep_root_reason.clone(),
                );
            *self = next_session;
            self.sync.desktop_root = Some(root);
            self.sync.desktop_lock = keep_lock;
            self.sync.lock_released_for_handoff = keep_handoff;
            self.sync.root_storage_locked = keep_root_locked;
            self.sync.root_lock_reason = keep_root_reason;
            self.sync.local_session_store = keep_local_session;
            self.sync.local_session_file_locked = keep_local_session_locked;
            self.sync.local_session_dirty = keep_local_session_dirty;
            self.sync.disk_space_probe = keep_disk_probe;
            self.sync.repository_factory = keep_repo_factory;
            self.sync.key_store = keep_key_store;
            self.sync.active_key_ctx = None;
            self.sync.cloud_e2ee_locked = false;
            self.sync.cloud_e2ee_key_bundle = None;
            self.sync.web_cache_enabled = keep_web_enabled;
            self.sync.web_local_bundles = keep_web_locals;
            self.sync.web_cloud_bundles = keep_web_clouds;
            self.sync.web_tracker = keep_web_tracker;
            self.sync.pending_web_delta = keep_web_delta;
            self.sync.track_manifest = true;
            self.sync.global = keep_global;
            self.sync.active_server_session = None;
            self.sync.connection = SyncConnectionState::SignedOut;
            self.sync_init_from_loaded_manifest(is_placeholder, owner, manifest_outcome);
            self.bump_revision();
            return;
        }
        if self.sync.web_cache_enabled {
            let bundle = self
                .sync
                .web_local_bundles
                .get(profile_id)
                .cloned()
                .unwrap_or_else(starter_web_bundle);
            let mut next = restore_web_bundle(&bundle);
            next.sync.global = self.sync.global.clone();
            next.sync.key_store = self.sync.key_store.clone();
            next.sync.active_key_ctx = None;
            next.sync.cloud_e2ee_locked = false;
            next.sync.cloud_e2ee_key_bundle = None;
            next.sync.active_server_session = None;
            next.sync.web_cache_enabled = true;
            next.sync.track_manifest = true;
            next.sync.web_local_bundles = self.sync.web_local_bundles.clone();
            next.sync.web_cloud_bundles = self.sync.web_cloud_bundles.clone();
            next.sync.web_tracker = std::mem::take(&mut self.sync.web_tracker);
            next.sync.pending_web_delta = std::mem::take(&mut self.sync.pending_web_delta);
            next.sync.connection = SyncConnectionState::SignedOut;
            next.sync.manifest.owner_id = Some(owner);
            *self = next;
            self.sync_reconcile_slots();
            self.bump_revision();
            return;
        }
        self.sync.active_server_session = None;
        self.sync.manifest.owner_id = Some(owner);
        self.sync.connection = SyncConnectionState::SignedOut;
        self.bump_revision();
    }

    fn read_local_profile_payload(&mut self, source_profile_id: &str) -> CapturedProfileData {
        if !self.is_viewing_cloud()
            && self
                .active_local_profile()
                .is_some_and(|p| p.local_profile_id == source_profile_id)
        {
            self.sync_active_notebook_slot();
            self.sync_reconcile_slots();
            let docs = self
                .notebooks
                .iter()
                .enumerate()
                .filter(|(idx, _)| {
                    !self
                        .sync
                        .slot_placeholder_blank
                        .get(*idx)
                        .copied()
                        .unwrap_or(false)
                })
                .map(|(_, doc)| (**doc).clone())
                .collect();
            return CapturedProfileData {
                docs,
                prefs: self.prefs.clone(),
            };
        }

        let mut docs = Vec::new();
        let mut prefs = UserStudioConfig::default();

        if self.sync.desktop_root.is_some() {
            let owner = OwnerId::LocalProfile(source_profile_id.to_string());
            if let Some(repo) = self.resolve_owner_repo_for_read(&owner, None, false) {
                let (mut src_sess, is_placeholder) = Self::open_library_repo_with_lock(
                    repo,
                    LibraryInitMode::EmptyClean,
                    self.is_local_storage_locked(),
                    None,
                    0,
                    None,
                );
                if !is_placeholder {
                    src_sess.sync.track_manifest = true;
                    src_sess.sync_reconcile_slots();
                    if !self.is_local_storage_locked() {
                        let _ = src_sess.save_library();
                    }
                    docs = src_sess.notebooks.iter().map(|d| (**d).clone()).collect();
                }
                prefs = src_sess.prefs.clone();
            }
        } else if self.sync.web_cache_enabled
            && let Some(bundle) = self.sync.web_local_bundles.get_mut(source_profile_id)
        {
            for (idx, doc) in bundle.notebooks.iter_mut().enumerate() {
                if bundle
                    .slot_placeholder_blank
                    .get(idx)
                    .copied()
                    .unwrap_or(false)
                {
                    continue;
                }
                if doc.id.is_empty() {
                    doc.id = Uuid::new_v4().to_string();
                }
                if let Some(slot_id) = bundle.slot_ids.get_mut(idx)
                    && slot_id.is_empty()
                {
                    *slot_id = doc.id.clone();
                }
                docs.push(doc.clone());
            }
            prefs = bundle.prefs.clone();
        }

        CapturedProfileData { docs, prefs }
    }

    fn remove_local_profile_disk_and_web_data(&mut self, profile_id: &str) {
        self.sync.web_local_bundles.remove(profile_id);
        if self.sync.web_cache_enabled {
            let ws_key = local_workspace_key(profile_id);
            self.sync.web_tracker.workspaces.remove(&ws_key);
            self.sync
                .web_tracker
                .applied_revisions
                .workspaces
                .remove(&ws_key);
            let mut del = WebStorageDelta {
                urgent: true,
                ..Default::default()
            };
            del.delete_workspaces.insert(ws_key);
            self.sync.pending_web_delta.merge(del);
        }
        let owner = OwnerId::LocalProfile(profile_id.to_string());
        let loc = AccountDirectoryManager::configured_location(&self.sync.global, &owner, None);
        self.sync.global.remove_storage_binding(&owner, None);
        let prof_ws_key = workspace_session_key(&owner, None);
        if self.sync.local_session_store.remove(&prof_ws_key) {
            self.sync.local_session_dirty = true;
            let _ = self.persist_local_session_state();
        }
        if loc.is_default()
            && !self.is_local_storage_locked()
            && let Some(ref root) = self.sync.desktop_root
        {
            let dir = profile_library_dir(root, profile_id);
            if dir.exists() && can_safely_delete_managed_dir(root, &dir) {
                let _ = fs::remove_dir_all(dir);
            }
        }
    }

    fn remove_unconfirmed_local_placeholders(&mut self) {
        let ids: Vec<String> = self
            .sync
            .global
            .local_profiles
            .iter()
            .map(|p| p.local_profile_id.clone())
            .collect();
        self.sync.global.local_profiles.clear();
        self.sync.global.active_local_profile_id.clear();
        for pid in ids {
            self.remove_local_profile_disk_and_web_data(&pid);
        }
    }

    /// Captures a lock-free snapshot of dirty notebooks, folders, and tombstones for live server writes.
    pub fn prepare_sync_batch(&mut self) -> Option<SyncBatch> {
        let _ = self.sync.active_server_session.as_ref()?;
        self.sync_active_notebook_slot();
        self.sync_reconcile_slots();
        self.sync_reconcile_folders();

        let count = self.notebooks.len();
        self.ensure_sync_vec_lens(count);
        self.sync.in_flight_slot_gens.clear();

        let mut local_docs = Vec::new();
        for idx in 0..count {
            if self.sync.slot_placeholder_blank[idx] {
                continue;
            }
            let id = self.sync.slot_ids[idx].clone();
            let edit_gen = self.sync.slot_edit_gen[idx];
            if !id.is_empty() {
                self.sync.in_flight_slot_gens.insert(id.clone(), edit_gen);
            }
            let slot_dirty = self.sync.slot_dirty_hash[idx];
            let needs_check = slot_dirty
                || self
                    .sync
                    .manifest
                    .meta(&id)
                    .is_none_or(|m| m.cloud_dirty || m.server_version == 0);
            if !needs_check {
                continue;
            }

            let doc_arc = &self.notebooks[idx];
            if slot_dirty || self.sync.manifest.meta(&id).is_none() {
                self.sync.manifest.mark_notebook_dirty(&id, "");
                self.sync.slot_dirty_hash[idx] = false;
            }

            if let Some(meta) = self.sync.manifest.meta(&id)
                && (meta.cloud_dirty || meta.server_version == 0)
            {
                let merge_base = DocumentMergeBase {
                    page_hashes: meta.last_synced_page_hashes.clone(),
                    page_elements: meta.last_synced_page_element_hashes.clone(),
                    pending_push_hash: meta.pending_push_hash.clone(),
                    pending_push_page_hashes: meta.pending_push_page_hashes.clone(),
                    pending_push_page_elements: meta.pending_push_page_elements.clone(),
                };
                local_docs.push(LocalNotebookSnapshot {
                    notebook_id: id,
                    base_version: meta.server_version,
                    cloud_dirty: true,
                    // Defer expensive SHA-256 hashing of strokes and embedded assets to `papercraft-sync`.
                    content_hash: String::new(),
                    doc: (**doc_arc).clone(),
                    merge_base,
                });
            }
        }

        let folder_changes: Vec<LocalFolderChange> = self
            .sync
            .manifest
            .folders
            .iter()
            .filter(|f| f.cloud_dirty || f.server_version == 0 || f.deleted_at_ms.is_some())
            .map(|f| LocalFolderChange {
                folder_id: f.folder_id.clone(),
                base_version: f.server_version,
                path: f.path.clone(),
                color_hex: f.color_hex.clone(),
                deleted: f.deleted_at_ms.is_some(),
                updated_at_ms: f.updated_at_ms,
                deleted_at_ms: f.deleted_at_ms,
                encrypted_payload_b64: None,
                ciphertext_sha256: None,
            })
            .collect();

        if self.sync.prefs_dirty_pending {
            let syncable = self.build_syncable_prefs();
            let hash = canonical_prefs_hash(&syncable);
            self.sync.manifest.mark_prefs_dirty(&hash);
            if self.sync.in_flight_pushed_prefs.is_none() {
                self.sync.prefs_dirty_pending = false;
            }
        }

        let prefs_push = if self.sync.manifest.prefs_dirty {
            let syncable = self.build_syncable_prefs();
            let content_hash = canonical_prefs_hash(&syncable);
            let pushed_app = SyncedAppearancePrefs::from_prefs(&syncable);
            let pushed_tb = SyncedToolbarPrefs::from_prefs(&syncable);
            let pushed_ui_scale = UserStudioConfig::sanitize_ui_scale(syncable.ui_scale);
            self.sync.in_flight_pushed_prefs =
                Some((content_hash.clone(), pushed_app, pushed_tb, pushed_ui_scale));
            Some(LocalPrefsPush {
                base_version: self.sync.manifest.prefs_version,
                content_hash,
                prefs: Some(syncable),
                encrypted_prefs_b64: None,
                ciphertext_sha256: None,
            })
        } else {
            self.sync.in_flight_pushed_prefs = None;
            None
        };

        let session_state_push =
            if self.is_sync_session_state_enabled() && self.sync.manifest.session_state_dirty {
                let mut logical = self
                    .local_session_state()
                    .cloned()
                    .unwrap_or_else(|| LogicalSessionState {
                        last_notebook_id: None,
                        last_view: None,
                        updated_at_ms: now_unix_ms(),
                    })
                    .sanitized();
                if logical.updated_at_ms == 0 {
                    logical.updated_at_ms = now_unix_ms();
                }
                let content_hash = canonical_logical_session_hash(&logical);
                self.sync.in_flight_pushed_session_state_hash = Some(content_hash.clone());
                Some(LocalSessionStatePush {
                    base_version: self.sync.manifest.session_state_version,
                    content_hash,
                    state: Some(logical),
                    encrypted_state_b64: None,
                    ciphertext_sha256: None,
                })
            } else {
                self.sync.in_flight_pushed_session_state_hash = None;
                None
            };

        Some(SyncBatch {
            client_cursor: self.sync.manifest.last_server_cursor,
            device_name: self.sync.global.device_name.clone(),
            local_docs,
            tombstones: self.sync.manifest.tombstones.clone(),
            folder_changes,
            prefs_push,
            session_state_push,
            force_overwrite: false,
        })
    }

    /// Applies a completed server sync outcome onto the Offline-First cloud session and
    /// persists updates to disk / browser cache without ever discarding user work.
    pub fn apply_sync_outcome(&mut self, outcome: SyncCycleOutcome) -> Result<(), String> {
        if self.live_stroke.is_some() || self.live_eraser.is_some() {
            return Err("cannot apply server update during an active stroke".to_string());
        }
        if !self.is_viewing_cloud() {
            return Err("cannot apply server sync outcome while using a local profile".to_string());
        }
        let Some(active) = self.sync.active_server_session.as_ref() else {
            return Err("no active server session".to_string());
        };
        if active.user.user_id != outcome.server_user.user_id {
            return Err("ignored stale sync outcome for a different server account".to_string());
        }
        if let Some(ref refreshed) = outcome.refreshed_session {
            let norm_refreshed = normalize_server_url(&refreshed.server_url)
                .unwrap_or_else(|_| refreshed.server_url.clone());
            let norm_active = normalize_server_url(&active.server_url)
                .unwrap_or_else(|_| active.server_url.clone());
            if refreshed.user.user_id != active.user.user_id
                || !norm_refreshed.eq_ignore_ascii_case(&norm_active)
            {
                return Err(
                    "ignored stale refreshed session for a different server account".to_string(),
                );
            }
        }
        self.sync_active_notebook_slot();

        if let Some(mut refreshed) = outcome.refreshed_session {
            if refreshed.server_id.is_none() {
                refreshed.server_id = self
                    .sync
                    .active_server_session
                    .as_ref()
                    .and_then(|s| s.server_id.clone());
            }
            self.sync.global.server_url = refreshed.server_url.clone();
            self.sync.global.server_configured = true;
            self.sync.global.remember_server_account(&refreshed);
            self.sync
                .global
                .upsert_cached_server_session(refreshed.clone());
            self.sync.active_server_session = Some(refreshed);
            let deduped = self.deduplicate_server_accounts();
            self.sync_persist_global_state();
            if deduped {
                self.capture_active_web_delta_into_pending(true);
            }
        } else if let Some(sess) = self.sync.active_server_session.as_mut()
            && sess.user != outcome.server_user
        {
            sess.user = outcome.server_user.clone();
            let sess_clone = sess.clone();
            self.sync.global.remember_server_account(&sess_clone);
            self.sync.global.upsert_cached_server_session(sess_clone);
            let deduped = self.deduplicate_server_accounts();
            self.sync_persist_global_state();
            if deduped {
                self.capture_active_web_delta_into_pending(true);
            }
        }

        self.sync.manifest.last_server_cursor = self
            .sync
            .manifest
            .last_server_cursor
            .max(outcome.new_cursor);
        let rebased_changed = self.ack_accepted_uploads(
            &outcome.accepted_uploads,
            &outcome.accepted_page_hashes,
            &outcome.accepted_page_elements,
            &outcome.rebased_docs,
            &outcome.rebased_ancestors,
            outcome.synced_at_ms,
        );
        self.ack_accepted_folders(&outcome.accepted_folders);

        for deleted_id in &outcome.cleared_tombstones {
            self.sync.manifest.clear_tombstone(deleted_id);
        }

        let was_empty_before_pull = self.notebooks.is_empty();
        let had_saved_active =
            !sanitize_notebook_id(&self.sync.manifest.active_notebook_id).is_empty();
        let mut updated_any_doc = rebased_changed;
        for update in &outcome.downloaded_updates {
            if !update.deleted && self.apply_remote_upsert(update, outcome.synced_at_ms) {
                updated_any_doc = true;
            }
        }
        for update in &outcome.downloaded_updates {
            if update.deleted && self.resolve_notebook_conflict(update, outcome.synced_at_ms) {
                updated_any_doc = true;
            }
        }
        for conflict in &outcome.conflict_updates {
            if self.resolve_notebook_conflict(conflict, outcome.synced_at_ms) {
                updated_any_doc = true;
            }
        }
        self.sync.in_flight_slot_gens.clear();
        if self.apply_remote_folders(&outcome.downloaded_folders) {
            updated_any_doc = true;
        }
        if !self.notebooks.is_empty() {
            if was_empty_before_pull && !had_saved_active {
                self.restore_active_notebook_from_manifest(true);
            } else {
                self.sync_active_notebook_id();
            }
        }

        if self.reconcile_synced_prefs_outcome(
            outcome.ack_prefs.as_ref(),
            outcome.updated_prefs.as_ref(),
        ) {
            updated_any_doc = true;
        }
        if self.reconcile_synced_session_state_outcome(
            outcome.ack_session_state.as_ref(),
            outcome.updated_session_state.as_ref(),
        ) {
            updated_any_doc = true;
        }

        self.sync.manifest.last_sync_at_ms = Some(outcome.synced_at_ms);
        self.sync.network_probed_offline = false;
        self.sync.sync_in_flight = false;
        self.sync.session_expired = false;
        self.sync.connection = SyncConnectionState::Synced;
        self.sync.last_error = None;
        if self.compute_pending_changes_fast() == 0 {
            self.clear_dirty_clocks();
        } else {
            let now = now_unix_ms();
            self.sync.first_dirty_at_ms.get_or_insert(now);
            self.sync.last_dirty_at_ms.get_or_insert(now);
        }

        self.flush_active_workspace_to_storage();
        if updated_any_doc {
            self.bump_revision();
        }
        Ok(())
    }

    fn reconcile_synced_prefs_outcome(
        &mut self,
        ack_prefs: Option<&(u64, String)>,
        updated_prefs: Option<&papercraft_sync_protocol::RemotePrefsRecord>,
    ) -> bool {
        if let Some((ver, sent_hash)) = ack_prefs {
            if let Some((ref inflight_hash, ref pushed_app, ref pushed_tb, pushed_scale)) =
                self.sync.in_flight_pushed_prefs
                && inflight_hash == sent_hash
            {
                self.sync.manifest.synced_appearance = Some(pushed_app.clone());
                self.sync.manifest.synced_toolbar = Some(*pushed_tb);
                self.sync.manifest.synced_ui_scale =
                    Some(UserStudioConfig::sanitize_ui_scale(pushed_scale));
            } else {
                let syncable = self.build_syncable_prefs();
                if canonical_prefs_hash(&syncable) == *sent_hash {
                    self.sync.manifest.record_remote_prefs(&syncable);
                }
            }
            self.sync.in_flight_pushed_prefs = None;
            let cur_hash = canonical_prefs_hash(&self.build_syncable_prefs());
            self.sync.manifest.prefs_version = self.sync.manifest.prefs_version.max(*ver);
            self.sync.manifest.prefs_hash = sent_hash.clone();
            let still_dirty = cur_hash != *sent_hash;
            self.sync.manifest.prefs_dirty = still_dirty;
            self.sync.prefs_dirty_pending = still_dirty;
        } else {
            self.sync.in_flight_pushed_prefs = None;
        }

        let Some(rp) = updated_prefs else {
            return false;
        };
        let local_ver = self.sync.manifest.prefs_version;
        let is_newer_version = rp.version > local_ver;
        let is_initial_unhashed_match = ack_prefs.is_none()
            && rp.version > 0
            && rp.version == local_ver
            && self.sync.manifest.prefs_hash.is_empty();
        if !is_newer_version && !is_initial_unhashed_match {
            return false;
        }

        let Some(ref raw_p) = rp.prefs else {
            return false;
        };
        let clean_rp = raw_p.sanitized();
        self.sync.manifest.record_remote_prefs(&clean_rp);
        if !self.sync.manifest.prefs_dirty && !self.sync.prefs_dirty_pending {
            let prev_prefs = self.prefs.clone();
            self.apply_remote_prefs_preserving_folders_with_policy(&clean_rp, false);
            self.sync.manifest.prefs_version = rp.version;
            self.sync.manifest.prefs_hash = rp.content_hash.clone();
            self.sync.manifest.prefs_dirty = false;
            return self.prefs != prev_prefs;
        }
        if !is_newer_version {
            return false;
        }

        let syncable_before = self.build_syncable_prefs();
        if !self.sync.prefs_dirty_pending
            && local_ver == 0
            && prefs_matches_default_ignoring_uncustomized_toolbar(&syncable_before)
        {
            self.apply_remote_prefs_preserving_folders_with_policy(&clean_rp, false);
            self.sync.manifest.prefs_version = rp.version;
            self.sync.manifest.prefs_hash = rp.content_hash.clone();
            self.sync.manifest.prefs_dirty = false;
        } else {
            let prev_sizes = self.prefs.pen_sizes;
            let prev_smoothings = self.prefs.pen_smoothings.clone();
            let mut incoming_filtered = clean_rp;
            self.preserve_disabled_sync_prefs(&mut incoming_filtered);
            merge_studio_prefs(&mut self.prefs, incoming_filtered, false);
            self.apply_changed_pen_size_preferences(&prev_sizes, &prev_smoothings);
            let cur_hash = canonical_prefs_hash(&self.build_syncable_prefs());
            self.sync.manifest.prefs_version = rp.version;
            self.sync.manifest.prefs_hash = rp.content_hash.clone();
            let still_dirty = cur_hash != rp.content_hash;
            self.sync.manifest.prefs_dirty = still_dirty;
            self.sync.prefs_dirty_pending = still_dirty;
        }
        true
    }

    fn reconcile_synced_session_state_outcome(
        &mut self,
        ack_session_state: Option<&(u64, String)>,
        updated_session_state: Option<&RemoteSessionStateRecord>,
    ) -> bool {
        // Hard toggle boundary: when `Sync session state` is Off on this device, never
        // adopt remote session state or mutate device-local startup state.
        if !self.is_sync_session_state_enabled() {
            self.sync.in_flight_pushed_session_state_hash = None;
            self.sync.manifest.session_state_dirty = false;
            return false;
        }

        if let Some((ver, sent_hash)) = ack_session_state {
            self.sync.in_flight_pushed_session_state_hash = None;
            let current_state = self
                .local_session_state()
                .cloned()
                .unwrap_or_default()
                .sanitized();
            let cur_hash = canonical_logical_session_hash(&current_state);
            self.sync.manifest.session_state_version =
                self.sync.manifest.session_state_version.max(*ver);
            self.sync.manifest.session_state_hash = sent_hash.clone();
            self.sync.manifest.session_state_dirty = cur_hash != *sent_hash;
        } else {
            self.sync.in_flight_pushed_session_state_hash = None;
        }

        let Some(rs) = updated_session_state else {
            return false;
        };
        let local_ver = self.sync.manifest.session_state_version;
        let is_newer_version = rs.version > local_ver;
        let is_initial_unhashed_match = ack_session_state.is_none()
            && rs.version > 0
            && rs.version == local_ver
            && self.sync.manifest.session_state_hash.is_empty();
        if !is_newer_version && !is_initial_unhashed_match {
            return false;
        }
        let Some(ref raw_remote) = rs.state else {
            return false;
        };
        let clean_remote = raw_remote.sanitized();
        let remote_hash = canonical_logical_session_hash(&clean_remote);

        if self.sync.manifest.session_state_dirty {
            let local_state = self
                .local_session_state()
                .cloned()
                .unwrap_or_default()
                .sanitized();
            let local_ts = local_state.updated_at_ms;
            let remote_ts = clean_remote.updated_at_ms.max(rs.updated_at_ms);
            if !local_state.is_empty() && local_ts > remote_ts {
                self.sync.manifest.session_state_version = rs.version;
                self.sync.manifest.session_state_hash = remote_hash;
                let local_hash = canonical_logical_session_hash(&local_state);
                self.sync.manifest.session_state_dirty =
                    local_hash != self.sync.manifest.session_state_hash;
                return false;
            }
        }

        self.sync.manifest.session_state_version = rs.version;
        self.sync.manifest.session_state_hash = remote_hash.clone();
        self.sync.manifest.session_state_dirty = false;

        let Some(ws_key) = self.active_local_session_workspace_key() else {
            return false;
        };
        let prev_hash = self
            .sync
            .local_session_store
            .get(&ws_key)
            .map(canonical_logical_session_hash);
        let store_changed = self
            .sync
            .local_session_store
            .set(&ws_key, clean_remote.clone());
        if store_changed {
            self.sync.local_session_dirty = true;
            let _ = self.persist_local_session_state();
        }

        if prev_hash.as_deref() != Some(remote_hash.as_str())
            && let Some(ref target_id) = clean_remote.last_notebook_id
            && let Some(idx) = self.notebooks.iter().position(|d| d.id == *target_id)
        {
            let raw_view = clean_remote
                .last_view
                .clone()
                .unwrap_or_default()
                .sanitized();
            let max_page = self.notebooks[idx].page_count().saturating_sub(1);
            let clamped_page = raw_view.page_index.min(max_page);
            let view = NotebookViewPosition::new(clamped_page, raw_view.zoom, raw_view.pan);
            self.sync.pending_remote_session_restore =
                Some(StartupRestoreOutcome::ReopenNotebook {
                    notebook_index: idx,
                    notebook_id: target_id.clone(),
                    view,
                });
            return true;
        }
        store_changed
    }

    pub(crate) fn sync_mark_slot_dirty(&mut self, index: usize) {
        if !self.sync.track_manifest {
            return;
        }
        self.ensure_sync_vec_lens(self.notebooks.len());
        if index < self.sync.slot_dirty_hash.len() {
            self.sync.slot_dirty_hash[index] = true;
            self.sync.slot_edit_gen[index] = self.sync.slot_edit_gen[index].wrapping_add(1);
            self.sync.slot_placeholder_blank[index] = false;
            // Adaptive trailing debounce: defer push while strokes/edits continue interactively.
            self.note_dirty_clock_at(now_unix_ms());
        }
    }

    pub(crate) fn sync_mark_prefs_dirty(&mut self) {
        if !self.sync.track_manifest {
            return;
        }
        let syncable = self.build_syncable_prefs();
        let hash = canonical_prefs_hash(&syncable);
        self.sync.manifest.mark_prefs_dirty(&hash);
        if self.sync.manifest.prefs_dirty || self.sync.in_flight_pushed_prefs.is_some() {
            self.sync.prefs_dirty_pending = true;
            self.note_dirty_clock_at(now_unix_ms());
        } else {
            self.sync.prefs_dirty_pending = false;
        }
        self.sync_reconcile_folders();
        self.sync_persist_manifest();
    }

    pub(crate) fn sync_before_remove_slot(&mut self, index: usize) {
        if !self.sync.track_manifest {
            return;
        }
        self.ensure_sync_vec_lens(self.notebooks.len());
        if index < self.sync.slot_ids.len() {
            let id = self.sync.slot_ids.remove(index);
            if !id.is_empty() {
                self.sync.in_flight_slot_gens.remove(&id);
                self.sync.manifest.record_local_delete(&id, now_unix_ms());
                self.note_dirty_clock_at(now_unix_ms());
            }
        }
        if index < self.sync.slot_dirty_hash.len() {
            self.sync.slot_dirty_hash.remove(index);
        }
        if index < self.sync.slot_edit_gen.len() {
            self.sync.slot_edit_gen.remove(index);
        }
        if index < self.sync.slot_placeholder_blank.len() {
            self.sync.slot_placeholder_blank.remove(index);
        }
        self.sync_persist_manifest();
    }

    pub(crate) fn sync_restore_notebook_slot(&mut self, index: usize, notebook_id: &str) {
        if !self.sync.track_manifest {
            return;
        }
        let clean_id = sanitize_notebook_id(notebook_id);
        let id = if clean_id.is_empty() {
            Uuid::new_v4().to_string()
        } else {
            clean_id
        };
        let restored_base_version = self
            .sync
            .manifest
            .tombstones
            .iter()
            .find(|t| t.notebook_id == id)
            .map_or(0, |t| t.base_version);
        self.sync.manifest.clear_tombstone(&id);
        self.ensure_sync_vec_lens(self.notebooks.len());
        if index < self.sync.slot_ids.len() {
            self.sync.slot_ids[index] = id.clone();
            self.sync.slot_dirty_hash[index] = true;
            self.sync.slot_edit_gen[index] = self.sync.slot_edit_gen[index].wrapping_add(1);
            self.sync.slot_placeholder_blank[index] = false;
        }
        if index < self.notebooks.len() {
            self.sync.manifest.mark_notebook_dirty(&id, "");
            if restored_base_version > 0
                && let Some(meta) = self
                    .sync
                    .manifest
                    .notebooks
                    .iter_mut()
                    .find(|m| m.notebook_id == id)
            {
                meta.server_version = restored_base_version;
                meta.last_synced_hash.clear();
            }
        }
        self.note_dirty_clock_at(now_unix_ms());
        self.sync_persist_manifest();
    }

    pub(crate) fn sync_active_notebook_id(&mut self) {
        if !self.sync.track_manifest || self.is_active_storage_custom() {
            return;
        }
        let next_id = self
            .notebooks
            .get(self.active_notebook)
            .map(|d| d.id.as_str())
            .unwrap_or_default();
        if next_id.is_empty() {
            self.sync.manifest.active_notebook_id.clear();
        } else if self.sync.manifest.active_notebook_id != next_id {
            self.sync.manifest.active_notebook_id = next_id.to_string();
        }
    }

    /// Selects the active notebook from `manifest.active_notebook_id` if present,
    /// optionally falling back to the most recently modified notebook.
    pub(crate) fn restore_active_notebook_from_manifest(&mut self, fallback_to_most_recent: bool) {
        if self.notebooks.is_empty() {
            self.active_notebook = 0;
            return;
        }
        let saved_id = sanitize_notebook_id(&self.sync.manifest.active_notebook_id);
        let target_idx = if !saved_id.is_empty() {
            self.notebooks.iter().position(|d| d.id == saved_id)
        } else {
            None
        };
        let chosen = target_idx.unwrap_or_else(|| {
            if fallback_to_most_recent {
                most_recent_notebook_index(&self.notebooks)
            } else {
                self.active_notebook
                    .min(self.notebooks.len().saturating_sub(1))
            }
        });
        if chosen != self.active_notebook || self.doc.id != self.notebooks[chosen].id {
            self.active_notebook = chosen;
            self.doc = Arc::clone(&self.notebooks[chosen]);
            self.history.clear();
        }
        self.sync_active_notebook_id();
    }

    pub(crate) fn sync_reconcile_slots(&mut self) {
        if !self.sync.track_manifest {
            return;
        }
        let count = self.notebooks.len();
        let mut changed = self.sync.slot_ids.len() != count;
        self.ensure_sync_vec_lens(count);

        for idx in 0..count {
            if self.sync.slot_placeholder_blank[idx] {
                continue;
            }
            let file_name = self.library.slot_files.get(idx).and_then(slot_file_name);
            let embedded_id = sanitize_notebook_id(&self.notebooks[idx].id);
            if self.sync.slot_ids[idx].is_empty() || !embedded_id.is_empty() {
                let id = if !embedded_id.is_empty() {
                    embedded_id
                } else {
                    let resolved = file_name
                        .as_deref()
                        .and_then(|name| self.sync.manifest.id_for_local_file(name))
                        .map(str::to_string)
                        .unwrap_or_else(|| Uuid::new_v4().to_string());
                    let mut updated_doc = (*self.notebooks[idx]).clone();
                    updated_doc.id = resolved.clone();
                    let arc = Arc::new(updated_doc);
                    self.notebooks[idx] = Arc::clone(&arc);
                    if idx == self.active_notebook {
                        self.doc = arc;
                    }
                    self.library.mark_dirty(idx, count);
                    resolved
                };
                if self.sync.slot_ids[idx] != id {
                    self.sync.slot_ids[idx] = id.clone();
                    changed = true;
                }
                if self.sync.manifest.meta(&id).is_none() {
                    self.sync.slot_edit_gen[idx] = self.sync.slot_edit_gen[idx].wrapping_add(1);
                    self.sync.manifest.mark_notebook_dirty(&id, "");
                    self.note_dirty_clock_at(now_unix_ms());
                    changed = true;
                }
                if let Some(name) = file_name.as_deref() {
                    let bound = self
                        .sync
                        .manifest
                        .meta(&id)
                        .and_then(|m| m.local_file.as_deref());
                    if bound != Some(name) {
                        self.sync.manifest.bind_local_file(&id, name);
                        changed = true;
                    }
                }
            } else if let Some(name) = file_name.as_deref() {
                let id = &self.sync.slot_ids[idx];
                let bound = self
                    .sync
                    .manifest
                    .meta(id)
                    .and_then(|m| m.local_file.as_deref());
                if bound != Some(name) {
                    self.sync.manifest.bind_local_file(id, name);
                    changed = true;
                }
            }
        }

        if changed {
            self.sync_persist_manifest();
        }
    }

    pub(crate) fn sync_init_from_loaded_manifest(
        &mut self,
        is_placeholder: bool,
        owner: OwnerId,
        manifest_outcome: StoreLoadOutcome<SyncManifest>,
    ) {
        if !self.library.is_active() {
            return;
        }
        self.sync.manifest = match manifest_outcome {
            StoreLoadOutcome::Loaded(m) => m,
            StoreLoadOutcome::Missing => SyncManifest::default(),
            StoreLoadOutcome::Corrupt(_)
            | StoreLoadOutcome::NewerSchema { .. }
            | StoreLoadOutcome::Encrypted { .. } => SyncManifest::default(),
        };
        if !owner.is_cloud()
            && self
                .sync
                .manifest
                .owner_id
                .as_ref()
                .is_some_and(|existing| existing != &owner)
        {
            self.sync.manifest.reassign_owner(owner.clone(), true);
            self.sync.manifest.server_url = None;
            self.sync.manifest.last_server_cursor = 0;
            self.sync.manifest.tombstones.clear();
            self.sync.manifest.prefs_version = 0;
            self.sync.manifest.prefs_hash.clear();
            self.sync.manifest.prefs_dirty = false;
            for nb in &mut self.sync.manifest.notebooks {
                nb.server_version = 0;
                nb.cloud_dirty = false;
                nb.status = EntitySyncStatus::LocalOnly;
            }
            for folder in &mut self.sync.manifest.folders {
                folder.server_version = 0;
                folder.cloud_dirty = false;
                folder.deleted_at_ms = None;
                folder.status = EntitySyncStatus::LocalOnly;
            }
        }
        self.sync.manifest.owner_id = Some(owner);
        if !self.is_local_storage_locked()
            && let Some(ref acct) = self.sync.active_server_session
            && self.sync.manifest.server_url.as_deref() != Some(acct.server_url.as_str())
        {
            self.sync.manifest.server_url = Some(acct.server_url.clone());
        }
        let merged_wall = self
            .library
            .trash_last_wall_ms
            .max(self.sync.manifest.last_trash_wall_ms);
        self.library.trash_last_wall_ms = merged_wall;
        self.sync.manifest.last_trash_wall_ms = merged_wall;
        let count = self.notebooks.len();
        self.sync.slot_ids = vec![String::new(); count];
        self.sync.slot_dirty_hash = vec![false; count];
        self.sync.slot_edit_gen = vec![0; count];
        self.sync.in_flight_slot_gens.clear();
        self.sync.in_flight_pushed_prefs = None;
        self.sync.slot_placeholder_blank = vec![is_placeholder && count == 1; count];
        self.sync.prefs_dirty_pending = false;
        self.clear_dirty_clocks();
        self.backfill_legacy_synced_prefs_if_needed();

        if !is_placeholder {
            self.sync_reconcile_slots();
            self.restore_active_notebook_from_manifest(false);
            self.sync_reconcile_folders();
            for idx in 0..count {
                let id = self.sync.slot_ids[idx].clone();
                let cur_hash = canonical_document_hash(&self.notebooks[idx]);
                let is_diff = self
                    .sync
                    .manifest
                    .meta(&id)
                    .is_none_or(|m| m.server_version == 0 || m.last_synced_hash != cur_hash);
                if is_diff {
                    self.sync.manifest.mark_notebook_dirty(&id, &cur_hash);
                }
            }
            let prefs_hash = canonical_prefs_hash(&self.build_syncable_prefs());
            if self.sync.manifest.prefs_dirty
                || (self.sync.manifest.prefs_version > 0
                    && self.sync.manifest.prefs_hash != prefs_hash)
            {
                self.sync.manifest.mark_prefs_dirty(&prefs_hash);
            }
        }
        if self.sync.manifest.pending_changes_count() > 0 {
            self.note_dirty_clock_at(now_unix_ms());
        }
        self.sync_persist_manifest();
    }

    pub(crate) fn sync_reconcile_folders(&mut self) {
        if !self.sync.track_manifest {
            return;
        }
        let now = now_unix_ms();
        let owner = self.sync.manifest.owner_id.clone();
        let is_cloud = owner.as_ref().is_some_and(OwnerId::is_cloud);
        let current_paths = sanitize_library_folders(&self.prefs.library_folders);
        let mut changed = false;

        for path in &current_paths {
            let color_hex = self.prefs.folder_color(path).map(Color::to_hex);
            if let Some(existing) = self
                .sync
                .manifest
                .folders
                .iter_mut()
                .find(|f| f.path.eq_ignore_ascii_case(path))
            {
                if existing.path != *path
                    || existing.color_hex != color_hex
                    || existing.deleted_at_ms.is_some()
                {
                    existing.path = path.clone();
                    existing.color_hex = color_hex;
                    existing.deleted_at_ms = None;
                    existing.updated_at_ms = now.max(existing.updated_at_ms);
                    existing.cloud_dirty = is_cloud;
                    existing.status = if is_cloud {
                        EntitySyncStatus::PendingPush
                    } else {
                        EntitySyncStatus::LocalOnly
                    };
                    changed = true;
                }
            } else {
                self.sync.manifest.folders.push(FolderSyncMeta {
                    folder_id: Uuid::new_v4().to_string(),
                    owner_id: owner.clone(),
                    path: path.clone(),
                    color_hex,
                    status: if is_cloud {
                        EntitySyncStatus::PendingPush
                    } else {
                        EntitySyncStatus::LocalOnly
                    },
                    server_version: 0,
                    cloud_dirty: is_cloud,
                    updated_at_ms: now,
                    deleted_at_ms: None,
                });
                changed = true;
            }
        }

        let mut keep = Vec::with_capacity(self.sync.manifest.folders.len());
        for mut folder in std::mem::take(&mut self.sync.manifest.folders) {
            let still_present = current_paths
                .iter()
                .any(|p| p.eq_ignore_ascii_case(&folder.path));
            if still_present {
                keep.push(folder);
            } else if folder.server_version > 0 && is_cloud {
                if folder.deleted_at_ms.is_none() {
                    folder.deleted_at_ms = Some(now);
                    folder.updated_at_ms = now.max(folder.updated_at_ms);
                    folder.cloud_dirty = true;
                    folder.status = EntitySyncStatus::PendingPush;
                    changed = true;
                }
                keep.push(folder);
            } else {
                changed = true;
            }
        }
        self.sync.manifest.folders = keep;
        if changed {
            self.sync_persist_manifest();
        }
    }

    fn ack_accepted_folders(&mut self, accepted: &[papercraft_sync_protocol::AcceptedFolderSync]) {
        for acc in accepted {
            if acc.deleted {
                self.sync
                    .manifest
                    .folders
                    .retain(|f| f.folder_id != acc.folder_id);
            } else if let Some(entry) = self
                .sync
                .manifest
                .folders
                .iter_mut()
                .find(|f| f.folder_id == acc.folder_id)
            {
                entry.server_version = acc.new_version;
                entry.cloud_dirty = false;
                entry.status = EntitySyncStatus::Synced;
            }
        }
    }

    fn apply_remote_folders(&mut self, remote_folders: &[RemoteFolderRecord]) -> bool {
        if remote_folders.is_empty() {
            return false;
        }
        let mut changed = false;
        for rf in remote_folders {
            let existing_pos =
                self.sync.manifest.folders.iter().position(|f| {
                    f.folder_id == rf.folder_id || f.path.eq_ignore_ascii_case(&rf.path)
                });
            if rf.deleted {
                if let Some(pos) = existing_pos {
                    let removed = self.sync.manifest.folders.remove(pos);
                    self.prefs
                        .library_folders
                        .retain(|p| !p.eq_ignore_ascii_case(&removed.path));
                    self.prefs.set_folder_color(&removed.path, None);
                    changed = true;
                }
                continue;
            }
            let clean_path = sanitize_folder_path(&rf.path);
            if clean_path.is_empty() {
                continue;
            }
            let parsed_color = rf.color_hex.as_deref().and_then(Color::from_hex);
            let is_local_newer = existing_pos.is_some_and(|pos| {
                let cur = &self.sync.manifest.folders[pos];
                cur.cloud_dirty && cur.updated_at_ms > rf.updated_at_ms
            });
            if is_local_newer {
                continue;
            }
            if let Some(pos) = existing_pos {
                let old_path = self.sync.manifest.folders[pos].path.clone();
                if !old_path.eq_ignore_ascii_case(&clean_path) {
                    self.prefs
                        .library_folders
                        .retain(|p| !p.eq_ignore_ascii_case(&old_path));
                }
                let entry = &mut self.sync.manifest.folders[pos];
                entry.folder_id = rf.folder_id.clone();
                entry.path = clean_path.clone();
                entry.color_hex = rf.color_hex.clone();
                entry.server_version = rf.version;
                entry.cloud_dirty = false;
                entry.deleted_at_ms = None;
                entry.updated_at_ms = rf.updated_at_ms;
                entry.status = EntitySyncStatus::Synced;
            } else {
                self.sync.manifest.folders.push(FolderSyncMeta {
                    folder_id: rf.folder_id.clone(),
                    owner_id: self.sync.manifest.owner_id.clone(),
                    path: clean_path.clone(),
                    color_hex: rf.color_hex.clone(),
                    status: EntitySyncStatus::Synced,
                    server_version: rf.version,
                    cloud_dirty: false,
                    updated_at_ms: rf.updated_at_ms,
                    deleted_at_ms: None,
                });
            }
            self.prefs.library_folders.push(clean_path.clone());
            self.prefs.set_folder_color(&clean_path, parsed_color);
            changed = true;
        }
        if changed {
            self.prefs.library_folders = sanitize_library_folders(&self.prefs.library_folders);
            self.prefs = self.prefs.sanitized();
            let _ = self.save_prefs();
        }
        changed
    }

    fn backfill_legacy_synced_prefs_if_needed(&mut self) {
        if self.sync.manifest.prefs_version > 0
            && (self.sync.manifest.synced_appearance.is_none()
                || self.sync.manifest.synced_toolbar.is_none()
                || self.sync.manifest.synced_ui_scale.is_none())
            && (!self.sync.manifest.prefs_dirty
                || canonical_prefs_hash(&self.prefs) == self.sync.manifest.prefs_hash)
        {
            if self.sync.manifest.synced_appearance.is_none() {
                self.sync.manifest.synced_appearance =
                    Some(SyncedAppearancePrefs::from_prefs(&self.prefs));
            }
            if self.sync.manifest.synced_toolbar.is_none() {
                self.sync.manifest.synced_toolbar =
                    Some(SyncedToolbarPrefs::from_prefs(&self.prefs));
            }
            if self.sync.manifest.synced_ui_scale.is_none() {
                self.sync.manifest.synced_ui_scale =
                    Some(UserStudioConfig::sanitize_ui_scale(self.prefs.ui_scale));
            }
        }
    }

    pub(crate) fn build_syncable_prefs(&self) -> UserStudioConfig {
        self.build_syncable_prefs_for(&self.prefs, &self.sync.manifest)
    }

    pub(crate) fn build_syncable_prefs_for(
        &self,
        prefs: &UserStudioConfig,
        manifest: &SyncManifest,
    ) -> UserStudioConfig {
        let mut out = prefs.clone();
        if !self.sync.global.sync_theme {
            if let Some(ref app) = manifest.synced_appearance {
                app.apply_to(&mut out);
            } else {
                let defaults = UserStudioConfig::default();
                out.theme = defaults.theme;
                out.infinite_theme = defaults.infinite_theme;
                out.infinite_theme_presets = defaults.infinite_theme_presets;
                out.infinite_starter_presets_rev = defaults.infinite_starter_presets_rev;
                out.auto_contrast_with_theme = defaults.auto_contrast_with_theme;
            }
        }
        if !self.sync.global.sync_toolbar_position {
            if let Some(tb) = manifest.synced_toolbar {
                tb.apply_to(&mut out);
            } else {
                let defaults = UserStudioConfig::default();
                out.toolbar_position = defaults.toolbar_position;
                out.toolbar_position_customized = defaults.toolbar_position_customized;
            }
        }
        if !self.sync.global.sync_ui_scale {
            out.ui_scale = manifest.synced_ui_scale.map_or(
                UserStudioConfig::DEFAULT_UI_SCALE,
                UserStudioConfig::sanitize_ui_scale,
            );
        }
        out.sanitized()
    }

    fn preserve_disabled_sync_prefs(&self, incoming: &mut UserStudioConfig) {
        if !self.sync.global.sync_theme {
            incoming.theme = self.prefs.theme;
            incoming.infinite_theme = self.prefs.infinite_theme.sanitized();
            incoming.infinite_theme_presets = self.prefs.infinite_theme_presets.clone();
            incoming.infinite_starter_presets_rev = self.prefs.infinite_starter_presets_rev;
            incoming.auto_contrast_with_theme = self.prefs.auto_contrast_with_theme;
        }
        if !self.sync.global.sync_toolbar_position {
            incoming.toolbar_position = self.prefs.toolbar_position;
            incoming.toolbar_position_customized = self.prefs.toolbar_position_customized;
        }
        if !self.sync.global.sync_ui_scale {
            incoming.ui_scale = UserStudioConfig::sanitize_ui_scale(self.prefs.ui_scale);
        }
    }

    fn apply_remote_prefs_preserving_folders_with_policy(
        &mut self,
        remote_prefs: &UserStudioConfig,
        apply_all_pens: bool,
    ) {
        let prev_sizes = self.prefs.pen_sizes;
        let prev_smoothings = self.prefs.pen_smoothings.clone();
        let local_folders = self.prefs.library_folders.clone();
        let local_folder_colors = self.prefs.library_folder_colors.clone();
        let mut merged = remote_prefs.clone().sanitized();
        self.preserve_disabled_sync_prefs(&mut merged);
        if !self.sync.manifest.folders.is_empty() {
            merged.library_folders = local_folders;
            merged.library_folder_colors = local_folder_colors;
        }
        self.prefs = merged.sanitized();
        if apply_all_pens {
            self.apply_pen_size_preferences();
        } else {
            self.apply_changed_pen_size_preferences(&prev_sizes, &prev_smoothings);
        }
    }

    fn compute_pending_changes_fast(&self) -> usize {
        let mut count = self.sync.manifest.pending_changes_count();
        for (idx, dirty) in self.sync.slot_dirty_hash.iter().enumerate() {
            if !*dirty
                || self
                    .sync
                    .slot_placeholder_blank
                    .get(idx)
                    .copied()
                    .unwrap_or(false)
            {
                continue;
            }
            let already_counted = self
                .sync
                .slot_ids
                .get(idx)
                .and_then(|id| self.sync.manifest.meta(id))
                .is_some_and(|m| m.cloud_dirty || m.server_version == 0);
            if !already_counted {
                count += 1;
            }
        }
        if self.sync.prefs_dirty_pending && !self.sync.manifest.prefs_dirty {
            count += 1;
        }
        if self.is_sync_session_state_enabled() && self.sync.manifest.session_state_dirty {
            count += 1;
        }
        count
    }

    pub(crate) fn ensure_sync_vec_lens(&mut self, count: usize) {
        self.sync.slot_ids.resize_with(count, String::new);
        self.sync.slot_dirty_hash.resize(count, false);
        self.sync.slot_edit_gen.resize(count, 0);
        self.sync.slot_placeholder_blank.resize(count, false);
    }

    pub(crate) fn persist_global_state_checked(&mut self) -> Result<(), String> {
        if self.is_local_storage_locked() {
            return Err("Local storage is in read-only recovery mode.".to_string());
        }
        if let Some(ref root) = self.sync.desktop_root
            && let Err(err) = save_global_state(root, &self.sync.global)
        {
            let msg = err.to_string();
            log::warn!("Failed saving global sync state: {msg}");
            self.record_local_write_error(msg.clone());
            return Err(msg);
        }
        Ok(())
    }

    pub(crate) fn sync_persist_global_state(&mut self) {
        if self.is_local_storage_locked() {
            return;
        }
        let _ = self.persist_global_state_checked();
    }

    pub(crate) fn persist_manifest_checked(&mut self) -> Result<(), String> {
        if self.is_local_storage_locked() || self.library.write_frozen {
            return Err("Local storage is in read-only recovery mode.".to_string());
        }
        if !self.sync.track_manifest {
            return Ok(());
        }
        if let Some(ref repo) = self.library.repo {
            if let Err(err) = save_manifest_to_repo(repo.as_ref(), &self.sync.manifest) {
                let msg = err.to_string();
                log::warn!("Failed saving sync manifest: {msg}");
                self.record_local_write_error(msg.clone());
                return Err(msg);
            }
            return Ok(());
        }
        if let Some(ref dir) = self.library.dir
            && let Err(err) = save_manifest(dir, &self.sync.manifest)
        {
            let msg = err.to_string();
            log::warn!("Failed saving sync manifest: {msg}");
            self.record_local_write_error(msg.clone());
            return Err(msg);
        }
        Ok(())
    }

    pub(crate) fn sync_persist_manifest(&mut self) {
        if !self.sync.track_manifest || self.is_local_storage_locked() {
            return;
        }
        let _ = self.persist_manifest_checked();
    }

    fn ack_accepted_uploads(
        &mut self,
        accepted: &[papercraft_sync_protocol::AcceptedNotebookSync],
        accepted_page_hashes: &HashMap<String, Vec<String>>,
        accepted_page_elements: &HashMap<String, Vec<PageElementFingerprints>>,
        rebased_docs: &HashMap<String, Document>,
        rebased_ancestors: &HashMap<String, DocumentMergeBase>,
        synced_at_ms: i64,
    ) -> bool {
        let mut updated_any = false;
        for acc in accepted {
            let sent_gen = self.sync.in_flight_slot_gens.remove(&acc.notebook_id);
            let slot_idx = self.find_slot_by_id(&acc.notebook_id);
            let mut still_dirty = match (sent_gen, slot_idx) {
                (Some(expected_gen), Some(idx)) => {
                    self.sync.slot_dirty_hash.get(idx).copied().unwrap_or(false)
                        || self.sync.slot_edit_gen.get(idx).copied() != Some(expected_gen)
                }
                (Some(_), None) => false,
                (None, Some(idx)) => {
                    canonical_document_hash(&self.notebooks[idx]) != acc.content_hash
                }
                (None, None) => false,
            };

            if let Some(rebased_doc) = rebased_docs.get(&acc.notebook_id)
                && let Some(idx) = slot_idx
            {
                let prev_hash = canonical_document_hash(&self.notebooks[idx]);
                if !still_dirty {
                    let mut installed = rebased_doc.clone();
                    let keep_page = self.notebooks[idx]
                        .current_page
                        .min(installed.page_count().saturating_sub(1));
                    installed.select_page(keep_page);
                    self.install_remote_doc_at_slot(idx, installed, prev_hash != acc.content_hash);
                    updated_any = true;
                } else {
                    let ancestor = rebased_ancestors
                        .get(&acc.notebook_id)
                        .cloned()
                        .unwrap_or_default();
                    match merge_documents_three_way(&self.notebooks[idx], rebased_doc, &ancestor) {
                        MergeDecision::FastForward(ff) => {
                            let changed = canonical_document_hash(&ff) != prev_hash;
                            self.install_remote_doc_at_slot(idx, ff, changed);
                            still_dirty = false;
                            updated_any = true;
                        }
                        MergeDecision::Merged { doc: merged, .. } => {
                            let changed = canonical_document_hash(&merged) != prev_hash;
                            self.install_remote_doc_at_slot(idx, merged, changed);
                            still_dirty = true;
                            updated_any = true;
                        }
                        MergeDecision::Conflict => {
                            let local_work = (*self.notebooks[idx]).clone();
                            self.install_remote_doc_at_slot(
                                idx,
                                rebased_doc.clone(),
                                prev_hash != acc.content_hash,
                            );
                            let backup_title = self.append_conflict_copy_notebook(local_work);
                            self.sync.last_conflict_notice = Some(format!(
                                "Saved \"{backup_title}\" to keep offline changes made during sync."
                            ));
                            still_dirty = false;
                            updated_any = true;
                        }
                    }
                }
            }

            self.sync.manifest.mark_notebook_synced_with_dirty(
                &acc.notebook_id,
                acc.new_version,
                acc.content_hash.clone(),
                still_dirty,
                synced_at_ms,
            );
            self.sync.manifest.clear_pending_push_base(&acc.notebook_id);
            if let Some(hashes) = accepted_page_hashes.get(&acc.notebook_id) {
                self.sync
                    .manifest
                    .set_notebook_synced_page_hashes(&acc.notebook_id, hashes.clone());
            }
            if let Some(elements) = accepted_page_elements.get(&acc.notebook_id) {
                self.sync
                    .manifest
                    .set_notebook_synced_page_elements(&acc.notebook_id, elements.clone());
            } else if let Some(rebased_doc) = rebased_docs.get(&acc.notebook_id) {
                self.sync.manifest.set_notebook_synced_page_elements(
                    &acc.notebook_id,
                    compute_document_page_elements(rebased_doc),
                );
            }
            if let Some(idx) = slot_idx {
                self.sync.slot_dirty_hash[idx] = still_dirty;
            }
        }
        updated_any
    }

    pub(crate) fn install_remote_doc_at_slot(
        &mut self,
        idx: usize,
        mut doc: Document,
        content_changed: bool,
    ) {
        doc.sync_active_to_pages();
        doc.load_active_from_pages();
        self.notebooks[idx] = Arc::new(doc);
        self.library.mark_dirty(idx, self.notebooks.len());
        self.sync.slot_edit_gen[idx] = self.sync.slot_edit_gen[idx].wrapping_add(1);
        self.sync.slot_placeholder_blank[idx] = false;
        if idx == self.active_notebook {
            self.doc = Arc::clone(&self.notebooks[idx]);
            if content_changed {
                self.history.clear();
            }
        }
    }

    fn resolve_notebook_conflict(
        &mut self,
        server_update: &RemoteNotebookUpdate,
        synced_at_ms: i64,
    ) -> bool {
        if server_update.deleted {
            let Some(idx) = self.find_slot_by_id(&server_update.notebook_id) else {
                return self.apply_remote_delete(&server_update.notebook_id);
            };
            let cur_hash = canonical_document_hash(&self.notebooks[idx]);
            let local_changed = self.sync.slot_dirty_hash.get(idx).copied().unwrap_or(false)
                || self
                    .sync
                    .manifest
                    .meta(&server_update.notebook_id)
                    .is_some_and(|m| {
                        m.cloud_dirty
                            || (!m.last_synced_hash.is_empty() && cur_hash != m.last_synced_hash)
                    });
            if !local_changed {
                return self.apply_remote_delete(&server_update.notebook_id);
            }
            // Server deleted a notebook while offline edits existed on this device: fork as a new ID
            // so the user's offline work is preserved and synced safely.
            let mut preserved = (*self.notebooks[idx]).clone();
            let next_id = Uuid::new_v4().to_string();
            let now = now_unix_ms();
            preserved.id = next_id.clone();
            preserved.updated_at_ms = now;
            preserved.meta_updated_at_ms = now;
            self.notebooks[idx] = Arc::new(preserved);
            self.library.mark_dirty(idx, self.notebooks.len());
            self.sync
                .manifest
                .notebooks
                .retain(|m| m.notebook_id != server_update.notebook_id);
            self.sync.slot_ids[idx] = next_id.clone();
            self.sync.slot_dirty_hash[idx] = true;
            self.sync.slot_edit_gen[idx] = self.sync.slot_edit_gen[idx].wrapping_add(1);
            self.sync.manifest.mark_notebook_dirty(&next_id, "");
            self.note_dirty_clock_at(now);
            if idx == self.active_notebook {
                self.doc = Arc::clone(&self.notebooks[idx]);
            }
            self.sync.last_conflict_notice = Some(format!(
                "Preserved local offline edits to \"{}\" after remote deletion.",
                self.notebooks[idx].title
            ));
            return true;
        }
        self.apply_remote_upsert(server_update, synced_at_ms)
    }

    /// Reconciles document timestamps when local and remote hashes already match.
    fn reconcile_matching_hash_upsert(
        &mut self,
        idx: usize,
        local_changed: bool,
        doc: &Document,
        update: &RemoteNotebookUpdate,
        (remote_page_hashes, remote_page_elements): (Vec<String>, Vec<PageElementFingerprints>),
        synced_at_ms: i64,
    ) -> bool {
        let mut timestamp_changed = false;
        let mut reconciled = (*self.notebooks[idx]).clone();
        if local_changed {
            if reconciled.created_at_ms == 0 && doc.created_at_ms > 0 {
                reconciled.created_at_ms = doc.created_at_ms;
                timestamp_changed = true;
            }
            if doc.updated_at_ms > reconciled.updated_at_ms {
                reconciled.updated_at_ms = doc.updated_at_ms;
                timestamp_changed = true;
            }
            if doc.meta_updated_at_ms > reconciled.meta_updated_at_ms {
                reconciled.meta_updated_at_ms = doc.meta_updated_at_ms;
                timestamp_changed = true;
            }
        } else {
            if doc.created_at_ms > 0 && reconciled.created_at_ms != doc.created_at_ms {
                reconciled.created_at_ms = doc.created_at_ms;
                timestamp_changed = true;
            }
            if doc.updated_at_ms > 0 && reconciled.updated_at_ms != doc.updated_at_ms {
                reconciled.updated_at_ms = doc.updated_at_ms;
                timestamp_changed = true;
            }
            if doc.meta_updated_at_ms > 0 && reconciled.meta_updated_at_ms != doc.meta_updated_at_ms
            {
                reconciled.meta_updated_at_ms = doc.meta_updated_at_ms;
                timestamp_changed = true;
            }
        }
        let local_ahead_of_remote = local_changed
            && (reconciled.updated_at_ms > doc.updated_at_ms
                || reconciled.meta_updated_at_ms > doc.meta_updated_at_ms
                || (doc.created_at_ms == 0 && reconciled.created_at_ms > 0));
        if timestamp_changed {
            reconciled.sync_active_to_pages();
            self.notebooks[idx] = Arc::new(reconciled);
            self.library.mark_dirty(idx, self.notebooks.len());
            if idx == self.active_notebook {
                self.doc = Arc::clone(&self.notebooks[idx]);
            }
        }
        self.sync.slot_dirty_hash[idx] = local_ahead_of_remote;
        self.sync.slot_placeholder_blank[idx] = false;
        self.sync.manifest.mark_notebook_synced_with_dirty(
            &update.notebook_id,
            update.version,
            update.content_hash.clone(),
            local_ahead_of_remote,
            synced_at_ms,
        );
        self.sync
            .manifest
            .clear_pending_push_base(&update.notebook_id);
        self.sync
            .manifest
            .set_notebook_synced_page_hashes(&update.notebook_id, remote_page_hashes);
        self.sync
            .manifest
            .set_notebook_synced_page_elements(&update.notebook_id, remote_page_elements);
        if local_ahead_of_remote {
            self.note_dirty_clock_at(now_unix_ms());
        }
        timestamp_changed
    }

    fn apply_remote_upsert(&mut self, update: &RemoteNotebookUpdate, synced_at_ms: i64) -> bool {
        let Some(mut doc) = update.document.clone() else {
            return false;
        };
        doc.id = update.notebook_id.clone();
        if doc.updated_at_ms == 0 && update.updated_at_ms > 0 {
            doc.updated_at_ms = update.updated_at_ms;
        }
        if doc.meta_updated_at_ms == 0 && update.meta_updated_at_ms > 0 {
            doc.meta_updated_at_ms = update.meta_updated_at_ms;
        }
        if doc.created_at_ms == 0 && doc.updated_at_ms > 0 {
            doc.created_at_ms = doc.updated_at_ms;
        }
        doc.sync_active_to_pages();
        doc.load_active_from_pages();
        let remote_page_hashes = if update.page_hashes.is_empty() {
            canonical_document_page_hashes(&doc)
        } else {
            update.page_hashes.clone()
        };
        let remote_page_elements = compute_document_page_elements(&doc);

        if let Some(idx) = self.find_slot_by_id(&update.notebook_id) {
            if let Some(m) = self.sync.manifest.meta(&update.notebook_id)
                && m.server_version > 0
                && update.version < m.server_version
            {
                return false;
            }
            let cur_hash = canonical_document_hash(&self.notebooks[idx]);
            let in_flight_gen_changed = self
                .sync
                .in_flight_slot_gens
                .get(&update.notebook_id)
                .is_some_and(|&expected| {
                    self.sync.slot_edit_gen.get(idx).copied() != Some(expected)
                });
            let local_changed = self.sync.slot_dirty_hash[idx]
                || in_flight_gen_changed
                || self
                    .sync
                    .manifest
                    .meta(&update.notebook_id)
                    .is_some_and(|m| {
                        (m.cloud_dirty || !m.last_synced_hash.is_empty())
                            && cur_hash != m.last_synced_hash
                    });

            if local_changed && cur_hash != update.content_hash {
                let server_unchanged =
                    self.sync
                        .manifest
                        .meta(&update.notebook_id)
                        .is_some_and(|m| {
                            m.server_version > 0
                                && m.server_version == update.version
                                && m.last_synced_hash == update.content_hash
                        });
                if server_unchanged {
                    self.sync
                        .manifest
                        .mark_notebook_dirty(&update.notebook_id, "");
                    self.sync.slot_dirty_hash[idx] = true;
                    self.note_dirty_clock_at(now_unix_ms());
                    return false;
                }
                let base = self
                    .sync
                    .manifest
                    .meta(&update.notebook_id)
                    .map(|m| DocumentMergeBase {
                        page_hashes: m.last_synced_page_hashes.clone(),
                        page_elements: m.last_synced_page_element_hashes.clone(),
                        pending_push_hash: m.pending_push_hash.clone(),
                        pending_push_page_hashes: m.pending_push_page_hashes.clone(),
                        pending_push_page_elements: m.pending_push_page_elements.clone(),
                    })
                    .unwrap_or_default();
                let remote_orig_updated = doc.updated_at_ms;
                let remote_orig_meta = doc.meta_updated_at_ms;
                let remote_orig_created = doc.created_at_ms;
                match merge_documents_three_way(&self.notebooks[idx], &doc, &base) {
                    MergeDecision::FastForward(_) => {
                        return self.reconcile_matching_hash_upsert(
                            idx,
                            local_changed,
                            &doc,
                            update,
                            (remote_page_hashes, remote_page_elements),
                            synced_at_ms,
                        );
                    }
                    MergeDecision::Merged {
                        doc: mut merged,
                        kind,
                    } => {
                        merged.id = update.notebook_id.clone();
                        merged.sync_active_to_pages();
                        merged.load_active_from_pages();
                        let merged_hash = canonical_document_hash(&merged);
                        let content_changed = merged_hash != cur_hash;
                        let dirty = match kind {
                            MergeKind::MetadataOnly => {
                                merged_hash != update.content_hash
                                    || merged.updated_at_ms > remote_orig_updated
                                    || merged.meta_updated_at_ms > remote_orig_meta
                                    || (remote_orig_created == 0 && merged.created_at_ms > 0)
                            }
                            MergeKind::RebasedPendingPush
                            | MergeKind::PageLevel
                            | MergeKind::ElementLevel => true,
                        };
                        let merged_title = merged.title.clone();
                        self.install_remote_doc_at_slot(idx, merged, content_changed);
                        self.sync.slot_dirty_hash[idx] = dirty;
                        self.sync.manifest.mark_notebook_synced_with_dirty(
                            &update.notebook_id,
                            update.version,
                            update.content_hash.clone(),
                            dirty,
                            synced_at_ms,
                        );
                        self.sync
                            .manifest
                            .clear_pending_push_base(&update.notebook_id);
                        self.sync.manifest.set_notebook_synced_page_hashes(
                            &update.notebook_id,
                            remote_page_hashes,
                        );
                        self.sync.manifest.set_notebook_synced_page_elements(
                            &update.notebook_id,
                            remote_page_elements,
                        );
                        if dirty {
                            self.note_dirty_clock_at(now_unix_ms());
                        }
                        if matches!(kind, MergeKind::PageLevel | MergeKind::ElementLevel) {
                            self.sync.last_conflict_notice =
                                Some(format!("Merged offline changes in \"{merged_title}\"."));
                        }
                        return true;
                    }
                    MergeDecision::Conflict => {
                        // Irreconcilable same-element or structural collision: apply server record
                        // AND keep all local work in a single non-cascading Conflict Copy.
                        let local_work = (*self.notebooks[idx]).clone();
                        self.install_remote_doc_at_slot(idx, doc, true);
                        self.sync.slot_dirty_hash[idx] = false;
                        self.sync.manifest.mark_notebook_synced_with_dirty(
                            &update.notebook_id,
                            update.version,
                            update.content_hash.clone(),
                            false,
                            synced_at_ms,
                        );
                        self.sync
                            .manifest
                            .clear_pending_push_base(&update.notebook_id);
                        self.sync.manifest.set_notebook_synced_page_hashes(
                            &update.notebook_id,
                            remote_page_hashes,
                        );
                        self.sync.manifest.set_notebook_synced_page_elements(
                            &update.notebook_id,
                            remote_page_elements,
                        );
                        let backup_title = self.append_conflict_copy_notebook(local_work);
                        self.sync.last_conflict_notice = Some(format!(
                            "Saved \"{backup_title}\" to keep offline changes made on the same element."
                        ));
                        return true;
                    }
                }
            }

            if cur_hash == update.content_hash {
                return self.reconcile_matching_hash_upsert(
                    idx,
                    local_changed,
                    &doc,
                    update,
                    (remote_page_hashes, remote_page_elements),
                    synced_at_ms,
                );
            }

            if idx == self.active_notebook {
                let keep_page = self
                    .doc
                    .active_page_index()
                    .min(doc.page_count().saturating_sub(1));
                doc.select_page(keep_page);
            }
            self.install_remote_doc_at_slot(idx, doc, cur_hash != update.content_hash);
            self.sync.slot_dirty_hash[idx] = false;
            self.sync.manifest.mark_notebook_synced_with_dirty(
                &update.notebook_id,
                update.version,
                update.content_hash.clone(),
                false,
                synced_at_ms,
            );
            self.sync
                .manifest
                .clear_pending_push_base(&update.notebook_id);
            self.sync
                .manifest
                .set_notebook_synced_page_hashes(&update.notebook_id, remote_page_hashes);
            self.sync
                .manifest
                .set_notebook_synced_page_elements(&update.notebook_id, remote_page_elements);
            return true;
        }

        if let Some(p_idx) = self.sync.slot_placeholder_blank.iter().position(|&b| b) {
            self.sync.slot_ids[p_idx] = update.notebook_id.clone();
            self.sync.slot_dirty_hash[p_idx] = false;
            self.install_remote_doc_at_slot(p_idx, doc, true);
            self.sync.manifest.mark_notebook_synced_with_dirty(
                &update.notebook_id,
                update.version,
                update.content_hash.clone(),
                false,
                synced_at_ms,
            );
            self.sync
                .manifest
                .clear_pending_push_base(&update.notebook_id);
            self.sync
                .manifest
                .set_notebook_synced_page_hashes(&update.notebook_id, remote_page_hashes);
            self.sync
                .manifest
                .set_notebook_synced_page_elements(&update.notebook_id, remote_page_elements);
            return true;
        }

        if self.notebooks.len() >= MAX_NOTEBOOKS {
            log::warn!(
                "Skipping remote notebook `{}`: reached MAX_NOTEBOOKS ({MAX_NOTEBOOKS})",
                update.notebook_id
            );
            return false;
        }

        self.notebooks.push(Arc::new(doc));
        self.library.push_slot(None, true, self.notebooks.len());
        self.sync.slot_ids.push(update.notebook_id.clone());
        self.sync.slot_dirty_hash.push(false);
        self.sync.slot_edit_gen.push(0);
        self.sync.slot_placeholder_blank.push(false);
        if self.notebooks.len() == 1 {
            self.active_notebook = 0;
            self.doc = Arc::clone(&self.notebooks[0]);
            self.history.clear();
        }
        self.sync.manifest.mark_notebook_synced_with_dirty(
            &update.notebook_id,
            update.version,
            update.content_hash.clone(),
            false,
            synced_at_ms,
        );
        self.sync
            .manifest
            .clear_pending_push_base(&update.notebook_id);
        self.sync
            .manifest
            .set_notebook_synced_page_hashes(&update.notebook_id, remote_page_hashes);
        self.sync
            .manifest
            .set_notebook_synced_page_elements(&update.notebook_id, remote_page_elements);
        true
    }

    pub(crate) fn append_conflict_copy_notebook(&mut self, mut copy_doc: Document) -> String {
        let now = now_unix_ms();
        copy_doc.sync_active_to_pages();
        copy_doc.load_active_from_pages();
        let copy_body_hash = canonical_document_body_hash(&copy_doc);
        let stripped_base = strip_conflict_copy_suffix(&copy_doc.title);
        if let Some(existing) = self.notebooks.iter().find(|nb| {
            strip_conflict_copy_suffix(&nb.title).eq_ignore_ascii_case(&stripped_base)
                && canonical_document_body_hash(nb) == copy_body_hash
        }) {
            return existing.title.clone();
        }

        let copy_id = Uuid::new_v4().to_string();
        let copy_title = format_conflict_copy_title(&copy_doc.title, &self.notebooks);
        copy_doc.id = copy_id.clone();
        copy_doc.title = copy_title.clone();
        copy_doc.updated_at_ms = now;
        copy_doc.meta_updated_at_ms = now;
        copy_doc.sync_active_to_pages();
        copy_doc.load_active_from_pages();

        if self.notebooks.len() >= MAX_NOTEBOOKS {
            log::warn!(
                "Notebook library exceeded MAX_NOTEBOOKS ({MAX_NOTEBOOKS}) to preserve conflict copy `{copy_title}`."
            );
        }
        self.notebooks.push(Arc::new(copy_doc));
        self.library.push_slot(None, true, self.notebooks.len());
        self.sync.slot_ids.push(copy_id.clone());
        self.sync.slot_dirty_hash.push(true);
        self.sync.slot_edit_gen.push(1);
        self.sync.slot_placeholder_blank.push(false);
        self.sync.manifest.mark_notebook_dirty(&copy_id, "");
        self.note_dirty_clock_at(now);
        copy_title
    }

    fn apply_remote_delete(&mut self, notebook_id: &str) -> bool {
        self.sync.manifest.clear_tombstone(notebook_id);
        self.sync
            .manifest
            .notebooks
            .retain(|m| m.notebook_id != notebook_id);

        let Some(idx) = self.find_slot_by_id(notebook_id) else {
            return false;
        };

        self.notebooks.remove(idx);
        self.library.remove_slot(idx);
        let removed_id = self.sync.slot_ids.remove(idx);
        self.sync.in_flight_slot_gens.remove(&removed_id);
        self.sync.slot_dirty_hash.remove(idx);
        self.sync.slot_edit_gen.remove(idx);
        self.sync.slot_placeholder_blank.remove(idx);

        if self.notebooks.is_empty() {
            self.active_notebook = 0;
            let mut blank = Document::default();
            blank.sync_active_to_pages();
            self.doc = Arc::new(blank);
        } else {
            if idx < self.active_notebook {
                self.active_notebook = self.active_notebook.saturating_sub(1);
            } else if self.active_notebook >= self.notebooks.len() {
                self.active_notebook = self.notebooks.len().saturating_sub(1);
            }
            self.doc = Arc::clone(&self.notebooks[self.active_notebook]);
        }
        self.history.clear();
        true
    }

    pub(crate) fn find_slot_by_id(&self, notebook_id: &str) -> Option<usize> {
        self.sync.slot_ids.iter().position(|id| id == notebook_id)
    }
}

struct CapturedProfileData {
    docs: Vec<Document>,
    prefs: UserStudioConfig,
}

/// Merges folders, colors, custom templates, elements, and style presets cleanly into `target`.
pub(crate) fn prefs_matches_default_ignoring_uncustomized_toolbar(
    prefs: &UserStudioConfig,
) -> bool {
    let mut normalized = prefs.clone();
    if !normalized.toolbar_position_customized {
        normalized.toolbar_position = papercraft_doc::ToolbarPosition::default();
    }
    normalized == UserStudioConfig::default()
}

fn merge_non_overwrite_font_prefs(
    target: &mut UserStudioConfig,
    incoming_default: papercraft_doc::TextFontChoice,
    incoming_recents: Vec<String>,
) {
    if target.default_text_font.is_default() && !incoming_default.is_default() {
        target.default_text_font = incoming_default;
    }
    for fam in incoming_recents {
        if !target
            .recent_fonts
            .iter()
            .any(|existing| existing.eq_ignore_ascii_case(&fam))
        {
            target.recent_fonts.push(fam);
        }
    }
}

pub(crate) fn merge_studio_prefs(
    target: &mut UserStudioConfig,
    incoming: UserStudioConfig,
    overwrite_appearance: bool,
) {
    let incoming = incoming.sanitized();
    let incoming_explicit_toolbar = incoming.has_explicit_toolbar_position();
    let mut combined_folders = target.library_folders.clone();
    combined_folders.extend(incoming.library_folders);
    target.library_folders = sanitize_library_folders(&combined_folders);

    for (k, v) in incoming.library_folder_colors {
        if overwrite_appearance {
            target.library_folder_colors.insert(k, v);
        } else {
            target.library_folder_colors.entry(k).or_insert(v);
        }
    }
    for (k, v) in incoming.library_folder_icons {
        if overwrite_appearance {
            target.library_folder_icons.insert(k, v);
        } else {
            target.library_folder_icons.entry(k).or_insert(v);
        }
    }
    for (k, v) in incoming.library_tag_colors {
        if overwrite_appearance {
            target.library_tag_colors.insert(k, v);
        } else {
            target.library_tag_colors.entry(k).or_insert(v);
        }
    }
    for tmpl in incoming.custom_templates {
        if !target.custom_templates.iter().any(|t| t.id == tmpl.id) {
            target.custom_templates.push(tmpl);
        }
    }
    for cov in incoming.custom_covers {
        if !target.custom_covers.iter().any(|c| c.id == cov.id) {
            target.custom_covers.push(cov);
        }
    }
    let mut combined_sticker_folders = target.sticker_folders.clone();
    combined_sticker_folders.extend(incoming.sticker_folders);
    target.sticker_folders = papercraft_doc::sanitize_sticker_folders(&combined_sticker_folders);
    for elem in incoming.saved_elements {
        if let Some(existing) = target
            .saved_elements
            .iter_mut()
            .find(|existing| existing.id == elem.id)
        {
            if elem.updated_at_ms > existing.updated_at_ms {
                *existing = elem;
            }
        } else {
            target.saved_elements.push(elem);
        }
    }
    let mut referenced_sticker_folders = target.sticker_folders.clone();
    referenced_sticker_folders.extend(
        target
            .saved_elements
            .iter()
            .filter_map(|element| element.folder_path.clone()),
    );
    target.sticker_folders = papercraft_doc::sanitize_sticker_folders(&referenced_sticker_folders);
    for fav in incoming.style_favorites {
        if !target.style_favorites.iter().any(|f| f.id == fav.id) {
            target.style_favorites.push(fav);
        }
    }
    for preset in incoming.custom_presets {
        if let Some(existing) = target.custom_presets.iter_mut().find(|p| p.id == preset.id) {
            if overwrite_appearance {
                *existing = preset;
            }
        } else if !target
            .custom_presets
            .iter()
            .any(|p| p.has_equivalent_config(&preset.settings, preset.include_color))
        {
            target.custom_presets.push(preset);
        }
    }
    for preset in incoming.palette_presets {
        if !target.palette_presets.iter().any(|p| p.id == preset.id) {
            target.palette_presets.push(preset);
        }
    }
    if overwrite_appearance {
        target.theme = incoming.theme;
        target.infinite_theme = incoming.infinite_theme;
        target.infinite_theme_presets = incoming.infinite_theme_presets;
        target.infinite_starter_presets_rev = target
            .infinite_starter_presets_rev
            .max(incoming.infinite_starter_presets_rev);
        target.auto_contrast_with_theme = incoming.auto_contrast_with_theme;
        target.ui_scale = incoming.ui_scale;
        target.toolbar_position = incoming.toolbar_position;
        target.toolbar_position_customized = incoming_explicit_toolbar;
        target.toolbar_auto_hide = incoming.toolbar_auto_hide;
        target.dock_presets_pinned = incoming.dock_presets_pinned;
        target.hidden_toolbar_tools = incoming.hidden_toolbar_tools;
        target.enabled_optional_toolbar_tools = incoming.enabled_optional_toolbar_tools;
        target.toolbar_tool_order = incoming.toolbar_tool_order;
        target.show_sticker_names = incoming.show_sticker_names;
        target.pen_sizes = incoming.pen_sizes;
        target.pen_smoothings = incoming.pen_smoothings;
        target.ink_palette = incoming.ink_palette;
        target.highlighter_palette = incoming.highlighter_palette;
        target.wildcard_ink = incoming.wildcard_ink;
        target.wildcard_highlighter = incoming.wildcard_highlighter;
        target.active_palette_id = incoming.active_palette_id;
        target.stylus_buttons = incoming.stylus_buttons;
        target.stylus_only_drawing = incoming.stylus_only_drawing;
        target.draw_and_hold_enabled = incoming.draw_and_hold_enabled;
        target.draw_and_hold_delay_ms = incoming.draw_and_hold_delay_ms;
        target.scribble_to_erase_enabled = incoming.scribble_to_erase_enabled;
        target.pressure_sensitivity_enabled = incoming.pressure_sensitivity_enabled;
        target.pen_pointer_style = incoming.pen_pointer_style;
        target.pen_pointer_scale = incoming.pen_pointer_scale;
        target.hide_pointer_while_writing = incoming.hide_pointer_while_writing;
        target.snap_to_grid = incoming.snap_to_grid;
        target.snap_to_alignment_guides = incoming.snap_to_alignment_guides;
        target.lock_proportions_on_resize = incoming.lock_proportions_on_resize;
        target.library_view_mode = incoming.library_view_mode;
        target.canvas_page_mode = incoming.canvas_page_mode;
        target.library_sort_by = incoming.library_sort_by;
        target.library_sort_ascending = incoming.library_sort_ascending;
        target.auto_check_updates = incoming.auto_check_updates;
        target.auto_create_desktop_shortcut = incoming.auto_create_desktop_shortcut;
        target.recent_fonts = incoming.recent_fonts;
        target.default_text_font = incoming.default_text_font;
    } else {
        merge_non_overwrite_font_prefs(target, incoming.default_text_font, incoming.recent_fonts);
        for preset in incoming.infinite_theme_presets {
            if !target
                .infinite_theme_presets
                .iter()
                .any(|p| p.id == preset.id)
            {
                target.infinite_theme_presets.push(preset);
            }
        }
    }
    *target = target.sanitized();
}

fn count_non_placeholder_slots(total: usize, placeholders: &[bool]) -> usize {
    (0..total)
        .filter(|&idx| !placeholders.get(idx).copied().unwrap_or(false))
        .count()
}

pub(crate) fn ensure_default_profile_in_global(global: &mut GlobalSyncState) -> String {
    if let Some(active) = global.active_local_profile() {
        let id = active.local_profile_id.clone();
        if global.active_local_profile_id != id {
            global.active_local_profile_id = id.clone();
        }
        return id;
    }
    let now = now_unix_ms();
    let id = Uuid::new_v4().to_string();
    global.local_profiles.push(LocalProfile {
        local_profile_id: id.clone(),
        nickname: "Personal".to_string(),
        created_at_ms: now,
        last_used_at_ms: now,
    });
    global.active_local_profile_id = id.clone();
    id
}

pub(crate) fn normalize_cloud_account_bundle_key(acct_key: &str) -> String {
    if let Some((url_part, uid_part)) = acct_key.rsplit_once('|') {
        cloud_account_cache_key(url_part, uid_part)
    } else {
        acct_key.to_string()
    }
}

fn move_default_account_dir_for_rebind(old_dir: &Path, new_dir: &Path) -> Result<(), String> {
    if old_dir == new_dir || !old_dir.exists() {
        return Ok(());
    }
    if let Some(parent) = new_dir.parent() {
        fs::create_dir_all(parent)
            .map_err(|err| format!("Could not prepare account cache folder: {err}"))?;
    }
    if new_dir.exists() {
        let backup_name = format!(".rebind_bak_{}", Uuid::new_v4().simple());
        let backup_dir = new_dir
            .parent()
            .map_or_else(|| PathBuf::from(&backup_name), |p| p.join(&backup_name));
        rename_with_retry(new_dir, &backup_dir).map_err(|err| {
            format!("Could not stage existing cache folder before switching server URL: {err}")
        })?;
        if let Err(err) = rename_with_retry(old_dir, new_dir) {
            let _ = rename_with_retry(&backup_dir, new_dir);
            return Err(format!(
                "Could not move account cache folder to the new server URL: {err}"
            ));
        }
        let _ = fs::remove_dir_all(&backup_dir);
    } else {
        rename_with_retry(old_dir, new_dir).map_err(|err| {
            format!("Could not move account cache folder to the new server URL: {err}")
        })?;
    }
    Ok(())
}

pub(crate) fn cloud_account_cache_key(server_url: &str, user_id: &str) -> String {
    let norm = normalize_server_url(server_url).unwrap_or_else(|_| server_url.trim().to_string());
    format!("{norm}|{}", sanitize_account_dir_segment(user_id))
}

const MAX_PROFILE_MIGRATION_DEPTH: usize = 16;

fn allocate_non_colliding_migration_path(dst_dir: &Path, file_name: &std::ffi::OsStr) -> PathBuf {
    let direct = dst_dir.join(file_name);
    if !direct.exists() {
        return direct;
    }
    let name_path = Path::new(file_name);
    let stem = name_path
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("item");
    let ext = name_path
        .extension()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty());
    for n in 1..=9_999_u32 {
        let candidate_name = match ext {
            Some(ext) => format!("{stem}_migrated_{n}.{ext}"),
            None => format!("{stem}_migrated_{n}"),
        };
        let candidate = dst_dir.join(candidate_name);
        if !candidate.exists() {
            return candidate;
        }
    }
    let fallback_name = match ext {
        Some(ext) => format!("{stem}_migrated_{}.{ext}", Uuid::new_v4()),
        None => format!("{stem}_migrated_{}", Uuid::new_v4()),
    };
    dst_dir.join(fallback_name)
}

fn copy_dir_recursive_merge(src: &Path, dst: &Path, depth: usize) -> std::io::Result<()> {
    if depth > MAX_PROFILE_MIGRATION_DEPTH {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!(
                "profile migration exceeded max directory depth ({MAX_PROFILE_MIGRATION_DEPTH}) at `{}`",
                src.display()
            ),
        ));
    }
    fs::create_dir_all(dst)?;
    for entry_res in fs::read_dir(src)? {
        let entry = entry_res?;
        let file_name = entry.file_name();
        if file_name == papercraft_sync::SYNC_MANIFEST_FILE {
            continue;
        }
        let file_type = entry.file_type()?;
        if file_type.is_symlink() {
            log::warn!(
                "Skipping symlink `{}` during profile migration.",
                entry.path().display()
            );
            continue;
        }
        let src_path = entry.path();
        if file_type.is_dir() {
            copy_dir_recursive_merge(&src_path, &dst.join(&file_name), depth + 1)?;
        } else if file_type.is_file() {
            let dst_path = allocate_non_colliding_migration_path(dst, &file_name);
            fs::copy(&src_path, &dst_path)?;
        }
    }
    Ok(())
}

fn migrate_local_profile_dir_to_cloud_account(
    src_dir: &Path,
    dst_dir: &Path,
) -> std::io::Result<()> {
    if src_dir == dst_dir {
        return Ok(());
    }
    if fs::symlink_metadata(src_dir)?.file_type().is_symlink() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!(
                "refusing to migrate symlinked profile directory `{}`",
                src_dir.display()
            ),
        ));
    }
    if let Some(parent) = dst_dir.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    if !dst_dir.exists() && fs::rename(src_dir, dst_dir).is_ok() {
        let stale_manifest = dst_dir.join(papercraft_sync::SYNC_MANIFEST_FILE);
        if stale_manifest.exists() {
            let _ = fs::remove_file(stale_manifest);
        }
        return Ok(());
    }
    copy_dir_recursive_merge(src_dir, dst_dir, 0)?;
    fs::remove_dir_all(src_dir)?;
    Ok(())
}

fn format_conflict_copy_title(original_title: &str, existing: &[Arc<Document>]) -> String {
    let base = strip_conflict_copy_suffix(original_title);
    let first = sanitize_notebook_title(&format!("{base} (Conflict Copy)"));
    if !existing
        .iter()
        .any(|d| d.title.eq_ignore_ascii_case(&first))
    {
        return first;
    }
    for n in 2..=99 {
        let candidate = sanitize_notebook_title(&format!("{base} (Conflict Copy {n})"));
        if !existing
            .iter()
            .any(|d| d.title.eq_ignore_ascii_case(&candidate))
        {
            return candidate;
        }
    }
    first
}

fn recover_existing_desktop_profiles(root_dir: &Path, global: &mut GlobalSyncState) -> bool {
    let profiles_root = root_dir.join(papercraft_sync::PROFILES_DIR);
    if !profiles_root.is_dir() {
        return false;
    }
    let Ok(entries) = fs::read_dir(&profiles_root) else {
        return false;
    };
    let mut found: Vec<(usize, String)> = Vec::new();
    for entry in entries.flatten().take(64) {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Some(raw_id) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if raw_id.is_empty() || sanitize_account_dir_segment(raw_id) != raw_id {
            continue;
        }
        let ncraft_count = count_ncraft_files_in_dir(&path);
        let has_data = ncraft_count > 0
            || path.join(LIBRARY_MARKER_FILE).exists()
            || path.join(STUDIO_PREFS_FILE).exists();
        if has_data {
            found.push((ncraft_count, raw_id.to_string()));
        }
    }
    if found.is_empty() {
        return false;
    }
    found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    let now = now_unix_ms();
    global.local_profiles = found
        .into_iter()
        .enumerate()
        .map(|(idx, (_, id))| LocalProfile {
            local_profile_id: id,
            nickname: if idx == 0 {
                "Personal".to_string()
            } else {
                format!("Recovered {}", idx + 1)
            },
            created_at_ms: now,
            last_used_at_ms: now,
        })
        .collect();
    if let Some(first) = global.local_profiles.first() {
        global.active_local_profile_id = first.local_profile_id.clone();
    }
    global.needs_initial_nickname = false;
    true
}

fn ensure_desktop_default_profile(
    root_dir: &Path,
    global: &mut GlobalSyncState,
    allow_disk_writes: bool,
) -> bool {
    if !global.local_profiles.is_empty() {
        let before = global.active_local_profile_id.clone();
        let resolved = ensure_default_profile_in_global(global);
        return resolved != before;
    }
    if recover_existing_desktop_profiles(root_dir, global) {
        return true;
    }
    let pid = ensure_default_profile_in_global(global);
    let target_dir = profile_library_dir(root_dir, &pid);
    if allow_disk_writes && !target_dir.exists() {
        migrate_legacy_root_library(root_dir, &target_dir);
    }
    true
}

fn has_legacy_root_library(root_dir: &Path) -> bool {
    root_dir.join(LIBRARY_MARKER_FILE).exists()
        || root_dir.join(STUDIO_PREFS_FILE).exists()
        || root_dir.join(TRASH_SUBDIR).is_dir()
        || fs::read_dir(root_dir).ok().is_some_and(|entries| {
            entries.flatten().any(|e| {
                e.path()
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| {
                        ext.eq_ignore_ascii_case("pcraft") || ext.eq_ignore_ascii_case("ncraft")
                    })
            })
        })
}

fn migrate_legacy_root_library(root_dir: &Path, target_dir: &Path) {
    if !has_legacy_root_library(root_dir) {
        return;
    }
    if let Err(err) = fs::create_dir_all(target_dir) {
        log::warn!(
            "Failed preparing profile directory `{}` during migration: {err}",
            target_dir.display()
        );
        return;
    }
    for fixed in [
        LIBRARY_MARKER_FILE,
        STUDIO_PREFS_FILE,
        papercraft_sync::SYNC_MANIFEST_FILE,
        TRASH_SUBDIR,
    ] {
        let src = root_dir.join(fixed);
        if src.exists() {
            let dst = target_dir.join(fixed);
            let res = if src.is_dir() {
                fs::rename(&src, &dst)
            } else {
                rename_with_retry(&src, &dst)
            };
            if let Err(err) = res {
                log::warn!(
                    "Failed migrating legacy item `{}` to `{}`: {err}",
                    src.display(),
                    dst.display()
                );
            }
        }
    }
    if let Ok(entries) = fs::read_dir(root_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file()
                && path
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| {
                        ext.eq_ignore_ascii_case("pcraft") || ext.eq_ignore_ascii_case("ncraft")
                    })
                && let Some(name) = path.file_name()
            {
                let dst = target_dir.join(name);
                if let Err(err) = rename_with_retry(&path, &dst) {
                    log::warn!(
                        "Failed migrating legacy notebook `{}` to `{}`: {err}",
                        path.display(),
                        dst.display()
                    );
                }
            }
        }
    }
}

pub(crate) fn migrate_web_cache_if_needed(cache: &mut WebWorkspaceCache) {
    if cache.local_profiles.is_empty()
        && !cache.global.needs_initial_nickname
        && let Some(guest_bundle) = cache.guest.take()
    {
        let pid = ensure_default_profile_in_global(&mut cache.global);
        cache.local_profiles.insert(pid, guest_bundle);
    }
    cache.version = WEB_CACHE_VERSION;
}

pub(crate) fn sanitize_global_state(global: &mut GlobalSyncState) {
    global.server_url =
        normalize_server_url(&global.server_url).unwrap_or_else(|_| DEFAULT_SERVER_URL.to_string());
    global.device_name = sanitize_device_name(&global.device_name);
    global.client_id = sanitize_client_id(&global.client_id);
    if global.client_id.is_empty() {
        global.client_id = Uuid::new_v4().to_string();
    }
    global.sanitize_release_notices();
    global.sanitize_preference_sync_flags();
    let _ = global.migrate_legacy_session();
    global.remembered_server_accounts =
        sanitize_remembered_accounts(std::mem::take(&mut global.remembered_server_accounts));
    global.cached_server_sessions =
        sanitize_cached_sessions(std::mem::take(&mut global.cached_server_sessions));
    if let ActiveWorkspaceTarget::Cloud {
        ref mut server_url,
        ref mut user_id,
    } = global.active_workspace
    {
        *server_url =
            normalize_server_url(server_url).unwrap_or_else(|_| DEFAULT_SERVER_URL.to_string());
        *user_id = user_id.trim().to_string();
        if user_id.is_empty() {
            global.active_workspace = ActiveWorkspaceTarget::Local;
        }
    }
    for prof in &mut global.local_profiles {
        prof.local_profile_id = sanitize_account_dir_segment(&prof.local_profile_id);
        prof.nickname = sanitize_profile_nickname(&prof.nickname);
    }
    global.sanitize_storage_bindings();
    if !global.server_configured
        && (!global.cached_server_sessions.is_empty()
            || !global.remembered_server_accounts.is_empty()
            || !global.server_url.eq_ignore_ascii_case(DEFAULT_SERVER_URL))
    {
        global.server_configured = true;
    }
}

fn starter_web_bundle() -> CachedLibraryBundle {
    let notebooks = starter_documents()
        .into_iter()
        .map(|mut d| {
            d.sync_active_to_pages();
            d
        })
        .collect();
    let mut prefs = UserStudioConfig::default();
    seed_starter_library_prefs(&mut prefs);
    CachedLibraryBundle {
        notebooks,
        prefs,
        ..Default::default()
    }
}

fn restore_web_bundle(bundle: &CachedLibraryBundle) -> Session {
    let docs: Vec<Arc<Document>> = bundle
        .notebooks
        .iter()
        .take(MAX_NOTEBOOKS)
        .cloned()
        .map(|mut d| {
            d.id = sanitize_notebook_id(&d.id);
            d.title = sanitize_notebook_title(&d.title);
            d.sync_active_to_pages();
            d.load_active_from_pages();
            Arc::new(d)
        })
        .collect();

    let mut session = Session {
        prefs: bundle.prefs.clone().sanitized(),
        ..Default::default()
    };
    session.apply_pen_size_preferences();
    if docs.is_empty() {
        session.notebooks.clear();
        let mut blank = Document::default();
        blank.sync_active_to_pages();
        session.doc = Arc::new(blank);
        session.active_notebook = 0;
    } else {
        let active = bundle.active_notebook.min(docs.len().saturating_sub(1));
        session.notebooks = docs;
        session.active_notebook = active;
        session.doc = Arc::clone(&session.notebooks[active]);
    }

    let count = session.notebooks.len();
    session.library.sync_len(count);
    session.trashed_notebooks = bundle
        .trash
        .iter()
        .map(|entry| {
            let mut d = entry.doc.clone();
            d.id = sanitize_notebook_id(&d.id);
            d.title = sanitize_notebook_title(&d.title);
            d.sync_active_to_pages();
            d.load_active_from_pages();
            TrashedNotebook {
                trash_id: {
                    let clean_tid = crate::web_storage::sanitize_trash_id(&entry.trash_id);
                    if clean_tid.is_empty() {
                        Uuid::new_v4().to_string()
                    } else {
                        clean_tid
                    }
                },
                doc: Arc::new(d),
                deleted_at_ms: entry.deleted_at_ms,
                path: None,
            }
        })
        .collect();
    session.cleanup_expired_trash();

    session.sync.manifest = bundle.manifest.clone();
    session.sync.manifest.migrate_if_needed();
    session.sync.slot_ids = bundle.slot_ids.clone();
    session.sync.slot_dirty_hash = bundle.slot_dirty_hash.clone();
    session.sync.slot_placeholder_blank = bundle.slot_placeholder_blank.clone();
    session.sync.prefs_dirty_pending = bundle.prefs_dirty_pending;
    session.sync.first_dirty_at_ms = bundle.last_dirty_at_ms;
    session.sync.last_dirty_at_ms = bundle.last_dirty_at_ms;
    session.ensure_sync_vec_lens(count);
    session
}

fn estimate_doc_attachment_bytes(doc: &Document) -> usize {
    let mut total = 0usize;
    for pdf in &doc.pdf_documents {
        total = total.saturating_add(pdf.bytes.len());
    }
    for tmpl in &doc.image_templates {
        total = total.saturating_add(tmpl.png_bytes.len());
    }
    if doc.pages.is_empty() {
        for img in &doc.images {
            total = total.saturating_add(img.png_bytes.len());
        }
    } else {
        for (p_idx, page) in doc.pages.iter().enumerate() {
            let images = if p_idx == doc.current_page {
                &doc.images
            } else {
                &page.images
            };
            for img in images {
                total = total.saturating_add(img.png_bytes.len());
            }
        }
    }
    total
}

fn most_recent_notebook_index(notebooks: &[Arc<Document>]) -> usize {
    notebooks
        .iter()
        .enumerate()
        .max_by(|(idx_a, da), (idx_b, db)| {
            da.updated_at_ms
                .cmp(&db.updated_at_ms)
                .then_with(|| da.created_at_ms.cmp(&db.created_at_ms))
                .then_with(|| da.meta_updated_at_ms.cmp(&db.meta_updated_at_ms))
                .then_with(|| {
                    db.title
                        .to_ascii_lowercase()
                        .cmp(&da.title.to_ascii_lowercase())
                })
                .then_with(|| db.id.cmp(&da.id))
                .then_with(|| idx_b.cmp(idx_a))
        })
        .map_or(0, |(idx, _)| idx)
}

fn slot_file_name(opt_path: &Option<PathBuf>) -> Option<String> {
    opt_path
        .as_ref()
        .and_then(|p| p.file_name())
        .map(|s| s.to_string_lossy().to_string())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::{
        MAX_NOTEBOOKS, MAX_PROFILE_MIGRATION_DEPTH, Session,
        migrate_local_profile_dir_to_cloud_account,
    };
    use papercraft_doc::{Document, NotebookCover, PenSettings, StrokeSample, UiTheme};
    use papercraft_sync::{
        ActiveAccountSession, EntitySyncStatus, FIRST_NOTEBOOK_DATA_NOTICE_REVISION,
        INFINITE_THEME_NOTICE_REVISION, RemoteNotebookUpdate, SyncCycleOutcome,
        WELCOME_BANNER_NOTICE_REVISION, resolve_account_library_dir,
    };
    use papercraft_sync_protocol::{
        RemoteNotebookRecord, SyncPullResponse, UserProfile, canonical_document_body_hash,
        canonical_document_hash, canonical_document_meta_hash,
    };
    use serde_json::json;
    use std::collections::HashMap;
    use std::fs;
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::time::Duration;

    struct TempDirGuard(PathBuf);
    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn temp_dir(label: &str) -> TempDirGuard {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let p = std::env::temp_dir().join(format!("papercraft_engine_sync_{label}_{nanos}"));
        let _ = std::fs::remove_dir_all(&p);
        TempDirGuard(p)
    }

    fn fake_account(id: &str, email: &str, username: &str) -> ActiveAccountSession {
        ActiveAccountSession {
            server_url: "http://127.0.0.1:8787".to_string(),
            user: UserProfile {
                user_id: id.to_string(),
                email: Some(email.to_string()),
                username: username.to_string(),
                display_name: username.to_string(),
                created_at_ms: 1000,
                must_change_password: false,
                e2ee_state: Default::default(),
                encryption_mode: Default::default(),
            },
            access_token: "acc-secret-token".to_string(),
            refresh_token: "ref-secret-token".to_string(),
            access_expires_at_ms: 9_999_999,
            refresh_expires_at_ms: 9_999_999,
            device_name: "TestPC".to_string(),
            last_auth_ms: 1000,
            server_id: None,
        }
    }

    fn empty_pull_for(acct: &ActiveAccountSession, cursor: u64) -> SyncPullResponse {
        SyncPullResponse {
            server_cursor: cursor,
            user: acct.user.clone(),
            notebooks: Vec::new(),
            folders: Vec::new(),
            studio_prefs: None,
            session_state: None,
            e2ee_state: Default::default(),
            encryption_mode: Default::default(),
            e2ee_key_bundle: None,
        }
    }

    fn apply_fake_upload_acks(
        session: &mut Session,
        batch: &papercraft_sync::SyncBatch,
        synced_at_ms: i64,
    ) {
        let accepted: Vec<_> = batch
            .local_docs
            .iter()
            .enumerate()
            .map(|(i, snap)| {
                let hash = if snap.content_hash.is_empty() {
                    canonical_document_hash(&snap.doc)
                } else {
                    snap.content_hash.clone()
                };
                papercraft_sync_protocol::AcceptedNotebookSync {
                    notebook_id: snap.notebook_id.clone(),
                    new_version: snap.base_version + 1,
                    cursor: (i + 1) as u64,
                    deleted: false,
                    content_hash: hash,
                    body_hash: canonical_document_body_hash(&snap.doc),
                    meta_hash: canonical_document_meta_hash(&snap.doc),
                }
            })
            .collect();
        let count = accepted.len();
        let accepted_page_hashes: std::collections::HashMap<String, Vec<String>> = batch
            .local_docs
            .iter()
            .map(|snap| {
                (
                    snap.notebook_id.clone(),
                    papercraft_sync_protocol::canonical_document_page_hashes(&snap.doc),
                )
            })
            .collect();
        let accepted_page_elements: std::collections::HashMap<
            String,
            Vec<papercraft_sync::PageElementFingerprints>,
        > = batch
            .local_docs
            .iter()
            .map(|snap| {
                (
                    snap.notebook_id.clone(),
                    papercraft_sync::compute_document_page_elements(&snap.doc),
                )
            })
            .collect();
        let server_user = session
            .active_account_session()
            .map(|s| s.user.clone())
            .unwrap_or_else(|| fake_account("user-a", "alice@example.com", "alice").user);
        session
            .apply_sync_outcome(SyncCycleOutcome {
                new_cursor: count as u64,
                refreshed_session: None,
                server_user,
                accepted_uploads: accepted,
                accepted_page_hashes,
                accepted_page_elements,
                rebased_docs: std::collections::HashMap::new(),
                rebased_ancestors: std::collections::HashMap::new(),
                accepted_folders: Vec::new(),
                cleared_tombstones: Vec::new(),
                downloaded_updates: Vec::new(),
                conflict_updates: Vec::new(),
                downloaded_folders: Vec::new(),
                updated_prefs: None,
                ack_prefs: None,
                updated_session_state: None,
                ack_session_state: None,
                pushed_count: count,
                pulled_count: 0,
                synced_at_ms,
            })
            .unwrap();
    }

    fn has_notebook_title(session: &Session, title: &str) -> bool {
        session.notebooks.iter().any(|n| n.title == title)
    }

    #[test]
    fn offline_first_cloud_session_caches_locally_across_restart_and_forget_wipes_cache() {
        let dir = temp_dir("offline_first_desktop");
        let mut session = Session::open_desktop_library(dir.0.clone());
        session
            .execute(
                "profile.completeFirstAccess",
                &json!({ "nickname": "Personal" }),
            )
            .unwrap();
        session
            .execute("notebook.create", &json!({ "title": "Offline Sketchbook" }))
            .unwrap();

        let acct = fake_account("user-a", "alice@example.com", "alice");
        let remote_doc = Document {
            id: "nb-remote-1".to_string(),
            title: "Cloud Lecture Notes".to_string(),
            ..Default::default()
        };
        let remote_hash = canonical_document_hash(&remote_doc);
        let pull = SyncPullResponse {
            server_cursor: 4,
            user: acct.user.clone(),
            notebooks: vec![RemoteNotebookRecord {
                notebook_id: "nb-remote-1".to_string(),
                version: 2,
                cursor: 4,
                deleted: false,
                updated_at_ms: 2000,
                deleted_at_ms: None,
                title: "Cloud Lecture Notes".to_string(),
                content_hash: remote_hash,
                body_hash: canonical_document_body_hash(&remote_doc),
                meta_hash: canonical_document_meta_hash(&remote_doc),
                meta_updated_at_ms: 2000,
                document: Some(remote_doc),
                encrypted_blob_b64: None,
                ciphertext_sha256: None,
            }],
            folders: Vec::new(),
            studio_prefs: None,
            session_state: None,
            e2ee_state: Default::default(),
            encryption_mode: Default::default(),
            e2ee_key_bundle: None,
        };

        session.enter_online_server_session(acct.clone(), pull);
        assert!(session.is_signed_in());
        assert!(session.is_viewing_cloud());
        let acct_dir = resolve_account_library_dir(&dir.0, "http://127.0.0.1:8787", "user-a");
        assert_eq!(session.library_dir(), Some(acct_dir.as_path()));
        assert!(has_notebook_title(&session, "Cloud Lecture Notes"));
        assert!(!has_notebook_title(&session, "Offline Sketchbook"));
        assert_eq!(session.cloud_pending_changes_count(), 0);
        assert_eq!(session.notebook_sync_status(0), EntitySyncStatus::Synced);

        // Creating a notebook while offline enters local queue and persists under the server account cache dir.
        session
            .execute(
                "notebook.create",
                &json!({ "title": "Queued Offline Note" }),
            )
            .unwrap();
        let batch = session.prepare_sync_batch().unwrap();
        assert!(!batch.force_overwrite);
        assert_eq!(batch.local_docs.len(), 1);
        assert!(acct_dir.is_dir());

        // Reopening desktop while offline restores the Offline-First cloud session and pending queue!
        drop(session);
        let mut reopened = Session::open_desktop_library(dir.0.clone());
        assert!(reopened.is_signed_in());
        assert!(reopened.is_viewing_cloud());
        assert!(has_notebook_title(&reopened, "Cloud Lecture Notes"));
        assert!(has_notebook_title(&reopened, "Queued Offline Note"));
        assert!(
            reopened.server_account_pending_changes_count("http://127.0.0.1:8787", "user-a") >= 1
        );

        // Switching to local keeps the cloud session cached for offline reopening later.
        let pid = reopened
            .saved_local_profiles()
            .first()
            .unwrap()
            .local_profile_id
            .clone();
        reopened.switch_to_local_profile(&pid).unwrap();
        assert!(!reopened.is_viewing_cloud());
        assert!(reopened.has_cached_server_account("http://127.0.0.1:8787", "user-a"));
        assert!(
            reopened.server_account_pending_changes_count("http://127.0.0.1:8787", "user-a") >= 1
        );

        // Forgetting the server account deletes ONLY its local cache directory and shortcut.
        assert!(
            reopened
                .execute(
                    "profile.forgetServerAccount",
                    &json!({ "serverUrl": "http://127.0.0.1:8787", "userId": "user-a" })
                )
                .unwrap()["forgotten"]
                .as_bool()
                .unwrap()
        );
        assert!(reopened.remembered_server_accounts().is_empty());
        assert!(!reopened.has_cached_server_account("http://127.0.0.1:8787", "user-a"));
        assert!(!acct_dir.exists());
    }

    #[test]
    fn switching_between_local_and_cached_server_preserves_both_workspaces() {
        let dir = temp_dir("offline_switch");
        let mut session = Session::open_desktop_library(dir.0.clone());
        session
            .execute(
                "profile.completeFirstAccess",
                &json!({ "nickname": "Personal" }),
            )
            .unwrap();
        let personal_id = session
            .active_local_profile()
            .unwrap()
            .local_profile_id
            .clone();
        session
            .execute("notebook.create", &json!({ "title": "Personal Idea" }))
            .unwrap();

        let acct = fake_account("user-sw", "sw@example.com", "switcher");
        session.enter_online_server_session(acct.clone(), empty_pull_for(&acct, 1));
        session
            .execute("notebook.create", &json!({ "title": "Cached Cloud Note" }))
            .unwrap();
        assert!(session.is_viewing_cloud());

        // Switching to a local account persists the cloud workspace and keeps it cached.
        session.switch_to_local_profile(&personal_id).unwrap();
        assert!(!session.is_signed_in());
        assert!(!session.is_viewing_cloud());
        assert!(has_notebook_title(&session, "Personal Idea"));
        assert!(!has_notebook_title(&session, "Cached Cloud Note"));
        assert_eq!(session.remembered_server_accounts().len(), 1);
        assert!(session.has_cached_server_account("http://127.0.0.1:8787", "user-sw"));

        // `profile.switch target=cloud` re-enters the cached server account without needing network!
        session
            .execute(
                "profile.switch",
                &json!({
                    "target": "cloud",
                    "serverUrl": "http://127.0.0.1:8787",
                    "userId": "user-sw"
                }),
            )
            .unwrap();
        assert!(session.is_signed_in());
        assert!(session.is_viewing_cloud());
        assert!(has_notebook_title(&session, "Cached Cloud Note"));
        assert!(!has_notebook_title(&session, "Personal Idea"));
    }

    #[test]
    fn page_level_three_way_merge_combines_disjoint_pages_and_creates_copy_on_same_page_collision()
    {
        let mut session = Session::default();
        let acct = fake_account("user-b", "bob@example.com", "bob");
        session.enter_online_server_session(acct.clone(), empty_pull_for(&acct, 0));

        let page0 = papercraft_doc::NotebookPage::new(
            1404,
            1872,
            papercraft_doc::PaperTemplate::RuledNarrow,
            papercraft_doc::PaperColor::PureWhite,
        );
        let page1 = papercraft_doc::NotebookPage::new(
            1404,
            1872,
            papercraft_doc::PaperTemplate::RuledNarrow,
            papercraft_doc::PaperColor::PureWhite,
        );
        let mut base = Document {
            id: "nb-merge".to_string(),
            title: "Shared Notes".to_string(),
            cover: NotebookCover::Terracotta,
            pages: vec![page0, page1],
            current_page: 0,
            meta_updated_at_ms: 1000,
            ..Default::default()
        };
        base.load_active_from_pages();
        let base_hash = canonical_document_hash(&base);
        let base_page_hashes = papercraft_sync_protocol::canonical_document_page_hashes(&base);

        // Pull version 1 with 2 pages.
        session
            .apply_sync_outcome(SyncCycleOutcome {
                new_cursor: 1,
                refreshed_session: None,
                server_user: acct.user.clone(),
                accepted_uploads: Vec::new(),
                accepted_page_hashes: Default::default(),
                accepted_page_elements: Default::default(),
                rebased_docs: Default::default(),
                rebased_ancestors: Default::default(),
                accepted_folders: Vec::new(),
                cleared_tombstones: Vec::new(),
                downloaded_updates: vec![RemoteNotebookUpdate {
                    notebook_id: "nb-merge".to_string(),
                    version: 1,
                    cursor: 1,
                    deleted: false,
                    updated_at_ms: 1000,
                    deleted_at_ms: None,
                    content_hash: base_hash,
                    body_hash: canonical_document_body_hash(&base),
                    meta_hash: canonical_document_meta_hash(&base),
                    meta_updated_at_ms: 1000,
                    document: Some(base.clone()),
                    page_hashes: base_page_hashes,
                }],
                conflict_updates: Vec::new(),
                downloaded_folders: Vec::new(),
                updated_prefs: None,
                ack_prefs: None,
                updated_session_state: None,
                ack_session_state: None,
                pushed_count: 0,
                pulled_count: 1,
                synced_at_ms: 1000,
            })
            .unwrap();

        // Device A (this session) draws offline on Page 0.
        session.commit_raw_stroke(
            PenSettings::ball_pen(),
            vec![
                StrokeSample::from_xy_pressure(20.0, 20.0, 0.5),
                StrokeSample::from_xy_pressure(60.0, 60.0, 0.7),
            ],
        );

        // Device B (remote conflict) edited Page 1 instead!
        let mut remote_diff_page = base.clone();
        let rsid = remote_diff_page.alloc_stroke_id();
        let rpts = vec![
            StrokeSample::from_xy_pressure(200.0, 200.0, 0.5),
            StrokeSample::from_xy_pressure(240.0, 240.0, 0.8),
        ];
        remote_diff_page.pages[1]
            .strokes
            .push(Arc::new(papercraft_doc::InkStroke::new(
                rsid,
                PenSettings::fountain_pen(),
                rpts.clone(),
                rpts,
            )));
        remote_diff_page.load_active_from_pages();
        let remote_diff_hash = canonical_document_hash(&remote_diff_page);
        let remote_diff_pages =
            papercraft_sync_protocol::canonical_document_page_hashes(&remote_diff_page);

        session
            .apply_sync_outcome(SyncCycleOutcome {
                new_cursor: 2,
                refreshed_session: None,
                server_user: acct.user.clone(),
                accepted_uploads: Vec::new(),
                accepted_page_hashes: Default::default(),
                accepted_page_elements: Default::default(),
                rebased_docs: Default::default(),
                rebased_ancestors: Default::default(),
                accepted_folders: Vec::new(),
                cleared_tombstones: Vec::new(),
                downloaded_updates: Vec::new(),
                conflict_updates: vec![RemoteNotebookUpdate {
                    notebook_id: "nb-merge".to_string(),
                    version: 2,
                    cursor: 2,
                    deleted: false,
                    updated_at_ms: 2000,
                    deleted_at_ms: None,
                    content_hash: remote_diff_hash,
                    body_hash: canonical_document_body_hash(&remote_diff_page),
                    meta_hash: canonical_document_meta_hash(&remote_diff_page),
                    meta_updated_at_ms: 2000,
                    document: Some(remote_diff_page.clone()),
                    page_hashes: remote_diff_pages.clone(),
                }],
                downloaded_folders: Vec::new(),
                updated_prefs: None,
                ack_prefs: None,
                updated_session_state: None,
                ack_session_state: None,
                pushed_count: 0,
                pulled_count: 1,
                synced_at_ms: 2500,
            })
            .unwrap();

        // Both Page 0 and Page 1 edits survived cleanly with zero Conflict Copy!
        assert_eq!(session.notebooks.len(), 1);
        assert_eq!(session.notebooks[0].pages[0].strokes.len(), 1);
        assert_eq!(session.notebooks[0].pages[1].strokes.len(), 1);
        assert!(session.take_last_conflict_notice().is_some());

        // Concurrent independent strokes on Page 0 ALSO merge at the element level cleanly!
        let mut remote_same_page = remote_diff_page;
        let csid = remote_same_page.alloc_stroke_id();
        let cpts = vec![
            StrokeSample::from_xy_pressure(300.0, 300.0, 0.6),
            StrokeSample::from_xy_pressure(340.0, 340.0, 0.8),
        ];
        remote_same_page.pages[0]
            .strokes
            .push(Arc::new(papercraft_doc::InkStroke::new(
                csid,
                PenSettings::fountain_pen(),
                cpts.clone(),
                cpts,
            )));
        remote_same_page.load_active_from_pages();
        let remote_same_hash = canonical_document_hash(&remote_same_page);
        let remote_same_pages =
            papercraft_sync_protocol::canonical_document_page_hashes(&remote_same_page);

        session
            .apply_sync_outcome(SyncCycleOutcome {
                new_cursor: 3,
                refreshed_session: None,
                server_user: acct.user.clone(),
                accepted_uploads: Vec::new(),
                accepted_page_hashes: Default::default(),
                accepted_page_elements: Default::default(),
                rebased_docs: Default::default(),
                rebased_ancestors: Default::default(),
                accepted_folders: Vec::new(),
                cleared_tombstones: Vec::new(),
                downloaded_updates: Vec::new(),
                conflict_updates: vec![RemoteNotebookUpdate {
                    notebook_id: "nb-merge".to_string(),
                    version: 3,
                    cursor: 3,
                    deleted: false,
                    updated_at_ms: 3000,
                    deleted_at_ms: None,
                    content_hash: remote_same_hash,
                    body_hash: canonical_document_body_hash(&remote_same_page),
                    meta_hash: canonical_document_meta_hash(&remote_same_page),
                    meta_updated_at_ms: 3000,
                    document: Some(remote_same_page.clone()),
                    page_hashes: remote_same_pages,
                }],
                downloaded_folders: Vec::new(),
                updated_prefs: None,
                ack_prefs: None,
                updated_session_state: None,
                ack_session_state: None,
                pushed_count: 0,
                pulled_count: 1,
                synced_at_ms: 3500,
            })
            .unwrap();

        assert_eq!(session.notebooks.len(), 1);
        assert_eq!(session.notebooks[0].pages[0].strokes.len(), 2);
        assert_eq!(session.notebooks[0].pages[1].strokes.len(), 1);

        // Now simulate a true irreconcilable collision on Page 0 properties (conflicting templates).
        {
            let doc = Arc::make_mut(&mut session.notebooks[0]);
            doc.pages[0].paper_template = papercraft_doc::PaperTemplate::Grid;
            doc.load_active_from_pages();
        }
        session.doc = Arc::clone(&session.notebooks[0]);

        let mut remote_prop_conflict = remote_same_page;
        remote_prop_conflict.pages[0].paper_template = papercraft_doc::PaperTemplate::Dotted;
        remote_prop_conflict.load_active_from_pages();
        let remote_prop_hash = canonical_document_hash(&remote_prop_conflict);
        let remote_prop_pages =
            papercraft_sync_protocol::canonical_document_page_hashes(&remote_prop_conflict);

        session
            .apply_sync_outcome(SyncCycleOutcome {
                new_cursor: 4,
                refreshed_session: None,
                server_user: acct.user,
                accepted_uploads: Vec::new(),
                accepted_page_hashes: Default::default(),
                accepted_page_elements: Default::default(),
                rebased_docs: Default::default(),
                rebased_ancestors: Default::default(),
                accepted_folders: Vec::new(),
                cleared_tombstones: Vec::new(),
                downloaded_updates: Vec::new(),
                conflict_updates: vec![RemoteNotebookUpdate {
                    notebook_id: "nb-merge".to_string(),
                    version: 4,
                    cursor: 4,
                    deleted: false,
                    updated_at_ms: 4000,
                    deleted_at_ms: None,
                    content_hash: remote_prop_hash,
                    body_hash: canonical_document_body_hash(&remote_prop_conflict),
                    meta_hash: canonical_document_meta_hash(&remote_prop_conflict),
                    meta_updated_at_ms: 4000,
                    document: Some(remote_prop_conflict),
                    page_hashes: remote_prop_pages,
                }],
                downloaded_folders: Vec::new(),
                updated_prefs: None,
                ack_prefs: None,
                updated_session_state: None,
                ack_session_state: None,
                pushed_count: 0,
                pulled_count: 1,
                synced_at_ms: 4500,
            })
            .unwrap();

        assert_eq!(session.notebooks.len(), 2);
        assert!(has_notebook_title(&session, "Shared Notes (Conflict Copy)"));
    }

    #[test]
    fn web_cache_persists_offline_first_cloud_workspace_and_forget_clears_only_that_account() {
        let mut session = Session::open_web_cache(None);
        session
            .execute(
                "profile.completeFirstAccess",
                &json!({ "nickname": "WebMe" }),
            )
            .unwrap();
        let start_count = session.notebooks.len();
        session
            .execute("notebook.create", &json!({ "title": "Web Local Note" }))
            .unwrap();
        assert_eq!(session.notebooks.len(), start_count + 1);

        let acct = fake_account("web-u1", "web@example.com", "web_user");
        let cloud_doc = Document {
            id: "cloud-1".to_string(),
            title: "Synced Cloud Note".to_string(),
            ..Default::default()
        };
        let pull = SyncPullResponse {
            server_cursor: 3,
            user: acct.user.clone(),
            notebooks: vec![RemoteNotebookRecord {
                notebook_id: "cloud-1".to_string(),
                version: 1,
                cursor: 3,
                deleted: false,
                updated_at_ms: 1000,
                deleted_at_ms: None,
                title: "Synced Cloud Note".to_string(),
                content_hash: canonical_document_hash(&cloud_doc),
                body_hash: canonical_document_body_hash(&cloud_doc),
                meta_hash: canonical_document_meta_hash(&cloud_doc),
                meta_updated_at_ms: 1000,
                document: Some(cloud_doc),
                encrypted_blob_b64: None,
                ciphertext_sha256: None,
            }],
            folders: Vec::new(),
            studio_prefs: None,
            session_state: None,
            e2ee_state: Default::default(),
            encryption_mode: Default::default(),
            e2ee_key_bundle: None,
        };
        session.enter_online_server_session(acct, pull);
        session
            .execute("notebook.create", &json!({ "title": "Queued Web Note" }))
            .unwrap();

        let cached_json = session.export_web_cache_json().unwrap();
        assert!(cached_json.contains("Synced Cloud Note"));
        assert!(cached_json.contains("Queued Web Note"));
        assert!(cached_json.contains("web@example.com"));

        // Reloading browser restores Offline-First cloud session and pending queue!
        let mut reloaded = Session::open_web_cache(Some(&cached_json));
        assert!(reloaded.is_signed_in());
        assert!(reloaded.is_viewing_cloud());
        assert!(has_notebook_title(&reloaded, "Synced Cloud Note"));
        assert!(has_notebook_title(&reloaded, "Queued Web Note"));
        assert_eq!(reloaded.remembered_server_accounts().len(), 1);
        assert!(
            reloaded.server_account_pending_changes_count("http://127.0.0.1:8787", "web-u1") >= 1
        );

        // Forgetting the server account removes ONLY its cache and restores local profile.
        assert!(
            reloaded
                .execute(
                    "profile.forgetServerAccount",
                    &json!({ "serverUrl": "http://127.0.0.1:8787", "userId": "web-u1" })
                )
                .unwrap()["forgotten"]
                .as_bool()
                .unwrap()
        );
        assert!(!reloaded.is_viewing_cloud());
        assert!(!reloaded.has_cached_server_account("http://127.0.0.1:8787", "web-u1"));
        assert!(reloaded.remembered_server_accounts().is_empty());
    }

    #[test]
    fn local_account_conversion_uploads_everything_and_keeps_offline_first_cache() {
        let dir = temp_dir("convert_local");
        let mut session = Session::open_desktop_library(dir.0.clone());
        session
            .execute(
                "profile.completeFirstAccess",
                &json!({ "nickname": "Bruno" }),
            )
            .unwrap();
        let bruno_id = session
            .active_local_profile()
            .unwrap()
            .local_profile_id
            .clone();
        session
            .execute("library.folder.create", &json!({ "path": "Physics" }))
            .unwrap();
        session
            .execute(
                "notebook.create",
                &json!({ "title": "Mechanics", "folder_path": "Physics" }),
            )
            .unwrap();
        session
            .execute("theme.set", &json!({ "theme": "Dark" }))
            .unwrap();
        let bruno_dir = papercraft_sync::profile_library_dir(&dir.0, &bruno_id);
        assert!(bruno_dir.is_dir());

        let (nick, batch) = session
            .prepare_local_account_conversion_batch(&bruno_id)
            .unwrap();
        assert_eq!(nick, "Bruno");
        assert!(batch.force_overwrite);
        assert_eq!(batch.local_docs.len(), 1);
        assert_eq!(batch.local_docs[0].doc.title, "Mechanics");
        assert_eq!(batch.folder_changes.len(), 1);
        assert_eq!(batch.folder_changes[0].path, "Physics");
        assert_eq!(
            batch
                .prefs_push
                .as_ref()
                .unwrap()
                .prefs
                .as_ref()
                .unwrap()
                .theme,
            UiTheme::Light
        );
        assert!(bruno_dir.is_dir());

        let acct = fake_account("user-bruno", "bruno@example.com", "bruno");
        let uploaded_doc = batch.local_docs[0].doc.clone();
        let pull = SyncPullResponse {
            server_cursor: 1,
            user: acct.user.clone(),
            notebooks: vec![RemoteNotebookRecord {
                notebook_id: uploaded_doc.id.clone(),
                version: 1,
                cursor: 1,
                deleted: false,
                updated_at_ms: 500,
                deleted_at_ms: None,
                title: uploaded_doc.title.clone(),
                content_hash: canonical_document_hash(&uploaded_doc),
                body_hash: canonical_document_body_hash(&uploaded_doc),
                meta_hash: canonical_document_meta_hash(&uploaded_doc),
                meta_updated_at_ms: 500,
                document: Some(uploaded_doc),
                encrypted_blob_b64: None,
                ciphertext_sha256: None,
            }],
            folders: Vec::new(),
            studio_prefs: None,
            session_state: None,
            e2ee_state: Default::default(),
            encryption_mode: Default::default(),
            e2ee_key_bundle: None,
        };
        session.complete_local_account_conversion(&bruno_id, acct, pull);

        assert!(!bruno_dir.exists());
        assert!(!session.has_saved_local_accounts());
        assert!(session.local_profiles().is_empty());
        assert!(session.is_viewing_cloud());
        assert!(has_notebook_title(&session, "Mechanics"));
        let cloud_dir = resolve_account_library_dir(&dir.0, "http://127.0.0.1:8787", "user-bruno");
        assert!(
            cloud_dir.is_dir(),
            "local notebooks must remain on device as the Offline-First server cache"
        );
        assert_eq!(session.library_dir(), Some(cloud_dir.as_path()));
        assert_eq!(session.prefs.theme, UiTheme::Dark);

        // Signing out when 0 local accounts remain requires starting a fresh local session.
        let has_locals = session.sign_out_from_server_session();
        assert!(!has_locals);
        assert!(session.needs_initial_nickname());
    }

    #[test]
    fn first_access_nickname_and_local_discovery_report_work_end_to_end() {
        let dir = temp_dir("first_access");
        let mut session = Session::open_desktop_library(dir.0.clone());
        assert!(session.needs_initial_nickname());
        assert!(!session.has_saved_local_accounts());
        let before = session.local_discovery_report();
        assert_eq!(before.unsynced_local_accounts, 0);
        assert_eq!(before.total_local_notebooks, 0);

        assert!(
            session
                .execute("profile.completeFirstAccess", &json!({ "nickname": "   " }))
                .is_err()
        );
        assert!(session.needs_initial_nickname());

        session
            .execute(
                "profile.completeFirstAccess",
                &json!({ "nickname": "Bruno" }),
            )
            .unwrap();
        assert!(!session.needs_initial_nickname());
        assert!(session.has_saved_local_accounts());
        assert_eq!(session.active_local_profile().unwrap().nickname, "Bruno");

        let after = session.local_discovery_report();
        assert_eq!(after.unsynced_local_accounts, 1);
        assert_eq!(after.total_local_notebooks, session.notebooks.len());
        drop(session);

        let reopened = Session::open_desktop_library(dir.0.clone());
        assert!(!reopened.needs_initial_nickname());
        assert_eq!(reopened.active_local_profile().unwrap().nickname, "Bruno");
    }

    #[test]
    fn welcome_banner_shows_once_per_user_unless_revision_bumped_on_desktop_and_web() {
        let ephemeral = Session::default();
        assert!(!ephemeral.should_show_welcome_banner());

        let dir = temp_dir("welcome_banner");
        let mut desktop = Session::open_desktop_library(dir.0.clone());
        assert!(desktop.should_show_welcome_banner());
        desktop
            .execute("profile.dismissWelcomeBanner", &json!({}))
            .unwrap();
        assert!(!desktop.should_show_welcome_banner());
        assert_eq!(
            desktop.welcome_banner_seen_version(),
            Some(env!("CARGO_PKG_VERSION"))
        );
        assert_eq!(
            desktop.welcome_banner_seen_revision(),
            WELCOME_BANNER_NOTICE_REVISION
        );
        drop(desktop);

        let reopened_desktop = Session::open_desktop_library(dir.0.clone());
        assert!(!reopened_desktop.should_show_welcome_banner());
        // Explicit future reactivation requires bumping the notice revision.
        assert!(
            reopened_desktop
                .should_show_welcome_banner_for_revision(WELCOME_BANNER_NOTICE_REVISION + 1)
        );
        drop(reopened_desktop);

        // Existing users from prior releases (either `seen = true` alone or an older `seen_version`
        // without `seen_revision`) do not see the banner again on normal app updates.
        for (seen_version, label) in [(None, "legacy bool"), (Some("0.8.3"), "prior version")] {
            let mut legacy = papercraft_sync::load_global_state(&dir.0);
            legacy.welcome_banner_seen = true;
            legacy.welcome_banner_seen_version = seen_version.map(str::to_string);
            legacy.welcome_banner_seen_revision = 0;
            papercraft_sync::save_global_state(&dir.0, &legacy).unwrap();
            let mut updated = Session::open_desktop_library(dir.0.clone());
            assert!(
                !updated.should_show_welcome_banner(),
                "{label} should stay dismissed across normal updates"
            );
            assert!(
                updated.should_show_welcome_banner_for_revision(WELCOME_BANNER_NOTICE_REVISION + 1),
                "{label} should reactivate when revision is bumped"
            );
            updated.dismiss_welcome_banner_for_revision(WELCOME_BANNER_NOTICE_REVISION + 1);
            assert!(
                !updated
                    .should_show_welcome_banner_for_revision(WELCOME_BANNER_NOTICE_REVISION + 1)
            );
        }

        let mut web = Session::open_web_cache(None);
        assert!(web.should_show_welcome_banner());
        web.execute("profile.dismissWelcomeBanner", &json!({}))
            .unwrap();
        assert!(!web.should_show_welcome_banner());
        let saved_web = web.export_web_cache_json().unwrap();
        let reopened_web = Session::open_web_cache(Some(&saved_web));
        assert!(!reopened_web.should_show_welcome_banner());
        assert!(
            reopened_web
                .should_show_welcome_banner_for_revision(WELCOME_BANNER_NOTICE_REVISION + 1)
        );
    }

    #[test]
    fn first_notebook_data_notice_shows_once_per_user_unless_revision_bumped_on_desktop_and_web() {
        let ephemeral = Session::default();
        assert!(!ephemeral.should_show_first_notebook_data_notice());

        let dir = temp_dir("first_notebook_data_notice");
        let mut desktop = Session::open_desktop_library(dir.0.clone());
        assert!(desktop.should_show_first_notebook_data_notice());
        desktop
            .execute("profile.dismissFirstNotebookDataNotice", &json!({}))
            .unwrap();
        assert!(!desktop.should_show_first_notebook_data_notice());
        assert_eq!(
            desktop.first_notebook_data_notice_seen_version(),
            Some(env!("CARGO_PKG_VERSION"))
        );
        assert_eq!(
            desktop.first_notebook_data_notice_seen_revision(),
            FIRST_NOTEBOOK_DATA_NOTICE_REVISION
        );
        drop(desktop);

        let reopened_desktop = Session::open_desktop_library(dir.0.clone());
        assert!(!reopened_desktop.should_show_first_notebook_data_notice());
        assert!(
            reopened_desktop.should_show_first_notebook_data_notice_for_revision(
                FIRST_NOTEBOOK_DATA_NOTICE_REVISION + 1
            )
        );
        drop(reopened_desktop);

        for (seen_version, label) in [(None, "legacy bool"), (Some("0.8.3"), "prior version")] {
            let mut legacy = papercraft_sync::load_global_state(&dir.0);
            legacy.first_notebook_data_notice_seen = true;
            legacy.first_notebook_data_notice_seen_version = seen_version.map(str::to_string);
            legacy.first_notebook_data_notice_seen_revision = 0;
            papercraft_sync::save_global_state(&dir.0, &legacy).unwrap();
            let mut updated = Session::open_desktop_library(dir.0.clone());
            assert!(
                !updated.should_show_first_notebook_data_notice(),
                "{label} should stay dismissed across normal updates"
            );
            assert!(
                updated.should_show_first_notebook_data_notice_for_revision(
                    FIRST_NOTEBOOK_DATA_NOTICE_REVISION + 1
                ),
                "{label} should reactivate when revision is bumped"
            );
            updated.dismiss_first_notebook_data_notice_for_revision(
                FIRST_NOTEBOOK_DATA_NOTICE_REVISION + 1,
            );
            assert!(
                !updated.should_show_first_notebook_data_notice_for_revision(
                    FIRST_NOTEBOOK_DATA_NOTICE_REVISION + 1
                )
            );
        }

        let mut web = Session::open_web_cache(None);
        assert!(web.should_show_first_notebook_data_notice());
        web.execute("profile.dismissFirstNotebookDataNotice", &json!({}))
            .unwrap();
        assert!(!web.should_show_first_notebook_data_notice());
        assert_eq!(
            web.first_notebook_data_notice_seen_version(),
            Some(env!("CARGO_PKG_VERSION"))
        );
        let saved_web = web.export_web_cache_json().unwrap();
        let reopened_web = Session::open_web_cache(Some(&saved_web));
        assert!(!reopened_web.should_show_first_notebook_data_notice());
        assert!(
            reopened_web.should_show_first_notebook_data_notice_for_revision(
                FIRST_NOTEBOOK_DATA_NOTICE_REVISION + 1
            )
        );
    }

    #[test]
    fn infinite_theme_notice_shows_once_per_user_unless_revision_bumped_on_desktop_and_web() {
        let ephemeral = Session::default();
        assert!(!ephemeral.should_show_infinite_theme_notice());

        let dir = temp_dir("infinite_theme_notice");
        let mut desktop = Session::open_desktop_library(dir.0.clone());
        assert!(desktop.should_show_infinite_theme_notice());
        desktop
            .execute("profile.dismissInfiniteThemeNotice", &json!({}))
            .unwrap();
        assert!(!desktop.should_show_infinite_theme_notice());
        assert_eq!(
            desktop.infinite_theme_notice_seen_version(),
            Some(env!("CARGO_PKG_VERSION"))
        );
        assert_eq!(
            desktop.infinite_theme_notice_seen_revision(),
            INFINITE_THEME_NOTICE_REVISION
        );
        drop(desktop);

        let reopened_desktop = Session::open_desktop_library(dir.0.clone());
        assert!(!reopened_desktop.should_show_infinite_theme_notice());
        assert!(
            reopened_desktop
                .should_show_infinite_theme_notice_for_revision(INFINITE_THEME_NOTICE_REVISION + 1)
        );
        drop(reopened_desktop);

        for (seen_version, seen_revision, label) in [
            (None, 0, "legacy bool"),
            (Some("0.8.3"), 0, "prior version"),
            (Some("0.15.0"), 1, "revision 1"),
        ] {
            let mut prior = papercraft_sync::load_global_state(&dir.0);
            prior.infinite_theme_notice_seen = true;
            prior.infinite_theme_notice_seen_version = seen_version.map(str::to_string);
            prior.infinite_theme_notice_seen_revision = seen_revision;
            papercraft_sync::save_global_state(&dir.0, &prior).unwrap();
            let mut reactivated = Session::open_desktop_library(dir.0.clone());
            assert!(
                reactivated.should_show_infinite_theme_notice(),
                "{label} should reactivate for revision {INFINITE_THEME_NOTICE_REVISION}"
            );
            reactivated.dismiss_infinite_theme_notice();
            assert!(
                !reactivated.should_show_infinite_theme_notice(),
                "{label} should stay dismissed once active revision is seen"
            );
            assert_eq!(
                reactivated.infinite_theme_notice_seen_revision(),
                INFINITE_THEME_NOTICE_REVISION
            );
            assert!(
                reactivated.should_show_infinite_theme_notice_for_revision(
                    INFINITE_THEME_NOTICE_REVISION + 1
                ),
                "{label} should reactivate when revision is bumped"
            );
            reactivated
                .dismiss_infinite_theme_notice_for_revision(INFINITE_THEME_NOTICE_REVISION + 1);
            assert!(!reactivated.should_show_infinite_theme_notice_for_revision(
                INFINITE_THEME_NOTICE_REVISION + 1
            ));
        }

        let mut current = papercraft_sync::load_global_state(&dir.0);
        current.infinite_theme_notice_seen = true;
        current.infinite_theme_notice_seen_version = Some(env!("CARGO_PKG_VERSION").to_string());
        current.infinite_theme_notice_seen_revision = INFINITE_THEME_NOTICE_REVISION;
        papercraft_sync::save_global_state(&dir.0, &current).unwrap();
        let reopened_current = Session::open_desktop_library(dir.0.clone());
        assert!(!reopened_current.should_show_infinite_theme_notice());
        drop(reopened_current);

        let mut web = Session::open_web_cache(None);
        assert!(web.should_show_infinite_theme_notice());
        web.execute("profile.dismissInfiniteThemeNotice", &json!({}))
            .unwrap();
        assert!(!web.should_show_infinite_theme_notice());
        assert_eq!(
            web.infinite_theme_notice_seen_version(),
            Some(env!("CARGO_PKG_VERSION"))
        );
        let saved_web = web.export_web_cache_json().unwrap();
        let reopened_web = Session::open_web_cache(Some(&saved_web));
        assert!(!reopened_web.should_show_infinite_theme_notice());
        assert!(
            reopened_web
                .should_show_infinite_theme_notice_for_revision(INFINITE_THEME_NOTICE_REVISION + 1)
        );
    }

    #[test]
    fn package_export_and_import_restore_all_notebooks_trash_and_prefs() {
        let dir_a = temp_dir("pkg_src");
        let mut src = Session::open_desktop_library(dir_a.0.clone());
        src.execute(
            "profile.completeFirstAccess",
            &json!({ "nickname": "Bruno" }),
        )
        .unwrap();
        src.execute(
            "notebook.create",
            &json!({ "title": "Math", "folder_path": "School" }),
        )
        .unwrap();
        src.execute("notebook.create", &json!({ "title": "Draft To Trash" }))
            .unwrap();
        let trash_idx = src
            .notebooks
            .iter()
            .position(|d| d.title == "Draft To Trash")
            .unwrap();
        src.execute("notebook.delete", &json!({ "index": trash_idx }))
            .unwrap();
        src.execute("library.folder.create", &json!({ "path": "School" }))
            .unwrap();
        src.execute("theme.set", &json!({ "theme": "Dark" }))
            .unwrap();

        let pkg_path = dir_a.0.join("full_backup.pcraftpkg");
        let export_res = src
            .execute(
                "package.export",
                &json!({ "path": pkg_path.to_string_lossy() }),
            )
            .unwrap();
        assert!(export_res["bytes"].as_u64().unwrap() > 0);

        let dir_b = temp_dir("pkg_dst");
        let mut dst = Session::open_desktop_library(dir_b.0.clone());
        dst.execute(
            "profile.completeFirstAccess",
            &json!({ "nickname": "Alyx" }),
        )
        .unwrap();
        let import_res = dst
            .execute(
                "package.import",
                &json!({ "path": pkg_path.to_string_lossy() }),
            )
            .unwrap();
        assert!(import_res["importedNotebooks"].as_u64().unwrap() >= 1);
        assert_eq!(import_res["importedTrashed"], 1);
        assert!(dst.notebooks.iter().any(|n| n.title == "Math"));
        assert!(
            dst.trashed_notebooks
                .iter()
                .any(|t| t.doc.title == "Draft To Trash")
        );
        assert!(dst.prefs.library_folders.iter().any(|f| f == "School"));
        assert_eq!(dst.prefs.theme, papercraft_doc::UiTheme::Dark);
    }

    #[test]
    fn profile_commands_create_switch_rename_and_delete_local_profiles() {
        let dir = temp_dir("profile_cmds");
        let mut session = Session::open_desktop_library(dir.0.clone());
        session
            .execute(
                "profile.completeFirstAccess",
                &json!({ "nickname": "Primary" }),
            )
            .unwrap();
        let primary_id = session
            .active_local_profile()
            .unwrap()
            .local_profile_id
            .clone();
        session
            .execute("notebook.create", &json!({ "title": "Primary Note" }))
            .unwrap();

        let created_test = session
            .execute(
                "profile.create",
                &json!({ "nickname": "test", "switchNow": true }),
            )
            .unwrap();
        let test_id = created_test["localProfileId"].as_str().unwrap().to_string();
        assert_eq!(session.active_local_profile().unwrap().nickname, "test");
        assert!(!session.notebooks.iter().any(|n| n.title == "Primary Note"));

        let created_test2 = session
            .execute(
                "profile.create",
                &json!({ "nickname": "test2", "switch_now": false }),
            )
            .unwrap();
        let test2_id = created_test2["localProfileId"]
            .as_str()
            .unwrap()
            .to_string();
        assert_eq!(session.active_local_profile().unwrap().nickname, "test");

        session
            .execute("profile.switch", &json!({ "profileId": test2_id }))
            .unwrap();
        assert_eq!(session.active_local_profile().unwrap().nickname, "test2");

        session
            .execute(
                "profile.switch",
                &json!({ "target": "local", "profile_id": primary_id }),
            )
            .unwrap();
        assert_eq!(session.active_local_profile().unwrap().nickname, "Primary");
        assert!(session.notebooks.iter().any(|n| n.title == "Primary Note"));

        session
            .execute(
                "profile.rename",
                &json!({ "profileId": test2_id, "nickname": "Work" }),
            )
            .unwrap();
        assert!(
            session
                .local_profiles()
                .iter()
                .any(|p| p.local_profile_id == test2_id && p.nickname == "Work")
        );

        session
            .execute("profile.delete", &json!({ "profileId": test2_id }))
            .unwrap();
        assert!(
            !session
                .local_profiles()
                .iter()
                .any(|p| p.local_profile_id == test2_id)
        );
        let _ = test_id;
    }

    #[test]
    fn local_discovery_report_counts_without_creating_missing_profile_dirs() {
        let dir = temp_dir("discovery_no_mkdir");
        let mut session = Session::open_desktop_library(dir.0.clone());
        session
            .execute(
                "profile.completeFirstAccess",
                &json!({ "nickname": "Primary" }),
            )
            .unwrap();
        let primary_count = session.notebooks.len();

        let uninitialized = session.create_local_profile("Unused", false).unwrap();
        let uninitialized_dir =
            papercraft_sync::profile_library_dir(&dir.0, &uninitialized.local_profile_id);
        assert!(!uninitialized_dir.exists());

        let secondary = session.create_local_profile("School", true).unwrap();
        session
            .execute("notebook.create", &json!({ "title": "Calculus" }))
            .unwrap();
        let school_count = session.notebooks.len();

        let report = session.local_discovery_report();
        assert_eq!(report.unsynced_local_accounts, 3);
        assert_eq!(report.total_local_notebooks, primary_count + school_count);
        assert!(
            !uninitialized_dir.exists(),
            "local_discovery_report must never create missing profile directories on disk"
        );
        assert_ne!(secondary.local_profile_id, uninitialized.local_profile_id);
    }

    #[test]
    fn merge_studio_prefs_uses_newer_sticker_folder_metadata() {
        let mut target = papercraft_doc::UserStudioConfig::default();
        target.saved_elements.push(papercraft_doc::SavedElement {
            id: "el_shared".to_string(),
            name: "Shared".to_string(),
            folder_path: Some("Old".to_string()),
            updated_at_ms: 10,
            shapes: vec![papercraft_doc::GeometricShape::default()],
            ..papercraft_doc::SavedElement::default()
        });
        let mut incoming = papercraft_doc::UserStudioConfig {
            sticker_folders: vec!["New".to_string()],
            ..papercraft_doc::UserStudioConfig::default()
        };
        incoming.saved_elements.push(papercraft_doc::SavedElement {
            id: "el_shared".to_string(),
            name: "Shared".to_string(),
            folder_path: Some("New".to_string()),
            updated_at_ms: 20,
            shapes: vec![papercraft_doc::GeometricShape::default()],
            ..papercraft_doc::SavedElement::default()
        });
        super::merge_studio_prefs(&mut target, incoming, false);
        assert_eq!(target.saved_elements[0].folder_path.as_deref(), Some("New"));

        let mut older = papercraft_doc::UserStudioConfig::default();
        older.saved_elements.push(papercraft_doc::SavedElement {
            id: "el_shared".to_string(),
            folder_path: Some("Old".to_string()),
            updated_at_ms: 5,
            shapes: vec![papercraft_doc::GeometricShape::default()],
            ..papercraft_doc::SavedElement::default()
        });
        super::merge_studio_prefs(&mut target, older, false);
        assert_eq!(target.saved_elements[0].folder_path.as_deref(), Some("New"));
    }

    #[test]
    fn merge_studio_prefs_propagates_pen_smoothings_on_overwrite() {
        let mut target = papercraft_doc::UserStudioConfig::default();
        let mut incoming = papercraft_doc::UserStudioConfig::default();
        incoming.pen_smoothings[papercraft_doc::PenKind::FountainPen.index()] =
            papercraft_doc::StabilizationPreset::CurvedBezier
                .to_smoothing_config_with_strength(0.75);
        incoming.toolbar_position = papercraft_doc::ToolbarPosition::Left;
        super::merge_studio_prefs(&mut target, incoming.clone(), false);
        assert_eq!(
            target.pen_smoothings[papercraft_doc::PenKind::FountainPen.index()].strength_percent(),
            50
        );
        assert_eq!(
            target.toolbar_position,
            papercraft_doc::ToolbarPosition::Top
        );
        incoming.canvas_page_mode = papercraft_doc::CanvasPageMode::Blueprint;
        incoming.hidden_toolbar_tools = vec![
            papercraft_doc::ToolbarTool::Eraser,
            papercraft_doc::ToolbarTool::Ruler,
        ];
        incoming.enabled_optional_toolbar_tools = vec![
            papercraft_doc::ToolbarTool::ShapeRectangle,
            papercraft_doc::ToolbarTool::ShapeTriangle,
        ];
        incoming.toolbar_tool_order = papercraft_doc::sanitize_toolbar_tool_order(&[
            papercraft_doc::ToolbarTool::Select,
            papercraft_doc::ToolbarTool::BrushPen,
            papercraft_doc::ToolbarTool::FountainPen,
        ]);
        incoming.pen_pointer_style = papercraft_doc::PenPointerStyle::Crosshair;
        incoming.pen_pointer_scale = 1.65;
        incoming.hide_pointer_while_writing = true;
        super::merge_studio_prefs(&mut target, incoming.clone(), false);
        assert_eq!(
            target.canvas_page_mode,
            papercraft_doc::CanvasPageMode::InfiniteFlow
        );
        assert!(target.hidden_toolbar_tools.is_empty());
        assert!(target.enabled_optional_toolbar_tools.is_empty());
        assert!(target.toolbar_tool_order.is_empty());
        assert_eq!(
            target.pen_pointer_style,
            papercraft_doc::PenPointerStyle::NibRing
        );
        assert!((target.pen_pointer_scale - 1.0).abs() < 1e-6);
        assert!(!target.hide_pointer_while_writing);
        super::merge_studio_prefs(&mut target, incoming.clone(), true);
        assert_eq!(
            target.canvas_page_mode,
            papercraft_doc::CanvasPageMode::Blueprint
        );
        assert_eq!(
            target.hidden_toolbar_tools,
            vec![
                papercraft_doc::ToolbarTool::Eraser,
                papercraft_doc::ToolbarTool::Ruler,
            ]
        );
        assert_eq!(
            target.enabled_optional_toolbar_tools,
            vec![
                papercraft_doc::ToolbarTool::ShapeRectangle,
                papercraft_doc::ToolbarTool::ShapeTriangle,
            ]
        );
        assert_eq!(target.toolbar_tool_order, incoming.toolbar_tool_order);
        assert_eq!(
            target.pen_pointer_style,
            papercraft_doc::PenPointerStyle::Crosshair
        );
        assert!((target.pen_pointer_scale - 1.65).abs() < 1e-6);
        assert!(target.hide_pointer_while_writing);
        assert_eq!(
            target.pen_smoothings[papercraft_doc::PenKind::FountainPen.index()].preset(),
            papercraft_doc::StabilizationPreset::CurvedBezier
        );
        assert_eq!(
            target.pen_smoothings[papercraft_doc::PenKind::FountainPen.index()].strength_percent(),
            75
        );
        assert_eq!(
            target.toolbar_position,
            papercraft_doc::ToolbarPosition::Left
        );
        assert!(target.toolbar_position_customized);

        let mut uncustomized_phone = papercraft_doc::UserStudioConfig {
            toolbar_position: papercraft_doc::ToolbarPosition::Left,
            toolbar_position_customized: false,
            ..Default::default()
        };
        assert!(super::prefs_matches_default_ignoring_uncustomized_toolbar(
            &uncustomized_phone
        ));
        uncustomized_phone.toolbar_position_customized = true;
        assert!(!super::prefs_matches_default_ignoring_uncustomized_toolbar(
            &uncustomized_phone
        ));

        let mut pinned_target = papercraft_doc::UserStudioConfig::default();
        let pinned_incoming = papercraft_doc::UserStudioConfig {
            dock_presets_pinned: true,
            show_sticker_names: false,
            ..Default::default()
        };
        super::merge_studio_prefs(&mut pinned_target, pinned_incoming, true);
        assert!(pinned_target.dock_presets_pinned);
        assert!(!pinned_target.show_sticker_names);
    }

    #[test]
    fn merge_studio_prefs_merges_default_and_recent_fonts() {
        let mut font_target = papercraft_doc::UserStudioConfig {
            recent_fonts: vec!["Georgia".to_string()],
            ..Default::default()
        };
        let font_incoming = papercraft_doc::UserStudioConfig {
            default_text_font: papercraft_doc::TextFontChoice::System("Verdana".to_string()),
            recent_fonts: vec!["georgia".to_string(), "Verdana".to_string()],
            ..Default::default()
        };
        super::merge_studio_prefs(&mut font_target, font_incoming.clone(), false);
        assert_eq!(
            font_target.default_text_font,
            papercraft_doc::TextFontChoice::System("Verdana".to_string())
        );
        assert_eq!(
            font_target.recent_fonts,
            vec!["Georgia".to_string(), "Verdana".to_string()]
        );

        let mut font_keep = papercraft_doc::UserStudioConfig {
            default_text_font: papercraft_doc::TextFontChoice::BuiltIn(
                papercraft_doc::TextFont::Monospace,
            ),
            ..Default::default()
        };
        super::merge_studio_prefs(&mut font_keep, font_incoming.clone(), false);
        assert_eq!(
            font_keep.default_text_font,
            papercraft_doc::TextFontChoice::BuiltIn(papercraft_doc::TextFont::Monospace)
        );
        super::merge_studio_prefs(&mut font_keep, font_incoming, true);
        assert_eq!(
            font_keep.default_text_font,
            papercraft_doc::TextFontChoice::System("Verdana".to_string())
        );
        assert_eq!(
            font_keep.recent_fonts,
            vec!["georgia".to_string(), "Verdana".to_string()]
        );
    }

    #[test]
    fn off_ui_hashing_and_mid_upload_edits_stay_accurate() {
        let mut session = Session::default();
        let acct = fake_account("user-hash", "cloud@example.com", "hashuser");
        let doc = Document {
            id: "nb-1".to_string(),
            title: "Cloud Note".to_string(),
            ..Default::default()
        };
        let pull = SyncPullResponse {
            server_cursor: 1,
            user: acct.user.clone(),
            notebooks: vec![RemoteNotebookRecord {
                notebook_id: "nb-1".to_string(),
                version: 1,
                cursor: 1,
                deleted: false,
                updated_at_ms: 1000,
                deleted_at_ms: None,
                title: "Cloud Note".to_string(),
                content_hash: canonical_document_hash(&doc),
                body_hash: canonical_document_body_hash(&doc),
                meta_hash: canonical_document_meta_hash(&doc),
                meta_updated_at_ms: 1000,
                document: Some(doc),
                encrypted_blob_b64: None,
                ciphertext_sha256: None,
            }],
            folders: Vec::new(),
            studio_prefs: None,
            session_state: None,
            e2ee_state: Default::default(),
            encryption_mode: Default::default(),
            e2ee_key_bundle: None,
        };
        session.enter_online_server_session(acct, pull);
        assert_eq!(session.cloud_pending_changes_count(), 0);
        assert_eq!(session.dirty_sync_estimated_payload_bytes(), 0);

        // Attach a 5 MiB PDF payload to verify byte estimation before upload.
        let mut big_doc = (*session.notebooks[0]).clone();
        big_doc.pdf_documents.push(papercraft_doc::EmbeddedPdf {
            name: "Lecture.pdf".to_string(),
            bytes: std::sync::Arc::new(vec![0u8; 5 * 1024 * 1024]),
        });
        session.notebooks[0] = std::sync::Arc::new(big_doc);
        session.doc = std::sync::Arc::clone(&session.notebooks[0]);
        session.sync_mark_slot_dirty(0);

        assert_eq!(
            session.dirty_sync_estimated_payload_bytes(),
            5 * 1024 * 1024
        );

        let batch = session.prepare_sync_batch().unwrap();
        assert_eq!(batch.local_docs.len(), 1);
        assert!(
            batch.local_docs[0].content_hash.is_empty(),
            "prepare_sync_batch must defer SHA-256 computation to the background worker"
        );

        // Simulate user drawing another stroke while the previous push is still in flight.
        session
            .execute(
                "stroke.draw",
                &json!({
                    "points": [
                        { "x": 10.0, "y": 10.0, "pressure": 0.5 },
                        { "x": 20.0, "y": 20.0, "pressure": 0.5 }
                    ]
                }),
            )
            .unwrap();

        // ACK the older in-flight snapshot: the newer mid-upload edit must keep the notebook dirty!
        apply_fake_upload_acks(&mut session, &batch, 2000);
        assert_eq!(session.cloud_pending_changes_count(), 1);
        assert!(session.last_dirty_at_ms().is_some());

        // Second push uploads the mid-flight edit cleanly and clears dirty state.
        let batch2 = session.prepare_sync_batch().unwrap();
        assert_eq!(batch2.local_docs.len(), 1);
        apply_fake_upload_acks(&mut session, &batch2, 3000);
        assert_eq!(session.cloud_pending_changes_count(), 0);
        assert_eq!(session.last_dirty_at_ms(), None);
        assert_eq!(session.dirty_sync_estimated_payload_bytes(), 0);
    }

    #[test]
    fn offline_edits_to_synced_cloud_notebook_persist_dirty_queue_across_switch_and_restart() {
        // Desktop persistence check
        let root = std::env::temp_dir().join(format!(
            "papercraft-offline-dirty-desk-{}",
            uuid::Uuid::new_v4()
        ));
        let mut session = Session::open_desktop_library(root.clone());
        let local_prof = session.complete_first_access_nickname("Alex").unwrap();
        let acct = fake_account("u-queue", "queue@example.com", "queue");
        let synced_doc = Document {
            id: "nb-synced".to_string(),
            title: "Existing Cloud".to_string(),
            ..Default::default()
        };
        let pull = SyncPullResponse {
            server_cursor: 1,
            user: acct.user.clone(),
            notebooks: vec![RemoteNotebookRecord {
                notebook_id: "nb-synced".to_string(),
                version: 1,
                cursor: 1,
                deleted: false,
                updated_at_ms: 1000,
                deleted_at_ms: None,
                title: "Existing Cloud".to_string(),
                content_hash: canonical_document_hash(&synced_doc),
                body_hash: canonical_document_body_hash(&synced_doc),
                meta_hash: canonical_document_meta_hash(&synced_doc),
                meta_updated_at_ms: 1000,
                document: Some(synced_doc),
                encrypted_blob_b64: None,
                ciphertext_sha256: None,
            }],
            folders: Vec::new(),
            studio_prefs: None,
            session_state: None,
            e2ee_state: Default::default(),
            encryption_mode: Default::default(),
            e2ee_key_bundle: None,
        };
        session.enter_online_server_session(acct, pull);
        assert_eq!(session.cloud_pending_changes_count(), 0);

        // Edit the already-synced notebook while offline and switch away before any batch push runs.
        session
            .execute(
                "stroke.draw",
                &json!({
                    "points": [
                        { "x": 4.0, "y": 4.0, "pressure": 0.5 },
                        { "x": 14.0, "y": 14.0, "pressure": 0.5 }
                    ]
                }),
            )
            .unwrap();
        assert_eq!(session.cloud_pending_changes_count(), 1);
        session.flush_for_exit();
        session
            .switch_to_local_profile(&local_prof.local_profile_id)
            .unwrap();
        drop(session);

        let mut reopened = Session::open_desktop_library(root.clone());
        assert_eq!(
            reopened.server_account_pending_changes_count("http://127.0.0.1:8787", "u-queue"),
            1
        );
        reopened
            .switch_to_cached_server_account("http://127.0.0.1:8787", "u-queue")
            .unwrap();
        assert_eq!(reopened.cloud_pending_changes_count(), 1);
        let batch = reopened.prepare_sync_batch().unwrap();
        assert_eq!(batch.local_docs.len(), 1);
        let _ = std::fs::remove_dir_all(&root);

        // Web persistence check
        let mut web = Session::open_web_cache(None);
        let web_local = web.complete_first_access_nickname("WebUser").unwrap();
        let web_acct = fake_account("u-webq", "webq@example.com", "webq");
        let web_doc = Document {
            id: "nb-web-synced".to_string(),
            title: "Web Cloud".to_string(),
            ..Default::default()
        };
        let web_pull = SyncPullResponse {
            server_cursor: 1,
            user: web_acct.user.clone(),
            notebooks: vec![RemoteNotebookRecord {
                notebook_id: "nb-web-synced".to_string(),
                version: 1,
                cursor: 1,
                deleted: false,
                updated_at_ms: 1000,
                deleted_at_ms: None,
                title: "Web Cloud".to_string(),
                content_hash: canonical_document_hash(&web_doc),
                body_hash: canonical_document_body_hash(&web_doc),
                meta_hash: canonical_document_meta_hash(&web_doc),
                meta_updated_at_ms: 1000,
                document: Some(web_doc),
                encrypted_blob_b64: None,
                ciphertext_sha256: None,
            }],
            folders: Vec::new(),
            studio_prefs: None,
            session_state: None,
            e2ee_state: Default::default(),
            encryption_mode: Default::default(),
            e2ee_key_bundle: None,
        };
        web.enter_online_server_session(web_acct, web_pull);
        web.execute(
            "stroke.draw",
            &json!({
                "points": [
                    { "x": 8.0, "y": 8.0, "pressure": 0.5 },
                    { "x": 18.0, "y": 18.0, "pressure": 0.5 }
                ]
            }),
        )
        .unwrap();
        let exported = web.export_web_cache_json().unwrap();
        web.switch_to_local_profile(&web_local.local_profile_id)
            .unwrap();
        assert_eq!(
            web.server_account_pending_changes_count("http://127.0.0.1:8787", "u-webq"),
            1
        );

        let web_reopened = Session::open_web_cache(Some(&exported));
        assert!(web_reopened.is_viewing_cloud());
        assert_eq!(web_reopened.cloud_pending_changes_count(), 1);
    }

    #[test]
    fn reauthenticating_expired_session_keeps_offline_edits_without_false_conflicts() {
        let mut session = Session::open_web_cache(None);
        let acct = fake_account("u-exp", "expired@example.com", "expired");
        let synced_doc = Document {
            id: "nb-exp".to_string(),
            title: "Lecture Notes".to_string(),
            pages: vec![
                papercraft_doc::NotebookPage::new(
                    1000,
                    1400,
                    papercraft_doc::PaperTemplate::Blank,
                    papercraft_doc::PaperColor::default(),
                ),
                papercraft_doc::NotebookPage::new(
                    1000,
                    1400,
                    papercraft_doc::PaperTemplate::RuledNarrow,
                    papercraft_doc::PaperColor::default(),
                ),
            ],
            ..Default::default()
        };
        let remote_record = RemoteNotebookRecord {
            notebook_id: "nb-exp".to_string(),
            version: 1,
            cursor: 1,
            deleted: false,
            updated_at_ms: 1000,
            deleted_at_ms: None,
            title: "Lecture Notes".to_string(),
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
            user: acct.user.clone(),
            notebooks: vec![remote_record.clone()],
            folders: Vec::new(),
            studio_prefs: None,
            session_state: None,
            e2ee_state: Default::default(),
            encryption_mode: Default::default(),
            e2ee_key_bundle: None,
        };
        session.enter_online_server_session(acct.clone(), pull);
        assert_eq!(session.cloud_pending_changes_count(), 0);

        // Token expires and user continues editing offline (including deleting a page & attaching a PDF).
        session.record_session_expired("Session expired".to_string());
        assert!(session.is_session_expired());

        let mut edited = (*session.notebooks[0]).clone();
        edited.title = "Edited Offline".to_string();
        edited.pages.pop();
        edited.pdf_documents.push(papercraft_doc::EmbeddedPdf {
            name: "Slides.pdf".to_string(),
            bytes: std::sync::Arc::new(b"%PDF-1.4\n".to_vec()),
        });
        edited.sync_active_to_pages();
        session.notebooks[0] = std::sync::Arc::new(edited);
        session.doc = std::sync::Arc::clone(&session.notebooks[0]);
        session.sync_mark_slot_dirty(0);

        // User enters password again: server returns the unchanged v1 record in initial_pull.
        let reauth_pull = SyncPullResponse {
            server_cursor: 1,
            user: acct.user.clone(),
            notebooks: vec![remote_record],
            folders: Vec::new(),
            studio_prefs: None,
            session_state: None,
            e2ee_state: Default::default(),
            encryption_mode: Default::default(),
            e2ee_key_bundle: None,
        };
        session.enter_online_server_session(acct, reauth_pull);

        assert!(!session.is_session_expired());
        assert_eq!(
            session.notebooks.len(),
            1,
            "re-auth must NOT create a spurious Conflict Copy when the server version did not change"
        );
        assert_eq!(session.notebooks[0].title, "Edited Offline");
        assert_eq!(session.notebooks[0].pages.len(), 1);
        assert_eq!(session.notebooks[0].pdf_documents.len(), 1);
        assert_eq!(session.cloud_pending_changes_count(), 1);
        assert!(session.last_dirty_at_ms().is_some());
        let batch = session.prepare_sync_batch().unwrap();
        assert_eq!(batch.local_docs.len(), 1);
        assert_eq!(batch.local_docs[0].base_version, 1);
    }

    #[test]
    fn web_sign_out_then_switch_to_local_preserves_local_notebooks() {
        let mut session = Session::open_web_cache(None);
        session
            .execute(
                "profile.completeFirstAccess",
                &json!({ "nickname": "OfflineNote" }),
            )
            .unwrap();
        session
            .execute("notebook.create", &json!({ "title": "My Local Journal" }))
            .unwrap();
        let local_id = session
            .active_local_profile()
            .unwrap()
            .local_profile_id
            .clone();

        let acct = fake_account("u-signout", "cloud@example.com", "clouduser");
        let cloud_doc = Document {
            id: "nb-cloud-only".to_string(),
            title: "Cloud Only Doc".to_string(),
            ..Default::default()
        };
        let pull = SyncPullResponse {
            server_cursor: 1,
            user: acct.user.clone(),
            notebooks: vec![RemoteNotebookRecord {
                notebook_id: "nb-cloud-only".to_string(),
                version: 1,
                cursor: 1,
                deleted: false,
                updated_at_ms: 1000,
                deleted_at_ms: None,
                title: "Cloud Only Doc".to_string(),
                content_hash: canonical_document_hash(&cloud_doc),
                body_hash: canonical_document_body_hash(&cloud_doc),
                meta_hash: canonical_document_meta_hash(&cloud_doc),
                meta_updated_at_ms: 1000,
                document: Some(cloud_doc),
                encrypted_blob_b64: None,
                ciphertext_sha256: None,
            }],
            folders: Vec::new(),
            studio_prefs: None,
            session_state: None,
            e2ee_state: Default::default(),
            encryption_mode: Default::default(),
            e2ee_key_bundle: None,
        };
        session.enter_online_server_session(acct, pull);
        assert!(has_notebook_title(&session, "Cloud Only Doc"));
        assert!(!has_notebook_title(&session, "My Local Journal"));

        assert!(session.sign_out_from_server_session());
        assert!(!session.has_loaded_workspace());

        // Switching back into the existing local account must still have My Local Journal intact.
        session.switch_to_local_profile(&local_id).unwrap();
        assert!(session.has_loaded_workspace());
        assert!(has_notebook_title(&session, "My Local Journal"));
        assert!(!has_notebook_title(&session, "Cloud Only Doc"));
    }

    #[test]
    fn direct_cloud_to_cloud_switch_preserves_account_a_pending_and_isolates_web_deltas() {
        let mut session = Session::open_web_cache(None);
        let acct_a = fake_account("u-a", "alice@example.com", "alice");
        session.enter_online_server_session(acct_a.clone(), empty_pull_for(&acct_a, 0));
        session
            .execute("notebook.create", &json!({ "title": "Alice Unsynced" }))
            .unwrap();
        assert_eq!(session.cloud_pending_changes_count(), 1);

        let acct_b = fake_account("u-b", "bob@example.com", "bob");
        let bob_doc = Document {
            id: "nb-bob".to_string(),
            title: "Bob Synced".to_string(),
            ..Default::default()
        };
        let pull_b = SyncPullResponse {
            server_cursor: 2,
            user: acct_b.user.clone(),
            notebooks: vec![RemoteNotebookRecord {
                notebook_id: "nb-bob".to_string(),
                version: 1,
                cursor: 2,
                deleted: false,
                updated_at_ms: 1000,
                deleted_at_ms: None,
                title: "Bob Synced".to_string(),
                content_hash: canonical_document_hash(&bob_doc),
                body_hash: canonical_document_body_hash(&bob_doc),
                meta_hash: canonical_document_meta_hash(&bob_doc),
                meta_updated_at_ms: 1000,
                document: Some(bob_doc),
                encrypted_blob_b64: None,
                ciphertext_sha256: None,
            }],
            folders: Vec::new(),
            studio_prefs: None,
            session_state: None,
            e2ee_state: Default::default(),
            encryption_mode: Default::default(),
            e2ee_key_bundle: None,
        };
        session.enter_online_server_session(acct_b, pull_b);

        assert_eq!(session.notebooks.len(), 1);
        assert_eq!(session.notebooks[0].title, "Bob Synced");
        assert_eq!(
            session.server_account_notebook_count(&acct_a.server_url, "u-a"),
            1
        );
        assert_eq!(
            session.server_account_pending_changes_count(&acct_a.server_url, "u-a"),
            1
        );

        let exported = session.export_web_cache_json().unwrap();
        let reopened = Session::open_web_cache(Some(&exported));
        assert_eq!(
            reopened.server_account_notebook_count(&acct_a.server_url, "u-a"),
            1
        );
        assert_eq!(
            reopened.server_account_pending_changes_count(&acct_a.server_url, "u-a"),
            1
        );
        assert_eq!(
            reopened
                .active_account_session()
                .map(|s| s.user.user_id.as_str()),
            Some("u-b")
        );
    }

    #[test]
    fn apply_sync_outcome_rejects_mismatched_user_id() {
        let mut session = Session::open_web_cache(None);
        let acct_b = fake_account("u-b", "bob@example.com", "bob");
        let pull_b = empty_pull_for(&acct_b, 0);
        session.enter_online_server_session(acct_b, pull_b);

        let alice_doc = Document {
            id: "nb-alice".to_string(),
            title: "Stale Alice Doc".to_string(),
            ..Default::default()
        };
        let stale_outcome = SyncCycleOutcome {
            new_cursor: 10,
            refreshed_session: None,
            server_user: fake_account("u-a", "alice@example.com", "alice").user,
            accepted_uploads: Vec::new(),
            accepted_page_hashes: std::collections::HashMap::new(),
            accepted_page_elements: std::collections::HashMap::new(),
            rebased_docs: std::collections::HashMap::new(),
            rebased_ancestors: std::collections::HashMap::new(),
            accepted_folders: Vec::new(),
            cleared_tombstones: Vec::new(),
            downloaded_updates: vec![papercraft_sync::RemoteNotebookUpdate {
                notebook_id: "nb-alice".to_string(),
                version: 1,
                cursor: 10,
                deleted: false,
                updated_at_ms: 1000,
                deleted_at_ms: None,
                content_hash: canonical_document_hash(&alice_doc),
                body_hash: canonical_document_body_hash(&alice_doc),
                meta_hash: canonical_document_meta_hash(&alice_doc),
                meta_updated_at_ms: 1000,
                document: Some(alice_doc),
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
        };
        let err = session.apply_sync_outcome(stale_outcome).unwrap_err();
        assert!(err.contains("different server account"), "{err}");
        assert!(!has_notebook_title(&session, "Stale Alice Doc"));
    }

    #[test]
    fn startup_picker_preference_command_persists_across_reopen() {
        let dir = temp_dir("startup_picker_pref");
        let mut session = Session::open_desktop_library(dir.0.clone());
        assert!(session.skip_account_picker_on_startup());
        assert!(session.needs_initial_nickname());
        assert!(
            !session.has_any_saved_accounts() && !session.should_show_startup_account_picker(),
            "clean first-time install with 0 saved accounts must use the simple nickname prompt, not the account picker"
        );

        session
            .execute(
                "profile.completeFirstAccess",
                &json!({ "nickname": "Alex" }),
            )
            .unwrap();
        assert!(session.has_any_saved_accounts());
        assert!(!session.should_show_startup_account_picker());

        session
            .execute("profile.setStartupPicker", &json!({ "skip": false }))
            .unwrap();
        assert!(!session.skip_account_picker_on_startup());
        assert!(session.should_show_startup_account_picker());
        drop(session);

        let mut reopened = Session::open_desktop_library(dir.0.clone());
        assert!(!reopened.skip_account_picker_on_startup());
        assert!(reopened.should_show_startup_account_picker());

        reopened
            .execute("profile.setStartupPicker", &json!({ "skip": true }))
            .unwrap();
        assert!(reopened.skip_account_picker_on_startup());
        assert!(!reopened.should_show_startup_account_picker());
        drop(reopened);

        let reopened_skip = Session::open_desktop_library(dir.0.clone());
        assert!(reopened_skip.skip_account_picker_on_startup());
        assert!(!reopened_skip.should_show_startup_account_picker());
    }

    #[test]
    fn pdf_import_sets_timestamps_and_marks_new_cloud_slot_dirty() {
        let mut session = Session::open_web_cache(None);
        let acct = fake_account("u-pdf", "pdf@example.com", "pdfuser");
        session.enter_online_server_session(acct.clone(), empty_pull_for(&acct, 0));

        // Minimal 1-page valid PDF payload.
        let mut pdf = Vec::new();
        pdf.extend_from_slice(b"%PDF-1.4\n");
        let o1 = pdf.len();
        pdf.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
        let o2 = pdf.len();
        pdf.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n");
        let o3 = pdf.len();
        pdf.extend_from_slice(
            b"3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] >>\nendobj\n",
        );
        let xref = pdf.len();
        pdf.extend_from_slice(
            format!(
                "xref\n0 4\n0000000000 65535 f \n{o1:010} 00000 n \n{o2:010} 00000 n \n{o3:010} 00000 n \n"
            )
            .as_bytes(),
        );
        pdf.extend_from_slice(
            format!("trailer\n<< /Size 4 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
        );

        let prepared = crate::prepare_pdf_import_from_bytes(
            pdf,
            Some("English for Everyone.pdf".to_string()),
            crate::PdfImportMode::NewNotebook,
        )
        .expect("prepare minimal pdf");
        session
            .apply_prepared_pdf_import(prepared, false, false)
            .expect("apply async pdf import");

        assert_eq!(session.notebooks.len(), 1);
        assert!(session.doc.created_at_ms > 0);
        assert!(session.doc.updated_at_ms > 0);
        assert!(session.doc.meta_updated_at_ms > 0);
        assert_eq!(session.cloud_pending_changes_count(), 1);
        assert!(session.last_dirty_at_ms().is_some());
    }

    #[test]
    fn prepare_local_conversion_preserves_timestamps_and_backfills_zero() {
        let dir = temp_dir("conversion_preserve_ts");
        let mut session = Session::open_desktop_library(dir.0.clone());
        session
            .execute(
                "profile.completeFirstAccess",
                &json!({ "nickname": "Alex" }),
            )
            .unwrap();
        let pid = session
            .active_local_profile()
            .expect("active local profile")
            .local_profile_id
            .clone();

        let mut older = Document {
            id: "nb-daily".to_string(),
            title: "Daily Notebook".to_string(),
            created_at_ms: 1_000,
            updated_at_ms: 2_000,
            meta_updated_at_ms: 2_000,
            ..Default::default()
        };
        older.sync_active_to_pages();
        let mut newer = Document {
            id: "nb-english".to_string(),
            title: "English Grammar".to_string(),
            created_at_ms: 3_000,
            updated_at_ms: 8_000,
            meta_updated_at_ms: 8_000,
            ..Default::default()
        };
        newer.sync_active_to_pages();
        let mut zeroed = Document {
            id: "nb-zero".to_string(),
            title: "Zero Timestamp".to_string(),
            created_at_ms: 0,
            updated_at_ms: 0,
            meta_updated_at_ms: 0,
            ..Default::default()
        };
        zeroed.sync_active_to_pages();

        session.notebooks = vec![Arc::new(older), Arc::new(newer), Arc::new(zeroed)];
        session.doc = Arc::clone(&session.notebooks[0]);
        session.library.sync_len(3);
        session.sync_reconcile_slots();
        session.flush_active_workspace_to_storage();

        let (_target_pid, conv_batch) = session
            .prepare_local_account_conversion_batch(&pid)
            .expect("conversion batch");
        let find_doc = |id: &str| {
            conv_batch
                .local_docs
                .iter()
                .find(|snap| snap.notebook_id == id)
                .map(|snap| &snap.doc)
                .expect("converted doc")
        };
        assert_eq!(find_doc("nb-daily").updated_at_ms, 2_000);
        assert_eq!(find_doc("nb-english").updated_at_ms, 8_000);
        assert!(find_doc("nb-zero").updated_at_ms > 8_000);
        assert!(find_doc("nb-zero").created_at_ms > 0);
    }

    #[test]
    fn fresh_cloud_login_picks_most_recent_notebook_instead_of_oldest_cursor() {
        let mut session = Session::open_web_cache(None);
        let acct = fake_account("u-recent", "recent@example.com", "recent");

        let mut old_doc = Document {
            id: "nb-old".to_string(),
            title: "Daily Notebook".to_string(),
            created_at_ms: 1_000,
            updated_at_ms: 1_000,
            meta_updated_at_ms: 1_000,
            ..Default::default()
        };
        old_doc.sync_active_to_pages();

        let mut recent_doc = Document {
            id: "nb-recent".to_string(),
            title: "English Grammar".to_string(),
            created_at_ms: 5_000,
            updated_at_ms: 9_000,
            meta_updated_at_ms: 9_000,
            ..Default::default()
        };
        recent_doc.sync_active_to_pages();

        let pull = SyncPullResponse {
            server_cursor: 2,
            user: acct.user.clone(),
            notebooks: vec![
                RemoteNotebookRecord {
                    notebook_id: old_doc.id.clone(),
                    version: 1,
                    cursor: 1,
                    deleted: false,
                    updated_at_ms: 9_999,
                    deleted_at_ms: None,
                    title: old_doc.title.clone(),
                    content_hash: canonical_document_hash(&old_doc),
                    body_hash: canonical_document_body_hash(&old_doc),
                    meta_hash: canonical_document_meta_hash(&old_doc),
                    meta_updated_at_ms: 1_000,
                    document: Some(old_doc),
                    encrypted_blob_b64: None,
                    ciphertext_sha256: None,
                },
                RemoteNotebookRecord {
                    notebook_id: recent_doc.id.clone(),
                    version: 1,
                    cursor: 2,
                    deleted: false,
                    updated_at_ms: 9_999,
                    deleted_at_ms: None,
                    title: recent_doc.title.clone(),
                    content_hash: canonical_document_hash(&recent_doc),
                    body_hash: canonical_document_body_hash(&recent_doc),
                    meta_hash: canonical_document_meta_hash(&recent_doc),
                    meta_updated_at_ms: 9_000,
                    document: Some(recent_doc),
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

        session.enter_online_server_session(acct, pull);
        assert_eq!(session.notebooks.len(), 2);
        assert_eq!(
            session.notebooks[session.active_notebook].id, "nb-recent",
            "fresh cloud login must select most recently modified notebook for Recent badge"
        );
    }

    #[test]
    fn apply_remote_upsert_reconciles_timestamps_on_matching_hash_and_migrates_v2_manifest() {
        let dir = temp_dir("manifest_v2_reconcile");
        let acct = fake_account("u-reconcile", "rec@example.com", "reconcile");
        let lib_dir = papercraft_sync::account_library_dir(&dir.0, &acct.user.user_id);
        std::fs::create_dir_all(&lib_dir).unwrap();

        let mut legacy_manifest = papercraft_sync::SyncManifest {
            schema_version: 2,
            owner_id: Some(papercraft_sync::OwnerId::CloudUser(
                acct.user.user_id.clone(),
            )),
            last_server_cursor: 55,
            ..Default::default()
        };
        legacy_manifest.schema_version = 2;
        papercraft_sync::save_manifest(&lib_dir, &legacy_manifest).unwrap();
        let migrated = papercraft_sync::load_manifest(&lib_dir);
        assert_eq!(
            migrated.schema_version,
            papercraft_sync::types::SYNC_MANIFEST_SCHEMA_VERSION
        );
        assert_eq!(migrated.last_server_cursor, 0);

        let mut session = Session::open_web_cache(None);
        let mut local_doc = Document {
            id: "nb-sync-ts".to_string(),
            title: "Synced Notebook".to_string(),
            created_at_ms: 0,
            updated_at_ms: 9_999,
            meta_updated_at_ms: 9_999,
            ..Default::default()
        };
        local_doc.sync_active_to_pages();
        let shared_hash = canonical_document_hash(&local_doc);
        let shared_body = canonical_document_body_hash(&local_doc);
        let shared_meta = canonical_document_meta_hash(&local_doc);

        session.enter_online_server_session(
            acct.clone(),
            SyncPullResponse {
                server_cursor: 1,
                user: acct.user.clone(),
                notebooks: vec![RemoteNotebookRecord {
                    notebook_id: "nb-sync-ts".to_string(),
                    version: 1,
                    cursor: 1,
                    deleted: false,
                    updated_at_ms: 9_999,
                    deleted_at_ms: None,
                    title: local_doc.title.clone(),
                    content_hash: shared_hash.clone(),
                    body_hash: shared_body.clone(),
                    meta_hash: shared_meta.clone(),
                    meta_updated_at_ms: 9_999,
                    document: Some(local_doc),
                    encrypted_blob_b64: None,
                    ciphertext_sha256: None,
                }],
                folders: Vec::new(),
                studio_prefs: None,
                session_state: None,
                e2ee_state: Default::default(),
                encryption_mode: Default::default(),
                e2ee_key_bundle: None,
            },
        );
        assert_eq!(session.notebooks[0].updated_at_ms, 9_999);

        let mut remote_authoritative = (*session.notebooks[0]).clone();
        remote_authoritative.created_at_ms = 1_500;
        remote_authoritative.updated_at_ms = 3_000;
        remote_authoritative.meta_updated_at_ms = 3_000;
        remote_authoritative.sync_active_to_pages();

        let outcome = SyncCycleOutcome {
            new_cursor: 2,
            refreshed_session: None,
            server_user: acct.user,
            accepted_uploads: Vec::new(),
            accepted_page_hashes: std::collections::HashMap::new(),
            accepted_page_elements: std::collections::HashMap::new(),
            rebased_docs: std::collections::HashMap::new(),
            rebased_ancestors: std::collections::HashMap::new(),
            accepted_folders: Vec::new(),
            cleared_tombstones: Vec::new(),
            pulled_count: 1,
            downloaded_updates: vec![papercraft_sync::RemoteNotebookUpdate {
                notebook_id: "nb-sync-ts".to_string(),
                version: 2,
                cursor: 2,
                deleted: false,
                updated_at_ms: 3_000,
                deleted_at_ms: None,
                content_hash: shared_hash,
                body_hash: shared_body,
                meta_hash: shared_meta,
                meta_updated_at_ms: 3_000,
                document: Some(remote_authoritative),
                page_hashes: Vec::new(),
            }],
            conflict_updates: Vec::new(),
            downloaded_folders: Vec::new(),
            updated_prefs: None,
            ack_prefs: None,
            updated_session_state: None,
            ack_session_state: None,
            pushed_count: 0,
            synced_at_ms: 4_000,
        };
        session.apply_sync_outcome(outcome).unwrap();
        assert_eq!(session.notebooks[0].created_at_ms, 1_500);
        assert_eq!(session.notebooks[0].updated_at_ms, 3_000);
        assert_eq!(session.cloud_pending_changes_count(), 0);
    }

    #[test]
    fn apply_sync_outcome_resolves_prefs_conflict_without_deadlock() {
        let mut session = Session::open_web_cache(None);
        let acct = fake_account("u-prefs", "prefs@example.com", "prefs");
        let initial_prefs = papercraft_doc::UserStudioConfig {
            library_sort_by: papercraft_doc::LibrarySortBy::ModifiedDate,
            library_sort_ascending: false,
            ..Default::default()
        };
        let initial_hash = papercraft_sync_protocol::canonical_prefs_hash(&initial_prefs);

        session.enter_online_server_session(
            acct.clone(),
            SyncPullResponse {
                server_cursor: 1,
                user: acct.user.clone(),
                notebooks: Vec::new(),
                folders: Vec::new(),
                studio_prefs: Some(papercraft_sync_protocol::RemotePrefsRecord {
                    version: 1,
                    updated_at_ms: 1_000,
                    content_hash: initial_hash,
                    prefs: Some(initial_prefs),
                    encrypted_prefs_b64: None,
                    ciphertext_sha256: None,
                }),
                session_state: None,
                e2ee_state: Default::default(),
                encryption_mode: Default::default(),
                e2ee_key_bundle: None,
            },
        );

        // User edits sort preference locally, so prefs becomes dirty at base_version 1.
        session
            .execute(
                "library.setViewPrefs",
                &json!({ "sort_by": "name", "sort_ascending": true }),
            )
            .unwrap();
        let batch_before = session.prepare_sync_batch().unwrap();
        assert_eq!(batch_before.prefs_push.as_ref().unwrap().base_version, 1);

        // Another device already pushed prefs version 2 on server; server returns prefs_conflict.
        let mut remote_v2 = papercraft_doc::UserStudioConfig::default();
        remote_v2.library_folders.push("Work".to_string());
        let remote_v2_hash = papercraft_sync_protocol::canonical_prefs_hash(&remote_v2);

        let conflict_outcome = SyncCycleOutcome {
            new_cursor: 2,
            refreshed_session: None,
            server_user: acct.user,
            accepted_uploads: Vec::new(),
            accepted_page_hashes: std::collections::HashMap::new(),
            accepted_page_elements: std::collections::HashMap::new(),
            rebased_docs: std::collections::HashMap::new(),
            rebased_ancestors: std::collections::HashMap::new(),
            accepted_folders: Vec::new(),
            cleared_tombstones: Vec::new(),
            pulled_count: 0,
            downloaded_updates: Vec::new(),
            conflict_updates: Vec::new(),
            downloaded_folders: Vec::new(),
            updated_prefs: Some(papercraft_sync_protocol::RemotePrefsRecord {
                version: 2,
                updated_at_ms: 2_000,
                content_hash: remote_v2_hash,
                prefs: Some(remote_v2),
                encrypted_prefs_b64: None,
                ciphertext_sha256: None,
            }),
            ack_prefs: None,
            updated_session_state: None,
            ack_session_state: None,
            pushed_count: 0,
            synced_at_ms: 2_100,
        };
        session.apply_sync_outcome(conflict_outcome).unwrap();

        // Scalar edit preserved, folder merged, and base version rebased to 2 so next push succeeds.
        assert_eq!(
            session.prefs.library_sort_by,
            papercraft_doc::LibrarySortBy::Name
        );
        assert!(session.prefs.library_sort_ascending);
        assert!(session.prefs.library_folders.iter().any(|f| f == "Work"));
        let batch_after = session.prepare_sync_batch().unwrap();
        assert_eq!(batch_after.prefs_push.as_ref().unwrap().base_version, 2);
    }

    #[test]
    fn desktop_reopen_sorts_by_doc_updated_at_and_restores_active_notebook_id() {
        let dir = temp_dir("desktop_active_nb_id");
        let mut session = Session::open_desktop_library(dir.0.clone());
        session
            .execute(
                "profile.completeFirstAccess",
                &json!({ "nickname": "Alex" }),
            )
            .unwrap();

        session
            .execute("notebook.create", &json!({ "title": "Older Active" }))
            .unwrap();
        let older_id = session.notebooks[session.active_notebook].id.clone();

        session
            .execute("notebook.create", &json!({ "title": "Newer Inactive" }))
            .unwrap();
        let newer_id = session.notebooks[session.active_notebook].id.clone();
        assert_eq!(session.notebooks.len(), 2);

        // Give the two notebooks distinct document timestamps without relying on filesystem mtime.
        for nb in &mut session.notebooks {
            let mut updated = (**nb).clone();
            if updated.id == older_id {
                updated.created_at_ms = 1_000;
                updated.updated_at_ms = 2_000;
                updated.meta_updated_at_ms = 2_000;
            } else {
                updated.created_at_ms = 3_000;
                updated.updated_at_ms = 9_000;
                updated.meta_updated_at_ms = 9_000;
            }
            updated.sync_active_to_pages();
            *nb = Arc::new(updated);
        }
        session.doc = Arc::clone(&session.notebooks[session.active_notebook]);
        session.library.mark_dirty(0, 2);
        session.library.mark_dirty(1, 2);

        let older_idx = session
            .notebooks
            .iter()
            .position(|d| d.id == older_id)
            .unwrap();
        session
            .execute("notebook.select", &json!({ "index": older_idx }))
            .unwrap();
        session.flush_active_workspace_to_storage();
        drop(session);

        let reopened = Session::open_desktop_library(dir.0.clone());
        assert_eq!(reopened.notebooks.len(), 2);
        assert_eq!(
            reopened.notebooks[0].id, newer_id,
            "disk load should order primarily by document updated_at_ms"
        );
        assert_eq!(
            reopened.notebooks[reopened.active_notebook].id, older_id,
            "reopening must restore the persisted active_notebook_id for the Recent badge"
        );
    }

    #[test]
    fn remote_delete_during_inflight_pull_preserves_local_edits_as_new_notebook() {
        let dir = temp_dir("remote_del_preserves_local");
        let mut session = Session::open_desktop_library(dir.0.clone());
        let acct = fake_account("u-del", "del@example.com", "deluser");

        let mut base_doc = Document::new(1000, 1400);
        base_doc.id = "nb-del".to_string();
        base_doc.title = "Important Notes".to_string();
        let pull = SyncPullResponse {
            server_cursor: 1,
            user: acct.user.clone(),
            notebooks: vec![papercraft_sync_protocol::RemoteNotebookRecord {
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
                document: Some(base_doc),
                encrypted_blob_b64: None,
                ciphertext_sha256: None,
            }],
            folders: Vec::new(),
            studio_prefs: None,
            session_state: None,
            e2ee_state: Default::default(),
            encryption_mode: Default::default(),
            e2ee_key_bundle: None,
        };
        session.enter_online_server_session(acct.clone(), pull);

        // User edits the notebook locally while a pull is in flight.
        session
            .execute(
                "stroke.draw",
                &json!({
                    "points": [
                        { "x": 15.0, "y": 25.0, "pressure": 0.5 },
                        { "x": 85.0, "y": 95.0, "pressure": 0.7 }
                    ]
                }),
            )
            .unwrap();
        assert_eq!(session.doc.strokes.len(), 1);

        // A remote tombstone arrives in `downloaded_updates` (not just `conflict_updates`).
        session
            .apply_sync_outcome(SyncCycleOutcome {
                new_cursor: 2,
                refreshed_session: None,
                server_user: acct.user,
                accepted_uploads: Vec::new(),
                accepted_page_hashes: Default::default(),
                accepted_page_elements: Default::default(),
                rebased_docs: Default::default(),
                rebased_ancestors: Default::default(),
                accepted_folders: Vec::new(),
                cleared_tombstones: Vec::new(),
                downloaded_updates: vec![RemoteNotebookUpdate {
                    notebook_id: "nb-del".to_string(),
                    version: 2,
                    cursor: 2,
                    deleted: true,
                    updated_at_ms: 2000,
                    deleted_at_ms: Some(2000),
                    content_hash: "deleted".to_string(),
                    body_hash: String::new(),
                    meta_hash: String::new(),
                    meta_updated_at_ms: 2000,
                    document: None,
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
                synced_at_ms: 2100,
            })
            .unwrap();

        assert_eq!(session.notebooks.len(), 1);
        assert_eq!(session.doc.strokes.len(), 1);
        assert_ne!(session.doc.id, "nb-del");
    }

    #[test]
    fn remote_upsert_merges_when_local_differs_from_last_synced_hash_even_without_dirty_flag() {
        let dir = temp_dir("remote_upsert_hash_check");
        let mut session = Session::open_desktop_library(dir.0.clone());
        let acct = fake_account("u-hash", "hash@example.com", "hashuser");

        let mut base_doc = Document::new(1000, 1400);
        base_doc.id = "nb-hash".to_string();
        base_doc.title = "Shared".to_string();
        let pull = SyncPullResponse {
            server_cursor: 1,
            user: acct.user.clone(),
            notebooks: vec![papercraft_sync_protocol::RemoteNotebookRecord {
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
            }],
            folders: Vec::new(),
            studio_prefs: None,
            session_state: None,
            e2ee_state: Default::default(),
            encryption_mode: Default::default(),
            e2ee_key_bundle: None,
        };
        session.enter_online_server_session(acct.clone(), pull);

        // User draws a stroke, and simulate `slot_dirty_hash` & `cloud_dirty` having been cleared
        // while `last_synced_hash` still points to v1.
        session
            .execute(
                "stroke.draw",
                &json!({
                    "points": [
                        { "x": 20.0, "y": 20.0, "pressure": 0.5 },
                        { "x": 60.0, "y": 60.0, "pressure": 0.7 }
                    ]
                }),
            )
            .unwrap();
        session.sync.slot_dirty_hash[0] = false;
        if let Some(meta) = session
            .sync
            .manifest
            .notebooks
            .iter_mut()
            .find(|m| m.notebook_id == "nb-hash")
        {
            meta.cloud_dirty = false;
        }

        // Peer pushed a different stroke as v2.
        let mut remote_doc = base_doc;
        let r_sid = remote_doc.alloc_stroke_id();
        let r_pts = vec![
            papercraft_doc::StrokeSample::from_xy_pressure(240.0, 240.0, 0.6),
            papercraft_doc::StrokeSample::from_xy_pressure(300.0, 300.0, 0.8),
        ];
        remote_doc
            .strokes
            .push(Arc::new(papercraft_doc::InkStroke::new(
                r_sid,
                papercraft_doc::PenSettings::fountain_pen(),
                r_pts.clone(),
                r_pts,
            )));
        remote_doc.sync_active_to_pages();
        let remote_hash = canonical_document_hash(&remote_doc);
        let remote_pages = papercraft_sync_protocol::canonical_document_page_hashes(&remote_doc);

        session
            .apply_sync_outcome(SyncCycleOutcome {
                new_cursor: 2,
                refreshed_session: None,
                server_user: acct.user,
                accepted_uploads: Vec::new(),
                accepted_page_hashes: Default::default(),
                accepted_page_elements: Default::default(),
                rebased_docs: Default::default(),
                rebased_ancestors: Default::default(),
                accepted_folders: Vec::new(),
                cleared_tombstones: Vec::new(),
                downloaded_updates: vec![RemoteNotebookUpdate {
                    notebook_id: "nb-hash".to_string(),
                    version: 2,
                    cursor: 2,
                    deleted: false,
                    updated_at_ms: 2000,
                    deleted_at_ms: None,
                    content_hash: remote_hash,
                    body_hash: canonical_document_body_hash(&remote_doc),
                    meta_hash: canonical_document_meta_hash(&remote_doc),
                    meta_updated_at_ms: 2000,
                    document: Some(remote_doc),
                    page_hashes: remote_pages,
                }],
                conflict_updates: Vec::new(),
                downloaded_folders: Vec::new(),
                updated_prefs: None,
                ack_prefs: None,
                updated_session_state: None,
                ack_session_state: None,
                pushed_count: 0,
                pulled_count: 1,
                synced_at_ms: 2100,
            })
            .unwrap();

        assert_eq!(session.doc.strokes.len(), 2);
    }

    #[test]
    fn ack_rebased_upload_preserves_viewed_page_without_overwriting_from_page_zero() {
        let dir = temp_dir("ack_rebased_page_keep");
        let mut session = Session::open_desktop_library(dir.0.clone());
        let acct = fake_account("user-keep-page", "keep@example.com", "keeper");

        let mut local = Document::new(1200, 1600);
        local.id = "nb-rebased-page".to_string();
        let s0 = local.alloc_stroke_id();
        local.strokes.push(Arc::new(papercraft_doc::InkStroke::new(
            s0,
            papercraft_doc::PenSettings::fountain_pen(),
            vec![
                papercraft_doc::StrokeSample::from_xy_pressure(10.0, 10.0, 0.5),
                papercraft_doc::StrokeSample::from_xy_pressure(30.0, 30.0, 0.5),
            ],
            vec![
                papercraft_doc::StrokeSample::from_xy_pressure(10.0, 10.0, 0.5),
                papercraft_doc::StrokeSample::from_xy_pressure(30.0, 30.0, 0.5),
            ],
        )));
        local.sync_active_to_pages();
        local.add_page(None, None);
        let s1 = local.alloc_stroke_id();
        local.strokes.push(Arc::new(papercraft_doc::InkStroke::new(
            s1,
            papercraft_doc::PenSettings::fountain_pen(),
            vec![
                papercraft_doc::StrokeSample::from_xy_pressure(210.0, 210.0, 0.5),
                papercraft_doc::StrokeSample::from_xy_pressure(250.0, 250.0, 0.5),
            ],
            vec![
                papercraft_doc::StrokeSample::from_xy_pressure(210.0, 210.0, 0.5),
                papercraft_doc::StrokeSample::from_xy_pressure(250.0, 250.0, 0.5),
            ],
        )));
        local.sync_active_to_pages();
        assert!(local.select_page(1));

        // Rebased doc is currently on page 0 while local slot is viewing page 1.
        let mut rebased = local.clone();
        assert!(rebased.select_page(0));
        let rebased_hash = canonical_document_hash(&rebased);
        let rebased_pages = papercraft_sync_protocol::canonical_document_page_hashes(&rebased);

        let pull = SyncPullResponse {
            server_cursor: 1,
            user: acct.user.clone(),
            notebooks: vec![papercraft_sync_protocol::RemoteNotebookRecord {
                notebook_id: local.id.clone(),
                version: 1,
                cursor: 1,
                deleted: false,
                updated_at_ms: 1000,
                deleted_at_ms: None,
                title: local.title.clone(),
                content_hash: canonical_document_hash(&local),
                body_hash: canonical_document_body_hash(&local),
                meta_hash: canonical_document_meta_hash(&local),
                meta_updated_at_ms: 1000,
                document: Some(local.clone()),
                encrypted_blob_b64: None,
                ciphertext_sha256: None,
            }],
            folders: Vec::new(),
            studio_prefs: None,
            session_state: None,
            e2ee_state: Default::default(),
            encryption_mode: Default::default(),
            e2ee_key_bundle: None,
        };
        session.enter_online_server_session(acct.clone(), pull);
        session.notebooks[0] = Arc::new(local);
        session.doc = Arc::clone(&session.notebooks[0]);
        session.sync_reconcile_slots();
        session.sync.slot_dirty_hash[0] = false;
        let expected_gen = session.sync.slot_edit_gen[0];
        session
            .sync
            .in_flight_slot_gens
            .insert("nb-rebased-page".to_string(), expected_gen);

        let mut rebased_docs = HashMap::new();
        rebased_docs.insert("nb-rebased-page".to_string(), rebased.clone());
        let mut accepted_page_hashes = HashMap::new();
        accepted_page_hashes.insert("nb-rebased-page".to_string(), rebased_pages);

        session
            .apply_sync_outcome(SyncCycleOutcome {
                new_cursor: 4,
                refreshed_session: None,
                server_user: acct.user,
                accepted_uploads: vec![papercraft_sync_protocol::AcceptedNotebookSync {
                    notebook_id: "nb-rebased-page".to_string(),
                    new_version: 2,
                    cursor: 4,
                    deleted: false,
                    content_hash: rebased_hash,
                    body_hash: canonical_document_body_hash(&rebased),
                    meta_hash: canonical_document_meta_hash(&rebased),
                }],
                accepted_page_hashes,
                accepted_page_elements: Default::default(),
                rebased_docs,
                rebased_ancestors: Default::default(),
                accepted_folders: Vec::new(),
                cleared_tombstones: Vec::new(),
                downloaded_updates: Vec::new(),
                conflict_updates: Vec::new(),
                downloaded_folders: Vec::new(),
                updated_prefs: None,
                ack_prefs: None,
                updated_session_state: None,
                ack_session_state: None,
                pushed_count: 1,
                pulled_count: 0,
                synced_at_ms: 2100,
            })
            .unwrap();

        assert_eq!(session.doc.current_page, 1);
        assert_eq!(session.doc.pages[0].strokes.len(), 1);
        assert_eq!(session.doc.pages[0].strokes[0].id, s0);
        assert_eq!(session.doc.pages[1].strokes.len(), 1);
        assert_eq!(session.doc.pages[1].strokes[0].id, s1);
        assert_eq!(session.doc.strokes[0].id, s1);
    }

    #[test]
    fn profile_migration_preserves_collisions_and_keeps_source_on_error_or_deep_nesting() {
        let dir = temp_dir("profile_migration_safety");

        // 1. Collision merge preserves destination file and renames source collision safely.
        let src_ok = dir.0.join("src_ok");
        let dst_ok = dir.0.join("dst_ok");
        fs::create_dir_all(&src_ok).unwrap();
        fs::create_dir_all(&dst_ok).unwrap();
        fs::write(dst_ok.join("nb_0001.pcraft"), b"dst-content").unwrap();
        fs::write(src_ok.join("nb_0001.pcraft"), b"src-content").unwrap();
        fs::write(src_ok.join("studio_prefs.json"), b"{}").unwrap();
        fs::write(src_ok.join(papercraft_sync::SYNC_MANIFEST_FILE), b"{}").unwrap();

        migrate_local_profile_dir_to_cloud_account(&src_ok, &dst_ok).unwrap();
        assert!(!src_ok.exists());
        assert_eq!(
            fs::read(dst_ok.join("nb_0001.pcraft")).unwrap(),
            b"dst-content"
        );
        assert_eq!(
            fs::read(dst_ok.join("nb_0001_migrated_1.pcraft")).unwrap(),
            b"src-content"
        );
        assert!(dst_ok.join("studio_prefs.json").is_file());
        assert!(!dst_ok.join(papercraft_sync::SYNC_MANIFEST_FILE).exists());

        // 2. Destination collision with a regular file causes copy error -> source must stay intact.
        let src_err = dir.0.join("src_err");
        let dst_blocked = dir.0.join("dst_blocked");
        fs::create_dir_all(&src_err).unwrap();
        fs::write(src_err.join("precious.pcraft"), b"keep-me").unwrap();
        fs::write(&dst_blocked, b"not-a-directory").unwrap();
        assert!(migrate_local_profile_dir_to_cloud_account(&src_err, &dst_blocked).is_err());
        assert_eq!(
            fs::read(src_err.join("precious.pcraft")).unwrap(),
            b"keep-me"
        );

        // 3. Exceeding MAX_PROFILE_MIGRATION_DEPTH fails cleanly and leaves source intact.
        let src_deep = dir.0.join("src_deep");
        let dst_deep = dir.0.join("dst_deep");
        fs::create_dir_all(&dst_deep).unwrap();
        let mut cursor = src_deep.clone();
        for level in 0..=(MAX_PROFILE_MIGRATION_DEPTH + 1) {
            cursor = cursor.join(format!("d{level}"));
        }
        fs::create_dir_all(&cursor).unwrap();
        fs::write(src_deep.join("root_note.pcraft"), b"safe").unwrap();
        assert!(migrate_local_profile_dir_to_cloud_account(&src_deep, &dst_deep).is_err());
        assert_eq!(
            fs::read(src_deep.join("root_note.pcraft")).unwrap(),
            b"safe"
        );

        // 4. Symlinked directory inside source is skipped rather than causing infinite recursion.
        let src_sym = dir.0.join("src_sym");
        let dst_sym = dir.0.join("dst_sym");
        fs::create_dir_all(&src_sym).unwrap();
        fs::create_dir_all(&dst_sym).unwrap();
        fs::write(src_sym.join("real.pcraft"), b"real").unwrap();
        let sym_link_created = {
            #[cfg(unix)]
            {
                std::os::unix::fs::symlink(&src_sym, src_sym.join("loop")).is_ok()
            }
            #[cfg(windows)]
            {
                std::os::windows::fs::symlink_dir(&src_sym, src_sym.join("loop")).is_ok()
            }
            #[cfg(not(any(unix, windows)))]
            {
                false
            }
        };
        if sym_link_created {
            migrate_local_profile_dir_to_cloud_account(&src_sym, &dst_sym).unwrap();
            assert_eq!(fs::read(dst_sym.join("real.pcraft")).unwrap(), b"real");
            assert!(!dst_sym.join("loop").exists());
        }
    }

    #[test]
    fn append_conflict_copy_at_max_notebooks_preserves_last_slot() {
        let mut session = Session::default();
        while session.notebooks.len() < MAX_NOTEBOOKS {
            let idx = session.notebooks.len();
            let doc = Document {
                id: format!("slot-{idx}"),
                title: format!("Notebook {idx}"),
                ..Document::default()
            };
            session.notebooks.push(Arc::new(doc));
        }
        session.sync_reconcile_slots();
        let last_before_id = session.notebooks[MAX_NOTEBOOKS - 1].id.clone();
        let last_before_title = session.notebooks[MAX_NOTEBOOKS - 1].title.clone();

        let mut conflict = Document {
            id: "conflict-src".to_string(),
            title: "Important Notes".to_string(),
            ..Document::default()
        };
        conflict
            .strokes
            .push(Arc::new(papercraft_doc::InkStroke::new(
                papercraft_doc::StrokeId(1),
                papercraft_doc::PenSettings::fountain_pen(),
                vec![papercraft_doc::StrokeSample::from_xy_pressure(
                    10.0, 10.0, 0.5,
                )],
                vec![papercraft_doc::StrokeSample::from_xy_pressure(
                    10.0, 10.0, 0.5,
                )],
            )));
        conflict.sync_active_to_pages();

        let copy_title = session.append_conflict_copy_notebook(conflict);
        assert_eq!(session.notebooks.len(), MAX_NOTEBOOKS + 1);
        assert_eq!(session.notebooks[MAX_NOTEBOOKS - 1].id, last_before_id);
        assert_eq!(
            session.notebooks[MAX_NOTEBOOKS - 1].title,
            last_before_title
        );
        assert_eq!(session.notebooks[MAX_NOTEBOOKS].title, copy_title);
    }

    #[test]
    fn stale_remote_version_is_ignored_and_in_flight_edit_merges_non_destructively() {
        let acct = fake_account("u-guard", "guard@example.com", "guard");
        let mut base = Document::new(1200, 1600);
        base.id = "nb-guard".to_string();
        base.title = "Guarded".to_string();
        base.texts.push(Arc::new(papercraft_doc::TextItem {
            text: "Base line".to_string(),
            x: 80.0,
            y: 80.0,
            ..papercraft_doc::TextItem::default()
        }));
        base.sync_active_to_pages();

        let mut session = Session::open_web_cache(None);
        session
            .execute(
                "profile.completeFirstAccess",
                &json!({ "nickname": "Guard" }),
            )
            .unwrap();
        let initial_pull = SyncPullResponse {
            server_cursor: 5,
            user: acct.user.clone(),
            notebooks: vec![RemoteNotebookRecord {
                notebook_id: base.id.clone(),
                version: 5,
                cursor: 5,
                deleted: false,
                updated_at_ms: 5000,
                deleted_at_ms: None,
                title: base.title.clone(),
                content_hash: canonical_document_hash(&base),
                body_hash: canonical_document_body_hash(&base),
                meta_hash: canonical_document_meta_hash(&base),
                meta_updated_at_ms: 5000,
                document: Some(base.clone()),
                encrypted_blob_b64: None,
                ciphertext_sha256: None,
            }],
            folders: Vec::new(),
            studio_prefs: None,
            session_state: None,
            e2ee_state: Default::default(),
            encryption_mode: Default::default(),
            e2ee_key_bundle: None,
        };
        session.enter_online_server_session(acct.clone(), initial_pull);
        assert_eq!(session.notebooks[0].texts[0].text, "Base line");

        // 1) Stale server record (version 4 < local server_version 5) must NEVER overwrite.
        let mut stale_doc = base.clone();
        Arc::make_mut(&mut stale_doc.texts[0]).text = "Old stale text".to_string();
        stale_doc.sync_active_to_pages();
        session
            .apply_sync_outcome(SyncCycleOutcome {
                new_cursor: 5,
                refreshed_session: None,
                server_user: acct.user.clone(),
                accepted_uploads: Vec::new(),
                accepted_page_hashes: Default::default(),
                accepted_page_elements: Default::default(),
                rebased_docs: Default::default(),
                rebased_ancestors: Default::default(),
                accepted_folders: Vec::new(),
                cleared_tombstones: Vec::new(),
                downloaded_updates: vec![RemoteNotebookUpdate {
                    notebook_id: base.id.clone(),
                    version: 4,
                    cursor: 4,
                    deleted: false,
                    updated_at_ms: 4000,
                    deleted_at_ms: None,
                    content_hash: canonical_document_hash(&stale_doc),
                    body_hash: canonical_document_body_hash(&stale_doc),
                    meta_hash: canonical_document_meta_hash(&stale_doc),
                    meta_updated_at_ms: 4000,
                    document: Some(stale_doc),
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
                synced_at_ms: 5100,
            })
            .unwrap();
        assert_eq!(session.notebooks[0].texts[0].text, "Base line");

        // 2) Start an idle sync (`prepare_sync_batch` while notebook is clean), then edit locally
        // while a concurrent remote edit (version 6) arrives. Both edits must survive!
        let _batch = session.prepare_sync_batch().unwrap();
        session
            .execute(
                "text.update",
                &json!({ "index": 0, "text": "Base line\nTyped on PC" }),
            )
            .unwrap();

        let mut remote_v6 = base.clone();
        Arc::make_mut(&mut remote_v6.texts[0]).text = "Base line\nTyped on Phone".to_string();
        remote_v6.sync_active_to_pages();
        session
            .apply_sync_outcome(SyncCycleOutcome {
                new_cursor: 6,
                refreshed_session: None,
                server_user: acct.user,
                accepted_uploads: Vec::new(),
                accepted_page_hashes: Default::default(),
                accepted_page_elements: Default::default(),
                rebased_docs: Default::default(),
                rebased_ancestors: Default::default(),
                accepted_folders: Vec::new(),
                cleared_tombstones: Vec::new(),
                downloaded_updates: vec![RemoteNotebookUpdate {
                    notebook_id: base.id,
                    version: 6,
                    cursor: 6,
                    deleted: false,
                    updated_at_ms: 6000,
                    deleted_at_ms: None,
                    content_hash: canonical_document_hash(&remote_v6),
                    body_hash: canonical_document_body_hash(&remote_v6),
                    meta_hash: canonical_document_meta_hash(&remote_v6),
                    meta_updated_at_ms: 6000,
                    document: Some(remote_v6),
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
                synced_at_ms: 6100,
            })
            .unwrap();
        let merged = &session.notebooks[0].texts[0].text;
        assert!(merged.contains("Typed on Phone"), "{merged}");
        assert!(merged.contains("Typed on PC"), "{merged}");
        assert_eq!(session.notebooks.len(), 1);
    }

    fn make_remote_prefs_outcome(
        user: papercraft_sync_protocol::UserProfile,
        version: u64,
        prefs: papercraft_doc::UserStudioConfig,
        cursor: u64,
    ) -> SyncCycleOutcome {
        let hash = papercraft_sync_protocol::canonical_prefs_hash(&prefs);
        SyncCycleOutcome {
            new_cursor: cursor,
            refreshed_session: None,
            server_user: user,
            accepted_uploads: Vec::new(),
            accepted_page_hashes: std::collections::HashMap::new(),
            accepted_page_elements: std::collections::HashMap::new(),
            rebased_docs: std::collections::HashMap::new(),
            rebased_ancestors: std::collections::HashMap::new(),
            accepted_folders: Vec::new(),
            cleared_tombstones: Vec::new(),
            pulled_count: 0,
            downloaded_updates: Vec::new(),
            conflict_updates: Vec::new(),
            downloaded_folders: Vec::new(),
            updated_prefs: Some(papercraft_sync_protocol::RemotePrefsRecord {
                version,
                updated_at_ms: version as i64 * 1_000,
                content_hash: hash,
                prefs: Some(prefs),
                encrypted_prefs_b64: None,
                ciphertext_sha256: None,
            }),
            ack_prefs: None,
            updated_session_state: None,
            ack_session_state: None,
            pushed_count: 0,
            synced_at_ms: version as i64 * 1_000 + 50,
        }
    }

    fn make_ack_prefs_outcome(
        user: papercraft_sync_protocol::UserProfile,
        version: u64,
        hash: String,
        cursor: u64,
    ) -> SyncCycleOutcome {
        SyncCycleOutcome {
            new_cursor: cursor,
            refreshed_session: None,
            server_user: user,
            accepted_uploads: Vec::new(),
            accepted_page_hashes: std::collections::HashMap::new(),
            accepted_page_elements: std::collections::HashMap::new(),
            rebased_docs: std::collections::HashMap::new(),
            rebased_ancestors: std::collections::HashMap::new(),
            accepted_folders: Vec::new(),
            cleared_tombstones: Vec::new(),
            pulled_count: 0,
            downloaded_updates: Vec::new(),
            conflict_updates: Vec::new(),
            downloaded_folders: Vec::new(),
            updated_prefs: None,
            ack_prefs: Some((version, hash)),
            updated_session_state: None,
            ack_session_state: None,
            pushed_count: 0,
            synced_at_ms: version as i64 * 1_000 + 50,
        }
    }

    fn make_pull_prefs_response(
        user: papercraft_sync_protocol::UserProfile,
        version: u64,
        prefs: papercraft_doc::UserStudioConfig,
        cursor: u64,
    ) -> SyncPullResponse {
        let hash = papercraft_sync_protocol::canonical_prefs_hash(&prefs);
        SyncPullResponse {
            server_cursor: cursor,
            user,
            notebooks: Vec::new(),
            folders: Vec::new(),
            studio_prefs: Some(papercraft_sync_protocol::RemotePrefsRecord {
                version,
                updated_at_ms: version as i64 * 1_000,
                content_hash: hash,
                prefs: Some(prefs),
                encrypted_prefs_b64: None,
                ciphertext_sha256: None,
            }),
            session_state: None,
            e2ee_state: Default::default(),
            encryption_mode: Default::default(),
            e2ee_key_bundle: None,
        }
    }

    fn assert_appearance_toolbar_scale(
        prefs: &papercraft_doc::UserStudioConfig,
        theme: UiTheme,
        toolbar: papercraft_doc::ToolbarPosition,
        ui_scale: f32,
    ) {
        assert_eq!(prefs.theme, theme);
        assert_eq!(prefs.toolbar_position, toolbar);
        assert!((prefs.ui_scale - ui_scale).abs() < 1e-4);
    }

    fn assert_default_sync_switches_off(session: &Session) {
        assert!(!session.is_sync_theme_enabled());
        assert!(!session.is_sync_toolbar_position_enabled());
        assert!(!session.is_sync_ui_scale_enabled());
    }

    #[test]
    fn preference_sync_switches_default_off_and_push_only_when_enabled() {
        let acct = fake_account("u-pref-sync", "prefsync@example.com", "prefsync");

        // Device A starts signed in on server version 1 with default prefs.
        let mut dev_a = Session::open_web_cache(None);
        let v1_prefs = papercraft_doc::UserStudioConfig::default();
        dev_a.enter_online_server_session(
            acct.clone(),
            make_pull_prefs_response(acct.user.clone(), 1, v1_prefs, 1),
        );
        assert_default_sync_switches_off(&dev_a);
        assert_eq!(dev_a.cloud_pending_changes_count(), 0);

        // With switches OFF, local theme/infinite/auto-contrast/toolbar/ui_scale edits do NOT dirty sync.
        dev_a
            .execute(
                "theme.set",
                &json!({
                    "theme": "Dark",
                    "infinite_enabled": true,
                    "infinite_hue": 140.0,
                    "infinite_saturation": 165.0,
                    "auto_contrast_with_theme": true,
                    "toolbar_position": "Bottom",
                    "ui_scale": 1.25,
                }),
            )
            .unwrap();
        assert_appearance_toolbar_scale(
            &dev_a.prefs,
            UiTheme::Dark,
            papercraft_doc::ToolbarPosition::Bottom,
            1.25,
        );
        assert!(dev_a.prefs.infinite_theme.enabled);
        assert!(dev_a.prefs.auto_contrast_with_theme);
        assert_eq!(dev_a.cloud_pending_changes_count(), 0);
        assert!(dev_a.prepare_sync_batch().unwrap().prefs_push.is_none());

        // Modifying an unrelated synced pref (toolbar_auto_hide) pushes only that setting without leaking local theme/toolbar/ui_scale.
        dev_a
            .execute("theme.set", &json!({ "toolbar_auto_hide": true }))
            .unwrap();
        let push_auto_hide = dev_a
            .prepare_sync_batch()
            .unwrap()
            .prefs_push
            .expect("toolbar_auto_hide push");
        assert_appearance_toolbar_scale(
            push_auto_hide.prefs.as_ref().unwrap(),
            UiTheme::Light,
            papercraft_doc::ToolbarPosition::Top,
            1.0,
        );
        assert!(
            !push_auto_hide
                .prefs
                .as_ref()
                .unwrap()
                .infinite_theme
                .enabled
        );
        assert!(
            !push_auto_hide
                .prefs
                .as_ref()
                .unwrap()
                .auto_contrast_with_theme
        );
        assert!(push_auto_hide.prefs.as_ref().unwrap().toolbar_auto_hide);
        dev_a
            .apply_sync_outcome(make_ack_prefs_outcome(
                acct.user,
                2,
                push_auto_hide.content_hash,
                2,
            ))
            .unwrap();
        assert_eq!(dev_a.cloud_pending_changes_count(), 0);

        // Activating all three switches on Device A pushes its chosen theme, infinite tint, auto-contrast, Bottom toolbar, and 1.25 scale.
        let res = dev_a
            .execute(
                "sync.setPreferenceSync",
                &json!({
                    "sync_theme": true,
                    "sync_toolbar_position": true,
                    "sync_ui_scale": true,
                }),
            )
            .unwrap();
        assert_eq!(res["syncTheme"], true);
        assert_eq!(res["syncToolbarPosition"], true);
        assert_eq!(res["syncUiScale"], true);
        let push_on = dev_a
            .prepare_sync_batch()
            .unwrap()
            .prefs_push
            .expect("enabling sync must push Device A prefs");
        assert_eq!(push_on.base_version, 2);
        assert_appearance_toolbar_scale(
            push_on.prefs.as_ref().unwrap(),
            UiTheme::Dark,
            papercraft_doc::ToolbarPosition::Bottom,
            1.25,
        );
        assert!(push_on.prefs.as_ref().unwrap().infinite_theme.enabled);
        assert!((push_on.prefs.as_ref().unwrap().infinite_theme.hue_degrees - 140.0).abs() < 1e-4);
        assert!(push_on.prefs.as_ref().unwrap().auto_contrast_with_theme);
        assert!(push_on.prefs.as_ref().unwrap().toolbar_position_customized);
    }

    fn verify_infinite_preset_and_partial_disable_sync(
        dev_a: &mut Session,
        dev_b: &mut Session,
        dev_c: &mut Session,
        user: papercraft_sync_protocol::UserProfile,
    ) {
        // Saving and deleting Infinite theme color presets follows sync_theme just like custom_color.
        dev_c
            .execute(
                "theme.saveInfinitePreset",
                &json!({ "name": "Berry Ink", "color_hex": "#9D174D" }),
            )
            .unwrap();
        let dev_c_preset_push = dev_c
            .prepare_sync_batch()
            .unwrap()
            .prefs_push
            .expect("infinite preset push when sync_theme is enabled");
        assert_eq!(
            dev_c_preset_push
                .prefs
                .as_ref()
                .unwrap()
                .infinite_theme_presets
                .len(),
            1
        );
        assert_eq!(
            dev_c_preset_push
                .prefs
                .as_ref()
                .unwrap()
                .infinite_theme_presets
                .last()
                .map(|p| p.name.as_str()),
            Some("Berry Ink")
        );
        dev_c
            .apply_sync_outcome(make_ack_prefs_outcome(
                user.clone(),
                4,
                dev_c_preset_push.content_hash,
                4,
            ))
            .unwrap();

        // Device B still has sync_theme = false, so local preset changes must NOT overwrite server presets.
        dev_b
            .execute(
                "theme.saveInfinitePreset",
                &json!({ "name": "Local Only", "color_hex": "#0F766E" }),
            )
            .unwrap();
        assert!(
            dev_b.prepare_sync_batch().unwrap().prefs_push.is_none(),
            "preset save must not dirty sync when sync_theme is disabled"
        );

        // Device C turns OFF toolbar sync, moves its own toolbar to Right, switches theme to Dark,
        // and sets ui_scale to 1.4.
        dev_c
            .execute(
                "sync.setPreferenceSync",
                &json!({ "sync_toolbar_position": false }),
            )
            .unwrap();
        dev_c
            .execute(
                "theme.set",
                &json!({ "theme": "Dark", "toolbar_position": "Right", "ui_scale": 1.4 }),
            )
            .unwrap();
        let dev_c_push = dev_c
            .prepare_sync_batch()
            .unwrap()
            .prefs_push
            .expect("theme and ui_scale change pushes");
        let v4_prefs = dev_c_push.prefs.clone().unwrap();
        assert_appearance_toolbar_scale(
            &v4_prefs,
            UiTheme::Dark,
            papercraft_doc::ToolbarPosition::Bottom,
            1.4,
        );

        // Device A pulls v4 from Device C: Device A updates theme to Dark and ui_scale to 1.4 while
        // keeping Bottom, whereas Device B (all switches OFF) still stays Dark + Left + 1.5 scale.
        dev_a
            .apply_sync_outcome(make_remote_prefs_outcome(
                user.clone(),
                4,
                v4_prefs.clone(),
                4,
            ))
            .unwrap();
        assert_appearance_toolbar_scale(
            &dev_a.prefs,
            UiTheme::Dark,
            papercraft_doc::ToolbarPosition::Bottom,
            1.4,
        );

        dev_b
            .apply_sync_outcome(make_remote_prefs_outcome(user, 4, v4_prefs, 4))
            .unwrap();
        assert_appearance_toolbar_scale(
            &dev_b.prefs,
            UiTheme::Dark,
            papercraft_doc::ToolbarPosition::Left,
            1.5,
        );
    }

    #[test]
    fn preference_sync_switches_filter_incoming_and_preserve_server_baseline() {
        let acct = fake_account("u-pref-sync-2", "prefsync2@example.com", "prefsync2");
        let server_v3_prefs = papercraft_doc::UserStudioConfig {
            theme: UiTheme::Light,
            infinite_theme: papercraft_doc::InfiniteThemeConfig {
                enabled: true,
                hue_degrees: 140.0,
                saturation_percent: 165.0,
                ..Default::default()
            },
            auto_contrast_with_theme: true,
            ui_scale: 1.25,
            toolbar_position: papercraft_doc::ToolbarPosition::Bottom,
            toolbar_position_customized: true,
            ..Default::default()
        };

        // Device A already pushed v3 with all three switches ON.
        let mut dev_a = Session::open_web_cache(None);
        dev_a
            .execute(
                "sync.setPreferenceSync",
                &json!({
                    "sync_theme": true,
                    "sync_toolbar_position": true,
                    "sync_ui_scale": true,
                }),
            )
            .unwrap();
        dev_a.enter_online_server_session(
            acct.clone(),
            make_pull_prefs_response(acct.user.clone(), 3, server_v3_prefs.clone(), 3),
        );

        // Device B (Phone, switches OFF) pulls v3 -> keeps its local Dark + Left + 1.5 scale.
        let mut dev_b = Session::open_web_cache(None);
        dev_b.enter_online_server_session(
            acct.clone(),
            make_pull_prefs_response(acct.user.clone(), 3, server_v3_prefs.clone(), 3),
        );
        dev_b
            .execute(
                "theme.set",
                &json!({ "theme": "Dark", "toolbar_position": "Left", "ui_scale": 1.5 }),
            )
            .unwrap();
        assert_appearance_toolbar_scale(
            &dev_b.prefs,
            UiTheme::Dark,
            papercraft_doc::ToolbarPosition::Left,
            1.5,
        );
        assert_eq!(dev_b.cloud_pending_changes_count(), 0);

        // Device B updates another synced setting (snap_to_grid=false): push MUST preserve server v3 Light + Bottom + 1.25 scale!
        dev_b
            .execute("canvas.setSnapSettings", &json!({ "snap_to_grid": false }))
            .unwrap();
        let dev_b_push = dev_b
            .prepare_sync_batch()
            .unwrap()
            .prefs_push
            .expect("snap setting push");
        assert_appearance_toolbar_scale(
            dev_b_push.prefs.as_ref().unwrap(),
            UiTheme::Light,
            papercraft_doc::ToolbarPosition::Bottom,
            1.25,
        );
        assert!(dev_b_push.prefs.as_ref().unwrap().infinite_theme.enabled);
        assert!(dev_b_push.prefs.as_ref().unwrap().auto_contrast_with_theme);
        assert!(!dev_b_push.prefs.as_ref().unwrap().snap_to_grid);
        dev_b
            .apply_sync_outcome(make_ack_prefs_outcome(
                acct.user.clone(),
                3,
                dev_b_push.content_hash,
                3,
            ))
            .unwrap();

        // Device C (Laptop, switches ON) logs in -> adopts server's Light, Infinite tint, auto-contrast, Bottom, and 1.25 scale!
        let mut dev_c = Session::open_web_cache(None);
        dev_c
            .execute(
                "sync.setPreferenceSync",
                &json!({
                    "sync_theme": true,
                    "sync_toolbar_position": true,
                    "sync_ui_scale": true,
                }),
            )
            .unwrap();
        dev_c.enter_online_server_session(
            acct.clone(),
            make_pull_prefs_response(acct.user.clone(), 3, server_v3_prefs, 3),
        );
        assert_appearance_toolbar_scale(
            &dev_c.prefs,
            UiTheme::Light,
            papercraft_doc::ToolbarPosition::Bottom,
            1.25,
        );
        assert!(dev_c.prefs.infinite_theme.enabled);
        assert!(dev_c.prefs.auto_contrast_with_theme);

        verify_infinite_preset_and_partial_disable_sync(
            &mut dev_a, &mut dev_b, &mut dev_c, acct.user,
        );
    }

    #[test]
    fn enabling_toolbar_sync_on_default_top_marks_customized_for_remote_devices() {
        let mut session = Session::open_web_cache(None);
        assert_eq!(
            session.prefs.toolbar_position,
            papercraft_doc::ToolbarPosition::Top
        );
        assert!(!session.prefs.toolbar_position_customized);

        session
            .execute(
                "sync.setPreferenceSync",
                &json!({ "sync_toolbar_position": true }),
            )
            .unwrap();
        assert!(session.prefs.toolbar_position_customized);
        assert!(session.prefs.has_explicit_toolbar_position());
    }

    #[test]
    fn legacy_manifest_upgrade_backfills_synced_baseline_without_spurious_dirty_push() {
        let dir = temp_dir("legacy_prefs_baseline");
        let acct = fake_account("u-legacy-prefs", "legacy@example.com", "legacy");
        let mut session = Session::open_desktop_library(dir.0.clone());
        session.enter_online_server_session(
            acct.clone(),
            SyncPullResponse {
                server_cursor: 1,
                user: acct.user,
                notebooks: Vec::new(),
                folders: Vec::new(),
                studio_prefs: None,
                session_state: None,
                e2ee_state: Default::default(),
                encryption_mode: Default::default(),
                e2ee_key_bundle: None,
            },
        );
        session
            .execute(
                "theme.set",
                &json!({ "theme": "Light", "toolbar_position": "Bottom", "ui_scale": 1.25 }),
            )
            .unwrap();
        let hash = papercraft_sync_protocol::canonical_prefs_hash(&session.prefs);
        session.sync.manifest.prefs_version = 4;
        session.sync.manifest.prefs_hash = hash;
        session.sync.manifest.prefs_dirty = false;
        session.sync.manifest.synced_appearance = None;
        session.sync.manifest.synced_toolbar = None;
        session.sync.manifest.synced_ui_scale = None;
        session.sync.prefs_dirty_pending = false;
        session.flush_for_exit();
        drop(session);

        let mut reopened = Session::open_desktop_library(dir.0.clone());
        assert!(!reopened.is_sync_theme_enabled());
        assert!(!reopened.is_sync_toolbar_position_enabled());
        assert!(!reopened.is_sync_ui_scale_enabled());
        assert_eq!(reopened.prefs.theme, UiTheme::Light);
        assert_eq!(
            reopened.prefs.toolbar_position,
            papercraft_doc::ToolbarPosition::Bottom
        );
        assert!((reopened.prefs.ui_scale - 1.25).abs() < 1e-4);
        assert_eq!(reopened.cloud_pending_changes_count(), 0);
        assert!(reopened.sync.manifest.synced_appearance.is_some());
        assert!(reopened.sync.manifest.synced_toolbar.is_some());
        assert_eq!(reopened.sync.manifest.synced_ui_scale, Some(1.25));

        // Partial legacy upgrade (appearance/toolbar already present, synced_ui_scale missing).
        reopened.sync.manifest.synced_ui_scale = None;
        reopened.flush_for_exit();
        drop(reopened);

        let partial = Session::open_desktop_library(dir.0.clone());
        assert_eq!(partial.sync.manifest.synced_ui_scale, Some(1.25));
    }

    #[test]
    fn web_cross_tab_merge_propagates_newer_preference_sync_switches() {
        let mut tab1 = Session::open_web_cache(None);
        let mut tab2 = Session::open_web_cache(None);

        tab1.execute(
            "sync.setPreferenceSync",
            &json!({
                "sync_theme": true,
                "sync_toolbar_position": true,
                "sync_ui_scale": true,
                "sync_session_state": true,
            }),
        )
        .unwrap();
        let delta1 = tab1.take_web_storage_delta(true);
        let global1 = delta1.global.expect("tab1 delta should carry global state");

        let mut patch = crate::web_storage::WebStorageRemotePatch {
            global: Some(global1.clone()),
            ..Default::default()
        };
        patch.revisions.global_rev = 1;
        let res = tab2.apply_web_storage_remote_patch(patch);
        assert!(res.changed_ui);
        assert!(tab2.is_sync_theme_enabled());
        assert!(tab2.is_sync_toolbar_position_enabled());
        assert!(tab2.is_sync_ui_scale_enabled());
        assert!(tab2.is_sync_session_state_enabled());

        // Turn theme, UI scale, and session sync back OFF on tab2 and verify monotonic IDB commit keeps tab2's newer OFF.
        tab2.execute(
            "sync.setPreferenceSync",
            &json!({
                "sync_theme": false,
                "sync_ui_scale": false,
                "sync_session_state": false,
            }),
        )
        .unwrap();
        let merged =
            crate::web_storage::merge_global_states_for_commit(&tab2.sync.global, &global1);
        assert!(!merged.sync_theme);
        assert!(merged.sync_toolbar_position);
        assert!(!merged.sync_ui_scale);
        assert!(!merged.sync_session_state);
    }

    #[test]
    fn sync_session_state_toggle_defaults_off_and_persists_per_device_locally() {
        let device_a_root = temp_dir("session_sync_toggle_device_a");
        let device_b_root = temp_dir("session_sync_toggle_device_b");
        let acct = fake_account("u-sess-toggle", "sess@example.com", "sess_user");

        // Fresh Device A install: toggle defaults to Off.
        let mut device_a = Session::open_desktop_library(device_a_root.0.clone());
        assert!(!device_a.is_sync_session_state_enabled());
        let initial_status = device_a.execute("sync.status", &json!({})).unwrap();
        assert_eq!(initial_status["syncSessionState"], json!(false));

        device_a.enter_online_server_session(
            acct.clone(),
            SyncPullResponse {
                server_cursor: 1,
                user: acct.user.clone(),
                notebooks: Vec::new(),
                folders: Vec::new(),
                studio_prefs: None,
                session_state: None,
                e2ee_state: Default::default(),
                encryption_mode: Default::default(),
                e2ee_key_bundle: None,
            },
        );
        assert!(!device_a.is_sync_session_state_enabled());

        // Enable on Device A via command: persists strictly locally without dirtying studio_prefs.
        let resp = device_a
            .execute(
                "sync.setPreferenceSync",
                &json!({ "sync_session_state": true }),
            )
            .unwrap();
        assert_eq!(resp["syncSessionState"], json!(true));
        assert!(device_a.is_sync_session_state_enabled());
        assert_eq!(
            device_a.cloud_pending_changes_count(),
            0,
            "toggling local opt-in must not dirty studio_prefs push"
        );
        device_a.flush_for_exit();
        drop(device_a);

        // Device A restart restores On from device-local active_session.json.
        let mut reopened_a = Session::open_desktop_library(device_a_root.0.clone());
        assert!(reopened_a.is_sync_session_state_enabled());
        let active_session_raw =
            std::fs::read_to_string(device_a_root.0.join(papercraft_sync::GLOBAL_SYNC_FILE))
                .unwrap();
        assert!(active_session_raw.contains("\"sync_session_state\": true"));

        // Turning it back Off on Device A persists across restart.
        reopened_a
            .execute(
                "sync.setPreferenceSync",
                &json!({ "syncSessionState": false }),
            )
            .unwrap();
        reopened_a.flush_for_exit();
        drop(reopened_a);
        let reopened_a_off = Session::open_desktop_library(device_a_root.0.clone());
        assert!(!reopened_a_off.is_sync_session_state_enabled());

        // Fresh Device B signing into the same Server account STILL defaults to Off (per-device opt-in).
        let mut device_b = Session::open_desktop_library(device_b_root.0.clone());
        device_b.enter_online_server_session(
            acct.clone(),
            SyncPullResponse {
                server_cursor: 1,
                user: acct.user,
                notebooks: Vec::new(),
                folders: Vec::new(),
                studio_prefs: None,
                session_state: None,
                e2ee_state: Default::default(),
                encryption_mode: Default::default(),
                e2ee_key_bundle: None,
            },
        );
        assert!(
            !device_b.is_sync_session_state_enabled(),
            "enabling session sync on Device A must never auto-enable Device B"
        );
    }

    #[test]
    fn second_desktop_instance_opens_read_only_until_first_drops() {
        let dir = temp_dir("single_instance_lock");
        let mut first = Session::open_desktop_library(dir.0.clone());
        assert!(!first.is_local_storage_locked());
        first
            .execute("notebook.create", &json!({ "title": "Primary Owner" }))
            .unwrap();
        first.save_library().unwrap();

        let mut second = Session::open_desktop_library(dir.0.clone());
        assert!(second.is_local_storage_locked());
        assert!(
            second
                .local_storage_status()
                .lock_reason
                .as_deref()
                .is_some_and(|r| r.contains("Another PaperCraft window"))
        );
        assert!(second.save_library().is_err());

        drop(second);
        drop(first);

        let third = Session::open_desktop_library(dir.0.clone());
        assert!(!third.is_local_storage_locked());
        assert!(third.notebooks.iter().any(|d| d.title == "Primary Owner"));
    }

    #[test]
    fn workspace_lock_handoff_allows_new_instance_and_freezes_old_writes() {
        let dir = temp_dir("lock_handoff_allow_new");
        let mut first = Session::open_desktop_library(dir.0.clone());
        assert!(!first.is_local_storage_locked());
        first
            .execute("notebook.create", &json!({ "title": "Before Handoff" }))
            .unwrap();
        first.save_library().unwrap();

        let _handoff = first.release_workspace_lock_for_handoff();
        assert!(first.is_lock_released_for_handoff());
        assert!(first.is_local_storage_locked());
        assert!(!first.local_storage_status().storage_locked);
        assert!(first.save_library().is_err());
        assert!(first.save_prefs().is_err());

        let second = Session::open_desktop_library(dir.0.clone());
        assert!(!second.is_local_storage_locked());
        assert!(second.notebooks.iter().any(|d| d.title == "Before Handoff"));
    }

    #[test]
    fn workspace_lock_handoff_restore_recovers_or_degrades_to_read_only() {
        let dir = temp_dir("lock_handoff_restore");
        let mut primary = Session::open_desktop_library(dir.0.clone());
        assert!(!primary.is_local_storage_locked());

        // Restore succeeds when no peer claimed the lock.
        let handoff_free = primary.release_workspace_lock_for_handoff();
        assert!(primary.restore_workspace_lock_after_handoff(handoff_free));
        assert!(!primary.is_lock_released_for_handoff());
        assert!(!primary.is_local_storage_locked());

        // Restore degrades to read-only if another instance grabbed the lock meanwhile.
        let handoff_taken = primary.release_workspace_lock_for_handoff();
        let peer = Session::open_desktop_library(dir.0.clone());
        assert!(!peer.is_local_storage_locked());
        assert!(!primary.restore_workspace_lock_after_handoff(handoff_taken));
        assert!(!primary.is_lock_released_for_handoff());
        assert!(primary.is_local_storage_locked());
        assert!(primary.local_storage_status().storage_locked);
        assert!(
            primary
                .local_storage_status()
                .lock_reason
                .as_deref()
                .is_some_and(|r| r.contains("Another PaperCraft window"))
        );

        // A session that was already read-only stays read-only after restore.
        let mut readonly = Session::open_desktop_library(dir.0.clone());
        assert!(readonly.is_local_storage_locked());
        let ro_handoff = readonly.release_workspace_lock_for_handoff();
        assert!(readonly.restore_workspace_lock_after_handoff(ro_handoff));
        assert!(readonly.is_local_storage_locked());
        assert!(readonly.local_storage_status().storage_locked);
    }

    #[test]
    fn open_desktop_library_with_lock_wait_waits_for_exiting_holder() {
        let dir = temp_dir("lock_wait_open");
        let mut first = Session::open_desktop_library(dir.0.clone());
        assert!(!first.is_local_storage_locked());
        first
            .execute("notebook.create", &json!({ "title": "Exiting Owner" }))
            .unwrap();
        first.save_library().unwrap();

        let handle = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(120));
            drop(first);
        });
        let reopened =
            Session::open_desktop_library_with_lock_wait(dir.0.clone(), Duration::from_secs(2));
        handle.join().unwrap();
        assert!(!reopened.is_local_storage_locked());
        assert!(
            reopened
                .notebooks
                .iter()
                .any(|d| d.title == "Exiting Owner")
        );
    }

    #[test]
    fn multi_server_same_user_id_isolates_caches_and_forgetting_one_preserves_other() {
        let dir = temp_dir("multi_server_iso");
        let mut session = Session::open_desktop_library(dir.0.clone());

        let mut acct_alpha = fake_account("shared-uid", "u@alpha.example", "shared");
        acct_alpha.server_url = "http://alpha.example:8787".to_string();
        session.enter_online_server_session(acct_alpha.clone(), empty_pull_for(&acct_alpha, 0));
        session
            .execute("notebook.create", &json!({ "title": "Alpha Note" }))
            .unwrap();
        session.save_library().unwrap();
        let alpha_dir =
            resolve_account_library_dir(&dir.0, &acct_alpha.server_url, &acct_alpha.user.user_id);

        let mut acct_beta = fake_account("shared-uid", "u@beta.example", "shared");
        acct_beta.server_url = "http://beta.example:8787".to_string();
        session.enter_online_server_session(acct_beta.clone(), empty_pull_for(&acct_beta, 0));
        session
            .execute("notebook.create", &json!({ "title": "Beta Note" }))
            .unwrap();
        session.save_library().unwrap();
        let beta_dir =
            resolve_account_library_dir(&dir.0, &acct_beta.server_url, &acct_beta.user.user_id);

        assert_ne!(alpha_dir, beta_dir);
        assert!(alpha_dir.is_dir());
        assert!(beta_dir.is_dir());

        assert!(
            session
                .forget_server_account(&acct_beta.server_url, "shared-uid")
                .unwrap()
        );
        assert!(!beta_dir.exists());
        assert!(alpha_dir.is_dir());

        session
            .switch_to_cached_server_account(&acct_alpha.server_url, "shared-uid")
            .unwrap();
        assert!(session.notebooks.iter().any(|d| d.title == "Alpha Note"));
        assert!(!session.notebooks.iter().any(|d| d.title == "Beta Note"));
    }

    #[test]
    fn newer_schema_manifest_locks_storage_without_overwriting() {
        let dir = temp_dir("future_manifest_lock");
        let profile_id = {
            let mut session = Session::open_desktop_library(dir.0.clone());
            session
                .execute("notebook.create", &json!({ "title": "Protected Notes" }))
                .unwrap();
            session.save_library().unwrap();
            session
                .active_local_profile()
                .unwrap()
                .local_profile_id
                .clone()
        };

        let prof_dir = papercraft_sync::profile_library_dir(&dir.0, &profile_id);
        let manifest_path = prof_dir.join(papercraft_sync::SYNC_MANIFEST_FILE);
        let future_manifest = papercraft_sync::SyncManifest {
            schema_version: papercraft_sync::types::SYNC_MANIFEST_SCHEMA_VERSION + 10,
            ..Default::default()
        };
        let original_bytes = serde_json::to_vec(&future_manifest).unwrap();
        std::fs::write(&manifest_path, &original_bytes).unwrap();

        let mut reopened = Session::open_desktop_library(dir.0.clone());
        assert!(reopened.is_local_storage_locked());
        reopened.flush_for_exit();
        assert_eq!(std::fs::read(&manifest_path).unwrap(), original_bytes);
    }

    #[test]
    fn deduplicate_retires_stale_user_id_when_clean_and_preserves_when_dirty() {
        let dir = temp_dir("dedup_stale_uid");
        let uuid_old = "550e8400-e29b-41d4-a716-446655440010";
        let uuid_new = "550e8400-e29b-41d4-a716-446655440020";

        let mut session = Session::open_desktop_library(dir.0.clone());
        let old_acct = fake_account(uuid_old, "alyx@gmail.com", "alyx");
        session.enter_online_server_session(old_acct.clone(), empty_pull_for(&old_acct, 1));
        session
            .execute("notebook.create", &json!({ "title": "Old Note" }))
            .unwrap();
        // Old account still has 1 unsynced notebook -> logging in with new user_id MUST preserve old cache!
        assert!(session.server_account_pending_changes_count(&old_acct.server_url, uuid_old) >= 1);

        let new_acct = fake_account(uuid_new, "ALYX@gmail.com", "alyx");
        session.enter_online_server_session(new_acct.clone(), empty_pull_for(&new_acct, 1));
        assert_eq!(
            session.remembered_server_accounts().len(),
            2,
            "dirty stale account must not be auto-retired while unsynced edits exist"
        );

        // Now test clean stale account: should be automatically retired on login and on desktop reopen.
        let clean_dir = temp_dir("dedup_stale_uid_clean");
        let mut clean_session = Session::open_desktop_library(clean_dir.0.clone());
        clean_session.enter_online_server_session(old_acct.clone(), empty_pull_for(&old_acct, 1));
        let old_cache_dir =
            resolve_account_library_dir(&clean_dir.0, &old_acct.server_url, uuid_old);
        assert!(old_cache_dir.is_dir());

        clean_session.enter_online_server_session(new_acct.clone(), empty_pull_for(&new_acct, 1));
        assert_eq!(clean_session.remembered_server_accounts().len(), 1);
        assert_eq!(
            clean_session.remembered_server_accounts()[0].user_id,
            uuid_new
        );
        assert!(!old_cache_dir.exists());
        assert!(clean_session.has_cached_server_account(&new_acct.server_url, uuid_new));
        assert!(!clean_session.has_cached_server_account(&old_acct.server_url, uuid_old));

        // Simulate legacy disk state where both entries exist on disk; startup cleans it automatically.
        clean_session.sync.global.remember_server_account(&old_acct);
        clean_session.sync_persist_global_state();
        drop(clean_session);
        let reopened = Session::open_desktop_library(clean_dir.0.clone());
        assert_eq!(reopened.remembered_server_accounts().len(), 1);
        assert_eq!(reopened.remembered_server_accounts()[0].user_id, uuid_new);
    }

    #[test]
    fn deduplicate_retires_alias_urls_and_respects_pending_and_server_id() {
        let dir = temp_dir("dedup_alias_urls");
        let uuid = "550e8400-e29b-41d4-a716-446655440030";
        let mut session = Session::open_desktop_library(dir.0.clone());

        let mut acct_localhost = fake_account(uuid, "alyx@gmail.com", "alyx");
        acct_localhost.server_url = "http://localhost:8787".to_string();
        session.enter_online_server_session(
            acct_localhost.clone(),
            empty_pull_for(&acct_localhost, 1),
        );
        let localhost_dir = resolve_account_library_dir(&dir.0, &acct_localhost.server_url, uuid);
        assert!(localhost_dir.is_dir());

        // Switching to 127.0.0.1 with clean localhost cache deduplicates localhost automatically.
        let mut acct_ip = fake_account(uuid, "alyx@gmail.com", "alyx");
        acct_ip.server_url = "http://127.0.0.1:8787".to_string();
        session.enter_online_server_session(acct_ip.clone(), empty_pull_for(&acct_ip, 1));
        assert_eq!(session.remembered_server_accounts().len(), 1);
        assert_eq!(
            session.remembered_server_accounts()[0].server_url,
            "http://127.0.0.1:8787"
        );
        assert!(!localhost_dir.exists());

        // Different LAN URL with non-UUID id waits until server_id observation confirms same physical server.
        let non_uuid_dir = temp_dir("dedup_server_id_obs");
        let mut obs_sess = Session::open_desktop_library(non_uuid_dir.0.clone());
        let mut lan_acct = fake_account("user-custom-1", "alyx@gmail.com", "alyx");
        lan_acct.server_url = "http://192.168.1.44:8787".to_string();
        obs_sess.enter_online_server_session(lan_acct.clone(), empty_pull_for(&lan_acct, 1));

        let mut ip_acct = fake_account("user-custom-1", "alyx@gmail.com", "alyx");
        ip_acct.server_url = "http://127.0.0.1:8787".to_string();
        obs_sess.enter_online_server_session(ip_acct.clone(), empty_pull_for(&ip_acct, 1));
        assert_eq!(obs_sess.remembered_server_accounts().len(), 2);

        // Observing matching server_id on both URLs deduplicates automatically.
        assert!(obs_sess.record_observed_server_id("http://127.0.0.1:8787", "srv-same"));
        assert_eq!(obs_sess.remembered_server_accounts().len(), 2);
        assert!(obs_sess.record_observed_server_id("http://192.168.1.44:8787", "srv-same"));
        assert_eq!(obs_sess.remembered_server_accounts().len(), 1);
        assert_eq!(
            obs_sess.remembered_server_accounts()[0].server_url,
            "http://127.0.0.1:8787"
        );

        // Distinct server_id NEVER merges even if user_id and email match.
        let mut other_srv = fake_account("user-custom-1", "alyx@gmail.com", "alyx");
        other_srv.server_url = "http://100.64.0.9:8787".to_string();
        other_srv.server_id = Some("srv-different".to_string());
        obs_sess.enter_online_server_session(other_srv, empty_pull_for(&ip_acct, 1));
        assert_eq!(obs_sess.remembered_server_accounts().len(), 2);
    }

    #[test]
    fn deduplicate_desktop_protects_shared_legacy_and_corrupt_manifest_dirs() {
        let dir = temp_dir("dedup_legacy_protect");
        let uuid = "550e8400-e29b-41d4-a716-446655440040";
        let legacy_dir = papercraft_sync::account_library_dir(&dir.0, uuid);
        std::fs::create_dir_all(&legacy_dir).unwrap();
        let sentinel = legacy_dir.join("keep_me.txt");
        std::fs::write(&sentinel, b"important").unwrap();

        let mut session = Session::open_desktop_library(dir.0.clone());
        let mut a1 = fake_account(uuid, "alyx@gmail.com", "alyx");
        a1.server_url = "http://localhost:8787".to_string();
        let mut a2 = fake_account(uuid, "alyx@gmail.com", "alyx");
        a2.server_url = "http://127.0.0.1:8787".to_string();

        // Both map to unstamped legacy_dir -> cand_dir == canon_dir so legacy_dir is never deleted!
        session.sync.global.remember_server_account(&a1);
        session.sync.global.remember_server_account(&a2);
        assert!(session.deduplicate_server_accounts());
        assert_eq!(session.remembered_server_accounts().len(), 1);
        assert!(sentinel.exists());

        // Corrupt manifest in scoped duplicate dir prevents auto-retirement!
        let cand_scoped = papercraft_sync::account_library_dir_for_server(
            &dir.0,
            "http://192.168.1.50:8787",
            uuid,
        );
        std::fs::create_dir_all(&cand_scoped).unwrap();
        std::fs::write(
            cand_scoped.join(papercraft_sync::SYNC_MANIFEST_FILE),
            b"{corrupt",
        )
        .unwrap();
        let mut a3 = fake_account(uuid, "alyx@gmail.com", "alyx");
        a3.server_url = "http://192.168.1.50:8787".to_string();
        session.sync.global.remember_server_account(&a3);
        // Set a2 newer so a2 is canonical and a3 is candidate.
        session.sync.global.remember_server_account(&a2);
        assert!(!session.can_safely_retire_duplicate_account(
            &papercraft_sync::RememberedServerAccount::from_session(&a3)
        ));
        assert_eq!(session.remembered_server_accounts().len(), 2);
        assert!(cand_scoped.exists());
    }

    #[test]
    fn apply_sync_outcome_ignores_stale_and_unchanged_prefs_preserving_live_pen_drag_and_switches()
    {
        let acct = fake_account("u-stale-prefs", "staleprefs@example.com", "staleprefs");
        let mut session = Session::open_web_cache(None);

        let v5_prefs = papercraft_doc::UserStudioConfig {
            library_view_mode: papercraft_doc::LibraryViewMode::Grid,
            toolbar_auto_hide: false,
            ..Default::default()
        };
        session.enter_online_server_session(
            acct.clone(),
            make_pull_prefs_response(acct.user.clone(), 5, v5_prefs.clone(), 5),
        );

        // Toggle Grid -> List, auto-hide ON, brush size 8.0 and push v6.
        session
            .execute("library.setViewPrefs", &json!({ "view_mode": "list" }))
            .unwrap();
        session
            .execute("theme.set", &json!({ "toolbar_auto_hide": true }))
            .unwrap();
        session
            .execute(
                "pen.setSettings",
                &json!({ "kind": "BrushPen", "size": 8.0, "persist_size": true }),
            )
            .unwrap();
        let push_v6 = session
            .prepare_sync_batch()
            .unwrap()
            .prefs_push
            .expect("v6 prefs push");
        assert_eq!(push_v6.base_version, 5);

        let mut ack_and_stale =
            make_ack_prefs_outcome(acct.user.clone(), 6, push_v6.content_hash.clone(), 6);
        ack_and_stale.updated_prefs = Some(papercraft_sync_protocol::RemotePrefsRecord {
            version: 5,
            updated_at_ms: 5_000,
            content_hash: papercraft_sync_protocol::canonical_prefs_hash(&v5_prefs),
            prefs: Some(v5_prefs.clone()),
            encrypted_prefs_b64: None,
            ciphertext_sha256: None,
        });
        session.apply_sync_outcome(ack_and_stale).unwrap();
        assert_eq!(session.synced_prefs_version(), 6);
        assert_eq!(
            session.prefs.library_view_mode,
            papercraft_doc::LibraryViewMode::List
        );
        assert!(session.prefs.toolbar_auto_hide);
        assert!(
            (session.prefs.pen_sizes[papercraft_doc::PenKind::BrushPen.index()] - 8.0).abs() < 1e-4
        );

        // Older standalone remote prefs (v5 < v6) must also be completely ignored.
        let rev_before_stale = session.revision;
        session
            .apply_sync_outcome(make_remote_prefs_outcome(acct.user.clone(), 5, v5_prefs, 5))
            .unwrap();
        assert_eq!(session.revision, rev_before_stale);
        assert_eq!(session.last_server_cursor(), 6);
        assert_eq!(session.synced_prefs_version(), 6);
        assert_eq!(
            session.prefs.library_view_mode,
            papercraft_doc::LibraryViewMode::List
        );
        assert!(session.prefs.toolbar_auto_hide);

        // Unchanged v6 pull during a live unpersisted brush-size drag must not snap back or bump rev.
        session
            .execute(
                "pen.setSettings",
                &json!({ "kind": "BrushPen", "size": 12.5, "persist_size": false }),
            )
            .unwrap();
        let rev_before_noop = session.revision;
        session
            .apply_sync_outcome(make_remote_prefs_outcome(
                acct.user.clone(),
                6,
                push_v6.prefs.clone().unwrap(),
                6,
            ))
            .unwrap();
        assert_eq!(session.revision, rev_before_noop);
        assert!(
            (session.pen(papercraft_doc::PenKind::BrushPen).size - 12.5).abs() < 1e-4,
            "unchanged pull must preserve active unpersisted brush size drag"
        );

        // Rapid toggle List -> Grid (push in flight) -> List with mid-flight flush keeps List dirty.
        session
            .execute("library.setViewPrefs", &json!({ "view_mode": "grid" }))
            .unwrap();
        let grid_push = session
            .prepare_sync_batch()
            .unwrap()
            .prefs_push
            .expect("grid push");
        assert_eq!(grid_push.base_version, 6);
        assert_eq!(
            grid_push.prefs.as_ref().unwrap().library_view_mode,
            papercraft_doc::LibraryViewMode::Grid
        );

        session
            .execute("library.setViewPrefs", &json!({ "view_mode": "list" }))
            .unwrap();
        // Simulate Web frame flush while push is in flight.
        session.sync_flush_dirty_flags_to_manifest();
        assert!(
            session.sync.prefs_dirty_pending,
            "mid-flight flush must preserve prefs_dirty_pending while a push is in flight"
        );

        session
            .apply_sync_outcome(make_ack_prefs_outcome(
                acct.user,
                7,
                grid_push.content_hash,
                7,
            ))
            .unwrap();
        assert_eq!(session.synced_prefs_version(), 7);
        assert_eq!(
            session.prefs.library_view_mode,
            papercraft_doc::LibraryViewMode::List
        );
        assert!(session.sync.manifest.prefs_dirty);
        assert!(
            !session.sync.prefs_dirty_pending,
            "flush_active_workspace_to_storage promotes prefs_dirty_pending into manifest.prefs_dirty once in_flight_pushed_prefs is cleared"
        );
        assert_eq!(session.cloud_pending_changes_count(), 1);

        let follow_up = session
            .prepare_sync_batch()
            .unwrap()
            .prefs_push
            .expect("follow-up push for toggled-back List");
        assert_eq!(follow_up.base_version, 7);
        assert_eq!(
            follow_up.prefs.as_ref().unwrap().library_view_mode,
            papercraft_doc::LibraryViewMode::List
        );
    }

    #[test]
    fn rebind_active_account_server_url_moves_default_dir_preserves_pending_and_reloads() {
        let dir = temp_dir("rebind_default_dir");
        let old_url = "http://10.176.235.10:8787";
        let new_url = "http://10.227.126.20:8787";
        let mut session = Session::open_desktop_library(dir.0.clone());

        let mut acct = fake_account("u-rebind", "rebind@example.com", "rebind");
        acct.server_url = old_url.to_string();
        acct.server_id = Some("srv-hotspot-1".to_string());
        let pull = empty_pull_for(&acct, 4);
        session.enter_online_server_session(acct.clone(), pull);

        session
            .execute("notebook.create", &json!({ "title": "Hotspot Notes" }))
            .unwrap();
        let nb_id = session.doc.id.clone();
        assert!(session.cloud_pending_changes_count() >= 1);

        session.record_sync_failure(
            true,
            "Server is currently unreachable. Verify it is running and reachable over your LAN or VPN."
                .to_string(),
        );
        session.set_sync_in_flight(true);

        let old_dir = papercraft_sync::account_library_dir_for_server(&dir.0, old_url, "u-rebind");
        let new_dir = papercraft_sync::account_library_dir_for_server(&dir.0, new_url, "u-rebind");
        assert!(old_dir.exists());
        assert!(!new_dir.exists());

        let res = session
            .execute(
                "sync.setServerUrl",
                &json!({
                    "url": "http://10.227.126.20:8787/",
                    "observed_server_id": "srv-hotspot-1",
                }),
            )
            .unwrap();
        assert_eq!(res["serverUrl"], new_url);
        assert_eq!(res["previousServerUrl"], old_url);
        assert_eq!(res["reboundActiveAccount"], true);

        assert_eq!(
            session.active_account_session().unwrap().server_url,
            new_url
        );
        assert_eq!(session.preferred_server_url(), new_url);
        assert!(!session.is_sync_in_flight());
        assert!(session.sync_status_summary().last_error.is_none());
        assert!(session.cloud_pending_changes_count() >= 1);
        assert!(!old_dir.exists(), "old IP cache folder should be moved");
        assert!(new_dir.exists(), "new IP cache folder should exist");
        assert_eq!(session.remembered_server_accounts().len(), 1);
        assert_eq!(session.remembered_server_accounts()[0].server_url, new_url);

        let loaded_manifest = match papercraft_sync::load_manifest_checked(&new_dir) {
            papercraft_sync::StoreLoadOutcome::Loaded(m) => m,
            other => panic!("expected loaded manifest at new_dir, got {other:?}"),
        };
        assert_eq!(loaded_manifest.server_url.as_deref(), Some(new_url));

        drop(session);

        // Simulate full app restart and confirm active session & pending notebook reload intact.
        let reloaded = Session::open_desktop_library(dir.0.clone());
        let reloaded_acct = reloaded
            .active_account_session()
            .expect("reloaded active cloud session");
        assert_eq!(reloaded_acct.server_url, new_url);
        assert_eq!(reloaded_acct.server_id.as_deref(), Some("srv-hotspot-1"));
        assert!(reloaded.notebooks.iter().any(|n| n.id == nb_id));
        assert!(reloaded.cloud_pending_changes_count() >= 1);
    }

    #[test]
    fn rebind_active_account_server_url_blocks_conflicting_server_id_without_mutating_state() {
        let dir = temp_dir("rebind_conflict_sid");
        let old_url = "http://10.176.235.10:8787";
        let new_url = "http://10.227.126.20:8787";
        let mut session = Session::open_desktop_library(dir.0.clone());

        let mut acct = fake_account("u-sid", "sid@example.com", "siduser");
        acct.server_url = old_url.to_string();
        acct.server_id = Some("srv-alpha".to_string());
        let pull = empty_pull_for(&acct, 1);
        session.enter_online_server_session(acct, pull);

        let old_dir = papercraft_sync::account_library_dir_for_server(&dir.0, old_url, "u-sid");
        let new_dir = papercraft_sync::account_library_dir_for_server(&dir.0, new_url, "u-sid");
        assert!(old_dir.exists());

        let err = session
            .execute(
                "sync.setServerUrl",
                &json!({
                    "url": new_url,
                    "observed_server_id": "srv-beta",
                }),
            )
            .expect_err("different server_id must block active-account rebinding");
        assert!(
            err.to_string()
                .contains("different Paper Craft Sync server")
        );
        assert_eq!(
            session.active_account_session().unwrap().server_url,
            old_url
        );
        assert!(old_dir.exists());
        assert!(!new_dir.exists());
    }

    #[test]
    fn rebind_active_account_server_url_preserves_custom_storage_binding_in_place() {
        let root_dir = temp_dir("rebind_custom_root");
        let custom_dir = temp_dir("rebind_custom_folder");
        fs::create_dir_all(&custom_dir.0).unwrap();
        let old_url = "http://10.176.235.10:8787";
        let new_url = "http://10.227.126.20:8787";

        let mut session = Session::open_desktop_library(root_dir.0.clone());
        let mut acct = fake_account("u-custom", "custom@example.com", "custom");
        acct.server_url = old_url.to_string();
        acct.server_id = Some("srv-custom".to_string());
        let pull = empty_pull_for(&acct, 2);
        session.enter_online_server_session(acct, pull);

        let owner = papercraft_sync::OwnerId::CloudUser("u-custom".to_string());
        let custom_loc = papercraft_sync::StorageLocation::CustomPath {
            path: custom_dir.0.clone(),
        };
        let prepared = session
            .begin_storage_migration(
                custom_loc.clone(),
                papercraft_sync::DestinationConflictPolicy::FailIfPopulated,
            )
            .unwrap();
        let completed = prepared.execute(&mut |_| {}).unwrap();
        session.finish_storage_migration(completed);
        session
            .execute("notebook.create", &json!({ "title": "Custom Folder Note" }))
            .unwrap();
        let nb_id = session.doc.id.clone();

        let res = session
            .execute(
                "sync.setServerUrl",
                &json!({ "url": new_url, "observed_server_id": "srv-custom" }),
            )
            .unwrap();
        assert_eq!(res["reboundActiveAccount"], true);
        assert_eq!(session.library.dir.as_deref(), Some(custom_dir.0.as_path()));
        assert!(
            session
                .sync
                .global
                .storage_binding_for(&owner, Some(old_url))
                .is_none(),
            "old server_url binding must be transferred"
        );
        let new_binding = session
            .sync
            .global
            .storage_binding_for(&owner, Some(new_url))
            .expect("custom storage binding should be re-keyed to new server URL");
        assert_eq!(new_binding.location, custom_loc);

        drop(session);

        let reloaded = Session::open_desktop_library(root_dir.0.clone());
        assert_eq!(
            reloaded.active_account_session().unwrap().server_url,
            new_url
        );
        assert_eq!(
            reloaded.library.dir.as_deref(),
            Some(custom_dir.0.as_path())
        );
        assert!(reloaded.notebooks.iter().any(|n| n.id == nb_id));
    }

    #[test]
    fn rebind_active_account_server_url_migrates_e2ee_keystore_and_keeps_repo_encrypted() {
        let dir = temp_dir("rebind_e2ee_keystore");
        let old_url = "http://10.176.235.10:8787";
        let new_url = "http://10.227.126.20:8787";
        let uid = "u-e2ee-rebind";

        let keystore = Arc::new(papercraft_sync::MemoryOnlyKeyStore::new());
        let mut session = Session::open_desktop_library(dir.0.clone());
        session.configure_key_store(keystore.clone());

        let mut acct = fake_account(uid, "e2ee@example.com", "e2ee");
        acct.server_url = old_url.to_string();
        acct.server_id = None;
        acct.user.e2ee_state = papercraft_sync_protocol::E2eeAccountState::Active;
        acct.user.encryption_mode = papercraft_sync_protocol::AccountEncryptionMode::EndToEnd;

        let dek = papercraft_sync::AccountDek::generate().unwrap();
        let old_ks_id = crate::e2ee::keystore_id_for_session(None, old_url, uid);
        papercraft_sync::SecureKeyStore::store_dek(keystore.as_ref(), &old_ks_id, &dek).unwrap();
        let key_ctx = papercraft_sync::AccountKeyContext::new(uid.to_string(), 1, Arc::new(dek));
        let pull = empty_pull_for(&acct, 3);
        session.enter_online_server_session_with_key(acct, pull, Some(key_ctx), true);
        session
            .execute("notebook.create", &json!({ "title": "Secret Notes" }))
            .unwrap();

        let res = session
            .execute(
                "sync.setServerUrl",
                &json!({
                    "url": new_url,
                    "observed_server_id": "srv-e2ee-1",
                }),
            )
            .unwrap();
        assert_eq!(res["reboundActiveAccount"], true);

        let new_ks_id = crate::e2ee::keystore_id_for_session(Some("srv-e2ee-1"), new_url, uid);
        assert!(
            papercraft_sync::SecureKeyStore::load_dek(keystore.as_ref(), &new_ks_id)
                .unwrap()
                .is_some(),
            "DEK must be migrated under the new keystore key"
        );
        assert!(
            papercraft_sync::SecureKeyStore::load_dek(keystore.as_ref(), &old_ks_id)
                .unwrap()
                .is_none(),
            "old URL-scoped keystore entry should be cleaned up after migration"
        );

        // New edits after rebind must still be written encrypted (PCE1 envelope) into new_dir.
        session
            .execute("notebook.rename", &json!({ "title": "Secret Notes v2" }))
            .unwrap();
        session.save_library().unwrap();
        let new_dir = papercraft_sync::account_library_dir_for_server(&dir.0, new_url, uid);
        let mut found_encrypted_nb = false;
        for entry in fs::read_dir(&new_dir).unwrap() {
            let path = entry.unwrap().path();
            if path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(papercraft_sync::is_any_notebook_filename)
            {
                let bytes = fs::read(&path).unwrap();
                assert!(
                    papercraft_sync::is_pce1_envelope(&bytes),
                    "rebound E2EE notebook `{}` must stay encrypted on disk",
                    path.display()
                );
                found_encrypted_nb = true;
            }
        }
        assert!(found_encrypted_nb, "expected encrypted notebook in new_dir");
    }

    #[test]
    fn rebind_active_account_server_url_rekeys_web_cache_and_emits_idb_delta() {
        let old_url = "http://10.176.235.10:8787";
        let new_url = "http://10.227.126.20:8787";
        let uid = "u-web-rebind";

        let mut session = Session::open_web_cache(None);
        let mut acct = fake_account(uid, "web@example.com", "webuser");
        acct.server_url = old_url.to_string();
        acct.server_id = Some("srv-web-1".to_string());
        let pull = empty_pull_for(&acct, 1);
        session.enter_online_server_session(acct, pull);
        session
            .execute("notebook.create", &json!({ "title": "Web Draft" }))
            .unwrap();
        let nb_id = session.doc.id.clone();
        let _ = session.take_web_storage_delta(false);

        let res = session
            .execute(
                "sync.setServerUrl",
                &json!({ "url": new_url, "observed_server_id": "srv-web-1" }),
            )
            .unwrap();
        assert_eq!(res["reboundActiveAccount"], true);

        let old_ws = crate::web_storage::cloud_workspace_key(old_url, uid);
        let new_ws = crate::web_storage::cloud_workspace_key(new_url, uid);
        let delta = session.take_web_storage_delta(false);
        assert!(!delta.is_empty());
        assert!(delta.delete_workspaces.contains(&old_ws));
        assert!(delta.put_workspaces.contains_key(&new_ws));
        assert!(delta.put_notebooks.contains_key(&(new_ws, nb_id)));
        assert!(delta.global.is_some());

        let old_cache_key = super::cloud_account_cache_key(old_url, uid);
        let new_cache_key = super::cloud_account_cache_key(new_url, uid);
        assert!(!session.sync.web_cloud_bundles.contains_key(&old_cache_key));
        assert!(session.sync.web_cloud_bundles.contains_key(&new_cache_key));
    }

    #[test]
    fn rebind_active_account_server_url_replaces_clean_stale_dst_dir_but_rejects_unsynced_dst() {
        let dir = temp_dir("rebind_dst_conflict");
        let old_url = "http://10.176.235.10:8787";
        let clean_dst_url = "http://10.227.126.20:8787";
        let dirty_dst_url = "http://192.168.1.99:8787";
        let uid = "u-dst";

        let mut session = Session::open_desktop_library(dir.0.clone());
        let mut acct = fake_account(uid, "dst@example.com", "dstuser");
        acct.server_url = old_url.to_string();
        acct.server_id = Some("srv-dst".to_string());
        let pull = empty_pull_for(&acct, 1);
        session.enter_online_server_session(acct, pull);
        session
            .execute("notebook.create", &json!({ "title": "Live Pending Note" }))
            .unwrap();

        // Seed a dirty destination cache -> rebind must refuse without data loss.
        let dirty_dir = papercraft_sync::account_library_dir_for_server(&dir.0, dirty_dst_url, uid);
        fs::create_dir_all(&dirty_dir).unwrap();
        let mut dirty_manifest = papercraft_sync::SyncManifest {
            server_url: Some(dirty_dst_url.to_string()),
            ..Default::default()
        };
        dirty_manifest.mark_prefs_dirty("dirty-hash");
        papercraft_sync::save_manifest(&dirty_dir, &dirty_manifest).unwrap();

        let err = session
            .execute(
                "sync.setServerUrl",
                &json!({ "url": dirty_dst_url, "observed_server_id": "srv-dst" }),
            )
            .expect_err("unsynced destination cache must block rebind");
        assert!(err.to_string().contains("unsynced"));
        assert_eq!(
            session.active_account_session().unwrap().server_url,
            old_url
        );
        assert!(dirty_dir.exists());

        // Seed a clean (0 pending) stale destination cache -> rebind swaps safely.
        let clean_dir = papercraft_sync::account_library_dir_for_server(&dir.0, clean_dst_url, uid);
        fs::create_dir_all(&clean_dir).unwrap();
        let clean_manifest = papercraft_sync::SyncManifest {
            server_url: Some(clean_dst_url.to_string()),
            ..Default::default()
        };
        papercraft_sync::save_manifest(&clean_dir, &clean_manifest).unwrap();

        let res = session
            .execute(
                "sync.setServerUrl",
                &json!({ "url": clean_dst_url, "observed_server_id": "srv-dst" }),
            )
            .unwrap();
        assert_eq!(res["reboundActiveAccount"], true);
        assert_eq!(
            session.active_account_session().unwrap().server_url,
            clean_dst_url
        );
        assert!(session.cloud_pending_changes_count() >= 1);
    }

    #[test]
    fn session_state_sync_toggle_boundary_and_zero_window_metadata_leakage() {
        use papercraft_doc::{LogicalSessionState, NotebookViewPosition};
        use papercraft_sync_protocol::{
            RemoteSessionStateRecord, canonical_logical_session_hash, canonical_prefs_hash,
        };

        use super::StartupRestoreOutcome;

        let dir = temp_dir("session_state_toggle_boundary");
        let mut session = Session::open_desktop_library(dir.0.clone());
        let acct = fake_account("u-ss-toggle", "toggle@example.com", "toggleuser");
        let pull = empty_pull_for(&acct, 1);
        session.enter_online_server_session(acct.clone(), pull);

        session
            .execute("notebook.create", &json!({ "title": "Local Open" }))
            .unwrap();
        let nb_local_id = session.doc.id.clone();
        session.execute("page.add", &json!({})).unwrap();
        session
            .execute("notebook.create", &json!({ "title": "Remote Open" }))
            .unwrap();
        let nb_remote_id = session.doc.id.clone();
        session.execute("page.add", &json!({})).unwrap();
        session.execute("page.add", &json!({})).unwrap();

        // Mark notebooks clean to isolate session_state dirty tracking.
        let baseline_outcome = SyncCycleOutcome {
            new_cursor: 2,
            refreshed_session: None,
            server_user: acct.user.clone(),
            accepted_uploads: session
                .notebooks
                .iter()
                .map(|doc| papercraft_sync_protocol::AcceptedNotebookSync {
                    notebook_id: doc.id.clone(),
                    new_version: 1,
                    cursor: 2,
                    deleted: false,
                    content_hash: canonical_document_hash(doc),
                    body_hash: canonical_document_body_hash(doc),
                    meta_hash: papercraft_sync_protocol::canonical_document_meta_hash(doc),
                })
                .collect(),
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
            ack_prefs: Some((1, canonical_prefs_hash(&session.prefs))),
            updated_session_state: None,
            ack_session_state: None,
            pushed_count: 2,
            synced_at_ms: 1_000,
        };
        session.apply_sync_outcome(baseline_outcome).unwrap();
        assert!(!session.is_sync_session_state_enabled());

        // 1. Toggle OFF (default): local logical session edits NEVER dirty sync or upload.
        let local_state = LogicalSessionState::with_notebook(
            nb_local_id.clone(),
            NotebookViewPosition::new(1, Some(1.2), Some([5.0, -10.0])),
            2_000,
        );
        session
            .set_local_logical_session_state(local_state.clone(), true)
            .unwrap();
        assert!(!session.sync.manifest.session_state_dirty);
        let batch_off = session.prepare_sync_batch().unwrap();
        assert!(batch_off.session_state_push.is_none());

        // Incoming remote session state while toggle is OFF is strictly ignored.
        let remote_state = LogicalSessionState::with_notebook(
            nb_remote_id.clone(),
            NotebookViewPosition::new(2, Some(1.8), Some([40.0, -80.0])),
            3_000,
        );
        let remote_hash = canonical_logical_session_hash(&remote_state);
        let remote_record = RemoteSessionStateRecord {
            version: 1,
            updated_at_ms: 3_000,
            content_hash: remote_hash.clone(),
            state: Some(remote_state.clone()),
            encrypted_state_b64: None,
            ciphertext_sha256: None,
        };
        let off_outcome = SyncCycleOutcome {
            new_cursor: 2,
            refreshed_session: None,
            server_user: acct.user.clone(),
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
            updated_session_state: Some(remote_record.clone()),
            ack_session_state: None,
            pushed_count: 0,
            synced_at_ms: 3_100,
        };
        session.apply_sync_outcome(off_outcome).unwrap();
        assert_eq!(session.local_session_state(), Some(&local_state));
        assert!(session.take_pending_remote_session_restore().is_none());
        assert_eq!(session.synced_session_state_version(), 0);

        // 2. Toggle ON: existing local logical state marks dirty and emits logical-only push.
        session.set_sync_session_state_enabled(true);
        assert!(session.sync.manifest.session_state_dirty);
        let batch_on = session.prepare_sync_batch().unwrap();
        let ss_push = batch_on
            .session_state_push
            .as_ref()
            .expect("toggle On must prepare logical session state push");
        assert_eq!(ss_push.state.as_ref(), Some(&local_state));
        let push_json = serde_json::to_string(ss_push).unwrap();
        for forbidden in [
            "normal_geometry",
            "last_monitor",
            "outer_x",
            "outer_y",
            "frame_chrome_size",
            "maximized",
            "coordinate_space",
        ] {
            assert!(!push_json.contains(forbidden));
        }

        // Incoming strictly newer remote session state while toggle is ON wins & queues restore.
        let on_outcome = SyncCycleOutcome {
            new_cursor: 2,
            refreshed_session: None,
            server_user: acct.user.clone(),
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
            updated_session_state: Some(remote_record),
            ack_session_state: None,
            pushed_count: 0,
            synced_at_ms: 3_200,
        };
        session.apply_sync_outcome(on_outcome).unwrap();
        assert_eq!(session.local_session_state(), Some(&remote_state));
        assert_eq!(session.synced_session_state_version(), 1);
        assert!(!session.sync.manifest.session_state_dirty);
        assert!(matches!(
            session.take_pending_remote_session_restore(),
            Some(StartupRestoreOutcome::ReopenNotebook {
                ref notebook_id,
                ref view,
                ..
            }) if notebook_id == &nb_remote_id && view.page_index == 2
        ));

        // 3. Disabling toggle OFF clears pending dirty state and stops further uploads.
        let newer_local = LogicalSessionState::with_notebook(
            nb_local_id,
            NotebookViewPosition::new(0, Some(1.0), Some([0.0, 0.0])),
            4_000,
        );
        session
            .set_local_logical_session_state(newer_local, true)
            .unwrap();
        assert!(session.sync.manifest.session_state_dirty);
        session.set_sync_session_state_enabled(false);
        assert!(!session.sync.manifest.session_state_dirty);
        assert!(
            session
                .prepare_sync_batch()
                .unwrap()
                .session_state_push
                .is_none()
        );
    }
}

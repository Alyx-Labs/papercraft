//! Per-account storage location inspection, transactional folder migration orchestration,
//! and progress-reporting package backup helpers for L5 [`Session`].

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use papercraft_format::{
    PackagedTrashEntry, WorkspacePackage, load_package_bytes, save_package_bytes,
};
use papercraft_sync::{
    AccountDirectoryManager, DestinationConflictPolicy, DestinationStatus, DiskSpaceProbeFn,
    FsNotebookRepository, GlobalSyncState, LocalNotebookRepository, MigrationOutcome,
    MigrationProgress, OwnerId, RepositoryArea, StorageError, StorageLocation,
    can_safely_delete_managed_dir, execute_repository_migration, is_any_notebook_filename,
    save_global_state,
};
use papercraft_sync_protocol::normalize_server_url;
use serde::{Deserialize, Serialize};

use crate::Session;

/// Factory callback injected by platform hosts (e.g. Android SAF / iOS bookmarks) to construct a
/// [`LocalNotebookRepository`] for non-filesystem [`StorageLocation`] variants.
pub type RepositoryFactory = Arc<
    dyn Fn(&StorageLocation) -> Result<Arc<dyn LocalNotebookRepository>, StorageError>
        + Send
        + Sync,
>;

/// Read-only summary of the active account's storage configuration for the `System` UI.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountStorageSummary {
    pub owner_id: Option<OwnerId>,
    pub server_url: Option<String>,
    pub location: StorageLocation,
    pub display_path: String,
    pub fs_path: Option<PathBuf>,
    pub is_custom: bool,
    pub is_desktop_or_mobile_fs: bool,
    pub is_web_sandbox: bool,
    pub storage_locked: bool,
    pub lock_reason: Option<String>,
    pub corrupt_notebook_count: usize,
    pub newer_version_notebook_count: usize,
}

/// Result of validating a candidate target folder before starting migration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoragePrecheck {
    pub target_location: StorageLocation,
    pub target_display: String,
    pub destination_status: DestinationStatus,
    pub estimated_transfer_bytes: u64,
    pub available_space_bytes: Option<u64>,
}

/// Self-contained migration job created after freezing and flushing the active workspace,
/// safe to execute on a background worker thread.
pub struct PreparedStorageMigration {
    pub owner: OwnerId,
    pub server_url: Option<String>,
    pub target_location: StorageLocation,
    pub policy: DestinationConflictPolicy,
    src_repo: Arc<dyn LocalNotebookRepository>,
    dst_repo: Arc<dyn LocalNotebookRepository>,
    desktop_root: PathBuf,
    next_global: GlobalSyncState,
    src_cleanup_default_dir: Option<PathBuf>,
}

impl std::fmt::Debug for PreparedStorageMigration {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PreparedStorageMigration")
            .field("owner", &self.owner)
            .field("target_location", &self.target_location)
            .field("policy", &self.policy)
            .finish()
    }
}

/// Completed result returned by [`PreparedStorageMigration::execute`] back to the UI thread
/// for [`Session::finish_storage_migration`].
pub struct CompletedStorageMigration {
    pub owner: OwnerId,
    pub server_url: Option<String>,
    pub target_location: StorageLocation,
    pub policy: DestinationConflictPolicy,
    pub dst_repo: Arc<dyn LocalNotebookRepository>,
    pub committed_global: GlobalSyncState,
    pub outcome: MigrationOutcome,
}

impl PreparedStorageMigration {
    /// Executes the verified copy, atomic `active_session.json` commit, rollback-on-error, and
    /// allowlisted source cleanup on the caller's thread (intended for a background worker).
    pub fn execute<FProgress>(
        self,
        on_progress: &mut FProgress,
    ) -> Result<CompletedStorageMigration, StorageError>
    where
        FProgress: FnMut(MigrationProgress),
    {
        let root_for_commit = self.desktop_root.clone();
        let global_for_commit = self.next_global.clone();
        let outcome = execute_repository_migration(
            self.src_repo.as_ref(),
            self.dst_repo.as_ref(),
            self.policy,
            &self.owner,
            self.server_url.as_deref(),
            move || {
                save_global_state(&root_for_commit, &global_for_commit)
                    .map_err(|err| StorageError::Io(err.to_string()))
            },
            on_progress,
        )?;

        if self.policy != DestinationConflictPolicy::LinkExisting
            && let Some(ref default_src_dir) = self.src_cleanup_default_dir
            && can_safely_delete_managed_dir(&self.desktop_root, default_src_dir)
        {
            remove_empty_managed_workspace_dirs(default_src_dir);
        }

        Ok(CompletedStorageMigration {
            owner: self.owner,
            server_url: self.server_url,
            target_location: self.target_location,
            policy: self.policy,
            dst_repo: self.dst_repo,
            committed_global: self.next_global,
            outcome,
        })
    }
}

fn remove_empty_managed_workspace_dirs(dir: &Path) {
    let trash_dir = dir.join(papercraft_sync::TRASH_AREA_DIR);
    if trash_dir.is_dir()
        && fs::read_dir(&trash_dir)
            .ok()
            .is_some_and(|mut r| r.next().is_none())
    {
        let _ = fs::remove_dir(&trash_dir);
    }
    if dir.is_dir()
        && fs::read_dir(dir)
            .ok()
            .is_some_and(|mut r| r.next().is_none())
    {
        let _ = fs::remove_dir(dir);
    }
}

/// Snapshot of workspace data prepared on the UI thread for off-thread `.pcraftpkg` backup encoding.
#[derive(Clone, Debug)]
pub struct PreparedPackageExport {
    pub package: WorkspacePackage,
    pub active_notebook_count: usize,
    pub trashed_notebook_count: usize,
}

impl PreparedPackageExport {
    /// Encodes the backup archive bytes, invoking `on_step(completed, total, label)` at each stage.
    pub fn encode_with_progress<F>(self, mut on_step: F) -> Result<Vec<u8>, String>
    where
        F: FnMut(usize, usize, &str),
    {
        let total_items = self
            .active_notebook_count
            .saturating_add(self.trashed_notebook_count)
            .max(1);
        on_step(0, total_items, "Preparing notebooks and preferences…");
        let bytes = save_package_bytes(&self.package)
            .map_err(|err| format!("package export failed: {err}"))?;
        on_step(total_items, total_items, "Backup archive ready.");
        Ok(bytes)
    }
}

/// Decodes `.pcraftpkg` bytes off the UI thread before applying them into [`Session`].
pub fn decode_package_bytes_for_import(bytes: &[u8]) -> Result<WorkspacePackage, String> {
    load_package_bytes(bytes).map_err(|err| format!("invalid package archive: {err}"))
}

impl Session {
    /// Attaches an optional platform disk-space probe and custom repository factory (used by
    /// Android SAF and iOS security-scoped bookmark hosts).
    pub fn configure_storage_adapters(
        &mut self,
        disk_space_probe: Option<DiskSpaceProbeFn>,
        repository_factory: Option<RepositoryFactory>,
    ) {
        self.sync.disk_space_probe = disk_space_probe;
        self.sync.repository_factory = repository_factory;
    }

    /// Returns the active account's `(OwnerId, Option<server_url>)` pair when persistence is active.
    #[must_use]
    pub fn active_storage_owner(&self) -> Option<(OwnerId, Option<String>)> {
        if let Some(ref acct) = self.sync.active_server_session {
            return Some((
                OwnerId::CloudUser(acct.user.user_id.clone()),
                Some(acct.server_url.clone()),
            ));
        }
        if let Some(OwnerId::LocalProfile(ref pid)) = self.sync.manifest.owner_id
            && !pid.is_empty()
        {
            return Some((OwnerId::LocalProfile(pid.clone()), None));
        }
        self.active_local_profile()
            .map(|p| (OwnerId::LocalProfile(p.local_profile_id.clone()), None))
    }

    /// Constructs an unwrapped raw [`LocalNotebookRepository`] for `location` belonging to
    /// `(owner, server_url)` (never wrapped in `EncryptedNotebookRepository`).
    pub(crate) fn build_raw_repository_for_location(
        &self,
        owner: &OwnerId,
        server_url: Option<&str>,
        location: &StorageLocation,
    ) -> Result<Arc<dyn LocalNotebookRepository>, StorageError> {
        let desktop_root = self.sync.desktop_root.as_deref().ok_or_else(|| {
            StorageError::InvalidLocation(
                "Local filesystem persistence is not enabled.".to_string(),
            )
        })?;
        match location {
            StorageLocation::Default => {
                let dir = AccountDirectoryManager::default_fs_dir(desktop_root, owner, server_url);
                Ok(Arc::new(
                    FsNotebookRepository::new(dir, StorageLocation::Default)
                        .with_disk_space_probe(self.sync.disk_space_probe.clone()),
                ))
            }
            StorageLocation::CustomPath { path } => Ok(Arc::new(
                FsNotebookRepository::new(path.clone(), location.clone())
                    .with_disk_space_probe(self.sync.disk_space_probe.clone()),
            )),
            StorageLocation::CustomUri { .. } | StorageLocation::SecurityScopedBookmark { .. } => {
                let Some(ref factory) = self.sync.repository_factory else {
                    return Err(StorageError::InvalidLocation(
                        "This platform build cannot access custom URI or bookmark folders."
                            .to_string(),
                    ));
                };
                factory(location)
            }
        }
    }

    /// Constructs a [`LocalNotebookRepository`] for `location` belonging to `(owner, server_url)`.
    pub(crate) fn build_repository_for_location(
        &self,
        owner: &OwnerId,
        server_url: Option<&str>,
        location: &StorageLocation,
    ) -> Result<Arc<dyn LocalNotebookRepository>, StorageError> {
        let raw = self.build_raw_repository_for_location(owner, server_url, location)?;
        Ok(self.wrap_repo_if_unlocked(raw, owner))
    }

    /// Returns a UI-ready summary of the active account's current local storage location.
    #[must_use]
    pub fn account_storage_summary(&self) -> AccountStorageSummary {
        let owner_info = self.active_storage_owner();
        let (owner_id, server_url) = match owner_info {
            Some((o, u)) => (Some(o), u),
            None => (None, None),
        };
        let location = match owner_id.as_ref() {
            Some(owner) => AccountDirectoryManager::configured_location(
                &self.sync.global,
                owner,
                server_url.as_deref(),
            ),
            None => StorageLocation::Default,
        };
        let display_path = if let Some(ref repo) = self.library.repo {
            repo.display_location()
        } else if let Some(dir) = self.library.dir.as_deref() {
            dir.display().to_string()
        } else if self.sync.web_cache_enabled {
            "Browser IndexedDB".to_string()
        } else {
            "In-memory session".to_string()
        };
        AccountStorageSummary {
            owner_id,
            server_url,
            is_custom: location.is_custom(),
            location,
            display_path,
            fs_path: self.library.dir.clone(),
            is_desktop_or_mobile_fs: self.sync.desktop_root.is_some(),
            is_web_sandbox: self.sync.web_cache_enabled && self.sync.desktop_root.is_none(),
            storage_locked: self.is_local_storage_locked(),
            lock_reason: self
                .library
                .storage_status
                .lock_reason
                .clone()
                .or_else(|| self.sync.root_lock_reason.clone()),
            corrupt_notebook_count: self.library.storage_status.corrupt_notebook_files.len(),
            newer_version_notebook_count: self
                .library
                .storage_status
                .newer_version_notebook_files
                .len(),
        }
    }

    /// Pre-validates a candidate destination [`StorageLocation`] for the active account without
    /// modifying any files or pausing sync.
    pub fn precheck_storage_location_change(
        &self,
        target: StorageLocation,
    ) -> Result<StoragePrecheck, StorageError> {
        if self.sync.root_storage_locked {
            return Err(StorageError::PermissionDenied(
                self.sync.root_lock_reason.clone().unwrap_or_else(|| {
                    "Workspace is opened in read-only mode; close other PaperCraft instances first."
                        .to_string()
                }),
            ));
        }
        let desktop_root = self.sync.desktop_root.as_deref().ok_or_else(|| {
            StorageError::InvalidLocation(
                "Custom storage folders are not supported in this runtime.".to_string(),
            )
        })?;
        let (owner, server_url) = self.active_storage_owner().ok_or_else(|| {
            StorageError::InvalidLocation("No active account workspace is loaded.".to_string())
        })?;

        AccountDirectoryManager::validate_target_location(
            desktop_root,
            &self.sync.global,
            &owner,
            server_url.as_deref(),
            &target,
        )?;

        let dst_repo =
            self.build_repository_for_location(&owner, server_url.as_deref(), &target)?;
        dst_repo.verify_writable()?;
        let destination_status = AccountDirectoryManager::inspect_destination(dst_repo.as_ref())?;
        let estimated_transfer_bytes = self.estimate_active_workspace_disk_bytes();
        let available_space_bytes = dst_repo.available_space_bytes();
        if let Some(avail) = available_space_bytes {
            let required = estimated_transfer_bytes.saturating_add(1024 * 1024);
            if avail < required {
                return Err(StorageError::InsufficientSpace {
                    required_bytes: required,
                    available_bytes: avail,
                });
            }
        }

        Ok(StoragePrecheck {
            target_display: dst_repo.display_location(),
            target_location: target,
            destination_status,
            estimated_transfer_bytes,
            available_space_bytes,
        })
    }

    fn estimate_active_workspace_disk_bytes(&self) -> u64 {
        let Some(ref repo) = self.library.repo else {
            return 0;
        };
        let mut total = 0u64;
        for area in [RepositoryArea::Root, RepositoryArea::Trash] {
            if let Ok(entries) = repo.list_entries(area) {
                for entry in entries {
                    if !entry.is_dir && !entry.is_symlink {
                        total = total.saturating_add(entry.stamp.len);
                    }
                }
            }
        }
        total
    }

    /// Flushes all pending edits synchronously, freezes active writes, and produces a
    /// [`PreparedStorageMigration`] ready to run on a background worker thread.
    pub fn begin_storage_migration(
        &mut self,
        target: StorageLocation,
        policy: DestinationConflictPolicy,
    ) -> Result<PreparedStorageMigration, StorageError> {
        let precheck = self.precheck_storage_location_change(target.clone())?;
        if policy == DestinationConflictPolicy::FailIfPopulated
            && matches!(precheck.destination_status, DestinationStatus::Populated(_))
        {
            return Err(StorageError::Collision(
                "Destination folder already contains PaperCraft data.".to_string(),
            ));
        }

        let desktop_root = self.sync.desktop_root.clone().ok_or_else(|| {
            StorageError::InvalidLocation(
                "Local filesystem persistence is not enabled.".to_string(),
            )
        })?;
        let (owner, server_url) = self.active_storage_owner().ok_or_else(|| {
            StorageError::InvalidLocation("No active account workspace is loaded.".to_string())
        })?;

        self.cancel_live_stroke();
        self.cancel_live_eraser();

        // Flush pending in-memory edits to the current location while writes are still open
        // (skipped only when recovering from an already-locked unreachable custom folder via LinkExisting/RestoreDefault).
        if !self.is_local_storage_locked() {
            self.library.promote_view_dirty_to_dirty();
            self.sync_flush_dirty_flags_to_manifest();
            self.sync_reconcile_folders();
            self.save_library().map_err(StorageError::Io)?;
            if !self.library.storage_status.prefs_locked {
                self.save_prefs().map_err(StorageError::Io)?;
            }
            self.persist_manifest_checked().map_err(StorageError::Io)?;
        }

        let current_loc = AccountDirectoryManager::configured_location(
            &self.sync.global,
            &owner,
            server_url.as_deref(),
        );
        let src_repo = match self.library.repo.clone() {
            Some(repo) => repo,
            None => {
                self.build_repository_for_location(&owner, server_url.as_deref(), &current_loc)?
            }
        };
        let dst_repo =
            self.build_repository_for_location(&owner, server_url.as_deref(), &target)?;
        let src_cleanup_default_dir = if current_loc.is_default() {
            src_repo.fs_path().map(Path::to_path_buf)
        } else {
            None
        };

        let mut next_global = self.sync.global.clone();
        next_global.set_storage_binding(owner.clone(), server_url.clone(), target.clone());

        self.library.write_frozen = true;

        Ok(PreparedStorageMigration {
            owner,
            server_url,
            target_location: target,
            policy,
            src_repo,
            dst_repo,
            desktop_root,
            next_global,
            src_cleanup_default_dir,
        })
    }

    /// Re-enables writes after a failed/rolled-back migration without altering the active path.
    pub fn abort_storage_migration(&mut self) {
        self.library.write_frozen = false;
    }

    /// Rebinds the active in-memory [`Session`] onto the committed destination repository while
    /// preserving `SyncManifest` (`last_server_cursor`, base hashes, pending states) and preventing
    /// any false tombstones or unnecessary re-uploads.
    pub fn finish_storage_migration(&mut self, completed: CompletedStorageMigration) {
        self.sync.global = completed.committed_global;
        self.library.write_frozen = false;

        match completed.policy {
            DestinationConflictPolicy::FailIfPopulated => {
                // Clean move into an empty destination: keep exact in-memory notebooks, active page,
                // undo history, and SyncManifest; just rebind the repository & slot file paths.
                self.rebind_active_repository_in_place(
                    completed.dst_repo,
                    &completed.outcome.filename_remaps,
                );
            }
            DestinationConflictPolicy::Merge | DestinationConflictPolicy::LinkExisting => {
                // Destination contained existing notebooks: reopen from destination repository and
                // reconcile SyncManifest safely without ever creating tombstones for absent files.
                self.reload_active_workspace_from_migrated_repo(
                    completed.dst_repo,
                    completed.owner,
                    completed.server_url,
                    completed.policy,
                );
            }
        }
        self.bump_revision();
    }

    pub(crate) fn rebind_active_repository_in_place(
        &mut self,
        new_repo: Arc<dyn LocalNotebookRepository>,
        filename_remaps: &HashMap<String, String>,
    ) {
        let new_fs_dir = new_repo.fs_path().map(Path::to_path_buf);
        let mut updated_slots = Vec::with_capacity(self.library.slot_files.len());
        for slot in &self.library.slot_files {
            let mapped = slot.as_ref().and_then(|old_path| {
                let raw_name = old_path.file_name()?.to_str()?;
                let final_name = filename_remaps
                    .get(raw_name)
                    .map_or(raw_name, String::as_str);
                Some(match new_fs_dir.as_deref() {
                    Some(dir) => dir.join(final_name),
                    None => PathBuf::from(final_name),
                })
            });
            updated_slots.push(mapped);
        }
        for trash in &mut self.trashed_notebooks {
            if let Some(ref old_path) = trash.path
                && let Some(raw_name) = old_path.file_name().and_then(|n| n.to_str())
            {
                trash.path = Some(match new_fs_dir.as_deref() {
                    Some(dir) => dir.join(papercraft_sync::TRASH_AREA_DIR).join(raw_name),
                    None => PathBuf::from(raw_name),
                });
            }
        }
        for nb in &mut self.sync.manifest.notebooks {
            if let Some(ref cur_file) = nb.local_file
                && let Some(remapped) = filename_remaps.get(cur_file)
            {
                nb.local_file = Some(remapped.clone());
            }
        }
        self.library.dir = new_fs_dir;
        self.library.repo = Some(new_repo);
        self.library.slot_files = updated_slots;
        self.library.storage_status.storage_locked = self.sync.root_storage_locked;
        self.library.storage_status.lock_reason = self.sync.root_lock_reason.clone();
        self.library.clear_known_stamps_and_refresh();
        self.sync_persist_manifest();
    }

    fn reload_active_workspace_from_migrated_repo(
        &mut self,
        new_repo: Arc<dyn LocalNotebookRepository>,
        owner: OwnerId,
        server_url: Option<String>,
        policy: DestinationConflictPolicy,
    ) {
        let prev_manifest = self.sync.manifest.clone();
        let keep_sync = self.sync.clone();

        let (mut next, is_placeholder, mut manifest_outcome) = Self::open_desktop_workspace_repo(
            new_repo,
            keep_sync.root_storage_locked,
            keep_sync.root_lock_reason.clone(),
        );

        // Preserve sync integrity on LinkExisting for cloud accounts when linking a foreign or
        // manifest-less folder: reset cursor to 0 with zero tombstones so the next sync pulls
        // server-only notebooks safely without deleting anything on the server.
        if policy == DestinationConflictPolicy::LinkExisting && owner.is_cloud() {
            let norm_server = server_url
                .as_deref()
                .map(|u| normalize_server_url(u).unwrap_or_else(|_| u.trim().to_string()));
            let manifest_belongs_to_same_cloud = match &manifest_outcome {
                papercraft_sync::StoreLoadOutcome::Loaded(m) => {
                    m.owner_id.as_ref() == Some(&owner)
                        && match (m.server_url.as_deref(), norm_server.as_deref()) {
                            (Some(a), Some(b)) => papercraft_sync::server_urls_equivalent(a, b),
                            (None, _) => true,
                            _ => false,
                        }
                }
                _ => false,
            };
            if !manifest_belongs_to_same_cloud {
                let mut clean = papercraft_sync::SyncManifest {
                    owner_id: Some(owner.clone()),
                    server_url: norm_server,
                    last_server_cursor: 0,
                    ..Default::default()
                };
                clean.tombstones.clear();
                manifest_outcome = papercraft_sync::StoreLoadOutcome::Loaded(clean);
            }
        } else if policy == DestinationConflictPolicy::Merge && owner.is_cloud() {
            // Ensure existing cloud SyncManifest baselines (`last_server_cursor`, `server_version`,
            // `pending_push_*`) are preserved if destination had no manifest.
            if matches!(manifest_outcome, papercraft_sync::StoreLoadOutcome::Missing) {
                manifest_outcome = papercraft_sync::StoreLoadOutcome::Loaded(prev_manifest);
            }
        }

        next.sync = keep_sync;
        next.sync.track_manifest = true;
        next.sync_init_from_loaded_manifest(is_placeholder, owner, manifest_outcome);
        *self = next;
    }

    /// Executes a full synchronous storage migration (used by headless `storage.*` commands and tests).
    pub fn migrate_storage_location_sync(
        &mut self,
        target: StorageLocation,
        policy: DestinationConflictPolicy,
    ) -> Result<MigrationOutcome, StorageError> {
        let prepared = self.begin_storage_migration(target, policy)?;
        let mut noop = |_p: MigrationProgress| {};
        match prepared.execute(&mut noop) {
            Ok(completed) => {
                let outcome = completed.outcome.clone();
                self.finish_storage_migration(completed);
                Ok(outcome)
            }
            Err(err) => {
                self.abort_storage_migration();
                Err(err)
            }
        }
    }

    /// Captures a complete `.pcraftpkg` backup payload from the active session for off-thread encoding.
    /// When the active account is an unlocked encrypted synced account, notebooks are already
    /// decrypted in memory via `EncryptedNotebookRepository`, producing a standard unencrypted
    /// `.pcraftpkg` archive with no password prompt.
    pub fn prepare_package_export_payload(&mut self) -> PreparedPackageExport {
        self.sync_active_notebook_slot();
        let mut notebooks = Vec::new();
        for (idx, doc_arc) in self.notebooks.iter().enumerate() {
            if self
                .sync
                .slot_placeholder_blank
                .get(idx)
                .copied()
                .unwrap_or(false)
            {
                continue;
            }
            let mut d = (**doc_arc).clone();
            d.sync_active_to_pages();
            notebooks.push(d);
        }
        let trashed_notebooks: Vec<PackagedTrashEntry> = self
            .trashed_notebooks
            .iter()
            .map(|entry| {
                let mut document = (*entry.doc).clone();
                document.sync_active_to_pages();
                PackagedTrashEntry {
                    deleted_at_ms: entry.deleted_at_ms,
                    document,
                }
            })
            .collect();
        let source_name = if let Some(acct) = self.active_account_session() {
            acct.user.primary_label()
        } else if let Some(prof) = self.active_local_profile() {
            prof.nickname.clone()
        } else {
            "PaperCraft".to_string()
        };
        let active_notebook_count = notebooks.len();
        let trashed_notebook_count = trashed_notebooks.len();
        PreparedPackageExport {
            package: WorkspacePackage {
                exported_at_ms: papercraft_sync_protocol::now_unix_ms(),
                source_name,
                prefs: self.prefs.sanitized(),
                notebooks,
                trashed_notebooks,
            },
            active_notebook_count,
            trashed_notebook_count,
        }
    }

    /// Counts non-empty notebook files inside `repo` without decoding payloads.
    pub(crate) fn count_notebook_files_in_repo(repo: &dyn LocalNotebookRepository) -> usize {
        let Ok(entries) = repo.list_entries(RepositoryArea::Root) else {
            return 0;
        };
        entries
            .into_iter()
            .filter(|e| {
                !e.is_dir && !e.is_symlink && is_any_notebook_filename(&e.name) && e.stamp.len > 0
            })
            .take(crate::MAX_NOTEBOOKS)
            .count()
    }
}

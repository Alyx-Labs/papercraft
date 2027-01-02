//! Session-level End-to-End Encryption (E2EE) state, OS keystore hooks, account unlock,
//! and atomic in-place repository encryption orchestration for `CloudUser` workspaces.

use std::path::PathBuf;
use std::sync::Arc;

use papercraft_sync::{
    AccountDek, AccountDirectoryManager, AccountKeyContext, EncryptedNotebookRepository,
    LocalNotebookRepository, OwnerId, RepositoryArea, STUDIO_PREFS_ENC_FILENAME, SecureKeyStore,
    StorageError, StorageLocation, StoreLoadOutcome, SyncManifest, account_keystore_id,
    encrypt_repository_in_place, ensure_encrypted_readme, is_any_notebook_filename,
    is_pce1_envelope, load_manifest_checked_from_repo,
};
use papercraft_sync_protocol::{AccountEncryptionMode, E2eeAccountState, E2eeKeyBundle};

use crate::Session;

/// Current E2EE lock/upgrade state for the active workspace.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccountE2eeStatus {
    /// Local-only profile (`LocalProfile`); remains unencrypted `.pcraft` v2 for manual transfer.
    NotApplicableLocal,
    /// Synced `CloudUser` with its DEK unlocked in memory and encrypting all writes.
    Unlocked,
    /// Synced `CloudUser` whose encrypted files/server data require password or Recovery Key unlock.
    Locked,
    /// Existing unencrypted synced `CloudUser` pending one-time E2EE activation.
    UpgradeRequired,
}

/// Self-contained background job encrypting an existing local repository in place with rollback.
pub struct PreparedE2eeUpgrade {
    pub owner: OwnerId,
    pub server_url: String,
    pub key_ctx: AccountKeyContext,
    raw_repo: Arc<dyn LocalNotebookRepository>,
}

impl std::fmt::Debug for PreparedE2eeUpgrade {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PreparedE2eeUpgrade")
            .field("owner", &self.owner)
            .field("account_tag", &self.key_ctx.account_tag_hex())
            .field("key_epoch", &self.key_ctx.key_epoch)
            .finish()
    }
}

/// Completed result returned by [`PreparedE2eeUpgrade::execute`].
pub struct CompletedE2eeUpgrade {
    pub owner: OwnerId,
    pub server_url: String,
    pub key_ctx: AccountKeyContext,
    pub encrypted_repo: Arc<dyn LocalNotebookRepository>,
    pub encrypted_files: usize,
    pub total_bytes: u64,
}

impl PreparedE2eeUpgrade {
    /// Runs atomic in-place encryption with per-file `.e2ee_bak` rollback protection.
    pub fn execute<FProgress>(
        self,
        on_progress: &mut FProgress,
    ) -> Result<CompletedE2eeUpgrade, StorageError>
    where
        FProgress: FnMut(usize, usize, &str),
    {
        let out = encrypt_repository_in_place(self.raw_repo.as_ref(), &self.key_ctx, on_progress)?;
        let encrypted_repo: Arc<dyn LocalNotebookRepository> = Arc::new(
            EncryptedNotebookRepository::new(self.raw_repo, self.key_ctx.clone()),
        );
        Ok(CompletedE2eeUpgrade {
            owner: self.owner,
            server_url: self.server_url,
            key_ctx: self.key_ctx,
            encrypted_repo,
            encrypted_files: out.encrypted_files,
            total_bytes: out.total_bytes,
        })
    }
}

/// Inspects whether `raw_repo` already contains any `PCE1` encrypted manifest, prefs, or notebook file
/// (in either canonical `.enc` names or legacy pre-`.enc` names).
pub(crate) fn repo_has_encrypted_data(raw_repo: &dyn LocalNotebookRepository) -> bool {
    if matches!(
        load_manifest_checked_from_repo(raw_repo),
        StoreLoadOutcome::Encrypted { .. }
    ) {
        return true;
    }
    if let Ok(bytes) = raw_repo.read_bytes(RepositoryArea::Root, STUDIO_PREFS_ENC_FILENAME)
        && is_pce1_envelope(&bytes)
    {
        return true;
    }
    for area in [RepositoryArea::Root, RepositoryArea::Trash] {
        let Ok(entries) = raw_repo.list_entries(area) else {
            continue;
        };
        for entry in entries.into_iter().take(64) {
            if entry.is_dir || entry.is_symlink || !is_any_notebook_filename(&entry.name) {
                continue;
            }
            if let Ok(bytes) = raw_repo.read_bytes(area, &entry.name)
                && is_pce1_envelope(&bytes)
            {
                return true;
            }
        }
    }
    false
}

/// Returns the canonical OS keystore key for `(server_id_or_url, user_id)`.
#[must_use]
pub(crate) fn keystore_id_for_session(
    server_id: Option<&str>,
    server_url: &str,
    user_id: &str,
) -> String {
    let scope = server_id
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(server_url);
    account_keystore_id(scope, user_id)
}

impl Session {
    /// Installs the host platform [`SecureKeyStore`] backend (Windows Credential Manager,
    /// macOS Keychain, Linux Secret Service, Android Keystore, iOS Keychain, or Web Crypto).
    pub fn configure_key_store(&mut self, store: Arc<dyn SecureKeyStore>) {
        self.sync.key_store = Some(store);
    }

    /// Returns a human-readable label for the configured OS key store backend.
    #[must_use]
    pub fn key_store_backend_name(&self) -> &'static str {
        self.sync
            .key_store
            .as_deref()
            .map_or("Session memory only", SecureKeyStore::backend_name)
    }

    /// Returns `true` when the configured key store persists unlocked DEKs across restarts.
    #[must_use]
    pub fn is_key_store_persistent(&self) -> bool {
        self.sync
            .key_store
            .as_deref()
            .is_some_and(SecureKeyStore::is_persistent)
    }

    /// Returns the effective encryption mode for the active synced account (or `Unencrypted` for local).
    #[must_use]
    pub fn active_encryption_mode(&self) -> AccountEncryptionMode {
        self.sync
            .active_server_session
            .as_ref()
            .map_or(AccountEncryptionMode::Unencrypted, |acct| {
                acct.user.effective_encryption_mode()
            })
    }

    /// Returns the active workspace's E2EE state for UI badges, lock gates, and sync guards.
    #[must_use]
    pub fn e2ee_status(&self) -> AccountE2eeStatus {
        let Some(ref acct) = self.sync.active_server_session else {
            return AccountE2eeStatus::NotApplicableLocal;
        };
        if self.sync.cloud_e2ee_locked {
            return AccountE2eeStatus::Locked;
        }
        if let Some(ref ctx) = self.sync.active_key_ctx
            && ctx.account_id == acct.user.user_id
        {
            return AccountE2eeStatus::Unlocked;
        }
        match acct.user.e2ee_state {
            E2eeAccountState::Active => AccountE2eeStatus::Locked,
            E2eeAccountState::Upgrading => {
                if acct.user.effective_encryption_mode().is_server_managed() {
                    AccountE2eeStatus::UpgradeRequired
                } else {
                    AccountE2eeStatus::Locked
                }
            }
            E2eeAccountState::LegacyPlaintext => AccountE2eeStatus::UpgradeRequired,
        }
    }

    /// Returns `true` when the active synced account is waiting for password or Recovery Key unlock.
    #[must_use]
    pub fn is_cloud_e2ee_locked(&self) -> bool {
        self.e2ee_status() == AccountE2eeStatus::Locked
    }

    /// Returns the active unlocked [`AccountKeyContext`] when a `CloudUser` is unlocked.
    #[must_use]
    pub fn active_account_key_context(&self) -> Option<AccountKeyContext> {
        self.sync.active_key_ctx.clone()
    }

    /// Caches the server's encrypted [`E2eeKeyBundle`] in memory (never written to user folders).
    pub fn set_active_e2ee_key_bundle(&mut self, bundle: Option<E2eeKeyBundle>) {
        self.sync.cloud_e2ee_key_bundle = bundle;
    }

    /// Returns the active account's cached encrypted [`E2eeKeyBundle`], if loaded.
    #[must_use]
    pub fn active_e2ee_key_bundle(&self) -> Option<&E2eeKeyBundle> {
        self.sync.cloud_e2ee_key_bundle.as_ref()
    }

    /// Loads an unlocked DEK from the configured OS key store if present and valid.
    pub fn try_load_dek_for_account(
        &self,
        server_id: Option<&str>,
        server_url: &str,
        user_id: &str,
    ) -> Option<AccountDek> {
        let store = self.sync.key_store.as_ref()?;
        let id = keystore_id_for_session(server_id, server_url, user_id);
        match store.load_dek(&id) {
            Ok(dek) => dek,
            Err(err) => {
                log::warn!("OS keystore read unavailable for account: {err}");
                None
            }
        }
    }

    /// Persists an unlocked DEK in the configured OS key store (falling back cleanly if unavailable).
    pub fn store_dek_for_account(
        &self,
        server_id: Option<&str>,
        server_url: &str,
        user_id: &str,
        dek: &AccountDek,
    ) {
        let Some(ref store) = self.sync.key_store else {
            return;
        };
        let id = keystore_id_for_session(server_id, server_url, user_id);
        if let Err(err) = store.store_dek(&id, dek) {
            log::warn!("Could not persist account key in OS keystore: {err}");
        }
    }

    /// Removes the stored DEK for `(server_id/server_url, user_id)` from the OS key store.
    pub fn delete_dek_for_account(&self, server_id: Option<&str>, server_url: &str, user_id: &str) {
        let Some(ref store) = self.sync.key_store else {
            return;
        };
        let id = keystore_id_for_session(server_id, server_url, user_id);
        if let Err(err) = store.delete_dek(&id) {
            log::warn!("Could not delete account key from OS keystore: {err}");
        }
    }

    /// Attempts to auto-unlock the active locked `CloudUser` using the OS key store (for example
    /// right after the host injects its platform keystore after `open_desktop_library`).
    pub fn try_auto_unlock_active_cloud_account(&mut self) -> bool {
        let Some(acct) = self.sync.active_server_session.clone() else {
            return false;
        };
        if !self.is_cloud_e2ee_locked() {
            return false;
        }
        let Some(dek) = self.try_load_dek_for_account(
            acct.server_id.as_deref(),
            &acct.server_url,
            &acct.user.user_id,
        ) else {
            return false;
        };
        let epoch = self
            .sync
            .cloud_e2ee_key_bundle
            .as_ref()
            .map_or(1, |b| b.key_epoch);
        let ctx = AccountKeyContext::new(acct.user.user_id, epoch, Arc::new(dek));
        self.unlock_active_cloud_account(ctx, false).is_ok()
    }

    /// Unlocks the active `CloudUser` workspace using `ctx`, mounts [`EncryptedNotebookRepository`],
    /// and loads decrypted notebooks, preferences, and `SyncManifest` into memory.
    pub fn unlock_active_cloud_account(
        &mut self,
        ctx: AccountKeyContext,
        persist_to_keystore: bool,
    ) -> Result<(), String> {
        let Some(acct) = self.sync.active_server_session.clone() else {
            return Err("No active synced account to unlock.".to_string());
        };
        if ctx.account_id != acct.user.user_id {
            return Err("Encryption key does not match the active account.".to_string());
        }
        if persist_to_keystore {
            self.store_dek_for_account(
                acct.server_id.as_deref(),
                &acct.server_url,
                &acct.user.user_id,
                ctx.dek(),
            );
        }
        self.sync.active_key_ctx = Some(ctx.clone());
        self.sync.cloud_e2ee_locked = false;

        if self.sync.web_cache_enabled {
            self.library.write_frozen = false;
            self.bump_revision();
            return Ok(());
        }

        let Some(desktop_root) = self.sync.desktop_root.clone() else {
            self.library.write_frozen = false;
            self.bump_revision();
            return Ok(());
        };

        let owner = OwnerId::CloudUser(acct.user.user_id.clone());
        let raw_repo = Self::resolve_owner_repository_with_adapters(
            &desktop_root,
            &self.sync.global,
            &owner,
            Some(&acct.server_url),
            &self.sync.disk_space_probe,
            &self.sync.repository_factory,
        )
        .map_err(|err| format!("Could not open encrypted folder: {err}"))?;

        let repo: Arc<dyn LocalNotebookRepository> = if repo_has_encrypted_data(raw_repo.as_ref())
            || acct.user.e2ee_state == E2eeAccountState::Active
        {
            if !self.sync.root_storage_locked
                && let Err(err) = papercraft_sync::encrypt_unencrypted_legacy_files_in_place(
                    raw_repo.as_ref(),
                    &ctx,
                )
            {
                log::warn!("Could not encrypt leftover unencrypted account files on unlock: {err}");
            }
            Arc::new(EncryptedNotebookRepository::new(raw_repo, ctx))
        } else {
            raw_repo
        };

        let (mut reopened, is_placeholder, manifest_outcome) = Self::open_desktop_workspace_repo(
            repo,
            self.sync.root_storage_locked,
            self.sync.root_lock_reason.clone(),
        );
        self.move_runtime_state_into(&mut reopened);
        *self = reopened;
        self.sync_init_from_loaded_manifest(is_placeholder, owner, manifest_outcome);
        self.library.write_frozen = false;
        self.resolve_local_session_startup_restore();
        self.bump_revision();
        Ok(())
    }

    /// Clears the in-memory DEK (and optionally deletes it from the OS key store) without deleting
    /// any files inside the user's storage folder.
    pub fn clear_active_account_key_context(&mut self, delete_from_keystore: bool) {
        if delete_from_keystore && let Some(ref acct) = self.sync.active_server_session {
            self.delete_dek_for_account(
                acct.server_id.as_deref(),
                &acct.server_url,
                &acct.user.user_id,
            );
        }
        self.sync.active_key_ctx = None;
        self.sync.cloud_e2ee_key_bundle = None;
        if self.sync.active_server_session.is_some() {
            self.sync.cloud_e2ee_locked = true;
            self.library.write_frozen = true;
        }
    }

    /// Flushes active edits, freezes writes, and returns a [`PreparedE2eeUpgrade`] to encrypt
    /// every local file in place on a background worker thread (with rollback on error).
    pub fn prepare_e2ee_upgrade_job(
        &mut self,
        ctx: AccountKeyContext,
    ) -> Result<PreparedE2eeUpgrade, StorageError> {
        let Some(acct) = self.sync.active_server_session.clone() else {
            return Err(StorageError::InvalidLocation(
                "Sign in to a synced account before enabling E2EE.".to_string(),
            ));
        };
        if ctx.account_id != acct.user.user_id {
            return Err(StorageError::WrongAccount(
                "Encryption key does not match the active account.".to_string(),
            ));
        }
        if self.is_local_storage_locked() {
            return Err(StorageError::PermissionDenied(
                "Storage is in read-only recovery mode.".to_string(),
            ));
        }

        self.cancel_live_stroke();
        self.cancel_live_eraser();
        self.library.promote_view_dirty_to_dirty();
        self.sync_flush_dirty_flags_to_manifest();
        self.sync_reconcile_folders();
        if !self.sync.cloud_e2ee_locked {
            self.save_library().map_err(StorageError::Io)?;
            if !self.library.storage_status.prefs_locked {
                self.save_prefs().map_err(StorageError::Io)?;
            }
            self.persist_manifest_checked().map_err(StorageError::Io)?;
        }

        let owner = OwnerId::CloudUser(acct.user.user_id.clone());
        let server_url = acct.server_url;
        let current_loc = AccountDirectoryManager::configured_location(
            &self.sync.global,
            &owner,
            Some(&server_url),
        );
        let raw_repo =
            self.build_raw_repository_for_location(&owner, Some(&server_url), &current_loc)?;
        self.library.write_frozen = true;

        Ok(PreparedE2eeUpgrade {
            owner,
            server_url,
            key_ctx: ctx,
            raw_repo,
        })
    }

    /// Re-enables writes after a failed or cancelled E2EE upgrade job (after rollback).
    pub fn abort_e2ee_upgrade(&mut self) {
        self.library.write_frozen = false;
    }

    /// Mounts the newly encrypted repository, stores the DEK in the OS key store, and marks
    /// all local notebooks/folders/prefs ready to upload as `PCE1` blobs.
    pub fn finish_e2ee_upgrade(
        &mut self,
        completed: CompletedE2eeUpgrade,
        persist_to_keystore: bool,
    ) {
        let mode = self.active_encryption_mode();
        let target_mode = if mode.is_encrypted() {
            mode
        } else {
            AccountEncryptionMode::EndToEnd
        };
        self.finish_encryption_upgrade_with_mode(completed, target_mode, persist_to_keystore);
    }

    /// Mounts the newly encrypted repository under an explicit [`AccountEncryptionMode`].
    pub fn finish_encryption_upgrade_with_mode(
        &mut self,
        completed: CompletedE2eeUpgrade,
        mode: AccountEncryptionMode,
        persist_to_keystore: bool,
    ) {
        if persist_to_keystore && let Some(ref acct) = self.sync.active_server_session {
            self.store_dek_for_account(
                acct.server_id.as_deref(),
                &acct.server_url,
                &acct.user.user_id,
                completed.key_ctx.dek(),
            );
        }
        self.sync.active_key_ctx = Some(completed.key_ctx);
        self.sync.cloud_e2ee_locked = false;
        if let Some(ref mut acct) = self.sync.active_server_session {
            acct.user.encryption_mode = mode;
            acct.user.e2ee_state = E2eeAccountState::Upgrading;
            self.sync.global.upsert_cached_server_session(acct.clone());
            self.sync.global.remember_server_account(acct);
            self.sync_persist_global_state();
        }
        let _ = ensure_encrypted_readme(completed.encrypted_repo.as_ref());
        self.library.repo = Some(completed.encrypted_repo);
        self.library.write_frozen = false;
        self.sync_reconcile_slots();
        self.sync_reconcile_folders();
        let count = self.notebooks.len();
        self.ensure_sync_vec_lens(count);
        for idx in 0..count {
            if self.sync.slot_placeholder_blank[idx] {
                continue;
            }
            let id = self.sync.slot_ids[idx].clone();
            if !id.is_empty() {
                self.sync.manifest.mark_notebook_dirty(&id, "");
            }
        }
        for meta in &mut self.sync.manifest.notebooks {
            if meta.deleted_at_ms.is_none() {
                meta.cloud_dirty = true;
                meta.status = papercraft_sync::EntitySyncStatus::PendingPush;
            }
        }
        for folder in &mut self.sync.manifest.folders {
            if folder.deleted_at_ms.is_none() {
                folder.cloud_dirty = true;
                folder.status = papercraft_sync::EntitySyncStatus::PendingPush;
            }
        }
        self.sync.manifest.prefs_dirty = true;
        self.sync.prefs_dirty_pending = false;
        let _ = self.persist_manifest_checked();
        self.bump_revision();
    }

    /// Finalizes local encryption right after converting a local profile into an encrypted
    /// synced account: persists the DEK in the OS key store, mounts the encrypted repository,
    /// marks the account `Active`, and avoids forcing redundant re-uploads of already-synced items.
    pub fn finish_post_conversion_encryption(
        &mut self,
        completed: CompletedE2eeUpgrade,
        persist_to_keystore: bool,
    ) {
        let mode = self.active_encryption_mode();
        let target_mode = if mode.is_encrypted() {
            mode
        } else {
            AccountEncryptionMode::EndToEnd
        };
        if persist_to_keystore && let Some(ref acct) = self.sync.active_server_session {
            self.store_dek_for_account(
                acct.server_id.as_deref(),
                &acct.server_url,
                &acct.user.user_id,
                completed.key_ctx.dek(),
            );
        }
        self.sync.active_key_ctx = Some(completed.key_ctx);
        self.sync.cloud_e2ee_locked = false;
        if let Some(ref mut acct) = self.sync.active_server_session {
            acct.user.encryption_mode = target_mode;
            acct.user.e2ee_state = E2eeAccountState::Active;
            self.sync.global.upsert_cached_server_session(acct.clone());
            self.sync.global.remember_server_account(acct);
            self.sync_persist_global_state();
        }
        let _ = ensure_encrypted_readme(completed.encrypted_repo.as_ref());
        self.library.repo = Some(completed.encrypted_repo);
        self.library.write_frozen = false;
        self.sync_reconcile_slots();
        self.sync_reconcile_folders();
        let _ = self.persist_manifest_checked();
        self.bump_revision();
    }

    /// Marks the active cloud session's `e2ee_state` as `Active` after server finalization succeeds.
    pub fn mark_active_cloud_e2ee_active(&mut self) {
        if let Some(ref mut acct) = self.sync.active_server_session {
            acct.user.e2ee_state = E2eeAccountState::Active;
            if !acct.user.encryption_mode.is_encrypted() {
                acct.user.encryption_mode = AccountEncryptionMode::EndToEnd;
            }
            self.sync.global.upsert_cached_server_session(acct.clone());
            self.sync.global.remember_server_account(acct);
            self.sync_persist_global_state();
        }
        self.bump_revision();
    }

    /// Updates the active cloud session's encryption mode and lifecycle state (for example after
    /// upgrading an active `ServerManaged` account to `EndToEnd` without re-encrypting notebooks).
    pub fn set_active_cloud_encryption_mode(
        &mut self,
        mode: AccountEncryptionMode,
        state: E2eeAccountState,
    ) {
        if let Some(ref mut acct) = self.sync.active_server_session {
            acct.user.encryption_mode = mode;
            acct.user.e2ee_state = state;
            self.sync.global.upsert_cached_server_session(acct.clone());
            self.sync.global.remember_server_account(acct);
            self.sync_persist_global_state();
        }
        self.bump_revision();
    }

    /// Helper wrapping `raw_repo` in [`EncryptedNotebookRepository`] when `owner` matches the
    /// currently unlocked `CloudUser` encryption context.
    pub(crate) fn wrap_repo_if_unlocked(
        &self,
        raw_repo: Arc<dyn LocalNotebookRepository>,
        owner: &OwnerId,
    ) -> Arc<dyn LocalNotebookRepository> {
        if let OwnerId::CloudUser(uid) = owner
            && let Some(ref ctx) = self.sync.active_key_ctx
            && &ctx.account_id == uid
        {
            return Arc::new(EncryptedNotebookRepository::new(raw_repo, ctx.clone()));
        }
        raw_repo
    }

    /// Moves session-level sync adapters, desktop lock, and keystore handles onto `target`.
    fn move_runtime_state_into(&mut self, target: &mut Self) {
        target.sync.desktop_root = self.sync.desktop_root.take();
        target.sync.desktop_lock = self.sync.desktop_lock.take();
        target.sync.root_storage_locked = self.sync.root_storage_locked;
        target.sync.root_lock_reason = self.sync.root_lock_reason.take();
        target.sync.local_session_store = std::mem::take(&mut self.sync.local_session_store);
        target.sync.local_session_file_locked = self.sync.local_session_file_locked;
        target.sync.local_session_dirty = self.sync.local_session_dirty;
        target.sync.disk_space_probe = self.sync.disk_space_probe.take();
        target.sync.repository_factory = self.sync.repository_factory.take();
        target.sync.key_store = self.sync.key_store.take();
        target.sync.active_key_ctx = self.sync.active_key_ctx.take();
        target.sync.cloud_e2ee_locked = self.sync.cloud_e2ee_locked;
        target.sync.cloud_e2ee_key_bundle = self.sync.cloud_e2ee_key_bundle.take();
        target.sync.track_manifest = self.sync.track_manifest;
        target.sync.global = std::mem::replace(
            &mut self.sync.global,
            papercraft_sync::GlobalSyncState::with_defaults(papercraft_sync::default_device_name()),
        );
        target.sync.active_server_session = self.sync.active_server_session.take();
        target.sync.connection = self.sync.connection;
        target.sync.manifest = SyncManifest::default();
    }

    /// Computes the target filesystem directory for an active account (or `None` on SAF/Web).
    #[must_use]
    pub fn active_storage_fs_path(&self) -> Option<PathBuf> {
        self.library.dir.clone()
    }
}

/// Checks if a [`StorageLocation`] belongs to an encrypted cloud account when loading from disk.
#[must_use]
pub fn location_is_custom(loc: &StorageLocation) -> bool {
    loc.is_custom()
}

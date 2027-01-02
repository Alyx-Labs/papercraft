//! L4 HTTP sync client, real-time server driver, and local profile metadata store for PaperCraft.

#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

pub mod client;
pub mod crypto;
pub mod directory_manager;
pub mod e2ee_sync;
pub mod encrypted_repository;
pub mod engine;
pub mod keystore;
pub mod local_session;
pub mod local_window;
pub mod merge;
pub mod migration;
pub mod repository;
pub mod store;
pub mod types;

pub use client::{AuthSessionOutcome, SyncHttpClient};
pub use crypto::{
    AccountDek, AccountKeyContext, ArtifactKind, CryptoError, E2EE_KEY_LEN, E2EE_SALT_LEN,
    PCE1_ACCOUNT_TAG_LEN, PCE1_HEADER_LEN, PCE1_MAGIC, Pce1Header, RecoveryKey,
    compute_account_tag, create_key_bundle, decode_dek_b64, encode_dek_b64, fill_random_bytes,
    inspect_pce1_header, is_pce1_envelope, keyed_blob_id, open_server_managed_dek,
    rewrap_bundle_with_new_password, rotate_recovery_key_in_bundle, seal_server_managed_dek,
    unwrap_dek_with_password, unwrap_dek_with_recovery_key,
};
pub use directory_manager::{
    AccountDirectoryManager, DestinationStatus, PopulatedFolderSummary,
    can_safely_delete_managed_dir, normalize_path_for_comparison, paths_overlap, uris_overlap,
};
pub use e2ee_sync::{
    EncryptedPushMeta, decrypt_pull_response, decrypt_push_response, encrypt_push_request,
};
pub use encrypted_repository::{
    E2EE_MIGRATION_BACKUP_SUFFIX, ENCRYPTED_README_CONTENT, EncryptedNotebookRepository,
    InPlaceEncryptOutcome, encrypt_repository_in_place, encrypt_unencrypted_legacy_files_in_place,
    ensure_encrypted_readme, physical_encrypted_name,
};
pub use engine::{
    SyncCycleDriver, outcome_from_full_pull, run_e2ee_sync_cycle_with_recovery_and_info,
    run_sync_cycle, run_sync_cycle_with_recovery, run_sync_cycle_with_recovery_and_info,
};
pub use keystore::{KeyStoreError, MemoryOnlyKeyStore, SecureKeyStore, account_keystore_id};
pub use local_session::{
    LOCAL_SESSION_STATE_FILE, LOCAL_SESSION_STATE_SCHEMA_VERSION, LocalSessionStateStore,
    MAX_LOCAL_SESSION_FILE_BYTES, MAX_LOCAL_SESSION_WORKSPACES, load_local_session_state_checked,
    local_session_state_path, save_local_session_state, workspace_session_key,
};
pub use local_window::{
    DEFAULT_WINDOW_INNER_HEIGHT, DEFAULT_WINDOW_INNER_WIDTH, DESKTOP_WINDOW_STATE_FILE,
    DESKTOP_WINDOW_STATE_SCHEMA_VERSION, DesktopDisplayRect, DesktopMonitorSnapshot,
    DesktopWindowGeometry, DesktopWindowMode, DesktopWindowState, MAX_DESKTOP_WINDOW_FILE_BYTES,
    MIN_WINDOW_INNER_HEIGHT, MIN_WINDOW_INNER_WIDTH, MonitorMatchReason, ResolvedWindowPlacement,
    WindowCoordinateSpace, desktop_window_state_path, is_desktop_window_os,
    is_desktop_window_persistence_supported, load_desktop_window_state_checked,
    resolve_window_placement, save_desktop_window_state,
};
pub use merge::{
    DocumentMergeBase, MergeDecision, MergeKind, PageElementFingerprints,
    compute_document_page_elements, compute_page_elements, merge_documents_three_way,
    strip_conflict_copy_suffix,
};
pub use migration::{
    DestinationConflictPolicy, MigrationOutcome, MigrationProgress, MigrationStage,
    execute_repository_migration,
};
pub use papercraft_sync_protocol::{
    MIN_COMPATIBLE_SERVER_VERSION, PROTOCOL_VERSION, ServerCompatibilityStatus,
};
pub use repository::{
    DiskSpaceProbeFn, ENCRYPTED_FILE_SUFFIX, ENCRYPTED_README_FILENAME, FileDiskStamp,
    FsNotebookRepository, LIBRARY_MARKER_FILENAME, LocalNotebookRepository, RepositoryArea,
    RepositoryFileEntry, ResolvedBookmarkAccess, STUDIO_PREFS_ENC_FILENAME, STUDIO_PREFS_FILENAME,
    SYNC_MANIFEST_ENC_FILENAME, SecurityScopedFolderAdapter, StorageError, TRASH_AREA_DIR,
    is_any_notebook_filename, is_atomic_temp_filename, is_encrypted_notebook_filename,
    is_manifest_filename, is_notebook_filename, is_prefs_filename, is_secret_or_lock_filename,
    is_temp_or_hidden_filename, is_workspace_owned_file, strip_encrypted_suffix,
    validate_repo_filename,
};
pub use store::{
    StoreLoadOutcome, WORKSPACE_LOCK_FILE, WorkspaceLockOutcome, account_library_dir,
    account_library_dir_for_server, can_safely_delete_account_dir, default_device_name,
    inspect_local_accounts_in_library, load_global_state, load_global_state_checked, load_manifest,
    load_manifest_checked, load_manifest_checked_from_repo, profile_library_dir, rename_with_retry,
    resolve_account_library_dir, sanitize_account_dir_segment, sanitize_cached_sessions,
    sanitize_client_id, sanitize_profile_nickname, sanitize_remembered_accounts, save_global_state,
    save_manifest, save_manifest_to_repo, try_acquire_workspace_lock,
    try_acquire_workspace_lock_with_wait, unlock_workspace_lock_file, write_bytes_atomic,
    write_bytes_atomic_private,
};
pub use types::{
    ACCOUNTS_DIR, AccountStorageBinding, ActiveAccountSession, ActiveWorkspaceTarget,
    EntitySyncStatus, FIRST_NOTEBOOK_DATA_NOTICE_REVISION, FolderSyncMeta, GLOBAL_SYNC_FILE,
    GlobalSyncState, INFINITE_THEME_NOTICE_REVISION, LocalNotebookSnapshot, LocalProfile,
    NotebookSyncMeta, NotebookTombstone, OwnerId, PROFILES_DIR, RememberedServerAccount,
    RemoteNotebookUpdate, SYNC_MANIFEST_FILE, StorageLocation, SyncBatch, SyncConnectionState,
    SyncCycleOutcome, SyncError, SyncManifest, SyncStatusSummary, SyncedAppearancePrefs,
    SyncedToolbarPrefs, WELCOME_BANNER_NOTICE_REVISION, effective_notice_revision,
    is_duplicate_remembered_account, merge_release_version, same_account_login_identity,
    sanitize_release_version, server_urls_equivalent, server_urls_same_loopback_port,
};

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use std::path::PathBuf;

    use papercraft_doc::{Document, NotebookCover};
    use papercraft_sync_protocol::canonical_document_hash;

    use crate::store::{
        account_library_dir, inspect_local_accounts_in_library, load_global_state, load_manifest,
        profile_library_dir, save_global_state, save_manifest,
    };
    use crate::types::{GlobalSyncState, LocalProfile, SyncManifest, merge_release_version};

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
        let p = std::env::temp_dir().join(format!("papercraft_sync_test_{label}_{nanos}"));
        let _ = std::fs::remove_dir_all(&p);
        TempDirGuard(p)
    }

    #[test]
    fn global_state_and_manifest_roundtrip_and_dirtiness_tracking() {
        let dir = temp_dir("manifest_roundtrip");

        let mut global = GlobalSyncState::with_defaults("MyLaptop".to_string());
        global.server_url = "100.80.1.5:8787".to_string();
        save_global_state(&dir.0, &global).unwrap();

        let loaded_global = load_global_state(&dir.0);
        assert_eq!(loaded_global.server_url, "http://100.80.1.5:8787");
        assert_eq!(loaded_global.device_name, "MyLaptop");

        let acct_dir = account_library_dir(&dir.0, "user-abc/../../bad");
        assert!(
            acct_dir.ends_with("accounts\\user-abcbad")
                || acct_dir.ends_with("accounts/user-abcbad")
        );

        let mut manifest = SyncManifest::default();
        let doc = Document {
            title: "Geometry".to_string(),
            cover: NotebookCover::ClassicNavy,
            ..Default::default()
        };
        let hash = canonical_document_hash(&doc);

        manifest.mark_notebook_dirty("nb-local", &hash);
        assert_eq!(manifest.pending_changes_count(), 1);

        manifest.mark_notebook_synced("nb-local", 1, hash.clone(), &hash, 12345);
        assert_eq!(manifest.pending_changes_count(), 0);

        // Local edit changes hash -> becomes dirty without erasing synced server version!
        manifest.mark_notebook_dirty("nb-local", "new-hash-after-offline-edit");
        assert_eq!(manifest.pending_changes_count(), 1);
        assert_eq!(manifest.meta("nb-local").unwrap().server_version, 1);

        // Deleting a synced notebook creates a tombstone.
        manifest.record_local_delete("nb-local", 999);
        assert_eq!(manifest.tombstones.len(), 1);
        assert_eq!(manifest.tombstones[0].base_version, 1);

        // Deleting an unsynced local-only notebook leaves zero tombstones.
        manifest.mark_notebook_dirty("nb-never-synced", "abc");
        manifest.record_local_delete("nb-never-synced", 1000);
        assert_eq!(manifest.tombstones.len(), 1);

        save_manifest(&acct_dir, &manifest).unwrap();
        let loaded_manifest = load_manifest(&acct_dir);
        assert_eq!(loaded_manifest, manifest);
    }

    #[test]
    fn legacy_persisted_session_migrates_to_cached_session_and_forgets_cleanly() {
        let dir = temp_dir("legacy_migrate");
        std::fs::create_dir_all(&dir.0).unwrap();
        let legacy_json = serde_json::json!({
            "server_url": "http://127.0.0.1:8787",
            "device_name": "Desk",
            "session": {
                "server_url": "http://127.0.0.1:8787/",
                "user": {
                    "user_id": "u-legacy",
                    "email": "legacy@example.com",
                    "username": "legacy_user",
                    "display_name": "Legacy User",
                    "created_at_ms": 100,
                    "must_change_password": false
                },
                "access_token": "secret-access-token",
                "refresh_token": "secret-refresh-token",
                "access_expires_at_ms": 999999,
                "refresh_expires_at_ms": 999999,
                "device_name": "Desk",
                "last_auth_ms": 100
            }
        });
        std::fs::write(
            dir.0.join(crate::types::GLOBAL_SYNC_FILE),
            serde_json::to_vec_pretty(&legacy_json).unwrap(),
        )
        .unwrap();

        let mut loaded = load_global_state(&dir.0);
        assert!(loaded.legacy_session.is_none());
        assert_eq!(loaded.remembered_server_accounts.len(), 1);
        assert_eq!(loaded.cached_server_sessions.len(), 1);
        assert!(loaded.has_cached_server_session("http://127.0.0.1:8787", "u-legacy"));
        assert_eq!(loaded.remembered_server_accounts[0].user_id, "u-legacy");
        assert_eq!(
            loaded.remembered_server_accounts[0].server_url,
            "http://127.0.0.1:8787"
        );

        save_global_state(&dir.0, &loaded).unwrap();
        let reloaded = load_global_state(&dir.0);
        assert_eq!(reloaded.cached_server_sessions.len(), 1);

        assert!(loaded.forget_server_account("http://127.0.0.1:8787/", "u-legacy"));
        assert!(loaded.remembered_server_accounts.is_empty());
        assert!(loaded.cached_server_sessions.is_empty());
        assert!(!loaded.has_cached_server_session("http://127.0.0.1:8787", "u-legacy"));
    }

    #[test]
    fn inspect_local_accounts_in_library_returns_counts_only() {
        let dir = temp_dir("inspect_counts");
        assert!(inspect_local_accounts_in_library(&dir.0).is_none());

        let mut global = GlobalSyncState::with_defaults("Desk".to_string());
        global.client_id = "client-a".to_string();
        global.local_profiles = vec![
            LocalProfile {
                local_profile_id: "p1".to_string(),
                nickname: "BrunoSecret".to_string(),
                created_at_ms: 1,
                last_used_at_ms: 1,
            },
            LocalProfile {
                local_profile_id: "p2".to_string(),
                nickname: "SecondSecret".to_string(),
                created_at_ms: 2,
                last_used_at_ms: 2,
            },
        ];
        save_global_state(&dir.0, &global).unwrap();

        let p1_dir = profile_library_dir(&dir.0, "p1");
        std::fs::create_dir_all(p1_dir.join("trash")).unwrap();
        std::fs::write(p1_dir.join("a.pcraft"), b"dummy").unwrap();
        std::fs::write(p1_dir.join("b.NCRAFT"), b"dummy").unwrap();
        // Trashed notebooks must not inflate active count.
        std::fs::write(p1_dir.join("trash").join("old.pcraft"), b"dummy").unwrap();

        let p2_dir = profile_library_dir(&dir.0, "p2");
        std::fs::create_dir_all(&p2_dir).unwrap();
        std::fs::write(p2_dir.join("c.pcraft"), b"dummy").unwrap();

        let (cid, summary) = inspect_local_accounts_in_library(&dir.0).unwrap();
        assert_eq!(cid, "client-a");
        assert_eq!(summary.unsynced_local_accounts, 2);
        assert_eq!(summary.total_local_notebooks, 3);

        // Before completing initial nickname, report 0/0.
        global.needs_initial_nickname = true;
        save_global_state(&dir.0, &global).unwrap();
        let (_, pending_summary) = inspect_local_accounts_in_library(&dir.0).unwrap();
        assert_eq!(pending_summary.unsynced_local_accounts, 0);
        assert_eq!(pending_summary.total_local_notebooks, 0);
    }

    #[test]
    fn write_bytes_atomic_handles_concurrent_threads_without_leaving_temp_files() {
        let dir = temp_dir("atomic_concurrent");
        std::fs::create_dir_all(&dir.0).unwrap();
        let target = dir.0.join("notebook.pcraft");

        let payloads: Vec<Vec<u8>> = (0..4_u8)
            .map(|tid| vec![b'A' + tid; 16 * 1024 + usize::from(tid) * 37])
            .collect();

        let mut handles = Vec::new();
        for (tid, payload) in payloads.iter().enumerate() {
            let path = target.clone();
            let bytes = payload.clone();
            handles.push(std::thread::spawn(move || {
                for iter in 0..12 {
                    let mut buf = bytes.clone();
                    buf[0] = b'0' + (tid as u8);
                    if let Some(last) = buf.last_mut() {
                        *last = b'a' + ((iter % 26) as u8);
                    }
                    crate::write_bytes_atomic(&path, &buf).expect("atomic write should succeed");
                }
            }));
        }
        for handle in handles {
            handle.join().unwrap();
        }

        let final_bytes = std::fs::read(&target).unwrap();
        assert!(
            final_bytes.len() >= 16 * 1024,
            "final file should never be truncated"
        );
        let leftovers: Vec<String> = std::fs::read_dir(&dir.0)
            .unwrap()
            .flatten()
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|name| name.contains(".tmp."))
            .collect();
        assert!(
            leftovers.is_empty(),
            "unexpected leftover temp files: {leftovers:?}"
        );
    }

    #[test]
    fn server_configured_defaults_false_and_infers_legacy_custom_or_linked_state() {
        let dir = temp_dir("server_configured_flag");
        let default_only = GlobalSyncState::with_defaults("Desk".to_string());
        assert!(!default_only.server_configured);
        save_global_state(&dir.0, &default_only).unwrap();
        let reloaded_default = load_global_state(&dir.0);
        assert!(!reloaded_default.server_configured);

        let mut custom_url = GlobalSyncState::with_defaults("Desk".to_string());
        custom_url.server_url = "http://100.64.0.5:8787".to_string();
        save_global_state(&dir.0, &custom_url).unwrap();
        let reloaded_custom = load_global_state(&dir.0);
        assert!(reloaded_custom.server_configured);
    }

    #[test]
    fn release_notice_merge_preserves_newer_versions_without_downgrading() {
        assert_eq!(
            merge_release_version(Some("0.7.4"), Some("0.7.5")),
            Some("0.7.5".to_string())
        );
        assert_eq!(
            merge_release_version(Some("0.7.5"), Some("0.7.4")),
            Some("0.7.5".to_string())
        );
        assert_eq!(
            merge_release_version(Some("0.8.0-rc.1"), Some("0.8.0-rc.2")),
            Some("0.8.0-rc.2".to_string())
        );
        assert_eq!(
            merge_release_version(Some("0.8.0-rc.2"), Some("0.8.0")),
            Some("0.8.0".to_string())
        );
        assert_eq!(
            merge_release_version(None, Some("0.7.4")),
            Some("0.7.4".to_string())
        );
    }

    #[test]
    fn onboarding_notice_sanitize_and_merge_migrate_legacy_seen_and_keep_highest_revision() {
        let mut legacy = GlobalSyncState::with_defaults("Desk".to_string());
        legacy.welcome_banner_seen = true;
        legacy.welcome_banner_seen_version = Some("0.8.3".to_string());
        legacy.first_notebook_data_notice_seen = true;
        legacy.infinite_theme_notice_seen_version = Some("   ".to_string());
        legacy.sanitize_release_notices();

        assert_eq!(legacy.welcome_banner_seen_revision, 1);
        assert_eq!(legacy.first_notebook_data_notice_seen_revision, 1);
        assert!(!legacy.infinite_theme_notice_seen);
        assert_eq!(legacy.infinite_theme_notice_seen_version, None);
        assert_eq!(legacy.infinite_theme_notice_seen_revision, 0);

        let mut peer = GlobalSyncState::with_defaults("Web".to_string());
        peer.welcome_banner_seen = true;
        peer.welcome_banner_seen_version = Some("0.9.0".to_string());
        peer.welcome_banner_seen_revision = 2;
        peer.infinite_theme_notice_seen = true;
        peer.infinite_theme_notice_seen_version = Some("0.8.4".to_string());
        peer.infinite_theme_notice_seen_revision = 1;

        legacy.merge_release_notices_from(&peer);
        assert_eq!(legacy.welcome_banner_seen_revision, 2);
        assert_eq!(legacy.welcome_banner_seen_version.as_deref(), Some("0.9.0"));
        assert_eq!(legacy.first_notebook_data_notice_seen_revision, 1);
        assert!(legacy.infinite_theme_notice_seen);
        assert_eq!(legacy.infinite_theme_notice_seen_revision, 1);
    }

    #[test]
    fn legacy_preference_sync_flags_and_manifest_ui_scale_sanitize_and_merge() {
        let mut legacy: GlobalSyncState = serde_json::from_str(
            r#"{
                "server_url": "http://127.0.0.1:8787",
                "device_name": "Desk",
                "sync_theme": true,
                "sync_theme_updated_at_ms": 10
            }"#,
        )
        .unwrap();
        assert!(!legacy.sync_ui_scale);
        assert_eq!(legacy.sync_ui_scale_updated_at_ms, 0);
        assert!(!legacy.sync_session_state);
        assert_eq!(legacy.sync_session_state_updated_at_ms, 0);

        legacy.sync_ui_scale_updated_at_ms = -50;
        legacy.sync_session_state_updated_at_ms = -25;
        legacy.sanitize_preference_sync_flags();
        assert_eq!(legacy.sync_ui_scale_updated_at_ms, 0);
        assert_eq!(legacy.sync_session_state_updated_at_ms, 0);

        let mut peer = GlobalSyncState::with_defaults("Laptop".to_string());
        peer.sync_ui_scale = true;
        peer.sync_ui_scale_updated_at_ms = 42;
        peer.sync_session_state = true;
        peer.sync_session_state_updated_at_ms = 77;
        legacy.merge_preference_sync_flags_from(&peer);
        assert!(legacy.sync_ui_scale);
        assert_eq!(legacy.sync_ui_scale_updated_at_ms, 42);
        assert!(legacy.sync_session_state);
        assert_eq!(legacy.sync_session_state_updated_at_ms, 77);

        let mut stale = GlobalSyncState::with_defaults("OldTab".to_string());
        stale.sync_ui_scale = false;
        stale.sync_ui_scale_updated_at_ms = 12;
        stale.sync_session_state = false;
        stale.sync_session_state_updated_at_ms = 20;
        legacy.merge_preference_sync_flags_from(&stale);
        assert!(legacy.sync_ui_scale);
        assert_eq!(legacy.sync_ui_scale_updated_at_ms, 42);
        assert!(legacy.sync_session_state);
        assert_eq!(legacy.sync_session_state_updated_at_ms, 77);

        let legacy_manifest: SyncManifest = serde_json::from_str(
            r#"{
                "schema_version": 2,
                "last_server_cursor": 0,
                "prefs_version": 1
            }"#,
        )
        .unwrap();
        assert_eq!(legacy_manifest.synced_ui_scale, None);

        let mut hostile_manifest = SyncManifest {
            synced_ui_scale: Some(f32::NAN),
            ..Default::default()
        };
        hostile_manifest.migrate_if_needed();
        assert_eq!(
            hostile_manifest.synced_ui_scale,
            Some(papercraft_doc::UserStudioConfig::DEFAULT_UI_SCALE)
        );
    }

    #[test]
    fn checked_loaders_distinguish_missing_corrupt_and_newer_schema() {
        let dir = temp_dir("checked_loaders");
        std::fs::create_dir_all(&dir.0).unwrap();
        assert_eq!(
            crate::load_global_state_checked(&dir.0),
            crate::StoreLoadOutcome::Missing
        );
        assert_eq!(
            crate::load_manifest_checked(&dir.0),
            crate::StoreLoadOutcome::Missing
        );

        let global_path = dir.0.join(crate::GLOBAL_SYNC_FILE);
        let manifest_path = dir.0.join(crate::SYNC_MANIFEST_FILE);
        std::fs::write(&global_path, b"{truncated json").unwrap();
        std::fs::write(&manifest_path, b"{bad manifest").unwrap();
        assert!(matches!(
            crate::load_global_state_checked(&dir.0),
            crate::StoreLoadOutcome::Corrupt(_)
        ));
        assert!(matches!(
            crate::load_manifest_checked(&dir.0),
            crate::StoreLoadOutcome::Corrupt(_)
        ));
        assert_eq!(std::fs::read(&global_path).unwrap(), b"{truncated json");
        assert_eq!(std::fs::read(&manifest_path).unwrap(), b"{bad manifest");

        let future = crate::SyncManifest {
            schema_version: crate::types::SYNC_MANIFEST_SCHEMA_VERSION + 4,
            ..Default::default()
        };
        std::fs::write(&manifest_path, serde_json::to_vec(&future).unwrap()).unwrap();
        assert_eq!(
            crate::load_manifest_checked(&dir.0),
            crate::StoreLoadOutcome::NewerSchema {
                found: crate::types::SYNC_MANIFEST_SCHEMA_VERSION + 4,
                supported: crate::types::SYNC_MANIFEST_SCHEMA_VERSION,
            }
        );
    }

    #[test]
    fn server_scoped_account_dirs_isolate_servers_and_protect_legacy() {
        let dir = temp_dir("scoped_account_dirs");
        let uid = "user-shared-42";
        let dir_a = crate::resolve_account_library_dir(&dir.0, "http://alpha.example:8787", uid);
        let dir_b = crate::resolve_account_library_dir(&dir.0, "http://beta.example:8787", uid);
        assert_ne!(dir_a, dir_b);

        // Pre-existing legacy `accounts/<user_id>` unstamped dir is reused when present,
        // and once stamped with server A, server B uses its own scoped path and cannot delete A's dir.
        let legacy = account_library_dir(&dir.0, uid);
        std::fs::create_dir_all(&legacy).unwrap();
        assert_eq!(
            crate::resolve_account_library_dir(&dir.0, "http://alpha.example:8787", uid),
            legacy
        );
        let manifest_a = crate::SyncManifest {
            server_url: Some("http://alpha.example:8787".to_string()),
            ..Default::default()
        };
        save_manifest(&legacy, &manifest_a).unwrap();

        assert_eq!(
            crate::resolve_account_library_dir(&dir.0, "http://alpha.example:8787", uid),
            legacy
        );
        assert_ne!(
            crate::resolve_account_library_dir(&dir.0, "http://beta.example:8787", uid),
            legacy
        );
        assert!(!crate::can_safely_delete_account_dir(
            &dir.0,
            "http://beta.example:8787",
            uid,
            &legacy
        ));
        assert!(crate::can_safely_delete_account_dir(
            &dir.0,
            "http://alpha.example:8787",
            uid,
            &legacy
        ));
    }

    #[test]
    fn workspace_lock_blocks_second_holder_until_dropped() {
        let dir = temp_dir("workspace_lock");
        let first = crate::try_acquire_workspace_lock(&dir.0);
        let lock1 = match first {
            crate::WorkspaceLockOutcome::Acquired(f) => f,
            other => panic!("expected first lock acquisition, got {other:?}"),
        };
        assert!(matches!(
            crate::try_acquire_workspace_lock(&dir.0),
            crate::WorkspaceLockOutcome::Busy
        ));
        drop(lock1);
        assert!(matches!(
            crate::try_acquire_workspace_lock(&dir.0),
            crate::WorkspaceLockOutcome::Acquired(_)
        ));
    }

    #[test]
    fn workspace_lock_with_wait_acquires_once_holder_drops() {
        let dir = temp_dir("workspace_lock_wait_ok");
        let lock1 = match crate::try_acquire_workspace_lock(&dir.0) {
            crate::WorkspaceLockOutcome::Acquired(f) => f,
            other => panic!("expected initial lock acquisition, got {other:?}"),
        };
        let handle = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(100));
            crate::unlock_workspace_lock_file(&lock1);
            drop(lock1);
        });
        let acquired =
            crate::try_acquire_workspace_lock_with_wait(&dir.0, std::time::Duration::from_secs(2));
        handle.join().unwrap();
        assert!(matches!(acquired, crate::WorkspaceLockOutcome::Acquired(_)));
    }

    #[test]
    fn workspace_lock_with_wait_times_out_when_busy() {
        let dir = temp_dir("workspace_lock_wait_busy");
        let _lock1 = match crate::try_acquire_workspace_lock(&dir.0) {
            crate::WorkspaceLockOutcome::Acquired(f) => f,
            other => panic!("expected initial lock acquisition, got {other:?}"),
        };
        let outcome = crate::try_acquire_workspace_lock_with_wait(
            &dir.0,
            std::time::Duration::from_millis(80),
        );
        assert!(matches!(outcome, crate::WorkspaceLockOutcome::Busy));
    }

    #[test]
    fn rename_with_retry_replaces_existing_destination() {
        let dir = temp_dir("rename_retry");
        std::fs::create_dir_all(&dir.0).unwrap();
        let src = dir.0.join("src.tmp");
        let dst = dir.0.join("dst.json");
        std::fs::write(&src, b"new payload").unwrap();
        std::fs::write(&dst, b"old payload").unwrap();
        crate::rename_with_retry(&src, &dst).unwrap();
        assert!(!src.exists());
        assert_eq!(std::fs::read(&dst).unwrap(), b"new payload");
    }

    #[test]
    fn legacy_global_state_without_server_id_loads_losslessly() {
        let dir = temp_dir("legacy_no_server_id");
        std::fs::create_dir_all(&dir.0).unwrap();
        let legacy = serde_json::json!({
            "server_url": "https://Notes.Example.TS.NET/",
            "server_configured": true,
            "device_name": "Desk",
            "cached_server_sessions": [{
                "server_url": "https://Notes.Example.TS.NET/",
                "user": {
                    "user_id": "550e8400-e29b-41d4-a716-446655440000",
                    "email": "alyx@gmail.com",
                    "username": "alyx",
                    "display_name": "alyx",
                    "created_at_ms": 10
                },
                "access_token": "acc",
                "refresh_token": "ref",
                "access_expires_at_ms": 999,
                "refresh_expires_at_ms": 9999,
                "device_name": "Desk",
                "last_auth_ms": 100
            }],
            "remembered_server_accounts": [{
                "user_id": "550e8400-e29b-41d4-a716-446655440000",
                "server_url": "https://Notes.Example.TS.NET/",
                "username": "alyx",
                "email": "alyx@gmail.com",
                "display_name": "alyx",
                "last_used_at_ms": 100
            }]
        });
        std::fs::write(
            dir.0.join(crate::types::GLOBAL_SYNC_FILE),
            serde_json::to_vec_pretty(&legacy).unwrap(),
        )
        .unwrap();

        let loaded = load_global_state(&dir.0);
        assert_eq!(loaded.server_url, "https://notes.example.ts.net");
        assert_eq!(loaded.remembered_server_accounts.len(), 1);
        assert_eq!(loaded.cached_server_sessions.len(), 1);
        assert_eq!(loaded.remembered_server_accounts[0].server_id, None);
        assert_eq!(loaded.cached_server_sessions[0].server_id, None);
        assert_eq!(
            loaded.remembered_server_accounts[0].server_url,
            "https://notes.example.ts.net"
        );
    }

    #[test]
    fn duplicate_remembered_account_predicates_cover_positive_and_negative_cases() {
        use crate::types::RememberedServerAccount;

        let mk = |url: &str, uid: &str, email: Option<&str>, user: &str, sid: Option<&str>| {
            RememberedServerAccount {
                user_id: uid.to_string(),
                server_url: url.to_string(),
                username: user.to_string(),
                email: email.map(str::to_string),
                display_name: user.to_string(),
                last_used_at_ms: 100,
                server_id: sid.map(str::to_string),
                encryption_mode: Default::default(),
            }
        };

        let uuid_a = "550e8400-e29b-41d4-a716-446655440001";
        let uuid_b = "550e8400-e29b-41d4-a716-446655440002";

        // 1. Exact match (including scheme/host casing & trailing slash)
        assert!(crate::is_duplicate_remembered_account(
            &mk(
                "http://127.0.0.1:8787",
                uuid_a,
                Some("alyx@gmail.com"),
                "alyx",
                None
            ),
            &mk(
                "HTTP://127.0.0.1:8787/",
                uuid_a,
                Some("ALYX@gmail.com"),
                "alyx",
                None
            ),
        ));

        // 2. Same URL, stale user_id (recreated account / reset DB)
        assert!(crate::is_duplicate_remembered_account(
            &mk(
                "http://127.0.0.1:8787",
                uuid_b,
                Some("alyx@gmail.com"),
                "alyx",
                None
            ),
            &mk(
                "http://127.0.0.1:8787",
                uuid_a,
                Some("ALYX@GMAIL.COM"),
                "alyx",
                None
            ),
        ));
        // Distinct user on same URL must NOT match.
        assert!(!crate::is_duplicate_remembered_account(
            &mk(
                "http://127.0.0.1:8787",
                uuid_b,
                Some("bob@gmail.com"),
                "bob",
                None
            ),
            &mk(
                "http://127.0.0.1:8787",
                uuid_a,
                Some("alyx@gmail.com"),
                "alyx",
                None
            ),
        ));

        // 3a. Alias URLs with matching server_id
        assert!(crate::is_duplicate_remembered_account(
            &mk(
                "http://127.0.0.1:8787",
                uuid_a,
                Some("alyx@gmail.com"),
                "alyx",
                Some("srv-1")
            ),
            &mk(
                "http://192.168.1.44:8787",
                uuid_a,
                Some("alyx@gmail.com"),
                "alyx",
                Some("srv-1")
            ),
        ));
        // Conflicting server_ids must NEVER merge even if user_id and email match.
        assert!(!crate::is_duplicate_remembered_account(
            &mk(
                "http://127.0.0.1:8787",
                uuid_a,
                Some("alyx@gmail.com"),
                "alyx",
                Some("srv-1")
            ),
            &mk(
                "http://192.168.1.44:8787",
                uuid_a,
                Some("alyx@gmail.com"),
                "alyx",
                Some("srv-2")
            ),
        ));

        // 3b. Alias URLs without server_id (e.g. v0.11.0 server): loopback port match or UUID v4 + identity
        assert!(crate::is_duplicate_remembered_account(
            &mk(
                "http://127.0.0.1:8787",
                "non-uuid-id",
                Some("alyx@gmail.com"),
                "alyx",
                None
            ),
            &mk(
                "http://localhost:8787",
                "non-uuid-id",
                Some("alyx@gmail.com"),
                "alyx",
                None
            ),
        ));
        assert!(crate::is_duplicate_remembered_account(
            &mk(
                "http://127.0.0.1:8787",
                uuid_a,
                Some("alyx@gmail.com"),
                "alyx",
                None
            ),
            &mk(
                "http://192.168.1.44:8787",
                uuid_a,
                Some("alyx@gmail.com"),
                "alyx",
                None
            ),
        ));

        // Negative: distinct servers with non-UUID shared-uid or distinct UUIDs
        assert!(!crate::is_duplicate_remembered_account(
            &mk(
                "http://alpha.example:8787",
                "shared-uid",
                Some("u@alpha.example"),
                "shared",
                None
            ),
            &mk(
                "http://beta.example:8787",
                "shared-uid",
                Some("u@beta.example"),
                "shared",
                None
            ),
        ));
        assert!(!crate::is_duplicate_remembered_account(
            &mk(
                "http://alpha.example:8787",
                uuid_a,
                Some("alyx@gmail.com"),
                "alyx",
                None
            ),
            &mk(
                "http://beta.example:8787",
                uuid_b,
                Some("alyx@gmail.com"),
                "alyx",
                None
            ),
        ));
    }
}

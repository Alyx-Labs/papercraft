#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use papercraft_doc::{Document, UiTheme};
use papercraft_engine::{
    FileDiskStamp, LocalNotebookRepository, RepositoryArea, RepositoryFactory, RepositoryFileEntry,
    Session, StorageError, StorageLocation, decode_package_bytes_for_import,
};
use papercraft_format::save_document_bytes_fast;
use papercraft_sync::{
    ActiveAccountSession, DestinationConflictPolicy, EntitySyncStatus, GLOBAL_SYNC_FILE, OwnerId,
    SyncCycleOutcome, SyncManifest, save_manifest_to_repo,
};
use papercraft_sync_protocol::{
    AcceptedNotebookSync, RemoteNotebookRecord, SyncPullResponse, UserProfile,
    canonical_document_body_hash, canonical_document_hash, canonical_document_meta_hash,
    canonical_document_page_hashes,
};
use serde_json::json;

struct TempDirGuard(PathBuf);

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn temp_dir(label: &str) -> TempDirGuard {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!(
        "papercraft_engine_custom_storage_{label}_{}_{nanos}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    TempDirGuard(dir)
}

fn fake_cloud_account(id: &str, email: &str, username: &str) -> ActiveAccountSession {
    ActiveAccountSession {
        server_url: "http://127.0.0.1:8787".to_string(),
        user: UserProfile {
            user_id: id.to_string(),
            email: Some(email.to_string()),
            username: username.to_string(),
            display_name: username.to_string(),
            created_at_ms: 1_000,
            must_change_password: false,
            e2ee_state: Default::default(),
            encryption_mode: Default::default(),
        },
        access_token: "acc-secret-token-xyz".to_string(),
        refresh_token: "ref-secret-token-xyz".to_string(),
        access_expires_at_ms: 9_999_999,
        refresh_expires_at_ms: 9_999_999,
        device_name: "TestBox".to_string(),
        last_auth_ms: 1_000,
        server_id: Some("srv-test-1".to_string()),
    }
}

type MockSafFileMap = HashMap<(RepositoryArea, String), (Vec<u8>, i64)>;

/// In-memory mock Android SAF `LocalNotebookRepository` (`fs_path() == None`) used to verify
/// custom URI storage, rescanning, migration, and `.pcraftpkg` backup export/import without JNI.
#[derive(Clone)]
struct MockSafRepository {
    location: StorageLocation,
    label: String,
    read_only: bool,
    files: Arc<Mutex<MockSafFileMap>>,
}

impl MockSafRepository {
    fn new(uri: &str, label: &str) -> Self {
        Self {
            location: StorageLocation::CustomUri {
                uri: uri.to_string(),
                display_label: label.to_string(),
            },
            label: label.to_string(),
            read_only: false,
            files: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    fn with_read_only(mut self, read_only: bool) -> Self {
        self.read_only = read_only;
        self
    }

    fn seed_file(&self, area: RepositoryArea, name: &str, bytes: Vec<u8>, modified_ms: i64) {
        self.files
            .lock()
            .unwrap()
            .insert((area, name.to_string()), (bytes, modified_ms));
    }

    fn file_names(&self, area: RepositoryArea) -> Vec<String> {
        let mut names: Vec<String> = self
            .files
            .lock()
            .unwrap()
            .keys()
            .filter(|(a, _)| *a == area)
            .map(|(_, n)| n.clone())
            .collect();
        names.sort();
        names
    }
}

impl LocalNotebookRepository for MockSafRepository {
    fn location(&self) -> &StorageLocation {
        &self.location
    }

    fn display_location(&self) -> String {
        self.label.clone()
    }

    fn fs_path(&self) -> Option<&Path> {
        None
    }

    fn verify_writable(&self) -> Result<(), StorageError> {
        if self.read_only {
            Err(StorageError::PermissionDenied(
                "read-only mock SAF".to_string(),
            ))
        } else {
            Ok(())
        }
    }

    fn available_space_bytes(&self) -> Option<u64> {
        Some(1024 * 1024 * 1024)
    }

    fn list_entries(&self, area: RepositoryArea) -> Result<Vec<RepositoryFileEntry>, StorageError> {
        let guard = self.files.lock().unwrap();
        Ok(guard
            .iter()
            .filter(|((a, _), _)| *a == area)
            .map(|((_, name), (bytes, mod_ms))| RepositoryFileEntry {
                name: name.clone(),
                stamp: FileDiskStamp {
                    len: bytes.len() as u64,
                    modified_ms: *mod_ms,
                },
                is_dir: false,
                is_symlink: false,
            })
            .collect())
    }

    fn read_bytes(&self, area: RepositoryArea, name: &str) -> Result<Vec<u8>, StorageError> {
        self.files
            .lock()
            .unwrap()
            .get(&(area, name.to_string()))
            .map(|(b, _)| b.clone())
            .ok_or_else(|| StorageError::NotFound(name.to_string()))
    }

    fn write_bytes_atomic(
        &self,
        area: RepositoryArea,
        name: &str,
        bytes: &[u8],
    ) -> Result<FileDiskStamp, StorageError> {
        if self.read_only {
            return Err(StorageError::PermissionDenied(
                "read-only mock SAF".to_string(),
            ));
        }
        let now_ms = papercraft_sync_protocol::now_unix_ms();
        self.files
            .lock()
            .unwrap()
            .insert((area, name.to_string()), (bytes.to_vec(), now_ms));
        Ok(FileDiskStamp {
            len: bytes.len() as u64,
            modified_ms: now_ms,
        })
    }

    fn remove_file(&self, area: RepositoryArea, name: &str) -> Result<(), StorageError> {
        if self.read_only {
            return Err(StorageError::PermissionDenied(
                "read-only mock SAF".to_string(),
            ));
        }
        let _ = self.files.lock().unwrap().remove(&(area, name.to_string()));
        Ok(())
    }

    fn exists(&self, area: RepositoryArea, name: &str) -> bool {
        self.files
            .lock()
            .unwrap()
            .contains_key(&(area, name.to_string()))
    }

    fn rename_file(
        &self,
        from_area: RepositoryArea,
        from_name: &str,
        to_area: RepositoryArea,
        to_name: &str,
    ) -> Result<(), StorageError> {
        if self.read_only {
            return Err(StorageError::PermissionDenied(
                "read-only mock SAF".to_string(),
            ));
        }
        let mut guard = self.files.lock().unwrap();
        let entry = guard
            .remove(&(from_area, from_name.to_string()))
            .ok_or_else(|| StorageError::NotFound(from_name.to_string()))?;
        guard.insert((to_area, to_name.to_string()), entry);
        Ok(())
    }
}

#[test]
fn multi_account_isolation_custom_folders_collision_block_and_delete_protection() {
    let guard = temp_dir("multi_acct");
    let root = guard.0.join("root");
    let custom_a = guard.0.join("AliceFolder");
    let custom_b = guard.0.join("BobFolder");
    fs::create_dir_all(&custom_a).unwrap();
    fs::create_dir_all(&custom_b).unwrap();

    let mut session = Session::open_desktop_library(root.clone());
    session
        .execute(
            "profile.completeFirstAccess",
            &json!({ "nickname": "Alice" }),
        )
        .unwrap();
    let alice_id = session
        .active_local_profile()
        .unwrap()
        .local_profile_id
        .clone();
    session
        .execute("notebook.create", &json!({ "title": "Alice Diary" }))
        .unwrap();

    // Move Alice to custom_a via storage.setLocation command.
    let res = session
        .execute(
            "storage.setLocation",
            &json!({ "path": custom_a.to_string_lossy() }),
        )
        .unwrap();
    assert_eq!(res["isCustom"], true);
    assert_eq!(session.library_dir(), Some(custom_a.as_path()));
    assert!(!custom_a.join(GLOBAL_SYNC_FILE).exists());
    assert!(root.join(GLOBAL_SYNC_FILE).is_file());

    // Create Bob and verify Bob starts in automatic default subfolder isolated from Alice.
    let bob = session.create_local_profile("Bob", true).unwrap();
    session
        .execute("notebook.create", &json!({ "title": "Bob Math" }))
        .unwrap();
    assert_ne!(session.library_dir(), Some(custom_a.as_path()));
    assert!(!session.notebooks.iter().any(|n| n.title == "Alice Diary"));

    // Bob MUST be blocked from pointing to Alice's custom_a or a nested path inside it.
    assert!(
        session
            .execute(
                "storage.precheck",
                &json!({ "path": custom_a.to_string_lossy() })
            )
            .is_err()
    );
    assert!(
        session
            .execute(
                "storage.precheck",
                &json!({ "path": custom_a.join("nested").to_string_lossy() })
            )
            .is_err()
    );

    // Bob can move to independent custom_b.
    session
        .execute(
            "storage.setLocation",
            &json!({ "path": custom_b.to_string_lossy() }),
        )
        .unwrap();
    assert_eq!(session.library_dir(), Some(custom_b.as_path()));

    // Deleting Alice unlinks her binding WITHOUT deleting her external custom_a folder!
    session.delete_local_profile(&alice_id).unwrap();
    assert!(custom_a.is_dir());
    let remaining_alice_files: Vec<_> = fs::read_dir(&custom_a)
        .unwrap()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|ext| ext == "pcraft"))
        .collect();
    assert!(
        !remaining_alice_files.is_empty(),
        "deleting an account must never delete notebooks in a user's custom folder"
    );

    // Restore Bob back to default location cleanly.
    session
        .execute("storage.restoreDefault", &json!({}))
        .unwrap();
    assert!(!session.account_storage_summary().is_custom);
    assert!(session.notebooks.iter().any(|n| n.title == "Bob Math"));
    let _ = bob;
}

#[test]
fn rescan_detects_external_changes_handles_corrupt_files_and_assigns_stable_ids_to_duplicates() {
    let guard = temp_dir("rescan_dups");
    let root = guard.0.join("root");
    let custom = guard.0.join("PortableLib");
    fs::create_dir_all(&custom).unwrap();

    let mut session = Session::open_desktop_library(root.clone());
    session
        .execute(
            "profile.completeFirstAccess",
            &json!({ "nickname": "Manual" }),
        )
        .unwrap();
    session
        .execute(
            "storage.setLocation",
            &json!({ "path": custom.to_string_lossy() }),
        )
        .unwrap();
    session
        .execute("notebook.create", &json!({ "title": "Origin Book" }))
        .unwrap();
    session.flush_for_exit();

    // 1) Externally add a brand-new notebook, a corrupted file, a 0-byte file, and a `.tmp` file.
    let external_doc = Document {
        id: "nb-external-1".to_string(),
        title: "Copied From Laptop".to_string(),
        updated_at_ms: 50_000,
        created_at_ms: 40_000,
        ..Default::default()
    };
    fs::write(
        custom.join("external_book.pcraft"),
        save_document_bytes_fast(&external_doc).unwrap(),
    )
    .unwrap();
    fs::write(custom.join("broken.pcraft"), b"not a valid pcraft file").unwrap();
    fs::write(custom.join("empty.pcraft"), b"").unwrap();
    fs::write(custom.join("nb_1.pcraft.tmp.999.1"), b"staging").unwrap();

    let report = session.rescan_local_library().unwrap();
    assert_eq!(report.added, 1);
    assert!(report.newly_corrupt >= 1);
    assert!(
        session
            .notebooks
            .iter()
            .any(|n| n.title == "Copied From Laptop")
    );
    assert!(
        session
            .local_storage_status()
            .corrupt_notebook_files
            .iter()
            .any(|name| name == "broken.pcraft")
    );

    // 2) Externally duplicate `external_book.pcraft` as `external_book (1).pcraft` (same embedded doc.id!).
    fs::copy(
        custom.join("external_book.pcraft"),
        custom.join("external_book (1).pcraft"),
    )
    .unwrap();
    let dup_report = session.rescan_local_library().unwrap();
    assert_eq!(dup_report.added, 1);

    let orig_nb = session
        .notebooks
        .iter()
        .find(|n| n.id == "nb-external-1")
        .expect("original notebook keeps original ID");
    let copy_nb = session
        .notebooks
        .iter()
        .find(|n| n.id != "nb-external-1" && n.title.contains("Copied From Laptop"))
        .expect("duplicate file loaded as separate notebook");
    let assigned_copy_id = copy_nb.id.clone();
    assert_ne!(orig_nb.id, assigned_copy_id);

    // Reopening from disk preserves the EXACT SAME UUID persisted atomically to the secondary file!
    drop(session);
    let reopened = Session::open_desktop_library(root.clone());
    assert!(
        reopened.notebooks.iter().any(|n| n.id == assigned_copy_id),
        "secondary duplicate must retain its persisted UUID across restarts"
    );

    // 3) Read-only fallback: a read-only repo containing two files with the same doc.id derives
    //    the exact same deterministic UUID on every restart without crashing!
    let ro_repo = MockSafRepository::new("content://mock/tree/ro", "ReadOnly").with_read_only(true);
    let shared_bytes = save_document_bytes_fast(&external_doc).unwrap();
    ro_repo.seed_file(
        RepositoryArea::Root,
        "alpha.pcraft",
        shared_bytes.clone(),
        100,
    );
    ro_repo.seed_file(RepositoryArea::Root, "alpha (1).pcraft", shared_bytes, 100);

    let ro_open_1 = Session::open_library_repository(Arc::new(ro_repo.clone()));
    let ro_open_2 = Session::open_library_repository(Arc::new(ro_repo));
    assert_eq!(ro_open_1.notebooks.len(), 2);
    assert_eq!(ro_open_2.notebooks.len(), 2);
    let mut ids_1: Vec<String> = ro_open_1.notebooks.iter().map(|n| n.id.clone()).collect();
    let mut ids_2: Vec<String> = ro_open_2.notebooks.iter().map(|n| n.id.clone()).collect();
    ids_1.sort();
    ids_2.sort();
    assert_eq!(
        ids_1, ids_2,
        "read-only duplicate IDs must be deterministic across restarts"
    );
    assert_ne!(ids_1[0], ids_1[1]);
}

#[test]
fn cross_device_local_profile_manifest_rebinds_cleanly_on_link_existing() {
    let guard = temp_dir("cross_device_local");
    let root = guard.0.join("root");
    let foreign_folder = guard.0.join("FromOtherPC");
    fs::create_dir_all(&foreign_folder).unwrap();

    // Seed folder as if created by a different LocalProfile ID on another device.
    let foreign_repo = papercraft_sync::FsNotebookRepository::new(
        foreign_folder.clone(),
        StorageLocation::CustomPath {
            path: foreign_folder.clone(),
        },
    );
    let doc = Document {
        id: "nb-other-pc".to_string(),
        title: "Imported Field Notes".to_string(),
        ..Default::default()
    };
    foreign_repo
        .write_bytes_atomic(
            RepositoryArea::Root,
            "field_notes.pcraft",
            &save_document_bytes_fast(&doc).unwrap(),
        )
        .unwrap();
    let mut foreign_manifest = SyncManifest {
        owner_id: Some(OwnerId::LocalProfile(
            "foreign-device-profile-999".to_string(),
        )),
        active_notebook_id: "nb-other-pc".to_string(),
        ..Default::default()
    };
    foreign_manifest.bind_local_file("nb-other-pc", "field_notes.pcraft");
    save_manifest_to_repo(&foreign_repo, &foreign_manifest).unwrap();

    let mut session = Session::open_desktop_library(root);
    session
        .execute(
            "profile.completeFirstAccess",
            &json!({ "nickname": "ThisPC" }),
        )
        .unwrap();
    let active_pid = session
        .active_local_profile()
        .unwrap()
        .local_profile_id
        .clone();

    // Link existing foreign folder cleanly.
    session
        .migrate_storage_location_sync(
            StorageLocation::CustomPath {
                path: foreign_folder.clone(),
            },
            DestinationConflictPolicy::LinkExisting,
        )
        .unwrap();

    assert!(!session.is_local_storage_locked());
    assert!(
        session
            .notebooks
            .iter()
            .any(|n| n.title == "Imported Field Notes")
    );
    assert_eq!(session.notebook_sync_status(0), EntitySyncStatus::LocalOnly);

    let rebound_manifest = papercraft_sync::load_manifest(&foreign_folder);
    assert_eq!(
        rebound_manifest.owner_id,
        Some(OwnerId::LocalProfile(active_pid))
    );
    assert!(rebound_manifest.tombstones.is_empty());
    assert_eq!(rebound_manifest.last_server_cursor, 0);
}

fn build_single_doc_pull(
    acct: &ActiveAccountSession,
    doc: &Document,
    cursor: u64,
) -> SyncPullResponse {
    SyncPullResponse {
        server_cursor: cursor,
        user: acct.user.clone(),
        notebooks: vec![RemoteNotebookRecord {
            notebook_id: doc.id.clone(),
            version: 1,
            cursor,
            deleted: false,
            updated_at_ms: 2_000,
            deleted_at_ms: None,
            title: doc.title.clone(),
            content_hash: canonical_document_hash(doc),
            body_hash: canonical_document_body_hash(doc),
            meta_hash: canonical_document_meta_hash(doc),
            meta_updated_at_ms: 2_000,
            document: Some(doc.clone()),
            encrypted_blob_b64: None,
            ciphertext_sha256: None,
        }],
        folders: Vec::new(),
        studio_prefs: None,
        e2ee_state: Default::default(),
        encryption_mode: Default::default(),
        e2ee_key_bundle: None,
    }
}

fn build_single_upload_outcome(
    acct: &ActiveAccountSession,
    notebook_id: &str,
    doc: &Document,
    cursor: u64,
) -> SyncCycleOutcome {
    SyncCycleOutcome {
        new_cursor: cursor,
        refreshed_session: None,
        server_user: acct.user.clone(),
        accepted_uploads: vec![AcceptedNotebookSync {
            notebook_id: notebook_id.to_string(),
            new_version: 1,
            cursor,
            deleted: false,
            content_hash: canonical_document_hash(doc),
            body_hash: canonical_document_body_hash(doc),
            meta_hash: canonical_document_meta_hash(doc),
        }],
        accepted_page_hashes: HashMap::from([(
            notebook_id.to_string(),
            canonical_document_page_hashes(doc),
        )]),
        accepted_page_elements: HashMap::new(),
        rebased_docs: HashMap::new(),
        rebased_ancestors: HashMap::new(),
        accepted_folders: Vec::new(),
        cleared_tombstones: Vec::new(),
        downloaded_updates: Vec::new(),
        conflict_updates: Vec::new(),
        downloaded_folders: Vec::new(),
        updated_prefs: None,
        ack_prefs: None,
        pushed_count: 1,
        pulled_count: 0,
        synced_at_ms: 9_000,
    }
}

fn setup_converted_cloud_session(
    root: &Path,
    custom_local: &Path,
) -> (Session, ActiveAccountSession) {
    let mut session = Session::open_desktop_library(root.to_path_buf());
    session
        .execute(
            "profile.completeFirstAccess",
            &json!({ "nickname": "Clara" }),
        )
        .unwrap();
    let clara_id = session
        .active_local_profile()
        .unwrap()
        .local_profile_id
        .clone();

    session
        .migrate_storage_location_sync(
            StorageLocation::CustomPath {
                path: custom_local.to_path_buf(),
            },
            DestinationConflictPolicy::FailIfPopulated,
        )
        .unwrap();
    session
        .execute("notebook.create", &json!({ "title": "Topology" }))
        .unwrap();
    session.flush_for_exit();

    let (_nick, batch) = session
        .prepare_local_account_conversion_batch(&clara_id)
        .unwrap();
    assert_eq!(batch.local_docs.len(), 1);
    let uploaded_doc = batch.local_docs[0].doc.clone();
    let acct = fake_cloud_account("cloud-clara", "clara@example.com", "clara");
    let pull = build_single_doc_pull(&acct, &uploaded_doc, 7);
    session.complete_local_account_conversion(&clara_id, acct.clone(), pull);
    (session, acct)
}

#[test]
fn local_to_server_conversion_preserves_custom_folder_in_place() {
    let guard = temp_dir("conversion_custom_in_place");
    let root = guard.0.join("root");
    let custom_local = guard.0.join("CustomLocal");
    fs::create_dir_all(&custom_local).unwrap();

    let (session, _acct) = setup_converted_cloud_session(&root, &custom_local);

    // Conversion MUST preserve custom_local in-place without moving files or duplicating notebooks!
    assert!(session.is_viewing_cloud());
    assert_eq!(session.library_dir(), Some(custom_local.as_path()));
    assert!(session.account_storage_summary().is_custom);
    assert_eq!(session.notebooks.len(), 1);
    assert_eq!(session.notebooks[0].title, "Topology");
    assert_eq!(session.notebook_sync_status(0), EntitySyncStatus::Synced);
    assert_eq!(session.last_server_cursor(), 7);
    assert!(!custom_local.join(GLOBAL_SYNC_FILE).exists());
}

#[test]
fn cloud_account_folder_migration_preserves_sync_manifest_without_tombstones() {
    let guard = temp_dir("cloud_migrate_manifest");
    let root = guard.0.join("root");
    let custom_local = guard.0.join("CustomLocal");
    let custom_cloud_next = guard.0.join("CustomCloudMoved");
    fs::create_dir_all(&custom_local).unwrap();
    fs::create_dir_all(&custom_cloud_next).unwrap();

    let (mut session, acct) = setup_converted_cloud_session(&root, &custom_local);

    // Create 1 unsynced offline notebook, migrate the cloud account's custom folder to custom_cloud_next,
    // and verify SyncManifest (`last_server_cursor`, synced state, pending dirty notebook, zero tombstones) survives!
    session
        .execute("notebook.create", &json!({ "title": "Offline Draft" }))
        .unwrap();
    assert_eq!(session.notebooks.len(), 2);

    session
        .migrate_storage_location_sync(
            StorageLocation::CustomPath {
                path: custom_cloud_next.clone(),
            },
            DestinationConflictPolicy::FailIfPopulated,
        )
        .unwrap();
    assert_eq!(session.library_dir(), Some(custom_cloud_next.as_path()));
    assert_eq!(session.last_server_cursor(), 7);
    assert!(!custom_cloud_next.join(GLOBAL_SYNC_FILE).exists());

    // Prepare next sync batch: ZERO tombstones, already-synced "Topology" is NOT re-uploaded,
    // and ONLY "Offline Draft" is queued to push!
    let next_batch = session.prepare_sync_batch().unwrap();
    assert_eq!(next_batch.client_cursor, 7);
    assert!(next_batch.tombstones.is_empty());
    assert_eq!(next_batch.local_docs.len(), 1);
    assert_eq!(next_batch.local_docs[0].doc.title, "Offline Draft");

    // Apply server ACK and verify zero Conflict Copy and 100% Synced state across restart!
    let pushed = &next_batch.local_docs[0];
    let outcome = build_single_upload_outcome(&acct, &pushed.notebook_id, &pushed.doc, 8);
    session.apply_sync_outcome(outcome).unwrap();
    assert_eq!(session.notebooks.len(), 2);
    assert!(
        !session
            .notebooks
            .iter()
            .any(|n| n.title.contains("Conflict Copy"))
    );
    assert_eq!(session.cloud_pending_changes_count(), 0);

    // Reopen from desktop_root -> automatically reopens cloud account from `custom_cloud_next`!
    drop(session);
    let reopened = Session::open_desktop_library(root);
    assert!(reopened.is_viewing_cloud());
    assert_eq!(reopened.library_dir(), Some(custom_cloud_next.as_path()));
    assert_eq!(reopened.notebooks.len(), 2);
    assert_eq!(reopened.last_server_cursor(), 8);
    assert_eq!(reopened.cloud_pending_changes_count(), 0);
}

#[test]
fn package_backup_export_and_import_work_across_custom_folder_and_saf_repository() {
    let guard = temp_dir("pkg_custom_and_saf");
    let root_a = guard.0.join("root_a");
    let custom_a = guard.0.join("CustomA");
    let root_b = guard.0.join("root_b");
    fs::create_dir_all(&custom_a).unwrap();

    // Account A uses a custom filesystem folder.
    let mut sess_a = Session::open_desktop_library(root_a);
    sess_a
        .execute(
            "profile.completeFirstAccess",
            &json!({ "nickname": "CustomFS" }),
        )
        .unwrap();
    sess_a
        .migrate_storage_location_sync(
            StorageLocation::CustomPath {
                path: custom_a.clone(),
            },
            DestinationConflictPolicy::FailIfPopulated,
        )
        .unwrap();
    sess_a
        .execute("library.folder.create", &json!({ "path": "Research" }))
        .unwrap();
    sess_a
        .execute(
            "notebook.create",
            &json!({ "title": "Quantum Notes", "folder_path": "Research" }),
        )
        .unwrap();
    sess_a
        .execute("notebook.create", &json!({ "title": "Trashed Sketch" }))
        .unwrap();
    let trash_idx = sess_a
        .notebooks
        .iter()
        .position(|n| n.title == "Trashed Sketch")
        .unwrap();
    sess_a
        .execute("notebook.delete", &json!({ "index": trash_idx }))
        .unwrap();
    sess_a
        .execute("theme.set", &json!({ "theme": "Dark" }))
        .unwrap();

    // Export complete `.pcraftpkg` backup from custom folder via PreparedPackageExport.
    let prepared_export = sess_a.prepare_package_export_payload();
    assert_eq!(prepared_export.active_notebook_count, 1);
    assert_eq!(prepared_export.trashed_notebook_count, 1);
    let pkg_bytes = prepared_export.encode_with_progress(|_, _, _| {}).unwrap();
    assert!(!pkg_bytes.is_empty());

    // Account B uses a mock Android SAF `LocalNotebookRepository` (`fs_path() == None`).
    let saf_uri = "content://com.android.externalstorage.documents/tree/primary%3ABackupTarget";
    let saf_repo = MockSafRepository::new(saf_uri, "BackupTarget");
    let saf_for_factory = saf_repo.clone();
    let factory: RepositoryFactory = Arc::new(move |loc| match loc {
        StorageLocation::CustomUri { uri, .. } if uri == saf_uri => {
            Ok(Arc::new(saf_for_factory.clone()))
        }
        other => Err(StorageError::InvalidLocation(format!(
            "unexpected {other:?}"
        ))),
    });

    let mut sess_b = Session::open_desktop_library_with_adapters(
        root_b.clone(),
        Duration::ZERO,
        None,
        Some(Arc::clone(&factory)),
    );
    sess_b
        .execute(
            "profile.completeFirstAccess",
            &json!({ "nickname": "AndroidSAF" }),
        )
        .unwrap();
    sess_b
        .migrate_storage_location_sync(
            StorageLocation::CustomUri {
                uri: saf_uri.to_string(),
                display_label: "BackupTarget".to_string(),
            },
            DestinationConflictPolicy::FailIfPopulated,
        )
        .unwrap();
    assert_eq!(sess_b.library_dir(), None);
    assert_eq!(
        sess_b.account_storage_summary().display_path,
        "BackupTarget"
    );

    // Import `.pcraftpkg` into the SAF-backed workspace and verify writes went through `LocalNotebookRepository`!
    let parsed_pkg = decode_package_bytes_for_import(&pkg_bytes).unwrap();
    let import_summary = sess_b.import_parsed_package(parsed_pkg).unwrap();
    assert_eq!(import_summary.imported_notebooks, 1);
    assert_eq!(import_summary.imported_trashed, 1);
    sess_b.flush_for_exit();

    assert!(
        saf_repo
            .file_names(RepositoryArea::Root)
            .iter()
            .any(|n| n.ends_with(".pcraft")),
        "imported notebook must be written through SAF repository"
    );
    assert!(
        saf_repo
            .file_names(RepositoryArea::Trash)
            .iter()
            .any(|n| n.ends_with(".pcraft")),
        "imported trash notebook must be written through SAF repository"
    );
    assert!(
        saf_repo
            .file_names(RepositoryArea::Root)
            .iter()
            .any(|n| n == "studio_prefs.json")
    );
    assert!(
        !saf_repo
            .file_names(RepositoryArea::Root)
            .iter()
            .any(|n| n == GLOBAL_SYNC_FILE),
        "secrets must never be written inside the SAF folder"
    );

    // Reopen Account B from `root_b` with the SAF factory and verify everything persisted cleanly,
    // AND can export a fresh `.pcraftpkg` right back out of the SAF repository!
    drop(sess_b);
    let mut reopened_b =
        Session::open_desktop_library_with_adapters(root_b, Duration::ZERO, None, Some(factory));
    assert!(
        reopened_b
            .notebooks
            .iter()
            .any(|n| n.title == "Quantum Notes")
    );
    assert!(
        reopened_b
            .trashed_notebooks
            .iter()
            .any(|t| t.doc.title == "Trashed Sketch")
    );
    assert_eq!(reopened_b.prefs.theme, UiTheme::Dark);
    assert!(
        reopened_b
            .prefs
            .library_folders
            .iter()
            .any(|f| f == "Research")
    );

    let re_exported = reopened_b
        .prepare_package_export_payload()
        .encode_with_progress(|_, _, _| {})
        .unwrap();
    let re_decoded = decode_package_bytes_for_import(&re_exported).unwrap();
    assert_eq!(re_decoded.notebooks.len(), 1);
    assert_eq!(re_decoded.notebooks[0].title, "Quantum Notes");
    assert_eq!(re_decoded.trashed_notebooks.len(), 1);
}

#[test]
fn saf_library_survives_home_return_backup_roundtrip_single_open_and_trash_rescan() {
    let guard = temp_dir("saf_home_backup_trash_rescan");
    let root = guard.0.join("root");
    let saf_repo = MockSafRepository::new(
        "content://com.android.externalstorage.documents/tree/primary%3ASafLibrary",
        "SafLibrary",
    );
    let repo_for_factory = saf_repo.clone();
    let factory: RepositoryFactory = Arc::new(move |loc: &StorageLocation| match loc {
        StorageLocation::CustomUri { .. } => Ok(Arc::new(repo_for_factory.clone())),
        other => Err(StorageError::InvalidLocation(format!("{other:?}"))),
    });

    let mut session = Session::open_desktop_library_with_adapters(
        root.clone(),
        Duration::ZERO,
        None,
        Some(factory.clone()),
    );
    session
        .execute(
            "profile.completeFirstAccess",
            &json!({ "nickname": "AndroidOwner" }),
        )
        .unwrap();
    let prepared = session
        .begin_storage_migration(
            saf_repo.location().clone(),
            DestinationConflictPolicy::FailIfPopulated,
        )
        .unwrap();
    let completed = prepared.execute(&mut |_| {}).unwrap();
    session.finish_storage_migration(completed);

    // 1) Create notebooks, export full backup, and run focus rescan.
    session
        .execute("notebook.create", &json!({ "title": "Linear Algebra" }))
        .unwrap();
    session
        .execute("notebook.create", &json!({ "title": "Organic Chem" }))
        .unwrap();
    session.save_library().unwrap();
    let full_backup = session.export_package_bytes().unwrap();
    assert_eq!(session.rescan_local_library().unwrap().removed, 0);
    assert!(
        session
            .notebooks
            .iter()
            .any(|n| n.title == "Linear Algebra")
    );
    assert!(session.notebooks.iter().any(|n| n.title == "Organic Chem"));

    // 2) Open an individual `.pcraft` notebook from backup -> immediate focus rescan -> save.
    let single_bytes = session.save_notebook_bytes().unwrap();
    session
        .load_notebook_bytes(&single_bytes, Some("FromBackup.pcraft"), false)
        .unwrap();
    assert_eq!(session.rescan_local_library().unwrap().removed, 0);
    session.sync_active_notebook_slot();
    session.save_library().unwrap();
    assert_eq!(session.rescan_local_library().unwrap().removed, 0);
    assert!(session.notebooks.len() >= 3);

    // 3) Move a notebook to Trash and restore it, verifying rescan keeps Root & Trash consistent.
    let trash_idx = session
        .notebooks
        .iter()
        .position(|n| n.title == "Organic Chem")
        .unwrap();
    session
        .execute("notebook.delete", &json!({ "index": trash_idx }))
        .unwrap();
    assert_eq!(session.rescan_local_library().unwrap().removed, 0);
    assert_eq!(session.trashed_notebooks.len(), 1);
    session
        .execute("notebook.restore", &json!({ "index": 0 }))
        .unwrap();
    assert_eq!(session.rescan_local_library().unwrap().removed, 0);
    assert!(session.notebooks.iter().any(|n| n.title == "Organic Chem"));

    // 4) Restore Full Backup into a fresh SAF profile -> immediate focus rescan -> reopen.
    let root_restore = guard.0.join("root_restore");
    let saf_restore = MockSafRepository::new(
        "content://com.android.externalstorage.documents/tree/primary%3ASafRestore",
        "SafRestore",
    );
    let restore_clone = saf_restore.clone();
    let restore_factory: RepositoryFactory = Arc::new(move |loc: &StorageLocation| match loc {
        StorageLocation::CustomUri { .. } => Ok(Arc::new(restore_clone.clone())),
        other => Err(StorageError::InvalidLocation(format!("{other:?}"))),
    });
    let mut restored = Session::open_desktop_library_with_adapters(
        root_restore.clone(),
        Duration::ZERO,
        None,
        Some(restore_factory.clone()),
    );
    restored
        .execute(
            "profile.completeFirstAccess",
            &json!({ "nickname": "RestoredUser" }),
        )
        .unwrap();
    let prep_r = restored
        .begin_storage_migration(
            saf_restore.location().clone(),
            DestinationConflictPolicy::FailIfPopulated,
        )
        .unwrap();
    let comp_r = prep_r.execute(&mut |_| {}).unwrap();
    restored.finish_storage_migration(comp_r);

    restored.import_package_bytes(&full_backup).unwrap();
    assert_eq!(restored.rescan_local_library().unwrap().removed, 0);
    assert!(
        restored
            .notebooks
            .iter()
            .any(|n| n.title == "Linear Algebra")
    );
    assert!(restored.notebooks.iter().any(|n| n.title == "Organic Chem"));

    restored.flush_for_exit();
    drop(restored);
    let reopened = Session::open_desktop_library_with_adapters(
        root_restore,
        Duration::ZERO,
        None,
        Some(restore_factory),
    );
    assert!(
        reopened
            .notebooks
            .iter()
            .any(|n| n.title == "Linear Algebra")
    );
    assert!(reopened.notebooks.iter().any(|n| n.title == "Organic Chem"));
}

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use papercraft_doc::{Document, UiTheme, UserStudioConfig};
use papercraft_format::save_document_bytes_fast;
use papercraft_sync::{
    AccountDirectoryManager, DestinationConflictPolicy, DestinationStatus, FileDiskStamp,
    FsNotebookRepository, GLOBAL_SYNC_FILE, GlobalSyncState, LocalNotebookRepository, LocalProfile,
    MigrationProgress, MigrationStage, OwnerId, RepositoryArea, RepositoryFileEntry,
    SYNC_MANIFEST_FILE, StorageError, StorageLocation, SyncManifest, execute_repository_migration,
    load_global_state, load_manifest_checked_from_repo, save_global_state, save_manifest_to_repo,
};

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
        "papercraft_sync_storage_{label}_{}_{nanos}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    TempDirGuard(dir)
}

fn make_doc(id: &str, title: &str) -> Document {
    let mut doc = Document {
        id: id.to_string(),
        title: title.to_string(),
        updated_at_ms: 10_000,
        created_at_ms: 9_000,
        ..Default::default()
    };
    doc.sync_active_to_pages();
    doc
}

struct FailingWriteRepo {
    inner: FsNotebookRepository,
    fail_on_write_number: usize,
    writes: AtomicUsize,
}

impl LocalNotebookRepository for FailingWriteRepo {
    fn location(&self) -> &StorageLocation {
        self.inner.location()
    }

    fn display_location(&self) -> String {
        self.inner.display_location()
    }

    fn fs_path(&self) -> Option<&Path> {
        self.inner.fs_path()
    }

    fn verify_writable(&self) -> Result<(), StorageError> {
        self.inner.verify_writable()
    }

    fn available_space_bytes(&self) -> Option<u64> {
        self.inner.available_space_bytes()
    }

    fn list_entries(&self, area: RepositoryArea) -> Result<Vec<RepositoryFileEntry>, StorageError> {
        self.inner.list_entries(area)
    }

    fn read_bytes(&self, area: RepositoryArea, name: &str) -> Result<Vec<u8>, StorageError> {
        self.inner.read_bytes(area, name)
    }

    fn write_bytes_atomic(
        &self,
        area: RepositoryArea,
        name: &str,
        bytes: &[u8],
    ) -> Result<FileDiskStamp, StorageError> {
        let n = self.writes.fetch_add(1, Ordering::SeqCst) + 1;
        if n == self.fail_on_write_number {
            return Err(StorageError::Io(format!(
                "simulated write failure on write #{n} ({name})"
            )));
        }
        self.inner.write_bytes_atomic(area, name, bytes)
    }

    fn remove_file(&self, area: RepositoryArea, name: &str) -> Result<(), StorageError> {
        self.inner.remove_file(area, name)
    }

    fn exists(&self, area: RepositoryArea, name: &str) -> bool {
        self.inner.exists(area, name)
    }

    fn rename_file(
        &self,
        from_area: RepositoryArea,
        from_name: &str,
        to_area: RepositoryArea,
        to_name: &str,
    ) -> Result<(), StorageError> {
        self.inner
            .rename_file(from_area, from_name, to_area, to_name)
    }
}

#[test]
fn multi_account_resolution_collision_guards_and_legacy_global_deserialization() {
    let guard = temp_dir("collision_guards");
    let root = guard.0.join("app_root");
    let custom_a = guard.0.join("custom_a");
    let nested_inside_a = custom_a.join("subdir");
    let parent_of_a = guard.0.clone();
    let custom_b = guard.0.join("custom_b");
    fs::create_dir_all(&root).unwrap();
    fs::create_dir_all(&nested_inside_a).unwrap();
    fs::create_dir_all(&custom_b).unwrap();

    // Legacy GlobalSyncState payload without `account_storage_bindings` deserializes cleanly.
    let legacy_json = r#"{
        "schema_version": 1,
        "server_url": "http://127.0.0.1:8787",
        "device_name": "Workstation",
        "client_id": "cid-1",
        "active_local_profile_id": "prof-a",
        "local_profiles": [
            {"local_profile_id": "prof-a", "nickname": "Alice", "created_at_ms": 1},
            {"local_profile_id": "prof-b", "nickname": "Bob", "created_at_ms": 2}
        ]
    }"#;
    let mut global: GlobalSyncState = serde_json::from_str(legacy_json).unwrap();
    assert!(global.account_storage_bindings.is_empty());

    let owner_a = OwnerId::LocalProfile("prof-a".to_string());
    let owner_b = OwnerId::LocalProfile("prof-b".to_string());
    let cloud_c = OwnerId::CloudUser("user-c".to_string());

    // Automatic default isolation per OwnerId.
    let def_a = AccountDirectoryManager::default_fs_dir(&root, &owner_a, None);
    let def_b = AccountDirectoryManager::default_fs_dir(&root, &owner_b, None);
    let def_c =
        AccountDirectoryManager::default_fs_dir(&root, &cloud_c, Some("http://127.0.0.1:8787"));
    assert_ne!(def_a, def_b);
    assert_ne!(def_a, def_c);
    assert_ne!(def_b, def_c);

    // Reject relative path and path inside desktop_root.
    assert!(
        AccountDirectoryManager::validate_target_location(
            &root,
            &global,
            &owner_a,
            None,
            &StorageLocation::CustomPath {
                path: PathBuf::from("relative/folder")
            }
        )
        .is_err()
    );
    assert!(
        AccountDirectoryManager::validate_target_location(
            &root,
            &global,
            &owner_a,
            None,
            &StorageLocation::CustomPath {
                path: root.join("inside_root")
            }
        )
        .is_err()
    );

    // Bind owner_a to custom_a.
    assert!(
        AccountDirectoryManager::validate_target_location(
            &root,
            &global,
            &owner_a,
            None,
            &StorageLocation::CustomPath {
                path: custom_a.clone()
            }
        )
        .is_ok()
    );
    global.set_storage_binding(
        owner_a.clone(),
        None,
        StorageLocation::CustomPath {
            path: custom_a.clone(),
        },
    );

    // Owner B cannot share custom_a, nest inside custom_a, or wrap custom_a as parent!
    for colliding in [&custom_a, &nested_inside_a, &parent_of_a] {
        let err = AccountDirectoryManager::validate_target_location(
            &root,
            &global,
            &owner_b,
            None,
            &StorageLocation::CustomPath {
                path: colliding.clone(),
            },
        )
        .unwrap_err();
        assert!(
            matches!(err, StorageError::Collision(_)),
            "expected Collision for {}, got {err:?}",
            colliding.display()
        );
    }

    // Owner B CAN choose independent custom_b.
    assert!(
        AccountDirectoryManager::validate_target_location(
            &root,
            &global,
            &owner_b,
            None,
            &StorageLocation::CustomPath {
                path: custom_b.clone()
            }
        )
        .is_ok()
    );

    // SAF URI overlap guard prevents two accounts from choosing same/nested SAF trees.
    global.set_storage_binding(
        owner_b.clone(),
        None,
        StorageLocation::CustomUri {
            uri: "content://com.android.externalstorage.documents/tree/primary%3ANotes".to_string(),
            display_label: "Notes".to_string(),
        },
    );
    assert!(
        AccountDirectoryManager::validate_target_location(
            &root,
            &global,
            &cloud_c,
            Some("http://127.0.0.1:8787"),
            &StorageLocation::CustomUri {
                uri: "content://com.android.externalstorage.documents/tree/primary%3ANotes%2FSub"
                    .to_string(),
                display_label: "Sub".to_string(),
            }
        )
        .is_err()
    );

    // Roundtrip persistence keeps secrets in `root/active_session.json` and never inside `custom_a`.
    save_global_state(&root, &global).unwrap();
    let reloaded = load_global_state(&root);
    assert_eq!(
        AccountDirectoryManager::configured_location(&reloaded, &owner_a, None),
        StorageLocation::CustomPath {
            path: custom_a.clone()
        }
    );
    assert!(root.join(GLOBAL_SYNC_FILE).is_file());
    assert!(!custom_a.join(GLOBAL_SYNC_FILE).exists());
}

fn seed_source_migration_fixture(src_dir: &Path, src_repo: &FsNotebookRepository, owner: &OwnerId) {
    let doc1 = make_doc("nb-1", "Linear Algebra");
    let doc2 = make_doc("nb-2", "Chemistry");
    let trash1 = make_doc("nb-trash", "Old Scratch");
    src_repo
        .write_bytes_atomic(
            RepositoryArea::Root,
            "nb_1.pcraft",
            &save_document_bytes_fast(&doc1).unwrap(),
        )
        .unwrap();
    src_repo
        .write_bytes_atomic(
            RepositoryArea::Root,
            "nb_2.pcraft",
            &save_document_bytes_fast(&doc2).unwrap(),
        )
        .unwrap();
    src_repo
        .write_bytes_atomic(
            RepositoryArea::Trash,
            "trash_1000_1.pcraft",
            &save_document_bytes_fast(&trash1).unwrap(),
        )
        .unwrap();
    let prefs = UserStudioConfig {
        theme: UiTheme::Dark,
        library_folders: vec!["Science".to_string()],
        ..Default::default()
    };
    src_repo
        .write_bytes_atomic(
            RepositoryArea::Root,
            "studio_prefs.json",
            serde_json::to_string(&prefs).unwrap().as_bytes(),
        )
        .unwrap();
    let mut manifest = SyncManifest {
        owner_id: Some(owner.clone()),
        server_url: Some("http://127.0.0.1:8787".to_string()),
        last_server_cursor: 42,
        ..Default::default()
    };
    manifest.bind_local_file("nb-1", "nb_1.pcraft");
    save_manifest_to_repo(src_repo, &manifest).unwrap();

    // Unrelated user file and stray secret file in source MUST NOT be copied or deleted.
    fs::write(src_dir.join("README.txt"), b"keep me").unwrap();
    fs::write(src_dir.join(GLOBAL_SYNC_FILE), b"{\"secret\":true}").unwrap();
}

#[test]
fn transactional_migration_copies_verifies_and_preserves_unrelated_files() {
    let guard = temp_dir("migration_happy");
    let src_dir = guard.0.join("src_folder");
    let dst_dir = guard.0.join("dst_folder");
    fs::create_dir_all(&src_dir).unwrap();
    fs::create_dir_all(&dst_dir).unwrap();

    let owner = OwnerId::CloudUser("user-1".to_string());
    let src_repo = FsNotebookRepository::new(src_dir.clone(), StorageLocation::Default);
    let dst_repo = FsNotebookRepository::new(
        dst_dir.clone(),
        StorageLocation::CustomPath {
            path: dst_dir.clone(),
        },
    );
    seed_source_migration_fixture(&src_dir, &src_repo, &owner);

    let mut progress_stages = Vec::new();
    let committed = Arc::new(Mutex::new(false));
    let committed_clone = Arc::clone(&committed);
    let outcome = execute_repository_migration(
        &src_repo,
        &dst_repo,
        DestinationConflictPolicy::FailIfPopulated,
        &owner,
        Some("http://127.0.0.1:8787"),
        move || {
            *committed_clone.lock().unwrap() = true;
            Ok(())
        },
        &mut |p: MigrationProgress| progress_stages.push(p.stage),
    )
    .unwrap();

    assert!(*committed.lock().unwrap());
    assert!(outcome.copied_files >= 5);
    assert!(progress_stages.contains(&MigrationStage::CopyingAndVerifying));
    assert!(progress_stages.contains(&MigrationStage::Committing));
    assert!(progress_stages.contains(&MigrationStage::ResumingSync));

    // Destination has notebooks, trash, prefs, manifest — and NO secret file or unrelated user file.
    assert!(dst_dir.join("nb_1.pcraft").is_file());
    assert!(dst_dir.join("nb_2.pcraft").is_file());
    assert!(dst_dir.join("trash").join("trash_1000_1.pcraft").is_file());
    assert!(dst_dir.join("studio_prefs.json").is_file());
    assert!(dst_dir.join(SYNC_MANIFEST_FILE).is_file());
    assert!(!dst_dir.join("README.txt").exists());
    assert!(!dst_dir.join(GLOBAL_SYNC_FILE).exists());

    // Source had PaperCraft files cleaned up while unrelated README.txt survived intact.
    assert!(!src_dir.join("nb_1.pcraft").exists());
    assert!(!src_dir.join("nb_2.pcraft").exists());
    assert!(src_dir.join("README.txt").is_file());

    // Manifest preserved exact cursor and owner.
    let loaded_manifest = match load_manifest_checked_from_repo(&dst_repo) {
        papercraft_sync::StoreLoadOutcome::Loaded(m) => m,
        other => panic!("expected loaded manifest, got {other:?}"),
    };
    assert_eq!(loaded_manifest.last_server_cursor, 42);
    assert_eq!(loaded_manifest.owner_id, Some(owner));
}

#[test]
fn migration_handles_populated_destination_and_merges_colliding_filenames() {
    let guard = temp_dir("migration_merge");
    let src_dir = guard.0.join("src_folder");
    let merge_dst_dir = guard.0.join("merge_dst");
    fs::create_dir_all(&src_dir).unwrap();
    fs::create_dir_all(&merge_dst_dir).unwrap();

    let owner = OwnerId::CloudUser("user-1".to_string());
    let src_repo = FsNotebookRepository::new(src_dir.clone(), StorageLocation::Default);
    seed_source_migration_fixture(&src_dir, &src_repo, &owner);

    // Destination inspection detects populated library.
    let status = AccountDirectoryManager::inspect_destination(&src_repo).unwrap();
    match status {
        DestinationStatus::Populated(info) => {
            assert_eq!(info.notebook_count, 2);
            assert_eq!(info.trash_count, 1);
            assert!(info.has_prefs);
            assert!(info.has_manifest);
        }
        DestinationStatus::Empty => panic!("expected populated destination"),
    }

    let merge_dst_repo = FsNotebookRepository::new(
        merge_dst_dir.clone(),
        StorageLocation::CustomPath {
            path: merge_dst_dir.clone(),
        },
    );
    let existing_doc = make_doc("nb-existing", "Existing Book");
    merge_dst_repo
        .write_bytes_atomic(
            RepositoryArea::Root,
            "nb_1.pcraft",
            &save_document_bytes_fast(&existing_doc).unwrap(),
        )
        .unwrap();

    // FailIfPopulated rejects populated target.
    let rejected = execute_repository_migration(
        &src_repo,
        &merge_dst_repo,
        DestinationConflictPolicy::FailIfPopulated,
        &owner,
        Some("http://127.0.0.1:8787"),
        || Ok(()),
        &mut |_| {},
    );
    assert!(matches!(rejected, Err(StorageError::Collision(_))));

    // Merge succeeds and renames colliding source filename without overwriting existing_doc.
    let merge_out = execute_repository_migration(
        &src_repo,
        &merge_dst_repo,
        DestinationConflictPolicy::Merge,
        &owner,
        Some("http://127.0.0.1:8787"),
        || Ok(()),
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(merge_out.renamed_duplicate_files, 1);
    assert!(merge_out.filename_remaps.contains_key("nb_1.pcraft"));
    let root_pcraft_count = merge_dst_repo
        .list_entries(RepositoryArea::Root)
        .unwrap()
        .into_iter()
        .filter(|e| e.name.ends_with(".pcraft"))
        .count();
    assert_eq!(root_pcraft_count, 3);
}

#[test]
fn simulated_io_and_commit_failures_roll_back_cleanly_preserving_source_and_existing_dest() {
    let guard = temp_dir("rollback");
    let src_dir = guard.0.join("src");
    let dst_dir = guard.0.join("dst");
    fs::create_dir_all(&src_dir).unwrap();
    fs::create_dir_all(&dst_dir).unwrap();

    let owner = OwnerId::LocalProfile("prof-rb".to_string());
    let src_repo = FsNotebookRepository::new(src_dir.clone(), StorageLocation::Default);
    let d1 = make_doc("rb-1", "First");
    let d2 = make_doc("rb-2", "Second");
    src_repo
        .write_bytes_atomic(
            RepositoryArea::Root,
            "nb_a.pcraft",
            &save_document_bytes_fast(&d1).unwrap(),
        )
        .unwrap();
    src_repo
        .write_bytes_atomic(
            RepositoryArea::Root,
            "nb_b.pcraft",
            &save_document_bytes_fast(&d2).unwrap(),
        )
        .unwrap();

    // Seed an existing prefs file at destination to verify rollback restores overwritten backups too.
    let orig_dst_prefs = br#"{"theme":"Light","library_folders":["KeepExisting"]}"#;
    fs::write(dst_dir.join("studio_prefs.json"), orig_dst_prefs).unwrap();

    // 1) Simulated mid-transfer write error on write #2.
    let failing_dst = FailingWriteRepo {
        inner: FsNotebookRepository::new(
            dst_dir.clone(),
            StorageLocation::CustomPath {
                path: dst_dir.clone(),
            },
        ),
        fail_on_write_number: 2,
        writes: AtomicUsize::new(0),
    };
    let commit_called = Arc::new(AtomicUsize::new(0));
    let commit_called_c = Arc::clone(&commit_called);
    let err = execute_repository_migration(
        &src_repo,
        &failing_dst,
        DestinationConflictPolicy::Merge,
        &owner,
        None,
        move || {
            commit_called_c.fetch_add(1, Ordering::SeqCst);
            Ok(())
        },
        &mut |_| {},
    )
    .unwrap_err();
    assert!(err.to_string().contains("simulated write failure"));
    assert_eq!(commit_called.load(Ordering::SeqCst), 0);
    // Source intact and partial destination writes rolled back!
    assert!(src_dir.join("nb_a.pcraft").is_file());
    assert!(src_dir.join("nb_b.pcraft").is_file());
    assert!(!dst_dir.join("nb_a.pcraft").exists());
    assert!(!dst_dir.join("nb_b.pcraft").exists());
    assert_eq!(
        fs::read(dst_dir.join("studio_prefs.json")).unwrap(),
        orig_dst_prefs
    );

    // 2) Simulated commit failure after all copies succeed -> full rollback of destination!
    let clean_dst = FsNotebookRepository::new(
        dst_dir.clone(),
        StorageLocation::CustomPath {
            path: dst_dir.clone(),
        },
    );
    let commit_err = execute_repository_migration(
        &src_repo,
        &clean_dst,
        DestinationConflictPolicy::Merge,
        &owner,
        None,
        || {
            Err(StorageError::Io(
                "simulated atomic pointer commit error".to_string(),
            ))
        },
        &mut |_| {},
    )
    .unwrap_err();
    assert!(
        commit_err
            .to_string()
            .contains("simulated atomic pointer commit error")
    );
    assert!(src_dir.join("nb_a.pcraft").is_file());
    assert!(src_dir.join("nb_b.pcraft").is_file());
    assert!(!dst_dir.join("nb_a.pcraft").exists());
    assert!(!dst_dir.join("nb_b.pcraft").exists());
    assert_eq!(
        fs::read(dst_dir.join("studio_prefs.json")).unwrap(),
        orig_dst_prefs
    );

    // 3) Insufficient space fails before writing anything.
    let tiny_dst = FsNotebookRepository::new(
        dst_dir.clone(),
        StorageLocation::CustomPath {
            path: dst_dir.clone(),
        },
    )
    .with_disk_space_probe(Some(Arc::new(|_| Some(128))));
    let space_err = execute_repository_migration(
        &src_repo,
        &tiny_dst,
        DestinationConflictPolicy::Merge,
        &owner,
        None,
        || Ok(()),
        &mut |_| {},
    )
    .unwrap_err();
    assert!(matches!(space_err, StorageError::InsufficientSpace { .. }));

    // Keep unused imports referenced cleanly.
    let _ = HashMap::<String, String>::new();
    let _ = LocalProfile {
        local_profile_id: "p".to_string(),
        nickname: "P".to_string(),
        created_at_ms: 0,
        last_used_at_ms: 0,
    };
}

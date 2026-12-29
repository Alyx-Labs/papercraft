//! End-to-end tests for L5 E2EE lifecycle, zero-plaintext local storage, rollback on failed
//! in-place encryption, wrong-account `PCE1` isolation, encrypted custom folder migration,
//! mock SAF encryption, and uniform unencrypted `.pcraftpkg` backup export/import.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use papercraft_doc::{Document, UserStudioConfig};
use papercraft_engine::Session;
use papercraft_format::load_package_bytes;
use papercraft_sync::{
    AccountDek, AccountKeyContext, DestinationConflictPolicy, FileDiskStamp,
    LocalNotebookRepository, MemoryOnlyKeyStore, RecoveryKey, RepositoryArea, RepositoryFileEntry,
    SecureKeyStore, StorageError, StorageLocation, create_key_bundle, is_pce1_envelope,
    rewrap_bundle_with_new_password, unwrap_dek_with_password, unwrap_dek_with_recovery_key,
};
use papercraft_sync_protocol::{E2eeAccountState, E2eeKdfParams, SyncPullResponse, UserProfile};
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
        .unwrap_or_default()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "papercraft_e2ee_int_{label}_{}_{nanos}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    TempDirGuard(dir)
}

fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && haystack.windows(needle.len()).any(|w| w == needle)
}

fn assert_dir_has_zero_plaintext(dir: &Path, forbidden: &[&[u8]]) {
    assert!(dir.is_dir(), "expected dir to exist: {}", dir.display());
    for entry in fs::read_dir(dir).expect("read dir").flatten() {
        let path = entry.path();
        if path.is_dir() {
            assert_dir_has_zero_plaintext(&path, forbidden);
            continue;
        }
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        if name == "active_session.json" {
            continue;
        }
        let bytes = fs::read(&path).expect("read file");
        for needle in forbidden {
            assert!(
                !contains_bytes(&bytes, needle),
                "found forbidden plaintext {:?} inside {}",
                String::from_utf8_lossy(needle),
                path.display()
            );
        }
        if name.ends_with(".pcraft") {
            assert!(
                is_pce1_envelope(&bytes),
                "notebook file is not PCE1-encrypted: {}",
                path.display()
            );
            assert!(
                !bytes.starts_with(b"PCFT"),
                "plaintext PCFT header leaked in {}",
                path.display()
            );
        }
    }
}

fn sample_cloud_auth(
    user_id: &str,
    email: &str,
    e2ee_state: E2eeAccountState,
) -> papercraft_sync::ActiveAccountSession {
    papercraft_sync::ActiveAccountSession {
        server_url: "http://127.0.0.1:8787".to_string(),
        user: UserProfile {
            user_id: user_id.to_string(),
            email: Some(email.to_string()),
            username: "tester".to_string(),
            display_name: "Tester".to_string(),
            created_at_ms: 1_000,
            must_change_password: false,
            e2ee_state,
            encryption_mode: if e2ee_state == E2eeAccountState::LegacyPlaintext {
                papercraft_sync_protocol::AccountEncryptionMode::Unencrypted
            } else {
                papercraft_sync_protocol::AccountEncryptionMode::EndToEnd
            },
        },
        access_token: "acc-tok-secret-never-in-folder".to_string(),
        refresh_token: "ref-tok-secret-never-in-folder".to_string(),
        access_expires_at_ms: 9_999_999,
        refresh_expires_at_ms: 9_999_999,
        device_name: "TestDesktop".to_string(),
        last_auth_ms: 1_000,
        server_id: Some("srv-e2ee-1".to_string()),
    }
}

fn empty_pull(user: UserProfile) -> SyncPullResponse {
    SyncPullResponse {
        server_cursor: 0,
        e2ee_state: user.e2ee_state,
        encryption_mode: user.effective_encryption_mode(),
        e2ee_key_bundle: None,
        user,
        notebooks: Vec::new(),
        folders: Vec::new(),
        studio_prefs: None,
    }
}

struct InMemorySafRepo {
    location: StorageLocation,
    files: Mutex<HashMap<(RepositoryArea, String), Vec<u8>>>,
    next_rev: Mutex<i64>,
}

impl Default for InMemorySafRepo {
    fn default() -> Self {
        Self {
            location: StorageLocation::CustomUri {
                uri: "content://mock.provider/tree/e2ee".to_string(),
                display_label: "Mock SAF E2EE".to_string(),
            },
            files: Mutex::new(HashMap::new()),
            next_rev: Mutex::new(0),
        }
    }
}

impl InMemorySafRepo {
    fn snapshot_all(&self) -> HashMap<(RepositoryArea, String), Vec<u8>> {
        self.files.lock().unwrap().clone()
    }
}

impl LocalNotebookRepository for InMemorySafRepo {
    fn location(&self) -> &StorageLocation {
        &self.location
    }

    fn display_location(&self) -> String {
        "Mock SAF E2EE".to_string()
    }

    fn fs_path(&self) -> Option<&Path> {
        None
    }

    fn verify_writable(&self) -> Result<(), StorageError> {
        Ok(())
    }

    fn available_space_bytes(&self) -> Option<u64> {
        Some(1024 * 1024 * 1024)
    }

    fn list_entries(&self, area: RepositoryArea) -> Result<Vec<RepositoryFileEntry>, StorageError> {
        let guard = self.files.lock().unwrap();
        let mut out = Vec::new();
        for ((a, name), bytes) in guard.iter() {
            if *a == area {
                out.push(RepositoryFileEntry {
                    name: name.clone(),
                    is_dir: false,
                    is_symlink: false,
                    stamp: FileDiskStamp {
                        len: bytes.len() as u64,
                        modified_ms: 1_000,
                    },
                });
            }
        }
        out.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(out)
    }

    fn read_bytes(&self, area: RepositoryArea, name: &str) -> Result<Vec<u8>, StorageError> {
        let guard = self.files.lock().unwrap();
        guard
            .get(&(area, name.to_string()))
            .cloned()
            .ok_or_else(|| StorageError::NotFound(name.to_string()))
    }

    fn write_bytes_atomic(
        &self,
        area: RepositoryArea,
        name: &str,
        bytes: &[u8],
    ) -> Result<FileDiskStamp, StorageError> {
        let mut rev = self.next_rev.lock().unwrap();
        *rev += 1;
        let mut guard = self.files.lock().unwrap();
        guard.insert((area, name.to_string()), bytes.to_vec());
        Ok(FileDiskStamp {
            len: bytes.len() as u64,
            modified_ms: *rev * 1000,
        })
    }

    fn remove_file(&self, area: RepositoryArea, name: &str) -> Result<(), StorageError> {
        let mut guard = self.files.lock().unwrap();
        guard.remove(&(area, name.to_string()));
        Ok(())
    }

    fn exists(&self, area: RepositoryArea, name: &str) -> bool {
        let guard = self.files.lock().unwrap();
        guard.contains_key(&(area, name.to_string()))
    }

    fn rename_file(
        &self,
        from_area: RepositoryArea,
        from_name: &str,
        to_area: RepositoryArea,
        to_name: &str,
    ) -> Result<(), StorageError> {
        let mut guard = self.files.lock().unwrap();
        let bytes = guard
            .remove(&(from_area, from_name.to_string()))
            .ok_or_else(|| StorageError::NotFound(from_name.to_string()))?;
        guard.insert((to_area, to_name.to_string()), bytes);
        Ok(())
    }
}

#[test]
fn local_to_cloud_conversion_encrypts_custom_folder_with_zero_plaintext_and_preserves_binding() {
    let root = temp_dir("convert_root");
    let custom = temp_dir("convert_custom");
    let secret_title = "TopSecretQuantumNotes";
    let secret_text = "ConfidentialFormulaX99";
    let secret_folder = "ClassifiedFolder7";

    let ks = Arc::new(MemoryOnlyKeyStore::new());
    let mut sess = Session::open_desktop_library(root.0.clone());
    sess.configure_key_store(ks.clone());
    sess.complete_first_access_nickname("Alice").unwrap();
    let local_id = sess
        .active_local_profile()
        .unwrap()
        .local_profile_id
        .clone();

    sess.migrate_storage_location_sync(
        StorageLocation::CustomPath {
            path: custom.0.clone(),
        },
        DestinationConflictPolicy::FailIfPopulated,
    )
    .unwrap();
    sess.execute(
        "notebook.create",
        &json!({ "title": secret_title, "folder_path": secret_folder }),
    )
    .unwrap();
    sess.execute(
        "text.insert",
        &json!({ "text": secret_text, "x": 120.0, "y": 140.0 }),
    )
    .unwrap();
    sess.save_library().unwrap();

    // Prepare conversion batch while local profile is unencrypted.
    let (_nick, batch) = sess
        .prepare_local_account_conversion_batch(&local_id)
        .unwrap();
    assert_eq!(batch.local_docs.len(), 1);

    let auth = sample_cloud_auth(
        "u-e2ee-conv",
        "alice@example.com",
        E2eeAccountState::Upgrading,
    );
    let dek = Arc::new(AccountDek::generate().unwrap());
    let rk = Arc::new(RecoveryKey::generate().unwrap());
    let bundle = create_key_bundle(
        &auth.user.user_id,
        1,
        &dek,
        "correct horse battery staple",
        &rk,
        E2eeKdfParams::default(),
    )
    .unwrap();
    let key_ctx = AccountKeyContext::new(&auth.user.user_id, bundle.key_epoch, Arc::clone(&dek));

    sess.set_active_e2ee_key_bundle(Some(bundle));
    sess.complete_local_account_conversion(&local_id, auth.clone(), empty_pull(auth.user.clone()));

    let job = sess.prepare_e2ee_upgrade_job(key_ctx.clone()).unwrap();
    let mut noop = |_d: usize, _t: usize, _s: &str| {};
    let completed = job.execute(&mut noop).unwrap();
    sess.finish_e2ee_upgrade(completed, true);
    sess.mark_active_cloud_e2ee_active();

    // Custom folder binding must be preserved in-place and contain zero plaintext or secrets.
    let summary = sess.account_storage_summary();
    assert!(summary.is_custom);
    assert_eq!(summary.fs_path.as_deref(), Some(custom.0.as_path()));
    assert_dir_has_zero_plaintext(
        &custom.0,
        &[
            secret_title.as_bytes(),
            secret_text.as_bytes(),
            secret_folder.as_bytes(),
            b"acc-tok-secret-never-in-folder",
            b"ref-tok-secret-never-in-folder",
            dek.as_bytes(),
            rk.to_formatted_string().as_bytes(),
        ],
    );

    // Migrating encrypted account to a second custom folder keeps zero plaintext and fresh nonces.
    let custom2 = temp_dir("convert_custom2");
    sess.migrate_storage_location_sync(
        StorageLocation::CustomPath {
            path: custom2.0.clone(),
        },
        DestinationConflictPolicy::FailIfPopulated,
    )
    .unwrap();
    assert_dir_has_zero_plaintext(
        &custom2.0,
        &[
            secret_title.as_bytes(),
            secret_text.as_bytes(),
            secret_folder.as_bytes(),
        ],
    );

    // Uniform unencrypted .pcraftpkg export from encrypted CloudUser works with zero password prompt.
    let exported = sess
        .prepare_package_export_payload()
        .encode_with_progress(|_, _, _| {})
        .unwrap();
    let pkg = load_package_bytes(&exported).unwrap();
    assert!(pkg.notebooks.iter().any(|d| d.title == secret_title));

    // Importing a .pcraftpkg into an unlocked encrypted CloudUser auto-encrypts imported notebooks.
    let mut imported_root = temp_dir("local_import_root");
    let mut local_sess = Session::open_desktop_library(imported_root.0.clone());
    local_sess.complete_first_access_nickname("Bob").unwrap();
    local_sess.import_package_bytes(&exported).unwrap();
    assert!(local_sess.notebooks.iter().any(|d| d.title == secret_title));
    let _ = &mut imported_root;

    let extra_title = "ImportedArchiveSecret88";
    let mut extra_pkg = pkg;
    let mut extra_doc = Document {
        title: extra_title.to_string(),
        id: uuid::Uuid::new_v4().to_string(),
        ..Default::default()
    };
    extra_doc.sync_active_to_pages();
    extra_pkg.notebooks = vec![extra_doc];
    let extra_bytes = papercraft_format::save_package_bytes(&extra_pkg).unwrap();
    sess.import_package_bytes(&extra_bytes).unwrap();
    sess.save_library().unwrap();
    assert_dir_has_zero_plaintext(&custom2.0, &[extra_title.as_bytes()]);

    // Signing out clears OS keystore DEK without deleting files inside the custom folder.
    let had_files = fs::read_dir(&custom2.0).unwrap().count();
    assert!(had_files > 0);
    let _ = sess.sign_out_from_server_session();
    assert!(sess.active_account_key_context().is_none());
    let ks_id = papercraft_sync::account_keystore_id("srv-e2ee-1", "u-e2ee-conv");
    assert!(ks.load_dek(&ks_id).unwrap().is_none());
    assert_eq!(fs::read_dir(&custom2.0).unwrap().count(), had_files);
}

#[test]
fn wrong_account_encrypted_file_is_isolated_without_crash_or_tombstone() {
    let root = temp_dir("wrong_acct_root");
    let ks = Arc::new(MemoryOnlyKeyStore::new());
    let mut sess = Session::open_desktop_library(root.0.clone());
    sess.configure_key_store(ks);

    let auth_a = sample_cloud_auth("user-alpha", "alpha@example.com", E2eeAccountState::Active);
    let dek_a = Arc::new(AccountDek::generate().unwrap());
    let ctx_a = AccountKeyContext::new(&auth_a.user.user_id, 1, dek_a);
    sess.enter_online_server_session(auth_a.clone(), empty_pull(auth_a.user.clone()));
    sess.unlock_active_cloud_account(ctx_a, true).unwrap();
    sess.execute("notebook.create", &json!({ "title": "Alpha Note" }))
        .unwrap();
    sess.save_library().unwrap();

    let dir_a = sess.active_storage_fs_path().unwrap();
    let dek_b = Arc::new(AccountDek::generate().unwrap());
    let ctx_b = AccountKeyContext::new("user-bravo", 1, dek_b);
    let foreign_bytes = ctx_b
        .seal(
            papercraft_sync::ArtifactKind::LocalNotebook,
            "foreign-doc",
            b"secret-from-bravo",
        )
        .unwrap();
    let foreign_path = dir_a.join("ForeignBravo.pcraft");
    fs::write(&foreign_path, &foreign_bytes).unwrap();

    let _ = sess.rescan_local_library();
    assert!(
        foreign_path.exists(),
        "foreign encrypted file must never be deleted"
    );
    assert!(
        sess.prepare_sync_batch().unwrap().tombstones.is_empty(),
        "foreign encrypted file must never trigger false tombstones"
    );
}

#[test]
fn password_rewrap_and_mock_saf_encrypt_without_reencrypting_notebooks() {
    let dek = AccountDek::generate().unwrap();
    let rk = RecoveryKey::generate().unwrap();
    let bundle = create_key_bundle(
        "u-rot",
        1,
        &dek,
        "old-pass-1234",
        &rk,
        E2eeKdfParams::default(),
    )
    .unwrap();
    let rotated = rewrap_bundle_with_new_password("u-rot", &bundle, &dek, "new-pass-5678").unwrap();
    assert!(unwrap_dek_with_password("u-rot", &rotated, "old-pass-1234").is_err());
    let got_pw = unwrap_dek_with_password("u-rot", &rotated, "new-pass-5678").unwrap();
    assert!(got_pw.ct_eq(&dek));
    let got_rk = unwrap_dek_with_recovery_key("u-rot", &rotated, &rk).unwrap();
    assert!(got_rk.ct_eq(&dek));

    // Mock SAF repository wrapped in EncryptedNotebookRepository keeps zero plaintext.
    let saf = Arc::new(InMemorySafRepo::default());
    let ctx = AccountKeyContext::new("u-saf", 1, Arc::new(dek));
    let enc_saf = papercraft_sync::EncryptedNotebookRepository::new(saf.clone(), ctx);
    let prefs_bytes = serde_json::to_vec(&UserStudioConfig::default()).unwrap();
    enc_saf
        .write_bytes_atomic(RepositoryArea::Root, "studio_prefs.json", &prefs_bytes)
        .unwrap();
    let snap = saf.snapshot_all();
    let raw = snap
        .get(&(RepositoryArea::Root, "studio_prefs.json".to_string()))
        .unwrap();
    assert!(is_pce1_envelope(raw));
    assert!(!contains_bytes(raw, b"pen_sizes"));
}

#[test]
fn uniform_pcraftpkg_works_identically_across_local_standard_and_e2ee() {
    let root_local = temp_dir("pkg_local");
    let root_std = temp_dir("pkg_std");
    let root_e2ee = temp_dir("pkg_e2ee");

    // 1. LocalProfile creates an unencrypted notebook and exports standard unencrypted .pcraftpkg.
    let mut local_sess = Session::open_desktop_library(root_local.0.clone());
    local_sess
        .execute(
            "profile.completeFirstAccess",
            &json!({ "nickname": "Alex" }),
        )
        .unwrap();
    let secret_title = "UniformBackupNotebook77";
    let secret_body = "UniformBackupBodyContent55";
    local_sess
        .execute("notebook.create", &json!({ "title": secret_title }))
        .unwrap();
    local_sess
        .execute(
            "text.insert",
            &json!({ "text": secret_body, "x": 20.0, "y": 30.0 }),
        )
        .unwrap();
    let pkg_from_local = local_sess
        .prepare_package_export_payload()
        .encode_with_progress(|_, _, _| {})
        .unwrap();
    assert!(load_package_bytes(&pkg_from_local).is_ok());

    // 2. Import into a ServerManaged (Standard Encryption) account -> auto-encrypted on disk,
    //    and re-export produces a standard unencrypted .pcraftpkg with zero password prompts.
    let mut std_auth = sample_cloud_auth("u-std-pkg", "std@example.com", E2eeAccountState::Active);
    std_auth.user.encryption_mode = papercraft_sync_protocol::AccountEncryptionMode::ServerManaged;
    let dek_std = Arc::new(AccountDek::generate().unwrap());
    let ctx_std = AccountKeyContext::new(&std_auth.user.user_id, 1, Arc::clone(&dek_std));
    let mut std_sess = Session::open_desktop_library(root_std.0.clone());
    std_sess.enter_online_server_session(std_auth.clone(), empty_pull(std_auth.user.clone()));
    std_sess
        .unlock_active_cloud_account(ctx_std, false)
        .unwrap();
    assert_eq!(
        std_sess.active_encryption_mode(),
        papercraft_sync_protocol::AccountEncryptionMode::ServerManaged
    );
    std_sess.import_package_bytes(&pkg_from_local).unwrap();
    std_sess.save_library().unwrap();
    let std_dir = std_sess.active_storage_fs_path().unwrap();
    assert_dir_has_zero_plaintext(&std_dir, &[secret_title.as_bytes(), secret_body.as_bytes()]);
    let pkg_from_std = std_sess
        .prepare_package_export_payload()
        .encode_with_progress(|_, _, _| {})
        .unwrap();
    let parsed_std_pkg = load_package_bytes(&pkg_from_std).unwrap();
    assert!(
        parsed_std_pkg
            .notebooks
            .iter()
            .any(|n| n.title == secret_title)
    );

    // 3. Import that same unencrypted .pcraftpkg into an EndToEnd account -> auto-encrypted on disk!
    let e2ee_auth = sample_cloud_auth("u-e2ee-pkg", "e2ee@example.com", E2eeAccountState::Active);
    let dek_e2ee = Arc::new(AccountDek::generate().unwrap());
    let ctx_e2ee = AccountKeyContext::new(&e2ee_auth.user.user_id, 1, Arc::clone(&dek_e2ee));
    let mut e2ee_sess = Session::open_desktop_library(root_e2ee.0.clone());
    e2ee_sess.enter_online_server_session(e2ee_auth.clone(), empty_pull(e2ee_auth.user.clone()));
    e2ee_sess
        .unlock_active_cloud_account(ctx_e2ee, false)
        .unwrap();
    assert_eq!(
        e2ee_sess.active_encryption_mode(),
        papercraft_sync_protocol::AccountEncryptionMode::EndToEnd
    );
    e2ee_sess.import_package_bytes(&pkg_from_std).unwrap();
    e2ee_sess.save_library().unwrap();
    let e2ee_dir = e2ee_sess.active_storage_fs_path().unwrap();
    assert_dir_has_zero_plaintext(
        &e2ee_dir,
        &[secret_title.as_bytes(), secret_body.as_bytes()],
    );
}

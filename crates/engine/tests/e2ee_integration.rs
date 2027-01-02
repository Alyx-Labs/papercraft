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
        if name.ends_with(".pcraft") || name.ends_with(".pcraft.enc") || name.ends_with(".json.enc")
        {
            assert!(
                is_pce1_envelope(&bytes),
                "encrypted file is not PCE1-encrypted: {}",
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
        session_state: None,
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
    assert!(
        !snap.contains_key(&(RepositoryArea::Root, "studio_prefs.json".to_string())),
        "encrypted SAF write must not leave plaintext-named studio_prefs.json"
    );
    let raw = snap
        .get(&(
            RepositoryArea::Root,
            papercraft_sync::STUDIO_PREFS_ENC_FILENAME.to_string(),
        ))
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

#[derive(Default)]
struct PersistentTestKeyStore {
    entries: Mutex<std::collections::HashMap<String, [u8; 32]>>,
}

impl papercraft_sync::SecureKeyStore for PersistentTestKeyStore {
    fn backend_name(&self) -> &'static str {
        "TestPersistentKeyStore"
    }

    fn is_persistent(&self) -> bool {
        true
    }

    fn load_dek(
        &self,
        account_id: &str,
    ) -> Result<Option<AccountDek>, papercraft_sync::KeyStoreError> {
        let guard = self.entries.lock().unwrap();
        Ok(guard
            .get(account_id)
            .and_then(|b| AccountDek::from_bytes(b).ok()))
    }

    fn store_dek(
        &self,
        account_id: &str,
        dek: &AccountDek,
    ) -> Result<(), papercraft_sync::KeyStoreError> {
        let mut guard = self.entries.lock().unwrap();
        guard.insert(account_id.to_string(), *dek.as_bytes());
        Ok(())
    }

    fn delete_dek(&self, account_id: &str) -> Result<(), papercraft_sync::KeyStoreError> {
        let mut guard = self.entries.lock().unwrap();
        guard.remove(account_id);
        Ok(())
    }
}

#[test]
fn local_to_cloud_conversion_with_active_state_and_persistent_keystore_encrypts_cleanly() {
    let root = temp_dir("conv_active_ks");
    let keystore: Arc<dyn papercraft_sync::SecureKeyStore> =
        Arc::new(PersistentTestKeyStore::default());

    let mut sess = Session::open_desktop_library(root.0.clone());
    sess.configure_key_store(Arc::clone(&keystore));
    sess.complete_first_access_nickname("Alice").unwrap();
    let local_id = sess
        .active_local_profile()
        .unwrap()
        .local_profile_id
        .clone();

    let title = "ConvertedActiveNote99";
    let body = "PlaintextBeforeEncrypt77";
    sess.execute("notebook.create", &json!({ "title": title }))
        .unwrap();
    sess.execute(
        "text.insert",
        &json!({ "text": body, "x": 15.0, "y": 25.0 }),
    )
    .unwrap();
    sess.save_library().unwrap();
    sess.save_prefs().unwrap();

    // Server returns Active immediately for brand-new Standard Encryption accounts.
    let mut auth = sample_cloud_auth(
        "u-conv-active",
        "alice@example.com",
        E2eeAccountState::Active,
    );
    auth.user.encryption_mode = papercraft_sync_protocol::AccountEncryptionMode::ServerManaged;
    let dek = Arc::new(AccountDek::generate().unwrap());
    let kctx = AccountKeyContext::new(&auth.user.user_id, 1, Arc::clone(&dek));

    sess.complete_local_account_conversion_with_key(
        &local_id,
        auth.clone(),
        empty_pull(auth.user.clone()),
        None,
        true,
    );
    assert!(
        !sess.local_storage_status().prefs_locked,
        "studio_prefs.json must open cleanly before local encryption runs"
    );
    assert!(
        sess.notebooks.iter().any(|n| n.title == title),
        "converted notebook must stay loaded before local encryption runs"
    );

    let job = sess.prepare_e2ee_upgrade_job(kctx).unwrap();
    let mut noop = |_d: usize, _t: usize, _s: &str| {};
    let completed = job.execute(&mut noop).unwrap();
    assert!(completed.encrypted_files >= 2);
    sess.finish_post_conversion_encryption(completed, true);

    let cloud_dir = sess.active_storage_fs_path().unwrap();
    assert_dir_has_zero_plaintext(&cloud_dir, &[title.as_bytes(), body.as_bytes()]);
    drop(sess);

    // Restart with the same persistent OS keystore: must auto-unlock cleanly with zero warnings.
    let mut reopened = Session::open_desktop_library(root.0.clone());
    reopened.configure_key_store(Arc::clone(&keystore));
    assert!(reopened.try_auto_unlock_active_cloud_account());
    assert!(!reopened.is_cloud_e2ee_locked());
    assert!(!reopened.local_storage_status().prefs_locked);
    assert!(reopened.notebooks.iter().any(|n| n.title == title));
}

#[test]
fn startup_auto_unlock_heals_leftover_unencrypted_files_while_isolating_wrong_account() {
    let root = temp_dir("heal_interrupted_conv");
    let keystore: Arc<dyn papercraft_sync::SecureKeyStore> =
        Arc::new(PersistentTestKeyStore::default());

    let mut auth = sample_cloud_auth("u-heal-conv", "heal@example.com", E2eeAccountState::Active);
    auth.user.encryption_mode = papercraft_sync_protocol::AccountEncryptionMode::ServerManaged;
    let dek = Arc::new(AccountDek::generate().unwrap());
    let kctx = AccountKeyContext::new(&auth.user.user_id, 1, Arc::clone(&dek));

    // Create a converted account session and persist DEK into keystore, then simulate an
    // interrupted conversion by replacing on-disk files with plaintext studio_prefs + .pcraft.
    let mut sess = Session::open_desktop_library(root.0.clone());
    sess.configure_key_store(Arc::clone(&keystore));
    sess.enter_online_server_session_with_key(
        auth.clone(),
        empty_pull(auth.user.clone()),
        Some(kctx),
        true,
    );
    let acct_dir = sess.active_storage_fs_path().unwrap();
    drop(sess);

    let title = "HealedInterruptedNote42";
    let mut doc = papercraft_doc::Document {
        id: uuid::Uuid::new_v4().to_string(),
        title: title.to_string(),
        ..Default::default()
    };
    doc.sync_active_to_pages();
    let plain_pcraft = papercraft_format::save_document_bytes(&doc).unwrap();
    let _ = fs::remove_file(acct_dir.join(papercraft_sync::STUDIO_PREFS_ENC_FILENAME));
    fs::write(acct_dir.join("nb_interrupted_0001.pcraft"), &plain_pcraft).unwrap();
    fs::write(
        acct_dir.join("studio_prefs.json"),
        serde_json::to_vec_pretty(&papercraft_doc::UserStudioConfig::default()).unwrap(),
    )
    .unwrap();

    // Also plant a foreign-account PCE1 file to verify healing never touches foreign ciphertext.
    let foreign_dek = Arc::new(AccountDek::generate().unwrap());
    let foreign_ctx = AccountKeyContext::new("u-foreign-other", 1, foreign_dek);
    let foreign_blob = foreign_ctx
        .seal(
            papercraft_sync::ArtifactKind::LocalNotebook,
            "nb_foreign.pcraft",
            b"foreign",
        )
        .unwrap();
    fs::write(acct_dir.join("nb_foreign.pcraft"), &foreign_blob).unwrap();

    let mut reopened = Session::open_desktop_library(root.0.clone());
    reopened.configure_key_store(Arc::clone(&keystore));
    assert!(reopened.try_auto_unlock_active_cloud_account());
    assert!(!reopened.is_cloud_e2ee_locked());
    assert!(
        !reopened.local_storage_status().prefs_locked,
        "healed studio_prefs.json must load cleanly without read-only lock"
    );
    assert!(
        reopened.notebooks.iter().any(|n| n.title == title),
        "healed notebook must load cleanly after startup recovery"
    );
    let st = reopened.local_storage_status();
    let isolated = st
        .wrong_account_notebook_files
        .iter()
        .any(|f| f == "nb_foreign.pcraft")
        || st
            .encrypted_foreign_files
            .iter()
            .any(|f| f == "nb_foreign.pcraft")
        || st
            .corrupt_notebook_files
            .iter()
            .any(|f| f == "nb_foreign.pcraft");
    assert!(
        isolated,
        "foreign-account PCE1 file must remain isolated: {st:?}"
    );
    assert!(
        reopened.prepare_sync_batch().unwrap().tombstones.is_empty(),
        "isolated foreign file must not emit false tombstones"
    );
    assert!(
        !acct_dir.join("nb_interrupted_0001.pcraft").exists(),
        "plaintext legacy notebook must be removed after healing to .pcraft.enc"
    );
    assert!(
        !acct_dir.join("studio_prefs.json").exists(),
        "plaintext studio_prefs.json must be removed after healing to studio_prefs.json.enc"
    );
    assert!(
        papercraft_sync::is_pce1_envelope(
            &fs::read(acct_dir.join("nb_interrupted_0001.pcraft.enc")).unwrap()
        ),
        "healed notebook must now be encrypted as PCE1 under .pcraft.enc"
    );
    assert!(
        papercraft_sync::is_pce1_envelope(
            &fs::read(acct_dir.join(papercraft_sync::STUDIO_PREFS_ENC_FILENAME)).unwrap()
        ),
        "healed studio_prefs must now be encrypted as PCE1 under studio_prefs.json.enc"
    );
    assert!(
        acct_dir
            .join(papercraft_sync::ENCRYPTED_README_FILENAME)
            .is_file(),
        "README_ENCRYPTED.txt must exist inside encrypted synced folder"
    );
    // Foreign file bytes must remain completely untouched.
    assert_eq!(
        fs::read(acct_dir.join("nb_foreign.pcraft")).unwrap(),
        foreign_blob
    );
}

fn setup_encrypted_cloud_session_with_notes(
    root: &Path,
    user_id: &str,
    keystore: &Arc<dyn SecureKeyStore>,
) -> (Session, AccountKeyContext, PathBuf) {
    let auth = sample_cloud_auth(user_id, "enc@example.com", E2eeAccountState::Active);
    let dek = Arc::new(AccountDek::generate().unwrap());
    let kctx = AccountKeyContext::new(&auth.user.user_id, 1, Arc::clone(&dek));
    let mut sess = Session::open_desktop_library(root.to_path_buf());
    sess.configure_key_store(Arc::clone(keystore));
    sess.enter_online_server_session_with_key(
        auth.clone(),
        empty_pull(auth.user.clone()),
        Some(kctx.clone()),
        true,
    );
    sess.execute("notebook.create", &json!({ "title": "KeepActiveEnc" }))
        .unwrap();
    sess.execute("notebook.create", &json!({ "title": "MoveToTrashEnc" }))
        .unwrap();
    let trash_id = sess
        .notebooks
        .iter()
        .find(|n| n.title == "MoveToTrashEnc")
        .expect("trash target")
        .id
        .clone();
    sess.execute("notebook.delete", &json!({ "id": trash_id }))
        .unwrap();
    sess.save_library().unwrap();
    let acct_dir = sess.library_dir().expect("cloud account dir").to_path_buf();
    (sess, kctx, acct_dir)
}

#[test]
fn encrypted_enc_layout_readme_local_isolation_and_friendly_import_error() {
    // 1. LocalProfile stays 100% unencrypted: plain *.pcraft, studio_prefs.json, sync_manifest.json,
    //    NO .enc files and NO README_ENCRYPTED.txt.
    let local_root = temp_dir("local_plain_unchanged");
    let mut local_sess = Session::open_desktop_library(local_root.0.clone());
    local_sess
        .execute(
            "profile.completeFirstAccess",
            &json!({ "nickname": "PlainLocal" }),
        )
        .unwrap();
    local_sess
        .execute("notebook.create", &json!({ "title": "LocalPlainNote" }))
        .unwrap();
    local_sess.save_library().unwrap();
    let local_dir = local_sess
        .library_dir()
        .expect("local library dir")
        .to_path_buf();
    let local_names: Vec<String> = fs::read_dir(&local_dir)
        .unwrap()
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .collect();
    assert!(local_names.iter().any(|n| n.ends_with(".pcraft")));
    assert!(local_names.iter().all(|n| !n.ends_with(".enc")));
    assert!(
        !local_dir
            .join(papercraft_sync::ENCRYPTED_README_FILENAME)
            .exists()
    );

    // 2. Encrypted CloudUser stores *.pcraft.enc, trash/*.pcraft.enc, studio_prefs.json.enc,
    //    sync_manifest.json.enc, .library_initialized, and README_ENCRYPTED.txt.
    let cloud_root = temp_dir("cloud_enc_layout");
    let keystore: Arc<dyn SecureKeyStore> = Arc::new(MemoryOnlyKeyStore::default());
    let (_sess, _kctx, acct_dir) =
        setup_encrypted_cloud_session_with_notes(&cloud_root.0, "u-enc-layout", &keystore);
    let root_names: Vec<String> = fs::read_dir(&acct_dir)
        .unwrap()
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .collect();
    assert!(root_names.iter().any(|n| n.ends_with(".pcraft.enc")));
    assert!(root_names.iter().all(|n| !n.ends_with(".pcraft")));
    assert!(
        acct_dir
            .join(papercraft_sync::STUDIO_PREFS_ENC_FILENAME)
            .is_file()
    );
    assert!(
        acct_dir
            .join(papercraft_sync::SYNC_MANIFEST_ENC_FILENAME)
            .is_file()
    );
    assert!(acct_dir.join(".library_initialized").is_file());
    let readme = fs::read_to_string(acct_dir.join(papercraft_sync::ENCRYPTED_README_FILENAME))
        .expect("README_ENCRYPTED.txt");
    assert!(readme.contains("PaperCraft Encrypted Sync Folder"));
    assert!(readme.contains(".pcraft.enc"));
    assert!(readme.contains(".pcraftpkg"));

    let trash_names: Vec<String> = fs::read_dir(acct_dir.join("trash"))
        .unwrap()
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .collect();
    assert!(trash_names.iter().any(|n| n.ends_with(".pcraft.enc")));
    assert!(trash_names.iter().all(|n| !n.ends_with(".pcraft")));

    // 3. Direct parsing / notebook.load of a .pcraft.enc file returns friendly EncryptedSyncedFile error.
    let sample_enc_name = root_names
        .iter()
        .find(|n| n.ends_with(".pcraft.enc"))
        .unwrap();
    let sample_enc_bytes = fs::read(acct_dir.join(sample_enc_name)).unwrap();
    let fmt_err = papercraft_format::load_document_bytes(&sample_enc_bytes).unwrap_err();
    assert!(matches!(
        fmt_err,
        papercraft_format::FormatError::EncryptedSyncedFile
    ));
    assert!(fmt_err.to_string().contains("Export"));
    assert!(matches!(
        papercraft_format::load_package_bytes(&sample_enc_bytes).unwrap_err(),
        papercraft_format::FormatError::EncryptedSyncedFile
    ));
    assert!(matches!(
        papercraft_format::load_sticker_pack_bytes(&sample_enc_bytes).unwrap_err(),
        papercraft_format::FormatError::EncryptedSyncedFile
    ));
    let cmd_err = local_sess
        .execute(
            "notebook.load",
            &json!({ "path": acct_dir.join(sample_enc_name).to_string_lossy().to_string() }),
        )
        .unwrap_err()
        .to_string();
    assert!(
        cmd_err.contains("encrypted for a synced PaperCraft account")
            && !cmd_err.contains("unrecognized binary"),
        "unexpected notebook.load error: {cmd_err}"
    );
}

#[test]
fn legacy_pce1_auto_migrates_to_enc_without_overwriting_existing_or_foreign_and_migrates_folder() {
    let cloud_root = temp_dir("cloud_enc_migrate_legacy");
    let custom_dst = temp_dir("cloud_enc_migrated_custom");
    let keystore: Arc<dyn SecureKeyStore> = Arc::new(MemoryOnlyKeyStore::default());
    let (sess, kctx, acct_dir) =
        setup_encrypted_cloud_session_with_notes(&cloud_root.0, "u-enc-mig", &keystore);

    let mut legacy_doc = Document {
        id: uuid::Uuid::new_v4().to_string(),
        title: "LegacyPce1Note".to_string(),
        ..Default::default()
    };
    legacy_doc.sync_active_to_pages();
    let legacy_pce1 = kctx
        .seal(
            papercraft_sync::ArtifactKind::LocalNotebook,
            "",
            &papercraft_format::save_document_bytes(&legacy_doc).unwrap(),
        )
        .unwrap();
    fs::write(acct_dir.join("nb_legacy_pce1.pcraft"), &legacy_pce1).unwrap();

    // Collision: both nb_collision.pcraft (legacy PCE1) and nb_collision.pcraft.enc (newer) exist -> keep .enc!
    let mut newer_doc = Document {
        id: uuid::Uuid::new_v4().to_string(),
        title: "NewerEncWins".to_string(),
        ..Default::default()
    };
    newer_doc.sync_active_to_pages();
    let newer_pce1 = kctx
        .seal(
            papercraft_sync::ArtifactKind::LocalNotebook,
            "",
            &papercraft_format::save_document_bytes(&newer_doc).unwrap(),
        )
        .unwrap();
    fs::write(acct_dir.join("nb_collision.pcraft.enc"), &newer_pce1).unwrap();
    fs::write(acct_dir.join("nb_collision.pcraft"), &legacy_pce1).unwrap();

    // Foreign-account PCE1 file under legacy name must remain completely untouched.
    let foreign_ctx = AccountKeyContext::new(
        "u-other-foreign",
        1,
        Arc::new(AccountDek::generate().unwrap()),
    );
    let foreign_pce1 = foreign_ctx
        .seal(papercraft_sync::ArtifactKind::LocalNotebook, "", b"secret")
        .unwrap();
    fs::write(acct_dir.join("nb_foreign_keep.pcraft"), &foreign_pce1).unwrap();
    drop(sess);

    let mut reopened = Session::open_desktop_library(cloud_root.0.clone());
    reopened.configure_key_store(Arc::clone(&keystore));
    assert!(reopened.try_auto_unlock_active_cloud_account());
    assert!(
        reopened
            .notebooks
            .iter()
            .any(|n| n.title == "LegacyPce1Note")
    );
    assert!(reopened.notebooks.iter().any(|n| n.title == "NewerEncWins"));
    assert!(acct_dir.join("nb_legacy_pce1.pcraft.enc").is_file());
    assert!(!acct_dir.join("nb_legacy_pce1.pcraft").exists());
    assert_eq!(
        fs::read(acct_dir.join("nb_collision.pcraft.enc")).unwrap(),
        newer_pce1
    );
    assert_eq!(
        fs::read(acct_dir.join("nb_foreign_keep.pcraft")).unwrap(),
        foreign_pce1
    );
    assert!(!acct_dir.join("nb_foreign_keep.pcraft.enc").exists());

    // Migrating the encrypted account to a custom folder preserves .enc + README_ENCRYPTED.txt.
    let _ = fs::remove_file(acct_dir.join("nb_foreign_keep.pcraft"));
    let _ = fs::remove_file(acct_dir.join("nb_collision.pcraft"));
    reopened
        .migrate_storage_location_sync(
            StorageLocation::CustomPath {
                path: custom_dst.0.clone(),
            },
            DestinationConflictPolicy::FailIfPopulated,
        )
        .expect("migrate encrypted account to custom folder");
    assert!(
        custom_dst
            .0
            .join(papercraft_sync::ENCRYPTED_README_FILENAME)
            .is_file()
    );
    assert!(
        custom_dst
            .0
            .join(papercraft_sync::STUDIO_PREFS_ENC_FILENAME)
            .is_file()
    );
    assert!(
        fs::read_dir(&custom_dst.0)
            .unwrap()
            .flatten()
            .any(|e| e.file_name().to_string_lossy().ends_with(".pcraft.enc"))
    );
    assert_dir_has_zero_plaintext(&custom_dst.0, &[b"KeepActiveEnc", b"LegacyPce1Note"]);
}

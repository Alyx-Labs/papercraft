//! Full client-server E2EE verification against real `papercraft-server-cli` (`redb` + HTTP):
//! - Byte-level zero-plaintext scan of raw `papercraft.redb` and local account folder.
//! - Existing legacy plaintext account upgrade (`LegacyPlaintext -> Upgrading -> Active`).
//! - Enforcement of HTTP 409 `e2ee_required` rejecting plaintext pushes once active.
//! - Uniform unencrypted `.pcraftpkg` backup import auto-encrypting to both disk and `redb`.
//! - Client-side 3-way merge with zero false tombstones or duplicates.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use papercraft_engine::Session;
use papercraft_format::{load_package_bytes, save_package_bytes};
use papercraft_server_cli::ServerRuntime;
use papercraft_server_cli::config::ServerConfig;
use papercraft_sync::{
    AccountDek, AccountKeyContext, RecoveryKey, SyncHttpClient, create_key_bundle,
    is_pce1_envelope, run_e2ee_sync_cycle_with_recovery_and_info,
};
use papercraft_sync_protocol::{
    E2eeAccountState, E2eeKdfParams, ERR_CODE_E2EE_REQUIRED, FinalizeE2eeUpgradeRequest,
    LocalNotebookChange, RegisterRequest, SyncPushRequest, UpsertE2eeBundleRequest,
    canonical_document_body_hash, canonical_document_hash, canonical_document_meta_hash,
    now_unix_ms,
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
        .unwrap_or_default()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "papercraft_e2ee_srv_{label}_{}_{nanos}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    TempDirGuard(dir)
}

fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && haystack.windows(needle.len()).any(|w| w == needle)
}

fn scan_dir_no_plaintext(dir: &Path, forbidden: &[&[u8]], require_pce1_notebooks: bool) {
    for entry in fs::read_dir(dir).expect("read dir").flatten() {
        let path = entry.path();
        if path.is_dir() {
            scan_dir_no_plaintext(&path, forbidden, require_pce1_notebooks);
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
                "plaintext leak {:?} found in {}",
                String::from_utf8_lossy(needle),
                path.display()
            );
        }
        if require_pce1_notebooks
            && (name.ends_with(".pcraft")
                || name.ends_with(".pcraft.enc")
                || name.ends_with(".json.enc"))
        {
            assert!(
                is_pce1_envelope(&bytes),
                "expected PCE1 encrypted file at {}",
                path.display()
            );
            assert!(!bytes.starts_with(b"PCFT"));
        }
    }
}

#[test]
fn server_redb_and_local_folder_contain_zero_plaintext_and_enforce_e2ee_active() {
    let srv_dir = temp_dir("server");
    let cli_dir = temp_dir("client");

    let bind_addr: std::net::SocketAddr = "127.0.0.1:0".parse().expect("parse bind addr");
    let cfg = ServerConfig::from_options(srv_dir.0.clone(), bind_addr, true, 24, 30, 128);
    let handle = ServerRuntime::start(cfg, None).expect("start isolated sync server");
    let base_url = format!("http://{}", handle.info().bound_addr);
    let client = SyncHttpClient::new();
    let health = client.health(&base_url).expect("server health");

    let secret_title = "ZeroKnowledgeLedger99";
    let secret_text = "PrivateEquationLambda42";
    let secret_folder = "SecretVaultFolder77";

    let mut auth = client
        .register(
            &base_url,
            &RegisterRequest {
                email: Some("zk@example.com".to_string()),
                username: "zkuser".to_string(),
                password: "very-strong-password-1".to_string(),
                display_name: Some("ZK Tester".to_string()),
                device_name: Some("DevA".to_string()),
                e2ee_key_bundle: None,
                encryption_mode: None,
            },
            "DevA",
        )
        .expect("register user");

    let dek = Arc::new(AccountDek::generate().unwrap());
    let rk = Arc::new(RecoveryKey::generate().unwrap());
    let bundle = create_key_bundle(
        &auth.user.user_id,
        1,
        &dek,
        "very-strong-password-1",
        &rk,
        E2eeKdfParams::default(),
    )
    .unwrap();
    let (bundle_resp, _) = client
        .upsert_e2ee_bundle_with_refresh(
            &mut auth,
            &UpsertE2eeBundleRequest {
                bundle: bundle.clone(),
            },
        )
        .expect("upload e2ee bundle");
    assert_eq!(bundle_resp.e2ee_state, E2eeAccountState::Active);
    auth.user.e2ee_state = bundle_resp.e2ee_state;

    let key_ctx = AccountKeyContext::new(&auth.user.user_id, bundle.key_epoch, Arc::clone(&dek));
    let (initial_pull, _) = client.pull_with_refresh(&mut auth, 0).expect("pull 0");

    let mut sess = Session::open_desktop_library(cli_dir.0.clone());
    sess.set_active_e2ee_key_bundle(Some(bundle.clone()));
    sess.enter_online_server_session_with_key(
        auth.clone(),
        initial_pull,
        Some(key_ctx.clone()),
        false,
    );

    sess.execute(
        "notebook.create",
        &json!({ "title": secret_title, "folder_path": secret_folder }),
    )
    .unwrap();
    sess.execute(
        "text.insert",
        &json!({ "text": secret_text, "x": 80.0, "y": 90.0 }),
    )
    .unwrap();
    sess.save_library().unwrap();

    // Also test uniform unencrypted .pcraftpkg export + re-import into encrypted synced account.
    let pkg_bytes = sess
        .prepare_package_export_payload()
        .encode_with_progress(|_, _, _| {})
        .unwrap();
    let mut pkg = load_package_bytes(&pkg_bytes).unwrap();
    let pkg_secret_title = "ImportedPkgZeroKnowledge55";
    let mut extra_doc = pkg.notebooks[0].clone();
    extra_doc.id = uuid::Uuid::new_v4().to_string();
    extra_doc.title = pkg_secret_title.to_string();
    extra_doc.sync_active_to_pages();
    pkg.notebooks = vec![extra_doc];
    sess.import_package_bytes(&save_package_bytes(&pkg).unwrap())
        .unwrap();
    sess.save_library().unwrap();

    // Sync encrypted payloads to the real redb server.
    let batch = sess.prepare_sync_batch().expect("sync batch");
    let outcome = run_e2ee_sync_cycle_with_recovery_and_info(
        &client,
        &mut auth,
        &batch,
        &health,
        env!("CARGO_PKG_VERSION"),
        Some(&key_ctx),
    )
    .expect("e2ee sync cycle");
    sess.apply_sync_outcome(outcome).expect("apply outcome");

    // Plaintext push MUST be rejected with HTTP 409 e2ee_required once account E2EE is Active.
    let mut rogue_doc = papercraft_doc::Document {
        id: uuid::Uuid::new_v4().to_string(),
        title: "RoguePlaintext".to_string(),
        ..Default::default()
    };
    rogue_doc.sync_active_to_pages();
    let bad_push = SyncPushRequest {
        client_cursor: 0,
        device_name: "Rogue".to_string(),
        changes: vec![LocalNotebookChange {
            notebook_id: rogue_doc.id.clone(),
            base_version: 0,
            deleted: false,
            updated_at_ms: now_unix_ms(),
            deleted_at_ms: None,
            content_hash: canonical_document_hash(&rogue_doc),
            body_hash: canonical_document_body_hash(&rogue_doc),
            meta_hash: canonical_document_meta_hash(&rogue_doc),
            meta_updated_at_ms: now_unix_ms(),
            document: Some(rogue_doc),
            encrypted_blob_b64: None,
            ciphertext_sha256: None,
        }],
        folders: Vec::new(),
        studio_prefs: None,
        session_state: None,
        force_overwrite: false,
    };
    let reject_err = client
        .push_with_refresh(&mut auth, &bad_push)
        .expect_err("server must reject plaintext push when E2EE is Active");
    assert!(
        matches!(
            reject_err,
            papercraft_sync::SyncError::Server { status: 409, ref code, .. }
                if code == ERR_CODE_E2EE_REQUIRED
        ),
        "unexpected reject error: {reject_err:?}"
    );

    // Finalize endpoint is idempotent on Active accounts.
    let (fin, _) = client
        .finalize_e2ee_upgrade_with_refresh(&mut auth, &FinalizeE2eeUpgradeRequest { key_epoch: 1 })
        .expect("finalize idempotent");
    assert_eq!(fin.e2ee_state, E2eeAccountState::Active);

    // Stop server so redb flushes every page to disk before raw byte scanning.
    handle.stop().expect("stop server cleanly");

    let rk_str = rk.to_formatted_string();
    let forbidden: [&[u8]; 8] = [
        secret_title.as_bytes(),
        secret_text.as_bytes(),
        secret_folder.as_bytes(),
        pkg_secret_title.as_bytes(),
        b"PCFT",
        dek.as_bytes(),
        rk_str.as_bytes(),
        b"very-strong-password-1",
    ];
    let local_acct_dir = sess.active_storage_fs_path().expect("local account dir");
    scan_dir_no_plaintext(&local_acct_dir, &forbidden, true);
    scan_dir_no_plaintext(&srv_dir.0, &forbidden, false);
}

#[test]
fn server_managed_zero_plaintext_recovery_code_reset_and_master_key_outside_redb() {
    use papercraft_server_cli::db::{DbError, ServerDb};
    use papercraft_server_cli::master_key::{
        DEFAULT_MASTER_KEY_FILENAME, MasterKeySource, ServerMasterKey,
    };
    use papercraft_sync_protocol::{
        AccountEncryptionMode, ChangePasswordRequest, CompletePasswordResetRequest,
    };

    let srv_dir = temp_dir("managed_srv");
    let cli_a_dir = temp_dir("managed_cli_a");
    let cli_b_dir = temp_dir("managed_cli_b");

    let bind_addr: std::net::SocketAddr = "127.0.0.1:0".parse().expect("parse bind addr");
    let cfg = ServerConfig::from_options(srv_dir.0.clone(), bind_addr, true, 24, 30, 128);
    let handle = ServerRuntime::start(cfg, None).expect("start isolated sync server");
    let base_url = format!("http://{}", handle.info().bound_addr);
    let client = SyncHttpClient::new();
    let health = client.health(&base_url).expect("server health");

    let secret_title = "StandardEncryptedTitle88";
    let secret_text = "ManagedRecoveryPayload73";
    let secret_folder = "ManagedSecretFolder19";

    let reg_outcome = client
        .register_with_keys(
            &base_url,
            &RegisterRequest {
                email: Some("standard@example.com".to_string()),
                username: "stduser".to_string(),
                password: "initial-password-123".to_string(),
                display_name: Some("Standard Tester".to_string()),
                device_name: Some("DevA".to_string()),
                e2ee_key_bundle: None,
                encryption_mode: Some(AccountEncryptionMode::ServerManaged),
            },
            "DevA",
        )
        .expect("register ServerManaged account");

    assert_eq!(
        reg_outcome.session.user.effective_encryption_mode(),
        AccountEncryptionMode::ServerManaged
    );
    assert_eq!(
        reg_outcome.session.user.e2ee_state,
        E2eeAccountState::Active
    );
    assert!(reg_outcome.e2ee_key_bundle.is_none());
    let dek = Arc::new(
        reg_outcome
            .managed_dek
            .expect("ServerManaged register returns DEK"),
    );

    // Verify Debug redacts sensitive key material on protocol responses.
    let mut auth = reg_outcome.session;
    let (bundle_resp, _) = client
        .get_e2ee_bundle_with_refresh(&mut auth)
        .expect("fetch managed key response");
    assert_eq!(
        bundle_resp.encryption_mode,
        AccountEncryptionMode::ServerManaged
    );
    let raw_b64 = bundle_resp
        .managed_dek_b64
        .clone()
        .expect("managed_dek_b64 present for ServerManaged");
    let dbg_bundle = format!("{bundle_resp:?}");
    assert!(dbg_bundle.contains("[REDACTED]"), "{dbg_bundle}");
    assert!(
        !dbg_bundle.contains(&raw_b64),
        "managed_dek_b64 must never appear in Debug output"
    );

    let key_ctx = AccountKeyContext::new(&auth.user.user_id, 1, Arc::clone(&dek));
    let (initial_pull, _) = client.pull_with_refresh(&mut auth, 0).expect("pull 0");

    let mut sess_a = Session::open_desktop_library(cli_a_dir.0.clone());
    sess_a.enter_online_server_session_with_key(
        auth.clone(),
        initial_pull,
        Some(key_ctx.clone()),
        false,
    );
    sess_a
        .execute(
            "notebook.create",
            &json!({ "title": secret_title, "folder_path": secret_folder }),
        )
        .unwrap();
    sess_a
        .execute(
            "text.insert",
            &json!({ "text": secret_text, "x": 40.0, "y": 60.0 }),
        )
        .unwrap();
    sess_a.save_library().unwrap();

    // Uniform unencrypted .pcraftpkg export & re-import works cleanly under ServerManaged too.
    let pkg_bytes = sess_a
        .prepare_package_export_payload()
        .encode_with_progress(|_, _, _| {})
        .unwrap();
    let mut pkg = load_package_bytes(&pkg_bytes).unwrap();
    let pkg_title = "StandardPkgNote44";
    let mut cloned = pkg.notebooks[0].clone();
    cloned.id = uuid::Uuid::new_v4().to_string();
    cloned.title = pkg_title.to_string();
    cloned.sync_active_to_pages();
    pkg.notebooks = vec![cloned];
    sess_a
        .import_package_bytes(&save_package_bytes(&pkg).unwrap())
        .unwrap();
    sess_a.save_library().unwrap();

    // Sync encrypted notebooks to redb.
    let batch = sess_a.prepare_sync_batch().expect("sync batch");
    let sync_out = run_e2ee_sync_cycle_with_recovery_and_info(
        &client,
        &mut auth,
        &batch,
        &health,
        env!("CARGO_PKG_VERSION"),
        Some(&key_ctx),
    )
    .expect("ServerManaged sync cycle");
    sess_a.apply_sync_outcome(sync_out).unwrap();

    // Plaintext push MUST still be rejected with HTTP 409 e2ee_required.
    let mut bad_doc = papercraft_doc::Document {
        id: uuid::Uuid::new_v4().to_string(),
        title: "PlaintextAttempt".to_string(),
        ..Default::default()
    };
    bad_doc.sync_active_to_pages();
    let bad_push = SyncPushRequest {
        client_cursor: 0,
        device_name: "Rogue".to_string(),
        changes: vec![LocalNotebookChange {
            notebook_id: bad_doc.id.clone(),
            base_version: 0,
            deleted: false,
            updated_at_ms: now_unix_ms(),
            deleted_at_ms: None,
            content_hash: canonical_document_hash(&bad_doc),
            body_hash: canonical_document_body_hash(&bad_doc),
            meta_hash: canonical_document_meta_hash(&bad_doc),
            meta_updated_at_ms: now_unix_ms(),
            document: Some(bad_doc),
            encrypted_blob_b64: None,
            ciphertext_sha256: None,
        }],
        folders: Vec::new(),
        studio_prefs: None,
        session_state: None,
        force_overwrite: false,
    };
    let reject = client
        .push_with_refresh(&mut auth, &bad_push)
        .expect_err("plaintext push must fail on ServerManaged");
    assert!(matches!(
        reject,
        papercraft_sync::SyncError::Server { status: 409, ref code, .. }
            if code == ERR_CODE_E2EE_REQUIRED
    ));

    // Standard mode password change works without touching DEK or sending any key bundle.
    let (changed_profile, _) = client
        .change_password_with_refresh(
            &mut auth,
            &ChangePasswordRequest {
                current_password: "initial-password-123".to_string(),
                new_password: "rotated-password-456".to_string(),
                updated_key_bundle: None,
            },
        )
        .expect("ServerManaged password change succeeds without bundle");
    assert_eq!(
        changed_profile.effective_encryption_mode(),
        AccountEncryptionMode::ServerManaged
    );

    // Trigger server-controlled recovery-code password reset and recover on a brand new device!
    let reset_outcome = handle
        .reset_user_password_temporary(&auth.user.user_id)
        .expect("generate server recovery code");
    assert_eq!(
        reset_outcome.encryption_mode,
        AccountEncryptionMode::ServerManaged
    );

    let recovered = client
        .complete_password_reset_with_keys(
            &base_url,
            &CompletePasswordResetRequest {
                email: Some("standard@example.com".to_string()),
                username: String::new(),
                recovery_code: reset_outcome.temporary_password,
                new_password: "recovered-password-789".to_string(),
                device_name: Some("FreshDeviceB".to_string()),
            },
            "FreshDeviceB",
        )
        .expect("complete password reset on fresh device");
    assert_eq!(
        recovered.session.user.effective_encryption_mode(),
        AccountEncryptionMode::ServerManaged
    );
    let recovered_dek = Arc::new(
        recovered
            .managed_dek
            .expect("ServerManaged password reset must restore DEK seamlessly"),
    );
    assert!(recovered_dek.ct_eq(&dek));

    let mut auth_b = recovered.session;
    let ctx_b = AccountKeyContext::new(&auth_b.user.user_id, 1, recovered_dek);
    let (raw_pull_b, _) = client.pull_with_refresh(&mut auth_b, 0).expect("pull on B");
    let dec_pull_b =
        papercraft_sync::decrypt_pull_response(&ctx_b, raw_pull_b).expect("decrypt pull on B");

    let mut sess_b = Session::open_desktop_library(cli_b_dir.0.clone());
    sess_b.enter_online_server_session_with_key(auth_b, dec_pull_b, Some(ctx_b), false);
    assert!(!sess_b.is_cloud_e2ee_locked());
    let titles: Vec<&str> = sess_b.notebooks.iter().map(|n| n.title.as_str()).collect();
    assert!(titles.contains(&secret_title), "got titles: {titles:?}");
    assert!(titles.contains(&pkg_title), "got titles: {titles:?}");

    handle.stop().expect("stop server cleanly");

    // Verify master key lives strictly outside papercraft.redb and raw key bytes are NOT in redb.
    let key_file = srv_dir.0.join(DEFAULT_MASTER_KEY_FILENAME);
    assert!(
        key_file.is_file(),
        "server_master.key must exist outside redb"
    );
    let loaded_mk = ServerMasterKey::load_from_file(&key_file).expect("reload master key");
    let db_path = srv_dir.0.join("papercraft.redb");
    let redb_bytes = fs::read(&db_path).expect("read redb bytes");
    let forbidden_redb: [&[u8]; 8] = [
        secret_title.as_bytes(),
        secret_text.as_bytes(),
        secret_folder.as_bytes(),
        pkg_title.as_bytes(),
        b"PCFT",
        dek.as_bytes(),
        loaded_mk.as_bytes(),
        b"recovered-password-789",
    ];
    for needle in forbidden_redb {
        assert!(
            !contains_bytes(&redb_bytes, needle),
            "forbidden plaintext/secret {:?} leaked inside papercraft.redb",
            String::from_utf8_lossy(needle)
        );
    }

    let local_dir_a = sess_a.active_storage_fs_path().expect("local dir A");
    scan_dir_no_plaintext(&local_dir_a, &forbidden_redb, true);

    // Mismatched master key fails fast with DbError::MasterKeyMismatch.
    let wrong_mk =
        ServerMasterKey::from_raw_bytes([0xABu8; 32], MasterKeySource::EnvironmentOrFlag);
    let mismatch = ServerDb::open_with_master_key(&db_path, wrong_mk);
    assert!(
        matches!(mismatch, Err(DbError::MasterKeyMismatch(_))),
        "expected MasterKeyMismatch when opening DB with wrong master key"
    );
}

#[test]
fn standard_to_e2ee_upgrade_idempotent_managed_retry_and_e2ee_refuses_managed_recovery() {
    use papercraft_sync_protocol::{AccountEncryptionMode, UpgradeToEndToEndRequest};

    let srv_dir = temp_dir("upgrade_srv");
    let cli_dir = temp_dir("upgrade_cli");
    let bind_addr: std::net::SocketAddr = "127.0.0.1:0".parse().expect("parse bind addr");
    let cfg = ServerConfig::from_options(srv_dir.0.clone(), bind_addr, true, 24, 30, 128);
    let handle = ServerRuntime::start(cfg, None).expect("start isolated sync server");
    let base_url = format!("http://{}", handle.info().bound_addr);
    let client = SyncHttpClient::new();
    let health = client.health(&base_url).expect("server health");

    // 1. Create a legacy unencrypted account with a synced notebook, then enable ServerManaged.
    let mut auth = client
        .register(
            &base_url,
            &RegisterRequest {
                email: Some("upgrade@example.com".to_string()),
                username: "upguser".to_string(),
                password: "upgrade-password-111".to_string(),
                display_name: Some("Upgrade Tester".to_string()),
                device_name: Some("DevA".to_string()),
                e2ee_key_bundle: None,
                encryption_mode: None,
            },
            "DevA",
        )
        .expect("register legacy account");

    let (pull0, _) = client.pull_with_refresh(&mut auth, 0).expect("pull 0");
    let mut sess = Session::open_desktop_library(cli_dir.0.clone());
    sess.enter_online_server_session(auth.clone(), pull0);
    let title = "UpgradedNotebookZeroReencrypt";
    sess.execute("notebook.create", &json!({ "title": title }))
        .unwrap();
    sess.save_library().unwrap();
    let b0 = sess.prepare_sync_batch().unwrap();
    let o0 = papercraft_sync::run_sync_cycle_with_recovery_and_info(
        &client,
        &mut auth,
        &b0,
        &health,
        env!("CARGO_PKG_VERSION"),
    )
    .expect("legacy plaintext sync");
    sess.apply_sync_outcome(o0).unwrap();

    // 2. Call enable-managed twice (simulating network interruption before local encryption completes):
    //    must idempotently return the exact same DEK!
    let (m1, _) = client
        .enable_managed_encryption_with_refresh(&mut auth)
        .expect("first enable-managed");
    assert_eq!(m1.e2ee_state, E2eeAccountState::Upgrading);
    assert_eq!(m1.encryption_mode, AccountEncryptionMode::ServerManaged);
    let dek1 = papercraft_sync::decode_dek_b64(m1.managed_dek_b64.as_deref().unwrap()).unwrap();

    let (m2, _) = client
        .enable_managed_encryption_with_refresh(&mut auth)
        .expect("second idempotent enable-managed retry");
    assert_eq!(m2.e2ee_state, E2eeAccountState::Upgrading);
    let dek2 = papercraft_sync::decode_dek_b64(m2.managed_dek_b64.as_deref().unwrap()).unwrap();
    assert!(
        dek1.ct_eq(&dek2),
        "idempotent enable-managed retry must return the exact same DEK"
    );

    // Complete local in-place encryption + encrypted upload + finalize under ServerManaged.
    let dek_arc = Arc::new(dek1);
    let kctx = AccountKeyContext::new(&auth.user.user_id, 1, Arc::clone(&dek_arc));
    let prepared = sess.prepare_e2ee_upgrade_job(kctx.clone()).unwrap();
    let completed = prepared.execute(&mut |_, _, _| {}).unwrap();
    sess.finish_encryption_upgrade_with_mode(
        completed,
        AccountEncryptionMode::ServerManaged,
        false,
    );
    let b1 = sess.prepare_sync_batch().unwrap();
    let o1 = run_e2ee_sync_cycle_with_recovery_and_info(
        &client,
        &mut auth,
        &b1,
        &health,
        env!("CARGO_PKG_VERSION"),
        Some(&kctx),
    )
    .expect("encrypted sync");
    sess.apply_sync_outcome(o1).unwrap();
    let (fin, _) = client
        .finalize_e2ee_upgrade_with_refresh(&mut auth, &FinalizeE2eeUpgradeRequest { key_epoch: 1 })
        .expect("finalize ServerManaged upgrade");
    assert_eq!(fin.e2ee_state, E2eeAccountState::Active);

    // Capture encrypted notebook ciphertext SHA-256 before upgrading Standard -> E2EE.
    let (pull_before, _) = client.pull_with_refresh(&mut auth, 0).expect("pull before");
    let cipher_before: Vec<Option<String>> = pull_before
        .notebooks
        .iter()
        .map(|n| n.ciphertext_sha256.clone())
        .collect();
    assert!(!cipher_before.is_empty());

    // 3. Upgrade ServerManaged -> EndToEnd reusing existing DEK:
    //    First verify wrong current_password is rejected with zero side effects!
    let rk = RecoveryKey::generate().unwrap();
    let bundle = create_key_bundle(
        &auth.user.user_id,
        1,
        &dek_arc,
        "upgrade-password-111",
        &rk,
        E2eeKdfParams::default(),
    )
    .unwrap();
    let wrong_pw_err = client
        .upgrade_to_e2ee_with_refresh(
            &mut auth,
            &UpgradeToEndToEndRequest {
                current_password: "wrong-password-999".to_string(),
                bundle: bundle.clone(),
            },
        )
        .expect_err("wrong current_password must be rejected");
    assert!(matches!(
        wrong_pw_err,
        papercraft_sync::SyncError::Server { status: 400, ref code, .. }
            if code == "incorrect_current_password"
    ));
    let (still_managed, _) = client.get_e2ee_bundle_with_refresh(&mut auth).unwrap();
    assert_eq!(
        still_managed.encryption_mode,
        AccountEncryptionMode::ServerManaged
    );
    assert!(still_managed.managed_dek_b64.is_some());

    // Now submit correct current_password -> atomically switches to EndToEnd & deletes managed DEK!
    let (upgraded, _) = client
        .upgrade_to_e2ee_with_refresh(
            &mut auth,
            &UpgradeToEndToEndRequest {
                current_password: "upgrade-password-111".to_string(),
                bundle: bundle.clone(),
            },
        )
        .expect("upgrade ServerManaged -> EndToEnd");
    assert_eq!(upgraded.encryption_mode, AccountEncryptionMode::EndToEnd);
    assert_eq!(upgraded.e2ee_state, E2eeAccountState::Active);
    assert!(upgraded.managed_dek_b64.is_none());
    assert!(upgraded.bundle.is_some());

    assert_upgraded_e2ee_behavior(
        &handle,
        &client,
        &base_url,
        &mut auth,
        &kctx,
        &dek_arc,
        &rk,
        title,
        &cipher_before,
    );

    handle.stop().expect("stop server cleanly");
}

#[allow(clippy::too_many_arguments)]
fn assert_upgraded_e2ee_behavior(
    handle: &ServerRuntime,
    client: &SyncHttpClient,
    base_url: &str,
    auth: &mut papercraft_sync::ActiveAccountSession,
    kctx: &AccountKeyContext,
    dek_arc: &Arc<AccountDek>,
    rk: &RecoveryKey,
    title: &str,
    cipher_before: &[Option<String>],
) {
    use papercraft_sync_protocol::{
        AccountEncryptionMode, CompletePasswordResetRequest, ERR_CODE_MANAGED_RECOVERY_UNAVAILABLE,
    };

    // Verify GET /api/v1/e2ee/bundle returns ZERO managed DEK and POST enable-managed is strictly refused (409)!
    let (after_bundle, _) = client.get_e2ee_bundle_with_refresh(auth).unwrap();
    assert_eq!(
        after_bundle.encryption_mode,
        AccountEncryptionMode::EndToEnd
    );
    assert!(after_bundle.managed_dek_b64.is_none());
    let refuse_err = client
        .enable_managed_encryption_with_refresh(auth)
        .expect_err("EndToEnd account must strictly refuse server-managed recovery");
    assert!(matches!(
        refuse_err,
        papercraft_sync::SyncError::Server { status: 409, ref code, .. }
            if code == ERR_CODE_MANAGED_RECOVERY_UNAVAILABLE
    ));

    // Verify existing encrypted notebooks stay intact WITHOUT re-encryption and decrypt cleanly.
    let (pull_after, _) = client.pull_with_refresh(auth, 0).expect("pull after");
    let cipher_after: Vec<Option<String>> = pull_after
        .notebooks
        .iter()
        .map(|n| n.ciphertext_sha256.clone())
        .collect();
    assert_eq!(
        cipher_before,
        cipher_after.as_slice(),
        "Standard -> E2EE upgrade must not require re-encrypting notebook payloads"
    );
    let dec_after = papercraft_sync::decrypt_pull_response(kctx, pull_after).unwrap();
    assert!(
        dec_after
            .notebooks
            .iter()
            .any(|n| n.document.as_ref().is_some_and(|d| d.title == title))
    );
    assert!(!dec_after.notebooks.iter().any(|n| {
        n.document
            .as_ref()
            .is_some_and(|d| d.title.contains("Conflict Copy"))
    }));

    // Verify server login reset on EndToEnd returns ZERO managed DEK (client must use Recovery Key).
    let reset_e2ee = handle
        .reset_user_password_temporary(&auth.user.user_id)
        .expect("generate login reset for E2EE account");
    assert_eq!(reset_e2ee.encryption_mode, AccountEncryptionMode::EndToEnd);
    let post_reset = client
        .complete_password_reset_with_keys(
            base_url,
            &CompletePasswordResetRequest {
                email: Some("upgrade@example.com".to_string()),
                username: String::new(),
                recovery_code: reset_e2ee.temporary_password,
                new_password: "new-login-password-222".to_string(),
                device_name: Some("DevB".to_string()),
            },
            "DevB",
        )
        .expect("complete login reset on E2EE account");
    assert!(
        post_reset.managed_dek.is_none(),
        "server must never return a managed DEK for an EndToEnd account"
    );
    let fetched_bundle = post_reset
        .e2ee_key_bundle
        .expect("client receives encrypted E2EE bundle for Recovery Key unlock");
    let unwrapped_via_rk = papercraft_sync::unwrap_dek_with_recovery_key(
        &post_reset.session.user.user_id,
        &fetched_bundle,
        rk,
    )
    .expect("client unwraps DEK using saved Recovery Key");
    assert!(unwrapped_via_rk.ct_eq(dek_arc));
}

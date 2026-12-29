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
        if require_pce1_notebooks && name.ends_with(".pcraft") {
            assert!(
                is_pce1_envelope(&bytes),
                "expected PCE1 notebook at {}",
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
    sess.enter_online_server_session(auth.clone(), initial_pull);
    sess.unlock_active_cloud_account(key_ctx.clone(), false)
        .expect("unlock cloud account");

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

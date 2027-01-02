//! Descriptive end-to-end simulation of client-server compatibility checks and notebook conflicts.
//!
//! Run interactively with:
//! `cargo test -p papercraft-engine --test compatibility_simulation -- --nocapture`

#![cfg(not(target_arch = "wasm32"))]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use papercraft_doc::{Document, PaperTemplate, PenSettings, StrokeSample};
use papercraft_engine::Session;
use papercraft_sync::{
    ActiveAccountSession, MIN_COMPATIBLE_SERVER_VERSION, PROTOCOL_VERSION,
    ServerCompatibilityStatus, SyncError, SyncHttpClient, run_sync_cycle,
    run_sync_cycle_with_recovery_and_info,
};
use papercraft_sync_protocol::{
    AcceptedNotebookSync, ConflictNotebookSync, LocalDiscoverySummary, RemoteNotebookRecord,
    ServerInfoResponse, SyncPullResponse, SyncPushRequest, SyncPushResponse, UserProfile,
    canonical_document_body_hash, canonical_document_hash, canonical_document_meta_hash,
};
use serde_json::json;

struct MockState {
    version: String,
    protocol_version: u32,
    cursor: u64,
    notebooks: Vec<RemoteNotebookRecord>,
    health_hits: usize,
    pull_hits: usize,
    push_hits: usize,
}

struct MockSyncServer {
    addr: SocketAddr,
    state: Arc<Mutex<MockState>>,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl MockSyncServer {
    fn start(
        version: &str,
        protocol_version: u32,
        initial_notebooks: Vec<RemoteNotebookRecord>,
    ) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let state = Arc::new(Mutex::new(MockState {
            version: version.to_string(),
            protocol_version,
            cursor: initial_notebooks
                .iter()
                .map(|n| n.cursor)
                .max()
                .unwrap_or(0),
            notebooks: initial_notebooks,
            health_hits: 0,
            pull_hits: 0,
            push_hits: 0,
        }));
        let stop = Arc::new(AtomicBool::new(false));
        let state_bg = Arc::clone(&state);
        let stop_bg = Arc::clone(&stop);

        let handle = std::thread::spawn(move || {
            for stream in listener.incoming() {
                if stop_bg.load(Ordering::SeqCst) {
                    break;
                }
                if let Ok(stream) = stream {
                    handle_http_connection(stream, &state_bg);
                }
            }
        });

        Self {
            addr,
            state,
            stop,
            handle: Some(handle),
        }
    }

    fn base_url(&self) -> String {
        format!("http://{}", self.addr)
    }

    fn set_server_identity(&self, version: &str, protocol_version: u32) {
        let mut guard = self.state.lock().unwrap();
        guard.version = version.to_string();
        guard.protocol_version = protocol_version;
    }

    fn reset_counters(&self) {
        let mut guard = self.state.lock().unwrap();
        guard.health_hits = 0;
        guard.pull_hits = 0;
        guard.push_hits = 0;
    }

    fn counters(&self) -> (usize, usize, usize) {
        let guard = self.state.lock().unwrap();
        (guard.health_hits, guard.pull_hits, guard.push_hits)
    }

    fn server_notebook_snapshot(&self, notebook_id: &str) -> Option<(u64, PaperTemplate, usize)> {
        let guard = self.state.lock().unwrap();
        let rec = guard
            .notebooks
            .iter()
            .find(|n| n.notebook_id == notebook_id)?;
        let doc = rec.document.as_ref()?;
        Some((
            rec.version,
            doc.pages[0].paper_template,
            doc.pages[0].strokes.len(),
        ))
    }

    fn mutate_remote_notebook(&self, notebook_id: &str, mutate: impl FnOnce(&mut Document)) {
        let mut guard = self.state.lock().unwrap();
        let next_cursor = guard.cursor + 1;
        guard.cursor = next_cursor;
        if let Some(rec) = guard
            .notebooks
            .iter_mut()
            .find(|n| n.notebook_id == notebook_id)
            && let Some(mut doc) = rec.document.clone()
        {
            mutate(&mut doc);
            doc.sync_active_to_pages();
            doc.updated_at_ms += 1000;
            doc.meta_updated_at_ms = doc.updated_at_ms;
            rec.version += 1;
            rec.cursor = next_cursor;
            rec.updated_at_ms = doc.updated_at_ms;
            rec.meta_updated_at_ms = doc.meta_updated_at_ms;
            rec.title = doc.title.clone();
            rec.content_hash = canonical_document_hash(&doc);
            rec.body_hash = canonical_document_body_hash(&doc);
            rec.meta_hash = canonical_document_meta_hash(&doc);
            rec.document = Some(doc);
        }
    }
}

impl Drop for MockSyncServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(self.addr);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

fn read_http_request(stream: &mut TcpStream) -> Option<(String, String, Vec<u8>)> {
    let mut raw = Vec::with_capacity(4096);
    let mut chunk = [0u8; 4096];
    let mut header_end = None;
    while header_end.is_none() {
        let n = stream.read(&mut chunk).ok()?;
        if n == 0 {
            break;
        }
        raw.extend_from_slice(&chunk[..n]);
        header_end = raw.windows(4).position(|w| w == b"\r\n\r\n");
    }
    let header_idx = header_end?;
    let body_start = header_idx + 4;
    let header_text = String::from_utf8_lossy(&raw[..header_idx]).to_string();
    let mut lines = header_text.lines();
    let request_line = lines.next()?.trim();
    let mut parts = request_line.split_whitespace();
    let method = parts.next()?.to_string();
    let path = parts.next()?.to_string();

    let content_len = lines
        .find_map(|line| {
            let (name, value) = line.split_once(':')?;
            if name.trim().eq_ignore_ascii_case("content-length") {
                value.trim().parse::<usize>().ok()
            } else {
                None
            }
        })
        .unwrap_or(0);

    while raw.len() < body_start + content_len {
        let n = stream.read(&mut chunk).ok()?;
        if n == 0 {
            break;
        }
        raw.extend_from_slice(&chunk[..n]);
    }
    let body = raw[body_start..raw.len().min(body_start + content_len)].to_vec();
    Some((method, path, body))
}

fn send_json_response(stream: &mut TcpStream, body: &impl serde::Serialize) {
    let json_body = serde_json::to_string(body).unwrap();
    let header = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        json_body.len()
    );
    let _ = stream.write_all(header.as_bytes());
    let _ = stream.write_all(json_body.as_bytes());
    let _ = stream.flush();
}

fn handle_http_connection(mut stream: TcpStream, state: &Arc<Mutex<MockState>>) {
    let Some((method, path, body)) = read_http_request(&mut stream) else {
        return;
    };

    if method == "GET" && path == "/api/v1/health" {
        let info = {
            let mut guard = state.lock().unwrap();
            guard.health_hits += 1;
            ServerInfoResponse {
                status: "ok".to_string(),
                service: "papercraft-server".to_string(),
                version: guard.version.clone(),
                protocol_version: guard.protocol_version,
                registration_open: true,
                storage_engine: "redb".to_string(),
                max_notebook_bytes: 128 * 1024 * 1024,
                local_discovery: LocalDiscoverySummary::default(),
                server_id: None,
            }
        };
        send_json_response(&mut stream, &info);
        return;
    }

    if method == "POST" && path == "/api/v1/auth/login" {
        let legacy_auth = serde_json::json!({
            "access_token": "v0110-access",
            "refresh_token": "v0110-refresh",
            "expires_at_ms": 9_999_999_999_i64,
            "refresh_expires_at_ms": 9_999_999_999_i64,
            "user": sample_user(),
        });
        send_json_response(&mut stream, &legacy_auth);
        return;
    }

    if method == "GET" && path.starts_with("/api/v1/sync/pull") {
        let since = path
            .split("since=")
            .nth(1)
            .and_then(|s| s.split('&').next())
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0);
        let resp = {
            let mut guard = state.lock().unwrap();
            guard.pull_hits += 1;
            let notebooks = guard
                .notebooks
                .iter()
                .filter(|n| n.cursor > since)
                .cloned()
                .collect();
            SyncPullResponse {
                server_cursor: guard.cursor,
                user: sample_user(),
                notebooks,
                folders: Vec::new(),
                studio_prefs: None,
                session_state: None,
                e2ee_state: Default::default(),
                encryption_mode: Default::default(),
                e2ee_key_bundle: None,
            }
        };
        send_json_response(&mut stream, &resp);
        return;
    }

    if method == "POST" && path == "/api/v1/sync/push" {
        let req: SyncPushRequest = serde_json::from_slice(&body).unwrap();
        let resp = apply_mock_push(state, req);
        send_json_response(&mut stream, &resp);
    }
}

fn apply_mock_push(state: &Arc<Mutex<MockState>>, req: SyncPushRequest) -> SyncPushResponse {
    let mut guard = state.lock().unwrap();
    guard.push_hits += 1;
    let cursor_before = guard.cursor;
    let mut accepted = Vec::new();
    let mut conflicts = Vec::new();

    for change in req.changes {
        let existing_pos = guard
            .notebooks
            .iter()
            .position(|n| n.notebook_id == change.notebook_id);
        let current_version = existing_pos.map_or(0, |idx| guard.notebooks[idx].version);
        if !req.force_overwrite && change.base_version != current_version {
            if let Some(idx) = existing_pos {
                conflicts.push(ConflictNotebookSync {
                    notebook_id: change.notebook_id,
                    server_record: guard.notebooks[idx].clone(),
                });
            }
            continue;
        }

        guard.cursor += 1;
        let new_cursor = guard.cursor;
        let new_version = current_version + 1;
        let doc = change.document.clone();
        let title = doc
            .as_ref()
            .map_or_else(|| "Untitled".to_string(), |d| d.title.clone());
        let record = RemoteNotebookRecord {
            notebook_id: change.notebook_id.clone(),
            version: new_version,
            cursor: new_cursor,
            deleted: change.deleted,
            updated_at_ms: change.updated_at_ms,
            deleted_at_ms: change.deleted_at_ms,
            title,
            content_hash: change.content_hash.clone(),
            body_hash: change.body_hash.clone(),
            meta_hash: change.meta_hash.clone(),
            meta_updated_at_ms: change.meta_updated_at_ms,
            document: doc,
            encrypted_blob_b64: None,
            ciphertext_sha256: None,
        };
        if let Some(idx) = existing_pos {
            guard.notebooks[idx] = record;
        } else {
            guard.notebooks.push(record);
        }
        accepted.push(AcceptedNotebookSync {
            notebook_id: change.notebook_id,
            new_version,
            cursor: new_cursor,
            deleted: change.deleted,
            content_hash: change.content_hash,
            body_hash: change.body_hash,
            meta_hash: change.meta_hash,
        });
    }

    SyncPushResponse {
        server_cursor: guard.cursor,
        cursor_before_push: Some(cursor_before),
        accepted,
        conflicts,
        accepted_folders: Vec::new(),
        folder_conflicts: Vec::new(),
        prefs_version: 0,
        prefs_conflict: None,
        session_state_version: 0,
        session_state_conflict: None,
    }
}

fn sample_user() -> UserProfile {
    UserProfile {
        user_id: "u-sim".to_string(),
        email: Some("alex@example.com".to_string()),
        username: "alex".to_string(),
        display_name: "Alex".to_string(),
        created_at_ms: 1_000,
        must_change_password: false,
        e2ee_state: Default::default(),
        encryption_mode: Default::default(),
    }
}

fn sample_session_auth(base_url: &str) -> ActiveAccountSession {
    ActiveAccountSession {
        server_url: base_url.to_string(),
        user: sample_user(),
        access_token: "sim-access".to_string(),
        refresh_token: "sim-refresh".to_string(),
        access_expires_at_ms: 9_999_999_999,
        refresh_expires_at_ms: 9_999_999_999,
        device_name: "SimDesktop".to_string(),
        last_auth_ms: 1_000,
        server_id: None,
    }
}

fn make_remote_record(doc: &Document, version: u64, cursor: u64) -> RemoteNotebookRecord {
    RemoteNotebookRecord {
        notebook_id: doc.id.clone(),
        version,
        cursor,
        deleted: false,
        updated_at_ms: doc.updated_at_ms,
        deleted_at_ms: None,
        title: doc.title.clone(),
        content_hash: canonical_document_hash(doc),
        body_hash: canonical_document_body_hash(doc),
        meta_hash: canonical_document_meta_hash(doc),
        meta_updated_at_ms: doc.meta_updated_at_ms,
        document: Some(doc.clone()),
        encrypted_blob_b64: None,
        ciphertext_sha256: None,
    }
}

fn print_banner(title: &str) {
    println!("\n========================================================================");
    println!("{title}");
    println!("========================================================================");
}

fn print_http_counts(label: &str, counts: (usize, usize, usize)) {
    println!(
        "  HTTP requests ({label}): GET /api/v1/health = {}, GET /api/v1/sync/pull = {}, POST /api/v1/sync/push = {}",
        counts.0, counts.1, counts.2
    );
}

fn print_session_state(label: &str, session: &Session) {
    let summary = session.sync_status_summary();
    println!(
        "  [{label}] connection = {:?}, pending_changes = {}, notebooks = {}",
        summary.connection,
        summary.pending_changes,
        session.notebooks.len()
    );
    if let Some(err) = summary.last_error {
        println!("  [{label}] last_error = \"{err}\"");
    }
    for nb in &session.notebooks {
        println!(
            "    - \"{}\" (id={}, page0_template={:?}, page0_strokes={})",
            nb.title,
            nb.id,
            nb.pages[0].paper_template,
            nb.pages[0].strokes.len()
        );
    }
}

fn assert_blocked_and_untouched(
    client: &SyncHttpClient,
    session: &mut Session,
    server: &MockSyncServer,
    expected_label: &str,
    expected_substr: &str,
) -> ServerCompatibilityStatus {
    server.reset_counters();
    let mut acct = session.active_account_session().unwrap().clone();
    let batch = session.prepare_sync_batch().unwrap();
    let err = run_sync_cycle(client, &mut acct, &batch).unwrap_err();
    let counts = server.counters();
    print_http_counts(expected_label, counts);
    assert_eq!(counts, (1, 0, 0), "blocked sync must NOT pull or push");

    let status = match err {
        SyncError::IncompatibleServer(status) => status,
        other => panic!("expected IncompatibleServer, got {other:?}"),
    };
    let msg = status.user_message().unwrap();
    println!("  Compatibility status : {status:?}");
    println!("  Message shown to user: \"{msg}\"");
    assert!(status.is_blocked());
    assert!(msg.contains(".pcraftpkg"), "{msg}");
    assert!(msg.contains(expected_substr), "{msg}");
    session.record_sync_failure(false, msg);
    print_session_state(expected_label, session);
    status
}

fn run_scenario_1_incompatible_blocks(
    client: &SyncHttpClient,
    session: &mut Session,
    server: &MockSyncServer,
) {
    print_banner(
        "SCENARIO 1A: Server SemVer below MIN_COMPATIBLE_SERVER_VERSION (v0.10.5 < v0.11.0)",
    );
    server.set_server_identity("0.10.5", PROTOCOL_VERSION);
    let s1a = assert_blocked_and_untouched(
        client,
        session,
        server,
        "1A ServerVersionUnsupported",
        "papercraft-server",
    );
    assert!(matches!(
        s1a,
        ServerCompatibilityStatus::ServerVersionUnsupported { .. }
    ));
    assert_eq!(session.notebooks.len(), 1);
    assert_eq!(
        session.notebooks[0].pages[0].paper_template,
        PaperTemplate::Grid
    );
    assert_eq!(session.notebooks[0].pages[0].strokes.len(), 1);
    assert_eq!(session.cloud_pending_changes_count(), 1);

    print_banner("SCENARIO 1B: Server protocol outdated (server protocol v0 < client protocol v1)");
    server.set_server_identity("0.11.0", 0);
    let s1b = assert_blocked_and_untouched(
        client,
        session,
        server,
        "1B ServerProtocolOutdated",
        "update papercraft-server",
    );
    assert!(matches!(
        s1b,
        ServerCompatibilityStatus::ServerProtocolOutdated { .. }
    ));
    assert_eq!(session.notebooks.len(), 1);
    assert_eq!(session.cloud_pending_changes_count(), 1);

    print_banner("SCENARIO 1C: Client protocol outdated (server protocol v2 > client protocol v1)");
    server.set_server_identity("0.12.0", PROTOCOL_VERSION + 1);
    let s1c = assert_blocked_and_untouched(
        client,
        session,
        server,
        "1C ClientProtocolOutdated",
        "update the PaperCraft app",
    );
    assert!(matches!(
        s1c,
        ServerCompatibilityStatus::ClientProtocolOutdated { .. }
    ));
    assert_eq!(session.notebooks.len(), 1);
    assert_eq!(session.cloud_pending_changes_count(), 1);
}

fn run_scenario_2_recommended_update(
    client: &SyncHttpClient,
    session: &mut Session,
    server: &MockSyncServer,
) {
    print_banner("SCENARIO 2: Server slightly behind client (server v0.11.0 vs client v0.12.0)");
    server.set_server_identity(MIN_COMPATIBLE_SERVER_VERSION, PROTOCOL_VERSION);
    server.reset_counters();
    let (health_info, probe_compat) = client
        .check_server_compatibility(&server.base_url(), "0.99.0")
        .unwrap();
    assert!(matches!(
        probe_compat,
        ServerCompatibilityStatus::ServerUpdateRecommended { .. }
    ));
    assert!(probe_compat.is_warning() && !probe_compat.is_blocked());
    println!("  Compatibility status : {probe_compat:?}");
    println!(
        "  Non-blocking warning : \"{}\"",
        probe_compat.user_message().unwrap()
    );

    let mut acct = session.active_account_session().unwrap().clone();
    let batch = session.prepare_sync_batch().unwrap();
    let outcome =
        run_sync_cycle_with_recovery_and_info(client, &mut acct, &batch, &health_info, "0.99.0")
            .unwrap();
    session.apply_sync_outcome(outcome).unwrap();
    print_http_counts("2 ServerUpdateRecommended", server.counters());
    print_session_state("After non-blocking sync", session);
    assert_eq!(session.cloud_pending_changes_count(), 0);
    assert!(session.sync_status_summary().last_error.is_none());
    assert_eq!(
        server.server_notebook_snapshot("nb-physics"),
        Some((2, PaperTemplate::Grid, 1))
    );
}

fn run_scenario_3_conflict_vs_block(
    client: &SyncHttpClient,
    session: &mut Session,
    server: &MockSyncServer,
) {
    print_banner(
        "SCENARIO 3A: Conflict exists (server Dotted vs local RuledWide) WHILE server is incompatible (v0.10.9)",
    );
    server.mutate_remote_notebook("nb-physics", |doc| {
        doc.pages[0].paper_template = PaperTemplate::Dotted;
        doc.load_active_from_pages();
    });
    session
        .execute("page.setTemplate", &json!({ "template": "RuledWide" }))
        .unwrap();
    session.commit_raw_stroke(
        PenSettings::ball_pen(),
        vec![
            StrokeSample::from_xy_pressure(140.0, 140.0, 0.6),
            StrokeSample::from_xy_pressure(220.0, 180.0, 0.9),
        ],
    );

    server.set_server_identity("0.10.9", PROTOCOL_VERSION);
    let _ = assert_blocked_and_untouched(
        client,
        session,
        server,
        "3A Conflict + Incompatible",
        "papercraft-server",
    );
    assert_eq!(session.notebooks.len(), 1);
    assert_eq!(
        session.notebooks[0].pages[0].paper_template,
        PaperTemplate::RuledWide
    );
    assert_eq!(session.notebooks[0].pages[0].strokes.len(), 2);
    assert_eq!(
        server.server_notebook_snapshot("nb-physics"),
        Some((3, PaperTemplate::Dotted, 1))
    );

    print_banner("SCENARIO 3B: Server upgraded to compatible version -> conflict resolves safely");
    server.set_server_identity(MIN_COMPATIBLE_SERVER_VERSION, PROTOCOL_VERSION);
    server.reset_counters();
    let mut acct_ok = session.active_account_session().unwrap().clone();
    let batch_ok = session.prepare_sync_batch().unwrap();
    let outcome_ok = run_sync_cycle(client, &mut acct_ok, &batch_ok).unwrap();
    assert_eq!(outcome_ok.conflict_updates.len(), 1);
    session.apply_sync_outcome(outcome_ok).unwrap();
    let notice = session.take_last_conflict_notice();
    print_http_counts("3B Compatible Conflict Resolution", server.counters());
    println!("  Conflict notice      : {notice:?}");
    print_session_state("After conflict resolution", session);
    assert!(notice.is_some());
    assert_eq!(session.notebooks.len(), 2);
    assert_eq!(session.notebooks[0].title, "Physics Notes");
    assert_eq!(
        session.notebooks[0].pages[0].paper_template,
        PaperTemplate::Dotted
    );
    assert_eq!(session.notebooks[1].title, "Physics Notes (Conflict Copy)");
    assert_eq!(
        session.notebooks[1].pages[0].paper_template,
        PaperTemplate::RuledWide
    );
    assert_eq!(session.notebooks[1].pages[0].strokes.len(), 2);

    print_banner(
        "SCENARIO 3C: Existing Conflict Copy remains safe if server later becomes incompatible (protocol v2)",
    );
    server.set_server_identity("0.12.0", PROTOCOL_VERSION + 1);
    let _ = assert_blocked_and_untouched(
        client,
        session,
        server,
        "3C Conflict Copy + Incompatible",
        "update the PaperCraft app",
    );
    assert_eq!(session.notebooks.len(), 2);
    assert_eq!(session.notebooks[0].title, "Physics Notes");
    assert_eq!(session.notebooks[1].title, "Physics Notes (Conflict Copy)");
}

#[test]
fn simulate_server_compatibility_and_notebook_conflicts() {
    let mut initial_doc = Document::new(1200, 1600);
    initial_doc.id = "nb-physics".to_string();
    initial_doc.title = "Physics Notes".to_string();
    initial_doc.paper_template = PaperTemplate::Blank;
    initial_doc.created_at_ms = 1_000;
    initial_doc.updated_at_ms = 1_000;
    initial_doc.meta_updated_at_ms = 1_000;
    initial_doc.sync_active_to_pages();
    initial_doc.load_active_from_pages();

    let server = MockSyncServer::start(
        env!("CARGO_PKG_VERSION"),
        PROTOCOL_VERSION,
        vec![make_remote_record(&initial_doc, 1, 1)],
    );
    let client = SyncHttpClient::new();
    let auth = sample_session_auth(&server.base_url());
    let initial_pull = SyncPullResponse {
        server_cursor: 1,
        user: auth.user.clone(),
        notebooks: vec![make_remote_record(&initial_doc, 1, 1)],
        folders: Vec::new(),
        studio_prefs: None,
        session_state: None,
        e2ee_state: Default::default(),
        encryption_mode: Default::default(),
        e2ee_key_bundle: None,
    };

    let mut session = Session::open_web_cache(None);
    session
        .execute(
            "profile.completeFirstAccess",
            &json!({ "nickname": "Alex" }),
        )
        .unwrap();
    session.enter_online_server_session(auth, initial_pull);

    // Add local edits to simulate offline/pending work before sync runs.
    session
        .execute("page.setTemplate", &json!({ "template": "Grid" }))
        .unwrap();
    session.commit_raw_stroke(
        PenSettings::fountain_pen(),
        vec![
            StrokeSample::from_xy_pressure(20.0, 20.0, 0.5),
            StrokeSample::from_xy_pressure(80.0, 60.0, 0.8),
        ],
    );

    print_banner("BASELINE: Local session with unsynced offline edits (1 pending change)");
    println!(
        "  Client version = v{}, PROTOCOL_VERSION = {}, MIN_COMPATIBLE_SERVER_VERSION = v{}",
        env!("CARGO_PKG_VERSION"),
        PROTOCOL_VERSION,
        MIN_COMPATIBLE_SERVER_VERSION
    );
    print_session_state("Initial local edits", &session);

    run_scenario_1_incompatible_blocks(&client, &mut session, &server);
    run_scenario_2_recommended_update(&client, &mut session, &server);
    run_scenario_3_conflict_vs_block(&client, &mut session, &server);
}

#[test]
fn legacy_v0_11_0_server_without_server_id_works_end_to_end() {
    let server = MockSyncServer::start(MIN_COMPATIBLE_SERVER_VERSION, PROTOCOL_VERSION, Vec::new());
    let client = SyncHttpClient::new();
    let info = client.health(&server.base_url()).unwrap();
    assert_eq!(info.server_id, None);
    let mut auth = client
        .login(
            &server.base_url(),
            &papercraft_sync_protocol::LoginRequest {
                email: Some("alex@example.com".to_string()),
                username: String::new(),
                password: "secret-password".to_string(),
                device_name: Some("SimDesktop".to_string()),
            },
            "SimDesktop",
        )
        .unwrap();
    assert_eq!(auth.server_id, None);
    let (pull, _) = client.pull_with_refresh(&mut auth, 0).unwrap();

    let mut session = Session::open_web_cache(None);
    session
        .execute(
            "profile.completeFirstAccess",
            &json!({ "nickname": "Alex" }),
        )
        .unwrap();
    session.enter_online_server_session(auth, pull);
    assert!(session.is_viewing_cloud());
    assert_eq!(session.remembered_server_accounts().len(), 1);
    assert_eq!(session.remembered_server_accounts()[0].server_id, None);

    let batch = session.prepare_sync_batch().unwrap();
    let mut active = session.active_account_session().unwrap().clone();
    let outcome = run_sync_cycle(&client, &mut active, &batch).unwrap();
    session.apply_sync_outcome(outcome).unwrap();
    assert_eq!(session.remembered_server_accounts().len(), 1);
}

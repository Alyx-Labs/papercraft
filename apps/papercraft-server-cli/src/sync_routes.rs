use std::time::Duration;

use axum::Json;
use axum::extract::{Query, State};
use papercraft_sync_protocol::{
    E2eeBundleResponse, FinalizeE2eeUpgradeRequest, FinalizeE2eeUpgradeResponse,
    LocalDiscoveryReport, LocalDiscoverySummary, PROTOCOL_VERSION, PruneToLocalRequest,
    PruneToLocalResponse, ServerInfoResponse, SyncPullResponse, SyncPushRequest, SyncPushResponse,
    SyncWaitResponse, UpgradeToEndToEndRequest, UpsertE2eeBundleRequest,
};
use serde::Deserialize;

use crate::app::{ApiError, AppState, UserSyncWatermark};
use crate::auth::AuthenticatedUser;

#[derive(Default, Deserialize)]
pub struct PullQuery {
    #[serde(default)]
    pub since: u64,
}

#[derive(Default, Deserialize)]
pub struct WaitQuery {
    #[serde(default)]
    pub since: u64,
    #[serde(default)]
    pub prefs_version: u64,
    #[serde(default)]
    pub session_state_version: u64,
    #[serde(default)]
    pub watch_session_state: bool,
    #[serde(default)]
    pub timeout_ms: Option<u64>,
}

pub async fn health(State(state): State<AppState>) -> Json<ServerInfoResponse> {
    Json(ServerInfoResponse {
        status: "ok".to_string(),
        service: "papercraft-server".to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        protocol_version: PROTOCOL_VERSION,
        registration_open: state.config.registration_open,
        storage_engine: "redb".to_string(),
        max_notebook_bytes: state.config.max_notebook_bytes,
        local_discovery: state.discovery.summary(),
        server_id: Some(state.db.server_id().to_string()),
    })
}

pub async fn report_local_discovery(
    State(state): State<AppState>,
    Json(report): Json<LocalDiscoveryReport>,
) -> Result<Json<LocalDiscoverySummary>, ApiError> {
    Ok(Json(state.discovery.record_report(report)?))
}

pub async fn sync_pull(
    State(state): State<AppState>,
    user: AuthenticatedUser,
    Query(query): Query<PullQuery>,
) -> Result<Json<SyncPullResponse>, ApiError> {
    let db = state.db.clone();
    let user_id = user.profile.user_id;
    let since = query.since;
    let payload = tokio::task::spawn_blocking(move || db.pull_changes(&user_id, since))
        .await
        .map_err(|e| ApiError::internal(format!("sync pull task failed: {e}")))?
        .map_err(ApiError::from)?;

    Ok(Json(payload))
}

pub async fn sync_wait(
    State(state): State<AppState>,
    user: AuthenticatedUser,
    Query(query): Query<WaitQuery>,
) -> Result<Json<SyncWaitResponse>, ApiError> {
    let user_id = user.profile.user_id;
    // Subscribe BEFORE querying the DB watermark so concurrent commits cannot slip between check and wait.
    let mut rx = state.sync_notifier.subscribe(&user_id);

    let db = state.db.clone();
    let uid_for_db = user_id.clone();
    let (db_cursor, db_prefs_ver, db_session_state_ver) =
        tokio::task::spawn_blocking(move || db.sync_watermark(&uid_for_db))
            .await
            .map_err(|e| ApiError::internal(format!("sync wait task failed: {e}")))?
            .map_err(ApiError::from)?;

    let session_state_advanced =
        |ver: u64| query.watch_session_state && ver > query.session_state_version;

    if db_cursor > query.since
        || db_prefs_ver > query.prefs_version
        || session_state_advanced(db_session_state_ver)
    {
        return Ok(Json(SyncWaitResponse {
            changed: true,
            server_cursor: db_cursor,
            prefs_version: db_prefs_ver,
            session_state_version: db_session_state_ver,
        }));
    }

    let mut latest = *rx.borrow_and_update();
    latest.cursor = latest.cursor.max(db_cursor);
    latest.prefs_version = latest.prefs_version.max(db_prefs_ver);
    latest.session_state_version = latest.session_state_version.max(db_session_state_ver);
    if latest.cursor > query.since
        || latest.prefs_version > query.prefs_version
        || session_state_advanced(latest.session_state_version)
    {
        return Ok(Json(SyncWaitResponse {
            changed: true,
            server_cursor: latest.cursor,
            prefs_version: latest.prefs_version,
            session_state_version: latest.session_state_version,
        }));
    }

    let timeout_ms = query.timeout_ms.unwrap_or(20_000).clamp(1_000, 25_000);
    let deadline = tokio::time::Instant::now() + Duration::from_millis(timeout_ms);
    loop {
        match tokio::time::timeout_at(deadline, rx.changed()).await {
            Ok(Ok(())) => {
                let cur = *rx.borrow_and_update();
                latest.cursor = latest.cursor.max(cur.cursor);
                latest.prefs_version = latest.prefs_version.max(cur.prefs_version);
                latest.session_state_version =
                    latest.session_state_version.max(cur.session_state_version);
                if latest.cursor > query.since
                    || latest.prefs_version > query.prefs_version
                    || session_state_advanced(latest.session_state_version)
                {
                    return Ok(Json(SyncWaitResponse {
                        changed: true,
                        server_cursor: latest.cursor,
                        prefs_version: latest.prefs_version,
                        session_state_version: latest.session_state_version,
                    }));
                }
            }
            Ok(Err(_)) | Err(_) => {
                return Ok(Json(SyncWaitResponse {
                    changed: false,
                    server_cursor: latest.cursor,
                    prefs_version: latest.prefs_version,
                    session_state_version: latest.session_state_version,
                }));
            }
        }
    }
}

pub async fn sync_push(
    State(state): State<AppState>,
    user: AuthenticatedUser,
    Json(req): Json<SyncPushRequest>,
) -> Result<Json<SyncPushResponse>, ApiError> {
    let db = state.db.clone();
    let user_id = user.profile.user_id;
    let notify_uid = user_id.clone();
    let max_bytes = state.config.max_notebook_bytes;
    let res = tokio::task::spawn_blocking(move || db.push_changes(&user_id, req, max_bytes))
        .await
        .map_err(|e| ApiError::internal(format!("sync push task failed: {e}")))?
        .map_err(ApiError::from)?;

    state.sync_notifier.notify(
        &notify_uid,
        UserSyncWatermark {
            cursor: res.server_cursor,
            prefs_version: res.prefs_version,
            session_state_version: res.session_state_version,
        },
    );

    log::debug!(
        "User `{}` pushed updates: accepted={}, conflicts={}, cursor={}",
        user.profile.username,
        res.accepted.len(),
        res.conflicts.len(),
        res.server_cursor
    );
    Ok(Json(res))
}

pub async fn sync_prune_to_local(
    State(state): State<AppState>,
    user: AuthenticatedUser,
    Json(req): Json<PruneToLocalRequest>,
) -> Result<Json<PruneToLocalResponse>, ApiError> {
    let db = state.db.clone();
    let user_id = user.profile.user_id;
    let notify_uid = user_id.clone();
    let res = tokio::task::spawn_blocking(move || db.prune_to_local(&user_id, req))
        .await
        .map_err(|e| ApiError::internal(format!("sync prune task failed: {e}")))?
        .map_err(ApiError::from)?;
    state.sync_notifier.notify(
        &notify_uid,
        UserSyncWatermark {
            cursor: res.server_cursor,
            prefs_version: 0,
            session_state_version: 0,
        },
    );
    Ok(Json(res))
}

pub async fn get_e2ee_bundle(
    State(state): State<AppState>,
    user: AuthenticatedUser,
) -> Result<Json<E2eeBundleResponse>, ApiError> {
    let db = state.db.clone();
    let user_id = user.profile.user_id;
    let resp = tokio::task::spawn_blocking(move || db.get_e2ee_bundle(&user_id))
        .await
        .map_err(|e| ApiError::internal(format!("e2ee bundle read failed: {e}")))?
        .map_err(ApiError::from)?;
    Ok(Json(resp))
}

pub async fn upsert_e2ee_bundle(
    State(state): State<AppState>,
    user: AuthenticatedUser,
    Json(req): Json<UpsertE2eeBundleRequest>,
) -> Result<Json<E2eeBundleResponse>, ApiError> {
    let db = state.db.clone();
    let user_id = user.profile.user_id;
    let resp = tokio::task::spawn_blocking(move || db.upsert_e2ee_bundle(&user_id, req.bundle))
        .await
        .map_err(|e| ApiError::internal(format!("e2ee bundle update failed: {e}")))?
        .map_err(ApiError::from)?;
    Ok(Json(resp))
}

pub async fn enable_managed_encryption(
    State(state): State<AppState>,
    user: AuthenticatedUser,
) -> Result<Json<E2eeBundleResponse>, ApiError> {
    let db = state.db.clone();
    let user_id = user.profile.user_id;
    let resp = tokio::task::spawn_blocking(move || db.enable_managed_encryption(&user_id))
        .await
        .map_err(|e| ApiError::internal(format!("managed encryption enable failed: {e}")))?
        .map_err(ApiError::from)?;
    Ok(Json(resp))
}

pub async fn upgrade_to_e2ee(
    State(state): State<AppState>,
    user: AuthenticatedUser,
    Json(req): Json<UpgradeToEndToEndRequest>,
) -> Result<Json<E2eeBundleResponse>, ApiError> {
    let db = state.db.clone();
    let user_id = user.profile.user_id;
    let resp = tokio::task::spawn_blocking(move || {
        db.upgrade_managed_to_e2ee(&user_id, &req.current_password, req.bundle)
    })
    .await
    .map_err(|e| ApiError::internal(format!("e2ee upgrade failed: {e}")))?
    .map_err(ApiError::from)?;
    Ok(Json(resp))
}

pub async fn finalize_e2ee_upgrade(
    State(state): State<AppState>,
    user: AuthenticatedUser,
    Json(req): Json<FinalizeE2eeUpgradeRequest>,
) -> Result<Json<FinalizeE2eeUpgradeResponse>, ApiError> {
    let db = state.db.clone();
    let user_id = user.profile.user_id;
    let notify_uid = user_id.clone();
    let resp =
        tokio::task::spawn_blocking(move || db.finalize_e2ee_upgrade(&user_id, req.key_epoch))
            .await
            .map_err(|e| ApiError::internal(format!("e2ee finalize failed: {e}")))?
            .map_err(ApiError::from)?;
    state.sync_notifier.notify(
        &notify_uid,
        UserSyncWatermark {
            cursor: resp.server_cursor,
            prefs_version: 0,
            session_state_version: 0,
        },
    );
    Ok(Json(resp))
}

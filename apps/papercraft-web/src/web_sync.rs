use std::collections::HashMap;
use std::sync::mpsc;

use papercraft_engine::web_storage::cloud_workspace_key;
use papercraft_sync::{
    AccountKeyContext, ActiveAccountSession, AuthSessionOutcome, DocumentMergeBase, SyncBatch,
    SyncCycleDriver, SyncCycleOutcome, SyncError, create_key_bundle, decode_dek_b64,
    decrypt_pull_response, decrypt_push_response, encrypt_push_request,
    rewrap_bundle_with_new_password, unwrap_dek_with_password,
};
use papercraft_sync_protocol::{
    AccountEncryptionMode, ApiErrorBody, AuthResponse, ChangeEmailRequest, E2eeBundleResponse,
    E2eeKdfParams, E2eeKeyBundle, ERR_CODE_PASSWORD_CHANGE_REQUIRED,
    ERR_CODE_PASSWORD_RESET_REQUIRED, FinalizeE2eeUpgradeRequest, FinalizeE2eeUpgradeResponse,
    LocalDiscoverySummary, LogoutRequest, RefreshRequest, RegisterRequest,
    ServerCompatibilityStatus, ServerInfoResponse, SyncPullResponse, SyncPushRequest,
    SyncPushResponse, SyncWaitResponse, UpgradeToEndToEndRequest, UpsertE2eeBundleRequest,
    UserProfile, normalize_server_url, now_unix_ms, sanitize_server_id,
};
use papercraft_ui_egui::sync_worker::{
    EncryptionSetupMode, LocalNetworkPermissionKind, LocalNetworkTarget, SyncWorkerCommand,
    SyncWorkerEvent, browser_permission_error_message, build_change_email_request,
    build_change_password_request, build_complete_password_reset_request, build_login_request,
    build_register_request, build_update_profile_request, classify_local_network_target,
};
use serde::Serialize;
use serde::de::DeserializeOwned;
use wasm_bindgen::JsCast;
use wasm_bindgen::JsValue;
use wasm_bindgen_futures::{JsFuture, spawn_local};

use crate::{web_keystore, web_locks, web_storage};

const CLOUD_SYNC_LOCK_LEASE_MS: f64 = 45_000.0;

pub fn dispatch_sync_command(
    cmd: SyncWorkerCommand,
    evt_tx: mpsc::Sender<SyncWorkerEvent>,
    ctx: Option<egui::Context>,
    storage_ctrl: web_storage::WebStorageController,
) {
    spawn_local(async move {
        let evt = execute_async_command(cmd, &evt_tx, ctx.as_ref(), &storage_ctrl).await;
        if let Some(event) = evt {
            let _ = evt_tx.send(event);
            if let Some(egui_ctx) = ctx {
                egui_ctx.request_repaint();
            }
        }
    });
}

const CONVERT_OFFLINE_ERR_MSG: &str = "Connection lost while syncing. Your local account and notebooks remain safely saved on this device — retry when the server is back online.";

#[derive(Clone, Copy)]
struct WebSink<'a> {
    evt_tx: &'a mpsc::Sender<SyncWorkerEvent>,
    ctx: Option<&'a egui::Context>,
}

fn emit_web_progress(
    evt_tx: &mpsc::Sender<SyncWorkerEvent>,
    ctx: Option<&egui::Context>,
    evt: SyncWorkerEvent,
) {
    let _ = evt_tx.send(evt);
    if let Some(egui_ctx) = ctx {
        egui_ctx.request_repaint();
    }
}

async fn check_web_server_compatibility(
    server_url: &str,
    sink: WebSink<'_>,
) -> Result<ServerInfoResponse, SyncError> {
    let norm = normalize_server_url(server_url)?;
    let info = web_health(&norm).await?;
    emit_web_progress(
        sink.evt_tx,
        sink.ctx,
        SyncWorkerEvent::ServerInfoObserved {
            server_url: norm,
            info: info.clone(),
        },
    );
    let compat = ServerCompatibilityStatus::evaluate(&info, env!("CARGO_PKG_VERSION"));
    if compat.is_blocked() {
        return Err(SyncError::IncompatibleServer(compat));
    }
    Ok(info)
}

async fn web_convert_err_event(
    session_generation: u64,
    server_url: &str,
    source_profile_id: String,
    err: &SyncError,
    is_auth: bool,
) -> SyncWorkerEvent {
    let offline = matches!(err, SyncError::Network(_));
    let message = if offline {
        browser_local_network_permission_error(server_url)
            .await
            .unwrap_or_else(|| CONVERT_OFFLINE_ERR_MSG.to_string())
    } else if is_auth {
        friendly_web_auth_error_for_url(server_url, err).await
    } else {
        friendly_web_error_for_url(server_url, err).await
    };
    SyncWorkerEvent::ConvertLocalErr {
        session_generation,
        source_profile_id,
        offline,
        message,
    }
}

async fn execute_async_command(
    cmd: SyncWorkerCommand,
    evt_tx: &mpsc::Sender<SyncWorkerEvent>,
    ctx: Option<&egui::Context>,
    storage_ctrl: &web_storage::WebStorageController,
) -> Option<SyncWorkerEvent> {
    let sink = WebSink { evt_tx, ctx };
    match cmd {
        SyncWorkerCommand::TestConnection { server_url } => {
            let norm = normalize_server_url(&server_url).unwrap_or_else(|_| server_url.clone());
            match web_health(&norm).await {
                Ok(info) => Some(SyncWorkerEvent::HealthOk {
                    server_url: norm,
                    info,
                }),
                Err(err) => Some(SyncWorkerEvent::HealthErr {
                    message: friendly_web_error_for_url(&norm, &err).await,
                    server_url: norm,
                }),
            }
        }
        SyncWorkerCommand::ReportLocalDiscovery { server_url, report } => {
            let norm = normalize_server_url(&server_url).unwrap_or(server_url);
            let _: Result<LocalDiscoverySummary, SyncError> = fetch_json(
                &format!("{norm}/api/v1/discovery/local-accounts"),
                "POST",
                None,
                Some(&report),
            )
            .await;
            None
        }
        cmd @ SyncWorkerCommand::Register { .. } => Some(exec_web_register(cmd, sink).await),
        cmd @ SyncWorkerCommand::Login { .. } => Some(exec_web_login(cmd, sink).await),
        cmd @ SyncWorkerCommand::CompletePasswordReset { .. } => {
            Some(exec_web_complete_password_reset(cmd, sink).await)
        }
        cmd @ SyncWorkerCommand::ConvertLocalAccount { .. } => {
            Some(exec_web_convert_local_account(cmd, sink).await)
        }
        SyncWorkerCommand::UpdateProfile {
            session_generation,
            mut session,
            username,
            display_name,
        } => {
            let before = (
                session.access_token.clone(),
                session.refresh_token.clone(),
                session.last_auth_ms,
            );
            let evt =
                exec_web_update_profile(session_generation, &mut session, username, display_name)
                    .await;
            if matches!(evt, SyncWorkerEvent::ProfileUpdated { .. })
                && tokens_rotated(&session, &before.0, &before.1, before.2)
            {
                storage_ctrl.persist_rotated_session_tokens(&session).await;
            }
            Some(evt)
        }
        SyncWorkerCommand::ChangePassword {
            session_generation,
            mut session,
            current_password,
            new_password,
            key_ctx,
            existing_bundle,
        } => {
            let before = (
                session.access_token.clone(),
                session.refresh_token.clone(),
                session.last_auth_ms,
            );
            let evt = exec_web_change_password(
                session_generation,
                &mut session,
                current_password,
                new_password,
                key_ctx,
                existing_bundle,
            )
            .await;
            if matches!(evt, SyncWorkerEvent::PasswordChanged { .. })
                && tokens_rotated(&session, &before.0, &before.1, before.2)
            {
                storage_ctrl.persist_rotated_session_tokens(&session).await;
            }
            Some(evt)
        }
        SyncWorkerCommand::ChangeEmail {
            session_generation,
            session,
            new_email,
            current_password,
        } => Some(
            exec_web_change_email(
                session_generation,
                session,
                &new_email,
                current_password,
                storage_ctrl,
            )
            .await,
        ),
        SyncWorkerCommand::SyncNow {
            session_generation,
            session,
            batch,
            key_ctx,
        } => Some(
            exec_web_sync_now(
                session_generation,
                session,
                *batch,
                key_ctx,
                storage_ctrl,
                sink,
            )
            .await,
        ),
        cmd @ (SyncWorkerCommand::FetchE2eeBundle { .. }
        | SyncWorkerCommand::UpsertE2eeBundle { .. }
        | SyncWorkerCommand::EnableManagedEncryption { .. }
        | SyncWorkerCommand::UpgradeStandardToE2ee { .. }
        | SyncWorkerCommand::FinalizeE2eeUpgrade { .. }) => execute_e2ee_async_command(cmd).await,
        SyncWorkerCommand::WatchChanges {
            session_generation,
            session,
            since_cursor,
            prefs_version,
            session_state_version,
            watch_session_state,
            timeout_ms,
        } => Some(
            exec_web_watch_changes(
                session_generation,
                session,
                since_cursor,
                prefs_version,
                session_state_version,
                watch_session_state,
                timeout_ms,
                storage_ctrl,
            )
            .await,
        ),
        SyncWorkerCommand::Logout { session } => {
            exec_web_logout(session).await;
            None
        }
    }
}

async fn execute_e2ee_async_command(cmd: SyncWorkerCommand) -> Option<SyncWorkerEvent> {
    match cmd {
        SyncWorkerCommand::FetchE2eeBundle {
            session_generation,
            session,
        } => Some(exec_web_fetch_e2ee_bundle(session_generation, session).await),
        SyncWorkerCommand::UpsertE2eeBundle {
            session_generation,
            session,
            bundle,
            dek,
            is_upgrade,
        } => Some(
            exec_web_upsert_e2ee_bundle(session_generation, session, bundle, dek, is_upgrade).await,
        ),
        SyncWorkerCommand::EnableManagedEncryption {
            session_generation,
            session,
        } => Some(exec_web_enable_managed_encryption(session_generation, session).await),
        SyncWorkerCommand::UpgradeStandardToE2ee {
            session_generation,
            session,
            current_password,
            bundle,
        } => Some(
            exec_web_upgrade_standard_to_e2ee(
                session_generation,
                session,
                current_password,
                bundle,
            )
            .await,
        ),
        SyncWorkerCommand::FinalizeE2eeUpgrade {
            session_generation,
            session,
            key_epoch,
        } => Some(exec_web_finalize_e2ee_upgrade(session_generation, session, key_epoch).await),
        _ => None,
    }
}

async fn exec_web_logout(session: ActiveAccountSession) {
    let ks_id = papercraft_sync::account_keystore_id(
        session.server_id.as_deref().unwrap_or(&session.server_url),
        &session.user.user_id,
    );
    let _ = web_keystore::delete_wrapped_dek(&ks_id).await;
    let url = format!("{}/api/v1/auth/logout", session.server_url);
    let body = LogoutRequest {
        refresh_token: Some(session.refresh_token),
    };
    let _: Result<serde_json::Value, SyncError> =
        fetch_json(&url, "POST", Some(&session.access_token), Some(&body)).await;
}

async fn exec_web_fetch_e2ee_bundle(
    session_generation: u64,
    session: ActiveAccountSession,
) -> SyncWorkerEvent {
    let url = format!("{}/api/v1/e2ee/bundle", session.server_url);
    match fetch_json::<(), E2eeBundleResponse>(&url, "GET", Some(&session.access_token), None).await
    {
        Ok(mut resp) => {
            let managed_dek = match resp.managed_dek_b64.take().map(zeroize::Zeroizing::new) {
                Some(b64) => match decode_dek_b64(b64.as_str()) {
                    Ok(dek) => {
                        let ks_id = papercraft_sync::account_keystore_id(
                            session.server_id.as_deref().unwrap_or(&session.server_url),
                            &session.user.user_id,
                        );
                        let _ = web_keystore::store_wrapped_dek(&ks_id, &dek).await;
                        Some(std::sync::Arc::new(dek))
                    }
                    Err(err) => {
                        return SyncWorkerEvent::E2eeBundleErr {
                            session_generation,
                            is_upgrade: false,
                            message: format!("Invalid server encryption key: {err}"),
                        };
                    }
                },
                None => None,
            };
            SyncWorkerEvent::E2eeBundleFetched {
                session_generation,
                user_id: session.user.user_id,
                e2ee_state: resp.e2ee_state,
                encryption_mode: resp.encryption_mode,
                bundle: resp.bundle,
                managed_dek,
            }
        }
        Err(err) => SyncWorkerEvent::E2eeBundleErr {
            session_generation,
            is_upgrade: false,
            message: friendly_web_error_for_url(&session.server_url, &err).await,
        },
    }
}

async fn exec_web_enable_managed_encryption(
    session_generation: u64,
    session: ActiveAccountSession,
) -> SyncWorkerEvent {
    let url = format!("{}/api/v1/e2ee/enable-managed", session.server_url);
    let empty = serde_json::json!({});
    match fetch_json::<serde_json::Value, E2eeBundleResponse>(
        &url,
        "POST",
        Some(&session.access_token),
        Some(&empty),
    )
    .await
    {
        Ok(mut resp) => match resp.managed_dek_b64.take().map(zeroize::Zeroizing::new) {
            Some(b64) => match decode_dek_b64(b64.as_str()) {
                Ok(dek) => {
                    let ks_id = papercraft_sync::account_keystore_id(
                        session.server_id.as_deref().unwrap_or(&session.server_url),
                        &session.user.user_id,
                    );
                    let _ = web_keystore::store_wrapped_dek(&ks_id, &dek).await;
                    SyncWorkerEvent::ManagedEncryptionEnabled {
                        session_generation,
                        e2ee_state: resp.e2ee_state,
                        dek: std::sync::Arc::new(dek),
                    }
                }
                Err(err) => SyncWorkerEvent::E2eeBundleErr {
                    session_generation,
                    is_upgrade: true,
                    message: format!("Invalid server encryption key: {err}"),
                },
            },
            None => SyncWorkerEvent::E2eeBundleErr {
                session_generation,
                is_upgrade: true,
                message: "Server did not return a managed encryption key.".to_string(),
            },
        },
        Err(err) => SyncWorkerEvent::E2eeBundleErr {
            session_generation,
            is_upgrade: true,
            message: friendly_web_error_for_url(&session.server_url, &err).await,
        },
    }
}

async fn exec_web_upgrade_standard_to_e2ee(
    session_generation: u64,
    session: ActiveAccountSession,
    current_password: String,
    bundle: E2eeKeyBundle,
) -> SyncWorkerEvent {
    let url = format!("{}/api/v1/e2ee/upgrade-to-e2ee", session.server_url);
    let req = UpgradeToEndToEndRequest {
        current_password,
        bundle: bundle.clone(),
    };
    match fetch_json::<UpgradeToEndToEndRequest, E2eeBundleResponse>(
        &url,
        "POST",
        Some(&session.access_token),
        Some(&req),
    )
    .await
    {
        Ok(resp) => SyncWorkerEvent::StandardUpgradedToE2ee {
            session_generation,
            bundle,
            e2ee_state: resp.e2ee_state,
        },
        Err(err) => SyncWorkerEvent::E2eeBundleErr {
            session_generation,
            is_upgrade: true,
            message: friendly_web_error_for_url(&session.server_url, &err).await,
        },
    }
}

async fn exec_web_upsert_e2ee_bundle(
    session_generation: u64,
    session: ActiveAccountSession,
    bundle: E2eeKeyBundle,
    dek: Option<std::sync::Arc<papercraft_sync::AccountDek>>,
    is_upgrade: bool,
) -> SyncWorkerEvent {
    let url = format!("{}/api/v1/e2ee/bundle", session.server_url);
    let req = UpsertE2eeBundleRequest {
        bundle: bundle.clone(),
    };
    match fetch_json::<UpsertE2eeBundleRequest, E2eeBundleResponse>(
        &url,
        "POST",
        Some(&session.access_token),
        Some(&req),
    )
    .await
    {
        Ok(_) => {
            if let Some(ref d) = dek {
                let ks_id = papercraft_sync::account_keystore_id(
                    session.server_id.as_deref().unwrap_or(&session.server_url),
                    &session.user.user_id,
                );
                let _ = web_keystore::store_wrapped_dek(&ks_id, d).await;
            }
            SyncWorkerEvent::E2eeBundleUpserted {
                session_generation,
                bundle,
                dek,
                is_upgrade,
            }
        }
        Err(err) => SyncWorkerEvent::E2eeBundleErr {
            session_generation,
            is_upgrade,
            message: friendly_web_error_for_url(&session.server_url, &err).await,
        },
    }
}

async fn exec_web_finalize_e2ee_upgrade(
    session_generation: u64,
    session: ActiveAccountSession,
    key_epoch: u32,
) -> SyncWorkerEvent {
    let url = format!("{}/api/v1/e2ee/finalize-upgrade", session.server_url);
    let req = FinalizeE2eeUpgradeRequest { key_epoch };
    match fetch_json::<FinalizeE2eeUpgradeRequest, FinalizeE2eeUpgradeResponse>(
        &url,
        "POST",
        Some(&session.access_token),
        Some(&req),
    )
    .await
    {
        Ok(_) => {
            let ks_id = papercraft_sync::account_keystore_id(
                session.server_id.as_deref().unwrap_or(&session.server_url),
                &session.user.user_id,
            );
            let _ = web_keystore::load_wrapped_dek(&ks_id).await;
            SyncWorkerEvent::E2eeUpgradeFinalized { session_generation }
        }
        Err(err) => SyncWorkerEvent::E2eeBundleErr {
            session_generation,
            is_upgrade: false,
            message: friendly_web_error_for_url(&session.server_url, &err).await,
        },
    }
}

async fn web_register_with_encryption_setup(
    server_url: &str,
    mut req: RegisterRequest,
    device_name: &str,
    encryption: EncryptionSetupMode,
) -> Result<
    (
        ActiveAccountSession,
        AccountKeyContext,
        Option<E2eeKeyBundle>,
    ),
    (SyncError, bool),
> {
    let pw_for_bundle = req.password.clone();
    match encryption {
        EncryptionSetupMode::ServerManaged => {
            req.encryption_mode = Some(AccountEncryptionMode::ServerManaged);
            let outcome =
                web_auth_with_keys("/api/v1/auth/register", server_url, &req, device_name)
                    .await
                    .map_err(|e| (e, true))?;
            let Some(dek) = outcome.managed_dek else {
                return Err((
                    SyncError::InvalidResponse(
                        "Server did not return a managed encryption key for Standard Encryption."
                            .to_string(),
                    ),
                    false,
                ));
            };
            let ks_id = papercraft_sync::account_keystore_id(
                outcome
                    .session
                    .server_id
                    .as_deref()
                    .unwrap_or(&outcome.session.server_url),
                &outcome.session.user.user_id,
            );
            let _ = web_keystore::store_wrapped_dek(&ks_id, &dek).await;
            let key_ctx =
                AccountKeyContext::new(&outcome.session.user.user_id, 1, std::sync::Arc::new(dek));
            Ok((outcome.session, key_ctx, None))
        }
        EncryptionSetupMode::EndToEnd { dek, recovery_key } => {
            req.encryption_mode = Some(AccountEncryptionMode::EndToEnd);
            let outcome =
                web_auth_with_keys("/api/v1/auth/register", server_url, &req, device_name)
                    .await
                    .map_err(|e| (e, true))?;
            let mut auth = outcome.session;
            let bundle = create_key_bundle(
                &auth.user.user_id,
                1,
                &dek,
                &pw_for_bundle,
                &recovery_key,
                E2eeKdfParams::default(),
            )
            .map_err(|e| (SyncError::Crypto(e.to_string()), false))?;
            let upsert_req = UpsertE2eeBundleRequest {
                bundle: bundle.clone(),
            };
            let b_url = format!("{}/api/v1/e2ee/bundle", auth.server_url);
            let b_resp = fetch_json::<UpsertE2eeBundleRequest, E2eeBundleResponse>(
                &b_url,
                "POST",
                Some(&auth.access_token),
                Some(&upsert_req),
            )
            .await
            .map_err(|e| (e, false))?;
            auth.user.e2ee_state = b_resp.e2ee_state;
            auth.user.encryption_mode = AccountEncryptionMode::EndToEnd;
            let ks_id = papercraft_sync::account_keystore_id(
                auth.server_id.as_deref().unwrap_or(&auth.server_url),
                &auth.user.user_id,
            );
            let _ = web_keystore::store_wrapped_dek(&ks_id, &dek).await;
            let key_ctx = AccountKeyContext::new(&auth.user.user_id, bundle.key_epoch, dek);
            Ok((auth, key_ctx, Some(bundle)))
        }
    }
}

async fn web_pull_auth_outcome(
    session_generation: u64,
    outcome: AuthSessionOutcome,
    submitted_password: Option<&str>,
    post_password_reset: bool,
) -> SyncWorkerEvent {
    let mut auth = outcome.session;
    let key_bundle = outcome.e2ee_key_bundle;
    let unlocked_key_ctx = if let Some(dek) = outcome.managed_dek {
        let ks_id = papercraft_sync::account_keystore_id(
            auth.server_id.as_deref().unwrap_or(&auth.server_url),
            &auth.user.user_id,
        );
        let _ = web_keystore::store_wrapped_dek(&ks_id, &dek).await;
        Some(AccountKeyContext::new(
            &auth.user.user_id,
            1,
            std::sync::Arc::new(dek),
        ))
    } else if let (Some(bundle), Some(pw)) = (key_bundle.as_ref(), submitted_password) {
        if let Ok(dek) = unwrap_dek_with_password(&auth.user.user_id, bundle, pw) {
            let ks_id = papercraft_sync::account_keystore_id(
                auth.server_id.as_deref().unwrap_or(&auth.server_url),
                &auth.user.user_id,
            );
            let _ = web_keystore::store_wrapped_dek(&ks_id, &dek).await;
            Some(AccountKeyContext::new(
                &auth.user.user_id,
                bundle.key_epoch,
                std::sync::Arc::new(dek),
            ))
        } else {
            None
        }
    } else {
        None
    };

    match pull_with_refresh(&mut auth, 0).await {
        Ok((pull_resp, _)) => {
            let final_pull = if let Some(ref kctx) = unlocked_key_ctx {
                match decrypt_pull_response(kctx, pull_resp) {
                    Ok(dec) => dec,
                    Err(err) => {
                        return SyncWorkerEvent::AuthErr {
                            session_generation,
                            offline: false,
                            message: format!("Could not decrypt account notebooks: {err}"),
                        };
                    }
                }
            } else {
                pull_resp
            };
            SyncWorkerEvent::AuthOk {
                session_generation,
                auth,
                initial_pull: Box::new(final_pull),
                unlocked_key_ctx,
                key_bundle,
                post_password_reset,
            }
        }
        Err(err) => SyncWorkerEvent::AuthErr {
            session_generation,
            offline: matches!(err, SyncError::Network(_)),
            message: friendly_web_error_for_url(&auth.server_url, &err).await,
        },
    }
}

async fn exec_web_register(cmd: SyncWorkerCommand, sink: WebSink<'_>) -> SyncWorkerEvent {
    let SyncWorkerCommand::Register {
        session_generation,
        server_url,
        email,
        username,
        password,
        display_name,
        device_name,
        encryption,
    } = cmd
    else {
        return SyncWorkerEvent::AuthErr {
            session_generation: 0,
            offline: false,
            message: "Invalid registration command.".to_string(),
        };
    };
    let req = match build_register_request(
        &email,
        username.as_deref(),
        password,
        display_name,
        &device_name,
    ) {
        Ok(req) => req,
        Err(message) => {
            return SyncWorkerEvent::AuthErr {
                session_generation,
                offline: false,
                message,
            };
        }
    };
    if let Err(err) = check_web_server_compatibility(&server_url, sink).await {
        return SyncWorkerEvent::AuthErr {
            session_generation,
            offline: matches!(err, SyncError::Network(_)),
            message: friendly_web_auth_error_for_url(&server_url, &err).await,
        };
    }
    let (mut auth, key_ctx, bundle) = match web_register_with_encryption_setup(
        &server_url,
        req,
        &device_name,
        encryption,
    )
    .await
    {
        Ok(parts) => parts,
        Err((err, is_auth)) => {
            let message = if is_auth {
                friendly_web_auth_error_for_url(&server_url, &err).await
            } else {
                friendly_web_error_for_url(&server_url, &err).await
            };
            return SyncWorkerEvent::AuthErr {
                session_generation,
                offline: matches!(err, SyncError::Network(_)),
                message,
            };
        }
    };
    match pull_with_refresh(&mut auth, 0).await {
        Ok((pull_resp, _)) => match decrypt_pull_response(&key_ctx, pull_resp) {
            Ok(dec_pull) => SyncWorkerEvent::AuthOk {
                session_generation,
                auth,
                initial_pull: Box::new(dec_pull),
                unlocked_key_ctx: Some(key_ctx),
                key_bundle: bundle,
                post_password_reset: false,
            },
            Err(err) => SyncWorkerEvent::AuthErr {
                session_generation,
                offline: false,
                message: format!("Could not decrypt initial account state: {err}"),
            },
        },
        Err(err) => SyncWorkerEvent::AuthErr {
            session_generation,
            offline: matches!(err, SyncError::Network(_)),
            message: friendly_web_error_for_url(&auth.server_url, &err).await,
        },
    }
}

async fn exec_web_change_email(
    session_generation: u64,
    mut session: ActiveAccountSession,
    new_email: &str,
    current_password: String,
    storage_ctrl: &web_storage::WebStorageController,
) -> SyncWorkerEvent {
    let before = (
        session.access_token.clone(),
        session.refresh_token.clone(),
        session.last_auth_ms,
    );
    let req = match build_change_email_request(new_email, current_password) {
        Ok(req) => req,
        Err(message) => {
            return SyncWorkerEvent::EmailChangeErr {
                session_generation,
                offline: false,
                unauthorized: false,
                message,
            };
        }
    };
    let server_url = session.server_url.clone();
    match web_change_email_with_refresh(&mut session, &req).await {
        Ok(profile) => {
            session.user = profile;
            if tokens_rotated(&session, &before.0, &before.1, before.2) {
                storage_ctrl.persist_rotated_session_tokens(&session).await;
            }
            SyncWorkerEvent::EmailChanged {
                session_generation,
                updated_session: session,
            }
        }
        Err(err) => SyncWorkerEvent::EmailChangeErr {
            session_generation,
            offline: matches!(err, SyncError::Network(_)),
            unauthorized: matches!(err, SyncError::Unauthorized(_)),
            message: friendly_web_error_for_url(&server_url, &err).await,
        },
    }
}

fn tokens_rotated(
    session: &ActiveAccountSession,
    before_access: &str,
    before_refresh: &str,
    before_auth_ms: i64,
) -> bool {
    session.access_token != before_access
        || session.refresh_token != before_refresh
        || session.last_auth_ms != before_auth_ms
}

async fn exec_web_sync_now(
    session_generation: u64,
    session: ActiveAccountSession,
    batch: SyncBatch,
    key_ctx: Option<AccountKeyContext>,
    storage_ctrl: &web_storage::WebStorageController,
    sink: WebSink<'_>,
) -> SyncWorkerEvent {
    let ws_key = cloud_workspace_key(&session.server_url, &session.user.user_id);
    let lock_name = format!("papercraft:cloud-sync:{ws_key}");
    let tab_id = storage_ctrl.tab_id();
    let ctrl = storage_ctrl.clone();
    let ws_key_lock = ws_key.clone();
    let evt_tx_lock = sink.evt_tx.clone();
    let ctx_lock = sink.ctx.cloned();

    let locked_result = web_locks::try_with_exclusive_lock_if_available(
        &lock_name,
        &tab_id,
        CLOUD_SYNC_LOCK_LEASE_MS,
        move || async move {
            let mut active_session = session;
            if let Some(latest) = ctrl
                .read_latest_cached_session(
                    &active_session.server_url,
                    &active_session.user.user_id,
                )
                .await
                && latest.last_auth_ms >= active_session.last_auth_ms
                && (!latest.access_token.is_empty() || active_session.access_token.is_empty())
            {
                active_session = latest;
            }
            let before_access = active_session.access_token.clone();
            let before_refresh = active_session.refresh_token.clone();
            let before_auth_ms = active_session.last_auth_ms;

            ctrl.broadcast_sync_lifecycle("sync_start", &ws_key_lock, false);
            let inner_sink = WebSink {
                evt_tx: &evt_tx_lock,
                ctx: ctx_lock.as_ref(),
            };
            let cycle_res = match check_web_server_compatibility(
                &active_session.server_url,
                inner_sink,
            )
            .await
            {
                Ok(info) => {
                    run_web_sync_cycle(&mut active_session, &batch, &info, key_ctx.as_ref()).await
                }
                Err(err) => Err((err, HashMap::new())),
            };

            // Persist and broadcast rotated tokens BEFORE releasing `papercraft:cloud-sync`.
            if tokens_rotated(
                &active_session,
                &before_access,
                &before_refresh,
                before_auth_ms,
            ) {
                ctrl.persist_rotated_session_tokens(&active_session).await;
            }
            let had_changes = cycle_res.as_ref().is_ok_and(|o| {
                o.pushed_count > 0
                    || o.pulled_count > 0
                    || o.updated_prefs.is_some()
                    || o.updated_session_state.is_some()
                    || !o.downloaded_folders.is_empty()
            });
            ctrl.broadcast_sync_lifecycle("sync_done", &ws_key_lock, had_changes);

            match cycle_res {
                Ok(outcome) => SyncWorkerEvent::SyncOk {
                    session_generation,
                    outcome: Box::new(outcome),
                },
                Err((err, attempted_push_bases)) => {
                    web_sync_err_event(
                        &active_session.server_url,
                        session_generation,
                        &err,
                        attempted_push_bases,
                    )
                    .await
                }
            }
        },
    )
    .await;

    locked_result.unwrap_or(SyncWorkerEvent::SyncDeferredByPeer { session_generation })
}

#[allow(clippy::too_many_arguments)]
async fn exec_web_watch_changes(
    session_generation: u64,
    mut session: ActiveAccountSession,
    since_cursor: u64,
    prefs_version: u64,
    session_state_version: u64,
    watch_session_state: bool,
    timeout_ms: u64,
    storage_ctrl: &web_storage::WebStorageController,
) -> SyncWorkerEvent {
    if let Some(latest) = storage_ctrl
        .read_latest_cached_session(&session.server_url, &session.user.user_id)
        .await
        && latest.last_auth_ms >= session.last_auth_ms
        && (!latest.access_token.is_empty() || session.access_token.is_empty())
    {
        session = latest;
    }
    let mut url = format!(
        "{}/api/v1/sync/wait?since={since_cursor}&prefs_version={prefs_version}&timeout_ms={timeout_ms}",
        session.server_url
    );
    if watch_session_state {
        url.push_str(&format!(
            "&session_state_version={session_state_version}&watch_session_state=true"
        ));
    }
    match fetch_json::<(), SyncWaitResponse>(&url, "GET", Some(&session.access_token), None).await {
        Ok(resp) => {
            if resp.changed {
                SyncWorkerEvent::RemoteChangesAvailable {
                    session_generation,
                    server_cursor: resp.server_cursor,
                    prefs_version: resp.prefs_version,
                    session_state_version: resp.session_state_version,
                }
            } else {
                SyncWorkerEvent::WatchIdle { session_generation }
            }
        }
        Err(SyncError::Server {
            status: 404 | 405, ..
        }) => SyncWorkerEvent::WatchUnsupported { session_generation },
        Err(SyncError::Unauthorized(_)) => SyncWorkerEvent::WatchErr {
            session_generation,
            offline: false,
            unauthorized: true,
        },
        Err(err) => SyncWorkerEvent::WatchErr {
            session_generation,
            offline: matches!(err, SyncError::Network(_)),
            unauthorized: false,
        },
    }
}

async fn exec_web_login(cmd: SyncWorkerCommand, sink: WebSink<'_>) -> SyncWorkerEvent {
    let SyncWorkerCommand::Login {
        session_generation,
        server_url,
        identifier,
        password,
        device_name,
    } = cmd
    else {
        return SyncWorkerEvent::AuthErr {
            session_generation: 0,
            offline: false,
            message: "Invalid login command.".to_string(),
        };
    };
    let submitted_password = password.clone();
    let req = match build_login_request(&identifier, password, &device_name) {
        Ok(req) => req,
        Err(message) => {
            return SyncWorkerEvent::AuthErr {
                session_generation,
                offline: false,
                message,
            };
        }
    };
    if let Err(err) = check_web_server_compatibility(&server_url, sink).await {
        return SyncWorkerEvent::AuthErr {
            session_generation,
            offline: matches!(err, SyncError::Network(_)),
            message: friendly_web_auth_error_for_url(&server_url, &err).await,
        };
    }
    let outcome =
        match web_auth_with_keys("/api/v1/auth/login", &server_url, &req, &device_name).await {
            Ok(outcome) => outcome,
            Err(SyncError::Server { code, message, .. })
                if code == ERR_CODE_PASSWORD_CHANGE_REQUIRED =>
            {
                return SyncWorkerEvent::PasswordResetRequired {
                    session_generation,
                    identifier,
                    prefill_code: Some(submitted_password.trim().to_string()),
                    message,
                };
            }
            Err(SyncError::Server { code, message, .. })
                if code == ERR_CODE_PASSWORD_RESET_REQUIRED =>
            {
                return SyncWorkerEvent::PasswordResetRequired {
                    session_generation,
                    identifier,
                    prefill_code: None,
                    message,
                };
            }
            Err(err) => {
                return SyncWorkerEvent::AuthErr {
                    session_generation,
                    offline: matches!(err, SyncError::Network(_)),
                    message: friendly_web_auth_error_for_url(&server_url, &err).await,
                };
            }
        };
    web_pull_auth_outcome(
        session_generation,
        outcome,
        Some(&submitted_password),
        false,
    )
    .await
}

async fn exec_web_complete_password_reset(
    cmd: SyncWorkerCommand,
    sink: WebSink<'_>,
) -> SyncWorkerEvent {
    let SyncWorkerCommand::CompletePasswordReset {
        session_generation,
        server_url,
        identifier,
        recovery_code,
        new_password,
        device_name,
    } = cmd
    else {
        return SyncWorkerEvent::AuthErr {
            session_generation: 0,
            offline: false,
            message: "Invalid password reset command.".to_string(),
        };
    };
    let req = match build_complete_password_reset_request(
        &identifier,
        &recovery_code,
        new_password,
        &device_name,
    ) {
        Ok(req) => req,
        Err(message) => {
            return SyncWorkerEvent::AuthErr {
                session_generation,
                offline: false,
                message,
            };
        }
    };
    if let Err(err) = check_web_server_compatibility(&server_url, sink).await {
        return SyncWorkerEvent::AuthErr {
            session_generation,
            offline: matches!(err, SyncError::Network(_)),
            message: friendly_web_auth_error_for_url(&server_url, &err).await,
        };
    }
    let outcome = match web_auth_with_keys(
        "/api/v1/auth/complete-password-reset",
        &server_url,
        &req,
        &device_name,
    )
    .await
    {
        Ok(outcome) => outcome,
        Err(err) => {
            return SyncWorkerEvent::AuthErr {
                session_generation,
                offline: matches!(err, SyncError::Network(_)),
                message: friendly_web_auth_error_for_url(&server_url, &err).await,
            };
        }
    };
    web_pull_auth_outcome(session_generation, outcome, None, true).await
}

async fn exec_web_convert_local_account(
    cmd: SyncWorkerCommand,
    sink: WebSink<'_>,
) -> SyncWorkerEvent {
    let SyncWorkerCommand::ConvertLocalAccount {
        session_generation,
        server_url,
        source_profile_id,
        source_nickname,
        email,
        password,
        device_name,
        upload_batch,
        encryption,
    } = cmd
    else {
        return SyncWorkerEvent::ConvertLocalErr {
            session_generation: 0,
            source_profile_id: String::new(),
            offline: false,
            message: "Invalid conversion command.".to_string(),
        };
    };
    let req =
        match build_register_request(&email, None, password, Some(source_nickname), &device_name) {
            Ok(req) => req,
            Err(message) => {
                return SyncWorkerEvent::ConvertLocalErr {
                    session_generation,
                    source_profile_id,
                    offline: false,
                    message,
                };
            }
        };
    if let Err(err) = check_web_server_compatibility(&server_url, sink).await {
        return web_convert_err_event(
            session_generation,
            &server_url,
            source_profile_id,
            &err,
            true,
        )
        .await;
    }
    let total_docs = upload_batch.local_docs.len();
    let total_steps = total_docs.max(1) + 2;
    emit_web_progress(
        sink.evt_tx,
        sink.ctx,
        SyncWorkerEvent::ConvertLocalProgress {
            session_generation,
            source_profile_id: source_profile_id.clone(),
            stage: "Creating server account...".to_string(),
            completed: 0,
            total: total_steps,
        },
    );

    let (mut auth, key_ctx, bundle) = match web_register_with_encryption_setup(
        &server_url,
        req,
        &device_name,
        encryption,
    )
    .await
    {
        Ok(parts) => parts,
        Err((err, is_auth)) => {
            return web_convert_err_event(
                session_generation,
                &server_url,
                source_profile_id,
                &err,
                is_auth,
            )
            .await;
        }
    };

    emit_web_progress(
        sink.evt_tx,
        sink.ctx,
        SyncWorkerEvent::ConvertLocalProgress {
            session_generation,
            source_profile_id: source_profile_id.clone(),
            stage: format!("Encrypting & uploading notebooks (0/{total_docs})..."),
            completed: 1,
            total: total_steps,
        },
    );

    let mut driver = SyncCycleDriver::new(&upload_batch);
    let mut uploaded_docs = 0usize;
    while let Some(push_req) = driver.next_push_request(&upload_batch) {
        let chunk_docs = push_req.changes.len();
        let (enc_req, enc_meta) = match encrypt_push_request(&key_ctx, push_req) {
            Ok(pair) => pair,
            Err(err) => {
                return SyncWorkerEvent::ConvertLocalErr {
                    session_generation,
                    source_profile_id,
                    offline: false,
                    message: format!("Could not encrypt notebook upload: {err}"),
                };
            }
        };
        let resp = match push_with_refresh(&mut auth, &enc_req).await {
            Ok(resp) => resp,
            Err(err) => {
                return web_convert_err_event(
                    session_generation,
                    &auth.server_url,
                    source_profile_id,
                    &err,
                    false,
                )
                .await;
            }
        };
        let dec_resp = match decrypt_push_response(&key_ctx, resp, &enc_meta) {
            Ok(d) => d,
            Err(err) => {
                return SyncWorkerEvent::ConvertLocalErr {
                    session_generation,
                    source_profile_id,
                    offline: false,
                    message: format!("Could not decrypt server acknowledgement: {err}"),
                };
            }
        };
        driver.record_push_chunk_response(dec_resp, &upload_batch);
        uploaded_docs = uploaded_docs.saturating_add(chunk_docs).min(total_docs);
        let done_step = if total_docs == 0 {
            2
        } else {
            1 + uploaded_docs
        };
        emit_web_progress(
            sink.evt_tx,
            sink.ctx,
            SyncWorkerEvent::ConvertLocalProgress {
                session_generation,
                source_profile_id: source_profile_id.clone(),
                stage: format!(
                    "Encrypting & uploading notebooks ({uploaded_docs}/{total_docs})..."
                ),
                completed: done_step,
                total: total_steps,
            },
        );
    }

    emit_web_progress(
        sink.evt_tx,
        sink.ctx,
        SyncWorkerEvent::ConvertLocalProgress {
            session_generation,
            source_profile_id: source_profile_id.clone(),
            stage: "Finalizing Offline-First cache...".to_string(),
            completed: total_steps.saturating_sub(1),
            total: total_steps,
        },
    );
    match pull_with_refresh(&mut auth, 0).await {
        Ok((pull_resp, _)) => match decrypt_pull_response(&key_ctx, pull_resp) {
            Ok(dec_pull) => SyncWorkerEvent::ConvertLocalOk {
                session_generation,
                source_profile_id,
                auth,
                initial_pull: Box::new(dec_pull),
                unlocked_key_ctx: Some(key_ctx),
                key_bundle: bundle,
            },
            Err(err) => SyncWorkerEvent::ConvertLocalErr {
                session_generation,
                source_profile_id,
                offline: false,
                message: format!("Could not decrypt initial sync pull: {err}"),
            },
        },
        Err(err) => {
            web_convert_err_event(
                session_generation,
                &auth.server_url,
                source_profile_id,
                &err,
                false,
            )
            .await
        }
    }
}

async fn exec_web_update_profile(
    session_generation: u64,
    session: &mut ActiveAccountSession,
    username: Option<String>,
    display_name: Option<String>,
) -> SyncWorkerEvent {
    let req = match build_update_profile_request(username.as_deref(), display_name.as_deref()) {
        Ok(req) => req,
        Err(message) => {
            return SyncWorkerEvent::ProfileUpdateErr {
                session_generation,
                offline: false,
                unauthorized: false,
                message,
            };
        }
    };
    let server_url = session.server_url.clone();
    match web_post_profile_with_refresh(session, "/api/v1/auth/update-profile", &req).await {
        Ok(profile) => {
            session.user = profile;
            SyncWorkerEvent::ProfileUpdated {
                session_generation,
                updated_session: session.clone(),
            }
        }
        Err(err) => SyncWorkerEvent::ProfileUpdateErr {
            session_generation,
            offline: matches!(err, SyncError::Network(_)),
            unauthorized: matches!(err, SyncError::Unauthorized(_)),
            message: friendly_web_error_for_url(&server_url, &err).await,
        },
    }
}

async fn exec_web_change_password(
    session_generation: u64,
    session: &mut ActiveAccountSession,
    current_password: String,
    new_password: String,
    key_ctx: Option<AccountKeyContext>,
    existing_bundle: Option<E2eeKeyBundle>,
) -> SyncWorkerEvent {
    let new_pw_wrap = new_password.clone();
    let mut req = match build_change_password_request(current_password, new_password) {
        Ok(req) => req,
        Err(message) => {
            return SyncWorkerEvent::PasswordChangeErr {
                session_generation,
                offline: false,
                unauthorized: false,
                message,
            };
        }
    };
    let updated_bundle = if let (Some(kctx), Some(bundle)) = (key_ctx, existing_bundle) {
        match rewrap_bundle_with_new_password(
            &session.user.user_id,
            &bundle,
            kctx.dek(),
            &new_pw_wrap,
        ) {
            Ok(b) => {
                req.updated_key_bundle = Some(b.clone());
                Some(b)
            }
            Err(err) => {
                return SyncWorkerEvent::PasswordChangeErr {
                    session_generation,
                    offline: false,
                    unauthorized: false,
                    message: format!("Could not re-wrap encryption key: {err}"),
                };
            }
        }
    } else {
        None
    };
    let server_url = session.server_url.clone();
    match web_post_profile_with_refresh(session, "/api/v1/auth/change-password", &req).await {
        Ok(profile) => {
            session.user = profile;
            SyncWorkerEvent::PasswordChanged {
                session_generation,
                updated_session: session.clone(),
                updated_bundle,
            }
        }
        Err(err) => SyncWorkerEvent::PasswordChangeErr {
            session_generation,
            offline: matches!(err, SyncError::Network(_)),
            unauthorized: matches!(err, SyncError::Unauthorized(_)),
            message: friendly_web_error_for_url(&server_url, &err).await,
        },
    }
}

async fn web_health(server_url: &str) -> Result<ServerInfoResponse, SyncError> {
    let base = normalize_server_url(server_url)?;
    fetch_json::<(), ServerInfoResponse>(&format!("{base}/api/v1/health"), "GET", None, None).await
}

async fn web_sync_err_event(
    server_url: &str,
    session_generation: u64,
    err: &SyncError,
    attempted_push_bases: HashMap<String, DocumentMergeBase>,
) -> SyncWorkerEvent {
    SyncWorkerEvent::SyncErr {
        session_generation,
        offline: matches!(err, SyncError::Network(_)),
        unauthorized: matches!(err, SyncError::Unauthorized(_)),
        message: friendly_web_error_for_url(server_url, err).await,
        attempted_push_bases,
    }
}

async fn web_post_profile_with_refresh<Req: Serialize>(
    session: &mut ActiveAccountSession,
    endpoint: &str,
    req: &Req,
) -> Result<UserProfile, SyncError> {
    let url = format!("{}{endpoint}", session.server_url);
    match fetch_json::<Req, UserProfile>(&url, "POST", Some(&session.access_token), Some(req)).await
    {
        Ok(profile) => Ok(profile),
        Err(SyncError::Unauthorized(_)) => {
            *session = web_refresh(
                &session.server_url,
                &session.refresh_token,
                &session.device_name,
            )
            .await?;
            fetch_json(&url, "POST", Some(&session.access_token), Some(req)).await
        }
        Err(err) => Err(err),
    }
}

async fn web_change_email_with_refresh(
    session: &mut ActiveAccountSession,
    req: &ChangeEmailRequest,
) -> Result<UserProfile, SyncError> {
    let url = format!("{}/api/v1/auth/change-email", session.server_url);
    match fetch_json::<ChangeEmailRequest, UserProfile>(
        &url,
        "POST",
        Some(&session.access_token),
        Some(req),
    )
    .await
    {
        Ok(profile) => Ok(profile),
        Err(SyncError::Unauthorized(_)) => {
            *session = web_refresh(
                &session.server_url,
                &session.refresh_token,
                &session.device_name,
            )
            .await?;
            fetch_json(&url, "POST", Some(&session.access_token), Some(req)).await
        }
        Err(err) => Err(err),
    }
}

async fn web_auth_with_keys<Req: Serialize>(
    endpoint: &str,
    server_url: &str,
    req: &Req,
    device_name: &str,
) -> Result<AuthSessionOutcome, SyncError> {
    let base = normalize_server_url(server_url)?;
    let mut auth: AuthResponse =
        fetch_json(&format!("{base}{endpoint}"), "POST", None, Some(req)).await?;
    let e2ee_key_bundle = auth.e2ee_key_bundle.take();
    let managed_dek = match auth.managed_dek_b64.take().map(zeroize::Zeroizing::new) {
        Some(b64) => {
            Some(decode_dek_b64(b64.as_str()).map_err(|e| SyncError::Crypto(e.to_string()))?)
        }
        None => None,
    };
    let session = session_from_auth(base, auth, device_name);
    Ok(AuthSessionOutcome {
        session,
        e2ee_key_bundle,
        managed_dek,
    })
}

async fn web_refresh(
    server_url: &str,
    refresh_token: &str,
    device_name: &str,
) -> Result<ActiveAccountSession, SyncError> {
    let base = normalize_server_url(server_url)?;
    let body = RefreshRequest {
        refresh_token: refresh_token.to_string(),
    };
    let auth: AuthResponse = fetch_json(
        &format!("{base}/api/v1/auth/refresh"),
        "POST",
        None,
        Some(&body),
    )
    .await?;
    Ok(session_from_auth(base, auth, device_name))
}

async fn yield_to_browser() {
    let Some(window) = web_sys::window() else {
        return;
    };
    let promise = js_sys::Promise::new(&mut |resolve, _reject| {
        let cb: &js_sys::Function = resolve.unchecked_ref();
        let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(cb, 0);
    });
    let _ = JsFuture::from(promise).await;
}

async fn run_web_sync_cycle(
    session: &mut ActiveAccountSession,
    batch: &SyncBatch,
    server_info: &ServerInfoResponse,
    key_ctx: Option<&AccountKeyContext>,
) -> Result<SyncCycleOutcome, (SyncError, HashMap<String, DocumentMergeBase>)> {
    let compat = ServerCompatibilityStatus::evaluate(server_info, env!("CARGO_PKG_VERSION"));
    if compat.is_blocked() {
        return Err((SyncError::IncompatibleServer(compat), HashMap::new()));
    }
    let initial_access = session.access_token.clone();
    yield_to_browser().await;
    let mut driver = SyncCycleDriver::new(batch);
    let mut did_pre_pull = false;

    if !batch.force_overwrite {
        let (raw_pull, _) = pull_with_refresh(session, batch.client_cursor)
            .await
            .map_err(|err| (err, driver.attempted_push_bases()))?;
        let pre_pull = match key_ctx {
            Some(ctx) => decrypt_pull_response(ctx, raw_pull)
                .map_err(|e| (SyncError::Crypto(e.to_string()), HashMap::new()))?,
            None => raw_pull,
        };
        driver.apply_pre_pull(pre_pull, batch);
        did_pre_pull = true;
        yield_to_browser().await;
    }

    while let Some(req) = driver.next_push_request(batch) {
        driver.note_push_dispatched();
        let (wire_req, enc_meta) = match key_ctx {
            Some(ctx) => {
                let (enc, meta) = encrypt_push_request(ctx, req).map_err(|e| {
                    (
                        SyncError::Crypto(e.to_string()),
                        driver.attempted_push_bases(),
                    )
                })?;
                (enc, Some(meta))
            }
            None => (req, None),
        };
        match push_with_refresh(session, &wire_req).await {
            Ok(raw_resp) => {
                let resp = match (key_ctx, enc_meta.as_ref()) {
                    (Some(ctx), Some(meta)) => {
                        decrypt_push_response(ctx, raw_resp, meta).map_err(|e| {
                            (
                                SyncError::Crypto(e.to_string()),
                                driver.attempted_push_bases(),
                            )
                        })?
                    }
                    _ => raw_resp,
                };
                driver.record_push_chunk_response(resp, batch);
            }
            Err(SyncError::Server { status: 409, .. }) if driver.can_retry_http_conflict() => {
                let (raw_pull, _) = pull_with_refresh(session, driver.pull_since_cursor())
                    .await
                    .map_err(|err| (err, driver.attempted_push_bases()))?;
                let pull_resp = match key_ctx {
                    Some(ctx) => decrypt_pull_response(ctx, raw_pull).map_err(|e| {
                        (
                            SyncError::Crypto(e.to_string()),
                            driver.attempted_push_bases(),
                        )
                    })?,
                    None => raw_pull,
                };
                if !driver.apply_http_conflict_pull(pull_resp, batch) {
                    break;
                }
            }
            Err(err) => return Err((err, driver.attempted_push_bases())),
        }
        yield_to_browser().await;
    }

    if !did_pre_pull || driver.needs_final_pull() {
        let (raw_pull, refreshed_on_pull) = pull_with_refresh(session, driver.pull_since_cursor())
            .await
            .map_err(|err| (err, driver.attempted_push_bases()))?;
        let pull_resp = match key_ctx {
            Some(ctx) => decrypt_pull_response(ctx, raw_pull).map_err(|e| {
                (
                    SyncError::Crypto(e.to_string()),
                    driver.attempted_push_bases(),
                )
            })?,
            None => raw_pull,
        };
        let token_changed = refreshed_on_pull || session.access_token != initial_access;
        Ok(driver.finish(pull_resp, token_changed.then(|| session.clone())))
    } else {
        let token_changed = session.access_token != initial_access;
        Ok(driver.finish_from_pre_pull(token_changed.then(|| session.clone())))
    }
}

async fn push_with_refresh(
    session: &mut ActiveAccountSession,
    req: &SyncPushRequest,
) -> Result<SyncPushResponse, SyncError> {
    let url = format!("{}/api/v1/sync/push", session.server_url);
    match fetch_json(&url, "POST", Some(&session.access_token), Some(req)).await {
        Ok(resp) => Ok(resp),
        Err(SyncError::Unauthorized(_)) => {
            *session = web_refresh(
                &session.server_url,
                &session.refresh_token,
                &session.device_name,
            )
            .await?;
            fetch_json(&url, "POST", Some(&session.access_token), Some(req)).await
        }
        Err(err) => Err(err),
    }
}

async fn pull_with_refresh(
    session: &mut ActiveAccountSession,
    since_cursor: u64,
) -> Result<(SyncPullResponse, bool), SyncError> {
    let url = format!(
        "{}/api/v1/sync/pull?since={since_cursor}",
        session.server_url
    );
    match fetch_json::<(), SyncPullResponse>(&url, "GET", Some(&session.access_token), None).await {
        Ok(resp) => Ok((resp, false)),
        Err(SyncError::Unauthorized(_)) => {
            *session = web_refresh(
                &session.server_url,
                &session.refresh_token,
                &session.device_name,
            )
            .await?;
            let resp =
                fetch_json::<(), SyncPullResponse>(&url, "GET", Some(&session.access_token), None)
                    .await?;
            Ok((resp, true))
        }
        Err(err) => Err(err),
    }
}

async fn fetch_json<Req: Serialize, Resp: DeserializeOwned>(
    url: &str,
    method: &str,
    bearer: Option<&str>,
    body: Option<&Req>,
) -> Result<Resp, SyncError> {
    let window = web_sys::window()
        .ok_or_else(|| SyncError::Network("browser window unavailable".to_string()))?;
    let headers = web_sys::Headers::new()
        .map_err(|_| SyncError::Network("failed creating HTTP headers".to_string()))?;
    let _ = headers.set("Accept", "application/json");
    if body.is_some() {
        let _ = headers.set("Content-Type", "application/json");
    }
    if let Some(tok) = bearer {
        let _ = headers.set("Authorization", &format!("Bearer {tok}"));
    }

    let init = web_sys::RequestInit::new();
    init.set_method(method);
    init.set_mode(web_sys::RequestMode::Cors);
    init.set_headers(&headers);
    if let Some(payload) = body {
        let raw_json = serde_json::to_string(payload)
            .map_err(|e| SyncError::InvalidResponse(format!("JSON encode failed: {e}")))?;
        init.set_body(&JsValue::from_str(&raw_json));
    }

    let request = web_sys::Request::new_with_str_and_init(url, &init)
        .map_err(|e| SyncError::Network(js_error_message(&e)))?;
    let resp_val = JsFuture::from(window.fetch_with_request(&request))
        .await
        .map_err(|e| SyncError::Network(js_error_message(&e)))?;
    let resp = resp_val
        .dyn_into::<web_sys::Response>()
        .map_err(|_| SyncError::InvalidResponse("invalid fetch Response object".to_string()))?;

    let status = resp.status();
    let text_promise = resp
        .text()
        .map_err(|e| SyncError::Network(js_error_message(&e)))?;
    let raw_text = JsFuture::from(text_promise)
        .await
        .map_err(|e| SyncError::Network(js_error_message(&e)))?
        .as_string()
        .unwrap_or_default();

    if (200..300).contains(&status) {
        return serde_json::from_str::<Resp>(&raw_text)
            .map_err(|e| SyncError::InvalidResponse(format!("malformed JSON payload: {e}")));
    }

    Err(parse_error_response(status, &raw_text))
}

fn parse_error_response(status: u16, raw: &str) -> SyncError {
    let (code, message) = match serde_json::from_str::<ApiErrorBody>(raw) {
        Ok(err) => (err.code, err.message),
        Err(_) if status == 413 => (
            "payload_too_large".to_string(),
            "Upload batch exceeds the server request size limit.".to_string(),
        ),
        Err(_) => (
            format!("http_{status}"),
            format!("Server returned HTTP status {status}."),
        ),
    };
    if status == 401 {
        SyncError::Unauthorized(message)
    } else {
        SyncError::Server {
            status,
            code,
            message,
        }
    }
}

fn session_from_auth(
    server_url: String,
    auth: AuthResponse,
    device_name: &str,
) -> ActiveAccountSession {
    let server_id = auth.server_id.as_deref().and_then(sanitize_server_id);
    ActiveAccountSession {
        server_url,
        user: auth.user,
        access_token: auth.access_token,
        refresh_token: auth.refresh_token,
        access_expires_at_ms: auth.expires_at_ms,
        refresh_expires_at_ms: auth.refresh_expires_at_ms,
        device_name: device_name.to_string(),
        last_auth_ms: now_unix_ms(),
        server_id,
    }
}

fn js_error_message(err: &JsValue) -> String {
    err.as_string()
        .or_else(|| {
            js_sys::Reflect::get(err, &JsValue::from_str("message"))
                .ok()
                .and_then(|v| v.as_string())
        })
        .unwrap_or_else(|| "browser network request failed".to_string())
}

async fn query_permission_state(permissions: &JsValue, name: &str) -> Option<String> {
    let query_fn = js_sys::Reflect::get(permissions, &JsValue::from_str("query"))
        .ok()?
        .dyn_into::<js_sys::Function>()
        .ok()?;
    let descriptor = js_sys::Object::new();
    js_sys::Reflect::set(
        &descriptor,
        &JsValue::from_str("name"),
        &JsValue::from_str(name),
    )
    .ok()?;
    let promise_val = query_fn.call1(permissions, &descriptor).ok()?;
    let promise: js_sys::Promise = promise_val.dyn_into().ok()?;
    let status_val = JsFuture::from(promise).await.ok()?;
    js_sys::Reflect::get(&status_val, &JsValue::from_str("state"))
        .ok()
        .and_then(|v| v.as_string())
}

async fn browser_local_network_permission_error(server_url: &str) -> Option<String> {
    let (primary_name, primary_kind) = match classify_local_network_target(server_url) {
        LocalNetworkTarget::Loopback => ("loopback-network", LocalNetworkPermissionKind::Loopback),
        LocalNetworkTarget::PrivateNetwork => {
            ("local-network", LocalNetworkPermissionKind::LocalNetwork)
        }
        LocalNetworkTarget::Public => return None,
    };
    let window = web_sys::window()?;
    let navigator = JsValue::from(window.navigator());
    let permissions = js_sys::Reflect::get(&navigator, &JsValue::from_str("permissions")).ok()?;
    if permissions.is_undefined() || permissions.is_null() {
        return None;
    }
    if let Some(state) = query_permission_state(&permissions, primary_name).await {
        return browser_permission_error_message(&state, primary_kind);
    }
    let fallback_state = query_permission_state(&permissions, "local-network-access").await?;
    browser_permission_error_message(
        &fallback_state,
        LocalNetworkPermissionKind::LocalNetworkAccess,
    )
}

async fn friendly_web_auth_error_for_url(server_url: &str, err: &SyncError) -> String {
    match err {
        SyncError::Unauthorized(msg) if !msg.trim().is_empty() => msg.clone(),
        _ => friendly_web_error_for_url(server_url, err).await,
    }
}

async fn friendly_web_error_for_url(server_url: &str, err: &SyncError) -> String {
    if matches!(err, SyncError::Network(_))
        && let Some(perm_msg) = browser_local_network_permission_error(server_url).await
    {
        return perm_msg;
    }
    friendly_web_error(err)
}

fn friendly_web_error(err: &SyncError) -> String {
    match err {
        SyncError::Network(_) => {
            "Server is currently unreachable. Verify it is running, reachable, and allows browser requests."
                .to_string()
        }
        SyncError::Unauthorized(_) => {
            "Session expired or unauthorized. Please sign in again.".to_string()
        }
        SyncError::Server { message, .. } => message.clone(),
        SyncError::Protocol(p) => p.to_string(),
        SyncError::IncompatibleServer(status) => status.to_string(),
        SyncError::Io(msg) | SyncError::InvalidResponse(msg) => msg.clone(),
        SyncError::Crypto(msg) => format!("Encryption error: {msg}"),
        SyncError::EncryptionLocked => {
            "Unlock this synced account with your password or recovery key to resume syncing."
                .to_string()
        }
    }
}

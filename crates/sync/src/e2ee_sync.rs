//! Client-side zero-knowledge wire codec sealing/opening sync payloads around `SyncCycleDriver`.

use std::collections::HashMap;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64_STD;
use papercraft_doc::{Document, UserStudioConfig};
use papercraft_format::{load_document_bytes, save_document_bytes};
use papercraft_sync_protocol::{
    LocalFolderChange, LocalNotebookChange, LocalPrefsPush, RemoteFolderRecord,
    RemoteNotebookRecord, RemotePrefsRecord, SyncPullResponse, SyncPushRequest, SyncPushResponse,
    canonical_document_all_hashes, canonical_prefs_hash, sha256_hex,
};
use serde::{Deserialize, Serialize};

use crate::crypto::{AccountKeyContext, ArtifactKind, CryptoError};

#[derive(Clone, Debug, Serialize, Deserialize)]
struct FolderSecretPayload {
    path: String,
    #[serde(default)]
    color_hex: Option<String>,
}

/// Local plaintext hash side-table retained solely in client memory while an encrypted push is
/// in flight so `SyncPushResponse::accepted` restores plaintext hashes into `SyncManifest`.
#[derive(Clone, Debug, Default)]
pub struct EncryptedPushMeta {
    pub notebook_hashes: HashMap<String, (String, String, String)>,
    pub prefs_plaintext_hash: Option<String>,
}

/// Encrypts a plaintext [`SyncPushRequest`] into opaque `PCE1` ciphertext blobs so the server
/// never sees notebook titles, documents, folder names, studio preferences, or plaintext hashes.
pub fn encrypt_push_request(
    ctx: &AccountKeyContext,
    req: SyncPushRequest,
) -> Result<(SyncPushRequest, EncryptedPushMeta), CryptoError> {
    let mut meta = EncryptedPushMeta::default();
    let mut changes = Vec::with_capacity(req.changes.len());
    for change in req.changes {
        if change.deleted {
            changes.push(LocalNotebookChange {
                notebook_id: change.notebook_id,
                base_version: change.base_version,
                deleted: true,
                updated_at_ms: change.updated_at_ms,
                deleted_at_ms: change.deleted_at_ms,
                content_hash: "deleted".to_string(),
                body_hash: String::new(),
                meta_hash: String::new(),
                meta_updated_at_ms: change.deleted_at_ms.unwrap_or(change.updated_at_ms),
                document: None,
                encrypted_blob_b64: None,
                ciphertext_sha256: None,
            });
            continue;
        }
        let doc = change.document.as_ref().ok_or_else(|| {
            CryptoError::InvalidEnvelope(format!(
                "missing document payload for notebook `{}`",
                change.notebook_id
            ))
        })?;
        meta.notebook_hashes.insert(
            change.notebook_id.clone(),
            (
                change.content_hash.clone(),
                change.body_hash.clone(),
                change.meta_hash.clone(),
            ),
        );
        let plain_bytes = save_document_bytes(doc)
            .map_err(|err| CryptoError::Encrypt(format!("encoding notebook failed: {err}")))?;
        let sealed = ctx.seal(
            ArtifactKind::ServerNotebookBlob,
            &change.notebook_id,
            &plain_bytes,
        )?;
        let ct_hash = sha256_hex(&sealed);
        changes.push(LocalNotebookChange {
            notebook_id: change.notebook_id,
            base_version: change.base_version,
            deleted: false,
            updated_at_ms: change.updated_at_ms,
            deleted_at_ms: None,
            content_hash: ct_hash.clone(),
            body_hash: String::new(),
            meta_hash: String::new(),
            meta_updated_at_ms: 0,
            document: None,
            encrypted_blob_b64: Some(BASE64_STD.encode(&sealed)),
            ciphertext_sha256: Some(ct_hash),
        });
    }

    let mut folders = Vec::with_capacity(req.folders.len());
    for folder in req.folders {
        if folder.deleted {
            folders.push(LocalFolderChange {
                folder_id: folder.folder_id,
                base_version: folder.base_version,
                path: String::new(),
                color_hex: None,
                deleted: true,
                updated_at_ms: folder.updated_at_ms,
                deleted_at_ms: folder.deleted_at_ms,
                encrypted_payload_b64: None,
                ciphertext_sha256: None,
            });
            continue;
        }
        let payload = serde_json::to_vec(&FolderSecretPayload {
            path: folder.path,
            color_hex: folder.color_hex,
        })
        .map_err(|err| CryptoError::Encrypt(format!("encoding folder failed: {err}")))?;
        let sealed = ctx.seal(
            ArtifactKind::ServerFolderPayload,
            &folder.folder_id,
            &payload,
        )?;
        let ct_hash = sha256_hex(&sealed);
        folders.push(LocalFolderChange {
            folder_id: folder.folder_id,
            base_version: folder.base_version,
            path: String::new(),
            color_hex: None,
            deleted: false,
            updated_at_ms: folder.updated_at_ms,
            deleted_at_ms: None,
            encrypted_payload_b64: Some(BASE64_STD.encode(&sealed)),
            ciphertext_sha256: Some(ct_hash),
        });
    }

    let studio_prefs = match req.studio_prefs {
        Some(prefs_push) => {
            meta.prefs_plaintext_hash = Some(prefs_push.content_hash.clone());
            let plain_json = match prefs_push.prefs {
                Some(p) => serde_json::to_vec(&p)
                    .map_err(|err| CryptoError::Encrypt(format!("encoding prefs failed: {err}")))?,
                None => return Err(CryptoError::InvalidEnvelope("missing prefs payload".into())),
            };
            let sealed = ctx.seal(ArtifactKind::ServerPrefsBlob, "studio_prefs", &plain_json)?;
            let ct_hash = sha256_hex(&sealed);
            Some(LocalPrefsPush {
                base_version: prefs_push.base_version,
                content_hash: ct_hash.clone(),
                prefs: None,
                encrypted_prefs_b64: Some(BASE64_STD.encode(&sealed)),
                ciphertext_sha256: Some(ct_hash),
            })
        }
        None => None,
    };

    Ok((
        SyncPushRequest {
            client_cursor: req.client_cursor,
            device_name: req.device_name,
            changes,
            folders,
            studio_prefs,
            force_overwrite: req.force_overwrite,
        },
        meta,
    ))
}

/// Decrypts an incoming [`SyncPullResponse`] in place strictly in client memory.
pub fn decrypt_pull_response(
    ctx: &AccountKeyContext,
    mut resp: SyncPullResponse,
) -> Result<SyncPullResponse, CryptoError> {
    let mut decrypted_nbs = Vec::with_capacity(resp.notebooks.len());
    for rec in resp.notebooks {
        decrypted_nbs.push(decrypt_notebook_record(ctx, rec)?);
    }
    resp.notebooks = decrypted_nbs;

    let mut decrypted_folders = Vec::with_capacity(resp.folders.len());
    for folder in resp.folders {
        decrypted_folders.push(decrypt_folder_record(ctx, folder)?);
    }
    resp.folders = decrypted_folders;

    if let Some(prefs_rec) = resp.studio_prefs {
        resp.studio_prefs = Some(decrypt_prefs_record(ctx, prefs_rec)?);
    }
    Ok(resp)
}

/// Restores local plaintext hashes onto accepted uploads and decrypts conflict records returned
/// by `POST /api/v1/sync/push`.
pub fn decrypt_push_response(
    ctx: &AccountKeyContext,
    mut resp: SyncPushResponse,
    meta: &EncryptedPushMeta,
) -> Result<SyncPushResponse, CryptoError> {
    for acc in &mut resp.accepted {
        if !acc.deleted
            && let Some((content_hash, body_hash, meta_hash)) =
                meta.notebook_hashes.get(&acc.notebook_id)
        {
            acc.content_hash = content_hash.clone();
            acc.body_hash = body_hash.clone();
            acc.meta_hash = meta_hash.clone();
        }
    }

    let mut decrypted_conflicts = Vec::with_capacity(resp.conflicts.len());
    for mut conflict in resp.conflicts {
        conflict.server_record = decrypt_notebook_record(ctx, conflict.server_record)?;
        decrypted_conflicts.push(conflict);
    }
    resp.conflicts = decrypted_conflicts;

    let mut decrypted_folder_conflicts = Vec::with_capacity(resp.folder_conflicts.len());
    for fc in resp.folder_conflicts {
        decrypted_folder_conflicts.push(decrypt_folder_record(ctx, fc)?);
    }
    resp.folder_conflicts = decrypted_folder_conflicts;

    if let Some(prefs_conflict) = resp.prefs_conflict {
        resp.prefs_conflict = Some(decrypt_prefs_record(ctx, prefs_conflict)?);
    }
    Ok(resp)
}

fn decrypt_notebook_record(
    ctx: &AccountKeyContext,
    mut rec: RemoteNotebookRecord,
) -> Result<RemoteNotebookRecord, CryptoError> {
    if rec.deleted {
        return Ok(rec);
    }
    if let Some(ref b64) = rec.encrypted_blob_b64 {
        let sealed = BASE64_STD
            .decode(b64.as_bytes())
            .map_err(|_| CryptoError::InvalidEnvelope("malformed encrypted_blob_b64".into()))?;
        let plain = ctx.open(ArtifactKind::ServerNotebookBlob, &rec.notebook_id, &sealed)?;
        let mut doc: Document = load_document_bytes(&plain)
            .map_err(|err| CryptoError::InvalidEnvelope(format!("invalid inner .pcraft: {err}")))?;
        doc.sync_active_to_pages();
        doc.load_active_from_pages();
        let hashes = canonical_document_all_hashes(&doc);
        rec.title = doc.title.clone();
        rec.content_hash = hashes.content_hash;
        rec.body_hash = hashes.body_hash;
        rec.meta_hash = hashes.meta_hash;
        rec.meta_updated_at_ms = doc.meta_updated_at_ms;
        rec.document = Some(doc);
        rec.encrypted_blob_b64 = None;
        return Ok(rec);
    }
    // Allow legacy plaintext records during `Upgrading` transition pull.
    Ok(rec)
}

fn decrypt_folder_record(
    ctx: &AccountKeyContext,
    mut rec: RemoteFolderRecord,
) -> Result<RemoteFolderRecord, CryptoError> {
    if rec.deleted {
        return Ok(rec);
    }
    if let Some(ref b64) = rec.encrypted_payload_b64 {
        let sealed = BASE64_STD
            .decode(b64.as_bytes())
            .map_err(|_| CryptoError::InvalidEnvelope("malformed encrypted_payload_b64".into()))?;
        let plain = ctx.open(ArtifactKind::ServerFolderPayload, &rec.folder_id, &sealed)?;
        let payload: FolderSecretPayload = serde_json::from_slice(&plain).map_err(|err| {
            CryptoError::InvalidEnvelope(format!("invalid inner folder payload: {err}"))
        })?;
        rec.path = payload.path;
        rec.color_hex = payload.color_hex;
        rec.encrypted_payload_b64 = None;
    }
    Ok(rec)
}

fn decrypt_prefs_record(
    ctx: &AccountKeyContext,
    mut rec: RemotePrefsRecord,
) -> Result<RemotePrefsRecord, CryptoError> {
    if let Some(ref b64) = rec.encrypted_prefs_b64 {
        let sealed = BASE64_STD
            .decode(b64.as_bytes())
            .map_err(|_| CryptoError::InvalidEnvelope("malformed encrypted_prefs_b64".into()))?;
        let plain = ctx.open(ArtifactKind::ServerPrefsBlob, "studio_prefs", &sealed)?;
        let prefs: UserStudioConfig = serde_json::from_slice(&plain)
            .map_err(|err| CryptoError::InvalidEnvelope(format!("invalid inner prefs: {err}")))?;
        let clean = prefs.sanitized();
        rec.content_hash = canonical_prefs_hash(&clean);
        rec.prefs = Some(clean);
        rec.encrypted_prefs_b64 = None;
    }
    Ok(rec)
}

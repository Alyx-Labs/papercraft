//! Transparent `PCE1` encryption wrapper around any [`LocalNotebookRepository`] backend.

use std::path::Path;
use std::sync::Arc;

use crate::crypto::{AccountKeyContext, ArtifactKind, CryptoError, is_pce1_envelope};
use crate::repository::{
    FileDiskStamp, LocalNotebookRepository, RepositoryArea, RepositoryFileEntry,
    STUDIO_PREFS_FILENAME, StorageError, is_notebook_filename, is_secret_or_lock_filename,
};
use crate::types::{SYNC_MANIFEST_FILE, StorageLocation};

/// Suffix used temporarily for rollback backups during in-place account encryption.
pub const E2EE_MIGRATION_BACKUP_SUFFIX: &str = ".e2ee_bak";

/// Encrypts notebooks, trash, `studio_prefs.json`, and `sync_manifest.json` transparently while
/// delegating atomic writes, directory listing, and SAF/bookmark storage to `inner`.
pub struct EncryptedNotebookRepository {
    inner: Arc<dyn LocalNotebookRepository>,
    ctx: AccountKeyContext,
}

impl std::fmt::Debug for EncryptedNotebookRepository {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EncryptedNotebookRepository")
            .field("location", self.inner.location())
            .field("account_tag", &self.ctx.account_tag_hex())
            .field("key_epoch", &self.ctx.key_epoch)
            .finish()
    }
}

impl EncryptedNotebookRepository {
    #[must_use]
    pub fn new(inner: Arc<dyn LocalNotebookRepository>, ctx: AccountKeyContext) -> Self {
        Self { inner, ctx }
    }

    #[must_use]
    pub fn inner(&self) -> &Arc<dyn LocalNotebookRepository> {
        &self.inner
    }

    #[must_use]
    pub fn key_context(&self) -> &AccountKeyContext {
        &self.ctx
    }
}

/// Maps a workspace file to its authenticated `(ArtifactKind, entity_id)` tuple.
///
/// Local `.pcraft` files bind `entity_id = ""` so OS/SAF renames between `Root` and `Trash` or
/// duplicate filename remaps preserve valid envelopes without re-encryption while strictly
/// preventing cross-account or cross-artifact substitution.
fn artifact_spec(area: RepositoryArea, name: &str) -> Option<(ArtifactKind, &'static str)> {
    match area {
        RepositoryArea::Root if name.eq_ignore_ascii_case(STUDIO_PREFS_FILENAME) => {
            Some((ArtifactKind::StudioPrefs, STUDIO_PREFS_FILENAME))
        }
        RepositoryArea::Root if name.eq_ignore_ascii_case(SYNC_MANIFEST_FILE) => {
            Some((ArtifactKind::SyncManifest, SYNC_MANIFEST_FILE))
        }
        RepositoryArea::Root | RepositoryArea::Trash if is_notebook_filename(name) => {
            Some((ArtifactKind::LocalNotebook, ""))
        }
        _ => None,
    }
}

fn map_crypto_err(err: CryptoError) -> StorageError {
    match err {
        CryptoError::WrongAccount => StorageError::WrongAccount(err.to_string()),
        CryptoError::InvalidEnvelope(msg) => StorageError::Corrupt(msg),
        CryptoError::DecryptFailed => StorageError::Corrupt(err.to_string()),
        other => StorageError::Io(other.to_string()),
    }
}

impl LocalNotebookRepository for EncryptedNotebookRepository {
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
        let raw = self.inner.read_bytes(area, name)?;
        let Some((kind, entity_id)) = artifact_spec(area, name) else {
            return Ok(raw);
        };
        if !is_pce1_envelope(&raw) {
            return Err(StorageError::Corrupt(format!(
                "file `{name}` is not encrypted for this synced account"
            )));
        }
        self.ctx.open(kind, entity_id, &raw).map_err(map_crypto_err)
    }

    fn write_bytes_atomic(
        &self,
        area: RepositoryArea,
        name: &str,
        bytes: &[u8],
    ) -> Result<FileDiskStamp, StorageError> {
        let Some((kind, entity_id)) = artifact_spec(area, name) else {
            return self.inner.write_bytes_atomic(area, name, bytes);
        };
        let sealed = self
            .ctx
            .seal(kind, entity_id, bytes)
            .map_err(map_crypto_err)?;
        self.inner.write_bytes_atomic(area, name, &sealed)
    }

    fn remove_file(&self, area: RepositoryArea, name: &str) -> Result<(), StorageError> {
        self.inner.remove_file(area, name)
    }

    fn rename_file(
        &self,
        src_area: RepositoryArea,
        src_name: &str,
        dst_area: RepositoryArea,
        dst_name: &str,
    ) -> Result<(), StorageError> {
        self.inner
            .rename_file(src_area, src_name, dst_area, dst_name)
    }

    fn exists(&self, area: RepositoryArea, name: &str) -> bool {
        self.inner.exists(area, name)
    }

    fn sweep_stale_temp_files(&self, area: RepositoryArea) {
        self.inner.sweep_stale_temp_files(area);
    }

    fn key_context(&self) -> Option<&AccountKeyContext> {
        Some(&self.ctx)
    }

    fn is_encrypted(&self) -> bool {
        true
    }
}

/// Summary returned after encrypting an account's local repository in place.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InPlaceEncryptOutcome {
    pub encrypted_files: usize,
    pub skipped_already_encrypted: usize,
    pub total_bytes: u64,
}

/// Atomically encrypts every plaintext PaperCraft file inside `repo` in place using `ctx`.
///
/// Uses per-file sibling `.e2ee_bak` backups so large libraries never double RAM usage and any
/// I/O error rolls back every touched file cleanly to its original plaintext bytes.
pub fn encrypt_repository_in_place<FProgress>(
    repo: &dyn LocalNotebookRepository,
    ctx: &AccountKeyContext,
    on_progress: &mut FProgress,
) -> Result<InPlaceEncryptOutcome, StorageError>
where
    FProgress: FnMut(usize, usize, &str),
{
    repo.verify_writable()?;
    let mut targets: Vec<(RepositoryArea, String, ArtifactKind, &'static str)> = Vec::new();
    for area in [RepositoryArea::Root, RepositoryArea::Trash] {
        let entries = repo.list_entries(area)?;
        for entry in entries {
            if entry.is_dir || entry.is_symlink || is_secret_or_lock_filename(&entry.name) {
                continue;
            }
            if let Some((kind, entity_id)) = artifact_spec(area, &entry.name) {
                targets.push((area, entry.name, kind, entity_id));
            }
        }
    }

    let total = targets.len();
    let mut outcome = InPlaceEncryptOutcome::default();
    let mut backups: Vec<(RepositoryArea, String, String)> = Vec::new();

    for (idx, (area, name, kind, entity_id)) in targets.iter().enumerate() {
        on_progress(idx, total, name);
        let original = match repo.read_bytes(*area, name) {
            Ok(b) => b,
            Err(err) => {
                rollback_backups(repo, &backups);
                return Err(err);
            }
        };
        if is_pce1_envelope(&original) {
            match ctx.open(*kind, entity_id, &original) {
                Ok(_) => {
                    outcome.skipped_already_encrypted =
                        outcome.skipped_already_encrypted.saturating_add(1);
                    outcome.total_bytes = outcome.total_bytes.saturating_add(original.len() as u64);
                    continue;
                }
                Err(err) => {
                    rollback_backups(repo, &backups);
                    return Err(map_crypto_err(err));
                }
            }
        }

        let backup_name = format!("{name}{E2EE_MIGRATION_BACKUP_SUFFIX}");
        if let Err(err) = repo.write_bytes_atomic(*area, &backup_name, &original) {
            let _ = repo.remove_file(*area, &backup_name);
            rollback_backups(repo, &backups);
            return Err(err);
        }
        backups.push((*area, name.clone(), backup_name));

        let sealed = match ctx.seal(*kind, entity_id, &original) {
            Ok(s) => s,
            Err(err) => {
                rollback_backups(repo, &backups);
                return Err(map_crypto_err(err));
            }
        };
        if let Err(err) = repo.write_bytes_atomic(*area, name, &sealed) {
            rollback_backups(repo, &backups);
            return Err(err);
        }
        let verified = match repo.read_bytes(*area, name) {
            Ok(v) => v,
            Err(err) => {
                rollback_backups(repo, &backups);
                return Err(err);
            }
        };
        let decrypted = match ctx.open(*kind, entity_id, &verified) {
            Ok(d) => d,
            Err(err) => {
                rollback_backups(repo, &backups);
                return Err(map_crypto_err(err));
            }
        };
        if decrypted != original {
            rollback_backups(repo, &backups);
            return Err(StorageError::VerificationFailed(format!(
                "encrypted verification mismatch for `{name}`"
            )));
        }
        outcome.encrypted_files = outcome.encrypted_files.saturating_add(1);
        outcome.total_bytes = outcome.total_bytes.saturating_add(sealed.len() as u64);
    }

    for (area, _, backup_name) in backups {
        let _ = repo.remove_file(area, &backup_name);
    }
    on_progress(total, total, "Encryption complete");
    Ok(outcome)
}

/// Atomically encrypts any genuine unencrypted PaperCraft artifacts left on disk (for example,
/// after an interrupted local-to-sync conversion) while leaving already-encrypted (`PCE1`),
/// wrong-account, and corrupted files completely untouched for normal repository isolation.
pub fn encrypt_unencrypted_legacy_files_in_place(
    repo: &dyn LocalNotebookRepository,
    ctx: &AccountKeyContext,
) -> Result<InPlaceEncryptOutcome, StorageError> {
    let mut targets: Vec<(RepositoryArea, String, ArtifactKind, &'static str, Vec<u8>)> =
        Vec::new();
    for area in [RepositoryArea::Root, RepositoryArea::Trash] {
        let entries = repo.list_entries(area)?;
        for entry in entries {
            if entry.is_dir || entry.is_symlink || is_secret_or_lock_filename(&entry.name) {
                continue;
            }
            let Some((kind, entity_id)) = artifact_spec(area, &entry.name) else {
                continue;
            };
            let Ok(original) = repo.read_bytes(area, &entry.name) else {
                continue;
            };
            if is_pce1_envelope(&original) {
                continue;
            }
            if !looks_like_plaintext_papercraft_artifact(kind, &original) {
                continue;
            }
            targets.push((area, entry.name, kind, entity_id, original));
        }
    }
    if targets.is_empty() {
        return Ok(InPlaceEncryptOutcome::default());
    }

    repo.verify_writable()?;
    let mut outcome = InPlaceEncryptOutcome::default();
    let mut backups: Vec<(RepositoryArea, String, String)> = Vec::new();

    for (area, name, kind, entity_id, original) in targets {
        let backup_name = format!("{name}{E2EE_MIGRATION_BACKUP_SUFFIX}");
        if let Err(err) = repo.write_bytes_atomic(area, &backup_name, &original) {
            let _ = repo.remove_file(area, &backup_name);
            rollback_backups(repo, &backups);
            return Err(err);
        }
        backups.push((area, name.clone(), backup_name));

        let sealed = match ctx.seal(kind, entity_id, &original) {
            Ok(s) => s,
            Err(err) => {
                rollback_backups(repo, &backups);
                return Err(map_crypto_err(err));
            }
        };
        if let Err(err) = repo.write_bytes_atomic(area, &name, &sealed) {
            rollback_backups(repo, &backups);
            return Err(err);
        }
        let verified = match repo.read_bytes(area, &name) {
            Ok(v) => v,
            Err(err) => {
                rollback_backups(repo, &backups);
                return Err(err);
            }
        };
        let decrypted = match ctx.open(kind, entity_id, &verified) {
            Ok(d) => d,
            Err(err) => {
                rollback_backups(repo, &backups);
                return Err(map_crypto_err(err));
            }
        };
        if decrypted != original {
            rollback_backups(repo, &backups);
            return Err(StorageError::VerificationFailed(format!(
                "encrypted verification mismatch for `{name}`"
            )));
        }
        outcome.encrypted_files = outcome.encrypted_files.saturating_add(1);
        outcome.total_bytes = outcome.total_bytes.saturating_add(sealed.len() as u64);
    }

    for (area, _, backup_name) in backups {
        let _ = repo.remove_file(area, &backup_name);
    }
    Ok(outcome)
}

fn looks_like_plaintext_papercraft_artifact(kind: ArtifactKind, bytes: &[u8]) -> bool {
    let trimmed = bytes
        .iter()
        .copied()
        .skip_while(|b| b.is_ascii_whitespace())
        .take(4)
        .collect::<Vec<u8>>();
    match kind {
        ArtifactKind::StudioPrefs | ArtifactKind::SyncManifest => {
            trimmed.first() == Some(&b'{')
                && serde_json::from_slice::<serde_json::Value>(bytes).is_ok()
        }
        ArtifactKind::LocalNotebook => {
            bytes.starts_with(b"PCFT")
                || (trimmed.first() == Some(&b'{')
                    && serde_json::from_slice::<serde_json::Value>(bytes).is_ok())
        }
        _ => false,
    }
}

fn rollback_backups(
    repo: &dyn LocalNotebookRepository,
    backups: &[(RepositoryArea, String, String)],
) {
    for (area, original_name, backup_name) in backups.iter().rev() {
        if let Ok(orig_bytes) = repo.read_bytes(*area, backup_name) {
            let _ = repo.write_bytes_atomic(*area, original_name, &orig_bytes);
        }
        let _ = repo.remove_file(*area, backup_name);
    }
}

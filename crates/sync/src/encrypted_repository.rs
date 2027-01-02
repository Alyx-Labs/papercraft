//! Transparent `PCE1` encryption wrapper around any [`LocalNotebookRepository`] backend.

use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;

use crate::crypto::{AccountKeyContext, ArtifactKind, CryptoError, is_pce1_envelope};
use crate::repository::{
    ENCRYPTED_FILE_SUFFIX, ENCRYPTED_README_FILENAME, FileDiskStamp, LocalNotebookRepository,
    RepositoryArea, RepositoryFileEntry, STUDIO_PREFS_FILENAME, StorageError, is_notebook_filename,
    is_secret_or_lock_filename, strip_encrypted_suffix,
};
use crate::types::{SYNC_MANIFEST_FILE, StorageLocation};

/// Suffix used temporarily for rollback backups during in-place account encryption.
pub const E2EE_MIGRATION_BACKUP_SUFFIX: &str = ".e2ee_bak";

/// Plain UTF-8 informational file placed inside encrypted synced account folders.
pub const ENCRYPTED_README_CONTENT: &str = "\
PaperCraft Encrypted Sync Folder\n\
================================\n\
\n\
This folder stores encrypted files (*.pcraft.enc, *.json.enc) managed by a synced PaperCraft account.\n\
These files cannot be opened or imported directly outside that account.\n\
\n\
To back up, share, or move your notebooks to another account or device:\n\
Open your account in PaperCraft and use Export (.pcraft, PDF, images, or a full .pcraftpkg backup).\n\
\n\
Do not manually rename or edit files in this folder while PaperCraft is running.\n";

/// Creates or refreshes `README_ENCRYPTED.txt` inside an encrypted synced account folder.
pub fn ensure_encrypted_readme(repo: &dyn LocalNotebookRepository) -> Result<(), StorageError> {
    let desired = ENCRYPTED_README_CONTENT.as_bytes();
    if let Ok(existing) = repo.read_bytes(RepositoryArea::Root, ENCRYPTED_README_FILENAME)
        && existing == desired
    {
        return Ok(());
    }
    repo.write_bytes_atomic(RepositoryArea::Root, ENCRYPTED_README_FILENAME, desired)?;
    Ok(())
}

/// Encrypts notebooks (`*.pcraft.enc`), trash (`*.pcraft.enc`), `studio_prefs.json.enc`, and
/// `sync_manifest.json.enc` transparently while exposing canonical logical filenames to callers
/// and delegating atomic writes, directory listing, and SAF/bookmark storage to `inner`.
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

/// Maps a logical or `.enc`-suffixed workspace file to its authenticated `(ArtifactKind, entity_id)` tuple.
///
/// Local `.pcraft` files bind `entity_id = ""` so OS/SAF renames between `Root` and `Trash` or
/// duplicate filename remaps preserve valid envelopes without re-encryption while strictly
/// preventing cross-account or cross-artifact substitution.
fn artifact_spec(area: RepositoryArea, name: &str) -> Option<(ArtifactKind, &'static str)> {
    let logical = strip_encrypted_suffix(name).unwrap_or(name);
    match area {
        RepositoryArea::Root if logical.eq_ignore_ascii_case(STUDIO_PREFS_FILENAME) => {
            Some((ArtifactKind::StudioPrefs, STUDIO_PREFS_FILENAME))
        }
        RepositoryArea::Root if logical.eq_ignore_ascii_case(SYNC_MANIFEST_FILE) => {
            Some((ArtifactKind::SyncManifest, SYNC_MANIFEST_FILE))
        }
        RepositoryArea::Root | RepositoryArea::Trash if is_notebook_filename(logical) => {
            Some((ArtifactKind::LocalNotebook, ""))
        }
        _ => None,
    }
}

/// Returns the on-disk `.enc` filename for an encrypted workspace artifact, leaving non-artifacts
/// (such as `.library_initialized` and `README_ENCRYPTED.txt`) unchanged.
#[must_use]
pub fn physical_encrypted_name(area: RepositoryArea, name: &str) -> String {
    if artifact_spec(area, name).is_none() {
        return name.to_string();
    }
    if strip_encrypted_suffix(name).is_some() {
        name.to_string()
    } else {
        format!("{name}{ENCRYPTED_FILE_SUFFIX}")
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

    fn refresh_before_open(&self) {
        self.inner.refresh_before_open();
    }

    fn list_entries(&self, area: RepositoryArea) -> Result<Vec<RepositoryFileEntry>, StorageError> {
        let raw_entries = self.inner.list_entries(area)?;
        let mut enc_logical_lower: HashSet<String> = HashSet::new();
        for entry in &raw_entries {
            if !entry.is_dir
                && !entry.is_symlink
                && let Some(logical) = strip_encrypted_suffix(&entry.name)
                && artifact_spec(area, logical).is_some()
            {
                enc_logical_lower.insert(logical.to_ascii_lowercase());
            }
        }

        let mut out = Vec::with_capacity(raw_entries.len());
        for mut entry in raw_entries {
            if !entry.is_dir && !entry.is_symlink {
                if let Some(logical) = strip_encrypted_suffix(&entry.name)
                    && artifact_spec(area, logical).is_some()
                {
                    entry.name = logical.to_string();
                    out.push(entry);
                    continue;
                }
                if artifact_spec(area, &entry.name).is_some()
                    && enc_logical_lower.contains(&entry.name.to_ascii_lowercase())
                {
                    // Prefer the canonical `.enc` sibling when both exist.
                    continue;
                }
            }
            out.push(entry);
        }
        Ok(out)
    }

    fn read_bytes(&self, area: RepositoryArea, name: &str) -> Result<Vec<u8>, StorageError> {
        let Some((kind, entity_id)) = artifact_spec(area, name) else {
            return self.inner.read_bytes(area, name);
        };
        let phys = physical_encrypted_name(area, name);
        let raw = match self.inner.read_bytes(area, &phys) {
            Ok(bytes) => bytes,
            Err(StorageError::NotFound(_)) if phys != name => self.inner.read_bytes(area, name)?,
            Err(err) => return Err(err),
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
        let phys = physical_encrypted_name(area, name);
        let sealed = self
            .ctx
            .seal(kind, entity_id, bytes)
            .map_err(map_crypto_err)?;
        self.inner.write_bytes_atomic(area, &phys, &sealed)
    }

    fn remove_file(&self, area: RepositoryArea, name: &str) -> Result<(), StorageError> {
        if artifact_spec(area, name).is_none() {
            return self.inner.remove_file(area, name);
        }
        let phys = physical_encrypted_name(area, name);
        if self.inner.exists(area, &phys) {
            self.inner.remove_file(area, &phys)
        } else if phys != name && self.inner.exists(area, name) {
            self.inner.remove_file(area, name)
        } else {
            Ok(())
        }
    }

    fn rename_file(
        &self,
        src_area: RepositoryArea,
        src_name: &str,
        dst_area: RepositoryArea,
        dst_name: &str,
    ) -> Result<(), StorageError> {
        let src_enc = physical_encrypted_name(src_area, src_name);
        let src_phys = if self.inner.exists(src_area, &src_enc) {
            src_enc
        } else {
            src_name.to_string()
        };
        let dst_phys = physical_encrypted_name(dst_area, dst_name);
        self.inner
            .rename_file(src_area, &src_phys, dst_area, &dst_phys)
    }

    fn exists(&self, area: RepositoryArea, name: &str) -> bool {
        if artifact_spec(area, name).is_none() {
            return self.inner.exists(area, name);
        }
        let phys = physical_encrypted_name(area, name);
        self.inner.exists(area, &phys) || (phys != name && self.inner.exists(area, name))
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

/// Summary returned after encrypting or migrating an account's local repository in place.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InPlaceEncryptOutcome {
    pub encrypted_files: usize,
    pub migrated_legacy_encrypted_files: usize,
    pub skipped_already_encrypted: usize,
    pub total_bytes: u64,
}

/// Atomically encrypts every plaintext PaperCraft file inside `repo` directly to its `.enc`
/// filename (`*.pcraft.enc`, `studio_prefs.json.enc`, `sync_manifest.json.enc`), migrates any
/// legacy-named `PCE1` files belonging to `ctx` to `.enc`, removes old source files only after
/// 100% read-back verification, and writes `README_ENCRYPTED.txt`.
///
/// On any I/O or verification error, every newly created `.enc` file is removed and all original
/// files remain intact on disk.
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
    let mut created_enc_files: Vec<(RepositoryArea, String)> = Vec::new();
    let mut old_files_to_remove: Vec<(RepositoryArea, String)> = Vec::new();

    for (idx, (area, name, kind, entity_id)) in targets.iter().enumerate() {
        on_progress(idx, total, name);
        let original = match repo.read_bytes(*area, name) {
            Ok(b) => b,
            Err(err) => {
                rollback_created_files(repo, &created_enc_files);
                return Err(err);
            }
        };
        let dst_name = physical_encrypted_name(*area, name);

        if is_pce1_envelope(&original) {
            match ctx.open(*kind, entity_id, &original) {
                Ok(plain_check) => {
                    if *name == dst_name {
                        outcome.skipped_already_encrypted =
                            outcome.skipped_already_encrypted.saturating_add(1);
                        outcome.total_bytes =
                            outcome.total_bytes.saturating_add(original.len() as u64);
                        continue;
                    }
                    if repo.exists(*area, &dst_name) {
                        outcome.skipped_already_encrypted =
                            outcome.skipped_already_encrypted.saturating_add(1);
                        continue;
                    }
                    if let Err(err) = write_and_verify_enc_file(
                        repo,
                        ctx,
                        *area,
                        &dst_name,
                        *kind,
                        entity_id,
                        &original,
                        &plain_check,
                    ) {
                        let _ = repo.remove_file(*area, &dst_name);
                        rollback_created_files(repo, &created_enc_files);
                        return Err(err);
                    }
                    created_enc_files.push((*area, dst_name));
                    old_files_to_remove.push((*area, name.clone()));
                    outcome.migrated_legacy_encrypted_files =
                        outcome.migrated_legacy_encrypted_files.saturating_add(1);
                    outcome.total_bytes = outcome.total_bytes.saturating_add(original.len() as u64);
                    continue;
                }
                Err(err) => {
                    rollback_created_files(repo, &created_enc_files);
                    return Err(map_crypto_err(err));
                }
            }
        }

        if *name != dst_name && repo.exists(*area, &dst_name) {
            outcome.skipped_already_encrypted = outcome.skipped_already_encrypted.saturating_add(1);
            continue;
        }

        let sealed = match ctx.seal(*kind, entity_id, &original) {
            Ok(s) => s,
            Err(err) => {
                rollback_created_files(repo, &created_enc_files);
                return Err(map_crypto_err(err));
            }
        };
        if let Err(err) = write_and_verify_enc_file(
            repo, ctx, *area, &dst_name, *kind, entity_id, &sealed, &original,
        ) {
            let _ = repo.remove_file(*area, &dst_name);
            rollback_created_files(repo, &created_enc_files);
            return Err(err);
        }
        created_enc_files.push((*area, dst_name));
        if *name != physical_encrypted_name(*area, name) {
            old_files_to_remove.push((*area, name.clone()));
        }
        outcome.encrypted_files = outcome.encrypted_files.saturating_add(1);
        outcome.total_bytes = outcome.total_bytes.saturating_add(sealed.len() as u64);
    }

    for (area, old_name) in old_files_to_remove {
        let _ = repo.remove_file(area, &old_name);
    }
    let _ = ensure_encrypted_readme(repo);
    on_progress(total, total, "Encryption complete");
    Ok(outcome)
}

/// Atomically heals an encrypted synced account folder on unlock/startup:
/// 1. Migrates legacy-named `PCE1` files belonging to `ctx` (`*.pcraft`, `studio_prefs.json`,
///    `sync_manifest.json`, trash) to `.enc` without overwriting any existing `.enc` target.
/// 2. Encrypts any genuine plaintext PaperCraft artifacts left by an interrupted conversion
///    directly to `.enc`, removing the old plaintext file only after verified write.
/// 3. Ensures `README_ENCRYPTED.txt` is present in the folder.
///
/// Foreign-account `PCE1` files and corrupted files are left 100% untouched for repository isolation.
pub fn encrypt_unencrypted_legacy_files_in_place(
    repo: &dyn LocalNotebookRepository,
    ctx: &AccountKeyContext,
) -> Result<InPlaceEncryptOutcome, StorageError> {
    enum PlannedHeal {
        MigrateLegacyPce1 {
            area: RepositoryArea,
            old_name: String,
            dst_name: String,
            kind: ArtifactKind,
            entity_id: &'static str,
            ciphertext: Vec<u8>,
            plaintext: Vec<u8>,
        },
        EncryptPlaintext {
            area: RepositoryArea,
            old_name: String,
            dst_name: String,
            kind: ArtifactKind,
            entity_id: &'static str,
            plaintext: Vec<u8>,
        },
    }

    let mut planned: Vec<PlannedHeal> = Vec::new();
    for area in [RepositoryArea::Root, RepositoryArea::Trash] {
        let entries = repo.list_entries(area)?;
        for entry in entries {
            if entry.is_dir || entry.is_symlink || is_secret_or_lock_filename(&entry.name) {
                continue;
            }
            if strip_encrypted_suffix(&entry.name).is_some() {
                continue;
            }
            let Some((kind, entity_id)) = artifact_spec(area, &entry.name) else {
                continue;
            };
            let dst_name = physical_encrypted_name(area, &entry.name);
            if dst_name == entry.name {
                continue;
            }
            let Ok(original) = repo.read_bytes(area, &entry.name) else {
                continue;
            };
            if repo.exists(area, &dst_name) {
                // Never overwrite an existing `.enc` target. Only clean up a plaintext leftover
                // whose bytes already match the verified decrypted `.enc` counterpart (crash
                // between atomic `.enc` write and legacy cleanup).
                if !is_pce1_envelope(&original)
                    && looks_like_plaintext_papercraft_artifact(kind, &original)
                    && let Ok(existing_enc) = repo.read_bytes(area, &dst_name)
                    && let Ok(existing_plain) = ctx.open(kind, entity_id, &existing_enc)
                    && existing_plain == original
                {
                    let _ = repo.remove_file(area, &entry.name);
                }
                continue;
            }
            if is_pce1_envelope(&original) {
                // Only migrate legacy PCE1 files that decrypt cleanly with the active account key;
                // leave foreign-account or corrupted PCE1 files untouched for isolation.
                if let Ok(plaintext) = ctx.open(kind, entity_id, &original) {
                    planned.push(PlannedHeal::MigrateLegacyPce1 {
                        area,
                        old_name: entry.name,
                        dst_name,
                        kind,
                        entity_id,
                        ciphertext: original,
                        plaintext,
                    });
                }
                continue;
            }
            if looks_like_plaintext_papercraft_artifact(kind, &original) {
                planned.push(PlannedHeal::EncryptPlaintext {
                    area,
                    old_name: entry.name,
                    dst_name,
                    kind,
                    entity_id,
                    plaintext: original,
                });
            }
        }
    }

    if planned.is_empty() {
        let _ = ensure_encrypted_readme(repo);
        return Ok(InPlaceEncryptOutcome::default());
    }

    repo.verify_writable()?;
    let mut outcome = InPlaceEncryptOutcome::default();
    let mut created_enc_files: Vec<(RepositoryArea, String)> = Vec::new();
    let mut old_files_to_remove: Vec<(RepositoryArea, String)> = Vec::new();

    for step in planned {
        match step {
            PlannedHeal::MigrateLegacyPce1 {
                area,
                old_name,
                dst_name,
                kind,
                entity_id,
                ciphertext,
                plaintext,
            } => {
                if let Err(err) = write_and_verify_enc_file(
                    repo,
                    ctx,
                    area,
                    &dst_name,
                    kind,
                    entity_id,
                    &ciphertext,
                    &plaintext,
                ) {
                    let _ = repo.remove_file(area, &dst_name);
                    rollback_created_files(repo, &created_enc_files);
                    return Err(err);
                }
                created_enc_files.push((area, dst_name));
                old_files_to_remove.push((area, old_name));
                outcome.migrated_legacy_encrypted_files =
                    outcome.migrated_legacy_encrypted_files.saturating_add(1);
                outcome.total_bytes = outcome.total_bytes.saturating_add(ciphertext.len() as u64);
            }
            PlannedHeal::EncryptPlaintext {
                area,
                old_name,
                dst_name,
                kind,
                entity_id,
                plaintext,
            } => {
                let sealed = match ctx.seal(kind, entity_id, &plaintext) {
                    Ok(s) => s,
                    Err(err) => {
                        rollback_created_files(repo, &created_enc_files);
                        return Err(map_crypto_err(err));
                    }
                };
                if let Err(err) = write_and_verify_enc_file(
                    repo, ctx, area, &dst_name, kind, entity_id, &sealed, &plaintext,
                ) {
                    let _ = repo.remove_file(area, &dst_name);
                    rollback_created_files(repo, &created_enc_files);
                    return Err(err);
                }
                created_enc_files.push((area, dst_name));
                old_files_to_remove.push((area, old_name));
                outcome.encrypted_files = outcome.encrypted_files.saturating_add(1);
                outcome.total_bytes = outcome.total_bytes.saturating_add(sealed.len() as u64);
            }
        }
    }

    for (area, old_name) in old_files_to_remove {
        let _ = repo.remove_file(area, &old_name);
    }
    let _ = ensure_encrypted_readme(repo);
    Ok(outcome)
}

#[allow(clippy::too_many_arguments)]
fn write_and_verify_enc_file(
    repo: &dyn LocalNotebookRepository,
    ctx: &AccountKeyContext,
    area: RepositoryArea,
    dst_name: &str,
    kind: ArtifactKind,
    entity_id: &'static str,
    sealed: &[u8],
    expected_plain: &[u8],
) -> Result<(), StorageError> {
    repo.write_bytes_atomic(area, dst_name, sealed)?;
    let verified = repo.read_bytes(area, dst_name)?;
    let decrypted = ctx
        .open(kind, entity_id, &verified)
        .map_err(map_crypto_err)?;
    if decrypted != expected_plain {
        return Err(StorageError::VerificationFailed(format!(
            "encrypted verification mismatch for `{dst_name}`"
        )));
    }
    Ok(())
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

fn rollback_created_files(
    repo: &dyn LocalNotebookRepository,
    created: &[(RepositoryArea, String)],
) {
    for (area, name) in created.iter().rev() {
        let _ = repo.remove_file(*area, name);
    }
}

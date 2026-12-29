//! Transactional account storage migration with SHA-256 verification, progress reporting,
//! atomic pointer commit, rollback journal, and allowlisted source cleanup.

use std::collections::{HashMap, HashSet};

use papercraft_doc::{
    UserStudioConfig, sanitize_library_folder_icons, sanitize_library_folders,
    sanitize_library_tag_colors,
};
use papercraft_format::load_document_bytes;
use papercraft_sync_protocol::sha256_hex;

use crate::directory_manager::{AccountDirectoryManager, DestinationStatus};
use crate::encrypted_repository::ensure_encrypted_readme;
use crate::repository::{
    ENCRYPTED_FILE_SUFFIX, ENCRYPTED_README_FILENAME, LIBRARY_MARKER_FILENAME,
    LocalNotebookRepository, RepositoryArea, STUDIO_PREFS_FILENAME, StorageError,
    is_any_notebook_filename, is_manifest_filename, is_prefs_filename, is_secret_or_lock_filename,
    is_workspace_owned_file, strip_encrypted_suffix,
};
use crate::types::{EntitySyncStatus, OwnerId, SYNC_MANIFEST_FILE, SyncManifest};

const SPACE_SAFETY_HEADROOM_BYTES: u64 = 1024 * 1024;
const MAX_RENAME_ATTEMPTS: u32 = 10_000;

/// Policy controlling how migration behaves if the destination folder already contains notebooks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DestinationConflictPolicy {
    /// Fail pre-validation if the destination already contains PaperCraft workspace data.
    FailIfPopulated,
    /// Keep all source notebooks AND all preexisting destination notebooks without overwriting.
    Merge,
    /// Switch the account pointer to the destination folder directly without copying source files.
    LinkExisting,
}

/// High-level stage of a folder migration reported to the blocking transfer overlay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MigrationStage {
    PreValidating,
    PausingSync,
    FlushingLocal,
    CopyingAndVerifying,
    Committing,
    CleaningUpSource,
    ResumingSync,
}

impl MigrationStage {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::PreValidating => "Checking folder permissions and free space…",
            Self::PausingSync => "Pausing sync…",
            Self::FlushingLocal => "Saving pending edits…",
            Self::CopyingAndVerifying => "Copying and verifying notebooks…",
            Self::Committing => "Applying new storage location…",
            Self::CleaningUpSource => "Cleaning up migrated files…",
            Self::ResumingSync => "Reopening library…",
        }
    }
}

/// Live progress snapshot emitted during a storage migration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MigrationProgress {
    pub stage: MigrationStage,
    pub current_item: String,
    pub completed_items: usize,
    pub total_items: usize,
    pub bytes_transferred: u64,
    pub total_bytes: u64,
}

impl MigrationProgress {
    #[must_use]
    pub fn fraction(&self) -> f32 {
        if self.total_bytes > 0 {
            (self.bytes_transferred as f64 / self.total_bytes as f64).clamp(0.0, 1.0) as f32
        } else if self.total_items > 0 {
            (self.completed_items as f64 / self.total_items as f64).clamp(0.0, 1.0) as f32
        } else {
            match self.stage {
                MigrationStage::PreValidating => 0.05,
                MigrationStage::PausingSync => 0.12,
                MigrationStage::FlushingLocal => 0.20,
                MigrationStage::CopyingAndVerifying => 0.60,
                MigrationStage::Committing => 0.88,
                MigrationStage::CleaningUpSource => 0.94,
                MigrationStage::ResumingSync => 1.0,
            }
        }
    }

    #[must_use]
    pub fn percent(&self) -> u8 {
        (self.fraction() * 100.0).round().clamp(0.0, 100.0) as u8
    }
}

/// Summary returned after a committed storage migration.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MigrationOutcome {
    pub copied_files: usize,
    pub skipped_identical_files: usize,
    pub renamed_duplicate_files: usize,
    pub total_bytes: u64,
    pub source_cleanup_warning: Option<String>,
    pub preserved_existing_only: bool,
    pub filename_remaps: HashMap<String, String>,
}

#[derive(Default)]
struct RollbackJournal {
    created_files: Vec<(RepositoryArea, String)>,
    overwritten_backups: Vec<(RepositoryArea, String, Vec<u8>)>,
}

impl RollbackJournal {
    fn record_created(&mut self, area: RepositoryArea, name: String) {
        self.created_files.push((area, name));
    }

    fn record_backup_if_exists(
        &mut self,
        dst: &dyn LocalNotebookRepository,
        area: RepositoryArea,
        name: &str,
    ) -> Result<(), StorageError> {
        if dst.exists(area, name) {
            let bytes = dst.read_bytes(area, name)?;
            self.overwritten_backups
                .push((area, name.to_string(), bytes));
        } else {
            self.created_files.push((area, name.to_string()));
        }
        Ok(())
    }

    fn rollback(&self, dst: &dyn LocalNotebookRepository) {
        for (area, name) in self.created_files.iter().rev() {
            let _ = dst.remove_file(*area, name);
        }
        for (area, name, original_bytes) in self.overwritten_backups.iter().rev() {
            let _ = dst.write_bytes_atomic(*area, name, original_bytes);
        }
    }
}

struct PlannedCopyItem {
    area: RepositoryArea,
    name: String,
    size: u64,
}

fn enumerate_source_items(
    src: &dyn LocalNotebookRepository,
) -> Result<Vec<PlannedCopyItem>, StorageError> {
    let mut items = Vec::new();
    for area in [RepositoryArea::Root, RepositoryArea::Trash] {
        let entries = src.list_entries(area)?;
        for entry in entries {
            if entry.is_dir || entry.is_symlink || is_secret_or_lock_filename(&entry.name) {
                continue;
            }
            if !is_workspace_owned_file(area, &entry.name) {
                continue;
            }
            items.push(PlannedCopyItem {
                area,
                name: entry.name,
                size: entry.stamp.len,
            });
        }
    }
    items.sort_by(|a, b| {
        let rank = |item: &PlannedCopyItem| -> u8 {
            if item.area == RepositoryArea::Root && is_any_notebook_filename(&item.name) {
                0
            } else if item.area == RepositoryArea::Trash {
                1
            } else if is_prefs_filename(&item.name) {
                2
            } else if is_manifest_filename(&item.name) {
                3
            } else {
                4
            }
        };
        rank(a).cmp(&rank(b)).then_with(|| a.name.cmp(&b.name))
    });
    Ok(items)
}

fn allocate_non_colliding_name(
    existing_lower: &mut HashSet<String>,
    original_name: &str,
) -> String {
    if !existing_lower.contains(&original_name.to_ascii_lowercase()) {
        existing_lower.insert(original_name.to_ascii_lowercase());
        return original_name.to_string();
    }
    let (base_without_enc, enc_tail) = match strip_encrypted_suffix(original_name) {
        Some(base) => (base, ENCRYPTED_FILE_SUFFIX),
        None => (original_name, ""),
    };
    let (stem, ext) = match base_without_enc.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() && !e.is_empty() => (s, Some(e)),
        _ => (base_without_enc, None),
    };
    for idx in 1..=MAX_RENAME_ATTEMPTS {
        let candidate = match ext {
            Some(e) => format!("{stem}_migrated_{idx}.{e}{enc_tail}"),
            None => format!("{stem}_migrated_{idx}{enc_tail}"),
        };
        let lower = candidate.to_ascii_lowercase();
        if !existing_lower.contains(&lower) {
            existing_lower.insert(lower);
            return candidate;
        }
    }
    let fallback = format!("{stem}_{}.pcraft{enc_tail}", uuid::Uuid::new_v4());
    existing_lower.insert(fallback.to_ascii_lowercase());
    fallback
}

fn verify_written_bytes(
    dst: &dyn LocalNotebookRepository,
    area: RepositoryArea,
    name: &str,
    expected_len: usize,
    expected_sha256: &str,
    verify_pcraft_decode: bool,
) -> Result<(), StorageError> {
    let written = dst.read_bytes(area, name)?;
    if written.len() != expected_len {
        return Err(StorageError::VerificationFailed(format!(
            "`{name}` byte length mismatch after write (expected {expected_len}, got {})",
            written.len()
        )));
    }
    let actual_sha256 = sha256_hex(&written);
    if actual_sha256 != expected_sha256 {
        return Err(StorageError::VerificationFailed(format!(
            "`{name}` SHA-256 checksum mismatch after write"
        )));
    }
    if verify_pcraft_decode && let Err(err) = load_document_bytes(&written) {
        return Err(StorageError::VerificationFailed(format!(
            "`{name}` failed structural verification after write: {err}"
        )));
    }
    Ok(())
}

fn merge_prefs_bytes(src_bytes: &[u8], dst_bytes: &[u8]) -> Result<Vec<u8>, StorageError> {
    let Ok(mut src_cfg) = serde_json::from_slice::<UserStudioConfig>(src_bytes) else {
        return Ok(src_bytes.to_vec());
    };
    let Ok(dst_cfg) = serde_json::from_slice::<UserStudioConfig>(dst_bytes) else {
        return Ok(src_bytes.to_vec());
    };
    let mut folders = src_cfg.library_folders.clone();
    folders.extend(dst_cfg.library_folders);
    src_cfg.library_folders = sanitize_library_folders(&folders);

    for (k, v) in dst_cfg.library_folder_colors {
        src_cfg.library_folder_colors.entry(k).or_insert(v);
    }
    let mut icons = src_cfg.library_folder_icons.clone();
    for (k, v) in dst_cfg.library_folder_icons {
        icons.entry(k).or_insert(v);
    }
    src_cfg.library_folder_icons = sanitize_library_folder_icons(&icons);

    let mut tag_colors = src_cfg.library_tag_colors.clone();
    for (k, v) in dst_cfg.library_tag_colors {
        tag_colors.entry(k).or_insert(v);
    }
    src_cfg.library_tag_colors = sanitize_library_tag_colors(&tag_colors);

    for preset in dst_cfg.custom_presets {
        if !src_cfg.custom_presets.iter().any(|p| p.id == preset.id) {
            src_cfg.custom_presets.push(preset);
        }
    }
    for elem in dst_cfg.saved_elements {
        if !src_cfg.saved_elements.iter().any(|e| e.id == elem.id) {
            src_cfg.saved_elements.push(elem);
        }
    }
    for sf in dst_cfg.sticker_folders {
        if !src_cfg
            .sticker_folders
            .iter()
            .any(|f| f.eq_ignore_ascii_case(&sf))
        {
            src_cfg.sticker_folders.push(sf);
        }
    }
    let clean = src_cfg.sanitized();
    serde_json::to_vec_pretty(&clean)
        .map_err(|err| StorageError::Io(format!("failed to serialize merged prefs: {err}")))
}

fn prepare_manifest_for_commit(
    src_bytes: &[u8],
    filename_remaps: &HashMap<String, String>,
    owner: &OwnerId,
    server_url: Option<&str>,
) -> Result<Vec<u8>, StorageError> {
    let Ok(mut manifest) = serde_json::from_slice::<SyncManifest>(src_bytes) else {
        return Ok(src_bytes.to_vec());
    };
    manifest.owner_id = Some(owner.clone());
    if owner.is_cloud() {
        if let Some(url) = server_url.filter(|s| !s.trim().is_empty()) {
            manifest.server_url = Some(url.to_string());
        }
    } else {
        manifest.server_url = None;
        for nb in &mut manifest.notebooks {
            nb.owner_id = Some(owner.clone());
            nb.status = EntitySyncStatus::LocalOnly;
        }
        for folder in &mut manifest.folders {
            folder.owner_id = Some(owner.clone());
            folder.status = EntitySyncStatus::LocalOnly;
        }
    }
    if !filename_remaps.is_empty() {
        for nb in &mut manifest.notebooks {
            if let Some(ref cur_file) = nb.local_file
                && let Some(remapped) = filename_remaps.get(cur_file)
            {
                nb.local_file = Some(remapped.clone());
            }
        }
    }
    serde_json::to_vec_pretty(&manifest)
        .map_err(|err| StorageError::Io(format!("failed to serialize sync manifest: {err}")))
}

fn collect_existing_names(
    dst: &dyn LocalNotebookRepository,
    area: RepositoryArea,
) -> Result<HashSet<String>, StorageError> {
    let entries = dst.list_entries(area)?;
    Ok(entries
        .into_iter()
        .map(|e| e.name.to_ascii_lowercase())
        .collect())
}

/// Executes a verified, transactional migration from `src` to `dst`.
///
/// `commit_pointer` is invoked ONLY after 100% of destination writes pass SHA-256 verification.
/// If any copy, verification, or commit step fails, `RollbackJournal` restores `dst` cleanly and
/// leaves `src` completely untouched.
pub fn execute_repository_migration<FCommit, FProgress>(
    src: &dyn LocalNotebookRepository,
    dst: &dyn LocalNotebookRepository,
    policy: DestinationConflictPolicy,
    owner: &OwnerId,
    server_url: Option<&str>,
    commit_pointer: FCommit,
    on_progress: &mut FProgress,
) -> Result<MigrationOutcome, StorageError>
where
    FCommit: FnOnce() -> Result<(), StorageError>,
    FProgress: FnMut(MigrationProgress),
{
    on_progress(MigrationProgress {
        stage: MigrationStage::PreValidating,
        current_item: dst.display_location(),
        completed_items: 0,
        total_items: 0,
        bytes_transferred: 0,
        total_bytes: 0,
    });
    dst.verify_writable()?;

    if policy == DestinationConflictPolicy::FailIfPopulated
        && matches!(
            AccountDirectoryManager::inspect_destination(dst)?,
            DestinationStatus::Populated(_)
        )
    {
        return Err(StorageError::Collision(
            "Destination folder already contains PaperCraft data.".to_string(),
        ));
    }

    if policy == DestinationConflictPolicy::LinkExisting {
        on_progress(MigrationProgress {
            stage: MigrationStage::Committing,
            current_item: dst.display_location(),
            completed_items: 1,
            total_items: 1,
            bytes_transferred: 0,
            total_bytes: 0,
        });
        commit_pointer()?;
        if dst.is_encrypted() {
            let _ = ensure_encrypted_readme(dst);
        }
        return Ok(MigrationOutcome {
            preserved_existing_only: true,
            ..MigrationOutcome::default()
        });
    }

    let items = enumerate_source_items(src)?;
    let total_bytes: u64 = items.iter().map(|i| i.size).sum();
    if let Some(available) = dst.available_space_bytes() {
        let required = total_bytes.saturating_add(SPACE_SAFETY_HEADROOM_BYTES);
        if available < required {
            return Err(StorageError::InsufficientSpace {
                required_bytes: required,
                available_bytes: available,
            });
        }
    }

    let copy_ctx = CopyPhaseCtx {
        src,
        dst,
        policy,
        owner,
        server_url,
    };
    let mut journal = RollbackJournal::default();
    let transfer_res =
        run_verified_copy_phase(&copy_ctx, &items, total_bytes, &mut journal, on_progress);
    let mut outcome = match transfer_res {
        Ok(o) => o,
        Err(err) => {
            journal.rollback(dst);
            return Err(err);
        }
    };

    on_progress(MigrationProgress {
        stage: MigrationStage::Committing,
        current_item: dst.display_location(),
        completed_items: items.len(),
        total_items: items.len(),
        bytes_transferred: total_bytes,
        total_bytes,
    });
    if let Err(err) = commit_pointer() {
        journal.rollback(dst);
        return Err(err);
    }
    if dst.is_encrypted() {
        let _ = ensure_encrypted_readme(dst);
    }

    on_progress(MigrationProgress {
        stage: MigrationStage::CleaningUpSource,
        current_item: src.display_location(),
        completed_items: items.len(),
        total_items: items.len(),
        bytes_transferred: total_bytes,
        total_bytes,
    });
    let mut cleanup_errors = Vec::new();
    for item in &items {
        if let Err(err) = src.remove_file(item.area, &item.name) {
            cleanup_errors.push(format!("{}: {err}", item.name));
        }
    }
    if !cleanup_errors.is_empty() {
        outcome.source_cleanup_warning = Some(format!(
            "Migration succeeded, but some old files could not be removed immediately ({}).",
            cleanup_errors.join("; ")
        ));
    }

    on_progress(MigrationProgress {
        stage: MigrationStage::ResumingSync,
        current_item: dst.display_location(),
        completed_items: items.len(),
        total_items: items.len(),
        bytes_transferred: total_bytes,
        total_bytes,
    });

    Ok(outcome)
}

struct CopyPhaseCtx<'a> {
    src: &'a dyn LocalNotebookRepository,
    dst: &'a dyn LocalNotebookRepository,
    policy: DestinationConflictPolicy,
    owner: &'a OwnerId,
    server_url: Option<&'a str>,
}

struct CopyItemOutcome {
    copied: bool,
    skipped_identical: bool,
    renamed_duplicate: bool,
    remapped_name: Option<(String, String)>,
}

fn copy_metadata_file(
    ctx: &CopyPhaseCtx<'_>,
    item: &PlannedCopyItem,
    src_bytes: Vec<u8>,
    filename_remaps: &HashMap<String, String>,
    journal: &mut RollbackJournal,
) -> Result<(), StorageError> {
    let payload = if item.name.eq_ignore_ascii_case(STUDIO_PREFS_FILENAME) {
        if ctx.policy == DestinationConflictPolicy::Merge
            && ctx.dst.exists(RepositoryArea::Root, STUDIO_PREFS_FILENAME)
        {
            let dst_bytes = ctx
                .dst
                .read_bytes(RepositoryArea::Root, STUDIO_PREFS_FILENAME)?;
            merge_prefs_bytes(&src_bytes, &dst_bytes)?
        } else {
            src_bytes
        }
    } else if item.name.eq_ignore_ascii_case(SYNC_MANIFEST_FILE) {
        prepare_manifest_for_commit(&src_bytes, filename_remaps, ctx.owner, ctx.server_url)?
    } else {
        src_bytes
    };
    journal.record_backup_if_exists(ctx.dst, RepositoryArea::Root, &item.name)?;
    let expected_sha = sha256_hex(&payload);
    ctx.dst
        .write_bytes_atomic(RepositoryArea::Root, &item.name, &payload)?;
    verify_written_bytes(
        ctx.dst,
        RepositoryArea::Root,
        &item.name,
        payload.len(),
        &expected_sha,
        false,
    )
}

fn copy_notebook_file(
    ctx: &CopyPhaseCtx<'_>,
    item: &PlannedCopyItem,
    src_bytes: &[u8],
    existing_set: &mut HashSet<String>,
    journal: &mut RollbackJournal,
) -> Result<CopyItemOutcome, StorageError> {
    let src_sha = sha256_hex(src_bytes);
    let source_is_healthy_notebook =
        is_any_notebook_filename(&item.name) && load_document_bytes(src_bytes).is_ok();
    let mut renamed_duplicate = false;
    let mut remapped_name = None;

    let target_name = if existing_set.contains(&item.name.to_ascii_lowercase()) {
        let dst_existing_sha = ctx
            .dst
            .read_bytes(item.area, &item.name)
            .ok()
            .map(|b| sha256_hex(&b));
        if dst_existing_sha.as_deref() == Some(src_sha.as_str()) {
            return Ok(CopyItemOutcome {
                copied: false,
                skipped_identical: true,
                renamed_duplicate: false,
                remapped_name: None,
            });
        }
        let allocated = allocate_non_colliding_name(existing_set, &item.name);
        renamed_duplicate = true;
        if item.area == RepositoryArea::Root {
            remapped_name = Some((item.name.clone(), allocated.clone()));
        }
        allocated
    } else {
        existing_set.insert(item.name.to_ascii_lowercase());
        item.name.clone()
    };

    journal.record_created(item.area, target_name.clone());
    ctx.dst
        .write_bytes_atomic(item.area, &target_name, src_bytes)?;
    verify_written_bytes(
        ctx.dst,
        item.area,
        &target_name,
        src_bytes.len(),
        &src_sha,
        source_is_healthy_notebook,
    )?;
    Ok(CopyItemOutcome {
        copied: true,
        skipped_identical: false,
        renamed_duplicate,
        remapped_name,
    })
}

fn run_verified_copy_phase<FProgress>(
    ctx: &CopyPhaseCtx<'_>,
    items: &[PlannedCopyItem],
    total_bytes: u64,
    journal: &mut RollbackJournal,
    on_progress: &mut FProgress,
) -> Result<MigrationOutcome, StorageError>
where
    FProgress: FnMut(MigrationProgress),
{
    let mut existing_root = collect_existing_names(ctx.dst, RepositoryArea::Root)?;
    let mut existing_trash = collect_existing_names(ctx.dst, RepositoryArea::Trash)?;
    let mut outcome = MigrationOutcome {
        total_bytes,
        ..MigrationOutcome::default()
    };
    let mut bytes_done = 0u64;

    for (idx, item) in items.iter().enumerate() {
        on_progress(MigrationProgress {
            stage: MigrationStage::CopyingAndVerifying,
            current_item: item.name.clone(),
            completed_items: idx,
            total_items: items.len(),
            bytes_transferred: bytes_done,
            total_bytes,
        });

        let src_bytes = ctx.src.read_bytes(item.area, &item.name)?;
        let is_root_meta = item.area == RepositoryArea::Root
            && (is_prefs_filename(&item.name)
                || is_manifest_filename(&item.name)
                || item.name == LIBRARY_MARKER_FILENAME
                || item.name.eq_ignore_ascii_case(ENCRYPTED_README_FILENAME));
        if is_root_meta {
            copy_metadata_file(ctx, item, src_bytes, &outcome.filename_remaps, journal)?;
            outcome.copied_files = outcome.copied_files.saturating_add(1);
        } else {
            let existing_set = match item.area {
                RepositoryArea::Root => &mut existing_root,
                RepositoryArea::Trash => &mut existing_trash,
            };
            let res = copy_notebook_file(ctx, item, &src_bytes, existing_set, journal)?;
            if res.copied {
                outcome.copied_files = outcome.copied_files.saturating_add(1);
            }
            if res.skipped_identical {
                outcome.skipped_identical_files = outcome.skipped_identical_files.saturating_add(1);
            }
            if res.renamed_duplicate {
                outcome.renamed_duplicate_files = outcome.renamed_duplicate_files.saturating_add(1);
            }
            if let Some((old_name, new_name)) = res.remapped_name {
                outcome.filename_remaps.insert(old_name, new_name);
            }
        }
        bytes_done = bytes_done.saturating_add(item.size);
    }

    Ok(outcome)
}

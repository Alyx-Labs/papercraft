//! Optional on-disk `.pcraft` library persistence for desktop sessions.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use papercraft_color::Color;
use papercraft_doc::{
    Document, NotebookCover, NotebookPreset, UserStudioConfig, sanitize_library_folder_icons,
    sanitize_library_folders, sanitize_library_tag_colors, sanitize_notebook_id,
    sanitize_notebook_tags, sanitize_notebook_title,
};
use papercraft_format::{
    BINARY_MAGIC, FormatError, LEGACY_BINARY_MAGIC, load_document_bytes, save_document_bytes,
    save_document_bytes_fast,
};
use papercraft_sync::{
    FileDiskStamp, FsNotebookRepository, LocalNotebookRepository, RepositoryArea, StorageError,
    StorageLocation, SyncManifest, is_notebook_filename,
};
use papercraft_sync_protocol::canonical_document_hash;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::{MAX_NOTEBOOKS, Session};

pub(crate) const LIBRARY_MARKER_FILE: &str = ".library_initialized";
pub(crate) const STUDIO_PREFS_FILE: &str = "studio_prefs.json";
const MAX_PREFS_FILE_BYTES: u64 = 256 * 1024 * 1024;
const MAX_NOTEBOOK_FILE_BYTES: u64 = 256 * 1024 * 1024;
const TRASH_DIR: &str = "trash";
const TRASH_RETENTION_MS: i64 = 30 * 24 * 60 * 60 * 1000;
const MAX_PLAUSIBLE_WALL_JUMP_MS: i64 = 365 * 24 * 60 * 60 * 1000;
const MAX_TRASH_NOTEBOOKS: usize = 256;
const MAX_TRASH_SCAN_FILES: usize = 4096;
const MAX_REPORTED_DECODE_FILES: usize = 32;

/// Native/desktop persistence health and Golden Rule 6 recovery state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LocalStorageStatus {
    pub active: bool,
    pub storage_locked: bool,
    pub lock_reason: Option<String>,
    pub prefs_locked: bool,
    pub prefs_error: Option<String>,
    pub has_unsaved_write_error: bool,
    pub last_write_error: Option<String>,
    pub corrupt_notebook_files: Vec<String>,
    pub wrong_account_notebook_files: Vec<String>,
    pub encrypted_foreign_files: Vec<String>,
    pub newer_version_notebook_files: Vec<String>,
    pub corrupt_trash_files: Vec<String>,
    pub truncated_notebook_count: usize,
}

impl LocalStorageStatus {
    #[must_use]
    pub fn total_decode_issue_count(&self) -> usize {
        self.corrupt_notebook_files
            .len()
            .saturating_add(self.wrong_account_notebook_files.len())
            .saturating_add(self.encrypted_foreign_files.len())
            .saturating_add(self.newer_version_notebook_files.len())
            .saturating_add(self.corrupt_trash_files.len())
            .saturating_add(usize::from(self.truncated_notebook_count > 0))
    }

    #[must_use]
    pub fn has_any_issue(&self) -> bool {
        self.storage_locked
            || self.prefs_locked
            || self.has_unsaved_write_error
            || self.total_decode_issue_count() > 0
    }
}

/// Summary returned by [`Session::rescan_local_library`] after reconciling external folder edits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RescanReport {
    pub added: usize,
    pub updated: usize,
    pub removed: usize,
    pub newly_corrupt: usize,
    pub recovered_corrupt: usize,
    pub prefs_reloaded: bool,
}

impl RescanReport {
    #[must_use]
    pub const fn changed(&self) -> bool {
        self.added > 0
            || self.updated > 0
            || self.removed > 0
            || self.newly_corrupt > 0
            || self.recovered_corrupt > 0
            || self.prefs_reloaded
    }
}

/// Snapshot scheduled for off-thread background autosave, stamped with a per-path epoch.
#[derive(Clone)]
pub struct AutosaveJob {
    pub slot_idx: usize,
    pub path: PathBuf,
    pub epoch: u64,
    pub doc: Arc<Document>,
    pub repo: Option<Arc<dyn LocalNotebookRepository>>,
    pub file_name: Option<String>,
}

impl std::fmt::Debug for AutosaveJob {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AutosaveJob")
            .field("slot_idx", &self.slot_idx)
            .field("path", &self.path)
            .field("epoch", &self.epoch)
            .field("file_name", &self.file_name)
            .finish_non_exhaustive()
    }
}

impl AutosaveJob {
    /// Executes this autosave snapshot through its [`LocalNotebookRepository`] when present,
    /// falling back to raw filesystem atomic replacement for direct path jobs.
    pub fn execute(&self, coordinator: &PathIoCoordinator) -> Result<bool, String> {
        if let (Some(repo), Some(file_name)) = (self.repo.as_deref(), self.file_name.as_deref()) {
            coordinator
                .write_document_to_repo_if_current(
                    repo,
                    RepositoryArea::Root,
                    file_name,
                    &self.path,
                    self.epoch,
                    &self.doc,
                )
                .map(|stamp| stamp.is_some())
        } else {
            coordinator.write_document_if_current(&self.path, self.epoch, &self.doc)
        }
    }
}

#[derive(Default)]
struct PathCoordinatorEntry {
    io_lock: Mutex<()>,
    epoch: AtomicU64,
    settled_epoch: AtomicU64,
}

/// Serializes filesystem writes, renames, and deletions per target path and rejects stale
/// background autosave snapshots superseded by newer synchronous edits or deletions.
#[derive(Debug, Default)]
pub struct PathIoCoordinator {
    paths: Mutex<HashMap<PathBuf, Arc<PathCoordinatorEntry>>>,
}

impl PathIoCoordinator {
    fn entry_for(&self, path: &Path) -> Arc<PathCoordinatorEntry> {
        let mut guard = self
            .paths
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(existing) = guard.get(path) {
            Arc::clone(existing)
        } else {
            let created = Arc::new(PathCoordinatorEntry::default());
            guard.insert(path.to_path_buf(), Arc::clone(&created));
            created
        }
    }

    /// Returns `true` when `path` has a scheduled autosave or synchronous write whose latest
    /// epoch has not yet completed on disk.
    #[must_use]
    pub fn has_pending_write(&self, path: &Path) -> bool {
        let entry = {
            let guard = self
                .paths
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            guard.get(path).cloned()
        };
        entry.is_some_and(|e| {
            e.epoch.load(Ordering::Acquire) > e.settled_epoch.load(Ordering::Acquire)
        })
    }

    /// Advances and returns the monotonic epoch for `path`.
    #[must_use]
    pub fn bump_epoch(&self, path: &Path) -> u64 {
        self.entry_for(path)
            .epoch
            .fetch_add(1, Ordering::AcqRel)
            .saturating_add(1)
    }

    /// Writes `doc` atomically to `path` only if `expected_epoch` is still the latest epoch
    /// queued for `path`. Returns `Ok(false)` when a newer write/delete superseded this snapshot.
    pub fn write_document_if_current(
        &self,
        path: &Path,
        expected_epoch: u64,
        doc: &Document,
    ) -> Result<bool, String> {
        let entry = self.entry_for(path);
        if entry.epoch.load(Ordering::Acquire) != expected_epoch {
            entry
                .settled_epoch
                .fetch_max(expected_epoch, Ordering::AcqRel);
            return Ok(false);
        }
        let mut snapshot = doc.clone();
        snapshot.sync_active_to_pages();
        let bytes = save_document_bytes_fast(&snapshot)
            .map_err(|err| format!("failed to serialize notebook: {err}"))?;

        let _io_guard = entry
            .io_lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if entry.epoch.load(Ordering::Acquire) != expected_epoch {
            entry
                .settled_epoch
                .fetch_max(expected_epoch, Ordering::AcqRel);
            return Ok(false);
        }
        papercraft_sync::write_bytes_atomic(path, &bytes)
            .map_err(|err| format!("failed to write `{}`: {err}", path.display()))?;
        entry
            .settled_epoch
            .fetch_max(expected_epoch, Ordering::AcqRel);
        Ok(true)
    }

    /// Synchronously advances `path`'s epoch, serializes `doc`, and writes atomically under the
    /// per-path I/O lock so in-flight background jobs can never clobber it.
    pub fn write_document_sync(&self, path: &Path, doc: &Document) -> Result<(), String> {
        let entry = self.entry_for(path);
        let new_epoch = entry.epoch.fetch_add(1, Ordering::AcqRel).saturating_add(1);
        let mut snapshot = doc.clone();
        snapshot.sync_active_to_pages();
        let bytes = save_document_bytes_fast(&snapshot)
            .map_err(|err| format!("failed to serialize notebook: {err}"))?;

        let _io_guard = entry
            .io_lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        papercraft_sync::write_bytes_atomic(path, &bytes)
            .map_err(|err| format!("failed to write `{}`: {err}", path.display()))?;
        entry.settled_epoch.fetch_max(new_epoch, Ordering::AcqRel);
        Ok(())
    }

    /// Synchronously writes pre-encoded bytes to `path` while invalidating older epochs.
    pub fn write_bytes_sync(&self, path: &Path, bytes: &[u8]) -> Result<(), String> {
        let entry = self.entry_for(path);
        let new_epoch = entry.epoch.fetch_add(1, Ordering::AcqRel).saturating_add(1);
        let _io_guard = entry
            .io_lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        papercraft_sync::write_bytes_atomic(path, bytes)
            .map_err(|err| format!("failed to write `{}`: {err}", path.display()))?;
        entry.settled_epoch.fetch_max(new_epoch, Ordering::AcqRel);
        Ok(())
    }

    /// Synchronously invalidates `path`'s epoch and removes it on disk if present.
    pub fn remove_file_sync(&self, path: &Path) -> std::io::Result<()> {
        let entry = self.entry_for(path);
        let new_epoch = entry.epoch.fetch_add(1, Ordering::AcqRel).saturating_add(1);
        let _io_guard = entry
            .io_lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let res = match fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(err),
        };
        if res.is_ok() {
            entry.settled_epoch.fetch_max(new_epoch, Ordering::AcqRel);
        }
        res
    }

    /// Synchronously invalidates both endpoints and renames `src` to `dst` in deadlock-free
    /// sorted lock order.
    pub fn rename_file_sync(&self, src: &Path, dst: &Path) -> std::io::Result<()> {
        if src == dst {
            return Ok(());
        }
        let e_src = self.entry_for(src);
        let e_dst = self.entry_for(dst);
        let src_epoch = e_src.epoch.fetch_add(1, Ordering::AcqRel).saturating_add(1);
        let dst_epoch = e_dst.epoch.fetch_add(1, Ordering::AcqRel).saturating_add(1);
        let (first, second) = if src <= dst {
            (&e_src, &e_dst)
        } else {
            (&e_dst, &e_src)
        };
        let _g1 = first
            .io_lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let _g2 = second
            .io_lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let res = papercraft_sync::rename_with_retry(src, dst);
        if res.is_ok() {
            e_src.settled_epoch.fetch_max(src_epoch, Ordering::AcqRel);
            e_dst.settled_epoch.fetch_max(dst_epoch, Ordering::AcqRel);
        }
        res
    }

    /// Writes `doc` atomically into `repo` only if `expected_epoch` is still the latest epoch
    /// queued for `key_path`. Returns `Ok(None)` when superseded by a newer write/delete.
    pub fn write_document_to_repo_if_current(
        &self,
        repo: &dyn LocalNotebookRepository,
        area: RepositoryArea,
        file_name: &str,
        key_path: &Path,
        expected_epoch: u64,
        doc: &Document,
    ) -> Result<Option<FileDiskStamp>, String> {
        let entry = self.entry_for(key_path);
        if entry.epoch.load(Ordering::Acquire) != expected_epoch {
            entry
                .settled_epoch
                .fetch_max(expected_epoch, Ordering::AcqRel);
            return Ok(None);
        }
        let mut snapshot = doc.clone();
        snapshot.sync_active_to_pages();
        let bytes = save_document_bytes_fast(&snapshot)
            .map_err(|err| format!("failed to serialize notebook: {err}"))?;

        let _io_guard = entry
            .io_lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if entry.epoch.load(Ordering::Acquire) != expected_epoch {
            entry
                .settled_epoch
                .fetch_max(expected_epoch, Ordering::AcqRel);
            return Ok(None);
        }
        let stamp = repo
            .write_bytes_atomic(area, file_name, &bytes)
            .map_err(|err| format!("failed to write `{file_name}`: {err}"))?;
        entry
            .settled_epoch
            .fetch_max(expected_epoch, Ordering::AcqRel);
        Ok(Some(stamp))
    }

    /// Synchronously advances `key_path`'s epoch, serializes `doc`, and writes atomically to `repo`.
    pub fn write_document_to_repo_sync(
        &self,
        repo: &dyn LocalNotebookRepository,
        area: RepositoryArea,
        file_name: &str,
        key_path: &Path,
        doc: &Document,
    ) -> Result<FileDiskStamp, String> {
        let entry = self.entry_for(key_path);
        let new_epoch = entry.epoch.fetch_add(1, Ordering::AcqRel).saturating_add(1);
        let mut snapshot = doc.clone();
        snapshot.sync_active_to_pages();
        let bytes = save_document_bytes_fast(&snapshot)
            .map_err(|err| format!("failed to serialize notebook: {err}"))?;

        let _io_guard = entry
            .io_lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let stamp = repo
            .write_bytes_atomic(area, file_name, &bytes)
            .map_err(|err| format!("failed to write `{file_name}`: {err}"))?;
        entry.settled_epoch.fetch_max(new_epoch, Ordering::AcqRel);
        Ok(stamp)
    }

    /// Synchronously writes pre-encoded bytes to `repo` while invalidating older epochs.
    pub fn write_bytes_to_repo_sync(
        &self,
        repo: &dyn LocalNotebookRepository,
        area: RepositoryArea,
        file_name: &str,
        key_path: &Path,
        bytes: &[u8],
    ) -> Result<FileDiskStamp, String> {
        let entry = self.entry_for(key_path);
        let new_epoch = entry.epoch.fetch_add(1, Ordering::AcqRel).saturating_add(1);
        let _io_guard = entry
            .io_lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let stamp = repo
            .write_bytes_atomic(area, file_name, bytes)
            .map_err(|err| format!("failed to write `{file_name}`: {err}"))?;
        entry.settled_epoch.fetch_max(new_epoch, Ordering::AcqRel);
        Ok(stamp)
    }

    /// Synchronously invalidates `key_path`'s epoch and removes `file_name` from `repo`.
    pub fn remove_file_from_repo_sync(
        &self,
        repo: &dyn LocalNotebookRepository,
        area: RepositoryArea,
        file_name: &str,
        key_path: &Path,
    ) -> Result<(), String> {
        let entry = self.entry_for(key_path);
        let new_epoch = entry.epoch.fetch_add(1, Ordering::AcqRel).saturating_add(1);
        let _io_guard = entry
            .io_lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        repo.remove_file(area, file_name)
            .map_err(|err| format!("failed to remove `{file_name}`: {err}"))?;
        entry.settled_epoch.fetch_max(new_epoch, Ordering::AcqRel);
        Ok(())
    }

    /// Synchronously invalidates both endpoints and moves/renames inside `repo`.
    #[allow(clippy::too_many_arguments)]
    pub fn rename_file_in_repo_sync(
        &self,
        repo: &dyn LocalNotebookRepository,
        src_area: RepositoryArea,
        src_name: &str,
        src_key: &Path,
        dst_area: RepositoryArea,
        dst_name: &str,
        dst_key: &Path,
    ) -> Result<(), String> {
        if src_area == dst_area && src_name == dst_name {
            return Ok(());
        }
        let e_src = self.entry_for(src_key);
        let e_dst = self.entry_for(dst_key);
        let src_epoch = e_src.epoch.fetch_add(1, Ordering::AcqRel).saturating_add(1);
        let dst_epoch = e_dst.epoch.fetch_add(1, Ordering::AcqRel).saturating_add(1);
        let (first, second) = if src_key <= dst_key {
            (&e_src, &e_dst)
        } else {
            (&e_dst, &e_src)
        };
        let _g1 = first
            .io_lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let _g2 = second
            .io_lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        repo.rename_file(src_area, src_name, dst_area, dst_name)
            .map_err(|err| format!("failed to rename `{src_name}` to `{dst_name}`: {err}"))?;
        e_src.settled_epoch.fetch_max(src_epoch, Ordering::AcqRel);
        e_dst.settled_epoch.fetch_max(dst_epoch, Ordering::AcqRel);
        Ok(())
    }
}

impl std::fmt::Debug for PathCoordinatorEntry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PathCoordinatorEntry")
            .field("epoch", &self.epoch.load(Ordering::Relaxed))
            .field("settled_epoch", &self.settled_epoch.load(Ordering::Relaxed))
            .finish_non_exhaustive()
    }
}

/// A notebook held for recovery after it is removed from the active library.
#[derive(Clone, Debug)]
pub struct TrashedNotebook {
    pub(crate) trash_id: String,
    pub doc: Arc<Document>,
    pub deleted_at_ms: i64,
    pub(crate) path: Option<PathBuf>,
}

#[derive(Clone, Default)]
pub(crate) struct LibraryState {
    pub(crate) dir: Option<PathBuf>,
    pub(crate) repo: Option<Arc<dyn LocalNotebookRepository>>,
    pub(crate) slot_files: Vec<Option<PathBuf>>,
    pub(crate) slot_dirty: Vec<bool>,
    pub(crate) slot_view_dirty: Vec<bool>,
    pub(crate) next_seq: u64,
    pub(crate) io_coordinator: Arc<PathIoCoordinator>,
    pub(crate) storage_status: LocalStorageStatus,
    pub(crate) trash_last_wall_ms: i64,
    pub(crate) known_file_stamps: HashMap<String, FileDiskStamp>,
    pub(crate) known_prefs_stamp: Option<FileDiskStamp>,
    pub(crate) write_frozen: bool,
}

impl std::fmt::Debug for LibraryState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LibraryState")
            .field("dir", &self.dir)
            .field("has_repo", &self.repo.is_some())
            .field("slot_count", &self.slot_files.len())
            .field("write_frozen", &self.write_frozen)
            .finish_non_exhaustive()
    }
}

impl LibraryState {
    pub(crate) fn is_active(&self) -> bool {
        self.repo.is_some() || self.dir.is_some()
    }

    pub(crate) fn clear_known_stamps_and_refresh(&mut self) {
        self.known_file_stamps.clear();
        self.known_prefs_stamp = None;
        let Some(ref repo) = self.repo else {
            return;
        };
        if let Ok(entries) = repo.list_entries(RepositoryArea::Root) {
            for entry in entries {
                if entry.is_dir || entry.is_symlink {
                    continue;
                }
                if is_notebook_filename(&entry.name) {
                    self.known_file_stamps.insert(entry.name, entry.stamp);
                } else if entry.name.eq_ignore_ascii_case(STUDIO_PREFS_FILE) {
                    self.known_prefs_stamp = Some(entry.stamp);
                }
            }
        }
    }

    pub(crate) fn slot_path_for_name(&self, area: RepositoryArea, name: &str) -> PathBuf {
        match (self.dir.as_deref(), area) {
            (Some(dir), RepositoryArea::Root) => dir.join(name),
            (Some(dir), RepositoryArea::Trash) => dir.join(TRASH_DIR).join(name),
            (None, RepositoryArea::Root) => PathBuf::from(name),
            (None, RepositoryArea::Trash) => PathBuf::from(TRASH_DIR).join(name),
        }
    }

    pub(crate) fn alloc_file_name_and_path(&mut self) -> (String, PathBuf) {
        let secs = papercraft_sync_protocol::now_unix_ms() / 1000;
        for _ in 0..10_000 {
            self.next_seq = self.next_seq.saturating_add(1);
            let name = format!("nb_{secs}_{:04}.pcraft", self.next_seq);
            let exists = self.repo.as_ref().map_or_else(
                || self.dir.as_ref().is_some_and(|d| d.join(&name).exists()),
                |r| r.exists(RepositoryArea::Root, &name),
            );
            if !exists {
                let path = self.slot_path_for_name(RepositoryArea::Root, &name);
                return (name, path);
            }
        }
        self.next_seq = self.next_seq.saturating_add(1);
        let name = format!("nb_fallback_{}.pcraft", self.next_seq);
        let path = self.slot_path_for_name(RepositoryArea::Root, &name);
        (name, path)
    }

    pub(crate) fn alloc_trash_name_and_path(
        &mut self,
        deleted_at_ms: i64,
    ) -> Option<(String, PathBuf)> {
        for _ in 0..10_000_u64 {
            self.next_seq = self.next_seq.saturating_add(1);
            let name = format!("trash_{deleted_at_ms}_{}.pcraft", self.next_seq);
            let exists = self.repo.as_ref().map_or_else(
                || {
                    self.dir
                        .as_ref()
                        .is_some_and(|d| d.join(TRASH_DIR).join(&name).exists())
                },
                |r| r.exists(RepositoryArea::Trash, &name),
            );
            if !exists {
                let path = self.slot_path_for_name(RepositoryArea::Trash, &name);
                return Some((name, path));
            }
        }
        None
    }
    pub(crate) fn sync_len(&mut self, count: usize) {
        self.slot_files.resize_with(count, || None);
        self.slot_dirty.resize(count, false);
        self.slot_view_dirty.resize(count, false);
    }

    pub(crate) fn mark_dirty(&mut self, index: usize, count: usize) {
        self.sync_len(count);
        if let Some(slot) = self.slot_dirty.get_mut(index) {
            *slot = true;
        }
    }

    pub(crate) fn mark_view_dirty(&mut self, index: usize, count: usize) {
        self.sync_len(count);
        if let Some(slot) = self.slot_view_dirty.get_mut(index) {
            *slot = true;
        }
    }

    pub(crate) fn promote_view_dirty_to_dirty(&mut self) {
        let len = self.slot_dirty.len().min(self.slot_view_dirty.len());
        for idx in 0..len {
            if self.slot_view_dirty[idx] {
                self.slot_dirty[idx] = true;
                self.slot_view_dirty[idx] = false;
            }
        }
    }

    pub(crate) fn push_slot(&mut self, path: Option<PathBuf>, dirty: bool, new_count: usize) {
        if self.slot_files.len() + 1 == new_count {
            self.slot_files.push(path);
            self.slot_dirty.push(dirty);
            self.slot_view_dirty.push(false);
        } else {
            self.sync_len(new_count);
            if let Some(last) = self.slot_files.last_mut() {
                *last = path;
            }
            if let Some(last) = self.slot_dirty.last_mut() {
                *last = dirty;
            }
            if let Some(last) = self.slot_view_dirty.last_mut() {
                *last = false;
            }
        }
    }

    pub(crate) fn remove_slot(&mut self, index: usize) {
        if index < self.slot_files.len()
            && let Some(path) = self.slot_files.remove(index)
            && self.is_active()
            && !self.storage_status.storage_locked
            && !self.write_frozen
        {
            if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                self.known_file_stamps.remove(name);
                if let Some(ref repo) = self.repo {
                    let _ = self.io_coordinator.remove_file_from_repo_sync(
                        repo.as_ref(),
                        RepositoryArea::Root,
                        name,
                        &path,
                    );
                } else {
                    let _ = self.io_coordinator.remove_file_sync(&path);
                }
            } else {
                let _ = self.io_coordinator.remove_file_sync(&path);
            }
        }
        if index < self.slot_dirty.len() {
            self.slot_dirty.remove(index);
        }
        if index < self.slot_view_dirty.len() {
            self.slot_view_dirty.remove(index);
        }
    }

    pub(crate) fn has_dirty(&self) -> bool {
        self.slot_dirty.iter().any(|&dirty| dirty)
    }

    pub(crate) fn alloc_file_path(&mut self, dir: &Path) -> PathBuf {
        let secs = papercraft_sync_protocol::now_unix_ms() / 1000;
        for _ in 0..10_000 {
            self.next_seq = self.next_seq.saturating_add(1);
            let candidate = dir.join(format!("nb_{secs}_{:04}.pcraft", self.next_seq));
            if !candidate.exists() {
                return candidate;
            }
        }
        self.next_seq = self.next_seq.saturating_add(1);
        dir.join(format!("nb_fallback_{}.pcraft", self.next_seq))
    }
}

pub const ENV_LIBRARY_DIR: &str = "PAPERCRAFT_LIBRARY_DIR";
pub const MSI_INSTALL_MARKER_FILE: &str = ".papercraft-installed";
pub const PORTABLE_MARKER_FILE: &str = "portable.txt";
const MAX_INSTALL_MARKER_BYTES: u64 = 4096;

/// Returns the OS-standard per-user PaperCraft library directory without inspecting the executable folder.
#[must_use]
pub fn os_user_library_dir() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let local_app_data = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    let app_data = std::env::var_os("APPDATA").map(PathBuf::from);
    let xdg_data_home = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from);
    os_fallback_library_dir_from_env(
        std::env::consts::OS,
        local_app_data.as_deref(),
        app_data.as_deref(),
        xdg_data_home.as_deref(),
        home.as_deref(),
    )
}

/// Resolves the library directory honoring `PAPERCRAFT_LIBRARY_DIR`, preferring the OS-standard
/// per-user directory when `prefer_os_user_dir` is `true` (such as MSI-installed builds).
#[must_use]
pub fn default_library_dir_for_mode(prefer_os_user_dir: bool) -> Option<PathBuf> {
    if let Some(override_dir) = std::env::var_os(ENV_LIBRARY_DIR) {
        let trimmed = override_dir.to_string_lossy();
        let clean = trimmed.trim();
        if !clean.is_empty() {
            return Some(PathBuf::from(clean));
        }
    }
    if prefer_os_user_dir {
        return os_user_library_dir().or_else(default_library_dir);
    }
    default_library_dir()
}

/// Returns the default PaperCraft library directory, falling back to an OS-standard writable
/// user-data location when installed via MSI or when the portable directory beside a system-installed
/// binary is read-only.
///
/// - Explicit `PAPERCRAFT_LIBRARY_DIR` env var override when set
/// - Standalone executables (Windows `.exe`, raw Unix binary): `<exe_dir>/library` (unless MSI-installed or fresh & read-only)
/// - Linux AppImage (`APPIMAGE` env var set): `<appimage_dir>/library` (or XDG user data fallback if read-only)
/// - macOS `.app` bundle (`*.app/Contents/MacOS/*`): `~/Library/Application Support/PaperCraft/library`
pub fn default_library_dir() -> Option<PathBuf> {
    if let Some(override_dir) = std::env::var_os(ENV_LIBRARY_DIR) {
        let trimmed = override_dir.to_string_lossy();
        let clean = trimmed.trim();
        if !clean.is_empty() {
            return Some(PathBuf::from(clean));
        }
    }
    let exe_path = std::env::current_exe().ok()?;
    let appimage = std::env::var_os("APPIMAGE").map(PathBuf::from);
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let fallback = os_user_library_dir();
    resolve_library_dir_with_fallback(
        &exe_path,
        appimage.as_deref(),
        home.as_deref(),
        fallback.as_deref(),
        probe_dir_writable,
    )
}

fn has_msi_install_marker_in_exe_dir(exe_path: &Path) -> bool {
    let Some(exe_dir) = exe_path.parent().filter(|p| !p.as_os_str().is_empty()) else {
        return false;
    };
    if exe_dir.join(PORTABLE_MARKER_FILE).is_file() {
        return false;
    }
    let marker = exe_dir.join(MSI_INSTALL_MARKER_FILE);
    let Ok(meta) = fs::metadata(&marker) else {
        return false;
    };
    if !meta.is_file() || meta.len() > MAX_INSTALL_MARKER_BYTES {
        return false;
    }
    let Ok(text) = fs::read_to_string(&marker) else {
        return false;
    };
    let mut is_msi = false;
    let mut marker_app: Option<&str> = None;
    for raw_line in text.lines() {
        let Some((key, val)) = raw_line.trim().split_once('=') else {
            continue;
        };
        let k = key.trim();
        let v = val.trim();
        if k.eq_ignore_ascii_case("install_kind") && v.eq_ignore_ascii_case("msi") {
            is_msi = true;
        } else if k.eq_ignore_ascii_case("app") {
            marker_app = Some(v);
        }
    }
    is_msi && marker_app.is_none_or(|val| val.eq_ignore_ascii_case("papercraft"))
}

fn non_empty_path(p: Option<&Path>) -> Option<&Path> {
    p.filter(|d| !d.as_os_str().is_empty())
}

fn os_fallback_library_dir_from_env(
    target_os: &str,
    local_app_data: Option<&Path>,
    app_data: Option<&Path>,
    xdg_data_home: Option<&Path>,
    home: Option<&Path>,
) -> Option<PathBuf> {
    match target_os {
        "windows" => non_empty_path(local_app_data)
            .or_else(|| non_empty_path(app_data))
            .map(|base| base.join("PaperCraft").join("library")),
        "macos" => non_empty_path(home).map(|h| {
            h.join("Library")
                .join("Application Support")
                .join("PaperCraft")
                .join("library")
        }),
        _ => non_empty_path(xdg_data_home)
            .map(|xdg| xdg.join("papercraft").join("library"))
            .or_else(|| {
                non_empty_path(home).map(|h| {
                    h.join(".local")
                        .join("share")
                        .join("papercraft")
                        .join("library")
                })
            }),
    }
}

fn has_existing_library_data(dir: &Path) -> bool {
    if !dir.is_dir() {
        return false;
    }
    for marker in [
        papercraft_sync::GLOBAL_SYNC_FILE,
        papercraft_sync::PROFILES_DIR,
        papercraft_sync::ACCOUNTS_DIR,
        LIBRARY_MARKER_FILE,
        STUDIO_PREFS_FILE,
        papercraft_sync::STUDIO_PREFS_ENC_FILENAME,
        papercraft_sync::SYNC_MANIFEST_FILE,
        papercraft_sync::SYNC_MANIFEST_ENC_FILENAME,
    ] {
        if dir.join(marker).exists() {
            return true;
        }
    }
    fs::read_dir(dir).ok().is_some_and(|entries| {
        entries
            .flatten()
            .take(64)
            .any(|entry| is_notebook_file(&entry.path()))
    })
}

fn probe_dir_writable(dir: &Path) -> bool {
    let existing_anchor = if dir.exists() {
        if !dir.is_dir() {
            return false;
        }
        dir.to_path_buf()
    } else {
        let Some(found) = dir
            .ancestors()
            .find(|anc| !anc.as_os_str().is_empty() && anc.exists())
        else {
            return false;
        };
        if !found.is_dir() {
            return false;
        }
        found.to_path_buf()
    };

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let probe_path = existing_anchor.join(format!(
        ".papercraft-dir-probe-{}-{nanos}",
        std::process::id()
    ));
    match fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&probe_path)
    {
        Ok(file) => {
            drop(file);
            let _ = fs::remove_file(&probe_path);
            true
        }
        Err(_) => false,
    }
}

fn resolve_library_dir_with_fallback<F>(
    exe_path: &Path,
    appimage: Option<&Path>,
    home: Option<&Path>,
    fallback: Option<&Path>,
    probe_writable: F,
) -> Option<PathBuf>
where
    F: Fn(&Path) -> bool,
{
    let primary = resolve_library_dir(exe_path, appimage, home)?;
    let has_portable = exe_path
        .parent()
        .is_some_and(|dir| dir.join(PORTABLE_MARKER_FILE).is_file());
    if !has_portable
        && has_msi_install_marker_in_exe_dir(exe_path)
        && let Some(fb) = fallback.filter(|p| !p.as_os_str().is_empty())
    {
        return Some(fb.to_path_buf());
    }
    if has_existing_library_data(&primary) {
        return Some(primary);
    }
    if probe_writable(&primary) {
        return Some(primary);
    }
    if let Some(fb) = fallback.filter(|p| !p.as_os_str().is_empty() && *p != primary.as_path()) {
        return Some(fb.to_path_buf());
    }
    Some(primary)
}

fn resolve_library_dir(
    exe_path: &Path,
    appimage: Option<&Path>,
    home: Option<&Path>,
) -> Option<PathBuf> {
    if let Some(img) = appimage.filter(|p| !p.as_os_str().is_empty())
        && let Some(parent) = img.parent().filter(|p| !p.as_os_str().is_empty())
    {
        return Some(parent.join("library"));
    }
    if is_inside_macos_app_bundle(exe_path)
        && let Some(home_dir) = home.filter(|p| !p.as_os_str().is_empty())
    {
        return Some(
            home_dir
                .join("Library")
                .join("Application Support")
                .join("PaperCraft")
                .join("library"),
        );
    }
    library_dir_for_exe(exe_path)
}

fn is_inside_macos_app_bundle(exe_path: &Path) -> bool {
    let Some(macos_dir) = exe_path.parent() else {
        return false;
    };
    let Some(contents_dir) = macos_dir.parent() else {
        return false;
    };
    let Some(bundle_dir) = contents_dir.parent() else {
        return false;
    };
    macos_dir.file_name().and_then(|n| n.to_str()) == Some("MacOS")
        && contents_dir.file_name().and_then(|n| n.to_str()) == Some("Contents")
        && bundle_dir
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("app"))
}

fn library_dir_for_exe(exe_path: &Path) -> Option<PathBuf> {
    let exe_dir = exe_path.parent()?;
    if exe_dir.as_os_str().is_empty() {
        return None;
    }
    Some(exe_dir.join("library"))
}

struct StarterNotebookSpec {
    title: &'static str,
    preset: NotebookPreset,
    cover: NotebookCover,
    folder_path: &'static str,
    favorite: bool,
    tags: &'static [&'static str],
}

/// Demo folder seeded exclusively in the WebAssembly browser demo (`Session::open_web_cache`).
/// Uses no custom color override so it renders with the active theme's default folder color.
const STARTER_FOLDERS: &[&str] = &["Notes"];

/// Lucide "Memo" icon shown on the starter folder card in the browser demo.
const STARTER_FOLDER_ICON: &str = "lucide:notebook-pen";

/// Demo tag seeded exclusively in the WebAssembly browser demo (`Session::open_web_cache`).
const STARTER_TAG_COLORS: &[(&str, &str)] = &[("example", "#0D9488")];

/// Demo notebook seeded exclusively in the WebAssembly browser demo (`Session::open_web_cache`).
const STARTER_NOTEBOOK_SPECS: &[StarterNotebookSpec] = &[StarterNotebookSpec {
    title: "Sample Notebook",
    preset: NotebookPreset::EverydayLined,
    cover: NotebookCover::ClassicNavy,
    folder_path: "Notes",
    favorite: false,
    tags: &["example"],
}];

/// Builds the pre-populated demo notebook shown exclusively in the WebAssembly browser demo.
pub(crate) fn starter_documents() -> Vec<Document> {
    let now = unix_now_ms();
    STARTER_NOTEBOOK_SPECS
        .iter()
        .map(|spec| {
            let mut doc = spec.preset.create_document();
            doc.id = Uuid::new_v4().to_string();
            doc.title = spec.title.to_string();
            doc.cover = spec.cover;
            doc.folder_path = spec.folder_path.to_string();
            doc.favorite = spec.favorite;
            doc.tags = sanitize_notebook_tags(
                &spec
                    .tags
                    .iter()
                    .map(|tag| (*tag).to_string())
                    .collect::<Vec<_>>(),
            );
            doc.paper_color = papercraft_doc::PaperColor::PureWhite;
            doc.created_at_ms = now;
            doc.updated_at_ms = now;
            doc.meta_updated_at_ms = now;
            doc.sync_active_to_pages();
            for page in &mut doc.pages {
                page.paper_color = papercraft_doc::PaperColor::PureWhite;
            }
            let _ = doc.ensure_cover_page();
            doc.load_active_from_pages();
            doc
        })
        .collect()
}

/// Seeds the demo folder and tag color used exclusively in the WebAssembly browser demo.
pub(crate) fn seed_starter_library_prefs(prefs: &mut UserStudioConfig) {
    let mut folders = prefs.library_folders.clone();
    let mut icons = prefs.library_folder_icons.clone();
    for folder_path in STARTER_FOLDERS {
        folders.push((*folder_path).to_string());
        icons
            .entry((*folder_path).to_ascii_lowercase())
            .or_insert_with(|| STARTER_FOLDER_ICON.to_string());
    }
    prefs.library_folders = sanitize_library_folders(&folders);
    prefs.library_folder_icons = sanitize_library_folder_icons(&icons);

    let mut tag_colors = prefs.library_tag_colors.clone();
    for (tag, hex) in STARTER_TAG_COLORS {
        if let Some(color) = Color::from_hex(hex) {
            tag_colors
                .entry((*tag).to_ascii_lowercase())
                .or_insert(color);
        }
    }
    prefs.library_tag_colors = sanitize_library_tag_colors(&tag_colors);
}

fn is_notebook_file(path: &Path) -> bool {
    path.is_file()
        && path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(papercraft_sync::is_any_notebook_filename)
}

/// Counts non-empty `.pcraft` / `.ncraft` files in `dir` without creating folders or parsing file contents.
pub(crate) fn count_ncraft_files_in_dir(dir: &Path) -> usize {
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    let mut count = 0usize;
    for entry in entries.flatten() {
        let path = entry.path();
        if is_notebook_file(&path) && entry.metadata().is_ok_and(|meta| meta.len() > 0) {
            count = count.saturating_add(1);
            if count >= MAX_NOTEBOOKS {
                break;
            }
        }
    }
    count
}

#[derive(Default)]
struct LibraryDecodeReport {
    corrupt_notebook_files: Vec<String>,
    wrong_account_notebook_files: Vec<String>,
    encrypted_foreign_files: Vec<String>,
    newer_version_notebook_files: Vec<String>,
    truncated_notebook_count: usize,
}

fn push_bounded_file_name(list: &mut Vec<String>, path: &Path) {
    if list.len() >= MAX_REPORTED_DECODE_FILES {
        return;
    }
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .map_or_else(|| path.display().to_string(), str::to_string);
    if !list.iter().any(|existing| existing == &name) {
        list.push(name);
    }
}

fn is_atomic_temp_filename(name: &str) -> bool {
    let Some((_, suffix)) = name.rsplit_once(".tmp.") else {
        return false;
    };
    let mut parts = suffix.split('.');
    let Some(pid) = parts.next() else {
        return false;
    };
    let Some(seq) = parts.next() else {
        return false;
    };
    parts.next().is_none()
        && !pid.is_empty()
        && pid.chars().all(|c| c.is_ascii_digit())
        && !seq.is_empty()
        && seq.chars().all(|c| c.is_ascii_digit())
}

/// Removes orphaned `.tmp.<pid>.<seq>` atomic-write staging files from `dir` when the caller
/// holds the exclusive workspace lock and storage is not in read-only recovery mode.
pub(crate) fn sweep_stale_temp_files(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten().take(MAX_TRASH_SCAN_FILES) {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !is_atomic_temp_filename(name) {
            continue;
        }
        if fs::symlink_metadata(&path)
            .is_ok_and(|meta| meta.is_file() && !meta.file_type().is_symlink())
        {
            let _ = fs::remove_file(&path);
        }
    }
}

struct LoadedEntry {
    file_name: String,
    stamp: FileDiskStamp,
    path: PathBuf,
    doc: Document,
}

fn looks_like_valid_notebook_header(raw: &[u8]) -> bool {
    if raw.is_empty() {
        return false;
    }
    if raw.starts_with(BINARY_MAGIC) || raw.starts_with(LEGACY_BINARY_MAGIC) {
        return true;
    }
    let trimmed = raw
        .strip_prefix(&[0xEF, 0xBB, 0xBF])
        .unwrap_or(raw)
        .iter()
        .copied()
        .find(|b| !b.is_ascii_whitespace());
    trimmed == Some(b'{')
}

/// Derives a deterministic RFC 4122 UUID v4 string from `(original_id, file_name)` so externally
/// duplicated `.pcraft` files receive a stable unique ID even across read-only restarts.
pub(crate) fn deterministic_duplicate_notebook_id(original_id: &str, file_name: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"papercraft:dup-copy:v1:");
    hasher.update(original_id.as_bytes());
    hasher.update(b"\0");
    hasher.update(file_name.to_ascii_lowercase().as_bytes());
    let digest = hasher.finalize();
    let mut bytes = [0u8; 16];
    bytes.copy_from_slice(&digest[..16]);
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    Uuid::from_bytes(bytes).to_string()
}

fn looks_like_copy_filename(file_name: &str) -> bool {
    let stem = Path::new(file_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(file_name);
    let lower = stem.to_ascii_lowercase();
    lower.ends_with(')')
        && stem.rfind(" (").is_some_and(|idx| {
            stem[idx + 2..stem.len() - 1]
                .chars()
                .all(|c| c.is_ascii_digit())
        })
        || lower.contains(" - copy")
        || lower.contains(" copy")
        || lower.contains("_migrated_")
}

fn format_duplicate_copy_title(
    original_title: &str,
    existing_titles_lower: &mut HashSet<String>,
) -> String {
    let base = sanitize_notebook_title(original_title);
    if !existing_titles_lower.contains(&base.to_ascii_lowercase()) {
        existing_titles_lower.insert(base.to_ascii_lowercase());
        return base;
    }
    let first = sanitize_notebook_title(&format!("{base} (Copy)"));
    if !existing_titles_lower.contains(&first.to_ascii_lowercase()) {
        existing_titles_lower.insert(first.to_ascii_lowercase());
        return first;
    }
    for n in 2..=99 {
        let candidate = sanitize_notebook_title(&format!("{base} (Copy {n})"));
        if !existing_titles_lower.contains(&candidate.to_ascii_lowercase()) {
            existing_titles_lower.insert(candidate.to_ascii_lowercase());
            return candidate;
        }
    }
    first
}

fn decode_validated_notebook_bytes(
    file_name: &str,
    stamp: FileDiskStamp,
    raw: &[u8],
) -> Result<Document, FormatError> {
    if raw.is_empty() {
        return Err(FormatError::InvalidFormat(format!(
            "`{file_name}` is empty (0 bytes)"
        )));
    }
    if raw.len() as u64 > MAX_NOTEBOOK_FILE_BYTES {
        return Err(FormatError::PayloadTooLarge {
            limit_bytes: MAX_NOTEBOOK_FILE_BYTES as usize,
        });
    }
    if !looks_like_valid_notebook_header(raw) {
        return Err(FormatError::InvalidFormat(format!(
            "`{file_name}` has an unrecognized header"
        )));
    }
    let mut doc = load_document_bytes(raw)?;
    doc.title = sanitize_notebook_title(&doc.title);
    doc.sync_active_to_pages();
    doc.load_active_from_pages();
    if doc.updated_at_ms == 0 {
        doc.updated_at_ms = stamp.modified_ms.max(doc.created_at_ms);
    }
    if doc.created_at_ms == 0 {
        doc.created_at_ms = if doc.updated_at_ms > 0 {
            stamp.modified_ms.min(doc.updated_at_ms)
        } else {
            stamp.modified_ms
        };
    }
    Ok(doc)
}

fn deduplicate_loaded_entries(
    loaded: &mut [LoadedEntry],
    repo: &dyn LocalNotebookRepository,
    preferred_manifest: Option<&SyncManifest>,
    allow_writes: bool,
) {
    let mut by_id: HashMap<String, Vec<usize>> = HashMap::new();
    let mut used_ids: HashSet<String> = HashSet::new();
    let mut used_titles: HashSet<String> = HashSet::new();

    for (idx, entry) in loaded.iter().enumerate() {
        let clean_id = sanitize_notebook_id(&entry.doc.id);
        if !clean_id.is_empty() {
            by_id.entry(clean_id.clone()).or_default().push(idx);
            used_ids.insert(clean_id);
        }
        used_titles.insert(entry.doc.title.to_ascii_lowercase());
    }

    for (orig_id, mut indices) in by_id {
        if indices.len() <= 1 {
            continue;
        }
        let manifest_bound = preferred_manifest
            .and_then(|m| m.meta(&orig_id))
            .and_then(|m| m.local_file.as_deref());
        indices.sort_by(|&a, &b| {
            let ea = &loaded[a];
            let eb = &loaded[b];
            let a_bound = manifest_bound.is_some_and(|f| f.eq_ignore_ascii_case(&ea.file_name));
            let b_bound = manifest_bound.is_some_and(|f| f.eq_ignore_ascii_case(&eb.file_name));
            b_bound
                .cmp(&a_bound)
                .then_with(|| {
                    looks_like_copy_filename(&ea.file_name)
                        .cmp(&looks_like_copy_filename(&eb.file_name))
                })
                .then_with(|| eb.stamp.modified_ms.cmp(&ea.stamp.modified_ms))
                .then_with(|| ea.file_name.cmp(&eb.file_name))
        });

        for &dup_idx in indices.iter().skip(1) {
            let file_name = loaded[dup_idx].file_name.clone();
            let mut candidate_id = deterministic_duplicate_notebook_id(&orig_id, &file_name);
            let mut salt = 1u32;
            while used_ids.contains(&candidate_id) {
                candidate_id =
                    deterministic_duplicate_notebook_id(&orig_id, &format!("{file_name}#{salt}"));
                salt = salt.saturating_add(1);
            }
            used_ids.insert(candidate_id.clone());
            loaded[dup_idx].doc.id = candidate_id;
            loaded[dup_idx].doc.title =
                format_duplicate_copy_title(&loaded[dup_idx].doc.title, &mut used_titles);
            loaded[dup_idx].doc.sync_active_to_pages();
            loaded[dup_idx].doc.load_active_from_pages();
            if allow_writes
                && let Ok(bytes) = save_document_bytes_fast(&loaded[dup_idx].doc)
                && let Ok(new_stamp) =
                    repo.write_bytes_atomic(RepositoryArea::Root, &file_name, &bytes)
            {
                loaded[dup_idx].stamp = new_stamp;
            }
        }
    }
}

fn read_library_entries_from_repo(
    repo: &dyn LocalNotebookRepository,
    preferred_manifest: Option<&SyncManifest>,
    allow_writes: bool,
) -> (
    Vec<LoadedEntry>,
    HashMap<String, FileDiskStamp>,
    LibraryDecodeReport,
) {
    let mut report = LibraryDecodeReport::default();
    let mut stamps = HashMap::new();
    let Ok(entries) = repo.list_entries(RepositoryArea::Root) else {
        return (Vec::new(), stamps, report);
    };
    let fs_root = repo.fs_path().map(Path::to_path_buf);
    let mut loaded = Vec::new();
    for entry in entries {
        if entry.is_dir || entry.is_symlink || !is_notebook_filename(&entry.name) {
            continue;
        }
        let path = match fs_root.as_deref() {
            Some(dir) => dir.join(&entry.name),
            None => PathBuf::from(&entry.name),
        };
        stamps.insert(entry.name.clone(), entry.stamp);
        if entry.stamp.len == 0 || entry.stamp.len > MAX_NOTEBOOK_FILE_BYTES {
            log::warn!(
                "Skipping invalid-size notebook `{}` ({} bytes)",
                entry.name,
                entry.stamp.len
            );
            push_bounded_file_name(&mut report.corrupt_notebook_files, &path);
            continue;
        }
        let raw = match repo.read_bytes(RepositoryArea::Root, &entry.name) {
            Ok(bytes) => bytes,
            Err(StorageError::WrongAccount(_)) => {
                log::warn!(
                    "Isolating wrong-account encrypted notebook `{}`",
                    entry.name
                );
                push_bounded_file_name(&mut report.wrong_account_notebook_files, &path);
                continue;
            }
            Err(err) => {
                log::warn!("Failed reading notebook `{}`: {err}", entry.name);
                push_bounded_file_name(&mut report.corrupt_notebook_files, &path);
                continue;
            }
        };
        if !repo.is_encrypted() && papercraft_sync::is_pce1_envelope(&raw) {
            log::warn!(
                "Isolating encrypted notebook `{}` in unencrypted profile",
                entry.name
            );
            push_bounded_file_name(&mut report.encrypted_foreign_files, &path);
            continue;
        }
        let doc = match decode_validated_notebook_bytes(&entry.name, entry.stamp, &raw) {
            Ok(doc) => doc,
            Err(FormatError::UnsupportedVersion(ver)) => {
                log::warn!(
                    "Skipping newer-version notebook `{}` (schema/binary v{ver})",
                    entry.name
                );
                push_bounded_file_name(&mut report.newer_version_notebook_files, &path);
                continue;
            }
            Err(err) => {
                log::warn!("Skipping corrupted notebook `{}`: {err}", entry.name);
                push_bounded_file_name(&mut report.corrupt_notebook_files, &path);
                continue;
            }
        };
        loaded.push(LoadedEntry {
            file_name: entry.name,
            stamp: entry.stamp,
            path,
            doc,
        });
    }

    deduplicate_loaded_entries(&mut loaded, repo, preferred_manifest, allow_writes);
    for entry in &loaded {
        stamps.insert(entry.file_name.clone(), entry.stamp);
    }

    loaded.sort_by(|a, b| {
        b.doc
            .updated_at_ms
            .cmp(&a.doc.updated_at_ms)
            .then_with(|| b.stamp.modified_ms.cmp(&a.stamp.modified_ms))
            .then_with(|| b.doc.created_at_ms.cmp(&a.doc.created_at_ms))
            .then_with(|| {
                a.doc
                    .title
                    .to_ascii_lowercase()
                    .cmp(&b.doc.title.to_ascii_lowercase())
            })
            .then_with(|| a.doc.id.cmp(&b.doc.id))
            .then_with(|| a.path.cmp(&b.path))
    });
    if loaded.len() > MAX_NOTEBOOKS {
        report.truncated_notebook_count = loaded.len() - MAX_NOTEBOOKS;
        log::warn!(
            "Library `{}` contains {} notebooks; truncating active view to {MAX_NOTEBOOKS}",
            repo.display_location(),
            loaded.len()
        );
        loaded.truncate(MAX_NOTEBOOKS);
    }
    (loaded, stamps, report)
}

fn write_document_file(path: &Path, doc: &Document) -> Result<(), String> {
    let mut snapshot = doc.clone();
    snapshot.sync_active_to_pages();
    let bytes = save_document_bytes_fast(&snapshot)
        .map_err(|err| format!("failed to serialize notebook: {err}"))?;
    papercraft_sync::write_bytes_atomic(path, &bytes)
        .map_err(|err| format!("failed to write `{}`: {err}", path.display()))
}

fn parse_trash_filename(path: &Path) -> Option<i64> {
    let stem = path.file_stem()?.to_str()?.strip_prefix("trash_")?;
    let mut parts = stem.split('_');
    let deleted_at_ms = parts.next()?.parse::<i64>().ok()?;
    let _sequence = parts.next()?.parse::<u64>().ok()?;
    parts.next().is_none().then_some(deleted_at_ms)
}

fn read_trash_entries_from_repo(
    repo: &dyn LocalNotebookRepository,
    allow_disk_cleanup: bool,
    last_trash_wall_ms: i64,
) -> (Vec<TrashedNotebook>, Vec<String>, i64) {
    let mut corrupt_trash = Vec::new();
    let now_ms = unix_now_ms();
    let clock_jumped = last_trash_wall_ms > 0
        && now_ms.saturating_sub(last_trash_wall_ms) > MAX_PLAUSIBLE_WALL_JUMP_MS;
    if clock_jumped {
        log::warn!(
            "Skipping automatic Trash expiration due to forward clock jump ({last_trash_wall_ms} -> {now_ms})"
        );
    }
    let next_wall_ms = if clock_jumped {
        last_trash_wall_ms
    } else {
        now_ms.max(last_trash_wall_ms)
    };
    let Ok(entries) = repo.list_entries(RepositoryArea::Trash) else {
        return (Vec::new(), corrupt_trash, next_wall_ms);
    };
    let fs_trash_dir = repo.fs_path().map(|p| p.join(TRASH_DIR));
    let mut paths: Vec<(i64, String, PathBuf)> = entries
        .into_iter()
        .take(MAX_TRASH_SCAN_FILES)
        .filter_map(|entry| {
            if entry.is_dir || entry.is_symlink || !is_notebook_filename(&entry.name) {
                return None;
            }
            let path = match fs_trash_dir.as_deref() {
                Some(dir) => dir.join(&entry.name),
                None => PathBuf::from(TRASH_DIR).join(&entry.name),
            };
            let deleted_at_ms = parse_trash_filename(&path)?;
            Some((deleted_at_ms.min(now_ms), entry.name, path))
        })
        .collect();
    paths.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.2.cmp(&b.2)));

    let mut loaded = Vec::new();
    for (deleted_at_ms, name, path) in paths {
        let expired = now_ms.saturating_sub(deleted_at_ms) >= TRASH_RETENTION_MS;
        if expired && allow_disk_cleanup && !clock_jumped {
            let _ = repo.remove_file(RepositoryArea::Trash, &name);
            continue;
        }
        if loaded.len() >= MAX_TRASH_NOTEBOOKS {
            continue;
        }
        let raw = match repo.read_bytes(RepositoryArea::Trash, &name) {
            Ok(bytes) => bytes,
            Err(err) => {
                log::warn!("Failed reading Trash item `{name}`: {err}");
                push_bounded_file_name(&mut corrupt_trash, &path);
                continue;
            }
        };
        let mut doc = match load_document_bytes(&raw) {
            Ok(doc) => doc,
            Err(err) => {
                log::warn!("Skipping unreadable Trash item `{name}`: {err}");
                push_bounded_file_name(&mut corrupt_trash, &path);
                continue;
            }
        };
        doc.title = sanitize_notebook_title(&doc.title);
        doc.sync_active_to_pages();
        doc.load_active_from_pages();
        loaded.push(TrashedNotebook {
            trash_id: Uuid::new_v4().to_string(),
            doc: Arc::new(doc),
            deleted_at_ms,
            path: Some(path),
        });
    }
    (loaded, corrupt_trash, next_wall_ms)
}

fn unix_now_ms() -> i64 {
    papercraft_sync_protocol::now_unix_ms()
}

enum PrefsLoadOutcome {
    Loaded(Box<UserStudioConfig>, Option<FileDiskStamp>),
    Missing,
    Corrupt(String),
}

fn load_prefs_from_repo_checked(
    repo: &dyn LocalNotebookRepository,
    allow_writes: bool,
) -> PrefsLoadOutcome {
    let entries = repo.list_entries(RepositoryArea::Root).unwrap_or_default();
    let prefs_entry = entries
        .into_iter()
        .find(|e| !e.is_dir && !e.is_symlink && e.name.eq_ignore_ascii_case(STUDIO_PREFS_FILE));
    let Some(entry) = prefs_entry else {
        return PrefsLoadOutcome::Missing;
    };
    if entry.stamp.len > MAX_PREFS_FILE_BYTES {
        log::warn!(
            "Preserving oversized `{STUDIO_PREFS_FILE}` ({} bytes > {MAX_PREFS_FILE_BYTES})",
            entry.stamp.len
        );
        return PrefsLoadOutcome::Corrupt(format!(
            "`{STUDIO_PREFS_FILE}` exceeds the 256 MiB limit"
        ));
    }
    let raw_bytes = match repo.read_bytes(RepositoryArea::Root, STUDIO_PREFS_FILE) {
        Ok(bytes) => bytes,
        Err(StorageError::NotFound(_)) => return PrefsLoadOutcome::Missing,
        Err(err) => {
            log::warn!("Failed reading `{STUDIO_PREFS_FILE}`: {err}");
            return PrefsLoadOutcome::Corrupt(format!(
                "failed to read `{STUDIO_PREFS_FILE}`: {err}"
            ));
        }
    };
    match serde_json::from_slice::<UserStudioConfig>(&raw_bytes) {
        Ok(cfg) => {
            let needs_migration =
                cfg.infinite_starter_presets_rev < papercraft_doc::INFINITE_PRESETS_MIGRATION_REV;
            let clean = cfg.sanitized();
            let mut stamp = entry.stamp;
            if needs_migration
                && allow_writes
                && let Ok(new_stamp) = write_prefs_to_repo(repo, &clean)
            {
                stamp = new_stamp;
            }
            PrefsLoadOutcome::Loaded(Box::new(clean), Some(stamp))
        }
        Err(err) => {
            log::warn!("Preserving malformed `{STUDIO_PREFS_FILE}`: {err}");
            PrefsLoadOutcome::Corrupt(format!("malformed `{STUDIO_PREFS_FILE}`: {err}"))
        }
    }
}

fn write_prefs_to_repo(
    repo: &dyn LocalNotebookRepository,
    prefs: &UserStudioConfig,
) -> Result<FileDiskStamp, String> {
    let clean = prefs.sanitized();
    let json = serde_json::to_string_pretty(&clean)
        .map_err(|err| format!("failed to serialize studio preferences: {err}"))?;
    repo.write_bytes_atomic(RepositoryArea::Root, STUDIO_PREFS_FILE, json.as_bytes())
        .map_err(|err| format!("failed to write `{STUDIO_PREFS_FILE}`: {err}"))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LibraryInitMode {
    EmptyClean,
    BlankPlaceholderOnly,
}

impl Session {
    /// Opens (or initializes cleanly) a persistent `.pcraft` notebook library in `dir`.
    pub fn open_library(dir: PathBuf) -> Self {
        Self::open_library_mode(dir, LibraryInitMode::EmptyClean).0
    }

    /// Opens a persistent library backed by any [`LocalNotebookRepository`] implementation.
    pub fn open_library_repository(repo: Arc<dyn LocalNotebookRepository>) -> Self {
        Self::open_library_repo_with_lock(repo, LibraryInitMode::EmptyClean, false, None, 0, None).0
    }

    pub(crate) fn open_library_mode(dir: PathBuf, mode: LibraryInitMode) -> (Self, bool) {
        Self::open_library_mode_with_lock(dir, mode, false, None, 0)
    }

    pub(crate) fn open_library_mode_with_lock(
        dir: PathBuf,
        mode: LibraryInitMode,
        inherited_storage_locked: bool,
        inherited_lock_reason: Option<String>,
        last_trash_wall_ms: i64,
    ) -> (Self, bool) {
        let repo: Arc<dyn LocalNotebookRepository> =
            Arc::new(FsNotebookRepository::new(dir, StorageLocation::Default));
        Self::open_library_repo_with_lock(
            repo,
            mode,
            inherited_storage_locked,
            inherited_lock_reason,
            last_trash_wall_ms,
            None,
        )
    }

    pub(crate) fn open_library_repo_with_lock(
        repo: Arc<dyn LocalNotebookRepository>,
        mode: LibraryInitMode,
        inherited_storage_locked: bool,
        inherited_lock_reason: Option<String>,
        last_trash_wall_ms: i64,
        preferred_manifest: Option<&SyncManifest>,
    ) -> (Self, bool) {
        let dir = repo.fs_path().map(Path::to_path_buf);
        let mut storage_locked = inherited_storage_locked;
        let mut lock_reason = inherited_lock_reason;
        if !storage_locked && let Err(err) = repo.verify_writable() {
            storage_locked = true;
            lock_reason.get_or_insert_with(|| {
                format!(
                    "Library folder `{}` is not writable ({err}).",
                    repo.display_location()
                )
            });
            if dir.as_deref().is_some_and(|p| !p.is_dir()) {
                let status = LocalStorageStatus {
                    active: true,
                    storage_locked: true,
                    lock_reason,
                    ..Default::default()
                };
                return (Self::with_empty_library_and_status(None, status), false);
            }
        }
        if dir.as_deref().is_some_and(|p| !p.is_dir()) {
            let status = LocalStorageStatus {
                active: true,
                storage_locked: true,
                lock_reason: lock_reason.or_else(|| {
                    Some(format!(
                        "Library folder `{}` could not be opened.",
                        repo.display_location()
                    ))
                }),
                ..Default::default()
            };
            return (Self::with_empty_library_and_status(None, status), false);
        }

        let (prefs, prefs_locked, prefs_error, known_prefs_stamp) =
            match load_prefs_from_repo_checked(repo.as_ref(), !storage_locked) {
                PrefsLoadOutcome::Loaded(cfg, stamp) => (*cfg, false, None, stamp),
                PrefsLoadOutcome::Missing => (UserStudioConfig::default(), false, None, None),
                PrefsLoadOutcome::Corrupt(err) => {
                    (UserStudioConfig::default(), true, Some(err), None)
                }
            };

        let marker_exists = repo.exists(RepositoryArea::Root, LIBRARY_MARKER_FILE);
        let (loaded, known_file_stamps, decode_report) =
            read_library_entries_from_repo(repo.as_ref(), preferred_manifest, !storage_locked);
        let (trashed_notebooks, corrupt_trash_files, next_trash_wall_ms) =
            read_trash_entries_from_repo(repo.as_ref(), !storage_locked, last_trash_wall_ms);

        let status = LocalStorageStatus {
            active: true,
            storage_locked,
            lock_reason,
            prefs_locked,
            prefs_error,
            has_unsaved_write_error: false,
            last_write_error: None,
            corrupt_notebook_files: decode_report.corrupt_notebook_files,
            wrong_account_notebook_files: decode_report.wrong_account_notebook_files,
            encrypted_foreign_files: decode_report.encrypted_foreign_files,
            newer_version_notebook_files: decode_report.newer_version_notebook_files,
            corrupt_trash_files,
            truncated_notebook_count: decode_report.truncated_notebook_count,
        };

        if loaded.is_empty() {
            if mode == LibraryInitMode::BlankPlaceholderOnly && !marker_exists {
                let mut session = Self {
                    prefs,
                    ..Default::default()
                };
                session.apply_pen_size_preferences();
                session.library = LibraryState {
                    dir,
                    repo: Some(repo),
                    slot_files: vec![None],
                    slot_dirty: vec![false],
                    slot_view_dirty: vec![false],
                    next_seq: 0,
                    io_coordinator: Arc::new(PathIoCoordinator::default()),
                    storage_status: status,
                    trash_last_wall_ms: next_trash_wall_ms,
                    known_file_stamps,
                    known_prefs_stamp,
                    write_frozen: false,
                };
                session.trashed_notebooks = trashed_notebooks;
                return (session, true);
            }
            let mut session = Self {
                prefs,
                ..Default::default()
            };
            session.apply_pen_size_preferences();
            session.replace_notebooks_for_library(Vec::new(), dir);
            session.library.repo = Some(Arc::clone(&repo));
            session.library.storage_status = status;
            session.library.trash_last_wall_ms = next_trash_wall_ms;
            session.library.known_file_stamps = known_file_stamps;
            session.library.known_prefs_stamp = known_prefs_stamp;
            session.trashed_notebooks = trashed_notebooks;
            if !storage_locked {
                let _ = session.save_library();
                if !marker_exists {
                    let _ =
                        repo.write_bytes_atomic(RepositoryArea::Root, LIBRARY_MARKER_FILE, b"1");
                }
            }
            return (session, false);
        }

        if !marker_exists && !storage_locked {
            let _ = repo.write_bytes_atomic(RepositoryArea::Root, LIBRARY_MARKER_FILE, b"1");
        }

        let mut docs = Vec::with_capacity(loaded.len());
        let mut files = Vec::with_capacity(loaded.len());
        for entry in loaded {
            docs.push(Arc::new(entry.doc));
            files.push(Some(entry.path));
        }

        let mut session = Self::new((*docs[0]).clone());
        let count = docs.len();
        session.prefs = prefs;
        session.apply_pen_size_preferences();
        session.notebooks = docs;
        session.active_notebook = 0;
        session.doc = Arc::clone(&session.notebooks[0]);
        session.library = LibraryState {
            dir,
            repo: Some(repo),
            slot_files: files,
            slot_dirty: vec![false; count],
            slot_view_dirty: vec![false; count],
            next_seq: count as u64,
            io_coordinator: Arc::new(PathIoCoordinator::default()),
            storage_status: status,
            trash_last_wall_ms: next_trash_wall_ms,
            known_file_stamps,
            known_prefs_stamp,
            write_frozen: false,
        };
        session.trashed_notebooks = trashed_notebooks;
        (session, false)
    }

    fn with_empty_library_and_status(dir: Option<PathBuf>, status: LocalStorageStatus) -> Self {
        let mut session = Self::default();
        session.replace_notebooks_for_library(Vec::new(), dir);
        session.library.storage_status = status;
        session
    }

    pub(crate) fn replace_notebooks_for_library(
        &mut self,
        docs: Vec<Document>,
        dir: Option<PathBuf>,
    ) {
        let arc_docs: Vec<Arc<Document>> = docs
            .into_iter()
            .take(MAX_NOTEBOOKS)
            .map(|mut d| {
                d.sync_active_to_pages();
                Arc::new(d)
            })
            .collect();
        let count = arc_docs.len();
        let mut blank = Document::default();
        blank.sync_active_to_pages();
        self.doc = match arc_docs.first() {
            Some(doc) => Arc::clone(doc),
            None => Arc::new(blank),
        };
        let repo = dir.clone().map(|d| {
            Arc::new(FsNotebookRepository::new(d, StorageLocation::Default))
                as Arc<dyn LocalNotebookRepository>
        });
        let mut lib = LibraryState {
            dir: dir.clone(),
            repo,
            slot_files: vec![None; count],
            slot_dirty: vec![dir.is_some(); count],
            slot_view_dirty: vec![false; count],
            next_seq: 0,
            io_coordinator: Arc::clone(&self.library.io_coordinator),
            storage_status: self.library.storage_status.clone(),
            trash_last_wall_ms: self.library.trash_last_wall_ms,
            known_file_stamps: HashMap::new(),
            known_prefs_stamp: None,
            write_frozen: false,
        };
        if let Some(ref lib_dir) = dir {
            for idx in 0..count {
                let candidate = lib_dir.join(format!("nb_{:04}.pcraft", idx + 1));
                let path = if candidate.exists() {
                    lib.alloc_file_path(lib_dir)
                } else {
                    candidate
                };
                lib.slot_files[idx] = Some(path);
            }
            lib.next_seq = count as u64;
        }
        self.notebooks = arc_docs;
        self.active_notebook = 0;
        self.library = lib;
    }

    /// Returns the active library directory if filesystem-backed persistence is enabled.
    pub fn library_dir(&self) -> Option<&Path> {
        self.library.dir.as_deref()
    }

    /// Returns the active [`LocalNotebookRepository`] when local persistence is enabled.
    #[must_use]
    pub fn local_repository(&self) -> Option<Arc<dyn LocalNotebookRepository>> {
        self.library.repo.clone()
    }

    /// Returns `true` if any notebook has unsaved changes relative to local persistence.
    pub fn has_dirty_notebooks(&self) -> bool {
        self.library.is_active() && self.library.has_dirty()
    }

    /// Returns `true` if the notebook slot at `index` has unsaved local edits pending flush.
    #[must_use]
    pub fn is_notebook_dirty(&self, index: usize) -> bool {
        self.library.is_active() && self.library.slot_dirty.get(index).copied().unwrap_or(false)
    }

    /// Returns the shared per-path I/O coordinator for serializing writes and deletions.
    #[must_use]
    pub fn path_io_coordinator(&self) -> Arc<PathIoCoordinator> {
        Arc::clone(&self.library.io_coordinator)
    }

    /// Returns the current local disk persistence status and any recovery warnings.
    #[must_use]
    pub fn local_storage_status(&self) -> &LocalStorageStatus {
        &self.library.storage_status
    }

    /// Returns `true` when local filesystem writes are paused in read-only recovery mode or frozen
    /// during a transactional folder migration.
    #[must_use]
    pub fn is_local_storage_locked(&self) -> bool {
        self.library.write_frozen
            || self.library.storage_status.storage_locked
            || self.sync.root_storage_locked
            || self.sync.lock_released_for_handoff
    }

    /// Promotes any view-only dirty slots (such as last viewed page) for the next autosave pass.
    pub fn promote_view_dirty_for_autosave(&mut self) {
        if !self.is_local_storage_locked() {
            self.library.promote_view_dirty_to_dirty();
        }
    }

    pub fn record_local_write_error(&mut self, err: String) {
        if self.is_local_storage_locked() {
            return;
        }
        self.library.storage_status.has_unsaved_write_error = true;
        self.library.storage_status.last_write_error = Some(err);
    }

    pub fn clear_local_write_error(&mut self) {
        self.library.storage_status.has_unsaved_write_error = false;
        self.library.storage_status.last_write_error = None;
    }

    /// Attempts an immediate synchronous flush of pending local documents, prefs, and manifests.
    pub fn retry_local_storage_writes(&mut self) -> Result<(), String> {
        if self.is_local_storage_locked() {
            return Err(self
                .library
                .storage_status
                .lock_reason
                .clone()
                .unwrap_or_else(|| "Local storage is in read-only recovery mode.".to_string()));
        }
        self.library.promote_view_dirty_to_dirty();
        self.save_library()?;
        if !self.library.storage_status.prefs_locked {
            self.save_prefs()?;
        }
        self.persist_manifest_checked()?;
        self.persist_global_state_checked()?;
        self.clear_local_write_error();
        Ok(())
    }

    /// Saves custom palettes and user pen presets to `studio_prefs.json` when persistence is enabled.
    pub fn save_prefs(&self) -> Result<(), String> {
        if self.is_local_storage_locked() {
            return Err("Local storage is in read-only recovery mode.".to_string());
        }
        if self.library.storage_status.prefs_locked {
            return Err("Preferences are preserved in read-only recovery mode.".to_string());
        }
        if let Some(ref repo) = self.library.repo {
            write_prefs_to_repo(repo.as_ref(), &self.prefs).map(|_| ())
        } else if let Some(ref dir) = self.library.dir {
            let repo = FsNotebookRepository::new(dir.clone(), StorageLocation::Default);
            write_prefs_to_repo(&repo, &self.prefs).map(|_| ())
        } else {
            Ok(())
        }
    }

    pub(crate) fn persist_prefs_best_effort(&mut self) {
        if !self.library.is_active()
            || self.is_local_storage_locked()
            || self.library.storage_status.prefs_locked
        {
            return;
        }
        let res = if let Some(ref repo) = self.library.repo {
            write_prefs_to_repo(repo.as_ref(), &self.prefs)
        } else if let Some(ref dir) = self.library.dir {
            let repo = FsNotebookRepository::new(dir.clone(), StorageLocation::Default);
            write_prefs_to_repo(&repo, &self.prefs)
        } else {
            return;
        };
        match res {
            Ok(stamp) => {
                self.library.known_prefs_stamp = Some(stamp);
                if !self.has_dirty_notebooks() {
                    self.clear_local_write_error();
                }
            }
            Err(err) => {
                log::warn!("Failed saving preferences: {err}");
                self.record_local_write_error(err);
            }
        }
    }

    pub(crate) fn persist_library_best_effort(&mut self) {
        if !self.library.is_active() || self.is_local_storage_locked() {
            return;
        }
        if let Err(err) = self.save_library() {
            log::warn!("Failed saving library notebooks: {err}");
        }
    }

    /// Collects [`AutosaveJob`] snapshots for all dirty notebooks and clears their dirty flags
    /// so callers can write snapshots off the UI thread with epoch-based race protection.
    pub fn take_dirty_notebook_snapshots(&mut self) -> Result<Vec<AutosaveJob>, String> {
        self.sync_active_notebook_slot();
        if self.is_local_storage_locked() || !self.library.is_active() {
            return Ok(Vec::new());
        }
        if let Some(ref dir) = self.library.dir
            && let Err(err) = fs::create_dir_all(dir)
        {
            let msg = format!(
                "failed to prepare library folder `{}`: {err}",
                dir.display()
            );
            self.record_local_write_error(msg.clone());
            return Err(msg);
        }

        let repo = self.library.repo.clone();
        let count = self.notebooks.len();
        self.library.sync_len(count);

        let mut out = Vec::new();
        for idx in 0..count {
            let needs_save = self.library.slot_dirty[idx] || self.library.slot_files[idx].is_none();
            if !needs_save {
                continue;
            }
            let (file_name, path) = match self.library.slot_files[idx].clone() {
                Some(existing) => {
                    let name = existing
                        .file_name()
                        .and_then(|n| n.to_str())
                        .map(str::to_string);
                    (name, existing)
                }
                None => {
                    let (allocated_name, allocated_path) = self.library.alloc_file_name_and_path();
                    self.library.slot_files[idx] = Some(allocated_path.clone());
                    (Some(allocated_name), allocated_path)
                }
            };
            let epoch = self.library.io_coordinator.bump_epoch(&path);
            self.library.slot_dirty[idx] = false;
            self.library.slot_view_dirty[idx] = false;
            out.push(AutosaveJob {
                slot_idx: idx,
                path,
                epoch,
                doc: Arc::clone(&self.notebooks[idx]),
                repo: repo.clone(),
                file_name,
            });
        }
        Ok(out)
    }

    /// Re-marks a notebook slot dirty if an asynchronous save failed for `path`.
    pub fn mark_slot_dirty_if_matching(&mut self, slot_idx: usize, path: &Path) {
        if self
            .library
            .slot_files
            .get(slot_idx)
            .and_then(Option::as_ref)
            .is_some_and(|existing| existing == path)
        {
            self.library.mark_dirty(slot_idx, self.notebooks.len());
            return;
        }
        if let Some(found_idx) = self
            .library
            .slot_files
            .iter()
            .position(|existing| existing.as_deref() == Some(path))
        {
            self.library.mark_dirty(found_idx, self.notebooks.len());
        }
    }

    /// Saves all dirty notebooks in `self.notebooks` to the active [`LocalNotebookRepository`].
    pub fn save_library(&mut self) -> Result<usize, String> {
        if self.is_local_storage_locked() {
            return Err("Local storage is in read-only recovery mode.".to_string());
        }
        let snapshots = self.take_dirty_notebook_snapshots()?;
        let mut saved = 0usize;
        for (idx, job) in snapshots.iter().enumerate() {
            let write_res =
                if let (Some(repo), Some(name)) = (job.repo.as_deref(), job.file_name.as_deref()) {
                    self.library
                        .io_coordinator
                        .write_document_to_repo_if_current(
                            repo,
                            RepositoryArea::Root,
                            name,
                            &job.path,
                            job.epoch,
                            &job.doc,
                        )
                        .map(|stamp_opt| {
                            if let Some(stamp) = stamp_opt {
                                self.library
                                    .known_file_stamps
                                    .insert(name.to_string(), stamp);
                            }
                        })
                } else {
                    self.library
                        .io_coordinator
                        .write_document_if_current(&job.path, job.epoch, &job.doc)
                        .map(|_| ())
                };
            if let Err(err) = write_res {
                for rem in &snapshots[idx..] {
                    self.mark_slot_dirty_if_matching(rem.slot_idx, &rem.path);
                }
                self.record_local_write_error(err.clone());
                return Err(err);
            }
            saved = saved.saturating_add(1);
        }
        if !snapshots.is_empty() {
            self.clear_local_write_error();
        }
        Ok(saved)
    }

    /// Moves an active notebook into the 30-day recovery area without discarding its pages.
    pub(crate) fn move_notebook_to_trash(&mut self, index: usize) -> Result<(), String> {
        if self.is_local_storage_locked() {
            return Err("Local storage is in read-only recovery mode.".to_string());
        }
        self.cleanup_expired_trash();
        if index >= self.notebooks.len() {
            return Err("notebook index out of bounds".to_string());
        }
        if self.trashed_notebooks.len() >= MAX_TRASH_NOTEBOOKS {
            return Err(
                "Trash is full. Restore an item or wait for expired items to clear before deleting another notebook."
                    .to_string(),
            );
        }

        let Some(doc) = self.notebooks.get(index).cloned() else {
            return Err("notebook index out of bounds".to_string());
        };
        let bytes = save_document_bytes(&doc)
            .map_err(|err| format!("failed to serialize notebook for Trash: {err}"))?;
        let deleted_at_ms = unix_now_ms();
        let mut trash_entry = TrashedNotebook {
            trash_id: Uuid::new_v4().to_string(),
            doc: Arc::clone(&doc),
            deleted_at_ms,
            path: None,
        };

        if self.library.is_active() {
            let Some((trash_name, path)) = self.library.alloc_trash_name_and_path(deleted_at_ms)
            else {
                return Err("could not allocate a file name in Trash".to_string());
            };
            if let Some(ref repo) = self.library.repo {
                self.library
                    .io_coordinator
                    .write_bytes_to_repo_sync(
                        repo.as_ref(),
                        RepositoryArea::Trash,
                        &trash_name,
                        &path,
                        &bytes,
                    )
                    .map_err(|err| format!("failed to save notebook in Trash: {err}"))?;
                if let Some(source) = self.library.slot_files.get(index).and_then(Option::as_ref)
                    && let Some(src_name) = source.file_name().and_then(|n| n.to_str())
                    && repo.exists(RepositoryArea::Root, src_name)
                    && let Err(err) = self.library.io_coordinator.remove_file_from_repo_sync(
                        repo.as_ref(),
                        RepositoryArea::Root,
                        src_name,
                        source,
                    )
                {
                    let _ = self.library.io_coordinator.remove_file_from_repo_sync(
                        repo.as_ref(),
                        RepositoryArea::Trash,
                        &trash_name,
                        &path,
                    );
                    return Err(format!(
                        "failed to remove the notebook from the library: {err}"
                    ));
                }
                if let Some(source) = self.library.slot_files.get(index).and_then(Option::as_ref)
                    && let Some(src_name) = source.file_name().and_then(|n| n.to_str())
                {
                    self.library.known_file_stamps.remove(src_name);
                }
            } else if let Some(ref dir) = self.library.dir {
                let trash_dir = dir.join(TRASH_DIR);
                fs::create_dir_all(&trash_dir).map_err(|err| {
                    format!(
                        "failed to prepare Trash folder `{}`: {err}",
                        trash_dir.display()
                    )
                })?;
                self.library
                    .io_coordinator
                    .write_bytes_sync(&path, &bytes)
                    .map_err(|err| format!("failed to save notebook in Trash: {err}"))?;
                if let Some(source) = self.library.slot_files.get(index).and_then(Option::as_ref)
                    && source.exists()
                    && let Err(err) = self.library.io_coordinator.remove_file_sync(source)
                {
                    let _ = self.library.io_coordinator.remove_file_sync(&path);
                    return Err(format!(
                        "failed to remove the notebook from the library: {err}"
                    ));
                }
            }
            trash_entry.path = Some(path);
        }
        self.library.trash_last_wall_ms = deleted_at_ms.max(self.library.trash_last_wall_ms);
        self.sync.manifest.last_trash_wall_ms = self
            .sync
            .manifest
            .last_trash_wall_ms
            .max(self.library.trash_last_wall_ms);
        self.trashed_notebooks.push(trash_entry);
        Ok(())
    }

    /// Stores a trashed notebook into the active Trash list and persists it via the active repo.
    pub(crate) fn add_trash_entry_persisted(
        &mut self,
        mut doc: Document,
        deleted_at_ms: i64,
    ) -> Result<(), String> {
        if self.is_local_storage_locked() {
            return Err("Local storage is in read-only recovery mode.".to_string());
        }
        if self.trashed_notebooks.len() >= MAX_TRASH_NOTEBOOKS {
            return Err(
                "Trash is full. Restore an item or wait for expired items to clear before importing more trash."
                    .to_string(),
            );
        }
        doc.sync_active_to_pages();
        let doc_arc = Arc::new(doc);
        let mut trash_entry = TrashedNotebook {
            trash_id: Uuid::new_v4().to_string(),
            doc: Arc::clone(&doc_arc),
            deleted_at_ms,
            path: None,
        };
        if self.library.is_active() {
            let Some((trash_name, path)) = self.library.alloc_trash_name_and_path(deleted_at_ms)
            else {
                return Err("could not allocate a file name in Trash".to_string());
            };
            if let Some(ref repo) = self.library.repo {
                self.library.io_coordinator.write_document_to_repo_sync(
                    repo.as_ref(),
                    RepositoryArea::Trash,
                    &trash_name,
                    &path,
                    &doc_arc,
                )?;
            } else {
                if let Some(ref dir) = self.library.dir {
                    let trash_dir = dir.join(TRASH_DIR);
                    fs::create_dir_all(&trash_dir).map_err(|err| {
                        format!(
                            "failed to prepare Trash folder `{}`: {err}",
                            trash_dir.display()
                        )
                    })?;
                }
                self.library
                    .io_coordinator
                    .write_document_sync(&path, &doc_arc)?;
            }
            trash_entry.path = Some(path);
        }
        self.trashed_notebooks.push(trash_entry);
        Ok(())
    }

    /// Restores a notebook from Trash and makes it the active notebook.
    pub(crate) fn restore_trashed_notebook(&mut self, index: usize) -> Result<(), String> {
        if self.is_local_storage_locked() {
            return Err("Local storage is in read-only recovery mode.".to_string());
        }
        if self.notebooks.len() >= MAX_NOTEBOOKS {
            return Err(format!(
                "library is limited to {MAX_NOTEBOOKS} open notebooks"
            ));
        }
        if index >= self.trashed_notebooks.len() {
            return Err("trash index out of bounds".to_string());
        }

        let entry = self
            .trashed_notebooks
            .get(index)
            .cloned()
            .ok_or_else(|| "trash item is no longer available".to_string())?;
        if unix_now_ms().saturating_sub(entry.deleted_at_ms) >= TRASH_RETENTION_MS
            && !(self.library.trash_last_wall_ms > 0
                && unix_now_ms().saturating_sub(self.library.trash_last_wall_ms)
                    > MAX_PLAUSIBLE_WALL_JUMP_MS)
        {
            self.cleanup_expired_trash();
            return Err("this notebook has expired from Trash".to_string());
        }
        self.cleanup_expired_trash();
        let Some(index) =
            self.trashed_notebooks
                .iter()
                .position(|item| match (&entry.path, &item.path) {
                    (Some(target), Some(candidate)) => target == candidate,
                    _ => Arc::ptr_eq(&entry.doc, &item.doc),
                })
        else {
            return Err("trash item is no longer available".to_string());
        };
        let Some(entry) = self.trashed_notebooks.get(index).cloned() else {
            return Err("trash item is no longer available".to_string());
        };
        let restored_path = if self.library.is_active() {
            let (dst_name, path) = self.library.alloc_file_name_and_path();
            if let Some(ref repo) = self.library.repo {
                if let Some(source) = entry.path.as_ref()
                    && let Some(src_name) = source.file_name().and_then(|n| n.to_str())
                    && repo.exists(RepositoryArea::Trash, src_name)
                {
                    self.library.io_coordinator.rename_file_in_repo_sync(
                        repo.as_ref(),
                        RepositoryArea::Trash,
                        src_name,
                        source,
                        RepositoryArea::Root,
                        &dst_name,
                        &path,
                    )?;
                } else {
                    let stamp = self.library.io_coordinator.write_document_to_repo_sync(
                        repo.as_ref(),
                        RepositoryArea::Root,
                        &dst_name,
                        &path,
                        &entry.doc,
                    )?;
                    self.library.known_file_stamps.insert(dst_name, stamp);
                }
            } else if let Some(source) = entry.path.as_ref() {
                if source.exists() {
                    self.library
                        .io_coordinator
                        .rename_file_sync(source, &path)
                        .map_err(|err| format!("failed to restore notebook from Trash: {err}"))?;
                } else {
                    self.library
                        .io_coordinator
                        .write_document_sync(&path, &entry.doc)?;
                }
            } else {
                self.library
                    .io_coordinator
                    .write_document_sync(&path, &entry.doc)?;
            }
            Some(path)
        } else {
            None
        };

        let mut restored_doc = (*entry.doc).clone();
        if restored_doc.id.is_empty() {
            restored_doc.id = Uuid::new_v4().to_string();
        }
        let restored_id = restored_doc.id.clone();
        let restored_arc = Arc::new(restored_doc);

        self.trashed_notebooks.remove(index);
        self.notebooks.push(Arc::clone(&restored_arc));
        let new_index = self.notebooks.len().saturating_sub(1);
        self.library
            .push_slot(restored_path.clone(), false, self.notebooks.len());
        self.active_notebook = new_index;
        self.doc = Arc::clone(&restored_arc);
        self.history.clear();
        self.sync_restore_notebook_slot(new_index, &restored_id);
        self.bump_revision();
        Ok(())
    }

    /// Removes items whose 30-day recovery period has ended.
    pub(crate) fn cleanup_expired_trash(&mut self) {
        if self.is_local_storage_locked() {
            return;
        }
        let now_ms = unix_now_ms();
        let last_wall = self.library.trash_last_wall_ms;
        if last_wall > 0 && now_ms.saturating_sub(last_wall) > MAX_PLAUSIBLE_WALL_JUMP_MS {
            log::warn!(
                "Skipping automatic Trash purge due to forward wall-clock jump ({last_wall} -> {now_ms})"
            );
            return;
        }
        self.library.trash_last_wall_ms = now_ms.max(last_wall);
        let mut removed_any = false;
        let mut keep = Vec::with_capacity(self.trashed_notebooks.len());
        for entry in self.trashed_notebooks.drain(..) {
            if now_ms.saturating_sub(entry.deleted_at_ms) >= TRASH_RETENTION_MS {
                if let Some(path) = entry.path.as_ref() {
                    if let Some(ref repo) = self.library.repo
                        && let Some(name) = path.file_name().and_then(|n| n.to_str())
                    {
                        let _ = self.library.io_coordinator.remove_file_from_repo_sync(
                            repo.as_ref(),
                            RepositoryArea::Trash,
                            name,
                            path,
                        );
                    } else {
                        let _ = self.library.io_coordinator.remove_file_sync(path);
                    }
                }
                removed_any = true;
            } else {
                keep.push(entry);
            }
        }
        self.trashed_notebooks = keep;
        if self.sync.track_manifest
            && (!self.trashed_notebooks.is_empty() || removed_any)
            && (removed_any
                || now_ms.saturating_sub(self.sync.manifest.last_trash_wall_ms) >= 3_600_000)
        {
            self.sync.manifest.last_trash_wall_ms = self.library.trash_last_wall_ms;
            self.sync_persist_manifest();
        }
    }

    /// Performs a lightweight stat-first scan of the active account repository to detect
    /// externally added, updated, or recovered `.pcraft` files without overwriting newer or dirty
    /// in-memory edits and without emitting false cloud tombstones.
    pub fn rescan_local_library(&mut self) -> Result<RescanReport, String> {
        self.rescan_local_library_inner(false, false)
    }

    /// Rescans the active account repository in response to an external storage provider
    /// notification or explicit reload request. When `refresh_provider` is `true`, first asks
    /// remote/virtual providers to refresh cached metadata. Files whose provider omits
    /// modification timestamps (`modified_ms == 0`) are re-verified by content hash.
    pub fn rescan_local_library_external(
        &mut self,
        refresh_provider: bool,
    ) -> Result<RescanReport, String> {
        self.rescan_local_library_inner(refresh_provider, true)
    }

    fn rescan_local_library_inner(
        &mut self,
        refresh_provider: bool,
        recheck_unstamped: bool,
    ) -> Result<RescanReport, String> {
        if self.library.write_frozen || self.live_stroke.is_some() || self.live_eraser.is_some() {
            return Ok(RescanReport::default());
        }
        let Some(repo) = self.library.repo.clone() else {
            return Ok(RescanReport::default());
        };
        if refresh_provider {
            repo.refresh_before_open();
        }
        let entries = match repo.list_entries(RepositoryArea::Root) {
            Ok(entries) => entries,
            Err(err) => {
                let reason = format!(
                    "Storage folder `{}` is unreachable ({err}).",
                    repo.display_location()
                );
                self.library.storage_status.storage_locked = true;
                self.library.storage_status.lock_reason = Some(reason.clone());
                return Err(reason);
            }
        };

        let mut current_stamps: HashMap<String, FileDiskStamp> = HashMap::new();
        let mut current_prefs_stamp: Option<FileDiskStamp> = None;
        for entry in entries {
            if entry.is_dir || entry.is_symlink {
                continue;
            }
            if is_notebook_filename(&entry.name) {
                current_stamps.insert(entry.name, entry.stamp);
            } else if entry.name.eq_ignore_ascii_case(STUDIO_PREFS_FILE) {
                current_prefs_stamp = Some(entry.stamp);
            }
        }

        let had_corrupt = !self
            .library
            .storage_status
            .corrupt_notebook_files
            .is_empty()
            || !self
                .library
                .storage_status
                .newer_version_notebook_files
                .is_empty();
        let prefs_changed = current_prefs_stamp != self.library.known_prefs_stamp
            || (recheck_unstamped
                && current_prefs_stamp.is_some_and(|stamp| stamp.modified_ms == 0));
        let has_unstamped_notebook =
            recheck_unstamped && current_stamps.values().any(|s| s.modified_ms == 0);
        if !had_corrupt
            && !prefs_changed
            && !has_unstamped_notebook
            && current_stamps == self.library.known_file_stamps
        {
            return Ok(RescanReport::default());
        }

        let mut report = RescanReport::default();
        self.reconcile_rescan_notebooks(
            repo.as_ref(),
            &current_stamps,
            recheck_unstamped,
            &mut report,
        );
        if prefs_changed {
            self.reconcile_rescan_prefs(repo.as_ref(), current_prefs_stamp, &mut report);
        }
        self.library.known_file_stamps = current_stamps;
        if report.changed() {
            self.sync_reconcile_slots();
            self.sync_persist_manifest();
            self.bump_revision();
        }
        Ok(report)
    }

    fn reconcile_rescan_notebooks(
        &mut self,
        repo: &dyn LocalNotebookRepository,
        current_stamps: &HashMap<String, FileDiskStamp>,
        recheck_unstamped: bool,
        report: &mut RescanReport,
    ) {
        let mut sorted_names: Vec<String> = current_stamps.keys().cloned().collect();
        sorted_names.sort();

        for name in sorted_names {
            let Some(&stamp) = current_stamps.get(&name) else {
                continue;
            };
            let was_corrupt = self
                .library
                .storage_status
                .corrupt_notebook_files
                .iter()
                .any(|f| f == &name)
                || self
                    .library
                    .storage_status
                    .newer_version_notebook_files
                    .iter()
                    .any(|f| f == &name);
            let stamp_reliable = !recheck_unstamped || stamp.modified_ms != 0;
            let unchanged_known = !was_corrupt
                && stamp_reliable
                && self.library.known_file_stamps.get(&name) == Some(&stamp)
                && self.find_slot_by_filename(&name).is_some();
            if unchanged_known {
                continue;
            }
            self.process_rescanned_file(repo, &name, stamp, was_corrupt, report);
        }

        // Prune corrupt markers for files that no longer exist on disk.
        self.library
            .storage_status
            .corrupt_notebook_files
            .retain(|f| current_stamps.contains_key(f));
        self.library
            .storage_status
            .newer_version_notebook_files
            .retain(|f| current_stamps.contains_key(f));

        // For local-only profiles, remove clean slots whose file was deleted externally.
        // Cloud accounts never auto-emit tombstones on passive rescan to protect server copies.
        if !self.is_viewing_cloud() {
            let mut idx = self.notebooks.len();
            while idx > 0 {
                idx -= 1;
                let dirty = self.library.slot_dirty.get(idx).copied().unwrap_or(false);
                let pending_write = self
                    .library
                    .slot_files
                    .get(idx)
                    .and_then(Option::as_ref)
                    .is_some_and(|p| self.library.io_coordinator.has_pending_write(p));
                if dirty || pending_write {
                    continue;
                }
                let missing = self
                    .library
                    .slot_files
                    .get(idx)
                    .and_then(Option::as_ref)
                    .and_then(|p| p.file_name().and_then(|n| n.to_str()))
                    .is_some_and(|name| !current_stamps.contains_key(name));
                if missing {
                    self.notebooks.remove(idx);
                    if idx < self.library.slot_files.len() {
                        self.library.slot_files.remove(idx);
                    }
                    if idx < self.library.slot_dirty.len() {
                        self.library.slot_dirty.remove(idx);
                    }
                    if idx < self.library.slot_view_dirty.len() {
                        self.library.slot_view_dirty.remove(idx);
                    }
                    if idx < self.sync.slot_ids.len() {
                        self.sync.slot_ids.remove(idx);
                    }
                    if idx < self.sync.slot_dirty_hash.len() {
                        self.sync.slot_dirty_hash.remove(idx);
                    }
                    if idx < self.sync.slot_edit_gen.len() {
                        self.sync.slot_edit_gen.remove(idx);
                    }
                    if idx < self.sync.slot_placeholder_blank.len() {
                        self.sync.slot_placeholder_blank.remove(idx);
                    }
                    report.removed = report.removed.saturating_add(1);
                }
            }
            if !self.notebooks.is_empty() {
                let next_active = self.active_notebook.min(self.notebooks.len() - 1);
                self.active_notebook = next_active;
                self.doc = Arc::clone(&self.notebooks[next_active]);
            }
        }
    }

    fn process_rescanned_file(
        &mut self,
        repo: &dyn LocalNotebookRepository,
        name: &str,
        stamp: FileDiskStamp,
        was_corrupt: bool,
        report: &mut RescanReport,
    ) {
        let path = self.library.slot_path_for_name(RepositoryArea::Root, name);
        if stamp.len == 0 || stamp.len > MAX_NOTEBOOK_FILE_BYTES {
            self.record_rescan_corrupt(&path, false, was_corrupt, report);
            return;
        }
        let raw = match repo.read_bytes(RepositoryArea::Root, name) {
            Ok(bytes) => bytes,
            Err(StorageError::WrongAccount(_)) => {
                push_bounded_file_name(
                    &mut self.library.storage_status.wrong_account_notebook_files,
                    &path,
                );
                if !was_corrupt {
                    report.newly_corrupt = report.newly_corrupt.saturating_add(1);
                }
                return;
            }
            Err(_) => {
                self.record_rescan_corrupt(&path, false, was_corrupt, report);
                return;
            }
        };
        if !repo.is_encrypted() && papercraft_sync::is_pce1_envelope(&raw) {
            push_bounded_file_name(
                &mut self.library.storage_status.encrypted_foreign_files,
                &path,
            );
            if !was_corrupt {
                report.newly_corrupt = report.newly_corrupt.saturating_add(1);
            }
            return;
        }
        let mut doc = match decode_validated_notebook_bytes(name, stamp, &raw) {
            Ok(doc) => doc,
            Err(FormatError::UnsupportedVersion(_)) => {
                self.record_rescan_corrupt(&path, true, was_corrupt, report);
                return;
            }
            Err(_) => {
                self.record_rescan_corrupt(&path, false, was_corrupt, report);
                return;
            }
        };

        if was_corrupt {
            self.library
                .storage_status
                .corrupt_notebook_files
                .retain(|f| f != name);
            self.library
                .storage_status
                .newer_version_notebook_files
                .retain(|f| f != name);
            report.recovered_corrupt = report.recovered_corrupt.saturating_add(1);
        }

        if let Some(slot_idx) = self.find_slot_by_filename(name) {
            let slot_dirty = self
                .library
                .slot_dirty
                .get(slot_idx)
                .copied()
                .unwrap_or(false)
                || (self.is_viewing_cloud()
                    && self
                        .sync
                        .slot_dirty_hash
                        .get(slot_idx)
                        .copied()
                        .unwrap_or(false))
                || self
                    .library
                    .slot_files
                    .get(slot_idx)
                    .and_then(Option::as_ref)
                    .is_some_and(|p| self.library.io_coordinator.has_pending_write(p));
            if slot_dirty {
                return;
            }
            let current = &self.notebooks[slot_idx];
            if current.updated_at_ms > doc.updated_at_ms {
                return;
            }
            let cur_hash = canonical_document_hash(current);
            let new_hash = canonical_document_hash(&doc);
            if cur_hash == new_hash {
                return;
            }
            if doc.id.is_empty() {
                doc.id = current.id.clone();
            }
            let keep_page = current.current_page.min(doc.page_count().saturating_sub(1));
            doc.select_page(keep_page);
            let arc = Arc::new(doc);
            self.notebooks[slot_idx] = Arc::clone(&arc);
            if slot_idx == self.active_notebook {
                self.doc = arc;
                self.history.clear();
            }
            if self.is_viewing_cloud() {
                let nb_id = self.notebooks[slot_idx].id.clone();
                self.sync.manifest.mark_notebook_dirty(&nb_id, &new_hash);
                self.touch_cloud_dirty_clock_if_needed();
            }
            report.updated = report.updated.saturating_add(1);
            return;
        }

        if self.notebooks.len() >= MAX_NOTEBOOKS {
            return;
        }
        let mut used_ids: HashSet<String> = self
            .notebooks
            .iter()
            .map(|d| sanitize_notebook_id(&d.id))
            .filter(|id| !id.is_empty())
            .collect();
        let mut used_titles: HashSet<String> = self
            .notebooks
            .iter()
            .map(|d| d.title.to_ascii_lowercase())
            .collect();

        let clean_id = sanitize_notebook_id(&doc.id);
        let mut rewrote_id = false;
        if clean_id.is_empty() {
            doc.id = Uuid::new_v4().to_string();
            rewrote_id = true;
        } else if used_ids.contains(&clean_id) {
            let mut candidate = deterministic_duplicate_notebook_id(&clean_id, name);
            let mut salt = 1u32;
            while used_ids.contains(&candidate) {
                candidate =
                    deterministic_duplicate_notebook_id(&clean_id, &format!("{name}#{salt}"));
                salt = salt.saturating_add(1);
            }
            doc.id = candidate;
            doc.title = format_duplicate_copy_title(&doc.title, &mut used_titles);
            rewrote_id = true;
        } else {
            doc.id = clean_id;
        }
        used_ids.insert(doc.id.clone());
        doc.sync_active_to_pages();
        doc.load_active_from_pages();

        if rewrote_id && !self.is_local_storage_locked() {
            let _ = self.library.io_coordinator.write_document_to_repo_sync(
                repo,
                RepositoryArea::Root,
                name,
                &path,
                &doc,
            );
        }

        let arc = Arc::new(doc);
        let nb_id = arc.id.clone();
        self.notebooks.push(Arc::clone(&arc));
        let new_count = self.notebooks.len();
        self.library.push_slot(Some(path), false, new_count);
        if new_count == 1 {
            self.active_notebook = 0;
            self.doc = arc;
        }
        if self.sync.track_manifest {
            self.sync.manifest.mark_notebook_dirty(&nb_id, "");
            self.sync.manifest.bind_local_file(&nb_id, name);
            self.touch_cloud_dirty_clock_if_needed();
        }
        report.added = report.added.saturating_add(1);
    }

    fn record_rescan_corrupt(
        &mut self,
        path: &Path,
        is_newer_version: bool,
        was_corrupt: bool,
        report: &mut RescanReport,
    ) {
        if is_newer_version {
            push_bounded_file_name(
                &mut self.library.storage_status.newer_version_notebook_files,
                path,
            );
        } else {
            push_bounded_file_name(
                &mut self.library.storage_status.corrupt_notebook_files,
                path,
            );
        }
        if !was_corrupt {
            report.newly_corrupt = report.newly_corrupt.saturating_add(1);
        }
    }

    fn reconcile_rescan_prefs(
        &mut self,
        repo: &dyn LocalNotebookRepository,
        next_stamp: Option<FileDiskStamp>,
        report: &mut RescanReport,
    ) {
        self.library.known_prefs_stamp = next_stamp;
        if self.sync.prefs_dirty_pending
            || self.sync.manifest.prefs_dirty
            || self.library.storage_status.prefs_locked
        {
            return;
        }
        if let PrefsLoadOutcome::Loaded(cfg, stamp) =
            load_prefs_from_repo_checked(repo, !self.is_local_storage_locked())
        {
            self.library.known_prefs_stamp = stamp;
            if *cfg != self.prefs {
                self.prefs = *cfg;
                self.apply_pen_size_preferences();
                report.prefs_reloaded = true;
            }
        }
    }

    fn find_slot_by_filename(&self, name: &str) -> Option<usize> {
        self.library.slot_files.iter().position(|slot| {
            slot.as_deref()
                .and_then(|p| p.file_name().and_then(|n| n.to_str()))
                .is_some_and(|existing| existing.eq_ignore_ascii_case(name))
        })
    }
}

/// Writes a single notebook snapshot to `path` using atomic temp-file replacement.
pub fn write_document_snapshot(path: &Path, doc: &Document) -> Result<(), String> {
    write_document_file(path, doc)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use papercraft_doc::{NotebookCover, PenSettings, StrokeSample, UiTheme};
    use serde_json::json;

    struct TempDirGuard(PathBuf);

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn temp_lib_dir(name: &str) -> TempDirGuard {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!("papercraft_test_{name}_{nanos}"));
        let _ = fs::remove_dir_all(&dir);
        TempDirGuard(dir)
    }

    #[test]
    fn open_library_starts_clean_and_persists_edits_across_reopen() {
        let guard = temp_lib_dir("persist");
        let dir = guard.0.clone();

        {
            let mut session = Session::open_library(dir.clone());
            assert!(session.notebooks.is_empty());
            assert!(session.prefs.library_folders.is_empty());
            assert!(session.prefs.library_folder_colors.is_empty());
            assert!(session.prefs.library_tag_colors.is_empty());
            assert!(!session.has_dirty_notebooks());

            session
                .execute("notebook.create", &json!({ "title": "First Draft" }))
                .unwrap();
            session
                .execute("notebook.create", &json!({ "title": "Second Notes" }))
                .unwrap();
            assert_eq!(session.notebooks.len(), 2);

            // Select second notebook, rename it, draw a stroke, and create a new one.
            assert!(session.switch_notebook(1));
            session
                .execute(
                    "notebook.rename",
                    &json!({ "title": "Organic Chemistry", "cover": NotebookCover::SageGreen }),
                )
                .unwrap();
            session.commit_raw_stroke(
                PenSettings::fountain_pen(),
                vec![
                    StrokeSample::from_xy_pressure(30.0, 40.0, 0.5),
                    StrokeSample::from_xy_pressure(120.0, 80.0, 0.8),
                ],
            );
            assert!(session.has_dirty_notebooks());
            let saved = session.save_library().unwrap();
            assert_eq!(saved, 1);
            assert!(!session.has_dirty_notebooks());

            session
                .execute(
                    "notebook.create",
                    &json!({ "preset": "MidnightSlate", "title": "Night Calculus" }),
                )
                .unwrap();
            assert_eq!(session.notebooks.len(), 3);

            // Delete the first notebook and ensure deletion persists on disk too.
            session
                .execute("notebook.delete", &json!({ "index": 0 }))
                .unwrap();
            assert_eq!(session.notebooks.len(), 2);
        }

        // Reopen from the same directory: deleted book stays deleted, edits & created books survive.
        let reopened = Session::open_library(dir);
        assert_eq!(reopened.notebooks.len(), 2);
        let titles: Vec<&str> = reopened
            .notebooks
            .iter()
            .map(|d| d.title.as_str())
            .collect();
        assert!(!titles.contains(&"First Draft"));
        assert!(titles.contains(&"Organic Chemistry"));
        assert!(titles.contains(&"Night Calculus"));

        let chem = reopened
            .notebooks
            .iter()
            .find(|d| d.title == "Organic Chemistry")
            .unwrap();
        assert_eq!(chem.cover, NotebookCover::SageGreen);
        assert_eq!(chem.strokes.len(), 1);
    }

    #[test]
    fn custom_palettes_and_pen_presets_persist_across_reopen() {
        let guard = temp_lib_dir("studio_prefs");
        let dir = guard.0.clone();

        {
            let mut session = Session::open_library(dir.clone());
            session
                .execute(
                    "palette.savePreset",
                    &json!({
                        "name": "Studio Custom",
                        "copy_from_active": true,
                        "select": true,
                    }),
                )
                .unwrap();
            session
                .execute(
                    "palette.setColor",
                    &json!({ "target": "ink", "index": 0, "color_hex": "#AA22CC" }),
                )
                .unwrap();
            session
                .execute(
                    "palette.setColor",
                    &json!({ "target": "ink", "color_hex": "#128877", "apply_to_pen": false }),
                )
                .unwrap();
            session
                .execute(
                    "palette.setWildcard",
                    &json!({ "target": "ink", "color_hex": "#EE4499", "apply_to_pen": false }),
                )
                .unwrap();
            session
                .execute(
                    "palette.setWildcard",
                    &json!({ "target": "highlighter", "color_hex": "#55DD99", "apply_to_pen": false }),
                )
                .unwrap();

            let mut custom_pen = PenSettings::brush_pen();
            custom_pen.size = 15.5;
            custom_pen.opacity = 0.82;
            custom_pen.color = papercraft_color::Color::from_hex("#128877").unwrap();
            let saved = session
                .execute(
                    "preset.save",
                    &json!({
                        "name": "Studio Marker",
                        "description": "Soft translucent teal brush",
                        "settings": custom_pen,
                        "include_color": true,
                        "apply_now": true
                    }),
                )
                .unwrap();
            assert_eq!(saved["count"], 1);

            session
                .execute(
                    "theme.set",
                    &json!({ "theme": "Dark", "auto_contrast_with_theme": true, "ui_scale": 1.25 }),
                )
                .unwrap();
        }

        let mut reopened = Session::open_library(dir.clone());
        assert_eq!(reopened.prefs.theme, papercraft_doc::UiTheme::Dark);
        assert!(reopened.prefs.auto_contrast_with_theme);
        assert!((reopened.prefs.ui_scale - 1.25).abs() < 1e-6);
        assert_eq!(reopened.prefs.ink_palette[0].to_hex(), "#AA22CC");
        assert_eq!(
            reopened.prefs.ink_palette.last().unwrap().to_hex(),
            "#128877"
        );
        assert_eq!(reopened.prefs.wildcard_ink.to_hex(), "#EE4499");
        assert_eq!(reopened.prefs.wildcard_highlighter.to_hex(), "#55DD99");
        assert_eq!(reopened.prefs.custom_presets.len(), 1);
        assert_eq!(reopened.prefs.custom_presets[0].name, "Studio Marker");

        // Legacy studio_prefs.json without auto_contrast_with_theme, ui_scale, or wildcards defaults cleanly.
        let legacy: UserStudioConfig = serde_json::from_str(r#"{"theme":"Dark"}"#).unwrap();
        assert_eq!(legacy.theme, papercraft_doc::UiTheme::Dark);
        assert!(!legacy.auto_contrast_with_theme);
        assert!((legacy.ui_scale - 1.0).abs() < 1e-6);
        assert_eq!(
            legacy.wildcard_ink,
            UserStudioConfig::default_wildcard_ink()
        );
        assert_eq!(
            legacy.wildcard_highlighter,
            UserStudioConfig::default_wildcard_highlighter()
        );

        // Partial theme.set toggling auto_contrast_with_theme preserves theme and ui_scale.
        reopened
            .execute("theme.set", &json!({ "auto_contrast_with_theme": false }))
            .unwrap();
        assert_eq!(reopened.prefs.theme, papercraft_doc::UiTheme::Dark);
        assert!(!reopened.prefs.auto_contrast_with_theme);
        assert!((reopened.prefs.ui_scale - 1.25).abs() < 1e-6);

        // Partial theme.set updating ui_scale clamps cleanly and preserves theme.
        reopened
            .execute("theme.set", &json!({ "ui_scale": 10.0 }))
            .unwrap();
        assert_eq!(reopened.prefs.theme, papercraft_doc::UiTheme::Dark);
        assert!((reopened.prefs.ui_scale - UserStudioConfig::MAX_UI_SCALE).abs() < 1e-6);

        let id = reopened.prefs.custom_presets[0].id.clone();
        reopened
            .execute("preset.applyCustom", &json!({ "id": id }))
            .unwrap();
        assert!((reopened.pen(papercraft_doc::PenKind::BrushPen).size - 15.5).abs() < 1e-4);
        assert_eq!(
            reopened
                .pen(papercraft_doc::PenKind::BrushPen)
                .color
                .to_hex(),
            "#128877"
        );
    }

    #[test]
    fn toolbar_position_persists_across_reopen() {
        let guard = temp_lib_dir("toolbar_position");
        let dir = guard.0.clone();

        {
            let mut session = Session::open_library(dir.clone());
            session
                .execute("theme.set", &json!({ "theme": "Dark", "ui_scale": 1.25 }))
                .unwrap();
            for &pos in papercraft_doc::ToolbarPosition::ALL {
                let res = session
                    .execute("theme.set", &json!({ "toolbar_position": pos }))
                    .unwrap();
                assert_eq!(res["toolbar_position"], serde_json::to_value(pos).unwrap());
                assert_eq!(session.prefs.toolbar_position, pos);
                assert_eq!(session.prefs.theme, papercraft_doc::UiTheme::Dark);
                assert!((session.prefs.ui_scale - 1.25).abs() < 1e-6);
            }
        }

        let reopened = Session::open_library(dir);
        assert_eq!(
            reopened.prefs.toolbar_position,
            papercraft_doc::ToolbarPosition::Right
        );
        assert!(reopened.prefs.toolbar_position_customized);
        assert!(reopened.prefs.has_explicit_toolbar_position());
        assert_eq!(reopened.prefs.theme, papercraft_doc::UiTheme::Dark);
        assert!((reopened.prefs.ui_scale - 1.25).abs() < 1e-6);
    }

    #[test]
    fn dock_presets_pinned_persists_across_reopen() {
        let guard = temp_lib_dir("dock_presets_pinned");
        let dir = guard.0.clone();

        {
            let mut session = Session::open_library(dir.clone());
            assert!(!session.prefs.dock_presets_pinned);
            let res = session
                .execute("theme.set", &json!({ "dock_presets_pinned": true }))
                .unwrap();
            assert_eq!(res["dock_presets_pinned"], true);
            assert!(session.prefs.dock_presets_pinned);
        }

        let mut reopened = Session::open_library(dir);
        assert!(reopened.prefs.dock_presets_pinned);
        let res = reopened
            .execute("theme.set", &json!({ "dock_presets_pinned": false }))
            .unwrap();
        assert_eq!(res["dock_presets_pinned"], false);
        assert!(!reopened.prefs.dock_presets_pinned);
    }

    #[test]
    fn toolbar_auto_hide_persists_across_reopen() {
        let guard = temp_lib_dir("toolbar_auto_hide");
        let dir = guard.0.clone();

        {
            let mut session = Session::open_library(dir.clone());
            assert!(!session.prefs.toolbar_auto_hide);
            let res = session
                .execute("theme.set", &json!({ "toolbar_auto_hide": true }))
                .unwrap();
            assert_eq!(res["toolbar_auto_hide"], true);
            assert!(session.prefs.toolbar_auto_hide);
        }

        let mut reopened = Session::open_library(dir);
        assert!(reopened.prefs.toolbar_auto_hide);
        let res = reopened
            .execute("theme.set", &json!({ "toolbar_auto_hide": false }))
            .unwrap();
        assert_eq!(res["toolbar_auto_hide"], false);
        assert!(!reopened.prefs.toolbar_auto_hide);
    }

    #[test]
    fn show_sticker_names_persists_across_reopen() {
        let guard = temp_lib_dir("show_sticker_names");
        let dir = guard.0.clone();

        {
            let mut session = Session::open_library(dir.clone());
            assert!(session.prefs.show_sticker_names);
            let res = session
                .execute("element.setViewPrefs", &json!({ "show_names": false }))
                .unwrap();
            assert_eq!(res["show_names"], false);
            assert!(!session.prefs.show_sticker_names);
        }

        let mut reopened = Session::open_library(dir.clone());
        assert!(!reopened.prefs.show_sticker_names);
        let res = reopened
            .execute("element.setViewPrefs", &json!({ "show_names": true }))
            .unwrap();
        assert_eq!(res["show_names"], true);
        assert!(reopened.prefs.show_sticker_names);

        let reopened_again = Session::open_library(dir);
        assert!(reopened_again.prefs.show_sticker_names);
    }

    #[test]
    fn toolbar_position_transient_default_does_not_mark_customized_while_explicit_top_does() {
        let guard = temp_lib_dir("toolbar_position_customized");
        let dir = guard.0.clone();

        {
            let mut session = Session::open_library(dir.clone());
            assert_eq!(
                session.prefs.toolbar_position,
                papercraft_doc::ToolbarPosition::Top
            );
            assert!(!session.prefs.toolbar_position_customized);
            assert!(!session.prefs.has_explicit_toolbar_position());

            let res = session
                .execute(
                    "theme.set",
                    &json!({
                        "toolbar_position": "Left",
                        "mark_toolbar_position_customized": false,
                        "persist": false
                    }),
                )
                .unwrap();
            assert_eq!(res["toolbar_position"], "Left");
            assert_eq!(res["toolbar_position_customized"], false);
            assert_eq!(
                session.prefs.toolbar_position,
                papercraft_doc::ToolbarPosition::Left
            );
            assert!(!session.prefs.toolbar_position_customized);
        }

        // Unpersisted transient default did not overwrite disk; explicit Top persists & marks customized.
        {
            let mut reopened = Session::open_library(dir.clone());
            assert_eq!(
                reopened.prefs.toolbar_position,
                papercraft_doc::ToolbarPosition::Top
            );
            assert!(!reopened.prefs.toolbar_position_customized);

            let res = reopened
                .execute("theme.set", &json!({ "toolbar_position": "Top" }))
                .unwrap();
            assert_eq!(res["toolbar_position"], "Top");
            assert_eq!(res["toolbar_position_customized"], true);
            assert!(reopened.prefs.has_explicit_toolbar_position());
        }

        let reopened_explicit = Session::open_library(dir);
        assert_eq!(
            reopened_explicit.prefs.toolbar_position,
            papercraft_doc::ToolbarPosition::Top
        );
        assert!(reopened_explicit.prefs.toolbar_position_customized);
        assert!(reopened_explicit.prefs.has_explicit_toolbar_position());
    }

    fn assert_infinite_theme_custom_colors_and_reset(dir: std::path::PathBuf) {
        let mut reopened = Session::open_library(dir.clone());
        reopened
            .execute(
                "theme.set",
                &json!({
                    "infinite_color_hex": "#E11D48",
                    "infinite_tint_intensity": 64.0,
                    "infinite_auto_contrast": false,
                    "infinite_icon_color_hex": "#FACC15",
                    "infinite_button_color_hex": "#CD0909",
                    "infinite_canvas_color_hex": "#14221C"
                }),
            )
            .unwrap();
        assert_eq!(
            reopened
                .prefs
                .infinite_theme
                .custom_color
                .map(papercraft_color::Color::to_hex),
            Some("#E11D48".to_string())
        );
        assert!((reopened.prefs.infinite_theme.tint_intensity - 64.0).abs() < 1e-6);
        assert!(!reopened.prefs.infinite_theme.auto_contrast);
        assert_eq!(
            reopened
                .prefs
                .infinite_theme
                .icon_color
                .map(papercraft_color::Color::to_hex),
            Some("#FACC15".to_string())
        );
        assert_eq!(
            reopened
                .prefs
                .infinite_theme
                .button_color
                .map(papercraft_color::Color::to_hex),
            Some("#CD0909".to_string())
        );
        assert_eq!(
            reopened
                .prefs
                .infinite_theme
                .canvas_color
                .map(papercraft_color::Color::to_hex),
            Some("#14221C".to_string())
        );

        let mut reopened = Session::open_library(dir);
        assert!(!reopened.prefs.infinite_theme.auto_contrast);
        assert_eq!(
            reopened
                .prefs
                .infinite_theme
                .icon_color
                .map(papercraft_color::Color::to_hex),
            Some("#FACC15".to_string())
        );
        assert_eq!(
            reopened
                .prefs
                .infinite_theme
                .button_color
                .map(papercraft_color::Color::to_hex),
            Some("#CD0909".to_string())
        );
        assert_eq!(
            reopened
                .prefs
                .infinite_theme
                .canvas_color
                .map(papercraft_color::Color::to_hex),
            Some("#14221C".to_string())
        );
        reopened
            .execute("theme.set", &json!({ "clear_infinite_icon_color": true }))
            .unwrap();
        assert!(reopened.prefs.infinite_theme.icon_color.is_none());
        assert!(!reopened.prefs.infinite_theme.auto_contrast);
        assert_eq!(
            reopened
                .prefs
                .infinite_theme
                .button_color
                .map(papercraft_color::Color::to_hex),
            Some("#CD0909".to_string())
        );
        reopened
            .execute("theme.set", &json!({ "clear_infinite_button_color": true }))
            .unwrap();
        assert!(reopened.prefs.infinite_theme.button_color.is_none());
        assert_eq!(
            reopened
                .prefs
                .infinite_theme
                .canvas_color
                .map(papercraft_color::Color::to_hex),
            Some("#14221C".to_string())
        );

        assert_infinite_bg_canvas_and_reset(&mut reopened);
    }

    fn assert_infinite_bg_canvas_and_reset(reopened: &mut Session) {
        reopened
            .execute("theme.set", &json!({ "clear_infinite_canvas_color": true }))
            .unwrap();
        assert!(reopened.prefs.infinite_theme.canvas_color.is_none());

        reopened
            .execute(
                "theme.set",
                &json!({ "infinite_toolbar_color_hex": "#1E3A8A" }),
            )
            .unwrap();
        assert_eq!(
            reopened
                .prefs
                .infinite_theme
                .toolbar_color
                .map(papercraft_color::Color::to_hex),
            Some("#1E3A8A".to_string())
        );

        reopened
            .execute(
                "theme.set",
                &json!({ "clear_infinite_toolbar_color": true }),
            )
            .unwrap();
        assert!(reopened.prefs.infinite_theme.toolbar_color.is_none());

        reopened
            .execute(
                "theme.set",
                &json!({ "infinite_toolbar_color_hex": "#2563EB" }),
            )
            .unwrap();

        reopened
            .execute(
                "theme.set",
                &json!({ "infinite_background_color_hex": "#FCE7F3" }),
            )
            .unwrap();
        assert_eq!(
            reopened
                .prefs
                .infinite_theme
                .background_color
                .map(papercraft_color::Color::to_hex),
            Some("#FCE7F3".to_string())
        );

        reopened
            .execute(
                "theme.set",
                &json!({ "infinite_canvas_color_hex": "#1E293B" }),
            )
            .unwrap();
        assert!(reopened.prefs.infinite_theme.canvas_color.is_some());

        reopened
            .execute("theme.set", &json!({ "reset_infinite": true }))
            .unwrap();
        assert!(reopened.prefs.infinite_theme.enabled);
        assert!(reopened.prefs.infinite_theme.custom_color.is_none());
        assert!((reopened.prefs.infinite_theme.tint_intensity - 100.0).abs() < 1e-6);
        assert!(reopened.prefs.infinite_theme.auto_contrast);
        assert!(reopened.prefs.infinite_theme.toolbar_color.is_none());
        assert!(reopened.prefs.infinite_theme.background_color.is_none());
        assert!(reopened.prefs.infinite_theme.icon_color.is_none());
        assert!(reopened.prefs.infinite_theme.button_color.is_none());
        assert!(reopened.prefs.infinite_theme.canvas_color.is_none());
    }

    #[test]
    fn infinite_theme_persists_clamps_and_skips_disk_during_live_preview() {
        let guard = temp_lib_dir("infinite_theme");
        let dir = guard.0.clone();

        {
            let mut session = Session::open_library(dir.clone());
            session
                .execute(
                    "theme.set",
                    &json!({
                        "infinite_enabled": true,
                        "infinite_hue": 215.0,
                        "infinite_saturation": 165.0
                    }),
                )
                .unwrap();
            assert!(session.prefs.infinite_theme.enabled);
            assert!((session.prefs.infinite_theme.hue_degrees - 215.0).abs() < 1e-6);
            assert!((session.prefs.infinite_theme.saturation_percent - 165.0).abs() < 1e-6);

            // Live preview (persist: false) mutates active session without overwriting saved disk prefs.
            session
                .execute(
                    "theme.set",
                    &json!({
                        "infinite_hue": 500.0,
                        "infinite_saturation": -10.0,
                        "persist": false
                    }),
                )
                .unwrap();
            assert!((session.prefs.infinite_theme.hue_degrees - 360.0).abs() < 1e-6);
            assert!((session.prefs.infinite_theme.saturation_percent - 0.0).abs() < 1e-6);
        }

        let mut reopened = Session::open_library(dir.clone());
        assert!(reopened.prefs.infinite_theme.enabled);
        assert!((reopened.prefs.infinite_theme.hue_degrees - 215.0).abs() < 1e-6);
        assert!((reopened.prefs.infinite_theme.saturation_percent - 165.0).abs() < 1e-6);
        assert!(
            reopened
                .execute("theme.set", &json!({ "infinite_hue": f64::NAN }))
                .is_err()
        );
        assert!(
            reopened
                .execute("theme.set", &json!({ "infinite_color_hex": "not-a-hex" }))
                .is_err()
        );
        assert!(
            reopened
                .execute(
                    "theme.set",
                    &json!({ "infinite_toolbar_color_hex": "bad-hex" })
                )
                .is_err()
        );
        assert!(
            reopened
                .execute(
                    "theme.set",
                    &json!({ "infinite_background_color_hex": "bad-hex" })
                )
                .is_err()
        );
        assert!(
            reopened
                .execute(
                    "theme.set",
                    &json!({ "infinite_icon_color_hex": "bad-hex" })
                )
                .is_err()
        );
        assert!(
            reopened
                .execute(
                    "theme.set",
                    &json!({ "infinite_button_color_hex": "bad-hex" })
                )
                .is_err()
        );
        assert!(
            reopened
                .execute(
                    "theme.set",
                    &json!({ "infinite_canvas_color_hex": "bad-hex" })
                )
                .is_err()
        );

        assert_infinite_theme_custom_colors_and_reset(dir);
    }

    fn create_and_verify_preset_a(session: &mut Session) -> String {
        let before_doc_ts = session.doc.updated_at_ms;
        let res_a = session
            .execute(
                "theme.saveInfinitePreset",
                &json!({
                    "name": "  Ocean Dusk  ",
                    "base_theme": "Light",
                    "color_hex": "#2563EB",
                    "tint_intensity": 80.0,
                    "auto_contrast": false,
                    "toolbar_color_hex": "#1E3A8A",
                    "background_color_hex": "#FAF5EC",
                    "icon_color_hex": "#FFFFFF",
                    "button_color_hex": "#CD0909",
                    "canvas_color_hex": "#1E293B"
                }),
            )
            .unwrap();
        let id_a = res_a["preset"]["id"].as_str().unwrap().to_string();
        assert_eq!(res_a["preset"]["name"], "Ocean Dusk");
        assert_eq!(session.prefs.theme, UiTheme::Light);
        assert!(session.prefs.infinite_theme.enabled);
        assert_eq!(
            session
                .prefs
                .infinite_theme
                .custom_color
                .map(papercraft_color::Color::to_hex),
            Some("#2563EB".to_string())
        );
        assert!((session.prefs.infinite_theme.tint_intensity - 80.0).abs() < 0.5);
        assert!(!session.prefs.infinite_theme.auto_contrast);
        assert_eq!(
            session
                .prefs
                .infinite_theme
                .toolbar_color
                .map(papercraft_color::Color::to_hex),
            Some("#1E3A8A".to_string())
        );
        assert_eq!(
            session
                .prefs
                .infinite_theme
                .background_color
                .map(papercraft_color::Color::to_hex),
            Some("#FAF5EC".to_string())
        );
        assert_eq!(
            session
                .prefs
                .infinite_theme
                .icon_color
                .map(papercraft_color::Color::to_hex),
            Some("#FFFFFF".to_string())
        );
        assert_eq!(
            session
                .prefs
                .infinite_theme
                .button_color
                .map(papercraft_color::Color::to_hex),
            Some("#CD0909".to_string())
        );
        assert_eq!(
            session
                .prefs
                .infinite_theme
                .canvas_color
                .map(papercraft_color::Color::to_hex),
            Some("#1E293B".to_string())
        );
        assert_eq!(session.doc.updated_at_ms, before_doc_ts);
        id_a
    }

    fn create_and_edit_preset_b_and_reapply_a(session: &mut Session, id_a: &str) -> String {
        // Blank name falls back cleanly and apply:false preserves active theme/custom_color.
        let res_b = session
            .execute(
                "theme.saveInfinitePreset",
                &json!({
                    "name": "   ",
                    "base_theme": "Dark",
                    "color_hex": "#16A34A",
                    "tint_intensity": 65.0,
                    "auto_contrast": true,
                    "clear_toolbar_color": true,
                    "clear_background_color": true,
                    "clear_icon_color": true,
                    "clear_button_color": true,
                    "clear_canvas_color": true,
                    "apply": false
                }),
            )
            .unwrap();
        let id_b = res_b["preset"]["id"].as_str().unwrap().to_string();
        assert_eq!(res_b["preset"]["name"], "Color 2");
        assert_eq!(session.prefs.theme, UiTheme::Light);
        assert_eq!(
            session
                .prefs
                .infinite_theme
                .custom_color
                .map(papercraft_color::Color::to_hex),
            Some("#2563EB".to_string())
        );

        // Edit existing preset in place.
        let updated = session
            .execute(
                "theme.saveInfinitePreset",
                &json!({
                    "id": id_b,
                    "name": "Forest Mint",
                    "color_hex": "#059669"
                }),
            )
            .unwrap();
        assert_eq!(updated["preset"]["name"], "Forest Mint");
        assert_eq!(session.prefs.theme, UiTheme::Dark);
        assert_eq!(
            session
                .prefs
                .infinite_theme
                .custom_color
                .map(papercraft_color::Color::to_hex),
            Some("#059669".to_string())
        );
        assert!((session.prefs.infinite_theme.tint_intensity - 65.0).abs() < 0.5);
        assert!(session.prefs.infinite_theme.auto_contrast);
        assert!(session.prefs.infinite_theme.toolbar_color.is_none());
        assert!(session.prefs.infinite_theme.background_color.is_none());
        assert!(session.prefs.infinite_theme.icon_color.is_none());
        assert!(session.prefs.infinite_theme.button_color.is_none());
        assert!(session.prefs.infinite_theme.canvas_color.is_none());

        // Switching back to preset A via theme.applyInfinitePreset restores every field atomically.
        session
            .execute("theme.applyInfinitePreset", &json!({ "id": id_a }))
            .unwrap();
        assert_eq!(session.prefs.theme, UiTheme::Light);
        assert_eq!(
            session
                .prefs
                .infinite_theme
                .custom_color
                .map(papercraft_color::Color::to_hex),
            Some("#2563EB".to_string())
        );
        assert!((session.prefs.infinite_theme.tint_intensity - 80.0).abs() < 0.5);
        assert!(!session.prefs.infinite_theme.auto_contrast);
        assert_eq!(
            session
                .prefs
                .infinite_theme
                .toolbar_color
                .map(papercraft_color::Color::to_hex),
            Some("#1E3A8A".to_string())
        );
        assert_eq!(
            session
                .prefs
                .infinite_theme
                .background_color
                .map(papercraft_color::Color::to_hex),
            Some("#FAF5EC".to_string())
        );
        assert_eq!(
            session
                .prefs
                .infinite_theme
                .icon_color
                .map(papercraft_color::Color::to_hex),
            Some("#FFFFFF".to_string())
        );
        assert_eq!(
            session
                .prefs
                .infinite_theme
                .button_color
                .map(papercraft_color::Color::to_hex),
            Some("#CD0909".to_string())
        );
        assert_eq!(
            session
                .prefs
                .infinite_theme
                .canvas_color
                .map(papercraft_color::Color::to_hex),
            Some("#1E293B".to_string())
        );
        id_b
    }

    fn assert_infinite_preset_validation_errors(session: &mut Session) {
        assert!(
            session
                .execute("theme.saveInfinitePreset", &json!({ "name": "No Color" }))
                .is_err()
        );
        assert!(
            session
                .execute(
                    "theme.saveInfinitePreset",
                    &json!({ "color_hex": "bad-hex" })
                )
                .is_err()
        );
        assert!(
            session
                .execute(
                    "theme.saveInfinitePreset",
                    &json!({ "color_hex": "#2563EB", "toolbar_color_hex": "bad-hex" })
                )
                .is_err()
        );
        assert!(
            session
                .execute(
                    "theme.saveInfinitePreset",
                    &json!({ "color_hex": "#2563EB", "background_color_hex": "bad-hex" })
                )
                .is_err()
        );
        assert!(
            session
                .execute(
                    "theme.saveInfinitePreset",
                    &json!({ "color_hex": "#2563EB", "button_color_hex": "bad-hex" })
                )
                .is_err()
        );
        assert!(
            session
                .execute(
                    "theme.saveInfinitePreset",
                    &json!({ "color_hex": "#2563EB", "canvas_color_hex": "bad-hex" })
                )
                .is_err()
        );
        assert!(
            session
                .execute("theme.applyInfinitePreset", &json!({ "id": "missing" }))
                .is_err()
        );
        assert!(
            session
                .execute("theme.deleteInfinitePreset", &json!({ "id": "missing" }))
                .is_err()
        );
    }

    fn assert_infinite_presets_reopen_delete_and_limit(
        dir: std::path::PathBuf,
        preset_a_id: &str,
        preset_b_id: &str,
    ) {
        let mut reopened = Session::open_library(dir.clone());
        assert_eq!(reopened.prefs.infinite_theme_presets.len(), 2);
        assert_eq!(reopened.prefs.infinite_theme_presets[0].id, preset_a_id);
        assert_eq!(reopened.prefs.infinite_theme_presets[0].name, "Ocean Dusk");
        assert_eq!(
            reopened.prefs.infinite_theme_presets[0].base_theme,
            UiTheme::Light
        );
        assert_eq!(
            reopened.prefs.infinite_theme_presets[0]
                .icon_color
                .map(papercraft_color::Color::to_hex),
            Some("#FFFFFF".to_string())
        );
        assert_eq!(
            reopened.prefs.infinite_theme_presets[0]
                .canvas_color
                .map(papercraft_color::Color::to_hex),
            Some("#1E293B".to_string())
        );
        assert_eq!(reopened.prefs.infinite_theme_presets[1].id, preset_b_id);
        assert_eq!(reopened.prefs.infinite_theme_presets[1].name, "Forest Mint");
        assert_eq!(
            reopened.prefs.infinite_theme_presets[1].base_theme,
            UiTheme::Dark
        );
        assert!(
            reopened.prefs.infinite_theme_presets[1]
                .canvas_color
                .is_none()
        );

        reopened
            .execute("theme.deleteInfinitePreset", &json!({ "id": preset_a_id }))
            .unwrap();
        assert_eq!(reopened.prefs.infinite_theme_presets.len(), 1);
        assert_eq!(reopened.prefs.infinite_theme_presets[0].id, preset_b_id);

        // Enforce MAX_INFINITE_THEME_PRESETS limit.
        for i in 1..papercraft_doc::MAX_INFINITE_THEME_PRESETS {
            reopened
                .execute(
                    "theme.saveInfinitePreset",
                    &json!({
                        "name": format!("Preset {i}"),
                        "color_hex": "#334455",
                        "apply": false
                    }),
                )
                .unwrap();
        }
        assert!(
            reopened
                .execute(
                    "theme.saveInfinitePreset",
                    &json!({
                        "name": "Overflow",
                        "color_hex": "#112233",
                        "apply": false
                    }),
                )
                .is_err()
        );

        let after_delete = Session::open_library(dir);
        assert_eq!(
            after_delete.prefs.infinite_theme_presets.len(),
            papercraft_doc::MAX_INFINITE_THEME_PRESETS
        );
    }

    #[test]
    fn infinite_theme_presets_save_update_delete_and_persist() {
        let guard = temp_lib_dir("infinite_theme_presets");
        let dir = guard.0.clone();

        let (preset_a_id, preset_b_id) = {
            let mut session = Session::open_library(dir.clone());
            assert!(session.prefs.infinite_theme_presets.is_empty());

            // Fixed Starter Presets can be applied, but never modified or deleted.
            session
                .execute(
                    "theme.applyInfinitePreset",
                    &json!({ "id": papercraft_doc::BUILTIN_INFINITE_LIGHT_PINK_ID }),
                )
                .unwrap();
            assert_eq!(session.prefs.theme, UiTheme::Light);
            assert!(session.prefs.infinite_theme.enabled);
            assert_eq!(
                session
                    .prefs
                    .infinite_theme
                    .icon_color
                    .map(papercraft_color::Color::to_hex),
                Some("#CD0909".to_string())
            );
            assert_eq!(
                session
                    .prefs
                    .infinite_theme
                    .canvas_color
                    .map(papercraft_color::Color::to_hex),
                Some("#CD0909".to_string())
            );
            for starter in papercraft_doc::starter_infinite_theme_presets() {
                assert!(
                    session
                        .execute("theme.deleteInfinitePreset", &json!({ "id": starter.id }))
                        .is_err()
                );
                assert!(
                    session
                        .execute(
                            "theme.saveInfinitePreset",
                            &json!({ "id": starter.id, "name": "Hacked", "color_hex": "#112233" })
                        )
                        .is_err()
                );
            }
            assert!(session.prefs.infinite_theme_presets.is_empty());

            let id_a = create_and_verify_preset_a(&mut session);
            let id_b = create_and_edit_preset_b_and_reapply_a(&mut session, &id_a);
            assert_infinite_preset_validation_errors(&mut session);
            (id_a, id_b)
        };

        assert_infinite_presets_reopen_delete_and_limit(dir, &preset_a_id, &preset_b_id);
    }

    #[test]
    fn legacy_starter_infinite_presets_migrate_on_library_reopen_without_resurrecting() {
        let guard = temp_lib_dir("legacy_starter_preset_migration");
        let dir = guard.0.clone();
        std::fs::create_dir_all(&dir).unwrap();
        let legacy_prefs = serde_json::json!({
            "theme": "Dark",
            "infinite_theme": {
                "enabled": true,
                "custom_color": papercraft_color::Color::from_rgba8(0x05, 0x96, 0x69, 0xFF),
                "tint_intensity": 60.0,
                "auto_contrast": true,
                "icon_color": papercraft_color::Color::from_rgba8(0xD1, 0xFA, 0xE5, 0xFF)
            },
            "infinite_theme_presets": [
                {
                    "id": "starter_ocean_dusk",
                    "name": "Ocean Dusk",
                    "base_theme": "Dark",
                    "color": papercraft_color::Color::from_rgba8(0x24, 0x5F, 0x7C, 0xFF),
                    "tint_intensity": 55.0
                },
                {
                    "id": "starter_rose_paper",
                    "name": "Rose Paper",
                    "base_theme": "Light",
                    "color": papercraft_color::Color::from_rgba8(0xE1, 0x1D, 0x48, 0xFF),
                    "tint_intensity": 35.0
                },
                {
                    "id": "starter_forest_study",
                    "name": "Forest Study",
                    "base_theme": "Dark",
                    "color": papercraft_color::Color::from_rgba8(0x05, 0x96, 0x69, 0xFF),
                    "tint_intensity": 60.0
                },
                {
                    "id": "starter_midnight_violet",
                    "name": "Midnight Violet",
                    "base_theme": "Dark",
                    "color": papercraft_color::Color::from_rgba8(0x7C, 0x3A, 0xED, 0xFF),
                    "tint_intensity": 75.0
                },
                {
                    "id": "user_custom_1",
                    "name": "Keep Custom",
                    "base_theme": "Light",
                    "color": papercraft_color::Color::from_rgba8(0x0E, 0xA5, 0xE9, 0xFF),
                    "tint_intensity": 50.0
                }
            ]
        });
        std::fs::write(
            dir.join(STUDIO_PREFS_FILE),
            serde_json::to_string_pretty(&legacy_prefs).unwrap(),
        )
        .unwrap();

        let migrated = Session::open_library(dir.clone());
        let names: Vec<&str> = migrated
            .prefs
            .infinite_theme_presets
            .iter()
            .map(|p| p.name.as_str())
            .collect();
        assert_eq!(names, vec!["Keep Custom"]);
        assert_eq!(
            migrated.prefs.infinite_starter_presets_rev,
            papercraft_doc::INFINITE_PRESETS_MIGRATION_REV
        );

        let reopened = Session::open_library(dir);
        assert_eq!(reopened.prefs.infinite_theme_presets.len(), 1);
        assert_eq!(reopened.prefs.infinite_theme_presets[0].name, "Keep Custom");
    }

    #[test]
    fn palette_presets_lifecycle_protection_and_persistence() {
        let guard = temp_lib_dir("palette_presets");
        let dir = guard.0.clone();

        let created_id = {
            let mut session = Session::open_library(dir.clone());
            assert_eq!(session.prefs.palette_presets.len(), 3);
            assert_eq!(
                session.prefs.active_palette_id,
                papercraft_doc::BUILTIN_PALETTE_CLASSIC_ID
            );

            // Built-in defaults are strictly read-only: cannot be deleted, renamed, or mutated.
            assert!(
                session
                    .execute(
                        "palette.deletePreset",
                        &json!({ "id": papercraft_doc::BUILTIN_PALETTE_PASTEL_ID }),
                    )
                    .is_err()
            );
            assert!(
                session
                    .execute(
                        "palette.savePreset",
                        &json!({
                            "id": papercraft_doc::BUILTIN_PALETTE_EARTH_ID,
                            "name": "Hijacked Name",
                        }),
                    )
                    .is_err()
            );
            assert!(
                session
                    .execute(
                        "palette.savePreset",
                        &json!({
                            "id": papercraft_doc::BUILTIN_PALETTE_CLASSIC_ID,
                            "name": "Classic",
                            "ink_colors": [papercraft_color::Color::BLACK],
                        }),
                    )
                    .is_err()
            );
            assert!(
                session
                    .execute(
                        "palette.setColor",
                        &json!({
                            "preset_id": papercraft_doc::BUILTIN_PALETTE_CLASSIC_ID,
                            "target": "ink",
                            "index": 0,
                            "color_hex": "#FF0000",
                        }),
                    )
                    .is_err()
            );
            assert!(
                session
                    .execute(
                        "palette.removeColor",
                        &json!({
                            "preset_id": papercraft_doc::BUILTIN_PALETTE_CLASSIC_ID,
                            "target": "ink",
                            "index": 0,
                        }),
                    )
                    .is_err()
            );

            // Duplicating an inactive built-in preset by ID copies its factory swatches.
            let dup = session
                .execute(
                    "palette.savePreset",
                    &json!({
                        "name": "Earth Copy",
                        "copy_from_id": papercraft_doc::BUILTIN_PALETTE_EARTH_ID,
                        "select": false,
                    }),
                )
                .unwrap();
            let dup_id = dup["id"].as_str().unwrap().to_string();
            let dup_pal = session.prefs.palette_by_id(&dup_id).unwrap();
            assert!(!dup_pal.built_in);
            assert_eq!(
                dup_pal.ink_colors,
                papercraft_doc::ColorPalettePreset::builtin_earth().ink_colors
            );
            session
                .execute("palette.deletePreset", &json!({ "id": dup_id }))
                .unwrap();

            // Switch to Pastel built-in preset and verify quick swatches update immediately.
            session
                .execute(
                    "palette.selectPreset",
                    &json!({ "id": papercraft_doc::BUILTIN_PALETTE_PASTEL_ID }),
                )
                .unwrap();
            assert_eq!(
                session.prefs.ink_palette[0],
                papercraft_color::PASTEL_INK_PALETTE[0].color
            );

            // Create a new user palette preset, add/edit a swatch, and rename it.
            let res = session
                .execute(
                    "palette.savePreset",
                    &json!({
                        "name": "Study Group",
                        "seed_color_hex": "#2255AA",
                    }),
                )
                .unwrap();
            let id = res["id"].as_str().unwrap().to_string();
            assert_eq!(session.prefs.palette_presets.len(), 4);
            assert_eq!(session.prefs.ink_palette.len(), 1);
            assert_eq!(session.prefs.ink_palette[0].to_hex(), "#2255AA");

            session
                .execute(
                    "palette.setColor",
                    &json!({ "target": "ink", "color_hex": "#44AA66", "apply_to_pen": false }),
                )
                .unwrap();
            session
                .execute(
                    "palette.savePreset",
                    &json!({ "id": id, "name": "Biology Lab" }),
                )
                .unwrap();
            id
        };

        let mut reopened = Session::open_library(dir);
        assert_eq!(reopened.prefs.palette_presets.len(), 4);
        assert_eq!(reopened.prefs.active_palette_id, created_id);
        let active = reopened.prefs.active_palette().unwrap();
        assert_eq!(active.name, "Biology Lab");
        assert!(!active.built_in);
        assert_eq!(reopened.prefs.ink_palette.len(), 2);

        // Deleting custom preset switches cleanly back without losing the 3 built-ins.
        reopened
            .execute("palette.deletePreset", &json!({ "id": created_id }))
            .unwrap();
        assert_eq!(reopened.prefs.palette_presets.len(), 3);
        assert!(reopened.prefs.palette_presets.iter().all(|p| p.built_in));
    }

    #[test]
    fn dirty_snapshots_and_matching_error_rollback_work_cleanly() {
        let dir = temp_lib_dir("dirty_snapshots");
        let mut session = Session::open_library(dir.0.clone());
        session
            .execute("notebook.create", &json!({ "title": "Scratch" }))
            .unwrap();
        session.save_library().unwrap();
        assert!(session.take_dirty_notebook_snapshots().unwrap().is_empty());

        session
            .execute("page.setTemplate", &json!({ "template": "Dotted" }))
            .unwrap();

        let snaps = session.take_dirty_notebook_snapshots().unwrap();
        assert_eq!(snaps.len(), 1);
        let slot_idx = snaps[0].slot_idx;
        let path = snaps[0].path.clone();
        let doc = snaps[0].doc.clone();
        assert_eq!(doc.paper_template, papercraft_doc::PaperTemplate::Dotted);
        assert!(session.take_dirty_notebook_snapshots().unwrap().is_empty());

        write_document_snapshot(&path, &doc).unwrap();

        session.mark_slot_dirty_if_matching(slot_idx, Path::new("wrong-slot-path.pcraft"));
        assert!(session.take_dirty_notebook_snapshots().unwrap().is_empty());

        session.mark_slot_dirty_if_matching(slot_idx, &path);
        assert_eq!(session.take_dirty_notebook_snapshots().unwrap().len(), 1);

        let reopened = Session::open_library(dir.0.clone());
        assert_eq!(
            reopened.doc.paper_template,
            papercraft_doc::PaperTemplate::Dotted
        );
    }

    #[test]
    fn mark_slot_dirty_if_matching_recovers_after_earlier_slot_deletion() {
        let dir = temp_lib_dir("mark_slot_dirty_shifted");
        let mut session = Session::open_library(dir.0.clone());
        session
            .execute("notebook.create", &json!({ "title": "First" }))
            .unwrap();
        session
            .execute("notebook.create", &json!({ "title": "Second" }))
            .unwrap();
        assert_eq!(session.notebooks.len(), 2);
        session.save_library().unwrap();
        session
            .execute("notebook.select", &json!({ "index": 1 }))
            .unwrap();
        session
            .execute("page.setTemplate", &json!({ "template": "Grid" }))
            .unwrap();
        let shifted_snaps = session.take_dirty_notebook_snapshots().unwrap();
        assert_eq!(shifted_snaps.len(), 1);
        let orig_idx = shifted_snaps[0].slot_idx;
        let orig_path = shifted_snaps[0].path.clone();
        assert_eq!(orig_idx, 1);

        // Deleting slot 0 shifts slot 1 down to index 0 while the async save is in flight.
        session
            .execute("notebook.delete", &json!({ "index": 0 }))
            .unwrap();
        assert_eq!(session.notebooks.len(), 1);
        session.mark_slot_dirty_if_matching(orig_idx, &orig_path);
        let recovered = session.take_dirty_notebook_snapshots().unwrap();
        assert_eq!(recovered.len(), 1);
        assert_eq!(recovered[0].slot_idx, 0);
        assert_eq!(recovered[0].path, orig_path);
    }

    #[test]
    fn trash_cannot_be_deleted_manually_and_expires_automatically() {
        let dir = temp_lib_dir("trash_auto_expire");
        let mut session = Session::open_library(dir.0.clone());
        session
            .execute("notebook.create", &json!({ "title": "Disposable Notes" }))
            .unwrap();

        session
            .execute("notebook.delete", &json!({ "index": 0 }))
            .unwrap();
        assert_eq!(session.trashed_notebooks.len(), 1);

        // Manual deletion from Trash is disabled.
        assert!(
            session
                .execute("notebook.trash.delete", &json!({ "index": 0 }))
                .is_err()
        );
        assert_eq!(session.trashed_notebooks.len(), 1);

        // Non-expired items remain after cleanup and can be restored.
        let kept = session
            .execute("notebook.trash.cleanupExpired", &serde_json::Value::Null)
            .unwrap();
        assert_eq!(kept["removed"], 0);
        assert_eq!(kept["trashCount"], 1);

        // Expired items are removed automatically by the system cleanup.
        session.trashed_notebooks[0].deleted_at_ms =
            unix_now_ms().saturating_sub(TRASH_RETENTION_MS + 1_000);
        let expired = session
            .execute("notebook.trash.cleanupExpired", &serde_json::Value::Null)
            .unwrap();
        assert_eq!(expired["removed"], 1);
        assert_eq!(expired["trashCount"], 0);
        assert!(session.trashed_notebooks.is_empty());
    }

    #[test]
    fn notebook_create_and_rename_persist_custom_cover_color() {
        let dir = temp_lib_dir("custom_cover");
        {
            let mut session = Session::open_library(dir.0.clone());
            session
                .execute(
                    "notebook.create",
                    &json!({
                        "title": "Design Log",
                        "cover": NotebookCover::custom_rgb(0x2B, 0x7A, 0x78),
                    }),
                )
                .unwrap();
            assert_eq!(
                session.doc.cover,
                NotebookCover::custom_rgb(0x2B, 0x7A, 0x78)
            );

            session
                .execute("notebook.rename", &json!({ "cover_hex": "#C2410C" }))
                .unwrap();
            assert_eq!(
                session.doc.cover,
                NotebookCover::custom_rgb(0xC2, 0x41, 0x0C)
            );
            assert!(
                session
                    .execute("notebook.rename", &json!({ "cover_hex": "not-hex" }))
                    .is_err()
            );
            session.save_library().unwrap();
        }

        let reopened = Session::open_library(dir.0.clone());
        let found = reopened
            .notebooks
            .iter()
            .find(|d| d.title == "Design Log")
            .unwrap();
        assert_eq!(found.cover, NotebookCover::custom_rgb(0xC2, 0x41, 0x0C));
    }

    #[test]
    fn folders_favorites_tags_view_prefs_and_custom_templates_persist() {
        let dir = temp_lib_dir("library_org_persist");
        {
            let mut s = Session::open_library(dir.0.clone());
            s.execute("notebook.create", &json!({ "title": "Calculus Notes" }))
                .unwrap();
            s.execute(
                "library.folder.create",
                &json!({ "path": "University/Semester1/Calculus" }),
            )
            .unwrap();
            assert!(
                s.prefs
                    .library_folders
                    .contains(&"University/Semester1/Calculus".to_string())
            );
            assert!(s.prefs.library_folders.contains(&"University".to_string()));
            assert!(
                s.prefs
                    .library_folders
                    .contains(&"University/Semester1".to_string())
            );
            s.execute(
                "notebook.setMetadata",
                &json!({
                    "index": 0,
                    "folder_path": "University/Semester1/Calculus",
                    "favorite": true,
                    "tags": ["midterm", "#math"],
                }),
            )
            .unwrap();
            s.execute(
                "library.folder.rename",
                &json!({ "old_path": "University", "new_path": "College" }),
            )
            .unwrap();
            assert_eq!(s.notebooks[0].folder_path, "College/Semester1/Calculus");

            s.execute(
                "library.setViewPrefs",
                &json!({
                    "view_mode": "list",
                    "sort_by": "name",
                    "sort_ascending": true,
                }),
            )
            .unwrap();

            let png =
                papercraft_raster::png_encode(4, 4, &[250, 240, 220, 255].repeat(16)).unwrap();
            let tpl = s
                .execute(
                    "template.saveFromImage",
                    &json!({ "name": "Cream Card", "bytes": png }),
                )
                .unwrap();
            let tpl_id = tpl["id"].as_str().unwrap().to_string();
            s.execute("page.add", &json!({ "custom_template_id": tpl_id }))
                .unwrap();
            assert!(s.doc.custom_image_backdrop.is_some());

            s.execute(
                "library.folder.delete",
                &json!({ "path": "College/Semester1", "move_notebooks_to": "College" }),
            )
            .unwrap();
            assert_eq!(s.notebooks[0].folder_path, "College");
            s.save_library().unwrap();
        }

        let reopened = Session::open_library(dir.0.clone());
        assert_eq!(
            reopened.prefs.library_view_mode,
            papercraft_doc::LibraryViewMode::List
        );
        assert_eq!(
            reopened.prefs.library_sort_by,
            papercraft_doc::LibrarySortBy::Name
        );
        assert!(reopened.prefs.library_sort_ascending);
        assert_eq!(reopened.prefs.custom_templates.len(), 1);
        assert!(
            reopened
                .prefs
                .library_folders
                .contains(&"College".to_string())
        );
        assert!(
            !reopened
                .prefs
                .library_folders
                .iter()
                .any(|f| f.starts_with("University"))
        );
        let moved = reopened
            .notebooks
            .iter()
            .find(|d| d.favorite && d.tags.iter().any(|t| t == "midterm"))
            .expect("favorited notebook survives");
        assert_eq!(moved.folder_path, "College");
        assert_eq!(moved.tags, vec!["midterm", "math"]);
        assert!(moved.updated_at_ms > 0);
        assert!(
            moved
                .pages
                .iter()
                .any(|p| p.custom_image_backdrop.is_some())
        );
    }

    #[test]
    fn unicode_emoji_folder_names_persist_and_rename_without_utf8_loss() {
        let dir = temp_lib_dir("unicode_emoji_folders");
        let original = "Estudos 📚/Atenção 🩷";
        let renamed = "Estudos 📚/Planejamento 🚀";
        {
            let mut session = Session::open_library(dir.0.clone());
            session
                .execute("library.folder.create", &json!({ "path": original }))
                .unwrap();
            session
                .execute(
                    "notebook.create",
                    &json!({ "title": "Unicode Notes", "folder_path": original }),
                )
                .unwrap();
            session
                .execute(
                    "library.folder.rename",
                    &json!({ "old_path": original, "new_path": renamed }),
                )
                .unwrap();
            assert_eq!(session.notebooks[0].folder_path, renamed);
            session.save_library().unwrap();
        }

        let reopened = Session::open_library(dir.0.clone());
        assert!(
            reopened
                .prefs
                .library_folders
                .contains(&renamed.to_string())
        );
        assert_eq!(reopened.notebooks[0].folder_path, renamed);
        let raw = std::fs::read_to_string(dir.0.join(STUDIO_PREFS_FILE)).unwrap();
        assert!(raw.contains("Estudos 📚"));
        assert!(raw.contains("Planejamento 🚀"));
        assert!(!raw.contains('�'));
    }

    #[test]
    fn large_embedded_pdf_notebook_persists_reloads_and_moves_to_trash() {
        let dir = temp_lib_dir("large_pdf_library");
        let mut large_pdf = b"%PDF-1.4\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 400] /Resources << >> >>\nendobj\n%".to_vec();
        large_pdf.resize(34 * 1024 * 1024, b'a');
        large_pdf.extend_from_slice(b"\n%%EOF\n");

        {
            let mut s = Session::open_library(dir.0.clone());
            let mut doc = Document::new(600, 800);
            doc.title = "Heavy PDF".to_string();
            doc.pdf_documents.push(papercraft_doc::EmbeddedPdf {
                name: "Heavy.pdf".to_string(),
                bytes: Arc::new(large_pdf.clone()),
            });
            doc.pdf_backdrop = Some(papercraft_doc::PdfPageBackdrop {
                pdf_index: 0,
                page_index: 0,
            });
            doc.sync_active_to_pages();
            let arc_doc = Arc::new(doc);
            s.notebooks.push(Arc::clone(&arc_doc));
            s.active_notebook = s.notebooks.len().saturating_sub(1);
            s.doc = arc_doc;
            s.library.push_slot(None, true, s.notebooks.len());
            s.save_library().unwrap();
        }

        let mut reopened = Session::open_library(dir.0.clone());
        let idx = reopened
            .notebooks
            .iter()
            .position(|d| d.title == "Heavy PDF")
            .expect("large PDF notebook should reload from library");
        assert_eq!(
            reopened.notebooks[idx].pdf_documents[0].bytes.len(),
            large_pdf.len()
        );

        reopened
            .execute("notebook.delete", &json!({ "index": idx }))
            .unwrap();
        assert_eq!(reopened.trashed_notebooks.len(), 1);
        reopened
            .execute("notebook.restore", &json!({ "index": 0 }))
            .unwrap();
        assert!(reopened.notebooks.iter().any(|d| d.title == "Heavy PDF"));
    }

    #[test]
    fn folder_colors_create_set_rename_delete_and_persist() {
        let dir = temp_lib_dir("folder_colors_persist");
        let blue = papercraft_color::Color::from_hex("#2563EB").unwrap();
        let rose = papercraft_color::Color::from_hex("#DB2777").unwrap();
        {
            let mut s = Session::open_library(dir.0.clone());
            s.execute(
                "library.folder.create",
                &json!({ "path": "School/Math", "color_hex": "#2563EB" }),
            )
            .unwrap();
            assert_eq!(s.prefs.folder_color("School/Math"), Some(blue));

            s.execute(
                "library.folder.setColor",
                &json!({ "path": "School", "color_hex": "#DB2777" }),
            )
            .unwrap();
            assert_eq!(s.prefs.folder_color("school"), Some(rose));

            s.execute(
                "library.folder.rename",
                &json!({ "old_path": "School", "new_path": "College" }),
            )
            .unwrap();
            assert_eq!(s.prefs.folder_color("School"), None);
            assert_eq!(s.prefs.folder_color("College"), Some(rose));
            assert_eq!(s.prefs.folder_color("College/Math"), Some(blue));

            s.execute("library.folder.delete", &json!({ "path": "College/Math" }))
                .unwrap();
            assert_eq!(s.prefs.folder_color("College/Math"), None);
            assert_eq!(s.prefs.folder_color("College"), Some(rose));

            // Clearing color works without deleting the folder itself.
            s.execute(
                "library.folder.create",
                &json!({ "path": "Work", "color_hex": "#16A34A" }),
            )
            .unwrap();
            s.execute(
                "library.folder.setColor",
                &json!({ "path": "Work", "clear": true }),
            )
            .unwrap();
            assert_eq!(s.prefs.folder_color("Work"), None);
            assert!(s.prefs.library_folders.iter().any(|f| f == "Work"));
        }

        let reopened = Session::open_library(dir.0.clone());
        assert_eq!(reopened.prefs.folder_color("College"), Some(rose));
        assert_eq!(reopened.prefs.folder_color("Work"), None);
    }

    #[test]
    fn folder_icons_create_set_rename_delete_and_persist() {
        let dir = temp_lib_dir("folder_icons_persist");
        {
            let mut s = Session::open_library(dir.0.clone());
            s.execute(
                "library.folder.create",
                &json!({ "path": "School/Math", "icon": "🧮" }),
            )
            .unwrap();
            assert_eq!(s.prefs.folder_icon("School/Math"), Some("🧮"));

            s.execute(
                "library.folder.setIcon",
                &json!({ "path": "School", "icon": "🎓" }),
            )
            .unwrap();
            assert_eq!(s.prefs.folder_icon("school"), Some("🎓"));

            // Invalid icons are rejected cleanly.
            assert!(
                s.execute(
                    "library.folder.setIcon",
                    &json!({ "path": "School", "icon": "a/b" }),
                )
                .is_err()
            );

            s.execute(
                "library.folder.rename",
                &json!({ "old_path": "School", "new_path": "College" }),
            )
            .unwrap();
            assert_eq!(s.prefs.folder_icon("School"), None);
            assert_eq!(s.prefs.folder_icon("College"), Some("🎓"));
            assert_eq!(s.prefs.folder_icon("College/Math"), Some("🧮"));

            s.execute("library.folder.delete", &json!({ "path": "College/Math" }))
                .unwrap();
            assert_eq!(s.prefs.folder_icon("College/Math"), None);
            assert_eq!(s.prefs.folder_icon("College"), Some("🎓"));

            s.execute(
                "library.folder.create",
                &json!({ "path": "Work", "icon": "💼" }),
            )
            .unwrap();
            s.execute(
                "library.folder.setIcon",
                &json!({ "path": "Work", "clear": true }),
            )
            .unwrap();
            assert_eq!(s.prefs.folder_icon("Work"), None);
            assert!(s.prefs.library_folders.iter().any(|f| f == "Work"));
        }

        let reopened = Session::open_library(dir.0.clone());
        assert_eq!(reopened.prefs.folder_icon("College"), Some("🎓"));
        assert_eq!(reopened.prefs.folder_icon("Work"), None);
    }

    #[test]
    fn tag_colors_set_clear_and_persist() {
        let dir = temp_lib_dir("tag_colors_persist");
        let blue = papercraft_color::Color::from_hex("#2563EB").unwrap();
        let rose = papercraft_color::Color::from_hex("#DB2777").unwrap();
        {
            let mut s = Session::open_library(dir.0.clone());
            s.execute(
                "library.tag.setColor",
                &json!({ "tag": "#Exam", "color_hex": "#2563EB" }),
            )
            .unwrap();
            assert_eq!(s.prefs.tag_color("exam"), Some(blue));

            s.execute(
                "library.tag.setColor",
                &json!({ "tag": "exam", "color_hex": "#DB2777" }),
            )
            .unwrap();
            assert_eq!(s.prefs.tag_color("EXAM"), Some(rose));

            s.execute(
                "library.tag.setColor",
                &json!({ "tag": "temp", "color_hex": "#16A34A" }),
            )
            .unwrap();
            s.execute(
                "library.tag.setColor",
                &json!({ "tag": "TEMP", "clear": true }),
            )
            .unwrap();
            assert_eq!(s.prefs.tag_color("temp"), None);

            assert!(
                s.execute(
                    "library.tag.setColor",
                    &json!({ "tag": "  ### ", "color_hex": "#2563EB" }),
                )
                .is_err()
            );
        }

        let reopened = Session::open_library(dir.0.clone());
        assert_eq!(reopened.prefs.tag_color("exam"), Some(rose));
        assert_eq!(reopened.prefs.tag_color("temp"), None);
    }

    #[test]
    fn default_library_dir_resolves_library_beside_executable() {
        let exe_dir = std::env::temp_dir().join("papercraft_portable_app");
        let exe_path = exe_dir.join("papercraft.exe");
        assert_eq!(
            library_dir_for_exe(&exe_path),
            Some(exe_dir.join("library"))
        );
        assert_eq!(library_dir_for_exe(Path::new("papercraft.exe")), None);
        assert_eq!(library_dir_for_exe(Path::new("")), None);

        let current_exe_parent = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(Path::to_path_buf));
        assert_eq!(
            default_library_dir(),
            current_exe_parent.map(|dir| dir.join("library"))
        );

        let appimage_exe = Path::new("/tmp/.mount_PaperC123/usr/bin/papercraft");
        let appimage_file = Path::new("/home/alex/Apps/papercraft-linux-x86_64.AppImage");
        assert_eq!(
            resolve_library_dir(
                appimage_exe,
                Some(appimage_file),
                Some(Path::new("/home/alex"))
            ),
            Some(PathBuf::from("/home/alex/Apps/library"))
        );

        let mac_bundle_exe = Path::new("/Applications/PaperCraft.app/Contents/MacOS/papercraft");
        assert_eq!(
            resolve_library_dir(mac_bundle_exe, None, Some(Path::new("/Users/alex"))),
            Some(PathBuf::from(
                "/Users/alex/Library/Application Support/PaperCraft/library"
            ))
        );
    }

    #[test]
    fn open_desktop_library_recovers_from_corrupted_files_and_stale_temps() {
        let guard = temp_lib_dir("corrupt_recovery");
        let dir = guard.0.clone();

        let profile_id = {
            let mut session = Session::open_desktop_library(dir.clone());
            session
                .execute(
                    "profile.completeFirstAccess",
                    &json!({ "nickname": "Alex" }),
                )
                .unwrap();
            session
                .execute("notebook.create", &json!({ "title": "Intact Notes" }))
                .unwrap();
            session.save_library().unwrap();
            session
                .active_local_profile()
                .unwrap()
                .local_profile_id
                .clone()
        };

        let prof_dir = papercraft_sync::profile_library_dir(&dir, &profile_id);
        // Simulate forced termination leaving truncated/garbage files and stale temp files.
        std::fs::write(
            dir.join(papercraft_sync::GLOBAL_SYNC_FILE),
            b"{truncated json",
        )
        .unwrap();
        std::fs::write(
            prof_dir.join(papercraft_sync::SYNC_MANIFEST_FILE),
            b"not json",
        )
        .unwrap();
        std::fs::write(prof_dir.join(STUDIO_PREFS_FILE), b"").unwrap();
        std::fs::write(prof_dir.join("nb_corrupt.ncraft"), b"NCFT\xff\x00bad").unwrap();
        std::fs::write(prof_dir.join("nb_empty.ncraft"), b"").unwrap();
        std::fs::write(prof_dir.join("nb_0001.ncraft.tmp.99.0"), b"stale temp").unwrap();

        let reopened = Session::open_desktop_library(dir.clone());
        assert!(
            reopened.notebooks.iter().any(|d| d.title == "Intact Notes"),
            "valid notebooks must still load when sibling files are corrupted"
        );
        assert!(reopened.is_local_storage_locked());
        assert!(reopened.local_storage_status().prefs_locked);
        assert!(
            reopened
                .local_storage_status()
                .corrupt_notebook_files
                .iter()
                .any(|f| f == "nb_empty.ncraft")
        );
        assert!(
            reopened
                .local_storage_status()
                .newer_version_notebook_files
                .iter()
                .any(|f| f == "nb_corrupt.ncraft")
        );
        // Golden Rule 6: corrupt / newer-version files must remain untouched on disk.
        assert_eq!(
            std::fs::read(dir.join(papercraft_sync::GLOBAL_SYNC_FILE)).unwrap(),
            b"{truncated json"
        );
        assert_eq!(
            std::fs::read(prof_dir.join(papercraft_sync::SYNC_MANIFEST_FILE)).unwrap(),
            b"not json"
        );
        assert_eq!(
            std::fs::read(prof_dir.join(STUDIO_PREFS_FILE)).unwrap(),
            b""
        );
        assert_eq!(
            std::fs::read(prof_dir.join("nb_corrupt.ncraft")).unwrap(),
            b"NCFT\xff\x00bad"
        );
        assert_eq!(
            std::fs::read(prof_dir.join("nb_empty.ncraft")).unwrap(),
            b""
        );
        drop(reopened);

        // Also test opening when NO valid notebooks survive alongside corrupt state.
        for entry in std::fs::read_dir(&prof_dir).unwrap().flatten() {
            let p = entry.path();
            if p.is_file()
                && p.extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e == "pcraft" || e == "ncraft")
            {
                std::fs::write(p, b"truncated").unwrap();
            }
        }
        let empty_reopen = Session::open_desktop_library(guard.0.clone());
        assert!(empty_reopen.notebooks.is_empty());
        assert_eq!(empty_reopen.doc.page_count(), 1);
    }

    fn assert_clean_empty_library(session: &Session) {
        assert!(session.notebooks.is_empty());
        assert!(session.prefs.library_folders.is_empty());
        assert!(session.prefs.library_folder_colors.is_empty());
        assert!(session.prefs.library_folder_icons.is_empty());
        assert!(session.prefs.library_tag_colors.is_empty());
    }

    fn assert_starter_prefs_seeded(session: &Session) {
        assert_eq!(session.notebooks.len(), 1);
        assert_eq!(session.prefs.library_folders.len(), 1);
        assert!(session.prefs.library_folder_colors.is_empty());
        assert_eq!(session.prefs.library_folder_icons.len(), 1);
        assert_eq!(session.prefs.library_tag_colors.len(), 1);
        for folder in STARTER_FOLDERS {
            assert!(
                session.prefs.library_folders.iter().any(|f| f == folder),
                "missing starter folder {folder}"
            );
            assert!(
                session.prefs.folder_color(folder).is_none(),
                "starter folder {folder} should use the default theme color"
            );
            assert_eq!(
                session.prefs.folder_icon(folder),
                Some(STARTER_FOLDER_ICON),
                "starter folder {folder} should show the Memo icon"
            );
        }
        for (tag, _) in STARTER_TAG_COLORS {
            assert!(
                session.prefs.tag_color(tag).is_some(),
                "missing starter tag color for {tag}"
            );
        }
    }

    #[test]
    fn starter_documents_use_pure_white_paper_and_empty_subject_notebooks() {
        let starters = starter_documents();
        let titles: Vec<&str> = starters.iter().map(|d| d.title.as_str()).collect();
        assert_eq!(titles, vec!["Sample Notebook"]);
        for doc in &starters {
            let empty_content = doc.strokes.is_empty()
                && doc.shapes.is_empty()
                && doc.texts.is_empty()
                && doc.images.is_empty()
                && doc.pdf_documents.is_empty();
            assert!(empty_content);
            assert!(doc.has_cover_page());
            assert_eq!(doc.page_count(), 2);
            assert_eq!(doc.folder_path, "Notes");
            assert_eq!(doc.tags, vec!["example"]);
            assert_eq!(doc.paper_color, papercraft_doc::PaperColor::PureWhite);
            for page in doc.resolved_pages() {
                let page_empty = page.strokes.is_empty()
                    && page.shapes.is_empty()
                    && page.texts.is_empty()
                    && page.images.is_empty();
                assert!(page_empty);
                assert_eq!(page.paper_color, papercraft_doc::PaperColor::PureWhite);
            }
        }

        // Disk / Desktop libraries start completely clean (no demo folders, tags, or notebooks).
        let guard = temp_lib_dir("clean_disk_library");
        let reopened = Session::open_library(guard.0.clone());
        assert_clean_empty_library(&reopened);

        let desktop_guard = temp_lib_dir("clean_desktop_library");
        let desktop_session = Session::open_desktop_library(desktop_guard.0.clone());
        assert_clean_empty_library(&desktop_session);

        // Only the WebAssembly browser demo keeps the starter folder, tag color, and notebook.
        let web_session = Session::open_web_cache(None);
        assert_starter_prefs_seeded(&web_session);

        let web_storage_session = Session::open_web_storage(None);
        assert_starter_prefs_seeded(&web_storage_session);
    }

    #[test]
    fn starter_folder_icon_seeds_memo_without_overwriting_existing_choice() {
        let mut prefs = UserStudioConfig::default();
        seed_starter_library_prefs(&mut prefs);
        assert_eq!(prefs.folder_icon("Notes"), Some(STARTER_FOLDER_ICON));

        // Re-seeding is idempotent and never overwrites a user's chosen folder icon.
        prefs.set_folder_icon("Notes", Some("lucide:star"));
        seed_starter_library_prefs(&mut prefs);
        assert_eq!(prefs.folder_icon("Notes"), Some("lucide:star"));
    }

    #[test]
    fn auto_check_updates_preference_persists_and_validates() {
        let legacy: UserStudioConfig = serde_json::from_str(r#"{"theme":"Dark"}"#).unwrap();
        assert!(legacy.auto_check_updates);

        let guard = temp_lib_dir("auto_check_updates");
        let dir = guard.0.clone();

        {
            let mut session = Session::open_library(dir.clone());
            assert!(session.prefs.auto_check_updates);
            let res = session
                .execute("updates.setAutoCheck", &json!({ "enabled": false }))
                .unwrap();
            assert_eq!(res["auto_check_updates"], false);
            assert!(!session.prefs.auto_check_updates);
            assert!(session.execute("updates.setAutoCheck", &json!({})).is_err());
        }

        let reopened = Session::open_library(dir);
        assert!(!reopened.prefs.auto_check_updates);
    }

    #[test]
    fn desktop_shortcut_preference_persists_and_skips_doc_timestamp() {
        let legacy: UserStudioConfig = serde_json::from_str(r#"{"theme":"Dark"}"#).unwrap();
        assert!(legacy.auto_create_desktop_shortcut);

        let guard = temp_lib_dir("desktop_shortcut_pref");
        let dir = guard.0.clone();

        {
            let mut session = Session::open_library(dir.clone());
            assert!(session.prefs.auto_create_desktop_shortcut);
            let before_modified = session.doc.updated_at_ms;

            let res = session
                .execute("updates.setDesktopShortcut", &json!({ "enabled": false }))
                .unwrap();
            assert_eq!(res["auto_create_desktop_shortcut"], false);
            assert!(!session.prefs.auto_create_desktop_shortcut);
            assert_eq!(session.doc.updated_at_ms, before_modified);
            assert!(
                session
                    .execute("updates.setDesktopShortcut", &json!({}))
                    .is_err()
            );
        }

        let mut reopened = Session::open_library(dir);
        assert!(!reopened.prefs.auto_create_desktop_shortcut);
        let res_on = reopened
            .execute("updates.setDesktopShortcut", &json!({ "enabled": true }))
            .unwrap();
        assert_eq!(res_on["auto_create_desktop_shortcut"], true);
        assert!(reopened.prefs.auto_create_desktop_shortcut);
    }

    #[test]
    fn palette_save_preset_rejects_duplicate_names_case_insensitively() {
        let guard = temp_lib_dir("palette_dup_names");
        let mut session = Session::open_library(guard.0.clone());

        let first = session
            .execute(
                "palette.savePreset",
                &json!({ "name": "Studio Alpha", "seed_color_hex": "#1D4ED8" }),
            )
            .unwrap();
        let first_id = first["id"].as_str().unwrap().to_string();

        assert!(
            session
                .execute(
                    "palette.savePreset",
                    &json!({ "name": "  studio alpha  ", "seed_color_hex": "#DC2626" }),
                )
                .is_err()
        );

        let second = session
            .execute(
                "palette.savePreset",
                &json!({ "name": "Studio Beta", "seed_color_hex": "#16A34A" }),
            )
            .unwrap();
        let second_id = second["id"].as_str().unwrap().to_string();

        assert!(
            session
                .execute(
                    "palette.savePreset",
                    &json!({ "id": second_id, "name": "STUDIO ALPHA" }),
                )
                .is_err()
        );
        assert!(
            session
                .execute(
                    "palette.savePreset",
                    &json!({ "id": first_id, "name": "studio alpha" }),
                )
                .is_ok()
        );
        assert!(
            session
                .execute(
                    "palette.savePreset",
                    &json!({ "id": second_id, "name": "Studio Beta Renamed" }),
                )
                .is_ok()
        );
    }

    #[test]
    fn path_io_coordinator_rejects_stale_epochs_after_sync_write() {
        let guard = temp_lib_dir("path_io_epoch");
        let path = guard.0.join("note.pcraft");
        let coord = PathIoCoordinator::default();
        let stale_epoch = coord.bump_epoch(&path);

        let doc_v1 = Document {
            title: "Stale Snapshot".to_string(),
            ..Default::default()
        };
        let doc_v2 = Document {
            title: "Newer Sync Write".to_string(),
            ..Default::default()
        };

        coord.write_document_sync(&path, &doc_v2).unwrap();
        let wrote_stale = coord
            .write_document_if_current(&path, stale_epoch, &doc_v1)
            .unwrap();
        assert!(!wrote_stale);

        let bytes = std::fs::read(&path).unwrap();
        let reloaded = load_document_bytes(&bytes).unwrap();
        assert_eq!(reloaded.title, "Newer Sync Write");
    }

    #[test]
    fn resolve_library_dir_with_fallback_protects_existing_and_falls_back_when_unwritable() {
        let guard = temp_lib_dir("fallback_dir");
        let exe_dir = guard.0.join("readonly_install");
        std::fs::create_dir_all(&exe_dir).unwrap();
        let exe_path = exe_dir.join("papercraft.exe");
        let fallback_dir = guard.0.join("appdata_library");

        // Fresh install in read-only folder falls back to OS user data dir.
        let resolved_fresh =
            resolve_library_dir_with_fallback(&exe_path, None, None, Some(&fallback_dir), |_| {
                false
            });
        assert_eq!(resolved_fresh.as_deref(), Some(fallback_dir.as_path()));

        // Writable install folder stays beside the executable.
        let resolved_writable =
            resolve_library_dir_with_fallback(&exe_path, None, None, Some(&fallback_dir), |_| true);
        assert_eq!(resolved_writable, Some(exe_dir.join("library")));

        // Pre-existing data beside the executable stays there even if probe fails.
        let primary = exe_dir.join("library");
        std::fs::create_dir_all(&primary).unwrap();
        std::fs::write(primary.join(LIBRARY_MARKER_FILE), b"").unwrap();
        let resolved_existing =
            resolve_library_dir_with_fallback(&exe_path, None, None, Some(&fallback_dir), |_| {
                false
            });
        assert_eq!(resolved_existing, Some(primary));
    }

    #[test]
    fn resolve_library_dir_routes_msi_marker_to_os_dir_unless_portable_override_exists() {
        let guard = temp_lib_dir("msi_marker");
        let exe_dir = guard.0.join("ProgramsPaperCraft");
        std::fs::create_dir_all(&exe_dir).unwrap();
        let exe_path = exe_dir.join("papercraft.exe");
        let os_user_dir = guard.0.join("LocalAppDataPaperCraft").join("library");

        // Plain portable exe without markers uses <exe_dir>/library.
        assert_eq!(
            resolve_library_dir_with_fallback(&exe_path, None, None, Some(&os_user_dir), |_| true),
            Some(exe_dir.join("library"))
        );

        // .papercraft-installed redirects to OS user data dir even when exe_dir is writable.
        std::fs::write(
            exe_dir.join(MSI_INSTALL_MARKER_FILE),
            "install_kind=msi\napp=papercraft\n",
        )
        .unwrap();
        assert_eq!(
            resolve_library_dir_with_fallback(&exe_path, None, None, Some(&os_user_dir), |_| true),
            Some(os_user_dir.clone())
        );

        // portable.txt overrides .papercraft-installed and restores <exe_dir>/library.
        std::fs::write(exe_dir.join(PORTABLE_MARKER_FILE), b"").unwrap();
        assert_eq!(
            resolve_library_dir_with_fallback(&exe_path, None, None, Some(&os_user_dir), |_| true),
            Some(exe_dir.join("library"))
        );
    }

    #[test]
    fn trash_forward_clock_jump_skips_automatic_expiration() {
        let guard = temp_lib_dir("trash_clock_jump");
        let trash_dir = guard.0.join(TRASH_DIR);
        std::fs::create_dir_all(&trash_dir).unwrap();
        let item_path = trash_dir.join("trash_1000_1.pcraft");
        let doc = Document {
            title: "Protected From Clock Jump".to_string(),
            ..Default::default()
        };
        std::fs::write(&item_path, save_document_bytes_fast(&doc).unwrap()).unwrap();

        let repo = FsNotebookRepository::new(guard.0.clone(), StorageLocation::Default);
        let (loaded, corrupt, next_wall_ms) = read_trash_entries_from_repo(&repo, true, 1_000_000);
        assert!(corrupt.is_empty());
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].doc.title, "Protected From Clock Jump");
        assert!(item_path.exists());
        assert_eq!(next_wall_ms, 1_000_000);
    }

    #[test]
    fn oversized_and_corrupt_prefs_remain_untouched_across_save_prefs() {
        let guard = temp_lib_dir("prefs_lock_guard");
        let profile_id = {
            let session = Session::open_desktop_library(guard.0.clone());
            session.save_prefs().unwrap();
            session
                .active_local_profile()
                .unwrap()
                .local_profile_id
                .clone()
        };
        let prof_dir = papercraft_sync::profile_library_dir(&guard.0, &profile_id);
        let prefs_path = prof_dir.join(STUDIO_PREFS_FILE);

        // 1. Corrupt bytes stay untouched when reopened and saved.
        std::fs::write(&prefs_path, b"{not valid studio prefs").unwrap();
        {
            let reopened = Session::open_desktop_library(guard.0.clone());
            assert!(reopened.local_storage_status().prefs_locked);
            assert!(reopened.save_prefs().is_err());
            assert_eq!(
                std::fs::read(&prefs_path).unwrap(),
                b"{not valid studio prefs"
            );
        }

        // 2. Oversized (> 256 MiB) file also locks prefs without overwriting or OOM.
        let file = std::fs::OpenOptions::new()
            .write(true)
            .truncate(true)
            .create(true)
            .open(&prefs_path)
            .unwrap();
        file.set_len(MAX_PREFS_FILE_BYTES + 1).unwrap();
        drop(file);

        let oversized = Session::open_desktop_library(guard.0.clone());
        assert!(oversized.local_storage_status().prefs_locked);
        assert_eq!(
            std::fs::metadata(&prefs_path).unwrap().len(),
            MAX_PREFS_FILE_BYTES + 1
        );
    }

    #[test]
    fn rescan_preserves_notebook_while_background_autosave_is_in_flight() {
        let guard = temp_lib_dir("rescan_inflight_autosave");
        let mut session = Session::open_desktop_library(guard.0.clone());
        session
            .execute(
                "profile.completeFirstAccess",
                &json!({ "nickname": "Mobile" }),
            )
            .unwrap();
        session.save_library().unwrap();

        session
            .execute("notebook.create", &json!({ "title": "In-Flight Draft" }))
            .unwrap();
        Arc::make_mut(&mut session.doc).title = "In-Flight Draft v2".to_string();
        session.sync_active_notebook_slot();
        session.mark_active_dirty();
        let jobs = session.take_dirty_notebook_snapshots().unwrap();
        assert_eq!(jobs.len(), 1);
        let job_path = jobs[0].path.clone();
        assert!(session.path_io_coordinator().has_pending_write(&job_path));

        // Simulate the file temporarily missing on disk while the background write is in flight.
        let _ = fs::remove_file(&job_path);

        // Passive focus rescan running before the worker thread finishes writing must NOT drop
        // the notebook from `self.notebooks`.
        let report_before = session.rescan_local_library().unwrap();
        assert_eq!(report_before.removed, 0);
        assert!(
            session
                .notebooks
                .iter()
                .any(|n| n.title == "In-Flight Draft v2"),
            "in-flight autosave slot must survive focus rescan"
        );

        // Once the background job finishes writing to disk, pending state clears and the file
        // remains intact across subsequent rescans.
        let coordinator = session.path_io_coordinator();
        assert!(jobs[0].execute(&coordinator).unwrap());
        assert!(!coordinator.has_pending_write(&job_path));
        let report_after = session.rescan_local_library().unwrap();
        assert_eq!(report_after.removed, 0);
        assert!(
            session
                .notebooks
                .iter()
                .any(|n| n.title == "In-Flight Draft v2")
        );

        // External deletion after the write has settled is still detected normally.
        fs::remove_file(&job_path).unwrap();
        let report_deleted = session.rescan_local_library().unwrap();
        assert_eq!(report_deleted.removed, 1);
        assert!(
            !session
                .notebooks
                .iter()
                .any(|n| n.title == "In-Flight Draft v2")
        );
    }

    #[test]
    fn rescan_after_full_backup_import_preserves_notebooks_and_prefs() {
        let guard = temp_lib_dir("rescan_after_backup_import");
        let mut session = Session::open_desktop_library(guard.0.clone());
        session
            .execute(
                "profile.completeFirstAccess",
                &json!({ "nickname": "BackupUser" }),
            )
            .unwrap();

        let mut nb_a = Document {
            id: "backup-nb-a".to_string(),
            title: "Chemistry".to_string(),
            ..Default::default()
        };
        nb_a.sync_active_to_pages();
        let mut nb_b = Document {
            id: "backup-nb-b".to_string(),
            title: "History".to_string(),
            ..Default::default()
        };
        nb_b.sync_active_to_pages();

        let mut prefs = session.prefs.clone();
        prefs.theme = UiTheme::Dark;

        let pkg = papercraft_format::WorkspacePackage {
            exported_at_ms: 1_730_000_000_000,
            source_name: "Backup".to_string(),
            prefs,
            notebooks: vec![nb_a, nb_b],
            trashed_notebooks: Vec::new(),
        };
        let summary = session.import_parsed_package(pkg).unwrap();
        assert_eq!(summary.imported_notebooks, 2);

        // Simulating Android returning focus right after restoring a `.pcraftpkg` backup.
        let report = session.rescan_local_library().unwrap();
        assert_eq!(report.removed, 0);
        assert!(session.notebooks.iter().any(|n| n.title == "Chemistry"));
        assert!(session.notebooks.iter().any(|n| n.title == "History"));
        assert_eq!(session.prefs.theme, UiTheme::Dark);
    }
}

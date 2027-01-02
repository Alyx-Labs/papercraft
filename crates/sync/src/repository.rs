//! Decoupled per-account local notebook repository abstraction and filesystem backend.

use std::any::Any;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use thiserror::Error;

use crate::local_session::LOCAL_SESSION_STATE_FILE;
use crate::local_window::DESKTOP_WINDOW_STATE_FILE;
use crate::store::{
    WORKSPACE_LOCK_FILE, rename_with_retry, write_bytes_atomic as fs_write_bytes_atomic,
};
use crate::types::{GLOBAL_SYNC_FILE, SYNC_MANIFEST_FILE, StorageLocation};

pub const STUDIO_PREFS_FILENAME: &str = "studio_prefs.json";
pub const ENCRYPTED_FILE_SUFFIX: &str = ".enc";
pub const STUDIO_PREFS_ENC_FILENAME: &str = "studio_prefs.json.enc";
pub const SYNC_MANIFEST_ENC_FILENAME: &str = "sync_manifest.json.enc";
pub const ENCRYPTED_README_FILENAME: &str = "README_ENCRYPTED.txt";
pub const LIBRARY_MARKER_FILENAME: &str = ".library_initialized";
pub const TRASH_AREA_DIR: &str = "trash";
const MAX_SCAN_ENTRIES: usize = 8192;

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum StorageError {
    #[error("storage I/O error: {0}")]
    Io(String),
    #[error("storage item not found: {0}")]
    NotFound(String),
    #[error("folder permission denied or unavailable: {0}")]
    PermissionDenied(String),
    #[error("folder conflict: {0}")]
    Collision(String),
    #[error(
        "not enough free disk space (needs {required_bytes} bytes, {available_bytes} bytes available)"
    )]
    InsufficientSpace {
        required_bytes: u64,
        available_bytes: u64,
    },
    #[error("invalid folder location: {0}")]
    InvalidLocation(String),
    #[error("integrity verification failed: {0}")]
    VerificationFailed(String),
    #[error("corrupt storage data: {0}")]
    Corrupt(String),
    #[error("encrypted file belongs to a different account: {0}")]
    WrongAccount(String),
    #[error("account encryption key is locked: {0}")]
    EncryptionLocked(String),
}

/// Logical area inside an account's local storage repository.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RepositoryArea {
    Root,
    Trash,
}

impl RepositoryArea {
    #[must_use]
    pub const fn subdir_name(self) -> &'static str {
        match self {
            Self::Root => "",
            Self::Trash => TRASH_AREA_DIR,
        }
    }
}

/// Lightweight file metadata stamp used for stat-first change detection.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FileDiskStamp {
    pub len: u64,
    pub modified_ms: i64,
}

/// One directory entry returned by [`LocalNotebookRepository::list_entries`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepositoryFileEntry {
    pub name: String,
    pub stamp: FileDiskStamp,
    pub is_dir: bool,
    pub is_symlink: bool,
}

/// Optional platform disk-space query hook injected by desktop/mobile hosts.
pub type DiskSpaceProbeFn = Arc<dyn Fn(&Path) -> Option<u64> + Send + Sync>;

/// Resolved path and RAII access guard returned by an iOS/iPadOS security-scoped bookmark host.
pub struct ResolvedBookmarkAccess {
    pub path: PathBuf,
    pub display_label: String,
    pub guard: Arc<dyn Any + Send + Sync>,
}

/// Host contract for resolving security-scoped folder bookmarks on sandboxed platforms.
pub trait SecurityScopedFolderAdapter: Send + Sync {
    fn start_accessing(&self, bookmark_id: &str) -> Result<ResolvedBookmarkAccess, StorageError>;
    fn stop_accessing(&self, bookmark_id: &str);
    fn refresh_stale_bookmark(
        &self,
        bookmark_id: &str,
        resolved_path: &Path,
    ) -> Result<(), StorageError>;
}

/// Encapsulates per-account local notebook and metadata persistence independently of OS paths.
pub trait LocalNotebookRepository: Send + Sync {
    fn location(&self) -> &StorageLocation;
    fn display_location(&self) -> String;
    fn fs_path(&self) -> Option<&Path>;
    fn verify_writable(&self) -> Result<(), StorageError>;
    fn available_space_bytes(&self) -> Option<u64>;
    fn list_entries(&self, area: RepositoryArea) -> Result<Vec<RepositoryFileEntry>, StorageError>;
    fn read_bytes(&self, area: RepositoryArea, name: &str) -> Result<Vec<u8>, StorageError>;
    fn write_bytes_atomic(
        &self,
        area: RepositoryArea,
        name: &str,
        bytes: &[u8],
    ) -> Result<FileDiskStamp, StorageError>;
    fn remove_file(&self, area: RepositoryArea, name: &str) -> Result<(), StorageError>;
    fn rename_file(
        &self,
        src_area: RepositoryArea,
        src_name: &str,
        dst_area: RepositoryArea,
        dst_name: &str,
    ) -> Result<(), StorageError>;
    fn exists(&self, area: RepositoryArea, name: &str) -> bool;

    /// Gives virtual or cloud-backed document providers (such as Android SAF document trees)
    /// an opportunity to synchronize cached folder metadata before initial startup reads or
    /// explicit reloads. Local OS filesystems inherit this no-op.
    fn refresh_before_open(&self) {}

    fn sweep_stale_temp_files(&self, _area: RepositoryArea) {}

    fn key_context(&self) -> Option<&crate::crypto::AccountKeyContext> {
        None
    }

    fn is_encrypted(&self) -> bool {
        false
    }
}

/// Validates that `name` is a single safe filename without path separators or traversal segments.
pub fn validate_repo_filename(name: &str) -> Result<&str, StorageError> {
    let trimmed = name.trim();
    if trimmed.is_empty()
        || trimmed == "."
        || trimmed == ".."
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains('\0')
        || trimmed.chars().any(char::is_control)
    {
        return Err(StorageError::InvalidLocation(format!(
            "invalid repository filename `{name}`"
        )));
    }
    Ok(trimmed)
}

/// Strips a trailing `.enc` suffix (case-insensitive), returning the underlying filename.
#[must_use]
pub fn strip_encrypted_suffix(name: &str) -> Option<&str> {
    if name.len() <= ENCRYPTED_FILE_SUFFIX.len() {
        return None;
    }
    let split_at = name.len() - ENCRYPTED_FILE_SUFFIX.len();
    if name.is_char_boundary(split_at)
        && name[split_at..].eq_ignore_ascii_case(ENCRYPTED_FILE_SUFFIX)
    {
        Some(&name[..split_at])
    } else {
        None
    }
}

/// Returns `true` when `name` has a PaperCraft notebook extension (`.pcraft` or legacy `.ncraft`).
#[must_use]
pub fn is_notebook_filename(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    if is_temp_or_hidden_filename(name) {
        return false;
    }
    lower.ends_with(".pcraft") || lower.ends_with(".ncraft")
}

/// Returns `true` when `name` is an encrypted synced PaperCraft notebook (`*.pcraft.enc` / `*.ncraft.enc`).
#[must_use]
pub fn is_encrypted_notebook_filename(name: &str) -> bool {
    if is_temp_or_hidden_filename(name) {
        return false;
    }
    strip_encrypted_suffix(name).is_some_and(is_notebook_filename)
}

/// Returns `true` for either plaintext (`.pcraft`/`.ncraft`) or encrypted (`.pcraft.enc`/`.ncraft.enc`)
/// PaperCraft notebook filenames.
#[must_use]
pub fn is_any_notebook_filename(name: &str) -> bool {
    is_notebook_filename(name) || is_encrypted_notebook_filename(name)
}

/// Returns `true` for either plaintext `studio_prefs.json` or encrypted `studio_prefs.json.enc`.
#[must_use]
pub fn is_prefs_filename(name: &str) -> bool {
    name.eq_ignore_ascii_case(STUDIO_PREFS_FILENAME)
        || name.eq_ignore_ascii_case(STUDIO_PREFS_ENC_FILENAME)
}

/// Returns `true` for either plaintext `sync_manifest.json` or encrypted `sync_manifest.json.enc`.
#[must_use]
pub fn is_manifest_filename(name: &str) -> bool {
    name.eq_ignore_ascii_case(SYNC_MANIFEST_FILE)
        || name.eq_ignore_ascii_case(SYNC_MANIFEST_ENC_FILENAME)
}

/// Returns `true` for temporary, staging, backup-swap, or hidden files that must not be treated
/// as active notebooks.
#[must_use]
pub fn is_temp_or_hidden_filename(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    name.starts_with('.')
        || name.starts_with("~$")
        || is_atomic_temp_filename(name)
        || lower.ends_with(".tmp")
        || lower.ends_with(".part")
        || lower.ends_with(".crdownload")
        || lower.ends_with(".pcraft.bak")
        || lower.ends_with(".pcraft.enc.bak")
        || lower.ends_with(".json.enc.bak")
        || lower.ends_with(crate::encrypted_repository::E2EE_MIGRATION_BACKUP_SUFFIX)
        || lower.starts_with(".pcraft_tmp_")
}

/// Returns `true` for PaperCraft atomic-write staging filenames (`<target>.tmp.<pid>.<seq>`).
#[must_use]
pub fn is_atomic_temp_filename(name: &str) -> bool {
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

/// Returns `true` for app-private session/secret or lock files that must NEVER be copied into a
/// user-chosen account folder.
#[must_use]
pub fn is_secret_or_lock_filename(name: &str) -> bool {
    name.eq_ignore_ascii_case(GLOBAL_SYNC_FILE)
        || name.eq_ignore_ascii_case(LOCAL_SESSION_STATE_FILE)
        || name.eq_ignore_ascii_case(DESKTOP_WINDOW_STATE_FILE)
        || name.eq_ignore_ascii_case(WORKSPACE_LOCK_FILE)
        || name.eq_ignore_ascii_case("papercraft.log")
}

/// Returns `true` strictly for PaperCraft-owned files eligible for migration and post-commit cleanup.
#[must_use]
pub fn is_workspace_owned_file(area: RepositoryArea, name: &str) -> bool {
    if is_secret_or_lock_filename(name) {
        return false;
    }
    match area {
        RepositoryArea::Root => {
            is_any_notebook_filename(name)
                || is_prefs_filename(name)
                || is_manifest_filename(name)
                || name == LIBRARY_MARKER_FILENAME
                || name.eq_ignore_ascii_case(ENCRYPTED_README_FILENAME)
        }
        RepositoryArea::Trash => is_any_notebook_filename(name),
    }
}

fn system_time_ms(t: SystemTime) -> i64 {
    t.duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// Standard filesystem implementation of [`LocalNotebookRepository`].
pub struct FsNotebookRepository {
    root_dir: PathBuf,
    location: StorageLocation,
    disk_space_probe: Option<DiskSpaceProbeFn>,
    _access_guard: Option<Arc<dyn Any + Send + Sync>>,
}

impl std::fmt::Debug for FsNotebookRepository {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FsNotebookRepository")
            .field("root_dir", &self.root_dir)
            .field("location", &self.location)
            .finish()
    }
}

impl FsNotebookRepository {
    #[must_use]
    pub fn new(root_dir: PathBuf, location: StorageLocation) -> Self {
        Self {
            root_dir,
            location,
            disk_space_probe: None,
            _access_guard: None,
        }
    }

    #[must_use]
    pub fn with_disk_space_probe(mut self, probe: Option<DiskSpaceProbeFn>) -> Self {
        self.disk_space_probe = probe;
        self
    }

    #[must_use]
    pub fn with_access_guard(mut self, guard: Arc<dyn Any + Send + Sync>) -> Self {
        self._access_guard = Some(guard);
        self
    }

    fn area_dir(&self, area: RepositoryArea) -> PathBuf {
        match area {
            RepositoryArea::Root => self.root_dir.clone(),
            RepositoryArea::Trash => self.root_dir.join(TRASH_AREA_DIR),
        }
    }

    fn item_path(&self, area: RepositoryArea, name: &str) -> Result<PathBuf, StorageError> {
        let clean = validate_repo_filename(name)?;
        Ok(self.area_dir(area).join(clean))
    }
}

impl LocalNotebookRepository for FsNotebookRepository {
    fn location(&self) -> &StorageLocation {
        &self.location
    }

    fn display_location(&self) -> String {
        match &self.location {
            StorageLocation::Default => self.root_dir.display().to_string(),
            StorageLocation::CustomPath { path } => path.display().to_string(),
            StorageLocation::CustomUri { display_label, uri } => {
                if display_label.trim().is_empty() {
                    uri.clone()
                } else {
                    display_label.clone()
                }
            }
            StorageLocation::SecurityScopedBookmark {
                display_label,
                bookmark_id,
            } => {
                if display_label.trim().is_empty() {
                    bookmark_id.clone()
                } else {
                    display_label.clone()
                }
            }
        }
    }

    fn fs_path(&self) -> Option<&Path> {
        Some(&self.root_dir)
    }

    fn verify_writable(&self) -> Result<(), StorageError> {
        if self.root_dir.exists() {
            let meta = fs::symlink_metadata(&self.root_dir).map_err(|err| {
                StorageError::PermissionDenied(format!(
                    "cannot inspect `{}`: {err}",
                    self.root_dir.display()
                ))
            })?;
            if meta.file_type().is_symlink() {
                return Err(StorageError::InvalidLocation(format!(
                    "refusing symlinked folder `{}`",
                    self.root_dir.display()
                )));
            }
            if !meta.is_dir() {
                return Err(StorageError::InvalidLocation(format!(
                    "`{}` is not a directory",
                    self.root_dir.display()
                )));
            }
        } else {
            fs::create_dir_all(&self.root_dir).map_err(|err| {
                StorageError::PermissionDenied(format!(
                    "cannot create folder `{}`: {err}",
                    self.root_dir.display()
                ))
            })?;
        }
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let probe = self.root_dir.join(format!(
            ".papercraft-write-probe-{}-{nanos}",
            std::process::id()
        ));
        let file = fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&probe)
            .map_err(|err| {
                StorageError::PermissionDenied(format!(
                    "folder `{}` is not writable: {err}",
                    self.root_dir.display()
                ))
            })?;
        drop(file);
        let _ = fs::remove_file(&probe);
        Ok(())
    }

    fn available_space_bytes(&self) -> Option<u64> {
        self.disk_space_probe
            .as_ref()
            .and_then(|probe| probe(&self.root_dir))
    }

    fn list_entries(&self, area: RepositoryArea) -> Result<Vec<RepositoryFileEntry>, StorageError> {
        let dir = self.area_dir(area);
        let entries = match fs::read_dir(&dir) {
            Ok(rd) => rd,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(err) => {
                return Err(StorageError::Io(format!(
                    "failed to list `{}`: {err}",
                    dir.display()
                )));
            }
        };
        let mut out = Vec::new();
        for entry in entries.flatten().take(MAX_SCAN_ENTRIES) {
            let Some(name) = entry.file_name().into_string().ok() else {
                continue;
            };
            let path = entry.path();
            let Ok(sym_meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            let is_symlink = sym_meta.file_type().is_symlink();
            let is_dir = sym_meta.is_dir();
            let modified_ms = sym_meta.modified().map(system_time_ms).unwrap_or(0);
            out.push(RepositoryFileEntry {
                name,
                stamp: FileDiskStamp {
                    len: sym_meta.len(),
                    modified_ms,
                },
                is_dir,
                is_symlink,
            });
        }
        Ok(out)
    }

    fn read_bytes(&self, area: RepositoryArea, name: &str) -> Result<Vec<u8>, StorageError> {
        let path = self.item_path(area, name)?;
        match fs::read(&path) {
            Ok(bytes) => Ok(bytes),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                Err(StorageError::NotFound(path.display().to_string()))
            }
            Err(err) => Err(StorageError::Io(format!(
                "failed to read `{}`: {err}",
                path.display()
            ))),
        }
    }

    fn write_bytes_atomic(
        &self,
        area: RepositoryArea,
        name: &str,
        bytes: &[u8],
    ) -> Result<FileDiskStamp, StorageError> {
        let path = self.item_path(area, name)?;
        fs_write_bytes_atomic(&path, bytes).map_err(|err| StorageError::Io(err.to_string()))?;
        let meta = fs::metadata(&path).map_err(|err| {
            StorageError::Io(format!(
                "failed to stat written file `{}`: {err}",
                path.display()
            ))
        })?;
        Ok(FileDiskStamp {
            len: meta.len(),
            modified_ms: meta.modified().map(system_time_ms).unwrap_or(0),
        })
    }

    fn remove_file(&self, area: RepositoryArea, name: &str) -> Result<(), StorageError> {
        let path = self.item_path(area, name)?;
        match fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(StorageError::Io(format!(
                "failed to remove `{}`: {err}",
                path.display()
            ))),
        }
    }

    fn rename_file(
        &self,
        src_area: RepositoryArea,
        src_name: &str,
        dst_area: RepositoryArea,
        dst_name: &str,
    ) -> Result<(), StorageError> {
        let src = self.item_path(src_area, src_name)?;
        let dst = self.item_path(dst_area, dst_name)?;
        if src == dst {
            return Ok(());
        }
        if let Some(parent) = dst.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent).map_err(|err| {
                StorageError::Io(format!("failed to create `{}`: {err}", parent.display()))
            })?;
        }
        rename_with_retry(&src, &dst).map_err(|err| {
            StorageError::Io(format!(
                "failed to rename `{}` to `{}`: {err}",
                src.display(),
                dst.display()
            ))
        })
    }

    fn exists(&self, area: RepositoryArea, name: &str) -> bool {
        self.item_path(area, name).is_ok_and(|p| p.exists())
    }

    fn sweep_stale_temp_files(&self, area: RepositoryArea) {
        let dir = self.area_dir(area);
        let Ok(entries) = fs::read_dir(&dir) else {
            return;
        };
        for entry in entries.flatten().take(MAX_SCAN_ENTRIES) {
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
}

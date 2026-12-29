//! Per-account local storage resolution, same-instance collision guards, and folder inspection.

use std::fs;
use std::path::{Component, Path, PathBuf};

use papercraft_format::load_document_bytes;
use papercraft_sync_protocol::normalize_server_url;

use crate::repository::{
    LocalNotebookRepository, RepositoryArea, STUDIO_PREFS_FILENAME, StorageError,
    is_notebook_filename,
};
use crate::store::{
    account_library_dir, account_library_dir_for_server, profile_library_dir,
    resolve_account_library_dir,
};
use crate::types::{
    ACCOUNTS_DIR, GlobalSyncState, OwnerId, PROFILES_DIR, SYNC_MANIFEST_FILE, StorageLocation,
    SyncManifest, server_urls_equivalent,
};

const MAX_INSPECT_SAMPLE_TITLES: usize = 4;
const MAX_INSPECT_NOTEBOOK_BYTES: u64 = 64 * 1024 * 1024;

/// Summary of existing PaperCraft workspace artifacts found inside a candidate target folder.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PopulatedFolderSummary {
    pub notebook_count: usize,
    pub trash_count: usize,
    pub encrypted_notebook_count: usize,
    pub has_prefs: bool,
    pub has_manifest: bool,
    pub sample_titles: Vec<String>,
    pub manifest_owner: Option<OwnerId>,
    pub manifest_server_url: Option<String>,
}

impl PopulatedFolderSummary {
    #[must_use]
    pub fn has_existing_data(&self) -> bool {
        self.notebook_count > 0 || self.trash_count > 0 || self.has_prefs || self.has_manifest
    }
}

/// Pre-validation inspection outcome for a candidate target storage location.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DestinationStatus {
    Empty,
    Populated(PopulatedFolderSummary),
}

/// Strips Windows `\\?\` verbatim prefix and resolves the longest existing ancestor via
/// `fs::canonicalize`, normalizing components for reliable collision and nesting comparisons.
#[must_use]
pub fn normalize_path_for_comparison(path: &Path) -> PathBuf {
    let mut existing = path;
    let mut tail: Vec<std::ffi::OsString> = Vec::new();
    while !existing.exists() {
        let Some(name) = existing.file_name() else {
            break;
        };
        tail.push(name.to_os_string());
        match existing.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => existing = parent,
            _ => break,
        }
    }
    let base = fs::canonicalize(existing).unwrap_or_else(|_| existing.to_path_buf());
    let mut combined = strip_windows_verbatim_prefix(&base);
    for seg in tail.into_iter().rev() {
        combined.push(seg);
    }

    let mut clean = PathBuf::new();
    for comp in combined.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                let _ = clean.pop();
            }
            other => clean.push(other.as_os_str()),
        }
    }

    if cfg!(any(target_os = "windows", target_os = "macos")) {
        PathBuf::from(clean.to_string_lossy().to_ascii_lowercase())
    } else {
        clean
    }
}

fn strip_windows_verbatim_prefix(path: &Path) -> PathBuf {
    let raw = path.to_string_lossy();
    if let Some(unc) = raw.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{unc}"))
    } else if let Some(rest) = raw.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        path.to_path_buf()
    }
}

/// Returns `true` if `a` and `b` are equal, `a` is inside `b`, or `b` is inside `a`.
#[must_use]
pub fn paths_overlap(a: &Path, b: &Path) -> bool {
    let na = normalize_path_for_comparison(a);
    let nb = normalize_path_for_comparison(b);
    na == nb || na.starts_with(&nb) || nb.starts_with(&na)
}

fn normalize_uri_for_comparison(raw: &str) -> String {
    raw.trim().trim_end_matches('/').to_ascii_lowercase()
}

fn extract_saf_tree_id(raw: &str) -> Option<String> {
    let norm = normalize_uri_for_comparison(raw);
    let (_, after_tree) = norm.split_once("/tree/")?;
    let tree_part = after_tree.split('/').next().unwrap_or(after_tree);
    let decoded = tree_part
        .replace("%3a", ":")
        .replace("%2f", "/")
        .trim_end_matches('/')
        .to_string();
    (!decoded.is_empty()).then_some(decoded)
}

/// Returns `true` when two Android SAF tree URIs point to the same folder or nested folders.
#[must_use]
pub fn uris_overlap(a: &str, b: &str) -> bool {
    let na = normalize_uri_for_comparison(a);
    let nb = normalize_uri_for_comparison(b);
    if na.is_empty() || nb.is_empty() {
        return false;
    }
    if na == nb {
        return true;
    }
    if let (Some(ta), Some(tb)) = (extract_saf_tree_id(&na), extract_saf_tree_id(&nb)) {
        if ta == tb {
            return true;
        }
        if ta.starts_with(&format!("{tb}/")) || tb.starts_with(&format!("{ta}/")) {
            return true;
        }
        if ta.ends_with(':') && tb.starts_with(&ta) {
            return true;
        }
        if tb.ends_with(':') && ta.starts_with(&tb) {
            return true;
        }
    }
    false
}

/// Returns `true` when `candidate` is strictly inside an app-managed default account subfolder
/// (`<desktop_root>/profiles/<id>` or `<desktop_root>/accounts/<id>`) and is not a symlink.
/// External custom directories ALWAYS return `false` so account deletion/forgetting never wipes
/// user-managed folders.
#[must_use]
pub fn can_safely_delete_managed_dir(desktop_root: &Path, candidate: &Path) -> bool {
    if fs::symlink_metadata(candidate).is_ok_and(|m| m.file_type().is_symlink()) {
        return false;
    }
    let norm_cand = normalize_path_for_comparison(candidate);
    let profiles_root = normalize_path_for_comparison(&desktop_root.join(PROFILES_DIR));
    let accounts_root = normalize_path_for_comparison(&desktop_root.join(ACCOUNTS_DIR));
    let in_profiles = norm_cand != profiles_root && norm_cand.starts_with(&profiles_root);
    let in_accounts = norm_cand != accounts_root && norm_cand.starts_with(&accounts_root);
    in_profiles || in_accounts
}

/// Centralized per-account directory resolver indexed by [`OwnerId`].
pub struct AccountDirectoryManager;

impl AccountDirectoryManager {
    /// Returns the configured [`StorageLocation`] for `(owner, server_url)` (defaulting to
    /// [`StorageLocation::Default`] when no custom binding exists).
    #[must_use]
    pub fn configured_location(
        global: &GlobalSyncState,
        owner: &OwnerId,
        server_url: Option<&str>,
    ) -> StorageLocation {
        global
            .storage_binding_for(owner, server_url)
            .map(|b| b.location.clone())
            .unwrap_or(StorageLocation::Default)
    }

    /// Resolves the automatic default directory inside `desktop_root` for `(owner, server_url)`.
    #[must_use]
    pub fn default_fs_dir(
        desktop_root: &Path,
        owner: &OwnerId,
        server_url: Option<&str>,
    ) -> PathBuf {
        match owner {
            OwnerId::LocalProfile(pid) => profile_library_dir(desktop_root, pid),
            OwnerId::CloudUser(uid) => match server_url.filter(|s| !s.trim().is_empty()) {
                Some(url) => resolve_account_library_dir(desktop_root, url, uid),
                None => account_library_dir(desktop_root, uid),
            },
        }
    }

    /// Resolves the effective filesystem directory for `(owner, server_url)` when backed by a
    /// local filesystem path (returns `None` for Android SAF URIs or unresolved bookmarks).
    #[must_use]
    pub fn resolve_fs_dir(
        desktop_root: &Path,
        global: &GlobalSyncState,
        owner: &OwnerId,
        server_url: Option<&str>,
    ) -> Option<PathBuf> {
        match Self::configured_location(global, owner, server_url) {
            StorageLocation::Default => Some(Self::default_fs_dir(desktop_root, owner, server_url)),
            StorageLocation::CustomPath { path } => Some(path),
            StorageLocation::CustomUri { .. } | StorageLocation::SecurityScopedBookmark { .. } => {
                None
            }
        }
    }

    /// Collects all known account identifiers in `global` alongside their configured locations
    /// for same-instance collision checking.
    fn all_known_account_locations(
        desktop_root: &Path,
        global: &GlobalSyncState,
    ) -> Vec<(OwnerId, Option<String>, StorageLocation, Option<PathBuf>)> {
        let mut entries: Vec<(OwnerId, Option<String>, StorageLocation, Option<PathBuf>)> =
            Vec::new();

        for prof in &global.local_profiles {
            let owner = OwnerId::LocalProfile(prof.local_profile_id.clone());
            let loc = Self::configured_location(global, &owner, None);
            let fs_dir = Self::resolve_fs_dir(desktop_root, global, &owner, None);
            entries.push((owner, None, loc, fs_dir));
        }

        for acct in &global.remembered_server_accounts {
            let owner = OwnerId::CloudUser(acct.user_id.clone());
            let url = Some(acct.server_url.clone());
            let loc = Self::configured_location(global, &owner, Some(&acct.server_url));
            let fs_dir = Self::resolve_fs_dir(desktop_root, global, &owner, Some(&acct.server_url));
            entries.push((owner, url, loc, fs_dir));
        }

        for sess in &global.cached_server_sessions {
            let owner = OwnerId::CloudUser(sess.user.user_id.clone());
            let already = entries.iter().any(|(o, u, _, _)| {
                o == &owner
                    && u.as_deref()
                        .is_some_and(|existing| server_urls_equivalent(existing, &sess.server_url))
            });
            if !already {
                let url = Some(sess.server_url.clone());
                let loc = Self::configured_location(global, &owner, Some(&sess.server_url));
                let fs_dir =
                    Self::resolve_fs_dir(desktop_root, global, &owner, Some(&sess.server_url));
                entries.push((owner, url, loc, fs_dir));
            }
        }

        for binding in &global.account_storage_bindings {
            let already = entries.iter().any(|(o, u, _, _)| {
                o == &binding.owner_id
                    && match (u.as_deref(), binding.server_url.as_deref()) {
                        (Some(a), Some(b)) => server_urls_equivalent(a, b),
                        (None, None) => true,
                        _ => false,
                    }
            });
            if !already {
                let fs_dir = match &binding.location {
                    StorageLocation::Default => Some(Self::default_fs_dir(
                        desktop_root,
                        &binding.owner_id,
                        binding.server_url.as_deref(),
                    )),
                    StorageLocation::CustomPath { path } => Some(path.clone()),
                    StorageLocation::CustomUri { .. }
                    | StorageLocation::SecurityScopedBookmark { .. } => None,
                };
                entries.push((
                    binding.owner_id.clone(),
                    binding.server_url.clone(),
                    binding.location.clone(),
                    fs_dir,
                ));
            }
        }

        entries
    }

    fn is_same_account(
        owner_a: &OwnerId,
        server_a: Option<&str>,
        owner_b: &OwnerId,
        server_b: Option<&str>,
    ) -> bool {
        if owner_a != owner_b {
            return false;
        }
        match owner_a {
            OwnerId::LocalProfile(_) => true,
            OwnerId::CloudUser(_) => match (server_a, server_b) {
                (Some(a), Some(b)) => server_urls_equivalent(a, b),
                _ => true,
            },
        }
    }

    /// Validates that `target` is safe to bind to `(owner, server_url)` without overlapping
    /// `desktop_root`, the active account's current folder, or any other account in this instance.
    pub fn validate_target_location(
        desktop_root: &Path,
        global: &GlobalSyncState,
        owner: &OwnerId,
        server_url: Option<&str>,
        target: &StorageLocation,
    ) -> Result<(), StorageError> {
        let current_loc = Self::configured_location(global, owner, server_url);
        let current_fs = Self::resolve_fs_dir(desktop_root, global, owner, server_url);

        match target {
            StorageLocation::Default => {
                if current_loc == StorageLocation::Default {
                    return Err(StorageError::Collision(
                        "This account is already using the default storage location.".to_string(),
                    ));
                }
                let default_dir = Self::default_fs_dir(desktop_root, owner, server_url);
                if let Some(ref cur) = current_fs
                    && paths_overlap(cur, &default_dir)
                {
                    return Err(StorageError::Collision(
                        "The current folder overlaps with the default storage folder.".to_string(),
                    ));
                }
                Ok(())
            }
            StorageLocation::CustomPath { path } => {
                if path.as_os_str().is_empty() {
                    return Err(StorageError::InvalidLocation(
                        "Selected folder path cannot be empty.".to_string(),
                    ));
                }
                if !path.is_absolute() {
                    return Err(StorageError::InvalidLocation(
                        "Please select an absolute folder path.".to_string(),
                    ));
                }
                if path.parent().is_none() {
                    return Err(StorageError::InvalidLocation(
                        "Please select a dedicated subfolder rather than a drive or filesystem root."
                            .to_string(),
                    ));
                }
                if fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink()) {
                    return Err(StorageError::InvalidLocation(
                        "Symbolic link folders are not supported as account storage locations."
                            .to_string(),
                    ));
                }
                if paths_overlap(path, desktop_root) {
                    return Err(StorageError::Collision(
                        "Please choose a folder outside PaperCraft's internal application data directory."
                            .to_string(),
                    ));
                }
                if let Some(ref cur) = current_fs {
                    if normalize_path_for_comparison(path) == normalize_path_for_comparison(cur) {
                        return Err(StorageError::Collision(
                            "This account is already using the selected folder.".to_string(),
                        ));
                    }
                    if paths_overlap(path, cur) {
                        return Err(StorageError::Collision(
                            "The destination folder cannot be inside or contain the current account folder."
                                .to_string(),
                        ));
                    }
                }
                for (other_owner, other_url, _, other_fs) in
                    Self::all_known_account_locations(desktop_root, global)
                {
                    if Self::is_same_account(owner, server_url, &other_owner, other_url.as_deref())
                    {
                        continue;
                    }
                    if let Some(other_dir) = other_fs
                        && paths_overlap(path, &other_dir)
                    {
                        return Err(StorageError::Collision(
                            "Another account in this PaperCraft installation already uses this folder or a nested folder inside it. Please choose a different location."
                                .to_string(),
                        ));
                    }
                }
                Ok(())
            }
            StorageLocation::CustomUri { uri, .. } => {
                let clean = uri.trim();
                if clean.is_empty() {
                    return Err(StorageError::InvalidLocation(
                        "Selected folder URI cannot be empty.".to_string(),
                    ));
                }
                if let StorageLocation::CustomUri { uri: cur_uri, .. } = &current_loc {
                    if normalize_uri_for_comparison(clean) == normalize_uri_for_comparison(cur_uri)
                    {
                        return Err(StorageError::Collision(
                            "This account is already using the selected folder.".to_string(),
                        ));
                    }
                    if uris_overlap(clean, cur_uri) {
                        return Err(StorageError::Collision(
                            "The destination folder cannot overlap with the current account folder."
                                .to_string(),
                        ));
                    }
                }
                for (other_owner, other_url, other_loc, _) in
                    Self::all_known_account_locations(desktop_root, global)
                {
                    if Self::is_same_account(owner, server_url, &other_owner, other_url.as_deref())
                    {
                        continue;
                    }
                    if let StorageLocation::CustomUri { uri: other_uri, .. } = other_loc
                        && uris_overlap(clean, &other_uri)
                    {
                        return Err(StorageError::Collision(
                            "Another account in this PaperCraft installation already uses this folder or a nested folder inside it. Please choose a different location."
                                .to_string(),
                        ));
                    }
                }
                Ok(())
            }
            StorageLocation::SecurityScopedBookmark { bookmark_id, .. } => {
                let clean = bookmark_id.trim();
                if clean.is_empty() {
                    return Err(StorageError::InvalidLocation(
                        "Bookmark identifier cannot be empty.".to_string(),
                    ));
                }
                if let StorageLocation::SecurityScopedBookmark {
                    bookmark_id: cur_id,
                    ..
                } = &current_loc
                    && cur_id.trim() == clean
                {
                    return Err(StorageError::Collision(
                        "This account is already using the selected folder.".to_string(),
                    ));
                }
                for (other_owner, other_url, other_loc, _) in
                    Self::all_known_account_locations(desktop_root, global)
                {
                    if Self::is_same_account(owner, server_url, &other_owner, other_url.as_deref())
                    {
                        continue;
                    }
                    if let StorageLocation::SecurityScopedBookmark {
                        bookmark_id: other_id,
                        ..
                    } = other_loc
                        && other_id.trim() == clean
                    {
                        return Err(StorageError::Collision(
                            "Another account already uses this bookmark folder. Please choose another location."
                                .to_string(),
                        ));
                    }
                }
                Ok(())
            }
        }
    }

    /// Inspects `repo` read-only to detect whether a candidate destination already contains
    /// PaperCraft notebooks, trash, studio preferences, or a sync manifest.
    pub fn inspect_destination(
        repo: &dyn LocalNotebookRepository,
    ) -> Result<DestinationStatus, StorageError> {
        let root_entries = repo.list_entries(RepositoryArea::Root)?;
        let trash_entries = repo.list_entries(RepositoryArea::Trash).unwrap_or_default();

        let mut summary = PopulatedFolderSummary::default();
        for entry in &root_entries {
            if entry.is_dir || entry.is_symlink {
                continue;
            }
            if is_notebook_filename(&entry.name) && entry.stamp.len > 0 {
                summary.notebook_count = summary.notebook_count.saturating_add(1);
                if entry.stamp.len <= MAX_INSPECT_NOTEBOOK_BYTES
                    && let Ok(bytes) = repo.read_bytes(RepositoryArea::Root, &entry.name)
                {
                    if crate::crypto::is_pce1_envelope(&bytes) {
                        summary.encrypted_notebook_count =
                            summary.encrypted_notebook_count.saturating_add(1);
                        if summary.sample_titles.len() < MAX_INSPECT_SAMPLE_TITLES {
                            summary.sample_titles.push("Encrypted notebook".to_string());
                        }
                    } else if summary.sample_titles.len() < MAX_INSPECT_SAMPLE_TITLES
                        && let Ok(doc) = load_document_bytes(&bytes)
                    {
                        let title = doc.title.trim();
                        let label = if title.is_empty() {
                            entry.name.clone()
                        } else {
                            title.to_string()
                        };
                        summary.sample_titles.push(label);
                    }
                }
            } else if entry.name.eq_ignore_ascii_case(STUDIO_PREFS_FILENAME) {
                summary.has_prefs = true;
            } else if entry.name.eq_ignore_ascii_case(SYNC_MANIFEST_FILE) {
                summary.has_manifest = true;
                if let Ok(bytes) = repo.read_bytes(RepositoryArea::Root, &entry.name)
                    && let Ok(manifest) = serde_json::from_slice::<SyncManifest>(&bytes)
                {
                    summary.manifest_owner = manifest.owner_id;
                    summary.manifest_server_url = manifest.server_url.and_then(|u| {
                        normalize_server_url(&u).ok().or_else(|| {
                            let t = u.trim().to_string();
                            (!t.is_empty()).then_some(t)
                        })
                    });
                }
            }
        }
        for entry in &trash_entries {
            if !entry.is_dir
                && !entry.is_symlink
                && is_notebook_filename(&entry.name)
                && entry.stamp.len > 0
            {
                summary.trash_count = summary.trash_count.saturating_add(1);
            }
        }

        if summary.has_existing_data() {
            Ok(DestinationStatus::Populated(summary))
        } else {
            Ok(DestinationStatus::Empty)
        }
    }

    /// Returns the canonical default directory path for a cloud account when migrating a local
    /// default folder during local-to-server conversion.
    #[must_use]
    pub fn default_cloud_dir_for_conversion(
        desktop_root: &Path,
        server_url: &str,
        user_id: &str,
    ) -> PathBuf {
        let norm = normalize_server_url(server_url).unwrap_or_else(|_| server_url.trim().into());
        let resolved = resolve_account_library_dir(desktop_root, &norm, user_id);
        if resolved.exists() {
            resolved
        } else {
            account_library_dir_for_server(desktop_root, &norm, user_id)
        }
    }
}

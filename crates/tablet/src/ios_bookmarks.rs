//! Pure safe iOS/iPadOS security-scoped folder bookmark adapter and RAII access guard.
//!
//! Coordinates opaque platform bookmark identifiers persisted outside the chosen folder
//! with deterministic `startAccessingSecurityScopedResource` / `stopAccessingSecurityScopedResource`
//! lifetime tracking across app restarts and stale bookmark refreshes.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Opaque bookmark data and resolved filesystem location returned by an iOS/iPadOS host bridge.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedSecurityScopedFolder {
    pub path: PathBuf,
    pub display_label: String,
    pub is_stale: bool,
    pub refreshed_bookmark_data: Option<Vec<u8>>,
}

/// Platform host callback contract for resolving and activating iOS/iPadOS security-scoped URLs.
pub trait SecurityScopedBookmarkHost: Send + Sync {
    fn resolve_and_start_access(
        &self,
        bookmark_data: &[u8],
    ) -> Result<ResolvedSecurityScopedFolder, String>;
    fn stop_access(&self, path: &Path);
}

/// Metadata persisted in app-private storage (never inside the user-selected folder).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredBookmarkRecord {
    pub bookmark_id: String,
    pub display_label: String,
    pub bookmark_data: Vec<u8>,
}

/// Reference-counted RAII guard that deterministically releases security-scoped resource access
/// when the last handle for a bookmark is dropped.
pub struct SecurityScopedAccessGuard {
    manager: Arc<SecurityScopedBookmarkManager>,
    bookmark_id: String,
    path: PathBuf,
}

impl SecurityScopedAccessGuard {
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    #[must_use]
    pub fn bookmark_id(&self) -> &str {
        &self.bookmark_id
    }
}

impl Drop for SecurityScopedAccessGuard {
    fn drop(&mut self) {
        self.manager.release_access(&self.bookmark_id, &self.path);
    }
}

impl std::fmt::Debug for SecurityScopedAccessGuard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SecurityScopedAccessGuard")
            .field("bookmark_id", &self.bookmark_id)
            .field("path", &self.path)
            .finish()
    }
}

#[derive(Default)]
struct BookmarkManagerState {
    records: HashMap<String, StoredBookmarkRecord>,
    active_leases: HashMap<String, (PathBuf, usize)>,
}

/// Thread-safe manager tracking security-scoped folder bookmarks, stale bookmark refreshes,
/// and reference-counted active resource leases.
pub struct SecurityScopedBookmarkManager {
    host: Arc<dyn SecurityScopedBookmarkHost>,
    state: Mutex<BookmarkManagerState>,
}

impl SecurityScopedBookmarkManager {
    #[must_use]
    pub fn new(host: Arc<dyn SecurityScopedBookmarkHost>) -> Arc<Self> {
        Arc::new(Self {
            host,
            state: Mutex::new(BookmarkManagerState::default()),
        })
    }

    /// Registers or replaces a persisted bookmark record keyed by `bookmark_id`.
    pub fn register_bookmark(&self, record: StoredBookmarkRecord) -> Result<(), String> {
        let id = record.bookmark_id.trim();
        if id.is_empty() || record.bookmark_data.is_empty() {
            return Err("Bookmark identifier and data must not be empty.".to_string());
        }
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.records.insert(
            id.to_string(),
            StoredBookmarkRecord {
                bookmark_id: id.to_string(),
                display_label: record.display_label.trim().to_string(),
                bookmark_data: record.bookmark_data,
            },
        );
        Ok(())
    }

    /// Removes a stored bookmark record once no account references it.
    pub fn remove_bookmark(&self, bookmark_id: &str) -> Option<StoredBookmarkRecord> {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.records.remove(bookmark_id.trim())
    }

    /// Returns a snapshot of the stored bookmark record, including any refreshed bookmark bytes.
    #[must_use]
    pub fn bookmark(&self, bookmark_id: &str) -> Option<StoredBookmarkRecord> {
        let guard = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.records.get(bookmark_id.trim()).cloned()
    }

    /// Resolves `bookmark_id`, starts security-scoped access (reference-counted), automatically
    /// refreshes stale bookmark bytes when provided by the host, and returns an RAII lease guard.
    pub fn acquire_access(
        self: &Arc<Self>,
        bookmark_id: &str,
    ) -> Result<SecurityScopedAccessGuard, String> {
        let clean_id = bookmark_id.trim();
        let bookmark_data = {
            let mut guard = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some((path, count)) = guard.active_leases.get_mut(clean_id) {
                *count = count.saturating_add(1);
                return Ok(SecurityScopedAccessGuard {
                    manager: Arc::clone(self),
                    bookmark_id: clean_id.to_string(),
                    path: path.clone(),
                });
            }
            guard
                .records
                .get(clean_id)
                .map(|r| r.bookmark_data.clone())
                .ok_or_else(|| format!("Unknown folder bookmark `{clean_id}`."))?
        };

        let resolved = self.host.resolve_and_start_access(&bookmark_data)?;
        if resolved.path.as_os_str().is_empty() {
            return Err("Resolved security-scoped folder path was empty.".to_string());
        }

        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if resolved.is_stale
            && let Some(refreshed) = resolved.refreshed_bookmark_data
            && !refreshed.is_empty()
            && let Some(rec) = guard.records.get_mut(clean_id)
        {
            rec.bookmark_data = refreshed;
            if !resolved.display_label.trim().is_empty() {
                rec.display_label = resolved.display_label.trim().to_string();
            }
        }
        let entry = guard
            .active_leases
            .entry(clean_id.to_string())
            .or_insert_with(|| (resolved.path.clone(), 0));
        if entry.1 > 0 {
            // Another thread acquired access concurrently; balance the duplicate start call.
            self.host.stop_access(&resolved.path);
        }
        entry.1 = entry.1.saturating_add(1);
        let active_path = entry.0.clone();
        Ok(SecurityScopedAccessGuard {
            manager: Arc::clone(self),
            bookmark_id: clean_id.to_string(),
            path: active_path,
        })
    }

    fn release_access(&self, bookmark_id: &str, expected_path: &Path) {
        let stop_path = {
            let mut guard = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            match guard.active_leases.get_mut(bookmark_id) {
                Some((_, count)) if *count > 1 => {
                    *count -= 1;
                    None
                }
                Some(_) => guard
                    .active_leases
                    .remove(bookmark_id)
                    .map(|(p, _)| p)
                    .or_else(|| Some(expected_path.to_path_buf())),
                None => None,
            }
        };
        if let Some(path) = stop_path {
            self.host.stop_access(&path);
        }
    }

    /// Returns the number of active access leases for `bookmark_id`.
    #[must_use]
    pub fn active_lease_count(&self, bookmark_id: &str) -> usize {
        let guard = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard
            .active_leases
            .get(bookmark_id.trim())
            .map_or(0, |(_, c)| *c)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct MockBookmarkHost {
        starts: AtomicUsize,
        stops: AtomicUsize,
        stale: bool,
    }

    impl SecurityScopedBookmarkHost for MockBookmarkHost {
        fn resolve_and_start_access(
            &self,
            bookmark_data: &[u8],
        ) -> Result<ResolvedSecurityScopedFolder, String> {
            self.starts.fetch_add(1, Ordering::SeqCst);
            let label = String::from_utf8_lossy(bookmark_data).into_owned();
            Ok(ResolvedSecurityScopedFolder {
                path: PathBuf::from(format!("/var/mobile/Containers/Shared/{label}")),
                display_label: format!("Shared ({label})"),
                is_stale: self.stale,
                refreshed_bookmark_data: self.stale.then(|| b"refreshed-v2".to_vec()),
            })
        }

        fn stop_access(&self, _path: &Path) {
            self.stops.fetch_add(1, Ordering::SeqCst);
        }
    }

    #[test]
    fn security_scoped_bookmark_refreshes_stale_data_and_releases_on_last_drop() {
        let host = Arc::new(MockBookmarkHost {
            starts: AtomicUsize::new(0),
            stops: AtomicUsize::new(0),
            stale: true,
        });
        let mgr = SecurityScopedBookmarkManager::new(Arc::clone(&host) as _);
        mgr.register_bookmark(StoredBookmarkRecord {
            bookmark_id: "bm-1".to_string(),
            display_label: "Notes".to_string(),
            bookmark_data: b"token-v1".to_vec(),
        })
        .unwrap();

        let lease1 = mgr.acquire_access("bm-1").unwrap();
        assert_eq!(host.starts.load(Ordering::SeqCst), 1);
        assert_eq!(mgr.active_lease_count("bm-1"), 1);
        assert_eq!(
            mgr.bookmark("bm-1").unwrap().bookmark_data,
            b"refreshed-v2".to_vec()
        );

        let lease2 = mgr.acquire_access("bm-1").unwrap();
        assert_eq!(host.starts.load(Ordering::SeqCst), 1);
        assert_eq!(mgr.active_lease_count("bm-1"), 2);
        assert_eq!(lease1.path(), lease2.path());

        drop(lease1);
        assert_eq!(host.stops.load(Ordering::SeqCst), 0);
        assert_eq!(mgr.active_lease_count("bm-1"), 1);

        drop(lease2);
        assert_eq!(host.stops.load(Ordering::SeqCst), 1);
        assert_eq!(mgr.active_lease_count("bm-1"), 0);
    }

    #[test]
    fn rejects_empty_or_unknown_bookmarks_cleanly() {
        let host = Arc::new(MockBookmarkHost {
            starts: AtomicUsize::new(0),
            stops: AtomicUsize::new(0),
            stale: false,
        });
        let mgr = SecurityScopedBookmarkManager::new(host);
        assert!(
            mgr.register_bookmark(StoredBookmarkRecord {
                bookmark_id: "   ".to_string(),
                display_label: String::new(),
                bookmark_data: vec![1],
            })
            .is_err()
        );
        assert!(mgr.acquire_access("missing").is_err());
    }
}

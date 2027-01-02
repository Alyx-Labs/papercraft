//! Detached binary document serialization, SHA-256 blob deduplication, and
//! incremental Web storage deltas for IndexedDB persistence.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Weak};

use papercraft_doc::{
    CustomNotebookCover, CustomPaperTemplate, CustomTemplateKind, Document, EmbeddedCoverImage,
    EmbeddedImageTemplate, EmbeddedPdf, PdfPageBackdrop, UiTheme, UserStudioConfig,
    sanitize_notebook_id, sanitize_notebook_title,
};
use papercraft_format::{load_document_bytes, save_document_bytes_fast};
use papercraft_sync::{
    ActiveAccountSession, ActiveWorkspaceTarget, DocumentMergeBase, GlobalSyncState, LocalProfile,
    MergeDecision, NotebookSyncMeta, OwnerId, RememberedServerAccount, SyncManifest,
    compute_document_page_elements, merge_documents_three_way, strip_conflict_copy_suffix,
};
use papercraft_sync_protocol::{
    canonical_document_hash, canonical_document_page_hashes, now_unix_ms,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::library::TrashedNotebook;
use crate::sync_state::{
    CachedLibraryBundle, CachedTrashEntry, WebWorkspaceCache, cloud_account_cache_key,
    ensure_default_profile_in_global, merge_studio_prefs, migrate_web_cache_if_needed,
    sanitize_global_state,
};
use crate::{MAX_NOTEBOOKS, Session};

pub const DETACHED_DOC_MAGIC: &[u8; 4] = b"PCDB";
pub const DETACHED_DOC_VERSION: u16 = 1;
pub const WEB_STORAGE_SCHEMA_VERSION: u32 = 1;
const MAX_DETACHED_META_BYTES: usize = 8 * 1024 * 1024;
const MAX_HASH_CACHE_ENTRIES: usize = 512;

/// Pair of `(sha256_hex, raw_bytes)` ready to be stored in the IndexedDB `blobs` store.
pub type PendingBlob = (String, Arc<Vec<u8>>);

/// Returns the IndexedDB workspace key for a local profile.
#[must_use]
pub fn local_workspace_key(profile_id: &str) -> String {
    format!("local:{profile_id}")
}

/// Returns the IndexedDB workspace key for a cached cloud account.
#[must_use]
pub fn cloud_workspace_key(server_url: &str, user_id: &str) -> String {
    format!("cloud:{}", cloud_account_cache_key(server_url, user_id))
}

/// Returns the composite IndexedDB key for a notebook or trashed item in a workspace.
#[must_use]
pub fn scoped_item_key(workspace_key: &str, item_id: &str) -> String {
    format!("{workspace_key}::{item_id}")
}

/// Splits a composite IndexedDB key (`"<workspace_key>::<item_id>"`) using the rightmost
/// `"::"` delimiter so workspace keys containing IPv6 server URLs (e.g. `[::1]`) parse intact.
#[must_use]
pub fn split_scoped_item_key(scoped: &str) -> Option<(&str, &str)> {
    let (ws_key, item_id) = scoped.rsplit_once("::")?;
    if ws_key.is_empty() || item_id.is_empty() {
        return None;
    }
    Some((ws_key, item_id))
}

/// Sanitizes a trash entry ID to `[A-Za-z0-9_-]` so composite IDB keys never contain `"::"`.
#[must_use]
pub fn sanitize_trash_id(raw: &str) -> String {
    sanitize_notebook_id(raw)
}

/// Returns inclusive lower and upper key bounds covering all items under `workspace_key`.
#[must_use]
pub fn workspace_key_prefix_bounds(workspace_key: &str) -> (String, String) {
    (
        format!("{workspace_key}::"),
        format!("{workspace_key}::\u{10FFFF}"),
    )
}

/// Computes the lowercase hex SHA-256 digest of `bytes`.
#[must_use]
pub fn sha256_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push(char::from(HEX[usize::from(byte >> 4)]));
        out.push(char::from(HEX[usize::from(byte & 0x0F)]));
    }
    out
}

/// O(1) pointer-keyed cache of SHA-256 digests for `Arc<Vec<u8>>` payloads.
#[derive(Clone, Debug, Default)]
pub struct BlobHashCache {
    entries: HashMap<usize, (Weak<Vec<u8>>, String)>,
}

impl BlobHashCache {
    /// Returns the SHA-256 hex digest of `bytes`, reusing a cached digest when the same `Arc`
    /// allocation is still alive.
    pub fn hash_arc(&mut self, bytes: &Arc<Vec<u8>>) -> String {
        let ptr = Arc::as_ptr(bytes) as usize;
        if let Some((weak, hash)) = self.entries.get(&ptr)
            && weak
                .upgrade()
                .is_some_and(|existing| Arc::ptr_eq(&existing, bytes))
        {
            return hash.clone();
        }
        let hash = sha256_hex(bytes.as_slice());
        if self.entries.len() > MAX_HASH_CACHE_ENTRIES {
            self.entries.retain(|_, (weak, _)| weak.strong_count() > 0);
        }
        self.entries
            .insert(ptr, (Arc::downgrade(bytes), hash.clone()));
        hash
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct DetachedNamedBlob {
    name: String,
    hash: String,
}

fn is_false(value: &bool) -> bool {
    !*value
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct DetachedPageImageBlob {
    page_idx: usize,
    image_idx: usize,
    hash: String,
    #[serde(default, skip_serializing_if = "is_false")]
    is_svg: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct DetachedDocBlobTable {
    #[serde(default)]
    pdf_documents: Vec<DetachedNamedBlob>,
    #[serde(default)]
    page_pdf_backdrops: Vec<(usize, PdfPageBackdrop)>,
    #[serde(default)]
    image_templates: Vec<DetachedNamedBlob>,
    #[serde(default)]
    page_image_backdrops: Vec<(usize, usize)>,
    #[serde(default)]
    page_image_blobs: Vec<DetachedPageImageBlob>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    custom_cover_blob: Option<DetachedCustomCoverMeta>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct DetachedCustomCoverMeta {
    #[serde(default)]
    id: String,
    name: String,
    #[serde(default)]
    width: u32,
    #[serde(default)]
    height: u32,
    hash: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct DetachedTrashMeta {
    trash_id: String,
    deleted_at_ms: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct DetachedCustomTemplateMeta {
    id: String,
    name: String,
    kind: CustomTemplateKind,
    width: u32,
    height: u32,
    #[serde(default)]
    pdf_page_index: usize,
    hash: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct DetachedElementImageBlob {
    element_idx: usize,
    image_idx: usize,
    hash: String,
    #[serde(default, skip_serializing_if = "is_false")]
    is_svg: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct DetachedWorkspaceRecord {
    version: u32,
    #[serde(default)]
    active_notebook: usize,
    #[serde(default)]
    notebook_ids: Vec<String>,
    #[serde(default)]
    trash_entries: Vec<DetachedTrashMeta>,
    #[serde(default)]
    prefs: UserStudioConfig,
    #[serde(default)]
    custom_template_blobs: Vec<DetachedCustomTemplateMeta>,
    #[serde(default)]
    custom_cover_blobs: Vec<DetachedCustomCoverMeta>,
    #[serde(default)]
    saved_element_image_blobs: Vec<DetachedElementImageBlob>,
    #[serde(default)]
    manifest: SyncManifest,
    #[serde(default)]
    slot_ids: Vec<String>,
    #[serde(default)]
    slot_dirty_hash: Vec<bool>,
    #[serde(default)]
    slot_placeholder_blank: Vec<bool>,
    #[serde(default)]
    prefs_dirty_pending: bool,
    #[serde(default)]
    last_dirty_at_ms: Option<i64>,
}

/// In-memory hydrated metadata snapshot for a single workspace (without notebook payloads).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WebWorkspaceMetaSnapshot {
    pub active_notebook: usize,
    pub notebook_ids: Vec<String>,
    pub trash_entries: Vec<(String, i64)>,
    pub prefs: UserStudioConfig,
    pub manifest: SyncManifest,
    pub slot_ids: Vec<String>,
    pub slot_dirty_hash: Vec<bool>,
    pub slot_placeholder_blank: Vec<bool>,
    pub prefs_dirty_pending: bool,
    pub last_dirty_at_ms: Option<i64>,
}

/// One fully hydrated workspace restored from IndexedDB or legacy `localStorage` migration.
#[derive(Clone, Debug)]
pub struct WebStorageLoadedWorkspace {
    pub workspace_key: String,
    pub meta: WebWorkspaceMetaSnapshot,
    pub notebooks: HashMap<String, Document>,
    pub trash: HashMap<String, (i64, Document)>,
}

/// Full hydrated browser state passed into [`Session::open_web_storage`].
#[derive(Clone, Debug)]
pub struct WebStorageLoadedState {
    pub global: GlobalSyncState,
    pub workspaces: Vec<WebStorageLoadedWorkspace>,
    pub revisions: StorageRevisionRegistry,
}

/// Granular incremental batch of IndexedDB writes and deletions emitted by [`Session`].
#[derive(Clone, Debug, Default)]
pub struct WebStorageDelta {
    pub global: Option<GlobalSyncState>,
    pub put_workspaces: HashMap<String, WebWorkspaceMetaSnapshot>,
    pub delete_workspaces: HashSet<String>,
    pub put_notebooks: HashMap<(String, String), Arc<Document>>,
    pub delete_notebooks: HashSet<(String, String)>,
    pub put_trash: HashMap<(String, String), (i64, Arc<Document>)>,
    pub delete_trash: HashSet<(String, String)>,
    /// Pre-edit per-notebook merge bases used to reconcile concurrent commits across browser tabs.
    pub notebook_bases: HashMap<(String, String), DocumentMergeBase>,
    /// Per-notebook `slot_edit_gen` snapshot captured when this delta was created.
    pub notebook_edit_gens: HashMap<(String, String), u64>,
    /// Per-notebook IndexedDB revision known to the session when this delta was created.
    pub notebook_base_revs: HashMap<(String, String), u64>,
    /// Per-workspace IndexedDB `meta_rev` known to the session when this delta was created.
    pub workspace_base_revs: HashMap<String, u64>,
    /// IndexedDB `global_rev` known to the session when this delta was created.
    pub global_base_rev: Option<u64>,
    pub theme_hint: Option<UiTheme>,
    pub urgent: bool,
}

impl WebStorageDelta {
    /// Returns `true` when this delta carries no mutations.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.global.is_none()
            && self.put_workspaces.is_empty()
            && self.delete_workspaces.is_empty()
            && self.put_notebooks.is_empty()
            && self.delete_notebooks.is_empty()
            && self.put_trash.is_empty()
            && self.delete_trash.is_empty()
            && self.theme_hint.is_none()
    }

    /// Returns `true` when this delta removes any workspace, notebook, or trashed item.
    #[must_use]
    pub fn has_deletions(&self) -> bool {
        !self.delete_workspaces.is_empty()
            || !self.delete_notebooks.is_empty()
            || !self.delete_trash.is_empty()
    }

    /// Coalesces `newer` onto `self`, ensuring deletions cancel superseded puts and preserving the
    /// oldest pre-edit merge base for concurrent cross-tab 3-way merges.
    pub fn merge(&mut self, newer: Self) {
        if let Some(global) = newer.global {
            self.global = Some(global);
            if let Some(rev) = newer.global_base_rev {
                self.global_base_rev = Some(self.global_base_rev.map_or(rev, |prev| prev.max(rev)));
            }
        }
        for ws_key in newer.delete_workspaces {
            self.put_workspaces.remove(&ws_key);
            self.workspace_base_revs.remove(&ws_key);
            self.put_notebooks.retain(|(ws, _), _| ws != &ws_key);
            self.delete_notebooks.retain(|(ws, _)| ws != &ws_key);
            self.notebook_bases.retain(|(ws, _), _| ws != &ws_key);
            self.notebook_edit_gens.retain(|(ws, _), _| ws != &ws_key);
            self.notebook_base_revs.retain(|(ws, _), _| ws != &ws_key);
            self.put_trash.retain(|(ws, _), _| ws != &ws_key);
            self.delete_trash.retain(|(ws, _)| ws != &ws_key);
            self.delete_workspaces.insert(ws_key);
        }
        for (ws_key, meta) in newer.put_workspaces {
            self.delete_workspaces.remove(&ws_key);
            self.put_workspaces.insert(ws_key.clone(), meta);
            if let Some(&rev) = newer.workspace_base_revs.get(&ws_key) {
                let cur = self.workspace_base_revs.get(&ws_key).copied().unwrap_or(0);
                self.workspace_base_revs.insert(ws_key, cur.max(rev));
            }
        }
        for key in newer.delete_notebooks {
            self.put_notebooks.remove(&key);
            self.notebook_bases.remove(&key);
            self.notebook_edit_gens.remove(&key);
            self.notebook_base_revs.remove(&key);
            self.delete_notebooks.insert(key);
        }
        let mut prev_nb_revs: HashMap<(String, String), u64> = HashMap::new();
        for (key, doc) in newer.put_notebooks {
            self.delete_notebooks.remove(&key);
            self.put_notebooks.insert(key.clone(), doc);
            if let Some(&prev) = self.notebook_base_revs.get(&key) {
                prev_nb_revs.insert(key.clone(), prev);
            }
            if let Some(&edit_gen) = newer.notebook_edit_gens.get(&key) {
                self.notebook_edit_gens.insert(key.clone(), edit_gen);
            }
            if let Some(&rev) = newer.notebook_base_revs.get(&key) {
                let cur = self.notebook_base_revs.get(&key).copied().unwrap_or(0);
                self.notebook_base_revs.insert(key, cur.max(rev));
            }
        }
        for (key, base) in newer.notebook_bases {
            if !self.delete_notebooks.contains(&key) && !self.delete_workspaces.contains(&key.0) {
                let prev_rev = prev_nb_revs.get(&key).copied().unwrap_or(0);
                let newer_rev = newer.notebook_base_revs.get(&key).copied().unwrap_or(0);
                if newer_rev > prev_rev {
                    self.notebook_bases.insert(key, base);
                } else {
                    self.notebook_bases.entry(key).or_insert(base);
                }
            }
        }
        for key in newer.delete_trash {
            self.put_trash.remove(&key);
            self.delete_trash.insert(key);
        }
        for (key, entry) in newer.put_trash {
            self.delete_trash.remove(&key);
            self.put_trash.insert(key, entry);
        }
        if let Some(theme) = newer.theme_hint {
            self.theme_hint = Some(theme);
        }
        self.urgent |= newer.urgent;
    }

    /// Removes queued `put_*` entries in `self` that are superseded by deletions in `newer`.
    /// Returns `true` if any `put_*` entry was cancelled.
    pub fn cancel_superseded_by_deletions(&mut self, newer: &Self) -> bool {
        let mut removed = false;
        for ws_key in &newer.delete_workspaces {
            removed |= self.put_workspaces.remove(ws_key).is_some();
            self.workspace_base_revs.remove(ws_key);
            let before_nb = self.put_notebooks.len();
            self.put_notebooks.retain(|(ws, _), _| ws != ws_key);
            removed |= self.put_notebooks.len() != before_nb;
            self.notebook_bases.retain(|(ws, _), _| ws != ws_key);
            self.notebook_edit_gens.retain(|(ws, _), _| ws != ws_key);
            self.notebook_base_revs.retain(|(ws, _), _| ws != ws_key);
            let before_trash = self.put_trash.len();
            self.put_trash.retain(|(ws, _), _| ws != ws_key);
            removed |= self.put_trash.len() != before_trash;
        }
        for key in &newer.delete_notebooks {
            removed |= self.put_notebooks.remove(key).is_some();
            self.notebook_bases.remove(key);
            self.notebook_edit_gens.remove(key);
            self.notebook_base_revs.remove(key);
        }
        for key in &newer.delete_trash {
            removed |= self.put_trash.remove(key).is_some();
        }
        removed
    }

    /// Extracts only deletion sets from `self` into an urgent deletion-only delta, leaving any
    /// remaining puts and metadata intact in `self`.
    pub fn take_deletions_only(&mut self) -> Option<Self> {
        if !self.has_deletions() {
            return None;
        }
        Some(Self {
            delete_workspaces: std::mem::take(&mut self.delete_workspaces),
            delete_notebooks: std::mem::take(&mut self.delete_notebooks),
            delete_trash: std::mem::take(&mut self.delete_trash),
            urgent: true,
            ..Default::default()
        })
    }
}

/// Per-notebook commit receipt emitted after IndexedDB commits a [`WebStorageDelta`].
#[derive(Clone, Debug)]
pub struct CommittedNotebookAck {
    pub edit_gen: u64,
    pub base: DocumentMergeBase,
    pub pre_commit_base_rev: u64,
    pub echoed_in_patch: bool,
}

/// Receipt emitted by the storage backend once a [`WebStorageDelta`] has been durably committed.
#[derive(Clone, Debug, Default)]
pub struct WebStorageCommitAck {
    pub revisions: StorageRevisionRegistry,
    pub committed_notebooks: HashMap<(String, String), CommittedNotebookAck>,
    pub deleted_notebooks: HashSet<(String, String)>,
    pub echoed_global: bool,
    pub echoed_workspaces: HashSet<String>,
}

/// Monotonic revision counters for a single IndexedDB workspace (`meta`, `trash`, and per-notebook).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceRevisionEntry {
    #[serde(default)]
    pub meta_rev: u64,
    #[serde(default)]
    pub trash_rev: u64,
    #[serde(default)]
    pub notebooks: HashMap<String, u64>,
}

/// Persisted IndexedDB revision registry (`meta/"revisions"`) used to detect and selectively
/// reload cross-tab changes without re-reading unchanged payloads.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorageRevisionRegistry {
    #[serde(default)]
    pub global_rev: u64,
    #[serde(default)]
    pub blobs_gc_gen: u64,
    #[serde(default)]
    pub workspaces: HashMap<String, WorkspaceRevisionEntry>,
}

/// Invalidates or refreshes `known_blobs` whenever IndexedDB's `blobs_gc_gen` has advanced
/// beyond the local tab's `known_blobs_gc_gen` so re-referenced blobs are never skipped.
pub fn reconcile_known_blobs_for_gc_gen(
    known_blobs: &mut HashSet<String>,
    known_blobs_gc_gen: &mut u64,
    idb_blobs_gc_gen: u64,
    live_idb_blob_keys: Option<HashSet<String>>,
) -> bool {
    if idb_blobs_gc_gen > *known_blobs_gc_gen {
        *known_blobs = live_idb_blob_keys.unwrap_or_default();
        *known_blobs_gc_gen = idb_blobs_gc_gen;
        return true;
    }
    false
}

impl StorageRevisionRegistry {
    /// Returns the revision counters tracked for `ws_key`, if any.
    #[must_use]
    pub fn workspace_rev(&self, ws_key: &str) -> Option<&WorkspaceRevisionEntry> {
        self.workspaces.get(ws_key)
    }

    /// Returns the revision counter for `(ws_key, nb_id)`, or `0` if absent.
    #[must_use]
    pub fn notebook_rev(&self, ws_key: &str, nb_id: &str) -> u64 {
        self.workspaces
            .get(ws_key)
            .and_then(|w| w.notebooks.get(nb_id))
            .copied()
            .unwrap_or(0)
    }

    /// Returns the workspace metadata revision counter for `ws_key`, or `0` if absent.
    #[must_use]
    pub fn workspace_meta_rev(&self, ws_key: &str) -> u64 {
        self.workspaces.get(ws_key).map_or(0, |w| w.meta_rev)
    }

    /// Monotonically advances revision counters in `self` to at least the values in `other`.
    pub fn merge_max(&mut self, other: &Self) {
        self.global_rev = self.global_rev.max(other.global_rev);
        self.blobs_gc_gen = self.blobs_gc_gen.max(other.blobs_gc_gen);
        for (ws_key, other_ws) in &other.workspaces {
            let target = self.workspaces.entry(ws_key.clone()).or_default();
            target.meta_rev = target.meta_rev.max(other_ws.meta_rev);
            target.trash_rev = target.trash_rev.max(other_ws.trash_rev);
            for (nb_id, rev) in &other_ws.notebooks {
                let cur = target.notebooks.get(nb_id).copied().unwrap_or(0);
                target.notebooks.insert(nb_id.clone(), cur.max(*rev));
            }
        }
    }

    /// Advances counters in `self` to reflect every mutation contained in `delta`.
    pub fn apply_delta_bumps(&mut self, delta: &WebStorageDelta) {
        if delta.global.is_some() {
            self.global_rev = self.global_rev.saturating_add(1).max(1);
        }
        for ws_key in &delta.delete_workspaces {
            self.workspaces.remove(ws_key);
        }
        for ws_key in delta.put_workspaces.keys() {
            let entry = self.workspaces.entry(ws_key.clone()).or_default();
            entry.meta_rev = entry.meta_rev.saturating_add(1).max(1);
        }
        for (ws_key, nb_id) in &delta.delete_notebooks {
            if !delta.delete_workspaces.contains(ws_key) {
                let entry = self.workspaces.entry(ws_key.clone()).or_default();
                entry.notebooks.remove(nb_id);
                entry.meta_rev = entry.meta_rev.saturating_add(1).max(1);
            }
        }
        for (ws_key, nb_id) in delta.put_notebooks.keys() {
            let entry = self.workspaces.entry(ws_key.clone()).or_default();
            let next = entry
                .notebooks
                .get(nb_id)
                .copied()
                .unwrap_or(0)
                .saturating_add(1)
                .max(1);
            entry.notebooks.insert(nb_id.clone(), next);
        }
        for (ws_key, _) in &delta.delete_trash {
            if !delta.delete_workspaces.contains(ws_key) {
                let entry = self.workspaces.entry(ws_key.clone()).or_default();
                entry.trash_rev = entry.trash_rev.saturating_add(1).max(1);
            }
        }
        for (ws_key, _) in delta.put_trash.keys() {
            let entry = self.workspaces.entry(ws_key.clone()).or_default();
            entry.trash_rev = entry.trash_rev.saturating_add(1).max(1);
        }
    }
}

#[derive(Clone, Debug)]
struct SelfCommittedScalar {
    min_base_rev: u64,
    committed_rev: u64,
    had_reconcile: bool,
}

#[derive(Clone, Debug)]
struct SelfCommittedNotebook {
    min_base_rev: u64,
    committed_rev: u64,
    pre_reconcile_base: DocumentMergeBase,
    had_reconcile: bool,
}

fn resolve_scalar_base_rev(entry: Option<&SelfCommittedScalar>, delta_base_rev: u64) -> u64 {
    if let Some(committed) = entry
        && !committed.had_reconcile
        && delta_base_rev >= committed.min_base_rev
        && delta_base_rev < committed.committed_rev
    {
        return committed.committed_rev;
    }
    delta_base_rev
}

fn chained_min_base_rev(prev: Option<(u64, u64)>, orig_base_rev: u64) -> u64 {
    prev.filter(|&(min_base, committed)| orig_base_rev >= min_base && orig_base_rev < committed)
        .map_or(orig_base_rev, |(min_base, _)| min_base)
}

/// Runtime tracker of uninterrupted IndexedDB commits made by the current browser tab so queued
/// or follow-up deltas never falsely reconcile against this tab's own prior commits before
/// `CommitAck` is drained back into [`Session`].
#[derive(Clone, Debug, Default)]
pub struct WebSelfCommitTracker {
    global: Option<SelfCommittedScalar>,
    workspace_meta: HashMap<String, SelfCommittedScalar>,
    notebooks: HashMap<(String, String), SelfCommittedNotebook>,
}

impl WebSelfCommitTracker {
    /// Returns the effective IndexedDB `global_rev` base for a delta whose captured base revision
    /// is `delta_base_rev`.
    #[must_use]
    pub fn resolve_global_base_rev(&self, delta_base_rev: u64) -> u64 {
        resolve_scalar_base_rev(self.global.as_ref(), delta_base_rev)
    }

    /// Returns the effective IndexedDB workspace `meta_rev` base for `ws_key`.
    #[must_use]
    pub fn resolve_workspace_meta_base_rev(&self, ws_key: &str, delta_base_rev: u64) -> u64 {
        resolve_scalar_base_rev(self.workspace_meta.get(ws_key), delta_base_rev)
    }

    /// Resolves `(effective_base_rev, effective_merge_base)` for `(ws_key, nb_id)`, folding
    /// uninterrupted self-commits into the comparison base while preserving any pre-reconcile
    /// snapshot for follow-up deltas created before `CommitAck` arrived.
    #[must_use]
    pub fn resolve_notebook_base<'a>(
        &'a self,
        ws_key: &str,
        nb_id: &str,
        delta_base_rev: u64,
        delta_base: Option<&'a DocumentMergeBase>,
    ) -> (u64, Option<&'a DocumentMergeBase>) {
        let entry = self
            .notebooks
            .iter()
            .find(|((ws, id), _)| ws == ws_key && id == nb_id)
            .map(|(_, committed)| committed);
        if let Some(committed) = entry
            && delta_base_rev >= committed.min_base_rev
            && delta_base_rev < committed.committed_rev
        {
            if !committed.had_reconcile {
                return (committed.committed_rev, Some(&committed.pre_reconcile_base));
            }
            return (delta_base_rev, Some(&committed.pre_reconcile_base));
        }
        (delta_base_rev, delta_base)
    }

    /// Records a durable commit of `delta` at `committed_revs` (with optional reconcile receipt
    /// `ack`) so subsequent deltas emitted from stale session base revisions remain coherent.
    pub fn record_commit(
        &mut self,
        delta: &WebStorageDelta,
        committed_revs: &StorageRevisionRegistry,
        ack: Option<&WebStorageCommitAck>,
    ) {
        for ws_key in &delta.delete_workspaces {
            self.workspace_meta.remove(ws_key);
            self.notebooks.retain(|(ws, _), _| ws != ws_key);
        }
        for key in &delta.delete_notebooks {
            self.notebooks.remove(key);
        }

        if delta.global.is_some() && committed_revs.global_rev > 0 {
            let orig_base_rev = delta.global_base_rev.unwrap_or(0);
            let prev = self
                .global
                .as_ref()
                .map(|c| (c.min_base_rev, c.committed_rev));
            self.global = Some(SelfCommittedScalar {
                min_base_rev: chained_min_base_rev(prev, orig_base_rev),
                committed_rev: committed_revs.global_rev,
                had_reconcile: ack.is_some_and(|a| a.echoed_global),
            });
        }

        for ws_key in delta.put_workspaces.keys() {
            if delta.delete_workspaces.contains(ws_key) {
                continue;
            }
            let committed_rev = committed_revs.workspace_meta_rev(ws_key);
            if committed_rev == 0 {
                continue;
            }
            let orig_base_rev = delta.workspace_base_revs.get(ws_key).copied().unwrap_or(0);
            let prev = self
                .workspace_meta
                .get(ws_key)
                .map(|c| (c.min_base_rev, c.committed_rev));
            self.workspace_meta.insert(
                ws_key.clone(),
                SelfCommittedScalar {
                    min_base_rev: chained_min_base_rev(prev, orig_base_rev),
                    committed_rev,
                    had_reconcile: ack.is_some_and(|a| a.echoed_workspaces.contains(ws_key)),
                },
            );
        }

        for (key, doc) in &delta.put_notebooks {
            if delta.delete_workspaces.contains(&key.0) || delta.delete_notebooks.contains(key) {
                continue;
            }
            let committed_rev = committed_revs.notebook_rev(&key.0, &key.1);
            if committed_rev == 0 {
                continue;
            }
            let orig_base_rev = delta.notebook_base_revs.get(key).copied().unwrap_or(0);
            let (pre_reconcile_base, had_reconcile) = ack
                .and_then(|a| a.committed_notebooks.get(key))
                .map_or_else(
                    || (document_merge_base_from_doc(doc), false),
                    |info| (info.base.clone(), info.echoed_in_patch),
                );
            let prev = self
                .notebooks
                .get(key)
                .map(|c| (c.min_base_rev, c.committed_rev));
            self.notebooks.insert(
                key.clone(),
                SelfCommittedNotebook {
                    min_base_rev: chained_min_base_rev(prev, orig_base_rev),
                    committed_rev,
                    pre_reconcile_base,
                    had_reconcile,
                },
            );
        }
    }
}

/// Selective remote IndexedDB patch delivered to a sibling tab for hot-reload and live merge.
#[derive(Clone, Debug, Default)]
pub struct WebStorageRemotePatch {
    pub revisions: StorageRevisionRegistry,
    pub global: Option<GlobalSyncState>,
    pub put_workspaces: HashMap<String, WebWorkspaceMetaSnapshot>,
    pub delete_workspaces: HashSet<String>,
    pub put_notebooks: HashMap<(String, String), Document>,
    pub delete_notebooks: HashSet<(String, String)>,
    pub put_trash: HashMap<(String, String), (i64, Document)>,
    pub delete_trash: HashSet<(String, String)>,
}

impl WebStorageRemotePatch {
    /// Returns `true` when this patch carries no state changes beyond `revisions`.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.global.is_none()
            && self.put_workspaces.is_empty()
            && self.delete_workspaces.is_empty()
            && self.put_notebooks.is_empty()
            && self.delete_notebooks.is_empty()
            && self.put_trash.is_empty()
            && self.delete_trash.is_empty()
    }

    /// Coalesces `newer` onto `self`, keeping deletions and latest revisions aligned.
    pub fn merge(&mut self, newer: Self) {
        self.revisions.global_rev = self.revisions.global_rev.max(newer.revisions.global_rev);
        self.revisions.blobs_gc_gen = self
            .revisions
            .blobs_gc_gen
            .max(newer.revisions.blobs_gc_gen);
        if let Some(global) = newer.global {
            self.global = Some(global);
        }
        for ws_key in &newer.delete_workspaces {
            self.put_workspaces.remove(ws_key);
            self.put_notebooks.retain(|(ws, _), _| ws != ws_key);
            self.delete_notebooks.retain(|(ws, _)| ws != ws_key);
            self.put_trash.retain(|(ws, _), _| ws != ws_key);
            self.delete_trash.retain(|(ws, _)| ws != ws_key);
            self.revisions.workspaces.remove(ws_key);
            self.delete_workspaces.insert(ws_key.clone());
        }
        for (ws_key, meta) in newer.put_workspaces {
            self.delete_workspaces.remove(&ws_key);
            self.put_workspaces.insert(ws_key, meta);
        }
        for key in &newer.delete_notebooks {
            self.put_notebooks.remove(key);
            if let Some(ws_rev) = self.revisions.workspaces.get_mut(&key.0) {
                ws_rev.notebooks.remove(&key.1);
            }
            self.delete_notebooks.insert(key.clone());
        }
        for (key, doc) in newer.put_notebooks {
            self.delete_notebooks.remove(&key);
            self.put_notebooks.insert(key, doc);
        }
        for key in &newer.delete_trash {
            self.put_trash.remove(key);
            self.delete_trash.insert(key.clone());
        }
        for (key, entry) in newer.put_trash {
            self.delete_trash.remove(&key);
            self.put_trash.insert(key, entry);
        }
        for (ws_key, newer_entry) in newer.revisions.workspaces {
            if self.delete_workspaces.contains(&ws_key) {
                continue;
            }
            let target = self.revisions.workspaces.entry(ws_key.clone()).or_default();
            target.meta_rev = target.meta_rev.max(newer_entry.meta_rev);
            target.trash_rev = target.trash_rev.max(newer_entry.trash_rev);
            for (nb_id, rev) in newer_entry.notebooks {
                if !self
                    .delete_notebooks
                    .contains(&(ws_key.clone(), nb_id.clone()))
                {
                    let cur = target.notebooks.get(&nb_id).copied().unwrap_or(0);
                    target.notebooks.insert(nb_id, cur.max(rev));
                }
            }
        }
    }
}

/// Summary returned after applying a [`WebStorageRemotePatch`] to [`Session`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WebRemotePatchResult {
    pub changed_ui: bool,
    pub active_doc_changed: bool,
    pub active_doc_content_changed: bool,
    pub needs_writeback: bool,
    pub active_workspace_removed: bool,
    pub rotated_tokens_adopted: bool,
}

/// Result of reconciling a pending local notebook commit against a newer IndexedDB snapshot.
#[derive(Clone, Debug)]
pub struct CommitConflictResolution {
    pub merged_doc: Document,
    pub conflict_copy: Option<Document>,
    pub emit_to_local_session: bool,
}

/// Computes per-page hashes and element-level fingerprints for `doc`.
#[must_use]
pub fn document_merge_base_from_doc(doc: &Document) -> DocumentMergeBase {
    DocumentMergeBase {
        page_hashes: canonical_document_page_hashes(doc),
        page_elements: compute_document_page_elements(doc),
        pending_push_hash: None,
        pending_push_page_hashes: Vec::new(),
        pending_push_page_elements: Vec::new(),
    }
}

fn index_existing_attachment_arcs(
    existing: &Document,
    cache: &mut BlobHashCache,
) -> HashMap<String, Arc<Vec<u8>>> {
    let mut map = HashMap::new();
    for pdf in &existing.pdf_documents {
        if !pdf.bytes.is_empty() {
            let h = cache.hash_arc(&pdf.bytes);
            map.entry(h).or_insert_with(|| Arc::clone(&pdf.bytes));
        }
    }
    for tpl in &existing.image_templates {
        if !tpl.png_bytes.is_empty() {
            let h = cache.hash_arc(&tpl.png_bytes);
            map.entry(h).or_insert_with(|| Arc::clone(&tpl.png_bytes));
        }
    }
    for page in &existing.pages {
        for img in &page.images {
            if !img.png_bytes.is_empty() {
                let h = cache.hash_arc(&img.png_bytes);
                map.entry(h).or_insert_with(|| Arc::clone(&img.png_bytes));
            }
            if !img.svg_bytes.is_empty() {
                let h = cache.hash_arc(&img.svg_bytes);
                map.entry(h).or_insert_with(|| Arc::clone(&img.svg_bytes));
            }
        }
    }
    for img in &existing.images {
        if !img.png_bytes.is_empty() {
            let h = cache.hash_arc(&img.png_bytes);
            map.entry(h).or_insert_with(|| Arc::clone(&img.png_bytes));
        }
        if !img.svg_bytes.is_empty() {
            let h = cache.hash_arc(&img.svg_bytes);
            map.entry(h).or_insert_with(|| Arc::clone(&img.svg_bytes));
        }
    }
    map
}

/// Replaces matching PDF/template/image buffers in `incoming` with shared `Arc` handles from
/// `existing` whenever SHA-256 content matches, keeping GPU/PDF render caches warm across reloads.
pub fn reuse_unchanged_attachment_arcs(
    existing: &Document,
    incoming: &mut Document,
    cache: &mut BlobHashCache,
) {
    let existing_arcs = index_existing_attachment_arcs(existing, cache);
    if existing_arcs.is_empty() {
        return;
    }
    for pdf in &mut incoming.pdf_documents {
        if !pdf.bytes.is_empty() {
            let h = cache.hash_arc(&pdf.bytes);
            if let Some(shared) = existing_arcs.get(&h)
                && !Arc::ptr_eq(&pdf.bytes, shared)
            {
                pdf.bytes = Arc::clone(shared);
            }
        }
    }
    for tpl in &mut incoming.image_templates {
        if !tpl.png_bytes.is_empty() {
            let h = cache.hash_arc(&tpl.png_bytes);
            if let Some(shared) = existing_arcs.get(&h)
                && !Arc::ptr_eq(&tpl.png_bytes, shared)
            {
                tpl.png_bytes = Arc::clone(shared);
            }
        }
    }
    let mut active_page_images_changed = false;
    let active_idx = incoming.active_page_index();
    for (page_idx, page) in incoming.pages.iter_mut().enumerate() {
        for img_arc in &mut page.images {
            if !img_arc.png_bytes.is_empty() {
                let h = cache.hash_arc(&img_arc.png_bytes);
                if let Some(shared) = existing_arcs.get(&h)
                    && !Arc::ptr_eq(&img_arc.png_bytes, shared)
                {
                    Arc::make_mut(img_arc).png_bytes = Arc::clone(shared);
                    if page_idx == active_idx {
                        active_page_images_changed = true;
                    }
                }
            }
            if !img_arc.svg_bytes.is_empty() {
                let h = cache.hash_arc(&img_arc.svg_bytes);
                if let Some(shared) = existing_arcs.get(&h)
                    && !Arc::ptr_eq(&img_arc.svg_bytes, shared)
                {
                    Arc::make_mut(img_arc).svg_bytes = Arc::clone(shared);
                    if page_idx == active_idx {
                        active_page_images_changed = true;
                    }
                }
            }
        }
    }
    for img_arc in &mut incoming.images {
        if !img_arc.png_bytes.is_empty() {
            let h = cache.hash_arc(&img_arc.png_bytes);
            if let Some(shared) = existing_arcs.get(&h)
                && !Arc::ptr_eq(&img_arc.png_bytes, shared)
            {
                Arc::make_mut(img_arc).png_bytes = Arc::clone(shared);
            }
        }
        if !img_arc.svg_bytes.is_empty() {
            let h = cache.hash_arc(&img_arc.svg_bytes);
            if let Some(shared) = existing_arcs.get(&h)
                && !Arc::ptr_eq(&img_arc.svg_bytes, shared)
            {
                Arc::make_mut(img_arc).svg_bytes = Arc::clone(shared);
            }
        }
    }
    if active_page_images_changed {
        incoming.load_active_from_pages();
    }
}

fn merge_cached_server_sessions(
    target: &mut Vec<ActiveAccountSession>,
    incoming: &[ActiveAccountSession],
) {
    let mut by_key: HashMap<String, ActiveAccountSession> = HashMap::new();
    let mut order: Vec<String> = Vec::new();
    for sess in target.iter() {
        let key = cloud_account_cache_key(&sess.server_url, &sess.user.user_id);
        if let std::collections::hash_map::Entry::Vacant(entry) = by_key.entry(key.clone()) {
            order.push(key);
            entry.insert(sess.clone());
        }
    }
    for sess in incoming {
        let key = cloud_account_cache_key(&sess.server_url, &sess.user.user_id);
        match by_key.get_mut(&key) {
            Some(cur) => {
                if sess.last_auth_ms >= cur.last_auth_ms
                    && (!sess.access_token.is_empty() || cur.access_token.is_empty())
                {
                    let keep_sid = sess.server_id.clone().or_else(|| cur.server_id.clone());
                    *cur = sess.clone();
                    cur.server_id = keep_sid;
                } else if cur.server_id.is_none() && sess.server_id.is_some() {
                    cur.server_id = sess.server_id.clone();
                }
            }
            None => {
                order.push(key.clone());
                by_key.insert(key, sess.clone());
            }
        }
    }
    *target = order
        .into_iter()
        .filter_map(|k| by_key.remove(&k))
        .collect();
}

fn merge_local_profiles(target: &mut Vec<LocalProfile>, incoming: &[LocalProfile]) {
    for prof in incoming {
        if let Some(cur) = target
            .iter_mut()
            .find(|p| p.local_profile_id == prof.local_profile_id)
        {
            if prof.last_used_at_ms > cur.last_used_at_ms && !prof.nickname.trim().is_empty() {
                cur.nickname = prof.nickname.clone();
            }
            cur.last_used_at_ms = cur.last_used_at_ms.max(prof.last_used_at_ms);
        } else {
            target.push(prof.clone());
        }
    }
}

fn merge_remembered_accounts(
    target: &mut Vec<RememberedServerAccount>,
    incoming: &[RememberedServerAccount],
) {
    for acct in incoming {
        let key = cloud_account_cache_key(&acct.server_url, &acct.user_id);
        if let Some(cur) = target
            .iter_mut()
            .find(|a| cloud_account_cache_key(&a.server_url, &a.user_id) == key)
        {
            if acct.last_used_at_ms >= cur.last_used_at_ms {
                let keep_sid = acct.server_id.clone().or_else(|| cur.server_id.clone());
                *cur = acct.clone();
                cur.server_id = keep_sid;
            } else if cur.server_id.is_none() && acct.server_id.is_some() {
                cur.server_id = acct.server_id.clone();
            }
        } else {
            target.push(acct.clone());
        }
    }
}

/// Removes remembered shortcuts, cached server sessions, and active cloud pointers whose
/// workspace keys appear in `delete_workspaces` so cross-tab deletes never resurrect accounts.
pub fn prune_deleted_workspaces_from_global(
    global: &mut GlobalSyncState,
    delete_workspaces: &HashSet<String>,
) {
    if delete_workspaces.is_empty() {
        return;
    }
    global.remembered_server_accounts.retain(|acct| {
        !delete_workspaces.contains(&cloud_workspace_key(&acct.server_url, &acct.user_id))
    });
    global.cached_server_sessions.retain(|sess| {
        !delete_workspaces.contains(&cloud_workspace_key(&sess.server_url, &sess.user.user_id))
    });
    if let ActiveWorkspaceTarget::Cloud {
        ref server_url,
        ref user_id,
    } = global.active_workspace
        && delete_workspaces.contains(&cloud_workspace_key(server_url, user_id))
    {
        global.active_workspace = ActiveWorkspaceTarget::Local;
    }
}

/// Reconciles `local` global sync state with an updated `idb` snapshot during serialized commit
/// without losing rotated tokens, newly added local profiles, or remembered cloud accounts.
#[must_use]
pub fn merge_global_states_for_commit(
    local: &GlobalSyncState,
    idb: &GlobalSyncState,
) -> GlobalSyncState {
    let mut out = local.clone();
    if idb.server_configured && !out.server_configured {
        out.server_url = idb.server_url.clone();
        out.server_configured = true;
    }
    merge_local_profiles(&mut out.local_profiles, &idb.local_profiles);
    merge_remembered_accounts(
        &mut out.remembered_server_accounts,
        &idb.remembered_server_accounts,
    );
    merge_cached_server_sessions(&mut out.cached_server_sessions, &idb.cached_server_sessions);
    out.merge_release_notices_from(idb);
    out.merge_preference_sync_flags_from(idb);
    out.merge_storage_bindings_from(idb);
    sanitize_global_state(&mut out);
    out
}

fn merge_notebook_sync_meta(
    local: &NotebookSyncMeta,
    other: &NotebookSyncMeta,
) -> NotebookSyncMeta {
    let mut out = if other.server_version > local.server_version {
        other.clone()
    } else {
        local.clone()
    };
    out.cloud_dirty = local.cloud_dirty || other.cloud_dirty;
    out.last_synced_at_ms = local.last_synced_at_ms.max(other.last_synced_at_ms);
    out.updated_at_ms = local.updated_at_ms.max(other.updated_at_ms);
    if out.deleted_at_ms.is_none() {
        out.deleted_at_ms = local.deleted_at_ms.or(other.deleted_at_ms);
    }
    if out.pending_push_hash.is_none() {
        out.pending_push_hash = other.pending_push_hash.clone();
        if out.pending_push_page_hashes.is_empty() {
            out.pending_push_page_hashes = other.pending_push_page_hashes.clone();
        }
        if out.pending_push_page_elements.is_empty() {
            out.pending_push_page_elements = other.pending_push_page_elements.clone();
        }
    }
    out
}

pub(crate) fn merge_manifests_monotonically(
    local: &SyncManifest,
    incoming: &SyncManifest,
) -> SyncManifest {
    let mut out = local.clone();
    out.last_server_cursor = local.last_server_cursor.max(incoming.last_server_cursor);
    out.prefs_version = local.prefs_version.max(incoming.prefs_version);
    if incoming.prefs_version > local.prefs_version {
        if !incoming.prefs_hash.is_empty() {
            out.prefs_hash = incoming.prefs_hash.clone();
        }
        if incoming.synced_appearance.is_some() {
            out.synced_appearance = incoming.synced_appearance.clone();
        }
        if incoming.synced_toolbar.is_some() {
            out.synced_toolbar = incoming.synced_toolbar;
        }
        if let Some(scale) = incoming.synced_ui_scale {
            out.synced_ui_scale = Some(papercraft_doc::UserStudioConfig::sanitize_ui_scale(scale));
        }
    } else {
        if out.prefs_hash.is_empty() {
            out.prefs_hash = incoming.prefs_hash.clone();
        }
        if out.synced_appearance.is_none() {
            out.synced_appearance = incoming.synced_appearance.clone();
        }
        if out.synced_toolbar.is_none() {
            out.synced_toolbar = incoming.synced_toolbar;
        }
        if out.synced_ui_scale.is_none() {
            out.synced_ui_scale = incoming
                .synced_ui_scale
                .map(papercraft_doc::UserStudioConfig::sanitize_ui_scale);
        }
    }
    out.prefs_dirty = local.prefs_dirty || incoming.prefs_dirty;
    out.session_state_version = local
        .session_state_version
        .max(incoming.session_state_version);
    if incoming.session_state_version > local.session_state_version {
        if !incoming.session_state_hash.is_empty() {
            out.session_state_hash = incoming.session_state_hash.clone();
        }
    } else if out.session_state_hash.is_empty() {
        out.session_state_hash = incoming.session_state_hash.clone();
    }
    out.session_state_dirty = local.session_state_dirty || incoming.session_state_dirty;
    out.last_sync_at_ms = match (local.last_sync_at_ms, incoming.last_sync_at_ms) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (a, b) => a.or(b),
    };
    if out.owner_id.is_none() {
        out.owner_id = incoming.owner_id.clone();
    }

    for inc_nb in &incoming.notebooks {
        if let Some(cur) = out
            .notebooks
            .iter_mut()
            .find(|n| n.notebook_id == inc_nb.notebook_id)
        {
            *cur = merge_notebook_sync_meta(cur, inc_nb);
        } else {
            out.notebooks.push(inc_nb.clone());
        }
    }
    for inc_folder in &incoming.folders {
        if let Some(cur) = out
            .folders
            .iter_mut()
            .find(|f| f.folder_id == inc_folder.folder_id)
        {
            if inc_folder.server_version > cur.server_version
                || inc_folder.updated_at_ms > cur.updated_at_ms
            {
                *cur = inc_folder.clone();
            }
        } else {
            out.folders.push(inc_folder.clone());
        }
    }
    for tomb in &incoming.tombstones {
        if let Some(cur) = out
            .tombstones
            .iter_mut()
            .find(|t| t.notebook_id == tomb.notebook_id)
        {
            cur.base_version = cur.base_version.max(tomb.base_version);
            cur.deleted_at_ms = cur.deleted_at_ms.max(tomb.deleted_at_ms);
        } else {
            out.tombstones.push(tomb.clone());
        }
    }
    out
}

/// Reconciles `local` workspace metadata against a newer `idb` record inside the serialized commit
/// lock so concurrent notebook additions/removals and manifest progress survive cleanly.
#[must_use]
pub fn merge_workspace_meta_for_commit(
    local: &WebWorkspaceMetaSnapshot,
    idb: &WebWorkspaceMetaSnapshot,
    local_deleted_nbs: &HashSet<String>,
    local_deleted_trash: &HashSet<String>,
) -> WebWorkspaceMetaSnapshot {
    let mut out = local.clone();
    let mut seen_ids: HashSet<String> = out.notebook_ids.iter().cloned().collect();
    for (idx, id) in idb.notebook_ids.iter().enumerate() {
        if local_deleted_nbs.contains(id) || !seen_ids.insert(id.clone()) {
            continue;
        }
        out.notebook_ids.push(id.clone());
        out.slot_ids
            .push(idb.slot_ids.get(idx).cloned().unwrap_or_else(|| id.clone()));
        out.slot_dirty_hash
            .push(idb.slot_dirty_hash.get(idx).copied().unwrap_or(false));
        out.slot_placeholder_blank.push(
            idb.slot_placeholder_blank
                .get(idx)
                .copied()
                .unwrap_or(false),
        );
    }

    let mut trash_map: HashMap<String, i64> = HashMap::new();
    let mut trash_order = Vec::new();
    for (tid, ts) in out.trash_entries.drain(..) {
        if !local_deleted_trash.contains(&tid) {
            trash_order.push(tid.clone());
            trash_map.insert(tid, ts);
        }
    }
    for (tid, ts) in &idb.trash_entries {
        if local_deleted_trash.contains(tid) {
            continue;
        }
        if let Some(cur) = trash_map.get_mut(tid) {
            *cur = (*cur).max(*ts);
        } else {
            trash_order.push(tid.clone());
            trash_map.insert(tid.clone(), *ts);
        }
    }
    out.trash_entries = trash_order
        .into_iter()
        .filter_map(|tid| trash_map.remove(&tid).map(|ts| (tid, ts)))
        .collect();

    out.manifest = merge_manifests_monotonically(&local.manifest, &idb.manifest);
    let overwrite_prefs = idb.last_dirty_at_ms.unwrap_or(0) > local.last_dirty_at_ms.unwrap_or(0)
        && !local.prefs_dirty_pending;
    merge_studio_prefs(&mut out.prefs, idb.prefs.clone(), overwrite_prefs);
    out.prefs_dirty_pending = local.prefs_dirty_pending || idb.prefs_dirty_pending;
    out.last_dirty_at_ms = match (local.last_dirty_at_ms, idb.last_dirty_at_ms) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (a, b) => a.or(b),
    };
    out
}

/// Runs a 3-way merge when a local commit races against a newer IndexedDB revision of the same
/// notebook inside the serialized `papercraft:idb:commit` lock.
#[must_use]
pub fn reconcile_concurrent_notebook_commit(
    local_doc: &Document,
    idb_doc: &Document,
    base: Option<&DocumentMergeBase>,
    now_ms: i64,
) -> CommitConflictResolution {
    let default_base = DocumentMergeBase::default();
    let base_ref = base.unwrap_or(&default_base);
    match merge_documents_three_way(local_doc, idb_doc, base_ref) {
        MergeDecision::FastForward(remote) => CommitConflictResolution {
            merged_doc: remote,
            conflict_copy: None,
            emit_to_local_session: true,
        },
        MergeDecision::Merged { mut doc, .. } => {
            doc.updated_at_ms = doc.updated_at_ms.max(now_ms);
            doc.sync_active_to_pages();
            doc.load_active_from_pages();
            CommitConflictResolution {
                merged_doc: doc,
                conflict_copy: None,
                emit_to_local_session: true,
            }
        }
        MergeDecision::Conflict => {
            let mut copy = local_doc.clone();
            copy.id = Uuid::new_v4().to_string();
            let base_title = strip_conflict_copy_suffix(&copy.title);
            copy.title = sanitize_notebook_title(&format!("{base_title} (Conflict Copy)"));
            copy.updated_at_ms = copy.updated_at_ms.max(now_ms);
            copy.meta_updated_at_ms = copy.meta_updated_at_ms.max(now_ms);
            copy.sync_active_to_pages();
            copy.load_active_from_pages();
            CommitConflictResolution {
                merged_doc: idb_doc.clone(),
                conflict_copy: Some(copy),
                emit_to_local_session: true,
            }
        }
    }
}

fn record_blob(
    bytes: &Arc<Vec<u8>>,
    cache: &mut BlobHashCache,
    known_blobs: &HashSet<String>,
    emitted_hashes: &mut HashSet<String>,
    out_blobs: &mut Vec<PendingBlob>,
) -> String {
    let hash = cache.hash_arc(bytes);
    if !known_blobs.contains(&hash) && emitted_hashes.insert(hash.clone()) {
        out_blobs.push((hash.clone(), Arc::clone(bytes)));
    }
    hash
}

fn strip_document_pdfs_and_templates(
    stripped: &mut Document,
    table: &mut DetachedDocBlobTable,
    cache: &mut BlobHashCache,
    known_blobs: &HashSet<String>,
    emitted_hashes: &mut HashSet<String>,
    out_blobs: &mut Vec<PendingBlob>,
) {
    let mut pdf_remap: Vec<Option<usize>> = Vec::with_capacity(stripped.pdf_documents.len());
    for pdf in &stripped.pdf_documents {
        let clean = pdf.sanitized();
        if clean.bytes.is_empty() {
            pdf_remap.push(None);
            continue;
        }
        let hash = record_blob(&clean.bytes, cache, known_blobs, emitted_hashes, out_blobs);
        let new_idx = table.pdf_documents.len();
        table.pdf_documents.push(DetachedNamedBlob {
            name: clean.name,
            hash,
        });
        pdf_remap.push(Some(new_idx));
    }

    let mut img_tpl_remap: Vec<Option<usize>> = Vec::with_capacity(stripped.image_templates.len());
    for tpl in &stripped.image_templates {
        let clean = tpl.sanitized();
        if clean.png_bytes.is_empty() {
            img_tpl_remap.push(None);
            continue;
        }
        let hash = record_blob(
            &clean.png_bytes,
            cache,
            known_blobs,
            emitted_hashes,
            out_blobs,
        );
        let new_idx = table.image_templates.len();
        table.image_templates.push(DetachedNamedBlob {
            name: clean.name,
            hash,
        });
        img_tpl_remap.push(Some(new_idx));
    }

    for (page_idx, page) in stripped.pages.iter_mut().enumerate() {
        if let Some(b) = page.pdf_backdrop.take()
            && let Some(new_pdf_idx) = pdf_remap.get(b.pdf_index).copied().flatten()
        {
            table.page_pdf_backdrops.push((
                page_idx,
                PdfPageBackdrop {
                    pdf_index: new_pdf_idx,
                    page_index: b.page_index,
                },
            ));
        }
        if let Some(old_tpl_idx) = page.custom_image_backdrop.take()
            && let Some(new_tpl_idx) = img_tpl_remap.get(old_tpl_idx).copied().flatten()
        {
            table.page_image_backdrops.push((page_idx, new_tpl_idx));
        }
    }

    stripped.pdf_documents.clear();
    stripped.pdf_backdrop = None;
    stripped.image_templates.clear();
    stripped.custom_image_backdrop = None;
    if let Some(raw_cov) = stripped.custom_cover.take()
        && let Some(clean_cov) = raw_cov.sanitized()
    {
        let hash = record_blob(
            &clean_cov.png_bytes,
            cache,
            known_blobs,
            emitted_hashes,
            out_blobs,
        );
        table.custom_cover_blob = Some(DetachedCustomCoverMeta {
            id: clean_cov.id,
            name: clean_cov.name,
            width: 0,
            height: 0,
            hash,
        });
    }
}

/// Encodes a [`Document`] into the compact `PCDB` detached binary envelope for IndexedDB,
/// returning `(detached_bytes, missing_blobs)` where `missing_blobs` skips any digest already
/// present in `known_blobs`.
pub fn encode_detached_notebook(
    doc: &Document,
    cache: &mut BlobHashCache,
    known_blobs: &HashSet<String>,
) -> Result<(Vec<u8>, Vec<PendingBlob>), String> {
    let mut stripped = doc.clone();
    stripped.sync_active_to_pages();

    let mut table = DetachedDocBlobTable::default();
    let mut out_blobs = Vec::new();
    let mut emitted_hashes = HashSet::new();

    strip_document_pdfs_and_templates(
        &mut stripped,
        &mut table,
        cache,
        known_blobs,
        &mut emitted_hashes,
        &mut out_blobs,
    );

    for (page_idx, page) in stripped.pages.iter_mut().enumerate() {
        for (image_idx, img_arc) in page.images.iter_mut().enumerate() {
            if !img_arc.png_bytes.is_empty() {
                let hash = record_blob(
                    &img_arc.png_bytes,
                    cache,
                    known_blobs,
                    &mut emitted_hashes,
                    &mut out_blobs,
                );
                table.page_image_blobs.push(DetachedPageImageBlob {
                    page_idx,
                    image_idx,
                    hash,
                    is_svg: false,
                });
                Arc::make_mut(img_arc).png_bytes = Arc::new(Vec::new());
            }
            if !img_arc.svg_bytes.is_empty() {
                let hash = record_blob(
                    &img_arc.svg_bytes,
                    cache,
                    known_blobs,
                    &mut emitted_hashes,
                    &mut out_blobs,
                );
                table.page_image_blobs.push(DetachedPageImageBlob {
                    page_idx,
                    image_idx,
                    hash,
                    is_svg: true,
                });
                Arc::make_mut(img_arc).svg_bytes = Arc::new(Vec::new());
            }
        }
    }

    stripped.load_active_from_pages();
    let v2_bytes = save_document_bytes_fast(&stripped)
        .map_err(|err| format!("failed encoding detached notebook body: {err}"))?;
    let meta_json = serde_json::to_vec(&table)
        .map_err(|err| format!("failed encoding detached blob table: {err}"))?;
    let meta_len = u32::try_from(meta_json.len())
        .map_err(|_| "detached blob table exceeds 4 GiB limit".to_string())?;

    let mut out = Vec::with_capacity(10 + meta_json.len() + v2_bytes.len());
    out.extend_from_slice(DETACHED_DOC_MAGIC);
    out.extend_from_slice(&DETACHED_DOC_VERSION.to_le_bytes());
    out.extend_from_slice(&meta_len.to_le_bytes());
    out.extend_from_slice(&meta_json);
    out.extend_from_slice(&v2_bytes);
    Ok((out, out_blobs))
}

fn parse_detached_header(raw: &[u8]) -> Result<(DetachedDocBlobTable, &[u8]), String> {
    if raw.len() < 10 || &raw[0..4] != DETACHED_DOC_MAGIC {
        return Err("not a PCDB detached notebook stream".to_string());
    }
    let version = u16::from_le_bytes([raw[4], raw[5]]);
    if version != DETACHED_DOC_VERSION {
        return Err(format!("unsupported PCDB detached version {version}"));
    }
    let meta_len = u32::from_le_bytes([raw[6], raw[7], raw[8], raw[9]]) as usize;
    if meta_len > MAX_DETACHED_META_BYTES {
        return Err("PCDB detached metadata exceeds safety limit".to_string());
    }
    let meta_end = 10usize
        .checked_add(meta_len)
        .filter(|&end| end <= raw.len())
        .ok_or_else(|| "truncated PCDB detached metadata".to_string())?;
    let table: DetachedDocBlobTable = serde_json::from_slice(&raw[10..meta_end])
        .map_err(|err| format!("corrupt PCDB detached metadata: {err}"))?;
    Ok((table, &raw[meta_end..]))
}

/// Decodes a `PCDB` detached binary notebook (or legacy `.pcraft` stream) and rehydrates all
/// embedded PDFs, image templates, and page images from `blobs`.
pub fn decode_detached_notebook(
    raw: &[u8],
    blobs: &HashMap<String, Arc<Vec<u8>>>,
) -> Result<Document, String> {
    if !raw.starts_with(DETACHED_DOC_MAGIC) {
        return load_document_bytes(raw).map_err(|err| err.to_string());
    }
    let (table, v2_bytes) = parse_detached_header(raw)?;
    let mut doc = load_document_bytes(v2_bytes)
        .map_err(|err| format!("failed decoding detached notebook body: {err}"))?;

    doc.pdf_documents = table
        .pdf_documents
        .into_iter()
        .map(|entry| {
            let bytes = blobs
                .get(&entry.hash)
                .map(Arc::clone)
                .unwrap_or_else(|| Arc::new(Vec::new()));
            EmbeddedPdf {
                name: entry.name,
                bytes,
            }
        })
        .collect();
    for (page_idx, backdrop) in table.page_pdf_backdrops {
        if let Some(page) = doc.pages.get_mut(page_idx)
            && doc
                .pdf_documents
                .get(backdrop.pdf_index)
                .is_some_and(|pdf| !pdf.bytes.is_empty())
        {
            page.pdf_backdrop = Some(backdrop);
        }
    }

    doc.image_templates = table
        .image_templates
        .into_iter()
        .map(|entry| {
            let png_bytes = blobs
                .get(&entry.hash)
                .map(Arc::clone)
                .unwrap_or_else(|| Arc::new(Vec::new()));
            EmbeddedImageTemplate {
                name: entry.name,
                png_bytes,
            }
        })
        .collect();
    for (page_idx, tpl_idx) in table.page_image_backdrops {
        if let Some(page) = doc.pages.get_mut(page_idx)
            && doc
                .image_templates
                .get(tpl_idx)
                .is_some_and(|tpl| !tpl.png_bytes.is_empty())
        {
            page.custom_image_backdrop = Some(tpl_idx);
        }
    }

    for entry in table.page_image_blobs {
        if let Some(page) = doc.pages.get_mut(entry.page_idx)
            && let Some(img_arc) = page.images.get_mut(entry.image_idx)
            && let Some(bytes) = blobs.get(&entry.hash)
        {
            let img_mut = Arc::make_mut(img_arc);
            if entry.is_svg {
                img_mut.svg_bytes = Arc::clone(bytes);
            } else {
                img_mut.png_bytes = Arc::clone(bytes);
            }
        }
    }
    for page in &mut doc.pages {
        page.images.retain(|im| im.has_payload());
    }
    if let Some(meta_cov) = table.custom_cover_blob
        && let Some(bytes) = blobs.get(&meta_cov.hash)
    {
        doc.custom_cover = EmbeddedCoverImage {
            id: meta_cov.id,
            name: meta_cov.name,
            png_bytes: Arc::clone(bytes),
        }
        .sanitized();
    }
    doc.load_active_from_pages();
    Ok(doc)
}

/// Fast header-only scan extracting every SHA-256 blob key referenced by a `PCDB` notebook payload
/// without decompressing its `.pcraft` v2 stroke body.
#[must_use]
pub fn extract_detached_notebook_blob_hashes(raw: &[u8]) -> Vec<String> {
    let Ok((table, _)) = parse_detached_header(raw) else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(
        table.pdf_documents.len() + table.image_templates.len() + table.page_image_blobs.len(),
    );
    for entry in table.pdf_documents {
        out.push(entry.hash);
    }
    for entry in table.image_templates {
        out.push(entry.hash);
    }
    for entry in table.page_image_blobs {
        out.push(entry.hash);
    }
    if let Some(cov) = table.custom_cover_blob {
        out.push(cov.hash);
    }
    out
}

fn build_detached_workspace_record(
    meta: &WebWorkspaceMetaSnapshot,
    cache: &mut BlobHashCache,
    known_blobs: &HashSet<String>,
    emit_missing_blobs: bool,
) -> Result<(String, String, Vec<PendingBlob>), String> {
    let mut out_blobs = Vec::new();
    let mut emitted_hashes = HashSet::new();
    let mut stripped_prefs = meta.prefs.clone();

    let mut custom_template_blobs = Vec::with_capacity(stripped_prefs.custom_templates.len());
    for tpl in stripped_prefs.custom_templates.drain(..) {
        let Some(clean) = tpl.sanitized() else {
            continue;
        };
        let hash = if emit_missing_blobs {
            record_blob(
                &clean.bytes,
                cache,
                known_blobs,
                &mut emitted_hashes,
                &mut out_blobs,
            )
        } else {
            cache.hash_arc(&clean.bytes)
        };
        custom_template_blobs.push(DetachedCustomTemplateMeta {
            id: clean.id,
            name: clean.name,
            kind: clean.kind,
            width: clean.width,
            height: clean.height,
            pdf_page_index: clean.pdf_page_index,
            hash,
        });
    }

    let mut custom_cover_blobs = Vec::with_capacity(stripped_prefs.custom_covers.len());
    for cov in stripped_prefs.custom_covers.drain(..) {
        let Some(clean) = cov.sanitized() else {
            continue;
        };
        let hash = if emit_missing_blobs {
            record_blob(
                &clean.png_bytes,
                cache,
                known_blobs,
                &mut emitted_hashes,
                &mut out_blobs,
            )
        } else {
            cache.hash_arc(&clean.png_bytes)
        };
        custom_cover_blobs.push(DetachedCustomCoverMeta {
            id: clean.id,
            name: clean.name,
            width: clean.width,
            height: clean.height,
            hash,
        });
    }

    let mut saved_element_image_blobs = Vec::new();
    for (element_idx, el) in stripped_prefs.saved_elements.iter_mut().enumerate() {
        for (image_idx, im) in el.images.iter_mut().enumerate() {
            if !im.png_bytes.is_empty() {
                let hash = if emit_missing_blobs {
                    record_blob(
                        &im.png_bytes,
                        cache,
                        known_blobs,
                        &mut emitted_hashes,
                        &mut out_blobs,
                    )
                } else {
                    cache.hash_arc(&im.png_bytes)
                };
                saved_element_image_blobs.push(DetachedElementImageBlob {
                    element_idx,
                    image_idx,
                    hash,
                    is_svg: false,
                });
                im.png_bytes = Arc::new(Vec::new());
            }
            if !im.svg_bytes.is_empty() {
                let hash = if emit_missing_blobs {
                    record_blob(
                        &im.svg_bytes,
                        cache,
                        known_blobs,
                        &mut emitted_hashes,
                        &mut out_blobs,
                    )
                } else {
                    cache.hash_arc(&im.svg_bytes)
                };
                saved_element_image_blobs.push(DetachedElementImageBlob {
                    element_idx,
                    image_idx,
                    hash,
                    is_svg: true,
                });
                im.svg_bytes = Arc::new(Vec::new());
            }
        }
    }

    let trash_entries: Vec<DetachedTrashMeta> = meta
        .trash_entries
        .iter()
        .map(|(trash_id, deleted_at_ms)| DetachedTrashMeta {
            trash_id: trash_id.clone(),
            deleted_at_ms: *deleted_at_ms,
        })
        .collect();

    let structural_key = serde_json::to_string(&(
        meta.active_notebook,
        &meta.notebook_ids,
        &trash_entries,
        &stripped_prefs,
        &custom_template_blobs,
        &custom_cover_blobs,
        &saved_element_image_blobs,
    ))
    .map_err(|err| format!("failed encoding workspace structural key: {err}"))?;

    let record = DetachedWorkspaceRecord {
        version: WEB_STORAGE_SCHEMA_VERSION,
        active_notebook: meta.active_notebook,
        notebook_ids: meta.notebook_ids.clone(),
        trash_entries,
        prefs: stripped_prefs,
        custom_template_blobs,
        custom_cover_blobs,
        saved_element_image_blobs,
        manifest: meta.manifest.clone(),
        slot_ids: meta.slot_ids.clone(),
        slot_dirty_hash: meta.slot_dirty_hash.clone(),
        slot_placeholder_blank: meta.slot_placeholder_blank.clone(),
        prefs_dirty_pending: meta.prefs_dirty_pending,
        last_dirty_at_ms: meta.last_dirty_at_ms,
    };

    let json = serde_json::to_string(&record)
        .map_err(|err| format!("failed encoding detached workspace metadata: {err}"))?;
    Ok((json, structural_key, out_blobs))
}

/// Serializes `meta` into compact JSON with custom paper template payloads and saved element
/// image payloads detached into `blobs`.
pub fn encode_detached_workspace(
    meta: &WebWorkspaceMetaSnapshot,
    cache: &mut BlobHashCache,
    known_blobs: &HashSet<String>,
) -> Result<(String, Vec<PendingBlob>), String> {
    let (json, _, out_blobs) = build_detached_workspace_record(meta, cache, known_blobs, true)?;
    Ok((json, out_blobs))
}

/// Computes the deterministic detached JSON and structural key used by the engine diff tracker
/// without allocating missing-blob outputs.
pub(crate) fn detached_workspace_diff_keys(
    meta: &WebWorkspaceMetaSnapshot,
    cache: &mut BlobHashCache,
) -> Result<(String, String), String> {
    let empty = HashSet::new();
    let (json, structural_key, _) = build_detached_workspace_record(meta, cache, &empty, false)?;
    Ok((json, structural_key))
}

/// Decodes a detached workspace JSON record and rehydrates custom templates and saved element
/// images from `blobs` before sanitizing preferences.
pub fn decode_detached_workspace(
    json: &str,
    blobs: &HashMap<String, Arc<Vec<u8>>>,
) -> Result<WebWorkspaceMetaSnapshot, String> {
    let mut record: DetachedWorkspaceRecord = serde_json::from_str(json)
        .map_err(|err| format!("corrupt detached workspace metadata: {err}"))?;

    for meta_tpl in record.custom_template_blobs {
        if let Some(bytes) = blobs.get(&meta_tpl.hash) {
            record.prefs.custom_templates.push(CustomPaperTemplate {
                id: meta_tpl.id,
                name: meta_tpl.name,
                kind: meta_tpl.kind,
                width: meta_tpl.width,
                height: meta_tpl.height,
                pdf_page_index: meta_tpl.pdf_page_index,
                bytes: Arc::clone(bytes),
            });
        }
    }

    for meta_cov in record.custom_cover_blobs {
        if let Some(bytes) = blobs.get(&meta_cov.hash) {
            record.prefs.custom_covers.push(CustomNotebookCover {
                id: meta_cov.id,
                name: meta_cov.name,
                width: meta_cov.width,
                height: meta_cov.height,
                png_bytes: Arc::clone(bytes),
            });
        }
    }

    for entry in record.saved_element_image_blobs {
        if let Some(el) = record.prefs.saved_elements.get_mut(entry.element_idx)
            && let Some(im) = el.images.get_mut(entry.image_idx)
            && let Some(bytes) = blobs.get(&entry.hash)
        {
            if entry.is_svg {
                im.svg_bytes = Arc::clone(bytes);
            } else {
                im.png_bytes = Arc::clone(bytes);
            }
        }
    }
    for el in &mut record.prefs.saved_elements {
        el.images.retain(papercraft_doc::PageImage::has_payload);
    }

    let trash_entries = record
        .trash_entries
        .into_iter()
        .map(|entry| (entry.trash_id, entry.deleted_at_ms))
        .collect();

    Ok(WebWorkspaceMetaSnapshot {
        active_notebook: record.active_notebook,
        notebook_ids: record.notebook_ids,
        trash_entries,
        prefs: record.prefs.sanitized(),
        manifest: record.manifest,
        slot_ids: record.slot_ids,
        slot_dirty_hash: record.slot_dirty_hash,
        slot_placeholder_blank: record.slot_placeholder_blank,
        prefs_dirty_pending: record.prefs_dirty_pending,
        last_dirty_at_ms: record.last_dirty_at_ms,
    })
}

/// Extracts every SHA-256 blob key referenced by a detached workspace metadata JSON string.
#[must_use]
pub fn extract_detached_workspace_blob_hashes(json: &str) -> Vec<String> {
    let Ok(record) = serde_json::from_str::<DetachedWorkspaceRecord>(json) else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(
        record.custom_template_blobs.len()
            + record.custom_cover_blobs.len()
            + record.saved_element_image_blobs.len(),
    );
    for entry in record.custom_template_blobs {
        out.push(entry.hash);
    }
    for entry in record.custom_cover_blobs {
        out.push(entry.hash);
    }
    for entry in record.saved_element_image_blobs {
        out.push(entry.hash);
    }
    out
}

struct BundleConversion {
    loaded: WebStorageLoadedWorkspace,
    notebooks: Vec<(String, Arc<Document>)>,
    trash: Vec<(String, i64, Arc<Document>)>,
}

fn build_loaded_workspace_from_bundle(
    workspace_key: String,
    bundle: &CachedLibraryBundle,
) -> BundleConversion {
    let mut notebook_ids = Vec::with_capacity(bundle.notebooks.len());
    let mut notebooks_map = HashMap::with_capacity(bundle.notebooks.len());
    let mut delta_notebooks = Vec::with_capacity(bundle.notebooks.len());
    let mut slot_ids = bundle.slot_ids.clone();
    slot_ids.resize_with(bundle.notebooks.len(), String::new);

    for (idx, raw_doc) in bundle.notebooks.iter().enumerate() {
        let mut doc = raw_doc.clone();
        let clean_id = sanitize_notebook_id(&doc.id);
        let slot_id = sanitize_notebook_id(slot_ids.get(idx).map_or("", String::as_str));
        let nb_id = if !clean_id.is_empty() {
            clean_id
        } else if !slot_id.is_empty() {
            slot_id
        } else {
            Uuid::new_v4().to_string()
        };
        doc.id = nb_id.clone();
        doc.title = sanitize_notebook_title(&doc.title);
        doc.sync_active_to_pages();
        doc.load_active_from_pages();
        slot_ids[idx] = nb_id.clone();
        notebook_ids.push(nb_id.clone());
        delta_notebooks.push((nb_id.clone(), Arc::new(doc.clone())));
        notebooks_map.insert(nb_id, doc);
    }

    let mut trash_entries = Vec::with_capacity(bundle.trash.len());
    let mut trash_map = HashMap::with_capacity(bundle.trash.len());
    let mut delta_trash = Vec::with_capacity(bundle.trash.len());
    for entry in &bundle.trash {
        let clean_tid = sanitize_trash_id(&entry.trash_id);
        let trash_id = if clean_tid.is_empty() {
            Uuid::new_v4().to_string()
        } else {
            clean_tid
        };
        let mut doc = entry.doc.clone();
        doc.id = sanitize_notebook_id(&doc.id);
        if doc.id.is_empty() {
            doc.id = Uuid::new_v4().to_string();
        }
        doc.title = sanitize_notebook_title(&doc.title);
        doc.sync_active_to_pages();
        doc.load_active_from_pages();
        trash_entries.push((trash_id.clone(), entry.deleted_at_ms));
        delta_trash.push((trash_id.clone(), entry.deleted_at_ms, Arc::new(doc.clone())));
        trash_map.insert(trash_id, (entry.deleted_at_ms, doc));
    }

    let meta = WebWorkspaceMetaSnapshot {
        active_notebook: bundle.active_notebook,
        notebook_ids,
        trash_entries,
        prefs: bundle.prefs.clone().sanitized(),
        manifest: bundle.manifest.clone(),
        slot_ids,
        slot_dirty_hash: bundle.slot_dirty_hash.clone(),
        slot_placeholder_blank: bundle.slot_placeholder_blank.clone(),
        prefs_dirty_pending: bundle.prefs_dirty_pending,
        last_dirty_at_ms: bundle.last_dirty_at_ms,
    };

    let loaded_ws = WebStorageLoadedWorkspace {
        workspace_key,
        meta,
        notebooks: notebooks_map,
        trash: trash_map,
    };
    BundleConversion {
        loaded: loaded_ws,
        notebooks: delta_notebooks,
        trash: delta_trash,
    }
}

fn resolve_active_theme_hint(
    global: &GlobalSyncState,
    workspaces: &[WebStorageLoadedWorkspace],
) -> Option<UiTheme> {
    let active_key = match &global.active_workspace {
        ActiveWorkspaceTarget::Cloud {
            server_url,
            user_id,
        } => cloud_workspace_key(server_url, user_id),
        ActiveWorkspaceTarget::Local => local_workspace_key(&global.active_local_profile_id),
    };
    workspaces
        .iter()
        .find(|ws| ws.workspace_key == active_key)
        .map(|ws| ws.meta.prefs.theme)
}

/// Parses a legacy `localStorage` `papercraft_workspace_v1` JSON blob (`v1`–`v4`) and converts
/// every local profile, cached cloud account, notebook, and trash entry into an IndexedDB-ready
/// loaded state plus an urgent migration delta.
pub fn migrate_legacy_web_cache_json(
    raw_json: &str,
) -> Result<(WebStorageLoadedState, WebStorageDelta), String> {
    let mut cache: WebWorkspaceCache = serde_json::from_str(raw_json)
        .map_err(|err| format!("failed to parse legacy web workspace JSON: {err}"))?;
    if !matches!(cache.version, 1..=4) {
        return Err(format!(
            "unsupported legacy web workspace version {}",
            cache.version
        ));
    }
    sanitize_global_state(&mut cache.global);
    migrate_web_cache_if_needed(&mut cache);
    if !cache.global.needs_initial_nickname || !cache.local_profiles.is_empty() {
        let _ = ensure_default_profile_in_global(&mut cache.global);
    }

    let mut loaded_workspaces =
        Vec::with_capacity(cache.local_profiles.len() + cache.cloud_accounts.len());
    let mut delta = WebStorageDelta {
        global: Some(cache.global.clone()),
        urgent: true,
        ..Default::default()
    };

    for (pid, bundle) in &cache.local_profiles {
        let ws_key = local_workspace_key(pid);
        let conv = build_loaded_workspace_from_bundle(ws_key.clone(), bundle);
        delta
            .put_workspaces
            .insert(ws_key.clone(), conv.loaded.meta.clone());
        for (nb_id, doc) in conv.notebooks {
            delta.put_notebooks.insert((ws_key.clone(), nb_id), doc);
        }
        for (trash_id, deleted_at_ms, doc) in conv.trash {
            delta
                .put_trash
                .insert((ws_key.clone(), trash_id), (deleted_at_ms, doc));
        }
        loaded_workspaces.push(conv.loaded);
    }

    for (acct_key, bundle) in &cache.cloud_accounts {
        let ws_key = format!("cloud:{acct_key}");
        let conv = build_loaded_workspace_from_bundle(ws_key.clone(), bundle);
        delta
            .put_workspaces
            .insert(ws_key.clone(), conv.loaded.meta.clone());
        for (nb_id, doc) in conv.notebooks {
            delta.put_notebooks.insert((ws_key.clone(), nb_id), doc);
        }
        for (trash_id, deleted_at_ms, doc) in conv.trash {
            delta
                .put_trash
                .insert((ws_key.clone(), trash_id), (deleted_at_ms, doc));
        }
        loaded_workspaces.push(conv.loaded);
    }

    delta.theme_hint = resolve_active_theme_hint(&cache.global, &loaded_workspaces);

    Ok((
        WebStorageLoadedState {
            global: cache.global,
            workspaces: loaded_workspaces,
            revisions: StorageRevisionRegistry::default(),
        },
        delta,
    ))
}

#[derive(Clone, Debug, Default)]
pub(crate) struct TrackedWorkspaceState {
    pub(crate) last_meta_json: Option<String>,
    pub(crate) last_structural_json: Option<String>,
    pub(crate) notebooks: HashMap<String, u64>,
    pub(crate) committed_notebooks: HashMap<String, u64>,
    pub(crate) notebook_bases: HashMap<String, DocumentMergeBase>,
    pub(crate) trash_ids: HashSet<String>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct WebPersistTracker {
    pub(crate) hash_cache: BlobHashCache,
    pub(crate) last_global_json: Option<String>,
    pub(crate) last_theme: Option<UiTheme>,
    pub(crate) applied_revisions: StorageRevisionRegistry,
    pub(crate) workspaces: HashMap<String, TrackedWorkspaceState>,
}

pub(crate) fn workspace_bundle_to_loaded_meta(
    ws: &WebStorageLoadedWorkspace,
) -> CachedLibraryBundle {
    let mut notebooks = Vec::with_capacity(ws.meta.notebook_ids.len());
    let mut seen_ids = HashSet::new();
    for nb_id in &ws.meta.notebook_ids {
        if let Some(doc) = ws.notebooks.get(nb_id) {
            notebooks.push(doc.clone());
            seen_ids.insert(nb_id.clone());
        }
    }
    let mut extra_ids: Vec<&String> = ws
        .notebooks
        .keys()
        .filter(|id| !seen_ids.contains(*id))
        .collect();
    extra_ids.sort();
    for nb_id in extra_ids {
        if let Some(doc) = ws.notebooks.get(nb_id) {
            notebooks.push(doc.clone());
        }
    }

    let mut trash = Vec::with_capacity(ws.meta.trash_entries.len());
    let mut seen_trash = HashSet::new();
    for (trash_id, deleted_at_ms) in &ws.meta.trash_entries {
        if let Some((stored_ts, doc)) = ws.trash.get(trash_id) {
            trash.push(CachedTrashEntry {
                trash_id: trash_id.clone(),
                doc: doc.clone(),
                deleted_at_ms: (*stored_ts).max(*deleted_at_ms),
            });
            seen_trash.insert(trash_id.clone());
        }
    }
    let mut extra_trash: Vec<&String> = ws
        .trash
        .keys()
        .filter(|id| !seen_trash.contains(*id))
        .collect();
    extra_trash.sort();
    for trash_id in extra_trash {
        if let Some((deleted_at_ms, doc)) = ws.trash.get(trash_id) {
            trash.push(CachedTrashEntry {
                trash_id: trash_id.clone(),
                doc: doc.clone(),
                deleted_at_ms: *deleted_at_ms,
            });
        }
    }

    CachedLibraryBundle {
        notebooks,
        active_notebook: ws.meta.active_notebook,
        trash,
        prefs: ws.meta.prefs.clone(),
        manifest: ws.meta.manifest.clone(),
        slot_ids: ws.meta.slot_ids.clone(),
        slot_dirty_hash: ws.meta.slot_dirty_hash.clone(),
        slot_placeholder_blank: ws.meta.slot_placeholder_blank.clone(),
        prefs_dirty_pending: ws.meta.prefs_dirty_pending,
        last_dirty_at_ms: ws.meta.last_dirty_at_ms,
    }
}

pub(crate) fn build_tracker_from_loaded_state(state: &WebStorageLoadedState) -> WebPersistTracker {
    let mut tracker = WebPersistTracker {
        last_global_json: serde_json::to_string(&state.global).ok(),
        last_theme: resolve_active_theme_hint(&state.global, &state.workspaces),
        applied_revisions: state.revisions.clone(),
        ..Default::default()
    };
    for ws in &state.workspaces {
        let (meta_json, structural_json) =
            match detached_workspace_diff_keys(&ws.meta, &mut tracker.hash_cache) {
                Ok((m, s)) => (Some(m), Some(s)),
                Err(_) => (None, None),
            };
        let notebooks: HashMap<String, u64> =
            ws.notebooks.keys().map(|id| (id.clone(), 0u64)).collect();
        let committed_notebooks = notebooks.clone();
        let notebook_bases = ws
            .notebooks
            .iter()
            .map(|(id, doc)| (id.clone(), document_merge_base_from_doc(doc)))
            .collect();
        let trash_ids = ws.trash.keys().cloned().collect();
        tracker.workspaces.insert(
            ws.workspace_key.clone(),
            TrackedWorkspaceState {
                last_meta_json: meta_json,
                last_structural_json: structural_json,
                notebooks,
                committed_notebooks,
                notebook_bases,
                trash_ids,
            },
        );
    }
    tracker
}

impl Session {
    /// Returns the IndexedDB key for the currently loaded workspace, or `None` when signed out
    /// in the transient profile-picker state.
    pub fn active_web_workspace_key(&self) -> Option<String> {
        if !self.sync.web_cache_enabled {
            return None;
        }
        if let Some(ref acct) = self.sync.active_server_session {
            return Some(cloud_workspace_key(&acct.server_url, &acct.user.user_id));
        }
        match self.sync.manifest.owner_id {
            Some(OwnerId::LocalProfile(ref pid)) if !pid.is_empty() => {
                Some(local_workspace_key(pid))
            }
            Some(OwnerId::CloudUser(ref uid)) if !uid.is_empty() => {
                Some(cloud_workspace_key(&self.sync.global.server_url, uid))
            }
            _ => None,
        }
    }

    pub(crate) fn ensure_active_web_ids(&mut self) {
        let count = self.notebooks.len();
        self.sync.slot_ids.resize_with(count, String::new);
        for idx in 0..count {
            let mut id = sanitize_notebook_id(&self.notebooks[idx].id);
            if id.is_empty() {
                id = sanitize_notebook_id(&self.sync.slot_ids[idx]);
            }
            if id.is_empty() {
                id = Uuid::new_v4().to_string();
            }
            if self.notebooks[idx].id != id {
                let mut updated = (*self.notebooks[idx]).clone();
                updated.id = id.clone();
                let arc = Arc::new(updated);
                self.notebooks[idx] = Arc::clone(&arc);
                if idx == self.active_notebook {
                    self.doc = arc;
                }
            }
            if self.sync.slot_ids[idx] != id {
                self.sync.slot_ids[idx] = id;
            }
        }
        for entry in &mut self.trashed_notebooks {
            let clean_tid = sanitize_trash_id(&entry.trash_id);
            entry.trash_id = if clean_tid.is_empty() {
                Uuid::new_v4().to_string()
            } else {
                clean_tid
            };
            if entry.doc.id.trim().is_empty() {
                let mut updated = (*entry.doc).clone();
                updated.id = Uuid::new_v4().to_string();
                entry.doc = Arc::new(updated);
            }
        }
    }

    fn build_active_web_meta_snapshot(&self) -> WebWorkspaceMetaSnapshot {
        let notebook_ids = self
            .notebooks
            .iter()
            .map(|doc| sanitize_notebook_id(&doc.id))
            .collect();
        let trash_entries = self
            .trashed_notebooks
            .iter()
            .map(|entry| (entry.trash_id.clone(), entry.deleted_at_ms))
            .collect();
        WebWorkspaceMetaSnapshot {
            active_notebook: self.active_notebook,
            notebook_ids,
            trash_entries,
            prefs: self.prefs.clone(),
            manifest: self.sync.manifest.clone(),
            slot_ids: self.sync.slot_ids.clone(),
            slot_dirty_hash: self.sync.slot_dirty_hash.clone(),
            slot_placeholder_blank: self.sync.slot_placeholder_blank.clone(),
            prefs_dirty_pending: self.sync.prefs_dirty_pending,
            last_dirty_at_ms: self.sync.last_dirty_at_ms,
        }
    }

    /// Captures any uncollected mutations in the active workspace into `sync.pending_web_delta`
    /// without serializing unchanged notebooks or inactive workspaces.
    pub fn capture_active_web_delta_into_pending(&mut self, urgent_override: bool) {
        if !self.sync.web_cache_enabled {
            return;
        }
        self.sync_active_notebook_slot();
        if urgent_override {
            self.library.promote_view_dirty_to_dirty();
        }
        self.sync_flush_dirty_flags_to_manifest();
        self.sync_reconcile_folders();
        self.ensure_active_web_ids();

        let mut delta = WebStorageDelta {
            urgent: urgent_override,
            ..Default::default()
        };

        if let Ok(global_json) = serde_json::to_string(&self.sync.global)
            && self.sync.web_tracker.last_global_json.as_deref() != Some(global_json.as_str())
        {
            self.sync.web_tracker.last_global_json = Some(global_json);
            delta.global = Some(self.sync.global.clone());
            delta.global_base_rev = Some(self.sync.web_tracker.applied_revisions.global_rev);
            delta.urgent = true;
        }

        if let Some(ws_key) = self.active_web_workspace_key() {
            if self.sync.web_tracker.last_theme != Some(self.prefs.theme) {
                self.sync.web_tracker.last_theme = Some(self.prefs.theme);
                delta.theme_hint = Some(self.prefs.theme);
                delta.urgent = true;
            }

            let meta = self.build_active_web_meta_snapshot();
            let tracker = &mut self.sync.web_tracker;
            let diff_keys = detached_workspace_diff_keys(&meta, &mut tracker.hash_cache).ok();
            let applied_ws_meta_rev = tracker.applied_revisions.workspace_meta_rev(&ws_key);
            let tracked_ws = tracker.workspaces.entry(ws_key.clone()).or_default();

            if let Some((meta_json, structural_json)) = diff_keys {
                if tracked_ws.last_meta_json.as_deref() != Some(meta_json.as_str()) {
                    tracked_ws.last_meta_json = Some(meta_json);
                    delta.put_workspaces.insert(ws_key.clone(), meta);
                    delta
                        .workspace_base_revs
                        .insert(ws_key.clone(), applied_ws_meta_rev);
                }
                if tracked_ws.last_structural_json.as_deref() != Some(structural_json.as_str()) {
                    tracked_ws.last_structural_json = Some(structural_json);
                    delta.urgent = true;
                }
            }

            let count = self.notebooks.len();
            self.library.sync_len(count);
            self.sync.slot_edit_gen.resize(count, 0);
            let mut live_nb_ids = HashSet::with_capacity(count);

            for idx in 0..count {
                let nb_id = sanitize_notebook_id(&self.notebooks[idx].id);
                let edit_gen = self.sync.slot_edit_gen[idx];
                let slot_dirty = self.library.slot_dirty[idx];
                let tracked_gen = tracked_ws.notebooks.get(&nb_id).copied();
                let is_new = tracked_gen.is_none();
                let changed = slot_dirty || tracked_gen != Some(edit_gen);

                if changed {
                    let mut doc_snapshot = (*self.notebooks[idx]).clone();
                    doc_snapshot.sync_active_to_pages();
                    let doc_arc = Arc::new(doc_snapshot);
                    self.notebooks[idx] = Arc::clone(&doc_arc);
                    if idx == self.active_notebook {
                        self.doc = Arc::clone(&doc_arc);
                    }
                    // Preserve `tracked_ws.notebook_bases[nb_id]` at the last durably committed
                    // snapshot until `acknowledge_web_storage_commit` confirms the IndexedDB write.
                    if let Some(prev_base) = tracked_ws.notebook_bases.get(&nb_id) {
                        delta
                            .notebook_bases
                            .insert((ws_key.clone(), nb_id.clone()), prev_base.clone());
                    }
                    let applied_nb_rev = tracker.applied_revisions.notebook_rev(&ws_key, &nb_id);
                    delta
                        .notebook_edit_gens
                        .insert((ws_key.clone(), nb_id.clone()), edit_gen);
                    delta
                        .notebook_base_revs
                        .insert((ws_key.clone(), nb_id.clone()), applied_nb_rev);
                    delta
                        .put_notebooks
                        .insert((ws_key.clone(), nb_id.clone()), doc_arc);
                    self.library.slot_dirty[idx] = false;
                    self.library.slot_view_dirty[idx] = false;
                    tracked_ws.notebooks.insert(nb_id.clone(), edit_gen);
                    if is_new {
                        delta.urgent = true;
                    }
                }
                live_nb_ids.insert(nb_id);
            }

            let removed_nb_ids: Vec<String> = tracked_ws
                .notebooks
                .keys()
                .filter(|id| !live_nb_ids.contains(*id))
                .cloned()
                .collect();
            for nb_id in removed_nb_ids {
                tracked_ws.notebooks.remove(&nb_id);
                tracked_ws.committed_notebooks.remove(&nb_id);
                tracked_ws.notebook_bases.remove(&nb_id);
                delta.delete_notebooks.insert((ws_key.clone(), nb_id));
                delta.urgent = true;
            }

            let mut live_trash_ids = HashSet::with_capacity(self.trashed_notebooks.len());
            for entry in &self.trashed_notebooks {
                let tid = entry.trash_id.clone();
                if !tracked_ws.trash_ids.contains(&tid) {
                    let mut doc_snapshot = (*entry.doc).clone();
                    doc_snapshot.sync_active_to_pages();
                    delta.put_trash.insert(
                        (ws_key.clone(), tid.clone()),
                        (entry.deleted_at_ms, Arc::new(doc_snapshot)),
                    );
                    tracked_ws.trash_ids.insert(tid.clone());
                    delta.urgent = true;
                }
                live_trash_ids.insert(tid);
            }

            let removed_trash_ids: Vec<String> = tracked_ws
                .trash_ids
                .iter()
                .filter(|id| !live_trash_ids.contains(*id))
                .cloned()
                .collect();
            for tid in removed_trash_ids {
                tracked_ws.trash_ids.remove(&tid);
                delta.delete_trash.insert((ws_key.clone(), tid));
                delta.urgent = true;
            }
        }

        if !delta.is_empty() {
            self.sync.pending_web_delta.merge(delta);
        }
    }

    /// Updates `web_tracker` once IndexedDB durably commits a [`WebStorageDelta`], advancing
    /// committed generations and merge bases without erasing edits made while the write ran.
    pub fn acknowledge_web_storage_commit(&mut self, ack: WebStorageCommitAck) {
        if !self.sync.web_cache_enabled {
            return;
        }
        let tracker = &mut self.sync.web_tracker;
        tracker.applied_revisions.blobs_gc_gen = tracker
            .applied_revisions
            .blobs_gc_gen
            .max(ack.revisions.blobs_gc_gen);
        if !ack.echoed_global {
            tracker.applied_revisions.global_rev = tracker
                .applied_revisions
                .global_rev
                .max(ack.revisions.global_rev);
        }
        for (ws_key, ack_ws_rev) in &ack.revisions.workspaces {
            let applied_ws = tracker
                .applied_revisions
                .workspaces
                .entry(ws_key.clone())
                .or_default();
            if !ack.echoed_workspaces.contains(ws_key) {
                applied_ws.meta_rev = applied_ws.meta_rev.max(ack_ws_rev.meta_rev);
            }
            applied_ws.trash_rev = applied_ws.trash_rev.max(ack_ws_rev.trash_rev);
        }

        for ((ws_key, nb_id), info) in ack.committed_notebooks {
            let ack_nb_rev = ack.revisions.notebook_rev(&ws_key, &nb_id);
            let applied_nb_rev = tracker.applied_revisions.notebook_rev(&ws_key, &nb_id);
            if ack_nb_rev > 0 && ack_nb_rev < applied_nb_rev {
                continue;
            }
            let tws = tracker.workspaces.entry(ws_key.clone()).or_default();
            let prev_committed = tws.committed_notebooks.get(&nb_id).copied().unwrap_or(0);
            tws.committed_notebooks
                .insert(nb_id.clone(), prev_committed.max(info.edit_gen));

            let should_update_base = if info.echoed_in_patch {
                applied_nb_rev <= info.pre_commit_base_rev
            } else {
                ack_nb_rev == 0 || ack_nb_rev > applied_nb_rev
            };
            if should_update_base {
                tws.notebook_bases.insert(nb_id.clone(), info.base);
            }
            // Hold `applied_revisions` when an echo patch immediately follows for this notebook,
            // otherwise the immediately following `RemotePatch(echo)` would be skipped as stale.
            if !info.echoed_in_patch && ack_nb_rev > 0 {
                let applied_ws = tracker
                    .applied_revisions
                    .workspaces
                    .entry(ws_key)
                    .or_default();
                let cur_rev = applied_ws.notebooks.get(&nb_id).copied().unwrap_or(0);
                applied_ws.notebooks.insert(nb_id, cur_rev.max(ack_nb_rev));
            }
        }

        for (ws_key, nb_id) in ack.deleted_notebooks {
            if let Some(tws) = tracker.workspaces.get_mut(&ws_key)
                && !tws.notebooks.contains_key(&nb_id)
            {
                tws.committed_notebooks.remove(&nb_id);
                tws.notebook_bases.remove(&nb_id);
                if let Some(applied_ws) = tracker.applied_revisions.workspaces.get_mut(&ws_key)
                    && !ack
                        .revisions
                        .workspaces
                        .get(&ws_key)
                        .is_some_and(|w| w.notebooks.contains_key(&nb_id))
                {
                    applied_ws.notebooks.remove(&nb_id);
                }
            }
        }
    }

    /// Applies an incremental [`WebStorageRemotePatch`] received from a sibling browser tab or
    /// serialized commit merge, updating notebooks/metadata in-place and preserving UI state.
    pub fn apply_web_storage_remote_patch(
        &mut self,
        patch: WebStorageRemotePatch,
    ) -> WebRemotePatchResult {
        let mut result = WebRemotePatchResult::default();
        if !self.sync.web_cache_enabled || patch.is_empty() {
            return result;
        }

        let active_ws_key = self.active_web_workspace_key();
        if let Some(ref incoming_global) = patch.global
            && (patch.revisions.global_rev == 0
                || patch.revisions.global_rev > self.sync.web_tracker.applied_revisions.global_rev)
        {
            self.apply_remote_global_patch(incoming_global, &patch.delete_workspaces, &mut result);
        }
        if let Some(ref ws_key) = active_ws_key
            && patch.delete_workspaces.contains(ws_key)
        {
            result.active_workspace_removed = true;
        }

        self.apply_remote_inactive_workspace_patch(&patch, active_ws_key.as_deref());

        if let Some(ref ws_key) = active_ws_key
            && !patch.delete_workspaces.contains(ws_key)
        {
            self.apply_remote_active_workspace_patch(ws_key, &patch, &mut result);
        }

        for ws_key in &patch.delete_workspaces {
            self.sync
                .web_tracker
                .applied_revisions
                .workspaces
                .remove(ws_key);
        }
        for (ws_key, nb_id) in &patch.delete_notebooks {
            if let Some(ws) = self
                .sync
                .web_tracker
                .applied_revisions
                .workspaces
                .get_mut(ws_key)
            {
                ws.notebooks.remove(nb_id);
            }
        }
        self.sync
            .web_tracker
            .applied_revisions
            .merge_max(&patch.revisions);

        if result.changed_ui {
            self.bump_revision();
        }
        result
    }

    fn apply_remote_global_patch(
        &mut self,
        incoming: &GlobalSyncState,
        delete_workspaces: &HashSet<String>,
        result: &mut WebRemotePatchResult,
    ) {
        let prev_profiles = self.sync.global.local_profiles.len();
        let prev_remembered = self.sync.global.remembered_server_accounts.len();
        let prev_sessions = self.sync.global.cached_server_sessions.clone();
        let prev_server_url = self.sync.global.server_url.clone();
        let prev_server_configured = self.sync.global.server_configured;
        let prev_sync_theme = self.sync.global.sync_theme;
        let prev_sync_toolbar = self.sync.global.sync_toolbar_position;
        let prev_sync_ui_scale = self.sync.global.sync_ui_scale;
        let prev_sync_session_state = self.sync.global.sync_session_state;

        if incoming.server_configured
            && (!self.sync.global.server_configured || !self.is_viewing_cloud())
        {
            self.sync.global.server_url = incoming.server_url.clone();
            self.sync.global.server_configured = true;
        }
        merge_local_profiles(
            &mut self.sync.global.local_profiles,
            &incoming.local_profiles,
        );
        merge_remembered_accounts(
            &mut self.sync.global.remembered_server_accounts,
            &incoming.remembered_server_accounts,
        );
        merge_cached_server_sessions(
            &mut self.sync.global.cached_server_sessions,
            &incoming.cached_server_sessions,
        );
        self.sync.global.merge_release_notices_from(incoming);
        self.sync.global.merge_preference_sync_flags_from(incoming);
        sanitize_global_state(&mut self.sync.global);
        prune_deleted_workspaces_from_global(&mut self.sync.global, delete_workspaces);

        if let Some(ref mut active_sess) = self.sync.active_server_session {
            let active_key =
                cloud_account_cache_key(&active_sess.server_url, &active_sess.user.user_id);
            let active_ws = cloud_workspace_key(&active_sess.server_url, &active_sess.user.user_id);
            if delete_workspaces.contains(&active_ws) {
                result.active_workspace_removed = true;
            } else if let Some(fresher) = self
                .sync
                .global
                .cached_server_sessions
                .iter()
                .find(|s| cloud_account_cache_key(&s.server_url, &s.user.user_id) == active_key)
                && (fresher.access_token != active_sess.access_token
                    || fresher.refresh_token != active_sess.refresh_token
                    || fresher.user != active_sess.user)
                && fresher.last_auth_ms >= active_sess.last_auth_ms
            {
                *active_sess = fresher.clone();
                result.rotated_tokens_adopted = true;
                result.changed_ui = true;
            }
        } else if let Some(ws_key) = self.active_web_workspace_key()
            && delete_workspaces.contains(&ws_key)
        {
            result.active_workspace_removed = true;
        }

        if self.sync.global.local_profiles.len() != prev_profiles
            || self.sync.global.remembered_server_accounts.len() != prev_remembered
            || self.sync.global.cached_server_sessions != prev_sessions
            || self.sync.global.server_url != prev_server_url
            || self.sync.global.server_configured != prev_server_configured
            || self.sync.global.sync_theme != prev_sync_theme
            || self.sync.global.sync_toolbar_position != prev_sync_toolbar
            || self.sync.global.sync_ui_scale != prev_sync_ui_scale
            || self.sync.global.sync_session_state != prev_sync_session_state
        {
            result.changed_ui = true;
        }
        self.sync.web_tracker.last_global_json = serde_json::to_string(&self.sync.global).ok();
    }

    fn find_or_insert_inactive_bundle_mut(
        &mut self,
        ws_key: &str,
        allow_create: bool,
    ) -> Option<&mut CachedLibraryBundle> {
        if let Some(pid) = ws_key.strip_prefix("local:") {
            if allow_create {
                return Some(
                    self.sync
                        .web_local_bundles
                        .entry(pid.to_string())
                        .or_default(),
                );
            }
            return self.sync.web_local_bundles.get_mut(pid);
        }
        if let Some(acct_key) = ws_key.strip_prefix("cloud:") {
            if allow_create {
                return Some(
                    self.sync
                        .web_cloud_bundles
                        .entry(acct_key.to_string())
                        .or_default(),
                );
            }
            return self.sync.web_cloud_bundles.get_mut(acct_key);
        }
        None
    }

    fn apply_remote_inactive_workspace_patch(
        &mut self,
        patch: &WebStorageRemotePatch,
        active_ws_key: Option<&str>,
    ) {
        let mut keys: HashSet<String> = HashSet::new();
        keys.extend(patch.delete_workspaces.iter().cloned());
        keys.extend(patch.put_workspaces.keys().cloned());
        keys.extend(patch.put_notebooks.keys().map(|(ws, _)| ws.clone()));
        keys.extend(patch.delete_notebooks.iter().map(|(ws, _)| ws.clone()));
        keys.extend(patch.put_trash.keys().map(|(ws, _)| ws.clone()));
        keys.extend(patch.delete_trash.iter().map(|(ws, _)| ws.clone()));

        for ws_key in keys {
            if active_ws_key == Some(ws_key.as_str()) {
                continue;
            }
            if patch.delete_workspaces.contains(&ws_key) {
                if let Some(pid) = ws_key.strip_prefix("local:") {
                    self.sync.web_local_bundles.remove(pid);
                } else if let Some(acct_key) = ws_key.strip_prefix("cloud:") {
                    self.sync.web_cloud_bundles.remove(acct_key);
                }
                self.sync.web_tracker.workspaces.remove(&ws_key);
                self.sync
                    .web_tracker
                    .applied_revisions
                    .workspaces
                    .remove(&ws_key);
                continue;
            }
            let meta_opt = patch.put_workspaces.get(&ws_key).filter(|_| {
                let inc_meta = patch.revisions.workspace_meta_rev(&ws_key);
                let applied_meta = self
                    .sync
                    .web_tracker
                    .applied_revisions
                    .workspace_meta_rev(&ws_key);
                inc_meta == 0 || inc_meta > applied_meta
            });
            let applied_revs = self.sync.web_tracker.applied_revisions.clone();
            let Some(bundle) = self.find_or_insert_inactive_bundle_mut(&ws_key, meta_opt.is_some())
            else {
                continue;
            };
            if let Some(meta) = meta_opt {
                bundle.prefs = meta.prefs.clone();
                bundle.manifest = merge_manifests_monotonically(&bundle.manifest, &meta.manifest);
                bundle.active_notebook = meta.active_notebook;
                bundle.prefs_dirty_pending = meta.prefs_dirty_pending;
                bundle.last_dirty_at_ms = meta.last_dirty_at_ms;
            }
            for ((del_ws, del_nb), _) in patch
                .delete_notebooks
                .iter()
                .filter(|(ws, _)| ws == &ws_key)
                .map(|k| (k, ()))
            {
                let _ = del_ws;
                bundle
                    .notebooks
                    .retain(|d| sanitize_notebook_id(&d.id) != *del_nb);
            }
            for ((put_ws, put_nb), incoming_doc) in &patch.put_notebooks {
                if put_ws != &ws_key {
                    continue;
                }
                let inc_nb_rev = patch.revisions.notebook_rev(put_ws, put_nb);
                let applied_nb_rev = applied_revs.notebook_rev(put_ws, put_nb);
                if inc_nb_rev > 0 && inc_nb_rev <= applied_nb_rev {
                    continue;
                }
                let mut doc = incoming_doc.clone();
                doc.sync_active_to_pages();
                doc.load_active_from_pages();
                if let Some(existing) = bundle
                    .notebooks
                    .iter_mut()
                    .find(|d| sanitize_notebook_id(&d.id) == *put_nb)
                {
                    *existing = doc;
                } else if bundle.notebooks.len() < MAX_NOTEBOOKS {
                    bundle.notebooks.push(doc);
                }
            }
            if let Some(meta) = meta_opt {
                reorder_bundle_notebooks(bundle, &meta.notebook_ids);
            }
            apply_remote_trash_to_inactive_bundle(bundle, &ws_key, patch);
            if !bundle.notebooks.is_empty() {
                bundle.active_notebook = bundle.active_notebook.min(bundle.notebooks.len() - 1);
            } else {
                bundle.active_notebook = 0;
            }
        }
    }

    fn is_slot_dirty_for_web_merge(&self, ws_key: &str, idx: usize, nb_id: &str) -> bool {
        let slot_dirty = self.library.slot_dirty.get(idx).copied().unwrap_or(false);
        let edit_gen = self.sync.slot_edit_gen.get(idx).copied().unwrap_or(0);
        let tws = self.sync.web_tracker.workspaces.get(ws_key);
        let dispatched_gen = tws.and_then(|w| w.notebooks.get(nb_id)).copied();
        let committed_gen = tws.and_then(|w| w.committed_notebooks.get(nb_id)).copied();
        slot_dirty || dispatched_gen != Some(edit_gen) || committed_gen != Some(edit_gen)
    }

    fn apply_remote_active_workspace_patch(
        &mut self,
        ws_key: &str,
        patch: &WebStorageRemotePatch,
        result: &mut WebRemotePatchResult,
    ) {
        self.ensure_active_web_ids();

        for (del_ws, del_nb) in &patch.delete_notebooks {
            if del_ws == ws_key {
                self.remove_clean_notebook_by_id_for_remote_patch(ws_key, del_nb, result);
            }
        }

        let mut nb_puts: Vec<(&String, &Document)> = patch
            .put_notebooks
            .iter()
            .filter(|((ws, _), _)| ws == ws_key)
            .map(|((_, id), doc)| (id, doc))
            .collect();
        nb_puts.sort_by_key(|(a, _)| *a);
        for (nb_id, doc) in nb_puts {
            let inc_nb_rev = patch.revisions.notebook_rev(ws_key, nb_id);
            self.apply_remote_notebook_to_active_workspace(
                ws_key,
                nb_id,
                inc_nb_rev,
                doc.clone(),
                result,
            );
        }

        if let Some(meta) = patch.put_workspaces.get(ws_key) {
            let inc_meta_rev = patch.revisions.workspace_meta_rev(ws_key);
            let applied_meta_rev = self
                .sync
                .web_tracker
                .applied_revisions
                .workspace_meta_rev(ws_key);
            if inc_meta_rev == 0 || inc_meta_rev > applied_meta_rev {
                self.apply_remote_active_workspace_meta(ws_key, meta, result);
            }
        }

        self.apply_remote_trash_to_active_workspace(ws_key, patch, result);
        self.sync
            .web_tracker
            .workspaces
            .entry(ws_key.to_string())
            .or_default();
        if !result.needs_writeback {
            self.refresh_web_tracker_after_remote_patch(ws_key);
        }
    }

    fn remove_clean_notebook_by_id_for_remote_patch(
        &mut self,
        ws_key: &str,
        nb_id: &str,
        result: &mut WebRemotePatchResult,
    ) {
        let Some(idx) = self.find_slot_by_id(nb_id) else {
            return;
        };
        if self.is_slot_dirty_for_web_merge(ws_key, idx, nb_id) || self.notebooks.len() <= 1 {
            return;
        }
        let active_id = self
            .notebooks
            .get(self.active_notebook)
            .map(|d| sanitize_notebook_id(&d.id));
        self.notebooks.remove(idx);
        self.library.remove_slot(idx);
        if idx < self.sync.slot_ids.len() {
            self.sync.slot_ids.remove(idx);
        }
        if idx < self.sync.slot_dirty_hash.len() {
            self.sync.slot_dirty_hash.remove(idx);
        }
        if idx < self.sync.slot_placeholder_blank.len() {
            self.sync.slot_placeholder_blank.remove(idx);
        }
        if idx < self.sync.slot_edit_gen.len() {
            self.sync.slot_edit_gen.remove(idx);
        }
        if active_id.as_deref() == Some(nb_id) {
            self.active_notebook = idx.min(self.notebooks.len().saturating_sub(1));
            self.doc = Arc::clone(&self.notebooks[self.active_notebook]);
            self.history.clear();
            result.active_doc_changed = true;
            result.active_doc_content_changed = true;
        } else if let Some(ref prev_id) = active_id
            && let Some(new_idx) = self.find_slot_by_id(prev_id)
        {
            self.active_notebook = new_idx;
        }
        if let Some(tws) = self.sync.web_tracker.workspaces.get_mut(ws_key) {
            tws.notebooks.remove(nb_id);
            tws.committed_notebooks.remove(nb_id);
            tws.notebook_bases.remove(nb_id);
        }
        result.changed_ui = true;
    }

    fn apply_remote_notebook_to_active_workspace(
        &mut self,
        ws_key: &str,
        nb_id: &str,
        inc_nb_rev: u64,
        mut incoming: Document,
        result: &mut WebRemotePatchResult,
    ) {
        let applied_nb_rev = self
            .sync
            .web_tracker
            .applied_revisions
            .notebook_rev(ws_key, nb_id);
        if inc_nb_rev > 0 && inc_nb_rev <= applied_nb_rev {
            return;
        }

        incoming.id = sanitize_notebook_id(nb_id);
        incoming.sync_active_to_pages();
        incoming.load_active_from_pages();

        if let Some(idx) = self.find_slot_by_id(nb_id) {
            reuse_unchanged_attachment_arcs(
                &self.notebooks[idx],
                &mut incoming,
                &mut self.sync.web_tracker.hash_cache,
            );
            let local_dirty = self.is_slot_dirty_for_web_merge(ws_key, idx, nb_id);
            if !local_dirty {
                self.apply_clean_remote_notebook_slot(ws_key, idx, nb_id, incoming, result);
            } else {
                self.apply_dirty_remote_notebook_slot(ws_key, idx, nb_id, incoming, result);
            }
            return;
        }

        if self.notebooks.len() >= MAX_NOTEBOOKS {
            return;
        }
        let base = document_merge_base_from_doc(&incoming);
        self.notebooks.push(Arc::new(incoming));
        self.library.sync_len(self.notebooks.len());
        self.sync.slot_ids.push(nb_id.to_string());
        self.sync.slot_dirty_hash.push(false);
        self.sync.slot_placeholder_blank.push(false);
        self.sync.slot_edit_gen.push(0);
        let tws = self
            .sync
            .web_tracker
            .workspaces
            .entry(ws_key.to_string())
            .or_default();
        tws.notebooks.insert(nb_id.to_string(), 0);
        tws.committed_notebooks.insert(nb_id.to_string(), 0);
        tws.notebook_bases.insert(nb_id.to_string(), base);
        result.changed_ui = true;
    }

    fn apply_clean_remote_notebook_slot(
        &mut self,
        ws_key: &str,
        idx: usize,
        nb_id: &str,
        mut incoming: Document,
        result: &mut WebRemotePatchResult,
    ) {
        let prev_hash = canonical_document_hash(&self.notebooks[idx]);
        let next_hash = canonical_document_hash(&incoming);
        let content_changed = prev_hash != next_hash;
        let new_base = document_merge_base_from_doc(&incoming);

        if idx == self.active_notebook {
            let keep_page = self
                .doc
                .active_page_index()
                .min(incoming.page_count().saturating_sub(1));
            incoming.select_page(keep_page);
        }
        self.notebooks[idx] = Arc::new(incoming);
        self.library.sync_len(self.notebooks.len());
        self.library.slot_dirty[idx] = false;
        self.library.slot_view_dirty[idx] = false;
        self.sync.slot_placeholder_blank[idx] = false;

        if idx == self.active_notebook {
            self.doc = Arc::clone(&self.notebooks[idx]);
            if content_changed {
                self.history.clear();
                result.active_doc_content_changed = true;
            }
            result.active_doc_changed = true;
        }
        let edit_gen = self.sync.slot_edit_gen.get(idx).copied().unwrap_or(0);
        let tws = self
            .sync
            .web_tracker
            .workspaces
            .entry(ws_key.to_string())
            .or_default();
        tws.notebooks.insert(nb_id.to_string(), edit_gen);
        tws.committed_notebooks.insert(nb_id.to_string(), edit_gen);
        tws.notebook_bases.insert(nb_id.to_string(), new_base);
        result.changed_ui = true;
    }

    fn apply_dirty_remote_notebook_slot(
        &mut self,
        ws_key: &str,
        idx: usize,
        nb_id: &str,
        incoming: Document,
        result: &mut WebRemotePatchResult,
    ) {
        let base = self
            .sync
            .web_tracker
            .workspaces
            .get(ws_key)
            .and_then(|w| w.notebook_bases.get(nb_id))
            .cloned()
            .unwrap_or_default();
        let incoming_base = document_merge_base_from_doc(&incoming);
        let prev_hash = canonical_document_hash(&self.notebooks[idx]);

        match merge_documents_three_way(&self.notebooks[idx], &incoming, &base) {
            MergeDecision::FastForward(_) => {
                self.apply_clean_remote_notebook_slot(ws_key, idx, nb_id, incoming, result);
            }
            MergeDecision::Merged { mut doc, .. } => {
                doc.sync_active_to_pages();
                doc.load_active_from_pages();
                reuse_unchanged_attachment_arcs(
                    &self.notebooks[idx],
                    &mut doc,
                    &mut self.sync.web_tracker.hash_cache,
                );
                let content_changed = canonical_document_hash(&doc) != prev_hash;
                self.install_remote_doc_at_slot(idx, doc, content_changed);
                self.sync.slot_dirty_hash[idx] = true;
                self.note_dirty_clock_at(now_unix_ms());
                let tws = self
                    .sync
                    .web_tracker
                    .workspaces
                    .entry(ws_key.to_string())
                    .or_default();
                tws.notebook_bases.insert(nb_id.to_string(), incoming_base);
                result.changed_ui = true;
                result.needs_writeback = true;
                if idx == self.active_notebook {
                    result.active_doc_changed = true;
                    result.active_doc_content_changed |= content_changed;
                }
            }
            MergeDecision::Conflict => {
                let local_work = (*self.notebooks[idx]).clone();
                self.install_remote_doc_at_slot(idx, incoming, true);
                self.sync.slot_dirty_hash[idx] = false;
                let _ = self.append_conflict_copy_notebook(local_work);
                let tws = self
                    .sync
                    .web_tracker
                    .workspaces
                    .entry(ws_key.to_string())
                    .or_default();
                tws.notebook_bases.insert(nb_id.to_string(), incoming_base);
                result.changed_ui = true;
                result.needs_writeback = true;
                if idx == self.active_notebook {
                    result.active_doc_changed = true;
                    result.active_doc_content_changed = true;
                }
            }
        }
    }

    fn apply_remote_active_workspace_meta(
        &mut self,
        ws_key: &str,
        meta: &WebWorkspaceMetaSnapshot,
        result: &mut WebRemotePatchResult,
    ) {
        self.sync.manifest = merge_manifests_monotonically(&self.sync.manifest, &meta.manifest);
        self.sync
            .slot_dirty_hash
            .resize(self.notebooks.len(), false);
        for (idx, doc) in self.notebooks.iter().enumerate() {
            let nb_id = sanitize_notebook_id(&doc.id);
            if !self.is_slot_dirty_for_web_merge(ws_key, idx, &nb_id)
                && let Some(m) = self.sync.manifest.meta(&nb_id)
            {
                self.sync.slot_dirty_hash[idx] = m.cloud_dirty;
            }
        }

        if meta.prefs != self.prefs {
            if !self.sync.prefs_dirty_pending {
                merge_studio_prefs(&mut self.prefs, meta.prefs.clone(), true);
                result.changed_ui = true;
            } else {
                merge_studio_prefs(&mut self.prefs, meta.prefs.clone(), false);
                result.needs_writeback = true;
                result.changed_ui = true;
            }
        }

        if !self.sync.manifest.prefs_dirty && !self.sync.prefs_dirty_pending {
            self.sync.prefs_dirty_pending = meta.prefs_dirty_pending;
        }
        self.sync_reconcile_folders();

        if reorder_active_session_notebooks(self, &meta.notebook_ids) {
            result.changed_ui = true;
        }
    }

    fn apply_remote_trash_to_active_workspace(
        &mut self,
        ws_key: &str,
        patch: &WebStorageRemotePatch,
        result: &mut WebRemotePatchResult,
    ) {
        let before_len = self.trashed_notebooks.len();
        self.trashed_notebooks.retain(|entry| {
            !patch
                .delete_trash
                .contains(&(ws_key.to_string(), entry.trash_id.clone()))
        });
        if self.trashed_notebooks.len() != before_len {
            result.changed_ui = true;
        }

        for ((put_ws, tid), (deleted_at_ms, doc)) in &patch.put_trash {
            if put_ws != ws_key {
                continue;
            }
            if let Some(existing) = self
                .trashed_notebooks
                .iter_mut()
                .find(|e| e.trash_id == *tid)
            {
                existing.deleted_at_ms = existing.deleted_at_ms.max(*deleted_at_ms);
                existing.doc = Arc::new(doc.clone());
            } else {
                self.trashed_notebooks.push(TrashedNotebook {
                    trash_id: tid.clone(),
                    doc: Arc::new(doc.clone()),
                    deleted_at_ms: *deleted_at_ms,
                    path: None,
                });
            }
            result.changed_ui = true;
        }
    }

    fn refresh_web_tracker_after_remote_patch(&mut self, ws_key: &str) {
        let meta = self.build_active_web_meta_snapshot();
        self.sync.web_tracker.last_theme = Some(self.prefs.theme);
        self.sync.web_tracker.last_global_json = serde_json::to_string(&self.sync.global).ok();
        let diff_keys =
            detached_workspace_diff_keys(&meta, &mut self.sync.web_tracker.hash_cache).ok();
        let tws = self
            .sync
            .web_tracker
            .workspaces
            .entry(ws_key.to_string())
            .or_default();
        if let Some((meta_json, structural_json)) = diff_keys {
            tws.last_meta_json = Some(meta_json);
            tws.last_structural_json = Some(structural_json);
        }
        tws.trash_ids = self
            .trashed_notebooks
            .iter()
            .map(|t| t.trash_id.clone())
            .collect();
    }

    /// Fast O(1) check for queued web storage deltas or dirty open notebooks (no serialization).
    #[must_use]
    pub fn has_queued_web_delta(&self) -> bool {
        self.sync.web_cache_enabled
            && (!self.sync.pending_web_delta.is_empty() || self.library.has_dirty())
    }

    /// Returns `true` when any in-memory or queued web storage changes have not yet been drained
    /// via [`Session::take_web_storage_delta`].
    #[must_use]
    pub fn has_pending_web_storage_changes(&self) -> bool {
        if !self.sync.web_cache_enabled {
            return false;
        }
        if !self.sync.pending_web_delta.is_empty() || self.library.has_dirty() {
            return true;
        }
        if let Ok(global_json) = serde_json::to_string(&self.sync.global)
            && self.sync.web_tracker.last_global_json.as_deref() != Some(global_json.as_str())
        {
            return true;
        }
        let Some(ws_key) = self.active_web_workspace_key() else {
            return false;
        };
        if self.sync.web_tracker.last_theme != Some(self.prefs.theme) {
            return true;
        }
        let Some(tracked_ws) = self.sync.web_tracker.workspaces.get(&ws_key) else {
            return true;
        };
        if self.notebooks.len() != tracked_ws.notebooks.len()
            || self.trashed_notebooks.len() != tracked_ws.trash_ids.len()
        {
            return true;
        }
        for (idx, doc) in self.notebooks.iter().enumerate() {
            let nb_id = sanitize_notebook_id(&doc.id);
            let edit_gen = self.sync.slot_edit_gen.get(idx).copied().unwrap_or(0);
            if tracked_ws.notebooks.get(&nb_id).copied() != Some(edit_gen) {
                return true;
            }
        }
        for entry in &self.trashed_notebooks {
            if entry.trash_id.trim().is_empty() || !tracked_ws.trash_ids.contains(&entry.trash_id) {
                return true;
            }
        }
        false
    }

    /// Captures all pending active-workspace mutations and drains the accumulated [`WebStorageDelta`]
    /// for asynchronous IndexedDB persistence.
    pub fn take_web_storage_delta(&mut self, force_urgent: bool) -> WebStorageDelta {
        self.capture_active_web_delta_into_pending(force_urgent);
        std::mem::take(&mut self.sync.pending_web_delta)
    }

    /// Re-queues a failed [`WebStorageDelta`] into the session's pending queue without discarding
    /// unsaved work.
    pub fn requeue_web_storage_delta(&mut self, failed: WebStorageDelta) {
        if !self.sync.web_cache_enabled || failed.is_empty() {
            return;
        }
        let mut combined = failed;
        let current = std::mem::take(&mut self.sync.pending_web_delta);
        combined.merge(current);
        self.sync.pending_web_delta = combined;
    }

    /// Returns the full active-workspace trash retention period in milliseconds (30 days).
    #[must_use]
    pub const fn trash_retention_ms() -> i64 {
        30 * 24 * 60 * 60 * 1000
    }
}

pub(crate) fn trashed_to_cached_entry(entry: &TrashedNotebook) -> CachedTrashEntry {
    CachedTrashEntry {
        trash_id: entry.trash_id.clone(),
        doc: (*entry.doc).clone(),
        deleted_at_ms: entry.deleted_at_ms,
    }
}

fn apply_remote_trash_to_inactive_bundle(
    bundle: &mut CachedLibraryBundle,
    ws_key: &str,
    patch: &WebStorageRemotePatch,
) {
    bundle.trash.retain(|e| {
        !patch
            .delete_trash
            .contains(&(ws_key.to_string(), e.trash_id.clone()))
    });
    for ((put_ws, tid), (deleted_at_ms, doc)) in &patch.put_trash {
        if put_ws != ws_key {
            continue;
        }
        if let Some(cur) = bundle.trash.iter_mut().find(|e| e.trash_id == *tid) {
            cur.deleted_at_ms = cur.deleted_at_ms.max(*deleted_at_ms);
            cur.doc = doc.clone();
        } else {
            bundle.trash.push(CachedTrashEntry {
                trash_id: tid.clone(),
                doc: doc.clone(),
                deleted_at_ms: *deleted_at_ms,
            });
        }
    }
}

fn reorder_bundle_notebooks(bundle: &mut CachedLibraryBundle, target_order: &[String]) {
    let mut by_id: HashMap<String, Document> = HashMap::with_capacity(bundle.notebooks.len());
    let mut current_order = Vec::with_capacity(bundle.notebooks.len());
    for doc in bundle.notebooks.drain(..) {
        let id = sanitize_notebook_id(&doc.id);
        current_order.push(id.clone());
        by_id.insert(id, doc);
    }
    let mut reordered = Vec::with_capacity(by_id.len());
    let mut reordered_ids = Vec::with_capacity(by_id.len());
    for id in target_order {
        if let Some(doc) = by_id.remove(id) {
            reordered_ids.push(id.clone());
            reordered.push(doc);
        }
    }
    for id in current_order {
        if let Some(doc) = by_id.remove(&id) {
            reordered_ids.push(id);
            reordered.push(doc);
        }
    }
    bundle.notebooks = reordered;
    bundle.slot_ids = reordered_ids;
    bundle.slot_dirty_hash.resize(bundle.notebooks.len(), false);
    bundle
        .slot_placeholder_blank
        .resize(bundle.notebooks.len(), false);
}

fn reorder_active_session_notebooks(session: &mut Session, target_order: &[String]) -> bool {
    let n = session.notebooks.len();
    if n <= 1 {
        return false;
    }
    let mut cur_ids: Vec<String> = session
        .notebooks
        .iter()
        .map(|d| sanitize_notebook_id(&d.id))
        .collect();
    let mut desired_ids: Vec<String> = Vec::with_capacity(n);
    let mut seen: HashSet<String> = HashSet::with_capacity(n);
    for id in target_order {
        if cur_ids.iter().any(|c| c == id) && seen.insert(id.clone()) {
            desired_ids.push(id.clone());
        }
    }
    for id in &cur_ids {
        if seen.insert(id.clone()) {
            desired_ids.push(id.clone());
        }
    }
    if desired_ids == cur_ids {
        return false;
    }

    let prev_active_id = cur_ids.get(session.active_notebook).cloned();
    session.library.sync_len(n);
    session.sync.slot_ids.resize_with(n, String::new);
    session.sync.slot_dirty_hash.resize(n, false);
    session.sync.slot_placeholder_blank.resize(n, false);
    session.sync.slot_edit_gen.resize(n, 0);

    let docs = std::mem::take(&mut session.notebooks);
    let mut slot_dirty = std::mem::take(&mut session.library.slot_dirty);
    let mut slot_view_dirty = std::mem::take(&mut session.library.slot_view_dirty);
    let mut slot_ids = std::mem::take(&mut session.sync.slot_ids);
    let mut dirty_hash = std::mem::take(&mut session.sync.slot_dirty_hash);
    let mut placeholder = std::mem::take(&mut session.sync.slot_placeholder_blank);
    let mut edit_gen = std::mem::take(&mut session.sync.slot_edit_gen);

    let mut pos_by_id: HashMap<String, usize> = HashMap::with_capacity(n);
    for (idx, id) in cur_ids.drain(..).enumerate() {
        pos_by_id.entry(id).or_insert(idx);
    }

    let mut new_docs = Vec::with_capacity(n);
    for target_id in &desired_ids {
        if let Some(old_idx) = pos_by_id.remove(target_id) {
            new_docs.push(Arc::clone(&docs[old_idx]));
            session.library.slot_dirty.push(slot_dirty[old_idx]);
            session
                .library
                .slot_view_dirty
                .push(slot_view_dirty[old_idx]);
            session
                .sync
                .slot_ids
                .push(std::mem::take(&mut slot_ids[old_idx]));
            session.sync.slot_dirty_hash.push(dirty_hash[old_idx]);
            session
                .sync
                .slot_placeholder_blank
                .push(placeholder[old_idx]);
            session.sync.slot_edit_gen.push(edit_gen[old_idx]);
        }
    }
    slot_dirty.clear();
    slot_view_dirty.clear();
    dirty_hash.clear();
    placeholder.clear();
    edit_gen.clear();

    session.notebooks = new_docs;
    if let Some(ref aid) = prev_active_id
        && let Some(new_idx) = session.find_slot_by_id(aid)
    {
        session.active_notebook = new_idx;
    } else {
        session.active_notebook = session
            .active_notebook
            .min(session.notebooks.len().saturating_sub(1));
    }
    if let Some(active_doc) = session.notebooks.get(session.active_notebook) {
        session.doc = Arc::clone(active_doc);
    }
    true
}

/// Encrypted Web IndexedDB wrapper tag (`PCWE` + base64 `PCE1` envelope) used for `cloud:*`
/// workspaces, notebooks, and blobs so browser storage never holds plaintext synced data.
pub const WEB_ENCRYPTED_TEXT_PREFIX: &str = "PCWE1:";

/// Returns `true` when a serialized IndexedDB workspace JSON string is wrapped in an encrypted
/// `PCWE1:` envelope rather than plaintext JSON.
#[must_use]
pub fn is_encrypted_web_workspace_json(raw: &str) -> bool {
    raw.starts_with(WEB_ENCRYPTED_TEXT_PREFIX)
}

/// Returns `true` when raw IndexedDB notebook/blob bytes carry the binary `PCE1` envelope header.
#[must_use]
pub fn is_encrypted_web_bytes(raw: &[u8]) -> bool {
    papercraft_sync::is_pce1_envelope(raw)
}

/// Encrypts a detached workspace JSON string for a `CloudUser` account into `PCWE1:<base64>`.
pub fn encode_encrypted_workspace_json(
    key_ctx: &papercraft_sync::AccountKeyContext,
    workspace_key: &str,
    plaintext_json: &str,
) -> Result<String, String> {
    use base64::Engine as _;
    let sealed = key_ctx
        .seal(
            papercraft_sync::ArtifactKind::WebWorkspaceMeta,
            workspace_key,
            plaintext_json.as_bytes(),
        )
        .map_err(|e| e.to_string())?;
    Ok(format!(
        "{WEB_ENCRYPTED_TEXT_PREFIX}{}",
        base64::engine::general_purpose::STANDARD.encode(sealed)
    ))
}

/// Decrypts a `PCWE1:<base64>` workspace JSON string back into plaintext detached workspace JSON.
pub fn decode_encrypted_workspace_json(
    key_ctx: &papercraft_sync::AccountKeyContext,
    workspace_key: &str,
    wrapped: &str,
) -> Result<String, String> {
    use base64::Engine as _;
    let Some(b64) = wrapped.strip_prefix(WEB_ENCRYPTED_TEXT_PREFIX) else {
        return Ok(wrapped.to_string());
    };
    let raw = base64::engine::general_purpose::STANDARD
        .decode(b64)
        .map_err(|e| format!("corrupt encrypted workspace envelope: {e}"))?;
    let plain = key_ctx
        .open(
            papercraft_sync::ArtifactKind::WebWorkspaceMeta,
            workspace_key,
            &raw,
        )
        .map_err(|e| e.to_string())?;
    String::from_utf8(plain).map_err(|e| format!("invalid UTF-8 in decrypted workspace: {e}"))
}

/// Encrypts detached notebook bytes (`PCDB`) into a `PCE1` binary envelope for IndexedDB.
pub fn encode_encrypted_notebook_bytes(
    key_ctx: &papercraft_sync::AccountKeyContext,
    scoped_key: &str,
    detached_bytes: &[u8],
) -> Result<Vec<u8>, String> {
    key_ctx
        .seal(
            papercraft_sync::ArtifactKind::WebNotebook,
            scoped_key,
            detached_bytes,
        )
        .map_err(|e| e.to_string())
}

/// Decrypts a `PCE1`-wrapped IndexedDB notebook entry back into `PCDB` detached bytes.
pub fn decode_encrypted_notebook_bytes(
    key_ctx: &papercraft_sync::AccountKeyContext,
    scoped_key: &str,
    raw: &[u8],
) -> Result<Vec<u8>, String> {
    if !papercraft_sync::is_pce1_envelope(raw) {
        return Ok(raw.to_vec());
    }
    key_ctx
        .open(papercraft_sync::ArtifactKind::WebNotebook, scoped_key, raw)
        .map_err(|e| e.to_string())
}

/// Returns the account-scoped keyed blob ID preventing cross-account blob hash correlation in IDB.
#[must_use]
pub fn encrypted_web_blob_id(
    key_ctx: &papercraft_sync::AccountKeyContext,
    plain_sha256_hex: &str,
) -> String {
    papercraft_sync::keyed_blob_id(key_ctx, plain_sha256_hex)
}

/// Encrypts a deduplicated attachment blob into a `PCE1` envelope bound to `blob_key_id`.
pub fn encode_encrypted_blob_bytes(
    key_ctx: &papercraft_sync::AccountKeyContext,
    blob_key_id: &str,
    plaintext_bytes: &[u8],
) -> Result<Vec<u8>, String> {
    key_ctx
        .seal(
            papercraft_sync::ArtifactKind::WebBlob,
            blob_key_id,
            plaintext_bytes,
        )
        .map_err(|e| e.to_string())
}

/// Decrypts a `PCE1`-wrapped attachment blob bound to `blob_key_id`.
pub fn decode_encrypted_blob_bytes(
    key_ctx: &papercraft_sync::AccountKeyContext,
    blob_key_id: &str,
    raw: &[u8],
) -> Result<Vec<u8>, String> {
    if !papercraft_sync::is_pce1_envelope(raw) {
        return Ok(raw.to_vec());
    }
    key_ctx
        .open(papercraft_sync::ArtifactKind::WebBlob, blob_key_id, raw)
        .map_err(|e| e.to_string())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use papercraft_doc::{
        EmbeddedImageTemplate, EmbeddedPdf, InkStroke, PageImage, PaperColor, PaperTemplate,
        PdfPageBackdrop, PenSettings, SavedElement, StrokeSample,
    };
    use papercraft_format::{load_package_bytes, save_package_bytes};
    use papercraft_sync::SyncCycleDriver;
    use papercraft_sync_protocol::{
        RemoteNotebookRecord, SyncPullResponse, UserProfile, canonical_document_body_hash,
        canonical_document_hash, canonical_document_meta_hash,
    };
    use serde_json::json;

    fn sample_pdf_bytes(tag: u8) -> Arc<Vec<u8>> {
        let mut bytes = b"%PDF-1.4\n%".to_vec();
        bytes.resize(32 * 1024, tag);
        bytes.extend_from_slice(b"\n%%EOF\n");
        Arc::new(bytes)
    }

    fn sample_png_bytes(tag: u8) -> Arc<Vec<u8>> {
        let mut bytes = vec![
            137u8, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, b'I', b'H', b'D', b'R',
        ];
        bytes.resize(4096, tag);
        Arc::new(bytes)
    }

    fn build_rich_test_doc(id: &str, title: &str) -> Document {
        let mut doc = Document::new(1000, 1400);
        doc.id = id.to_string();
        doc.title = title.to_string();
        doc.paper_template = PaperTemplate::Grid;
        doc.paper_color = PaperColor::WarmCream;
        let pdf = sample_pdf_bytes(b'P');
        let tpl = sample_png_bytes(b'T');
        let page_img = sample_png_bytes(b'I');
        doc.pdf_documents.push(EmbeddedPdf {
            name: "Lecture.pdf".to_string(),
            bytes: pdf,
        });
        doc.image_templates.push(EmbeddedImageTemplate {
            name: "GridBG".to_string(),
            png_bytes: tpl,
        });
        doc.pdf_backdrop = Some(PdfPageBackdrop {
            pdf_index: 0,
            page_index: 2,
        });
        let stroke_id = doc.alloc_stroke_id();
        let pts = vec![
            StrokeSample::from_xy_pressure(20.0, 30.0, 0.5),
            StrokeSample::from_xy_pressure(140.0, 90.0, 0.8),
        ];
        doc.strokes.push(Arc::new(InkStroke::new(
            stroke_id,
            PenSettings::fountain_pen(),
            pts.clone(),
            pts,
        )));
        doc.images.push(Arc::new(PageImage {
            x: 50.0,
            y: 60.0,
            width: 200.0,
            height: 150.0,
            angle_degrees: 12.0,
            pixel_width: 400,
            pixel_height: 300,
            png_bytes: page_img,
            svg_bytes: Arc::new(Vec::new()),
            math: None,
            z_order: 5,
            group_id: 0,
        }));
        doc.sync_active_to_pages();
        doc.add_page(None, None).unwrap();
        doc.custom_image_backdrop = Some(0);
        doc.sync_active_to_pages();
        doc.select_page(0);
        doc
    }

    fn persist_delta_into_fake_idb(
        delta: WebStorageDelta,
        cache: &mut BlobHashCache,
        meta_global: &mut Option<GlobalSyncState>,
        workspaces: &mut HashMap<String, String>,
        notebooks: &mut HashMap<String, Vec<u8>>,
        trash: &mut HashMap<String, (i64, Vec<u8>)>,
        blobs: &mut HashMap<String, Arc<Vec<u8>>>,
    ) {
        if let Some(g) = delta.global {
            *meta_global = Some(g);
        }
        for ws_key in delta.delete_workspaces {
            workspaces.remove(&ws_key);
            let prefix = format!("{ws_key}::");
            notebooks.retain(|k, _| !k.starts_with(&prefix));
            trash.retain(|k, _| !k.starts_with(&prefix));
        }
        let known: HashSet<String> = blobs.keys().cloned().collect();
        for (ws_key, ws_meta) in delta.put_workspaces {
            let (ws_json, new_blobs) = encode_detached_workspace(&ws_meta, cache, &known).unwrap();
            for (h, b) in new_blobs {
                blobs.insert(h, b);
            }
            workspaces.insert(ws_key, ws_json);
        }
        for (ws_key, nb_id) in delta.delete_notebooks {
            notebooks.remove(&scoped_item_key(&ws_key, &nb_id));
        }
        for ((ws_key, nb_id), doc) in delta.put_notebooks {
            let known_now: HashSet<String> = blobs.keys().cloned().collect();
            let (bytes, new_blobs) = encode_detached_notebook(&doc, cache, &known_now).unwrap();
            for (h, b) in new_blobs {
                blobs.insert(h, b);
            }
            notebooks.insert(scoped_item_key(&ws_key, &nb_id), bytes);
        }
        for (ws_key, tid) in delta.delete_trash {
            trash.remove(&scoped_item_key(&ws_key, &tid));
        }
        for ((ws_key, tid), (deleted_at_ms, doc)) in delta.put_trash {
            let known_now: HashSet<String> = blobs.keys().cloned().collect();
            let (bytes, new_blobs) = encode_detached_notebook(&doc, cache, &known_now).unwrap();
            for (h, b) in new_blobs {
                blobs.insert(h, b);
            }
            trash.insert(scoped_item_key(&ws_key, &tid), (deleted_at_ms, bytes));
        }
    }

    fn load_state_from_fake_idb(
        global: &GlobalSyncState,
        workspaces: &HashMap<String, String>,
        notebooks: &HashMap<String, Vec<u8>>,
        trash: &HashMap<String, (i64, Vec<u8>)>,
        blobs: &HashMap<String, Arc<Vec<u8>>>,
    ) -> WebStorageLoadedState {
        let mut loaded_ws = Vec::new();
        for (ws_key, ws_json) in workspaces {
            let meta = decode_detached_workspace(ws_json, blobs).unwrap();
            let prefix = format!("{ws_key}::");
            let mut ws_notebooks = HashMap::new();
            for (k, raw) in notebooks {
                if let Some(nb_id) = k.strip_prefix(&prefix) {
                    ws_notebooks.insert(
                        nb_id.to_string(),
                        decode_detached_notebook(raw, blobs).unwrap(),
                    );
                }
            }
            let mut ws_trash = HashMap::new();
            for (k, (ts, raw)) in trash {
                if let Some(tid) = k.strip_prefix(&prefix) {
                    ws_trash.insert(
                        tid.to_string(),
                        (*ts, decode_detached_notebook(raw, blobs).unwrap()),
                    );
                }
            }
            loaded_ws.push(WebStorageLoadedWorkspace {
                workspace_key: ws_key.clone(),
                meta,
                notebooks: ws_notebooks,
                trash: ws_trash,
            });
        }
        WebStorageLoadedState {
            global: global.clone(),
            workspaces: loaded_ws,
            revisions: StorageRevisionRegistry::default(),
        }
    }

    #[test]
    fn detached_notebook_and_workspace_roundtrip_strips_and_rehydrates_blobs() {
        let doc = build_rich_test_doc("nb-rich", "Calculus PDF");
        let mut cache = BlobHashCache::default();
        let known = HashSet::new();

        let (detached_bytes, blobs_vec) =
            encode_detached_notebook(&doc, &mut cache, &known).unwrap();
        assert!(detached_bytes.starts_with(DETACHED_DOC_MAGIC));
        assert_eq!(blobs_vec.len(), 3);
        assert!(
            detached_bytes.len() < 4096,
            "expected detached PCDB body without PDF/PNGs to be small, got {} bytes",
            detached_bytes.len()
        );

        let extracted = extract_detached_notebook_blob_hashes(&detached_bytes);
        assert_eq!(extracted.len(), 3);
        for (h, _) in &blobs_vec {
            assert!(extracted.contains(h));
        }

        // Second encode with populated known_blobs emits zero new blobs.
        let known2: HashSet<String> = blobs_vec.iter().map(|(h, _)| h.clone()).collect();
        let (_, empty_blobs) = encode_detached_notebook(&doc, &mut cache, &known2).unwrap();
        assert!(empty_blobs.is_empty());

        let blob_map: HashMap<String, Arc<Vec<u8>>> = blobs_vec.into_iter().collect();
        let rehydrated = decode_detached_notebook(&detached_bytes, &blob_map).unwrap();
        assert_eq!(rehydrated.id, doc.id);
        assert_eq!(rehydrated.pdf_documents, doc.pdf_documents);
        assert_eq!(rehydrated.image_templates, doc.image_templates);
        assert_eq!(rehydrated.pages[0].pdf_backdrop, doc.pages[0].pdf_backdrop);
        assert_eq!(
            rehydrated.pages[1].custom_image_backdrop,
            doc.pages[1].custom_image_backdrop
        );
        assert_eq!(
            rehydrated.pages[0].images[0].png_bytes,
            doc.pages[0].images[0].png_bytes
        );
        assert_eq!(rehydrated.pages[0].images[0].z_order, 5);

        // Workspace prefs round-trip (custom templates + saved element images).
        let mut prefs = UserStudioConfig::default();
        prefs.custom_templates.push(CustomPaperTemplate {
            id: "tpl-custom".to_string(),
            name: "Exam Sheet".to_string(),
            kind: CustomTemplateKind::Pdf,
            width: 800,
            height: 1000,
            pdf_page_index: 0,
            bytes: sample_pdf_bytes(b'C'),
        });
        prefs.saved_elements.push(SavedElement {
            id: "el-img".to_string(),
            name: "Logo".to_string(),
            built_in: false,
            width: 100.0,
            height: 100.0,
            images: vec![PageImage {
                png_bytes: sample_png_bytes(b'E'),
                ..PageImage::default()
            }],
            ..SavedElement::default()
        });
        let meta = WebWorkspaceMetaSnapshot {
            notebook_ids: vec!["nb-rich".to_string()],
            prefs: prefs.clone(),
            ..Default::default()
        };
        let (ws_json, ws_blobs) = encode_detached_workspace(&meta, &mut cache, &known).unwrap();
        assert_eq!(ws_blobs.len(), 2);
        let ws_hashes = extract_detached_workspace_blob_hashes(&ws_json);
        assert_eq!(ws_hashes.len(), 2);
        let mut all_blobs = blob_map;
        for (h, b) in ws_blobs {
            all_blobs.insert(h, b);
        }
        let decoded_ws = decode_detached_workspace(&ws_json, &all_blobs).unwrap();
        assert_eq!(decoded_ws.prefs.custom_templates, prefs.custom_templates);
        assert_eq!(
            decoded_ws.prefs.saved_elements.last().unwrap().images[0].png_bytes,
            prefs.saved_elements.last().unwrap().images[0].png_bytes
        );
    }

    #[test]
    fn rehydrated_session_exports_complete_pcraft_pcraftpkg_and_sync_payloads() {
        // Safeguard #2: verify zero BlobRef/PCDB leakage into exports or sync push payloads.
        let mut session = Session::open_web_storage(None);
        session.complete_first_access_nickname("Tester").unwrap();
        let acct = papercraft_sync::ActiveAccountSession {
            server_url: "http://127.0.0.1:8787".to_string(),
            user: UserProfile {
                user_id: "u-blob".to_string(),
                username: "blobuser".to_string(),
                email: Some("blob@example.com".to_string()),
                display_name: "Blob User".to_string(),
                created_at_ms: 100,
                must_change_password: false,
                e2ee_state: Default::default(),
                encryption_mode: Default::default(),
            },
            access_token: "tok".to_string(),
            refresh_token: "ref".to_string(),
            access_expires_at_ms: 9_999_999_999_000,
            refresh_expires_at_ms: 9_999_999_999_000,
            device_name: "Web".to_string(),
            last_auth_ms: 100,
            server_id: None,
        };
        let doc = build_rich_test_doc("nb-cloud-rich", "Cloud Rich");
        let expected_pdf = doc.pdf_documents[0].bytes.clone();
        let expected_tpl = doc.image_templates[0].png_bytes.clone();
        let expected_img = doc.pages[0].images[0].png_bytes.clone();

        let pull = SyncPullResponse {
            server_cursor: 1,
            user: acct.user.clone(),
            notebooks: vec![RemoteNotebookRecord {
                notebook_id: doc.id.clone(),
                version: 1,
                cursor: 1,
                deleted: false,
                updated_at_ms: 1000,
                deleted_at_ms: None,
                title: doc.title.clone(),
                content_hash: canonical_document_hash(&doc),
                body_hash: canonical_document_body_hash(&doc),
                meta_hash: canonical_document_meta_hash(&doc),
                meta_updated_at_ms: 1000,
                document: Some(doc),
                encrypted_blob_b64: None,
                ciphertext_sha256: None,
            }],
            folders: Vec::new(),
            studio_prefs: None,
            session_state: None,
            e2ee_state: Default::default(),
            encryption_mode: Default::default(),
            e2ee_key_bundle: None,
        };
        session.enter_online_server_session(acct, pull);
        session.prefs.custom_templates.push(CustomPaperTemplate {
            id: "tpl-sync".to_string(),
            name: "Custom Sync Template".to_string(),
            kind: CustomTemplateKind::Image,
            width: 800,
            height: 1000,
            pdf_page_index: 0,
            bytes: sample_png_bytes(b'S'),
        });
        session.sync_mark_prefs_dirty();

        let delta = session.take_web_storage_delta(true);
        let mut cache = BlobHashCache::default();
        let mut meta_global = None;
        let mut workspaces = HashMap::new();
        let mut notebooks = HashMap::new();
        let mut trash = HashMap::new();
        let mut blobs = HashMap::new();
        persist_delta_into_fake_idb(
            delta,
            &mut cache,
            &mut meta_global,
            &mut workspaces,
            &mut notebooks,
            &mut trash,
            &mut blobs,
        );

        let loaded = load_state_from_fake_idb(
            meta_global.as_ref().unwrap(),
            &workspaces,
            &notebooks,
            &trash,
            &blobs,
        );
        let mut reopened = Session::open_web_storage(Some(loaded));
        assert!(!reopened.has_pending_web_storage_changes());

        // 1. Standalone .pcraft binary export
        let pcraft_bytes = papercraft_format::save_document_bytes(&reopened.doc).unwrap();
        assert!(!pcraft_bytes.starts_with(DETACHED_DOC_MAGIC));
        let decoded_pcraft = load_document_bytes(&pcraft_bytes).unwrap();
        assert_eq!(decoded_pcraft.pdf_documents[0].bytes, expected_pdf);
        assert_eq!(decoded_pcraft.image_templates[0].png_bytes, expected_tpl);
        assert_eq!(decoded_pcraft.pages[0].images[0].png_bytes, expected_img);

        // 2. Complete .pcraftpkg export
        let pkg_bytes = reopened.export_package_bytes().unwrap();
        let decoded_pkg = load_package_bytes(&pkg_bytes).unwrap();
        assert_eq!(
            decoded_pkg.notebooks[0].pdf_documents[0].bytes,
            expected_pdf
        );
        assert_eq!(
            decoded_pkg.prefs.custom_templates[0].bytes,
            sample_png_bytes(b'S')
        );
        let roundtrip_pkg = save_package_bytes(&decoded_pkg).unwrap();
        assert!(!roundtrip_pkg.is_empty());

        // 3. Sync push payload after a local stroke
        reopened
            .execute(
                "stroke.draw",
                &json!({
                    "points": [
                        { "x": 10.0, "y": 10.0, "pressure": 0.5 },
                        { "x": 40.0, "y": 40.0, "pressure": 0.7 }
                    ]
                }),
            )
            .unwrap();
        let batch = reopened.prepare_sync_batch().unwrap();
        let driver = SyncCycleDriver::new(&batch);
        let push_req = driver.next_push_request(&batch).unwrap();
        assert_eq!(push_req.changes.len(), 1);
        let pushed_doc = push_req.changes[0].document.as_ref().unwrap();
        assert_eq!(pushed_doc.pdf_documents[0].bytes, expected_pdf);
        assert_eq!(pushed_doc.image_templates[0].png_bytes, expected_tpl);
        assert_eq!(pushed_doc.pages[0].images[0].png_bytes, expected_img);
    }

    #[test]
    fn granular_delta_emits_only_modified_notebook_and_tracks_trash_and_deletions() {
        let mut session = Session::open_web_storage(None);
        session.complete_first_access_nickname("DeltaUser").unwrap();

        let mut cache = BlobHashCache::default();
        let mut meta_global = None;
        let mut workspaces = HashMap::new();
        let mut notebooks = HashMap::new();
        let mut trash = HashMap::new();
        let mut blobs = HashMap::new();

        let initial = session.take_web_storage_delta(false);
        assert!(!initial.is_empty());
        assert_eq!(initial.put_notebooks.len(), 1);
        persist_delta_into_fake_idb(
            initial,
            &mut cache,
            &mut meta_global,
            &mut workspaces,
            &mut notebooks,
            &mut trash,
            &mut blobs,
        );
        assert!(!session.has_pending_web_storage_changes());

        // Draw a stroke in notebook 0 -> ONLY notebook 0 is emitted and delta.urgent is false!
        session
            .execute(
                "stroke.draw",
                &json!({
                    "points": [
                        { "x": 12.0, "y": 14.0, "pressure": 0.6 },
                        { "x": 88.0, "y": 64.0, "pressure": 0.7 }
                    ]
                }),
            )
            .unwrap();
        assert!(session.has_pending_web_storage_changes());
        let stroke_delta = session.take_web_storage_delta(false);
        assert_eq!(stroke_delta.put_notebooks.len(), 1);
        assert!(!stroke_delta.urgent);
        persist_delta_into_fake_idb(
            stroke_delta,
            &mut cache,
            &mut meta_global,
            &mut workspaces,
            &mut notebooks,
            &mut trash,
            &mut blobs,
        );
        assert!(!session.has_pending_web_storage_changes());

        // Move notebook 0 to Trash -> delete_notebooks + put_trash.
        let deleted_nb_id = session.notebooks[0].id.clone();
        session
            .execute("notebook.delete", &json!({ "index": 0 }))
            .unwrap();
        let delete_delta = session.take_web_storage_delta(false);
        assert!(delete_delta.urgent);
        assert_eq!(delete_delta.delete_notebooks.len(), 1);
        assert!(
            delete_delta
                .delete_notebooks
                .iter()
                .any(|(_, id)| id == &deleted_nb_id)
        );
        assert_eq!(delete_delta.put_trash.len(), 1);
        persist_delta_into_fake_idb(
            delete_delta,
            &mut cache,
            &mut meta_global,
            &mut workspaces,
            &mut notebooks,
            &mut trash,
            &mut blobs,
        );

        // Restore from Trash -> delete_trash + put_notebooks.
        session
            .execute("notebook.restore", &json!({ "index": 0 }))
            .unwrap();
        let restore_delta = session.take_web_storage_delta(false);
        assert!(restore_delta.urgent);
        assert_eq!(restore_delta.delete_trash.len(), 1);
        assert_eq!(restore_delta.put_notebooks.len(), 1);
        persist_delta_into_fake_idb(
            restore_delta,
            &mut cache,
            &mut meta_global,
            &mut workspaces,
            &mut notebooks,
            &mut trash,
            &mut blobs,
        );

        // Create second local profile, switch to it, then delete the first profile.
        let first_pid = session
            .active_local_profile()
            .unwrap()
            .local_profile_id
            .clone();
        let second = session.create_local_profile("Second", true).unwrap();
        assert_ne!(first_pid, second.local_profile_id);
        let switch_delta = session.take_web_storage_delta(false);
        persist_delta_into_fake_idb(
            switch_delta,
            &mut cache,
            &mut meta_global,
            &mut workspaces,
            &mut notebooks,
            &mut trash,
            &mut blobs,
        );
        session.delete_local_profile(&first_pid).unwrap();
        let del_prof_delta = session.take_web_storage_delta(false);
        assert!(
            del_prof_delta
                .delete_workspaces
                .contains(&local_workspace_key(&first_pid))
        );
    }

    #[test]
    fn legacy_web_cache_migration_preserves_profiles_cloud_trash_and_theme() {
        let mut legacy = Session::open_web_cache(None);
        legacy.complete_first_access_nickname("LegacyUser").unwrap();
        legacy
            .execute("theme.set", &json!({ "theme": "Dark" }))
            .unwrap();
        legacy
            .execute(
                "stroke.draw",
                &json!({
                    "points": [
                        { "x": 10.0, "y": 20.0, "pressure": 0.5 },
                        { "x": 50.0, "y": 60.0, "pressure": 0.8 }
                    ]
                }),
            )
            .unwrap();
        legacy
            .execute("notebook.create", &json!({ "title": "Second" }))
            .unwrap();
        legacy
            .execute("notebook.delete", &json!({ "index": 1 }))
            .unwrap();
        let raw_json = legacy.export_web_cache_json().unwrap();

        let (loaded, delta) = migrate_legacy_web_cache_json(&raw_json).unwrap();
        assert!(delta.urgent);
        assert_eq!(delta.theme_hint, Some(UiTheme::Dark));
        assert_eq!(loaded.workspaces.len(), 1);
        assert_eq!(loaded.workspaces[0].meta.prefs.theme, UiTheme::Dark);
        assert_eq!(loaded.workspaces[0].notebooks.len(), 1);
        assert_eq!(loaded.workspaces[0].trash.len(), 1);

        let reopened = Session::open_web_storage(Some(loaded));
        assert_eq!(reopened.prefs.theme, UiTheme::Dark);
        assert_eq!(reopened.notebooks.len(), 1);
        assert_eq!(reopened.trashed_notebooks.len(), 1);
        assert!(!reopened.notebooks[0].strokes.is_empty());
    }

    #[test]
    fn page_select_skips_eager_autosave_and_sync_until_urgent_flush() {
        let mut session = Session::open_web_storage(None);
        session.complete_first_access_nickname("Tester").unwrap();
        session
            .execute("page.add", &serde_json::json!({}))
            .expect("add page 2");
        let _initial_delta = session.take_web_storage_delta(false);
        let slot = session.active_notebook;
        assert!(!session.has_pending_web_storage_changes());
        assert!(!session.library.slot_dirty[slot]);
        // Simulate an already-synced cloud slot so we can verify page.select does not re-dirty sync.
        session.sync.slot_dirty_hash[slot] = false;

        // Switching pages marks only view-dirty, not storage-dirty or cloud sync dirty.
        session
            .execute("page.select", &serde_json::json!({ "index": 0 }))
            .expect("select page 1");
        assert_eq!(session.doc.active_page_index(), 0);
        assert!(!session.has_pending_web_storage_changes());
        assert!(!session.library.slot_dirty[slot]);
        assert!(!session.sync.slot_dirty_hash[slot]);
        assert!(session.library.slot_view_dirty[slot]);

        let non_urgent = session.take_web_storage_delta(false);
        assert!(non_urgent.put_notebooks.is_empty());
        assert!(session.library.slot_view_dirty[slot]);

        // An urgent flush (e.g. exit / visibility hidden) promotes view-dirty and persists page index.
        let urgent = session.take_web_storage_delta(true);
        assert_eq!(urgent.put_notebooks.len(), 1);
        assert!(!session.library.slot_view_dirty[slot]);
        let saved_doc = urgent.put_notebooks.values().next().unwrap();
        assert_eq!(saved_doc.active_page_index(), 0);
    }

    fn make_two_notebook_loaded_state(
        profile_id: &str,
        first_doc: Document,
        second_doc: Document,
    ) -> (String, WebStorageLoadedState) {
        let ws_key = local_workspace_key(profile_id);
        let first_id = first_doc.id.clone();
        let second_id = second_doc.id.clone();
        let mut notebooks = HashMap::new();
        notebooks.insert(first_id.clone(), first_doc);
        notebooks.insert(second_id.clone(), second_doc);

        let mut global = GlobalSyncState::with_defaults("Web Browser".to_string());
        global.needs_initial_nickname = false;
        global.active_workspace = ActiveWorkspaceTarget::Local;
        global.active_local_profile_id = profile_id.to_string();
        global.local_profiles.push(LocalProfile {
            local_profile_id: profile_id.to_string(),
            nickname: "Tester".to_string(),
            created_at_ms: 100,
            last_used_at_ms: 100,
        });

        let meta = WebWorkspaceMetaSnapshot {
            active_notebook: 0,
            notebook_ids: vec![first_id.clone(), second_id.clone()],
            slot_ids: vec![first_id, second_id],
            slot_dirty_hash: vec![false, false],
            slot_placeholder_blank: vec![false, false],
            ..Default::default()
        };

        (
            ws_key.clone(),
            WebStorageLoadedState {
                global,
                workspaces: vec![WebStorageLoadedWorkspace {
                    workspace_key: ws_key,
                    meta,
                    notebooks,
                    trash: HashMap::new(),
                }],
                revisions: StorageRevisionRegistry::default(),
            },
        )
    }

    fn ack_delta_cleanly(session: &mut Session, delta: &WebStorageDelta, nb_rev: u64) {
        let mut revs = StorageRevisionRegistry::default();
        let mut committed_notebooks = HashMap::new();
        for (key, doc) in &delta.put_notebooks {
            let ws_entry = revs.workspaces.entry(key.0.clone()).or_default();
            ws_entry.notebooks.insert(key.1.clone(), nb_rev);
            committed_notebooks.insert(
                key.clone(),
                CommittedNotebookAck {
                    edit_gen: delta.notebook_edit_gens.get(key).copied().unwrap_or(0),
                    base: document_merge_base_from_doc(doc),
                    pre_commit_base_rev: delta.notebook_base_revs.get(key).copied().unwrap_or(0),
                    echoed_in_patch: false,
                },
            );
        }
        session.acknowledge_web_storage_commit(WebStorageCommitAck {
            revisions: revs,
            committed_notebooks,
            deleted_notebooks: delta.delete_notebooks.clone(),
            echoed_global: false,
            echoed_workspaces: HashSet::new(),
        });
    }

    fn clone_with_fresh_blob_arcs(doc: &Document) -> Document {
        let mut out = doc.clone();
        for pdf in &mut out.pdf_documents {
            pdf.bytes = Arc::new((*pdf.bytes).clone());
        }
        for tpl in &mut out.image_templates {
            tpl.png_bytes = Arc::new((*tpl.png_bytes).clone());
        }
        for page in &mut out.pages {
            for img in &mut page.images {
                let raw = (*img.png_bytes).clone();
                Arc::make_mut(img).png_bytes = Arc::new(raw);
            }
        }
        out.load_active_from_pages();
        out
    }

    fn sample_cloud_auth(
        access_token: &str,
        refresh_token: &str,
        last_auth_ms: i64,
    ) -> ActiveAccountSession {
        ActiveAccountSession {
            server_url: "http://127.0.0.1:8787".to_string(),
            user: UserProfile {
                user_id: "u-sync".to_string(),
                username: "syncuser".to_string(),
                email: Some("sync@example.com".to_string()),
                display_name: "Sync User".to_string(),
                created_at_ms: 100,
                must_change_password: false,
                e2ee_state: Default::default(),
                encryption_mode: Default::default(),
            },
            access_token: access_token.to_string(),
            refresh_token: refresh_token.to_string(),
            access_expires_at_ms: 9_999_999_999_000,
            refresh_expires_at_ms: 9_999_999_999_000,
            device_name: "Web".to_string(),
            last_auth_ms,
            server_id: None,
        }
    }

    #[test]
    fn cross_tab_hot_reload_updates_clean_tab_without_echo_writeback_or_data_loss() {
        let rich_doc = build_rich_test_doc("nb-rich", "Lecture Notes");
        let mut second_doc = Document::new(1000, 1400);
        second_doc.id = "nb-second".to_string();
        second_doc.title = "Second".to_string();
        let (ws_key, state) = make_two_notebook_loaded_state("p1", rich_doc, second_doc);

        let mut tab_a = Session::open_web_storage(Some(state.clone()));
        let mut tab_b = Session::open_web_storage(Some(state));
        let _ = tab_a.take_web_storage_delta(false);
        let _ = tab_b.take_web_storage_delta(false);

        let pdf_arc = Arc::clone(&tab_b.notebooks[0].pdf_documents[0].bytes);
        let img_arc = Arc::clone(&tab_b.notebooks[0].pages[0].images[0].png_bytes);

        // Record an undoable edit in Tab B and drain it so Tab B is clean relative to storage.
        tab_b
            .execute(
                "stroke.draw",
                &json!({
                    "points": [
                        { "x": 15.0, "y": 15.0, "pressure": 0.5 },
                        { "x": 45.0, "y": 45.0, "pressure": 0.7 }
                    ]
                }),
            )
            .unwrap();
        let d_b1 = tab_b.take_web_storage_delta(false);
        ack_delta_cleanly(&mut tab_b, &d_b1, 2);
        assert!(tab_b.history.can_undo());

        // Remote update to INACTIVE notebook nb-second must preserve Tab B's active Undo stack.
        tab_a
            .execute("notebook.select", &json!({ "index": 1 }))
            .unwrap();
        tab_a
            .execute(
                "notebook.rename",
                &json!({ "index": 1, "title": "Second Renamed" }),
            )
            .unwrap();
        tab_a
            .execute(
                "stroke.draw",
                &json!({
                    "points": [
                        { "x": 20.0, "y": 25.0, "pressure": 0.6 },
                        { "x": 80.0, "y": 75.0, "pressure": 0.8 }
                    ]
                }),
            )
            .unwrap();
        let mut patch_inactive = WebStorageRemotePatch::default();
        patch_inactive.put_notebooks.insert(
            (ws_key.clone(), "nb-second".to_string()),
            (*tab_a.notebooks[1]).clone(),
        );
        let res_inactive = tab_b.apply_web_storage_remote_patch(patch_inactive);
        assert!(res_inactive.changed_ui);
        assert!(!res_inactive.active_doc_content_changed);
        assert!(!res_inactive.needs_writeback);
        assert_eq!(tab_b.notebooks[1].title, "Second Renamed");
        assert_eq!(tab_b.notebooks[1].strokes.len(), 1);
        assert!(tab_b.history.can_undo());
        assert!(!tab_b.has_pending_web_storage_changes());

        // Remote update to ACTIVE notebook nb-rich with fresh deserialized PDF/image Arcs:
        // must reuse Tab B's in-memory Arcs, clear active Undo, and emit zero echo writeback.
        tab_a
            .execute("notebook.select", &json!({ "index": 0 }))
            .unwrap();
        tab_a
            .execute(
                "notebook.rename",
                &json!({ "index": 0, "title": "Lecture Notes v2" }),
            )
            .unwrap();
        tab_a
            .execute(
                "stroke.draw",
                &json!({
                    "points": [
                        { "x": 35.0, "y": 40.0, "pressure": 0.5 },
                        { "x": 95.0, "y": 110.0, "pressure": 0.7 }
                    ]
                }),
            )
            .unwrap();
        let mut patch_active = WebStorageRemotePatch::default();
        patch_active.put_notebooks.insert(
            (ws_key, "nb-rich".to_string()),
            clone_with_fresh_blob_arcs(&tab_a.notebooks[0]),
        );
        let res_active = tab_b.apply_web_storage_remote_patch(patch_active);
        assert!(res_active.active_doc_changed);
        assert!(res_active.active_doc_content_changed);
        assert!(!res_active.needs_writeback);
        assert_eq!(tab_b.doc.title, "Lecture Notes v2");
        assert_eq!(tab_b.doc.strokes.len(), 2);
        assert!(Arc::ptr_eq(&tab_b.doc.pdf_documents[0].bytes, &pdf_arc));
        assert!(Arc::ptr_eq(
            &tab_b.doc.pages[0].images[0].png_bytes,
            &img_arc
        ));
        assert!(!tab_b.history.can_undo());
        assert!(!tab_b.has_pending_web_storage_changes());
    }

    #[test]
    fn cross_tab_concurrent_edits_different_notebooks_and_same_notebook_merge_cleanly() {
        let mut nb0 = Document::new(1000, 1400);
        nb0.id = "nb-0".to_string();
        nb0.title = "Shared".to_string();
        nb0.add_page(None, None).unwrap();
        nb0.select_page(0);

        let mut nb1 = Document::new(1000, 1400);
        nb1.id = "nb-1".to_string();
        nb1.title = "Side".to_string();
        let (ws_key, state) = make_two_notebook_loaded_state("p1", nb0, nb1);

        let mut tab_a = Session::open_web_storage(Some(state.clone()));
        let mut tab_b = Session::open_web_storage(Some(state));
        let _ = tab_a.take_web_storage_delta(false);
        let _ = tab_b.take_web_storage_delta(false);

        // Concurrent edits on DIFFERENT notebooks: both survive cleanly.
        tab_a
            .execute(
                "stroke.draw",
                &json!({
                    "points": [
                        { "x": 10.0, "y": 10.0, "pressure": 0.5 },
                        { "x": 50.0, "y": 50.0, "pressure": 0.7 }
                    ]
                }),
            )
            .unwrap();
        tab_b
            .execute("notebook.select", &json!({ "index": 1 }))
            .unwrap();
        tab_b
            .execute(
                "stroke.draw",
                &json!({
                    "points": [
                        { "x": 100.0, "y": 120.0, "pressure": 0.6 },
                        { "x": 160.0, "y": 180.0, "pressure": 0.8 }
                    ]
                }),
            )
            .unwrap();

        let mut patch_diff = WebStorageRemotePatch::default();
        patch_diff.put_notebooks.insert(
            (ws_key.clone(), "nb-0".to_string()),
            (*tab_a.notebooks[0]).clone(),
        );
        let res_diff = tab_b.apply_web_storage_remote_patch(patch_diff);
        assert!(res_diff.changed_ui);
        assert_eq!(tab_b.notebooks.len(), 2);
        assert_eq!(tab_b.notebooks[0].pages[0].strokes.len(), 1);
        assert_eq!(tab_b.notebooks[1].pages[0].strokes.len(), 1);

        // Re-sync both tabs cleanly before testing concurrent edits on the SAME notebook.
        let mut patch_sync_b = WebStorageRemotePatch::default();
        patch_sync_b.put_notebooks.insert(
            (ws_key.clone(), "nb-0".to_string()),
            (*tab_b.notebooks[0]).clone(),
        );
        let _ = tab_a.take_web_storage_delta(false);
        let _ = tab_a.apply_web_storage_remote_patch(patch_sync_b);
        let _ = tab_b.take_web_storage_delta(false);
        tab_b
            .execute("notebook.select", &json!({ "index": 0 }))
            .unwrap();
        let _ = tab_b.take_web_storage_delta(false);

        // Tab A edits Page 0 + Page 1 on nb-0; Tab B edits Page 0 on nb-0 simultaneously.
        tab_a
            .execute(
                "stroke.draw",
                &json!({
                    "points": [
                        { "x": 200.0, "y": 210.0, "pressure": 0.5 },
                        { "x": 260.0, "y": 250.0, "pressure": 0.7 }
                    ]
                }),
            )
            .unwrap();
        tab_a
            .execute("page.select", &json!({ "index": 1 }))
            .unwrap();
        tab_a
            .execute(
                "stroke.draw",
                &json!({
                    "points": [
                        { "x": 30.0, "y": 40.0, "pressure": 0.5 },
                        { "x": 90.0, "y": 120.0, "pressure": 0.8 }
                    ]
                }),
            )
            .unwrap();
        tab_b
            .execute(
                "stroke.draw",
                &json!({
                    "points": [
                        { "x": 420.0, "y": 500.0, "pressure": 0.6 },
                        { "x": 490.0, "y": 540.0, "pressure": 0.7 }
                    ]
                }),
            )
            .unwrap();
        assert!(tab_b.history.can_undo());

        let mut patch_same = WebStorageRemotePatch::default();
        patch_same
            .put_notebooks
            .insert((ws_key, "nb-0".to_string()), (*tab_a.notebooks[0]).clone());
        let res_same = tab_b.apply_web_storage_remote_patch(patch_same);
        assert!(res_same.needs_writeback);
        assert!(res_same.active_doc_changed);
        assert!(res_same.active_doc_content_changed);
        assert_eq!(tab_b.notebooks.len(), 2);
        assert_eq!(tab_b.notebooks[0].pages[0].strokes.len(), 3);
        assert_eq!(tab_b.notebooks[0].pages[1].strokes.len(), 1);
        assert!(!tab_b.history.can_undo());
    }

    #[test]
    fn serialized_commit_lock_reconciles_racing_tabs_without_overwriting() {
        let mut base_doc = Document::new(1000, 1400);
        base_doc.id = "nb-race".to_string();
        base_doc.title = "Notes".to_string();
        base_doc.add_page(None, None).unwrap();
        base_doc.select_page(0);
        let base = document_merge_base_from_doc(&base_doc);

        let mut local_doc = base_doc.clone();
        let s1 = local_doc.alloc_stroke_id();
        let p1 = vec![
            StrokeSample::from_xy_pressure(20.0, 20.0, 0.5),
            StrokeSample::from_xy_pressure(60.0, 60.0, 0.7),
        ];
        local_doc.strokes.push(Arc::new(InkStroke::new(
            s1,
            PenSettings::fountain_pen(),
            p1.clone(),
            p1,
        )));
        local_doc.sync_active_to_pages();

        let mut idb_doc = base_doc.clone();
        let s2 = idb_doc.alloc_stroke_id();
        let p2 = vec![
            StrokeSample::from_xy_pressure(180.0, 220.0, 0.6),
            StrokeSample::from_xy_pressure(240.0, 260.0, 0.8),
        ];
        idb_doc.strokes.push(Arc::new(InkStroke::new(
            s2,
            PenSettings::fountain_pen(),
            p2.clone(),
            p2,
        )));
        idb_doc.sync_active_to_pages();
        idb_doc.select_page(1);
        let s3 = idb_doc.alloc_stroke_id();
        let p3 = vec![
            StrokeSample::from_xy_pressure(40.0, 80.0, 0.5),
            StrokeSample::from_xy_pressure(110.0, 140.0, 0.7),
        ];
        idb_doc.strokes.push(Arc::new(InkStroke::new(
            s3,
            PenSettings::fountain_pen(),
            p3.clone(),
            p3,
        )));
        idb_doc.sync_active_to_pages();
        idb_doc.select_page(0);

        let resolved =
            reconcile_concurrent_notebook_commit(&local_doc, &idb_doc, Some(&base), 5_000);
        assert!(resolved.conflict_copy.is_none());
        assert!(resolved.emit_to_local_session);
        assert_eq!(resolved.merged_doc.pages[0].strokes.len(), 2);
        assert_eq!(resolved.merged_doc.pages[1].strokes.len(), 1);

        // Irreconcilable same-page template conflict must not cascade Conflict Copy suffixes.
        let mut local_conflict = base_doc.clone();
        local_conflict.title = "Notes (Conflict Copy)".to_string();
        local_conflict.pages[0].paper_template = PaperTemplate::Grid;
        local_conflict.load_active_from_pages();

        let mut idb_conflict = base_doc;
        idb_conflict.title = "Notes (Conflict Copy)".to_string();
        idb_conflict.pages[0].paper_template = PaperTemplate::Dotted;
        idb_conflict.load_active_from_pages();

        let conflict_res = reconcile_concurrent_notebook_commit(
            &local_conflict,
            &idb_conflict,
            Some(&base),
            6_000,
        );
        let copy = conflict_res
            .conflict_copy
            .expect("expected conflict copy on template mismatch");
        assert_eq!(copy.title, "Notes (Conflict Copy)");
        assert!(!copy.title.contains("(Conflict Copy) (Conflict Copy)"));

        // Workspace metadata commit reconciliation unions additions & respects local deletions.
        let local_meta = WebWorkspaceMetaSnapshot {
            notebook_ids: vec!["nb-race".into(), "nb-local".into()],
            slot_ids: vec!["nb-race".into(), "nb-local".into()],
            trash_entries: vec![("tr-local".into(), 100)],
            manifest: SyncManifest {
                last_server_cursor: 4,
                ..Default::default()
            },
            ..Default::default()
        };
        let idb_meta = WebWorkspaceMetaSnapshot {
            notebook_ids: vec!["nb-race".into(), "nb-deleted".into(), "nb-peer".into()],
            slot_ids: vec!["nb-race".into(), "nb-deleted".into(), "nb-peer".into()],
            trash_entries: vec![("tr-peer".into(), 200), ("tr-del".into(), 150)],
            manifest: SyncManifest {
                last_server_cursor: 9,
                ..Default::default()
            },
            ..Default::default()
        };
        let del_nbs = HashSet::from(["nb-deleted".to_string()]);
        let del_trash = HashSet::from(["tr-del".to_string()]);
        let merged_meta =
            merge_workspace_meta_for_commit(&local_meta, &idb_meta, &del_nbs, &del_trash);
        assert!(merged_meta.notebook_ids.contains(&"nb-local".to_string()));
        assert!(merged_meta.notebook_ids.contains(&"nb-peer".to_string()));
        assert!(!merged_meta.notebook_ids.contains(&"nb-deleted".to_string()));
        assert_eq!(merged_meta.trash_entries.len(), 2);
        assert_eq!(merged_meta.manifest.last_server_cursor, 9);

        // Global state commit reconciliation retains newer rotated tokens & unions profiles.
        let mut local_g = GlobalSyncState::with_defaults("Web".to_string());
        local_g.upsert_cached_server_session(sample_cloud_auth("tok-old", "ref-old", 1_000));
        local_g.local_profiles.push(LocalProfile {
            local_profile_id: "p-a".into(),
            nickname: "Alpha".into(),
            created_at_ms: 10,
            last_used_at_ms: 10,
        });
        local_g.welcome_banner_seen = true;
        local_g.welcome_banner_seen_version = Some("0.7.3".to_string());
        local_g.welcome_banner_seen_revision = 1;
        local_g.first_notebook_data_notice_seen = true;
        local_g.first_notebook_data_notice_seen_version = Some("0.7.4".to_string());
        local_g.first_notebook_data_notice_seen_revision = 2;
        local_g.infinite_theme_notice_seen = true;
        local_g.infinite_theme_notice_seen_version = Some("0.7.3".to_string());
        let mut idb_g = GlobalSyncState::with_defaults("Web".to_string());
        idb_g.upsert_cached_server_session(sample_cloud_auth("tok-new", "ref-new", 2_000));
        idb_g.local_profiles.push(LocalProfile {
            local_profile_id: "p-b".into(),
            nickname: "Beta".into(),
            created_at_ms: 20,
            last_used_at_ms: 20,
        });
        idb_g.welcome_banner_seen = true;
        idb_g.welcome_banner_seen_version = Some("0.7.4".to_string());
        idb_g.welcome_banner_seen_revision = 2;
        idb_g.first_notebook_data_notice_seen = true;
        idb_g.first_notebook_data_notice_seen_version = Some("0.7.3".to_string());
        idb_g.first_notebook_data_notice_seen_revision = 1;
        idb_g.infinite_theme_notice_seen = true;
        idb_g.infinite_theme_notice_seen_version = Some("0.7.4".to_string());
        let merged_g = merge_global_states_for_commit(&local_g, &idb_g);
        let merged_sess = merged_g
            .cached_server_session("http://127.0.0.1:8787", "u-sync")
            .unwrap();
        assert_eq!(merged_sess.access_token, "tok-new");
        assert_eq!(merged_sess.refresh_token, "ref-new");
        assert_eq!(merged_g.local_profiles.len(), 2);
        assert_eq!(
            merged_g.welcome_banner_seen_version.as_deref(),
            Some("0.7.4")
        );
        assert_eq!(merged_g.welcome_banner_seen_revision, 2);
        assert_eq!(
            merged_g.first_notebook_data_notice_seen_version.as_deref(),
            Some("0.7.4")
        );
        assert_eq!(merged_g.first_notebook_data_notice_seen_revision, 2);
        assert_eq!(
            merged_g.infinite_theme_notice_seen_version.as_deref(),
            Some("0.7.4")
        );
        assert_eq!(merged_g.infinite_theme_notice_seen_revision, 1);
    }

    #[test]
    fn rotated_auth_token_patch_updates_active_session_without_switching_workspace() {
        let mut session = Session::open_web_storage(None);
        let old_auth = sample_cloud_auth("tok-old", "ref-old", 1_000);
        let cloud_nb = Document::new(1000, 1400);
        let pull = SyncPullResponse {
            server_cursor: 1,
            user: old_auth.user.clone(),
            notebooks: vec![RemoteNotebookRecord {
                notebook_id: cloud_nb.id.clone(),
                version: 1,
                cursor: 1,
                deleted: false,
                updated_at_ms: 1000,
                deleted_at_ms: None,
                title: cloud_nb.title.clone(),
                content_hash: canonical_document_hash(&cloud_nb),
                body_hash: canonical_document_body_hash(&cloud_nb),
                meta_hash: canonical_document_meta_hash(&cloud_nb),
                meta_updated_at_ms: 1000,
                document: Some(cloud_nb),
                encrypted_blob_b64: None,
                ciphertext_sha256: None,
            }],
            folders: Vec::new(),
            studio_prefs: None,
            session_state: None,
            e2ee_state: Default::default(),
            encryption_mode: Default::default(),
            e2ee_key_bundle: None,
        };
        session.enter_online_server_session(old_auth, pull);
        let _ = session.take_web_storage_delta(false);
        assert!(session.is_viewing_cloud());

        let mut rotated_global = GlobalSyncState::with_defaults("Web".to_string());
        rotated_global.needs_initial_nickname = false;
        rotated_global.active_workspace = ActiveWorkspaceTarget::Local;
        rotated_global.active_local_profile_id = "p-other".to_string();
        rotated_global.local_profiles.push(LocalProfile {
            local_profile_id: "p-other".to_string(),
            nickname: "OtherTab".to_string(),
            created_at_ms: 50,
            last_used_at_ms: 50,
        });
        rotated_global.upsert_cached_server_session(sample_cloud_auth("tok-new", "ref-new", 2_500));

        let patch = WebStorageRemotePatch {
            global: Some(rotated_global),
            ..Default::default()
        };
        let res = session.apply_web_storage_remote_patch(patch);
        assert!(res.rotated_tokens_adopted);
        assert!(session.is_viewing_cloud());
        let active_sess = session.active_account_session().unwrap();
        assert_eq!(active_sess.access_token, "tok-new");
        assert_eq!(active_sess.refresh_token, "ref-new");
    }

    #[test]
    fn uncommitted_debounced_delta_is_not_erased_by_incoming_remote_patch() {
        let mut nb0 = Document::new(1000, 1400);
        nb0.id = "nb-0".to_string();
        nb0.title = "Shared".to_string();
        let mut nb1 = Document::new(1000, 1400);
        nb1.id = "nb-1".to_string();
        let (ws_key, mut state) = make_two_notebook_loaded_state("p1", nb0, nb1);
        state
            .revisions
            .workspaces
            .entry(ws_key.clone())
            .or_default()
            .notebooks
            .insert("nb-0".to_string(), 1);

        let mut tab_a = Session::open_web_storage(Some(state.clone()));
        let mut tab_b = Session::open_web_storage(Some(state));

        // Tab A draws S_peer and commits it as rev 2.
        tab_a
            .execute(
                "stroke.draw",
                &json!({
                    "points": [
                        { "x": 300.0, "y": 300.0, "pressure": 0.5 },
                        { "x": 360.0, "y": 340.0, "pressure": 0.7 }
                    ]
                }),
            )
            .unwrap();

        // Tab B draws S1 and drains delta into WebStorageController's debounce queue (NOT ACKed yet!).
        tab_b
            .execute(
                "stroke.draw",
                &json!({
                    "points": [
                        { "x": 20.0, "y": 20.0, "pressure": 0.5 },
                        { "x": 60.0, "y": 60.0, "pressure": 0.7 }
                    ]
                }),
            )
            .unwrap();
        let pending_b = tab_b.take_web_storage_delta(false);
        assert_eq!(pending_b.put_notebooks.len(), 1);
        assert_eq!(
            pending_b
                .notebook_base_revs
                .get(&(ws_key.clone(), "nb-0".to_string()))
                .copied(),
            Some(1)
        );

        // RemotePatch from Tab A arrives while Tab B's S1 is still uncommitted -> MUST merge, not overwrite!
        let mut patch = WebStorageRemotePatch::default();
        patch
            .revisions
            .workspaces
            .entry(ws_key.clone())
            .or_default()
            .notebooks
            .insert("nb-0".to_string(), 2);
        patch
            .put_notebooks
            .insert((ws_key, "nb-0".to_string()), (*tab_a.notebooks[0]).clone());
        let res = tab_b.apply_web_storage_remote_patch(patch);
        assert!(res.needs_writeback);
        assert_eq!(tab_b.doc.strokes.len(), 2);
    }

    #[test]
    fn post_drain_stroke_and_remote_patch_preserve_all_three_strokes() {
        let mut nb0 = Document::new(1000, 1400);
        nb0.id = "nb-0".to_string();
        let mut nb1 = Document::new(1000, 1400);
        nb1.id = "nb-1".to_string();
        let (ws_key, mut state) = make_two_notebook_loaded_state("p1", nb0, nb1);
        state
            .revisions
            .workspaces
            .entry(ws_key.clone())
            .or_default()
            .notebooks
            .insert("nb-0".to_string(), 1);

        let mut tab_a = Session::open_web_storage(Some(state.clone()));
        let mut tab_b = Session::open_web_storage(Some(state));

        tab_a
            .execute(
                "stroke.draw",
                &json!({
                    "points": [
                        { "x": 400.0, "y": 400.0, "pressure": 0.5 },
                        { "x": 460.0, "y": 440.0, "pressure": 0.7 }
                    ]
                }),
            )
            .unwrap();

        // Tab B draws S1, drains delta (NOT ACKed), then immediately draws S2!
        tab_b
            .execute(
                "stroke.draw",
                &json!({
                    "points": [
                        { "x": 10.0, "y": 10.0, "pressure": 0.5 },
                        { "x": 30.0, "y": 30.0, "pressure": 0.7 }
                    ]
                }),
            )
            .unwrap();
        let _delta1 = tab_b.take_web_storage_delta(false);
        tab_b
            .execute(
                "stroke.draw",
                &json!({
                    "points": [
                        { "x": 80.0, "y": 80.0, "pressure": 0.5 },
                        { "x": 120.0, "y": 120.0, "pressure": 0.7 }
                    ]
                }),
            )
            .unwrap();

        // Incoming RemotePatch(rev 2, [S_peer]) must keep S1, S2, AND S_peer (3 strokes total)!
        let mut patch = WebStorageRemotePatch::default();
        patch
            .revisions
            .workspaces
            .entry(ws_key.clone())
            .or_default()
            .notebooks
            .insert("nb-0".to_string(), 2);
        patch
            .put_notebooks
            .insert((ws_key, "nb-0".to_string()), (*tab_a.notebooks[0]).clone());
        let res = tab_b.apply_web_storage_remote_patch(patch);
        assert!(res.needs_writeback);
        assert_eq!(tab_b.doc.strokes.len(), 3);
    }

    #[test]
    fn echoed_commit_ack_followed_by_echo_patch_keeps_inflight_stroke_without_duplicates() {
        let mut nb0 = Document::new(1000, 1400);
        nb0.id = "nb-0".to_string();
        let mut nb1 = Document::new(1000, 1400);
        nb1.id = "nb-1".to_string();
        let (ws_key, mut state) = make_two_notebook_loaded_state("p1", nb0, nb1);
        state
            .revisions
            .workspaces
            .entry(ws_key.clone())
            .or_default()
            .notebooks
            .insert("nb-0".to_string(), 1);

        let mut tab_a = Session::open_web_storage(Some(state.clone()));
        let mut tab_b = Session::open_web_storage(Some(state));

        // Tab A adds S_peer -> IDB rev 2.
        tab_a
            .execute(
                "stroke.draw",
                &json!({
                    "points": [
                        { "x": 500.0, "y": 500.0, "pressure": 0.5 },
                        { "x": 560.0, "y": 560.0, "pressure": 0.7 }
                    ]
                }),
            )
            .unwrap();
        let peer_doc = (*tab_a.notebooks[0]).clone();

        // Tab B draws S1, drains delta1, then draws S2 while delta1 is flushing to IDB.
        tab_b
            .execute(
                "stroke.draw",
                &json!({
                    "points": [
                        { "x": 20.0, "y": 20.0, "pressure": 0.5 },
                        { "x": 50.0, "y": 50.0, "pressure": 0.7 }
                    ]
                }),
            )
            .unwrap();
        let delta1 = tab_b.take_web_storage_delta(false);
        let key = (ws_key.clone(), "nb-0".to_string());
        let pre_reconcile_base =
            document_merge_base_from_doc(delta1.put_notebooks.get(&key).unwrap());
        let edit_gen1 = delta1.notebook_edit_gens.get(&key).copied().unwrap();
        let base_rev1 = delta1.notebook_base_revs.get(&key).copied().unwrap();

        tab_b
            .execute(
                "stroke.draw",
                &json!({
                    "points": [
                        { "x": 140.0, "y": 140.0, "pressure": 0.6 },
                        { "x": 190.0, "y": 190.0, "pressure": 0.8 }
                    ]
                }),
            )
            .unwrap();

        // IDB flush reconciles delta1 ([S1]) with idb_doc ([S_peer]) -> merged ([S_peer, S1]) at rev 3.
        let resolved = reconcile_concurrent_notebook_commit(
            delta1.put_notebooks.get(&key).unwrap(),
            &peer_doc,
            delta1.notebook_bases.get(&key),
            2_000,
        );
        assert_eq!(resolved.merged_doc.strokes.len(), 2);

        let mut revs3 = StorageRevisionRegistry::default();
        revs3
            .workspaces
            .entry(ws_key)
            .or_default()
            .notebooks
            .insert("nb-0".to_string(), 3);
        let mut committed = HashMap::new();
        committed.insert(
            key.clone(),
            CommittedNotebookAck {
                edit_gen: edit_gen1,
                base: pre_reconcile_base,
                pre_commit_base_rev: base_rev1,
                echoed_in_patch: true,
            },
        );
        tab_b.acknowledge_web_storage_commit(WebStorageCommitAck {
            revisions: revs3.clone(),
            committed_notebooks: committed,
            deleted_notebooks: HashSet::new(),
            echoed_global: false,
            echoed_workspaces: HashSet::new(),
        });

        let mut echo_patch = WebStorageRemotePatch {
            revisions: revs3,
            ..Default::default()
        };
        echo_patch.put_notebooks.insert(key, resolved.merged_doc);
        let res = tab_b.apply_web_storage_remote_patch(echo_patch);
        assert!(res.needs_writeback);
        assert_eq!(tab_b.doc.strokes.len(), 3);
    }

    #[test]
    fn stale_remote_patch_after_commit_ack_is_ignored() {
        let mut nb0 = Document::new(1000, 1400);
        nb0.id = "nb-0".to_string();
        let mut nb1 = Document::new(1000, 1400);
        nb1.id = "nb-1".to_string();
        let (ws_key, mut state) = make_two_notebook_loaded_state("p1", nb0, nb1);
        state
            .revisions
            .workspaces
            .entry(ws_key.clone())
            .or_default()
            .notebooks
            .insert("nb-0".to_string(), 1);

        let mut session = Session::open_web_storage(Some(state));
        let stale_doc = (*session.notebooks[0]).clone();

        session
            .execute(
                "stroke.draw",
                &json!({
                    "points": [
                        { "x": 15.0, "y": 25.0, "pressure": 0.5 },
                        { "x": 65.0, "y": 75.0, "pressure": 0.7 }
                    ]
                }),
            )
            .unwrap();
        let delta = session.take_web_storage_delta(false);
        ack_delta_cleanly(&mut session, &delta, 3);
        assert_eq!(session.doc.strokes.len(), 1);

        // Stale RemotePatch carrying rev 2 (< committed rev 3) with 0 strokes must be ignored!
        let mut stale_patch = WebStorageRemotePatch::default();
        stale_patch
            .revisions
            .workspaces
            .entry(ws_key.clone())
            .or_default()
            .notebooks
            .insert("nb-0".to_string(), 2);
        stale_patch
            .put_notebooks
            .insert((ws_key, "nb-0".to_string()), stale_doc);
        let res = session.apply_web_storage_remote_patch(stale_patch);
        assert!(!res.active_doc_content_changed);
        assert_eq!(session.doc.strokes.len(), 1);
    }

    #[test]
    fn web_storage_delta_merge_advances_notebook_base_revs_and_bases() {
        let mut base1 = Document::new(1000, 1400);
        base1.id = "nb-0".to_string();
        let key = ("local:p1".to_string(), "nb-0".to_string());

        let mut d1 = WebStorageDelta::default();
        d1.put_notebooks
            .insert(key.clone(), Arc::new(base1.clone()));
        d1.notebook_edit_gens.insert(key.clone(), 1);
        d1.notebook_base_revs.insert(key.clone(), 1);
        d1.notebook_bases
            .insert(key.clone(), document_merge_base_from_doc(&base1));

        let mut base2 = base1;
        let sid = base2.alloc_stroke_id();
        let pts = vec![
            StrokeSample::from_xy_pressure(50.0, 50.0, 0.5),
            StrokeSample::from_xy_pressure(90.0, 90.0, 0.7),
        ];
        base2.strokes.push(Arc::new(InkStroke::new(
            sid,
            PenSettings::fountain_pen(),
            pts.clone(),
            pts,
        )));
        base2.sync_active_to_pages();
        let expected_base2 = document_merge_base_from_doc(&base2);

        let mut d2 = WebStorageDelta::default();
        d2.put_notebooks.insert(key.clone(), Arc::new(base2));
        d2.notebook_edit_gens.insert(key.clone(), 2);
        d2.notebook_base_revs.insert(key.clone(), 2);
        d2.notebook_bases
            .insert(key.clone(), expected_base2.clone());

        d1.merge(d2);
        assert_eq!(d1.notebook_edit_gens.get(&key).copied(), Some(2));
        assert_eq!(d1.notebook_base_revs.get(&key).copied(), Some(2));
        assert_eq!(d1.notebook_bases.get(&key), Some(&expected_base2));
    }

    #[test]
    fn detached_notebook_and_workspace_roundtrip_preserves_svg_images_and_elements() {
        let mut session = Session::open_web_storage(None);
        session
            .complete_first_access_nickname("SvgWebUser")
            .unwrap();

        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 36 18"><defs><linearGradient id="wg"><stop offset="0%" stop-color="#f00"/></linearGradient></defs><path fill="url(#wg)" d="M0 0 H36 V18 Z"/></svg>"##;
        session
            .execute("image.insert", &json!({ "bytes": svg.as_slice() }))
            .unwrap();
        session
            .execute(
                "element.save",
                &json!({
                    "name": "WebSvgSticker",
                    "targets": [{ "kind": "image", "index": 0 }]
                }),
            )
            .unwrap();

        let mut cache = BlobHashCache::default();
        let mut meta_global = None;
        let mut workspaces = HashMap::new();
        let mut notebooks = HashMap::new();
        let mut trash = HashMap::new();
        let mut blobs = HashMap::new();

        let delta = session.take_web_storage_delta(false);
        persist_delta_into_fake_idb(
            delta,
            &mut cache,
            &mut meta_global,
            &mut workspaces,
            &mut notebooks,
            &mut trash,
            &mut blobs,
        );
        assert!(blobs.values().any(|b| b.as_slice() == svg));
        assert!(workspaces.values().all(|ws| ws.contains("\"is_svg\":true")));

        let loaded = load_state_from_fake_idb(
            &meta_global.unwrap(),
            &workspaces,
            &notebooks,
            &trash,
            &blobs,
        );
        let reopened = Session::open_web_storage(Some(loaded));
        assert_eq!(reopened.doc.images.len(), 1);
        assert_eq!(reopened.doc.images[0].svg_bytes.as_slice(), svg);
        assert!(reopened.doc.images[0].png_bytes.is_empty());
        assert_eq!(reopened.prefs.saved_elements.len(), 1);
        assert_eq!(
            reopened.prefs.saved_elements[0].images[0]
                .svg_bytes
                .as_slice(),
            svg
        );
        assert!(
            reopened.prefs.saved_elements[0].images[0]
                .png_bytes
                .is_empty()
        );
    }

    #[test]
    fn ipv6_cloud_workspace_key_round_trip() {
        assert_eq!(sanitize_trash_id("bad::id/1"), "badid1");
        for server_url in ["http://[::1]:8787", "http://[2001:db8::42]:8787"] {
            let ws_key = cloud_workspace_key(server_url, "user-ipv6");
            assert!(
                ws_key.contains("::"),
                "expected IPv6 literal in workspace key `{ws_key}`"
            );

            let mut active_doc = build_rich_test_doc("nb-ipv6", "IPv6 Active");
            active_doc.id = "nb-ipv6".to_string();
            let mut trash_doc = Document::new(1000, 1400);
            trash_doc.id = "nb-trashed".to_string();
            trash_doc.title = "IPv6 Trashed".to_string();
            let trash_id = sanitize_trash_id("trash-1");
            let deleted_at_ms = now_unix_ms();

            let mut auth = sample_cloud_auth("acc-tok", "ref-tok", 500);
            auth.server_url = server_url.to_string();
            auth.user.user_id = "user-ipv6".to_string();

            let mut global = GlobalSyncState::with_defaults("Web Browser".to_string());
            global.needs_initial_nickname = false;
            global.server_url = server_url.to_string();
            global.server_configured = true;
            global.active_workspace = ActiveWorkspaceTarget::Cloud {
                server_url: server_url.to_string(),
                user_id: "user-ipv6".to_string(),
            };
            global.upsert_cached_server_session(auth);

            let manifest = SyncManifest {
                owner_id: Some(OwnerId::CloudUser("user-ipv6".to_string())),
                ..Default::default()
            };
            let delta = WebStorageDelta {
                global: Some(global.clone()),
                put_workspaces: HashMap::from([(
                    ws_key.clone(),
                    WebWorkspaceMetaSnapshot {
                        active_notebook: 0,
                        notebook_ids: vec!["nb-ipv6".to_string()],
                        trash_entries: vec![(trash_id.clone(), deleted_at_ms)],
                        prefs: UserStudioConfig::default(),
                        manifest,
                        slot_ids: vec!["nb-ipv6".to_string()],
                        slot_dirty_hash: vec![false],
                        slot_placeholder_blank: vec![false],
                        prefs_dirty_pending: false,
                        last_dirty_at_ms: None,
                    },
                )]),
                put_notebooks: HashMap::from([(
                    (ws_key.clone(), "nb-ipv6".to_string()),
                    Arc::new(active_doc),
                )]),
                put_trash: HashMap::from([(
                    (ws_key.clone(), trash_id.clone()),
                    (deleted_at_ms, Arc::new(trash_doc)),
                )]),
                ..Default::default()
            };

            let mut cache = BlobHashCache::default();
            let mut meta_global = None;
            let mut workspaces = HashMap::new();
            let mut notebooks = HashMap::new();
            let mut trash = HashMap::new();
            let mut blobs = HashMap::new();
            persist_delta_into_fake_idb(
                delta,
                &mut cache,
                &mut meta_global,
                &mut workspaces,
                &mut notebooks,
                &mut trash,
                &mut blobs,
            );

            // Simulate `read_full_idb_state` splitting composite keys with `split_scoped_item_key`.
            let mut notebooks_by_ws: HashMap<String, HashMap<String, Document>> = HashMap::new();
            for (scoped, raw) in &notebooks {
                let (parsed_ws, parsed_nb) =
                    split_scoped_item_key(scoped).expect("split IPv6 notebook key");
                assert_eq!(parsed_ws, ws_key);
                assert_eq!(parsed_nb, "nb-ipv6");
                notebooks_by_ws
                    .entry(parsed_ws.to_string())
                    .or_default()
                    .insert(
                        parsed_nb.to_string(),
                        decode_detached_notebook(raw, &blobs).unwrap(),
                    );
            }
            let mut trash_by_ws: HashMap<String, HashMap<String, (i64, Document)>> = HashMap::new();
            for (scoped, (ts, raw)) in &trash {
                let (parsed_ws, parsed_tid) =
                    split_scoped_item_key(scoped).expect("split IPv6 trash key");
                assert_eq!(parsed_ws, ws_key);
                assert_eq!(parsed_tid, trash_id);
                trash_by_ws
                    .entry(parsed_ws.to_string())
                    .or_default()
                    .insert(
                        parsed_tid.to_string(),
                        (*ts, decode_detached_notebook(raw, &blobs).unwrap()),
                    );
            }
            let ws_json = workspaces.get(&ws_key).unwrap();
            let loaded = WebStorageLoadedState {
                global: meta_global.unwrap(),
                workspaces: vec![WebStorageLoadedWorkspace {
                    workspace_key: ws_key,
                    meta: decode_detached_workspace(ws_json, &blobs).unwrap(),
                    notebooks: notebooks_by_ws
                        .remove(&format!(
                            "cloud:{}",
                            cloud_account_cache_key(server_url, "user-ipv6")
                        ))
                        .unwrap(),
                    trash: trash_by_ws
                        .remove(&format!(
                            "cloud:{}",
                            cloud_account_cache_key(server_url, "user-ipv6")
                        ))
                        .unwrap(),
                }],
                revisions: StorageRevisionRegistry::default(),
            };
            let reopened = Session::open_web_storage(Some(loaded));
            assert_eq!(reopened.notebooks.len(), 1);
            assert_eq!(reopened.notebooks[0].id, "nb-ipv6");
            assert_eq!(reopened.notebooks[0].title, "IPv6 Active");
            assert_eq!(reopened.trashed_notebooks.len(), 1);
            assert_eq!(reopened.trashed_notebooks[0].trash_id, trash_id);
            assert_eq!(reopened.trashed_notebooks[0].doc.title, "IPv6 Trashed");
        }
    }

    #[test]
    fn blobs_gc_gen_invalidation_reemits_deleted_blobs() {
        let legacy_json = r#"{"global_rev":4,"workspaces":{"local:p1":{"meta_rev":2,"trash_rev":1,"notebooks":{"nb-1":3}}}}"#;
        let legacy_revs: StorageRevisionRegistry = serde_json::from_str(legacy_json).unwrap();
        assert_eq!(legacy_revs.global_rev, 4);
        assert_eq!(legacy_revs.blobs_gc_gen, 0);

        let mut peer_revs = legacy_revs.clone();
        peer_revs.blobs_gc_gen = 2;
        let mut merged_revs = legacy_revs;
        merged_revs.merge_max(&peer_revs);
        assert_eq!(merged_revs.blobs_gc_gen, 2);

        let doc = build_rich_test_doc("nb-gc", "GC Test");
        let mut cache = BlobHashCache::default();
        let (_, initial_blobs) =
            encode_detached_notebook(&doc, &mut cache, &HashSet::new()).unwrap();
        let mut known_blobs: HashSet<String> =
            initial_blobs.iter().map(|(h, _)| h.clone()).collect();
        let deleted_hash = initial_blobs[0].0.clone();
        let mut local_gc_gen = 0u64;

        // While local_gc_gen matches IDB's blobs_gc_gen, `known_blobs` skips all blobs.
        assert!(!reconcile_known_blobs_for_gc_gen(
            &mut known_blobs,
            &mut local_gc_gen,
            0,
            None,
        ));
        let (_, skipped) = encode_detached_notebook(&doc, &mut cache, &known_blobs).unwrap();
        assert!(skipped.is_empty());

        // When another tab runs GC and bumps `blobs_gc_gen` while dropping `deleted_hash`,
        // reconciling against IDB's remaining live keys causes `deleted_hash` to be re-emitted.
        let mut live_after_peer_gc = known_blobs.clone();
        live_after_peer_gc.remove(&deleted_hash);
        assert!(reconcile_known_blobs_for_gc_gen(
            &mut known_blobs,
            &mut local_gc_gen,
            2,
            Some(live_after_peer_gc),
        ));
        assert_eq!(local_gc_gen, 2);
        let (_, re_emitted) = encode_detached_notebook(&doc, &mut cache, &known_blobs).unwrap();
        assert_eq!(re_emitted.len(), 1);
        assert_eq!(re_emitted[0].0, deleted_hash);

        // Passing `None` falls back to clearing `known_blobs`, guaranteeing every blob re-emits.
        assert!(reconcile_known_blobs_for_gc_gen(
            &mut known_blobs,
            &mut local_gc_gen,
            3,
            None,
        ));
        assert!(known_blobs.is_empty());
        assert_eq!(local_gc_gen, 3);
        let (_, all_re_emitted) = encode_detached_notebook(&doc, &mut cache, &known_blobs).unwrap();
        assert_eq!(all_re_emitted.len(), initial_blobs.len());
    }

    #[test]
    fn failed_delta_cancellation_when_subsequent_deletions_arrive() {
        let big_doc = Arc::new(build_rich_test_doc("nb-big", "Big PDF"));
        let keep_doc = Arc::new(build_rich_test_doc("nb-keep", "Keep"));
        let trash_doc = Arc::new(Document::new(1000, 1400));

        let mut failed = WebStorageDelta {
            put_workspaces: HashMap::from([
                ("local:p1".to_string(), WebWorkspaceMetaSnapshot::default()),
                ("local:p2".to_string(), WebWorkspaceMetaSnapshot::default()),
            ]),
            put_notebooks: HashMap::from([
                (("local:p1".to_string(), "nb-big".to_string()), big_doc),
                (("local:p1".to_string(), "nb-keep".to_string()), keep_doc),
                (
                    ("local:p2".to_string(), "nb-p2".to_string()),
                    Arc::new(Document::new(1000, 1400)),
                ),
            ]),
            put_trash: HashMap::from([
                (
                    ("local:p1".to_string(), "tr-1".to_string()),
                    (100, Arc::clone(&trash_doc)),
                ),
                (
                    ("local:p2".to_string(), "tr-2".to_string()),
                    (200, trash_doc),
                ),
            ]),
            ..Default::default()
        };
        failed.notebook_bases.insert(
            ("local:p1".to_string(), "nb-big".to_string()),
            DocumentMergeBase::default(),
        );
        failed
            .notebook_edit_gens
            .insert(("local:p1".to_string(), "nb-big".to_string()), 7);
        failed
            .notebook_base_revs
            .insert(("local:p1".to_string(), "nb-big".to_string()), 3);

        let mut deletions = WebStorageDelta::default();
        deletions
            .delete_notebooks
            .insert(("local:p1".to_string(), "nb-big".to_string()));
        deletions
            .delete_trash
            .insert(("local:p1".to_string(), "tr-1".to_string()));
        deletions.delete_workspaces.insert("local:p2".to_string());

        assert!(failed.cancel_superseded_by_deletions(&deletions));
        assert!(
            !failed
                .put_notebooks
                .contains_key(&("local:p1".to_string(), "nb-big".to_string()))
        );
        assert!(
            !failed
                .notebook_bases
                .contains_key(&("local:p1".to_string(), "nb-big".to_string()))
        );
        assert!(
            !failed
                .notebook_edit_gens
                .contains_key(&("local:p1".to_string(), "nb-big".to_string()))
        );
        assert!(
            !failed
                .notebook_base_revs
                .contains_key(&("local:p1".to_string(), "nb-big".to_string()))
        );
        assert!(
            !failed
                .put_trash
                .contains_key(&("local:p1".to_string(), "tr-1".to_string()))
        );
        assert!(!failed.put_workspaces.contains_key("local:p2"));
        assert!(
            !failed
                .put_notebooks
                .contains_key(&("local:p2".to_string(), "nb-p2".to_string()))
        );
        assert!(
            !failed
                .put_trash
                .contains_key(&("local:p2".to_string(), "tr-2".to_string()))
        );
        // Unrelated put entries survive.
        assert!(failed.put_workspaces.contains_key("local:p1"));
        assert!(
            failed
                .put_notebooks
                .contains_key(&("local:p1".to_string(), "nb-keep".to_string()))
        );

        // Extracting deletions yields an urgent deletion-only delta while leaving `deletions`
        // free of `delete_*` sets if any puts remained.
        let extracted = deletions
            .take_deletions_only()
            .expect("deletions extracted");
        assert!(extracted.urgent);
        assert_eq!(extracted.delete_notebooks.len(), 1);
        assert_eq!(extracted.delete_trash.len(), 1);
        assert_eq!(extracted.delete_workspaces.len(), 1);
        assert!(deletions.is_empty());
        assert!(deletions.take_deletions_only().is_none());
    }

    fn draw_test_stroke(session: &mut Session, x1: f64, y1: f64, x2: f64, y2: f64) {
        session
            .execute(
                "stroke.draw",
                &json!({
                    "points": [
                        { "x": x1, "y": y1, "pressure": 0.5 },
                        { "x": x2, "y": y2, "pressure": 0.7 }
                    ]
                }),
            )
            .unwrap();
    }

    fn build_single_nb_commit_ack(
        ws_key: &str,
        nb_id: &str,
        delta: &WebStorageDelta,
        nb_rev: u64,
        pre_reconcile_base: DocumentMergeBase,
        pre_commit_base_rev: u64,
        echoed_in_patch: bool,
    ) -> (StorageRevisionRegistry, WebStorageCommitAck) {
        let key = (ws_key.to_string(), nb_id.to_string());
        let mut revs = StorageRevisionRegistry::default();
        revs.workspaces
            .entry(ws_key.to_string())
            .or_default()
            .notebooks
            .insert(nb_id.to_string(), nb_rev);
        let mut committed_notebooks = HashMap::new();
        committed_notebooks.insert(
            key.clone(),
            CommittedNotebookAck {
                edit_gen: delta.notebook_edit_gens.get(&key).copied().unwrap_or(0),
                base: pre_reconcile_base,
                pre_commit_base_rev,
                echoed_in_patch,
            },
        );
        let ack = WebStorageCommitAck {
            revisions: revs.clone(),
            committed_notebooks,
            deleted_notebooks: HashSet::new(),
            echoed_global: false,
            echoed_workspaces: HashSet::new(),
        };
        (revs, ack)
    }

    #[test]
    fn self_commit_tracker_prevents_false_reconcile_and_preserves_undo_history() {
        let mut nb0 = Document::new(1000, 1400);
        nb0.id = "nb-0".to_string();
        let mut nb1 = Document::new(1000, 1400);
        nb1.id = "nb-1".to_string();
        let (ws_key, mut state) = make_two_notebook_loaded_state("p1", nb0, nb1);
        state
            .revisions
            .workspaces
            .entry(ws_key.clone())
            .or_default()
            .notebooks
            .insert("nb-0".to_string(), 1);

        let mut session = Session::open_web_storage(Some(state));
        let key = (ws_key.clone(), "nb-0".to_string());

        // Draw 3 strokes, flush delta1 while CommitAck is still in-flight.
        draw_test_stroke(&mut session, 10.0, 10.0, 40.0, 40.0);
        draw_test_stroke(&mut session, 60.0, 60.0, 90.0, 90.0);
        draw_test_stroke(&mut session, 110.0, 110.0, 140.0, 140.0);
        assert_eq!(session.doc.strokes.len(), 3);
        assert!(session.history.can_undo());

        let delta1 = session.take_web_storage_delta(false);
        assert_eq!(delta1.notebook_base_revs.get(&key).copied(), Some(1));
        let delta1_doc = Arc::clone(delta1.put_notebooks.get(&key).unwrap());

        // User presses Undo before delta1's CommitAck arrives; delta2 captures stale base_rev=1.
        session.execute("edit.undo", &json!({})).unwrap();
        assert_eq!(session.doc.strokes.len(), 2);
        assert!(session.history.can_undo());
        assert!(session.history.can_redo());

        let delta2 = session.take_web_storage_delta(false);
        assert_eq!(delta2.notebook_base_revs.get(&key).copied(), Some(1));
        let delta2_doc = Arc::clone(delta2.put_notebooks.get(&key).unwrap());

        // IndexedDB commits delta1 cleanly to rev 2 and records self-commit metadata.
        let mut tracker = WebSelfCommitTracker::default();
        let (revs2, ack1) = build_single_nb_commit_ack(
            &ws_key,
            "nb-0",
            &delta1,
            2,
            document_merge_base_from_doc(&delta1_doc),
            1,
            false,
        );
        tracker.record_commit(&delta1, &revs2, Some(&ack1));

        // When delta2 flushes with stale base_rev=1 against IDB rev=2 (no peer edits),
        // `resolve_notebook_base` promotes effective_base_rev to 2 so no false reconcile runs.
        let (eff_rev2, _eff_base2) = tracker.resolve_notebook_base(
            &ws_key,
            "nb-0",
            delta2.notebook_base_revs.get(&key).copied().unwrap_or(0),
            delta2.notebook_bases.get(&key),
        );
        assert_eq!(eff_rev2, 2);
        assert!(!(2 > eff_rev2));

        let (revs3, ack2) = build_single_nb_commit_ack(
            &ws_key,
            "nb-0",
            &delta2,
            3,
            document_merge_base_from_doc(&delta2_doc),
            eff_rev2,
            false,
        );
        tracker.record_commit(&delta2, &revs3, Some(&ack2));

        // Draining both clean ACKs keeps all 2 remaining strokes and intact Undo/Redo history.
        session.acknowledge_web_storage_commit(ack1);
        session.acknowledge_web_storage_commit(ack2);
        assert_eq!(session.doc.strokes.len(), 2);
        assert!(session.history.can_undo());
        assert!(session.history.can_redo());

        session.execute("edit.undo", &json!({})).unwrap();
        assert_eq!(session.doc.strokes.len(), 1);
        session.execute("edit.redo", &json!({})).unwrap();
        assert_eq!(session.doc.strokes.len(), 2);
        session.execute("edit.redo", &json!({})).unwrap();
        assert_eq!(session.doc.strokes.len(), 3);
    }

    #[test]
    fn self_commit_tracker_still_reconciles_peer_edits_and_preserves_local_undo() {
        let mut nb0 = Document::new(1000, 1400);
        nb0.id = "nb-0".to_string();
        let mut nb1 = Document::new(1000, 1400);
        nb1.id = "nb-1".to_string();
        let (ws_key, mut state) = make_two_notebook_loaded_state("p1", nb0, nb1);
        state
            .revisions
            .workspaces
            .entry(ws_key.clone())
            .or_default()
            .notebooks
            .insert("nb-0".to_string(), 1);

        let mut session = Session::open_web_storage(Some(state));
        let key = (ws_key.clone(), "nb-0".to_string());

        draw_test_stroke(&mut session, 10.0, 10.0, 40.0, 40.0);
        draw_test_stroke(&mut session, 60.0, 60.0, 90.0, 90.0);
        let delta1 = session.take_web_storage_delta(false);
        let delta1_doc = Arc::clone(delta1.put_notebooks.get(&key).unwrap());

        session.execute("edit.undo", &json!({})).unwrap();
        let delta2 = session.take_web_storage_delta(false);
        let delta2_doc = Arc::clone(delta2.put_notebooks.get(&key).unwrap());

        let mut tracker = WebSelfCommitTracker::default();
        let (revs2, ack1) = build_single_nb_commit_ack(
            &ws_key,
            "nb-0",
            &delta1,
            2,
            document_merge_base_from_doc(&delta1_doc),
            1,
            false,
        );
        tracker.record_commit(&delta1, &revs2, Some(&ack1));

        // Peer tab writes an additional stroke on top of IDB rev 2 -> rev 3 ([S1, S2, S_peer]).
        let mut idb_doc_rev3 = (*delta1_doc).clone();
        let sid = idb_doc_rev3.alloc_stroke_id();
        let pts = vec![
            StrokeSample::from_xy_pressure(300.0, 300.0, 0.5),
            StrokeSample::from_xy_pressure(350.0, 350.0, 0.7),
        ];
        idb_doc_rev3.strokes.push(Arc::new(InkStroke::new(
            sid,
            PenSettings::fountain_pen(),
            pts.clone(),
            pts,
        )));
        idb_doc_rev3.sync_active_to_pages();

        let (eff_rev2, eff_base2) = tracker.resolve_notebook_base(
            &ws_key,
            "nb-0",
            delta2.notebook_base_revs.get(&key).copied().unwrap_or(0),
            delta2.notebook_bases.get(&key),
        );
        assert_eq!(eff_rev2, 2);
        assert!(3 > eff_rev2);

        let resolved =
            reconcile_concurrent_notebook_commit(&delta2_doc, &idb_doc_rev3, eff_base2, 5_000);
        // Preserves peer's stroke while honoring local undo of S2 -> [S1, S_peer].
        assert_eq!(resolved.merged_doc.strokes.len(), 2);
    }

    #[test]
    fn self_commit_tracker_after_reconciled_commit_keeps_peer_work_and_local_undo() {
        let mut nb0 = Document::new(1000, 1400);
        nb0.id = "nb-0".to_string();
        let mut nb1 = Document::new(1000, 1400);
        nb1.id = "nb-1".to_string();
        let (ws_key, mut state) = make_two_notebook_loaded_state("p1", nb0, nb1);
        state
            .revisions
            .workspaces
            .entry(ws_key.clone())
            .or_default()
            .notebooks
            .insert("nb-0".to_string(), 1);

        let mut peer_doc = state.workspaces[0].notebooks.get("nb-0").unwrap().clone();
        let peer_sid = peer_doc.alloc_stroke_id();
        let peer_pts = vec![
            StrokeSample::from_xy_pressure(400.0, 400.0, 0.5),
            StrokeSample::from_xy_pressure(460.0, 460.0, 0.7),
        ];
        peer_doc.strokes.push(Arc::new(InkStroke::new(
            peer_sid,
            PenSettings::fountain_pen(),
            peer_pts.clone(),
            peer_pts,
        )));
        peer_doc.sync_active_to_pages();

        let mut session = Session::open_web_storage(Some(state));
        let key = (ws_key.clone(), "nb-0".to_string());

        draw_test_stroke(&mut session, 10.0, 10.0, 40.0, 40.0);
        draw_test_stroke(&mut session, 60.0, 60.0, 90.0, 90.0);
        let delta1 = session.take_web_storage_delta(false);
        let delta1_doc = Arc::clone(delta1.put_notebooks.get(&key).unwrap());

        session.execute("edit.undo", &json!({})).unwrap();
        let delta2 = session.take_web_storage_delta(false);
        let delta2_doc = Arc::clone(delta2.put_notebooks.get(&key).unwrap());

        // delta1 reconciles with peer's rev 2 commit -> IDB reaches rev 3 with [S_peer, S1, S2].
        let resolved1 = reconcile_concurrent_notebook_commit(
            &delta1_doc,
            &peer_doc,
            delta1.notebook_bases.get(&key),
            5_000,
        );
        assert_eq!(resolved1.merged_doc.strokes.len(), 3);

        let mut tracker = WebSelfCommitTracker::default();
        let (revs3, ack1) = build_single_nb_commit_ack(
            &ws_key,
            "nb-0",
            &delta1,
            3,
            document_merge_base_from_doc(&delta1_doc),
            1,
            true,
        );
        tracker.record_commit(&delta1, &revs3, Some(&ack1));

        // Follow-up delta2 still has base_rev=1; because delta1 reconciled peer content, tracker
        // keeps effective_base_rev=1 (<3) and supplies delta1's pre-reconcile base so 3-way
        // merge removes S2 while keeping S_peer and S1.
        let (eff_rev2, eff_base2) = tracker.resolve_notebook_base(
            &ws_key,
            "nb-0",
            delta2.notebook_base_revs.get(&key).copied().unwrap_or(0),
            delta2.notebook_bases.get(&key),
        );
        assert_eq!(eff_rev2, 1);
        assert!(3 > eff_rev2);

        let resolved2 = reconcile_concurrent_notebook_commit(
            &delta2_doc,
            &resolved1.merged_doc,
            eff_base2,
            6_000,
        );
        assert_eq!(resolved2.merged_doc.strokes.len(), 2);
    }

    #[test]
    fn cross_tab_patch_prunes_deleted_server_accounts_without_resurrection() {
        let mut session = Session::open_web_storage(None);
        session.complete_first_access_nickname("Tester").unwrap();

        let uuid_old = "550e8400-e29b-41d4-a716-446655440050";
        let uuid_new = "550e8400-e29b-41d4-a716-446655440060";
        let mut old_acct = sample_cloud_auth("tok-1", "ref-1", 100);
        old_acct.user.user_id = uuid_old.to_string();
        old_acct.user.email = Some("alyx@gmail.com".to_string());
        let mut new_acct = sample_cloud_auth("tok-2", "ref-2", 200);
        new_acct.user.user_id = uuid_new.to_string();
        new_acct.user.email = Some("alyx@gmail.com".to_string());

        let pull_old = SyncPullResponse {
            server_cursor: 1,
            user: old_acct.user.clone(),
            notebooks: Vec::new(),
            folders: Vec::new(),
            studio_prefs: None,
            session_state: None,
            e2ee_state: Default::default(),
            encryption_mode: Default::default(),
            e2ee_key_bundle: None,
        };
        session.enter_online_server_session(old_acct.clone(), pull_old);

        let mut peer_global = session.sync.global.clone();
        peer_global.remember_server_account(&new_acct);
        peer_global.upsert_cached_server_session(new_acct.clone());
        let old_ws_key = cloud_workspace_key(&old_acct.server_url, uuid_old);
        peer_global.forget_server_account(&old_acct.server_url, uuid_old);

        let mut patch = WebStorageRemotePatch {
            global: Some(peer_global),
            ..Default::default()
        };
        patch.delete_workspaces.insert(old_ws_key.clone());

        let result = session.apply_web_storage_remote_patch(patch);
        assert!(result.active_workspace_removed);
        assert_eq!(session.remembered_server_accounts().len(), 1);
        assert_eq!(session.remembered_server_accounts()[0].user_id, uuid_new);
        assert!(!session.has_cached_server_account(&old_acct.server_url, uuid_old));

        // Direct helper also clears active_workspace pointer when deleted.
        let mut merged_global = session.sync.global.clone();
        merged_global.active_workspace = ActiveWorkspaceTarget::Cloud {
            server_url: new_acct.server_url.clone(),
            user_id: uuid_new.to_string(),
        };
        let mut del = HashSet::new();
        del.insert(cloud_workspace_key(&new_acct.server_url, uuid_new));
        prune_deleted_workspaces_from_global(&mut merged_global, &del);
        assert!(merged_global.remembered_server_accounts.is_empty());
        assert!(merged_global.cached_server_sessions.is_empty());
        assert_eq!(merged_global.active_workspace, ActiveWorkspaceTarget::Local);
    }

    #[test]
    fn detached_storage_roundtrips_and_tracks_blob_hashes_for_custom_covers() {
        let cov_bytes = Arc::new(vec![137u8, 80, 78, 71, 13, 10, 26, 10, 42, 43, 44]);
        let mut doc = Document::new(800, 1000);
        assert!(doc.ensure_cover_page());
        doc.custom_cover = Some(EmbeddedCoverImage {
            id: "cov_1".to_string(),
            name: "Custom Art".to_string(),
            png_bytes: Arc::clone(&cov_bytes),
        });
        doc.sync_active_to_pages();

        let mut cache = BlobHashCache::default();
        let known = HashSet::new();
        let (nb_bytes, nb_blobs) = encode_detached_notebook(&doc, &mut cache, &known).unwrap();
        assert_eq!(nb_blobs.len(), 1);
        let nb_hashes = extract_detached_notebook_blob_hashes(&nb_bytes);
        assert_eq!(nb_hashes, vec![nb_blobs[0].0.clone()]);
        let nb_blob_map: HashMap<String, Arc<Vec<u8>>> = nb_blobs.into_iter().collect();
        let decoded_doc = decode_detached_notebook(&nb_bytes, &nb_blob_map).unwrap();
        assert!(decoded_doc.has_cover_page());
        assert_eq!(decoded_doc.custom_cover, doc.custom_cover);

        let mut meta = WebWorkspaceMetaSnapshot::default();
        meta.prefs.custom_covers.push(CustomNotebookCover {
            id: "cov_1".to_string(),
            name: "Custom Art".to_string(),
            width: 800,
            height: 1000,
            png_bytes: Arc::clone(&cov_bytes),
        });
        let (ws_json, ws_blobs) = encode_detached_workspace(&meta, &mut cache, &known).unwrap();
        assert_eq!(ws_blobs.len(), 1);
        let ws_hashes = extract_detached_workspace_blob_hashes(&ws_json);
        assert_eq!(ws_hashes, vec![ws_blobs[0].0.clone()]);
        let ws_blob_map: HashMap<String, Arc<Vec<u8>>> = ws_blobs.into_iter().collect();
        let decoded_ws = decode_detached_workspace(&ws_json, &ws_blob_map).unwrap();
        assert_eq!(decoded_ws.prefs.custom_covers, meta.prefs.custom_covers);
    }
}

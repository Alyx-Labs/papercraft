use std::collections::{HashMap, HashSet};
use std::ops::Range;

use papercraft_doc::{Document, NotebookPage};
use papercraft_sync_protocol::{
    AcceptedFolderSync, ConflictNotebookSync, LocalNotebookChange, LocalPrefsPush,
    LocalSessionStatePush, MAX_PUSH_BATCH_SIZE, RemoteFolderRecord, RemoteNotebookRecord,
    RemotePrefsRecord, RemoteSessionStateRecord, ServerCompatibilityStatus, ServerInfoResponse,
    SyncPullResponse, SyncPushRequest, SyncPushResponse, UserProfile,
    canonical_document_all_hashes, canonical_document_hash, canonical_document_page_hashes,
    now_unix_ms,
};

use crate::client::SyncHttpClient;
use crate::merge::{
    DocumentMergeBase, MergeDecision, PageElementFingerprints, compute_document_page_elements,
    merge_documents_three_way,
};
use crate::types::{
    ActiveAccountSession, NotebookTombstone, RemoteNotebookUpdate, SyncBatch, SyncCycleOutcome,
    SyncError,
};

const TARGET_PUSH_CHUNK_BYTES: usize = 24 * 1024 * 1024;
const MAX_CONFLICT_RETRIES: u8 = 3;

#[derive(Clone)]
struct WorkingPushItem {
    doc: Document,
    base_version: u64,
    content_hash: String,
    merge_base: DocumentMergeBase,
    pre_rebase_ancestor: Option<DocumentMergeBase>,
    was_rebased: bool,
    synthesized_timestamps: bool,
    sent_page_hashes: Vec<String>,
    sent_page_elements: Vec<PageElementFingerprints>,
}

/// Pure step-by-step sync state machine shared by blocking desktop HTTP and async web `fetch`.
pub struct SyncCycleDriver {
    working_items: HashMap<String, WorkingPushItem>,
    item_order: Vec<String>,
    pending_tombstones: Vec<NotebookTombstone>,
    working_prefs_push: Option<LocalPrefsPush>,
    working_session_state_push: Option<LocalSessionStatePush>,
    changes: Vec<LocalNotebookChange>,
    ranges: Vec<Range<usize>>,
    cursor: usize,
    prefs_only_pending: bool,
    sent_initial_meta: bool,
    retry_queue: Vec<String>,
    retry_round: u8,
    last_pulled_cursor: u64,
    had_push_requests: bool,
    push_dispatched: bool,
    need_final_pull: bool,
    pre_pull_user: Option<UserProfile>,
    pre_pull_folders: Vec<RemoteFolderRecord>,
    pre_pull_prefs: Option<RemotePrefsRecord>,
    pre_pull_session_state: Option<RemoteSessionStateRecord>,
    accum: PushAccum,
}

impl SyncCycleDriver {
    /// Prepares chunked push requests from a captured [`SyncBatch`].
    pub fn new(batch: &SyncBatch) -> Self {
        let now = now_unix_ms();
        let mut working_items = HashMap::new();
        let mut item_order = Vec::new();
        for snap in &batch.local_docs {
            if !batch.force_overwrite && !snap.cloud_dirty && snap.base_version > 0 {
                continue;
            }
            let mut doc = snap.doc.clone();
            let synthesized_timestamps = doc.created_at_ms == 0 || doc.updated_at_ms == 0;
            normalize_push_doc(&mut doc, &snap.notebook_id, now);
            let hashes = canonical_document_all_hashes(&doc);
            let content_hash = if snap.content_hash.is_empty() {
                hashes.content_hash
            } else {
                snap.content_hash.clone()
            };
            let elements = compute_document_page_elements(&doc);
            item_order.push(snap.notebook_id.clone());
            working_items.insert(
                snap.notebook_id.clone(),
                WorkingPushItem {
                    doc,
                    base_version: snap.base_version,
                    content_hash,
                    merge_base: snap.merge_base.clone(),
                    pre_rebase_ancestor: None,
                    was_rebased: false,
                    synthesized_timestamps,
                    sent_page_hashes: hashes.page_hashes,
                    sent_page_elements: elements,
                },
            );
        }

        let mut driver = Self {
            working_items,
            item_order,
            pending_tombstones: batch.tombstones.clone(),
            working_prefs_push: batch.prefs_push.clone(),
            working_session_state_push: batch.session_state_push.clone(),
            changes: Vec::new(),
            ranges: Vec::new(),
            cursor: 0,
            prefs_only_pending: false,
            sent_initial_meta: false,
            retry_queue: Vec::new(),
            retry_round: 0,
            last_pulled_cursor: batch.client_cursor,
            had_push_requests: false,
            push_dispatched: false,
            need_final_pull: false,
            pre_pull_user: None,
            pre_pull_folders: Vec::new(),
            pre_pull_prefs: None,
            pre_pull_session_state: None,
            accum: PushAccum::default(),
        };
        driver.rebuild_push_plan(batch, true);
        driver
    }

    /// Cursor to pass to `GET /api/v1/sync/pull?since=...` after pre-pull/pushes.
    #[must_use]
    pub fn pull_since_cursor(&self) -> u64 {
        self.last_pulled_cursor
    }

    /// Returns `true` when at least one `SyncPushRequest` was produced and processed.
    #[must_use]
    pub fn had_push_requests(&self) -> bool {
        self.had_push_requests
    }

    /// Marks that a push chunk request is being dispatched over the network so an interrupted
    /// HTTP ACK can still recover via [`Self::attempted_push_bases`].
    pub fn note_push_dispatched(&mut self) {
        self.push_dispatched = true;
    }

    /// Returns `true` when a post-push pull is required (concurrent writes or legacy server).
    #[must_use]
    pub fn needs_final_pull(&self) -> bool {
        self.need_final_pull
    }

    /// Returns `true` when another HTTP conflict pull-and-retry round is permitted.
    #[must_use]
    pub fn can_retry_http_conflict(&self) -> bool {
        self.retry_round < MAX_CONFLICT_RETRIES && !self.working_items.is_empty()
    }

    /// Captures snapshots of unacknowledged in-flight pushes so a dropped HTTP ACK can still
    /// recognize and rebase cleanly onto our own server record on the next sync attempt.
    #[must_use]
    pub fn attempted_push_bases(&self) -> HashMap<String, DocumentMergeBase> {
        if !self.had_push_requests && !self.push_dispatched {
            return HashMap::new();
        }
        self.working_items
            .iter()
            .map(|(id, item)| {
                (
                    id.clone(),
                    DocumentMergeBase {
                        pending_push_hash: Some(item.content_hash.clone()),
                        pending_push_page_hashes: item.sent_page_hashes.clone(),
                        pending_push_page_elements: item.sent_page_elements.clone(),
                        ..Default::default()
                    },
                )
            })
            .collect()
    }

    /// Reconciles an initial pull response against dirty local snapshots BEFORE pushing,
    /// automatically fast-forwarding identical records and 3-way merging diverged edits.
    pub fn apply_pre_pull(&mut self, pull_resp: SyncPullResponse, batch: &SyncBatch) {
        self.last_pulled_cursor = self.last_pulled_cursor.max(pull_resp.server_cursor);
        self.pre_pull_user = Some(pull_resp.user.clone());
        self.pre_pull_folders = pull_resp.folders;
        self.pre_pull_prefs = pull_resp.studio_prefs.clone();
        self.pre_pull_session_state = pull_resp.session_state.clone();

        if let Some(ref remote_prefs) = pull_resp.studio_prefs
            && let Some(ref local_prefs) = self.working_prefs_push
            && remote_prefs.content_hash == local_prefs.content_hash
        {
            self.accum.ack_prefs = Some((remote_prefs.version, remote_prefs.content_hash.clone()));
            self.working_prefs_push = None;
        }
        if let Some(ref remote_ss) = pull_resp.session_state
            && let Some(ref mut local_ss) = self.working_session_state_push
        {
            if remote_ss.content_hash == local_ss.content_hash {
                self.accum.ack_session_state =
                    Some((remote_ss.version, remote_ss.content_hash.clone()));
                self.working_session_state_push = None;
            } else if remote_ss.version > local_ss.base_version {
                let local_ts = local_ss.state.as_ref().map_or(0, |s| s.updated_at_ms);
                let remote_ts = remote_ss
                    .state
                    .as_ref()
                    .map_or(remote_ss.updated_at_ms, |s| {
                        s.updated_at_ms.max(remote_ss.updated_at_ms)
                    });
                if local_ts > remote_ts {
                    local_ss.base_version = remote_ss.version;
                } else {
                    self.working_session_state_push = None;
                }
            }
        }

        let tombstone_ids: HashSet<String> = self
            .pending_tombstones
            .iter()
            .map(|t| t.notebook_id.clone())
            .collect();

        for rec in pull_resp.notebooks {
            if self.working_items.contains_key(&rec.notebook_id) {
                self.reconcile_pulled_record_against_working(&rec);
            } else if !tombstone_ids.contains(&rec.notebook_id) {
                upsert_downloaded_update(&rec, &mut self.accum.downloaded_updates);
            }
        }

        self.rebuild_push_plan(batch, !self.sent_initial_meta);
    }

    /// Handles a server HTTP `409` on push by pulling the latest server state, rebasing remaining
    /// dirty items, and resetting the push plan for retry.
    pub fn apply_http_conflict_pull(
        &mut self,
        pull_resp: SyncPullResponse,
        batch: &SyncBatch,
    ) -> bool {
        if !self.can_retry_http_conflict() {
            return false;
        }
        self.retry_round = self.retry_round.saturating_add(1);
        self.apply_pre_pull(pull_resp, batch);
        !self.changes.is_empty() || self.prefs_only_pending
    }

    fn reconcile_pulled_record_against_working(&mut self, rec: &RemoteNotebookRecord) {
        let Some(mut item) = self.working_items.remove(&rec.notebook_id) else {
            return;
        };
        if rec.deleted {
            upsert_downloaded_update(rec, &mut self.accum.conflict_updates);
            return;
        }
        let Some(ref server_doc) = rec.document else {
            self.working_items.insert(rec.notebook_id.clone(), item);
            return;
        };
        match merge_documents_three_way(&item.doc, server_doc, &item.merge_base) {
            MergeDecision::FastForward(reconciled) => {
                let timestamps_ahead = !item.synthesized_timestamps
                    && (reconciled.updated_at_ms > server_doc.updated_at_ms
                        || reconciled.meta_updated_at_ms > server_doc.meta_updated_at_ms
                        || (server_doc.created_at_ms == 0 && reconciled.created_at_ms > 0));
                if timestamps_ahead {
                    record_pre_rebase_ancestor(&mut item);
                    item.doc = reconciled;
                    item.base_version = rec.version;
                    item.was_rebased = true;
                    update_item_merge_base_from_server(&mut item, server_doc, &rec.content_hash);
                    refresh_item_push_hashes(&mut item);
                    self.working_items.insert(rec.notebook_id.clone(), item);
                } else {
                    upsert_downloaded_update(rec, &mut self.accum.downloaded_updates);
                }
            }
            MergeDecision::Merged { doc, .. } => {
                record_pre_rebase_ancestor(&mut item);
                item.doc = doc;
                item.base_version = rec.version;
                item.was_rebased = true;
                update_item_merge_base_from_server(&mut item, server_doc, &rec.content_hash);
                refresh_item_push_hashes(&mut item);
                self.working_items.insert(rec.notebook_id.clone(), item);
            }
            MergeDecision::Conflict => {
                upsert_downloaded_update(rec, &mut self.accum.conflict_updates);
            }
        }
    }

    fn rebuild_push_plan(&mut self, batch: &SyncBatch, include_meta: bool) {
        let now = now_unix_ms();
        let mut changes = Vec::new();
        for id in &self.item_order {
            if let Some(item) = self.working_items.get(id) {
                changes.push(build_local_notebook_change(id, item, now));
            }
        }
        for tomb in &self.pending_tombstones {
            changes.push(LocalNotebookChange {
                notebook_id: tomb.notebook_id.clone(),
                base_version: tomb.base_version,
                deleted: true,
                updated_at_ms: tomb.deleted_at_ms,
                deleted_at_ms: Some(tomb.deleted_at_ms),
                content_hash: "deleted".to_string(),
                body_hash: String::new(),
                meta_hash: String::new(),
                meta_updated_at_ms: tomb.deleted_at_ms,
                document: None,
                encrypted_blob_b64: None,
                ciphertext_sha256: None,
            });
        }
        self.changes = changes;
        self.ranges =
            plan_push_chunk_ranges(&self.changes, MAX_PUSH_BATCH_SIZE, TARGET_PUSH_CHUNK_BYTES);
        self.cursor = 0;
        self.prefs_only_pending = include_meta
            && self.changes.is_empty()
            && (self.working_prefs_push.is_some()
                || self.working_session_state_push.is_some()
                || !batch.folder_changes.is_empty());
    }

    fn rebuild_retry_push_plan(&mut self) {
        let now = now_unix_ms();
        let retry_ids = std::mem::take(&mut self.retry_queue);
        let mut seen = HashSet::new();
        let mut changes = Vec::new();
        for id in retry_ids {
            if !seen.insert(id.clone()) {
                continue;
            }
            if let Some(item) = self.working_items.get(&id) {
                changes.push(build_local_notebook_change(&id, item, now));
            }
        }
        self.changes = changes;
        self.ranges =
            plan_push_chunk_ranges(&self.changes, MAX_PUSH_BATCH_SIZE, TARGET_PUSH_CHUNK_BYTES);
        self.cursor = 0;
        self.prefs_only_pending = false;
    }

    /// Returns the next chunked push request, or `None` once all push requests have completed.
    pub fn next_push_request(&self, batch: &SyncBatch) -> Option<SyncPushRequest> {
        if self.prefs_only_pending {
            return Some(SyncPushRequest {
                client_cursor: self.last_pulled_cursor,
                device_name: batch.device_name.clone(),
                changes: Vec::new(),
                folders: batch.folder_changes.clone(),
                studio_prefs: self.working_prefs_push.clone(),
                session_state: self.working_session_state_push.clone(),
                force_overwrite: batch.force_overwrite,
            });
        }
        let range = self.ranges.get(self.cursor)?.clone();
        let include_meta = !self.sent_initial_meta && self.cursor == 0;
        let prefs_for_chunk = if include_meta {
            self.working_prefs_push.clone()
        } else {
            None
        };
        let session_state_for_chunk = if include_meta {
            self.working_session_state_push.clone()
        } else {
            None
        };
        let folders_for_chunk = if include_meta {
            batch.folder_changes.clone()
        } else {
            Vec::new()
        };
        Some(SyncPushRequest {
            client_cursor: self.last_pulled_cursor,
            device_name: batch.device_name.clone(),
            changes: self.changes[range].to_vec(),
            folders: folders_for_chunk,
            studio_prefs: prefs_for_chunk,
            session_state: session_state_for_chunk,
            force_overwrite: batch.force_overwrite,
        })
    }

    /// Records the server's push response, automatically queuing any conflict-merged notebooks for
    /// seamless retry before advancing to the next chunk.
    pub fn record_push_chunk_response(&mut self, resp: SyncPushResponse, batch: &SyncBatch) {
        self.had_push_requests = true;
        let include_meta = self.prefs_only_pending || (!self.sent_initial_meta && self.cursor == 0);
        if include_meta {
            self.sent_initial_meta = true;
        }
        let sent_prefs = if include_meta {
            self.working_prefs_push.as_ref()
        } else {
            None
        };
        let sent_session_state = if include_meta {
            self.working_session_state_push.as_ref()
        } else {
            None
        };

        self.accum.highest_cursor = self.accum.highest_cursor.max(resp.server_cursor);
        let clean_chunk = resp.conflicts.is_empty()
            && resp.folder_conflicts.is_empty()
            && resp.prefs_conflict.is_none()
            && resp.session_state_conflict.is_none();
        let known_prefs_ver = self
            .pre_pull_prefs
            .as_ref()
            .map_or(0, |p| p.version)
            .max(self.accum.ack_prefs.as_ref().map_or(0, |(v, _)| *v));
        let concurrent_prefs_change = sent_prefs.is_none() && resp.prefs_version > known_prefs_ver;
        let known_ss_ver = self
            .pre_pull_session_state
            .as_ref()
            .map_or(0, |s| s.version)
            .max(self.accum.ack_session_state.as_ref().map_or(0, |(v, _)| *v));
        let concurrent_ss_change =
            sent_session_state.is_none() && resp.session_state_version > known_ss_ver;
        if !self.need_final_pull
            && clean_chunk
            && !concurrent_prefs_change
            && !concurrent_ss_change
            && let Some(cursor_before) = resp.cursor_before_push
            && cursor_before <= self.last_pulled_cursor
        {
            self.last_pulled_cursor = self.last_pulled_cursor.max(resp.server_cursor);
        } else {
            self.need_final_pull = true;
        }
        record_prefs_and_folders(&resp, sent_prefs, sent_session_state, &mut self.accum);

        for acc in resp.accepted {
            self.accum.pushed_count += 1;
            if acc.deleted {
                self.pending_tombstones
                    .retain(|t| t.notebook_id != acc.notebook_id);
                self.accum.cleared_tombstones.push(acc.notebook_id);
            } else {
                if let Some(item) = self.working_items.remove(&acc.notebook_id) {
                    self.accum
                        .accepted_page_hashes
                        .insert(acc.notebook_id.clone(), item.sent_page_hashes);
                    self.accum
                        .accepted_page_elements
                        .insert(acc.notebook_id.clone(), item.sent_page_elements);
                    if item.was_rebased {
                        if let Some(ancestor) = item.pre_rebase_ancestor {
                            self.accum
                                .rebased_ancestors
                                .insert(acc.notebook_id.clone(), ancestor);
                        }
                        self.accum
                            .rebased_docs
                            .insert(acc.notebook_id.clone(), item.doc);
                    }
                }
                self.accum.accepted_uploads.push(acc);
            }
        }

        for conflict in resp.conflicts {
            self.resolve_or_queue_retry(conflict, batch.force_overwrite);
        }

        if self.prefs_only_pending {
            self.prefs_only_pending = false;
        } else if self.cursor < self.ranges.len() {
            self.cursor += 1;
        }

        if !self.prefs_only_pending
            && self.cursor >= self.ranges.len()
            && !self.retry_queue.is_empty()
            && self.retry_round < MAX_CONFLICT_RETRIES
        {
            self.retry_round = self.retry_round.saturating_add(1);
            self.rebuild_retry_push_plan();
        }
    }

    fn resolve_or_queue_retry(&mut self, conflict: ConflictNotebookSync, force_overwrite: bool) {
        if !force_overwrite
            && self.retry_round < MAX_CONFLICT_RETRIES
            && !conflict.server_record.deleted
            && let Some(ref server_doc) = conflict.server_record.document
            && let Some(mut item) = self.working_items.remove(&conflict.notebook_id)
        {
            match merge_documents_three_way(&item.doc, server_doc, &item.merge_base) {
                MergeDecision::FastForward(_) => {
                    self.accum
                        .cleared_tombstones
                        .push(conflict.notebook_id.clone());
                    upsert_downloaded_update(
                        &conflict.server_record,
                        &mut self.accum.downloaded_updates,
                    );
                    return;
                }
                MergeDecision::Merged { doc, .. } => {
                    record_pre_rebase_ancestor(&mut item);
                    item.doc = doc;
                    item.base_version = conflict.server_record.version;
                    item.was_rebased = true;
                    update_item_merge_base_from_server(
                        &mut item,
                        server_doc,
                        &conflict.server_record.content_hash,
                    );
                    refresh_item_push_hashes(&mut item);
                    self.working_items
                        .insert(conflict.notebook_id.clone(), item);
                    self.retry_queue.push(conflict.notebook_id);
                    return;
                }
                MergeDecision::Conflict => {}
            }
        }
        self.pending_tombstones
            .retain(|t| t.notebook_id != conflict.notebook_id);
        handle_conflict(&conflict, &mut self.accum);
    }

    /// Finishes the cycle directly from the stored `pre_pull` response when no push was required.
    pub fn finish_from_pre_pull(
        mut self,
        refreshed_session: Option<ActiveAccountSession>,
    ) -> SyncCycleOutcome {
        let user = self.pre_pull_user.take().unwrap_or(UserProfile {
            user_id: String::new(),
            email: None,
            username: String::new(),
            display_name: String::new(),
            created_at_ms: 0,
            must_change_password: false,
            e2ee_state: papercraft_sync_protocol::E2eeAccountState::LegacyPlaintext,
            encryption_mode: papercraft_sync_protocol::AccountEncryptionMode::Unencrypted,
        });
        let pull_resp = SyncPullResponse {
            server_cursor: self.last_pulled_cursor,
            user,
            notebooks: Vec::new(),
            folders: std::mem::take(&mut self.pre_pull_folders),
            studio_prefs: self.pre_pull_prefs.take(),
            session_state: self.pre_pull_session_state.take(),
            e2ee_state: papercraft_sync_protocol::E2eeAccountState::LegacyPlaintext,
            encryption_mode: papercraft_sync_protocol::AccountEncryptionMode::Unencrypted,
            e2ee_key_bundle: None,
        };
        self.finish(pull_resp, refreshed_session)
    }

    /// Merges the final pull payload with recorded push acknowledgements into [`SyncCycleOutcome`].
    pub fn finish(
        mut self,
        pull_resp: SyncPullResponse,
        refreshed_session: Option<ActiveAccountSession>,
    ) -> SyncCycleOutcome {
        merge_pulled_records(
            &pull_resp.notebooks,
            &self.accum.accepted_uploads,
            &self.accum.cleared_tombstones,
            &self.accum.conflict_updates,
            &mut self.accum.downloaded_updates,
        );
        let downloaded_folders = merge_pulled_folders(
            &self.pre_pull_folders,
            pull_resp.folders,
            &self.accum.accepted_folders,
        );
        let merged_pull_prefs = match (self.pre_pull_prefs.take(), pull_resp.studio_prefs) {
            (Some(a), Some(b)) => Some(if b.version >= a.version { b } else { a }),
            (None, Some(b)) => Some(b),
            (Some(a), None) => Some(a),
            (None, None) => None,
        };
        let updated_prefs = select_pulled_prefs(
            merged_pull_prefs,
            self.accum.prefs_conflict,
            self.accum.ack_prefs.as_ref(),
        );
        let merged_pull_session_state =
            match (self.pre_pull_session_state.take(), pull_resp.session_state) {
                (Some(a), Some(b)) => Some(if b.version >= a.version { b } else { a }),
                (None, Some(b)) => Some(b),
                (Some(a), None) => Some(a),
                (None, None) => None,
            };
        let updated_session_state = select_pulled_session_state(
            merged_pull_session_state,
            self.accum.session_state_conflict,
            self.accum.ack_session_state.as_ref(),
        );
        let new_cursor = pull_resp.server_cursor.max(self.accum.highest_cursor);

        SyncCycleOutcome {
            new_cursor,
            refreshed_session,
            server_user: pull_resp.user,
            accepted_uploads: self.accum.accepted_uploads,
            accepted_page_hashes: self.accum.accepted_page_hashes,
            accepted_page_elements: self.accum.accepted_page_elements,
            rebased_docs: self.accum.rebased_docs,
            rebased_ancestors: self.accum.rebased_ancestors,
            accepted_folders: self.accum.accepted_folders,
            cleared_tombstones: self.accum.cleared_tombstones,
            pulled_count: self
                .accum
                .downloaded_updates
                .len()
                .saturating_add(self.accum.conflict_updates.len()),
            downloaded_updates: self.accum.downloaded_updates,
            conflict_updates: self.accum.conflict_updates,
            downloaded_folders,
            updated_prefs,
            ack_prefs: self.accum.ack_prefs,
            updated_session_state,
            ack_session_state: self.accum.ack_session_state,
            pushed_count: self.accum.pushed_count,
            synced_at_ms: now_unix_ms(),
        }
    }
}

pub fn run_sync_cycle(
    client: &SyncHttpClient,
    session: &mut ActiveAccountSession,
    batch: &SyncBatch,
) -> Result<SyncCycleOutcome, SyncError> {
    run_sync_cycle_with_recovery(client, session, batch).map_err(|(err, _)| err)
}

/// Runs a full sync cycle, verifying `/api/v1/health` compatibility before pull/push and
/// returning unacknowledged in-flight push fingerprints alongside any transport/server error.
pub fn run_sync_cycle_with_recovery(
    client: &SyncHttpClient,
    session: &mut ActiveAccountSession,
    batch: &SyncBatch,
) -> Result<SyncCycleOutcome, (SyncError, HashMap<String, DocumentMergeBase>)> {
    let server_info = client
        .health(&session.server_url)
        .map_err(|err| (err, HashMap::new()))?;
    run_sync_cycle_with_recovery_and_info(
        client,
        session,
        batch,
        &server_info,
        env!("CARGO_PKG_VERSION"),
    )
}

/// Runs a full sync cycle using a pre-fetched `/api/v1/health` [`ServerInfoResponse`], blocking
/// before any pull or push when the server protocol or SemVer is incompatible with
/// `client_version`.
pub fn run_sync_cycle_with_recovery_and_info(
    client: &SyncHttpClient,
    session: &mut ActiveAccountSession,
    batch: &SyncBatch,
    server_info: &ServerInfoResponse,
    client_version: &str,
) -> Result<SyncCycleOutcome, (SyncError, HashMap<String, DocumentMergeBase>)> {
    run_e2ee_sync_cycle_with_recovery_and_info(
        client,
        session,
        batch,
        server_info,
        client_version,
        None,
    )
}

/// Runs a full sync cycle, sealing outbound push requests and opening inbound pull/conflict
/// payloads in client memory when `key_ctx` is provided.
pub fn run_e2ee_sync_cycle_with_recovery_and_info(
    client: &SyncHttpClient,
    session: &mut ActiveAccountSession,
    batch: &SyncBatch,
    server_info: &ServerInfoResponse,
    client_version: &str,
    key_ctx: Option<&crate::crypto::AccountKeyContext>,
) -> Result<SyncCycleOutcome, (SyncError, HashMap<String, DocumentMergeBase>)> {
    let compat = ServerCompatibilityStatus::evaluate(server_info, client_version);
    if compat.is_blocked() {
        return Err((SyncError::IncompatibleServer(compat), HashMap::new()));
    }
    let initial_refresh = session.access_token.clone();
    let mut driver = SyncCycleDriver::new(batch);
    let mut did_pre_pull = false;

    if !batch.force_overwrite {
        let (raw_pull, _) = client
            .pull_with_refresh(session, batch.client_cursor)
            .map_err(|err| (err, HashMap::new()))?;
        let pre_pull = match key_ctx {
            Some(ctx) => crate::e2ee_sync::decrypt_pull_response(ctx, raw_pull)
                .map_err(|e| (SyncError::Crypto(e.to_string()), HashMap::new()))?,
            None => raw_pull,
        };
        driver.apply_pre_pull(pre_pull, batch);
        did_pre_pull = true;
    }

    while let Some(plain_req) = driver.next_push_request(batch) {
        driver.note_push_dispatched();
        let (wire_req, push_meta) = match key_ctx {
            Some(ctx) => {
                let (enc, meta) =
                    crate::e2ee_sync::encrypt_push_request(ctx, plain_req).map_err(|e| {
                        (
                            SyncError::Crypto(e.to_string()),
                            driver.attempted_push_bases(),
                        )
                    })?;
                (enc, Some(meta))
            }
            None => (plain_req, None),
        };
        match client.push_with_refresh(session, &wire_req) {
            Ok((raw_resp, _)) => {
                let resp = match (key_ctx, push_meta.as_ref()) {
                    (Some(ctx), Some(meta)) => crate::e2ee_sync::decrypt_push_response(
                        ctx, raw_resp, meta,
                    )
                    .map_err(|e| {
                        (
                            SyncError::Crypto(e.to_string()),
                            driver.attempted_push_bases(),
                        )
                    })?,
                    _ => raw_resp,
                };
                driver.record_push_chunk_response(resp, batch);
            }
            Err(SyncError::Server { status: 409, .. }) if driver.can_retry_http_conflict() => {
                let (raw_pull, _) = client
                    .pull_with_refresh(session, driver.pull_since_cursor())
                    .map_err(|err| (err, driver.attempted_push_bases()))?;
                let pull_resp = match key_ctx {
                    Some(ctx) => {
                        crate::e2ee_sync::decrypt_pull_response(ctx, raw_pull).map_err(|e| {
                            (
                                SyncError::Crypto(e.to_string()),
                                driver.attempted_push_bases(),
                            )
                        })?
                    }
                    None => raw_pull,
                };
                if !driver.apply_http_conflict_pull(pull_resp, batch) {
                    break;
                }
            }
            Err(err) => return Err((err, driver.attempted_push_bases())),
        }
    }

    if !did_pre_pull || driver.needs_final_pull() {
        let (raw_pull, refreshed_on_pull) = client
            .pull_with_refresh(session, driver.pull_since_cursor())
            .map_err(|err| (err, driver.attempted_push_bases()))?;
        let pull_resp = match key_ctx {
            Some(ctx) => crate::e2ee_sync::decrypt_pull_response(ctx, raw_pull).map_err(|e| {
                (
                    SyncError::Crypto(e.to_string()),
                    driver.attempted_push_bases(),
                )
            })?,
            None => raw_pull,
        };
        let token_changed = refreshed_on_pull || session.access_token != initial_refresh;
        Ok(driver.finish(pull_resp, token_changed.then(|| session.clone())))
    } else {
        let token_changed = session.access_token != initial_refresh;
        Ok(driver.finish_from_pre_pull(token_changed.then(|| session.clone())))
    }
}

/// Converts a full `since=0` pull response into a [`SyncCycleOutcome`] for live server session hydration.
#[must_use]
pub fn outcome_from_full_pull(
    pull_resp: SyncPullResponse,
    refreshed_session: Option<ActiveAccountSession>,
) -> SyncCycleOutcome {
    let downloaded_updates: Vec<RemoteNotebookUpdate> = pull_resp
        .notebooks
        .into_iter()
        .map(|record| {
            let page_hashes = record
                .document
                .as_ref()
                .map(canonical_document_page_hashes)
                .unwrap_or_default();
            RemoteNotebookUpdate {
                notebook_id: record.notebook_id,
                version: record.version,
                cursor: record.cursor,
                deleted: record.deleted,
                updated_at_ms: record.updated_at_ms,
                deleted_at_ms: record.deleted_at_ms,
                content_hash: record.content_hash,
                body_hash: record.body_hash,
                meta_hash: record.meta_hash,
                meta_updated_at_ms: record.meta_updated_at_ms,
                document: record.document,
                page_hashes,
            }
        })
        .collect();
    SyncCycleOutcome {
        new_cursor: pull_resp.server_cursor,
        refreshed_session,
        server_user: pull_resp.user,
        accepted_uploads: Vec::new(),
        accepted_page_hashes: HashMap::new(),
        accepted_page_elements: HashMap::new(),
        rebased_docs: HashMap::new(),
        rebased_ancestors: HashMap::new(),
        accepted_folders: Vec::new(),
        cleared_tombstones: Vec::new(),
        pulled_count: downloaded_updates.len(),
        downloaded_updates,
        conflict_updates: Vec::new(),
        downloaded_folders: pull_resp.folders,
        updated_prefs: pull_resp.studio_prefs,
        ack_prefs: None,
        updated_session_state: pull_resp.session_state,
        ack_session_state: None,
        pushed_count: 0,
        synced_at_ms: now_unix_ms(),
    }
}

#[derive(Default)]
struct PushAccum {
    accepted_uploads: Vec<papercraft_sync_protocol::AcceptedNotebookSync>,
    accepted_page_hashes: HashMap<String, Vec<String>>,
    accepted_page_elements: HashMap<String, Vec<PageElementFingerprints>>,
    rebased_docs: HashMap<String, Document>,
    rebased_ancestors: HashMap<String, DocumentMergeBase>,
    accepted_folders: Vec<AcceptedFolderSync>,
    cleared_tombstones: Vec<String>,
    downloaded_updates: Vec<RemoteNotebookUpdate>,
    conflict_updates: Vec<RemoteNotebookUpdate>,
    ack_prefs: Option<(u64, String)>,
    prefs_conflict: Option<RemotePrefsRecord>,
    ack_session_state: Option<(u64, String)>,
    session_state_conflict: Option<RemoteSessionStateRecord>,
    highest_cursor: u64,
    pushed_count: usize,
}

fn normalize_push_doc(doc: &mut Document, notebook_id: &str, now: i64) {
    if doc.id.is_empty() {
        doc.id = notebook_id.to_string();
    }
    if doc.created_at_ms == 0 {
        doc.created_at_ms = now;
    }
    if doc.updated_at_ms == 0 {
        doc.updated_at_ms = doc.created_at_ms.max(now);
    }
    if doc.meta_updated_at_ms == 0 {
        doc.meta_updated_at_ms = doc.updated_at_ms;
    }
    doc.sync_active_to_pages();
    doc.load_active_from_pages();
}

fn record_pre_rebase_ancestor(item: &mut WorkingPushItem) {
    if item.pre_rebase_ancestor.is_none() {
        item.pre_rebase_ancestor = Some(DocumentMergeBase {
            page_hashes: item.sent_page_hashes.clone(),
            page_elements: item.sent_page_elements.clone(),
            ..Default::default()
        });
    }
}

fn update_item_merge_base_from_server(
    item: &mut WorkingPushItem,
    server_doc: &Document,
    server_hash: &str,
) {
    item.merge_base.page_hashes = canonical_document_page_hashes(server_doc);
    item.merge_base.page_elements = compute_document_page_elements(server_doc);
    item.merge_base.pending_push_hash = Some(if server_hash.is_empty() {
        canonical_document_hash(server_doc)
    } else {
        server_hash.to_string()
    });
    item.merge_base.pending_push_page_hashes = item.merge_base.page_hashes.clone();
    item.merge_base.pending_push_page_elements = item.merge_base.page_elements.clone();
}

fn refresh_item_push_hashes(item: &mut WorkingPushItem) {
    item.doc.sync_active_to_pages();
    item.doc.load_active_from_pages();
    let hashes = canonical_document_all_hashes(&item.doc);
    item.content_hash = hashes.content_hash;
    item.sent_page_hashes = hashes.page_hashes;
    item.sent_page_elements = compute_document_page_elements(&item.doc);
}

fn build_local_notebook_change(
    notebook_id: &str,
    item: &WorkingPushItem,
    now: i64,
) -> LocalNotebookChange {
    let hashes = canonical_document_all_hashes(&item.doc);
    let content_hash = if item.content_hash.is_empty() {
        hashes.content_hash
    } else {
        item.content_hash.clone()
    };
    let updated_at_ms = item.doc.updated_at_ms.max(now);
    let meta_updated_at_ms = item.doc.meta_updated_at_ms.max(updated_at_ms);
    LocalNotebookChange {
        notebook_id: notebook_id.to_string(),
        base_version: item.base_version,
        deleted: false,
        updated_at_ms,
        deleted_at_ms: None,
        content_hash,
        body_hash: hashes.body_hash,
        meta_hash: hashes.meta_hash,
        meta_updated_at_ms,
        document: Some(item.doc.clone()),
        encrypted_blob_b64: None,
        ciphertext_sha256: None,
    }
}

fn estimate_page_json_bytes(page: &NotebookPage) -> usize {
    let mut total = 160usize;
    for stroke in &page.strokes {
        total = total.saturating_add(160usize.saturating_add(stroke.smoothed_points.len() * 48));
    }
    for text in &page.texts {
        total = total.saturating_add(160usize.saturating_add(text.text.len()));
    }
    for shape in &page.shapes {
        total = total.saturating_add(128usize.saturating_add(shape.points.len() * 24));
    }
    for img in &page.images {
        total = total.saturating_add(160usize.saturating_add((img.payload_byte_len() * 4) / 3));
    }
    total
}

fn estimate_change_bytes(change: &LocalNotebookChange) -> usize {
    let mut total = 256usize
        .saturating_add(change.notebook_id.len())
        .saturating_add(change.content_hash.len())
        .saturating_add(change.body_hash.len())
        .saturating_add(change.meta_hash.len());
    let Some(ref doc) = change.document else {
        return total.max(1);
    };
    total = total
        .saturating_add(512)
        .saturating_add(doc.title.len())
        .saturating_add(doc.folder_path.len())
        .saturating_add(doc.id.len());
    for tag in &doc.tags {
        total = total.saturating_add(tag.len().saturating_add(4));
    }
    if let Some(ref cov) = doc.custom_cover {
        total = total
            .saturating_add(64)
            .saturating_add(cov.id.len())
            .saturating_add(cov.name.len())
            .saturating_add((cov.png_bytes.len() * 4) / 3);
    }
    for pdf in &doc.pdf_documents {
        total = total
            .saturating_add(64)
            .saturating_add(pdf.name.len())
            .saturating_add((pdf.bytes.len() * 4) / 3);
    }
    for tpl in &doc.image_templates {
        total = total
            .saturating_add(64)
            .saturating_add(tpl.name.len())
            .saturating_add((tpl.png_bytes.len() * 4) / 3);
    }
    for idx in 0..doc.page_count() {
        if let Some(page_bytes) = doc.with_resolved_page(idx, estimate_page_json_bytes) {
            total = total.saturating_add(page_bytes);
        }
    }
    total.max(1)
}

fn plan_push_chunk_ranges(
    changes: &[LocalNotebookChange],
    max_count: usize,
    max_bytes: usize,
) -> Vec<Range<usize>> {
    if changes.is_empty() {
        return Vec::new();
    }
    let count_cap = max_count.max(1);
    let byte_cap = max_bytes.max(1);
    let mut ranges = Vec::new();
    let mut start = 0;

    while start < changes.len() {
        let mut end = start;
        let mut chunk_bytes = 0usize;
        while end < changes.len() && (end - start) < count_cap {
            let item_bytes = estimate_change_bytes(&changes[end]);
            if end > start && chunk_bytes.saturating_add(item_bytes) > byte_cap {
                break;
            }
            chunk_bytes = chunk_bytes.saturating_add(item_bytes);
            end += 1;
        }
        ranges.push(start..end);
        start = end;
    }

    ranges
}

fn record_prefs_and_folders(
    resp: &SyncPushResponse,
    sent_prefs: Option<&LocalPrefsPush>,
    sent_session_state: Option<&LocalSessionStatePush>,
    accum: &mut PushAccum,
) {
    if let Some(ref conflict_prefs) = resp.prefs_conflict {
        let should_take = accum
            .prefs_conflict
            .as_ref()
            .is_none_or(|cur| conflict_prefs.version >= cur.version);
        if should_take {
            accum.prefs_conflict = Some(conflict_prefs.clone());
        }
    } else if let Some(prefs) = sent_prefs {
        accum.ack_prefs = Some((resp.prefs_version, prefs.content_hash.clone()));
    }
    if let Some(ref conflict_ss) = resp.session_state_conflict {
        let should_take = accum
            .session_state_conflict
            .as_ref()
            .is_none_or(|cur| conflict_ss.version >= cur.version);
        if should_take {
            accum.session_state_conflict = Some(conflict_ss.clone());
        }
    } else if let Some(ss) = sent_session_state {
        accum.ack_session_state = Some((resp.session_state_version, ss.content_hash.clone()));
    }
    accum
        .accepted_folders
        .extend(resp.accepted_folders.iter().cloned());
}

fn handle_conflict(conflict: &ConflictNotebookSync, accum: &mut PushAccum) {
    // Queue unmerged server record into `conflict_updates` so the session engine preserves
    // both versions via a single non-cascading Conflict Copy.
    accum.cleared_tombstones.push(conflict.notebook_id.clone());
    upsert_downloaded_update(&conflict.server_record, &mut accum.conflict_updates);
}

fn merge_pulled_folders(
    pre_pull_folders: &[RemoteFolderRecord],
    final_folders: Vec<RemoteFolderRecord>,
    accepted_folders: &[AcceptedFolderSync],
) -> Vec<RemoteFolderRecord> {
    let mut by_id: HashMap<String, RemoteFolderRecord> = HashMap::new();
    for rf in pre_pull_folders.iter().cloned().chain(final_folders) {
        // Skip our own accepted writes and any older pre-push snapshot of the same folder.
        if accepted_folders
            .iter()
            .any(|af| af.folder_id == rf.folder_id && af.new_version >= rf.version)
        {
            continue;
        }
        match by_id.get(&rf.folder_id) {
            Some(existing) if existing.version > rf.version => {}
            _ => {
                by_id.insert(rf.folder_id.clone(), rf);
            }
        }
    }
    let mut out: Vec<RemoteFolderRecord> = by_id.into_values().collect();
    out.sort_by_key(|f| f.cursor);
    out
}

fn merge_pulled_records(
    records: &[RemoteNotebookRecord],
    accepted: &[papercraft_sync_protocol::AcceptedNotebookSync],
    cleared_tombstones: &[String],
    conflict_updates: &[RemoteNotebookUpdate],
    target: &mut Vec<RemoteNotebookUpdate>,
) {
    for record in records {
        let is_own_upload = !record.deleted
            && accepted.iter().any(|acc| {
                acc.notebook_id == record.notebook_id && acc.new_version >= record.version
            });
        let is_own_delete = record.deleted
            && cleared_tombstones
                .iter()
                .any(|id| id == &record.notebook_id);
        let already_in_conflicts = conflict_updates
            .iter()
            .any(|c| c.notebook_id == record.notebook_id && c.version >= record.version);
        if is_own_upload || is_own_delete || already_in_conflicts {
            continue;
        }
        upsert_downloaded_update(record, target);
    }
}

fn upsert_downloaded_update(record: &RemoteNotebookRecord, target: &mut Vec<RemoteNotebookUpdate>) {
    let page_hashes = record
        .document
        .as_ref()
        .map(canonical_document_page_hashes)
        .unwrap_or_default();
    let candidate = RemoteNotebookUpdate {
        notebook_id: record.notebook_id.clone(),
        version: record.version,
        cursor: record.cursor,
        deleted: record.deleted,
        updated_at_ms: record.updated_at_ms,
        deleted_at_ms: record.deleted_at_ms,
        content_hash: record.content_hash.clone(),
        body_hash: record.body_hash.clone(),
        meta_hash: record.meta_hash.clone(),
        meta_updated_at_ms: record.meta_updated_at_ms,
        document: record.document.clone(),
        page_hashes,
    };

    if let Some(existing) = target
        .iter_mut()
        .find(|u| u.notebook_id == candidate.notebook_id)
    {
        if candidate.version >= existing.version {
            *existing = candidate;
        }
        return;
    }
    target.push(candidate);
}

fn select_pulled_prefs(
    pulled: Option<RemotePrefsRecord>,
    conflict: Option<RemotePrefsRecord>,
    ack_prefs: Option<&(u64, String)>,
) -> Option<RemotePrefsRecord> {
    let best = match (pulled, conflict) {
        (Some(p), Some(c)) => Some(if c.version > p.version { c } else { p }),
        (Some(p), None) => Some(p),
        (None, Some(c)) => Some(c),
        (None, None) => None,
    }?;
    // Any record at or below the version this cycle just pushed is either our own echo or a
    // stale pre-push snapshot (e.g. the pre-pull taken before a prefs-only push that skipped
    // the final pull). Returning it would roll freshly pushed local prefs back and then forward
    // again on the next watch-triggered pull, causing visible UI ping-pong.
    if let Some((acked_ver, _)) = ack_prefs
        && best.version <= *acked_ver
    {
        return None;
    }
    Some(best)
}

fn select_pulled_session_state(
    pulled: Option<RemoteSessionStateRecord>,
    conflict: Option<RemoteSessionStateRecord>,
    ack_session_state: Option<&(u64, String)>,
) -> Option<RemoteSessionStateRecord> {
    let best = match (pulled, conflict) {
        (Some(p), Some(c)) => Some(if c.version > p.version { c } else { p }),
        (Some(p), None) => Some(p),
        (None, Some(c)) => Some(c),
        (None, None) => None,
    }?;
    if let Some((acked_ver, _)) = ack_session_state
        && best.version <= *acked_ver
    {
        return None;
    }
    Some(best)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use papercraft_doc::{Document, InkStroke, PenSettings, StrokeId, StrokeSample};
    use papercraft_sync_protocol::{
        AcceptedNotebookSync, canonical_document_body_hash, canonical_document_hash,
        canonical_document_meta_hash,
    };

    use crate::types::LocalNotebookSnapshot;

    fn make_stroke(id: u64, x1: f64, y1: f64, x2: f64, y2: f64) -> Arc<InkStroke> {
        let pts = vec![
            StrokeSample::from_xy_pressure(x1, y1, 0.5),
            StrokeSample::from_xy_pressure(x2, y2, 0.7),
        ];
        Arc::new(InkStroke::new(
            StrokeId(id),
            PenSettings::fountain_pen(),
            pts.clone(),
            pts,
        ))
    }

    fn remote_record_for(doc: &Document, version: u64, cursor: u64) -> RemoteNotebookRecord {
        RemoteNotebookRecord {
            notebook_id: doc.id.clone(),
            version,
            cursor,
            deleted: false,
            updated_at_ms: doc.updated_at_ms.max(1000),
            deleted_at_ms: None,
            title: doc.title.clone(),
            content_hash: canonical_document_hash(doc),
            body_hash: canonical_document_body_hash(doc),
            meta_hash: canonical_document_meta_hash(doc),
            meta_updated_at_ms: doc.meta_updated_at_ms.max(1000),
            document: Some(doc.clone()),
            encrypted_blob_b64: None,
            ciphertext_sha256: None,
        }
    }

    #[test]
    fn plan_push_chunk_ranges_respects_byte_budget_while_keeping_single_large_items() {
        let small = LocalNotebookChange {
            notebook_id: "small".to_string(),
            base_version: 0,
            deleted: false,
            updated_at_ms: 1,
            deleted_at_ms: None,
            content_hash: "h".to_string(),
            body_hash: String::new(),
            meta_hash: String::new(),
            meta_updated_at_ms: 1,
            document: Some(Document::default()),
            encrypted_blob_b64: None,
            ciphertext_sha256: None,
        };
        let single_bytes = estimate_change_bytes(&small);
        assert!(single_bytes > 50);

        let changes = vec![small.clone(), small.clone(), small];
        let ranges = plan_push_chunk_ranges(&changes, 64, single_bytes + 10);
        assert_eq!(ranges, vec![0..1, 1..2, 2..3]);

        let oversized_ranges = plan_push_chunk_ranges(&changes, 64, 1);
        assert_eq!(oversized_ranges, vec![0..1, 1..2, 2..3]);
    }

    #[test]
    fn driver_pre_pull_merges_same_page_strokes_before_push_and_skips_fast_forward() {
        let mut base = Document::new(1200, 1600);
        base.id = "nb-1".to_string();
        base.title = "Shared".to_string();
        base.load_active_from_pages();

        let merge_base = DocumentMergeBase {
            page_hashes: canonical_document_page_hashes(&base),
            page_elements: compute_document_page_elements(&base),
            ..Default::default()
        };

        let mut local = base.clone();
        let l_sid = local.alloc_stroke_id();
        local
            .strokes
            .push(make_stroke(l_sid.0, 20.0, 20.0, 50.0, 50.0));
        local.sync_active_to_pages();

        let mut remote = base.clone();
        let r_sid = remote.alloc_stroke_id();
        remote
            .strokes
            .push(make_stroke(r_sid.0, 200.0, 200.0, 260.0, 240.0));
        remote.sync_active_to_pages();

        let mut identical_local = base.clone();
        identical_local.id = "nb-ff".to_string();
        identical_local.created_at_ms = 1000;
        identical_local.updated_at_ms = 1000;
        identical_local.meta_updated_at_ms = 1000;
        let identical_remote = identical_local.clone();

        let batch = SyncBatch {
            client_cursor: 1,
            device_name: "DevA".to_string(),
            local_docs: vec![
                LocalNotebookSnapshot {
                    notebook_id: "nb-1".to_string(),
                    base_version: 1,
                    cloud_dirty: true,
                    content_hash: String::new(),
                    doc: local,
                    merge_base,
                },
                LocalNotebookSnapshot {
                    notebook_id: "nb-ff".to_string(),
                    base_version: 1,
                    cloud_dirty: true,
                    content_hash: String::new(),
                    doc: identical_local,
                    merge_base: DocumentMergeBase::default(),
                },
            ],
            tombstones: Vec::new(),
            folder_changes: Vec::new(),
            prefs_push: None,
            session_state_push: None,
            force_overwrite: false,
        };

        let mut driver = SyncCycleDriver::new(&batch);
        let pre_pull = SyncPullResponse {
            server_cursor: 3,
            user: UserProfile {
                user_id: "u1".to_string(),
                email: Some("a@b.com".to_string()),
                username: "alice".to_string(),
                display_name: "Alice".to_string(),
                created_at_ms: 1,
                must_change_password: false,
                e2ee_state: papercraft_sync_protocol::E2eeAccountState::LegacyPlaintext,
                encryption_mode: papercraft_sync_protocol::AccountEncryptionMode::Unencrypted,
            },
            notebooks: vec![
                remote_record_for(&remote, 2, 2),
                remote_record_for(&identical_remote, 2, 3),
            ],
            folders: Vec::new(),
            studio_prefs: None,
            session_state: None,
            e2ee_state: papercraft_sync_protocol::E2eeAccountState::LegacyPlaintext,
            encryption_mode: papercraft_sync_protocol::AccountEncryptionMode::Unencrypted,
            e2ee_key_bundle: None,
        };
        driver.apply_pre_pull(pre_pull, &batch);

        // `nb-ff` was fast-forwarded (no upload needed); `nb-1` was rebased onto version 2 with both strokes!
        let push_req = driver
            .next_push_request(&batch)
            .expect("should push merged nb-1");
        assert_eq!(push_req.changes.len(), 1);
        assert_eq!(push_req.changes[0].notebook_id, "nb-1");
        assert_eq!(push_req.changes[0].base_version, 2);
        let pushed_doc = push_req.changes[0].document.as_ref().unwrap();
        assert_eq!(pushed_doc.pages[0].strokes.len(), 2);

        driver.record_push_chunk_response(
            SyncPushResponse {
                server_cursor: 4,
                cursor_before_push: None,
                accepted: vec![AcceptedNotebookSync {
                    notebook_id: "nb-1".to_string(),
                    new_version: 3,
                    cursor: 4,
                    deleted: false,
                    content_hash: canonical_document_hash(pushed_doc),
                    body_hash: canonical_document_body_hash(pushed_doc),
                    meta_hash: canonical_document_meta_hash(pushed_doc),
                }],
                conflicts: Vec::new(),
                accepted_folders: Vec::new(),
                folder_conflicts: Vec::new(),
                prefs_version: 0,
                prefs_conflict: None,
                session_state_version: 0,
                session_state_conflict: None,
            },
            &batch,
        );
        assert!(driver.next_push_request(&batch).is_none());

        let outcome = driver.finish_from_pre_pull(None);
        assert!(outcome.conflict_updates.is_empty());
        assert_eq!(
            outcome.rebased_docs.get("nb-1").unwrap().pages[0]
                .strokes
                .len(),
            2
        );
        assert!(
            outcome
                .downloaded_updates
                .iter()
                .any(|u| u.notebook_id == "nb-ff" && u.version == 2)
        );
    }

    #[test]
    fn driver_retries_push_conflict_with_automatic_three_way_merge() {
        let mut base = Document::new(1200, 1600);
        base.id = "nb-race".to_string();
        base.load_active_from_pages();

        let merge_base = DocumentMergeBase {
            page_hashes: canonical_document_page_hashes(&base),
            page_elements: compute_document_page_elements(&base),
            ..Default::default()
        };

        let mut local = base.clone();
        let ls = local.alloc_stroke_id();
        local
            .strokes
            .push(make_stroke(ls.0, 10.0, 10.0, 30.0, 30.0));
        local.sync_active_to_pages();

        let mut concurrent_remote = base;
        let rs = concurrent_remote.alloc_stroke_id();
        concurrent_remote
            .strokes
            .push(make_stroke(rs.0, 400.0, 400.0, 460.0, 460.0));
        concurrent_remote.sync_active_to_pages();

        let batch = SyncBatch {
            client_cursor: 1,
            device_name: "DevA".to_string(),
            local_docs: vec![LocalNotebookSnapshot {
                notebook_id: "nb-race".to_string(),
                base_version: 1,
                cloud_dirty: true,
                content_hash: String::new(),
                doc: local,
                merge_base,
            }],
            tombstones: Vec::new(),
            folder_changes: Vec::new(),
            prefs_push: None,
            session_state_push: None,
            force_overwrite: false,
        };

        let mut driver = SyncCycleDriver::new(&batch);
        let req1 = driver.next_push_request(&batch).unwrap();
        assert_eq!(req1.changes[0].base_version, 1);

        // Simulate race: another device committed v2 right between pull and push!
        driver.record_push_chunk_response(
            SyncPushResponse {
                server_cursor: 2,
                cursor_before_push: None,
                accepted: Vec::new(),
                conflicts: vec![ConflictNotebookSync {
                    notebook_id: "nb-race".to_string(),
                    server_record: remote_record_for(&concurrent_remote, 2, 2),
                }],
                accepted_folders: Vec::new(),
                folder_conflicts: Vec::new(),
                prefs_version: 0,
                prefs_conflict: None,
                session_state_version: 0,
                session_state_conflict: None,
            },
            &batch,
        );

        // Driver automatically schedules retry round with base_version=2 and merged strokes!
        let req2 = driver
            .next_push_request(&batch)
            .expect("conflict must auto-queue retry push");
        assert_eq!(req2.changes.len(), 1);
        assert_eq!(req2.changes[0].base_version, 2);
        let merged_doc = req2.changes[0].document.as_ref().unwrap();
        assert_eq!(merged_doc.pages[0].strokes.len(), 2);

        driver.record_push_chunk_response(
            SyncPushResponse {
                server_cursor: 3,
                cursor_before_push: None,
                accepted: vec![AcceptedNotebookSync {
                    notebook_id: "nb-race".to_string(),
                    new_version: 3,
                    cursor: 3,
                    deleted: false,
                    content_hash: canonical_document_hash(merged_doc),
                    body_hash: canonical_document_body_hash(merged_doc),
                    meta_hash: canonical_document_meta_hash(merged_doc),
                }],
                conflicts: Vec::new(),
                accepted_folders: Vec::new(),
                folder_conflicts: Vec::new(),
                prefs_version: 0,
                prefs_conflict: None,
                session_state_version: 0,
                session_state_conflict: None,
            },
            &batch,
        );
        assert!(driver.next_push_request(&batch).is_none());

        let outcome = driver.finish_from_pre_pull(None);
        assert!(outcome.conflict_updates.is_empty());
        assert_eq!(outcome.accepted_uploads.len(), 1);
        assert_eq!(outcome.accepted_uploads[0].new_version, 3);
        assert_eq!(
            outcome.rebased_docs.get("nb-race").unwrap().pages[0]
                .strokes
                .len(),
            2
        );
    }

    #[test]
    fn pull_since_cursor_ignores_push_response_cursor_so_concurrent_remote_updates_are_pulled() {
        let mut doc_a = Document::new(1200, 1600);
        doc_a.id = "nb-a".to_string();
        let sa = doc_a.alloc_stroke_id();
        doc_a
            .strokes
            .push(make_stroke(sa.0, 10.0, 10.0, 40.0, 40.0));
        doc_a.sync_active_to_pages();

        let batch = SyncBatch {
            client_cursor: 5,
            device_name: "DevA".to_string(),
            local_docs: vec![LocalNotebookSnapshot {
                notebook_id: "nb-a".to_string(),
                base_version: 1,
                cloud_dirty: true,
                content_hash: String::new(),
                doc: doc_a.clone(),
                merge_base: DocumentMergeBase::default(),
            }],
            tombstones: Vec::new(),
            folder_changes: Vec::new(),
            prefs_push: None,
            session_state_push: None,
            force_overwrite: false,
        };

        let user = UserProfile {
            user_id: "u1".to_string(),
            email: Some("a@b.com".to_string()),
            username: "alice".to_string(),
            display_name: "Alice".to_string(),
            created_at_ms: 1,
            must_change_password: false,
            e2ee_state: papercraft_sync_protocol::E2eeAccountState::LegacyPlaintext,
            encryption_mode: papercraft_sync_protocol::AccountEncryptionMode::Unencrypted,
        };

        let mut driver = SyncCycleDriver::new(&batch);
        driver.apply_pre_pull(
            SyncPullResponse {
                server_cursor: 5,
                user: user.clone(),
                notebooks: Vec::new(),
                folders: Vec::new(),
                studio_prefs: None,
                session_state: None,
                e2ee_state: papercraft_sync_protocol::E2eeAccountState::LegacyPlaintext,
                encryption_mode: papercraft_sync_protocol::AccountEncryptionMode::Unencrypted,
                e2ee_key_bundle: None,
            },
            &batch,
        );
        assert_eq!(driver.pull_since_cursor(), 5);

        let push_req = driver.next_push_request(&batch).unwrap();
        let pushed_doc = push_req.changes[0].document.as_ref().unwrap();

        // Another client pushed cursor 6 before DevA's push landed at cursor 7.
        driver.record_push_chunk_response(
            SyncPushResponse {
                server_cursor: 7,
                cursor_before_push: None,
                accepted: vec![AcceptedNotebookSync {
                    notebook_id: "nb-a".to_string(),
                    new_version: 2,
                    cursor: 7,
                    deleted: false,
                    content_hash: canonical_document_hash(pushed_doc),
                    body_hash: canonical_document_body_hash(pushed_doc),
                    meta_hash: canonical_document_meta_hash(pushed_doc),
                }],
                conflicts: Vec::new(),
                accepted_folders: Vec::new(),
                folder_conflicts: Vec::new(),
                prefs_version: 0,
                prefs_conflict: None,
                session_state_version: 0,
                session_state_conflict: None,
            },
            &batch,
        );
        assert_eq!(
            driver.pull_since_cursor(),
            5,
            "push cursor must not advance pull_since_cursor past concurrent remote commits"
        );

        let mut doc_b = Document::new(1200, 1600);
        doc_b.id = "nb-b".to_string();
        let sb = doc_b.alloc_stroke_id();
        doc_b
            .strokes
            .push(make_stroke(sb.0, 80.0, 80.0, 120.0, 120.0));
        doc_b.sync_active_to_pages();

        let outcome = driver.finish(
            SyncPullResponse {
                server_cursor: 7,
                user,
                notebooks: vec![
                    remote_record_for(&doc_b, 1, 6),
                    remote_record_for(pushed_doc, 2, 7),
                ],
                folders: Vec::new(),
                studio_prefs: None,
                session_state: None,
                e2ee_state: papercraft_sync_protocol::E2eeAccountState::LegacyPlaintext,
                encryption_mode: papercraft_sync_protocol::AccountEncryptionMode::Unencrypted,
                e2ee_key_bundle: None,
            },
            None,
        );
        assert_eq!(outcome.new_cursor, 7);
        assert_eq!(outcome.downloaded_updates.len(), 1);
        assert_eq!(outcome.downloaded_updates[0].notebook_id, "nb-b");

        // `force_overwrite = true` (no pre-pull) must likewise retain `client_cursor`.
        let mut force_batch = batch;
        force_batch.force_overwrite = true;
        let mut force_driver = SyncCycleDriver::new(&force_batch);
        let force_req = force_driver.next_push_request(&force_batch).unwrap();
        let force_doc = force_req.changes[0].document.as_ref().unwrap();
        force_driver.record_push_chunk_response(
            SyncPushResponse {
                server_cursor: 8,
                cursor_before_push: None,
                accepted: vec![AcceptedNotebookSync {
                    notebook_id: "nb-a".to_string(),
                    new_version: 3,
                    cursor: 8,
                    deleted: false,
                    content_hash: canonical_document_hash(force_doc),
                    body_hash: canonical_document_body_hash(force_doc),
                    meta_hash: canonical_document_meta_hash(force_doc),
                }],
                conflicts: Vec::new(),
                accepted_folders: Vec::new(),
                folder_conflicts: Vec::new(),
                prefs_version: 0,
                prefs_conflict: None,
                session_state_version: 0,
                session_state_conflict: None,
            },
            &force_batch,
        );
        assert_eq!(force_driver.pull_since_cursor(), 5);
    }

    #[test]
    fn cursor_before_push_skips_redundant_final_pull_unless_concurrent_write_occurred() {
        let mut doc = Document::new(1200, 1600);
        doc.id = "nb-fast".to_string();
        let s = doc.alloc_stroke_id();
        doc.strokes.push(make_stroke(s.0, 10.0, 10.0, 30.0, 30.0));
        doc.sync_active_to_pages();

        let batch = SyncBatch {
            client_cursor: 5,
            device_name: "DevA".to_string(),
            local_docs: vec![LocalNotebookSnapshot {
                notebook_id: "nb-fast".to_string(),
                base_version: 1,
                cloud_dirty: true,
                content_hash: String::new(),
                doc: doc.clone(),
                merge_base: DocumentMergeBase::default(),
            }],
            tombstones: Vec::new(),
            folder_changes: Vec::new(),
            prefs_push: None,
            session_state_push: None,
            force_overwrite: false,
        };
        let user = UserProfile {
            user_id: "u1".to_string(),
            email: Some("a@b.com".to_string()),
            username: "alice".to_string(),
            display_name: "Alice".to_string(),
            created_at_ms: 1,
            must_change_password: false,
            e2ee_state: papercraft_sync_protocol::E2eeAccountState::LegacyPlaintext,
            encryption_mode: papercraft_sync_protocol::AccountEncryptionMode::Unencrypted,
        };

        // Case 1: server cursor before push matches pre-pull cursor (5) -> skip final pull!
        let mut fast_driver = SyncCycleDriver::new(&batch);
        fast_driver.apply_pre_pull(
            SyncPullResponse {
                server_cursor: 5,
                user: user.clone(),
                notebooks: Vec::new(),
                folders: Vec::new(),
                studio_prefs: None,
                session_state: None,
                e2ee_state: papercraft_sync_protocol::E2eeAccountState::LegacyPlaintext,
                encryption_mode: papercraft_sync_protocol::AccountEncryptionMode::Unencrypted,
                e2ee_key_bundle: None,
            },
            &batch,
        );
        let req = fast_driver.next_push_request(&batch).unwrap();
        let pushed = req.changes[0].document.as_ref().unwrap();
        fast_driver.note_push_dispatched();
        assert!(!fast_driver.attempted_push_bases().is_empty());
        fast_driver.record_push_chunk_response(
            SyncPushResponse {
                server_cursor: 6,
                cursor_before_push: Some(5),
                accepted: vec![AcceptedNotebookSync {
                    notebook_id: "nb-fast".to_string(),
                    new_version: 2,
                    cursor: 6,
                    deleted: false,
                    content_hash: canonical_document_hash(pushed),
                    body_hash: canonical_document_body_hash(pushed),
                    meta_hash: canonical_document_meta_hash(pushed),
                }],
                conflicts: Vec::new(),
                accepted_folders: Vec::new(),
                folder_conflicts: Vec::new(),
                prefs_version: 0,
                prefs_conflict: None,
                session_state_version: 0,
                session_state_conflict: None,
            },
            &batch,
        );
        assert!(!fast_driver.needs_final_pull());
        assert_eq!(fast_driver.pull_since_cursor(), 6);
        let outcome = fast_driver.finish_from_pre_pull(None);
        assert_eq!(outcome.new_cursor, 6);

        // Case 2: concurrent commit happened between pre-pull (5) and push (cursor_before_push = 6) -> MUST pull!
        let mut race_driver = SyncCycleDriver::new(&batch);
        race_driver.apply_pre_pull(
            SyncPullResponse {
                server_cursor: 5,
                user,
                notebooks: Vec::new(),
                folders: Vec::new(),
                studio_prefs: None,
                session_state: None,
                e2ee_state: papercraft_sync_protocol::E2eeAccountState::LegacyPlaintext,
                encryption_mode: papercraft_sync_protocol::AccountEncryptionMode::Unencrypted,
                e2ee_key_bundle: None,
            },
            &batch,
        );
        race_driver.record_push_chunk_response(
            SyncPushResponse {
                server_cursor: 7,
                cursor_before_push: Some(6),
                accepted: vec![AcceptedNotebookSync {
                    notebook_id: "nb-fast".to_string(),
                    new_version: 2,
                    cursor: 7,
                    deleted: false,
                    content_hash: canonical_document_hash(pushed),
                    body_hash: canonical_document_body_hash(pushed),
                    meta_hash: canonical_document_meta_hash(pushed),
                }],
                conflicts: Vec::new(),
                accepted_folders: Vec::new(),
                folder_conflicts: Vec::new(),
                prefs_version: 0,
                prefs_conflict: None,
                session_state_version: 0,
                session_state_conflict: None,
            },
            &batch,
        );
        assert!(race_driver.needs_final_pull());
        assert_eq!(race_driver.pull_since_cursor(), 5);
    }

    #[test]
    fn run_sync_cycle_with_recovery_and_info_blocks_before_any_pull_or_push() {
        use papercraft_sync_protocol::{LocalDiscoverySummary, PROTOCOL_VERSION};

        let client = SyncHttpClient::new();
        let mut session = ActiveAccountSession {
            server_url: "http://127.0.0.1:1".to_string(),
            user: UserProfile {
                user_id: "u-compat".to_string(),
                email: Some("compat@example.com".to_string()),
                username: "compat".to_string(),
                display_name: "Compat".to_string(),
                created_at_ms: 1,
                must_change_password: false,
                e2ee_state: papercraft_sync_protocol::E2eeAccountState::LegacyPlaintext,
                encryption_mode: papercraft_sync_protocol::AccountEncryptionMode::Unencrypted,
            },
            access_token: "acc".to_string(),
            refresh_token: "ref".to_string(),
            access_expires_at_ms: 99_999,
            refresh_expires_at_ms: 99_999,
            device_name: "TestPC".to_string(),
            last_auth_ms: 1,
            server_id: None,
        };
        let batch = SyncBatch {
            client_cursor: 0,
            device_name: "TestPC".to_string(),
            local_docs: Vec::new(),
            tombstones: Vec::new(),
            folder_changes: Vec::new(),
            prefs_push: None,
            session_state_push: None,
            force_overwrite: false,
        };

        let cases = [
            ("0.10.9", PROTOCOL_VERSION),
            ("0.12.0", PROTOCOL_VERSION + 1),
            ("0.12.0", 0),
        ];
        for (srv_ver, srv_proto) in cases {
            let info = ServerInfoResponse {
                status: "ok".to_string(),
                service: "papercraft-server".to_string(),
                version: srv_ver.to_string(),
                protocol_version: srv_proto,
                registration_open: true,
                storage_engine: "redb".to_string(),
                max_notebook_bytes: 1_048_576,
                local_discovery: LocalDiscoverySummary::default(),
                server_id: None,
            };
            let err = run_sync_cycle_with_recovery_and_info(
                &client,
                &mut session,
                &batch,
                &info,
                "0.11.1",
            )
            .expect_err("incompatible server must block before network pull/push");
            assert!(
                matches!(err.0, SyncError::IncompatibleServer(ref status) if status.is_blocked()),
                "expected IncompatibleServer error for {srv_ver}/v{srv_proto}, got {err:?}"
            );
            assert!(err.1.is_empty());
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn run_sync_cycle_fetches_health_and_blocks_incompatible_without_pull_or_push() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::sync::atomic::{AtomicUsize, Ordering};

        use papercraft_sync_protocol::{LocalDiscoverySummary, PROTOCOL_VERSION};

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let health_hits = Arc::new(AtomicUsize::new(0));
        let sync_hits = Arc::new(AtomicUsize::new(0));
        let health_hits_srv = Arc::clone(&health_hits);
        let sync_hits_srv = Arc::clone(&sync_hits);

        let server_thread = std::thread::spawn(move || {
            for idx in 0..2 {
                let (mut stream, _) = listener.accept().unwrap();
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).unwrap();
                let req = String::from_utf8_lossy(&buf[..n]);
                let first_line = req.lines().next().unwrap_or("");
                if first_line.starts_with("GET /api/v1/health ") {
                    health_hits_srv.fetch_add(1, Ordering::Relaxed);
                } else {
                    sync_hits_srv.fetch_add(1, Ordering::Relaxed);
                }
                let info = if idx == 0 {
                    ServerInfoResponse {
                        status: "ok".to_string(),
                        service: "papercraft-server".to_string(),
                        version: "0.10.5".to_string(),
                        protocol_version: PROTOCOL_VERSION,
                        registration_open: true,
                        storage_engine: "redb".to_string(),
                        max_notebook_bytes: 1_048_576,
                        local_discovery: LocalDiscoverySummary::default(),
                        server_id: None,
                    }
                } else {
                    ServerInfoResponse {
                        status: "ok".to_string(),
                        service: "papercraft-server".to_string(),
                        version: papercraft_sync_protocol::MIN_COMPATIBLE_SERVER_VERSION
                            .to_string(),
                        protocol_version: PROTOCOL_VERSION,
                        registration_open: true,
                        storage_engine: "redb".to_string(),
                        max_notebook_bytes: 1_048_576,
                        local_discovery: LocalDiscoverySummary::default(),
                        server_id: None,
                    }
                };
                let body = serde_json::to_string(&info).unwrap();
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                stream.write_all(resp.as_bytes()).unwrap();
                stream.flush().unwrap();
            }
        });

        let client = SyncHttpClient::new();
        let base_url = format!("http://{addr}");
        let mut session = ActiveAccountSession {
            server_url: base_url.clone(),
            user: UserProfile {
                user_id: "u-http".to_string(),
                email: Some("http@example.com".to_string()),
                username: "http".to_string(),
                display_name: "Http".to_string(),
                created_at_ms: 1,
                must_change_password: false,
                e2ee_state: papercraft_sync_protocol::E2eeAccountState::LegacyPlaintext,
                encryption_mode: papercraft_sync_protocol::AccountEncryptionMode::Unencrypted,
            },
            access_token: "acc".to_string(),
            refresh_token: "ref".to_string(),
            access_expires_at_ms: 99_999,
            refresh_expires_at_ms: 99_999,
            device_name: "TestPC".to_string(),
            last_auth_ms: 1,
            server_id: None,
        };
        let batch = SyncBatch {
            client_cursor: 0,
            device_name: "TestPC".to_string(),
            local_docs: Vec::new(),
            tombstones: Vec::new(),
            folder_changes: Vec::new(),
            prefs_push: None,
            session_state_push: None,
            force_overwrite: false,
        };

        let err = run_sync_cycle(&client, &mut session, &batch).unwrap_err();
        assert!(matches!(
            err,
            SyncError::IncompatibleServer(
                ServerCompatibilityStatus::ServerVersionUnsupported { .. }
            )
        ));

        let (_, warn_status) = client
            .check_server_compatibility(&base_url, "0.99.0")
            .unwrap();
        assert!(matches!(
            warn_status,
            ServerCompatibilityStatus::ServerUpdateRecommended { .. }
        ));
        assert!(!warn_status.is_blocked());

        server_thread.join().unwrap();
        assert_eq!(health_hits.load(Ordering::Relaxed), 2);
        assert_eq!(sync_hits.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn prefs_and_folder_push_fast_path_skips_stale_pre_pull_and_keeps_newer_remote_prefs() {
        use papercraft_doc::{LibraryViewMode, UserStudioConfig};
        use papercraft_sync_protocol::{LocalFolderChange, canonical_prefs_hash};

        let user = UserProfile {
            user_id: "u-prefs".to_string(),
            email: Some("prefs@example.com".to_string()),
            username: "prefs".to_string(),
            display_name: "Prefs".to_string(),
            created_at_ms: 1,
            must_change_password: false,
            e2ee_state: papercraft_sync_protocol::E2eeAccountState::LegacyPlaintext,
            encryption_mode: papercraft_sync_protocol::AccountEncryptionMode::Unencrypted,
        };

        let v5_prefs = UserStudioConfig {
            library_view_mode: LibraryViewMode::Grid,
            toolbar_auto_hide: false,
            ..Default::default()
        };
        let v5_hash = canonical_prefs_hash(&v5_prefs);

        let v6_prefs = UserStudioConfig {
            library_view_mode: LibraryViewMode::List,
            toolbar_auto_hide: true,
            ..Default::default()
        };
        let v6_hash = canonical_prefs_hash(&v6_prefs);

        let v7_prefs = UserStudioConfig {
            library_view_mode: LibraryViewMode::List,
            toolbar_auto_hide: true,
            snap_to_grid: false,
            ..Default::default()
        };
        let v7_hash = canonical_prefs_hash(&v7_prefs);

        let folder_v1 = RemoteFolderRecord {
            folder_id: "fld-1".to_string(),
            version: 1,
            cursor: 5,
            path: "Work".to_string(),
            color_hex: None,
            deleted: false,
            updated_at_ms: 1_000,
            deleted_at_ms: None,
            encrypted_payload_b64: None,
            ciphertext_sha256: None,
        };

        let batch = SyncBatch {
            client_cursor: 5,
            device_name: "DevA".to_string(),
            local_docs: Vec::new(),
            tombstones: Vec::new(),
            folder_changes: vec![LocalFolderChange {
                folder_id: "fld-1".to_string(),
                base_version: 1,
                path: "Work".to_string(),
                color_hex: Some("#2563EB".to_string()),
                deleted: false,
                updated_at_ms: 2_000,
                deleted_at_ms: None,
                encrypted_payload_b64: None,
                ciphertext_sha256: None,
            }],
            prefs_push: Some(LocalPrefsPush {
                base_version: 5,
                content_hash: v6_hash.clone(),
                prefs: Some(v6_prefs.clone()),
                encrypted_prefs_b64: None,
                ciphertext_sha256: None,
            }),
            session_state_push: None,
            force_overwrite: false,
        };

        let mut driver = SyncCycleDriver::new(&batch);
        driver.apply_pre_pull(
            SyncPullResponse {
                server_cursor: 5,
                user: user.clone(),
                notebooks: Vec::new(),
                folders: vec![folder_v1.clone()],
                studio_prefs: Some(RemotePrefsRecord {
                    version: 5,
                    updated_at_ms: 1_000,
                    content_hash: v5_hash.clone(),
                    prefs: Some(v5_prefs.clone()),
                    encrypted_prefs_b64: None,
                    ciphertext_sha256: None,
                }),
                session_state: None,
                e2ee_state: papercraft_sync_protocol::E2eeAccountState::LegacyPlaintext,
                encryption_mode: papercraft_sync_protocol::AccountEncryptionMode::Unencrypted,
                e2ee_key_bundle: None,
            },
            &batch,
        );

        let push_req = driver.next_push_request(&batch).expect("prefs+folder push");
        assert!(push_req.studio_prefs.is_some());
        driver.record_push_chunk_response(
            SyncPushResponse {
                server_cursor: 6,
                cursor_before_push: Some(5),
                accepted: Vec::new(),
                conflicts: Vec::new(),
                accepted_folders: vec![AcceptedFolderSync {
                    folder_id: "fld-1".to_string(),
                    new_version: 2,
                    cursor: 6,
                    deleted: false,
                }],
                folder_conflicts: Vec::new(),
                prefs_version: 6,
                prefs_conflict: None,
                session_state_version: 0,
                session_state_conflict: None,
            },
            &batch,
        );
        assert!(!driver.needs_final_pull());
        let outcome = driver.finish_from_pre_pull(None);
        assert_eq!(outcome.ack_prefs, Some((6, v6_hash.clone())));
        assert!(
            outcome.updated_prefs.is_none(),
            "stale pre-pull v5 prefs must never leak back after pushing v6"
        );
        assert!(
            outcome.downloaded_folders.is_empty(),
            "stale pre-pull v1 folder must be suppressed after accepting v2"
        );

        // Final pull returning exact v6 echo is suppressed, while strictly newer v7 is kept.
        let mut echo_driver = SyncCycleDriver::new(&batch);
        echo_driver.apply_pre_pull(
            SyncPullResponse {
                server_cursor: 5,
                user: user.clone(),
                notebooks: Vec::new(),
                folders: vec![folder_v1],
                studio_prefs: Some(RemotePrefsRecord {
                    version: 5,
                    updated_at_ms: 1_000,
                    content_hash: v5_hash,
                    prefs: Some(v5_prefs),
                    encrypted_prefs_b64: None,
                    ciphertext_sha256: None,
                }),
                session_state: None,
                e2ee_state: papercraft_sync_protocol::E2eeAccountState::LegacyPlaintext,
                encryption_mode: papercraft_sync_protocol::AccountEncryptionMode::Unencrypted,
                e2ee_key_bundle: None,
            },
            &batch,
        );
        echo_driver.record_push_chunk_response(
            SyncPushResponse {
                server_cursor: 6,
                cursor_before_push: Some(5),
                accepted: Vec::new(),
                conflicts: Vec::new(),
                accepted_folders: Vec::new(),
                folder_conflicts: Vec::new(),
                prefs_version: 6,
                prefs_conflict: None,
                session_state_version: 0,
                session_state_conflict: None,
            },
            &batch,
        );
        let echo_outcome = echo_driver.finish(
            SyncPullResponse {
                server_cursor: 6,
                user: user.clone(),
                notebooks: Vec::new(),
                folders: Vec::new(),
                studio_prefs: Some(RemotePrefsRecord {
                    version: 6,
                    updated_at_ms: 2_000,
                    content_hash: v6_hash.clone(),
                    prefs: Some(v6_prefs),
                    encrypted_prefs_b64: None,
                    ciphertext_sha256: None,
                }),
                session_state: None,
                e2ee_state: papercraft_sync_protocol::E2eeAccountState::LegacyPlaintext,
                encryption_mode: papercraft_sync_protocol::AccountEncryptionMode::Unencrypted,
                e2ee_key_bundle: None,
            },
            None,
        );
        assert!(echo_outcome.updated_prefs.is_none());

        let v7_record = RemotePrefsRecord {
            version: 7,
            updated_at_ms: 3_000,
            content_hash: v7_hash,
            prefs: Some(v7_prefs),
            encrypted_prefs_b64: None,
            ciphertext_sha256: None,
        };
        let picked = select_pulled_prefs(Some(v7_record.clone()), None, Some(&(6, v6_hash)));
        assert_eq!(picked, Some(v7_record));
    }

    #[test]
    fn notebook_push_requests_final_pull_when_remote_prefs_version_advanced_concurrently() {
        use papercraft_doc::UserStudioConfig;
        use papercraft_sync_protocol::canonical_prefs_hash;

        let mut doc = Document::new(1200, 1600);
        doc.id = "nb-conc-prefs".to_string();
        let s = doc.alloc_stroke_id();
        doc.strokes.push(make_stroke(s.0, 10.0, 10.0, 30.0, 30.0));
        doc.sync_active_to_pages();

        let batch = SyncBatch {
            client_cursor: 5,
            device_name: "DevA".to_string(),
            local_docs: vec![LocalNotebookSnapshot {
                notebook_id: "nb-conc-prefs".to_string(),
                base_version: 1,
                cloud_dirty: true,
                content_hash: String::new(),
                doc: doc.clone(),
                merge_base: DocumentMergeBase::default(),
            }],
            tombstones: Vec::new(),
            folder_changes: Vec::new(),
            prefs_push: None,
            session_state_push: None,
            force_overwrite: false,
        };
        let user = UserProfile {
            user_id: "u-conc".to_string(),
            email: Some("conc@example.com".to_string()),
            username: "conc".to_string(),
            display_name: "Conc".to_string(),
            created_at_ms: 1,
            must_change_password: false,
            e2ee_state: papercraft_sync_protocol::E2eeAccountState::LegacyPlaintext,
            encryption_mode: papercraft_sync_protocol::AccountEncryptionMode::Unencrypted,
        };
        let v5_prefs = UserStudioConfig::default();
        let v5_hash = canonical_prefs_hash(&v5_prefs);

        let mut driver = SyncCycleDriver::new(&batch);
        driver.apply_pre_pull(
            SyncPullResponse {
                server_cursor: 5,
                user,
                notebooks: Vec::new(),
                folders: Vec::new(),
                studio_prefs: Some(RemotePrefsRecord {
                    version: 5,
                    updated_at_ms: 1_000,
                    content_hash: v5_hash,
                    prefs: Some(v5_prefs),
                    encrypted_prefs_b64: None,
                    ciphertext_sha256: None,
                }),
                session_state: None,
                e2ee_state: papercraft_sync_protocol::E2eeAccountState::LegacyPlaintext,
                encryption_mode: papercraft_sync_protocol::AccountEncryptionMode::Unencrypted,
                e2ee_key_bundle: None,
            },
            &batch,
        );
        let req = driver.next_push_request(&batch).unwrap();
        let pushed = req.changes[0].document.as_ref().unwrap();
        driver.record_push_chunk_response(
            SyncPushResponse {
                server_cursor: 6,
                cursor_before_push: Some(5),
                accepted: vec![AcceptedNotebookSync {
                    notebook_id: "nb-conc-prefs".to_string(),
                    new_version: 2,
                    cursor: 6,
                    deleted: false,
                    content_hash: canonical_document_hash(pushed),
                    body_hash: canonical_document_body_hash(pushed),
                    meta_hash: canonical_document_meta_hash(pushed),
                }],
                conflicts: Vec::new(),
                accepted_folders: Vec::new(),
                folder_conflicts: Vec::new(),
                prefs_version: 6,
                prefs_conflict: None,
                session_state_version: 0,
                session_state_conflict: None,
            },
            &batch,
        );
        assert!(
            driver.needs_final_pull(),
            "notebook-only push observing a higher server prefs_version must run final pull"
        );
    }
}

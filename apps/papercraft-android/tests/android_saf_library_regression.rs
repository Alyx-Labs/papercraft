#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use papercraft_doc::{Document, UiTheme};
use papercraft_engine::{
    FileDiskStamp, LocalNotebookRepository, RepositoryArea, RepositoryFactory, RepositoryFileEntry,
    Session, StorageError, StorageLocation, WorkspacePackage, validate_repo_filename,
};
use papercraft_sync::DestinationConflictPolicy;
use papercraft_tablet::android_motion::{parse_saf_entries_tsv, parse_saf_stamp_tsv};

struct TempDirGuard(PathBuf);

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn temp_dir(label: &str) -> TempDirGuard {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!(
        "papercraft_android_saf_reg_{label}_{}_{nanos}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    TempDirGuard(dir)
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(1_730_000_000_000, |d| d.as_millis() as i64)
}

type SafEntryMap = HashMap<(RepositoryArea, String), (Vec<u8>, i64)>;

/// Simulated Android SAF `LocalNotebookRepository` that routes directory listings through the
/// exact Kotlin `MainActivity.safListEntries` TSV wire format -> `parse_saf_entries_tsv`, routes
/// write stamps through `parse_saf_stamp_tsv`, filters `.pcraft_saf_tmp`/`.pcraft_saf_bak`
/// artifacts, and implements `exists()` via `list_entries()` just like `AndroidSafRepository`.
#[derive(Clone)]
struct WireSimulatedAndroidSafRepo {
    location: StorageLocation,
    label: String,
    files: Arc<Mutex<SafEntryMap>>,
    pending_remote_snapshot: Arc<Mutex<Option<SafEntryMap>>>,
    refresh_calls: Arc<AtomicUsize>,
}

impl WireSimulatedAndroidSafRepo {
    fn new(uri: &str, label: &str) -> Self {
        Self {
            location: StorageLocation::CustomUri {
                uri: uri.to_string(),
                display_label: label.to_string(),
            },
            label: label.to_string(),
            files: Arc::new(Mutex::new(HashMap::new())),
            pending_remote_snapshot: Arc::new(Mutex::new(None)),
            refresh_calls: Arc::new(AtomicUsize::new(0)),
        }
    }

    fn stage_remote_updates_until_refresh(&self, remote_files: SafEntryMap) {
        *self.pending_remote_snapshot.lock().unwrap() = Some(remote_files);
    }

    fn refresh_call_count(&self) -> usize {
        self.refresh_calls.load(Ordering::SeqCst)
    }

    fn seed_raw_file(&self, area: RepositoryArea, name: &str, bytes: Vec<u8>, modified_ms: i64) {
        self.files
            .lock()
            .unwrap()
            .insert((area, name.to_string()), (bytes, modified_ms));
    }

    fn bump_root_timestamps(&self, delta_ms: i64) {
        let mut guard = self.files.lock().unwrap();
        for ((area, _), (_, modified_ms)) in guard.iter_mut() {
            if *area == RepositoryArea::Root {
                *modified_ms = modified_ms.saturating_add(delta_ms);
            }
        }
    }

    fn build_factory(&self) -> RepositoryFactory {
        let repo = self.clone();
        Arc::new(move |loc: &StorageLocation| match loc {
            StorageLocation::CustomUri { .. } => Ok(Arc::new(repo.clone())),
            other => Err(StorageError::InvalidLocation(format!(
                "unsupported test location: {other:?}"
            ))),
        })
    }

    /// Formats entries in the exact TSV wire contract emitted by `MainActivity.kt::safListEntries`:
    /// `<is_dir>\t<size>\t<lastModified>\t<cleanName>\n`.
    fn format_kotlin_saf_list_tsv(&self, area: RepositoryArea) -> String {
        let guard = self.files.lock().unwrap();
        let mut out = String::new();
        if area == RepositoryArea::Root {
            let has_trash = guard
                .keys()
                .any(|(entry_area, _)| *entry_area == RepositoryArea::Trash);
            if has_trash {
                out.push_str("1\t0\t1730000000000\ttrash\n");
            }
        }
        for ((entry_area, name), (bytes, mod_ms)) in guard.iter() {
            if *entry_area != area {
                continue;
            }
            if name.contains(".pcraft_saf_tmp") || name.contains(".pcraft_saf_bak") {
                continue;
            }
            let clean_name = name.replace(['\t', '\n', '\r'], " ");
            out.push_str(&format!("0\t{}\t{}\t{clean_name}\n", bytes.len(), mod_ms));
        }
        out
    }
}

impl LocalNotebookRepository for WireSimulatedAndroidSafRepo {
    fn location(&self) -> &StorageLocation {
        &self.location
    }

    fn display_location(&self) -> String {
        self.label.clone()
    }

    fn fs_path(&self) -> Option<&Path> {
        None
    }

    fn verify_writable(&self) -> Result<(), StorageError> {
        Ok(())
    }

    fn available_space_bytes(&self) -> Option<u64> {
        Some(1024 * 1024 * 1024)
    }

    fn refresh_before_open(&self) {
        self.refresh_calls.fetch_add(1, Ordering::SeqCst);
        if let Some(remote) = self.pending_remote_snapshot.lock().unwrap().take() {
            *self.files.lock().unwrap() = remote;
        }
    }

    fn list_entries(&self, area: RepositoryArea) -> Result<Vec<RepositoryFileEntry>, StorageError> {
        let raw_tsv = self.format_kotlin_saf_list_tsv(area);
        let parsed = parse_saf_entries_tsv(&raw_tsv);
        Ok(parsed
            .into_iter()
            .map(|e| RepositoryFileEntry {
                name: e.name,
                stamp: FileDiskStamp {
                    len: e.size,
                    modified_ms: e.modified_ms,
                },
                is_dir: e.is_dir,
                is_symlink: false,
            })
            .collect())
    }

    fn read_bytes(&self, area: RepositoryArea, name: &str) -> Result<Vec<u8>, StorageError> {
        validate_repo_filename(name)?;
        self.files
            .lock()
            .unwrap()
            .get(&(area, name.to_string()))
            .map(|(b, _)| b.clone())
            .ok_or_else(|| StorageError::NotFound(name.to_string()))
    }

    fn write_bytes_atomic(
        &self,
        area: RepositoryArea,
        name: &str,
        bytes: &[u8],
    ) -> Result<FileDiskStamp, StorageError> {
        validate_repo_filename(name)?;
        let modified_ms = now_ms();
        self.files
            .lock()
            .unwrap()
            .insert((area, name.to_string()), (bytes.to_vec(), modified_ms));
        let wire_stamp = format!("{}\t{modified_ms}", bytes.len());
        let (len, parsed_mod) = parse_saf_stamp_tsv(&wire_stamp)
            .ok_or_else(|| StorageError::Io("invalid simulated SAF write stamp".to_string()))?;
        Ok(FileDiskStamp {
            len: if len > 0 { len } else { bytes.len() as u64 },
            modified_ms: parsed_mod,
        })
    }

    fn remove_file(&self, area: RepositoryArea, name: &str) -> Result<(), StorageError> {
        validate_repo_filename(name)?;
        let _ = self.files.lock().unwrap().remove(&(area, name.to_string()));
        Ok(())
    }

    fn exists(&self, area: RepositoryArea, name: &str) -> bool {
        if validate_repo_filename(name).is_err() {
            return false;
        }
        self.list_entries(area)
            .is_ok_and(|entries| entries.iter().any(|e| !e.is_dir && e.name == name))
    }

    fn rename_file(
        &self,
        from_area: RepositoryArea,
        from_name: &str,
        to_area: RepositoryArea,
        to_name: &str,
    ) -> Result<(), StorageError> {
        validate_repo_filename(from_name)?;
        validate_repo_filename(to_name)?;
        let mut guard = self.files.lock().unwrap();
        let entry = guard
            .remove(&(from_area, from_name.to_string()))
            .ok_or_else(|| StorageError::NotFound(from_name.to_string()))?;
        guard.insert((to_area, to_name.to_string()), entry);
        Ok(())
    }
}

fn make_doc(id: &str, title: &str) -> Document {
    let mut doc = Document {
        id: id.to_string(),
        title: title.to_string(),
        ..Default::default()
    };
    doc.sync_active_to_pages();
    doc
}

fn open_saf_migrated_session(
    root: &Path,
    saf_repo: &WireSimulatedAndroidSafRepo,
    nickname: &str,
) -> Session {
    let factory = saf_repo.build_factory();
    let mut session = Session::open_desktop_library_with_adapters(
        root.to_path_buf(),
        Duration::ZERO,
        None,
        Some(factory),
    );
    session.complete_first_access_nickname(nickname).unwrap();
    let prepared = session
        .begin_storage_migration(
            saf_repo.location().clone(),
            DestinationConflictPolicy::FailIfPopulated,
        )
        .unwrap();
    let completed = prepared.execute(&mut |_| {}).unwrap();
    session.finish_storage_migration(completed);
    session
}

#[test]
fn saf_library_persists_notebooks_across_focus_rescan_return_home_and_reopen() {
    let guard = temp_dir("home_reopen");
    let root = guard.0.join("internal_root");
    let saf_repo = WireSimulatedAndroidSafRepo::new(
        "content://com.android.externalstorage.documents/tree/primary%3APaperCraft",
        "PaperCraft",
    );

    let mut session = open_saf_migrated_session(&root, &saf_repo, "AndroidPhone");
    let pkg = WorkspacePackage {
        exported_at_ms: 1_730_000_000_000,
        source_name: "Seed".to_string(),
        prefs: session.prefs.clone(),
        notebooks: vec![
            make_doc("nb-algebra", "Algebra"),
            make_doc("nb-biology", "Biology"),
        ],
        trashed_notebooks: Vec::new(),
    };
    let summary = session.import_parsed_package(pkg).unwrap();
    assert_eq!(summary.imported_notebooks, 2);

    // Simulating returning to Home + Android Activity focus regain.
    session.sync_active_notebook_slot();
    session.save_library().unwrap();
    let report = session.rescan_local_library().unwrap();
    assert_eq!(report.removed, 0);
    assert_eq!(session.notebooks.len(), 2);
    assert!(session.notebooks.iter().any(|n| n.title == "Algebra"));
    assert!(session.notebooks.iter().any(|n| n.title == "Biology"));

    // Closing and reopening the app from scratch must reload every notebook from SAF.
    session.flush_for_exit();
    drop(session);
    let reopened = Session::open_desktop_library_with_adapters(
        root,
        Duration::ZERO,
        None,
        Some(saf_repo.build_factory()),
    );
    assert_eq!(reopened.notebooks.len(), 2);
    assert!(reopened.notebooks.iter().any(|n| n.title == "Algebra"));
    assert!(reopened.notebooks.iter().any(|n| n.title == "Biology"));
}

#[test]
fn saf_library_stays_populated_after_full_backup_export_and_focus_rescan() {
    let guard = temp_dir("backup_export");
    let root = guard.0.join("internal_root");
    let saf_repo = WireSimulatedAndroidSafRepo::new(
        "content://com.android.externalstorage.documents/tree/primary%3ABackupSrc",
        "BackupSrc",
    );

    let mut session = open_saf_migrated_session(&root, &saf_repo, "AndroidTablet");
    let pkg = WorkspacePackage {
        exported_at_ms: 1_730_000_000_000,
        source_name: "Seed".to_string(),
        prefs: session.prefs.clone(),
        notebooks: vec![
            make_doc("nb-physics", "Physics"),
            make_doc("nb-chemistry", "Chemistry"),
        ],
        trashed_notebooks: Vec::new(),
    };
    session.import_parsed_package(pkg).unwrap();

    // Creating a Full Backup opens Android's SAF CreateDocument picker and triggers focus regain.
    let backup_bytes = session.export_package_bytes().unwrap();
    assert!(!backup_bytes.is_empty());

    let report = session.rescan_local_library().unwrap();
    assert_eq!(report.removed, 0);
    assert_eq!(session.notebooks.len(), 2);
    assert!(session.notebooks.iter().any(|n| n.title == "Physics"));
    assert!(session.notebooks.iter().any(|n| n.title == "Chemistry"));
}

#[test]
fn saf_full_backup_restore_keeps_notebooks_and_prefs_after_focus_rescan_and_reopen() {
    let guard = temp_dir("backup_restore");
    let root_src = guard.0.join("root_src");
    let root_dst = guard.0.join("root_dst");
    let saf_src = WireSimulatedAndroidSafRepo::new(
        "content://com.android.externalstorage.documents/tree/primary%3ASrc",
        "Src",
    );
    let saf_dst = WireSimulatedAndroidSafRepo::new(
        "content://com.android.externalstorage.documents/tree/primary%3ADst",
        "Dst",
    );

    let mut src_session = open_saf_migrated_session(&root_src, &saf_src, "SourceDevice");
    let mut custom_prefs = src_session.prefs.clone();
    custom_prefs.theme = UiTheme::Dark;
    custom_prefs.library_folders.push("Lectures".to_string());
    let seed_pkg = WorkspacePackage {
        exported_at_ms: 1_730_000_000_000,
        source_name: "SourceDevice".to_string(),
        prefs: custom_prefs,
        notebooks: vec![
            make_doc("nb-calc", "Calculus"),
            make_doc("nb-lit", "Literature"),
        ],
        trashed_notebooks: Vec::new(),
    };
    src_session.import_parsed_package(seed_pkg).unwrap();
    let backup_bytes = src_session.export_package_bytes().unwrap();

    // Restore Full Backup on a fresh SAF-backed device and immediately rescan on focus regain.
    let mut dst_session = open_saf_migrated_session(&root_dst, &saf_dst, "TargetDevice");
    let summary = dst_session.import_package_bytes(&backup_bytes).unwrap();
    assert_eq!(summary.imported_notebooks, 2);

    let report = dst_session.rescan_local_library().unwrap();
    assert_eq!(report.removed, 0);
    assert_eq!(dst_session.prefs.theme, UiTheme::Dark);
    assert!(
        dst_session
            .prefs
            .library_folders
            .iter()
            .any(|f| f == "Lectures")
    );
    assert_eq!(dst_session.notebooks.len(), 2);
    assert!(dst_session.notebooks.iter().any(|n| n.title == "Calculus"));
    assert!(
        dst_session
            .notebooks
            .iter()
            .any(|n| n.title == "Literature")
    );

    // Reopen app to confirm both UI prefs and restored notebooks survived on SAF storage.
    dst_session.flush_for_exit();
    drop(dst_session);
    let reopened = Session::open_desktop_library_with_adapters(
        root_dst,
        Duration::ZERO,
        None,
        Some(saf_dst.build_factory()),
    );
    assert_eq!(reopened.prefs.theme, UiTheme::Dark);
    assert_eq!(reopened.notebooks.len(), 2);
    assert!(reopened.notebooks.iter().any(|n| n.title == "Calculus"));
    assert!(reopened.notebooks.iter().any(|n| n.title == "Literature"));
}

#[test]
fn saf_open_single_notebook_from_backup_then_return_home_keeps_library_populated() {
    let guard = temp_dir("open_single");
    let root = guard.0.join("internal_root");
    let saf_repo = WireSimulatedAndroidSafRepo::new(
        "content://com.android.externalstorage.documents/tree/primary%3AOpenSingle",
        "OpenSingle",
    );

    // Prepare an exported single `.pcraft` notebook (e.g. from a backup folder).
    let mut exporter = Session::default();
    exporter.doc = Arc::new(make_doc("nb-external-backup", "Backup Sketchbook"));
    let single_nb_bytes = exporter.save_notebook_bytes().unwrap();

    let mut session = open_saf_migrated_session(&root, &saf_repo, "AndroidUser");
    let seed = WorkspacePackage {
        exported_at_ms: 1_730_000_000_000,
        source_name: "Seed".to_string(),
        prefs: session.prefs.clone(),
        notebooks: vec![make_doc("nb-existing", "Existing Notes")],
        trashed_notebooks: Vec::new(),
    };
    session.import_parsed_package(seed).unwrap();

    // Open individual `.pcraft` file -> immediate same-frame focus rescan -> save & return Home.
    let _ = session
        .load_notebook_bytes(&single_nb_bytes, Some("Backup Sketchbook.pcraft"), false)
        .unwrap();
    let focus_report = session.rescan_local_library().unwrap();
    assert_eq!(focus_report.removed, 0);

    session.sync_active_notebook_slot();
    session.save_library().unwrap();
    let home_report = session.rescan_local_library().unwrap();
    assert_eq!(home_report.removed, 0);

    assert_eq!(session.notebooks.len(), 2);
    assert!(
        session
            .notebooks
            .iter()
            .any(|n| n.title == "Existing Notes")
    );
    assert!(
        session
            .notebooks
            .iter()
            .any(|n| n.title == "Backup Sketchbook")
    );
}

#[test]
fn saf_inflight_autosave_and_staging_artifacts_survive_focus_rescan() {
    let guard = temp_dir("inflight_staging");
    let root = guard.0.join("internal_root");
    let saf_repo = WireSimulatedAndroidSafRepo::new(
        "content://com.android.externalstorage.documents/tree/primary%3AStaging",
        "Staging",
    );

    // Seed provider-suffixed leftover staging/backup files (as ExternalStorageProvider can leave
    // behind on interrupted atomic writes).
    saf_repo.seed_raw_file(
        RepositoryArea::Root,
        "nb_stale.pcraft.tmp.1.pcraft_saf_tmp.bin",
        b"partial-temp".to_vec(),
        1_730_000_000_000,
    );
    saf_repo.seed_raw_file(
        RepositoryArea::Root,
        "studio_prefs.json.tmp.2.pcraft_saf_tmp.json",
        b"{".to_vec(),
        1_730_000_000_000,
    );
    saf_repo.seed_raw_file(
        RepositoryArea::Root,
        "nb_old.pcraft.pcraft_saf_bak",
        b"old-bak".to_vec(),
        1_730_000_000_000,
    );

    let mut session = open_saf_migrated_session(&root, &saf_repo, "AndroidAutosave");
    let pkg = WorkspacePackage {
        exported_at_ms: 1_730_000_000_000,
        source_name: "Seed".to_string(),
        prefs: session.prefs.clone(),
        notebooks: vec![make_doc("nb-draft", "In-Flight SAF Draft")],
        trashed_notebooks: Vec::new(),
    };
    session.import_parsed_package(pkg).unwrap();

    // Mark active notebook dirty via edit and snapshot it for background autosave without
    // executing the job yet.
    Arc::make_mut(&mut session.doc).title = "In-Flight SAF Draft v2".to_string();
    session.sync_active_notebook_slot();
    session.mark_active_dirty();
    let jobs = session.take_dirty_notebook_snapshots().unwrap();
    assert_eq!(
        jobs.len(),
        1,
        "editing the active notebook must enqueue one in-flight autosave job"
    );
    let job = &jobs[0];
    assert!(session.path_io_coordinator().has_pending_write(&job.path));

    // Simulate SAF reporting a refreshed file stamp while the background write is still pending,
    // forcing `rescan_local_library` through `reconcile_rescan_notebooks`.
    saf_repo.bump_root_timestamps(5_000);
    let report_mid = session.rescan_local_library().unwrap();
    assert_eq!(report_mid.removed, 0);
    assert_eq!(report_mid.updated, 0);
    assert!(
        session
            .notebooks
            .iter()
            .any(|n| n.title == "In-Flight SAF Draft v2"),
        "in-flight autosave edits must not be overwritten or dropped by a focus rescan"
    );
    let coordinator = session.path_io_coordinator();
    assert!(job.execute(&coordinator).unwrap());
    assert!(!coordinator.has_pending_write(&job.path));

    let report_after = session.rescan_local_library().unwrap();
    assert_eq!(report_after.removed, 0);
    assert!(
        session
            .local_storage_status()
            .corrupt_notebook_files
            .is_empty(),
        "staging artifacts must never be reported as corrupt notebooks"
    );
    assert!(
        session
            .notebooks
            .iter()
            .any(|n| n.title.starts_with("In-Flight SAF Draft"))
    );
}

#[test]
fn android_saf_local_session_stays_in_private_storage_and_restores_across_restarts() {
    let temp = temp_dir("android_saf_local_session");
    let internal_root = papercraft_android::android_storage_dir(Some(&temp.0)).unwrap();
    let saf_repo = WireSimulatedAndroidSafRepo::new(
        "content://com.android.externalstorage.documents/tree/primary%3ASyncedNotes",
        "SyncedNotes",
    );

    let mut session = open_saf_migrated_session(&internal_root, &saf_repo, "AndroidTablet");
    let mut doc_a = make_doc("nb-android-a", "Anatomy");
    let _ = doc_a.add_page_with_size(None, None, None, None);
    let _ = doc_a.add_page_with_size(None, None, None, None);
    doc_a.sync_active_to_pages();
    let doc_b = make_doc("nb-android-b", "Biochemistry");
    let nb_a_id = doc_a.id.clone();
    let nb_b_id = doc_b.id.clone();

    let pkg = WorkspacePackage {
        exported_at_ms: now_ms(),
        source_name: "AndroidSeed".to_string(),
        prefs: session.prefs.clone(),
        notebooks: vec![doc_a, doc_b],
        trashed_notebooks: Vec::new(),
    };
    session.import_parsed_package(pkg).unwrap();
    session.save_library().unwrap();
    session.save_prefs().unwrap();

    // Save logical session state targeting Anatomy page 2 with custom camera.
    session
        .set_local_logical_session_state(
            papercraft_engine::LogicalSessionState::with_notebook(
                nb_a_id.clone(),
                papercraft_engine::NotebookViewPosition::new(2, Some(1.6), Some([48.0, -180.0])),
                now_ms(),
            ),
            true,
        )
        .unwrap();
    session.flush_for_exit();
    drop(session);

    // Local session file MUST live in Android app-private storage, NEVER inside the SAF tree.
    assert!(
        internal_root
            .join(papercraft_engine::LOCAL_SESSION_STATE_FILE)
            .is_file()
    );
    let saf_root_names: Vec<String> = saf_repo
        .list_entries(RepositoryArea::Root)
        .unwrap()
        .into_iter()
        .map(|e| e.name)
        .collect();
    assert!(
        !saf_root_names
            .iter()
            .any(|n| n.eq_ignore_ascii_case(papercraft_engine::LOCAL_SESSION_STATE_FILE)),
        "SAF folder must never receive local_session_state.json: {saf_root_names:?}"
    );
    // Desktop window metadata is strictly desktop-only and must never be created on Android.
    assert!(
        !internal_root
            .join(papercraft_sync::DESKTOP_WINDOW_STATE_FILE)
            .exists(),
        "Android internal storage must never create desktop_window_state.json"
    );
    assert!(
        !saf_root_names
            .iter()
            .any(|n| n.eq_ignore_ascii_case(papercraft_sync::DESKTOP_WINDOW_STATE_FILE)),
        "SAF folder must never receive desktop_window_state.json: {saf_root_names:?}"
    );

    // Simulate another device modifying sync_manifest.json inside the synced SAF folder.
    let mut foreign_manifest = papercraft_sync::load_manifest_checked_from_repo(&saf_repo);
    if let papercraft_sync::StoreLoadOutcome::Loaded(ref mut m) = foreign_manifest {
        m.active_notebook_id = nb_b_id.clone();
        papercraft_sync::save_manifest_to_repo(&saf_repo, m).unwrap();
    }

    // Reopen on Android -> restores Anatomy page 2 + zoom/pan from app-private storage.
    let reopened = Session::open_desktop_library_with_adapters(
        internal_root.clone(),
        Duration::ZERO,
        None,
        Some(saf_repo.build_factory()),
    );
    assert_eq!(reopened.doc.id, nb_a_id);
    assert_eq!(reopened.doc.active_page_index(), 2);
    assert_eq!(
        reopened.pending_startup_restore(),
        &papercraft_engine::StartupRestoreOutcome::ReopenNotebook {
            notebook_index: reopened.active_notebook,
            notebook_id: nb_a_id.clone(),
            view: papercraft_engine::NotebookViewPosition::new(2, Some(1.6), Some([48.0, -180.0])),
        }
    );
    drop(reopened);

    // Delete Anatomy externally from the SAF folder -> reopen falls back gracefully.
    let mut removed_nb_a = false;
    for entry in saf_repo.list_entries(RepositoryArea::Root).unwrap() {
        if entry.name.ends_with(".pcraft") {
            let raw = saf_repo
                .read_bytes(RepositoryArea::Root, &entry.name)
                .unwrap();
            let mut probe = Session::default();
            if probe
                .load_notebook_bytes(&raw, Some(&entry.name), true)
                .is_ok()
                && probe.doc.id == nb_a_id
            {
                saf_repo
                    .remove_file(RepositoryArea::Root, &entry.name)
                    .unwrap();
                removed_nb_a = true;
            }
        }
    }
    assert!(removed_nb_a);
    let fallback = Session::open_desktop_library_with_adapters(
        internal_root,
        Duration::ZERO,
        None,
        Some(saf_repo.build_factory()),
    );
    assert_eq!(
        fallback.pending_startup_restore(),
        &papercraft_engine::StartupRestoreOutcome::MissingNotebookFallback {
            missing_notebook_id: nb_a_id,
        }
    );
    assert!(fallback.notebooks.iter().any(|d| d.id == nb_b_id));
}

#[test]
fn saf_startup_refresh_reflects_external_desktop_updates_on_first_open() {
    use papercraft_doc::{InkStroke, PenSettings, StrokeSample};

    let guard = temp_dir("startup_refresh_first_open");
    let internal_root = guard.0.join("android_internal");
    let saf_repo = WireSimulatedAndroidSafRepo::new(
        "content://com.example.cloud.documents/tree/shared%3APaperCraft",
        "Shared Cloud Folder",
    );

    // 1. Initial Android session creates one notebook in the custom SAF folder and closes.
    let mut session = open_saf_migrated_session(&internal_root, &saf_repo, "TabletUser");
    let seed_doc = make_doc("nb-lecture-1", "Lecture Notes");
    session
        .import_parsed_package(WorkspacePackage {
            exported_at_ms: 1_730_000_000_000,
            source_name: "Seed".to_string(),
            prefs: session.prefs.clone(),
            notebooks: vec![seed_doc],
            trashed_notebooks: Vec::new(),
        })
        .unwrap();
    session.save_library().unwrap();
    session.save_prefs().unwrap();
    session.flush_for_exit();
    drop(session);

    // 2. Simulate desktop editing `Lecture Notes` (adding a stroke + updating title),
    //    creating a brand-new notebook `Lab Report`, and changing theme in `studio_prefs.json`
    //    inside a separate synced view of the folder while Android's SAF cache stays stale.
    let remote_repo = WireSimulatedAndroidSafRepo::new(
        "content://com.example.cloud.documents/tree/shared%3APaperCraft",
        "Desktop Synced View",
    );
    *remote_repo.files.lock().unwrap() = saf_repo.files.lock().unwrap().clone();
    let mut desktop_session = Session::open_library_repository(Arc::new(remote_repo.clone()));
    let nb_idx = desktop_session
        .notebooks
        .iter()
        .position(|d| d.id == "nb-lecture-1")
        .expect("seeded notebook present on desktop");
    {
        let mut updated = (*desktop_session.notebooks[nb_idx]).clone();
        updated.title = "Lecture Notes (Updated on Desktop)".to_string();
        let sid = updated.alloc_stroke_id();
        let pts = vec![
            StrokeSample::from_xy_pressure(10.0, 20.0, 0.7),
            StrokeSample::from_xy_pressure(120.0, 80.0, 0.8),
        ];
        updated.strokes.push(Arc::new(InkStroke::new(
            sid,
            PenSettings::default(),
            pts.clone(),
            pts,
        )));
        updated.updated_at_ms = now_ms().saturating_add(60_000);
        updated.sync_active_to_pages();
        desktop_session.notebooks[nb_idx] = Arc::new(updated);
        if nb_idx == desktop_session.active_notebook {
            desktop_session.doc = Arc::clone(&desktop_session.notebooks[nb_idx]);
        }
        desktop_session.mark_active_dirty();
    }
    let mut desktop_new = make_doc("nb-desktop-new", "Lab Report");
    desktop_new.updated_at_ms = now_ms().saturating_add(65_000);
    desktop_session
        .import_parsed_package(WorkspacePackage {
            exported_at_ms: 1_730_000_065_000,
            source_name: "DesktopAdd".to_string(),
            prefs: desktop_session.prefs.clone(),
            notebooks: vec![desktop_new],
            trashed_notebooks: Vec::new(),
        })
        .unwrap();
    desktop_session.prefs.theme = UiTheme::Dark;
    desktop_session.save_library().unwrap();
    desktop_session.save_prefs().unwrap();
    remote_repo.bump_root_timestamps(65_000);

    // Hold the fresh remote snapshot behind `refresh_before_open()`, leaving Android's cache stale.
    let remote_snapshot = remote_repo.files.lock().unwrap().clone();
    saf_repo.stage_remote_updates_until_refresh(remote_snapshot);
    let refreshes_before = saf_repo.refresh_call_count();

    // 3. First launch on Android must refresh the SAF provider BEFORE reading and immediately
    //    display all desktop changes without requiring a second restart.
    let first_open = Session::open_desktop_library_with_adapters(
        internal_root,
        Duration::ZERO,
        None,
        Some(saf_repo.build_factory()),
    );
    assert!(
        saf_repo.refresh_call_count() > refreshes_before,
        "Android startup must ask the SAF provider to refresh cached folder metadata before reading"
    );
    assert_eq!(first_open.prefs.theme, UiTheme::Dark);
    let loaded_nb1 = first_open
        .notebooks
        .iter()
        .find(|d| d.id == "nb-lecture-1")
        .expect("updated desktop notebook must be present on first open");
    assert_eq!(loaded_nb1.title, "Lecture Notes (Updated on Desktop)");
    assert_eq!(loaded_nb1.pages[0].strokes.len(), 1);
    assert!(
        first_open
            .notebooks
            .iter()
            .any(|d| d.id == "nb-desktop-new" && d.title == "Lab Report"),
        "newly added desktop notebook must appear on first open"
    );
}

#[test]
fn saf_async_provider_update_after_first_open_refreshes_live_without_restart() {
    let guard = temp_dir("async_provider_update");
    let internal_root = guard.0.join("android_internal");
    let saf_repo = WireSimulatedAndroidSafRepo::new(
        "content://com.example.cloud.documents/tree/shared%3APaperCraftSlow",
        "Slow Cloud Folder",
    );

    let mut session = open_saf_migrated_session(&internal_root, &saf_repo, "SlowProviderUser");
    session
        .import_parsed_package(WorkspacePackage {
            exported_at_ms: 1_730_000_000_000,
            source_name: "Seed".to_string(),
            prefs: session.prefs.clone(),
            notebooks: vec![make_doc("nb-draft-1", "Draft 1")],
            trashed_notebooks: Vec::new(),
        })
        .unwrap();
    session.save_library().unwrap();
    session.flush_for_exit();
    drop(session);

    // Simulate a provider that omits `COLUMN_LAST_MODIFIED` (`modified_ms = 0`) on initial open.
    {
        let mut guard = saf_repo.files.lock().unwrap();
        for ((area, _), (_, mod_ms)) in guard.iter_mut() {
            if *area == RepositoryArea::Root {
                *mod_ms = 0;
            }
        }
    }

    let mut first_open = Session::open_desktop_library_with_adapters(
        internal_root,
        Duration::ZERO,
        None,
        Some(saf_repo.build_factory()),
    );
    assert_eq!(first_open.doc.title, "Draft 1");

    // Provider finishes async background sync after startup (still with `modified_ms = 0`),
    // delivering desktop edits to `Draft 1` -> `Draft 2` plus a newly added notebook.
    let remote_repo = WireSimulatedAndroidSafRepo::new(
        "content://com.example.cloud.documents/tree/shared%3APaperCraftSlow",
        "Desktop Synced View",
    );
    *remote_repo.files.lock().unwrap() = saf_repo.files.lock().unwrap().clone();
    let mut desktop_session = Session::open_library_repository(Arc::new(remote_repo.clone()));
    let nb_idx = desktop_session
        .notebooks
        .iter()
        .position(|d| d.id == "nb-draft-1")
        .unwrap();
    {
        let mut updated = (*desktop_session.notebooks[nb_idx]).clone();
        updated.title = "Draft 2".to_string();
        updated.updated_at_ms = now_ms().saturating_add(10_000);
        updated.sync_active_to_pages();
        desktop_session.notebooks[nb_idx] = Arc::new(updated);
        if nb_idx == desktop_session.active_notebook {
            desktop_session.doc = Arc::clone(&desktop_session.notebooks[nb_idx]);
        }
        desktop_session.mark_active_dirty();
    }
    let mut added_doc = make_doc("nb-async-new", "Async Desktop Note");
    added_doc.updated_at_ms = now_ms().saturating_add(20_000);
    desktop_session
        .import_parsed_package(WorkspacePackage {
            exported_at_ms: 1_730_000_020_000,
            source_name: "DesktopAsyncAdd".to_string(),
            prefs: desktop_session.prefs.clone(),
            notebooks: vec![added_doc],
            trashed_notebooks: Vec::new(),
        })
        .unwrap();
    desktop_session.save_library().unwrap();

    {
        let mut fresh = remote_repo.files.lock().unwrap().clone();
        for ((area, _), (_, mod_ms)) in fresh.iter_mut() {
            if *area == RepositoryArea::Root {
                *mod_ms = 0;
            }
        }
        *saf_repo.files.lock().unwrap() = fresh;
    }

    // External storage change notification triggers live rescan without restarting the app.
    let report = first_open.rescan_local_library_external(false).unwrap();
    assert_eq!(report.updated, 1);
    assert_eq!(report.added, 1);
    assert_eq!(first_open.doc.title, "Draft 2");
    assert!(
        first_open
            .notebooks
            .iter()
            .any(|d| d.id == "nb-async-new" && d.title == "Async Desktop Note")
    );
}

//! Android `GameActivity` host library (`cdylib` + cross-platform unit-tested helpers).

#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use papercraft_tablet::Sample;
use papercraft_tablet::android_ime::AndroidTextEditEvent;
use papercraft_tablet::android_motion::{
    AndroidFileEvent, AndroidFolderEvent, AndroidInsets, AndroidPointerKind,
    AndroidStylusPointEvent, AndroidTouchClass, AndroidTouchPhase, AndroidTouchTransition,
};
use papercraft_ui_egui::stylus::{
    PenSample, PlatformStylusPointEvent, PlatformTouchClass, PlatformTouchTransition,
    PlatformTouchTransitionKind, PointerDeviceKind,
};
use papercraft_ui_egui::{
    AsyncFileEvent, FileDialogKind, PickedFolderEvent, PickedOpenFile, PlatformTextEditEvent,
    SafeAreaInsets,
};

const MAX_DIAGNOSTIC_LOG_BYTES: u64 = 256 * 1024;
static NEXT_EXPORT_STAGE_SEQ: AtomicU64 = AtomicU64::new(1);

/// Resolves the app-private local library folder under Android `internal_data_path`.
#[must_use]
pub fn android_storage_dir(internal_data_path: Option<&Path>) -> Option<PathBuf> {
    internal_data_path.map(|base| base.join("library"))
}

/// Resolves the persistent app-private staging directory for pending Android SAF exports.
#[must_use]
pub fn android_pending_export_dir(internal_data_path: &Path) -> PathBuf {
    internal_data_path.join("pending_exports")
}

/// Resolves the app-private temporary staging directory for Android SAF repository transfers.
#[must_use]
pub fn android_saf_stage_dir(internal_data_path: &Path) -> PathBuf {
    internal_data_path.join("saf_stage")
}

/// Converts a platform Android SAF folder picker event into the L6 UI [`PickedFolderEvent`].
#[must_use]
pub fn map_folder_event(ev: AndroidFolderEvent) -> PickedFolderEvent {
    match ev {
        AndroidFolderEvent::Selected {
            tree_uri,
            display_label,
        } => PickedFolderEvent::Selected(papercraft_engine::StorageLocation::CustomUri {
            uri: tree_uri,
            display_label,
        }),
        AndroidFolderEvent::Cancelled => PickedFolderEvent::Cancelled,
        AndroidFolderEvent::Error(msg) => PickedFolderEvent::Error(msg),
    }
}

/// Atomically writes `bytes` to a unique `.bin` file inside `staging_dir` so Android SAF can
/// stream exports directly from disk without allocating a JVM `ByteArray`.
pub fn stage_android_export_file(staging_dir: &Path, bytes: &[u8]) -> Result<PathBuf, String> {
    if bytes.is_empty() {
        return Err("export data is empty (0 bytes)".to_string());
    }
    fs::create_dir_all(staging_dir)
        .map_err(|err| format!("failed to prepare export staging directory: {err}"))?;
    let pid = std::process::id();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    for _ in 0..8 {
        let seq = NEXT_EXPORT_STAGE_SEQ.fetch_add(1, Ordering::Relaxed);
        let stem = format!("pending_export_{pid}_{seq}_{nanos}");
        let tmp_path = staging_dir.join(format!("{stem}.tmp"));
        let final_path = staging_dir.join(format!("{stem}.bin"));
        let mut file = match OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&tmp_path)
        {
            Ok(f) => f,
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(format!("failed to create export staging file: {err}")),
        };
        if let Err(err) = file.write_all(bytes).and_then(|()| file.sync_all()) {
            drop(file);
            let _ = fs::remove_file(&tmp_path);
            return Err(format!("failed to write export staging file: {err}"));
        }
        drop(file);
        if let Err(err) = fs::rename(&tmp_path, &final_path) {
            let _ = fs::remove_file(&tmp_path);
            return Err(format!("failed to finalize export staging file: {err}"));
        }
        let actual_len = fs::metadata(&final_path)
            .map_err(|err| {
                let _ = fs::remove_file(&final_path);
                format!("failed to verify staged export file: {err}")
            })?
            .len();
        if actual_len != bytes.len() as u64 {
            let _ = fs::remove_file(&final_path);
            return Err("staged export file size mismatch".to_string());
        }
        return Ok(final_path);
    }
    Err("could not allocate a unique export staging filename".to_string())
}

/// Returns comma-separated MIME filters accepted by Android Storage Access Framework `OpenDocument`.
#[must_use]
pub fn mime_types_for_dialog_kind(kind: FileDialogKind) -> &'static str {
    match kind {
        FileDialogKind::Pdf => "application/pdf",
        FileDialogKind::Png => "image/png",
        FileDialogKind::Svg => "image/svg+xml",
        FileDialogKind::Text => "text/plain",
        FileDialogKind::Pcraft | FileDialogKind::Package | FileDialogKind::StickerPack => {
            "application/octet-stream,*/*"
        }
    }
}

/// Returns the canonical MIME type for Android Storage Access Framework `CreateDocument`.
#[must_use]
pub fn mime_type_for_save_kind(kind: FileDialogKind) -> &'static str {
    match kind {
        FileDialogKind::Pdf => "application/pdf",
        FileDialogKind::Png => "image/png",
        FileDialogKind::Svg => "image/svg+xml",
        FileDialogKind::Text => "text/plain",
        FileDialogKind::Pcraft | FileDialogKind::Package | FileDialogKind::StickerPack => {
            "application/octet-stream"
        }
    }
}

/// Sanitizes suggested export filenames and ensures the requested extension is present.
#[must_use]
pub fn sanitize_android_filename(name: &str, ext: &str) -> String {
    let base_raw = Path::new(name)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(name)
        .trim();
    let cleaned: String = base_raw
        .chars()
        .map(|ch| {
            if ch.is_control() || matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
            {
                '_'
            } else {
                ch
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches(|c: char| c.is_whitespace() || c == '.');
    let clean_ext = ext.trim().trim_start_matches('.');
    let stem = if trimmed.is_empty() {
        "Quick_Notes"
    } else {
        trimmed
    };
    if clean_ext.is_empty()
        || stem
            .to_ascii_lowercase()
            .ends_with(&format!(".{}", clean_ext.to_ascii_lowercase()))
    {
        stem.to_string()
    } else {
        format!("{stem}.{clean_ext}")
    }
}

/// Sanitizes document titles passed to Android `PrintManager` print jobs.
#[must_use]
pub fn sanitize_android_print_job_name(title: &str) -> String {
    let mut out = String::new();
    let mut last_was_space = false;
    for ch in title.chars() {
        if out.chars().count() >= 128 {
            break;
        }
        if ch.is_control() || ch.is_whitespace() {
            if !out.is_empty() && !last_was_space {
                out.push(' ');
                last_was_space = true;
            }
        } else {
            out.push(ch);
            last_was_space = false;
        }
    }
    let trimmed = out.trim();
    if trimmed.is_empty() {
        "PaperCraft Notebook".to_string()
    } else {
        trimmed.to_string()
    }
}

/// Validates external URLs before dispatching an Android `ACTION_VIEW` browser Intent.
#[must_use]
pub fn is_safe_external_url(url: &str) -> bool {
    let trimmed = url.trim();
    !trimmed.is_empty()
        && trimmed.len() <= 2048
        && !trimmed.chars().any(|c| c.is_control() || c.is_whitespace())
        && (trimmed.starts_with("https://")
            || trimmed.starts_with("http://")
            || trimmed.starts_with("mailto:"))
}

#[must_use]
pub fn map_android_insets(insets: AndroidInsets) -> SafeAreaInsets {
    SafeAreaInsets {
        top: insets.top,
        bottom: insets.bottom,
        left: insets.left,
        right: insets.right,
        ime_bottom: insets.ime_bottom,
    }
    .sanitized()
}

/// Returns `true` when Android reports a compact smartphone width (`smallestScreenWidthDp < 600`).
#[must_use]
pub fn is_compact_phone_dp(smallest_screen_width_dp: u32) -> bool {
    papercraft_tablet::android_motion::is_compact_phone_width_dp(smallest_screen_width_dp)
}

#[must_use]
pub fn map_pointer_kind(kind: AndroidPointerKind) -> PointerDeviceKind {
    match kind {
        AndroidPointerKind::Unknown => PointerDeviceKind::Unknown,
        AndroidPointerKind::Mouse => PointerDeviceKind::Mouse,
        AndroidPointerKind::Pen => PointerDeviceKind::Pen,
        AndroidPointerKind::Touch => PointerDeviceKind::Touch,
        AndroidPointerKind::Touchpad => PointerDeviceKind::Touchpad,
        AndroidPointerKind::Trackpoint => PointerDeviceKind::Trackpoint,
    }
}

#[must_use]
pub fn map_tablet_sample(s: Sample) -> PenSample {
    PenSample {
        pressure: s.pressure,
        tilt_x: s.tilt_x,
        tilt_y: s.tilt_y,
        rotation: s.rotation,
        eraser: s.eraser,
        barrel: s.barrel,
        barrel_secondary: s.barrel_secondary,
        time_ms: s.time_ms,
    }
}

#[must_use]
pub fn map_file_event(ev: AndroidFileEvent) -> AsyncFileEvent {
    match ev {
        AndroidFileEvent::Opened { name, bytes } => {
            AsyncFileEvent::Opened(PickedOpenFile::Bytes { name, bytes })
        }
        AndroidFileEvent::OpenBatchStarted { count } => AsyncFileEvent::OpenBatchStarted { count },
        AndroidFileEvent::OpenBatchFinished => AsyncFileEvent::OpenBatchFinished,
        AndroidFileEvent::ExternalOpened { name, bytes } => {
            AsyncFileEvent::OpenedExternal(PickedOpenFile::Bytes { name, bytes })
        }
        AndroidFileEvent::Saved { message } => AsyncFileEvent::Saved { message },
        AndroidFileEvent::Cancelled => AsyncFileEvent::Cancelled,
        AndroidFileEvent::Error(err) => AsyncFileEvent::Error(err),
    }
}

#[must_use]
pub fn map_stylus_point_event(ev: AndroidStylusPointEvent) -> PlatformStylusPointEvent {
    match ev {
        AndroidStylusPointEvent::HistoricalMove {
            pointer_id,
            x_px,
            y_px,
            pressure,
        } => PlatformStylusPointEvent::HistoricalMove {
            pointer_id,
            x_px,
            y_px,
            pressure,
        },
        AndroidStylusPointEvent::MoveCommit { pointer_id } => {
            PlatformStylusPointEvent::MoveCommit { pointer_id }
        }
        AndroidStylusPointEvent::HoverMove { x_px, y_px } => {
            PlatformStylusPointEvent::HoverMove { x_px, y_px }
        }
        AndroidStylusPointEvent::HoverExit => PlatformStylusPointEvent::HoverExit,
    }
}

#[must_use]
pub fn map_touch_transition(tr: AndroidTouchTransition) -> PlatformTouchTransition {
    PlatformTouchTransition {
        pointer_id: tr.pointer_id,
        kind: match tr.phase {
            AndroidTouchPhase::Start => PlatformTouchTransitionKind::Start,
            AndroidTouchPhase::End => PlatformTouchTransitionKind::End,
            AndroidTouchPhase::Cancel => PlatformTouchTransitionKind::Cancel,
        },
        class: match tr.class {
            AndroidTouchClass::Pen => PlatformTouchClass::Pen,
            AndroidTouchClass::NonPen => PlatformTouchClass::NonPen,
            AndroidTouchClass::HoverPhantom => PlatformTouchClass::HoverPhantom,
        },
        pos_px: match (tr.x_px, tr.y_px) {
            (Some(x), Some(y)) => Some([x, y]),
            _ => None,
        },
    }
}

#[must_use]
pub fn map_text_edit_event(ev: AndroidTextEditEvent) -> PlatformTextEditEvent {
    match ev {
        AndroidTextEditEvent::InsertText(text) => PlatformTextEditEvent::InsertText(text),
        AndroidTextEditEvent::Backspace(count) => PlatformTextEditEvent::Backspace(count),
        AndroidTextEditEvent::DeleteForward(count) => PlatformTextEditEvent::DeleteForward(count),
        AndroidTextEditEvent::MoveCaret(delta) => PlatformTextEditEvent::MoveCaret(delta),
        AndroidTextEditEvent::SelectRight(count) => PlatformTextEditEvent::SelectRight(count),
        AndroidTextEditEvent::Enter => PlatformTextEditEvent::Enter,
        AndroidTextEditEvent::KeyboardDismissed => PlatformTextEditEvent::KeyboardDismissed,
    }
}

/// Appends a bounded diagnostic line inside `<storage_dir>/logs/android-diagnostics.log`.
pub fn append_diagnostic_log(storage_dir: Option<&Path>, tag: &str, detail: &str) {
    let Some(dir) = storage_dir else {
        return;
    };
    let logs_dir = dir.join("logs");
    if fs::create_dir_all(&logs_dir).is_err() {
        return;
    }
    let path = logs_dir.join("android-diagnostics.log");
    if let Ok(meta) = fs::metadata(&path)
        && meta.len() >= MAX_DIAGNOSTIC_LOG_BYTES
    {
        let _ = fs::remove_file(&path);
    }
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(file, "[{tag}] {detail}");
    }
}

#[cfg(target_os = "android")]
mod android_entry {
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    use papercraft_engine::{
        FileDiskStamp, LocalNotebookRepository, RepositoryArea, RepositoryFactory,
        RepositoryFileEntry, Session, StorageError, StorageLocation, validate_repo_filename,
    };
    use papercraft_ui_egui::stylus::ConnectedStylusInfo;
    use papercraft_ui_egui::{PaperCraftApp, PlatformHooks, PrintDestinationKind, PrintPdfPayload};
    use winit::platform::android::activity::AndroidApp;

    use super::{
        android_pending_export_dir, android_saf_stage_dir, android_storage_dir,
        append_diagnostic_log, is_compact_phone_dp, is_safe_external_url, map_android_insets,
        map_file_event, map_folder_event, map_pointer_kind, map_stylus_point_event,
        map_tablet_sample, map_text_edit_event, map_touch_transition, mime_type_for_save_kind,
        mime_types_for_dialog_kind, sanitize_android_filename, sanitize_android_print_job_name,
        stage_android_export_file,
    };

    static NEXT_SAF_STAGE_SEQ: AtomicU64 = AtomicU64::new(1);

    struct TempStageGuard(PathBuf);

    impl Drop for TempStageGuard {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.0);
        }
    }

    struct AndroidSafRepository {
        location: StorageLocation,
        tree_uri: String,
        display_label: String,
        stage_dir: PathBuf,
    }

    impl AndroidSafRepository {
        fn new(tree_uri: String, display_label: String, stage_dir: PathBuf) -> Self {
            let location = StorageLocation::CustomUri {
                uri: tree_uri.clone(),
                display_label: display_label.clone(),
            };
            Self {
                location,
                tree_uri,
                display_label,
                stage_dir,
            }
        }

        fn subdir_for(area: RepositoryArea) -> &'static str {
            match area {
                RepositoryArea::Root => "",
                RepositoryArea::Trash => "trash",
            }
        }

        fn alloc_stage_path(&self, prefix: &str) -> Result<TempStageGuard, StorageError> {
            fs::create_dir_all(&self.stage_dir).map_err(|err| {
                StorageError::Io(format!("Failed preparing SAF stage dir: {err}"))
            })?;
            let seq = NEXT_SAF_STAGE_SEQ.fetch_add(1, Ordering::Relaxed);
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos());
            Ok(TempStageGuard(self.stage_dir.join(format!(
                "{prefix}_{}_{seq}_{nanos}.tmp",
                std::process::id()
            ))))
        }
    }

    impl LocalNotebookRepository for AndroidSafRepository {
        fn location(&self) -> &StorageLocation {
            &self.location
        }

        fn display_location(&self) -> String {
            if self.display_label.trim().is_empty() {
                self.tree_uri.clone()
            } else {
                self.display_label.clone()
            }
        }

        fn fs_path(&self) -> Option<&Path> {
            None
        }

        fn verify_writable(&self) -> Result<(), StorageError> {
            papercraft_tablet::android::saf_verify_tree_access(&self.tree_uri)
                .map_err(StorageError::PermissionDenied)
        }

        fn available_space_bytes(&self) -> Option<u64> {
            papercraft_tablet::android::saf_available_bytes(&self.tree_uri)
        }

        fn refresh_before_open(&self) {
            let _ = papercraft_tablet::android::saf_refresh_tree(&self.tree_uri);
        }

        fn list_entries(
            &self,
            area: RepositoryArea,
        ) -> Result<Vec<RepositoryFileEntry>, StorageError> {
            let raw = papercraft_tablet::android::saf_list_entries(
                &self.tree_uri,
                Self::subdir_for(area),
            )
            .map_err(StorageError::Io)?;
            Ok(raw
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
            let stage = self.alloc_stage_path("saf_read")?;
            let found = papercraft_tablet::android::saf_read_file_to_stage(
                &self.tree_uri,
                Self::subdir_for(area),
                name,
                &stage.0.to_string_lossy(),
            )
            .map_err(StorageError::Io)?;
            if !found {
                return Err(StorageError::NotFound(name.to_string()));
            }
            fs::read(&stage.0).map_err(|err| StorageError::Io(err.to_string()))
        }

        fn write_bytes_atomic(
            &self,
            area: RepositoryArea,
            name: &str,
            bytes: &[u8],
        ) -> Result<FileDiskStamp, StorageError> {
            validate_repo_filename(name)?;
            let stage = self.alloc_stage_path("saf_write")?;
            fs::write(&stage.0, bytes).map_err(|err| StorageError::Io(err.to_string()))?;
            let (len, modified_ms) = papercraft_tablet::android::saf_write_staged_file_atomic(
                &self.tree_uri,
                Self::subdir_for(area),
                name,
                &stage.0.to_string_lossy(),
            )
            .map_err(StorageError::Io)?;
            Ok(FileDiskStamp {
                len: if len > 0 { len } else { bytes.len() as u64 },
                modified_ms,
            })
        }

        fn remove_file(&self, area: RepositoryArea, name: &str) -> Result<(), StorageError> {
            validate_repo_filename(name)?;
            let _ = papercraft_tablet::android::saf_delete_file(
                &self.tree_uri,
                Self::subdir_for(area),
                name,
            )
            .map_err(StorageError::Io)?;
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
            papercraft_tablet::android::saf_rename_file(
                &self.tree_uri,
                Self::subdir_for(from_area),
                from_name,
                Self::subdir_for(to_area),
                to_name,
            )
            .map_err(StorageError::Io)
        }
    }

    struct AndroidKeyStore;

    impl papercraft_sync::SecureKeyStore for AndroidKeyStore {
        fn backend_name(&self) -> &'static str {
            "Android Keystore"
        }

        fn is_persistent(&self) -> bool {
            true
        }

        fn store_dek(
            &self,
            account_key: &str,
            dek: &papercraft_sync::AccountDek,
        ) -> Result<(), papercraft_sync::KeyStoreError> {
            use base64::Engine as _;
            let b64 = base64::engine::general_purpose::STANDARD.encode(dek.as_bytes());
            papercraft_tablet::android::keystore_store_secret(account_key, &b64)
                .map_err(papercraft_sync::KeyStoreError::Io)
        }

        fn load_dek(
            &self,
            account_key: &str,
        ) -> Result<Option<papercraft_sync::AccountDek>, papercraft_sync::KeyStoreError> {
            use base64::Engine as _;
            match papercraft_tablet::android::keystore_load_secret(account_key)
                .map_err(papercraft_sync::KeyStoreError::Io)?
            {
                Some(b64) => {
                    let raw = base64::engine::general_purpose::STANDARD
                        .decode(b64.trim())
                        .map_err(|_| papercraft_sync::KeyStoreError::Corrupt)?;
                    papercraft_sync::AccountDek::from_bytes(&raw)
                        .map(Some)
                        .map_err(|_| papercraft_sync::KeyStoreError::Corrupt)
                }
                None => Ok(None),
            }
        }

        fn delete_dek(&self, account_key: &str) -> Result<(), papercraft_sync::KeyStoreError> {
            papercraft_tablet::android::keystore_delete_secret(account_key)
                .map_err(papercraft_sync::KeyStoreError::Io)
        }
    }

    fn build_android_repository_factory(stage_dir: PathBuf) -> RepositoryFactory {
        Arc::new(move |loc: &StorageLocation| match loc {
            StorageLocation::CustomUri { uri, display_label } => Ok(Arc::new(
                AndroidSafRepository::new(uri.clone(), display_label.clone(), stage_dir.clone()),
            )),
            other => Err(StorageError::InvalidLocation(format!(
                "Android SAF adapter cannot open location {other:?}"
            ))),
        })
    }

    fn install_panic_logger(storage_dir: Option<PathBuf>) {
        let prev = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let msg = info.to_string();
            eprintln!("PaperCraft panic: {msg}");
            append_diagnostic_log(storage_dir.as_deref(), "panic", &msg);
            prev(info);
        }));
    }

    fn build_platform_hooks(
        ime_app: AndroidApp,
        export_staging_dir: Option<PathBuf>,
    ) -> PlatformHooks {
        let show_ime_app = ime_app.clone();
        let hide_ime_app = ime_app;
        PlatformHooks {
            tablet_poll: Some(Box::new(|| {
                papercraft_tablet::android::drain_samples()
                    .into_iter()
                    .map(map_tablet_sample)
                    .collect()
            })),
            stylus_point_events: Some(Box::new(|| {
                papercraft_tablet::android::drain_point_events()
                    .into_iter()
                    .map(map_stylus_point_event)
                    .collect()
            })),
            pen_pointer_id: Some(Box::new(papercraft_tablet::android::pen_pointer_id)),
            pen_in_proximity: Some(Box::new(papercraft_tablet::android::pen_in_proximity)),
            pen_in_contact: Some(Box::new(papercraft_tablet::android::pen_in_contact)),
            pointer_device_kind: Some(Box::new(|| {
                map_pointer_kind(papercraft_tablet::android::pointer_device_kind())
            })),
            touch_transitions: Some(Box::new(|| {
                papercraft_tablet::android::drain_touch_transitions()
                    .into_iter()
                    .map(map_touch_transition)
                    .collect()
            })),
            pen_end: Some(Box::new(papercraft_tablet::android::pen_end)),
            barrel_down: Some(Box::new(papercraft_tablet::android::is_barrel_button_down)),
            secondary_barrel_down: Some(Box::new(
                papercraft_tablet::android::is_secondary_barrel_button_down,
            )),
            priority_button: Some(Box::new(papercraft_tablet::android::priority_button)),
            had_pen_contact_in_frame: Some(Box::new(
                papercraft_tablet::android::take_had_contact_in_frame,
            )),
            barrel_press_count: Some(Box::new(
                papercraft_tablet::android::take_barrel_press_count,
            )),
            secondary_barrel_press_count: Some(Box::new(
                papercraft_tablet::android::take_secondary_barrel_press_count,
            )),
            barrel_tap_gesture_count: Some(Box::new(
                papercraft_tablet::android::take_barrel_tap_gesture_count,
            )),
            secondary_barrel_tap_gesture_count: Some(Box::new(
                papercraft_tablet::android::take_secondary_barrel_tap_gesture_count,
            )),
            pen_devices_dirty: Some(Box::new(papercraft_tablet::android::take_pen_devices_dirty)),
            connected_pen_devices: Some(Box::new(|| {
                papercraft_tablet::android::connected_pen_devices()
                    .into_iter()
                    .map(|d| ConnectedStylusInfo {
                        name: d.name,
                        is_external: d.kind == papercraft_tablet::PenDeviceKind::External,
                    })
                    .collect()
            })),
            safe_insets: Some(Box::new(|| {
                map_android_insets(papercraft_tablet::android::safe_insets())
            })),
            poll_back_pressed: Some(Box::new(papercraft_tablet::android::take_back_pressed)),
            sync_system_back_enabled: Some(Box::new(
                papercraft_tablet::android::set_system_back_enabled,
            )),
            fallback_system_back: Some(Box::new(
                papercraft_tablet::android::perform_default_system_back,
            )),
            poll_lifecycle_flush: Some(Box::new(papercraft_tablet::android::take_lifecycle_flush)),
            notify_lifecycle_flush_complete: Some(Box::new(
                papercraft_tablet::android::mark_lifecycle_flush_complete,
            )),
            poll_text_edit_events: Some(Box::new(|| {
                papercraft_tablet::android::drain_text_edit_events()
                    .into_iter()
                    .map(map_text_edit_event)
                    .collect()
            })),
            sync_ime_session: Some(Box::new(|sess| {
                papercraft_tablet::android::sync_text_input_session(
                    &sess.text,
                    sess.selection_start_char,
                    sess.selection_end_char,
                    sess.is_password,
                    sess.is_multiline,
                );
            })),
            show_soft_keyboard: Some(Box::new(move || {
                show_ime_app.show_soft_input(false);
            })),
            hide_soft_keyboard: Some(Box::new(move || {
                hide_ime_app.hide_soft_input(false);
            })),
            prefer_touch_layout: true,
            prefer_compact_phone_layout: is_compact_phone_dp(
                papercraft_tablet::android::smallest_screen_width_dp(),
            ),
            smallest_screen_width_dp: Some(Box::new(
                papercraft_tablet::android::smallest_screen_width_dp,
            )),
            pick_open_file: Some(Box::new(|kind| {
                let mimes = mime_types_for_dialog_kind(kind);
                let exts = kind.open_extensions().join(",");
                papercraft_tablet::android::open_document_picker(mimes, &exts, false);
                None
            })),
            pick_open_files: Some(Box::new(|kind| {
                let mimes = mime_types_for_dialog_kind(kind);
                let exts = kind.open_extensions().join(",");
                papercraft_tablet::android::open_document_picker(mimes, &exts, true);
                Vec::new()
            })),
            pick_image_file: Some(Box::new(|| {
                papercraft_tablet::android::open_image_picker();
                None
            })),
            save_bytes_dialog: Some(Box::new(move |kind, default_name, bytes| {
                if bytes.is_empty() {
                    papercraft_tablet::android::report_file_error(
                        "Error: Export produced empty data (0 bytes).".to_string(),
                    );
                    return;
                }
                let mime = mime_type_for_save_kind(kind);
                let file_name = sanitize_android_filename(default_name, kind.extension());
                if let Some(ref staging_dir) = export_staging_dir {
                    match stage_android_export_file(staging_dir, &bytes) {
                        Ok(staged_path) => {
                            let path_str = staged_path.to_string_lossy();
                            papercraft_tablet::android::save_staged_document(
                                mime, &file_name, &path_str,
                            );
                        }
                        Err(err) => {
                            papercraft_tablet::android::report_file_error(format!(
                                "Error: Failed to stage export ({err})"
                            ));
                        }
                    }
                } else {
                    papercraft_tablet::android::save_document_bytes(mime, &file_name, &bytes);
                }
            })),
            poll_file_events: Some(Box::new(|| {
                papercraft_tablet::android::poll_file_events()
                    .into_iter()
                    .map(map_file_event)
                    .collect()
            })),
            clipboard_text: Some(Box::new(papercraft_tablet::android::read_clipboard_text)),
            set_clipboard_text: Some(Box::new(|text| {
                papercraft_tablet::android::write_clipboard_text(text);
            })),
            open_url: Some(Box::new(|url| {
                let trimmed = url.trim();
                if is_safe_external_url(trimmed) {
                    papercraft_tablet::android::open_external_url(trimmed);
                }
            })),
            print_destination: PrintDestinationKind::AndroidPrintService,
            print_pdf: Some(Arc::new(
                |payload: PrintPdfPayload,
                 cancel_flag: Arc<AtomicBool>,
                 pages_done: Arc<AtomicUsize>,
                 repaint: Arc<dyn Fn() + Send + Sync>| {
                    if cancel_flag.load(Ordering::Relaxed) {
                        return Err("Print cancelled.".to_string());
                    }
                    let job_name = sanitize_android_print_job_name(&payload.job_title);
                    let page_count = payload.page_count.max(1);
                    papercraft_tablet::android::print_pdf_bytes(
                        &job_name,
                        &payload.pdf_bytes,
                        page_count.min(u32::MAX as usize) as u32,
                        payload.default_landscape,
                    )?;
                    pages_done.store(page_count, Ordering::Relaxed);
                    repaint();
                    let noun = if page_count == 1 { "page" } else { "pages" };
                    Ok(format!(
                        "Opened Android Print Service for {page_count} {noun}."
                    ))
                },
            )),
            enable_auto_update_check: false,
            is_fullscreen: Some(Box::new(papercraft_tablet::android::is_fullscreen)),
            set_fullscreen: Some(Box::new(papercraft_tablet::android::set_fullscreen)),
            pick_folder: Some(Box::new(|_| {
                papercraft_tablet::android::open_folder_picker();
                None
            })),
            poll_folder_events: Some(Box::new(|| {
                papercraft_tablet::android::poll_folder_events()
                    .into_iter()
                    .map(map_folder_event)
                    .collect()
            })),
            poll_external_storage_changed: Some(Box::new(
                papercraft_tablet::android::take_external_storage_changed,
            )),
            storage_folder_picker_supported: true,
            ..PlatformHooks::default()
        }
    }

    /// Native entrypoint invoked by Android `GameActivity` (`android-activity`).
    // SAFETY: `android-activity`'s GameActivity loader resolves the `android_main(AndroidApp)` symbol by name.
    #[allow(unsafe_code)]
    #[unsafe(no_mangle)]
    pub fn android_main(app: AndroidApp) {
        let internal_data_path = app.internal_data_path();
        let storage_dir = android_storage_dir(internal_data_path.as_deref());
        let export_staging_dir = internal_data_path
            .as_deref()
            .map(android_pending_export_dir);
        install_panic_logger(storage_dir.clone());

        if let Err(err) =
            papercraft_tablet::android::init_bridge(app.vm_as_ptr(), app.activity_as_ptr())
        {
            append_diagnostic_log(storage_dir.as_deref(), "jni_init", &err);
        }

        let saf_stage_dir = internal_data_path
            .as_deref()
            .map(android_saf_stage_dir)
            .unwrap_or_else(std::env::temp_dir);
        let repo_factory = build_android_repository_factory(saf_stage_dir);
        let mut session = match storage_dir.clone() {
            Some(dir) => Session::open_desktop_library_with_adapters(
                dir,
                Duration::ZERO,
                None,
                Some(repo_factory),
            ),
            None => Session::default(),
        };
        session.configure_key_store(std::sync::Arc::new(AndroidKeyStore));
        let _ = session.try_auto_unlock_active_cloud_account();
        let hooks = build_platform_hooks(app.clone(), export_staging_dir);
        let mut native_options = eframe::NativeOptions {
            android_app: Some(app),
            ..Default::default()
        };
        if let eframe::egui_wgpu::WgpuSetup::CreateNew(ref mut create_new) =
            native_options.wgpu_options.wgpu_setup
        {
            create_new.device_descriptor =
                std::sync::Arc::new(papercraft_ui_egui::compatible_wgpu_device_descriptor);
        }
        let result = eframe::run_native(
            "PaperCraft",
            native_options,
            Box::new(|cc| {
                let repaint_ctx = cc.egui_ctx.clone();
                papercraft_tablet::android::set_repaint_waker(Box::new(move || {
                    repaint_ctx.request_repaint();
                }));
                let mut ui_app = PaperCraftApp::new(session, hooks);
                ui_app.init_wgpu(cc.wgpu_render_state.as_ref());
                Ok(Box::new(ui_app))
            }),
        );
        if let Err(err) = result {
            append_diagnostic_log(storage_dir.as_deref(), "eframe_error", &err.to_string());
        }
    }
}

#[cfg(target_os = "android")]
pub use android_entry::android_main;

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn android_storage_dir_and_filename_helpers_behave_safely() {
        assert_eq!(android_storage_dir(None), None);
        assert_eq!(
            android_storage_dir(Some(Path::new("/data/user/0/ink.papercraft.app/files"))),
            Some(PathBuf::from(
                "/data/user/0/ink.papercraft.app/files/library"
            ))
        );

        assert_eq!(
            sanitize_android_filename("exports/Bio Notes: 1?.pdf", "pdf"),
            "Bio Notes_ 1_.pdf"
        );
        assert_eq!(
            sanitize_android_filename("../Lecture", "pcraftpkg"),
            "Lecture.pcraftpkg"
        );
        assert_eq!(sanitize_android_filename("   ", "png"), "Quick_Notes.png");
        assert_eq!(
            sanitize_android_print_job_name("  \n\tBio\x07 Notes  "),
            "Bio Notes"
        );
        assert_eq!(
            sanitize_android_print_job_name("   \t\n "),
            "PaperCraft Notebook"
        );
        assert_eq!(
            sanitize_android_print_job_name(&"x".repeat(200))
                .chars()
                .count(),
            128
        );
    }

    #[test]
    fn mime_insets_and_url_validation_work_across_targets() {
        assert_eq!(
            mime_types_for_dialog_kind(FileDialogKind::Pdf),
            "application/pdf"
        );
        assert_eq!(
            mime_type_for_save_kind(FileDialogKind::Svg),
            "image/svg+xml"
        );

        assert!(is_safe_external_url("https://papercraft.ink/docs"));
        assert!(is_safe_external_url("mailto:contact@papercraft.ink"));
        assert!(!is_safe_external_url("javascript:alert(1)"));
        assert!(!is_safe_external_url("file:///etc/passwd"));
        assert!(!is_safe_external_url("https://example.com/a\nb"));

        let mapped = map_android_insets(AndroidInsets {
            top: 28.0,
            bottom: f32::NAN,
            left: -4.0,
            right: 16.0,
            ime_bottom: 300.0,
        });
        assert_eq!(mapped.top, 28.0);
        assert_eq!(mapped.left, 0.0);
        assert_eq!(mapped.right, 16.0);
        assert_eq!(mapped.ime_bottom, 300.0);
        assert_eq!(mapped.bottom, 300.0);
    }

    #[test]
    fn sample_pointer_and_file_event_conversions_preserve_fields() {
        let sample = map_tablet_sample(Sample {
            pressure: 0.72,
            tilt_x: 15.0,
            tilt_y: -12.0,
            rotation: 45.0,
            eraser: true,
            barrel: true,
            barrel_secondary: false,
            time_ms: Some(987.0),
            ..Default::default()
        });
        assert_eq!(sample.pressure, 0.72);
        assert!(sample.eraser && sample.barrel);

        assert_eq!(
            map_pointer_kind(AndroidPointerKind::Pen),
            PointerDeviceKind::Pen
        );
        assert_eq!(
            map_pointer_kind(AndroidPointerKind::Touch),
            PointerDeviceKind::Touch
        );

        let ev = map_file_event(AndroidFileEvent::Opened {
            name: "notes.pdf".into(),
            bytes: vec![1, 2, 3],
        });
        assert!(matches!(
            ev,
            AsyncFileEvent::Opened(PickedOpenFile::Bytes { ref name, ref bytes })
                if name == "notes.pdf" && bytes == &[1, 2, 3]
        ));

        assert!(matches!(
            map_file_event(AndroidFileEvent::OpenBatchStarted { count: 4 }),
            AsyncFileEvent::OpenBatchStarted { count: 4 }
        ));
        assert!(matches!(
            map_file_event(AndroidFileEvent::OpenBatchFinished),
            AsyncFileEvent::OpenBatchFinished
        ));

        let ext_ev = map_file_event(AndroidFileEvent::ExternalOpened {
            name: "PaperCraft_Complete_Package.pcraftpkg".into(),
            bytes: b"PCPK".to_vec(),
        });
        assert!(matches!(
            ext_ev,
            AsyncFileEvent::OpenedExternal(PickedOpenFile::Bytes { ref name, ref bytes })
                if name == "PaperCraft_Complete_Package.pcraftpkg" && bytes == b"PCPK"
        ));

        assert_eq!(
            map_stylus_point_event(AndroidStylusPointEvent::HistoricalMove {
                pointer_id: 9,
                x_px: 123.5,
                y_px: 456.25,
                pressure: 0.75,
            }),
            PlatformStylusPointEvent::HistoricalMove {
                pointer_id: 9,
                x_px: 123.5,
                y_px: 456.25,
                pressure: 0.75,
            }
        );
        assert_eq!(
            map_stylus_point_event(AndroidStylusPointEvent::HoverExit),
            PlatformStylusPointEvent::HoverExit
        );
    }

    #[test]
    fn text_edit_event_conversion_preserves_every_variant() {
        assert_eq!(
            map_text_edit_event(AndroidTextEditEvent::InsertText("Karol".into())),
            PlatformTextEditEvent::InsertText("Karol".into())
        );
        assert_eq!(
            map_text_edit_event(AndroidTextEditEvent::Backspace(2)),
            PlatformTextEditEvent::Backspace(2)
        );
        assert_eq!(
            map_text_edit_event(AndroidTextEditEvent::DeleteForward(3)),
            PlatformTextEditEvent::DeleteForward(3)
        );
        assert_eq!(
            map_text_edit_event(AndroidTextEditEvent::MoveCaret(-4)),
            PlatformTextEditEvent::MoveCaret(-4)
        );
        assert_eq!(
            map_text_edit_event(AndroidTextEditEvent::SelectRight(5)),
            PlatformTextEditEvent::SelectRight(5)
        );
        assert_eq!(
            map_text_edit_event(AndroidTextEditEvent::Enter),
            PlatformTextEditEvent::Enter
        );
        assert_eq!(
            map_text_edit_event(AndroidTextEditEvent::KeyboardDismissed),
            PlatformTextEditEvent::KeyboardDismissed
        );
    }

    #[test]
    fn compact_phone_detection_distinguishes_phones_and_tablets() {
        assert!(!is_compact_phone_dp(0));
        assert!(is_compact_phone_dp(360));
        assert!(is_compact_phone_dp(390));
        assert!(is_compact_phone_dp(412));
        assert!(is_compact_phone_dp(599));
        assert!(!is_compact_phone_dp(600));
        assert!(!is_compact_phone_dp(768));
        assert!(!is_compact_phone_dp(1200));
    }

    #[test]
    fn touch_transition_conversion_preserves_every_class_and_phase() {
        assert_eq!(
            map_touch_transition(AndroidTouchTransition {
                pointer_id: 7,
                phase: AndroidTouchPhase::Start,
                class: AndroidTouchClass::Pen,
                x_px: Some(120.5),
                y_px: Some(240.25),
            }),
            PlatformTouchTransition {
                pointer_id: 7,
                kind: PlatformTouchTransitionKind::Start,
                class: PlatformTouchClass::Pen,
                pos_px: Some([120.5, 240.25]),
            }
        );
        assert_eq!(
            map_touch_transition(AndroidTouchTransition {
                pointer_id: 8,
                phase: AndroidTouchPhase::End,
                class: AndroidTouchClass::NonPen,
                x_px: None,
                y_px: Some(10.0),
            }),
            PlatformTouchTransition {
                pointer_id: 8,
                kind: PlatformTouchTransitionKind::End,
                class: PlatformTouchClass::NonPen,
                pos_px: None,
            }
        );
        assert_eq!(
            map_touch_transition(AndroidTouchTransition {
                pointer_id: 9,
                phase: AndroidTouchPhase::Cancel,
                class: AndroidTouchClass::HoverPhantom,
                x_px: Some(50.0),
                y_px: Some(60.0),
            }),
            PlatformTouchTransition {
                pointer_id: 9,
                kind: PlatformTouchTransitionKind::Cancel,
                class: PlatformTouchClass::HoverPhantom,
                pos_px: Some([50.0, 60.0]),
            }
        );
    }

    fn jni_type_to_proguard(desc: &str) -> Result<Vec<String>, String> {
        let mut out = Vec::new();
        let bytes = desc.as_bytes();
        let mut idx = 0usize;
        while idx < bytes.len() {
            let mut array_dims = 0usize;
            while idx < bytes.len() && bytes[idx] == b'[' {
                array_dims += 1;
                idx += 1;
            }
            let base = match bytes.get(idx).copied() {
                Some(b'Z') => {
                    idx += 1;
                    "boolean".to_string()
                }
                Some(b'B') => {
                    idx += 1;
                    "byte".to_string()
                }
                Some(b'I') => {
                    idx += 1;
                    "int".to_string()
                }
                Some(b'J') => {
                    idx += 1;
                    "long".to_string()
                }
                Some(b'F') => {
                    idx += 1;
                    "float".to_string()
                }
                Some(b'D') => {
                    idx += 1;
                    "double".to_string()
                }
                Some(b'V') => {
                    idx += 1;
                    "void".to_string()
                }
                Some(b'L') => {
                    idx += 1;
                    let start = idx;
                    while idx < bytes.len() && bytes[idx] != b';' {
                        idx += 1;
                    }
                    let cls = desc[start..idx].replace('/', ".");
                    if idx < bytes.len() {
                        idx += 1;
                    }
                    cls
                }
                other => {
                    return Err(format!(
                        "unexpected JNI descriptor byte: {other:?} in {desc}"
                    ));
                }
            };
            let suffix = "[]".repeat(array_dims);
            out.push(format!("{base}{suffix}"));
        }
        Ok(out)
    }

    fn extract_macro_string_arg(haystack: &str, macro_open: &str) -> Option<String> {
        let start = haystack.find(macro_open)? + macro_open.len();
        let rest = haystack[start..].trim_start();
        let rest = rest.strip_prefix('"')?;
        let end = rest.find('"')?;
        Some(rest[..end].to_string())
    }

    #[test]
    fn proguard_keeps_every_main_activity_jni_method_called_from_rust() {
        let proguard = include_str!("../android/app/proguard-rules.pro");
        let rust_jni = include_str!("../../../crates/tablet/src/android.rs");

        let mut checked = 0usize;
        for chunk in rust_jni.split("env.call_method(").skip(1) {
            let call_block = chunk.split(")?;").next().unwrap_or(chunk);
            let name = extract_macro_string_arg(call_block, "jni_str!(").expect("jni method name");
            let sig = extract_macro_string_arg(call_block, "jni_sig!(").expect("jni method sig");
            let (params_raw, ret_raw) = sig
                .strip_prefix('(')
                .and_then(|s| s.split_once(')'))
                .expect("valid JNI signature");
            let params = jni_type_to_proguard(params_raw)
                .expect("valid param descriptor")
                .join(", ");
            let ret = jni_type_to_proguard(ret_raw)
                .expect("valid return descriptor")
                .join("");
            let expected_rule = format!("public {ret} {name}({params});");
            assert!(
                proguard.lines().any(|line| line.trim() == expected_rule),
                "missing ProGuard keep rule in proguard-rules.pro: `{expected_rule}`"
            );
            checked += 1;
        }
        assert!(
            checked >= 10,
            "expected at least 10 JNI calls checked, found {checked}"
        );
    }

    struct TempDirGuard(PathBuf);

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn stage_android_export_file_writes_atomically_and_rejects_empty() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = TempDirGuard(std::env::temp_dir().join(format!(
            "papercraft_android_stage_export_{}_{}",
            std::process::id(),
            nanos
        )));
        let staging_dir = android_pending_export_dir(&dir.0);

        let err = stage_android_export_file(&staging_dir, b"").unwrap_err();
        assert!(err.contains("empty"), "{err}");
        assert!(!staging_dir.exists());

        let payload = b"PCPK\x01\x00\x00\x00backup-data";
        let staged = stage_android_export_file(&staging_dir, payload).unwrap();
        assert_eq!(staged.extension().and_then(|e| e.to_str()), Some("bin"));
        assert_eq!(fs::read(&staged).unwrap(), payload);

        let entries: Vec<String> = fs::read_dir(&staging_dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(entries.len(), 1);
        assert!(entries[0].ends_with(".bin"), "{entries:?}");
    }

    #[test]
    fn main_activity_kotlin_matches_rust_jni_contract_and_uses_safe_saf_write() {
        let kotlin =
            include_str!("../android/app/src/main/java/ink/papercraft/app/MainActivity.kt");
        let rust_jni = include_str!("../../../crates/tablet/src/android.rs");

        for chunk in rust_jni.split("env.call_method(").skip(1) {
            let call_block = chunk.split(")?;").next().unwrap_or(chunk);
            let name = extract_macro_string_arg(call_block, "jni_str!(").expect("jni method name");
            let needle = format!("fun {name}(");
            assert!(
                kotlin.contains(&needle),
                "missing Kotlin method `{needle}` for Rust JNI call"
            );
        }

        let mut externals = 0usize;
        for line in kotlin.lines() {
            let trimmed = line.trim();
            if let Some(rest) = trimmed.strip_prefix("private external fun ") {
                let name = rest.split('(').next().expect("external fun name").trim();
                let needle = format!("jni_str!(\"{name}\")");
                assert!(
                    rust_jni.contains(&needle),
                    "missing Rust NativeMethod registration for Kotlin `{name}`"
                );
                externals += 1;
            }
        }
        assert!(
            externals >= 10,
            "expected >= 10 external funs, got {externals}"
        );
        assert!(kotlin.contains("CreateDocumentWithMimeContract"));
        assert!(!kotlin.contains("CreateDocument(\"*/*\")"));
        assert!(kotlin.contains("\"wt\""));
        assert!(kotlin.contains("OpenDocumentTree"));
        assert!(kotlin.contains("SAF_BACKUP_SUFFIX"));
    }

    #[test]
    fn folder_event_mapping_and_saf_stage_dir_work() {
        assert_eq!(
            android_saf_stage_dir(Path::new("/data/user/0/ink.papercraft.app/files")),
            PathBuf::from("/data/user/0/ink.papercraft.app/files/saf_stage")
        );
        assert_eq!(
            map_folder_event(AndroidFolderEvent::Selected {
                tree_uri: "content://com.android.externalstorage.documents/tree/primary%3ANotes"
                    .to_string(),
                display_label: "Notes".to_string(),
            }),
            PickedFolderEvent::Selected(papercraft_engine::StorageLocation::CustomUri {
                uri: "content://com.android.externalstorage.documents/tree/primary%3ANotes"
                    .to_string(),
                display_label: "Notes".to_string(),
            })
        );
        assert_eq!(
            map_folder_event(AndroidFolderEvent::Cancelled),
            PickedFolderEvent::Cancelled
        );
        assert_eq!(
            map_folder_event(AndroidFolderEvent::Error("denied".to_string())),
            PickedFolderEvent::Error("denied".to_string())
        );
    }

    #[test]
    fn main_activity_saf_list_entries_matches_rust_tsv_column_order() {
        let kotlin =
            include_str!("../android/app/src/main/java/ink/papercraft/app/MainActivity.kt");
        let fn_start = kotlin
            .find("fun safListEntries(")
            .expect("MainActivity.kt must define safListEntries");
        let fn_body = &kotlin[fn_start..];
        let fn_end = fn_body
            .find("fun safReadFileToStage(")
            .expect("safReadFileToStage follows safListEntries");
        let list_fn = &fn_body[..fn_end];

        let pos_is_dir = list_fn
            .find("append(if (child.isDir) '1' else '0')")
            .expect("safListEntries must append isDir flag");
        let pos_size = list_fn
            .find("append(child.size)")
            .expect("safListEntries must append child.size");
        let pos_mod = list_fn
            .find("append(child.lastModified)")
            .expect("safListEntries must append child.lastModified");
        let pos_name = list_fn
            .find("append(cleanName)")
            .expect("safListEntries must append cleanName");
        assert!(
            pos_is_dir < pos_size && pos_size < pos_mod && pos_mod < pos_name,
            "safListEntries must emit `<is_dir>\\t<size>\\t<modified_ms>\\t<name>` to match parse_saf_entries_tsv"
        );
        assert!(
            !list_fn.contains("append('0')"),
            "safListEntries must not emit the legacy 5th column that misaligned parse_saf_entries_tsv"
        );
        assert!(
            list_fn.contains("child.name.contains(SAF_TEMP_SUFFIX)")
                && list_fn.contains("child.name.contains(SAF_BACKUP_SUFFIX)"),
            "safListEntries must skip provider-suffixed SAF staging/backup artifacts via contains()"
        );
        assert!(
            kotlin.contains("private val safTreeLock = Any()"),
            "MainActivity.kt must serialize SAF swaps and recovery under safTreeLock"
        );
        for method_sig in [
            "fun safListEntries(",
            "fun safReadFileToStage(",
            "fun safWriteStagedFileAtomic(",
            "fun safDeleteFile(",
            "fun safRenameFile(",
        ] {
            let start = kotlin.find(method_sig).expect("SAF method must exist");
            let next_fn = kotlin[start + method_sig.len()..]
                .find("\n    fun ")
                .unwrap_or(kotlin.len() - start - method_sig.len());
            let body = &kotlin[start..start + method_sig.len() + next_fn];
            assert!(
                body.contains("synchronized(safTreeLock)"),
                "{method_sig} must synchronize metadata/swap sections with safTreeLock"
            );
        }
        assert!(
            kotlin.contains("\"OK:$reportedLen\\t$finalMod\""),
            "safWriteStagedFileAtomic must emit `OK:<len>\\t<modified_ms>` matching parse_saf_stamp_tsv"
        );

        let sample_tsv = concat!(
            "0\t2048\t1730000000000\tnb_1730000000_0001.pcraft\n",
            "1\t0\t1730000000000\ttrash\n",
        );
        let parsed = papercraft_tablet::android_motion::parse_saf_entries_tsv(sample_tsv);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].name, "nb_1730000000_0001.pcraft");
        assert!(!parsed[0].is_dir);
        assert_eq!(parsed[0].size, 2048);
        assert_eq!(parsed[1].name, "trash");
        assert!(parsed[1].is_dir);

        // Verify Android SAF startup refresh, EXTRA_LOADING wait, ContentObserver, and cleanup.
        assert!(kotlin.contains("fun safRefreshTree(treeUriStr: String): Boolean"));
        assert!(kotlin.contains("DocumentsContract.EXTRA_LOADING"));
        assert!(kotlin.contains("DocumentsContract.Document.FLAG_SUPPORTS_REFRESH"));
        assert!(kotlin.contains("resolver.refresh(rootUri"));
        assert!(kotlin.contains("registerContentObserver("));
        assert!(kotlin.contains("nativeOnExternalStorageChanged()"));
        assert!(kotlin.contains("safTriggerAsyncResumeRefresh("));
        assert!(kotlin.contains("safClearTreeObserver()"));
    }
}

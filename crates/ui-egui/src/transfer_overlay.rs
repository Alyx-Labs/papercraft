//! Full-window blurred transfer overlay with minimalist progress bar and interaction blocking,
//! shared by per-account local folder migrations and `.pcraftpkg` backup export/import operations.

#[cfg(not(target_arch = "wasm32"))]
use std::path::PathBuf;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use egui::{
    Color32, ColorImage, CornerRadius, FontFamily, FontId, Pos2, Rect, RichText, Sense, TextFormat,
    Vec2, pos2,
};
#[cfg(target_arch = "wasm32")]
use papercraft_engine::PreparedPackageExport;
#[cfg(not(target_arch = "wasm32"))]
use papercraft_engine::{CompletedE2eeUpgrade, CompletedStorageMigration};
use papercraft_engine::{WorkspacePackage, decode_package_bytes_for_import};
use papercraft_sync::{DestinationConflictPolicy, PopulatedFolderSummary, StorageLocation};
#[cfg(not(target_arch = "wasm32"))]
use papercraft_sync::{MigrationProgress, StorageError};

use crate::icons::{Icon, paint_icon};
#[cfg(not(target_arch = "wasm32"))]
use crate::inspector::format_storage_bytes;
use crate::modal::{ActiveModal, primary_action_button, secondary_action_button};
use crate::theme::Tokens;
use crate::{FileDialogKind, PaperCraftApp, PickedOpenFile};

const SYNC_PAUSE_MAX_WAIT_MS: f64 = 6_000.0;
#[cfg(any(test, all(not(target_arch = "wasm32"), not(target_os = "android"))))]
const BLUR_MAX_DIM: usize = 320;
#[cfg(any(test, all(not(target_arch = "wasm32"), not(target_os = "android"))))]
const BLUR_RADIUS: usize = 6;

/// Result emitted asynchronously by a platform native directory picker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PickedFolderEvent {
    Selected(StorageLocation),
    Cancelled,
    Error(String),
}

/// Populated destination folder details awaiting user choice in [`ActiveModal::StorageFolderConflict`].
#[derive(Clone, Debug)]
pub(crate) struct PendingStorageConflict {
    pub(crate) target_location: StorageLocation,
    pub(crate) target_display: String,
    pub(crate) summary: PopulatedFolderSummary,
    pub(crate) is_restore_default: bool,
}

/// Identifies the active blocking transfer rendered in the full-window overlay.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TransferKind {
    FolderMigration { target_label: String },
    RestoreDefault,
    EnableAccountEncryption,
    LocalToSyncConversion,
    PackageBackupExport { file_name: String },
    PackageBackupImport { file_name: String },
}

impl TransferKind {
    fn title(&self) -> &'static str {
        match self {
            Self::FolderMigration { .. } => "Moving Library Folder",
            Self::RestoreDefault => "Restoring Default Folder",
            Self::EnableAccountEncryption => "Encrypting Account Data",
            Self::LocalToSyncConversion => "Encrypting & Converting Account",
            Self::PackageBackupExport { .. } => "Creating Backup",
            Self::PackageBackupImport { .. } => "Importing Backup",
        }
    }

    fn subtitle(&self) -> &str {
        match self {
            Self::FolderMigration { target_label } => {
                let trimmed = target_label.trim();
                if trimmed.is_empty() {
                    "Custom local folder"
                } else {
                    trimmed
                }
            }
            Self::RestoreDefault => "Default PaperCraft folder",
            Self::EnableAccountEncryption => "End-to-end encrypting local files in place",
            Self::LocalToSyncConversion => "Protecting notebooks before syncing",
            Self::PackageBackupExport { file_name } | Self::PackageBackupImport { file_name } => {
                let trimmed = file_name.trim();
                if trimmed.is_empty() {
                    "Backup archive"
                } else {
                    trimmed
                }
            }
        }
    }

    fn is_storage_migration(&self) -> bool {
        matches!(self, Self::FolderMigration { .. } | Self::RestoreDefault)
    }
}

/// Minimalist progress snapshot rendered inside the centered transfer card.
#[derive(Clone, Debug)]
pub struct TransferProgressView {
    pub fraction: f32,
    pub stage_label: String,
    pub detail_label: String,
}

impl Default for TransferProgressView {
    fn default() -> Self {
        Self {
            fraction: 0.05,
            stage_label: "Preparing…".to_string(),
            detail_label: String::new(),
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
enum MigrationWorkerMsg {
    Progress(MigrationProgress),
    Done(Box<Result<CompletedStorageMigration, StorageError>>),
}

#[cfg(not(target_arch = "wasm32"))]
enum E2eeUpgradeWorkerMsg {
    Progress(usize, usize, String),
    Done(Box<Result<CompletedE2eeUpgrade, StorageError>>),
}

#[cfg(not(target_arch = "wasm32"))]
enum BackupExportDestination {
    Path(PathBuf),
    BytesCallback { default_name: String },
}

#[cfg(not(target_arch = "wasm32"))]
enum BackupExportOutcome {
    WrittenPath(PathBuf, usize),
    EncodedBytes {
        default_name: String,
        bytes: Vec<u8>,
    },
}

#[cfg(not(target_arch = "wasm32"))]
enum BackupExportWorkerMsg {
    Progress(f32, String, String),
    Done(Result<BackupExportOutcome, String>),
}

#[cfg(not(target_arch = "wasm32"))]
enum BackupImportWorkerMsg {
    Progress(f32, String, String),
    Done(Result<Box<WorkspacePackage>, String>),
}

#[cfg(target_arch = "wasm32")]
struct WasmBackupExportStage {
    prepared: Option<PreparedPackageExport>,
    default_name: String,
    frames_waited: u8,
}

#[cfg(target_arch = "wasm32")]
struct WasmBackupImportStage {
    bytes: Vec<u8>,
    frames_waited: u8,
}

enum TransferPhase {
    WaitingForSyncPause {
        target: StorageLocation,
        policy: DestinationConflictPolicy,
        started_ui_ms: f64,
    },
    #[cfg(not(target_arch = "wasm32"))]
    RunningMigration {
        rx: mpsc::Receiver<MigrationWorkerMsg>,
    },
    #[cfg(not(target_arch = "wasm32"))]
    RunningE2eeUpgrade {
        rx: mpsc::Receiver<E2eeUpgradeWorkerMsg>,
        is_post_conversion: bool,
    },
    #[cfg(not(target_arch = "wasm32"))]
    RunningBackupExport {
        rx: mpsc::Receiver<BackupExportWorkerMsg>,
    },
    #[cfg(not(target_arch = "wasm32"))]
    RunningBackupImport {
        rx: mpsc::Receiver<BackupImportWorkerMsg>,
    },
    #[cfg(target_arch = "wasm32")]
    RunningWasmBackupExport(Box<WasmBackupExportStage>),
    #[cfg(target_arch = "wasm32")]
    RunningWasmBackupImport(WasmBackupImportStage),
    Failed {
        message: String,
    },
}

/// Active full-window blocking transfer state stored on [`PaperCraftApp`].
pub(crate) struct BlockingTransferState {
    pub(crate) kind: TransferKind,
    phase: TransferPhase,
    pub(crate) progress: TransferProgressView,
    pub(crate) close_blocked_notice: bool,
    screenshot_requested: bool,
    pending_blur_image: Arc<Mutex<Option<ColorImage>>>,
    blur_texture: Option<egui::TextureHandle>,
}

impl BlockingTransferState {
    fn new(kind: TransferKind, phase: TransferPhase, progress: TransferProgressView) -> Self {
        Self {
            kind,
            phase,
            progress,
            close_blocked_notice: false,
            screenshot_requested: false,
            pending_blur_image: Arc::new(Mutex::new(None)),
            blur_texture: None,
        }
    }

    pub(crate) fn is_failed(&self) -> bool {
        matches!(self.phase, TransferPhase::Failed { .. })
    }

    pub(crate) fn blocks_window_close(&self) -> bool {
        !self.is_failed()
    }

    #[cfg(test)]
    pub(crate) fn new_failed_for_test(kind: TransferKind, message: String) -> Self {
        Self::new(
            kind,
            TransferPhase::Failed { message },
            TransferProgressView {
                fraction: 0.4,
                stage_label: "Transfer failed".to_string(),
                detail_label: String::new(),
            },
        )
    }

    #[cfg(test)]
    pub(crate) fn new_waiting_for_test(kind: TransferKind, target: StorageLocation) -> Self {
        Self::new(
            kind,
            TransferPhase::WaitingForSyncPause {
                target,
                policy: DestinationConflictPolicy::FailIfPopulated,
                started_ui_ms: 0.0,
            },
            TransferProgressView {
                fraction: 0.15,
                stage_label: "Pausing sync…".to_string(),
                detail_label: "15%".to_string(),
            },
        )
    }
}

/// Downsamples and applies a fast 2-pass separable box blur to a captured frame screenshot
/// so the blocking overlay renders a frosted glass backdrop without GPU shader dependencies.
#[cfg(any(test, all(not(target_arch = "wasm32"), not(target_os = "android"))))]
pub(crate) fn build_blurred_backdrop_image(src: &ColorImage) -> Option<ColorImage> {
    let [sw, sh] = src.size;
    if sw == 0 || sh == 0 || src.pixels.len() < sw.saturating_mul(sh) {
        return None;
    }
    let scale = (BLUR_MAX_DIM as f32 / sw.max(sh) as f32).min(1.0);
    let dw = ((sw as f32 * scale).round() as usize).clamp(1, BLUR_MAX_DIM);
    let dh = ((sh as f32 * scale).round() as usize).clamp(1, BLUR_MAX_DIM);

    let mut buf = vec![Color32::TRANSPARENT; dw * dh];
    for y in 0..dh {
        let sy = (y * sh) / dh;
        for x in 0..dw {
            let sx = (x * sw) / dw;
            buf[y * dw + x] = src.pixels[sy * sw + sx];
        }
    }

    let mut tmp = vec![Color32::TRANSPARENT; dw * dh];
    for _ in 0..2 {
        blur_horizontal(&buf, &mut tmp, dw, dh, BLUR_RADIUS);
        blur_vertical(&tmp, &mut buf, dw, dh, BLUR_RADIUS);
    }

    Some(ColorImage::new([dw, dh], buf))
}

#[cfg(any(test, all(not(target_arch = "wasm32"), not(target_os = "android"))))]
fn blur_horizontal(src: &[Color32], dst: &mut [Color32], w: usize, h: usize, radius: usize) {
    let r = radius.min(w.saturating_sub(1));
    if r == 0 {
        dst.copy_from_slice(src);
        return;
    }
    let window = (2 * r + 1) as u32;
    for y in 0..h {
        let row = y * w;
        let mut sum_r = 0u32;
        let mut sum_g = 0u32;
        let mut sum_b = 0u32;
        let first = src[row];
        sum_r += u32::from(first.r()) * (r as u32 + 1);
        sum_g += u32::from(first.g()) * (r as u32 + 1);
        sum_b += u32::from(first.b()) * (r as u32 + 1);
        for dx in 1..=r {
            let p = src[row + dx.min(w - 1)];
            sum_r += u32::from(p.r());
            sum_g += u32::from(p.g());
            sum_b += u32::from(p.b());
        }
        for x in 0..w {
            dst[row + x] = Color32::from_rgb(
                (sum_r / window) as u8,
                (sum_g / window) as u8,
                (sum_b / window) as u8,
            );
            let out_idx = x.saturating_sub(r);
            let in_idx = (x + r + 1).min(w - 1);
            let p_out = src[row + out_idx];
            let p_in = src[row + in_idx];
            sum_r = sum_r + u32::from(p_in.r()) - u32::from(p_out.r());
            sum_g = sum_g + u32::from(p_in.g()) - u32::from(p_out.g());
            sum_b = sum_b + u32::from(p_in.b()) - u32::from(p_out.b());
        }
    }
}

#[cfg(any(test, all(not(target_arch = "wasm32"), not(target_os = "android"))))]
fn blur_vertical(src: &[Color32], dst: &mut [Color32], w: usize, h: usize, radius: usize) {
    let r = radius.min(h.saturating_sub(1));
    if r == 0 {
        dst.copy_from_slice(src);
        return;
    }
    let window = (2 * r + 1) as u32;
    for x in 0..w {
        let mut sum_r = 0u32;
        let mut sum_g = 0u32;
        let mut sum_b = 0u32;
        let first = src[x];
        sum_r += u32::from(first.r()) * (r as u32 + 1);
        sum_g += u32::from(first.g()) * (r as u32 + 1);
        sum_b += u32::from(first.b()) * (r as u32 + 1);
        for dy in 1..=r {
            let p = src[dy.min(h - 1) * w + x];
            sum_r += u32::from(p.r());
            sum_g += u32::from(p.g());
            sum_b += u32::from(p.b());
        }
        for y in 0..h {
            dst[y * w + x] = Color32::from_rgb(
                (sum_r / window) as u8,
                (sum_g / window) as u8,
                (sum_b / window) as u8,
            );
            let out_y = y.saturating_sub(r);
            let in_y = (y + r + 1).min(h - 1);
            let p_out = src[out_y * w + x];
            let p_in = src[in_y * w + x];
            sum_r = sum_r + u32::from(p_in.r()) - u32::from(p_out.r());
            sum_g = sum_g + u32::from(p_in.g()) - u32::from(p_out.g());
            sum_b = sum_b + u32::from(p_in.b()) - u32::from(p_out.b());
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn format_migration_detail(p: &MigrationProgress) -> String {
    let pct = p.percent();
    if p.total_items > 0 && p.total_bytes > 0 {
        format!(
            "{} / {} items · {} / {} · {pct}%",
            p.completed_items.min(p.total_items),
            p.total_items,
            format_storage_bytes(p.bytes_transferred.min(p.total_bytes)),
            format_storage_bytes(p.total_bytes),
        )
    } else if p.total_items > 0 {
        format!(
            "{} / {} items · {pct}%",
            p.completed_items.min(p.total_items),
            p.total_items,
        )
    } else {
        format!("{pct}%")
    }
}

/// Evaluates a picked or requested target folder and either opens [`ActiveModal::StorageFolderConflict`]
/// (if existing PaperCraft data is found) or begins the blocking transactional migration immediately.
pub(crate) fn handle_selected_storage_location(
    app: &mut PaperCraftApp,
    target: StorageLocation,
    is_restore_default: bool,
    ctx: &egui::Context,
) {
    if app.is_blocking_transfer_active() {
        return;
    }
    app.view.storage_status_feedback = None;
    match app.session.precheck_storage_location_change(target.clone()) {
        Ok(precheck) => match precheck.destination_status {
            papercraft_sync::DestinationStatus::Empty => {
                start_storage_migration_flow(
                    app,
                    target,
                    DestinationConflictPolicy::FailIfPopulated,
                    is_restore_default,
                    ctx,
                );
            }
            papercraft_sync::DestinationStatus::Populated(summary) => {
                app.view.pending_storage_conflict = Some(PendingStorageConflict {
                    target_location: target,
                    target_display: precheck.target_display,
                    summary,
                    is_restore_default,
                });
                crate::modal::open(app, ActiveModal::StorageFolderConflict);
                ctx.request_repaint();
            }
        },
        Err(err) => {
            app.view.storage_status_feedback = Some((true, err.to_string()));
            ctx.request_repaint();
        }
    }
}

/// Pauses sync, flushes active edits, and launches the blocking storage migration transfer.
pub(crate) fn start_storage_migration_flow(
    app: &mut PaperCraftApp,
    target: StorageLocation,
    policy: DestinationConflictPolicy,
    is_restore_default: bool,
    ctx: &egui::Context,
) {
    if app.is_blocking_transfer_active() {
        return;
    }
    if app.session.is_cloud_e2ee_locked() {
        app.view.export_feedback = Some((
            true,
            "Unlock this synced account before importing a backup.".to_string(),
        ));
        return;
    }
    crate::canvas::commit_pending_text(app);
    app.session.cancel_live_stroke();
    app.session.cancel_live_eraser();
    app.close_open_popovers();
    if app.view.active_modal.is_some() {
        crate::modal::close(app);
    }
    app.view.pending_storage_conflict = None;
    app.view.storage_status_feedback = None;
    app.flush_pending_autosaves();

    let kind = if is_restore_default || target.is_default() {
        TransferKind::RestoreDefault
    } else {
        TransferKind::FolderMigration {
            target_label: storage_location_label(&target),
        }
    };

    app.sync_worker.paused_for_migration = true;
    let now_ui_ms = ctx.input(|i| i.time * 1000.0);

    if app.session.is_sync_in_flight() {
        app.blocking_transfer = Some(BlockingTransferState::new(
            kind,
            TransferPhase::WaitingForSyncPause {
                target,
                policy,
                started_ui_ms: now_ui_ms,
            },
            TransferProgressView {
                fraction: 0.08,
                stage_label: "Pausing sync…".to_string(),
                detail_label: "Waiting for active sync to finish".to_string(),
            },
        ));
        request_blur_screenshot_if_needed(app, ctx);
        ctx.request_repaint();
        return;
    }

    launch_storage_migration_worker(app, kind, target, policy, ctx);
}

fn launch_storage_migration_worker(
    app: &mut PaperCraftApp,
    kind: TransferKind,
    target: StorageLocation,
    policy: DestinationConflictPolicy,
    ctx: &egui::Context,
) {
    app.sync_worker.bump_session_generation();
    app.sync_worker.pending_outcome = None;
    app.session.set_sync_in_flight(false);
    app.flush_pending_autosaves();

    let prepared = match app.session.begin_storage_migration(target, policy) {
        Ok(p) => p,
        Err(err) => {
            app.sync_worker.paused_for_migration = false;
            app.blocking_transfer = Some(BlockingTransferState::new(
                kind,
                TransferPhase::Failed {
                    message: err.to_string(),
                },
                TransferProgressView {
                    fraction: 0.0,
                    stage_label: "Could not change folder".to_string(),
                    detail_label: String::new(),
                },
            ));
            request_blur_screenshot_if_needed(app, ctx);
            ctx.request_repaint();
            return;
        }
    };

    #[cfg(not(target_arch = "wasm32"))]
    {
        let (tx, rx) = mpsc::channel();
        let worker_ctx = ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("papercraft-storage-migrate".to_string())
            .spawn(move || {
                let progress_tx = tx.clone();
                let progress_ctx = worker_ctx.clone();
                let mut on_progress = |p: MigrationProgress| {
                    let _ = progress_tx.send(MigrationWorkerMsg::Progress(p));
                    progress_ctx.request_repaint();
                };
                let res = prepared.execute(&mut on_progress);
                let _ = tx.send(MigrationWorkerMsg::Done(Box::new(res)));
                worker_ctx.request_repaint();
            });
        match spawned {
            Ok(_) => {
                let prev_blur = app
                    .blocking_transfer
                    .as_mut()
                    .and_then(|t| t.blur_texture.take());
                let prev_pending_blur = app
                    .blocking_transfer
                    .as_ref()
                    .map(|t| Arc::clone(&t.pending_blur_image));
                let prev_shot = app
                    .blocking_transfer
                    .as_ref()
                    .is_some_and(|t| t.screenshot_requested);
                let mut state = BlockingTransferState::new(
                    kind,
                    TransferPhase::RunningMigration { rx },
                    TransferProgressView {
                        fraction: 0.12,
                        stage_label: "Copying and verifying notebooks…".to_string(),
                        detail_label: "12%".to_string(),
                    },
                );
                state.blur_texture = prev_blur;
                if let Some(slot) = prev_pending_blur {
                    state.pending_blur_image = slot;
                }
                state.screenshot_requested = prev_shot;
                app.blocking_transfer = Some(state);
                request_blur_screenshot_if_needed(app, ctx);
                ctx.request_repaint();
            }
            Err(err) => {
                app.session.abort_storage_migration();
                app.sync_worker.paused_for_migration = false;
                app.blocking_transfer = Some(BlockingTransferState::new(
                    kind,
                    TransferPhase::Failed {
                        message: format!("Could not start migration worker: {err}"),
                    },
                    TransferProgressView::default(),
                ));
                ctx.request_repaint();
            }
        }
    }

    #[cfg(target_arch = "wasm32")]
    {
        let _ = prepared;
        app.session.abort_storage_migration();
        app.sync_worker.paused_for_migration = false;
        app.blocking_transfer = Some(BlockingTransferState::new(
            kind,
            TransferPhase::Failed {
                message: "Custom folder migration is unavailable in the browser sandbox."
                    .to_string(),
            },
            TransferProgressView::default(),
        ));
    }
}

/// Starts a blocking `.pcraftpkg` backup export writing directly to a native path.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn start_package_export_to_path(
    app: &mut PaperCraftApp,
    path: PathBuf,
    ctx: &egui::Context,
) {
    if app.is_blocking_transfer_active() {
        return;
    }
    if app.session.is_cloud_e2ee_locked() {
        app.view.export_feedback = Some((
            true,
            "Unlock this synced account before exporting a backup.".to_string(),
        ));
        return;
    }
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("PaperCraft_Complete_Package.pcraftpkg")
        .to_string();
    start_package_export_worker(app, file_name, BackupExportDestination::Path(path), ctx);
}

/// Starts a blocking `.pcraftpkg` backup export that finishes by invoking `hooks.save_bytes_dialog`.
pub(crate) fn start_package_export_to_bytes_dialog(
    app: &mut PaperCraftApp,
    default_name: String,
    ctx: &egui::Context,
) {
    if app.is_blocking_transfer_active() {
        return;
    }
    if app.session.is_cloud_e2ee_locked() {
        app.view.export_feedback = Some((
            true,
            "Unlock this synced account before exporting a backup.".to_string(),
        ));
        return;
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        start_package_export_worker(
            app,
            default_name.clone(),
            BackupExportDestination::BytesCallback { default_name },
            ctx,
        );
    }
    #[cfg(target_arch = "wasm32")]
    {
        crate::canvas::commit_pending_text(app);
        app.session.cancel_live_stroke();
        app.session.cancel_live_eraser();
        let prepared = app.session.prepare_package_export_payload();
        let total = prepared
            .active_notebook_count
            .saturating_add(prepared.trashed_notebook_count)
            .max(1);
        app.blocking_transfer = Some(BlockingTransferState::new(
            TransferKind::PackageBackupExport {
                file_name: default_name.clone(),
            },
            TransferPhase::RunningWasmBackupExport(Box::new(WasmBackupExportStage {
                prepared: Some(prepared),
                default_name,
                frames_waited: 0,
            })),
            TransferProgressView {
                fraction: 0.25,
                stage_label: "Packing notebooks and preferences…".to_string(),
                detail_label: format!("{total} items"),
            },
        ));
        request_blur_screenshot_if_needed(app, ctx);
        ctx.request_repaint();
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn start_package_export_worker(
    app: &mut PaperCraftApp,
    file_name: String,
    dest: BackupExportDestination,
    ctx: &egui::Context,
) {
    crate::canvas::commit_pending_text(app);
    app.session.cancel_live_stroke();
    app.session.cancel_live_eraser();
    let prepared = app.session.prepare_package_export_payload();
    let total_items = prepared
        .active_notebook_count
        .saturating_add(prepared.trashed_notebook_count)
        .max(1);
    let kind = TransferKind::PackageBackupExport { file_name };
    let (tx, rx) = mpsc::channel();
    let worker_ctx = ctx.clone();

    let spawned = std::thread::Builder::new()
        .name("papercraft-backup-export".to_string())
        .spawn(move || {
            let _ = tx.send(BackupExportWorkerMsg::Progress(
                0.20,
                "Packing notebooks and preferences…".to_string(),
                format!("{total_items} items · 20%"),
            ));
            worker_ctx.request_repaint();
            let encoded = prepared.encode_with_progress(|done, total, stage| {
                let frac = 0.20 + 0.55 * (done as f32 / total.max(1) as f32);
                let pct = (frac * 100.0).round() as u8;
                let _ = tx.send(BackupExportWorkerMsg::Progress(
                    frac,
                    stage.to_string(),
                    format!("{done} / {total} items · {pct}%"),
                ));
                worker_ctx.request_repaint();
            });
            let result = match encoded {
                Ok(bytes) if bytes.is_empty() => {
                    Err("Package export produced empty data (0 bytes).".to_string())
                }
                Ok(bytes) => match dest {
                    BackupExportDestination::Path(path) => {
                        let byte_len = bytes.len();
                        let _ = tx.send(BackupExportWorkerMsg::Progress(
                            0.85,
                            "Writing backup file safely…".to_string(),
                            format!("{} · 85%", format_storage_bytes(byte_len as u64)),
                        ));
                        worker_ctx.request_repaint();
                        papercraft_sync::write_bytes_atomic(&path, &bytes)
                            .map(|()| BackupExportOutcome::WrittenPath(path, byte_len))
                            .map_err(|err| format!("Failed writing backup file: {err}"))
                    }
                    BackupExportDestination::BytesCallback { default_name } => {
                        Ok(BackupExportOutcome::EncodedBytes {
                            default_name,
                            bytes,
                        })
                    }
                },
                Err(err) => Err(err),
            };
            let _ = tx.send(BackupExportWorkerMsg::Done(result));
            worker_ctx.request_repaint();
        });

    match spawned {
        Ok(_) => {
            app.blocking_transfer = Some(BlockingTransferState::new(
                kind,
                TransferPhase::RunningBackupExport { rx },
                TransferProgressView {
                    fraction: 0.10,
                    stage_label: "Preparing backup…".to_string(),
                    detail_label: format!("{total_items} items · 10%"),
                },
            ));
            request_blur_screenshot_if_needed(app, ctx);
            ctx.request_repaint();
        }
        Err(err) => {
            app.blocking_transfer = Some(BlockingTransferState::new(
                kind,
                TransferPhase::Failed {
                    message: format!("Could not start backup export worker: {err}"),
                },
                TransferProgressView::default(),
            ));
            ctx.request_repaint();
        }
    }
}

/// Starts a blocking `.pcraftpkg` backup import with full-window overlay progress.
pub(crate) fn start_package_import_overlay(
    app: &mut PaperCraftApp,
    picked: PickedOpenFile,
    ctx: &egui::Context,
) {
    if app.is_blocking_transfer_active() {
        return;
    }
    if app.session.is_cloud_e2ee_locked() {
        app.view.export_feedback = Some((
            true,
            "Unlock this synced account before importing a backup.".to_string(),
        ));
        return;
    }
    crate::canvas::commit_pending_text(app);
    app.session.cancel_live_stroke();
    app.session.cancel_live_eraser();
    let file_name = match &picked {
        PickedOpenFile::Path(p) => p
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("backup.pcraftpkg")
            .to_string(),
        PickedOpenFile::Bytes { name, .. } => name.clone(),
    };
    let kind = TransferKind::PackageBackupImport { file_name };

    #[cfg(not(target_arch = "wasm32"))]
    {
        let (tx, rx) = mpsc::channel();
        let worker_ctx = ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("papercraft-backup-import".to_string())
            .spawn(move || {
                let _ = tx.send(BackupImportWorkerMsg::Progress(
                    0.20,
                    "Reading backup archive…".to_string(),
                    "20%".to_string(),
                ));
                worker_ctx.request_repaint();
                let raw = match picked {
                    PickedOpenFile::Path(path) => std::fs::read(&path)
                        .map_err(|err| format!("Failed reading backup file: {err}")),
                    PickedOpenFile::Bytes { bytes, .. } => Ok(bytes),
                };
                let result = raw.and_then(|bytes| {
                    let _ = tx.send(BackupImportWorkerMsg::Progress(
                        0.55,
                        "Verifying notebooks and preferences…".to_string(),
                        format!("{} · 55%", format_storage_bytes(bytes.len() as u64)),
                    ));
                    worker_ctx.request_repaint();
                    decode_package_bytes_for_import(&bytes).map(Box::new)
                });
                let _ = tx.send(BackupImportWorkerMsg::Done(result));
                worker_ctx.request_repaint();
            });
        match spawned {
            Ok(_) => {
                app.blocking_transfer = Some(BlockingTransferState::new(
                    kind,
                    TransferPhase::RunningBackupImport { rx },
                    TransferProgressView {
                        fraction: 0.12,
                        stage_label: "Reading backup archive…".to_string(),
                        detail_label: "12%".to_string(),
                    },
                ));
                request_blur_screenshot_if_needed(app, ctx);
                ctx.request_repaint();
            }
            Err(err) => {
                app.blocking_transfer = Some(BlockingTransferState::new(
                    kind,
                    TransferPhase::Failed {
                        message: format!("Could not start backup import worker: {err}"),
                    },
                    TransferProgressView::default(),
                ));
                ctx.request_repaint();
            }
        }
    }

    #[cfg(target_arch = "wasm32")]
    {
        let bytes = match picked {
            PickedOpenFile::Bytes { bytes, .. } => bytes,
            PickedOpenFile::Path(_) => Vec::new(),
        };
        app.blocking_transfer = Some(BlockingTransferState::new(
            kind,
            TransferPhase::RunningWasmBackupImport(WasmBackupImportStage {
                bytes,
                frames_waited: 0,
            }),
            TransferProgressView {
                fraction: 0.30,
                stage_label: "Verifying backup archive…".to_string(),
                detail_label: "30%".to_string(),
            },
        ));
        request_blur_screenshot_if_needed(app, ctx);
        ctx.request_repaint();
    }
}

fn storage_location_label(loc: &StorageLocation) -> String {
    match loc {
        StorageLocation::Default => "Default PaperCraft folder".to_string(),
        StorageLocation::CustomPath { path } => path.display().to_string(),
        StorageLocation::CustomUri {
            display_label, uri, ..
        } => {
            if display_label.trim().is_empty() {
                uri.clone()
            } else {
                display_label.clone()
            }
        }
        StorageLocation::SecurityScopedBookmark { display_label, .. } => {
            if display_label.trim().is_empty() {
                "Custom Folder".to_string()
            } else {
                display_label.clone()
            }
        }
    }
}

fn request_blur_screenshot_if_needed(app: &mut PaperCraftApp, ctx: &egui::Context) {
    if let Some(ref mut transfer) = app.blocking_transfer
        && !transfer.screenshot_requested
    {
        transfer.screenshot_requested = true;
        #[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
        {
            let slot = Arc::clone(&transfer.pending_blur_image);
            let repaint_ctx = ctx.clone();
            ctx.request_screenshot(move |image| {
                if let Some(blurred) = build_blurred_backdrop_image(&image)
                    && let Ok(mut guard) = slot.lock()
                {
                    *guard = Some(blurred);
                    repaint_ctx.request_repaint();
                }
            });
        }
        #[cfg(any(target_arch = "wasm32", target_os = "android"))]
        let _ = ctx;
    }
}

/// Captures any pending frame screenshot for the blurred overlay, advances active transfer workers,
/// and intercepts accidental window close requests while a transfer is in progress.
pub(crate) fn poll_blocking_transfer(
    app: &mut PaperCraftApp,
    ctx: &egui::Context,
    _events: &[egui::Event],
    now_ui_ms: f64,
) {
    if app.blocking_transfer.is_none() {
        return;
    }

    // Intercept OS window close button while a transfer is actively writing.
    let close_requested = ctx.input(|i| i.viewport().close_requested());
    if close_requested
        && app
            .blocking_transfer
            .as_ref()
            .is_some_and(BlockingTransferState::blocks_window_close)
    {
        ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        if let Some(ref mut t) = app.blocking_transfer {
            t.close_blocked_notice = true;
        }
    }

    // Upload the blurred screenshot texture if the viewport callback produced one.
    if let Some(ref mut transfer) = app.blocking_transfer
        && transfer.blur_texture.is_none()
        && let Ok(mut guard) = transfer.pending_blur_image.lock()
        && let Some(blurred) = guard.take()
    {
        let tex = ctx.load_texture(
            "papercraft_transfer_blur_bg",
            blurred,
            egui::TextureOptions::LINEAR,
        );
        transfer.blur_texture = Some(tex);
    }

    poll_transfer_phase(app, ctx, now_ui_ms);
}

fn poll_transfer_phase(app: &mut PaperCraftApp, ctx: &egui::Context, now_ui_ms: f64) {
    let mut ready_to_launch: Option<(TransferKind, StorageLocation, DestinationConflictPolicy)> =
        None;
    #[cfg(not(target_arch = "wasm32"))]
    let mut finished_migration: Option<Result<CompletedStorageMigration, StorageError>> = None;
    #[cfg(not(target_arch = "wasm32"))]
    let mut finished_e2ee_upgrade: Option<(Result<CompletedE2eeUpgrade, StorageError>, bool)> =
        None;
    #[cfg(not(target_arch = "wasm32"))]
    let mut finished_export: Option<Result<BackupExportOutcome, String>> = None;
    #[cfg(not(target_arch = "wasm32"))]
    let mut finished_import: Option<Result<Box<WorkspacePackage>, String>> = None;
    #[cfg(target_arch = "wasm32")]
    let mut wasm_export_exec: Option<(PreparedPackageExport, String)> = None;
    #[cfg(target_arch = "wasm32")]
    let mut wasm_import_exec: Option<Vec<u8>> = None;

    if let Some(ref mut transfer) = app.blocking_transfer {
        match &mut transfer.phase {
            TransferPhase::WaitingForSyncPause {
                target,
                policy,
                started_ui_ms,
            } => {
                let timed_out = (now_ui_ms - *started_ui_ms) >= SYNC_PAUSE_MAX_WAIT_MS;
                if !app.session.is_sync_in_flight() || timed_out {
                    ready_to_launch = Some((transfer.kind.clone(), target.clone(), *policy));
                } else {
                    ctx.request_repaint_after(Duration::from_millis(60));
                }
            }
            #[cfg(not(target_arch = "wasm32"))]
            TransferPhase::RunningMigration { rx } => {
                while let Ok(msg) = rx.try_recv() {
                    match msg {
                        MigrationWorkerMsg::Progress(p) => {
                            transfer.progress = TransferProgressView {
                                fraction: p.fraction(),
                                stage_label: p.stage.label().to_string(),
                                detail_label: format_migration_detail(&p),
                            };
                        }
                        MigrationWorkerMsg::Done(res) => {
                            finished_migration = Some(*res);
                            break;
                        }
                    }
                }
                if finished_migration.is_none() {
                    ctx.request_repaint_after(Duration::from_millis(45));
                }
            }
            #[cfg(not(target_arch = "wasm32"))]
            TransferPhase::RunningE2eeUpgrade {
                rx,
                is_post_conversion,
            } => {
                while let Ok(msg) = rx.try_recv() {
                    match msg {
                        E2eeUpgradeWorkerMsg::Progress(done, total, stage) => {
                            let frac = (done as f32 / total.max(1) as f32).clamp(0.05, 0.98);
                            let pct = (frac * 100.0).round() as u8;
                            transfer.progress = TransferProgressView {
                                fraction: frac,
                                stage_label: stage,
                                detail_label: format!("{done} / {total} files · {pct}%"),
                            };
                        }
                        E2eeUpgradeWorkerMsg::Done(res) => {
                            finished_e2ee_upgrade = Some((*res, *is_post_conversion));
                            break;
                        }
                    }
                }
                if finished_e2ee_upgrade.is_none() {
                    ctx.request_repaint_after(Duration::from_millis(45));
                }
            }
            #[cfg(not(target_arch = "wasm32"))]
            TransferPhase::RunningBackupExport { rx } => {
                while let Ok(msg) = rx.try_recv() {
                    match msg {
                        BackupExportWorkerMsg::Progress(frac, stage, detail) => {
                            transfer.progress = TransferProgressView {
                                fraction: frac.clamp(0.0, 1.0),
                                stage_label: stage,
                                detail_label: detail,
                            };
                        }
                        BackupExportWorkerMsg::Done(res) => {
                            finished_export = Some(res);
                            break;
                        }
                    }
                }
                if finished_export.is_none() {
                    ctx.request_repaint_after(Duration::from_millis(45));
                }
            }
            #[cfg(not(target_arch = "wasm32"))]
            TransferPhase::RunningBackupImport { rx } => {
                while let Ok(msg) = rx.try_recv() {
                    match msg {
                        BackupImportWorkerMsg::Progress(frac, stage, detail) => {
                            transfer.progress = TransferProgressView {
                                fraction: frac.clamp(0.0, 1.0),
                                stage_label: stage,
                                detail_label: detail,
                            };
                        }
                        BackupImportWorkerMsg::Done(res) => {
                            finished_import = Some(res);
                            break;
                        }
                    }
                }
                if finished_import.is_none() {
                    ctx.request_repaint_after(Duration::from_millis(45));
                }
            }
            #[cfg(target_arch = "wasm32")]
            TransferPhase::RunningWasmBackupExport(stage) => {
                if stage.frames_waited == 0 {
                    stage.frames_waited = 1;
                    ctx.request_repaint();
                } else if let Some(prepared) = stage.prepared.take() {
                    wasm_export_exec = Some((prepared, stage.default_name.clone()));
                }
            }
            #[cfg(target_arch = "wasm32")]
            TransferPhase::RunningWasmBackupImport(stage) => {
                if stage.frames_waited == 0 {
                    stage.frames_waited = 1;
                    ctx.request_repaint();
                } else {
                    wasm_import_exec = Some(std::mem::take(&mut stage.bytes));
                }
            }
            TransferPhase::Failed { .. } => {}
        }
    }

    if let Some((kind, target, policy)) = ready_to_launch {
        launch_storage_migration_worker(app, kind, target, policy, ctx);
        return;
    }

    #[cfg(not(target_arch = "wasm32"))]
    if let Some(res) = finished_migration {
        apply_finished_migration(app, res, ctx);
        return;
    }
    #[cfg(not(target_arch = "wasm32"))]
    if let Some((res, is_post_conversion)) = finished_e2ee_upgrade {
        apply_finished_e2ee_upgrade(app, res, is_post_conversion, ctx);
        return;
    }
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(res) = finished_export {
        apply_finished_backup_export(app, res, ctx);
        return;
    }
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(res) = finished_import {
        apply_finished_backup_import(app, res, ctx);
    }

    #[cfg(target_arch = "wasm32")]
    if let Some((prepared, default_name)) = wasm_export_exec {
        match prepared.encode_with_progress(|_, _, _| {}) {
            Ok(bytes) if !bytes.is_empty() => {
                if let Some(save_bytes) = app.hooks.save_bytes_dialog.as_mut() {
                    save_bytes(FileDialogKind::Package, &default_name, bytes);
                }
                app.session.last_export_status = Some(format!("Prepared backup `{default_name}`."));
                app.view.export_feedback = None;
                app.blocking_transfer = None;
            }
            Ok(_) => {
                fail_active_transfer(
                    app,
                    "Package export produced empty data (0 bytes).".to_string(),
                );
            }
            Err(err) => fail_active_transfer(app, err),
        }
        ctx.request_repaint();
        return;
    }

    #[cfg(target_arch = "wasm32")]
    if let Some(bytes) = wasm_import_exec {
        let res = decode_package_bytes_for_import(&bytes).map(Box::new);
        apply_finished_backup_import(app, res, ctx);
    }
}

/// Launches the full-window blurred overlay to atomically encrypt an active synced account's
/// local repository in place with `.e2ee_bak` rollback protection.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn start_e2ee_upgrade_overlay(
    app: &mut PaperCraftApp,
    key_ctx: papercraft_sync::AccountKeyContext,
    is_post_conversion: bool,
    ctx: &egui::Context,
) {
    if app.is_blocking_transfer_active() {
        return;
    }
    crate::canvas::commit_pending_text(app);
    let prepared = match app.session.prepare_e2ee_upgrade_job(key_ctx) {
        Ok(job) => job,
        Err(err) => {
            app.view.storage_status_feedback = Some((true, err.to_string()));
            return;
        }
    };
    app.sync_worker.paused_for_migration = true;
    let kind = if is_post_conversion {
        TransferKind::LocalToSyncConversion
    } else {
        TransferKind::EnableAccountEncryption
    };
    let (tx, rx) = mpsc::channel();
    let worker_ctx = ctx.clone();
    let spawned = std::thread::Builder::new()
        .name("papercraft-e2ee-encrypt".to_string())
        .spawn(move || {
            let mut progress = |done: usize, total: usize, stage: &str| {
                let _ = tx.send(E2eeUpgradeWorkerMsg::Progress(
                    done,
                    total,
                    stage.to_string(),
                ));
                worker_ctx.request_repaint();
            };
            let res = prepared.execute(&mut progress);
            let _ = tx.send(E2eeUpgradeWorkerMsg::Done(Box::new(res)));
            worker_ctx.request_repaint();
        });
    match spawned {
        Ok(_) => {
            app.blocking_transfer = Some(BlockingTransferState::new(
                kind,
                TransferPhase::RunningE2eeUpgrade {
                    rx,
                    is_post_conversion,
                },
                TransferProgressView {
                    fraction: 0.08,
                    stage_label: "Preparing local encryption…".to_string(),
                    detail_label: "8%".to_string(),
                },
            ));
            request_blur_screenshot_if_needed(app, ctx);
            ctx.request_repaint();
        }
        Err(err) => {
            app.session.abort_e2ee_upgrade();
            app.sync_worker.paused_for_migration = false;
            app.view.storage_status_feedback =
                Some((true, format!("Could not start encryption worker: {err}")));
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn apply_finished_e2ee_upgrade(
    app: &mut PaperCraftApp,
    res: Result<CompletedE2eeUpgrade, StorageError>,
    is_post_conversion: bool,
    ctx: &egui::Context,
) {
    match res {
        Ok(completed) => {
            let count = completed.encrypted_files;
            app.sync_worker.paused_for_migration = false;
            app.blocking_transfer = None;
            if is_post_conversion {
                app.session
                    .finish_post_conversion_encryption(completed, true);
                app.view.storage_status_feedback = Some((
                    false,
                    format!("Account converted and encrypted ({count} files protected)."),
                ));
                if let Some(acct) = app.session.active_account_session().cloned() {
                    let key_epoch = app
                        .session
                        .active_account_key_context()
                        .map_or(1, |k| k.key_epoch);
                    let _ = crate::sync_worker::dispatch_command(
                        app,
                        Some(ctx),
                        crate::sync_worker::SyncWorkerCommand::FinalizeE2eeUpgrade {
                            session_generation: app.sync_worker.current_session_generation(),
                            session: acct,
                            key_epoch,
                        },
                    );
                }
            } else {
                app.session.finish_e2ee_upgrade(completed, true);
                app.view.storage_status_feedback = Some((
                    false,
                    format!("Local files encrypted ({count} files). Syncing encrypted data…"),
                ));
                app.sync_worker.startup_sync_queued = true;
                crate::sync_worker::trigger_manual_sync(app, ctx);
            }
            ctx.request_repaint();
        }
        Err(err) => {
            app.session.abort_e2ee_upgrade();
            app.sync_worker.paused_for_migration = false;
            fail_active_transfer(app, err.to_string());
            ctx.request_repaint();
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn apply_finished_migration(
    app: &mut PaperCraftApp,
    res: Result<CompletedStorageMigration, StorageError>,
    ctx: &egui::Context,
) {
    match res {
        Ok(completed) => {
            let warning = completed.outcome.source_cleanup_warning.clone();
            let linked = completed.outcome.preserved_existing_only;
            app.session.finish_storage_migration(completed);
            app.sync_worker.paused_for_migration = false;
            app.mesh_cache.clear();
            app.image_textures.clear();
            crate::sync_view_to_active_notebook(app);
            crate::tab_strip::sync_open_tabs(app);
            crate::theme::apply_prefs_visuals(ctx, &app.session.prefs);
            let summary = app.session.account_storage_summary();
            let msg = if let Some(warn) = warning {
                format!(
                    "Storage folder updated to `{}`. Note: {warn}",
                    summary.display_path
                )
            } else if linked {
                format!("Opened existing library at `{}`.", summary.display_path)
            } else {
                format!("Storage folder updated to `{}`.", summary.display_path)
            };
            app.view.storage_status_feedback = Some((false, msg));
            app.blocking_transfer = None;
            ctx.request_repaint();
        }
        Err(err) => {
            app.session.abort_storage_migration();
            app.sync_worker.paused_for_migration = false;
            fail_active_transfer(app, err.to_string());
            ctx.request_repaint();
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn apply_finished_backup_export(
    app: &mut PaperCraftApp,
    res: Result<BackupExportOutcome, String>,
    ctx: &egui::Context,
) {
    match res {
        Ok(BackupExportOutcome::WrittenPath(path, byte_len)) => {
            let msg = format!(
                "Saved complete backup to `{}` ({}).",
                path.display(),
                format_storage_bytes(byte_len as u64)
            );
            app.session.last_export_status = Some(msg);
            app.view.export_feedback = None;
            app.view.pdf_import_error = None;
            if app.view.active_modal == Some(ActiveModal::Export) {
                crate::modal::close(app);
            }
            app.blocking_transfer = None;
            ctx.request_repaint();
        }
        Ok(BackupExportOutcome::EncodedBytes {
            default_name,
            bytes,
        }) => {
            if let Some(save_bytes) = app.hooks.save_bytes_dialog.as_mut() {
                save_bytes(FileDialogKind::Package, &default_name, bytes);
            }
            app.session.last_export_status = Some(format!("Prepared backup `{default_name}`."));
            app.view.export_feedback = None;
            app.view.pdf_import_error = None;
            if app.view.active_modal == Some(ActiveModal::Export) {
                crate::modal::close(app);
            }
            app.blocking_transfer = None;
            ctx.request_repaint();
        }
        Err(err) => {
            app.session.last_export_status = Some(err.clone());
            app.view.pdf_import_error = Some(err.clone());
            fail_active_transfer(app, err);
            ctx.request_repaint();
        }
    }
}

fn apply_finished_backup_import(
    app: &mut PaperCraftApp,
    res: Result<Box<WorkspacePackage>, String>,
    ctx: &egui::Context,
) {
    match res.and_then(|pkg| {
        app.session
            .import_parsed_package(*pkg)
            .map_err(|err| err.to_string())
    }) {
        Ok(summary) => {
            crate::sync_view_to_active_notebook(app);
            app.mesh_cache.clear();
            app.image_textures.clear();
            app.view.inspector_open = false;
            crate::tab_strip::sync_open_tabs(app);
            crate::theme::apply_prefs_visuals(ctx, &app.session.prefs);
            app.flush_web_storage(true);
            if app.view.active_modal == Some(ActiveModal::Export) {
                crate::modal::close(app);
            }
            app.session.last_export_status = Some(format!(
                "Imported {} notebooks and {} trashed items from backup.",
                summary.imported_notebooks + summary.updated_notebooks,
                summary.imported_trashed
            ));
            app.view.pdf_import_error = None;
            app.blocking_transfer = None;
            ctx.request_repaint();
        }
        Err(err) => {
            app.session.last_export_status = Some(err.clone());
            app.view.pdf_import_error = Some(err.clone());
            fail_active_transfer(app, err);
            ctx.request_repaint();
        }
    }
}

fn fail_active_transfer(app: &mut PaperCraftApp, message: String) {
    if let Some(ref mut transfer) = app.blocking_transfer {
        if transfer.kind.is_storage_migration() {
            app.view.storage_status_feedback = Some((true, message.clone()));
        }
        transfer.phase = TransferPhase::Failed { message };
        transfer.close_blocked_notice = false;
    }
}

/// Renders the full-window frameless blocking transfer overlay matching the web splash layout.
pub(crate) fn show_overlay(app: &mut PaperCraftApp, ctx: &egui::Context, t: &Tokens) {
    let Some(ref transfer) = app.blocking_transfer else {
        return;
    };
    let full_rect = ctx.content_rect();
    if !full_rect.is_positive() {
        return;
    }
    let safe_rect = crate::safe_viewport_rect(app, ctx);
    let is_failed = transfer.is_failed();
    let error_msg = match &transfer.phase {
        TransferPhase::Failed { message } => Some(message.clone()),
        _ => None,
    };
    let title = transfer.kind.title();
    let subtitle = transfer.kind.subtitle().to_string();
    let fraction = transfer.progress.fraction.clamp(0.0, 1.0);
    let stage_label = transfer.progress.stage_label.clone();
    let detail_label = transfer.progress.detail_label.clone();
    let close_blocked_notice = transfer.close_blocked_notice;
    let blur_tex_id = transfer.blur_texture.as_ref().map(egui::TextureHandle::id);

    let mut dismiss_failed = false;

    egui::Area::new(egui::Id::unique("papercraft_blocking_transfer_overlay"))
        .order(egui::Order::Foreground)
        .fixed_pos(full_rect.min)
        .constrain(false)
        .default_size(full_rect.size())
        .fade_in(false)
        .interactable(true)
        .show(ctx, |ui| {
            let (_, bg_resp) = ui.allocate_exact_size(full_rect.size(), Sense::click_and_drag());
            let painter = ui.painter();

            // Paint a soft frosted backdrop when a blurred capture exists, or clean solid
            // theme canvas matching the web initial screen (no card frame or drop shadow).
            if let Some(tex_id) = blur_tex_id {
                painter.image(
                    tex_id,
                    full_rect,
                    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                    Color32::WHITE,
                );
                let veil_alpha = if t.is_dark { 222 } else { 228 };
                let veil = Color32::from_rgba_unmultiplied(
                    t.panel_bg.r(),
                    t.panel_bg.g(),
                    t.panel_bg.b(),
                    veil_alpha,
                );
                painter.rect_filled(full_rect, CornerRadius::ZERO, veil);
            } else {
                painter.rect_filled(full_rect, CornerRadius::ZERO, t.panel_bg);
            }
            let _ = bg_resp;

            let max_shell_w = (safe_rect.width() - 48.0).max(120.0);
            let shell_w = max_shell_w.min(480.0);
            let compact = shell_w < 340.0;
            let logo_size = if compact { 44.0 } else { 54.0 };
            let logo_gap = if compact { 12.0 } else { 16.0 };
            let title_col_w = (shell_w - logo_size - logo_gap).max(80.0);
            let title_size = if compact { 22.0 } else { 28.0 };
            let subtitle_size = if compact { 12.5 } else { 13.5 };
            let stage_size = if compact { 13.0 } else { 14.0 };
            let meta_size = 12.0;
            let header_to_body_gap = if is_failed { 20.0 } else { 28.0 };
            let bar_h = 7.0;

            // Pre-measure every text galley so the frameless shell is pixel-centered on frame 1.
            let mut title_job = egui::text::LayoutJob::single_section(
                title.to_string(),
                TextFormat {
                    font_id: FontId::new(
                        title_size,
                        FontFamily::Name(crate::BRAND_DISPLAY_FAMILY.into()),
                    ),
                    color: t.text,
                    extra_letter_spacing: -0.35,
                    ..Default::default()
                },
            );
            title_job.wrap.max_width = title_col_w;
            let title_galley = painter.layout_job(title_job);

            let mut subtitle_job = egui::text::LayoutJob::single_section(
                subtitle,
                TextFormat {
                    font_id: crate::theme::ui_medium_font(subtitle_size),
                    color: t.text_muted,
                    ..Default::default()
                },
            );
            subtitle_job.wrap = egui::text::TextWrapping {
                max_width: title_col_w,
                max_rows: 1,
                break_anywhere: false,
                overflow_character: Some('…'),
            };
            let subtitle_galley = painter.layout_job(subtitle_job);

            let title_sub_gap = 2.0;
            let title_group_h = title_galley.size().y + title_sub_gap + subtitle_galley.size().y;
            let header_h = logo_size.max(title_group_h);

            let origin_x = (safe_rect.center().x - shell_w * 0.5).round();

            if let Some(ref err) = error_msg {
                let mut err_job = egui::text::LayoutJob::single_section(
                    err.clone(),
                    TextFormat {
                        font_id: crate::theme::ui_regular_font(13.5),
                        color: t.danger_fg,
                        ..Default::default()
                    },
                );
                err_job.wrap.max_width = shell_w;
                let err_galley = painter.layout_job(err_job);
                let err_to_btn_gap = 20.0;
                let btn_h = crate::modal::ACTION_BUTTON_HEIGHT;
                let total_h =
                    header_h + header_to_body_gap + err_galley.size().y + err_to_btn_gap + btn_h;
                let origin_y = (safe_rect.center().y - total_h * 0.5)
                    .clamp(
                        safe_rect.top() + 16.0,
                        (safe_rect.bottom() - total_h - 16.0).max(safe_rect.top() + 16.0),
                    )
                    .round();

                let header_rect =
                    Rect::from_min_size(pos2(origin_x, origin_y), Vec2::new(shell_w, header_h));
                let logo_rect = Rect::from_min_size(
                    pos2(header_rect.left(), header_rect.center().y - logo_size * 0.5),
                    Vec2::splat(logo_size),
                );
                paint_icon(
                    painter,
                    Rect::from_center_size(logo_rect.center(), Vec2::splat(logo_size * 0.78)),
                    Icon::AlertCircle,
                    t.danger_fg,
                );
                let text_x = logo_rect.right() + logo_gap;
                let text_top = header_rect.center().y - title_group_h * 0.5;
                let title_h = title_galley.size().y;
                painter.galley(pos2(text_x, text_top), title_galley, t.text);
                painter.galley(
                    pos2(text_x, text_top + title_h + title_sub_gap),
                    subtitle_galley,
                    t.text_muted,
                );

                let err_y = header_rect.bottom() + header_to_body_gap;
                let err_h = err_galley.size().y;
                painter.galley(pos2(origin_x, err_y), err_galley, t.danger_fg);

                let btn_rect = Rect::from_min_size(
                    pos2(origin_x, err_y + err_h + err_to_btn_gap),
                    Vec2::new(shell_w, btn_h),
                );
                ui.scope_builder(
                    egui::UiBuilder::new()
                        .id_salt("papercraft_transfer_failed_close_scope")
                        .max_rect(btn_rect)
                        .layout(egui::Layout::right_to_left(egui::Align::Center)),
                    |ui| {
                        if primary_action_button(ui, "Close", true, t).clicked() {
                            dismiss_failed = true;
                        }
                    },
                );
            } else {
                let stage_fg = crate::motion::lerp_color(t.text, t.text_muted, 0.30);
                let mut stage_job = egui::text::LayoutJob::single_section(
                    stage_label,
                    TextFormat {
                        font_id: crate::theme::ui_medium_font(stage_size),
                        color: stage_fg,
                        ..Default::default()
                    },
                );
                stage_job.wrap.max_width = shell_w;
                let stage_galley = painter.layout_job(stage_job);

                let (footer_text, footer_fg) = if close_blocked_notice {
                    (
                        "Please wait until this transfer finishes before closing PaperCraft.",
                        t.warning_fg,
                    )
                } else {
                    (
                        "Keep this window open while files are being processed.",
                        t.text_muted,
                    )
                };

                let detail_galley = (!detail_label.is_empty()).then(|| {
                    painter.layout_no_wrap(
                        detail_label,
                        crate::theme::ui_medium_font(meta_size),
                        t.text_muted,
                    )
                });
                let footer_single_galley = painter.layout_no_wrap(
                    footer_text.to_string(),
                    crate::theme::ui_medium_font(meta_size),
                    footer_fg,
                );
                let footer_min_gap = 16.0;
                let single_row_footer = match &detail_galley {
                    Some(dg) => {
                        footer_single_galley.size().x + footer_min_gap + dg.size().x <= shell_w
                    }
                    None => footer_single_galley.size().x <= shell_w,
                };
                let (footer_galley, stack_detail_above) = if single_row_footer {
                    (footer_single_galley, false)
                } else {
                    let mut footer_job = egui::text::LayoutJob::single_section(
                        footer_text.to_string(),
                        TextFormat {
                            font_id: crate::theme::ui_medium_font(meta_size),
                            color: footer_fg,
                            ..Default::default()
                        },
                    );
                    footer_job.wrap.max_width = shell_w;
                    (painter.layout_job(footer_job), detail_galley.is_some())
                };
                let stacked_gap = 4.0;
                let footer_h = if stack_detail_above {
                    detail_galley
                        .as_ref()
                        .map_or(0.0, |dg| dg.size().y + stacked_gap)
                        + footer_galley.size().y
                } else {
                    footer_galley
                        .size()
                        .y
                        .max(detail_galley.as_ref().map_or(0.0, |dg| dg.size().y))
                };

                let stage_to_bar_gap = 10.0;
                let bar_to_footer_gap = 12.0;
                let total_h = header_h
                    + header_to_body_gap
                    + stage_galley.size().y
                    + stage_to_bar_gap
                    + bar_h
                    + bar_to_footer_gap
                    + footer_h;
                let origin_y = (safe_rect.center().y - total_h * 0.5)
                    .clamp(
                        safe_rect.top() + 16.0,
                        (safe_rect.bottom() - total_h - 16.0).max(safe_rect.top() + 16.0),
                    )
                    .round();

                let header_rect =
                    Rect::from_min_size(pos2(origin_x, origin_y), Vec2::new(shell_w, header_h));
                let logo_rect = Rect::from_min_size(
                    pos2(header_rect.left(), header_rect.center().y - logo_size * 0.5),
                    Vec2::splat(logo_size),
                );
                crate::home::paint_brand_logo_badge(painter, ctx, logo_rect, t);

                let text_x = logo_rect.right() + logo_gap;
                let text_top = header_rect.center().y - title_group_h * 0.5;
                let title_h = title_galley.size().y;
                painter.galley(pos2(text_x, text_top), title_galley, t.text);
                painter.galley(
                    pos2(text_x, text_top + title_h + title_sub_gap),
                    subtitle_galley,
                    t.text_muted,
                );

                let stage_y = header_rect.bottom() + header_to_body_gap;
                let stage_h = stage_galley.size().y;
                painter.galley(pos2(origin_x, stage_y), stage_galley, stage_fg);

                let bar_rect = Rect::from_min_size(
                    pos2(origin_x, stage_y + stage_h + stage_to_bar_gap),
                    Vec2::new(shell_w, bar_h),
                );
                paint_minimalist_progress_bar(painter, bar_rect, fraction, t);

                let footer_y = bar_rect.bottom() + bar_to_footer_gap;
                if stack_detail_above {
                    let mut y = footer_y;
                    if let Some(dg) = detail_galley {
                        let dh = dg.size().y;
                        painter.galley(pos2(origin_x, y), dg, t.text_muted);
                        y += dh + stacked_gap;
                    }
                    painter.galley(pos2(origin_x, y), footer_galley, footer_fg);
                } else {
                    let row_center_y = footer_y + footer_h * 0.5;
                    let fg_h = footer_galley.size().y;
                    painter.galley(
                        pos2(origin_x, row_center_y - fg_h * 0.5),
                        footer_galley,
                        footer_fg,
                    );
                    if let Some(dg) = detail_galley {
                        let dw = dg.size().x;
                        let dh = dg.size().y;
                        painter.galley(
                            pos2(origin_x + shell_w - dw, row_center_y - dh * 0.5),
                            dg,
                            t.text_muted,
                        );
                    }
                }
            }
        });

    if dismiss_failed {
        app.blocking_transfer = None;
        ctx.request_repaint();
    }
}

fn paint_minimalist_progress_bar(painter: &egui::Painter, rect: Rect, fraction: f32, t: &Tokens) {
    let radius = CornerRadius::same(4);
    let track = if t.is_dark {
        crate::motion::lerp_color(t.panel_bg, t.text, 0.14)
    } else {
        crate::motion::lerp_color(t.panel_bg, t.text, 0.10)
    };
    painter.rect_filled(rect, radius, track);

    let clamped = fraction.clamp(0.03, 1.0);
    let fill_w = (rect.width() * clamped).clamp(rect.height(), rect.width());
    let fill_rect = Rect::from_min_max(rect.min, Pos2::new(rect.min.x + fill_w, rect.max.y));
    painter.rect_filled(fill_rect, radius, t.accent);
}

/// Renders the body of [`ActiveModal::StorageFolderConflict`].
pub(crate) fn render_conflict_modal_body(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    t: &Tokens,
) -> bool {
    let Some(conflict) = app.view.pending_storage_conflict.as_ref() else {
        return true;
    };
    ui.add(
        egui::Label::new(
            RichText::new("The selected folder already contains PaperCraft notebooks:")
                .size(13.0)
                .color(t.text),
        )
        .wrap(),
    );
    ui.add_space(8.0);
    crate::inspector::recessed_well_frame(t).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.add(
            egui::Label::new(crate::theme::ui_label_strong(
                &conflict.target_display,
                12.5,
                t.text,
            ))
            .wrap(),
        );
        ui.add_space(4.0);
        let nb_noun = if conflict.summary.notebook_count == 1 {
            "notebook"
        } else {
            "notebooks"
        };
        let mut counts = format!("{} {nb_noun}", conflict.summary.notebook_count);
        if conflict.summary.trash_count > 0 {
            counts.push_str(&format!(" · {} in Trash", conflict.summary.trash_count));
        }
        ui.label(crate::theme::ui_caption(&counts, t.text_muted));
        if !conflict.summary.sample_titles.is_empty() {
            ui.add_space(4.0);
            let preview = conflict.summary.sample_titles.join(", ");
            ui.add(
                egui::Label::new(crate::theme::ui_caption(
                    format!("Includes: {preview}"),
                    t.text_muted,
                ))
                .wrap(),
            );
        }
    });
    ui.add_space(10.0);
    ui.add(
        egui::Label::new(
            RichText::new(
                "Choose Open Existing Library to switch directly to the files already in that folder, or Merge Libraries to copy your current notebooks into it without overwriting any files.",
            )
            .size(12.0)
            .color(t.text_muted),
        )
        .wrap(),
    );
    false
}

/// Renders the footer of [`ActiveModal::StorageFolderConflict`].
pub(crate) fn render_conflict_modal_footer(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    t: &Tokens,
) -> bool {
    let mut chosen_policy: Option<DestinationConflictPolicy> = None;
    let mut cancel = false;

    ui.horizontal(|ui| {
        if secondary_action_button(ui, "Cancel", true, t).clicked() {
            cancel = true;
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if primary_action_button(ui, "Merge Libraries", true, t)
                .on_hover_text(
                    "Copy your current notebooks into the chosen folder alongside the existing ones",
                )
                .clicked()
            {
                chosen_policy = Some(DestinationConflictPolicy::Merge);
            }
            if secondary_action_button(ui, "Open Existing Library", true, t)
                .on_hover_text("Link directly to the notebooks already stored in that folder")
                .clicked()
            {
                chosen_policy = Some(DestinationConflictPolicy::LinkExisting);
            }
        });
    });

    if let Some(policy) = chosen_policy {
        if let Some(conflict) = app.view.pending_storage_conflict.take() {
            let ctx = ui.ctx().clone();
            start_storage_migration_flow(
                app,
                conflict.target_location,
                policy,
                conflict.is_restore_default,
                &ctx,
            );
        }
        return true;
    }
    if cancel {
        app.view.pending_storage_conflict = None;
        return true;
    }
    false
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::{PaperCraftApp, PlatformHooks, SettingsTab, WebStorageStatus};
    use papercraft_engine::Session;
    use serde_json::json;

    struct TempDirGuard(PathBuf);
    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn temp_dir(label: &str) -> TempDirGuard {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let p = std::env::temp_dir().join(format!(
            "papercraft_ui_transfer_{label}_{}_{nanos}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&p);
        TempDirGuard(p)
    }

    #[test]
    fn blurred_backdrop_image_downsamples_safely_and_handles_empty() {
        let empty = ColorImage::new([0, 0], Vec::new());
        assert!(build_blurred_backdrop_image(&empty).is_none());

        let mut pixels = vec![Color32::from_rgb(20, 40, 80); 640 * 480];
        for y in 100..200 {
            for x in 100..200 {
                pixels[y * 640 + x] = Color32::from_rgb(240, 220, 180);
            }
        }
        let img = ColorImage::new([640, 480], pixels);
        let blurred = build_blurred_backdrop_image(&img).expect("blur output");
        assert!(blurred.size[0] <= BLUR_MAX_DIM);
        assert!(blurred.size[1] <= BLUR_MAX_DIM);
        assert_eq!(blurred.pixels.len(), blurred.size[0] * blurred.size[1]);
    }

    #[test]
    fn blocking_transfer_overlay_blocks_close_back_and_account_switching_until_resolved() {
        let ctx = egui::Context::default();
        let dir = temp_dir("overlay_block");
        let mut session = Session::open_desktop_library(dir.0.clone());
        session
            .execute(
                "profile.completeFirstAccess",
                &json!({ "nickname": "Alice" }),
            )
            .unwrap();
        let other = session.create_local_profile("Bob", false).unwrap();

        let mut app = PaperCraftApp::new(session, PlatformHooks::default());
        app.blocking_transfer = Some(BlockingTransferState::new_waiting_for_test(
            TransferKind::FolderMigration {
                target_label: "D:\\MyNotes".to_string(),
            },
            StorageLocation::CustomPath {
                path: dir.0.join("custom"),
            },
        ));
        assert!(app.is_blocking_transfer_active());
        assert!(app.has_unflushed_web_session_work());

        // System back is consumed and raises the close-blocked notice.
        assert!(app.handle_system_back(&ctx));
        assert!(
            app.blocking_transfer
                .as_ref()
                .is_some_and(|t| t.close_blocked_notice)
        );

        // Account switching is blocked during an active transfer.
        assert!(
            crate::sync_worker::switch_to_local_account_clean(
                &mut app,
                &ctx,
                &other.local_profile_id
            )
            .is_err()
        );
        assert!(
            crate::sync_worker::create_local_account_and_switch(&mut app, &ctx, "Charlie").is_err()
        );

        // Render a frame with close_requested = true and verify CancelClose is emitted.
        let mut raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1024.0, 720.0))),
            ..Default::default()
        };
        raw.viewports
            .entry(egui::ViewportId::ROOT)
            .or_default()
            .events
            .push(egui::ViewportEvent::Close);
        let mut full_out = ctx.run_ui(raw, |ui| {
            app.show_ui(ui);
        });
        let cancel_sent = full_out
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .is_some_and(|vo| {
                vo.commands
                    .iter()
                    .any(|cmd| matches!(cmd, egui::ViewportCommand::CancelClose))
            });
        full_out.textures_delta.clear();
        assert!(
            cancel_sent,
            "active blocking transfer must cancel accidental window close"
        );

        // Failed state allows dismissal and no longer blocks window close.
        app.blocking_transfer = Some(BlockingTransferState::new_failed_for_test(
            TransferKind::RestoreDefault,
            "Simulated write failure".to_string(),
        ));
        assert!(
            !app.blocking_transfer
                .as_ref()
                .unwrap()
                .blocks_window_close()
        );
        let mut out2 = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1024.0, 720.0))),
                ..Default::default()
            },
            |ui| {
                app.show_ui(ui);
            },
        );
        out2.textures_delta.clear();
    }

    #[test]
    fn system_tab_and_conflict_modal_render_cleanly_on_desktop_and_web_sandbox() {
        let ctx = egui::Context::default();
        let dir = temp_dir("system_tab");
        let mut session = Session::open_desktop_library(dir.0.clone());
        session
            .execute(
                "profile.completeFirstAccess",
                &json!({ "nickname": "Alice" }),
            )
            .unwrap();
        let hooks = PlatformHooks {
            storage_folder_picker_supported: true,
            ..PlatformHooks::default()
        };
        let mut desktop_app = PaperCraftApp::new(session, hooks);
        desktop_app.view.inspector_open = true;
        desktop_app.view.settings_tab = SettingsTab::System;
        let mut out_desktop = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0))),
                ..Default::default()
            },
            |ui| {
                desktop_app.show_ui(ui);
            },
        );
        out_desktop.textures_delta.clear();

        // Conflict modal renders populated library choices cleanly.
        desktop_app.view.pending_storage_conflict = Some(PendingStorageConflict {
            target_location: StorageLocation::CustomPath {
                path: dir.0.join("existing_lib"),
            },
            target_display: dir.0.join("existing_lib").display().to_string(),
            summary: PopulatedFolderSummary {
                notebook_count: 3,
                trash_count: 1,
                has_prefs: true,
                has_manifest: true,
                manifest_owner: None,
                manifest_server_url: None,
                sample_titles: vec!["Biology".to_string(), "Physics".to_string()],
                encrypted_notebook_count: 0,
            },
            is_restore_default: false,
        });
        crate::modal::open(&mut desktop_app, ActiveModal::StorageFolderConflict);
        let mut out_conflict = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0))),
                ..Default::default()
            },
            |ui| {
                desktop_app.show_ui(ui);
            },
        );
        out_conflict.textures_delta.clear();

        // Web sandbox renders clean informational storage card without folder picker controls.
        let web_session = Session::open_web_cache(None);
        let mut web_app = PaperCraftApp::new(web_session, PlatformHooks::default());
        web_app.web_storage_status = Some(WebStorageStatus::default());
        web_app.view.inspector_open = true;
        web_app.view.settings_tab = SettingsTab::System;
        let mut out_web = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0))),
                ..Default::default()
            },
            |ui| {
                web_app.show_ui(ui);
            },
        );
        out_web.textures_delta.clear();
    }

    #[test]
    fn transfer_overlay_is_frameless_shadowless_and_aligned_like_web_splash() {
        let dir = temp_dir("frameless_splash");
        for theme in [
            papercraft_doc::UiTheme::Light,
            papercraft_doc::UiTheme::Dark,
        ] {
            let ctx = egui::Context::default();
            let mut session = Session::open_desktop_library(dir.0.clone());
            session
                .execute(
                    "profile.completeFirstAccess",
                    &json!({ "nickname": "Alice" }),
                )
                .unwrap();
            session.prefs.theme = theme;
            let mut app = PaperCraftApp::new(session, PlatformHooks::default());
            let (_keep_tx, rx) = mpsc::channel();
            app.blocking_transfer = Some(BlockingTransferState::new(
                TransferKind::PackageBackupImport {
                    file_name: "notes-backup.pcraftpkg".to_string(),
                },
                TransferPhase::RunningBackupImport { rx },
                TransferProgressView {
                    fraction: 0.55,
                    stage_label: "Verifying notebooks and preferences...".to_string(),
                    detail_label: "56.8 MB · 55%".to_string(),
                },
            ));

            let viewport = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0));
            // Frame 1 completes egui::Area's initial sizing pass and installs fonts.
            let mut warmup = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(viewport),
                    time: Some(0.1),
                    ..Default::default()
                },
                |ui| {
                    app.show_ui(ui);
                },
            );
            warmup.textures_delta.clear();
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(viewport),
                    time: Some(0.2),
                    ..Default::default()
                },
                |ui| {
                    app.show_ui(ui);
                },
            );
            let shapes = std::mem::take(&mut out.shapes);
            out.textures_delta.clear();

            // Collect only shapes emitted from the overlay's full-viewport backdrop onward.
            let mut seen_backdrop = false;
            let mut rects = Vec::new();
            let mut text_rects: Vec<(String, Rect)> = Vec::new();
            fn visit(
                shape: &egui::Shape,
                viewport: Rect,
                seen_backdrop: &mut bool,
                rects: &mut Vec<(Rect, Color32, egui::Stroke, f32)>,
                texts: &mut Vec<(String, Rect)>,
            ) {
                match shape {
                    egui::Shape::Rect(r) => {
                        if r.rect == viewport && r.stroke.width == 0.0 && r.blur_width == 0.0 {
                            *seen_backdrop = true;
                            rects.clear();
                            texts.clear();
                        } else if *seen_backdrop {
                            rects.push((r.rect, r.fill, r.stroke, r.blur_width));
                        }
                    }
                    egui::Shape::Text(t) if *seen_backdrop => {
                        texts.push((
                            t.galley.text().to_string(),
                            Rect::from_min_size(t.pos, t.galley.size()),
                        ));
                    }
                    egui::Shape::Vec(items) => {
                        for s in items {
                            visit(s, viewport, seen_backdrop, rects, texts);
                        }
                    }
                    _ => {}
                }
            }
            for cs in &shapes {
                visit(
                    &cs.shape,
                    viewport,
                    &mut seen_backdrop,
                    &mut rects,
                    &mut text_rects,
                );
            }
            assert!(
                seen_backdrop,
                "{theme:?}: expected blocking transfer overlay full-viewport backdrop rect"
            );

            // No floating card border or drop shadow anywhere in the overlay layer.
            let bordered_or_shadowed: Vec<_> = rects
                .iter()
                .filter(|(_, _, stroke, blur)| {
                    *blur > 0.0 || (stroke.width > 0.0 && stroke.color != Color32::TRANSPARENT)
                })
                .collect();
            assert!(
                bordered_or_shadowed.is_empty(),
                "{theme:?}: transfer overlay must have no card frame or shadow, found {bordered_or_shadowed:?}"
            );

            let find = |needle: &str| {
                text_rects
                    .iter()
                    .find(|(s, _)| s == needle)
                    .map(|(_, r)| *r)
                    .unwrap_or_else(|| {
                        panic!("{theme:?}: missing text '{needle}' in {text_rects:?}")
                    })
            };

            let title_r = find("Importing Backup");
            let sub_r = find("notes-backup.pcraftpkg");
            let stage_r = find("Verifying notebooks and preferences...");
            let footer_r = find("Keep this window open while files are being processed.");
            let detail_r = find("56.8 MB · 55%");

            // Progress bar track sits just below stage_r and above footer_r.
            let bar_r = rects
                .iter()
                .find(|(r, _, _, _)| (6.0..=8.0).contains(&r.height()) && r.width() >= 400.0)
                .map(|(r, _, _, _)| *r)
                .expect("progress bar track rect");

            assert!(
                (title_r.left() - sub_r.left()).abs() <= 1.0,
                "{theme:?}: title and subtitle must share left edge"
            );
            assert!(
                (stage_r.left() - bar_r.left()).abs() <= 1.0
                    && (footer_r.left() - bar_r.left()).abs() <= 1.0
                    && (detail_r.right() - bar_r.right()).abs() <= 1.5,
                "{theme:?}: stage/footer/detail must align to progress bar edges"
            );
            assert!(
                (footer_r.center().y - detail_r.center().y).abs() <= 2.0,
                "{theme:?}: footer and detail readout must sit on the same row (footer={footer_r:?}, detail={detail_r:?})"
            );
            assert!(
                bar_r.top() - stage_r.bottom() <= 16.0 && footer_r.top() - bar_r.bottom() <= 20.0,
                "{theme:?}: tight web-splash vertical rhythm expected (stage={stage_r:?}, bar={bar_r:?}, footer={footer_r:?})"
            );
            let group_center_y = (title_r.top().min(bar_r.top()) + footer_r.bottom()) * 0.5;
            assert!(
                (group_center_y - viewport.center().y).abs() <= 18.0,
                "{theme:?}: overlay content must be vertically centered (group_center_y={group_center_y}, viewport_center={})",
                viewport.center().y
            );
            assert!(
                (bar_r.center().x - viewport.center().x).abs() <= 2.0,
                "{theme:?}: overlay content must be horizontally centered"
            );
        }

        // Narrow viewport stacks detail_label cleanly above wrapped footer text without overflow.
        let ctx = egui::Context::default();
        let mut session = Session::open_desktop_library(dir.0.clone());
        session
            .execute(
                "profile.completeFirstAccess",
                &json!({ "nickname": "Alice" }),
            )
            .unwrap();
        let mut app = PaperCraftApp::new(session, PlatformHooks::default());
        let (_keep_tx_narrow, rx_narrow) = mpsc::channel();
        app.blocking_transfer = Some(BlockingTransferState::new(
            TransferKind::PackageBackupImport {
                file_name: "very-long-backup-archive-name-for-mobile-layout.pcraftpkg".to_string(),
            },
            TransferPhase::RunningBackupImport { rx: rx_narrow },
            TransferProgressView {
                fraction: 0.55,
                stage_label: "Verifying notebooks and preferences...".to_string(),
                detail_label: "56.8 MB · 55%".to_string(),
            },
        ));
        let narrow = Rect::from_min_size(Pos2::ZERO, Vec2::new(320.0, 640.0));
        let mut warmup_narrow = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(narrow),
                time: Some(0.1),
                ..Default::default()
            },
            |ui| {
                app.show_ui(ui);
            },
        );
        warmup_narrow.textures_delta.clear();
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(narrow),
                time: Some(0.2),
                ..Default::default()
            },
            |ui| {
                app.show_ui(ui);
            },
        );
        let shapes_narrow = std::mem::take(&mut out.shapes);
        out.textures_delta.clear();
        let mut seen_narrow_backdrop = false;
        let mut detail_r = None;
        let mut footer_r = None;
        fn visit_narrow(
            shape: &egui::Shape,
            viewport: Rect,
            seen_backdrop: &mut bool,
            detail_r: &mut Option<Rect>,
            footer_r: &mut Option<Rect>,
        ) {
            match shape {
                egui::Shape::Rect(r)
                    if r.rect == viewport && r.stroke.width == 0.0 && r.blur_width == 0.0 =>
                {
                    *seen_backdrop = true;
                    *detail_r = None;
                    *footer_r = None;
                }
                egui::Shape::Text(t) if *seen_backdrop => {
                    let r = Rect::from_min_size(t.pos, t.galley.size());
                    if t.galley.text() == "56.8 MB · 55%" {
                        *detail_r = Some(r);
                    } else if t.galley.text().starts_with("Keep this window open") {
                        *footer_r = Some(r);
                    }
                }
                egui::Shape::Vec(items) => {
                    for s in items {
                        visit_narrow(s, viewport, seen_backdrop, detail_r, footer_r);
                    }
                }
                _ => {}
            }
        }
        for cs in &shapes_narrow {
            visit_narrow(
                &cs.shape,
                narrow,
                &mut seen_narrow_backdrop,
                &mut detail_r,
                &mut footer_r,
            );
        }
        assert!(seen_narrow_backdrop, "narrow overlay backdrop rect");
        let detail_r = detail_r.expect("detail readout on narrow viewport");
        let footer_r = footer_r.expect("footer notice on narrow viewport");
        assert!(
            footer_r.top() >= detail_r.bottom(),
            "narrow viewport should stack footer below detail readout (detail={detail_r:?}, footer={footer_r:?})"
        );
        assert!(
            footer_r.right() <= narrow.right() && detail_r.right() <= narrow.right(),
            "narrow viewport text must stay inside viewport bounds"
        );
    }
}

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

mod graphics;
#[cfg(not(target_os = "windows"))]
mod unix_platform;
mod window_state;

use std::ffi::OsString;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
#[cfg(target_os = "windows")]
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

const DIAGNOSTIC_LOG_FILE: &str = "papercraft.log";
const MAX_DIAGNOSTIC_LOG_BYTES: u64 = 256 * 1024;
const MAX_LOG_LINE_CHARS: usize = 2048;
const STARTUP_LOCK_WAIT_DEFAULT: std::time::Duration = std::time::Duration::from_millis(2000);
const STARTUP_LOCK_WAIT_AFTER_UPDATE: std::time::Duration = std::time::Duration::from_secs(5);

fn is_update_relaunch_launch<I, S>(args: I) -> bool
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    args.into_iter()
        .skip(1)
        .any(|arg| arg.as_ref() == papercraft_updater::UPDATE_RELAUNCH_ARG)
}

fn should_run_startup_updater_cleanup(is_dev: bool, is_update_relaunch: bool) -> bool {
    !is_dev || is_update_relaunch
}

pub(crate) fn sync_desktop_shortcut_for_build(
    is_dev: bool,
    enabled: bool,
) -> Result<String, String> {
    if is_dev {
        return Err(
            "Desktop shortcuts are disabled in development builds so your installed PaperCraft shortcut is not overwritten."
                .to_string(),
        );
    }
    papercraft_updater::sync_desktop_shortcut(papercraft_updater::AppId::PaperCraft, enabled)
        .map(|outcome| outcome.status_message())
}

fn startup_workspace_lock_wait(
    is_update_relaunch: bool,
    previous_binary_still_running: bool,
) -> std::time::Duration {
    if is_update_relaunch || previous_binary_still_running {
        STARTUP_LOCK_WAIT_AFTER_UPDATE
    } else {
        STARTUP_LOCK_WAIT_DEFAULT
    }
}

fn parse_startup_open_files<I, S>(args: I) -> Vec<PathBuf>
where
    I: IntoIterator<Item = S>,
    S: Into<OsString>,
{
    let mut out = Vec::new();
    let mut after_terminator = false;
    let mut iter = args.into_iter().skip(1);
    while let Some(raw_arg) = iter.next() {
        let os_arg: OsString = raw_arg.into();
        if after_terminator {
            if !os_arg.is_empty() {
                out.push(PathBuf::from(os_arg));
            }
            continue;
        }
        let lossy = os_arg.to_string_lossy();
        if lossy == "--" {
            after_terminator = true;
            continue;
        }
        if lossy == "--graphics" || lossy == "--probe-graphics" {
            let _ = iter.next();
            continue;
        }
        if lossy.starts_with("--graphics=")
            || lossy.starts_with("--probe-graphics=")
            || lossy == "--software"
            || lossy == papercraft_updater::UPDATE_RELAUNCH_ARG
            || lossy == papercraft_updater::AUTOSTART_ARG
        {
            continue;
        }
        if lossy.starts_with('-') {
            continue;
        }
        if !os_arg.is_empty() {
            out.push(PathBuf::from(os_arg));
        }
    }
    out
}

fn absolutize_startup_paths(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    let cwd = std::env::current_dir().ok();
    paths
        .into_iter()
        .map(|p| {
            if p.is_absolute() {
                p
            } else if let Some(ref base) = cwd {
                base.join(p)
            } else {
                p
            }
        })
        .collect()
}

type RepaintWakerSlot = Arc<Mutex<Option<Arc<dyn Fn() + Send + Sync>>>>;

#[cfg(any(target_os = "windows", test))]
fn fnv1a_64_with_offset(bytes: &[u8], offset: u64) -> u64 {
    const FNV_PRIME: u64 = 0x0000_0100_0000_01B3;
    let mut hash = offset;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash
}

#[cfg(any(target_os = "windows", test))]
fn single_instance_key_for_library_dir(dir: Option<&Path>) -> String {
    let normalized = dir.map_or_else(
        || "default".to_string(),
        |p| {
            p.to_string_lossy()
                .replace('/', "\\")
                .trim_end_matches('\\')
                .to_ascii_lowercase()
        },
    );
    let bytes = normalized.as_bytes();
    let h1 = fnv1a_64_with_offset(bytes, 0xCBF2_9CE4_8422_2325);
    let h2 = fnv1a_64_with_offset(bytes, 0x8422_2325_CBF2_9CE4);
    format!("{h1:016x}{h2:016x}")
}

fn sanitize_log_line(raw: &str) -> String {
    let mut out = String::new();
    for ch in raw.chars() {
        if out.chars().count() >= MAX_LOG_LINE_CHARS {
            break;
        }
        if matches!(ch, '\r' | '\n' | '\t') || ch.is_control() {
            if !out.ends_with(' ') {
                out.push(' ');
            }
        } else {
            out.push(ch);
        }
    }
    out.trim().to_string()
}

fn append_diagnostic_log(dir: Option<&Path>, kind: &str, details: &str) {
    let Some(dir) = dir else {
        return;
    };
    let _ = std::fs::create_dir_all(dir);
    let log_path = dir.join(DIAGNOSTIC_LOG_FILE);
    let too_large =
        std::fs::metadata(&log_path).is_ok_and(|meta| meta.len() >= MAX_DIAGNOSTIC_LOG_BYTES);
    let mut opts = std::fs::OpenOptions::new();
    opts.create(true).write(true);
    if too_large {
        opts.truncate(true);
    } else {
        opts.append(true);
    }
    let Ok(mut file) = opts.open(&log_path) else {
        return;
    };
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    let clean = sanitize_log_line(details);
    let _ = writeln!(file, "[{now_ms}] [{kind}] {clean}");
}

fn panic_payload_text(info: &std::panic::PanicHookInfo<'_>) -> String {
    let payload = if let Some(s) = info.payload().downcast_ref::<&str>() {
        (*s).to_string()
    } else if let Some(s) = info.payload().downcast_ref::<String>() {
        s.clone()
    } else {
        "unknown panic payload".to_string()
    };
    match info.location() {
        Some(loc) => format!(
            "{payload} at {}:{}:{}",
            loc.file(),
            loc.line(),
            loc.column()
        ),
        None => payload,
    }
}

fn install_panic_logger(library_dir: Option<PathBuf>) {
    let Some(dir) = library_dir else {
        return;
    };
    let prev_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let msg = panic_payload_text(info);
        append_diagnostic_log(Some(&dir), "panic", &msg);
        prev_hook(info);
    }));
}

use papercraft_engine::Session;
#[cfg(target_os = "windows")]
use papercraft_tablet::win_ink::{WinPointerKind, WinTouchClass, WinTouchPhase};
#[cfg(target_os = "windows")]
use papercraft_ui_egui::ClipboardImagePayload;
#[cfg(target_os = "windows")]
use papercraft_ui_egui::stylus::{
    PenSample, PlatformTouchClass, PlatformTouchTransition, PlatformTouchTransitionKind,
    PointerDeviceKind,
};
#[cfg(target_os = "windows")]
use papercraft_ui_egui::{
    FileDialogKind, PickedFolderEvent, PickedOpenFile, PreparedPrintSession, PrintDestinationKind,
    PrintPdfPayload,
};
use papercraft_ui_egui::{PaperCraftApp, PlatformHooks};

fn desktop_disk_space_probe() -> papercraft_engine::DiskSpaceProbeFn {
    #[cfg(target_os = "windows")]
    {
        Arc::new(papercraft_tablet::windows::available_disk_space_bytes)
    }
    #[cfg(target_os = "linux")]
    {
        Arc::new(papercraft_tablet::linux::available_disk_space_bytes)
    }
    #[cfg(target_os = "macos")]
    {
        Arc::new(papercraft_tablet::macos::available_disk_space_bytes)
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
    {
        Arc::new(|_| None)
    }
}

pub(crate) fn remember_parent_dir(slot: &Mutex<Option<PathBuf>>, path: &Path) {
    if let Some(parent) = path.parent()
        && let Ok(mut guard) = slot.lock()
    {
        *guard = Some(parent.to_path_buf());
    }
}

pub(crate) fn cached_dir(slot: &Mutex<Option<PathBuf>>) -> Option<PathBuf> {
    slot.lock().ok().and_then(|guard| guard.clone())
}

pub(crate) fn is_safe_external_url(url: &str) -> bool {
    let trimmed = url.trim();
    !trimmed.is_empty()
        && trimmed.len() <= 2048
        && !trimmed.chars().any(|c| c.is_control() || c.is_whitespace())
        && (trimmed.starts_with("https://")
            || trimmed.starts_with("http://")
            || trimmed.starts_with("mailto:"))
}

#[cfg(target_os = "windows")]
fn install_platform_hooks() -> (Option<papercraft_tablet::windows::Monitor>, PlatformHooks) {
    let monitor = match papercraft_tablet::windows::Monitor::install() {
        Ok(m) => {
            log::info!(
                "Installed Windows Ink pointer monitor (tracks_leave={})",
                m.tracks_leave()
            );
            Some(m)
        }
        Err(err) => {
            log::warn!("Windows Ink monitor unavailable, falling back to pointer input: {err}");
            None
        }
    };

    let last_dir: Arc<Mutex<Option<PathBuf>>> = Arc::new(Mutex::new(None));
    let save_dir = Arc::clone(&last_dir);
    let open_dir = Arc::clone(&last_dir);
    let open_multi_dir = Arc::clone(&last_dir);
    let image_dir = Arc::clone(&last_dir);

    let hooks = PlatformHooks {
        tablet_poll: Some(Box::new(|| {
            papercraft_tablet::windows::drain_samples()
                .into_iter()
                .map(|s| PenSample {
                    pressure: s.pressure,
                    tilt_x: s.tilt_x,
                    tilt_y: s.tilt_y,
                    rotation: s.rotation,
                    eraser: s.eraser,
                    barrel: s.barrel,
                    barrel_secondary: s.barrel_secondary,
                    time_ms: s.time_ms,
                })
                .collect()
        })),
        pen_pointer_id: Some(Box::new(papercraft_tablet::windows::pen_pointer_id)),
        pen_in_proximity: Some(Box::new(papercraft_tablet::windows::pen_in_proximity)),
        pen_in_contact: Some(Box::new(papercraft_tablet::windows::pen_in_contact)),
        hover_pen_pointer_id: Some(Box::new(papercraft_tablet::windows::hover_pen_pointer_id)),
        pointer_device_kind: Some(Box::new(
            || match papercraft_tablet::windows::pointer_device_kind() {
                WinPointerKind::Unknown => PointerDeviceKind::Unknown,
                WinPointerKind::Mouse => PointerDeviceKind::Mouse,
                WinPointerKind::Pen => PointerDeviceKind::Pen,
                WinPointerKind::Touch => PointerDeviceKind::Touch,
                WinPointerKind::Touchpad => PointerDeviceKind::Touchpad,
            },
        )),
        touch_transitions: Some(Box::new(|| {
            papercraft_tablet::windows::drain_touch_transitions()
                .into_iter()
                .map(|tr| PlatformTouchTransition {
                    pointer_id: tr.pointer_id,
                    kind: match tr.phase {
                        WinTouchPhase::Start => PlatformTouchTransitionKind::Start,
                        WinTouchPhase::End => PlatformTouchTransitionKind::End,
                        WinTouchPhase::Cancel => PlatformTouchTransitionKind::Cancel,
                    },
                    class: match tr.class {
                        WinTouchClass::Pen => PlatformTouchClass::Pen,
                        WinTouchClass::NonPen => PlatformTouchClass::NonPen,
                    },
                    pos_px: None,
                })
                .collect()
        })),
        pen_end: Some(Box::new(papercraft_tablet::windows::pen_end)),
        barrel_down: Some(Box::new(papercraft_tablet::windows::is_barrel_button_down)),
        secondary_barrel_down: Some(Box::new(
            papercraft_tablet::windows::is_secondary_barrel_button_down,
        )),
        priority_button: Some(Box::new(papercraft_tablet::windows::priority_button)),
        had_pen_contact_in_frame: Some(Box::new(
            papercraft_tablet::windows::take_had_contact_in_frame,
        )),
        barrel_press_count: Some(Box::new(
            papercraft_tablet::windows::take_barrel_press_count,
        )),
        secondary_barrel_press_count: Some(Box::new(
            papercraft_tablet::windows::take_secondary_barrel_press_count,
        )),
        pen_devices_dirty: Some(Box::new(papercraft_tablet::windows::take_pen_devices_dirty)),
        connected_pen_devices: Some(Box::new(|| {
            papercraft_tablet::windows::connected_pen_devices()
                .into_iter()
                .map(|d| papercraft_ui_egui::stylus::ConnectedStylusInfo {
                    name: d.name,
                    is_external: d.kind == papercraft_tablet::PenDeviceKind::External,
                })
                .collect()
        })),
        pick_save_path: Some(Box::new(move |kind: FileDialogKind, default_name: &str| {
            let init = cached_dir(&save_dir);
            let title = format!("Save {}", kind.filter_label());
            let chosen = papercraft_tablet::windows::pick_save_file(
                &title,
                kind.filter_label(),
                kind.extension(),
                default_name,
                init.as_deref(),
            );
            if let Some(ref path) = chosen {
                remember_parent_dir(&save_dir, path);
            }
            chosen
        })),
        pick_open_file: Some(Box::new(move |kind: FileDialogKind| {
            let init = cached_dir(&open_dir);
            let title = format!("Open {}", kind.filter_label());
            let chosen = papercraft_tablet::windows::pick_open_file_exts(
                &title,
                kind.filter_label(),
                kind.open_extensions(),
                init.as_deref(),
            )?;
            remember_parent_dir(&open_dir, &chosen);
            Some(PickedOpenFile::Path(chosen))
        })),
        pick_open_files: Some(Box::new(move |kind: FileDialogKind| {
            let init = cached_dir(&open_multi_dir);
            let title = format!("Open {}", kind.filter_label());
            let chosen = papercraft_tablet::windows::pick_open_files_exts(
                &title,
                kind.filter_label(),
                kind.open_extensions(),
                init.as_deref(),
            );
            if let Some(first) = chosen.first() {
                remember_parent_dir(&open_multi_dir, first);
            }
            chosen.into_iter().map(PickedOpenFile::Path).collect()
        })),
        pick_image_file: Some(Box::new(move || {
            let init = cached_dir(&image_dir);
            let chosen =
                papercraft_tablet::windows::pick_open_image_file("Insert Image", init.as_deref())?;
            remember_parent_dir(&image_dir, &chosen);
            Some(PickedOpenFile::Path(chosen))
        })),
        clipboard_image: Some(Box::new(|| {
            papercraft_tablet::windows::read_clipboard_image().map(|img| match img {
                papercraft_tablet::ClipboardImage::EncodedBytes(bytes) => {
                    ClipboardImagePayload::EncodedBytes(bytes)
                }
                papercraft_tablet::ClipboardImage::FilePath(path) => {
                    ClipboardImagePayload::FilePath(path)
                }
            })
        })),
        clipboard_image_candidates: Some(Box::new(|| {
            papercraft_tablet::windows::read_clipboard_image_candidates()
                .into_iter()
                .map(|img| match img {
                    papercraft_tablet::ClipboardImage::EncodedBytes(bytes) => {
                        ClipboardImagePayload::EncodedBytes(bytes)
                    }
                    papercraft_tablet::ClipboardImage::FilePath(path) => {
                        ClipboardImagePayload::FilePath(path)
                    }
                })
                .collect()
        })),
        clipboard_text: Some(Box::new(papercraft_tablet::windows::read_clipboard_text)),
        set_clipboard_text: Some(Box::new(|text| {
            let _ = papercraft_tablet::windows::write_clipboard_text(text);
        })),
        open_url: Some(Box::new(|url| {
            let trimmed = url.trim();
            if is_safe_external_url(trimmed) {
                let _ = std::process::Command::new("rundll32.exe")
                    .args(["url.dll,FileProtocolHandler", trimmed])
                    .spawn();
            }
        })),
        paste_poll: Some(Box::new(papercraft_tablet::windows::take_paste_requested)),
        sync_desktop_shortcut: Some(Box::new(|enabled| {
            sync_desktop_shortcut_for_build(cfg!(debug_assertions), enabled)
        })),
        print_destination: PrintDestinationKind::SystemPrintDialog,
        prepare_print_session: Some(Box::new(prepare_print_session_windows)),
        enable_auto_update_check: true,
        pick_folder: Some(Box::new(|initial_dir: Option<&Path>| {
            match papercraft_tablet::windows::pick_folder(
                "Choose Account Storage Folder",
                initial_dir,
            ) {
                Some(path) => Some(PickedFolderEvent::Selected(
                    papercraft_engine::StorageLocation::CustomPath { path },
                )),
                None => Some(PickedFolderEvent::Cancelled),
            }
        })),
        open_folder_in_file_manager: Some(Box::new(|dir: &Path| {
            if dir.is_dir() {
                let _ = std::process::Command::new("explorer.exe").arg(dir).spawn();
            }
        })),
        storage_folder_picker_supported: true,
        ..PlatformHooks::default()
    };

    (monitor, hooks)
}

#[cfg(target_os = "windows")]
fn print_pdf_page_windows(
    job: &mut papercraft_tablet::windows::WindowsPrintJob,
    renderer: &mut papercraft_engine::PdfPageRenderer<'_>,
    page_idx: usize,
) -> Result<(), String> {
    let (w_pt, h_pt) = renderer
        .page_dimensions_pt(page_idx)
        .unwrap_or((595.0, 842.0));
    let (printable_w, printable_h) = job.prepare_page(w_pt > h_pt)?;
    let auto_rotate = papercraft_tablet::win_print::should_auto_rotate_for_sheet(
        w_pt,
        h_pt,
        printable_w,
        printable_h,
    );
    let (max_w, max_h) = papercraft_tablet::win_print::compute_render_target_bounds(
        printable_w,
        printable_h,
        auto_rotate,
        papercraft_tablet::win_print::MAX_PRINT_RENDER_DIM,
    );
    let rendered = renderer
        .render_page_rgba(page_idx, max_w, max_h)
        .map_err(|err| format!("Failed to render page {}: {err}", page_idx + 1))?;
    let (mut rgba, w, h) = if auto_rotate {
        papercraft_tablet::win_print::rotate_rgba_90_cw(
            &rendered.rgba,
            rendered.width,
            rendered.height,
        )
        .unwrap_or((rendered.rgba, rendered.width, rendered.height))
    } else {
        (rendered.rgba, rendered.width, rendered.height)
    };
    job.print_page_rgba(w, h, &mut rgba)
}

#[cfg(target_os = "windows")]
fn prepare_print_session_windows(
    _job_title: &str,
    page_count: usize,
) -> Result<Option<PreparedPrintSession>, String> {
    let Some(target) = papercraft_tablet::windows::open_print_dialog(page_count)? else {
        return Ok(None);
    };
    let page_subselection = target.page_subselection().map(<[usize]>::to_vec);
    let slot = Arc::new(Mutex::new(Some(target)));
    Ok(Some(PreparedPrintSession {
        page_subselection,
        execute: Arc::new(move |payload, cancel_flag, pages_done, repaint| {
            let Ok(mut guard) = slot.lock() else {
                return Err("Print session lock was poisoned.".to_string());
            };
            let Some(target) = guard.take() else {
                return Err("Print session has already been executed.".to_string());
            };
            print_pdf_windows_with_target(target, payload, cancel_flag, pages_done, repaint)
        }),
    }))
}

#[cfg(target_os = "windows")]
fn print_pdf_windows_with_target(
    target: papercraft_tablet::windows::WindowsPrintDialogTarget,
    payload: PrintPdfPayload,
    cancel_flag: Arc<AtomicBool>,
    pages_done: Arc<AtomicUsize>,
    repaint: Arc<dyn Fn() + Send + Sync>,
) -> Result<String, String> {
    if cancel_flag.load(Ordering::Relaxed) {
        return Err("Print cancelled.".to_string());
    }
    let copies = target.copies();
    let collate = target.collate();
    let mut job =
        papercraft_tablet::windows::WindowsPrintJob::from_dialog(target, &payload.job_title)?;
    let pdf_arc = Arc::new(payload.pdf_bytes);
    let unique_pages =
        papercraft_engine::with_pdf_renderer(pdf_arc, |renderer| -> Result<usize, String> {
            let total = renderer.page_count();
            let plan = papercraft_tablet::win_print::build_copy_print_plan(total, copies, collate);
            let plan_len = plan.len().max(1);
            for (step_idx, &page_idx) in plan.iter().enumerate() {
                if cancel_flag.load(Ordering::Relaxed) {
                    return Err("Print cancelled.".to_string());
                }
                print_pdf_page_windows(&mut job, renderer, page_idx)?;
                let approx_done = (((step_idx + 1) * total) / plan_len).clamp(1, total);
                pages_done.store(approx_done, Ordering::Relaxed);
                repaint();
            }
            Ok(total)
        })
        .map_err(|err| format!("Failed to prepare PDF for printing: {err}"))??;

    if cancel_flag.load(Ordering::Relaxed) {
        return Err("Print cancelled.".to_string());
    }
    let printer = job.finish()?;
    let noun = if unique_pages == 1 { "page" } else { "pages" };
    if copies > 1 {
        Ok(format!(
            "Sent {unique_pages} {noun} ({copies} copies) to \"{printer}\"."
        ))
    } else {
        Ok(format!("Sent {unique_pages} {noun} to \"{printer}\"."))
    }
}

#[cfg(not(target_os = "windows"))]
fn install_platform_hooks() -> (Option<()>, PlatformHooks) {
    unix_platform::install_platform_hooks()
}

fn log_graphics_probe_records(library_dir: Option<&Path>, records: &[graphics::ProbeRecord]) {
    for rec in records {
        let status = if rec.ok { "ok" } else { "fail" };
        append_diagnostic_log(
            library_dir,
            "graphics_probe",
            &format!("{} ({status}): {}", rec.profile.id(), rec.detail),
        );
    }
}

fn build_native_options(
    profile: graphics::GraphicsProfile,
    window_plan: &window_state::StartupWindowPlan,
) -> eframe::NativeOptions {
    let app = papercraft_updater::AppId::PaperCraft;
    let is_dev = cfg!(debug_assertions);
    eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(app.window_title_for_build(is_dev))
            .with_app_id(app.desktop_app_id_for_build(is_dev))
            .with_inner_size(window_plan.initial_inner_size())
            .with_min_inner_size([840.0, 560.0])
            .with_icon(egui::IconData {
                rgba: include_bytes!("../assets/branding/papercraft-256.rgba").to_vec(),
                width: 256,
                height: 256,
            }),
        wgpu_options: graphics::build_wgpu_configuration(profile),
        ..Default::default()
    }
}

fn report_startup_failure(library_dir: Option<&Path>, attempts: &[graphics::AttemptSummary]) {
    let log_path = library_dir.map(|dir| dir.join(DIAGNOSTIC_LOG_FILE));
    let msg = graphics::format_startup_failure_message(attempts, log_path.as_deref());
    append_diagnostic_log(library_dir, "startup_failed", &msg);
    eprintln!("{msg}");
    #[cfg(target_os = "windows")]
    {
        let window_title =
            papercraft_updater::AppId::PaperCraft.window_title_for_build(cfg!(debug_assertions));
        let dialog_title = format!("{window_title} — Unable to Start");
        papercraft_tablet::windows::show_error_dialog(&dialog_title, &msg);
    }
}

#[cfg(target_os = "windows")]
struct WindowsCredentialKeyStore;

#[cfg(target_os = "windows")]
impl papercraft_sync::SecureKeyStore for WindowsCredentialKeyStore {
    fn backend_name(&self) -> &'static str {
        "Windows Credential Manager"
    }

    fn is_persistent(&self) -> bool {
        true
    }

    fn store_dek(
        &self,
        account_key: &str,
        dek: &papercraft_sync::AccountDek,
    ) -> Result<(), papercraft_sync::KeyStoreError> {
        let target = format!("PaperCraft/e2ee/{account_key}");
        papercraft_tablet::windows::credential_store_secret(&target, dek.as_bytes())
            .map_err(papercraft_sync::KeyStoreError::Io)
    }

    fn load_dek(
        &self,
        account_key: &str,
    ) -> Result<Option<papercraft_sync::AccountDek>, papercraft_sync::KeyStoreError> {
        let target = format!("PaperCraft/e2ee/{account_key}");
        match papercraft_tablet::windows::credential_load_secret(&target)
            .map_err(papercraft_sync::KeyStoreError::Io)?
        {
            Some(raw) => papercraft_sync::AccountDek::from_bytes(&raw)
                .map(Some)
                .map_err(|_| papercraft_sync::KeyStoreError::Corrupt),
            None => Ok(None),
        }
    }

    fn delete_dek(&self, account_key: &str) -> Result<(), papercraft_sync::KeyStoreError> {
        let target = format!("PaperCraft/e2ee/{account_key}");
        papercraft_tablet::windows::credential_delete_secret(&target)
            .map_err(papercraft_sync::KeyStoreError::Io)
    }
}

fn desktop_platform_key_store() -> Arc<dyn papercraft_sync::SecureKeyStore> {
    #[cfg(target_os = "windows")]
    {
        Arc::new(WindowsCredentialKeyStore)
    }
    #[cfg(not(target_os = "windows"))]
    {
        unix_platform::unix_platform_key_store()
    }
}

fn main() -> ExitCode {
    let gfx_action =
        graphics::parse_launch_graphics_action(std::env::args(), |key| std::env::var(key).ok());
    let gfx_preference = match gfx_action {
        graphics::LaunchGraphicsAction::Probe(profile) => {
            return graphics::run_probe_mode(profile);
        }
        graphics::LaunchGraphicsAction::Run(pref) => pref,
    };

    #[cfg(target_os = "windows")]
    let _ = papercraft_tablet::windows::set_app_user_model_id(
        papercraft_updater::AppId::PaperCraft
            .windows_app_user_model_id_for_build(cfg!(debug_assertions)),
    );

    let is_update_relaunch = is_update_relaunch_launch(std::env::args());
    let cleanup = if should_run_startup_updater_cleanup(cfg!(debug_assertions), is_update_relaunch)
    {
        let report = papercraft_updater::cleanup_stale_files_with_report(
            papercraft_updater::AppId::PaperCraft,
        );
        let _ = papercraft_updater::refresh_windows_shortcuts_and_icon_cache(
            papercraft_updater::AppId::PaperCraft,
            is_update_relaunch,
        );
        report
    } else {
        papercraft_updater::CleanupReport::default()
    };
    let lock_wait =
        startup_workspace_lock_wait(is_update_relaunch, cleanup.previous_binary_still_running);
    let is_msi = papercraft_updater::is_msi_installed(papercraft_updater::AppId::PaperCraft);
    let library_dir = papercraft_engine::default_library_dir_for_mode(is_msi);
    let startup_open_files =
        absolutize_startup_paths(parse_startup_open_files(std::env::args_os()));

    #[cfg(target_os = "windows")]
    let instance_key = single_instance_key_for_library_dir(library_dir.as_deref());
    #[cfg(target_os = "windows")]
    if !startup_open_files.is_empty()
        && !is_update_relaunch
        && papercraft_tablet::windows::try_send_open_files_to_running_instance(
            &instance_key,
            &startup_open_files,
        )
    {
        return ExitCode::SUCCESS;
    }

    install_panic_logger(library_dir.clone());
    #[cfg(target_os = "windows")]
    if let Some(ref dir) = library_dir {
        papercraft_tablet::windows::install_win32_crash_logger(&dir.join(DIAGNOSTIC_LOG_FILE));
    }

    let current_version = env!("CARGO_PKG_VERSION");
    let (profiles, probe_records) = graphics::resolve_candidate_profiles(
        library_dir.as_deref(),
        gfx_preference,
        current_version,
    );
    log_graphics_probe_records(library_dir.as_deref(), &probe_records);

    let mut attempts: Vec<graphics::AttemptSummary> = probe_records
        .iter()
        .filter(|r| !r.ok)
        .map(|r| graphics::AttemptSummary {
            label: r.profile.display_name().to_string(),
            detail: r.detail.clone(),
        })
        .collect();

    if profiles.is_empty() {
        report_startup_failure(library_dir.as_deref(), &attempts);
        return ExitCode::FAILURE;
    }

    let initial_external_events: Vec<papercraft_ui_egui::AsyncFileEvent> = startup_open_files
        .into_iter()
        .map(|path| {
            papercraft_ui_egui::AsyncFileEvent::OpenedExternal(
                papercraft_ui_egui::PickedOpenFile::Path(path),
            )
        })
        .collect();
    let external_events = Arc::new(Mutex::new(initial_external_events));
    let ipc_repaint_waker: RepaintWakerSlot = Arc::new(Mutex::new(None));

    #[cfg(target_os = "windows")]
    let pipe_server_slot: Arc<
        Mutex<Option<papercraft_tablet::windows::SingleInstancePipeServer>>,
    > = {
        let queue_for_ipc = Arc::clone(&external_events);
        let waker_for_ipc = Arc::clone(&ipc_repaint_waker);
        let server = papercraft_tablet::windows::SingleInstancePipeServer::start(
            &instance_key,
            Arc::new(move |paths| {
                if let Ok(mut guard) = queue_for_ipc.lock() {
                    for path in paths {
                        guard.push(papercraft_ui_egui::AsyncFileEvent::OpenedExternal(
                            papercraft_ui_egui::PickedOpenFile::Path(path),
                        ));
                    }
                }
                let waker = waker_for_ipc
                    .lock()
                    .ok()
                    .and_then(|g| g.as_ref().map(Arc::clone));
                if let Some(wake) = waker {
                    wake();
                }
            }),
        );
        Arc::new(Mutex::new(server))
    };

    let (_monitor_guard, mut hooks) = install_platform_hooks();
    let poll_events_queue = Arc::clone(&external_events);
    hooks.poll_file_events = Some(Box::new(move || {
        poll_events_queue
            .lock()
            .map(|mut guard| std::mem::take(&mut *guard))
            .unwrap_or_default()
    }));
    #[cfg(target_os = "windows")]
    {
        let pipe_slot_for_update = Arc::clone(&pipe_server_slot);
        hooks.on_before_update_relaunch = Some(Box::new(move || {
            if let Ok(mut guard) = pipe_slot_for_update.lock() {
                *guard = None;
            }
        }));
    }

    let mut session = match library_dir.clone() {
        Some(dir) => Session::open_desktop_library_with_adapters(
            dir,
            lock_wait,
            Some(desktop_disk_space_probe()),
            None,
        ),
        None => Session::default(),
    };
    session.configure_key_store(desktop_platform_key_store());
    let _ = session.try_auto_unlock_active_cloud_account();
    if is_update_relaunch || cleanup.previous_binary_still_running {
        papercraft_updater::cleanup_stale_files(papercraft_updater::AppId::PaperCraft);
    }

    let window_plan = window_state::StartupWindowPlan::load(library_dir.as_deref());
    let mut pending_app = Some((session, hooks));
    let mut succeeded = false;

    for profile in profiles {
        let Some((session, mut hooks)) = pending_app.take() else {
            break;
        };
        if let Some(ref dir) = library_dir {
            graphics::write_startup_guard(dir, profile);
        }
        let guard_dir = library_dir.clone();
        let should_cache = gfx_preference == graphics::GraphicsPreference::Auto;
        hooks.on_first_frame = Some(Box::new(move || {
            if let Some(ref dir) = guard_dir {
                graphics::clear_startup_guard(dir);
                if should_cache {
                    graphics::write_cached_profile(dir, current_version, profile);
                }
            }
        }));

        let native_options = build_native_options(profile, &window_plan);
        let mut slot = Some((session, hooks));
        let setup_waker_slot = Arc::clone(&ipc_repaint_waker);
        let diag_dir = library_dir.clone();
        let result = eframe::run_native(
            papercraft_updater::AppId::PaperCraft.window_title_for_build(cfg!(debug_assertions)),
            native_options,
            Box::new(|cc| {
                let ipc_ctx = cc.egui_ctx.clone();
                if let Ok(mut guard) = setup_waker_slot.lock() {
                    *guard = Some(Arc::new(move || ipc_ctx.request_repaint()));
                }
                #[cfg(target_os = "windows")]
                {
                    let repaint_ctx = cc.egui_ctx.clone();
                    papercraft_tablet::windows::set_repaint_waker(Arc::new(move || {
                        repaint_ctx.request_repaint();
                    }));
                }
                let Some((session, mut hooks)) = slot.take() else {
                    return Err("PaperCraft app state was already initialized.".into());
                };
                #[cfg(target_os = "linux")]
                unix_platform::attach_wayland_tablet_hooks(cc, &mut hooks);
                window_state::restore_and_attach_window_tracker(cc, &window_plan, &mut hooks);
                let texel_guard = papercraft_ui_egui::texel_guard::install_if_needed(
                    &cc.egui_ctx,
                    cc.wgpu_render_state.as_ref(),
                );
                let adapter_label = texel_guard.adapter_summary.as_deref().unwrap_or("none");
                log::info!(
                    "Graphics active: profile={}, adapter={}, texel_guard={} ({})",
                    profile.id(),
                    adapter_label,
                    texel_guard.enabled,
                    texel_guard.reason
                );
                append_diagnostic_log(
                    diag_dir.as_deref(),
                    "graphics_active",
                    &format!(
                        "profile={}, adapter={}, texel_guard={} ({})",
                        profile.id(),
                        adapter_label,
                        texel_guard.enabled,
                        texel_guard.reason
                    ),
                );
                let mut app = PaperCraftApp::new(session, hooks);
                app.init_wgpu(cc.wgpu_render_state.as_ref());
                Ok(Box::new(app))
            }),
        );

        if let Some(ref dir) = library_dir {
            graphics::clear_startup_guard(dir);
        }

        match result {
            Ok(()) => {
                succeeded = true;
                break;
            }
            Err(err) => {
                let err_text = err.to_string();
                append_diagnostic_log(
                    library_dir.as_deref(),
                    "eframe_error",
                    &format!("{}: {err_text}", profile.id()),
                );
                attempts.push(graphics::AttemptSummary {
                    label: profile.display_name().to_string(),
                    detail: err_text,
                });
                if let Some(unused) = slot.take() {
                    pending_app = Some(unused);
                } else {
                    break;
                }
            }
        }
    }

    if succeeded {
        ExitCode::SUCCESS
    } else {
        report_startup_failure(library_dir.as_deref(), &attempts);
        ExitCode::FAILURE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn append_diagnostic_log_writes_and_caps_growth() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!("papercraft_diag_log_{nanos}"));
        let _ = std::fs::remove_dir_all(&dir);
        struct Guard(PathBuf);
        impl Drop for Guard {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let _guard = Guard(dir.clone());

        append_diagnostic_log(Some(&dir), "startup", "line one\nwith newline");
        let log_path = dir.join(DIAGNOSTIC_LOG_FILE);
        let content = std::fs::read_to_string(&log_path).expect("log file should exist");
        assert!(content.contains("[startup] line one with newline"));

        let oversized = vec![b'x'; (MAX_DIAGNOSTIC_LOG_BYTES as usize) + 64];
        std::fs::write(&log_path, &oversized).expect("seed oversized log");
        append_diagnostic_log(Some(&dir), "panic", "rotated entry");
        let reset_content = std::fs::read_to_string(&log_path).expect("rotated log should read");
        assert!(reset_content.len() < 512);
        assert!(reset_content.contains("[panic] rotated entry"));
    }

    #[test]
    fn update_relaunch_arg_detection_checks_cli_flags_only() {
        assert!(!is_update_relaunch_launch(["papercraft.exe"]));
        assert!(!is_update_relaunch_launch([
            papercraft_updater::UPDATE_RELAUNCH_ARG
        ]));
        assert!(is_update_relaunch_launch([
            "papercraft.exe",
            papercraft_updater::UPDATE_RELAUNCH_ARG
        ]));
        assert!(!is_update_relaunch_launch(["papercraft.exe", "--other"]));
    }

    #[test]
    fn startup_workspace_lock_wait_extends_after_update() {
        assert_eq!(
            startup_workspace_lock_wait(false, false),
            STARTUP_LOCK_WAIT_DEFAULT
        );
        assert_eq!(
            startup_workspace_lock_wait(true, false),
            STARTUP_LOCK_WAIT_AFTER_UPDATE
        );
        assert_eq!(
            startup_workspace_lock_wait(false, true),
            STARTUP_LOCK_WAIT_AFTER_UPDATE
        );
        assert_eq!(
            startup_workspace_lock_wait(true, true),
            STARTUP_LOCK_WAIT_AFTER_UPDATE
        );
    }

    #[test]
    fn parse_startup_open_files_filters_flags_and_handles_terminator() {
        let parsed = parse_startup_open_files([
            "papercraft.exe",
            "--software",
            "--graphics",
            "dx12",
            "--graphics=vulkan",
            "--probe-graphics",
            "gl",
            "--update-relaunch",
            "--autostart",
            "--unknown-flag",
            r"C:\Notes\Algebra.pcraft",
            "--",
            "-leading-dash.pcraftpkg",
        ]);
        assert_eq!(
            parsed,
            vec![
                PathBuf::from(r"C:\Notes\Algebra.pcraft"),
                PathBuf::from("-leading-dash.pcraftpkg"),
            ]
        );
    }

    #[test]
    fn single_instance_key_normalizes_separators_and_distinguishes_modes() {
        let msi_a = single_instance_key_for_library_dir(Some(Path::new(
            r"C:\Users\Alice\AppData\Local\PaperCraft\library",
        )));
        let msi_b = single_instance_key_for_library_dir(Some(Path::new(
            "c:/users/alice/appdata/local/papercraft/library/",
        )));
        let portable =
            single_instance_key_for_library_dir(Some(Path::new(r"D:\Portable\PaperCraft\library")));
        assert_eq!(msi_a.len(), 32);
        assert!(msi_a.bytes().all(|b| b.is_ascii_hexdigit()));
        assert_eq!(msi_a, msi_b);
        assert_ne!(msi_a, portable);
    }

    #[test]
    fn startup_updater_cleanup_skips_regular_dev_launches() {
        assert!(should_run_startup_updater_cleanup(false, false));
        assert!(should_run_startup_updater_cleanup(false, true));
        assert!(!should_run_startup_updater_cleanup(true, false));
        assert!(should_run_startup_updater_cleanup(true, true));
    }

    #[test]
    fn desktop_shortcut_sync_is_blocked_in_dev_builds() {
        assert!(sync_desktop_shortcut_for_build(true, true).is_err());
        assert!(sync_desktop_shortcut_for_build(true, false).is_err());
    }
}

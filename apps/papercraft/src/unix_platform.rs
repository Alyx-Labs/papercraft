//! Safe Linux and macOS platform hooks for native file dialogs, clipboard text/image
//! transfer, external URLs, and connected pen digitizer detection.

use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use papercraft_tablet::ClipboardImage;
use papercraft_ui_egui::{
    ClipboardImagePayload, FileDialogKind, PickedOpenFile, PlatformHooks, PrintDestinationKind,
    PrintPdfPayload,
};

use crate::{cached_dir, is_safe_external_url, remember_parent_dir};

const MAX_CLIPBOARD_IMAGE_BYTES: usize = 32 * 1024 * 1024;
const MAX_CLIPBOARD_TEXT_BYTES: usize = 4 * 1024 * 1024;
#[cfg(any(not(target_os = "macos"), test))]
const PREFERRED_IMAGE_MIMES: [&str; 7] = [
    "image/png",
    "image/jpeg",
    "image/svg+xml",
    "image/webp",
    "image/bmp",
    "image/gif",
    "image/tiff",
];

pub fn install_platform_hooks() -> (Option<()>, PlatformHooks) {
    let last_dir: Arc<Mutex<Option<PathBuf>>> = Arc::new(Mutex::new(None));
    let save_dir = Arc::clone(&last_dir);
    let open_dir = Arc::clone(&last_dir);
    let image_dir = Arc::clone(&last_dir);

    let hooks = PlatformHooks {
        #[cfg(target_os = "linux")]
        connected_pen_devices: Some(Box::new(|| {
            papercraft_tablet::linux::connected_pen_devices()
                .into_iter()
                .map(|d| papercraft_ui_egui::stylus::ConnectedStylusInfo {
                    name: d.name,
                    is_external: d.kind == papercraft_tablet::PenDeviceKind::External,
                })
                .collect()
        })),
        pick_save_path: Some(Box::new(move |kind: FileDialogKind, default_name: &str| {
            let init = cached_dir(&save_dir);
            let chosen = pick_save_path_unix(kind, default_name, init.as_deref())?;
            remember_parent_dir(&save_dir, &chosen);
            Some(chosen)
        })),
        pick_open_file: Some(Box::new(move |kind: FileDialogKind| {
            let init = cached_dir(&open_dir);
            let chosen = pick_open_path_unix(kind, init.as_deref())?;
            remember_parent_dir(&open_dir, &chosen);
            Some(PickedOpenFile::Path(chosen))
        })),
        pick_image_file: Some(Box::new(move || {
            let init = cached_dir(&image_dir);
            let chosen = pick_open_image_path_unix(init.as_deref())?;
            remember_parent_dir(&image_dir, &chosen);
            Some(PickedOpenFile::Path(chosen))
        })),
        clipboard_image: Some(Box::new(|| {
            read_clipboard_image_unix().map(to_ui_clipboard_image)
        })),
        clipboard_image_candidates: Some(Box::new(|| {
            read_clipboard_image_candidates_unix()
                .into_iter()
                .map(to_ui_clipboard_image)
                .collect()
        })),
        clipboard_text: Some(Box::new(read_clipboard_text_unix)),
        set_clipboard_text: Some(Box::new(|text| {
            let _ = write_clipboard_text_unix(text);
        })),
        open_url: Some(Box::new(|url| {
            let trimmed = url.trim();
            if is_safe_external_url(trimmed) {
                #[cfg(target_os = "macos")]
                let _ = Command::new("open").arg(trimmed).spawn();
                #[cfg(not(target_os = "macos"))]
                let _ = Command::new("xdg-open").arg(trimmed).spawn();
            }
        })),
        sync_desktop_shortcut: Some(Box::new(|enabled| {
            papercraft_updater::sync_desktop_shortcut(
                papercraft_updater::AppId::PaperCraft,
                enabled,
            )
            .map(|outcome| outcome.status_message())
        })),
        default_printer_name: Some(Arc::new(default_printer_name_unix)),
        print_destination: PrintDestinationKind::DirectDefaultPrinter,
        print_pdf: Some(Arc::new(print_pdf_unix)),
        enable_auto_update_check: true,
        ..PlatformHooks::default()
    };

    (None, hooks)
}

fn sanitize_print_job_title(raw: &str) -> String {
    let mut out = String::new();
    let mut last_was_space = false;
    for ch in raw.chars() {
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
    let mut trimmed = out.trim().to_string();
    if trimmed.starts_with('-') {
        trimmed.replace_range(..1, "_");
    }
    if trimmed.is_empty() {
        "PaperCraft Notebook".to_string()
    } else {
        trimmed
    }
}

fn parse_lpstat_default_printer(stdout: &str) -> Option<String> {
    for line in stdout.lines() {
        let trimmed = line.trim();
        let lower = trimmed.to_ascii_lowercase();
        if let Some(rest) = lower.strip_prefix("system default destination:") {
            let offset = trimmed.len().saturating_sub(rest.len());
            let name = trimmed.get(offset..)?.trim();
            if !name.is_empty() {
                return Some(name.to_string());
            }
        }
    }
    None
}

fn parse_lp_request_printer(stdout: &str) -> Option<String> {
    let trimmed = stdout.trim();
    let lower = trimmed.to_ascii_lowercase();
    let idx = lower.find("request id is ")?;
    let after = trimmed.get(idx + "request id is ".len()..)?.trim();
    let token = after.split_whitespace().next()?.trim();
    let (printer, job_id) = token.rsplit_once('-')?;
    if printer.is_empty() || job_id.is_empty() || !job_id.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some(printer.to_string())
}

fn classify_cups_error(stderr: &str) -> String {
    let trimmed = stderr.trim();
    let lower = trimmed.to_ascii_lowercase();
    if lower.contains("no default destination") || lower.contains("no destinations added") {
        "No default printer is configured. Set a default printer in your system settings and try again."
            .to_string()
    } else if lower.contains("scheduler is not running") || lower.contains("connection refused") {
        "The system print service (CUPS) is not running. Start CUPS and try again.".to_string()
    } else if trimmed.is_empty() {
        "Print failed with an unknown CUPS error.".to_string()
    } else {
        format!("Print failed: {trimmed}")
    }
}

fn default_printer_name_unix() -> Option<String> {
    for var in ["LPDEST", "PRINTER"] {
        if let Ok(val) = std::env::var(var) {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    #[cfg(target_os = "macos")]
    let candidates = ["/usr/bin/lpstat", "lpstat"];
    #[cfg(not(target_os = "macos"))]
    let candidates = ["lpstat", "/usr/bin/lpstat"];

    for bin in candidates {
        let Ok(out) = Command::new(bin)
            .arg("-d")
            .env("LC_ALL", "C")
            .env("LANG", "C")
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
        else {
            continue;
        };
        if out.status.success() {
            let stdout = String::from_utf8_lossy(&out.stdout);
            if let Some(name) = parse_lpstat_default_printer(&stdout) {
                return Some(name);
            }
        }
        return None;
    }
    None
}

enum PipeRunOutcome {
    Ok(String),
    NotFound,
    Failed(String),
}

fn run_print_command_with_pdf(program: &str, args: &[&str], pdf_bytes: &[u8]) -> PipeRunOutcome {
    let spawned = Command::new(program)
        .args(args)
        .env("LC_ALL", "C")
        .env("LANG", "C")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    let mut child = match spawned {
        Ok(child) => child,
        Err(err) if err.kind() == ErrorKind::NotFound => return PipeRunOutcome::NotFound,
        Err(err) => return PipeRunOutcome::Failed(format!("Failed to launch `{program}`: {err}")),
    };

    if let Some(mut stdin) = child.stdin.take()
        && let Err(err) = stdin.write_all(pdf_bytes)
    {
        let _ = child.wait();
        return PipeRunOutcome::Failed(format!("Failed sending PDF to `{program}`: {err}"));
    }

    match child.wait_with_output() {
        Ok(out) if out.status.success() => {
            PipeRunOutcome::Ok(String::from_utf8_lossy(&out.stdout).into_owned())
        }
        Ok(out) => {
            let stderr = String::from_utf8_lossy(&out.stderr);
            PipeRunOutcome::Failed(classify_cups_error(&stderr))
        }
        Err(err) => PipeRunOutcome::Failed(format!("Failed waiting for `{program}`: {err}")),
    }
}

fn try_pipe_pdf_candidates(
    bins: &[&str],
    args: &[&str],
    pdf_bytes: &[u8],
    cancel_flag: &AtomicBool,
) -> Result<PipeRunOutcome, String> {
    let mut last_outcome = PipeRunOutcome::NotFound;
    for bin in bins {
        if cancel_flag.load(Ordering::Relaxed) {
            return Err("Print cancelled.".to_string());
        }
        last_outcome = run_print_command_with_pdf(bin, args, pdf_bytes);
        if !matches!(last_outcome, PipeRunOutcome::NotFound) {
            break;
        }
    }
    Ok(last_outcome)
}

fn print_pdf_unix(
    payload: PrintPdfPayload,
    cancel_flag: Arc<AtomicBool>,
    pages_done: Arc<AtomicUsize>,
    repaint: Arc<dyn Fn() + Send + Sync>,
) -> Result<String, String> {
    if cancel_flag.load(Ordering::Relaxed) {
        return Err("Print cancelled.".to_string());
    }
    if payload.pdf_bytes.is_empty() {
        return Err("No printable PDF content was generated.".to_string());
    }

    let title = sanitize_print_job_title(&payload.job_title);
    let page_count = payload.page_count.max(1);
    let detected_default = default_printer_name_unix();

    #[cfg(target_os = "macos")]
    let lp_bins = ["/usr/bin/lp", "lp"];
    #[cfg(not(target_os = "macos"))]
    let lp_bins = ["lp", "/usr/bin/lp"];

    let mut last_outcome = try_pipe_pdf_candidates(
        &lp_bins,
        &["-t", &title, "-o", "fit-to-page"],
        &payload.pdf_bytes,
        &cancel_flag,
    )?;

    if matches!(last_outcome, PipeRunOutcome::NotFound) {
        #[cfg(target_os = "macos")]
        let lpr_bins = ["/usr/bin/lpr", "lpr"];
        #[cfg(not(target_os = "macos"))]
        let lpr_bins = ["lpr", "/usr/bin/lpr"];
        last_outcome = try_pipe_pdf_candidates(
            &lpr_bins,
            &["-T", &title, "-o", "fit-to-page"],
            &payload.pdf_bytes,
            &cancel_flag,
        )?;
    }

    match last_outcome {
        PipeRunOutcome::Ok(stdout) => {
            pages_done.store(page_count, Ordering::Relaxed);
            repaint();
            let printer = parse_lp_request_printer(&stdout)
                .or(detected_default)
                .unwrap_or_else(|| "default printer".to_string());
            let noun = if page_count == 1 { "page" } else { "pages" };
            Ok(format!("Sent {page_count} {noun} to \"{printer}\"."))
        }
        PipeRunOutcome::NotFound => {
            Err("No system print service found (install CUPS / lp to print directly).".to_string())
        }
        PipeRunOutcome::Failed(err) => Err(err),
    }
}

fn to_ui_clipboard_image(img: ClipboardImage) -> ClipboardImagePayload {
    match img {
        ClipboardImage::EncodedBytes(bytes) => ClipboardImagePayload::EncodedBytes(bytes),
        ClipboardImage::FilePath(path) => ClipboardImagePayload::FilePath(path),
    }
}

fn run_stdout_bytes(program: &str, args: &[&str], max_bytes: usize) -> Option<Vec<u8>> {
    let out = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() || out.stdout.is_empty() || out.stdout.len() > max_bytes {
        return None;
    }
    Some(out.stdout)
}

fn run_unix_dialog_output(program: &str, args: &[&str]) -> Option<PathBuf> {
    let out = Command::new(program).args(args).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!text.is_empty()).then(|| PathBuf::from(text))
}

fn pipe_to_command(program: &str, args: &[&str], text: &str) -> bool {
    let Ok(mut child) = Command::new(program)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(text.as_bytes());
    }
    child.wait().is_ok_and(|s| s.success())
}

#[cfg(any(target_os = "macos", test))]
fn build_macos_save_dialog_args(
    filter_label: &str,
    default_name: &str,
    initial_dir: Option<&Path>,
) -> Vec<String> {
    let prompt = format!("Save {filter_label}");
    match initial_dir {
        Some(dir) => vec![
            "-e".to_string(),
            "on run argv\n  return POSIX path of (choose file name with prompt (item 1 of argv) default location POSIX file (item 3 of argv) default name (item 2 of argv))\nend run".to_string(),
            "--".to_string(),
            prompt,
            default_name.to_string(),
            dir.to_string_lossy().into_owned(),
        ],
        None => vec![
            "-e".to_string(),
            "on run argv\n  return POSIX path of (choose file name with prompt (item 1 of argv) default name (item 2 of argv))\nend run".to_string(),
            "--".to_string(),
            prompt,
            default_name.to_string(),
        ],
    }
}

fn pick_save_path_unix(
    kind: FileDialogKind,
    default_name: &str,
    initial_dir: Option<&Path>,
) -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        let args = build_macos_save_dialog_args(kind.filter_label(), default_name, initial_dir);
        let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
        run_unix_dialog_output("osascript", &arg_refs)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let start = initial_dir
            .unwrap_or_else(|| Path::new("."))
            .join(default_name)
            .to_string_lossy()
            .into_owned();
        let filter = format!("--file-filter=*.{}", kind.extension());
        run_unix_dialog_output(
            "zenity",
            &[
                "--file-selection",
                "--save",
                "--confirm-overwrite",
                "--filename",
                &start,
                &filter,
            ],
        )
        .or_else(|| {
            let kfilter = format!("*.{}|{}", kind.extension(), kind.filter_label());
            run_unix_dialog_output("kdialog", &["--getsavefilename", &start, &kfilter])
        })
    }
}

fn pick_open_path_unix(kind: FileDialogKind, initial_dir: Option<&Path>) -> Option<PathBuf> {
    let exts = kind.open_extensions();
    #[cfg(target_os = "macos")]
    {
        let _ = initial_dir;
        let type_list = exts
            .iter()
            .map(|ext| format!("\"{ext}\""))
            .collect::<Vec<_>>()
            .join(", ");
        let script = format!(
            "POSIX path of (choose file with prompt \"Open {}\" of type {{{type_list}}})",
            kind.filter_label(),
        );
        run_unix_dialog_output("osascript", &["-e", &script])
    }
    #[cfg(not(target_os = "macos"))]
    {
        let dir_str = initial_dir
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        let glob_list = exts
            .iter()
            .map(|ext| format!("*.{ext}"))
            .collect::<Vec<_>>()
            .join(" ");
        let filter = format!("--file-filter={} | {glob_list}", kind.filter_label());
        run_unix_dialog_output(
            "zenity",
            &["--file-selection", "--filename", &dir_str, &filter],
        )
        .or_else(|| {
            let kfilter = format!("{glob_list}|{}", kind.filter_label());
            run_unix_dialog_output("kdialog", &["--getopenfilename", &dir_str, &kfilter])
        })
    }
}

fn pick_open_image_path_unix(initial_dir: Option<&Path>) -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        let _ = initial_dir;
        let script =
            "POSIX path of (choose file with prompt \"Insert Image\" of type {\"public.image\"})";
        run_unix_dialog_output("osascript", &["-e", script])
    }
    #[cfg(not(target_os = "macos"))]
    {
        let dir_str = initial_dir
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        let filter = "--file-filter=Image Files | *.png *.svg *.jpg *.jpeg *.jfif *.webp *.gif *.bmp *.ico *.tif *.tiff *.tga *.qoi";
        run_unix_dialog_output(
            "zenity",
            &["--file-selection", "--filename", &dir_str, filter],
        )
        .or_else(|| {
            let kfilter =
                "*.png *.svg *.jpg *.jpeg *.jfif *.webp *.gif *.bmp *.ico *.tif *.tiff *.tga *.qoi|Image Files";
            run_unix_dialog_output("kdialog", &["--getopenfilename", &dir_str, kfilter])
        })
    }
}

fn read_clipboard_text_unix() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        let bytes = run_stdout_bytes("pbpaste", &[], MAX_CLIPBOARD_TEXT_BYTES)?;
        String::from_utf8(bytes).ok()
    }
    #[cfg(not(target_os = "macos"))]
    {
        let bytes = run_stdout_bytes(
            "wl-paste",
            &["--no-newline", "--type", "text/plain;charset=utf-8"],
            MAX_CLIPBOARD_TEXT_BYTES,
        )
        .or_else(|| run_stdout_bytes("wl-paste", &["--no-newline"], MAX_CLIPBOARD_TEXT_BYTES))
        .or_else(|| {
            run_stdout_bytes(
                "xclip",
                &["-selection", "clipboard", "-o"],
                MAX_CLIPBOARD_TEXT_BYTES,
            )
        })
        .or_else(|| {
            run_stdout_bytes(
                "xsel",
                &["--clipboard", "--output"],
                MAX_CLIPBOARD_TEXT_BYTES,
            )
        })?;
        String::from_utf8(bytes).ok()
    }
}

fn write_clipboard_text_unix(text: &str) -> bool {
    #[cfg(target_os = "macos")]
    {
        pipe_to_command("pbcopy", &[], text)
    }
    #[cfg(not(target_os = "macos"))]
    {
        pipe_to_command("wl-copy", &[], text)
            || pipe_to_command("xclip", &["-selection", "clipboard"], text)
            || pipe_to_command("xsel", &["--clipboard", "--input"], text)
    }
}

fn read_clipboard_image_unix() -> Option<ClipboardImage> {
    read_clipboard_image_candidates_unix().into_iter().next()
}

fn read_clipboard_image_candidates_unix() -> Vec<ClipboardImage> {
    #[cfg(target_os = "macos")]
    {
        read_macos_clipboard_images()
    }
    #[cfg(not(target_os = "macos"))]
    {
        read_linux_clipboard_images()
    }
}

#[cfg(target_os = "macos")]
fn read_macos_clipboard_images() -> Vec<ClipboardImage> {
    let mut out = Vec::new();
    for class_name in ["PNGf", "TIFF"] {
        let script = format!("try\nreturn the clipboard as «class {class_name}»\nend try");
        if let Some(raw) =
            run_stdout_bytes("osascript", &["-e", &script], MAX_CLIPBOARD_IMAGE_BYTES * 2)
            && let Ok(text) = std::str::from_utf8(&raw)
            && let Some(bytes) = parse_osascript_hex_data(text, MAX_CLIPBOARD_IMAGE_BYTES)
        {
            out.push(ClipboardImage::EncodedBytes(bytes));
        }
    }
    out
}

#[cfg(not(target_os = "macos"))]
fn read_linux_clipboard_images() -> Vec<ClipboardImage> {
    if let Some(types_raw) = run_stdout_bytes("wl-paste", &["--list-types"], 64 * 1024)
        && let Ok(types_str) = std::str::from_utf8(&types_raw)
    {
        let items = collect_linux_clipboard_from_types(types_str, |mime| {
            run_stdout_bytes("wl-paste", &["--type", mime], MAX_CLIPBOARD_IMAGE_BYTES)
        });
        if !items.is_empty() {
            return items;
        }
    }

    if let Some(types_raw) = run_stdout_bytes(
        "xclip",
        &["-selection", "clipboard", "-t", "TARGETS", "-o"],
        64 * 1024,
    ) && let Ok(types_str) = std::str::from_utf8(&types_raw)
    {
        return collect_linux_clipboard_from_types(types_str, |mime| {
            run_stdout_bytes(
                "xclip",
                &["-selection", "clipboard", "-t", mime, "-o"],
                MAX_CLIPBOARD_IMAGE_BYTES,
            )
        });
    }

    Vec::new()
}

#[cfg(not(target_os = "macos"))]
fn collect_linux_clipboard_from_types(
    types_listing: &str,
    mut fetch_mime: impl FnMut(&str) -> Option<Vec<u8>>,
) -> Vec<ClipboardImage> {
    let mut results = Vec::new();
    if let Some(mime) = pick_best_image_mime(types_listing)
        && let Some(bytes) = fetch_mime(mime)
    {
        results.push(ClipboardImage::EncodedBytes(bytes));
    }
    if types_listing
        .lines()
        .any(|line| line.trim().eq_ignore_ascii_case("text/uri-list"))
        && let Some(raw_uris) = fetch_mime("text/uri-list")
        && let Ok(uri_text) = std::str::from_utf8(&raw_uris)
    {
        for path in parse_file_uri_list(uri_text) {
            results.push(ClipboardImage::FilePath(path));
        }
    }
    results
}

#[cfg(any(not(target_os = "macos"), test))]
fn pick_best_image_mime(types_listing: &str) -> Option<&'static str> {
    PREFERRED_IMAGE_MIMES.into_iter().find(|preferred| {
        types_listing
            .lines()
            .any(|line| line.trim().eq_ignore_ascii_case(preferred))
    })
}

#[cfg(any(not(target_os = "macos"), test))]
fn parse_file_uri_list(uri_list: &str) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    for line in uri_list.lines().take(32) {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let Some(rest) = trimmed
            .strip_prefix("file://localhost")
            .or_else(|| trimmed.strip_prefix("file://"))
        else {
            continue;
        };
        if !rest.starts_with('/') {
            continue;
        }
        if let Some(decoded) = percent_decode_utf8(rest) {
            paths.push(PathBuf::from(decoded));
        }
    }
    paths
}

#[cfg(any(not(target_os = "macos"), test))]
fn percent_decode_utf8(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hi = hex_nibble(bytes[i + 1])?;
            let lo = hex_nibble(bytes[i + 2])?;
            out.push((hi << 4) | lo);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

#[cfg(any(target_os = "macos", test))]
fn parse_osascript_hex_data(output: &str, max_bytes: usize) -> Option<Vec<u8>> {
    let trimmed = output.trim();
    let inner = trimmed
        .strip_prefix("«data ")
        .and_then(|s| s.strip_suffix('»'))?;
    if inner.len() < 4 {
        return None;
    }
    let hex = inner.get(4..)?.trim();
    if hex.is_empty() || !hex.len().is_multiple_of(2) || hex.len() / 2 > max_bytes {
        return None;
    }
    let raw = hex.as_bytes();
    let mut bytes = Vec::with_capacity(raw.len() / 2);
    let mut i = 0;
    while i + 1 < raw.len() {
        let hi = hex_nibble(raw[i])?;
        let lo = hex_nibble(raw[i + 1])?;
        bytes.push((hi << 4) | lo);
        i += 2;
    }
    Some(bytes)
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn picks_preferred_image_mime_in_priority_order() {
        assert_eq!(
            pick_best_image_mime("text/plain\nimage/jpeg\nimage/png\n"),
            Some("image/png")
        );
        assert_eq!(
            pick_best_image_mime("text/html\nimage/webp\n"),
            Some("image/webp")
        );
        assert_eq!(
            pick_best_image_mime("text/html\nimage/svg+xml\n"),
            Some("image/svg+xml")
        );
        assert_eq!(pick_best_image_mime("text/plain\nUTF8_STRING\n"), None);
    }

    #[test]
    fn parses_file_uri_list_with_percent_encoding() {
        let uris = "# comment\nfile:///home/user/My%20Notes/sketch%201.png\nhttps://example.com/a.png\nfile://localhost/tmp/photo.jpg\n";
        let paths = parse_file_uri_list(uris);
        assert_eq!(
            paths,
            vec![
                PathBuf::from("/home/user/My Notes/sketch 1.png"),
                PathBuf::from("/tmp/photo.jpg"),
            ]
        );
    }

    #[test]
    fn parses_osascript_png_hex_and_rejects_malformed() {
        assert_eq!(
            parse_osascript_hex_data("«data PNGf89504E47»\n", 1024),
            Some(vec![0x89, 0x50, 0x4E, 0x47])
        );
        assert_eq!(parse_osascript_hex_data("«data PNGf895»", 1024), None);
        assert_eq!(parse_osascript_hex_data("«data PNGfZZZZ»", 1024), None);
        assert_eq!(parse_osascript_hex_data("«data PNGf89504E47»", 2), None);
    }

    #[test]
    fn macos_save_dialog_uses_on_run_argv_without_interpolating_untrusted_paths() {
        let evil_dir = Path::new("/tmp/x\" & (do shell script \"id\") & \"\\");
        let evil_name = "notes\"\\\n--evil.pcraft";
        let args = build_macos_save_dialog_args("PaperCraft Notebook", evil_name, Some(evil_dir));

        assert_eq!(args[0], "-e");
        assert!(args[1].contains("on run argv"));
        assert!(!args[1].contains("do shell script"));
        assert!(!args[1].contains(evil_name));
        assert!(!args[1].contains("tmp/x"));
        assert_eq!(args[2], "--");
        assert_eq!(args[3], "Save PaperCraft Notebook");
        assert_eq!(args[4], evil_name);
        assert_eq!(args[5], evil_dir.to_string_lossy());

        let no_dir_args = build_macos_save_dialog_args("PDF", "-leading-dash.pdf", None);
        assert_eq!(no_dir_args.len(), 5);
        assert_eq!(no_dir_args[2], "--");
        assert_eq!(no_dir_args[4], "-leading-dash.pdf");
    }

    #[test]
    fn unix_cups_print_helpers_parse_printers_titles_and_errors() {
        assert_eq!(sanitize_print_job_title("-evil\n\tTitle"), "_evil Title");
        assert_eq!(sanitize_print_job_title("  \x00 "), "PaperCraft Notebook");

        assert_eq!(
            parse_lpstat_default_printer("system default destination: HP_LaserJet_M404\n"),
            Some("HP_LaserJet_M404".to_string())
        );
        assert_eq!(
            parse_lpstat_default_printer("no system default destination"),
            None
        );

        assert_eq!(
            parse_lp_request_printer("request id is Canon_TS8300-42 (1 file(s))\n"),
            Some("Canon_TS8300".to_string())
        );
        assert_eq!(parse_lp_request_printer("request id is badtoken"), None);

        assert!(
            classify_cups_error("lp: Error - No default destination.")
                .contains("No default printer")
        );
        assert!(classify_cups_error("lp: Error - scheduler is not running.").contains("CUPS"));
        assert!(classify_cups_error("lp: Permission denied").contains("Permission denied"));
    }
}

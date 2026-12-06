//! Cross-platform desktop helpers for folder picking, file manager opening, and clipboard copy.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc;

/// Opens a native folder selection dialog on a background thread and notifies `ctx` when done.
pub fn pick_folder_async(
    initial_dir: Option<PathBuf>,
    ctx: egui::Context,
) -> mpsc::Receiver<Option<PathBuf>> {
    let (tx, rx) = mpsc::sync_channel(1);
    let tx_thread = tx.clone();
    let spawn_res = std::thread::Builder::new()
        .name("papercraft-folder-picker".to_string())
        .spawn(move || {
            let chosen = pick_folder_blocking(initial_dir.as_deref());
            let _ = tx_thread.send(chosen);
            ctx.request_repaint();
        });
    if spawn_res.is_err() {
        let _ = tx.send(None);
    }
    rx
}

#[cfg(any(target_os = "macos", test))]
fn build_macos_folder_picker_args(prompt: &str, initial_dir: Option<&Path>) -> Vec<String> {
    match initial_dir {
        Some(dir) => vec![
            "-e".to_string(),
            "on run argv\n  return POSIX path of (choose folder with prompt (item 1 of argv) default location POSIX file (item 2 of argv))\nend run".to_string(),
            "--".to_string(),
            prompt.to_string(),
            dir.to_string_lossy().into_owned(),
        ],
        None => vec![
            "-e".to_string(),
            "on run argv\n  return POSIX path of (choose folder with prompt (item 1 of argv))\nend run".to_string(),
            "--".to_string(),
            prompt.to_string(),
        ],
    }
}

fn pick_folder_blocking(initial_dir: Option<&Path>) -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        papercraft_tablet::windows::pick_folder("Choose PaperCraft Server Data Folder", initial_dir)
    }
    #[cfg(target_os = "macos")]
    {
        let args = build_macos_folder_picker_args(
            "Choose PaperCraft Server Data Folder",
            initial_dir.filter(|p| p.exists()),
        );
        let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
        run_stdout_path("osascript", &arg_refs)
    }
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        let dir_arg = initial_dir
            .filter(|p| p.exists())
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|| ".".to_string());
        run_stdout_path(
            "zenity",
            &[
                "--file-selection",
                "--directory",
                "--title",
                "Choose PaperCraft Server Data Folder",
                "--filename",
                &dir_arg,
            ],
        )
        .or_else(|| {
            run_stdout_path(
                "kdialog",
                &[
                    "--getexistingdirectory",
                    &dir_arg,
                    "--title",
                    "Choose PaperCraft Server Data Folder",
                ],
            )
        })
    }
}

#[cfg(not(target_os = "windows"))]
fn run_stdout_path(program: &str, args: &[&str]) -> Option<PathBuf> {
    let out = std::process::Command::new(program)
        .args(args)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!text.is_empty()).then(|| PathBuf::from(text))
}

/// Ensures `path` exists and opens it in the system file manager.
pub fn open_folder_in_file_manager(path: &Path) -> Result<(), String> {
    fs::create_dir_all(path).map_err(|err| {
        format!(
            "Could not open or create folder `{}`: {err}",
            path.display()
        )
    })?;

    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("explorer.exe")
            .arg(path)
            .spawn()
            .map_err(|err| format!("Could not open Windows Explorer: {err}"))?;
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(path)
            .spawn()
            .map_err(|err| format!("Could not open Finder: {err}"))?;
    }
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        std::process::Command::new("xdg-open")
            .arg(path)
            .spawn()
            .map_err(|err| format!("Could not open file manager: {err}"))?;
    }
    Ok(())
}

/// Copies `text` to the OS clipboard cleanly even if the UI window is hidden.
pub fn copy_text_to_clipboard(text: &str) -> bool {
    #[cfg(target_os = "windows")]
    {
        papercraft_tablet::windows::write_clipboard_text(text)
    }
    #[cfg(target_os = "macos")]
    {
        pipe_to_clipboard_command("pbcopy", &[], text)
    }
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        pipe_to_clipboard_command("wl-copy", &[], text)
            || pipe_to_clipboard_command("xclip", &["-selection", "clipboard"], text)
            || pipe_to_clipboard_command("xsel", &["--clipboard", "--input"], text)
    }
}

#[cfg(not(target_os = "windows"))]
fn pipe_to_clipboard_command(program: &str, args: &[&str], text: &str) -> bool {
    use std::io::Write;
    use std::process::{Command, Stdio};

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

/// Validates an HTTP(S) release URL and opens it in the system's default browser.
pub fn open_url_in_browser(url: &str) -> Result<(), String> {
    let trimmed = url.trim();
    let safe = !trimmed.is_empty()
        && trimmed.len() <= 2048
        && !trimmed.chars().any(|c| c.is_control() || c.is_whitespace())
        && (trimmed.starts_with("https://")
            || papercraft_updater::manifest::is_loopback_http_url(trimmed));
    if !safe {
        return Err("Refused to open an unsafe external URL.".to_string());
    }

    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("rundll32.exe")
            .args(["url.dll,FileProtocolHandler", trimmed])
            .spawn()
            .map_err(|err| format!("Could not open web browser: {err}"))?;
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(trimmed)
            .spawn()
            .map_err(|err| format!("Could not open web browser: {err}"))?;
    }
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        std::process::Command::new("xdg-open")
            .arg(trimmed)
            .spawn()
            .map_err(|err| format!("Could not open web browser: {err}"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_folder_picker_uses_on_run_argv_without_interpolating_paths() {
        let evil_dir = Path::new("/tmp/bad\" & (do shell script \"id\") & \"\\");
        let args =
            build_macos_folder_picker_args("Choose PaperCraft Server Data Folder", Some(evil_dir));
        assert_eq!(args[0], "-e");
        assert!(args[1].contains("on run argv"));
        assert!(!args[1].contains("do shell script"));
        assert!(!args[1].contains("tmp/bad"));
        assert_eq!(args[2], "--");
        assert_eq!(args[3], "Choose PaperCraft Server Data Folder");
        assert_eq!(args[4], evil_dir.to_string_lossy());

        let none_args = build_macos_folder_picker_args("Choose Folder", None);
        assert_eq!(none_args.len(), 4);
        assert_eq!(none_args[2], "--");
        assert_eq!(none_args[3], "Choose Folder");
    }
}

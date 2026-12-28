//! Platform-aware binary staging verification, atomic self-replacement, and relaunch.

use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::UpdateError;
use crate::manifest::{
    AppId, AssetFormat, InstallChannel, MSI_INSTALL_MARKER_FILE, PORTABLE_MARKER_FILE,
};
use crate::version::SemVer;

/// Windows Installer property passed on auto-updates so the MSI relaunches the app after `InstallFinalize`.
pub const MSI_LAUNCH_AFTER_UPDATE_PROP: &str = "LAUNCHAFTERUPDATE=1";

/// OLE2 Compound File header magic shared by all valid Windows Installer (`.msi`) databases.
pub const MSI_OLE2_MAGIC: [u8; 8] = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];

const MAX_MARKER_BYTES: u64 = 4096;

/// Whether the current executable location supports in-place self-replacement.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstallCapability {
    Supported {
        target_path: PathBuf,
        staging_dir: PathBuf,
    },
    ReadOnly {
        target_path: PathBuf,
        reason: String,
    },
    UnsupportedLayout {
        reason: String,
    },
}

/// Verified downloaded update staged on disk and ready to swap on restart.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StagedUpdate {
    pub app: AppId,
    pub version: SemVer,
    pub staged_path: PathBuf,
    pub target_path: PathBuf,
    pub format: AssetFormat,
    pub sha256: String,
}

/// Returns the per-user temporary staging folder used for downloaded `.msi` updates and logs.
#[must_use]
pub fn msi_staging_dir() -> PathBuf {
    std::env::temp_dir().join("PaperCraft-Updates")
}

/// Returns `true` when `exe_dir` contains a valid `.papercraft-installed` marker with `install_kind=msi`.
#[must_use]
pub fn has_msi_install_marker(exe_dir: &Path, app: AppId) -> bool {
    let marker = exe_dir.join(MSI_INSTALL_MARKER_FILE);
    let Ok(meta) = fs::metadata(&marker) else {
        return false;
    };
    if !meta.is_file() || meta.len() > MAX_MARKER_BYTES {
        return false;
    }
    let Ok(text) = fs::read_to_string(&marker) else {
        return false;
    };
    let mut is_msi = false;
    let mut marker_app: Option<&str> = None;
    for raw_line in text.lines() {
        let trimmed = raw_line.trim();
        let Some((key, val)) = trimmed.split_once('=') else {
            continue;
        };
        let k = key.trim();
        let v = val.trim();
        if k.eq_ignore_ascii_case("install_kind") && v.eq_ignore_ascii_case("msi") {
            is_msi = true;
        } else if k.eq_ignore_ascii_case("app") {
            marker_app = Some(v);
        }
    }
    if !is_msi {
        return false;
    }
    marker_app.is_none_or(|val| val.eq_ignore_ascii_case(app.manifest_key()))
}

/// Returns `true` when `exe_dir` contains an explicit `portable.txt` opt-in marker.
#[must_use]
pub fn has_portable_marker(exe_dir: &Path) -> bool {
    exe_dir.join(PORTABLE_MARKER_FILE).is_file()
}

fn normalize_windows_dir_for_compare(path: &Path) -> String {
    let raw = path.to_string_lossy();
    let stripped = raw.strip_prefix(r"\\?\").unwrap_or(&raw).replace('/', "\\");
    stripped.trim_end_matches('\\').to_ascii_lowercase()
}

/// Detects whether the currently running binary is a Windows MSI install or a standalone portable build.
#[must_use]
pub fn detect_install_channel(app: AppId) -> InstallChannel {
    let Ok(exe) = std::env::current_exe() else {
        return InstallChannel::Portable;
    };
    #[cfg(target_os = "windows")]
    let reg_dir = {
        let key = app.windows_registry_key();
        papercraft_tablet::windows::read_hkcu_reg_sz(key, "InstallFolder")
            .ok()
            .flatten()
            .or_else(|| {
                papercraft_tablet::windows::read_hklm_reg_sz(key, "InstallFolder")
                    .ok()
                    .flatten()
            })
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from)
    };
    #[cfg(not(target_os = "windows"))]
    let reg_dir: Option<PathBuf> = None;

    detect_install_channel_for(app, &exe, reg_dir.as_deref(), std::env::consts::OS)
}

/// Pure install-channel detector for deterministic cross-platform tests.
#[must_use]
pub fn detect_install_channel_for(
    app: AppId,
    current_exe: &Path,
    registry_install_folder: Option<&Path>,
    target_os: &str,
) -> InstallChannel {
    if target_os != "windows" {
        return InstallChannel::Portable;
    }
    let Some(exe_dir) = current_exe.parent().filter(|p| !p.as_os_str().is_empty()) else {
        return InstallChannel::Portable;
    };
    if has_portable_marker(exe_dir) {
        return InstallChannel::Portable;
    }
    if has_msi_install_marker(exe_dir, app) {
        return InstallChannel::WindowsMsi;
    }
    if let Some(reg_dir) = registry_install_folder {
        let norm_reg = normalize_windows_dir_for_compare(reg_dir);
        let norm_exe = normalize_windows_dir_for_compare(exe_dir);
        if !norm_reg.is_empty() && norm_reg == norm_exe {
            return InstallChannel::WindowsMsi;
        }
    }
    InstallChannel::Portable
}

/// Convenience helper returning `true` when the running binary is managed by Windows Installer (`.msi`).
#[must_use]
pub fn is_msi_installed(app: AppId) -> bool {
    detect_install_channel(app).is_windows_msi()
}

/// Returns `true` when `path` begins with the OLE2 Compound File header used by `.msi` packages.
pub fn looks_like_msi_file(path: &Path) -> Result<bool, UpdateError> {
    let mut file = File::open(path).map_err(|err| {
        UpdateError::Io(format!(
            "could not open installer `{}`: {err}",
            path.display()
        ))
    })?;
    let mut header = [0_u8; 8];
    let mut filled = 0usize;
    while filled < header.len() {
        let n = file.read(&mut header[filled..]).map_err(|err| {
            UpdateError::Io(format!(
                "could not read installer `{}`: {err}",
                path.display()
            ))
        })?;
        if n == 0 {
            break;
        }
        filled += n;
    }
    Ok(filled == header.len() && header == MSI_OLE2_MAGIC)
}

/// Probes whether this running binary can replace itself in place for `format`.
#[must_use]
pub fn probe_install_capability(app: AppId, format: AssetFormat) -> InstallCapability {
    let channel = detect_install_channel(app);
    probe_install_capability_with_channel(app, format, channel)
}

/// Probes install capability for an explicit [`InstallChannel`].
#[must_use]
pub fn probe_install_capability_with_channel(
    app: AppId,
    format: AssetFormat,
    channel: InstallChannel,
) -> InstallCapability {
    let Ok(exe) = std::env::current_exe() else {
        return InstallCapability::UnsupportedLayout {
            reason: "Could not locate the running executable path.".to_string(),
        };
    };
    let appimage_env = std::env::var_os("APPIMAGE").map(PathBuf::from);
    let msi_stage =
        (std::env::consts::OS == "windows" && format == AssetFormat::Msi).then(msi_staging_dir);
    probe_install_capability_for_channel(
        app,
        format,
        channel,
        &exe,
        appimage_env.as_deref(),
        msi_stage.as_deref(),
        std::env::consts::OS,
    )
}

/// Pure helper allowing deterministic cross-platform layout tests.
#[must_use]
pub fn probe_install_capability_for(
    app: AppId,
    format: AssetFormat,
    current_exe: &Path,
    appimage_env: Option<&Path>,
    target_os: &str,
) -> InstallCapability {
    probe_install_capability_for_channel(
        app,
        format,
        InstallChannel::Portable,
        current_exe,
        appimage_env,
        None,
        target_os,
    )
}

/// Pure install-capability helper incorporating [`InstallChannel`] and an optional MSI staging dir.
#[must_use]
pub fn probe_install_capability_for_channel(
    app: AppId,
    format: AssetFormat,
    channel: InstallChannel,
    current_exe: &Path,
    appimage_env: Option<&Path>,
    msi_staging_override: Option<&Path>,
    target_os: &str,
) -> InstallCapability {
    if format == AssetFormat::Unknown {
        return unsupported_layout_for(format, target_os);
    }
    if channel == InstallChannel::WindowsMsi && format != AssetFormat::Msi {
        return InstallCapability::UnsupportedLayout {
            reason: "This PaperCraft installation is managed by Windows Installer (.msi) and cannot be overwritten with a portable executable. Download the .msi installer from GitHub Releases."
                .to_string(),
        };
    }
    if target_os == "windows" && format == AssetFormat::Msi {
        let staging_dir = msi_staging_override.map_or_else(msi_staging_dir, Path::to_path_buf);
        if let Err(err) = fs::create_dir_all(&staging_dir) {
            return InstallCapability::ReadOnly {
                target_path: current_exe.to_path_buf(),
                reason: format!(
                    "Temporary update folder `{}` could not be created ({err}). Download the .msi installer from GitHub Releases.",
                    staging_dir.display()
                ),
            };
        }
        return match check_dir_writable(&staging_dir) {
            Ok(()) => InstallCapability::Supported {
                target_path: current_exe.to_path_buf(),
                staging_dir,
            },
            Err(err) => InstallCapability::ReadOnly {
                target_path: current_exe.to_path_buf(),
                reason: format!(
                    "Temporary update folder `{}` is not writable ({err}). Download the .msi installer from GitHub Releases.",
                    staging_dir.display()
                ),
            },
        };
    }

    let Some(target_path) = resolve_target_path(app, format, current_exe, appimage_env, target_os)
    else {
        return unsupported_layout_for(format, target_os);
    };

    let Some(staging_dir) = target_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(Path::to_path_buf)
    else {
        return InstallCapability::UnsupportedLayout {
            reason: format!(
                "Could not determine a parent folder for `{}`.",
                target_path.display()
            ),
        };
    };

    match check_dir_writable(&staging_dir) {
        Ok(()) => InstallCapability::Supported {
            target_path,
            staging_dir,
        },
        Err(err) => InstallCapability::ReadOnly {
            target_path,
            reason: format!(
                "Folder `{}` is not writable ({err}). Install from the release page or move the app to a writable folder.",
                staging_dir.display()
            ),
        },
    }
}

fn unsupported_layout_for(format: AssetFormat, target_os: &str) -> InstallCapability {
    let reason = match (target_os, format) {
        ("macos", AssetFormat::MacOsAppTarGz) => {
            "In-app updates on macOS require running from the .app bundle. Download the latest release from GitHub."
                .to_string()
        }
        _ => format!(
            "Automatic replacement is not supported for {format:?} on {target_os}. Download the update from GitHub."
        ),
    };
    InstallCapability::UnsupportedLayout { reason }
}

fn resolve_target_path(
    _app: AppId,
    format: AssetFormat,
    current_exe: &Path,
    appimage_env: Option<&Path>,
    target_os: &str,
) -> Option<PathBuf> {
    match (target_os, format) {
        ("windows", AssetFormat::Exe | AssetFormat::Binary) => Some(current_exe.to_path_buf()),
        ("linux", AssetFormat::AppImage | AssetFormat::Binary) => {
            if let Some(img) = appimage_env.filter(|p| !p.as_os_str().is_empty()) {
                Some(img.to_path_buf())
            } else {
                Some(current_exe.to_path_buf())
            }
        }
        ("macos", AssetFormat::MacOsAppTarGz) => macos_app_bundle_root(current_exe),
        ("macos", AssetFormat::Binary) => Some(current_exe.to_path_buf()),
        _ => None,
    }
}

/// Returns `<Name>.app` when `exe_path` points to `<Name>.app/Contents/MacOS/<bin>`.
#[must_use]
pub fn macos_app_bundle_root(exe_path: &Path) -> Option<PathBuf> {
    let macos_dir = exe_path.parent()?;
    let contents_dir = macos_dir.parent()?;
    let bundle_dir = contents_dir.parent()?;
    let is_bundle = macos_dir.file_name().and_then(|n| n.to_str()) == Some("MacOS")
        && contents_dir.file_name().and_then(|n| n.to_str()) == Some("Contents")
        && bundle_dir
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("app"));
    is_bundle.then(|| bundle_dir.to_path_buf())
}

fn check_dir_writable(dir: &Path) -> Result<(), String> {
    let pid = std::process::id();
    let probe_path = dir.join(format!(".papercraft-update-probe-{pid}"));
    let _ = fs::remove_file(&probe_path);
    match OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe_path)
    {
        Ok(file) => {
            drop(file);
            let _ = fs::remove_file(&probe_path);
            Ok(())
        }
        Err(err) => Err(err.to_string()),
    }
}

/// CLI argument passed to the updated binary when relaunched automatically after an in-app update.
pub const UPDATE_RELAUNCH_ARG: &str = "--update-relaunch";

/// Summary of startup cleanup for stale updater backup and staging artifacts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CleanupReport {
    /// True when a `.old` backup of the previous executable still exists after removal
    /// attempts (e.g. on Windows while the pre-update process is still shutting down).
    pub previous_binary_still_running: bool,
}

/// Best-effort startup cleanup for backup `.old` and interrupted `.update.part` / `.update.stage` files.
pub fn cleanup_stale_files(app: AppId) {
    let _ = cleanup_stale_files_with_report(app);
}

/// Best-effort startup cleanup returning whether a previous `.old` executable remained locked.
pub fn cleanup_stale_files_with_report(app: AppId) -> CleanupReport {
    let Ok(exe) = std::env::current_exe() else {
        return CleanupReport::default();
    };
    let appimage_env = std::env::var_os("APPIMAGE").map(PathBuf::from);
    let target = if let Some(img) = appimage_env.filter(|p| !p.as_os_str().is_empty()) {
        img
    } else if let Some(bundle) = macos_app_bundle_root(&exe) {
        bundle
    } else {
        exe
    };
    let report = cleanup_stale_files_near_target_with_report(&target, app);
    cleanup_stale_msi_staging_files(&msi_staging_dir(), app);
    report
}

/// Removes stale `.update.msi`, `.update.part`, and `.update.stage` files for `app` in `staging_dir`.
pub fn cleanup_stale_msi_staging_files(staging_dir: &Path, app: AppId) {
    let prefix = app.manifest_key();
    let Ok(entries) = fs::read_dir(staging_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let is_app_msi_artifact = name.starts_with(prefix)
            && (name.ends_with(".update.msi")
                || name.ends_with(".update.part")
                || name.ends_with(".update.stage"));
        let is_probe = name.starts_with(".papercraft-update-probe-");
        if is_app_msi_artifact || is_probe {
            remove_path_best_effort(&path);
        }
    }
}

/// Removes stale `.old`, `.update.part`, and `.update.stage` artifacts next to `target_path`.
pub fn cleanup_stale_files_near_target(target_path: &Path, app: AppId) {
    let _ = cleanup_stale_files_near_target_with_report(target_path, app);
}

/// Removes stale artifacts next to `target_path` and reports whether a `.old` backup still exists.
pub fn cleanup_stale_files_near_target_with_report(
    target_path: &Path,
    app: AppId,
) -> CleanupReport {
    let mut report = CleanupReport::default();
    let Some(dir) = target_path.parent().filter(|p| !p.as_os_str().is_empty()) else {
        return report;
    };
    if let Some(target_name) = target_path.file_name().and_then(|n| n.to_str()) {
        let old_primary = dir.join(format!("{target_name}.old"));
        if remove_backup_and_check_remaining(&old_primary) {
            report.previous_binary_still_running = true;
        }
        for idx in 1..=5 {
            let indexed = dir.join(format!("{target_name}.old.{idx}"));
            if remove_backup_and_check_remaining(&indexed) {
                report.previous_binary_still_running = true;
            }
        }
    }

    let prefix = app.manifest_key();
    let Ok(entries) = fs::read_dir(dir) else {
        return report;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let is_app_staging = name.starts_with(prefix)
            && (name.ends_with(".update.part") || name.ends_with(".update.stage"));
        let is_temp_dir_or_probe = name.starts_with(".papercraft-update-stage-")
            || name.starts_with(".papercraft-update-probe-");
        if is_app_staging || is_temp_dir_or_probe {
            remove_path_best_effort(&path);
        }
    }
    report
}

fn remove_backup_and_check_remaining(path: &Path) -> bool {
    if fs::symlink_metadata(path).is_err() {
        return false;
    }
    remove_path_best_effort(path);
    fs::symlink_metadata(path).is_ok()
}

fn remove_path_best_effort(path: &Path) {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return;
    };
    if meta.is_dir() {
        let _ = fs::remove_dir_all(path);
    } else {
        let _ = fs::remove_file(path);
    }
}

/// Swaps the staged update onto `target_path` using the OS-safe replacement strategy.
pub fn replace_binary_on_disk(
    staged_path: &Path,
    target_path: &Path,
    format: AssetFormat,
    app: AppId,
) -> Result<PathBuf, UpdateError> {
    if !staged_path.is_file() {
        return Err(UpdateError::Io(format!(
            "staged update file `{}` is missing",
            staged_path.display()
        )));
    }

    if format == AssetFormat::MacOsAppTarGz {
        return replace_macos_app_bundle(staged_path, target_path, app);
    }

    #[cfg(target_os = "windows")]
    {
        let _ = app;
        replace_windows_executable(staged_path, target_path)?;
        Ok(target_path.to_path_buf())
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = app;
        set_unix_executable_permissions(staged_path)?;
        fs::rename(staged_path, target_path).map_err(|err| {
            UpdateError::Io(format!(
                "could not replace `{}` with `{}`: {err}",
                target_path.display(),
                staged_path.display()
            ))
        })?;
        Ok(target_path.to_path_buf())
    }
}

#[cfg(any(target_os = "windows", test))]
fn choose_free_backup_path(target_path: &Path) -> Result<PathBuf, UpdateError> {
    let target_name = target_path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| {
            UpdateError::Io(format!(
                "invalid target executable path `{}`",
                target_path.display()
            ))
        })?;
    let primary = target_path.with_file_name(format!("{target_name}.old"));
    if !primary.exists() || remove_if_not_locked(&primary) {
        return Ok(primary);
    }
    for idx in 1..=32 {
        let candidate = target_path.with_file_name(format!("{target_name}.old.{idx}"));
        if !candidate.exists() || remove_if_not_locked(&candidate) {
            return Ok(candidate);
        }
    }
    Err(UpdateError::Io(
        "could not allocate a backup filename next to the executable".to_string(),
    ))
}

#[cfg(any(target_os = "windows", test))]
fn remove_if_not_locked(path: &Path) -> bool {
    if let Ok(meta) = fs::symlink_metadata(path) {
        if meta.is_dir() {
            fs::remove_dir_all(path).is_ok()
        } else {
            fs::remove_file(path).is_ok()
        }
    } else {
        true
    }
}

#[cfg(any(target_os = "windows", test))]
fn replace_windows_executable(staged_path: &Path, target_path: &Path) -> Result<(), UpdateError> {
    let backup_path = choose_free_backup_path(target_path)?;
    if target_path.exists() {
        fs::rename(target_path, &backup_path).map_err(|err| {
            UpdateError::Io(format!(
                "could not move current executable `{}` aside: {err}",
                target_path.display()
            ))
        })?;
    }

    if let Err(err) = fs::rename(staged_path, target_path) {
        if backup_path.exists() {
            let _ = fs::rename(&backup_path, target_path);
        }
        return Err(UpdateError::Io(format!(
            "could not install new executable `{}`: {err}",
            target_path.display()
        )));
    }
    Ok(())
}

#[cfg(unix)]
fn set_unix_executable_permissions(path: &Path) -> Result<(), UpdateError> {
    use std::os::unix::fs::PermissionsExt;

    let perms = fs::Permissions::from_mode(0o755);
    fs::set_permissions(path, perms).map_err(|err| {
        UpdateError::Io(format!(
            "could not mark `{}` executable: {err}",
            path.display()
        ))
    })
}

fn replace_macos_app_bundle(
    archive_path: &Path,
    target_bundle: &Path,
    app: AppId,
) -> Result<PathBuf, UpdateError> {
    let parent_dir = target_bundle
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or_else(|| {
            UpdateError::Io(format!(
                "could not resolve parent directory for `{}`",
                target_bundle.display()
            ))
        })?;
    let stage_dir = parent_dir.join(format!(".papercraft-update-stage-{}", std::process::id()));
    let _ = fs::remove_dir_all(&stage_dir);
    fs::create_dir_all(&stage_dir).map_err(|err| {
        UpdateError::Io(format!(
            "could not create staging directory `{}`: {err}",
            stage_dir.display()
        ))
    })?;

    let res = extract_and_swap_bundle(archive_path, &stage_dir, target_bundle, app);
    let _ = fs::remove_dir_all(&stage_dir);
    if res.is_ok() {
        let _ = fs::remove_file(archive_path);
    }
    res
}

fn extract_and_swap_bundle(
    archive_path: &Path,
    stage_dir: &Path,
    target_bundle: &Path,
    app: AppId,
) -> Result<PathBuf, UpdateError> {
    let status = Command::new("/usr/bin/tar")
        .arg("-xzf")
        .arg(archive_path)
        .arg("-C")
        .arg(stage_dir)
        .status()
        .map_err(|err| UpdateError::Io(format!("failed to invoke tar for extraction: {err}")))?;
    if !status.success() {
        return Err(UpdateError::Io(format!(
            "failed to extract update archive (tar exited with {status})"
        )));
    }

    let extracted_bundle = find_extracted_macos_bundle(stage_dir, app)?;

    let backup_path = target_bundle.with_file_name(format!(
        "{}.old",
        target_bundle
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(app.macos_app_bundle_name())
    ));
    let _ = fs::remove_dir_all(&backup_path);
    if target_bundle.exists() {
        fs::rename(target_bundle, &backup_path).map_err(|err| {
            UpdateError::Io(format!(
                "could not move existing bundle `{}` aside: {err}",
                target_bundle.display()
            ))
        })?;
    }

    if let Err(err) = fs::rename(&extracted_bundle, target_bundle) {
        if backup_path.exists() {
            let _ = fs::rename(&backup_path, target_bundle);
        }
        return Err(UpdateError::Io(format!(
            "could not move new bundle into place at `{}`: {err}",
            target_bundle.display()
        )));
    }

    let _ = fs::remove_dir_all(&backup_path);
    Ok(target_bundle.to_path_buf())
}

fn find_extracted_macos_bundle(stage_dir: &Path, app: AppId) -> Result<PathBuf, UpdateError> {
    let mut matched: Option<(&str, PathBuf, fs::Metadata)> = None;
    for bundle_name in std::iter::once(app.macos_app_bundle_name())
        .chain(app.legacy_macos_app_bundle_names().iter().copied())
    {
        let candidate = stage_dir.join(bundle_name);
        if let Ok(meta) = fs::symlink_metadata(&candidate) {
            matched = Some((bundle_name, candidate, meta));
            break;
        }
    }

    let Some((bundle_name, extracted_bundle, meta)) = matched else {
        return Err(UpdateError::InvalidManifest(format!(
            "archive did not contain `{}`",
            app.macos_app_bundle_name()
        )));
    };
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err(UpdateError::InvalidManifest(format!(
            "extracted `{bundle_name}` is not a valid application bundle"
        )));
    }

    let expected_exe = extracted_bundle
        .join("Contents")
        .join("MacOS")
        .join(app.executable_name());
    if !expected_exe.is_file() {
        return Err(UpdateError::InvalidManifest(format!(
            "extracted bundle is missing `{}`",
            app.executable_name()
        )));
    }

    Ok(extracted_bundle)
}

/// Launches the newly replaced binary or bundle as a detached child process.
pub fn spawn_relaunched_app(launch_path: &Path, format: AssetFormat) -> Result<(), UpdateError> {
    #[cfg(target_os = "macos")]
    {
        if format == AssetFormat::MacOsAppTarGz {
            Command::new("open")
                .arg("-n")
                .arg(launch_path)
                .arg("--args")
                .arg(UPDATE_RELAUNCH_ARG)
                .spawn()
                .map_err(|err| UpdateError::RelaunchFailed(err.to_string()))?;
            return Ok(());
        }
    }

    let mut cmd = Command::new(launch_path);
    #[cfg(target_os = "linux")]
    {
        let _ = format;
        // Clear AppImage mount environment variables so the newly launched AppImage mounts itself fresh.
        cmd.env_remove("APPIMAGE")
            .env_remove("APPDIR")
            .env_remove("ARGV0")
            .env_remove("OWD");
    }
    #[cfg(not(target_os = "linux"))]
    let _ = format;

    cmd.arg(UPDATE_RELAUNCH_ARG);
    cmd.spawn()
        .map_err(|err| UpdateError::RelaunchFailed(err.to_string()))?;
    Ok(())
}

/// Installs `staged` in place and launches the updated process.
pub fn apply_staged_update_and_relaunch(staged: &StagedUpdate) -> Result<(), UpdateError> {
    apply_staged_update_and_relaunch_with_shortcut(staged, false)
}

/// Installs `staged` in place, refreshes the OS Desktop shortcut when requested, and relaunches.
pub fn apply_staged_update_and_relaunch_with_shortcut(
    staged: &StagedUpdate,
    sync_desktop_shortcut: bool,
) -> Result<(), UpdateError> {
    apply_staged_update_and_relaunch_with_hooks(staged, sync_desktop_shortcut, || {})
}

/// Builds the exact `msiexec.exe` argument vector for a passive, non-rebooting MSI upgrade.
#[must_use]
pub fn build_msiexec_upgrade_args(msi_path: &Path, log_path: &Path) -> Vec<OsString> {
    vec![
        OsString::from("/i"),
        msi_path.as_os_str().to_os_string(),
        OsString::from("/passive"),
        OsString::from("/norestart"),
        OsString::from("/l*v"),
        log_path.as_os_str().to_os_string(),
        OsString::from(MSI_LAUNCH_AFTER_UPDATE_PROP),
    ]
}

#[cfg(target_os = "windows")]
fn resolve_msiexec_path() -> PathBuf {
    if let Some(sys_root) = std::env::var_os("SystemRoot").filter(|v| !v.is_empty()) {
        let candidate = PathBuf::from(sys_root).join("System32").join("msiexec.exe");
        if candidate.is_file() {
            return candidate;
        }
    }
    PathBuf::from("msiexec.exe")
}

/// Spawns `msiexec.exe` to apply a verified `.msi` upgrade passively and relaunch the app.
pub fn spawn_windows_msi_upgrade(staged_msi: &Path, app: AppId) -> Result<(), UpdateError> {
    #[cfg(target_os = "windows")]
    {
        let stage_dir = msi_staging_dir();
        let _ = fs::create_dir_all(&stage_dir);
        let log_path = stage_dir.join(format!("{}-last-msi-update.log", app.manifest_key()));
        let args = build_msiexec_upgrade_args(staged_msi, &log_path);
        Command::new(resolve_msiexec_path())
            .args(args)
            .spawn()
            .map_err(|err| {
                UpdateError::RelaunchFailed(format!(
                    "Could not start Windows Installer (msiexec.exe): {err}"
                ))
            })?;
        Ok(())
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (staged_msi, app);
        Err(UpdateError::UnsupportedInstall(
            "Windows Installer (.msi) upgrades are only supported on Windows.".to_string(),
        ))
    }
}

/// Installs `staged` in place, optionally refreshes the OS Desktop shortcut, invokes
/// `before_relaunch` once the replacement succeeds, and then relaunches the updated binary.
pub fn apply_staged_update_and_relaunch_with_hooks<F>(
    staged: &StagedUpdate,
    sync_desktop_shortcut: bool,
    before_relaunch: F,
) -> Result<(), UpdateError>
where
    F: FnOnce(),
{
    if staged.format == AssetFormat::Msi {
        let is_msi_ext = staged
            .staged_path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("msi"));
        if !staged.staged_path.is_file()
            || !is_msi_ext
            || !looks_like_msi_file(&staged.staged_path)?
        {
            return Err(UpdateError::InvalidManifest(
                "Staged update is not a valid Windows Installer (.msi) package.".to_string(),
            ));
        }
        before_relaunch();
        return spawn_windows_msi_upgrade(&staged.staged_path, staged.app);
    }

    let launch_path = replace_binary_on_disk(
        &staged.staged_path,
        &staged.target_path,
        staged.format,
        staged.app,
    )?;
    if sync_desktop_shortcut
        && let Err(err) =
            crate::shortcut::sync_desktop_shortcut_for_target(staged.app, &launch_path, true)
    {
        log::warn!("Update succeeded, but refreshing the Desktop shortcut failed: {err}");
    }
    before_relaunch();
    spawn_relaunched_app(&launch_path, staged.format)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    struct TempDirGuard(PathBuf);
    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn temp_dir(label: &str) -> TempDirGuard {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let p = std::env::temp_dir().join(format!("pc_upd_inst_{label}_{nanos}"));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        TempDirGuard(p)
    }

    #[test]
    fn resolves_platform_layouts_and_macos_bundle_roots() {
        let tmp = temp_dir("layout");
        let win_exe = tmp.0.join("papercraft.exe");
        assert!(matches!(
            probe_install_capability_for(
                AppId::PaperCraft,
                AssetFormat::Exe,
                &win_exe,
                None,
                "windows"
            ),
            InstallCapability::Supported { .. }
        ));

        let linux_exe = Path::new("/tmp/.mount_PC123/usr/bin/papercraft");
        let appimage_file = tmp.0.join("papercraft-linux-x86_64.AppImage");
        let cap = probe_install_capability_for(
            AppId::PaperCraft,
            AssetFormat::AppImage,
            linux_exe,
            Some(&appimage_file),
            "linux",
        );
        match cap {
            InstallCapability::Supported { target_path, .. } => {
                assert_eq!(target_path, appimage_file);
            }
            other => panic!("expected Supported, got {other:?}"),
        }

        let mac_loose = Path::new("/tmp/papercraft");
        assert!(matches!(
            probe_install_capability_for(
                AppId::PaperCraft,
                AssetFormat::MacOsAppTarGz,
                mac_loose,
                None,
                "macos"
            ),
            InstallCapability::UnsupportedLayout { .. }
        ));

        let mac_bundle_exe = tmp
            .0
            .join("PaperCraft.app")
            .join("Contents")
            .join("MacOS")
            .join("papercraft");
        let cap_mac = probe_install_capability_for(
            AppId::PaperCraft,
            AssetFormat::MacOsAppTarGz,
            &mac_bundle_exe,
            None,
            "macos",
        );
        match cap_mac {
            InstallCapability::Supported { target_path, .. } => {
                assert_eq!(target_path, tmp.0.join("PaperCraft.app"));
            }
            other => panic!("expected Supported bundle, got {other:?}"),
        }
    }

    #[test]
    fn windows_swap_moves_current_to_old_and_cleanup_removes_stale_files() {
        let tmp = temp_dir("swap");
        let target = tmp.0.join("papercraft.exe");
        let staged = tmp
            .0
            .join("papercraft-windows-x86_64-portable.exe.update.stage");
        fs::write(&target, b"old-binary-v1").unwrap();
        fs::write(&staged, b"new-binary-v2").unwrap();

        replace_windows_executable(&staged, &target).unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"new-binary-v2");
        assert!(!staged.exists());
        let backup = tmp.0.join("papercraft.exe.old");
        assert_eq!(fs::read(&backup).unwrap(), b"old-binary-v1");

        let partial = tmp
            .0
            .join("papercraft-windows-x86_64-portable.exe.update.part");
        fs::write(&partial, b"partial").unwrap();

        cleanup_stale_files_near_target(&target, AppId::PaperCraft);
        assert!(!backup.exists());
        assert!(!partial.exists());
        assert_eq!(fs::read(&target).unwrap(), b"new-binary-v2");
    }

    #[test]
    fn cleanup_stale_files_near_target_with_report_clears_old_backup() {
        let tmp = temp_dir("cleanup_report");
        let target = tmp.0.join("papercraft.exe");
        let backup = tmp.0.join("papercraft.exe.old");
        fs::write(&target, b"new-binary").unwrap();
        fs::write(&backup, b"old-binary").unwrap();

        let report = cleanup_stale_files_near_target_with_report(&target, AppId::PaperCraft);
        assert!(!report.previous_binary_still_running);
        assert!(!backup.exists());
    }

    #[test]
    fn apply_staged_update_skips_before_relaunch_hook_when_replace_fails() {
        let tmp = temp_dir("hook_skip");
        let staged = StagedUpdate {
            app: AppId::PaperCraft,
            version: SemVer::parse("0.14.0").unwrap(),
            staged_path: tmp.0.join("missing.update.stage"),
            target_path: tmp.0.join("papercraft.exe"),
            format: AssetFormat::Exe,
            sha256: String::new(),
        };

        let mut hook_called = false;
        let res = apply_staged_update_and_relaunch_with_hooks(&staged, false, || {
            hook_called = true;
        });
        assert!(res.is_err());
        assert!(!hook_called);
    }

    #[test]
    fn detect_install_channel_handles_markers_registry_and_portable_override() {
        let tmp = temp_dir("channel");
        let exe_dir = tmp.0.join("PaperCraft");
        fs::create_dir_all(&exe_dir).unwrap();
        let exe = exe_dir.join("papercraft.exe");
        fs::write(&exe, b"exe").unwrap();

        // Plain portable exe without markers or registry match.
        assert_eq!(
            detect_install_channel_for(AppId::PaperCraft, &exe, None, "windows"),
            InstallChannel::Portable
        );

        // Non-Windows always reports Portable.
        assert_eq!(
            detect_install_channel_for(AppId::PaperCraft, &exe, Some(&exe_dir), "linux"),
            InstallChannel::Portable
        );

        // Matching registry path (with \\?\ prefix, forward slash, casing, trailing slash).
        let weird_reg = PathBuf::from(format!(
            r"\\?\{}/",
            exe_dir.to_string_lossy().to_ascii_uppercase()
        ));
        assert_eq!(
            detect_install_channel_for(AppId::PaperCraft, &exe, Some(&weird_reg), "windows"),
            InstallChannel::WindowsMsi
        );

        // Coexisting portable exe in a different folder than the MSI registry entry stays Portable.
        let other_dir = tmp.0.join("Other");
        assert_eq!(
            detect_install_channel_for(AppId::PaperCraft, &exe, Some(&other_dir), "windows"),
            InstallChannel::Portable
        );

        // Wrong app in .papercraft-installed does not trigger MSI mode for PaperCraft.
        let marker = exe_dir.join(MSI_INSTALL_MARKER_FILE);
        fs::write(&marker, "install_kind=msi\napp=papercraft-server\n").unwrap();
        assert_eq!(
            detect_install_channel_for(AppId::PaperCraft, &exe, None, "windows"),
            InstallChannel::Portable
        );

        // Matching .papercraft-installed activates MSI mode even without registry.
        fs::write(&marker, "install_kind=msi\napp=papercraft\n").unwrap();
        assert_eq!(
            detect_install_channel_for(AppId::PaperCraft, &exe, None, "windows"),
            InstallChannel::WindowsMsi
        );

        // portable.txt always overrides .papercraft-installed and registry.
        fs::write(exe_dir.join(PORTABLE_MARKER_FILE), b"").unwrap();
        assert_eq!(
            detect_install_channel_for(AppId::PaperCraft, &exe, Some(&exe_dir), "windows"),
            InstallChannel::Portable
        );
    }

    #[test]
    fn msi_capability_magic_args_cleanup_and_corrupt_rejection() {
        let tmp = temp_dir("msi_ops");
        let exe = tmp.0.join("papercraft.exe");
        let stage_dir = tmp.0.join("stage");

        // MSI channel must block portable .exe replacement.
        assert!(matches!(
            probe_install_capability_for_channel(
                AppId::PaperCraft,
                AssetFormat::Exe,
                InstallChannel::WindowsMsi,
                &exe,
                None,
                Some(&stage_dir),
                "windows",
            ),
            InstallCapability::UnsupportedLayout { .. }
        ));

        // MSI channel supports AssetFormat::Msi with writable staging directory.
        let cap = probe_install_capability_for_channel(
            AppId::PaperCraft,
            AssetFormat::Msi,
            InstallChannel::WindowsMsi,
            &exe,
            None,
            Some(&stage_dir),
            "windows",
        );
        match cap {
            InstallCapability::Supported { staging_dir, .. } => {
                assert_eq!(staging_dir, stage_dir);
            }
            other => panic!("expected Supported MSI cap, got {other:?}"),
        }

        // OLE2 magic verification.
        let valid_msi = stage_dir.join("papercraft-windows-x86_64.msi.update.msi");
        let bad_msi = stage_dir.join("papercraft-windows-x86_64.update.msi");
        fs::write(&valid_msi, [MSI_OLE2_MAGIC.as_slice(), b"body"].concat()).unwrap();
        fs::write(&bad_msi, b"MZ-not-an-msi").unwrap();
        assert!(looks_like_msi_file(&valid_msi).unwrap());
        assert!(!looks_like_msi_file(&bad_msi).unwrap());

        // Corrupt staged MSI must fail BEFORE invoking before_relaunch.
        let bad_staged = StagedUpdate {
            app: AppId::PaperCraft,
            version: SemVer::parse("0.17.0").unwrap(),
            staged_path: bad_msi.clone(),
            target_path: exe,
            format: AssetFormat::Msi,
            sha256: String::new(),
        };
        let mut hook_called = false;
        let err = apply_staged_update_and_relaunch_with_hooks(&bad_staged, false, || {
            hook_called = true;
        });
        assert!(matches!(err, Err(UpdateError::InvalidManifest(_))));
        assert!(!hook_called);

        // msiexec upgrade args.
        let log_path = stage_dir.join("upd.log");
        let args = build_msiexec_upgrade_args(&valid_msi, &log_path);
        assert_eq!(
            args,
            vec![
                OsString::from("/i"),
                valid_msi.as_os_str().to_os_string(),
                OsString::from("/passive"),
                OsString::from("/norestart"),
                OsString::from("/l*v"),
                log_path.as_os_str().to_os_string(),
                OsString::from(MSI_LAUNCH_AFTER_UPDATE_PROP),
            ]
        );

        // Cleanup removes matching app artifacts and preserves unrelated files.
        let part = stage_dir.join("papercraft-windows-x86_64.msi.update.part");
        let other = stage_dir.join("unrelated.msi");
        fs::write(&part, b"part").unwrap();
        fs::write(&other, b"keep").unwrap();
        cleanup_stale_msi_staging_files(&stage_dir, AppId::PaperCraft);
        assert!(!valid_msi.exists());
        assert!(!bad_msi.exists());
        assert!(!part.exists());
        assert!(other.exists());
    }

    #[test]
    fn extracted_macos_bundle_accepts_current_and_legacy_server_bundle_names() {
        let exe_name = AppId::PaperCraftServer.executable_name();

        let current_tmp = temp_dir("mac_bundle_current");
        let current_bundle = current_tmp.0.join("Paper Craft Sync.app");
        fs::create_dir_all(current_bundle.join("Contents").join("MacOS")).unwrap();
        fs::write(
            current_bundle.join("Contents").join("MacOS").join(exe_name),
            b"bin",
        )
        .unwrap();
        assert_eq!(
            find_extracted_macos_bundle(&current_tmp.0, AppId::PaperCraftServer).unwrap(),
            current_bundle
        );

        let legacy_tmp = temp_dir("mac_bundle_legacy");
        let legacy_bundle = legacy_tmp.0.join("PaperCraft Server.app");
        fs::create_dir_all(legacy_bundle.join("Contents").join("MacOS")).unwrap();
        fs::write(
            legacy_bundle.join("Contents").join("MacOS").join(exe_name),
            b"bin",
        )
        .unwrap();
        assert_eq!(
            find_extracted_macos_bundle(&legacy_tmp.0, AppId::PaperCraftServer).unwrap(),
            legacy_bundle
        );

        let missing_tmp = temp_dir("mac_bundle_missing");
        assert!(matches!(
            find_extracted_macos_bundle(&missing_tmp.0, AppId::PaperCraftServer),
            Err(UpdateError::InvalidManifest(_))
        ));
    }
}

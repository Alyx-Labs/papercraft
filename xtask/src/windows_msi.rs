//! Builds per-user Windows Installer (`.msi`) packages via WiX Toolset v5 (`cargo xtask windows-msi`).

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::Command;

use papercraft_updater::manifest::{AppId, MSI_INSTALL_MARKER_FILE};

const LICENSE_COPY_MAP: [(&str, &str); 12] = [
    ("LICENSE-MIT", "LICENSE-MIT"),
    ("LICENSE-APACHE", "LICENSE-APACHE"),
    ("NOTICE", "NOTICE"),
    ("ATTRIBUTION.md", "ATTRIBUTION.md"),
    ("THIRD-PARTY-LICENSES.md", "THIRD-PARTY-LICENSES.md"),
    (
        "apps/papercraft/assets/branding/LICENSE-brand.txt",
        "LICENSE-brand.txt",
    ),
    ("crates/compose/assets/fonts/LICENSE", "Roboto-LICENSE.txt"),
    (
        "crates/ui-egui/assets/fonts/OFL.txt",
        "BricolageGrotesque-OFL.txt",
    ),
    (
        "crates/ui-egui/assets/fonts/NotoEmoji-OFL.txt",
        "NotoEmoji-OFL.txt",
    ),
    (
        "crates/ui-egui/assets/fonts/NotoColorEmoji-OFL.txt",
        "NotoColorEmoji-OFL.txt",
    ),
    (
        "crates/ui-egui/assets/fonts/emoji-icon-font-LICENSE.txt",
        "emoji-icon-font-LICENSE.txt",
    ),
    (
        "crates/ui-egui/assets/icons/lucide/LICENSE",
        "Lucide-LICENSE.txt",
    ),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TargetApp {
    PaperCraft,
    PaperCraftServer,
    All,
}

#[derive(Clone, Debug)]
struct MsiOptions {
    app: TargetApp,
    version: Option<String>,
    bin_dir: Option<PathBuf>,
    out_dir: Option<PathBuf>,
    arch: String,
    skip_build: bool,
}

impl Default for MsiOptions {
    fn default() -> Self {
        Self {
            app: TargetApp::All,
            version: None,
            bin_dir: None,
            out_dir: None,
            arch: "x64".to_string(),
            skip_build: false,
        }
    }
}

/// Converts a SemVer tag/version string into a valid 4-part Windows Installer `ProductVersion`.
pub fn semver_to_msi_version(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    let no_build = trimmed.split('+').next().unwrap_or(trimmed);
    let core = no_build.split('-').next().unwrap_or(no_build);
    let mut parts = core.split('.');
    let Some(major_s) = parts.next() else {
        return Err(format!("invalid version `{raw}`"));
    };
    let Some(minor_s) = parts.next() else {
        return Err(format!(
            "invalid version `{raw}` (expected major.minor.patch)"
        ));
    };
    let Some(patch_s) = parts.next() else {
        return Err(format!(
            "invalid version `{raw}` (expected major.minor.patch)"
        ));
    };
    if parts.next().is_some() {
        return Err(format!(
            "invalid version `{raw}` (expected major.minor.patch)"
        ));
    }
    let major = major_s
        .parse::<u32>()
        .map_err(|_| format!("invalid major version `{major_s}` in `{raw}`"))?;
    let minor = minor_s
        .parse::<u32>()
        .map_err(|_| format!("invalid minor version `{minor_s}` in `{raw}`"))?;
    let patch = patch_s
        .parse::<u32>()
        .map_err(|_| format!("invalid patch version `{patch_s}` in `{raw}`"))?;
    if major > 255 || minor > 255 || patch > 65_535 {
        return Err(format!(
            "version `{raw}` exceeds MSI limits (major <= 255, minor <= 255, patch <= 65535)"
        ));
    }
    Ok(format!("{major}.{minor}.{patch}.0"))
}

/// Builds one or both PaperCraft Windows Installer (`.msi`) packages via WiX v5.
pub fn run(args: &[String]) -> Result<(), String> {
    let opts = parse_args(args)?;
    let root = crate::workspace_root()?;
    let display_version = match opts.version {
        Some(ref v) => v.trim().trim_start_matches(['v', 'V']).to_string(),
        None => read_workspace_version(&root.join("Cargo.toml"))?,
    };
    let msi_version = semver_to_msi_version(&display_version)?;

    let apps: Vec<AppId> = match opts.app {
        TargetApp::PaperCraft => vec![AppId::PaperCraft],
        TargetApp::PaperCraftServer => vec![AppId::PaperCraftServer],
        TargetApp::All => vec![AppId::PaperCraft, AppId::PaperCraftServer],
    };

    if !opts.skip_build {
        let mut cmd = Command::new("cargo");
        cmd.arg("build").arg("--release");
        for app in &apps {
            cmd.arg("-p").arg(app.manifest_key());
        }
        println!("==> Building release binaries for Windows MSI packaging");
        let status = cmd
            .status()
            .map_err(|err| format!("failed to run `cargo build --release`: {err}"))?;
        if !status.success() {
            return Err(format!("`cargo build --release` exited with {status}"));
        }
    }

    let bin_dir = opts
        .bin_dir
        .unwrap_or_else(|| root.join("target").join("release"));
    let out_dir = opts
        .out_dir
        .unwrap_or_else(|| root.join("target").join("msi"));
    fs::create_dir_all(&out_dir)
        .map_err(|err| format!("could not create `{}`: {err}", out_dir.display()))?;

    for app in apps {
        let out_file = build_msi_for_app(
            &root,
            app,
            &display_version,
            &msi_version,
            &bin_dir,
            &out_dir,
            &opts.arch,
        )?;
        println!("==> Built {}", out_file.display());
    }
    Ok(())
}

fn parse_args(args: &[String]) -> Result<MsiOptions, String> {
    let mut opts = MsiOptions::default();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-h" | "--help" => {
                return Err(
                    "usage: cargo xtask windows-msi [--app papercraft|papercraft-server|all] [--version X.Y.Z] [--bin-dir PATH] [--out-dir PATH] [--arch x64] [--skip-build]"
                        .to_string(),
                );
            }
            "--app" => {
                let val = next_arg_value(args, &mut i, "--app")?;
                opts.app = match val {
                    "papercraft" => TargetApp::PaperCraft,
                    "papercraft-server" => TargetApp::PaperCraftServer,
                    "all" => TargetApp::All,
                    other => {
                        return Err(format!(
                            "invalid --app `{other}` (expected papercraft, papercraft-server, or all)"
                        ));
                    }
                };
            }
            "--version" => {
                opts.version = Some(next_arg_value(args, &mut i, "--version")?.to_string());
            }
            "--bin-dir" => {
                opts.bin_dir = Some(PathBuf::from(next_arg_value(args, &mut i, "--bin-dir")?));
            }
            "--out-dir" => {
                opts.out_dir = Some(PathBuf::from(next_arg_value(args, &mut i, "--out-dir")?));
            }
            "--arch" => {
                let val = next_arg_value(args, &mut i, "--arch")?;
                if val != "x64" && val != "arm64" && val != "x86" {
                    return Err(format!(
                        "invalid --arch `{val}` (expected x64, arm64, or x86)"
                    ));
                }
                opts.arch = val.to_string();
            }
            "--skip-build" => {
                opts.skip_build = true;
            }
            other => {
                return Err(format!("unknown windows-msi option `{other}`"));
            }
        }
        i += 1;
    }
    Ok(opts)
}

fn next_arg_value<'a>(args: &'a [String], i: &mut usize, flag: &str) -> Result<&'a str, String> {
    *i += 1;
    args.get(*i)
        .map(String::as_str)
        .ok_or_else(|| format!("missing value after `{flag}`"))
}

fn read_workspace_version(cargo_toml: &Path) -> Result<String, String> {
    let raw = fs::read_to_string(cargo_toml)
        .map_err(|err| format!("failed to read `{}`: {err}", cargo_toml.display()))?;
    let mut in_ws_pkg = false;
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            in_ws_pkg = trimmed == "[workspace.package]";
            continue;
        }
        if in_ws_pkg
            && let Some(rest) = trimmed.strip_prefix("version")
            && let Some(eq_rest) = rest.trim_start().strip_prefix('=')
        {
            let value = eq_rest.trim().trim_matches('"');
            if !value.is_empty() {
                return Ok(value.to_string());
            }
        }
    }
    Err(format!(
        "could not find [workspace.package] version in `{}`",
        cargo_toml.display()
    ))
}

fn stage_msi_inputs(root: &Path, app: AppId) -> Result<(PathBuf, PathBuf), String> {
    let stage_root = root
        .join("target")
        .join("msi-staging")
        .join(app.manifest_key());
    let licenses_dir = stage_root.join("licenses");
    let _ = fs::remove_dir_all(&stage_root);
    fs::create_dir_all(&licenses_dir).map_err(|err| {
        format!(
            "could not create staging directory `{}`: {err}",
            licenses_dir.display()
        )
    })?;

    for (src_rel, dst_name) in LICENSE_COPY_MAP {
        let src = root.join(src_rel);
        let dst = licenses_dir.join(dst_name);
        fs::copy(&src, &dst).map_err(|err| {
            format!(
                "could not stage license `{}` to `{}`: {err}",
                src.display(),
                dst.display()
            )
        })?;
    }

    let marker_path = stage_root.join(MSI_INSTALL_MARKER_FILE);
    let marker_content = format!("install_kind=msi\napp={}\n", app.manifest_key());
    fs::write(&marker_path, marker_content).map_err(|err| {
        format!(
            "could not write install marker `{}`: {err}",
            marker_path.display()
        )
    })?;

    Ok((marker_path, licenses_dir))
}

fn build_msi_for_app(
    root: &Path,
    app: AppId,
    display_version: &str,
    msi_version: &str,
    bin_dir: &Path,
    out_dir: &Path,
    arch: &str,
) -> Result<PathBuf, String> {
    let key = app.manifest_key();
    let exe_name = format!("{key}.exe");
    let exe_path = bin_dir.join(&exe_name);
    if !exe_path.is_file() {
        return Err(format!(
            "expected compiled executable `{}` not found (pass --bin-dir or omit --skip-build)",
            exe_path.display()
        ));
    }

    let win_dist = root.join("distribution").join("windows");
    let wxs_path = win_dist.join(format!("{key}.wxs"));
    let icon_path = root
        .join("apps")
        .join("papercraft")
        .join("assets")
        .join("branding")
        .join("papercraft.ico");
    let license_rtf = win_dist.join("LICENSE.rtf");
    let banner_bmp = win_dist.join("assets").join("banner.bmp");
    let dialog_bmp = win_dist.join("assets").join("dialog.bmp");
    let (marker_path, licenses_dir) = stage_msi_inputs(root, app)?;

    let out_arch = if arch == "x64" { "x86_64" } else { arch };
    let out_path = out_dir.join(format!("{key}-windows-{out_arch}.msi"));

    let status = Command::new("wix")
        .args([
            "build",
            "-arch",
            arch,
            "-ext",
            "WixToolset.UI.wixext",
            "-ext",
            "WixToolset.Util.wixext",
            "-d",
            &format!("MsiVersion={msi_version}"),
            "-d",
            &format!("DisplayVersion={display_version}"),
            "-d",
            &format!("ExePath={}", exe_path.display()),
            "-d",
            &format!("MarkerPath={}", marker_path.display()),
            "-d",
            &format!("IconPath={}", icon_path.display()),
            "-d",
            &format!("LicenseRtfPath={}", license_rtf.display()),
            "-d",
            &format!("BannerBmpPath={}", banner_bmp.display()),
            "-d",
            &format!("DialogBmpPath={}", dialog_bmp.display()),
            "-d",
            &format!("LicensesDir={}", licenses_dir.display()),
            "-o",
            &out_path.display().to_string(),
            &wxs_path.display().to_string(),
        ])
        .status()
        .map_err(|err| {
            if err.kind() == ErrorKind::NotFound {
                "failed to launch `wix`: WiX Toolset v5 CLI is not installed.\n\
                 Install prerequisites first:\n\
                   dotnet tool install --global wix --version 5.0.2\n\
                   wix extension add -g WixToolset.UI.wixext/5.0.2 WixToolset.Util.wixext/5.0.2"
                    .to_string()
            } else {
                format!("failed to launch `wix build`: {err}")
            }
        })?;
    if !status.success() {
        return Err(format!(
            "`wix build` for `{key}` exited with status {status}"
        ));
    }
    Ok(out_path)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn extract_attr_values(xml: &str, attr_name: &str) -> Vec<String> {
        let needle = format!("{attr_name}=\"");
        let mut values = Vec::new();
        let mut rest = xml;
        while let Some(pos) = rest.find(&needle) {
            let after = &rest[pos + needle.len()..];
            let Some(end) = after.find('"') else {
                break;
            };
            values.push(after[..end].to_string());
            rest = &after[end + 1..];
        }
        values
    }

    fn extract_var_refs(xml: &str) -> HashSet<String> {
        let mut vars = HashSet::new();
        let mut rest = xml;
        while let Some(pos) = rest.find("$(var.") {
            let after = &rest[pos + 6..];
            let Some(end) = after.find(')') else {
                break;
            };
            vars.insert(after[..end].to_string());
            rest = &after[end + 1..];
        }
        vars
    }

    fn assert_bmp_24bit_size(path: &Path, expected_w: i32, expected_h: i32) {
        let bytes = fs::read(path).expect("BMP file should exist");
        assert!(
            bytes.len() > 54,
            "{} too small for BMP header",
            path.display()
        );
        assert_eq!(&bytes[0..2], b"BM", "{} missing BM header", path.display());
        let width = i32::from_le_bytes([bytes[18], bytes[19], bytes[20], bytes[21]]);
        let height = i32::from_le_bytes([bytes[22], bytes[23], bytes[24], bytes[25]]).abs();
        let bpp = u16::from_le_bytes([bytes[28], bytes[29]]);
        assert_eq!(width, expected_w, "width mismatch for {}", path.display());
        assert_eq!(height, expected_h, "height mismatch for {}", path.display());
        assert_eq!(bpp, 24, "expected 24-bit BMP for {}", path.display());
    }

    #[test]
    fn semver_to_msi_version_validates_and_normalizes_versions() {
        assert_eq!(semver_to_msi_version("0.16.2").unwrap(), "0.16.2.0");
        assert_eq!(semver_to_msi_version("v1.2.3-rc.1+abc").unwrap(), "1.2.3.0");
        assert_eq!(
            semver_to_msi_version("255.255.65535").unwrap(),
            "255.255.65535.0"
        );
        assert!(semver_to_msi_version("256.0.0").is_err());
        assert!(semver_to_msi_version("1.256.0").is_err());
        assert!(semver_to_msi_version("1.0.70000").is_err());
        assert!(semver_to_msi_version("1.2").is_err());
        assert!(semver_to_msi_version("1.2.3.4").is_err());
        assert!(semver_to_msi_version("invalid").is_err());
    }

    #[test]
    fn wix_manifests_assets_guids_and_license_sources_are_valid() {
        let root = crate::workspace_root().unwrap();
        let win_dir = root.join("distribution").join("windows");
        let app_wxs = fs::read_to_string(win_dir.join("papercraft.wxs")).unwrap();
        let srv_wxs = fs::read_to_string(win_dir.join("papercraft-server.wxs")).unwrap();

        let license_rtf = fs::read_to_string(win_dir.join("LICENSE.rtf")).unwrap();
        assert!(license_rtf.starts_with(r"{\rtf1"));

        assert_bmp_24bit_size(&win_dir.join("assets").join("banner.bmp"), 493, 58);
        assert_bmp_24bit_size(&win_dir.join("assets").join("dialog.bmp"), 493, 312);

        for (src_rel, dst_name) in LICENSE_COPY_MAP {
            assert!(
                root.join(src_rel).is_file(),
                "missing license source `{src_rel}`"
            );
            assert!(
                app_wxs.contains(dst_name),
                "papercraft.wxs missing license `{dst_name}`"
            );
            assert!(
                srv_wxs.contains(dst_name),
                "papercraft-server.wxs missing license `{dst_name}`"
            );
        }

        let expected_vars: HashSet<String> = [
            "MsiVersion",
            "DisplayVersion",
            "ExePath",
            "MarkerPath",
            "IconPath",
            "LicenseRtfPath",
            "BannerBmpPath",
            "DialogBmpPath",
            "LicensesDir",
        ]
        .into_iter()
        .map(String::from)
        .collect();
        assert_eq!(extract_var_refs(&app_wxs), expected_vars);
        assert_eq!(extract_var_refs(&srv_wxs), expected_vars);

        let app_upgrade = extract_attr_values(&app_wxs, "UpgradeCode");
        let srv_upgrade = extract_attr_values(&srv_wxs, "UpgradeCode");
        assert_eq!(app_upgrade.len(), 1);
        assert_eq!(srv_upgrade.len(), 1);
        assert_ne!(app_upgrade[0], srv_upgrade[0]);

        let mut all_guids = HashSet::new();
        for guid in app_upgrade
            .into_iter()
            .chain(srv_upgrade)
            .chain(extract_attr_values(&app_wxs, "Guid"))
            .chain(extract_attr_values(&srv_wxs, "Guid"))
        {
            assert!(
                all_guids.insert(guid.clone()),
                "duplicate GUID found across .wxs manifests: {guid}"
            );
        }

        for required in [
            r#"xmlns="http://wixtoolset.org/schemas/v4/wxs""#,
            r#"xmlns:ui="http://wixtoolset.org/schemas/v4/wxs/ui""#,
            r#"xmlns:util="http://wixtoolset.org/schemas/v4/wxs/util""#,
            r#"Scope="perUser""#,
            r#"System.AppUserModel.ID"#,
            "LAUNCHAFTERUPDATE",
            "--update-relaunch",
            ".pcraft",
            ".ncraft",
            ".pcraftpkg",
            ".ncraftpkg",
            ".pcraftstickers",
            ".pdf",
            r"Software\RegisteredApplications",
            r"Software\Alyx Labs\PaperCraft\Capabilities",
        ] {
            assert!(
                app_wxs.contains(required),
                "papercraft.wxs missing required entry `{required}`"
            );
        }

        // Ensure .pdf does not overwrite the user's default PDF handler.
        assert!(!app_wxs.contains(r#"Key="Software\Classes\.pdf""#));
        assert!(app_wxs.contains(r#"Key="Software\Classes\.pdf\OpenWithProgids""#));

        for required in [
            r#"Scope="perUser""#,
            r#"System.AppUserModel.ID"#,
            "LAUNCHAFTERUPDATE",
            "--update-relaunch",
            r#"EndSessionMessage="yes""#,
            r#"TerminateProcess="1""#,
            r"Software\Alyx Labs\PaperCraft Server",
            r#"<Package Name="Paper Craft Sync""#,
            r#"Name="Paper Craft Sync""#,
            r#"Name="PaperCraft Server.lnk""#,
            r#"On="both""#,
        ] {
            assert!(
                srv_wxs.contains(required),
                "papercraft-server.wxs missing required entry `{required}`"
            );
        }

        // Ensure WixUI is placed directly under Package (not inside UI) and MSI condition precedence is explicit.
        for (name, wxs) in [
            ("papercraft.wxs", &app_wxs),
            ("papercraft-server.wxs", &srv_wxs),
        ] {
            assert!(
                wxs.contains(r#"<ui:WixUI Id="WixUI_FeatureTree" />"#),
                "{name} missing `<ui:WixUI Id=\"WixUI_FeatureTree\" />`"
            );
            assert!(
                !wxs.split("<UI>").skip(1).any(|after_open| {
                    after_open
                        .split("</UI>")
                        .next()
                        .is_some_and(|inside| inside.contains("<ui:WixUI"))
                }),
                "{name} must place <ui:WixUI> directly under <Package>, not inside <UI>"
            );
            assert!(
                wxs.contains(
                    r#"LAUNCHAFTERUPDATE = &quot;1&quot; AND NOT (REMOVE = &quot;ALL&quot;)"#
                ),
                "{name} must parenthesize NOT (REMOVE = \"ALL\") for MSI condition precedence"
            );
        }
    }

    #[test]
    fn wix_shortcuts_resolve_icons_from_target_exe_instead_of_msi_cache() {
        let root = crate::workspace_root().unwrap();
        let win_dir = root.join("distribution").join("windows");
        for name in ["papercraft.wxs", "papercraft-server.wxs"] {
            let wxs = fs::read_to_string(win_dir.join(name)).unwrap();
            assert!(
                wxs.contains(r#"<Property Id="ARPPRODUCTICON""#),
                "{name} must keep ARPPRODUCTICON for Add/Remove Programs"
            );
            // Shortcuts must resolve icons directly from the target executable rather than an MSI
            // `<Icon>` table entry, which points into `%APPDATA%\Microsoft\Installer\{ProductCode}`
            // and breaks pinned taskbar icons after a MajorUpgrade + reboot.
            let shortcuts: Vec<&str> = wxs.split("<Shortcut ").skip(1).collect();
            assert!(!shortcuts.is_empty(), "{name} must define shortcuts");
            for shortcut_block in shortcuts {
                let open_tag = shortcut_block.split('>').next().unwrap_or("");
                assert!(
                    !open_tag.contains("Icon="),
                    "{name} <Shortcut> must not set Icon=... (breaks pinned taskbar icon after MSI upgrade)"
                );
            }
        }
    }
}

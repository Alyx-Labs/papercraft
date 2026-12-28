#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

mod branding;
mod layers;
mod runtime_guard;
mod update_dev_server;
mod windows_msi;

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

fn is_workspace_root(dir: &Path) -> bool {
    dir.join("Cargo.toml").is_file() && dir.join("apps").join("papercraft-web").is_dir()
}

pub(crate) fn workspace_root() -> Result<PathBuf, String> {
    if let Some(manifest_dir) = std::env::var_os("CARGO_MANIFEST_DIR")
        && let Some(parent) = Path::new(&manifest_dir).parent()
        && is_workspace_root(parent)
    {
        return Ok(parent.to_path_buf());
    }
    if let Ok(cwd) = std::env::current_dir()
        && let Some(found) = cwd.ancestors().find(|dir| is_workspace_root(dir))
    {
        return Ok(found.to_path_buf());
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(found) = exe.ancestors().find(|dir| is_workspace_root(dir))
    {
        return Ok(found.to_path_buf());
    }
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .map(Path::to_path_buf)
        .filter(|dir| is_workspace_root(dir))
        .ok_or_else(|| "failed to locate workspace root directory".to_string())
}

fn run_cargo_step(label: &str, args: &[&str]) -> Result<(), String> {
    println!("==> {label}");
    let status = Command::new("cargo")
        .args(args)
        .status()
        .map_err(|err| format!("failed to start `cargo {}`: {err}", args.join(" ")))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{label} failed with status {status}"))
    }
}

fn web_app_dir() -> Result<PathBuf, String> {
    Ok(workspace_root()?.join("apps").join("papercraft-web"))
}

fn android_gradle_dir() -> Result<PathBuf, String> {
    Ok(workspace_root()?
        .join("apps")
        .join("papercraft-android")
        .join("android"))
}

fn android_jnilibs_dir() -> Result<PathBuf, String> {
    Ok(android_gradle_dir()?
        .join("app")
        .join("src")
        .join("main")
        .join("jniLibs"))
}

fn run_android_check() -> Result<(), String> {
    run_cargo_step(
        "Checking Android arm64-v8a crate",
        &[
            "ndk",
            "-P",
            "26",
            "-t",
            "arm64-v8a",
            "check",
            "--package",
            "papercraft-android",
            "--all-targets",
        ],
    )?;
    run_cargo_step(
        "Running Clippy for Android arm64-v8a",
        &[
            "ndk",
            "-P",
            "26",
            "-t",
            "arm64-v8a",
            "clippy",
            "--package",
            "papercraft-android",
            "--all-targets",
            "--no-deps",
            "--",
            "-D",
            "warnings",
        ],
    )
}

fn build_android_native_libs() -> Result<(), String> {
    let jni_dir = android_jnilibs_dir()?;
    let jni_arg = jni_dir.display().to_string();
    let abis_env = std::env::var("PAPERCRAFT_ANDROID_ABIS").unwrap_or_default();
    let mut cmd = Command::new("cargo");
    cmd.args(["ndk", "-P", "26"]);
    let mut added_abi = false;
    for raw_abi in abis_env.split(',') {
        let abi = raw_abi.trim();
        if !abi.is_empty() {
            cmd.args(["-t", abi]);
            added_abi = true;
        }
    }
    if !added_abi {
        cmd.args(["-t", "arm64-v8a"]);
    }
    println!("==> Building Android native library into {jni_arg}");
    let ndk_status = cmd
        .args([
            "-o",
            &jni_arg,
            "build",
            "--release",
            "--package",
            "papercraft-android",
        ])
        .status()
        .map_err(|err| format!("failed to start `cargo ndk`: {err}"))?;
    if !ndk_status.success() {
        return Err(format!("`cargo ndk` exited with status {ndk_status}"));
    }
    Ok(())
}

fn run_android_gradle(task: &str) -> Result<(), String> {
    let gradle_dir = android_gradle_dir()?;
    let gradle_bin = if cfg!(windows) {
        "gradle.bat"
    } else {
        "gradle"
    };
    println!(
        "==> Running `{gradle_bin} {task}` in {}",
        gradle_dir.display()
    );
    let gradle_status = Command::new(gradle_bin)
        .current_dir(&gradle_dir)
        .args(["--no-daemon", task])
        .status()
        .map_err(|err| format!("failed to start `{gradle_bin}`: {err}"))?;
    if !gradle_status.success() {
        return Err(format!(
            "`{gradle_bin} {task}` exited with status {gradle_status}"
        ));
    }
    Ok(())
}

fn run_android_apk() -> Result<(), String> {
    build_android_native_libs()?;
    run_android_gradle("assembleRelease")
}

fn run_android_aab() -> Result<(), String> {
    build_android_native_libs()?;
    run_android_gradle("bundleRelease")
}

fn run_trunk(subcommand: &str, default_args: &[&str], extra_args: &[String]) -> Result<(), String> {
    let web_dir = web_app_dir()?;
    let mut cmd = Command::new("trunk");
    cmd.current_dir(&web_dir).arg(subcommand);
    if extra_args.is_empty() {
        cmd.args(default_args);
    } else {
        cmd.args(extra_args);
    }
    println!("==> Running `trunk {subcommand}` in {}", web_dir.display());
    let status = cmd.status().map_err(|err| {
        if err.kind() == ErrorKind::NotFound {
            format!(
                "failed to start `trunk {subcommand}`: `trunk` executable not found ({err})\n\
                 Install WebAssembly prerequisites first:\n\
                 rustup target add wasm32-unknown-unknown\n\
                 cargo install --locked trunk"
            )
        } else {
            format!(
                "failed to start `trunk {subcommand}` in `{}`: {err}",
                web_dir.display()
            )
        }
    })?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("`trunk {subcommand}` exited with status {status}"))
    }
}

fn run_python_step(label: &str, args: &[&str]) -> Result<(), String> {
    let root = workspace_root()?;
    println!("==> {label}");
    let candidates: [&str; 2] = if cfg!(windows) {
        ["python", "python3"]
    } else {
        ["python3", "python"]
    };
    for bin in candidates {
        match Command::new(bin)
            .arg("-B")
            .args(args)
            .current_dir(&root)
            .status()
        {
            Ok(status) if status.success() => return Ok(()),
            Ok(status) => {
                return Err(format!("{label} failed with status {status}"));
            }
            Err(err) if err.kind() == ErrorKind::NotFound => continue,
            Err(err) => {
                return Err(format!("failed to start `{bin}` for {label}: {err}"));
            }
        }
    }
    Err(format!(
        "failed to find Python 3 (`python` or `python3`) for {label}"
    ))
}

fn run_license_check() -> Result<(), String> {
    let root = workspace_root()?;
    let script = root
        .join(".github")
        .join("scripts")
        .join("generate_third_party_licenses.py");
    if !script.is_file() {
        return Err(format!(
            "missing license check script: {}",
            script.display()
        ));
    }
    run_python_step(
        "Checking third-party licenses and FOSS compliance",
        &[
            ".github/scripts/generate_third_party_licenses.py",
            "--check",
        ],
    )
}

fn run_wasm_checks() -> Result<(), String> {
    run_cargo_step(
        "Checking wasm32 target",
        &[
            "check",
            "--target",
            "wasm32-unknown-unknown",
            "-p",
            "papercraft-web",
            "--all-targets",
        ],
    )?;
    run_cargo_step(
        "Running Clippy for wasm32 target",
        &[
            "clippy",
            "--target",
            "wasm32-unknown-unknown",
            "-p",
            "papercraft-web",
            "--all-targets",
            "--no-deps",
            "--",
            "-D",
            "warnings",
        ],
    )
}

fn parse_release_check_args(args: &[String]) -> Result<bool, String> {
    let mut strict = false;
    for arg in args {
        if arg == "--strict" {
            strict = true;
        } else {
            return Err(format!(
                "unknown flag `{arg}` for `release-check` (expected optional `--strict`)"
            ));
        }
    }
    Ok(strict)
}

fn run_cargo_deny_check(strict: bool) -> Result<(), String> {
    let available = Command::new("cargo")
        .args(["deny", "--version"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success());
    if available {
        return run_cargo_step(
            "Checking dependency advisories, licenses, bans, and sources (cargo-deny)",
            &["deny", "check"],
        );
    }
    if strict {
        return Err(
            "`cargo-deny` is required with `--strict`; install it via `cargo install --locked cargo-deny`"
                .to_string(),
        );
    }
    println!(
        "WARN: `cargo-deny` is not installed; skipping dependency advisory/ban check (install via `cargo install --locked cargo-deny` or pass `--strict` to require it)."
    );
    Ok(())
}

fn run_release_check(extra_args: &[String]) -> Result<(), String> {
    let strict = parse_release_check_args(extra_args)?;
    run_ci()?;
    run_wasm_checks()?;
    run_python_step(
        "Running release & signing script unit tests",
        &[
            "-m",
            "unittest",
            "discover",
            "-s",
            ".github/scripts",
            "-p",
            "test_*.py",
            "-v",
        ],
    )?;
    run_python_step(
        "Checking release version synchronization",
        &[".github/scripts/prepare_release.py", "--check"],
    )?;
    let images_dir = workspace_root()?.join("fastlane/metadata/android/en-US/images");
    if images_dir.is_dir() {
        run_python_step(
            "Validating Android store metadata (strict)",
            &[
                ".github/scripts/android_release.py",
                "validate-metadata",
                "--strict",
            ],
        )?;
    }
    run_cargo_deny_check(strict)?;
    println!("release-check ok");
    Ok(())
}

fn run_ci() -> Result<(), String> {
    let count = layers::run()?;
    println!("layers ok ({count} workspace crates checked)");
    let guard_count = runtime_guard::run()?;
    println!("runtime-guard ok ({guard_count} source files checked)");
    run_cargo_step("Checking formatting", &["fmt", "--all", "--", "--check"])?;
    run_cargo_step(
        "Running Clippy",
        &[
            "clippy",
            "--workspace",
            "--all-targets",
            "--",
            "-D",
            "warnings",
        ],
    )?;
    run_cargo_step("Running workspace tests", &["test", "--workspace"])?;
    run_license_check()?;
    println!("ci ok");
    Ok(())
}

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let subcommand = args.next();
    let rest: Vec<String> = args.collect();
    match subcommand.as_deref() {
        Some("layers") => match layers::run() {
            Ok(count) => {
                println!("layers ok ({count} workspace crates checked)");
                ExitCode::SUCCESS
            }
            Err(err) => {
                eprintln!("{err}");
                ExitCode::FAILURE
            }
        },
        Some("runtime-guard") => match runtime_guard::run() {
            Ok(count) => {
                println!("runtime-guard ok ({count} source files checked)");
                ExitCode::SUCCESS
            }
            Err(err) => {
                eprintln!("{err}");
                ExitCode::FAILURE
            }
        },
        Some("branding") => match branding::run() {
            Ok(count) => {
                println!("generated {count} branding assets");
                ExitCode::SUCCESS
            }
            Err(err) => {
                eprintln!("{err}");
                ExitCode::FAILURE
            }
        },
        Some("ci") => match run_ci() {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("{err}");
                ExitCode::FAILURE
            }
        },
        Some("release-check") => match run_release_check(&rest) {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("{err}");
                ExitCode::FAILURE
            }
        },
        Some("web") => match run_trunk("serve", &[], &rest) {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("{err}");
                ExitCode::FAILURE
            }
        },
        Some("web-build") => match run_trunk("build", &["--release"], &rest) {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("{err}");
                ExitCode::FAILURE
            }
        },
        Some("update-dev-server") => match update_dev_server::run(&rest) {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("{err}");
                ExitCode::FAILURE
            }
        },
        Some("windows-msi") => match windows_msi::run(&rest) {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("{err}");
                ExitCode::FAILURE
            }
        },
        Some("android-check") => match run_android_check() {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("{err}");
                ExitCode::FAILURE
            }
        },
        Some("android-apk") => match run_android_apk() {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("{err}");
                ExitCode::FAILURE
            }
        },
        Some("android-aab") => match run_android_aab() {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("{err}");
                ExitCode::FAILURE
            }
        },
        Some(other) => {
            eprintln!(
                "unknown xtask command `{other}` (expected: layers, runtime-guard, branding, ci, release-check, web, web-build, update-dev-server, windows-msi, android-check, android-apk, or android-aab)"
            );
            ExitCode::FAILURE
        }
        None => {
            eprintln!(
                "usage: cargo xtask <layers|runtime-guard|branding|ci|release-check|web|web-build|update-dev-server|windows-msi|android-check|android-apk|android-aab>"
            );
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn web_app_dir_resolves_existing_directory() {
        let dir = web_app_dir().unwrap();
        assert!(dir.is_dir(), "expected web app dir at {}", dir.display());
    }

    #[test]
    fn android_gradle_dir_resolves_manifest_directory() {
        let dir = android_gradle_dir().unwrap();
        assert!(
            dir.join("settings.gradle.kts").is_file(),
            "expected Android settings.gradle.kts at {}",
            dir.display()
        );
        let jni_dir = android_jnilibs_dir().unwrap();
        assert!(jni_dir.ends_with("jniLibs"));
    }

    fn is_forbidden_tracked_artifact(path: &str) -> bool {
        let normalized = path.replace('\\', "/");
        let mut parts: Vec<&str> = normalized.split('/').collect();
        let Some(file_name) = parts.pop() else {
            return false;
        };

        let forbidden_dirs = [
            "papercraft-server-data",
            "server-data",
            "test_output",
            "test-results",
            "notebook-exemplo",
            "exports",
        ];
        if parts.iter().any(|dir| forbidden_dirs.contains(dir)) {
            return true;
        }
        if normalized.starts_with("dist/")
            || normalized.starts_with("apps/papercraft-web/dist/")
            || normalized.starts_with("library/")
        {
            return true;
        }

        let forbidden_files = ["server_meta.json", "server_control_config.json"];
        if forbidden_files.contains(&file_name) {
            return true;
        }

        [".redb", ".tmp", ".bak", ".log"]
            .iter()
            .any(|ext| file_name.ends_with(ext))
    }

    #[test]
    fn tracked_files_exclude_runtime_and_test_artifacts() {
        let root = workspace_root().unwrap();
        if !root.join(".git").exists() {
            return;
        }
        let output = Command::new("git")
            .args(["ls-files", "-z"])
            .current_dir(&root)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "git ls-files failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let tracked = String::from_utf8_lossy(&output.stdout);
        let offenders: Vec<&str> = tracked
            .split('\0')
            .filter(|p| !p.is_empty() && is_forbidden_tracked_artifact(p))
            .collect();
        assert!(
            offenders.is_empty(),
            "Runtime/test artifacts must never be tracked in Git: {offenders:?}"
        );
    }

    #[test]
    fn forbidden_tracked_artifact_classifier_matches_expected_paths() {
        assert!(is_forbidden_tracked_artifact(
            "papercraft-server-data/papercraft.redb"
        ));
        assert!(is_forbidden_tracked_artifact(
            "apps/papercraft-server-cli/server-data/server_meta.json"
        ));
        assert!(is_forbidden_tracked_artifact("exports/notes.pdf"));
        assert!(is_forbidden_tracked_artifact("dist/index.html"));
        assert!(is_forbidden_tracked_artifact("fastlane/test_output/r.xml"));
        assert!(!is_forbidden_tracked_artifact(
            "crates/engine/src/library.rs"
        ));
        assert!(!is_forbidden_tracked_artifact(
            "crates/engine/tests/compatibility_simulation.rs"
        ));
    }

    #[test]
    fn parse_release_check_args_handles_optional_strict_flag() {
        assert_eq!(parse_release_check_args(&[]), Ok(false));
        assert_eq!(
            parse_release_check_args(&["--strict".to_string()]),
            Ok(true)
        );
        assert!(parse_release_check_args(&["--unknown".to_string()]).is_err());
    }
}

//! Cross-platform runtime and lifecycle safety checks (`cargo xtask runtime-guard`).
//!
//! Catches proven OS/GPU/IPC/WASM hang and resource-leak patterns across `crates/` and `apps/`
//! during `cargo xtask ci` and `cargo xtask release-check`.

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuntimeViolation {
    pub path: String,
    pub rule: &'static str,
    pub detail: String,
}

impl fmt::Display for RuntimeViolation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[{}] {}: {}", self.rule, self.path, self.detail)
    }
}

/// Strips a trailing `#[cfg(test)] ... mod tests` block and `//` line comments so checks inspect
/// only active production code without truncating earlier `#[cfg(test)]` helper items.
fn strip_tests_and_line_comments(source: &str) -> String {
    let mut out = String::with_capacity(source.len());
    let mut recent_cfg_test = false;
    let mut lines_since_cfg_test: usize = 0;

    for line in source.lines() {
        let trimmed = line.trim();
        if trimmed == "#[cfg(test)]" {
            recent_cfg_test = true;
            lines_since_cfg_test = 0;
        } else if recent_cfg_test {
            if trimmed.starts_with("mod tests") {
                break;
            }
            lines_since_cfg_test += 1;
            if lines_since_cfg_test > 4 || (!trimmed.starts_with("#[") && !trimmed.is_empty()) {
                recent_cfg_test = false;
            }
        }
        let code = line.split("//").next().unwrap_or(line);
        out.push_str(code);
        out.push('\n');
    }
    out
}

fn check_source(rel_path: &str, source: &str) -> Vec<RuntimeViolation> {
    let mut violations = Vec::new();
    let code = strip_tests_and_line_comments(source);

    if code.contains("Closure::forget(") {
        violations.push(RuntimeViolation {
            path: rel_path.to_string(),
            rule: "wasm-closure-leak",
            detail: "use RAII timer/listener wrappers instead of `Closure::forget`".to_string(),
        });
    }

    if code.contains("std::mem::forget(") {
        violations.push(RuntimeViolation {
            path: rel_path.to_string(),
            rule: "leaked-raii-guard",
            detail: "avoid `std::mem::forget` in non-test code; own OS/thread guards via RAII"
                .to_string(),
        });
    }

    if code.contains("ConnectNamedPipe(")
        && (!code.contains("FILE_FLAG_OVERLAPPED") || !code.contains("CancelIo("))
    {
        violations.push(RuntimeViolation {
            path: rel_path.to_string(),
            rule: "blocking-named-pipe",
            detail: concat!(
                "Windows named-pipe servers must use `FILE_FLAG_OVERLAPPED` and `CancelIo` ",
                "for deterministic shutdown"
            )
            .to_string(),
        });
    }

    if code.contains("stdout(Stdio::piped())") && code.contains("try_wait(") {
        let has_concurrent_drainer =
            code.contains("spawn_pipe_drainer") || code.contains("std::thread::");
        if !has_concurrent_drainer {
            violations.push(RuntimeViolation {
                path: rel_path.to_string(),
                rule: "blocking-child-pipe",
                detail: concat!(
                    "drain piped child stdout/stderr concurrently while polling `try_wait()` ",
                    "to prevent OS pipe-buffer deadlocks"
                )
                .to_string(),
            });
        }
        if code.contains("target_os = \"windows\"") && !code.contains("CREATE_NO_WINDOW") {
            violations.push(RuntimeViolation {
                path: rel_path.to_string(),
                rule: "windows-child-console",
                detail: "Windows subprocesses polled with `try_wait()` must set `CREATE_NO_WINDOW`"
                    .to_string(),
            });
        }
    }

    if rel_path == "crates/ui-egui/src/lib.rs"
        && code.contains("on_first_frame.take()")
        && !code.contains("frame_counter >= 3")
    {
        violations.push(RuntimeViolation {
            path: rel_path.to_string(),
            rule: "premature-startup-guard-clear",
            detail: concat!(
                "defer `on_first_frame` until at least two GPU swapchain frames have presented ",
                "(`frame_counter >= 3`)"
            )
            .to_string(),
        });
    }

    violations
}

fn collect_rust_sources(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    let entries = fs::read_dir(dir)
        .map_err(|err| format!("failed reading directory `{}`: {err}", dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|err| format!("failed reading dir entry: {err}"))?;
        let path = entry.path();
        if path.is_dir() {
            if let Some(name) = path.file_name().and_then(|n| n.to_str())
                && matches!(name, "target" | "tests" | "dist" | "assets" | "android")
            {
                continue;
            }
            collect_rust_sources(&path, out)?;
        } else if path.extension().and_then(|ext| ext.to_str()) == Some("rs") {
            out.push(path);
        }
    }
    Ok(())
}

pub fn run() -> Result<usize, String> {
    let root = crate::workspace_root()?;
    let mut files = Vec::new();
    for top in ["crates", "apps"] {
        let dir = root.join(top);
        if dir.is_dir() {
            collect_rust_sources(&dir, &mut files)?;
        }
    }
    files.sort();

    let mut violations = Vec::new();
    for path in &files {
        let rel = path
            .strip_prefix(&root)
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/");
        let source = fs::read_to_string(path)
            .map_err(|err| format!("failed reading `{}`: {err}", path.display()))?;
        violations.extend(check_source(&rel, &source));
    }

    if !violations.is_empty() {
        let report = violations
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n");
        return Err(format!("runtime-guard check failed:\n{report}"));
    }

    Ok(files.len())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn runtime_guard_passes_for_workspace() {
        let checked = run().unwrap();
        assert!(checked > 20, "expected to scan workspace Rust sources");
    }

    #[test]
    fn detects_wasm_closure_forget_and_ignores_tests_and_comments() {
        let bad = "fn start() { cb.forget(); Closure::forget(x); }\n";
        let hits = check_source("apps/papercraft-web/src/lib.rs", bad);
        assert!(hits.iter().any(|v| v.rule == "wasm-closure-leak"));

        let commented = concat!(
            "// Never call Closure::forget(x)\n",
            "fn ok() {}\n",
            "#[cfg(test)]\n",
            "mod tests {\n",
            "    fn t() { Closure::forget(x); }\n",
            "}\n",
        );
        assert!(check_source("apps/papercraft-web/src/lib.rs", commented).is_empty());
    }

    #[test]
    fn detects_blocking_named_pipe_without_overlapped_cancel() {
        let bad = "fn serve() { ConnectNamedPipe(h, ptr); }\n";
        let hits = check_source("crates/tablet/src/windows.rs", bad);
        assert!(hits.iter().any(|v| v.rule == "blocking-named-pipe"));

        let good = concat!(
            "#[cfg(test)]\n",
            "const HELPER: u32 = 1;\n",
            "fn serve() {\n",
            "    let f = FILE_FLAG_OVERLAPPED;\n",
            "    ConnectNamedPipe(h, ov);\n",
            "    CancelIo(h);\n",
            "}\n",
        );
        assert!(check_source("crates/tablet/src/windows.rs", good).is_empty());
    }

    #[test]
    fn detects_unbuffered_child_pipe_polling_and_premature_startup_guard() {
        let bad_probe = concat!(
            "#[cfg(target_os = \"windows\")]\n",
            "fn p() { cmd.stdout(Stdio::piped()); child.try_wait(); }\n",
        );
        let hits = check_source("apps/papercraft/src/graphics.rs", bad_probe);
        assert!(hits.iter().any(|v| v.rule == "blocking-child-pipe"));
        assert!(hits.iter().any(|v| v.rule == "windows-child-console"));

        let bad_ui = "fn show() { if let Some(cb) = self.hooks.on_first_frame.take() { cb(); } }\n";
        let ui_hits = check_source("crates/ui-egui/src/lib.rs", bad_ui);
        assert!(
            ui_hits
                .iter()
                .any(|v| v.rule == "premature-startup-guard-clear")
        );
    }
}

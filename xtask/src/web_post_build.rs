//! Trunk `post_build` hook that inlines the splash logo and release version into the staged HTML.

#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const LOGO_PLACEHOLDER: &str = "__PAPERCRAFT_SPLASH_LOGO_DATA_URI__";
const VERSION_PLACEHOLDER: &str = "__PAPERCRAFT_SPLASH_VERSION__";
const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
const MAX_SPLASH_LOGO_BYTES: usize = 1024 * 1024;
const BASE64_TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn encode_base64(bytes: &[u8]) -> String {
    let encoded_len = bytes.len().div_ceil(3).saturating_mul(4);
    let mut out = String::with_capacity(encoded_len);
    let (chunks, remainder) = bytes.as_chunks::<3>();

    for chunk in chunks {
        let n = (u32::from(chunk[0]) << 16) | (u32::from(chunk[1]) << 8) | u32::from(chunk[2]);
        out.push(char::from(BASE64_TABLE[((n >> 18) & 0x3F) as usize]));
        out.push(char::from(BASE64_TABLE[((n >> 12) & 0x3F) as usize]));
        out.push(char::from(BASE64_TABLE[((n >> 6) & 0x3F) as usize]));
        out.push(char::from(BASE64_TABLE[(n & 0x3F) as usize]));
    }

    match remainder {
        [a] => {
            let n = u32::from(*a) << 16;
            out.push(char::from(BASE64_TABLE[((n >> 18) & 0x3F) as usize]));
            out.push(char::from(BASE64_TABLE[((n >> 12) & 0x3F) as usize]));
            out.push('=');
            out.push('=');
        }
        [a, b] => {
            let n = (u32::from(*a) << 16) | (u32::from(*b) << 8);
            out.push(char::from(BASE64_TABLE[((n >> 18) & 0x3F) as usize]));
            out.push(char::from(BASE64_TABLE[((n >> 12) & 0x3F) as usize]));
            out.push(char::from(BASE64_TABLE[((n >> 6) & 0x3F) as usize]));
            out.push('=');
        }
        _ => {}
    }

    out
}

fn escape_html_text(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            other => out.push(other),
        }
    }
    out
}

pub fn inject_splash_assets(
    html: &str,
    png_bytes: &[u8],
    raw_version: &str,
) -> Result<String, String> {
    if png_bytes.is_empty() {
        return Err("splash logo PNG is empty".to_string());
    }
    if png_bytes.len() > MAX_SPLASH_LOGO_BYTES {
        return Err(format!(
            "splash logo PNG size ({} bytes) exceeds limit of {MAX_SPLASH_LOGO_BYTES} bytes",
            png_bytes.len()
        ));
    }
    if !png_bytes.starts_with(&PNG_SIGNATURE) {
        return Err("splash logo asset does not have a valid PNG signature".to_string());
    }
    if !html.contains(LOGO_PLACEHOLDER) {
        return Err(format!(
            "staged HTML is missing required placeholder `{LOGO_PLACEHOLDER}`"
        ));
    }
    if !html.contains(VERSION_PLACEHOLDER) {
        return Err(format!(
            "staged HTML is missing required placeholder `{VERSION_PLACEHOLDER}`"
        ));
    }

    let formatted_version = escape_html_text(&papercraft_doc::format_release_version(raw_version));
    let logo_data_uri = format!("data:image/png;base64,{}", encode_base64(png_bytes));

    let updated = html
        .replace(LOGO_PLACEHOLDER, &logo_data_uri)
        .replace(VERSION_PLACEHOLDER, &formatted_version);

    if updated.contains(LOGO_PLACEHOLDER) || updated.contains(VERSION_PLACEHOLDER) {
        return Err("splash placeholder replacement did not complete cleanly".to_string());
    }
    Ok(updated)
}

fn resolve_staging_dir(args: &[String]) -> Result<PathBuf, String> {
    let mut cli_dir: Option<PathBuf> = None;
    let mut idx = 0;
    while idx < args.len() {
        match args[idx].as_str() {
            "--staging-dir" => {
                let value = args
                    .get(idx + 1)
                    .ok_or_else(|| "missing directory value after `--staging-dir`".to_string())?;
                if value.trim().is_empty() {
                    return Err("`--staging-dir` value must not be empty".to_string());
                }
                cli_dir = Some(PathBuf::from(value));
                idx += 2;
            }
            other => {
                return Err(format!(
                    "unknown argument `{other}` for `web-post-build` (expected optional `--staging-dir <dir>`)"
                ));
            }
        }
    }

    let dir = match cli_dir {
        Some(path) => path,
        None => std::env::var_os("TRUNK_STAGING_DIR")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .ok_or_else(|| {
                "missing staging directory: pass `--staging-dir <dir>` or run via Trunk with `TRUNK_STAGING_DIR` set"
                    .to_string()
            })?,
    };
    if !dir.is_dir() {
        return Err(format!(
            "staging directory does not exist or is not a directory: {}",
            dir.display()
        ));
    }
    Ok(dir)
}

fn resolve_html_file(staging_dir: &Path) -> PathBuf {
    let name = std::env::var("TRUNK_HTML_OUTPUT")
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "index.html".to_string());
    staging_dir.join(name)
}

fn is_workspace_root(dir: &Path) -> bool {
    dir.join("Cargo.toml").is_file() && dir.join("apps").join("papercraft-web").is_dir()
}

fn workspace_root() -> Result<PathBuf, String> {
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

pub fn run(args: &[String]) -> Result<(), String> {
    let staging_dir = resolve_staging_dir(args)?;
    let html_path = resolve_html_file(&staging_dir);
    let html = fs::read_to_string(&html_path)
        .map_err(|err| format!("failed to read staged HTML {}: {err}", html_path.display()))?;

    let logo_path = workspace_root()?
        .join("apps")
        .join("papercraft")
        .join("assets")
        .join("branding")
        .join("papercraft-256.png");
    let png_bytes = fs::read(&logo_path)
        .map_err(|err| format!("failed to read splash logo {}: {err}", logo_path.display()))?;

    let updated = inject_splash_assets(&html, &png_bytes, env!("CARGO_PKG_VERSION"))?;
    fs::write(&html_path, updated).map_err(|err| {
        format!(
            "failed to write updated staged HTML {}: {err}",
            html_path.display()
        )
    })?;
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("{err}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

    struct TempDirGuard(PathBuf);

    impl TempDirGuard {
        fn new(prefix: &str) -> Self {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos());
            let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!(
                "papercraft-{prefix}-{}-{nanos}-{seq}",
                std::process::id()
            ));
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn encode_base64_matches_rfc4648_vectors_and_binary_bytes() {
        let vectors = [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ];
        for (input, expected) in vectors {
            assert_eq!(encode_base64(input.as_bytes()), expected);
        }
        assert_eq!(encode_base64(&[0x00, 0xFF, 0x80, 0xFB, 0xEF]), "AP+A++8=");
    }

    #[test]
    fn inject_splash_assets_replaces_placeholders_and_validates_inputs() {
        let html = format!(
            r#"<img src="{LOGO_PLACEHOLDER}"><span id="splash-version">{VERSION_PLACEHOLDER}</span>"#
        );
        let mut png = PNG_SIGNATURE.to_vec();
        png.extend_from_slice(&[0x00, 0x00, 0x00, 0x0D]);

        let out = inject_splash_assets(&html, &png, "0.17.0").unwrap();
        assert!(out.contains(&format!(
            r#"src="data:image/png;base64,{}""#,
            encode_base64(&png)
        )));
        assert!(out.contains(r#"<span id="splash-version">v0.17.0-beta</span>"#));

        assert!(inject_splash_assets(&html, &[], "0.17.0").is_err());
        assert!(inject_splash_assets(&html, b"not-a-png", "0.17.0").is_err());
        assert!(
            inject_splash_assets(&html, &vec![0u8; MAX_SPLASH_LOGO_BYTES + 1], "0.17.0").is_err()
        );
        assert!(inject_splash_assets(VERSION_PLACEHOLDER, &png, "0.17.0").is_err());
        assert!(inject_splash_assets(LOGO_PLACEHOLDER, &png, "0.17.0").is_err());
    }

    #[test]
    fn escape_html_text_escapes_special_characters() {
        assert_eq!(
            escape_html_text(r#"<v1&"2'3>"#),
            "&lt;v1&amp;&quot;2&#39;3&gt;"
        );
    }

    #[test]
    fn run_transforms_workspace_index_html_in_temp_staging_dir() {
        let temp = TempDirGuard::new("web-post-build");
        let src_index = workspace_root()
            .unwrap()
            .join("apps")
            .join("papercraft-web")
            .join("index.html");
        let staged_index = temp.path().join("index.html");
        fs::copy(&src_index, &staged_index).unwrap();

        run(&[
            "--staging-dir".to_string(),
            temp.path().display().to_string(),
        ])
        .unwrap();

        let rendered = fs::read_to_string(&staged_index).unwrap();
        let expected_version = papercraft_doc::format_release_version(env!("CARGO_PKG_VERSION"));
        assert!(
            rendered.contains(&format!(
                r#"<span class="splash-version" id="splash-version">{expected_version}</span>"#
            )),
            "expected splash version {expected_version} in staged HTML"
        );
        assert!(
            rendered.contains(r#"src="data:image/png;base64,iVBORw0KGgo"#),
            "expected inlined PNG data URI in staged HTML"
        );
        assert!(!rendered.contains("__PAPERCRAFT_SPLASH_"));
        assert!(!rendered.contains("v0.13.4-beta"));
        assert!(!rendered.contains("./papercraft-256.png"));
        assert!(!rendered.contains("is-loading"));
    }
}

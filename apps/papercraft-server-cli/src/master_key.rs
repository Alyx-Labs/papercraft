//! Server-side master wrapping key for `ServerManaged` (Standard Encryption) account DEKs.
//!
//! The 256-bit master key is stored strictly outside `papercraft.redb` (either provided via
//! `PAPERCRAFT_MASTER_KEY` / `--master-key-hex`, `PAPERCRAFT_MASTER_KEY_FILE` / `--master-key-file`,
//! or auto-initialized at `<data_dir>/server_master.key` with restrictive permissions).
//! Key material is zeroized on drop and redacted in all `Debug` output.

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64_STD;
use papercraft_sync::{E2EE_KEY_LEN, write_bytes_atomic_private};
use papercraft_sync_protocol::bytes_to_hex;
use sha2::{Digest, Sha256};
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

pub const DEFAULT_MASTER_KEY_FILENAME: &str = "server_master.key";
const MASTER_KEY_FP_DOMAIN: &[u8] = b"papercraft-server-master-key-fp-v1";
const MASTER_KEY_FP_LEN: usize = 8;

/// Origin of the active [`ServerMasterKey`] for startup diagnostics (never includes key bytes).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MasterKeySource {
    EnvironmentOrFlag,
    ExistingFile(PathBuf),
    InitializedFile(PathBuf),
}

impl MasterKeySource {
    #[must_use]
    pub fn describe(&self) -> String {
        match self {
            Self::EnvironmentOrFlag => {
                "loaded from PAPERCRAFT_MASTER_KEY / --master-key-hex".to_string()
            }
            Self::ExistingFile(path) => format!("loaded from {}", path.display()),
            Self::InitializedFile(path) => format!(
                "initialized at {} (back up this key file separately from papercraft.redb; losing it makes server-managed accounts unrecoverable)",
                path.display()
            ),
        }
    }
}

/// 256-bit symmetric server master key used solely to wrap/unwrap `ServerManaged` account DEKs.
#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct ServerMasterKey {
    bytes: [u8; E2EE_KEY_LEN],
    #[zeroize(skip)]
    fingerprint_hex: String,
    #[zeroize(skip)]
    source: MasterKeySource,
}

impl fmt::Debug for ServerMasterKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ServerMasterKey")
            .field("bytes", &"[REDACTED]")
            .field("fingerprint_hex", &self.fingerprint_hex)
            .field("source", &self.source)
            .finish()
    }
}

impl ServerMasterKey {
    /// Builds a [`ServerMasterKey`] from raw 32-byte material.
    #[must_use]
    pub fn from_raw_bytes(bytes: [u8; E2EE_KEY_LEN], source: MasterKeySource) -> Self {
        let fingerprint_hex = compute_master_key_fingerprint(&bytes);
        Self {
            bytes,
            fingerprint_hex,
            source,
        }
    }

    /// Parses a master key encoded as 64 hex chars or 32-byte standard Base64.
    pub fn parse_encoded(raw: &str, source: MasterKeySource) -> Result<Self, String> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err("server master key is empty".to_string());
        }
        let decoded = Zeroizing::new(
            if trimmed.len() == E2EE_KEY_LEN * 2 && trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
                decode_hex_32(trimmed)?
            } else {
                let bytes =
                    Zeroizing::new(BASE64_STD.decode(trimmed.as_bytes()).map_err(|_| {
                        "server master key must be 64 hex characters or 32-byte base64".to_string()
                    })?);
                if bytes.len() != E2EE_KEY_LEN {
                    return Err(format!(
                        "server master key must decode to {E2EE_KEY_LEN} bytes (got {})",
                        bytes.len()
                    ));
                }
                let mut arr = [0u8; E2EE_KEY_LEN];
                arr.copy_from_slice(&bytes);
                arr
            },
        );
        Ok(Self::from_raw_bytes(*decoded, source))
    }

    /// Resolves the master key according to explicit flag/env -> key file -> `<data_dir>/server_master.key`.
    pub fn resolve(
        data_dir: &Path,
        explicit_key: Option<&str>,
        explicit_key_file: Option<&Path>,
    ) -> Result<Self, String> {
        if let Some(raw) = explicit_key.map(str::trim).filter(|s| !s.is_empty()) {
            return Self::parse_encoded(raw, MasterKeySource::EnvironmentOrFlag);
        }
        if let Some(path) = explicit_key_file {
            if !path.is_file() {
                return Err(format!(
                    "configured master key file `{}` does not exist",
                    path.display()
                ));
            }
            return Self::load_from_file(path);
        }
        Self::load_or_init_in_dir(data_dir)
    }

    /// Loads `<dir>/server_master.key` or initializes a fresh 256-bit key atomically with strict permissions.
    pub fn load_or_init_in_dir(dir: &Path) -> Result<Self, String> {
        fs::create_dir_all(dir).map_err(|err| {
            format!(
                "failed to create server key directory `{}`: {err}",
                dir.display()
            )
        })?;
        let key_path = dir.join(DEFAULT_MASTER_KEY_FILENAME);
        if key_path.exists() {
            return Self::load_from_file(&key_path);
        }

        let mut raw = Zeroizing::new([0u8; E2EE_KEY_LEN]);
        getrandom::fill(&mut *raw)
            .map_err(|err| format!("failed to generate server master key: {err}"))?;
        let encoded = Zeroizing::new(format!("{}\n", bytes_to_hex(&*raw)));
        write_bytes_atomic_private(&key_path, encoded.as_bytes()).map_err(|err| {
            format!(
                "failed to write server master key `{}`: {err}",
                key_path.display()
            )
        })?;
        restrict_key_file_permissions(&key_path);
        Ok(Self::from_raw_bytes(
            *raw,
            MasterKeySource::InitializedFile(key_path),
        ))
    }

    /// Loads an existing master key from `path`.
    pub fn load_from_file(path: &Path) -> Result<Self, String> {
        let content = Zeroizing::new(
            fs::read_to_string(path)
                .map_err(|err| format!("failed to read master key `{}`: {err}", path.display()))?,
        );
        Self::parse_encoded(
            content.as_str(),
            MasterKeySource::ExistingFile(path.to_path_buf()),
        )
    }

    /// Exposes the 32-byte key strictly for XChaCha20-Poly1305 wrap/unwrap calls.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8; E2EE_KEY_LEN] {
        &self.bytes
    }

    /// Non-secret 16-char lowercase hex fingerprint used to detect mismatched server master keys.
    #[must_use]
    pub fn fingerprint_hex(&self) -> &str {
        self.fingerprint_hex.as_str()
    }

    /// Returns the origin metadata for startup logs.
    #[must_use]
    pub fn source(&self) -> &MasterKeySource {
        &self.source
    }
}

fn compute_master_key_fingerprint(key: &[u8; E2EE_KEY_LEN]) -> String {
    let mut h = Sha256::new();
    h.update(MASTER_KEY_FP_DOMAIN);
    h.update(key);
    let digest = h.finalize();
    bytes_to_hex(&digest[..MASTER_KEY_FP_LEN])
}

fn decode_hex_32(hex: &str) -> Result<[u8; E2EE_KEY_LEN], String> {
    let bytes = hex.as_bytes();
    if bytes.len() != E2EE_KEY_LEN * 2 {
        return Err(format!(
            "hex master key must be {} characters",
            E2EE_KEY_LEN * 2
        ));
    }
    let mut out = [0u8; E2EE_KEY_LEN];
    for (idx, chunk) in bytes.as_chunks::<2>().0.iter().enumerate() {
        let hi = hex_nibble(chunk[0])?;
        let lo = hex_nibble(chunk[1])?;
        out[idx] = (hi << 4) | lo;
    }
    Ok(out)
}

fn hex_nibble(b: u8) -> Result<u8, String> {
    match b {
        b'0'..=b'9' => Ok(b - b'0'),
        b'a'..=b'f' => Ok(b - b'a' + 10),
        b'A'..=b'F' => Ok(b - b'A' + 10),
        _ => Err("invalid hex character in server master key".to_string()),
    }
}

fn restrict_key_file_permissions(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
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
        let p = std::env::temp_dir().join(format!("pcraft_master_key_{label}_{nanos}"));
        let _ = fs::remove_dir_all(&p);
        TempDirGuard(p)
    }

    #[test]
    fn master_key_auto_initializes_reloads_and_redacts_debug() {
        let dir = temp_dir("init");
        let first = ServerMasterKey::load_or_init_in_dir(&dir.0).unwrap();
        assert!(matches!(
            first.source(),
            MasterKeySource::InitializedFile(_)
        ));
        let dbg = format!("{first:?}");
        assert!(dbg.contains("[REDACTED]"), "{dbg}");
        assert!(
            !dbg.contains(&bytes_to_hex(first.as_bytes())),
            "raw master key must never appear in Debug output"
        );

        let second = ServerMasterKey::load_or_init_in_dir(&dir.0).unwrap();
        assert!(matches!(second.source(), MasterKeySource::ExistingFile(_)));
        assert_eq!(first.as_bytes(), second.as_bytes());
        assert_eq!(first.fingerprint_hex(), second.fingerprint_hex());
    }

    #[test]
    fn master_key_parses_hex_and_base64_and_rejects_short_inputs() {
        let raw = [0x42u8; E2EE_KEY_LEN];
        let hex = bytes_to_hex(&raw);
        let b64 = BASE64_STD.encode(raw);

        let from_hex =
            ServerMasterKey::parse_encoded(&hex, MasterKeySource::EnvironmentOrFlag).unwrap();
        let from_b64 =
            ServerMasterKey::parse_encoded(&b64, MasterKeySource::EnvironmentOrFlag).unwrap();
        assert_eq!(from_hex.as_bytes(), &raw);
        assert_eq!(from_b64.as_bytes(), &raw);
        assert_eq!(from_hex.fingerprint_hex(), from_b64.fingerprint_hex());

        assert!(
            ServerMasterKey::parse_encoded("short", MasterKeySource::EnvironmentOrFlag).is_err()
        );
    }
}

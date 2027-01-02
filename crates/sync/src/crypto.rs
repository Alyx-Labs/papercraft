//! Pure-Rust end-to-end encryption primitives, envelope format (`PCE1`), Argon2id key wrapping,
//! and checksum-protected Recovery Key generation/parsing for PaperCraft synced accounts.

use std::fmt;
use std::sync::Arc;

use argon2::{Algorithm, Argon2, Params, Version};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64_STD;
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use papercraft_sync_protocol::{
    E2EE_ARGON2_ALGORITHM, E2EE_ARGON2_VERSION, E2EE_BUNDLE_VERSION, E2eeKdfParams, E2eeKeyBundle,
    bytes_to_hex, now_unix_ms,
};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use thiserror::Error;
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

/// Magic prefix identifying a versioned PaperCraft encrypted envelope (`PCE1`).
pub const PCE1_MAGIC: &[u8; 4] = b"PCE1";
/// Envelope format version stored at byte offset `4`.
pub const PCE1_ENVELOPE_VERSION: u8 = 1;
/// Cipher identifier stored at byte offset `5` (`1` = XChaCha20-Poly1305).
pub const PCE1_CIPHER_XCHACHA20_POLY1305: u8 = 1;
/// Fixed header length before ciphertext + 16-byte authentication tag.
pub const PCE1_HEADER_LEN: usize = 44;
/// Authentication tag length for Poly1305.
pub const PCE1_TAG_LEN: usize = 16;
/// Nonce length for XChaCha20-Poly1305 (192 bits).
pub const PCE1_NONCE_LEN: usize = 24;
/// Account tag length stored inside the `PCE1` header (64-bit domain-separated SHA-256 prefix).
pub const PCE1_ACCOUNT_TAG_LEN: usize = 8;
/// Salt length used for Argon2id password KEK and HKDF recovery KEK derivation.
pub const E2EE_SALT_LEN: usize = 16;
/// Symmetric key length in bytes (256 bits).
pub const E2EE_KEY_LEN: usize = 32;
/// Recovery Key raw entropy length + checksum length (`32 + 3 = 35` bytes = `56` Base32 chars).
const RECOVERY_ENTROPY_LEN: usize = 32;
const RECOVERY_CHECKSUM_LEN: usize = 3;
const RECOVERY_TOTAL_BYTES: usize = RECOVERY_ENTROPY_LEN + RECOVERY_CHECKSUM_LEN;
const RECOVERY_BASE32_LEN: usize = 56;
// Pure uppercase alphanumeric 32-symbol alphabet excluding ambiguous 0/O/1/I.
const BASE32_ALPHABET: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

const DOMAIN_ACCOUNT_TAG: &[u8] = b"papercraft-e2ee-acct-tag-v1";
const DOMAIN_ENVELOPE_AAD: &[u8] = b"papercraft-e2ee-aad-v1";
const DOMAIN_RECOVERY_CHECKSUM: &[u8] = b"papercraft-recovery-key-checksum-v1";
const DOMAIN_RECOVERY_KEK: &[u8] = b"papercraft-recovery-kek-v1";
const DOMAIN_BLOB_ID: &[u8] = b"papercraft-e2ee-blob-id-v1";

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum CryptoError {
    #[error("random number generation failed: {0}")]
    Rng(String),
    #[error("key derivation failed: {0}")]
    Kdf(String),
    #[error("encryption failed: {0}")]
    Encrypt(String),
    #[error("decryption failed or data was modified")]
    DecryptFailed,
    #[error("encrypted file belongs to a different account")]
    WrongAccount,
    #[error("invalid encrypted envelope: {0}")]
    InvalidEnvelope(String),
    #[error("invalid recovery key: {0}")]
    InvalidRecoveryKey(String),
    #[error("invalid key bundle: {0}")]
    InvalidBundle(String),
}

/// Logical artifact type authenticated inside every `PCE1` header and AAD.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ArtifactKind {
    LocalNotebook = 1,
    StudioPrefs = 3,
    SyncManifest = 4,
    ServerNotebookBlob = 5,
    ServerFolderPayload = 6,
    ServerPrefsBlob = 7,
    WebWorkspaceMeta = 8,
    WebNotebook = 9,
    WebTrashNotebook = 10,
    WebBlob = 11,
    WrappedDekPassword = 12,
    WrappedDekRecovery = 13,
    WrappedDekServerManaged = 14,
    ServerSessionStateBlob = 15,
}

impl ArtifactKind {
    #[must_use]
    pub const fn from_byte(raw: u8) -> Option<Self> {
        match raw {
            1 => Some(Self::LocalNotebook),
            3 => Some(Self::StudioPrefs),
            4 => Some(Self::SyncManifest),
            5 => Some(Self::ServerNotebookBlob),
            6 => Some(Self::ServerFolderPayload),
            7 => Some(Self::ServerPrefsBlob),
            8 => Some(Self::WebWorkspaceMeta),
            9 => Some(Self::WebNotebook),
            10 => Some(Self::WebTrashNotebook),
            11 => Some(Self::WebBlob),
            12 => Some(Self::WrappedDekPassword),
            13 => Some(Self::WrappedDekRecovery),
            14 => Some(Self::WrappedDekServerManaged),
            15 => Some(Self::ServerSessionStateBlob),
            _ => None,
        }
    }
}

/// Parsed unauthenticated metadata from the leading 20 bytes of a `PCE1` envelope header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pce1Header {
    pub version: u8,
    pub cipher_id: u8,
    pub artifact_kind: ArtifactKind,
    pub flags: u8,
    pub key_epoch: u32,
    pub account_tag: [u8; PCE1_ACCOUNT_TAG_LEN],
}

/// 256-bit per-account Data Encryption Key held exclusively in memory (and OS key stores).
/// Zeroized on drop and intentionally omits `Serialize`, `Display`, and plaintext `Debug`.
#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct AccountDek([u8; E2EE_KEY_LEN]);

impl AccountDek {
    /// Generates a new cryptographically random 256-bit DEK on the client.
    pub fn generate() -> Result<Self, CryptoError> {
        let mut raw = [0u8; E2EE_KEY_LEN];
        fill_random_bytes(&mut raw)?;
        Ok(Self(raw))
    }

    /// Reconstructs a DEK from raw 32-byte key material (zeroizing caller buffer is caller's duty).
    pub fn from_bytes(raw: &[u8]) -> Result<Self, CryptoError> {
        if raw.len() != E2EE_KEY_LEN {
            return Err(CryptoError::InvalidBundle(format!(
                "expected {E2EE_KEY_LEN}-byte DEK, got {}",
                raw.len()
            )));
        }
        let mut bytes = [0u8; E2EE_KEY_LEN];
        bytes.copy_from_slice(raw);
        Ok(Self(bytes))
    }

    /// Exposes the raw 32-byte DEK solely for OS keystore persistence or AEAD key initialization.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8; E2EE_KEY_LEN] {
        &self.0
    }

    /// Returns a constant-time equality comparison against another DEK.
    #[must_use]
    pub fn ct_eq(&self, other: &Self) -> bool {
        bool::from(self.0.ct_eq(&other.0))
    }
}

impl fmt::Debug for AccountDek {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("AccountDek([REDACTED])")
    }
}

/// Active unlocked encryption context bound to a single `CloudUser` account ID and key epoch.
#[derive(Clone)]
pub struct AccountKeyContext {
    pub account_id: String,
    pub account_tag: [u8; PCE1_ACCOUNT_TAG_LEN],
    pub key_epoch: u32,
    dek: Arc<AccountDek>,
}

impl AccountKeyContext {
    /// Constructs an unlocked encryption context for `account_id` and `dek`.
    #[must_use]
    pub fn new(account_id: impl Into<String>, key_epoch: u32, dek: Arc<AccountDek>) -> Self {
        let account_id = account_id.into();
        let account_tag = compute_account_tag(&account_id);
        Self {
            account_id,
            account_tag,
            key_epoch: key_epoch.max(1),
            dek,
        }
    }

    /// Returns the raw DEK handle for OS keystore persistence.
    #[must_use]
    pub fn dek(&self) -> &Arc<AccountDek> {
        &self.dek
    }

    /// Returns the lowercase 16-char hex representation of `account_tag`.
    #[must_use]
    pub fn account_tag_hex(&self) -> String {
        bytes_to_hex(&self.account_tag)
    }

    /// Seals `plaintext` into a fresh `PCE1` envelope with a random 192-bit nonce and explicit AAD.
    pub fn seal(
        &self,
        artifact_kind: ArtifactKind,
        entity_id: &str,
        plaintext: &[u8],
    ) -> Result<Vec<u8>, CryptoError> {
        seal_with_key(
            self.dek.as_bytes(),
            &self.account_id,
            self.account_tag,
            self.key_epoch,
            artifact_kind,
            entity_id,
            plaintext,
        )
    }

    /// Opens and authenticates a `PCE1` envelope, rejecting wrong-account headers and any tampering.
    pub fn open(
        &self,
        artifact_kind: ArtifactKind,
        entity_id: &str,
        envelope: &[u8],
    ) -> Result<Vec<u8>, CryptoError> {
        open_with_key(
            self.dek.as_bytes(),
            &self.account_id,
            self.account_tag,
            artifact_kind,
            entity_id,
            envelope,
        )
    }
}

impl fmt::Debug for AccountKeyContext {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AccountKeyContext")
            .field("account_id", &self.account_id)
            .field("account_tag", &self.account_tag_hex())
            .field("key_epoch", &self.key_epoch)
            .field("dek", &"[REDACTED]")
            .finish()
    }
}

/// 256-bit high-entropy Recovery Key encoded as 56 unambiguous Base32 chars with a 24-bit checksum.
#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct RecoveryKey([u8; RECOVERY_ENTROPY_LEN]);

impl RecoveryKey {
    /// Generates a new random 256-bit Recovery Key.
    pub fn generate() -> Result<Self, CryptoError> {
        let mut raw = [0u8; RECOVERY_ENTROPY_LEN];
        fill_random_bytes(&mut raw)?;
        Ok(Self(raw))
    }

    /// Formats the Recovery Key as 8 hyphenated groups of 7 characters (`XXXXXXX-XXXXXXX-...`).
    #[must_use]
    pub fn to_formatted_string(&self) -> String {
        let checksum = compute_recovery_checksum(&self.0);
        let mut payload = Zeroizing::new([0u8; RECOVERY_TOTAL_BYTES]);
        payload[..RECOVERY_ENTROPY_LEN].copy_from_slice(&self.0);
        payload[RECOVERY_ENTROPY_LEN..].copy_from_slice(&checksum);

        let raw_b32 = encode_base32_35bytes(&payload);
        let mut out = String::with_capacity(RECOVERY_BASE32_LEN + 7);
        for (i, ch) in raw_b32.iter().enumerate() {
            if i > 0 && i % 7 == 0 {
                out.push('-');
            }
            out.push(char::from(*ch));
        }
        out
    }

    /// Parses and checksum-validates a user-entered Recovery Key (case-, space-, and hyphen-insensitive).
    pub fn parse(input: &str) -> Result<Self, CryptoError> {
        let mut cleaned = Vec::with_capacity(RECOVERY_BASE32_LEN);
        for b in input.bytes() {
            if b == b'-' || b.is_ascii_whitespace() {
                continue;
            }
            let up = b.to_ascii_uppercase();
            if cleaned.len() >= RECOVERY_BASE32_LEN {
                return Err(CryptoError::InvalidRecoveryKey(
                    "Recovery Key has too many characters.".to_string(),
                ));
            }
            cleaned.push(up);
        }
        if cleaned.len() != RECOVERY_BASE32_LEN {
            return Err(CryptoError::InvalidRecoveryKey(format!(
                "Recovery Key must contain {RECOVERY_BASE32_LEN} characters (found {}).",
                cleaned.len()
            )));
        }
        let decoded = Zeroizing::new(decode_base32_56chars(&cleaned)?);
        let mut entropy = [0u8; RECOVERY_ENTROPY_LEN];
        entropy.copy_from_slice(&decoded[..RECOVERY_ENTROPY_LEN]);
        let expected = compute_recovery_checksum(&entropy);
        let provided = &decoded[RECOVERY_ENTROPY_LEN..];
        if !bool::from(expected.ct_eq(provided)) {
            entropy.zeroize();
            return Err(CryptoError::InvalidRecoveryKey(
                "Recovery Key checksum does not match. Check for typos and try again.".to_string(),
            ));
        }
        Ok(Self(entropy))
    }

    /// Exposes raw 32-byte recovery entropy for HKDF-SHA256 derivation.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8; RECOVERY_ENTROPY_LEN] {
        &self.0
    }
}

impl fmt::Debug for RecoveryKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("RecoveryKey([REDACTED])")
    }
}

/// Returns `true` when `bytes` starts with the `PCE1` encrypted envelope magic prefix.
#[must_use]
pub fn is_pce1_envelope(bytes: &[u8]) -> bool {
    bytes.starts_with(PCE1_MAGIC)
}

/// Parses and validates the unauthenticated `PCE1` header without requiring any key material.
pub fn inspect_pce1_header(bytes: &[u8]) -> Result<Pce1Header, CryptoError> {
    if bytes.len() < PCE1_HEADER_LEN + PCE1_TAG_LEN {
        return Err(CryptoError::InvalidEnvelope(
            "encrypted payload is truncated".to_string(),
        ));
    }
    if &bytes[..4] != PCE1_MAGIC {
        return Err(CryptoError::InvalidEnvelope(
            "missing PCE1 header magic".to_string(),
        ));
    }
    let version = bytes[4];
    if version != PCE1_ENVELOPE_VERSION {
        return Err(CryptoError::InvalidEnvelope(format!(
            "unsupported PCE1 envelope version {version}"
        )));
    }
    let cipher_id = bytes[5];
    if cipher_id != PCE1_CIPHER_XCHACHA20_POLY1305 {
        return Err(CryptoError::InvalidEnvelope(format!(
            "unsupported PCE1 cipher id {cipher_id}"
        )));
    }
    let artifact_kind = ArtifactKind::from_byte(bytes[6]).ok_or_else(|| {
        CryptoError::InvalidEnvelope(format!("unknown PCE1 artifact kind {}", bytes[6]))
    })?;
    let flags = bytes[7];
    let key_epoch = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]);
    if key_epoch == 0 {
        return Err(CryptoError::InvalidEnvelope(
            "invalid zero key_epoch in PCE1 header".to_string(),
        ));
    }
    let mut account_tag = [0u8; PCE1_ACCOUNT_TAG_LEN];
    account_tag.copy_from_slice(&bytes[12..20]);
    Ok(Pce1Header {
        version,
        cipher_id,
        artifact_kind,
        flags,
        key_epoch,
        account_tag,
    })
}

/// Computes the deterministic 64-bit account tag bound into every `PCE1` header.
#[must_use]
pub fn compute_account_tag(account_id: &str) -> [u8; PCE1_ACCOUNT_TAG_LEN] {
    let mut h = Sha256::new();
    h.update(DOMAIN_ACCOUNT_TAG);
    h.update((account_id.len() as u64).to_le_bytes());
    h.update(account_id.as_bytes());
    let digest = h.finalize();
    let mut tag = [0u8; PCE1_ACCOUNT_TAG_LEN];
    tag.copy_from_slice(&digest[..PCE1_ACCOUNT_TAG_LEN]);
    tag
}

/// Derives a keyed, domain-separated opaque blob identifier for encrypted IndexedDB deduplication.
#[must_use]
pub fn keyed_blob_id(ctx: &AccountKeyContext, plaintext_sha256_hex: &str) -> String {
    let mac = hmac_sha256(
        ctx.dek.as_bytes(),
        &[
            DOMAIN_BLOB_ID,
            ctx.account_id.as_bytes(),
            plaintext_sha256_hex.as_bytes(),
        ],
    );
    format!("e2ee:{}:{}", ctx.account_tag_hex(), bytes_to_hex(&mac))
}

/// Fills `dest` with cryptographically secure random bytes from OS or browser CSPRNG.
pub fn fill_random_bytes(dest: &mut [u8]) -> Result<(), CryptoError> {
    if dest.is_empty() {
        return Ok(());
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        getrandom::fill(dest).map_err(|err| CryptoError::Rng(err.to_string()))
    }
    #[cfg(target_arch = "wasm32")]
    {
        use js_sys::wasm_bindgen::JsCast;
        use js_sys::{Function, Reflect, Uint8Array, global};
        let crypto = Reflect::get(&global(), &"crypto".into())
            .map_err(|_| CryptoError::Rng("Web Crypto API is unavailable".to_string()))?;
        let get_random_val = Reflect::get(&crypto, &"getRandomValues".into())
            .map_err(|_| CryptoError::Rng("crypto.getRandomValues is unavailable".to_string()))?;
        let get_random: Function = get_random_val
            .dyn_into()
            .map_err(|_| CryptoError::Rng("crypto.getRandomValues is not callable".to_string()))?;
        let buf = Uint8Array::new_with_length(dest.len() as u32);
        get_random
            .call1(&crypto, &buf)
            .map_err(|_| CryptoError::Rng("crypto.getRandomValues failed".to_string()))?;
        buf.copy_to(dest);
        Ok(())
    }
}

/// Generates a new [`E2eeKeyBundle`] wrapping `dek` independently with `password` (Argon2id)
/// and `recovery_key` (HKDF-SHA256).
pub fn create_key_bundle(
    account_id: &str,
    key_epoch: u32,
    dek: &AccountDek,
    password: &str,
    recovery_key: &RecoveryKey,
    kdf: E2eeKdfParams,
) -> Result<E2eeKeyBundle, CryptoError> {
    kdf.validate()
        .map_err(|e| CryptoError::InvalidBundle(e.to_string()))?;
    let epoch = key_epoch.max(1);
    let account_tag = compute_account_tag(account_id);

    let mut pw_salt = [0u8; E2EE_SALT_LEN];
    let mut rec_salt = [0u8; E2EE_SALT_LEN];
    fill_random_bytes(&mut pw_salt)?;
    fill_random_bytes(&mut rec_salt)?;

    let pw_kek = derive_password_kek(password, &pw_salt, &kdf)?;
    let rec_kek = derive_recovery_kek(recovery_key, &rec_salt, account_id)?;

    let pw_wrapped = seal_with_key(
        &pw_kek,
        account_id,
        account_tag,
        epoch,
        ArtifactKind::WrappedDekPassword,
        "dek-pw",
        dek.as_bytes(),
    )?;
    let rec_wrapped = seal_with_key(
        &rec_kek,
        account_id,
        account_tag,
        epoch,
        ArtifactKind::WrappedDekRecovery,
        "dek-rec",
        dek.as_bytes(),
    )?;

    Ok(E2eeKeyBundle {
        bundle_version: E2EE_BUNDLE_VERSION,
        key_epoch: epoch,
        account_tag_hex: bytes_to_hex(&account_tag),
        kdf,
        password_salt_b64: BASE64_STD.encode(pw_salt),
        password_wrapped_dek_b64: BASE64_STD.encode(pw_wrapped),
        recovery_salt_b64: BASE64_STD.encode(rec_salt),
        recovery_wrapped_dek_b64: BASE64_STD.encode(rec_wrapped),
        updated_at_ms: now_unix_ms(),
    })
}

/// Unwraps the account [`AccountDek`] from `bundle` using the account password.
pub fn unwrap_dek_with_password(
    account_id: &str,
    bundle: &E2eeKeyBundle,
    password: &str,
) -> Result<AccountDek, CryptoError> {
    bundle
        .validate()
        .map_err(|e| CryptoError::InvalidBundle(e.to_string()))?;
    let expected_tag = compute_account_tag(account_id);
    if bundle.account_tag_hex != bytes_to_hex(&expected_tag) {
        return Err(CryptoError::WrongAccount);
    }
    let salt = decode_salt(&bundle.password_salt_b64)?;
    let wrapped = BASE64_STD
        .decode(bundle.password_wrapped_dek_b64.as_bytes())
        .map_err(|_| CryptoError::InvalidBundle("malformed password_wrapped_dek_b64".into()))?;
    let header = inspect_pce1_header(&wrapped)?;
    if header.key_epoch != bundle.key_epoch {
        return Err(CryptoError::InvalidBundle(
            "wrapped DEK key_epoch does not match bundle".to_string(),
        ));
    }
    let kek = derive_password_kek(password, &salt, &bundle.kdf)?;
    let raw_dek = Zeroizing::new(open_with_key(
        &kek,
        account_id,
        expected_tag,
        ArtifactKind::WrappedDekPassword,
        "dek-pw",
        &wrapped,
    )?);
    AccountDek::from_bytes(&raw_dek)
}

/// Unwraps the account [`AccountDek`] from `bundle` using the Recovery Key.
pub fn unwrap_dek_with_recovery_key(
    account_id: &str,
    bundle: &E2eeKeyBundle,
    recovery_key: &RecoveryKey,
) -> Result<AccountDek, CryptoError> {
    bundle
        .validate()
        .map_err(|e| CryptoError::InvalidBundle(e.to_string()))?;
    let expected_tag = compute_account_tag(account_id);
    if bundle.account_tag_hex != bytes_to_hex(&expected_tag) {
        return Err(CryptoError::WrongAccount);
    }
    let salt = decode_salt(&bundle.recovery_salt_b64)?;
    let wrapped = BASE64_STD
        .decode(bundle.recovery_wrapped_dek_b64.as_bytes())
        .map_err(|_| CryptoError::InvalidBundle("malformed recovery_wrapped_dek_b64".into()))?;
    let header = inspect_pce1_header(&wrapped)?;
    if header.key_epoch != bundle.key_epoch {
        return Err(CryptoError::InvalidBundle(
            "wrapped DEK key_epoch does not match bundle".to_string(),
        ));
    }
    let kek = derive_recovery_kek(recovery_key, &salt, account_id)?;
    let raw_dek = Zeroizing::new(open_with_key(
        &kek,
        account_id,
        expected_tag,
        ArtifactKind::WrappedDekRecovery,
        "dek-rec",
        &wrapped,
    )?);
    AccountDek::from_bytes(&raw_dek)
}

/// Re-wraps the existing [`AccountDek`] under a new password and fresh Argon2id salt without
/// changing the DEK or re-encrypting any notebooks.
pub fn rewrap_bundle_with_new_password(
    account_id: &str,
    existing: &E2eeKeyBundle,
    dek: &AccountDek,
    new_password: &str,
) -> Result<E2eeKeyBundle, CryptoError> {
    existing
        .validate()
        .map_err(|e| CryptoError::InvalidBundle(e.to_string()))?;
    let expected_tag = compute_account_tag(account_id);
    if existing.account_tag_hex != bytes_to_hex(&expected_tag) {
        return Err(CryptoError::WrongAccount);
    }
    let mut new_salt = [0u8; E2EE_SALT_LEN];
    fill_random_bytes(&mut new_salt)?;
    let kdf = E2eeKdfParams::default();
    let new_kek = derive_password_kek(new_password, &new_salt, &kdf)?;
    let wrapped = seal_with_key(
        &new_kek,
        account_id,
        expected_tag,
        existing.key_epoch,
        ArtifactKind::WrappedDekPassword,
        "dek-pw",
        dek.as_bytes(),
    )?;
    let mut updated = existing.clone();
    updated.kdf = kdf;
    updated.password_salt_b64 = BASE64_STD.encode(new_salt);
    updated.password_wrapped_dek_b64 = BASE64_STD.encode(wrapped);
    updated.updated_at_ms = now_unix_ms();
    Ok(updated)
}

/// Replaces the wrapped Recovery Key copy in `existing` while keeping the DEK and password wrap intact.
pub fn rotate_recovery_key_in_bundle(
    account_id: &str,
    existing: &E2eeKeyBundle,
    dek: &AccountDek,
    new_recovery_key: &RecoveryKey,
) -> Result<E2eeKeyBundle, CryptoError> {
    existing
        .validate()
        .map_err(|e| CryptoError::InvalidBundle(e.to_string()))?;
    let expected_tag = compute_account_tag(account_id);
    if existing.account_tag_hex != bytes_to_hex(&expected_tag) {
        return Err(CryptoError::WrongAccount);
    }
    let mut new_salt = [0u8; E2EE_SALT_LEN];
    fill_random_bytes(&mut new_salt)?;
    let kek = derive_recovery_kek(new_recovery_key, &new_salt, account_id)?;
    let wrapped = seal_with_key(
        &kek,
        account_id,
        expected_tag,
        existing.key_epoch,
        ArtifactKind::WrappedDekRecovery,
        "dek-rec",
        dek.as_bytes(),
    )?;
    let mut updated = existing.clone();
    updated.recovery_salt_b64 = BASE64_STD.encode(new_salt);
    updated.recovery_wrapped_dek_b64 = BASE64_STD.encode(wrapped);
    updated.updated_at_ms = now_unix_ms();
    Ok(updated)
}

/// Wraps an account [`AccountDek`] with a 256-bit server master key for `ServerManaged` accounts,
/// binding `server_id`, `account_id`, and `key_epoch` in the authenticated header and AAD.
pub fn seal_server_managed_dek(
    master_key: &[u8; E2EE_KEY_LEN],
    server_id: &str,
    account_id: &str,
    key_epoch: u32,
    dek: &AccountDek,
) -> Result<Vec<u8>, CryptoError> {
    let epoch = key_epoch.max(1);
    let account_tag = compute_account_tag(account_id);
    let entity_id = format!("srv-dek:{server_id}");
    seal_with_key(
        master_key,
        account_id,
        account_tag,
        epoch,
        ArtifactKind::WrappedDekServerManaged,
        &entity_id,
        dek.as_bytes(),
    )
}

/// Unwraps a server-managed [`AccountDek`] wrapped by [`seal_server_managed_dek`].
pub fn open_server_managed_dek(
    master_key: &[u8; E2EE_KEY_LEN],
    server_id: &str,
    account_id: &str,
    expected_key_epoch: u32,
    wrapped: &[u8],
) -> Result<AccountDek, CryptoError> {
    let header = inspect_pce1_header(wrapped)?;
    if header.key_epoch != expected_key_epoch.max(1) {
        return Err(CryptoError::InvalidBundle(
            "server-managed DEK key_epoch does not match metadata".to_string(),
        ));
    }
    let account_tag = compute_account_tag(account_id);
    let entity_id = format!("srv-dek:{server_id}");
    let raw = Zeroizing::new(open_with_key(
        master_key,
        account_id,
        account_tag,
        ArtifactKind::WrappedDekServerManaged,
        &entity_id,
        wrapped,
    )?);
    AccountDek::from_bytes(&raw)
}

/// Encodes an [`AccountDek`] to standard Base64 inside a zeroizing string buffer.
#[must_use]
pub fn encode_dek_b64(dek: &AccountDek) -> Zeroizing<String> {
    Zeroizing::new(BASE64_STD.encode(dek.as_bytes()))
}

/// Decodes a Base64-encoded 32-byte [`AccountDek`], zeroizing intermediate byte buffers on drop.
pub fn decode_dek_b64(encoded: &str) -> Result<AccountDek, CryptoError> {
    let raw = Zeroizing::new(
        BASE64_STD
            .decode(encoded.trim().as_bytes())
            .map_err(|_| CryptoError::InvalidBundle("malformed managed_dek_b64".to_string()))?,
    );
    AccountDek::from_bytes(&raw)
}

fn decode_salt(salt_b64: &str) -> Result<[u8; E2EE_SALT_LEN], CryptoError> {
    let raw = BASE64_STD
        .decode(salt_b64.as_bytes())
        .map_err(|_| CryptoError::InvalidBundle("malformed salt encoding".to_string()))?;
    if raw.len() != E2EE_SALT_LEN {
        return Err(CryptoError::InvalidBundle(format!(
            "expected {E2EE_SALT_LEN}-byte salt, got {}",
            raw.len()
        )));
    }
    let mut salt = [0u8; E2EE_SALT_LEN];
    salt.copy_from_slice(&raw);
    Ok(salt)
}

fn derive_password_kek(
    password: &str,
    salt: &[u8; E2EE_SALT_LEN],
    kdf: &E2eeKdfParams,
) -> Result<Zeroizing<[u8; E2EE_KEY_LEN]>, CryptoError> {
    kdf.validate()
        .map_err(|e| CryptoError::InvalidBundle(e.to_string()))?;
    let version = if kdf.version == E2EE_ARGON2_VERSION {
        Version::V0x13
    } else {
        return Err(CryptoError::Kdf("unsupported Argon2id version".into()));
    };
    if kdf.algorithm != E2EE_ARGON2_ALGORITHM {
        return Err(CryptoError::Kdf("unsupported KDF algorithm".into()));
    }
    let params = Params::new(kdf.m_cost_kib, kdf.t_cost, kdf.p_cost, Some(E2EE_KEY_LEN))
        .map_err(|err| CryptoError::Kdf(err.to_string()))?;
    let argon2 = Argon2::new(Algorithm::Argon2id, version, params);
    let mut key = Zeroizing::new([0u8; E2EE_KEY_LEN]);
    argon2
        .hash_password_into(password.as_bytes(), salt, &mut *key)
        .map_err(|err| CryptoError::Kdf(err.to_string()))?;
    Ok(key)
}

fn derive_recovery_kek(
    recovery_key: &RecoveryKey,
    salt: &[u8; E2EE_SALT_LEN],
    account_id: &str,
) -> Result<Zeroizing<[u8; E2EE_KEY_LEN]>, CryptoError> {
    let mut info = Vec::with_capacity(DOMAIN_RECOVERY_KEK.len() + account_id.len());
    info.extend_from_slice(DOMAIN_RECOVERY_KEK);
    info.extend_from_slice(account_id.as_bytes());
    Ok(hkdf_sha256(salt, recovery_key.as_bytes(), &info))
}

fn build_envelope_header(
    artifact_kind: ArtifactKind,
    key_epoch: u32,
    account_tag: [u8; PCE1_ACCOUNT_TAG_LEN],
    nonce: [u8; PCE1_NONCE_LEN],
) -> [u8; PCE1_HEADER_LEN] {
    let mut hdr = [0u8; PCE1_HEADER_LEN];
    hdr[0..4].copy_from_slice(PCE1_MAGIC);
    hdr[4] = PCE1_ENVELOPE_VERSION;
    hdr[5] = PCE1_CIPHER_XCHACHA20_POLY1305;
    hdr[6] = artifact_kind as u8;
    hdr[7] = 0;
    hdr[8..12].copy_from_slice(&key_epoch.to_le_bytes());
    hdr[12..20].copy_from_slice(&account_tag);
    hdr[20..44].copy_from_slice(&nonce);
    hdr
}

fn build_aad(header_prefix_20: &[u8], account_id: &str, entity_id: &str) -> Vec<u8> {
    let mut aad = Vec::with_capacity(
        DOMAIN_ENVELOPE_AAD.len() + 20 + 8 + account_id.len() + 8 + entity_id.len(),
    );
    aad.extend_from_slice(DOMAIN_ENVELOPE_AAD);
    aad.extend_from_slice(header_prefix_20);
    aad.extend_from_slice(&(account_id.len() as u64).to_le_bytes());
    aad.extend_from_slice(account_id.as_bytes());
    aad.extend_from_slice(&(entity_id.len() as u64).to_le_bytes());
    aad.extend_from_slice(entity_id.as_bytes());
    aad
}

fn seal_with_key(
    key: &[u8; E2EE_KEY_LEN],
    account_id: &str,
    account_tag: [u8; PCE1_ACCOUNT_TAG_LEN],
    key_epoch: u32,
    artifact_kind: ArtifactKind,
    entity_id: &str,
    plaintext: &[u8],
) -> Result<Vec<u8>, CryptoError> {
    let mut nonce = [0u8; PCE1_NONCE_LEN];
    fill_random_bytes(&mut nonce)?;
    let header = build_envelope_header(artifact_kind, key_epoch, account_tag, nonce);
    let aad = build_aad(&header[..20], account_id, entity_id);
    let cipher = XChaCha20Poly1305::new(key.into());
    let xnonce = XNonce::from(nonce);
    let ciphertext = cipher
        .encrypt(
            &xnonce,
            Payload {
                msg: plaintext,
                aad: &aad,
            },
        )
        .map_err(|_| CryptoError::Encrypt("AEAD encryption error".to_string()))?;
    let mut out = Vec::with_capacity(PCE1_HEADER_LEN + ciphertext.len());
    out.extend_from_slice(&header);
    out.extend_from_slice(&ciphertext);
    Ok(out)
}

fn open_with_key(
    key: &[u8; E2EE_KEY_LEN],
    account_id: &str,
    expected_tag: [u8; PCE1_ACCOUNT_TAG_LEN],
    expected_kind: ArtifactKind,
    entity_id: &str,
    envelope: &[u8],
) -> Result<Vec<u8>, CryptoError> {
    let header = inspect_pce1_header(envelope)?;
    if !bool::from(header.account_tag.ct_eq(&expected_tag)) {
        return Err(CryptoError::WrongAccount);
    }
    if header.artifact_kind != expected_kind {
        return Err(CryptoError::DecryptFailed);
    }
    let mut nonce = [0u8; PCE1_NONCE_LEN];
    nonce.copy_from_slice(&envelope[20..44]);
    let aad = build_aad(&envelope[..20], account_id, entity_id);
    let cipher = XChaCha20Poly1305::new(key.into());
    let xnonce = XNonce::from(nonce);
    cipher
        .decrypt(
            &xnonce,
            Payload {
                msg: &envelope[PCE1_HEADER_LEN..],
                aad: &aad,
            },
        )
        .map_err(|_| CryptoError::DecryptFailed)
}

fn hmac_sha256(key: &[u8], parts: &[&[u8]]) -> [u8; 32] {
    const BLOCK: usize = 64;
    let mut key_block = Zeroizing::new([0u8; BLOCK]);
    if key.len() > BLOCK {
        let digest = Sha256::digest(key);
        key_block[..32].copy_from_slice(&digest);
    } else {
        key_block[..key.len()].copy_from_slice(key);
    }
    let mut ipad = Zeroizing::new([0x36u8; BLOCK]);
    let mut opad = Zeroizing::new([0x5cu8; BLOCK]);
    for i in 0..BLOCK {
        ipad[i] ^= key_block[i];
        opad[i] ^= key_block[i];
    }
    let mut inner = Sha256::new();
    inner.update(*ipad);
    for p in parts {
        inner.update(*p);
    }
    let inner_hash = inner.finalize();

    let mut outer = Sha256::new();
    outer.update(*opad);
    outer.update(inner_hash);
    let outer_hash = outer.finalize();
    let mut out = [0u8; 32];
    out.copy_from_slice(&outer_hash);
    out
}

/// RFC 5869 HKDF-SHA256 producing a 32-byte derived key.
fn hkdf_sha256(salt: &[u8], ikm: &[u8], info: &[u8]) -> Zeroizing<[u8; E2EE_KEY_LEN]> {
    let prk = Zeroizing::new(hmac_sha256(salt, &[ikm]));
    let okm = hmac_sha256(&*prk, &[info, &[1u8]]);
    Zeroizing::new(okm)
}

fn compute_recovery_checksum(entropy: &[u8; RECOVERY_ENTROPY_LEN]) -> [u8; RECOVERY_CHECKSUM_LEN] {
    let mut h = Sha256::new();
    h.update(DOMAIN_RECOVERY_CHECKSUM);
    h.update(entropy);
    let digest = h.finalize();
    [digest[0], digest[1], digest[2]]
}

fn encode_base32_35bytes(input: &[u8; RECOVERY_TOTAL_BYTES]) -> [u8; RECOVERY_BASE32_LEN] {
    let mut out = [b'A'; RECOVERY_BASE32_LEN];
    let mut acc: u32 = 0;
    let mut bits: u32 = 0;
    let mut idx = 0usize;
    for &byte in input {
        acc = (acc << 8) | u32::from(byte);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            let val = ((acc >> bits) & 0x1f) as usize;
            out[idx] = BASE32_ALPHABET[val];
            idx += 1;
        }
    }
    out
}

fn decode_base32_symbol(ch: u8) -> Result<u32, CryptoError> {
    if let Some(pos) = BASE32_ALPHABET.iter().position(|&c| c == ch) {
        return Ok(pos as u32);
    }
    Err(CryptoError::InvalidRecoveryKey(format!(
        "unexpected character `{}` in Recovery Key.",
        char::from(ch)
    )))
}

fn decode_base32_56chars(chars: &[u8]) -> Result<[u8; RECOVERY_TOTAL_BYTES], CryptoError> {
    let mut out = [0u8; RECOVERY_TOTAL_BYTES];
    let mut acc: u32 = 0;
    let mut bits: u32 = 0;
    let mut out_idx = 0usize;
    for &ch in chars {
        let sym = decode_base32_symbol(ch)?;
        acc = (acc << 5) | sym;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            if out_idx < RECOVERY_TOTAL_BYTES {
                out[out_idx] = ((acc >> bits) & 0xff) as u8;
                out_idx += 1;
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn fast_test_kdf() -> E2eeKdfParams {
        E2eeKdfParams {
            algorithm: E2EE_ARGON2_ALGORITHM.to_string(),
            version: E2EE_ARGON2_VERSION,
            m_cost_kib: 8_192,
            t_cost: 1,
            p_cost: 1,
        }
    }

    #[test]
    fn recovery_key_roundtrips_normalizes_and_rejects_typos() {
        let rk = RecoveryKey::generate().unwrap();
        let formatted = rk.to_formatted_string();
        assert_eq!(formatted.len(), 56 + 7);
        assert_eq!(formatted.split('-').count(), 8);

        let parsed =
            RecoveryKey::parse(&formatted.to_ascii_lowercase().replace('-', "  ")).unwrap();
        assert!(bool::from(rk.as_bytes().ct_eq(parsed.as_bytes())));

        // Flip one character -> checksum must reject immediately.
        let mut chars: Vec<char> = formatted.chars().collect();
        chars[0] = if chars[0] == 'A' { 'B' } else { 'A' };
        let mutated: String = chars.into_iter().collect();
        assert!(RecoveryKey::parse(&mutated).is_err());

        // Wrong length or invalid symbol (always mutates index 0 to invalid Base32 char '0').
        assert!(RecoveryKey::parse("ABCD").is_err());
        let mut invalid_sym: Vec<char> = formatted.chars().collect();
        invalid_sym[0] = '0';
        let invalid_sym: String = invalid_sym.into_iter().collect();
        assert!(RecoveryKey::parse(&invalid_sym).is_err());
    }

    #[test]
    fn bundle_wraps_unwraps_rewraps_on_password_change_and_rejects_wrong_password() {
        let dek = AccountDek::generate().unwrap();
        let rk = RecoveryKey::generate().unwrap();
        let acct = "user-alice-123";

        let bundle =
            create_key_bundle(acct, 1, &dek, "CorrectHorseBattery1!", &rk, fast_test_kdf())
                .unwrap();
        assert!(bundle.validate().is_ok());

        let via_pw = unwrap_dek_with_password(acct, &bundle, "CorrectHorseBattery1!").unwrap();
        assert!(dek.ct_eq(&via_pw));

        let via_rk = unwrap_dek_with_recovery_key(acct, &bundle, &rk).unwrap();
        assert!(dek.ct_eq(&via_rk));

        assert!(unwrap_dek_with_password(acct, &bundle, "WrongPassword!").is_err());
        assert!(matches!(
            unwrap_dek_with_password("other-user", &bundle, "CorrectHorseBattery1!"),
            Err(CryptoError::WrongAccount)
        ));

        // Password change re-wraps the EXACT SAME DEK without needing to re-encrypt notebooks.
        let rewrapped =
            rewrap_bundle_with_new_password(acct, &bundle, &dek, "NewStrongPassword9!").unwrap();
        assert!(unwrap_dek_with_password(acct, &rewrapped, "CorrectHorseBattery1!").is_err());
        let after_pw = unwrap_dek_with_password(acct, &rewrapped, "NewStrongPassword9!").unwrap();
        assert!(dek.ct_eq(&after_pw));
        let still_rk = unwrap_dek_with_recovery_key(acct, &rewrapped, &rk).unwrap();
        assert!(dek.ct_eq(&still_rk));
    }

    #[test]
    fn envelope_uses_unique_nonces_and_rejects_aad_and_ciphertext_tampering() {
        let dek = Arc::new(AccountDek::generate().unwrap());
        let ctx = AccountKeyContext::new("acct-1", 1, Arc::clone(&dek));
        let other_ctx = AccountKeyContext::new("acct-2", 1, dek);

        let pt = b"Secret handwritten calculus notes";
        let env1 = ctx
            .seal(ArtifactKind::ServerNotebookBlob, "nb-1", pt)
            .unwrap();
        let env2 = ctx
            .seal(ArtifactKind::ServerNotebookBlob, "nb-1", pt)
            .unwrap();
        assert!(is_pce1_envelope(&env1));
        assert_ne!(
            &env1[20..44],
            &env2[20..44],
            "nonces must be unique per write"
        );
        assert_ne!(env1, env2);
        assert_eq!(
            ctx.open(ArtifactKind::ServerNotebookBlob, "nb-1", &env1)
                .unwrap(),
            pt
        );

        // Wrong entity_id -> AAD mismatch.
        assert!(matches!(
            ctx.open(ArtifactKind::ServerNotebookBlob, "nb-2", &env1),
            Err(CryptoError::DecryptFailed)
        ));
        // Wrong artifact_kind -> rejected.
        assert!(matches!(
            ctx.open(ArtifactKind::StudioPrefs, "nb-1", &env1),
            Err(CryptoError::DecryptFailed)
        ));
        // Wrong account -> WrongAccount.
        assert!(matches!(
            other_ctx.open(ArtifactKind::ServerNotebookBlob, "nb-1", &env1),
            Err(CryptoError::WrongAccount)
        ));
        // Bit flip in header or ciphertext -> rejected.
        let mut flipped = env1.clone();
        let last = flipped.len() - 1;
        flipped[last] ^= 0x01;
        assert!(matches!(
            ctx.open(ArtifactKind::ServerNotebookBlob, "nb-1", &flipped),
            Err(CryptoError::DecryptFailed)
        ));
        let mut trunc = env1.clone();
        trunc.truncate(12);
        assert!(matches!(
            ctx.open(ArtifactKind::ServerNotebookBlob, "nb-1", &trunc),
            Err(CryptoError::InvalidEnvelope(_))
        ));
    }

    #[test]
    fn hostile_kdf_params_are_rejected_and_debug_redacts_secrets() {
        let mut bad = fast_test_kdf();
        bad.m_cost_kib = 999_999_999;
        assert!(bad.validate().is_err());

        let mut bad2 = fast_test_kdf();
        bad2.t_cost = 99;
        assert!(bad2.validate().is_err());

        let dek = AccountDek::generate().unwrap();
        let rk = RecoveryKey::generate().unwrap();
        assert!(format!("{dek:?}").contains("REDACTED"));
        assert!(format!("{rk:?}").contains("REDACTED"));
    }

    #[test]
    fn hkdf_sha256_matches_rfc5869_vector_prefix() {
        // RFC 5869 Test Case 1 (first 32 bytes of 42-byte OKM).
        let ikm = [0x0bu8; 22];
        let salt: [u8; 13] = [
            0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c,
        ];
        let info: [u8; 10] = [0xf0, 0xf1, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8, 0xf9];
        let okm = hkdf_sha256(&salt, &ikm, &info);
        assert_eq!(
            bytes_to_hex(&*okm),
            "3cb25f25faacd57a90434f64d0362f2a2d2d0a90cf1a5a4c5db02d56ecc4c5bf"
        );
    }
}

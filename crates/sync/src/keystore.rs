//! Cross-platform secure key store abstraction keeping unlocked account DEKs outside user folders.

use std::collections::HashMap;
use std::sync::Mutex;

use sha2::{Digest, Sha256};
use thiserror::Error;
use zeroize::Zeroizing;

use crate::crypto::{AccountDek, E2EE_KEY_LEN};
use papercraft_sync_protocol::{bytes_to_hex, normalize_server_url};

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum KeyStoreError {
    #[error("secure OS keystore is unavailable: {0}")]
    Unavailable(String),
    #[error("secure OS keystore error: {0}")]
    Io(String),
    #[error("stored device key data is invalid")]
    Corrupt,
}

/// Platform-backed storage for per-account unlocked 256-bit DEKs.
/// Implementations must never persist raw keys in user document folders or plaintext files.
pub trait SecureKeyStore: Send + Sync {
    fn backend_name(&self) -> &'static str;
    fn is_persistent(&self) -> bool;
    fn store_dek(&self, account_key: &str, dek: &AccountDek) -> Result<(), KeyStoreError>;
    fn load_dek(&self, account_key: &str) -> Result<Option<AccountDek>, KeyStoreError>;
    fn delete_dek(&self, account_key: &str) -> Result<(), KeyStoreError>;
}

/// Derives a stable, filesystem- and OS-keystore-safe account identifier binding the server
/// identity and `user_id` without exposing emails or raw server URLs in credential names.
#[must_use]
pub fn account_keystore_id(server_id_or_url: &str, user_id: &str) -> String {
    let norm = normalize_server_url(server_id_or_url)
        .unwrap_or_else(|_| server_id_or_url.trim().to_string())
        .to_ascii_lowercase();
    let mut h = Sha256::new();
    h.update(b"papercraft-e2ee-keystore-id-v1");
    h.update((norm.len() as u64).to_le_bytes());
    h.update(norm.as_bytes());
    h.update((user_id.trim().len() as u64).to_le_bytes());
    h.update(user_id.trim().as_bytes());
    format!("papercraft.e2ee.{}", bytes_to_hex(&h.finalize()[..16]))
}

/// Ephemeral in-memory key store used in tests or when no persistent OS keyring daemon exists.
#[derive(Default)]
pub struct MemoryOnlyKeyStore {
    entries: Mutex<HashMap<String, Zeroizing<[u8; E2EE_KEY_LEN]>>>,
}

impl MemoryOnlyKeyStore {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

impl SecureKeyStore for MemoryOnlyKeyStore {
    fn backend_name(&self) -> &'static str {
        "Session memory only"
    }

    fn is_persistent(&self) -> bool {
        false
    }

    fn store_dek(&self, account_key: &str, dek: &AccountDek) -> Result<(), KeyStoreError> {
        let mut guard = self
            .entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.insert(account_key.to_string(), Zeroizing::new(*dek.as_bytes()));
        Ok(())
    }

    fn load_dek(&self, account_key: &str) -> Result<Option<AccountDek>, KeyStoreError> {
        let guard = self
            .entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match guard.get(account_key) {
            Some(bytes) => AccountDek::from_bytes(&bytes[..])
                .map(Some)
                .map_err(|_| KeyStoreError::Corrupt),
            None => Ok(None),
        }
    }

    fn delete_dek(&self, account_key: &str) -> Result<(), KeyStoreError> {
        let mut guard = self
            .entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.remove(account_key);
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn memory_key_store_roundtrips_and_derives_stable_ids() {
        let store = MemoryOnlyKeyStore::new();
        let id = account_keystore_id("HTTP://127.0.0.1:8787/", "user-1");
        assert_eq!(id, account_keystore_id("http://127.0.0.1:8787", "user-1"));
        assert_ne!(id, account_keystore_id("http://127.0.0.1:8787", "user-2"));

        let dek = AccountDek::generate().unwrap();
        assert!(store.load_dek(&id).unwrap().is_none());
        store.store_dek(&id, &dek).unwrap();
        let loaded = store.load_dek(&id).unwrap().unwrap();
        assert!(dek.ct_eq(&loaded));
        store.delete_dek(&id).unwrap();
        assert!(store.load_dek(&id).unwrap().is_none());
    }
}

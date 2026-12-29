//! Pure safe iOS/iPadOS Keychain bridge contract for per-account device encryption keys.
//!
//! Mirroring [`crate::ios_bookmarks`], an iOS host registers a Keychain-backed implementation
//! using `kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly` so keys never leave the device or
//! appear inside user-accessible document folders.

use std::sync::{Arc, OnceLock, RwLock};

/// Host callback contract for storing, loading, and deleting opaque secret key bytes in Keychain.
pub trait IosKeychainBridge: Send + Sync {
    fn store_key(&self, account_key: &str, secret_bytes: &[u8]) -> Result<(), String>;
    fn load_key(&self, account_key: &str) -> Result<Option<Vec<u8>>, String>;
    fn delete_key(&self, account_key: &str) -> Result<(), String>;
}

static IOS_KEYCHAIN_BRIDGE: OnceLock<RwLock<Option<Arc<dyn IosKeychainBridge>>>> = OnceLock::new();

fn bridge_slot() -> &'static RwLock<Option<Arc<dyn IosKeychainBridge>>> {
    IOS_KEYCHAIN_BRIDGE.get_or_init(|| RwLock::new(None))
}

/// Registers the host iOS/iPadOS Keychain bridge implementation for this process.
pub fn set_ios_keychain_bridge(bridge: Arc<dyn IosKeychainBridge>) {
    if let Ok(mut guard) = bridge_slot().write() {
        *guard = Some(bridge);
    }
}

/// Returns the currently registered iOS/iPadOS Keychain bridge, if any.
#[must_use]
pub fn ios_keychain_bridge() -> Option<Arc<dyn IosKeychainBridge>> {
    bridge_slot().read().ok().and_then(|g| g.clone())
}

/// Stores `secret_bytes` for `account_key` in the registered iOS Keychain bridge.
pub fn store_ios_keychain_secret(account_key: &str, secret_bytes: &[u8]) -> Result<(), String> {
    let key = account_key.trim();
    if key.is_empty() || secret_bytes.is_empty() {
        return Err("Keychain account identifier and secret bytes must not be empty.".to_string());
    }
    let Some(bridge) = ios_keychain_bridge() else {
        return Err("iOS Keychain bridge is unavailable in this build.".to_string());
    };
    bridge.store_key(key, secret_bytes)
}

/// Loads `account_key` from the registered iOS Keychain bridge (`Ok(None)` when absent).
pub fn load_ios_keychain_secret(account_key: &str) -> Result<Option<Vec<u8>>, String> {
    let key = account_key.trim();
    if key.is_empty() {
        return Err("Keychain account identifier must not be empty.".to_string());
    }
    let Some(bridge) = ios_keychain_bridge() else {
        return Err("iOS Keychain bridge is unavailable in this build.".to_string());
    };
    bridge.load_key(key)
}

/// Deletes `account_key` from the registered iOS Keychain bridge.
pub fn delete_ios_keychain_secret(account_key: &str) -> Result<(), String> {
    let key = account_key.trim();
    if key.is_empty() {
        return Ok(());
    }
    let Some(bridge) = ios_keychain_bridge() else {
        return Err("iOS Keychain bridge is unavailable in this build.".to_string());
    };
    bridge.delete_key(key)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::Mutex;

    #[derive(Default)]
    struct MockKeychain(Mutex<HashMap<String, Vec<u8>>>);

    impl IosKeychainBridge for MockKeychain {
        fn store_key(&self, account_key: &str, secret_bytes: &[u8]) -> Result<(), String> {
            self.0
                .lock()
                .unwrap()
                .insert(account_key.to_string(), secret_bytes.to_vec());
            Ok(())
        }

        fn load_key(&self, account_key: &str) -> Result<Option<Vec<u8>>, String> {
            Ok(self.0.lock().unwrap().get(account_key).cloned())
        }

        fn delete_key(&self, account_key: &str) -> Result<(), String> {
            self.0.lock().unwrap().remove(account_key);
            Ok(())
        }
    }

    #[test]
    fn mock_ios_keychain_bridge_roundtrips_and_validates_inputs() {
        let bridge = Arc::new(MockKeychain::default());
        assert!(bridge.store_key("acct-1", &[7u8; 32]).is_ok());
        assert_eq!(bridge.load_key("acct-1").unwrap(), Some(vec![7u8; 32]));
        assert_eq!(bridge.load_key("missing").unwrap(), None);
        assert!(bridge.delete_key("acct-1").is_ok());
        assert_eq!(bridge.load_key("acct-1").unwrap(), None);

        assert!(store_ios_keychain_secret("", &[1u8; 32]).is_err());
        assert!(store_ios_keychain_secret("acct-1", &[]).is_err());
        assert!(load_ios_keychain_secret("   ").is_err());
    }
}

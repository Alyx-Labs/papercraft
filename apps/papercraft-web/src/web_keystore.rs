//! Isolated Web Crypto API key storage keeping wrapped account DEKs out of `localStorage`.
//! A non-extractable AES-GCM `CryptoKey` lives in its own IndexedDB database (`papercraft_e2ee_keys`)
//! and wraps per-account DEKs before persisting ciphertext records; if Web Crypto or IndexedDB is
//! unavailable (e.g. strict private browsing), callers fall back cleanly to session memory only.

use js_sys::{Array, Object, Reflect, Uint8Array};
use papercraft_sync::{AccountDek, E2EE_KEY_LEN};
use wasm_bindgen::JsCast;
use wasm_bindgen::JsValue;
use wasm_bindgen::closure::Closure;
use wasm_bindgen_futures::JsFuture;

const KEYS_DB_NAME: &str = "papercraft_e2ee_keys";
const KEYS_DB_VERSION: u32 = 1;
const STORE_MASTER: &str = "master_key";
const STORE_WRAPPED: &str = "wrapped_deks";
const MASTER_KEY_ID: &str = "device_wrap_v1";

fn subtle_crypto() -> Result<web_sys::SubtleCrypto, String> {
    let window = web_sys::window().ok_or_else(|| "Browser window unavailable.".to_string())?;
    let crypto = window
        .crypto()
        .map_err(|_| "Web Crypto API unavailable.".to_string())?;
    Ok(crypto.subtle())
}

fn fill_iv(dest: &mut [u8; 12]) -> Result<(), String> {
    let window = web_sys::window().ok_or_else(|| "Browser window unavailable.".to_string())?;
    let crypto = window
        .crypto()
        .map_err(|_| "Web Crypto API unavailable.".to_string())?;
    crypto
        .get_random_values_with_u8_array(dest)
        .map(|_| ())
        .map_err(|_| "Could not generate Web Crypto IV.".to_string())
}

fn open_keys_db() -> Result<js_sys::Promise, String> {
    let window = web_sys::window().ok_or_else(|| "Browser window unavailable.".to_string())?;
    let idb_factory = window
        .indexed_db()
        .map_err(|_| "IndexedDB unavailable.".to_string())?
        .ok_or_else(|| "IndexedDB unsupported.".to_string())?;

    let req = idb_factory
        .open_with_u32(KEYS_DB_NAME, KEYS_DB_VERSION)
        .map_err(|e| format!("Failed opening keystore IDB: {e:?}"))?;
    let req_for_upgrade = req.clone();
    let on_upgrade = Closure::once(move |_evt: web_sys::Event| {
        if let Ok(result) = req_for_upgrade.result()
            && let Ok(db) = result.dyn_into::<web_sys::IdbDatabase>()
        {
            let names = db.object_store_names();
            if !names.contains(STORE_MASTER) {
                let _ = db.create_object_store(STORE_MASTER);
            }
            if !names.contains(STORE_WRAPPED) {
                let _ = db.create_object_store(STORE_WRAPPED);
            }
        }
    });
    req.set_onupgradeneeded(Some(on_upgrade.as_ref().unchecked_ref()));

    let on_upgrade_slot = std::rc::Rc::new(std::cell::RefCell::new(Some(on_upgrade)));
    Ok(js_sys::Promise::new(&mut move |resolve, reject| {
        let req_ok = req.clone();
        let req_err = req.clone();
        let reject_ok = reject.clone();
        let upgrade_slot_ok = std::rc::Rc::clone(&on_upgrade_slot);
        let on_ok = Closure::once(move |_evt: web_sys::Event| {
            drop(upgrade_slot_ok.borrow_mut().take());
            match req_ok.result() {
                Ok(val) => {
                    let _ = resolve.call1(&JsValue::NULL, &val);
                }
                Err(e) => {
                    let _ = reject_ok.call1(&JsValue::NULL, &e);
                }
            }
        });
        let on_err = Closure::once(move |_evt: web_sys::Event| {
            let err = req_err
                .error()
                .ok()
                .flatten()
                .map_or_else(|| JsValue::from_str("IDB open failed"), Into::into);
            let _ = reject.call1(&JsValue::NULL, &err);
        });
        req.set_onsuccess(Some(on_ok.as_ref().unchecked_ref()));
        req.set_onerror(Some(on_err.as_ref().unchecked_ref()));
        let _ = on_ok.into_js_value();
        let _ = on_err.into_js_value();
    }))
}

async fn idb_get(
    db: &web_sys::IdbDatabase,
    store_name: &str,
    key: &str,
) -> Result<JsValue, String> {
    let tx = db
        .transaction_with_str(store_name)
        .map_err(|e| format!("IDB tx failed: {e:?}"))?;
    let store = tx
        .object_store(store_name)
        .map_err(|e| format!("IDB store failed: {e:?}"))?;
    let req = store
        .get(&JsValue::from_str(key))
        .map_err(|e| format!("IDB get failed: {e:?}"))?;
    let promise = js_sys::Promise::new(&mut |resolve, reject| {
        let req_ok = req.clone();
        let reject_ok = reject.clone();
        let on_ok = Closure::once(move |_evt: web_sys::Event| match req_ok.result() {
            Ok(v) => {
                let _ = resolve.call1(&JsValue::NULL, &v);
            }
            Err(e) => {
                let _ = reject_ok.call1(&JsValue::NULL, &e);
            }
        });
        let on_err = Closure::once(move |_evt: web_sys::Event| {
            let _ = reject.call1(&JsValue::NULL, &JsValue::from_str("IDB get error"));
        });
        req.set_onsuccess(Some(on_ok.as_ref().unchecked_ref()));
        req.set_onerror(Some(on_err.as_ref().unchecked_ref()));
        let _ = on_ok.into_js_value();
        let _ = on_err.into_js_value();
    });
    JsFuture::from(promise)
        .await
        .map_err(|e| format!("IDB get rejected: {e:?}"))
}

async fn idb_put(
    db: &web_sys::IdbDatabase,
    store_name: &str,
    key: &str,
    value: &JsValue,
) -> Result<(), String> {
    let tx = db
        .transaction_with_str_and_mode(store_name, web_sys::IdbTransactionMode::Readwrite)
        .map_err(|e| format!("IDB rw tx failed: {e:?}"))?;
    let store = tx
        .object_store(store_name)
        .map_err(|e| format!("IDB store failed: {e:?}"))?;
    let req = store
        .put_with_key(value, &JsValue::from_str(key))
        .map_err(|e| format!("IDB put failed: {e:?}"))?;
    let promise = js_sys::Promise::new(&mut |resolve, reject| {
        let on_ok = Closure::once(move |_evt: web_sys::Event| {
            let _ = resolve.call0(&JsValue::NULL);
        });
        let on_err = Closure::once(move |_evt: web_sys::Event| {
            let _ = reject.call1(&JsValue::NULL, &JsValue::from_str("IDB put error"));
        });
        req.set_onsuccess(Some(on_ok.as_ref().unchecked_ref()));
        req.set_onerror(Some(on_err.as_ref().unchecked_ref()));
        let _ = on_ok.into_js_value();
        let _ = on_err.into_js_value();
    });
    JsFuture::from(promise)
        .await
        .map_err(|e| format!("IDB put rejected: {e:?}"))?;
    Ok(())
}

async fn idb_delete(db: &web_sys::IdbDatabase, store_name: &str, key: &str) -> Result<(), String> {
    let tx = db
        .transaction_with_str_and_mode(store_name, web_sys::IdbTransactionMode::Readwrite)
        .map_err(|e| format!("IDB rw tx failed: {e:?}"))?;
    let store = tx
        .object_store(store_name)
        .map_err(|e| format!("IDB store failed: {e:?}"))?;
    let req = store
        .delete(&JsValue::from_str(key))
        .map_err(|e| format!("IDB delete failed: {e:?}"))?;
    let promise = js_sys::Promise::new(&mut |resolve, reject| {
        let on_ok = Closure::once(move |_evt: web_sys::Event| {
            let _ = resolve.call0(&JsValue::NULL);
        });
        let on_err = Closure::once(move |_evt: web_sys::Event| {
            let _ = reject.call1(&JsValue::NULL, &JsValue::from_str("IDB delete error"));
        });
        req.set_onsuccess(Some(on_ok.as_ref().unchecked_ref()));
        req.set_onerror(Some(on_err.as_ref().unchecked_ref()));
        let _ = on_ok.into_js_value();
        let _ = on_err.into_js_value();
    });
    JsFuture::from(promise)
        .await
        .map_err(|e| format!("IDB delete rejected: {e:?}"))?;
    Ok(())
}

fn aes_gcm_keygen_params() -> Result<Object, String> {
    let obj = Object::new();
    Reflect::set(
        &obj,
        &JsValue::from_str("name"),
        &JsValue::from_str("AES-GCM"),
    )
    .map_err(|_| "Could not set algorithm name.".to_string())?;
    Reflect::set(
        &obj,
        &JsValue::from_str("length"),
        &JsValue::from_f64(256.0),
    )
    .map_err(|_| "Could not set key length.".to_string())?;
    Ok(obj)
}

fn aes_gcm_cipher_params(iv: &[u8]) -> Result<Object, String> {
    let obj = Object::new();
    Reflect::set(
        &obj,
        &JsValue::from_str("name"),
        &JsValue::from_str("AES-GCM"),
    )
    .map_err(|_| "Could not set algorithm name.".to_string())?;
    let iv_arr = Uint8Array::from(iv);
    Reflect::set(&obj, &JsValue::from_str("iv"), &iv_arr.into())
        .map_err(|_| "Could not set IV.".to_string())?;
    Ok(obj)
}

async fn get_or_create_master_key(db: &web_sys::IdbDatabase) -> Result<web_sys::CryptoKey, String> {
    let existing = idb_get(db, STORE_MASTER, MASTER_KEY_ID).await?;
    if !existing.is_undefined() && !existing.is_null() {
        return existing
            .dyn_into::<web_sys::CryptoKey>()
            .map_err(|_| "Stored device key is not a CryptoKey.".to_string());
    }
    let subtle = subtle_crypto()?;
    let usages = Array::new();
    usages.push(&JsValue::from_str("encrypt"));
    usages.push(&JsValue::from_str("decrypt"));
    let params = aes_gcm_keygen_params()?;
    // Non-extractable (`false`): JS and extensions cannot read the wrapping key bytes.
    let key_promise = subtle
        .generate_key_with_object(&params, false, &usages)
        .map_err(|e| format!("Web Crypto generateKey failed: {e:?}"))?;
    let key_val = JsFuture::from(key_promise)
        .await
        .map_err(|e| format!("Web Crypto generateKey rejected: {e:?}"))?;
    let key: web_sys::CryptoKey = key_val
        .dyn_into()
        .map_err(|_| "Generated value was not a CryptoKey.".to_string())?;
    idb_put(db, STORE_MASTER, MASTER_KEY_ID, &key).await?;
    Ok(key)
}

/// Wraps and stores an account DEK in `papercraft_e2ee_keys` using a non-extractable Web Crypto key.
pub async fn store_wrapped_dek(account_key: &str, dek: &AccountDek) -> Result<(), String> {
    let db_val = JsFuture::from(open_keys_db()?)
        .await
        .map_err(|e| format!("IDB open rejected: {e:?}"))?;
    let db: web_sys::IdbDatabase = db_val
        .dyn_into()
        .map_err(|_| "Invalid IDB database object.".to_string())?;
    let master = get_or_create_master_key(&db).await?;
    let subtle = subtle_crypto()?;
    let mut iv = [0u8; 12];
    fill_iv(&mut iv)?;
    let params = aes_gcm_cipher_params(&iv)?;
    let plain = Uint8Array::from(dek.as_bytes().as_slice());
    let ct_promise = subtle
        .encrypt_with_object_and_buffer_source(&params, &master, &plain)
        .map_err(|e| format!("Web Crypto encrypt failed: {e:?}"))?;
    let ct_buf = JsFuture::from(ct_promise)
        .await
        .map_err(|e| format!("Web Crypto encrypt rejected: {e:?}"))?;
    let ct_arr = Uint8Array::new(&ct_buf);
    let mut combined = Vec::with_capacity(12 + ct_arr.length() as usize);
    combined.extend_from_slice(&iv);
    combined.extend_from_slice(&ct_arr.to_vec());
    let stored = Uint8Array::from(combined.as_slice());
    idb_put(&db, STORE_WRAPPED, account_key, &stored).await?;
    db.close();
    Ok(())
}

/// Loads and unwraps a previously stored account DEK (`Ok(None)` if absent).
pub async fn load_wrapped_dek(account_key: &str) -> Result<Option<AccountDek>, String> {
    let db_val = JsFuture::from(open_keys_db()?)
        .await
        .map_err(|e| format!("IDB open rejected: {e:?}"))?;
    let db: web_sys::IdbDatabase = db_val
        .dyn_into()
        .map_err(|_| "Invalid IDB database object.".to_string())?;
    let raw_val = idb_get(&db, STORE_WRAPPED, account_key).await?;
    if raw_val.is_undefined() || raw_val.is_null() {
        db.close();
        return Ok(None);
    }
    let bytes = Uint8Array::new(&raw_val).to_vec();
    if bytes.len() <= 12 + E2EE_KEY_LEN {
        db.close();
        return Err("Stored wrapped key length is invalid.".to_string());
    }
    let master = get_or_create_master_key(&db).await?;
    let subtle = subtle_crypto()?;
    let params = aes_gcm_cipher_params(&bytes[..12])?;
    let ct = Uint8Array::from(&bytes[12..]);
    let pt_promise = subtle
        .decrypt_with_object_and_buffer_source(&params, &master, &ct)
        .map_err(|e| format!("Web Crypto decrypt failed: {e:?}"))?;
    let pt_buf = JsFuture::from(pt_promise)
        .await
        .map_err(|e| format!("Web Crypto decrypt rejected: {e:?}"))?;
    let pt = Uint8Array::new(&pt_buf).to_vec();
    db.close();
    AccountDek::from_bytes(&pt)
        .map(Some)
        .map_err(|_| "Unwrapped key length is invalid.".to_string())
}

/// Deletes any wrapped DEK stored for `account_key` without touching notebook data.
pub async fn delete_wrapped_dek(account_key: &str) -> Result<(), String> {
    let db_val = JsFuture::from(open_keys_db()?)
        .await
        .map_err(|e| format!("IDB open rejected: {e:?}"))?;
    let db: web_sys::IdbDatabase = db_val
        .dyn_into()
        .map_err(|_| "Invalid IDB database object.".to_string())?;
    let _ = idb_delete(&db, STORE_WRAPPED, account_key).await;
    db.close();
    Ok(())
}

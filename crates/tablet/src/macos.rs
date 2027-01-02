//! macOS native PDF printing via `PDFKit` (`PDFDocument`) and AppKit (`NSPrintOperation`).

#![allow(unsafe_code)]

use std::ffi::{CStr, c_char, c_void};

#[cfg(target_arch = "aarch64")]
type ObjcBool = bool;
#[cfg(not(target_arch = "aarch64"))]
type ObjcBool = i8;

#[cfg(target_arch = "aarch64")]
const OBJC_YES: ObjcBool = true;
#[cfg(not(target_arch = "aarch64"))]
const OBJC_YES: ObjcBool = 1;

#[cfg(target_arch = "aarch64")]
const OBJC_NO: ObjcBool = false;
#[cfg(not(target_arch = "aarch64"))]
const OBJC_NO: ObjcBool = 0;

const NS_UTF8_STRING_ENCODING: usize = 4;
const PDF_PRINT_PAGE_SCALE_DOWN_TO_FIT: isize = 1;

#[link(name = "objc")]
unsafe extern "C" {
    fn objc_getClass(name: *const c_char) -> *mut c_void;
    fn sel_registerName(name: *const c_char) -> *mut c_void;
    fn objc_autoreleasePoolPush() -> *mut c_void;
    fn objc_autoreleasePoolPop(pool: *mut c_void);
    fn objc_msgSend();
}

#[link(name = "Foundation", kind = "framework")]
unsafe extern "C" {}

#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {}

#[link(name = "PDFKit", kind = "framework")]
unsafe extern "C" {}

struct AutoreleasePool {
    token: *mut c_void,
}

impl AutoreleasePool {
    fn new() -> Self {
        // SAFETY: Pushes an Objective-C autorelease pool for temporary Foundation/AppKit objects on this thread.
        let token = unsafe { objc_autoreleasePoolPush() };
        Self { token }
    }
}

impl Drop for AutoreleasePool {
    fn drop(&mut self) {
        if !self.token.is_null() {
            // SAFETY: Matches the matching `objc_autoreleasePoolPush` token pushed above.
            unsafe {
                objc_autoreleasePoolPop(self.token);
            }
            self.token = std::ptr::null_mut();
        }
    }
}

struct OwnedObjcObject {
    ptr: *mut c_void,
}

impl OwnedObjcObject {
    fn new(ptr: *mut c_void) -> Option<Self> {
        (!ptr.is_null()).then_some(Self { ptr })
    }
}

impl Drop for OwnedObjcObject {
    fn drop(&mut self) {
        if !self.ptr.is_null() {
            // SAFETY: Sends `-release` to an owned Objective-C object created via `alloc`/`init*` or `copy`.
            unsafe {
                msg_send_void(self.ptr, sel(c"release"));
            }
            self.ptr = std::ptr::null_mut();
        }
    }
}

unsafe fn cls(name: &CStr) -> Result<*mut c_void, String> {
    // SAFETY: Caller guarantees `name` is a NUL-terminated Objective-C class name.
    let ptr = unsafe { objc_getClass(name.as_ptr()) };
    if ptr.is_null() {
        Err(format!(
            "macOS Objective-C class `{}` is unavailable.",
            name.to_string_lossy()
        ))
    } else {
        Ok(ptr)
    }
}

unsafe fn sel(name: &CStr) -> *mut c_void {
    // SAFETY: Caller passes a valid NUL-terminated Objective-C selector C-string.
    unsafe { sel_registerName(name.as_ptr()) }
}

unsafe fn msg_send_void(target: *mut c_void, selector: *mut c_void) {
    type FnTy = unsafe extern "C" fn(*mut c_void, *mut c_void);
    // SAFETY: Reinterprets non-variadic `objc_msgSend` for `void (*)(id, SEL)`.
    let f = unsafe { std::mem::transmute::<unsafe extern "C" fn(), FnTy>(objc_msgSend) };
    // SAFETY: Caller ensures `target` and `selector` match Objective-C method signature.
    unsafe { f(target, selector) };
}

unsafe fn msg_send_ptr(target: *mut c_void, selector: *mut c_void) -> *mut c_void {
    type FnTy = unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void;
    // SAFETY: Reinterprets non-variadic `objc_msgSend` for `id (*)(id, SEL)`.
    let f = unsafe { std::mem::transmute::<unsafe extern "C" fn(), FnTy>(objc_msgSend) };
    // SAFETY: Caller ensures `target` and `selector` match Objective-C method signature.
    unsafe { f(target, selector) }
}

unsafe fn msg_send_ptr_arg(
    target: *mut c_void,
    selector: *mut c_void,
    arg: *mut c_void,
) -> *mut c_void {
    type FnTy = unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> *mut c_void;
    // SAFETY: Reinterprets non-variadic `objc_msgSend` for `id (*)(id, SEL, id)`.
    let f = unsafe { std::mem::transmute::<unsafe extern "C" fn(), FnTy>(objc_msgSend) };
    // SAFETY: Caller ensures `target`, `selector`, and `arg` match Objective-C method signature.
    unsafe { f(target, selector, arg) }
}

unsafe fn msg_send_void_ptr(target: *mut c_void, selector: *mut c_void, arg: *mut c_void) {
    type FnTy = unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void);
    // SAFETY: Reinterprets non-variadic `objc_msgSend` for `void (*)(id, SEL, id)`.
    let f = unsafe { std::mem::transmute::<unsafe extern "C" fn(), FnTy>(objc_msgSend) };
    // SAFETY: Caller ensures `target`, `selector`, and `arg` match Objective-C method signature.
    unsafe { f(target, selector, arg) };
}

unsafe fn msg_send_void_f64(target: *mut c_void, selector: *mut c_void, arg: f64) {
    type FnTy = unsafe extern "C" fn(*mut c_void, *mut c_void, f64);
    // SAFETY: Reinterprets non-variadic `objc_msgSend` for `void (*)(id, SEL, CGFloat)`.
    let f = unsafe { std::mem::transmute::<unsafe extern "C" fn(), FnTy>(objc_msgSend) };
    // SAFETY: Caller ensures `target` and `selector` match Objective-C method signature.
    unsafe { f(target, selector, arg) };
}

unsafe fn msg_send_void_bool(target: *mut c_void, selector: *mut c_void, arg: ObjcBool) {
    type FnTy = unsafe extern "C" fn(*mut c_void, *mut c_void, ObjcBool);
    // SAFETY: Reinterprets non-variadic `objc_msgSend` for `void (*)(id, SEL, BOOL)`.
    let f = unsafe { std::mem::transmute::<unsafe extern "C" fn(), FnTy>(objc_msgSend) };
    // SAFETY: Caller ensures `target` and `selector` match Objective-C method signature.
    unsafe { f(target, selector, arg) };
}

unsafe fn msg_send_bool(target: *mut c_void, selector: *mut c_void) -> ObjcBool {
    type FnTy = unsafe extern "C" fn(*mut c_void, *mut c_void) -> ObjcBool;
    // SAFETY: Reinterprets non-variadic `objc_msgSend` for `BOOL (*)(id, SEL)`.
    let f = unsafe { std::mem::transmute::<unsafe extern "C" fn(), FnTy>(objc_msgSend) };
    // SAFETY: Caller ensures `target` and `selector` match Objective-C method signature.
    unsafe { f(target, selector) }
}

unsafe fn create_ns_string(text: &str) -> Option<OwnedObjcObject> {
    type InitStrFn =
        unsafe extern "C" fn(*mut c_void, *mut c_void, *const c_void, usize, usize) -> *mut c_void;
    // SAFETY: Sends `+alloc` and `-initWithBytes:length:encoding:` to `NSString` with valid UTF-8 slice bounds.
    unsafe {
        let ns_str_cls = cls(c"NSString").ok()?;
        let allocated = msg_send_ptr(ns_str_cls, sel(c"alloc"));
        if allocated.is_null() {
            return None;
        }
        let init_fn = std::mem::transmute::<unsafe extern "C" fn(), InitStrFn>(objc_msgSend);
        let bytes = text.as_bytes();
        let obj = init_fn(
            allocated,
            sel(c"initWithBytes:length:encoding:"),
            bytes.as_ptr().cast::<c_void>(),
            bytes.len(),
            NS_UTF8_STRING_ENCODING,
        );
        OwnedObjcObject::new(obj)
    }
}

unsafe fn create_pdf_document(pdf_bytes: &[u8]) -> Result<OwnedObjcObject, String> {
    type DataWithBytesFn =
        unsafe extern "C" fn(*mut c_void, *mut c_void, *const c_void, usize) -> *mut c_void;
    // SAFETY: Wraps `pdf_bytes` in autoreleased `NSData` and constructs an owned `PDFDocument`.
    unsafe {
        let ns_data_cls = cls(c"NSData")?;
        let data_with_bytes =
            std::mem::transmute::<unsafe extern "C" fn(), DataWithBytesFn>(objc_msgSend);
        let ns_data = data_with_bytes(
            ns_data_cls,
            sel(c"dataWithBytes:length:"),
            pdf_bytes.as_ptr().cast::<c_void>(),
            pdf_bytes.len(),
        );
        if ns_data.is_null() {
            return Err("Failed wrapping PDF data for macOS Print sheet.".to_string());
        }

        let pdf_doc_cls = cls(c"PDFDocument")?;
        let pdf_alloc = msg_send_ptr(pdf_doc_cls, sel(c"alloc"));
        if pdf_alloc.is_null() {
            return Err("Failed allocating PDFDocument for printing.".to_string());
        }
        let pdf_raw = msg_send_ptr_arg(pdf_alloc, sel(c"initWithData:"), ns_data);
        OwnedObjcObject::new(pdf_raw)
            .ok_or_else(|| "PDFKit could not load the generated PDF pages.".to_string())
    }
}

unsafe fn create_configured_print_info() -> Result<OwnedObjcObject, String> {
    // SAFETY: Copies `[NSPrintInfo sharedPrintInfo]` and configures fit margins and centering.
    unsafe {
        let print_info_cls = cls(c"NSPrintInfo")?;
        let shared_info = msg_send_ptr(print_info_cls, sel(c"sharedPrintInfo"));
        if shared_info.is_null() {
            return Err("macOS NSPrintInfo is unavailable.".to_string());
        }
        let print_info = OwnedObjcObject::new(msg_send_ptr(shared_info, sel(c"copy")))
            .ok_or_else(|| "Failed copying macOS NSPrintInfo.".to_string())?;

        for selector in [
            sel(c"setTopMargin:"),
            sel(c"setBottomMargin:"),
            sel(c"setLeftMargin:"),
            sel(c"setRightMargin:"),
        ] {
            msg_send_void_f64(print_info.ptr, selector, 0.0_f64);
        }
        msg_send_void_bool(print_info.ptr, sel(c"setHorizontallyCentered:"), OBJC_YES);
        msg_send_void_bool(print_info.ptr, sel(c"setVerticallyCentered:"), OBJC_YES);
        Ok(print_info)
    }
}

/// Presents the native macOS Print sheet for `pdf_bytes` using `PDFKit` + `NSPrintOperation`.
///
/// Must be called on the macOS AppKit main thread. Returns `Ok(true)` if the user printed
/// and `Ok(false)` if the user cancelled the native Print sheet.
pub fn print_pdf_with_native_dialog(job_title: &str, pdf_bytes: &[u8]) -> Result<bool, String> {
    type PrintOpFn =
        unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void, isize, ObjcBool) -> *mut c_void;

    if pdf_bytes.is_empty() {
        return Err("No printable PDF content was generated.".to_string());
    }
    let _pool = AutoreleasePool::new();
    let clean_title = crate::win_print::sanitize_print_job_name(job_title);

    // SAFETY: Executes AppKit / PDFKit calls on the main thread inside a valid autorelease pool.
    unsafe {
        let pdf_doc = create_pdf_document(pdf_bytes)?;
        let print_info = create_configured_print_info()?;
        let print_op_fn = std::mem::transmute::<unsafe extern "C" fn(), PrintOpFn>(objc_msgSend);
        let print_op = print_op_fn(
            pdf_doc.ptr,
            sel(c"printOperationForPrintInfo:scalingMode:autoRotate:"),
            print_info.ptr,
            PDF_PRINT_PAGE_SCALE_DOWN_TO_FIT,
            OBJC_YES,
        );
        if print_op.is_null() {
            return Err("macOS could not prepare an NSPrintOperation for these pages.".to_string());
        }

        let _title_guard = create_ns_string(&clean_title);
        if let Some(ref title_ns) = _title_guard {
            msg_send_void_ptr(print_op, sel(c"setJobTitle:"), title_ns.ptr);
        }
        msg_send_void_bool(print_op, sel(c"setShowsPrintPanel:"), OBJC_YES);
        msg_send_void_bool(print_op, sel(c"setShowsProgressPanel:"), OBJC_YES);

        let ok = msg_send_bool(print_op, sel(c"runOperation"));
        Ok(ok != OBJC_NO)
    }
}

/// Queries available free disk space in bytes for the volume containing `path` (or its longest
/// existing ancestor) via Foundation `NSFileManager`.
#[must_use]
pub fn available_disk_space_bytes(path: &std::path::Path) -> Option<u64> {
    type AttrsFn = unsafe extern "C" fn(
        *mut c_void,
        *mut c_void,
        *mut c_void,
        *mut *mut c_void,
    ) -> *mut c_void;
    type ObjForKeyFn = unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> *mut c_void;
    type U64Fn = unsafe extern "C" fn(*mut c_void, *mut c_void) -> u64;

    let probe = if path.exists() {
        path.to_path_buf()
    } else {
        path.ancestors()
            .find(|anc| !anc.as_os_str().is_empty() && anc.exists())?
            .to_path_buf()
    };
    let path_str = probe.to_str()?;
    let _pool = AutoreleasePool::new();
    // SAFETY: Queries `[NSFileManager defaultManager] attributesOfFileSystemForPath:error:`
    // inside an active autorelease pool and extracts `NSFileSystemFreeSize` as `u64`.
    unsafe {
        let fm_cls = cls(c"NSFileManager").ok()?;
        let fm = msg_send_ptr(fm_cls, sel(c"defaultManager"));
        if fm.is_null() {
            return None;
        }
        let ns_path = create_ns_string(path_str)?;
        let mut err_ptr: *mut c_void = std::ptr::null_mut();
        let attrs_fn = std::mem::transmute::<unsafe extern "C" fn(), AttrsFn>(objc_msgSend);
        let attrs = attrs_fn(
            fm,
            sel(c"attributesOfFileSystemForPath:error:"),
            ns_path.ptr,
            &mut err_ptr,
        );
        if attrs.is_null() {
            return None;
        }
        let key = create_ns_string("NSFileSystemFreeSize")?;
        let obj_for_key = std::mem::transmute::<unsafe extern "C" fn(), ObjForKeyFn>(objc_msgSend);
        let num = obj_for_key(attrs, sel(c"objectForKey:"), key.ptr);
        if num.is_null() {
            return None;
        }
        let u64_fn = std::mem::transmute::<unsafe extern "C" fn(), U64Fn>(objc_msgSend);
        Some(u64_fn(num, sel(c"unsignedLongLongValue")))
    }
}

#[link(name = "Security", kind = "framework")]
unsafe extern "C" {
    static kSecClass: *const c_void;
    static kSecClassGenericPassword: *const c_void;
    static kSecAttrService: *const c_void;
    static kSecAttrAccount: *const c_void;
    static kSecValueData: *const c_void;
    static kSecReturnData: *const c_void;
    static kSecMatchLimit: *const c_void;
    static kSecMatchLimitOne: *const c_void;
    static kSecAttrAccessible: *const c_void;
    static kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly: *const c_void;
    fn SecItemAdd(attributes: *const c_void, result: *mut *const c_void) -> i32;
    fn SecItemCopyMatching(query: *const c_void, result: *mut *const c_void) -> i32;
    fn SecItemUpdate(query: *const c_void, attributes_to_update: *const c_void) -> i32;
    fn SecItemDelete(query: *const c_void) -> i32;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFAllocatorDefault: *const c_void;
    static kCFBooleanTrue: *const c_void;
    static kCFTypeDictionaryKeyCallBacks: c_void;
    static kCFTypeDictionaryValueCallBacks: c_void;
    fn CFDictionaryCreateMutable(
        allocator: *const c_void,
        capacity: isize,
        key_callbacks: *const c_void,
        value_callbacks: *const c_void,
    ) -> *mut c_void;
    fn CFDictionarySetValue(dict: *mut c_void, key: *const c_void, value: *const c_void);
    fn CFStringCreateWithBytes(
        alloc: *const c_void,
        bytes: *const u8,
        num_bytes: isize,
        encoding: u32,
        is_external_representation: u8,
    ) -> *const c_void;
    fn CFDataCreate(alloc: *const c_void, bytes: *const u8, length: isize) -> *const c_void;
    fn CFDataGetBytePtr(the_data: *const c_void) -> *const u8;
    fn CFDataGetLength(the_data: *const c_void) -> isize;
    fn CFRelease(cf: *const c_void);
}

const ERR_SEC_SUCCESS: i32 = 0;
const ERR_SEC_ITEM_NOT_FOUND: i32 = -25300;
const ERR_SEC_DUPLICATE_ITEM: i32 = -25299;
const KCF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;
const MAX_KEYCHAIN_SECRET_BYTES: usize = 2560;

struct OwnedCf(*const c_void);

impl Drop for OwnedCf {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: Releases a CoreFoundation object returned with a +1 retain count.
            unsafe { CFRelease(self.0) };
            self.0 = std::ptr::null();
        }
    }
}

fn cf_utf8(s: &str) -> Option<OwnedCf> {
    // SAFETY: Creates an immutable CFString from valid UTF-8 bytes copied immediately by CoreFoundation.
    let ptr = unsafe {
        CFStringCreateWithBytes(
            kCFAllocatorDefault,
            s.as_ptr(),
            s.len() as isize,
            KCF_STRING_ENCODING_UTF8,
            0,
        )
    };
    (!ptr.is_null()).then_some(OwnedCf(ptr))
}

fn cf_data(bytes: &[u8]) -> Option<OwnedCf> {
    // SAFETY: Creates an immutable CFData copying `bytes`.
    let ptr = unsafe { CFDataCreate(kCFAllocatorDefault, bytes.as_ptr(), bytes.len() as isize) };
    (!ptr.is_null()).then_some(OwnedCf(ptr))
}

fn keychain_base_query(service: &str, account: &str) -> Option<(OwnedCf, OwnedCf, OwnedCf)> {
    let cf_service = cf_utf8(service)?;
    let cf_account = cf_utf8(account)?;
    // SAFETY: Creates a mutable CoreFoundation dictionary using standard type callbacks.
    let dict = unsafe {
        CFDictionaryCreateMutable(
            kCFAllocatorDefault,
            0,
            &kCFTypeDictionaryKeyCallBacks,
            &kCFTypeDictionaryValueCallBacks,
        )
    };
    if dict.is_null() {
        return None;
    }
    // SAFETY: All keys and values are valid CoreFoundation objects retained by `dict`.
    unsafe {
        CFDictionarySetValue(dict, kSecClass, kSecClassGenericPassword);
        CFDictionarySetValue(dict, kSecAttrService, cf_service.0);
        CFDictionarySetValue(dict, kSecAttrAccount, cf_account.0);
    }
    Some((OwnedCf(dict), cf_service, cf_account))
}

/// Stores or updates a device encryption key blob in macOS Keychain Services (this device only).
pub fn keychain_store_secret(service: &str, account: &str, secret: &[u8]) -> Result<(), String> {
    let acct = account.trim();
    if acct.is_empty() || secret.is_empty() || secret.len() > MAX_KEYCHAIN_SECRET_BYTES {
        return Err("Keychain account or secret length is invalid.".to_string());
    }
    let (query, _s, _a) = keychain_base_query(service, acct)
        .ok_or_else(|| "Failed to construct macOS Keychain query.".to_string())?;
    let data =
        cf_data(secret).ok_or_else(|| "Failed to allocate Keychain secret data.".to_string())?;
    // SAFETY: Adds `kSecValueData` and `kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly` to `query`.
    let status = unsafe {
        let dict = query.0 as *mut c_void;
        CFDictionarySetValue(dict, kSecValueData, data.0);
        CFDictionarySetValue(
            dict,
            kSecAttrAccessible,
            kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly,
        );
        SecItemAdd(query.0, std::ptr::null_mut())
    };
    if status == ERR_SEC_SUCCESS {
        return Ok(());
    }
    if status == ERR_SEC_DUPLICATE_ITEM {
        let (update_query, _s2, _a2) = keychain_base_query(service, acct)
            .ok_or_else(|| "Failed to construct macOS Keychain update query.".to_string())?;
        // SAFETY: Builds an update dictionary containing `kSecValueData` and updates the existing item.
        let update_status = unsafe {
            let upd = CFDictionaryCreateMutable(
                kCFAllocatorDefault,
                0,
                &kCFTypeDictionaryKeyCallBacks,
                &kCFTypeDictionaryValueCallBacks,
            );
            if upd.is_null() {
                return Err("Failed to allocate macOS Keychain update dictionary.".to_string());
            }
            let upd_guard = OwnedCf(upd);
            CFDictionarySetValue(upd, kSecValueData, data.0);
            CFDictionarySetValue(
                upd,
                kSecAttrAccessible,
                kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly,
            );
            SecItemUpdate(update_query.0, upd_guard.0)
        };
        if update_status == ERR_SEC_SUCCESS {
            return Ok(());
        }
        return Err(format!(
            "macOS Keychain update failed (OSStatus {update_status})."
        ));
    }
    Err(format!("macOS Keychain store failed (OSStatus {status})."))
}

/// Reads a device encryption key blob from macOS Keychain Services (`Ok(None)` if absent).
pub fn keychain_load_secret(service: &str, account: &str) -> Result<Option<Vec<u8>>, String> {
    let acct = account.trim();
    if acct.is_empty() {
        return Err("Keychain account must not be empty.".to_string());
    }
    let (query, _s, _a) = keychain_base_query(service, acct)
        .ok_or_else(|| "Failed to construct macOS Keychain query.".to_string())?;
    let mut result: *const c_void = std::ptr::null();
    // SAFETY: Queries a single matching item and receives a +1 retained `CFDataRef` on success.
    let status = unsafe {
        let dict = query.0 as *mut c_void;
        CFDictionarySetValue(dict, kSecReturnData, kCFBooleanTrue);
        CFDictionarySetValue(dict, kSecMatchLimit, kSecMatchLimitOne);
        SecItemCopyMatching(query.0, &mut result)
    };
    if status == ERR_SEC_ITEM_NOT_FOUND {
        return Ok(None);
    }
    if status != ERR_SEC_SUCCESS {
        return Err(format!("macOS Keychain load failed (OSStatus {status})."));
    }
    if result.is_null() {
        return Ok(None);
    }
    let cf_guard = OwnedCf(result);
    // SAFETY: `cf_guard.0` is a valid `CFDataRef` returned by `SecItemCopyMatching` when `kSecReturnData` is true.
    let bytes = unsafe {
        let len = CFDataGetLength(cf_guard.0);
        if len <= 0 || len as usize > MAX_KEYCHAIN_SECRET_BYTES {
            return Ok(None);
        }
        let ptr = CFDataGetBytePtr(cf_guard.0);
        if ptr.is_null() {
            return Ok(None);
        }
        std::slice::from_raw_parts(ptr, len as usize).to_vec()
    };
    Ok(Some(bytes))
}

/// Deletes a device encryption key blob from macOS Keychain Services.
pub fn keychain_delete_secret(service: &str, account: &str) -> Result<(), String> {
    let acct = account.trim();
    if acct.is_empty() {
        return Ok(());
    }
    let (query, _s, _a) = keychain_base_query(service, acct)
        .ok_or_else(|| "Failed to construct macOS Keychain query.".to_string())?;
    // SAFETY: Deletes matching generic password entry if present.
    let status = unsafe { SecItemDelete(query.0) };
    if status == ERR_SEC_SUCCESS || status == ERR_SEC_ITEM_NOT_FOUND {
        Ok(())
    } else {
        Err(format!("macOS Keychain delete failed (OSStatus {status})."))
    }
}

// ---------------------------------------------------------------------------
// Multi-monitor display enumeration for desktop window restoration
// ---------------------------------------------------------------------------

const MAX_MACOS_DISPLAYS: usize = 32;

#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct CgPoint {
    x: f64,
    y: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct CgSize {
    width: f64,
    height: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct CgRect {
    origin: CgPoint,
    size: CgSize,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct CfUuidBytes {
    bytes: [u8; 16],
}

#[cfg(target_arch = "x86_64")]
#[link(name = "objc")]
unsafe extern "C" {
    fn objc_msgSend_stret();
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGGetActiveDisplayList(
        max_displays: u32,
        active_displays: *mut u32,
        display_count: *mut u32,
    ) -> i32;
    fn CGMainDisplayID() -> u32;
    fn CGDisplayBounds(display: u32) -> CgRect;
    fn CGDisplayModelNumber(display: u32) -> u32;
    fn CGDisplayVendorNumber(display: u32) -> u32;
    fn CGDisplaySerialNumber(display: u32) -> u32;
}

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn CGDisplayCreateUUIDFromDisplayID(display: u32) -> *const c_void;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFUUIDGetUUIDBytes(uuid: *const c_void) -> CfUuidBytes;
}

unsafe fn msg_send_usize(target: *mut c_void, selector: *mut c_void) -> usize {
    type FnTy = unsafe extern "C" fn(*mut c_void, *mut c_void) -> usize;
    // SAFETY: Reinterprets `objc_msgSend` for `NSUInteger (*)(id, SEL)`.
    let f = unsafe { std::mem::transmute::<unsafe extern "C" fn(), FnTy>(objc_msgSend) };
    // SAFETY: Caller ensures `target` and `selector` match Objective-C method signature.
    unsafe { f(target, selector) }
}

unsafe fn msg_send_ptr_usize(
    target: *mut c_void,
    selector: *mut c_void,
    arg: usize,
) -> *mut c_void {
    type FnTy = unsafe extern "C" fn(*mut c_void, *mut c_void, usize) -> *mut c_void;
    // SAFETY: Reinterprets `objc_msgSend` for `id (*)(id, SEL, NSUInteger)`.
    let f = unsafe { std::mem::transmute::<unsafe extern "C" fn(), FnTy>(objc_msgSend) };
    // SAFETY: Caller ensures `target`, `selector`, and `arg` match Objective-C method signature.
    unsafe { f(target, selector, arg) }
}

unsafe fn msg_send_u32(target: *mut c_void, selector: *mut c_void) -> u32 {
    type FnTy = unsafe extern "C" fn(*mut c_void, *mut c_void) -> u32;
    // SAFETY: Reinterprets `objc_msgSend` for `unsigned int (*)(id, SEL)`.
    let f = unsafe { std::mem::transmute::<unsafe extern "C" fn(), FnTy>(objc_msgSend) };
    // SAFETY: Caller ensures `target` and `selector` match Objective-C method signature.
    unsafe { f(target, selector) }
}

unsafe fn msg_send_f64(target: *mut c_void, selector: *mut c_void) -> f64 {
    type FnTy = unsafe extern "C" fn(*mut c_void, *mut c_void) -> f64;
    // SAFETY: Reinterprets `objc_msgSend` for `CGFloat (*)(id, SEL)`.
    let f = unsafe { std::mem::transmute::<unsafe extern "C" fn(), FnTy>(objc_msgSend) };
    // SAFETY: Caller ensures `target` and `selector` match Objective-C method signature.
    unsafe { f(target, selector) }
}

unsafe fn msg_send_bool_ptr(
    target: *mut c_void,
    selector: *mut c_void,
    arg: *mut c_void,
) -> ObjcBool {
    type FnTy = unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> ObjcBool;
    // SAFETY: Reinterprets `objc_msgSend` for `BOOL (*)(id, SEL, SEL)`.
    let f = unsafe { std::mem::transmute::<unsafe extern "C" fn(), FnTy>(objc_msgSend) };
    // SAFETY: Caller ensures `target`, `selector`, and `arg` match Objective-C method signature.
    unsafe { f(target, selector, arg) }
}

unsafe fn msg_send_cstr(target: *mut c_void, selector: *mut c_void) -> *const c_char {
    type FnTy = unsafe extern "C" fn(*mut c_void, *mut c_void) -> *const c_char;
    // SAFETY: Reinterprets `objc_msgSend` for `const char *(*)(id, SEL)`.
    let f = unsafe { std::mem::transmute::<unsafe extern "C" fn(), FnTy>(objc_msgSend) };
    // SAFETY: Caller ensures `target` and `selector` match Objective-C method signature.
    unsafe { f(target, selector) }
}

#[cfg(target_arch = "aarch64")]
unsafe fn msg_send_cgrect(target: *mut c_void, selector: *mut c_void) -> CgRect {
    type FnTy = unsafe extern "C" fn(*mut c_void, *mut c_void) -> CgRect;
    // SAFETY: On ARM64 macOS, `objc_msgSend` directly returns `NSRect` (`CgRect`).
    let f = unsafe { std::mem::transmute::<unsafe extern "C" fn(), FnTy>(objc_msgSend) };
    // SAFETY: Caller ensures `target` and `selector` return `NSRect`.
    unsafe { f(target, selector) }
}

#[cfg(target_arch = "x86_64")]
unsafe fn msg_send_cgrect(target: *mut c_void, selector: *mut c_void) -> CgRect {
    type FnTy = unsafe extern "C" fn(*mut CgRect, *mut c_void, *mut c_void);
    // SAFETY: On x86_64 macOS, 32-byte `NSRect` returns use the hidden-pointer `objc_msgSend_stret` ABI.
    let f = unsafe { std::mem::transmute::<unsafe extern "C" fn(), FnTy>(objc_msgSend_stret) };
    let mut out = CgRect {
        origin: CgPoint { x: 0.0, y: 0.0 },
        size: CgSize {
            width: 0.0,
            height: 0.0,
        },
    };
    // SAFETY: `out` is a valid aligned `CgRect` buffer for `objc_msgSend_stret`.
    unsafe { f(&mut out, target, selector) };
    out
}

fn stable_display_id_for_cg_display(display_id: u32) -> String {
    // SAFETY: `CGDisplayCreateUUIDFromDisplayID` returns a +1 retained `CFUUIDRef` or NULL.
    let uuid_ptr = unsafe { CGDisplayCreateUUIDFromDisplayID(display_id) };
    if !uuid_ptr.is_null() {
        let uuid_guard = OwnedCf(uuid_ptr);
        // SAFETY: `uuid_guard.0` is a valid non-null `CFUUIDRef`.
        let raw = unsafe { CFUUIDGetUUIDBytes(uuid_guard.0) };
        return crate::display::format_macos_display_uuid(raw.bytes);
    }
    // SAFETY: CoreGraphics hardware identity getters accept any `CGDirectDisplayID`.
    let (vendor, model, serial) = unsafe {
        (
            CGDisplayVendorNumber(display_id),
            CGDisplayModelNumber(display_id),
            CGDisplaySerialNumber(display_id),
        )
    };
    format!("cg-hw:{vendor:08x}-{model:08x}-{serial:08x}-{display_id}")
}

struct NsScreenMetadata {
    display_id: u32,
    visible_top_left: crate::DisplayRect,
    scale_factor: f64,
    localized_name: Option<String>,
}

unsafe fn extract_ns_screen_localized_name(screen: *mut c_void) -> Option<String> {
    // SAFETY: Checks `respondsToSelector:` before invoking `-[NSScreen localizedName]`
    // (macOS 10.15+) and converts its `UTF8String` inside the caller's autorelease pool.
    unsafe {
        let sel_localized_name = sel(c"localizedName");
        if msg_send_bool_ptr(screen, sel(c"respondsToSelector:"), sel_localized_name) == OBJC_NO {
            return None;
        }
        let ns_name = msg_send_ptr(screen, sel_localized_name);
        if ns_name.is_null() {
            return None;
        }
        let cstr = msg_send_cstr(ns_name, sel(c"UTF8String"));
        if cstr.is_null() {
            return None;
        }
        let text = CStr::from_ptr(cstr).to_string_lossy().trim().to_string();
        (!text.is_empty()).then_some(text)
    }
}

fn query_ns_screen_metadata(main_display_height: f64) -> Vec<NsScreenMetadata> {
    let _pool = AutoreleasePool::new();
    let mut out = Vec::new();
    // SAFETY: Queries `[NSScreen screens]` inside an autorelease pool and extracts display ID,
    // `visibleFrame`, `backingScaleFactor`, and optional `localizedName`.
    unsafe {
        let Ok(screen_cls) = cls(c"NSScreen") else {
            return out;
        };
        let screens = msg_send_ptr(screen_cls, sel(c"screens"));
        if screens.is_null() {
            return out;
        }
        let count = msg_send_usize(screens, sel(c"count")).min(MAX_MACOS_DISPLAYS);
        let Some(screen_num_key) = create_ns_string("NSScreenNumber") else {
            return out;
        };
        let sel_object_at = sel(c"objectAtIndex:");
        let sel_device_desc = sel(c"deviceDescription");
        let sel_object_for_key = sel(c"objectForKey:");
        let sel_unsigned_int = sel(c"unsignedIntValue");
        let sel_visible_frame = sel(c"visibleFrame");
        let sel_scale = sel(c"backingScaleFactor");

        for idx in 0..count {
            let screen = msg_send_ptr_usize(screens, sel_object_at, idx);
            if screen.is_null() {
                continue;
            }
            let desc = msg_send_ptr(screen, sel_device_desc);
            if desc.is_null() {
                continue;
            }
            let num = msg_send_ptr_arg(desc, sel_object_for_key, screen_num_key.ptr);
            if num.is_null() {
                continue;
            }
            let display_id = msg_send_u32(num, sel_unsigned_int);
            let visible = msg_send_cgrect(screen, sel_visible_frame);
            let visible_top_left = crate::display::flip_macos_rect_to_top_left(
                visible.origin.x,
                visible.origin.y,
                visible.size.width,
                visible.size.height,
                main_display_height,
            );
            let scale_factor =
                crate::display::sanitize_monitor_scale_factor(msg_send_f64(screen, sel_scale));
            let localized_name = extract_ns_screen_localized_name(screen);
            out.push(NsScreenMetadata {
                display_id,
                visible_top_left,
                scale_factor,
                localized_name,
            });
        }
    }
    out
}

fn build_macos_monitor_info(
    display_id: u32,
    main_display_id: u32,
    ns_screens: &[NsScreenMetadata],
) -> Option<crate::DisplayMonitorInfo> {
    // SAFETY: `CGDisplayBounds` returns logical top-left bounds for `display_id`.
    let raw_bounds = unsafe { CGDisplayBounds(display_id) };
    let bounds = crate::DisplayRect::new(
        raw_bounds.origin.x,
        raw_bounds.origin.y,
        raw_bounds.size.width,
        raw_bounds.size.height,
    );
    if !bounds.is_valid() {
        return None;
    }
    let matched_screen = ns_screens.iter().find(|s| s.display_id == display_id);
    let work_area = matched_screen
        .map(|s| s.visible_top_left)
        .filter(crate::DisplayRect::is_valid)
        .unwrap_or(bounds);
    let scale_factor = matched_screen.map_or(1.0, |s| s.scale_factor);
    let name = matched_screen
        .and_then(|s| s.localized_name.clone())
        .unwrap_or_else(|| {
            // SAFETY: `CGDisplayModelNumber` safely queries model number for `display_id`.
            let model = unsafe { CGDisplayModelNumber(display_id) };
            format!("Display #{model}")
        });
    Some(crate::DisplayMonitorInfo {
        id: stable_display_id_for_cg_display(display_id),
        name,
        bounds,
        work_area,
        scale_factor,
        is_primary: display_id == main_display_id,
    })
}

/// Enumerates all currently active macOS displays with logical-point top-left bounds,
/// menu-bar/dock-excluded `visibleFrame` work areas, Retina scale factors, and stable display UUIDs.
#[must_use]
pub fn connected_display_monitors() -> Vec<crate::DisplayMonitorInfo> {
    // SAFETY: `CGMainDisplayID` and `CGDisplayBounds` are read-only CoreGraphics display queries.
    let main_display_id = unsafe { CGMainDisplayID() };
    // SAFETY: Queries bounds of the main display for Cocoa bottom-left to top-left coordinate flip.
    let main_bounds = unsafe { CGDisplayBounds(main_display_id) };
    let main_height = if main_bounds.size.height.is_finite() && main_bounds.size.height > 0.0 {
        main_bounds.size.height
    } else {
        0.0
    };
    let mut ids = [0_u32; MAX_MACOS_DISPLAYS];
    let mut count: u32 = 0;
    // SAFETY: `ids` has capacity `MAX_MACOS_DISPLAYS` and `count` is a valid out-pointer.
    let err =
        unsafe { CGGetActiveDisplayList(MAX_MACOS_DISPLAYS as u32, ids.as_mut_ptr(), &mut count) };
    if err != 0 {
        return Vec::new();
    }
    let ns_screens = query_ns_screen_metadata(main_height);
    let actual_count = (count as usize).min(MAX_MACOS_DISPLAYS);
    ids[..actual_count]
        .iter()
        .filter_map(|&id| build_macos_monitor_info(id, main_display_id, &ns_screens))
        .collect()
}

/// Queries display monitor metadata for a specific macOS `CGDirectDisplayID`.
#[must_use]
pub fn display_monitor_info_for_display_id(display_id: u32) -> Option<crate::DisplayMonitorInfo> {
    if display_id == 0 {
        return None;
    }
    // SAFETY: Queries main display ID and bounds for coordinate flipping.
    let main_display_id = unsafe { CGMainDisplayID() };
    // SAFETY: Queries bounds of the main display.
    let main_bounds = unsafe { CGDisplayBounds(main_display_id) };
    let main_height = if main_bounds.size.height.is_finite() && main_bounds.size.height > 0.0 {
        main_bounds.size.height
    } else {
        0.0
    };
    let ns_screens = query_ns_screen_metadata(main_height);
    build_macos_monitor_info(display_id, main_display_id, &ns_screens)
}

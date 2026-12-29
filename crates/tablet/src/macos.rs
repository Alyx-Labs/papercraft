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

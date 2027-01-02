//! Windows `WM_POINTER*` hook extracting high-frequency pen pressure, tilt, rotation,
//! barrel button, and inverted eraser state alongside winit.

#![allow(unsafe_code, clippy::upper_case_acronyms)]

use std::collections::VecDeque;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU16, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use crate::Sample;
use crate::input::{PressureNormalizer, StylusButtonId};
use crate::win_ink::{
    POINTER_TYPE_MOUSE, POINTER_TYPE_PEN, POINTER_TYPE_TOUCH, POINTER_TYPE_TOUCHPAD, PenState,
    RawPenPacket, WM_POINTERCAPTURECHANGED, WM_POINTERDOWN, WM_POINTERENTER, WM_POINTERLEAVE,
    WM_POINTERUP, WM_POINTERUPDATE, WinPointerKind, WinTouchTransition,
    classify_win_pointer_transition, dib_to_bmp_bytes, is_pointer_promoted_mouse_extra_info,
    is_supported_image_extension, should_clear_stale_pen_contact, should_clear_stale_pen_on_mouse,
    trim_png_trailing_bytes,
};
use crate::win_print;

const MAX_HISTORY: usize = 64;
const MAX_QUEUED_SAMPLES: usize = 2048;
const NO_PEN: u32 = u32::MAX;
const PM_REMOVE: usize = 1;
const WM_KILLFOCUS: u32 = 0x0008;
const WM_KEYDOWN: u32 = 0x0100;
const WM_MOUSEMOVE: u32 = 0x0200;
const WM_LBUTTONDOWN: u32 = 0x0201;
const WM_RBUTTONDOWN: u32 = 0x0204;
const WM_MBUTTONDOWN: u32 = 0x0207;
const WM_MOUSEWHEEL: u32 = 0x020A;
const WM_POINTERDEVICECHANGE: u32 = 0x0238;
const WM_POINTERDEVICEINRANGE: u32 = 0x0239;

const POINTER_DEVICE_PRODUCT_STRING_MAX: usize = 520;
const POINTER_DEVICE_TYPE_INTEGRATED_PEN: u32 = 0x0000_0001;
const POINTER_DEVICE_TYPE_EXTERNAL_PEN: u32 = 0x0000_0002;
const SM_DIGITIZER: i32 = 94;
const NID_INTEGRATED_PEN: i32 = 0x0000_0004;
const NID_EXTERNAL_PEN: i32 = 0x0000_0008;
const NID_READY: i32 = 0x0000_0080;
const MAX_POINTER_DEVICES: usize = 64;

const VK_SHIFT: i32 = 0x10;
const VK_CONTROL: i32 = 0x11;
const VK_MENU: i32 = 0x12;
const VK_INSERT: usize = 0x2D;
const VK_V: usize = 0x56;

const CF_DIB: u32 = 8;
const CF_UNICODETEXT: u32 = 13;
const CF_HDROP: u32 = 15;
const CF_DIBV5: u32 = 17;
const GMEM_MOVEABLE: u32 = 0x0002;
const MAX_CLIPBOARD_IMAGE_BYTES: usize = 64 * 1024 * 1024;
const MAX_CLIPBOARD_TEXT_BYTES: usize = 2 * 1024 * 1024;

const MB_OK: u32 = 0x0000_0000;
const MB_ICONERROR: u32 = 0x0000_0010;
const MB_SETFOREGROUND: u32 = 0x0001_0000;
const SEM_FAILCRITICALERRORS: u32 = 0x0001;
const SEM_NOGPFAULTERRORBOX: u32 = 0x0002;
const SEM_NOOPENFILEERRORBOX: u32 = 0x8000;
const FILE_APPEND_DATA: u32 = 0x0004;
const FILE_SHARE_READ: u32 = 0x0000_0001;
const FILE_SHARE_WRITE: u32 = 0x0000_0002;
const OPEN_ALWAYS: u32 = 4;
const FILE_ATTRIBUTE_NORMAL: u32 = 0x80;
const MAX_CRASH_LOG_PATH_U16: usize = 1024;
const CRASH_STACK_GUARANTEE_BYTES: u32 = 32 * 1024;
const EXCEPTION_CONTINUE_SEARCH: i32 = 0;
const EXCEPTION_EXECUTE_HANDLER: i32 = 1;
const FALLBACK_CRASH_EXIT_CODE: u32 = 0xC000_0001;

static CRASH_LOG_STATE: AtomicU8 = AtomicU8::new(0);
static CRASH_LOG_PATH_U16: [AtomicU16; MAX_CRASH_LOG_PATH_U16] =
    [const { AtomicU16::new(0) }; MAX_CRASH_LOG_PATH_U16];

static BARREL_DOWN: AtomicBool = AtomicBool::new(false);
static SECONDARY_BARREL_DOWN: AtomicBool = AtomicBool::new(false);
static PRIORITY_BUTTON: AtomicU8 = AtomicU8::new(0);
static BARREL_PRESS_COUNT: AtomicU32 = AtomicU32::new(0);
static SECONDARY_BARREL_PRESS_COUNT: AtomicU32 = AtomicU32::new(0);
static HAD_CONTACT_IN_FRAME: AtomicBool = AtomicBool::new(false);
static DEVICES_DIRTY: AtomicBool = AtomicBool::new(true);
static PASTE_REQUESTED: AtomicBool = AtomicBool::new(false);
static PEN_ID: AtomicU32 = AtomicU32::new(NO_PEN);
static PEN_IN_CONTACT: AtomicBool = AtomicBool::new(false);
static POINTER_KIND: AtomicU8 = AtomicU8::new(0);
static PEN_END: AtomicU8 = AtomicU8::new(0);
static CONTACT_END: AtomicU8 = AtomicU8::new(0);
static LAST_PEN_TIME_MS: AtomicU32 = AtomicU32::new(0);
static HAS_PEN_TIME: AtomicBool = AtomicBool::new(false);

pub type RepaintWaker = Arc<dyn Fn() + Send + Sync>;

static REPAINT_WAKER: OnceLock<Mutex<Option<RepaintWaker>>> = OnceLock::new();

fn repaint_waker_lock() -> &'static Mutex<Option<RepaintWaker>> {
    REPAINT_WAKER.get_or_init(|| Mutex::new(None))
}

/// Registers an asynchronous UI repaint callback invoked when the stylus leaves proximity or loses focus.
pub fn set_repaint_waker(waker: RepaintWaker) {
    if let Ok(mut guard) = repaint_waker_lock().lock() {
        *guard = Some(waker);
    }
}

fn clear_repaint_waker() {
    if let Ok(mut guard) = repaint_waker_lock().lock() {
        *guard = None;
    }
}

fn request_repaint() {
    let waker = REPAINT_WAKER
        .get()
        .and_then(|lock| lock.try_lock().ok())
        .and_then(|guard| guard.as_ref().map(Arc::clone));
    if let Some(waker) = waker {
        waker();
    }
}

fn reconcile_live_pen_contact() {
    if !PEN_IN_CONTACT.load(Ordering::Relaxed) {
        return;
    }
    let pen_id = PEN_ID.load(Ordering::Relaxed);
    if pen_id == NO_PEN {
        PEN_IN_CONTACT.store(false, Ordering::Relaxed);
        return;
    }
    // SAFETY: `info` is stack-allocated and zero-initialized before querying `GetPointerPenInfo`.
    let mut info: POINTER_PEN_INFO = unsafe { std::mem::zeroed() };
    // SAFETY: `info` is a valid aligned `POINTER_PEN_INFO` out-pointer for `GetPointerPenInfo`.
    let ok = unsafe { GetPointerPenInfo(pen_id, &mut info) != 0 };
    if ok && should_clear_stale_pen_contact(info.pointer_info.pointer_flags) {
        PEN_IN_CONTACT.store(false, Ordering::Relaxed);
    }
}

static SAMPLE_STATE: Mutex<SharedSamples> = Mutex::new(SharedSamples {
    latest: None,
    pressure_norm: PressureNormalizer::new(true),
    queue: VecDeque::new(),
    transitions: VecDeque::new(),
});

struct SharedSamples {
    latest: Option<Sample>,
    pressure_norm: PressureNormalizer,
    queue: VecDeque<Sample>,
    transitions: VecDeque<WinTouchTransition>,
}

fn encode_priority_button(btn: Option<StylusButtonId>) -> u8 {
    match btn {
        None => 0,
        Some(StylusButtonId::PrimaryBarrel) => 1,
        Some(StylusButtonId::SecondaryBarrel) => 2,
        Some(StylusButtonId::EraserEnd) => 3,
    }
}

fn decode_priority_button(v: u8) -> Option<StylusButtonId> {
    match v {
        1 => Some(StylusButtonId::PrimaryBarrel),
        2 => Some(StylusButtonId::SecondaryBarrel),
        3 => Some(StylusButtonId::EraserEnd),
        _ => None,
    }
}

fn encode_pointer_kind(kind: WinPointerKind) -> u8 {
    match kind {
        WinPointerKind::Unknown => 0,
        WinPointerKind::Mouse => 1,
        WinPointerKind::Pen => 2,
        WinPointerKind::Touch => 3,
        WinPointerKind::Touchpad => 4,
    }
}

fn decode_pointer_kind(v: u8) -> WinPointerKind {
    match v {
        1 => WinPointerKind::Mouse,
        2 => WinPointerKind::Pen,
        3 => WinPointerKind::Touch,
        4 => WinPointerKind::Touchpad,
        _ => WinPointerKind::Unknown,
    }
}

fn encode_end(end: Option<bool>) -> u8 {
    match end {
        None => 0,
        Some(false) => 1,
        Some(true) => 2,
    }
}

fn decode_end(v: u8) -> Option<bool> {
    match v {
        1 => Some(false),
        2 => Some(true),
        _ => None,
    }
}

#[repr(C)]
struct CWPSTRUCT {
    l_param: isize,
    w_param: usize,
    message: u32,
    hwnd: *mut std::ffi::c_void,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct POINT {
    x: i32,
    y: i32,
}

#[repr(C)]
struct MSG {
    hwnd: *mut std::ffi::c_void,
    message: u32,
    w_param: usize,
    l_param: isize,
    time: u32,
    pt: POINT,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct POINTER_INFO {
    pointer_type: u32,
    pointer_id: u32,
    frame_id: u32,
    pointer_flags: u32,
    source_device: *mut std::ffi::c_void,
    hwnd_target: *mut std::ffi::c_void,
    pt_pixel_location: POINT,
    pt_himetric_location: POINT,
    pt_pixel_location_raw: POINT,
    pt_himetric_location_raw: POINT,
    dw_time: u32,
    history_count: u32,
    input_data: i32,
    dw_key_states: u32,
    performance_count: u64,
    button_change_type: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct POINTER_PEN_INFO {
    pointer_info: POINTER_INFO,
    pen_flags: u32,
    pen_mask: u32,
    pressure: u32,
    rotation: u32,
    tilt_x: i32,
    tilt_y: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct POINTER_DEVICE_INFO {
    display_orientation: u32,
    device: *mut std::ffi::c_void,
    pointer_device_type: u32,
    monitor: *mut std::ffi::c_void,
    starting_cursor_id: u32,
    max_active_contacts: u16,
    product_string: [u16; POINTER_DEVICE_PRODUCT_STRING_MAX],
}

#[repr(C)]
struct OPENFILENAMEW {
    l_struct_size: u32,
    hwnd_owner: *mut std::ffi::c_void,
    h_instance: *mut std::ffi::c_void,
    lpstr_filter: *const u16,
    lpstr_custom_filter: *mut u16,
    n_max_cust_filter: u32,
    n_filter_index: u32,
    lpstr_file: *mut u16,
    n_max_file: u32,
    lpstr_file_title: *mut u16,
    n_max_file_title: u32,
    lpstr_initial_dir: *const u16,
    lpstr_title: *const u16,
    flags: u32,
    n_file_offset: u16,
    n_file_extension: u16,
    lpstr_def_ext: *const u16,
    l_cust_data: isize,
    lpfn_hook: *const std::ffi::c_void,
    lp_template_name: *const u16,
    pv_reserved: *mut std::ffi::c_void,
    dw_reserved: u32,
    flags_ex: u32,
}

#[repr(C)]
struct EXCEPTION_RECORD {
    exception_code: u32,
    exception_flags: u32,
    exception_record: *const EXCEPTION_RECORD,
    exception_address: *mut std::ffi::c_void,
    number_parameters: u32,
}

#[repr(C)]
struct EXCEPTION_POINTERS {
    exception_record: *const EXCEPTION_RECORD,
    context_record: *mut std::ffi::c_void,
}

#[repr(C)]
struct OVERLAPPED {
    internal: usize,
    internal_high: usize,
    offset: u32,
    offset_high: u32,
    h_event: *mut std::ffi::c_void,
}

#[link(name = "user32")]
unsafe extern "system" {
    fn MessageBoxW(
        h_wnd: *mut std::ffi::c_void,
        lp_text: *const u16,
        lp_caption: *const u16,
        u_type: u32,
    ) -> i32;
    fn SetWindowsHookExW(
        id_hook: i32,
        lpfn: unsafe extern "system" fn(i32, usize, isize) -> isize,
        h_mod: *mut std::ffi::c_void,
        dw_thread_id: u32,
    ) -> *mut std::ffi::c_void;
    fn UnhookWindowsHookEx(hhk: *mut std::ffi::c_void) -> i32;
    fn CallNextHookEx(
        hhk: *mut std::ffi::c_void,
        n_code: i32,
        w_param: usize,
        l_param: isize,
    ) -> isize;
    fn GetCurrentThreadId() -> u32;
    fn GetActiveWindow() -> *mut std::ffi::c_void;
    fn GetForegroundWindow() -> *mut std::ffi::c_void;
    fn GetDesktopWindow() -> *mut std::ffi::c_void;
    fn GetMessageExtraInfo() -> isize;
    fn GetMessageTime() -> i32;
    fn GetKeyState(n_virt_key: i32) -> i16;
    fn OpenClipboard(h_wnd_new_owner: *mut std::ffi::c_void) -> i32;
    fn CloseClipboard() -> i32;
    fn EmptyClipboard() -> i32;
    fn IsClipboardFormatAvailable(format: u32) -> i32;
    fn GetClipboardData(u_format: u32) -> *mut std::ffi::c_void;
    fn SetClipboardData(u_format: u32, h_mem: *mut std::ffi::c_void) -> *mut std::ffi::c_void;
    fn RegisterClipboardFormatW(lpsz_format: *const u16) -> u32;
    fn GetPointerPenInfo(pointer_id: u32, pen_info: *mut POINTER_PEN_INFO) -> i32;
    fn GetPointerPenInfoHistory(
        pointer_id: u32,
        entries_count: *mut u32,
        pen_info: *mut POINTER_PEN_INFO,
    ) -> i32;
    fn GetPointerType(pointer_id: u32, pointer_type: *mut u32) -> i32;
    fn GetPointerDevices(device_count: *mut u32, pointer_devices: *mut POINTER_DEVICE_INFO) -> i32;
    fn GetSystemMetrics(n_index: i32) -> i32;
    fn IsWindow(h_wnd: *mut std::ffi::c_void) -> i32;
}

#[link(name = "dwmapi")]
unsafe extern "system" {
    fn DwmSetWindowAttribute(
        hwnd: *mut std::ffi::c_void,
        dw_attribute: u32,
        pv_attribute: *const std::ffi::c_void,
        cb_attribute: u32,
    ) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn SetErrorMode(u_mode: u32) -> u32;
    fn SetThreadStackGuarantee(stack_size_in_bytes: *mut u32) -> i32;
    fn SetUnhandledExceptionFilter(
        lp_top_level_exception_filter: Option<
            unsafe extern "system" fn(*const EXCEPTION_POINTERS) -> i32,
        >,
    ) -> *mut std::ffi::c_void;
    fn GetCurrentProcess() -> *mut std::ffi::c_void;
    fn TerminateProcess(h_process: *mut std::ffi::c_void, u_exit_code: u32) -> i32;
    fn CreateFileW(
        lp_file_name: *const u16,
        dw_desired_access: u32,
        dw_share_mode: u32,
        lp_security_attributes: *const std::ffi::c_void,
        dw_creation_disposition: u32,
        dw_flags_and_attributes: u32,
        h_template_file: *mut std::ffi::c_void,
    ) -> *mut std::ffi::c_void;
    fn WriteFile(
        h_file: *mut std::ffi::c_void,
        lp_buffer: *const u8,
        n_number_of_bytes_to_write: u32,
        lp_number_of_bytes_written: *mut u32,
        lp_overlapped: *mut std::ffi::c_void,
    ) -> i32;
    fn CloseHandle(h_object: *mut std::ffi::c_void) -> i32;
    fn ReadFile(
        h_file: *mut std::ffi::c_void,
        lp_buffer: *mut u8,
        n_number_of_bytes_to_read: u32,
        lp_number_of_bytes_read: *mut u32,
        lp_overlapped: *mut std::ffi::c_void,
    ) -> i32;
    fn GetDiskFreeSpaceExW(
        lp_directory_name: *const u16,
        lp_free_bytes_available_to_caller: *mut u64,
        lp_total_number_of_bytes: *mut u64,
        lp_total_number_of_free_bytes: *mut u64,
    ) -> i32;
    fn FlushFileBuffers(h_file: *mut std::ffi::c_void) -> i32;
    fn GetLastError() -> u32;
    #[allow(clippy::too_many_arguments)]
    fn CreateNamedPipeW(
        lp_name: *const u16,
        dw_open_mode: u32,
        dw_pipe_mode: u32,
        n_max_instances: u32,
        n_out_buffer_size: u32,
        n_in_buffer_size: u32,
        n_default_time_out: u32,
        lp_security_attributes: *const std::ffi::c_void,
    ) -> *mut std::ffi::c_void;
    fn ConnectNamedPipe(
        h_named_pipe: *mut std::ffi::c_void,
        lp_overlapped: *mut std::ffi::c_void,
    ) -> i32;
    fn DisconnectNamedPipe(h_named_pipe: *mut std::ffi::c_void) -> i32;
    fn WaitNamedPipeW(lp_named_pipe_name: *const u16, n_time_out: u32) -> i32;
    fn CreateEventW(
        lp_event_attributes: *const std::ffi::c_void,
        b_manual_reset: i32,
        b_initial_state: i32,
        lp_name: *const u16,
    ) -> *mut std::ffi::c_void;
    fn SetEvent(h_event: *mut std::ffi::c_void) -> i32;
    fn ResetEvent(h_event: *mut std::ffi::c_void) -> i32;
    fn WaitForMultipleObjects(
        n_count: u32,
        lp_handles: *const *mut std::ffi::c_void,
        b_wait_all: i32,
        dw_milliseconds: u32,
    ) -> u32;
    fn GetOverlappedResult(
        h_file: *mut std::ffi::c_void,
        lp_overlapped: *mut OVERLAPPED,
        lp_number_of_bytes_transferred: *mut u32,
        b_wait: i32,
    ) -> i32;
    fn CancelIo(h_file: *mut std::ffi::c_void) -> i32;
    fn GlobalAlloc(u_flags: u32, dw_bytes: usize) -> *mut std::ffi::c_void;
    fn GlobalFree(h_mem: *mut std::ffi::c_void) -> *mut std::ffi::c_void;
    fn GlobalLock(h_mem: *mut std::ffi::c_void) -> *mut std::ffi::c_void;
    fn GlobalUnlock(h_mem: *mut std::ffi::c_void) -> i32;
    fn GlobalSize(h_mem: *mut std::ffi::c_void) -> usize;
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn DragQueryFileW(
        h_drop: *mut std::ffi::c_void,
        i_file: u32,
        lpsz_file: *mut u16,
        cch: u32,
    ) -> u32;
    fn SHCreateItemFromParsingName(
        psz_path: *const u16,
        pbc: *mut std::ffi::c_void,
        riid: *const ComGuid,
        ppv: *mut *mut std::ffi::c_void,
    ) -> i32;
    fn SHGetKnownFolderPath(
        rfid: *const ComGuid,
        dw_flags: u32,
        h_token: *mut std::ffi::c_void,
        ppsz_path: *mut *mut u16,
    ) -> i32;
    fn SetCurrentProcessExplicitAppUserModelID(app_id: *const u16) -> i32;
    fn SHChangeNotify(
        w_event_id: i32,
        u_flags: u32,
        dw_item1: *const std::ffi::c_void,
        dw_item2: *const std::ffi::c_void,
    );
}

#[link(name = "ole32")]
unsafe extern "system" {
    fn CoInitializeEx(pv_reserved: *const std::ffi::c_void, dw_co_init: u32) -> i32;
    fn CoUninitialize();
    fn CoCreateInstance(
        rclsid: *const ComGuid,
        p_unk_outer: *mut std::ffi::c_void,
        dw_cls_context: u32,
        riid: *const ComGuid,
        ppv: *mut *mut std::ffi::c_void,
    ) -> i32;
    fn CoTaskMemFree(pv: *const std::ffi::c_void);
}

#[link(name = "advapi32")]
unsafe extern "system" {
    #[allow(clippy::too_many_arguments)]
    fn RegCreateKeyExW(
        h_key: *mut std::ffi::c_void,
        lp_sub_key: *const u16,
        reserved: u32,
        lp_class: *mut u16,
        dw_options: u32,
        sam_desired: u32,
        lp_security_attributes: *const std::ffi::c_void,
        phk_result: *mut *mut std::ffi::c_void,
        lpdw_disposition: *mut u32,
    ) -> i32;
    fn RegOpenKeyExW(
        h_key: *mut std::ffi::c_void,
        lp_sub_key: *const u16,
        ul_options: u32,
        sam_desired: u32,
        phk_result: *mut *mut std::ffi::c_void,
    ) -> i32;
    fn RegSetValueExW(
        h_key: *mut std::ffi::c_void,
        lp_value_name: *const u16,
        reserved: u32,
        dw_type: u32,
        lp_data: *const u8,
        cb_data: u32,
    ) -> i32;
    fn RegQueryValueExW(
        h_key: *mut std::ffi::c_void,
        lp_value_name: *const u16,
        lp_reserved: *mut u32,
        lp_type: *mut u32,
        lp_data: *mut u8,
        lpcb_data: *mut u32,
    ) -> i32;
    fn RegDeleteValueW(h_key: *mut std::ffi::c_void, lp_value_name: *const u16) -> i32;
    fn RegCloseKey(h_key: *mut std::ffi::c_void) -> i32;
    #[cfg(test)]
    fn RegDeleteKeyW(h_key: *mut std::ffi::c_void, lp_sub_key: *const u16) -> i32;
}

#[repr(C)]
#[derive(Clone, Copy)]
struct ComGuid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

impl ComGuid {
    const fn from_u128(uuid: u128) -> Self {
        Self {
            data1: (uuid >> 96) as u32,
            data2: ((uuid >> 80) & 0xffff) as u16,
            data3: ((uuid >> 64) & 0xffff) as u16,
            data4: (uuid as u64).to_be_bytes(),
        }
    }
}

const CLSID_FILE_OPEN_DIALOG: ComGuid = ComGuid::from_u128(0xdc1c5a9c_e88a_4dde_a5a1_60f82a20aef7);
const IID_I_FILE_DIALOG: ComGuid = ComGuid::from_u128(0x42f85136_db7e_439c_85f1_e4075d135fc8);
const IID_I_FILE_OPEN_DIALOG: ComGuid = ComGuid::from_u128(0xd57c7288_d4ad_4768_be02_9d969532d960);
const IID_I_SHELL_ITEM: ComGuid = ComGuid::from_u128(0x43826d1e_e718_42ee_bc55_a1e261c37bfe);
#[cfg(test)]
const IID_I_SHELL_ITEM_ARRAY: ComGuid = ComGuid::from_u128(0xb63ea76d_1f85_456f_a19c_48159efa858b);
const FOLDERID_DESKTOP: ComGuid = ComGuid::from_u128(0xb4bfcc3a_db2c_424c_b029_7fe99a87c641);
const FOLDERID_ROAMING_APP_DATA: ComGuid =
    ComGuid::from_u128(0x3eb685db_65f9_4cf6_a03a_e3ef65729f3d);
const FOLDERID_PROGRAMS: ComGuid = ComGuid::from_u128(0xa77f5d77_2e2b_44c3_a6a2_aba601054a51);
const CLSID_SHELL_LINK: ComGuid = ComGuid::from_u128(0x00021401_0000_0000_c000_000000000046);
const IID_I_SHELL_LINK_W: ComGuid = ComGuid::from_u128(0x000214f9_0000_0000_c000_000000000046);
const IID_I_PERSIST_FILE: ComGuid = ComGuid::from_u128(0x0000010b_0000_0000_c000_000000000046);

const S_OK: i32 = 0;
const S_FALSE: i32 = 1;
const RPC_E_CHANGED_MODE: i32 = -2_147_417_850; // 0x80010106
const COINIT_APARTMENTTHREADED: u32 = 0x2;
const COINIT_DISABLE_OLE1DDE: u32 = 0x4;
const CLSCTX_INPROC_SERVER: u32 = 0x1;
const FOS_NOCHANGEDIR: u32 = 0x0000_0008;
const FOS_PICKFOLDERS: u32 = 0x0000_0020;
const FOS_FORCEFILESYSTEM: u32 = 0x0000_0040;
const FOS_ALLOWMULTISELECT: u32 = 0x0000_0200;
const FOS_PATHMUSTEXIST: u32 = 0x0000_0800;
const FOS_FILEMUSTEXIST: u32 = 0x0000_1000;
const SIGDN_FILESYSPATH: i32 = -2_147_123_200; // 0x80058000

const HKEY_CURRENT_USER: *mut std::ffi::c_void =
    std::ptr::without_provenance_mut((0x8000_0001_u32 as i32 as isize) as usize);
const HKEY_LOCAL_MACHINE: *mut std::ffi::c_void =
    std::ptr::without_provenance_mut((0x8000_0002_u32 as i32 as isize) as usize);
const INVALID_HANDLE_VALUE: *mut std::ffi::c_void = std::ptr::without_provenance_mut(usize::MAX);
const GENERIC_READ: u32 = 0x8000_0000;
const GENERIC_WRITE: u32 = 0x4000_0000;
const OPEN_EXISTING: u32 = 3;
const PIPE_ACCESS_DUPLEX: u32 = 0x0000_0003;
const FILE_FLAG_FIRST_PIPE_INSTANCE: u32 = 0x0008_0000;
const FILE_FLAG_OVERLAPPED: u32 = 0x4000_0000;
const PIPE_TYPE_MESSAGE: u32 = 0x0000_0004;
const PIPE_READMODE_MESSAGE: u32 = 0x0000_0002;
const PIPE_WAIT: u32 = 0x0000_0000;
const PIPE_REJECT_REMOTE_CLIENTS: u32 = 0x0000_0008;
const ERROR_PIPE_BUSY: u32 = 231;
const ERROR_PIPE_CONNECTED: u32 = 535;
const ERROR_IO_PENDING: u32 = 997;
const WAIT_OBJECT_0: u32 = 0x0000_0000;
const INFINITE: u32 = 0xFFFF_FFFF;
const IPC_IO_TIMEOUT_MS: u32 = 2000;
const MAX_AUMID_CHARS: usize = 128;
const MAX_IPC_KEY_CHARS: usize = 64;
const MAX_IPC_PAYLOAD_BYTES: usize = 64 * 1024;
const MAX_IPC_PATHS: usize = 64;
const IPC_ACK_BYTES: &[u8] = b"OK";
const ERROR_SUCCESS: i32 = 0;
const ERROR_FILE_NOT_FOUND: i32 = 2;
const REG_OPTION_NON_VOLATILE: u32 = 0;
const REG_SZ: u32 = 1;
const REG_EXPAND_SZ: u32 = 2;
const KEY_QUERY_VALUE: u32 = 0x0001;
const KEY_SET_VALUE: u32 = 0x0002;
const MAX_REG_STRING_CHARS: usize = 4096;
const MAX_REG_STRING_BYTES: usize = 64 * 1024;

#[cfg(test)]
const IUNKNOWN_VTBL_LEN: usize = 3;
#[cfg(test)]
const IFILE_DIALOG_VTBL_LEN: usize = 27;
#[cfg(test)]
const IFILE_OPEN_DIALOG_VTBL_LEN: usize = 29;
#[cfg(test)]
const ISHELL_ITEM_VTBL_LEN: usize = 8;
#[cfg(test)]
const ISHELL_ITEM_ARRAY_VTBL_LEN: usize = 10;
#[cfg(test)]
const ISHELL_LINK_VTBL_LEN: usize = 21;
#[cfg(test)]
const IPERSIST_FILE_VTBL_LEN: usize = 9;
const VTBL_IUNKNOWN_QUERY_INTERFACE: usize = 0;
const VTBL_IUNKNOWN_RELEASE: usize = 2;
const VTBL_IMODAL_WINDOW_SHOW: usize = 3;
const VTBL_IFILE_DIALOG_SET_FILE_TYPES: usize = 4;
const VTBL_IFILE_DIALOG_SET_FILE_TYPE_INDEX: usize = 5;
const VTBL_IFILE_DIALOG_SET_OPTIONS: usize = 9;
const VTBL_IFILE_DIALOG_GET_OPTIONS: usize = 10;
const VTBL_IFILE_DIALOG_SET_FOLDER: usize = 12;
const VTBL_IFILE_DIALOG_SET_TITLE: usize = 17;
const VTBL_IFILE_DIALOG_GET_RESULT: usize = 20;
const VTBL_IFILE_DIALOG_SET_DEFAULT_EXTENSION: usize = 22;
const VTBL_IFILE_OPEN_DIALOG_GET_RESULTS: usize = 27;
const VTBL_ISHELL_ITEM_GET_DISPLAY_NAME: usize = 5;
const VTBL_ISHELL_ITEM_ARRAY_GET_COUNT: usize = 7;
const VTBL_ISHELL_ITEM_ARRAY_GET_ITEM_AT: usize = 8;
const SHCNE_UPDATEDIR: i32 = 0x0000_1000;
const SHCNE_UPDATEITEM: i32 = 0x0000_2000;
const SHCNE_ASSOCCHANGED: i32 = 0x0800_0000;
const SHCNF_IDLIST: u32 = 0x0000;
const SHCNF_PATHW: u32 = 0x0005;
const SHCNF_FLUSHNOWAIT: u32 = 0x2000;
const STGM_READ: u32 = 0x0000_0000;
const MAX_SHELL_LINK_PATH_CHARS: usize = 1024;
const VTBL_ISHELL_LINK_GET_PATH: usize = 3;
const VTBL_ISHELL_LINK_SET_DESCRIPTION: usize = 7;
const VTBL_ISHELL_LINK_SET_WORKING_DIR: usize = 9;
const VTBL_ISHELL_LINK_GET_ICON_LOCATION: usize = 16;
const VTBL_ISHELL_LINK_SET_ICON_LOCATION: usize = 17;
const VTBL_ISHELL_LINK_SET_PATH: usize = 20;
const VTBL_IPERSIST_FILE_LOAD: usize = 5;
const VTBL_IPERSIST_FILE_SAVE: usize = 6;

#[repr(C)]
struct COMDLG_FILTERSPEC {
    psz_name: *const u16,
    psz_spec: *const u16,
}

#[link(name = "comdlg32")]
unsafe extern "system" {
    fn GetOpenFileNameW(lpofn: *mut OPENFILENAMEW) -> i32;
    fn GetSaveFileNameW(lpofn: *mut OPENFILENAMEW) -> i32;
    fn PrintDlgExW(lppd: *mut PRINTDLGEXW) -> i32;
}

#[link(name = "winspool")]
unsafe extern "system" {
    fn GetDefaultPrinterW(psz_buffer: *mut u16, pcch_buffer: *mut u32) -> i32;
    fn OpenPrinterW(
        p_printer_name: *const u16,
        ph_printer: *mut *mut std::ffi::c_void,
        p_default: *const std::ffi::c_void,
    ) -> i32;
    fn ClosePrinter(h_printer: *mut std::ffi::c_void) -> i32;
    fn DocumentPropertiesW(
        hwnd: *mut std::ffi::c_void,
        h_printer: *mut std::ffi::c_void,
        p_device_name: *const u16,
        p_dev_mode_output: *mut u8,
        p_dev_mode_input: *const u8,
        f_mode: u32,
    ) -> i32;
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn CreateDCW(
        pwsz_driver: *const u16,
        pwsz_device: *const u16,
        psz_port: *const u16,
        pdm: *const u8,
    ) -> *mut std::ffi::c_void;
    fn ResetDCW(hdc: *mut std::ffi::c_void, lpdm: *const u8) -> *mut std::ffi::c_void;
    fn DeleteDC(hdc: *mut std::ffi::c_void) -> i32;
    fn GetDeviceCaps(hdc: *mut std::ffi::c_void, index: i32) -> i32;
    fn StartDocW(hdc: *mut std::ffi::c_void, lpdi: *const DOCINFOW) -> i32;
    fn EndDoc(hdc: *mut std::ffi::c_void) -> i32;
    fn AbortDoc(hdc: *mut std::ffi::c_void) -> i32;
    fn StartPage(hdc: *mut std::ffi::c_void) -> i32;
    fn EndPage(hdc: *mut std::ffi::c_void) -> i32;
    fn SetStretchBltMode(hdc: *mut std::ffi::c_void, mode: i32) -> i32;
    fn SetBrushOrgEx(hdc: *mut std::ffi::c_void, x: i32, y: i32, lppt: *mut POINT) -> i32;
    fn StretchDIBits(
        hdc: *mut std::ffi::c_void,
        x_dest: i32,
        y_dest: i32,
        dest_width: i32,
        dest_height: i32,
        x_src: i32,
        y_src: i32,
        src_width: i32,
        src_height: i32,
        lp_bits: *const u8,
        lpbmi: *const BITMAPINFO,
        i_usage: u32,
        rop: u32,
    ) -> i32;
}

#[repr(C)]
struct DOCINFOW {
    cb_size: i32,
    lpsz_doc_name: *const u16,
    lpsz_output: *const u16,
    lpsz_datatype: *const u16,
    fw_type: u32,
}

#[repr(C)]
struct BITMAPINFOHEADER {
    bi_size: u32,
    bi_width: i32,
    bi_height: i32,
    bi_planes: u16,
    bi_bit_count: u16,
    bi_compression: u32,
    bi_size_image: u32,
    bi_x_pels_per_meter: i32,
    bi_y_pels_per_meter: i32,
    bi_clr_used: u32,
    bi_clr_important: u32,
}

#[repr(C)]
struct BITMAPINFO {
    bmi_header: BITMAPINFOHEADER,
    bmi_colors: [u32; 1],
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct PRINTPAGERANGE {
    n_from_page: u32,
    n_to_page: u32,
}

#[cfg_attr(target_pointer_width = "32", repr(C, packed(1)))]
#[cfg_attr(target_pointer_width = "64", repr(C))]
struct PRINTDLGEXW {
    l_struct_size: u32,
    hwnd_owner: *mut std::ffi::c_void,
    h_dev_mode: *mut std::ffi::c_void,
    h_dev_names: *mut std::ffi::c_void,
    h_dc: *mut std::ffi::c_void,
    flags: u32,
    flags2: u32,
    exclusion_flags: u32,
    n_page_ranges: u32,
    n_max_page_ranges: u32,
    lp_page_ranges: *mut PRINTPAGERANGE,
    n_min_page: u32,
    n_max_page: u32,
    n_copies: u32,
    h_instance: *mut std::ffi::c_void,
    lp_print_template_name: *const u16,
    lp_callback: *mut std::ffi::c_void,
    n_property_pages: u32,
    lph_property_pages: *mut *mut std::ffi::c_void,
    n_start_page: u32,
    dw_result_action: u32,
}

const GDI_HORZRES: i32 = 8;
const GDI_VERTRES: i32 = 10;
const GDI_HALFTONE: i32 = 4;
const GDI_BI_RGB: u32 = 0;
const GDI_DIB_RGB_COLORS: u32 = 0;
const GDI_SRCCOPY: u32 = 0x00CC_0020;
const WIN_DM_OUT_BUFFER: u32 = 2;
const WIN_DM_IN_BUFFER: u32 = 8;
const WIN_IDOK: i32 = 1;
const WIN_ERROR_CANCELLED: i32 = 1223;
const MAX_PRINTER_NAME_UTF16: usize = 4096;
const MAX_DEVMODE_BYTES: usize = 65_536;
const MAX_PRINT_BITMAP_DIM: u32 = 16_384;

const PD_PAGENUMS: u32 = 0x0000_0002;
const PD_NOSELECTION: u32 = 0x0000_0004;
const PD_NOPAGENUMS: u32 = 0x0000_0008;
const PD_COLLATE: u32 = 0x0000_0010;
const PD_RETURNDC: u32 = 0x0000_0100;
const PD_USEDEVMODECOPIESANDCOLLATE: u32 = 0x0004_0000;
const PD_HIDEPRINTTOFILE: u32 = 0x0010_0000;
const START_PAGE_GENERAL: u32 = 0xFFFF_FFFF;
const PD_RESULT_PRINT: u32 = 1;
const WIN_COINIT_APARTMENTTHREADED: u32 = 0x2;
const WIN_S_OK: i32 = 0;
const WIN_S_FALSE: i32 = 1;
const WIN_RPC_E_CHANGED_MODE: i32 = 0x8001_0106_u32 as i32;

const OFN_OVERWRITEPROMPT: u32 = 0x0000_0002;
const OFN_HIDEREADONLY: u32 = 0x0000_0004;
const OFN_NOCHANGEDIR: u32 = 0x0000_0008;
const OFN_PATHMUSTEXIST: u32 = 0x0000_0800;
const OFN_FILEMUSTEXIST: u32 = 0x0000_1000;
const OFN_EXPLORER: u32 = 0x0008_0000;

fn str_to_wide_null(s: &str) -> Vec<u16> {
    let mut wide: Vec<u16> = s.encode_utf16().filter(|&c| c != 0).collect();
    wide.push(0);
    wide
}

fn os_str_to_wide_null(s: &OsStr) -> Vec<u16> {
    let mut wide: Vec<u16> = s.encode_wide().filter(|&c| c != 0).collect();
    wide.push(0);
    wide
}

fn build_multi_filter_wide(filter_label: &str, patterns: &[&str]) -> Vec<u16> {
    let joined = patterns.join(";");
    let desc = format!("{filter_label} ({joined})");
    let mut wide = Vec::new();
    wide.extend(desc.encode_utf16().filter(|&c| c != 0));
    wide.push(0);
    wide.extend(joined.encode_utf16().filter(|&c| c != 0));
    wide.push(0);
    wide.extend("All Files (*.*)".encode_utf16());
    wide.push(0);
    wide.extend("*.*".encode_utf16());
    wide.push(0);
    wide.push(0);
    wide
}

fn build_filter_wide(filter_label: &str, ext: &str) -> Vec<u16> {
    let clean_ext = ext.trim_start_matches('.');
    let pattern = format!("*.{clean_ext}");
    build_multi_filter_wide(filter_label, &[&pattern])
}

struct FileDialogSpec<'a> {
    save_mode: bool,
    title: &'a str,
    filter_wide: Vec<u16>,
    def_ext: &'a str,
    default_name: Option<&'a str>,
    initial_dir: Option<&'a Path>,
}

fn run_file_dialog(spec: FileDialogSpec<'_>) -> Option<PathBuf> {
    let mut file_buf = vec![0_u16; 4096];
    let max_name = file_buf.len().saturating_sub(1);
    if let Some(name) = spec.default_name {
        for (dst, src) in file_buf
            .iter_mut()
            .take(max_name)
            .zip(name.encode_utf16().filter(|&c| c != 0))
        {
            *dst = src;
        }
    }

    let filter_wide = spec.filter_wide;
    let title_wide = str_to_wide_null(spec.title);
    let clean_ext = spec.def_ext.trim_start_matches('.');
    let def_ext_wide = str_to_wide_null(clean_ext);
    let init_dir_wide = spec
        .initial_dir
        .filter(|p| p.exists())
        .map(|p| os_str_to_wide_null(p.as_os_str()));

    let flags = if spec.save_mode {
        OFN_EXPLORER | OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR | OFN_HIDEREADONLY
    } else {
        OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR | OFN_HIDEREADONLY
    };

    // SAFETY: `GetActiveWindow` takes no pointers and returns the caller thread's active HWND or null.
    let owner = unsafe { GetActiveWindow() };
    let mut ofn = OPENFILENAMEW {
        l_struct_size: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwnd_owner: owner,
        h_instance: std::ptr::null_mut(),
        lpstr_filter: filter_wide.as_ptr(),
        lpstr_custom_filter: std::ptr::null_mut(),
        n_max_cust_filter: 0,
        n_filter_index: 1,
        lpstr_file: file_buf.as_mut_ptr(),
        n_max_file: file_buf.len() as u32,
        lpstr_file_title: std::ptr::null_mut(),
        n_max_file_title: 0,
        lpstr_initial_dir: init_dir_wide
            .as_ref()
            .map_or(std::ptr::null(), |v| v.as_ptr()),
        lpstr_title: title_wide.as_ptr(),
        flags,
        n_file_offset: 0,
        n_file_extension: 0,
        lpstr_def_ext: def_ext_wide.as_ptr(),
        l_cust_data: 0,
        lpfn_hook: std::ptr::null(),
        lp_template_name: std::ptr::null(),
        pv_reserved: std::ptr::null_mut(),
        dw_reserved: 0,
        flags_ex: 0,
    };

    // SAFETY: All pointers stored in `ofn` reference stack/heap buffers owned by this frame
    // (`file_buf`, `filter_wide`, `title_wide`, `def_ext_wide`, `init_dir_wide`) that remain alive
    // and unmoved for the entire duration of the modal `GetSaveFileNameW`/`GetOpenFileNameW` call.
    let ok = unsafe {
        if spec.save_mode {
            GetSaveFileNameW(&mut ofn)
        } else {
            GetOpenFileNameW(&mut ofn)
        }
    };
    if ok == 0 {
        return None;
    }

    let end = file_buf
        .iter()
        .position(|&c| c == 0)
        .unwrap_or(file_buf.len());
    let chosen = String::from_utf16_lossy(&file_buf[..end]);
    (!chosen.trim().is_empty()).then(|| PathBuf::from(chosen))
}

/// Opens the native Windows Explorer "Save As" dialog and returns the selected path, if confirmed.
pub fn pick_save_file(
    title: &str,
    filter_label: &str,
    ext: &str,
    default_name: &str,
    initial_dir: Option<&Path>,
) -> Option<PathBuf> {
    run_file_dialog(FileDialogSpec {
        save_mode: true,
        title,
        filter_wide: build_filter_wide(filter_label, ext),
        def_ext: ext,
        default_name: Some(default_name),
        initial_dir,
    })
}

/// Opens the native Windows Explorer "Open File" dialog and returns the selected path, if confirmed.
pub fn pick_open_file(
    title: &str,
    filter_label: &str,
    ext: &str,
    initial_dir: Option<&Path>,
) -> Option<PathBuf> {
    pick_open_file_exts(title, filter_label, &[ext], initial_dir)
}

/// Opens the native Windows Explorer "Open File" dialog matching any extension in `exts`.
pub fn pick_open_file_exts(
    title: &str,
    filter_label: &str,
    exts: &[&str],
    initial_dir: Option<&Path>,
) -> Option<PathBuf> {
    let patterns: Vec<String> = exts
        .iter()
        .map(|ext| format!("*.{}", ext.trim_start_matches('.')))
        .collect();
    let pattern_refs: Vec<&str> = patterns.iter().map(String::as_str).collect();
    let filter_wide = if pattern_refs.is_empty() {
        build_filter_wide(filter_label, "*")
    } else {
        build_multi_filter_wide(filter_label, &pattern_refs)
    };
    let def_ext = exts.first().copied().unwrap_or("");
    run_file_dialog(FileDialogSpec {
        save_mode: false,
        title,
        filter_wide,
        def_ext,
        default_name: None,
        initial_dir,
    })
}

fn build_open_filter_spec_strings(filter_label: &str, exts: &[&str]) -> (String, String) {
    let patterns: Vec<String> = exts
        .iter()
        .map(|ext| ext.trim().trim_start_matches('.'))
        .filter(|ext| !ext.is_empty())
        .map(|ext| format!("*.{ext}"))
        .collect();
    let spec = if patterns.is_empty() {
        "*.*".to_string()
    } else {
        patterns.join(";")
    };
    let clean_label = filter_label.trim();
    let name = if clean_label.is_empty() {
        format!("Supported Files ({spec})")
    } else {
        format!("{clean_label} ({spec})")
    };
    (name, spec)
}

/// Opens the native Windows Explorer multi-select "Open File" dialog (`IFileOpenDialog` with
/// `FOS_ALLOWMULTISELECT`) and returns all confirmed filesystem paths in selection order.
pub fn pick_open_files_exts(
    title: &str,
    filter_label: &str,
    exts: &[&str],
    initial_dir: Option<&Path>,
) -> Vec<PathBuf> {
    let Some(_com) = ComGuard::init() else {
        return Vec::new();
    };
    let Some(dialog) = create_file_open_dialog_with_iid(&IID_I_FILE_OPEN_DIALOG) else {
        return pick_open_file_exts(title, filter_label, exts, initial_dir)
            .into_iter()
            .collect();
    };
    if !configure_open_dialog(&dialog, title, filter_label, exts, initial_dir, true) {
        return Vec::new();
    }
    // SAFETY: `GetActiveWindow` takes no pointers; `IModalWindow::Show` is slot 3 and `IFileOpenDialog::GetResults` is slot 27.
    let items_array = unsafe {
        let owner = resolve_owner_hwnd();
        let show: unsafe extern "system" fn(*mut std::ffi::c_void, *mut std::ffi::c_void) -> i32 =
            std::mem::transmute(dialog.vtable_slot(VTBL_IMODAL_WINDOW_SHOW));
        if show(dialog.ptr, owner) < 0 {
            return Vec::new();
        }
        let mut array_raw: *mut std::ffi::c_void = std::ptr::null_mut();
        let get_results: unsafe extern "system" fn(
            *mut std::ffi::c_void,
            *mut *mut std::ffi::c_void,
        ) -> i32 = std::mem::transmute(dialog.vtable_slot(VTBL_IFILE_OPEN_DIALOG_GET_RESULTS));
        if get_results(dialog.ptr, &mut array_raw) < 0 || array_raw.is_null() {
            return Vec::new();
        }
        ComObject { ptr: array_raw }
    };
    read_shell_item_array_paths(&items_array)
}

/// Opens the native Windows Explorer dialog filtered for supported raster and SVG image formats.
pub fn pick_open_image_file(title: &str, initial_dir: Option<&Path>) -> Option<PathBuf> {
    let filter_wide = build_multi_filter_wide(
        "Image Files",
        &[
            "*.png", "*.svg", "*.svgz", "*.jpg", "*.jpeg", "*.jfif", "*.webp", "*.gif", "*.bmp",
            "*.ico", "*.tif", "*.tiff", "*.tga", "*.qoi",
        ],
    );
    run_file_dialog(FileDialogSpec {
        save_mode: false,
        title,
        filter_wide,
        def_ext: "png",
        default_name: None,
        initial_dir,
    })
}

struct ComGuard {
    needs_uninit: bool,
}

impl ComGuard {
    fn init() -> Option<Self> {
        // SAFETY: `CoInitializeEx` initializes COM for the calling thread with no borrowed pointers.
        let hr = unsafe {
            CoInitializeEx(
                std::ptr::null(),
                COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE,
            )
        };
        if hr == S_OK || hr == S_FALSE {
            Some(Self { needs_uninit: true })
        } else if hr == RPC_E_CHANGED_MODE {
            Some(Self {
                needs_uninit: false,
            })
        } else {
            None
        }
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.needs_uninit {
            // SAFETY: Matches a successful `CoInitializeEx` call on the same thread.
            unsafe {
                CoUninitialize();
            }
        }
    }
}

struct ComObject {
    ptr: *mut std::ffi::c_void,
}

impl ComObject {
    /// # Safety
    /// `ptr` must be a non-null, owning COM interface pointer with at least `vtbl_slot` slots.
    unsafe fn vtable_slot(&self, slot: usize) -> usize {
        // SAFETY: Every COM object starts with a pointer to its interface vtable.
        unsafe {
            let vtbl = *(self.ptr as *const *const usize);
            *vtbl.add(slot)
        }
    }
}

impl Drop for ComObject {
    fn drop(&mut self) {
        if !self.ptr.is_null() {
            // SAFETY: `self.ptr` is an owned COM pointer whose vtable begins with `IUnknown` (`Release` at slot 2).
            unsafe {
                let release_addr = self.vtable_slot(VTBL_IUNKNOWN_RELEASE);
                let release: unsafe extern "system" fn(*mut std::ffi::c_void) -> u32 =
                    std::mem::transmute(release_addr);
                let _ = release(self.ptr);
            }
        }
    }
}

struct CoTaskMemWideGuard(*mut u16);

impl Drop for CoTaskMemWideGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: `self.0` was allocated by COM via `CoTaskMemAlloc` (`IShellItem::GetDisplayName`).
            unsafe {
                CoTaskMemFree(self.0.cast());
            }
        }
    }
}

fn create_file_open_dialog_with_iid(iid: &ComGuid) -> Option<ComObject> {
    let mut raw: *mut std::ffi::c_void = std::ptr::null_mut();
    // SAFETY: `CLSID_FILE_OPEN_DIALOG` and `iid` are valid GUIDs and `raw` is a valid out-pointer.
    let hr = unsafe {
        CoCreateInstance(
            &CLSID_FILE_OPEN_DIALOG,
            std::ptr::null_mut(),
            CLSCTX_INPROC_SERVER,
            iid,
            &mut raw,
        )
    };
    (hr >= 0 && !raw.is_null()).then_some(ComObject { ptr: raw })
}

fn create_file_open_dialog() -> Option<ComObject> {
    create_file_open_dialog_with_iid(&IID_I_FILE_DIALOG)
}

fn configure_open_dialog(
    dialog: &ComObject,
    title: &str,
    filter_label: &str,
    exts: &[&str],
    initial_dir: Option<&Path>,
    allow_multiple: bool,
) -> bool {
    let (primary_name, primary_spec) = build_open_filter_spec_strings(filter_label, exts);
    let primary_name_w = str_to_wide_null(&primary_name);
    let primary_spec_w = str_to_wide_null(&primary_spec);
    let all_name_w = str_to_wide_null("All Files (*.*)");
    let all_spec_w = str_to_wide_null("*.*");
    let filter_specs = [
        COMDLG_FILTERSPEC {
            psz_name: primary_name_w.as_ptr(),
            psz_spec: primary_spec_w.as_ptr(),
        },
        COMDLG_FILTERSPEC {
            psz_name: all_name_w.as_ptr(),
            psz_spec: all_spec_w.as_ptr(),
        },
    ];
    let def_ext = exts
        .first()
        .map(|e| e.trim().trim_start_matches('.'))
        .unwrap_or("");
    let def_ext_w = str_to_wide_null(def_ext);

    let mut opts: u32 = 0;
    let extra_opts = FOS_FILEMUSTEXIST
        | FOS_PATHMUSTEXIST
        | FOS_FORCEFILESYSTEM
        | FOS_NOCHANGEDIR
        | if allow_multiple {
            FOS_ALLOWMULTISELECT
        } else {
            0
        };
    // SAFETY: `dialog` is an initialized `IFileDialog`/`IFileOpenDialog`; all slot indices match the
    // verified Windows SDK `IFileDialogVtbl` layout and wide buffers stay alive through each COM call.
    unsafe {
        let get_options: unsafe extern "system" fn(*mut std::ffi::c_void, *mut u32) -> i32 =
            std::mem::transmute(dialog.vtable_slot(VTBL_IFILE_DIALOG_GET_OPTIONS));
        if get_options(dialog.ptr, &mut opts) < 0 {
            return false;
        }
        let set_options: unsafe extern "system" fn(*mut std::ffi::c_void, u32) -> i32 =
            std::mem::transmute(dialog.vtable_slot(VTBL_IFILE_DIALOG_SET_OPTIONS));
        if set_options(dialog.ptr, opts | extra_opts) < 0 {
            return false;
        }
        let set_file_types: unsafe extern "system" fn(
            *mut std::ffi::c_void,
            u32,
            *const COMDLG_FILTERSPEC,
        ) -> i32 = std::mem::transmute(dialog.vtable_slot(VTBL_IFILE_DIALOG_SET_FILE_TYPES));
        let _ = set_file_types(dialog.ptr, filter_specs.len() as u32, filter_specs.as_ptr());
        let set_file_type_index: unsafe extern "system" fn(*mut std::ffi::c_void, u32) -> i32 =
            std::mem::transmute(dialog.vtable_slot(VTBL_IFILE_DIALOG_SET_FILE_TYPE_INDEX));
        let _ = set_file_type_index(dialog.ptr, 1);
        if !def_ext.is_empty() {
            let set_def_ext: unsafe extern "system" fn(*mut std::ffi::c_void, *const u16) -> i32 =
                std::mem::transmute(dialog.vtable_slot(VTBL_IFILE_DIALOG_SET_DEFAULT_EXTENSION));
            let _ = set_def_ext(dialog.ptr, def_ext_w.as_ptr());
        }
        let title_wide = str_to_wide_null(title);
        let set_title: unsafe extern "system" fn(*mut std::ffi::c_void, *const u16) -> i32 =
            std::mem::transmute(dialog.vtable_slot(VTBL_IFILE_DIALOG_SET_TITLE));
        let _ = set_title(dialog.ptr, title_wide.as_ptr());
    }
    set_dialog_initial_folder(dialog, initial_dir);
    true
}

fn set_dialog_initial_folder(dialog: &ComObject, initial_dir: Option<&Path>) {
    if let Some(dir) = initial_dir.filter(|p| p.exists()) {
        let dir_wide = os_str_to_wide_null(dir.as_os_str());
        let mut item_raw: *mut std::ffi::c_void = std::ptr::null_mut();
        // SAFETY: `dir_wide` is NUL-terminated UTF-16 and `item_raw` receives an owned `IShellItem`.
        let hr = unsafe {
            SHCreateItemFromParsingName(
                dir_wide.as_ptr(),
                std::ptr::null_mut(),
                &IID_I_SHELL_ITEM,
                &mut item_raw,
            )
        };
        if hr >= 0 && !item_raw.is_null() {
            let folder_item = ComObject { ptr: item_raw };
            // SAFETY: `SetFolder` is at slot 12 on `IFileDialog` and borrows `folder_item.ptr` for this call.
            unsafe {
                let set_folder: unsafe extern "system" fn(
                    *mut std::ffi::c_void,
                    *mut std::ffi::c_void,
                ) -> i32 = std::mem::transmute(dialog.vtable_slot(VTBL_IFILE_DIALOG_SET_FOLDER));
                let _ = set_folder(dialog.ptr, folder_item.ptr);
            }
        }
    }
}

fn configure_folder_dialog(dialog: &ComObject, title: &str, initial_dir: Option<&Path>) -> bool {
    let mut opts: u32 = 0;
    // SAFETY: `dialog` is an initialized `IFileDialog`; slots 10 (`GetOptions`), 9 (`SetOptions`),
    // and 17 (`SetTitle`) match the `IFileDialog_Vtbl` ABI.
    unsafe {
        let get_options: unsafe extern "system" fn(*mut std::ffi::c_void, *mut u32) -> i32 =
            std::mem::transmute(dialog.vtable_slot(VTBL_IFILE_DIALOG_GET_OPTIONS));
        if get_options(dialog.ptr, &mut opts) < 0 {
            return false;
        }
        let set_options: unsafe extern "system" fn(*mut std::ffi::c_void, u32) -> i32 =
            std::mem::transmute(dialog.vtable_slot(VTBL_IFILE_DIALOG_SET_OPTIONS));
        if set_options(
            dialog.ptr,
            opts | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_NOCHANGEDIR,
        ) < 0
        {
            return false;
        }
        let title_wide = str_to_wide_null(title);
        let set_title: unsafe extern "system" fn(*mut std::ffi::c_void, *const u16) -> i32 =
            std::mem::transmute(dialog.vtable_slot(VTBL_IFILE_DIALOG_SET_TITLE));
        let _ = set_title(dialog.ptr, title_wide.as_ptr());
    }

    set_dialog_initial_folder(dialog, initial_dir);
    true
}

fn read_shell_item_array_paths(array: &ComObject) -> Vec<PathBuf> {
    let mut count: u32 = 0;
    // SAFETY: `array` is an initialized `IShellItemArray`; `GetCount` is at slot 7.
    let hr = unsafe {
        let get_count: unsafe extern "system" fn(*mut std::ffi::c_void, *mut u32) -> i32 =
            std::mem::transmute(array.vtable_slot(VTBL_ISHELL_ITEM_ARRAY_GET_COUNT));
        get_count(array.ptr, &mut count)
    };
    if hr < 0 || count == 0 {
        return Vec::new();
    }
    let bounded = (count as usize).min(4096);
    let mut paths = Vec::with_capacity(bounded);
    for idx in 0..bounded {
        let mut item_raw: *mut std::ffi::c_void = std::ptr::null_mut();
        // SAFETY: `array` is an initialized `IShellItemArray`; `GetItemAt` is at slot 8 and writes an owned `IShellItem`.
        let item_hr = unsafe {
            let get_item_at: unsafe extern "system" fn(
                *mut std::ffi::c_void,
                u32,
                *mut *mut std::ffi::c_void,
            ) -> i32 = std::mem::transmute(array.vtable_slot(VTBL_ISHELL_ITEM_ARRAY_GET_ITEM_AT));
            get_item_at(array.ptr, idx as u32, &mut item_raw)
        };
        if item_hr >= 0 && !item_raw.is_null() {
            let item = ComObject { ptr: item_raw };
            if let Some(path) = read_shell_item_path(&item) {
                paths.push(path);
            }
        }
    }
    paths
}

fn read_co_task_mem_path(raw_str: *const u16) -> Option<PathBuf> {
    if raw_str.is_null() {
        return None;
    }

    let mut len = 0usize;
    while len < 32_768 {
        // SAFETY: `raw_str` is a valid NUL-terminated UTF-16 string allocated via `CoTaskMemAlloc`.
        let unit = unsafe { *raw_str.add(len) };
        if unit == 0 {
            break;
        }
        len += 1;
    }
    if len == 0 {
        return None;
    }
    // SAFETY: `len` code units preceding the NUL terminator belong to the COM-allocated string buffer.
    let slice = unsafe { std::slice::from_raw_parts(raw_str, len) };
    let chosen = String::from_utf16_lossy(slice);
    (!chosen.trim().is_empty()).then(|| PathBuf::from(chosen))
}

fn resolve_co_task_mem_path_with<F: FnOnce(*mut u16)>(
    hr: i32,
    raw_str: *mut u16,
    free: F,
) -> Option<PathBuf> {
    struct FreeGuard<F: FnOnce(*mut u16)>(*mut u16, Option<F>);
    impl<F: FnOnce(*mut u16)> Drop for FreeGuard<F> {
        fn drop(&mut self) {
            if let Some(free_fn) = self.1.take() {
                free_fn(self.0);
            }
        }
    }
    let _free_guard = FreeGuard(raw_str, Some(free));
    if hr < 0 {
        return None;
    }
    read_co_task_mem_path(raw_str)
}

fn read_shell_item_path(item: &ComObject) -> Option<PathBuf> {
    let mut raw_str: *mut u16 = std::ptr::null_mut();
    // SAFETY: `item` is an `IShellItem`; `GetDisplayName` is at slot 5 and writes a `CoTaskMemAlloc` UTF-16 string.
    let hr = unsafe {
        let get_display_name: unsafe extern "system" fn(
            *mut std::ffi::c_void,
            i32,
            *mut *mut u16,
        ) -> i32 = std::mem::transmute(item.vtable_slot(VTBL_ISHELL_ITEM_GET_DISPLAY_NAME));
        get_display_name(item.ptr, SIGDN_FILESYSPATH, &mut raw_str)
    };
    resolve_co_task_mem_path_with(hr, raw_str, |ptr| {
        let _free_guard = CoTaskMemWideGuard(ptr);
    })
}

/// Parameters for creating or refreshing a Windows `.lnk` desktop shortcut.
#[derive(Clone, Copy, Debug)]
pub struct WindowsShortcutSpec<'a> {
    pub shortcut_path: &'a Path,
    pub target_path: &'a Path,
    pub working_dir: Option<&'a Path>,
    pub description: &'a str,
    pub icon_path: Option<&'a Path>,
}

/// Resolves a Windows Known Folder (`SHGetKnownFolderPath`).
fn known_folder_dir(folder_id: &ComGuid) -> Option<PathBuf> {
    let _com = ComGuard::init();
    let mut raw_str: *mut u16 = std::ptr::null_mut();
    // SAFETY: `folder_id` is a valid `KNOWNFOLDERID` and `raw_str` receives a `CoTaskMemAlloc` path.
    let hr = unsafe { SHGetKnownFolderPath(folder_id, 0, std::ptr::null_mut(), &mut raw_str) };
    resolve_co_task_mem_path_with(hr, raw_str, |ptr| {
        let _free_guard = CoTaskMemWideGuard(ptr);
    })
}

/// Resolves the user's current Windows Desktop directory (`FOLDERID_Desktop`), with `%USERPROFILE%\Desktop` fallback.
#[must_use]
pub fn desktop_dir() -> Option<PathBuf> {
    if let Some(path) = known_folder_dir(&FOLDERID_DESKTOP) {
        return Some(path);
    }

    std::env::var_os("USERPROFILE")
        .filter(|v| !v.is_empty())
        .map(|home| PathBuf::from(home).join("Desktop"))
}

/// Resolves the user's Roaming AppData directory (`FOLDERID_RoamingAppData`), with `%APPDATA%` fallback.
#[must_use]
pub fn roaming_app_data_dir() -> Option<PathBuf> {
    if let Some(path) = known_folder_dir(&FOLDERID_ROAMING_APP_DATA) {
        return Some(path);
    }

    std::env::var_os("APPDATA")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// Resolves the user's Start Menu Programs directory (`FOLDERID_Programs`), with `%APPDATA%` fallback.
#[must_use]
pub fn start_menu_programs_dir() -> Option<PathBuf> {
    if let Some(path) = known_folder_dir(&FOLDERID_PROGRAMS) {
        return Some(path);
    }

    roaming_app_data_dir().map(|app_data| {
        app_data
            .join("Microsoft")
            .join("Windows")
            .join("Start Menu")
            .join("Programs")
    })
}

/// Notifies Windows Explorer asynchronously that a file or shortcut's metadata/icon changed.
pub fn notify_shell_item_updated(path: &Path) {
    if path.as_os_str().is_empty() {
        return;
    }
    let wide = os_str_to_wide_null(path.as_os_str());
    // SAFETY: `wide` is a valid NUL-terminated UTF-16 path borrowed synchronously by `SHChangeNotify`
    // and `SHCNF_FLUSHNOWAIT` returns immediately without blocking on Explorer.
    unsafe {
        SHChangeNotify(
            SHCNE_UPDATEITEM,
            SHCNF_PATHW | SHCNF_FLUSHNOWAIT,
            wide.as_ptr().cast(),
            std::ptr::null(),
        );
    }
}

/// Notifies Windows Explorer asynchronously that a directory's contents (e.g. pinned taskbar folder) changed.
pub fn notify_shell_dir_updated(dir: &Path) {
    if dir.as_os_str().is_empty() {
        return;
    }
    let wide = os_str_to_wide_null(dir.as_os_str());
    // SAFETY: `wide` is a valid NUL-terminated UTF-16 path and `SHCNF_FLUSHNOWAIT` is non-blocking.
    unsafe {
        SHChangeNotify(
            SHCNE_UPDATEDIR,
            SHCNF_PATHW | SHCNF_FLUSHNOWAIT,
            wide.as_ptr().cast(),
            std::ptr::null(),
        );
    }
}

/// Instructs Windows Explorer asynchronously to refresh cached shell/taskbar icons.
pub fn notify_shell_icon_cache_changed() {
    // SAFETY: `SHCNE_ASSOCCHANGED` with `SHCNF_IDLIST | SHCNF_FLUSHNOWAIT` takes null pointers
    // and schedules an asynchronous Explorer icon-cache refresh without blocking startup.
    unsafe {
        SHChangeNotify(
            SHCNE_ASSOCCHANGED,
            SHCNF_IDLIST | SHCNF_FLUSHNOWAIT,
            std::ptr::null(),
            std::ptr::null(),
        );
    }
}

/// Decoded target and icon-location metadata read from a Windows `.lnk` shortcut.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowsShortcutIconInfo {
    pub target_path: PathBuf,
    pub icon_path: String,
    pub icon_index: i32,
}

fn create_shell_link() -> Result<ComObject, String> {
    let mut raw: *mut std::ffi::c_void = std::ptr::null_mut();
    // SAFETY: `CLSID_SHELL_LINK` and `IID_I_SHELL_LINK_W` are valid COM GUIDs and `raw` receives an owning `IShellLinkW`.
    let hr = unsafe {
        CoCreateInstance(
            &CLSID_SHELL_LINK,
            std::ptr::null_mut(),
            CLSCTX_INPROC_SERVER,
            &IID_I_SHELL_LINK_W,
            &mut raw,
        )
    };
    if hr < 0 || raw.is_null() {
        return Err(format!(
            "Could not create IShellLinkW COM object (HRESULT 0x{hr:08x})."
        ));
    }
    Ok(ComObject { ptr: raw })
}

fn query_persist_file(link: &ComObject) -> Result<ComObject, String> {
    let mut persist_raw: *mut std::ffi::c_void = std::ptr::null_mut();
    // SAFETY: `QueryInterface` is slot 0 on `IUnknown` / `IShellLinkW`; `IID_I_PERSIST_FILE` writes an owned `IPersistFile`.
    let qi_hr = unsafe {
        let qi: unsafe extern "system" fn(
            *mut std::ffi::c_void,
            *const ComGuid,
            *mut *mut std::ffi::c_void,
        ) -> i32 = std::mem::transmute(link.vtable_slot(VTBL_IUNKNOWN_QUERY_INTERFACE));
        qi(link.ptr, &IID_I_PERSIST_FILE, &mut persist_raw)
    };
    if qi_hr < 0 || persist_raw.is_null() {
        return Err(format!(
            "Could not obtain IPersistFile from ShellLink (HRESULT 0x{qi_hr:08x})."
        ));
    }
    Ok(ComObject { ptr: persist_raw })
}

fn load_shell_link(shortcut_path: &Path) -> Result<(ComObject, ComObject), String> {
    let link = create_shell_link()?;
    let persist = query_persist_file(&link)?;
    let lnk_wide = os_str_to_wide_null(shortcut_path.as_os_str());
    // SAFETY: `IPersistFile::Load` is at slot 5 and borrows `lnk_wide` for the duration of the load.
    let load_hr = unsafe {
        let load: unsafe extern "system" fn(*mut std::ffi::c_void, *const u16, u32) -> i32 =
            std::mem::transmute(persist.vtable_slot(VTBL_IPERSIST_FILE_LOAD));
        load(persist.ptr, lnk_wide.as_ptr(), STGM_READ)
    };
    if load_hr < 0 {
        return Err(format!(
            "Could not load shortcut `{}` (HRESULT 0x{load_hr:08x}).",
            shortcut_path.display()
        ));
    }
    Ok((link, persist))
}

fn read_wide_buffer_string(buf: &[u16]) -> String {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len])
}

fn get_shell_link_target_path(link: &ComObject) -> Result<PathBuf, String> {
    let mut buf = vec![0u16; MAX_SHELL_LINK_PATH_CHARS];
    let cch = i32::try_from(buf.len()).unwrap_or(260);
    // SAFETY: `IShellLinkW::GetPath` is at slot 3 and writes up to `cch` UTF-16 code units into `buf`;
    // `pfd` is an optional out-parameter documented as nullable.
    let hr = unsafe {
        let get_path: unsafe extern "system" fn(
            *mut std::ffi::c_void,
            *mut u16,
            i32,
            *mut std::ffi::c_void,
            u32,
        ) -> i32 = std::mem::transmute(link.vtable_slot(VTBL_ISHELL_LINK_GET_PATH));
        get_path(link.ptr, buf.as_mut_ptr(), cch, std::ptr::null_mut(), 0)
    };
    if hr != S_OK {
        return Err(format!(
            "Shortcut did not resolve a filesystem target path (HRESULT 0x{hr:08x})."
        ));
    }
    let text = read_wide_buffer_string(&buf);
    if text.trim().is_empty() {
        return Err("Shortcut target path is empty.".to_string());
    }
    Ok(PathBuf::from(text))
}

fn get_shell_link_icon_location(link: &ComObject) -> Result<(String, i32), String> {
    let mut buf = vec![0u16; MAX_SHELL_LINK_PATH_CHARS];
    let cch = i32::try_from(buf.len()).unwrap_or(260);
    let mut icon_index: i32 = 0;
    // SAFETY: `IShellLinkW::GetIconLocation` is at slot 16 and writes up to `cch` UTF-16 code units
    // into `buf` and the icon index into `icon_index`.
    let hr = unsafe {
        let get_icon: unsafe extern "system" fn(
            *mut std::ffi::c_void,
            *mut u16,
            i32,
            *mut i32,
        ) -> i32 = std::mem::transmute(link.vtable_slot(VTBL_ISHELL_LINK_GET_ICON_LOCATION));
        get_icon(link.ptr, buf.as_mut_ptr(), cch, &mut icon_index)
    };
    if hr < 0 {
        return Err(format!(
            "Failed reading shortcut icon location (HRESULT 0x{hr:08x})."
        ));
    }
    Ok((read_wide_buffer_string(&buf), icon_index))
}

fn set_shell_link_icon_location(link: &ComObject, icon_path: &Path) -> Result<(), String> {
    let icon_wide = os_str_to_wide_null(icon_path.as_os_str());
    // SAFETY: `SetIconLocation` at slot 17 on `IShellLinkW` takes `(LPCWSTR, int)`.
    let hr = unsafe {
        let set_icon: unsafe extern "system" fn(*mut std::ffi::c_void, *const u16, i32) -> i32 =
            std::mem::transmute(link.vtable_slot(VTBL_ISHELL_LINK_SET_ICON_LOCATION));
        set_icon(link.ptr, icon_wide.as_ptr(), 0)
    };
    if hr < 0 {
        return Err(format!(
            "Failed setting shortcut icon location (HRESULT 0x{hr:08x})."
        ));
    }
    Ok(())
}

fn set_shell_link_wide_str(
    link: &ComObject,
    slot: usize,
    value: &std::ffi::OsStr,
    label: &str,
) -> Result<(), String> {
    let wide = os_str_to_wide_null(value);
    // SAFETY: Caller supplies an initialized `IShellLinkW` and a single-`LPCWSTR` setter slot (`SetPath`, `SetWorkingDirectory`, or `SetDescription`).
    let hr = unsafe {
        let setter: unsafe extern "system" fn(*mut std::ffi::c_void, *const u16) -> i32 =
            std::mem::transmute(link.vtable_slot(slot));
        setter(link.ptr, wide.as_ptr())
    };
    if hr < 0 {
        return Err(format!(
            "Failed setting shortcut {label} (HRESULT 0x{hr:08x})."
        ));
    }
    Ok(())
}

fn configure_shell_link(link: &ComObject, spec: WindowsShortcutSpec<'_>) -> Result<(), String> {
    set_shell_link_wide_str(
        link,
        VTBL_ISHELL_LINK_SET_PATH,
        spec.target_path.as_os_str(),
        "target",
    )?;

    if let Some(work_dir) = spec.working_dir.or_else(|| spec.target_path.parent())
        && !work_dir.as_os_str().is_empty()
    {
        set_shell_link_wide_str(
            link,
            VTBL_ISHELL_LINK_SET_WORKING_DIR,
            work_dir.as_os_str(),
            "working directory",
        )?;
    }

    if !spec.description.trim().is_empty() {
        set_shell_link_wide_str(
            link,
            VTBL_ISHELL_LINK_SET_DESCRIPTION,
            std::ffi::OsStr::new(spec.description),
            "description",
        )?;
    }

    if let Some(icon) = spec.icon_path {
        set_shell_link_icon_location(link, icon)?;
    }

    Ok(())
}

fn save_persist_file(persist: &ComObject, shortcut_path: &Path) -> Result<(), String> {
    let lnk_wide = os_str_to_wide_null(shortcut_path.as_os_str());
    // SAFETY: `IPersistFile::Save` is at slot 6 and borrows `lnk_wide` for the duration of the write.
    let save_hr = unsafe {
        let save: unsafe extern "system" fn(*mut std::ffi::c_void, *const u16, i32) -> i32 =
            std::mem::transmute(persist.vtable_slot(VTBL_IPERSIST_FILE_SAVE));
        save(persist.ptr, lnk_wide.as_ptr(), 1)
    };
    if save_hr < 0 {
        return Err(format!(
            "Could not save shortcut `{}` (HRESULT 0x{save_hr:08x}).",
            shortcut_path.display()
        ));
    }
    Ok(())
}

fn save_shell_link(link: &ComObject, shortcut_path: &Path) -> Result<(), String> {
    let persist = query_persist_file(link)?;
    save_persist_file(&persist, shortcut_path)
}

fn normalize_windows_path_for_compare(raw: &str) -> String {
    let trimmed = raw.trim().trim_matches('"');
    let without_verbatim = trimmed
        .strip_prefix(r"\\?\")
        .or_else(|| trimmed.strip_prefix(r"//?/"))
        .unwrap_or(trimmed);
    without_verbatim
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_ascii_lowercase()
}

fn windows_paths_match_ci(a: &Path, b: &Path) -> bool {
    let na = normalize_windows_path_for_compare(&a.to_string_lossy());
    let nb = normalize_windows_path_for_compare(&b.to_string_lossy());
    if na.is_empty() || nb.is_empty() {
        return false;
    }
    if na == nb {
        return true;
    }
    // Shell links store resolved long paths, while callers may hold 8.3 short aliases
    // (such as `C:\Users\RUNNER~1\...`) or relative segments for the same existing file.
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(ca), Ok(cb)) => {
            let ca = normalize_windows_path_for_compare(&ca.to_string_lossy());
            let cb = normalize_windows_path_for_compare(&cb.to_string_lossy());
            !ca.is_empty() && ca == cb
        }
        _ => false,
    }
}

fn is_msi_installer_icon_cache_path(icon_path: &str) -> bool {
    let normalized = normalize_windows_path_for_compare(icon_path);
    normalized.contains(r"\microsoft\installer\")
}

fn should_repair_shortcut_icon(
    icon_path: &str,
    icon_index: i32,
    target_exe: &Path,
    icon_path_exists: bool,
    force_refresh: bool,
) -> bool {
    let trimmed = icon_path.trim();
    if is_msi_installer_icon_cache_path(trimmed) {
        return true;
    }
    if trimmed.is_empty() {
        return force_refresh;
    }
    if windows_paths_match_ci(Path::new(trimmed), target_exe) {
        return icon_index != 0 || force_refresh;
    }
    !icon_path_exists
}

/// Reads the target executable path and icon location from an existing Windows `.lnk` shortcut.
pub fn read_windows_shortcut_icon_info(
    shortcut_path: &Path,
) -> Result<WindowsShortcutIconInfo, String> {
    let _com = ComGuard::init()
        .ok_or_else(|| "Could not initialize Windows COM for shortcut inspection.".to_string())?;
    let (link, _persist) = load_shell_link(shortcut_path)?;
    let target_path = get_shell_link_target_path(&link)?;
    let (icon_path, icon_index) = get_shell_link_icon_location(&link)?;
    Ok(WindowsShortcutIconInfo {
        target_path,
        icon_path,
        icon_index,
    })
}

/// Repairs a Windows `.lnk` shortcut's icon location in place when it targets `target_exe`
/// and points to a volatile MSI Installer icon cache, missing icon file, or needs a post-update refresh.
///
/// Preserves existing shortcut metadata (such as `System.AppUserModel.ID`, arguments, working
/// directory, and taskbar pin bindings). Returns `Ok(true)` when the shortcut was updated on disk.
pub fn repair_windows_shortcut_icon_in_place(
    shortcut_path: &Path,
    target_exe: &Path,
    force_refresh: bool,
) -> Result<bool, String> {
    if shortcut_path.as_os_str().is_empty() || target_exe.as_os_str().is_empty() {
        return Ok(false);
    }

    let _com = ComGuard::init()
        .ok_or_else(|| "Could not initialize Windows COM for shortcut repair.".to_string())?;
    let (link, persist) = load_shell_link(shortcut_path)?;
    let link_target = get_shell_link_target_path(&link)?;
    if !windows_paths_match_ci(&link_target, target_exe) {
        return Ok(false);
    }

    let (icon_path, icon_index) = get_shell_link_icon_location(&link)?;
    let trimmed_icon = icon_path.trim();
    let icon_path_exists = !trimmed_icon.is_empty()
        && (trimmed_icon.contains('%') || Path::new(trimmed_icon).is_file());
    if !should_repair_shortcut_icon(
        &icon_path,
        icon_index,
        target_exe,
        icon_path_exists,
        force_refresh,
    ) {
        return Ok(false);
    }

    set_shell_link_icon_location(&link, target_exe)?;
    save_persist_file(&persist, shortcut_path)?;
    notify_shell_item_updated(shortcut_path);
    Ok(true)
}

/// Creates or overwrites a Windows Explorer `.lnk` shortcut pointing to `spec.target_path`.
pub fn create_desktop_shortcut(spec: WindowsShortcutSpec<'_>) -> Result<(), String> {
    if spec.shortcut_path.as_os_str().is_empty() || spec.target_path.as_os_str().is_empty() {
        return Err("Shortcut path and target executable path must be non-empty.".to_string());
    }
    if let Some(parent) = spec
        .shortcut_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
    {
        std::fs::create_dir_all(parent).map_err(|err| {
            format!(
                "Could not prepare shortcut folder `{}`: {err}",
                parent.display()
            )
        })?;
    }

    let _com = ComGuard::init()
        .ok_or_else(|| "Could not initialize Windows COM for shortcut creation.".to_string())?;
    let link = create_shell_link()?;
    configure_shell_link(&link, spec)?;
    save_shell_link(&link, spec.shortcut_path)?;
    notify_shell_item_updated(spec.shortcut_path);
    Ok(())
}

struct RegKeyGuard(*mut std::ffi::c_void);

impl Drop for RegKeyGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: `self.0` is an open `HKEY` handle returned by `RegCreateKeyExW` or `RegOpenKeyExW`.
            unsafe {
                RegCloseKey(self.0);
            }
        }
    }
}

fn validate_reg_text(text: &str, label: &str, allow_empty: bool) -> Result<(), String> {
    if !allow_empty && text.trim().is_empty() {
        return Err(format!("Registry {label} must not be empty."));
    }
    if text.chars().any(|c| matches!(c, '\0' | '\r' | '\n')) {
        return Err(format!(
            "Registry {label} contains invalid control characters."
        ));
    }
    if text.chars().count() > MAX_REG_STRING_CHARS {
        return Err(format!(
            "Registry {label} exceeds maximum length ({MAX_REG_STRING_CHARS} characters)."
        ));
    }
    Ok(())
}

/// Writes a `REG_SZ` string value under `HKEY_CURRENT_USER\<subkey>`, creating the subkey if needed.
pub fn set_hkcu_reg_sz(subkey: &str, value_name: &str, value: &str) -> Result<(), String> {
    validate_reg_text(subkey, "subkey", false)?;
    validate_reg_text(value_name, "value name", false)?;
    validate_reg_text(value, "value", true)?;

    let subkey_wide = str_to_wide_null(subkey);
    let name_wide = str_to_wide_null(value_name);
    let data_wide = str_to_wide_null(value);
    let byte_len = u32::try_from(data_wide.len().saturating_mul(2))
        .map_err(|_| "Registry string byte length overflow.".to_string())?;

    let mut raw_key: *mut std::ffi::c_void = std::ptr::null_mut();
    // SAFETY: `HKEY_CURRENT_USER` is a valid predefined root key, `subkey_wide` is NUL-terminated UTF-16,
    // and `raw_key` receives an owned `HKEY` handle closed on drop via `RegKeyGuard`.
    let open_status = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            subkey_wide.as_ptr(),
            0,
            std::ptr::null_mut(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            std::ptr::null(),
            &mut raw_key,
            std::ptr::null_mut(),
        )
    };
    if open_status != ERROR_SUCCESS || raw_key.is_null() {
        return Err(format!(
            "Could not open or create HKCU\\{subkey} (Win32 error {open_status})."
        ));
    }
    let _guard = RegKeyGuard(raw_key);

    // SAFETY: `raw_key` is open with `KEY_SET_VALUE`, `name_wide` is NUL-terminated UTF-16,
    // and `data_wide` holds `byte_len` bytes of NUL-terminated UTF-16LE `REG_SZ` data.
    let set_status = unsafe {
        RegSetValueExW(
            raw_key,
            name_wide.as_ptr(),
            0,
            REG_SZ,
            data_wide.as_ptr().cast::<u8>(),
            byte_len,
        )
    };
    if set_status != ERROR_SUCCESS {
        return Err(format!(
            "Could not write registry value `{value_name}` under HKCU\\{subkey} (Win32 error {set_status})."
        ));
    }
    Ok(())
}

/// Deletes `value_name` from `HKEY_CURRENT_USER\<subkey>`, returning `Ok(true)` if removed or `Ok(false)` if absent.
pub fn delete_hkcu_reg_value(subkey: &str, value_name: &str) -> Result<bool, String> {
    validate_reg_text(subkey, "subkey", false)?;
    validate_reg_text(value_name, "value name", false)?;

    let subkey_wide = str_to_wide_null(subkey);
    let name_wide = str_to_wide_null(value_name);
    let mut raw_key: *mut std::ffi::c_void = std::ptr::null_mut();
    // SAFETY: `HKEY_CURRENT_USER` is a valid root key and `subkey_wide` is NUL-terminated UTF-16.
    let open_status = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            subkey_wide.as_ptr(),
            0,
            KEY_SET_VALUE,
            &mut raw_key,
        )
    };
    if open_status == ERROR_FILE_NOT_FOUND {
        return Ok(false);
    }
    if open_status != ERROR_SUCCESS || raw_key.is_null() {
        return Err(format!(
            "Could not open HKCU\\{subkey} (Win32 error {open_status})."
        ));
    }
    let _guard = RegKeyGuard(raw_key);

    // SAFETY: `raw_key` is open with `KEY_SET_VALUE` and `name_wide` is NUL-terminated UTF-16.
    let del_status = unsafe { RegDeleteValueW(raw_key, name_wide.as_ptr()) };
    match del_status {
        ERROR_SUCCESS => Ok(true),
        ERROR_FILE_NOT_FOUND => Ok(false),
        other => Err(format!(
            "Could not delete registry value `{value_name}` from HKCU\\{subkey} (Win32 error {other})."
        )),
    }
}

/// Reads a `REG_SZ` or `REG_EXPAND_SZ` string value from `HKEY_CURRENT_USER\<subkey>`, returning `Ok(None)` if absent.
pub fn read_hkcu_reg_sz(subkey: &str, value_name: &str) -> Result<Option<String>, String> {
    read_reg_sz(HKEY_CURRENT_USER, "HKCU", subkey, value_name)
}

/// Reads a `REG_SZ` or `REG_EXPAND_SZ` string value from `HKEY_LOCAL_MACHINE\<subkey>`, returning `Ok(None)` if absent.
pub fn read_hklm_reg_sz(subkey: &str, value_name: &str) -> Result<Option<String>, String> {
    read_reg_sz(HKEY_LOCAL_MACHINE, "HKLM", subkey, value_name)
}

fn read_reg_sz(
    root: *mut std::ffi::c_void,
    root_label: &str,
    subkey: &str,
    value_name: &str,
) -> Result<Option<String>, String> {
    validate_reg_text(subkey, "subkey", false)?;
    validate_reg_text(value_name, "value name", false)?;

    let subkey_wide = str_to_wide_null(subkey);
    let name_wide = str_to_wide_null(value_name);
    let mut raw_key: *mut std::ffi::c_void = std::ptr::null_mut();
    // SAFETY: `root` is a valid predefined hive key (`HKEY_CURRENT_USER` or `HKEY_LOCAL_MACHINE`)
    // and `subkey_wide` is NUL-terminated UTF-16.
    let open_status =
        unsafe { RegOpenKeyExW(root, subkey_wide.as_ptr(), 0, KEY_QUERY_VALUE, &mut raw_key) };
    if open_status == ERROR_FILE_NOT_FOUND {
        return Ok(None);
    }
    if open_status != ERROR_SUCCESS || raw_key.is_null() {
        return Err(format!(
            "Could not open {root_label}\\{subkey} (Win32 error {open_status})."
        ));
    }
    let _guard = RegKeyGuard(raw_key);

    let mut reg_type: u32 = 0;
    let mut byte_len: u32 = 0;
    // SAFETY: Passing `lp_data = null` with non-null `lpcb_data` queries the value type and byte length per Win32 docs.
    let probe_status = unsafe {
        RegQueryValueExW(
            raw_key,
            name_wide.as_ptr(),
            std::ptr::null_mut(),
            &mut reg_type,
            std::ptr::null_mut(),
            &mut byte_len,
        )
    };
    if probe_status == ERROR_FILE_NOT_FOUND {
        return Ok(None);
    }
    if probe_status != ERROR_SUCCESS {
        return Err(format!(
            "Could not query registry value `{value_name}` under {root_label}\\{subkey} (Win32 error {probe_status})."
        ));
    }
    if reg_type != REG_SZ && reg_type != REG_EXPAND_SZ {
        return Err(format!(
            "Registry value `{value_name}` under {root_label}\\{subkey} has unsupported type {reg_type}."
        ));
    }
    if byte_len == 0 {
        return Ok(Some(String::new()));
    }
    if (byte_len as usize) > MAX_REG_STRING_BYTES {
        return Err(format!(
            "Registry value `{value_name}` under {root_label}\\{subkey} exceeds maximum size ({MAX_REG_STRING_BYTES} bytes)."
        ));
    }

    let mut buf = vec![0_u8; byte_len as usize];
    let mut actual_len = byte_len;
    // SAFETY: `buf` has `actual_len` writable bytes and remains alive for `RegQueryValueExW`.
    let read_status = unsafe {
        RegQueryValueExW(
            raw_key,
            name_wide.as_ptr(),
            std::ptr::null_mut(),
            &mut reg_type,
            buf.as_mut_ptr(),
            &mut actual_len,
        )
    };
    if read_status == ERROR_FILE_NOT_FOUND {
        return Ok(None);
    }
    if read_status != ERROR_SUCCESS {
        return Err(format!(
            "Could not read registry value `{value_name}` under {root_label}\\{subkey} (Win32 error {read_status})."
        ));
    }
    if reg_type != REG_SZ && reg_type != REG_EXPAND_SZ {
        return Err(format!(
            "Registry value `{value_name}` under {root_label}\\{subkey} changed to unsupported type {reg_type}."
        ));
    }

    let bounded_len = (actual_len as usize).min(buf.len());
    let (pairs, _) = buf[..bounded_len].as_chunks::<2>();
    let mut units = Vec::with_capacity(pairs.len());
    for &[lo, hi] in pairs {
        let unit = u16::from_le_bytes([lo, hi]);
        if unit == 0 {
            break;
        }
        units.push(unit);
    }
    Ok(Some(String::from_utf16_lossy(&units)))
}

/// Assigns the process's explicit Windows AppUserModelID for taskbar grouping and shortcut matching.
pub fn set_app_user_model_id(aumid: &str) -> Result<(), String> {
    if aumid.is_empty()
        || aumid.chars().count() > MAX_AUMID_CHARS
        || aumid.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return Err(
            "AppUserModelID is empty, too long, or contains invalid characters.".to_string(),
        );
    }
    let wide = str_to_wide_null(aumid);
    // SAFETY: `wide` is a valid NUL-terminated UTF-16 string living for the duration of the call.
    let hr = unsafe { SetCurrentProcessExplicitAppUserModelID(wide.as_ptr()) };
    if hr < 0 {
        return Err(format!(
            "SetCurrentProcessExplicitAppUserModelID failed (HRESULT 0x{hr:08x})."
        ));
    }
    Ok(())
}

struct WinHandleGuard(*mut std::ffi::c_void);

// SAFETY: A Win32 kernel pipe handle has no thread affinity for read/write/connect/close operations
// when exclusively owned by a single thread at a time.
unsafe impl Send for WinHandleGuard {}

impl Drop for WinHandleGuard {
    fn drop(&mut self) {
        if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
            // SAFETY: `self.0` is a valid owned Win32 kernel handle.
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

fn build_open_file_pipe_name(instance_key: &str) -> Result<String, String> {
    let valid = !instance_key.is_empty()
        && instance_key.len() <= MAX_IPC_KEY_CHARS
        && instance_key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if !valid {
        return Err("Invalid single-instance pipe key.".to_string());
    }
    Ok(format!(r"\\.\pipe\PaperCraft-OpenFile-{instance_key}"))
}

fn encode_ipc_paths(paths: &[PathBuf]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut count = 0usize;
    for path in paths {
        if count >= MAX_IPC_PATHS {
            break;
        }
        let text = path.to_string_lossy();
        let trimmed = text.trim();
        if trimmed.is_empty() || trimmed.chars().any(|c| matches!(c, '\0' | '\r' | '\n')) {
            continue;
        }
        let needed = trimmed.len().saturating_add(usize::from(!out.is_empty()));
        if out.len().saturating_add(needed) > MAX_IPC_PAYLOAD_BYTES {
            break;
        }
        if !out.is_empty() {
            out.push(b'\n');
        }
        out.extend_from_slice(trimmed.as_bytes());
        count += 1;
    }
    out
}

fn decode_ipc_paths(payload: &[u8]) -> Vec<PathBuf> {
    let Ok(text) = std::str::from_utf8(payload) else {
        return Vec::new();
    };
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.contains('\0'))
        .take(MAX_IPC_PATHS)
        .map(PathBuf::from)
        .collect()
}

fn open_pipe_client(pipe_name_wide: &[u16]) -> Option<WinHandleGuard> {
    for attempt in 0..2 {
        // SAFETY: `pipe_name_wide` is NUL-terminated UTF-16 and all optional pointers are null.
        let handle = unsafe {
            CreateFileW(
                pipe_name_wide.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                0,
                std::ptr::null(),
                OPEN_EXISTING,
                0,
                std::ptr::null_mut(),
            )
        };
        if !handle.is_null() && handle != INVALID_HANDLE_VALUE {
            return Some(WinHandleGuard(handle));
        }
        // SAFETY: `GetLastError` reads the calling thread's Win32 error code.
        let err = unsafe { GetLastError() };
        if attempt == 0 && err == ERROR_PIPE_BUSY {
            // SAFETY: `pipe_name_wide` is NUL-terminated UTF-16.
            let _ = unsafe { WaitNamedPipeW(pipe_name_wide.as_ptr(), 500) };
            continue;
        }
        return None;
    }
    None
}

fn write_all_handle(handle: *mut std::ffi::c_void, bytes: &[u8]) -> bool {
    let Ok(len) = u32::try_from(bytes.len()) else {
        return false;
    };
    let mut written: u32 = 0;
    // SAFETY: `handle` is an open pipe handle and `bytes` is valid for `len` bytes.
    let ok = unsafe {
        WriteFile(
            handle,
            bytes.as_ptr(),
            len,
            &mut written,
            std::ptr::null_mut(),
        )
    };
    ok != 0 && written == len
}

/// Attempts to forward file-open paths to an already running PaperCraft instance sharing `instance_key`.
#[must_use]
pub fn try_send_open_files_to_running_instance(instance_key: &str, paths: &[PathBuf]) -> bool {
    let payload = encode_ipc_paths(paths);
    if payload.is_empty() {
        return false;
    }
    let Ok(pipe_name) = build_open_file_pipe_name(instance_key) else {
        return false;
    };
    let pipe_name_wide = str_to_wide_null(&pipe_name);
    let Some(handle) = open_pipe_client(&pipe_name_wide) else {
        return false;
    };
    if !write_all_handle(handle.0, &payload) {
        return false;
    }
    // SAFETY: `handle.0` is an open pipe handle.
    let _ = unsafe { FlushFileBuffers(handle.0) };
    let mut ack = [0_u8; 2];
    let mut read_n: u32 = 0;
    // SAFETY: `handle.0` is an open pipe handle and `ack` has capacity for 2 bytes.
    let ok = unsafe {
        ReadFile(
            handle.0,
            ack.as_mut_ptr(),
            ack.len() as u32,
            &mut read_n,
            std::ptr::null_mut(),
        )
    };
    ok != 0 && read_n as usize == IPC_ACK_BYTES.len() && ack == IPC_ACK_BYTES
}

struct SharedEventHandle(*mut std::ffi::c_void);

// SAFETY: Win32 event kernel objects support concurrent `SetEvent` / `WaitForMultipleObjects`
// across threads and are closed once when the last owning `Arc` is dropped.
unsafe impl Send for SharedEventHandle {}
// SAFETY: See `Send` impl above; `SharedEventHandle` only exposes thread-safe Win32 event waits/signals.
unsafe impl Sync for SharedEventHandle {}

impl SharedEventHandle {
    fn new_manual_reset() -> Option<Self> {
        // SAFETY: Creating an unnamed manual-reset initially non-signaled Win32 event uses no pointers.
        let handle = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
        (!handle.is_null() && handle != INVALID_HANDLE_VALUE).then_some(Self(handle))
    }

    fn signal(&self) {
        // SAFETY: `self.0` is a live owned Win32 event handle.
        unsafe {
            let _ = SetEvent(self.0);
        }
    }
}

impl Drop for SharedEventHandle {
    fn drop(&mut self) {
        if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
            // SAFETY: `self.0` is a valid owned Win32 event handle closed once on final drop.
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

enum OverlappedWait {
    Completed(u32),
    Stopped,
    Failed,
}

fn wait_overlapped_or_stop(
    pipe: *mut std::ffi::c_void,
    ov: &mut OVERLAPPED,
    io_event: *mut std::ffi::c_void,
    stop_event: *mut std::ffi::c_void,
    timeout_ms: u32,
) -> OverlappedWait {
    let handles = [io_event, stop_event];
    // SAFETY: `handles` contains two valid live Win32 event handles (`io_event` and `stop_event`).
    let wait = unsafe { WaitForMultipleObjects(2, handles.as_ptr(), 0, timeout_ms) };
    if wait == WAIT_OBJECT_0 {
        let mut transferred: u32 = 0;
        // SAFETY: `pipe` is an overlapped pipe handle and `io_event` signaled I/O completion for `ov`.
        let ok = unsafe { GetOverlappedResult(pipe, ov, &mut transferred, 0) };
        if ok != 0 {
            OverlappedWait::Completed(transferred)
        } else {
            OverlappedWait::Failed
        }
    } else {
        // Cancel pending overlapped I/O and wait for kernel completion before `ov` or any associated
        // buffer goes out of scope so the OS never writes into freed stack/heap memory.
        // SAFETY: `pipe` is owned by the calling worker thread and `ov` stays alive through `GetOverlappedResult`.
        unsafe {
            let _ = CancelIo(pipe);
            let mut ignored: u32 = 0;
            let _ = GetOverlappedResult(pipe, ov, &mut ignored, 1);
        }
        if wait == WAIT_OBJECT_0 + 1 {
            OverlappedWait::Stopped
        } else {
            OverlappedWait::Failed
        }
    }
}

fn write_all_overlapped(
    pipe: *mut std::ffi::c_void,
    bytes: &[u8],
    io_event: *mut std::ffi::c_void,
    stop_event: *mut std::ffi::c_void,
) -> bool {
    let Ok(len) = u32::try_from(bytes.len()) else {
        return false;
    };
    // SAFETY: `io_event` is a valid manual-reset Win32 event owned by the worker thread.
    unsafe {
        let _ = ResetEvent(io_event);
    }
    let mut ov = OVERLAPPED {
        internal: 0,
        internal_high: 0,
        offset: 0,
        offset_high: 0,
        h_event: io_event,
    };
    let mut written: u32 = 0;
    // SAFETY: `pipe` is an open overlapped pipe handle, `bytes` is valid for `len` bytes, and `ov`
    // remains alive until either synchronous completion or `wait_overlapped_or_stop` completes/cancels I/O.
    let ok = unsafe {
        WriteFile(
            pipe,
            bytes.as_ptr(),
            len,
            &mut written,
            std::ptr::from_mut(&mut ov).cast::<std::ffi::c_void>(),
        )
    };
    if ok != 0 {
        return written == len;
    }
    // SAFETY: `GetLastError` reads the calling thread's error state after `WriteFile`.
    if unsafe { GetLastError() } != ERROR_IO_PENDING {
        return false;
    }
    matches!(
        wait_overlapped_or_stop(pipe, &mut ov, io_event, stop_event, IPC_IO_TIMEOUT_MS),
        OverlappedWait::Completed(n) if n == len
    )
}

/// Local-only single-instance named pipe listener receiving OS file-open requests.
pub struct SingleInstancePipeServer {
    stop: Arc<AtomicBool>,
    stop_event: Arc<SharedEventHandle>,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl SingleInstancePipeServer {
    /// Creates and starts the local named pipe server for `instance_key`, returning `None` if already owned.
    #[must_use]
    pub fn start(
        instance_key: &str,
        on_files: Arc<dyn Fn(Vec<PathBuf>) + Send + Sync>,
    ) -> Option<Self> {
        let pipe_name = build_open_file_pipe_name(instance_key).ok()?;
        let stop_event = Arc::new(SharedEventHandle::new_manual_reset()?);
        let io_event = SharedEventHandle::new_manual_reset()?;
        let pipe_name_wide = str_to_wide_null(&pipe_name);
        // SAFETY: `pipe_name_wide` is NUL-terminated UTF-16; `FILE_FLAG_FIRST_PIPE_INSTANCE` enforces
        // exclusive ownership, `FILE_FLAG_OVERLAPPED` allows deterministic cancellation on shutdown,
        // and `PIPE_REJECT_REMOTE_CLIENTS` restricts access to local processes only.
        let handle = unsafe {
            CreateNamedPipeW(
                pipe_name_wide.as_ptr(),
                PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE | FILE_FLAG_OVERLAPPED,
                PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                4096,
                MAX_IPC_PAYLOAD_BYTES as u32,
                1000,
                std::ptr::null(),
            )
        };
        if handle.is_null() || handle == INVALID_HANDLE_VALUE {
            return None;
        }
        let guard = WinHandleGuard(handle);
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop);
        let thread_stop_event = Arc::clone(&stop_event);
        let worker = std::thread::Builder::new()
            .name("papercraft-open-file-ipc".to_string())
            .spawn(move || {
                run_open_file_pipe_loop(guard, io_event, thread_stop_event, thread_stop, on_files)
            })
            .ok()?;
        Some(Self {
            stop,
            stop_event,
            worker: Some(worker),
        })
    }
}

enum PipeAcceptStatus {
    Connected,
    Retry,
    Stopped,
}

fn accept_pipe_client(
    pipe: *mut std::ffi::c_void,
    io_event: *mut std::ffi::c_void,
    stop_event: *mut std::ffi::c_void,
) -> PipeAcceptStatus {
    // SAFETY: `io_event` is a valid manual-reset Win32 event owned exclusively by this worker thread.
    unsafe {
        let _ = ResetEvent(io_event);
    }
    let mut connect_ov = OVERLAPPED {
        internal: 0,
        internal_high: 0,
        offset: 0,
        offset_high: 0,
        h_event: io_event,
    };
    // SAFETY: `pipe` is an exclusively owned overlapped message-mode named pipe server handle,
    // and `connect_ov` remains alive until synchronous completion or `wait_overlapped_or_stop`.
    let connected = unsafe {
        ConnectNamedPipe(
            pipe,
            std::ptr::from_mut(&mut connect_ov).cast::<std::ffi::c_void>(),
        )
    };
    if connected != 0 {
        return PipeAcceptStatus::Connected;
    }
    // SAFETY: `GetLastError` reads the calling thread's error state after `ConnectNamedPipe`.
    let err = unsafe { GetLastError() };
    if err == ERROR_PIPE_CONNECTED {
        return PipeAcceptStatus::Connected;
    }
    if err != ERROR_IO_PENDING {
        return PipeAcceptStatus::Retry;
    }
    match wait_overlapped_or_stop(pipe, &mut connect_ov, io_event, stop_event, INFINITE) {
        OverlappedWait::Completed(_) => PipeAcceptStatus::Connected,
        OverlappedWait::Stopped => PipeAcceptStatus::Stopped,
        OverlappedWait::Failed => PipeAcceptStatus::Retry,
    }
}

fn read_pipe_message(
    pipe: *mut std::ffi::c_void,
    buf: &mut [u8],
    io_event: *mut std::ffi::c_void,
    stop_event: *mut std::ffi::c_void,
) -> OverlappedWait {
    let Ok(buf_len) = u32::try_from(buf.len()) else {
        return OverlappedWait::Failed;
    };
    // SAFETY: `io_event` is a valid manual-reset Win32 event owned exclusively by this worker thread.
    unsafe {
        let _ = ResetEvent(io_event);
    }
    let mut read_ov = OVERLAPPED {
        internal: 0,
        internal_high: 0,
        offset: 0,
        offset_high: 0,
        h_event: io_event,
    };
    let mut read_n: u32 = 0;
    // SAFETY: `pipe` is a connected overlapped message-mode pipe and `buf` holds `buf_len` bytes
    // through completion or cancellation in `wait_overlapped_or_stop`.
    let read_ok = unsafe {
        ReadFile(
            pipe,
            buf.as_mut_ptr(),
            buf_len,
            &mut read_n,
            std::ptr::from_mut(&mut read_ov).cast::<std::ffi::c_void>(),
        )
    };
    if read_ok != 0 {
        return OverlappedWait::Completed(read_n);
    }
    // SAFETY: `GetLastError` reads the calling thread's error state after `ReadFile`.
    if unsafe { GetLastError() } != ERROR_IO_PENDING {
        return OverlappedWait::Failed;
    }
    wait_overlapped_or_stop(pipe, &mut read_ov, io_event, stop_event, IPC_IO_TIMEOUT_MS)
}

fn run_open_file_pipe_loop(
    pipe: WinHandleGuard,
    io_event: SharedEventHandle,
    stop_event: Arc<SharedEventHandle>,
    stop: Arc<AtomicBool>,
    on_files: Arc<dyn Fn(Vec<PathBuf>) + Send + Sync>,
) {
    let mut buf = vec![0_u8; MAX_IPC_PAYLOAD_BYTES];
    while !stop.load(Ordering::Acquire) {
        match accept_pipe_client(pipe.0, io_event.0, stop_event.0) {
            PipeAcceptStatus::Connected => {}
            PipeAcceptStatus::Stopped => break,
            PipeAcceptStatus::Retry => {
                if stop.load(Ordering::Acquire) {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
                continue;
            }
        }
        if stop.load(Ordering::Acquire) {
            // SAFETY: `pipe.0` is connected and owned by this loop.
            let _ = unsafe { DisconnectNamedPipe(pipe.0) };
            break;
        }

        let bytes_read = match read_pipe_message(pipe.0, &mut buf, io_event.0, stop_event.0) {
            OverlappedWait::Completed(n) => Some(n),
            OverlappedWait::Stopped => {
                // SAFETY: `pipe.0` is connected and owned by this loop.
                let _ = unsafe { DisconnectNamedPipe(pipe.0) };
                break;
            }
            OverlappedWait::Failed => None,
        };

        if let Some(n) = bytes_read
            && n > 0
        {
            let paths = decode_ipc_paths(&buf[..(n as usize).min(buf.len())]);
            if write_all_overlapped(pipe.0, IPC_ACK_BYTES, io_event.0, stop_event.0)
                && !stop.load(Ordering::Acquire)
            {
                // SAFETY: `pipe.0` is connected and owned by this loop.
                let _ = unsafe { FlushFileBuffers(pipe.0) };
            }
            // SAFETY: `pipe.0` is connected and owned by this loop.
            let _ = unsafe { DisconnectNamedPipe(pipe.0) };
            if !paths.is_empty() && !stop.load(Ordering::Acquire) {
                on_files(paths);
            }
        } else {
            // SAFETY: `pipe.0` is connected and owned by this loop.
            let _ = unsafe { DisconnectNamedPipe(pipe.0) };
        }
    }
}

impl Drop for SingleInstancePipeServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        self.stop_event.signal();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

/// Opens the native Windows Explorer folder picker dialog and returns the selected directory, if confirmed.
pub fn pick_folder(title: &str, initial_dir: Option<&Path>) -> Option<PathBuf> {
    let _com = ComGuard::init()?;
    let dialog = create_file_open_dialog()?;
    if !configure_folder_dialog(&dialog, title, initial_dir) {
        return None;
    }
    // SAFETY: `GetActiveWindow` takes no pointers; `IModalWindow::Show` is slot 3 and `GetResult` is slot 20.
    let result_item = unsafe {
        let owner = GetActiveWindow();
        let show: unsafe extern "system" fn(*mut std::ffi::c_void, *mut std::ffi::c_void) -> i32 =
            std::mem::transmute(dialog.vtable_slot(VTBL_IMODAL_WINDOW_SHOW));
        if show(dialog.ptr, owner) < 0 {
            return None;
        }
        let mut item_raw: *mut std::ffi::c_void = std::ptr::null_mut();
        let get_result: unsafe extern "system" fn(
            *mut std::ffi::c_void,
            *mut *mut std::ffi::c_void,
        ) -> i32 = std::mem::transmute(dialog.vtable_slot(VTBL_IFILE_DIALOG_GET_RESULT));
        if get_result(dialog.ptr, &mut item_raw) < 0 || item_raw.is_null() {
            return None;
        }
        ComObject { ptr: item_raw }
    };
    read_shell_item_path(&result_item)
}

/// Queries available free disk space in bytes for the volume containing `path` (or its longest
/// existing ancestor directory) via `GetDiskFreeSpaceExW`.
#[must_use]
pub fn available_disk_space_bytes(path: &Path) -> Option<u64> {
    let probe = if path.exists() {
        path.to_path_buf()
    } else {
        path.ancestors()
            .find(|anc| !anc.as_os_str().is_empty() && anc.exists())?
            .to_path_buf()
    };
    let wide: Vec<u16> = std::os::windows::ffi::OsStrExt::encode_wide(probe.as_os_str())
        .chain(std::iter::once(0))
        .collect();
    let mut free_available: u64 = 0;
    let mut total_bytes: u64 = 0;
    let mut total_free: u64 = 0;
    // SAFETY: `wide` is NUL-terminated UTF-16 and output pointers are valid aligned `u64` locals.
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &mut free_available,
            &mut total_bytes,
            &mut total_free,
        )
    };
    (ok != 0).then_some(free_available)
}

struct ClipboardGuard;

impl Drop for ClipboardGuard {
    fn drop(&mut self) {
        // SAFETY: `ClipboardGuard` is created only after `OpenClipboard` succeeded on this thread.
        unsafe {
            CloseClipboard();
        }
    }
}

fn copy_clipboard_hglobal_bytes(format: u32) -> Option<Vec<u8>> {
    // SAFETY: Caller holds an open clipboard via `ClipboardGuard` on the current thread.
    unsafe {
        if IsClipboardFormatAvailable(format) == 0 {
            return None;
        }
        let handle = GetClipboardData(format);
        if handle.is_null() {
            return None;
        }
        let size = GlobalSize(handle);
        if size == 0 || size > MAX_CLIPBOARD_IMAGE_BYTES {
            return None;
        }
        let ptr = GlobalLock(handle);
        if ptr.is_null() {
            return None;
        }
        let bytes = std::slice::from_raw_parts(ptr.cast::<u8>(), size).to_vec();
        GlobalUnlock(handle);
        Some(bytes)
    }
}

fn read_clipboard_registered_image(name: &str, magic: &[u8]) -> Option<Vec<u8>> {
    let wide = str_to_wide_null(name);
    // SAFETY: `wide` is a NUL-terminated UTF-16 string valid for this call.
    let fmt = unsafe { RegisterClipboardFormatW(wide.as_ptr()) };
    if fmt == 0 {
        return None;
    }
    let bytes = copy_clipboard_hglobal_bytes(fmt)?;
    if !bytes.starts_with(magic) {
        return None;
    }
    Some(if magic == b"\x89PNG\r\n\x1a\n" {
        trim_png_trailing_bytes(bytes)
    } else {
        bytes
    })
}

fn read_clipboard_webp_format(name: &str) -> Option<Vec<u8>> {
    let wide = str_to_wide_null(name);
    // SAFETY: `wide` is a NUL-terminated UTF-16 string valid for this call.
    let fmt = unsafe { RegisterClipboardFormatW(wide.as_ptr()) };
    if fmt == 0 {
        return None;
    }
    let bytes = copy_clipboard_hglobal_bytes(fmt)?;
    (bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP").then_some(bytes)
}

fn read_clipboard_svg_format(name: &str) -> Option<Vec<u8>> {
    let wide = str_to_wide_null(name);
    // SAFETY: `wide` is a NUL-terminated UTF-16 string valid for this call.
    let fmt = unsafe { RegisterClipboardFormatW(wide.as_ptr()) };
    if fmt == 0 {
        return None;
    }
    let mut bytes = copy_clipboard_hglobal_bytes(fmt)?;
    while bytes
        .last()
        .is_some_and(|byte| *byte == 0 || byte.is_ascii_whitespace())
    {
        bytes.pop();
    }
    let head = &bytes[..bytes.len().min(4096)];
    std::str::from_utf8(head)
        .ok()?
        .contains("<svg")
        .then_some(bytes)
}

fn read_clipboard_hdrop_images() -> Vec<PathBuf> {
    let mut out = Vec::new();
    // SAFETY: Caller holds an open clipboard via `ClipboardGuard` on the current thread.
    unsafe {
        if IsClipboardFormatAvailable(CF_HDROP) == 0 {
            return out;
        }
        let h_drop = GetClipboardData(CF_HDROP);
        if h_drop.is_null() {
            return out;
        }
        let count = DragQueryFileW(h_drop, u32::MAX, std::ptr::null_mut(), 0);
        for index in 0..count.min(64) {
            let needed = DragQueryFileW(h_drop, index, std::ptr::null_mut(), 0);
            if needed == 0 || needed > 32_768 {
                continue;
            }
            let mut buf = vec![0_u16; needed as usize + 1];
            let copied = DragQueryFileW(h_drop, index, buf.as_mut_ptr(), buf.len() as u32);
            if copied == 0 {
                continue;
            }
            let path = PathBuf::from(String::from_utf16_lossy(&buf[..copied as usize]));
            if path.is_file() && is_supported_image_extension(&path) {
                out.push(path);
            }
        }
    }
    out
}

fn try_open_clipboard_once() -> bool {
    // SAFETY: `GetActiveWindow` takes no pointers; `OpenClipboard` accepts an HWND or null.
    unsafe {
        let hwnd = GetActiveWindow();
        if OpenClipboard(hwnd) != 0 {
            true
        } else {
            OpenClipboard(std::ptr::null_mut()) != 0
        }
    }
}

fn open_clipboard() -> Option<ClipboardGuard> {
    if try_open_clipboard_once() {
        return Some(ClipboardGuard);
    }
    std::thread::yield_now();
    try_open_clipboard_once().then_some(ClipboardGuard)
}

/// Reads plain UTF-16 text (`CF_UNICODETEXT`) from the Windows clipboard, if present.
pub fn read_clipboard_text() -> Option<String> {
    let _guard = open_clipboard()?;
    let bytes = copy_clipboard_hglobal_bytes(CF_UNICODETEXT)?;
    let (pairs, _) = bytes[..bytes.len().min(MAX_CLIPBOARD_TEXT_BYTES)].as_chunks::<2>();
    let mut units = Vec::with_capacity(pairs.len());
    for &[lo, hi] in pairs {
        let unit = u16::from_le_bytes([lo, hi]);
        if unit == 0 {
            break;
        }
        units.push(unit);
    }
    let text = String::from_utf16_lossy(&units)
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    (!text.is_empty()).then_some(text)
}

/// Writes UTF-16 text (`CF_UNICODETEXT`) onto the Windows clipboard.
pub fn write_clipboard_text(text: &str) -> bool {
    let Some(_guard) = open_clipboard() else {
        return false;
    };
    let mut wide: Vec<u16> = text
        .encode_utf16()
        .filter(|&c| c != 0)
        .take(MAX_CLIPBOARD_TEXT_BYTES / 2)
        .collect();
    wide.push(0);
    let byte_len = wide.len().saturating_mul(2);
    // SAFETY: Caller holds an open clipboard via `ClipboardGuard`; `GlobalAlloc` allocates
    // `byte_len` movable bytes that are copied while locked and transferred to Windows when
    // `SetClipboardData` succeeds (freed explicitly on failure).
    unsafe {
        if EmptyClipboard() == 0 {
            return false;
        }
        let hmem = GlobalAlloc(GMEM_MOVEABLE, byte_len);
        if hmem.is_null() {
            return false;
        }
        let ptr = GlobalLock(hmem);
        if ptr.is_null() {
            GlobalFree(hmem);
            return false;
        }
        let raw_bytes: Vec<u8> = wide.iter().flat_map(|u| u.to_le_bytes()).collect();
        std::ptr::copy_nonoverlapping(raw_bytes.as_ptr(), ptr.cast::<u8>(), raw_bytes.len());
        GlobalUnlock(hmem);
        if SetClipboardData(CF_UNICODETEXT, hmem).is_null() {
            GlobalFree(hmem);
            return false;
        }
    }
    true
}

/// Reads ordered candidate image payloads (`PNG`, `WebP`, `SVG`, `JPEG`, `GIF`, `TIFF`,
/// `CF_DIBV5`, `CF_DIB`, `CF_HDROP`) from the Windows clipboard so callers can fall back
/// cleanly if one provider format fails decoding.
pub fn read_clipboard_image_candidates() -> Vec<crate::ClipboardImage> {
    let Some(_guard) = open_clipboard() else {
        return Vec::new();
    };
    let mut out = Vec::new();

    for (name, magic) in [
        ("PNG", &b"\x89PNG\r\n\x1a\n"[..]),
        ("image/png", &b"\x89PNG\r\n\x1a\n"[..]),
        ("image/jpeg", &[0xFF, 0xD8, 0xFF][..]),
        ("JFIF", &[0xFF, 0xD8, 0xFF][..]),
        ("GIF", b"GIF89a"),
        ("GIF", b"GIF87a"),
        ("image/gif", b"GIF89a"),
        ("image/gif", b"GIF87a"),
        ("image/tiff", b"II*\x00"),
        ("image/tiff", b"MM\x00*"),
    ] {
        if let Some(bytes) = read_clipboard_registered_image(name, magic) {
            out.push(crate::ClipboardImage::EncodedBytes(bytes));
        }
    }
    if let Some(webp) = read_clipboard_webp_format("image/webp") {
        out.push(crate::ClipboardImage::EncodedBytes(webp));
    }
    for name in [
        "image/svg+xml",
        "SVG",
        "SVG Image",
        "Scalable Vector Graphics",
    ] {
        if let Some(svg) = read_clipboard_svg_format(name) {
            out.push(crate::ClipboardImage::EncodedBytes(svg));
        }
    }
    for format in [CF_DIBV5, CF_DIB] {
        if let Some(dib) = copy_clipboard_hglobal_bytes(format)
            && let Some(bmp) = dib_to_bmp_bytes(&dib)
        {
            out.push(crate::ClipboardImage::EncodedBytes(bmp));
        }
    }
    for path in read_clipboard_hdrop_images() {
        out.push(crate::ClipboardImage::FilePath(path));
    }
    out
}

/// Reads the highest-priority image payload (`PNG`, `CF_DIBV5`, `CF_DIB`, or `CF_HDROP`)
/// from the Windows clipboard.
pub fn read_clipboard_image() -> Option<crate::ClipboardImage> {
    read_clipboard_image_candidates().into_iter().next()
}

const WH_GETMESSAGE: i32 = 3;
const WH_CALLWNDPROC: i32 = 4;

fn to_raw_packet(info: &POINTER_PEN_INFO) -> RawPenPacket {
    RawPenPacket {
        pointer_id: info.pointer_info.pointer_id,
        pointer_flags: info.pointer_info.pointer_flags,
        pen_flags: info.pen_flags,
        pen_mask: info.pen_mask,
        pressure: info.pressure,
        rotation: info.rotation,
        tilt_x: info.tilt_x,
        tilt_y: info.tilt_y,
        pixel_x: info.pointer_info.pt_pixel_location.x,
        pixel_y: info.pointer_info.pt_pixel_location.y,
        dw_time: info.pointer_info.dw_time,
        button_change_type: info.pointer_info.button_change_type,
    }
}

fn read_pen_history(pointer_id: u32) -> Vec<RawPenPacket> {
    // SAFETY: `buf` is stack-allocated and zero-initialized; `GetPointerPenInfoHistory` writes at
    // most `MAX_HISTORY` entries into `buf` and returns non-zero on success.
    let history_packets = unsafe {
        let mut buf: [POINTER_PEN_INFO; MAX_HISTORY] = std::mem::zeroed();
        let mut count = MAX_HISTORY as u32;
        if GetPointerPenInfoHistory(pointer_id, &mut count, buf.as_mut_ptr()) != 0 && count > 0 {
            let n = (count as usize).min(MAX_HISTORY);
            // Windows returns history newest-first; reverse to deliver oldest-to-newest.
            Some(buf[..n].iter().rev().map(to_raw_packet).collect::<Vec<_>>())
        } else {
            None
        }
    };
    if let Some(pkts) = history_packets {
        return pkts;
    }

    // SAFETY: `info` is stack-allocated and zero-initialized and outlives the call.
    unsafe {
        let mut info: POINTER_PEN_INFO = std::mem::zeroed();
        if GetPointerPenInfo(pointer_id, &mut info) != 0 {
            vec![to_raw_packet(&info)]
        } else {
            Vec::new()
        }
    }
}

fn clear_active_pen() {
    BARREL_DOWN.store(false, Ordering::Relaxed);
    SECONDARY_BARREL_DOWN.store(false, Ordering::Relaxed);
    PRIORITY_BUTTON.store(0, Ordering::Relaxed);
    PEN_ID.store(NO_PEN, Ordering::Relaxed);
    PEN_IN_CONTACT.store(false, Ordering::Relaxed);
    if decode_pointer_kind(POINTER_KIND.load(Ordering::Relaxed)) == WinPointerKind::Pen {
        POINTER_KIND.store(
            encode_pointer_kind(WinPointerKind::Unknown),
            Ordering::Relaxed,
        );
    }
    PEN_END.store(0, Ordering::Relaxed);
    HAS_PEN_TIME.store(false, Ordering::Relaxed);
    let mut guard = SAMPLE_STATE.lock().unwrap_or_else(PoisonError::into_inner);
    guard.latest = None;
    guard.pressure_norm.on_proximity_exit();
}

fn is_vk_down(vk: i32) -> bool {
    // SAFETY: `GetKeyState` takes a virtual-key integer and reads thread key state with no pointers.
    unsafe { (GetKeyState(vk) as u16 & 0x8000) != 0 }
}

fn maybe_clear_stale_pen_on_mouse(msg_time_ms: u32) {
    // SAFETY: `GetMessageExtraInfo` reads thread-local metadata for the current queued message.
    let extra = unsafe { GetMessageExtraInfo() };
    let is_promoted = is_pointer_promoted_mouse_extra_info(extra);
    if is_promoted {
        return;
    }
    let pen_id = PEN_ID.load(Ordering::Relaxed);
    if pen_id == NO_PEN {
        POINTER_KIND.store(
            encode_pointer_kind(WinPointerKind::Mouse),
            Ordering::Relaxed,
        );
        return;
    }
    // SAFETY: `info` is stack-allocated and zero-initialized before querying `GetPointerPenInfo`.
    let os_alive = unsafe {
        let mut info: POINTER_PEN_INFO = std::mem::zeroed();
        GetPointerPenInfo(pen_id, &mut info) != 0
    };
    let elapsed = HAS_PEN_TIME
        .load(Ordering::Relaxed)
        .then(|| msg_time_ms.wrapping_sub(LAST_PEN_TIME_MS.load(Ordering::Relaxed)));
    if should_clear_stale_pen_on_mouse(true, is_promoted, os_alive, elapsed) {
        clear_active_pen();
        POINTER_KIND.store(
            encode_pointer_kind(WinPointerKind::Mouse),
            Ordering::Relaxed,
        );
    }
}

fn push_transition_bounded(guard: &mut SharedSamples, transition: WinTouchTransition) {
    if guard.transitions.len() >= MAX_QUEUED_SAMPLES {
        guard.transitions.pop_front();
    }
    guard.transitions.push_back(transition);
}

fn handle_message(message: u32, w_param: usize, read_history: bool, msg_time_ms: Option<u32>) {
    if !matches!(
        message,
        WM_POINTERDOWN
            | WM_POINTERUPDATE
            | WM_POINTERUP
            | WM_POINTERENTER
            | WM_POINTERLEAVE
            | WM_POINTERCAPTURECHANGED
    ) {
        return;
    }
    let pointer_id = (w_param & 0xFFFF) as u32;
    let mut pointer_type: u32 = 0;
    // SAFETY: `pointer_type` is a valid aligned `u32` out-pointer for `GetPointerType`.
    let type_ok = unsafe { GetPointerType(pointer_id, &mut pointer_type) != 0 };
    let active_pen_id = PEN_ID.load(Ordering::Relaxed);
    let effective_type = if type_ok {
        pointer_type
    } else if active_pen_id != NO_PEN
        && active_pen_id == pointer_id
        && matches!(
            message,
            WM_POINTERLEAVE | WM_POINTERUP | WM_POINTERCAPTURECHANGED
        )
    {
        POINTER_TYPE_PEN
    } else {
        return;
    };

    if effective_type == POINTER_TYPE_TOUCH {
        if active_pen_id == NO_PEN
            && matches!(message, WM_POINTERDOWN | WM_POINTERUPDATE | WM_POINTERENTER)
        {
            POINTER_KIND.store(
                encode_pointer_kind(WinPointerKind::Touch),
                Ordering::Relaxed,
            );
        }
        let msg_flags = ((w_param >> 16) & 0xFFFF) as u32;
        if let Some(tr) =
            classify_win_pointer_transition(message, POINTER_TYPE_TOUCH, pointer_id, msg_flags)
        {
            let mut guard = SAMPLE_STATE.lock().unwrap_or_else(PoisonError::into_inner);
            push_transition_bounded(&mut guard, tr);
        }
        return;
    }

    if effective_type != POINTER_TYPE_PEN {
        if active_pen_id == NO_PEN {
            if effective_type == POINTER_TYPE_TOUCHPAD {
                POINTER_KIND.store(
                    encode_pointer_kind(WinPointerKind::Touchpad),
                    Ordering::Relaxed,
                );
            } else if effective_type == POINTER_TYPE_MOUSE {
                POINTER_KIND.store(
                    encode_pointer_kind(WinPointerKind::Mouse),
                    Ordering::Relaxed,
                );
            }
        }
        return;
    }

    let prev = {
        let guard = SAMPLE_STATE.lock().unwrap_or_else(PoisonError::into_inner);
        PenState {
            barrel: BARREL_DOWN.load(Ordering::Relaxed),
            barrel_secondary: SECONDARY_BARREL_DOWN.load(Ordering::Relaxed),
            priority_button: decode_priority_button(PRIORITY_BUTTON.load(Ordering::Relaxed)),
            end: decode_end(PEN_END.load(Ordering::Relaxed)),
            pen_id: Some(PEN_ID.load(Ordering::Relaxed)).filter(|&id| id != NO_PEN),
            in_contact: PEN_IN_CONTACT.load(Ordering::Relaxed),
            contact_end: decode_end(CONTACT_END.load(Ordering::Relaxed)),
            latest: guard.latest,
            pressure_norm: guard.pressure_norm,
        }
    };
    let mut last_packet_flags = 0_u32;
    let (next, samples) = prev.step(message, w_param, |id| {
        if read_history {
            let pkts = read_pen_history(id);
            if let Some(last) = pkts.last() {
                last_packet_flags = last.pointer_flags;
            }
            pkts
        } else {
            Vec::new()
        }
    });
    if !prev.barrel && next.barrel {
        BARREL_PRESS_COUNT.fetch_add(1, Ordering::Relaxed);
    }
    if !prev.barrel_secondary && next.barrel_secondary {
        SECONDARY_BARREL_PRESS_COUNT.fetch_add(1, Ordering::Relaxed);
    }
    if next.in_contact || message == WM_POINTERDOWN || (prev.in_contact && message == WM_POINTERUP)
    {
        HAD_CONTACT_IN_FRAME.store(true, Ordering::Relaxed);
    }
    BARREL_DOWN.store(next.barrel, Ordering::Relaxed);
    SECONDARY_BARREL_DOWN.store(next.barrel_secondary, Ordering::Relaxed);
    PRIORITY_BUTTON.store(
        encode_priority_button(next.priority_button),
        Ordering::Relaxed,
    );
    PEN_END.store(encode_end(next.end), Ordering::Relaxed);
    PEN_ID.store(next.pen_id.unwrap_or(NO_PEN), Ordering::Relaxed);
    PEN_IN_CONTACT.store(next.in_contact, Ordering::Relaxed);
    POINTER_KIND.store(
        encode_pointer_kind(if next.pen_id.is_some() {
            WinPointerKind::Pen
        } else {
            WinPointerKind::Unknown
        }),
        Ordering::Relaxed,
    );
    CONTACT_END.store(encode_end(next.contact_end), Ordering::Relaxed);
    if next.pen_id.is_some() {
        if let Some(t) = msg_time_ms
            && matches!(message, WM_POINTERDOWN | WM_POINTERUPDATE | WM_POINTERENTER)
        {
            LAST_PEN_TIME_MS.store(t, Ordering::Relaxed);
            HAS_PEN_TIME.store(true, Ordering::Relaxed);
        }
    } else {
        HAS_PEN_TIME.store(false, Ordering::Relaxed);
    }

    let pen_left = prev.pen_id.is_some() && next.pen_id.is_none();
    let msg_flags = ((w_param >> 16) & 0xFFFF) as u32;
    let pen_transition = classify_win_pointer_transition(
        message,
        POINTER_TYPE_PEN,
        pointer_id,
        last_packet_flags | msg_flags,
    );
    {
        let mut guard = SAMPLE_STATE.lock().unwrap_or_else(PoisonError::into_inner);
        guard.latest = next.latest;
        guard.pressure_norm = next.pressure_norm;
        if let Some(tr) = pen_transition {
            push_transition_bounded(&mut guard, tr);
        }
        for s in samples {
            if guard.queue.len() >= MAX_QUEUED_SAMPLES {
                guard.queue.pop_front();
            }
            guard.queue.push_back(s);
        }
    }
    if pen_left {
        request_repaint();
    }
}

/// Runs a Win32 hook body and swallows any panic so it never unwinds across the OS callback
/// boundary, which would otherwise abort the whole process with an unhandled exception.
/// The installed panic hook still records the payload for diagnostics.
fn run_hook_guarded(body: impl FnOnce()) {
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(body));
}

unsafe extern "system" fn get_msg_proc(code: i32, w_param: usize, l_param: isize) -> isize {
    // Only record queued pointer messages when removed (`PM_REMOVE`); `PM_NOREMOVE` peeks
    // visit the same queued message multiple times and would duplicate history entries.
    if code >= 0 && (w_param & PM_REMOVE) != 0 && l_param != 0 {
        // SAFETY: Win32 guarantees `l_param` points to a valid `MSG` when `code >= 0`.
        let msg = unsafe { &*(l_param as *const MSG) };
        run_hook_guarded(|| on_get_message(msg));
    }
    // SAFETY: Passing through to the next hook in the chain per Win32 docs.
    unsafe { CallNextHookEx(std::ptr::null_mut(), code, w_param, l_param) }
}

fn on_get_message(msg: &MSG) {
    if msg.message == WM_KEYDOWN {
        let initial_press = (msg.l_param & (1 << 30)) == 0;
        let ctrl_v = msg.w_param == VK_V && is_vk_down(VK_CONTROL) && !is_vk_down(VK_MENU);
        let shift_insert = msg.w_param == VK_INSERT && is_vk_down(VK_SHIFT);
        if initial_press && (ctrl_v || shift_insert) {
            PASTE_REQUESTED.store(true, Ordering::Relaxed);
        }
    } else if matches!(
        msg.message,
        WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_MOUSEWHEEL
    ) {
        maybe_clear_stale_pen_on_mouse(msg.time);
    } else {
        handle_message(msg.message, msg.w_param, true, Some(msg.time));
    }
}

unsafe extern "system" fn call_wnd_proc(code: i32, w_param: usize, l_param: isize) -> isize {
    if code >= 0 && l_param != 0 {
        // SAFETY: Win32 guarantees `l_param` points to a valid `CWPSTRUCT` when `code >= 0`.
        let msg = unsafe { &*(l_param as *const CWPSTRUCT) };
        run_hook_guarded(|| on_call_wnd_message(msg));
    }
    // SAFETY: Passing through to the next hook in the chain per Win32 docs.
    unsafe { CallNextHookEx(std::ptr::null_mut(), code, w_param, l_param) }
}

fn on_call_wnd_message(msg: &CWPSTRUCT) {
    match msg.message {
        WM_POINTERENTER => {
            // SAFETY: `GetMessageTime` takes no pointers and returns the Win32 message tick.
            let t = unsafe { GetMessageTime() } as u32;
            handle_message(msg.message, msg.w_param, true, Some(t));
        }
        WM_POINTERLEAVE | WM_POINTERCAPTURECHANGED => {
            handle_message(msg.message, msg.w_param, false, None);
        }
        WM_POINTERDEVICECHANGE | WM_POINTERDEVICEINRANGE => {
            DEVICES_DIRTY.store(true, Ordering::Relaxed);
        }
        WM_KILLFOCUS => {
            let had_pen = PEN_ID.load(Ordering::Relaxed) != NO_PEN;
            clear_active_pen();
            if had_pen {
                request_repaint();
            }
        }
        _ => {}
    }
}

/// Thread-local Windows pointer hook handle. Removed cleanly on drop.
pub struct Monitor {
    hooks: [*mut std::ffi::c_void; 2],
}

impl Monitor {
    pub fn install() -> Result<Self, crate::Error> {
        // SAFETY: `GetCurrentThreadId` has no preconditions.
        let tid = unsafe { GetCurrentThreadId() };
        // SAFETY: Installs thread-local `WH_GETMESSAGE` and `WH_CALLWNDPROC` hooks on the current UI thread.
        let (h_get, h_wnd) = unsafe {
            (
                SetWindowsHookExW(WH_GETMESSAGE, get_msg_proc, std::ptr::null_mut(), tid),
                SetWindowsHookExW(WH_CALLWNDPROC, call_wnd_proc, std::ptr::null_mut(), tid),
            )
        };
        if h_get.is_null() {
            if !h_wnd.is_null() {
                // SAFETY: `h_wnd` is non-null from `SetWindowsHookExW`.
                unsafe {
                    UnhookWindowsHookEx(h_wnd);
                }
            }
            return Err(crate::Error::Platform(
                "SetWindowsHookExW(WH_GETMESSAGE) returned null".into(),
            ));
        }
        Ok(Self {
            hooks: [h_get, h_wnd],
        })
    }

    pub fn tracks_leave(&self) -> bool {
        !self.hooks[1].is_null()
    }
}

impl Drop for Monitor {
    fn drop(&mut self) {
        for hook in self.hooks {
            if !hook.is_null() {
                // SAFETY: `hook` is a non-null handle returned by `SetWindowsHookExW` and unhooked once.
                unsafe {
                    UnhookWindowsHookEx(hook);
                }
            }
        }
        clear_repaint_waker();
        clear_active_pen();
        BARREL_PRESS_COUNT.store(0, Ordering::Relaxed);
        SECONDARY_BARREL_PRESS_COUNT.store(0, Ordering::Relaxed);
        CONTACT_END.store(0, Ordering::Relaxed);
        let mut guard = SAMPLE_STATE.lock().unwrap_or_else(PoisonError::into_inner);
        guard.queue.clear();
        guard.transitions.clear();
    }
}

pub fn is_barrel_button_down() -> bool {
    BARREL_DOWN.load(Ordering::Relaxed)
}

pub fn is_secondary_barrel_button_down() -> bool {
    SECONDARY_BARREL_DOWN.load(Ordering::Relaxed)
}

#[must_use]
pub fn priority_button() -> Option<StylusButtonId> {
    decode_priority_button(PRIORITY_BUTTON.load(Ordering::Relaxed))
}

pub fn take_had_contact_in_frame() -> bool {
    HAD_CONTACT_IN_FRAME.swap(false, Ordering::Relaxed)
}

/// Returns and clears the count of primary barrel button presses observed since the last poll.
pub fn take_barrel_press_count() -> u32 {
    BARREL_PRESS_COUNT.swap(0, Ordering::Relaxed)
}

/// Returns and clears the count of secondary barrel button presses observed since the last poll.
pub fn take_secondary_barrel_press_count() -> u32 {
    SECONDARY_BARREL_PRESS_COUNT.swap(0, Ordering::Relaxed)
}

/// Returns and clears whether Windows reported a pointer device plug/unplug change.
pub fn take_pen_devices_dirty() -> bool {
    DEVICES_DIRTY.swap(false, Ordering::Relaxed)
}

/// Queries Windows for connected integrated or external pen digitizers.
pub fn connected_pen_devices() -> Vec<crate::ConnectedPenDevice> {
    let mut out = Vec::new();
    let mut count: u32 = 0;
    // SAFETY: Passing `std::ptr::null_mut()` with a valid `&mut count` queries the device count per Win32 docs.
    let ok = unsafe { GetPointerDevices(&mut count, std::ptr::null_mut()) };
    if ok != 0 && count > 0 {
        let n = (count as usize).min(MAX_POINTER_DEVICES);
        // SAFETY: `POINTER_DEVICE_INFO` is a plain C POD struct where all-zero bits are valid.
        let mut buf: Vec<POINTER_DEVICE_INFO> = vec![unsafe { std::mem::zeroed() }; n];
        let mut read_count = n as u32;
        // SAFETY: `buf` has capacity and length `n >= read_count`, and remains live for this call.
        if unsafe { GetPointerDevices(&mut read_count, buf.as_mut_ptr()) } != 0 {
            let returned = (read_count as usize).min(n);
            for dev in &buf[..returned] {
                let kind = match dev.pointer_device_type {
                    POINTER_DEVICE_TYPE_INTEGRATED_PEN => Some(crate::PenDeviceKind::Integrated),
                    POINTER_DEVICE_TYPE_EXTERNAL_PEN => Some(crate::PenDeviceKind::External),
                    _ => None,
                };
                if let Some(kind) = kind {
                    let name = crate::win_ink::sanitize_pen_device_name(
                        &dev.product_string,
                        kind == crate::PenDeviceKind::External,
                    );
                    out.push(crate::ConnectedPenDevice { name, kind });
                }
            }
        }
    }

    if out.is_empty() {
        // SAFETY: `GetSystemMetrics` takes an integer metric index and uses no pointers.
        let metrics = unsafe { GetSystemMetrics(SM_DIGITIZER) };
        if (metrics & NID_READY) != 0 {
            if (metrics & NID_INTEGRATED_PEN) != 0 {
                out.push(crate::ConnectedPenDevice {
                    name: "Integrated Stylus".to_string(),
                    kind: crate::PenDeviceKind::Integrated,
                });
            }
            if (metrics & NID_EXTERNAL_PEN) != 0 {
                out.push(crate::ConnectedPenDevice {
                    name: "External Pen Tablet".to_string(),
                    kind: crate::PenDeviceKind::External,
                });
            }
        }
    }

    out
}

/// Returns and clears the queued Windows paste shortcut signal (`Ctrl+V` or `Shift+Insert`).
pub fn take_paste_requested() -> bool {
    PASTE_REQUESTED.swap(false, Ordering::Relaxed)
}

/// Active Win32 pointer ID while a stylus is in physical glass contact (`None` while hovering or after `WM_POINTERLEAVE`).
pub fn pen_pointer_id() -> Option<u64> {
    reconcile_live_pen_contact();
    if !PEN_IN_CONTACT.load(Ordering::Relaxed) {
        return None;
    }
    let id = PEN_ID.load(Ordering::Relaxed);
    (id != NO_PEN).then_some(u64::from(id))
}

/// Active Win32 pointer ID while a stylus is hovering in digitizer proximity without glass contact.
pub fn hover_pen_pointer_id() -> Option<u64> {
    reconcile_live_pen_contact();
    if PEN_IN_CONTACT.load(Ordering::Relaxed) {
        return None;
    }
    let id = PEN_ID.load(Ordering::Relaxed);
    (id != NO_PEN).then_some(u64::from(id))
}

pub fn pen_in_proximity() -> bool {
    PEN_ID.load(Ordering::Relaxed) != NO_PEN
}

pub fn pen_in_contact() -> bool {
    reconcile_live_pen_contact();
    PEN_IN_CONTACT.load(Ordering::Relaxed) && PEN_ID.load(Ordering::Relaxed) != NO_PEN
}

pub fn pointer_device_kind() -> WinPointerKind {
    decode_pointer_kind(POINTER_KIND.load(Ordering::Relaxed))
}

pub fn drain_touch_transitions() -> Vec<WinTouchTransition> {
    SAMPLE_STATE
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .transitions
        .drain(..)
        .collect()
}

fn format_hex_upper(value: u64, digits: usize, out: &mut [u8], pos: &mut usize) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    for shift_idx in (0..digits).rev() {
        if let Some(slot) = out.get_mut(*pos) {
            let nibble = ((value >> (shift_idx * 4)) & 0xF) as usize;
            *slot = HEX[nibble];
            *pos += 1;
        }
    }
}

fn format_win32_exception_line(code: u32, addr: usize, out: &mut [u8; 96]) -> usize {
    const PREFIX: &[u8] = b"[win32_exception] code=0x";
    const MID: &[u8] = b" addr=0x";
    const SUFFIX: &[u8] = b"\r\n";
    let mut pos = 0usize;
    for &byte in PREFIX {
        if let Some(slot) = out.get_mut(pos) {
            *slot = byte;
            pos += 1;
        }
    }
    format_hex_upper(u64::from(code), 8, out, &mut pos);
    for &byte in MID {
        if let Some(slot) = out.get_mut(pos) {
            *slot = byte;
            pos += 1;
        }
    }
    format_hex_upper(addr as u64, 16, out, &mut pos);
    for &byte in SUFFIX {
        if let Some(slot) = out.get_mut(pos) {
            *slot = byte;
            pos += 1;
        }
    }
    pos
}

fn read_exception_code_and_addr(info: *const EXCEPTION_POINTERS) -> (u32, usize) {
    if info.is_null() {
        return (FALLBACK_CRASH_EXIT_CODE, 0);
    }
    // SAFETY: Win32 passes a valid `EXCEPTION_POINTERS` struct to the unhandled exception filter.
    let record = unsafe { (*info).exception_record };
    if record.is_null() {
        return (FALLBACK_CRASH_EXIT_CODE, 0);
    }
    // SAFETY: `record` was checked non-null and is owned by the OS exception dispatcher for this call.
    unsafe {
        (
            (*record).exception_code,
            (*record).exception_address as usize,
        )
    }
}

unsafe extern "system" fn probe_unhandled_exception_filter(info: *const EXCEPTION_POINTERS) -> i32 {
    let (code, _) = read_exception_code_and_addr(info);
    // SAFETY: `GetCurrentProcess` returns a pseudo-handle for this probe subprocess; terminating
    // immediately prevents Windows Error Reporting and JIT debugger dialogs during GPU probing.
    unsafe {
        let _ = TerminateProcess(GetCurrentProcess(), code);
    }
    EXCEPTION_EXECUTE_HANDLER
}

unsafe extern "system" fn main_unhandled_exception_filter(info: *const EXCEPTION_POINTERS) -> i32 {
    if CRASH_LOG_STATE.load(Ordering::Acquire) == 2 {
        let (code, addr) = read_exception_code_and_addr(info);
        let mut path_buf = [0_u16; MAX_CRASH_LOG_PATH_U16];
        for (dst, src) in path_buf.iter_mut().zip(CRASH_LOG_PATH_U16.iter()) {
            let unit = src.load(Ordering::Relaxed);
            *dst = unit;
            if unit == 0 {
                break;
            }
        }
        if let Some(last) = path_buf.last_mut() {
            *last = 0;
        }
        let invalid = std::ptr::without_provenance_mut::<std::ffi::c_void>(usize::MAX);
        // SAFETY: `path_buf` is NUL-terminated UTF-16 stored on the stack; no heap allocation or mutex
        // is touched inside the unhandled exception filter.
        let handle = unsafe {
            CreateFileW(
                path_buf.as_ptr(),
                FILE_APPEND_DATA,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                std::ptr::null(),
                OPEN_ALWAYS,
                FILE_ATTRIBUTE_NORMAL,
                std::ptr::null_mut(),
            )
        };
        if !handle.is_null() && handle != invalid {
            let mut line = [0_u8; 96];
            let len = format_win32_exception_line(code, addr, &mut line);
            let mut written: u32 = 0;
            // SAFETY: `handle` is an open file handle from `CreateFileW`, and `line[..len]` is valid stack memory.
            unsafe {
                let _ = WriteFile(
                    handle,
                    line.as_ptr(),
                    len as u32,
                    &mut written,
                    std::ptr::null_mut(),
                );
                let _ = CloseHandle(handle);
            }
        }
    }
    EXCEPTION_CONTINUE_SEARCH
}

/// Displays a native modal Windows error dialog (`MessageBoxW`) when startup fails cleanly.
pub fn show_error_dialog(title: &str, message: &str) {
    let title_w = str_to_wide_null(title);
    let msg_w = str_to_wide_null(message);
    // SAFETY: `title_w` and `msg_w` are NUL-terminated UTF-16 buffers that outlive the modal call.
    unsafe {
        let _ = MessageBoxW(
            std::ptr::null_mut(),
            msg_w.as_ptr(),
            title_w.as_ptr(),
            MB_OK | MB_ICONERROR | MB_SETFOREGROUND,
        );
    }
}

/// Suppresses Windows Error Reporting and JIT debugger dialogs inside an isolated graphics probe
/// subprocess, exiting directly with the raw Win32 exception code on native driver faults.
pub fn suppress_crash_dialogs_for_probe() {
    let mut stack_guarantee = CRASH_STACK_GUARANTEE_BYTES;
    // SAFETY: Configures process error mode, reserves stack headroom for the exception filter, and
    // installs a lock-free `extern "system"` unhandled exception filter with no borrowed Rust state.
    unsafe {
        let _ =
            SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX | SEM_NOOPENFILEERRORBOX);
        let _ = SetThreadStackGuarantee(&mut stack_guarantee);
        let _ = SetUnhandledExceptionFilter(Some(probe_unhandled_exception_filter));
    }
}

/// Installs a heap-free, lock-free Win32 unhandled exception logger that appends the exception
/// code and faulting address to `log_path` before delegating back to Windows.
pub fn install_win32_crash_logger(log_path: &Path) {
    let wide = os_str_to_wide_null(log_path.as_os_str());
    if wide.len() <= 1 || wide.len() > MAX_CRASH_LOG_PATH_U16 {
        return;
    }
    if CRASH_LOG_STATE
        .compare_exchange(0, 1, Ordering::AcqRel, Ordering::Acquire)
        .is_ok()
    {
        for (dst, &unit) in CRASH_LOG_PATH_U16.iter().zip(wide.iter()) {
            dst.store(unit, Ordering::Relaxed);
        }
        if let Some(last) = CRASH_LOG_PATH_U16.last()
            && wide.len() == MAX_CRASH_LOG_PATH_U16
        {
            last.store(0, Ordering::Relaxed);
        }
        CRASH_LOG_STATE.store(2, Ordering::Release);
    }
    let mut stack_guarantee = CRASH_STACK_GUARANTEE_BYTES;
    // SAFETY: Reserves stack headroom for exception logging and installs a lock-free, allocation-free
    // `extern "system"` filter reading only immutable atomic UTF-16 path units.
    unsafe {
        let _ = SetThreadStackGuarantee(&mut stack_guarantee);
        let _ = SetUnhandledExceptionFilter(Some(main_unhandled_exception_filter));
    }
}

/// Cloaks or uncloaks a Win32 window via DWM (`DWMWA_CLOAK`) so hidden transitions never flash.
pub fn set_window_cloaked(hwnd: isize, cloaked: bool) -> bool {
    const DWMWA_CLOAK: u32 = 13;
    if hwnd == 0 {
        return false;
    }
    let handle = std::ptr::without_provenance_mut::<std::ffi::c_void>(hwnd as usize);
    // SAFETY: `IsWindow` safely validates whether `handle` refers to an existing Win32 window.
    if unsafe { IsWindow(handle) } == 0 {
        return false;
    }
    let value: i32 = i32::from(cloaked);
    // SAFETY: `handle` was verified by `IsWindow` and `value` is a live `BOOL` (`i32`) matching `DWMWA_CLOAK`.
    let hr = unsafe {
        DwmSetWindowAttribute(
            handle,
            DWMWA_CLOAK,
            (&raw const value).cast(),
            std::mem::size_of::<i32>() as u32,
        )
    };
    hr >= 0
}

pub fn pen_end() -> Option<bool> {
    decode_end(PEN_END.load(Ordering::Relaxed))
}

pub fn take_pen_end() -> Option<bool> {
    decode_end(CONTACT_END.swap(0, Ordering::Relaxed)).or_else(pen_end)
}

pub fn latest_sample() -> Option<Sample> {
    SAMPLE_STATE
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .latest
}

pub fn drain_samples() -> Vec<Sample> {
    SAMPLE_STATE
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .queue
        .drain(..)
        .collect()
}

/// Queries the Windows default printer display name, if one is configured.
pub fn default_printer_name() -> Option<String> {
    let mut len: u32 = 0;
    // SAFETY: Passing null buffer with `len = 0` queries the required UTF-16 length from Windows Spooler.
    let _ = unsafe { GetDefaultPrinterW(std::ptr::null_mut(), &mut len) };
    if len == 0 || (len as usize) > MAX_PRINTER_NAME_UTF16 {
        return None;
    }
    let mut buf = vec![0_u16; len as usize];
    let mut cap = len;
    // SAFETY: `buf` holds at least `cap` UTF-16 code units for `GetDefaultPrinterW`.
    if unsafe { GetDefaultPrinterW(buf.as_mut_ptr(), &mut cap) } == 0 {
        return None;
    }
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let name = String::from_utf16_lossy(&buf[..end]).trim().to_string();
    (!name.is_empty()).then_some(name)
}

fn devmode_u64_len(byte_len: usize) -> usize {
    byte_len.div_ceil(std::mem::size_of::<u64>())
}

fn devmode_bytes_mut(buf: &mut [u64]) -> &mut [u8] {
    let byte_len = std::mem::size_of_val(buf);
    // SAFETY: `buf` is a valid initialized `u64` slice; reinterpreting it as initialized bytes of `byte_len` is sound.
    unsafe { std::slice::from_raw_parts_mut(buf.as_mut_ptr().cast::<u8>(), byte_len) }
}

fn devmode_bytes_ptr(buf: &[u64]) -> *const u8 {
    if buf.is_empty() {
        std::ptr::null()
    } else {
        buf.as_ptr().cast::<u8>()
    }
}

struct ComStaGuard {
    should_uninit: bool,
}

impl ComStaGuard {
    fn init() -> Result<Self, String> {
        // SAFETY: `CoInitializeEx` initializes COM STA on the current thread with no reserved pointer.
        let hr = unsafe { CoInitializeEx(std::ptr::null(), WIN_COINIT_APARTMENTTHREADED) };
        if hr == WIN_S_OK || hr == WIN_S_FALSE {
            Ok(Self {
                should_uninit: true,
            })
        } else if hr == WIN_RPC_E_CHANGED_MODE {
            Ok(Self {
                should_uninit: false,
            })
        } else {
            Err(format!(
                "Failed to initialize Windows print COM apartment (0x{:08X}).",
                hr as u32
            ))
        }
    }
}

impl Drop for ComStaGuard {
    fn drop(&mut self) {
        if self.should_uninit {
            // SAFETY: Matches the successful `CoInitializeEx` call on this thread.
            unsafe {
                CoUninitialize();
            }
        }
    }
}

fn read_global_bytes_and_free(handle: *mut std::ffi::c_void, max_bytes: usize) -> Option<Vec<u8>> {
    if handle.is_null() {
        return None;
    }
    // SAFETY: `handle` is an `HGLOBAL` returned by Win32 `PrintDlgExW`.
    let byte_len = unsafe { GlobalSize(handle) };
    let mut out = None;
    if byte_len > 0 && byte_len <= max_bytes {
        // SAFETY: `handle` is a live `HGLOBAL`; `GlobalLock` returns a pointer valid for `byte_len` bytes until `GlobalUnlock`.
        let ptr = unsafe { GlobalLock(handle) };
        if !ptr.is_null() {
            // SAFETY: `ptr` points to `byte_len` valid initialized bytes in the locked global block.
            let slice = unsafe { std::slice::from_raw_parts(ptr.cast::<u8>(), byte_len) };
            out = Some(slice.to_vec());
            // SAFETY: Unlocks `handle` before freeing it below.
            unsafe {
                let _ = GlobalUnlock(handle);
            }
        }
    }
    // SAFETY: Ownership of `hDevMode`/`hDevNames` allocated by `PrintDlgExW` transfers to the caller to `GlobalFree`.
    unsafe {
        let _ = GlobalFree(handle);
    }
    out
}

fn resolve_owner_hwnd() -> *mut std::ffi::c_void {
    // SAFETY: Win32 window queries take no pointers and return a valid HWND or null.
    unsafe {
        let active = GetActiveWindow();
        if !active.is_null() {
            return active;
        }
        let fg = GetForegroundWindow();
        if !fg.is_null() {
            return fg;
        }
        GetDesktopWindow()
    }
}

/// Printer device selection and page configuration confirmed in the native Windows Print dialog.
pub struct WindowsPrintDialogTarget {
    printer_name: String,
    hdc: *mut std::ffi::c_void,
    devmode_buf: Vec<u64>,
    copies: u32,
    collate: bool,
    page_subselection: Option<Vec<usize>>,
}

// SAFETY: A Win32 printer `HDC` owned exclusively by `WindowsPrintDialogTarget` can be moved to the background print thread and deleted on drop.
unsafe impl Send for WindowsPrintDialogTarget {}

impl WindowsPrintDialogTarget {
    #[must_use]
    pub fn printer_name(&self) -> &str {
        &self.printer_name
    }

    #[must_use]
    pub fn copies(&self) -> u32 {
        self.copies
    }

    #[must_use]
    pub fn collate(&self) -> bool {
        self.collate
    }

    #[must_use]
    pub fn page_subselection(&self) -> Option<&[usize]> {
        self.page_subselection.as_deref()
    }
}

impl Drop for WindowsPrintDialogTarget {
    fn drop(&mut self) {
        if !self.hdc.is_null() {
            // SAFETY: `self.hdc` is a live printer `HDC` owned uniquely by this struct.
            unsafe {
                let _ = DeleteDC(self.hdc);
            }
            self.hdc = std::ptr::null_mut();
        }
    }
}

/// Opens the native Windows Print dialog (`PrintDlgExW`) for `page_count` selected document pages.
pub fn open_print_dialog(page_count: usize) -> Result<Option<WindowsPrintDialogTarget>, String> {
    let _com = ComStaGuard::init()?;
    let safe_page_count = page_count.max(1);
    let max_page = u32::try_from(safe_page_count).unwrap_or(u32::MAX);
    let mut ranges = [PRINTPAGERANGE {
        n_from_page: 1,
        n_to_page: max_page,
    }; 16];
    let mut flags =
        PD_RETURNDC | PD_USEDEVMODECOPIESANDCOLLATE | PD_NOSELECTION | PD_HIDEPRINTTOFILE;
    if safe_page_count <= 1 {
        flags |= PD_NOPAGENUMS;
    }

    let mut pd = PRINTDLGEXW {
        l_struct_size: std::mem::size_of::<PRINTDLGEXW>() as u32,
        hwnd_owner: resolve_owner_hwnd(),
        h_dev_mode: std::ptr::null_mut(),
        h_dev_names: std::ptr::null_mut(),
        h_dc: std::ptr::null_mut(),
        flags,
        flags2: 0,
        exclusion_flags: 0,
        n_page_ranges: 1,
        n_max_page_ranges: ranges.len() as u32,
        lp_page_ranges: ranges.as_mut_ptr(),
        n_min_page: 1,
        n_max_page: max_page,
        n_copies: 1,
        h_instance: std::ptr::null_mut(),
        lp_print_template_name: std::ptr::null(),
        lp_callback: std::ptr::null_mut(),
        n_property_pages: 0,
        lph_property_pages: std::ptr::null_mut(),
        n_start_page: START_PAGE_GENERAL,
        dw_result_action: 0,
    };

    // SAFETY: `pd` has valid `l_struct_size`, owner `HWND`, and points to the live `ranges` array for the call duration.
    let hr = unsafe { PrintDlgExW(&mut pd) };
    let devnames_raw = read_global_bytes_and_free(pd.h_dev_names, 64 * 1024);
    let devmode_raw = read_global_bytes_and_free(pd.h_dev_mode, MAX_DEVMODE_BYTES);

    if hr < 0 {
        if !pd.h_dc.is_null() {
            // SAFETY: Cleanup any `HDC` returned despite an error HRESULT.
            unsafe {
                let _ = DeleteDC(pd.h_dc);
            }
        }
        return Err(format!(
            "Could not open Windows Print dialog (0x{:08X}).",
            hr as u32
        ));
    }

    if pd.dw_result_action != PD_RESULT_PRINT {
        if !pd.h_dc.is_null() {
            // SAFETY: User cancelled or clicked Apply without printing; free any allocated `HDC`.
            unsafe {
                let _ = DeleteDC(pd.h_dc);
            }
        }
        return Ok(None);
    }

    let printer_name = devnames_raw
        .as_deref()
        .and_then(win_print::extract_devnames_device_name)
        .or_else(default_printer_name)
        .unwrap_or_else(|| "Selected Printer".to_string());

    let mut devmode_buf: Vec<u64> = Vec::new();
    if let Some(raw) = devmode_raw
        && (220..=MAX_DEVMODE_BYTES).contains(&raw.len())
    {
        devmode_buf = vec![0_u64; devmode_u64_len(raw.len())];
        let dst = devmode_bytes_mut(&mut devmode_buf);
        if let Some(head) = dst.get_mut(..raw.len()) {
            head.copy_from_slice(&raw);
        }
    }

    let hdc = if !pd.h_dc.is_null() {
        pd.h_dc
    } else {
        let winspool = str_to_wide_null("WINSPOOL");
        let printer_w = str_to_wide_null(&printer_name);
        // SAFETY: `winspool`, `printer_w`, and `devmode_buf` are valid null-terminated / aligned buffers for `CreateDCW`.
        let fallback_dc = unsafe {
            CreateDCW(
                winspool.as_ptr(),
                printer_w.as_ptr(),
                std::ptr::null(),
                devmode_bytes_ptr(&devmode_buf),
            )
        };
        if fallback_dc.is_null() {
            return Err(format!("Could not connect to printer \"{printer_name}\"."));
        }
        fallback_dc
    };

    let page_subselection = if (pd.flags & PD_PAGENUMS) != 0 && pd.n_page_ranges > 0 {
        let range_count = (pd.n_page_ranges as usize).min(ranges.len());
        let tuples: Vec<(u32, u32)> = ranges[..range_count]
            .iter()
            .map(|r| (r.n_from_page, r.n_to_page))
            .collect();
        let expanded = win_print::expand_win32_page_ranges(&tuples, safe_page_count);
        if expanded.is_empty() {
            // SAFETY: Clean up the `HDC` before returning a validation error.
            unsafe {
                let _ = DeleteDC(hdc);
            }
            return Err("No valid pages were selected in the Windows Print dialog.".to_string());
        }
        Some(expanded)
    } else {
        None
    };

    Ok(Some(WindowsPrintDialogTarget {
        printer_name,
        hdc,
        devmode_buf,
        copies: pd.n_copies.clamp(1, 999),
        collate: (pd.flags & PD_COLLATE) != 0,
        page_subselection,
    }))
}

/// Active GDI spooler print job bound to the printer selected in [`open_print_dialog`].
pub struct WindowsPrintJob {
    printer_name: String,
    printer_name_w: Vec<u16>,
    hdc: *mut std::ffi::c_void,
    h_printer: *mut std::ffi::c_void,
    devmode_buf: Vec<u64>,
    doc_started: bool,
    finished: bool,
}

impl WindowsPrintJob {
    /// Starts a GDI print document from a dialog-selected target.
    pub fn from_dialog(
        mut target: WindowsPrintDialogTarget,
        job_title: &str,
    ) -> Result<Self, String> {
        let hdc = std::mem::replace(&mut target.hdc, std::ptr::null_mut());
        if hdc.is_null() {
            return Err("Printer device context is unavailable.".to_string());
        }
        let printer_name = std::mem::take(&mut target.printer_name);
        let devmode_buf = std::mem::take(&mut target.devmode_buf);
        let printer_name_w = str_to_wide_null(&printer_name);

        let mut h_printer: *mut std::ffi::c_void = std::ptr::null_mut();
        // SAFETY: `printer_name_w` is NUL-terminated UTF-16 and `h_printer` is a valid out-pointer.
        if unsafe { OpenPrinterW(printer_name_w.as_ptr(), &mut h_printer, std::ptr::null()) } == 0 {
            h_printer = std::ptr::null_mut();
        }

        let mut job = Self {
            printer_name,
            printer_name_w,
            hdc,
            h_printer,
            devmode_buf,
            doc_started: false,
            finished: false,
        };

        let clean_title = win_print::sanitize_print_job_name(job_title);
        let title_w = str_to_wide_null(&clean_title);
        let doc_info = DOCINFOW {
            cb_size: std::mem::size_of::<DOCINFOW>() as i32,
            lpsz_doc_name: title_w.as_ptr(),
            lpsz_output: std::ptr::null(),
            lpsz_datatype: std::ptr::null(),
            fw_type: 0,
        };
        // SAFETY: `job.hdc` is a live printer DC and `title_w` stays valid for `StartDocW`.
        let doc_id = unsafe { StartDocW(job.hdc, &doc_info) };
        if doc_id <= 0 {
            let os_err = std::io::Error::last_os_error();
            if os_err.raw_os_error() == Some(WIN_ERROR_CANCELLED) {
                return Err("Print cancelled.".to_string());
            }
            return Err(format!(
                "Failed to start print job on \"{}\": {os_err}.",
                job.printer_name
            ));
        }
        job.doc_started = true;
        Ok(job)
    }

    /// Returns the name of the default printer bound to this job.
    #[must_use]
    pub fn printer_name(&self) -> &str {
        &self.printer_name
    }

    /// Updates page orientation if supported by the printer driver and returns `(printable_w, printable_h)`.
    pub fn prepare_page(&mut self, landscape: bool) -> Result<(u32, u32), String> {
        if !self.devmode_buf.is_empty() && !self.h_printer.is_null() {
            let dm_bytes = devmode_bytes_mut(&mut self.devmode_buf);
            if win_print::update_devmode_orientation(dm_bytes, landscape) {
                let ptr = dm_bytes.as_mut_ptr();
                // SAFETY: `self.h_printer` is valid and `dm_bytes` holds a validated driver `DEVMODEW`.
                let merged = unsafe {
                    DocumentPropertiesW(
                        std::ptr::null_mut(),
                        self.h_printer,
                        self.printer_name_w.as_ptr(),
                        ptr,
                        ptr,
                        WIN_DM_IN_BUFFER | WIN_DM_OUT_BUFFER,
                    )
                };
                if merged == WIN_IDOK {
                    // SAFETY: `self.hdc` is a live printer DC and `ptr` points to the validated `DEVMODEW`.
                    let _ = unsafe { ResetDCW(self.hdc, ptr) };
                }
            }
        }
        self.printable_device_pixels()
    }

    fn printable_device_pixels(&self) -> Result<(u32, u32), String> {
        // SAFETY: `self.hdc` is a live printer DC.
        let horz = unsafe { GetDeviceCaps(self.hdc, GDI_HORZRES) };
        // SAFETY: `self.hdc` is a live printer DC.
        let vert = unsafe { GetDeviceCaps(self.hdc, GDI_VERTRES) };
        if horz <= 0 || vert <= 0 {
            return Err(format!(
                "Printer \"{}\" reported invalid printable dimensions ({horz}x{vert}).",
                self.printer_name
            ));
        }
        Ok((horz as u32, vert as u32))
    }

    /// Sends one RGBA8 rasterized page to the printer, preserving aspect ratio on the sheet.
    pub fn print_page_rgba(
        &mut self,
        width: u32,
        height: u32,
        rgba: &mut [u8],
    ) -> Result<(), String> {
        if !(1..=MAX_PRINT_BITMAP_DIM).contains(&width)
            || !(1..=MAX_PRINT_BITMAP_DIM).contains(&height)
        {
            return Err(format!("Invalid page raster dimensions: {width}x{height}."));
        }
        let expected_len = (width as usize)
            .checked_mul(height as usize)
            .and_then(|px| px.checked_mul(4))
            .ok_or_else(|| "Page image buffer dimensions overflowed.".to_string())?;
        if rgba.len() != expected_len {
            return Err("Page image buffer size did not match dimensions.".to_string());
        }

        let (page_w, page_h) = self.printable_device_pixels()?;
        let page_wi =
            i32::try_from(page_w).map_err(|_| "Printer page width out of range.".to_string())?;
        let page_hi =
            i32::try_from(page_h).map_err(|_| "Printer page height out of range.".to_string())?;
        let (dx, dy, dw, dh) = win_print::compute_print_dest_rect(width, height, page_wi, page_hi)
            .ok_or_else(|| "Failed to compute print page layout.".to_string())?;

        win_print::rgba_to_bgra_in_place(rgba);

        // SAFETY: `self.hdc` is a live printer DC inside an active `StartDocW` job.
        if unsafe { StartPage(self.hdc) } <= 0 {
            return Err(format!(
                "Printer \"{}\" failed to start a page.",
                self.printer_name
            ));
        }

        let bmi = BITMAPINFO {
            bmi_header: BITMAPINFOHEADER {
                bi_size: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                bi_width: width as i32,
                bi_height: -(height as i32),
                bi_planes: 1,
                bi_bit_count: 32,
                bi_compression: GDI_BI_RGB,
                bi_size_image: 0,
                bi_x_pels_per_meter: 0,
                bi_y_pels_per_meter: 0,
                bi_clr_used: 0,
                bi_clr_important: 0,
            },
            bmi_colors: [0],
        };
        // SAFETY: `self.hdc` is inside an active page; `rgba` contains `width * height * 4` BGRA bytes matching `bmi`.
        let stretch_res = unsafe {
            let _ = SetStretchBltMode(self.hdc, GDI_HALFTONE);
            let _ = SetBrushOrgEx(self.hdc, 0, 0, std::ptr::null_mut());
            StretchDIBits(
                self.hdc,
                dx,
                dy,
                dw,
                dh,
                0,
                0,
                width as i32,
                height as i32,
                rgba.as_ptr(),
                &bmi,
                GDI_DIB_RGB_COLORS,
                GDI_SRCCOPY,
            )
        };
        // SAFETY: Matches the successful `StartPage` call above.
        let end_res = unsafe { EndPage(self.hdc) };
        if stretch_res <= 0 {
            return Err(format!(
                "Failed to send page image to printer \"{}\".",
                self.printer_name
            ));
        }
        if end_res <= 0 {
            return Err(format!(
                "Printer \"{}\" failed to finish the page.",
                self.printer_name
            ));
        }
        Ok(())
    }

    /// Commits the spooler job so printing begins on the physical device.
    pub fn finish(mut self) -> Result<String, String> {
        // SAFETY: `self.hdc` is an active printer DC with a started document.
        let res = unsafe { EndDoc(self.hdc) };
        self.finished = true;
        if res <= 0 {
            return Err(format!(
                "Printer \"{}\" failed to finish the print job.",
                self.printer_name
            ));
        }
        Ok(self.printer_name.clone())
    }
}

impl Drop for WindowsPrintJob {
    fn drop(&mut self) {
        if !self.hdc.is_null() {
            if self.doc_started && !self.finished {
                // SAFETY: `self.hdc` has an unfinished document that must be aborted cleanly before `DeleteDC`.
                unsafe {
                    let _ = AbortDoc(self.hdc);
                }
            }
            // SAFETY: `self.hdc` was created with `CreateDCW`.
            unsafe {
                let _ = DeleteDC(self.hdc);
            }
            self.hdc = std::ptr::null_mut();
        }
        if !self.h_printer.is_null() {
            // SAFETY: `self.h_printer` was opened with `OpenPrinterW`.
            unsafe {
                let _ = ClosePrinter(self.h_printer);
            }
            self.h_printer = std::ptr::null_mut();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[allow(clippy::panic)]
    fn run_hook_guarded_contains_panics_and_runs_normal_bodies() {
        let mut ran = false;
        run_hook_guarded(|| ran = true);
        assert!(ran);

        let after = std::panic::catch_unwind(|| {
            run_hook_guarded(|| panic!("simulated hook failure"));
        });
        assert!(
            after.is_ok(),
            "hook panics must never unwind past the guard"
        );
    }

    #[test]
    fn pointer_device_info_layout_matches_winuser_abi() {
        let expected = if cfg!(target_pointer_width = "64") {
            1080
        } else {
            1064
        };
        assert_eq!(std::mem::size_of::<POINTER_DEVICE_INFO>(), expected);
    }

    #[test]
    fn connected_pen_devices_queries_cleanly_without_panicking() {
        let devices = connected_pen_devices();
        for dev in devices {
            assert!(!dev.name.is_empty());
        }
    }

    #[test]
    fn folder_dialog_com_guid_and_vtable_constants_match_abi() {
        assert_eq!(std::mem::size_of::<ComGuid>(), 16);
        assert_eq!(CLSID_FILE_OPEN_DIALOG.data1, 0xdc1c_5a9c);
        assert_eq!(IID_I_FILE_DIALOG.data1, 0x42f8_5136);
        assert_eq!(IID_I_FILE_OPEN_DIALOG.data1, 0xd57c_7288);
        assert_eq!(IID_I_SHELL_ITEM.data1, 0x4382_6d1e);
        assert_eq!(IID_I_SHELL_ITEM_ARRAY.data1, 0xb63e_a76d);
        assert_eq!(FOLDERID_DESKTOP.data1, 0xb4bf_cc3a);
        assert_eq!(FOLDERID_ROAMING_APP_DATA.data1, 0x3eb6_85db);
        assert_eq!(FOLDERID_PROGRAMS.data1, 0xa77f_5d77);
        assert_eq!(CLSID_SHELL_LINK.data1, 0x0002_1401);
        assert_eq!(IID_I_SHELL_LINK_W.data1, 0x0002_14f9);
        assert_eq!(IID_I_PERSIST_FILE.data1, 0x0000_010b);
        assert_eq!(IUNKNOWN_VTBL_LEN, 3);
        assert_eq!(IFILE_DIALOG_VTBL_LEN, 27);
        assert_eq!(IFILE_OPEN_DIALOG_VTBL_LEN, 29);
        assert_eq!(ISHELL_ITEM_VTBL_LEN, 8);
        assert_eq!(ISHELL_ITEM_ARRAY_VTBL_LEN, 10);
        assert_eq!(ISHELL_LINK_VTBL_LEN, 21);
        assert_eq!(IPERSIST_FILE_VTBL_LEN, 9);
        assert_eq!(
            std::mem::size_of::<COMDLG_FILTERSPEC>(),
            2 * std::mem::size_of::<usize>()
        );

        assert_eq!(
            build_open_filter_spec_strings("PDF Document", &["pdf"]),
            ("PDF Document (*.pdf)".to_string(), "*.pdf".to_string())
        );
        assert_eq!(
            build_open_filter_spec_strings("PaperCraft Notebook", &[".pcraft", "ncraft"]),
            (
                "PaperCraft Notebook (*.pcraft;*.ncraft)".to_string(),
                "*.pcraft;*.ncraft".to_string()
            )
        );
        assert_eq!(
            build_open_filter_spec_strings("", &[]),
            ("Supported Files (*.*)".to_string(), "*.*".to_string())
        );
    }

    #[test]
    fn shortcut_icon_repair_rules_catch_msi_cache_and_preserve_healthy_or_custom_icons() {
        let exe = Path::new(r"C:\Users\Alex\AppData\Local\Programs\PaperCraft\papercraft.exe");
        let msi_cache =
            r"C:\Users\Alex\AppData\Roaming\Microsoft\Installer\{1234-ABCD}\PaperCraftIcon.ico";

        assert!(should_repair_shortcut_icon(msi_cache, 0, exe, true, false));
        assert!(should_repair_shortcut_icon(msi_cache, 0, exe, false, false));
        assert!(should_repair_shortcut_icon(
            r"C:\Deleted\old.ico",
            0,
            exe,
            false,
            false
        ));
        assert!(should_repair_shortcut_icon(
            r"c:\users\alex\appdata\local\programs\papercraft\papercraft.exe",
            1,
            exe,
            true,
            false
        ));
        assert!(!should_repair_shortcut_icon(
            r"c:\users\alex\appdata\local\programs\papercraft\papercraft.exe",
            0,
            exe,
            true,
            false
        ));
        assert!(should_repair_shortcut_icon(
            r"c:\users\alex\appdata\local\programs\papercraft\papercraft.exe",
            0,
            exe,
            true,
            true
        ));
        assert!(!should_repair_shortcut_icon("", 0, exe, false, false));
        assert!(should_repair_shortcut_icon("", 0, exe, false, true));
        // Preserve an existing custom user icon outside the MSI cache.
        assert!(!should_repair_shortcut_icon(
            r"C:\Users\Alex\Icons\custom.ico",
            0,
            exe,
            true,
            true
        ));
    }

    #[test]
    fn windows_paths_match_ci_resolves_equivalent_existing_paths() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!("papercraft_path_match_test_{nanos}"));
        struct DirCleanup(std::path::PathBuf);
        impl Drop for DirCleanup {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let _cleanup = DirCleanup(dir.clone());
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        let exe = dir.join("PaperCraft.exe");
        std::fs::write(&exe, b"").unwrap();

        let dotted = dir.join("sub").join("..").join("papercraft.EXE");
        assert!(windows_paths_match_ci(&exe, &dotted));
        assert!(windows_paths_match_ci(&dotted, &exe));
        assert!(!windows_paths_match_ci(&exe, &dir.join("missing.exe")));
        assert!(!windows_paths_match_ci(&exe, Path::new("")));
        assert!(!windows_paths_match_ci(Path::new(""), Path::new("")));
    }

    #[test]
    fn desktop_dir_resolves_and_creates_valid_lnk_in_temp_dir() {
        assert!(desktop_dir().is_some());
        assert!(roaming_app_data_dir().is_some());
        assert!(start_menu_programs_dir().is_some());

        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!("papercraft_lnk_test_{nanos}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let dummy_exe = dir.join("papercraft.exe");
        let other_exe = dir.join("other.exe");
        std::fs::write(&dummy_exe, b"").unwrap();
        std::fs::write(&other_exe, b"").unwrap();
        let lnk_path = dir.join("PaperCraft.lnk");
        let other_lnk_path = dir.join("Other.lnk");

        let stale_msi_icon = Path::new(
            r"C:\Users\Alex\AppData\Roaming\Microsoft\Installer\{DEADBEEF}\PaperCraftIcon.ico",
        );
        create_desktop_shortcut(WindowsShortcutSpec {
            shortcut_path: &lnk_path,
            target_path: &dummy_exe,
            working_dir: Some(&dir),
            description: "PaperCraft shortcut test",
            icon_path: Some(stale_msi_icon),
        })
        .unwrap();
        create_desktop_shortcut(WindowsShortcutSpec {
            shortcut_path: &other_lnk_path,
            target_path: &other_exe,
            working_dir: Some(&dir),
            description: "Other app shortcut",
            icon_path: Some(stale_msi_icon),
        })
        .unwrap();

        let bytes = std::fs::read(&lnk_path).unwrap();
        assert!(bytes.len() > 76);
        // Shell Link Binary File Format always begins with HeaderSize = 0x0000004C.
        assert_eq!(&bytes[..4], &[0x4c, 0x00, 0x00, 0x00]);

        let repaired = repair_windows_shortcut_icon_in_place(&lnk_path, &dummy_exe, false).unwrap();
        assert!(repaired);
        let info = read_windows_shortcut_icon_info(&lnk_path).unwrap();
        assert!(windows_paths_match_ci(&info.target_path, &dummy_exe));
        assert!(windows_paths_match_ci(
            Path::new(&info.icon_path),
            &dummy_exe
        ));
        assert_eq!(info.icon_index, 0);

        // Once healed, normal startups must not rewrite the shortcut again.
        assert!(!repair_windows_shortcut_icon_in_place(&lnk_path, &dummy_exe, false).unwrap());
        // Unrelated shortcuts targeting a different executable are never modified.
        assert!(!repair_windows_shortcut_icon_in_place(&other_lnk_path, &dummy_exe, true).unwrap());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn hkcu_registry_set_read_delete_roundtrip_in_ephemeral_key() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let subkey = format!(
            r"Software\PaperCraftRegTest_{}_{}",
            std::process::id(),
            nanos
        );
        struct RegCleanup(String);
        impl Drop for RegCleanup {
            fn drop(&mut self) {
                let wide = str_to_wide_null(&self.0);
                // SAFETY: `HKEY_CURRENT_USER` is valid and `wide` is NUL-terminated UTF-16 for an ephemeral test key.
                unsafe {
                    let _ = RegDeleteKeyW(HKEY_CURRENT_USER, wide.as_ptr());
                }
            }
        }
        let _cleanup = RegCleanup(subkey.clone());
        let value_name = "Paper Craft Sync";

        assert_eq!(read_hkcu_reg_sz(&subkey, value_name).unwrap(), None);

        let cmd =
            r#""C:\Program Files\Alyx Labs\Paper Craft Sync\papercraft-server.exe" --autostart"#;
        set_hkcu_reg_sz(&subkey, value_name, cmd).unwrap();
        assert_eq!(
            read_hkcu_reg_sz(&subkey, value_name).unwrap().as_deref(),
            Some(cmd)
        );

        let unicode_cmd = r#""D:\Apps\Área de Trabalho\papercraft-server.exe" --autostart"#;
        set_hkcu_reg_sz(&subkey, value_name, unicode_cmd).unwrap();
        assert_eq!(
            read_hkcu_reg_sz(&subkey, value_name).unwrap().as_deref(),
            Some(unicode_cmd)
        );

        assert!(delete_hkcu_reg_value(&subkey, value_name).unwrap());
        assert!(!delete_hkcu_reg_value(&subkey, value_name).unwrap());
        assert_eq!(read_hkcu_reg_sz(&subkey, value_name).unwrap(), None);

        assert!(set_hkcu_reg_sz("", value_name, cmd).is_err());
        assert!(set_hkcu_reg_sz(&subkey, value_name, "bad\nline").is_err());
    }

    #[test]
    fn set_window_cloaked_rejects_null_and_invalid_handles() {
        assert!(!set_window_cloaked(0, true));
        assert!(!set_window_cloaked(-1, false));
    }

    #[test]
    fn resolve_co_task_mem_path_frees_exactly_once_across_all_outcomes() {
        let mut empty: [u16; 1] = [0];
        let mut whitespace: [u16; 4] = [' ' as u16, '\t' as u16, '\n' as u16, 0];
        let mut valid: Vec<u16> = "C:\\Users\\Alice\\Desktop\0".encode_utf16().collect();

        // Failing HRESULT with non-null buffer still frees once and returns None.
        let mut frees = 0usize;
        let out = resolve_co_task_mem_path_with(-1, valid.as_mut_ptr(), |ptr| {
            assert_eq!(ptr, valid.as_mut_ptr());
            frees += 1;
        });
        assert_eq!(out, None);
        assert_eq!(frees, 1);

        // Null pointer with S_OK returns None and calls guard once.
        let mut null_frees = 0usize;
        let out = resolve_co_task_mem_path_with(0, std::ptr::null_mut(), |ptr| {
            assert!(ptr.is_null());
            null_frees += 1;
        });
        assert_eq!(out, None);
        assert_eq!(null_frees, 1);

        // Empty UTF-16 string returns None and frees ONLY once (no double free).
        let mut empty_frees = 0usize;
        let out = resolve_co_task_mem_path_with(0, empty.as_mut_ptr(), |ptr| {
            assert_eq!(ptr, empty.as_mut_ptr());
            empty_frees += 1;
        });
        assert_eq!(out, None);
        assert_eq!(empty_frees, 1);

        // Whitespace-only UTF-16 string returns None and frees ONLY once (no double free).
        let mut ws_frees = 0usize;
        let out = resolve_co_task_mem_path_with(0, whitespace.as_mut_ptr(), |ptr| {
            assert_eq!(ptr, whitespace.as_mut_ptr());
            ws_frees += 1;
        });
        assert_eq!(out, None);
        assert_eq!(ws_frees, 1);

        // Valid UTF-16 string returns Some(PathBuf) and frees once.
        let mut ok_frees = 0usize;
        let out = resolve_co_task_mem_path_with(0, valid.as_mut_ptr(), |ptr| {
            assert_eq!(ptr, valid.as_mut_ptr());
            ok_frees += 1;
        });
        assert_eq!(out, Some(PathBuf::from(r"C:\Users\Alice\Desktop")));
        assert_eq!(ok_frees, 1);
    }

    #[test]
    fn win32_print_abi_structs_and_default_printer_query_are_well_formed() {
        assert_eq!(std::mem::size_of::<BITMAPINFOHEADER>(), 40);
        assert_eq!(std::mem::size_of::<PRINTPAGERANGE>(), 8);
        assert_eq!(
            std::mem::size_of::<DOCINFOW>(),
            if cfg!(target_pointer_width = "64") {
                40
            } else {
                20
            }
        );
        assert_eq!(
            std::mem::size_of::<PRINTDLGEXW>(),
            if cfg!(target_pointer_width = "64") {
                136
            } else {
                84
            }
        );
        if let Some(name) = default_printer_name() {
            assert!(!name.trim().is_empty());
        }
    }

    #[test]
    fn format_win32_exception_line_formats_code_and_address_without_allocating() {
        let mut buf = [0_u8; 96];
        let len = format_win32_exception_line(0xC000_0005, 0x0000_7FF6_1234_ABCD, &mut buf);
        let text = std::str::from_utf8(&buf[..len]).unwrap();
        assert_eq!(
            text,
            "[win32_exception] code=0xC0000005 addr=0x00007FF61234ABCD\r\n"
        );
        assert!(std::mem::size_of::<EXCEPTION_RECORD>() >= 24);
        assert_eq!(
            std::mem::size_of::<EXCEPTION_POINTERS>(),
            2 * std::mem::size_of::<usize>()
        );
    }

    #[test]
    fn set_app_user_model_id_validates_and_accepts_clean_id() {
        assert!(set_app_user_model_id("").is_err());
        assert!(set_app_user_model_id("Alyx Labs.PaperCraft").is_err());
        assert!(set_app_user_model_id("bad\nid").is_err());
        assert!(set_app_user_model_id(&"a".repeat(MAX_AUMID_CHARS + 1)).is_err());
        assert!(set_app_user_model_id("AlyxLabs.PaperCraft.Test").is_ok());
    }

    #[test]
    fn single_instance_pipe_server_forwards_unicode_paths_and_rejects_duplicate() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let key = format!("test_{}_{nanos}", std::process::id());
        let received: Arc<Mutex<Vec<PathBuf>>> = Arc::new(Mutex::new(Vec::new()));
        let recv_cb = Arc::clone(&received);
        let server = SingleInstancePipeServer::start(
            &key,
            Arc::new(move |paths| {
                if let Ok(mut guard) = recv_cb.lock() {
                    guard.extend(paths);
                }
            }),
        )
        .expect("pipe server should bind unique key");

        // Second server for the same instance key must fail cleanly.
        assert!(SingleInstancePipeServer::start(&key, Arc::new(|_| {})).is_none());

        let sent = vec![
            PathBuf::from(r"C:\Users\Alice\Notes\Linear Algebra.pcraft"),
            PathBuf::from(r"D:\Área de Trabalho\Backup.pcraftpkg"),
        ];
        assert!(try_send_open_files_to_running_instance(&key, &sent));

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while std::time::Instant::now() < deadline {
            if received.lock().is_ok_and(|g| g.len() == sent.len()) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(*received.lock().unwrap(), sent);

        // Clean shutdown must join without blocking.
        drop(server);
        assert!(!try_send_open_files_to_running_instance(&key, &sent));
    }

    #[test]
    fn single_instance_pipe_server_drops_immediately_without_client() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        for i in 0..5 {
            let key = format!("drop_race_{}_{nanos}_{i}", std::process::id());
            let server = SingleInstancePipeServer::start(&key, Arc::new(|_| {}))
                .expect("pipe server should bind unique key");
            drop(server);
        }
    }

    #[test]
    fn credential_store_roundtrips_and_deletes_cleanly() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let target = format!("PaperCraft.Test.E2EE.{}.{nanos}", std::process::id());
        let secret = [0xA5u8; 32];
        assert_eq!(credential_load_secret(&target).unwrap(), None);
        credential_store_secret(&target, &secret).unwrap();
        let loaded = credential_load_secret(&target).unwrap();
        let _ = credential_delete_secret(&target);
        assert_eq!(loaded, Some(secret.to_vec()));
        assert_eq!(credential_load_secret(&target).unwrap(), None);
        assert!(credential_store_secret("", &secret).is_err());
        assert!(credential_store_secret(&target, &[]).is_err());
    }

    #[test]
    fn monitor_handle_and_display_queries_reject_invalid_hwnds_without_panicking() {
        assert_eq!(monitor_handle_for_hwnd(0), 0);
        assert_eq!(monitor_handle_for_hwnd(-1), 0);
        assert!(display_monitor_info_for_hwnd(0).is_none());
        assert!(display_monitor_info_for_hwnd(-1).is_none());
        assert!(display_monitor_info_for_hmonitor(0).is_none());
        // Calling twice exercises the cached `OnceLock` `GetDpiForMonitor` path cleanly.
        let first = connected_display_monitors();
        let second = connected_display_monitors();
        assert_eq!(first.len(), second.len());
    }
}

const CRED_TYPE_GENERIC: u32 = 1;
const CRED_PERSIST_LOCAL_MACHINE: u32 = 2;
const CRED_MAX_BLOB_BYTES: usize = 2560;
const ERROR_NOT_FOUND_WIN32: u32 = 1168;

#[repr(C)]
struct CREDENTIALW {
    flags: u32,
    cred_type: u32,
    target_name: *mut u16,
    comment: *mut u16,
    last_written_low: u32,
    last_written_high: u32,
    credential_blob_size: u32,
    credential_blob: *mut u8,
    persist: u32,
    attribute_count: u32,
    attributes: *mut core::ffi::c_void,
    target_alias: *mut u16,
    user_name: *mut u16,
}

#[link(name = "advapi32")]
unsafe extern "system" {
    fn CredWriteW(credential: *const CREDENTIALW, flags: u32) -> i32;
    fn CredReadW(
        target_name: *const u16,
        cred_type: u32,
        flags: u32,
        credential: *mut *mut CREDENTIALW,
    ) -> i32;
    fn CredDeleteW(target_name: *const u16, cred_type: u32, flags: u32) -> i32;
    fn CredFree(buffer: *mut core::ffi::c_void);
}

struct OwnedCredentialPtr(*mut CREDENTIALW);

impl Drop for OwnedCredentialPtr {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: `self.0` was returned by `CredReadW` and must be freed once via `CredFree`.
            unsafe {
                CredFree(self.0.cast());
            }
            self.0 = std::ptr::null_mut();
        }
    }
}

fn encode_utf16_nul(raw: &str) -> Result<Vec<u16>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        return Err("Credential target name must be non-empty without NUL bytes.".to_string());
    }
    let mut wide: Vec<u16> = OsStr::new(trimmed).encode_wide().collect();
    wide.push(0);
    Ok(wide)
}

/// Persists an opaque device encryption key blob in Windows Credential Manager (local machine only,
/// never roaming and never written inside user document folders).
pub fn credential_store_secret(target: &str, secret: &[u8]) -> Result<(), String> {
    if secret.is_empty() || secret.len() > CRED_MAX_BLOB_BYTES {
        return Err(format!(
            "Credential secret size must be 1..={CRED_MAX_BLOB_BYTES} bytes."
        ));
    }
    let mut target_w = encode_utf16_nul(target)?;
    let mut user_w = encode_utf16_nul("papercraft-e2ee")?;
    let mut blob = secret.to_vec();
    let cred = CREDENTIALW {
        flags: 0,
        cred_type: CRED_TYPE_GENERIC,
        target_name: target_w.as_mut_ptr(),
        comment: std::ptr::null_mut(),
        last_written_low: 0,
        last_written_high: 0,
        credential_blob_size: blob.len() as u32,
        credential_blob: blob.as_mut_ptr(),
        persist: CRED_PERSIST_LOCAL_MACHINE,
        attribute_count: 0,
        attributes: std::ptr::null_mut(),
        target_alias: std::ptr::null_mut(),
        user_name: user_w.as_mut_ptr(),
    };
    // SAFETY: All pointers in `cred` remain valid and properly aligned for the synchronous call.
    let ok = unsafe { CredWriteW(&cred, 0) };
    for b in &mut blob {
        // SAFETY: Volatile zeroization clears the local key copy before freeing.
        unsafe { std::ptr::write_volatile(b, 0) };
    }
    if ok == 0 {
        // SAFETY: Retrieves the thread-local Win32 error code immediately after `CredWriteW`.
        let err = unsafe { GetLastError() };
        return Err(format!(
            "Windows Credential Manager write failed (error {err})."
        ));
    }
    Ok(())
}

/// Reads an opaque device encryption key blob from Windows Credential Manager (`Ok(None)` if absent).
pub fn credential_load_secret(target: &str) -> Result<Option<Vec<u8>>, String> {
    let target_w = encode_utf16_nul(target)?;
    let mut raw_ptr: *mut CREDENTIALW = std::ptr::null_mut();
    // SAFETY: `target_w` is NUL-terminated UTF-16 and `raw_ptr` receives a `CredFree`-owned pointer on success.
    let ok = unsafe { CredReadW(target_w.as_ptr(), CRED_TYPE_GENERIC, 0, &mut raw_ptr) };
    if ok == 0 {
        // SAFETY: Retrieves the thread-local Win32 error code immediately after `CredReadW`.
        let err = unsafe { GetLastError() };
        if err == ERROR_NOT_FOUND_WIN32 {
            return Ok(None);
        }
        return Err(format!(
            "Windows Credential Manager read failed (error {err})."
        ));
    }
    if raw_ptr.is_null() {
        return Ok(None);
    }
    let guard = OwnedCredentialPtr(raw_ptr);
    // SAFETY: `guard.0` was just returned non-null by `CredReadW` and remains valid until `guard` drops.
    let out = unsafe {
        let cred = &*guard.0;
        let len = cred.credential_blob_size as usize;
        if len == 0 || len > CRED_MAX_BLOB_BYTES || cred.credential_blob.is_null() {
            return Ok(None);
        }
        std::slice::from_raw_parts(cred.credential_blob, len).to_vec()
    };
    Ok(Some(out))
}

/// Deletes an opaque device encryption key blob from Windows Credential Manager.
pub fn credential_delete_secret(target: &str) -> Result<(), String> {
    let target_w = encode_utf16_nul(target)?;
    // SAFETY: `target_w` is a valid NUL-terminated UTF-16 target name.
    let ok = unsafe { CredDeleteW(target_w.as_ptr(), CRED_TYPE_GENERIC, 0) };
    if ok == 0 {
        // SAFETY: Retrieves the thread-local Win32 error code immediately after `CredDeleteW`.
        let err = unsafe { GetLastError() };
        if err != ERROR_NOT_FOUND_WIN32 {
            return Err(format!(
                "Windows Credential Manager delete failed (error {err})."
            ));
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Multi-monitor display enumeration for desktop window restoration
// ---------------------------------------------------------------------------

const MONITORINFOF_PRIMARY: u32 = 0x0000_0001;
const MONITOR_DEFAULTTONEAREST: u32 = 0x0000_0002;
const EDD_GET_DEVICE_INTERFACE_NAME: u32 = 0x0000_0001;
const MDT_EFFECTIVE_DPI: u32 = 0;
const CCHDEVICENAME: usize = 32;
const MAX_ENUMERATED_MONITORS: usize = 32;

#[repr(C)]
#[derive(Clone, Copy)]
struct WinRect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct MonitorInfoExW {
    cb_size: u32,
    rc_monitor: WinRect,
    rc_work: WinRect,
    dw_flags: u32,
    sz_device: [u16; CCHDEVICENAME],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct DisplayDeviceW {
    cb: u32,
    device_name: [u16; 32],
    device_string: [u16; 128],
    state_flags: u32,
    device_id: [u16; 128],
    device_key: [u16; 128],
}

#[link(name = "user32")]
unsafe extern "system" {
    fn EnumDisplayMonitors(
        hdc: *mut std::ffi::c_void,
        lprc_clip: *const WinRect,
        lpfn_enum: unsafe extern "system" fn(
            *mut std::ffi::c_void,
            *mut std::ffi::c_void,
            *mut WinRect,
            isize,
        ) -> i32,
        dw_data: isize,
    ) -> i32;
    fn GetMonitorInfoW(h_monitor: *mut std::ffi::c_void, lpmi: *mut MonitorInfoExW) -> i32;
    fn MonitorFromWindow(hwnd: *mut std::ffi::c_void, dw_flags: u32) -> *mut std::ffi::c_void;
    fn EnumDisplayDevicesW(
        lp_device: *const u16,
        i_dev_num: u32,
        lp_display_device: *mut DisplayDeviceW,
        dw_flags: u32,
    ) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleHandleW(lp_module_name: *const u16) -> *mut std::ffi::c_void;
    fn LoadLibraryW(lp_lib_file_name: *const u16) -> *mut std::ffi::c_void;
    fn GetProcAddress(
        h_module: *mut std::ffi::c_void,
        lp_proc_name: *const u8,
    ) -> *const std::ffi::c_void;
}

type GetDpiForMonitorFn =
    unsafe extern "system" fn(*mut std::ffi::c_void, u32, *mut u32, *mut u32) -> i32;

static GET_DPI_FOR_MONITOR: OnceLock<Option<GetDpiForMonitorFn>> = OnceLock::new();

fn cached_get_dpi_for_monitor() -> Option<GetDpiForMonitorFn> {
    *GET_DPI_FOR_MONITOR.get_or_init(|| {
        let dll_name: Vec<u16> = OsStr::new("Shcore.dll")
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        // SAFETY: `dll_name` is NUL-terminated UTF-16. Prefer an existing module handle and
        // otherwise load `Shcore.dll` once for process lifetime so monitor queries never churn
        // the OS loader lock on the UI thread.
        let mut module = unsafe { GetModuleHandleW(dll_name.as_ptr()) };
        if module.is_null() {
            // SAFETY: `dll_name` is a valid NUL-terminated UTF-16 system DLL name.
            module = unsafe { LoadLibraryW(dll_name.as_ptr()) };
        }
        if module.is_null() {
            return None;
        }
        // SAFETY: `c"GetDpiForMonitor"` is a valid NUL-terminated ASCII symbol in `Shcore.dll`.
        let proc = unsafe { GetProcAddress(module, c"GetDpiForMonitor".as_ptr().cast::<u8>()) };
        if proc.is_null() {
            return None;
        }
        // SAFETY: `GetDpiForMonitor` in `Shcore.dll` has the exact `extern "system"` ABI of
        // `GetDpiForMonitorFn`.
        Some(unsafe { std::mem::transmute::<*const std::ffi::c_void, GetDpiForMonitorFn>(proc) })
    })
}

fn decode_utf16_nul_terminated(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end]).trim().to_string()
}

fn query_monitor_scale_factor(hmonitor: *mut std::ffi::c_void) -> f64 {
    let Some(get_dpi) = cached_get_dpi_for_monitor() else {
        return 1.0;
    };
    let mut dpi_x: u32 = 96;
    let mut dpi_y: u32 = 96;
    // SAFETY: `hmonitor` is an active monitor handle and `dpi_x`/`dpi_y` are valid writable out-pointers.
    let hr = unsafe { get_dpi(hmonitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) };
    if hr == S_OK && dpi_x >= 48 {
        crate::display::sanitize_monitor_scale_factor(f64::from(dpi_x) / 96.0)
    } else {
        1.0
    }
}

fn query_monitor_hardware_identity(
    adapter_wide: &[u16; CCHDEVICENAME],
) -> (Option<String>, Option<String>) {
    // SAFETY: Zero-initializing `DisplayDeviceW` and setting `cb` matches Win32 `EnumDisplayDevicesW`.
    let mut dd: DisplayDeviceW = unsafe { std::mem::zeroed() };
    dd.cb = std::mem::size_of::<DisplayDeviceW>() as u32;
    // SAFETY: `adapter_wide` is NUL-terminated by `GetMonitorInfoW` and `dd` has `cb` initialized.
    let ok = unsafe {
        EnumDisplayDevicesW(
            adapter_wide.as_ptr(),
            0,
            &mut dd,
            EDD_GET_DEVICE_INTERFACE_NAME,
        )
    };
    if ok == 0 {
        return (None, None);
    }
    let dev_id = decode_utf16_nul_terminated(&dd.device_id);
    let dev_name = decode_utf16_nul_terminated(&dd.device_string);
    let id = (!dev_id.is_empty()).then(|| format!("win-monitor:{dev_id}"));
    let name = (!dev_name.is_empty()).then_some(dev_name);
    (id, name)
}

fn monitor_info_from_hmonitor(
    hmonitor: *mut std::ffi::c_void,
) -> Option<crate::DisplayMonitorInfo> {
    if hmonitor.is_null() {
        return None;
    }
    // SAFETY: Zero-initializing `MonitorInfoExW` and setting `cb_size` matches Win32 `GetMonitorInfoW`.
    let mut info: MonitorInfoExW = unsafe { std::mem::zeroed() };
    info.cb_size = std::mem::size_of::<MonitorInfoExW>() as u32;
    // SAFETY: `info` is validly sized with `cb_size` set for `MONITORINFOEXW`.
    if unsafe { GetMonitorInfoW(hmonitor, &mut info) } == 0 {
        return None;
    }
    let bounds = crate::DisplayRect::new(
        f64::from(info.rc_monitor.left),
        f64::from(info.rc_monitor.top),
        f64::from(info.rc_monitor.right.saturating_sub(info.rc_monitor.left)),
        f64::from(info.rc_monitor.bottom.saturating_sub(info.rc_monitor.top)),
    );
    if !bounds.is_valid() {
        return None;
    }
    let raw_work = crate::DisplayRect::new(
        f64::from(info.rc_work.left),
        f64::from(info.rc_work.top),
        f64::from(info.rc_work.right.saturating_sub(info.rc_work.left)),
        f64::from(info.rc_work.bottom.saturating_sub(info.rc_work.top)),
    );
    let work_area = if raw_work.is_valid() {
        raw_work
    } else {
        bounds
    };
    let adapter_name = decode_utf16_nul_terminated(&info.sz_device);
    let (hw_id, friendly_name) = query_monitor_hardware_identity(&info.sz_device);
    let id = hw_id.unwrap_or_else(|| {
        if adapter_name.is_empty() {
            format!(
                "win-bounds:{},{},{}x{}",
                info.rc_monitor.left,
                info.rc_monitor.top,
                info.rc_monitor.right.saturating_sub(info.rc_monitor.left),
                info.rc_monitor.bottom.saturating_sub(info.rc_monitor.top),
            )
        } else {
            format!("win-adapter:{adapter_name}")
        }
    });
    let name = friendly_name.unwrap_or(adapter_name);
    let scale_factor = query_monitor_scale_factor(hmonitor);
    let is_primary = (info.dw_flags & MONITORINFOF_PRIMARY) != 0;
    Some(crate::DisplayMonitorInfo {
        id,
        name,
        bounds,
        work_area,
        scale_factor,
        is_primary,
    })
}

unsafe extern "system" fn enum_display_monitors_cb(
    hmonitor: *mut std::ffi::c_void,
    _hdc: *mut std::ffi::c_void,
    _rect: *mut WinRect,
    data: isize,
) -> i32 {
    if data == 0 {
        return 0;
    }
    let list_ptr =
        std::ptr::with_exposed_provenance_mut::<Vec<crate::DisplayMonitorInfo>>(data as usize);
    // SAFETY: `data` points to the live stack `Vec<DisplayMonitorInfo>` inside `connected_display_monitors`.
    let list = unsafe { &mut *list_ptr };
    if list.len() >= MAX_ENUMERATED_MONITORS {
        return 0;
    }
    if let Some(info) = monitor_info_from_hmonitor(hmonitor) {
        list.push(info);
    }
    1
}

/// Enumerates all currently connected Windows display monitors with physical-pixel bounds,
/// taskbar-excluded work areas, per-monitor DPI scale factors, and stable monitor identifiers.
#[must_use]
pub fn connected_display_monitors() -> Vec<crate::DisplayMonitorInfo> {
    let mut monitors: Vec<crate::DisplayMonitorInfo> = Vec::new();
    let data = (&raw mut monitors).expose_provenance() as isize;
    // SAFETY: `EnumDisplayMonitors` invokes `enum_display_monitors_cb` synchronously on this thread
    // while `monitors` remains alive on the stack.
    unsafe {
        let _ = EnumDisplayMonitors(
            std::ptr::null_mut(),
            std::ptr::null(),
            enum_display_monitors_cb,
            data,
        );
    }
    monitors
}

/// Queries display monitor metadata for a Win32 `HMONITOR` handle without panicking.
#[must_use]
pub fn display_monitor_info_for_hmonitor(hmonitor: isize) -> Option<crate::DisplayMonitorInfo> {
    if hmonitor == 0 {
        return None;
    }
    let handle = std::ptr::without_provenance_mut::<std::ffi::c_void>(hmonitor as usize);
    monitor_info_from_hmonitor(handle)
}

/// Returns the opaque Win32 `HMONITOR` handle nearest to `hwnd`, or `0` when invalid.
///
/// Lightweight enough to poll for monitor changes without querying display device interfaces
/// or DPI DLLs.
#[must_use]
pub fn monitor_handle_for_hwnd(hwnd: isize) -> isize {
    if hwnd == 0 {
        return 0;
    }
    let handle = std::ptr::without_provenance_mut::<std::ffi::c_void>(hwnd as usize);
    // SAFETY: `IsWindow` validates `handle` before querying `MonitorFromWindow`.
    if unsafe { IsWindow(handle) } == 0 {
        return 0;
    }
    // SAFETY: `handle` is a validated live `HWND`.
    unsafe { MonitorFromWindow(handle, MONITOR_DEFAULTTONEAREST) as isize }
}

/// Queries display monitor metadata for the monitor nearest to a Win32 `HWND`.
#[must_use]
pub fn display_monitor_info_for_hwnd(hwnd: isize) -> Option<crate::DisplayMonitorInfo> {
    let hmonitor = monitor_handle_for_hwnd(hwnd);
    display_monitor_info_for_hmonitor(hmonitor)
}

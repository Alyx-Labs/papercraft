//! Localized JNI bridge for Android `GameActivity` (`MainActivity`), forwarding stylus telemetry,
//! window safe-area/IME insets, back gestures, lifecycle flush signals, SAF pickers, and clipboard.

#![allow(unsafe_code)]

use std::ffi::c_void;
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::Duration;

use jni::errors::LogErrorAndDefault;
use jni::objects::{JObject, JString, JValue, JValueOwned};
use jni::refs::Global;
use jni::sys::{jboolean, jfloat, jint, jlong, jobject};
use jni::{EnvUnowned, JavaVM, NativeMethod, jni_sig, jni_str};

use crate::ConnectedPenDevice;
use crate::android_ime::{
    AndroidImeState, AndroidTextEditEvent, IME_SESSION_FLAG_MULTILINE, IME_SESSION_FLAG_PASSWORD,
    char_index_to_utf16_offset,
};
use crate::android_motion::{
    AndroidFileEvent, AndroidFolderEvent, AndroidInsets, AndroidMotionState, AndroidPointerKind,
    AndroidSafEntry, AndroidStylusPointEvent, AndroidTouchClass, AndroidTouchPhase,
    AndroidTouchTransition, RawAndroidKeyEvent, RawAndroidSample, is_compact_phone_width_dp,
    is_stylus_sample, parse_connected_devices_summary, parse_saf_entries_tsv, parse_saf_stamp_tsv,
    read_staged_import_file, sanitize_smallest_screen_width_dp,
};

type RepaintWaker = Box<dyn Fn() + Send + Sync>;

#[derive(Default)]
struct AndroidPlatformState {
    motion: AndroidMotionState,
    ime: AndroidImeState,
    insets: AndroidInsets,
    smallest_screen_width_dp: u32,
    fullscreen: bool,
    pending_back_presses: u32,
    pending_lifecycle_flush: bool,
    pending_external_storage_rescan: bool,
    lifecycle_flush_seq: u64,
    completed_lifecycle_flush_seq: u64,
    connected_devices: Vec<ConnectedPenDevice>,
    devices_dirty: bool,
    last_pen_wall_time: Option<std::time::Instant>,
}

static JAVA_VM: OnceLock<JavaVM> = OnceLock::new();
static ACTIVITY_REF: OnceLock<Mutex<Option<Arc<Global<JObject<'static>>>>>> = OnceLock::new();
static PLATFORM_STATE: OnceLock<Mutex<AndroidPlatformState>> = OnceLock::new();
static LIFECYCLE_FLUSH_CV: OnceLock<Condvar> = OnceLock::new();
static REPAINT_WAKER: OnceLock<Mutex<Option<RepaintWaker>>> = OnceLock::new();

fn activity_ref_lock() -> &'static Mutex<Option<Arc<Global<JObject<'static>>>>> {
    ACTIVITY_REF.get_or_init(|| Mutex::new(None))
}

fn current_activity() -> Option<Arc<Global<JObject<'static>>>> {
    activity_ref_lock().lock().ok().and_then(|g| g.clone())
}

fn state_lock() -> &'static Mutex<AndroidPlatformState> {
    PLATFORM_STATE.get_or_init(|| Mutex::new(AndroidPlatformState::default()))
}

fn lifecycle_flush_cv() -> &'static Condvar {
    LIFECYCLE_FLUSH_CV.get_or_init(Condvar::new)
}

fn repaint_waker_lock() -> &'static Mutex<Option<RepaintWaker>> {
    REPAINT_WAKER.get_or_init(|| Mutex::new(None))
}

/// Registers an asynchronous UI repaint callback invoked when hover or JNI platform events arrive.
pub fn set_repaint_waker(waker: RepaintWaker) {
    if let Ok(mut guard) = repaint_waker_lock().lock() {
        *guard = Some(waker);
    }
}

fn request_repaint() {
    let _ = trigger_repaint();
}

fn trigger_repaint() -> bool {
    if let Ok(guard) = repaint_waker_lock().lock()
        && let Some(waker) = guard.as_ref()
    {
        waker();
        return true;
    }
    false
}

#[allow(clippy::too_many_arguments)]
extern "system" fn native_on_stylus_sample<'local>(
    mut unowned_env: EnvUnowned<'local>,
    _this: JObject<'local>,
    x_px: jfloat,
    y_px: jfloat,
    pressure: jfloat,
    tilt_rad: jfloat,
    orientation_rad: jfloat,
    distance: jfloat,
    pointer_id: jint,
    action: jint,
    tool_type: jint,
    button_state: jint,
    action_button: jint,
    flags: jint,
    pointer_count: jint,
    event_time_ms: jlong,
) {
    unowned_env
        .with_env(|_env| -> jni::errors::Result<()> {
            let sample = RawAndroidSample {
                x_px,
                y_px,
                pressure,
                tilt_rad,
                orientation_rad,
                distance,
                pointer_id,
                action,
                tool_type,
                button_state,
                action_button,
                flags,
                pointer_count,
                event_time_ms,
            };
            let is_pen = is_stylus_sample(&sample);
            let needs_repaint = state_lock().lock().ok().is_some_and(|mut guard| {
                if is_pen {
                    guard.last_pen_wall_time = Some(std::time::Instant::now());
                }
                guard.motion.push_raw_sample(sample)
            });
            if needs_repaint {
                request_repaint();
            }
            Ok(())
        })
        .resolve::<LogErrorAndDefault>();
}

#[allow(clippy::too_many_arguments)]
extern "system" fn native_on_stylus_key_event<'local>(
    mut unowned_env: EnvUnowned<'local>,
    _this: JObject<'local>,
    key_code: jint,
    scan_code: jint,
    action: jint,
    repeat_count: jint,
    canceled: jboolean,
    from_stylus_source: jboolean,
    down_time_ms: jlong,
    event_time_ms: jlong,
) -> jboolean {
    unowned_env
        .with_env(|_env| -> jni::errors::Result<jboolean> {
            let dispatch = state_lock()
                .lock()
                .ok()
                .map(|mut guard| {
                    guard.motion.push_key_event(RawAndroidKeyEvent {
                        key_code,
                        scan_code,
                        action,
                        repeat_count,
                        canceled,
                        from_stylus_source,
                        down_time_ms,
                        event_time_ms,
                    })
                })
                .unwrap_or_default();
            if dispatch.needs_repaint {
                request_repaint();
            }
            Ok(dispatch.handled)
        })
        .resolve::<LogErrorAndDefault>()
}

extern "system" fn native_on_stylus_tap_gesture<'local>(
    mut unowned_env: EnvUnowned<'local>,
    _this: JObject<'local>,
    button_index: jint,
    event_time_ms: jlong,
) {
    unowned_env
        .with_env(|_env| -> jni::errors::Result<()> {
            let is_primary = button_index == 0;
            let needs_repaint = state_lock()
                .lock()
                .ok()
                .is_some_and(|mut guard| guard.motion.push_tap_gesture(is_primary, event_time_ms));
            if needs_repaint {
                request_repaint();
            }
            Ok(())
        })
        .resolve::<LogErrorAndDefault>();
}

extern "system" fn native_on_input_reset<'local>(
    mut unowned_env: EnvUnowned<'local>,
    _this: JObject<'local>,
) {
    unowned_env
        .with_env(|_env| -> jni::errors::Result<()> {
            let needs_repaint = state_lock().lock().ok().is_some_and(|mut guard| {
                guard.last_pen_wall_time = None;
                guard.motion.reset_input_state()
            });
            if needs_repaint {
                request_repaint();
            }
            Ok(())
        })
        .resolve::<LogErrorAndDefault>();
}

extern "system" fn native_on_insets_changed<'local>(
    mut unowned_env: EnvUnowned<'local>,
    _this: JObject<'local>,
    top: jfloat,
    bottom: jfloat,
    left: jfloat,
    right: jfloat,
    ime_bottom: jfloat,
) {
    unowned_env
        .with_env(|_env| -> jni::errors::Result<()> {
            if let Ok(mut guard) = state_lock().lock() {
                guard.insets = AndroidInsets {
                    top,
                    bottom,
                    left,
                    right,
                    ime_bottom,
                }
                .sanitized();
            }
            request_repaint();
            Ok(())
        })
        .resolve::<LogErrorAndDefault>();
}

extern "system" fn native_on_display_metrics_changed<'local>(
    mut unowned_env: EnvUnowned<'local>,
    _this: JObject<'local>,
    smallest_screen_width_dp: jint,
) {
    unowned_env
        .with_env(|_env| -> jni::errors::Result<()> {
            if let Ok(mut guard) = state_lock().lock() {
                guard.smallest_screen_width_dp =
                    sanitize_smallest_screen_width_dp(smallest_screen_width_dp);
            }
            request_repaint();
            Ok(())
        })
        .resolve::<LogErrorAndDefault>();
}

extern "system" fn native_on_back_pressed<'local>(
    mut unowned_env: EnvUnowned<'local>,
    _this: JObject<'local>,
) {
    unowned_env
        .with_env(|_env| -> jni::errors::Result<()> {
            if let Ok(mut guard) = state_lock().lock() {
                guard.pending_back_presses = guard.pending_back_presses.saturating_add(1);
            }
            request_repaint();
            Ok(())
        })
        .resolve::<LogErrorAndDefault>();
}

extern "system" fn native_on_lifecycle_flush<'local>(
    mut unowned_env: EnvUnowned<'local>,
    _this: JObject<'local>,
) {
    unowned_env
        .with_env(|_env| -> jni::errors::Result<()> {
            let target_seq = state_lock().lock().ok().map(|mut guard| {
                guard.lifecycle_flush_seq = guard.lifecycle_flush_seq.wrapping_add(1);
                guard.pending_lifecycle_flush = true;
                guard.lifecycle_flush_seq
            });
            if trigger_repaint()
                && let Some(target) = target_seq
                && let Ok(guard) = state_lock().lock()
            {
                let _ = lifecycle_flush_cv().wait_timeout_while(
                    guard,
                    Duration::from_millis(500),
                    |g| g.completed_lifecycle_flush_seq != target,
                );
            }
            Ok(())
        })
        .resolve::<LogErrorAndDefault>();
}

extern "system" fn native_on_external_storage_changed<'local>(
    mut unowned_env: EnvUnowned<'local>,
    _this: JObject<'local>,
) {
    unowned_env
        .with_env(|_env| -> jni::errors::Result<()> {
            if let Ok(mut guard) = state_lock().lock() {
                guard.pending_external_storage_rescan = true;
            }
            request_repaint();
            Ok(())
        })
        .resolve::<LogErrorAndDefault>();
}

fn push_file_event_and_wake(event: AndroidFileEvent) {
    if let Ok(mut guard) = state_lock().lock() {
        guard.motion.push_file_event(event);
    }
    request_repaint();
}

extern "system" fn native_on_file_staged_opened<'local>(
    mut unowned_env: EnvUnowned<'local>,
    _this: JObject<'local>,
    jname: JString<'local>,
    jpath: JString<'local>,
    external: jboolean,
) {
    unowned_env
        .with_env(|env| -> jni::errors::Result<()> {
            let name = if jname.is_null() {
                "document".to_string()
            } else {
                jname.try_to_string(env)?
            };
            let staged_path = if jpath.is_null() {
                String::new()
            } else {
                jpath.try_to_string(env)?
            };
            if staged_path.trim().is_empty() {
                push_file_event_and_wake(AndroidFileEvent::Error(
                    "Error: Missing staged import path.".to_string(),
                ));
                return Ok(());
            }
            let event = match read_staged_import_file(Path::new(&staged_path), &name) {
                Ok(bytes) if external => AndroidFileEvent::ExternalOpened { name, bytes },
                Ok(bytes) => AndroidFileEvent::Opened { name, bytes },
                Err(err) => AndroidFileEvent::Error(format!("Error: {err}")),
            };
            push_file_event_and_wake(event);
            Ok(())
        })
        .resolve::<LogErrorAndDefault>();
}

extern "system" fn native_on_file_batch_started<'local>(
    mut unowned_env: EnvUnowned<'local>,
    _this: JObject<'local>,
    count: jint,
) {
    unowned_env
        .with_env(|_env| -> jni::errors::Result<()> {
            let safe_count = usize::try_from(count).unwrap_or(0);
            if let Ok(mut guard) = state_lock().lock() {
                guard
                    .motion
                    .push_file_event(AndroidFileEvent::OpenBatchStarted { count: safe_count });
            }
            request_repaint();
            Ok(())
        })
        .resolve::<LogErrorAndDefault>();
}

extern "system" fn native_on_file_batch_finished<'local>(
    mut unowned_env: EnvUnowned<'local>,
    _this: JObject<'local>,
) {
    unowned_env
        .with_env(|_env| -> jni::errors::Result<()> {
            if let Ok(mut guard) = state_lock().lock() {
                guard
                    .motion
                    .push_file_event(AndroidFileEvent::OpenBatchFinished);
            }
            request_repaint();
            Ok(())
        })
        .resolve::<LogErrorAndDefault>();
}

extern "system" fn native_on_file_result<'local>(
    mut unowned_env: EnvUnowned<'local>,
    _this: JObject<'local>,
    cancelled: jboolean,
    jmessage: JString<'local>,
) {
    unowned_env
        .with_env(|env| -> jni::errors::Result<()> {
            let msg = if jmessage.is_null() {
                String::new()
            } else {
                jmessage.try_to_string(env)?
            };
            let event = if cancelled {
                AndroidFileEvent::Cancelled
            } else if msg.starts_with("Error:") {
                AndroidFileEvent::Error(msg)
            } else {
                AndroidFileEvent::Saved {
                    message: if msg.is_empty() {
                        "File saved.".to_string()
                    } else {
                        msg
                    },
                }
            };
            if let Ok(mut guard) = state_lock().lock() {
                guard.motion.push_file_event(event);
            }
            request_repaint();
            Ok(())
        })
        .resolve::<LogErrorAndDefault>();
}

extern "system" fn native_on_folder_picked<'local>(
    mut unowned_env: EnvUnowned<'local>,
    _this: JObject<'local>,
    cancelled: jboolean,
    juri: JString<'local>,
    jlabel: JString<'local>,
    jerror: JString<'local>,
) {
    unowned_env
        .with_env(|env| -> jni::errors::Result<()> {
            let err_msg = if jerror.is_null() {
                String::new()
            } else {
                jerror.try_to_string(env)?
            };
            let event = if cancelled {
                AndroidFolderEvent::Cancelled
            } else if !err_msg.trim().is_empty() {
                AndroidFolderEvent::Error(err_msg)
            } else {
                let uri = if juri.is_null() {
                    String::new()
                } else {
                    juri.try_to_string(env)?
                };
                let label = if jlabel.is_null() {
                    String::new()
                } else {
                    jlabel.try_to_string(env)?
                };
                if uri.trim().is_empty() {
                    AndroidFolderEvent::Error("Selected Android folder URI was empty.".to_string())
                } else {
                    AndroidFolderEvent::Selected {
                        tree_uri: uri,
                        display_label: label,
                    }
                }
            };
            if let Ok(mut guard) = state_lock().lock() {
                guard.motion.push_folder_event(event);
            }
            request_repaint();
            Ok(())
        })
        .resolve::<LogErrorAndDefault>();
}

extern "system" fn native_on_stylus_devices_changed<'local>(
    mut unowned_env: EnvUnowned<'local>,
    _this: JObject<'local>,
    jsummary: JString<'local>,
) {
    unowned_env
        .with_env(|env| -> jni::errors::Result<()> {
            let summary = if jsummary.is_null() {
                String::new()
            } else {
                jsummary.try_to_string(env)?
            };
            if let Ok(mut guard) = state_lock().lock() {
                guard.connected_devices = parse_connected_devices_summary(&summary);
                guard.devices_dirty = true;
            }
            request_repaint();
            Ok(())
        })
        .resolve::<LogErrorAndDefault>();
}

extern "system" fn native_on_text_input_state<'local>(
    mut unowned_env: EnvUnowned<'local>,
    _this: JObject<'local>,
    session_gen: jlong,
    jtext: JString<'local>,
    sel_start: jint,
    sel_end: jint,
    dismissed: jboolean,
) {
    unowned_env
        .with_env(|env| -> jni::errors::Result<()> {
            if session_gen <= 0 {
                return Ok(());
            }
            let text = if jtext.is_null() {
                String::new()
            } else {
                jtext.try_to_string(env)?
            };
            let needs_repaint = state_lock().lock().ok().is_some_and(|mut guard| {
                guard.ime.push_state_update(
                    session_gen as u64,
                    &text,
                    sel_start,
                    sel_end,
                    dismissed,
                )
            });
            if needs_repaint {
                request_repaint();
            }
            Ok(())
        })
        .resolve::<LogErrorAndDefault>();
}

extern "system" fn native_on_editor_action<'local>(
    mut unowned_env: EnvUnowned<'local>,
    _this: JObject<'local>,
    session_gen: jlong,
    action: jint,
) {
    unowned_env
        .with_env(|_env| -> jni::errors::Result<()> {
            if session_gen <= 0 {
                return Ok(());
            }
            let needs_repaint = state_lock()
                .lock()
                .ok()
                .is_some_and(|mut guard| guard.ime.push_editor_action(session_gen as u64, action));
            if needs_repaint {
                request_repaint();
            }
            Ok(())
        })
        .resolve::<LogErrorAndDefault>();
}

/// Initializes the Android JNI bridge and registers native callbacks on `MainActivity`.
pub fn init_bridge(vm_ptr: *mut c_void, activity_ptr: *mut c_void) -> Result<(), String> {
    if vm_ptr.is_null() || activity_ptr.is_null() {
        return Err("Android JavaVM or Activity pointer was null".to_string());
    }
    // SAFETY: Android's GameActivity guarantees `vm_ptr` is a valid non-null `*mut JavaVM`
    // that outlives the process.
    let vm = unsafe { JavaVM::from_raw(vm_ptr.cast()) };
    let _ = JAVA_VM.set(vm);

    let vm = JAVA_VM
        .get()
        .ok_or_else(|| "Failed to store Android JavaVM".to_string())?;
    vm.attach_current_thread(|env| -> jni::errors::Result<()> {
        let raw_obj = activity_ptr as jobject;
        // SAFETY: `activity_ptr` is the live Activity JNI jobject owned by android-activity/GameActivity.
        let activity_cast = unsafe { env.as_cast_raw::<JObject>(&raw_obj) }?;
        let activity_obj: &JObject<'_> = &activity_cast;
        let global_ref = env.new_global_ref(activity_obj)?;
        if let Ok(mut guard) = activity_ref_lock().lock() {
            *guard = Some(Arc::new(global_ref));
        }
        let cls = env.get_object_class(activity_obj)?;
        let natives = [
            // SAFETY: Method name, signature "(FFFFFFIIIIIIIJ)V", and `native_on_stylus_sample` ABI match MainActivity.kt.
            unsafe {
                NativeMethod::from_raw_parts(
                    jni_str!("nativeOnStylusSample"),
                    jni_str!("(FFFFFFIIIIIIIJ)V"),
                    native_on_stylus_sample as *const () as *mut c_void,
                )
            },
            // SAFETY: Method name, signature "(IIIIZZJJ)Z", and `native_on_stylus_key_event` ABI match MainActivity.kt.
            unsafe {
                NativeMethod::from_raw_parts(
                    jni_str!("nativeOnStylusKeyEvent"),
                    jni_str!("(IIIIZZJJ)Z"),
                    native_on_stylus_key_event as *const () as *mut c_void,
                )
            },
            // SAFETY: Method name, signature "(IJ)V", and `native_on_stylus_tap_gesture` ABI match MainActivity.kt.
            unsafe {
                NativeMethod::from_raw_parts(
                    jni_str!("nativeOnStylusTapGesture"),
                    jni_str!("(IJ)V"),
                    native_on_stylus_tap_gesture as *const () as *mut c_void,
                )
            },
            // SAFETY: Method name, signature "()V", and `native_on_input_reset` ABI match MainActivity.kt.
            unsafe {
                NativeMethod::from_raw_parts(
                    jni_str!("nativeOnInputReset"),
                    jni_str!("()V"),
                    native_on_input_reset as *const () as *mut c_void,
                )
            },
            // SAFETY: Method name, signature "(FFFFF)V", and `native_on_insets_changed` ABI match MainActivity.kt.
            unsafe {
                NativeMethod::from_raw_parts(
                    jni_str!("nativeOnInsetsChanged"),
                    jni_str!("(FFFFF)V"),
                    native_on_insets_changed as *const () as *mut c_void,
                )
            },
            // SAFETY: Method name, signature "(I)V", and `native_on_display_metrics_changed` ABI match MainActivity.kt.
            unsafe {
                NativeMethod::from_raw_parts(
                    jni_str!("nativeOnDisplayMetricsChanged"),
                    jni_str!("(I)V"),
                    native_on_display_metrics_changed as *const () as *mut c_void,
                )
            },
            // SAFETY: Method name, signature "()V", and `native_on_back_pressed` ABI match MainActivity.kt.
            unsafe {
                NativeMethod::from_raw_parts(
                    jni_str!("nativeOnBackPressed"),
                    jni_str!("()V"),
                    native_on_back_pressed as *const () as *mut c_void,
                )
            },
            // SAFETY: Method name, signature "()V", and `native_on_lifecycle_flush` ABI match MainActivity.kt.
            unsafe {
                NativeMethod::from_raw_parts(
                    jni_str!("nativeOnLifecycleFlush"),
                    jni_str!("()V"),
                    native_on_lifecycle_flush as *const () as *mut c_void,
                )
            },
            // SAFETY: Method name, signature "()V", and `native_on_external_storage_changed` ABI match MainActivity.kt.
            unsafe {
                NativeMethod::from_raw_parts(
                    jni_str!("nativeOnExternalStorageChanged"),
                    jni_str!("()V"),
                    native_on_external_storage_changed as *const () as *mut c_void,
                )
            },
            // SAFETY: Method name, signature "(Ljava/lang/String;Ljava/lang/String;Z)V", and `native_on_file_staged_opened` ABI match MainActivity.kt.
            unsafe {
                NativeMethod::from_raw_parts(
                    jni_str!("nativeOnFileStagedOpened"),
                    jni_str!("(Ljava/lang/String;Ljava/lang/String;Z)V"),
                    native_on_file_staged_opened as *const () as *mut c_void,
                )
            },
            // SAFETY: Method name, signature "(I)V", and `native_on_file_batch_started` ABI match MainActivity.kt.
            unsafe {
                NativeMethod::from_raw_parts(
                    jni_str!("nativeOnFileBatchStarted"),
                    jni_str!("(I)V"),
                    native_on_file_batch_started as *const () as *mut c_void,
                )
            },
            // SAFETY: Method name, signature "()V", and `native_on_file_batch_finished` ABI match MainActivity.kt.
            unsafe {
                NativeMethod::from_raw_parts(
                    jni_str!("nativeOnFileBatchFinished"),
                    jni_str!("()V"),
                    native_on_file_batch_finished as *const () as *mut c_void,
                )
            },
            // SAFETY: Method name, signature "(ZLjava/lang/String;)V", and `native_on_file_result` ABI match MainActivity.kt.
            unsafe {
                NativeMethod::from_raw_parts(
                    jni_str!("nativeOnFileResult"),
                    jni_str!("(ZLjava/lang/String;)V"),
                    native_on_file_result as *const () as *mut c_void,
                )
            },
            // SAFETY: Method name, signature "(Ljava/lang/String;)V", and `native_on_stylus_devices_changed` ABI match MainActivity.kt.
            unsafe {
                NativeMethod::from_raw_parts(
                    jni_str!("nativeOnStylusDevicesChanged"),
                    jni_str!("(Ljava/lang/String;)V"),
                    native_on_stylus_devices_changed as *const () as *mut c_void,
                )
            },
            // SAFETY: Method name, signature "(JLjava/lang/String;IIZ)V", and `native_on_text_input_state` ABI match MainActivity.kt.
            unsafe {
                NativeMethod::from_raw_parts(
                    jni_str!("nativeOnTextInputState"),
                    jni_str!("(JLjava/lang/String;IIZ)V"),
                    native_on_text_input_state as *const () as *mut c_void,
                )
            },
            // SAFETY: Method name, signature "(JI)V", and `native_on_editor_action` ABI match MainActivity.kt.
            unsafe {
                NativeMethod::from_raw_parts(
                    jni_str!("nativeOnEditorAction"),
                    jni_str!("(JI)V"),
                    native_on_editor_action as *const () as *mut c_void,
                )
            },
            // SAFETY: Method name, signature "(ZLjava/lang/String;Ljava/lang/String;Ljava/lang/String;)V", and `native_on_folder_picked` ABI match MainActivity.kt.
            unsafe {
                NativeMethod::from_raw_parts(
                    jni_str!("nativeOnFolderPicked"),
                    jni_str!("(ZLjava/lang/String;Ljava/lang/String;Ljava/lang/String;)V"),
                    native_on_folder_picked as *const () as *mut c_void,
                )
            },
        ];
        // SAFETY: All `NativeMethod` entries have verified signatures matching Kotlin `external fun` declarations.
        unsafe { env.register_native_methods(&cls, &natives)? };
        if let Ok(JValueOwned::Int(sw_dp)) = env.call_method(
            activity_obj,
            jni_str!("getSmallestScreenWidthDp"),
            jni_sig!("()I"),
            &[],
        ) && let Ok(mut guard) = state_lock().lock()
        {
            guard.smallest_screen_width_dp = sanitize_smallest_screen_width_dp(sw_dp);
        }
        if let Ok(mut guard) = state_lock().lock() {
            guard.pending_back_presses = 0;
            guard.fullscreen = false;
            let _ = guard.motion.reset_input_state();
        }
        env.call_method(
            activity_obj,
            jni_str!("onRustBridgeReady"),
            jni_sig!("()V"),
            &[],
        )?;
        Ok(())
    })
    .map_err(|err| format!("Android JNI init failed: {err}"))
}

fn with_activity<T>(
    f: impl FnOnce(&mut jni::Env<'_>, &JObject<'_>) -> jni::errors::Result<T>,
) -> Option<T> {
    let vm = JAVA_VM.get()?;
    let activity = current_activity()?;
    vm.attach_current_thread(|env| f(env, activity.as_obj()))
        .ok()
}

pub fn drain_samples() -> Vec<crate::Sample> {
    state_lock()
        .lock()
        .map(|mut g| g.motion.drain_samples())
        .unwrap_or_default()
}

pub fn drain_point_events() -> Vec<AndroidStylusPointEvent> {
    state_lock()
        .lock()
        .map(|mut g| g.motion.drain_point_events())
        .unwrap_or_default()
}

pub fn drain_touch_transitions() -> Vec<AndroidTouchTransition> {
    state_lock()
        .lock()
        .map(|mut g| g.motion.drain_touch_transitions())
        .unwrap_or_default()
}

#[must_use]
pub fn pen_pointer_id() -> Option<u64> {
    state_lock()
        .lock()
        .ok()
        .and_then(|g| g.motion.pen_pointer_id())
}

#[must_use]
pub fn pen_in_contact() -> bool {
    state_lock()
        .lock()
        .ok()
        .is_some_and(|g| g.motion.pen_in_contact())
}

fn expire_post_lift(guard: &mut AndroidPlatformState) {
    let elapsed_ms = guard.last_pen_wall_time.map_or(i64::MAX, |t| {
        t.elapsed().as_millis().min(i64::MAX as u128) as i64
    });
    guard.motion.expire_post_lift_if_elapsed(elapsed_ms);
}

#[must_use]
pub fn pen_in_proximity() -> bool {
    state_lock().lock().ok().is_some_and(|mut g| {
        expire_post_lift(&mut g);
        g.motion.pen_in_proximity()
    })
}

#[must_use]
pub fn pointer_device_kind() -> AndroidPointerKind {
    state_lock()
        .lock()
        .map(|mut g| {
            expire_post_lift(&mut g);
            g.motion.pointer_device_kind()
        })
        .unwrap_or(AndroidPointerKind::Unknown)
}

#[must_use]
pub fn pen_end() -> Option<bool> {
    state_lock().lock().ok().and_then(|g| g.motion.pen_end())
}

#[must_use]
pub fn is_barrel_button_down() -> bool {
    state_lock()
        .lock()
        .ok()
        .is_some_and(|g| g.motion.barrel_down())
}

#[must_use]
pub fn is_secondary_barrel_button_down() -> bool {
    state_lock()
        .lock()
        .ok()
        .is_some_and(|g| g.motion.secondary_barrel_down())
}

#[must_use]
pub fn priority_button() -> Option<crate::input::StylusButtonId> {
    state_lock()
        .lock()
        .ok()
        .and_then(|g| g.motion.priority_button())
}

pub fn take_had_contact_in_frame() -> bool {
    state_lock()
        .lock()
        .map(|mut g| g.motion.take_had_contact_in_frame())
        .unwrap_or(false)
}

pub fn take_barrel_press_count() -> u32 {
    state_lock()
        .lock()
        .map(|mut g| g.motion.take_barrel_press_count())
        .unwrap_or(0)
}

pub fn take_secondary_barrel_press_count() -> u32 {
    state_lock()
        .lock()
        .map(|mut g| g.motion.take_secondary_barrel_press_count())
        .unwrap_or(0)
}

pub fn take_barrel_tap_gesture_count() -> u32 {
    state_lock()
        .lock()
        .map(|mut g| g.motion.take_barrel_tap_gesture_count())
        .unwrap_or(0)
}

pub fn take_secondary_barrel_tap_gesture_count() -> u32 {
    state_lock()
        .lock()
        .map(|mut g| g.motion.take_secondary_barrel_tap_gesture_count())
        .unwrap_or(0)
}

pub fn connected_pen_devices() -> Vec<ConnectedPenDevice> {
    state_lock()
        .lock()
        .map(|g| g.connected_devices.clone())
        .unwrap_or_default()
}

pub fn take_pen_devices_dirty() -> bool {
    state_lock()
        .lock()
        .map(|mut g| std::mem::take(&mut g.devices_dirty))
        .unwrap_or(false)
}

#[must_use]
pub fn safe_insets() -> AndroidInsets {
    state_lock().lock().map(|g| g.insets).unwrap_or_default()
}

/// Returns the current Android `Configuration.smallestScreenWidthDp` (`0` if unavailable).
#[must_use]
pub fn smallest_screen_width_dp() -> u32 {
    state_lock()
        .lock()
        .map(|g| g.smallest_screen_width_dp)
        .unwrap_or(0)
}

/// Returns `true` when running on a phone form factor (`smallestScreenWidthDp < 600`).
#[must_use]
pub fn is_compact_phone() -> bool {
    is_compact_phone_width_dp(smallest_screen_width_dp())
}

/// Returns `true` when Android immersive fullscreen mode is currently active.
#[must_use]
pub fn is_fullscreen() -> bool {
    state_lock().lock().map(|g| g.fullscreen).unwrap_or(false)
}

/// Toggles Android immersive fullscreen mode (hiding or showing system bars).
pub fn set_fullscreen(enabled: bool) {
    if let Ok(mut guard) = state_lock().lock() {
        guard.fullscreen = enabled;
    }
    let _ = with_activity(|env, activity| {
        env.call_method(
            activity,
            jni_str!("setFullscreen"),
            jni_sig!("(Z)V"),
            &[JValue::Bool(enabled)],
        )?;
        Ok(())
    });
    request_repaint();
}

pub fn take_back_pressed() -> bool {
    let (consumed, has_more) = state_lock()
        .lock()
        .map(|mut g| {
            if g.pending_back_presses > 0 {
                g.pending_back_presses -= 1;
                (true, g.pending_back_presses > 0)
            } else {
                (false, false)
            }
        })
        .unwrap_or((false, false));
    if has_more {
        request_repaint();
    }
    consumed
}

/// Synchronizes AndroidX `OnBackPressedCallback.isEnabled` with in-app back state.
pub fn set_system_back_enabled(enabled: bool) {
    let _ = with_activity(|env, activity| {
        env.call_method(
            activity,
            jni_str!("setSystemBackEnabled"),
            jni_sig!("(Z)V"),
            &[JValue::Bool(enabled)],
        )?;
        Ok(())
    });
}

/// Invokes Android's default system back behavior when no in-app history remains.
pub fn perform_default_system_back() {
    let _ = with_activity(|env, activity| {
        env.call_method(
            activity,
            jni_str!("performDefaultSystemBack"),
            jni_sig!("()V"),
            &[],
        )?;
        Ok(())
    });
}

pub fn take_lifecycle_flush() -> bool {
    state_lock()
        .lock()
        .map(|mut g| std::mem::take(&mut g.pending_lifecycle_flush))
        .unwrap_or(false)
}

pub fn mark_lifecycle_flush_complete() {
    if let Ok(mut guard) = state_lock().lock() {
        guard.completed_lifecycle_flush_seq = guard.lifecycle_flush_seq;
        lifecycle_flush_cv().notify_all();
    }
}

/// Returns `true` when Android observed an external SAF folder change or resumed into a
/// SAF-backed library and requests a live rescan.
pub fn take_external_storage_changed() -> bool {
    state_lock()
        .lock()
        .map(|mut g| std::mem::take(&mut g.pending_external_storage_rescan))
        .unwrap_or(false)
}

pub fn poll_file_events() -> Vec<AndroidFileEvent> {
    state_lock()
        .lock()
        .map(|mut g| g.motion.drain_file_events())
        .unwrap_or_default()
}

pub fn poll_folder_events() -> Vec<AndroidFolderEvent> {
    state_lock()
        .lock()
        .map(|mut g| g.motion.drain_folder_events())
        .unwrap_or_default()
}

pub fn open_folder_picker() {
    let called = with_activity(|env, activity| {
        env.call_method(activity, jni_str!("openFolderPicker"), jni_sig!("()V"), &[])?;
        Ok(())
    });
    if called.is_none() {
        if let Ok(mut guard) = state_lock().lock() {
            guard.motion.push_folder_event(AndroidFolderEvent::Error(
                "Failed to open Android folder picker.".to_string(),
            ));
        }
        request_repaint();
    }
}

pub fn saf_verify_tree_access(tree_uri: &str) -> Result<(), String> {
    let vm = JAVA_VM
        .get()
        .ok_or_else(|| "Android storage bridge is not initialized.".to_string())?;
    let activity =
        current_activity().ok_or_else(|| "Android activity is unavailable.".to_string())?;
    let err_str = vm
        .attach_current_thread(|env| -> jni::errors::Result<String> {
            let j_uri = env.new_string(tree_uri)?;
            let val = env.call_method(
                activity.as_obj(),
                jni_str!("safVerifyTreeAccess"),
                jni_sig!("(Ljava/lang/String;)Ljava/lang/String;"),
                &[JValue::from(&j_uri)],
            )?;
            match val {
                JValueOwned::Object(obj) if !obj.is_null() => {
                    let s = env.cast_local::<JString>(obj)?;
                    s.try_to_string(env)
                }
                _ => Ok(String::new()),
            }
        })
        .map_err(|err| format!("Android SAF access check failed: {err}"))?;
    if err_str.trim().is_empty() {
        Ok(())
    } else {
        Err(err_str)
    }
}

/// Asks Android's SAF document provider to refresh cached directory metadata for `tree_uri`
/// (with bounded timeout) and ensures live `ContentObserver` notifications are active.
pub fn saf_refresh_tree(tree_uri: &str) -> bool {
    let Some(vm) = JAVA_VM.get() else {
        return false;
    };
    let Some(activity) = current_activity() else {
        return false;
    };
    vm.attach_current_thread(|env| -> jni::errors::Result<bool> {
        let j_uri = env.new_string(tree_uri)?;
        let val = env.call_method(
            activity.as_obj(),
            jni_str!("safRefreshTree"),
            jni_sig!("(Ljava/lang/String;)Z"),
            &[JValue::from(&j_uri)],
        )?;
        match val {
            JValueOwned::Bool(ok) => Ok(ok),
            _ => Ok(false),
        }
    })
    .unwrap_or(false)
}

pub fn saf_available_bytes(tree_uri: &str) -> Option<u64> {
    let vm = JAVA_VM.get()?;
    let activity = current_activity()?;
    let bytes = vm
        .attach_current_thread(|env| -> jni::errors::Result<jlong> {
            let j_uri = env.new_string(tree_uri)?;
            let val = env.call_method(
                activity.as_obj(),
                jni_str!("safAvailableBytes"),
                jni_sig!("(Ljava/lang/String;)J"),
                &[JValue::from(&j_uri)],
            )?;
            match val {
                JValueOwned::Long(n) => Ok(n),
                _ => Ok(-1),
            }
        })
        .ok()?;
    u64::try_from(bytes).ok()
}

pub fn saf_list_entries(tree_uri: &str, subdir: &str) -> Result<Vec<AndroidSafEntry>, String> {
    let vm = JAVA_VM
        .get()
        .ok_or_else(|| "Android storage bridge is not initialized.".to_string())?;
    let activity =
        current_activity().ok_or_else(|| "Android activity is unavailable.".to_string())?;
    let raw = vm
        .attach_current_thread(|env| -> jni::errors::Result<String> {
            let j_uri = env.new_string(tree_uri)?;
            let j_sub = env.new_string(subdir)?;
            let val = env.call_method(
                activity.as_obj(),
                jni_str!("safListEntries"),
                jni_sig!("(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;"),
                &[JValue::from(&j_uri), JValue::from(&j_sub)],
            )?;
            match val {
                JValueOwned::Object(obj) if !obj.is_null() => {
                    let s = env.cast_local::<JString>(obj)?;
                    s.try_to_string(env)
                }
                _ => Ok(String::new()),
            }
        })
        .map_err(|err| format!("Android SAF list failed: {err}"))?;
    if let Some(err) = raw.strip_prefix("ERR:") {
        return Err(err.trim().to_string());
    }
    Ok(parse_saf_entries_tsv(&raw))
}

pub fn saf_read_file_to_stage(
    tree_uri: &str,
    subdir: &str,
    name: &str,
    dst_stage_path: &str,
) -> Result<bool, String> {
    let vm = JAVA_VM
        .get()
        .ok_or_else(|| "Android storage bridge is not initialized.".to_string())?;
    let activity =
        current_activity().ok_or_else(|| "Android activity is unavailable.".to_string())?;
    let res = vm
        .attach_current_thread(|env| -> jni::errors::Result<String> {
            let j_uri = env.new_string(tree_uri)?;
            let j_sub = env.new_string(subdir)?;
            let j_name = env.new_string(name)?;
            let j_dst = env.new_string(dst_stage_path)?;
            let val = env.call_method(
                activity.as_obj(),
                jni_str!("safReadFileToStage"),
                jni_sig!("(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;"),
                &[
                    JValue::from(&j_uri),
                    JValue::from(&j_sub),
                    JValue::from(&j_name),
                    JValue::from(&j_dst),
                ],
            )?;
            match val {
                JValueOwned::Object(obj) if !obj.is_null() => {
                    let s = env.cast_local::<JString>(obj)?;
                    s.try_to_string(env)
                }
                _ => Ok(String::new()),
            }
        })
        .map_err(|err| format!("Android SAF read failed: {err}"))?;
    if res == "OK" {
        Ok(true)
    } else if res == "NOT_FOUND" {
        Ok(false)
    } else {
        Err(res.strip_prefix("ERR:").unwrap_or(&res).trim().to_string())
    }
}

pub fn saf_write_staged_file_atomic(
    tree_uri: &str,
    subdir: &str,
    name: &str,
    staged_src_path: &str,
) -> Result<(u64, i64), String> {
    let vm = JAVA_VM
        .get()
        .ok_or_else(|| "Android storage bridge is not initialized.".to_string())?;
    let activity =
        current_activity().ok_or_else(|| "Android activity is unavailable.".to_string())?;
    let res = vm
        .attach_current_thread(|env| -> jni::errors::Result<String> {
            let j_uri = env.new_string(tree_uri)?;
            let j_sub = env.new_string(subdir)?;
            let j_name = env.new_string(name)?;
            let j_src = env.new_string(staged_src_path)?;
            let val = env.call_method(
                activity.as_obj(),
                jni_str!("safWriteStagedFileAtomic"),
                jni_sig!("(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;"),
                &[
                    JValue::from(&j_uri),
                    JValue::from(&j_sub),
                    JValue::from(&j_name),
                    JValue::from(&j_src),
                ],
            )?;
            match val {
                JValueOwned::Object(obj) if !obj.is_null() => {
                    let s = env.cast_local::<JString>(obj)?;
                    s.try_to_string(env)
                }
                _ => Ok(String::new()),
            }
        })
        .map_err(|err| format!("Android SAF atomic write failed: {err}"))?;
    if let Some(ok_payload) = res.strip_prefix("OK:") {
        Ok(parse_saf_stamp_tsv(ok_payload).unwrap_or((0, 0)))
    } else {
        Err(res.strip_prefix("ERR:").unwrap_or(&res).trim().to_string())
    }
}

pub fn saf_delete_file(tree_uri: &str, subdir: &str, name: &str) -> Result<bool, String> {
    let vm = JAVA_VM
        .get()
        .ok_or_else(|| "Android storage bridge is not initialized.".to_string())?;
    let activity =
        current_activity().ok_or_else(|| "Android activity is unavailable.".to_string())?;
    let res = vm
        .attach_current_thread(|env| -> jni::errors::Result<String> {
            let j_uri = env.new_string(tree_uri)?;
            let j_sub = env.new_string(subdir)?;
            let j_name = env.new_string(name)?;
            let val = env.call_method(
                activity.as_obj(),
                jni_str!("safDeleteFile"),
                jni_sig!(
                    "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;"
                ),
                &[
                    JValue::from(&j_uri),
                    JValue::from(&j_sub),
                    JValue::from(&j_name),
                ],
            )?;
            match val {
                JValueOwned::Object(obj) if !obj.is_null() => {
                    let s = env.cast_local::<JString>(obj)?;
                    s.try_to_string(env)
                }
                _ => Ok(String::new()),
            }
        })
        .map_err(|err| format!("Android SAF delete failed: {err}"))?;
    if res == "OK" {
        Ok(true)
    } else if res == "NOT_FOUND" {
        Ok(false)
    } else {
        Err(res.strip_prefix("ERR:").unwrap_or(&res).trim().to_string())
    }
}

pub fn saf_rename_file(
    tree_uri: &str,
    src_subdir: &str,
    src_name: &str,
    dst_subdir: &str,
    dst_name: &str,
) -> Result<(), String> {
    let vm = JAVA_VM
        .get()
        .ok_or_else(|| "Android storage bridge is not initialized.".to_string())?;
    let activity =
        current_activity().ok_or_else(|| "Android activity is unavailable.".to_string())?;
    let res = vm
        .attach_current_thread(|env| -> jni::errors::Result<String> {
            let j_uri = env.new_string(tree_uri)?;
            let j_ss = env.new_string(src_subdir)?;
            let j_sn = env.new_string(src_name)?;
            let j_ds = env.new_string(dst_subdir)?;
            let j_dn = env.new_string(dst_name)?;
            let val = env.call_method(
                activity.as_obj(),
                jni_str!("safRenameFile"),
                jni_sig!("(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;"),
                &[
                    JValue::from(&j_uri),
                    JValue::from(&j_ss),
                    JValue::from(&j_sn),
                    JValue::from(&j_ds),
                    JValue::from(&j_dn),
                ],
            )?;
            match val {
                JValueOwned::Object(obj) if !obj.is_null() => {
                    let s = env.cast_local::<JString>(obj)?;
                    s.try_to_string(env)
                }
                _ => Ok(String::new()),
            }
        })
        .map_err(|err| format!("Android SAF rename failed: {err}"))?;
    if res == "OK" {
        Ok(())
    } else {
        Err(res.strip_prefix("ERR:").unwrap_or(&res).trim().to_string())
    }
}

pub fn saf_release_tree_permission(tree_uri: &str) {
    let _ = with_activity(|env, activity| {
        let j_uri = env.new_string(tree_uri)?;
        env.call_method(
            activity,
            jni_str!("safReleaseTreePermission"),
            jni_sig!("(Ljava/lang/String;)V"),
            &[JValue::from(&j_uri)],
        )?;
        Ok(())
    });
}

/// Queues a file bridge error event for display in the UI and wakes the repaint loop.
pub fn report_file_error(message: String) {
    report_file_bridge_error(message);
}

fn report_file_bridge_error(message: String) {
    push_file_event_and_wake(AndroidFileEvent::Error(message));
}

pub fn open_document_picker(mime_types_csv: &str, extensions_csv: &str, allow_multiple: bool) {
    let called = with_activity(|env, activity| {
        let j_mimes = env.new_string(mime_types_csv)?;
        let j_exts = env.new_string(extensions_csv)?;
        env.call_method(
            activity,
            jni_str!("openDocumentPicker"),
            jni_sig!("(Ljava/lang/String;Ljava/lang/String;Z)V"),
            &[
                JValue::from(&j_mimes),
                JValue::from(&j_exts),
                JValue::Bool(allow_multiple),
            ],
        )?;
        Ok(())
    });
    if called.is_none() {
        report_file_bridge_error("Error: Failed to open Android file picker.".to_string());
    }
}

pub fn open_image_picker() {
    let called = with_activity(|env, activity| {
        env.call_method(activity, jni_str!("openImagePicker"), jni_sig!("()V"), &[])?;
        Ok(())
    });
    if called.is_none() {
        report_file_bridge_error("Error: Failed to open Android image picker.".to_string());
    }
}

/// Passes an already-staged export file path to Android SAF without copying bytes onto the JVM heap.
pub fn save_staged_document(mime_type: &str, suggested_name: &str, staged_path: &str) {
    let called = with_activity(|env, activity| {
        let j_mime = env.new_string(mime_type)?;
        let j_name = env.new_string(suggested_name)?;
        let j_path = env.new_string(staged_path)?;
        env.call_method(
            activity,
            jni_str!("saveStagedDocument"),
            jni_sig!("(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)V"),
            &[
                JValue::from(&j_mime),
                JValue::from(&j_name),
                JValue::from(&j_path),
            ],
        )?;
        Ok(())
    });
    if called.is_none() {
        let _ = std::fs::remove_file(staged_path);
        report_file_bridge_error("Error: Failed to start Android save dialog.".to_string());
    }
}

pub fn save_document_bytes(mime_type: &str, suggested_name: &str, bytes: &[u8]) {
    if bytes.is_empty() {
        report_file_bridge_error("Error: Export produced empty data (0 bytes).".to_string());
        return;
    }
    let called = with_activity(|env, activity| {
        let j_mime = env.new_string(mime_type)?;
        let j_name = env.new_string(suggested_name)?;
        let j_bytes = env.byte_array_from_slice(bytes)?;
        env.call_method(
            activity,
            jni_str!("saveDocumentBytes"),
            jni_sig!("(Ljava/lang/String;Ljava/lang/String;[B)V"),
            &[
                JValue::from(&j_mime),
                JValue::from(&j_name),
                JValue::from(&j_bytes),
            ],
        )?;
        Ok(())
    });
    if called.is_none() {
        report_file_bridge_error(
            "Error: Failed to pass export bytes to Android save dialog.".to_string(),
        );
    }
}

/// Dispatches an in-memory PDF to Android's native `PrintManager` print service.
pub fn print_pdf_bytes(
    job_name: &str,
    pdf_bytes: &[u8],
    page_count: u32,
    default_landscape: bool,
) -> Result<(), String> {
    let vm = JAVA_VM
        .get()
        .ok_or_else(|| "Android print bridge is not initialized.".to_string())?;
    let activity = current_activity()
        .ok_or_else(|| "Android activity is unavailable for printing.".to_string())?;
    vm.attach_current_thread(|env| -> jni::errors::Result<()> {
        let j_name = env.new_string(job_name)?;
        let j_bytes = env.byte_array_from_slice(pdf_bytes)?;
        env.call_method(
            activity.as_obj(),
            jni_str!("printPdfBytes"),
            jni_sig!("(Ljava/lang/String;[BIZ)V"),
            &[
                JValue::from(&j_name),
                JValue::from(&j_bytes),
                JValue::Int(page_count.clamp(1, i32::MAX as u32) as jint),
                JValue::Bool(default_landscape),
            ],
        )?;
        Ok(())
    })
    .map_err(|err| format!("Failed to launch Android Print Service: {err}"))
}

pub fn open_external_url(url: &str) {
    let _ = with_activity(|env, activity| {
        let j_url = env.new_string(url)?;
        env.call_method(
            activity,
            jni_str!("openExternalUrl"),
            jni_sig!("(Ljava/lang/String;)V"),
            &[JValue::from(&j_url)],
        )?;
        Ok(())
    });
}

pub fn read_clipboard_text() -> Option<String> {
    with_activity(|env, activity| {
        let val = env.call_method(
            activity,
            jni_str!("readClipboardText"),
            jni_sig!("()Ljava/lang/String;"),
            &[],
        )?;
        match val {
            JValueOwned::Object(obj) if !obj.is_null() => {
                let s = env.cast_local::<JString>(obj)?;
                let text = s.try_to_string(env)?;
                let normalized = if text.contains('\r') {
                    text.replace("\r\n", "\n").replace('\r', "\n")
                } else {
                    text
                };
                Ok((!normalized.is_empty()).then_some(normalized))
            }
            _ => Ok(None),
        }
    })
    .flatten()
}

pub fn write_clipboard_text(text: &str) {
    let _ = with_activity(|env, activity| {
        let j_text = env.new_string(text)?;
        env.call_method(
            activity,
            jni_str!("writeClipboardText"),
            jni_sig!("(Ljava/lang/String;)V"),
            &[JValue::from(&j_text)],
        )?;
        Ok(())
    });
}

/// Drains queued Android `GameTextInput` incremental text editing events.
pub fn drain_text_edit_events() -> Vec<AndroidTextEditEvent> {
    state_lock()
        .lock()
        .map(|mut g| g.ime.drain_events())
        .unwrap_or_default()
}

/// Resets the Android `GameTextInput` buffer and IME editor flags when text-widget focus changes.
pub fn sync_text_input_session(
    text: &str,
    sel_start_char: usize,
    sel_end_char: usize,
    is_password: bool,
    is_multiline: bool,
) {
    let Ok(mut guard) = state_lock().lock() else {
        return;
    };
    let session_gen = guard
        .ime
        .reset_session(text, sel_start_char, sel_end_char, is_multiline);
    drop(guard);

    let sel_start_u16 = char_index_to_utf16_offset(text, sel_start_char);
    let sel_end_u16 = char_index_to_utf16_offset(text, sel_end_char);
    let mut flags: jint = 0;
    if is_password {
        flags |= IME_SESSION_FLAG_PASSWORD;
    }
    if is_multiline {
        flags |= IME_SESSION_FLAG_MULTILINE;
    }
    let _ = with_activity(|env, activity| {
        let j_text = env.new_string(text)?;
        env.call_method(
            activity,
            jni_str!("syncTextInputSession"),
            jni_sig!("(JLjava/lang/String;III)V"),
            &[
                JValue::Long(session_gen as jlong),
                JValue::from(&j_text),
                JValue::Int(sel_start_u16),
                JValue::Int(sel_end_u16),
                JValue::Int(flags),
            ],
        )?;
        Ok(())
    });
}

/// Stores a base64-encoded account key encrypted under Android Keystore hardware-backed AES-GCM.
pub fn keystore_store_secret(account_key: &str, secret_b64: &str) -> Result<(), String> {
    let vm = JAVA_VM
        .get()
        .ok_or_else(|| "Android keystore bridge is not initialized.".to_string())?;
    let activity =
        current_activity().ok_or_else(|| "Android activity is unavailable.".to_string())?;
    let res = vm
        .attach_current_thread(|env| -> jni::errors::Result<String> {
            let j_acct = env.new_string(account_key)?;
            let j_secret = env.new_string(secret_b64)?;
            let val = env.call_method(
                activity.as_obj(),
                jni_str!("keystoreStoreSecret"),
                jni_sig!("(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;"),
                &[JValue::from(&j_acct), JValue::from(&j_secret)],
            )?;
            match val {
                JValueOwned::Object(obj) if !obj.is_null() => {
                    let s = env.cast_local::<JString>(obj)?;
                    s.try_to_string(env)
                }
                _ => Ok(String::new()),
            }
        })
        .map_err(|err| format!("Android Keystore store failed: {err}"))?;
    if res == "OK" {
        Ok(())
    } else {
        Err(res.strip_prefix("ERR:").unwrap_or(&res).trim().to_string())
    }
}

/// Loads a base64-encoded account key previously protected by Android Keystore (`Ok(None)` if absent).
pub fn keystore_load_secret(account_key: &str) -> Result<Option<String>, String> {
    let vm = JAVA_VM
        .get()
        .ok_or_else(|| "Android keystore bridge is not initialized.".to_string())?;
    let activity =
        current_activity().ok_or_else(|| "Android activity is unavailable.".to_string())?;
    let res = vm
        .attach_current_thread(|env| -> jni::errors::Result<String> {
            let j_acct = env.new_string(account_key)?;
            let val = env.call_method(
                activity.as_obj(),
                jni_str!("keystoreLoadSecret"),
                jni_sig!("(Ljava/lang/String;)Ljava/lang/String;"),
                &[JValue::from(&j_acct)],
            )?;
            match val {
                JValueOwned::Object(obj) if !obj.is_null() => {
                    let s = env.cast_local::<JString>(obj)?;
                    s.try_to_string(env)
                }
                _ => Ok(String::new()),
            }
        })
        .map_err(|err| format!("Android Keystore load failed: {err}"))?;
    if res == "NOT_FOUND" {
        Ok(None)
    } else if let Some(b64) = res.strip_prefix("OK:") {
        Ok(Some(b64.to_string()))
    } else {
        Err(res.strip_prefix("ERR:").unwrap_or(&res).trim().to_string())
    }
}

/// Removes an account key entry from Android Keystore-backed encrypted preferences.
pub fn keystore_delete_secret(account_key: &str) -> Result<(), String> {
    let vm = JAVA_VM
        .get()
        .ok_or_else(|| "Android keystore bridge is not initialized.".to_string())?;
    let activity =
        current_activity().ok_or_else(|| "Android activity is unavailable.".to_string())?;
    let res = vm
        .attach_current_thread(|env| -> jni::errors::Result<String> {
            let j_acct = env.new_string(account_key)?;
            let val = env.call_method(
                activity.as_obj(),
                jni_str!("keystoreDeleteSecret"),
                jni_sig!("(Ljava/lang/String;)Ljava/lang/String;"),
                &[JValue::from(&j_acct)],
            )?;
            match val {
                JValueOwned::Object(obj) if !obj.is_null() => {
                    let s = env.cast_local::<JString>(obj)?;
                    s.try_to_string(env)
                }
                _ => Ok(String::new()),
            }
        })
        .map_err(|err| format!("Android Keystore delete failed: {err}"))?;
    if res == "OK" {
        Ok(())
    } else {
        Err(res.strip_prefix("ERR:").unwrap_or(&res).trim().to_string())
    }
}

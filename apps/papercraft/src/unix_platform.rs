//! Safe Linux and macOS platform hooks for native file dialogs, clipboard text/image
//! transfer, external URLs, native printing, and connected pen digitizer detection.

#[cfg(target_os = "linux")]
use std::collections::HashMap;
#[cfg(target_os = "linux")]
use std::io::ErrorKind;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
#[cfg(target_os = "linux")]
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
#[cfg(target_os = "linux")]
use std::time::{SystemTime, UNIX_EPOCH};

use papercraft_tablet::ClipboardImage;
use papercraft_ui_egui::{
    ClipboardImagePayload, FileDialogKind, PickedFolderEvent, PickedOpenFile, PlatformHooks,
    PrintDestinationKind, PrintPdfPayload,
};

use crate::{cached_dir, is_safe_external_url, remember_parent_dir};

const MAX_CLIPBOARD_IMAGE_BYTES: usize = 32 * 1024 * 1024;
const MAX_CLIPBOARD_TEXT_BYTES: usize = 4 * 1024 * 1024;
#[cfg(any(not(target_os = "macos"), test))]
const PREFERRED_IMAGE_MIMES: [&str; 7] = [
    "image/png",
    "image/jpeg",
    "image/svg+xml",
    "image/webp",
    "image/bmp",
    "image/gif",
    "image/tiff",
];

#[cfg(target_os = "macos")]
struct MacosKeychainKeyStore;

#[cfg(target_os = "macos")]
impl papercraft_sync::SecureKeyStore for MacosKeychainKeyStore {
    fn backend_name(&self) -> &'static str {
        "macOS Keychain"
    }

    fn is_persistent(&self) -> bool {
        true
    }

    fn store_dek(
        &self,
        account_key: &str,
        dek: &papercraft_sync::AccountDek,
    ) -> Result<(), papercraft_sync::KeyStoreError> {
        papercraft_tablet::macos::keychain_store_secret(
            "ink.papercraft.app.e2ee",
            account_key,
            dek.as_bytes(),
        )
        .map_err(papercraft_sync::KeyStoreError::Io)
    }

    fn load_dek(
        &self,
        account_key: &str,
    ) -> Result<Option<papercraft_sync::AccountDek>, papercraft_sync::KeyStoreError> {
        match papercraft_tablet::macos::keychain_load_secret("ink.papercraft.app.e2ee", account_key)
            .map_err(papercraft_sync::KeyStoreError::Io)?
        {
            Some(raw) => papercraft_sync::AccountDek::from_bytes(&raw)
                .map(Some)
                .map_err(|_| papercraft_sync::KeyStoreError::Corrupt),
            None => Ok(None),
        }
    }

    fn delete_dek(&self, account_key: &str) -> Result<(), papercraft_sync::KeyStoreError> {
        papercraft_tablet::macos::keychain_delete_secret("ink.papercraft.app.e2ee", account_key)
            .map_err(papercraft_sync::KeyStoreError::Io)
    }
}

#[cfg(target_os = "linux")]
struct LinuxSecretServiceKeyStore {
    available: bool,
}

#[cfg(target_os = "linux")]
impl LinuxSecretServiceKeyStore {
    fn probe() -> Self {
        let available = zbus::blocking::Connection::session()
            .ok()
            .and_then(|conn| {
                zbus::blocking::Proxy::new(
                    &conn,
                    "org.freedesktop.secrets",
                    "/org/freedesktop/secrets",
                    "org.freedesktop.Secret.Service",
                )
                .ok()
            })
            .is_some();
        Self { available }
    }

    fn search_items(
        &self,
        conn: &zbus::blocking::Connection,
        account_key: &str,
    ) -> Result<
        (
            Vec<zbus::zvariant::OwnedObjectPath>,
            Vec<zbus::zvariant::OwnedObjectPath>,
        ),
        papercraft_sync::KeyStoreError,
    > {
        let svc = zbus::blocking::Proxy::new(
            conn,
            "org.freedesktop.secrets",
            "/org/freedesktop/secrets",
            "org.freedesktop.Secret.Service",
        )
        .map_err(|e| papercraft_sync::KeyStoreError::Unavailable(e.to_string()))?;
        let mut attrs: HashMap<&str, &str> = HashMap::new();
        attrs.insert("application", "ink.papercraft.app");
        attrs.insert("account_id", account_key);
        svc.call("SearchItems", &(attrs,))
            .map_err(|e| papercraft_sync::KeyStoreError::Unavailable(e.to_string()))
    }
}

#[cfg(target_os = "linux")]
impl papercraft_sync::SecureKeyStore for LinuxSecretServiceKeyStore {
    fn backend_name(&self) -> &'static str {
        if self.available {
            "Linux Secret Service"
        } else {
            "Session memory only"
        }
    }

    fn is_persistent(&self) -> bool {
        self.available
    }

    fn store_dek(
        &self,
        account_key: &str,
        dek: &papercraft_sync::AccountDek,
    ) -> Result<(), papercraft_sync::KeyStoreError> {
        let conn = zbus::blocking::Connection::session()
            .map_err(|e| papercraft_sync::KeyStoreError::Unavailable(e.to_string()))?;
        let svc = zbus::blocking::Proxy::new(
            &conn,
            "org.freedesktop.secrets",
            "/org/freedesktop/secrets",
            "org.freedesktop.Secret.Service",
        )
        .map_err(|e| papercraft_sync::KeyStoreError::Unavailable(e.to_string()))?;
        let (_, session_path): (zbus::zvariant::OwnedValue, zbus::zvariant::OwnedObjectPath) = svc
            .call("OpenSession", &("plain", zbus::zvariant::Value::from("")))
            .map_err(|e| papercraft_sync::KeyStoreError::Unavailable(e.to_string()))?;
        let coll = zbus::blocking::Proxy::new(
            &conn,
            "org.freedesktop.secrets",
            "/org/freedesktop/secrets/aliases/default",
            "org.freedesktop.Secret.Collection",
        )
        .map_err(|e| papercraft_sync::KeyStoreError::Unavailable(e.to_string()))?;
        let mut attrs: HashMap<&str, &str> = HashMap::new();
        attrs.insert("application", "ink.papercraft.app");
        attrs.insert("account_id", account_key);
        let mut props: HashMap<&str, zbus::zvariant::Value<'_>> = HashMap::new();
        props.insert(
            "org.freedesktop.Secret.Item.Label",
            zbus::zvariant::Value::from(format!("PaperCraft E2EE ({account_key})")),
        );
        if let Ok(attr_val) = zbus::zvariant::Value::try_from(attrs) {
            props.insert("org.freedesktop.Secret.Item.Attributes", attr_val);
        }
        let secret = (
            session_path,
            Vec::<u8>::new(),
            dek.as_bytes().to_vec(),
            "application/octet-stream",
        );
        let _res: (
            zbus::zvariant::OwnedObjectPath,
            zbus::zvariant::OwnedObjectPath,
        ) = coll
            .call("CreateItem", &(props, secret, true))
            .map_err(|e| papercraft_sync::KeyStoreError::Unavailable(e.to_string()))?;
        Ok(())
    }

    fn load_dek(
        &self,
        account_key: &str,
    ) -> Result<Option<papercraft_sync::AccountDek>, papercraft_sync::KeyStoreError> {
        let conn = zbus::blocking::Connection::session()
            .map_err(|e| papercraft_sync::KeyStoreError::Unavailable(e.to_string()))?;
        let (unlocked, _locked) = self.search_items(&conn, account_key)?;
        let Some(item_path) = unlocked.into_iter().next() else {
            return Ok(None);
        };
        let svc = zbus::blocking::Proxy::new(
            &conn,
            "org.freedesktop.secrets",
            "/org/freedesktop/secrets",
            "org.freedesktop.Secret.Service",
        )
        .map_err(|e| papercraft_sync::KeyStoreError::Unavailable(e.to_string()))?;
        let (_, session_path): (zbus::zvariant::OwnedValue, zbus::zvariant::OwnedObjectPath) = svc
            .call("OpenSession", &("plain", zbus::zvariant::Value::from("")))
            .map_err(|e| papercraft_sync::KeyStoreError::Unavailable(e.to_string()))?;
        let item = zbus::blocking::Proxy::new(
            &conn,
            "org.freedesktop.secrets",
            item_path.as_str(),
            "org.freedesktop.Secret.Item",
        )
        .map_err(|e| papercraft_sync::KeyStoreError::Unavailable(e.to_string()))?;
        let (_sess, _params, value, _ct): (
            zbus::zvariant::OwnedObjectPath,
            Vec<u8>,
            Vec<u8>,
            String,
        ) = item
            .call("GetSecret", &(&session_path,))
            .map_err(|e| papercraft_sync::KeyStoreError::Unavailable(e.to_string()))?;
        papercraft_sync::AccountDek::from_bytes(&value)
            .map(Some)
            .map_err(|_| papercraft_sync::KeyStoreError::Corrupt)
    }

    fn delete_dek(&self, account_key: &str) -> Result<(), papercraft_sync::KeyStoreError> {
        let conn = zbus::blocking::Connection::session()
            .map_err(|e| papercraft_sync::KeyStoreError::Unavailable(e.to_string()))?;
        let (unlocked, locked) = self.search_items(&conn, account_key)?;
        for path in unlocked.into_iter().chain(locked) {
            if let Ok(item) = zbus::blocking::Proxy::new(
                &conn,
                "org.freedesktop.secrets",
                path.as_str(),
                "org.freedesktop.Secret.Item",
            ) {
                let _ = item.call::<_, _, zbus::zvariant::OwnedObjectPath>("Delete", &());
            }
        }
        Ok(())
    }
}

pub fn unix_platform_key_store() -> Arc<dyn papercraft_sync::SecureKeyStore> {
    #[cfg(target_os = "macos")]
    {
        Arc::new(MacosKeychainKeyStore)
    }
    #[cfg(target_os = "linux")]
    {
        Arc::new(LinuxSecretServiceKeyStore::probe())
    }
    #[cfg(all(not(target_os = "macos"), not(target_os = "linux")))]
    {
        Arc::new(papercraft_sync::MemoryOnlyKeyStore::new())
    }
}

pub fn install_platform_hooks() -> (Option<()>, PlatformHooks) {
    let last_dir: Arc<Mutex<Option<PathBuf>>> = Arc::new(Mutex::new(None));
    let save_dir = Arc::clone(&last_dir);
    let open_dir = Arc::clone(&last_dir);
    let open_multi_dir = Arc::clone(&last_dir);
    let image_dir = Arc::clone(&last_dir);

    let hooks = PlatformHooks {
        #[cfg(target_os = "linux")]
        connected_pen_devices: Some(Box::new(|| {
            papercraft_tablet::linux::connected_pen_devices()
                .into_iter()
                .map(|d| papercraft_ui_egui::stylus::ConnectedStylusInfo {
                    name: d.name,
                    is_external: d.kind == papercraft_tablet::PenDeviceKind::External,
                })
                .collect()
        })),
        pick_save_path: Some(Box::new(move |kind: FileDialogKind, default_name: &str| {
            let init = cached_dir(&save_dir);
            let chosen = pick_save_path_unix(kind, default_name, init.as_deref())?;
            remember_parent_dir(&save_dir, &chosen);
            Some(chosen)
        })),
        pick_open_file: Some(Box::new(move |kind: FileDialogKind| {
            let init = cached_dir(&open_dir);
            let chosen = pick_open_path_unix(kind, init.as_deref())?;
            remember_parent_dir(&open_dir, &chosen);
            Some(PickedOpenFile::Path(chosen))
        })),
        pick_open_files: Some(Box::new(move |kind: FileDialogKind| {
            let init = cached_dir(&open_multi_dir);
            let chosen = pick_open_paths_unix(kind, init.as_deref());
            if let Some(first) = chosen.first() {
                remember_parent_dir(&open_multi_dir, first);
            }
            chosen.into_iter().map(PickedOpenFile::Path).collect()
        })),
        pick_image_file: Some(Box::new(move || {
            let init = cached_dir(&image_dir);
            let chosen = pick_open_image_path_unix(init.as_deref())?;
            remember_parent_dir(&image_dir, &chosen);
            Some(PickedOpenFile::Path(chosen))
        })),
        clipboard_image: Some(Box::new(|| {
            read_clipboard_image_unix().map(to_ui_clipboard_image)
        })),
        clipboard_image_candidates: Some(Box::new(|| {
            read_clipboard_image_candidates_unix()
                .into_iter()
                .map(to_ui_clipboard_image)
                .collect()
        })),
        clipboard_text: Some(Box::new(read_clipboard_text_unix)),
        set_clipboard_text: Some(Box::new(|text| {
            let _ = write_clipboard_text_unix(text);
        })),
        open_url: Some(Box::new(|url| {
            let trimmed = url.trim();
            if is_safe_external_url(trimmed) {
                #[cfg(target_os = "macos")]
                let _ = Command::new("open").arg(trimmed).spawn();
                #[cfg(not(target_os = "macos"))]
                let _ = Command::new("xdg-open").arg(trimmed).spawn();
            }
        })),
        sync_desktop_shortcut: Some(Box::new(|enabled| {
            crate::sync_desktop_shortcut_for_build(cfg!(debug_assertions), enabled)
        })),
        print_destination: PrintDestinationKind::SystemPrintDialog,
        #[cfg(target_os = "linux")]
        print_pdf: Some(Arc::new(print_pdf_linux)),
        #[cfg(target_os = "macos")]
        print_pdf_on_main_thread: Some(Box::new(print_pdf_macos_main_thread)),
        enable_auto_update_check: true,
        pick_folder: Some(Box::new(
            |initial_dir: Option<&Path>| match pick_folder_unix(initial_dir) {
                Some(path) => Some(PickedFolderEvent::Selected(
                    papercraft_engine::StorageLocation::CustomPath { path },
                )),
                None => Some(PickedFolderEvent::Cancelled),
            },
        )),
        open_folder_in_file_manager: Some(Box::new(|dir: &Path| {
            if dir.is_dir() {
                #[cfg(target_os = "macos")]
                let _ = Command::new("open").arg(dir).spawn();
                #[cfg(not(target_os = "macos"))]
                let _ = Command::new("xdg-open").arg(dir).spawn();
            }
        })),
        storage_folder_picker_supported: true,
        ..PlatformHooks::default()
    };

    (None, hooks)
}

#[cfg(target_os = "linux")]
fn map_wayland_pen_event(
    ev: papercraft_tablet::wayland_tablet::WaylandPenEvent,
) -> papercraft_ui_egui::stylus::PlatformDirectPenEvent {
    use papercraft_tablet::wayland_tablet::WaylandPenEvent;
    use papercraft_ui_egui::stylus::PlatformDirectPenEvent;

    match ev {
        WaylandPenEvent::HoverMove { x, y } => PlatformDirectPenEvent::HoverMove { x, y },
        WaylandPenEvent::Down { x, y } => PlatformDirectPenEvent::Down { x, y },
        WaylandPenEvent::Move { x, y } => PlatformDirectPenEvent::Move { x, y },
        WaylandPenEvent::Up { x, y } => PlatformDirectPenEvent::Up { x, y },
        WaylandPenEvent::Cancel { x, y } => PlatformDirectPenEvent::Cancel { x, y },
        WaylandPenEvent::HoverExit => PlatformDirectPenEvent::HoverExit,
    }
}

#[cfg(target_os = "linux")]
fn map_wayland_pointer_kind(
    kind: papercraft_tablet::wayland_tablet::WaylandPointerKind,
) -> papercraft_ui_egui::stylus::PointerDeviceKind {
    use papercraft_tablet::wayland_tablet::WaylandPointerKind;
    use papercraft_ui_egui::stylus::PointerDeviceKind;

    match kind {
        WaylandPointerKind::Unknown => PointerDeviceKind::Unknown,
        WaylandPointerKind::Mouse => PointerDeviceKind::Mouse,
        WaylandPointerKind::Pen => PointerDeviceKind::Pen,
        WaylandPointerKind::Touch => PointerDeviceKind::Touch,
        WaylandPointerKind::Touchpad => PointerDeviceKind::Touchpad,
        WaylandPointerKind::Trackpoint => PointerDeviceKind::Trackpoint,
    }
}

#[cfg(target_os = "linux")]
fn map_input_device_class(
    cls: papercraft_tablet::input::InputDeviceClass,
) -> papercraft_ui_egui::stylus::PointerDeviceKind {
    use papercraft_tablet::input::InputDeviceClass;
    use papercraft_ui_egui::stylus::PointerDeviceKind;

    match cls {
        InputDeviceClass::Unknown => PointerDeviceKind::Unknown,
        InputDeviceClass::Mouse => PointerDeviceKind::Mouse,
        InputDeviceClass::Stylus => PointerDeviceKind::Pen,
        InputDeviceClass::Touch => PointerDeviceKind::Touch,
        InputDeviceClass::Touchpad => PointerDeviceKind::Touchpad,
        InputDeviceClass::Trackpoint => PointerDeviceKind::Trackpoint,
    }
}

#[cfg(target_os = "linux")]
fn map_egui_cursor_to_wayland(
    icon: egui::CursorIcon,
) -> papercraft_tablet::wayland_tablet::WaylandCursorShape {
    use papercraft_tablet::wayland_tablet::WaylandCursorShape;

    match icon {
        egui::CursorIcon::None => WaylandCursorShape::None,
        egui::CursorIcon::PointingHand => WaylandCursorShape::Pointer,
        egui::CursorIcon::Text | egui::CursorIcon::VerticalText => WaylandCursorShape::Text,
        egui::CursorIcon::Crosshair | egui::CursorIcon::Cell => WaylandCursorShape::Crosshair,
        egui::CursorIcon::Grab => WaylandCursorShape::Grab,
        egui::CursorIcon::Grabbing => WaylandCursorShape::Grabbing,
        egui::CursorIcon::Move | egui::CursorIcon::AllScroll => WaylandCursorShape::Move,
        egui::CursorIcon::ResizeHorizontal
        | egui::CursorIcon::ResizeEast
        | egui::CursorIcon::ResizeWest
        | egui::CursorIcon::ResizeColumn => WaylandCursorShape::EwResize,
        egui::CursorIcon::ResizeVertical
        | egui::CursorIcon::ResizeNorth
        | egui::CursorIcon::ResizeSouth
        | egui::CursorIcon::ResizeRow => WaylandCursorShape::NsResize,
        egui::CursorIcon::ResizeNwSe
        | egui::CursorIcon::ResizeNorthWest
        | egui::CursorIcon::ResizeSouthEast => WaylandCursorShape::NwseResize,
        egui::CursorIcon::ResizeNeSw
        | egui::CursorIcon::ResizeNorthEast
        | egui::CursorIcon::ResizeSouthWest => WaylandCursorShape::NeswResize,
        egui::CursorIcon::NotAllowed | egui::CursorIcon::NoDrop => WaylandCursorShape::NotAllowed,
        _ => WaylandCursorShape::Default,
    }
}

/// Attaches the native Linux tablet monitor (Wayland `zwp_tablet_v2` or X11 XInput2).
#[cfg(target_os = "linux")]
pub fn attach_wayland_tablet_hooks(cc: &eframe::CreationContext<'_>, hooks: &mut PlatformHooks) {
    use papercraft_ui_egui::stylus::{ConnectedStylusInfo, PenSample};
    use raw_window_handle::{
        HasDisplayHandle as _, HasWindowHandle as _, RawDisplayHandle, RawWindowHandle,
    };

    let (Ok(display_raw), Ok(window_raw)) = (
        cc.display_handle().map(|h| h.as_raw()),
        cc.window_handle().map(|h| h.as_raw()),
    ) else {
        return;
    };

    if matches!(
        window_raw,
        RawWindowHandle::Xlib(_) | RawWindowHandle::Xcb(_)
    ) {
        attach_x11_tablet_hooks(cc, hooks);
        return;
    }

    let (RawDisplayHandle::Wayland(display), RawWindowHandle::Wayland(window)) =
        (display_raw, window_raw)
    else {
        return;
    };

    let repaint_ctx = cc.egui_ctx.clone();
    let monitor = match papercraft_tablet::wayland::Monitor::install(
        display.display,
        window.surface,
        Arc::new(move || repaint_ctx.request_repaint()),
    ) {
        Ok(m) => {
            log::info!("Installed Wayland zwp_tablet_v2 stylus monitor");
            Arc::new(m)
        }
        Err(err) => {
            log::warn!(
                "Wayland zwp_tablet_v2 monitor unavailable, falling back to pointer input: {err}"
            );
            return;
        }
    };

    let m_prepare = Arc::clone(&monitor);
    hooks.prepare_platform_input = Some(Box::new(move || m_prepare.dispatch_pending()));

    let m_events = Arc::clone(&monitor);
    hooks.direct_pen_events = Some(Box::new(move || {
        m_events
            .drain_events()
            .into_iter()
            .map(map_wayland_pen_event)
            .collect()
    }));

    let m_samples = Arc::clone(&monitor);
    hooks.tablet_poll = Some(Box::new(move || {
        m_samples
            .drain_samples()
            .into_iter()
            .map(|s| PenSample {
                pressure: s.pressure,
                tilt_x: s.tilt_x,
                tilt_y: s.tilt_y,
                rotation: s.rotation,
                eraser: s.eraser,
                barrel: s.barrel,
                barrel_secondary: s.barrel_secondary,
                time_ms: s.time_ms,
            })
            .collect()
    }));

    // Explicit identity hook ensures touch contacts can never spoof a pen via fallback force.
    hooks.pen_pointer_id = Some(Box::new(|| None));

    let m_prox = Arc::clone(&monitor);
    hooks.pen_in_proximity = Some(Box::new(move || m_prox.pen_in_proximity()));

    let m_contact = Arc::clone(&monitor);
    hooks.pen_in_contact = Some(Box::new(move || m_contact.pen_in_contact()));

    let m_kind = Arc::clone(&monitor);
    hooks.pointer_device_kind = Some(Box::new(move || {
        map_wayland_pointer_kind(m_kind.pointer_device_kind())
    }));

    let m_end = Arc::clone(&monitor);
    hooks.pen_end = Some(Box::new(move || m_end.pen_end()));

    let m_barrel = Arc::clone(&monitor);
    hooks.barrel_down = Some(Box::new(move || m_barrel.is_barrel_button_down()));

    let m_sec_barrel = Arc::clone(&monitor);
    hooks.secondary_barrel_down = Some(Box::new(move || {
        m_sec_barrel.is_secondary_barrel_button_down()
    }));

    let m_priority = Arc::clone(&monitor);
    hooks.priority_button = Some(Box::new(move || m_priority.priority_button()));

    let m_had_contact = Arc::clone(&monitor);
    hooks.had_pen_contact_in_frame =
        Some(Box::new(move || m_had_contact.take_had_contact_in_frame()));

    let m_barrel_press = Arc::clone(&monitor);
    hooks.barrel_press_count = Some(Box::new(move || m_barrel_press.take_barrel_press_count()));

    let m_sec_press = Arc::clone(&monitor);
    hooks.secondary_barrel_press_count = Some(Box::new(move || {
        m_sec_press.take_secondary_barrel_press_count()
    }));

    let m_dirty = Arc::clone(&monitor);
    hooks.pen_devices_dirty = Some(Box::new(move || m_dirty.take_pen_devices_dirty()));

    let m_devices = Arc::clone(&monitor);
    hooks.connected_pen_devices = Some(Box::new(move || {
        papercraft_tablet::linux::merge_pen_devices(
            m_devices.connected_pen_devices(),
            papercraft_tablet::linux::connected_pen_devices(),
        )
        .into_iter()
        .map(|d| ConnectedStylusInfo {
            name: d.name,
            is_external: d.kind == papercraft_tablet::PenDeviceKind::External,
        })
        .collect()
    }));

    let m_blur = Arc::clone(&monitor);
    hooks.on_window_focus_lost = Some(Box::new(move || m_blur.on_window_focus_lost()));

    let m_cursor = Arc::clone(&monitor);
    hooks.sync_tablet_cursor = Some(Box::new(move |icon| {
        m_cursor.sync_cursor(map_egui_cursor_to_wayland(icon));
    }));

    hooks.on_platform_exit = Some(Box::new(move || monitor.shutdown()));
}

#[cfg(target_os = "linux")]
fn attach_x11_tablet_hooks(cc: &eframe::CreationContext<'_>, hooks: &mut PlatformHooks) {
    use papercraft_ui_egui::stylus::{ConnectedStylusInfo, PenSample};

    let repaint_ctx = cc.egui_ctx.clone();
    let monitor = match papercraft_tablet::x11::Monitor::install(Arc::new(move || {
        repaint_ctx.request_repaint();
    })) {
        Ok(m) => {
            log::info!("Installed Linux X11 XInput2 stylus and device-isolation monitor");
            Arc::new(m)
        }
        Err(err) => {
            log::warn!(
                "Linux X11 XInput2 monitor unavailable, falling back to pointer input: {err}"
            );
            return;
        }
    };

    let m_samples = Arc::clone(&monitor);
    hooks.tablet_poll = Some(Box::new(move || {
        m_samples
            .drain_samples()
            .into_iter()
            .map(|s| PenSample {
                pressure: s.pressure,
                tilt_x: s.tilt_x,
                tilt_y: s.tilt_y,
                rotation: s.rotation,
                eraser: s.eraser,
                barrel: s.barrel,
                barrel_secondary: s.barrel_secondary,
                time_ms: s.time_ms,
            })
            .collect()
    }));

    let m_prox = Arc::clone(&monitor);
    hooks.pen_in_proximity = Some(Box::new(move || m_prox.pen_in_proximity()));

    let m_kind = Arc::clone(&monitor);
    hooks.pointer_device_kind = Some(Box::new(move || {
        map_input_device_class(m_kind.pointer_device_kind())
    }));

    let m_end = Arc::clone(&monitor);
    hooks.pen_end = Some(Box::new(move || m_end.pen_end()));

    let m_barrel = Arc::clone(&monitor);
    hooks.barrel_down = Some(Box::new(move || m_barrel.is_barrel_button_down()));

    let m_sec_barrel = Arc::clone(&monitor);
    hooks.secondary_barrel_down = Some(Box::new(move || {
        m_sec_barrel.is_secondary_barrel_button_down()
    }));

    let m_priority = Arc::clone(&monitor);
    hooks.priority_button = Some(Box::new(move || m_priority.priority_button()));

    let m_barrel_press = Arc::clone(&monitor);
    hooks.barrel_press_count = Some(Box::new(move || m_barrel_press.take_barrel_press_count()));

    let m_sec_press = Arc::clone(&monitor);
    hooks.secondary_barrel_press_count = Some(Box::new(move || {
        m_sec_press.take_secondary_barrel_press_count()
    }));

    let m_dirty = Arc::clone(&monitor);
    hooks.pen_devices_dirty = Some(Box::new(move || m_dirty.take_pen_devices_dirty()));

    let m_devices = Arc::clone(&monitor);
    hooks.connected_pen_devices = Some(Box::new(move || {
        papercraft_tablet::linux::merge_pen_devices(
            m_devices.connected_pen_devices(),
            papercraft_tablet::linux::connected_pen_devices(),
        )
        .into_iter()
        .map(|d| ConnectedStylusInfo {
            name: d.name,
            is_external: d.kind == papercraft_tablet::PenDeviceKind::External,
        })
        .collect()
    }));

    let m_blur = Arc::clone(&monitor);
    hooks.on_window_focus_lost = Some(Box::new(move || m_blur.on_window_focus_lost()));

    hooks.on_platform_exit = Some(Box::new(move || monitor.shutdown()));
}

#[cfg(any(target_os = "macos", target_os = "linux", test))]
fn sanitize_print_job_title(raw: &str) -> String {
    let mut out = String::new();
    let mut last_was_space = false;
    for ch in raw.chars() {
        if out.chars().count() >= 128 {
            break;
        }
        if ch.is_control() || ch.is_whitespace() {
            if !out.is_empty() && !last_was_space {
                out.push(' ');
                last_was_space = true;
            }
        } else {
            out.push(ch);
            last_was_space = false;
        }
    }
    let mut trimmed = out.trim().to_string();
    if trimmed.starts_with('-') {
        trimmed.replace_range(..1, "_");
    }
    if trimmed.is_empty() {
        "PaperCraft Notebook".to_string()
    } else {
        trimmed
    }
}

#[cfg(any(target_os = "linux", test))]
fn portal_request_path(unique_name: &str, handle_token: &str) -> String {
    let clean_sender = unique_name.trim().trim_start_matches(':').replace('.', "_");
    let clean_token: String = handle_token
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
        .collect();
    let safe_token = if clean_token.is_empty() {
        "papercraft_print".to_string()
    } else {
        clean_token
    };
    format!("/org/freedesktop/portal/desktop/request/{clean_sender}/{safe_token}")
}

#[cfg(target_os = "macos")]
fn print_pdf_macos_main_thread(payload: PrintPdfPayload) -> Result<Option<String>, String> {
    if payload.pdf_bytes.is_empty() {
        return Err("No printable PDF content was generated.".to_string());
    }
    let title = sanitize_print_job_title(&payload.job_title);
    let page_count = payload.page_count.max(1);
    let printed =
        papercraft_tablet::macos::print_pdf_with_native_dialog(&title, &payload.pdf_bytes)?;
    if !printed {
        return Ok(None);
    }
    let noun = if page_count == 1 { "page" } else { "pages" };
    Ok(Some(format!(
        "Sent {page_count} {noun} through macOS Print."
    )))
}

#[cfg(target_os = "linux")]
struct TempPrintFile {
    path: PathBuf,
}

#[cfg(target_os = "linux")]
impl TempPrintFile {
    fn create(pdf_bytes: &[u8]) -> Result<Self, String> {
        use std::os::unix::fs::OpenOptionsExt;

        static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(1);
        let dir = std::env::var_os("XDG_RUNTIME_DIR")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .filter(|p| p.is_dir())
            .unwrap_or_else(std::env::temp_dir);
        let pid = std::process::id();
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());

        for _ in 0..8 {
            let seq = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
            let path = dir.join(format!("papercraft_print_{pid}_{seq}_{nanos}.pdf"));
            match std::fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .mode(0o600)
                .open(&path)
            {
                Ok(mut file) => {
                    if let Err(err) = file.write_all(pdf_bytes).and_then(|()| file.flush()) {
                        let _ = std::fs::remove_file(&path);
                        return Err(format!("Failed writing temporary print PDF: {err}"));
                    }
                    return Ok(Self { path });
                }
                Err(err) if err.kind() == ErrorKind::AlreadyExists => continue,
                Err(err) => {
                    return Err(format!("Failed preparing temporary print PDF: {err}"));
                }
            }
        }
        Err("Could not allocate a unique temporary file for printing.".to_string())
    }
}

#[cfg(target_os = "linux")]
impl Drop for TempPrintFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

#[cfg(target_os = "linux")]
enum PortalPrintOutcome {
    Printed,
    Cancelled,
    Unavailable,
    Failed(String),
}

#[cfg(target_os = "linux")]
fn is_portal_unavailable_error(err: &zbus::Error) -> bool {
    match err {
        zbus::Error::MethodError(name, _, _) => {
            let s = name.as_str();
            s.contains("ServiceUnknown")
                || s.contains("NameHasNoOwner")
                || s.contains("UnknownObject")
                || s.contains("UnknownInterface")
                || s.contains("UnknownMethod")
        }
        zbus::Error::InputOutput(_) | zbus::Error::Address(_) => true,
        _ => false,
    }
}

#[cfg(target_os = "linux")]
fn parse_portal_response(
    mut response_iter: zbus::blocking::proxy::SignalIterator<'_>,
) -> PortalPrintOutcome {
    let Some(msg) = response_iter.next() else {
        return PortalPrintOutcome::Failed(
            "Print portal connection closed unexpectedly.".to_string(),
        );
    };
    let Ok((code, _results)) = msg
        .body()
        .deserialize::<(u32, HashMap<String, zbus::zvariant::OwnedValue>)>()
    else {
        return PortalPrintOutcome::Failed("Invalid response from Linux print portal.".to_string());
    };
    match code {
        0 => PortalPrintOutcome::Printed,
        1 => PortalPrintOutcome::Cancelled,
        other => PortalPrintOutcome::Failed(format!(
            "Linux print dialog closed with status code {other}."
        )),
    }
}

#[cfg(target_os = "linux")]
fn print_pdf_via_xdg_portal(
    title: &str,
    pdf_path: &Path,
    cancel_flag: &AtomicBool,
) -> PortalPrintOutcome {
    static PORTAL_SEQ: AtomicU64 = AtomicU64::new(1);

    let file = match std::fs::File::open(pdf_path) {
        Ok(f) => f,
        Err(err) => return PortalPrintOutcome::Failed(format!("Failed opening print PDF: {err}")),
    };
    let conn = match zbus::blocking::Connection::session() {
        Ok(c) => c,
        Err(_) => return PortalPrintOutcome::Unavailable,
    };
    let Some(unique_name) = conn.unique_name().map(|n| n.as_str().to_string()) else {
        return PortalPrintOutcome::Unavailable;
    };

    let seq = PORTAL_SEQ.fetch_add(1, Ordering::Relaxed);
    let handle_token = format!("papercraft_print_{}_{}", std::process::id(), seq);
    let expected_path = portal_request_path(&unique_name, &handle_token);

    let Ok(req_proxy) = zbus::blocking::Proxy::new(
        &conn,
        "org.freedesktop.portal.Desktop",
        expected_path.as_str(),
        "org.freedesktop.portal.Request",
    ) else {
        return PortalPrintOutcome::Unavailable;
    };
    let Ok(initial_iter) = req_proxy.receive_signal("Response") else {
        return PortalPrintOutcome::Unavailable;
    };
    let Ok(print_proxy) = zbus::blocking::Proxy::new(
        &conn,
        "org.freedesktop.portal.Desktop",
        "/org/freedesktop/portal/desktop",
        "org.freedesktop.portal.Print",
    ) else {
        return PortalPrintOutcome::Unavailable;
    };

    if cancel_flag.load(Ordering::Relaxed) {
        return PortalPrintOutcome::Cancelled;
    }

    let fd = zbus::zvariant::Fd::from(&file);
    let mut options: HashMap<&str, zbus::zvariant::Value<'_>> = HashMap::new();
    options.insert(
        "handle_token",
        zbus::zvariant::Value::from(handle_token.as_str()),
    );
    options.insert("modal", zbus::zvariant::Value::from(true));

    let handle_path = match print_proxy
        .call::<_, _, zbus::zvariant::OwnedObjectPath>("Print", &("", title, &fd, &options))
    {
        Ok(path) => path,
        Err(err) if is_portal_unavailable_error(&err) => return PortalPrintOutcome::Unavailable,
        Err(err) => {
            return PortalPrintOutcome::Failed(format!("Linux print portal failed: {err}"));
        }
    };

    if handle_path.as_str() == expected_path {
        return parse_portal_response(initial_iter);
    }
    let Ok(alt_proxy) = zbus::blocking::Proxy::new(
        &conn,
        "org.freedesktop.portal.Desktop",
        handle_path.as_str(),
        "org.freedesktop.portal.Request",
    ) else {
        return PortalPrintOutcome::Failed("Linux print request handle error.".to_string());
    };
    match alt_proxy.receive_signal("Response") {
        Ok(iter) => parse_portal_response(iter),
        Err(err) => {
            PortalPrintOutcome::Failed(format!("Failed listening for print response: {err}"))
        }
    }
}

#[cfg(target_os = "linux")]
fn run_gtklp_dialog(pdf_path: &Path) -> Option<Result<String, String>> {
    for bin in ["gtklp", "/usr/bin/gtklp"] {
        match Command::new(bin)
            .arg(pdf_path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .output()
        {
            Ok(out) if out.status.success() => return Some(Ok("gtklp".to_string())),
            Ok(out) => {
                let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
                let msg = if stderr.is_empty() {
                    "Print dialog failed to complete.".to_string()
                } else {
                    format!("Print failed: {stderr}")
                };
                return Some(Err(msg));
            }
            Err(err) if err.kind() == ErrorKind::NotFound => continue,
            Err(err) => return Some(Err(format!("Failed to launch `{bin}`: {err}"))),
        }
    }
    None
}

#[cfg(target_os = "linux")]
fn print_pdf_linux(
    payload: PrintPdfPayload,
    cancel_flag: Arc<AtomicBool>,
    pages_done: Arc<AtomicUsize>,
    repaint: Arc<dyn Fn() + Send + Sync>,
) -> Result<String, String> {
    if cancel_flag.load(Ordering::Relaxed) {
        return Err("Print cancelled.".to_string());
    }
    if payload.pdf_bytes.is_empty() {
        return Err("No printable PDF content was generated.".to_string());
    }

    let title = sanitize_print_job_title(&payload.job_title);
    let page_count = payload.page_count.max(1);
    let temp = TempPrintFile::create(&payload.pdf_bytes)?;

    match print_pdf_via_xdg_portal(&title, &temp.path, &cancel_flag) {
        PortalPrintOutcome::Printed => {
            pages_done.store(page_count, Ordering::Relaxed);
            repaint();
            let noun = if page_count == 1 { "page" } else { "pages" };
            Ok(format!("Sent {page_count} {noun} through system print."))
        }
        PortalPrintOutcome::Cancelled => Err("Print cancelled.".to_string()),
        PortalPrintOutcome::Failed(err) => Err(err),
        PortalPrintOutcome::Unavailable => match run_gtklp_dialog(&temp.path) {
            Some(Ok(_)) => {
                pages_done.store(page_count, Ordering::Relaxed);
                repaint();
                let noun = if page_count == 1 { "page" } else { "pages" };
                Ok(format!("Sent {page_count} {noun} through system print."))
            }
            Some(Err(err)) => Err(err),
            None => Err(
                "No native print dialog service was found (install xdg-desktop-portal or gtklp)."
                    .to_string(),
            ),
        },
    }
}

fn to_ui_clipboard_image(img: ClipboardImage) -> ClipboardImagePayload {
    match img {
        ClipboardImage::EncodedBytes(bytes) => ClipboardImagePayload::EncodedBytes(bytes),
        ClipboardImage::FilePath(path) => ClipboardImagePayload::FilePath(path),
    }
}

fn run_stdout_bytes(program: &str, args: &[&str], max_bytes: usize) -> Option<Vec<u8>> {
    let out = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() || out.stdout.is_empty() || out.stdout.len() > max_bytes {
        return None;
    }
    Some(out.stdout)
}

#[derive(Debug, PartialEq, Eq)]
enum UnixDialogOutcome<T> {
    Selected(T),
    Cancelled,
    Unavailable,
}

fn run_unix_dialog(program: &str, args: &[&str]) -> UnixDialogOutcome<PathBuf> {
    let out = match Command::new(program).args(args).output() {
        Ok(o) => o,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return UnixDialogOutcome::Unavailable;
        }
        Err(_) => return UnixDialogOutcome::Unavailable,
    };
    if !out.status.success() {
        return UnixDialogOutcome::Cancelled;
    }
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if text.is_empty() {
        UnixDialogOutcome::Cancelled
    } else {
        UnixDialogOutcome::Selected(PathBuf::from(text))
    }
}

#[cfg(any(not(target_os = "macos"), test))]
fn zenity_rejected_confirm_overwrite(stderr: &str) -> bool {
    let lower = stderr.to_ascii_lowercase();
    lower.contains("confirm-overwrite")
        && (lower.contains("unknown option")
            || lower.contains("invalid option")
            || lower.contains("not supported")
            || lower.contains("unrecognized"))
}

#[cfg(not(target_os = "macos"))]
fn run_zenity_save_dialog(start: &str, filter: &str) -> UnixDialogOutcome<PathBuf> {
    let args_with_flag = [
        "--file-selection",
        "--save",
        "--confirm-overwrite",
        "--filename",
        start,
        filter,
    ];
    let out = match Command::new("zenity").args(args_with_flag).output() {
        Ok(o) => o,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return UnixDialogOutcome::Unavailable;
        }
        Err(_) => return UnixDialogOutcome::Unavailable,
    };
    if out.status.success() {
        let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
        return if text.is_empty() {
            UnixDialogOutcome::Cancelled
        } else {
            UnixDialogOutcome::Selected(PathBuf::from(text))
        };
    }
    let stderr = String::from_utf8_lossy(&out.stderr);
    if zenity_rejected_confirm_overwrite(&stderr) {
        return run_unix_dialog(
            "zenity",
            &["--file-selection", "--save", "--filename", start, filter],
        );
    }
    UnixDialogOutcome::Cancelled
}

fn ensure_save_extension(path: PathBuf, ext: &str) -> PathBuf {
    let clean_ext = ext.trim().trim_start_matches('.');
    if clean_ext.is_empty() || path.extension().is_some() {
        return path;
    }
    let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
        return path;
    };
    if file_name.trim().is_empty() {
        return path;
    }
    let mut updated = file_name.to_string();
    updated.push('.');
    updated.push_str(clean_ext);
    path.with_file_name(updated)
}

fn parse_multi_path_dialog_output(stdout: &[u8]) -> Vec<PathBuf> {
    String::from_utf8_lossy(stdout)
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(PathBuf::from)
        .collect()
}

fn run_unix_multi_dialog(program: &str, args: &[&str]) -> UnixDialogOutcome<Vec<PathBuf>> {
    let out = match Command::new(program).args(args).output() {
        Ok(o) => o,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return UnixDialogOutcome::Unavailable;
        }
        Err(_) => return UnixDialogOutcome::Unavailable,
    };
    if !out.status.success() {
        return UnixDialogOutcome::Cancelled;
    }
    let paths = parse_multi_path_dialog_output(&out.stdout);
    if paths.is_empty() {
        UnixDialogOutcome::Cancelled
    } else {
        UnixDialogOutcome::Selected(paths)
    }
}

#[cfg(any(target_os = "macos", test))]
fn build_macos_multi_open_dialog_args(
    filter_label: &str,
    exts: &[&str],
    initial_dir: Option<&Path>,
) -> Vec<String> {
    let prompt = format!("Open {filter_label}");
    let clean_exts: Vec<String> = exts
        .iter()
        .map(|ext| ext.trim().trim_start_matches('.').to_string())
        .filter(|ext| !ext.is_empty())
        .collect();
    let has_dir = initial_dir.is_some();
    let script = if clean_exts.is_empty() {
        if has_dir {
            "on run argv\n  set chosenItems to choose file with prompt (item 1 of argv) default location POSIX file (item 2 of argv) with multiple selections allowed\n  set outText to \"\"\n  repeat with f in chosenItems\n    set outText to outText & POSIX path of f & linefeed\n  end repeat\n  return outText\nend run".to_string()
        } else {
            "on run argv\n  set chosenItems to choose file with prompt (item 1 of argv) with multiple selections allowed\n  set outText to \"\"\n  repeat with f in chosenItems\n    set outText to outText & POSIX path of f & linefeed\n  end repeat\n  return outText\nend run".to_string()
        }
    } else if has_dir {
        "on run argv\n  set extList to items 3 thru -1 of argv\n  set chosenItems to choose file with prompt (item 1 of argv) of type extList default location POSIX file (item 2 of argv) with multiple selections allowed\n  set outText to \"\"\n  repeat with f in chosenItems\n    set outText to outText & POSIX path of f & linefeed\n  end repeat\n  return outText\nend run".to_string()
    } else {
        "on run argv\n  set extList to items 2 thru -1 of argv\n  set chosenItems to choose file with prompt (item 1 of argv) of type extList with multiple selections allowed\n  set outText to \"\"\n  repeat with f in chosenItems\n    set outText to outText & POSIX path of f & linefeed\n  end repeat\n  return outText\nend run".to_string()
    };
    let mut args = vec!["-e".to_string(), script, "--".to_string(), prompt];
    if let Some(dir) = initial_dir {
        args.push(dir.to_string_lossy().into_owned());
    }
    args.extend(clean_exts);
    args
}

fn pipe_to_command(program: &str, args: &[&str], text: &str) -> bool {
    let Ok(mut child) = Command::new(program)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(text.as_bytes());
    }
    child.wait().is_ok_and(|s| s.success())
}

#[cfg(any(target_os = "macos", test))]
fn build_macos_save_dialog_args(
    filter_label: &str,
    default_name: &str,
    initial_dir: Option<&Path>,
) -> Vec<String> {
    let prompt = format!("Save {filter_label}");
    match initial_dir {
        Some(dir) => vec![
            "-e".to_string(),
            "on run argv\n  return POSIX path of (choose file name with prompt (item 1 of argv) default location POSIX file (item 3 of argv) default name (item 2 of argv))\nend run".to_string(),
            "--".to_string(),
            prompt,
            default_name.to_string(),
            dir.to_string_lossy().into_owned(),
        ],
        None => vec![
            "-e".to_string(),
            "on run argv\n  return POSIX path of (choose file name with prompt (item 1 of argv) default name (item 2 of argv))\nend run".to_string(),
            "--".to_string(),
            prompt,
            default_name.to_string(),
        ],
    }
}

#[cfg(any(target_os = "macos", test))]
fn build_macos_folder_dialog_args(initial_dir: Option<&Path>) -> Vec<String> {
    let prompt = "Choose Account Storage Folder".to_string();
    match initial_dir {
        Some(dir) => vec![
            "-e".to_string(),
            "on run argv\n  return POSIX path of (choose folder with prompt (item 1 of argv) default location POSIX file (item 2 of argv))\nend run".to_string(),
            "--".to_string(),
            prompt,
            dir.to_string_lossy().into_owned(),
        ],
        None => vec![
            "-e".to_string(),
            "on run argv\n  return POSIX path of (choose folder with prompt (item 1 of argv))\nend run".to_string(),
            "--".to_string(),
            prompt,
        ],
    }
}

#[cfg(target_os = "linux")]
fn parse_portal_folder_response(
    mut response_iter: zbus::blocking::proxy::SignalIterator<'_>,
) -> UnixDialogOutcome<PathBuf> {
    let Some(msg) = response_iter.next() else {
        return UnixDialogOutcome::Unavailable;
    };
    let Ok((code, results)) = msg
        .body()
        .deserialize::<(u32, HashMap<String, zbus::zvariant::OwnedValue>)>()
    else {
        return UnixDialogOutcome::Unavailable;
    };
    if code != 0 {
        return UnixDialogOutcome::Cancelled;
    }
    let Some(uris_val) = results.get("uris") else {
        return UnixDialogOutcome::Cancelled;
    };
    let Ok(uris) = Vec::<String>::try_from(uris_val.clone()) else {
        return UnixDialogOutcome::Cancelled;
    };
    let joined = uris.join("\n");
    match parse_file_uri_list(&joined).into_iter().next() {
        Some(path) => UnixDialogOutcome::Selected(path),
        None => UnixDialogOutcome::Cancelled,
    }
}

#[cfg(target_os = "linux")]
fn pick_folder_via_xdg_portal(initial_dir: Option<&Path>) -> UnixDialogOutcome<PathBuf> {
    static FOLDER_PORTAL_SEQ: AtomicU64 = AtomicU64::new(1);

    let Ok(conn) = zbus::blocking::Connection::session() else {
        return UnixDialogOutcome::Unavailable;
    };
    let Some(unique_name) = conn.unique_name().map(|n| n.as_str().to_string()) else {
        return UnixDialogOutcome::Unavailable;
    };
    let seq = FOLDER_PORTAL_SEQ.fetch_add(1, Ordering::Relaxed);
    let handle_token = format!("papercraft_folder_{}_{}", std::process::id(), seq);
    let expected_path = portal_request_path(&unique_name, &handle_token);

    let Ok(req_proxy) = zbus::blocking::Proxy::new(
        &conn,
        "org.freedesktop.portal.Desktop",
        expected_path.as_str(),
        "org.freedesktop.portal.Request",
    ) else {
        return UnixDialogOutcome::Unavailable;
    };
    let Ok(initial_iter) = req_proxy.receive_signal("Response") else {
        return UnixDialogOutcome::Unavailable;
    };
    let Ok(chooser_proxy) = zbus::blocking::Proxy::new(
        &conn,
        "org.freedesktop.portal.Desktop",
        "/org/freedesktop/portal/desktop",
        "org.freedesktop.portal.FileChooser",
    ) else {
        return UnixDialogOutcome::Unavailable;
    };

    let mut options: HashMap<&str, zbus::zvariant::Value<'_>> = HashMap::new();
    options.insert(
        "handle_token",
        zbus::zvariant::Value::from(handle_token.as_str()),
    );
    options.insert("modal", zbus::zvariant::Value::from(true));
    options.insert("directory", zbus::zvariant::Value::from(true));
    options.insert("accept_label", zbus::zvariant::Value::from("Select Folder"));
    let mut folder_bytes: Vec<u8> = Vec::new();
    if let Some(dir) = initial_dir.filter(|p| p.is_dir()) {
        use std::os::unix::ffi::OsStrExt as _;
        folder_bytes.extend_from_slice(dir.as_os_str().as_bytes());
        folder_bytes.push(0);
        options.insert(
            "current_folder",
            zbus::zvariant::Value::from(folder_bytes.as_slice()),
        );
    }

    let handle_path = match chooser_proxy.call::<_, _, zbus::zvariant::OwnedObjectPath>(
        "OpenFile",
        &("", "Choose Account Storage Folder", &options),
    ) {
        Ok(path) => path,
        Err(err) if is_portal_unavailable_error(&err) => return UnixDialogOutcome::Unavailable,
        Err(_) => return UnixDialogOutcome::Unavailable,
    };

    if handle_path.as_str() == expected_path {
        return parse_portal_folder_response(initial_iter);
    }
    let Ok(alt_proxy) = zbus::blocking::Proxy::new(
        &conn,
        "org.freedesktop.portal.Desktop",
        handle_path.as_str(),
        "org.freedesktop.portal.Request",
    ) else {
        return UnixDialogOutcome::Unavailable;
    };
    match alt_proxy.receive_signal("Response") {
        Ok(iter) => parse_portal_folder_response(iter),
        Err(_) => UnixDialogOutcome::Unavailable,
    }
}

fn pick_folder_unix(initial_dir: Option<&Path>) -> Option<PathBuf> {
    let existing_dir = initial_dir.filter(|p| p.is_dir());
    #[cfg(target_os = "macos")]
    {
        let args = build_macos_folder_dialog_args(existing_dir);
        let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
        match run_unix_dialog("osascript", &arg_refs) {
            UnixDialogOutcome::Selected(p) => Some(p),
            UnixDialogOutcome::Cancelled | UnixDialogOutcome::Unavailable => None,
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        #[cfg(target_os = "linux")]
        match pick_folder_via_xdg_portal(existing_dir) {
            UnixDialogOutcome::Selected(p) => return Some(p),
            UnixDialogOutcome::Cancelled => return None,
            UnixDialogOutcome::Unavailable => {}
        }
        let dir_str = existing_dir
            .map(|p| {
                let mut s = p.to_string_lossy().into_owned();
                if !s.ends_with('/') {
                    s.push('/');
                }
                s
            })
            .unwrap_or_default();
        let mut zenity_args = vec![
            "--file-selection",
            "--directory",
            "--title=Choose Account Storage Folder",
        ];
        if !dir_str.is_empty() {
            zenity_args.push("--filename");
            zenity_args.push(&dir_str);
        }
        match run_unix_dialog("zenity", &zenity_args) {
            UnixDialogOutcome::Selected(p) => Some(p),
            UnixDialogOutcome::Cancelled => None,
            UnixDialogOutcome::Unavailable => {
                let start = existing_dir
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_else(|| ".".to_string());
                match run_unix_dialog(
                    "kdialog",
                    &[
                        "--getexistingdirectory",
                        &start,
                        "--title",
                        "Choose Account Storage Folder",
                    ],
                ) {
                    UnixDialogOutcome::Selected(p) => Some(p),
                    UnixDialogOutcome::Cancelled | UnixDialogOutcome::Unavailable => None,
                }
            }
        }
    }
}

fn pick_save_path_unix(
    kind: FileDialogKind,
    default_name: &str,
    initial_dir: Option<&Path>,
) -> Option<PathBuf> {
    let existing_dir = initial_dir.filter(|p| p.exists());
    let chosen = {
        #[cfg(target_os = "macos")]
        {
            let args =
                build_macos_save_dialog_args(kind.filter_label(), default_name, existing_dir);
            let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
            match run_unix_dialog("osascript", &arg_refs) {
                UnixDialogOutcome::Selected(p) => Some(p),
                UnixDialogOutcome::Cancelled | UnixDialogOutcome::Unavailable => None,
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            let start = existing_dir
                .unwrap_or_else(|| Path::new("."))
                .join(default_name)
                .to_string_lossy()
                .into_owned();
            let filter = format!("--file-filter=*.{}", kind.extension());
            match run_zenity_save_dialog(&start, &filter) {
                UnixDialogOutcome::Selected(p) => Some(p),
                UnixDialogOutcome::Cancelled => None,
                UnixDialogOutcome::Unavailable => {
                    let kfilter = format!("*.{}|{}", kind.extension(), kind.filter_label());
                    match run_unix_dialog("kdialog", &["--getsavefilename", &start, &kfilter]) {
                        UnixDialogOutcome::Selected(p) => Some(p),
                        UnixDialogOutcome::Cancelled | UnixDialogOutcome::Unavailable => None,
                    }
                }
            }
        }
    }?;
    Some(ensure_save_extension(chosen, kind.extension()))
}

fn pick_open_path_unix(kind: FileDialogKind, initial_dir: Option<&Path>) -> Option<PathBuf> {
    let exts = kind.open_extensions();
    #[cfg(target_os = "macos")]
    {
        let _ = initial_dir;
        let type_list = exts
            .iter()
            .map(|ext| format!("\"{ext}\""))
            .collect::<Vec<_>>()
            .join(", ");
        let script = format!(
            "POSIX path of (choose file with prompt \"Open {}\" of type {{{type_list}}})",
            kind.filter_label(),
        );
        match run_unix_dialog("osascript", &["-e", &script]) {
            UnixDialogOutcome::Selected(p) => Some(p),
            UnixDialogOutcome::Cancelled | UnixDialogOutcome::Unavailable => None,
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let dir_str = initial_dir
            .filter(|p| p.exists())
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        let glob_list = exts
            .iter()
            .map(|ext| format!("*.{ext}"))
            .collect::<Vec<_>>()
            .join(" ");
        let filter = format!("--file-filter={} | {glob_list}", kind.filter_label());
        match run_unix_dialog(
            "zenity",
            &["--file-selection", "--filename", &dir_str, &filter],
        ) {
            UnixDialogOutcome::Selected(p) => Some(p),
            UnixDialogOutcome::Cancelled => None,
            UnixDialogOutcome::Unavailable => {
                let kfilter = format!("{glob_list}|{}", kind.filter_label());
                match run_unix_dialog("kdialog", &["--getopenfilename", &dir_str, &kfilter]) {
                    UnixDialogOutcome::Selected(p) => Some(p),
                    UnixDialogOutcome::Cancelled | UnixDialogOutcome::Unavailable => None,
                }
            }
        }
    }
}

fn pick_open_paths_unix(kind: FileDialogKind, initial_dir: Option<&Path>) -> Vec<PathBuf> {
    let exts = kind.open_extensions();
    #[cfg(target_os = "macos")]
    {
        let dir_arg = initial_dir.filter(|p| p.exists());
        let args = build_macos_multi_open_dialog_args(kind.filter_label(), exts, dir_arg);
        let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
        match run_unix_multi_dialog("osascript", &arg_refs) {
            UnixDialogOutcome::Selected(paths) => paths,
            UnixDialogOutcome::Cancelled | UnixDialogOutcome::Unavailable => Vec::new(),
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let dir_str = initial_dir
            .filter(|p| p.exists())
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        let glob_list = exts
            .iter()
            .map(|ext| format!("*.{ext}"))
            .collect::<Vec<_>>()
            .join(" ");
        let filter = format!("--file-filter={} | {glob_list}", kind.filter_label());
        match run_unix_multi_dialog(
            "zenity",
            &[
                "--file-selection",
                "--multiple",
                "--separator=\n",
                "--filename",
                &dir_str,
                &filter,
            ],
        ) {
            UnixDialogOutcome::Selected(paths) => paths,
            UnixDialogOutcome::Cancelled => Vec::new(),
            UnixDialogOutcome::Unavailable => {
                let kfilter = format!("{glob_list}|{}", kind.filter_label());
                match run_unix_multi_dialog(
                    "kdialog",
                    &[
                        "--multiple",
                        "--separate-output",
                        "--getopenfilename",
                        &dir_str,
                        &kfilter,
                    ],
                ) {
                    UnixDialogOutcome::Selected(paths) => paths,
                    UnixDialogOutcome::Cancelled | UnixDialogOutcome::Unavailable => Vec::new(),
                }
            }
        }
    }
}

fn pick_open_image_path_unix(initial_dir: Option<&Path>) -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        let _ = initial_dir;
        let script =
            "POSIX path of (choose file with prompt \"Insert Image\" of type {\"public.image\"})";
        match run_unix_dialog("osascript", &["-e", script]) {
            UnixDialogOutcome::Selected(p) => Some(p),
            UnixDialogOutcome::Cancelled | UnixDialogOutcome::Unavailable => None,
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let dir_str = initial_dir
            .filter(|p| p.exists())
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        let filter = "--file-filter=Image Files | *.png *.svg *.jpg *.jpeg *.jfif *.webp *.gif *.bmp *.ico *.tif *.tiff *.tga *.qoi";
        match run_unix_dialog(
            "zenity",
            &["--file-selection", "--filename", &dir_str, filter],
        ) {
            UnixDialogOutcome::Selected(p) => Some(p),
            UnixDialogOutcome::Cancelled => None,
            UnixDialogOutcome::Unavailable => {
                let kfilter = "*.png *.svg *.jpg *.jpeg *.jfif *.webp *.gif *.bmp *.ico *.tif *.tiff *.tga *.qoi|Image Files";
                match run_unix_dialog("kdialog", &["--getopenfilename", &dir_str, kfilter]) {
                    UnixDialogOutcome::Selected(p) => Some(p),
                    UnixDialogOutcome::Cancelled | UnixDialogOutcome::Unavailable => None,
                }
            }
        }
    }
}

fn normalize_clipboard_text_unix(raw: String) -> Option<String> {
    let normalized = if raw.contains('\r') {
        raw.replace("\r\n", "\n").replace('\r', "\n")
    } else {
        raw
    };
    (!normalized.is_empty()).then_some(normalized)
}

fn read_clipboard_text_unix() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        let bytes = run_stdout_bytes("pbpaste", &[], MAX_CLIPBOARD_TEXT_BYTES)?;
        String::from_utf8(bytes)
            .ok()
            .and_then(normalize_clipboard_text_unix)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let bytes = run_stdout_bytes(
            "wl-paste",
            &["--no-newline", "--type", "text/plain;charset=utf-8"],
            MAX_CLIPBOARD_TEXT_BYTES,
        )
        .or_else(|| run_stdout_bytes("wl-paste", &["--no-newline"], MAX_CLIPBOARD_TEXT_BYTES))
        .or_else(|| {
            run_stdout_bytes(
                "xclip",
                &["-selection", "clipboard", "-o"],
                MAX_CLIPBOARD_TEXT_BYTES,
            )
        })
        .or_else(|| {
            run_stdout_bytes(
                "xsel",
                &["--clipboard", "--output"],
                MAX_CLIPBOARD_TEXT_BYTES,
            )
        })?;
        String::from_utf8(bytes)
            .ok()
            .and_then(normalize_clipboard_text_unix)
    }
}

fn write_clipboard_text_unix(text: &str) -> bool {
    #[cfg(target_os = "macos")]
    {
        pipe_to_command("pbcopy", &[], text)
    }
    #[cfg(not(target_os = "macos"))]
    {
        pipe_to_command("wl-copy", &[], text)
            || pipe_to_command("xclip", &["-selection", "clipboard"], text)
            || pipe_to_command("xsel", &["--clipboard", "--input"], text)
    }
}

fn read_clipboard_image_unix() -> Option<ClipboardImage> {
    read_clipboard_image_candidates_unix().into_iter().next()
}

fn read_clipboard_image_candidates_unix() -> Vec<ClipboardImage> {
    #[cfg(target_os = "macos")]
    {
        read_macos_clipboard_images()
    }
    #[cfg(not(target_os = "macos"))]
    {
        read_linux_clipboard_images()
    }
}

#[cfg(target_os = "macos")]
fn read_macos_clipboard_images() -> Vec<ClipboardImage> {
    let mut out = Vec::new();
    for class_name in ["PNGf", "TIFF"] {
        let script = format!("try\nreturn the clipboard as «class {class_name}»\nend try");
        if let Some(raw) =
            run_stdout_bytes("osascript", &["-e", &script], MAX_CLIPBOARD_IMAGE_BYTES * 2)
            && let Ok(text) = std::str::from_utf8(&raw)
            && let Some(bytes) = parse_osascript_hex_data(text, MAX_CLIPBOARD_IMAGE_BYTES)
        {
            out.push(ClipboardImage::EncodedBytes(bytes));
        }
    }
    out
}

#[cfg(not(target_os = "macos"))]
fn read_linux_clipboard_images() -> Vec<ClipboardImage> {
    if let Some(types_raw) = run_stdout_bytes("wl-paste", &["--list-types"], 64 * 1024)
        && let Ok(types_str) = std::str::from_utf8(&types_raw)
    {
        let items = collect_linux_clipboard_from_types(types_str, |mime| {
            run_stdout_bytes("wl-paste", &["--type", mime], MAX_CLIPBOARD_IMAGE_BYTES)
        });
        if !items.is_empty() {
            return items;
        }
    }

    if let Some(types_raw) = run_stdout_bytes(
        "xclip",
        &["-selection", "clipboard", "-t", "TARGETS", "-o"],
        64 * 1024,
    ) && let Ok(types_str) = std::str::from_utf8(&types_raw)
    {
        return collect_linux_clipboard_from_types(types_str, |mime| {
            run_stdout_bytes(
                "xclip",
                &["-selection", "clipboard", "-t", mime, "-o"],
                MAX_CLIPBOARD_IMAGE_BYTES,
            )
        });
    }

    Vec::new()
}

#[cfg(not(target_os = "macos"))]
fn collect_linux_clipboard_from_types(
    types_listing: &str,
    mut fetch_mime: impl FnMut(&str) -> Option<Vec<u8>>,
) -> Vec<ClipboardImage> {
    let mut results = Vec::new();
    if let Some(mime) = pick_best_image_mime(types_listing)
        && let Some(bytes) = fetch_mime(mime)
    {
        results.push(ClipboardImage::EncodedBytes(bytes));
    }
    if types_listing
        .lines()
        .any(|line| line.trim().eq_ignore_ascii_case("text/uri-list"))
        && let Some(raw_uris) = fetch_mime("text/uri-list")
        && let Ok(uri_text) = std::str::from_utf8(&raw_uris)
    {
        for path in parse_file_uri_list(uri_text) {
            results.push(ClipboardImage::FilePath(path));
        }
    }
    results
}

#[cfg(any(not(target_os = "macos"), test))]
fn pick_best_image_mime(types_listing: &str) -> Option<&'static str> {
    PREFERRED_IMAGE_MIMES.into_iter().find(|preferred| {
        types_listing
            .lines()
            .any(|line| line.trim().eq_ignore_ascii_case(preferred))
    })
}

#[cfg(any(not(target_os = "macos"), test))]
fn parse_file_uri_list(uri_list: &str) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    for line in uri_list.lines().take(32) {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let Some(rest) = trimmed
            .strip_prefix("file://localhost")
            .or_else(|| trimmed.strip_prefix("file://"))
        else {
            continue;
        };
        if !rest.starts_with('/') {
            continue;
        }
        if let Some(decoded) = percent_decode_utf8(rest) {
            paths.push(PathBuf::from(decoded));
        }
    }
    paths
}

#[cfg(any(not(target_os = "macos"), test))]
fn percent_decode_utf8(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hi = hex_nibble(bytes[i + 1])?;
            let lo = hex_nibble(bytes[i + 2])?;
            out.push((hi << 4) | lo);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

#[cfg(any(target_os = "macos", test))]
fn parse_osascript_hex_data(output: &str, max_bytes: usize) -> Option<Vec<u8>> {
    let trimmed = output.trim();
    let inner = trimmed
        .strip_prefix("«data ")
        .and_then(|s| s.strip_suffix('»'))?;
    if inner.len() < 4 {
        return None;
    }
    let hex = inner.get(4..)?.trim();
    if hex.is_empty() || !hex.len().is_multiple_of(2) || hex.len() / 2 > max_bytes {
        return None;
    }
    let raw = hex.as_bytes();
    let mut bytes = Vec::with_capacity(raw.len() / 2);
    let mut i = 0;
    while i + 1 < raw.len() {
        let hi = hex_nibble(raw[i])?;
        let lo = hex_nibble(raw[i + 1])?;
        bytes.push((hi << 4) | lo);
        i += 2;
    }
    Some(bytes)
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn picks_preferred_image_mime_in_priority_order() {
        assert_eq!(
            pick_best_image_mime("text/plain\nimage/jpeg\nimage/png\n"),
            Some("image/png")
        );
        assert_eq!(
            pick_best_image_mime("text/html\nimage/webp\n"),
            Some("image/webp")
        );
        assert_eq!(
            pick_best_image_mime("text/html\nimage/svg+xml\n"),
            Some("image/svg+xml")
        );
        assert_eq!(pick_best_image_mime("text/plain\nUTF8_STRING\n"), None);
    }

    #[test]
    fn parses_file_uri_list_with_percent_encoding() {
        let uris = "# comment\nfile:///home/user/My%20Notes/sketch%201.png\nhttps://example.com/a.png\nfile://localhost/tmp/photo.jpg\n";
        let paths = parse_file_uri_list(uris);
        assert_eq!(
            paths,
            vec![
                PathBuf::from("/home/user/My Notes/sketch 1.png"),
                PathBuf::from("/tmp/photo.jpg"),
            ]
        );
    }

    #[test]
    fn parses_osascript_png_hex_and_rejects_malformed() {
        assert_eq!(
            parse_osascript_hex_data("«data PNGf89504E47»\n", 1024),
            Some(vec![0x89, 0x50, 0x4E, 0x47])
        );
        assert_eq!(parse_osascript_hex_data("«data PNGf895»", 1024), None);
        assert_eq!(parse_osascript_hex_data("«data PNGfZZZZ»", 1024), None);
        assert_eq!(parse_osascript_hex_data("«data PNGf89504E47»", 2), None);
    }

    #[test]
    fn macos_save_dialog_uses_on_run_argv_without_interpolating_untrusted_paths() {
        let evil_dir = Path::new("/tmp/x\" & (do shell script \"id\") & \"\\");
        let evil_name = "notes\"\\\n--evil.pcraft";
        let args = build_macos_save_dialog_args("PaperCraft Notebook", evil_name, Some(evil_dir));

        assert_eq!(args[0], "-e");
        assert!(args[1].contains("on run argv"));
        assert!(!args[1].contains("do shell script"));
        assert!(!args[1].contains(evil_name));
        assert!(!args[1].contains("tmp/x"));
        assert_eq!(args[2], "--");
        assert_eq!(args[3], "Save PaperCraft Notebook");
        assert_eq!(args[4], evil_name);
        assert_eq!(args[5], evil_dir.to_string_lossy());

        let no_dir_args = build_macos_save_dialog_args("PDF", "-leading-dash.pdf", None);
        assert_eq!(no_dir_args.len(), 5);
        assert_eq!(no_dir_args[2], "--");
        assert_eq!(no_dir_args[4], "-leading-dash.pdf");

        let multi_open_args =
            build_macos_multi_open_dialog_args("PDF Document", &["pdf"], Some(evil_dir));
        assert_eq!(multi_open_args[0], "-e");
        assert!(multi_open_args[1].contains("multiple selections allowed"));
        assert!(!multi_open_args[1].contains("tmp/x"));
        assert_eq!(multi_open_args[2], "--");
        assert_eq!(multi_open_args[3], "Open PDF Document");
        assert_eq!(multi_open_args[4], evil_dir.to_string_lossy());
        assert_eq!(multi_open_args[5], "pdf");

        assert_eq!(
            parse_multi_path_dialog_output(b"\n /tmp/One.pdf \r\n /tmp/Two.pdf \n"),
            vec![PathBuf::from("/tmp/One.pdf"), PathBuf::from("/tmp/Two.pdf"),]
        );
    }

    #[test]
    fn unix_native_print_helpers_sanitize_titles_and_portal_paths() {
        assert_eq!(sanitize_print_job_title("-evil\n\tTitle"), "_evil Title");
        assert_eq!(sanitize_print_job_title("  \x00 "), "PaperCraft Notebook");

        assert_eq!(
            portal_request_path(":1.234", "papercraft_print_42"),
            "/org/freedesktop/portal/desktop/request/1_234/papercraft_print_42"
        );
        assert_eq!(
            portal_request_path(":1.99", "bad-token/with!chars"),
            "/org/freedesktop/portal/desktop/request/1_99/badtokenwithchars"
        );
        assert_eq!(
            portal_request_path(":1.9", "---"),
            "/org/freedesktop/portal/desktop/request/1_9/papercraft_print"
        );
    }

    #[test]
    fn unix_save_dialog_helpers_handle_zenity4_and_missing_extensions() {
        assert!(zenity_rejected_confirm_overwrite(
            "Unknown option --confirm-overwrite"
        ));
        assert!(zenity_rejected_confirm_overwrite(
            "zenity: unrecognized option '--confirm-overwrite'"
        ));
        assert!(zenity_rejected_confirm_overwrite(
            "Option --confirm-overwrite is not supported"
        ));
        assert!(!zenity_rejected_confirm_overwrite(""));
        assert!(!zenity_rejected_confirm_overwrite("Gtk-WARNING: theme"));

        assert_eq!(
            ensure_save_extension(PathBuf::from("/tmp/MyBackup"), "pcraftpkg"),
            PathBuf::from("/tmp/MyBackup.pcraftpkg")
        );
        assert_eq!(
            ensure_save_extension(PathBuf::from("/tmp/MyBackup.pcraftpkg"), "pcraftpkg"),
            PathBuf::from("/tmp/MyBackup.pcraftpkg")
        );
        assert_eq!(
            ensure_save_extension(PathBuf::from("/tmp/MyBackup.pdf"), "pcraftpkg"),
            PathBuf::from("/tmp/MyBackup.pdf")
        );
        assert_eq!(
            ensure_save_extension(PathBuf::from("/tmp/MyBackup"), ".pcraft"),
            PathBuf::from("/tmp/MyBackup.pcraft")
        );
        assert_eq!(
            ensure_save_extension(PathBuf::from("/"), "pcraftpkg"),
            PathBuf::from("/")
        );

        let missing_dir = Path::new("/definitely/missing/papercraft_dir");
        assert!(!missing_dir.exists());
        let mac_args = build_macos_save_dialog_args(
            "Backup",
            "out.pcraftpkg",
            missing_dir.exists().then_some(missing_dir),
        );
        assert_eq!(mac_args.len(), 5);
        assert!(!mac_args.iter().any(|a| a.contains("definitely/missing")));

        let evil_folder = Path::new("/tmp/x\" & (do shell script \"id\")");
        let folder_args = build_macos_folder_dialog_args(Some(evil_folder));
        assert_eq!(folder_args[0], "-e");
        assert!(folder_args[1].contains("choose folder"));
        assert!(!folder_args[1].contains("do shell script"));
        assert_eq!(folder_args[2], "--");
        assert_eq!(folder_args[4], evil_folder.to_string_lossy());
        assert_eq!(build_macos_folder_dialog_args(None).len(), 4);
    }
}

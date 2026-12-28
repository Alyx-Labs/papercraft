//! Safe pure-Rust Linux X11 XInput2 tablet and pointer-isolation monitor (`x11rb`).
//!
//! Opens an independent read-only X11 connection to subscribe to `XI_RawMotion`,
//! `XI_RawButtonPress`, `XI_RawButtonRelease`, `XI_RawTouchBegin`, `XI_RawTouchEnd`, and
//! `XI_HierarchyChanged` on the root window, classifying every slave pointer device (`Stylus`,
//! `Touch`, `Touchpad`, `Trackpoint`, `Mouse`) and extracting native pressure/tilt/rotation and
//! independent Side Button 1 / Side Button 2 events without any `unsafe` code.

use std::collections::HashMap;
use std::fs::File;
use std::io::{ErrorKind, Read as _, Write as _};
use std::os::fd::AsFd;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use rustix::event::{PollFd, PollFlags};
use rustix::pipe::{self, PipeFlags};
use x11rb::connection::Connection as _;
use x11rb::protocol::Event;
use x11rb::protocol::xinput::{self, ConnectionExt as _, DeviceClassData, EventMask, XIEventMask};
use x11rb::protocol::xproto::{self, ConnectionExt as _};
use x11rb::rust_connection::RustConnection;

use crate::input::{InputDeviceClass, StylusButtonId};
use crate::xi::{Device, State};
use crate::{ConnectedPenDevice, Sample};

/// Callback invoked when XInput2 stylus state changes and the UI loop should repaint.
pub type RepaintWaker = Arc<dyn Fn() + Send + Sync>;

fn fp3232_to_f64(fp: xinput::Fp3232) -> f64 {
    f64::from(fp.integral) + (f64::from(fp.frac) / 4_294_967_296.0)
}

fn decode_valuators(mask: &[u32], values: &[xinput::Fp3232]) -> Vec<(u16, f64)> {
    let mut out = Vec::new();
    let mut val_idx = 0usize;
    for (word_idx, &word) in mask.iter().enumerate() {
        if word == 0 {
            continue;
        }
        for bit in 0..32u32 {
            if (word & (1u32 << bit)) != 0 {
                let axis = (word_idx * 32) + bit as usize;
                if let Some(&fp) = values.get(val_idx) {
                    if let Ok(axis_u16) = u16::try_from(axis) {
                        out.push((axis_u16, fp3232_to_f64(fp)));
                    }
                    val_idx += 1;
                }
            }
        }
    }
    out
}

fn query_devices(conn: &RustConnection) -> Vec<Device> {
    let Ok(cookie) = conn.xinput_xi_query_device(0u16) else {
        return Vec::new();
    };
    let Ok(reply) = cookie.reply() else {
        return Vec::new();
    };

    let mut atom_names: HashMap<xproto::Atom, String> = HashMap::new();
    let mut devices = Vec::new();
    for info in &reply.infos {
        if !info.enabled {
            continue;
        }
        let name = String::from_utf8_lossy(&info.name).into_owned();
        let mut valuators = Vec::new();
        for cls in &info.classes {
            if let DeviceClassData::Valuator(val) = cls.data {
                let label_str = if let Some(cached) = atom_names.get(&val.label) {
                    cached.clone()
                } else {
                    let resolved = conn
                        .get_atom_name(val.label)
                        .ok()
                        .and_then(|c| c.reply().ok())
                        .map(|r| String::from_utf8_lossy(&r.name).into_owned())
                        .unwrap_or_default();
                    atom_names.insert(val.label, resolved.clone());
                    resolved
                };
                valuators.push((
                    val.number,
                    label_str,
                    fp3232_to_f64(val.min),
                    fp3232_to_f64(val.max),
                ));
            }
        }
        devices.push(Device::new(info.deviceid, &name, valuators));
    }
    devices
}

fn drain_pipe_nonblocking(file: &mut File) {
    let mut buf = [0u8; 64];
    loop {
        match file.read(&mut buf) {
            Ok(0) => break,
            Ok(_) => continue,
            Err(err) if err.kind() == ErrorKind::WouldBlock => break,
            Err(_) => break,
        }
    }
}

fn handle_x11_event(conn: &RustConnection, state: &Mutex<State>, event: Event) -> bool {
    match event {
        Event::XinputRawMotion(ev) => {
            let vals = decode_valuators(&ev.valuator_mask, &ev.axisvalues);
            state
                .lock()
                .ok()
                .is_some_and(|mut st| st.on_motion(ev.sourceid, vals, Some(f64::from(ev.time))))
        }
        Event::XinputRawButtonPress(ev) => {
            let vals = decode_valuators(&ev.valuator_mask, &ev.axisvalues);
            state.lock().ok().is_some_and(|mut st| {
                st.on_button(ev.sourceid, ev.detail, true, vals, Some(f64::from(ev.time)))
            })
        }
        Event::XinputRawButtonRelease(ev) => {
            let vals = decode_valuators(&ev.valuator_mask, &ev.axisvalues);
            state.lock().ok().is_some_and(|mut st| {
                st.on_button(
                    ev.sourceid,
                    ev.detail,
                    false,
                    vals,
                    Some(f64::from(ev.time)),
                )
            })
        }
        Event::XinputRawTouchBegin(ev) => {
            if let Ok(mut st) = state.lock() {
                st.on_touch(ev.sourceid, true);
            }
            false
        }
        Event::XinputRawTouchEnd(ev) => {
            if let Ok(mut st) = state.lock() {
                st.on_touch(ev.sourceid, false);
            }
            false
        }
        Event::XinputHierarchy(_) => {
            let devices = query_devices(conn);
            if let Ok(mut st) = state.lock() {
                st.set_devices(devices);
            }
            true
        }
        _ => false,
    }
}

fn run_x11_watcher(
    conn: RustConnection,
    mut wake_read: File,
    shutdown: Arc<AtomicBool>,
    state: Arc<Mutex<State>>,
    repaint_waker: RepaintWaker,
) {
    while !shutdown.load(Ordering::Acquire) {
        let mut wake = false;
        loop {
            match conn.poll_for_event() {
                Ok(Some(ev)) => {
                    wake |= handle_x11_event(&conn, &state, ev);
                }
                Ok(None) => break,
                Err(err) => {
                    log::warn!("X11 XInput2 monitor stopped: {err}");
                    return;
                }
            }
        }
        if wake {
            repaint_waker();
        }
        if shutdown.load(Ordering::Acquire) {
            break;
        }
        let x11_fd = conn.stream().as_fd();
        let wake_fd = wake_read.as_fd();
        let mut fds = [
            PollFd::new(&x11_fd, PollFlags::IN),
            PollFd::new(&wake_fd, PollFlags::IN),
        ];
        if rustix::event::poll(&mut fds, None).is_err() {
            continue;
        }
        if fds[1]
            .revents()
            .intersects(PollFlags::IN | PollFlags::ERR | PollFlags::HUP)
        {
            drain_pipe_nonblocking(&mut wake_read);
        }
    }
}

/// Active Linux X11 XInput2 stylus & pointer-isolation monitor.
pub struct Monitor {
    state: Arc<Mutex<State>>,
    shutdown: Arc<AtomicBool>,
    wake_write: Mutex<Option<File>>,
    watcher: Mutex<Option<JoinHandle<()>>>,
}

impl Monitor {
    /// Connects to the active X11 display and subscribes to XInput2 raw device events.
    pub fn install(repaint_waker: RepaintWaker) -> Result<Self, crate::Error> {
        let (conn, screen_num) = RustConnection::connect(None)
            .map_err(|err| crate::Error::Unsupported(format!("X11 connect failed: {err}")))?;
        let ver = conn
            .xinput_xi_query_version(2, 2)
            .map_err(|err| crate::Error::Unsupported(format!("XInput2 query failed: {err}")))?
            .reply()
            .map_err(|err| crate::Error::Unsupported(format!("XInput2 unsupported: {err}")))?;
        if ver.major_version < 2 {
            return Err(crate::Error::Unsupported(
                "XInput2 version 2.x unavailable".to_string(),
            ));
        }
        let Some(screen) = conn.setup().roots.get(screen_num) else {
            return Err(crate::Error::Platform("X11 screen unavailable".to_string()));
        };
        let mask_bits = XIEventMask::RAW_MOTION
            | XIEventMask::RAW_BUTTON_PRESS
            | XIEventMask::RAW_BUTTON_RELEASE
            | XIEventMask::RAW_TOUCH_BEGIN
            | XIEventMask::RAW_TOUCH_END
            | XIEventMask::HIERARCHY;
        let event_mask = EventMask {
            deviceid: 0u16, // XIAllDevices
            mask: vec![mask_bits],
        };
        conn.xinput_xi_select_events(screen.root, &[event_mask])
            .map_err(|err| crate::Error::Platform(format!("XISelectEvents failed: {err}")))?;
        let _ = conn.flush();

        let initial_devices = query_devices(&conn);
        let mut st = State::default();
        st.set_devices(initial_devices);
        let state = Arc::new(Mutex::new(st));

        let (wake_read_fd, wake_write_fd) =
            pipe::pipe_with(PipeFlags::CLOEXEC | PipeFlags::NONBLOCK).map_err(|err| {
                crate::Error::Platform(format!("X11 tablet wake pipe failed: {err}"))
            })?;
        let wake_read = File::from(wake_read_fd);
        let wake_write = File::from(wake_write_fd);
        let shutdown = Arc::new(AtomicBool::new(false));

        let watcher_shutdown = Arc::clone(&shutdown);
        let watcher_state = Arc::clone(&state);
        let watcher = std::thread::Builder::new()
            .name("papercraft-x11-xi2".to_string())
            .spawn(move || {
                run_x11_watcher(
                    conn,
                    wake_read,
                    watcher_shutdown,
                    watcher_state,
                    repaint_waker,
                );
            })
            .map_err(|err| {
                crate::Error::Platform(format!("X11 XInput2 watcher spawn failed: {err}"))
            })?;

        Ok(Self {
            state,
            shutdown,
            wake_write: Mutex::new(Some(wake_write)),
            watcher: Mutex::new(Some(watcher)),
        })
    }

    pub fn on_window_focus_lost(&self) {
        if let Ok(mut st) = self.state.lock() {
            st.on_window_focus_lost();
        }
    }

    pub fn shutdown(&self) {
        self.shutdown.store(true, Ordering::Release);
        if let Ok(mut pipe_slot) = self.wake_write.lock()
            && let Some(mut writer) = pipe_slot.take()
        {
            let _ = writer.write_all(&[1u8]);
        }
        let handle = self.watcher.lock().ok().and_then(|mut g| g.take());
        if let Some(join) = handle {
            let _ = join.join();
        }
    }

    pub fn drain_samples(&self) -> Vec<Sample> {
        self.state
            .lock()
            .map(|mut st| st.drain_samples())
            .unwrap_or_default()
    }

    #[must_use]
    pub fn pen_in_proximity(&self) -> bool {
        self.state
            .lock()
            .ok()
            .is_some_and(|st| st.pen_in_proximity())
    }

    #[must_use]
    pub fn pen_in_contact(&self) -> bool {
        self.state.lock().ok().is_some_and(|st| st.pen_in_contact())
    }

    #[must_use]
    pub fn pointer_device_kind(&self) -> InputDeviceClass {
        self.state
            .lock()
            .map(|st| st.pointer_device_kind())
            .unwrap_or(InputDeviceClass::Unknown)
    }

    #[must_use]
    pub fn pen_end(&self) -> Option<bool> {
        self.state.lock().ok().and_then(|st| st.pen_end())
    }

    #[must_use]
    pub fn is_barrel_button_down(&self) -> bool {
        self.state
            .lock()
            .ok()
            .is_some_and(|st| st.is_barrel_button_down())
    }

    #[must_use]
    pub fn is_secondary_barrel_button_down(&self) -> bool {
        self.state
            .lock()
            .ok()
            .is_some_and(|st| st.is_secondary_barrel_button_down())
    }

    #[must_use]
    pub fn priority_button(&self) -> Option<StylusButtonId> {
        self.state.lock().ok().and_then(|st| st.priority_button())
    }

    pub fn take_barrel_press_count(&self) -> u32 {
        self.state
            .lock()
            .map(|mut st| st.take_barrel_press_count())
            .unwrap_or(0)
    }

    pub fn take_secondary_barrel_press_count(&self) -> u32 {
        self.state
            .lock()
            .map(|mut st| st.take_secondary_barrel_press_count())
            .unwrap_or(0)
    }

    pub fn take_had_contact_in_frame(&self) -> bool {
        self.state
            .lock()
            .map(|mut st| st.take_had_contact_in_frame())
            .unwrap_or(false)
    }

    pub fn take_pen_devices_dirty(&self) -> bool {
        self.state
            .lock()
            .map(|mut st| st.take_pen_devices_dirty())
            .unwrap_or(false)
    }

    #[must_use]
    pub fn connected_pen_devices(&self) -> Vec<ConnectedPenDevice> {
        self.state
            .lock()
            .map(|st| st.connected_pen_devices())
            .unwrap_or_default()
    }
}

impl Drop for Monitor {
    fn drop(&mut self) {
        self.shutdown();
    }
}

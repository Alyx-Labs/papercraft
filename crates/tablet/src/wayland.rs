//! Linux Wayland `zwp_tablet_v2` guest-queue monitor alongside `winit`.
//!
//! Binds `zwp_tablet_manager_v2` and optional `wp_cursor_shape_manager_v1` on a private
//! `wl_event_queue` attached to `winit`'s `wl_display`. A background watcher thread only
//! calls `prepare_read` + `poll` + `read_without_dispatch`; all `dispatch_pending` calls
//! happen strictly on the main UI thread so `winit`'s `wl_surface` user-data is never raced.

#![allow(unsafe_code)]

use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::fs::File;
use std::io::{ErrorKind, Read as _, Write as _};
use std::os::fd::AsFd;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use rustix::event::{PollFd, PollFlags};
use rustix::pipe::{self, PipeFlags};
use wayland_client::backend::{Backend, WaylandError};
use wayland_client::protocol::wl_pointer::{self, WlPointer};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::protocol::wl_seat::{self, WlSeat};
use wayland_client::protocol::wl_touch::{self, WlTouch};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum};
use wayland_protocols::wp::cursor_shape::v1::client::wp_cursor_shape_device_v1::{
    self, WpCursorShapeDeviceV1,
};
use wayland_protocols::wp::cursor_shape::v1::client::wp_cursor_shape_manager_v1::{
    self, WpCursorShapeManagerV1,
};
use wayland_protocols::wp::pointer_gestures::zv1::client::zwp_pointer_gesture_hold_v1::{
    self, ZwpPointerGestureHoldV1,
};
use wayland_protocols::wp::pointer_gestures::zv1::client::zwp_pointer_gesture_pinch_v1::{
    self, ZwpPointerGesturePinchV1,
};
use wayland_protocols::wp::pointer_gestures::zv1::client::zwp_pointer_gesture_swipe_v1::{
    self, ZwpPointerGestureSwipeV1,
};
use wayland_protocols::wp::pointer_gestures::zv1::client::zwp_pointer_gestures_v1::{
    self, ZwpPointerGesturesV1,
};
use wayland_protocols::wp::tablet::zv2::client::zwp_tablet_manager_v2::{self, ZwpTabletManagerV2};
use wayland_protocols::wp::tablet::zv2::client::zwp_tablet_pad_dial_v2::{
    self, ZwpTabletPadDialV2,
};
use wayland_protocols::wp::tablet::zv2::client::zwp_tablet_pad_group_v2::{
    self, ZwpTabletPadGroupV2,
};
use wayland_protocols::wp::tablet::zv2::client::zwp_tablet_pad_ring_v2::{
    self, ZwpTabletPadRingV2,
};
use wayland_protocols::wp::tablet::zv2::client::zwp_tablet_pad_strip_v2::{
    self, ZwpTabletPadStripV2,
};
use wayland_protocols::wp::tablet::zv2::client::zwp_tablet_pad_v2::{self, ZwpTabletPadV2};
use wayland_protocols::wp::tablet::zv2::client::zwp_tablet_seat_v2::{self, ZwpTabletSeatV2};
use wayland_protocols::wp::tablet::zv2::client::zwp_tablet_tool_v2::{self, ZwpTabletToolV2};
use wayland_protocols::wp::tablet::zv2::client::zwp_tablet_v2::{self, ZwpTabletV2};

use crate::input::{InputDeviceClass, StylusButtonId};
use crate::wayland_tablet::{
    WaylandBusType, WaylandCursorShape, WaylandPenEvent, WaylandPointerKind, WaylandTabletState,
    WaylandToolType,
};
use crate::{ConnectedPenDevice, Sample};

fn map_sysfs_default_pointer_kind(cls: InputDeviceClass) -> WaylandPointerKind {
    match cls {
        InputDeviceClass::Mouse => WaylandPointerKind::Mouse,
        InputDeviceClass::Touchpad => WaylandPointerKind::Touchpad,
        InputDeviceClass::Trackpoint => WaylandPointerKind::Trackpoint,
        InputDeviceClass::Touch => WaylandPointerKind::Touch,
        InputDeviceClass::Stylus | InputDeviceClass::Unknown => WaylandPointerKind::Unknown,
    }
}

const MAX_SEATS: usize = 16;
const WATCHER_IDLE_WAIT: Duration = Duration::from_millis(50);

/// Callback invoked when Wayland events arrive and the UI loop should wake up.
pub type RepaintWaker = Arc<dyn Fn() + Send + Sync>;

struct DispatcherState {
    target_surface_addr: usize,
    tablet: WaylandTabletState,
    registry: Option<WlRegistry>,
    seats: HashMap<u32, WlSeat>,
    pointers: HashMap<u32, WlPointer>,
    pointer_on_target_surface: HashSet<u32>,
    touches: HashMap<u32, WlTouch>,
    pointer_gestures: Option<ZwpPointerGesturesV1>,
    gesture_pointers_bound: HashSet<u32>,
    swipe_gestures: Vec<ZwpPointerGestureSwipeV1>,
    pinch_gestures: Vec<ZwpPointerGesturePinchV1>,
    hold_gestures: Vec<ZwpPointerGestureHoldV1>,
    tablet_seat_for_seat: HashSet<u32>,
    tablet_manager: Option<ZwpTabletManagerV2>,
    tablet_seats: Vec<ZwpTabletSeatV2>,
    tablets: HashMap<u32, ZwpTabletV2>,
    tools: HashMap<u32, ZwpTabletToolV2>,
    pads: HashMap<u32, ZwpTabletPadV2>,
    pad_groups: Vec<ZwpTabletPadGroupV2>,
    pad_rings: Vec<ZwpTabletPadRingV2>,
    pad_strips: Vec<ZwpTabletPadStripV2>,
    pad_dials: Vec<ZwpTabletPadDialV2>,
    cursor_shape_manager: Option<WpCursorShapeManagerV1>,
    cursor_shape_devices: HashMap<u32, WpCursorShapeDeviceV1>,
    desired_cursor: WaylandCursorShape,
    last_applied_cursor: Option<(u32, u32, WaylandCursorShape)>,
    pending_repaint: bool,
}

impl DispatcherState {
    fn new(target_surface_addr: usize) -> Self {
        let mut tablet = WaylandTabletState::new();
        tablet.set_default_non_pen_pointer_kind(map_sysfs_default_pointer_kind(
            crate::linux::default_non_pen_pointer_kind(),
        ));
        Self {
            target_surface_addr,
            tablet,
            registry: None,
            seats: HashMap::new(),
            pointers: HashMap::new(),
            pointer_on_target_surface: HashSet::new(),
            touches: HashMap::new(),
            pointer_gestures: None,
            gesture_pointers_bound: HashSet::new(),
            swipe_gestures: Vec::new(),
            pinch_gestures: Vec::new(),
            hold_gestures: Vec::new(),
            tablet_seat_for_seat: HashSet::new(),
            tablet_manager: None,
            tablet_seats: Vec::new(),
            tablets: HashMap::new(),
            tools: HashMap::new(),
            pads: HashMap::new(),
            pad_groups: Vec::new(),
            pad_rings: Vec::new(),
            pad_strips: Vec::new(),
            pad_dials: Vec::new(),
            cursor_shape_manager: None,
            cursor_shape_devices: HashMap::new(),
            desired_cursor: WaylandCursorShape::Default,
            last_applied_cursor: None,
            pending_repaint: false,
        }
    }

    fn bind_missing_tablet_seats(&mut self, qh: &QueueHandle<Self>) {
        let Some(manager) = self.tablet_manager.as_ref() else {
            return;
        };
        let seat_ids: Vec<u32> = self.seats.keys().copied().collect();
        for seat_id in seat_ids {
            if self.tablet_seat_for_seat.contains(&seat_id) {
                continue;
            }
            if let Some(seat) = self.seats.get(&seat_id) {
                let tablet_seat = manager.get_tablet_seat(seat, qh, ());
                self.tablet_seats.push(tablet_seat);
                self.tablet_seat_for_seat.insert(seat_id);
            }
        }
    }

    fn bind_missing_pointer_gestures(&mut self, qh: &QueueHandle<Self>) {
        let Some(gestures) = self.pointer_gestures.as_ref() else {
            return;
        };
        let ptr_ids: Vec<u32> = self.pointers.keys().copied().collect();
        for seat_id in ptr_ids {
            if self.gesture_pointers_bound.contains(&seat_id) {
                continue;
            }
            if let Some(ptr) = self.pointers.get(&seat_id) {
                self.swipe_gestures
                    .push(gestures.get_swipe_gesture(ptr, qh, ()));
                self.pinch_gestures
                    .push(gestures.get_pinch_gesture(ptr, qh, ()));
                if gestures.version() >= 3 {
                    self.hold_gestures
                        .push(gestures.get_hold_gesture(ptr, qh, ()));
                }
                self.gesture_pointers_bound.insert(seat_id);
            }
        }
    }

    fn bind_missing_cursor_shape_devices(&mut self, qh: &QueueHandle<Self>) {
        let Some(manager) = self.cursor_shape_manager.as_ref() else {
            return;
        };
        let tool_ids: Vec<u32> = self.tools.keys().copied().collect();
        for tool_id in tool_ids {
            if self.cursor_shape_devices.contains_key(&tool_id) {
                continue;
            }
            if let Some(tool) = self.tools.get(&tool_id) {
                let device = manager.get_tablet_tool_v2(tool, qh, ());
                self.cursor_shape_devices.insert(tool_id, device);
            }
        }
    }

    fn apply_cursor_for_tool(&mut self, tool_id: u32, serial: u32) {
        if self.cursor_shape_manager.is_none() {
            return;
        }
        let key = (tool_id, serial, self.desired_cursor);
        if self.last_applied_cursor == Some(key) {
            return;
        }
        match map_cursor_shape(self.desired_cursor) {
            None => {
                if let Some(tool) = self.tools.get(&tool_id) {
                    tool.set_cursor(serial, None, 0, 0);
                    self.last_applied_cursor = Some(key);
                }
            }
            Some(wp_shape) => {
                if let Some(device) = self.cursor_shape_devices.get(&tool_id) {
                    device.set_shape(serial, wp_shape);
                    self.last_applied_cursor = Some(key);
                }
            }
        }
    }

    fn sync_active_cursor(&mut self) -> bool {
        let Some((tool_id, serial)) = self.tablet.active_tool_proximity_serial() else {
            return false;
        };
        let prev = self.last_applied_cursor;
        self.apply_cursor_for_tool(tool_id, serial);
        self.last_applied_cursor != prev
    }

    fn destroy_all_proxies(&mut self) {
        for (_, dev) in self.cursor_shape_devices.drain() {
            dev.destroy();
        }
        for (_, tool) in self.tools.drain() {
            tool.destroy();
        }
        for (_, tablet) in self.tablets.drain() {
            tablet.destroy();
        }
        for dial in self.pad_dials.drain(..) {
            dial.destroy();
        }
        for strip in self.pad_strips.drain(..) {
            strip.destroy();
        }
        for ring in self.pad_rings.drain(..) {
            ring.destroy();
        }
        for group in self.pad_groups.drain(..) {
            group.destroy();
        }
        for (_, pad) in self.pads.drain() {
            pad.destroy();
        }
        for tablet_seat in self.tablet_seats.drain(..) {
            tablet_seat.destroy();
        }
        self.tablet_seat_for_seat.clear();
        if let Some(manager) = self.tablet_manager.take() {
            manager.destroy();
        }
        if let Some(manager) = self.cursor_shape_manager.take() {
            manager.destroy();
        }
        for g in self.hold_gestures.drain(..) {
            g.destroy();
        }
        for g in self.pinch_gestures.drain(..) {
            g.destroy();
        }
        for g in self.swipe_gestures.drain(..) {
            g.destroy();
        }
        self.gesture_pointers_bound.clear();
        if let Some(pg) = self.pointer_gestures.take() {
            pg.release();
        }
        for (_, ptr) in self.pointers.drain() {
            if ptr.version() >= 3 {
                ptr.release();
            }
        }
        self.pointer_on_target_surface.clear();
        for (_, touch) in self.touches.drain() {
            if touch.version() >= 3 {
                touch.release();
            }
        }
        for (_, seat) in self.seats.drain() {
            if seat.version() >= 5 {
                seat.release();
            }
        }
        let _ = self.registry.take();
    }
}

fn map_cursor_shape(shape: WaylandCursorShape) -> Option<wp_cursor_shape_device_v1::Shape> {
    match shape {
        WaylandCursorShape::None => None,
        WaylandCursorShape::Default => Some(wp_cursor_shape_device_v1::Shape::Default),
        WaylandCursorShape::Pointer => Some(wp_cursor_shape_device_v1::Shape::Pointer),
        WaylandCursorShape::Text => Some(wp_cursor_shape_device_v1::Shape::Text),
        WaylandCursorShape::Crosshair => Some(wp_cursor_shape_device_v1::Shape::Crosshair),
        WaylandCursorShape::Grab => Some(wp_cursor_shape_device_v1::Shape::Grab),
        WaylandCursorShape::Grabbing => Some(wp_cursor_shape_device_v1::Shape::Grabbing),
        WaylandCursorShape::Move => Some(wp_cursor_shape_device_v1::Shape::Move),
        WaylandCursorShape::EwResize => Some(wp_cursor_shape_device_v1::Shape::EwResize),
        WaylandCursorShape::NsResize => Some(wp_cursor_shape_device_v1::Shape::NsResize),
        WaylandCursorShape::NwseResize => Some(wp_cursor_shape_device_v1::Shape::NwseResize),
        WaylandCursorShape::NeswResize => Some(wp_cursor_shape_device_v1::Shape::NeswResize),
        WaylandCursorShape::NotAllowed => Some(wp_cursor_shape_device_v1::Shape::NotAllowed),
    }
}

fn parse_tool_type(raw: WEnum<zwp_tablet_tool_v2::Type>) -> WaylandToolType {
    match raw {
        WEnum::Value(zwp_tablet_tool_v2::Type::Pen) => WaylandToolType::Pen,
        WEnum::Value(zwp_tablet_tool_v2::Type::Eraser) => WaylandToolType::Eraser,
        WEnum::Value(zwp_tablet_tool_v2::Type::Brush) => WaylandToolType::Brush,
        WEnum::Value(zwp_tablet_tool_v2::Type::Pencil) => WaylandToolType::Pencil,
        WEnum::Value(zwp_tablet_tool_v2::Type::Airbrush) => WaylandToolType::Airbrush,
        WEnum::Value(zwp_tablet_tool_v2::Type::Finger) => WaylandToolType::Finger,
        WEnum::Value(zwp_tablet_tool_v2::Type::Mouse) => WaylandToolType::Mouse,
        WEnum::Value(zwp_tablet_tool_v2::Type::Lens) => WaylandToolType::Lens,
        WEnum::Value(other) => WaylandToolType::from_raw(other as u32),
        WEnum::Unknown(v) => WaylandToolType::from_raw(v),
    }
}

fn parse_bus_type(raw: WEnum<zwp_tablet_v2::Bustype>) -> WaylandBusType {
    match raw {
        WEnum::Value(zwp_tablet_v2::Bustype::Usb) => WaylandBusType::Usb,
        WEnum::Value(zwp_tablet_v2::Bustype::Bluetooth) => WaylandBusType::Bluetooth,
        WEnum::Value(zwp_tablet_v2::Bustype::Virtual) => WaylandBusType::Virtual,
        WEnum::Value(zwp_tablet_v2::Bustype::Serial) => WaylandBusType::Serial,
        WEnum::Value(zwp_tablet_v2::Bustype::I2c) => WaylandBusType::I2c,
        WEnum::Value(other) => WaylandBusType::from_raw(other as u32),
        WEnum::Unknown(v) => WaylandBusType::from_raw(v),
    }
}

impl Dispatch<WlRegistry, ()> for DispatcherState {
    fn event(
        state: &mut Self,
        registry: &WlRegistry,
        event: wl_registry::Event,
        (): &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::Global {
            name,
            interface,
            version,
        } = event
        {
            match interface.as_str() {
                "wl_seat" if state.seats.len() < MAX_SEATS && !state.seats.contains_key(&name) => {
                    let seat: WlSeat = registry.bind(name, version.min(5), qh, ());
                    state.seats.insert(name, seat);
                    state.bind_missing_tablet_seats(qh);
                }
                "zwp_tablet_manager_v2" if state.tablet_manager.is_none() => {
                    let manager: ZwpTabletManagerV2 = registry.bind(name, version.min(2), qh, ());
                    state.tablet_manager = Some(manager);
                    state.bind_missing_tablet_seats(qh);
                }
                "wp_cursor_shape_manager_v1" if state.cursor_shape_manager.is_none() => {
                    let manager: WpCursorShapeManagerV1 =
                        registry.bind(name, version.min(1), qh, ());
                    state.cursor_shape_manager = Some(manager);
                    state.bind_missing_cursor_shape_devices(qh);
                }
                "zwp_pointer_gestures_v1" if state.pointer_gestures.is_none() => {
                    let gestures: ZwpPointerGesturesV1 =
                        registry.bind(name, version.min(3), qh, ());
                    state.pointer_gestures = Some(gestures);
                    state.bind_missing_pointer_gestures(qh);
                }
                _ => {}
            }
        }
    }
}

impl Dispatch<WlSeat, ()> for DispatcherState {
    fn event(
        state: &mut Self,
        seat: &WlSeat,
        event: wl_seat::Event,
        (): &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_seat::Event::Capabilities {
            capabilities: WEnum::Value(caps),
        } = event
        {
            let seat_id = seat.id().protocol_id();
            if caps.contains(wl_seat::Capability::Pointer) && !state.pointers.contains_key(&seat_id)
            {
                let ptr = seat.get_pointer(qh, ());
                state.pointers.insert(seat_id, ptr);
                state.bind_missing_pointer_gestures(qh);
            }
            if caps.contains(wl_seat::Capability::Touch) && !state.touches.contains_key(&seat_id) {
                let touch = seat.get_touch(qh, ());
                state.touches.insert(seat_id, touch);
            }
        }
    }
}

impl Dispatch<WlPointer, ()> for DispatcherState {
    fn event(
        state: &mut Self,
        ptr: &WlPointer,
        event: wl_pointer::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let ptr_id = ptr.id().protocol_id();
        match event {
            wl_pointer::Event::Enter { surface, .. } => {
                if surface.id().as_ptr() as usize == state.target_surface_addr {
                    state.pointer_on_target_surface.insert(ptr_id);
                    state.tablet.on_pointer_motion_or_button();
                } else {
                    state.pointer_on_target_surface.remove(&ptr_id);
                }
            }
            wl_pointer::Event::Leave { .. } => {
                state.pointer_on_target_surface.remove(&ptr_id);
            }
            wl_pointer::Event::Motion { .. } | wl_pointer::Event::Button { .. } => {
                if state.pointer_on_target_surface.contains(&ptr_id) {
                    state.tablet.on_pointer_motion_or_button();
                }
            }
            wl_pointer::Event::AxisSource {
                axis_source: WEnum::Value(src),
            } => match src {
                wl_pointer::AxisSource::Finger => {
                    state
                        .tablet
                        .on_pointer_device_hint(WaylandPointerKind::Touchpad);
                }
                wl_pointer::AxisSource::Continuous => {
                    state
                        .tablet
                        .on_pointer_device_hint(WaylandPointerKind::Trackpoint);
                }
                wl_pointer::AxisSource::Wheel | wl_pointer::AxisSource::WheelTilt => {
                    state
                        .tablet
                        .on_pointer_device_hint(WaylandPointerKind::Mouse);
                }
                _ => {}
            },
            _ => {}
        }
    }
}

impl Dispatch<WlTouch, ()> for DispatcherState {
    fn event(
        state: &mut Self,
        _: &WlTouch,
        event: wl_touch::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_touch::Event::Down { surface, .. } = event
            && surface.id().as_ptr() as usize == state.target_surface_addr
        {
            state
                .tablet
                .on_pointer_device_hint(WaylandPointerKind::Touch);
        }
    }
}

impl Dispatch<ZwpPointerGesturesV1, ()> for DispatcherState {
    fn event(
        _: &mut Self,
        _: &ZwpPointerGesturesV1,
        _: zwp_pointer_gestures_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwpPointerGestureSwipeV1, ()> for DispatcherState {
    fn event(
        state: &mut Self,
        _: &ZwpPointerGestureSwipeV1,
        event: zwp_pointer_gesture_swipe_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if matches!(event, zwp_pointer_gesture_swipe_v1::Event::Begin { .. }) {
            state
                .tablet
                .on_pointer_device_hint(WaylandPointerKind::Touchpad);
        }
    }
}

impl Dispatch<ZwpPointerGesturePinchV1, ()> for DispatcherState {
    fn event(
        state: &mut Self,
        _: &ZwpPointerGesturePinchV1,
        event: zwp_pointer_gesture_pinch_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if matches!(event, zwp_pointer_gesture_pinch_v1::Event::Begin { .. }) {
            state
                .tablet
                .on_pointer_device_hint(WaylandPointerKind::Touchpad);
        }
    }
}

impl Dispatch<ZwpPointerGestureHoldV1, ()> for DispatcherState {
    fn event(
        state: &mut Self,
        _: &ZwpPointerGestureHoldV1,
        event: zwp_pointer_gesture_hold_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if matches!(event, zwp_pointer_gesture_hold_v1::Event::Begin { .. }) {
            state
                .tablet
                .on_pointer_device_hint(WaylandPointerKind::Touchpad);
        }
    }
}

impl Dispatch<ZwpTabletManagerV2, ()> for DispatcherState {
    fn event(
        _: &mut Self,
        _: &ZwpTabletManagerV2,
        _: zwp_tablet_manager_v2::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwpTabletSeatV2, ()> for DispatcherState {
    fn event(
        state: &mut Self,
        _: &ZwpTabletSeatV2,
        event: zwp_tablet_seat_v2::Event,
        (): &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        match event {
            zwp_tablet_seat_v2::Event::TabletAdded { id } => {
                let proto_id = id.id().protocol_id();
                state.tablets.insert(proto_id, id);
                state.tablet.on_tablet_added(proto_id);
            }
            zwp_tablet_seat_v2::Event::ToolAdded { id } => {
                let proto_id = id.id().protocol_id();
                if let Some(manager) = state.cursor_shape_manager.as_ref() {
                    let device = manager.get_tablet_tool_v2(&id, qh, ());
                    state.cursor_shape_devices.insert(proto_id, device);
                }
                state.tools.insert(proto_id, id);
                state.tablet.on_tool_added(proto_id);
            }
            zwp_tablet_seat_v2::Event::PadAdded { id } => {
                let proto_id = id.id().protocol_id();
                state.pads.insert(proto_id, id);
            }
            _ => {}
        }
    }

    wayland_client::event_created_child!(DispatcherState, ZwpTabletSeatV2, [
        zwp_tablet_seat_v2::EVT_TABLET_ADDED_OPCODE => (ZwpTabletV2, ()),
        zwp_tablet_seat_v2::EVT_TOOL_ADDED_OPCODE => (ZwpTabletToolV2, ()),
        zwp_tablet_seat_v2::EVT_PAD_ADDED_OPCODE => (ZwpTabletPadV2, ()),
    ]);
}

impl Dispatch<ZwpTabletV2, ()> for DispatcherState {
    fn event(
        state: &mut Self,
        tablet: &ZwpTabletV2,
        event: zwp_tablet_v2::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let id = tablet.id().protocol_id();
        match event {
            zwp_tablet_v2::Event::Name { name } => {
                state.tablet.on_tablet_name(id, &name);
            }
            zwp_tablet_v2::Event::Bustype { bustype } => {
                state.tablet.on_tablet_bustype(id, parse_bus_type(bustype));
            }
            zwp_tablet_v2::Event::Done => {
                state.tablet.on_tablet_done(id);
                state
                    .tablet
                    .set_default_non_pen_pointer_kind(map_sysfs_default_pointer_kind(
                        crate::linux::default_non_pen_pointer_kind(),
                    ));
                state.pending_repaint = true;
            }
            zwp_tablet_v2::Event::Removed => {
                state.tablet.on_tablet_removed(id);
                if let Some(proxy) = state.tablets.remove(&id) {
                    proxy.destroy();
                } else {
                    tablet.destroy();
                }
                state.pending_repaint = true;
            }
            _ => {}
        }
    }
}

impl Dispatch<ZwpTabletToolV2, ()> for DispatcherState {
    fn event(
        state: &mut Self,
        tool: &ZwpTabletToolV2,
        event: zwp_tablet_tool_v2::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let id = tool.id().protocol_id();
        match event {
            zwp_tablet_tool_v2::Event::Type { tool_type } => {
                state.tablet.on_tool_type(id, parse_tool_type(tool_type));
            }
            zwp_tablet_tool_v2::Event::Capability { capability } => {
                if matches!(
                    capability,
                    WEnum::Value(zwp_tablet_tool_v2::Capability::Pressure)
                ) {
                    state.tablet.on_tool_has_pressure_capability(id);
                }
            }
            zwp_tablet_tool_v2::Event::ProximityIn {
                serial, surface, ..
            } => {
                let matches_window = surface.id().as_ptr() as usize == state.target_surface_addr;
                if state
                    .tablet
                    .on_tool_proximity_in(id, serial, matches_window)
                {
                    state.pending_repaint = true;
                }
            }
            zwp_tablet_tool_v2::Event::ProximityOut => {
                state.tablet.on_tool_proximity_out(id);
                state.last_applied_cursor = None;
            }
            zwp_tablet_tool_v2::Event::Down { .. } => {
                state.tablet.on_tool_down(id);
            }
            zwp_tablet_tool_v2::Event::Up => {
                state.tablet.on_tool_up(id);
            }
            zwp_tablet_tool_v2::Event::Motion { x, y } => {
                state.tablet.on_tool_motion(id, x, y);
            }
            zwp_tablet_tool_v2::Event::Pressure { pressure } => {
                state.tablet.on_tool_pressure(id, pressure);
            }
            zwp_tablet_tool_v2::Event::Tilt { tilt_x, tilt_y } => {
                state.tablet.on_tool_tilt(id, tilt_x, tilt_y);
            }
            zwp_tablet_tool_v2::Event::Rotation { degrees } => {
                state.tablet.on_tool_rotation(id, degrees);
            }
            zwp_tablet_tool_v2::Event::Button {
                button,
                state: button_state,
                ..
            } => {
                let pressed = matches!(
                    button_state,
                    WEnum::Value(zwp_tablet_tool_v2::ButtonState::Pressed)
                );
                state.tablet.on_tool_button(id, button, pressed);
            }
            zwp_tablet_tool_v2::Event::Frame { time } => {
                let outcome = state.tablet.on_tool_frame(id, time);
                if let Some(serial) = outcome.entered_proximity_serial {
                    state.apply_cursor_for_tool(id, serial);
                }
                if outcome.needs_repaint {
                    state.pending_repaint = true;
                }
            }
            zwp_tablet_tool_v2::Event::Removed => {
                if state.tablet.on_tool_removed(id) {
                    state.pending_repaint = true;
                }
                if let Some(dev) = state.cursor_shape_devices.remove(&id) {
                    dev.destroy();
                }
                if let Some(proxy) = state.tools.remove(&id) {
                    proxy.destroy();
                } else {
                    tool.destroy();
                }
                state.last_applied_cursor = None;
            }
            _ => {}
        }
    }
}

impl Dispatch<ZwpTabletPadV2, ()> for DispatcherState {
    fn event(
        state: &mut Self,
        pad: &ZwpTabletPadV2,
        event: zwp_tablet_pad_v2::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            zwp_tablet_pad_v2::Event::Group { pad_group } => {
                state.pad_groups.push(pad_group);
            }
            zwp_tablet_pad_v2::Event::Removed => {
                let id = pad.id().protocol_id();
                if let Some(proxy) = state.pads.remove(&id) {
                    proxy.destroy();
                } else {
                    pad.destroy();
                }
            }
            _ => {}
        }
    }

    wayland_client::event_created_child!(DispatcherState, ZwpTabletPadV2, [
        zwp_tablet_pad_v2::EVT_GROUP_OPCODE => (ZwpTabletPadGroupV2, ()),
    ]);
}

impl Dispatch<ZwpTabletPadGroupV2, ()> for DispatcherState {
    fn event(
        state: &mut Self,
        _: &ZwpTabletPadGroupV2,
        event: zwp_tablet_pad_group_v2::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            zwp_tablet_pad_group_v2::Event::Ring { ring } => state.pad_rings.push(ring),
            zwp_tablet_pad_group_v2::Event::Strip { strip } => state.pad_strips.push(strip),
            zwp_tablet_pad_group_v2::Event::Dial { dial } => state.pad_dials.push(dial),
            _ => {}
        }
    }

    wayland_client::event_created_child!(DispatcherState, ZwpTabletPadGroupV2, [
        zwp_tablet_pad_group_v2::EVT_RING_OPCODE => (ZwpTabletPadRingV2, ()),
        zwp_tablet_pad_group_v2::EVT_STRIP_OPCODE => (ZwpTabletPadStripV2, ()),
        zwp_tablet_pad_group_v2::EVT_DIAL_OPCODE => (ZwpTabletPadDialV2, ()),
    ]);
}

impl Dispatch<ZwpTabletPadRingV2, ()> for DispatcherState {
    fn event(
        _: &mut Self,
        _: &ZwpTabletPadRingV2,
        _: zwp_tablet_pad_ring_v2::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwpTabletPadStripV2, ()> for DispatcherState {
    fn event(
        _: &mut Self,
        _: &ZwpTabletPadStripV2,
        _: zwp_tablet_pad_strip_v2::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwpTabletPadDialV2, ()> for DispatcherState {
    fn event(
        _: &mut Self,
        _: &ZwpTabletPadDialV2,
        _: zwp_tablet_pad_dial_v2::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WpCursorShapeManagerV1, ()> for DispatcherState {
    fn event(
        _: &mut Self,
        _: &WpCursorShapeManagerV1,
        _: wp_cursor_shape_manager_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WpCursorShapeDeviceV1, ()> for DispatcherState {
    fn event(
        _: &mut Self,
        _: &WpCursorShapeDeviceV1,
        _: wp_cursor_shape_device_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

struct ActiveWaylandState {
    conn: Connection,
    event_queue: EventQueue<DispatcherState>,
    dispatcher: DispatcherState,
    dead: bool,
    logged_error: bool,
}

struct WatcherControl {
    shutdown: AtomicBool,
    wake_write: Mutex<Option<File>>,
    dispatch_sync: (Mutex<u64>, Condvar),
}

struct WaylandMonitorInner {
    active: Mutex<Option<ActiveWaylandState>>,
    watcher: Mutex<Option<JoinHandle<()>>>,
    control: Arc<WatcherControl>,
    repaint_waker: RepaintWaker,
}

/// Active Wayland `zwp_tablet_v2` listener handle tied to one application window.
pub struct Monitor {
    inner: Arc<WaylandMonitorInner>,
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

fn run_watcher_thread(
    conn: Connection,
    mut wake_read: File,
    control: Arc<WatcherControl>,
    repaint_waker: RepaintWaker,
) {
    while !control.shutdown.load(Ordering::Acquire) {
        let gen_before = control.dispatch_sync.0.lock().map_or(0, |guard| *guard);
        let Some(read_guard) = conn.prepare_read() else {
            repaint_waker();
            if let Ok(guard) = control.dispatch_sync.0.lock() {
                let _ =
                    control
                        .dispatch_sync
                        .1
                        .wait_timeout_while(guard, WATCHER_IDLE_WAIT, |cur| {
                            !control.shutdown.load(Ordering::Acquire) && *cur == gen_before
                        });
            }
            continue;
        };

        let wl_fd = read_guard.connection_fd();
        let wake_fd = wake_read.as_fd();
        let mut fds = [
            PollFd::new(&wl_fd, PollFlags::IN),
            PollFd::new(&wake_fd, PollFlags::IN),
        ];
        let poll_res = rustix::event::poll(&mut fds, None);
        if poll_res.is_err() {
            drop(read_guard);
            continue;
        }
        let wl_revents = fds[0].revents();
        let wake_revents = fds[1].revents();
        if wake_revents.intersects(PollFlags::IN | PollFlags::ERR | PollFlags::HUP) {
            drain_pipe_nonblocking(&mut wake_read);
        }
        if control.shutdown.load(Ordering::Acquire) {
            drop(read_guard);
            break;
        }
        if wl_revents.intersects(PollFlags::IN | PollFlags::ERR | PollFlags::HUP) {
            match read_guard.read_without_dispatch() {
                Ok(()) => {
                    repaint_waker();
                }
                Err(WaylandError::Io(err)) if err.kind() == ErrorKind::WouldBlock => {}
                Err(err) => {
                    log::warn!("Wayland tablet watcher stopped on read error: {err}");
                    repaint_waker();
                    break;
                }
            }
        } else {
            drop(read_guard);
        }
    }
}

impl Monitor {
    /// Installs a guest Wayland `zwp_tablet_v2` listener bound to `display` and `surface`.
    pub fn install(
        display: NonNull<c_void>,
        surface: NonNull<c_void>,
        repaint_waker: RepaintWaker,
    ) -> Result<Self, crate::Error> {
        // SAFETY: `display` is `winit`'s live `wl_display` handle for this window, and
        // `Monitor::shutdown` runs in `on_exit` before `winit` closes the display connection.
        let backend = unsafe { Backend::from_foreign_display(display.as_ptr().cast()) };
        let conn = Connection::from_backend(backend);
        let mut event_queue = conn.new_event_queue::<DispatcherState>();
        let qh = event_queue.handle();
        let mut dispatcher = DispatcherState::new(surface.as_ptr() as usize);
        let registry = conn.display().get_registry(&qh, ());
        dispatcher.registry = Some(registry);

        event_queue
            .roundtrip(&mut dispatcher)
            .map_err(|err| crate::Error::Platform(format!("Wayland tablet init failed: {err}")))?;

        if dispatcher.tablet_manager.is_none() {
            dispatcher.destroy_all_proxies();
            let _ = conn.flush();
            return Err(crate::Error::Unsupported(
                "compositor does not advertise zwp_tablet_manager_v2".to_string(),
            ));
        }

        // Collect initial `tablet_added` / `tool_added` / `name` / `bustype` / `done` bursts.
        event_queue.roundtrip(&mut dispatcher).map_err(|err| {
            dispatcher.destroy_all_proxies();
            let _ = conn.flush();
            crate::Error::Platform(format!("Wayland tablet discovery failed: {err}"))
        })?;
        let _ = conn.flush();

        let (wake_read_fd, wake_write_fd) =
            pipe::pipe_with(PipeFlags::CLOEXEC | PipeFlags::NONBLOCK).map_err(|err| {
                dispatcher.destroy_all_proxies();
                let _ = conn.flush();
                crate::Error::Platform(format!("Wayland tablet wake pipe failed: {err}"))
            })?;
        let wake_read = File::from(wake_read_fd);
        let wake_write = File::from(wake_write_fd);

        let control = Arc::new(WatcherControl {
            shutdown: AtomicBool::new(false),
            wake_write: Mutex::new(Some(wake_write)),
            dispatch_sync: (Mutex::new(0), Condvar::new()),
        });
        let watcher_conn = conn.clone();
        let watcher_control = Arc::clone(&control);
        let watcher_waker = Arc::clone(&repaint_waker);
        let watcher = std::thread::Builder::new()
            .name("papercraft-wayland-tablet".to_string())
            .spawn(move || {
                run_watcher_thread(watcher_conn, wake_read, watcher_control, watcher_waker);
            })
            .map_err(|err| {
                dispatcher.destroy_all_proxies();
                let _ = conn.flush();
                crate::Error::Platform(format!("Wayland tablet watcher spawn failed: {err}"))
            })?;

        Ok(Self {
            inner: Arc::new(WaylandMonitorInner {
                active: Mutex::new(Some(ActiveWaylandState {
                    conn,
                    event_queue,
                    dispatcher,
                    dead: false,
                    logged_error: false,
                })),
                watcher: Mutex::new(Some(watcher)),
                control,
                repaint_waker,
            }),
        })
    }

    /// Dispatches queued Wayland tablet events on the main UI thread.
    pub fn dispatch_pending(&self) {
        let should_wake = {
            let Ok(mut slot) = self.inner.active.lock() else {
                return;
            };
            let Some(active) = slot.as_mut() else {
                return;
            };
            if active.dead {
                return;
            }
            if let Err(err) = active.event_queue.dispatch_pending(&mut active.dispatcher) {
                if !active.logged_error {
                    log::warn!("Wayland tablet dispatch failed: {err}");
                    active.logged_error = true;
                }
                active.dead = true;
            } else {
                let _ = active.conn.flush();
            }
            std::mem::take(&mut active.dispatcher.pending_repaint)
        };
        if let Ok(mut generation) = self.inner.control.dispatch_sync.0.lock() {
            *generation = generation.wrapping_add(1);
            self.inner.control.dispatch_sync.1.notify_all();
        }
        if should_wake {
            (self.inner.repaint_waker)();
        }
    }

    /// Mirrors the current UI cursor shape onto the active `zwp_tablet_tool_v2`.
    pub fn sync_cursor(&self, shape: WaylandCursorShape) {
        let Ok(mut slot) = self.inner.active.lock() else {
            return;
        };
        let Some(active) = slot.as_mut() else {
            return;
        };
        if active.dead {
            return;
        }
        active.dispatcher.desired_cursor = shape;
        if active.dispatcher.sync_active_cursor() {
            let _ = active.conn.flush();
        }
    }

    /// Cancels any active stylus contact and clears proximity/button latches on focus loss.
    pub fn on_window_focus_lost(&self) {
        let Ok(mut slot) = self.inner.active.lock() else {
            return;
        };
        if let Some(active) = slot.as_mut() {
            active.dispatcher.tablet.on_window_focus_lost();
            active.dispatcher.last_applied_cursor = None;
        }
    }

    /// Stops the watcher thread and destroys all Wayland guest proxies idempotently.
    pub fn shutdown(&self) {
        self.inner.control.shutdown.store(true, Ordering::Release);
        if let Ok(mut pipe_slot) = self.inner.control.wake_write.lock()
            && let Some(mut writer) = pipe_slot.take()
        {
            let _ = writer.write_all(&[1u8]);
        }
        if let Ok(mut generation) = self.inner.control.dispatch_sync.0.lock() {
            *generation = generation.wrapping_add(1);
            self.inner.control.dispatch_sync.1.notify_all();
        }
        let handle = self
            .inner
            .watcher
            .lock()
            .ok()
            .and_then(|mut guard| guard.take());
        if let Some(join) = handle {
            let _ = join.join();
        }
        let old = self
            .inner
            .active
            .lock()
            .ok()
            .and_then(|mut guard| guard.take());
        if let Some(mut active) = old {
            active.dispatcher.destroy_all_proxies();
            let _ = active.conn.flush();
        }
    }

    pub fn drain_samples(&self) -> Vec<Sample> {
        self.with_tablet_mut(WaylandTabletState::drain_samples)
            .unwrap_or_default()
    }

    pub fn drain_events(&self) -> Vec<WaylandPenEvent> {
        self.with_tablet_mut(WaylandTabletState::drain_events)
            .unwrap_or_default()
    }

    #[must_use]
    pub fn pen_in_proximity(&self) -> bool {
        self.with_tablet(WaylandTabletState::pen_in_proximity)
            .unwrap_or(false)
    }

    #[must_use]
    pub fn pen_in_contact(&self) -> bool {
        self.with_tablet(WaylandTabletState::pen_in_contact)
            .unwrap_or(false)
    }

    #[must_use]
    pub fn pointer_device_kind(&self) -> WaylandPointerKind {
        self.with_tablet(WaylandTabletState::pointer_device_kind)
            .unwrap_or(WaylandPointerKind::Unknown)
    }

    #[must_use]
    pub fn pen_end(&self) -> Option<bool> {
        self.with_tablet(WaylandTabletState::pen_end).flatten()
    }

    #[must_use]
    pub fn is_barrel_button_down(&self) -> bool {
        self.with_tablet(WaylandTabletState::is_barrel_button_down)
            .unwrap_or(false)
    }

    #[must_use]
    pub fn is_secondary_barrel_button_down(&self) -> bool {
        self.with_tablet(WaylandTabletState::is_secondary_barrel_button_down)
            .unwrap_or(false)
    }

    #[must_use]
    pub fn priority_button(&self) -> Option<StylusButtonId> {
        self.with_tablet(WaylandTabletState::priority_button)
            .flatten()
    }

    pub fn take_had_contact_in_frame(&self) -> bool {
        self.with_tablet_mut(WaylandTabletState::take_had_contact_in_frame)
            .unwrap_or(false)
    }

    pub fn take_barrel_press_count(&self) -> u32 {
        self.with_tablet_mut(WaylandTabletState::take_barrel_press_count)
            .unwrap_or(0)
    }

    pub fn take_secondary_barrel_press_count(&self) -> u32 {
        self.with_tablet_mut(WaylandTabletState::take_secondary_barrel_press_count)
            .unwrap_or(0)
    }

    pub fn take_pen_devices_dirty(&self) -> bool {
        self.with_tablet_mut(WaylandTabletState::take_pen_devices_dirty)
            .unwrap_or(false)
    }

    #[must_use]
    pub fn connected_pen_devices(&self) -> Vec<ConnectedPenDevice> {
        self.with_tablet(WaylandTabletState::connected_pen_devices)
            .unwrap_or_default()
    }

    fn with_tablet<R>(&self, f: impl FnOnce(&WaylandTabletState) -> R) -> Option<R> {
        let slot = self.inner.active.lock().ok()?;
        let active = slot.as_ref()?;
        Some(f(&active.dispatcher.tablet))
    }

    fn with_tablet_mut<R>(&self, f: impl FnOnce(&mut WaylandTabletState) -> R) -> Option<R> {
        let mut slot = self.inner.active.lock().ok()?;
        let active = slot.as_mut()?;
        Some(f(&mut active.dispatcher.tablet))
    }
}

impl Drop for Monitor {
    fn drop(&mut self) {
        self.shutdown();
    }
}

//! W3C Pointer Events and Touch Events DOM bridge delegating state logic to `web_stylus_core`.

use std::sync::{Arc, Mutex, PoisonError};

use papercraft_ui_egui::stylus::{
    PenContactEvent, PenSample, PlatformStylusPointEvent, PlatformTouchTransition,
    PointerDeviceKind,
};
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;

use super::web_files::SharedEguiCtx;
use super::web_stylus_core::{
    WebPointerDispatch, WebPointerEventInput, WebPointerPhase, WebPointerSampleInput,
    WebStylusCore, WebTouchContactInput, WebTouchPhase,
};

fn passive_capture_options() -> web_sys::AddEventListenerOptions {
    let opts = web_sys::AddEventListenerOptions::new();
    opts.set_capture(true);
    opts.set_passive(true);
    opts
}

fn active_capture_options() -> web_sys::AddEventListenerOptions {
    let opts = web_sys::AddEventListenerOptions::new();
    opts.set_capture(true);
    opts.set_passive(false);
    opts
}

fn browser_supports_touch_events() -> bool {
    web_sys::window().is_some_and(|w| {
        js_sys::Reflect::has(w.as_ref(), &wasm_bindgen::JsValue::from_str("ontouchstart"))
            .unwrap_or(false)
    })
}

fn window_dpr() -> f64 {
    web_sys::window().map_or(1.0, |w| w.device_pixel_ratio())
}

#[derive(Default)]
struct WebStylusShared {
    core: WebStylusCore,
    last_pen_wall_ms: Option<f64>,
}

impl WebStylusShared {
    fn new(touch_events_supported: bool) -> Self {
        Self {
            core: WebStylusCore::new(touch_events_supported),
            last_pen_wall_ms: None,
        }
    }

    fn sync_wall_time(&mut self) {
        if self.core.pen_in_proximity() {
            self.last_pen_wall_ms = Some(js_sys::Date::now());
        } else {
            self.last_pen_wall_ms = None;
        }
    }

    fn expire_stale_hover_now(&mut self) {
        if !self.core.pen_in_proximity() {
            self.last_pen_wall_ms = None;
            return;
        }
        let elapsed_ms = self
            .last_pen_wall_ms
            .map_or(f64::INFINITY, |t| js_sys::Date::now() - t);
        if self.core.expire_stale_hover_elapsed(elapsed_ms) {
            self.last_pen_wall_ms = None;
        }
    }
}

/// Shared handle to browser `PointerEvent` and `TouchEvent` stylus state consumed by `PlatformHooks`.
#[derive(Clone, Default)]
pub struct WebStylusHandle {
    state: Arc<Mutex<WebStylusShared>>,
}

impl WebStylusHandle {
    /// Installs capture-phase `pointer*`/`touch*`, `gesture*`, `blur`, and `contextmenu` DOM listeners.
    pub fn install(canvas: &web_sys::HtmlCanvasElement, ctx_slot: SharedEguiCtx) -> Self {
        let handle = Self {
            state: Arc::new(Mutex::new(WebStylusShared::new(
                browser_supports_touch_events(),
            ))),
        };
        for (name, phase) in [
            ("pointerenter", WebPointerPhase::Enter),
            ("pointerdown", WebPointerPhase::Down),
            ("pointermove", WebPointerPhase::Move),
            ("pointerup", WebPointerPhase::Up),
            ("pointercancel", WebPointerPhase::Cancel),
            ("pointerleave", WebPointerPhase::Leave),
        ] {
            handle.attach_pointer_listener(canvas, name, phase, &ctx_slot);
        }
        for (name, phase) in [
            ("touchstart", WebTouchPhase::Start),
            ("touchmove", WebTouchPhase::Move),
        ] {
            handle.attach_touch_listener(canvas, name, phase, &ctx_slot);
        }
        attach_safari_gesture_guard(canvas);
        handle.attach_contextmenu_listener(canvas);

        if let Some(window) = web_sys::window() {
            handle.attach_window_release_listener(
                &window,
                canvas,
                "pointerup",
                WebPointerPhase::Up,
                &ctx_slot,
            );
            handle.attach_window_release_listener(
                &window,
                canvas,
                "pointercancel",
                WebPointerPhase::Cancel,
                &ctx_slot,
            );
            handle.attach_window_touch_listener(&window, "touchend", WebTouchPhase::End, &ctx_slot);
            handle.attach_window_touch_listener(
                &window,
                "touchcancel",
                WebTouchPhase::Cancel,
                &ctx_slot,
            );
            handle.attach_window_blur_listener(&window);
            handle.attach_window_viewport_listener(&window, "resize");
            handle.attach_window_viewport_listener(&window, "scroll");
        }
        handle
    }

    pub fn drain_samples(&self) -> Vec<PenSample> {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .core
            .drain_samples()
    }

    pub fn drain_contact_events(&self) -> Vec<PenContactEvent> {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .core
            .drain_contact_events()
    }

    pub fn drain_touch_transitions(&self) -> Vec<PlatformTouchTransition> {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .core
            .drain_touch_transitions()
    }

    pub fn drain_point_events(&self) -> Vec<PlatformStylusPointEvent> {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .core
            .drain_point_events()
    }

    pub fn pen_pointer_id(&self) -> Option<u64> {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .core
            .pen_pointer_id()
    }

    pub fn pen_in_proximity(&self) -> bool {
        let mut g = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        g.expire_stale_hover_now();
        g.core.pen_in_proximity()
    }

    pub fn pen_in_contact(&self) -> bool {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .core
            .pen_in_contact()
    }

    pub fn pointer_device_kind(&self) -> PointerDeviceKind {
        let mut g = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        g.expire_stale_hover_now();
        g.core.pointer_device_kind()
    }

    pub fn pen_end(&self) -> Option<bool> {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .core
            .pen_end()
    }

    pub fn barrel_down(&self) -> bool {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .core
            .barrel_down()
    }

    pub fn secondary_barrel_down(&self) -> bool {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .core
            .secondary_barrel_down()
    }

    pub fn priority_button(&self) -> Option<papercraft_tablet::input::StylusButtonId> {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .core
            .priority_button()
    }

    pub fn take_had_contact_in_frame(&self) -> bool {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .core
            .take_had_contact_in_frame()
    }

    pub fn take_barrel_press_count(&self) -> u32 {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .core
            .take_barrel_press_count()
    }

    pub fn take_secondary_barrel_press_count(&self) -> u32 {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .core
            .take_secondary_barrel_press_count()
    }

    fn attach_pointer_listener(
        &self,
        canvas: &web_sys::HtmlCanvasElement,
        event_name: &str,
        phase: WebPointerPhase,
        ctx_slot: &SharedEguiCtx,
    ) {
        let state = Arc::clone(&self.state);
        let canvas_ref = canvas.clone();
        let ctx_ref = Arc::clone(ctx_slot);
        let cb = Closure::<dyn FnMut(web_sys::PointerEvent)>::wrap(Box::new(
            move |ev: web_sys::PointerEvent| {
                if phase == WebPointerPhase::Down && ev.pointer_type() == "touch" {
                    ensure_canvas_focus_on_touch(&canvas_ref);
                }
                let dispatch = handle_pointer_dom_event(&state, &canvas_ref, &ev, phase);
                if dispatch.stop_propagation {
                    ev.stop_propagation();
                }
                if dispatch.needs_repaint {
                    request_repaint(&ctx_ref);
                }
            },
        ));
        let _ = canvas.add_event_listener_with_callback_and_add_event_listener_options(
            event_name,
            cb.as_ref().unchecked_ref(),
            &passive_capture_options(),
        );
        cb.forget();
    }

    fn attach_touch_listener(
        &self,
        canvas: &web_sys::HtmlCanvasElement,
        event_name: &str,
        phase: WebTouchPhase,
        ctx_slot: &SharedEguiCtx,
    ) {
        let state = Arc::clone(&self.state);
        let canvas_ref = canvas.clone();
        let ctx_ref = Arc::clone(ctx_slot);
        let cb = Closure::<dyn FnMut(web_sys::TouchEvent)>::wrap(Box::new(
            move |ev: web_sys::TouchEvent| {
                if phase == WebTouchPhase::Start {
                    ensure_canvas_focus_on_touch(&canvas_ref);
                }
                if handle_touch_dom_event(&state, &ev, phase) {
                    request_repaint(&ctx_ref);
                }
            },
        ));
        let _ = canvas.add_event_listener_with_callback_and_add_event_listener_options(
            event_name,
            cb.as_ref().unchecked_ref(),
            &passive_capture_options(),
        );
        cb.forget();
    }

    fn attach_window_release_listener(
        &self,
        window: &web_sys::Window,
        canvas: &web_sys::HtmlCanvasElement,
        event_name: &str,
        phase: WebPointerPhase,
        ctx_slot: &SharedEguiCtx,
    ) {
        let state = Arc::clone(&self.state);
        let canvas_ref = canvas.clone();
        let ctx_ref = Arc::clone(ctx_slot);
        let cb = Closure::<dyn FnMut(web_sys::PointerEvent)>::wrap(Box::new(
            move |ev: web_sys::PointerEvent| {
                let dispatch = handle_window_release_dom_event(&state, &canvas_ref, &ev, phase);
                if dispatch.stop_propagation {
                    ev.stop_propagation();
                }
                if dispatch.needs_repaint {
                    request_repaint(&ctx_ref);
                }
            },
        ));
        let _ = window.add_event_listener_with_callback_and_add_event_listener_options(
            event_name,
            cb.as_ref().unchecked_ref(),
            &passive_capture_options(),
        );
        cb.forget();
    }

    fn attach_window_touch_listener(
        &self,
        window: &web_sys::Window,
        event_name: &str,
        phase: WebTouchPhase,
        ctx_slot: &SharedEguiCtx,
    ) {
        let state = Arc::clone(&self.state);
        let ctx_ref = Arc::clone(ctx_slot);
        let cb = Closure::<dyn FnMut(web_sys::TouchEvent)>::wrap(Box::new(
            move |ev: web_sys::TouchEvent| {
                if handle_touch_dom_event(&state, &ev, phase) {
                    request_repaint(&ctx_ref);
                }
            },
        ));
        let _ = window.add_event_listener_with_callback_and_add_event_listener_options(
            event_name,
            cb.as_ref().unchecked_ref(),
            &passive_capture_options(),
        );
        cb.forget();
    }

    fn attach_window_blur_listener(&self, window: &web_sys::Window) {
        let state = Arc::clone(&self.state);
        let cb = Closure::<dyn FnMut(web_sys::Event)>::wrap(Box::new(move |_: web_sys::Event| {
            let mut g = state.lock().unwrap_or_else(PoisonError::into_inner);
            g.core.handle_window_blur();
            g.last_pen_wall_ms = None;
        }));
        let _ = window.add_event_listener_with_callback_and_add_event_listener_options(
            "blur",
            cb.as_ref().unchecked_ref(),
            &passive_capture_options(),
        );
        cb.forget();
    }

    fn attach_window_viewport_listener(&self, window: &web_sys::Window, event_name: &str) {
        let state = Arc::clone(&self.state);
        let cb = Closure::<dyn FnMut(web_sys::Event)>::wrap(Box::new(move |_: web_sys::Event| {
            state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .core
                .invalidate_canvas_origin();
        }));
        let _ = window.add_event_listener_with_callback_and_add_event_listener_options(
            event_name,
            cb.as_ref().unchecked_ref(),
            &passive_capture_options(),
        );
        cb.forget();
    }

    fn attach_contextmenu_listener(&self, canvas: &web_sys::HtmlCanvasElement) {
        let state = Arc::clone(&self.state);
        let cb = Closure::<dyn FnMut(web_sys::MouseEvent)>::wrap(Box::new(
            move |ev: web_sys::MouseEvent| {
                let g = state.lock().unwrap_or_else(PoisonError::into_inner);
                if g.core.should_suppress_contextmenu(ev.time_stamp()) {
                    ev.prevent_default();
                }
            },
        ));
        let _ = canvas.add_event_listener_with_callback("contextmenu", cb.as_ref().unchecked_ref());
        cb.forget();
    }
}

fn attach_safari_gesture_guard(canvas: &web_sys::HtmlCanvasElement) {
    let opts = active_capture_options();
    for event_name in ["gesturestart", "gesturechange"] {
        let cb = Closure::<dyn FnMut(web_sys::Event)>::wrap(Box::new(move |ev: web_sys::Event| {
            if ev.cancelable() {
                ev.prevent_default();
            }
        }));
        let _ = canvas.add_event_listener_with_callback_and_add_event_listener_options(
            event_name,
            cb.as_ref().unchecked_ref(),
            &opts,
        );
        cb.forget();
    }
}

fn is_editable_active_element(el: &web_sys::Element) -> bool {
    let tag = el.tag_name();
    if tag.eq_ignore_ascii_case("INPUT")
        || tag.eq_ignore_ascii_case("TEXTAREA")
        || tag.eq_ignore_ascii_case("SELECT")
    {
        return true;
    }
    el.dyn_ref::<web_sys::HtmlElement>()
        .is_some_and(|html_el| html_el.is_content_editable())
}

fn ensure_canvas_focus_on_touch(canvas: &web_sys::HtmlCanvasElement) {
    let Some(doc) = web_sys::window().and_then(|w| w.document()) else {
        return;
    };
    if let Some(active) = doc.active_element() {
        let canvas_el: &web_sys::Element = canvas.as_ref();
        if active == *canvas_el || is_editable_active_element(&active) {
            return;
        }
    }
    let opts = web_sys::FocusOptions::new();
    opts.set_prevent_scroll(true);
    let _ = canvas.focus_with_options(&opts);
}

fn request_repaint(ctx_slot: &SharedEguiCtx) {
    if let Ok(guard) = ctx_slot.lock()
        && let Some(egui_ctx) = guard.as_ref()
    {
        egui_ctx.request_repaint();
    }
}

fn event_modifiers(ev: &web_sys::PointerEvent) -> egui::Modifiers {
    egui::Modifiers {
        alt: ev.alt_key(),
        ctrl: ev.ctrl_key(),
        shift: ev.shift_key(),
        mac_cmd: ev.meta_key(),
        command: ev.ctrl_key() || ev.meta_key(),
    }
}

fn pointer_event_is_inside_canvas(
    canvas: &web_sys::HtmlCanvasElement,
    ev: &web_sys::PointerEvent,
) -> bool {
    let rect = canvas.get_bounding_client_rect();
    let x = f64::from(ev.client_x());
    let y = f64::from(ev.client_y());
    let left = rect.left();
    let top = rect.top();
    let right = rect.right();
    let bottom = rect.bottom();
    x.is_finite()
        && y.is_finite()
        && left.is_finite()
        && top.is_finite()
        && right.is_finite()
        && bottom.is_finite()
        && x >= left
        && x < right
        && y >= top
        && y < bottom
}

fn sample_from_pointer_event(ev: &web_sys::PointerEvent) -> WebPointerSampleInput {
    WebPointerSampleInput {
        button: ev.button(),
        buttons: ev.buttons(),
        pressure: ev.pressure(),
        tilt_x: ev.tilt_x() as f32,
        tilt_y: ev.tilt_y() as f32,
        twist: ev.twist() as f32,
        time_ms: ev.time_stamp(),
    }
}

fn coalesced_pointer_samples(ev: &web_sys::PointerEvent) -> Vec<WebPointerSampleInput> {
    let Ok(val) = js_sys::Reflect::get(
        ev.as_ref(),
        &wasm_bindgen::JsValue::from_str("getCoalescedEvents"),
    ) else {
        return Vec::new();
    };
    let Ok(func) = val.dyn_into::<js_sys::Function>() else {
        return Vec::new();
    };
    let Ok(arr_val) = func.call0(ev.as_ref()) else {
        return Vec::new();
    };
    let arr = js_sys::Array::from(&arr_val);
    let count = arr.length().min(64);
    let mut out = Vec::with_capacity(count as usize);
    for idx in 0..count {
        if let Ok(sub_ev) = arr.get(idx).dyn_into::<web_sys::PointerEvent>() {
            out.push(sample_from_pointer_event(&sub_ev));
        }
    }
    out
}

fn touch_type_string(touch: &web_sys::Touch) -> Option<String> {
    js_sys::Reflect::get(
        touch.as_ref(),
        &wasm_bindgen::JsValue::from_str("touchType"),
    )
    .ok()
    .and_then(|v| v.as_string())
}

fn handle_touch_dom_event(
    state: &Arc<Mutex<WebStylusShared>>,
    ev: &web_sys::TouchEvent,
    phase: WebTouchPhase,
) -> bool {
    let changed = ev.changed_touches();
    let count = changed.length().min(64);
    let mut owned = Vec::with_capacity(count as usize);
    for idx in 0..count {
        if let Some(touch) = changed.item(idx) {
            owned.push((
                touch.identifier(),
                touch_type_string(&touch),
                f64::from(touch.client_x()),
                f64::from(touch.client_y()),
            ));
        }
    }
    let inputs: Vec<WebTouchContactInput<'_>> = owned
        .iter()
        .map(
            |(identifier, touch_type, client_x, client_y)| WebTouchContactInput {
                identifier: *identifier,
                touch_type: touch_type.as_deref(),
                client_x: *client_x,
                client_y: *client_y,
            },
        )
        .collect();
    let mut g = state.lock().unwrap_or_else(PoisonError::into_inner);
    let needs_repaint = g.core.handle_touch_batch(
        &inputs,
        ev.touches().length() as usize,
        phase,
        ev.time_stamp(),
    );
    g.sync_wall_time();
    needs_repaint
}

fn handle_pointer_dom_event(
    state: &Arc<Mutex<WebStylusShared>>,
    canvas: &web_sys::HtmlCanvasElement,
    ev: &web_sys::PointerEvent,
    phase: WebPointerPhase,
) -> WebPointerDispatch {
    let pointer_type = ev.pointer_type();
    let inside_canvas = if pointer_type == "pen" && phase == WebPointerPhase::Leave {
        pointer_event_is_inside_canvas(canvas, ev)
    } else {
        false
    };
    let coalesced = if pointer_type == "pen" && phase == WebPointerPhase::Move {
        coalesced_pointer_samples(ev)
    } else {
        Vec::new()
    };
    let mut g = state.lock().unwrap_or_else(PoisonError::into_inner);
    let needs_origin =
        pointer_type == "pen" || (pointer_type == "touch" && !g.core.touch_events_supported());
    if needs_origin
        && (matches!(phase, WebPointerPhase::Enter | WebPointerPhase::Down)
            || !g.core.has_cached_canvas_origin())
    {
        let rect = canvas.get_bounding_client_rect();
        g.core.set_canvas_origin(rect.left(), rect.top());
        g.core.set_device_pixel_ratio(window_dpr());
    }
    let input = WebPointerEventInput {
        pointer_type: &pointer_type,
        pointer_id: ev.pointer_id(),
        is_primary: ev.is_primary(),
        phase,
        client_x: f64::from(ev.client_x()),
        client_y: f64::from(ev.client_y()),
        inside_canvas,
        modifiers: event_modifiers(ev),
        sample: sample_from_pointer_event(ev),
        coalesced,
    };
    let dispatch = g.core.handle_pointer_event_with_dispatch(&input);
    g.sync_wall_time();
    dispatch
}

fn handle_window_release_dom_event(
    state: &Arc<Mutex<WebStylusShared>>,
    canvas: &web_sys::HtmlCanvasElement,
    ev: &web_sys::PointerEvent,
    phase: WebPointerPhase,
) -> WebPointerDispatch {
    let pointer_type = ev.pointer_type();
    let mut g = state.lock().unwrap_or_else(PoisonError::into_inner);
    let needs_origin =
        pointer_type == "pen" || (pointer_type == "touch" && !g.core.touch_events_supported());
    if needs_origin && !g.core.has_cached_canvas_origin() {
        let rect = canvas.get_bounding_client_rect();
        g.core.set_canvas_origin(rect.left(), rect.top());
        g.core.set_device_pixel_ratio(window_dpr());
    }
    let input = WebPointerEventInput {
        pointer_type: &pointer_type,
        pointer_id: ev.pointer_id(),
        is_primary: ev.is_primary(),
        phase,
        client_x: f64::from(ev.client_x()),
        client_y: f64::from(ev.client_y()),
        inside_canvas: false,
        modifiers: event_modifiers(ev),
        sample: sample_from_pointer_event(ev),
        coalesced: Vec::new(),
    };
    let dispatch = g.core.handle_window_release_with_dispatch(&input);
    g.sync_wall_time();
    dispatch
}

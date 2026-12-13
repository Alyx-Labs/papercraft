use wasm_bindgen::JsCast;
use wasm_bindgen::JsValue;
use wasm_bindgen::closure::Closure;
use wasm_bindgen_futures::{JsFuture, spawn_local};

use crate::web_files::SharedEguiCtx;

fn document() -> Option<web_sys::Document> {
    web_sys::window().and_then(|win| win.document())
}

fn request_repaint(ctx_slot: &SharedEguiCtx) {
    if let Ok(guard) = ctx_slot.lock()
        && let Some(ctx) = guard.as_ref()
    {
        ctx.request_repaint();
    }
}

fn has_callable_method(target: &JsValue, name: &str) -> bool {
    js_sys::Reflect::get(target, &JsValue::from_str(name))
        .ok()
        .is_some_and(|val| val.is_instance_of::<js_sys::Function>())
}

fn fullscreen_target(doc: &web_sys::Document) -> Option<web_sys::Element> {
    doc.document_element()
        .or_else(|| doc.body().map(Into::into))
}

/// Returns `true` when the browser allows entering DOM fullscreen for this page.
pub fn is_fullscreen_supported() -> bool {
    let Some(doc) = document() else {
        return false;
    };
    let webkit_enabled = js_sys::Reflect::get(&doc, &JsValue::from_str("webkitFullscreenEnabled"))
        .ok()
        .and_then(|val| val.as_bool())
        == Some(true);
    if !doc.fullscreen_enabled() && !webkit_enabled {
        return false;
    }
    let Some(target) = fullscreen_target(&doc) else {
        return false;
    };
    has_callable_method(&target, "requestFullscreen")
        || has_callable_method(&target, "webkitRequestFullscreen")
}

/// Returns `true` when the document is currently in DOM fullscreen mode.
pub fn is_fullscreen() -> bool {
    let Some(doc) = document() else {
        return false;
    };
    if doc.fullscreen_element().is_some() {
        return true;
    }
    if js_sys::Reflect::get(&doc, &JsValue::from_str("webkitFullscreenElement"))
        .ok()
        .is_some_and(|val| !val.is_null() && !val.is_undefined())
    {
        return true;
    }
    js_sys::Reflect::get(&doc, &JsValue::from_str("webkitIsFullScreen"))
        .ok()
        .and_then(|val| val.as_bool())
        == Some(true)
}

fn invoke_fullscreen_method(target: &JsValue, method: &str, ctx_slot: &SharedEguiCtx) -> bool {
    let Ok(val) = js_sys::Reflect::get(target, &JsValue::from_str(method)) else {
        return false;
    };
    let Ok(func) = val.dyn_into::<js_sys::Function>() else {
        return false;
    };
    let Ok(ret) = func.call0(target) else {
        return false;
    };
    if let Ok(promise) = ret.dyn_into::<js_sys::Promise>() {
        let repaint_ctx = std::sync::Arc::clone(ctx_slot);
        spawn_local(async move {
            let _ = JsFuture::from(promise).await;
            request_repaint(&repaint_ctx);
        });
    } else {
        request_repaint(ctx_slot);
    }
    true
}

/// Requests entering or exiting DOM fullscreen on the root document element.
pub fn set_fullscreen(enabled: bool, ctx_slot: &SharedEguiCtx) {
    let Some(doc) = document() else {
        return;
    };
    if enabled {
        if is_fullscreen() {
            return;
        }
        let Some(target) = fullscreen_target(&doc) else {
            return;
        };
        if !invoke_fullscreen_method(&target, "requestFullscreen", ctx_slot) {
            let _ = invoke_fullscreen_method(&target, "webkitRequestFullscreen", ctx_slot);
        }
    } else {
        if !is_fullscreen() {
            return;
        }
        if !invoke_fullscreen_method(&doc, "exitFullscreen", ctx_slot) {
            let _ = invoke_fullscreen_method(&doc, "webkitExitFullscreen", ctx_slot);
        }
    }
}

/// Installs document fullscreen change/error listeners so browser transitions (like Esc)
/// immediately refresh the UI toggle state.
pub fn install_fullscreen_listeners(ctx_slot: SharedEguiCtx) {
    let Some(doc) = document() else {
        return;
    };
    let target: &web_sys::EventTarget = doc.as_ref();
    for event_name in [
        "fullscreenchange",
        "webkitfullscreenchange",
        "fullscreenerror",
    ] {
        let ctx_ref = std::sync::Arc::clone(&ctx_slot);
        let cb = Closure::<dyn FnMut(web_sys::Event)>::new(move |_: web_sys::Event| {
            request_repaint(&ctx_ref);
        });
        let _ = target.add_event_listener_with_callback(event_name, cb.as_ref().unchecked_ref());
        cb.forget();
    }
}

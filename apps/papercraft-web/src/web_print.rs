use std::cell::Cell;
use std::rc::Rc;

use papercraft_ui_egui::{AsyncFileEvent, PreparedPrintPage};
use wasm_bindgen::JsCast;
use wasm_bindgen::JsValue;
use wasm_bindgen::closure::Closure;
use wasm_bindgen_futures::{JsFuture, spawn_local};

use crate::web_files::{SharedEguiCtx, SharedFileEvents, push_file_event};

const PRINT_ROOT_ID: &str = "papercraft-print-root";

fn sanitize_browser_print_title(raw: &str) -> String {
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
    let trimmed = out.trim();
    if trimmed.is_empty() {
        "PaperCraft Notebook".to_string()
    } else {
        trimmed.to_string()
    }
}

/// Prevents the browser's built-in Ctrl+P / Cmd+P raw-canvas print dialog so PaperCraft's
/// Print modal handles page selection and high-resolution print sheets cleanly.
pub fn install_print_shortcut_guard() {
    let Some(window) = web_sys::window() else {
        return;
    };
    let target: &web_sys::EventTarget = window.as_ref();
    let opts = web_sys::AddEventListenerOptions::new();
    opts.set_capture(true);
    opts.set_passive(false);

    let closure =
        Closure::<dyn FnMut(web_sys::KeyboardEvent)>::new(move |event: web_sys::KeyboardEvent| {
            let has_cmd = event.ctrl_key() || event.meta_key();
            if has_cmd && !event.alt_key() && event.key().eq_ignore_ascii_case("p") {
                event.prevent_default();
            }
        });
    let _ = target.add_event_listener_with_callback_and_add_event_listener_options(
        "keydown",
        closure.as_ref().unchecked_ref(),
        &opts,
    );
    closure.forget();
}

fn create_png_object_url(bytes: &[u8]) -> Result<String, String> {
    let uint8 = js_sys::Uint8Array::from(bytes);
    let parts = js_sys::Array::new();
    parts.push(&uint8);
    let props = web_sys::BlobPropertyBag::new();
    props.set_type("image/png");
    let blob = web_sys::Blob::new_with_u8_array_sequence_and_options(&parts, &props)
        .map_err(|e| format_js_error("failed creating print image blob", &e))?;
    web_sys::Url::create_object_url_with_blob(&blob)
        .map_err(|e| format_js_error("failed creating print image URL", &e))
}

fn format_js_error(prefix: &str, err: &JsValue) -> String {
    let detail = err
        .as_string()
        .or_else(|| {
            js_sys::Reflect::get(err, &JsValue::from_str("message"))
                .ok()
                .and_then(|v| v.as_string())
        })
        .unwrap_or_else(|| "browser print operation failed".to_string());
    format!("{prefix}: {detail}")
}

fn revoke_urls(urls: &[String]) {
    for url in urls {
        let _ = web_sys::Url::revoke_object_url(url);
    }
}

fn cleanup_print_dom(
    root: &web_sys::Element,
    urls: &[String],
    document: &web_sys::Document,
    prev_title: &str,
) {
    root.remove();
    revoke_urls(urls);
    document.set_title(prev_title);
}

fn build_print_page_section(
    document: &web_sys::Document,
    idx: usize,
    page: &PreparedPrintPage,
) -> Result<(web_sys::Element, String, web_sys::HtmlImageElement), String> {
    let url = create_png_object_url(&page.png_bytes)?;
    let section = match document.create_element("section") {
        Ok(el) => el,
        Err(err) => {
            let _ = web_sys::Url::revoke_object_url(&url);
            return Err(format_js_error("failed creating print section", &err));
        }
    };
    let orientation_cls = if page.width > page.height {
        "papercraft-print-page landscape"
    } else {
        "papercraft-print-page portrait"
    };
    section.set_class_name(orientation_cls);

    let img_el = match document.create_element("img") {
        Ok(el) => el,
        Err(err) => {
            let _ = web_sys::Url::revoke_object_url(&url);
            return Err(format_js_error("failed creating print image", &err));
        }
    };
    let Ok(img) = img_el.dyn_into::<web_sys::HtmlImageElement>() else {
        let _ = web_sys::Url::revoke_object_url(&url);
        return Err("print element is not an HtmlImageElement".to_string());
    };
    img.set_src(&url);
    img.set_alt(&format!("Page {}", idx + 1));

    let _ = section.append_child(&img);
    Ok((section, url, img))
}

fn build_print_dom(
    document: &web_sys::Document,
    pages: &[PreparedPrintPage],
) -> Result<
    (
        web_sys::Element,
        Vec<String>,
        Vec<web_sys::HtmlImageElement>,
    ),
    String,
> {
    let root = document
        .create_element("div")
        .map_err(|e| format_js_error("failed creating print root", &e))?;
    root.set_id(PRINT_ROOT_ID);

    let mut urls = Vec::with_capacity(pages.len());
    let mut img_elements = Vec::with_capacity(pages.len());
    for (idx, page) in pages.iter().enumerate() {
        match build_print_page_section(document, idx, page) {
            Ok((section, url, img)) => {
                let _ = root.append_child(&section);
                urls.push(url);
                img_elements.push(img);
            }
            Err(err) => {
                revoke_urls(&urls);
                return Err(err);
            }
        }
    }
    Ok((root, urls, img_elements))
}

/// Renders prepared pages into hidden `@media print` DOM nodes and invokes `window.print()`.
pub fn trigger_print_pages(
    job_title: &str,
    pages: Vec<PreparedPrintPage>,
    events: SharedFileEvents,
    ctx: SharedEguiCtx,
) -> Result<String, String> {
    if pages.is_empty() {
        return Err("No pages selected to print.".to_string());
    }
    let window = web_sys::window().ok_or_else(|| "browser window unavailable".to_string())?;
    let document = window
        .document()
        .ok_or_else(|| "browser document unavailable".to_string())?;
    let body = document
        .body()
        .ok_or_else(|| "document body unavailable".to_string())?;

    if let Some(existing) = document.get_element_by_id(PRINT_ROOT_ID) {
        existing.remove();
    }

    let (root, urls, img_elements) = build_print_dom(&document, &pages)?;

    if let Err(err) = body.append_child(&root) {
        revoke_urls(&urls);
        return Err(format_js_error("failed attaching print container", &err));
    }

    let prev_title = document.title();
    let print_title = sanitize_browser_print_title(job_title);
    let page_count = pages.len();

    spawn_local(async move {
        for img in &img_elements {
            let _ = JsFuture::from(img.decode()).await;
        }
        document.set_title(&print_title);

        let cleaned = Rc::new(Cell::new(false));
        let root_after = root.clone();
        let urls_after = urls.clone();
        let doc_after = document.clone();
        let title_after = prev_title.clone();
        let cleaned_after = Rc::clone(&cleaned);
        let afterprint_cb = Closure::once_into_js(move || {
            if !cleaned_after.replace(true) {
                cleanup_print_dom(&root_after, &urls_after, &doc_after, &title_after);
            }
        });
        let opts = web_sys::AddEventListenerOptions::new();
        opts.set_once(true);
        let win_target: &web_sys::EventTarget = window.as_ref();
        let _ = win_target.add_event_listener_with_callback_and_add_event_listener_options(
            "afterprint",
            afterprint_cb.unchecked_ref(),
            &opts,
        );

        let root_timer = root.clone();
        let urls_timer = urls.clone();
        let doc_timer = document.clone();
        let title_timer = prev_title.clone();
        let cleaned_timer = Rc::clone(&cleaned);
        let timer_cb = Closure::once_into_js(move || {
            if !cleaned_timer.replace(true) {
                cleanup_print_dom(&root_timer, &urls_timer, &doc_timer, &title_timer);
            }
        });
        let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(
            timer_cb.unchecked_ref(),
            60_000,
        );

        match window.print() {
            Ok(()) => {
                let noun = if page_count == 1 { "page" } else { "pages" };
                push_file_event(
                    &events,
                    &ctx,
                    AsyncFileEvent::Printed {
                        message: format!("Opened browser print dialog for {page_count} {noun}."),
                    },
                );
            }
            Err(err) => {
                if !cleaned.replace(true) {
                    cleanup_print_dom(&root, &urls, &document, &prev_title);
                }
                push_file_event(
                    &events,
                    &ctx,
                    AsyncFileEvent::Error(format_js_error("Browser print dialog failed", &err)),
                );
            }
        }
    });

    let noun = if page_count == 1 { "page" } else { "pages" };
    Ok(format!(
        "Opening browser print dialog for {page_count} {noun}..."
    ))
}

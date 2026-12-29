#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

#[cfg(target_arch = "wasm32")]
mod web_files;
#[cfg(target_arch = "wasm32")]
mod web_fullscreen;
#[cfg(target_arch = "wasm32")]
mod web_keystore;
#[cfg(target_arch = "wasm32")]
mod web_locks;
#[cfg(target_arch = "wasm32")]
mod web_pdf_worker;
#[cfg(target_arch = "wasm32")]
mod web_print;
#[cfg(target_arch = "wasm32")]
mod web_storage;
#[cfg(target_arch = "wasm32")]
mod web_stylus;
mod web_stylus_core;
#[cfg(target_arch = "wasm32")]
mod web_sync;

#[cfg(target_arch = "wasm32")]
mod web {
    use std::sync::{Arc, Mutex};

    use papercraft_engine::Session;
    use papercraft_ui_egui::{AsyncFileEvent, PaperCraftApp, PlatformHooks, PrintDestinationKind};
    use wasm_bindgen::prelude::wasm_bindgen;
    use wasm_bindgen::{JsCast, JsValue};

    use super::{
        web_files, web_fullscreen, web_pdf_worker, web_print, web_storage, web_stylus, web_sync,
    };

    /// Detects touch-first mobile/tablet browsers (`hover: none` and `pointer: coarse`).
    fn web_is_touch_primary_device() -> bool {
        let Some(win) = web_sys::window() else {
            return false;
        };
        win.match_media("(hover: none) and (pointer: coarse)")
            .ok()
            .flatten()
            .is_some_and(|mql| mql.matches())
    }

    /// Returns the smaller screen edge in CSS pixels (dp) for touch-first mobile/tablet browsers,
    /// or `0` on desktop browsers so desktop layouts remain untouched.
    fn web_smallest_screen_width_dp() -> u32 {
        if !web_is_touch_primary_device() {
            return 0;
        }
        let Some(win) = web_sys::window() else {
            return 0;
        };
        let screen_min = win.screen().ok().and_then(|screen| {
            let w = screen.width().ok()?;
            let h = screen.height().ok()?;
            (w > 0 && h > 0).then_some(w.min(h) as u32)
        });
        if let Some(dp) = screen_min {
            return dp;
        }
        let inner_w = win.inner_width().ok().and_then(|v| v.as_f64());
        let inner_h = win.inner_height().ok().and_then(|v| v.as_f64());
        match (inner_w, inner_h) {
            (Some(w), Some(h)) if w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0 => {
                w.min(h).round().clamp(0.0, 10_000.0) as u32
            }
            _ => 0,
        }
    }

    /// Starts the PaperCraft web application on the specified HTML canvas and removes
    /// the loading overlay once initialization completes.
    pub async fn start_on_canvas(
        runner: &eframe::WebRunner,
        canvas_id: &str,
    ) -> Result<(), JsValue> {
        console_error_panic_hook::set_once();

        let document = web_sys::window()
            .and_then(|win| win.document())
            .ok_or_else(|| JsValue::from_str("failed to get window document"))?;

        if let Some(ver_el) = document.get_element_by_id("splash-version") {
            let formatted = papercraft_doc::format_release_version(env!("CARGO_PKG_VERSION"));
            if ver_el.text_content().as_deref() != Some(formatted.as_str()) {
                ver_el.set_text_content(Some(&formatted));
            }
        }

        let canvas = document
            .get_element_by_id(canvas_id)
            .ok_or_else(|| {
                JsValue::from_str(&format!("canvas element with id '{canvas_id}' not found"))
            })?
            .dyn_into::<web_sys::HtmlCanvasElement>()
            .map_err(|_| JsValue::from_str("element is not an HtmlCanvasElement"))?;

        let stylus_canvas = canvas.clone();
        let ctx_slot: web_files::SharedEguiCtx = Arc::new(Mutex::new(None));
        let (storage_ctrl, loaded_state) =
            web_storage::WebStorageController::init_and_load(Arc::clone(&ctx_slot)).await;

        let flush_ctrl = storage_ctrl.clone();
        let poll_ctrl = storage_ctrl.clone();
        let retry_ctrl = storage_ctrl.clone();
        let writing_ctrl = storage_ctrl.clone();
        let sync_ctrl = storage_ctrl.clone();
        let callback_ctrl = storage_ctrl;

        let mut web_options = eframe::WebOptions::default();
        if let eframe::egui_wgpu::WgpuSetup::CreateNew(ref mut create_new) =
            web_options.wgpu_options.wgpu_setup
        {
            create_new.power_preference = eframe::wgpu::PowerPreference::LowPower;
            create_new.device_descriptor =
                Arc::new(papercraft_ui_egui::compatible_wgpu_device_descriptor);
        }
        runner
            .start(
                canvas,
                web_options,
                Box::new(move |cc| {
                    let session = Session::open_web_storage(loaded_state);
                    let file_events: web_files::SharedFileEvents = Arc::new(Mutex::new(Vec::new()));
                    if let Ok(mut guard) = ctx_slot.lock() {
                        *guard = Some(cc.egui_ctx.clone());
                    }

                    let stylus =
                        web_stylus::WebStylusHandle::install(&stylus_canvas, Arc::clone(&ctx_slot));
                    let stylus_poll = stylus.clone();
                    let stylus_points = stylus.clone();
                    let stylus_pointer_id = stylus.clone();
                    let stylus_proximity = stylus.clone();
                    let stylus_contact = stylus.clone();
                    let stylus_device_kind = stylus.clone();
                    let stylus_transitions = stylus.clone();
                    let stylus_end = stylus.clone();
                    let stylus_barrel = stylus.clone();
                    let stylus_secondary_barrel = stylus.clone();
                    let stylus_priority = stylus.clone();
                    let stylus_had_contact = stylus.clone();
                    let stylus_barrel_presses = stylus.clone();
                    let stylus_secondary_presses = stylus.clone();
                    let stylus_contacts = stylus;

                    let save_events = Arc::clone(&file_events);
                    let save_ctx = Arc::clone(&ctx_slot);
                    let open_events = Arc::clone(&file_events);
                    let open_ctx = Arc::clone(&ctx_slot);
                    let open_many_events = Arc::clone(&file_events);
                    let open_many_ctx = Arc::clone(&ctx_slot);
                    let drop_events = Arc::clone(&file_events);
                    let drop_ctx = Arc::clone(&ctx_slot);
                    let image_events = Arc::clone(&file_events);
                    let image_ctx = Arc::clone(&ctx_slot);
                    let print_events = Arc::clone(&file_events);
                    let print_ctx = Arc::clone(&ctx_slot);
                    let poll_events = Arc::clone(&file_events);
                    web_fullscreen::install_fullscreen_listeners(Arc::clone(&ctx_slot));
                    web_print::install_print_shortcut_guard();
                    let fullscreen_ctx = Arc::clone(&ctx_slot);

                    let web_touch_primary = web_is_touch_primary_device();
                    let web_compact_phone = web_touch_primary && {
                        let sw = web_smallest_screen_width_dp();
                        sw > 0 && sw < 600
                    };
                    let hooks = PlatformHooks {
                        tablet_poll: Some(Box::new(move || stylus_poll.drain_samples())),
                        stylus_point_events: Some(Box::new(move || {
                            stylus_points.drain_point_events()
                        })),
                        pen_pointer_id: Some(Box::new(move || stylus_pointer_id.pen_pointer_id())),
                        pen_in_proximity: Some(Box::new(move || {
                            stylus_proximity.pen_in_proximity()
                        })),
                        pen_in_contact: Some(Box::new(move || stylus_contact.pen_in_contact())),
                        pointer_device_kind: Some(Box::new(move || {
                            stylus_device_kind.pointer_device_kind()
                        })),
                        touch_transitions: Some(Box::new(move || {
                            stylus_transitions.drain_touch_transitions()
                        })),
                        pen_end: Some(Box::new(move || stylus_end.pen_end())),
                        barrel_down: Some(Box::new(move || stylus_barrel.barrel_down())),
                        secondary_barrel_down: Some(Box::new(move || {
                            stylus_secondary_barrel.secondary_barrel_down()
                        })),
                        priority_button: Some(Box::new(move || stylus_priority.priority_button())),
                        had_pen_contact_in_frame: Some(Box::new(move || {
                            stylus_had_contact.take_had_contact_in_frame()
                        })),
                        barrel_press_count: Some(Box::new(move || {
                            stylus_barrel_presses.take_barrel_press_count()
                        })),
                        secondary_barrel_press_count: Some(Box::new(move || {
                            stylus_secondary_presses.take_secondary_barrel_press_count()
                        })),
                        pen_contact_events: Some(Box::new(move || {
                            stylus_contacts.drain_contact_events()
                        })),
                        save_bytes_dialog: Some(Box::new(move |kind, default_name, bytes| {
                            web_files::trigger_save_bytes(
                                kind,
                                default_name,
                                bytes,
                                Arc::clone(&save_events),
                                Arc::clone(&save_ctx),
                            );
                        })),
                        pick_open_file: Some(Box::new(move |kind| {
                            web_files::trigger_open_file(
                                kind,
                                Arc::clone(&open_events),
                                Arc::clone(&open_ctx),
                            );
                            None
                        })),
                        pick_open_files: Some(Box::new(move |kind| {
                            web_files::trigger_open_files(
                                kind,
                                Arc::clone(&open_many_events),
                                Arc::clone(&open_many_ctx),
                                true,
                            );
                            Vec::new()
                        })),
                        pick_image_file: Some(Box::new(move || {
                            web_files::trigger_open_image_file(
                                Arc::clone(&image_events),
                                Arc::clone(&image_ctx),
                            );
                            None
                        })),
                        poll_file_events: Some(Box::new(move || {
                            if let Ok(mut guard) = poll_events.lock() {
                                std::mem::take(&mut *guard)
                            } else {
                                Vec::<AsyncFileEvent>::new()
                            }
                        })),
                        open_dropped_file: Some(Box::new(move |file| {
                            web_files::handle_dropped_file(
                                file,
                                Arc::clone(&drop_events),
                                Arc::clone(&drop_ctx),
                            );
                        })),
                        flush_web_storage_delta: Some(Box::new(move |delta| {
                            flush_ctrl.enqueue_delta(delta);
                        })),
                        poll_web_storage_events: Some(Box::new(move || poll_ctrl.drain_events())),
                        retry_web_storage_write: Some(Box::new(move || {
                            retry_ctrl.retry_failed();
                        })),
                        notify_writing_active: Some(Box::new(move |active| {
                            writing_ctrl.set_writing_active(active);
                        })),
                        web_pdf_worker: web_pdf_worker::WebPdfWorkerBridge::try_spawn(Arc::clone(
                            &ctx_slot,
                        ))
                        .map(|bridge| bridge.into_hooks()),
                        web_sync_dispatch: Some(Box::new(move |cmd, evt_tx, ctx| {
                            web_sync::dispatch_sync_command(cmd, evt_tx, ctx, sync_ctrl.clone());
                        })),
                        print_destination: PrintDestinationKind::BrowserPrintDialog,
                        print_web_pages: Some(Box::new(move |title, pages| {
                            web_print::trigger_print_pages(
                                title,
                                pages,
                                Arc::clone(&print_events),
                                Arc::clone(&print_ctx),
                            )
                        })),
                        fullscreen_supported: Some(Box::new(
                            web_fullscreen::is_fullscreen_supported,
                        )),
                        is_fullscreen: Some(Box::new(web_fullscreen::is_fullscreen)),
                        set_fullscreen: Some(Box::new(move |enabled| {
                            web_fullscreen::set_fullscreen(enabled, &fullscreen_ctx);
                        })),
                        prefer_touch_layout: web_touch_primary,
                        prefer_compact_phone_layout: web_compact_phone,
                        smallest_screen_width_dp: Some(Box::new(web_smallest_screen_width_dp)),
                        ..PlatformHooks::default()
                    };
                    let mut app = PaperCraftApp::new(session, hooks);
                    app.init_wgpu(cc.wgpu_render_state.as_ref());
                    let shared_app = std::rc::Rc::new(std::cell::RefCell::new(app));
                    let dirty_app = std::rc::Rc::clone(&shared_app);
                    let drain_app = std::rc::Rc::clone(&shared_app);
                    callback_ctrl.set_session_unload_callbacks(
                        Box::new(move || {
                            dirty_app
                                .try_borrow()
                                .is_ok_and(|a| a.has_unflushed_web_session_work())
                        }),
                        Box::new(move || {
                            drain_app
                                .try_borrow_mut()
                                .ok()
                                .map(|mut a| a.drain_pending_web_session_for_unload())
                        }),
                    );
                    let paste_app = std::rc::Rc::clone(&shared_app);
                    web_files::install_clipboard_image_paste_listener(
                        Arc::clone(&file_events),
                        Arc::clone(&ctx_slot),
                        move || {
                            paste_app.try_borrow_mut().is_ok_and(|mut a| {
                                if a.can_accept_canvas_clipboard_paste() {
                                    a.suppress_next_canvas_paste();
                                    true
                                } else {
                                    false
                                }
                            })
                        },
                    );
                    Ok(Box::new(SharedWebApp(shared_app)))
                }),
            )
            .await?;

        if let Some(loader) = document.get_element_by_id("loading") {
            loader.remove();
        }
        Ok(())
    }

    struct SharedWebApp(std::rc::Rc<std::cell::RefCell<PaperCraftApp>>);

    impl eframe::App for SharedWebApp {
        fn raw_input_hook(&mut self, ctx: &egui::Context, raw_input: &mut egui::RawInput) {
            if let Ok(mut app) = self.0.try_borrow_mut() {
                app.raw_input_hook(ctx, raw_input);
            }
        }

        fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
            if let Ok(mut app) = self.0.try_borrow_mut() {
                app.ui(ui, frame);
            }
        }

        fn save(&mut self, storage: &mut dyn eframe::Storage) {
            if let Ok(mut app) = self.0.try_borrow_mut() {
                app.save(storage);
            }
        }

        fn on_exit(&mut self) {
            if let Ok(mut app) = self.0.try_borrow_mut() {
                app.on_exit();
            }
        }
    }

    #[wasm_bindgen]
    pub struct WebHandle {
        runner: eframe::WebRunner,
    }

    #[wasm_bindgen]
    impl WebHandle {
        #[allow(clippy::new_without_default)]
        #[wasm_bindgen(constructor)]
        pub fn new() -> Self {
            Self {
                runner: eframe::WebRunner::new(),
            }
        }

        #[wasm_bindgen]
        pub async fn start(&self, canvas_id: &str) -> Result<(), JsValue> {
            start_on_canvas(&self.runner, canvas_id).await
        }
    }
}

#[cfg(target_arch = "wasm32")]
pub use web::{WebHandle, start_on_canvas};
#[cfg(target_arch = "wasm32")]
pub use web_pdf_worker::{papercraft_pdf_worker_register_doc, papercraft_pdf_worker_render_page};

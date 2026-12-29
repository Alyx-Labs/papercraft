//! Clean, objective export format selector rendered inside the standard modal shell.

use egui::{CornerRadius, Margin, RichText, Sense, Stroke, StrokeKind, Vec2, pos2};
use serde_json::json;

use crate::icons::{Icon, paint_icon};
use crate::inspector::{export_target_with_ext, title_to_default_filename};
use crate::modal::{ActiveModal, secondary_action_button};
use crate::motion::{hover_factor, lerp_color};
use crate::theme::Tokens;
use crate::{
    ExportPageScope, FileDialogKind, PaperCraftApp, PdfExportProgressView, PrintDestinationKind,
    PrintPhase, PrintProgressView,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum ExportOption {
    Format(FileDialogKind),
    Print,
}

#[derive(Clone, Copy)]
struct ExportFormatSpec {
    option: ExportOption,
    icon: Icon,
    label: &'static str,
    extension_tag: &'static str,
    description: &'static str,
    tooltip: &'static str,
}

const EXPORT_FORMATS: [ExportFormatSpec; 6] = [
    ExportFormatSpec {
        option: ExportOption::Format(FileDialogKind::Pdf),
        icon: Icon::Paper,
        label: "PDF Document",
        extension_tag: ".pdf",
        description: "Multi-page vector",
        tooltip: "Export selected pages with ink, text, shapes, and images as a multi-page PDF.",
    },
    ExportFormatSpec {
        option: ExportOption::Format(FileDialogKind::Png),
        icon: Icon::Image,
        label: "PNG Image",
        extension_tag: ".png",
        description: "High-res raster",
        tooltip: "Export selected pages as high-resolution PNG images.",
    },
    ExportFormatSpec {
        option: ExportOption::Format(FileDialogKind::Svg),
        icon: Icon::Stabilizer,
        label: "SVG Vector",
        extension_tag: ".svg",
        description: "Editable strokes",
        tooltip: "Export selected pages as scalable vector artwork.",
    },
    ExportFormatSpec {
        option: ExportOption::Print,
        icon: Icon::Print,
        label: "Print Pages",
        extension_tag: "System",
        description: "Native print dialog",
        tooltip: "Open your device's native print dialog to print selected pages without exporting first.",
    },
    ExportFormatSpec {
        option: ExportOption::Format(FileDialogKind::Pcraft),
        icon: Icon::Notebook,
        label: "Notebook File",
        extension_tag: ".pcraft",
        description: "Full notebook",
        tooltip: "Save the complete notebook as a portable PaperCraft archive.",
    },
    ExportFormatSpec {
        option: ExportOption::Format(FileDialogKind::Package),
        icon: Icon::Package,
        label: "Complete Backup",
        extension_tag: ".pcraftpkg",
        description: "All saves & books",
        tooltip: "Export all active notebooks, trashed items, folders, templates, and studio preferences into one backup file.",
    },
];

const fn active_export_option(app: &PaperCraftApp) -> ExportOption {
    if app.view.export_print_mode {
        ExportOption::Print
    } else {
        ExportOption::Format(app.view.export_format)
    }
}

fn apply_chosen_option(app: &mut PaperCraftApp, option: ExportOption) {
    match option {
        ExportOption::Format(kind) => {
            app.view.export_print_mode = false;
            app.view.export_format = kind;
        }
        ExportOption::Print => {
            app.view.export_print_mode = true;
        }
    }
    app.view.export_feedback = None;
}

const fn is_document_section_option(option: ExportOption) -> bool {
    matches!(
        option,
        ExportOption::Format(FileDialogKind::Pdf | FileDialogKind::Png | FileDialogKind::Svg)
            | ExportOption::Print
    )
}

const fn supports_page_scope(kind: FileDialogKind) -> bool {
    matches!(
        kind,
        FileDialogKind::Pdf | FileDialogKind::Png | FileDialogKind::Svg
    )
}

const fn export_action_name(kind: FileDialogKind) -> &'static str {
    match kind {
        FileDialogKind::Pdf => "PDF",
        FileDialogKind::Png => "PNG",
        FileDialogKind::Svg => "SVG",
        FileDialogKind::Pcraft => ".pcraft",
        FileDialogKind::Package => "Package",
        FileDialogKind::StickerPack => "Sticker Pack",
        FileDialogKind::Text => "Text",
    }
}

const fn print_destination_label(dest: PrintDestinationKind) -> &'static str {
    match dest {
        PrintDestinationKind::SystemPrintDialog => "System print dialog",
        PrintDestinationKind::BrowserPrintDialog => "Browser print dialog",
        PrintDestinationKind::AndroidPrintService => "Android Print Service",
    }
}

/// Opens the standard Export modal pre-scoped to the ordered 0-based `pages` selection.
pub(crate) fn open_for_pages(app: &mut PaperCraftApp, pages: Vec<usize>) {
    let page_count = app.session.doc.page_count().max(1);
    let clean = sanitize_export_pages(&pages, page_count);
    let has_selection = !clean.is_empty();
    app.view.export_target_pages = if has_selection { Some(clean) } else { None };
    app.view.export_print_mode = false;
    crate::modal::open(app, ActiveModal::Export);
    app.view.export_page_scope = if has_selection {
        ExportPageScope::SidebarSelection
    } else {
        ExportPageScope::AllPages
    };
}

/// Opens the Export Notebook modal directly in Print Pages mode.
pub(crate) fn open_for_print(app: &mut PaperCraftApp) {
    app.view.export_print_mode = true;
    crate::modal::open(app, ActiveModal::Export);
}

pub(crate) fn sanitize_export_pages(raw: &[usize], page_count: usize) -> Vec<usize> {
    let mut out = Vec::with_capacity(raw.len().min(page_count));
    for &idx in raw {
        if idx < page_count && !out.contains(&idx) {
            out.push(idx);
        }
    }
    out
}

/// Parses a 1-based comma/semicolon-separated page selection string (e.g. `"1-10, 15"`)
/// into deduplicated 0-based page indices bounded by `page_count`.
pub(crate) fn parse_page_range_spec(raw: &str, page_count: usize) -> Result<Vec<usize>, String> {
    if page_count == 0 {
        return Err("Notebook contains no pages.".to_string());
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Enter page numbers or ranges, e.g. 1-5, 12.".to_string());
    }
    let mut out = Vec::new();
    for raw_part in trimmed.split([',', ';']) {
        let part = raw_part.trim();
        if part.is_empty() {
            return Err("Remove extra commas or enter valid page numbers.".to_string());
        }
        if let Some((start_raw, end_raw)) = part.split_once('-') {
            if end_raw.contains('-') {
                return Err(format!("Invalid range '{part}'. Use a-b format."));
            }
            let start = parse_one_based_page(start_raw, page_count)?;
            let end = parse_one_based_page(end_raw, page_count)?;
            if start > end {
                return Err(format!(
                    "Invalid range '{start}-{end}': start page must not exceed end page."
                ));
            }
            for page_num in start..=end {
                let idx = page_num - 1;
                if !out.contains(&idx) {
                    out.push(idx);
                }
            }
        } else {
            let page_num = parse_one_based_page(part, page_count)?;
            let idx = page_num - 1;
            if !out.contains(&idx) {
                out.push(idx);
            }
        }
    }
    if out.is_empty() {
        return Err("Enter at least one valid page number.".to_string());
    }
    Ok(out)
}

fn parse_one_based_page(token: &str, page_count: usize) -> Result<usize, String> {
    let clean = token.trim();
    if clean.is_empty() || !clean.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!("Invalid page number '{clean}'."));
    }
    let num: usize = clean
        .parse()
        .map_err(|_| format!("Page '{clean}' is too large."))?;
    if num == 0 || num > page_count {
        return Err(format!("Page {num} is out of range (1–{page_count})."));
    }
    Ok(num)
}

struct ResolvedExportScope {
    pages: Option<Vec<usize>>,
    annotated_count: usize,
    error: Option<String>,
}

fn resolve_scope_for_option(
    app: &PaperCraftApp,
    option: ExportOption,
    page_count: usize,
    sidebar_target: Option<&[usize]>,
) -> ResolvedExportScope {
    let annotated = app.session.annotated_page_indices();
    let annotated_count = annotated.len();
    match option {
        ExportOption::Format(
            FileDialogKind::Package
            | FileDialogKind::Pcraft
            | FileDialogKind::StickerPack
            | FileDialogKind::Text,
        ) => ResolvedExportScope {
            pages: None,
            annotated_count,
            error: None,
        },
        ExportOption::Print
        | ExportOption::Format(FileDialogKind::Pdf | FileDialogKind::Png | FileDialogKind::Svg) => {
            if page_count <= 1 {
                return ResolvedExportScope {
                    pages: None,
                    annotated_count,
                    error: None,
                };
            }
            let expand_all = matches!(
                option,
                ExportOption::Format(FileDialogKind::Png | FileDialogKind::Svg)
            );
            match app.view.export_page_scope {
                ExportPageScope::AllPages => ResolvedExportScope {
                    pages: if expand_all {
                        Some((0..page_count).collect())
                    } else {
                        None
                    },
                    annotated_count,
                    error: None,
                },
                ExportPageScope::CurrentPage => ResolvedExportScope {
                    pages: Some(vec![
                        app.session.doc.active_page_index().min(page_count - 1),
                    ]),
                    annotated_count,
                    error: None,
                },
                ExportPageScope::AnnotatedOnly => {
                    if annotated.is_empty() {
                        ResolvedExportScope {
                            pages: Some(Vec::new()),
                            annotated_count,
                            error: Some("No pages have annotations yet.".to_string()),
                        }
                    } else {
                        ResolvedExportScope {
                            pages: Some(annotated),
                            annotated_count,
                            error: None,
                        }
                    }
                }
                ExportPageScope::PageRange => {
                    match parse_page_range_spec(&app.view.export_page_range_draft, page_count) {
                        Ok(list) => ResolvedExportScope {
                            pages: Some(list),
                            annotated_count,
                            error: None,
                        },
                        Err(err) => ResolvedExportScope {
                            pages: None,
                            annotated_count,
                            error: Some(err),
                        },
                    }
                }
                ExportPageScope::SidebarSelection => ResolvedExportScope {
                    pages: sidebar_target.map(|v| v.to_vec()),
                    annotated_count,
                    error: None,
                },
            }
        }
    }
}

fn resolve_scope_for_kind(
    app: &PaperCraftApp,
    kind: FileDialogKind,
    page_count: usize,
    sidebar_target: Option<&[usize]>,
) -> ResolvedExportScope {
    resolve_scope_for_option(app, ExportOption::Format(kind), page_count, sidebar_target)
}

/// Renders the Export Notebook modal body. Returns `true` if the modal should close.
pub(crate) fn render_body(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) -> bool {
    if !std::mem::take(&mut app.pdf_export_stepped_in_show_ui) {
        app.poll_async_pdf_export(ui.ctx());
    }
    if !std::mem::take(&mut app.print_job_stepped_in_show_ui) {
        app.poll_async_print_job(ui.ctx());
    }
    if app.view.active_modal != Some(ActiveModal::Export) {
        return true;
    }

    let is_busy = app.is_pdf_export_active() || app.is_print_active();
    let current_option = active_export_option(app);
    if !is_busy && app.view.active_modal == Some(ActiveModal::Export) {
        let (down, up) = ui.input(|i| {
            (
                i.key_pressed(egui::Key::ArrowDown),
                i.key_pressed(egui::Key::ArrowUp),
            )
        });
        if down || up {
            let cur_idx = EXPORT_FORMATS
                .iter()
                .position(|spec| spec.option == current_option)
                .unwrap_or(0);
            let next_idx = if down {
                (cur_idx + 1).min(EXPORT_FORMATS.len() - 1)
            } else {
                cur_idx.saturating_sub(1)
            };
            if let Some(next_spec) = EXPORT_FORMATS.get(next_idx)
                && next_spec.option != current_option
            {
                apply_chosen_option(app, next_spec.option);
            }
        }
    }

    let page_count = app.session.doc.page_count().max(1);
    let sidebar_target = app
        .view
        .export_target_pages
        .as_deref()
        .map(|raw| sanitize_export_pages(raw, page_count))
        .filter(|v| !v.is_empty());

    let mut chosen_option = None;
    let active_option = active_export_option(app);
    ui.add_enabled_ui(!is_busy, |ui| {
        draw_section_heading(ui, "Document & Image", "Share or print pages", t);
        draw_document_format_grid(ui, active_option, &mut chosen_option, t);

        ui.add_space(16.0);
        draw_section_heading(
            ui,
            "PaperCraft Archive",
            "Preserves layers & ink history",
            t,
        );
        draw_archive_format_grid(ui, active_option, &mut chosen_option, t);

        ui.add_space(16.0);
        let scope_enabled = is_document_section_option(active_option);
        let scope_t = crate::motion::enabled_factor(
            ui.ctx(),
            ui.make_persistent_id("export_page_scope_enabled"),
            scope_enabled,
        );
        ui.add_enabled_ui(scope_enabled, |ui| {
            ui.multiply_opacity(crate::motion::lerp_f32(0.45, 1.0, scope_t));
            draw_page_scope_options(app, ui, page_count, sidebar_target.as_deref(), t);
        });
    });

    if let Some(opt) = chosen_option {
        apply_chosen_option(app, opt);
    }

    if let Some(progress) = app.view.pdf_export_progress.as_ref() {
        ui.add_space(8.0);
        draw_pdf_export_progress_card(ui, progress, t);
    } else if let Some(progress) = app.view.print_progress.as_ref() {
        ui.add_space(8.0);
        draw_print_progress_card(ui, progress, t);
    } else if let Some((is_error, message)) = app.view.export_feedback.as_ref() {
        ui.add_space(8.0);
        draw_feedback_banner(ui, *is_error, message, t);
    }

    false
}

fn draw_output_summary(ui: &mut egui::Ui, width: f32, icon: Icon, summary: &str, t: &Tokens) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width.max(120.0), 30.0), Sense::hover());
    let icon_rect =
        egui::Rect::from_center_size(pos2(rect.left() + 8.0, rect.center().y), Vec2::splat(15.0));
    paint_icon(ui.painter(), icon_rect, icon, t.accent_icon_fg());

    let mut job = egui::text::LayoutJob::single_section(
        summary.to_string(),
        egui::TextFormat {
            font_id: crate::theme::ui_regular_font(11.0),
            color: t.text_muted,
            ..Default::default()
        },
    );
    job.wrap.max_width = (width - 26.0).max(72.0);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    job.wrap.overflow_character = Some('…');
    let galley = ui.painter().layout_job(job);
    ui.painter().galley(
        pos2(rect.left() + 24.0, rect.center().y - galley.size().y * 0.5),
        galley,
        t.text_muted,
    );
}

fn export_primary_action_button(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    enabled: bool,
    t: &Tokens,
) -> egui::Response {
    let text_color = if enabled {
        t.primary_btn_fg
    } else {
        t.text_muted
    };
    let galley = egui::WidgetText::from(RichText::new(label).size(13.0).color(text_color))
        .into_galley(
            ui,
            Some(egui::TextWrapMode::Extend),
            f32::INFINITY,
            egui::TextStyle::Button,
        );
    let width = galley.size().x + 15.0 + 7.0 + 28.0;
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 32.0), sense);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));

    let hover_t = hover_factor(ui.ctx(), resp.id.with("hover"), enabled && resp.hovered());
    let fill = if enabled {
        lerp_color(t.primary_btn_bg, t.primary_btn_hover, hover_t)
    } else {
        t.border
    };
    ui.painter().rect_filled(rect, CornerRadius::same(7), fill);
    let icon_rect = egui::Rect::from_center_size(
        pos2(rect.left() + 14.0 + 7.5, rect.center().y),
        Vec2::splat(15.0),
    );
    paint_icon(ui.painter(), icon_rect, icon, text_color);
    ui.painter().galley(
        pos2(
            icon_rect.right() + 7.0,
            rect.center().y - galley.size().y * 0.5,
        ),
        galley,
        text_color,
    );

    if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

/// Renders the dynamic output summary and Export/Print Notebook footer actions.
pub(crate) fn render_footer(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) -> bool {
    let is_exporting = app.is_pdf_export_active();
    let is_printing = app.is_print_active();
    let is_busy = is_exporting || is_printing;
    let cancelling = app
        .view
        .pdf_export_progress
        .as_ref()
        .is_some_and(|p| p.cancelling)
        || app
            .view
            .print_progress
            .as_ref()
            .is_some_and(|p| p.cancelling);

    let option = active_export_option(app);
    let page_count = app.session.doc.page_count().max(1);
    let active_num = app.session.doc.active_page_index() + 1;
    let sidebar_target = app
        .view
        .export_target_pages
        .as_deref()
        .map(|raw| sanitize_export_pages(raw, page_count))
        .filter(|v| !v.is_empty());
    let resolved = resolve_scope_for_option(app, option, page_count, sidebar_target.as_deref());
    let scope_label = format_scope_label(
        option,
        page_count,
        active_num,
        app.view.export_page_scope,
        &resolved,
        resolved.annotated_count,
        app.view.export_separate_files,
    );
    let (summary_icon, summary, cta_icon, cta_label) = match option {
        ExportOption::Print => (
            Icon::Print,
            format!(
                "{} · {scope_label}",
                print_destination_label(app.hooks.print_destination)
            ),
            Icon::Print,
            "Print".to_string(),
        ),
        ExportOption::Format(kind) => {
            let default_name = if kind == FileDialogKind::Package {
                "PaperCraft_Complete_Package.pcraftpkg".to_string()
            } else {
                title_to_default_filename(&app.session.doc.title, kind.extension())
            };
            (
                Icon::Paper,
                format!("{default_name} · {scope_label}"),
                Icon::Download,
                format!("Export {}", export_action_name(kind)),
            )
        }
    };
    let can_act = !is_busy && resolved.error.is_none();

    let enter_pressed = can_act
        && app.view.active_modal == Some(ActiveModal::Export)
        && ui.input(|i| i.key_pressed(egui::Key::Enter));
    let mut should_close = false;
    let mut action_requested = enter_pressed;

    let narrow = ui.available_width() < 500.0;
    if narrow {
        draw_output_summary(ui, ui.available_width(), summary_icon, &summary, t);
        ui.add_space(8.0);
    }
    ui.horizontal(|ui| {
        if !narrow {
            let summary_width = (ui.available_width() - 218.0).max(140.0);
            draw_output_summary(ui, summary_width, summary_icon, &summary, t);
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if export_primary_action_button(ui, cta_icon, &cta_label, can_act, t).clicked()
                && can_act
            {
                action_requested = true;
            }
            if secondary_action_button(ui, "Cancel", !cancelling, t).clicked() {
                if is_exporting {
                    app.cancel_active_pdf_export();
                } else if is_printing {
                    app.cancel_active_print();
                } else {
                    should_close = true;
                }
            }
        });
    });

    if !should_close && action_requested && can_act {
        match option {
            ExportOption::Print => {
                let target_pages = resolved.pages.filter(|v| !v.is_empty());
                if let Err(err) = app.start_print_job(target_pages, ui.ctx()) {
                    set_export_error(app, err);
                } else {
                    ui.ctx().request_repaint();
                }
            }
            ExportOption::Format(kind) => {
                if trigger_export_or_save(app, kind, ui.ctx()) {
                    should_close = true;
                } else {
                    ui.ctx().request_repaint();
                }
            }
        }
    }

    should_close
}

/// Exports a selected subset of 0-based `page_indices` to a multi-page PDF file via native/web hooks.
#[cfg(test)]
pub(crate) fn trigger_export_selected_pages_pdf(app: &mut PaperCraftApp, page_indices: &[usize]) {
    if page_indices.is_empty() {
        return;
    }
    let stem = title_to_default_filename(&app.session.doc.title, "");
    let clean_stem = stem.trim_end_matches('.');
    let default_name = format!("{clean_stem}_selected.pdf");
    if let Some(pick_save) = app.hooks.pick_save_path.as_mut() {
        let Some(path) = pick_save(FileDialogKind::Pdf, &default_name) else {
            app.session.last_export_status = Some("Export cancelled.".to_string());
            return;
        };
        if let Err(err) = app.session.execute(
            "export.pdf",
            &json!({ "path": path.to_string_lossy(), "pages": page_indices }),
        ) {
            app.session.last_export_status = Some(err.to_string());
        }
        return;
    }
    if let Some(save_bytes) = app.hooks.save_bytes_dialog.as_mut() {
        match app.session.export_pdf_bytes_for_pages(Some(page_indices)) {
            Ok(bytes) => save_bytes(FileDialogKind::Pdf, &default_name, bytes),
            Err(err) => app.session.last_export_status = Some(err.to_string()),
        }
        return;
    }
    let base_stem = export_target_with_ext(&app.view.export_path_stem, "");
    let path = format!("{}_selected.pdf", base_stem.trim_end_matches('.'));
    if let Err(err) = app.session.execute(
        "export.pdf",
        &json!({ "path": path, "pages": page_indices }),
    ) {
        app.session.last_export_status = Some(err.to_string());
    }
}

pub(crate) fn numbered_export_filename(
    stem: &str,
    order_idx: usize,
    page_idx: usize,
    ext: &str,
) -> String {
    let clean_stem = stem.trim_end_matches('.');
    let clean_ext = ext.trim_start_matches('.');
    format!(
        "{clean_stem}_{:02}_page{}.{}",
        order_idx + 1,
        page_idx + 1,
        clean_ext
    )
}

#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub(crate) fn numbered_export_path(
    base_path: &std::path::Path,
    order_idx: usize,
    page_idx: usize,
    ext: &str,
) -> std::path::PathBuf {
    let stem = base_path
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("notebook");
    let file_name = numbered_export_filename(stem, order_idx, page_idx, ext);
    match base_path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.join(file_name),
        _ => std::path::PathBuf::from(file_name),
    }
}

fn command_and_params_for_pages(
    kind: FileDialogKind,
    path: &str,
    pages: Option<&[usize]>,
) -> (&'static str, serde_json::Value) {
    let cmd = command_for_kind(kind);
    let params = match (kind, pages) {
        (FileDialogKind::Pdf | FileDialogKind::Pcraft, Some(list)) if !list.is_empty() => {
            json!({ "path": path, "pages": list })
        }
        (FileDialogKind::Png | FileDialogKind::Svg, Some([page_idx, ..])) => {
            json!({ "path": path, "page": page_idx })
        }
        _ => json!({ "path": path }),
    };
    (cmd, params)
}

fn export_bytes_for_pages(
    session: &mut papercraft_engine::Session,
    kind: FileDialogKind,
    pages: Option<&[usize]>,
) -> Result<Vec<u8>, papercraft_engine::EngineError> {
    match kind {
        FileDialogKind::Pdf => match pages {
            Some(list) if !list.is_empty() => session.export_pdf_bytes_for_pages(Some(list)),
            _ => session.export_pdf_bytes(),
        },
        FileDialogKind::Svg => {
            session.export_svg_bytes(pages.and_then(|list| list.first().copied()))
        }
        FileDialogKind::Png => {
            session.export_png_bytes(pages.and_then(|list| list.first().copied()))
        }
        FileDialogKind::Pcraft => match pages {
            Some(list) if !list.is_empty() => session.save_notebook_bytes_for_pages(Some(list)),
            _ => session.save_notebook_bytes(),
        },
        FileDialogKind::Package => session.export_package_bytes(),
        FileDialogKind::StickerPack => session.export_sticker_pack_bytes(),
        FileDialogKind::Text => Err(papercraft_engine::EngineError::InvalidParams {
            command: "text.export".to_string(),
            reason: "Text export is not a notebook export format.".to_string(),
        }),
    }
}

fn set_export_error(app: &mut PaperCraftApp, err: impl std::fmt::Display) -> bool {
    let msg = err.to_string();
    app.session.last_export_status = Some(msg.clone());
    app.view.export_feedback = Some((true, msg));
    false
}

fn export_pages_separately(app: &mut PaperCraftApp, kind: FileDialogKind, pages: &[usize]) -> bool {
    let title_stem = title_to_default_filename(&app.session.doc.title, "");
    let default_name = title_to_default_filename(&app.session.doc.title, kind.extension());

    if let Some(pick_choice) = app
        .hooks
        .pick_save_path
        .as_mut()
        .map(|pick_save| pick_save(kind, &default_name))
    {
        let Some(base_path) = pick_choice else {
            let msg = "Export cancelled.".to_string();
            app.session.last_export_status = Some(msg.clone());
            app.view.export_feedback = Some((false, msg));
            return false;
        };
        for (order_idx, &page_idx) in pages.iter().enumerate() {
            let path = numbered_export_path(&base_path, order_idx, page_idx, kind.extension());
            let (cmd, params) =
                command_and_params_for_pages(kind, &path.to_string_lossy(), Some(&[page_idx]));
            if let Err(err) = app.session.execute(cmd, &params) {
                return set_export_error(app, err);
            }
        }
        app.session.last_export_status = Some(format!(
            "Exported {} separate {} files in selection order.",
            pages.len(),
            kind.extension()
        ));
        app.view.export_feedback = None;
        return true;
    }

    if app.hooks.save_bytes_dialog.is_some() {
        let mut prepared = Vec::with_capacity(pages.len());
        for (order_idx, &page_idx) in pages.iter().enumerate() {
            let file_name =
                numbered_export_filename(&title_stem, order_idx, page_idx, kind.extension());
            match export_bytes_for_pages(&mut app.session, kind, Some(&[page_idx])) {
                Ok(bytes) => {
                    if bytes.is_empty() {
                        return set_export_error(app, "Export produced empty data (0 bytes).");
                    }
                    prepared.push((file_name, bytes));
                }
                Err(err) => return set_export_error(app, err),
            }
        }
        if let Some(save_bytes) = app.hooks.save_bytes_dialog.as_mut() {
            for (file_name, bytes) in prepared {
                save_bytes(kind, &file_name, bytes);
            }
        }
        app.session.last_export_status = Some(format!(
            "Prepared {} separate {} files in selection order.",
            pages.len(),
            kind.extension()
        ));
        app.view.export_feedback = None;
        return true;
    }

    let base_stem = export_target_with_ext(&app.view.export_path_stem, "");
    for (order_idx, &page_idx) in pages.iter().enumerate() {
        let path = numbered_export_filename(&base_stem, order_idx, page_idx, kind.extension());
        let (cmd, params) = command_and_params_for_pages(kind, &path, Some(&[page_idx]));
        if let Err(err) = app.session.execute(cmd, &params) {
            return set_export_error(app, err);
        }
    }
    app.session.last_export_status = Some(format!(
        "Exported {} separate {} files in selection order.",
        pages.len(),
        kind.extension()
    ));
    app.view.export_feedback = None;
    true
}

fn trigger_export_or_save(
    app: &mut PaperCraftApp,
    kind: FileDialogKind,
    ctx: &egui::Context,
) -> bool {
    let page_count = app.session.doc.page_count().max(1);
    let sidebar_target = app
        .view
        .export_target_pages
        .as_deref()
        .map(|raw| sanitize_export_pages(raw, page_count))
        .filter(|v| !v.is_empty());
    let resolved = resolve_scope_for_kind(app, kind, page_count, sidebar_target.as_deref());
    if let Some(err) = resolved.error {
        return set_export_error(app, err);
    }
    let target_pages = resolved.pages.filter(|v| !v.is_empty());

    let separate_pages: Option<Vec<usize>> = if !supports_page_scope(kind) {
        None
    } else if matches!(kind, FileDialogKind::Png | FileDialogKind::Svg)
        && target_pages.as_ref().is_some_and(|p| p.len() > 1)
    {
        // Raster and single-page vector formats cannot combine pages into one output file.
        target_pages.clone()
    } else if app.view.export_separate_files {
        Some(
            target_pages
                .clone()
                .unwrap_or_else(|| (0..page_count).collect()),
        )
    } else {
        None
    };

    if kind == FileDialogKind::Pdf {
        return trigger_async_or_headless_pdf_export(app, target_pages, separate_pages, ctx);
    }

    if kind == FileDialogKind::Package {
        let started_or_done = app.trigger_export_package_dialog_with_ctx(Some(ctx));
        if app.is_blocking_transfer_active() {
            return false;
        }
        if !started_or_done && let Some(err) = app.view.pdf_import_error.clone() {
            return set_export_error(app, err);
        }
        return started_or_done;
    }

    if kind != FileDialogKind::Package
        && let Some(pages) = separate_pages
        && pages.len() > 1
    {
        return export_pages_separately(app, kind, &pages);
    }

    let default_name = if kind == FileDialogKind::Package {
        "PaperCraft_Complete_Package.pcraftpkg".to_string()
    } else {
        title_to_default_filename(&app.session.doc.title, kind.extension())
    };
    if let Some(pick_choice) = app
        .hooks
        .pick_save_path
        .as_mut()
        .map(|pick_save| pick_save(kind, &default_name))
    {
        let Some(path) = pick_choice else {
            let msg = "Export cancelled.".to_string();
            app.session.last_export_status = Some(msg.clone());
            app.view.export_feedback = Some((false, msg));
            return false;
        };
        let (cmd, params) =
            command_and_params_for_pages(kind, &path.to_string_lossy(), target_pages.as_deref());
        if let Err(err) = app.session.execute(cmd, &params) {
            return set_export_error(app, err);
        }
        app.view.export_feedback = None;
        return true;
    }

    if app.hooks.save_bytes_dialog.is_some() {
        let bytes_res = export_bytes_for_pages(&mut app.session, kind, target_pages.as_deref());
        return match bytes_res {
            Ok(bytes) => {
                if bytes.is_empty() {
                    return set_export_error(app, "Export produced empty data (0 bytes).");
                }
                if let Some(save_bytes) = app.hooks.save_bytes_dialog.as_mut() {
                    save_bytes(kind, &default_name, bytes);
                }
                app.view.export_feedback = None;
                true
            }
            Err(err) => set_export_error(app, err),
        };
    }

    let path = export_target_with_ext(&app.view.export_path_stem, kind.extension());
    let (cmd, params) = command_and_params_for_pages(kind, &path, target_pages.as_deref());
    if let Err(err) = app.session.execute(cmd, &params) {
        return set_export_error(app, err);
    }
    app.view.export_feedback = None;
    true
}

fn trigger_async_or_headless_pdf_export(
    app: &mut PaperCraftApp,
    target_pages: Option<Vec<usize>>,
    separate_pages: Option<Vec<usize>>,
    ctx: &egui::Context,
) -> bool {
    let default_name =
        title_to_default_filename(&app.session.doc.title, FileDialogKind::Pdf.extension());
    let separate_list = separate_pages.filter(|pages| pages.len() > 1);

    if let Some(pick_choice) = app
        .hooks
        .pick_save_path
        .as_mut()
        .map(|pick_save| pick_save(FileDialogKind::Pdf, &default_name))
    {
        let Some(path) = pick_choice else {
            let msg = "Export cancelled.".to_string();
            app.session.last_export_status = Some(msg.clone());
            app.view.export_feedback = Some((false, msg));
            return false;
        };
        #[cfg(not(target_arch = "wasm32"))]
        {
            let res = if let Some(pages) = separate_list {
                app.start_desktop_pdf_export(path, Some(pages), true, ctx.clone())
            } else {
                app.start_desktop_pdf_export(path, target_pages, false, ctx.clone())
            };
            if let Err(err) = res {
                return set_export_error(app, err);
            }
            return false;
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = (path, ctx);
        }
    }

    if app.hooks.save_bytes_dialog.is_some() {
        let res = if let Some(pages) = separate_list {
            let title_stem = title_to_default_filename(&app.session.doc.title, "");
            app.start_chunked_pdf_export_separate(title_stem, pages, ctx)
        } else {
            app.start_chunked_pdf_export_single(default_name, target_pages.as_deref(), ctx)
        };
        if let Err(err) = res {
            return set_export_error(app, err);
        }
        return false;
    }

    if let Some(pages) = separate_list {
        return export_pages_separately(app, FileDialogKind::Pdf, &pages);
    }
    let path = export_target_with_ext(&app.view.export_path_stem, FileDialogKind::Pdf.extension());
    let (cmd, params) =
        command_and_params_for_pages(FileDialogKind::Pdf, &path, target_pages.as_deref());
    if let Err(err) = app.session.execute(cmd, &params) {
        return set_export_error(app, err);
    }
    app.view.export_feedback = None;
    true
}

const fn command_for_kind(kind: FileDialogKind) -> &'static str {
    match kind {
        FileDialogKind::Pdf => "export.pdf",
        FileDialogKind::Svg => "export.svg",
        FileDialogKind::Png => "export.png",
        FileDialogKind::Pcraft => "notebook.save",
        FileDialogKind::Package => "package.export",
        FileDialogKind::StickerPack => "element.exportPack",
        FileDialogKind::Text => "text.export",
    }
}

fn format_scope_label(
    option: ExportOption,
    page_count: usize,
    active_num: usize,
    page_scope: ExportPageScope,
    resolved: &ResolvedExportScope,
    annotated_count: usize,
    separate_files: bool,
) -> String {
    let kind = match option {
        ExportOption::Format(FileDialogKind::Package) => {
            return "All saves & notebooks".to_string();
        }
        ExportOption::Format(FileDialogKind::Pcraft) => return "Full notebook".to_string(),
        ExportOption::Format(FileDialogKind::StickerPack) => return "Sticker pack".to_string(),
        ExportOption::Format(FileDialogKind::Text) => return "Text file".to_string(),
        ExportOption::Format(kind) => Some(kind),
        ExportOption::Print => None,
    };
    let image_format = matches!(kind, Some(FileDialogKind::Png | FileDialogKind::Svg));
    let split = separate_files && kind == Some(FileDialogKind::Pdf);

    if page_count > 1 {
        match page_scope {
            ExportPageScope::SidebarSelection => {
                if let Some(pages) = resolved.pages.as_deref() {
                    if pages.len() == 1 {
                        return format!("Page {}", pages[0] + 1);
                    }
                    if split || image_format {
                        return format!("{} separate files", pages.len());
                    }
                    return format!("{} selected pages", pages.len());
                }
            }
            ExportPageScope::CurrentPage => return format!("Page {active_num}"),
            ExportPageScope::AnnotatedOnly => {
                if annotated_count == 0 {
                    return "No annotated pages".to_string();
                }
                if (split || image_format) && annotated_count > 1 {
                    return format!("{annotated_count} separate files");
                }
                return if annotated_count == 1 {
                    "1 annotated page".to_string()
                } else {
                    format!("{annotated_count} annotated pages")
                };
            }
            ExportPageScope::PageRange => {
                if let Some(pages) = resolved.pages.as_deref() {
                    if pages.len() == 1 {
                        return format!("Page {}", pages[0] + 1);
                    }
                    if split || image_format {
                        return format!("{} separate files", pages.len());
                    }
                    return format!("{} pages in range", pages.len());
                }
                return "Invalid range".to_string();
            }
            ExportPageScope::AllPages if image_format => {
                return format!("{page_count} separate files");
            }
            ExportPageScope::AllPages => {}
        }
    }

    if split && page_count > 1 {
        return format!("{page_count} separate files");
    }
    if option == ExportOption::Print || kind == Some(FileDialogKind::Pdf) {
        if page_count == 1 {
            "1 page".to_string()
        } else {
            format!("All {page_count} pages")
        }
    } else {
        format!("Page {active_num}")
    }
}

pub(crate) fn draw_scope_pill(
    ui: &mut egui::Ui,
    label: &str,
    selected: bool,
    enabled: bool,
    t: &Tokens,
) -> egui::Response {
    let fg_rest = if !enabled {
        t.text_muted.gamma_multiply(0.55)
    } else if selected {
        t.accent
    } else {
        t.text_muted
    };
    let med_galley = crate::theme::layout_button_label(ui.painter(), label, 12.5, fg_rest);
    let reg_galley = ui.painter().layout_no_wrap(
        label.to_string(),
        crate::theme::ui_regular_font(12.5),
        fg_rest,
    );
    let width = (med_galley.size().x + 20.0).ceil();
    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 28.0), sense);
    if ui.is_rect_visible(rect) {
        let select_t =
            crate::motion::select_factor(ui.ctx(), resp.id.with("sel"), enabled && selected);
        let hover_t = crate::motion::hover_factor(
            ui.ctx(),
            resp.id.with("hov"),
            enabled && resp.hovered() && !selected,
        );
        let press_t = crate::motion::press_factor(
            ui.ctx(),
            resp.id.with("prs"),
            enabled && resp.is_pointer_button_down_on(),
        );
        let draw_rect = rect.shrink(0.35 * press_t);
        if hover_t > 0.02 || press_t > 0.02 {
            let intensity = ((hover_t + press_t * 0.45).clamp(0.0, 1.0)) * (1.0 - select_t);
            if intensity > 0.01 {
                let hov_fill = if t.is_dark {
                    egui::Color32::from_white_alpha((14.0 * intensity).round() as u8)
                } else {
                    egui::Color32::from_black_alpha((10.0 * intensity).round() as u8)
                };
                crate::squircle::paint_squircle_filled(ui.painter(), draw_rect, 8.0, hov_fill);
            }
        }
        if select_t > 0.01 {
            let rim = if t.is_dark {
                egui::Color32::from_white_alpha((18.0 * select_t).round() as u8)
            } else {
                t.surface_rim().gamma_multiply(0.55 * select_t)
            };
            crate::squircle::paint_squircle_surface(
                ui.painter(),
                draw_rect,
                crate::squircle::SquircleSurface {
                    fill: t.segmented_pill_bg().gamma_multiply(select_t),
                    stroke: Stroke::new(0.75, rim),
                    corner_radius: 8,
                    shadow: Some(t.segmented_pill_shadow(select_t * (1.0 - press_t * 0.7))),
                },
            );
        }
        let fg = if !enabled {
            t.text_muted.gamma_multiply(0.55)
        } else {
            let rest_fg = crate::motion::lerp_color(t.text_muted, t.text, hover_t);
            crate::motion::lerp_color(rest_fg, t.accent, select_t)
        };
        let active_galley = if select_t >= 0.5 {
            med_galley
        } else {
            reg_galley
        };
        let text_pos = egui::emath::GuiRounding::round_ui(egui::pos2(
            draw_rect.center().x - active_galley.size().x * 0.5,
            draw_rect.center().y - active_galley.size().y * 0.5,
        ));
        ui.painter()
            .galley_with_override_text_color(text_pos, active_galley, fg);
    }
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    resp.on_hover_cursor(if enabled {
        egui::CursorIcon::PointingHand
    } else {
        egui::CursorIcon::Default
    })
}

fn draw_page_scope_pills(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    page_count: usize,
    active_num: usize,
    annotated_count: usize,
    sidebar_target: Option<&[usize]>,
    t: &Tokens,
) {
    let multi_page = page_count > 1;
    crate::squircle::SquircleFrame::new()
        .fill(t.segmented_track_bg())
        .stroke(Stroke::NONE)
        .corner_radius(10)
        .inner_margin(Margin::same(3))
        .show(ui, |ui| {
            let draw_pills = |ui: &mut egui::Ui, app: &mut PaperCraftApp| {
                let all_label = format!("All ({page_count})");
                if draw_scope_pill(
                    ui,
                    &all_label,
                    app.view.export_page_scope == ExportPageScope::AllPages || !multi_page,
                    true,
                    t,
                )
                .clicked()
                {
                    app.view.export_page_scope = ExportPageScope::AllPages;
                    app.view.export_feedback = None;
                }
                let current_label = format!("Current ({active_num})");
                if draw_scope_pill(
                    ui,
                    &current_label,
                    multi_page && app.view.export_page_scope == ExportPageScope::CurrentPage,
                    multi_page,
                    t,
                )
                .clicked()
                {
                    app.view.export_page_scope = ExportPageScope::CurrentPage;
                    app.view.export_feedback = None;
                }
                let ann_label = format!("Annotated ({annotated_count})");
                let ann_resp = draw_scope_pill(
                    ui,
                    &ann_label,
                    multi_page && app.view.export_page_scope == ExportPageScope::AnnotatedOnly,
                    multi_page && annotated_count > 0,
                    t,
                )
                .on_disabled_hover_text("No pages have annotations yet.");
                if ann_resp.clicked() && multi_page && annotated_count > 0 {
                    app.view.export_page_scope = ExportPageScope::AnnotatedOnly;
                    app.view.export_feedback = None;
                }
                if draw_scope_pill(
                    ui,
                    "Range",
                    multi_page && app.view.export_page_scope == ExportPageScope::PageRange,
                    multi_page,
                    t,
                )
                .clicked()
                {
                    app.view.export_page_scope = ExportPageScope::PageRange;
                    app.view.export_feedback = None;
                }
                if let Some(pages) = sidebar_target
                    && multi_page
                {
                    let sel_label = format!("Selected ({})", pages.len());
                    if draw_scope_pill(
                        ui,
                        &sel_label,
                        app.view.export_page_scope == ExportPageScope::SidebarSelection,
                        true,
                        t,
                    )
                    .clicked()
                    {
                        app.view.export_page_scope = ExportPageScope::SidebarSelection;
                        app.view.export_feedback = None;
                    }
                }
            };

            if ui.available_width() >= 340.0 {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
                    draw_pills(ui, app);
                });
            } else {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
                    draw_pills(ui, app);
                });
            }
        });
}

pub(crate) fn draw_options_divider(ui: &mut egui::Ui, t: &Tokens) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 1.0), Sense::hover());
    ui.painter().hline(
        rect.x_range(),
        rect.center().y,
        Stroke::new(1.0, t.hairline()),
    );
}

fn draw_page_range_input(app: &mut PaperCraftApp, ui: &mut egui::Ui, width: f32) {
    let edit = egui::TextEdit::singleline(&mut app.view.export_page_range_draft)
        .id(egui::Id::unique("papercraft_export_page_range_input"))
        .font(egui::TextStyle::Monospace)
        .hint_text("e.g. 1-3, 5")
        .desired_width(width.max(120.0));
    let edit_resp = ui.add(edit);
    crate::record_text_edit_snapshot(
        ui.ctx(),
        &edit_resp,
        &app.view.export_page_range_draft,
        false,
        false,
    );
}

fn draw_scope_selector_grid_row(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    page_count: usize,
    resolved: &ResolvedExportScope,
    sidebar_target: Option<&[usize]>,
    t: &Tokens,
) {
    let active_num = app.session.doc.active_page_index() + 1;
    let inner_w = ui.available_width();
    if inner_w >= 460.0 {
        const LABEL_COL_W: f32 = 116.0;
        const COL_GAP: f32 = 12.0;
        const ROW_H: f32 = 34.0;
        let (row_rect, _) = ui.allocate_exact_size(Vec2::new(inner_w, ROW_H), Sense::hover());
        let left_rect = egui::Rect::from_min_size(row_rect.min, Vec2::new(LABEL_COL_W, ROW_H));
        let right_rect = egui::Rect::from_min_max(
            pos2(row_rect.left() + LABEL_COL_W + COL_GAP, row_rect.top()),
            row_rect.max,
        );
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(left_rect)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
            |ui| {
                ui.label(
                    RichText::new("Page Selection")
                        .size(12.5)
                        .color(t.text_muted),
                );
            },
        );
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(right_rect)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
            |ui| {
                draw_page_scope_pills(
                    app,
                    ui,
                    page_count,
                    active_num,
                    resolved.annotated_count,
                    sidebar_target,
                    t,
                );
            },
        );
    } else {
        ui.label(
            RichText::new("Page Selection")
                .size(12.5)
                .color(t.text_muted),
        );
        draw_page_scope_pills(
            app,
            ui,
            page_count,
            active_num,
            resolved.annotated_count,
            sidebar_target,
            t,
        );
    }
}

fn draw_page_range_grid_row(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    page_count: usize,
    resolved: &ResolvedExportScope,
    t: &Tokens,
) {
    let inner_w = ui.available_width();
    if inner_w >= 390.0 {
        const INPUT_COL_W: f32 = 180.0;
        const COL_GAP: f32 = 16.0;
        const ROW_H: f32 = 28.0;
        let label_col_w = (inner_w - INPUT_COL_W - COL_GAP).max(120.0);
        let (row_rect, _) = ui.allocate_exact_size(Vec2::new(inner_w, ROW_H), Sense::hover());
        let left_rect = egui::Rect::from_min_size(row_rect.min, Vec2::new(label_col_w, ROW_H));
        let right_rect = egui::Rect::from_min_size(
            pos2(row_rect.right() - INPUT_COL_W, row_rect.top()),
            Vec2::new(INPUT_COL_W, ROW_H),
        );
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(left_rect)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
            |ui| {
                ui.label(
                    RichText::new("Page numbers or ranges")
                        .size(11.0)
                        .color(t.text_muted),
                );
            },
        );
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(right_rect)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
            |ui| {
                draw_page_range_input(app, ui, INPUT_COL_W);
            },
        );
    } else {
        ui.label(
            RichText::new("Page numbers or ranges")
                .size(11.0)
                .color(t.text_muted),
        );
        draw_page_range_input(app, ui, inner_w);
    }

    if let Some(ref err) = resolved.error {
        ui.add(egui::Label::new(RichText::new(err).size(11.0).color(t.danger_fg)).wrap());
    } else if let Some(ref pages) = resolved.pages {
        let msg = if pages.len() == 1 {
            format!("1 page selected (Page {}).", pages[0] + 1)
        } else {
            format!("{} pages selected (out of {page_count}).", pages.len())
        };
        ui.add(egui::Label::new(RichText::new(msg).size(11.0).color(t.text_muted)).wrap());
    }
}

fn draw_separate_files_grid_row(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    option: ExportOption,
    resolved: &ResolvedExportScope,
    page_count: usize,
    t: &Tokens,
) {
    let scope_supported = is_document_section_option(option);
    let split_count = resolved.pages.as_deref().map_or(page_count, <[usize]>::len);
    let can_split = split_count > 1;
    let force_separate_image = matches!(
        option,
        ExportOption::Format(FileDialogKind::Png | FileDialogKind::Svg)
    ) && can_split;
    let is_print = option == ExportOption::Print;

    let mut checked = if is_print {
        false
    } else if force_separate_image {
        true
    } else {
        app.view.export_separate_files
    };
    let can_toggle_separate = scope_supported && !is_print && can_split && !force_separate_image;
    let hint = if is_print {
        "Prints selected pages in order through your system print dialog."
    } else if !scope_supported {
        "Page selection is available for PDF, PNG, and SVG exports."
    } else if force_separate_image {
        "Image formats save each selected page as its own numbered file."
    } else if !can_split {
        "Exports the selected single page."
    } else if checked {
        "Saves each selected page as an individual numbered file."
    } else {
        "Combines selected pages into a single file in selection order."
    };

    let row_w = ui.available_width();
    let row_h = if row_w >= 420.0 { 42.0 } else { 58.0 };
    let resp = crate::icons::toggle_switch_row_detailed(
        ui,
        "export_separate_files_switch",
        crate::icons::ToggleSwitchRowSpec {
            label: "Export pages as separate files",
            subtitle: Some(hint),
            tooltip: "Export each page separately or combine pages in selection order",
            enabled: can_toggle_separate,
            min_height: row_h,
        },
        &mut checked,
        t,
    );
    if can_toggle_separate && resp.changed() {
        app.view.export_separate_files = checked;
        app.view.export_feedback = None;
    }
}

fn draw_page_scope_options(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    page_count: usize,
    sidebar_target: Option<&[usize]>,
    t: &Tokens,
) {
    let option = active_export_option(app);
    let scope_supported = is_document_section_option(option);
    let resolved = resolve_scope_for_option(app, option, page_count, sidebar_target);

    egui::Frame::NONE
        .fill(t.panel_bg)
        .corner_radius(10.0)
        .inner_margin(Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 7.0;

            draw_scope_selector_grid_row(app, ui, page_count, &resolved, sidebar_target, t);

            if scope_supported
                && page_count > 1
                && app.view.export_page_scope == ExportPageScope::PageRange
            {
                ui.add_space(3.0);
                draw_options_divider(ui, t);
                ui.add_space(3.0);
                draw_page_range_grid_row(app, ui, page_count, &resolved, t);
            }

            let show_sidebar_order = scope_supported
                && (matches!(
                    option,
                    ExportOption::Format(FileDialogKind::Png | FileDialogKind::Svg)
                ) || app.view.export_page_scope == ExportPageScope::SidebarSelection);
            if show_sidebar_order && let Some(pages) = sidebar_target {
                let summary = if pages.len() == 1 {
                    format!("Selected page: Page {}", pages[0] + 1)
                } else {
                    let order = pages
                        .iter()
                        .map(|idx| format!("Page {}", idx + 1))
                        .collect::<Vec<_>>()
                        .join(" → ");
                    format!("Selection order ({}): {order}", pages.len())
                };
                ui.add(
                    egui::Label::new(RichText::new(summary).size(11.0).strong().color(t.accent))
                        .wrap(),
                );
            }

            ui.add_space(3.0);
            draw_options_divider(ui, t);
            ui.add_space(3.0);

            draw_separate_files_grid_row(app, ui, option, &resolved, page_count, t);
        });
}

fn draw_print_progress_card(ui: &mut egui::Ui, progress: &PrintProgressView, t: &Tokens) {
    let title = if progress.cancelling {
        "Cancelling print…"
    } else if progress.phase == PrintPhase::SendingToPrinter {
        "Printing…"
    } else {
        "Preparing print…"
    };
    let total = progress.pages_total.max(1);
    let done = progress.pages_done.min(total);
    let subtitle = if progress.cancelling {
        "Stopping active print job…".to_string()
    } else if progress.phase == PrintPhase::SendingToPrinter {
        let cur = (done + 1).min(total);
        format!("Sending page {cur} of {total} to system printer…")
    } else {
        let cur = (done + 1).min(total);
        format!("Preparing page {cur} of {total}…")
    };
    let fraction = (done as f32 / total as f32).clamp(0.0, 1.0);

    egui::Frame::NONE
        .fill(t.panel_bg)
        .stroke(Stroke::new(1.0, t.accent.gamma_multiply(0.5)))
        .corner_radius(10.0)
        .inner_margin(Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 6.0;
            ui.horizontal(|ui| {
                ui.label(RichText::new(title).size(12.5).strong().color(t.text));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("{done} / {total}"))
                            .size(11.5)
                            .color(t.text_muted),
                    );
                });
            });
            ui.add(
                egui::ProgressBar::new(fraction)
                    .desired_width(ui.available_width())
                    .desired_height(6.0)
                    .fill(t.accent),
            );
            ui.label(RichText::new(subtitle).size(11.0).color(t.text_muted));
        });
}

fn draw_pdf_export_progress_card(ui: &mut egui::Ui, progress: &PdfExportProgressView, t: &Tokens) {
    let title = if progress.cancelling {
        "Cancelling export…"
    } else {
        "Exporting PDF…"
    };
    let subtitle = if progress.separate_files {
        let total = progress.file_total.max(1);
        let cur = (progress.file_index + 1).min(total);
        format!("Saving file {cur} of {total}…")
    } else if progress.pages_done >= progress.pages_total && progress.pages_total > 0 {
        "Finalizing PDF…".to_string()
    } else {
        let total = progress.pages_total.max(1);
        let cur = (progress.pages_done + 1).min(total);
        format!("Processing page {cur} of {total}…")
    };
    let fraction = if progress.pages_total == 0 {
        1.0
    } else {
        (progress.pages_done as f32 / progress.pages_total as f32).clamp(0.0, 1.0)
    };

    egui::Frame::NONE
        .fill(t.panel_bg)
        .stroke(Stroke::new(1.0, t.accent.gamma_multiply(0.5)))
        .corner_radius(10.0)
        .inner_margin(Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 6.0;
            ui.horizontal(|ui| {
                ui.label(RichText::new(title).size(13.0).color(t.text));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!(
                            "{} / {}",
                            progress.pages_done.min(progress.pages_total),
                            progress.pages_total.max(1)
                        ))
                        .size(12.5)
                        .color(t.text_muted),
                    );
                });
            });
            ui.add(
                egui::ProgressBar::new(fraction)
                    .desired_width(ui.available_width())
                    .desired_height(6.0)
                    .fill(t.accent),
            );
            ui.label(RichText::new(subtitle).size(12.0).color(t.text_muted));
        });
}

fn draw_section_heading(ui: &mut egui::Ui, title: &str, subtitle: &str, t: &Tokens) {
    if ui.available_width() >= 440.0 {
        ui.horizontal(|ui| {
            ui.label(crate::theme::ui_heading(title, 13.5, t.text));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(RichText::new(subtitle).size(12.0).color(t.text_muted));
            });
        });
    } else {
        ui.label(crate::theme::ui_heading(title, 13.5, t.text));
        ui.add(egui::Label::new(RichText::new(subtitle).size(12.0).color(t.text_muted)).wrap());
    }
    ui.add_space(8.0);
}

fn paint_format_card_base(
    ui: &egui::Ui,
    rect: egui::Rect,
    resp: &egui::Response,
    selected: bool,
    t: &Tokens,
) -> f32 {
    let hover_t = hover_factor(ui.ctx(), resp.id.with("hov"), resp.hovered());
    let selected_t = crate::motion::select_factor(ui.ctx(), resp.id.with("sel"), selected);
    let press_t = crate::motion::press_factor(
        ui.ctx(),
        resp.id.with("prs"),
        resp.is_pointer_button_down_on(),
    );
    let idle_fill = lerp_color(
        t.panel_bg,
        t.toolbar_bg,
        (hover_t * 0.7 + press_t * 0.3).clamp(0.0, 1.0),
    );
    let fill = lerp_color(idle_fill, t.toolbar_bg, selected_t);
    let border = lerp_color(t.border, t.accent, selected_t);
    ui.painter().rect(
        rect,
        CornerRadius::same(9),
        fill,
        Stroke::new(1.0 + selected_t * 0.5, border),
        StrokeKind::Inside,
    );
    selected_t
}

fn extension_badge_metrics(
    ui: &egui::Ui,
    spec: ExportFormatSpec,
    selected_t: f32,
    t: &Tokens,
) -> (std::sync::Arc<egui::Galley>, Vec2, egui::Color32) {
    let color = lerp_color(t.text_muted, t.accent, selected_t);
    let galley = ui.painter().layout_no_wrap(
        spec.extension_tag.to_string(),
        crate::theme::ui_regular_font(11.0),
        color,
    );
    (
        galley.clone(),
        Vec2::new(galley.size().x + 12.0, galley.size().y + 6.0),
        color,
    )
}

fn paint_extension_badge(
    ui: &egui::Ui,
    rect: egui::Rect,
    galley: std::sync::Arc<egui::Galley>,
    color: egui::Color32,
    selected_t: f32,
    t: &Tokens,
) {
    ui.painter().rect_filled(
        rect,
        CornerRadius::same(5),
        lerp_color(t.field_bg, t.accent_soft, selected_t),
    );
    ui.painter().galley(
        pos2(
            rect.center().x - galley.size().x * 0.5,
            rect.center().y - galley.size().y * 0.5,
        ),
        galley,
        color,
    );
}

fn draw_document_format_card(
    ui: &mut egui::Ui,
    spec: ExportFormatSpec,
    width: f32,
    height: f32,
    selected: bool,
    t: &Tokens,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), spec.label));
    if ui.is_rect_visible(rect) {
        let selected_t = paint_format_card_base(ui, rect, &resp, selected, t);
        let accent = lerp_color(t.text_muted, t.accent, selected_t);
        let icon_rect = egui::Rect::from_min_size(
            pos2(rect.left() + 14.0, rect.top() + 14.0),
            Vec2::splat(23.0),
        );
        paint_icon(ui.painter(), icon_rect, spec.icon, accent);

        let (ext_galley, badge_size, ext_color) = extension_badge_metrics(ui, spec, selected_t, t);
        let badge_rect = egui::Rect::from_min_size(
            pos2(rect.right() - 12.0 - badge_size.x, rect.top() + 13.0),
            badge_size,
        );
        paint_extension_badge(ui, badge_rect, ext_galley, ext_color, selected_t, t);

        let text_width = (rect.width() - 28.0).max(48.0);
        let title =
            crate::library_folders::truncated_galley(ui, spec.label, 12.5, t.text, text_width);
        let description = crate::library_folders::truncated_galley(
            ui,
            spec.description,
            10.5,
            t.text_muted,
            text_width,
        );
        ui.painter()
            .galley(pos2(rect.left() + 14.0, rect.top() + 54.0), title, t.text);
        ui.painter().galley(
            pos2(rect.left() + 14.0, rect.top() + 76.0),
            description,
            t.text_muted,
        );
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(spec.tooltip)
}

fn draw_archive_format_card(
    ui: &mut egui::Ui,
    spec: ExportFormatSpec,
    width: f32,
    selected: bool,
    t: &Tokens,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 72.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), spec.label));
    if ui.is_rect_visible(rect) {
        let selected_t = paint_format_card_base(ui, rect, &resp, selected, t);
        let accent = lerp_color(t.text_muted, t.accent, selected_t);
        let icon_rect = egui::Rect::from_center_size(
            pos2(rect.left() + 26.0, rect.center().y),
            Vec2::splat(23.0),
        );
        paint_icon(ui.painter(), icon_rect, spec.icon, accent);

        let (ext_galley, badge_size, ext_color) = extension_badge_metrics(ui, spec, selected_t, t);
        let badge_rect = egui::Rect::from_min_size(
            pos2(
                rect.right() - 12.0 - badge_size.x,
                rect.center().y - badge_size.y * 0.5,
            ),
            badge_size,
        );
        let text_x = rect.left() + 48.0;
        let badge_text_width = badge_rect.left() - text_x - 10.0;
        let show_badge = badge_text_width >= 40.0;
        if show_badge {
            paint_extension_badge(ui, badge_rect, ext_galley, ext_color, selected_t, t);
        }
        let text_width = if show_badge {
            badge_text_width
        } else {
            rect.right() - 12.0 - text_x
        }
        .max(24.0);
        let title =
            crate::library_folders::truncated_galley(ui, spec.label, 12.5, t.text, text_width);
        let description = crate::library_folders::truncated_galley(
            ui,
            spec.description,
            10.5,
            t.text_muted,
            text_width,
        );
        ui.painter()
            .galley(pos2(text_x, rect.top() + 14.0), title, t.text);
        ui.painter()
            .galley(pos2(text_x, rect.top() + 38.0), description, t.text_muted);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(spec.tooltip)
}

fn draw_document_format_grid(
    ui: &mut egui::Ui,
    active_option: ExportOption,
    chosen_option: &mut Option<ExportOption>,
    t: &Tokens,
) {
    let width = ui.available_width();
    let doc_specs: Vec<ExportFormatSpec> = EXPORT_FORMATS
        .iter()
        .copied()
        .filter(|spec| is_document_section_option(spec.option))
        .collect();
    if width >= 520.0 {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            let count = doc_specs.len().max(1) as f32;
            let total_gaps = 12.0 * (count - 1.0);
            let card_width = ((width - total_gaps) / count).max(116.0);
            for spec in &doc_specs {
                if draw_document_format_card(
                    ui,
                    *spec,
                    card_width,
                    104.0,
                    active_option == spec.option,
                    t,
                )
                .clicked()
                {
                    *chosen_option = Some(spec.option);
                }
            }
        });
    } else if width >= 360.0 {
        let card_width = ((width - 12.0) * 0.5).max(140.0);
        for (row_idx, pair) in doc_specs.chunks(2).enumerate() {
            if row_idx > 0 {
                ui.add_space(10.0);
            }
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                for spec in pair {
                    if draw_document_format_card(
                        ui,
                        *spec,
                        card_width,
                        96.0,
                        active_option == spec.option,
                        t,
                    )
                    .clicked()
                    {
                        *chosen_option = Some(spec.option);
                    }
                }
            });
        }
    } else {
        for spec in &doc_specs {
            if draw_document_format_card(ui, *spec, width, 92.0, active_option == spec.option, t)
                .clicked()
            {
                *chosen_option = Some(spec.option);
            }
            ui.add_space(8.0);
        }
    }
}

fn draw_archive_format_grid(
    ui: &mut egui::Ui,
    active_option: ExportOption,
    chosen_option: &mut Option<ExportOption>,
    t: &Tokens,
) {
    let width = ui.available_width();
    if width >= 440.0 {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            let card_width = ((width - 12.0) * 0.5).max(160.0);
            for spec in EXPORT_FORMATS
                .iter()
                .copied()
                .filter(|spec| !is_document_section_option(spec.option))
            {
                if draw_archive_format_card(ui, spec, card_width, active_option == spec.option, t)
                    .clicked()
                {
                    *chosen_option = Some(spec.option);
                }
            }
        });
    } else {
        for spec in EXPORT_FORMATS
            .iter()
            .copied()
            .filter(|spec| !is_document_section_option(spec.option))
        {
            if draw_archive_format_card(ui, spec, width, active_option == spec.option, t).clicked()
            {
                *chosen_option = Some(spec.option);
            }
            ui.add_space(8.0);
        }
    }
}

pub(crate) fn draw_feedback_banner(ui: &mut egui::Ui, is_error: bool, message: &str, t: &Tokens) {
    let (fill, border, fg, icon) = if is_error {
        (t.danger_bg, t.danger_border, t.danger_fg, Icon::AlertCircle)
    } else {
        (t.toolbar_bg, t.border, t.text_muted, Icon::Info)
    };
    egui::Frame::NONE
        .fill(fill)
        .stroke(Stroke::new(1.0, border))
        .corner_radius(8.0)
        .inner_margin(Margin::symmetric(10, 7))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 7.0;
                let (icon_rect, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
                paint_icon(ui.painter(), icon_rect, icon, fg);
                ui.add(egui::Label::new(RichText::new(message).size(11.5).color(fg)).wrap());
            });
        });
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::{PlatformHooks, modal};
    use papercraft_doc::UiTheme;
    use papercraft_engine::Session;
    use std::cell::RefCell;
    use std::rc::Rc;

    fn run_modal_frame(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        events: Vec<egui::Event>,
    ) -> Vec<egui::epaint::ClippedShape> {
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 800.0),
            )),
            events,
            ..Default::default()
        };
        let out = ctx.run_ui(raw, |ui| {
            crate::theme::apply_visuals(ui.ctx(), app.session.prefs.theme);
            modal::show(app, ui);
        });
        let shapes = out.shapes.clone();
        out.drop_without_applying_deltas();
        shapes
    }

    fn find_text_rects(
        shapes: &[egui::epaint::ClippedShape],
        label: &str,
    ) -> Vec<(egui::Rect, egui::Rect)> {
        fn visit(
            shape: &egui::epaint::Shape,
            clip: egui::Rect,
            label: &str,
            out: &mut Vec<(egui::Rect, egui::Rect)>,
        ) {
            match shape {
                egui::epaint::Shape::Text(text) if text.galley.text() == label => {
                    out.push((text.visual_bounding_rect(), clip));
                }
                egui::epaint::Shape::Vec(items) => {
                    for item in items {
                        visit(item, clip, label, out);
                    }
                }
                _ => {}
            }
        }
        let mut out = Vec::new();
        for clipped in shapes {
            visit(&clipped.shape, clipped.clip_rect, label, &mut out);
        }
        out
    }

    fn export_cta_rect(shapes: &[egui::epaint::ClippedShape]) -> egui::Rect {
        let rects: Vec<egui::Rect> = [
            "Export PDF",
            "Export PNG",
            "Export SVG",
            "Export .pcraft",
            "Export Package",
            "Print",
        ]
        .iter()
        .flat_map(|label| find_text_rects(shapes, label))
        .map(|(rect, _)| rect)
        .collect();
        rects.into_iter().next().unwrap()
    }

    fn click_events(pos: egui::Pos2) -> Vec<egui::Event> {
        vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ]
    }

    #[test]
    fn export_modal_renders_clean_format_options_and_scope_in_light_and_dark() {
        let mut app = PaperCraftApp::default();
        let _ = app.session.execute("page.add", &json!({}));
        let _ = app.session.execute("page.add", &json!({}));
        let _ = app.session.execute("page.select", &json!({ "index": 1 }));
        assert_eq!(app.view.export_format, FileDialogKind::Pdf);

        for theme in [UiTheme::Light, UiTheme::Dark] {
            let theme_name = match theme {
                UiTheme::Light => "Light",
                UiTheme::Dark => "Dark",
            };
            app.session
                .execute("theme.set", &json!({ "theme": theme_name }))
                .unwrap();
            let ctx = egui::Context::default();
            modal::open(&mut app, ActiveModal::Export);
            let mut last_shapes = Vec::new();
            for _ in 0..5 {
                last_shapes = run_modal_frame(&ctx, &mut app, Vec::new());
            }

            for label in [
                "Export Notebook",
                "Quick Notes · 3 pages available",
                "Document & Image",
                "Share or print pages",
                "PDF Document",
                "Multi-page vector",
                ".pdf",
                "PNG Image",
                "High-res raster",
                ".png",
                "SVG Vector",
                "Editable strokes",
                ".svg",
                "Print Pages",
                "System",
                "Native print dialog",
                "PaperCraft Archive",
                "Notebook File",
                ".pcraft",
                "Full notebook",
                "Complete Backup",
                ".pcraftpkg",
                "All saves & books",
                "Page Selection",
                "All (3)",
                "Current (2)",
                "Annotated (0)",
                "Range",
                "Quick_Notes.pdf · All 3 pages",
                "Cancel",
                "Export PDF",
            ] {
                let rects = find_text_rects(&last_shapes, label);
                assert!(
                    !rects.is_empty(),
                    "{theme:?} missing expected export text '{label}'"
                );
                for (r, clip) in rects {
                    assert!(
                        r.top() >= clip.top() - 0.5 && r.bottom() <= clip.bottom() + 0.5,
                        "{theme:?} clipped '{label}': {r:?} vs {clip:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn selecting_format_and_clicking_export_saves_and_closes_modal() {
        let captured: Rc<RefCell<Vec<(FileDialogKind, String, usize)>>> =
            Rc::new(RefCell::new(Vec::new()));
        let captured_hook = Rc::clone(&captured);
        let hooks = PlatformHooks {
            save_bytes_dialog: Some(Box::new(move |kind, name, bytes| {
                captured_hook
                    .borrow_mut()
                    .push((kind, name.to_string(), bytes.len()));
            })),
            ..Default::default()
        };
        let mut app = PaperCraftApp::new(Session::default(), hooks);
        let ctx = egui::Context::default();
        modal::open(&mut app, ActiveModal::Export);

        let mut last_shapes = Vec::new();
        for _ in 0..5 {
            last_shapes = run_modal_frame(&ctx, &mut app, Vec::new());
        }

        // Select PNG image row.
        let png_rect = find_text_rects(&last_shapes, "PNG Image")[0].0;
        let shapes_after = run_modal_frame(&ctx, &mut app, click_events(png_rect.center()));
        assert_eq!(app.view.export_format, FileDialogKind::Png);

        // Click Export primary button.
        let export_rect = export_cta_rect(&shapes_after);
        let _ = run_modal_frame(&ctx, &mut app, click_events(export_rect.center()));
        assert_eq!(app.view.active_modal, None);

        let calls = captured.borrow();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].0, FileDialogKind::Png);
        assert!(calls[0].1.ends_with(".png"));
        assert!(calls[0].2 > 0);
    }

    #[test]
    fn cancelled_save_dialog_keeps_modal_open_with_notice_until_format_changes() {
        let hooks = PlatformHooks {
            pick_save_path: Some(Box::new(|_, _| None)),
            ..Default::default()
        };
        let mut app = PaperCraftApp::new(Session::default(), hooks);
        let ctx = egui::Context::default();
        modal::open(&mut app, ActiveModal::Export);

        let mut last_shapes = Vec::new();
        for _ in 0..5 {
            last_shapes = run_modal_frame(&ctx, &mut app, Vec::new());
        }

        let export_rect = export_cta_rect(&last_shapes);
        let _ = run_modal_frame(&ctx, &mut app, click_events(export_rect.center()));
        let shapes = run_modal_frame(&ctx, &mut app, Vec::new());
        assert_eq!(app.view.active_modal, Some(ActiveModal::Export));
        assert!(
            !find_text_rects(&shapes, "Export cancelled.").is_empty(),
            "expected 'Export cancelled.' feedback inside modal"
        );

        // Selecting another format clears the stale cancel notice.
        let svg_rect = find_text_rects(&shapes, "SVG Vector")[0].0;
        let shapes_after = run_modal_frame(&ctx, &mut app, click_events(svg_rect.center()));
        assert_eq!(app.view.export_format, FileDialogKind::Svg);
        assert!(find_text_rects(&shapes_after, "Export cancelled.").is_empty());

        // Clicking Cancel closes without triggering export.
        let cancel_rect = find_text_rects(&shapes_after, "Cancel")[0].0;
        let _ = run_modal_frame(&ctx, &mut app, click_events(cancel_rect.center()));
        assert_eq!(app.view.active_modal, None);
    }

    #[test]
    fn trigger_export_selected_pages_pdf_exports_only_requested_pages() {
        let captured: Rc<RefCell<Vec<(FileDialogKind, String, usize)>>> =
            Rc::new(RefCell::new(Vec::new()));
        let captured_hook = Rc::clone(&captured);
        let hooks = PlatformHooks {
            save_bytes_dialog: Some(Box::new(move |kind, name, bytes| {
                captured_hook
                    .borrow_mut()
                    .push((kind, name.to_string(), bytes.len()));
            })),
            ..Default::default()
        };
        let mut app = PaperCraftApp::new(Session::default(), hooks);
        let _ = app.session.execute("page.add", &json!({}));
        let _ = app.session.execute("page.add", &json!({}));

        trigger_export_selected_pages_pdf(&mut app, &[0, 2]);
        let calls = captured.borrow();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].0, FileDialogKind::Pdf);
        assert!(calls[0].1.ends_with("_selected.pdf"));
        assert!(calls[0].2 > 0);
        assert_eq!(
            app.session.last_export_status.as_deref(),
            Some(format!("Prepared 2-page PDF ({} bytes).", calls[0].2).as_str())
        );
    }

    #[test]
    #[allow(clippy::cognitive_complexity)]
    fn export_modal_supports_single_page_combined_ordered_and_separate_files_exports() {
        type CapturedBytes = Rc<RefCell<Vec<(FileDialogKind, String, Vec<u8>)>>>;
        let captured: CapturedBytes = Rc::new(RefCell::new(Vec::new()));
        let captured_hook = Rc::clone(&captured);
        let hooks = PlatformHooks {
            save_bytes_dialog: Some(Box::new(move |kind, name, bytes| {
                captured_hook
                    .borrow_mut()
                    .push((kind, name.to_string(), bytes));
            })),
            ..Default::default()
        };
        let mut app = PaperCraftApp::new(Session::default(), hooks);
        // Create 3 distinct paper colors across pages 1..3 to verify exact page selection & ordering.
        let _ = app.session.execute("page.add", &json!({}));
        let _ = app.session.execute("page.add", &json!({}));
        let _ = app.session.execute("page.select", &json!({ "index": 0 }));
        let _ = app
            .session
            .execute("page.setTemplate", &json!({ "color": "WarmCream" }));
        let _ = app.session.execute("page.select", &json!({ "index": 2 }));
        let _ = app
            .session
            .execute("page.setTemplate", &json!({ "color": "DarkSlate" }));

        let ctx = egui::Context::default();

        // 1. Single page export from right-click ("Page 3").
        open_for_pages(&mut app, vec![2]);
        let mut shapes = Vec::new();
        for _ in 0..5 {
            shapes = run_modal_frame(&ctx, &mut app, Vec::new());
        }
        assert!(!find_text_rects(&shapes, "Selected page: Page 3").is_empty());
        let export_rect = export_cta_rect(&shapes);
        let _ = run_modal_frame(&ctx, &mut app, click_events(export_rect.center()));
        for _ in 0..8 {
            if app.view.active_modal.is_none() {
                break;
            }
            let _ = run_modal_frame(&ctx, &mut app, Vec::new());
        }
        assert_eq!(app.view.active_modal, None);
        assert!(
            app.session
                .last_export_status
                .as_deref()
                .is_some_and(|s| s.starts_with("Prepared 1-page PDF")),
            "status={:?}",
            app.session.last_export_status
        );
        assert_eq!(captured.borrow().len(), 1);
        captured.borrow_mut().clear();

        // 2. Multi-page selection [2, 0] combined into one PDF in Page 3 -> Page 1 order.
        open_for_pages(&mut app, vec![2, 0]);
        for _ in 0..5 {
            shapes = run_modal_frame(&ctx, &mut app, Vec::new());
        }
        assert!(!find_text_rects(&shapes, "Selection order (2): Page 3 → Page 1").is_empty());
        assert!(!find_text_rects(&shapes, "Quick_Notes.pdf · 2 selected pages").is_empty());
        let export_rect = export_cta_rect(&shapes);
        let _ = run_modal_frame(&ctx, &mut app, click_events(export_rect.center()));
        for _ in 0..16 {
            if app.view.active_modal.is_none() {
                break;
            }
            let _ = run_modal_frame(&ctx, &mut app, Vec::new());
        }
        assert_eq!(app.view.active_modal, None);
        {
            let calls = captured.borrow();
            assert_eq!(calls.len(), 1);
            assert_eq!(calls[0].0, FileDialogKind::Pdf);
            assert!(!calls[0].2.is_empty());
        }
        assert!(
            app.session
                .last_export_status
                .as_deref()
                .is_some_and(|s| s.starts_with("Prepared 2-page PDF")),
            "status={:?}",
            app.session.last_export_status
        );
        captured.borrow_mut().clear();

        // 3. Toggle "Export pages as separate files" switch -> saves 2 files in order Page 3 then Page 1.
        app.view.export_format = FileDialogKind::Pdf;
        open_for_pages(&mut app, vec![2, 0]);
        for _ in 0..5 {
            shapes = run_modal_frame(&ctx, &mut app, Vec::new());
        }
        let check_rect = find_text_rects(&shapes, "Export pages as separate files")[0].0;
        let shapes_checked = run_modal_frame(&ctx, &mut app, click_events(check_rect.center()));
        assert!(app.view.export_separate_files);
        assert!(!find_text_rects(&shapes_checked, "Quick_Notes.pdf · 2 separate files").is_empty());
        let export_rect = export_cta_rect(&shapes_checked);
        let _ = run_modal_frame(&ctx, &mut app, click_events(export_rect.center()));
        for _ in 0..16 {
            if app.view.active_modal.is_none() {
                break;
            }
            let _ = run_modal_frame(&ctx, &mut app, Vec::new());
        }
        assert_eq!(app.view.active_modal, None);
        let calls = captured.borrow();
        assert_eq!(calls.len(), 2);
        assert!(
            calls[0].1.ends_with("_01_page3.pdf") && !calls[0].2.is_empty(),
            "first separate file name={}",
            calls[0].1
        );
        assert!(
            calls[1].1.ends_with("_02_page1.pdf") && !calls[1].2.is_empty(),
            "second separate file name={}",
            calls[1].1
        );
    }

    #[test]
    fn png_and_svg_page_scopes_export_multiple_pages_as_numbered_files() {
        type CapturedBytes = Rc<RefCell<Vec<(FileDialogKind, String, Vec<u8>)>>>;
        let captured: CapturedBytes = Rc::new(RefCell::new(Vec::new()));
        let captured_hook = Rc::clone(&captured);
        let hooks = PlatformHooks {
            save_bytes_dialog: Some(Box::new(move |kind, name, bytes| {
                captured_hook
                    .borrow_mut()
                    .push((kind, name.to_string(), bytes));
            })),
            ..Default::default()
        };
        let mut app = PaperCraftApp::new(Session::default(), hooks);
        let _ = app.session.execute("page.add", &json!({}));
        let _ = app.session.execute("page.add", &json!({}));
        let ctx = egui::Context::default();

        app.view.export_format = FileDialogKind::Png;
        app.view.export_page_scope = ExportPageScope::AllPages;
        app.view.export_separate_files = false;
        assert!(trigger_export_or_save(&mut app, FileDialogKind::Png, &ctx));
        {
            let calls = captured.borrow();
            assert_eq!(calls.len(), 3);
            for (index, (kind, name, bytes)) in calls.iter().enumerate() {
                assert_eq!(*kind, FileDialogKind::Png);
                assert!(name.ends_with(&format!("_{:02}_page{}.png", index + 1, index + 1)));
                assert!(!bytes.is_empty());
            }
        }
        captured.borrow_mut().clear();

        app.view.export_format = FileDialogKind::Svg;
        app.view.export_page_scope = ExportPageScope::PageRange;
        app.view.export_page_range_draft = "3, 1".to_string();
        assert!(trigger_export_or_save(&mut app, FileDialogKind::Svg, &ctx));
        let calls = captured.borrow();
        assert_eq!(calls.len(), 2);
        assert!(calls[0].1.ends_with("_01_page3.svg"));
        assert!(calls[1].1.ends_with("_02_page1.svg"));
    }

    #[test]
    fn notebook_archive_ignores_page_scopes_and_always_saves_the_full_notebook() {
        type CapturedBytes = Rc<RefCell<Vec<(FileDialogKind, String, Vec<u8>)>>>;
        let captured: CapturedBytes = Rc::new(RefCell::new(Vec::new()));
        let captured_hook = Rc::clone(&captured);
        let hooks = PlatformHooks {
            save_bytes_dialog: Some(Box::new(move |kind, name, bytes| {
                captured_hook
                    .borrow_mut()
                    .push((kind, name.to_string(), bytes));
            })),
            ..Default::default()
        };
        let mut app = PaperCraftApp::new(Session::default(), hooks);
        let _ = app.session.execute("page.add", &json!({}));
        let _ = app.session.execute("page.add", &json!({}));
        app.view.export_format = FileDialogKind::Pcraft;
        app.view.export_page_scope = ExportPageScope::CurrentPage;
        app.view.export_separate_files = true;

        for kind in [FileDialogKind::Pcraft, FileDialogKind::Package] {
            let resolved = resolve_scope_for_kind(&app, kind, 3, Some(&[2]));
            assert!(resolved.pages.is_none());
            assert!(resolved.error.is_none());
        }

        let ctx = egui::Context::default();
        assert!(trigger_export_or_save(
            &mut app,
            FileDialogKind::Pcraft,
            &ctx
        ));
        let calls = captured.borrow();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].0, FileDialogKind::Pcraft);
        let mut probe = Session::default();
        probe.load_notebook_bytes(&calls[0].2, None, true).unwrap();
        assert_eq!(probe.doc.page_count(), 3);
    }

    #[test]
    fn parse_page_range_spec_validates_ranges_bounds_and_hostile_input() {
        assert_eq!(
            parse_page_range_spec("1-3, 5; 2", 10).unwrap(),
            vec![0, 1, 2, 4]
        );
        assert_eq!(parse_page_range_spec(" 10 - 10 ", 10).unwrap(), vec![9]);
        assert!(parse_page_range_spec("", 10).is_err());
        assert!(parse_page_range_spec("0", 10).is_err());
        assert!(parse_page_range_spec("11", 10).is_err());
        assert!(parse_page_range_spec("5-2", 10).is_err());
        assert!(parse_page_range_spec("1-2-3", 10).is_err());
        assert!(parse_page_range_spec("abc", 10).is_err());
        assert!(parse_page_range_spec("1,,2", 10).is_err());
    }

    #[test]
    fn export_modal_quick_scope_pills_update_pdf_target_pages_cleanly() {
        let mut app = PaperCraftApp::default();
        let _ = app.session.execute("page.add", &json!({}));
        let _ = app.session.execute("page.add", &json!({}));
        let _ = app.session.execute("page.select", &json!({ "index": 1 }));
        let _ = app.session.execute(
            "stroke.draw",
            &json!({
                "kind": "BallPen",
                "points": [
                    { "x": 10.0, "y": 10.0, "pressure": 0.5 },
                    { "x": 60.0, "y": 10.0, "pressure": 0.5 }
                ]
            }),
        );

        let ctx = egui::Context::default();
        for theme in [UiTheme::Light, UiTheme::Dark] {
            let theme_name = match theme {
                UiTheme::Light => "Light",
                UiTheme::Dark => "Dark",
            };
            app.session
                .execute("theme.set", &json!({ "theme": theme_name }))
                .unwrap();
            modal::open(&mut app, ActiveModal::Export);
            let mut shapes = Vec::new();
            for _ in 0..5 {
                shapes = run_modal_frame(&ctx, &mut app, Vec::new());
            }

            for label in ["All (3)", "Current (2)", "Annotated (1)", "Range"] {
                let rects = find_text_rects(&shapes, label);
                assert!(
                    !rects.is_empty(),
                    "{theme:?} missing quick scope pill '{label}'"
                );
                for (r, clip) in rects {
                    assert!(
                        r.top() >= clip.top() - 0.5 && r.bottom() <= clip.bottom() + 0.5,
                        "{theme:?} clipped '{label}': {r:?} vs {clip:?}"
                    );
                }
            }

            let ann_rect = find_text_rects(&shapes, "Annotated (1)")[0].0;
            let _ = run_modal_frame(&ctx, &mut app, click_events(ann_rect.center()));
            let shapes_ann = run_modal_frame(&ctx, &mut app, Vec::new());
            assert_eq!(app.view.export_page_scope, ExportPageScope::AnnotatedOnly);
            assert!(!find_text_rects(&shapes_ann, "Quick_Notes.pdf · 1 annotated page").is_empty());

            let cur_rect = find_text_rects(&shapes_ann, "Current (2)")[0].0;
            let _ = run_modal_frame(&ctx, &mut app, click_events(cur_rect.center()));
            assert_eq!(app.view.export_page_scope, ExportPageScope::CurrentPage);
        }
    }

    #[test]
    fn async_pdf_export_progress_and_cancel_stops_cleanly() {
        type CapturedBytes = Rc<RefCell<Vec<(FileDialogKind, String, Vec<u8>)>>>;
        let captured: CapturedBytes = Rc::new(RefCell::new(Vec::new()));
        let captured_hook = Rc::clone(&captured);
        let hooks = PlatformHooks {
            save_bytes_dialog: Some(Box::new(move |kind, name, bytes| {
                captured_hook
                    .borrow_mut()
                    .push((kind, name.to_string(), bytes));
            })),
            ..Default::default()
        };
        let mut app = PaperCraftApp::new(Session::default(), hooks);
        for _ in 0..3 {
            let _ = app.session.execute("page.add", &json!({}));
        }

        let ctx = egui::Context::default();
        modal::open(&mut app, ActiveModal::Export);
        let mut shapes = Vec::new();
        for _ in 0..5 {
            shapes = run_modal_frame(&ctx, &mut app, Vec::new());
        }

        // Start a chunked separate-files export of 4 pages, let 1 file finish, then cancel mid-way.
        let check_rect = find_text_rects(&shapes, "Export pages as separate files")[0].0;
        let shapes_checked = run_modal_frame(&ctx, &mut app, click_events(check_rect.center()));
        let export_rect = export_cta_rect(&shapes_checked);
        let _ = run_modal_frame(&ctx, &mut app, click_events(export_rect.center()));
        assert!(app.is_pdf_export_active());
        let shapes_prog = run_modal_frame(&ctx, &mut app, Vec::new());
        assert!(
            !find_text_rects(&shapes_prog, "Exporting PDF…").is_empty(),
            "expected in-progress PDF export banner"
        );

        let cancel_rect = find_text_rects(&shapes_prog, "Cancel")[0].0;
        let _ = run_modal_frame(&ctx, &mut app, click_events(cancel_rect.center()));
        assert!(!app.is_pdf_export_active());
        assert_eq!(app.view.pdf_export_progress, None);
        assert_eq!(app.view.active_modal, Some(ActiveModal::Export));
        let shapes_cancelled = run_modal_frame(&ctx, &mut app, Vec::new());
        assert!(
            !find_text_rects(&shapes_cancelled, "Export cancelled.").is_empty(),
            "expected cancellation notice inside modal"
        );
        let saved_before_cancel = captured.borrow().len();
        assert!(saved_before_cancel < 4);

        // Also test combined 40-page PDF progress + Cancel (exceeds two frames at MAX_STEPS_PER_FRAME = 16).
        captured.borrow_mut().clear();
        for _ in 0..36 {
            let _ = app.session.execute("page.add", &json!({}));
        }
        app.view.export_separate_files = false;
        modal::open(&mut app, ActiveModal::Export);
        let mut combined_shapes = Vec::new();
        for _ in 0..5 {
            combined_shapes = run_modal_frame(&ctx, &mut app, Vec::new());
        }
        let export_rect = export_cta_rect(&combined_shapes);
        let _ = run_modal_frame(&ctx, &mut app, click_events(export_rect.center()));
        assert!(app.is_pdf_export_active());
        let prog_shapes = run_modal_frame(&ctx, &mut app, Vec::new());
        assert!(!find_text_rects(&prog_shapes, "Exporting PDF…").is_empty());
        assert!(captured.borrow().is_empty());

        let cancel_rect = find_text_rects(&prog_shapes, "Cancel")[0].0;
        let _ = run_modal_frame(&ctx, &mut app, click_events(cancel_rect.center()));
        assert!(!app.is_pdf_export_active());
        assert!(captured.borrow().is_empty());
        assert_eq!(
            app.session.last_export_status.as_deref(),
            Some("Export cancelled.")
        );
    }

    fn find_switch_track_rect(
        shapes: &[egui::epaint::ClippedShape],
        min_y: f32,
    ) -> Option<egui::Rect> {
        fn visit(shape: &egui::epaint::Shape, min_y: f32) -> Option<egui::Rect> {
            match shape {
                egui::epaint::Shape::Rect(rect_shape) => {
                    let r = rect_shape.rect;
                    if rect_shape.corner_radius.nw >= 9
                        && ((crate::icons::TOGGLE_SWITCH_WIDTH - 2.0)
                            ..=(crate::icons::TOGGLE_SWITCH_WIDTH + 2.0))
                            .contains(&r.width())
                        && ((crate::icons::TOGGLE_SWITCH_HEIGHT - 2.0)
                            ..=(crate::icons::TOGGLE_SWITCH_HEIGHT + 2.0))
                            .contains(&r.height())
                        && r.top() >= min_y
                    {
                        Some(r)
                    } else {
                        None
                    }
                }
                egui::epaint::Shape::Vec(items) => items.iter().find_map(|s| visit(s, min_y)),
                _ => None,
            }
        }
        shapes.iter().find_map(|c| visit(&c.shape, min_y))
    }

    #[test]
    fn separate_files_switch_and_format_changes_never_shift_options_grid_layout() {
        let mut app = PaperCraftApp::default();
        let _ = app.session.execute("page.add", &json!({}));
        let _ = app.session.execute("page.add", &json!({}));

        for theme in [UiTheme::Light, UiTheme::Dark] {
            let ctx = egui::Context::default();
            let theme_name = match theme {
                UiTheme::Light => "Light",
                UiTheme::Dark => "Dark",
            };
            app.session
                .execute("theme.set", &json!({ "theme": theme_name }))
                .unwrap();

            modal::open(&mut app, ActiveModal::Export);
            let mut base_shapes = Vec::new();
            for _ in 0..25 {
                base_shapes = run_modal_frame(&ctx, &mut app, Vec::new());
            }

            let base_title_rect =
                find_text_rects(&base_shapes, "Export pages as separate files")[0].0;
            let base_hint_rect = find_text_rects(
                &base_shapes,
                "Combines selected pages into a single file in selection order.",
            )[0]
            .0;
            let base_switch_rect =
                find_switch_track_rect(&base_shapes, base_title_rect.top() - 4.0).unwrap();
            let base_cancel_rect = find_text_rects(&base_shapes, "Cancel")[0].0;
            assert!(
                base_switch_rect.left() > base_hint_rect.right() + 100.0,
                "switch should sit in right grid column, not hugging text"
            );
            let all_x = find_text_rects(&base_shapes, "All (3)")[0].0.left();
            let cur_x = find_text_rects(&base_shapes, "Current (3)")[0].0.left();
            let ann_x = find_text_rects(&base_shapes, "Annotated (0)")[0].0.left();
            let rng_x = find_text_rects(&base_shapes, "Range")[0].0.left();
            assert!(all_x < cur_x && cur_x < ann_x && ann_x < rng_x);

            // Toggle switch ON -> label, hint, switch, and footer positions stay rock-solid.
            let _ = run_modal_frame(&ctx, &mut app, click_events(base_switch_rect.center()));
            assert!(app.view.export_separate_files);
            let checked_shapes = run_modal_frame(&ctx, &mut app, Vec::new());
            let checked_title_rect =
                find_text_rects(&checked_shapes, "Export pages as separate files")[0].0;
            let checked_hint_rect = find_text_rects(
                &checked_shapes,
                "Saves each selected page as an individual numbered file.",
            )[0]
            .0;
            let checked_switch_rect =
                find_switch_track_rect(&checked_shapes, checked_title_rect.top() - 4.0).unwrap();
            let checked_cancel_rect = find_text_rects(&checked_shapes, "Cancel")[0].0;

            assert!((base_title_rect.left() - checked_title_rect.left()).abs() < 0.5);
            assert!((base_title_rect.top() - checked_title_rect.top()).abs() < 0.5);
            assert!((base_hint_rect.left() - checked_hint_rect.left()).abs() < 0.5);
            assert!((base_hint_rect.top() - checked_hint_rect.top()).abs() < 0.5);
            assert!((base_switch_rect.left() - checked_switch_rect.left()).abs() < 0.5);
            assert!((base_switch_rect.top() - checked_switch_rect.top()).abs() < 0.5);
            assert!((base_cancel_rect.top() - checked_cancel_rect.top()).abs() < 0.5);

            // Switching to Print Pages preserves exact row and switch anchor.
            let print_card_rect = find_text_rects(&checked_shapes, "Print Pages")[0].0;
            let _ = run_modal_frame(&ctx, &mut app, click_events(print_card_rect.center()));
            assert!(app.view.export_print_mode);
            let print_shapes = run_modal_frame(&ctx, &mut app, Vec::new());
            let print_title_rect =
                find_text_rects(&print_shapes, "Export pages as separate files")[0].0;
            let print_hint_rect = find_text_rects(
                &print_shapes,
                "Prints selected pages in order through your system print dialog.",
            )[0]
            .0;
            let print_switch_rect =
                find_switch_track_rect(&print_shapes, print_title_rect.top() - 4.0).unwrap();
            let print_cancel_rect = find_text_rects(&print_shapes, "Cancel")[0].0;
            assert!((base_title_rect.left() - print_title_rect.left()).abs() < 0.5);
            assert!((base_title_rect.top() - print_title_rect.top()).abs() < 0.5);
            assert!((base_hint_rect.left() - print_hint_rect.left()).abs() < 0.5);
            assert!((base_hint_rect.top() - print_hint_rect.top()).abs() < 0.5);
            assert!((base_switch_rect.left() - print_switch_rect.left()).abs() < 0.5);
            assert!((base_switch_rect.top() - print_switch_rect.top()).abs() < 0.5);
            assert!((base_cancel_rect.top() - print_cancel_rect.top()).abs() < 0.5);

            app.view.export_separate_files = false;
            modal::close(&mut app);
        }
    }

    fn click_print_cta_and_wait(ctx: &egui::Context, app: &mut PaperCraftApp, max_polls: usize) {
        let mut shapes = Vec::new();
        for _ in 0..5 {
            shapes = run_modal_frame(ctx, app, Vec::new());
        }
        let print_cta = export_cta_rect(&shapes);
        let _ = run_modal_frame(ctx, app, click_events(print_cta.center()));
        for _ in 0..max_polls {
            let _ = run_modal_frame(ctx, app, Vec::new());
            if app.view.active_modal.is_none() && !app.is_print_active() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    #[test]
    fn export_modal_print_workflow_supports_native_dialog_and_main_thread() {
        use crate::{PreparedPrintSession, PrintDestinationKind};
        use std::sync::{Arc, Mutex};

        // 1. Desktop prepare_print_session: cancelled native OS dialog keeps Export modal open cleanly.
        let cancel_hooks = PlatformHooks {
            print_destination: PrintDestinationKind::SystemPrintDialog,
            prepare_print_session: Some(Box::new(|_, _| Ok(None))),
            ..Default::default()
        };
        let mut cancel_app = PaperCraftApp::new(Session::default(), cancel_hooks);
        open_for_print(&mut cancel_app);
        let ctx = egui::Context::default();
        let mut shapes = Vec::new();
        for _ in 0..5 {
            shapes = run_modal_frame(&ctx, &mut cancel_app, Vec::new());
        }
        let print_cta = export_cta_rect(&shapes);
        let _ = run_modal_frame(&ctx, &mut cancel_app, click_events(print_cta.center()));
        let feedback_shapes = run_modal_frame(&ctx, &mut cancel_app, Vec::new());
        assert_eq!(cancel_app.view.active_modal, Some(ActiveModal::Export));
        assert!(cancel_app.view.export_print_mode);
        assert!(!find_text_rects(&feedback_shapes, "Print cancelled.").is_empty());

        // 2. Desktop prepare_print_session with dialog subselection executes on worker thread and closes modal.
        let printed_pages: Arc<Mutex<Option<usize>>> = Arc::new(Mutex::new(None));
        let printed_slot = Arc::clone(&printed_pages);
        let dialog_hooks = PlatformHooks {
            print_destination: PrintDestinationKind::SystemPrintDialog,
            prepare_print_session: Some(Box::new(move |_, page_count| {
                assert_eq!(page_count, 3);
                let inner_slot = Arc::clone(&printed_slot);
                Ok(Some(PreparedPrintSession {
                    page_subselection: Some(vec![0, 2]),
                    execute: Arc::new(move |payload, _, pages_done, repaint| {
                        assert!(payload.pdf_bytes.starts_with(b"%PDF-"));
                        assert_eq!(payload.page_count, 2);
                        *inner_slot.lock().unwrap() = Some(payload.page_count);
                        pages_done.store(2, std::sync::atomic::Ordering::Relaxed);
                        repaint();
                        Ok("Sent 2 pages to \"System Printer\".".to_string())
                    }),
                }))
            })),
            ..Default::default()
        };
        let mut dialog_app = PaperCraftApp::new(Session::default(), dialog_hooks);
        let _ = dialog_app.session.execute("page.add", &json!({}));
        let _ = dialog_app.session.execute("page.add", &json!({}));
        open_for_print(&mut dialog_app);
        click_print_cta_and_wait(&ctx, &mut dialog_app, 60);
        assert_eq!(dialog_app.view.active_modal, None);
        assert_eq!(*printed_pages.lock().unwrap(), Some(2));
        assert_eq!(
            dialog_app.session.last_export_status.as_deref(),
            Some("Sent 2 pages to \"System Printer\".")
        );

        // 3. Main-thread macOS print hook prints or reports cancellation cleanly.
        let main_hooks = PlatformHooks {
            print_destination: PrintDestinationKind::SystemPrintDialog,
            print_pdf_on_main_thread: Some(Box::new(|payload| {
                assert!(payload.pdf_bytes.starts_with(b"%PDF-"));
                Ok(Some("Sent 1 page through macOS Print.".to_string()))
            })),
            ..Default::default()
        };
        let mut main_app = PaperCraftApp::new(Session::default(), main_hooks);
        open_for_print(&mut main_app);
        click_print_cta_and_wait(&ctx, &mut main_app, 60);
        assert_eq!(main_app.view.active_modal, None);
        assert_eq!(
            main_app.session.last_export_status.as_deref(),
            Some("Sent 1 page through macOS Print.")
        );
    }

    #[test]
    fn export_modal_print_workflow_supports_web_chunked_and_ctrl_p_escape() {
        use crate::{PreparedPrintPage, PrintDestinationKind};
        use std::sync::Arc;
        use std::sync::atomic::AtomicBool;

        // 4. Web chunked print rasterizes PNG pages and closes Export modal on dispatch.
        type CapturedWebPrints = Rc<RefCell<Vec<(String, Vec<PreparedPrintPage>)>>>;
        let dispatched: CapturedWebPrints = Rc::new(RefCell::new(Vec::new()));
        let dispatched_ref = Rc::clone(&dispatched);
        let web_hooks = PlatformHooks {
            print_destination: PrintDestinationKind::BrowserPrintDialog,
            print_web_pages: Some(Box::new(move |title, pages| {
                dispatched_ref.borrow_mut().push((title.to_string(), pages));
                Ok("Opened browser print dialog.".to_string())
            })),
            ..Default::default()
        };
        let ctx = egui::Context::default();
        let mut web_app = PaperCraftApp::new(Session::default(), web_hooks);
        let _ = web_app.session.execute("page.add", &json!({}));
        open_for_print(&mut web_app);
        click_print_cta_and_wait(&ctx, &mut web_app, 40);
        assert_eq!(web_app.view.active_modal, None);
        assert_eq!(dispatched.borrow()[0].1.len(), 2);
        assert!(
            dispatched.borrow()[0].1[0]
                .png_bytes
                .starts_with(b"\x89PNG")
        );

        // 5. Ctrl+P shortcut opens Export modal pre-selected in Print Pages mode & Esc cancels print.
        let gate = Arc::new(AtomicBool::new(false));
        let gate_worker = Arc::clone(&gate);
        let esc_hooks = PlatformHooks {
            print_destination: PrintDestinationKind::SystemPrintDialog,
            print_pdf: Some(Arc::new(move |_, cancel, _, _| {
                while !gate_worker.load(std::sync::atomic::Ordering::Relaxed) {
                    if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                        return Err("Print cancelled.".to_string());
                    }
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                Ok("Printed.".to_string())
            })),
            ..Default::default()
        };
        let mut esc_app = PaperCraftApp::new(Session::default(), esc_hooks);
        esc_app.view.screen = crate::AppScreen::Editor;
        esc_app.view.motion.screen = crate::motion::ScreenTransition::new(crate::AppScreen::Editor);
        let esc_ctx = egui::Context::default();
        let out_init = esc_ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 800.0),
                )),
                time: Some(0.02),
                predicted_dt: 0.016,
                ..Default::default()
            },
            |ui| esc_app.show_ui(ui),
        );
        out_init.drop_without_applying_deltas();
        let out = esc_ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 800.0),
                )),
                time: Some(0.05),
                predicted_dt: 0.016,
                events: vec![
                    egui::Event::ModifiersChanged(egui::Modifiers::COMMAND),
                    egui::Event::Key {
                        key: egui::Key::P,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::COMMAND,
                    },
                ],
                ..Default::default()
            },
            |ui| esc_app.show_ui(ui),
        );
        out.drop_without_applying_deltas();
        assert_eq!(esc_app.view.active_modal, Some(ActiveModal::Export));
        assert!(esc_app.view.export_print_mode);

        assert!(esc_app.start_print_job(None, &esc_ctx).unwrap());
        assert!(esc_app.is_print_active());
        assert!(esc_app.try_handle_modal_escape());
        assert!(!esc_app.is_print_active());
        assert_eq!(esc_app.view.active_modal, Some(ActiveModal::Export));
        assert!(esc_app.try_handle_modal_escape());
        assert_eq!(esc_app.view.active_modal, None);
    }
}

//! Direct printing modal allowing users to print selected pages straight to the device's
//! default printer without exporting a PDF file first.

use egui::{CornerRadius, Margin, RichText, Sense, Stroke, Vec2, pos2};

use crate::export_modal::{
    draw_feedback_banner, draw_options_divider, draw_scope_pill, parse_page_range_spec,
    sanitize_export_pages,
};
use crate::icons::{Icon, compact_icon_button, paint_icon};
use crate::modal::{ActiveModal, secondary_action_button};
use crate::motion::{hover_factor, lerp_color};
use crate::theme::Tokens;
use crate::{ExportPageScope, PaperCraftApp, PrintDestinationKind, PrintPhase, PrintProgressView};

struct ResolvedPrintScope {
    pages: Option<Vec<usize>>,
    annotated_count: usize,
    error: Option<String>,
}

/// Opens the Print Notebook modal pre-scoped to the ordered 0-based `pages` selection.
pub(crate) fn open_for_pages(app: &mut PaperCraftApp, pages: Vec<usize>) {
    let page_count = app.session.doc.page_count().max(1);
    let clean = sanitize_export_pages(&pages, page_count);
    let has_selection = !clean.is_empty();
    app.view.print_target_pages = if has_selection { Some(clean) } else { None };
    crate::modal::open(app, ActiveModal::Print);
    app.view.print_page_scope = if has_selection {
        ExportPageScope::SidebarSelection
    } else {
        ExportPageScope::AllPages
    };
}

fn resolve_print_scope(
    app: &PaperCraftApp,
    page_count: usize,
    sidebar_target: Option<&[usize]>,
) -> ResolvedPrintScope {
    let annotated = app.session.annotated_page_indices();
    let annotated_count = annotated.len();
    if page_count <= 1 {
        return ResolvedPrintScope {
            pages: Some(vec![0]),
            annotated_count,
            error: None,
        };
    }
    match app.view.print_page_scope {
        ExportPageScope::AllPages => ResolvedPrintScope {
            pages: None,
            annotated_count,
            error: None,
        },
        ExportPageScope::CurrentPage => ResolvedPrintScope {
            pages: Some(vec![
                app.session.doc.active_page_index().min(page_count - 1),
            ]),
            annotated_count,
            error: None,
        },
        ExportPageScope::AnnotatedOnly => {
            if annotated.is_empty() {
                ResolvedPrintScope {
                    pages: Some(Vec::new()),
                    annotated_count,
                    error: Some("No pages have annotations yet.".to_string()),
                }
            } else {
                ResolvedPrintScope {
                    pages: Some(annotated),
                    annotated_count,
                    error: None,
                }
            }
        }
        ExportPageScope::PageRange => {
            match parse_page_range_spec(&app.view.print_page_range_draft, page_count) {
                Ok(list) => ResolvedPrintScope {
                    pages: Some(list),
                    annotated_count,
                    error: None,
                },
                Err(err) => ResolvedPrintScope {
                    pages: None,
                    annotated_count,
                    error: Some(err),
                },
            }
        }
        ExportPageScope::SidebarSelection => ResolvedPrintScope {
            pages: sidebar_target.map(|v| v.to_vec()),
            annotated_count,
            error: None,
        },
    }
}

fn format_print_scope_label(
    page_count: usize,
    active_num: usize,
    scope: ExportPageScope,
    resolved: &ResolvedPrintScope,
    annotated_count: usize,
) -> String {
    if page_count <= 1 {
        return "1 page".to_string();
    }
    match scope {
        ExportPageScope::SidebarSelection => {
            if let Some(pages) = resolved.pages.as_deref() {
                if pages.len() == 1 {
                    return format!("Page {}", pages[0] + 1);
                }
                return format!("{} selected pages", pages.len());
            }
            format!("All {page_count} pages")
        }
        ExportPageScope::CurrentPage => format!("Page {active_num}"),
        ExportPageScope::AnnotatedOnly => {
            if annotated_count == 0 {
                "No annotated pages".to_string()
            } else if annotated_count == 1 {
                "1 annotated page".to_string()
            } else {
                format!("{annotated_count} annotated pages")
            }
        }
        ExportPageScope::PageRange => {
            if let Some(pages) = resolved.pages.as_deref() {
                if pages.len() == 1 {
                    format!("Page {}", pages[0] + 1)
                } else {
                    format!("{} pages in range", pages.len())
                }
            } else {
                "Invalid range".to_string()
            }
        }
        ExportPageScope::AllPages => format!("All {page_count} pages"),
    }
}

fn destination_summary_label(app: &PaperCraftApp) -> String {
    match app.hooks.print_destination {
        PrintDestinationKind::DirectDefaultPrinter => {
            if let Some(name) = app.view.print_default_printer.as_deref() {
                name.to_string()
            } else {
                "Default printer".to_string()
            }
        }
        PrintDestinationKind::BrowserPrintDialog => "Browser print dialog".to_string(),
        PrintDestinationKind::AndroidPrintService => "Android Print Service".to_string(),
    }
}

fn draw_destination_card(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    let dest_kind = app.hooks.print_destination;
    let is_direct = dest_kind == PrintDestinationKind::DirectDefaultPrinter;
    let mut refresh_clicked = false;

    egui::Frame::NONE
        .fill(t.panel_bg)
        .stroke(Stroke::new(1.0, t.border))
        .corner_radius(10.0)
        .inner_margin(Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 6.0;

            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let (icon_rect, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
                paint_icon(ui.painter(), icon_rect, Icon::Print, t.accent);

                let heading = match dest_kind {
                    PrintDestinationKind::DirectDefaultPrinter => "Default Printer",
                    PrintDestinationKind::BrowserPrintDialog => "Browser Print Dialog",
                    PrintDestinationKind::AndroidPrintService => "Android Print Service",
                };
                ui.label(RichText::new(heading).size(12.5).strong().color(t.text));

                if is_direct {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let resp = compact_icon_button(
                            ui,
                            Icon::Sync,
                            None,
                            false,
                            !app.view.print_default_printer_loading && ui.is_enabled(),
                            t,
                        )
                        .on_hover_text("Check for updated system default printer");
                        if resp.clicked() {
                            refresh_clicked = true;
                        }
                    });
                }
            });

            let subtitle = match dest_kind {
                PrintDestinationKind::DirectDefaultPrinter => {
                    "Prints directly to your device's default printer without exporting a PDF first."
                }
                PrintDestinationKind::BrowserPrintDialog => {
                    "Opens your browser's native print sheet with your device's default printer selected."
                }
                PrintDestinationKind::AndroidPrintService => {
                    "Sends pages directly to Android's native Print Service for your default printer."
                }
            };
            ui.add(egui::Label::new(RichText::new(subtitle).size(11.0).color(t.text_muted)).wrap());

            if is_direct {
                draw_options_divider(ui, t);
                draw_default_printer_status_row(app, ui, t);
            }
        });

    if refresh_clicked {
        app.view.print_feedback = None;
        app.refresh_default_printer_probe(ui.ctx());
    }
}

fn draw_default_printer_status_row(app: &PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    let (icon, fg, text) = if app.view.print_default_printer_loading {
        (
            Icon::Info,
            t.text_muted,
            "Checking default printer…".to_string(),
        )
    } else if let Some(name) = app.view.print_default_printer.as_deref() {
        (Icon::CheckCircle, t.accent, format!("Ready: {name}"))
    } else if app.hooks.default_printer_name.is_some() {
        (
            Icon::AlertCircle,
            t.danger_fg,
            "No default printer detected. Set one in your device settings to print.".to_string(),
        )
    } else {
        (
            Icon::Info,
            t.text_muted,
            "System default printer will be used when printing.".to_string(),
        )
    };

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 7.0;
        let (icon_rect, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
        paint_icon(ui.painter(), icon_rect, icon, fg);
        ui.add(egui::Label::new(RichText::new(text).size(11.5).color(fg)).wrap());
    });
}

fn draw_print_scope_pills(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    page_count: usize,
    active_num: usize,
    annotated_count: usize,
    sidebar_target: Option<&[usize]>,
    t: &Tokens,
) {
    let multi_page = page_count > 1;
    egui::Frame::NONE
        .fill(t.field_bg)
        .stroke(Stroke::new(1.0, t.border))
        .corner_radius(7.0)
        .inner_margin(Margin::same(4))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
                let all_label = format!("All ({page_count})");
                if draw_scope_pill(
                    ui,
                    &all_label,
                    app.view.print_page_scope == ExportPageScope::AllPages || !multi_page,
                    true,
                    t,
                )
                .clicked()
                {
                    app.view.print_page_scope = ExportPageScope::AllPages;
                    app.view.print_feedback = None;
                }
                let current_label = format!("Current ({active_num})");
                if draw_scope_pill(
                    ui,
                    &current_label,
                    multi_page && app.view.print_page_scope == ExportPageScope::CurrentPage,
                    multi_page,
                    t,
                )
                .clicked()
                {
                    app.view.print_page_scope = ExportPageScope::CurrentPage;
                    app.view.print_feedback = None;
                }
                let ann_label = format!("Annotated ({annotated_count})");
                let ann_resp = draw_scope_pill(
                    ui,
                    &ann_label,
                    multi_page && app.view.print_page_scope == ExportPageScope::AnnotatedOnly,
                    multi_page && annotated_count > 0,
                    t,
                )
                .on_disabled_hover_text("No pages have annotations yet.");
                if ann_resp.clicked() && multi_page && annotated_count > 0 {
                    app.view.print_page_scope = ExportPageScope::AnnotatedOnly;
                    app.view.print_feedback = None;
                }
                if draw_scope_pill(
                    ui,
                    "Range",
                    multi_page && app.view.print_page_scope == ExportPageScope::PageRange,
                    multi_page,
                    t,
                )
                .clicked()
                {
                    app.view.print_page_scope = ExportPageScope::PageRange;
                    app.view.print_feedback = None;
                }
                if let Some(pages) = sidebar_target
                    && multi_page
                {
                    let sel_label = format!("Selected ({})", pages.len());
                    if draw_scope_pill(
                        ui,
                        &sel_label,
                        app.view.print_page_scope == ExportPageScope::SidebarSelection,
                        true,
                        t,
                    )
                    .clicked()
                    {
                        app.view.print_page_scope = ExportPageScope::SidebarSelection;
                        app.view.print_feedback = None;
                    }
                }
            });
        });
}

fn draw_page_range_input(app: &mut PaperCraftApp, ui: &mut egui::Ui, width: f32) {
    let edit = egui::TextEdit::singleline(&mut app.view.print_page_range_draft)
        .id(egui::Id::unique("papercraft_print_page_range_input"))
        .font(egui::TextStyle::Monospace)
        .hint_text("e.g. 1-3, 5")
        .desired_width(width.max(120.0));
    let edit_resp = ui.add(edit);
    crate::record_text_edit_snapshot(
        ui.ctx(),
        &edit_resp,
        &app.view.print_page_range_draft,
        false,
        false,
    );
}

fn draw_page_selection_card(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    page_count: usize,
    sidebar_target: Option<&[usize]>,
    t: &Tokens,
) {
    let active_num = app.session.doc.active_page_index() + 1;
    let resolved = resolve_print_scope(app, page_count, sidebar_target);

    egui::Frame::NONE
        .fill(t.panel_bg)
        .stroke(Stroke::new(1.0, t.border))
        .corner_radius(10.0)
        .inner_margin(Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 7.0;

            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(10.0, 6.0);
                ui.label(
                    RichText::new("Page Selection")
                        .size(11.5)
                        .strong()
                        .color(t.text_muted),
                );
                draw_print_scope_pills(
                    app,
                    ui,
                    page_count,
                    active_num,
                    resolved.annotated_count,
                    sidebar_target,
                    t,
                );
            });

            if page_count > 1 && app.view.print_page_scope == ExportPageScope::PageRange {
                ui.add_space(3.0);
                draw_options_divider(ui, t);
                ui.add_space(3.0);
                if ui.available_width() >= 390.0 {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("Page numbers or ranges")
                                .size(11.0)
                                .color(t.text_muted),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            draw_page_range_input(app, ui, 160.0);
                        });
                    });
                } else {
                    ui.label(
                        RichText::new("Page numbers or ranges")
                            .size(11.0)
                            .color(t.text_muted),
                    );
                    draw_page_range_input(app, ui, ui.available_width());
                }
                if let Some(ref err) = resolved.error {
                    ui.add(
                        egui::Label::new(RichText::new(err).size(11.0).color(t.danger_fg)).wrap(),
                    );
                } else if let Some(ref pages) = resolved.pages {
                    let msg = if pages.len() == 1 {
                        format!("1 page selected (Page {}).", pages[0] + 1)
                    } else {
                        format!("{} pages selected (out of {page_count}).", pages.len())
                    };
                    ui.add(
                        egui::Label::new(RichText::new(msg).size(11.0).color(t.text_muted)).wrap(),
                    );
                }
            }

            if page_count > 1
                && app.view.print_page_scope == ExportPageScope::SidebarSelection
                && let Some(pages) = sidebar_target
            {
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
        });
}

fn draw_print_progress_card(ui: &mut egui::Ui, progress: &PrintProgressView, t: &Tokens) {
    let title = if progress.cancelling {
        "Cancelling print…"
    } else {
        match progress.phase {
            PrintPhase::PreparingPages => "Preparing pages…",
            PrintPhase::SendingToPrinter => "Sending to printer…",
        }
    };
    let total = progress.pages_total.max(1);
    let cur = (progress.pages_done + 1).min(total);
    let subtitle = match progress.phase {
        PrintPhase::PreparingPages => {
            if progress.pages_done >= progress.pages_total && progress.pages_total > 0 {
                "Finalizing print document…".to_string()
            } else {
                format!("Preparing page {cur} of {total}…")
            }
        }
        PrintPhase::SendingToPrinter => {
            if progress.pages_done >= progress.pages_total && progress.pages_total > 0 {
                "Finalizing print job…".to_string()
            } else {
                format!("Printing page {cur} of {total}…")
            }
        }
    };
    let fraction = (progress.pages_done as f32 / total as f32).clamp(0.0, 1.0);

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
                        RichText::new(format!("{} / {total}", progress.pages_done.min(total)))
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

fn draw_footer_summary(ui: &mut egui::Ui, width: f32, summary: &str, t: &Tokens) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width.max(120.0), 30.0), Sense::hover());
    let icon_rect =
        egui::Rect::from_center_size(pos2(rect.left() + 8.0, rect.center().y), Vec2::splat(15.0));
    paint_icon(ui.painter(), icon_rect, Icon::Print, t.accent);

    let mut job = egui::text::LayoutJob::single_section(
        summary.to_string(),
        egui::TextFormat {
            font_id: egui::FontId::monospace(11.0),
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

fn print_primary_action_button(
    ui: &mut egui::Ui,
    label: &str,
    enabled: bool,
    t: &Tokens,
) -> egui::Response {
    let text_color = if enabled { t.on_accent } else { t.text_muted };
    let galley = egui::WidgetText::from(RichText::new(label).size(12.0).strong().color(text_color))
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
        lerp_color(t.accent, t.accent_hover, hover_t)
    } else {
        t.border
    };
    ui.painter().rect_filled(rect, CornerRadius::same(7), fill);
    let icon_rect = egui::Rect::from_center_size(
        pos2(rect.left() + 14.0 + 7.5, rect.center().y),
        Vec2::splat(15.0),
    );
    paint_icon(ui.painter(), icon_rect, Icon::Print, text_color);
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

/// Renders the Print Notebook modal body. Returns `true` if the modal should close.
pub(crate) fn render_body(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) -> bool {
    app.poll_default_printer_probe(ui.ctx());
    if !std::mem::take(&mut app.print_job_stepped_in_show_ui) {
        app.poll_async_print_job(ui.ctx());
    }
    if app.view.active_modal != Some(ActiveModal::Print) {
        return true;
    }

    if !app.view.print_default_printer_checked && !app.view.print_default_printer_loading {
        app.refresh_default_printer_probe(ui.ctx());
    }

    let is_printing = app.is_print_active();
    let page_count = app.session.doc.page_count().max(1);
    let sidebar_target = app
        .view
        .print_target_pages
        .as_deref()
        .map(|raw| sanitize_export_pages(raw, page_count))
        .filter(|v| !v.is_empty());

    ui.add_enabled_ui(!is_printing, |ui| {
        draw_destination_card(app, ui, t);
        ui.add_space(12.0);
        draw_page_selection_card(app, ui, page_count, sidebar_target.as_deref(), t);
    });

    if let Some(progress) = app.view.print_progress.as_ref() {
        ui.add_space(10.0);
        draw_print_progress_card(ui, progress, t);
    } else if let Some((is_error, message)) = app.view.print_feedback.as_ref() {
        ui.add_space(10.0);
        draw_feedback_banner(ui, *is_error, message, t);
    }

    false
}

/// Renders the destination/scope summary and Print Notebook footer actions.
pub(crate) fn render_footer(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) -> bool {
    let is_printing = app.is_print_active();
    let cancelling = app
        .view
        .print_progress
        .as_ref()
        .is_some_and(|p| p.cancelling);

    let page_count = app.session.doc.page_count().max(1);
    let active_num = app.session.doc.active_page_index() + 1;
    let sidebar_target = app
        .view
        .print_target_pages
        .as_deref()
        .map(|raw| sanitize_export_pages(raw, page_count))
        .filter(|v| !v.is_empty());
    let resolved = resolve_print_scope(app, page_count, sidebar_target.as_deref());
    let scope_label = format_print_scope_label(
        page_count,
        active_num,
        app.view.print_page_scope,
        &resolved,
        resolved.annotated_count,
    );
    let dest_label = destination_summary_label(app);
    let summary = format!("{dest_label} · {scope_label}");
    let can_print = !is_printing && resolved.error.is_none();

    let enter_pressed = can_print
        && app.view.active_modal == Some(ActiveModal::Print)
        && ui.input(|i| i.key_pressed(egui::Key::Enter));
    let mut should_close = false;
    let mut print_requested = enter_pressed;

    let narrow = ui.available_width() < 460.0;
    if narrow {
        draw_footer_summary(ui, ui.available_width(), &summary, t);
        ui.add_space(8.0);
    }
    ui.horizontal(|ui| {
        if !narrow {
            let summary_width = (ui.available_width() - 184.0).max(120.0);
            draw_footer_summary(ui, summary_width, &summary, t);
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if print_primary_action_button(ui, "Print", can_print, t).clicked() && can_print {
                print_requested = true;
            }
            if secondary_action_button(ui, "Cancel", !cancelling, t).clicked() {
                if is_printing {
                    app.cancel_active_print();
                } else {
                    should_close = true;
                }
            }
        });
    });

    if !should_close && print_requested && can_print {
        let target_pages = resolved.pages.filter(|v| !v.is_empty());
        if let Err(err) = app.start_print_job(target_pages, ui.ctx()) {
            app.session.last_export_status = Some(err.clone());
            app.view.print_feedback = Some((true, err));
        } else {
            ui.ctx().request_repaint();
        }
    }

    should_close
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::{AppScreen, PlatformHooks, PreparedPrintPage, PrintPdfPayload, modal, motion};
    use papercraft_doc::UiTheme;
    use papercraft_engine::Session;
    use serde_json::json;
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::Arc;
    use std::sync::Mutex;
    use std::sync::atomic::AtomicBool;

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

    fn collect_texts(shapes: &[egui::epaint::ClippedShape]) -> Vec<String> {
        fn visit(shape: &egui::epaint::Shape, out: &mut Vec<String>) {
            match shape {
                egui::epaint::Shape::Text(text) => out.push(text.galley.text().to_string()),
                egui::epaint::Shape::Vec(items) => {
                    for item in items {
                        visit(item, out);
                    }
                }
                _ => {}
            }
        }
        let mut out = Vec::new();
        for clipped in shapes {
            visit(&clipped.shape, &mut out);
        }
        out
    }

    fn find_text_center(shapes: &[egui::epaint::ClippedShape], label: &str) -> Option<egui::Pos2> {
        fn visit(shape: &egui::epaint::Shape, label: &str) -> Option<egui::Pos2> {
            match shape {
                egui::epaint::Shape::Text(text) if text.galley.text() == label => {
                    Some(text.visual_bounding_rect().center())
                }
                egui::epaint::Shape::Vec(items) => items.iter().find_map(|item| visit(item, label)),
                _ => None,
            }
        }
        shapes
            .iter()
            .find_map(|clipped| visit(&clipped.shape, label))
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

    fn build_three_page_app(hooks: PlatformHooks) -> PaperCraftApp {
        let mut session = Session::default();
        session.execute("page.add", &json!({})).unwrap();
        session.execute("page.add", &json!({})).unwrap();
        // Annotate only page 2 (index 1).
        session
            .execute("page.select", &json!({ "index": 1 }))
            .unwrap();
        session
            .execute(
                "stroke.draw",
                &json!({
                    "points": [
                        { "x": 80.0, "y": 80.0, "pressure": 0.6 },
                        { "x": 160.0, "y": 140.0, "pressure": 0.7 }
                    ]
                }),
            )
            .unwrap();
        PaperCraftApp::new(session, hooks)
    }

    #[test]
    fn print_modal_renders_destinations_and_printer_states_in_light_and_dark() {
        for (theme, dest, default_name) in [
            (
                UiTheme::Light,
                PrintDestinationKind::DirectDefaultPrinter,
                Some("Brother HL-L2350DW"),
            ),
            (
                UiTheme::Dark,
                PrintDestinationKind::DirectDefaultPrinter,
                None,
            ),
            (
                UiTheme::Light,
                PrintDestinationKind::BrowserPrintDialog,
                None,
            ),
            (
                UiTheme::Dark,
                PrintDestinationKind::AndroidPrintService,
                None,
            ),
        ] {
            let printer_str = default_name.map(str::to_string);
            let hooks = PlatformHooks {
                print_destination: dest,
                default_printer_name: printer_str.clone().map(|name| {
                    Arc::new(move || Some(name.clone())) as crate::DefaultPrinterNameFn
                }),
                ..PlatformHooks::default()
            };
            let mut app = build_three_page_app(hooks);
            app.session.prefs.theme = theme;
            if dest == PrintDestinationKind::DirectDefaultPrinter && default_name.is_none() {
                app.hooks.default_printer_name = Some(Arc::new(|| None));
            }
            modal::open(&mut app, ActiveModal::Print);

            let ctx = egui::Context::default();
            let mut texts = Vec::new();
            for _ in 0..8 {
                let shapes = run_modal_frame(&ctx, &mut app, Vec::new());
                texts = collect_texts(&shapes);
                std::thread::sleep(std::time::Duration::from_millis(5));
            }

            assert!(texts.iter().any(|t| t == "Print Notebook"));
            assert!(texts.iter().any(|t| t == "Print"));
            assert!(texts.iter().any(|t| t == "Cancel"));
            match (dest, default_name) {
                (PrintDestinationKind::DirectDefaultPrinter, Some(name)) => {
                    assert!(texts.iter().any(|t| t.contains(name)));
                }
                (PrintDestinationKind::DirectDefaultPrinter, None) => {
                    assert!(
                        texts
                            .iter()
                            .any(|t| t.contains("No default printer detected"))
                    );
                }
                (PrintDestinationKind::BrowserPrintDialog, _) => {
                    assert!(texts.iter().any(|t| t == "Browser Print Dialog"));
                }
                (PrintDestinationKind::AndroidPrintService, _) => {
                    assert!(texts.iter().any(|t| t == "Android Print Service"));
                }
            }
        }
    }

    #[test]
    fn print_modal_scope_pills_resolve_pages_and_dispatches_desktop_pdf_print() {
        let captured: Arc<Mutex<Vec<PrintPdfPayload>>> = Arc::new(Mutex::new(Vec::new()));
        let captured_ref = Arc::clone(&captured);
        let hooks = PlatformHooks {
            print_destination: PrintDestinationKind::DirectDefaultPrinter,
            default_printer_name: Some(Arc::new(|| Some("HP OfficeJet".to_string()))),
            print_pdf: Some(Arc::new(move |payload, cancel, pages_done, repaint| {
                assert!(!cancel.load(std::sync::atomic::Ordering::Relaxed));
                pages_done.store(payload.page_count, std::sync::atomic::Ordering::Relaxed);
                repaint();
                captured_ref.lock().unwrap().push(payload);
                Ok("Sent 1 page to \"HP OfficeJet\".".to_string())
            })),
            ..PlatformHooks::default()
        };

        let mut app = build_three_page_app(hooks);
        app.view.pages_select_mode = true;
        app.view.selected_page_indices = vec![2, 0];
        modal::open(&mut app, ActiveModal::Print);
        assert_eq!(app.view.print_page_scope, ExportPageScope::SidebarSelection);
        assert_eq!(app.view.print_target_pages.as_deref(), Some(&[2, 0][..]));

        // Switch to Annotated (1) which targets only page index 1.
        let ctx = egui::Context::default();
        let mut shapes = Vec::new();
        for _ in 0..8 {
            shapes = run_modal_frame(&ctx, &mut app, Vec::new());
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let ann_pos = find_text_center(&shapes, "Annotated (1)").unwrap();
        let shapes = run_modal_frame(&ctx, &mut app, click_events(ann_pos));
        assert_eq!(app.view.print_page_scope, ExportPageScope::AnnotatedOnly);

        // Click Print CTA.
        let print_pos = find_text_center(&shapes, "Print").unwrap();
        let _ = run_modal_frame(&ctx, &mut app, click_events(print_pos));

        for _ in 0..80 {
            let _ = run_modal_frame(&ctx, &mut app, Vec::new());
            if app.view.active_modal.is_none() && !app.is_print_active() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }

        assert_eq!(app.view.active_modal, None);
        let sent = captured.lock().unwrap();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].page_count, 1);
        assert!(sent[0].pdf_bytes.starts_with(b"%PDF-"));
        assert_eq!(
            app.session.last_export_status.as_deref(),
            Some("Sent 1 page to \"HP OfficeJet\".")
        );
    }

    #[test]
    fn print_modal_range_validation_and_backend_error_keep_modal_open() {
        let hooks = PlatformHooks {
            print_destination: PrintDestinationKind::DirectDefaultPrinter,
            print_pdf: Some(Arc::new(|_, _, _, _| {
                Err("No default printer is configured.".to_string())
            })),
            ..PlatformHooks::default()
        };
        let mut app = build_three_page_app(hooks);
        modal::open(&mut app, ActiveModal::Print);

        let ctx = egui::Context::default();
        let mut shapes = Vec::new();
        for _ in 0..8 {
            shapes = run_modal_frame(&ctx, &mut app, Vec::new());
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let range_pos = find_text_center(&shapes, "Range").unwrap();
        let _ = run_modal_frame(&ctx, &mut app, click_events(range_pos));
        assert_eq!(app.view.print_page_scope, ExportPageScope::PageRange);

        // Invalid range blocks print CTA cleanly.
        app.view.print_page_range_draft = "1-99".to_string();
        let shapes = run_modal_frame(&ctx, &mut app, Vec::new());
        let texts = collect_texts(&shapes);
        assert!(texts.iter().any(|t| t.contains("out of range")));

        // Valid range triggers backend which errors -> modal stays open with error banner.
        app.view.print_page_range_draft = "1, 3".to_string();
        let shapes = run_modal_frame(&ctx, &mut app, Vec::new());
        let print_pos = find_text_center(&shapes, "Print").unwrap();
        let _ = run_modal_frame(&ctx, &mut app, click_events(print_pos));

        let mut final_texts = Vec::new();
        for _ in 0..60 {
            let shapes = run_modal_frame(&ctx, &mut app, Vec::new());
            final_texts = collect_texts(&shapes);
            if !app.is_print_active() && app.view.print_feedback.is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }

        assert_eq!(app.view.active_modal, Some(ActiveModal::Print));
        assert!(
            final_texts
                .iter()
                .any(|t| t.contains("No default printer is configured."))
        );
    }

    #[test]
    fn chunked_web_print_rasterizes_pages_and_dispatches_png_payloads() {
        type CapturedWebPrints = Rc<RefCell<Vec<(String, Vec<PreparedPrintPage>)>>>;

        let dispatched: CapturedWebPrints = Rc::new(RefCell::new(Vec::new()));
        let dispatched_ref = Rc::clone(&dispatched);
        let hooks = PlatformHooks {
            print_destination: PrintDestinationKind::BrowserPrintDialog,
            print_web_pages: Some(Box::new(move |title, pages| {
                dispatched_ref.borrow_mut().push((title.to_string(), pages));
                Ok("Opened browser print dialog for 2 pages.".to_string())
            })),
            ..PlatformHooks::default()
        };
        let mut app = build_three_page_app(hooks);
        open_for_pages(&mut app, vec![0, 2]);
        assert_eq!(app.view.print_page_scope, ExportPageScope::SidebarSelection);

        let ctx = egui::Context::default();
        let mut shapes = Vec::new();
        for _ in 0..8 {
            shapes = run_modal_frame(&ctx, &mut app, Vec::new());
        }
        let print_pos = find_text_center(&shapes, "Print").unwrap();
        let _ = run_modal_frame(&ctx, &mut app, click_events(print_pos));

        for _ in 0..40 {
            let _ = run_modal_frame(&ctx, &mut app, Vec::new());
            if app.view.active_modal.is_none() && !app.is_print_active() {
                break;
            }
        }

        assert_eq!(app.view.active_modal, None);
        let calls = dispatched.borrow();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].1.len(), 2);
        for page in &calls[0].1 {
            assert!(page.width > 0 && page.height > 0);
            assert!(page.png_bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
        }
    }

    #[test]
    fn ctrl_p_shortcut_opens_print_modal_and_escape_cancels_active_print() {
        let gate = Arc::new(AtomicBool::new(false));
        let gate_worker = Arc::clone(&gate);
        let hooks = PlatformHooks {
            print_destination: PrintDestinationKind::DirectDefaultPrinter,
            print_pdf: Some(Arc::new(move |_, cancel, _, _| {
                while !gate_worker.load(std::sync::atomic::Ordering::Relaxed) {
                    if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                        return Err("Print cancelled.".to_string());
                    }
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                Ok("Printed.".to_string())
            })),
            ..PlatformHooks::default()
        };
        let mut app = PaperCraftApp::new(Session::default(), hooks);
        app.view.screen = AppScreen::Editor;
        app.view.motion.screen = motion::ScreenTransition::new(AppScreen::Editor);

        let ctx = egui::Context::default();
        let out_init = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 800.0),
                )),
                time: Some(0.02),
                predicted_dt: 0.016,
                ..Default::default()
            },
            |ui| app.show_ui(ui),
        );
        out_init.drop_without_applying_deltas();

        let out = ctx.run_ui(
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
            |ui| app.show_ui(ui),
        );
        out.drop_without_applying_deltas();
        assert_eq!(app.view.active_modal, Some(ActiveModal::Print));

        // Start print and press Escape while active -> cancels job and stays in modal with message.
        app.start_print_job(None, &ctx).unwrap();
        assert!(app.is_print_active());
        assert!(app.try_handle_modal_escape());
        assert!(!app.is_print_active());
        assert_eq!(
            app.view.print_feedback.as_ref().map(|(_, m)| m.as_str()),
            Some("Print cancelled.")
        );

        // Second Escape closes the Print modal cleanly.
        assert!(app.try_handle_modal_escape());
        assert_eq!(app.view.active_modal, None);
    }
}

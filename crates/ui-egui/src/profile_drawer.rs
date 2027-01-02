//! Right-hand Profile, Account Switching, Sync, Appearance & System drawer rendered on Home.

#[cfg(test)]
use egui::Color32;
use egui::{Margin, Sense, Stroke, Vec2};
use papercraft_sync::{SyncConnectionState, SyncStatusSummary};

use crate::PaperCraftApp;
use crate::account_modal::{
    AccountModalMode, BannerTone, ProfileSection, ServerProbeState, account_avatar_icon_and_colors,
    draw_active_pill, draw_status_banner, format_notebook_count, probe_all_known_servers,
    render_accounts_switcher_section, render_auth_banners, render_expired_session_reauth_box,
};
use crate::icons::{
    Icon, SwitchLayout, SwitchOption, ToggleSwitchRowSpec, compact_icon_button, paint_icon,
    segmented_switch, toggle_switch_row_detailed,
};
use crate::modal::{danger_action_button, primary_action_button, secondary_action_button};
use crate::sync_worker::complete_sign_out;
use crate::theme::Tokens;

/// Renders the Profile & Settings header, section switches, and scrollable body.
pub(crate) fn show_drawer_contents(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    if std::mem::take(&mut app.view.account.profile_probe_pending) {
        probe_all_known_servers(app, ui.ctx());
    }

    let summary = app.session.sync_status_summary();
    let cloud_pending = app.session.cloud_pending_changes_count();

    let avail_h = ui.available_height();
    let compact_vertical = avail_h < 320.0;
    let show_subtitle = !compact_vertical;
    if !compact_vertical {
        draw_profile_drawer_header(app, ui, &summary, show_subtitle, t);
        ui.separator();
    }

    let dt = ui.ctx().input(|i| i.stable_dt);
    let section_order = app.view.account.profile_section.flow_order();
    let section_key = (summary.signed_in, section_order as u8);
    if app
        .view
        .motion
        .profile_section
        .advance(section_key, section_order, dt)
    {
        ui.ctx().request_repaint();
    }
    let flow_opacity = app.view.motion.profile_section.opacity();
    let flow_offset_x = app.view.motion.profile_section.offset_x();

    let footer_h_id = ui.make_persistent_id("papercraft_profile_startup_footer_h");
    let footer_top_gap = 8.0_f32;
    let show_startup_card = app.view.account.profile_section == ProfileSection::Accounts
        && app.session.is_sync_persistence_enabled();
    let cached_footer_h = ui
        .ctx()
        .data(|d| d.get_temp::<f32>(footer_h_id))
        .unwrap_or(52.0);
    let avail_h = ui.available_height();
    let pin_startup_footer = show_startup_card
        && !compact_vertical
        && avail_h >= cached_footer_h + footer_top_gap + 140.0;

    let prev_spacing_y = ui.spacing().item_spacing.y;
    if pin_startup_footer {
        ui.spacing_mut().item_spacing.y = 0.0;
    }

    let profile_scroll_id =
        ui.make_persistent_id(egui::IdSalt::new("papercraft_inspector_profile_scroll"));
    let pending_scroll_y = crate::scrollbar::take_pending_offset(ui.ctx(), profile_scroll_id);
    let mut scroll = egui::ScrollArea::vertical()
        .id_salt("papercraft_inspector_profile_scroll")
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .auto_shrink([false, false]);
    if let Some(y) = pending_scroll_y {
        scroll = scroll.vertical_scroll_offset(y).animated(false);
    }
    if pin_startup_footer {
        let max_h = (avail_h - cached_footer_h - footer_top_gap).max(140.0);
        scroll = scroll.max_height(max_h);
    } else if compact_vertical {
        scroll = scroll.max_height(avail_h.max(48.0));
    }
    let ime_open = app.view.safe_insets.ime_bottom > 0.5;
    let scroll_out = scroll.show(ui, |ui| {
        ui.set_width(ui.available_width());
        if compact_vertical {
            draw_profile_drawer_header(app, ui, &summary, show_subtitle, t);
            ui.separator();
            ui.add_space(6.0);
        }
        let show_account_banners = !matches!(
            app.view.account.profile_section,
            ProfileSection::Appearance | ProfileSection::System
        );
        if show_account_banners {
            ui.spacing_mut().item_spacing.y = 0.0;
        }

        crate::motion::show_flow_content(ui, flow_opacity, flow_offset_x, |ui| {
            match app.view.account.profile_section {
                ProfileSection::Accounts => {
                    draw_active_account_summary_card(app, ui, &summary, cloud_pending, t);
                    ui.add_space(8.0);
                    render_accounts_switcher_section(app, ui, &summary, t);
                    if show_startup_card && !pin_startup_footer {
                        ui.add_space(footer_top_gap);
                        crate::inspector::card_frame(t).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            crate::account_modal::render_startup_picker_switch(app, ui, t, true);
                        });
                    }
                }
                ProfileSection::Appearance => {
                    crate::inspector::draw_appearance_tab_contents(app, ui, t);
                }
                ProfileSection::System => {
                    crate::inspector::draw_system_tab_contents(app, ui, t);
                }
            }
        });

        if show_account_banners {
            if let Some(ref err) = summary.last_error
                && app.view.account.error_message.is_none()
                && summary.connection == SyncConnectionState::Error
            {
                ui.add_space(8.0);
                draw_status_banner(ui, BannerTone::Error, err, t);
            } else if summary.signed_in
                && summary.last_error.is_none()
                && app.view.account.error_message.is_none()
                && app.view.account.profile_section == ProfileSection::Accounts
                && let Some(compat) = app.view.account.compatibility_for(&summary.server_url)
                && compat.is_warning()
                && let Some(warn) = compat.user_message()
            {
                ui.add_space(8.0);
                draw_status_banner(ui, BannerTone::Warning, &warn, t);
            }
            render_auth_banners(app, ui, t);
        }
        ui.add_space(if ime_open { 48.0 } else { 12.0 });
    });
    if scroll_out.inner_rect.width() >= 24.0 {
        let rail_right = scroll_out.inner_rect.right() + 12.0;
        let rail_top = scroll_out.inner_rect.top() + 2.0;
        let rail_bottom = (scroll_out.inner_rect.bottom() - 2.0).max(rail_top);
        let rail_rect = egui::Rect::from_min_max(
            egui::pos2(rail_right - 18.0, rail_top),
            egui::pos2(rail_right, rail_bottom),
        );
        let interactive = app.view.active_modal.is_none() && !app.view.motion.screen.is_exiting();
        crate::scrollbar::attach_vertical_to_scroll_area(
            ui,
            app,
            &scroll_out,
            rail_rect,
            2.5,
            interactive,
            t,
        );
    }

    if pin_startup_footer {
        ui.add_space(footer_top_gap);
        let footer_resp = ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = prev_spacing_y;
            crate::motion::show_flow_content(ui, flow_opacity, flow_offset_x, |ui| {
                crate::inspector::card_frame(t).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    crate::account_modal::render_startup_picker_switch(app, ui, t, true);
                });
            });
        });
        ui.spacing_mut().item_spacing.y = prev_spacing_y;
        let measured_h = footer_resp.response.rect.height();
        if (measured_h - cached_footer_h).abs() > 0.5 {
            ui.ctx()
                .data_mut(|d| d.insert_temp(footer_h_id, measured_h));
            ui.ctx().request_repaint();
        }
    }
}

fn draw_profile_drawer_header(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    _summary: &SyncStatusSummary,
    show_subtitle: bool,
    t: &Tokens,
) {
    draw_profile_main_header(app, ui, show_subtitle, t);
}

fn draw_profile_main_header(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    show_subtitle: bool,
    t: &Tokens,
) {
    let header_w = ui.available_width();
    let safe_w = crate::safe_viewport_rect(app, ui.ctx()).width();
    let show_close = safe_w < 540.0;
    let show_add = app.view.account.profile_section == ProfileSection::Accounts;
    let title_size = if header_w < 240.0 { 15.0 } else { 17.0 };
    let gap = ui.spacing().item_spacing.x;
    let close_reserve = if show_close { 30.0 + gap } else { 0.0 };
    let avail_for_add = header_w - close_reserve;
    let add_lbl = if avail_for_add >= 320.0 {
        Some("Add Account")
    } else if avail_for_add >= 240.0 {
        Some("Add")
    } else {
        None
    };
    let add_reserve = if show_add {
        match add_lbl {
            Some(lbl) => crate::icons::compact_icon_button_width(ui, lbl) + gap,
            None => 30.0 + gap,
        }
    } else {
        0.0
    };
    ui.horizontal(|ui| {
        ui.set_height(30.0);
        let (ir, _) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
        paint_icon(ui.painter(), ir, Icon::Account, t.accent_icon_fg());
        let title_max_w = (ui.available_width() - close_reserve - add_reserve).max(60.0);
        ui.scope(|ui| {
            ui.set_max_width(title_max_w);
            ui.add(
                egui::Label::new(crate::theme::ui_heading(
                    "Profile & Settings",
                    title_size,
                    t.text,
                ))
                .truncate(),
            );
        });
        if show_close || show_add {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if show_close
                    && compact_icon_button(ui, Icon::Close, None, false, true, t)
                        .on_hover_text("Close Profile & Settings drawer")
                        .clicked()
                {
                    app.view.inspector_open = false;
                }
                if show_add
                    && compact_icon_button(ui, Icon::Plus, add_lbl, false, true, t)
                        .on_hover_text("Sign in to a server or create another local account")
                        .clicked()
                {
                    app.view.account.add_account_mode =
                        crate::account_modal::AddAccountMode::Server;
                    crate::modal::open(app, crate::modal::ActiveModal::AddAccount);
                }
            });
        }
    });

    if show_subtitle {
        ui.add(
            egui::Label::new(crate::theme::ui_subtitle(
                "Accounts, appearance, and system.",
                t.text_muted,
            ))
            .wrap(),
        );
    }

    ui.add_space(6.0);
    draw_profile_subtabs(app, ui, t);
}

fn draw_profile_subtabs(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    let tabs = [
        (
            ProfileSection::Accounts,
            Icon::Account,
            "Profile",
            "Active account, saved local and server accounts",
        ),
        (
            ProfileSection::Appearance,
            Icon::Palette,
            "Appearance",
            "Studio theme, app interface scale, and automatic canvas color contrast",
        ),
        (
            ProfileSection::System,
            Icon::Info,
            "System",
            crate::inspector::system_tab_tooltip(),
        ),
    ];
    let active = match app.view.account.profile_section {
        ProfileSection::Accounts => Some(0),
        ProfileSection::Appearance => Some(1),
        ProfileSection::System => Some(2),
    };
    let options: Vec<SwitchOption<'_>> = tabs
        .iter()
        .map(|(_, icon, label, tip)| SwitchOption::new(Some(*icon), Some(label), tip, true))
        .collect();
    let (clicked, _) = segmented_switch(
        ui,
        "inspector_profile_subtabs",
        &options,
        active,
        SwitchLayout::EqualWidth,
        t,
    );
    if let Some(idx) = clicked
        && let Some((section, _, _, _)) = tabs.get(idx)
    {
        app.view.account.error_message = None;
        app.view.account.status_message = None;
        app.view.account.profile_section = *section;
    }
}

fn draw_active_account_summary_card(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    summary: &SyncStatusSummary,
    cloud_pending: usize,
    t: &Tokens,
) {
    let identity_key = if summary.signed_in {
        format!(
            "cloud:{}:{}:{}:{}",
            summary.server_url,
            summary.username.as_deref().unwrap_or(""),
            summary.display_name.as_deref().unwrap_or(""),
            summary.email.as_deref().unwrap_or("")
        )
    } else {
        format!(
            "local:{}:{}",
            summary.active_local_profile_id.as_deref().unwrap_or(""),
            summary.active_local_profile_name.as_deref().unwrap_or("")
        )
    };
    let dt = ui.ctx().input(|i| i.stable_dt);
    if app.view.motion.profile_identity.advance(identity_key, dt) {
        ui.ctx().request_repaint();
    }
    let identity_opacity = app.view.motion.profile_identity.opacity();
    let (primary, subtitle) = resolve_summary_identity(summary);
    let server_online = if summary.signed_in {
        summary.connection != SyncConnectionState::Offline
            && !matches!(
                app.view.account.probe_for(&summary.server_url),
                ServerProbeState::Failed { .. }
            )
    } else {
        false
    };
    let active_acct = summary
        .signed_in
        .then(|| app.session.active_account_session().cloned())
        .flatten();
    let mut open_encryption_info = false;
    crate::squircle::SquircleFrame::new()
        .fill(t.field_bg)
        .stroke(Stroke::new(1.0, t.surface_rim()))
        .corner_radius(12)
        .inner_margin(Margin::same(10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.multiply_opacity(identity_opacity);

            if draw_active_account_header(ui, summary, server_online, &primary, &subtitle, t) {
                open_encryption_info = true;
            }
            ui.add_space(8.0);
            draw_active_account_summary_well(
                ui,
                summary,
                server_online,
                app.session.notebooks.len(),
                cloud_pending,
                t,
            );
            if summary.signed_in {
                ui.add_space(8.0);
                draw_session_state_sync_toggle(app, ui, t);
            }
            ui.add_space(8.0);
            draw_active_account_actions(app, ui, summary, t);
            draw_active_account_alerts(app, ui, active_acct.as_ref(), cloud_pending, t);
        });
    if open_encryption_info {
        crate::modal::open(app, crate::modal::ActiveModal::EncryptionInfo);
    }
}

fn draw_active_account_header(
    ui: &mut egui::Ui,
    summary: &SyncStatusSummary,
    server_online: bool,
    primary: &str,
    subtitle: &str,
    t: &Tokens,
) -> bool {
    let mut open_encryption_info = false;
    let (acct_icon, icon_fg, icon_bg, icon_border) =
        account_avatar_icon_and_colors(summary.signed_in, server_online, t);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        crate::squircle::SquircleFrame::new()
            .fill(icon_bg)
            .stroke(Stroke::new(1.0, icon_border))
            .corner_radius(10)
            .inner_margin(Margin::same(8))
            .show(ui, |ui| {
                let (ir, _) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
                paint_icon(ui.painter(), ir, acct_icon, icon_fg);
            });

        ui.vertical(|ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 2.0;
            if ui.available_width() < 150.0 {
                ui.add(
                    egui::Label::new(crate::theme::ui_heading(primary, 15.5, t.text)).truncate(),
                );
                ui.horizontal(|ui| {
                    draw_active_pill(ui, t);
                    if summary.signed_in
                        && crate::e2ee_modal::draw_encryption_info_button(
                            ui,
                            summary.encryption_mode,
                            t,
                        )
                        .clicked()
                    {
                        open_encryption_info = true;
                    }
                });
            } else {
                ui.horizontal(|ui| {
                    let encrypt_btn_reserve = if summary.signed_in { 36.0 } else { 0.0 };
                    let name_max_w = (ui.available_width() - 78.0 - encrypt_btn_reserve).max(48.0);
                    ui.scope(|ui| {
                        ui.set_max_width(name_max_w);
                        ui.add(
                            egui::Label::new(crate::theme::ui_heading(primary, 15.5, t.text))
                                .truncate(),
                        );
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        draw_active_pill(ui, t);
                        if summary.signed_in
                            && crate::e2ee_modal::draw_encryption_info_button(
                                ui,
                                summary.encryption_mode,
                                t,
                            )
                            .clicked()
                        {
                            open_encryption_info = true;
                        }
                    });
                });
            }
            if !subtitle.is_empty() {
                ui.add(egui::Label::new(crate::theme::ui_caption(subtitle, t.text_muted)).wrap());
            }
        });
    });
    open_encryption_info
}

fn draw_active_account_summary_well(
    ui: &mut egui::Ui,
    summary: &SyncStatusSummary,
    server_online: bool,
    notebook_count: usize,
    cloud_pending: usize,
    t: &Tokens,
) {
    let (_, icon_fg, _, _) = account_avatar_icon_and_colors(summary.signed_in, server_online, t);
    let nb_label = format_notebook_count(notebook_count);
    crate::inspector::recessed_well_frame(t).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 5.0;
        if summary.signed_in {
            crate::inspector::draw_info_row(ui, "Account", "Server", icon_fg, None, t);
            let url = summary.server_url.trim();
            if !url.is_empty() {
                crate::inspector::draw_info_row(ui, "Server", url, t.text, Some(url), t);
            }
            crate::inspector::draw_info_row(ui, "Notebooks", &nb_label, t.text, None, t);
            if summary.encryption_mode.is_end_to_end() {
                crate::inspector::draw_info_row(
                    ui,
                    "Privacy",
                    "End-to-End (E2EE)",
                    t.warning_fg,
                    Some(crate::e2ee_modal::E2EE_NON_RECOVERABLE_TOOLTIP),
                    t,
                );
            } else if summary.encryption_mode.is_server_managed() {
                crate::inspector::draw_info_row(
                    ui,
                    "Privacy",
                    "Standard Encryption",
                    t.accent,
                    Some("Encrypted Storage & Sync (Server-Managed Recovery)"),
                    t,
                );
            }
            if cloud_pending > 0 {
                let pending_text = format!("{cloud_pending} pending");
                crate::inspector::draw_info_row(
                    ui,
                    "Pending sync",
                    &pending_text,
                    t.warning_fg,
                    None,
                    t,
                );
            }
        } else {
            crate::inspector::draw_info_row(ui, "Account", "Local", t.accent, None, t);
            crate::inspector::draw_info_row(ui, "Notebooks", &nb_label, t.text, None, t);
            if summary.encryption_mode.is_end_to_end() {
                crate::inspector::draw_info_row(
                    ui,
                    "Privacy",
                    "End-to-End (E2EE)",
                    t.warning_fg,
                    Some(crate::e2ee_modal::E2EE_NON_RECOVERABLE_TOOLTIP),
                    t,
                );
            } else if summary.encryption_mode.is_server_managed() {
                crate::inspector::draw_info_row(
                    ui,
                    "Privacy",
                    "Standard Encryption",
                    t.accent,
                    Some("Encrypted Storage & Sync (Server-Managed Recovery)"),
                    t,
                );
            }
        }
    });
}

fn open_convert_active_local_account(app: &mut PaperCraftApp) -> bool {
    if let Some(active_local) = app.session.active_local_profile().cloned() {
        app.view.account.convert_source_profile_id = active_local.local_profile_id;
        app.view.account.convert_source_nickname = active_local.nickname;
        app.view.account.convert_source_notebook_count = app.session.notebooks.len();
        app.view.account.convert_email.clear();
        app.view.account.convert_password.clear();
        app.view.account.convert_confirm_password.clear();
        app.view.account.convert_show_password = false;
        app.view.account.convert_error = None;
        crate::modal::open(app, crate::modal::ActiveModal::ConvertLocalAccount);
        true
    } else {
        false
    }
}

fn draw_active_account_edit_button(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    tip: &str,
    t: &Tokens,
) {
    if secondary_action_button(ui, "Edit", true, t)
        .on_hover_text(tip)
        .clicked()
    {
        app.view.account.modal_mode = AccountModalMode::Edit;
        crate::modal::open(app, crate::modal::ActiveModal::AccountSync);
    }
}

fn draw_session_state_sync_toggle(app: &mut PaperCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    let mut sync_session = app.session.is_sync_session_state_enabled();
    let resp = toggle_switch_row_detailed(
        ui,
        "profile_sync_session_state_switch",
        ToggleSwitchRowSpec {
            label: "Sync session state",
            subtitle: Some(
                "Share your last open notebook and page view on this device. Window layout stays local.",
            ),
            tooltip: "Opt-in per device. When on, syncs your last opened notebook and view position across signed-in devices that also enable this toggle. Desktop window size, state, and monitor always stay local.",
            enabled: true,
            min_height: 0.0,
        },
        &mut sync_session,
        t,
    );
    if resp.changed() {
        let _ = app.session.execute(
            "sync.setPreferenceSync",
            &serde_json::json!({ "sync_session_state": sync_session }),
        );
        if sync_session {
            crate::sync_worker::request_remote_session_state_pull(app, ui.ctx());
        }
    }
}

fn draw_active_account_actions(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    summary: &SyncStatusSummary,
    t: &Tokens,
) {
    if !summary.signed_in && app.session.active_local_profile().is_none() {
        return;
    }
    if summary.signed_in {
        let edit_tip = "Edit profile, security, or sync server settings";
        if ui.available_width() >= 215.0 {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if danger_action_button(ui, "Sign Out", true, t).clicked() {
                    complete_sign_out(app, ui.ctx());
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    draw_active_account_edit_button(app, ui, edit_tip, t);
                });
            });
        } else {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                if danger_action_button(ui, "Sign Out", true, t).clicked() {
                    complete_sign_out(app, ui.ctx());
                }
                draw_active_account_edit_button(app, ui, edit_tip, t);
            });
        }
    } else {
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if primary_action_button(ui, "Sync", true, t)
                    .on_hover_text("Upload and sync this local account with a server")
                    .clicked()
                {
                    let _ = open_convert_active_local_account(app);
                }
                draw_active_account_edit_button(
                    app,
                    ui,
                    "Manage this local account or upload it to a server",
                    t,
                );
            });
        });
    }
}

fn draw_active_account_alerts(
    app: &mut PaperCraftApp,
    ui: &mut egui::Ui,
    active_acct: Option<&papercraft_sync::ActiveAccountSession>,
    cloud_pending: usize,
    t: &Tokens,
) {
    let Some(acct) = active_acct else {
        return;
    };
    if app.session.is_session_expired() {
        ui.add_space(4.0);
        render_expired_session_reauth_box(app, ui, acct, cloud_pending, "summary_reauth_pw", t);
    }
}

fn resolve_summary_identity(summary: &SyncStatusSummary) -> (String, String) {
    if summary.signed_in {
        let disp = summary
            .display_name
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .or(summary.username.as_deref())
            .unwrap_or("Account")
            .to_string();
        let email_or_handle = match (
            summary.email.as_deref().filter(|s| !s.trim().is_empty()),
            summary.username.as_deref().filter(|s| !s.trim().is_empty()),
        ) {
            (Some(e), Some(u)) => format!("{e} · @{u}"),
            (Some(e), None) => e.to_string(),
            (None, Some(u)) => format!("@{u}"),
            (None, None) => String::new(),
        };
        (disp, email_or_handle)
    } else {
        let nick = summary
            .active_local_profile_name
            .clone()
            .unwrap_or_else(|| "Personal".to_string());
        (nick, "Stored on this device".to_string())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::account_modal::{AddAccountMode, AuthTab};
    use crate::sync_worker::{SyncWorkerEvent, apply_worker_event};
    use egui::{Shape, epaint::ClippedShape};
    use papercraft_sync::ActiveAccountSession;
    use papercraft_sync_protocol::{DEFAULT_SERVER_URL, SyncPullResponse, UserProfile};

    fn collect_text(shapes: &[ClippedShape]) -> String {
        let mut out = String::new();
        fn visit(shape: &Shape, buf: &mut String) {
            match shape {
                Shape::Text(text) => {
                    buf.push_str(text.galley.text());
                    buf.push('\n');
                }
                Shape::Vec(items) => {
                    for item in items {
                        visit(item, buf);
                    }
                }
                _ => {}
            }
        }
        for clipped in shapes {
            visit(&clipped.shape, &mut out);
        }
        out
    }

    fn render_drawer_text(ctx: &egui::Context, app: &mut PaperCraftApp) -> String {
        let mut text = String::new();
        for step in 0..8 {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 960.0),
                )),
                time: Some(f64::from(step) * 0.05),
                predicted_dt: 0.05,
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                crate::theme::apply_visuals(ui.ctx(), app.session.prefs.theme);
                crate::inspector::show(app, ui);
            });
            text = collect_text(&out.shapes);
            out.drop_without_applying_deltas();
        }
        text
    }

    #[test]
    fn signed_out_add_account_modal_transitions_into_password_reset_flow() {
        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();
        app.view.account.add_account_mode = AddAccountMode::Server;
        crate::modal::open(&mut app, crate::modal::ActiveModal::AddAccount);
        app.view.account.tab = AuthTab::CreateAccount;

        let mut signup_text = String::new();
        for step in 0..6 {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280.0, 800.0),
                    )),
                    time: Some(f64::from(step) * 0.05),
                    predicted_dt: 0.05,
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_visuals(ui.ctx(), app.session.prefs.theme);
                    crate::modal::show(&mut app, ui);
                },
            );
            signup_text = collect_text(&out.shapes);
            out.drop_without_applying_deltas();
        }
        assert!(signup_text.contains("Add Account"));
        assert!(signup_text.contains("Sync Server"));
        assert!(signup_text.contains("Username"));
        assert!(signup_text.contains("Display Name"));
        assert!(signup_text.contains("Confirm Password"));
        assert!(signup_text.contains("Create & Connect"));

        app.view.account.tab = AuthTab::SignIn;
        let session_gen = app.sync_worker.current_session_generation();
        apply_worker_event(
            &mut app,
            &ctx,
            SyncWorkerEvent::PasswordResetRequired {
                session_generation: session_gen,
                identifier: "maria@example.com".to_string(),
                prefill_code: Some("ABCD-EFGH-JKLM".to_string()),
                message: "Temporary password verified. Choose a new password.".to_string(),
            },
        );
        assert!(app.view.account.password_reset.active);
        assert_eq!(
            app.view.account.password_reset.recovery_code,
            "ABCD-EFGH-JKLM"
        );
        let mut reset_text = String::new();
        for step in 0..6 {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280.0, 800.0),
                    )),
                    time: Some(0.5 + f64::from(step) * 0.05),
                    predicted_dt: 0.05,
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_visuals(ui.ctx(), app.session.prefs.theme);
                    crate::modal::show(&mut app, ui);
                },
            );
            reset_text = collect_text(&out.shapes);
            out.drop_without_applying_deltas();
        }
        assert!(reset_text.contains("Reset Password"));
        assert!(reset_text.contains("Temporary Recovery Code"));
        assert!(reset_text.contains("Reset & Sign In"));
    }

    #[test]
    fn signed_in_profile_drawer_renders_all_sections_in_light_and_dark() {
        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();
        let _ = app
            .session
            .execute("profile.create", &serde_json::json!({ "nickname": "Ana" }));
        let acct = ActiveAccountSession {
            server_url: DEFAULT_SERVER_URL.to_string(),
            user: UserProfile {
                user_id: "u-prof-1".to_string(),
                email: Some("alex@example.com".to_string()),
                username: "alex_notes".to_string(),
                display_name: "Alex Silva".to_string(),
                created_at_ms: 1000,
                must_change_password: false,
                e2ee_state: Default::default(),
                encryption_mode: Default::default(),
            },
            access_token: "acc".to_string(),
            refresh_token: "ref".to_string(),
            access_expires_at_ms: 99_999,
            refresh_expires_at_ms: 99_999,
            device_name: "Desk".to_string(),
            last_auth_ms: 1000,
            server_id: None,
        };
        let empty_pull = SyncPullResponse {
            server_cursor: 0,
            user: acct.user.clone(),
            notebooks: Vec::new(),
            folders: Vec::new(),
            studio_prefs: None,
            session_state: None,
            e2ee_state: Default::default(),
            encryption_mode: Default::default(),
            e2ee_key_bundle: None,
        };
        app.session.enter_online_server_session(acct, empty_pull);
        crate::open_profile_drawer(&mut app);
        assert!(app.view.inspector_open);
        assert_eq!(app.view.account.profile_section, ProfileSection::Accounts);

        fn assert_contains_all(haystack: &str, needles: &[&str]) {
            for needle in needles {
                assert!(
                    haystack.contains(needle),
                    "missing {needle:?} in {haystack}"
                );
            }
        }

        let accts_text = render_drawer_text(&ctx, &mut app);
        assert!(
            !accts_text.lines().any(|line| line == "Settings"),
            "Home Profile drawer must not show Settings switch: {accts_text}"
        );
        assert!(
            !accts_text.lines().any(|line| line == "Details"),
            "Home Profile drawer must not show segmented Details switch: {accts_text}"
        );
        assert!(
            !accts_text.contains("Server (0)") && !accts_text.contains("Server Accounts (0)"),
            "empty Server group must not render in Other Accounts: {accts_text}"
        );
        assert!(
            !accts_text.lines().any(|line| line == "Sync"),
            "Home Profile drawer must not show standalone Sync tab or button: {accts_text}"
        );
        assert!(
            !accts_text.contains("Forget"),
            "Forget action belongs inside the unified Edit modal: {accts_text}"
        );
        assert_contains_all(
            &accts_text,
            &[
                "Profile & Settings",
                "Profile",
                "Appearance",
                "System",
                "Active",
                "Alex Silva",
                "@alex_notes",
                "Edit",
                "Sign Out",
                "Other Accounts",
                "Local (1)",
                "Add Account",
                "Ana",
            ],
        );

        app.view.account.profile_section = ProfileSection::Appearance;
        let _ = app
            .session
            .execute("theme.set", &serde_json::json!({ "theme": "Dark" }));
        let appearance_text = render_drawer_text(&ctx, &mut app);
        assert!(
            !appearance_text.contains("Add Account"),
            "Appearance tab should hide Add Account action: {appearance_text}"
        );
        assert_contains_all(
            &appearance_text,
            &[
                "Profile & Settings",
                "Dark",
                "Built-in · Dark studio",
                "How Infinite works",
                "Auto-adapt canvas colors to theme",
                "App Scale",
                "100%",
            ],
        );

        app.view.account.profile_section = ProfileSection::System;
        let _ = app
            .session
            .execute("theme.set", &serde_json::json!({ "theme": "Light" }));
        let system_text = render_drawer_text(&ctx, &mut app);
        assert!(
            !system_text.contains("Add Account"),
            "System tab should hide Add Account action: {system_text}"
        );
        assert_contains_all(
            &system_text,
            &[
                "Profile & Settings",
                "System Info",
                "Version",
                "Platform",
                "Renderer",
                "Workspace",
                "Notebooks",
                "Storage",
            ],
        );
        #[cfg(not(target_arch = "wasm32"))]
        assert_contains_all(&system_text, &["App Updates"]);
    }

    #[test]
    fn signed_out_profile_drawer_exposes_accounts_details_and_sync_in_light_and_dark() {
        let ctx = egui::Context::default();
        let mut session = papercraft_engine::Session::open_web_cache(None);
        session
            .execute(
                "profile.completeFirstAccess",
                &serde_json::json!({ "nickname": "Mia" }),
            )
            .unwrap();
        let mut app = PaperCraftApp::new(session, crate::PlatformHooks::default());
        app.view.active_modal = None;
        app.web_storage_status = Some(crate::WebStorageStatus {
            backend: crate::WebStorageBackend::IndexedDb,
            persisted: Some(true),
            usage_bytes: Some(2 * 1024 * 1024),
            quota_bytes: Some(128 * 1024 * 1024),
            in_flight: false,
            has_unsaved_error: false,
            quota_exceeded: false,
            last_error: None,
            other_tab_active: false,
            cross_tab_syncing: false,
            cross_tab_error: None,
            ..crate::WebStorageStatus::default()
        });
        crate::open_profile_drawer(&mut app);
        let acct_text = render_drawer_text(&ctx, &mut app);
        assert!(acct_text.contains("Active"), "{acct_text}");
        assert!(!acct_text.contains("Connect Server"), "{acct_text}");
        assert!(!acct_text.contains("Upload to Server"), "{acct_text}");
        assert!(
            acct_text.lines().any(|line| line == "Sync"),
            "Active local card must show Sync button: {acct_text}"
        );
        assert!(
            !acct_text.lines().any(|line| line == "Login"),
            "Active local card must not show Login button: {acct_text}"
        );
        assert!(acct_text.contains("Edit"), "{acct_text}");
        assert!(
            !acct_text.lines().any(|line| line == "Details"),
            "Home Profile drawer must not show segmented Details switch: {acct_text}"
        );
        assert!(
            !acct_text.contains("Local Accounts (0)") && !acct_text.contains("Local (0)"),
            "empty Local group must not render: {acct_text}"
        );
        assert!(acct_text.contains("Other Accounts"), "{acct_text}");
        assert!(
            acct_text.contains("No other accounts saved on this device."),
            "{acct_text}"
        );
        assert!(acct_text.contains("Add Account"), "{acct_text}");
        assert!(acct_text.contains("Mia"), "{acct_text}");

        app.view.account.profile_section = ProfileSection::System;
        let _ = app
            .session
            .execute("theme.set", &serde_json::json!({ "theme": "Dark" }));
        let sys_text = render_drawer_text(&ctx, &mut app);
        assert!(sys_text.contains("IndexedDB"), "{sys_text}");
        assert!(sys_text.contains("2.0 MB / 128.0 MB"), "{sys_text}");
    }

    #[test]
    fn profile_section_transitions_animate_smoothly_in_drawer() {
        fn settle_drawer(ctx: &egui::Context, app: &mut PaperCraftApp, time: &mut f64) {
            for _ in 0..12 {
                *time += 0.04;
                let out = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(1280.0, 800.0),
                        )),
                        time: Some(*time),
                        predicted_dt: 0.04,
                        ..Default::default()
                    },
                    |ui| {
                        crate::theme::apply_visuals(ui.ctx(), app.session.prefs.theme);
                        crate::inspector::show(app, ui);
                    },
                );
                out.drop_without_applying_deltas();
            }
        }

        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();
        crate::open_profile_drawer(&mut app);

        let mut time = 0.0_f64;
        settle_drawer(&ctx, &mut app, &mut time);
        assert!(
            (app.view.motion.profile_section.opacity() - 1.0).abs() <= f32::EPSILON,
            "expected settled initial profile section"
        );

        app.view.account.profile_section = ProfileSection::Appearance;
        time += 0.02;
        let out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 960.0),
                )),
                time: Some(time),
                predicted_dt: 0.02,
                ..Default::default()
            },
            |ui| {
                crate::theme::apply_visuals(ui.ctx(), app.session.prefs.theme);
                crate::inspector::show(&mut app, ui);
            },
        );
        out.drop_without_applying_deltas();
        assert!(
            app.view.motion.profile_section.opacity() < 1.0,
            "expected active profile_section transition opacity < 1.0, got {}",
            app.view.motion.profile_section.opacity()
        );
        settle_drawer(&ctx, &mut app, &mut time);
        assert!(
            (app.view.motion.profile_section.opacity() - 1.0).abs() <= f32::EPSILON,
            "expected settled profile_section after animation"
        );
    }

    #[test]
    fn editor_inspector_hides_profile_switch_and_profile_controls() {
        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();
        app.view.active_modal = None;
        crate::open_profile_drawer(&mut app);
        app.view.screen = crate::AppScreen::Editor;

        let mut text = String::new();
        for step in 0..8 {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280.0, 800.0),
                    )),
                    time: Some(f64::from(step) * 0.04),
                    predicted_dt: 0.04,
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_light_visuals(ui.ctx());
                    crate::inspector::show(&mut app, ui);
                },
            );
            text = collect_text(&out.shapes);
            out.drop_without_applying_deltas();
        }
        assert!(text.contains("Settings"), "{text}");
        assert!(text.contains("Pen"), "{text}");
        assert!(text.contains("Appearance"), "{text}");
        assert!(text.contains("System"), "{text}");
        assert!(!text.contains("Profile & Settings"), "{text}");
        assert!(!text.contains("Profile & Sync"), "{text}");
        assert!(!text.contains("Add Account"), "{text}");
    }

    #[test]
    fn active_account_card_sits_above_subtabs_and_excludes_active_from_lists() {
        fn render_text_ys(
            ctx: &egui::Context,
            app: &mut PaperCraftApp,
            start_t: f64,
        ) -> Vec<(String, f32)> {
            fn collect(shape: &Shape, out: &mut Vec<(String, f32)>) {
                match shape {
                    Shape::Text(text) => {
                        out.push((
                            text.galley.text().to_string(),
                            text.visual_bounding_rect().center().y,
                        ));
                    }
                    Shape::Vec(items) => {
                        for item in items {
                            collect(item, out);
                        }
                    }
                    _ => {}
                }
            }

            let mut out_items = Vec::new();
            for step in 0..8 {
                let out = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(1280.0, 900.0),
                        )),
                        time: Some(start_t + f64::from(step) * 0.04),
                        predicted_dt: 0.04,
                        ..Default::default()
                    },
                    |ui| {
                        crate::theme::apply_visuals(ui.ctx(), app.session.prefs.theme);
                        crate::inspector::show(app, ui);
                    },
                );
                out_items.clear();
                for clipped in &out.shapes {
                    collect(&clipped.shape, &mut out_items);
                }
                out.drop_without_applying_deltas();
            }
            out_items
        }

        let ctx = egui::Context::default();
        let mut session = papercraft_engine::Session::open_web_cache(None);
        session
            .execute(
                "profile.completeFirstAccess",
                &serde_json::json!({ "nickname": "Alyx" }),
            )
            .unwrap();
        let _ = session
            .execute(
                "profile.create",
                &serde_json::json!({ "nickname": "Work", "switch_now": false }),
            )
            .unwrap();
        let mut app = PaperCraftApp::new(session, crate::PlatformHooks::default());
        app.view.active_modal = None;
        crate::open_profile_drawer(&mut app);

        let local_items = render_text_ys(&ctx, &mut app, 0.0);
        let header_y = local_items
            .iter()
            .find(|(label, _)| label == "Profile & Settings")
            .map(|(_, y)| *y)
            .expect("Profile & Settings header");
        let alyx_ys: Vec<f32> = local_items
            .iter()
            .filter(|(label, _)| label == "Alyx")
            .map(|(_, y)| *y)
            .collect();
        let other_accts_y = local_items
            .iter()
            .find(|(label, _)| label == "Other Accounts")
            .map(|(_, y)| *y)
            .expect("Other Accounts card header");
        let add_acct_y = local_items
            .iter()
            .find(|(label, _)| label == "Add Account")
            .map(|(_, y)| *y)
            .expect("Add Account header button");
        let local_header_y = local_items
            .iter()
            .find(|(label, _)| label == "Local (1)")
            .map(|(_, y)| *y)
            .expect("Local (1) header");
        let work_y = local_items
            .iter()
            .find(|(label, _)| label == "Work")
            .map(|(_, y)| *y)
            .expect("inactive Work local profile");
        assert_eq!(
            alyx_ys.len(),
            1,
            "active local account must appear only in hero card: {local_items:?}"
        );
        assert!(
            (add_acct_y - header_y).abs() < 8.0,
            "Add Account should align with Profile & Settings header: {local_items:?}"
        );
        assert!(
            add_acct_y < alyx_ys[0]
                && alyx_ys[0] < other_accts_y
                && other_accts_y < local_header_y
                && local_header_y < work_y,
            "unexpected local drawer hierarchy: {local_items:?}"
        );

        // Now add a remembered server account "Bob" and sign in as active server account "Alex Silva".
        let bob = ActiveAccountSession {
            server_url: DEFAULT_SERVER_URL.to_string(),
            user: UserProfile {
                user_id: "u-bob".to_string(),
                email: Some("bob@example.com".to_string()),
                username: "bob_notes".to_string(),
                display_name: "Bob".to_string(),
                created_at_ms: 1000,
                must_change_password: false,
                e2ee_state: Default::default(),
                encryption_mode: Default::default(),
            },
            access_token: "acc-b".to_string(),
            refresh_token: "ref-b".to_string(),
            access_expires_at_ms: 99_999,
            refresh_expires_at_ms: 99_999,
            device_name: "Desk".to_string(),
            last_auth_ms: 1000,
            server_id: None,
        };
        app.session.enter_online_server_session(
            bob.clone(),
            SyncPullResponse {
                server_cursor: 0,
                user: bob.user,
                notebooks: Vec::new(),
                folders: Vec::new(),
                studio_prefs: None,
                session_state: None,
                e2ee_state: Default::default(),
                encryption_mode: Default::default(),
                e2ee_key_bundle: None,
            },
        );
        assert!(app.session.sign_out_from_server_session());

        let alex = ActiveAccountSession {
            server_url: DEFAULT_SERVER_URL.to_string(),
            user: UserProfile {
                user_id: "u-alex".to_string(),
                email: Some("alex@example.com".to_string()),
                username: "alex_notes".to_string(),
                display_name: "Alex Silva".to_string(),
                created_at_ms: 2000,
                must_change_password: false,
                e2ee_state: Default::default(),
                encryption_mode: Default::default(),
            },
            access_token: "acc-a".to_string(),
            refresh_token: "ref-a".to_string(),
            access_expires_at_ms: 99_999,
            refresh_expires_at_ms: 99_999,
            device_name: "Desk".to_string(),
            last_auth_ms: 2000,
            server_id: None,
        };
        app.session.enter_online_server_session(
            alex.clone(),
            SyncPullResponse {
                server_cursor: 0,
                user: alex.user,
                notebooks: Vec::new(),
                folders: Vec::new(),
                studio_prefs: None,
                session_state: None,
                e2ee_state: Default::default(),
                encryption_mode: Default::default(),
                e2ee_key_bundle: None,
            },
        );

        let server_items = render_text_ys(&ctx, &mut app, 1.0);
        let alex_ys: Vec<f32> = server_items
            .iter()
            .filter(|(label, _)| label == "Alex Silva")
            .map(|(_, y)| *y)
            .collect();
        let s_other_hdr_y = server_items
            .iter()
            .find(|(label, _)| label == "Other Accounts")
            .map(|(_, y)| *y)
            .expect("Other Accounts card header");
        let s_local_hdr_y = server_items
            .iter()
            .find(|(label, _)| label == "Local (2)")
            .map(|(_, y)| *y)
            .expect("Local (2) header");
        let s_server_hdr_y = server_items
            .iter()
            .find(|(label, _)| label == "Server (1)")
            .map(|(_, y)| *y)
            .expect("Server (1) header");
        let bob_y = server_items
            .iter()
            .find(|(label, _)| label == "Bob")
            .map(|(_, y)| *y)
            .expect("inactive remembered server account Bob");
        assert_eq!(
            alex_ys.len(),
            1,
            "active server account must appear only in hero card: {server_items:?}"
        );
        assert!(
            alex_ys[0] < s_other_hdr_y
                && s_other_hdr_y < s_local_hdr_y
                && s_local_hdr_y < s_server_hdr_y
                && s_server_hdr_y < bob_y,
            "unexpected signed-in drawer hierarchy: {server_items:?}"
        );
    }

    #[test]
    fn active_account_card_places_type_badge_right_below_active_without_overlap() {
        fn collect_text_rects(
            ctx: &egui::Context,
            app: &mut PaperCraftApp,
            start_t: f64,
        ) -> Vec<(String, egui::Rect)> {
            fn visit(shape: &Shape, out: &mut Vec<(String, egui::Rect)>) {
                match shape {
                    Shape::Text(text) => {
                        out.push((text.galley.text().to_string(), text.visual_bounding_rect()));
                    }
                    Shape::Vec(items) => {
                        for item in items {
                            visit(item, out);
                        }
                    }
                    _ => {}
                }
            }

            let mut out_rects = Vec::new();
            for step in 0..8 {
                let out = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(1280.0, 900.0),
                        )),
                        time: Some(start_t + f64::from(step) * 0.04),
                        predicted_dt: 0.04,
                        ..Default::default()
                    },
                    |ui| {
                        crate::theme::apply_visuals(ui.ctx(), app.session.prefs.theme);
                        crate::inspector::show(app, ui);
                    },
                );
                out_rects.clear();
                for clipped in &out.shapes {
                    visit(&clipped.shape, &mut out_rects);
                }
                out.drop_without_applying_deltas();
            }
            out_rects
        }

        fn find_rect(rects: &[(String, egui::Rect)], needle: &str) -> egui::Rect {
            rects
                .iter()
                .find(|(text, _)| text == needle)
                .map(|(_, rect)| *rect)
                .unwrap_or_else(|| panic!("missing text {needle:?} in {rects:?}"))
        }

        let ctx = egui::Context::default();
        let mut session = papercraft_engine::Session::open_web_cache(None);
        session
            .execute(
                "profile.completeFirstAccess",
                &serde_json::json!({ "nickname": "alyx" }),
            )
            .unwrap();
        let mut app = PaperCraftApp::new(session, crate::PlatformHooks::default());
        app.view.active_modal = None;
        crate::open_profile_drawer(&mut app);

        let local_rects = collect_text_rects(&ctx, &mut app, 0.0);
        let name_r = find_rect(&local_rects, "alyx");
        let _active_r = find_rect(&local_rects, "Active");
        let sub_r = find_rect(&local_rects, "Stored on this device");
        let acct_lbl_r = find_rect(&local_rects, "Account");
        let _local_val_r = find_rect(&local_rects, "Local");
        let nb_lbl_r = find_rect(&local_rects, "Notebooks");
        let edit_r = find_rect(&local_rects, "Edit");
        let sync_r = find_rect(&local_rects, "Sync");
        assert!(
            !local_rects.iter().any(|(text, _)| text == "Login"),
            "Local card should not show Login button: {local_rects:?}"
        );
        assert!(
            !local_rects.iter().any(|(text, _)| text == "Connect Server"),
            "Local card should not show Connect Server: {local_rects:?}"
        );
        assert!(
            !local_rects
                .iter()
                .any(|(text, _)| text == "Upload to Server"),
            "Local card should not show Upload to Server: {local_rects:?}"
        );

        assert!(
            sub_r.top() > name_r.bottom(),
            "Local subtitle ({sub_r:?}) should sit below account name ({name_r:?})"
        );
        assert!(
            (sub_r.left() - name_r.left()).abs() < 6.0,
            "Local subtitle ({sub_r:?}) should align under account name ({name_r:?})"
        );
        assert!(
            acct_lbl_r.top() > sub_r.bottom(),
            "Well Account row ({acct_lbl_r:?}) should sit below subtitle ({sub_r:?})"
        );
        assert!(
            nb_lbl_r.top() > acct_lbl_r.bottom(),
            "Well Notebooks row ({nb_lbl_r:?}) should sit below Account row ({acct_lbl_r:?})"
        );
        assert!(
            edit_r.top() > nb_lbl_r.bottom() && sync_r.top() > nb_lbl_r.bottom(),
            "Action buttons (edit={edit_r:?}, sync={sync_r:?}) should sit below well ({nb_lbl_r:?})"
        );
        assert!(
            edit_r.right() < sync_r.left(),
            "Expected Edit left of Sync on bottom right: edit={edit_r:?}, sync={sync_r:?}"
        );

        let acct = ActiveAccountSession {
            server_url: DEFAULT_SERVER_URL.to_string(),
            user: UserProfile {
                user_id: "u-layout".to_string(),
                email: Some("alex@example.com".to_string()),
                username: "alex_notes".to_string(),
                display_name: "Alex Silva".to_string(),
                created_at_ms: 1000,
                must_change_password: false,
                e2ee_state: Default::default(),
                encryption_mode: Default::default(),
            },
            access_token: "acc".to_string(),
            refresh_token: "ref".to_string(),
            access_expires_at_ms: 99_999,
            refresh_expires_at_ms: 99_999,
            device_name: "Desk".to_string(),
            last_auth_ms: 1000,
            server_id: None,
        };
        let empty_pull = SyncPullResponse {
            server_cursor: 0,
            user: acct.user.clone(),
            notebooks: Vec::new(),
            folders: Vec::new(),
            studio_prefs: None,
            session_state: None,
            e2ee_state: Default::default(),
            encryption_mode: Default::default(),
            e2ee_key_bundle: None,
        };
        app.session.enter_online_server_session(acct, empty_pull);

        let server_rects = collect_text_rects(&ctx, &mut app, 1.0);
        assert!(
            !server_rects
                .iter()
                .any(|(text, _)| text == "Synced" || text == "Sync Now"),
            "Active server card must omit Synced pill and Sync Now button: {server_rects:?}"
        );
        let s_name_r = find_rect(&server_rects, "Alex Silva");
        let s_sub_r = find_rect(&server_rects, "alex@example.com · @alex_notes");
        let _s_active_r = find_rect(&server_rects, "Active");
        let s_acct_lbl_r = find_rect(&server_rects, "Account");
        let s_server_rects: Vec<egui::Rect> = server_rects
            .iter()
            .filter(|(text, _)| text == "Server")
            .map(|(_, r)| *r)
            .collect();
        assert_eq!(
            s_server_rects.len(),
            2,
            "expected Account value 'Server' and URL row label 'Server': {server_rects:?}"
        );
        let s_url_r = find_rect(&server_rects, DEFAULT_SERVER_URL);
        let s_meta_r = find_rect(&server_rects, "0 notebooks");
        let s_sign_out_r = find_rect(&server_rects, "Sign Out");
        let s_edit_r = find_rect(&server_rects, "Edit");
        assert!(
            !server_rects.iter().any(|(text, _)| text == "Forget"),
            "Active server card in sidebar must not show Forget: {server_rects:?}"
        );

        assert!(
            s_sub_r.top() > s_name_r.bottom(),
            "Server subtitle ({s_sub_r:?}) should sit below name ({s_name_r:?})"
        );
        assert!(
            s_acct_lbl_r.top() > s_sub_r.bottom(),
            "Well Account row ({s_acct_lbl_r:?}) should sit below subtitle ({s_sub_r:?})"
        );
        assert!(
            s_server_rects[1].top() > s_server_rects[0].bottom(),
            "URL row label should sit below Account value: {s_server_rects:?}"
        );
        assert!(
            s_url_r.top() > s_acct_lbl_r.bottom(),
            "Server URL ({s_url_r:?}) should sit below Account row ({s_acct_lbl_r:?})"
        );
        assert!(
            s_meta_r.top() > s_url_r.bottom(),
            "Server meta ({s_meta_r:?}) should sit below server URL ({s_url_r:?})"
        );
        assert!(
            s_sign_out_r.top() > s_meta_r.bottom(),
            "Action row ({s_sign_out_r:?}) should sit below meta ({s_meta_r:?})"
        );
        assert!(
            s_sign_out_r.right() < s_edit_r.left(),
            "Expected Sign Out on left and Edit on right: sign_out={s_sign_out_r:?}, edit={s_edit_r:?}"
        );
    }

    #[test]
    fn active_local_sync_button_opens_convert_modal_and_type_labels_use_semantic_colors() {
        fn find_text_color(shapes: &[ClippedShape], needle: &str) -> Option<Color32> {
            fn visit(shape: &Shape, needle: &str) -> Option<Color32> {
                match shape {
                    Shape::Text(text) if text.galley.text() == needle => text
                        .galley
                        .job
                        .sections
                        .first()
                        .map(|s| s.format.color)
                        .filter(|c| *c != Color32::PLACEHOLDER)
                        .or_else(|| {
                            text.override_text_color
                                .filter(|c| *c != Color32::PLACEHOLDER)
                        }),
                    Shape::Vec(items) => items.iter().find_map(|item| visit(item, needle)),
                    _ => None,
                }
            }
            shapes.iter().find_map(|c| visit(&c.shape, needle))
        }

        let ctx = egui::Context::default();
        let mut session = papercraft_engine::Session::open_web_cache(None);
        session
            .execute(
                "profile.completeFirstAccess",
                &serde_json::json!({ "nickname": "TestLocal" }),
            )
            .unwrap();
        let mut app = PaperCraftApp::new(session, crate::PlatformHooks::default());
        app.view.active_modal = None;
        crate::open_profile_drawer(&mut app);

        let mut last_shapes = Vec::new();
        for step in 0..8 {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280.0, 900.0),
                    )),
                    time: Some(f64::from(step) * 0.04),
                    predicted_dt: 0.04,
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_visuals(ui.ctx(), app.session.prefs.theme);
                    crate::inspector::show(&mut app, ui);
                },
            );
            last_shapes = out.shapes.clone();
            out.drop_without_applying_deltas();
        }
        let tokens = Tokens::for_theme(app.session.prefs.theme);
        assert_eq!(
            find_text_color(&last_shapes, "Local"),
            Some(tokens.accent),
            "Local label must use accent blue"
        );

        fn find_last_text_rect(shapes: &[ClippedShape], needle: &str) -> Option<egui::Rect> {
            fn visit(shape: &Shape, needle: &str, out: &mut Option<egui::Rect>) {
                match shape {
                    Shape::Text(text) if text.galley.text() == needle => {
                        *out = Some(text.visual_bounding_rect());
                    }
                    Shape::Vec(items) => {
                        for item in items {
                            visit(item, needle, out);
                        }
                    }
                    _ => {}
                }
            }
            let mut last = None;
            for clipped in shapes {
                visit(&clipped.shape, needle, &mut last);
            }
            last
        }

        let sync_pos = find_last_text_rect(&last_shapes, "Sync")
            .expect("bottom-right Sync button on active local card")
            .center();
        for (pressed, t_s) in [(true, 0.50), (false, 0.54)] {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280.0, 900.0),
                    )),
                    time: Some(t_s),
                    predicted_dt: 0.04,
                    events: vec![
                        egui::Event::PointerMoved(sync_pos),
                        egui::Event::PointerButton {
                            pos: sync_pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_visuals(ui.ctx(), app.session.prefs.theme);
                    crate::inspector::show(&mut app, ui);
                },
            );
            out.drop_without_applying_deltas();
        }
        assert_eq!(
            app.view.active_modal,
            Some(crate::modal::ActiveModal::ConvertLocalAccount)
        );
        assert_eq!(app.view.account.modal_mode, AccountModalMode::Edit);
        assert_eq!(
            app.view.account.edit_local_section,
            crate::account_modal::EditLocalSection::SyncToServer
        );
        assert_eq!(app.view.account.convert_source_nickname, "TestLocal");
        assert!(app.view.account.server_url.is_empty());

        let acct = ActiveAccountSession {
            server_url: DEFAULT_SERVER_URL.to_string(),
            user: UserProfile {
                user_id: "u-color".to_string(),
                email: Some("alex@example.com".to_string()),
                username: "alex_notes".to_string(),
                display_name: "Alex Silva".to_string(),
                created_at_ms: 1000,
                must_change_password: false,
                e2ee_state: Default::default(),
                encryption_mode: Default::default(),
            },
            access_token: "acc".to_string(),
            refresh_token: "ref".to_string(),
            access_expires_at_ms: 99_999,
            refresh_expires_at_ms: 99_999,
            device_name: "Desk".to_string(),
            last_auth_ms: 1000,
            server_id: None,
        };
        let empty_pull = SyncPullResponse {
            server_cursor: 0,
            user: acct.user.clone(),
            notebooks: Vec::new(),
            folders: Vec::new(),
            studio_prefs: None,
            session_state: None,
            e2ee_state: Default::default(),
            encryption_mode: Default::default(),
            e2ee_key_bundle: None,
        };
        app.session.enter_online_server_session(acct, empty_pull);
        let mut srv_shapes = Vec::new();
        for step in 0..8 {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280.0, 900.0),
                    )),
                    time: Some(1.0 + f64::from(step) * 0.04),
                    predicted_dt: 0.04,
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_visuals(ui.ctx(), app.session.prefs.theme);
                    crate::inspector::show(&mut app, ui);
                },
            );
            srv_shapes = out.shapes.clone();
            out.drop_without_applying_deltas();
        }
        assert_eq!(
            find_text_color(&srv_shapes, "Server"),
            Some(tokens.success_fg),
            "Server label must use semantic green"
        );
    }

    #[test]
    fn edit_button_opens_unified_account_modal_in_edit_mode() {
        fn run_frames(
            ctx: &egui::Context,
            app: &mut PaperCraftApp,
            time: &mut f64,
            frames: usize,
        ) -> Vec<(String, egui::Rect)> {
            fn visit(shape: &Shape, out: &mut Vec<(String, egui::Rect)>) {
                match shape {
                    Shape::Text(text) => {
                        out.push((text.galley.text().to_string(), text.visual_bounding_rect()));
                    }
                    Shape::Vec(items) => {
                        for item in items {
                            visit(item, out);
                        }
                    }
                    _ => {}
                }
            }
            let mut out_rects = Vec::new();
            for _ in 0..frames {
                *time += 0.04;
                let out = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(1280.0, 900.0),
                        )),
                        time: Some(*time),
                        predicted_dt: 0.04,
                        ..Default::default()
                    },
                    |ui| {
                        crate::theme::apply_visuals(ui.ctx(), app.session.prefs.theme);
                        crate::inspector::show(app, ui);
                    },
                );
                out_rects.clear();
                for clipped in &out.shapes {
                    visit(&clipped.shape, &mut out_rects);
                }
                out.drop_without_applying_deltas();
            }
            out_rects
        }

        fn click_at(ctx: &egui::Context, app: &mut PaperCraftApp, pos: egui::Pos2, time: &mut f64) {
            for pressed in [true, false] {
                *time += 0.04;
                let out = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(1280.0, 900.0),
                        )),
                        time: Some(*time),
                        predicted_dt: 0.04,
                        events: vec![
                            egui::Event::PointerMoved(pos),
                            egui::Event::PointerButton {
                                pos,
                                button: egui::PointerButton::Primary,
                                pressed,
                                modifiers: egui::Modifiers::NONE,
                            },
                        ],
                        ..Default::default()
                    },
                    |ui| {
                        crate::theme::apply_visuals(ui.ctx(), app.session.prefs.theme);
                        crate::inspector::show(app, ui);
                    },
                );
                out.drop_without_applying_deltas();
            }
        }

        fn rect_of(rects: &[(String, egui::Rect)], needle: &str) -> egui::Rect {
            rects
                .iter()
                .find(|(text, _)| text == needle)
                .map(|(_, rect)| *rect)
                .unwrap_or_else(|| panic!("missing {needle:?} in {rects:?}"))
        }

        let ctx = egui::Context::default();
        let mut session = papercraft_engine::Session::open_web_cache(None);
        session
            .execute(
                "profile.completeFirstAccess",
                &serde_json::json!({ "nickname": "alyx" }),
            )
            .unwrap();
        let mut app = PaperCraftApp::new(session, crate::PlatformHooks::default());
        app.view.active_modal = None;
        crate::open_profile_drawer(&mut app);

        let mut time = 0.0_f64;
        let main_rects = run_frames(&ctx, &mut app, &mut time, 8);
        assert!(
            !main_rects.iter().any(|(t, _)| t == "Details"),
            "segmented switch must be absent: {main_rects:?}"
        );

        let edit_pos = rect_of(&main_rects, "Edit").center();
        click_at(&ctx, &mut app, edit_pos, &mut time);
        assert_eq!(
            app.view.active_modal,
            Some(crate::modal::ActiveModal::AccountSync)
        );
        assert_eq!(app.view.account.modal_mode, AccountModalMode::Edit);
        assert_eq!(app.view.account.local_profile_rename_draft, "alyx");
        assert_eq!(app.view.account.profile_section, ProfileSection::Accounts);

        // Signed-in server save confirmation updates drafts and stays on Profile tab in sidebar.
        let acct = ActiveAccountSession {
            server_url: DEFAULT_SERVER_URL.to_string(),
            user: UserProfile {
                user_id: "u-edit".to_string(),
                email: Some("alex@example.com".to_string()),
                username: "alex_notes".to_string(),
                display_name: "Alex".to_string(),
                created_at_ms: 1000,
                must_change_password: false,
                e2ee_state: Default::default(),
                encryption_mode: Default::default(),
            },
            access_token: "acc".to_string(),
            refresh_token: "ref".to_string(),
            access_expires_at_ms: 99_999,
            refresh_expires_at_ms: 99_999,
            device_name: "Desk".to_string(),
            last_auth_ms: 1000,
            server_id: None,
        };
        let empty_pull = SyncPullResponse {
            server_cursor: 0,
            user: acct.user.clone(),
            notebooks: Vec::new(),
            folders: Vec::new(),
            studio_prefs: None,
            session_state: None,
            e2ee_state: Default::default(),
            encryption_mode: Default::default(),
            e2ee_key_bundle: None,
        };
        app.session
            .enter_online_server_session(acct.clone(), empty_pull);
        let mut updated_acct = acct;
        updated_acct.user.display_name = "Alex New".to_string();
        let session_gen = app.sync_worker.current_session_generation();
        apply_worker_event(
            &mut app,
            &ctx,
            SyncWorkerEvent::ProfileUpdated {
                session_generation: session_gen,
                updated_session: updated_acct,
            },
        );
        assert_eq!(app.view.account.edit_display_name, "Alex New");
        assert_eq!(app.view.account.profile_section, ProfileSection::Accounts);
    }

    #[test]
    fn home_drawer_three_way_switch_navigates_profile_appearance_and_system_on_single_row() {
        let ctx = egui::Context::default();
        let mut app = PaperCraftApp::default();
        app.view.active_modal = None;
        crate::open_profile_drawer(&mut app);

        let run_frames = |ctx: &egui::Context,
                          app: &mut PaperCraftApp,
                          time: &mut f64,
                          frames: usize|
         -> Vec<(String, egui::Rect)> {
            fn visit(shape: &Shape, out: &mut Vec<(String, egui::Rect)>) {
                match shape {
                    Shape::Text(text) => {
                        out.push((text.galley.text().to_string(), text.visual_bounding_rect()));
                    }
                    Shape::Vec(items) => {
                        for item in items {
                            visit(item, out);
                        }
                    }
                    _ => {}
                }
            }
            let mut rects = Vec::new();
            for _ in 0..frames {
                *time += 0.04;
                let out = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(1280.0, 900.0),
                        )),
                        time: Some(*time),
                        predicted_dt: 0.04,
                        ..Default::default()
                    },
                    |ui| {
                        crate::theme::apply_visuals(ui.ctx(), app.session.prefs.theme);
                        crate::inspector::show(app, ui);
                    },
                );
                rects.clear();
                for clipped in &out.shapes {
                    visit(&clipped.shape, &mut rects);
                }
                out.drop_without_applying_deltas();
            }
            rects
        };

        let click_label = |ctx: &egui::Context,
                           app: &mut PaperCraftApp,
                           rects: &[(String, egui::Rect)],
                           label: &str,
                           time: &mut f64| {
            let pos = rects
                .iter()
                .find(|(text, _)| text == label)
                .map(|(_, rect)| rect.center())
                .unwrap_or_else(|| panic!("missing {label:?} in {rects:?}"));
            for pressed in [true, false] {
                *time += 0.04;
                let out = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(1280.0, 900.0),
                        )),
                        time: Some(*time),
                        predicted_dt: 0.04,
                        events: vec![
                            egui::Event::PointerMoved(pos),
                            egui::Event::PointerButton {
                                pos,
                                button: egui::PointerButton::Primary,
                                pressed,
                                modifiers: egui::Modifiers::NONE,
                            },
                        ],
                        ..Default::default()
                    },
                    |ui| {
                        crate::theme::apply_visuals(ui.ctx(), app.session.prefs.theme);
                        crate::inspector::show(app, ui);
                    },
                );
                out.drop_without_applying_deltas();
            }
        };

        let mut time = 0.0_f64;
        let initial_rects = run_frames(&ctx, &mut app, &mut time, 8);
        let tab_rects: Vec<egui::Rect> = ["Profile", "Appearance", "System"]
            .into_iter()
            .map(|lbl| {
                initial_rects
                    .iter()
                    .find(|(text, _)| text == lbl)
                    .map(|(_, r)| *r)
                    .unwrap_or_else(|| panic!("missing tab {lbl:?} in {initial_rects:?}"))
            })
            .collect();
        assert!(
            !initial_rects.iter().any(|(text, _)| text == "Sync"),
            "expected no standalone Sync tab in Home drawer: {initial_rects:?}"
        );
        for pair in tab_rects.windows(2) {
            assert!(
                (pair[0].center().y - pair[1].center().y).abs() <= 2.0,
                "expected all 3 tabs on a single horizontal row: {tab_rects:?}"
            );
            assert!(
                pair[0].right() < pair[1].left(),
                "expected tab rects ordered left-to-right without overlap: {tab_rects:?}"
            );
        }
        assert!(tab_rects[2].right() <= 1280.0);

        // Click Appearance -> shows Appearance & App Scale controls and hides Add Account.
        click_label(&ctx, &mut app, &initial_rects, "Appearance", &mut time);
        assert_eq!(app.view.account.profile_section, ProfileSection::Appearance);
        let appearance_rects = run_frames(&ctx, &mut app, &mut time, 8);
        assert!(appearance_rects.iter().any(|(text, _)| text == "App Scale"));
        assert!(
            appearance_rects
                .iter()
                .any(|(text, _)| text == "Built-in · Light studio"
                    || text == "Built-in · Dark studio")
        );
        assert!(!appearance_rects.iter().any(|(text, _)| text == "Change"));
        assert!(
            appearance_rects
                .iter()
                .any(|(text, _)| text == "How Infinite works")
        );
        assert!(
            !appearance_rects
                .iter()
                .any(|(text, _)| text == "Add Account")
        );

        // Click System -> shows System Info (and App Updates on native) and hides Add Account.
        click_label(&ctx, &mut app, &appearance_rects, "System", &mut time);
        assert_eq!(app.view.account.profile_section, ProfileSection::System);
        let system_rects = run_frames(&ctx, &mut app, &mut time, 8);
        assert!(system_rects.iter().any(|(text, _)| text == "System Info"));
        #[cfg(not(target_arch = "wasm32"))]
        assert!(system_rects.iter().any(|(text, _)| text == "App Updates"));
        assert!(!system_rects.iter().any(|(text, _)| text == "Add Account"));

        // Click Profile -> returns to Accounts.
        click_label(&ctx, &mut app, &system_rects, "Profile", &mut time);
        assert_eq!(app.view.account.profile_section, ProfileSection::Accounts);
    }

    #[test]
    fn remember_last_account_card_is_pinned_to_bottom_of_profile_drawer() {
        let ctx = egui::Context::default();
        let mut session = papercraft_engine::Session::open_web_cache(None);
        session
            .execute(
                "profile.completeFirstAccess",
                &serde_json::json!({ "nickname": "alyx" }),
            )
            .unwrap();
        let mut app = PaperCraftApp::new(session, crate::PlatformHooks::default());
        app.view.active_modal = None;
        crate::open_profile_drawer(&mut app);

        let visit = |ctx: &egui::Context,
                     app: &mut PaperCraftApp,
                     step: usize|
         -> Vec<(String, egui::Rect)> {
            fn collect(shape: &Shape, out: &mut Vec<(String, egui::Rect)>) {
                match shape {
                    Shape::Text(text) => {
                        out.push((text.galley.text().to_string(), text.visual_bounding_rect()));
                    }
                    Shape::Vec(items) => {
                        for item in items {
                            collect(item, out);
                        }
                    }
                    _ => {}
                }
            }
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280.0, 900.0),
                    )),
                    time: Some(f64::from(step as u32) * 0.05),
                    predicted_dt: 0.05,
                    ..Default::default()
                },
                |ui| {
                    crate::theme::apply_visuals(ui.ctx(), app.session.prefs.theme);
                    crate::inspector::show(app, ui);
                },
            );
            let mut rects = Vec::new();
            for clipped in &out.shapes {
                collect(&clipped.shape, &mut rects);
            }
            out.drop_without_applying_deltas();
            rects
        };

        let mut accounts_rects = Vec::new();
        for step in 0..10 {
            accounts_rects = visit(&ctx, &mut app, step);
        }
        let server_empty_r = accounts_rects
            .iter()
            .find(|(text, _)| text == "No other accounts saved on this device.")
            .map(|(_, r)| *r)
            .expect("missing Other Accounts empty state");
        let remember_r = accounts_rects
            .iter()
            .find(|(text, _)| text == "Skip account picker on startup")
            .map(|(_, r)| *r)
            .expect("missing pinned Skip account picker on startup title");
        assert!(
            remember_r.top() - server_empty_r.bottom() > 150.0,
            "expected startup toggle pinned to drawer bottom (remember_top={}, server_bottom={})",
            remember_r.top(),
            server_empty_r.bottom()
        );
        assert!(
            remember_r.bottom() > 750.0 && remember_r.bottom() < 900.0,
            "expected startup toggle near bottom of 900px drawer, got {remember_r:?}"
        );
    }

    #[test]
    fn duplicate_server_accounts_collapse_and_distinct_server_row_shows_url() {
        let ctx = egui::Context::default();
        let session = papercraft_engine::Session::open_web_cache(None);
        let mut app = PaperCraftApp::new(session, crate::PlatformHooks::default());
        app.view.active_modal = None;
        app.session
            .execute(
                "profile.completeFirstAccess",
                &serde_json::json!({ "nickname": "LocalOne" }),
            )
            .unwrap();

        let uuid_old = "550e8400-e29b-41d4-a716-446655440070";
        let uuid_new = "550e8400-e29b-41d4-a716-446655440080";
        let mk_acct = |url: &str, uid: &str, email: &str, name: &str| ActiveAccountSession {
            server_url: url.to_string(),
            user: UserProfile {
                user_id: uid.to_string(),
                email: Some(email.to_string()),
                username: name.to_ascii_lowercase(),
                display_name: name.to_string(),
                created_at_ms: 1000,
                must_change_password: false,
                e2ee_state: Default::default(),
                encryption_mode: Default::default(),
            },
            access_token: format!("acc-{uid}"),
            refresh_token: format!("ref-{uid}"),
            access_expires_at_ms: 99_999,
            refresh_expires_at_ms: 99_999,
            device_name: "Web".to_string(),
            last_auth_ms: 1000,
            server_id: None,
        };
        let mk_pull = |acct: &ActiveAccountSession| SyncPullResponse {
            server_cursor: 0,
            user: acct.user.clone(),
            notebooks: Vec::new(),
            folders: Vec::new(),
            studio_prefs: None,
            session_state: None,
            e2ee_state: Default::default(),
            encryption_mode: Default::default(),
            e2ee_key_bundle: None,
        };

        // 1. Alias URL (`http://localhost:8787`) + stale `user_id` on `http://127.0.0.1:8787` both
        //    collapse automatically when clean, leaving only the active hero card and Server Accounts (0).
        let a_localhost = mk_acct("http://localhost:8787", uuid_old, "alyx@gmail.com", "Alyx");
        app.session
            .enter_online_server_session(a_localhost.clone(), mk_pull(&a_localhost));
        let a_stale = mk_acct(DEFAULT_SERVER_URL, uuid_old, "alyx@gmail.com", "Alyx");
        app.session
            .enter_online_server_session(a_stale.clone(), mk_pull(&a_stale));
        let a_current = mk_acct(DEFAULT_SERVER_URL, uuid_new, "alyx@gmail.com", "Alyx");
        app.session
            .enter_online_server_session(a_current.clone(), mk_pull(&a_current));

        crate::open_profile_drawer(&mut app);
        let text_deduped = render_drawer_text(&ctx, &mut app);
        assert!(
            !text_deduped.contains("Server ("),
            "expected alias & stale duplicate accounts to collapse:\n{text_deduped}"
        );
        assert!(
            text_deduped.contains("Local (1)"),
            "expected Local (1) to remain visible:\n{text_deduped}"
        );
        assert_eq!(
            text_deduped.lines().filter(|l| *l == "Alyx").count(),
            1,
            "active account must appear only once in hero card:\n{text_deduped}"
        );

        // 2. A distinct remembered server account stays visible and shows its server URL in the row.
        let bob = mk_acct(
            "https://sync.example.com",
            "u-bob",
            "bob@example.com",
            "Bob",
        );
        app.session
            .enter_online_server_session(bob.clone(), mk_pull(&bob));
        // Switch back to Alyx on DEFAULT_SERVER_URL so Bob sits in Server (1).
        app.session
            .enter_online_server_session(a_current.clone(), mk_pull(&a_current));

        let text_with_bob = render_drawer_text(&ctx, &mut app);
        assert!(
            text_with_bob.contains("Server (1)"),
            "expected distinct server account in Server (1):\n{text_with_bob}"
        );
        assert!(
            text_with_bob.contains("Bob"),
            "missing Bob in Server Accounts list:\n{text_with_bob}"
        );
        assert!(
            text_with_bob.contains("https://sync.example.com"),
            "expected inactive server account row to display its server URL visibly:\n{text_with_bob}"
        );
    }

    #[test]
    fn session_state_sync_toggle_shows_only_for_signed_in_server_card_and_toggles_per_device() {
        fn find_label_rect(shapes: &[ClippedShape], needle: &str) -> Option<egui::Rect> {
            fn visit(shape: &Shape, needle: &str) -> Option<egui::Rect> {
                match shape {
                    Shape::Text(text) if text.galley.text() == needle => {
                        Some(text.visual_bounding_rect())
                    }
                    Shape::Vec(items) => items.iter().find_map(|item| visit(item, needle)),
                    _ => None,
                }
            }
            shapes.iter().find_map(|c| visit(&c.shape, needle))
        }

        fn run_drawer(
            ctx: &egui::Context,
            app: &mut PaperCraftApp,
            events: Vec<egui::Event>,
            time_s: &mut f64,
        ) -> Vec<ClippedShape> {
            *time_s += 0.05;
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 960.0),
                )),
                events,
                time: Some(*time_s),
                predicted_dt: 0.05,
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |ui| {
                crate::theme::apply_visuals(ui.ctx(), app.session.prefs.theme);
                crate::inspector::show(app, ui);
            });
            let shapes = out.shapes.clone();
            out.drop_without_applying_deltas();
            shapes
        }

        let ctx = egui::Context::default();
        let mut session = papercraft_engine::Session::open_web_cache(None);
        session
            .execute(
                "profile.completeFirstAccess",
                &serde_json::json!({ "nickname": "LocalUser" }),
            )
            .unwrap();
        let mut app = PaperCraftApp::new(session, crate::PlatformHooks::default());
        app.view.active_modal = None;
        crate::open_profile_drawer(&mut app);

        // 1. Local-only / signed-out user: default is Off and toggle MUST NOT appear.
        assert!(!app.session.is_sync_session_state_enabled());
        let local_text = render_drawer_text(&ctx, &mut app);
        assert!(
            !local_text.contains("Sync session state"),
            "signed-out local account card must not render session sync toggle:\n{local_text}"
        );

        // 2. Sign in to a Server account: toggle appears inside the logged-in Server card, Off by default.
        let acct = ActiveAccountSession {
            server_url: DEFAULT_SERVER_URL.to_string(),
            user: UserProfile {
                user_id: "u-session-toggle".to_string(),
                email: Some("alex@example.com".to_string()),
                username: "alex_sync".to_string(),
                display_name: "Alex Sync".to_string(),
                created_at_ms: 1000,
                must_change_password: false,
                e2ee_state: Default::default(),
                encryption_mode: Default::default(),
            },
            access_token: "acc-tok".to_string(),
            refresh_token: "ref-tok".to_string(),
            access_expires_at_ms: 99_999,
            refresh_expires_at_ms: 99_999,
            device_name: "Desktop".to_string(),
            last_auth_ms: 1000,
            server_id: None,
        };
        app.session.enter_online_server_session(
            acct.clone(),
            SyncPullResponse {
                server_cursor: 0,
                user: acct.user,
                notebooks: Vec::new(),
                folders: Vec::new(),
                studio_prefs: None,
                session_state: None,
                e2ee_state: Default::default(),
                encryption_mode: Default::default(),
                e2ee_key_bundle: None,
            },
        );
        assert!(
            !app.session.is_sync_session_state_enabled(),
            "session state sync toggle must default to Off on every device"
        );

        let mut time_s = 1.0_f64;
        let mut shapes = Vec::new();
        for _ in 0..8 {
            shapes = run_drawer(&ctx, &mut app, Vec::new(), &mut time_s);
        }
        let toggle_rect = find_label_rect(&shapes, "Sync session state")
            .expect("logged-in Server account card must render `Sync session state`");
        let notebooks_rect = find_label_rect(&shapes, "Notebooks")
            .expect("Server account card must render Notebooks detail");
        let sign_out_rect = find_label_rect(&shapes, "Sign Out")
            .expect("Server account card must render Sign Out button");
        assert!(
            notebooks_rect.center().y < toggle_rect.center().y
                && toggle_rect.center().y < sign_out_rect.center().y,
            "toggle should sit inside the Server account card between details and actions: \
             notebooks={notebooks_rect:?}, toggle={toggle_rect:?}, sign_out={sign_out_rect:?}"
        );

        // 3. Click the toggle row to enable, then click again to disable.
        let click_pos = toggle_rect.center();
        for expected in [true, false] {
            let _ = run_drawer(
                &ctx,
                &mut app,
                vec![
                    egui::Event::PointerMoved(click_pos),
                    egui::Event::PointerButton {
                        pos: click_pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                &mut time_s,
            );
            let _ = run_drawer(
                &ctx,
                &mut app,
                vec![
                    egui::Event::PointerMoved(click_pos),
                    egui::Event::PointerButton {
                        pos: click_pos,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                &mut time_s,
            );
            assert_eq!(app.session.is_sync_session_state_enabled(), expected);
        }

        // 4. Sign out back to local profile: toggle disappears again.
        assert!(app.session.sign_out_from_server_session());
        let mut signed_out_shapes = Vec::new();
        for _ in 0..8 {
            signed_out_shapes = run_drawer(&ctx, &mut app, Vec::new(), &mut time_s);
        }
        let signed_out_text = collect_text(&signed_out_shapes);
        assert!(
            !signed_out_text.contains("Sync session state"),
            "signed-out local card must hide session sync toggle again:\n{signed_out_text}"
        );
    }
}

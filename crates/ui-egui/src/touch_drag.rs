//! Touch hold-to-drag arbitration for scrollable Library and Page thumbnail items.
//!
//! On mouse input, draggable cards/rows/tiles use immediate `click_and_drag` so
//! desktop drag-and-drop feels instantaneous. On touch input, immediate movement
//! must scroll the enclosing `ScrollArea` instead of hijacking the item; dragging
//! is only validated after pressing and holding still briefly (`~280 ms`).

use std::time::Duration;

use crate::PaperCraftApp;
use crate::stylus::PointerDeviceKind;

/// Minimum stationary hold duration (seconds) required on touch before dragging starts.
pub(crate) const TOUCH_HOLD_TO_DRAG_DELAY_S: f64 = 0.28;
/// Grace period (seconds) before rendering subtle hold-to-drag progress feedback.
const TOUCH_HOLD_TO_DRAG_HINT_DELAY_S: f64 = 0.08;
/// Maximum pointer travel (logical points) allowed while holding before treating the gesture as a scroll.
const TOUCH_HOLD_TO_DRAG_SLOP_PT: f32 = 6.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum TouchHoldVisual {
    Idle,
    Holding { progress: f32 },
    Dragging,
}

#[derive(Clone, Copy, Debug)]
struct TouchHoldDragState {
    widget_id: egui::Id,
    press_origin: egui::Pos2,
    press_time: f64,
    cancelled_by_move: bool,
    drag_activated: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct DragEvaluation {
    pub(crate) drag_started: bool,
    pub(crate) drag_active: bool,
    pub(crate) suppress_click: bool,
    pub(crate) suppress_long_touch_menu: bool,
}

#[derive(Clone, Copy, Debug)]
struct FramePointerSnapshot {
    now: f64,
    primary_down: bool,
    primary_released: bool,
    pointer_pos: Option<egui::Pos2>,
    pointer_delta: egui::Vec2,
    press_origin: Option<egui::Pos2>,
    press_start_time: Option<f64>,
    escape_pressed: bool,
    touch_cancelled: bool,
    multi_touch_active: bool,
}

fn mode_id() -> egui::Id {
    egui::Id::unique("papercraft_touch_hold_drag_mode")
}

fn state_id() -> egui::Id {
    egui::Id::unique("papercraft_touch_hold_drag_state")
}

fn read_state(ctx: &egui::Context) -> Option<TouchHoldDragState> {
    ctx.data(|d| d.get_temp::<TouchHoldDragState>(state_id()))
}

fn write_state(ctx: &egui::Context, state: Option<TouchHoldDragState>) {
    ctx.data_mut(|d| {
        if let Some(s) = state {
            d.insert_temp(state_id(), s);
        } else {
            d.remove::<TouchHoldDragState>(state_id());
        }
    });
}

fn has_touch_cancel_event(i: &egui::InputState) -> bool {
    i.events.iter().any(|ev| {
        matches!(
            ev,
            egui::Event::Touch {
                phase: egui::TouchPhase::Cancel,
                ..
            }
        )
    })
}

fn snapshot_pointer(ui: &egui::Ui) -> FramePointerSnapshot {
    ui.input(|i| FramePointerSnapshot {
        now: i.time,
        primary_down: i.pointer.primary_down(),
        primary_released: i.pointer.primary_released(),
        pointer_pos: i.pointer.latest_pos().or_else(|| i.pointer.interact_pos()),
        pointer_delta: i.pointer.delta(),
        press_origin: i.pointer.press_origin(),
        press_start_time: i.pointer.press_start_time(),
        escape_pressed: i.key_pressed(egui::Key::Escape),
        touch_cancelled: has_touch_cancel_event(i),
        multi_touch_active: i.multi_touch().is_some(),
    })
}

/// Clears transient drag/hold state when the OS cancels an active touch contact or on a fresh press.
pub(crate) fn handle_frame_start(ctx: &egui::Context) {
    let (touch_cancelled, primary_pressed) =
        ctx.input(|i| (has_touch_cancel_event(i), i.pointer.primary_pressed()));
    if touch_cancelled {
        egui::DragAndDrop::clear_payload(ctx);
        ctx.stop_dragging();
        write_state(ctx, None);
    } else if primary_pressed {
        write_state(ctx, None);
    }
}

/// Drops hold state once the pointer is idle or a modal dialog takes over.
pub(crate) fn cleanup_if_idle(ctx: &egui::Context, modal_open: bool) {
    if modal_open {
        write_state(ctx, None);
        return;
    }
    let (primary_down, primary_released) =
        ctx.input(|i| (i.pointer.primary_down(), i.pointer.primary_released()));
    if !primary_down && !primary_released {
        write_state(ctx, None);
    }
}

/// Returns `true` when draggable items should require a short hold before starting drag-and-drop.
pub(crate) fn use_touch_hold_to_drag(ui: &egui::Ui, app: &PaperCraftApp) -> bool {
    let prev_touch = ui
        .ctx()
        .data(|d| d.get_temp::<bool>(mode_id()))
        .unwrap_or(app.hooks.prefer_touch_layout);
    let (any_touches, has_touch_event, pointer_down, any_pressed, hover_pos) = ui.input(|i| {
        (
            i.any_touches(),
            i.events
                .iter()
                .any(|ev| matches!(ev, egui::Event::Touch { .. })),
            i.pointer.any_down(),
            i.pointer.any_pressed(),
            i.pointer.hover_pos(),
        )
    });
    let kind = app.stylus.pointer_device_kind();
    let is_touch = if any_touches || has_touch_event || kind == PointerDeviceKind::Touch {
        true
    } else if matches!(
        kind,
        PointerDeviceKind::Mouse | PointerDeviceKind::Touchpad | PointerDeviceKind::Trackpoint
    ) || (!pointer_down
        && !any_pressed
        && hover_pos.is_some()
        && !app.stylus.is_pen_in_proximity())
    {
        false
    } else {
        prev_touch
    };
    ui.ctx().data_mut(|d| d.insert_temp(mode_id(), is_touch));
    is_touch
}

/// Chooses widget `Sense` so touch contacts fall through to `ScrollArea` until hold validates drag.
pub(crate) fn item_sense(require_hold: bool, can_drag: bool) -> egui::Sense {
    if can_drag && !require_hold {
        egui::Sense::click_and_drag()
    } else {
        egui::Sense::click()
    }
}

/// Enables drag-to-scroll immediately when touch ergonomics/hold-drag mode is active.
pub(crate) fn scroll_source(ui: &egui::Ui, app: &PaperCraftApp) -> egui::scroll_area::ScrollSource {
    if use_touch_hold_to_drag(ui, app) {
        egui::scroll_area::ScrollSource::ALL
    } else {
        egui::scroll_area::ScrollSource::default()
    }
}

/// Returns the current hold/drag visual status for `widget_id` before painting its frame.
pub(crate) fn visual_state(ctx: &egui::Context, widget_id: egui::Id) -> TouchHoldVisual {
    let Some(state) = read_state(ctx) else {
        return TouchHoldVisual::Idle;
    };
    if state.widget_id != widget_id {
        return TouchHoldVisual::Idle;
    }
    if state.drag_activated {
        return TouchHoldVisual::Dragging;
    }
    if state.cancelled_by_move {
        return TouchHoldVisual::Idle;
    }
    let (now, primary_down, pointer_pos, multi_touch) = ctx.input(|i| {
        (
            i.time,
            i.pointer.primary_down(),
            i.pointer.latest_pos().or_else(|| i.pointer.interact_pos()),
            i.multi_touch().is_some(),
        )
    });
    let moved_too_far = pointer_pos
        .is_some_and(|pos| pos.distance(state.press_origin) > TOUCH_HOLD_TO_DRAG_SLOP_PT);
    if !primary_down || multi_touch || moved_too_far {
        return TouchHoldVisual::Idle;
    }
    let elapsed = (now - state.press_time).max(0.0);
    if elapsed >= TOUCH_HOLD_TO_DRAG_DELAY_S {
        TouchHoldVisual::Dragging
    } else if elapsed > TOUCH_HOLD_TO_DRAG_HINT_DELAY_S {
        let span = (TOUCH_HOLD_TO_DRAG_DELAY_S - TOUCH_HOLD_TO_DRAG_HINT_DELAY_S).max(1e-6);
        let progress = ((elapsed - TOUCH_HOLD_TO_DRAG_HINT_DELAY_S) / span).clamp(0.0, 1.0) as f32;
        TouchHoldVisual::Holding { progress }
    } else {
        TouchHoldVisual::Idle
    }
}

fn cancel_early_drag_and_scroll(ui: &egui::Ui, resp: &egui::Response, snap: FramePointerSnapshot) {
    if resp.drag_started() || ui.ctx().is_being_dragged(resp.id) {
        ui.ctx().stop_dragging();
    }
    if ui.ctx().dragged_id().is_none()
        && snap.pointer_delta.y.is_finite()
        && snap.pointer_delta.y.abs() > 0.0
    {
        ui.scroll_with_delta_animation(
            egui::vec2(0.0, snap.pointer_delta.y),
            egui::style::ScrollAnimation::none(),
        );
    }
}

fn schedule_hold_wakeup(ctx: &egui::Context, elapsed: f64) {
    if elapsed < TOUCH_HOLD_TO_DRAG_HINT_DELAY_S {
        let wait_s = (TOUCH_HOLD_TO_DRAG_HINT_DELAY_S - elapsed).clamp(0.005, 0.25);
        ctx.request_repaint_after(Duration::from_secs_f64(wait_s));
    } else {
        ctx.request_repaint();
    }
}

fn evaluate_active_hold(
    ui: &egui::Ui,
    resp: &egui::Response,
    mut state: TouchHoldDragState,
    snap: FramePointerSnapshot,
    external_drag_active: bool,
) -> DragEvaluation {
    if !snap.primary_down && !snap.primary_released {
        write_state(ui.ctx(), None);
        return DragEvaluation::default();
    }
    if snap.primary_released {
        return DragEvaluation {
            drag_started: false,
            drag_active: state.drag_activated,
            suppress_click: state.drag_activated,
            suppress_long_touch_menu: state.drag_activated,
        };
    }

    if state.drag_activated {
        if !external_drag_active {
            state.drag_activated = false;
            state.cancelled_by_move = true;
            write_state(ui.ctx(), Some(state));
            return DragEvaluation {
                drag_started: false,
                drag_active: false,
                suppress_click: true,
                suppress_long_touch_menu: true,
            };
        }
        if ui.ctx().dragged_id().is_none() {
            ui.ctx().set_dragged_id(resp.id);
        }
        return DragEvaluation {
            drag_started: false,
            drag_active: true,
            suppress_click: true,
            suppress_long_touch_menu: true,
        };
    }

    if state.cancelled_by_move {
        cancel_early_drag_and_scroll(ui, resp, snap);
        return DragEvaluation {
            drag_started: false,
            drag_active: false,
            suppress_click: true,
            suppress_long_touch_menu: true,
        };
    }

    let moved_too_far = snap
        .pointer_pos
        .is_some_and(|pos| pos.distance(state.press_origin) > TOUCH_HOLD_TO_DRAG_SLOP_PT);
    if snap.multi_touch_active || moved_too_far {
        state.cancelled_by_move = true;
        write_state(ui.ctx(), Some(state));
        cancel_early_drag_and_scroll(ui, resp, snap);
        return DragEvaluation {
            drag_started: false,
            drag_active: false,
            suppress_click: true,
            suppress_long_touch_menu: true,
        };
    }

    if resp.drag_started() || ui.ctx().is_being_dragged(resp.id) {
        ui.ctx().stop_dragging();
    }
    let elapsed = (snap.now - state.press_time).max(0.0);
    if elapsed >= TOUCH_HOLD_TO_DRAG_DELAY_S {
        state.drag_activated = true;
        write_state(ui.ctx(), Some(state));
        ui.ctx().set_dragged_id(resp.id);
        ui.ctx().request_repaint();
        return DragEvaluation {
            drag_started: true,
            drag_active: true,
            suppress_click: true,
            suppress_long_touch_menu: true,
        };
    }

    schedule_hold_wakeup(ui.ctx(), elapsed);
    DragEvaluation::default()
}

fn begin_hold_candidate(
    ui: &egui::Ui,
    resp: &egui::Response,
    snap: FramePointerSnapshot,
) -> DragEvaluation {
    if !snap.primary_down || snap.multi_touch_active || !resp.is_pointer_button_down_on() {
        return DragEvaluation::default();
    }
    if resp.drag_started() || ui.ctx().is_being_dragged(resp.id) {
        ui.ctx().stop_dragging();
    }
    let origin = snap
        .press_origin
        .or(snap.pointer_pos)
        .unwrap_or_else(|| resp.rect.center());
    let start_time = snap.press_start_time.unwrap_or(snap.now);
    let moved_too_far = snap
        .pointer_pos
        .is_some_and(|pos| pos.distance(origin) > TOUCH_HOLD_TO_DRAG_SLOP_PT);
    let mut state = TouchHoldDragState {
        widget_id: resp.id,
        press_origin: origin,
        press_time: start_time,
        cancelled_by_move: moved_too_far,
        drag_activated: false,
    };
    if moved_too_far {
        write_state(ui.ctx(), Some(state));
        cancel_early_drag_and_scroll(ui, resp, snap);
        return DragEvaluation {
            drag_started: false,
            drag_active: false,
            suppress_click: true,
            suppress_long_touch_menu: true,
        };
    }
    let elapsed = (snap.now - start_time).max(0.0);
    if elapsed >= TOUCH_HOLD_TO_DRAG_DELAY_S {
        state.drag_activated = true;
        write_state(ui.ctx(), Some(state));
        ui.ctx().set_dragged_id(resp.id);
        ui.ctx().request_repaint();
        return DragEvaluation {
            drag_started: true,
            drag_active: true,
            suppress_click: true,
            suppress_long_touch_menu: true,
        };
    }
    write_state(ui.ctx(), Some(state));
    schedule_hold_wakeup(ui.ctx(), elapsed);
    DragEvaluation::default()
}

/// Evaluates whether a draggable widget may start or continue dragging this frame.
pub(crate) fn evaluate_drag(
    ui: &egui::Ui,
    resp: &egui::Response,
    require_hold: bool,
    can_drag: bool,
    external_drag_active: bool,
) -> DragEvaluation {
    if !can_drag {
        if read_state(ui.ctx()).is_some_and(|s| s.widget_id == resp.id) {
            write_state(ui.ctx(), None);
        }
        return DragEvaluation::default();
    }
    if !require_hold {
        if read_state(ui.ctx()).is_some_and(|s| s.widget_id == resp.id) {
            write_state(ui.ctx(), None);
        }
        let non_primary_down = ui.input(|i| i.pointer.secondary_down() || i.pointer.middle_down());
        let drag_started = resp.drag_started() && !non_primary_down;
        return DragEvaluation {
            drag_started,
            drag_active: drag_started || external_drag_active,
            suppress_click: false,
            suppress_long_touch_menu: false,
        };
    }

    let snap = snapshot_pointer(ui);
    if snap.escape_pressed || snap.touch_cancelled {
        if read_state(ui.ctx()).is_some_and(|s| s.widget_id == resp.id) {
            write_state(ui.ctx(), None);
        }
        if resp.drag_started() || ui.ctx().is_being_dragged(resp.id) {
            ui.ctx().stop_dragging();
        }
        return DragEvaluation::default();
    }

    let existing = read_state(ui.ctx());
    if let Some(state) = existing
        && state.widget_id == resp.id
    {
        return evaluate_active_hold(ui, resp, state, snap, external_drag_active);
    }

    begin_hold_candidate(ui, resp, snap)
}

/// Context menu builder that prevents egui's 0.8s long-touch from firing over an armed hold-drag.
pub(crate) fn context_menu<'a>(
    resp: &'a egui::Response,
    suppress_long_touch: bool,
) -> egui::Popup<'a> {
    let mut popup = egui::Popup::context_menu(resp);
    if suppress_long_touch || egui::DragAndDrop::has_any_payload(&resp.ctx) {
        popup = popup.open_memory(if resp.clicked_by(egui::PointerButton::Secondary) {
            Some(egui::SetOpenCommand::Bool(true))
        } else {
            Some(egui::SetOpenCommand::Bool(false))
        });
    }
    popup
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run_touch_card_frame(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        time: f64,
        events: Vec<egui::Event>,
        drag_active: &mut bool,
    ) -> (DragEvaluation, bool, TouchHoldVisual) {
        let mut eval = DragEvaluation::default();
        let mut clicked = false;
        let mut vis = TouchHoldVisual::Idle;
        let out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(400.0, 400.0),
                )),
                time: Some(time),
                events,
                ..Default::default()
            },
            |ui| {
                handle_frame_start(ui.ctx());
                let require_hold = use_touch_hold_to_drag(ui, app);
                let sense = item_sense(require_hold, true);
                let card_id = ui.make_persistent_id("test_touch_card");
                vis = visual_state(ui.ctx(), card_id);
                let rect =
                    egui::Rect::from_min_size(egui::pos2(40.0, 40.0), egui::vec2(160.0, 120.0));
                let resp = ui.interact(rect, card_id, sense);
                eval = evaluate_drag(ui, &resp, require_hold, true, *drag_active);
                if eval.drag_started {
                    *drag_active = true;
                }
                if resp.clicked() && !eval.suppress_click {
                    clicked = true;
                }
                cleanup_if_idle(ui.ctx(), false);
            },
        );
        out.drop_without_applying_deltas();
        (eval, clicked, vis)
    }

    #[test]
    fn immediate_touch_swipe_does_not_start_drag_while_hold_validates_drag() {
        let mut app = PaperCraftApp::default();
        app.hooks.prefer_touch_layout = true;
        let ctx = egui::Context::default();
        let mut drag_active = false;
        let p0 = egui::pos2(100.0, 100.0);

        for f in 0..2 {
            let _ = run_touch_card_frame(&ctx, &mut app, f as f64 * 0.02, vec![], &mut drag_active);
        }

        // 1. Immediate finger swipe (press then move 24pt in 40ms): must NOT arm drag.
        let _ = run_touch_card_frame(
            &ctx,
            &mut app,
            0.10,
            vec![
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(1),
                    phase: egui::TouchPhase::Start,
                    pos: p0,
                    force: None,
                },
                egui::Event::PointerMoved(p0),
                egui::Event::PointerButton {
                    pos: p0,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            &mut drag_active,
        );
        let swiped = egui::pos2(p0.x, p0.y + 24.0);
        let (eval_move, clicked_move, vis_move) = run_touch_card_frame(
            &ctx,
            &mut app,
            0.14,
            vec![
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(1),
                    phase: egui::TouchPhase::Move,
                    pos: swiped,
                    force: None,
                },
                egui::Event::PointerMoved(swiped),
            ],
            &mut drag_active,
        );
        assert!(!eval_move.drag_started);
        assert!(!drag_active);
        assert!(!clicked_move);
        assert_eq!(vis_move, TouchHoldVisual::Idle);

        let (_, clicked_end, _) = run_touch_card_frame(
            &ctx,
            &mut app,
            0.18,
            vec![
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(1),
                    phase: egui::TouchPhase::End,
                    pos: swiped,
                    force: None,
                },
                egui::Event::PointerButton {
                    pos: swiped,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerGone,
            ],
            &mut drag_active,
        );
        assert!(!clicked_end);

        // 2. Brief touch tap (< 0.28s) opens/clicks normally.
        let _ = run_touch_card_frame(&ctx, &mut app, 0.30, vec![], &mut drag_active);
        let _ = run_touch_card_frame(
            &ctx,
            &mut app,
            0.40,
            vec![
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(2),
                    phase: egui::TouchPhase::Start,
                    pos: p0,
                    force: None,
                },
                egui::Event::PointerMoved(p0),
                egui::Event::PointerButton {
                    pos: p0,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            &mut drag_active,
        );
        let (tap_eval, tap_clicked, _) = run_touch_card_frame(
            &ctx,
            &mut app,
            0.48,
            vec![
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(2),
                    phase: egui::TouchPhase::End,
                    pos: p0,
                    force: None,
                },
                egui::Event::PointerButton {
                    pos: p0,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerGone,
            ],
            &mut drag_active,
        );
        assert!(!tap_eval.drag_started);
        assert!(tap_clicked);

        // 3. Stationary hold >= 0.28s validates drag, and releasing in place suppresses click.
        let _ = run_touch_card_frame(&ctx, &mut app, 0.60, vec![], &mut drag_active);
        let _ = run_touch_card_frame(
            &ctx,
            &mut app,
            1.00,
            vec![
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(3),
                    phase: egui::TouchPhase::Start,
                    pos: p0,
                    force: None,
                },
                egui::Event::PointerMoved(p0),
                egui::Event::PointerButton {
                    pos: p0,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            &mut drag_active,
        );
        let (mid_eval, _, mid_vis) = run_touch_card_frame(
            &ctx,
            &mut app,
            1.18,
            vec![egui::Event::Touch {
                device_id: egui::TouchDeviceId(1),
                id: egui::TouchId(3),
                phase: egui::TouchPhase::Move,
                pos: egui::pos2(p0.x + 2.0, p0.y),
                force: None,
            }],
            &mut drag_active,
        );
        assert!(!mid_eval.drag_started);
        assert!(
            matches!(mid_vis, TouchHoldVisual::Holding { progress } if progress > 0.0 && progress < 1.0)
        );

        let (hold_eval, _, _) =
            run_touch_card_frame(&ctx, &mut app, 1.30, vec![], &mut drag_active);
        assert!(hold_eval.drag_started);
        assert!(drag_active);

        let (rel_eval, rel_clicked, _) = run_touch_card_frame(
            &ctx,
            &mut app,
            1.36,
            vec![
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(3),
                    phase: egui::TouchPhase::End,
                    pos: p0,
                    force: None,
                },
                egui::Event::PointerButton {
                    pos: p0,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerGone,
            ],
            &mut drag_active,
        );
        assert!(rel_eval.suppress_click);
        assert!(rel_eval.suppress_long_touch_menu);
        assert!(!rel_clicked);
    }
}

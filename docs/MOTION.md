# PaperCraft UI Motion Pattern

PaperCraft aims for **calm, lightweight, zero-idle-cost transitions** so every interaction feels responsive and continuous without sluggish animations or wasted CPU/battery.

## Core Principles

1. **Single source of truth**: Every duration, easing curve, settle offset, and backdrop alpha lives in [`crates/ui-egui/src/motion.rs`](../crates/ui-egui/src/motion.rs) (mirrored in [`apps/papercraft-server/src/theme.rs`](../apps/papercraft-server/src/theme.rs) for the server control tray).
2. **Event-driven & zero idle CPU**: Animations call `ctx.request_repaint()` only while in flight (`progress < 1.0` or `|current - target| > threshold`). Once settled, the frame loop sleeps cleanly.
3. **One easing language**: Use `ease_out_cubic` for movement/hover/press/selection and `smoothstep` for symmetric dissolves/exits. Avoid mixing linear `animate_value_with_time` next to eased color fades.
4. **Hostile-input & pass safety**: Always sanitize `stable_dt` via `motion::sanitize_dt` (never `unstable_dt.min(...)`, which turns `NaN` into a snap), clamp progress to `[0.0, 1.0]`, and deduplicate stepping within a single `egui` pass using `ctx.cumulative_pass_nr()`.
5. **No abrupt pop-outs**: Every overlay, popover, banner, and drawer uses explicit `.fade_in(false)` on its `egui::Area` and manages its own fade-in **and** fade-out while disabling interaction during exit.

## Timing Tokens

| Token | Duration | Intended Use |
|---|---:|---|
| `PRESS_DURATION_S` | `0.08s` | Tactile pointer-down press feedback on buttons, switches, tiles, and menu items |
| `MICRO_DURATION_S` | `0.14s` | Hover/selection highlights, active pill glides, toggles, popovers, inline reveals, tab fades |
| `STANDARD_DURATION_S` | `0.20s` | Sidebars, modal entrances, `egui` global `animation_time`, width morphs |
| `MODAL_EXIT_DURATION_S` | `0.16s` | Modal and status-banner dismissal |
| `MODAL_SWAP_EXIT_DURATION_S` | `0.11s` | Crisp content exit when swapping `Modal A -> Modal B` under a continuous backdrop |
| `MODAL_FLOW_DURATION_S` | `0.16s` | Directional step/tab/sub-flow glide inside modals |
| `SCREEN_EXIT_DURATION_S` / `SCREEN_ENTER_DURATION_S` | `0.085s` / `0.145s` | Top-level `Home <-> Editor` dissolve veil |
| `CAMERA_GLIDE_DURATION_S` | `0.18s` | Discrete Fit and Zoom button glides |
| `PAGE_FADE_DURATION_S` | `0.14s` | Non-displacing sheet veil on page switches |
| `MATH_RENDER_REVEAL_DURATION_S` | `0.28s` | One-shot settle when closing a text block renders LaTeX/`mhchem` |
| `REJECT_SHAKE_DURATION_S` | `0.36s` | Damped horizontal shake + danger tint for rejected clicks / invalid input |
| `TOOLTIP_DELAY_S` / `TOOLTIP_GRACE_S` | `0.40s` / `0.16s` | Calm global tooltip cadence |
| `ERASE_GHOST_DURATION_S` | `0.15s` | Erased-stroke fade-out ghost on the canvas |
| `LASER_TRAIL_LIFETIME_S` | `2.20s` | Fading ribbon trail for the laser pointer |

## Structural Primitive Matrix

Choose the right helper instead of branching on raw `if hovered`, `if open`, or linear `animate_value_with_time`:

| Interaction Pattern | Required Helper (`crates/ui-egui/src/motion.rs`) |
|---|---|
| Hover / active / selected color or stroke | `hover_factor(ctx, id, active)` + `lerp_color` (premultiplied `lerp_to_gamma`) / `lerp_f32` |
| Tactile pointer-down press | `press_factor(ctx, id, resp.is_pointer_button_down_on())` |
| Enabled <-> disabled transition | `enabled_factor(ctx, id, enabled)` |
| 1-frame-lagged rect hover flag | `update_hover_flag(ctx, id, hovered_now)` (schedules repaint on change) |
| Animated float (pill bounds, width, progress, nudge) | `eased_value(ctx, id, target, duration_s)` (+ `reset_eased_value` when snapping from `None`) |
| Exponential pointer/layout damping | `smooth_damp_f32(current, target, rate, dt)` |
| Text input hover & focus border | `focus_stroke(ctx, id, hovered, focused, t)` |
| Floating `egui::Area` popover | `step_popover_transition(ctx, id, open)` + `.fade_in(false)` (handles frame-1 sizing pass, exit fade, settle offset, and click guard) |
| Transient floating status/error banner | `step_banner_slot(ctx, id, Option<T>)` + `.fade_in(false)` (retains last payload during fade-out) |
| Inline expand/collapse section | `animated_collapse` / `animated_collapse_with_duration` |
| Lightweight content swap fade (tabs, filters, modes) | `step_reveal_key(ctx, id, key, duration_s)` or `RevealFade<K>` |
| Directional stepped/tabbed modal flow | `FlowTransition<K>` + `show_flow_content` (or `modal::apply_subflow_motion`) |
| Modal backdrop dim | `backdrop_max_alpha(t.is_dark)` (`92` Light / `145` Dark) |
| Invalid input / blocked action feedback | `trigger_reject_shake` + `step_reject_shake` + `lerp_reject_colors` |

## Checklist for New UI Controls

- Prefer shared primitives (`icons::icon_button`, `icons::compact_icon_button`, `icons::segmented_switch*`, `icons::toggle_switch*`, `icons::chip_close_button`, `modal::primary_action_button` / `secondary_action_button` / `danger_action_button`, `library_folders::menu_item`) so motion stays consistent automatically.
- Keep `egui::Area` popovers on `.fade_in(false)` and gate click-outside / actions on `frame.interactive`.
- For touch drag controls using `touch_drag::evaluate_drag`, always pass `drag_eval.suppress_long_touch_menu` into `touch_drag::context_menu` so long-press menus never race an active drag.
- Never use `unstable_dt` for transitions or hardcode `if hovered` / `if selected` color snaps in custom-painted widgets.
- Key per-item animation IDs by stable item identity (not transient indices that shift on reorder).

## Follow-Up Curation Backlog (Optional Future Polish)

These larger structural enhancements were identified during the full UI audit and kept out of the initial lightweight pass to minimize churn:

- **Canvas**: Fade-out ghosts for the primary Eraser tool (matching Scribble-to-Erase), fade-out for laser dot mode and alignment snap guides, animated insertion line in `pages_sidebar` drag-reorder, and one-shot pulse feedback on shape/line snap lock.
- **Tab strip**: Smooth pixel-offset overflow scrolling (replacing discrete whole-tab index jumps), neighbor slot parting during drag reorder, and open/close width transitions.
- **Home & Library**: Transient toast/undo confirmation pills for Trash Restore, Clear Page, and Selection Copy; animated collapse on `Folders` section visibility during search and on `library_folders` sidebar tree expansion.
- **Modals**: Shared width/header interpolation inside `modal.rs` when `SelectLocalAccount` or `SaveSticker` resizes mid-flow, and `animated_collapse` across remaining conditional inline drawers in `account_modal.rs`, `export_modal.rs`, `customization_modals.rs`, and `apps/papercraft-server/src/ui/`.

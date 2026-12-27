//! Shared library navigation history, editor origin tracking, platform back
//! shortcut matching, and macOS trackpad horizontal swipe-back recognition.

use crate::library_folders::{
    LibraryScope, current_scope, folder_parent, known_library_folders, path_within,
    remap_folder_path, set_scope,
};
use crate::{AppScreen, PaperCraftApp};

const MAX_LIBRARY_HISTORY: usize = 64;
const MAX_NOTEBOOK_ORIGIN_SCOPES: usize = 256;

const SWIPE_BACK_THRESHOLD_PT: f32 = 96.0;
const SWIPE_BACK_MIN_AXIS_RATIO: f32 = 2.5;
const SWIPE_BACK_MAX_VERTICAL_PT: f32 = 32.0;
const SWIPE_BACK_VERTICAL_LOCK_PT: f32 = 18.0;
const SWIPE_BACK_VERTICAL_LOCK_RATIO: f32 = 1.6;
const SWIPE_BACK_REVERSE_CANCEL_PT: f32 = 16.0;
const SWIPE_BACK_MAX_DURATION_S: f64 = 0.85;
const SWIPE_BACK_IDLE_RESET_S: f64 = 0.25;
const SWIPE_BACK_COOLDOWN_S: f64 = 0.35;

/// Compares two [`LibraryScope`] values using case-insensitive matching for
/// folder paths and tag names.
pub(crate) fn scopes_equal(a: &LibraryScope, b: &LibraryScope) -> bool {
    match (a, b) {
        (LibraryScope::All, LibraryScope::All)
        | (LibraryScope::Favorites, LibraryScope::Favorites)
        | (LibraryScope::Unfiled, LibraryScope::Unfiled)
        | (LibraryScope::Trash, LibraryScope::Trash) => true,
        (LibraryScope::Folder(pa), LibraryScope::Folder(pb)) => pa.eq_ignore_ascii_case(pb),
        (LibraryScope::Tag(ta), LibraryScope::Tag(tb)) => ta.eq_ignore_ascii_case(tb),
        _ => false,
    }
}

/// Returns `true` when `scope` still exists in the current library.
pub(crate) fn scope_is_live(app: &PaperCraftApp, scope: &LibraryScope) -> bool {
    match scope {
        LibraryScope::All
        | LibraryScope::Favorites
        | LibraryScope::Unfiled
        | LibraryScope::Trash => true,
        LibraryScope::Folder(path) => {
            !path.is_empty()
                && known_library_folders(app)
                    .iter()
                    .any(|folder| folder.eq_ignore_ascii_case(path))
        }
        LibraryScope::Tag(tag) => {
            !tag.is_empty()
                && app
                    .session
                    .notebooks
                    .iter()
                    .any(|doc| doc.tags.iter().any(|t| t.eq_ignore_ascii_case(tag)))
        }
    }
}

/// Resolves `scope` to the closest existing library place when folders or tags
/// have been removed.
pub(crate) fn resolve_live_scope(app: &PaperCraftApp, scope: LibraryScope) -> LibraryScope {
    match scope {
        LibraryScope::Folder(path) => {
            let folders = known_library_folders(app);
            let mut candidate = path.as_str();
            while !candidate.is_empty() {
                if folders.iter().any(|f| f.eq_ignore_ascii_case(candidate)) {
                    return LibraryScope::Folder(candidate.to_string());
                }
                candidate = folder_parent(candidate);
            }
            LibraryScope::All
        }
        LibraryScope::Tag(tag) => {
            let live = !tag.is_empty()
                && app
                    .session
                    .notebooks
                    .iter()
                    .any(|doc| doc.tags.iter().any(|t| t.eq_ignore_ascii_case(&tag)));
            if live {
                LibraryScope::Tag(tag)
            } else {
                LibraryScope::All
            }
        }
        other => other,
    }
}

fn push_history(history: &mut Vec<LibraryScope>, scope: LibraryScope) {
    if history
        .last()
        .is_some_and(|last| scopes_equal(last, &scope))
    {
        return;
    }
    history.push(scope);
    if history.len() > MAX_LIBRARY_HISTORY {
        let excess = history.len() - MAX_LIBRARY_HISTORY;
        history.drain(0..excess);
    }
}

fn dedup_history(history: &mut Vec<LibraryScope>, current: &LibraryScope) {
    let mut cleaned: Vec<LibraryScope> = Vec::with_capacity(history.len());
    for entry in history.drain(..) {
        if !cleaned
            .last()
            .is_some_and(|last| scopes_equal(last, &entry))
        {
            cleaned.push(entry);
        }
    }
    while cleaned
        .last()
        .is_some_and(|last| scopes_equal(last, current))
    {
        cleaned.pop();
    }
    *history = cleaned;
}

/// Switches the active Library scope while pushing the previous place onto the
/// shared back-navigation history.
pub(crate) fn navigate_library_scope(app: &mut PaperCraftApp, target: LibraryScope) {
    let current = current_scope(app);
    if !scopes_equal(&current, &target) {
        push_history(&mut app.view.library_history, current);
    }
    set_scope(app, target);
}

/// Anchors the Home button / `H` shortcut to the main Library root and clears
/// accumulated folder history.
pub(crate) fn navigate_to_home_root(app: &mut PaperCraftApp) {
    if app.view.screen != AppScreen::Home {
        crate::return_to_home(app);
    }
    app.view.library_sidebar_drawer_open = false;
    app.view.active_editor_origin_scope = None;
    app.view.library_history.clear();
    app.view.trackpad_swipe_back.reset();
    set_scope(app, LibraryScope::All);
}

fn doc_id_and_folder(app: &PaperCraftApp, doc_index: usize) -> (String, String) {
    if let Some(doc) = app.session.notebooks.get(doc_index) {
        (doc.id.clone(), doc.folder_path.clone())
    } else {
        (
            app.session.doc.id.clone(),
            app.session.doc.folder_path.clone(),
        )
    }
}

fn prune_origin_scopes(app: &mut PaperCraftApp) {
    if app.view.notebook_origin_scopes.len() < MAX_NOTEBOOK_ORIGIN_SCOPES {
        return;
    }
    let live_ids: std::collections::HashSet<&str> = app
        .session
        .notebooks
        .iter()
        .filter(|doc| !doc.id.is_empty())
        .map(|doc| doc.id.as_str())
        .collect();
    app.view
        .notebook_origin_scopes
        .retain(|id, _| live_ids.contains(id.as_str()));
    while app.view.notebook_origin_scopes.len() >= MAX_NOTEBOOK_ORIGIN_SCOPES {
        let Some(first_key) = app.view.notebook_origin_scopes.keys().next().cloned() else {
            break;
        };
        app.view.notebook_origin_scopes.remove(&first_key);
    }
}

/// Records the origin Library scope whenever a notebook or PDF opens in the Editor.
pub(crate) fn record_editor_origin_on_open(
    app: &mut PaperCraftApp,
    was_on_home: bool,
    doc_index: usize,
) {
    let (doc_id, doc_folder) = doc_id_and_folder(app, doc_index);
    let origin = if was_on_home {
        let cur = current_scope(app);
        if cur == LibraryScope::All
            && app.view.library_search.trim().is_empty()
            && !doc_folder.is_empty()
        {
            push_history(&mut app.view.library_history, LibraryScope::All);
            LibraryScope::Folder(doc_folder)
        } else {
            cur
        }
    } else {
        let cached = (!doc_id.is_empty())
            .then(|| app.view.notebook_origin_scopes.get(&doc_id).cloned())
            .flatten();
        cached.unwrap_or_else(|| {
            if !doc_folder.is_empty() {
                LibraryScope::Folder(doc_folder)
            } else {
                current_scope(app)
            }
        })
    };
    app.view.active_editor_origin_scope = Some(origin.clone());
    if !doc_id.is_empty() {
        prune_origin_scopes(app);
        app.view.notebook_origin_scopes.insert(doc_id, origin);
    }
}

/// Resolves which live Library scope the active Editor document should return to.
pub(crate) fn resolve_editor_back_scope(app: &PaperCraftApp) -> LibraryScope {
    let candidate = app
        .view
        .active_editor_origin_scope
        .clone()
        .or_else(|| {
            (!app.session.doc.id.is_empty())
                .then(|| {
                    app.view
                        .notebook_origin_scopes
                        .get(&app.session.doc.id)
                        .cloned()
                })
                .flatten()
        })
        .unwrap_or_else(|| {
            if !app.session.doc.folder_path.is_empty() {
                LibraryScope::Folder(app.session.doc.folder_path.clone())
            } else {
                current_scope(app)
            }
        });
    resolve_live_scope(app, candidate)
}

/// Exits the Editor and lands on the origin folder (or Library root fallback).
pub(crate) fn navigate_back_from_editor(app: &mut PaperCraftApp) -> bool {
    let target = resolve_editor_back_scope(app);
    crate::return_to_home(app);
    app.view.active_editor_origin_scope = None;
    set_scope(app, target);
    let cur = current_scope(app);
    dedup_history(&mut app.view.library_history, &cur);
    true
}

/// Returns `true` when stepping back inside the Library can move to a previous
/// place or fall back to the main Library root.
pub(crate) fn can_navigate_back_in_library(app: &PaperCraftApp) -> bool {
    let cur = current_scope(app);
    cur != LibraryScope::All
        || app
            .view
            .library_history
            .iter()
            .any(|scope| !scopes_equal(scope, &cur) && scope_is_live(app, scope))
}

/// Steps back to the most recent live Library scope, or falls back to
/// [`LibraryScope::All`] when currently inside a non-root scope without history.
pub(crate) fn navigate_back_in_library(app: &mut PaperCraftApp) -> bool {
    let cur = current_scope(app);
    while let Some(prev) = app.view.library_history.pop() {
        if !scopes_equal(&prev, &cur) && scope_is_live(app, &prev) {
            set_scope(app, prev);
            return true;
        }
    }
    if cur != LibraryScope::All {
        set_scope(app, LibraryScope::All);
        return true;
    }
    false
}

/// Executes back navigation for whichever top-level screen is active.
pub(crate) fn navigate_back(app: &mut PaperCraftApp) -> bool {
    match app.view.screen {
        AppScreen::Editor => navigate_back_from_editor(app),
        AppScreen::Home => navigate_back_in_library(app),
    }
}

fn remap_scope_folder(scope: &mut LibraryScope, old_path: &str, new_path: &str) {
    if let LibraryScope::Folder(path) = scope
        && let Some(remapped) = remap_folder_path(path, old_path, new_path)
    {
        *path = remapped;
    }
}

/// Updates stored history and origin scopes after a folder rename or move.
pub(crate) fn remap_folder_in_history(app: &mut PaperCraftApp, old_path: &str, new_path: &str) {
    for scope in &mut app.view.library_history {
        remap_scope_folder(scope, old_path, new_path);
    }
    for scope in app.view.notebook_origin_scopes.values_mut() {
        remap_scope_folder(scope, old_path, new_path);
    }
    if let Some(ref mut active_origin) = app.view.active_editor_origin_scope {
        remap_scope_folder(active_origin, old_path, new_path);
    }
    let cur = current_scope(app);
    dedup_history(&mut app.view.library_history, &cur);
}

fn fallback_scope_for_deleted_folder(parent_path: &str) -> LibraryScope {
    if parent_path.is_empty() {
        LibraryScope::All
    } else {
        LibraryScope::Folder(parent_path.to_string())
    }
}

/// Removes deleted folders from history and remaps origin scopes to their parent.
pub(crate) fn prune_deleted_folder_from_history(
    app: &mut PaperCraftApp,
    deleted_path: &str,
    parent_path: &str,
) {
    app.view.library_history.retain(|scope| match scope {
        LibraryScope::Folder(path) => !path_within(path, deleted_path),
        _ => true,
    });
    let fallback = fallback_scope_for_deleted_folder(parent_path);
    for scope in app.view.notebook_origin_scopes.values_mut() {
        if let LibraryScope::Folder(path) = scope
            && path_within(path, deleted_path)
        {
            *scope = fallback.clone();
        }
    }
    if let Some(ref mut active_origin) = app.view.active_editor_origin_scope
        && let LibraryScope::Folder(path) = active_origin
        && path_within(path, deleted_path)
    {
        *active_origin = fallback;
    }
    let cur = current_scope(app);
    dedup_history(&mut app.view.library_history, &cur);
}

/// Clears all transient navigation history when switching accounts or workspaces.
pub(crate) fn clear_navigation_history(app: &mut PaperCraftApp) {
    app.view.library_history.clear();
    app.view.notebook_origin_scopes.clear();
    app.view.active_editor_origin_scope = None;
    app.view.trackpad_swipe_back.reset();
}

/// Returns `true` when modals, popovers, text inputs, drags, or transitions
/// must suppress desktop keyboard/mouse/trackpad back navigation.
pub(crate) fn blocks_desktop_back_navigation(app: &PaperCraftApp, ctx: &egui::Context) -> bool {
    app.view.active_modal.is_some()
        || app.view.motion.modal.rendered.is_some()
        || app.view.motion.screen.is_exiting()
        || ctx.egui_wants_keyboard_input()
        || app.view.text_editing
        || app.view.text_link_editor_open
        || app.view.tag_edit_index.is_some()
        || app.view.sticker_rename_id.is_some()
        || app.view.sticker_folder_rename_target.is_some()
        || egui::Popup::is_any_open(ctx)
        || app.has_any_open_popover()
        || egui::DragAndDrop::has_any_payload(ctx)
        || app.session.live_stroke.is_some()
        || app.session.live_eraser.is_some()
        || app.view.pan_dragging
        || app.view.selection_drag.is_some()
        || app.view.shape_drag_start.is_some()
        || app.view.ruler_drag_mode.is_some()
        || app.view.space_drag.is_some()
}

/// Returns `true` when a non-repeating back-navigation key chord was pressed this frame.
pub(crate) fn is_back_keyboard_shortcut_pressed(
    i: &egui::InputState,
    allow_browser_back_key: bool,
) -> bool {
    i.events.iter().any(|ev| match ev {
        egui::Event::Key {
            key,
            pressed: true,
            repeat: false,
            modifiers,
            ..
        } => match key {
            egui::Key::ArrowLeft => {
                (modifiers.alt
                    && !modifiers.command
                    && !modifiers.mac_cmd
                    && !modifiers.ctrl
                    && !modifiers.shift)
                    || (modifiers.mac_cmd && !modifiers.alt && !modifiers.ctrl && !modifiers.shift)
            }
            egui::Key::OpenBracket => {
                modifiers.mac_cmd && !modifiers.alt && !modifiers.ctrl && !modifiers.shift
            }
            egui::Key::BrowserBack => {
                allow_browser_back_key
                    && !modifiers.alt
                    && !modifiers.command
                    && !modifiers.mac_cmd
                    && !modifiers.ctrl
                    && !modifiers.shift
            }
            _ => false,
        },
        _ => false,
    })
}

/// Returns `true` when the mouse Back side button (`Extra1` / `XBUTTON1`) was
/// pressed cleanly without another mouse button held.
pub(crate) fn is_mouse_back_button_pressed(i: &egui::InputState) -> bool {
    !i.pointer.primary_down()
        && !i.pointer.secondary_down()
        && !i.pointer.middle_down()
        && i.pointer.button_pressed(egui::PointerButton::Extra1)
}

/// Recognizes a deliberate two-finger rightward horizontal trackpad swipe on
/// macOS while ignoring inertia/momentum, mouse wheels, vertical scrolling,
/// pinch zoom, rotation, modifiers, and reversals.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct TrackpadSwipeBackState {
    active: bool,
    disqualified: bool,
    triggered_in_gesture: bool,
    start_time_s: f64,
    last_event_s: f64,
    sum_x: f32,
    sum_y: f32,
    cooldown_until_s: f64,
}

impl TrackpadSwipeBackState {
    pub(crate) fn reset(&mut self) {
        let cooldown = self.cooldown_until_s;
        *self = Self {
            cooldown_until_s: cooldown,
            ..Self::default()
        };
    }

    pub(crate) fn disqualify_current(&mut self) {
        self.active = true;
        self.disqualified = true;
    }

    fn begin_gesture(&mut self, now_s: f64) {
        let cooldown = self.cooldown_until_s;
        *self = Self {
            active: true,
            start_time_s: now_s,
            last_event_s: now_s,
            cooldown_until_s: cooldown,
            ..Self::default()
        };
    }

    fn observe_trackpad_wheel(
        &mut self,
        delta: egui::Vec2,
        phase: egui::TouchPhase,
        modifiers: egui::Modifiers,
        now_s: f64,
    ) -> bool {
        if !delta.x.is_finite() || !delta.y.is_finite() {
            self.disqualify_current();
            return false;
        }
        if matches!(phase, egui::TouchPhase::End | egui::TouchPhase::Cancel) {
            self.reset();
            return false;
        }
        let idle_expired = self.active && (now_s - self.last_event_s) > SWIPE_BACK_IDLE_RESET_S;
        if !self.active || phase == egui::TouchPhase::Start || idle_expired {
            self.begin_gesture(now_s);
        } else {
            self.last_event_s = now_s;
        }
        if modifiers.ctrl
            || modifiers.command
            || modifiers.mac_cmd
            || modifiers.alt
            || modifiers.shift
        {
            self.disqualify_current();
            return false;
        }
        if self.disqualified || self.triggered_in_gesture {
            return false;
        }
        let elapsed = (now_s - self.start_time_s).max(0.0);
        if elapsed > SWIPE_BACK_MAX_DURATION_S {
            self.disqualify_current();
            return false;
        }
        self.sum_x += delta.x;
        self.sum_y += delta.y;
        let abs_y = self.sum_y.abs();
        let abs_x = self.sum_x.abs();
        let vertical_locked = abs_y > SWIPE_BACK_MAX_VERTICAL_PT
            || (abs_y > SWIPE_BACK_VERTICAL_LOCK_PT
                && abs_x < abs_y * SWIPE_BACK_VERTICAL_LOCK_RATIO);
        if vertical_locked || self.sum_x < -SWIPE_BACK_REVERSE_CANCEL_PT {
            self.disqualify_current();
            return false;
        }
        if self.sum_x >= SWIPE_BACK_THRESHOLD_PT
            && self.sum_x >= abs_y * SWIPE_BACK_MIN_AXIS_RATIO
            && now_s >= self.cooldown_until_s
        {
            self.triggered_in_gesture = true;
            self.cooldown_until_s = now_s + SWIPE_BACK_COOLDOWN_S;
            return true;
        }
        false
    }

    pub(crate) fn observe_events(
        &mut self,
        events: &[egui::Event],
        now_s: f64,
        eligible: bool,
    ) -> bool {
        if !now_s.is_finite() {
            self.reset();
            return false;
        }
        if !eligible {
            if self.active {
                self.disqualify_current();
            }
            return false;
        }
        if self.active && (now_s - self.last_event_s) > SWIPE_BACK_IDLE_RESET_S {
            self.reset();
        }
        let mut fired = false;
        for ev in events {
            match ev {
                egui::Event::Zoom(_) | egui::Event::Rotate(_) => {
                    self.disqualify_current();
                }
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    source: egui::MouseWheelSource::Trackpad,
                    delta,
                    phase,
                    modifiers,
                } if self.observe_trackpad_wheel(*delta, *phase, *modifiers, now_s) => {
                    fired = true;
                }
                _ => {}
            }
        }
        fired
    }
}

/// Processes desktop mouse Back button presses and macOS horizontal trackpad
/// swipe-back gestures once per frame.
pub(crate) fn handle_pointer_and_gesture_back(
    app: &mut PaperCraftApp,
    ctx: &egui::Context,
    events: &[egui::Event],
    now_s: f64,
) {
    let blocked = blocks_desktop_back_navigation(app, ctx);
    if !blocked && ctx.input(is_mouse_back_button_pressed) {
        app.view.trackpad_swipe_back.reset();
        if navigate_back(app) {
            ctx.request_repaint();
        }
        return;
    }
    let (pointer_pos, any_pointer_down) = ctx.input(|i| {
        (
            i.pointer.hover_pos().or_else(|| i.pointer.latest_pos()),
            i.pointer.any_down(),
        )
    });
    let pointer_over_tab_strip = match (app.view.last_tab_strip_rect, pointer_pos) {
        (Some(rect), Some(pos)) => rect.contains(pos),
        _ => false,
    };
    let eligible = !blocked
        && app.view.screen == AppScreen::Home
        && !app.view.inspector_open
        && !app.view.library_sidebar_drawer_open
        && !pointer_over_tab_strip
        && !any_pointer_down;
    if app
        .view
        .trackpad_swipe_back
        .observe_events(events, now_s, eligible)
        && navigate_back(app)
    {
        ctx.request_repaint();
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::modal::{self, ActiveModal};
    use crate::{AppScreen, SelectedObject, tab_strip};
    use serde_json::json;
    use std::cell::Cell;
    use std::rc::Rc;

    fn run_app_frame(
        ctx: &egui::Context,
        app: &mut PaperCraftApp,
        time: f64,
        events: Vec<egui::Event>,
    ) {
        let out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 800.0),
                )),
                time: Some(time),
                predicted_dt: 0.016,
                events,
                ..Default::default()
            },
            |ui| app.show_ui(ui),
        );
        out.drop_without_applying_deltas();
    }

    fn key_tap(key: egui::Key, modifiers: egui::Modifiers) -> Vec<egui::Event> {
        vec![
            egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            },
            egui::Event::Key {
                key,
                physical_key: None,
                pressed: false,
                repeat: false,
                modifiers,
            },
        ]
    }

    fn key_event(key: egui::Key, modifiers: egui::Modifiers, repeat: bool) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat,
            modifiers,
        }
    }

    fn trackpad_wheel(
        dx: f32,
        dy: f32,
        phase: egui::TouchPhase,
        source: egui::MouseWheelSource,
        modifiers: egui::Modifiers,
    ) -> egui::Event {
        egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(dx, dy),
            phase,
            source,
            modifiers,
        }
    }

    fn app_with_folders() -> PaperCraftApp {
        let mut app = PaperCraftApp::default();
        for path in ["School", "School/Math", "Work"] {
            app.session
                .execute("library.folder.create", &json!({ "path": path }))
                .unwrap();
        }
        app
    }

    #[test]
    fn shared_library_history_navigates_back_and_falls_back_to_root() {
        let mut app = app_with_folders();
        navigate_library_scope(&mut app, LibraryScope::Folder("School".to_string()));
        navigate_library_scope(&mut app, LibraryScope::Folder("School/Math".to_string()));
        navigate_library_scope(&mut app, LibraryScope::Folder("Work".to_string()));

        assert!(navigate_back_in_library(&mut app));
        assert_eq!(
            current_scope(&app),
            LibraryScope::Folder("School/Math".to_string())
        );
        assert!(navigate_back_in_library(&mut app));
        assert_eq!(
            current_scope(&app),
            LibraryScope::Folder("School".to_string())
        );
        assert!(navigate_back_in_library(&mut app));
        assert_eq!(current_scope(&app), LibraryScope::All);
        assert!(!navigate_back_in_library(&mut app));

        // Direct non-root scope with empty history falls back cleanly to All.
        set_scope(&mut app, LibraryScope::Folder("School/Math".to_string()));
        assert!(app.view.library_history.is_empty());
        assert!(navigate_back_in_library(&mut app));
        assert_eq!(current_scope(&app), LibraryScope::All);
        assert!(!navigate_back_in_library(&mut app));
    }

    #[test]
    fn editor_returns_to_origin_folder_and_preserves_tab_origins() {
        let mut app = app_with_folders();
        let _ = app
            .session
            .execute("notebook.create", &json!({ "title": "Algebra" }))
            .unwrap();
        let alg_idx = app.session.notebooks.len() - 1;
        app.session
            .execute(
                "notebook.setMetadata",
                &json!({ "index": alg_idx, "folder_path": "School/Math" }),
            )
            .unwrap();
        let _ = app
            .session
            .execute("notebook.create", &json!({ "title": "Roadmap" }))
            .unwrap();
        let work_idx = app.session.notebooks.len() - 1;
        app.session
            .execute(
                "notebook.setMetadata",
                &json!({ "index": work_idx, "folder_path": "Work" }),
            )
            .unwrap();

        navigate_library_scope(&mut app, LibraryScope::Folder("School".to_string()));
        navigate_library_scope(&mut app, LibraryScope::Folder("School/Math".to_string()));
        crate::open_notebook_in_editor(&mut app, alg_idx);
        assert_eq!(app.view.screen, AppScreen::Editor);

        // Open Work notebook from Home, then switch back to Algebra tab.
        crate::return_to_home(&mut app);
        navigate_library_scope(&mut app, LibraryScope::Folder("Work".to_string()));
        crate::open_notebook_in_editor(&mut app, work_idx);
        crate::open_notebook_in_editor(&mut app, alg_idx);

        // Back from Algebra returns to its original School/Math folder and preserves history.
        assert!(navigate_back(&mut app));
        assert_eq!(app.view.screen, AppScreen::Home);
        assert_eq!(
            current_scope(&app),
            LibraryScope::Folder("School/Math".to_string())
        );
        assert!(navigate_back(&mut app));
        assert_eq!(
            current_scope(&app),
            LibraryScope::Folder("School".to_string())
        );
        assert!(navigate_back(&mut app));
        assert_eq!(current_scope(&app), LibraryScope::All);
    }

    #[test]
    fn opening_foldered_pdf_from_all_records_folder_origin_with_all_history() {
        let mut app = app_with_folders();
        let _ = app
            .session
            .execute("notebook.create", &json!({ "title": "Slides.pdf" }))
            .unwrap();
        let idx = app.session.notebooks.len() - 1;
        app.session
            .execute(
                "notebook.setMetadata",
                &json!({ "index": idx, "folder_path": "School/Math" }),
            )
            .unwrap();

        set_scope(&mut app, LibraryScope::All);
        crate::open_notebook_in_editor(&mut app, idx);
        assert!(navigate_back(&mut app));
        assert_eq!(
            current_scope(&app),
            LibraryScope::Folder("School/Math".to_string())
        );
        assert!(navigate_back(&mut app));
        assert_eq!(current_scope(&app), LibraryScope::All);
        assert!(!navigate_back(&mut app));
    }

    #[test]
    fn home_button_anchors_to_root_and_clears_history() {
        let mut app = app_with_folders();
        navigate_library_scope(&mut app, LibraryScope::Folder("School".to_string()));
        navigate_library_scope(&mut app, LibraryScope::Folder("School/Math".to_string()));
        crate::open_notebook_in_editor(&mut app, 0);

        navigate_to_home_root(&mut app);
        assert_eq!(app.view.screen, AppScreen::Home);
        assert_eq!(current_scope(&app), LibraryScope::All);
        assert!(app.view.library_history.is_empty());
        assert!(app.view.active_editor_origin_scope.is_none());
        assert!(!navigate_back(&mut app));

        // Closing the last tab returns to the notebook's origin folder instead of forcing root.
        navigate_library_scope(&mut app, LibraryScope::Folder("Work".to_string()));
        crate::open_notebook_in_editor(&mut app, 0);
        tab_strip::close_active_tab(&mut app);
        assert_eq!(app.view.screen, AppScreen::Home);
        assert_eq!(
            current_scope(&app),
            LibraryScope::Folder("Work".to_string())
        );
    }

    #[test]
    fn folder_rename_delete_and_workspace_switch_maintain_history() {
        let mut app = app_with_folders();
        navigate_library_scope(&mut app, LibraryScope::Folder("School".to_string()));
        navigate_library_scope(&mut app, LibraryScope::Folder("School/Math".to_string()));
        let nb_id = app.session.notebooks[0].id.clone();
        app.view.notebook_origin_scopes.insert(
            nb_id.clone(),
            LibraryScope::Folder("School/Math".to_string()),
        );
        app.view.active_editor_origin_scope = Some(LibraryScope::Folder("School/Math".to_string()));

        // Rename School/Math -> School/Calculus.
        navigate_library_scope(&mut app, LibraryScope::Folder("Work".to_string()));
        remap_folder_in_history(&mut app, "School/Math", "School/Calculus");
        assert!(
            app.view
                .library_history
                .contains(&LibraryScope::Folder("School/Calculus".to_string()))
        );
        assert_eq!(
            app.view.notebook_origin_scopes.get(&nb_id),
            Some(&LibraryScope::Folder("School/Calculus".to_string()))
        );
        assert_eq!(
            app.view.active_editor_origin_scope,
            Some(LibraryScope::Folder("School/Calculus".to_string()))
        );

        // Delete School/Calculus -> history drops it, origins fall back to School.
        prune_deleted_folder_from_history(&mut app, "School/Calculus", "School");
        assert!(
            !app.view
                .library_history
                .contains(&LibraryScope::Folder("School/Calculus".to_string()))
        );
        assert_eq!(
            app.view.notebook_origin_scopes.get(&nb_id),
            Some(&LibraryScope::Folder("School".to_string()))
        );
        assert_eq!(
            app.view.active_editor_origin_scope,
            Some(LibraryScope::Folder("School".to_string()))
        );

        // Workspace switch clears everything.
        clear_navigation_history(&mut app);
        assert!(app.view.library_history.is_empty());
        assert!(app.view.notebook_origin_scopes.is_empty());
        assert!(app.view.active_editor_origin_scope.is_none());
    }

    #[test]
    fn platform_keyboard_and_mouse_back_shortcuts_respect_guards() {
        let ctx = egui::Context::default();
        let mut app = app_with_folders();
        let pen_size_before = app.session.pen(app.session.active_pen_kind()).size;

        // Alt + Left Arrow (Windows / Linux / macOS Option + Left).
        navigate_library_scope(&mut app, LibraryScope::Folder("School".to_string()));
        run_app_frame(
            &ctx,
            &mut app,
            0.05,
            vec![key_event(egui::Key::ArrowLeft, egui::Modifiers::ALT, false)],
        );
        assert_eq!(current_scope(&app), LibraryScope::All);

        // Repeated key event (while ArrowLeft remains held down) must not double-navigate.
        navigate_library_scope(&mut app, LibraryScope::Folder("School".to_string()));
        navigate_library_scope(&mut app, LibraryScope::Folder("School/Math".to_string()));
        run_app_frame(
            &ctx,
            &mut app,
            0.10,
            vec![key_event(egui::Key::ArrowLeft, egui::Modifiers::ALT, true)],
        );
        assert_eq!(
            current_scope(&app),
            LibraryScope::Folder("School/Math".to_string())
        );
        // Release ArrowLeft before testing subsequent chords.
        run_app_frame(
            &ctx,
            &mut app,
            0.12,
            vec![egui::Event::Key {
                key: egui::Key::ArrowLeft,
                physical_key: None,
                pressed: false,
                repeat: false,
                modifiers: egui::Modifiers::ALT,
            }],
        );

        // macOS Cmd + [ navigates back without changing nib size.
        let mac_cmd = egui::Modifiers {
            mac_cmd: true,
            command: true,
            ..Default::default()
        };
        run_app_frame(
            &ctx,
            &mut app,
            0.15,
            key_tap(egui::Key::OpenBracket, mac_cmd),
        );
        assert_eq!(
            current_scope(&app),
            LibraryScope::Folder("School".to_string())
        );
        assert_eq!(
            app.session.pen(app.session.active_pen_kind()).size,
            pen_size_before
        );

        // macOS Cmd + Left Arrow navigates back.
        run_app_frame(&ctx, &mut app, 0.20, key_tap(egui::Key::ArrowLeft, mac_cmd));
        assert_eq!(current_scope(&app), LibraryScope::All);

        // Mouse Back button (Extra1 / XBUTTON1) navigates back.
        navigate_library_scope(&mut app, LibraryScope::Folder("Work".to_string()));
        run_app_frame(
            &ctx,
            &mut app,
            0.25,
            vec![egui::Event::PointerButton {
                pos: egui::pos2(600.0, 400.0),
                button: egui::PointerButton::Extra1,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert_eq!(current_scope(&app), LibraryScope::All);

        // BrowserBack works on desktop (no poll_back_pressed hook)...
        navigate_library_scope(&mut app, LibraryScope::Folder("Work".to_string()));
        run_app_frame(
            &ctx,
            &mut app,
            0.30,
            key_tap(egui::Key::BrowserBack, egui::Modifiers::NONE),
        );
        assert_eq!(current_scope(&app), LibraryScope::All);

        // ...and is ignored when poll_back_pressed is installed (Android).
        app.hooks.poll_back_pressed = Some(Box::new(|| false));
        navigate_library_scope(&mut app, LibraryScope::Folder("Work".to_string()));
        run_app_frame(
            &ctx,
            &mut app,
            0.35,
            key_tap(egui::Key::BrowserBack, egui::Modifiers::NONE),
        );
        assert_eq!(
            current_scope(&app),
            LibraryScope::Folder("Work".to_string())
        );
        app.hooks.poll_back_pressed = None;

        // Modals and text editing block keyboard & mouse back.
        modal::open(&mut app, ActiveModal::NewNotebook);
        run_app_frame(
            &ctx,
            &mut app,
            0.40,
            key_tap(egui::Key::ArrowLeft, egui::Modifiers::ALT),
        );
        run_app_frame(
            &ctx,
            &mut app,
            0.45,
            vec![egui::Event::PointerButton {
                pos: egui::pos2(600.0, 400.0),
                button: egui::PointerButton::Extra1,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert_eq!(
            current_scope(&app),
            LibraryScope::Folder("Work".to_string())
        );
        modal::close(&mut app);

        crate::open_notebook_in_editor(&mut app, 0);
        app.view.text_editing = true;
        run_app_frame(&ctx, &mut app, 0.50, key_tap(egui::Key::ArrowLeft, mac_cmd));
        assert_eq!(app.view.screen, AppScreen::Editor);
        app.view.text_editing = false;

        // Open popover blocks desktop back.
        app.view.elements_popover_open = true;
        run_app_frame(
            &ctx,
            &mut app,
            0.55,
            key_tap(egui::Key::ArrowLeft, egui::Modifiers::ALT),
        );
        assert_eq!(app.view.screen, AppScreen::Editor);
        app.view.elements_popover_open = false;

        // Cmd + [ inside Editor returns cleanly without altering nib size.
        let editor_nib = app.session.pen(app.session.active_pen_kind()).size;
        run_app_frame(
            &ctx,
            &mut app,
            0.60,
            key_tap(egui::Key::OpenBracket, mac_cmd),
        );
        assert_eq!(app.view.screen, AppScreen::Home);
        assert_eq!(
            current_scope(&app),
            LibraryScope::Folder("Work".to_string())
        );
        assert_eq!(
            app.session.pen(app.session.active_pen_kind()).size,
            editor_nib
        );
    }

    #[test]
    fn trackpad_swipe_back_requires_clean_horizontal_gesture_and_respects_editor() {
        let mut st = TrackpadSwipeBackState::default();
        let none = egui::Modifiers::NONE;

        // Momentum, Wheel, and Unknown sources never trigger.
        for src in [
            egui::MouseWheelSource::Momentum,
            egui::MouseWheelSource::Wheel,
            egui::MouseWheelSource::Unknown,
        ] {
            assert!(!st.observe_events(
                &[trackpad_wheel(
                    140.0,
                    0.0,
                    egui::TouchPhase::Move,
                    src,
                    none
                )],
                1.0,
                true
            ));
        }

        // Diagonal/vertical scroll disqualifies gesture.
        assert!(!st.observe_events(
            &[
                trackpad_wheel(
                    10.0,
                    22.0,
                    egui::TouchPhase::Start,
                    egui::MouseWheelSource::Trackpad,
                    none
                ),
                trackpad_wheel(
                    120.0,
                    0.0,
                    egui::TouchPhase::Move,
                    egui::MouseWheelSource::Trackpad,
                    none
                ),
            ],
            2.0,
            true
        ));
        st.reset();

        // Zoom/Rotate or modifier or NaN disqualifies gesture.
        assert!(!st.observe_events(
            &[
                trackpad_wheel(
                    40.0,
                    0.0,
                    egui::TouchPhase::Start,
                    egui::MouseWheelSource::Trackpad,
                    none
                ),
                egui::Event::Zoom(1.05),
                trackpad_wheel(
                    90.0,
                    0.0,
                    egui::TouchPhase::Move,
                    egui::MouseWheelSource::Trackpad,
                    none
                ),
            ],
            3.0,
            true
        ));
        st.reset();
        assert!(!st.observe_events(
            &[trackpad_wheel(
                f32::NAN,
                0.0,
                egui::TouchPhase::Start,
                egui::MouseWheelSource::Trackpad,
                none
            )],
            3.5,
            true
        ));
        st.reset();

        // Reversal cancels gesture.
        assert!(!st.observe_events(
            &[
                trackpad_wheel(
                    -20.0,
                    0.0,
                    egui::TouchPhase::Start,
                    egui::MouseWheelSource::Trackpad,
                    none
                ),
                trackpad_wheel(
                    160.0,
                    0.0,
                    egui::TouchPhase::Move,
                    egui::MouseWheelSource::Trackpad,
                    none
                ),
            ],
            4.0,
            true
        ));
        st.reset();

        // Valid rightward swipe fires once and obeys cooldown.
        assert!(st.observe_events(
            &[
                trackpad_wheel(
                    40.0,
                    2.0,
                    egui::TouchPhase::Start,
                    egui::MouseWheelSource::Trackpad,
                    none
                ),
                trackpad_wheel(
                    60.0,
                    4.0,
                    egui::TouchPhase::Move,
                    egui::MouseWheelSource::Trackpad,
                    none
                ),
            ],
            5.0,
            true
        ));
        assert!(!st.observe_events(
            &[trackpad_wheel(
                80.0,
                0.0,
                egui::TouchPhase::Move,
                egui::MouseWheelSource::Trackpad,
                none
            )],
            5.05,
            true
        ));
        // Cooldown prevents an immediate second gesture before 0.35s elapses.
        assert!(!st.observe_events(
            &[
                trackpad_wheel(
                    120.0,
                    0.0,
                    egui::TouchPhase::End,
                    egui::MouseWheelSource::Trackpad,
                    none
                ),
                trackpad_wheel(
                    120.0,
                    0.0,
                    egui::TouchPhase::Start,
                    egui::MouseWheelSource::Trackpad,
                    none
                ),
            ],
            5.1,
            true
        ));

        // Full app check: blocked over tab strip and inside Editor; allowed on Home body.
        let ctx = egui::Context::default();
        let mut app = app_with_folders();
        navigate_library_scope(&mut app, LibraryScope::Folder("School".to_string()));
        run_app_frame(&ctx, &mut app, 0.1, Vec::new());
        let strip_pos = app
            .view
            .last_tab_strip_rect
            .map_or(egui::pos2(200.0, 20.0), |rect| rect.center());
        run_app_frame(
            &ctx,
            &mut app,
            0.6,
            vec![
                egui::Event::PointerMoved(strip_pos),
                trackpad_wheel(
                    120.0,
                    0.0,
                    egui::TouchPhase::Start,
                    egui::MouseWheelSource::Trackpad,
                    none,
                ),
            ],
        );
        assert_eq!(
            current_scope(&app),
            LibraryScope::Folder("School".to_string())
        );

        run_app_frame(
            &ctx,
            &mut app,
            1.2,
            vec![
                egui::Event::PointerMoved(egui::pos2(700.0, 400.0)),
                trackpad_wheel(
                    120.0,
                    0.0,
                    egui::TouchPhase::Start,
                    egui::MouseWheelSource::Trackpad,
                    none,
                ),
            ],
        );
        assert_eq!(current_scope(&app), LibraryScope::All);

        navigate_library_scope(&mut app, LibraryScope::Folder("Work".to_string()));
        crate::open_notebook_in_editor(&mut app, 0);
        run_app_frame(
            &ctx,
            &mut app,
            2.0,
            vec![
                egui::Event::PointerMoved(egui::pos2(700.0, 400.0)),
                trackpad_wheel(
                    120.0,
                    0.0,
                    egui::TouchPhase::Start,
                    egui::MouseWheelSource::Trackpad,
                    none,
                ),
            ],
        );
        assert_eq!(app.view.screen, AppScreen::Editor);
    }

    #[test]
    fn android_system_back_sync_and_fallback_flow_end_to_end() {
        let ctx = egui::Context::default();
        let enabled_log: Rc<std::cell::RefCell<Vec<bool>>> =
            Rc::new(std::cell::RefCell::new(Vec::new()));
        let fallback_count = Rc::new(Cell::new(0usize));
        let back_pending = Rc::new(Cell::new(false));

        let mut app = app_with_folders();
        let back_poll = Rc::clone(&back_pending);
        let enabled_sink = Rc::clone(&enabled_log);
        let fallback_sink = Rc::clone(&fallback_count);
        app.hooks.poll_back_pressed = Some(Box::new(move || back_poll.replace(false)));
        app.hooks.sync_system_back_enabled = Some(Box::new(move |enabled| {
            enabled_sink.borrow_mut().push(enabled);
        }));
        app.hooks.fallback_system_back = Some(Box::new(move || {
            fallback_sink.set(fallback_sink.get() + 1);
        }));

        // Root Home with empty history reports back disabled.
        run_app_frame(&ctx, &mut app, 0.05, Vec::new());
        assert_eq!(enabled_log.borrow().last().copied(), Some(false));

        // Navigate School -> School/Math -> open notebook -> open layers.
        navigate_library_scope(&mut app, LibraryScope::Folder("School".to_string()));
        navigate_library_scope(&mut app, LibraryScope::Folder("School/Math".to_string()));
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.active_modal = Some(ActiveModal::Export);
        app.view.elements_popover_open = true;
        app.view
            .selected_objects
            .push(SelectedObject::Stroke(papercraft_doc::StrokeId(0)));
        run_app_frame(&ctx, &mut app, 0.10, Vec::new());
        assert_eq!(enabled_log.borrow().last().copied(), Some(true));

        // Back unwinds modal -> popover -> selection -> origin folder -> School -> All -> OS fallback.
        for expected in [
            (
                AppScreen::Editor,
                LibraryScope::Folder("School/Math".to_string()),
                None,
                true,
                1usize,
            ),
            (
                AppScreen::Editor,
                LibraryScope::Folder("School/Math".to_string()),
                None,
                false,
                1usize,
            ),
            (
                AppScreen::Editor,
                LibraryScope::Folder("School/Math".to_string()),
                None,
                false,
                0usize,
            ),
            (
                AppScreen::Home,
                LibraryScope::Folder("School/Math".to_string()),
                None,
                false,
                0usize,
            ),
            (
                AppScreen::Home,
                LibraryScope::Folder("School".to_string()),
                None,
                false,
                0usize,
            ),
            (AppScreen::Home, LibraryScope::All, None, false, 0usize),
        ] {
            assert!(app.handle_system_back(&ctx));
            assert_eq!(app.view.screen, expected.0);
            assert_eq!(current_scope(&app), expected.1);
            assert_eq!(app.view.active_modal, expected.2);
            assert_eq!(app.view.elements_popover_open, expected.3);
            assert_eq!(app.view.selected_objects.len(), expected.4);
        }

        // At root Home, polling a back press triggers fallback_system_back cleanly.
        run_app_frame(&ctx, &mut app, 0.15, Vec::new());
        assert_eq!(enabled_log.borrow().last().copied(), Some(false));
        back_pending.set(true);
        run_app_frame(&ctx, &mut app, 0.20, Vec::new());
        assert_eq!(fallback_count.get(), 1);
    }

    #[test]
    fn android_system_back_clears_pages_footer_and_home_pending_account_confirms() {
        let ctx = egui::Context::default();
        let mut app = app_with_folders();

        // Editor: closing the touch pages drawer also collapses pages_footer_actions_open.
        crate::open_notebook_in_editor(&mut app, 0);
        app.view.touch_ergonomics_active = true;
        app.view.pages_sidebar_open = true;
        app.view.pages_footer_actions_open = true;
        assert!(app.handle_system_back(&ctx));
        assert_eq!(app.view.screen, AppScreen::Editor);
        assert!(!app.view.pages_sidebar_open);
        assert!(!app.view.pages_footer_actions_open);

        // Home: pending account confirmations inside inspector clear before closing the drawer.
        crate::return_to_home(&mut app);
        app.view.inspector_open = true;
        app.view.account.pending_delete_profile_id = Some("profile-1".to_string());
        app.view.account.pending_forget_server_key =
            Some(("https://sync.example".to_string(), "alice".to_string()));
        assert!(app.can_consume_system_back(&ctx));
        assert!(app.handle_system_back(&ctx));
        assert!(app.view.inspector_open);
        assert!(app.view.account.pending_delete_profile_id.is_none());
        assert!(app.view.account.pending_forget_server_key.is_none());

        assert!(app.handle_system_back(&ctx));
        assert!(!app.view.inspector_open);
    }
}
